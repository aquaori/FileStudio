//! Official, trusted in-process modules. Only implemented commands are registered.
//! Heavy external parsers/process adapters are intentionally not in this registry yet.
use super::{Budget,Command,Lease,Manifest,Policy,Runtime,Trigger,UnitManifest};
use crate::{self as core,Entry,Kind,operations::{Outcome,Preview,Selected},scan::{self,Limits,Omission,Summary},tasks::{self,Action,Cancel,Plan,journal::Journal}};
use std::{collections::{BTreeMap,BTreeSet},ffi::OsString,fs,io::{self,Read,Write},path::{Path,PathBuf},sync::Mutex};
const DEMAND:&[Policy]=&[Policy::OnDemand];
const WARM:&[Policy]=&[Policy::OnDemand,Policy::Prewarm,Policy::WarmPool];
pub const STORAGE:&str="official.storage";
pub const SEARCH:&str="official.search";
pub const COMPARE:&str="official.compare";
pub const SHELF:&str="official.shelf";
pub const BATCH:&str="official.batch";
pub const MANIFESTS:&[Manifest]=&[
    Manifest{id:STORAGE,name:"空间分析",version:"0.2.0",host_api:1,dependencies:&[],units:&[UnitManifest{id:"scan",policies:DEMAND,estimated_mib:20,idle_seconds:0}],commands:&[Command{id:"storage.scan",label:"分析文件夹空间",unit:"scan",scope:"explicit-directory"},Command{id:"storage.duplicates",label:"查找重复文件与空目录",unit:"scan",scope:"explicit-directory-content-read"}]},
    Manifest{id:SEARCH,name:"范围搜索",version:"0.1.0",host_api:1,dependencies:&[],units:&[UnitManifest{id:"query",policies:DEMAND,estimated_mib:20,idle_seconds:0}],commands:&[Command{id:"search.scope",label:"搜索所选目录及子目录",unit:"query",scope:"explicit-directory"}]},
    Manifest{id:COMPARE,name:"目录比较",version:"0.2.0",host_api:1,dependencies:&[],units:&[UnitManifest{id:"compare",policies:DEMAND,estimated_mib:32,idle_seconds:0}],commands:&[Command{id:"compare.inspect",label:"比较两个目录",unit:"compare",scope:"two-explicit-directories"},Command{id:"compare.fill",label:"预演并补齐目标缺失项",unit:"compare",scope:"two-explicit-directories-confirmed-no-overwrite"}]},
    Manifest{id:SHELF,name:"文件暂存台",version:"0.1.0",host_api:1,dependencies:&[],units:&[UnitManifest{id:"references",policies:WARM,estimated_mib:2,idle_seconds:60}],commands:&[Command{id:"shelf.list",label:"打开暂存台",unit:"references",scope:"local-references"},Command{id:"shelf.add",label:"添加所选文件到暂存台",unit:"references",scope:"selected-items"},Command{id:"shelf.remove",label:"移除暂存引用",unit:"references",scope:"local-references"}]},
    Manifest{id:BATCH,name:"批量重命名",version:"0.1.0",host_api:1,dependencies:&[],units:&[UnitManifest{id:"rename",policies:DEMAND,estimated_mib:8,idle_seconds:0}],commands:&[Command{id:"batch.rename",label:"预览并批量重命名",unit:"rename",scope:"selected-items-confirmed-write"}]},
];
#[derive(Clone)]pub struct OfficialRuntime { runtime:Runtime, shelf_path:Option<PathBuf> }
impl OfficialRuntime{
    pub fn open(settings:Option<PathBuf>)->io::Result<Self>{
        Self::open_with_manifests(settings,MANIFESTS)
    }
    /// Trusted frontend can add its separately packaged execution adapters.
    pub fn open_with_manifests(settings:Option<PathBuf>,manifests:&'static [Manifest])->io::Result<Self>{
        let shelf_path=settings.as_ref().map(|p|p.with_file_name("shelf.bin"));
        Ok(Self{runtime:Runtime::open(manifests,settings,Budget::default())?,shelf_path})
    }
    pub fn runtime(&self)->&Runtime{&self.runtime}
    fn acquire(&self,id:&str,unit:&str,cancel:&Cancel)->io::Result<Lease<Mutex<()>>>{
        self.runtime.acquire(id,unit,Trigger::Foreground,cancel,|_|Ok(Mutex::new(())))
    }
    pub fn storage(&self,root:&Path,limits:Limits,cancel:&Cancel)->io::Result<StorageReport>{
        let lease=self.acquire(STORAGE,"scan",cancel)?;
        let report=storage_impl(root,limits,lease.cancel())?;lease.check_current()?;Ok(report)
    }
    pub fn duplicates(&self,root:&Path,limits:core::duplicates::DuplicateLimits,cancel:&Cancel)->io::Result<core::duplicates::DuplicateReport>{
        let lease=self.acquire(STORAGE,"scan",cancel)?;
        let report=core::duplicates::detect(root,limits,lease.cancel())?;lease.check_current()?;Ok(report)
    }
    pub fn search(&self,root:&Path,query:&str,glob:bool,limits:Limits,max_results:usize,cancel:&Cancel)->io::Result<SearchReport>{
        let lease=self.acquire(SEARCH,"query",cancel)?;
        let report=search_impl(root,query,glob,limits,max_results,lease.cancel())?;lease.check_current()?;Ok(report)
    }
    pub fn compare(&self,left:&Path,right:&Path,verify_contents:bool,cancel:&Cancel)->io::Result<CompareReport>{
        let lease=self.acquire(COMPARE,"compare",cancel)?;
        let report=compare_impl(left,right,verify_contents,lease.cancel())?;lease.check_current()?;Ok(report)
    }
    fn shelf_path(&self)->io::Result<&Path>{self.shelf_path.as_deref().ok_or_else(||core::invalid("shelf requires a local settings directory"))}
    pub fn shelf_list(&self,cancel:&Cancel)->io::Result<Vec<ShelfRef>>{
        let lease=self.acquire(SHELF,"references",cancel)?;
        let _lock=lease.engine().lock().unwrap_or_else(|e|e.into_inner());lease.check_current()?;
        let mut shelf=Shelf::load(self.shelf_path()?)?;
        for item in &mut shelf.items{if cancel.requested(){return Err(super::interrupted());}item.available=core::platform::identity(&item.path).is_ok_and(|id|id==item.identity);}
        lease.check_current()?;Ok(shelf.items)
    }
    pub fn shelf_add(&self,paths:&[PathBuf],cancel:&Cancel)->io::Result<Vec<ShelfRef>>{
        if paths.is_empty()||paths.len()>1024{return Err(core::invalid("invalid shelf selection count"));}
        let lease=self.acquire(SHELF,"references",cancel)?;
        let _lock=lease.engine().lock().unwrap_or_else(|e|e.into_inner());lease.check_current()?;
        let path=self.shelf_path()?;let mut shelf=Shelf::load(path)?;
        let mut added=Vec::new();
        for path in paths{
            lease.check_current()?;
            let (path,_)=core::source(path)?;
            let identity=core::platform::identity(&path)?;
            if shelf.items.iter().any(|x|x.identity==identity){continue;}
            if shelf.items.len()>=4096{return Err(core::invalid("shelf item limit reached"));}
            let id=shelf.next;shelf.next=shelf.next.checked_add(1).ok_or_else(||core::invalid("shelf ID exhausted"))?;
            let item=ShelfRef{id,path,identity,available:true};shelf.items.push(item.clone());added.push(item);
        }
        lease.check_current()?;shelf.save(path)?;Ok(added)
    }
    pub fn shelf_remove(&self,ids:&[u64],cancel:&Cancel)->io::Result<usize>{
        let lease=self.acquire(SHELF,"references",cancel)?;
        let _lock=lease.engine().lock().unwrap_or_else(|e|e.into_inner());lease.check_current()?;
        let path=self.shelf_path()?;let mut shelf=Shelf::load(path)?;let before=shelf.items.len();
        let ids:BTreeSet<_>=ids.iter().copied().collect();shelf.items.retain(|x|!ids.contains(&x.id));
        lease.check_current()?;shelf.save(path)?;Ok(before-shelf.items.len())
    }
    pub fn batch_preview(&self,requests:&[(PathBuf,OsString)],cancel:&Cancel)->io::Result<RenameBatch>{
        let lease=self.acquire(BATCH,"rename",cancel)?;
        let mut batch=RenameBatch::prepare(requests,lease.cancel())?;batch.generation=lease.generation();
        lease.check_current()?;Ok(batch)
    }
    pub fn batch_execute(&self,batch:RenameBatch,journal:&Journal,cancel:&Cancel)->io::Result<Outcome>{
        let lease=self.acquire(BATCH,"rename",cancel)?;
        if batch.generation!=lease.generation(){return Err(super::interrupted());}
        // The real outcome is returned even when a plugin is disabled mid-operation.
        // No stale result can claim a completed mutation did not happen.
        Ok(batch.execute(journal,lease.cancel()))
    }
}

