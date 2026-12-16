//! Bounded, asynchronous local-image thumbnails and basic Quick Look.
//! Shell image providers are called only for explicitly supported local image types.
use std::{ffi::{OsStr,c_void},io,path::{Path,PathBuf},os::windows::ffi::OsStrExt,ptr,collections::VecDeque,sync::{Arc,Mutex,Condvar,atomic::{AtomicBool,AtomicU64,Ordering},mpsc::{self,Receiver}}};
type H=isize;type Raw=*mut c_void;
#[repr(C)]struct Guid{a:u32,b:u16,c:u16,d:[u8;8]}
const IMAGE_FACTORY:Guid=Guid{a:0xbcc18b79,b:0xba16,c:0x442f,d:[0x80,0xc4,0x8a,0x59,0xc3,0x0c,0x46,0x3b]};
#[repr(C)]struct Size{cx:i32,cy:i32}
#[link(name="ole32")]extern "system"{fn CoInitializeEx(r:Raw,mode:u32)->i32;fn CoUninitialize();}
#[link(name="shell32")]extern "system"{fn SHCreateItemFromParsingName(path:*const u16,ctx:Raw,iid:*const Guid,obj:*mut Raw)->i32;}
#[link(name="gdi32")]extern "system"{fn DeleteObject(h:H)->i32;}
#[link(name="kernel32")]extern "system"{fn GetDriveTypeW(root:*const u16)->u32;}
pub struct Bitmap(pub H);
impl Drop for Bitmap{fn drop(&mut self){if self.0!=0{unsafe{DeleteObject(self.0);}}}}
pub fn local_image(path:&Path)->bool{
    let p=file_studio::platform::shell_path(path);
    let w:Vec<u16>=p.as_os_str().encode_wide().collect();
    if w.len()<3||w[1]!=58||w[2]!=92{return false;}
    let root=[w[0],58,92,0];
    if unsafe{GetDriveTypeW(root.as_ptr())}!=3{return false;}
    matches!(p.extension().and_then(OsStr::to_str).map(str::to_ascii_lowercase).as_deref(),Some("png"|"jpg"|"jpeg"|"bmp"|"gif"|"tif"|"tiff"|"webp"))
}
fn image(path:&Path,width:i32,height:i32,square:bool)->io::Result<Bitmap>{
    if !local_image(path){return Err(io::Error::other("local image preview only"));}
    let e=file_studio::properties(path)?;
    if e.kind!=file_studio::Kind::File||e.size.unwrap_or(u64::MAX)>128*1024*1024{return Err(io::Error::other("image preview size or type unsupported"));}
    let path=file_studio::platform::shell_path(path);let w:Vec<u16>=path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut object=ptr::null_mut();
    let hr=unsafe{SHCreateItemFromParsingName(w.as_ptr(),ptr::null_mut(),&IMAGE_FACTORY,&mut object)};
    if hr<0||object.is_null(){return Err(io::Error::other(format!("image factory unavailable (0x{:08x})",hr as u32)));}
    let mut bitmap=0;
    let hr=unsafe{
        let v=*(object as *const *const usize);
        let get:extern "system" fn(Raw,Size,u32,*mut H)->i32=std::mem::transmute(*v.add(3));
        let release:extern "system" fn(Raw)->u32=std::mem::transmute(*v.add(2));
        let hr=get(object,Size{cx:width,cy:height},8|if square{0x20}else{0},&mut bitmap);
        release(object);hr
    };
    if hr<0||bitmap==0{if bitmap!=0{drop(Bitmap(bitmap));}Err(io::Error::other(format!("thumbnail unavailable (0x{:08x})",hr as u32)))}else{Ok(Bitmap(bitmap))}
}
#[derive(Clone)]pub struct Request{pub path:PathBuf,pub thumbnail:bool,pub width:i32,pub height:i32}
pub struct ResultImage{pub generation:u64,pub request:Request,pub bitmap:io::Result<Bitmap>}
pub struct Worker{queue:Arc<(Mutex<VecDeque<(u64,Request)>>,Condvar)>,latest:Arc<AtomicU64>,stop:Arc<AtomicBool>,pub rx:Receiver<ResultImage>}
impl Worker{
    pub fn new()->Self{
        let queue:Arc<(Mutex<VecDeque<(u64,Request)>>,Condvar)>=Arc::new((Mutex::new(VecDeque::new()),Condvar::new()));
        let latest=Arc::new(AtomicU64::new(0));let stop=Arc::new(AtomicBool::new(false));
        let q=queue.clone();let l=latest.clone();let s=stop.clone();let (tx,rx)=mpsc::channel();
        std::thread::spawn(move||{
            let initialized=unsafe{CoInitializeEx(ptr::null_mut(),2)}>=0;
            loop{
                let (generation,req)={let (m,c)=&*q;let mut guard=m.lock().unwrap();while guard.is_empty()&&!s.load(Ordering::Acquire){guard=c.wait(guard).unwrap();}if s.load(Ordering::Acquire){break;}guard.pop_front().unwrap()};
                if l.load(Ordering::Acquire)!=generation{continue;}
                let bitmap=if initialized{image(&req.path,req.width,req.height,req.thumbnail)}else{Err(io::Error::other("COM unavailable"))};
                if generation==l.load(Ordering::Acquire)&&tx.send(ResultImage{generation,request:req,bitmap}).is_err(){break;}
            }
            if initialized{unsafe{CoUninitialize();}}
        });Self{queue,latest,stop,rx}
    }
    pub fn request(&self,requests:Vec<Request>)->u64{
        let gen=self.latest.fetch_add(1,Ordering::AcqRel)+1;
        let (m,c)=&*self.queue;let mut q=m.lock().unwrap();q.clear();q.extend(requests.into_iter().take(64).map(|r|(gen,r)));c.notify_one();gen
    }
}
impl Drop for Worker{fn drop(&mut self){self.stop.store(true,Ordering::Release);let (m,c)=&*self.queue;let _guard=m.lock().unwrap();c.notify_all();}}
pub fn text_preview(path:&Path)->Option<String>{
    use std::io::Read;
    let ext=path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(ext.as_str(),"txt"|"md"|"csv"|"json"|"rs"|"js"|"ts"|"html"|"css"|"log"|"xml"|"toml"|"yml"|"yaml"|"ini"){return None;}
    let mut bytes=Vec::new();std::fs::File::open(path).ok()?.take(16*1024).read_to_end(&mut bytes).ok()?;
    if bytes.contains(&0){return None;}
    let text=String::from_utf8_lossy(&bytes).into_owned();Some(text.chars().take(6000).collect())
}
