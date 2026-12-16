//! Independent Windows Media Foundation AV worker for official.media.
//! All outputs are journaled staged files. The worker receives only local
//! physical paths and fixed operations, never URLs, commands or codec options.
use super::*;
use file_studio::generated::StagedOutput;
use file_studio::plugins::{Command, Policy, Trigger, UnitManifest};
use std::{
    io::{Read, Write},
    path::Path,
    process::{Command as Process, Stdio},
    time::{Duration, Instant},
};

const ID: &str = "official.media";
pub const UNIT: UnitManifest = UnitManifest { id: "av", policies: &[Policy::OnDemand], estimated_mib: 96, idle_seconds: 0 };
pub const COMMANDS: [Command; 3] = [
    Command { id: "media.av.inspect", label: "音视频属性", unit: "av", scope: "selected-local-media" },
    Command { id: "media.av.convert", label: "音频格式转换", unit: "av", scope: "selected-audio-confirmed-target" },
    Command { id: "media.av.extract", label: "提取视频音频", unit: "av", scope: "selected-video-confirmed-target" },
];
const MAX_INPUT: u64 = 512 * 1024 * 1024;
const MAX_OUTPUT: u64 = 256 * 1024 * 1024;
const MAX_DURATION: u64 = 600_000;

#[cfg(windows)]
fn executable() -> Result<PathBuf> {
    use windows_sys::Win32::System::LibraryLoader::*;
    use std::os::windows::ffi::OsStringExt;
    let mut module=std::ptr::null_mut();
    if unsafe{GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS|GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        super::fs_open as *const () as *const u16,&mut module)}==0{return Err(err(std::io::Error::last_os_error()));}
    let mut buf=vec![0u16;32768];
    let n=unsafe{GetModuleFileNameW(module,buf.as_mut_ptr(),buf.len() as u32)};
    if n==0||n as usize>=buf.len(){return Err("cannot resolve native bridge directory".into());}
    let dll=PathBuf::from(OsString::from_wide(&buf[..n as usize]));
    let dir=dll.parent().ok_or("missing bridge directory")?.join("av-worker");
    if core::properties(&dir).map_err(err)?.kind!=Kind::Directory{return Err("AV worker directory is not physical".into());}
    for name in ["file-studio-av-worker.exe","file-studio-av-worker.dll","file-studio-av-worker.runtimeconfig.json",
        "file-studio-av-worker.deps.json","hostfxr.dll","hostpolicy.dll","coreclr.dll"]{
        if !core::properties(&dir.join(name)).is_ok_and(|e|e.kind==Kind::File){
            return Err(format!("AV worker installation missing {name}"));
        }
    }
    Ok(dir.join("file-studio-av-worker.exe"))
}
#[cfg(not(windows))]
fn executable()->Result<PathBuf>{Err("AV worker requires Windows".into())}
pub fn available()->bool{executable().is_ok()}

