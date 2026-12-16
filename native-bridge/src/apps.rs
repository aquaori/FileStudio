//! Read-only inventory of Windows' conventional application registration.
//! Registry entries are evidence, never instructions to execute arbitrary commands.
use super::*;
use file_studio::plugins::{Command,Manifest,UnitManifest,Policy,Trigger};
pub const ID:&str="official.apps";
pub const MANIFEST:Manifest=Manifest{id:ID,name:"应用管理",version:"0.1.0",host_api:1,dependencies:&[],units:&[UnitManifest{id:"inventory",policies:&[Policy::OnDemand],estimated_mib:8,idle_seconds:0}],commands:&[Command{id:"apps.list",label:"查看已登记应用",unit:"inventory",scope:"explicit-read-only-installed-applications"}]};

#[cfg(windows)]
mod registry{
    use super::*;
    use windows_sys::Win32::System::Registry::*;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND,ERROR_NO_MORE_ITEMS};
    use std::ptr::{null,null_mut};
    struct Key(HKEY);
    impl Drop for Key {fn drop(&mut self){unsafe{RegCloseKey(self.0);}}}
    fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain(Some(0)).collect()}
    fn open(parent:HKEY,name:&str,view:u32)->Result<Option<Key>>{
        let mut k=null_mut();
        let code=unsafe{RegOpenKeyExW(parent,wide(name).as_ptr(),0,KEY_READ|view,&mut k)};
        if code==0{Ok(Some(Key(k)))}else if code==ERROR_FILE_NOT_FOUND{Ok(None)}else{Err(err(std::io::Error::from_raw_os_error(code as i32)))}
    }
    fn value(k:&Key,name:&str)->Option<(u32,Vec<u8>)>{
        let name=wide(name);
        let mut size=0u32;let mut typ=0u32;
        if unsafe{RegQueryValueExW(k.0,name.as_ptr(),null(),&mut typ,null_mut(),&mut size)}!=0||size>32768{return None;}
        let mut data=vec![0u8;size as usize];
        if unsafe{RegQueryValueExW(k.0,name.as_ptr(),null(),&mut typ,data.as_mut_ptr(),&mut size)}!=0{return None;}
        data.truncate(size as usize);Some((typ,data))
    }
    fn string(k:&Key,name:&str)->Option<String>{
        let (typ,data)=value(k,name)?;
        if !matches!(typ,REG_SZ|REG_EXPAND_SZ)||data.len()%2!=0{return None;}
        let utf16=data.chunks_exact(2).map(|b|u16::from_le_bytes([b[0],b[1]])).take_while(|c|*c!=0).collect::<Vec<_>>();
        let s=String::from_utf16(&utf16).ok()?;
        let s=s.trim();if s.is_empty(){None}else{Some(s.to_string())}
    }
    fn dword(k:&Key,name:&str)->Option<u32>{
        let (typ,data)=value(k,name)?;if typ!=REG_DWORD{return None;}Some(u32::from_le_bytes(data.try_into().ok()?))
    }
    const UNINSTALL:&str=r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    pub(super) fn inventory(query:&str,include_system:bool,cancel:&Cancel)->Result<Value>{
        let query=query.to_lowercase();let mut apps=Vec::new();let mut seen=HashSet::new();let mut omitted=0;let mut truncated=false;
        'roots:for (root,scope) in [(HKEY_CURRENT_USER,"user"),(HKEY_LOCAL_MACHINE,"machine")]{
            for (view,view_name) in [(KEY_WOW64_64KEY,"64"),(KEY_WOW64_32KEY,"32")]{
                let key=match open(root,UNINSTALL,view){Ok(Some(k))=>k,Ok(None)=>continue,Err(_)=>{omitted+=1;continue;}};
                for i in 0..4096u32 {
                    if cancel.requested(){return Err("application inventory cancelled".into());}
                    let mut name=[0u16;256];let mut len=name.len() as u32;
                    let code=unsafe{RegEnumKeyExW(key.0,i,name.as_mut_ptr(),&mut len,null(),null_mut(),null_mut(),null_mut())};
                    if code==ERROR_NO_MORE_ITEMS{break;}
                    if code!=0{omitted+=1;continue;}
                    let Ok(sub)=String::from_utf16(&name[..len as usize])else{omitted+=1;continue;};
                    let app=match open(key.0,&sub,view){Ok(Some(k))=>k,_=>{omitted+=1;continue;}};
                    let Some(name)=string(&app,"DisplayName")else{continue;};
                    let system=dword(&app,"SystemComponent")==Some(1);
                    if system&&!include_system{continue;}
                    let publisher=string(&app,"Publisher");let version=string(&app,"DisplayVersion");
                    if !query.is_empty()&&!name.to_lowercase().contains(&query)&&!publisher.as_ref().is_some_and(|s|s.to_lowercase().contains(&query)){continue;}
                    let install=string(&app,"InstallLocation");
                    // The same per-user registration can be visible through both registry views.
                    // Preserve separate entries when their actual recorded metadata differs.
                    if !seen.insert((scope,sub.to_lowercase(),name.clone(),version.clone(),install.clone())){continue;}
                    if apps.len()>=4096{truncated=true;break 'roots;}
                    apps.push(json!({"name":name,"publisher":publisher,"version":version,"installLocation":install,"estimatedBytes":dword(&app,"EstimatedSize").map(|x|u64::from(x)*1024),"scope":scope,"registryView":view_name,"systemComponent":system,"hasUninstallEntry":string(&app,"UninstallString").is_some(),"evidence":format!("{}\\{}\\{}",if scope=="user"{"HKCU"}else{"HKLM"},UNINSTALL,sub)}));
                    if i==4095{truncated=true;}
                }
            }
        }
        apps.sort_by(|a,b|a["name"].as_str().unwrap_or("").to_lowercase().cmp(&b["name"].as_str().unwrap_or("").to_lowercase()));
        Ok(json!({"apps":apps,"omitted":omitted,"truncated":truncated,"scope":"Win32 uninstall registry only; excludes unregistered portable apps and may omit packaged apps. EstimatedSize is registered metadata, not a disk scan."}))
    }
}
impl Host{
    pub fn apps_list(&self,v:&Value)->Result<Value>{
        let query=v["query"].as_str().unwrap_or("");if query.len()>1024{return Err("query too long".into());}
        let job=self.begin()?;
        let lease=self.plugins.runtime().acquire(ID,"inventory",Trigger::Foreground,&job.cancel,|_|Ok(())).map_err(err)?;
        #[cfg(windows)] let data=registry::inventory(query,bool_field(v,"includeSystem"),lease.cancel())?;
        #[cfg(not(windows))] let data={return Err("application inventory requires Windows".into());};
        lease.check_current().map_err(err)?;Ok(data)
    }
}
