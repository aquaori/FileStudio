//! Explicitly confirmed serial transfer queue. Durable per-item admission
//! distinguishes never-started work from any potentially published operation.
use super::*;
use rusqlite::{Connection,params};
pub struct QueuedTransfer{pub id:i64,pub plan:PreparedTransfer}
fn db(profile:&Path,create:bool)->Result<Option<Connection>>{
    let path=profile.join("transfer-queue.sqlite3");
    if !path.exists()&&!create{return Ok(None);}
    if path.exists()&&core::properties(&path).map_err(err)?.kind!=Kind::File{return Err("invalid transfer queue database".into());}
    let c=Connection::open(&path).map_err(err)?;
    c.busy_timeout(std::time::Duration::from_secs(2)).map_err(err)?;
    c.execute_batch("PRAGMA secure_delete=ON;PRAGMA foreign_keys=ON;PRAGMA synchronous=FULL;").map_err(err)?;
    let version:i64=c.query_row("PRAGMA user_version",[],|r|r.get(0)).map_err(err)?;
    match version{
        0 if create=>c.execute_batch("BEGIN IMMEDIATE;CREATE TABLE queue(id INTEGER PRIMARY KEY AUTOINCREMENT,created INTEGER NOT NULL,state TEXT NOT NULL,items TEXT NOT NULL,result TEXT,manifest TEXT);CREATE TABLE queue_items(task INTEGER NOT NULL REFERENCES queue(id) ON DELETE CASCADE, ordinal INTEGER NOT NULL,state TEXT NOT NULL,result TEXT, PRIMARY KEY(task,ordinal));PRAGMA user_version=3;COMMIT;").map_err(err)?,
        1=>c.execute_batch("BEGIN IMMEDIATE;ALTER TABLE queue ADD COLUMN manifest TEXT;CREATE TABLE queue_items(task INTEGER NOT NULL REFERENCES queue(id) ON DELETE CASCADE, ordinal INTEGER NOT NULL,state TEXT NOT NULL,result TEXT, PRIMARY KEY(task,ordinal));PRAGMA user_version=3;COMMIT;").map_err(err)?,
        2=>c.execute_batch("BEGIN IMMEDIATE;CREATE TABLE queue_items(task INTEGER NOT NULL REFERENCES queue(id) ON DELETE CASCADE, ordinal INTEGER NOT NULL,state TEXT NOT NULL,result TEXT, PRIMARY KEY(task,ordinal));PRAGMA user_version=3;COMMIT;").map_err(err)?,
        3=>{},
        _=>return Err("unknown transfer queue schema".into())
    }
    Ok(Some(c))
}
fn insert_task(c:&Connection,items:&Value,plan:&PreparedTransfer)->Result<i64>{
    let encoded=serde_json::to_string(items).map_err(err)?;
    if encoded.len()>4*1024*1024{return Err("queue task description too large".into());}
    c.execute("INSERT INTO queue(created,state,items,manifest) VALUES(?1,'queued',?2,?3)",params![millis(Some(std::time::SystemTime::now())).unwrap_or(0) as i64,encoded,manifest(plan)?.to_string()]).map_err(err)?;
    Ok(c.last_insert_rowid())
}
fn capacity(c:&Connection)->Result<()>{
    let n:i64=c.query_row("SELECT count(*) FROM queue WHERE state IN ('queued','running') OR (state='partial' AND EXISTS(SELECT 1 FROM queue_items WHERE task=queue.id AND state IN ('pending','attempting','uncertain','failed')))",[],|r|r.get(0)).map_err(err)?;
    if n>=128{return Err("too many pending or interrupted tasks; inspect the queue".into());}
    Ok(())
}
fn prune(c:&Connection)->Result<()>{
    c.execute("DELETE FROM queue WHERE id IN (SELECT id FROM queue WHERE state IN ('completed','cancelled','partial') AND (state='cancelled' OR NOT EXISTS(SELECT 1 FROM queue_items WHERE task=queue.id AND state IN ('pending','attempting','uncertain','failed'))) ORDER BY id DESC LIMIT -1 OFFSET 256)",[]).map_err(err)?;
    Ok(())
}
fn rebuild(items:&Value,old:&Value)->Result<PreparedTransfer>{
    let paths=items.as_array().ok_or("invalid saved queue items")?.iter().map(|x|path(str_field(x,"source")?)).collect::<Result<Vec<_>>>()?;
    let kind=match old["action"].as_str(){Some("copy")=>Transfer::Copy,Some("move")=>Transfer::Move,_=>return Err("invalid saved action".into())};
    let collision=match old["collision"].as_str(){Some("skip")=>Collision::Skip,Some("keepBoth")=>Collision::KeepBoth,Some("reject")=>Collision::Reject,_=>return Err("invalid saved collision policy".into())};
    let plan=PreparedTransfer::prepare(&paths,&path_field(old,"directory")?,kind,collision).map_err(err)?;
    let current=json!(plan.preview().map(preview).collect::<Result<Vec<_>>>()?);
    if current!=*items||manifest(&plan)?!=*old{return Err("source, destination identity or collision changed; create a new preview manually".into());}
    Ok(plan)
}
fn clean_retry_destination(host:&Host,directory:&Path)->Result<()>{
    let recovery=host.journal.load().map_err(err)?;
    if recovery.unreadable>0||!recovery.pending.is_empty(){return Err("inspect unresolved operation journal before retrying failed files".into());}
    for (i,entry) in fs::read_dir(directory).map_err(err)?.enumerate(){
        if i>=100_000{return Err("staging inspection budget exceeded; create a new preview manually".into());}
        if entry.map_err(err)?.file_name().to_string_lossy().starts_with(".filestudio-stage-"){return Err("destination contains retained staging; inspect recovery before retry".into());}
    }
    Ok(())
}
fn checkpoint(c:&Connection,id:i64,i:usize,from:&str,to:&str,result:Option<String>)->std::io::Result<()>{
    let n=c.execute("UPDATE queue_items SET state=?1,result=?2 WHERE task=?3 AND ordinal=?4 AND state=?5",params![to,result,id,i as i64,from]).map_err(std::io::Error::other)?;
    if n!=1{return Err(std::io::Error::other("queue item checkpoint changed"));}
    Ok(())
}
fn manifest(plan:&PreparedTransfer)->Result<Value>{
    let(dir,id,kind,collision)=plan.recovery_metadata();
    Ok(json!({"directory":display(dir)?,"identity":[id.0.to_string(),id.1.to_string()],"action":match kind{Transfer::Copy=>"copy",Transfer::Move=>"move"},"collision":match collision{Collision::Skip=>"skip",Collision::KeepBoth=>"keepBoth",Collision::Reject=>"reject"},"stamps":plan.recovery_stamps().collect::<Vec<_>>()}))
}
impl Host{
    pub fn queue_add(&self,v:&Value)->Result<Value>{
        let token=v["token"].as_u64().ok_or("preview token required")?;
        let mut state=lock(&self.state)?;
        if state.queue.len()>=32{return Err("queue capacity is 32 tasks".into());}
        let plan=match state.pending.as_ref(){Some((id,Work::Transfer(p))) if *id==token=>p,_=>return Err("transfer preview expired".into())};
        let items=plan.preview().map(preview).collect::<Result<Vec<_>>>()?;
        if items.iter().all(|x|x["skipped"]==true){return Err("nothing to queue".into());}
        let c=db(&self.profile,true)?.unwrap();
        capacity(&c)?;
        prune(&c)?;
        let id=insert_task(&c,&json!(items),plan)?;
        let (_,Work::Transfer(plan))=state.pending.take().unwrap()else{unreachable!()};
        state.queue.push_back(QueuedTransfer{id,plan});Ok(json!(id))
    }
    pub fn queue_list(&self)->Result<Value>{
        let state=lock(&self.state)?;
        let Some(c)=db(&self.profile,false)?else{return Ok(json!([]));};
        let mut stmt=c.prepare("SELECT id,created,state,items,result,manifest IS NOT NULL FROM queue ORDER BY id DESC LIMIT 512").map_err(err)?;
        let rows=stmt.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,Option<String>>(4)?,r.get::<_,bool>(5)?))).map_err(err)?;
        let mut out=Vec::new();
        for row in rows{
            let(id,created,stored,items,result,has_manifest)=row.map_err(err)?;
            let runnable=state.queue.iter().any(|p|p.id==id);
            let running=state.running_queue==Some(id);
            let status=if running{"running"}else if runnable{"queued"}else if matches!(stored.as_str(),"queued"|"running"){"requires-review"}else{&stored};
            let items:Value=serde_json::from_str(&items).map_err(err)?;
            let result=result.as_deref().map(serde_json::from_str::<Value>).transpose().map_err(err)?;
            let mut counts=serde_json::Map::new();
            let mut s=c.prepare("SELECT state,count(*) FROM queue_items WHERE task=?1 GROUP BY state").map_err(err)?;
            for row in s.query_map([id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?))).map_err(err)?{let(k,n)=row.map_err(err)?;counts.insert(k,json!(n));}
            let mut shown=items.as_array().map(|a|a.iter().take(20).cloned().collect::<Vec<_>>()).unwrap_or_default();
            let mut s=c.prepare("SELECT ordinal,state,result FROM queue_items WHERE task=?1 AND ordinal<20").map_err(err)?;
            for row in s.query_map([id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?))).map_err(err)?{
                let(i,phase,detail)=row.map_err(err)?;
                if let Some(item)=usize::try_from(i).ok().and_then(|i|shown.get_mut(i)){item["state"]=json!(phase);item["result"]=detail.as_deref().map(serde_json::from_str::<Value>).transpose().map_err(err)?.unwrap_or(Value::Null);}
            }
            let retry=!running&&matches!(stored.as_str(),"running"|"partial")&&has_manifest&&counts.get("pending").and_then(Value::as_i64).unwrap_or(0)>0;
            let failed=!running&&stored=="partial"&&has_manifest&&counts.get("failed").and_then(Value::as_i64).unwrap_or(0)>0;
            let remove=!running&&(matches!(stored.as_str(),"queued"|"running")||stored=="partial"&&["pending","failed","attempting","uncertain"].iter().any(|k|counts.contains_key(*k)));
            out.push(json!({"id":id,"created":created,"state":status,"runnable":runnable,"canRecheck":status=="requires-review"&&stored=="queued"&&has_manifest,"canRetryUnstarted":retry,"canRetryFailed":failed,"canRemove":remove,"itemCounts":counts,"count":items.as_array().map(Vec::len).unwrap_or(0),"items":shown,"result":result}));
        }
        Ok(json!(out))
    }
    /// Only work that never began is eligible. A previous running record may
    /// have published data before a crash and is deliberately not replayed.
    pub fn queue_recheck(&self,v:&Value)->Result<Value>{
        if !bool_field(v,"confirmed"){return Err("confirm queue recheck".into());}
        let id=v["id"].as_i64().ok_or("queue ID required")?;
        let _job=self.begin()?;
        {
            let state=lock(&self.state)?;
            if state.queue.len()>=32||state.queue.iter().any(|q|q.id==id){return Err("queue full or task already runnable".into());}
        }
        let c=db(&self.profile,false)?.ok_or("missing queue")?;
        let sql="SELECT items,manifest FROM queue WHERE id=?1 AND state='queued' AND manifest IS NOT NULL";
        let saved:(String,String)=c.query_row(sql,[id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
        let items:Value=serde_json::from_str(&saved.0).map_err(err)?;
        let old:Value=serde_json::from_str(&saved.1).map_err(err)?;
        let plan=rebuild(&items,&old)?;
        // Slow filesystem preflight must not monopolize the shared listing
        // state. Recheck the exact durable row under the admission lock.
        let mut state=lock(&self.state)?;
        if state.queue.len()>=32||state.queue.iter().any(|q|q.id==id){return Err("queue full or task already runnable".into());}
        let current:(String,String)=c.query_row(sql,[id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
        if current!=saved{return Err("queue changed during recheck".into());}
        state.queue.push_back(QueuedTransfer{id,plan});
        Ok(json!(true))
    }
    /// Fork only items with a durable proof that admission never occurred.
    /// Attempted, failed, successful and uncertain items remain in the old task.
    pub fn queue_retry_unstarted(&self,v:&Value)->Result<Value>{
        self.queue_retry(v,false)
    }
    pub fn queue_retry_failed(&self,v:&Value)->Result<Value>{
        self.queue_retry(v,true)
    }
    fn queue_retry(&self,v:&Value,failed:bool)->Result<Value>{
        if !bool_field(v,"confirmed"){return Err("confirm retry of never-started items".into());}
        let id=v["id"].as_i64().ok_or("queue ID required")?;
        let _job=self.begin()?;
        {
            let state=lock(&self.state)?;
            if state.queue.len()>=32||state.running_queue==Some(id){return Err("queue full or task active".into());}
        }
        let mut c=db(&self.profile,false)?.ok_or("missing queue")?;
        capacity(&c)?;
        let sql="SELECT items,manifest FROM queue WHERE id=?1 AND (state='partial' OR (state='running' AND ?2=0)) AND manifest IS NOT NULL";
        let saved:(String,String)=c.query_row(sql,params![id,failed],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
        let items:Vec<Value>=serde_json::from_str(&saved.0).map_err(err)?;
        let mut old:Value=serde_json::from_str(&saved.1).map_err(err)?;
        let stamps=old["stamps"].as_array().ok_or("invalid saved stamps")?;
        if stamps.len()!=items.len(){return Err("invalid saved manifest".into());}
        let phase=if failed{"failed"}else{"pending"};
        let read_indices=|db:&Connection|->Result<Vec<i64>>{
            let mut s=db.prepare("SELECT ordinal FROM queue_items WHERE task=?1 AND state=?2 ORDER BY ordinal").map_err(err)?;
            let rows=s.query_map(params![id,phase],|r|r.get(0)).map_err(err)?;
            rows.collect::<std::result::Result<_,_>>().map_err(err)
        };
        let indices=read_indices(&c)?;
        if indices.is_empty(){return Err("no eligible items".into());}
        let mut selected=Vec::new();let mut selected_stamps=Vec::new();
        for i in &indices{
            let i=usize::try_from(*i).map_err(err)?;
            selected.push(items.get(i).ok_or("invalid saved item index")?.clone());
            selected_stamps.push(stamps.get(i).ok_or("invalid saved stamp index")?.clone());
        }
        if selected.iter().all(|x|x["skipped"]==true){return Err("no transferable never-started items".into());}
        old["stamps"]=json!(selected_stamps);
        let selected=json!(selected);
        if failed{
            // Failed operations are not inherently safe to replay. Only regular
            // files, no unresolved journal and absent original targets qualify.
            let directory=path_field(&old,"directory")?;
            clean_retry_destination(self,&directory)?;
            for item in selected.as_array().unwrap(){
                let source=path_field(item,"source")?;let target=path_field(item,"destination")?;
                if core::properties(&source).map_err(err)?.kind!=Kind::File{return Err("failed-directory retry requires a new manual preview".into());}
                match fs::symlink_metadata(&target){
                    Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
                    _=>return Err("original target is occupied or unavailable; resolve the conflict and create a new preview".into())
                }
            }
        }
        let plan=rebuild(&selected,&old)?;
        let mut state=lock(&self.state)?;
        if state.queue.len()>=32||state.running_queue==Some(id){return Err("queue full or task active".into());}
        let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        capacity(&tx)?;
        let current:(String,String)=tx.query_row(sql,params![id,failed],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
        if current!=saved||read_indices(&tx)?!=indices{return Err("queue changed during retry".into());}
        let new_id=insert_task(&tx,&selected,&plan)?;
        // Preserve original error/result for inspection, rather than replacing
        // it with the new task link.
        let n=tx.execute("UPDATE queue_items SET state='requeued',result=json_object('queueId',?1,'previous',CASE WHEN result IS NULL THEN NULL ELSE json(result) END) WHERE task=?2 AND state=?3",params![new_id,id,phase]).map_err(err)?;
        if n!=indices.len(){return Err("queue changed during retry".into());}
        prune(&tx)?;
        tx.commit().map_err(err)?;
        state.queue.push_back(QueuedTransfer{id:new_id,plan});
        Ok(json!(new_id))
    }
    pub fn queue_failed_items(&self,v:&Value)->Result<Value>{
        let id=v["id"].as_i64().ok_or("queue ID required")?;
        let offset=count(v,"offset",0,core::operations::MAX_BATCH)?;
        let c=db(&self.profile,false)?.ok_or("missing queue")?;
        let items:String=c.query_row("SELECT items FROM queue WHERE id=?1 AND state='partial'",[id],|r|r.get(0)).map_err(err)?;
        let items:Vec<Value>=serde_json::from_str(&items).map_err(err)?;
        let total:i64=c.query_row("SELECT count(*) FROM queue_items WHERE task=?1 AND state='failed'",[id],|r|r.get(0)).map_err(err)?;
        let mut stmt=c.prepare("SELECT ordinal,result FROM queue_items WHERE task=?1 AND state='failed' ORDER BY ordinal LIMIT 50 OFFSET ?2").map_err(err)?;
        let rows=stmt.query_map(params![id,offset as i64],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,Option<String>>(1)?))).map_err(err)?;
        let mut result=Vec::new();
        for row in rows{
            let (ordinal,record)=row.map_err(err)?;
            let item=items.get(usize::try_from(ordinal).map_err(err)?).ok_or("invalid queue ordinal")?;
            result.push(json!({"ordinal":ordinal,"source":item["source"],"destination":item["destination"],"result":record.as_deref().map(serde_json::from_str::<Value>).transpose().map_err(err)?}));
        }
        Ok(json!({"total":total,"offset":offset,"items":result}))
    }
    /// Explicitly resolve one failed item. Never overwrite, never replay an
    /// uncertain item, and never infer a move from a failed copy.
    pub fn queue_resolve_failed(&self,v:&Value)->Result<Value>{
        let id=v["id"].as_i64().ok_or("queue ID required")?;
        let ordinal=count(v,"ordinal",usize::MAX,core::operations::MAX_BATCH)?;
        if ordinal==usize::MAX{return Err("item ordinal required".into());}
        let decision=str_field(v,"decision")?;
        let confirmed=bool_field(v,"confirmed");
        if !matches!(decision,"keepBoth"|"abandon"){return Err("unsupported failure resolution".into());}
        let _job=self.begin()?;
        let mut c=db(&self.profile,false)?.ok_or("missing queue")?;
        let sql="SELECT q.items,q.manifest,i.result FROM queue q JOIN queue_items i ON i.task=q.id WHERE q.id=?1 AND q.state='partial' AND i.ordinal=?2 AND i.state='failed' AND q.manifest IS NOT NULL";
        let saved:(String,String,Option<String>)=c.query_row(sql,params![id,ordinal as i64],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(err)?;
        let items:Vec<Value>=serde_json::from_str(&saved.0).map_err(err)?;
        let old:Value=serde_json::from_str(&saved.1).map_err(err)?;
        let item=items.get(ordinal).ok_or("invalid saved item index")?;
        let source=path_field(item,"source")?;let original=path_field(item,"destination")?;
        let plan=if decision=="keepBoth"{
            if old["action"]!="copy"{return Err("move failure requires manual inspection and a new transfer preview".into());}
            let directory=path_field(&old,"directory")?;
            clean_retry_destination(self,&directory)?;
            if core::properties(&source).map_err(err)?.kind!=Kind::File{return Err("directory failure requires a new manual preview".into());}
            fs::symlink_metadata(&original).map_err(|_|"original target is no longer occupied; use normal failed-file retry")?;
            let plan=PreparedTransfer::prepare(&[source.clone()],&directory,Transfer::Copy,Collision::KeepBoth).map_err(err)?;
            let fresh=manifest(&plan)?;
            if fresh["directory"]!=old["directory"]||fresh["identity"]!=old["identity"]||fresh["stamps"].as_array().and_then(|s|s.first())!=old["stamps"].as_array().and_then(|s|s.get(ordinal)){return Err("source or destination identity changed; create a new manual preview".into());}
            Some(plan)
        }else{None};
        let destination=plan.as_ref().and_then(|p|p.preview().next()).map(|p|display(&p.destination)).transpose()?;
        let preview=json!({"source":display(&source)?,"original":display(&original)?,"destination":destination,"decision":decision});
        if !confirmed{return Ok(preview);}
        if v["expectedDestination"]!=preview["destination"]||v["expectedOriginal"]!=preview["original"]{return Err("resolution preview changed; inspect again".into());}
        let mut state=lock(&self.state)?;
        if state.running_queue==Some(id)||plan.is_some()&&state.queue.len()>=32{return Err("queue full or task active".into());}
        let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let current:(String,String,Option<String>)=tx.query_row(sql,params![id,ordinal as i64],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(err)?;
        if current!=saved{return Err("failed item changed during resolution".into());}
        let new_id=if let Some(p)=plan.as_ref(){
            capacity(&tx)?;
            let items=json!(p.preview().map(super::preview).collect::<Result<Vec<_>>>()?);
            Some(insert_task(&tx,&items,p)?)
        }else{None};
        let phase=if new_id.is_some(){"requeued"}else{"abandoned"};
        let n=tx.execute("UPDATE queue_items SET state=?1,result=json_object('queueId',?2,'resolution',?3,'previous',CASE WHEN result IS NULL THEN NULL ELSE json(result) END) WHERE task=?4 AND ordinal=?5 AND state='failed'",params![phase,new_id,decision,id,ordinal as i64]).map_err(err)?;
        if n!=1{return Err("failed item changed".into());}
        tx.commit().map_err(err)?;
        if let (Some(id),Some(plan))=(new_id,plan){state.queue.push_back(QueuedTransfer{id,plan});}
        Ok(json!({"queueId":new_id,"state":phase}))
    }
    pub fn queue_remove(&self,v:&Value)->Result<Value>{
        if !bool_field(v,"confirmed"){return Err("confirm queue removal".into());}
        let id=v["id"].as_i64().ok_or("queue ID required")?;
        let mut state=lock(&self.state)?;
        if state.running_queue==Some(id){return Err("cancel active task through task controls".into());}
        let Some(mut c)=db(&self.profile,false)?else{return Ok(json!(false));};
        let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
        let n=tx.execute("UPDATE queue SET state='cancelled' WHERE id=?1 AND (state IN ('queued','running') OR (state='partial' AND EXISTS(SELECT 1 FROM queue_items WHERE task=queue.id AND state IN ('pending','attempting','uncertain','failed'))))",[id]).map_err(err)?;
        if n>0{tx.execute("UPDATE queue_items SET state='abandoned' WHERE task=?1 AND state='pending'",[id]).map_err(err)?;}
        tx.commit().map_err(err)?;
        if n>0{state.queue.retain(|p|p.id!=id);}
        Ok(json!(n>0))
    }
    pub fn queue_schedule(&self)->Result<Value>{
        Ok(json!(lock(&self.state)?.queue.iter().map(|q|q.id).collect::<Vec<_>>()))
    }
    pub fn queue_next(&self,v:&Value)->Result<Value>{
        let expected=if v["expectedId"].is_null(){None}else{Some(v["expectedId"].as_i64().ok_or("invalid expected queue ID")?)};
        let job=self.begin()?;
        let (task,c)={
            let mut state=lock(&self.state)?;
            let Some(task)=state.queue.front()else{return Ok(Value::Null);};
            if expected.is_some_and(|id|id!=task.id){return Err("queue order changed; confirm remaining tasks again".into());}
            let mut c=db(&self.profile,false)?.ok_or("missing queue journal")?;
            let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
            if tx.execute("UPDATE queue SET state='running' WHERE id=?1 AND state='queued'",[task.id]).map_err(err)?!=1{return Err("queue record changed; review required".into());}
            {
                let mut s=tx.prepare("INSERT INTO queue_items(task,ordinal,state) VALUES(?1,?2,'pending')").map_err(err)?;
                for (i,_) in task.plan.preview().enumerate(){s.execute(params![task.id,i as i64]).map_err(err)?;}
            }
            tx.commit().map_err(err)?;
            let task=state.queue.pop_front().unwrap();
            state.running_queue=Some(task.id);
            (task,c)
        };
        struct Running<'a>{host:&'a Host}
        impl Drop for Running<'_>{fn drop(&mut self){if let Ok(mut s)=self.host.state.lock(){s.running_queue=None;}}}
        let _running=Running{host:self};
        self.progress("transfer",0,0,0);
        let id=task.id;
        let sizes=task.plan.regular_copy_sizes(&job.cancel);
        let planned=sizes.as_ref().and_then(|s|s.iter().try_fold(0u64,|n,b|n.checked_add(*b)));
        let certified=std::cell::Cell::new(planned.is_some());
        let committed=std::cell::Cell::new(0u64);
        let aggregate=|staged|if certified.get(){planned.map(|t|(committed.get(),staged,t))}else{None};
        let outcome=task.plan.execute_tracked(&self.journal,&job.cancel,|i,b,t|{
                if sizes.as_ref().and_then(|s|s.get(i)).is_some_and(|size|*size!=t||b>t){certified.set(false);}
                self.queue_progress(i,b,t,aggregate(b));
            },
            |i,_|{
                checkpoint(&c,id,i,"pending","attempting",None)?;
                self.queue_progress(i,0,0,aggregate(0));
                Ok(())
            },
            |i,r|{
                let phase=match r{None=>"skipped",Some(r) if r.warning.is_some()=>"uncertain",Some(r) if r.result.is_ok()=>"completed",Some(_)=>"failed"};
                checkpoint(&c,id,i,"attempting",phase,r.map(|r|record(r).to_string()))?;
                if phase=="completed"{
                    if let Some(size)=sizes.as_ref().and_then(|s|s.get(i)){committed.set(committed.get().saturating_add(*size));}
                }
                self.queue_progress(i,0,0,aggregate(0));Ok(())
            });
        let status=if outcome.stopped_reason.is_some()||outcome.unstarted>0||outcome.records.iter().any(|r|r.result.is_err()||r.warning.is_some())||!outcome.skipped.is_empty(){"partial"}else{"completed"};
        let count=outcome.records.len();let succeeded=outcome.records.iter().filter(|r|r.result.is_ok()).count();
        let details=json!({"completed":count,"succeeded":succeeded,"skipped":outcome.skipped.len(),"unstarted":outcome.unstarted,"reason":outcome.stopped_reason.as_deref(),"aggregate":aggregate(0).map(|(committed,_,planned)|json!({"committedBytes":committed,"plannedBytes":planned}))});
        let mut result=self.finish_outcome(outcome)?;
        result["queueId"]=json!(id);
        result["cancelled"]=json!(job.cancel.requested());
        // The filesystem outcome is already journaled; a failure writing the
        // queue summary must never masquerade as a failed filesystem operation.
        if let Err(e)=c.execute("UPDATE queue SET state=?1,result=?2 WHERE id=?3",params![status,details.to_string(),id]){
            result["queueWarning"]=json!(format!("Queue summary failed: {e}; inspect operation journal before retry."));
        }
        Ok(result)
    }
}
