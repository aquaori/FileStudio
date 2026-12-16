use file_studio::{plugins::{*,official::*},scan::Limits,tasks::{Cancel,journal::Journal}};
use std::{fs,io,path::{Path,PathBuf},sync::{Arc,Barrier,atomic::{AtomicUsize,Ordering}},time::{Duration,SystemTime,UNIX_EPOCH},ffi::OsString};
struct Temp(PathBuf);
impl Temp{
    fn new()->Self{
        static SEQ:AtomicUsize=AtomicUsize::new(0);
        let root=std::env::temp_dir().join(format!("fs-plugin-test-{}-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(),SEQ.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&root).unwrap();Self(root)
    }
    fn p(&self,p:&str)->PathBuf{self.0.join(p)}
}
impl Drop for Temp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
static ALL:&[Policy]=&[Policy::OnDemand,Policy::Prewarm,Policy::WarmPool,Policy::Persistent,Policy::Scheduled];
static TEST:&[Manifest]=&[
    Manifest{id:"official.test",name:"Test",version:"1",host_api:1,dependencies:&[],units:&[UnitManifest{id:"work",policies:ALL,estimated_mib:5,idle_seconds:60}],commands:&[Command{id:"test.run",label:"Run",unit:"work",scope:"test-only"}]},
    Manifest{id:"official.second",name:"Second",version:"1",host_api:1,dependencies:&["official.test"],units:&[UnitManifest{id:"job",policies:&[Policy::OnDemand],estimated_mib:5,idle_seconds:0}],commands:&[Command{id:"test.second",label:"Run second",unit:"job",scope:"test-only"}]}
];
fn state(rt:&Runtime,id:&str)->UnitStatus{rt.status().into_iter().find(|s|s.id==id).unwrap().units.remove(0)}
fn runtime(settings:Option<PathBuf>)->Runtime{Runtime::open(TEST,settings,Budget::default()).unwrap()}
#[test]
fn host_shutdown_cancels_jobs_without_disabling_persisted_modules(){
    let temp=Temp::new();let cfg=temp.p("plugins.cfg");let rt=runtime(Some(cfg.clone()));
    rt.set_enabled("official.test",true).unwrap();
    let active=rt.acquire("official.test","work",Trigger::Foreground,&Cancel::default(),|_|Ok(42u32)).unwrap();
    rt.shutdown();assert!(active.cancel().requested());assert!(!active.is_current());
    assert!(rt.available_commands().is_empty());assert!(rt.set_enabled("official.test",false).is_err());
    assert!(rt.acquire("official.test","work",Trigger::Foreground,&Cancel::default(),|_|Ok(())).is_err());
    drop(active);assert_eq!(rt.usage(),Usage::default());
    let next=runtime(Some(cfg));assert_eq!(state(&next,"official.test").phase,Phase::Dormant);
}
#[test]
fn disabled_and_enabled_dormant_are_inert_across_restart(){
    let temp=Temp::new();let cfg=temp.p("plugins.cfg");let rt=runtime(Some(cfg.clone()));
    assert!(!cfg.exists());assert!(rt.available_commands().is_empty());assert_eq!(rt.usage(),Usage::default());
    let attempts=AtomicUsize::new(0);
    assert!(rt.acquire("official.test","work",Trigger::Foreground,&Cancel::default(),|_|{attempts.fetch_add(1,Ordering::SeqCst);Ok(())}).is_err());
    assert_eq!(attempts.load(Ordering::SeqCst),0);
    assert!(rt.set_enabled("official.second",true).is_err());
    rt.set_enabled("official.test",true).unwrap();
    assert_eq!(state(&rt,"official.test").phase,Phase::Dormant);assert_eq!(rt.usage(),Usage::default());assert_eq!(rt.available_commands().len(),1);
    rt.set_enabled("official.second",true).unwrap();assert!(rt.set_enabled("official.test",false).is_err());
    rt.set_enabled("official.second",false).unwrap();rt.set_enabled("official.test",false).unwrap();
    let again=runtime(Some(cfg));
    assert!(!again.status()[0].enabled);assert_eq!(again.usage(),Usage::default());
    assert!(again.available_commands().is_empty());
}
#[test]
fn explicit_grants_first_paint_and_pressure_gates(){
    let rt=runtime(None);rt.set_enabled("official.test",true).unwrap();
    let fail=|trigger|rt.acquire("official.test","work",trigger,&Cancel::default(),|_|Ok(())).is_err();
    assert!(fail(Trigger::Prewarm));assert!(fail(Trigger::Maintenance));
    rt.set_grants("official.test",Grants{prewarm:true,predictive_read:false,background:true}).unwrap();
    assert!(fail(Trigger::Prewarm));rt.set_ui_ready();
    assert!(fail(Trigger::PredictiveRead));
    let lease=rt.acquire("official.test","work",Trigger::Prewarm,&Cancel::default(),|_|Ok(7u32)).unwrap();
    assert_eq!(state(&rt,"official.test").phase,Phase::Prewarming);drop(lease);
    assert_eq!(state(&rt,"official.test").phase,Phase::WarmIdle);
    let lease=rt.acquire("official.test","work",Trigger::Maintenance,&Cancel::default(),|_|->io::Result<u32>{panic!("warm engine should be reused")}).unwrap();
    assert_eq!(*lease.engine(),7);assert_eq!(state(&rt,"official.test").phase,Phase::Maintaining);
    rt.set_pressure(Pressure::High);assert!(lease.cancel().requested());drop(lease);
    assert_eq!(rt.usage(),Usage::default());assert!(fail(Trigger::Prewarm));assert!(fail(Trigger::Maintenance));
    let active=rt.acquire("official.test","work",Trigger::Foreground,&Cancel::default(),|_|Ok(9u32)).unwrap();
    rt.set_pressure(Pressure::High);assert!(!active.cancel().requested());assert!(active.is_current());drop(active);assert_eq!(rt.usage(),Usage::default());
}
#[test]
fn concurrent_initialization_is_single_flight(){
    let rt=runtime(None);rt.set_enabled("official.test",true).unwrap();
    let init_count=Arc::new(AtomicUsize::new(0));let barrier=Arc::new(Barrier::new(3));
    let mut joins=Vec::new();
    for _ in 0..2{
        let rt=rt.clone();let count=init_count.clone();let barrier=barrier.clone();
        joins.push(std::thread::spawn(move||{
            barrier.wait();
            let lease=rt.acquire("official.test","work",Trigger::Foreground,&Cancel::default(),|_|{
                count.fetch_add(1,Ordering::SeqCst);std::thread::sleep(Duration::from_millis(100));Ok(123u32)
            }).unwrap();
            assert_eq!(*lease.engine(),123);assert!(lease.is_current());
        }));
    }
    barrier.wait();for j in joins{j.join().unwrap();}
    assert_eq!(init_count.load(Ordering::SeqCst),1);
    assert_eq!(state(&rt,"official.test").initialization_count,1);
}
#[test]
fn disable_closes_admission_before_active_task_drains(){
    let rt=runtime(None);rt.set_enabled("official.test",true).unwrap();
    let old=rt.acquire("official.test","work",Trigger::Foreground,&Cancel::default(),|_|Ok(())).unwrap();
    rt.set_enabled("official.test",false).unwrap();
    assert!(old.cancel().requested());assert!(!old.is_current());assert!(rt.available_commands().is_empty());
    assert_eq!(state(&rt,"official.test").phase,Phase::Disabling);
    assert!(rt.acquire("official.test","work",Trigger::Foreground,&Cancel::default(),|_|->io::Result<()>{panic!("disabled factory executed")}).is_err());
    assert!(rt.set_enabled("official.test",true).is_err());drop(old);
    assert_eq!(state(&rt,"official.test").phase,Phase::Disabled);assert_eq!(rt.usage(),Usage::default());
    rt.set_enabled("official.test",true).unwrap();
    let next=rt.acquire("official.test","work",Trigger::Foreground,&Cancel::default(),|_|Ok(())).unwrap();
    assert!(next.is_current());
}
#[test]
fn disable_while_initializing_drops_resource_without_resurrection(){
    struct Engine(Arc<AtomicUsize>);
    impl Drop for Engine{fn drop(&mut self){self.0.fetch_add(1,Ordering::SeqCst);}}
    let rt=runtime(None);rt.set_enabled("official.test",true).unwrap();
    let drops=Arc::new(AtomicUsize::new(0));let (tx,rx)=std::sync::mpsc::channel();let (done,wait)=std::sync::mpsc::channel();
    let copy=rt.clone();let c=drops.clone();
    let thread=std::thread::spawn(move||{
        let result=copy.acquire("official.test","work",Trigger::Foreground,&Cancel::default(),|cancel|{
            tx.send(()).unwrap();wait.recv_timeout(Duration::from_secs(5)).unwrap();assert!(cancel.requested());Ok(Engine(c))
        });
        assert!(result.is_err());
    });
    rx.recv_timeout(Duration::from_secs(5)).unwrap();rt.set_enabled("official.test",false).unwrap();
    assert_eq!(state(&rt,"official.test").phase,Phase::Disabling);done.send(()).unwrap();thread.join().unwrap();
    assert_eq!(drops.load(Ordering::SeqCst),1);assert_eq!(rt.usage(),Usage::default());assert_eq!(state(&rt,"official.test").phase,Phase::Disabled);
}
#[test]
fn faults_require_retry_and_repeated_enable_disable_releases_everything(){
    let rt=runtime(None);rt.set_enabled("official.test",true).unwrap();
    let error=rt.acquire("official.test","work",Trigger::Foreground,&Cancel::default(),|_|->io::Result<()>{Err(io::Error::other("fixture failure"))});
    assert!(error.is_err());assert_eq!(state(&rt,"official.test").phase,Phase::Faulted);
    assert!(rt.acquire("official.test","work",Trigger::Foreground,&Cancel::default(),|_|->io::Result<()>{panic!("automatic retry")}).is_err());
    rt.retry("official.test","work").unwrap();
    for _ in 0..100{
        let lease=rt.acquire("official.test","work",Trigger::Foreground,&Cancel::default(),|_|Ok(())).unwrap();drop(lease);
        rt.set_enabled("official.test",false).unwrap();assert_eq!(rt.usage(),Usage::default());
        rt.set_enabled("official.test",true).unwrap();
    }
    assert_eq!(state(&rt,"official.test").phase,Phase::Dormant);
}
#[test]
fn foreground_can_reclaim_idle_engine_but_not_active_engine(){
    let rt=Runtime::open(TEST,None,Budget{max_engines:1,max_jobs:2,estimated_mib:5}).unwrap();
    rt.set_enabled("official.test",true).unwrap();rt.set_enabled("official.second",true).unwrap();
    let lease=rt.acquire("official.test","work",Trigger::Foreground,&Cancel::default(),|_|Ok(())).unwrap();
    assert!(rt.acquire("official.second","job",Trigger::Foreground,&Cancel::default(),|_|Ok(())).is_err());drop(lease);
    let second=rt.acquire("official.second","job",Trigger::Foreground,&Cancel::default(),|_|Ok(())).unwrap();
    assert_eq!(state(&rt,"official.test").phase,Phase::Dormant);drop(second);assert_eq!(rt.usage(),Usage::default());
}
#[test]
fn official_readonly_modules_return_real_data(){
    let t=Temp::new();fs::create_dir(t.p("a")).unwrap();fs::create_dir(t.p("b")).unwrap();
    fs::write(t.p("a/same.txt"),b"123").unwrap();fs::write(t.p("a/only.txt"),b"45").unwrap();fs::write(t.p("b/same.txt"),b"123").unwrap();
    let rt=OfficialRuntime::open(Some(t.p("plugins.cfg"))).unwrap();
    let c=Cancel::default();
    assert!(rt.storage(&t.p("a"),Limits::default(),&c).is_err());
    for id in [STORAGE,SEARCH,COMPARE]{rt.runtime().set_enabled(id,true).unwrap();}
    let storage=rt.storage(&t.p("a"),Limits::default(),&c).unwrap();
    assert_eq!(storage.logical_bytes,5);assert_eq!(storage.scan.files,2);assert_eq!(storage.groups.len(),2);
    let search=rt.search(&t.p("a"),"*.txt",true,Limits::default(),1,&c).unwrap();
    assert_eq!(search.matches,2);assert_eq!(search.rows.len(),1);
    let comparison=rt.compare(&t.p("a"),&t.p("b"),true,&c).unwrap();
    assert!(comparison.rows.iter().any(|r|r.relative==Path::new("same.txt")&&r.difference==Difference::ContentVerified));
    assert!(comparison.rows.iter().any(|r|r.relative==Path::new("only.txt")&&r.difference==Difference::OnlyLeft));
    assert_eq!(rt.runtime().usage(),Usage::default());
}
#[test]
fn duplicate_groups_verify_bytes_and_distinguish_hardlinks(){
    let t=Temp::new();fs::write(t.p("a"),b"123").unwrap();fs::write(t.p("b"),b"123").unwrap();fs::write(t.p("different"),b"124").unwrap();
    fs::hard_link(t.p("a"),t.p("alias")).unwrap();fs::create_dir(t.p("empty")).unwrap();fs::create_dir(t.p("not-empty")).unwrap();fs::write(t.p("not-empty/.hidden"),b"").unwrap();
    let rt=OfficialRuntime::open(None).unwrap();let c=Cancel::default();
    assert!(rt.duplicates(&t.0,Default::default(),&c).is_err());rt.runtime().set_enabled(STORAGE,true).unwrap();
    let r=rt.duplicates(&t.0,Default::default(),&c).unwrap();assert_eq!(r.groups.len(),1);assert_eq!(r.groups[0].members.len(),3);assert_eq!(r.groups[0].distinct_objects,2);
    assert_eq!(r.groups[0].members.iter().filter(|m|m.hardlink_alias).count(),1);assert_eq!(r.empty_directories.len(),1);assert!(r.empty_directories[0].ends_with("empty"));
    assert!(t.p("a").exists()&&t.p("b").exists()&&t.p("different").exists());
}
#[cfg(windows)]
#[test]
fn duplicate_detection_does_not_merge_different_named_streams(){
    let t=Temp::new();fs::write(t.p("a"),b"123").unwrap();fs::write(t.p("b"),b"123").unwrap();
    let mut stream=t.p("a").into_os_string();stream.push(":test");fs::write(PathBuf::from(stream),b"different stream").unwrap();
    let r=file_studio::duplicates::detect(&t.0,Default::default(),&Cancel::default()).unwrap();assert!(r.groups.is_empty());
}
#[test]
fn shelf_is_persisted_reference_only_and_rejects_same_path_replacement(){
    let t=Temp::new();fs::write(t.p("doc"),b"original").unwrap();
    let settings=t.p("plugins.cfg");let rt=OfficialRuntime::open(Some(settings.clone())).unwrap();let c=Cancel::default();
    assert!(!t.p("shelf.bin").exists());rt.runtime().set_enabled(SHELF,true).unwrap();assert!(!t.p("shelf.bin").exists());
    let first=rt.shelf_add(&[t.p("doc"),t.p("doc")],&c).unwrap();assert_eq!(first.len(),1);
    let id=first[0].id;rt.runtime().set_enabled(SHELF,false).unwrap();assert!(rt.shelf_list(&c).is_err());
    let rt=OfficialRuntime::open(Some(settings)).unwrap();rt.runtime().set_enabled(SHELF,true).unwrap();
    assert!(rt.shelf_list(&c).unwrap()[0].available);
    fs::rename(t.p("doc"),t.p("previous")).unwrap();fs::write(t.p("doc"),b"replacement").unwrap();
    assert!(!rt.shelf_list(&c).unwrap()[0].available);
    assert_eq!(rt.shelf_remove(&[id],&c).unwrap(),1);
    assert_eq!(fs::read(t.p("doc")).unwrap(),b"replacement");assert_eq!(fs::read(t.p("previous")).unwrap(),b"original");
}
#[test]
fn batch_rename_preview_no_overwrite_and_generation_guard(){
    let t=Temp::new();fs::write(t.p("a"),b"A").unwrap();fs::write(t.p("b"),b"B").unwrap();
    let rt=OfficialRuntime::open(Some(t.p("plugins.cfg"))).unwrap();let c=Cancel::default();let j=Journal::new(t.p("journal"));
    rt.runtime().set_enabled(BATCH,true).unwrap();
    assert!(rt.batch_preview(&[(t.p("a"),OsString::from("b"))],&c).is_err());
    let batch=rt.batch_preview(&[(t.p("a"),OsString::from("renamed"))],&c).unwrap();assert_eq!(batch.preview().count(),1);
    rt.runtime().set_enabled(BATCH,false).unwrap();rt.runtime().set_enabled(BATCH,true).unwrap();
    assert!(rt.batch_execute(batch,&j,&c).is_err());assert!(t.p("a").exists());
    let batch=rt.batch_preview(&[(t.p("a"),OsString::from("renamed"))],&c).unwrap();
    let out=rt.batch_execute(batch,&j,&c).unwrap();assert!(out.records[0].result.is_ok());assert_eq!(fs::read(t.p("renamed")).unwrap(),b"A");
    assert_eq!(j.load().unwrap().records.len(),1);
}
// Shutdown must not persist a disabled setting or allow a new activation.
