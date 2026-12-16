use file_studio::*;
use std::{fs, path::{Path,PathBuf}, time::{SystemTime,UNIX_EPOCH}, ffi::OsStr};
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static SEQ:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(0);
        let p=std::env::temp_dir().join(format!("filestudio-{}-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(),SEQ.fetch_add(1,std::sync::atomic::Ordering::Relaxed)));
        fs::create_dir(&p).unwrap(); Self(p)
    }
    fn p(&self,n:&str)->PathBuf { self.0.join(n) }
}
impl Drop for Temp { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
#[test]
fn selected_identity_survives_rename_not_replacement(){
    use file_studio::operations::Selected;
    let t=Temp::new();fs::write(t.p("before"),b"original").unwrap();
    let s=Selected::capture(&t.p("before")).unwrap();
    fs::rename(t.p("before"),t.p("after")).unwrap();
    fs::write(t.p("before"),b"replacement").unwrap();
    let visible=list(&t.0,Sort::Name,false,None).unwrap();
    assert_eq!(s.restore(&visible).unwrap().unwrap().path,t.p("after").canonicalize().unwrap());
    assert!(s.restore(&list(&t.0,Sort::Name,false,Some("before")).unwrap()).unwrap().is_none());
    fs::hard_link(t.p("after"),t.p("alias")).unwrap();
    assert!(s.restore(&list(&t.0,Sort::Name,false,None).unwrap()).unwrap().is_none());
}
#[test]
fn crash_after_mutation_before_journal_result(){
    use file_studio::tasks::{Plan,Action,journal::Journal};
    const ENV:&str="FILESTUDIO_CRASH_TEST_FIXTURE";
    if let Some(root)=std::env::var_os(ENV){
        let root=PathBuf::from(root);let j=Journal::new(root.join("journal"));
        let p=Plan::existing(Action::Move,root.join("source"),Some(root.join("target"))).unwrap();
        let _ticket=j.begin(&p).unwrap();move_path(&p.source,p.target.as_ref().unwrap()).unwrap();
        std::process::exit(93);
    }
    let t=Temp::new();fs::write(t.p("source"),b"do not lose").unwrap();
    let status=std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact","crash_after_mutation_before_journal_result","--nocapture"]).env(ENV,&t.0).status().unwrap();
    assert_eq!(status.code(),Some(93));
    let j=Journal::new(t.p("journal"));let recovery=j.load().unwrap();
    assert_eq!(recovery.pending.len(),1);assert_eq!(recovery.records.len(),0);
    assert!(recovery.pending[0].inspect().contains("destination: present"));
    assert_eq!(fs::read(t.p("target")).unwrap(),b"do not lose");
    assert!(!t.p("source").exists());assert_eq!(j.clear_completed().unwrap(),0);
    assert_eq!(j.load().unwrap().pending.len(),1);
}
#[test]
fn crash_during_generated_staging_is_inspectable(){
    use file_studio::{generated::StagedOutput,tasks::{Action,journal::Journal}};
    const ENV:&str="FILESTUDIO_GENERATION_CRASH_FIXTURE";
    if let Some(root)=std::env::var_os(ENV){
        let root=PathBuf::from(root);
        let stage=StagedOutput::new_tracked(&root.join("result.zip"),&Journal::new(root.join("journal"))).unwrap();
        fs::write(stage.payload(),b"partial unverified output").unwrap();
        std::process::exit(94);
    }
    let t=Temp::new();
    let status=std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact","crash_during_generated_staging_is_inspectable","--nocapture"]).env(ENV,&t.0).status().unwrap();
    assert_eq!(status.code(),Some(94));
    let journal=Journal::new(t.p("journal"));
    let recovered=journal.load().unwrap();
    assert_eq!(recovered.pending.len(),1);
    let pending=&recovered.pending[0];
    assert_eq!(pending.plan.action,Action::GenerateStaging);
    assert!(pending.inspect().contains("Staging identity confirmed: true"));
    assert_eq!(fs::read(pending.plan.source.join("payload")).unwrap(),b"partial unverified output");
    assert!(!t.p("result.zip").exists());
    assert_eq!(journal.clear_completed().unwrap(),0);
}
#[test]
fn pause_checkpoint_resumes_or_cancels_without_deadlock(){
    use file_studio::tasks::Cancel;
    use std::time::{Duration,Instant};
    let control=Cancel::default();
    for cancel in [false,true]{
        control.pause();let worker=control.clone();
        let h=std::thread::spawn(move||worker.checkpoint());
        let deadline=Instant::now()+Duration::from_secs(2);
        while !control.paused()&&Instant::now()<deadline{std::thread::sleep(Duration::from_millis(1));}
        assert!(control.paused()&&!h.is_finished());
        if cancel{control.cancel();}else{control.resume();}
        assert_eq!(h.join().unwrap(),cancel);
        assert!(!control.paused());
    }
}
#[test]
fn prepared_transfer_keeps_both_and_never_overwrites() {
    use file_studio::{operations::*,tasks::{Cancel,journal::Journal}};
    let t=Temp::new();create_directory(&t.p("in")).unwrap();create_directory(&t.p("out")).unwrap();
    fs::write(t.p("in/a.txt"),b"source").unwrap();fs::write(t.p("out/a.txt"),b"existing").unwrap();
    let paths=vec![t.p("in/a.txt")];let j=Journal::new(t.p("journal"));
    assert!(PreparedTransfer::prepare(&paths,&t.p("out"),Transfer::Copy,Collision::Reject).is_err());
    let skip=PreparedTransfer::prepare(&paths,&t.p("out"),Transfer::Copy,Collision::Skip).unwrap().execute(&j,&Cancel::default(),|_,_,_|{});
    assert_eq!(skip.skipped.len(),1);assert!(skip.records.is_empty());
    let plan=PreparedTransfer::prepare(&paths,&t.p("out"),Transfer::Copy,Collision::KeepBoth).unwrap();
    assert_eq!(plan.preview().next().unwrap().destination.file_name(),Some(OsStr::new("a (2).txt")));
    let result=plan.execute(&j,&Cancel::default(),|_,_,_|{});
    assert!(result.records[0].result.is_ok());assert_eq!(fs::read(t.p("out/a.txt")).unwrap(),b"existing");
    assert_eq!(fs::read(t.p("out/a (2).txt")).unwrap(),b"source");
    let plan=PreparedTransfer::prepare(&paths,&t.p("out"),Transfer::Copy,Collision::KeepBoth).unwrap();
    fs::write(t.p("out/a (3).txt"),b"new collision").unwrap();
    let result=plan.execute(&j,&Cancel::default(),|_,_,_|{});
    assert!(result.records[0].result.is_err());assert_eq!(fs::read(t.p("out/a (3).txt")).unwrap(),b"new collision");
    assert_eq!(j.load().unwrap().records.len(),2);
}
#[test]
fn transfer_rejects_replaced_destination_and_stale_selection() {
    use file_studio::{operations::*,tasks::{Action,Cancel,journal::Journal}};
    let t=Temp::new();create_directory(&t.p("out")).unwrap();fs::write(t.p("a"),b"original").unwrap();
    let selection=Selected::capture(&t.p("a")).unwrap();
    let mut clip=Clipboard::new(ClipboardMode::Cut,vec![t.p("a")]).unwrap();
    let plan=PreparedTransfer::prepare(&[t.p("a")],&t.p("out"),Transfer::Move,Collision::Reject).unwrap();
    fs::rename(t.p("out"),t.p("old-out")).unwrap();create_directory(&t.p("out")).unwrap();
    let r=plan.execute(&Journal::new(t.p("journal")),&Cancel::default(),|_,_,_|{});
    assert_eq!(r.unstarted,1);assert!(r.records.is_empty());assert!(t.p("a").exists());
    fs::rename(t.p("a"),t.p("old-a")).unwrap();fs::write(t.p("a"),b"replacement").unwrap();
    assert!(selection.plan(Action::Recycle,None).is_err());assert!(clip.paste(&t.p("out"))[0].1.is_err());assert!(!t.p("out/a").exists());
}
#[test]
fn guarded_group_rejects_replaced_created_folder(){
    use file_studio::tasks::*;
    let t=Temp::new();fs::write(t.p("source"),b"keep").unwrap();
    let plans=vec![Plan::create(t.p("group"),true),Plan::existing(Action::Move,t.p("source"),Some(t.p("group/source"))).unwrap()];
    let n=run_batch_guarded(plans,&Cancel::default(),true,|n,r|{
        assert!(r.result.is_ok());if n==1{fs::rename(t.p("group"),t.p("original-group")).unwrap();create_directory(&t.p("group")).unwrap();}
    });
    assert_eq!(n,1);assert!(t.p("source").exists());assert!(!t.p("group/source").exists());
}
#[test]
fn missing_source_stamp_is_rejected(){
    use file_studio::tasks::*;
    let t=Temp::new();fs::write(t.p("source"),b"keep").unwrap();
    let mut p=Plan::existing(Action::Move,t.p("source"),Some(t.p("target"))).unwrap();p.expected=None;
    assert!(run(p).result.is_err());assert!(t.p("source").exists());assert!(!t.p("target").exists());
}
#[test]
fn scan_depth_limit_cancel_and_omission(){
    use file_studio::{scan::*,tasks::Cancel};
    let t=Temp::new();create_directory(&t.p("sub")).unwrap();fs::write(t.p("sub/b"),b"b").unwrap();fs::write(t.p("a"),b"a").unwrap();
    let c=Cancel::default();let mut rows=Vec::new();
    let s=walk(&t.0,Limits{max_depth:1,max_entries:100,include_hidden:true},&c,|e,_|rows.push(e.name.clone()),|_|{}).unwrap();
    assert_eq!(s.files,1);assert_eq!(s.directories,1);assert_eq!(s.depth_limited,1);assert_eq!(rows.len(),2);
    let s=walk(&t.0,Limits{max_depth:64,max_entries:1,include_hidden:true},&c,|_,_|{},|_|{}).unwrap();assert!(s.truncated);
    let s=walk(&t.0,Limits::default(),&c,|_,_|c.cancel(),|_|{}).unwrap();assert!(s.cancelled);
}
#[test]
fn tab_capacity_is_enforced_at_runtime(){
    use file_studio::session::Tabs;let t=Temp::new();let mut tabs=Tabs::new(&t.0).unwrap();
    for _ in 1..64{tabs.duplicate();}assert_eq!(tabs.tabs.len(),64);assert!(tabs.add(&t.0).is_err());tabs.duplicate();assert_eq!(tabs.tabs.len(),64);
    assert!(tabs.encode().is_ok());tabs.close(0,false).unwrap();tabs.duplicate();assert!(!tabs.restore());assert_eq!(tabs.tabs.len(),64);
}
#[cfg(windows)]
#[test]
fn directory_named_streams_preserved_by_copy(){
    let t=Temp::new();create_directory(&t.p("original")).unwrap();
    fs::write(t.p("original/child.txt"),b"content").unwrap();
    let mut stream=t.p("original").into_os_string();stream.push(":filestudio-test");
    fs::write(PathBuf::from(stream),b"directory metadata").unwrap();
    copy_path(&t.p("original"),&t.p("copy")).unwrap();
    verify_tree(&t.p("original"),&t.p("copy")).unwrap();
    let mut stream=t.p("copy").into_os_string();stream.push(":filestudio-test");
    assert_eq!(fs::read(PathBuf::from(stream)).unwrap(),b"directory metadata");
}
#[test] fn browse_unicode_and_metadata() {
    let t=Temp::new(); fs::write(t.p("资料.txt"),b"abc").unwrap(); create_directory(&t.p("sub")).unwrap();
    let r=list(&t.0,Sort::Name,false,None).unwrap();
    assert_eq!(r.len(),2); assert_eq!(r[0].kind,Kind::Directory);
    assert_eq!(r[1].size,Some(3)); assert_eq!(list(&t.0,Sort::Name,false,Some("资料")).unwrap().len(),1);
    let mut s=DirectoryStream::open(&t.0).unwrap(); assert_eq!(s.batch(1).unwrap().len(),1);
    assert_eq!(s.batch(1).unwrap().len(),1); assert!(s.batch(1).unwrap().is_empty());
    assert!(s.batch(0).is_err());
}
#[test] fn create_and_name_validation() {
    let t=Temp::new(); let f=t.p("a.txt"); create_file(&f).unwrap(); assert!(create_file(&f).is_err());
    for n in ["","..","a/b","a\\b","CON.txt","COM1","LPT².txt","a.","a ","a:b"] { assert!(validate_name(OsStr::new(n)).is_err(),"{n}"); }
}
#[test] fn copy_recursive_no_overwrite() {
    let t=Temp::new(); create_directory(&t.p("src")).unwrap(); create_directory(&t.p("src/nested")).unwrap();
    fs::write(t.p("src/nested/a.txt"),b"original").unwrap();
    copy_path(&t.p("src"),&t.p("dst")).unwrap(); assert_eq!(fs::read(t.p("dst/nested/a.txt")).unwrap(),b"original");
    fs::write(t.p("dst/nested/a.txt"),b"keep").unwrap();
    assert!(copy_path(&t.p("src"),&t.p("dst")).is_err());
    assert_eq!(fs::read(t.p("dst/nested/a.txt")).unwrap(),b"keep");
    assert!(copy_path(&t.p("src"),&t.p("src/nested/loop")).is_err());
    assert!(!t.p("src/nested/loop").exists());
}
#[test] fn rename_move_conflict() {
    let t=Temp::new(); fs::write(t.p("a.txt"),b"x").unwrap(); fs::write(t.p("occupied"),b"y").unwrap();
    assert!(move_path(&t.p("a.txt"),&t.p("occupied")).is_err());
    rename(&t.p("a.txt"),OsStr::new("b.txt")).unwrap(); assert!(!t.p("a.txt").exists());
    create_directory(&t.p("sub")).unwrap(); move_path(&t.p("b.txt"),&t.p("sub/b.txt")).unwrap();
    assert_eq!(fs::read(t.p("sub/b.txt")).unwrap(),b"x");
}
#[test] fn delete_requires_explicit_path_and_recursion() {
    let t=Temp::new(); create_directory(&t.p("sub")).unwrap(); fs::write(t.p("sub/a"),b"x").unwrap();
    assert!(recycle(&t.p("missing")).is_err()); assert!(t.p("sub/a").exists());
    assert!(delete_permanent(&t.p("sub"),false).is_err());
    delete_permanent(&t.p("sub"),true).unwrap(); assert!(!t.p("sub").exists());
    assert!(delete_permanent(Path::new("/"),true).is_err());
}
#[test] fn history_and_clipboard() {
    let t=Temp::new(); create_directory(&t.p("src")).unwrap(); create_directory(&t.p("dst")).unwrap();
    fs::write(t.p("src/a"),b"a").unwrap(); fs::write(t.p("src/b"),b"b").unwrap(); fs::write(t.p("dst/b"),b"keep").unwrap();
    let mut n=Navigator::new(&t.0).unwrap(); n.navigate(Path::new("src")).unwrap();
    assert_eq!(n.current(),t.p("src").canonicalize().unwrap()); assert!(n.navigate(Path::new("missing")).is_err());
    n.back().unwrap(); n.forward().unwrap(); n.up().unwrap(); assert_eq!(n.current(),t.0.canonicalize().unwrap());
    let mut c=Clipboard::new(ClipboardMode::Cut,vec![t.p("src/a"),t.p("src/b")]).unwrap();
    let r=c.paste(&t.p("dst")); assert!(r[0].1.is_ok()); assert!(r[1].1.is_err());
    assert!(!t.p("src/a").exists()); assert!(t.p("src/b").exists());
    fs::remove_file(t.p("dst/b")).unwrap(); assert!(c.paste(&t.p("dst"))[0].1.is_ok());
    assert!(c.paste(&t.p("dst")).is_empty());
}
#[cfg(unix)]
#[test] fn symlink_copy_does_not_publish_partial_tree() {
    use std::os::unix::fs::symlink;
    let t=Temp::new(); create_directory(&t.p("src")).unwrap(); fs::write(t.p("outside"),b"safe").unwrap();
    symlink(t.p("outside"),t.p("src/link")).unwrap();
    assert!(copy_path(&t.p("src"),&t.p("dst")).is_err());
    assert!(!t.p("dst").exists()); assert_eq!(fs::read(t.p("outside")).unwrap(),b"safe");
    assert!(delete_permanent(&t.p("src"),true).is_err());
    assert!(t.p("outside").exists());
}

