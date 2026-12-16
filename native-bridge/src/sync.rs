//! Explicit one-way fill-only synchronization. Existing target objects,
//! including conflicting names, are never overwritten, removed or renamed.
//! Directory creation and each file copy share the existing recovery journal.
use super::*;
use file_studio::plugins::{Trigger,official::COMPARE};
use std::collections::{BTreeMap,HashSet};

struct Item{source:Selected,target:PathBuf,kind:Kind}
pub struct SyncPlan{
    generation:u64,items:Vec<Item>,
    source_dirs:BTreeMap<PathBuf,(u64,u64)>,
    target_dirs:BTreeMap<PathBuf,(u64,u64)>,
    skipped:Vec<core::operations::Preview>,
}
fn identity(p:&Path)->Result<(u64,u64)>{core::platform::identity(p).map_err(err)}
fn directory(p:&Path)->Result<PathBuf>{index::local_directory(p).map_err(|e|format!("sync requires a physical local fixed-drive folder: {e}"))}
fn check_dirs(p:&Path,dirs:&BTreeMap<PathBuf,(u64,u64)>)->Result<()>{
    let canonical=directory(p)?;
    if canonical!=p{return Err("directory path changed; replan synchronization".into());}
    // Check every recorded ancestor, not only the last directory.
    for ancestor in p.ancestors(){
        if let Some(id)=dirs.get(ancestor){if identity(ancestor)?!=*id{return Err("directory identity changed; replan synchronization".into());}}
    }
    if !dirs.contains_key(p){return Err("destination/source parent was not admitted by the preview".into());}
    Ok(())
}
fn safe_leaf(p:&Path)->Result<fs::Metadata>{
    let m=fs::symlink_metadata(p).map_err(err)?;
    if !index::permitted_metadata(&m){return Err("offline, reparse or special file in synchronization scope".into());}
    Ok(m)
}
impl Host{
    pub fn sync_prepare(&self,v:&Value)->Result<Value>{
        let job=self.begin()?;
        lock(&self.state)?.pending=None;
        let lease=self.plugins.runtime().acquire(COMPARE,"compare",Trigger::Foreground,&job.cancel,|_|Ok(Mutex::new(()))).map_err(err)?;
        let source=directory(&path_field(v,"source")?)?;
        let target=directory(&path_field(v,"target")?)?;
        if index::under(&source,&target)||index::under(&target,&source){return Err("synchronization roots must not overlap".into());}
        if index::under(&self.profile,&source)||index::under(&source,&self.profile)||index::under(&self.profile,&target)||index::under(&target,&self.profile){return Err("synchronization must exclude the application profile".into());}
        let mut source_dirs=BTreeMap::from([(source.clone(),identity(&source)?)]);
        let mut target_dirs=BTreeMap::from([(target.clone(),identity(&target)?)]);
        let mut entries=Vec::new();
        let scan=core::scan::walk_filtered(&source,core::scan::Limits{max_depth:64,max_entries:10_000,include_hidden:true},lease.cancel(),|e|safe_leaf(&e.path).is_ok(),|e,depth|entries.push((e.clone(),depth)),|_|{}).map_err(err)?;
        if scan.cancelled||scan.truncated||scan.depth_limited>0||scan.errors>0||scan.skipped_links>0||scan.skipped_devices>0||scan.skipped_excluded>0{return Err("incomplete or unsafe source enumeration; no synchronization plan published".into());}
        entries.sort_by(|(a,da),(b,db)|da.cmp(db).then(a.path.cmp(&b.path)));
        let mut names=HashSet::new();let mut blocked=HashSet::new();let mut planned_dirs=HashSet::new();
        let mut items=Vec::new();let mut skipped=Vec::new();let mut preview_rows=Vec::new();
        let mut bytes=0u64;
        for (entry,_) in entries{
            lease.check_current().map_err(err)?;
            let rel=entry.path.strip_prefix(&source).map_err(err)?;
            let key=rel.to_str().ok_or("non-Unicode synchronization path")?.to_lowercase();
            if !names.insert(key){return Err("ambiguous case-folded source names; choose a smaller synchronization scope".into());}
            for component in rel.components(){if let std::path::Component::Normal(name)=component{core::validate_name(name).map_err(err)?;}else{return Err("invalid synchronization path".into());}}
            let dst=target.join(rel);
            let parent=dst.parent().ok_or("missing destination parent")?;
            let src_parent=entry.path.parent().ok_or("missing source parent")?;
            check_dirs(src_parent,&source_dirs)?;
            let metadata=safe_leaf(&entry.path)?;
            let current=core::properties(&entry.path).map_err(err)?;
            if current.kind!=entry.kind{return Err("source type changed during synchronization preview".into());}
            if entry.kind==Kind::Directory{
                let p=directory(&entry.path)?;
                if p!=entry.path||!metadata.is_dir(){return Err("source directory changed".into());}
                source_dirs.insert(p,identity(&entry.path)?);
            }else if !metadata.is_file(){return Err("source file changed".into());}
            if blocked.contains(parent){
                if entry.kind==Kind::Directory{blocked.insert(dst.clone());}
                preview_rows.push(json!({"source":display(&entry.path)?,"destination":display(&dst)?,"action":"blocked","reason":"ancestor-conflict"}));
                skipped.push(core::operations::Preview{source:entry.path,destination:dst,existing:false,skipped:true});continue;
            }
            let exists=if planned_dirs.contains(parent){None}else{
                check_dirs(parent,&target_dirs)?;
                match fs::symlink_metadata(&dst){Ok(m)=>Some(m),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>None,Err(e)=>return Err(err(e))}
            };
            if let Some(m)=exists{
                if entry.kind==Kind::Directory&&m.is_dir()&&index::permitted_metadata(&m){
                    let p=directory(&dst)?;
                    // Case aliases and redirects are not admitted as shared directories.
                    if p==dst{target_dirs.insert(p,identity(&dst)?);continue;}
                }
                if entry.kind==Kind::Directory{blocked.insert(dst.clone());}
                preview_rows.push(json!({"source":display(&entry.path)?,"destination":display(&dst)?,"action":"keepExisting","reason":"target-exists"}));
                skipped.push(core::operations::Preview{source:entry.path,destination:dst,existing:true,skipped:true});continue;
            }
            let captured=Selected::capture(&entry.path).map_err(err)?;
            if entry.kind==Kind::Directory{planned_dirs.insert(dst.clone());}
            else{bytes=bytes.saturating_add(current.size.unwrap_or(0));}
            preview_rows.push(json!({"source":display(&entry.path)?,"destination":display(&dst)?,"action":if entry.kind==Kind::Directory{"createDirectory"}else{"copy"}}));
            items.push(Item{source:captured,target:dst,kind:entry.kind});
        }
        lease.check_current().map_err(err)?;
        let count=items.len();let retained=skipped.len();let token=self.token()?;
        let plan=SyncPlan{generation:lease.generation(),items,source_dirs,target_dirs,skipped};
        lock(&self.state)?.pending=Some((token,Work::Sync(plan)));
        Ok(json!({"token":token,"items":preview_rows,"scheduled":count,"retained":retained,"logicalBytes":bytes,"mode":"fillMissing","directoryMetadata":"new directories use target defaults; no ACL or directory-stream synchronization"}))
    }
    pub fn sync_execute(&self,mut plan:SyncPlan,cancel:&Cancel)->Result<Outcome>{
        let lease=self.plugins.runtime().acquire(COMPARE,"compare",Trigger::Foreground,cancel,|_|Ok(Mutex::new(()))).map_err(err)?;
        if lease.generation()!=plan.generation{return Err("synchronization preview expired; replan".into());}
        let total=plan.items.len();
        let mut out=Outcome{skipped:plan.skipped,..Default::default()};
        for (i,item) in plan.items.into_iter().enumerate(){
            if lease.cancel().checkpoint(){out.unstarted=total-i;out.stopped_reason=Some("cancelled".into());break;}
            let admission=(||->Result<Plan>{
                lease.check_current().map_err(err)?;
                check_dirs(item.source.path.parent().ok_or("missing source parent")?,&plan.source_dirs)?;
                check_dirs(item.target.parent().ok_or("missing target parent")?,&plan.target_dirs)?;
                safe_leaf(&item.source.path)?;
                if !item.source.unchanged(){return Err("source changed after preview".into());}
                match fs::symlink_metadata(&item.target){Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},_=>return Err("target appeared or is unavailable; no overwrite".into())}
                if item.kind==Kind::Directory{Ok(Plan::create(item.target.clone(),true))}else{item.source.plan(Action::Copy,Some(item.target.clone())).map_err(err)}
            })();
            let p=match admission{Ok(p)=>p,Err(e)=>{out.unstarted=total-i;out.stopped_reason=Some(e);break;}};
            self.progress("operations",i,0,0);
            let mut record=None;
            let n=tasks::run_batch_journaled(vec![p],lease.cancel(),false,Some(&self.journal),|_,r|record=Some(r),|b,t|self.progress("operations",i,b,t));
            if n==0{out.unstarted=total-i;out.stopped_reason=Some("cancelled".into());break;}
            let r=record.ok_or("missing operation result")?;
            let ok=r.result.is_ok()&&r.warning.is_none();
            if ok&&item.kind==Kind::Directory{
                if let Some(stamp)=r.after.as_ref(){plan.target_dirs.insert(item.target.clone(),stamp.identity());}
            }
            out.records.push(r);
            // Fail closed after first error; later items are never blindly replayed.
            if !ok{out.unstarted=total-i-1;out.stopped_reason=Some("sync stopped after failed or uncertain item; inspect history and replan".into());break;}
        }
        Ok(out)
    }
}
