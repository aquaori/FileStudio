//! UI-independent tabs, directory state and selection.
use super::{Entry,Navigator,Sort};
use std::{collections::{HashMap,HashSet,VecDeque},ffi::OsString,io,path::{Path,PathBuf}};
#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub enum View{Details,List,Grid,Columns,Gallery}
#[derive(Debug,Clone)]pub struct DirectoryState{pub view:View,pub sort:Sort,pub descending:bool,pub show_hidden:bool,pub filter:String,pub scroll:usize,pub selected:HashSet<PathBuf>}
impl Default for DirectoryState{fn default()->Self{Self{view:View::Details,sort:Sort::Name,descending:false,show_hidden:false,filter:String::new(),scroll:0,selected:HashSet::new()}}}
#[derive(Debug,Clone,Default)]pub struct Selection{current:HashSet<PathBuf>,previous:HashSet<PathBuf>,anchor:Option<PathBuf>}
impl Selection{
    pub fn current(&self)->&HashSet<PathBuf>{&self.current}
    pub fn set(&mut self,paths:impl IntoIterator<Item=PathBuf>){let next=paths.into_iter().collect();if self.current!=next{if !self.current.is_empty(){self.previous=self.current.clone();}self.current=next;}}
    pub fn select(&mut self,path:&Path,visible:&[Entry],ctrl:bool,shift:bool){
        let mut next=if ctrl{self.current.clone()}else{HashSet::new()};
        if shift {if let (Some(a),Some(b))=(self.anchor.as_ref().and_then(|a|visible.iter().position(|e|&e.path==a)),visible.iter().position(|e|e.path==path)){for e in &visible[a.min(b)..=a.max(b)]{next.insert(e.path.clone());}}else{next.insert(path.to_owned());}}
        else {if ctrl&&next.contains(path){next.remove(path);}else{next.insert(path.to_owned());}self.anchor=Some(path.to_owned());}
        self.set(next);
    }
    pub fn restore(&mut self,existing:&[Entry])->usize{let prev=self.previous.clone();let next:HashSet<_>=existing.iter().filter(|e|prev.contains(&e.path)).map(|e|e.path.clone()).collect();let missing=prev.len()-next.len();self.set(next);missing}
    pub fn invert(&mut self,visible:&[Entry]){self.set(visible.iter().filter(|e|!self.current.contains(&e.path)).map(|e|e.path.clone()).collect::<Vec<_>>());}
    pub fn by_extension(&mut self,visible:&[Entry],ext:&std::ffi::OsStr){self.set(visible.iter().filter(|e|e.path.extension()==Some(ext)).map(|e|e.path.clone()).collect::<Vec<_>>());}
}
#[derive(Debug,Clone)]pub struct Tab{pub nav:Navigator,pub selection:Selection,pub state:DirectoryState,pub title:Option<OsString>,pub group:Option<OsString>,pub pinned:bool,states:HashMap<PathBuf,DirectoryState>,order:VecDeque<PathBuf>}
impl Tab{
    pub fn new(path:&Path)->io::Result<Self>{Ok(Self{nav:Navigator::new(path)?,selection:Selection::default(),state:DirectoryState::default(),title:None,group:None,pinned:false,states:HashMap::new(),order:VecDeque::new()})}
    pub fn change(&mut self,change:impl FnOnce(&mut Navigator)->io::Result<()>)->io::Result<()>{
        let mut nav=self.nav.clone();change(&mut nav)?;
        if self.nav.current()==nav.current(){self.nav=nav;return Ok(());}
        let old=self.nav.current().to_owned();self.state.selected=self.selection.current.clone();self.states.insert(old.clone(),self.state.clone());
        self.order.retain(|p|p!=&old);self.order.push_back(old);
        while self.order.len()>128{if let Some(p)=self.order.pop_front(){self.states.remove(&p);}}
        let inherited_view=self.state.view;
        self.nav=nav;self.state=self.states.get(self.nav.current()).cloned().unwrap_or_else(||DirectoryState{view:inherited_view,..DirectoryState::default()});
        self.selection=Selection::default();self.selection.set(self.state.selected.clone());Ok(())
    }
}
#[derive(Debug,Clone)]pub struct Tabs{pub tabs:Vec<Tab>,pub active:usize,closed:VecDeque<Tab>}
impl Tabs{
    pub fn new(path:&Path)->io::Result<Self>{Ok(Self{tabs:vec![Tab::new(path)?],active:0,closed:VecDeque::new()})}
    pub fn from_tab(tab:Tab)->Self{Self{tabs:vec![tab],active:0,closed:VecDeque::new()}}
    pub fn insert_tab(&mut self,tab:Tab)->io::Result<usize>{if self.tabs.len()>=64{return Err(super::invalid("tab limit"));}self.tabs.push(tab);self.active=self.tabs.len()-1;Ok(self.active)}
    pub fn transfer_out(&mut self,index:usize)->io::Result<Tab>{if self.tabs.len()==1||index>=self.tabs.len(){return Err(super::invalid("cannot transfer last tab"));}let tab=self.tabs.remove(index);if self.active>index{self.active-=1;}else if self.active==index{self.active=index.min(self.tabs.len()-1);}Ok(tab)}
    pub fn close_others(&mut self)->usize{let mut n=0;let mut i=self.tabs.len();while i>0{i-=1;if i!=self.active&&!self.tabs[i].pinned&&self.close(i,false).is_ok(){n+=1;}}n}
    pub fn current(&self)->&Tab{&self.tabs[self.active]}
    pub fn current_mut(&mut self)->&mut Tab{&mut self.tabs[self.active]}
    pub fn add(&mut self,path:&Path)->io::Result<usize>{self.insert_tab(Tab::new(path)?)}
    pub fn duplicate(&mut self)->usize{if self.tabs.len()<64{self.tabs.push(self.current().clone());self.active=self.tabs.len()-1;}self.active}
    pub fn activate(&mut self,index:usize)->io::Result<()> {if index>=self.tabs.len(){return Err(super::invalid("invalid tab"));}self.active=index;Ok(())}
    pub fn close(&mut self,index:usize,force:bool)->io::Result<()>{
        if self.tabs.len()==1||index>=self.tabs.len(){return Err(super::invalid("cannot close tab"));}
        if self.tabs[index].pinned&&!force{return Err(super::invalid("pinned tab requires explicit close"));}
        self.closed.push_back(self.tabs.remove(index));while self.closed.len()>32{self.closed.pop_front();}
        if self.active>index{self.active-=1;}else if self.active==index{self.active=index.min(self.tabs.len()-1);}Ok(())
    }
    pub fn restore(&mut self)->bool{if self.tabs.len()>=64{return false;}if let Some(t)=self.closed.pop_back(){self.tabs.push(t);self.active=self.tabs.len()-1;true}else{false}}
    pub fn reorder(&mut self,from:usize,to:usize)->io::Result<()>{
        if from>=self.tabs.len()||to>=self.tabs.len(){return Err(super::invalid("invalid tab index"));}
        let t=self.tabs.remove(from);self.tabs.insert(to,t);
        self.active=if self.active==from{to}else if from<self.active&&self.active<=to{self.active-1}else if to<=self.active&&self.active<from{self.active+1}else{self.active};Ok(())
    }
}


