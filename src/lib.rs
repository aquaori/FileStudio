//! File Studio core: real filesystem operations, independent of GUI/plugins.
#![deny(unsafe_op_in_unsafe_fn)]
pub mod session;
pub mod platform;
pub mod tasks;
pub mod picker;
pub mod navigation;
pub mod operations;
pub mod scan;
pub mod plugins;
pub mod generated;
pub mod duplicates;
use std::{ffi::{OsStr, OsString}, fs, io, path::{Component, Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}, time::SystemTime};

fn invalid(msg: &'static str) -> io::Error { io::Error::new(io::ErrorKind::InvalidInput, msg) }
fn unsupported(msg: &'static str) -> io::Error { io::Error::new(io::ErrorKind::Unsupported, msg) }
fn exists() -> io::Error { io::Error::new(io::ErrorKind::AlreadyExists, "destination already exists; no overwrite") }

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind { Directory, File, Link, Other }
#[derive(Debug, Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub name: OsString,
    pub kind: Kind,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
    pub readonly: bool,
    pub hidden: bool,
}
fn is_link(m: &fs::Metadata) -> bool {
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        m.file_type().is_symlink() || m.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))] { m.file_type().is_symlink() }
}
fn kind(m: &fs::Metadata) -> Kind {
    if is_link(m) { Kind::Link } else if m.is_dir() { Kind::Directory }
    else if m.is_file() { Kind::File } else { Kind::Other }
}
fn entry_from_metadata(path:PathBuf,m:fs::Metadata)->Entry{
    let k=kind(&m);let name=path.file_name().unwrap_or(path.as_os_str()).to_owned();let hidden=hidden(&path,&m);
    Entry{path,name,kind:k,size:(k==Kind::File).then_some(m.len()),modified:m.modified().ok(),readonly:m.permissions().readonly(),hidden}
}
pub fn properties(path:&Path)->io::Result<Entry>{Ok(entry_from_metadata(path.to_owned(),fs::symlink_metadata(path)?))}

/// Explicit content reads must not hydrate offline/cloud placeholders.
/// Metadata-only browsing remains independent of this policy.
pub fn check_content_read(path:&Path)->io::Result<()>{
    let m=fs::symlink_metadata(path)?;
    if kind(&m)!=Kind::File{return Err(unsupported("content read requires a regular file"));}
    #[cfg(windows)]{
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes()&(0x1000|0x40000|0x400000)!=0{
            return Err(unsupported("offline or recall-on-access content; explicit hydration is not implemented"));
        }
    }
    Ok(())
}

fn hidden(path:&Path,m:&fs::Metadata)->bool {
    #[cfg(windows)] { use std::os::windows::fs::MetadataExt; let _=path; m.file_attributes() & 2 != 0 }
    #[cfg(not(windows))] { let _=m; path.file_name().is_some_and(|n|n.to_string_lossy().starts_with('.')) }
}

