//! Shared basic operation plans, per-item results, bounded history and conservative undo.
use crate::{self as core,Kind};
use std::{collections::VecDeque,fs,io,path::{Path,PathBuf},sync::{Arc,atomic::{AtomicBool,Ordering}},time::SystemTime};

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Stamp { id:(u64,u64),kind:Kind,size:Option<u64>,modified:Option<SystemTime> }
impl Stamp {
    pub fn read(p:&Path)->io::Result<Self>{let e=core::properties(p)?;if !matches!(e.kind,Kind::File|Kind::Directory){return Err(core::unsupported("not a regular item"));}
        Ok(Self{id:core::platform::identity(p)?,kind:e.kind,size:e.size,modified:e.modified})}
    pub fn matches(&self,p:&Path)->bool{Self::read(p).is_ok_and(|x| x==*self)}
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub enum Action{CreateFile,CreateDir,Copy,Move,Recycle,PermanentDelete,Undo}
#[derive(Debug,Clone)]
pub struct Plan{pub action:Action,pub source:PathBuf,pub target:Option<PathBuf>,pub expected:Option<Stamp>,pub recursive:bool}
impl Plan {
    pub fn create(p:PathBuf,directory:bool)->Self{Self{action:if directory{Action::CreateDir}else{Action::CreateFile},source:p,target:None,expected:None,recursive:false}}
    pub fn existing(action:Action,source:PathBuf,target:Option<PathBuf>)->io::Result<Self>{
        let source=source.canonicalize_parent_only()?;
        let expected=Some(Stamp::read(&source)?);
        if !matches!(action,Action::Copy|Action::Move|Action::Recycle|Action::PermanentDelete){return Err(core::invalid("invalid existing-object operation"));}
        Ok(Self{action,source,target,expected,recursive:false})
    }
}
trait CanonicalParent { fn canonicalize_parent_only(&self)->io::Result<PathBuf>; }
impl CanonicalParent for PathBuf{fn canonicalize_parent_only(&self)->io::Result<PathBuf>{let name=self.file_name().ok_or_else(||core::invalid("root cannot be mutated"))?;Ok(core::parent_of(self)?.canonicalize()?.join(name))}}
#[derive(Debug,Clone)]pub struct Record {
    pub when:SystemTime,pub action:Action,pub source:PathBuf,pub target:Option<PathBuf>,
    pub result:Result<(),String>,pub after:Option<Stamp>,pub reversible:bool
}
impl Record{
    pub fn undo_plan(&self)->io::Result<Plan>{
        if !self.reversible||self.result.is_err(){return Err(core::unsupported("operation has no verified undo"));}
        let p=self.target.as_ref().ok_or_else(||core::invalid("missing target"))?;
        let stamp=self.after.as_ref().ok_or_else(||core::invalid("missing file identity"))?;
        if !stamp.matches(p){return Err(io::Error::other("undo refused: target changed"));}
        match self.action {
            Action::Move=>Ok(Plan{action:Action::Undo,source:p.clone(),target:Some(self.source.clone()),expected:Some(stamp.clone()),recursive:false}),
            Action::CreateDir|Action::CreateFile=>{
                if stamp.kind==Kind::Directory && fs::read_dir(p)?.next().is_some(){return Err(io::Error::other("undo refused: directory not empty"));}
                if stamp.kind==Kind::File && stamp.size!=Some(0){return Err(io::Error::other("undo refused: file no longer empty"));}
                Ok(Plan{action:Action::Undo,source:p.clone(),target:None,expected:Some(stamp.clone()),recursive:false})
            }
            _=>Err(core::unsupported("undo not implemented for this operation"))
        }
    }
}
fn execute(p:&Plan)->io::Result<Option<PathBuf>>{
    if let Some(expected)=&p.expected{if !expected.matches(&p.source){return Err(io::Error::other("source changed since operation was planned"));}}
    let dst=||p.target.as_ref().ok_or_else(||core::invalid("missing destination"));
    match p.action{
        Action::CreateFile=>core::create_file(&p.source).map(Some),
        Action::CreateDir=>core::create_directory(&p.source).map(Some),
        Action::Copy=>core::copy_path(&p.source,dst()?).map(Some),
        Action::Move=>core::move_path(&p.source,dst()?).map(Some),
        Action::Recycle=>core::recycle(&p.source).map(|_|None),
        Action::PermanentDelete=>core::delete_permanent(&p.source,p.recursive).map(|_|None),
        Action::Undo if p.target.is_some()=>core::move_path(&p.source,dst()?).map(Some),
        Action::Undo=>{
            let e=core::properties(&p.source)?;
            if e.kind==Kind::Directory && fs::read_dir(&p.source)?.next().is_some(){return Err(io::Error::other("undo refused: nonempty directory"));}
            if e.kind==Kind::File && e.size!=Some(0){return Err(io::Error::other("undo refused: nonempty file"));}
            // Only a recoverable delete. Linux fails safely rather than permanently deleting.
            core::recycle(&p.source).map(|_|None)
        }
    }
}
pub fn run(plan:Plan)->Record{
    let result=execute(&plan);
    let target=match &result{Ok(Some(p))=>Some(p.clone()),_=>plan.target.clone()};
    let after=if result.is_ok(){target.as_ref().and_then(|p|Stamp::read(p).ok())}else{None};
    let reversible=after.is_some() && match plan.action{
        Action::CreateDir|Action::CreateFile=>true,
        Action::Move=>plan.expected.as_ref().zip(after.as_ref()).is_some_and(|(a,b)|a.id==b.id),
        _=>false,
    };
    Record{when:SystemTime::now(),action:plan.action,source:plan.source,target,result:result.map(|_|()).map_err(|e|e.to_string()),after,reversible}
}
#[derive(Debug,Default)]pub struct History{records:VecDeque<Record>}
impl History {
    pub fn push(&mut self,r:Record){self.records.push_back(r);while self.records.len()>512{self.records.pop_front();}}
    pub fn records(&self)->&VecDeque<Record>{&self.records}
    // Only the last successful operation can be undone, never skip intervening mutations.
    pub fn undo_last(&self)->io::Result<Plan>{self.records.iter().rev().find(|r|r.result.is_ok()).ok_or_else(||core::invalid("no completed operation"))?.undo_plan()}
}
#[derive(Clone,Default)]pub struct Cancel(Arc<AtomicBool>);
impl Cancel{pub fn cancel(&self){self.0.store(true,Ordering::Release);}pub fn requested(&self)->bool{self.0.load(Ordering::Acquire)}}
pub fn run_batch(plans:Vec<Plan>,cancel:&Cancel,mut emit:impl FnMut(usize,Record))->usize{
    run_batch_guarded(plans,cancel,false,&mut emit)
}
/// For group operations, a failed initial creation must prevent all dependent moves.
pub fn run_batch_guarded(plans:Vec<Plan>,cancel:&Cancel,guard_creation:bool,mut emit:impl FnMut(usize,Record))->usize{
    let mut completed=0;
    for p in plans {
        if cancel.requested(){break;}
        let r=run(p);completed+=1;
        let abort=guard_creation&&completed==1&&(r.action!=Action::CreateDir||r.result.is_err());
        emit(completed,r);
        if abort{break;}
    }
    completed
}