// Versioned, bounded local session persistence. Paths are encoded losslessly
// for the current OS. No filesystem access or command execution while decoding.
const MAX_SESSION:usize=8*1024*1024;
struct Encoder(Vec<u8>);
impl Encoder{
    fn u32(&mut self,n:usize)->io::Result<()>{self.0.extend_from_slice(&u32::try_from(n).map_err(|_|super::invalid("session too large"))?.to_le_bytes());Ok(())}
    fn flag(&mut self,b:bool){self.0.push(b as u8);}
    fn os(&mut self,s:&std::ffi::OsStr)->io::Result<()>{
        #[cfg(windows)] let bytes={use std::os::windows::ffi::OsStrExt;s.encode_wide().flat_map(u16::to_le_bytes).collect::<Vec<_>>()};
        #[cfg(unix)] let bytes={use std::os::unix::ffi::OsStrExt;s.as_bytes().to_vec()};
        #[cfg(not(any(windows,unix)))] let bytes=s.to_string_lossy().as_bytes().to_vec();
        if bytes.len()>65536{return Err(super::invalid("session string exceeds limit"));}
        self.u32(bytes.len())?;self.0.extend_from_slice(&bytes);if self.0.len()>MAX_SESSION{return Err(super::invalid("session exceeds limit"));}Ok(())
    }
    fn path(&mut self,p:&Path)->io::Result<()>{self.os(p.as_os_str())}
    fn paths<'a>(&mut self,paths:impl IntoIterator<Item=&'a PathBuf>,max:usize)->io::Result<()>{
        let paths=paths.into_iter().take(max).collect::<Vec<_>>();self.u32(paths.len())?;for p in paths{self.path(p)?;}Ok(())
    }
    fn state(&mut self,s:&DirectoryState)->io::Result<()>{
        self.0.push(match s.view{View::Details=>0,View::List=>1,View::Grid=>2,View::Columns=>3,View::Gallery=>4});
        self.0.push(match s.sort{Sort::Name=>0,Sort::Size=>1,Sort::Modified=>2,Sort::Kind=>3});
        self.flag(s.descending);self.flag(s.show_hidden);self.os(std::ffi::OsStr::new(&s.filter))?;
        self.u32(s.scroll.min(u32::MAX as usize))?;self.paths(&s.selected,512)
    }
    fn tab(&mut self,t:&Tab)->io::Result<()>{
        self.path(t.nav.current())?;self.paths(t.nav.back.iter().rev(),64)?;self.paths(t.nav.forward.iter().rev(),64)?;
        self.flag(t.pinned);self.flag(t.title.is_some());if let Some(title)=&t.title{self.os(title)?;}self.flag(t.group.is_some());if let Some(group)=&t.group{self.os(group)?;}
        let mut current=t.state.clone();current.selected=t.selection.current.clone();self.state(&current)?;
        let known=t.order.iter().rev().filter_map(|p|t.states.get(p).map(|s|(p,s))).take(64).collect::<Vec<_>>();
        self.u32(known.len())?;for (p,s) in known{self.path(p)?;self.state(s)?;}Ok(())
    }
}
struct Decoder<'a>{data:&'a[u8],at:usize}
impl<'a>Decoder<'a>{
    fn take(&mut self,n:usize)->io::Result<&'a[u8]>{let end=self.at.checked_add(n).ok_or_else(||super::invalid("session overflow"))?;let b=self.data.get(self.at..end).ok_or_else(||super::invalid("truncated session"))?;self.at=end;Ok(b)}
    fn byte(&mut self)->io::Result<u8>{Ok(self.take(1)?[0])}
    fn n(&mut self,max:usize)->io::Result<usize>{let n=u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize;if n>max{return Err(super::invalid("session field exceeds limit"));}Ok(n)}
    fn flag(&mut self)->io::Result<bool>{match self.byte()?{0=>Ok(false),1=>Ok(true),_=>Err(super::invalid("invalid session flag"))}}
    fn os(&mut self)->io::Result<OsString>{
        let n=self.n(65536)?;let b=self.take(n)?;
        #[cfg(windows)]{use std::os::windows::ffi::OsStringExt;if n%2!=0{return Err(super::invalid("invalid UTF-16 bytes"));}let w=b.chunks_exact(2).map(|x|u16::from_le_bytes([x[0],x[1]])).collect::<Vec<_>>();if w.contains(&0){return Err(super::invalid("NUL in session field"));}Ok(OsString::from_wide(&w))}
        #[cfg(unix)]{use std::os::unix::ffi::OsStringExt;if b.contains(&0){return Err(super::invalid("NUL in session field"));}Ok(OsString::from_vec(b.to_vec()))}
        #[cfg(not(any(windows,unix)))]{Ok(OsString::from(String::from_utf8(b.to_vec()).map_err(|_|super::invalid("invalid session string"))?))}
    }
    fn path(&mut self)->io::Result<PathBuf>{let p=PathBuf::from(self.os()?);if !p.is_absolute(){return Err(super::invalid("session path is not absolute"));}Ok(p)}
    fn paths(&mut self,max:usize)->io::Result<Vec<PathBuf>>{let n=self.n(max)?;(0..n).map(|_|self.path()).collect()}
    fn state(&mut self)->io::Result<DirectoryState>{
        let view=match self.byte()?{0=>View::Details,1=>View::List,2=>View::Grid,3=>View::Columns,4=>View::Gallery,_=>return Err(super::invalid("unknown view"))};
        let sort=match self.byte()?{0=>Sort::Name,1=>Sort::Size,2=>Sort::Modified,3=>Sort::Kind,_=>return Err(super::invalid("unknown sort"))};
        let descending=self.flag()?;let show_hidden=self.flag()?;let filter=self.os()?.into_string().map_err(|_|super::invalid("invalid filter"))?;
        let scroll=self.n(u32::MAX as usize)?;let selected=self.paths(512)?.into_iter().collect();
        Ok(DirectoryState{view,sort,descending,show_hidden,filter,scroll,selected})
    }
    fn tab(&mut self,version:u8)->io::Result<Tab>{
        let current=self.path()?;let mut back=self.paths(64)?;back.reverse();let mut forward=self.paths(64)?;forward.reverse();
        let pinned=self.flag()?;let title=if self.flag()?{Some(self.os()?)}else{None};let group=if version>=2&&self.flag()?{Some(self.os()?)}else{None};let state=self.state()?;
        let mut selection=Selection::default();selection.set(state.selected.clone());
        let n=self.n(64)?;let mut states=HashMap::new();let mut order=VecDeque::new();
        for _ in 0..n{let p=self.path()?;let s=self.state()?;order.push_front(p.clone());states.insert(p,s);}
        Ok(Tab{nav:Navigator{current,back,forward},selection,state,title,group,pinned,states,order})
    }
}
impl Tabs{
    pub fn encode(&self)->io::Result<Vec<u8>>{
        if self.tabs.is_empty()||self.tabs.len()>64||self.active>=self.tabs.len(){return Err(super::invalid("invalid session tabs"));}
        let mut e=Encoder(b"FSTAB\x02".to_vec());e.u32(self.active)?;e.u32(self.tabs.len())?;for t in &self.tabs{e.tab(t)?;}
        let closed=self.closed.iter().rev().take(16).collect::<Vec<_>>();e.u32(closed.len())?;for t in closed{e.tab(t)?;}
        if e.0.len()>MAX_SESSION{return Err(super::invalid("session exceeds limit"));}Ok(e.0)
    }
    pub fn decode(data:&[u8])->io::Result<Self>{
        if data.len()>MAX_SESSION||!(data.starts_with(b"FSTAB\x01")||data.starts_with(b"FSTAB\x02")){return Err(super::invalid("unknown or oversized session"));}let version=data[5];
        let mut d=Decoder{data,at:6};let active=d.n(63)?;let n=d.n(64)?;if n==0||active>=n{return Err(super::invalid("invalid session active tab"));}
        let tabs=(0..n).map(|_|d.tab(version)).collect::<io::Result<Vec<_>>>()?;let mut closed=VecDeque::new();
        for _ in 0..d.n(16)?{closed.push_front(d.tab(version)?);}
        if d.at!=data.len(){return Err(super::invalid("unexpected trailing session data"));}Ok(Self{tabs,active,closed})
    }
    pub fn load(path:&Path)->io::Result<Self>{
        use std::io::Read;
        let mut data=Vec::new();std::fs::File::open(path)?.take((MAX_SESSION+1) as u64).read_to_end(&mut data)?;Self::decode(&data)
    }
    pub fn save(&self,path:&Path)->io::Result<()>{
        use std::{fs,io::Write};
        let data=self.encode()?;let parent=super::parent_of(path)?;fs::create_dir_all(parent)?;
        let stage=super::stage(parent)?;let tmp=stage.0.join("session.bin");
        let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;f.write_all(&data)?;f.sync_all()?;drop(f);
        // Only this app-owned settings file is replaceable, never a user file.
        fs::rename(&tmp,path)
    }
}

