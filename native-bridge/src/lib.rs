//! Persistent, typed JSON ABI for the trusted desktop presentation layer.
//! Not a public plugin ABI or an IPC endpoint. No background thread on startup.
#![deny(unsafe_op_in_unsafe_fn)]
mod archive;
mod index;
mod locks;
mod apps;
mod organize;
mod media;
mod queue;
mod developer;
mod av;
mod sync;
use file_studio as core;
use core::{Entry, Kind, Sort, operations::{Collision, PreparedTransfer, Selected, Transfer, Outcome},
    plugins::{official::OfficialRuntime, Grants}, tasks::{self, Action, Cancel, History, Plan, Record, journal::Journal}};
use serde_json::{Value, json};
use std::{collections::{HashMap,HashSet}, ffi::{OsStr,OsString}, fs, path::{Path,PathBuf},
    sync::{Arc,Mutex,MutexGuard,OnceLock,atomic::{AtomicU64,Ordering}}, time::UNIX_EPOCH};
type Result<T> = std::result::Result<T,String>;
fn err(e:impl std::fmt::Display)->String{e.to_string()}
fn lock<T>(m:&Mutex<T>)->Result<MutexGuard<'_,T>>{m.lock().map_err(err)}
fn str_field<'a>(v:&'a Value,k:&str)->Result<&'a str>{v[k].as_str().ok_or_else(||format!("missing string field: {k}"))}
fn path(s:&str)->Result<PathBuf>{
    if s.contains('\0')||s.len()>65536{return Err("invalid path".into());}
    let p=PathBuf::from(s);if !p.is_absolute(){return Err("absolute path required".into());}Ok(p)
}
fn path_field(v:&Value,k:&str)->Result<PathBuf>{path(str_field(v,k)?)}
fn display(p:&Path)->Result<String>{core::platform::shell_path(p).to_str().map(str::to_owned).ok_or_else(||"path cannot be represented losslessly in Unicode".into())}
fn paths(v:&Value)->Result<Vec<PathBuf>>{
    let a=v["paths"].as_array().ok_or("paths must be an array")?;
    if a.is_empty()||a.len()>core::operations::MAX_BATCH{return Err("invalid selection count".into());}
    a.iter().map(|v|path(v.as_str().ok_or("invalid selection path")?)).collect()
}
fn bool_field(v:&Value,k:&str)->bool{v[k].as_bool().unwrap_or(false)}
fn count(v:&Value,k:&str,default:usize,max:usize)->Result<usize>{
    if v[k].is_null(){return Ok(default);}
    let n=v[k].as_u64().ok_or_else(||format!("invalid {k}"))?;
    if n>max as u64{return Err(format!("{k} exceeds limit"));}Ok(n as usize)
}
fn millis(t:Option<std::time::SystemTime>)->Option<u64>{t?.duration_since(UNIX_EPOCH).ok()?.as_millis().try_into().ok()}
fn entry(e:&Entry)->Result<Value>{
    Ok(json!({"path":display(&e.path)?,"name":e.name.to_str().ok_or("invalid Unicode filename")?,
        "kind":match e.kind{Kind::File=>"file",Kind::Directory=>"directory",Kind::Link=>"link",Kind::Other=>"other"},
        "size":e.size,"modified":millis(e.modified),"hidden":e.hidden,"readonly":e.readonly}))
}
fn record(r:&Record)->Value{json!({"action":format!("{:?}",r.action),"source":display(&r.source).ok(),"target":r.target.as_deref().and_then(|p|display(p).ok()),"success":r.result.is_ok(),"error":r.result.as_ref().err(),"warning":r.warning,"reversible":r.reversible,"modified":millis(Some(r.when))})}
fn preview(p:&core::operations::Preview)->Result<Value>{Ok(json!({"source":display(&p.source)?,"destination":display(&p.destination)?,"existing":p.existing,"skipped":p.skipped}))}
fn summary(s:&core::scan::Summary)->Value{json!({"visited":s.visited,"files":s.files,"directories":s.directories,"skippedLinks":s.skipped_links,"skippedDevices":s.skipped_devices,"skippedHidden":s.skipped_hidden,"errors":s.errors,"depthLimited":s.depth_limited,"truncated":s.truncated,"cancelled":s.cancelled})}
fn omissions(v:&[core::scan::Omission])->Vec<Value>{v.iter().map(|o|json!({"path":display(&o.path).ok(),"reason":o.reason})).collect()}
fn limits(v:&Value)->Result<core::scan::Limits>{Ok(core::scan::Limits{max_depth:count(v,"maxDepth",64,256)?,max_entries:count(v,"maxEntries",100_000,1_000_000)?,include_hidden:bool_field(v,"hidden")})}
struct Listing{token:u64,path:PathBuf,rows:Vec<Entry>,omitted:usize,omissions:Vec<String>,truncated:bool,bytes:usize}
enum Work { Plans(Vec<Plan>,Vec<(PathBuf,(u64,u64))>), Transfer(PreparedTransfer), Rename(core::plugins::official::RenameBatch), Archive(archive::ArchivePlan), Media(media::MediaPlan), Av(av::AvPlan), Sync(sync::SyncPlan) }
struct State{history:History,listings:HashMap<String,Listing>,selections:HashMap<String,Vec<Selected>>,pending:Option<(u64,Work)>,selection_confirmation:Option<(u64,Vec<Selected>)>,clipboard:Option<(u32,bool,Vec<Selected>)>,picker:Option<core::picker::Request>,picker_confirmation:Option<(u64,core::picker::Selection)>,queue:std::collections::VecDeque<queue::QueuedTransfer>,running_queue:Option<i64>}
struct Progress {kind:&'static str,item:usize,bytes:u64,total_bytes:u64,aggregate:Option<(u64,u64,u64)>}
struct Host{profile:PathBuf,journal:Journal,plugins:OfficialRuntime,state:Mutex<State>,active:Mutex<Option<Cancel>>,progress:Mutex<Option<Progress>>,browsing:Mutex<HashMap<String,Cancel>>,listing_epoch:AtomicU64,next:AtomicU64,closing:std::sync::atomic::AtomicBool,index_maintenance:index::Maintenance,_profile_lock:fs::File}
const BASE:&[core::plugins::Manifest]=core::plugins::official::MANIFESTS;
static MANIFESTS:&[core::plugins::Manifest]=&[BASE[0],index::MANIFEST,BASE[2],BASE[3],BASE[4],archive::MANIFEST,locks::MANIFEST,apps::MANIFEST,organize::MANIFEST,media::MANIFEST,developer::MANIFEST];
struct Job<'a>{host:&'a Host,cancel:Cancel}
impl Drop for Job<'_>{fn drop(&mut self){if let Ok(mut x)=self.host.active.lock(){if let Ok(mut p)=self.host.progress.lock(){*p=None;}*x=None;}self.host.plugins.runtime().reap();}}
struct BrowseJob<'a>{host:&'a Host,view:String,cancel:Cancel}
impl Drop for BrowseJob<'_>{fn drop(&mut self){if let Ok(mut x)=self.host.browsing.lock(){x.remove(&self.view);}}}
fn view_id(v:&Value)->Result<&str>{
    let s=v["view"].as_str().unwrap_or("main");
    if s.is_empty()||s.len()>64||!s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_'){return Err("invalid view ID".into());}Ok(s)
}
fn selection_key(v:&Value)->Result<&str>{
    let s=v["selectionKey"].as_str().unwrap_or(view_id(v)?);
    if s.is_empty()||s.len()>64||!s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_'){return Err("invalid selection key".into());}Ok(s)
}
impl Host{
    fn open(profile:PathBuf)->Result<Self>{
        fs::create_dir_all(&profile).map_err(err)?;let profile=profile.canonicalize().map_err(err)?;
        let mut lock_options=fs::OpenOptions::new();lock_options.read(true).write(true).create(true);
        #[cfg(windows)]{use std::os::windows::fs::OpenOptionsExt;lock_options.share_mode(0);}
        let profile_lock=lock_options.open(profile.join("host.lock")).map_err(|e|format!("profile is unavailable or already in use: {e}"))?;
        let journal=Journal::new(profile.join("journal"));let recovery=journal.load().map_err(err)?;
        let mut history=History::default();history.import_inspection_records(recovery.records);
        let plugins=OfficialRuntime::open_with_manifests(Some(profile.join("plugins.cfg")),MANIFESTS).map_err(err)?;
        Ok(Self{profile,journal,plugins,state:Mutex::new(State{history,listings:HashMap::new(),selections:HashMap::new(),pending:None,selection_confirmation:None,clipboard:None,picker:None,picker_confirmation:None,queue:std::collections::VecDeque::new(),running_queue:None}),active:Mutex::new(None),progress:Mutex::new(None),browsing:Mutex::new(HashMap::new()),listing_epoch:AtomicU64::new(0),next:AtomicU64::new(1),closing:std::sync::atomic::AtomicBool::new(false),index_maintenance:index::Maintenance::default(),_profile_lock:profile_lock})
    }
    fn token(&self)->Result<u64>{self.next.fetch_update(Ordering::Relaxed,Ordering::Relaxed,|v|v.checked_add(1)).map_err(err)}
    fn begin(&self)->Result<Job<'_>>{
        let mut slot=lock(&self.active)?;
        if self.closing.load(Ordering::Acquire)||slot.is_some(){return Err("host closing or a job is already running".into());}
        let cancel=Cancel::default();*slot=Some(cancel.clone());Ok(Job{host:self,cancel})
    }
    fn begin_browse(&self,view:&str)->Result<BrowseJob<'_>>{
        let mut slots=lock(&self.browsing)?;
        if self.closing.load(Ordering::Acquire){return Err("host closing".into());}
        if let Some(c)=slots.get(view){c.cancel();return Err("previous browse cancelling; retry".into());}
        if slots.len()>=2{return Err("browse concurrency limit reached".into());}
        let cancel=Cancel::default();slots.insert(view.to_owned(),cancel.clone());Ok(BrowseJob{host:self,view:view.to_owned(),cancel})
    }
    fn progress(&self,kind:&'static str,item:usize,bytes:u64,total_bytes:u64){
        if let Ok(mut p)=self.progress.lock(){*p=Some(Progress{kind,item,bytes,total_bytes,aggregate:None});}
    }
    fn queue_progress(&self,item:usize,bytes:u64,total_bytes:u64,aggregate:Option<(u64,u64,u64)>){
        if let Ok(mut p)=self.progress.lock(){*p=Some(Progress{kind:"transfer",item,bytes,total_bytes,aggregate});}
    }
    fn close(&self){self.closing.store(true,Ordering::Release);if let Ok(x)=self.active.lock(){if let Some(c)=x.as_ref(){c.cancel();}}if let Ok(x)=self.browsing.lock(){for c in x.values(){c.cancel();}}self.index_maintenance.stop();self.plugins.runtime().shutdown();}
    fn call(&self,v:&Value)->Result<Value>{
        if self.closing.load(Ordering::Acquire){return Err("host closing".into());}
        match str_field(v,"op")? {
            "bootstrap"=>{
                let locations=core::platform::locations().iter().filter_map(|l|Some(json!({"label":l.label,"path":display(&l.path).ok()?}))).collect::<Vec<_>>();
                let volumes=core::platform::volumes().map_err(err)?.iter().filter_map(|l|Some(json!({"root":display(&l.root).ok()?,"free":l.free,"total":l.total}))).collect::<Vec<_>>();
                let recovery=self.journal.load().map_err(err)?;
                Ok(json!({"locations":locations,"volumes":volumes,"recovery":recovery.pending.len(),"unreadable":recovery.unreadable}))
            }
            "ui_ready"=>{self.plugins.runtime().set_ui_ready();self.index_maintenance.ready.store(true,Ordering::Release);self.index_start()?;Ok(json!(true))}
            "resolve"=>{
                let p=PathBuf::from(str_field(v,"path")?);
                let p=if p.is_absolute(){p}else{path_field(v,"base")?.join(p)}.canonicalize().map_err(err)?;
                let (d,s)=if p.is_dir(){(p,None)}else{(p.parent().ok_or("no parent")?.to_owned(),Some(p))};
                Ok(json!({"directory":display(&d)?,"selected":s.as_deref().map(display).transpose()?}))
            }
            "list"=>self.list(v),
            "selection_capture"=>{
                let view=view_id(v)?;let token=v["snapshot"].as_u64().ok_or("snapshot required")?;
                let key=selection_key(v)?;
                let raw=v["paths"].as_array().ok_or("paths required")?;
                if raw.len()>1024{return Err("selection capture budget exceeded".into());}
                let mut state=lock(&self.state)?;
                let listing=state.listings.get(view).filter(|l|l.token==token).ok_or("directory snapshot expired")?;
                let mut wanted=HashSet::new();
                for value in raw{if !wanted.insert(value.as_str().ok_or("invalid selection path")?){return Err("duplicate selection".into());}}
                let mut selected=Vec::new();
                for row in &listing.rows{
                    if wanted.is_empty(){break;}
                    let name=display(&row.path)?;
                    if !wanted.remove(name.as_str()){continue;}
                    let current=core::properties(&row.path).map_err(err)?;
                    if current.kind!=row.kind||current.size!=row.size||current.modified!=row.modified{return Err("visible item changed; refresh selection".into());}
                    selected.push(Selected::capture(&row.path).map_err(err)?);
                }
                if !wanted.is_empty(){return Err("selection not present in visible snapshot".into());}
                state.selections.remove(key);
                while state.selections.len()>=64||state.selections.values().map(Vec::len).sum::<usize>()+selected.len()>4096{
                    let Some(old)=state.selections.keys().next().cloned()else{break;};state.selections.remove(&old);
                }
                state.selections.insert(key.to_owned(),selected);
                Ok(json!(true))
            }
            "selection_restore"=>{
                let view=view_id(v)?;let token=v["snapshot"].as_u64().ok_or("snapshot required")?;
                let key=selection_key(v)?;
                let mut state=lock(&self.state)?;
                let listing=state.listings.get(view).filter(|l|l.token==token).ok_or("directory snapshot expired")?;
                let selected=state.selections.get(key).map(Vec::as_slice).unwrap_or(&[]);
                if selected.len().saturating_mul(listing.rows.len())>2_000_000{return Err("selection restoration budget exceeded".into());}
                let mut restored=Vec::new();let mut stamps=Vec::new();let mut missing=0;
                for s in selected{if let Some(x)=s.restore(&listing.rows).map_err(err)?{restored.push(display(&x.path)?);stamps.push(x);}else{missing+=1;}}
                state.selections.insert(key.to_owned(),stamps);
                Ok(json!({"paths":restored,"missing":missing}))
            }
            "selection_export"=>{
                let state=lock(&self.state)?;
                let saved=state.selections.get(selection_key(v)?).ok_or("selection expired")?;
                let mut rows=Vec::new();
                for selected in saved{rows.push(json!({"path":display(&selected.path)?,"fingerprint":selected.fingerprint()}));}
                Ok(json!(rows))
            }
            "selection_import"=>{
                let view=view_id(v)?;let token=v["snapshot"].as_u64().ok_or("snapshot required")?;
                let key=selection_key(v)?;
                let raw=v["items"].as_array().ok_or("saved selection required")?;
                if raw.len()>1024{return Err("saved selection budget exceeded".into());}
                let mut wanted=HashMap::new();
                for item in raw{
                    let p=str_field(item,"path")?;let f=str_field(item,"fingerprint")?;
                    if p.len()>65536||f.len()>256||wanted.insert(p,f).is_some(){return Err("invalid saved selection".into());}
                }
                let mut state=lock(&self.state)?;
                let listing=state.listings.get(view).filter(|l|l.token==token).ok_or("directory snapshot expired")?;
                // Restoration is presentation-only: re-capture the live object
                // and compare its full identity/metadata stamp. Never turn a
                // persisted path into authorization for its replacement.
                let limit=count(v,"visibleLimit",256,4096)?;
                let mut selected=Vec::new();let mut restored=Vec::new();
                for row in listing.rows.iter().take(limit){
                    if wanted.is_empty(){break;}
                    let name=display(&row.path)?;
                    if let Some(expected)=wanted.remove(name.as_str()){
                        let Ok(current)=core::properties(&row.path)else{continue};
                        if current.kind!=row.kind||current.size!=row.size||current.modified!=row.modified{continue;}
                        if let Ok(s)=Selected::capture(&row.path){
                            if s.fingerprint()==expected{restored.push(name);selected.push(s);}
                        }
                    }
                }
                state.selections.remove(key);
                while state.selections.len()>=64||state.selections.values().map(Vec::len).sum::<usize>()+selected.len()>4096{
                    let Some(old)=state.selections.keys().next().cloned()else{break;};state.selections.remove(&old);
                }
                state.selections.insert(key.to_owned(),selected);
                Ok(json!({"missing":raw.len()-restored.len(),"paths":restored}))
            }
            "open"=>{core::open(&path_field(v,"path")?).map_err(err)?;Ok(json!(true))}
            "confirm_selection"=>{
                let _job=self.begin()?;let token=self.token()?;
                let selected=self.checked_selection(v)?;
                lock(&self.state)?.selection_confirmation=Some((token,selected));Ok(json!(token))
            }
            "clipboard_write"=>{
                let _job=self.begin()?;let selected=paths(v)?;let cut=bool_field(v,"cut");
                let stamps=self.checked_selection(v)?;
                let hwnd=v["hwnd"].as_i64().ok_or("window handle required")? as isize;
                core::platform::write_clipboard(hwnd,&selected,cut).map_err(err)?;
                let sequence=core::platform::clipboard_sequence();
                let (actual,actual_cut)=core::platform::read_clipboard(hwnd).map_err(err)?;
                if sequence!=core::platform::clipboard_sequence()||actual_cut!=cut||actual.len()!=stamps.len()||actual.iter().any(|p|!p.canonicalize().ok().is_some_and(|q|stamps.iter().any(|s|s.path.canonicalize().ok()==Some(q.clone())))){return Err("clipboard changed during write".into());}
                lock(&self.state)?.clipboard=Some((sequence,cut,stamps));Ok(json!(sequence))
            }
            "clipboard_read"=>{
                let hwnd=v["hwnd"].as_i64().ok_or("window handle required")? as isize;
                let before=core::platform::clipboard_sequence();let (p,cut)=core::platform::read_clipboard(hwnd).map_err(err)?;
                let sequence=core::platform::clipboard_sequence();if before!=sequence{return Err("clipboard changed during read".into());}
                Ok(json!({"paths":p.iter().map(|x|display(x)).collect::<Result<Vec<_>>>()?,"cut":cut,"sequence":sequence}))
            }
            "clipboard_clear"=>{
                let hwnd=v["hwnd"].as_i64().ok_or("window handle required")? as isize;
                let sequence=v["sequence"].as_u64().ok_or("sequence required")?;
                Ok(json!(core::platform::clear_clipboard_if_current(hwnd,u32::try_from(sequence).map_err(err)?).map_err(err)?))
            }
            "clipboard_text"=>{
                core::platform::write_text(v["hwnd"].as_i64().ok_or("window handle required")? as isize,OsStr::new(str_field(v,"text")?)).map_err(err)?;Ok(json!(true))
            }
            "prepare"=>self.prepare(v),
            "execute"=>self.execute(v),
            "queue_add"=>self.queue_add(v),
            "queue_list"=>self.queue_list(),
            "queue_remove"=>self.queue_remove(v),
            "queue_recheck"=>self.queue_recheck(v),
            "queue_retry_unstarted"=>self.queue_retry_unstarted(v),
            "queue_retry_failed"=>self.queue_retry_failed(v),
            "queue_failed_items"=>self.queue_failed_items(v),
            "queue_resolve_failed"=>self.queue_resolve_failed(v),
            "queue_next"=>self.queue_next(v),
            "queue_schedule"=>self.queue_schedule(),
            "cancel"=>{let x=lock(&self.active)?;if let Some(c)=x.as_ref(){c.cancel();}Ok(json!(x.is_some()))}
            "pause"|"resume"=>{
                let x=lock(&self.active)?;
                let progress=lock(&self.progress)?;
                if !progress.as_ref().is_some_and(|p|p.kind=="transfer"){return Ok(json!(false));}
                if let Some(c)=x.as_ref(){if v["op"]=="pause"{c.pause();}else{c.resume();}Ok(json!(true))}else{Ok(json!(false))}
            }
            "cancel_browse"=>{let x=lock(&self.browsing)?;let c=x.get(view_id(v)?);if let Some(c)=c{c.cancel();}Ok(json!(c.is_some()))}
            "jobs"=>{
                let active=lock(&self.active)?;
                let progress=lock(&self.progress)?;
                Ok(json!({"active":active.is_some(),"cancelling":active.as_ref().is_some_and(Cancel::requested),"pauseRequested":active.as_ref().is_some_and(Cancel::pause_requested),"paused":active.as_ref().is_some_and(Cancel::paused),"browsing":lock(&self.browsing)?.len(),"progress":progress.as_ref().map(|p|json!({"kind":p.kind,"itemIndex":p.item,"bytes":p.bytes,"totalBytes":p.total_bytes,"scope":"current copy callback","aggregate":p.aggregate.map(|(committed,staged,total)|json!({"committedBytes":committed,"stagedBytes":staged,"plannedBytes":total,"scope":"regular-file copy payload, including named streams"}))}))}))
            }
            "history"=>Ok(json!(lock(&self.state)?.history.records().iter().rev().map(record).collect::<Vec<_>>())),
            "recovery"=>{
                let r=self.journal.load().map_err(err)?;
                Ok(json!({"pending":r.pending.iter().take(100).map(|p|p.inspect()).collect::<Vec<_>>(),"count":r.pending.len(),"unreadable":r.unreadable}))
            }
            "plugins"=>{
                self.plugins.runtime().reap();
                Ok(json!(self.plugins.runtime().status().iter().map(|p|json!({"id":p.id,"name":p.name,"version":p.version,"enabled":p.enabled,"available":match p.id{archive::ID=>archive::available(),media::ID=>media::available(),_=>true},"grants":{"prewarm":p.grants.prewarm,"predictiveRead":p.grants.predictive_read,"background":p.grants.background},"units":p.units.iter().map(|u|json!({"id":u.id,"phase":format!("{:?}",u.phase),"active":u.active,"generation":u.generation,"initializationCount":u.initialization_count,"fault":u.fault,"estimatedMib":u.estimated_mib})).collect::<Vec<_>>()})).collect::<Vec<_>>()))
            }
            "plugin_enable"=>{let enabled=v["enabled"].as_bool().ok_or("enabled boolean required")?;let id=str_field(v,"id")?;if enabled&&id==archive::ID&&!archive::available(){return Err("ZIP worker not installed".into());}if enabled&&id==media::ID&&!media::available(){return Err("media worker not installed".into());}self.plugins.runtime().set_enabled(id,enabled).map_err(err)?;if id==index::ID{self.index_start()?;}Ok(json!(true))}
            "archive_inspect"|"archive_test"=>self.archive_read(v),
            "archive_prepare_extract"|"archive_prepare_create"=>self.archive_prepare(v),
            "index_status"=>self.index_status(),
            "index_build"=>self.index_build(v),
            "index_query"=>self.index_query(v),
            "index_clear"=>self.index_clear(v),
            "index_authorize"=>self.index_authorize(v),
            "index_maintain"=>self.index_maintain(v),
            "index_pause"=>self.index_pause(v),
            "lock_inspect"=>self.lock_inspect(v),
            "apps_list"=>self.apps_list(v),
            "organize_list"|"organize_create"|"organize_rename"|"organize_delete"|"organize_members"|"organize_add"|"organize_remove"=>self.organize(v),
            "media_image_inspect"|"media_pdf_inspect"=>self.media_read(v),
            "media_prepare_image"|"media_prepare_pdf"=>self.media_prepare(v),
            "media_av_inspect"=>self.av_read(v),
            "media_prepare_av"=>self.av_prepare(v),
            "media_av_capabilities"=>Ok(json!({"av":av::available()})),
            "developer_git_status"=>self.developer_git(v),
            "developer_paths"=>self.developer_paths(v),
            "developer_terminal"=>self.developer_terminal(v),
            "developer_capabilities"=>Ok(json!({"git":developer::git_available()})),
            "plugin_grants"=>{let id=str_field(v,"id")?;self.plugins.runtime().set_grants(id,Grants{prewarm:bool_field(v,"prewarm"),predictive_read:bool_field(v,"predictiveRead"),background:bool_field(v,"background")}).map_err(err)?;if id==index::ID{self.index_start()?;}Ok(json!(true))}
            "plugin_storage"=>{
                let job=self.begin()?;let r=self.plugins.storage(&path_field(v,"path")?,limits(v)?,&job.cancel).map_err(err)?;
                let rows=|a:&[core::plugins::official::SizeRow]|a.iter().map(|x|json!({"path":display(&x.path).ok(),"logicalBytes":x.logical_bytes,"files":x.files})).collect::<Vec<_>>();
                Ok(json!({"logicalBytes":r.logical_bytes,"groups":rows(&r.groups),"largest":rows(&r.largest),"otherGroupBytes":r.other_group_bytes,"scan":summary(&r.scan),"omissions":omissions(&r.omissions)}))
            }
            "plugin_search"=>{
                let job=self.begin()?;let r=self.plugins.search(&path_field(v,"path")?,str_field(v,"query")?,bool_field(v,"glob"),limits(v)?,count(v,"maxResults",1000,5000)?,&job.cancel).map_err(err)?;
                let rows=r.rows.iter().filter_map(|e|entry(e).ok()).collect::<Vec<_>>();
                Ok(json!({"rows":rows,"matches":r.matches,"omitted":r.rows.len()-rows.len(),"scan":summary(&r.scan),"omissions":omissions(&r.omissions)}))
            }
            "plugin_duplicates"=>{
                let job=self.begin()?;let r=self.plugins.duplicates(&path_field(v,"path")?,core::duplicates::DuplicateLimits{scan:limits(v)?,..Default::default()},&job.cancel).map_err(err)?;
                Ok(json!({"groups":r.groups.iter().map(|g|json!({"logicalBytes":g.logical_bytes,"distinctObjects":g.distinct_objects,"members":g.members.iter().map(|m|json!({"path":display(&m.path).ok(),"identity":[m.identity.0.to_string(),m.identity.1.to_string()],"hardlinkAlias":m.hardlink_alias})).collect::<Vec<_>>() })).collect::<Vec<_>>(),"emptyDirectories":r.empty_directories.iter().filter_map(|p|display(p).ok()).collect::<Vec<_>>(),"scan":summary(&r.scan),"omissions":omissions(&r.omissions),"readBytes":r.read_bytes,"budgetLimited":r.budget_limited}))
            }
            "plugin_compare"=>{
                let job=self.begin()?;let r=self.plugins.compare(&path_field(v,"left")?,&path_field(v,"right")?,bool_field(v,"verify"),&job.cancel).map_err(err)?;
                Ok(json!({"rows":r.rows.iter().map(|r|json!({"relative":r.relative.to_str(),"left":r.left.as_ref().and_then(|e|entry(e).ok()),"right":r.right.as_ref().and_then(|e|entry(e).ok()),"difference":format!("{:?}",r.difference)})).collect::<Vec<_>>(),"leftScan":summary(&r.left_scan),"rightScan":summary(&r.right_scan),"omissions":omissions(&r.omissions)}))
            }
            "sync_prepare"=>self.sync_prepare(v),
            "shelf_list"|"shelf_add"=>{
                let job=self.begin()?;
                let rows=if v["op"]=="shelf_add"{self.plugins.shelf_add(&paths(v)?,&job.cancel)}else{self.plugins.shelf_list(&job.cancel)}.map_err(err)?;
                Ok(json!(rows.iter().map(|r|json!({"id":r.id,"path":display(&r.path).ok(),"available":r.available})).collect::<Vec<_>>()))
            }
            "shelf_remove"=>{
                let ids=v["ids"].as_array().ok_or("ids required")?;
                if ids.len()>4096{return Err("too many IDs".into());}
                let ids=ids.iter().map(|v|v.as_u64().ok_or("invalid ID")).collect::<std::result::Result<Vec<_>,_>>()?;
                let job=self.begin()?;Ok(json!(self.plugins.shelf_remove(&ids,&job.cancel).map_err(err)?))
            }
            "batch_prepare"=>{
                let job=self.begin()?;lock(&self.state)?.pending=None;let rows=v["items"].as_array().ok_or("items required")?;
                if rows.is_empty()||rows.len()>1024{return Err("invalid batch size".into());}
                let requests=rows.iter().map(|r|Ok((path_field(r,"path")?,OsString::from(str_field(r,"name")?)))).collect::<Result<Vec<_>>>()?;
                let batch=self.plugins.batch_preview(&requests,&job.cancel).map_err(err)?;
                let items=batch.preview().map(preview).collect::<Result<Vec<_>>>()?;
                self.pending(Work::Rename(batch),items)
            }
            "picker_begin"=>{
                let args=v["args"].as_array().ok_or("args required")?;
                if args.len()>100{return Err("too many picker arguments".into());}
                let args=args.iter().map(|s|s.as_str().map(OsString::from).ok_or("invalid picker argument")).collect::<std::result::Result<Vec<_>,_>>()?;
                let p=core::picker::Request::parse(&args).map_err(err)?;
                let out=json!({"mode":format!("{:?}",p.mode).to_lowercase(),"initial":display(&p.initial)?,"multiple":p.multiple,"extensions":p.extensions,"name":p.default_name.to_str().ok_or("invalid Unicode name")?});
                let mut state=lock(&self.state)?;state.picker=Some(p);state.picker_confirmation=None;Ok(out)
            }
            "picker_choose"=>{
                let mut state=lock(&self.state)?;
                let p=state.picker.as_ref().ok_or("no active picker")?;
                let selected=if v["paths"].as_array().is_some_and(|a|!a.is_empty()){paths(v)?}else{Vec::new()};
                let choice=p.choose(&path_field(v,"directory")?,&selected,OsStr::new(v["name"].as_str().unwrap_or(""))).map_err(err)?;
                if choice.existing_save_target&&!bool_field(v,"confirmed"){return Ok(json!({"needsConfirmation":true,"paths":choice.paths.iter().map(|p|display(p)).collect::<Result<Vec<_>>>()?}));}
                p.write_result(&choice).map_err(err)?;state.picker=None;Ok(json!({"needsConfirmation":false,"paths":choice.paths.iter().map(|p|display(p)).collect::<Result<Vec<_>>>()?}))
            }
            "picker_prepare"=>{
                let mut state=lock(&self.state)?;state.picker_confirmation=None;
                let p=state.picker.as_ref().ok_or("no active picker")?;
                let selected=if v["paths"].as_array().is_some_and(|a|!a.is_empty()){paths(v)?}else{Vec::new()};
                let choice=p.choose(&path_field(v,"directory")?,&selected,OsStr::new(v["name"].as_str().unwrap_or(""))).map_err(err)?;
                let token=self.token()?;
                let result=json!({"token":token,"existing":choice.existing_save_target,"paths":choice.paths.iter().map(|p|display(p)).collect::<Result<Vec<_>>>()?});
                state.picker_confirmation=Some((token,choice));Ok(result)
            }
            "picker_commit"=>{
                let mut state=lock(&self.state)?;
                let (token,choice)=state.picker_confirmation.take().ok_or("picker confirmation expired")?;
                if Some(token)!=v["token"].as_u64(){return Err("picker confirmation expired".into());}
                let p=state.picker.as_ref().ok_or("no active picker")?;
                if p.mode==core::picker::Mode::Save{
                    let target=choice.paths.first().ok_or("missing save target")?;
                    let current=p.choose(target.parent().ok_or("missing save directory")?,&[],target.file_name().ok_or("missing save name")?).map_err(err)?;
                    if current!=choice{return Err("save target changed; confirm again".into());}
                }else{
                    let current=p.choose(&p.initial,&choice.paths,OsStr::new("")).map_err(err)?;
                    if current!=choice{return Err("selection changed; confirm again".into());}
                }
                p.write_result(&choice).map_err(err)?;state.picker=None;Ok(json!(true))
            }
            "picker_cancel"=>{let mut state=lock(&self.state)?;state.picker=None;state.picker_confirmation=None;Ok(json!(true))}
            _=>Err("unknown bridge operation".into()),
        }
    }
    fn checked_selection(&self,v:&Value)->Result<Vec<Selected>>{
        let requested=paths(v)?;
        if !v["selectionKey"].is_string(){return requested.iter().map(|p|Selected::capture(p).map_err(err)).collect();}
        let state=lock(&self.state)?;
        let saved=state.selections.get(selection_key(v)?).ok_or("selection expired; select items again")?;
        requested.iter().map(|p|{
            let canonical=p.canonicalize().map_err(err)?;
            saved.iter().find(|s|s.path==canonical&&s.unchanged()).cloned().ok_or("selected object changed; refresh and select again".into())
        }).collect()
    }
    fn list(&self,v:&Value)->Result<Value>{
        let view=view_id(v)?;
        let offset=count(v,"offset",0,200_000)?;let limit=count(v,"limit",1000,4096)?;
        if limit==0{return Err("limit must be positive".into());}
        let requested=path_field(v,"path")?.canonicalize().map_err(err)?;
        let token=v["snapshot"].as_u64();
        if let Some(token)=token{
            let state=lock(&self.state)?;
            let list=state.listings.get(view).filter(|l|l.token==token&&l.path==requested).ok_or("directory snapshot expired")?;
            return Self::page(list,offset,limit);
        }
        let job=self.begin_browse(view)?;
        let epoch=self.listing_epoch.load(Ordering::Acquire);
        let sort=match v["sort"].as_str().unwrap_or("name"){"name"=>Sort::Name,"size"=>Sort::Size,"modified"=>Sort::Modified,"kind"=>Sort::Kind,_=>return Err("unknown sort".into())};
        let filter=v["filter"].as_str().unwrap_or("").to_lowercase();let hidden=bool_field(v,"hidden");
        let mut stream=core::DirectoryStream::open(&requested).map_err(err)?;
        let mut rows=Vec::new();let mut omitted=0;let mut omissions=Vec::new();let mut truncated=false;let mut bytes=0usize;
        'scan:loop {
            if job.cancel.requested(){return Err("listing cancelled".into());}
            let batch=stream.batch(1024).map_err(err)?;if batch.is_empty(){break;}
            for item in batch{match item{
                Ok(e) if (hidden||!e.hidden)&&(filter.is_empty()||e.name.to_string_lossy().to_lowercase().contains(&filter))=>{
                    if e.path.to_str().is_none()||e.name.to_str().is_none(){omitted+=1;if omissions.len()<20{omissions.push("unrepresentable Unicode path".into());}continue;}
                    bytes=bytes.saturating_add(e.path.as_os_str().len()+e.name.len()+192);
                    if rows.len()>=200_000||bytes>48*1024*1024{truncated=true;break 'scan;}
                    rows.push(e);
                }
                Ok(_)=>{},
                Err(e)=>{omitted+=1;if omissions.len()<20{omissions.push(err(e));}}
            }}
        }
        core::sort_entries(&mut rows,sort,bool_field(v,"descending"));
        let list=Listing{token:self.token()?,path:requested,rows,omitted,omissions,truncated,bytes};
        let out=Self::page(&list,offset,limit)?;
        let mut state=lock(&self.state)?;
        if job.cancel.requested()||self.listing_epoch.load(Ordering::Acquire)!=epoch{return Err("directory changed during browse; retry".into());}
        // Finder parent/child previews are transient: never evict a live
        // main-pane snapshot just to show a few adjacent directory rows.
        if v["cache"]==false{return Ok(out);}
        state.listings.remove(view);
        while state.listings.len()>=2||state.listings.values().map(|l|l.bytes).sum::<usize>()+list.bytes>64*1024*1024{
            if let Some(key)=state.listings.iter().min_by_key(|(_,l)|l.token).map(|(k,_)|k.clone()){state.listings.remove(&key);}else{break;}
        }
        state.listings.insert(view.to_owned(),list);Ok(out)
    }
    fn page(l:&Listing,offset:usize,limit:usize)->Result<Value>{
        let end=offset.saturating_add(limit).min(l.rows.len());
        let entries=l.rows.get(offset..end).unwrap_or_default().iter().map(entry).collect::<Result<Vec<_>>>()?;
        Ok(json!({"path":display(&l.path)?,"parent":l.path.parent().map(display).transpose()?,"crumbs":core::navigation::crumbs(&l.path).iter().map(|p|display(p)).collect::<Result<Vec<_>>>()?,"entries":entries,"total":l.rows.len(),"offset":offset,"snapshot":l.token,"omitted":l.omitted,"omissions":l.omissions,"truncated":l.truncated}))
    }
    fn pending(&self,work:Work,items:Vec<Value>)->Result<Value>{
        let token=self.token()?;lock(&self.state)?.pending=Some((token,work));Ok(json!({"token":token,"items":items}))
    }
    fn prepare(&self,v:&Value)->Result<Value>{
        let action=str_field(v,"action")?;
        // Transfer previews are read-only and can be planned while a previous
        // transfer runs. Other mutations still require the exclusive job slot.
        let _job=if matches!(action,"copy"|"move"){None}else{Some(self.begin()?)};
        let _planning=if matches!(action,"copy"|"move"){Some(self.begin_browse("transfer-plan")?)}else{None};
        lock(&self.state)?.pending=None;
        if action=="copy"||action=="move"{
            let collision=match v["collision"].as_str().unwrap_or("reject"){"reject"=>Collision::Reject,"skip"=>Collision::Skip,"keepBoth"=>Collision::KeepBoth,_=>return Err("unknown collision policy".into())};
            let sources=paths(v)?;
            let selection=self.checked_selection(v)?;
            let validate_clipboard=||->Result<()>{
                let state=lock(&self.state)?;
                if let Some((seq,cut,stamps))=state.clipboard.as_ref().filter(|s|Some(s.0 as u64)==v["sequence"].as_u64()){
                    if core::platform::clipboard_sequence()!=*seq||*cut!=(action=="move")||stamps.len()!=sources.len()||sources.iter().any(|p|!p.canonicalize().ok().is_some_and(|q|stamps.iter().any(|s|s.path.canonicalize().ok()==Some(q.clone())&&s.unchanged()))){return Err("clipboard selection changed; copy again".into());}
                }Ok(())
            };
            validate_clipboard()?;
            let p=PreparedTransfer::prepare(&sources,&path_field(v,"directory")?,if action=="copy"{Transfer::Copy}else{Transfer::Move},collision).map_err(err)?;
            validate_clipboard()?;
            if selection.iter().any(|s|!s.unchanged()){return Err("source selection changed; select again".into());}
            let items=p.preview().map(preview).collect::<Result<Vec<_>>>()?;
            return self.pending(Work::Transfer(p),items);
        }
        let mut parents=Vec::new();let mut plans=Vec::new();let mut items=Vec::new();
        match action {
            "mkdir"|"touch"=>{
                let dir=path_field(v,"directory")?.canonicalize().map_err(err)?;
                let name=OsStr::new(str_field(v,"name")?);core::validate_name(name).map_err(err)?;
                let dest=dir.join(name);parents.push((dir.clone(),core::platform::identity(&dir).map_err(err)?));
                items.push(json!({"source":display(&dest)?,"destination":display(&dest)?,"existing":dest.exists(),"skipped":false}));
                plans.push(Plan::create(dest,action=="mkdir"));
            }
            "rename"|"recycle"=>{
                let paths=paths(v)?;if action=="rename"&&paths.len()!=1{return Err("rename requires one item".into());}
                let confirmed=if let Some(token)=v["selectionToken"].as_u64(){
                    let (id,items)=lock(&self.state)?.selection_confirmation.take().ok_or("selection confirmation expired")?;
                    if id!=token||items.len()!=paths.len(){return Err("selection confirmation expired".into());}Some(items)
                }else{None};
                let mut seen=HashSet::new();
                for path in paths{
                    let s=if let Some(items)=confirmed.as_ref(){
                        let canonical=path.canonicalize().map_err(err)?;
                        items.iter().find(|s|s.path.canonicalize().ok()==Some(canonical.clone())&&s.unchanged()).cloned().ok_or("confirmed selection changed")?
                    }else{Selected::capture(&path).map_err(err)?};
                    if !seen.insert(s.path.clone()){return Err("duplicate selection".into());}
                    let parent=s.path.parent().ok_or("root is not an operation target")?.to_owned();
                    parents.push((parent.clone(),core::platform::identity(&parent).map_err(err)?));
                    let dest=if action=="rename"{let name=OsStr::new(str_field(v,"name")?);core::validate_name(name).map_err(err)?;Some(parent.join(name))}else{None};
                    items.push(json!({"source":display(&s.path)?,"destination":dest.as_deref().map(display).transpose()?,"existing":dest.as_ref().is_some_and(|p|p.exists()),"skipped":false}));
                    plans.push(s.plan(if action=="rename"{Action::Move}else{Action::Recycle},dest).map_err(err)?);
                }
                if plans.iter().any(|a|plans.iter().any(|b|a.source!=b.source&&b.source.starts_with(&a.source))){return Err("overlapping selection".into());}
            }
            "undo"|"redo"=>{
                let state=lock(&self.state)?;let p=if action=="undo"{state.history.undo_last()}else{state.history.redo_last()}.map_err(err)?;
                items.push(json!({"source":display(&p.source)?,"destination":p.target.as_deref().map(display).transpose()?,"existing":false,"skipped":false}));plans.push(p);
            }
            _=>return Err("unsupported mutation".into()),
        }
        self.pending(Work::Plans(plans,parents),items)
    }
    fn execute(&self,v:&Value)->Result<Value>{
        let job=self.begin()?;
        let token=v["token"].as_u64().ok_or("token required")?;
        let work={let mut s=lock(&self.state)?;if s.pending.as_ref().is_none_or(|p|p.0!=token){return Err("preview expired".into());}s.pending.take().unwrap().1};
        let out=match work{
            Work::Transfer(p)=>{self.progress("transfer",0,0,0);p.execute(&self.journal,&job.cancel,|i,b,t|self.progress("transfer",i,b,t))},
            Work::Rename(p)=>{self.progress("rename",0,0,0);self.plugins.batch_execute(p,&self.journal,&job.cancel).map_err(err)?},
            Work::Archive(p)=>{self.progress("archive",0,0,0);self.archive_execute(p,&job.cancel)?},
            Work::Media(p)=>{self.progress("media",0,0,0);self.media_execute(p,&job.cancel)?},
            Work::Av(p)=>{self.progress("media",0,0,0);self.av_execute(p,&job.cancel)?},
            Work::Sync(p)=>{self.sync_execute(p,&job.cancel)?},
            Work::Plans(plans,parents)=>{
                if parents.iter().any(|(p,id)|core::platform::identity(p).ok()!=Some(*id)){return Err("operation parent changed; replan".into());}
                let total=plans.len();let mut out=Outcome::default();
                self.progress("operations",0,0,0);
                let item=std::cell::Cell::new(0);
                let n=tasks::run_batch_journaled(plans,&job.cancel,false,Some(&self.journal),|i,r|{out.records.push(r);item.set(i);self.progress("operations",i,0,0);},|b,t|self.progress("operations",item.get(),b,t));
                out.unstarted=total-n;out
            }
        };
        self.finish_outcome(out)
    }
    fn finish_outcome(&self,out:Outcome)->Result<Value>{
        let records=out.records.iter().map(record).collect::<Vec<_>>();
        let mut state=lock(&self.state)?;for r in out.records{state.history.push(r);}self.listing_epoch.fetch_add(1,Ordering::AcqRel);state.listings.clear();
        Ok(json!({"records":records,"skipped":out.skipped.len(),"unstarted":out.unstarted,"stoppedReason":out.stopped_reason}))
    }
}
static HOSTS:OnceLock<Mutex<HashMap<u64,Arc<Host>>>>=OnceLock::new();
static NEXT:AtomicU64=AtomicU64::new(1);
fn hosts()->&'static Mutex<HashMap<u64,Arc<Host>>>{HOSTS.get_or_init(||Mutex::new(HashMap::new()))}
fn guarded<T>(f:impl FnOnce()->T)->Option<T>{std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok()}
unsafe fn input<'a>(p:*const u8,n:usize)->Result<&'a str>{
    if p.is_null()||n==0||n>1024*1024{return Err("invalid ABI buffer".into());}
    std::str::from_utf8(unsafe{std::slice::from_raw_parts(p,n)}).map_err(err)
}
/// Caller passes valid readable UTF-8 memory for len bytes. Return 0 on error.
/// Only one live handle per canonical profile in this process.
#[no_mangle]pub unsafe extern "C" fn fs_open(profile:*const u8,len:usize)->u64{
    guarded(||->Result<u64>{
        let p=path(unsafe{input(profile,len)}?)?;
        let mut map=lock(hosts())?;
        if map.len()>=8{return Err("too many hosts".into());}
        let canonical=p.canonicalize().unwrap_or(p.clone());
        if map.values().any(|h|h.profile==canonical){return Err("profile already open".into());}
        let host=Host::open(p)?;
        let id=NEXT.fetch_add(1,Ordering::Relaxed);map.insert(id,Arc::new(host));Ok(id)
    }).and_then(|x|x.ok()).unwrap_or(0)
}
/// Output is an owned UTF-8 buffer, not NUL terminated. Caller frees exactly once.
#[no_mangle]pub unsafe extern "C" fn fs_call(handle:u64,request:*const u8,len:usize,out_len:*mut usize)->*mut u8{
    if out_len.is_null(){return std::ptr::null_mut();}
    unsafe{*out_len=0;}
    let result=guarded(||->Result<Value>{
        let host=lock(hosts())?.get(&handle).cloned().ok_or("invalid or closed host")?;
        let request:Value=serde_json::from_str(unsafe{input(request,len)}?).map_err(err)?;
        host.call(&request)
    }).unwrap_or_else(||Err("bridge caught panic".into()));
    let envelope=match result{Ok(data)=>json!({"ok":true,"data":data}),Err(error)=>json!({"ok":false,"error":error})};
    let Ok(mut bytes)=serde_json::to_vec(&envelope)else{return std::ptr::null_mut();};
    if bytes.len()>32*1024*1024{bytes=b"{\"ok\":false,\"error\":\"response exceeds ABI limit\"}".to_vec();}
    let mut bytes=bytes.into_boxed_slice();let p=bytes.as_mut_ptr();unsafe{*out_len=bytes.len();}std::mem::forget(bytes);p
}
#[no_mangle]pub unsafe extern "C" fn fs_free(p:*mut u8,len:usize){if !p.is_null()&&len>0{unsafe{drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(p,len)));}}}
#[no_mangle]pub extern "C" fn fs_close(handle:u64){let _=guarded(||{let h=hosts().lock().ok().and_then(|mut m|m.remove(&handle));if let Some(h)=h{h.close();}});}
/// Must run on a dedicated STA thread, while the mouse is held.
/// No host mutation lease is held across foreign OLE callbacks; the source
/// is copy-only and the target owns its separately validated operation.
#[cfg(windows)]
#[no_mangle]pub unsafe extern "C" fn fs_drag_copy(handle:u64,hwnd:isize,request:*const u8,len:usize)->i32{
    guarded(||->Result<i32>{
        let host=lock(hosts())?.get(&handle).cloned().ok_or("invalid or closed host")?;
        if host.closing.load(Ordering::Acquire){return Err("host closing".into());}
        let request:Value=serde_json::from_str(unsafe{input(request,len)}?).map_err(err)?;
        let paths=paths(&request)?;
        if paths.len()>1000{return Err("drag selection exceeds limit".into());}
        for p in &paths{Selected::capture(p).map_err(err)?;}
        Ok(if core::platform::drag_copy(hwnd,&paths).map_err(err)?{1}else{0})
    }).and_then(|v|v.ok()).unwrap_or(-1)
}