#[test] fn verify_and_group(){
    let t=Temp::new();fs::write(t.p("a.txt"),b"abc").unwrap();fs::write(t.p("b.txt"),b"xyz").unwrap();
    copy_path(&t.p("a.txt"),&t.p("copy")).unwrap();verify_tree(&t.p("a.txt"),&t.p("copy")).unwrap();
    fs::write(t.p("copy"),b"def").unwrap();assert!(verify_tree(&t.p("a.txt"),&t.p("copy")).is_err());
    let result=group_into_directory(&t.0,OsStr::new("group"),&[t.p("a.txt"),t.p("b.txt")]).unwrap();
    assert!(result.iter().all(|(_,r)|r.is_ok()));assert_eq!(fs::read(t.p("group/b.txt")).unwrap(),b"xyz");
}
#[test] fn selection_restore_and_tabs(){
    use file_studio::session::*;
    let t=Temp::new();create_directory(&t.p("sub")).unwrap();fs::write(t.p("a.txt"),b"a").unwrap();fs::write(t.p("b.txt"),b"b").unwrap();
    let entries=list(&t.0,Sort::Name,false,None).unwrap();
    let mut s=Selection::default();s.set(entries.iter().map(|e|e.path.clone()));s.set(Vec::new());assert_eq!(s.restore(&entries),0);assert_eq!(s.current().len(),3);
    let mut tabs=Tabs::new(&t.0).unwrap();tabs.current_mut().state.filter="a".into();
    tabs.current_mut().change(|n|n.navigate(Path::new("sub"))).unwrap();assert!(tabs.current().state.filter.is_empty());
    tabs.current_mut().change(|n|n.back()).unwrap();assert_eq!(tabs.current().state.filter,"a");
    tabs.add(&t.p("sub")).unwrap();tabs.current_mut().pinned=true;assert!(tabs.close(1,false).is_err());tabs.close(1,true).unwrap();assert!(tabs.restore());assert!(tabs.current().pinned);
}
#[test] fn volume_and_locations_query(){assert!(!file_studio::platform::volumes().unwrap().is_empty());let _=file_studio::platform::locations();}