impl crate::navigation::Preferences {
    pub fn encode(&self)->io::Result<Vec<u8>>{
        use crate::navigation::{Shape,Startup};
        let mut e=Encoder(b"FSPREF\x01".to_vec());
        e.0.push(match self.shape{Shape::Explorer=>0,Shape::Finder=>1,Shape::Studio=>2});
        e.0.push(match self.startup{Startup::Home=>0,Startup::LastSession=>1,Startup::Folder=>2});
        e.flag(self.startup_folder.is_some());if let Some(p)=&self.startup_folder{e.path(p)?;}
        e.flag(self.remember_recent);e.flag(self.chinese);
        e.paths(&self.favorites,128)?;
        if self.remember_recent{e.paths(&self.recent,128)?;}else{e.u32(0)?;}
        Ok(e.0)
    }
    pub fn decode(bytes:&[u8])->io::Result<Self>{
        use crate::navigation::{Shape,Startup};
        if bytes.len()>MAX_SESSION||!bytes.starts_with(b"FSPREF\x01"){return Err(super::invalid("invalid preferences"));}
        let mut d=Decoder{data:bytes,at:7};
        let shape=match d.byte()?{0=>Shape::Explorer,1=>Shape::Finder,2=>Shape::Studio,_=>return Err(super::invalid("unknown shape"))};
        let startup=match d.byte()?{0=>Startup::Home,1=>Startup::LastSession,2=>Startup::Folder,_=>return Err(super::invalid("unknown startup"))};
        let startup_folder=if d.flag()?{Some(d.path()?)}else{None};let remember_recent=d.flag()?;let chinese=d.flag()?;
        let favorites=d.paths(128)?;let recent=d.paths(128)?;
        if d.at!=bytes.len(){return Err(super::invalid("trailing preferences"));}
        Ok(Self{shape,startup,startup_folder,remember_recent,chinese,favorites,recent:if remember_recent{recent}else{Vec::new()}})
    }
    pub fn save(&self,path:&Path)->io::Result<()>{
        use std::{fs,io::Write};
        let data=self.encode()?;let parent=super::parent_of(path)?;fs::create_dir_all(parent)?;
        let stage=super::stage(parent)?;let tmp=stage.0.join("preferences.bin");
        let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;f.write_all(&data)?;f.sync_all()?;drop(f);
        fs::rename(tmp,path)
    }
    pub fn load(path:&Path)->io::Result<Self>{
        use std::io::Read;
        let mut data=Vec::new();std::fs::File::open(path)?.take((MAX_SESSION+1) as u64).read_to_end(&mut data)?;Self::decode(&data)
    }
}

