#![cfg_attr(windows, windows_subsystem="windows")]
#[cfg(not(windows))]
fn main(){eprintln!("The native validation desktop is Windows-only.");}
#[cfg(windows)]
fn main(){std::process::exit(win::run());}
#[cfg(windows)]
mod win{
    use file_studio::{self as core,session::{Tabs,Tab,View},tasks::{Action,Plan,Record,History,Cancel},Entry,Kind,Sort};
    use std::{cell::RefCell,collections::HashMap,ffi::{OsStr,OsString,c_void},io,os::windows::ffi::{OsStrExt,OsStringExt},path::{Path,PathBuf},ptr,rc::Rc,
        sync::{Arc,Mutex,Condvar,atomic::{AtomicBool,AtomicU64,Ordering},mpsc::{self,Sender,Receiver}},time::{Duration,Instant}};
    type H=isize;
    type W=usize;type L=isize;
    const WS_CHILD:u32=0x40000000;const WS_VISIBLE:u32=0x10000000;const WS_TABSTOP:u32=0x00010000;
    const WM_COMMAND:u32=0x111;const WM_NOTIFY:u32=0x4e;const WM_SIZE:u32=5;const WM_CLOSE:u32=0x10;const WM_DESTROY:u32=2;
    const WM_TIMER:u32=0x113;const WM_KEYDOWN:u32=0x100;const WM_DROPFILES:u32=0x233;const WM_CONTEXTMENU:u32=0x7b;
    const LVM:u32=0x1000;const LV_SELECTED:u32=2;const LV_FOCUSED:u32=1;
    const BACK:u16=101;const FORWARD:u16=102;const UP:u16=103;const REFRESH:u16=104;const GO:u16=105;
    const ADDRESS:u16=106;const FILTER:u16=107;const NAME:u16=108;const LOC:u16=109;const LIST:u16=110;const TAB:u16=111;
    const NEWTAB:u16=112;const CLOSETAB:u16=113;const RESTORETAB:u16=114;
    const NEWFILE:u16=120;const NEWDIR:u16=121;const RENAME:u16=122;const COPY:u16=123;const CUT:u16=124;const PASTE:u16=125;
    const DELETE:u16=126;const PERMANENT:u16=127;const OPEN:u16=128;const PROPS:u16=129;const PATHCOPY:u16=130;
    const GROUP:u16=131;const UNDO:u16=132;const HISTORY:u16=133;const HIDDEN:u16=134;const RESTORESEL:u16=135;
    const SORT:u16=136;const VIEW:u16=137;const CANCEL:u16=138;const NEW_WINDOW:u16=139;
    const LIST2:u16=152;const SPLIT:u16=153;const TO_OTHER_COPY:u16=154;const TO_OTHER_MOVE:u16=155;const SWAP_PANES:u16=156;const SPLIT_ORIENTATION:u16=157;const REDO:u16=151;const SETTINGS:u16=140;const SAVE_SESSION:u16=141;const RESTORE_SESSION:u16=142;const CLEAR_SESSION:u16=143;const PIN_TAB:u16=144;const RENAME_TAB:u16=145;const TAB_LEFT:u16=146;const TAB_RIGHT:u16=147;const INVERT:u16=148;const SAME_EXT:u16=149;const OPEN_WITH:u16=150;
    #[repr(C)]struct Point{x:i32,y:i32}
    #[repr(C)]struct Rect{left:i32,top:i32,right:i32,bottom:i32}
    #[repr(C)]struct Msg{hwnd:H,message:u32,wparam:W,lparam:L,time:u32,pt:Point,private:u32}
    #[repr(C)]struct WndClass{style:u32,proc:Option<extern "system" fn(H,u32,W,L)->L>,cls:i32,wnd:i32,instance:H,icon:H,cursor:H,background:H,menu:*const u16,name:*const u16}
    #[repr(C)]struct Init{size:u32,classes:u32}
    #[repr(C)]struct Header{hwnd:H,id:W,code:i32}
    #[repr(C)]struct LvItem{mask:u32,item:i32,sub:i32,state:u32,state_mask:u32,text:*mut u16,text_max:i32,image:i32,param:L,indent:i32,group:i32,columns:u32,col:*mut u32,fmt:*mut i32,group_index:i32}
    #[repr(C)]struct Disp{hdr:Header,item:LvItem}
    #[repr(C)]struct Column{mask:u32,fmt:i32,cx:i32,text:*mut u16,text_max:i32,sub:i32,image:i32,order:i32,min:i32,default:i32,ideal:i32}
    #[repr(C)]struct ListNotify{hdr:Header,item:i32,sub:i32,new_state:u32,old_state:u32,changed:u32,point:Point,param:L}
    #[link(name="user32")]extern "system"{
        fn RegisterClassW(c:*const WndClass)->u16;fn CreateWindowExW(ex:u32,class:*const u16,title:*const u16,style:u32,x:i32,y:i32,w:i32,h:i32,parent:H,menu:H,instance:H,param:*mut c_void)->H;
        fn DefWindowProcW(h:H,m:u32,w:W,l:L)->L;fn ShowWindow(h:H,n:i32)->i32;fn UpdateWindow(h:H)->i32;fn DestroyWindow(h:H)->i32;
        fn GetMessageW(m:*mut Msg,h:H,min:u32,max:u32)->i32;fn TranslateMessage(m:*const Msg)->i32;fn DispatchMessageW(m:*const Msg)->L;fn PostQuitMessage(code:i32);
        fn SendMessageW(h:H,m:u32,w:W,l:L)->L;fn SetWindowTextW(h:H,text:*const u16)->i32;fn GetWindowTextLengthW(h:H)->i32;fn GetWindowTextW(h:H,text:*mut u16,n:i32)->i32;
        fn MoveWindow(h:H,x:i32,y:i32,w:i32,ht:i32,repaint:i32)->i32;fn GetClientRect(h:H,r:*mut Rect)->i32;fn LoadCursorW(h:H,name:*const u16)->H;
        fn SetTimer(h:H,id:W,ms:u32,proc:usize)->W;fn KillTimer(h:H,id:W)->i32;fn GetKeyState(key:i32)->i16;fn SetFocus(h:H)->H;
        fn MessageBoxW(h:H,text:*const u16,title:*const u16,flags:u32)->i32;fn InvalidateRect(h:H,r:*const Rect,erase:i32)->i32;
        fn GetFocus()->H;fn EnableWindow(h:H,on:i32)->i32;fn GetCursorPos(p:*mut Point)->i32;
        fn CreatePopupMenu()->H;fn AppendMenuW(h:H,flags:u32,id:W,text:*const u16)->i32;fn TrackPopupMenu(h:H,flags:u32,x:i32,y:i32,res:i32,owner:H,rect:*const Rect)->i32;fn DestroyMenu(h:H)->i32;
        fn IsWindow(h:H)->i32;fn IsDialogMessageW(h:H,m:*mut Msg)->i32;
        fn SetProcessDPIAware()->i32;
    }
    #[link(name="kernel32")]extern "system"{fn GetModuleHandleW(name:*const u16)->H;}
    #[link(name="gdi32")]extern "system"{fn GetStockObject(n:i32)->H;}
    #[link(name="comctl32")]extern "system"{fn InitCommonControlsEx(i:*const Init)->i32;}
    #[link(name="shell32")]extern "system"{fn DragAcceptFiles(h:H,accept:i32);fn DragFinish(h:H);}
    fn w(s:&OsStr)->Vec<u16>{s.encode_wide().chain(Some(0)).collect()}
    fn ws(s:&str)->Vec<u16>{w(OsStr::new(s))}
    fn send(h:H,m:u32,a:W,b:L)->L{unsafe{SendMessageW(h,m,a,b)}}
    fn set(h:H,s:&OsStr){unsafe{SetWindowTextW(h,w(s).as_ptr());}}
    fn text(h:H)->OsString{unsafe{let n=GetWindowTextLengthW(h).max(0);let mut b=vec![0u16;n as usize+1];let m=GetWindowTextW(h,b.as_mut_ptr(),n+1).max(0);OsString::from_wide(&b[..m as usize])}}
    fn msg(h:H,title:&str,s:&str,flags:u32)->i32{unsafe{MessageBoxW(h,ws(s).as_ptr(),ws(title).as_ptr(),flags)}}
    fn ctrl()->bool{unsafe{GetKeyState(0x11)<0}}
    fn shift()->bool{unsafe{GetKeyState(0x10)<0}}
    fn alt()->bool{unsafe{GetKeyState(0x12)<0}}
    fn child(parent:H,id:u16,class:&str,title:&str,style:u32,ex:u32)->io::Result<H>{
        let h=unsafe{CreateWindowExW(ex,ws(class).as_ptr(),ws(title).as_ptr(),WS_CHILD|WS_VISIBLE|WS_TABSTOP|style,0,0,1,1,parent,id as H,GetModuleHandleW(ptr::null()),ptr::null_mut())};
        if h==0{return Err(io::Error::other(format!("Create child {class}/{title}: {}",io::Error::last_os_error())));}
        send(h,0x30,unsafe{GetStockObject(17)} as W,1);Ok(h)
    }
    fn place(h:H,x:i32,y:i32,w:i32,ht:i32){unsafe{MoveWindow(h,x,y,w.max(1),ht.max(1),1);}}
    #[derive(Clone)]struct Display{entries:Rc<Vec<Entry>>,indices:Vec<usize>}
    impl Default for Display{fn default()->Self{Self{entries:Rc::new(Vec::new()),indices:Vec::new()}}}
    thread_local!{static APP:RefCell<Option<App>>=const{RefCell::new(None)};static DISPLAY:RefCell<HashMap<H,Display>>=RefCell::new(HashMap::new());}
    fn row_at(list:H,i:i32)->Option<Entry>{DISPLAY.with(|d|{let d=d.borrow();let d=d.get(&list)?;d.indices.get(i as usize).map(|&n|d.entries[n].clone())})}
    fn visible_entries(list:H)->Vec<Entry>{DISPLAY.with(|d|d.borrow().get(&list).map(|d|d.indices.iter().map(|&i|d.entries[i].clone()).collect()).unwrap_or_default())}
    fn clear_list(list:H){DISPLAY.with(|d|{d.borrow_mut().remove(&list);});send(list,LVM+47,0,0);}
    fn render_list(list:H,entries:&Rc<Vec<Entry>>,tab:&Tab)->usize{
        let filter=tab.state.filter.to_lowercase();
        let indices=entries.iter().enumerate().filter(|(_,e)|(tab.state.show_hidden||!e.hidden)&&(filter.is_empty()||e.name.to_string_lossy().to_lowercase().contains(&filter))).map(|(i,_)|i).collect::<Vec<_>>();
        let count=indices.len();
        DISPLAY.with(|d|{d.borrow_mut().insert(list,Display{entries:entries.clone(),indices});});
        set_selected(list,-1,0);send(list,LVM+47,count,0);
        DISPLAY.with(|d|{let d=d.borrow();if let Some(d)=d.get(&list){for (i,&n) in d.indices.iter().enumerate(){if tab.selection.current().contains(&d.entries[n].path){set_selected(list,i as i32,LV_SELECTED);}}}});
        if count>0{send(list,LVM+19,tab.state.scroll.min(count-1),0);}
        unsafe{InvalidateRect(list,ptr::null(),1);}
        count
    }
    fn format_size(v:Option<u64>)->String{match v{None=>String::new(),Some(n) if n<1024=>format!("{n} B"),Some(n) if n<1024*1024=>format!("{:.1} KB",n as f64/1024.),Some(n)=>format!("{:.1} MB",n as f64/(1024.*1024.))}}
    fn age(t:Option<std::time::SystemTime>)->String{match t.and_then(|x|x.elapsed().ok()){Some(d) if d.as_secs()<60=>"Just now".into(),Some(d) if d.as_secs()<3600=>format!("{} min ago",d.as_secs()/60),Some(d) if d.as_secs()<86400=>format!("{} hr ago",d.as_secs()/3600),Some(d)=>format!("{} days ago",d.as_secs()/86400),None=>"—".into()}}
    fn selected_indices(list:H)->Vec<i32>{let mut out=Vec::new();let mut i=-1isize;loop{i=send(list,LVM+12,i as W,LV_SELECTED as L);if i<0{break;}out.push(i as i32);}out}
    fn set_selected(list:H,i:i32,state:u32){let mut v:LvItem=unsafe{std::mem::zeroed()};v.state_mask=LV_SELECTED|LV_FOCUSED;v.state=state;send(list,LVM+43,i as W,&v as *const _ as L);}
    fn column(list:H,i:i32,label:&str,width:i32){let mut title=ws(label);let mut c:Column=unsafe{std::mem::zeroed()};c.mask=1|2|4|8;c.cx=width;c.sub=i;c.text=title.as_mut_ptr();send(list,LVM+97,i as W,&c as *const _ as L);}
    #[derive(Clone)]enum Nav{To(PathBuf),Back,Forward,Up,Refresh}
    struct BrowseReq{seq:u64,tab:usize,model:Tab,nav:Nav}
    struct BrowseResult{seq:u64,tab:usize,result:io::Result<(Tab,Vec<Entry>,usize)>}
    struct Browser{pending:Arc<(Mutex<Option<BrowseReq>>,Condvar)>,latest:Arc<AtomicU64>,stop:Arc<AtomicBool>,rx:Receiver<BrowseResult>}
    impl Browser{
        fn new()->Self{
            let pending:Arc<(Mutex<Option<BrowseReq>>,Condvar)>=Arc::new((Mutex::new(None),Condvar::new()));
            let latest=Arc::new(AtomicU64::new(0));let stop=Arc::new(AtomicBool::new(false));let stopping=stop.clone();let p=pending.clone();let l=latest.clone();let (tx,rx)=mpsc::channel();
            std::thread::spawn(move||loop{
                let mut req={let (m,c)=&*p;let mut guard=m.lock().unwrap();while guard.is_none()&&!stopping.load(Ordering::Acquire){guard=c.wait(guard).unwrap();}if stopping.load(Ordering::Acquire){break;}guard.take().unwrap()};
                let result=(||{
                    match req.nav{Nav::To(ref path)=>req.model.change(|n|n.navigate(path))?,Nav::Back=>req.model.change(|n|n.back())?,Nav::Forward=>req.model.change(|n|n.forward())?,Nav::Up=>req.model.change(|n|n.up())?,Nav::Refresh=>{}}
                    let mut stream=core::DirectoryStream::open(req.model.nav.current())?;let mut entries=Vec::new();let mut errors=0;
                    loop{if stopping.load(Ordering::Acquire)||l.load(Ordering::Acquire)!=req.seq{return Err(io::Error::new(io::ErrorKind::Interrupted,"superseded"));}
                        let batch=stream.batch(256)?;if batch.is_empty(){break;}for e in batch{match e{Ok(e)=>entries.push(e),Err(_)=>errors+=1,}}}
                    core::sort_entries(&mut entries,req.model.state.sort,req.model.state.descending);
                    Ok((req.model,entries,errors))
                })();
                if l.load(Ordering::Acquire)==req.seq&&tx.send(BrowseResult{seq:req.seq,tab:req.tab,result}).is_err(){break;}
            });
            Self{pending,latest,stop,rx}
        }
        fn request(&self,tab:usize,model:Tab,nav:Nav)->u64{let seq=self.latest.fetch_add(1,Ordering::AcqRel)+1;let (m,c)=&*self.pending;*m.lock().unwrap()=Some(BrowseReq{seq,tab,model,nav});c.notify_one();seq}
    }
    impl Drop for Browser{fn drop(&mut self){self.stop.store(true,Ordering::Release);self.latest.fetch_add(1,Ordering::AcqRel);let (m,c)=&*self.pending;let _guard=m.lock().unwrap();c.notify_all();}}
    enum TaskEvent{Item(usize,Record),Progress(u64,u64),Done(usize,usize)}
    struct Work{plans:Vec<Plan>,cancel:Cancel,guard_creation:bool}
    struct Worker{tx:Sender<Work>,rx:Receiver<TaskEvent>}
    impl Worker{fn new()->Self{let (tx,requests)=mpsc::channel::<Work>();let (events,rx)=mpsc::channel();std::thread::spawn(move||while let Ok(w)=requests.recv(){let total=w.plans.len();let n=core::tasks::run_batch_observed(w.plans,&w.cancel,w.guard_creation,|n,r|{let _=events.send(TaskEvent::Item(n,r));},|b,t|{let _=events.send(TaskEvent::Progress(b,t));});if events.send(TaskEvent::Done(n,total)).is_err(){break;}});Self{tx,rx}}}
    struct Controls{tabs:H,address:H,filter:H,name:H,locations:H,list:H,status:H,buttons:Vec<(u16,H)>}
    struct OtherPane{list:H,tabs:Tabs,entries:Rc<Vec<Entry>>,browser:Browser,seq:u64,loaded:bool,loading:bool,error:Option<String>}
    impl OtherPane{
        fn refresh(&mut self){self.capture();self.seq=self.browser.request(self.tabs.active,self.tabs.current().clone(),Nav::Refresh);self.loaded=false;self.loading=true;self.error=None;clear_list(self.list);}
        fn capture(&mut self){if self.loaded{let paths=selected_indices(self.list).into_iter().filter_map(|i|row_at(self.list,i)).map(|e|e.path).collect::<Vec<_>>();self.tabs.current_mut().selection.set(paths);self.tabs.current_mut().state.scroll=send(self.list,LVM+39,0,0).max(0) as usize;}}
        fn poll(&mut self)->bool{
            let mut changed=false;while let Ok(r)=self.browser.rx.try_recv(){if r.seq!=self.seq||r.tab!=self.tabs.active{continue;}self.loading=false;changed=true;match r.result{
                Ok((tab,entries,errors))=>{self.tabs.tabs[r.tab]=tab;self.entries=Rc::new(entries);self.loaded=true;render_list(self.list,&self.entries,self.tabs.current());if errors>0{self.error=Some(format!("{errors} unreadable items"));}}
                Err(e)=>{self.loaded=false;self.error=Some(e.to_string());}
            }}changed
        }
    }
    struct App{
        hwnd:H,c:Controls,tabs:Tabs,locations:Vec<PathBuf>,entries:Rc<Vec<Entry>>,browser:Browser,worker:Worker,seq:u64,loaded:bool,loading:bool,
        history:History,cancel:Option<Cancel>,task_total:usize,task_failed:usize,task_error:Option<String>,filter_pending:bool,
        clipboard_cut:Option<(u32,Vec<PathBuf>)>,task_cut:Option<(u32,Vec<PathBuf>)>,task_succeeded:Vec<PathBuf>,completion_feedback:Option<String>,session_path:Option<PathBuf>,persist_session:bool,other:Option<OtherPane>,spare_list:H,label_a:H,label_b:H,active_first:bool,split_stacked:bool,
    }
    impl App{
        fn new(hwnd:H,start:&Path,self_test:bool)->io::Result<Self>{
            let mut buttons=Vec::new();for (id,label) in [
                (BACK,"Back"),(FORWARD,"Forward"),(UP,"Up"),(REFRESH,"Refresh"),(GO,"Go"),(NEWTAB,"+ Tab"),(CLOSETAB,"Close tab"),(RESTORETAB,"Restore tab"),
                (NEWFILE,"New file"),(NEWDIR,"New folder"),(RENAME,"Rename"),(GROUP,"Group"),(COPY,"Copy"),(CUT,"Cut"),(PASTE,"Paste"),(OPEN,"Open"),(DELETE,"Recycle"),(PERMANENT,"Delete..."),
                (PROPS,"Properties"),(PATHCOPY,"Copy path"),(UNDO,"Undo"),(HISTORY,"History"),(HIDDEN,"Hidden"),(RESTORESEL,"Restore selection"),(SORT,"Sort"),(VIEW,"View"),(CANCEL,"Cancel task"),(NEW_WINDOW,"New window"),(SETTINGS,"Settings"),(SPLIT,"Split"),(TO_OTHER_COPY,"Copy to pane"),(TO_OTHER_MOVE,"Move to pane")
            ]{buttons.push((id,child(hwnd,id,"BUTTON",label,0,0)?));}
            let tabs_control=child(hwnd,TAB,"COMBOBOX","",3|0x00200000,0)?;
            let address=child(hwnd,ADDRESS,"EDIT","",0x80,0x200)?;
            let filter=child(hwnd,FILTER,"EDIT","",0x80,0x200)?;
            let name=child(hwnd,NAME,"EDIT","",0x80,0x200)?;
            let locations=child(hwnd,LOC,"LISTBOX","",1|0x00200000|0x100,0x200)?;
            let list=child(hwnd,LIST,"SysListView32","",1|8|0x1000|0x00200000,0x200)?;
            let status=child(hwnd,0,"STATIC","Starting...",0,0)?;
            let spare_list=child(hwnd,LIST2,"SysListView32","",1|8|0x1000|0x00200000,0x200)?;
            let label_a=child(hwnd,0,"STATIC","",0,0)?;
            let label_b=child(hwnd,0,"STATIC","",0,0)?;
            unsafe{ShowWindow(spare_list,0);ShowWindow(label_a,0);ShowWindow(label_b,0);}
            send(spare_list,LVM+54,0,0x20|0x10000|0x4000);
            for (i,label,width) in [(0,"Name",360),(1,"Type",100),(2,"Size",105),(3,"Modified",130)]{column(spare_list,i,label,width);}
            send(list,LVM+54,0,0x20|0x10000|0x4000);
            for (i,label,width) in [(0,"Name",360),(1,"Type",100),(2,"Size",105),(3,"Modified",130)]{column(list,i,label,width);}
            send(filter,0x1501,1,ws("Filter this folder").as_ptr() as L);
            send(name,0x1501,1,ws("Name for create / rename / group").as_ptr() as L);
            let mut location_paths=Vec::new();
            for loc in core::platform::locations(){let label=format!("{}   {}",loc.label,loc.path.display());send(locations,0x180,0,ws(&label).as_ptr() as L);location_paths.push(loc.path);}
            if let Ok(volumes)=core::platform::volumes(){for v in volumes{let label=format!("{}  {}",v.root.display(),format_size(v.free));send(locations,0x180,0,ws(&label).as_ptr() as L);location_paths.push(v.root);}}
            let session_path=if self_test{None}else{std::env::var_os("LOCALAPPDATA").map(|p|PathBuf::from(p).join("FileStudio").join("CoreAlpha").join("session.bin"))};
            let persist_session=session_path.as_ref().is_some_and(|p|p.is_file());
            let tabs=if persist_session&&std::env::args_os().nth(1).is_none(){session_path.as_ref().and_then(|p|Tabs::load(p).ok()).unwrap_or(Tabs::new(start)?)}else{Tabs::new(start)?};
            let mut app=Self{hwnd,c:Controls{tabs:tabs_control,address,filter,name,locations,list,status,buttons},tabs,locations:location_paths,entries:Rc::new(Vec::new()),browser:Browser::new(),worker:Worker::new(),seq:0,loaded:false,loading:false,history:History::default(),cancel:None,task_total:0,task_failed:0,task_error:None,filter_pending:false,clipboard_cut:None,task_cut:None,task_succeeded:Vec::new(),completion_feedback:None,session_path,persist_session,other:None,spare_list,label_a,label_b,active_first:true,split_stacked:false};
            app.tab_labels();app.layout();app.browse(Nav::Refresh);unsafe{DragAcceptFiles(hwnd,1);SetTimer(hwnd,1,40,0);}
            Ok(app)
        }
        fn button(&self,id:u16)->H{self.c.buttons.iter().find(|(i,_)|*i==id).unwrap().1}
        fn status(&self,s:&str){set(self.c.status,OsStr::new(s));}
        fn error(&self,e:impl std::fmt::Display){self.status(&e.to_string());}
        fn layout(&self){
            let mut r=Rect{left:0,top:0,right:0,bottom:0};unsafe{GetClientRect(self.hwnd,&mut r);}
            let width=r.right.max(800);let height=r.bottom.max(460);let left=220;let pad=10;let mut x=pad;
            for (id,ww) in [(BACK,58),(FORWARD,70),(UP,42),(REFRESH,68),(NEWTAB,65),(CLOSETAB,82),(RESTORETAB,92),(NEW_WINDOW,92)]{place(self.button(id),x,10,ww,30);x+=ww+5;}
            place(self.c.tabs,x,10,(width-x-pad).max(150),300);
            place(self.c.address,pad,50,width-290,29);place(self.button(GO),width-273,50,50,29);place(self.c.filter,width-215,50,205,29);
            place(self.c.name,pad,89,width-20,28);
            x=pad;let mut y=127;
            for (id,ww) in [(NEWFILE,78),(NEWDIR,87),(RENAME,71),(GROUP,64),(COPY,56),(CUT,54),(PASTE,61),(OPEN,59),(DELETE,72),(PERMANENT,76),(PROPS,84),(PATHCOPY,82),(UNDO,56),(HISTORY,66),(HIDDEN,68),(RESTORESEL,122),(SORT,57),(VIEW,57),(CANCEL,93),(SETTINGS,75),(SPLIT,55),(TO_OTHER_COPY,100),(TO_OTHER_MOVE,100)]{
                if x+ww>width-pad{x=pad;y+=33;}place(self.button(id),x,y,ww,28);x+=ww+5;
            }
            let top=y+40;place(self.c.locations,pad,top,left-10,height-top-43);
            let x=left+10;let w=width-left-20;let available=height-top-43;
            place(self.c.status,pad,height-30,width-20,24);
            if let Some(o)=&self.other{
                unsafe{ShowWindow(self.label_a,5);ShowWindow(self.label_b,5);ShowWindow(o.list,5);}
                let (first,second)=if self.active_first{(self.c.list,o.list)}else{(o.list,self.c.list)};
                if self.split_stacked{
                    let h=(available-8)/2;place(self.label_a,x,top,w,22);place(first,x,top+24,w,h-24);
                    place(self.label_b,x,top+h+8,w,22);place(second,x,top+h+32,w,available-h-32);
                    for l in [first,second]{send(l,LVM+30,0,(w-340).max(140) as L);}
                }else{
                    let a=(w-8)/2;let b=w-a-8;place(self.label_a,x,top,a,22);place(first,x,top+24,a,available-24);
                    place(self.label_b,x+a+8,top,b,22);place(second,x+a+8,top+24,b,available-24);
                    for l in [first,second]{send(l,LVM+30,0,(a-220).max(120) as L);send(l,LVM+30,1,80);send(l,LVM+30,2,85);send(l,LVM+30,3,90);}
                }
                self.pane_labels();
            }else{
                unsafe{ShowWindow(self.label_a,0);ShowWindow(self.label_b,0);ShowWindow(self.spare_list,0);}
                place(self.c.list,x,top,w,available);send(self.c.list,LVM+30,0,(w-340).max(160) as L);
            }
            unsafe{EnableWindow(self.button(TO_OTHER_COPY),self.other.is_some() as i32);EnableWindow(self.button(TO_OTHER_MOVE),self.other.is_some() as i32);}

        }
        fn tab_labels(&self){
            send(self.c.tabs,0x14b,0,0);
            for (i,t) in self.tabs.tabs.iter().enumerate(){let label=t.title.clone().unwrap_or_else(||core::platform::shell_path(t.nav.current()).into_os_string());let s=format!("{}{}  {}",if t.pinned{"[Pinned] "}else{""},i+1,label.to_string_lossy());send(self.c.tabs,0x143,0,ws(&s).as_ptr() as L);}
            send(self.c.tabs,0x14e,self.tabs.active,0);
        }
        fn capture(&mut self){if !self.loaded{return;}let paths=selected_indices(self.c.list).into_iter().filter_map(|i|row_at(self.c.list,i)).map(|e|e.path).collect::<Vec<_>>();let tab=self.tabs.current_mut();tab.selection.set(paths);tab.state.scroll=send(self.c.list,LVM+39,0,0).max(0) as usize;}
        fn clear(&mut self){self.loaded=false;self.entries=Rc::new(Vec::new());clear_list(self.c.list);}
        fn browse(&mut self,nav:Nav){self.capture();self.seq=self.browser.request(self.tabs.active,self.tabs.current().clone(),nav);self.loading=true;self.clear();self.status("Loading folder...");}
        fn render(&mut self){
            if !self.loaded{return;}
            let count=render_list(self.c.list,&self.entries,self.tabs.current());
            self.status(&format!("{count} visible / {} items",self.entries.len()));self.pane_labels();
        }
        fn pane_labels(&self){
            if let Some(o)=&self.other{
                let active=format!("Active: {}",core::platform::shell_path(self.tabs.current().nav.current()).display());
                let other=format!("{}{}",core::platform::shell_path(o.tabs.current().nav.current()).display(),if o.loading{" (loading)".into()}else{o.error.as_ref().map(|s|format!(" ({s})")).unwrap_or_default()});
                let (a,b)=if self.active_first{(active,other)}else{(other,active)};set(self.label_a,OsStr::new(&a));set(self.label_b,OsStr::new(&b));
            }
        }
        fn split(&mut self)->io::Result<()>{
            if let Some(o)=self.other.take(){self.spare_list=o.list;clear_list(o.list);unsafe{ShowWindow(o.list,0);}self.active_first=true;self.layout();return Ok(());}
            self.capture();
            let mut o=OtherPane{list:self.spare_list,tabs:Tabs::new(self.tabs.current().nav.current())?,entries:Rc::new(Vec::new()),browser:Browser::new(),seq:0,loaded:false,loading:false,error:None};
            o.refresh();self.other=Some(o);self.active_first=true;self.layout();Ok(())
        }
        fn activate_other(&mut self){
            self.capture();let Some(o)=self.other.as_mut()else{return;};
            std::mem::swap(&mut self.c.list,&mut o.list);std::mem::swap(&mut self.tabs,&mut o.tabs);std::mem::swap(&mut self.entries,&mut o.entries);std::mem::swap(&mut self.browser,&mut o.browser);
            std::mem::swap(&mut self.seq,&mut o.seq);std::mem::swap(&mut self.loaded,&mut o.loaded);std::mem::swap(&mut self.loading,&mut o.loading);
            self.active_first=!self.active_first;self.filter_pending=false;
            set(self.c.address,core::platform::shell_path(self.tabs.current().nav.current()).as_os_str());set(self.c.filter,OsStr::new(&self.tabs.current().state.filter));self.tab_labels();self.pane_labels();
            if self.loading{self.status("Loading active pane...");}else if self.loaded{self.status(&format!("{} items in active pane",self.entries.len()));}else{self.status("Active pane unavailable; retry refresh");}
        }
        fn current_paths(&self)->Vec<PathBuf>{if !self.loaded{return Vec::new();}selected_indices(self.c.list).into_iter().filter_map(|i|row_at(self.c.list,i)).map(|e|e.path).collect()}
        fn one(&self)->io::Result<PathBuf>{let p=self.current_paths();if p.len()!=1{Err(io::Error::other("Select exactly one item"))}else{Ok(p.into_iter().next().unwrap())}}
        fn ready(&self)->io::Result<()> {if self.loading||!self.loaded{return Err(io::Error::other("Wait for current folder to load"));}if self.cancel.is_some(){return Err(io::Error::other("A file task is already running"));}Ok(())}
        fn start(&mut self,plans:Vec<Plan>)->io::Result<()>{
            self.ready()?;if plans.is_empty(){return Err(io::Error::other("No items selected"));}
            let cancel=Cancel::default();self.task_total=plans.len();self.task_failed=0;self.task_error=None;self.task_succeeded.clear();
            let guard_creation=plans.len()>1&&plans.first().is_some_and(|p|p.action==Action::CreateDir);
            self.worker.tx.send(Work{plans,cancel:cancel.clone(),guard_creation}).map_err(|_|io::Error::other("Task worker unavailable"))?;
            self.cancel=Some(cancel);self.status(&format!("Task: 0 / {}",self.task_total));Ok(())
        }
        fn batch(&self,action:Action,paths:Vec<PathBuf>,dest:Option<&Path>,recursive:bool)->io::Result<Vec<Plan>>{
            paths.into_iter().map(|p|{let target=match dest{Some(d)=>Some(d.join(p.file_name().ok_or_else(||io::Error::other("Invalid source name"))?)),None=>None};let mut plan=Plan::existing(action,p,target)?;plan.recursive=recursive;Ok(plan)}).collect()
        }
        fn switch(&mut self,index:usize)->io::Result<()>{self.capture();self.tabs.activate(index)?;self.loaded=false;self.browse(Nav::Refresh);Ok(())}
        fn command(&mut self,id:u16)->io::Result<()>{
            match id{
                BACK=>self.browse(Nav::Back),FORWARD=>self.browse(Nav::Forward),UP=>self.browse(Nav::Up),REFRESH=>self.browse(Nav::Refresh),
                GO=>{let p=PathBuf::from(text(self.c.address));self.browse(Nav::To(p));}
                NEWTAB=>{self.capture();self.tabs.duplicate();self.loaded=false;self.tab_labels();self.browse(Nav::Refresh);}
                CLOSETAB=>{self.capture();self.tabs.close(self.tabs.active,false)?;self.loaded=false;self.tab_labels();self.browse(Nav::Refresh);}
                RESTORETAB=>{self.capture();if self.tabs.restore(){self.loaded=false;self.tab_labels();self.browse(Nav::Refresh);}}
                TAB=>{let i=send(self.c.tabs,0x147,0,0);if i>=0{self.switch(i as usize)?;}}
                LOC=>{let i=send(self.c.locations,0x188,0,0);if i>=0{if let Some(p)=self.locations.get(i as usize){self.browse(Nav::To(p.clone()));}}}
                OPEN=>{let p=self.one()?;let e=core::properties(&p)?;if e.kind==Kind::Directory{self.browse(Nav::To(p));}else{core::open(&p)?;}}
                NEWFILE|NEWDIR=>{self.ready()?;let name=text(self.c.name);core::validate_name(&name)?;let p=self.tabs.current().nav.current().join(name);self.start(vec![Plan::create(p,id==NEWDIR)])?;}
                RENAME=>{self.ready()?;let p=self.one()?;let name=text(self.c.name);core::validate_name(&name)?;let dst=p.with_file_name(name);self.start(vec![Plan::existing(Action::Move,p,Some(dst))?])?;}
                GROUP=>{
                    self.ready()?;let name=text(self.c.name);core::validate_name(&name)?;let dir=self.tabs.current().nav.current().join(name);let paths=self.current_paths();if paths.is_empty(){return Err(io::Error::other("Select items to group"));}
                    // Reject any group plan that overlaps the newly created directory.
                    if dir.exists(){return Err(io::Error::other("Folder already exists"));}
                    let mut plans=vec![Plan::create(dir.clone(),true)];plans.extend(self.batch(Action::Move,paths,Some(&dir),false)?);self.start(plans)?;
                }
                COPY|CUT=>{let paths=self.current_paths();if paths.is_empty(){return Err(io::Error::other("Select items first"));}
                    core::platform::write_clipboard(self.hwnd,&paths,id==CUT)?;
                    self.clipboard_cut=if id==CUT{Some((core::platform::clipboard_sequence(),paths.clone()))}else{None};self.status(&format!("{} item(s) in system clipboard",paths.len()));
                }
                PASTE=>{
                    self.ready()?;let sequence=core::platform::clipboard_sequence();let (paths,cut)=core::platform::read_clipboard(self.hwnd)?;
                    if core::platform::clipboard_sequence()!=sequence{return Err(io::Error::other("Clipboard changed; retry paste"));}
                    let dest=self.tabs.current().nav.current().to_owned();
                    let plans=self.batch(if cut{Action::Move}else{Action::Copy},paths.clone(),Some(&dest),false)?;
                    self.start(plans)?;self.task_cut=if cut{Some((sequence,paths))}else{None};
                }
                DELETE|PERMANENT=>{
                    self.ready()?;let paths=self.current_paths();if paths.is_empty(){return Err(io::Error::other("Select items first"));}
                    let permanent=id==PERMANENT;
                    if permanent&&msg(self.hwnd,"Permanent deletion",&format!("Permanently delete {} item(s) from {}?\nThis cannot be undone.",paths.len(),self.tabs.current().nav.current().display()),0x34)!=6{return Ok(());}
                    let plans=self.batch(if permanent{Action::PermanentDelete}else{Action::Recycle},paths,None,permanent)?;self.start(plans)?;
                }
                PROPS=>{let paths=self.current_paths();if paths.is_empty(){return Err(io::Error::other("Select items first"));}let s=paths.iter().take(20).map(|p|core::properties(p).map(|e|format!("{:?}\n{}\nSize: {}\nModified: {:?}\nReadonly: {}\n",e.kind,p.display(),format_size(e.size),e.modified,e.readonly)).unwrap_or_else(|e|e.to_string())).collect::<Vec<_>>().join("\n");msg(self.hwnd,"Properties",&s,0x40);}
                PATHCOPY=>{let paths=self.current_paths();if paths.is_empty(){return Err(io::Error::other("Select items first"));}let mut s=OsString::new();for (i,p) in paths.iter().enumerate(){if i!=0{s.push("\r\n");}s.push(core::platform::shell_path(p).as_os_str());}core::platform::write_text(self.hwnd,&s)?;}
                UNDO=>{self.ready()?;let p=self.history.undo_last()?;if msg(self.hwnd,"Undo",&format!("Undo last operation on {}?",p.source.display()),0x24)==6{self.start(vec![p])?;}}
                REDO=>{self.ready()?;let p=self.history.redo_last()?;if msg(self.hwnd,"Redo",&format!("Redo {:?} on {}?",p.action,p.source.display()),0x24)==6{self.start(vec![p])?;}}
                HISTORY=>{let s=self.history.records().iter().rev().take(30).map(|r|format!("{:?} {} {}: {}",r.action,r.source.display(),r.target.as_ref().map(|p|p.display().to_string()).unwrap_or_default(),r.result.as_ref().map(|_|"OK").unwrap_or_else(|e|e.as_str()))).collect::<Vec<_>>().join("\n");msg(self.hwnd,"Operation history",if s.is_empty(){"No operations yet"}else{&s},0x40);}
                HIDDEN=>{self.capture();let state=&mut self.tabs.current_mut().state;state.show_hidden=!state.show_hidden;self.render();}
                RESTORESEL=>{self.capture();let missing=self.tabs.current_mut().selection.restore(&self.entries);self.render();self.status(&format!("Restored previous selection; {missing} unavailable"));}
                SORT=>{let s=self.tabs.current().state.sort;self.sort_by(match s{Sort::Name=>Sort::Size,Sort::Size=>Sort::Modified,Sort::Modified=>Sort::Kind,Sort::Kind=>Sort::Name});}
                VIEW=>{self.capture();let t=self.tabs.current_mut();t.state.view=if t.state.view==View::Details{View::List}else{View::Details};send(self.c.list,LVM+142,if t.state.view==View::List{3}else{1},0);self.render();}
                CANCEL=>{if let Some(c)=&self.cancel{c.cancel();self.status("Cancelling... (copy is interruptible; atomic Shell operations may finish)");}}
                SPLIT=>self.split()?,
                SWAP_PANES=>{if self.other.is_some(){self.active_first=!self.active_first;self.layout();}},
                SPLIT_ORIENTATION=>{self.split_stacked=!self.split_stacked;self.layout();}
                TO_OTHER_COPY|TO_OTHER_MOVE=>{
                    self.ready()?;let o=self.other.as_ref().ok_or_else(||io::Error::other("Open a second pane first"))?;
                    if o.loading||!o.loaded{return Err(io::Error::other("Destination pane is unavailable"));}
                    let dest=o.tabs.current().nav.current().to_owned();let paths=self.current_paths();
                    if paths.is_empty(){return Err(io::Error::other("Select files in the active pane"));}
                    if id==TO_OTHER_MOVE&&msg(self.hwnd,"Move to other pane",&format!("Move {} item(s) to {}?",paths.len(),dest.display()),0x24)!=6{return Ok(());}
                    self.start(self.batch(if id==TO_OTHER_MOVE{Action::Move}else{Action::Copy},paths,Some(&dest),false)?)?;
                }
                SETTINGS=>{
                    let menu=unsafe{CreatePopupMenu()};if menu==0{return Err(io::Error::last_os_error());}
                    for (id,label) in [(SAVE_SESSION,if self.persist_session{"Save session on exit (enabled)"}else{"Save session and restore on startup"}),(RESTORE_SESSION,"Restore saved session now"),(CLEAR_SESSION,"Clear saved session / disable persistence"),(PIN_TAB,"Toggle tab pin"),(RENAME_TAB,"Rename tab from name field"),(TAB_LEFT,"Move tab left"),(TAB_RIGHT,"Move tab right"),(INVERT,"Invert selection"),(SAME_EXT,"Select same extension"),(REDO,"Redo last operation"),(SWAP_PANES,"Swap panes"),(SPLIT_ORIENTATION,"Toggle split direction")]{
                        unsafe{AppendMenuW(menu,0,id as W,ws(label).as_ptr());}
                    }
                    let mut p=Point{x:0,y:0};unsafe{GetCursorPos(&mut p);}
                    let id=unsafe{TrackPopupMenu(menu,0x100|2,p.x,p.y,0,self.hwnd,ptr::null())} as u16;unsafe{DestroyMenu(menu);}
                    if id!=0{self.command(id)?;}
                }
                SAVE_SESSION=>{self.capture();let p=self.session_path.as_ref().ok_or_else(||io::Error::other("Settings path unavailable"))?;self.tabs.save(p)?;self.persist_session=true;self.status("Session saved locally; restore on next startup enabled");}
                RESTORE_SESSION=>{if self.cancel.is_some(){return Err(io::Error::other("Finish task before restoring session"));}
                    let p=self.session_path.as_ref().ok_or_else(||io::Error::other("Settings path unavailable"))?;let tabs=Tabs::load(p)?;self.tabs=tabs;self.loaded=false;self.tab_labels();self.browse(Nav::Refresh);}
                CLEAR_SESSION=>{if let Some(p)=&self.session_path{match std::fs::remove_file(p){Ok(())=>(),Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e)}}
                    self.persist_session=false;self.status("Saved session cleared; new browsing history will not be persisted");}
                PIN_TAB=>{let t=self.tabs.current_mut();t.pinned=!t.pinned;self.tab_labels();}
                RENAME_TAB=>{let name=text(self.c.name);self.tabs.current_mut().title=if name.is_empty(){None}else{Some(name)};self.tab_labels();}
                TAB_LEFT|TAB_RIGHT=>{let i=self.tabs.active;let j=if id==TAB_LEFT{i.saturating_sub(1)}else{(i+1).min(self.tabs.tabs.len()-1)};self.tabs.reorder(i,j)?;self.tab_labels();}
                INVERT=>{self.capture();let paths=visible_entries(self.c.list);self.tabs.current_mut().selection.invert(&paths);self.render();}
                SAME_EXT=>{let p=self.one()?;let ext=p.extension().ok_or_else(||io::Error::other("Item has no extension"))?;let paths=visible_entries(self.c.list);self.tabs.current_mut().selection.by_extension(&paths,ext);self.render();}
                OPEN_WITH=>{let p=self.one()?;core::platform::open_with(self.hwnd,&p)?;}
                NEW_WINDOW=>{std::process::Command::new(std::env::current_exe()?).arg(self.tabs.current().nav.current()).spawn()?;}
                _=>{}
            }Ok(())
        }
        fn sort_by(&mut self,sort:Sort){self.capture();let t=self.tabs.current_mut();t.state.descending=std::mem::discriminant(&t.state.sort)==std::mem::discriminant(&sort)&&!t.state.descending;t.state.sort=sort;core::sort_entries(Rc::make_mut(&mut self.entries).as_mut_slice(),sort,t.state.descending);self.render();}
        fn poll(&mut self){
            while let Ok(r)=self.browser.rx.try_recv(){if r.seq!=self.seq||r.tab!=self.tabs.active{continue;}self.loading=false;match r.result{
                Ok((tab,entries,errors))=>{self.tabs.tabs[r.tab]=tab;self.entries=Rc::new(entries);self.loaded=true;set(self.c.address,core::platform::shell_path(self.tabs.current().nav.current()).as_os_str());set(self.c.filter,OsStr::new(&self.tabs.current().state.filter));self.filter_pending=false;self.tab_labels();self.render();if errors>0{self.status(&format!("{errors} entries could not be read"));}if let Some(s)=self.completion_feedback.take(){self.status(&s);}}
                Err(e)=>{set(self.c.address,core::platform::shell_path(self.tabs.current().nav.current()).as_os_str());self.error(e);}
            }}
            let other_changed=self.other.as_mut().is_some_and(|o|o.poll());if other_changed{self.pane_labels();}
            if self.filter_pending&&self.loaded{self.filter_pending=false;self.capture();self.tabs.current_mut().state.filter=text(self.c.filter).to_string_lossy().into_owned();self.render();}
            while let Ok(event)=self.worker.rx.try_recv(){match event{
                TaskEvent::Progress(b,t)=>{self.status(&format!("Copying current file: {} / {}",format_size(Some(b)),format_size(Some(t))));}
                TaskEvent::Item(n,r)=>{if let Err(e)=&r.result{self.task_failed+=1;self.task_error=Some(e.clone());}else{self.task_succeeded.push(r.source.clone());}self.history.push(r);self.status(&format!("Task {n}/{} • {} failed",self.task_total,self.task_failed));}
                TaskEvent::Done(n,total)=>{
                    self.cancel=None;
                    if let Some((sequence,paths))=self.task_cut.take(){
                        if core::platform::clipboard_sequence()==sequence{
                            let remaining=paths.into_iter().filter(|p|!self.task_succeeded.iter().any(|x|x==p||core::platform::shell_path(x)==core::platform::shell_path(p))).collect::<Vec<_>>();
                            if remaining.is_empty(){let _=core::platform::clear_clipboard_if_current(self.hwnd,sequence);self.clipboard_cut=None;}
                            else if self.clipboard_cut.as_ref().is_some_and(|(n,_)|*n==sequence){
                                if core::platform::write_clipboard_if_current(self.hwnd,&remaining,true,sequence).unwrap_or(false){self.clipboard_cut=Some((core::platform::clipboard_sequence(),remaining));}
                            }
                            // Never replace an external or newer clipboard object on partial completion.
                        }
                    }
                    let status=format!("Task complete: {n}/{total}, {} failed{}",self.task_failed,self.task_error.as_ref().map(|s|format!(": {s}")).unwrap_or_default());
                    self.browse(Nav::Refresh);if let Some(o)=self.other.as_mut(){o.refresh();}self.status(&status);self.completion_feedback=Some(status);
                }
            }}
        }
        fn dropped(&mut self,paths:Vec<PathBuf>)->io::Result<()>{
            self.ready()?;let dest=self.tabs.current().nav.current().to_owned();
            if msg(self.hwnd,"Copy dropped files",&format!("Copy {} item(s) into {}? Existing files will not be replaced.",paths.len(),dest.display()),0x24)!=6{return Ok(());}
            self.start(self.batch(Action::Copy,paths,Some(&dest),false)?)
        }
        fn keyboard(&mut self,m:&Msg)->bool{
            if m.message!=WM_KEYDOWN{return false;}
            let key=m.wparam as u32;let focus=unsafe{GetFocus()};let list=focus==self.c.list;
            let id=if key==13&&focus==self.c.address{Some(GO)}else if key==13&&list{Some(OPEN)}
            else if key==0x74{Some(REFRESH)}
            else if ctrl()&&key==b'L' as u32{unsafe{SetFocus(self.c.address);};send(self.c.address,0xb1,0,-1);return true;}
            else if ctrl()&&key==b'F' as u32{unsafe{SetFocus(self.c.filter);};return true;}
            else if ctrl()&&key==9{let i=(self.tabs.active+1)%self.tabs.tabs.len();if let Err(e)=self.switch(i){self.error(e);}return true;}else if ctrl()&&key==b'T' as u32{Some(NEWTAB)}else if ctrl()&&shift()&&key==b'T' as u32{Some(RESTORETAB)}
            else if ctrl()&&key==b'W' as u32{Some(CLOSETAB)}
            else if alt()&&key==0x25{Some(BACK)}else if alt()&&key==0x27{Some(FORWARD)}else if alt()&&key==0x26{Some(UP)}
            else if list&&ctrl()&&key==b'A' as u32{set_selected(self.c.list,-1,LV_SELECTED);return true;}
            else if list&&ctrl()&&key==b'C' as u32{Some(COPY)}else if list&&ctrl()&&key==b'X' as u32{Some(CUT)}else if list&&ctrl()&&key==b'V' as u32{Some(PASTE)}
            else if list&&ctrl()&&key==b'Z' as u32{Some(UNDO)}else if list&&ctrl()&&key==b'Y' as u32{Some(REDO)}else if list&&key==0x2e{Some(if shift(){PERMANENT}else{DELETE})}
            else if list&&key==0x71{if let Ok(p)=self.one(){if let Some(n)=p.file_name(){set(self.c.name,n);unsafe{SetFocus(self.c.name);};send(self.c.name,0xb1,0,-1);}}return true;}
            else{None};
            if let Some(id)=id{if let Err(e)=self.command(id){self.error(e);}true}else{false}
        }
    }
    extern "system" fn wnd(h:H,m:u32,a:W,b:L)->L{
        if m==WM_NOTIFY&&b!=0{unsafe{let hdr=&*(b as *const Header);if (hdr.id==LIST as W||hdr.id==LIST2 as W)&&hdr.code == -177{
            let disp=&mut *(b as *mut Disp);if disp.item.mask&1!=0&&!disp.item.text.is_null()&&disp.item.text_max>0{
                let value=row_at(hdr.hwnd,disp.item.item).map(|e|match disp.item.sub{0=>e.name,1=>OsString::from(match e.kind{Kind::Directory=>"Folder",Kind::File=>"File",Kind::Link=>"Link / reparse",Kind::Other=>"Other"}),2=>OsString::from(format_size(e.size)),_=>OsString::from(age(e.modified))}).unwrap_or_default();
                let v=w(&value);let n=(disp.item.text_max as usize-1).min(v.len()-1);ptr::copy_nonoverlapping(v.as_ptr(),disp.item.text,n);*disp.item.text.add(n)=0;
            }return 0;
        }}}
        let handled=APP.with(|cell|{
            let Ok(mut slot)=cell.try_borrow_mut()else{return false;};
            let Some(app)=slot.as_mut()else{return false;};
            match m{
                WM_SIZE=>{app.layout();true}
                WM_TIMER=>{app.poll();true}
                WM_COMMAND=>{let id=(a&0xffff) as u16;let code=(a>>16) as u16;
                    if id==FILTER&&code==0x300{app.filter_pending=true;}
                    else if (id==TAB&&code==1)||(id==LOC&&code==2)||(id>=101&&id!=TAB&&id!=LOC&&id!=ADDRESS&&id!=NAME&&id!=FILTER&&id!=LIST&&id!=LIST2&&code==0){if let Err(e)=app.command(id){app.error(e);}}
                    true
                }
                WM_NOTIFY if b!=0=>{unsafe{let hdr=&*(b as *const Header);if hdr.id==LIST as W||hdr.id==LIST2 as W{
                    if app.other.as_ref().is_some_and(|o|o.list==hdr.hwnd)&&matches!(hdr.code,-7|-3|-108|-109){app.activate_other();}
                    if hdr.hwnd!=app.c.list{return true;}
                    if hdr.code == -3{if let Err(e)=app.command(OPEN){app.error(e);}}
                    else if hdr.code == -109{let paths=app.current_paths();if !paths.is_empty(){match core::platform::drag_copy(h,&paths){Ok(true)=>app.status("Copied files via Shell drag and drop"),Ok(false)=>(),Err(e)=>app.error(e)}}}
                    else if hdr.code == -108{let n=&*(b as *const ListNotify);app.sort_by(match n.sub{1=>Sort::Kind,2=>Sort::Size,3=>Sort::Modified,_=>Sort::Name});}
                }}true}
                WM_CONTEXTMENU if a as H==app.c.list||app.other.as_ref().is_some_and(|o|o.list==a as H)=>{if a as H!=app.c.list{app.activate_other();}unsafe{let menu=CreatePopupMenu();if menu!=0{for (id,label) in [(OPEN,"Open"),(OPEN_WITH,"Open with..."),(COPY,"Copy"),(CUT,"Cut"),(PASTE,"Paste"),(RENAME,"Rename (use name field)"),(DELETE,"Recycle"),(PROPS,"Properties"),(PATHCOPY,"Copy path")]{AppendMenuW(menu,0,id as W,ws(label).as_ptr());}let mut p=Point{x:0,y:0};GetCursorPos(&mut p);let cmd=TrackPopupMenu(menu,0x100|2,p.x,p.y,0,h,ptr::null()) as u16;DestroyMenu(menu);if cmd!=0{if let Err(e)=app.command(cmd){app.error(e);}}}}true}
                WM_DROPFILES=>{let r=core::platform::drop_paths(a as H);unsafe{DragFinish(a as H);}if let Err(e)=r.and_then(|p|app.dropped(p)){app.error(e);}true}
                WM_CLOSE=>{if app.cancel.is_some(){app.status("Task running. Wait or cancel before closing.");return true;}if app.persist_session{app.capture();if let Some(p)=&app.session_path{if let Err(e)=app.tabs.save(p){if msg(h,"Session save failed",&format!("{e}\nClose without saving?"),0x34)!=6{return true;}}}}unsafe{DestroyWindow(h);}true}
                _=>false
            }
        });
        if m==WM_DESTROY{unsafe{KillTimer(h,1);PostQuitMessage(0);}return 0;}
        if handled{0}else{unsafe{DefWindowProcW(h,m,a,b)}}
    }
    fn self_test(hwnd:H,root:&Path)->bool{
        let deadline=Instant::now()+Duration::from_secs(35);
        let trace=|s:&str|{use std::io::Write;if let Ok(mut f)=std::fs::OpenOptions::new().append(true).create(true).open(root.join("gui-diagnostic.txt")){let _=writeln!(f,"{s}");}};
        let wait=|predicate:&dyn Fn(&App)->bool|->bool{
            while Instant::now()<deadline{
                APP.with(|a|{if let Some(a)=a.borrow_mut().as_mut(){a.poll();}});
                if APP.with(|a|a.borrow().as_ref().is_some_and(predicate)){return true;}
                std::thread::sleep(Duration::from_millis(10));
            }false
        };
        let command=|id:u16,name:Option<&str>|->bool{
            APP.with(|a|{let mut a=a.borrow_mut();let x=a.as_mut().unwrap();if let Some(name)=name{set(x.c.name,OsStr::new(name));}
                match x.command(id){Ok(())=>true,Err(e)=>{trace(&format!("command {id}: {e}"));false}}})
        };
        let ready=|a:&App|a.loaded&&!a.loading&&a.cancel.is_none();
        let select=|name:&str|->bool{APP.with(|a|{let a=a.borrow();let a=a.as_ref().unwrap();
            let i=DISPLAY.with(|d|{let d=d.borrow();let d=d.get(&a.c.list)?;d.indices.iter().position(|&i|d.entries[i].name==name)});
            if let Some(i)=i{set_selected(a.c.list,-1,0);set_selected(a.c.list,i as i32,LV_SELECTED|LV_FOCUSED);true}else{false}
        })};
        let goto=|path:&Path|->bool{APP.with(|a|{let mut a=a.borrow_mut();let a=a.as_mut().unwrap();set(a.c.address,path.as_os_str());a.command(GO).is_ok()})};
        let ready_path=|p:&Path|wait(&|a|ready(a)&&core::platform::shell_path(a.tabs.current().nav.current())==p);
        if !wait(&ready)||!APP.with(|a|a.borrow().as_ref().is_some_and(|x|unsafe{IsWindow(x.c.list)}!=0)){trace("initial browse failed");return false;}
        if !command(NEWFILE,Some("gui-smoke.txt"))||!wait(&ready)||!root.join("gui-smoke.txt").is_file(){trace("create file failed");return false;}
        if !command(NEWDIR,Some("destination"))||!wait(&ready)||!root.join("destination").is_dir(){trace("create folder failed");return false;}
        if !select("gui-smoke.txt")||!command(COPY,None){trace("native selection/copy failed");return false;}
        if !goto(&root.join("destination"))||!ready_path(&root.join("destination"))||!command(PASTE,None)||!wait(&ready)||!root.join("destination/gui-smoke.txt").exists(){trace("system clipboard paste failed");return false;}
        if !select("gui-smoke.txt")||!command(RENAME,Some("renamed.txt"))||!wait(&ready)||!root.join("destination/renamed.txt").exists(){trace("rename failed");return false;}
        if !command(BACK,None)||!ready_path(root)||!command(FORWARD,None)||!ready_path(&root.join("destination")){trace("navigation history failed");return false;}
        if !command(NEWTAB,None)||!wait(&ready)||!APP.with(|a|a.borrow().as_ref().unwrap().tabs.tabs.len()==2){trace("new tab failed");return false;}
        if !command(CLOSETAB,None)||!wait(&ready)||!command(RESTORETAB,None)||!wait(&ready){trace("tab restore failed");return false;}
        if !command(SPLIT,None)||!wait(&|a|ready(a)&&a.other.as_ref().is_some_and(|o|o.loaded)){trace("split initialization failed");return false;}
        APP.with(|a|a.borrow_mut().as_mut().unwrap().activate_other());
        if !goto(root)||!ready_path(root){trace("independent pane navigation failed");return false;}
        APP.with(|a|a.borrow_mut().as_mut().unwrap().activate_other());
        if !wait(&ready)||!select("renamed.txt")||!command(TO_OTHER_COPY,None)||!wait(&ready)||!root.join("renamed.txt").exists(){trace("copy between independent panes failed");return false;}
        trace("verified native window, asynchronous create/rename, CF_HDROP clipboard paste, history, tabs, independent split panes and cross-pane copy");
        unsafe{DestroyWindow(hwnd);}true
    }
    pub fn run()->i32{
        let mut args=std::env::args_os().skip(1);let first=args.next();let test=first.as_deref()==Some(OsStr::new("--self-test"));
        let start=if test{args.next().map(PathBuf::from)}else{first.map(PathBuf::from)}.or_else(||core::platform::locations().into_iter().find(|x|x.label=="Home").map(|x|x.path)).or_else(||std::env::current_dir().ok());
        let Some(start)=start else{return 2;};
        let trace=|s:&str| {if test{use std::io::Write;if let Ok(mut f)=std::fs::OpenOptions::new().create(true).append(true).open(start.join("gui-diagnostic.txt")){let _=writeln!(f,"{s}");}}};
        trace("starting Win32 initialization");
        unsafe{SetProcessDPIAware();let init=Init{size:std::mem::size_of::<Init>() as u32,classes:1};if InitCommonControlsEx(&init)==0{trace(&format!("InitCommonControlsEx(listview): {}",io::Error::last_os_error()));}else{trace("common controls initialized");}}
        let class=ws("FileStudioCoreDesktop");let instance=unsafe{GetModuleHandleW(ptr::null())};
        let wc=WndClass{style:3,proc:Some(wnd),cls:0,wnd:0,instance,icon:0,cursor:unsafe{LoadCursorW(0,32512usize as *const u16)},background:6,menu:ptr::null(),name:class.as_ptr()};
        if unsafe{RegisterClassW(&wc)}==0{trace(&format!("RegisterClass: {}",io::Error::last_os_error()));return 3;}trace("window class registered");
        let hwnd=unsafe{CreateWindowExW(0,class.as_ptr(),ws("File Studio | Core Alpha").as_ptr(),0x00cf0000,0x80000000u32 as i32,0x80000000u32 as i32,1180,750,0,0,instance,ptr::null_mut())};
        if hwnd==0{trace(&format!("CreateWindow: {}",io::Error::last_os_error()));return 4;}trace("window created");
        let app=match App::new(hwnd,&start,test){Ok(x)=>x,Err(e)=>{trace(&format!("App::new: {e}"));if !test{msg(hwnd,"File Studio",&e.to_string(),0x10);}return 5;}};
        APP.with(|a|*a.borrow_mut()=Some(app));
        trace("controls and workers initialized");
        if test{let ok=self_test(hwnd,&start);trace(if ok{"GUI smoke passed"}else{"GUI smoke failed"});return if ok{0}else{6};}
        unsafe{ShowWindow(hwnd,5);UpdateWindow(hwnd);let mut m:Msg=std::mem::zeroed();loop{let r=GetMessageW(&mut m,0,0,0);if r<=0{return if r<0{7}else{m.wparam as i32};}
            let handled=APP.with(|a|a.try_borrow_mut().ok().and_then(|mut x|x.as_mut().map(|x|x.keyboard(&m))).unwrap_or(false));
            if !handled&&IsDialogMessageW(hwnd,&mut m)==0{TranslateMessage(&m);DispatchMessageW(&m);}
        }}
    }
}