#[derive(Debug, Clone, Copy)]
pub enum Sort { Name, Size, Modified, Kind }
/// Non-recursive, incremental directory enumeration. Per-entry errors are surfaced.
pub struct DirectoryStream(fs::ReadDir);
impl DirectoryStream {
    pub fn open(path: &Path) -> io::Result<Self> { Ok(Self(fs::read_dir(path)?)) }
    pub fn batch(&mut self, limit: usize) -> io::Result<Vec<io::Result<Entry>>> {
        if !(1..=4096).contains(&limit) { return Err(invalid("batch limit must be 1..=4096")); }
        Ok(self.0.by_ref().take(limit).map(|x|x.and_then(|e|{let meta=e.metadata()?;Ok(entry_from_metadata(e.path(),meta))})).collect())
    }
}
pub fn list(path: &Path, sort: Sort, descending: bool, filter: Option<&str>) -> io::Result<Vec<Entry>> {
    let mut stream = DirectoryStream::open(path)?;
    let mut result = Vec::new();
    let filter = filter.map(str::to_lowercase);
    loop {
        let batch = stream.batch(256)?;
        if batch.is_empty() { break; }
        for item in batch {
            let e = item?;
            if filter.as_ref().is_none_or(|f| e.name.to_string_lossy().to_lowercase().contains(f)) { result.push(e); }
        }
    }
    sort_entries(&mut result,sort,descending);
    Ok(result)
}
pub fn sort_entries(result:&mut [Entry],sort:Sort,descending:bool) {
    use std::cmp::Reverse;
    if matches!(sort,Sort::Name) {
        if descending {
            result.sort_by_cached_key(|e|(e.kind!=Kind::Directory,Reverse((e.name.to_string_lossy().to_lowercase(),e.name.clone()))));
        } else {
            result.sort_by_cached_key(|e|(e.kind!=Kind::Directory,e.name.to_string_lossy().to_lowercase(),e.name.clone()));
        }
        return;
    }
    result.sort_by(|a,b| {
        let d=(a.kind!=Kind::Directory).cmp(&(b.kind!=Kind::Directory));
        if d!=std::cmp::Ordering::Equal{return d;}
        let v=match sort{Sort::Size=>a.size.cmp(&b.size),Sort::Modified=>a.modified.cmp(&b.modified),Sort::Kind=>a.kind.cmp(&b.kind),Sort::Name=>unreachable!()}.then_with(||a.name.cmp(&b.name));
        if descending{v.reverse()}else{v}
    });
}

/// Portable Windows-compatible leaf-name policy; never treats a name as a path.
pub fn validate_name(name: &OsStr) -> io::Result<()> {
    let p = Path::new(name);
    let mut c = p.components();
    if !matches!(c.next(), Some(Component::Normal(n)) if n == name) || c.next().is_some() {
        return Err(invalid("expected a single file name"));
    }
    let s = name.to_string_lossy();
    if s.ends_with('.') || s.ends_with(' ') || s.chars().any(|x| x.is_control() || "<>:\"/\\|?*".contains(x)) {
        return Err(invalid("invalid Windows file name"));
    }
    let stem = s.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    if matches!(stem.as_str(), "CON"|"PRN"|"AUX"|"NUL"|"CONIN$"|"CONOUT$")
        || ["COM","LPT"].iter().any(|p| stem.strip_prefix(p).is_some_and(|n| matches!(n,"1"|"2"|"3"|"4"|"5"|"6"|"7"|"8"|"9"|"¹"|"²"|"³"))) {
        return Err(invalid("reserved Windows device name"));
    }
    Ok(())
}
fn parent_of(path: &Path) -> io::Result<&Path> {
    let p = path.parent().ok_or_else(|| invalid("root is not an operation target"))?;
    Ok(if p.as_os_str().is_empty() { Path::new(".") } else { p })
}
fn target(path: &Path) -> io::Result<PathBuf> {
    let name = path.file_name().ok_or_else(|| invalid("expected a non-root target"))?;
    validate_name(name)?;
    let parent = parent_of(path)?.canonicalize()?;
    if !parent.is_dir() { return Err(invalid("target parent is not a directory")); }
    Ok(parent.join(name))
}
fn absent(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(exists()), Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()), Err(e) => Err(e),
    }
}
fn source(path: &Path) -> io::Result<(PathBuf, Kind)> {
    let name = path.file_name().ok_or_else(|| invalid("root is not an operation target"))?;
    validate_name(name)?;
    let parent = parent_of(path)?.canonicalize()?;
    let full = parent.join(name);
    let k = kind(&fs::symlink_metadata(&full)?);
    if !matches!(k, Kind::File | Kind::Directory) { return Err(unsupported("links, reparse points and special files are not supported for mutations")); }
    Ok((full.canonicalize()?, k))
}
fn path_eq(a: &Path, b: &Path) -> bool {
    #[cfg(windows)] { a == b || a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase() }
    #[cfg(not(windows))] { a == b }
}
fn check_pair(src: &Path, k: Kind, dst: &Path) -> io::Result<()> {
    if path_eq(src,dst) || (k == Kind::Directory && dst.ancestors().any(|a| path_eq(src,a))) {
        return Err(invalid("cannot copy or move into itself"));
    }
    absent(dst)
}
pub fn create_file(path: &Path) -> io::Result<PathBuf> {
    let dst = target(path)?;
    fs::OpenOptions::new().write(true).create_new(true).open(&dst)?;
    Ok(dst)
}
pub fn create_directory(path: &Path) -> io::Result<PathBuf> {
    let dst = target(path)?;
    fs::create_dir(&dst)?;
    Ok(dst)
}

