//! Physical path navigation helpers and bounded, privacy-aware location history.
use std::{ffi::OsStr,io,path::{Path,PathBuf}};
#[derive(Debug,Clone,Copy,PartialEq,Eq,Default)]
pub enum Shape{#[default]Explorer,Finder,Studio}
#[derive(Debug,Clone,Copy,PartialEq,Eq,Default)]
pub enum Startup{#[default]Home,LastSession,Folder}
#[derive(Debug,Clone,Default)]
pub struct Preferences{
    pub shape:Shape,pub startup:Startup,pub startup_folder:Option<PathBuf>,
    pub remember_recent:bool,pub favorites:Vec<PathBuf>,pub recent:Vec<PathBuf>,
    pub chinese:bool,
}
impl Preferences{
    pub fn pin(&mut self,path:&Path)->io::Result<bool>{
        let p=path.canonicalize()?;if !p.is_dir(){return Err(crate::invalid("favorite must be a directory"));}
        if self.favorites.iter().any(|x|crate::path_eq(x,&p)){return Ok(false);}
        if self.favorites.len()>=128{return Err(crate::invalid("favorite limit reached"));}
        self.favorites.push(p);Ok(true)
    }
    pub fn unpin(&mut self,path:&Path)->bool{let n=self.favorites.len();self.favorites.retain(|p|!crate::path_eq(p,path));n!=self.favorites.len()}
    pub fn visit(&mut self,path:&Path){
        if !self.remember_recent||!path.is_absolute(){return;}
        self.recent.retain(|p|!crate::path_eq(p,path));self.recent.insert(0,path.to_owned());self.recent.truncate(128);
    }
    pub fn forget(&mut self,path:&Path){self.recent.retain(|p|!crate::path_eq(p,path));}
    pub fn clear_recent(&mut self){self.recent.clear();}
}
/// The path itself is never interpreted as a shell command.
pub fn crumbs(path:&Path)->Vec<PathBuf>{
    let mut out=path.ancestors().filter(|p|!p.as_os_str().is_empty()).map(Path::to_owned).collect::<Vec<_>>();
    out.reverse();out
}
pub fn path_name(p:&Path)->&OsStr{p.file_name().unwrap_or(p.as_os_str())}
/// Simple filename glob, bounded O(pattern_len * name_len), Unicode scalar based.
/// '*' and '?' are operators; everything else, including '[' and ']', is literal.
pub fn glob_match(pattern:&str,name:&str)->bool{
    if pattern.len()>4096||name.len()>65536{return false;}
    let text=name.to_lowercase().chars().collect::<Vec<_>>();let pat=pattern.to_lowercase().chars().collect::<Vec<_>>();
    let mut previous=vec![false;text.len()+1];previous[0]=true;
    for c in pat{let mut next=vec![false;text.len()+1];if c=='*'{next[0]=previous[0];}
        for i in 1..=text.len(){next[i]=if c=='*'{previous[i]||next[i-1]}else{previous[i-1]&&(c=='?'||c==text[i-1])};}previous=next;
    }previous[text.len()]
}
pub fn matching_paths(entries:&[crate::Entry],pattern:&str)->Vec<PathBuf>{
    entries.iter().filter(|e|glob_match(pattern,&e.name.to_string_lossy())).map(|e|e.path.clone()).collect()
}
pub fn relative_name(base:&Path,path:&Path)->io::Result<PathBuf>{
    path.strip_prefix(base).map(Path::to_owned).map_err(|_|crate::invalid("item is not inside current folder"))
}

/// A bounded local command index. Never performs a disk scan or executes a command.
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct CommandItem{pub id:u16,pub label:&'static str,pub keywords:&'static str}
pub fn match_commands(commands:&[CommandItem],query:&str)->Vec<CommandItem>{
    let q=query.trim().trim_start_matches('>').trim().to_lowercase();let terms=q.split_whitespace().collect::<Vec<_>>();
    let mut rows=commands.iter().filter_map(|c|{
        let label=c.label.to_lowercase();let hay=format!("{label} {}",c.keywords.to_lowercase());
        if terms.iter().all(|t|hay.contains(t)){Some((if label==q{0}else if label.starts_with(&q){1}else{2},c.clone()))}else{None}
    }).collect::<Vec<_>>();
    rows.sort_by_key(|(score,c)|(*score,c.label));rows.into_iter().take(64).map(|(_,c)|c).collect()
}