#[cfg(windows)]
struct ResourceJob(windows_sys::Win32::Foundation::HANDLE);
#[cfg(windows)]
impl Drop for ResourceJob{
    fn drop(&mut self){unsafe{windows_sys::Win32::Foundation::CloseHandle(self.0);}}
}
#[cfg(windows)]
impl ResourceJob{
    fn attach(child:&std::process::Child)->Result<Self>{
        use windows_sys::Win32::System::JobObjects::*;
        use std::os::windows::io::AsRawHandle;
        let h=unsafe{CreateJobObjectW(std::ptr::null(),std::ptr::null())};
        if h.is_null(){return Err(err(std::io::Error::last_os_error()));}
        let guard=Self(h);
        let mut info:JOBOBJECT_EXTENDED_LIMIT_INFORMATION=unsafe{std::mem::zeroed()};
        info.BasicLimitInformation.LimitFlags=JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE|JOB_OBJECT_LIMIT_ACTIVE_PROCESS|
            JOB_OBJECT_LIMIT_PROCESS_MEMORY|JOB_OBJECT_LIMIT_JOB_MEMORY;
        info.BasicLimitInformation.ActiveProcessLimit=1;
        info.ProcessMemoryLimit=512*1024*1024;
        info.JobMemoryLimit=info.ProcessMemoryLimit;
        if unsafe{SetInformationJobObject(h,JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),std::mem::size_of_val(&info) as u32)}==0{
            return Err(err(std::io::Error::last_os_error()));
        }
        if unsafe{AssignProcessToJobObject(h,child.as_raw_handle())}==0{return Err(err(std::io::Error::last_os_error()));}
        Ok(guard)
    }
}
#[cfg(windows)]
fn invoke(request:&Value,cancel:&Cancel,output:Option<&Path>)->Result<Value>{
    use std::os::windows::process::CommandExt;
    if cancel.requested(){return Err("cancelled".into());}
    let raw=serde_json::to_vec(request).map_err(err)?;
    if raw.len()>128*1024{return Err("AV request exceeds byte budget".into());}
    let exe=executable()?;
    let mut command=Process::new(&exe);
    command.current_dir(exe.parent().ok_or("missing AV installation directory")?)
        .creation_flags(0x08000000).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    // Never inherit a user-specified .NET startup hook or profiler.
    for (key,_) in std::env::vars_os(){
        let key=key.to_string_lossy().to_ascii_uppercase();
        if key.starts_with("DOTNET_")||key.starts_with("CORECLR_")||key.starts_with("COR_")||key.starts_with("COMPLUS_"){
            command.env_remove(key);
        }
    }
    let mut child=command.spawn().map_err(err)?;
    // The trusted worker blocks on EOF-delimited stdin before opening or
    // parsing any user file. Deliver the request only after the job is set.
    let guard=match ResourceJob::attach(&child){
        Ok(j)=>j,Err(e)=>{let _=child.kill();let _=child.wait();return Err(format!("cannot enforce AV worker resource limits: {e}"));}
    };
    let (Some(mut input),Some(stdout))=(child.stdin.take(),child.stdout.take())else{
        let _=child.kill();let _=child.wait();return Err("AV worker pipe unavailable".into());
    };
    let writer=std::thread::spawn(move||input.write_all(&raw));
    let reader=std::thread::spawn(move||->std::io::Result<Vec<u8>>{
        let mut data=Vec::new();stdout.take(1024*1024+1).read_to_end(&mut data)?;Ok(data)
    });
    let deadline=Instant::now()+Duration::from_secs(120);
    let status=loop{
        if cancel.requested()||Instant::now()>=deadline{
            let _=child.kill();let _=child.wait();break Err("AV worker cancelled or exceeded 120 seconds".to_owned());
        }
        if output.is_some_and(|p|fs::symlink_metadata(p).is_ok_and(|m|m.len()>MAX_OUTPUT)){
            let _=child.kill();let _=child.wait();break Err("AV worker output exceeded 256 MiB".to_owned());
        }
        match child.try_wait(){
            Ok(Some(status))=>break Ok(status),
            Ok(None)=>{},
            Err(e)=>{let _=child.kill();let _=child.wait();break Err(err(e));}
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    drop(guard);
    let written=writer.join().map_err(|_|"AV worker input writer failed");
    let read=reader.join().map_err(|_|"AV worker output reader failed");
    let status=status?;
    if !status.success(){return Err(format!("AV worker terminated: {status}"));}
    written?.map_err(err)?;
    let bytes=read?.map_err(err)?;
    if bytes.len()>1024*1024{return Err("AV response exceeds byte budget".into());}
    let v:Value=serde_json::from_slice(&bytes).map_err(err)?;
    if v["ok"]==true&&v["data"].is_object(){Ok(v["data"].clone())}
    else{Err(format!("{} ({})",v["error"].as_str().unwrap_or("AV worker failed"),v["hresult"].as_str().unwrap_or("no error code")))}
}
#[cfg(not(windows))]
fn invoke(_:&Value,_:&Cancel,_:Option<&Path>)->Result<Value>{Err("AV worker unavailable on this platform".into())}

#[cfg(windows)]
pub(super) fn physical_local(p:&Path,kind:Kind)->Result<PathBuf>{
    use std::os::windows::{ffi::OsStrExt,fs::MetadataExt};
    use std::path::{Component,Prefix};
    #[link(name="kernel32")]
    extern "system"{fn GetDriveTypeW(root:*const u16)->u32;}
    let plain=core::platform::shell_path(p);
    let mut components=plain.components();
    let prefix=match components.next(){
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(),Prefix::Disk(_))=>prefix,
        _=>return Err("AV requires an ordinary local drive path".into()),
    };
    if !matches!(components.next(),Some(Component::RootDir)){return Err("AV requires an absolute drive path".into());}
    let mut current=PathBuf::from(prefix.as_os_str());current.push("\\");
    let root:Vec<u16>=current.as_os_str().encode_wide().chain(Some(0)).collect();
    if unsafe{GetDriveTypeW(root.as_ptr())}!=3{return Err("AV requires a fixed local drive".into());}
    let mut parts=components.peekable();
    while let Some(part)=parts.next(){
        let Component::Normal(name)=part else{return Err("AV path contains a non-normal component".into());};
        core::validate_name(name).map_err(err)?;
        current.push(name);
        let expected=if parts.peek().is_some(){Kind::Directory}else{kind};
        let metadata=fs::symlink_metadata(&current).map_err(err)?;
        if metadata.file_attributes()&(0x400|0x1000|0x40000|0x400000)!=0||
            core::properties(&current).map_err(err)?.kind!=expected{
            return Err("AV path must be physical and available, without reparse or offline components".into());
        }
    }
    if core::properties(&current).map_err(err)?.kind!=kind{return Err("AV path has unexpected type".into());}
    let canonical=current.canonicalize().map_err(err)?;
    // Only ordinary drive names are sent to the stream-based WinRT worker.
    let s=display(&canonical)?;
    if s.as_bytes().get(1)!=Some(&b':'){return Err("AV canonical path is not a local drive path".into());}
    Ok(canonical)
}
#[cfg(not(windows))]
pub(super) fn physical_local(_:&Path,_:Kind)->Result<PathBuf>{Err("local media worker requires Windows".into())}

fn source(p:&Path)->Result<(PathBuf,tasks::Stamp,fs::File)>{
    let p=physical_local(p,Kind::File)?;
    core::check_content_read(&p).map_err(err)?;
    let mut options=fs::OpenOptions::new();options.read(true);
    #[cfg(windows)]{use std::os::windows::fs::OpenOptionsExt;options.share_mode(1);}
    let guard=options.open(&p).map_err(err)?;
    let bytes=guard.metadata().map_err(err)?.len();
    if !(12..=MAX_INPUT).contains(&bytes){return Err("AV input must be 12 bytes to 512 MiB".into());}
    let stamp=tasks::Stamp::read(&p).map_err(err)?;
    Ok((p,stamp,guard))
}
fn target(p:PathBuf,format:&str)->Result<(PathBuf,(u64,u64))>{
    let name=p.file_name().ok_or("missing audio output name")?;
    core::validate_name(name).map_err(err)?;
    if !p.extension().and_then(OsStr::to_str).is_some_and(|x|x.eq_ignore_ascii_case(format)){
        return Err("audio output extension must match format".into());
    }
    let parent=physical_local(p.parent().ok_or("missing output parent")?,Kind::Directory)?;
    let id=core::platform::identity(&parent).map_err(err)?;
    let p=parent.join(name);
    match fs::symlink_metadata(&p){
        Ok(_)=>return Err("output exists; choose a new name".into()),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
        Err(e)=>return Err(err(e)),
    }
    Ok((p,id))
}
fn field(v:&Value,key:&str)->Result<u64>{v[key].as_u64().ok_or_else(||format!("missing or invalid AV field: {key}"))}
fn tracks<'a>(v:&'a Value,key:&str)->Result<&'a Vec<Value>>{
    v[key].as_array().ok_or_else(||format!("missing AV track array: {key}"))
}
fn validate_info(info:&Value)->Result<()>{
    if !matches!(info["container"].as_str(),Some("wav"|"mp4")){return Err("unsupported source container".into());}
    let audio=tracks(info,"audio")?;let video=tracks(info,"video")?;
    if audio.len()>16||video.len()>16||audio.is_empty()&&video.is_empty()||field(info,"timedMetadataTracks")?>32||
        field(info,"durationMs")?==0||!(12..=MAX_INPUT).contains(&field(info,"bytes")?){
        return Err("invalid or unsupported AV properties".into());
    }
    Ok(())
}
fn validate_conversion(info:&Value,operation:&str,request:&Value)->Result<()>{
    validate_info(info)?;
    let audio=tracks(info,"audio")?;let video=tracks(info,"video")?;
    if field(info,"durationMs")?>MAX_DURATION{return Err("audio conversion limit is 10 minutes".into());}
    if audio.len()!=1||video.len()>1||field(info,"timedMetadataTracks")?!=0{
        return Err("conversion requires one audio track, at most one video track and no timed metadata tracks".into());
    }
    if !(1..=2).contains(&field(&audio[0],"channels")?)||!(1..=96000).contains(&field(&audio[0],"sampleRate")?){
        return Err("only mono/stereo audio up to 96 kHz is supported".into());
    }
    for track in video{
        let w=field(track,"width")?;let h=field(track,"height")?;
        if w==0||h==0||w>4096||h>4096||w*h>8_400_000{return Err("video dimensions exceed conversion budget".into());}
    }
    if operation=="convert"&&!video.is_empty(){return Err("use extract for video inputs".into());}
    if operation=="extract"&&video.is_empty(){return Err("audio extraction requires a video input".into());}
    if !matches!(operation,"convert"|"extract"){return Err("operation must be convert or extract".into());}
    if request["allowReencode"]!=true{return Err("audio re-encoding and metadata loss require acknowledgement".into());}
    if operation=="extract"&&request["allowVideoLoss"]!=true{return Err("video will be discarded; acknowledgement required".into());}
    Ok(())
}

