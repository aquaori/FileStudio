//! Read-only, user-selected file occupancy diagnostics using Windows Restart Manager.
//! No process termination, service shutdown, handle closing, or privilege elevation.
use super::*;
use file_studio::plugins::{Command,Manifest,UnitManifest,Policy,Trigger};
pub const ID:&str="official.locks";
pub const MANIFEST:Manifest=Manifest{id:ID,name:"文件占用诊断",version:"0.1.0",host_api:1,dependencies:&[],units:&[UnitManifest{id:"diagnose",policies:&[Policy::OnDemand],estimated_mib:4,idle_seconds:0}],commands:&[Command{id:"locks.inspect",label:"诊断文件占用",unit:"diagnose",scope:"explicit-selected-files"}]};

#[cfg(windows)]
fn inspect(paths:&[PathBuf],cancel:&Cancel)->Result<Value>{
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::RestartManager::*;
    use windows_sys::Win32::Foundation::ERROR_MORE_DATA;
    if paths.len()>128{return Err("file occupancy diagnostic limit is 128 files".into());}
    let mut names=Vec::new();
    for path in paths{
        if cancel.requested(){return Err("diagnosis cancelled".into());}
        let e=core::properties(path).map_err(err)?;
        if e.kind!=Kind::File{return Err("occupancy diagnosis requires regular files".into());}
        names.push(core::platform::shell_path(&path.canonicalize().map_err(err)?).as_os_str().encode_wide().chain(Some(0)).collect::<Vec<_>>());
    }
    let ptrs=names.iter().map(|s|s.as_ptr()).collect::<Vec<_>>();
    let mut handle=0;let mut key=[0u16;33];
    let check=|code:u32|if code==0{Ok(())}else{Err(err(std::io::Error::from_raw_os_error(code as i32)))};
    check(unsafe{RmStartSession(&mut handle,0,key.as_mut_ptr())})?;
    struct Session(u32);
    impl Drop for Session{fn drop(&mut self){unsafe{RmEndSession(self.0);}}}
    let _session=Session(handle);
    check(unsafe{RmRegisterResources(handle,ptrs.len() as u32,ptrs.as_ptr(),0,std::ptr::null(),0,std::ptr::null())})?;
    let mut needed=0;let mut reason=0;
    let mut rows:Vec<RM_PROCESS_INFO>=Vec::new();
    let mut complete=false;
    for _ in 0..4{
        if cancel.requested(){return Err("diagnosis cancelled".into());}
        let mut count=rows.len() as u32;
        let code=unsafe{RmGetList(handle,&mut needed,&mut count,if rows.is_empty(){std::ptr::null_mut()}else{rows.as_mut_ptr()},&mut reason)};
        if code==ERROR_MORE_DATA{
            if needed>4096{return Err("occupancy response exceeds process budget".into());}
            rows.resize(needed as usize,RM_PROCESS_INFO::default());continue;
        }
        check(code)?;rows.truncate(count as usize);complete=true;break;
    }
    if !complete{return Err("occupancy list kept changing; retry".into());}
    let string=|s:&[u16]|String::from_utf16_lossy(&s[..s.iter().position(|x|*x==0).unwrap_or(s.len())]);
    Ok(json!({"processes":rows.iter().map(|p|json!({"pid":p.Process.dwProcessId,"name":string(&p.strAppName),"service":string(&p.strServiceShortName),"type":p.ApplicationType,"restartable":p.bRestartable!=0,"startTime":[p.Process.ProcessStartTime.dwHighDateTime,p.Process.ProcessStartTime.dwLowDateTime]})).collect::<Vec<_>>(),"rebootReasons":reason,"scope":"Restart Manager registered-file results; an empty list does not prove that a file is unlocked"}))
}
#[cfg(not(windows))]
fn inspect(_: &[PathBuf],_: &Cancel)->Result<Value>{Err("Restart Manager is Windows-only".into())}

impl Host{
    pub fn lock_inspect(&self,v:&Value)->Result<Value>{
        let job=self.begin()?;
        let lease=self.plugins.runtime().acquire(ID,"diagnose",Trigger::Foreground,&job.cancel,|_|Ok(())).map_err(err)?;
        let data=inspect(&paths(v)?,lease.cancel())?;
        lease.check_current().map_err(err)?;Ok(data)
    }
}
