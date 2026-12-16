#![cfg_attr(windows, windows_subsystem="windows")]
#[cfg(not(windows))]
fn main(){eprintln!("The native validation desktop is Windows-only.");}
#[cfg(windows)]
#[path="../win_capture.rs"] mod win_capture;
#[cfg(windows)]
#[path="../win_visual.rs"] mod win_visual;
#[cfg(windows)]
#[path="../win_preview.rs"] mod win_preview;
#[cfg(windows)]
fn main(){std::process::exit(win::run());}
#[cfg(windows)]
mod win{
    use file_studio::{self as core,picker::{Request as Picker,Mode as PickerMode},navigation::{Preferences,Shape,Startup},session::{Tabs,Tab,View,WindowSession},tasks::{Action,Plan,Record,History,Cancel},Entry,Kind,Sort};
    use std::{cell::RefCell,collections::HashMap,ffi::{OsStr,OsString,c_void},io,os::windows::ffi::{OsStrExt,OsStringExt},path::{Path,PathBuf},ptr,rc::Rc,
        sync::{Arc,Mutex,Condvar,atomic::{AtomicBool,AtomicU64,Ordering},mpsc::{self,Sender,Receiver}},time::{Duration,Instant}};
    type H=isize;
    type W=usize;type L=isize;
    const WS_CHILD:u32=0x40000000;const WS_VISIBLE:u32=0x10000000;const WS_TABSTOP:u32=0x00010000;
    const WM_COMMAND:u32=0x111;const WM_NOTIFY:u32=0x4e;const WM_SIZE:u32=5;const WM_CLOSE:u32=0x10;const WM_DESTROY:u32=2;
    const WM_TIMER:u32=0x113;const WM_KEYDOWN:u32=0x100;const WM_DROPFILES:u32=0x233;const WM_CONTEXTMENU:u32=0x7b;
    const LVM:u32=0x1000;const LV_SELECTED:u32=2;const LV_FOCUSED:u32=1;
    const CLOSE_OTHERS:u16=225;const GROUP_TAB:u16=226;const DUP_TAB:u16=227;const MOVE_PANE_TAB:u16=228;const MOVE_TAB_WINDOW:u16=229;const CMD_PALETTE:u16=194;const CMD_ONLY:u16=195;const CMD_RUN:u16=196;const CMD_CLOSE:u16=197;const CMD_QUERY:u16=198;const CMD_LIST:u16=199;const EDIT_PATH:u16=200;const BREADCRUMB:u16=210;const CHINESE:u16=220;const SELECT_TYPE:u16=222;const OPEN_NEW_TAB:u16=223;const OPEN_OTHER:u16=224;const SPLIT_MORE:u16=190;const SPLIT_LESS:u16=191;const SPLIT_RESET:u16=192;const SPLIT_MAX:u16=193;const BACK:u16=101;const FORWARD:u16=102;const UP:u16=103;const REFRESH:u16=104;const GO:u16=105;
    const ADDRESS:u16=106;const FILTER:u16=107;const NAME:u16=108;const LOC:u16=109;const LIST:u16=110;const TAB:u16=111;
    const NEWTAB:u16=112;const CLOSETAB:u16=113;const RESTORETAB:u16=114;
    const NEWFILE:u16=120;const NEWDIR:u16=121;const RENAME:u16=122;const COPY:u16=123;const CUT:u16=124;const PASTE:u16=125;
    const DELETE:u16=126;const PERMANENT:u16=127;const OPEN:u16=128;const PROPS:u16=129;const PATHCOPY:u16=130;
    const GROUP:u16=131;const UNDO:u16=132;const HISTORY:u16=133;const HIDDEN:u16=134;const RESTORESEL:u16=135;
    const SORT:u16=136;const VIEW:u16=137;const CANCEL:u16=138;const NEW_WINDOW:u16=139;
    const RECYCLE_BIN:u16=188;const RESTORE_RECYCLED:u16=189;const RECOVERY:u16=186;const CLEAR_HISTORY:u16=187;const VIEW_COLUMNS:u16=181;const VIEW_GALLERY:u16=182;const QUICK_LOOK:u16=183;const MILLER1:u16=184;const MILLER2:u16=185;const HOME:u16=163;const PIN_PLACE:u16=164;const UNPIN_PLACE:u16=165;const RECENT_TOGGLE:u16=166;const RECENT_CLEAR:u16=167;const START_HOME:u16=168;const START_CURRENT:u16=169;const START_LAST:u16=170;const SHAPE_EXPLORER:u16=171;const SHAPE_FINDER:u16=172;const SHAPE_STUDIO:u16=173;const PATH_MENU:u16=174;const SELECT_PATTERN:u16=175;const PATH_NAME:u16=176;const PATH_REL:u16=177;const VIEW_DETAILS:u16=178;const VIEW_LIST:u16=179;const VIEW_GRID:u16=180;const MORE:u16=158;const CONFIRM_NAME:u16=159;const CANCEL_NAME:u16=160;const PICK_OK:u16=161;const PICK_CANCEL:u16=162;const LIST2:u16=152;const SPLIT:u16=153;const TO_OTHER_COPY:u16=154;const TO_OTHER_MOVE:u16=155;const SWAP_PANES:u16=156;const SPLIT_ORIENTATION:u16=157;const REDO:u16=151;const SETTINGS:u16=140;const SAVE_SESSION:u16=141;const RESTORE_SESSION:u16=142;const CLEAR_SESSION:u16=143;const PIN_TAB:u16=144;const RENAME_TAB:u16=145;const TAB_LEFT:u16=146;const TAB_RIGHT:u16=147;const INVERT:u16=148;const SAME_EXT:u16=149;const OPEN_WITH:u16=150;
    #[repr(C)]#[derive(Clone,Copy)]struct Point{x:i32,y:i32}
    #[repr(C)]struct CopyData{tag:usize,size:u32,data:*const c_void}
    #[repr(C)]struct TabHit{point:Point,flags:u32}
    const TAB_TRANSFER:usize=0x46535442;
    #[repr(C)]struct Rect{left:i32,top:i32,right:i32,bottom:i32}
    #[repr(C)]struct Msg{hwnd:H,message:u32,wparam:W,lparam:L,time:u32,pt:Point,private:u32}
    #[repr(C)]struct WndClass{style:u32,proc:Option<extern "system" fn(H,u32,W,L)->L>,cls:i32,wnd:i32,instance:H,icon:H,cursor:H,background:H,menu:*const u16,name:*const u16}
    #[repr(C)]struct Init{size:u32,classes:u32}
    #[repr(C)]struct Header{hwnd:H,id:W,code:i32}
    #[repr(C)]struct LvItem{mask:u32,item:i32,sub:i32,state:u32,state_mask:u32,text:*mut u16,text_max:i32,image:i32,param:L,indent:i32,group:i32,columns:u32,col:*mut u32,fmt:*mut i32,group_index:i32}
    #[repr(C)]struct Disp{hdr:Header,item:LvItem}
    #[repr(C)]struct Column{mask:u32,fmt:i32,cx:i32,text:*mut u16,text_max:i32,sub:i32,image:i32,order:i32,min:i32,default:i32,ideal:i32}
    #[repr(C)]struct ListNotify{hdr:Header,item:i32,sub:i32,new_state:u32,old_state:u32,changed:u32,point:Point,param:L}
    #[link(name="ole32")]extern "system"{fn CoInitializeEx(reserved:*mut c_void,flags:u32)->i32;fn CoUninitialize();}
    #[link(name="shlwapi")]extern "system"{fn SHAutoComplete(hwnd:H,flags:u32)->i32;}
    struct UiCom(bool);impl UiCom{fn init()->Self{Self(unsafe{CoInitializeEx(ptr::null_mut(),2)}>=0)}}impl Drop for UiCom{fn drop(&mut self){if self.0{unsafe{CoUninitialize();}}}}
    #[link(name="user32")]extern "system"{
        fn RegisterClassW(c:*const WndClass)->u16;fn CreateWindowExW(ex:u32,class:*const u16,title:*const u16,style:u32,x:i32,y:i32,w:i32,h:i32,parent:H,menu:H,instance:H,param:*mut c_void)->H;
        fn DefWindowProcW(h:H,m:u32,w:W,l:L)->L;fn ShowWindow(h:H,n:i32)->i32;fn UpdateWindow(h:H)->i32;fn DestroyWindow(h:H)->i32;
        fn GetMessageW(m:*mut Msg,h:H,min:u32,max:u32)->i32;fn TranslateMessage(m:*const Msg)->i32;fn DispatchMessageW(m:*const Msg)->L;fn PostQuitMessage(code:i32);
        fn SendMessageW(h:H,m:u32,w:W,l:L)->L;fn SetWindowTextW(h:H,text:*const u16)->i32;fn GetWindowTextLengthW(h:H)->i32;fn GetWindowTextW(h:H,text:*mut u16,n:i32)->i32;
        fn GetWindowRect(h:H,r:*mut Rect)->i32;fn ScreenToClient(h:H,p:*mut Point)->i32;fn SetCapture(h:H)->H;fn ReleaseCapture()->i32;fn WindowFromPoint(p:Point)->H;fn GetAncestor(h:H,flags:u32)->H;fn GetClassNameW(h:H,name:*mut u16,count:i32)->i32;fn SendMessageTimeoutW(h:H,m:u32,w:W,l:L,flags:u32,ms:u32,result:*mut usize)->L;
        fn MoveWindow(h:H,x:i32,y:i32,w:i32,ht:i32,repaint:i32)->i32;fn GetClientRect(h:H,r:*mut Rect)->i32;fn LoadCursorW(h:H,name:*const u16)->H;
        fn SetTimer(h:H,id:W,ms:u32,proc:usize)->W;fn KillTimer(h:H,id:W)->i32;fn GetKeyState(key:i32)->i16;fn SetFocus(h:H)->H;
        fn MessageBoxW(h:H,text:*const u16,title:*const u16,flags:u32)->i32;fn InvalidateRect(h:H,r:*const Rect,erase:i32)->i32;
        fn GetFocus()->H;fn EnableWindow(h:H,on:i32)->i32;fn GetCursorPos(p:*mut Point)->i32;
        fn CreatePopupMenu()->H;fn AppendMenuW(h:H,flags:u32,id:W,text:*const u16)->i32;fn TrackPopupMenu(h:H,flags:u32,x:i32,y:i32,res:i32,owner:H,rect:*const Rect)->i32;fn DestroyMenu(h:H)->i32;
        fn IsWindow(h:H)->i32;fn PeekMessageW(m:*mut Msg,h:H,min:u32,max:u32,remove:u32)->i32;fn IsDialogMessageW(h:H,m:*mut Msg)->i32;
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
        let font=super::win_visual::font();send(h,0x30,if font==0{(unsafe{GetStockObject(17)}) as W}else{font as W},1);Ok(h)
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
                    match req.nav{Nav::To(ref path)=>{
                        let absolute=req.model.nav.current().join(path);
                        if absolute.is_file(){let file=absolute.canonicalize()?;let parent=file.parent().ok_or_else(||io::Error::other("file has no parent"))?.to_owned();req.model.change(|n|n.navigate(&parent))?;req.model.selection.set(vec![file]);}
                        else{req.model.change(|n|n.navigate(path))?;}
                    },Nav::Back=>req.model.change(|n|n.back())?,Nav::Forward=>req.model.change(|n|n.forward())?,Nav::Up=>{let previous=req.model.nav.current().to_owned();req.model.change(|n|n.up())?;req.model.selection.set(vec![previous]);},Nav::Refresh=>{}}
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
    impl Worker{fn new(journal:Option<core::tasks::journal::Journal>)->Self{let (tx,requests)=mpsc::channel::<Work>();let (events,rx)=mpsc::channel();std::thread::spawn(move||while let Ok(w)=requests.recv(){let total=w.plans.len();let n=core::tasks::run_batch_journaled(w.plans,&w.cancel,w.guard_creation,journal.as_ref(),|n,r|{let _=events.send(TaskEvent::Item(n,r));},|b,t|{let _=events.send(TaskEvent::Progress(b,t));});if events.send(TaskEvent::Done(n,total)).is_err(){break;}});Self{tx,rx}}}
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
        clipboard_cut:Option<(u32,Vec<PathBuf>)>,task_cut:Option<(u32,Vec<PathBuf>)>,task_succeeded:Vec<PathBuf>,completion_feedback:Option<String>,session_path:Option<PathBuf>,persist_session:bool,other:Option<OtherPane>,spare_list:H,label_a:H,label_b:H,active_first:bool,split_stacked:bool,split_ratio:u8,split_max:bool,picker:Option<Picker>,picker_exit:i32,pending_name:Option<u16>,picker_saved_name:Option<OsString>,prefs:Preferences,prefs_path:Option<PathBuf>,home:bool,explicit_start:bool,miller:Vec<OtherPane>,miller_controls:[H;2],miller_labels:[H;2],preview_image:H,preview_label:H,preview_text:H,preview_bitmap:Option<super::win_preview::Bitmap>,preview_path:Option<PathBuf>,preview_worker:Option<super::win_preview::Worker>,preview_gen:u64,thumbnail_worker:Option<super::win_preview::Worker>,thumbnail_gen:u64,thumb_path:Option<PathBuf>,quick_look:bool,journal:Option<core::tasks::journal::Journal>,recycle_mode:bool,recycle_items:Vec<core::platform::RecycleItem>,recycle_rx:Option<Receiver<io::Result<Vec<core::platform::RecycleItem>>>>,restore_rx:Option<Receiver<io::Result<PathBuf>>>,address_edit:bool,palette_open:bool,palette_only:bool,palette_pending:bool,palette_query:H,palette_list:H,palette_choices:Vec<PaletteChoice>,tab_drag:Option<(usize,Point,bool)>,tab_transfer:Option<(usize,PathBuf,PathBuf,Instant,Vec<u8>)>,
    }
    #[derive(Clone)]enum PaletteChoice{Command(u16),Path(PathBuf)}
    const COMMANDS:&[core::navigation::CommandItem]=&[
        core::navigation::CommandItem{id:NEWFILE,label:"New file",keywords:"create 新建 文件"},
        core::navigation::CommandItem{id:NEWDIR,label:"New folder",keywords:"create 新建 文件夹"},
        core::navigation::CommandItem{id:HOME,label:"Home",keywords:"主页"},
        core::navigation::CommandItem{id:RECYCLE_BIN,label:"Recycle bin",keywords:"回收站"},
        core::navigation::CommandItem{id:VIEW_DETAILS,label:"Details view",keywords:"list 详细 列表"},
        core::navigation::CommandItem{id:VIEW_GRID,label:"Icon grid",keywords:"icons 网格 图标"},
        core::navigation::CommandItem{id:VIEW_COLUMNS,label:"Miller columns",keywords:"finder 多列"},
        core::navigation::CommandItem{id:VIEW_GALLERY,label:"Gallery",keywords:"preview 画廊"},
        core::navigation::CommandItem{id:SPLIT,label:"Toggle split pane",keywords:"双窗格 分屏"},
        core::navigation::CommandItem{id:SHAPE_EXPLORER,label:"Explorer shape",keywords:"资源管理器 形态"},
        core::navigation::CommandItem{id:SHAPE_FINDER,label:"Finder shape",keywords:"访达 形态"},
        core::navigation::CommandItem{id:SHAPE_STUDIO,label:"Studio shape",keywords:"工作室 形态"},
        core::navigation::CommandItem{id:PIN_PLACE,label:"Pin current folder",keywords:"favorite 收藏"},
        core::navigation::CommandItem{id:SETTINGS,label:"Settings",keywords:"设置"},
        core::navigation::CommandItem{id:HISTORY,label:"Operation history",keywords:"历史 任务"},
        core::navigation::CommandItem{id:RECOVERY,label:"Recovery records",keywords:"恢复 日志"},
        core::navigation::CommandItem{id:RESTORETAB,label:"Restore closed tab",keywords:"恢复 标签页"},
        core::navigation::CommandItem{id:NEW_WINDOW,label:"New window",keywords:"新建 窗口"},
        core::navigation::CommandItem{id:REFRESH,label:"Refresh folder",keywords:"刷新"},
        core::navigation::CommandItem{id:CHINESE,label:"Switch language",keywords:"language 中文 英文"},
    ];
    fn tr(chinese:bool,s:&str)->&str{
        if !chinese{return s;}match s{
            "New folder"=>"新建文件夹","New file"=>"新建文件","Copy"=>"复制","Cut"=>"剪切","Paste"=>"粘贴","Rename"=>"重命名","Recycle"=>"回收站","View"=>"视图","Split"=>"分屏","More"=>"更多","Open"=>"打开","Properties"=>"属性","Go"=>"前往","Path"=>"路径","Edit"=>"编辑","Home"=>"主页","Recycle Bin"=>"回收站","User folder"=>"用户目录","Desktop"=>"桌面","Downloads"=>"下载","Documents"=>"文档","Pictures"=>"图片","Videos"=>"视频","Music"=>"音乐","Name"=>"名称","Type"=>"类型","Size"=>"大小","Modified"=>"修改时间","Confirm"=>"确认","Cancel"=>"取消","Open file"=>"打开文件","Save as"=>"另存为","Select folder"=>"选择文件夹","Select path"=>"选择路径","Restore selected"=>"恢复所选项","Settings"=>"设置","Filter this folder"=>"筛选当前目录","Command / location / current folder"=>"命令 / 位置 / 当前目录","Run"=>"执行","Search"=>"查找","Folder"=>"文件夹","File"=>"文件",_=>s
        }
    }
    impl App{
        fn new(hwnd:H,start:&Path,self_test:bool,picker:Option<Picker>,explicit_start:bool)->io::Result<Self>{
            let mut buttons=Vec::new();for (id,label) in [
                (BACK,"Back"),(FORWARD,"Forward"),(UP,"Up"),(REFRESH,"Refresh"),(GO,"Go"),(NEWTAB,"+ Tab"),(CLOSETAB,"Close tab"),(RESTORETAB,"Restore tab"),
                (NEWFILE,"New file"),(NEWDIR,"New folder"),(RENAME,"Rename"),(GROUP,"Group"),(COPY,"Copy"),(CUT,"Cut"),(PASTE,"Paste"),(OPEN,"Open"),(DELETE,"Recycle"),(PERMANENT,"Delete..."),
                (PROPS,"Properties"),(PATHCOPY,"Copy path"),(UNDO,"Undo"),(HISTORY,"History"),(HIDDEN,"Hidden"),(RESTORESEL,"Restore selection"),(SORT,"Sort"),(VIEW,"View"),(CANCEL,"Cancel task"),(NEW_WINDOW,"New window"),(SETTINGS,"Settings"),(SPLIT,"Split"),(TO_OTHER_COPY,"Copy to pane"),(TO_OTHER_MOVE,"Move to pane"),(MORE,"More"),(CONFIRM_NAME,"Confirm"),(CANCEL_NAME,"Cancel"),(PICK_OK,"Select"),(PICK_CANCEL,"Cancel"),(HOME,"Home"),(PATH_MENU,"Path"),(RESTORE_RECYCLED,"Restore selected"),(CMD_PALETTE,"Search"),(CMD_RUN,"Run"),(CMD_CLOSE,"Cancel"),(EDIT_PATH,"Edit")
            ]{buttons.push((id,child(hwnd,id,"BUTTON",label,0x0b,0)?));}
            for id in BREADCRUMB..BREADCRUMB+6{buttons.push((id,child(hwnd,id,"BUTTON","",0x0b,0)?));}
            let palette_query=child(hwnd,CMD_QUERY,"EDIT","",0x80,0x200)?;
            let palette_list=child(hwnd,CMD_LIST,"LISTBOX","",1|0x100|0x00200000,0x200)?;
            unsafe{ShowWindow(palette_query,0);ShowWindow(palette_list,0);}
            send(palette_query,0x1501,1,ws("Command / location / current folder").as_ptr() as L);
            let tabs_control=child(hwnd,TAB,"SysTabControl32","",0,0)?;
            let address=child(hwnd,ADDRESS,"EDIT","",0x80,0x200)?;
            if !self_test{let _=unsafe{SHAutoComplete(address,0x10|0x10000000)};}
            let filter=child(hwnd,FILTER,"EDIT","",0x80,0x200)?;
            let name=child(hwnd,NAME,"EDIT","",0x80,0x200)?;
            let locations=child(hwnd,LOC,"LISTBOX","",1|0x00200000|0x100|0x10|0x40,0)?;
            send(locations,0x1a0,0,34);
            let list=child(hwnd,LIST,"SysListView32","",1|8|0x40|0x1000|0x00200000,0)?;
            let status=child(hwnd,0,"STATIC","Starting...",0,0)?;
            let spare_list=child(hwnd,LIST2,"SysListView32","",1|8|0x40|0x1000|0x00200000,0)?;
            let miller_controls=[child(hwnd,MILLER1,"SysListView32","",3|8|0x40|0x1000|0x00200000,0)?,child(hwnd,MILLER2,"SysListView32","",3|8|0x40|0x1000|0x00200000,0)?];
            let miller_labels=[child(hwnd,0,"STATIC","",0,0)?,child(hwnd,0,"STATIC","",0,0)?];
            for h in miller_controls{super::win_visual::apply_list(h);send(h,LVM+54,0,0x20|0x10000|0x4000);column(h,0,"Name",210);unsafe{ShowWindow(h,0);}}
            for h in miller_labels{unsafe{ShowWindow(h,0);}}
            let preview_image=child(hwnd,0,"STATIC","",0x0e|0x200,0)?;
            let preview_label=child(hwnd,0,"STATIC","",0,0)?;
            let preview_text=child(hwnd,0,"EDIT","",0x0004|0x0800|0x0040|0x00200000,0)?;
            for h in [preview_image,preview_label,preview_text]{unsafe{ShowWindow(h,0);}}
            let label_a=child(hwnd,0,"STATIC","",0,0)?;
            let label_b=child(hwnd,0,"STATIC","",0,0)?;
            unsafe{ShowWindow(spare_list,0);ShowWindow(label_a,0);ShowWindow(label_b,0);}
            super::win_visual::apply_list(spare_list);
            super::win_visual::apply_list(list);
            send(spare_list,LVM+54,0,0x20|0x10000|0x4000);
            for (i,label,width) in [(0,"Name",360),(1,"Type",100),(2,"Size",105),(3,"Modified",130)]{column(spare_list,i,label,width);}
            send(list,LVM+54,0,0x20|0x10000|0x4000);
            for (i,label,width) in [(0,"Name",360),(1,"Type",100),(2,"Size",105),(3,"Modified",130)]{column(list,i,label,width);}
            send(filter,0x1501,1,ws("Filter this folder").as_ptr() as L);
            send(name,0x1501,1,ws("Name for create / rename / group").as_ptr() as L);
            let location_paths=Vec::new();
            let session_path=if self_test||picker.is_some(){None}else{std::env::var_os("LOCALAPPDATA").map(|p|PathBuf::from(p).join("FileStudio").join("CoreAlpha").join("session.bin"))};
            let prefs_path=session_path.as_ref().map(|p|p.with_file_name("preferences.bin"));
            let prefs=prefs_path.as_ref().and_then(|p|Preferences::load(p).ok()).unwrap_or_default();
            let persist_session=session_path.as_ref().is_some_and(|p|p.is_file());
            let saved=if persist_session&&prefs.startup==Startup::LastSession&&!explicit_start{session_path.as_ref().and_then(|p|WindowSession::load(p).ok())}else{None};
            let tabs=saved.as_ref().map(|s|s.tabs.clone()).unwrap_or(Tabs::new(start)?);
            let journal=if picker.is_some(){None}else if self_test{Some(core::tasks::journal::Journal::new(start.join(".filestudio-test-journal")))}else{prefs_path.as_ref().and_then(|p|p.parent()).map(|p|core::tasks::journal::Journal::new(p.join("journal")))};
            let mut history=History::default();let mut unresolved=0usize;
            if let Some(j)=&journal{if let Ok(recovery)=j.load(){unresolved=recovery.pending.len()+recovery.unreadable;history.import_inspection_records(recovery.records);}}
            let worker=Worker::new(journal.clone());
            let mut app=Self{hwnd,c:Controls{tabs:tabs_control,address,filter,name,locations,list,status,buttons},tabs,locations:location_paths,entries:Rc::new(Vec::new()),browser:Browser::new(),worker,seq:0,loaded:false,loading:false,history,cancel:None,task_total:0,task_failed:0,task_error:None,filter_pending:false,clipboard_cut:None,task_cut:None,task_succeeded:Vec::new(),completion_feedback:None,session_path,persist_session,other:None,spare_list,label_a,label_b,active_first:true,split_stacked:false,split_ratio:50,split_max:false,picker,picker_exit:1,pending_name:None,picker_saved_name:None,prefs,prefs_path,home:false,explicit_start,miller:Vec::new(),miller_controls,miller_labels,preview_image,preview_label,preview_text,preview_bitmap:None,preview_path:None,preview_worker:None,preview_gen:0,thumbnail_worker:None,thumbnail_gen:0,thumb_path:None,quick_look:false,journal,recycle_mode:false,recycle_items:Vec::new(),recycle_rx:None,restore_rx:None,address_edit:false,palette_open:false,palette_only:false,palette_pending:false,palette_query,palette_list,palette_choices:Vec::new(),tab_drag:None,tab_transfer:None};
            if let Some(p)=&app.picker{
                set(app.button(PICK_OK),OsStr::new(p.label()));
                if p.mode==PickerMode::Save{set(app.c.name,&p.default_name);}
                set(hwnd,OsStr::new(&format!("File Studio • {}",p.label())));
            }
            if let Some(saved)=saved{app.restore_layout(saved);}
            app.apply_language();app.rebuild_locations();app.tab_labels();app.layout();
            if !self_test&&!explicit_start&&app.picker.is_none()&&app.prefs.startup==Startup::Home{app.show_home();}else{if !self_test&&!explicit_start&&app.prefs.startup==Startup::Folder{if let Some(p)=app.prefs.startup_folder.clone(){app.browse(Nav::To(p));}else{app.browse(Nav::Refresh);}}else{app.browse(Nav::Refresh);}}unsafe{DragAcceptFiles(hwnd,1);SetTimer(hwnd,1,40,0);}
            if unresolved>0{app.completion_feedback=Some(format!("{unresolved} unresolved recovery record(s). Open More > Recovery before repeating operations."));}
            Ok(app)
        }
        fn button(&self,id:u16)->H{self.c.buttons.iter().find(|(i,_)|*i==id).unwrap().1}
        fn status(&self,s:&str){set(self.c.status,OsStr::new(s));}
        fn error(&self,e:impl std::fmt::Display){self.status(&e.to_string());}
        fn save_preferences(&self)->io::Result<()>{if let Some(p)=&self.prefs_path{self.prefs.save(p)?;}Ok(())}
        fn apply_language(&self){
            for &(id,h) in &self.c.buttons{if id>=BREADCRUMB&&id<BREADCRUMB+6{continue;}let value=text(h).to_string_lossy().into_owned();let en=match id{NEWDIR=>"New folder",NEWFILE=>"New file",COPY=>"Copy",CUT=>"Cut",PASTE=>"Paste",RENAME=>"Rename",DELETE=>"Recycle",VIEW=>"View",SPLIT=>"Split",MORE=>"More",OPEN=>"Open",PROPS=>"Properties",GO=>"Go",PATH_MENU=>"Path",EDIT_PATH=>"Edit",HOME=>"Home",CONFIRM_NAME=>"Confirm",CANCEL_NAME|PICK_CANCEL=>"Cancel",CMD_PALETTE=>"Search",CMD_RUN=>"Run",CMD_CLOSE=>"Cancel",RESTORE_RECYCLED=>"Restore selected",_=>&value};set(h,OsStr::new(tr(self.prefs.chinese,en)));}
            send(self.c.filter,0x1501,1,ws(tr(self.prefs.chinese,"Filter this folder")).as_ptr() as L);
            for list in [self.c.list,self.spare_list]{for (i,label) in [(0,"Name"),(1,"Type"),(2,"Size"),(3,"Modified")]{let mut label=ws(tr(self.prefs.chinese,label));let mut c:Column=unsafe{std::mem::zeroed()};c.mask=4;c.text=label.as_mut_ptr();send(list,LVM+96,i as W,&c as *const _ as L);}}
        }
        fn rebuild_locations(&mut self){
            send(self.c.locations,0x184,0,0);self.locations.clear();
            let chinese=self.prefs.chinese;let mut add=|label:&str,path:PathBuf|{send(self.c.locations,0x180,0,ws(tr(chinese,label)).as_ptr() as L);self.locations.push(path);};
            if self.picker.is_none(){add("Home",PathBuf::new());add("Recycle Bin",PathBuf::from("::recycle"));}
            for p in &self.prefs.favorites{let name=core::navigation::path_name(p).to_string_lossy();add(&format!("★ {name}"),p.clone());}
            for loc in core::platform::locations(){add(if loc.label=="Home"{"User folder"}else{loc.label},loc.path);}
            if let Ok(volumes)=core::platform::volumes(){for v in volumes{let label=match v.free{Some(f)=>format!("Disk {}  {:.0} GB free",v.root.display(),f as f64/(1024.*1024.*1024.)),None=>format!("Drive {}",v.root.display())};add(&label,v.root);}}
        }
        fn show_home(&mut self){
            if self.picker.is_some(){return;}
            self.capture();self.recycle_mode=false;self.recycle_rx=None;self.home=true;self.loading=false;self.browser.latest.fetch_add(1,Ordering::AcqRel);
            self.seq=self.browser.latest.load(Ordering::Acquire);
            let mut paths=self.prefs.favorites.clone();paths.extend(self.locations.iter().filter(|p|p.is_absolute()).cloned());if self.prefs.remember_recent{paths.extend(self.prefs.recent.iter().cloned());}
            let mut entries=Vec::new();let mut seen=std::collections::HashSet::new();
            for p in paths{if !seen.insert(p.clone()){continue;}if let Ok(e)=core::properties(&p){entries.push(e);}}
            self.entries=Rc::new(entries);self.loaded=true;set(self.c.address,OsStr::new("Home"));set(self.c.filter,OsStr::new(""));self.filter_pending=false;
            self.tabs.current_mut().state.filter.clear();self.render();self.layout();
        }

        fn show_recycle(&mut self){
            if self.picker.is_some()||self.restore_rx.is_some()||self.cancel.is_some(){return;}
            if self.other.is_some(){let _=self.split();}
            for c in self.miller.drain(..){clear_list(c.list);}self.quick_look=false;
            self.capture();self.home=false;self.recycle_mode=true;self.loaded=false;self.loading=false;
            self.browser.latest.fetch_add(1,Ordering::AcqRel);self.seq=self.browser.latest.load(Ordering::Acquire);self.clear();
            self.recycle_items.clear();set(self.c.address,OsStr::new("Recycle Bin"));set(self.c.filter,OsStr::new(""));self.filter_pending=false;
            let (tx,rx)=mpsc::channel();std::thread::spawn(move||{let _=tx.send(core::platform::recycle_items());});self.recycle_rx=Some(rx);
            self.status("Reading Windows Recycle Bin…");self.layout();
        }
        fn selected_recycled(&self)->Vec<core::platform::RecycleItem>{
            selected_indices(self.c.list).into_iter().filter_map(|i|self.recycle_items.get(i as usize).cloned()).collect()
        }
        fn render_recycle(&mut self){
            let entries=Rc::new(self.recycle_items.iter().map(|i|Entry{path:i.original.clone(),name:OsString::from(format!("{}  •  {}",core::navigation::path_name(&i.original).to_string_lossy(),i.original.parent().unwrap_or(Path::new("")).display())),kind:if i.directory{Kind::Directory}else{Kind::File},size:i.size,modified:i.deleted,readonly:true,hidden:false}).collect::<Vec<_>>());
            self.entries=entries.clone();self.loaded=true;
            send(self.c.list,LVM+142,1,0);DISPLAY.with(|d|{d.borrow_mut().insert(self.c.list,Display{indices:(0..entries.len()).collect(),entries});});
            set_selected(self.c.list,-1,0);send(self.c.list,LVM+47,self.recycle_items.len(),0);unsafe{InvalidateRect(self.c.list,ptr::null(),1);}
            self.status(&format!("{} restorable items • Original locations are shown",self.recycle_items.len()));self.layout();
        }
        fn restore_selected(&mut self)->io::Result<()>{
            if self.restore_rx.is_some()||self.cancel.is_some(){return Err(io::Error::other("File task in progress"));}
            let items=self.selected_recycled();
            if items.len()!=1{return Err(io::Error::other("Select exactly one recycled item"));}
            let item=items.into_iter().next().unwrap();
            if msg(self.hwnd,"Restore recycled item",&format!("Restore to {}? Existing files will not be replaced.",item.original.display()),0x24)!=6{return Ok(());}
            let (tx,rx)=mpsc::channel();std::thread::spawn(move||{let _=tx.send(core::platform::restore_recycle(&item.id,&item.original));});self.restore_rx=Some(rx);self.status("Restoring through Windows Shell…");Ok(())
        }
        fn layout(&self){
            let mut r=Rect{left:0,top:0,right:0,bottom:0};unsafe{GetClientRect(self.hwnd,&mut r);}
            let width=r.right.max(560);let height=r.bottom.max(390);let left=198;let pad=12;
            // Progressive disclosure: no full-width name editor or dozens of always-on actions.
            for &(_,h) in &self.c.buttons{unsafe{ShowWindow(h,0);}}
            let show=|id,x,y,w,h|{let button=self.button(id);place(button,x,y,w,h);unsafe{ShowWindow(button,5);}};
            let picking=self.picker.is_some();
            let studio=!picking&&!self.recycle_mode&&self.prefs.shape==Shape::Studio;
            let tabs_visible=!picking;
            unsafe{ShowWindow(self.c.tabs,tabs_visible as i32*5);}
            if tabs_visible {
                place(self.c.tabs,pad,7,width-95,34);show(NEWTAB,width-77,7,30,30);show(CLOSETAB,width-42,7,30,30);
                set(self.button(NEWTAB),OsStr::new("+"));set(self.button(CLOSETAB),OsStr::new("×"));
            }
            let nav_y=if tabs_visible{48}else{12};
            let mut x=pad;
            for (id,label) in [(BACK,"‹"),(FORWARD,"›"),(UP,"↑"),(REFRESH,"⟳"),(HOME,"⌂")]{
                if picking&&id==HOME{continue;}set(self.button(id),OsStr::new(label));show(id,x,nav_y,34,31);x+=39;
            }
            let fw=if width>820{210}else{130};
            show(PATH_MENU,x,nav_y,42,31);set(self.button(PATH_MENU),OsStr::new("…"));x+=47;
            let address_w=width-x-fw-62;let edit=self.address_edit||self.home||self.recycle_mode||self.loading;
            unsafe{ShowWindow(self.c.address,edit as i32*5);}
            if edit{place(self.c.address,x,nav_y,address_w,31);show(GO,width-fw-56,nav_y,40,31);}else{
                let crumbs=core::navigation::crumbs(self.tabs.current().nav.current());let n=crumbs.len().min(6).min((address_w/55).max(1) as usize);let start=crumbs.len().saturating_sub(n);let mut remaining=address_w;
                for (j,p) in crumbs.iter().skip(start).enumerate(){let display=core::platform::shell_path(p);let label=core::navigation::path_name(&display).to_string_lossy();let label=if label.is_empty(){display.to_string_lossy().into_owned()}else{label.into_owned()};let count=(n-j) as i32;let desired=(label.chars().count() as i32*8+25).clamp(45,155);let w=if count==1{remaining}else{desired.min((remaining-42*(count-1)).max(40))};set(self.button(BREADCRUMB+j as u16),OsStr::new(&format!("{label} ›")));show(BREADCRUMB+j as u16,x,nav_y,w.max(20),31);x+=w+3;remaining-=w+3;}
                show(EDIT_PATH,width-fw-56,nav_y,40,31);
            }
            place(self.c.filter,width-fw-pad,nav_y,fw,31);
            let action_y=nav_y+44;x=pad;
            if self.recycle_mode{show(RESTORE_RECYCLED,pad,action_y,154,30);show(REFRESH,pad+164,action_y,78,30);}else if !picking&&!studio{
                for (id,label,ww) in [(NEWDIR,"New folder",92),(COPY,"Copy",62),(CUT,"Cut",50),(PASTE,"Paste",62),(RENAME,"Rename",76),(DELETE,"Recycle",73),(VIEW,"View",62),(SPLIT,"Split",59),(MORE,"More",60)] {
                    if x+ww>width-pad&&id!=MORE{continue;}
                    set(self.button(id),OsStr::new(tr(self.prefs.chinese,label)));show(id,x,action_y,ww,30);x+=ww+7;
                }
            }else if picking{
                show(NEWDIR,pad,action_y,96,30);show(VIEW,pad+104,action_y,66,30);
            }else{
                show(NEWDIR,pad,action_y,96,30);show(VIEW,pad+104,action_y,66,30);show(SPLIT,pad+177,action_y,62,30);show(MORE,pad+246,action_y,67,30);show(CMD_PALETTE,pad+320,action_y,70,30);
            }
            let naming=self.pending_name.is_some();
            let saving=self.picker.as_ref().is_some_and(|p|p.mode==PickerMode::Save);
            let footer=if picking||naming||studio{76}else{34};
            unsafe{ShowWindow(self.c.name,(naming||saving) as i32*5);}
            if naming{
                place(self.c.name,pad,height-67,width-205,30);show(CONFIRM_NAME,width-183,height-67,82,30);show(CANCEL_NAME,width-94,height-67,82,30);
            }else if picking{
                if saving{place(self.c.name,pad,height-67,width-246,32);}
                show(PICK_OK,width-224,height-67,128,32);show(PICK_CANCEL,width-89,height-67,77,32);
            }
            if studio&&!naming{
                let count=self.current_paths().len();if count>0{let mut x=left+pad;for (id,ww) in [(OPEN,68),(COPY,66),(CUT,54),(RENAME,76),(DELETE,77),(PROPS,84)]{if x+ww>width-pad{break;}show(id,x,height-67,ww,32);x+=ww+8;}}
                else{show(PASTE,left+pad,height-67,68,32);}
            }
            let top=action_y+43;let available=height-top-footer;
            place(self.c.locations,pad,top,left-10,available);
            let x=left+pad;let w=width-x-pad;
            place(self.c.status,pad,height-27,width-2*pad,23);
            let current_view=if self.recycle_mode{View::Details}else{self.tabs.current().state.view};
            for h in self.miller_controls.into_iter().chain(self.miller_labels){unsafe{ShowWindow(h,0);}}
            for h in [self.preview_image,self.preview_label,self.preview_text]{unsafe{ShowWindow(h,0);}}
            if let Some(o)=&self.other{
                unsafe{ShowWindow(self.label_a,5);ShowWindow(self.label_b,5);ShowWindow(o.list,5);}
                let (first,second)=if self.active_first{(self.c.list,o.list)}else{(o.list,self.c.list)};
                if self.split_stacked{
                    let h=(available-8)*self.split_ratio as i32/100;place(self.label_a,x,top,w,22);place(first,x,top+24,w,h-24);
                    place(self.label_b,x,top+h+8,w,22);place(second,x,top+h+32,w,available-h-32);
                    for l in [first,second]{send(l,LVM+30,0,(w-340).max(140) as L);}
                }else{
                    let a=(w-8)*self.split_ratio as i32/100;let b=w-a-8;place(self.label_a,x,top,a,22);place(first,x,top+24,a,available-24);
                    place(self.label_b,x+a+8,top,b,22);place(second,x+a+8,top+24,b,available-24);
                    for l in [first,second]{send(l,LVM+30,0,(a-220).max(120) as L);send(l,LVM+30,1,80);send(l,LVM+30,2,85);send(l,LVM+30,3,90);}
                }
                self.pane_labels();
                if self.split_max{unsafe{ShowWindow(o.list,0);ShowWindow(self.label_a,0);ShowWindow(self.label_b,0);}place(self.c.list,x,top,w,available);}
            }else{
                unsafe{ShowWindow(self.label_a,0);ShowWindow(self.label_b,0);ShowWindow(self.spare_list,0);}
                if current_view==View::Columns&&!self.home&&!picking{
                    let n=self.miller.len().min(if w<500{1}else{2});let cw=(w/(n as i32+1)).min(240);
                    let mut offset=x;
                    for (i,column) in self.miller.iter().skip(self.miller.len()-n).enumerate(){
                        let label=self.miller_labels[i];let title=core::navigation::path_name(column.tabs.current().nav.current()).to_string_lossy();
                        set(label,OsStr::new(&format!("{}{}",title,if column.loading{" …"}else{""})));
                        place(label,offset+6,top,cw-8,24);place(column.list,offset,top+27,cw-8,available-27);
                        send(column.list,LVM+30,0,(cw-12) as L);unsafe{ShowWindow(label,5);ShowWindow(column.list,5);}offset+=cw;
                    }
                    place(self.c.list,offset,top+27,(x+w-offset).max(130),available-27);
                    send(self.c.list,LVM+30,0,(x+w-offset-10).max(100) as L);
                }else if (current_view==View::Gallery||self.quick_look)&&!self.home&&!picking{
                    let preview_width=if current_view==View::Gallery{(w*57/100).max(230)}else{(w/2).max(210)};
                    let list_width=(w-preview_width-10).max(140);
                    place(self.c.list,x,top,list_width,available);send(self.c.list,LVM+30,0,(list_width-24).max(120) as L);
                    let px=x+list_width+10;
                    place(self.preview_label,px+8,top+4,preview_width-16,45);
                    place(self.preview_image,px+8,top+56,preview_width-16,(available*65/100).max(60));
                    place(self.preview_text,px+8,top+56,preview_width-16,available-64);
                    unsafe{ShowWindow(self.preview_label,5);ShowWindow(self.preview_image,self.preview_bitmap.is_some() as i32*5);ShowWindow(self.preview_text,self.preview_bitmap.is_none() as i32*5);}
                }else{place(self.c.list,x,top,w,available);send(self.c.list,LVM+30,0,(w-340).max(160) as L);}
            }

            if self.other.is_some()&&!picking{
                // Cross-pane actions live in the More menu; no extra permanent bar.
                unsafe{EnableWindow(self.button(TO_OTHER_COPY),1);EnableWindow(self.button(TO_OTHER_MOVE),1);}
            }
            unsafe{ShowWindow(self.palette_query,self.palette_open as i32*5);ShowWindow(self.palette_list,self.palette_open as i32*5);}
            if self.palette_open{
                // Replace the content temporarily instead of floating over active files.
                for h in [self.c.list,self.spare_list,self.preview_image,self.preview_text,self.preview_label,self.label_a,self.label_b]{unsafe{ShowWindow(h,0);}}
                for h in self.miller_controls.into_iter().chain(self.miller_labels){unsafe{ShowWindow(h,0);}}
                place(self.palette_query,left+pad,top,w,33);place(self.palette_list,left+pad,top+41,w,(available-86).max(80));show(CMD_RUN,width-170,height-footer-36,73,30);show(CMD_CLOSE,width-91,height-footer-36,79,30);
            }else{unsafe{ShowWindow(self.c.list,5);}}
            if self.cancel.is_some()&&!picking{show(CANCEL,width-111,height-27,99,23);}
        }
        fn palette(&mut self,only:bool){
            if self.picker.is_some()||self.recycle_mode{return;}
            self.palette_open=true;self.palette_only=only;set(self.palette_query,OsStr::new(""));self.refresh_palette();self.layout();unsafe{SetFocus(self.palette_query);}
        }
        fn refresh_palette(&mut self){
            let query=text(self.palette_query).to_string_lossy().into_owned();let only=self.palette_only||query.trim_start().starts_with('>');
            self.palette_choices.clear();send(self.palette_list,0x184,0,0);
            let mut add=|label:&str,choice:PaletteChoice|{send(self.palette_list,0x180,0,ws(label).as_ptr() as L);self.palette_choices.push(choice);};
            for c in core::navigation::match_commands(COMMANDS,&query){add(&format!("Command  •  {}",c.label),PaletteChoice::Command(c.id));}
            if !only{
                let q=query.trim().to_lowercase();
                let mut paths=self.prefs.favorites.clone();paths.extend(self.prefs.recent.iter().cloned());paths.extend(self.locations.iter().filter(|p|p.is_absolute()).cloned());
                paths.extend(self.entries.iter().filter(|e|e.name.to_string_lossy().to_lowercase().contains(&q)).take(30).map(|e|e.path.clone()));
                let mut seen=std::collections::HashSet::new();
                for p in paths.into_iter().filter(|p|p.to_string_lossy().to_lowercase().contains(&q)).take(48){if seen.insert(p.clone()){add(&format!("Location  •  {}",core::platform::shell_path(&p).display()),PaletteChoice::Path(p));}}
                if Path::new(&query).is_absolute(){add(&format!("Go to  •  {query}"),PaletteChoice::Path(PathBuf::from(&query)));}
            }
            if !self.palette_choices.is_empty(){send(self.palette_list,0x186,0,0);}
        }
        fn close_palette(&mut self){self.palette_open=false;self.palette_pending=false;self.layout();unsafe{SetFocus(self.c.list);}}
        fn run_palette(&mut self)->io::Result<()>{
            let i=send(self.palette_list,0x188,0,0);
            if i<0{return Err(io::Error::other("Select a command or location"));}
            let choice=self.palette_choices.get(i as usize).cloned().ok_or_else(||io::Error::other("Palette selection expired"))?;
            self.close_palette();match choice{PaletteChoice::Command(id)=>{if matches!(id,NEWFILE|NEWDIR|RENAME|GROUP){self.begin_name(id)}else{self.command(id)}},PaletteChoice::Path(p)=>{self.browse(Nav::To(p));Ok(())}}
        }
        fn tab_labels(&self){
            #[repr(C)]struct TcItem{mask:u32,state:u32,state_mask:u32,text:*mut u16,max:i32,image:i32,param:isize}
            send(self.c.tabs,0x1309,0,0);
            for (i,t) in self.tabs.tabs.iter().enumerate(){
                let label=t.title.clone().unwrap_or_else(||t.nav.current().file_name().map(OsStr::to_owned).unwrap_or_else(||core::platform::shell_path(t.nav.current()).into_os_string()));
                let mut label=ws(&format!("{}{}{}",if t.pinned{"• "}else{""},t.group.as_ref().map(|g|format!("[{}] ",g.to_string_lossy())).unwrap_or_default(),label.to_string_lossy()));
                let item=TcItem{mask:1,state:0,state_mask:0,text:label.as_mut_ptr(),max:0,image:-1,param:0};
                send(self.c.tabs,0x133e,i,&item as *const _ as L);
            }
            send(self.c.tabs,0x130c,self.tabs.active,0);
        }
        fn begin_name(&mut self,id:u16)->io::Result<()>{
            self.ready()?;
            let initial=if id==RENAME{self.one()?.file_name().unwrap_or(OsStr::new("")).to_owned()}else if id==GROUP_TAB{self.tabs.current().group.clone().unwrap_or_default()}else if id==RENAME_TAB{self.tabs.current().title.clone().unwrap_or_default()}else{OsString::new()};
            if self.picker.as_ref().is_some_and(|p|p.mode==PickerMode::Save){self.picker_saved_name=Some(text(self.c.name));}self.pending_name=Some(id);set(self.c.name,&initial);self.layout();unsafe{SetFocus(self.c.name);};send(self.c.name,0xb1,0,-1);
            self.status(match id{NEWFILE=>"Enter a file name including its extension",NEWDIR=>"Enter a folder name",RENAME=>"Enter a new name",_=>"Enter a folder name for the selected items"});
            Ok(())
        }
        fn pick(&mut self)->io::Result<()>{
            let p=self.picker.as_ref().ok_or_else(||io::Error::other("not a picker window"))?;
            self.ready()?;
            let mut selected=self.current_paths();
            if p.mode==PickerMode::Save{selected.clear();}
            let s=p.choose(self.tabs.current().nav.current(),&selected,&text(self.c.name))?;
            if s.existing_save_target&&msg(self.hwnd,"Confirm save target",&format!("Use existing file {} as save target? The calling app controls writing.",s.paths[0].display()),0x34)!=6{return Ok(());}
            p.write_result(&s)?;self.picker_exit=0;unsafe{DestroyWindow(self.hwnd);}Ok(())
        }
        fn capture(&mut self){if !self.loaded||self.home||self.recycle_mode{return;}let paths=selected_indices(self.c.list).into_iter().filter_map(|i|row_at(self.c.list,i)).map(|e|e.path).collect::<Vec<_>>();let tab=self.tabs.current_mut();tab.selection.set(paths);tab.state.scroll=send(self.c.list,LVM+39,0,0).max(0) as usize;}
        fn clear(&mut self){self.loaded=false;self.entries=Rc::new(Vec::new());clear_list(self.c.list);}
        fn browse(&mut self,nav:Nav){self.capture();self.address_edit=false;self.home=false;self.recycle_mode=false;self.recycle_rx=None;self.seq=self.browser.request(self.tabs.active,self.tabs.current().clone(),nav);self.loading=true;self.clear();self.status("Loading folder...");}
        fn render(&mut self){
            if !self.loaded{return;}if self.recycle_mode{self.render_recycle();return;}
            let view=self.tabs.current().state.view;
            send(self.c.list,LVM+142,match view{View::Grid|View::Gallery=>0,View::List|View::Columns=>3,_=>1},0);
            if matches!(view,View::Grid|View::Gallery){send(self.c.list,LVM+53,0,((112u32<<16)|130) as L);}
            let entries=if let Some(p)=&self.picker{Rc::new(self.entries.iter().filter(|e|e.kind==Kind::Directory||((p.mode!=PickerMode::Folder)&&p.matches(&e.path))).cloned().collect())}else{self.entries.clone()};
            let count=render_list(self.c.list,&entries,self.tabs.current());
            self.status(&format!("{}{} visible / {} items",if self.home{"Home • "}else{""},count,self.entries.len()));self.pane_labels();
            self.sync_miller();self.schedule_thumbnails();self.layout();
        }
        fn sync_miller(&mut self){
            if self.tabs.current().state.view!=View::Columns||self.other.is_some()||self.home||self.recycle_mode||self.picker.is_some(){
                for c in self.miller.drain(..){clear_list(c.list);}return;
            }
            let current=self.tabs.current().nav.current().to_owned();
            let mut wanted=current.ancestors().skip(1).take(2).map(Path::to_owned).collect::<Vec<_>>();wanted.reverse();
            let mut old=std::mem::take(&mut self.miller);let mut next=Vec::new();
            for (i,path) in wanted.iter().enumerate(){
                let selected=wanted.get(i+1).unwrap_or(&current).clone();
                if let Some(index)=old.iter().position(|c|c.tabs.current().nav.current()==path){
                    let mut c=old.remove(index);c.tabs.current_mut().selection.set(vec![selected]);if c.loaded{render_list(c.list,&c.entries,c.tabs.current());}next.push(c);
                }else{
                    let Some(handle)=self.miller_controls.iter().copied().find(|h|!next.iter().any(|c:&OtherPane|c.list==*h)&&!old.iter().any(|c|c.list==*h&&wanted.contains(&c.tabs.current().nav.current().to_owned())))else{continue;};
                    if let Some(j)=old.iter().position(|c|c.list==handle){let c=old.remove(j);clear_list(c.list);}
                    if let Ok(mut tabs)=Tabs::new(path){tabs.current_mut().state.view=View::List;tabs.current_mut().selection.set(vec![selected]);let mut c=OtherPane{list:handle,tabs,entries:Rc::new(Vec::new()),browser:Browser::new(),seq:0,loaded:false,loading:false,error:None};c.refresh();next.push(c);}
                }
            }
            for c in old{clear_list(c.list);}self.miller=next;
        }
        fn schedule_thumbnails(&mut self){
            let view=self.tabs.current().state.view;
            if !matches!(view,View::Grid|View::Gallery)||self.home||self.recycle_mode||self.picker.is_some(){self.thumbnail_worker=None;self.thumb_path=None;return;}
            let path=self.tabs.current().nav.current().to_owned();
            if self.thumb_path.as_ref()==Some(&path){return;}
            self.thumb_path=Some(path);
            let requests=visible_entries(self.c.list).into_iter().filter(|e|e.kind==Kind::File&&super::win_preview::local_image(&e.path)&&!super::win_visual::has_thumbnail(&e.path)).take(48).map(|e|super::win_preview::Request{path:e.path,thumbnail:true,width:64,height:64}).collect::<Vec<_>>();
            if requests.is_empty(){return;}
            let worker=self.thumbnail_worker.get_or_insert_with(super::win_preview::Worker::new);self.thumbnail_gen=worker.request(requests);
        }
        fn preview_tick(&mut self){
            let enabled=self.other.is_none()&&!self.home&&!self.recycle_mode&&self.picker.is_none()&&(self.quick_look||self.tabs.current().state.view==View::Gallery);
            if !enabled{if self.preview_path.is_some(){self.preview_path=None;send(self.preview_image,0x172,0,0);self.preview_bitmap=None;self.preview_worker=None;}return;}
            let selected=if send(self.c.list,LVM+50,0,0)==1{selected_indices(self.c.list).first().and_then(|i|row_at(self.c.list,*i))}else{None};
            let next=selected.as_ref().map(|e|e.path.clone());
            if self.preview_path!=next{
                self.preview_path=next;send(self.preview_image,0x172,0,0);self.preview_bitmap=None;self.preview_worker=None;
                if let Some(e)=selected{
                    let caption=format!("{}\n{:?} • {}",e.name.to_string_lossy(),e.kind,format_size(e.size));set(self.preview_label,OsStr::new(&caption));
                    if e.kind==Kind::File&&super::win_preview::local_image(&e.path){
                        set(self.preview_text,OsStr::new("Loading image…"));
                        let worker=super::win_preview::Worker::new();self.preview_gen=worker.request(vec![super::win_preview::Request{path:e.path,thumbnail:false,width:440,height:330}]);self.preview_worker=Some(worker);
                    }else{
                        let summary=format!("{}\r\n\r\n{}",e.path.display(),if e.kind==Kind::File{super::win_preview::text_preview(&e.path).unwrap_or_else(||"No basic preview available for this file type.".into())}else{"Folder".into()});
                        set(self.preview_text,OsStr::new(&summary));
                    }
                }else{set(self.preview_label,OsStr::new("Preview"));set(self.preview_text,OsStr::new("Select a file to preview."));}
                self.layout();
            }
            let result=self.preview_worker.as_ref().and_then(|w|w.rx.try_recv().ok());
            if let Some(r)=result{if r.generation==self.preview_gen&&self.preview_path.as_ref()==Some(&r.request.path){match r.bitmap{Ok(bitmap)=>{send(self.preview_image,0x172,0,bitmap.0);self.preview_bitmap=Some(bitmap);},Err(e)=>set(self.preview_text,OsStr::new(&e.to_string()))}self.layout();}}
        }
        fn pane_labels(&self){
            if let Some(o)=&self.other{
                let active=format!("Active: {}",core::platform::shell_path(self.tabs.current().nav.current()).display());
                let other=format!("{}{}",core::platform::shell_path(o.tabs.current().nav.current()).display(),if o.loading{" (loading)".into()}else{o.error.as_ref().map(|s|format!(" ({s})")).unwrap_or_default()});
                let (a,b)=if self.active_first{(active,other)}else{(other,active)};set(self.label_a,OsStr::new(&a));set(self.label_b,OsStr::new(&b));
            }
        }
        fn save_layout(&mut self)->io::Result<()>{
            self.capture();if let Some(o)=self.other.as_mut(){o.capture();}
            let path=self.session_path.as_ref().ok_or_else(||io::Error::other("Settings path unavailable"))?;
            WindowSession{tabs:self.tabs.clone(),other:self.other.as_ref().map(|o|o.tabs.clone()),active_first:self.active_first,stacked:self.split_stacked,ratio:self.split_ratio}.save(path)
        }
        fn restore_layout(&mut self,saved:WindowSession){
            if let Some(o)=self.other.take(){self.spare_list=o.list;clear_list(o.list);unsafe{ShowWindow(o.list,0);}}
            self.tabs=saved.tabs;self.active_first=saved.active_first;self.split_stacked=saved.stacked;self.split_ratio=saved.ratio;self.split_max=false;self.loaded=false;
            if let Some(tabs)=saved.other{let mut o=OtherPane{list:self.spare_list,tabs,entries:Rc::new(Vec::new()),browser:Browser::new(),seq:0,loaded:false,loading:false,error:None};o.refresh();self.other=Some(o);}
            self.tab_labels();self.layout();
        }
        fn split(&mut self)->io::Result<()>{
            self.split_max=false;
            self.quick_look=false;for c in self.miller.drain(..){clear_list(c.list);}
            if let Some(o)=self.other.take(){self.spare_list=o.list;clear_list(o.list);unsafe{ShowWindow(o.list,0);}self.active_first=true;self.sync_miller();self.layout();return Ok(());}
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
        fn ready(&self)->io::Result<()> {if self.recycle_mode{return Err(io::Error::other("This is a virtual recycle view"));}if self.home{return Err(io::Error::other("Choose a physical folder first"));}if self.loading||!self.loaded{return Err(io::Error::other("Wait for current folder to load"));}if self.cancel.is_some(){return Err(io::Error::other("A file task is already running"));}Ok(())}
        fn start(&mut self,plans:Vec<Plan>)->io::Result<()>{
            self.ready()?;if plans.is_empty(){return Err(io::Error::other("No items selected"));}
            let cancel=Cancel::default();self.task_total=plans.len();self.task_failed=0;self.task_error=None;self.task_succeeded.clear();
            let guard_creation=plans.len()>1&&plans.first().is_some_and(|p|p.action==Action::CreateDir);
            self.worker.tx.send(Work{plans,cancel:cancel.clone(),guard_creation}).map_err(|_|io::Error::other("Task worker unavailable"))?;
            self.cancel=Some(cancel);self.layout();self.status(&format!("Task: 0 / {}",self.task_total));Ok(())
        }
        fn batch(&self,action:Action,paths:Vec<PathBuf>,dest:Option<&Path>,recursive:bool)->io::Result<Vec<Plan>>{
            paths.into_iter().map(|p|{let target=match dest{Some(d)=>Some(d.join(p.file_name().ok_or_else(||io::Error::other("Invalid source name"))?)),None=>None};let mut plan=Plan::existing(action,p,target)?;plan.recursive=recursive;Ok(plan)}).collect()
        }
        fn switch(&mut self,index:usize)->io::Result<()>{self.capture();self.tabs.activate(index)?;self.loaded=false;self.browse(Nav::Refresh);Ok(())}
        fn command(&mut self,id:u16)->io::Result<()>{
            if self.tab_transfer.is_some()&&matches!(id,TAB|NEWTAB|CLOSETAB|RESTORETAB|CLOSE_OTHERS|DUP_TAB|TAB_LEFT|TAB_RIGHT|MOVE_TAB_WINDOW|MOVE_PANE_TAB|SPLIT|SWAP_PANES){return Err(io::Error::other("Wait for tab transfer acknowledgement"));}
            if (BREADCRUMB..BREADCRUMB+6).contains(&id){let crumbs=core::navigation::crumbs(self.tabs.current().nav.current());let visible=crumbs.len().min(6);let mut r=Rect{left:0,top:0,right:0,bottom:0};unsafe{GetClientRect(self.hwnd,&mut r);}let width=r.right.max(560);let fw=if width>820{210}else{130};let address_w=width-(12+39*(if self.picker.is_some(){4}else{5})+47)-fw-62;let n=visible.min((address_w/55).max(1) as usize);if let Some(p)=crumbs.get(crumbs.len().saturating_sub(n)+(id-BREADCRUMB) as usize){self.browse(Nav::To(p.clone()));}return Ok(());}
            if self.recycle_mode&&!matches!(id,HOME|BACK|FORWARD|UP|REFRESH|GO|LOC|TAB|NEWTAB|CLOSETAB|RECYCLE_BIN|RESTORE_RECYCLED|PROPS|PATH_MENU){return Err(io::Error::other("Use Restore in the recycle view"));}
            if self.picker.is_some()&&!matches!(id,BACK|FORWARD|UP|REFRESH|GO|LOC|OPEN|NEWFILE|NEWDIR|VIEW|CONFIRM_NAME|CANCEL_NAME|PICK_OK|PICK_CANCEL|HIDDEN|SORT|PROPS|PATH_MENU|VIEW_DETAILS|VIEW_LIST|VIEW_GRID|EDIT_PATH){return Err(io::Error::other("action is unavailable in picker mode"));}
            if matches!(id,NEWFILE|NEWDIR|RENAME|GROUP)&&self.pending_name.is_none()&&text(self.c.name).is_empty(){return self.begin_name(id);}
            match id{
                EDIT_PATH=>{self.address_edit=true;self.layout();unsafe{SetFocus(self.c.address);};send(self.c.address,0xb1,0,-1);}
                CMD_PALETTE|CMD_ONLY=>self.palette(id==CMD_ONLY),
                CMD_RUN=>self.run_palette()?,
                CMD_CLOSE=>self.close_palette(),
                CHINESE=>{self.prefs.chinese=!self.prefs.chinese;self.save_preferences()?;self.apply_language();self.rebuild_locations();self.layout();}
                SELECT_TYPE=>{let p=self.one()?;let kind=core::properties(&p)?.kind;let paths=visible_entries(self.c.list).into_iter().filter(|e|e.kind==kind).map(|e|e.path).collect::<Vec<_>>();self.tabs.current_mut().selection.set(paths);self.render();}
                OPEN_NEW_TAB=>{let p=self.one()?;if !p.is_dir(){return Err(io::Error::other("Select a folder"));}self.capture();self.tabs.add(&p)?;self.loaded=false;self.browse(Nav::Refresh);}
                OPEN_OTHER=>{let p=self.one()?;if !p.is_dir(){return Err(io::Error::other("Select a folder"));}if self.other.is_none(){self.split()?;}self.activate_other();self.browse(Nav::To(p));}
                RECYCLE_BIN=>self.show_recycle(),
                RESTORE_RECYCLED=>self.restore_selected()?,
                HOME=>self.show_home(),
                PIN_PLACE=>{let p=self.tabs.current().nav.current().to_owned();if self.prefs.pin(&p)?{self.save_preferences()?;self.rebuild_locations();self.status("Folder added to favorites");}else{self.status("Folder is already in favorites");}}
                UNPIN_PLACE=>{let p=if self.home{self.one()?}else{self.tabs.current().nav.current().to_owned()};if self.prefs.unpin(&p){self.save_preferences()?;self.rebuild_locations();if self.home{self.show_home();}}}
                RECENT_TOGGLE=>{self.prefs.remember_recent=!self.prefs.remember_recent;if !self.prefs.remember_recent{self.prefs.clear_recent();}self.save_preferences()?;self.status(if self.prefs.remember_recent{"Local recent history enabled"}else{"Recent history disabled and cleared"});}
                RECENT_CLEAR=>{self.prefs.clear_recent();self.save_preferences()?;if self.home{self.show_home();}}
                START_HOME|START_CURRENT|START_LAST=>{
                    self.prefs.startup=match id{START_HOME=>Startup::Home,START_CURRENT=>Startup::Folder,_=>Startup::LastSession};
                    if id==START_CURRENT{self.prefs.startup_folder=Some(self.tabs.current().nav.current().to_owned());}
                    if id==START_LAST&&self.session_path.is_some(){self.save_layout()?;self.persist_session=true;}
                    self.save_preferences()?;self.status("Startup preference saved");
                }
                SHAPE_EXPLORER|SHAPE_FINDER|SHAPE_STUDIO=>{
                    self.capture();self.prefs.shape=match id{SHAPE_FINDER=>Shape::Finder,SHAPE_STUDIO=>Shape::Studio,_=>Shape::Explorer};
                    if self.prefs.shape==Shape::Finder{self.tabs.current_mut().state.view=View::Columns;}else if self.prefs.shape==Shape::Explorer{self.tabs.current_mut().state.view=View::Details;}self.save_preferences()?;self.layout();self.render();self.status("Browser shape changed");
                }
                PATH_MENU=>{
                    let paths=core::navigation::crumbs(self.tabs.current().nav.current());
                    let menu=unsafe{CreatePopupMenu()};if menu==0{return Err(io::Error::last_os_error());}
                    for (i,p) in paths.iter().enumerate(){let label=core::platform::shell_path(p).to_string_lossy().into_owned();unsafe{AppendMenuW(menu,0,(1000+i) as W,ws(&label).as_ptr());}}
                    let mut point=Point{x:0,y:0};unsafe{GetCursorPos(&mut point);}
                    let command=unsafe{TrackPopupMenu(menu,0x100|2,point.x,point.y,0,self.hwnd,ptr::null())};
                    unsafe{DestroyMenu(menu);}if command>=1000{if let Some(p)=paths.get((command-1000) as usize){self.browse(Nav::To(p.clone()));}}
                }
                SELECT_PATTERN=>{
                    self.ready()?;let pattern=text(self.c.filter).to_string_lossy().into_owned();
                    if pattern.is_empty(){return Err(io::Error::other("Enter a filename pattern in the filter field, e.g. *.txt"));}
                    let paths=core::navigation::matching_paths(&self.entries,&pattern);self.tabs.current_mut().state.filter.clear();set(self.c.filter,OsStr::new(""));
                    self.tabs.current_mut().selection.set(paths);self.render();
                }
                PATH_NAME|PATH_REL=>{
                    let paths=self.current_paths();if paths.is_empty(){return Err(io::Error::other("Select items first"));}
                    let mut out=OsString::new();for (i,p) in paths.iter().enumerate(){if i!=0{out.push("\r\n");}if id==PATH_NAME{out.push(core::navigation::path_name(p));}else{out.push(core::navigation::relative_name(self.tabs.current().nav.current(),p)?);}}
                    core::platform::write_text(self.hwnd,&out)?;
                }
                VIEW_DETAILS|VIEW_LIST|VIEW_GRID|VIEW_COLUMNS|VIEW_GALLERY=>{
                    self.capture();self.quick_look=false;
                    if matches!(id,VIEW_COLUMNS|VIEW_GALLERY)&&self.other.is_some(){self.split()?;}
                    self.tabs.current_mut().state.view=match id{VIEW_GRID=>View::Grid,VIEW_LIST=>View::List,VIEW_COLUMNS=>View::Columns,VIEW_GALLERY=>View::Gallery,_=>View::Details};
                    self.thumb_path=None;self.render();
                }
                QUICK_LOOK=>{if self.other.is_some(){return Err(io::Error::other("Close split view for Quick Look"));}self.quick_look=!self.quick_look;self.preview_path=None;self.layout();self.preview_tick();}
                CONFIRM_NAME=>{if let Some(action)=self.pending_name.take(){if text(self.c.name).is_empty()&&!matches!(action,GROUP_TAB|RENAME_TAB){self.pending_name=Some(action);return Err(io::Error::other("Name cannot be empty"));}let result=self.command(action);if result.is_err(){self.pending_name=Some(action);self.layout();return result;}let saved=self.picker_saved_name.take().unwrap_or_default();set(self.c.name,&saved);self.layout();}}
                CANCEL_NAME=>{self.pending_name=None;let saved=self.picker_saved_name.take().unwrap_or_default();set(self.c.name,&saved);self.layout();}
                PICK_OK=>self.pick()?,
                PICK_CANCEL=>{self.picker_exit=1;unsafe{DestroyWindow(self.hwnd);}},
                MORE=>{
                    let menu=unsafe{CreatePopupMenu()};if menu==0{return Err(io::Error::last_os_error());}
                    for (id,label) in [(NEWFILE,"New empty file"),(OPEN,"Open"),(OPEN_WITH,"Open with…"),(GROUP,"New folder with selection"),(PERMANENT,"Delete permanently…"),(PROPS,"Properties"),(PATHCOPY,"Copy full path"),(UNDO,"Undo"),(REDO,"Redo"),(HISTORY,"Operation history"),(RECOVERY,"Recovery records"),(RESTORESEL,"Restore selection"),(RESTORETAB,"Restore tab"),(NEW_WINDOW,"New window"),(CMD_PALETTE,"Search commands and locations"),(OPEN_NEW_TAB,"Open folder in new tab"),(OPEN_OTHER,"Open folder in other pane"),(RECYCLE_BIN,"Recycle Bin"),(PIN_PLACE,"Pin current folder"),(UNPIN_PLACE,"Remove favorite"),(PATH_NAME,"Copy file names"),(PATH_REL,"Copy relative paths"),(SELECT_PATTERN,"Select by pattern in filter"),(TO_OTHER_COPY,"Copy to other pane"),(TO_OTHER_MOVE,"Move to other pane"),(SETTINGS,"Settings")]{
                        if matches!(id,TO_OTHER_COPY|TO_OTHER_MOVE)&&self.other.is_none(){continue;}
                        unsafe{AppendMenuW(menu,0,id as W,ws(label).as_ptr());}
                    }
                    let mut p=Point{x:0,y:0};unsafe{GetCursorPos(&mut p);}
                    let cmd=unsafe{TrackPopupMenu(menu,0x100|2,p.x,p.y,0,self.hwnd,ptr::null())} as u16;
                    unsafe{DestroyMenu(menu);}if cmd!=0{if matches!(cmd,RENAME_TAB|GROUP_TAB){self.begin_name(cmd)?;}else{self.command(cmd)?;}}
                }
                BACK=>self.browse(Nav::Back),FORWARD=>self.browse(Nav::Forward),UP=>self.browse(Nav::Up),REFRESH=>if self.recycle_mode{self.show_recycle();}else{self.browse(Nav::Refresh);},
                GO=>{let p=PathBuf::from(text(self.c.address));self.browse(Nav::To(p));}
                NEWTAB=>{self.capture();self.tabs.duplicate();self.loaded=false;self.tab_labels();self.browse(Nav::Refresh);}
                CLOSETAB=>{self.capture();self.tabs.close(self.tabs.active,false)?;self.loaded=false;self.tab_labels();self.browse(Nav::Refresh);}
                RESTORETAB=>{self.capture();if self.tabs.restore(){self.loaded=false;self.tab_labels();self.browse(Nav::Refresh);}}
                TAB=>{let i=send(self.c.tabs,0x130b,0,0);if i>=0{self.switch(i as usize)?;}}
                LOC=>{let i=send(self.c.locations,0x188,0,0);if i>=0{if let Some(p)=self.locations.get(i as usize){if p.as_os_str().is_empty(){self.show_home();}else if p==Path::new("::recycle"){self.show_recycle();}else{self.browse(Nav::To(p.clone()));}}}}
                OPEN=>{let p=self.one()?;let e=core::properties(&p)?;if e.kind==Kind::Directory{self.browse(Nav::To(p));}else if self.picker.is_some(){
                    if self.picker.as_ref().is_some_and(|p|p.mode==PickerMode::Save){set(self.c.name,p.file_name().unwrap_or(OsStr::new("")));}else{self.pick()?;}
                }else{core::open(&p)?;if self.prefs.remember_recent{self.prefs.visit(&p);self.save_preferences()?;}}}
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
                    if !permanent&&paths.len()>1&&msg(self.hwnd,"Confirm recycle",&format!("Move {} selected items to the Windows Recycle Bin?",paths.len()),0x24)!=6{return Ok(());}
                    if permanent&&msg(self.hwnd,"Permanent deletion",&format!("Permanently delete {} item(s) from {}?\nThis cannot be undone.",paths.len(),self.tabs.current().nav.current().display()),0x34)!=6{return Ok(());}
                    let plans=self.batch(if permanent{Action::PermanentDelete}else{Action::Recycle},paths,None,permanent)?;self.start(plans)?;
                }
                PROPS if self.recycle_mode=>{let rows=self.selected_recycled();if rows.is_empty(){return Err(io::Error::other("Select recycled items first"));}let s=rows.iter().take(15).map(|r|format!("{}\nDeleted: {:?}\nSize: {}\n",r.original.display(),r.deleted,format_size(r.size))).collect::<Vec<_>>().join("\n");msg(self.hwnd,"Recycled items",&s,0x40);}
                PROPS=>{let paths=self.current_paths();if paths.is_empty(){return Err(io::Error::other("Select items first"));}let s=paths.iter().take(20).map(|p|core::properties(p).map(|e|format!("{:?}\n{}\nSize: {}\nModified: {:?}\nReadonly: {}\n",e.kind,p.display(),format_size(e.size),e.modified,e.readonly)).unwrap_or_else(|e|e.to_string())).collect::<Vec<_>>().join("\n");msg(self.hwnd,"Properties",&s,0x40);}
                PATHCOPY=>{let paths=self.current_paths();if paths.is_empty(){return Err(io::Error::other("Select items first"));}let mut s=OsString::new();for (i,p) in paths.iter().enumerate(){if i!=0{s.push("\r\n");}s.push(core::platform::shell_path(p).as_os_str());}core::platform::write_text(self.hwnd,&s)?;}
                UNDO=>{self.ready()?;let p=self.history.undo_last()?;if msg(self.hwnd,"Undo",&format!("Undo last operation on {}?",p.source.display()),0x24)==6{self.start(vec![p])?;}}
                REDO=>{self.ready()?;let p=self.history.redo_last()?;if msg(self.hwnd,"Redo",&format!("Redo {:?} on {}?",p.action,p.source.display()),0x24)==6{self.start(vec![p])?;}}
                RECOVERY=>{
                    let j=self.journal.as_ref().ok_or_else(||io::Error::other("Recovery journal unavailable"))?;
                    let recovery=j.load()?;
                    let mut s=format!("{} unresolved operation(s), {} unreadable record(s).\nNo operation is replayed automatically.\n\n",recovery.pending.len(),recovery.unreadable);
                    for p in recovery.pending.iter().take(15){s.push_str(&p.inspect());s.push_str("\n\n");}
                    s.push_str(&format!("Local recovery journal: {}",j.root().display()));
                    msg(self.hwnd,"Recovery records",&s,0x40);
                }
                CLEAR_HISTORY=>{
                    if self.cancel.is_some(){return Err(io::Error::other("Wait for file task first"));}
                    if msg(self.hwnd,"Clear history","Clear completed local operation records? Unresolved recovery records and actual files will be preserved.",0x24)==6{
                        if let Some(j)=&self.journal{j.clear_completed()?;}self.history.clear();self.status("Completed operation history cleared");
                    }
                }
                HISTORY=>{let s=self.history.records().iter().rev().take(30).map(|r|format!("{:?} {} {}: {}",r.action,r.source.display(),r.target.as_ref().map(|p|p.display().to_string()).unwrap_or_default(),r.result.as_ref().map(|_|"OK").unwrap_or_else(|e|e.as_str()))).collect::<Vec<_>>().join("\n");msg(self.hwnd,"Operation history",if s.is_empty(){"No operations yet"}else{&s},0x40);}
                HIDDEN=>{self.capture();let state=&mut self.tabs.current_mut().state;state.show_hidden=!state.show_hidden;self.render();}
                RESTORESEL=>{self.ready()?;self.capture();let visible=visible_entries(self.c.list);let missing=self.tabs.current_mut().selection.restore(&visible);self.render();self.status(&format!("Restored previous selection; {missing} unavailable"));}
                SORT=>{let s=self.tabs.current().state.sort;self.sort_by(match s{Sort::Name=>Sort::Size,Sort::Size=>Sort::Modified,Sort::Modified=>Sort::Kind,Sort::Kind=>Sort::Name});}
                VIEW=>{
                    let menu=unsafe{CreatePopupMenu()};if menu==0{return Err(io::Error::last_os_error());}
                    for (id,label) in [(VIEW_DETAILS,"Details"),(VIEW_LIST,"Compact list"),(VIEW_GRID,"Icon grid"),(VIEW_COLUMNS,"Miller columns"),(VIEW_GALLERY,"Gallery"),(QUICK_LOOK,"Quick Look / preview"),(HIDDEN,"Show / hide hidden items"),(SORT,"Sort by next column")]{
                        unsafe{AppendMenuW(menu,0,id as W,ws(label).as_ptr());}
                    }
                    let mut p=Point{x:0,y:0};unsafe{GetCursorPos(&mut p);}
                    let id=unsafe{TrackPopupMenu(menu,0x100|2,p.x,p.y,0,self.hwnd,ptr::null())} as u16;unsafe{DestroyMenu(menu);}
                    if id!=0{self.command(id)?;}
                }
                CANCEL=>{if let Some(c)=&self.cancel{c.cancel();self.status("Cancelling... (copy is interruptible; atomic Shell operations may finish)");}}
                SPLIT=>self.split()?,
                SWAP_PANES=>{if self.other.is_some(){self.active_first=!self.active_first;self.layout();}},
                SPLIT_ORIENTATION=>{self.split_stacked=!self.split_stacked;self.layout();}
                SPLIT_MORE|SPLIT_LESS|SPLIT_RESET|SPLIT_MAX=>{if self.other.is_none(){return Err(io::Error::other("Open a second pane first"));}match id{SPLIT_MORE=>self.split_ratio=(self.split_ratio+5).min(75),SPLIT_LESS=>self.split_ratio=self.split_ratio.saturating_sub(5).max(25),SPLIT_RESET=>self.split_ratio=50,_=>self.split_max=!self.split_max}self.layout();}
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
                    for (id,label) in [(SAVE_SESSION,if self.persist_session{"Save session on exit (enabled)"}else{"Save session and restore on startup"}),(RESTORE_SESSION,"Restore saved session now"),(CLEAR_SESSION,"Clear saved session / disable persistence"),(PIN_TAB,"Toggle tab pin"),(RENAME_TAB,"Rename tab"),(GROUP_TAB,"Assign tab group"),(DUP_TAB,"Duplicate tab"),(CLOSE_OTHERS,"Close other unpinned tabs"),(MOVE_TAB_WINDOW,"Move tab to new window"),(MOVE_PANE_TAB,"Merge other pane into tabs"),(TAB_LEFT,"Move tab left"),(TAB_RIGHT,"Move tab right"),(INVERT,"Invert selection"),(SAME_EXT,"Select same extension"),(SELECT_TYPE,"Select same type"),(CHINESE,"中文 / English"),(REDO,"Redo last operation"),(SWAP_PANES,"Swap panes"),(SPLIT_ORIENTATION,"Toggle split direction"),(SPLIT_MORE,"Increase first pane"),(SPLIT_LESS,"Decrease first pane"),(SPLIT_RESET,"Equal pane sizes"),(SPLIT_MAX,"Maximize / restore active pane"),(SHAPE_EXPLORER,"Explorer shape"),(SHAPE_FINDER,"Finder shape"),(SHAPE_STUDIO,"Studio shape"),(START_HOME,"Start at home"),(START_CURRENT,"Start at current folder"),(START_LAST,"Start at last session"),(RECENT_TOGGLE,if self.prefs.remember_recent{"Disable recent history"}else{"Enable recent history"}),(RECENT_CLEAR,"Clear recent history"),(CLEAR_HISTORY,"Clear completed operation history")]{
                        unsafe{AppendMenuW(menu,0,id as W,ws(label).as_ptr());}
                    }
                    let mut p=Point{x:0,y:0};unsafe{GetCursorPos(&mut p);}
                    let id=unsafe{TrackPopupMenu(menu,0x100|2,p.x,p.y,0,self.hwnd,ptr::null())} as u16;unsafe{DestroyMenu(menu);}
                    if id!=0{self.command(id)?;}
                }
                SAVE_SESSION=>{self.save_layout()?;self.persist_session=true;self.prefs.startup=Startup::LastSession;self.save_preferences()?;self.status("Session saved locally; restore on next startup enabled");}
                RESTORE_SESSION=>{if self.cancel.is_some(){return Err(io::Error::other("Finish task before restoring session"));}
                    let p=self.session_path.as_ref().ok_or_else(||io::Error::other("Settings path unavailable"))?;let saved=WindowSession::load(p)?;self.restore_layout(saved);self.browse(Nav::Refresh);}
                CLEAR_SESSION=>{if let Some(p)=&self.session_path{match std::fs::remove_file(p){Ok(())=>(),Err(e) if e.kind()==io::ErrorKind::NotFound=>(),Err(e)=>return Err(e)}}
                    self.persist_session=false;self.status("Saved session cleared; new browsing history will not be persisted");}
                CLOSE_OTHERS=>{self.capture();self.tabs.close_others();self.tab_labels();}
                DUP_TAB=>{self.capture();self.tabs.duplicate();self.loaded=false;self.browse(Nav::Refresh);}
                GROUP_TAB=>{let name=text(self.c.name);self.tabs.current_mut().group=if name.is_empty(){None}else{Some(name)};self.tab_labels();}
                MOVE_TAB_WINDOW=>self.detach_tab(self.tabs.active)?,
                MOVE_PANE_TAB=>{if self.other.as_ref().is_some_and(|o|o.tabs.tabs.len()+self.tabs.tabs.len()>64){return Err(io::Error::other("Too many tabs to merge; panes retained"));}if let Some(o)=self.other.take(){self.spare_list=o.list;clear_list(o.list);unsafe{ShowWindow(o.list,0);}for t in o.tabs.tabs{if self.tabs.tabs.len()<64{self.tabs.tabs.push(t);}}self.active_first=true;self.split_max=false;self.tab_labels();self.layout();}}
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
            if let Some((index,ack,marker,deadline,fingerprint))=self.tab_transfer.take(){
                if ack.is_file(){let _=std::fs::remove_file(&ack);let _=std::fs::remove_file(&marker);self.capture();if self.tabs.tabs.get(index).is_some_and(|t|Tabs::from_tab(t.clone()).encode().is_ok_and(|b|b==fingerprint)){self.finish_transfer(index);}else{self.status("Tab changed while transfer was pending; both copies retained");}}
                else if Instant::now()>=deadline{let _=std::fs::remove_file(&marker);self.status("Window did not acknowledge tab; source retained");}
                else{self.tab_transfer=Some((index,ack,marker,deadline,fingerprint));}
            }
            if self.palette_pending&&self.palette_open{self.palette_pending=false;self.refresh_palette();}
            if let Some(result)=self.recycle_rx.as_ref().and_then(|r|r.try_recv().ok()){self.recycle_rx=None;if self.recycle_mode{match result{Ok(items)=>{self.recycle_items=items;self.render_recycle();},Err(e)=>self.error(e)}}}
            if let Some(result)=self.restore_rx.as_ref().and_then(|r|r.try_recv().ok()){self.restore_rx=None;match result{Ok(p)=>{self.show_recycle();self.status(&format!("Restored {}",p.display()));},Err(e)=>self.error(e)}}
            while let Ok(r)=self.browser.rx.try_recv(){if r.seq!=self.seq||r.tab!=self.tabs.active{continue;}self.loading=false;match r.result{
                Ok((tab,entries,errors))=>{self.tabs.tabs[r.tab]=tab;self.entries=Rc::new(entries);self.loaded=true;
                    if self.picker.is_none()&&self.prefs.remember_recent{self.prefs.visit(self.tabs.current().nav.current());let _=self.save_preferences();}
                    set(self.c.address,core::platform::shell_path(self.tabs.current().nav.current()).as_os_str());set(self.c.filter,OsStr::new(&self.tabs.current().state.filter));self.filter_pending=false;self.tab_labels();self.render();if errors>0{self.status(&format!("{errors} entries could not be read"));}if let Some(s)=self.completion_feedback.take(){self.status(&s);}}
                Err(e)=>{set(self.c.address,core::platform::shell_path(self.tabs.current().nav.current()).as_os_str());self.error(e);}
            }}
            let other_changed=self.other.as_mut().is_some_and(|o|o.poll());if other_changed{self.pane_labels();}
            let mut columns_changed=false;for c in &mut self.miller{columns_changed|=c.poll();}if columns_changed{self.layout();}
            let mut images_changed=false;if let Some(worker)=&self.thumbnail_worker{while let Ok(r)=worker.rx.try_recv(){if r.generation==self.thumbnail_gen{if let Ok(bitmap)=r.bitmap{images_changed|=super::win_visual::install_thumbnail(r.request.path,bitmap.0);}}}}if images_changed{unsafe{InvalidateRect(self.c.list,ptr::null(),1);}}
            self.preview_tick();
            if self.recycle_mode{self.filter_pending=false;}
            if self.filter_pending&&self.loaded{self.filter_pending=false;self.capture();self.tabs.current_mut().state.filter=text(self.c.filter).to_string_lossy().into_owned();self.render();}
            while let Ok(event)=self.worker.rx.try_recv(){match event{
                TaskEvent::Progress(b,t)=>{self.status(&format!("Copying current file: {} / {}",format_size(Some(b)),format_size(Some(t))));}
                TaskEvent::Item(n,r)=>{if let Some(w)=&r.warning{self.task_error=Some(w.clone());}if let Err(e)=&r.result{self.task_failed+=1;self.task_error=Some(e.clone());}else{self.task_succeeded.push(r.source.clone());}self.history.push(r);self.status(&format!("Task {n}/{} • {} failed",self.task_total,self.task_failed));}
                TaskEvent::Done(n,total)=>{
                    self.cancel=None;self.layout();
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
        fn hit_tab(&self,screen:Point)->Option<usize>{
            let mut p=screen;unsafe{ScreenToClient(self.c.tabs,&mut p);}
            let mut hit=TabHit{point:p,flags:0};let index=send(self.c.tabs,0x130d,0,&mut hit as *mut _ as L);
            (index>=0&&(index as usize)<self.tabs.tabs.len()).then_some(index as usize)
        }
        fn finish_transfer(&mut self,index:usize){
            if self.tabs.tabs.len()>1&&index<self.tabs.tabs.len(){self.capture();let _=self.tabs.transfer_out(index);self.loaded=false;self.browse(Nav::Refresh);}
            else{self.status("Tab opened in new window; last source tab retained");}
        }
        fn detach_tab(&mut self,index:usize)->io::Result<()>{
            if self.tab_transfer.is_some(){return Err(io::Error::other("A tab transfer is pending"));}
            self.capture();let tab=self.tabs.tabs.get(index).ok_or_else(||io::Error::other("Tab no longer exists"))?.clone();
            let bytes=Tabs::from_tab(tab).encode()?;
            // Browsing state only. No execution or filesystem mutation is decoded by the receiver.
            // Use a bounded command argument instead of publishing a private session file.
            if bytes.len()>12_000{return Err(io::Error::other("Tab state too large to transfer safely"));}
            let hex=bytes.iter().map(|b|format!("{b:02x}")).collect::<String>();
            let root=std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("FileStudio").join("transfers");
            std::fs::create_dir_all(&root)?;
            let nonce=format!("{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
            let ack=root.join(format!("{nonce}.ack"));let marker=root.join(format!("{nonce}.pending"));
            std::fs::OpenOptions::new().write(true).create_new(true).open(&marker)?;
            if let Err(e)=std::process::Command::new(std::env::current_exe()?).arg("--tab-import").arg(hex).arg(&ack).spawn(){let _=std::fs::remove_file(&marker);return Err(e);}
            self.tab_transfer=Some((index,ack,marker,Instant::now()+Duration::from_secs(10),bytes));self.status("Waiting for new window to acknowledge tab…");Ok(())
        }
        fn mouse(&mut self,m:&Msg)->bool{
            if self.picker.is_some()||self.tab_transfer.is_some(){return false;}
            if m.message==0x201&&m.hwnd==self.c.tabs{self.tab_drag=self.hit_tab(m.pt).map(|i|(i,m.pt,false));return false;}
            if m.message==0x200{
                if let Some((i,start,drag))=self.tab_drag{
                    if m.wparam&1==0{self.tab_drag=None;return false;}
                    if drag||(start.x-m.pt.x).abs()+(start.y-m.pt.y).abs()>12{if !drag{self.capture();unsafe{SetCapture(self.c.tabs);}}self.tab_drag=Some((i,start,true));return true;}
                }
            }
            if m.message==0x202{
                if let Some((index,_,drag))=self.tab_drag.take(){if !drag{return false;}unsafe{ReleaseCapture();}
                    if let Some(to)=self.hit_tab(m.pt){let _=self.tabs.reorder(index,to);self.tab_labels();return true;}
                    if index>=self.tabs.tabs.len(){return true;}
                    let mut rect=Rect{left:0,top:0,right:0,bottom:0};unsafe{GetWindowRect(self.hwnd,&mut rect);}
                    let inside=m.pt.x>=rect.left&&m.pt.x<rect.right&&m.pt.y>=rect.top&&m.pt.y<rect.bottom;
                    if inside{
                        let side=m.pt.x-rect.left<90||rect.right-m.pt.x<90;
                        let vertical=m.pt.y-rect.top<100||rect.bottom-m.pt.y<90;
                        if side||vertical{
                            let tab=self.tabs.tabs[index].clone();
                            if self.other.is_none(){self.split_stacked=!side;if self.split().is_err(){return true;}}
                            if let Some(o)=self.other.as_mut(){if o.tabs.insert_tab(tab).is_ok(){o.refresh();self.finish_transfer(index);self.layout();}}
                        }return true;
                    }
                    let root=unsafe{GetAncestor(WindowFromPoint(m.pt),2)};
                    let mut class=[0u16;128];let n=unsafe{GetClassNameW(root,class.as_mut_ptr(),class.len() as i32)};
                    if root!=0&&root!=self.hwnd&&n>0&&String::from_utf16_lossy(&class[..n as usize])=="FileStudioCoreDesktop"{
                        if let Ok(bytes)=Tabs::from_tab(self.tabs.tabs[index].clone()).encode(){
                            if bytes.len()<=128*1024{
                                let data=CopyData{tag:TAB_TRANSFER,size:bytes.len() as u32,data:bytes.as_ptr().cast()};let mut result=0usize;
                                let ok=unsafe{SendMessageTimeoutW(root,0x4a,self.hwnd as W,&data as *const _ as L,0x2,1500,&mut result)};
                                if ok!=0&&result==1{self.finish_transfer(index);}else{self.status("Target window did not acknowledge tab; source retained");}
                            }
                        }
                    }else if let Err(e)=self.detach_tab(index){self.error(e);}
                    return true;
                }
            }
            if m.message==0x215{self.tab_drag=None;}
            false
        }
        fn keyboard(&mut self,m:&Msg)->bool{
            if m.message!=WM_KEYDOWN{return false;}
            let key=m.wparam as u32;let focus=unsafe{GetFocus()};let list=focus==self.c.list;
            if self.palette_open{match key{27=>{self.close_palette();return true;},13=>{if let Err(e)=self.run_palette(){self.error(e);}return true;},0x26|0x28=>{let i=send(self.palette_list,0x188,0,0).max(0) as usize;let n=self.palette_choices.len();if n>0{let j=if key==0x26{i.saturating_sub(1)}else{(i+1).min(n-1)};send(self.palette_list,0x186,j,0);}return true;},_=>{}}}
            if key==27&&self.address_edit{self.address_edit=false;set(self.c.address,core::platform::shell_path(self.tabs.current().nav.current()).as_os_str());self.layout();unsafe{SetFocus(self.c.list);}return true;}
            let id=if key==13&&focus==self.c.name{Some(if self.pending_name.is_some(){CONFIRM_NAME}else if self.picker.is_some(){PICK_OK}else{RENAME})}else if key==27&&self.pending_name.is_some(){Some(CANCEL_NAME)}else if key==27&&self.picker.is_some(){Some(PICK_CANCEL)}else if key==13&&focus==self.c.address{Some(GO)}else if key==13&&list{Some(OPEN)}
            else if key==0x74{Some(REFRESH)}
            else if ctrl()&&key==b'L' as u32{Some(EDIT_PATH)}
            else if ctrl()&&key==b'K' as u32{Some(CMD_PALETTE)}else if ctrl()&&shift()&&key==b'P' as u32{Some(CMD_ONLY)}
            else if ctrl()&&key==b'F' as u32{unsafe{SetFocus(self.c.filter);};return true;}
            else if ctrl()&&key==9{if self.tab_transfer.is_some(){return true;}let i=(self.tabs.active+1)%self.tabs.tabs.len();if let Err(e)=self.switch(i){self.error(e);}return true;}else if ctrl()&&shift()&&key==b'T' as u32{Some(RESTORETAB)}else if ctrl()&&key==b'T' as u32{Some(NEWTAB)}
            else if ctrl()&&key==b'W' as u32{Some(CLOSETAB)}
            else if alt()&&key==0x25{Some(BACK)}else if alt()&&key==0x27{Some(FORWARD)}else if alt()&&key==0x26{Some(UP)}
            else if list&&ctrl()&&key==b'A' as u32{set_selected(self.c.list,-1,LV_SELECTED);return true;}
            else if list&&ctrl()&&key==b'C' as u32{Some(COPY)}else if list&&ctrl()&&key==b'X' as u32{Some(CUT)}else if list&&ctrl()&&key==b'V' as u32{Some(PASTE)}
            else if list&&ctrl()&&key==b'Z' as u32{Some(UNDO)}else if list&&ctrl()&&key==b'Y' as u32{Some(REDO)}else if list&&key==0x20&&self.picker.is_none(){Some(QUICK_LOOK)}else if list&&self.tabs.current().state.view==View::Columns&&key==0x27{Some(OPEN)}else if list&&self.tabs.current().state.view==View::Columns&&key==0x25{Some(UP)}else if list&&key==0x2e{Some(if shift(){PERMANENT}else{DELETE})}
            else if list&&key==0x71{if let Err(e)=self.begin_name(RENAME){self.error(e);}return true;}
            else{None};
            if let Some(id)=id{if let Err(e)=self.command(id){self.error(e);}true}else{false}
        }
    }
    extern "system" fn wnd(h:H,m:u32,a:W,b:L)->L{
        if m==WM_NOTIFY&&b!=0{unsafe{let hdr=&*(b as *const Header);if matches!(hdr.id as u16,LIST|LIST2|MILLER1|MILLER2)&&hdr.code == -177{
            let disp=&mut *(b as *mut Disp);
            if disp.item.mask&2!=0{if let Some(e)=row_at(hdr.hwnd,disp.item.item){let large=send(hdr.hwnd,LVM+143,0,0)==0;disp.item.image=super::win_visual::icon(&e,large);}}
            if disp.item.mask&1!=0&&!disp.item.text.is_null()&&disp.item.text_max>0{
                let value=row_at(hdr.hwnd,disp.item.item).map(|e|match disp.item.sub{0=>e.name,1=>OsString::from(match e.kind{Kind::Directory=>"Folder",Kind::File=>"File",Kind::Link=>"Link / reparse",Kind::Other=>"Other"}),2=>OsString::from(format_size(e.size)),_=>OsString::from(age(e.modified))}).unwrap_or_default();
                let v=w(&value);let n=(disp.item.text_max as usize-1).min(v.len()-1);ptr::copy_nonoverlapping(v.as_ptr(),disp.item.text,n);*disp.item.text.add(n)=0;
            }return 0;
        }}}
        if m==0x4a&&b!=0{
            let data=unsafe{&*(b as *const CopyData)};
            if data.tag!=TAB_TRANSFER||data.size==0||data.size>128*1024||data.data.is_null(){return 0;}
            let bytes=unsafe{std::slice::from_raw_parts(data.data.cast::<u8>(),data.size as usize)};
            let Ok(tabs)=Tabs::decode(bytes)else{return 0;};if tabs.tabs.len()!=1{return 0;}
            return APP.with(|a|{let Ok(mut a)=a.try_borrow_mut()else{return 0;};let Some(a)=a.as_mut()else{return 0;};if a.picker.is_some()||a.recycle_mode||a.tab_transfer.is_some(){return 0;}
                a.capture();if a.tabs.insert_tab(tabs.current().clone()).is_err(){return 0;}a.loaded=false;a.browse(Nav::Refresh);1});
        }
        if m==0x2b&&b!=0{let item=unsafe{&*(b as *const super::win_visual::DrawItem)};if super::win_visual::draw(item){return 1;}}
        if matches!(m,0x138|0x133|0x134|0x135){return super::win_visual::white_brush();}
        let handled=APP.with(|cell|{
            let Ok(mut slot)=cell.try_borrow_mut()else{return false;};
            let Some(app)=slot.as_mut()else{return false;};
            match m{
                WM_SIZE=>{app.layout();true}
                WM_TIMER=>{app.poll();true}
                WM_COMMAND=>{let id=(a&0xffff) as u16;let code=(a>>16) as u16;
                    if id==CMD_QUERY&&code==0x300{app.palette_pending=true;}
                    else if id==CMD_LIST&&code==2{if let Err(e)=app.run_palette(){app.error(e);}}
                    else if id==FILTER&&code==0x300{app.filter_pending=true;}
                    else if matches!(id,NEWFILE|NEWDIR|RENAME|GROUP)&&code==0{if let Err(e)=app.begin_name(id){app.error(e);}}
                    else if (id==TAB&&code==1)||(id==LOC&&code==2)||(id>=101&&id!=TAB&&id!=LOC&&id!=ADDRESS&&id!=NAME&&id!=FILTER&&id!=LIST&&id!=LIST2&&code==0){if let Err(e)=app.command(id){app.error(e);}}
                    true
                }
                WM_NOTIFY if b!=0=>{unsafe{let hdr=&*(b as *const Header);if hdr.id==TAB as W&&hdr.code == -551{if let Err(e)=app.command(TAB){app.error(e);}}if matches!(hdr.id as u16,MILLER1|MILLER2){
                    if matches!(hdr.code,-2|-3){let i=selected_indices(hdr.hwnd).first().copied();if let Some(e)=i.and_then(|i|row_at(hdr.hwnd,i)){app.browse(Nav::To(e.path));}}
                    return true;
                }
                if hdr.id==LIST as W||hdr.id==LIST2 as W{
                    if app.other.as_ref().is_some_and(|o|o.list==hdr.hwnd)&&matches!(hdr.code,-7|-3|-108|-109){app.activate_other();}
                    if hdr.hwnd!=app.c.list{return true;}
                    if hdr.code == -2&&app.tabs.current().state.view==View::Columns&&app.other.is_none(){if let Ok(p)=app.one(){if core::properties(&p).is_ok_and(|e|e.kind==Kind::Directory){app.browse(Nav::To(p));}}}
                    else if hdr.code == -3{if let Err(e)=app.command(if app.recycle_mode{RESTORE_RECYCLED}else{OPEN}){app.error(e);}}
                    else if hdr.code == -109{let paths=app.current_paths();if !paths.is_empty(){match core::platform::drag_copy(h,&paths){Ok(true)=>app.status("Copied files via Shell drag and drop"),Ok(false)=>(),Err(e)=>app.error(e)}}}
                    else if matches!(hdr.code,-101|-115){app.capture();if app.prefs.shape==Shape::Studio&&app.picker.is_none(){app.layout();}}
                    else if hdr.code == -108{let n=&*(b as *const ListNotify);app.sort_by(match n.sub{1=>Sort::Kind,2=>Sort::Size,3=>Sort::Modified,_=>Sort::Name});}
                }}true}
                WM_CONTEXTMENU if a as H==app.c.list||app.other.as_ref().is_some_and(|o|o.list==a as H)=>{if a as H!=app.c.list{app.activate_other();}unsafe{let menu=CreatePopupMenu();if menu!=0{for (id,label) in [(OPEN,"Open"),(OPEN_WITH,"Open with..."),(COPY,"Copy"),(CUT,"Cut"),(PASTE,"Paste"),(RENAME,"Rename (use name field)"),(DELETE,"Recycle"),(PROPS,"Properties"),(PATHCOPY,"Copy path")]{AppendMenuW(menu,0,id as W,ws(label).as_ptr());}let mut p=Point{x:0,y:0};GetCursorPos(&mut p);let cmd=TrackPopupMenu(menu,0x100|2,p.x,p.y,0,h,ptr::null()) as u16;DestroyMenu(menu);if cmd!=0{if let Err(e)=app.command(cmd){app.error(e);}}}}true}
                WM_DROPFILES=>{let r=core::platform::drop_paths(a as H);unsafe{DragFinish(a as H);}if let Err(e)=r.and_then(|p|app.dropped(p)){app.error(e);}true}
                WM_CLOSE=>{if app.picker.is_some(){app.picker_exit=1;unsafe{DestroyWindow(h);}return true;}if app.cancel.is_some()||app.restore_rx.is_some(){app.status("Task running. Wait or cancel before closing.");return true;}if app.persist_session{if let Err(e)=app.save_layout(){if msg(h,"Session save failed",&format!("{e}\nClose without saving?"),0x34)!=6{return true;}}}unsafe{DestroyWindow(h);}true}
                _=>false
            }
        });
        if m==WM_DESTROY{unsafe{KillTimer(h,1);PostQuitMessage(0);}return 0;}
        if handled{0}else{unsafe{DefWindowProcW(h,m,a,b)}}
    }
    fn picker_smoke(cancel:bool)->i32{
        let until=Instant::now()+Duration::from_secs(12);
        while Instant::now()<until{
            APP.with(|a|if let Some(a)=a.borrow_mut().as_mut(){a.poll();});
            if APP.with(|a|a.borrow().as_ref().is_some_and(|a|a.loaded&&!a.loading)){
                return APP.with(|a|{let mut a=a.borrow_mut();let a=a.as_mut().unwrap();
                    if !cancel{let p=a.picker.as_ref().unwrap();if p.mode==PickerMode::Open{
                        let indexes=DISPLAY.with(|d|{let d=d.borrow();let list=d.get(&a.c.list).unwrap();list.indices.iter().enumerate().filter(|(_,i)|list.entries[**i].kind==Kind::File).map(|(j,_)|j).take(if p.multiple{2}else{1}).collect::<Vec<_>>()});
                        for i in indexes{set_selected(a.c.list,i as i32,LV_SELECTED);}
                    }}
                    match a.command(if cancel{PICK_CANCEL}else{PICK_OK}){Ok(())=>a.picker_exit,Err(e)=>{eprintln!("{e}");9}}
                });
            }std::thread::sleep(Duration::from_millis(20));
        }10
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
                match x.command(id){Ok(())=>{if name.is_some(){set(x.c.name,OsStr::new(""));}true},Err(e)=>{trace(&format!("command {id}: {e}"));false}}})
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
        if !select("renamed.txt"){trace("selection fixture missing");return false;}
        APP.with(|a|{let mut a=a.borrow_mut();let a=a.as_mut().unwrap();a.capture();set_selected(a.c.list,-1,0);a.capture();});
        if !command(RESTORESEL,None)||!APP.with(|a|a.borrow().as_ref().is_some_and(|x|x.current_paths().len()==1&&x.current_paths()[0].file_name().is_some_and(|n|n=="renamed.txt"))){trace("visible selection restoration failed");return false;}
        trace("verified native window, asynchronous create/rename, CF_HDROP clipboard paste, history, tabs, independent split panes, cross-pane copy and visible selection restoration");
        unsafe{DestroyWindow(hwnd);}true
    }
    fn capture_scenarios(hwnd:H,root:&Path,output:&Path)->io::Result<()>{
        std::fs::create_dir_all(output)?;
        let wait=|condition:&dyn Fn(&App)->bool|->io::Result<()>{
            let until=Instant::now()+Duration::from_secs(15);
            while Instant::now()<until{
                unsafe{let mut m:Msg=std::mem::zeroed();while PeekMessageW(&mut m,0,0,0,1)!=0{if m.message==0x12{return Err(io::Error::other("window closed"));}TranslateMessage(&m);DispatchMessageW(&m);}}
                APP.with(|a|if let Some(a)=a.borrow_mut().as_mut(){a.poll();});
                if APP.with(|a|a.borrow().as_ref().is_some_and(condition)){return Ok(());}
                std::thread::sleep(Duration::from_millis(20));
            }Err(io::Error::other("capture scene timeout"))
        };
        unsafe{ShowWindow(hwnd,5);UpdateWindow(hwnd);}
        wait(&|a|a.loaded&&!a.loading)?;
        let is_picker=APP.with(|a|a.borrow().as_ref().unwrap().picker.is_some());
        if is_picker{
            let name=APP.with(|a|a.borrow().as_ref().unwrap().picker.as_ref().unwrap().mode);
            let file=match name{PickerMode::Open=>"picker-open.bmp",PickerMode::Save=>"picker-save.bmp",PickerMode::Folder=>"picker-folder.bmp",PickerMode::Path=>"picker-path.bmp"};
            super::win_capture::capture(hwnd,&output.join(file))?;
        }else{
            super::win_capture::capture(hwnd,&output.join("01-browse.bmp"))?;
            APP.with(|a|{let mut a=a.borrow_mut();let a=a.as_mut().unwrap();set_selected(a.c.list,0,LV_SELECTED|LV_FOCUSED);a.status("1 item selected");});
            super::win_capture::capture(hwnd,&output.join("02-selected.bmp"))?;
            APP.with(|a|a.borrow_mut().as_mut().unwrap().command(SPLIT))?;
            wait(&|a|a.other.as_ref().is_some_and(|o|o.loaded))?;
            APP.with(|a|{let mut a=a.borrow_mut();let a=a.as_mut().unwrap();a.activate_other();a.browse(Nav::To(root.join("Design")));});
            wait(&|a|a.loaded&&!a.loading)?;
            super::win_capture::capture(hwnd,&output.join("03-split.bmp"))?;
            APP.with(|a|{let mut a=a.borrow_mut();let a=a.as_mut().unwrap();a.split()?;a.browse(Nav::To(root.to_owned()));Ok::<(),io::Error>(())})?;
            wait(&|a|a.loaded&&!a.loading)?;
            APP.with(|a|a.borrow_mut().as_mut().unwrap().command(VIEW_GRID))?;
            super::win_capture::capture(hwnd,&output.join("04-grid.bmp"))?;
            APP.with(|a|{let mut a=a.borrow_mut();let a=a.as_mut().unwrap();a.command(SHAPE_FINDER)?;a.browse(Nav::To(root.join("Design")));Ok::<(),io::Error>(())})?;
            wait(&|a|a.loaded&&!a.loading)?;
            APP.with(|a|a.borrow_mut().as_mut().unwrap().command(VIEW_COLUMNS))?;
            wait(&|a|a.loaded&&!a.loading&&!a.miller.is_empty()&&a.miller.iter().all(|c|c.loaded))?;
            super::win_capture::capture(hwnd,&output.join("05-finder.bmp"))?;
            APP.with(|a|{let mut a=a.borrow_mut();let a=a.as_mut().unwrap();a.browse(Nav::To(root.join("Photos")));Ok::<(),io::Error>(())})?;
            wait(&|a|a.loaded&&!a.loading)?;
            APP.with(|a|{let mut a=a.borrow_mut();let a=a.as_mut().unwrap();a.command(VIEW_GALLERY)?;let idx=visible_entries(a.c.list).iter().position(|e|e.path.extension().is_some_and(|x|x=="png")).unwrap_or(0);set_selected(a.c.list,idx as i32,LV_SELECTED|LV_FOCUSED);a.preview_tick();Ok::<(),io::Error>(())})?;
            wait(&|a|a.preview_bitmap.is_some()&&a.entries.iter().filter(|e|e.path.extension().is_some_and(|x|x=="png")).all(|e|super::win_visual::has_thumbnail(&e.path)))?;
            super::win_capture::capture(hwnd,&output.join("06-gallery.bmp"))?;
            APP.with(|a|{let mut a=a.borrow_mut();let a=a.as_mut().unwrap();a.command(SHAPE_STUDIO)?;a.command(VIEW_DETAILS)?;a.browse(Nav::To(root.to_owned()));Ok::<(),io::Error>(())})?;
            wait(&|a|a.loaded&&!a.loading)?;
            APP.with(|a|a.borrow_mut().as_mut().unwrap().command(VIEW_DETAILS))?;
            APP.with(|a|{let mut a=a.borrow_mut();let a=a.as_mut().unwrap();set_selected(a.c.list,0,LV_SELECTED|LV_FOCUSED);a.layout();});
            super::win_capture::capture(hwnd,&output.join("07-studio.bmp"))?;
            APP.with(|a|a.borrow_mut().as_mut().unwrap().show_home());
            super::win_capture::capture(hwnd,&output.join("08-home.bmp"))?;
        }
        unsafe{DestroyWindow(hwnd);}Ok(())
    }
    pub fn run()->i32{
        let mut args=std::env::args_os().skip(1).collect::<Vec<_>>();
        let imported=if args.first().is_some_and(|a|a=="--tab-import"){
            if args.len()!=3{return 2;}let Some(hex)=args[1].to_str()else{return 2;};if hex.len()>24000||hex.len()%2!=0||!hex.bytes().all(|b|b.is_ascii_hexdigit()){return 2;}
            let bytes=(0..hex.len()).step_by(2).map(|i|u8::from_str_radix(&hex[i..i+2],16)).collect::<Result<Vec<_>,_>>();let Ok(bytes)=bytes else{return 2;};let Ok(tabs)=Tabs::decode(&bytes)else{return 2;};if tabs.tabs.len()!=1{return 2;}
            let ack=PathBuf::from(&args[2]);let root=std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("FileStudio").join("transfers");
            if ack.parent()!=Some(root.as_path())||ack.extension()!=Some(OsStr::new("ack"))||!ack.with_extension("pending").is_file(){return 2;}
            args=vec![tabs.current().nav.current().as_os_str().to_owned()];Some((tabs,ack))
        }else{None};
        let picker_test=args.first().is_some_and(|a|a=="--picker-smoke"||a=="--picker-cancel-smoke");
        let picker_cancel_test=args.first().is_some_and(|a|a=="--picker-cancel-smoke");if picker_test{args.remove(0);}
        let test=args.first().is_some_and(|a|a=="--self-test");
        let capture=args.first().is_some_and(|a|a=="--capture");
        if capture&&args.len()<3{return 2;}
        let capture_dir=if capture{Some(PathBuf::from(args.remove(1)))}else{None};
        if capture{args.remove(0);}
        let picker=if args.first().is_some_and(|a|a=="--picker"){
            match Picker::parse(&args[1..]){Ok(p)=>Some(p),Err(e)=>{if capture{return 2;}msg(0,"File Studio Picker",&e.to_string(),0x10);return 2;}}
        }else{None};
        let start=if let Some(p)=&picker{Some(p.initial.clone())}else if test{args.get(1).map(PathBuf::from)}else{args.first().map(PathBuf::from)}.or_else(||core::platform::locations().into_iter().find(|x|x.label=="Home").map(|x|x.path)).or_else(||std::env::current_dir().ok());
        let Some(start)=start else{return 2;};
        let trace=|s:&str| {if test||capture{use std::io::Write;let path=if capture{capture_dir.as_ref().unwrap().join("capture.log")}else{start.join("gui-diagnostic.txt")};if let Ok(mut f)=std::fs::OpenOptions::new().create(true).append(true).open(path){let _=writeln!(f,"{s}");}}};
        trace("starting Win32 initialization");
        unsafe{SetProcessDPIAware();let init=Init{size:std::mem::size_of::<Init>() as u32,classes:9};if InitCommonControlsEx(&init)==0{trace(&format!("InitCommonControlsEx: {}",io::Error::last_os_error()));}else{trace("common controls initialized");}}
        let _ui_com=UiCom::init();
        let class=ws("FileStudioCoreDesktop");let instance=unsafe{GetModuleHandleW(ptr::null())};
        let wc=WndClass{style:3,proc:Some(wnd),cls:0,wnd:0,instance,icon:0,cursor:unsafe{LoadCursorW(0,32512usize as *const u16)},background:super::win_visual::white_brush(),menu:ptr::null(),name:class.as_ptr()};
        if unsafe{RegisterClassW(&wc)}==0{trace(&format!("RegisterClass: {}",io::Error::last_os_error()));return 3;}trace("window class registered");
        let (width,height)=if picker.is_some(){(1000,650)}else{(1180,750)};
        let hwnd=unsafe{CreateWindowExW(0,class.as_ptr(),ws("File Studio").as_ptr(),0x00cf0000,30,30,width,height,0,0,instance,ptr::null_mut())};
        if hwnd==0{trace(&format!("CreateWindow: {}",io::Error::last_os_error()));return 4;}trace("window created");
        let picking=picker.is_some();
        let explicit_start=!args.is_empty();
        if picker_test&&!picking{return 2;}
        let app=match App::new(hwnd,&start,test||capture||picker_test,picker,explicit_start){Ok(x)=>x,Err(e)=>{trace(&format!("App::new: {e}"));if !test&&!capture{msg(hwnd,"File Studio",&e.to_string(),0x10);}return 5;}};
        APP.with(|a|*a.borrow_mut()=Some(app));
        if let Some((tabs,ack))=imported{APP.with(|a|{let mut a=a.borrow_mut();let a=a.as_mut().unwrap();a.tabs=tabs;a.loaded=false;a.browse(Nav::Refresh);});if std::fs::OpenOptions::new().write(true).create_new(true).open(ack).is_err(){return 11;}}
        trace("controls and workers initialized");
        if picker_test{return picker_smoke(picker_cancel_test);}
        if test{let ok=self_test(hwnd,&start);trace(if ok{"GUI smoke passed"}else{"GUI smoke failed"});return if ok{0}else{6};}
        if let Some(dir)=capture_dir.as_ref(){return match capture_scenarios(hwnd,&start,dir){Ok(())=>{trace("capture passed");0},Err(e)=>{trace(&format!("capture failed: {e}"));8}};}
        unsafe{ShowWindow(hwnd,5);UpdateWindow(hwnd);let mut m:Msg=std::mem::zeroed();loop{let r=GetMessageW(&mut m,0,0,0);if r<=0{return if r<0{7}else if picking{APP.with(|a|a.borrow().as_ref().map_or(1,|a|a.picker_exit))}else{m.wparam as i32};}
            let handled=APP.with(|a|a.try_borrow_mut().ok().and_then(|mut x|x.as_mut().map(|x|x.mouse(&m)||x.keyboard(&m))).unwrap_or(false));
            if !handled&&IsDialogMessageW(hwnd,&mut m)==0{TranslateMessage(&m);DispatchMessageW(&m);}
        }}
    }
}
