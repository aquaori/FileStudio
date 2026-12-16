//! On-demand ZIP/TAR/TAR.GZ worker adapter. The child parses untrusted archives outside the UI
//! process, with a Windows job memory/process limit and bounded response. A Job
//! Object is resource isolation, not a filesystem security sandbox.
use super::*;
use file_studio::plugins::{Manifest,UnitManifest,Command,Policy,Trigger};
use file_studio::generated::StagedOutput;
use std::{io::{Read,Write},process::{Command as Process,Stdio},time::{Duration,Instant}};
pub const ID:&str="official.archive";
pub const MANIFEST:Manifest=Manifest{id:ID,name:"压缩与解压 (ZIP/TAR/TAR.GZ)",version:"0.2.0",host_api:1,dependencies:&[],units:&[UnitManifest{id:"worker",policies:&[Policy::OnDemand],estimated_mib:32,idle_seconds:0}],commands:&[
    Command{id:"archive.inspect",label:"浏览归档",unit:"worker",scope:"selected-archive"},
    Command{id:"archive.test",label:"验证归档",unit:"worker",scope:"selected-archive"},
    Command{id:"archive.extract",label:"安全解压归档",unit:"worker",scope:"selected-archive-confirmed-target"},
    Command{id:"archive.create",label:"创建归档",unit:"worker",scope:"selected-files-confirmed-target"},
]};
#[cfg(windows)]
fn executable()->Result<PathBuf>{
    use windows_sys::Win32::System::LibraryLoader::*;
    use std::os::windows::ffi::OsStringExt;
    let mut module=std::ptr::null_mut();
    if unsafe{GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS|GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,super::fs_open as *const () as *const u16,&mut module)}==0{return Err(err(std::io::Error::last_os_error()));}
    let mut buf=vec![0u16;32768];let n=unsafe{GetModuleFileNameW(module,buf.as_mut_ptr(),buf.len() as u32)};
    if n==0||n as usize>=buf.len(){return Err("cannot resolve bridge install directory".into());}
    let p=PathBuf::from(OsString::from_wide(&buf[..n as usize]));
    let exe=p.with_file_name("file-studio-archive-worker.exe");
    if core::properties(&exe).is_ok_and(|e|e.kind==Kind::File){Ok(exe)}else{Err("archive worker is not installed beside the Rust bridge".into())}
}
#[cfg(not(windows))]
fn executable()->Result<PathBuf>{Err("isolated ZIP adapter currently requires Windows".into())}
pub fn available()->bool{executable().is_ok()}
#[cfg(windows)]
struct ResourceJob(windows_sys::Win32::Foundation::HANDLE);
#[cfg(windows)]
impl Drop for ResourceJob{fn drop(&mut self){unsafe{windows_sys::Win32::Foundation::CloseHandle(self.0);}}}
#[cfg(windows)]
impl ResourceJob{
    fn attach(child:&std::process::Child)->Result<Self>{
        use windows_sys::Win32::System::JobObjects::*;
        use std::os::windows::io::AsRawHandle;
        let h=unsafe{CreateJobObjectW(std::ptr::null(),std::ptr::null())};
        if h.is_null(){return Err(err(std::io::Error::last_os_error()));}
        let guard=Self(h);let mut info:JOBOBJECT_EXTENDED_LIMIT_INFORMATION=unsafe{std::mem::zeroed()};
        info.BasicLimitInformation.LimitFlags=JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE|JOB_OBJECT_LIMIT_ACTIVE_PROCESS|JOB_OBJECT_LIMIT_PROCESS_MEMORY|JOB_OBJECT_LIMIT_JOB_MEMORY;
        info.BasicLimitInformation.ActiveProcessLimit=1;info.ProcessMemoryLimit=256*1024*1024;info.JobMemoryLimit=info.ProcessMemoryLimit;
        if unsafe{SetInformationJobObject(h,JobObjectExtendedLimitInformation,(&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),std::mem::size_of_val(&info) as u32)}==0{return Err(err(std::io::Error::last_os_error()));}
        if unsafe{AssignProcessToJobObject(h,child.as_raw_handle())}==0{return Err(err(std::io::Error::last_os_error()));}
        Ok(guard)
    }
}
#[cfg(windows)]
fn invoke(request:&Value,cancel:&Cancel)->Result<Value>{
    use std::os::windows::process::CommandExt;
    if cancel.requested(){return Err("cancelled".into());}
    let raw=serde_json::to_vec(request).map_err(err)?;
    if raw.len()>1024*1024{return Err("worker request too large".into());}
    let mut child=Process::new(executable()?).creation_flags(0x08000000).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(err)?;
    let _guard=match ResourceJob::attach(&child){Ok(j)=>j,Err(e)=>{let _=child.kill();let _=child.wait();return Err(format!("cannot enforce ZIP worker isolation: {e}"));}};
    // Child blocks on stdin until resource limits are established.
    let out=child.stdout.take().ok_or("worker output pipe missing")?;
    let reader=std::thread::spawn(move||->std::io::Result<Vec<u8>>{let mut bytes=Vec::new();out.take(16*1024*1024+1).read_to_end(&mut bytes)?;Ok(bytes)});
    let send=child.stdin.take().ok_or("worker input pipe missing")?.write_all(&raw);
    if let Err(e)=send{let _=child.kill();let _=child.wait();let _=reader.join();return Err(err(e));}
    let deadline=Instant::now()+Duration::from_secs(600);
    let status=loop{
        if cancel.requested()||Instant::now()>=deadline{
            let _=child.kill();let _=child.wait();let _=reader.join();return Err("ZIP worker cancelled or exceeded time limit".into());
        }
        match child.try_wait(){Ok(Some(status))=>break status,Ok(None)=>{},Err(e)=>{let _=child.kill();let _=child.wait();let _=reader.join();return Err(err(e));}}
        std::thread::sleep(Duration::from_millis(20));
    };
    let bytes=reader.join().map_err(|_|"ZIP output reader panicked")?.map_err(err)?;
    if !status.success(){return Err(format!("ZIP worker terminated: {status}"));}
    if bytes.len()>16*1024*1024{return Err("ZIP worker response exceeded limit".into());}
    let v:Value=serde_json::from_slice(&bytes).map_err(err)?;
    if v["ok"]==true{Ok(v["data"].clone())}else{Err(v["error"].as_str().unwrap_or("invalid ZIP worker response").to_owned())}
}
#[cfg(not(windows))]
fn invoke(_: &Value,_:&Cancel)->Result<Value>{Err("isolated ZIP adapter unavailable on this platform".into())}
enum Input{Extract{source:PathBuf,stamp:tasks::Stamp,leaf:Option<String>,count:u64,bytes:u64,format:String},Create{sources:Vec<PathBuf>,fingerprint:String,compression:String,format:String,count:u64,bytes:u64}}
pub struct ArchivePlan{input:Input,target:PathBuf,parent_id:(u64,u64),generation:u64}
fn guard_source(p:&Path)->Result<(PathBuf,fs::File,tasks::Stamp)>{
    let p=super::av::physical_local(p,Kind::File)?;
    core::check_content_read(&p).map_err(err)?;
    let mut options=fs::OpenOptions::new();options.read(true);
    #[cfg(windows)]{use std::os::windows::fs::OpenOptionsExt;options.share_mode(1);}
    let guard=options.open(&p).map_err(err)?;
    if guard.metadata().map_err(err)?.len()>2*1024*1024*1024{return Err("archive exceeds 2 GiB input limit".into());}
    let stamp=tasks::Stamp::read(&p).map_err(err)?;
    Ok((p,guard,stamp))
}
fn archive_format(v:&Value)->Result<String>{
    let f=v["format"].as_str().ok_or("missing worker archive format")?;
    if !matches!(f,"zip"|"tar"|"tar.gz"){return Err("unsupported worker archive format".into());}
    Ok(f.to_owned())
}
fn output_format(p:&Path)->Result<&'static str>{
    let name=p.file_name().and_then(OsStr::to_str).ok_or("invalid archive output name")?.to_ascii_lowercase();
    if name.ends_with(".zip"){Ok("zip")}else if name.ends_with(".tar.gz")||name.ends_with(".tgz"){Ok("tar.gz")}
    else if name.ends_with(".tar"){Ok("tar")}else{Err("archive output requires .zip, .tar, .tar.gz or .tgz".into())}
}
fn extraction_name(p:&Path,format:&str)->Result<String>{
    let name=p.file_name().and_then(OsStr::to_str).ok_or("invalid archive name")?;
    let lower=name.to_ascii_lowercase();
    if format=="tar.gz"&&lower.ends_with(".tar.gz"){Ok(name[..name.len()-7].to_owned())}
    else{Ok(p.file_stem().and_then(OsStr::to_str).ok_or("invalid archive name")?.to_owned())}
}
fn beneath(p:&Path,root:&Path)->bool{
    #[cfg(windows)]{
        let p=core::platform::shell_path(p).to_string_lossy().to_lowercase();
        let r=core::platform::shell_path(root).to_string_lossy().trim_end_matches('\\').to_lowercase();
        p==r||p.strip_prefix(&r).is_some_and(|s|s.starts_with('\\'))
    }
    #[cfg(not(windows))]{p.starts_with(root)}
}
fn target(path:PathBuf)->Result<(PathBuf,(u64,u64))>{
    let name=path.file_name().ok_or("missing output name")?;core::validate_name(name).map_err(err)?;
    let parent=super::av::physical_local(path.parent().ok_or("missing output directory")?,Kind::Directory)?;
    let id=core::platform::identity(&parent).map_err(err)?;let path=parent.join(name);
    match fs::symlink_metadata(&path){Ok(_)=>return Err("output exists; choose a different name".into()),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},Err(e)=>return Err(err(e))}
    Ok((path,id))
}
impl Host{
    fn archive_lease(&self,cancel:&Cancel)->Result<core::plugins::Lease<()>>{
        self.plugins.runtime().acquire(ID,"worker",Trigger::Foreground,cancel,|_|{executable().map(|_|()).map_err(std::io::Error::other)}).map_err(err)
    }
    pub fn archive_read(&self,v:&Value)->Result<Value>{
        let job=self.begin()?;let lease=self.archive_lease(&job.cancel)?;
        let (input,_guard,stamp)=guard_source(&path_field(v,"path")?)?;
        let result=invoke(&json!({"op":if v["op"]=="archive_test"{"test"}else{"inspect"},"archive":display(&input)?}),lease.cancel())?;
        archive_format(&result)?;
        if !stamp.matches(&input){return Err("archive changed during inspection".into());}
        lease.check_current().map_err(err)?;Ok(result)
    }
    pub fn archive_prepare(&self,v:&Value)->Result<Value>{
        let job=self.begin()?;lock(&self.state)?.pending=None;let lease=self.archive_lease(&job.cancel)?;
        let generation=lease.generation();
        let (plan,info)=if v["op"]=="archive_prepare_extract"{
            let (source,_guard,stamp)=guard_source(&path_field(v,"path")?)?;
            let info=invoke(&json!({"op":"inspect","archive":display(&source)?}),lease.cancel())?;
            let format=archive_format(&info)?;
            if !stamp.matches(&source){return Err("archive changed during preview".into());}
            let dir=path_field(v,"directory")?;
            let leaf=if v["mode"].as_str().unwrap_or("smart")=="smart"{info["singleRoot"].as_str().map(str::to_owned)}else{None};
            let fallback=extraction_name(&source,&format)?;
            let name=v["name"].as_str().or(leaf.as_deref()).unwrap_or(&fallback);
            core::validate_name(OsStr::new(name)).map_err(err)?;
            let (target,parent_id)=target(dir.join(name))?;
            let plan=ArchivePlan{input:Input::Extract{source,stamp,leaf,count:info["count"].as_u64().ok_or("missing archive count")?,bytes:info["logicalBytes"].as_u64().ok_or("missing archive size")?,format},target,parent_id,generation};
            (plan,info)
        }else{
            let sources=paths(v)?;
            if sources.len()>1024{return Err("archive source count exceeded".into());}
            let (target,parent_id)=target(path_field(v,"target")?)?;
            let format=output_format(&target)?;
            if let Some(f)=v.get("format"){if f.as_str()!=Some(format){return Err("requested archive format must match target extension".into());}}
            let mut checked=Vec::new();
            for p in sources{
                let p=super::av::physical_local(&p,Kind::File).or_else(|_|super::av::physical_local(&p,Kind::Directory))?;
                let e=core::properties(&p).map_err(err)?;
                if e.kind==Kind::Directory&&beneath(&target,&p){return Err("archive output cannot be inside selected source".into());}
                checked.push(p);
            }
            let compression=match v.get("compression"){Some(x)=>x.as_str().ok_or("invalid compression")?,None=>match format{"zip"=>"deflate","tar"=>"store",_=>"gzip"}};
            if !matches!((format,compression),("zip","deflate"|"store")|("tar","store")|("tar.gz","gzip")){return Err("unsupported compression for archive format".into());}
            let info=invoke(&json!({"op":"plan_create","format":format,"compression":compression,"paths":checked.iter().map(|p|display(p)).collect::<Result<Vec<_>>>()?}),lease.cancel())?;
            if archive_format(&info)?!=format{return Err("archive worker format mismatch".into());}
            let fingerprint=info["fingerprint"].as_str().ok_or("missing source fingerprint")?.to_owned();
            (ArchivePlan{input:Input::Create{sources:checked,fingerprint,compression:compression.into(),format:format.into(),count:info["count"].as_u64().ok_or("missing source count")?,bytes:info["logicalBytes"].as_u64().ok_or("missing source size")?},target,parent_id,generation},info)
        };
        lease.check_current().map_err(err)?;
        let dest=display(&plan.target)?;
        let token=self.token()?;lock(&self.state)?.pending=Some((token,Work::Archive(plan)));
        Ok(json!({"token":token,"target":dest,"archive":info}))
    }
    pub fn archive_execute(&self,plan:ArchivePlan,cancel:&Cancel)->Result<Outcome>{
        let lease=self.archive_lease(cancel)?;
        if lease.generation()!=plan.generation{return Err("archive preview expired".into());}
        let (checked,parent_id)=target(plan.target.clone())?;
        if checked!=plan.target||parent_id!=plan.parent_id{return Err("output directory changed; replan".into());}
        let stage=StagedOutput::new_tracked(&plan.target,&self.journal).map_err(err)?;
        let payload=match plan.input{
            Input::Extract{source,stamp,leaf,count,bytes,format}=>{
                let (checked,_guard,_)=guard_source(&source)?;
                if checked!=source||!stamp.matches(&source){return Err("archive changed; replan".into());}
                let output=if leaf.is_some(){stage.directory().to_owned()}else{let p=stage.payload();fs::create_dir(&p).map_err(err)?;p};
                let data=invoke(&json!({"op":"extract","archive":display(&source)?,"output":display(&output)?}),lease.cancel())?;
                if !stamp.matches(&source)||archive_format(&data)?!=format||data["count"].as_u64()!=Some(count)||data["logicalBytes"].as_u64()!=Some(bytes)||leaf.as_deref().is_some_and(|s|data["singleRoot"].as_str()!=Some(s)){return Err("archive no longer matches preview".into());}
                PathBuf::from(leaf.unwrap_or_else(||"payload".into()))
            }
            Input::Create{sources,fingerprint,compression,format,count,bytes}=>{
                let data=invoke(&json!({"op":"create","format":format,"paths":sources.iter().map(|p|display(p)).collect::<Result<Vec<_>>>()?,"output":display(&stage.payload())?,"fingerprint":fingerprint,"compression":compression}),lease.cancel())?;
                if archive_format(&data)?!=format||data["count"].as_u64()!=Some(count)||data["logicalBytes"].as_u64()!=Some(bytes)||
                    (format!="zip"&&data["sourceBytesVerified"]!=true){return Err("generated archive does not match preview".into());}
                let e=core::properties(&stage.payload()).map_err(err)?;
                if e.kind!=Kind::File||e.size.is_none_or(|n|n==0||n>2*1024*1024*1024){return Err("generated archive exceeds file limit".into());}
                PathBuf::from("payload")
            }
        };
        let (checked,parent_id)=target(plan.target.clone())?;
        if checked!=plan.target||parent_id!=plan.parent_id{return Err("output directory changed during archive work".into());}
        lease.check_current().map_err(err)?;
        let record=stage.publish(&payload,&self.journal,lease.cancel()).map_err(err)?;
        Ok(Outcome{records:vec![record],..Outcome::default()})
    }
}