/// Atomic no-replace rename on supported platforms; no cross-volume fallback.
#[cfg(windows)]
fn publish(src: &Path, dst: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" { fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32; }
    let a: Vec<u16> = src.as_os_str().encode_wide().chain(Some(0)).collect();
    let b: Vec<u16> = dst.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: both pointers are live NUL-terminated Windows path buffers; flags=0 forbids replacement/copy fallback.
    if unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), 0) } == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}
#[cfg(target_os = "linux")]
fn publish(src: &Path, dst: &Path) -> io::Result<()> {
    use std::{ffi::{CString, c_char, c_int, c_uint}, os::unix::ffi::OsStrExt};
    extern "C" { fn renameat2(olddirfd: c_int, oldpath: *const c_char, newdirfd: c_int, newpath: *const c_char, flags: c_uint) -> c_int; }
    let a = CString::new(src.as_os_str().as_bytes()).map_err(|_| invalid("NUL in path"))?;
    let b = CString::new(dst.as_os_str().as_bytes()).map_err(|_| invalid("NUL in path"))?;
    // SAFETY: valid C strings; AT_FDCWD=-100, RENAME_NOREPLACE=1.
    if unsafe { renameat2(-100,a.as_ptr(),-100,b.as_ptr(),1) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}
#[cfg(not(any(windows,target_os="linux")))]
fn publish(_: &Path, _: &Path) -> io::Result<()> { Err(unsupported("atomic no-replace rename not implemented for this platform")) }

pub trait CopyObserver {
    fn cancelled(&self)->bool {false}
    fn progress(&mut self,_bytes:u64,_total:u64){}
}
pub struct NoopObserver;
impl CopyObserver for NoopObserver{}
fn check_cancel(observer:&dyn CopyObserver)->io::Result<()>{
    if observer.cancelled(){Err(io::Error::new(io::ErrorKind::Interrupted,"operation cancelled"))}else{Ok(())}
}
/// Cross-volume destructive moves require a consistent source-tree identity snapshot.
/// This detects ordinary concurrent mutation; it is not an OS-level exclusive lock.
/// Explicit bounds prevent an enormous tree from exhausting memory before a copy.
#[cfg(windows)]
fn tree_stamp(root:&Path,observer:&dyn CopyObserver)->io::Result<std::collections::BTreeMap<PathBuf,tasks::Stamp>>{
    let mut snapshot=std::collections::BTreeMap::new();
    let mut pending=vec![root.to_owned()];
    let mut budget=0usize;
    while let Some(path)=pending.pop(){
        check_cancel(observer)?;
        let rel=path.strip_prefix(root).map_err(|_|invalid("source escaped root"))?.to_owned();
        budget=budget.saturating_add(rel.as_os_str().len()+128);
        if budget>64*1024*1024||snapshot.len()>=500_000{return Err(unsupported("source tree too large for guarded cross-volume move; use copy first"));}
        let entry=properties(&path)?;
        let stamp=tasks::Stamp::read(&path)?;
        snapshot.insert(rel,stamp);
        if entry.kind==Kind::Directory{
            for item in fs::read_dir(&path)?{
                if pending.len()>=500_000{return Err(unsupported("source tree exceeds guarded traversal budget"));}
                pending.push(item?.path());
            }
        }
    }
    Ok(snapshot)
}
pub fn move_path(src: &Path, dst: &Path) -> io::Result<PathBuf> {
    move_path_observed(src,dst,&mut NoopObserver)
}
pub fn move_path_observed(src:&Path,dst:&Path,observer:&mut dyn CopyObserver)->io::Result<PathBuf>{
    check_cancel(observer)?;
    let (src,k) = source(src)?;
    let dst = target(dst)?;
    #[cfg(windows)]
    if src!=dst && path_eq(&src,&dst) && path_eq(parent_of(&src)?,parent_of(&dst)?) {
        // Case-only rename. A different existing identity is never overwritten.
        match fs::symlink_metadata(&dst) {
            Err(e) if e.kind()==io::ErrorKind::NotFound=>{publish(&src,&dst)?;return Ok(dst);}
            Ok(_) if platform::identity(&src)?==platform::identity(&dst)?=>{},
            Ok(_)=>return Err(exists()),
            Err(e)=>return Err(e),
        }
        if publish(&src,&dst).is_ok(){return Ok(dst);}
        for _ in 0..128{
            let temp=parent_of(&src)?.join(format!(".filestudio-rename-{}-{}",std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)));
            match publish(&src,&temp){
                Ok(())=>{
                    return match publish(&temp,&dst){
                        Ok(())=>Ok(dst),
                        Err(e)=>match publish(&temp,&src){Ok(())=>Err(e),Err(rollback)=>Err(io::Error::other(format!("rename failed ({e}); rollback failed ({rollback}); source retained at {}",temp.display())))}
                    }
                }
                Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>continue,
                Err(e)=>return Err(e),
            }
        }
        return Err(exists());
    }
    check_pair(&src,k,&dst)?;
    match publish(&src,&dst) {
        Ok(()) => Ok(dst),
        Err(e) if is_cross_volume(&e) => {
            // A verified copy is published first. Recoverable deletion only: never
            // silently destroy the source after an incomplete or unsupported move.
            #[cfg(windows)] {
                platform::can_recycle(&src)?;
                platform::verify_cross_volume_eligible(&src,observer)?;
                let snapshot=tree_stamp(&src,observer)?;
                copy_path_observed(&src,&dst,observer)?;
                verify_tree_observed(&src,&dst,observer).map_err(|e| io::Error::other(format!("destination retained; source retained: verification failed: {e}")))?;
                if observer.cancelled(){return Err(io::Error::other("destination retained; source retained: cancelled before recycling"));}
                platform::verify_cross_volume_eligible(&src,observer).map_err(|e|io::Error::other(format!("destination retained; source retained: final preflight failed: {e}")))?;
                if tree_stamp(&src,observer)?!=snapshot{return Err(io::Error::other("destination retained; source tree changed before recycling"));}
                check_cancel(observer)?;
                recycle(&src).map_err(|e| io::Error::other(format!("destination retained; source recycling not confirmed: {e}")))?;
                Ok(dst)
            }
            #[cfg(not(windows))] { Err(e) }
        }
        Err(e) => Err(e),
    }
}
fn is_cross_volume(e:&io::Error)->bool {
    #[cfg(windows)] { e.raw_os_error()==Some(17) }
    #[cfg(not(windows))] { e.raw_os_error()==Some(18) }
}
pub fn rename(path: &Path, new_name: &OsStr) -> io::Result<PathBuf> {
    validate_name(new_name)?;
    move_path(path,&parent_of(path)?.join(new_name))
}

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Stage(PathBuf,(u64,u64));
impl Stage {
    fn cleanup(&self)->io::Result<()>{
        match fs::symlink_metadata(&self.0){
            Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(()),
            Err(e)=>return Err(e),
            Ok(m) if kind(&m)==Kind::Directory&&platform::identity(&self.0)?==self.1=>{},
            Ok(_)=>return Err(io::Error::other("staging identity changed; refusing cleanup")),
        }
        #[cfg(windows)] {
            // Remove copied read-only attributes only inside the owned staging tree.
            let mut pending=vec![self.0.clone()];
            while let Some(p)=pending.pop(){
                let m=fs::symlink_metadata(&p)?;
                if kind(&m)==Kind::Directory{for e in fs::read_dir(&p)?{pending.push(e?.path());}}
                if matches!(kind(&m),Kind::File|Kind::Directory)&&m.permissions().readonly(){let mut perms=m.permissions();perms.set_readonly(false);fs::set_permissions(&p,perms)?;}
            }
        }
        fs::remove_dir_all(&self.0)
    }
}
impl Drop for Stage {fn drop(&mut self){let _=self.cleanup();}}
fn stage(parent: &Path) -> io::Result<Stage> {
    for _ in 0..128 {
        let p = parent.join(format!(".filestudio-stage-{}-{}",std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)));
        match fs::create_dir(&p) {
            Ok(()) => match platform::identity(&p){Ok(id)=>return Ok(Stage(p,id)),Err(e)=>{let _=fs::remove_dir(&p);return Err(e);}},
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(exists())
}
fn preserve_times(path:&Path,meta:&fs::Metadata,directory:bool)->io::Result<()>{
    let mut times=fs::FileTimes::new();
    if let Ok(t)=meta.modified(){times=times.set_modified(t);}
    if let Ok(t)=meta.accessed(){times=times.set_accessed(t);}
    #[cfg(windows)] {
        use std::os::windows::fs::{FileTimesExt,OpenOptionsExt};
        if let Ok(t)=meta.created(){times=times.set_created(t);}
        // FILE_WRITE_ATTRIBUTES, share all; BACKUP_SEMANTICS for directories.
        let f=fs::OpenOptions::new().access_mode(0x100).share_mode(7).custom_flags(if directory{0x02000000}else{0}).open(path)?;
        f.set_times(times)
    }
    #[cfg(not(windows))] {
        let _=directory;fs::File::open(path)?.set_times(times)
    }
}
fn copy_regular_observed(src:&Path,dst:&Path,meta:&fs::Metadata,observer:&mut dyn CopyObserver)->io::Result<u64>{
    check_cancel(observer)?;
    #[cfg(windows)] {platform::copy_regular_observed(src,dst,observer)?;Ok(meta.len())}
    #[cfg(not(windows))] {
        use std::io::{Read,Write};
        let mut input=fs::File::open(src)?;let mut out=fs::OpenOptions::new().create_new(true).write(true).open(dst)?;
        let mut buf=vec![0u8;256*1024];let mut n=0u64;
        loop{check_cancel(observer)?;let count=input.read(&mut buf)?;if count==0{break;}out.write_all(&buf[..count])?;n+=count as u64;observer.progress(n,meta.len());}
        check_cancel(observer)?;out.sync_all()?;fs::set_permissions(dst,meta.permissions())?;Ok(n)
    }
}
fn copy_node(src: &Path, dst: &Path,observer:&mut dyn CopyObserver) -> io::Result<()> {
    // Depth-first traversal with explicit frames, not unbounded Rust recursion.
    enum Step { Visit(PathBuf,PathBuf), Directory{source:PathBuf,target:PathBuf,meta:fs::Metadata,identity:(u64,u64),children:fs::ReadDir} }
    let mut stack=vec![Step::Visit(src.to_owned(),dst.to_owned())];
    while let Some(step)=stack.pop(){check_cancel(observer)?;match step{
        Step::Visit(source,target)=>{
            let before=fs::symlink_metadata(&source)?;
            match kind(&before){
                Kind::File=>{
                    let identity=platform::identity(&source)?;
                    let len=copy_regular_observed(&source,&target,&before,observer)?;
                    let after=fs::symlink_metadata(&source)?;
                    if len!=before.len()||before.len()!=after.len()||before.modified().ok()!=after.modified().ok()||kind(&after)!=Kind::File||platform::identity(&source)?!=identity{
                        return Err(io::Error::other("source changed during copy"));
                    }
                    // Windows native copy preserves file timestamps and attributes.
                    #[cfg(not(windows))] preserve_times(&target,&before,false)?;
                }
                Kind::Directory=>{
                    let identity=platform::identity(&source)?;
                    fs::create_dir(&target)?;
                    let children=fs::read_dir(&source)?;
                    stack.push(Step::Directory{source,target,meta:before,identity,children});
                }
                _=>return Err(unsupported("copy refuses links, reparse points and special files")),
            }
        }
        Step::Directory{source,target,meta,identity,mut children}=>{
            if platform::identity(&source)?!=identity{return Err(io::Error::other("source directory identity changed during copy"));}
            if let Some(entry)=children.next(){
                let e=entry?;let child=Step::Visit(e.path(),target.join(e.file_name()));
                stack.push(Step::Directory{source,target,meta,identity,children});stack.push(child);
            }else{
                #[cfg(windows)] platform::copy_directory_streams(&source,&target,observer)?;
                let after=fs::symlink_metadata(&source)?;
                if kind(&after)!=Kind::Directory||after.modified().ok()!=meta.modified().ok()||platform::identity(&source)?!=identity{return Err(io::Error::other("source directory changed during copy"));}
                preserve_times(&target,&meta,true)?;
                #[cfg(windows)] platform::preserve_directory_attributes(&target,&meta)?;
                #[cfg(unix)] fs::set_permissions(&target,meta.permissions())?;
            }
        }
    }}
    Ok(())
}
/// Copies regular contents into staging, then publishes without overwrite.
/// Full ACL and hostile concurrent modification are not certified.
pub fn copy_path(src: &Path, dst: &Path) -> io::Result<PathBuf> {copy_path_observed(src,dst,&mut NoopObserver)}
pub fn copy_path_observed(src:&Path,dst:&Path,observer:&mut dyn CopyObserver)->io::Result<PathBuf>{
    check_cancel(observer)?;
    let (src,k) = source(src)?;
    let dst = target(dst)?;
    check_pair(&src,k,&dst)?;
    let stage = stage(parent_of(&dst)?)?;
    let payload = stage.0.join("payload");
    tasks::journal::stage_marker(&stage.0,&src,&dst)?;
    let result=(||{copy_node(&src,&payload,observer)?;check_cancel(observer)?;publish(&payload,&dst)})();
    if let Err(e)=result{if let Err(cleanup)=stage.cleanup(){return Err(io::Error::other(format!("{e}; staging cleanup failed ({cleanup}); staging retained at {}",stage.0.display())));}return Err(e);}
    Ok(dst)
}

