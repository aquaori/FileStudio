//! One-shot ZIP/TAR/TAR.GZ parser/producer. The desktop host must launch it in a bounded job
//! and publish its private staging output itself. It never overwrites user files.
use file_studio as core;
use serde_json::{json,Value};
use std::{collections::{BTreeMap,BTreeSet},ffi::OsStr,fs::{self,File,OpenOptions},io::{self,Read,Write,Seek,SeekFrom},path::{Path,PathBuf}};
use zip::{ZipArchive,ZipWriter,write::SimpleFileOptions,CompressionMethod};
mod tar_format;

const MAX_ENTRIES:usize=50_000;
const MAX_TOTAL:u64=4*1024*1024*1024;
const MAX_FILE:u64=1024*1024*1024;
const MAX_ARCHIVE:u64=2*1024*1024*1024;
const MAX_NAME_BYTES:usize=8*1024*1024;
type Result<T>=std::result::Result<T,Box<dyn std::error::Error>>;
fn fail(s:impl Into<String>)->Box<dyn std::error::Error>{io::Error::other(s.into()).into()}
fn field<'a>(v:&'a Value,k:&str)->Result<&'a str>{v[k].as_str().ok_or_else(||fail(format!("missing field {k}")))}
fn path(v:&Value,k:&str)->Result<PathBuf>{
    let s=field(v,k)?;if s.contains('\0'){return Err(fail("NUL in path"));}
    let p=PathBuf::from(s);if !p.is_absolute(){return Err(fail("absolute path required"));}Ok(p)
}
fn physical(p:&Path,kind:core::Kind)->Result<PathBuf>{
    let p=core::platform::shell_path(p);
    let mut parts=p.components();
    let mut current=PathBuf::new();
    #[cfg(windows)]{
        use std::os::windows::ffi::OsStrExt;
        use std::path::{Component,Prefix};
        #[link(name="kernel32")]extern "system"{fn GetDriveTypeW(root:*const u16)->u32;}
        match parts.next(){Some(Component::Prefix(pre)) if matches!(pre.kind(),Prefix::Disk(_))=>current.push(pre.as_os_str()),_=>return Err(fail("archive requires a local fixed drive"))}
        if !matches!(parts.next(),Some(Component::RootDir)){return Err(fail("absolute path required"));}
        current.push("\\");
        let wide:Vec<u16>=current.as_os_str().encode_wide().chain(Some(0)).collect();
        if unsafe{GetDriveTypeW(wide.as_ptr())}!=3{return Err(fail("archive requires a local fixed drive"));}
    }
    #[cfg(not(windows))]{
        if !matches!(parts.next(),Some(std::path::Component::RootDir)){return Err(fail("absolute path required"));}
        current.push("/");
    }
    let mut parts=parts.peekable();
    while let Some(part)=parts.next(){
        let std::path::Component::Normal(n)=part else{return Err(fail("invalid archive path component"));};
        core::validate_name(n)?;
        current.push(n);
        let m=fs::symlink_metadata(&current)?;
        #[cfg(windows)]{
            use std::os::windows::fs::MetadataExt;
            if m.file_attributes()&(0x400|0x1000|0x40000|0x400000)!=0{return Err(fail("reparse, offline or recall path forbidden"));}
        }
        let expected=if parts.peek().is_some(){core::Kind::Directory}else{kind};
        if m.file_type().is_symlink()||core::properties(&current)?.kind!=expected{return Err(fail("nonphysical or unexpected archive path"));}
    }
    if core::properties(&current)?.kind!=kind{return Err(fail("unexpected archive path type"));}
    Ok(current.canonicalize()?)
}
fn guarded_file(p:&Path)->Result<File>{
    let p=physical(p,core::Kind::File)?;core::check_content_read(&p)?;
    let mut opt=OpenOptions::new();opt.read(true);
    #[cfg(windows)]{use std::os::windows::fs::OpenOptionsExt;opt.share_mode(1);}
    Ok(opt.open(&p)?)
}
fn output_path(v:&Value)->Result<PathBuf>{
    let p=path(v,"output")?;
    let name=p.file_name().ok_or_else(||fail("missing output name"))?;
    core::validate_name(name)?;
    let parent=physical(p.parent().ok_or_else(||fail("missing output parent"))?,core::Kind::Directory)?;
    Ok(parent.join(name))
}
// Bound the actual archive file while writing, including compression
// framing/metadata and ZIP's seek-back header updates. The worker never
// allocates a sparse gap beyond the same ceiling.
struct CappedFile{file:File,pos:u64}
impl CappedFile{
    fn create(p:&Path)->Result<Self>{Ok(Self{file:OpenOptions::new().write(true).read(true).create_new(true).open(p)?,pos:0})}
    fn sync_all(&self)->io::Result<()>{self.file.sync_all()}
}
impl Write for CappedFile{
    fn write(&mut self,b:&[u8])->io::Result<usize>{
        if self.pos.checked_add(b.len() as u64).is_none_or(|n|n>MAX_ARCHIVE){return Err(io::Error::other("generated archive exceeds 2 GiB output limit"));}
        let n=self.file.write(b)?;self.pos+=n as u64;Ok(n)
    }
    fn flush(&mut self)->io::Result<()>{self.file.flush()}
}
impl Seek for CappedFile{
    fn seek(&mut self,s:SeekFrom)->io::Result<u64>{
        let n=self.file.seek(s)?;self.pos=n;
        if n>MAX_ARCHIVE{return Err(io::Error::other("generated archive seek exceeds 2 GiB limit"));}
        Ok(n)
    }
}
fn beneath(p:&Path,root:&Path)->bool{
    #[cfg(windows)]{
        let p=core::platform::shell_path(p).to_string_lossy().to_lowercase();
        let r=core::platform::shell_path(root).to_string_lossy().trim_end_matches('\\').to_lowercase();
        p==r||p.strip_prefix(&r).is_some_and(|s|s.starts_with('\\'))
    }
    #[cfg(not(windows))]{p.starts_with(root)}
}
fn format(v:&Value)->Result<&str>{
    let f=match v.get("format"){None=> "zip",Some(x)=>x.as_str().ok_or_else(||fail("invalid archive format"))?};
    if !matches!(f,"zip"|"tar"|"tar.gz"){return Err(fail("unsupported archive format"));}
    Ok(f)
}
fn detect(p:&Path)->Result<&'static str>{
    let mut file=guarded_file(p)?;
    if file.metadata()?.len()>MAX_ARCHIVE{return Err(fail("archive input exceeds 2 GiB limit"));}
    let mut magic=[0u8;4];file.read_exact(&mut magic)?;
    if matches!(&magic,b"PK\x03\x04"|b"PK\x05\x06"|b"PK\x07\x08"){Ok("zip")}
    else if magic[..2]==[0x1f,0x8b]{Ok("tar.gz")}
    else{Ok("tar")}
}
fn portable_name(name:&str,directory:bool)->Result<Vec<String>>{
    if name.is_empty()||name.len()>8192||name.starts_with('/')||name.contains('\\')||name.contains('\0'){return Err(fail("invalid archive member path"));}
    let name=if directory{name.strip_suffix('/').unwrap_or(name)}else{name};
    let parts=name.split('/').map(|n|{
        if n.encode_utf16().count()>255{return Err(fail("member component too long"));}
        core::validate_name(OsStr::new(n))?;
        Ok(n.to_owned())
    }).collect::<Result<Vec<_>>>()?;
    if parts.len()>128{return Err(fail("member depth limit exceeded"));}
    Ok(parts)
}
#[derive(Clone)]
struct Member{index:usize,parts:Vec<String>,directory:bool,size:u64,compressed:u64}
impl Member{
    fn name(&self)->String{self.parts.join("/")}
    fn path(&self,root:&Path)->PathBuf{self.parts.iter().fold(root.to_owned(),|p,c|p.join(c))}
}
#[derive(Default)]
struct Names {nodes:BTreeMap<String,(String,bool,bool)>,bytes:usize}
impl Names{
    fn insert(&mut self,parts:&[String],directory:bool)->Result<()>{
        let mut full=String::new();
        for (i,component) in parts.iter().enumerate(){
            if !full.is_empty(){full.push('/');}full.push_str(component);
            let key=full.to_lowercase();let last=i+1==parts.len();let dir=!last||directory;
            match self.nodes.get_mut(&key){
                Some((spelling,old_dir,explicit))=>{
                    if spelling!=&full||*old_dir!=dir||last&&*explicit{return Err(fail(format!("duplicate or conflicting archive member: {full}")));}
                    if last{*explicit=true;}
                }
                None=>{
                    self.bytes=self.bytes.saturating_add(full.len()*2+64);
                    if self.bytes>MAX_NAME_BYTES||self.nodes.len()>=MAX_ENTRIES*2{return Err(fail("archive path metadata budget exceeded"));}
                    self.nodes.insert(key,(full.clone(),dir,last));
                }
            }
        }
        Ok(())
    }
}
fn read_archive(p:&Path)->Result<(ZipArchive<File>,core::tasks::Stamp)>{
    let file=guarded_file(p)?;let stamp=core::tasks::Stamp::read(p)?;
    if file.metadata()?.len()>MAX_ARCHIVE{return Err(fail("ZIP input exceeds 2 GiB initial worker limit"));}
    let archive=ZipArchive::new(file)?;
    if !stamp.matches(p){return Err(fail("archive changed during open"));}
    Ok((archive,stamp))
}
fn inspect(archive:&ZipArchive<File>)->Result<Vec<Member>>{
    if archive.len()>MAX_ENTRIES{return Err(fail("archive entry count exceeds limit"));}
    let mut total=0u64;let mut names=Names::default();let mut rows=Vec::new();
    for index in 0..archive.len(){
        let f=archive.by_index_data(index)?;
        if f.encrypted(){return Err(fail("encrypted ZIP is not supported by this worker"));}
        if f.is_symlink(){return Err(fail("symbolic link archive members are forbidden"));}
        let directory=f.is_dir();
        if let Some(mode)=f.unix_mode(){
            let kind=mode&0o170000;
            if kind!=0&&kind!=if directory{0o040000}else{0o100000}{return Err(fail("special archive member is forbidden"));}
        }
        let parts=portable_name(&f.name()?,directory)?;
        names.insert(&parts,directory)?;
        let size=f.size();let compressed=f.compressed_size();
        if size>MAX_FILE||directory&&size!=0{return Err(fail("archive member exceeds size/type limit"));}
        total=total.checked_add(size).ok_or_else(||fail("archive total size overflow"))?;
        if total>MAX_TOTAL{return Err(fail("archive expansion exceeds 4 GiB initial limit"));}
        if size>16*1024*1024&&size>compressed.max(1).saturating_mul(1000){return Err(fail("archive compression ratio exceeds safety limit"));}
        rows.push(Member{index,parts,directory,size,compressed});
    }
    Ok(rows)
}
fn metadata(rows:&[Member])->Value{
    let roots=rows.iter().map(|m|m.parts[0].clone()).collect::<BTreeSet<_>>();
    let total=rows.iter().map(|m|m.size).sum::<u64>();
    json!({"format":"zip","count":rows.len(),"logicalBytes":total,
        "singleRoot":if roots.len()==1{roots.into_iter().next()}else{None},
        "rows":rows.iter().take(5000).map(|m|json!({"name":m.name(),"directory":m.directory,"size":m.size,"compressedSize":m.compressed})).collect::<Vec<_>>(),
        "rowsTruncated":rows.len()>5000})
}
fn ensure_empty_stage(p:&Path)->Result<()>{
    let p=physical(p,core::Kind::Directory)?;
    if fs::read_dir(p)?.next().is_some(){return Err(fail("extraction needs a private empty physical staging directory"));}
    Ok(())
}
fn ensure_member_dirs(root:&Path,parts:&[String])->Result<PathBuf>{
    let mut p=root.to_owned();
    for name in parts{
        p.push(name);
        match fs::create_dir(&p){
            Ok(())=>{},
            Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>{},
            Err(e)=>return Err(e.into())
        }
        let resolved=physical(&p,core::Kind::Directory)?;
        if !resolved.starts_with(root)||resolved!=p{return Err(fail("member directory alias or escape from stage"));}
    }
    Ok(p)
}
fn stream_exact(input:&mut impl Read,output:&mut impl Write,expected:u64)->Result<u64>{
    let mut remaining=expected;let mut buf=vec![0u8;128*1024];
    while remaining>0{
        let n=remaining.min(buf.len() as u64) as usize;
        input.read_exact(&mut buf[..n])?;
        output.write_all(&buf[..n])?;remaining-=n as u64;
    }
    // Read to EOF so the mature ZIP engine checks CRC and detects excess output.
    if input.read(&mut buf[..1])?!=0{return Err(fail("member expanded beyond declared size"));}
    Ok(expected)
}
fn extract_or_test(v:&Value,extract:bool)->Result<Value>{
    let input=path(v,"archive")?;let (mut archive,stamp)=read_archive(&input)?;let rows=inspect(&archive)?;
    let output=if extract{let out=path(v,"output")?;ensure_empty_stage(&out)?;Some(physical(&out,core::Kind::Directory)?)}else{None};
    for m in &rows{
        if m.directory{
            if let Some(root)=&output{ensure_member_dirs(root,&m.parts)?;}
            continue;
        }
        let mut f=archive.by_index(m.index)?;
        if let Some(root)=&output{
            let dest=m.path(root);ensure_member_dirs(root,&m.parts[..m.parts.len()-1])?;
            let mut target=OpenOptions::new().write(true).create_new(true).open(&dest)?;
            stream_exact(&mut f,&mut target,m.size)?;target.sync_all()?;
        }else{stream_exact(&mut f,&mut io::sink(),m.size)?;}
    }
    if !stamp.matches(&input){return Err(fail("archive changed during operation"));}
    Ok(metadata(&rows))
}
struct Source{path:PathBuf,name:String,directory:bool,stamp:core::tasks::Stamp,size:u64}
fn collect(v:&Value)->Result<Vec<Source>>{
    let a=v["paths"].as_array().ok_or_else(||fail("paths array required"))?;
    if a.is_empty()||a.len()>1024{return Err(fail("invalid source count"));}
    let mut stack=Vec::new();
    for item in a{
        let p=PathBuf::from(item.as_str().ok_or_else(||fail("invalid path"))?);
        if !p.is_absolute(){return Err(fail("absolute source path required"));}
        let name=p.file_name().and_then(OsStr::to_str).ok_or_else(||fail("unrepresentable or root source"))?.to_owned();
        stack.push((p,name));
    }
    let mut names=Names::default();let mut total=0u64;let mut rows=Vec::new();
    while let Some((p,name))=stack.pop(){
        if rows.len()>=MAX_ENTRIES{return Err(fail("source entry limit exceeded"));}
        let p=physical(&p,core::Kind::File).or_else(|_|physical(&p,core::Kind::Directory))?;
        let e=core::properties(&p)?;
        let directory=match e.kind{core::Kind::Directory=>true,core::Kind::File=>false,_=>return Err(fail("link, reparse point or special source not supported"))};
        let parts=portable_name(&name,directory)?;
        names.insert(&parts,directory)?;
        let size=e.size.unwrap_or(0);
        if size>MAX_FILE{return Err(fail("source file exceeds limit"));}
        total=total.checked_add(size).ok_or_else(||fail("source size overflow"))?;
        if total>MAX_TOTAL{return Err(fail("source total exceeds limit"));}
        let stamp=core::tasks::Stamp::read(&p)?;
        if directory{
            for child in fs::read_dir(&p)?{
                let child=child?;let child_name=child.file_name().into_string().map_err(|_|fail("source name cannot round-trip in Unicode"))?;
                if stack.len()>=MAX_ENTRIES{return Err(fail("source traversal limit exceeded"));}
                stack.push((child.path(),format!("{name}/{child_name}")));
            }
        }else{core::check_content_read(&p)?;}
        rows.push(Source{path:p,name,directory,stamp,size});
    }
    rows.sort_by(|a,b|a.name.cmp(&b.name));
    Ok(rows)
}
fn source_preview(rows:&[Source])->Value{
    use std::hash::{Hash,Hasher};
    let mut h=std::collections::hash_map::DefaultHasher::new();
    for row in rows{row.name.hash(&mut h);row.path.hash(&mut h);format!("{:?}",row.stamp).hash(&mut h);}
    json!({"count":rows.len(),"logicalBytes":rows.iter().map(|r|r.size).sum::<u64>(),"fingerprint":format!("{:016x}",h.finish()),"rows":rows.iter().take(5000).map(|r|json!({"name":r.name,"directory":r.directory,"size":r.size})).collect::<Vec<_>>(),"rowsTruncated":rows.len()>5000})
}
fn create(v:&Value)->Result<Value>{
    let rows=collect(v)?;let output=output_path(v)?;
    if source_preview(&rows)["fingerprint"]!=v["fingerprint"]{return Err(fail("archive source selection changed since preview"));}
    if rows.iter().any(|r|r.directory&&beneath(&output,&r.path)){return Err(fail("archive output is inside source tree"));}
    if format(v)?!="zip"{return tar_format::create(v,&rows,&output);}
    // Output is a new file in host-owned staging. The selected source tree was
    // enumerated before the output is created.
    let file=CappedFile::create(&output)?;
    let mut writer=ZipWriter::new(file);
    let method=match v["compression"].as_str().unwrap_or("deflate"){
        "store"=>CompressionMethod::Stored,"deflate"=>CompressionMethod::Deflated,_=>return Err(fail("unsupported compression method"))
    };
    let options=SimpleFileOptions::default().compression_method(method);
    for row in &rows{
        if !row.stamp.matches(&row.path){return Err(fail("source changed before archive creation"));}
        if row.directory{writer.add_directory(format!("{}/",row.name),options)?;}
        else{
            core::check_content_read(&row.path)?;
            writer.start_file(&row.name,options)?;
            let mut f=guarded_file(&row.path)?;
            stream_exact(&mut f,&mut writer,row.size)?;
        }
    }
    if rows.iter().any(|r|!r.stamp.matches(&r.path)){return Err(fail("source changed during archive creation"));}
    let file=writer.finish()?;file.sync_all()?;drop(file);
    // Verify the produced archive by actually reading every member.
    extract_or_test(&json!({"archive":output.to_str().ok_or_else(||fail("invalid output path"))?}),false)
}
fn run(v:&Value)->Result<Value>{
    match field(v,"op")?{
        "inspect"|"test"|"extract"=>{
            let p=path(v,"archive")?;let kind=detect(&p)?;
            if kind!="zip"{return tar_format::read(v,kind);}
            if field(v,"op")?=="inspect"{let(a,stamp)=read_archive(&p)?;let rows=inspect(&a)?;if !stamp.matches(&p){return Err(fail("archive changed"));}let mut m=metadata(&rows);m["integrity"]=json!("metadata-only");Ok(m)}
            else{let mut m=extract_or_test(v,field(v,"op")?=="extract")?;m["integrity"]=json!("member-crc32-verified");Ok(m)}
        },
        "plan_create"=>{let rows=collect(v)?;let f=format(v)?;if f!="zip"{tar_format::validate_create(&rows,f)?;}let mut m=source_preview(&rows);m["format"]=json!(f);Ok(m)},
        "create"=>create(v),
        _=>Err(fail("unknown archive worker operation"))
    }
}
fn main(){
    // Read stdin only after the host has assigned this process to its resource job.
    let mut bytes=Vec::new();
    let outcome=(||->Result<Value>{
        io::stdin().take(1024*1024+1).read_to_end(&mut bytes)?;
        if bytes.len()>1024*1024{return Err(fail("request too large"));}
        let v:Value=serde_json::from_slice(&bytes)?;run(&v)
    })();
    let result=match outcome{Ok(data)=>json!({"ok":true,"data":data}),Err(e)=>json!({"ok":false,"error":e.to_string()})};
    if serde_json::to_writer(io::stdout().lock(),&result).is_err(){std::process::exit(2);}
}
