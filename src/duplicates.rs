//! Read-only duplicate detection and empty directory discovery. Content hashing
//! only narrows candidates; reported duplicate groups are byte/ADS verified.
use crate::{self as core,Kind,scan::{self,Limits,Summary,Omission},tasks::{Cancel,Stamp}};
use std::{collections::{BTreeMap,HashMap},hash::{Hasher,Hash},io::{self,Read},fs,path::{Path,PathBuf}};

#[derive(Debug,Clone,Copy)]
pub struct DuplicateLimits{pub scan:Limits,pub max_read_bytes:u64,pub max_file_bytes:u64,pub max_candidates:usize,pub max_groups:usize}
impl Default for DuplicateLimits{fn default()->Self{Self{scan:Limits{include_hidden:true,..Limits::default()},max_read_bytes:8*1024*1024*1024,max_file_bytes:1024*1024*1024,max_candidates:20_000,max_groups:1000}}}
#[derive(Debug,Clone)]
pub struct DuplicateItem{pub path:PathBuf,pub identity:(u64,u64),pub hardlink_alias:bool}
#[derive(Debug)]
pub struct DuplicateGroup{pub logical_bytes:u64,pub members:Vec<DuplicateItem>,pub distinct_objects:usize}
#[derive(Debug)]
pub struct DuplicateReport{pub groups:Vec<DuplicateGroup>,pub scan:Summary,pub omissions:Vec<Omission>,pub empty_directories:Vec<PathBuf>,pub read_bytes:u64,pub budget_limited:bool}
#[derive(Clone)]
struct Item{path:PathBuf,id:(u64,u64),stamp:Stamp}
fn cancelled()->io::Error{io::Error::new(io::ErrorKind::Interrupted,"duplicate scan cancelled")}
fn hash_file(item:&Item,size:u64,cancel:&Cancel)->io::Result<u64>{
    core::check_content_read(&item.path)?;
    if !item.stamp.matches(&item.path){return Err(io::Error::other("candidate changed before content read"));}
    let mut h=std::collections::hash_map::DefaultHasher::new();
    size.hash(&mut h);
    let mut f=fs::File::open(&item.path)?;let mut remaining=size;let mut buf=[0u8;128*1024];
    while remaining>0{
        if cancel.requested(){return Err(cancelled());}
        let n=remaining.min(buf.len() as u64) as usize;
        f.read_exact(&mut buf[..n])?;h.write(&buf[..n]);remaining-=n as u64;
    }
    if f.read(&mut buf[..1])?!=0||!item.stamp.matches(&item.path){return Err(io::Error::other("candidate changed during content read"));}
    Ok(h.finish())
}
pub fn detect(root:&Path,limits:DuplicateLimits,cancel:&Cancel)->io::Result<DuplicateReport>{
    if limits.max_candidates==0||limits.max_candidates>100_000||limits.max_groups==0||limits.max_groups>5000||limits.max_read_bytes==0||limits.max_read_bytes>64*1024*1024*1024||limits.max_file_bytes==0{return Err(core::invalid("invalid duplicate detection budget"));}
    let mut sizes:BTreeMap<u64,Vec<PathBuf>>=BTreeMap::new();
    let mut empty=Vec::new();let mut omitted=Vec::new();let mut limited=false;let mut candidates=0usize;
    let mut scan_omissions=Vec::new();
    let summary=scan::walk(root,limits.scan,cancel,|e,_|{
        match e.kind{
            Kind::File=>{
                let size=e.size.unwrap_or(0);
                if size<=limits.max_file_bytes&&candidates<limits.max_candidates{
                    sizes.entry(size).or_default().push(e.path.clone());candidates+=1;
                }else{limited=true;}
            }
            Kind::Directory=>{
                // Read ALL children, including hidden/system entries. An unreadable
                // directory is never classified as empty.
                match fs::read_dir(&e.path){
                    Ok(mut entries) if empty.len()<5000=>match entries.next(){None=>empty.push(e.path.clone()),Some(Err(x))=>if omitted.len()<100{omitted.push(Omission{path:e.path.clone(),reason:x.to_string()})},_=>{}},
                    Err(x)=>if omitted.len()<100{omitted.push(Omission{path:e.path.clone(),reason:x.to_string()})},
                    _=>limited=true,
                }
            }
            _=>{}
        }
    },|o|if scan_omissions.len()<100{scan_omissions.push(o)})?;
    omitted.extend(scan_omissions.into_iter().take(100usize.saturating_sub(omitted.len())));
    if cancel.requested(){return Err(cancelled());}
    let mut report=DuplicateReport{groups:Vec::new(),scan:summary,omissions:omitted,empty_directories:empty,read_bytes:0,budget_limited:limited};
    struct Observer<'a>(&'a Cancel);
    impl core::CopyObserver for Observer<'_>{fn cancelled(&self)->bool{self.0.requested()}}
    'sizes:for (size,paths) in sizes.into_iter().filter(|(_,p)|p.len()>1){
        let mut hashes:BTreeMap<u64,Vec<Item>>=BTreeMap::new();
        let mut cached:HashMap<(u64,u64),u64>=HashMap::new();
        for p in paths{
            if cancel.requested(){return Err(cancelled());}
            let item=(||->io::Result<Item>{core::check_content_read(&p)?;Ok(Item{id:core::platform::identity(&p)?,stamp:Stamp::read(&p)?,path:p.clone()})})();
            let item=match item{Ok(i)=>i,Err(e)=>{if report.omissions.len()<100{report.omissions.push(Omission{path:p,reason:e.to_string()});}continue;}};
            let hash=if let Some(h)=cached.get(&item.id){*h}else{
                if report.read_bytes.saturating_add(size)>limits.max_read_bytes{report.budget_limited=true;continue;}
                report.read_bytes+=size;
                match hash_file(&item,size,cancel){Ok(h)=>{cached.insert(item.id,h);h},Err(e)=>{if report.omissions.len()<100{report.omissions.push(Omission{path:item.path.clone(),reason:e.to_string()});}continue;}}
            };
            hashes.entry(hash).or_default().push(item);
        }
        for (_,items) in hashes.into_iter().filter(|(_,v)|v.len()>1){
            let mut exact:Vec<Vec<Item>>=Vec::new();
            for item in items{
                if cancel.requested(){return Err(cancelled());}
                let mut found=None;
                for (i,group) in exact.iter().enumerate(){
                    let first=&group[0];
                    if !first.stamp.matches(&first.path)||!item.stamp.matches(&item.path){continue;}
                    let equal=if first.id==item.id{true}else{
                        // Charge logical bytes before exact verification; alternate
                        // streams may add reads and are verified by the core.
                        let cost=size.saturating_mul(2);
                        if report.read_bytes.saturating_add(cost)>limits.max_read_bytes{report.budget_limited=true;break;}
                        report.read_bytes+=cost;
                        core::verify_tree_observed(&first.path,&item.path,&mut Observer(cancel)).is_ok()
                    };
                    if equal&&first.stamp.matches(&first.path)&&item.stamp.matches(&item.path){found=Some(i);break;}
                }
                if let Some(i)=found{exact[i].push(item);}else{exact.push(vec![item]);}
            }
            for group in exact{
                let current=group.into_iter().filter(|i|i.stamp.matches(&i.path)).collect::<Vec<_>>();
                if current.len()<2{continue;}
                if report.groups.len()>=limits.max_groups{report.budget_limited=true;break 'sizes;}
                let mut ids=std::collections::HashSet::new();
                let members=current.into_iter().map(|i|DuplicateItem{path:i.path,identity:i.id,hardlink_alias:!ids.insert(i.id)}).collect();
                report.groups.push(DuplicateGroup{logical_bytes:size,members,distinct_objects:ids.len()});
            }
        }
    }
    if cancel.requested(){return Err(cancelled());}
    report.groups.sort_by_key(|g|std::cmp::Reverse(g.logical_bytes));
    Ok(report)
}
