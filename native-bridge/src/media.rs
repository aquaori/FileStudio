//! On-demand WIC / Windows.Data.Pdf adapter. Worker output stays in a
//! host-owned tracked staging directory until validation and publication.
//! A Windows Job Object limits resources; it is not a filesystem sandbox.
use super::*;
use file_studio::generated::StagedOutput;
use file_studio::plugins::{Manifest, UnitManifest, Command, Policy, Trigger};
use std::{
    io::{Read, Write},
    path::Path,
    process::{Command as Process, Stdio},
    time::{Duration, Instant},
};

pub const ID: &str = "official.media";
pub const MANIFEST: Manifest = Manifest {
    id: ID, name: "图片、PDF 与音视频工具", version: "0.2.0", host_api: 1, dependencies: &[],
    units: &[UnitManifest { id: "worker", policies: &[Policy::OnDemand], estimated_mib: 64, idle_seconds: 0 }, super::av::UNIT],
    commands: &[
        Command { id: "media.image.inspect", label: "图片属性", unit: "worker", scope: "selected-image" },
        Command { id: "media.image.convert", label: "图片转换 / 缩放 / 旋转", unit: "worker", scope: "selected-image-confirmed-target" },
        Command { id: "media.pdf.inspect", label: "PDF 属性", unit: "worker", scope: "selected-pdf" },
        Command { id: "media.pdf.render", label: "PDF 单页导出 PNG", unit: "worker", scope: "selected-pdf-confirmed-target" },
        Command { id: "media.pdf.extract", label: "PDF 页面提取", unit: "worker", scope: "selected-pdf-confirmed-target" },
        Command { id: "media.pdf.merge", label: "PDF 合并", unit: "worker", scope: "selected-pdfs-confirmed-target" },
        Command { id: "media.pdf.rotate", label: "PDF 页面旋转", unit: "worker", scope: "selected-pdf-confirmed-target" },
        super::av::COMMANDS[0], super::av::COMMANDS[1], super::av::COMMANDS[2],
    ],
};

#[cfg(windows)]
fn executable() -> Result<PathBuf> {
    use windows_sys::Win32::System::LibraryLoader::*;
    use std::os::windows::ffi::OsStringExt;
    let mut module = std::ptr::null_mut();
    if unsafe { GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        super::fs_open as *const () as *const u16, &mut module) } == 0 {
        return Err(err(std::io::Error::last_os_error()));
    }
    let mut buf = vec![0u16; 32768];
    let n = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) };
    if n == 0 || n as usize >= buf.len() { return Err("cannot resolve bridge installation directory".into()); }
    let p = PathBuf::from(OsString::from_wide(&buf[..n as usize]));
    let dir = p.parent().ok_or("missing bridge directory")?.join("media-worker");
    let exe = dir.join("file-studio-media-worker.exe");
    for name in ["file-studio-media-worker.exe", "file-studio-media-worker.dll",
        "file-studio-media-worker.runtimeconfig.json", "file-studio-media-worker.deps.json",
        "hostfxr.dll", "hostpolicy.dll", "coreclr.dll"] {
        if !core::properties(&dir.join(name)).is_ok_and(|e| e.kind == Kind::File) {
            return Err(format!("media worker installation missing {name}"));
        }
    }
    Ok(exe)
}
#[cfg(not(windows))]
fn executable() -> Result<PathBuf> { Err("media worker requires Windows".into()) }
pub fn available() -> bool { executable().is_ok() }

#[cfg(windows)]
struct ResourceJob(windows_sys::Win32::Foundation::HANDLE);
#[cfg(windows)]
impl Drop for ResourceJob {
    fn drop(&mut self) { unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0); } }
}
#[cfg(windows)]
impl ResourceJob {
    fn attach(child: &std::process::Child) -> Result<Self> {
        use windows_sys::Win32::System::JobObjects::*;
        use std::os::windows::io::AsRawHandle;
        let h = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if h.is_null() { return Err(err(std::io::Error::last_os_error())); }
        let guard = Self(h);
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE |
            JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_JOB_MEMORY;
        info.BasicLimitInformation.ActiveProcessLimit = 1;
        info.ProcessMemoryLimit = 512 * 1024 * 1024;
        info.JobMemoryLimit = info.ProcessMemoryLimit;
        if unsafe { SetInformationJobObject(h, JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&info) as u32) } == 0 {
            return Err(err(std::io::Error::last_os_error()));
        }
        if unsafe { AssignProcessToJobObject(h, child.as_raw_handle()) } == 0 {
            return Err(err(std::io::Error::last_os_error()));
        }
        Ok(guard)
    }
}