/// Explicit irreversible deletion only. No silent fallback from recycle.
pub fn delete_permanent(path: &Path, recursive: bool) -> io::Result<()> {
    let (src,k) = source(path)?;
    match k {
        Kind::File => fs::remove_file(src),
        Kind::Directory if recursive => {
            // Reject unsupported entries before attempting recursive removal.
            let identity=platform::identity(&src)?;
            let mut pending=vec![src.clone()];
            while let Some(p)=pending.pop(){
                for e in fs::read_dir(&p)? {
                    let e = e?;
                    match kind(&fs::symlink_metadata(e.path())?) {
                        Kind::File => (), Kind::Directory => pending.push(e.path()),
                        _ => return Err(unsupported("recursive deletion refuses links and reparse points")),
                    }
                }
            }
            if platform::identity(&src)?!=identity{return Err(io::Error::other("delete target changed during validation"));}
            fs::remove_dir_all(src)
        }
        Kind::Directory => fs::remove_dir(src),
        _ => Err(unsupported("unsupported deletion target")),
    }
}
pub fn recycle(path: &Path) -> io::Result<()> {
    let (src,_) = source(path)?;
    platform::recycle(&src)
}

/// Check regular file data, directory shape and Windows named data streams.
/// This is not an ACL or adversarial concurrent-mutation proof.
fn verify_bytes(src:&Path,dst:&Path,len:u64,p:&mut [u8],q:&mut [u8],observer:&mut dyn CopyObserver)->io::Result<()>{
    use std::io::Read;
    let mut x=fs::File::open(src)?;let mut y=fs::File::open(dst)?;let mut remaining=len;
    while remaining>0{check_cancel(observer)?;let n=remaining.min(p.len() as u64) as usize;x.read_exact(&mut p[..n])?;y.read_exact(&mut q[..n])?;if p[..n]!=q[..n]{return Err(io::Error::other("content mismatch"));}remaining-=n as u64;}
    if x.read(&mut p[..1])?!=0||y.read(&mut q[..1])?!=0{return Err(io::Error::other("length changed during verification"));}
    Ok(())
}
pub fn verify_tree(src:&Path,dst:&Path)->io::Result<()> {verify_tree_observed(src,dst,&mut NoopObserver)}
pub fn verify_tree_observed(src:&Path,dst:&Path,observer:&mut dyn CopyObserver)->io::Result<()> {
    check_cancel(observer)?;
    let mut p=vec![0u8;128*1024];let mut q=vec![0u8;128*1024];let mut pending=vec![(src.to_owned(),dst.to_owned())];
    while let Some((src,dst))=pending.pop(){
        check_cancel(observer)?;
        let a=fs::symlink_metadata(&src)?;let b=fs::symlink_metadata(&dst)?;
        if kind(&a)!=kind(&b){return Err(io::Error::other("type mismatch"));}
        match kind(&a){
            Kind::File=>{
                if a.len()!=b.len(){return Err(io::Error::other("length mismatch"));}
                verify_bytes(&src,&dst,a.len(),&mut p,&mut q,observer)?;
            }
            Kind::Directory=>{
                let mut names=fs::read_dir(&src)?.map(|e|e.map(|x|x.file_name())).collect::<io::Result<Vec<_>>>()?;
                let mut dest=fs::read_dir(&dst)?.map(|e|e.map(|x|x.file_name())).collect::<io::Result<Vec<_>>>()?;
                names.sort();dest.sort();if names!=dest{return Err(io::Error::other("directory contents mismatch"));}
                pending.extend(names.into_iter().map(|n|(src.join(&n),dst.join(n))));
            }
            _=>return Err(unsupported("cannot verify links or special files")),
        }
        #[cfg(windows)] platform::verify_streams(&src,&dst,&mut p,&mut q,observer)?;
        let aa=fs::symlink_metadata(&src)?;let bb=fs::symlink_metadata(&dst)?;
        if a.modified().ok()!=aa.modified().ok()||b.modified().ok()!=bb.modified().ok()||a.len()!=aa.len()||b.len()!=bb.len(){return Err(io::Error::other("object changed during verification"));}
    }
    Ok(())
}
/// Create a directory and move explicitly selected immediate children to it.
/// Failures are per-item and reported without destroying data.
pub fn group_into_directory(parent:&Path,name:&OsStr,paths:&[PathBuf])->io::Result<Vec<(PathBuf,io::Result<PathBuf>)>>{
    validate_name(name)?;
    let parent=parent.canonicalize()?;
    let mut items=Vec::new();
    for p in paths {
        let (p,_)=source(p)?;
        if !p.parent().is_some_and(|x|path_eq(x,&parent)){return Err(invalid("selection must belong to current directory"));}
        if !items.iter().any(|x:&PathBuf|path_eq(x,&p)){items.push(p);}
    }
    if items.is_empty(){return Err(invalid("empty selection"));}
    let dst=create_directory(&parent.join(name))?;
    Ok(items.into_iter().map(|p|{let r=move_path(&p,&dst.join(p.file_name().unwrap()));(p,r)}).collect())
}
#[cfg(windows)]
pub fn open(path: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name="shell32")]
    extern "system" { fn ShellExecuteW(hwnd: isize, op: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> isize; }
    let p = platform::shell_path(&path.canonicalize()?);
    let p: Vec<u16> = p.as_os_str().encode_wide().chain(Some(0)).collect();
    let op: Vec<u16> = "open".encode_utf16().chain(Some(0)).collect();
    // SAFETY: null optional pointers; live, terminated operation/path buffers.
    let r = unsafe { ShellExecuteW(0,op.as_ptr(),p.as_ptr(),std::ptr::null(),std::ptr::null(),1) };
    if r > 32 { Ok(()) } else { Err(io::Error::other(format!("ShellExecuteW failed: {r}"))) }
}
#[cfg(not(windows))]
pub fn open(path: &Path) -> io::Result<()> {
    std::process::Command::new("xdg-open").arg(path.canonicalize()?).spawn().map(|_| ())
}

