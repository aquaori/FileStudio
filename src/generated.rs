//! Private staging for generated files (archives, conversions, exports).
//! Only the trusted host may publish a successfully completed worker payload.
use crate::{self as core,Kind,tasks::{self,Action,Cancel,Intent,Plan,Record,Stamp,journal::{Journal,Ticket}}};
use std::{fs,io,path::{Path,PathBuf}};

pub struct StagedOutput {
    stage:core::Stage,
    target:PathBuf,
    parent_id:(u64,u64),
    tracked:Option<(Journal,Ticket,Stamp)>,
    published:bool,
}
impl StagedOutput {
    pub fn new(target:&Path)->io::Result<Self>{
        let target=core::target(target)?;
        core::absent(&target)?;
        let parent=core::parent_of(&target)?;
        let parent_id=core::platform::identity(parent)?;
        let stage=core::stage(parent)?;
        Ok(Self{stage,target,parent_id,tracked:None,published:false})
    }
    /// Durably describe the staging directory BEFORE letting the worker write.
    /// A killed host leaves an inspectable record rather than an unexplained tree.
    pub fn new_tracked(target:&Path,journal:&Journal)->io::Result<Self>{
        let mut output=Self::new(target)?;
        let stamp=Stamp::read(output.directory())?;
        let plan=Plan{action:Action::GenerateStaging,source:output.directory().to_owned(),target:Some(output.target.clone()),expected:Some(stamp.clone()),recursive:false,reference:None,intent:Intent::Normal};
        let ticket=journal.begin(&plan)?;
        output.tracked=Some((journal.clone(),ticket,stamp));Ok(output)
    }
    fn finish_tracking(&mut self)->io::Result<()>{
        if self.tracked.is_none(){return Ok(());}
        // Keep the intent pending if cleanup cannot be verified. Never claim
        // the work directory is gone merely because publication succeeded.
        self.stage.cleanup()?;
        let (journal,ticket,stamp)=self.tracked.take().unwrap();
        journal.finish(ticket,&Record{when:std::time::SystemTime::now(),action:Action::GenerateStaging,source:self.stage.0.clone(),target:Some(self.target.clone()),result:if self.published{Ok(())}else{Err("generation ended without confirmed publication; staging removed".into())},before:Some(stamp),after:None,reversible:false,intent:Intent::Normal,warning:None})
    }
    pub fn directory(&self)->&Path{&self.stage.0}
    pub fn target(&self)->&Path{&self.target}
    pub fn payload(&self)->PathBuf{self.stage.0.join("payload")}
    /// The selected relative payload must be a single leaf of the private stage.
    /// Worker success is insufficient: verify shape, bounds and current identities.
    pub fn publish(mut self,relative:&Path,journal:&Journal,cancel:&Cancel)->io::Result<Record>{
        if cancel.requested(){return Err(io::Error::new(io::ErrorKind::Interrupted,"generation cancelled"));}
        core::validate_name(relative.as_os_str())?;
        if core::platform::identity(&self.stage.0)?!=self.stage.1
            ||core::platform::identity(core::parent_of(&self.target)?)?!=self.parent_id{
            return Err(io::Error::other("output staging or destination identity changed"));
        }
        let source=self.stage.0.join(relative);
        let mut pending=vec![source.clone()];let mut count=0usize;
        while let Some(p)=pending.pop(){
            if cancel.requested(){return Err(io::Error::new(io::ErrorKind::Interrupted,"generation cancelled"));}
            count+=1;if count>200_000{return Err(core::invalid("generated output entry limit exceeded"));}
            match core::properties(&p)?.kind{
                Kind::File=>{},
                Kind::Directory=>for e in fs::read_dir(&p)?{
                    if pending.len()>200_000{return Err(core::invalid("generated output entry limit exceeded"));}
                    pending.push(e?.path());
                },
                _=>return Err(core::invalid("generated output contains unsupported links or special items"))
            }
        }
        core::absent(&self.target)?;
        let stamp=Stamp::read(&source)?;
        let plan=Plan{action:Action::PublishGenerated,source,target:Some(self.target.clone()),expected:Some(stamp),recursive:false,reference:None,intent:Intent::Normal};
        let mut record=None;
        tasks::run_batch_journaled(vec![plan],cancel,false,Some(journal),|_,r|record=Some(r),|_,_|{});
        let mut record=record.ok_or_else(||io::Error::new(io::ErrorKind::Interrupted,"generation not published"))?;
        self.published=record.result.is_ok();
        if let Err(e)=self.finish_tracking(){let msg=format!("Generated staging needs recovery inspection: {e}");record.warning=Some(match record.warning.take(){Some(w)=>format!("{w}; {msg}"),None=>msg});}
        Ok(record)
    }
}
impl Drop for StagedOutput{fn drop(&mut self){let _=self.finish_tracking();}}