#[test]fn task_revalidation_and_undo(){
    use file_studio::tasks::*;
    let t=Temp::new();fs::write(t.p("a"),b"original").unwrap();
    let stale=Plan::existing(Action::Move,t.p("a"),Some(t.p("b"))).unwrap();
    fs::write(t.p("a"),b"changed and longer").unwrap();assert!(run(stale).result.is_err());assert!(!t.p("b").exists());
    let r=run(Plan::existing(Action::Move,t.p("a"),Some(t.p("b"))).unwrap());
    assert!(r.result.is_ok());assert!(r.reversible);let p=r.undo_plan().unwrap();assert!(run(p).result.is_ok());assert!(t.p("a").exists());
    let r=run(Plan::create(t.p("empty"),false));assert!(r.reversible);fs::write(t.p("empty"),b"new data").unwrap();assert!(r.undo_plan().is_err());
    let cancel=Cancel::default();cancel.cancel();assert_eq!(run_batch(vec![Plan::create(t.p("never"),false)],&cancel,|_,_|panic!()),0);assert!(!t.p("never").exists());
}

#[test] fn failed_group_creation_blocks_dependent_move(){
    use file_studio::tasks::*;
    let t=Temp::new();create_directory(&t.p("group")).unwrap();fs::write(t.p("source"),b"untouched").unwrap();
    let plans=vec![Plan::create(t.p("group"),true),Plan::existing(Action::Move,t.p("source"),Some(t.p("group/source"))).unwrap()];
    let n=run_batch_guarded(plans,&Cancel::default(),true,|_,r|assert!(r.result.is_err()));
    assert_eq!(n,1);assert!(t.p("source").exists());assert!(!t.p("group/source").exists());
}