#[derive(Debug,Clone)]pub struct SizeRow {pub path:PathBuf,pub logical_bytes:u64,pub files:u64}
#[derive(Debug)]pub struct StorageReport{
    pub logical_bytes:u64,pub groups:Vec<SizeRow>,pub largest:Vec<SizeRow>,
    pub other_group_bytes:u64,pub scan:Summary,pub omissions:Vec<Omission>,
}
fn storage_impl(root:&Path,limits:Limits,cancel:&Cancel)->io::Result<StorageReport>{
    if core::properties(root)?.kind!=Kind::Directory{return Err(core::invalid("storage scan requires a physical folder"));}
    let root=root.canonicalize()?;
    let mut logical_bytes=0u64;let mut other_group_bytes=0u64;
    let mut groups:BTreeMap<PathBuf,(u64,u64)>=BTreeMap::new();let mut largest=Vec::new();let mut omissions=Vec::new();
    let summary=scan::walk(&root,limits,cancel,|entry,_|{
        if entry.kind!=Kind::File{return;}
        let size=entry.size.unwrap_or(0);logical_bytes=logical_bytes.saturating_add(size);
        let top=entry.path.strip_prefix(&root).ok().and_then(|p|p.components().next()).map(|c|root.join(c.as_os_str())).unwrap_or_else(||entry.path.clone());
        if groups.contains_key(&top)||groups.len()<4096{
            let row=groups.entry(top).or_default();row.0=row.0.saturating_add(size);row.1=row.1.saturating_add(1);
        }else{other_group_bytes=other_group_bytes.saturating_add(size);}
        if largest.len()<50||largest.last().is_some_and(|row:&SizeRow|row.logical_bytes<size){
            largest.push(SizeRow{path:entry.path.clone(),logical_bytes:size,files:1});
            largest.sort_by_key(|x|std::cmp::Reverse(x.logical_bytes));largest.truncate(50);
        }
    },|o|if omissions.len()<100{omissions.push(o)})?;
    let mut groups=groups.into_iter().map(|(path,(logical_bytes,files))|SizeRow{path,logical_bytes,files}).collect::<Vec<_>>();
    groups.sort_by_key(|x|std::cmp::Reverse(x.logical_bytes));
    Ok(StorageReport{logical_bytes,groups,largest,other_group_bytes,scan:summary,omissions})
}
#[derive(Debug)]pub struct SearchReport{pub rows:Vec<Entry>,pub matches:usize,pub scan:Summary,pub omissions:Vec<Omission>}
fn search_impl(root:&Path,query:&str,glob:bool,limits:Limits,max_results:usize,cancel:&Cancel)->io::Result<SearchReport>{
    if query.trim().is_empty()||query.len()>1024||!(1..=5000).contains(&max_results){return Err(core::invalid("invalid search request"));}
    let q=query.to_lowercase();let mut rows=Vec::new();let mut matches=0usize;let mut omissions=Vec::new();
    let summary=scan::walk(root,limits,cancel,|e,_|{
        let name=e.name.to_string_lossy();
        if (glob&&core::navigation::glob_match(&q,&name))||(!glob&&name.to_lowercase().contains(&q)){
            matches+=1;if rows.len()<max_results{rows.push(e.clone());}
        }
    },|o|if omissions.len()<100{omissions.push(o)})?;
    core::sort_entries(&mut rows,core::Sort::Name,false);
    Ok(SearchReport{rows,matches,scan:summary,omissions})
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub enum Difference{OnlyLeft,OnlyRight,TypeMismatch,MetadataDifferent,MetadataMatch,ContentVerified,ContentDifferentOrUnreadable,Uncertain}
#[derive(Debug,Clone)]pub struct CompareRow{pub relative:PathBuf,pub left:Option<Entry>,pub right:Option<Entry>,pub difference:Difference}
#[derive(Debug)]pub struct CompareReport{pub rows:Vec<CompareRow>,pub left_scan:Summary,pub right_scan:Summary,pub omissions:Vec<Omission>}
fn incomplete(s:&Summary)->bool{s.truncated||s.cancelled||s.errors>0||s.depth_limited>0||s.skipped_devices>0||s.skipped_links>0}
fn compare_impl(left:&Path,right:&Path,verify_contents:bool,cancel:&Cancel)->io::Result<CompareReport>{
    if core::properties(left)?.kind!=Kind::Directory||core::properties(right)?.kind!=Kind::Directory{return Err(core::invalid("compare requires two physical folders"));}
    let left=left.canonicalize()?;let right=right.canonicalize()?;
    if core::path_eq(&left,&right){return Err(core::invalid("choose two different folders"));}
    let limits=Limits{max_depth:64,max_entries:20_000,include_hidden:true};
    let mut omissions=Vec::new();let mut a=BTreeMap::new();let mut b=BTreeMap::new();
    let left_scan=scan::walk(&left,limits,cancel,|e,_|{if let Ok(rel)=e.path.strip_prefix(&left){a.insert(rel.to_owned(),e.clone());}},|o|if omissions.len()<100{omissions.push(o)})?;
    let right_scan=scan::walk(&right,limits,cancel,|e,_|{if let Ok(rel)=e.path.strip_prefix(&right){b.insert(rel.to_owned(),e.clone());}},|o|if omissions.len()<100{omissions.push(o)})?;
    let uncertain=incomplete(&left_scan)||incomplete(&right_scan);
    let keys=a.keys().chain(b.keys()).cloned().collect::<BTreeSet<_>>();
    let mut rows=Vec::with_capacity(keys.len());
    struct Observer<'a>(&'a Cancel);impl core::CopyObserver for Observer<'_>{fn cancelled(&self)->bool{self.0.requested()}}
    for relative in keys{
        if cancel.requested(){return Err(super::interrupted());}
        let l=a.remove(&relative);let r=b.remove(&relative);
        let difference=match (&l,&r){
            (Some(_),None)=>if uncertain{Difference::Uncertain}else{Difference::OnlyLeft},
            (None,Some(_))=>if uncertain{Difference::Uncertain}else{Difference::OnlyRight},
            (Some(l),Some(r)) if l.kind!=r.kind=>Difference::TypeMismatch,
            (Some(l),Some(r)) if l.kind==Kind::File&&verify_contents=>{
                if core::verify_tree_observed(&l.path,&r.path,&mut Observer(cancel)).is_ok(){Difference::ContentVerified}else{Difference::ContentDifferentOrUnreadable}
            }
            (Some(l),Some(r)) if l.size==r.size&&l.modified==r.modified=>Difference::MetadataMatch,
            (Some(_),Some(_))=>Difference::MetadataDifferent,
            _=>Difference::Uncertain,
        };
        rows.push(CompareRow{relative,left:l,right:r,difference});
    }
    Ok(CompareReport{rows,left_scan,right_scan,omissions})
}

