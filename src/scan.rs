//! Bounded, cancellable read-only descendant enumeration shared by optional consumers.
//! Never follows reparse points, symlinks or traverses another filesystem.
use crate::{self as core,Entry,Kind,tasks::Cancel};
use std::{collections::HashSet,fs,io,path::{Path,PathBuf}};
#[derive(Debug,Clone,Copy)]
pub struct Limits{pub max_depth:usize,pub max_entries:usize,pub include_hidden:bool}
impl Default for Limits{fn default()->Self{Self{max_depth:64,max_entries:100_000,include_hidden:false}}}
#[derive(Debug,Default,Clone,PartialEq,Eq)]
pub struct Summary{pub visited:usize,pub files:usize,pub directories:usize,pub skipped_links:usize,pub skipped_devices:usize,pub skipped_hidden:usize,pub skipped_excluded:usize,pub errors:usize,pub depth_limited:usize,pub truncated:bool,pub cancelled:bool}
#[derive(Debug)]
pub struct Omission{pub path:PathBuf,pub reason:String}
pub fn walk(root:&Path,limits:Limits,cancel:&Cancel,visit:impl FnMut(&Entry,usize),omit:impl FnMut(Omission))->io::Result<Summary>{
    walk_filtered(root,limits,cancel,|_|true,visit,omit)
}
/// Reject an entry before visiting it or descending into its subtree.
pub fn walk_filtered(root:&Path,limits:Limits,cancel:&Cancel,mut include:impl FnMut(&Entry)->bool,mut visit:impl FnMut(&Entry,usize),mut omit:impl FnMut(Omission))->io::Result<Summary>{
    if !(1..=256).contains(&limits.max_depth)||!(1..=1_000_000).contains(&limits.max_entries){return Err(core::invalid("invalid scan limits"));}
    // Check leaf before canonicalization so direct symlink roots do not silently scan another tree.
    if core::properties(root)?.kind!=Kind::Directory{return Err(core::invalid("scan root must be a physical directory"));}
    let root=root.canonicalize()?;
    let id=core::platform::identity(&root)?;
    let mut seen=HashSet::from([id]);
    let mut frames=vec![(root.clone(),fs::read_dir(&root)?,0usize)];
    let mut summary=Summary::default();
    while let Some((parent,iter,depth))=frames.last_mut(){
        if cancel.requested(){summary.cancelled=true;break;}
        let Some(item)=iter.next()else{frames.pop();continue;};
        if summary.visited>=limits.max_entries{summary.truncated=true;break;}
        summary.visited+=1;
        let item=match item{Ok(x)=>x,Err(e)=>{summary.errors+=1;omit(Omission{path:parent.clone(),reason:e.to_string()});continue;}};
        let path=item.path();
        let entry=match item.metadata(){Ok(m)=>core::entry_from_metadata(path.clone(),m),Err(e)=>{summary.errors+=1;omit(Omission{path,reason:e.to_string()});continue;}};
        if entry.hidden&&!limits.include_hidden{summary.skipped_hidden+=1;continue;}
        if !include(&entry){summary.skipped_excluded+=1;continue;}
        let child_depth=*depth+1;
        match entry.kind {
            Kind::File=>{summary.files+=1;visit(&entry,child_depth);}
            Kind::Directory=>{
                match core::platform::identity(&entry.path){
                    Ok(identity) if identity.0!=id.0=>{summary.skipped_devices+=1;omit(Omission{path:entry.path,reason:"different filesystem".into()});}
                    Ok(identity) if seen.insert(identity)=>{
                        summary.directories+=1;visit(&entry,child_depth);
                        if child_depth<limits.max_depth{
                            match fs::read_dir(&entry.path){Ok(children)=>frames.push((entry.path,children,child_depth)),Err(e)=>{summary.errors+=1;omit(Omission{path:entry.path,reason:e.to_string()});}}
                        }else{summary.depth_limited+=1;}
                    }
                    Ok(_)=>{summary.skipped_links+=1;omit(Omission{path:entry.path,reason:"repeated directory identity".into()});}
                    Err(e)=>{summary.errors+=1;omit(Omission{path:entry.path,reason:e.to_string()});}
                }
            }
            _=>{summary.skipped_links+=1;omit(Omission{path:entry.path,reason:"link, reparse point or special file".into()});}
        }
    }
    Ok(summary)
}
