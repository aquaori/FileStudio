//! Native file-picker contract, independent of the UI and of Shell COM dialogs.
//! Selection is a request result, never permission to overwrite or create a document.
use std::{ffi::{OsStr,OsString},fs,io,path::{Path,PathBuf}};
use crate::{self as core,Kind};

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Mode { Open, Save, Folder, Path }
#[derive(Debug,Clone)]
pub struct Request {
    pub mode:Mode, pub initial:PathBuf, pub result:PathBuf,
    pub multiple:bool, pub extensions:Vec<String>, pub default_name:OsString,
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Selection { pub paths:Vec<PathBuf>, pub existing_save_target:bool }
impl Request {
    pub fn parse(args:&[OsString])->io::Result<Self>{
        if args.len()<3{return Err(core::invalid("picker requires MODE INITIAL_DIR RESULT_FILE"));}
        let mode=match args[0].to_str(){Some("open")=>Mode::Open,Some("save")=>Mode::Save,Some("folder")=>Mode::Folder,Some("path")=>Mode::Path,_=>return Err(core::invalid("invalid picker mode"))};
        let initial=PathBuf::from(&args[1]).canonicalize()?;
        if !initial.is_dir(){return Err(core::invalid("initial picker location is not a directory"));}
        let result=core::target(Path::new(&args[2]))?;
        core::absent(&result)?;
        let mut r=Self{mode,initial,result,multiple:false,extensions:Vec::new(),default_name:OsString::new()};
        let mut i=3;
        while i<args.len(){
            match args[i].to_str(){
                Some("--multiple")=>r.multiple=true,
                Some("--ext")=>{
                    i+=1;let v=args.get(i).and_then(|x|x.to_str()).ok_or_else(||core::invalid("expected extension"))?;
                    let v=v.trim_start_matches('.');
                    if v.is_empty()||v.len()>32||!v.chars().all(|c|c.is_ascii_alphanumeric()||c=='-'||c=='_'){return Err(core::invalid("invalid extension"));}
                    let v=v.to_ascii_lowercase();if !r.extensions.contains(&v){r.extensions.push(v);}
                }
                Some("--name")=>{i+=1;r.default_name=args.get(i).ok_or_else(||core::invalid("expected default file name"))?.clone();core::validate_name(&r.default_name)?;}
                _=>return Err(core::invalid("unknown picker argument")),
            } i+=1;
        }
        if r.multiple&&r.mode!=Mode::Open{return Err(core::invalid("multiple selection is only available for open-file requests"));}
        if !r.default_name.is_empty()&&r.mode!=Mode::Save{return Err(core::invalid("default name is only available for save requests"));}
        Ok(r)
    }
    pub fn matches(&self,path:&Path)->bool{
        self.extensions.is_empty()||path.extension().and_then(|x|x.to_str()).is_some_and(|x|self.extensions.iter().any(|v|v.eq_ignore_ascii_case(x)))
    }
    pub fn label(&self)->&'static str{match self.mode{Mode::Open=>"Open file",Mode::Save=>"Save as",Mode::Folder=>"Select folder",Mode::Path=>"Select path"}}
    pub fn choose(&self,current:&Path,selected:&[PathBuf],name:&OsStr)->io::Result<Selection>{
        let current=current.canonicalize()?;
        if !current.is_dir(){return Err(core::invalid("picker location is unavailable"));}
        if self.mode==Mode::Save{
            core::validate_name(name)?;
            let mut name=name.to_owned();
            if Path::new(&name).extension().is_none()&&!self.extensions.is_empty(){name.push(".");name.push(&self.extensions[0]);}
            let p=core::target(&current.join(name))?;
            if !self.matches(&p){return Err(core::invalid("file extension does not match requested types"));}
            let existing=match fs::symlink_metadata(&p){
                Ok(m) if core::kind(&m)==Kind::File=>true,
                Ok(_)=>return Err(core::invalid("save target is not a regular file")),
                Err(e) if e.kind()==io::ErrorKind::NotFound=>false,Err(e)=>return Err(e),
            };
            if existing&&core::path_eq(&p,&self.result){return Err(core::invalid("picker output and save target must be distinct"));}
            if core::path_eq(&p,&self.result){return Err(core::invalid("picker output and save target must be distinct"));}
            return Ok(Selection{paths:vec![p],existing_save_target:existing});
        }
        let paths=if selected.is_empty()&&matches!(self.mode,Mode::Folder|Mode::Path){vec![current]}else{selected.to_vec()};
        if paths.is_empty()||(!self.multiple&&paths.len()!=1){return Err(core::invalid("select the requested number of items"));}
        let mut out=Vec::new();
        for p in paths {
            let m=fs::symlink_metadata(&p)?;let k=core::kind(&m);
            let ok=match self.mode{Mode::Open=>k==Kind::File&&self.matches(&p),Mode::Folder=>k==Kind::Directory,Mode::Path=>matches!(k,Kind::File|Kind::Directory),Mode::Save=>false};
            if !ok{return Err(core::invalid("selected item does not match picker request"));}
            let p=p.canonicalize()?;
            if core::path_eq(&p,&self.result){return Err(core::invalid("picker output and selected path must be distinct"));}
            if !out.iter().any(|x:&PathBuf|core::path_eq(x,&p)){out.push(p);}
        }
        Ok(Selection{paths:out,existing_save_target:false})
    }
    /// Versioned UTF-8 JSON, atomically published without replacement.
    /// Windows paths are returned in display form when they round-trip as Unicode;
    /// an unpaired UTF-16 surrogate is an explicit error, not a corrupted path.
    pub fn write_result(&self,s:&Selection)->io::Result<()>{
        use std::io::Write;
        let mut json=String::from("{\"version\":1,\"paths\":[");
        for (i,p) in s.paths.iter().enumerate(){
            if i>0{json.push(',');}
            #[cfg(windows)]let p=core::platform::shell_path(p);
            let value=p.to_str().ok_or_else(||core::invalid("path cannot be represented as UTF-8"))?;
            json.push('"');
            for c in value.chars(){match c{
                '"'=>json.push_str("\\\""),'\\'=>json.push_str("\\\\"),'\n'=>json.push_str("\\n"),'\r'=>json.push_str("\\r"),'\t'=>json.push_str("\\t"),
                x if x.is_control()=>{use std::fmt::Write;let _=write!(json,"\\u{:04x}",x as u32);},x=>json.push(x)
            }}json.push('"');
        }
        json.push_str(if s.existing_save_target{"],\"existing_save_target\":true}\n"}else{"],\"existing_save_target\":false}\n"});
        let parent=core::parent_of(&self.result)?;
        let stage=core::stage(parent)?;let tmp=stage.0.join("picker-result.json");
        let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(json.as_bytes())?;f.sync_all()?;drop(f);
        core::publish(&tmp,&self.result)
    }
}