#[derive(Debug,Clone)]pub struct ShelfRef{pub id:u64,pub path:PathBuf,pub identity:(u64,u64),pub available:bool}
struct Shelf{next:u64,items:Vec<ShelfRef>}
impl Shelf{
    fn load(path:&Path)->io::Result<Self>{
        let mut data=Vec::new();match fs::File::open(path){Ok(f)=>{f.take(8*1024*1024+1).read_to_end(&mut data)?;},Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(Self{next:1,items:Vec::new()}),Err(e)=>return Err(e)};
        if data.len()>8*1024*1024||!data.starts_with(b"FSSHELF\x01"){return Err(core::invalid("invalid shelf store"));}
        let mut at=8usize;
        fn take<'a>(data:&'a[u8],at:&mut usize,n:usize)->io::Result<&'a[u8]>{let end=at.checked_add(n).ok_or_else(||core::invalid("shelf overflow"))?;let result=data.get(*at..end).ok_or_else(||core::invalid("truncated shelf store"))?;*at=end;Ok(result)}
        fn number(data:&[u8],at:&mut usize)->io::Result<u64>{Ok(u64::from_le_bytes(take(data,at,8)?.try_into().unwrap()))}
        let next=number(&data,&mut at)?;let n=number(&data,&mut at)?;
        if next==0||n>4096{return Err(core::invalid("invalid shelf count"));}
        let mut items=Vec::new();let mut ids=BTreeSet::new();
        for _ in 0..n{
            let id=number(&data,&mut at)?;let identity=(number(&data,&mut at)?,number(&data,&mut at)?);let bytes=number(&data,&mut at)?;
            if id==0||id>=next||!ids.insert(id)||bytes>65536{return Err(core::invalid("invalid shelf entry"));}
            let raw=take(&data,&mut at,bytes as usize)?;
            #[cfg(windows)]let path={use std::os::windows::ffi::OsStringExt;if raw.len()%2!=0{return Err(core::invalid("invalid shelf path bytes"));}let wide=raw.chunks_exact(2).map(|x|u16::from_le_bytes([x[0],x[1]])).collect::<Vec<_>>();if wide.contains(&0){return Err(core::invalid("NUL in shelf path"));}PathBuf::from(OsString::from_wide(&wide))};
            #[cfg(unix)]let path={use std::os::unix::ffi::OsStringExt;if raw.contains(&0){return Err(core::invalid("NUL in shelf path"));}PathBuf::from(OsString::from_vec(raw.to_vec()))};
            #[cfg(not(any(windows,unix)))]let path=PathBuf::from(String::from_utf8(raw.to_vec()).map_err(|_|core::invalid("invalid shelf path"))?);
            if !path.is_absolute(){return Err(core::invalid("relative shelf path"));}
            items.push(ShelfRef{id,path,identity,available:false});
        }
        if at!=data.len(){return Err(core::invalid("trailing shelf data"));}
        Ok(Self{next,items})
    }
    fn save(&self,path:&Path)->io::Result<()>{
        let mut data=b"FSSHELF\x01".to_vec();data.extend_from_slice(&self.next.to_le_bytes());data.extend_from_slice(&(self.items.len() as u64).to_le_bytes());
        for item in &self.items{
            data.extend_from_slice(&item.id.to_le_bytes());data.extend_from_slice(&item.identity.0.to_le_bytes());data.extend_from_slice(&item.identity.1.to_le_bytes());
            #[cfg(windows)]let bytes={use std::os::windows::ffi::OsStrExt;item.path.as_os_str().encode_wide().flat_map(u16::to_le_bytes).collect::<Vec<_>>()};
            #[cfg(unix)]let bytes={use std::os::unix::ffi::OsStrExt;item.path.as_os_str().as_bytes().to_vec()};
            #[cfg(not(any(windows,unix)))]let bytes=item.path.to_string_lossy().as_bytes().to_vec();
            if bytes.len()>65536{return Err(core::invalid("shelf path too long"));}
            data.extend_from_slice(&(bytes.len() as u64).to_le_bytes());data.extend(bytes);
            if data.len()>8*1024*1024{return Err(core::invalid("shelf capacity exceeded"));}
        }
        let parent=core::parent_of(path)?;fs::create_dir_all(parent)?;let stage=core::stage(parent)?;let tmp=stage.0.join("shelf.bin");
        let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;f.write_all(&data)?;f.sync_all()?;drop(f);fs::rename(tmp,path)
    }
}