#[cfg(windows)]
fn invoke(request: &Value, cancel: &Cancel) -> Result<Value> {
    use std::os::windows::process::CommandExt;
    if cancel.requested() { return Err("cancelled".into()); }
    let raw = serde_json::to_vec(request).map_err(err)?;
    if raw.len() > 128 * 1024 { return Err("media worker request too large".into()); }
    let exe = executable()?;
    let mut command = Process::new(&exe);
    command.current_dir(exe.parent().ok_or("missing media worker directory")?)
        .creation_flags(0x08000000).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    for (key,_) in std::env::vars_os() {
        let name=key.to_string_lossy().to_ascii_uppercase();
        if name.starts_with("DOTNET_")||name.starts_with("CORECLR_")||name.starts_with("COR_")||name.starts_with("COMPLUS_"){
            command.env_remove(key);
        }
    }
    let mut child = command.spawn().map_err(err)?;
    // No parser runs until the worker reads the request. Fail closed if a Job
    // Object cannot be assigned (e.g. a restrictive enclosing job).
    let _guard = match ResourceJob::attach(&child) {
        Ok(j) => j,
        Err(e) => { let _ = child.kill(); let _ = child.wait(); return Err(format!("cannot enforce media worker resource limits: {e}")); }
    };
    let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill(); let _ = child.wait(); return Err("media worker pipe unavailable".into());
    };
    // Both pipes are handled independently so a blocked read/write cannot
    // defeat cancellation and the wall-clock limit.
    let writer = std::thread::spawn(move || input.write_all(&raw));
    let reader = std::thread::spawn(move || -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        output.take(1024 * 1024 + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    });
    let deadline = Instant::now() + Duration::from_secs(120);
    let staged=request["output"].as_str().map(Path::new);
    let result = loop {
        if cancel.requested() || Instant::now() >= deadline {
            let _ = child.kill(); let _ = child.wait();
            break Err("media worker cancelled or exceeded 120-second limit".to_owned());
        }
        if staged.is_some_and(|p|fs::symlink_metadata(p).is_ok_and(|m|m.len()>128*1024*1024)) {
            let _ = child.kill(); let _ = child.wait();
            break Err("media worker exceeded 128 MiB output limit".to_owned());
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {},
            Err(e) => { let _ = child.kill(); let _ = child.wait(); break Err(err(e)); }
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let write = writer.join().map_err(|_| "media input writer panicked");
    let read = reader.join().map_err(|_| "media output reader panicked");
    let status = result?;
    if !status.success() { return Err(format!("media worker terminated: {status}")); }
    write?.map_err(err)?;
    let bytes = read?.map_err(err)?;
    if bytes.len() > 1024 * 1024 { return Err("media worker response exceeded limit".into()); }
    let v: Value = serde_json::from_slice(&bytes).map_err(err)?;
    if v["ok"] == true && v["data"].is_object() {
        Ok(v["data"].clone())
    } else {
        let message = v["error"].as_str().filter(|s| !s.is_empty()).unwrap_or("media worker failed");
        Err(format!("{message} ({})", v["hresult"].as_str().unwrap_or("no error code")))
    }
}
#[cfg(not(windows))]
fn invoke(_: &Value, _: &Cancel) -> Result<Value> { Err("media worker unavailable on this platform".into()) }

pub struct MediaPlan {
    source: PathBuf,
    stamp: tasks::Stamp,
    target: PathBuf,
    parent_id: (u64, u64),
    generation: u64,
    request: Value,
    format: String,
    width: u64,
    height: u64,
    pdf: Option<PdfPlan>,
}
struct PdfPlan {
    sources: Vec<(PathBuf,tasks::Stamp)>,
    counts: Vec<u64>,
    pages: u64,
    action: String,
}

fn source(path: PathBuf) -> Result<(PathBuf, tasks::Stamp)> {
    core::check_content_read(&path).map_err(err)?;
    let path = path.canonicalize().map_err(err)?;
    core::check_content_read(&path).map_err(err)?;
    let stamp = tasks::Stamp::read(&path).map_err(err)?;
    let size = fs::metadata(&path).map_err(err)?.len();
    if size == 0 || size > 256 * 1024 * 1024 { return Err("media input size must be 1 byte to 256 MiB".into()); }
    Ok((path, stamp))
}
fn target(path: PathBuf, format: &str) -> Result<(PathBuf, (u64,u64))> {
    let name = path.file_name().ok_or("missing output name")?;
    core::validate_name(name).map_err(err)?;
    let ext = path.extension().and_then(OsStr::to_str).unwrap_or("").to_ascii_lowercase();
    let valid = match format {
        "jpeg" => matches!(ext.as_str(), "jpeg" | "jpg"),
        "tiff" => matches!(ext.as_str(), "tiff" | "tif"),
        "png" | "bmp" | "pdf" => ext == format,
        _ => false,
    };
    if !valid { return Err("output extension must match the selected format".into()); }
    let parent = path.parent().ok_or("missing output directory")?.canonicalize().map_err(err)?;
    if core::properties(&parent).map_err(err)?.kind != Kind::Directory {
        return Err("output parent must be a physical directory".into());
    }
    let id = core::platform::identity(&parent).map_err(err)?;
    let path = parent.join(name);
    match fs::symlink_metadata(&path) {
        Ok(_) => return Err("output exists; choose a new name".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {},
        Err(e) => return Err(err(e)),
    }
    Ok((path, id))
}
fn number(v: &Value, field: &str, default: u64) -> Result<u64> {
    match v.get(field) {
        None => Ok(default),
        Some(x) => x.as_u64().ok_or_else(|| format!("invalid unsigned integer: {field}")),
    }
}
fn dimensions(w: u64, h: u64) -> Result<()> {
    if w == 0 || h == 0 || w > 16384 || h > 16384 || w*h > 16_000_000 {
        return Err("dimensions exceed 16384 per side or 16 megapixels".into());
    }
    Ok(())
}
fn info_u64(v: &Value, key: &str) -> Result<u64> {
    v[key].as_u64().ok_or_else(|| format!("media worker missing {key}"))
}

const PDF_MAX_BYTES:u64=128*1024*1024;
fn pdf_source(p:&Path)->Result<(PathBuf,tasks::Stamp,fs::File)> {
    let path=super::av::physical_local(p,Kind::File)?;
    core::check_content_read(&path).map_err(err)?;
    let mut options=fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)] {use std::os::windows::fs::OpenOptionsExt;options.share_mode(1);}
    let guard=options.open(&path).map_err(err)?;
    let size=guard.metadata().map_err(err)?.len();
    if !(5..=PDF_MAX_BYTES).contains(&size){return Err("PDF input must be 5 bytes to 128 MiB".into());}
    let stamp=tasks::Stamp::read(&path).map_err(err)?;
    Ok((path,stamp,guard))
}
fn pdf_target(path:PathBuf)->Result<(PathBuf,(u64,u64))>{
    let parent=super::av::physical_local(path.parent().ok_or("missing PDF output directory")?,Kind::Directory)?;
    let name=path.file_name().ok_or("missing PDF output name")?;
    target(parent.join(name),"pdf")
}
fn pdf_pages(v:&Value,key:&str)->Result<Vec<u64>>{
    let values=v[key].as_array().ok_or_else(||format!("missing {key} array"))?;
    if values.is_empty()||values.len()>1000{return Err(format!("invalid {key} count"));}
    values.iter().map(|p|p.as_u64().filter(|&n|n<=1000).ok_or_else(||format!("invalid {key} value"))).collect()
}