#[test]fn session_roundtrip_and_corruption(){
    use file_studio::session::*;
    let t=Temp::new();create_directory(&t.p("资料")).unwrap();let mut tabs=Tabs::new(&t.0).unwrap();
    tabs.current_mut().state.filter="文档".into();tabs.current_mut().state.view=View::List;tabs.current_mut().title=Some("工作".into());
    tabs.current_mut().change(|n|n.navigate(Path::new("资料"))).unwrap();tabs.duplicate();tabs.current_mut().pinned=true;
    let bytes=tabs.encode().unwrap();let mut restored=Tabs::decode(&bytes).unwrap();
    assert_eq!(restored.tabs.len(),2);assert_eq!(restored.active,1);assert!(restored.current().pinned);
    restored.current_mut().change(|n|n.back()).unwrap();assert_eq!(restored.current().state.filter,"文档");assert_eq!(restored.current().state.view,View::List);
    assert!(Tabs::decode(&bytes[..bytes.len()-1]).is_err());assert!(Tabs::decode(b"bad").is_err());
    let path=t.p("session.bin");tabs.save(&path).unwrap();restored.save(&path).unwrap();assert_eq!(Tabs::load(&path).unwrap().active,1);
}

#[cfg(windows)]
#[test] fn case_only_rename_and_named_streams(){
    let t=Temp::new();let f=t.p("alpha.txt");fs::write(&f,b"main").unwrap();
    let id=platform::identity(&f).unwrap();
    let renamed=rename(&f,OsStr::new("Alpha.txt")).unwrap();
    assert_eq!(platform::identity(&renamed).unwrap(),id);
    assert!(fs::read_dir(&t.0).unwrap().any(|e|e.unwrap().file_name()=="Alpha.txt"));
    let mut stream=renamed.as_os_str().to_owned();stream.push(":filestudio-test");fs::write(PathBuf::from(stream),b"secondary").unwrap();
    let target=t.p("copy.txt");copy_path(&renamed,&target).unwrap();
    verify_tree(&renamed,&target).unwrap();
    let mut stream=target.as_os_str().to_owned();stream.push(":filestudio-test");fs::write(PathBuf::from(stream),b"changedxx").unwrap();
    assert!(verify_tree(&renamed,&target).is_err());
}
#[test]fn nested_tree_and_timestamps(){
    let t=Temp::new();let mut p=t.p("src");create_directory(&p).unwrap();
    for _ in 0..24{p.push("d");create_directory(&p).unwrap();}
    fs::write(p.join("file"),b"file").unwrap();let dst=t.p("dst");
    copy_path(&t.p("src"),&dst).unwrap();verify_tree(&t.p("src"),&dst).unwrap();
    assert_eq!(fs::metadata(t.p("src")).unwrap().modified().unwrap(),fs::metadata(&dst).unwrap().modified().unwrap());
}

