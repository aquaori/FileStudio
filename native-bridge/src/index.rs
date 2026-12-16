//! Explicitly authorized persistent name index. Background reconciliation is
//! separately granted, local-only and metadata-only; no content reads.
use super::*;
use file_studio::plugins::{Manifest,UnitManifest,Command,Policy,Trigger};
use rusqlite::{Connection,params,OptionalExtension};
use std::{time::{SystemTime,Duration},path::Component,thread::{self,JoinHandle},sync::atomic::AtomicBool};
pub const ID:&str="official.search";
pub const MANIFEST:Manifest=Manifest{id:ID,name:"搜索与名称索引",version:"0.2.0",host_api:1,dependencies:&[],units:&[
    UnitManifest{id:"query",policies:&[Policy::OnDemand],estimated_mib:20,idle_seconds:0},
    UnitManifest{id:"index-query",policies:&[Policy::OnDemand],estimated_mib:12,idle_seconds:0},
    UnitManifest{id:"index-maintenance",policies:&[Policy::OnDemand,Policy::Persistent,Policy::Scheduled],estimated_mib:24,idle_seconds:0},
],commands:&[
    Command{id:"search.scope",label:"搜索所选目录及子目录",unit:"query",scope:"explicit-directory"},
    Command{id:"search.index.query",label:"查询已授权名称索引",unit:"index-query",scope:"authorized-index-roots"},
    Command{id:"search.index.rebuild",label:"构建或更新名称索引",unit:"index-maintenance",scope:"explicit-directory-confirmed"},
    Command{id:"search.index.clear",label:"清除索引范围",unit:"index-maintenance",scope:"confirmed-local-index"},
    Command{id:"search.index.maintain",label:"持续维护已授权名称索引",unit:"index-maintenance",scope:"separately-authorized-local-roots"},
]};
fn now()->i64{millis(Some(SystemTime::now())).and_then(|v|i64::try_from(v).ok()).unwrap_or(0)}
fn db(profile:&Path,create:bool)->Result<Option<Connection>>{
    let path=profile.join("index.sqlite3");
    if !create&&!path.is_file(){return Ok(None);}
    if path.exists()&&core::properties(&path).map_err(err)?.kind!=Kind::File{return Err("index store is not a physical file".into());}
    let c=Connection::open(&path).map_err(err)?;
    c.busy_timeout(Duration::from_secs(3)).map_err(err)?;
    c.execute_batch("PRAGMA foreign_keys=ON; PRAGMA cache_size=-4096; PRAGMA temp_store=FILE; PRAGMA secure_delete=ON;").map_err(err)?;
    let version:i64=c.query_row("PRAGMA user_version",[],|r|r.get(0)).map_err(err)?;
    match version{
        0 if create=>c.execute_batch("BEGIN IMMEDIATE;
        CREATE TABLE roots(id INTEGER PRIMARY KEY,path TEXT UNIQUE NOT NULL,volume TEXT NOT NULL,identity TEXT NOT NULL,updated INTEGER NOT NULL,state TEXT NOT NULL,report TEXT NOT NULL,exclusions TEXT NOT NULL);
        CREATE TABLE entries(id INTEGER PRIMARY KEY,root_id INTEGER NOT NULL REFERENCES roots(id) ON DELETE CASCADE,relative TEXT NOT NULL,name_fold TEXT NOT NULL,path_fold TEXT NOT NULL,extension TEXT NOT NULL,kind TEXT NOT NULL,size INTEGER,modified INTEGER,UNIQUE(root_id,relative));
        CREATE INDEX entries_root ON entries(root_id);
        CREATE INDEX entries_extension ON entries(extension);
        CREATE VIRTUAL TABLE entries_fts USING fts5(name_fold,path_fold,content='entries',content_rowid='id',tokenize='trigram');
        CREATE TRIGGER entries_ai AFTER INSERT ON entries BEGIN INSERT INTO entries_fts(rowid,name_fold,path_fold) VALUES(new.id,new.name_fold,new.path_fold); END;
        CREATE TRIGGER entries_ad AFTER DELETE ON entries BEGIN INSERT INTO entries_fts(entries_fts,rowid,name_fold,path_fold) VALUES('delete',old.id,old.name_fold,old.path_fold); END;
        PRAGMA user_version=1; COMMIT;").map_err(err)?,
        1|2=>{},
        _=>return Err("unrecognized index schema; no automatic overwrite".into()),
    }
    if version<2 {
        if !create && version==0{return Ok(None);}
        c.execute_batch("BEGIN IMMEDIATE;
        ALTER TABLE roots ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;
        ALTER TABLE entries ADD COLUMN parent TEXT NOT NULL DEFAULT '';
        CREATE INDEX entries_parent ON entries(root_id,parent);
        CREATE TRIGGER entries_au AFTER UPDATE OF name_fold,path_fold ON entries
        WHEN old.name_fold<>new.name_fold OR old.path_fold<>new.path_fold BEGIN
          INSERT INTO entries_fts(entries_fts,rowid,name_fold,path_fold) VALUES('delete',old.id,old.name_fold,old.path_fold);
          INSERT INTO entries_fts(rowid,name_fold,path_fold) VALUES(new.id,new.name_fold,new.path_fold);
        END;
        CREATE TABLE maintenance(root_id INTEGER PRIMARY KEY REFERENCES roots(id) ON DELETE CASCADE,
          paused INTEGER NOT NULL DEFAULT 0,max_depth INTEGER NOT NULL,max_entries INTEGER NOT NULL,
          cycle INTEGER NOT NULL DEFAULT 1,checked INTEGER NOT NULL DEFAULT 0,
          inserted INTEGER NOT NULL DEFAULT 0,changed INTEGER NOT NULL DEFAULT 0,deleted INTEGER NOT NULL DEFAULT 0,
          partial INTEGER NOT NULL DEFAULT 0,last_verified INTEGER NOT NULL DEFAULT 0,
          next_cycle INTEGER NOT NULL DEFAULT 0,reason TEXT NOT NULL DEFAULT 'initializing',notifications INTEGER NOT NULL DEFAULT 0);
        CREATE TABLE index_dirs(root_id INTEGER NOT NULL REFERENCES maintenance(root_id) ON DELETE CASCADE,
          relative TEXT NOT NULL,depth INTEGER NOT NULL,identity TEXT NOT NULL,checked_cycle INTEGER NOT NULL DEFAULT 0,
          dirty INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(root_id,relative));
        CREATE INDEX index_dirs_queue ON index_dirs(root_id,dirty,checked_cycle,depth);
        PRAGMA user_version=2;").map_err(err)?;
        // Legacy snapshots do not acquire continuous authorization. Populate
        // their parent key locally in bounded batches without touching files.
        let mut last=0i64;
        loop {
            let batch={let mut s=c.prepare("SELECT id,relative FROM entries WHERE id>?1 ORDER BY id LIMIT 1024").map_err(err)?;
                let rows=s.query_map([last],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).map_err(err)?;
                rows.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?};
            if batch.is_empty(){break;}
            for (id,rel) in batch {
                let parent=Path::new(&rel).parent().and_then(Path::to_str).unwrap_or("");
                c.execute("UPDATE entries SET parent=?1 WHERE id=?2",params![parent,id]).map_err(err)?;last=id;
            }
        }
        c.execute_batch("COMMIT;").map_err(err)?;
    }
    // Readers retain a consistent old snapshot during short directory
    // transactions. Only one host owns the profile and only one index writer.
    if create {c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;").map_err(err)?;}
    Ok(Some(c))
}
#[derive(Clone)]
struct Root {id:i64,path:String,identity:(String,String),updated:i64,state:String,report:Value,exclusions:Value,hidden:bool}
fn roots(c:&Connection)->Result<Vec<Root>>{
    let mut stmt=c.prepare("SELECT id,path,volume,identity,updated,state,report,exclusions,hidden FROM roots ORDER BY path").map_err(err)?;
    let rows=stmt.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,i64>(4)?,r.get::<_,String>(5)?,r.get::<_,String>(6)?,r.get::<_,String>(7)?,r.get::<_,bool>(8)?))).map_err(err)?;
    let mut out=Vec::new();
    for r in rows{
        let(id,path,volume,identity,updated,state,report,exclusions,hidden)=r.map_err(err)?;
        if out.len()>=128{return Err("index root limit exceeded".into());}
        out.push(Root{id,path,identity:(volume,identity),updated,state,report:serde_json::from_str(&report).map_err(err)?,exclusions:serde_json::from_str(&exclusions).map_err(err)?,hidden});
    }Ok(out)
}
fn current_root(r:&Root)->Option<PathBuf>{
    let p=local_directory(Path::new(&r.path)).ok()?;
    let id=core::platform::identity(&p).ok()?;
    if (id.0.to_string(),id.1.to_string())!=r.identity{return None;}
    // Check actual list permission, not just existence of a cached directory name.
    fs::read_dir(&p).ok()?;
    Some(p)
}
fn root_json(c:&Connection,r:&Root,running:bool)->Result<Value>{
    let config=maintenance_config(c,r.id)?;
    let maintenance=if let Some(m)=config{
        let pending:i64=c.query_row("SELECT count(*) FROM index_dirs WHERE root_id=?1 AND (checked_cycle<?2 OR dirty=1)",params![r.id,m.cycle],|x|x.get(0)).map_err(err)?;
        json!({"authorized":true,"paused":m.paused,"cycle":m.cycle,"checkedDirectories":m.checked,"pendingDirectories":pending,
            "inserted":m.inserted,"updated":m.changed,"deleted":m.deleted,"lastVerified":m.last_verified,"reason":m.reason,
            "notifications":m.notifications,"maxDepth":m.max_depth,"maxEntries":m.max_entries})
    }else{json!({"authorized":false,"paused":false})};
    let state=if current_root(r).is_none(){"unavailable"}else if maintenance["paused"]==true{"paused"}else if maintenance["authorized"]==true&&!running{"stale"}else{r.state.as_str()};
    Ok(json!({"path":r.path,"updated":r.updated,"state":state,"report":r.report,"exclusions":r.exclusions,"hidden":r.hidden,
        "maintenance":maintenance,"freshness":"verified metadata snapshot; changes may be pending; no continuous filesystem journal"}))
}
fn exclusions(v:&Value,root:&Path,profile:&Path)->Result<Vec<PathBuf>>{
    let mut out=Vec::new();
    if !v["exclude"].is_null()&&!v["exclude"].is_array(){return Err("exclude must be an array".into());}
    if let Some(a)=v["exclude"].as_array(){
        if a.len()>128{return Err("too many excluded directories".into());}
        for p in a{
            let p=PathBuf::from(p.as_str().ok_or("invalid exclusion")?);
            if p.is_absolute()||p.components().any(|c|!matches!(c,Component::Normal(_))){return Err("exclusions must be relative child paths".into());}
            if p.as_os_str().is_empty(){return Err("empty exclusion".into());}
            out.push(root.join(p));
        }
    }
    if under(profile,root){out.push(profile.to_owned());}
    Ok(out)
}
fn complete(s:&core::scan::Summary)->bool{!s.truncated&&!s.cancelled&&s.errors==0&&s.depth_limited==0&&s.skipped_links==0&&s.skipped_devices==0}
pub(crate) fn under(p:&Path,root:&Path)->bool{
    #[cfg(windows)]{
        let p=core::platform::shell_path(p);let root=core::platform::shell_path(root);
        let a=p.to_string_lossy().trim_end_matches('\\').to_lowercase();let b=root.to_string_lossy().trim_end_matches('\\').to_lowercase();a==b||a.strip_prefix(&b).is_some_and(|s|s.starts_with('\\'))
    }
    #[cfg(not(windows))]{p.starts_with(root)}
}