#[derive(Debug,Clone)]
pub struct WindowSession{pub tabs:Tabs,pub other:Option<Tabs>,pub active_first:bool,pub stacked:bool,pub ratio:u8}
impl WindowSession{
    pub fn encode(&self)->io::Result<Vec<u8>>{
        if !(25..=75).contains(&self.ratio){return Err(super::invalid("invalid split ratio"));}
        let mut e=Encoder(b"FSWIN\x01".to_vec());e.flag(self.active_first);e.flag(self.stacked);e.0.push(self.ratio);e.flag(self.other.is_some());
        let a=self.tabs.encode()?;e.u32(a.len())?;e.0.extend(a);
        if let Some(other)=&self.other{let b=other.encode()?;e.u32(b.len())?;e.0.extend(b);}
        if e.0.len()>MAX_SESSION{return Err(super::invalid("window session exceeds limit"));}Ok(e.0)
    }
    pub fn decode(data:&[u8])->io::Result<Self>{
        if data.starts_with(b"FSTAB\x01")||data.starts_with(b"FSTAB\x02"){return Ok(Self{tabs:Tabs::decode(data)?,other:None,active_first:true,stacked:false,ratio:50});}
        if data.len()>MAX_SESSION||!data.starts_with(b"FSWIN\x01"){return Err(super::invalid("invalid window session"));}
        let mut d=Decoder{data,at:6};let active_first=d.flag()?;let stacked=d.flag()?;let ratio=d.byte()?;let split=d.flag()?;
        if !(25..=75).contains(&ratio){return Err(super::invalid("invalid split ratio"));}
        let n=d.n(MAX_SESSION)?;let tabs=Tabs::decode(d.take(n)?)?;
        let other=if split{let n=d.n(MAX_SESSION)?;Some(Tabs::decode(d.take(n)?)?)}else{None};
        if d.at!=data.len(){return Err(super::invalid("unexpected window session data"));}Ok(Self{tabs,other,active_first,stacked,ratio})
    }
    pub fn load(path:&Path)->io::Result<Self>{
        use std::io::Read;let mut b=Vec::new();std::fs::File::open(path)?.take((MAX_SESSION+1) as u64).read_to_end(&mut b)?;Self::decode(&b)
    }
    pub fn save(&self,path:&Path)->io::Result<()>{
        use std::{fs,io::Write};let bytes=self.encode()?;let parent=super::parent_of(path)?;fs::create_dir_all(parent)?;
        let stage=super::stage(parent)?;let tmp=stage.0.join("window.bin");let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;f.write_all(&bytes)?;f.sync_all()?;drop(f);fs::rename(tmp,path)
    }
}
