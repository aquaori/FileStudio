//! Capture the real HWND into a BMP using Win32 PrintWindow. No mock renderer.
use std::{io::{self,Write},path::Path,ptr};
type H=isize;
#[repr(C)]struct Rect{left:i32,top:i32,right:i32,bottom:i32}
#[repr(C)]struct BitmapInfo{size:u32,width:i32,height:i32,planes:u16,bits:u16,compression:u32,image_size:u32,x:i32,y:i32,used:u32,important:u32}
#[link(name="user32")]extern "system"{
    fn GetWindowRect(hwnd:H,r:*mut Rect)->i32;
    fn GetDC(hwnd:H)->H;fn ReleaseDC(hwnd:H,dc:H)->i32;
    fn PrintWindow(hwnd:H,dc:H,flags:u32)->i32;
    fn RedrawWindow(hwnd:H,rect:*const Rect,region:H,flags:u32)->i32;
}
#[link(name="gdi32")]extern "system"{
    fn CreateCompatibleDC(dc:H)->H;fn DeleteDC(dc:H)->i32;
    fn CreateDIBSection(dc:H,info:*const BitmapInfo,usage:u32,data:*mut *mut std::ffi::c_void,section:H,offset:u32)->H;
    fn SelectObject(dc:H,obj:H)->H;fn DeleteObject(obj:H)->i32;fn GdiFlush()->i32;
}
pub fn capture(hwnd:H,path:&Path)->io::Result<()>{
    let mut r=Rect{left:0,top:0,right:0,bottom:0};
    if unsafe{GetWindowRect(hwnd,&mut r)}==0{return Err(io::Error::last_os_error());}
    let (w,h)=(r.right-r.left,r.bottom-r.top);
    if !(200..=4096).contains(&w)||!(150..=4096).contains(&h){return Err(io::Error::other("invalid capture dimensions"));}
    let size=(w as usize)*(h as usize)*4;
    let info=BitmapInfo{size:40,width:w,height:-h,planes:1,bits:32,compression:0,image_size:size as u32,x:0,y:0,used:0,important:0};
    unsafe{
        let dc=GetDC(hwnd);if dc==0{return Err(io::Error::last_os_error());}
        let mem=CreateCompatibleDC(dc);ReleaseDC(hwnd,dc);if mem==0{return Err(io::Error::last_os_error());}
        let mut data=ptr::null_mut();let bmp=CreateDIBSection(mem,&info,0,&mut data,0,0);
        if bmp==0||data.is_null(){DeleteDC(mem);return Err(io::Error::last_os_error());}
        let old=SelectObject(mem,bmp);
        RedrawWindow(hwnd,ptr::null(),0,0x0001|0x0100|0x0080|0x0400);
        let ok=PrintWindow(hwnd,mem,2);
        GdiFlush();
        let result=(||{
            if ok==0{return Err(io::Error::last_os_error());}
            let pixels=std::slice::from_raw_parts(data.cast::<u8>(),size);
            // Reject black/unpainted frames; screenshots should show actual controls.
            let distinct=pixels.chunks_exact(4).step_by(31).map(|p|[p[0],p[1],p[2]]).collect::<std::collections::HashSet<_>>();
            if distinct.len()<12{return Err(io::Error::other("capture has too little visual content"));}
            let mut f=std::fs::File::create(path)?;f.write_all(b"BM")?;
            f.write_all(&(54+size as u32).to_le_bytes())?;f.write_all(&[0;4])?;f.write_all(&54u32.to_le_bytes())?;
            f.write_all(&40u32.to_le_bytes())?;f.write_all(&w.to_le_bytes())?;f.write_all(&(-h).to_le_bytes())?;
            f.write_all(&1u16.to_le_bytes())?;f.write_all(&32u16.to_le_bytes())?;
            f.write_all(&0u32.to_le_bytes())?;f.write_all(&(size as u32).to_le_bytes())?;f.write_all(&[0;16])?;
            f.write_all(pixels)?;f.sync_all()
        })();
        SelectObject(mem,old);DeleteObject(bmp);DeleteDC(mem);result
    }
}
