//! Shared operation admission for native and alternate frontends and official extensions.
//! No overwrite policy is intentionally supported until backup/recovery is certified.
use crate::{self as core, tasks::{self, Action, Cancel, Plan, Record, Stamp, journal::Journal}, Kind};
use std::{collections::HashSet, ffi::OsString, fs, io, path::{Path,PathBuf}};

pub const MAX_BATCH: usize=10_000;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Collision { Reject, Skip, KeepBoth }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Transfer { Copy, Move }
#[derive(Debug,Clone)]
pub struct Preview { pub source:PathBuf, pub destination:PathBuf, pub existing:bool, pub skipped:bool }
struct Item { plan:Plan, preview:Preview }
/// Private plans prevent a caller from editing the confirmed target after preview.
pub struct PreparedTransfer {
    items:Vec<Item>, directory:PathBuf, directory_id:(u64,u64),kind:Transfer,collision:Collision,
}
#[derive(Debug,Default)]
pub struct Outcome {
    pub records:Vec<Record>, pub skipped:Vec<Preview>, pub unstarted:usize,
    pub stopped_reason:Option<String>,
}
fn reservation_key(p:&Path)->OsString {
    #[cfg(windows)] { OsString::from(p.to_string_lossy().to_lowercase()) }
    #[cfg(not(windows))] { p.as_os_str().to_owned() }
}
fn exists(p:&Path)->io::Result<bool> {
    match fs::symlink_metadata(p) {
        Ok(_)=>Ok(true),
        Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(false),
        Err(e)=>Err(e),
    }
}
fn free_name(dir:&Path, name:&std::ffi::OsStr, directory:bool, reserved:&HashSet<OsString>)->io::Result<PathBuf> {
    let p=Path::new(name);
    let (stem,ext)=if directory {(name,None)} else {(p.file_stem().unwrap_or(name),p.extension())};
    for n in 2..=10_000 {
        let mut candidate=stem.to_owned();candidate.push(format!(" ({n})"));
        if let Some(ext)=ext {candidate.push(".");candidate.push(ext);}
        core::validate_name(&candidate)?;
        let target=dir.join(candidate);
        if !reserved.contains(&reservation_key(&target))&&!exists(&target)? {return Ok(target);}
    }
    Err(io::Error::other("no free keep-both file name"))
}
impl PreparedTransfer {
    pub fn prepare(paths:&[PathBuf],directory:&Path,kind:Transfer,collision:Collision)->io::Result<Self> {
        if paths.is_empty()||paths.len()>MAX_BATCH {return Err(core::invalid("invalid transfer count"));}
        let directory=directory.canonicalize()?;
        if core::properties(&directory)?.kind!=Kind::Directory{return Err(core::invalid("destination must be a real directory"));}
        let directory_id=core::platform::identity(&directory)?;
        // Shared normalization rejects roots, links, duplicate and nested selections.
        let clipboard=core::Clipboard::new(core::ClipboardMode::Copy,paths.to_vec())?;
        let mut items=Vec::new();
        let mut reserved=HashSet::new();
        for source in clipboard.paths() {
            let info=core::properties(source)?;
            let name=source.file_name().ok_or_else(||core::invalid("missing source name"))?;
            let mut dest=directory.join(name);
            if info.kind==Kind::Directory&&directory.ancestors().any(|a|core::path_eq(a,source)){
                return Err(core::invalid("cannot transfer a directory into itself"));
            }
            let existing=exists(&dest)?||reserved.contains(&reservation_key(&dest));
            let same=core::path_eq(source,&dest);
            let mut skipped=false;
            if existing||same {
                match collision {
                    Collision::Reject=>return Err(io::Error::new(io::ErrorKind::AlreadyExists,format!("destination occupied: {}",dest.display()))),
                    Collision::Skip=>skipped=true,
                    Collision::KeepBoth=>dest=free_name(&directory,name,info.kind==Kind::Directory,&reserved)?,
                }
            }
            if !skipped{reserved.insert(reservation_key(&dest));}
            let mut plan=Plan::existing(match kind{Transfer::Copy=>Action::Copy,Transfer::Move=>Action::Move},source.clone(),Some(dest.clone()))?;
            let original=clipboard.stamps.get(source).ok_or_else(||core::invalid("missing original selection stamp"))?;
            if !original.matches(source){return Err(io::Error::other("source changed during transfer planning"));}
            plan.expected=Some(original.clone());
            items.push(Item{plan,preview:Preview{source:source.clone(),destination:dest,existing,skipped}});
        }
        Ok(Self{items,directory,directory_id,kind,collision})
    }
    pub fn preview(&self)->impl Iterator<Item=&Preview> { self.items.iter().map(|item|&item.preview) }
    pub fn recovery_metadata(&self)->(&Path,(u64,u64),Transfer,Collision){(&self.directory,self.directory_id,self.kind,self.collision)}
    pub fn recovery_stamps(&self)->impl Iterator<Item=String>+'_ {self.items.iter().map(|i|i.plan.expected.as_ref().map(Stamp::fingerprint).unwrap_or_default())}
    /// Only certify a denominator for regular-file copies. Moves can be
    /// metadata-only; directory traversal and stream changes are not fixed
    /// by the top-level stamp. Never guess a byte denominator for those.
    pub fn regular_copy_sizes(&self,cancel:&Cancel)->Option<Vec<u64>>{
        if self.kind!=Transfer::Copy{return None;}
        self.items.iter().map(|item|{
            if cancel.checkpoint(){return None;}
            if item.preview.skipped{return Some(0);}
            if !item.plan.expected.as_ref()?.matches(&item.plan.source){return None;}
            let e=core::properties(&item.plan.source).ok()?;
            if e.kind!=Kind::File{return None;}
            let size=e.size?;
            #[cfg(windows)] let size=size.checked_add(core::platform::named_stream_bytes(&item.plan.source).ok()?)?;
            Some(size)
        }).collect()
    }
    /// Consumes the approved operation. No automatic retry/overwrite if a new collision appears.
    pub fn execute(self,journal:&Journal,cancel:&Cancel,progress:impl FnMut(usize,u64,u64))->Outcome{
        self.execute_tracked(journal,cancel,progress,|_,_|Ok(()),|_,_|Ok(()))
    }
    /// A durable admission callback must succeed before any item can mutate the
    /// filesystem. Completion is reported only after the operation journal.
    /// A missing completion is uncertain, never automatically replayable.
    pub fn execute_tracked(self,journal:&Journal,cancel:&Cancel,mut progress:impl FnMut(usize,u64,u64),mut before:impl FnMut(usize,&Preview)->io::Result<()>,mut after:impl FnMut(usize,Option<&Record>)->io::Result<()>)->Outcome{
        let mut out=Outcome::default();
        let total=self.items.len();
        for (i,item) in self.items.into_iter().enumerate(){
            if cancel.checkpoint(){out.unstarted=total-i;out.stopped_reason=Some("cancelled".into());break;}
            let same_directory=self.directory.canonicalize().is_ok_and(|p|core::path_eq(&p,&self.directory))
                &&core::platform::identity(&self.directory).is_ok_and(|id|id==self.directory_id);
            if !same_directory{out.unstarted=total-i;out.stopped_reason=Some("destination directory changed; replan".into());break;}
            if let Err(e)=before(i,&item.preview){out.unstarted=total-i;out.stopped_reason=Some(format!("queue admission failed: {e}"));break;}
            if item.preview.skipped{
                out.skipped.push(item.preview);
                if let Err(e)=after(i,None){out.unstarted=total-i-1;out.stopped_reason=Some(format!("queue checkpoint failed: {e}"));break;}
                continue;
            }
            let count=tasks::run_batch_journaled(vec![item.plan],cancel,false,Some(journal),|_,r|out.records.push(r),|b,t|progress(i,b,t));
            if count==0 {out.unstarted=total-i;out.stopped_reason=Some("cancelled".into());break;}
            if let Err(e)=after(i,out.records.last()){out.unstarted=total-i-1;out.stopped_reason=Some(format!("queue checkpoint failed: {e}"));break;}
        }
        out
    }
}
/// Immutable identity token for a UI selection. Restoration is identity-based and refuses
/// a same-name replacement. Capture on selection change, not immediately before deletion.
#[derive(Debug,Clone)]
pub struct Selected { pub path:PathBuf, stamp:Stamp }
impl Selected {
    pub fn capture(path:&Path)->io::Result<Self>{let p=core::target(path)?;let stamp=Stamp::read(&p)?;Ok(Self{path:p,stamp})}
    pub fn unchanged(&self)->bool{self.stamp.matches(&self.path)}
    pub fn fingerprint(&self)->String{self.stamp.fingerprint()}
    /// Restore only visible, unchanged objects. A renamed object can be
    /// restored by identity, but a same-name replacement or ambiguous hard
    /// link cannot inherit the old selection.
    pub fn restore(&self,visible:&[core::Entry])->io::Result<Option<Self>>{
        if visible.len()>200_000{return Err(core::invalid("selection restoration budget exceeded"));}
        let mut candidate=None;let mut ambiguous=false;
        for e in visible{
            if !self.stamp.matches_entry_metadata(e){continue;}
            if !self.stamp.matches(&e.path){continue;}
            let p=core::target(&e.path)?;
            if core::path_eq(&p,&self.path){return Ok(Some(Self{path:p,stamp:self.stamp.clone()}));}
            if candidate.is_some(){ambiguous=true;}else{candidate=Some(Self{path:p,stamp:self.stamp.clone()});}
        }
        Ok(if ambiguous{None}else{candidate})
    }
    pub fn plan(&self,action:Action,destination:Option<PathBuf>)->io::Result<Plan>{
        if !self.unchanged(){return Err(io::Error::other("selected object changed; refresh selection"));}
        let mut p=Plan::existing(action,self.path.clone(),destination)?;
        p.expected=Some(self.stamp.clone());Ok(p)
    }
}