#[derive(Debug, Clone)]
pub struct Navigator { current: PathBuf, back: Vec<PathBuf>, forward: Vec<PathBuf> }
impl Navigator {
    pub fn new(path: &Path) -> io::Result<Self> {
        let current = Self::directory(path)?;
        Ok(Self { current,back:Vec::new(),forward:Vec::new() })
    }
    fn directory(path: &Path) -> io::Result<PathBuf> {
        let p = path.canonicalize()?;
        if !p.is_dir() { return Err(invalid("not a directory")); }
        Ok(p)
    }
    pub fn current(&self) -> &Path { &self.current }
    pub fn can_back(&self)->bool{!self.back.is_empty()}
    pub fn can_forward(&self)->bool{!self.forward.is_empty()}
    pub fn navigate(&mut self, path: &Path) -> io::Result<()> {
        let p = Self::directory(&self.current.join(path))?;
        if !path_eq(&p,&self.current) {
            self.back.push(std::mem::replace(&mut self.current,p));
            if self.back.len()>256 { self.back.remove(0); }
            self.forward.clear();
        }
        Ok(())
    }
    pub fn up(&mut self) -> io::Result<()> {
        let p = self.current.parent().ok_or_else(|| invalid("already at root"))?.to_owned();
        self.navigate(&p)
    }
    pub fn back(&mut self) -> io::Result<()> {
        let p = Self::directory(self.back.last().ok_or_else(|| invalid("no back history"))?)?;
        self.back.pop();
        self.forward.push(std::mem::replace(&mut self.current,p));
        if self.forward.len()>256 { self.forward.remove(0); }
        Ok(())
    }
    pub fn forward(&mut self) -> io::Result<()> {
        let p = Self::directory(self.forward.last().ok_or_else(|| invalid("no forward history"))?)?;
        self.forward.pop();
        self.back.push(std::mem::replace(&mut self.current,p));
        if self.back.len()>256 { self.back.remove(0); }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy)]
