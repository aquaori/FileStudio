//! Local organizational metadata. No operation here modifies an original file.
//! References bind to physical identity, not just the path.
use super::*;
use file_studio::plugins::{Command,Manifest,UnitManifest,Policy,Trigger};
use rusqlite::{Connection,params};
pub const ID:&str="official.organize";
pub const MANIFEST:Manifest=Manifest{id:ID,name:"集合与工作空间",version:"0.1.0",host_api:1,dependencies:&[],units:&[UnitManifest{id:"metadata",policies:&[Policy::OnDemand],estimated_mib:8,idle_seconds:0}],commands:&[
    Command{id:"organize.list",label:"查看集合、标签和工作空间",unit:"metadata",scope:"local-metadata"},
    Command{id:"organize.edit",label:"编辑组织元数据",unit:"metadata",scope:"explicit-local-metadata"},
]};
fn db(profile:&Path)->Result<Connection>{
    let p=profile.join("organization.sqlite3");
    if p.exists()&&core::properties(&p).map_err(err)?.kind!=Kind::File{return Err("organization database must be a physical file".into());}
    let c=Connection::open(&p).map_err(err)?;
    c.execute_batch("PRAGMA foreign_keys=ON; PRAGMA cache_size=-2048; PRAGMA secure_delete=ON;").map_err(err)?;
    let version:i64=c.query_row("PRAGMA user_version",[],|r|r.get(0)).map_err(err)?;
    match version{
        0=>c.execute_batch("BEGIN IMMEDIATE;
        CREATE TABLE groups(id INTEGER PRIMARY KEY AUTOINCREMENT,kind TEXT NOT NULL,name TEXT NOT NULL,color TEXT, UNIQUE(kind,name));
        CREATE TABLE refs(id INTEGER PRIMARY KEY AUTOINCREMENT, group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,path TEXT NOT NULL,volume TEXT NOT NULL,identity TEXT NOT NULL, UNIQUE(group_id,volume,identity));
        PRAGMA user_version=1; COMMIT;").map_err(err)?,
        1=>{},
        _=>return Err("unknown organization schema; not overwritten".into())
    }
    Ok(c)
}
fn group_id(v:&Value)->Result<i64>{v["id"].as_i64().filter(|id|*id>0).ok_or("invalid group ID".into())}
fn name(v:&Value)->Result<&str>{
    let s=str_field(v,"name")?.trim();
    if s.is_empty()||s.chars().count()>100||s.chars().any(char::is_control){return Err("invalid group name".into());}
    Ok(s)
}
fn color(v:&Value)->Result<Option<&str>>{
    let Some(s)=v["color"].as_str()else{return Ok(None);};
    if s.len()!=7||!s.starts_with('#')||!s.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit){return Err("color must be #RRGGBB".into());}Ok(Some(s))
}
fn kind(v:&Value)->Result<&str>{let k=str_field(v,"kind")?;if matches!(k,"collection"|"tag"|"workspace"){Ok(k)}else{Err("invalid organization kind".into())}}
fn identity(p:&Path)->Result<(String,String)>{
    let i=core::platform::identity(p).map_err(err)?;
    Ok((i.0.to_string(),i.1.to_string()))
}
fn group_rows(c:&Connection)->Result<Value>{
    let mut s=c.prepare("SELECT g.id,g.kind,g.name,g.color,(SELECT count(*) FROM refs r WHERE r.group_id=g.id) FROM groups g ORDER BY kind,name").map_err(err)?;
    let rows=s.query_map([],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"kind":r.get::<_,String>(1)?,"name":r.get::<_,String>(2)?,"color":r.get::<_,Option<String>>(3)?,"count":r.get::<_,i64>(4)?}))).map_err(err)?;
    let mut result=Vec::new();for r in rows{result.push(r.map_err(err)?);}Ok(json!(result))
}
fn details(c:&Connection,id:i64,cancel:&Cancel)->Result<Value>{
    let mut s=c.prepare("SELECT id,path,volume,identity FROM refs WHERE group_id=?1 ORDER BY id").map_err(err)?;
    let rows=s.query_map([id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))).map_err(err)?;
    let mut out=Vec::new();
    for row in rows{
        if cancel.requested(){return Err("cancelled".into());}
        let(id,p,v,i)=row.map_err(err)?;
        let path=PathBuf::from(&p);
        let available=identity(&path).ok()==Some((v,i));
        out.push(json!({"id":id,"path":p,"available":available,"entry":if available{core::properties(&path).ok().and_then(|e|entry(&e).ok())}else{None}}));
    }
    Ok(json!(out))
}
/// Follow only recorded successful moves whose source/destination identities
/// agree. The final candidate must still match the original reference ID.
/// This is lazy maintenance: a disabled module never opens its database.
fn relocate(c:&mut Connection,id:i64,records:&[Record],cancel:&Cancel)->Result<()>{
    let refs={
        let mut stmt=c.prepare("SELECT id,path,volume,identity FROM refs WHERE group_id=?1").map_err(err)?;
        let rows=stmt.query_map([id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))).map_err(err)?;
        rows.collect::<std::result::Result<Vec<_>,_>>().map_err(err)?
    };
    let moves=records.iter().filter_map(|r|{
        if r.result.is_err()||!matches!(r.action,Action::Move|Action::Undo){return None;}
        let (before,after)=r.before.as_ref().zip(r.after.as_ref())?;
        if before.identity()!=after.identity(){return None;}
        Some((PathBuf::from(display(&r.source).ok()?),PathBuf::from(display(r.target.as_ref()?).ok()?)))
    }).collect::<Vec<_>>();
    if moves.is_empty(){return Ok(());}
    let tx=c.transaction().map_err(err)?;
    for (id,old,volume,file_id) in refs{
        if cancel.requested(){return Err("cancelled".into());}
        let identity_expected=(volume,file_id);
        let original=PathBuf::from(&old);
        if identity(&original).ok().as_ref()==Some(&identity_expected){continue;}
        let mut candidate=original.clone();
        for (from,to) in &moves{
            if let Ok(rest)=candidate.strip_prefix(from){
                candidate=if rest.as_os_str().is_empty(){to.clone()}else{to.join(rest)};
            }
        }
        if candidate!=original&&identity(&candidate).ok().as_ref()==Some(&identity_expected){
            tx.execute("UPDATE refs SET path=?1 WHERE id=?2",params![display(&candidate)?,id]).map_err(err)?;
        }
    }
    if cancel.requested(){return Err("cancelled".into());}tx.commit().map_err(err)
}
impl Host{
    pub fn organize(&self,v:&Value)->Result<Value>{
        let job=self.begin()?;
        let lease=self.plugins.runtime().acquire(ID,"metadata",Trigger::Foreground,&job.cancel,|_|Ok(())).map_err(err)?;
        let op=str_field(v,"op")?;
        // Merely opening an empty view does not create storage.
        if op=="organize_list"&&!self.profile.join("organization.sqlite3").exists(){return Ok(json!([]));}
        let mut c=db(&self.profile)?;
        let result=match op{
            "organize_list"=>group_rows(&c)?,
            "organize_create"=>{
                let tx=c.transaction().map_err(err)?;
                let count:i64=tx.query_row("SELECT count(*) FROM groups",[],|r|r.get(0)).map_err(err)?;
                if count>=256{return Err("group budget reached".into());}
                tx.execute("INSERT INTO groups(kind,name,color) VALUES(?1,?2,?3)",params![kind(v)?,name(v)?,color(v)?]).map_err(err)?;
                let id=tx.last_insert_rowid();lease.check_current().map_err(err)?;tx.commit().map_err(err)?;json!(id)
            }
            "organize_rename"=>{
                let tx=c.transaction().map_err(err)?;
                let n=tx.execute("UPDATE groups SET name=?1,color=?2 WHERE id=?3",params![name(v)?,color(v)?,group_id(v)?]).map_err(err)?;
                lease.check_current().map_err(err)?;tx.commit().map_err(err)?;json!(n)
            }
            "organize_delete"=>{
                if !bool_field(v,"confirmed"){return Err("confirm metadata-only group deletion".into());}
                let tx=c.transaction().map_err(err)?;
                let n=tx.execute("DELETE FROM groups WHERE id=?1",[group_id(v)?]).map_err(err)?;
                lease.check_current().map_err(err)?;tx.commit().map_err(err)?;json!(n)
            }
            "organize_members"=>{
                let id=group_id(v)?;
                let records=lock(&self.state)?.history.records().iter().cloned().collect::<Vec<_>>();
                relocate(&mut c,id,&records,lease.cancel())?;
                details(&c,id,lease.cancel())?
            }
            "organize_add"=>{
                let id=group_id(v)?;let paths=paths(v)?;
                if paths.len()>1024{return Err("selection budget exceeded".into());}
                let tx=c.transaction().map_err(err)?;
                let kind:String=tx.query_row("SELECT kind FROM groups WHERE id=?1",[id],|r|r.get(0)).map_err(err)?;
                let mut count:i64=tx.query_row("SELECT count(*) FROM refs",[],|r|r.get(0)).map_err(err)?;
                let mut added=0;
                for p in paths{
                    lease.check_current().map_err(err)?;
                    let e=core::properties(&p).map_err(err)?;
                    if !matches!(e.kind,Kind::File|Kind::Directory)||kind=="workspace"&&e.kind!=Kind::Directory{return Err("unsupported member type; workspaces contain directories".into());}
                    let p=p.canonicalize().map_err(err)?;
                    if count>=16384{return Err("reference budget reached".into());}
                    let(v,i)=identity(&p)?;
                    let n=tx.execute("INSERT INTO refs(group_id,path,volume,identity) VALUES(?1,?2,?3,?4) ON CONFLICT(group_id,volume,identity) DO NOTHING",params![id,display(&p)?,v,i]).map_err(err)?;
                    added+=n;count+=n as i64;
                }
                lease.check_current().map_err(err)?;tx.commit().map_err(err)?;json!(added)
            }
            "organize_remove"=>{
                let id=group_id(v)?;
                let ids=v["members"].as_array().ok_or("members must be an array")?;
                if ids.len()>1024{return Err("selection budget exceeded".into());}
                let tx=c.transaction().map_err(err)?;
                let mut removed=0;
                for m in ids{removed+=tx.execute("DELETE FROM refs WHERE group_id=?1 AND id=?2",params![id,m.as_i64().ok_or("invalid member ID")?]).map_err(err)?;}
                lease.check_current().map_err(err)?;tx.commit().map_err(err)?;json!(removed)
            }
            _=>return Err("unknown organization operation".into()),
        };
        lease.check_current().map_err(err)?;Ok(result)
    }
}