#[test]fn move_history_redo(){
    use file_studio::tasks::*;
    let t=Temp::new();fs::write(t.p("a"),b"move").unwrap();let mut h=History::default();
    h.push(run(Plan::existing(Action::Move,t.p("a"),Some(t.p("b"))).unwrap()));
    h.push(run(h.undo_last().unwrap()));assert!(t.p("a").exists());assert!(!t.p("b").exists());
    h.push(run(h.redo_last().unwrap()));assert!(!t.p("a").exists());assert_eq!(fs::read(t.p("b")).unwrap(),b"move");
}

#[test]fn cancelled_copy_never_publishes_partial_destination(){
    struct Stop{cancelled:bool,seen:bool}
    impl file_studio::CopyObserver for Stop{
        fn cancelled(&self)->bool{self.cancelled}
        fn progress(&mut self,n:u64,_:u64){if n>0{self.seen=true;self.cancelled=true;}}
    }
    let t=Temp::new();let src=t.p("large.bin");fs::write(&src,vec![42u8;8*1024*1024]).unwrap();
    let dest=t.p("destination.bin");let mut observer=Stop{cancelled:false,seen:false};
    assert!(file_studio::copy_path_observed(&src,&dest,&mut observer).is_err());
    assert!(observer.seen);assert!(!dest.exists());assert_eq!(fs::metadata(&src).unwrap().len(),8*1024*1024);
    assert!(!fs::read_dir(&t.0).unwrap().any(|e|e.unwrap().file_name().to_string_lossy().starts_with(".filestudio-stage-")));
}

