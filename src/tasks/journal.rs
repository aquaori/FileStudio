//! Write-ahead records: durable intent before mutation, durable result after it.
//! Recovery never automatically repeats or destroys a filesystem operation.
use super::{Action,Intent,Plan,Record,Stamp};
use crate::{self as core,Kind};
use std::{fs,io::{self,Read,Write},path::{Path,PathBuf},ffi::{OsStr,OsString},time::{SystemTime,UNIX_EPOCH,Duration},sync::atomic::{AtomicU64,Ordering}};
const LIMIT:usize=512*1024;
static SERIAL:AtomicU64=AtomicU64::new(0);
#[derive(Clone,Debug)]pub struct Journal{root:PathBuf}
#[derive(Debug)]pub struct Ticket{key:String}
#[derive(Clone,Debug)]pub struct Pending{pub key:String,pub plan:Plan,pub when:SystemTime}
#[derive(Default,Debug)]pub struct Recovery{pub records:Vec<Record>,pub pending:Vec<Pending>,pub unreadable:usize}
struct Enc(Vec<u8>);
impl Enc{
    fn byte(&mut self,n:u8){self.0.push(n);}
    fn u64(&mut self,n:u64){self.0.extend_from_slice(&n.to_le_bytes());}
    fn time(&mut self,t:SystemTime){let before=t<UNIX_EPOCH;self.byte(before as u8);let d=if before{UNIX_EPOCH.duration_since(t)}else{t.duration_since(UNIX_EPOCH)}.unwrap_or_default();self.u64(d.as_secs());self.u64(d.subsec_nanos() as u64);}
    fn os(&mut self,s:&OsStr)->io::Result<()>{
        #[cfg(windows)]let b={use std::os::windows::ffi::OsStrExt;s.encode_wide().flat_map(u16::to_le_bytes).collect::<Vec<_>>()};
        #[cfg(unix)]let b={use std::os::unix::ffi::OsStrExt;s.as_bytes().to_vec()};
        #[cfg(not(any(windows,unix)))]let b=s.to_string_lossy().as_bytes().to_vec();
        if b.len()>65536{return Err(core::invalid("journal field too large"));}
        self.u64(b.len() as u64);self.0.extend_from_slice(&b);if self.0.len()>LIMIT{return Err(core::invalid("journal record too large"));}Ok(())
    }
    fn path(&mut self,p:&Path)->io::Result<()>{self.os(p.as_os_str())}
    fn optional_path(&mut self,p:Option<&Path>)->io::Result<()>{self.byte(p.is_some() as u8);if let Some(p)=p{self.path(p)?;}Ok(())}
    fn stamp(&mut self,s:Option<&Stamp>){
        self.byte(s.is_some() as u8);if let Some(s)=s{self.u64(s.id.0);self.u64(s.id.1);self.byte(match s.kind{Kind::Directory=>0,Kind::File=>1,Kind::Link=>2,Kind::Other=>3});
            self.byte(s.size.is_some() as u8);if let Some(n)=s.size{self.u64(n);}
            self.byte(s.modified.is_some() as u8);if let Some(t)=s.modified{self.time(t);}
        }
    }
    fn action(&mut self,a:Action){self.byte(match a{Action::CreateFile=>0,Action::CreateDir=>1,Action::Copy=>2,Action::Move=>3,Action::Recycle=>4,Action::PermanentDelete=>5,Action::Undo=>6,Action::UndoCopy=>7,Action::PublishGenerated=>8,Action::GenerateStaging=>9});}
    fn intent(&mut self,i:Intent){self.byte(match i{Intent::Normal=>0,Intent::Undo=>1,Intent::Redo=>2});}
}
struct Dec<'a>{b:&'a[u8],at:usize}
impl<'a>Dec<'a>{
    fn take(&mut self,n:usize)->io::Result<&'a[u8]>{let end=self.at.checked_add(n).ok_or_else(||core::invalid("journal overflow"))?;let s=self.b.get(self.at..end).ok_or_else(||core::invalid("truncated journal"))?;self.at=end;Ok(s)}
    fn byte(&mut self)->io::Result<u8>{Ok(self.take(1)?[0])}
    fn flag(&mut self)->io::Result<bool>{match self.byte()?{0=>Ok(false),1=>Ok(true),_=>Err(core::invalid("invalid journal flag"))}}
    fn u64(&mut self)->io::Result<u64>{Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))}
    fn time(&mut self)->io::Result<SystemTime>{let before=self.flag()?;let secs=self.u64()?;let nanos=self.u64()?;if nanos>=1_000_000_000{return Err(core::invalid("invalid journal time"));}
        let d=Duration::new(secs,nanos as u32);(if before{UNIX_EPOCH.checked_sub(d)}else{UNIX_EPOCH.checked_add(d)}).ok_or_else(||core::invalid("invalid journal time"))}
    fn os(&mut self)->io::Result<OsString>{let n=self.u64()?;if n>65536{return Err(core::invalid("oversized journal string"));}let b=self.take(n as usize)?;
        #[cfg(windows)]{use std::os::windows::ffi::OsStringExt;if b.len()%2!=0{return Err(core::invalid("invalid UTF-16 journal"));}let w=b.chunks_exact(2).map(|x|u16::from_le_bytes([x[0],x[1]])).collect::<Vec<_>>();if w.contains(&0){return Err(core::invalid("NUL in journal"));}Ok(OsString::from_wide(&w))}
        #[cfg(unix)]{use std::os::unix::ffi::OsStringExt;if b.contains(&0){return Err(core::invalid("NUL in journal"));}Ok(OsString::from_vec(b.to_vec()))}
        #[cfg(not(any(windows,unix)))]{Ok(OsString::from(String::from_utf8_lossy(b).into_owned()))}
    }
    fn path(&mut self)->io::Result<PathBuf>{let p=PathBuf::from(self.os()?);if !p.is_absolute(){return Err(core::invalid("non-absolute journal path"));}Ok(p)}
    fn optional_path(&mut self)->io::Result<Option<PathBuf>>{if self.flag()?{Ok(Some(self.path()?))}else{Ok(None)}}
    fn stamp(&mut self)->io::Result<Option<Stamp>>{if !self.flag()?{return Ok(None);}let id=(self.u64()?,self.u64()?);let kind=match self.byte()?{0=>Kind::Directory,1=>Kind::File,2=>Kind::Link,3=>Kind::Other,_=>return Err(core::invalid("invalid stamp kind"))};
        let size=if self.flag()?{Some(self.u64()?)}else{None};let modified=if self.flag()?{Some(self.time()?)}else{None};Ok(Some(Stamp{id,kind,size,modified}))}
    fn action(&mut self)->io::Result<Action>{match self.byte()?{0=>Ok(Action::CreateFile),1=>Ok(Action::CreateDir),2=>Ok(Action::Copy),3=>Ok(Action::Move),4=>Ok(Action::Recycle),5=>Ok(Action::PermanentDelete),6=>Ok(Action::Undo),7=>Ok(Action::UndoCopy),8=>Ok(Action::PublishGenerated),9=>Ok(Action::GenerateStaging),_=>Err(core::invalid("unknown journal action"))}}
    fn intent(&mut self)->io::Result<Intent>{match self.byte()?{0=>Ok(Intent::Normal),1=>Ok(Intent::Undo),2=>Ok(Intent::Redo),_=>Err(core::invalid("unknown journal intent"))}}
    fn end(&self)->io::Result<()>{if self.at==self.b.len(){Ok(())}else{Err(core::invalid("trailing journal data"))}}
}
fn read(path:&Path)->io::Result<Vec<u8>>{
    let m=fs::symlink_metadata(path)?;if core::kind(&m)!=Kind::File||m.len()>LIMIT as u64{return Err(core::invalid("invalid journal file"));}
    let mut bytes=Vec::new();fs::File::open(path)?.take((LIMIT+1) as u64).read_to_end(&mut bytes)?;if bytes.len()>LIMIT{return Err(core::invalid("journal record exceeds limit"));}Ok(bytes)
}
fn decode<'a>(b:&'a[u8],magic:&[u8])->io::Result<Dec<'a>>{if !b.starts_with(magic){return Err(core::invalid("invalid journal signature"));}Ok(Dec{b,at:magic.len()})}
fn atomic(path:&Path,b:&[u8])->io::Result<()>{
    let parent=core::parent_of(path)?;let stage=core::stage(parent)?;let temp=stage.0.join("journal.bin");
    let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;f.write_all(b)?;f.sync_all()?;drop(f);core::publish(&temp,path)
}
fn full(p:&Path)->io::Result<PathBuf>{if p.is_absolute(){Ok(p.to_owned())}else{Ok(std::env::current_dir()?.join(p))}}
impl Journal{
    pub fn new(root:PathBuf)->Self{Self{root}}
    pub fn root(&self)->&Path{&self.root}
    fn paths(&self,key:&str)->(PathBuf,PathBuf){(self.root.join(format!("{key}.plan")),self.root.join(format!("{key}.done")))}
    pub fn begin(&self,plan:&Plan)->io::Result<Ticket>{
        fs::create_dir_all(&self.root)?;
        if core::kind(&fs::symlink_metadata(&self.root)?)!=Kind::Directory{return Err(core::invalid("journal root is not a real directory"));}
        let now=SystemTime::now();let mut e=Enc(b"FSPLAN\x01".to_vec());e.time(now);e.action(plan.action);e.intent(plan.intent);e.path(&full(&plan.source)?)?;
        let target=plan.target.as_ref().map(|p|full(p)).transpose()?;e.optional_path(target.as_deref())?;
        e.stamp(plan.expected.as_ref());e.stamp(plan.reference.as_ref());e.byte(plan.recursive as u8);
        let key=format!("{:032x}-{:08x}-{:016x}",now.duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos(),std::process::id(),SERIAL.fetch_add(1,Ordering::Relaxed));
        let (p,_)=self.paths(&key);atomic(&p,&e.0)?;Ok(Ticket{key})
    }
    pub fn finish(&self,ticket:Ticket,record:&Record)->io::Result<()>{
        let mut e=Enc(b"FSDONE\x01".to_vec());e.time(record.when);e.action(record.action);e.intent(record.intent);
        e.path(&full(&record.source)?)?;let target=record.target.as_ref().map(|p|full(p)).transpose()?;e.optional_path(target.as_deref())?;
        e.byte(record.result.is_ok() as u8);if let Err(s)=&record.result{e.os(OsStr::new(s))?;}e.stamp(record.before.as_ref());e.stamp(record.after.as_ref());
        let (_,p)=self.paths(&ticket.key);atomic(&p,&e.0)
    }
    fn plan(&self,key:&str)->io::Result<Pending>{
        let (p,_)=self.paths(key);let b=read(&p)?;let mut d=decode(&b,b"FSPLAN\x01")?;
        let when=d.time()?;let action=d.action()?;let intent=d.intent()?;let source=d.path()?;let target=d.optional_path()?;let expected=d.stamp()?;let reference=d.stamp()?;let recursive=d.flag()?;d.end()?;
        Ok(Pending{key:key.into(),plan:Plan{action,intent,source,target,expected,reference,recursive},when})
    }
    fn record(&self,key:&str)->io::Result<Record>{
        let (_,p)=self.paths(key);let b=read(&p)?;let mut d=decode(&b,b"FSDONE\x01")?;
        let when=d.time()?;let action=d.action()?;let intent=d.intent()?;let source=d.path()?;let target=d.optional_path()?;
        let result=if d.flag()?{Ok(())}else{Err(d.os()?.to_string_lossy().into_owned())};let before=d.stamp()?;let after=d.stamp()?;d.end()?;
        // Historical records are inspectable after restart. No cross-session undo
        // chain is inferred from interleaved windows or an incomplete journal.
        Ok(Record{when,action,intent,source,target,result,before,after,reversible:false,warning:None})
    }
    fn keys(&self)->io::Result<Vec<String>>{
        let iter=match fs::read_dir(&self.root){Ok(x)=>x,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(Vec::new()),Err(e)=>return Err(e)};
        let mut keys=Vec::new();for item in iter{let item=item?;let name=item.file_name();let Some(s)=name.to_str()else{continue;};
            if let Some(k)=s.strip_suffix(".plan"){if k.len()<=64&&k.bytes().all(|c|c.is_ascii_hexdigit()||c==b'-'){keys.push(k.to_owned());}}
            if keys.len()>100_000{return Err(core::invalid("journal exceeds inspection limit; export or clear completed records"));}
        }keys.sort();Ok(keys)
    }
    pub fn load(&self)->io::Result<Recovery>{
        let mut out=Recovery::default();
        for key in self.keys()?{
            let p=match self.plan(&key){Ok(p)=>p,Err(_)=>{out.unreadable+=1;continue;}};
            match self.record(&key){
                Ok(r) if r.action==p.plan.action&&r.source==p.plan.source=>{out.records.push(r);if out.records.len()>512{out.records.remove(0);}},
                Err(e) if e.kind()==io::ErrorKind::NotFound=>out.pending.push(p),
                _=>{out.unreadable+=1;out.pending.push(p);}
            }
        }Ok(out)
    }
    /// Clear completed history only. Pending entries are never deleted by this operation.
    pub fn clear_completed(&self)->io::Result<usize>{
        let mut n=0;for key in self.keys()?{
            if let (Ok(p),Ok(r))=(self.plan(&key),self.record(&key)){if p.plan.action==r.action&&p.plan.source==r.source{
                let (plan,done)=self.paths(&key);fs::remove_file(plan)?;fs::remove_file(done)?;n+=1;
            }}
        }Ok(n)
    }
}
impl Pending{
    pub fn inspect(&self)->String{
        if self.plan.action==Action::GenerateStaging{
            let same=core::platform::identity(&self.plan.source).ok().zip(self.plan.expected.as_ref()).is_some_and(|(id,s)|id==s.identity());
            return format!("Generated staging (inspection only)\n{}\nStaging identity confirmed: {}\nPlanned output: {}\nNo automatic publication or deletion.",self.plan.source.display(),same,self.plan.target.as_ref().map(|p|p.display().to_string()).unwrap_or_default());
        }
        let source=match fs::symlink_metadata(&self.plan.source){Ok(_)=>if self.plan.expected.as_ref().is_some_and(|s|s.matches(&self.plan.source)){"present (same recorded identity)"}else{"present (identity not confirmed)"},Err(e) if e.kind()==io::ErrorKind::NotFound=>"missing",Err(_)=>"unavailable"};
        let dest=self.plan.target.as_ref().map(|p|match fs::symlink_metadata(p){Ok(_)=>"present",Err(e) if e.kind()==io::ErrorKind::NotFound=>"missing",Err(_)=>"unavailable"}).unwrap_or("n/a");
        let mut s=format!("{:?}\n{}\nSource: {source}; destination: {dest}",self.plan.action,self.plan.source.display());
        if let Some(p)=&self.plan.target{s.push_str(&format!("\nTarget: {}",p.display()));for stage in matching_stages(&self.plan.source,p).unwrap_or_default(){s.push_str(&format!("\nRetained staging: {}",stage.display()));}}
        s
    }
}
pub(crate) fn stage_marker(stage:&Path,source:&Path,target:&Path)->io::Result<()>{
    let mut e=Enc(b"FSSTAGE\x01".to_vec());e.path(source)?;e.path(target)?;
    let mut f=fs::OpenOptions::new().create_new(true).write(true).open(stage.join("intent.bin"))?;f.write_all(&e.0)?;f.sync_all()
}
pub fn matching_stages(source:&Path,target:&Path)->io::Result<Vec<PathBuf>>{
    let mut out=Vec::new();let source=source.canonicalize().unwrap_or_else(|_|source.to_owned());
    let parent=core::parent_of(target)?.canonicalize()?;let target=parent.join(target.file_name().ok_or_else(||core::invalid("missing target name"))?);
    for e in fs::read_dir(parent)?.take(100_000){
        let e=e?;if !e.file_name().to_string_lossy().starts_with(".filestudio-stage-"){continue;}
        let path=e.path();if core::kind(&fs::symlink_metadata(&path)?)!=Kind::Directory{continue;}
        let Ok(bytes)=read(&path.join("intent.bin"))else{continue;};let Ok(mut d)=decode(&bytes,b"FSSTAGE\x01")else{continue;};
        if let (Ok(a),Ok(b))=(d.path(),d.path()){if d.end().is_ok()&&core::path_eq(&a,&source)&&core::path_eq(&b,&target){out.push(path);}}
    }Ok(out)
}
