//! UI-independent tabs, directory state and selection.
use super::{Entry,Navigator,Sort};
use std::{collections::{HashMap,HashSet,VecDeque},ffi::OsString,io,path::{Path,PathBuf}};
#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub enum View{Details,List,Grid,Columns}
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
#[derive(Debug,Clone)]pub struct Tab{pub nav:Navigator,pub selection:Selection,pub state:DirectoryState,pub title:Option<OsString>,pub pinned:bool,states:HashMap<PathBuf,DirectoryState>,order:VecDeque<PathBuf>}
impl Tab{
    pub fn new(path:&Path)->io::Result<Self>{Ok(Self{nav:Navigator::new(path)?,selection:Selection::default(),state:DirectoryState::default(),title:None,pinned:false,states:HashMap::new(),order:VecDeque::new()})}
    pub fn change(&mut self,change:impl FnOnce(&mut Navigator)->io::Result<()>)->io::Result<()>{
        let mut nav=self.nav.clone();change(&mut nav)?;
        if self.nav.current()==nav.current(){self.nav=nav;return Ok(());}
        let old=self.nav.current().to_owned();self.state.selected=self.selection.current.clone();self.states.insert(old.clone(),self.state.clone());
        self.order.retain(|p|p!=&old);self.order.push_back(old);
        while self.order.len()>128{if let Some(p)=self.order.pop_front(){self.states.remove(&p);}}
        self.nav=nav;self.state=self.states.get(self.nav.current()).cloned().unwrap_or_default();
        self.selection=Selection::default();self.selection.set(self.state.selected.clone());Ok(())
    }
}
#[derive(Debug)]pub struct Tabs{pub tabs:Vec<Tab>,pub active:usize,closed:VecDeque<Tab>}
impl Tabs{
    pub fn new(path:&Path)->io::Result<Self>{Ok(Self{tabs:vec![Tab::new(path)?],active:0,closed:VecDeque::new()})}
    pub fn current(&self)->&Tab{&self.tabs[self.active]}
    pub fn current_mut(&mut self)->&mut Tab{&mut self.tabs[self.active]}
    pub fn add(&mut self,path:&Path)->io::Result<usize>{self.tabs.push(Tab::new(path)?);self.active=self.tabs.len()-1;Ok(self.active)}
    pub fn duplicate(&mut self)->usize{self.tabs.push(self.current().clone());self.active=self.tabs.len()-1;self.active}
    pub fn activate(&mut self,index:usize)->io::Result<()> {if index>=self.tabs.len(){return Err(super::invalid("invalid tab"));}self.active=index;Ok(())}
    pub fn close(&mut self,index:usize,force:bool)->io::Result<()>{
        if self.tabs.len()==1||index>=self.tabs.len(){return Err(super::invalid("cannot close tab"));}
        if self.tabs[index].pinned&&!force{return Err(super::invalid("pinned tab requires explicit close"));}
        self.closed.push_back(self.tabs.remove(index));while self.closed.len()>32{self.closed.pop_front();}
        if self.active>index{self.active-=1;}else if self.active==index{self.active=index.min(self.tabs.len()-1);}Ok(())
    }
    pub fn restore(&mut self)->bool{if let Some(t)=self.closed.pop_back(){self.tabs.push(t);self.active=self.tabs.len()-1;true}else{false}}
    pub fn reorder(&mut self,from:usize,to:usize)->io::Result<()>{
        if from>=self.tabs.len()||to>=self.tabs.len(){return Err(super::invalid("invalid tab index"));}
        let t=self.tabs.remove(from);self.tabs.insert(to,t);
        self.active=if self.active==from{to}else if from<self.active&&self.active<=to{self.active-1}else if to<=self.active&&self.active<from{self.active+1}else{self.active};Ok(())
    }
}