#[test]fn picker_modes_and_no_implicit_write(){
    use file_studio::picker::*;
    let t=Temp::new();let existing=t.p("资料.txt");fs::write(&existing,b"existing").unwrap();
    create_directory(&t.p("folder")).unwrap();
    let result=t.p("result.json");
    let args=vec!["save".into(),t.0.clone().into_os_string(),result.clone().into_os_string(),"--ext".into(),"txt".into()];
    let request=Request::parse(&args).unwrap();
    let s=request.choose(&t.0,&[],OsStr::new("资料")).unwrap();assert!(s.existing_save_target);
    assert_eq!(s.paths[0],existing.canonicalize().unwrap());
    assert_eq!(fs::read(&existing).unwrap(),b"existing");
    assert!(request.choose(&t.0,&[],OsStr::new("../bad")).is_err());
    assert!(request.choose(&t.0,&[],OsStr::new("wrong.pdf")).is_err());
    let new=request.choose(&t.0,&[],OsStr::new("new")).unwrap();assert!(!new.existing_save_target);
    assert!(!t.p("new.txt").exists());request.write_result(&new).unwrap();assert!(request.write_result(&new).is_err());
    assert!(fs::read_to_string(&result).unwrap().contains("new.txt"));
    let mut open=request.clone();open.mode=Mode::Open;open.multiple=true;
    assert!(open.choose(&t.0,&[existing.clone()],OsStr::new("")).is_ok());
    assert!(open.choose(&t.0,&[t.p("folder")],OsStr::new("")).is_err());
    open.mode=Mode::Folder;open.multiple=false;
    assert_eq!(open.choose(&t.0,&[],OsStr::new("")).unwrap().paths[0],t.0.canonicalize().unwrap());
}

