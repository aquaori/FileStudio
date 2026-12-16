//! Internal official plugin runtime. Manifests are inert data; only admitted calls
//! invoke a trusted factory. This is not a third-party code sandbox.
use crate::{self as core,tasks::Cancel};
use std::{any::Any,collections::{BTreeMap,BTreeSet},fs,io::{self,Read,Write},path::{Path,PathBuf},sync::{Arc,Mutex,MutexGuard,Condvar},time::{Duration,Instant}};
pub mod official;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Policy { OnDemand, Prewarm, WarmPool, Persistent, Scheduled }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Trigger { Foreground, Prewarm, PredictiveRead, Maintenance, Scheduled }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Pressure { Normal, Moderate, High }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Phase { Disabled, Dormant, Prewarming, Activating, Active, Maintaining, WarmIdle, Disabling, Faulted }
#[derive(Debug,Clone,Copy,PartialEq,Eq,Default)]
pub struct Grants { pub prewarm:bool,pub predictive_read:bool,pub background:bool }
impl Grants {
    fn bits(self)->u8{self.prewarm as u8|((self.predictive_read as u8)<<1)|((self.background as u8)<<2)}
    fn from_bits(b:u8)->io::Result<Self>{
        if b>7||b&2!=0&&b&1==0{return Err(core::invalid("invalid plugin grants"));}
        Ok(Self{prewarm:b&1!=0,predictive_read:b&2!=0,background:b&4!=0})
    }
}
#[derive(Debug,Clone,Copy)]
pub struct UnitManifest{
    pub id:&'static str,
    pub policies:&'static [Policy],
    /// Conservative admission estimate, not observed process memory.
    pub estimated_mib:u32,
    pub idle_seconds:u32,
}
#[derive(Debug,Clone,Copy)]
pub struct Command {
    pub id:&'static str,pub label:&'static str,pub unit:&'static str,
    pub scope:&'static str,
}
#[derive(Debug,Clone,Copy)]
pub struct Manifest{
    pub id:&'static str,pub name:&'static str,pub version:&'static str,pub host_api:u16,
    pub dependencies:&'static [&'static str],pub units:&'static [UnitManifest],pub commands:&'static [Command],
}
#[derive(Debug,Clone,Copy)]
pub struct Budget {pub max_engines:usize,pub max_jobs:usize,pub estimated_mib:u32}
impl Default for Budget{fn default()->Self{Self{max_engines:4,max_jobs:4,estimated_mib:96}}}
#[derive(Debug,Clone)]
pub struct UnitStatus{
    pub id:&'static str,pub phase:Phase,pub active:usize,pub generation:u64,
    pub initialization_count:u64,pub last_trigger:Option<Trigger>,pub fault:Option<String>,
    pub estimated_mib:u32,
}
#[derive(Debug,Clone)]
pub struct PluginStatus{
    pub id:&'static str,pub name:&'static str,pub version:&'static str,pub enabled:bool,pub grants:Grants,
    pub units:Vec<UnitStatus>,
}
#[derive(Debug,Default,Clone,Copy,PartialEq,Eq)]
pub struct Usage {pub engines:usize,pub jobs:usize,pub estimated_mib:u32}

