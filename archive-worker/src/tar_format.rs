//! Strict streaming TAR / gzip-TAR subset. The tar crate owns header parsing,
//! checksums and writing; we never invoke its filesystem unpack APIs.
use super::*;
use flate2::{read::MultiGzDecoder,write::GzEncoder,Compression};

const MAX_EXPANDED:u64=MAX_TOTAL+64*1024*1024;
struct Bounded<R>{inner:R,read:u64,limit:u64}
impl<R:Read> Read for Bounded<R>{
    fn read(&mut self,buf:&mut [u8])->io::Result<usize>{
        if buf.is_empty(){return Ok(0);}
        let remaining=self.limit.saturating_sub(self.read);
        if remaining==0{
            let mut probe=[0u8;1];
            if self.inner.read(&mut probe)?==0{return Ok(0);}
            return Err(io::Error::other("TAR expanded stream exceeds safety limit"));
        }
        let nmax=buf.len().min(remaining as usize);
        let n=self.inner.read(&mut buf[..nmax])?;
        self.read+=n as u64;
        Ok(n)
    }
}
fn header(row:&Source)->Result<tar::Header>{
    let mut h=tar::Header::new_ustar();
    h.set_entry_type(if row.directory{tar::EntryType::Directory}else{tar::EntryType::Regular});
    h.set_mode(if row.directory{0o755}else{0o644});
    h.set_uid(0);h.set_gid(0);h.set_mtime(0);h.set_size(row.size);
    h.set_path(&row.name)?;
    // Do not let a platform-specific path encoder change the member name.
    if h.path_bytes().as_ref()!=row.name.as_bytes(){return Err(fail("TAR USTAR name cannot round-trip"));}
    h.set_cksum();
    Ok(h)
}
pub(super) fn validate_create(rows:&[Source],kind:&str)->Result<()>{
    let mut expanded=1024u64;
    for row in rows{
        header(row)?;
        expanded=expanded.checked_add(512+(row.size+511)/512*512).ok_or_else(||fail("TAR size overflow"))?;
    }
    if expanded>MAX_EXPANDED{return Err(fail("TAR expanded size exceeds limit"));}
    if kind=="tar"&&expanded>MAX_ARCHIVE{return Err(fail("TAR output exceeds 2 GiB limit"));}
    Ok(())
}
fn compare_exact(input:&mut impl Read,source:&mut impl Read,expected:u64)->Result<()>{
    let mut remaining=expected;
    let mut a=vec![0u8;128*1024];let mut b=vec![0u8;128*1024];
    while remaining>0{
        let n=remaining.min(a.len() as u64) as usize;
        input.read_exact(&mut a[..n])?;source.read_exact(&mut b[..n])?;
        if a[..n]!=b[..n]{return Err(fail("generated TAR member differs from source bytes"));}
        remaining-=n as u64;
    }
    if input.read(&mut a[..1])?!=0||source.read(&mut b[..1])?!=0{
        return Err(fail("generated TAR member length mismatch"));
    }
    Ok(())
}
fn read_stream<R:Read>(input:R,limit:u64,kind:&str,out:Option<&Path>,verify:Option<&[Source]>)->Result<Value>{
    let mut archive=tar::Archive::new(Bounded{inner:input,read:0,limit});
    let mut names=Names::default();
    let mut rows=Vec::new();let mut total=0u64;let mut last_end=0u64;
    {
        // Raw mode prevents extensions from altering the name/size after
        // validation. Deliberately reject PAX/GNU long/sparse extensions.
        for result in archive.entries()?.raw(true){
            let mut entry=result?;
            if rows.len()>=MAX_ENTRIES{return Err(fail("TAR entry limit exceeded"));}
            let ty=entry.header().entry_type();
            let directory=ty.is_dir();
            if !directory&&!ty.is_file(){return Err(fail("unsupported TAR member type (links, devices, sparse and extension records forbidden)"));}
            if entry.header().link_name_bytes().is_some(){return Err(fail("TAR link target forbidden"));}
            // Use the library-owned raw header pathname, not normalized
            // Path components that could hide traversal/absolute spelling.
            let raw=entry.header().path_bytes();
            let name=std::str::from_utf8(&raw)?;
            let parts=portable_name(name,directory)?;
            names.insert(&parts,directory)?;
            let size=entry.size();
            if size>MAX_FILE||directory&&size!=0{return Err(fail("TAR member size/type limit exceeded"));}
            total=total.checked_add(size).ok_or_else(||fail("TAR size overflow"))?;
            if total>MAX_TOTAL{return Err(fail("TAR expansion exceeds 4 GiB"));}
            last_end=entry.raw_file_position().checked_add((size+511)/512*512).ok_or_else(||fail("TAR offset overflow"))?;
            let member=Member{index:rows.len(),parts,directory,size,compressed:0};
            if let Some(sources)=verify{
                let source=sources.get(rows.len()).ok_or_else(||fail("generated TAR has extra member"))?;
                if member.name()!=source.name||directory!=source.directory||size!=source.size||!source.stamp.matches(&source.path){
                    return Err(fail("generated TAR does not match planned source"));
                }
                if !directory{
                    let mut file=guarded_file(&source.path)?;
                    compare_exact(&mut entry,&mut file,size)?;
                }
            }else if let Some(root)=out{
                if directory{ensure_member_dirs(root,&member.parts)?;}
                else{
                    ensure_member_dirs(root,&member.parts[..member.parts.len()-1])?;
                    let mut file=OpenOptions::new().write(true).create_new(true).open(member.path(root))?;
                    stream_exact(&mut entry,&mut file,size)?;file.sync_all()?;
                }
            }else{stream_exact(&mut entry,&mut io::sink(),size)?;}
            rows.push(member);
        }
    }
    // The TAR library consumes the first end marker. Require the second
    // zero block and only zero padding afterwards; drain gzip to actual EOF
    // so flate2 checks CRC32/ISIZE and detects truncated trailers.
    let mut input=archive.into_inner();
    if input.read!=last_end+512{return Err(fail("missing TAR end marker"));}
    let mut buf=[0u8;128*1024];let mut padding=0u64;
    loop{
        let n=input.read(&mut buf)?;
        if n==0{break;}
        if buf[..n].iter().any(|&b|b!=0){return Err(fail("nonzero data after TAR end marker"));}
        padding+=n as u64;
    }
    if padding<512||padding%512!=0{return Err(fail("invalid TAR end padding"));}
    if verify.is_some_and(|v|v.len()!=rows.len()){return Err(fail("generated TAR omitted planned members"));}
    let mut info=metadata(&rows);
    info["format"]=json!(kind);
    info["integrity"]=json!(if kind=="tar.gz"{"tar-header-lengths-and-gzip-crc32-isize-verified"}else{"tar-header-checksums-and-lengths-only"});
    info["expandedBytes"]=json!(input.read);
    for row in info["rows"].as_array_mut().unwrap(){row["compressedSize"]=Value::Null;}
    if verify.is_some(){info["sourceBytesVerified"]=json!(true);}
    Ok(info)
}
fn checked_read(p:&Path,kind:&str,out:Option<&Path>,verify:Option<&[Source]>)->Result<Value>{
    let file=guarded_file(p)?;
    let stamp=core::tasks::Stamp::read(p)?;
    let bytes=file.metadata()?.len();
    if bytes>MAX_ARCHIVE{return Err(fail("TAR archive exceeds 2 GiB input limit"));}
    let info=if kind=="tar.gz"{
        // Aggregate ratio guard (gzip has no per-TAR-member compressed sizes).
        let limit=MAX_EXPANDED.min(bytes.saturating_mul(1000).max(16*1024*1024));
        read_stream(MultiGzDecoder::new(file),limit,kind,out,verify)?
    }else{read_stream(file,MAX_EXPANDED,kind,out,verify)?};
    if !stamp.matches(p){return Err(fail("TAR source changed during operation"));}
    Ok(info)
}
pub(super) fn read(v:&Value,kind:&str)->Result<Value>{
    let p=path(v,"archive")?;
    let out=if field(v,"op")?=="extract"{
        let p=path(v,"output")?;ensure_empty_stage(&p)?;Some(physical(&p,core::Kind::Directory)?)
    }else{None};
    checked_read(&p,kind,out.as_deref(),None)
}
fn write_tar<W:Write>(writer:W,rows:&[Source])->Result<W>{
    let mut tar=tar::Builder::new(writer);
    for row in rows{
        if !row.stamp.matches(&row.path){return Err(fail("source changed before TAR creation"));}
        let h=header(row)?;
        if row.directory{tar.append(&h,io::empty())?;}
        else{
            let mut source=guarded_file(&row.path)?;
            let mut limited=(&mut source).take(row.size);
            tar.append(&h,&mut limited)?;
            if limited.limit()!=0{return Err(fail("source truncated during TAR creation"));}
            let mut probe=[0u8;1];if source.read(&mut probe)?!=0{return Err(fail("source expanded during TAR creation"));}
        }
    }
    tar.finish()?;
    Ok(tar.into_inner()?)
}
pub(super) fn create(v:&Value,rows:&[Source],output:&Path)->Result<Value>{
    let kind=format(v)?;
    validate_create(rows,kind)?;
    if kind=="tar"&&v["compression"].as_str().unwrap_or("store")!="store"{return Err(fail("TAR requires store compression"));}
    if kind=="tar.gz"&&v["compression"].as_str().unwrap_or("gzip")!="gzip"{return Err(fail("TAR.GZ requires gzip compression"));}
    // A direct standalone caller must not put output in a selected tree.
    if rows.iter().any(|r|r.directory&&beneath(output,&r.path)){return Err(fail("archive output is inside source tree"));}
    let file=CappedFile::create(output)?;
    let file=if kind=="tar.gz"{
        let encoder=write_tar(GzEncoder::new(file,Compression::default()),rows)?;
        encoder.finish()?
    }else{write_tar(file,rows)?};
    file.sync_all()?;drop(file);
    let info=checked_read(output,kind,None,Some(rows))?;
    if rows.iter().any(|r|!r.stamp.matches(&r.path)){return Err(fail("source changed during TAR creation or verification"));}
    Ok(info)
}
