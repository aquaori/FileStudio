//! Native UI styling and bounded generic file icons.
use std::{cell::RefCell,collections::HashMap,ffi::{OsStr,OsString,c_void},os::windows::ffi::OsStrExt,ptr};
use file_studio::{Entry,Kind};
type H=isize;
#[repr(C)]pub struct Rect{pub left:i32,pub top:i32,pub right:i32,pub bottom:i32}
#[repr(C)]struct FileInfo{icon:H,index:i32,attrs:u32,display:[u16;260],kind:[u16;80]}
#[repr(C)]pub struct DrawItem{pub ctl_type:u32,pub id:u32,pub item:u32,pub action:u32,pub state:u32,pub hwnd:H,pub dc:H,pub rect:Rect,pub data:usize}
#[repr(C)]struct HighContrast{size:u32,flags:u32,scheme:*mut u16}
#[link(name="user32")]extern "system"{
    fn DrawTextW(dc:H,s:*const u16,len:i32,r:*mut Rect,flags:u32)->i32;
    fn FillRect(dc:H,r:*const Rect,b:H)->i32;fn DrawFocusRect(dc:H,r:*const Rect)->i32;
    fn GetSysColor(i:i32)->u32;fn GetWindowTextLengthW(h:H)->i32;fn GetWindowTextW(h:H,p:*mut u16,n:i32)->i32;
    fn SendMessageW(h:H,m:u32,w:usize,l:isize)->isize;fn DestroyIcon(icon:H)->i32;
    fn SystemParametersInfoW(a:u32,b:u32,c:*mut c_void,d:u32)->i32;
}
#[link(name="gdi32")]extern "system"{
    fn CreateFontW(h:i32,w:i32,e:i32,o:i32,weight:i32,italic:u32,under:u32,strike:u32,charset:u32,precision:u32,clip:u32,quality:u32,pitch:u32,face:*const u16)->H;
    fn CreateSolidBrush(color:u32)->H;fn CreatePen(style:i32,width:i32,color:u32)->H;fn DeleteObject(h:H)->i32;
    fn SelectObject(dc:H,obj:H)->H;fn RoundRect(dc:H,l:i32,t:i32,r:i32,b:i32,ew:i32,eh:i32)->i32;
    fn SetTextColor(dc:H,color:u32)->u32;fn SetBkMode(dc:H,mode:i32)->i32;fn GetStockObject(n:i32)->H;
    fn GetObjectW(h:H,n:i32,data:*mut c_void)->i32;
}
#[link(name="shell32")]extern "system"{fn SHGetFileInfoW(path:*const u16,attrs:u32,info:*mut FileInfo,size:u32,flags:u32)->usize;}
#[link(name="comctl32")]extern "system"{
    fn ImageList_Create(cx:i32,cy:i32,flags:u32,initial:i32,grow:i32)->H;
    fn ImageList_ReplaceIcon(h:H,i:i32,icon:H)->i32;
    fn ImageList_Add(h:H,bitmap:H,mask:H)->i32;
    fn ImageList_Replace(h:H,i:i32,bitmap:H,mask:H)->i32;
    fn ImageList_Draw(h:H,i:i32,dc:H,x:i32,y:i32,style:u32)->i32;
}
#[link(name="uxtheme")]extern "system"{fn SetWindowTheme(h:H,app:*const u16,id:*const u16)->i32;}
fn w(s:&str)->Vec<u16>{s.encode_utf16().chain(Some(0)).collect()}
fn rgb(r:u8,g:u8,b:u8)->u32{r as u32|((g as u32)<<8)|((b as u32)<<16)}
thread_local!{
    static FONT:H=unsafe{CreateFontW(-16,0,0,0,400,0,0,0,1,0,0,5,0,w("Segoe UI").as_ptr())};
    static SMALL:H=unsafe{ImageList_Create(24,28,0x21,16,16)};
    static LARGE:H=unsafe{ImageList_Create(64,64,0x21,16,16)};
    static ICONS:RefCell<HashMap<(String,bool),i32>>=RefCell::new(HashMap::new());
    static THUMBS:RefCell<(HashMap<std::path::PathBuf,i32>,std::collections::VecDeque<std::path::PathBuf>)>=RefCell::new((HashMap::new(),std::collections::VecDeque::new()));
}
pub fn font()->H{FONT.with(|h|*h)}
pub fn high_contrast()->bool{unsafe{let mut h=HighContrast{size:std::mem::size_of::<HighContrast>() as u32,flags:0,scheme:ptr::null_mut()};SystemParametersInfoW(0x42,h.size,(&mut h as *mut HighContrast).cast(),0)!=0&&h.flags&1!=0}}
pub fn apply_list(list:H){
    unsafe{SendMessageW(list,0x1003,1,SMALL.with(|h|*h));SendMessageW(list,0x1003,0,LARGE.with(|h|*h));SetWindowTheme(list,w("Explorer").as_ptr(),ptr::null());}
}
pub fn has_thumbnail(path:&std::path::Path)->bool{THUMBS.with(|c|c.borrow().0.contains_key(path))}
pub fn install_thumbnail(path:std::path::PathBuf,bitmap:H)->bool{
    #[repr(C)]struct BitmapInfo{kind:i32,width:i32,height:i32,width_bytes:i32,planes:u16,bits:u16,data:*mut c_void}
    let mut info:BitmapInfo=unsafe{std::mem::zeroed()};
    if unsafe{GetObjectW(bitmap,std::mem::size_of::<BitmapInfo>() as i32,(&mut info as *mut BitmapInfo).cast())}==0||info.width!=64||info.height!=64{return false;}
    THUMBS.with(|c|{let mut c=c.borrow_mut();if c.0.contains_key(&path){return true;}let h=LARGE.with(|h|*h);
        let index=if c.1.len()>=96{let old=c.1.pop_front().unwrap();let index=c.0.remove(&old).unwrap_or(-1);if index>=0&&unsafe{ImageList_Replace(h,index,bitmap,0)}!=0{index}else{return false;}}
        else{unsafe{ImageList_Add(h,bitmap,0)}};
        if index<0{return false;}c.0.insert(path.clone(),index);c.1.push_back(path);true})
}
pub fn icon(entry:&Entry,large:bool)->i32{
    if large{if let Some(i)=THUMBS.with(|c|c.borrow().0.get(&entry.path).copied()){return i;}}
    let (key,attrs)=if entry.kind==Kind::Directory{("folder".to_string(),0x10)}else{(format!(".{}",entry.path.extension().and_then(OsStr::to_str).unwrap_or("file").to_ascii_lowercase()),0x80)};
    ICONS.with(|c|{
        let mut c=c.borrow_mut();if let Some(i)=c.get(&(key.clone(),large)){return *i;}
        let lookup=if attrs==0x10{"folder".to_string()}else{format!("file{key}")};
        let mut info:FileInfo=unsafe{std::mem::zeroed()};let result=unsafe{SHGetFileInfoW(w(&lookup).as_ptr(),attrs,&mut info,std::mem::size_of::<FileInfo>() as u32,0x100|0x10|if large{0}else{1})};
        if result==0||info.icon==0{return -1;}
        let i=unsafe{ImageList_ReplaceIcon(if large{LARGE.with(|h|*h)}else{SMALL.with(|h|*h)},-1,info.icon)};
        unsafe{DestroyIcon(info.icon);}if i>=0{c.insert((key,large),i);}i
    })
}
fn get_label(hwnd:H)->Vec<u16>{unsafe{let n=GetWindowTextLengthW(hwnd).max(0);let mut b=vec![0;n as usize+1];let n=GetWindowTextW(hwnd,b.as_mut_ptr(),n+1).max(0);b.truncate(n as usize);b}}
fn list_label(hwnd:H,index:u32)->Vec<u16>{unsafe{let n=SendMessageW(hwnd,0x18a,index as usize,0);if n<0{return Vec::new();}let mut b=vec![0;n as usize+1];let n=SendMessageW(hwnd,0x189,index as usize,b.as_mut_ptr() as isize);if n<0{return Vec::new();}b.truncate(n as usize);b}}
fn fill(dc:H,rect:&Rect,color:u32){unsafe{let b=CreateSolidBrush(color);FillRect(dc,rect,b);DeleteObject(b);}}
fn round(dc:H,rect:&Rect,color:u32,border:u32){unsafe{let b=CreateSolidBrush(color);let p=CreatePen(0,1,border);let ob=SelectObject(dc,b);let op=SelectObject(dc,p);RoundRect(dc,rect.left,rect.top,rect.right,rect.bottom,10,10);SelectObject(dc,op);SelectObject(dc,ob);DeleteObject(p);DeleteObject(b);}}
pub fn draw(item:&DrawItem)->bool{
    let hc=high_contrast();
    let (background,ink,muted,border,selected,accent)=if hc{unsafe{(GetSysColor(5),GetSysColor(8),GetSysColor(17),GetSysColor(8),GetSysColor(13),GetSysColor(14))}}else{(rgb(255,255,255),rgb(36,46,60),rgb(116,126,140),rgb(224,230,237),rgb(230,240,253),rgb(42,105,187))};
    let r=&item.rect;
    unsafe{SetBkMode(item.dc,1);SelectObject(item.dc,font());}
    match item.ctl_type{
        4=>{
            let primary=matches!(item.id,159|161);
            let pressed=item.state&1!=0;let disabled=item.state&4!=0;
            fill(item.dc,r,background);
            let color=if pressed{selected}else if primary&&!hc{rgb(51,112,194)}else{background};
            let text=if disabled{muted}else if primary&&!hc{rgb(255,255,255)}else if pressed{accent}else{ink};
            let rect=Rect{left:r.left+1,top:r.top+1,right:r.right-1,bottom:r.bottom-1};
            round(item.dc,&rect,color,if primary&&!hc{color}else{border});
            let mut rect=Rect{left:r.left+4,top:r.top,right:r.right-4,bottom:r.bottom};let title=get_label(item.hwnd);
            unsafe{SetTextColor(item.dc,text);DrawTextW(item.dc,title.as_ptr(),title.len() as i32,&mut rect,0x1|4|0x20|0x8000);if item.state&0x10!=0{DrawFocusRect(item.dc,&rect);}}true
        }
        2=>{
            if item.item==u32::MAX{return true;}
            let active=item.state&1!=0;
            fill(item.dc,r,if hc{background}else{rgb(246,248,251)});
            if active{round(item.dc,&Rect{left:r.left+4,top:r.top+2,right:r.right-4,bottom:r.bottom-2},selected,selected);}
            let label=list_label(item.hwnd,item.item);let label_string=String::from_utf16_lossy(&label);
            let e=Entry{path:std::path::PathBuf::from("folder"),name:OsString::from("folder"),kind:Kind::Directory,size:None,modified:None,readonly:false,hidden:false};
            let i=icon(&e,false);
            if i>=0{unsafe{ImageList_Draw(SMALL.with(|h|*h),i,item.dc,r.left+9,r.top+2,1);}}
            let mut text_rect=Rect{left:r.left+40,top:r.top,right:r.right-8,bottom:r.bottom};
            let b=label_string.encode_utf16().collect::<Vec<_>>();
            unsafe{SetTextColor(item.dc,if active&&hc{accent}else{ink});DrawTextW(item.dc,b.as_ptr(),b.len() as i32,&mut text_rect,4|0x20|0x8000);if item.state&0x10!=0{DrawFocusRect(item.dc,&text_rect);}}true
        }
        _=>false
    }
}
pub fn white_brush()->H{unsafe{GetStockObject(0)}}