#[test]fn preferences_privacy_and_selection_glob(){
    use file_studio::navigation::*;
    let t=Temp::new();create_directory(&t.p("folder")).unwrap();fs::write(t.p("资料.TXT"),b"data").unwrap();
    let mut p=Preferences::default();assert!(p.pin(&t.p("folder")).unwrap());assert!(!p.pin(&t.p("folder")).unwrap());
    p.visit(&t.p("资料.TXT").canonicalize().unwrap());assert!(p.recent.is_empty());
    p.remember_recent=true;p.visit(&t.p("资料.TXT").canonicalize().unwrap());assert_eq!(p.recent.len(),1);
    p.shape=Shape::Studio;p.startup=Startup::Folder;p.startup_folder=Some(t.0.canonicalize().unwrap());
    let restored=Preferences::decode(&p.encode().unwrap()).unwrap();assert_eq!(restored.shape,Shape::Studio);assert_eq!(restored.recent.len(),1);
    p.remember_recent=false;assert!(Preferences::decode(&p.encode().unwrap()).unwrap().recent.is_empty());
    assert!(glob_match("资*.txt","资料.TXT"));assert!(glob_match("??.TXT","资料.txt"));assert!(!glob_match("*.png","资料.TXT"));
    assert_eq!(matching_paths(&list(&t.0,Sort::Name,false,None).unwrap(),"*.txt").len(),1);
}