pub struct AvPlan{
    source:PathBuf,stamp:tasks::Stamp,target:PathBuf,parent_id:(u64,u64),
    generation:u64,request:Value,format:String,duration:u64,extract:bool,
}
impl Host{
    fn av_lease(&self,cancel:&Cancel)->Result<core::plugins::Lease<()>>{
        self.plugins.runtime().acquire(ID,UNIT.id,Trigger::Foreground,cancel,
            |_|executable().map(|_|()).map_err(std::io::Error::other)).map_err(err)
    }
    pub fn av_read(&self,v:&Value)->Result<Value>{
        let job=self.begin()?;let lease=self.av_lease(&job.cancel)?;
        let (source,stamp,_guard)=source(&path_field(v,"path")?)?;
        let data=invoke(&json!({"op":"inspect","path":display(&source)?}),lease.cancel(),None)?;
        validate_info(&data)?;
        if !stamp.matches(&source){return Err("AV source changed during inspection".into());}
        lease.check_current().map_err(err)?;
        Ok(data)
    }
    pub fn av_prepare(&self,v:&Value)->Result<Value>{
        let job=self.begin()?;
        lock(&self.state)?.pending=None;
        let lease=self.av_lease(&job.cancel)?;
        let generation=lease.generation();
        let (source,stamp,_guard)=source(&path_field(v,"path")?)?;
        let path=display(&source)?;
        let format=str_field(v,"format")?.to_owned();
        if !matches!(format.as_str(),"wav"|"m4a"){return Err("output format must be wav or m4a".into());}
        let operation=str_field(v,"operation")?;
        if !matches!(operation,"convert"|"extract"){return Err("operation must be convert or extract".into());}
        let (target,parent_id)=target(path_field(v,"target")?,&format)?;
        let info=invoke(&json!({"op":"inspect","path":path}),lease.cancel(),None)?;
        validate_conversion(&info,operation,v)?;
        let duration=field(&info,"durationMs")?;
        if !stamp.matches(&source){return Err("AV source changed during preview".into());}
        let extract=operation=="extract";
        let request=json!({"op":"convert","path":path,"format":format,
            "allowReencode":true,"allowVideoLoss":extract});
        let mut warnings=vec!["Windows audio preset re-encodes audio; sample rate, channels and bitrate can change. Source metadata is not preserved."];
        if extract{warnings.push("Only the audio track is exported. Video and other container data are discarded.");}
        lease.check_current().map_err(err)?;
        let dest=display(&target)?;
        let plan=AvPlan{source,stamp,target,parent_id,generation,request,format:format.clone(),duration,extract};
        let token=self.token()?;
        lock(&self.state)?.pending=Some((token,Work::Av(plan)));
        Ok(json!({"token":token,"target":dest,"media":info,"output":{"format":format,
            "durationMs":duration,"audioOnly":true,"reencoded":true,"preset":"Windows Medium"},"warnings":warnings}))
    }
    pub fn av_execute(&self,plan:AvPlan,cancel:&Cancel)->Result<Outcome>{
        let lease=self.av_lease(cancel)?;
        if lease.generation()!=plan.generation{return Err("AV preview expired".into());}
        let (checked,_,_guard)=source(&plan.source)?;
        if checked!=plan.source||!plan.stamp.matches(&plan.source){return Err("AV source changed; replan".into());}
        let (target,parent_id)=target(plan.target.clone(),&plan.format)?;
        if target!=plan.target||parent_id!=plan.parent_id{return Err("AV output directory changed; replan".into());}
        let stage=StagedOutput::new_tracked(&plan.target,&self.journal).map_err(err)?;
        let payload=stage.payload();
        let mut request=plan.request;
        request["output"]=json!(display(&payload)?);
        let data=invoke(&request,lease.cancel(),Some(&payload))?;
        if !plan.stamp.matches(&plan.source){return Err("AV source changed during conversion".into());}
        if data["format"].as_str()!=Some(plan.format.as_str())||data["reencoded"]!=true||
            data["videoDiscarded"].as_bool()!=Some(plan.extract)||tracks(&data,"audio")?.len()!=1||
            field(&data,"durationMs")?.abs_diff(plan.duration)>500u64.max(plan.duration/20){
            return Err("generated audio does not match preview".into());
        }
        let e=core::properties(&payload).map_err(err)?;
        let bytes=e.size.ok_or("missing generated audio size")?;
        if e.kind!=Kind::File||!(12..=MAX_OUTPUT).contains(&bytes)||field(&data,"bytes")?!=bytes{
            return Err("generated audio has invalid type or size".into());
        }
        lease.check_current().map_err(err)?;
        let record=stage.publish(Path::new("payload"),&self.journal,lease.cancel()).map_err(err)?;
        Ok(Outcome{records:vec![record],..Outcome::default()})
    }
}