impl Host {
    fn media_lease(&self, cancel: &Cancel) -> Result<core::plugins::Lease<()>> {
        self.plugins.runtime().acquire(ID, "worker", Trigger::Foreground, cancel,
            |_| executable().map(|_| ()).map_err(std::io::Error::other)).map_err(err)
    }
    pub fn media_read(&self, v: &Value) -> Result<Value> {
        let job = self.begin()?;
        let lease = self.media_lease(&job.cancel)?;
        let (path, stamp) = source(path_field(v, "path")?)?;
        let request = match str_field(v, "op")? {
            "media_image_inspect" => json!({"op":"image_inspect", "path":display(&path)?}),
            "media_pdf_inspect" => json!({"op":"pdf_inspect", "path":display(&path)?, "page":number(v,"page",0)?}),
            _ => return Err("unknown media inspection".into()),
        };
        let data = invoke(&request, lease.cancel())?;
        if !stamp.matches(&path) { return Err("media source changed during inspection".into()); }
        lease.check_current().map_err(err)?;
        Ok(data)
    }
    pub fn media_prepare(&self, v: &Value) -> Result<Value> {
        if str_field(v,"op")?=="media_prepare_pdf" && v.get("action").is_some() {
            return self.pdf_structure_prepare(v);
        }
        let job = self.begin()?;
        lock(&self.state)?.pending = None;
        let lease = self.media_lease(&job.cancel)?;
        let generation = lease.generation();
        let (source, stamp) = source(path_field(v, "path")?)?;
        let path = display(&source)?;
        let op = str_field(v, "op")?;
        let (request, info, format, width, height, warnings) = match op {
            "media_prepare_image" => {
                let info = invoke(&json!({"op":"image_inspect","path":path}), lease.cancel())?;
                if info["conversionSupported"] != true { return Err("animated, multi-frame or unsupported source codec cannot be converted".into()); }
                if v["allowMetadataLoss"] != true {
                    return Err("conversion discards EXIF/ICC and other metadata; explicit acknowledgement required".into());
                }
                let format = str_field(v,"format")?.to_owned();
                if !matches!(format.as_str(),"png"|"jpeg"|"bmp"|"tiff") { return Err("unsupported output format".into()); }
                let flatten = matches!(format.as_str(),"jpeg"|"bmp");
                if flatten && v["allowAlphaLoss"] != true { return Err("JPEG/BMP flattens alpha on white; explicit acknowledgement required".into()); }
                dimensions(info_u64(&info,"width")?, info_u64(&info,"height")?)?;
                let w = number(v,"width",info_u64(&info,"orientedWidth")?)?;
                let h = number(v,"height",info_u64(&info,"orientedHeight")?)?;
                dimensions(w,h)?;
                let angle = number(v,"rotation",0)?;
                if !matches!(angle,0|90|180|270) { return Err("rotation must be 0, 90, 180 or 270".into()); }
                let (width,height) = if angle == 90 || angle == 270 {(h,w)} else {(w,h)};
                let mut warnings = vec!["Re-encodes pixels in sRGB at 96 DPI; original EXIF, ICC profile and other metadata are not preserved."];
                if flatten { warnings.push("Transparency is flattened onto a white background."); }
                (json!({"op":"image_convert","path":path,"format":format,"width":w,"height":h,
                    "rotation":angle,"allowMetadataLoss":true,"allowAlphaLoss":flatten}), info, format, width, height, warnings)
            },
            "media_prepare_pdf" => {
                let page = number(v,"page",0)?;
                let info = invoke(&json!({"op":"pdf_inspect","path":path,"page":page}),lease.cancel())?;
                let width = number(v,"width",1024)?;
                let sw = info["widthDip"].as_f64().ok_or("missing PDF width")?;
                let sh = info["heightDip"].as_f64().ok_or("missing PDF height")?;
                let h = (width as f64 * sh / sw).round_ties_even();
                if !h.is_finite() || h < 1.0 || h > 16384.0 { return Err("invalid PDF render height".into()); }
                let height = h as u64;
                dimensions(width,height)?;
                (json!({"op":"pdf_render","path":path,"page":page,"width":width}), info, "png".to_owned(),width,height,
                    vec!["Exports a raster PNG only; the PDF is not modified. Signature status is not inspected."])
            },
            _ => return Err("unknown media generation".into()),
        };
        if !stamp.matches(&source) { return Err("media source changed during preview".into()); }
        let (target,parent_id) = target(path_field(v,"target")?, &format)?;
        lease.check_current().map_err(err)?;
        let dest = display(&target)?;
        let plan = MediaPlan { source, stamp, target, parent_id, generation, request, format:format.clone(), width,height,pdf:None };
        let token = self.token()?;
        lock(&self.state)?.pending = Some((token,Work::Media(plan)));
        Ok(json!({"token":token,"target":dest,"media":info,"output":{"format":format,"width":width,"height":height},"warnings":warnings}))
    }
    fn pdf_structure_prepare(&self,v:&Value)->Result<Value>{
        let job=self.begin()?;
        lock(&self.state)?.pending=None;
        let lease=self.media_lease(&job.cancel)?;
        let generation=lease.generation();
        let action=str_field(v,"action")?.to_owned();
        if !matches!(action.as_str(),"extract"|"merge"|"rotate"){return Err("unknown PDF structure action".into());}
        if v["allowDocumentLoss"]!=true{return Err("PDF document-level loss must be acknowledged".into());}
        if v.get("path").is_some(){return Err("PDF structure operations require paths array, not path".into());}
        let paths=v["paths"].as_array().ok_or("missing PDF paths array")?;
        if paths.is_empty()||paths.len()>16||(action=="merge"&&paths.len()<2)||(action!="merge"&&paths.len()!=1){
            return Err("merge requires 2-16 PDFs; extract/rotate require one PDF".into());
        }
        let (target,parent_id)=pdf_target(path_field(v,"target")?)?;
        let mut sources=Vec::new();
        let mut guards=Vec::new();
        let mut names=Vec::new();
        let mut ids=std::collections::HashSet::new();
        let mut bytes=0u64;
        for value in paths{
            let raw=value.as_str().ok_or("invalid PDF source path")?;
            let (p,stamp,guard)=pdf_source(&path(raw)?)?;
            if !p.extension().and_then(OsStr::to_str).is_some_and(|x|x.eq_ignore_ascii_case("pdf")){return Err("PDF source extension required".into());}
            if !ids.insert(core::platform::identity(&p).map_err(err)?){return Err("duplicate PDF source identity".into());}
            bytes=bytes.checked_add(guard.metadata().map_err(err)?.len()).ok_or("PDF byte count overflow")?;
            if bytes>PDF_MAX_BYTES{return Err("combined PDF inputs exceed 128 MiB".into());}
            names.push(display(&p)?);
            sources.push((p,stamp));guards.push(guard);
        }
        let mut request=json!({"op":"pdf_structure_probe","action":action,"paths":names,"allowDocumentLoss":true});
        let selected=if v.get("pages").is_some(){
            if action=="merge"{return Err("merge accepts complete documents only".into());}
            let pages=pdf_pages(v,"pages")?;
            let unique:std::collections::HashSet<_>=pages.iter().collect();
            if unique.len()!=pages.len(){return Err("duplicate page index".into());}
            request["pages"]=json!(pages);
            Some(pages)
        }else{None};
        if action=="extract"&&selected.is_none(){return Err("extract requires explicit pages".into());}
        if action=="rotate"{
            let angle=number(v,"rotation",0)?;
            if !matches!(angle,90|180|270){return Err("rotation must be 90, 180 or 270".into());}
            request["rotation"]=json!(angle);
        }else if v.get("rotation").is_some(){return Err("rotation only applies to rotate".into());}
        let info=invoke(&request,lease.cancel())?;
        let counts=pdf_pages(&info,"sourcePages")?;
        let count:u64=counts.iter().sum();
        if counts.len()!=sources.len()||counts.contains(&0)||count>1000||info_u64(&info,"inputBytes")?!=bytes
            ||info["format"]!="pdf"||info["action"]!=action.as_str(){return Err("invalid PDF worker preflight".into());}
        if let Some(pages)=&selected{
            if pages.iter().any(|&n|n>=counts[0]){return Err("PDF page index out of range".into());}
        }
        let pages=if action=="extract"{selected.as_ref().unwrap().len() as u64}else{count};
        if info_u64(&info,"pages")?!=pages{return Err("PDF worker page count mismatch".into());}
        if sources.iter().any(|(p,s)|!s.matches(p)){return Err("PDF source changed during preflight".into());}
        let (dest,parent_now)=pdf_target(target.clone())?;
        if dest!=target||parent_now!=parent_id{return Err("PDF output directory changed".into());}
        lease.check_current().map_err(err)?;
        request["op"]=json!("pdf_structure_edit");
        // The base fields remain valid for existing media plan dispatch.
        let (first,stamp)=sources.remove(0);
        let plan=MediaPlan{source:first,stamp,target:target.clone(),parent_id,generation,request,format:"pdf".into(),width:0,height:0,
            pdf:Some(PdfPlan{sources,counts,pages,action:action.clone()})};
        let token=self.token()?;
        lock(&self.state)?.pending=Some((token,Work::Media(plan)));
        Ok(json!({"token":token,"target":display(&target)?,"media":info,"output":{"format":"pdf","pages":pages,"action":action,"rasterized":false},
            "warnings":["Creates a new PDF by importing pages. Document metadata, bookmarks and other document-level features are not preserved. Detected signed, interactive, encrypted or active content is refused."]}))
    }
    pub fn media_execute(&self, plan: MediaPlan, cancel: &Cancel) -> Result<Outcome> {
        let lease = self.media_lease(cancel)?;
        if lease.generation() != plan.generation { return Err("media preview expired".into()); }
        if core::platform::identity(plan.target.parent().ok_or("missing output parent")?).map_err(err)? != plan.parent_id {
            return Err("output directory changed; replan".into());
        }
        if !plan.stamp.matches(&plan.source) { return Err("source changed; replan".into()); }
        core::check_content_read(&plan.source).map_err(err)?;
        let mut pdf_guards=Vec::new();
        if let Some(pdf)=&plan.pdf{
            let (dest,parent)=pdf_target(plan.target.clone())?;
            if dest!=plan.target||parent!=plan.parent_id{return Err("PDF output changed; replan".into());}
            for (p,stamp) in std::iter::once((&plan.source,&plan.stamp)).chain(pdf.sources.iter().map(|(p,s)|(p,s))){
                let (checked,_,guard)=pdf_source(p)?;
                if checked!=*p||!stamp.matches(p){return Err("PDF source changed; replan".into());}
                pdf_guards.push(guard);
            }
        }
        let stage = StagedOutput::new_tracked(&plan.target,&self.journal).map_err(err)?;
        let payload = stage.payload();
        let mut request = plan.request;
        request["output"] = json!(display(&payload)?);
        let data = invoke(&request,lease.cancel())?;
        if !plan.stamp.matches(&plan.source) { return Err("source changed during media generation".into()); }
        if data["format"].as_str() != Some(plan.format.as_str()) {
            return Err("generated media does not match preview".into());
        }
        if let Some(pdf)=&plan.pdf{
            if pdf.sources.iter().any(|(p,s)|!s.matches(p)){return Err("PDF source changed during generation".into());}
            if data["action"]!=pdf.action.as_str()||data["rasterized"]!=false||data["sourceModified"]!=false||
                info_u64(&data,"pages")?!=pdf.pages||pdf_pages(&data,"sourcePages")?!=pdf.counts{
                return Err("generated PDF does not match preflight".into());
            }
            let (dest,parent)=pdf_target(plan.target.clone())?;
            if dest!=plan.target||parent!=plan.parent_id{return Err("PDF output directory changed during generation".into());}
        }else if data["width"].as_u64()!=Some(plan.width)||data["height"].as_u64()!=Some(plan.height){
            return Err("generated media dimensions do not match preview".into());
        }
        let entry = core::properties(&payload).map_err(err)?;
        let bytes = entry.size.ok_or("missing generated size")?;
        if entry.kind != Kind::File || bytes == 0 || bytes > 128*1024*1024 || data["bytes"].as_u64() != Some(bytes) {
            return Err("generated media has invalid type or size".into());
        }
        lease.check_current().map_err(err)?;
        let record = stage.publish(Path::new("payload"),&self.journal,lease.cancel()).map_err(err)?;
        Ok(Outcome { records:vec![record], ..Outcome::default() })
    }
}