pub enum ClipboardMode { Copy, Cut }
#[derive(Debug)]
pub struct Clipboard { mode: ClipboardMode, paths: Vec<PathBuf>, stamps: std::collections::HashMap<PathBuf,tasks::Stamp> }
impl Clipboard {
    pub fn new(mode: ClipboardMode, paths: Vec<PathBuf>) -> io::Result<Self> {
        let mut normalized = Vec::new();
        for p in paths {
            let (p,_) = source(&p)?;
            if !normalized.iter().any(|q: &PathBuf| path_eq(q,&p)) { normalized.push(p); }
        }
        // Reject ancestor + descendant selections: moving parent invalidates descendant.
        for a in &normalized {
            if normalized.iter().any(|b| !path_eq(a,b) && b.ancestors().any(|p| path_eq(a,p))) {
                return Err(invalid("overlapping clipboard selections"));
            }
        }
        let stamps=normalized.iter().map(|p|Ok((p.clone(),tasks::Stamp::read(p)?))).collect::<io::Result<_>>()?;
        Ok(Self { mode, paths: normalized,stamps })
    }
    pub fn paths(&self)->&[PathBuf]{&self.paths}
    pub fn mode(&self)->ClipboardMode{self.mode}
    pub fn paste(&mut self, dir: &Path) -> Vec<(PathBuf,io::Result<PathBuf>)> {
        let mut results = Vec::new();
        let mut pending = Vec::new();
        for p in std::mem::take(&mut self.paths) {
            let r = if !self.stamps.get(&p).is_some_and(|s|s.matches(&p)) {
                Err(io::Error::other("clipboard source changed; copy or cut it again"))
            } else { match p.file_name() {
                Some(n) => match self.mode { ClipboardMode::Copy => copy_path(&p,&dir.join(n)), ClipboardMode::Cut => move_path(&p,&dir.join(n)) },
                None => Err(invalid("missing source name")),
            }};
            if matches!(self.mode,ClipboardMode::Copy) || r.is_err() { pending.push(p.clone()); }
            else { self.stamps.remove(&p); }
            results.push((p,r));
        }
        self.paths = pending;
        results
    }
}