const UNIT:&str="index-maintenance";
const PER_DIRECTORY:usize=20_000;
const SWEEP_INTERVAL:i64=10_000;
pub(crate) fn permitted_metadata(m:&fs::Metadata)->bool{
    if m.file_type().is_symlink(){return false;}
    #[cfg(windows)]{use std::os::windows::fs::MetadataExt;
        // REPARSE, OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS.
        if m.file_attributes()&(0x400|0x1000|0x40000|0x400000)!=0{return false;}
    }
    m.is_file()||m.is_dir()
}
pub(crate) fn local_directory(p:&Path)->Result<PathBuf>{
    #[cfg(windows)]{
        use std::os::windows::ffi::OsStrExt;
        use std::path::Prefix;
        #[link(name="kernel32")]extern "system"{fn GetDriveTypeW(root:*const u16)->u32;}
        // A normal DOS path may use an 8.3 alias (including %TEMP% on
        // hosted Windows runners). Validate both spellings physically and
        // compare the actual file IDs rather than treating text as identity.
        fn walk(p:&Path)->Result<PathBuf>{
        let plain=core::platform::shell_path(p);
        let mut parts=plain.components();
        let prefix=match parts.next(){Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_))=>p,
            _=>return Err("name index requires an ordinary local fixed drive".into())};
        if !matches!(parts.next(),Some(Component::RootDir)){return Err("absolute directory required".into());}
        let mut current=PathBuf::from(prefix.as_os_str());current.push("\\");
        let wide:Vec<u16>=current.as_os_str().encode_wide().chain(Some(0)).collect();
        if unsafe{GetDriveTypeW(wide.as_ptr())}!=3{return Err("remote or removable index roots are unsupported".into());}
        for part in parts{
            let Component::Normal(n)=part else{return Err("invalid index directory component".into());};
            core::validate_name(n).map_err(err)?;
            current.push(n);
            let m=fs::symlink_metadata(&current).map_err(err)?;
            if !permitted_metadata(&m)||!m.is_dir(){return Err("index directory has a link, offline or non-directory component".into());}
        }
        Ok(current)
        }
        let current=walk(p)?;
        let before=core::platform::identity(&current).map_err(err)?;
        let canonical=current.canonicalize().map_err(err)?;
        let resolved=walk(&canonical)?;
        if core::platform::identity(&resolved).map_err(err)?!=before
            ||core::platform::identity(&current).map_err(err)?!=before {
            return Err("index directory canonical identity changed".into());
        }
        Ok(canonical)
    }
    #[cfg(not(windows))]{
        if !p.is_absolute(){return Err("absolute directory required".into());}
        let mut current=PathBuf::new();
        for part in p.components(){match part{
            Component::RootDir=>current.push("/"),
            Component::Normal(n)=>{current.push(n);let m=fs::symlink_metadata(&current).map_err(err)?;
                if !permitted_metadata(&m)||!m.is_dir(){return Err("index directory is not physical".into());}}
            _=>return Err("invalid index directory component".into())
        }}
        current.canonicalize().map_err(err)
    }
}
fn excluded(r:&Root,p:&Path,profile:&Path)->bool{
    under(p,profile)||r.exclusions.as_array().is_some_and(|a|a.iter().any(|v|v.as_str().is_some_and(|s|under(p,Path::new(s)))))
}
fn valid_rel(s:&str,allow_empty:bool)->bool{
    (allow_empty||!s.is_empty())&&Path::new(s).components().all(|c|match c{Component::Normal(n)=>core::validate_name(n).is_ok(),_=>false})
}
fn descendant(root:&Path,r:&Root,profile:&Path,relative:&str,directory:bool,check_permissions:bool)->Result<PathBuf>{
    if !valid_rel(relative,directory){return Err("invalid index relative path".into());}
    let mut p=root.to_owned();
    for (i,part) in Path::new(relative).components().enumerate(){
        let Component::Normal(n)=part else{return Err("invalid relative name".into());};
        p.push(n);
        if excluded(r,&p,profile){return Err("excluded index path".into());}
        let m=fs::symlink_metadata(&p).map_err(err)?;
        if !permitted_metadata(&m){return Err("index path is offline or a link".into());}
        let e=core::properties(&p).map_err(err)?;
        if !r.hidden&&e.hidden{return Err("hidden index path".into());}
        let last=i+1==Path::new(relative).components().count();
        if !last||directory{
            if !m.is_dir(){return Err("index ancestor changed".into());}
            if check_permissions{fs::read_dir(&p).map_err(err)?;}
        }
    }
    Ok(p)
}
fn identity_text(p:&Path)->Result<String>{let id=core::platform::identity(p).map_err(err)?;Ok(format!("{}:{}",id.0,id.1))}
#[derive(Clone)]
struct Config{
    paused:bool,max_depth:usize,max_entries:usize,cycle:i64,checked:i64,inserted:i64,changed:i64,deleted:i64,
    partial:bool,last_verified:i64,next_cycle:i64,reason:String,notifications:i64
}
fn maintenance_config(c:&Connection,id:i64)->Result<Option<Config>>{
    c.query_row("SELECT paused,max_depth,max_entries,cycle,checked,inserted,changed,deleted,partial,last_verified,next_cycle,reason,notifications FROM maintenance WHERE root_id=?1",[id],|r|Ok(Config{
        paused:r.get(0)?,max_depth:r.get::<_,u32>(1)? as usize,max_entries:r.get::<_,u32>(2)? as usize,cycle:r.get(3)?,checked:r.get(4)?,inserted:r.get(5)?,changed:r.get(6)?,deleted:r.get(7)?,partial:r.get(8)?,last_verified:r.get(9)?,next_cycle:r.get(10)?,reason:r.get(11)?,notifications:r.get(12)?
    })).optional().map_err(err)
}
fn require_config(c:&Connection,id:i64)->Result<Config>{
    let m=maintenance_config(c,id)?.ok_or("scope has no continuous index authorization")?;
    if m.paused{return Err("index scope paused".into());}
    if !(1..=256).contains(&m.max_depth)||!(1..=1_000_000).contains(&m.max_entries)||m.cycle<1{
        return Err("invalid persisted maintenance limits".into());
    }
    Ok(m)
}
fn scope(c:&Connection,raw:&str)->Result<Root>{
    let p=path(raw)?;
    let canonical=local_directory(&p).unwrap_or(p);
    roots(c)?.into_iter().find(|r|under(Path::new(&r.path),&canonical)&&under(&canonical,Path::new(&r.path)))
        .ok_or_else(||"no authorized index scope at this path".into())
}
fn begin_cycle(c:&mut Connection,id:i64,reason:&str)->Result<()>{
    let tx=c.transaction().map_err(err)?;
    tx.execute("UPDATE maintenance SET cycle=cycle+1,checked=0,partial=0,next_cycle=0,reason=?2 WHERE root_id=?1",params![id,reason]).map_err(err)?;
    tx.execute("UPDATE roots SET state='catching-up' WHERE id=?1",[id]).map_err(err)?;
    tx.commit().map_err(err)
}
#[derive(Clone)]
struct Child{relative:String,name_fold:String,path_fold:String,extension:String,kind:&'static str,size:Option<i64>,modified:Option<i64>,dir_identity:Option<String>}
fn child(root:&Path,p:&Path,e:&Entry)->Result<Child>{
    let relative=p.strip_prefix(root).map_err(err)?.to_str().ok_or("non-Unicode name")?.to_owned();
    if !valid_rel(&relative,false){return Err("unsupported name".into());}
    let kind=match e.kind{Kind::Directory=>"directory",Kind::File=>"file",_=>return Err("unsupported index entry".into())};
    let dir_identity=if e.kind==Kind::Directory{Some(identity_text(p)?)}else{None};
    Ok(Child{relative,name_fold:e.name.to_str().ok_or("non-Unicode name")?.to_lowercase(),path_fold:p.to_str().ok_or("non-Unicode path")?.to_lowercase(),
        extension:p.extension().and_then(OsStr::to_str).unwrap_or("").to_lowercase(),kind,
        size:e.size.and_then(|x|i64::try_from(x).ok()),modified:millis(e.modified).and_then(|x|i64::try_from(x).ok()),dir_identity})
}
fn remove_subtree(c:&Connection,id:i64,rel:&str)->Result<usize>{
    // Literal prefix including a component boundary; no LIKE metacharacter
    // interpolation, and no case folding that conflates distinct NTFS names.
    if rel.is_empty(){
        let n=c.execute("DELETE FROM entries WHERE root_id=?1",[id]).map_err(err)?;
        c.execute("DELETE FROM index_dirs WHERE root_id=?1 AND relative<>''",[id]).map_err(err)?;
        return Ok(n);
    }
    let prefix=format!("{rel}{}",std::path::MAIN_SEPARATOR);
    let n=c.execute("DELETE FROM entries WHERE root_id=?1 AND (relative=?2 OR substr(relative,1,length(?3))=?3)",params![id,rel,prefix]).map_err(err)?;
    c.execute("DELETE FROM index_dirs WHERE root_id=?1 AND (relative=?2 OR substr(relative,1,length(?3))=?3)",params![id,rel,prefix]).map_err(err)?;
    Ok(n)
}
#[derive(Default)]
struct Delta{inserted:usize,changed:usize,deleted:usize,partial:bool}
fn reconcile_directory(c:&mut Connection,r:&Root,m:&Config,profile:&Path,rel:&str,depth:usize,expected:&str,lease:&core::plugins::Lease<()>)->Result<bool>{
    lease.check_current().map_err(err)?;
    let root=match current_root(r){Some(p)=>p,None=>{
        c.execute("UPDATE roots SET state='unavailable' WHERE id=?1",[r.id]).map_err(err)?;
        c.execute("UPDATE maintenance SET reason='root identity/permission unavailable',next_cycle=?2 WHERE root_id=?1",params![r.id,now()+SWEEP_INTERVAL]).map_err(err)?;
        return Ok(false)
    }};
    let dir=descendant(&root,r,profile,rel,true,false);
    let mut unavailable=false;
    let mut children=Vec::new();
    let mut delta=Delta::default();
    let mut enumerated=true;
    if let Ok(dir)=&dir{
        if identity_text(dir).is_ok_and(|id|id==expected){
            match fs::read_dir(dir){
                Ok(iter)=>{
                    for (i,item) in iter.enumerate(){
                        lease.check_current().map_err(err)?;
                        if i>=PER_DIRECTORY.min(m.max_entries){delta.partial=true;enumerated=false;break;}
                        let item=match item{Ok(v)=>v,Err(_)=>{delta.partial=true;enumerated=false;continue;}};
                        let p=item.path();
                        if excluded(r,&p,profile){continue;}
                        let meta=match fs::symlink_metadata(&p){Ok(v)=>v,Err(_)=>{delta.partial=true;enumerated=false;continue;}};
                        if !permitted_metadata(&meta){delta.partial=true;continue;}
                        let e=match core::properties(&p){Ok(v)=>v,Err(_)=>{delta.partial=true;enumerated=false;continue;}};
                        if !r.hidden&&e.hidden{continue;}
                        // Directories never cross a device boundary. File
                        // identity is checked for query results, not read data.
                        if e.kind==Kind::Directory{
                            let id=match core::platform::identity(&p){Ok(v)=>v,Err(_)=>{delta.partial=true;continue;}};
                            if id.0.to_string()!=r.identity.0{delta.partial=true;continue;}
                        }
                        match child(&root,&p,&e){Ok(v)=>children.push(v),Err(_)=>delta.partial=true}
                    }
                },
                Err(_)=>unavailable=true,
            }
            // Do not publish a snapshot assembled from a replaced directory.
            if !identity_text(dir).is_ok_and(|id|id==expected)||descendant(&root,r,profile,rel,true,false).is_err(){unavailable=true;}
        }else{unavailable=true;}
    }else{unavailable=true;}
    lease.check_current().map_err(err)?;
    if current_root(r).is_none(){return Err("index root changed during reconciliation".into());}
    let tx=c.transaction().map_err(err)?;
    // Each directory's row changes and its durable sweep watermark commit
    // together. Cancellation/SQLite failure leaves the directory pending.
    if unavailable{
        delta.partial=true;
        if rel.is_empty(){
            tx.execute("UPDATE roots SET state='unavailable' WHERE id=?1",[r.id]).map_err(err)?;
        }else{
            delta.deleted+=remove_subtree(&tx,r.id,rel)?;
            let parent=Path::new(rel).parent().and_then(Path::to_str).unwrap_or("");
            tx.execute("UPDATE index_dirs SET dirty=1 WHERE root_id=?1 AND relative=?2",params![r.id,parent]).map_err(err)?;
        }
    }else{
        let old={
            let mut stmt=tx.prepare("SELECT relative,kind,name_fold,path_fold,extension,size,modified FROM entries WHERE root_id=?1 AND parent=?2").map_err(err)?;
            let rows=stmt.query_map(params![r.id,rel],|x|Ok((x.get::<_,String>(0)?,x.get::<_,String>(1)?,x.get::<_,String>(2)?,x.get::<_,String>(3)?,x.get::<_,String>(4)?,x.get::<_,Option<i64>>(5)?,x.get::<_,Option<i64>>(6)?))).map_err(err)?;
            rows.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?
        };
        let seen:HashSet<&str>=children.iter().map(|e|e.relative.as_str()).collect();
        if enumerated{
            for (old_rel,_,_,_,_,_,_) in &old{
                lease.check_current().map_err(err)?;
                if !seen.contains(old_rel.as_str()){delta.deleted+=remove_subtree(&tx,r.id,old_rel)?;}
            }
        }
        let mut indexed:i64=tx.query_row("SELECT count(*) FROM entries WHERE root_id=?1",[r.id],|x|x.get(0)).map_err(err)?;
        for e in children{
            lease.check_current().map_err(err)?;
            let old_kind:Option<String>=tx.query_row("SELECT kind FROM entries WHERE root_id=?1 AND relative=?2",params![r.id,e.relative],|x|x.get(0)).optional().map_err(err)?;
            let old_dir:Option<String>=tx.query_row("SELECT identity FROM index_dirs WHERE root_id=?1 AND relative=?2",params![r.id,e.relative],|x|x.get(0)).optional().map_err(err)?;
            if old_kind.as_deref().is_some_and(|k|k!=e.kind)||old_dir.as_ref().is_some_and(|id|e.dir_identity.as_ref()!=Some(id)){
                let n=remove_subtree(&tx,r.id,&e.relative)?;delta.deleted+=n;indexed=indexed.saturating_sub(n as i64);
            }
            let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM entries WHERE root_id=?1 AND relative=?2)",params![r.id,e.relative],|x|x.get(0)).map_err(err)?;
            if !exists&&indexed>=m.max_entries as i64{delta.partial=true;continue;}
            let n=tx.execute("INSERT INTO entries(root_id,relative,name_fold,path_fold,extension,kind,size,modified,parent) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
                ON CONFLICT(root_id,relative) DO UPDATE SET name_fold=excluded.name_fold,path_fold=excluded.path_fold,extension=excluded.extension,kind=excluded.kind,size=excluded.size,modified=excluded.modified,parent=excluded.parent
                WHERE entries.name_fold<>excluded.name_fold OR entries.path_fold<>excluded.path_fold OR entries.extension<>excluded.extension OR entries.kind<>excluded.kind OR entries.size IS NOT excluded.size OR entries.modified IS NOT excluded.modified OR entries.parent<>excluded.parent",
                params![r.id,e.relative,e.name_fold,e.path_fold,e.extension,e.kind,e.size,e.modified,rel]).map_err(err)?;
            if !exists{indexed+=1;delta.inserted+=n;}else{delta.changed+=n;}
            if let Some(identity)=e.dir_identity{
                if depth+1<m.max_depth{
                    tx.execute("INSERT OR IGNORE INTO index_dirs(root_id,relative,depth,identity) VALUES(?1,?2,?3,?4)",params![r.id,e.relative,(depth+1) as i64,identity]).map_err(err)?;
                }else{delta.partial=true;}
            }
        }
    }
    tx.execute("UPDATE index_dirs SET checked_cycle=?3,dirty=0 WHERE root_id=?1 AND relative=?2",params![r.id,rel,m.cycle]).map_err(err)?;
    tx.execute("UPDATE maintenance SET checked=checked+1,inserted=inserted+?2,changed=changed+?3,deleted=deleted+?4,partial=MAX(partial,?5) WHERE root_id=?1",
        params![r.id,delta.inserted as i64,delta.changed as i64,delta.deleted as i64,delta.partial]).map_err(err)?;
    let pending:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM index_dirs WHERE root_id=?1 AND (checked_cycle<?2 OR dirty=1))",params![r.id,m.cycle],|x|x.get(0)).map_err(err)?;
    let indexed:i64=tx.query_row("SELECT count(*) FROM entries WHERE root_id=?1",[r.id],|x|x.get(0)).map_err(err)?;
    let partial=m.partial||delta.partial;
    let report=json!({"indexed":indexed,"cycle":m.cycle,"checkedDirectories":m.checked+1,
        "inserted":m.inserted+delta.inserted as i64,"updated":m.changed+delta.changed as i64,"deleted":m.deleted+delta.deleted as i64,"partial":partial});
    let state=if unavailable&&rel.is_empty(){"unavailable"}else if pending{"catching-up"}else if partial{"partial-snapshot"}else{"ready-snapshot"};
    tx.execute("UPDATE roots SET state=?2,updated=?3,report=?4 WHERE id=?1",params![r.id,state,now(),report.to_string()]).map_err(err)?;
    if !pending{
        tx.execute("UPDATE maintenance SET next_cycle=?2,last_verified=CASE WHEN partial=0 THEN ?3 ELSE last_verified END,reason=?4 WHERE root_id=?1",
            params![r.id,now()+SWEEP_INTERVAL,now(),if partial{"partial compensation"}else{"cycle verified"}]).map_err(err)?;
    }
    lease.check_current().map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(true)
}
fn advance(c:&mut Connection,r:&Root,profile:&Path,lease:&core::plugins::Lease<()>)->Result<bool>{
    let mut m=require_config(c,r.id)?;
    if m.next_cycle>now(){return Ok(false);}
    let mut next:Option<(String,usize,String)>=c.query_row("SELECT relative,depth,identity FROM index_dirs WHERE root_id=?1 AND (checked_cycle<?2 OR dirty=1) ORDER BY dirty DESC,depth,relative LIMIT 1",params![r.id,m.cycle],|x|Ok((x.get(0)?,x.get::<_,u32>(1)? as usize,x.get(2)?))).optional().map_err(err)?;
    if next.is_none(){
        begin_cycle(c,r.id,"periodic compensation")?;m=require_config(c,r.id)?;
        next=c.query_row("SELECT relative,depth,identity FROM index_dirs WHERE root_id=?1 ORDER BY depth,relative LIMIT 1",[r.id],|x|Ok((x.get(0)?,x.get::<_,u32>(1)? as usize,x.get(2)?))).optional().map_err(err)?;
    }
    let (relative,depth,identity)=next.ok_or("authorized index has no root checkpoint")?;
    reconcile_directory(c,r,&m,profile,&relative,depth,&identity,lease)
}
// A single cooperative, bounded metadata writer per host. The durable per-
// directory cycle is resumed on restart; periodic reconciliation is not USN.
#[derive(Default)]
pub struct Maintenance{
    pub ready:AtomicBool,
    writer:Arc<Mutex<()>>,
    worker:Mutex<Option<(Cancel,JoinHandle<()>)>>,
}
impl Maintenance{
    pub fn stop(&self){
        if let Ok(mut slot)=self.worker.lock(){
            if let Some((cancel,thread))=slot.take(){cancel.cancel();thread.thread().unpark();let _=thread.join();}
        }
    }
    fn running(&self)->bool{self.worker.lock().is_ok_and(|s|s.as_ref().is_some_and(|(_,t)|!t.is_finished()))}
}
fn authorized_scopes(c:&Connection)->Result<bool>{c.query_row("SELECT EXISTS(SELECT 1 FROM maintenance WHERE paused=0)",[],|r|r.get(0)).map_err(err)}
fn root_reports(c:&Connection,running:bool)->Result<Vec<Value>>{roots(c)?.iter().map(|r|root_json(c,r,running)).collect()}
impl Host{
    pub fn index_start(&self)->Result<()>{
        let ctl=&self.index_maintenance;
        let eligible=ctl.ready.load(Ordering::Acquire)&&!self.closing.load(Ordering::Acquire)&&self.plugins.runtime().status().iter().any(|p|p.id==ID&&p.enabled&&p.grants.background);
        if !eligible{ctl.stop();return Ok(());}
        let has_scopes={let _guard=lock(&ctl.writer)?;db(&self.profile,false)?.map(|c|authorized_scopes(&c)).transpose()?.unwrap_or(false)};
        if !has_scopes{ctl.stop();return Ok(());}
        let mut slot=lock(&ctl.worker)?;
        if slot.as_ref().is_some_and(|(_,t)|!t.is_finished()){return Ok(());}
        if let Some((_,t))=slot.take(){let _=t.join();}
        let runtime=self.plugins.runtime().clone();let profile=self.profile.clone();let writer=ctl.writer.clone();
        let cancel=Cancel::default();let stop=cancel.clone();
        let thread=thread::Builder::new().name("file-studio-index".into()).spawn(move||{
            let mut cursor=0usize;
            while !stop.requested(){
                let step=(||->Result<bool>{
                    let Ok(_guard)=writer.try_lock()else{return Ok(false);};
                    if stop.requested(){return Ok(false);}
                    let Some(mut c)=db(&profile,false)?else{return Ok(false);};
                    let choices=roots(&c)?.into_iter().filter(|r|maintenance_config(&c,r.id).ok().flatten().is_some_and(|m|!m.paused&&m.next_cycle<=now())).collect::<Vec<_>>();
                    if choices.is_empty(){return Ok(false);}
                    let r=&choices[cursor%choices.len()];cursor=cursor.wrapping_add(1);
                    // Fresh cancel token per lease; disabling or revoking the
                    // grant invalidates it. stop() is also checked between steps.
                    let lease=runtime.acquire(ID,UNIT,Trigger::Maintenance,&stop,|_|Ok(())).map_err(err)?;
                    advance(&mut c,r,&profile,&lease)
                })();
                thread::park_timeout(if step==Ok(true){Duration::from_millis(150)}else{Duration::from_millis(750)});
            }
        }).map_err(err)?;
        *slot=Some((cancel,thread));Ok(())
    }
    pub fn index_authorize(&self,v:&Value)->Result<Value>{
        if !bool_field(v,"confirmed"){return Err("continuous index authorization must be confirmed".into());}
        let continuous=v["continuous"].as_bool().ok_or("continuous boolean required")?;
        let job=self.begin()?;let lease=self.plugins.runtime().acquire(ID,UNIT,Trigger::Foreground,&job.cancel,|_|Ok(())).map_err(err)?;
        let _guard=lock(&self.index_maintenance.writer)?;
        if !continuous{
            let Some(c)=db(&self.profile,false)?else{return Err("no index scope".into());};
            let r=scope(&c,str_field(v,"path")?)?;
            c.execute("DELETE FROM maintenance WHERE root_id=?1",[r.id]).map_err(err)?;
            c.execute("UPDATE roots SET state='stale' WHERE id=?1",[r.id]).map_err(err)?;
            drop(c);drop(_guard);self.index_start()?;return Ok(json!({"authorized":false}));
        }
        if !self.plugins.runtime().status().iter().any(|p|p.id==ID&&p.grants.background){return Err("explicit background permission required".into());}
        let root=local_directory(&path_field(v,"path")?)?;
        if under(&root,&self.profile){return Err("cannot index application profile".into());}
        let root_text=display(&root)?;let id=core::platform::identity(&root).map_err(err)?;
        let excluded=exclusions(v,&root,&self.profile)?.iter().map(|p|display(p)).collect::<Result<Vec<_>>>()?;
        let limits=limits(v)?;if limits.max_depth==0||limits.max_entries==0{return Err("continuous scope budgets must be positive".into());}
        let mut c=db(&self.profile,true)?.unwrap();
        let old:Option<i64>=c.query_row("SELECT id FROM roots WHERE path=?1",[&root_text],|r|r.get(0)).optional().map_err(err)?;
        if old.is_none()&&c.query_row("SELECT count(*) FROM roots",[],|r|r.get::<_,i64>(0)).map_err(err)?>=128{return Err("too many index roots".into());}
        let tx=c.transaction().map_err(err)?;
        // An explicit authorization may change exclusions/identity. Discard
        // the old snapshot rather than exposing now-excluded names.
        let rid=if let Some(n)=old{tx.execute("DELETE FROM maintenance WHERE root_id=?1",[n]).map_err(err)?;tx.execute("DELETE FROM entries WHERE root_id=?1",[n]).map_err(err)?;n}else{
            tx.execute("INSERT INTO roots(path,volume,identity,updated,state,report,exclusions) VALUES(?1,?2,?3,0,'catching-up','{}','[]')",params![root_text,id.0.to_string(),id.1.to_string()]).map_err(err)?;tx.last_insert_rowid()
        };
        tx.execute("UPDATE roots SET volume=?2,identity=?3,updated=?4,state='catching-up',report='{}',exclusions=?5,hidden=?6 WHERE id=?1",params![rid,id.0.to_string(),id.1.to_string(),now(),json!(excluded).to_string(),limits.include_hidden]).map_err(err)?;
        tx.execute("INSERT INTO maintenance(root_id,max_depth,max_entries) VALUES(?1,?2,?3)",params![rid,limits.max_depth as i64,limits.max_entries as i64]).map_err(err)?;
        tx.execute("INSERT INTO index_dirs(root_id,relative,depth,identity) VALUES(?1,'',0,?2)",params![rid,identity_text(&root)?]).map_err(err)?;
        lease.check_current().map_err(err)?;tx.commit().map_err(err)?;drop(c);drop(_guard);self.index_start()?;
        Ok(json!({"authorized":true,"path":root_text,"state":"catching-up"}))
    }
    pub fn index_pause(&self,v:&Value)->Result<Value>{
        if !bool_field(v,"confirmed"){return Err("index pause/resume must be confirmed".into());}
        let paused=v["paused"].as_bool().ok_or("paused boolean required")?;
        let job=self.begin()?;let _lease=self.plugins.runtime().acquire(ID,UNIT,Trigger::Foreground,&job.cancel,|_|Ok(())).map_err(err)?;
        let _guard=lock(&self.index_maintenance.writer)?;let Some(mut c)=db(&self.profile,false)?else{return Err("no index scope".into());};
        let r=scope(&c,str_field(v,"path")?)?;
        if c.execute("UPDATE maintenance SET paused=?2,next_cycle=0 WHERE root_id=?1",params![r.id,paused]).map_err(err)?!=1{return Err("no continuous scope".into());}
        if !paused{begin_cycle(&mut c,r.id,"explicit resume")?;}
        drop(c);drop(_guard);self.index_start()?;Ok(json!({"paused":paused}))
    }
    pub fn index_maintain(&self,v:&Value)->Result<Value>{
        if !bool_field(v,"confirmed"){return Err("index maintenance must be confirmed".into());}
        let job=self.begin()?;let lease=self.plugins.runtime().acquire(ID,UNIT,Trigger::Foreground,&job.cancel,|_|Ok(())).map_err(err)?;
        let _guard=lock(&self.index_maintenance.writer)?;let Some(mut c)=db(&self.profile,false)?else{return Err("no index scope".into());};
        let r=scope(&c,str_field(v,"path")?)?;require_config(&c,r.id)?;
        if bool_field(v,"invalidate"){begin_cycle(&mut c,r.id,"explicit compensation")?;}
        let n=count(v,"maxDirectories",16,64)?;let mut processed=0;
        for _ in 0..n{if !advance(&mut c,&r,&self.profile,&lease)?{break;}processed+=1;}
        let r=scope(&c,&r.path)?;Ok(json!({"processed":processed,"root":root_json(&c,&r,self.index_maintenance.running())?}))
    }
    pub fn index_status(&self)->Result<Value>{
        let job=self.begin()?;let lease=self.plugins.runtime().acquire(ID,"index-query",Trigger::Foreground,&job.cancel,|_|Ok(())).map_err(err)?;
        let running=self.index_maintenance.running();
        let data=if let Some(c)=db(&self.profile,false)?{json!({"roots":root_reports(&c,running)?,"databaseBytes":fs::metadata(self.profile.join("index.sqlite3")).map(|m|m.len()).unwrap_or(0),"maintenanceRunning":running})}else{json!({"roots":[],"databaseBytes":0,"maintenanceRunning":false})};
        lease.check_current().map_err(err)?;Ok(data)
    }
    pub fn index_build(&self,v:&Value)->Result<Value>{
        if !bool_field(v,"confirmed"){return Err("index scope must be explicitly authorized".into());}
        let job=self.begin()?;let lease=self.plugins.runtime().acquire(ID,"index-maintenance",Trigger::Foreground,&job.cancel,|_|Ok(())).map_err(err)?;
        let _guard=lock(&self.index_maintenance.writer)?;
        let raw=path_field(v,"path")?;
        if core::properties(&raw).map_err(err)?.kind!=Kind::Directory{return Err("index requires a physical folder".into());}
        let root=local_directory(&raw)?;
        if under(&root,&self.profile){return Err("cannot index the application profile".into());}
        let root_text=display(&root)?;let id=core::platform::identity(&root).map_err(err)?;
        let excluded=exclusions(v,&root,&self.profile)?;
        let excluded_text=excluded.iter().filter_map(|p|display(p).ok()).collect::<Vec<_>>();
        let mut c=db(&self.profile,true)?.unwrap();
        let old:Option<i64>=c.query_row("SELECT id FROM roots WHERE path=?1",[&root_text],|r|r.get(0)).optional().map_err(err)?;
        let root_count:i64=c.query_row("SELECT count(*) FROM roots",[],|r|r.get(0)).map_err(err)?;
        if old.is_none()&&root_count>=128{return Err("too many indexed roots".into());}
        let tx=c.transaction().map_err(err)?;
        let root_id=if let Some(n)=old{
            tx.execute("DELETE FROM maintenance WHERE root_id=?1",[n]).map_err(err)?;tx.execute("DELETE FROM entries WHERE root_id=?1",[n]).map_err(err)?;n
        }else{
            tx.execute("INSERT INTO roots(path,volume,identity,updated,state,report,exclusions) VALUES(?1,?2,?3,0,'building','{}','[]')",params![root_text,id.0.to_string(),id.1.to_string()]).map_err(err)?;
            tx.last_insert_rowid()
        };
        let mut inserted=0usize;let mut omitted=0usize;let mut failed=None;
        let mut stmt=tx.prepare("INSERT INTO entries(root_id,relative,name_fold,path_fold,extension,kind,size,modified,parent) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)").map_err(err)?;
        let summary=core::scan::walk_filtered(&root,limits(v)?,lease.cancel(),|e|!excluded.iter().any(|p|under(&e.path,p)),|e,_|{
            if failed.is_some(){return;}
            let Some(rel)=e.path.strip_prefix(&root).ok().and_then(Path::to_str)else{omitted+=1;return;};
            let Some(name)=e.name.to_str()else{omitted+=1;return;};
            let Some(full)=e.path.to_str()else{omitted+=1;return;};
            let size=e.size.and_then(|n|i64::try_from(n).ok());let modified=millis(e.modified).and_then(|n|i64::try_from(n).ok());
            let k=if e.kind==Kind::Directory{"directory"}else{"file"};
            let ext=e.path.extension().and_then(OsStr::to_str).unwrap_or("").to_lowercase();
            let parent=Path::new(rel).parent().and_then(Path::to_str).unwrap_or("");
            if let Err(e)=stmt.execute(params![root_id,rel,name.to_lowercase(),full.to_lowercase(),ext,k,size,modified,parent]){failed=Some(err(e));lease.cancel().cancel();}else{inserted+=1;}
        },|_|{}).map_err(err)?;
        drop(stmt);
        if let Some(e)=failed{return Err(e);}
        lease.check_current().map_err(err)?;
        if core::platform::identity(&root).map_err(err)?!=id{return Err("index root changed during build".into());}
        let state=if complete(&summary)&&omitted==0{"ready-snapshot"}else{"partial-snapshot"};
        let report=json!({"scan":super::summary(&summary),"indexed":inserted,"omittedUnicode":omitted});
        tx.execute("UPDATE roots SET volume=?1,identity=?2,updated=?3,state=?4,report=?5,exclusions=?6,hidden=?8 WHERE id=?7",params![id.0.to_string(),id.1.to_string(),now(),state,report.to_string(),json!(excluded_text).to_string(),root_id,bool_field(v,"hidden")]).map_err(err)?;
        lease.check_current().map_err(err)?;tx.commit().map_err(err)?;
        drop(c);drop(_guard);self.index_start()?;
        Ok(json!({"path":root_text,"state":state,"report":report}))
    }
    pub fn index_query(&self,v:&Value)->Result<Value>{
        let job=self.begin()?;let lease=self.plugins.runtime().acquire(ID,"index-query",Trigger::Foreground,&job.cancel,|_|Ok(())).map_err(err)?;
        let q=v["query"].as_str().unwrap_or("").to_lowercase();
        if q.len()>1024||q.contains('\0'){return Err("invalid index query".into());}
        let max=count(v,"maxResults",500,5000)?;if max==0{return Err("maxResults must be positive".into());}
        let Some(c)=db(&self.profile,false)?else{return Ok(json!({"rows":[],"roots":[],"staleCandidates":0,"candidates":0,"truncated":false}));};
        let roots=roots(&c)?;
        let available=roots.iter().filter_map(|r|Some((r.id,(r,current_root(r)?)))).collect::<HashMap<_,_>>();
        // FTS drives the cursor directly. Do not materialize/sort every matching
        // row before returning a bounded first page of a broad query.
        let fts=q.chars().count()>=3;
        let mut sql=String::from(if fts{"SELECT e.root_id,e.relative,e.kind FROM entries_fts JOIN entries e ON e.id=entries_fts.rowid WHERE entries_fts MATCH ?"}else{"SELECT e.root_id,e.relative,e.kind FROM entries e WHERE 1=1"});
        let mut args:Vec<rusqlite::types::Value>=Vec::new();
        if fts{
            args.push(format!("\"{}\"",q.replace('"',"\"\"")).into());
        }else if !q.is_empty(){
            sql.push_str(" AND (instr(e.name_fold,?)>0 OR instr(e.path_fold,?)>0)");args.push(q.clone().into());args.push(q.clone().into());
        }
        if let Some(ext)=v["extension"].as_str(){sql.push_str(" AND e.extension=?");args.push(ext.trim_start_matches('.').to_lowercase().into());}
        if let Some(kind)=v["kind"].as_str(){
            if !matches!(kind,"file"|"directory"){return Err("invalid index kind".into());}
            sql.push_str(" AND e.kind=?");args.push(kind.to_owned().into());
        }
        for (key,condition) in [("minSize"," AND e.size>=?"),("maxSize"," AND e.size<=?"),("modifiedSince"," AND e.modified>=?")]{
            if let Some(n)=v[key].as_u64(){sql.push_str(condition);args.push(i64::try_from(n).map_err(err)?.into());}
        }
        match v["sort"].as_str().unwrap_or("index"){
            "index"=>sql.push_str(if fts{" ORDER BY entries_fts.rowid"}else{" ORDER BY e.id"}),
            "name"=>sql.push_str(" ORDER BY e.name_fold,e.relative,e.id"),
            "modified"=>sql.push_str(" ORDER BY e.modified DESC,e.id"),
            "size"=>sql.push_str(" ORDER BY e.size DESC,e.id"),
            _=>return Err("unsupported index sort".into())
        }
        sql.push_str(" LIMIT 20001");
        let mut stmt=c.prepare(&sql).map_err(err)?;
        let mut candidates=stmt.query(rusqlite::params_from_iter(args)).map_err(err)?;
        let mut rows=Vec::new();let mut stale=0usize;let mut inspected=0usize;let mut truncated=false;let mut permitted=HashMap::new();let mut seen=HashSet::new();
        while let Some(row)=candidates.next().map_err(err)?{
            if lease.cancel().requested(){return Err("query cancelled".into());}
            if inspected>=20_000||rows.len()>=max{truncated=true;break;}
            inspected+=1;
            let id:i64=row.get(0).map_err(err)?;let relative:String=row.get(1).map_err(err)?;let kind:String=row.get(2).map_err(err)?;
            let Some((scope,root))=available.get(&id)else{stale+=1;continue;};
            let rel=PathBuf::from(relative);
            if rel.is_absolute()||rel.components().any(|x|!matches!(x,Component::Normal(_))){stale+=1;continue;}
            let Ok(p)=descendant(root,scope,&self.profile,rel.to_str().unwrap_or(""),kind=="directory",true)else{stale+=1;continue;};
            let Some(parent)=p.parent()else{stale+=1;continue;};
            let allowed=*permitted.entry(parent.to_owned()).or_insert_with(||fs::read_dir(parent).is_ok()&&parent.canonicalize().is_ok_and(|x|under(&x,root)));
            if !allowed{stale+=1;continue;}
            let Ok(e)=core::properties(&p)else{stale+=1;continue;};
            if (kind=="file"&&e.kind!=Kind::File)||(kind=="directory"&&e.kind!=Kind::Directory)||!p.canonicalize().is_ok_and(|x|under(&x,root)){stale+=1;continue;}
            // Return current metadata; reapply filters because index values can be stale.
            if let Some(min)=v["minSize"].as_u64(){if e.size.is_none_or(|s|s<min){stale+=1;continue;}}
            if let Some(max)=v["maxSize"].as_u64(){if e.size.is_none_or(|s|s>max){stale+=1;continue;}}
            if let Some(since)=v["modifiedSince"].as_u64(){if millis(e.modified).is_none_or(|s|s<since){stale+=1;continue;}}
            if !seen.insert(p){continue;}
            if let Ok(e)=entry(&e){rows.push(e);}else{stale+=1;}
        }
        lease.check_current().map_err(err)?;
        Ok(json!({"rows":rows,"roots":root_reports(&c,self.index_maintenance.running())?,"staleCandidates":stale,"candidates":inspected,"truncated":truncated}))
    }
    pub fn index_clear(&self,v:&Value)->Result<Value>{
        if !bool_field(v,"confirmed"){return Err("index deletion must be confirmed".into());}
        let job=self.begin()?;let lease=self.plugins.runtime().acquire(ID,"index-maintenance",Trigger::Foreground,&job.cancel,|_|Ok(())).map_err(err)?;
        let _guard=lock(&self.index_maintenance.writer)?;
        let Some(mut c)=db(&self.profile,false)?else{return Ok(json!(0));};
        let selected=if let Some(path)=v["path"].as_str(){Some(scope(&c,path)?.id)}else{None};
        let tx=c.transaction().map_err(err)?;
        let count=if let Some(id)=selected{tx.execute("DELETE FROM roots WHERE id=?1",[id]).map_err(err)?}else{tx.execute("DELETE FROM roots",[]).map_err(err)?};
        lease.check_current().map_err(err)?;tx.commit().map_err(err)?;
        // Compact and purge deleted names from the app-owned database.
        c.execute_batch("VACUUM;").map_err(err)?;drop(c);drop(_guard);self.index_start()?;Ok(json!(count))
    }
}