struct RenameItem{plan:Plan,preview:Preview,parent:PathBuf,parent_id:(u64,u64)}
pub struct RenameBatch{items:Vec<RenameItem>,generation:u64}
impl RenameBatch{
    fn prepare(requests:&[(PathBuf,OsString)],cancel:&Cancel)->io::Result<Self>{
        if requests.is_empty()||requests.len()>1024{return Err(core::invalid("invalid rename count"));}
        let mut items=Vec::new();let mut sources=BTreeSet::new();let mut targets=BTreeSet::new();
        for (source,name) in requests{
            if cancel.requested(){return Err(super::interrupted());}
            core::validate_name(name)?;
            let selected=Selected::capture(source)?;
            let parent=core::parent_of(&selected.path)?.canonicalize()?;let parent_id=core::platform::identity(&parent)?;
            let dest=parent.join(name);
            let source_key=key(&selected.path);let target_key=key(&dest);
            if !sources.insert(source_key)||!targets.insert(target_key){return Err(core::invalid("duplicate rename source or target"));}
            let existing=match fs::symlink_metadata(&dest){Ok(_)=>true,Err(e) if e.kind()==io::ErrorKind::NotFound=>false,Err(e)=>return Err(e)};
            let same=core::path_eq(&selected.path,&dest);
            if existing&&(!same||core::platform::identity(&dest)?!=core::platform::identity(&selected.path)?){return Err(io::Error::new(io::ErrorKind::AlreadyExists,format!("rename collision: {}",dest.display())));}
            let skipped=selected.path==dest;
            let plan=selected.plan(Action::Move,Some(dest.clone()))?;
            items.push(RenameItem{plan,preview:Preview{source:selected.path,destination:dest,existing,skipped},parent,parent_id});
        }
        // Parent/child renames require an explicit two-phase transactional planner.
        // This initial module rejects them rather than performing ambiguous partial moves.
        for a in &items{if items.iter().any(|b|!core::path_eq(&a.preview.source,&b.preview.source)&&b.preview.source.ancestors().any(|p|core::path_eq(p,&a.preview.source))){return Err(core::invalid("overlapping rename selection"));}}
        Ok(Self{items,generation:0})
    }
    pub fn preview(&self)->impl Iterator<Item=&Preview>{self.items.iter().map(|i|&i.preview)}
    fn execute(self,journal:&Journal,cancel:&Cancel)->Outcome{
        let mut out=Outcome::default();let total=self.items.len();
        for (i,item) in self.items.into_iter().enumerate(){
            if cancel.requested(){out.unstarted=total-i;out.stopped_reason=Some("cancelled".into());break;}
            if item.preview.skipped{out.skipped.push(item.preview);continue;}
            if !core::platform::identity(&item.parent).is_ok_and(|id|id==item.parent_id){out.unstarted=total-i;out.stopped_reason=Some("rename parent changed; replan".into());break;}
            if tasks::run_batch_journaled(vec![item.plan],cancel,false,Some(journal),|_,r|out.records.push(r),|_,_|{})==0{out.unstarted=total-i;out.stopped_reason=Some("cancelled".into());break;}
        }out
    }
}
fn key(path:&Path)->OsString{
    #[cfg(windows)]{OsString::from(path.to_string_lossy().to_lowercase())}
    #[cfg(not(windows))]{path.as_os_str().to_owned()}
}