#[test]fn journal_durable_intent_and_recovery(){
    use file_studio::tasks::{*,journal::*};
    let t=Temp::new();let j=Journal::new(t.p("journal"));
    fs::write(t.p("a"),b"source").unwrap();
    let p=Plan::existing(Action::Move,t.p("a"),Some(t.p("b"))).unwrap();
    let ticket=j.begin(&p).unwrap();
    let recovery=j.load().unwrap();assert_eq!(recovery.pending.len(),1);assert!(recovery.records.is_empty());
    assert!(t.p("a").exists());assert!(!t.p("b").exists());assert!(recovery.pending[0].inspect().contains("Source: present"));
    let r=run(p);assert!(r.result.is_ok());j.finish(ticket,&r).unwrap();
    let recovery=j.load().unwrap();assert!(recovery.pending.is_empty());assert_eq!(recovery.records.len(),1);
    assert!(!recovery.records[0].reversible);assert_eq!(recovery.records[0].target.as_ref().unwrap(),&t.p("b").canonicalize().unwrap());
    let _unfinished=j.begin(&Plan::create(t.p("never"),false)).unwrap();
    assert_eq!(j.clear_completed().unwrap(),1);assert_eq!(j.load().unwrap().pending.len(),1);
    assert!(!t.p("never").exists());
    let blocked=Journal::new(t.p("not-a-directory"));fs::write(blocked.root(),b"unavailable").unwrap();
    let n=run_batch_journaled(vec![Plan::create(t.p("blocked"),false)],&Cancel::default(),false,Some(&blocked),|_,r|assert!(r.result.is_err()),|_,_|{});
    assert_eq!(n,1);assert!(!t.p("blocked").exists());
}
#[test]fn new_directories_inherit_view_but_restore_explicit_state(){
    use file_studio::session::*;
    let t=Temp::new();create_directory(&t.p("a")).unwrap();create_directory(&t.p("b")).unwrap();
    let mut tabs=Tabs::new(&t.0).unwrap();tabs.current_mut().state.view=View::Columns;
    tabs.current_mut().change(|n|n.navigate(Path::new("a"))).unwrap();assert_eq!(tabs.current().state.view,View::Columns);
    tabs.current_mut().state.view=View::Grid;
    tabs.current_mut().change(|n|n.navigate(Path::new("../b"))).unwrap();assert_eq!(tabs.current().state.view,View::Grid);
    tabs.current_mut().change(|n|n.back()).unwrap();assert_eq!(tabs.current().state.view,View::Grid);
}

#[test] fn split_window_session_roundtrip(){
    use file_studio::session::{Tabs,WindowSession,View};let t=Temp::new();
    let mut first=Tabs::new(&t.0).unwrap();first.current_mut().state.view=View::Grid;
    let mut other=Tabs::new(&t.0).unwrap();other.duplicate();other.current_mut().state.view=View::List;
    let s=WindowSession{tabs:first,other:Some(other),active_first:false,stacked:true,ratio:65};
    let p=t.p("layout.bin");s.save(&p).unwrap();let r=WindowSession::load(&p).unwrap();
    assert_eq!(r.ratio,65);assert!(!r.active_first&&r.stacked);assert_eq!(r.tabs.current().state.view,View::Grid);assert_eq!(r.other.unwrap().tabs.len(),2);
    assert!(WindowSession::decode(b"FSWIN\x01").is_err());
}

#[test]fn command_index_is_bounded_and_matches_aliases(){
    use file_studio::navigation::{CommandItem,match_commands};let items=[CommandItem{id:1,label:"New folder",keywords:"create 新建 文件夹"},CommandItem{id:2,label:"New file",keywords:"create 新建 文件"},CommandItem{id:3,label:"Recycle",keywords:"delete 删除"}];
    assert_eq!(match_commands(&items,"> folder")[0].id,1);assert_eq!(match_commands(&items,"删除")[0].id,3);assert_eq!(match_commands(&items,"new").len(),2);assert!(match_commands(&items,"unsupported").is_empty());
}

#[test]fn tab_group_transfer_preserves_state_and_pinned_tabs(){
    use file_studio::session::Tabs;let t=Temp::new();let mut a=Tabs::new(&t.0).unwrap();a.current_mut().pinned=true;
    a.duplicate();a.current_mut().pinned=false;a.current_mut().group=Some("工作".into());a.current_mut().state.filter="notes".into();
    let b=Tabs::from_tab(a.current().clone());let bytes=b.encode().unwrap();let mut b=Tabs::decode(&bytes).unwrap();assert_eq!(b.current().group.as_deref(),Some(std::ffi::OsStr::new("工作")));assert_eq!(b.current().state.filter,"notes");
    let removed=a.transfer_out(1).unwrap();assert!(a.current().pinned);assert!(a.transfer_out(0).is_err());b.insert_tab(removed).unwrap();b.current_mut().pinned=true;b.close_others();assert_eq!(b.tabs.len(),1);
}

#[cfg(windows)]
#[test] fn hardlink_cross_volume_preflight_keeps_source(){
    let t=Temp::new();let p=t.p("original");fs::write(&p,b"shared").unwrap();fs::hard_link(&p,t.p("alias")).unwrap();
    assert!(file_studio::platform::verify_cross_volume_eligible(&p,&mut NoopObserver).is_err());
    assert_eq!(fs::read(&p).unwrap(),b"shared");
}