type Engine=Arc<dyn Any+Send+Sync>;
#[derive(Clone)]struct Start {token:u64,trigger:Trigger,cancel:Cancel}
struct Active{trigger:Trigger,cancel:Cancel}
#[derive(Default)]struct Slot {
    start:Option<Start>, engine:Option<Engine>, active:BTreeMap<u64,Active>,
    idle_since:Option<Instant>, fault:Option<String>, last_trigger:Option<Trigger>,
    initialization_count:u64, releasing:bool,
}
struct Plugin {
    enabled:bool,grants:Grants,generation:u64,retiring:bool,units:BTreeMap<&'static str,Slot>,
}
struct State{
    plugins:BTreeMap<&'static str,Plugin>,next:u64,ready:bool,pressure:Pressure,closing:bool,
}
struct Shared{
    manifests:&'static [Manifest],budget:Budget,settings:Option<PathBuf>,state:Mutex<State>,changed:Condvar,
}
#[derive(Clone)]pub struct Runtime(Arc<Shared>);
struct Retired{plugin:&'static str,unit:&'static str,engine:Engine}
fn bad(s:impl Into<String>)->io::Error{io::Error::other(s.into())}
fn blocked(s:&'static str)->io::Error{io::Error::new(io::ErrorKind::WouldBlock,s)}
fn interrupted()->io::Error{io::Error::new(io::ErrorKind::Interrupted,"plugin request cancelled or stale")}
fn valid_id(s:&str)->bool{!s.is_empty()&&s.len()<=96&&s.bytes().all(|c|c.is_ascii_lowercase()||c.is_ascii_digit()||matches!(c,b'.'|b'-'|b'_'))}
fn validate(ms:&[Manifest],budget:Budget)->io::Result<()>{
    if ms.len()>128||budget.max_engines==0||budget.max_jobs==0||budget.estimated_mib==0{return Err(core::invalid("invalid plugin registry budget"));}
    let mut ids=BTreeSet::new();let mut commands=BTreeSet::new();
    for m in ms{
        if !valid_id(m.id)||!m.id.starts_with("official.")||!ids.insert(m.id)||m.host_api!=1||m.units.is_empty()||m.units.len()>16||m.commands.len()>64||m.name.is_empty()||m.version.is_empty(){return Err(core::invalid("invalid official manifest"));}
        let mut units=BTreeSet::new();
        for u in m.units{
            if !valid_id(u.id)||!units.insert(u.id)||u.policies.is_empty()||u.estimated_mib==0||u.idle_seconds>600||u.policies.contains(&Policy::WarmPool)&&u.idle_seconds==0{return Err(core::invalid("invalid unit manifest"));}
        }
        for c in m.commands{
            if !valid_id(c.id)||!commands.insert(c.id)||!units.contains(c.unit)||c.label.is_empty()||c.scope.is_empty(){return Err(core::invalid("invalid plugin command"));}
        }
    }
    fn check<'a>(ms:&[Manifest],id:&'a str,seen:&mut BTreeSet<&'a str>,stack:&mut BTreeSet<String>)->io::Result<()>{
        if seen.contains(id){return Ok(());}
        if !stack.insert(id.to_owned()){return Err(core::invalid("cyclic plugin dependency"));}
        let m=ms.iter().find(|m|m.id==id).ok_or_else(||core::invalid("unknown plugin dependency"))?;
        for d in m.dependencies{check(ms,d,seen,stack)?;}
        stack.remove(id);seen.insert(id);Ok(())
    }
    let mut seen=BTreeSet::new();let mut stack=BTreeSet::new();
    for m in ms{check(ms,m.id,&mut seen,&mut stack)?;}
    Ok(())
}
fn read_settings(path:&Path)->io::Result<BTreeMap<String,(bool,Grants)>>{
    let mut bytes=Vec::new();match fs::File::open(path){
        Ok(f)=>{f.take(65_537).read_to_end(&mut bytes)?;}
        Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(BTreeMap::new()),
        Err(e)=>return Err(e),
    }
    if bytes.len()>65_536{return Err(core::invalid("plugin settings too large"));}
    let s=String::from_utf8(bytes).map_err(|_|core::invalid("invalid plugin settings encoding"))?;
    let mut lines=s.lines();if lines.next()!=Some("FSPLUG1"){return Err(core::invalid("unknown plugin settings version"));}
    let mut out=BTreeMap::new();
    for l in lines{
        let mut cols=l.split('\t');let id=cols.next().ok_or_else(||core::invalid("missing plugin ID"))?;
        let enabled=match cols.next(){Some("0")=>false,Some("1")=>true,_=>return Err(core::invalid("invalid plugin enabled flag"))};
        let grants=Grants::from_bits(cols.next().and_then(|s|s.parse().ok()).ok_or_else(||core::invalid("invalid plugin grants"))?)?;
        if !valid_id(id)||cols.next().is_some()||out.insert(id.to_owned(),(enabled,grants)).is_some()||out.len()>128{return Err(core::invalid("invalid plugin setting"));}
    }
    Ok(out)
}
fn save_settings(path:&Path,s:&State,change:(&str,bool,Grants))->io::Result<()>{
    let mut data=String::from("FSPLUG1\n");
    for (id,p) in &s.plugins{
        let (enabled,grants)=if *id==change.0{(change.1,change.2)}else{(p.enabled,p.grants)};
        data.push_str(&format!("{id}\t{}\t{}\n",enabled as u8,grants.bits()));
    }
    let parent=core::parent_of(path)?;fs::create_dir_all(parent)?;
    let stage=core::stage(parent)?;let temp=stage.0.join("plugins.cfg");
    let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
    f.write_all(data.as_bytes())?;f.sync_all()?;drop(f);fs::rename(temp,path)
}
impl Slot{
    fn busy(&self)->bool{self.start.is_some()||!self.active.is_empty()||self.releasing}
    fn retire(&mut self,p:&'static str,u:&'static str)->Option<Retired>{
        if self.busy(){return None;}
        let engine=self.engine.take()?;self.idle_since=None;self.releasing=true;Some(Retired{plugin:p,unit:u,engine})
    }
    fn cancel_all(&self){if let Some(s)=&self.start{s.cancel.cancel();}for a in self.active.values(){a.cancel.cancel();}}
}
impl Plugin{
    fn settled(&self)->bool{self.units.values().all(|s|!s.busy()&&s.engine.is_none())}
    fn clear_retiring(&mut self){if self.settled(){self.retiring=false;}}
}
impl Runtime {
    /// Reading static registry and settings does not load engines or create worker threads.
    pub fn open(manifests:&'static [Manifest],settings:Option<PathBuf>,budget:Budget)->io::Result<Self>{
        validate(manifests,budget)?;
        let saved=if let Some(path)=&settings{read_settings(path)?}else{BTreeMap::new()};
        if saved.keys().any(|id|!manifests.iter().any(|m|m.id==id)){return Err(core::invalid("settings contain unknown plugin"));}
        let mut plugins=BTreeMap::new();
        for m in manifests{
            let (enabled,grants)=saved.get(m.id).copied().unwrap_or_default();
            plugins.insert(m.id,Plugin{enabled,grants,generation:1,retiring:false,units:m.units.iter().map(|u|(u.id,Slot::default())).collect()});
        }
        for m in manifests{
            if plugins[m.id].enabled&&m.dependencies.iter().any(|id|!plugins[id].enabled){return Err(core::invalid("enabled plugin dependency missing"));}
        }
        Ok(Self(Arc::new(Shared{manifests,budget,settings,state:Mutex::new(State{plugins,next:1,ready:false,pressure:Pressure::Normal,closing:false}),changed:Condvar::new()})))
    }
    fn lock(&self)->MutexGuard<'_,State>{self.0.state.lock().unwrap_or_else(|e|e.into_inner())}
    pub fn manifests(&self)->&'static [Manifest]{self.0.manifests}
    fn manifest(&self,id:&str)->io::Result<&'static Manifest>{self.0.manifests.iter().find(|m|m.id==id).ok_or_else(||core::invalid("unknown plugin"))}
    fn unit(&self,p:&str,u:&str)->io::Result<(&'static Manifest,&'static UnitManifest)>{
        let m=self.manifest(p)?;let u=m.units.iter().find(|v|v.id==u).ok_or_else(||core::invalid("unknown plugin execution unit"))?;Ok((m,u))
    }
    pub fn available_commands(&self)->Vec<Command>{
        let s=self.lock();if s.closing{return Vec::new();}self.0.manifests.iter().filter(|m|{let p=&s.plugins[m.id];p.enabled&&!p.retiring}).flat_map(|m|m.commands.iter().copied()).collect()
    }
    /// Stop admission, cancel jobs and release idle engines without changing persisted preferences.
    /// Active leases drain cooperatively; this does not kill arbitrary execution threads.
    pub fn shutdown(&self){
        let mut s=self.lock();if s.closing{return;}s.closing=true;s.ready=false;
        let mut retired=Vec::new();
        for (id,p) in &mut s.plugins{
            p.generation=p.generation.wrapping_add(1);p.retiring=true;
            for (u,slot) in &mut p.units{slot.cancel_all();if let Some(e)=slot.retire(id,u){retired.push(e);}}
            p.clear_retiring();
        }
        self.0.changed.notify_all();drop(s);self.drop_retired(retired);
    }
    pub fn set_ui_ready(&self){self.lock().ready=true;}
    fn persist(&self,s:&State,id:&str,enabled:bool,grants:Grants)->io::Result<()>{if let Some(path)=&self.0.settings{save_settings(path,s,(id,enabled,grants))?;}Ok(())}
    pub fn set_enabled(&self,id:&str,enabled:bool)->io::Result<()>{
        let m=self.manifest(id)?;let mut s=self.lock();let p=&s.plugins[m.id];
        if s.closing{return Err(blocked("plugin host closing"));}
        if p.enabled==enabled{return Ok(());}
        if enabled{
            if p.retiring||!p.settled(){return Err(blocked("plugin still stopping"));}
            if m.dependencies.iter().any(|d|{let p=&s.plugins[d];!p.enabled||p.retiring}){return Err(core::invalid("enable required dependency first"));}
        }else if self.0.manifests.iter().any(|x|x.dependencies.contains(&m.id)&&s.plugins[x.id].enabled){return Err(core::invalid("disable dependent plugins first"));}
        self.persist(&s,m.id,enabled,p.grants)?;
        let p=s.plugins.get_mut(m.id).unwrap();p.enabled=enabled;p.generation=p.generation.wrapping_add(1);p.retiring=!enabled;
        let mut retired=Vec::new();
        for (u,slot) in &mut p.units{
            slot.fault=None;
            if !enabled{slot.cancel_all();if let Some(e)=slot.retire(m.id,u){retired.push(e);}}
        }
        p.clear_retiring();self.0.changed.notify_all();drop(s);self.drop_retired(retired);Ok(())
    }
    pub fn set_grants(&self,id:&str,grants:Grants)->io::Result<()>{
        Grants::from_bits(grants.bits())?;
        let m=self.manifest(id)?;let mut s=self.lock();let p=&s.plugins[m.id];
        if s.closing{return Err(blocked("plugin host closing"));}
        if p.grants==grants{return Ok(());}
        if !p.enabled||p.retiring{return Err(core::invalid("enable plugin before changing grants"));}
        self.persist(&s,m.id,p.enabled,grants)?;
        let p=s.plugins.get_mut(m.id).unwrap();
        let revoked=p.grants.bits()&!grants.bits()!=0;p.grants=grants;
        let mut retired=Vec::new();
        if revoked{
            p.generation=p.generation.wrapping_add(1);p.retiring=true;
            for (u,slot) in &mut p.units{slot.cancel_all();if let Some(e)=slot.retire(m.id,u){retired.push(e);}}
            p.clear_retiring();
        }
        self.0.changed.notify_all();drop(s);self.drop_retired(retired);Ok(())
    }
    pub fn status(&self)->Vec<PluginStatus>{
        let s=self.lock();self.0.manifests.iter().map(|m|{
            let p=&s.plugins[m.id];PluginStatus{id:m.id,name:m.name,version:m.version,enabled:p.enabled,grants:p.grants,
                units:m.units.iter().map(|u|{let slot=&p.units[u.id];let phase=if p.retiring||!p.enabled&&(slot.busy()||slot.engine.is_some()){Phase::Disabling}
                else if !p.enabled{Phase::Disabled}else if slot.fault.is_some(){Phase::Faulted}
                else if let Some(start)=&slot.start{if matches!(start.trigger,Trigger::Prewarm|Trigger::PredictiveRead){Phase::Prewarming}else{Phase::Activating}}
                else if slot.active.values().any(|a|a.trigger==Trigger::Foreground){Phase::Active}
                else if slot.active.values().any(|a|matches!(a.trigger,Trigger::Maintenance|Trigger::Scheduled)){Phase::Maintaining}
                else if !slot.active.is_empty(){Phase::Prewarming}
                else if slot.engine.is_some(){Phase::WarmIdle}else{Phase::Dormant};
                UnitStatus{id:u.id,phase,active:slot.active.len(),generation:p.generation,initialization_count:slot.initialization_count,last_trigger:slot.last_trigger,fault:slot.fault.clone(),estimated_mib:if slot.engine.is_some()||slot.start.is_some()||slot.releasing{u.estimated_mib}else{0}}
            }).collect()}
        }).collect()
    }
    fn usage_locked(&self,s:&State)->Usage{
        let mut r=Usage::default();
        for m in self.0.manifests{for u in m.units{let slot=&s.plugins[m.id].units[u.id];
            if slot.engine.is_some()||slot.start.is_some()||slot.releasing{r.engines+=1;r.estimated_mib=r.estimated_mib.saturating_add(u.estimated_mib);}
            r.jobs+=slot.active.len()+usize::from(slot.start.is_some());
        }}r
    }
    pub fn usage(&self)->Usage{self.usage_locked(&self.lock())}
    fn drop_retired(&self,retired:Vec<Retired>){
        for item in retired{
            // Drop outside the registry mutex; cleanup callbacks may re-enter host APIs.
            let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||drop(item.engine)));
            let mut s=self.lock();let p=s.plugins.get_mut(item.plugin).unwrap();let slot=p.units.get_mut(item.unit).unwrap();slot.releasing=false;
            if result.is_err()&&p.enabled{slot.fault=Some("engine cleanup panicked".into());}
            p.clear_retiring();self.0.changed.notify_all();
        }
    }
    pub fn set_pressure(&self,pressure:Pressure){
        let mut s=self.lock();s.pressure=pressure;
        if pressure==Pressure::High{
            for p in s.plugins.values(){for slot in p.units.values(){
                if let Some(start)=&slot.start{if start.trigger!=Trigger::Foreground{start.cancel.cancel();}}
                for a in slot.active.values(){if a.trigger!=Trigger::Foreground{a.cancel.cancel();}}
            }}
        }
        self.0.changed.notify_all();drop(s);self.reap();
    }
    pub fn reap(&self){
        let mut s=self.lock();let pressure=s.pressure;let mut retired=Vec::new();let now=Instant::now();
        for m in self.0.manifests{
            let p=s.plugins.get_mut(m.id).unwrap();
            for u in m.units{
                let slot=p.units.get_mut(u.id).unwrap();
                let ttl=Duration::from_secs(u.idle_seconds as u64);
                let ttl=if pressure==Pressure::Moderate{ttl/3}else{ttl};
                let expired=slot.idle_since.is_some_and(|t|now.saturating_duration_since(t)>=ttl);
                if !p.enabled||p.retiring||pressure==Pressure::High||expired||!u.policies.contains(&Policy::WarmPool){
                    if let Some(e)=slot.retire(m.id,u.id){retired.push(e);}
                }
            }p.clear_retiring();
        }
        drop(s);self.drop_retired(retired);
    }
    pub fn retry(&self,id:&str,unit:&str)->io::Result<()>{
        let (m,u)=self.unit(id,unit)?;let mut s=self.lock();let p=s.plugins.get_mut(m.id).unwrap();
        if !p.enabled||p.retiring{return Err(core::invalid("plugin not enabled"));}
        let slot=p.units.get_mut(u.id).unwrap();if slot.busy()||slot.engine.is_some(){return Err(blocked("plugin still working"));}
        slot.fault=None;Ok(())
    }
    fn admission(s:&State,p:&Plugin,u:&UnitManifest,trigger:Trigger)->io::Result<()>{
        if s.closing||!p.enabled||p.retiring{return Err(io::Error::new(io::ErrorKind::PermissionDenied,"plugin disabled or stopping"));}
        let policy=|x|u.policies.contains(&x);
        let allowed=match trigger{
            Trigger::Foreground=>policy(Policy::OnDemand)||policy(Policy::WarmPool),
            Trigger::Prewarm=>s.ready&&s.pressure==Pressure::Normal&&policy(Policy::Prewarm)&&p.grants.prewarm,
            Trigger::PredictiveRead=>s.ready&&s.pressure==Pressure::Normal&&policy(Policy::Prewarm)&&p.grants.prewarm&&p.grants.predictive_read,
            Trigger::Maintenance=>s.ready&&s.pressure!=Pressure::High&&policy(Policy::Persistent)&&p.grants.background,
            Trigger::Scheduled=>s.ready&&s.pressure!=Pressure::High&&policy(Policy::Scheduled)&&p.grants.background,
        };
        if !allowed{return Err(io::Error::new(io::ErrorKind::PermissionDenied,"plugin policy, grant or pressure rejects trigger"));}
        Ok(())
    }
    fn evict_idle(&self,s:&mut State,except:(&str,&str))->Option<Retired>{
        let mut oldest=None;
        for (id,p) in &s.plugins{for (u,slot) in &p.units{
            if (*id,*u)!=except&&!slot.busy()&&slot.engine.is_some(){
                if let Some(t)=slot.idle_since{if oldest.as_ref().is_none_or(|(_,_,old)|t<*old){oldest=Some((*id,*u,t));}}
            }
        }}
        let (id,u,_)=oldest?;s.plugins.get_mut(id)?.units.get_mut(u)?.retire(id,u)
    }
    /// Single-flight factory. Caller owns the worker thread and must cooperate with cancellation.
    /// A disabled or unauthorized plugin cannot reach the factory.
    pub fn acquire<T:Any+Send+Sync,F:FnOnce(&Cancel)->io::Result<T>>(&self,id:&str,unit:&str,trigger:Trigger,cancel:&Cancel,init:F)->io::Result<Lease<T>>{
        let (m,u)=self.unit(id,unit)?;
        let deadline=Instant::now()+Duration::from_secs(10);
        let mut init=Some(init);
        self.reap();
        loop{
            if cancel.requested(){return Err(interrupted());}
            let mut s=self.lock();let p=&s.plugins[m.id];
            Self::admission(&s,p,u,trigger)?;
            let slot=&p.units[u.id];
            if let Some(fault)=&slot.fault{return Err(bad(format!("plugin faulted; explicit retry required: {fault}")));}
            if slot.start.is_some()||slot.releasing{
                if trigger==Trigger::Foreground{
                    if let Some(start)=s.plugins.get_mut(m.id).unwrap().units.get_mut(u.id).unwrap().start.as_mut(){start.trigger=Trigger::Foreground;}
                }
                if Instant::now()>=deadline{return Err(blocked("plugin initialization or cleanup still pending"));}
                let (guard,_)=self.0.changed.wait_timeout(s,Duration::from_millis(50)).unwrap_or_else(|e|e.into_inner());drop(guard);continue;
            }
            let usage=self.usage_locked(&s);
            if usage.jobs>=self.0.budget.max_jobs{return Err(blocked("plugin job capacity reached"));}
            if let Some(engine)=slot.engine.clone(){
                let engine=engine.downcast::<T>().map_err(|_|core::invalid("plugin engine type mismatch"))?;
                let token=s.next;s.next=s.next.checked_add(1).ok_or_else(||bad("lease ID exhausted"))?;
                let p=s.plugins.get_mut(m.id).unwrap();let generation=p.generation;let slot=p.units.get_mut(u.id).unwrap();
                slot.idle_since=None;slot.last_trigger=Some(trigger);slot.active.insert(token,Active{trigger,cancel:cancel.clone()});
                return Ok(Lease{runtime:self.clone(),plugin:m.id,unit:u.id,generation,token,cancel:cancel.clone(),engine:Some(engine)});
            }
            if usage.engines>=self.0.budget.max_engines||usage.estimated_mib.saturating_add(u.estimated_mib)>self.0.budget.estimated_mib{
                if trigger==Trigger::Foreground{
                    if let Some(item)=self.evict_idle(&mut s,(m.id,u.id)){drop(s);self.drop_retired(vec![item]);continue;}
                }
                return Err(blocked("plugin engine or estimated memory budget reached"));
            }
            let token=s.next;s.next=s.next.checked_add(1).ok_or_else(||bad("lease ID exhausted"))?;
            let p=s.plugins.get_mut(m.id).unwrap();let generation=p.generation;let slot=p.units.get_mut(u.id).unwrap();
            slot.start=Some(Start{token,trigger,cancel:cancel.clone()});slot.last_trigger=Some(trigger);slot.initialization_count+=1;
            drop(s);
            let factory=init.take().unwrap();
            let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||factory(cancel))).unwrap_or_else(|_|Err(bad("plugin factory panicked")));
            let mut s=self.lock();let p=s.plugins.get_mut(m.id).unwrap();let slot=p.units.get_mut(u.id).unwrap();
            let owns=slot.start.as_ref().is_some_and(|start|start.token==token);
            if !owns{return Err(interrupted());}
            slot.start=None;
            if !p.enabled||p.retiring||generation!=p.generation||cancel.requested(){
                // Block reactivation until any newly constructed resource has been destroyed.
                if let Ok(engine)=result{slot.releasing=true;drop(s);self.drop_retired(vec![Retired{plugin:m.id,unit:u.id,engine:Arc::new(engine)}]);}
                else{p.clear_retiring();self.0.changed.notify_all();}
                return Err(interrupted());
            }
            match result{
                Ok(engine)=>{
                    let engine=Arc::new(engine);slot.engine=Some(engine.clone());slot.active.insert(token,Active{trigger,cancel:cancel.clone()});
                    self.0.changed.notify_all();
                    return Ok(Lease{runtime:self.clone(),plugin:m.id,unit:u.id,generation,token,cancel:cancel.clone(),engine:Some(engine)});
                }
                Err(e)=>{slot.fault=Some(e.to_string());self.0.changed.notify_all();return Err(e);}
            }
        }
    }
    fn release(&self,id:&'static str,unit:&'static str,token:u64){
        let Ok((m,u))=self.unit(id,unit)else{return;};
        let mut s=self.lock();let pressure=s.pressure;let p=s.plugins.get_mut(m.id).unwrap();let slot=p.units.get_mut(u.id).unwrap();
        slot.active.remove(&token);
        let mut retired=Vec::new();
        if slot.active.is_empty(){
            if p.enabled&&!p.retiring&&pressure!=Pressure::High&&u.policies.contains(&Policy::WarmPool){slot.idle_since=Some(Instant::now());}
            else if let Some(e)=slot.retire(m.id,u.id){retired.push(e);}
        }
        p.clear_retiring();self.0.changed.notify_all();drop(s);self.drop_retired(retired);
    }
}
pub struct Lease<T:Any+Send+Sync>{
    runtime:Runtime,plugin:&'static str,unit:&'static str,generation:u64,token:u64,cancel:Cancel,engine:Option<Arc<T>>,
}
impl<T:Any+Send+Sync> Lease<T>{
    pub fn engine(&self)->&T{self.engine.as_deref().unwrap()}
    pub fn cancel(&self)->&Cancel{&self.cancel}
    pub fn generation(&self)->u64{self.generation}
    pub fn is_current(&self)->bool{
        let s=self.runtime.lock();let p=&s.plugins[self.plugin];
        p.enabled&&!p.retiring&&p.generation==self.generation&&!self.cancel.requested()&&p.units[self.unit].active.contains_key(&self.token)
    }
    pub fn check_current(&self)->io::Result<()>{if self.is_current(){Ok(())}else{Err(interrupted())}}
}
impl<T:Any+Send+Sync> Drop for Lease<T>{
    fn drop(&mut self){drop(self.engine.take());self.runtime.release(self.plugin,self.unit,self.token);}
}
