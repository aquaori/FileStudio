//! Shared basic operation plans, per-item results, bounded history and conservative undo.
pub mod journal;
use crate::{self as core,Kind};
use std::{collections::VecDeque,fs,io,path::{Path,PathBuf},sync::{Arc,atomic::{AtomicBool,Ordering}},time::SystemTime};

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Stamp { id:(u64,u64),kind:Kind,size:Option<u64>,modified:Option<SystemTime> }
impl Stamp {
    pub fn read(p:&Path)->io::Result<Self>{let e=core::properties(p)?;if !matches!(e.kind,Kind::File|Kind::Directory){return Err(core::unsupported("not a regular item"));}
        Ok(Self{id:core::platform::identity(p)?,kind:e.kind,size:e.size,modified:e.modified})}
    pub fn matches(&self,p:&Path)->bool{Self::read(p).is_ok_and(|x| x==*self)}
    pub fn identity(&self)->(u64,u64){self.id}
    pub fn matches_entry_metadata(&self,e:&core::Entry)->bool{self.kind==e.kind&&self.size==e.size&&self.modified==e.modified}
    /// Stable identity/metadata fingerprint for durable recovery manifests.
    /// This is a change detector, not a cryptographic content hash.
    pub fn fingerprint(&self)->String{
        let time=self.modified.map(|t|match t.duration_since(std::time::UNIX_EPOCH){Ok(d)=>format!("+{}",d.as_nanos()),Err(e)=>format!("-{}",e.duration().as_nanos())}).unwrap_or_else(||"?".into());
        format!("{}:{}:{:?}:{:?}:{}",self.id.0,self.id.1,self.kind,self.size,time)
    }
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub enum Action{CreateFile,CreateDir,Copy,Move,Recycle,PermanentDelete,Undo,UndoCopy,PublishGenerated,GenerateStaging}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub enum Intent{Normal,Undo,Redo}
#[derive(Debug,Clone)]
pub struct Plan{pub action:Action,pub source:PathBuf,pub target:Option<PathBuf>,pub expected:Option<Stamp>,pub recursive:bool,pub reference:Option<Stamp>,pub intent:Intent}
impl Plan {
    pub fn create(p:PathBuf,directory:bool)->Self{Self{action:if directory{Action::CreateDir}else{Action::CreateFile},source:p,target:None,expected:None,recursive:false,reference:None,intent:Intent::Normal}}
    pub fn existing(action:Action,source:PathBuf,target:Option<PathBuf>)->io::Result<Self>{
        let source=source.canonicalize_parent_only()?;
        let expected=Some(Stamp::read(&source)?);
        if !matches!(action,Action::Copy|Action::Move|Action::Recycle|Action::PermanentDelete){return Err(core::invalid("invalid existing-object operation"));}
        Ok(Self{action,source,target,expected,recursive:false,reference:None,intent:Intent::Normal})
    }
}
trait CanonicalParent { fn canonicalize_parent_only(&self)->io::Result<PathBuf>; }
impl CanonicalParent for PathBuf{fn canonicalize_parent_only(&self)->io::Result<PathBuf>{let name=self.file_name().ok_or_else(||core::invalid("root cannot be mutated"))?;Ok(core::parent_of(self)?.canonicalize()?.join(name))}}
#[derive(Debug,Clone)]pub struct Record {
    pub when:SystemTime,pub action:Action,pub source:PathBuf,pub target:Option<PathBuf>,
    pub result:Result<(),String>,pub before:Option<Stamp>,pub after:Option<Stamp>,pub reversible:bool,pub intent:Intent,pub warning:Option<String>
}
impl Record{
    pub fn undo_plan(&self)->io::Result<Plan>{
        if !self.reversible||self.result.is_err(){return Err(core::unsupported("operation has no verified undo"));}
        let p=self.target.as_ref().ok_or_else(||core::invalid("missing target"))?;
        let stamp=self.after.as_ref().ok_or_else(||core::invalid("missing file identity"))?;
        if !stamp.matches(p){return Err(io::Error::other("undo refused: target changed"));}
        match self.action {
            Action::Move=>Ok(Plan{action:Action::Undo,source:p.clone(),target:Some(self.source.clone()),expected:Some(stamp.clone()),recursive:false,reference:None,intent:Intent::Undo}),
            Action::CreateDir|Action::CreateFile=>{
                if stamp.kind==Kind::Directory && fs::read_dir(p)?.next().is_some(){return Err(io::Error::other("undo refused: directory not empty"));}
                if stamp.kind==Kind::File && stamp.size!=Some(0){return Err(io::Error::other("undo refused: file no longer empty"));}
                Ok(Plan{action:Action::Undo,source:p.clone(),target:None,expected:Some(stamp.clone()),recursive:false,reference:None,intent:Intent::Undo})
            }
            Action::Copy=>{
                let original=self.before.as_ref().ok_or_else(||core::invalid("missing original identity"))?;
                if !original.matches(&self.source){return Err(io::Error::other("original copy source changed"));}
                Ok(Plan{action:Action::UndoCopy,source:p.clone(),target:Some(self.source.clone()),expected:Some(stamp.clone()),recursive:false,reference:Some(original.clone()),intent:Intent::Undo})
            }
            _=>Err(core::unsupported("undo not implemented for this operation"))
        }
    }
}
fn execute(p:&Plan,observer:&mut dyn core::CopyObserver)->io::Result<Option<PathBuf>>{
    if observer.cancelled(){return Err(io::Error::new(io::ErrorKind::Interrupted,"task cancelled"));}
    if !matches!(p.action,Action::CreateFile|Action::CreateDir)&&p.expected.is_none(){return Err(core::invalid("existing-object operation requires a source stamp"));}
    if matches!(p.action,Action::CreateFile|Action::CreateDir|Action::Recycle|Action::PermanentDelete)&&p.target.is_some(){return Err(core::invalid("unexpected operation destination"));}
    if let Some(expected)=&p.expected{if !expected.matches(&p.source){return Err(io::Error::other("source changed since operation was planned"));}}
    let dst=||p.target.as_ref().ok_or_else(||core::invalid("missing destination"));
    match p.action{
        Action::CreateFile=>core::create_file(&p.source).map(Some),
        Action::CreateDir=>core::create_directory(&p.source).map(Some),
        Action::Copy=>core::copy_path_observed(&p.source,dst()?,observer).map(Some),
        Action::Move=>core::move_path_observed(&p.source,dst()?,observer).map(Some),
        Action::PublishGenerated=>{
            let dest=core::target(dst()?)?;
            core::absent(&dest)?;
            core::publish(&p.source,&dest)?;
            Ok(Some(dest))
        }
        Action::GenerateStaging=>Err(core::unsupported("generated staging is inspection-only")),
        Action::Recycle=>core::recycle(&p.source).map(|_|None),
        Action::PermanentDelete=>core::delete_permanent(&p.source,p.recursive).map(|_|None),
        Action::UndoCopy=>{
            let original=dst()?;
            if !p.reference.as_ref().is_some_and(|s|s.matches(original)){return Err(io::Error::other("original source no longer matches"));}
            core::verify_tree_observed(original,&p.source,observer)?;
            if observer.cancelled(){return Err(io::Error::new(io::ErrorKind::Interrupted,"undo cancelled"));}
            if !p.expected.as_ref().is_some_and(|s|s.matches(&p.source)){return Err(io::Error::other("copy changed before recycle"));}
            core::recycle(&p.source).map(|_|None)
        }
        Action::Undo if p.target.is_some()=>core::move_path_observed(&p.source,dst()?,observer).map(Some),
        Action::Undo=>{
            let e=core::properties(&p.source)?;
            if e.kind==Kind::Directory && fs::read_dir(&p.source)?.next().is_some(){return Err(io::Error::other("undo refused: nonempty directory"));}
            if e.kind==Kind::File && e.size!=Some(0){return Err(io::Error::other("undo refused: nonempty file"));}
            // Only a recoverable delete. Linux fails safely rather than permanently deleting.
            core::recycle(&p.source).map(|_|None)
        }
    }
}
pub fn run(plan:Plan)->Record{run_observed(plan,&mut core::NoopObserver)}
pub fn run_observed(plan:Plan,observer:&mut dyn core::CopyObserver)->Record{
    let result=execute(&plan,observer);
    let target=match &result{Ok(Some(p))=>Some(p.clone()),_=>plan.target.clone()};
    let after=if result.is_ok(){target.as_ref().and_then(|p|Stamp::read(p).ok())}else{None};
    let reversible=after.is_some() && match plan.action{
        Action::CreateDir|Action::CreateFile|Action::Copy=>true,
        Action::Move=>plan.expected.as_ref().zip(after.as_ref()).is_some_and(|(a,b)|a.id==b.id),
        _=>false,
    };
    Record{when:SystemTime::now(),action:plan.action,source:plan.source,target,result:result.map(|_|()).map_err(|e|e.to_string()),before:plan.expected,after,reversible,intent:plan.intent,warning:None}
}
#[derive(Debug,Default)]pub struct History{records:VecDeque<Record>,active:VecDeque<Record>,redo:Vec<Record>}
impl History {
    pub fn push(&mut self,r:Record){
        if r.result.is_ok(){match r.intent{
            Intent::Normal=>{self.redo.clear();self.active.push_back(r.clone());}
            Intent::Undo=>{if let Some(orig)=self.active.pop_back(){self.redo.push(orig);}}
            Intent::Redo=>{self.redo.pop();self.active.push_back(r.clone());}
        }}
        self.records.push_back(r);while self.records.len()>512{self.records.pop_front();}
        while self.active.len()>512{self.active.pop_front();}if self.redo.len()>512{self.redo.remove(0);}
    }
    pub fn records(&self)->&VecDeque<Record>{&self.records}
    pub fn import_inspection_records(&mut self,records:Vec<Record>){for mut r in records{r.reversible=false;self.records.push_back(r);}while self.records.len()>512{self.records.pop_front();}}
    pub fn clear(&mut self){self.records.clear();self.active.clear();self.redo.clear();}
    pub fn undo_last(&self)->io::Result<Plan>{self.active.back().ok_or_else(||core::invalid("no completed operation"))?.undo_plan()}
    pub fn redo_last(&self)->io::Result<Plan>{
        let orig=self.redo.last().ok_or_else(||core::invalid("nothing to redo"))?;
        let mut p=match orig.action{
            Action::CreateDir|Action::CreateFile=>Plan::create(orig.source.clone(),orig.action==Action::CreateDir),
            Action::Copy|Action::Move=>{
                let old=orig.before.as_ref().ok_or_else(||core::invalid("missing source identity"))?;
                if !old.matches(&orig.source){return Err(io::Error::other("redo source changed"));}
                Plan::existing(orig.action,orig.source.clone(),orig.target.clone())?
            }
            _=>return Err(core::unsupported("redo not supported")),
        };
        p.intent=Intent::Redo;Ok(p)
    }
}
#[derive(Default)]struct Control{cancelled:AtomicBool,pause:AtomicBool,waiting:AtomicBool,gate:std::sync::Mutex<()>,changed:std::sync::Condvar}
#[derive(Clone,Default)]pub struct Cancel(Arc<Control>);
impl Cancel{
    pub fn cancel(&self){let _g=self.0.gate.lock().unwrap_or_else(|e|e.into_inner());self.0.cancelled.store(true,Ordering::Release);self.0.changed.notify_all();}
    pub fn requested(&self)->bool{self.0.cancelled.load(Ordering::Acquire)}
    pub fn pause(&self){let _g=self.0.gate.lock().unwrap_or_else(|e|e.into_inner());self.0.pause.store(true,Ordering::Release);}
    pub fn resume(&self){let _g=self.0.gate.lock().unwrap_or_else(|e|e.into_inner());self.0.pause.store(false,Ordering::Release);self.0.changed.notify_all();}
    pub fn pause_requested(&self)->bool{self.0.pause.load(Ordering::Acquire)}
    pub fn paused(&self)->bool{self.0.waiting.load(Ordering::Acquire)}
    /// Worker-only safe point. Status and cancellation remain nonblocking.
    /// No interruption of atomic rename, Shell recycle, or journal publication.
    pub fn checkpoint(&self)->bool{
        if !self.pause_requested(){return self.requested();}
        let mut g=self.0.gate.lock().unwrap_or_else(|e|e.into_inner());
        if self.pause_requested()&&!self.requested(){self.0.waiting.store(true,Ordering::Release);}
        while self.pause_requested()&&!self.requested(){g=self.0.changed.wait(g).unwrap_or_else(|e|e.into_inner());}
        self.0.waiting.store(false,Ordering::Release);
        self.requested()
    }
}
pub fn run_batch(plans:Vec<Plan>,cancel:&Cancel,mut emit:impl FnMut(usize,Record))->usize{
    run_batch_guarded(plans,cancel,false,&mut emit)
}
/// For group operations, a failed initial creation must prevent all dependent moves.
pub fn run_batch_guarded(plans:Vec<Plan>,cancel:&Cancel,guard_creation:bool,mut emit:impl FnMut(usize,Record))->usize{
    run_batch_observed(plans,cancel,guard_creation,&mut emit,|_,_|{})
}
pub fn run_batch_observed(plans:Vec<Plan>,cancel:&Cancel,guard_creation:bool,emit:impl FnMut(usize,Record),progress:impl FnMut(u64,u64))->usize{
    run_batch_journaled(plans,cancel,guard_creation,None,emit,progress)
}
pub fn run_batch_journaled(plans:Vec<Plan>,cancel:&Cancel,guard_creation:bool,journal:Option<&journal::Journal>,mut emit:impl FnMut(usize,Record),mut progress:impl FnMut(u64,u64))->usize{
    struct Observer<'a,F>{cancel:&'a Cancel,report:&'a mut F,last:std::time::Instant}
    impl<F:FnMut(u64,u64)>core::CopyObserver for Observer<'_,F>{
        fn cancelled(&self)->bool{self.cancel.checkpoint()}
        fn progress(&mut self,b:u64,t:u64){if b==t||self.last.elapsed()>=std::time::Duration::from_millis(100){(self.report)(b,t);self.last=std::time::Instant::now();}}
    }
    let mut observer=Observer{cancel,report:&mut progress,last:std::time::Instant::now()};
    let mut completed=0;
    let mut group:Option<(PathBuf,(u64,u64))>=None;
    for p in plans {
        if cancel.checkpoint(){break;}
        if guard_creation&&completed>0{
            let valid=group.as_ref().is_some_and(|(dir,id)|p.action==Action::Move
                &&p.target.as_ref().and_then(|x|x.parent()).and_then(|x|x.canonicalize().ok()).is_some_and(|parent|core::path_eq(&parent,dir))
                &&core::platform::identity(dir).is_ok_and(|actual|actual==*id));
            if !valid{break;}
        }
        let r=if let Some(j)=journal{
            match j.begin(&p){
                Ok(ticket)=>{let mut r=run_observed(p,&mut observer);if let Err(e)=j.finish(ticket,&r){r.warning=Some(format!("Filesystem operation completed with result shown; journal completion failed: {e}. Inspect recovery before retrying."));}r}
                Err(e)=>Record{when:SystemTime::now(),action:p.action,source:p.source,target:p.target,result:Err(format!("operation blocked: cannot write recovery intent: {e}")),before:p.expected,after:None,reversible:false,intent:p.intent,warning:None}
            }
        }else{run_observed(p,&mut observer)};
        completed+=1;
        if guard_creation&&completed==1&&r.action==Action::CreateDir&&r.result.is_ok(){
            group=r.target.as_ref().zip(r.after.as_ref()).map(|(p,s)|(p.clone(),s.id));
        }
        let abort=guard_creation&&completed==1&&group.is_none();
        emit(completed,r);
        if abort{break;}
    }
    completed
}
