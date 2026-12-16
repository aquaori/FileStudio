//! Windows platform integration; safe failure on unsupported systems.
use std::{io,path::{Path,PathBuf},ffi::OsString};
#[derive(Debug,Clone)]
pub struct Volume {pub root:PathBuf,pub free:Option<u64>,pub total:Option<u64>}
#[derive(Debug,Clone)]pub struct RecycleItem{pub id:OsString,pub original:PathBuf,pub directory:bool,pub deleted:Option<std::time::SystemTime>,pub size:Option<u64>}
#[derive(Debug,Clone)]
pub struct Location {pub label:&'static str,pub path:PathBuf}
#[cfg(windows)]
mod win {
    use super::*;
    use std::{ffi::{c_void,OsStr},os::windows::ffi::{OsStrExt,OsStringExt},ptr};
    #[repr(C)]
    #[derive(Clone,Copy,PartialEq,Eq)]
    struct Guid {a:u32,b:u16,c:u16,d:[u8;8]}
    const fn guid(a:u32,b:u16,c:u16,d:[u8;8])->Guid {Guid{a,b,c,d}}
    const CLSID_FILEOP:Guid=guid(0x3ad05575,0x8857,0x4850,[0x92,0x77,0x11,0xb8,0x5b,0xdb,0x8e,0x09]);
    const IID_FILEOP:Guid=guid(0x947aab5f,0x0a5c,0x4c13,[0xb4,0xd6,0x4b,0xf7,0x83,0x6f,0xc9,0xf8]);
    const IID_SHELLITEM:Guid=guid(0x43826d1e,0xe718,0x42ee,[0xbc,0x55,0xa1,0xe2,0x61,0xc3,0x7b,0xfe]);
    type Raw=*mut c_void;
    #[link(name="ole32")]
    extern "system" {
        fn CoInitializeEx(reserved:Raw,mode:u32)->i32;
        fn CoUninitialize();
        fn CoCreateInstance(clsid:*const Guid,outer:Raw,context:u32,iid:*const Guid,obj:*mut Raw)->i32;
        fn CoTaskMemFree(p:Raw);
        fn OleInitialize(reserved:Raw)->i32;
        fn OleUninitialize();
        fn DoDragDrop(object:Raw,source:Raw,effects:u32,result:*mut u32)->i32;
    }
    #[repr(C)]
    struct OpenAsInfo{file:*const u16,class:*const u16,flags:u32}
    #[repr(C)]
    struct RecycleInfo {size:u32,bytes:i64,items:i64}
    #[repr(C)]struct PropertyKey{fmt:Guid,pid:u32}
    #[repr(C)]struct InvokeInfo{size:u32,mask:u32,hwnd:isize,verb:*const u8,parameters:*const u8,directory:*const u8,show:i32,hotkey:u32,icon:isize}
    #[link(name="propsys")]extern "system"{fn PSGetPropertyKeyFromName(name:*const u16,key:*mut PropertyKey)->i32;}
    #[link(name="shell32")]
    extern "system" {
        fn SHGetKnownFolderItem(id:*const Guid,flags:u32,token:Raw,iid:*const Guid,obj:*mut Raw)->i32;
        fn SHCreateItemFromParsingName(path:*const u16,ctx:Raw,iid:*const Guid,obj:*mut Raw)->i32;
        fn SHQueryRecycleBinW(root:*const u16,info:*mut RecycleInfo)->i32;
        fn SHParseDisplayName(name:*const u16,ctx:Raw,pidl:*mut Raw,mask:u32,out:*mut u32)->i32;
        fn ILFindLastID(pidl:Raw)->Raw;
        fn SHCreateDataObject(folder:Raw,n:u32,items:*const Raw,inner:Raw,iid:*const Guid,obj:*mut Raw)->i32;
        fn SHOpenWithDialog(hwnd:isize,info:*const OpenAsInfo)->i32;
        fn SHGetKnownFolderPath(id:*const Guid,flags:u32,token:Raw,path:*mut *mut u16)->i32;
        fn DragQueryFileW(h:Raw,index:u32,out:*mut u16,n:u32)->u32;
    }
    #[repr(C)]
    struct StreamData{size:i64,name:[u16;296]}
    #[repr(C)]
    struct ByHandle { attrs:u32,created:[u32;2],accessed:[u32;2],written:[u32;2],volume:u32,size_hi:u32,size_lo:u32,links:u32,index_hi:u32,index_lo:u32 }
    #[link(name="kernel32")]
    extern "system" {
        fn CreateFileW(path:*const u16,access:u32,share:u32,security:Raw,disposition:u32,flags:u32,template:Raw)->Raw;
        fn GetFileInformationByHandle(h:Raw,info:*mut ByHandle)->i32;
        fn CloseHandle(h:Raw)->i32;
        fn FindFirstStreamW(path:*const u16,level:i32,data:*mut StreamData,flags:u32)->Raw;
        fn FindNextStreamW(handle:Raw,data:*mut StreamData)->i32;
        fn FindClose(handle:Raw)->i32;
        fn GetVolumeInformationByHandleW(h:Raw,name:*mut u16,name_size:u32,serial:*mut u32,max_component:*mut u32,flags:*mut u32,fs_name:*mut u16,fs_name_size:u32)->i32;
        fn SetFileAttributesW(path:*const u16,attributes:u32)->i32;
        fn CopyFileExW(src:*const u16,dst:*const u16,progress:Option<extern "system" fn(i64,i64,i64,i64,u32,u32,Raw,Raw,Raw)->u32>,data:Raw,cancel:*mut i32,flags:u32)->i32;
        fn GetLogicalDrives()->u32;
        fn GetDriveTypeW(root:*const u16)->u32;
        fn GetDiskFreeSpaceExW(root:*const u16,available:*mut u64,total:*mut u64,free:*mut u64)->i32;
        fn GlobalAlloc(flags:u32,bytes:usize)->Raw;
        fn GlobalLock(handle:Raw)->Raw;
        fn GlobalUnlock(handle:Raw)->i32;
        fn GlobalFree(handle:Raw)->Raw;
        fn GlobalSize(handle:Raw)->usize;
    }
    #[link(name="user32")]
    extern "system" {
        fn OpenClipboard(hwnd:isize)->i32;
        fn CloseClipboard()->i32;
        fn EmptyClipboard()->i32;
        fn SetClipboardData(format:u32,handle:Raw)->Raw;
        fn GetClipboardData(format:u32)->Raw;
        fn RegisterClipboardFormatW(name:*const u16)->u32;
        fn GetClipboardSequenceNumber()->u32;
        fn CreatePopupMenu()->isize;
        fn DestroyMenu(menu:isize)->i32;
    }
    fn wide(p:&OsStr)->Vec<u16>{p.encode_wide().chain(Some(0)).collect()}
    fn hr(h:i32)->io::Result<()> {if h<0{Err(io::Error::other(format!("Windows Shell HRESULT 0x{:08x}",h as u32)))}else{Ok(())}}
    struct Com;
    impl Com {fn init()->io::Result<Self>{hr(unsafe{CoInitializeEx(ptr::null_mut(),2)})?;Ok(Self)}}
    impl Drop for Com{fn drop(&mut self){unsafe{CoUninitialize()}}}
    struct Obj(Raw);
    impl Obj {fn v(&self)->*const usize{unsafe{*(self.0 as *const *const usize)}}}
    impl Drop for Obj{fn drop(&mut self){if !self.0.is_null(){unsafe{let f:extern "system" fn(Raw)->u32=std::mem::transmute(*self.v().add(2));f(self.0);}}}}
    pub fn shell_path(p:&Path)->PathBuf{
        let raw:Vec<u16>=p.as_os_str().encode_wide().collect();
        let unc:Vec<u16>=r"\\?\UNC\".encode_utf16().collect();
        let verb:Vec<u16>=r"\\?\".encode_utf16().collect();
        if raw.starts_with(&unc){let mut b=vec![92,92];b.extend_from_slice(&raw[unc.len()..]);PathBuf::from(OsString::from_wide(&b))}
        else if raw.starts_with(&verb){PathBuf::from(OsString::from_wide(&raw[verb.len()..]))}
        else {p.to_owned()}
    }
    const RECYCLE_FOLDER:Guid=guid(0xb7534046,0x3ecb,0x4c18,[0xbe,0x4e,0x64,0xcd,0x4c,0xb7,0xd6,0xac]);
    const BHID_ENUM:Guid=guid(0x94f60519,0x2850,0x4924,[0xaa,0x5a,0xd1,0x5e,0x84,0x86,0x80,0x39]);
    const IID_ENUM:Guid=guid(0x70629033,0xe363,0x4a28,[0xa5,0x67,0x0d,0xb7,0x80,0x06,0xe6,0xd7]);
    const IID_ITEM2:Guid=guid(0x7e9fb0d3,0x919f,0x4307,[0xab,0x2e,0x9b,0x18,0x60,0x31,0x0c,0x93]);
    const BHID_UI:Guid=guid(0x3981e225,0xf559,0x11d3,[0x8e,0x3a,0x00,0xc0,0x4f,0x68,0x37,0xd5]);
    const IID_CONTEXT_MENU:Guid=guid(0x000214e4,0,0,[0xc0,0,0,0,0,0,0,0x46]);
    fn object(raw:Raw)->io::Result<Obj>{if raw.is_null(){Err(io::Error::other("null Shell COM object"))}else{Ok(Obj(raw))}}
    fn bind(item:&Obj,handler:&Guid,iid:&Guid)->io::Result<Obj>{
        let mut raw=ptr::null_mut();let f:extern "system" fn(Raw,Raw,*const Guid,*const Guid,*mut Raw)->i32=unsafe{std::mem::transmute(*item.v().add(3))};
        hr(f(item.0,ptr::null_mut(),handler,iid,&mut raw))?;object(raw)
    }
    fn query(item:&Obj,iid:&Guid)->io::Result<Obj>{
        let mut raw=ptr::null_mut();let f:extern "system" fn(Raw,*const Guid,*mut Raw)->i32=unsafe{std::mem::transmute(*item.v())};
        hr(f(item.0,iid,&mut raw))?;object(raw)
    }
    fn owned_wide(p:*mut u16)->io::Result<OsString>{
        if p.is_null(){return Err(io::Error::other("null Shell string"));}
        unsafe{let mut n=0usize;while n<65536&&*p.add(n)!=0{n+=1;}let out=if n==65536{Err(io::Error::other("Shell string exceeds limit"))}else{Ok(OsString::from_wide(std::slice::from_raw_parts(p,n)))};CoTaskMemFree(p.cast());out}
    }
    fn display(item:&Obj,format:u32)->io::Result<OsString>{
        let f:extern "system" fn(Raw,u32,*mut *mut u16)->i32=unsafe{std::mem::transmute(*item.v().add(5))};
        let mut p=ptr::null_mut();hr(f(item.0,format,&mut p))?;owned_wide(p)
    }
    fn key(name:&str)->io::Result<PropertyKey>{let mut k:PropertyKey=unsafe{std::mem::zeroed()};let w=wide(OsStr::new(name));hr(unsafe{PSGetPropertyKeyFromName(w.as_ptr(),&mut k)})?;Ok(k)}
    fn prop_string(item:&Obj,name:&str)->io::Result<OsString>{
        let k=key(name)?;let mut p=ptr::null_mut();
        let f:extern "system" fn(Raw,*const PropertyKey,*mut *mut u16)->i32=unsafe{std::mem::transmute(*item.v().add(17))};
        hr(f(item.0,&k,&mut p))?;owned_wide(p)
    }
    fn prop_time(item:&Obj,name:&str)->Option<std::time::SystemTime>{
        let k=key(name).ok()?;let mut value=[0u32;2];
        let f:extern "system" fn(Raw,*const PropertyKey,*mut u32)->i32=unsafe{std::mem::transmute(*item.v().add(15))};
        if f(item.0,&k,value.as_mut_ptr())<0{return None;}
        let ticks=((value[1] as u64)<<32)|value[0] as u64;let unix=ticks.checked_sub(116444736000000000)?;
        std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_nanos(unix.checked_mul(100)?))
    }
    fn prop_size(item:&Obj)->Option<u64>{
        let k=key("System.Size").ok()?;let mut v=0;
        let f:extern "system" fn(Raw,*const PropertyKey,*mut u64)->i32=unsafe{std::mem::transmute(*item.v().add(19))};
        (f(item.0,&k,&mut v)>=0).then_some(v)
    }
    fn recycle_original(id:&OsStr,deleted_from:&Path)->io::Result<PathBuf>{
        // Read metadata only for the physical item exposed by the Shell namespace.
        // Never move or remove $I/$R directly. Unknown formats are not restorable.
        use std::io::Read;
        let physical=PathBuf::from(id);
        let file=physical.file_name().ok_or_else(||super::super::invalid("missing recycled item name"))?;
        let units=file.encode_wide().collect::<Vec<_>>();
        if units.len()<3||units[0]!=b'$' as u16||units[1]!=b'R' as u16{return Err(super::super::invalid("unrecognized recycled item identity"));}
        let mut info=units;info[1]=b'I' as u16;
        let metadata=physical.with_file_name(OsString::from_wide(&info));
        let mut data=Vec::new();std::fs::File::open(metadata)?.take(131_073).read_to_end(&mut data)?;
        if data.len()<24||data.len()>131_072{return Err(super::super::invalid("invalid recycle metadata size"));}
        let version=u64::from_le_bytes(data[..8].try_into().unwrap());
        let bytes=match version{
            1=>&data[24..],
            2 if data.len()>=28=>{let n=u32::from_le_bytes(data[24..28].try_into().unwrap()) as usize;let end=28usize.checked_add(n.checked_mul(2).ok_or_else(||super::super::invalid("invalid recycle path length"))?).ok_or_else(||super::super::invalid("invalid recycle path length"))?;data.get(28..end).ok_or_else(||super::super::invalid("truncated recycle path"))?},
            _=>return Err(super::super::unsupported("unrecognized recycle metadata version")),
        };
        let path=PathBuf::from(OsString::from_wide(&bytes.chunks_exact(2).map(|x|u16::from_le_bytes([x[0],x[1]])).take_while(|x|*x!=0).collect::<Vec<_>>()));
        if !path.is_absolute()||!path.parent().is_some_and(|parent|super::super::path_eq(&shell_path(parent),&shell_path(deleted_from))){return Err(super::super::invalid("recycle metadata and Shell origin disagree"));}
        super::super::validate_name(path.file_name().ok_or_else(||super::super::invalid("missing original name"))?)?;Ok(path)
    }
    fn recycle_item(item:&Obj)->io::Result<super::RecycleItem>{
        let id=display(item,0x80028000)?;
        let item2=query(item,&IID_ITEM2)?;
        let deleted_from=PathBuf::from(prop_string(&item2,"System.Recycle.DeletedFrom")?);
        let original=recycle_original(&id,&deleted_from)?;
        let mut attr=0u32;
        let f:extern "system" fn(Raw,u32,*mut u32)->i32=unsafe{std::mem::transmute(*item.v().add(6))};
        hr(f(item.0,0x20000000,&mut attr))?;
        let directory=attr&0x20000000!=0;
        Ok(super::RecycleItem{id,original,directory,deleted:prop_time(&item2,"System.Recycle.DateDeleted"),size:if directory{None}else{prop_size(&item2)}})
    }
    fn enumerate_recycle()->io::Result<Vec<(Obj,super::RecycleItem)>>{
        let mut raw=ptr::null_mut();
        hr(unsafe{SHGetKnownFolderItem(&RECYCLE_FOLDER,0,ptr::null_mut(),&IID_SHELLITEM,&mut raw)})?;
        let folder=object(raw)?;
        let enumeration=bind(&folder,&BHID_ENUM,&IID_ENUM)?;
        let next:extern "system" fn(Raw,u32,*mut Raw,*mut u32)->i32=unsafe{std::mem::transmute(*enumeration.v().add(3))};
        let mut result=Vec::new();
        for _ in 0..100_000{
            let mut raw=ptr::null_mut();let mut fetched=0;let status=next(enumeration.0,1,&mut raw,&mut fetched);
            hr(status)?;if fetched==0||raw.is_null(){break;}
            let item=object(raw)?;
            if let Ok(info)=recycle_item(&item){result.push((item,info));}
        }
        Ok(result)
    }
    pub fn recycle_items()->io::Result<Vec<super::RecycleItem>>{
        let _com=Com::init()?;let mut items=enumerate_recycle()?.into_iter().map(|(_,i)|i).collect::<Vec<_>>();
        items.sort_by_key(|i|std::cmp::Reverse(i.deleted));Ok(items)
    }
    fn restore_item(item:&Obj,info:&super::RecycleItem)->io::Result<PathBuf>{
        // Revalidate the original path immediately before invoking the Shell verb.
        let dest=super::super::target(&info.original)?;super::super::absent(&dest)?;
        let menu=bind(item,&BHID_UI,&IID_CONTEXT_MENU)?;
        let popup=unsafe{CreatePopupMenu()};if popup==0{return Err(io::Error::last_os_error());}
        let result=(||{
            let query:extern "system" fn(Raw,isize,u32,u32,u32,u32)->i32=unsafe{std::mem::transmute(*menu.v().add(3))};
            let status=query(menu.0,popup,0,1,4096,0);hr(status)?;
            let get:extern "system" fn(Raw,usize,u32,*mut u32,*mut u8,u32)->i32=unsafe{std::mem::transmute(*menu.v().add(5))};
            let mut found=false;
            for offset in 0..(status as u32&0xffff).min(4096){let mut b=[0u8;256];if get(menu.0,offset as usize,0,ptr::null_mut(),b.as_mut_ptr(),b.len() as u32)>=0{
                let n=b.iter().position(|&c|c==0).unwrap_or(b.len());if b[..n].eq_ignore_ascii_case(b"undelete"){found=true;break;}
            }}
            if !found{return Err(super::super::unsupported("Shell did not expose its canonical restore verb"));}
            let invoke:extern "system" fn(Raw,*const InvokeInfo)->i32=unsafe{std::mem::transmute(*menu.v().add(4))};
            let info=InvokeInfo{size:std::mem::size_of::<InvokeInfo>() as u32,mask:0,hwnd:0,verb:b"undelete\0".as_ptr(),parameters:ptr::null(),directory:ptr::null(),show:1,hotkey:0,icon:0};
            hr(invoke(menu.0,&info))
        })();
        unsafe{DestroyMenu(popup);}result?;
        for _ in 0..80{
            if fs_present(&dest){let still_present=enumerate_recycle()?.iter().any(|(_,x)|x.id==info.id);if !still_present{return Ok(dest);}}
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        Err(io::Error::other("Shell restore outcome not confirmed; inspect original location and recycle bin"))
    }
    fn fs_present(p:&Path)->bool{std::fs::symlink_metadata(p).is_ok()}
    pub fn restore_recycle(id:&OsStr,original:&Path)->io::Result<PathBuf>{
        let _com=Com::init()?;
        let mut matches=enumerate_recycle()?.into_iter().filter(|(_,x)|x.id==id&&super::super::path_eq(&shell_path(&x.original),&shell_path(original))).collect::<Vec<_>>();
        if matches.len()!=1{return Err(super::super::invalid("recycled item is missing or ambiguous"));}
        let (item,info)=matches.pop().unwrap();restore_item(&item,&info)
    }
    pub fn restore_recycle_unique(original:&Path)->io::Result<PathBuf>{
        let _com=Com::init()?;
        let target=super::super::target(original)?;
        let mut matches=enumerate_recycle()?.into_iter().filter(|(_,x)|super::super::path_eq(&shell_path(&x.original),&shell_path(&target))).collect::<Vec<_>>();
        if matches.len()!=1{return Err(io::Error::other(format!("expected one recycled item at original path, found {}",matches.len())));}
        let (item,info)=matches.pop().unwrap();restore_item(&item,&info)
    }
    pub fn recycle_stats(path:&Path)->io::Result<(i64,i64)>{
        let p=shell_path(path);
        let s:Vec<u16>=p.as_os_str().encode_wide().collect();
        if s.len()<3 || s[1]!=58 || s[2]!=92 {return Err(super::super::unsupported("recycle is limited to local fixed drives"));}
        let root=[s[0],58,92,0];
        if unsafe{GetDriveTypeW(root.as_ptr())}!=3{return Err(super::super::unsupported("this drive is not a fixed local disk"));}
        let mut info=RecycleInfo{size:std::mem::size_of::<RecycleInfo>() as u32,bytes:0,items:0};
        hr(unsafe{SHQueryRecycleBinW(root.as_ptr(),&mut info)})?;Ok((info.items,info.bytes))
    }
    pub fn can_recycle(path:&Path)->io::Result<()>{recycle_stats(path).map(|_|())}
    pub fn recycle(path:&Path)->io::Result<()>{
        can_recycle(path)?;
        // Dedicated STA call context; no permanent-delete fallback. FOFX_RECYCLEONDELETE
        // explicitly requests recycling; keep the OS's destructive confirmation UI enabled.
        let _com=Com::init()?;
        let mut op=ptr::null_mut();hr(unsafe{CoCreateInstance(&CLSID_FILEOP,ptr::null_mut(),1,&IID_FILEOP,&mut op)})?;
        if op.is_null(){return Err(io::Error::other("null FileOperation"));}
        let op=Obj(op);
        let mut item=ptr::null_mut();let path_w=wide(shell_path(path).as_os_str());
        hr(unsafe{SHCreateItemFromParsingName(path_w.as_ptr(),ptr::null_mut(),&IID_SHELLITEM,&mut item)})?;
        if item.is_null(){return Err(io::Error::other("null ShellItem"));}
        let item=Obj(item);
        unsafe {
            let flags:extern "system" fn(Raw,u32)->i32=std::mem::transmute(*op.v().add(5));
            let delete:extern "system" fn(Raw,Raw,Raw)->i32=std::mem::transmute(*op.v().add(18));
            let perform:extern "system" fn(Raw)->i32=std::mem::transmute(*op.v().add(21));
            let aborted:extern "system" fn(Raw,*mut i32)->i32=std::mem::transmute(*op.v().add(22));
            // ALLOWUNDO, WANTNUKEWARNING, NOERRORUI, RECYCLEONDELETE, EARLYFAILURE.
            hr(flags(op.0,0x0040|0x4000|0x0400|0x00080000|0x00100000))?;
            hr(delete(op.0,item.0,ptr::null_mut()))?;
            hr(perform(op.0))?;
            let mut cancelled=0;hr(aborted(op.0,&mut cancelled))?;
            if cancelled!=0{return Err(io::Error::other("recycle cancelled or failed"));}
        }
        match std::fs::symlink_metadata(path){Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(()),_=>Err(io::Error::other("recycling not confirmed; source remains or could not be checked"))}
    }
    struct Find(Raw);
    impl Drop for Find{fn drop(&mut self){unsafe{FindClose(self.0);}}}
    fn named_streams_supported(path:&Path)->io::Result<bool>{
        let w=wide(path.as_os_str());
        let h=unsafe{CreateFileW(w.as_ptr(),0x80,7,ptr::null_mut(),3,0x02000000|0x00200000,ptr::null_mut())};
        if h as isize == -1{return Err(io::Error::last_os_error());}
        let mut flags=0u32;
        let ok=unsafe{GetVolumeInformationByHandleW(h,ptr::null_mut(),0,ptr::null_mut(),ptr::null_mut(),&mut flags,ptr::null_mut(),0)};
        let result=if ok==0{Err(io::Error::last_os_error())}else{Ok(flags&0x00040000!=0)};
        unsafe{CloseHandle(h);}result
    }
    fn streams(path:&Path)->io::Result<Vec<(OsString,u64)>>{
        let w=wide(path.as_os_str());let mut data:StreamData=unsafe{std::mem::zeroed()};
        let h=unsafe{FindFirstStreamW(w.as_ptr(),0,&mut data,0)};
        if h as isize == -1{
            let e=io::Error::last_os_error();
            if e.raw_os_error()==Some(38){return Ok(Vec::new());}
            // FAT/exFAT and other volumes without named streams are not errors.
            // Do not suppress enumeration errors on a stream-capable or unknown filesystem.
            if matches!(e.raw_os_error(),Some(1|50|87))&&named_streams_supported(path).is_ok_and(|supported|!supported){return Ok(Vec::new());}
            return Err(io::Error::other(format!("cannot certify named streams on {}: {e}",path.display())));
        }
        let _find=Find(h);let mut result=Vec::new();
        loop{
            let n=data.name.iter().position(|&x|x==0).ok_or_else(||io::Error::other("unterminated stream name"))?;
            let name=OsString::from_wide(&data.name[..n]);
            if name!=OsStr::new("::$DATA"){
                let s=name.to_string_lossy();
                if !s.starts_with(':')||!s.ends_with(":$DATA")||s.contains(['\\','/'])||data.size<0{return Err(io::Error::other("unsupported stream format"));}
                result.push((name,data.size as u64));
            }
            if unsafe{FindNextStreamW(h,&mut data)}==0{
                let e=io::Error::last_os_error();if e.raw_os_error()==Some(38){break;}return Err(e);
            }
        }
        result.sort();Ok(result)
    }
    /// Logical named-stream bytes, not allocated disk space.
    pub fn named_stream_bytes(path:&Path)->io::Result<u64>{
        streams(path)?.iter().try_fold(0u64,|n,(_,size)|n.checked_add(*size).ok_or_else(||io::Error::other("stream size overflow")))
    }
    struct CopyContext<'a>{observer:&'a mut dyn super::super::CopyObserver}
    extern "system" fn copy_progress(total:i64,done:i64,_stream:i64,_stream_done:i64,_num:u32,_reason:u32,_src:Raw,_dst:Raw,data:Raw)->u32{
        // The callback is synchronous and the context lives through CopyFileExW.
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
            let ctx=unsafe{&mut *(data as *mut CopyContext<'_>)};
            ctx.observer.progress(done.max(0) as u64,total.max(0) as u64);
            if ctx.observer.cancelled(){1}else{0}
        })).unwrap_or(1)
    }
    pub fn copy_regular_observed(src:&Path,dst:&Path,observer:&mut dyn super::super::CopyObserver)->io::Result<()>{
        let src=wide(src.as_os_str());let dst=wide(dst.as_os_str());let mut context=CopyContext{observer};
        let ok=unsafe{CopyFileExW(src.as_ptr(),dst.as_ptr(),Some(copy_progress),(&mut context as *mut CopyContext<'_>).cast(),ptr::null_mut(),1)};
        if context.observer.cancelled(){return Err(io::Error::new(io::ErrorKind::Interrupted,"copy cancelled"));}
        if ok==0{Err(io::Error::last_os_error())}else{Ok(())}
    }
    pub fn verify_streams(src:&Path,dst:&Path,p:&mut[u8],q:&mut[u8],observer:&mut dyn super::super::CopyObserver)->io::Result<()>{
        let a=streams(src)?;let b=streams(dst)?;
        if a!=b{return Err(io::Error::other("named data streams differ; source must be retained"));}
        for (n,len) in a{let mut x=src.as_os_str().to_owned();x.push(&n);let mut y=dst.as_os_str().to_owned();y.push(&n);super::super::verify_bytes(Path::new(&x),Path::new(&y),len,p,q,observer)?;}
        Ok(())
    }
    /// Copy directory ADS explicitly. CopyFileEx only handles regular files.
    /// All writes remain within the staged directory; no existing stream is replaced.
    pub fn copy_directory_streams(src:&Path,dst:&Path,observer:&mut dyn super::super::CopyObserver)->io::Result<()>{
        use std::io::{Read,Write};
        let streams=streams(src)?;
        if streams.is_empty(){return Ok(());}
        let mut buffer=vec![0u8;128*1024];
        for (name,len) in streams{
            super::super::check_cancel(observer)?;
            let mut from=src.as_os_str().to_owned();from.push(&name);
            let mut to=dst.as_os_str().to_owned();to.push(&name);
            let mut input=std::fs::File::open(Path::new(&from))?;
            let mut output=std::fs::OpenOptions::new().write(true).create_new(true).open(Path::new(&to))?;
            let mut copied=0u64;
            loop{
                super::super::check_cancel(observer)?;
                let count=input.read(&mut buffer)?;
                if count==0{break;}
                output.write_all(&buffer[..count])?;copied+=count as u64;
                if copied>len{return Err(io::Error::other("directory stream changed during copy"));}
                observer.progress(copied,len);
            }
            if copied!=len{return Err(io::Error::other("directory stream length changed during copy"));}
            output.sync_all()?;
        }
        Ok(())
    }
    pub fn preserve_directory_attributes(path:&Path,metadata:&std::fs::Metadata)->io::Result<()>{
        use std::os::windows::fs::MetadataExt;
        // Ordinary attributes; compression/encryption/sparse and ACL require separate APIs.
        let attributes=metadata.file_attributes()&(0x1|0x2|0x4|0x20|0x2000);
        let w=wide(path.as_os_str());
        if unsafe{SetFileAttributesW(w.as_ptr(),if attributes==0{0x80}else{attributes})}==0{return Err(io::Error::last_os_error());}
        Ok(())
    }
    fn handle_information(path:&Path)->io::Result<ByHandle>{
        let w=wide(path.as_os_str());
        let h=unsafe{CreateFileW(w.as_ptr(),0x80,7,ptr::null_mut(),3,0x02000000|0x00200000,ptr::null_mut())};
        if h as isize == -1{return Err(io::Error::last_os_error());}
        let mut info:ByHandle=unsafe{std::mem::zeroed()};
        let success=unsafe{GetFileInformationByHandle(h,&mut info)};
        let result=if success==0{Err(io::Error::last_os_error())}else{Ok(info)};
        unsafe{CloseHandle(h);}result
    }
    pub fn identity(path:&Path)->io::Result<(u64,u64)>{let info=handle_information(path)?;if info.attrs&0x400!=0{return Err(super::super::unsupported("reparse point identity not eligible for undo"));}Ok((info.volume as u64,((info.index_hi as u64)<<32)|info.index_lo as u64))}
    pub fn verify_cross_volume_eligible(root:&Path,observer:&mut dyn super::super::CopyObserver)->io::Result<()>{
        let mut pending=vec![root.to_owned()];while let Some(path)=pending.pop(){super::super::check_cancel(observer)?;let info=handle_information(&path)?;
            if info.attrs&(0x400|0x4000|0x1000)!=0{return Err(super::super::unsupported("cross-volume move of reparse, encrypted or offline data is not certified; source retained"));}
            if info.attrs&0x10!=0{streams(&path)?;for child in std::fs::read_dir(&path)?{pending.push(child?.path());}}
            else if info.links>1{return Err(super::super::unsupported("cross-volume hard-link topology is not certified; source retained"));}
        }Ok(())
    }
    struct Pidl(Raw);
    impl Drop for Pidl{fn drop(&mut self){if !self.0.is_null(){unsafe{CoTaskMemFree(self.0);}}}}
    fn parse_pidl(path:&Path)->io::Result<Pidl>{let mut p=ptr::null_mut();let w=wide(shell_path(path).as_os_str());hr(unsafe{SHParseDisplayName(w.as_ptr(),ptr::null_mut(),&mut p,0,ptr::null_mut())})?;if p.is_null(){Err(io::Error::other("null Shell PIDL"))}else{Ok(Pidl(p))}}
    struct Ole;
    impl Ole{fn init()->io::Result<Self>{hr(unsafe{OleInitialize(ptr::null_mut())})?;Ok(Self)}}
    impl Drop for Ole{fn drop(&mut self){unsafe{OleUninitialize();}}}
    // Reference-counted synchronous IDropSource.
    #[repr(C)]
    struct CopyDropSource{vt:*const DropSourceVtable,refs:std::sync::atomic::AtomicU32}
    #[repr(C)]
    struct DropSourceVtable{
        query:unsafe extern "system" fn(*mut CopyDropSource,*const Guid,*mut Raw)->i32,
        add:unsafe extern "system" fn(*mut CopyDropSource)->u32,
        release:unsafe extern "system" fn(*mut CopyDropSource)->u32,
        continue_drag:unsafe extern "system" fn(*mut CopyDropSource,i32,u32)->i32,
        feedback:unsafe extern "system" fn(*mut CopyDropSource,u32)->i32,
    }
    unsafe extern "system" fn drop_query(this:*mut CopyDropSource,iid:*const Guid,out:*mut Raw)->i32{
        if iid.is_null()||out.is_null(){return 0x80004003u32 as i32;}
        unsafe{*out=ptr::null_mut();}
        let unknown=guid(0,0,0,[0xc0,0,0,0,0,0,0,0x46]);
        let source=guid(0x00000121,0,0,[0xc0,0,0,0,0,0,0,0x46]);
        if unsafe{*iid}!=unknown&&unsafe{*iid}!=source{return 0x80004002u32 as i32;}
        unsafe{*out=this.cast();drop_add(this);}0
    }
    unsafe extern "system" fn drop_add(this:*mut CopyDropSource)->u32{unsafe{(*this).refs.fetch_add(1,std::sync::atomic::Ordering::Relaxed)+1}}
    unsafe extern "system" fn drop_release(this:*mut CopyDropSource)->u32{
        let n=unsafe{(*this).refs.fetch_sub(1,std::sync::atomic::Ordering::AcqRel)-1};
        if n==0{unsafe{drop(Box::from_raw(this));}}n
    }
    unsafe extern "system" fn drop_continue(_: *mut CopyDropSource,escape:i32,keys:u32)->i32{
        if escape!=0||keys&2!=0{0x00040101}else if keys&1==0{0x00040100}else{0}
    }
    unsafe extern "system" fn drop_feedback(_: *mut CopyDropSource,_:u32)->i32{0x00040102}
    static COPY_SOURCE:DropSourceVtable=DropSourceVtable{query:drop_query,add:drop_add,release:drop_release,continue_drag:drop_continue,feedback:drop_feedback};
    /// Native Shell data object. Copy-only drag-out: never delegate source deletion.
    pub fn drag_copy(_hwnd:isize,paths:&[PathBuf])->io::Result<bool>{
        if paths.is_empty()||paths.len()>100_000{return Err(super::super::invalid("invalid drag selection"));}
        let parent=super::super::parent_of(&paths[0])?.canonicalize()?;
        for p in paths{if super::super::parent_of(p)?.canonicalize()?!=parent{return Err(super::super::invalid("drag requires one real parent"));}}
        let _ole=Ole::init()?;let folder=parse_pidl(&parent)?;
        let children=paths.iter().map(|p|parse_pidl(p)).collect::<io::Result<Vec<_>>>()?;
        let relative=children.iter().map(|p|unsafe{ILFindLastID(p.0)}).collect::<Vec<_>>();
        if relative.iter().any(|p|p.is_null()){return Err(io::Error::other("invalid child PIDL"));}
        let iid=guid(0x0000010e,0,0,[0xc0,0,0,0,0,0,0,0x46]);
        let mut obj=ptr::null_mut();hr(unsafe{SHCreateDataObject(folder.0,relative.len() as u32,relative.as_ptr(),ptr::null_mut(),&iid,&mut obj)})?;
        if obj.is_null(){return Err(io::Error::other("null Shell data object"));}
        let obj=Obj(obj);
        let source=Box::into_raw(Box::new(CopyDropSource{vt:&COPY_SOURCE,refs:std::sync::atomic::AtomicU32::new(1)}));
        let mut effect=0;
        let result=unsafe{DoDragDrop(obj.0,source.cast(),1,&mut effect)};
        unsafe{drop_release(source);}
        hr(result)?;Ok(result==0x00040100&&effect==1)
    }
    pub fn open_with(hwnd:isize,path:&Path)->io::Result<()>{
        let _com=Com::init()?;
        let p=wide(shell_path(&path.canonicalize()?).as_os_str());
        let info=OpenAsInfo{file:p.as_ptr(),class:ptr::null(),flags:4};
        hr(unsafe{SHOpenWithDialog(hwnd,&info)})
    }
    pub fn volumes()->io::Result<Vec<Volume>>{
        let mask=unsafe{GetLogicalDrives()};if mask==0{return Err(io::Error::last_os_error());}
        Ok((0..26).filter(|i|mask&(1<<i)!=0).map(|i| {
            let root=format!("{}:\\",(b'A'+i as u8) as char);
            // Avoid querying capacity on network/removable drives in the startup path.
            let w=wide(OsStr::new(&root));let mut available=0;let mut total=0;
            let success=unsafe{GetDriveTypeW(w.as_ptr())==3 && GetDiskFreeSpaceExW(w.as_ptr(),&mut available,&mut total,ptr::null_mut())!=0};
            Volume{root:PathBuf::from(root),free:success.then_some(available),total:success.then_some(total)}
        }).collect())
    }
    pub fn locations()->Vec<Location>{
        let folders=[
            ("Home",guid(0x5e6c858f,0x0e22,0x4760,[0x9a,0xfe,0xea,0x33,0x17,0xb6,0x71,0x73])),
            ("Desktop",guid(0xb4bfcc3a,0xdb2c,0x424c,[0xb0,0x29,0x7f,0xe9,0x9a,0x87,0xc6,0x41])),
            ("Downloads",guid(0x374de290,0x123f,0x4565,[0x91,0x64,0x39,0xc4,0x92,0x5e,0x46,0x7b])),
            ("Documents",guid(0xfdd39ad0,0x238f,0x46af,[0xad,0xb4,0x6c,0x85,0x48,0x03,0x69,0xc7])),
            ("Pictures",guid(0x33e28130,0x4e1e,0x4676,[0x83,0x5a,0x98,0x39,0x5c,0x3b,0xc3,0xbb])),
            ("Videos",guid(0x18989b1d,0x99b5,0x455b,[0x84,0x1c,0xab,0x7c,0x74,0xe4,0xdd,0xfc])),
        ];
        folders.into_iter().filter_map(|(label,id)|unsafe{
            let mut p=ptr::null_mut();let result=SHGetKnownFolderPath(&id,0x4000,ptr::null_mut(),&mut p);
            if p.is_null(){return None;} let mut n=0;while *p.add(n)!=0{n+=1;}
            let path=PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(p,n)));CoTaskMemFree(p.cast());
            (result>=0).then_some(Location{label,path})
        }).collect()
    }
    struct Clip;
    impl Clip{fn open(hwnd:isize)->io::Result<Self>{
        // Another desktop application may own the clipboard for a few milliseconds.
        // Never clear or modify it until the OS has actually granted the lock.
        for attempt in 0..8{
            if unsafe{OpenClipboard(hwnd)}!=0{return Ok(Self);}
            let error=io::Error::last_os_error();
            if error.raw_os_error()!=Some(5)||attempt==7{return Err(error);}
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        unreachable!()
    }}
    impl Drop for Clip{fn drop(&mut self){unsafe{CloseClipboard();}}}
    struct Mem(Raw);
    impl Drop for Mem{fn drop(&mut self){if !self.0.is_null(){unsafe{GlobalFree(self.0);}}}}
    fn buffer(bytes:&[u8])->io::Result<Mem>{
        let h=unsafe{GlobalAlloc(2,bytes.len())};if h.is_null(){return Err(io::Error::last_os_error());}
        let m=Mem(h);let p=unsafe{GlobalLock(h)};if p.is_null(){return Err(io::Error::last_os_error());}
        unsafe{ptr::copy_nonoverlapping(bytes.as_ptr(),p.cast(),bytes.len());GlobalUnlock(h);}
        Ok(m)
    }
    fn set(format:u32,mut mem:Mem)->io::Result<()>{if unsafe{SetClipboardData(format,mem.0)}.is_null(){Err(io::Error::last_os_error())}else{mem.0=ptr::null_mut();Ok(())}}
    fn effect_format()->io::Result<u32>{let w=wide(OsStr::new("Preferred DropEffect"));let n=unsafe{RegisterClipboardFormatW(w.as_ptr())};if n==0{Err(io::Error::last_os_error())}else{Ok(n)}}
    pub fn write_clipboard(hwnd:isize,paths:&[PathBuf],cut:bool)->io::Result<()>{write_clipboard_inner(hwnd,paths,cut,None).map(|_|())}
    pub fn write_clipboard_if_current(hwnd:isize,paths:&[PathBuf],cut:bool,sequence:u32)->io::Result<bool>{write_clipboard_inner(hwnd,paths,cut,Some(sequence))}
    fn write_clipboard_inner(hwnd:isize,paths:&[PathBuf],cut:bool,sequence:Option<u32>)->io::Result<bool>{
        if paths.is_empty(){return Err(super::super::invalid("empty clipboard"));}
        // DROPFILES header: pFiles=20, POINT=(0,0), fNC=0, fWide=1.
        let mut data=vec![0u8;20];data[0]=20;data[16]=1;
        for p in paths{let (p,_)=super::super::source(p)?;let p=shell_path(&p);for c in wide(p.as_os_str()){data.extend_from_slice(&c.to_le_bytes());}}
        data.extend_from_slice(&[0,0]);
        let files=buffer(&data)?;let mode=buffer(&(if cut{2u32}else{1u32}).to_le_bytes())?;let fmt=effect_format()?;
        let _clip=Clip::open(hwnd)?;if sequence.is_some_and(|n|clipboard_sequence()!=n){return Ok(false);}if unsafe{EmptyClipboard()}==0{return Err(io::Error::last_os_error());}
        // Put the preferred effect first: on partial failure there is no file list.
        set(fmt,mode)?;set(15,files)?;Ok(true)
    }
    pub fn write_text(hwnd:isize,text:&OsStr)->io::Result<()>{
        let bytes=wide(text).iter().flat_map(|c|c.to_le_bytes()).collect::<Vec<_>>();let m=buffer(&bytes)?;
        let _clip=Clip::open(hwnd)?;if unsafe{EmptyClipboard()}==0{return Err(io::Error::last_os_error());}set(13,m)
    }
    /// Reads a CF_HDROP handle owned by the caller/clipboard. Never frees it.
    pub fn drop_paths(handle:isize)->io::Result<Vec<PathBuf>>{
        let h=handle as Raw;if h.is_null(){return Err(super::super::invalid("null drop handle"));}
        let count=unsafe{DragQueryFileW(h,u32::MAX,ptr::null_mut(),0)};
        if count>100_000{return Err(super::super::invalid("file drop too large"));}
        let mut paths=Vec::with_capacity(count as usize);
        for i in 0..count {let n=unsafe{DragQueryFileW(h,i,ptr::null_mut(),0)};if n==0||n>32768{return Err(super::super::invalid("invalid drop path"));}
            let mut w=vec![0u16;n as usize+1];let got=unsafe{DragQueryFileW(h,i,w.as_mut_ptr(),n+1)};if got!=n{return Err(io::Error::other("drop path changed"));}
            paths.push(PathBuf::from(OsString::from_wide(&w[..n as usize])));
        }Ok(paths)
    }
    pub fn clipboard_sequence()->u32{unsafe{GetClipboardSequenceNumber()}}
    pub fn clear_clipboard_if_current(hwnd:isize,sequence:u32)->io::Result<bool>{
        let _clip=Clip::open(hwnd)?;
        if clipboard_sequence()!=sequence{return Ok(false);}
        if unsafe{EmptyClipboard()}==0{return Err(io::Error::last_os_error());}Ok(true)
    }
    pub fn read_clipboard(hwnd:isize)->io::Result<(Vec<PathBuf>,bool)>{
        let _clip=Clip::open(hwnd)?;let h=unsafe{GetClipboardData(15)};
        if h.is_null(){return Err(super::super::unsupported("clipboard has no file list"));}
        let paths=drop_paths(h as isize)?;
        let mode=unsafe{GetClipboardData(effect_format()?)};
        let cut=if mode.is_null()||unsafe{GlobalSize(mode)}<4{false}else{let p=unsafe{GlobalLock(mode)};if p.is_null(){false}else{let v=unsafe{ptr::read_unaligned(p.cast::<u32>())};unsafe{GlobalUnlock(mode);} v==2}};
        Ok((paths,cut))
    }
}
#[cfg(windows)]
pub use win::*;
#[cfg(not(windows))]
pub fn recycle(_: &Path)->io::Result<()>{Err(super::unsupported("system recycle adapter is Windows-only"))}
#[cfg(not(windows))]
pub fn volumes()->io::Result<Vec<Volume>>{Ok(vec![Volume{root:PathBuf::from("/"),free:None,total:None}])}
#[cfg(not(windows))]
pub fn locations()->Vec<Location>{let mut out=Vec::new();if let Some(home)=std::env::var_os("HOME"){let home=PathBuf::from(home);out.push(Location{label:"Home",path:home.clone()});for label in ["Desktop","Downloads","Documents","Pictures","Videos"]{let p=home.join(label);if p.is_dir(){out.push(Location{label,path:p});}}}out}

#[cfg(unix)]
pub fn identity(path:&Path)->io::Result<(u64,u64)>{use std::os::unix::fs::MetadataExt;let m=std::fs::symlink_metadata(path)?;if m.file_type().is_symlink(){return Err(super::unsupported("symlink identity not eligible"));}Ok((m.dev(),m.ino()))}
#[cfg(not(any(windows,unix)))]
pub fn identity(_: &Path)->io::Result<(u64,u64)>{Err(super::unsupported("identity unavailable"))}
