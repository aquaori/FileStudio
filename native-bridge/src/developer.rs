//! Opt-in, foreground developer utilities. Git is an installed, trusted executable,
//! never a shell command or executable discovered in the selected repository.
use super::*;
use file_studio::plugins::{Command, Manifest, Policy, Trigger, UnitManifest};
use std::path::{Component, Path};

pub const ID: &str = "official.developer";
pub const MANIFEST: Manifest = Manifest {
    id: ID, name: "开发者工具", version: "0.1.0", host_api: 1, dependencies: &[],
    units: &[UnitManifest { id: "tools", policies: &[Policy::OnDemand], estimated_mib: 16, idle_seconds: 0 }],
    commands: &[
        Command { id: "developer.git.status", label: "Git 状态与分支", unit: "tools", scope: "selected-directory-read-only" },
        Command { id: "developer.paths", label: "复制路径与引用", unit: "tools", scope: "selected-file-or-directory" },
        Command { id: "developer.terminal", label: "在此打开终端", unit: "tools", scope: "explicit-confirmed-directory" },
    ],
};

/// Standard Windows CRT argv quoting, not a shell command. In particular,
/// backslashes immediately preceding the closing quote must be doubled.
fn windows_argument(s: &str) -> String {
    let mut out = String::from("\"");
    let mut slash = 0usize;
    for ch in s.chars() {
        if ch == '\\' { slash += 1; continue; }
        if ch == '"' { out.extend(std::iter::repeat_n('\\', slash * 2 + 1)); }
        else { out.extend(std::iter::repeat_n('\\', slash)); }
        out.push(ch);
        slash = 0;
    }
    out.extend(std::iter::repeat_n('\\', slash * 2));
    out.push('"');
    out
}
fn powershell_literal(s: &str) -> Option<String> {
    // Smart quotes are also delimiters in PowerShell. Do not offer a
    // copy-paste shell literal when their interpretation is ambiguous.
    if s.chars().any(|c| c.is_control() || matches!(c, '\u{2018}' | '\u{2019}' | '\u{201c}' | '\u{201d}')) {
        return None;
    }
    Some(format!("'{}'", s.replace('\'', "''")))
}
fn cmd_argument(s: &str) -> Option<String> {
    // Percent expansion and delayed exclamation expansion can take place
    // inside double quotes; refuse rather than suggest an unsafe shell token.
    if s.chars().any(|c| c.is_control() || matches!(c, '%' | '!' | '"')) { return None; }
    Some(windows_argument(s))
}
fn uri_encode(s: &str, separators: bool) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b,b'-'|b'_'|b'.'|b'~') || separators && b==b'/' {
            out.push(char::from(b));
        } else { out.push_str(&format!("%{b:02X}")); }
    }
    out
}
fn file_uri(s: &str) -> Result<String> {
    let p = s.replace('\\', "/");
    if let Some(unc) = p.strip_prefix("//") {
        let (host, rest) = unc.split_once('/').ok_or("UNC path has no share")?;
        if host.is_empty() || !host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b,b'.'|b'-'|b'_')) || rest.is_empty() {
            return Err("unsupported UNC URI authority or share".into());
        }
        return Ok(format!("file://{host}/{}", uri_encode(rest,true)));
    }
    let b = p.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'/' {
        return Err("file URI requires a drive path or ordinary UNC share".into());
    }
    Ok(format!("file:///{}:{}", char::from(b[0].to_ascii_uppercase()),uri_encode(&p[2..],true)))
}

#[cfg(windows)]
fn ordinary_path(path: &Path) -> Result<()> {
    use std::path::Prefix;
    let mut parts = path.components();
    match parts.next() {
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::UNC(_,_) | Prefix::VerbatimUNC(_,_)) => {},
        _ => return Err("ordinary drive or UNC path required; device paths are unsupported".into()),
    }
    if !matches!(parts.next(),Some(Component::RootDir)) { return Err("absolute path required".into()); }
    for part in parts {
        match part {
            Component::Normal(s) if s.to_str().is_some() => {
                // We return ordinary Win32 path spellings and pass them to
                // external tools. Reject exotic verbatim-only file names
                // which would lose their identity when the prefix is removed.
                core::validate_name(s).map_err(err)?;
            },
            _ => return Err("non-normal path component or alternate data stream".into()),
        }
    }
    Ok(())
}
#[cfg(windows)]
fn selected(path: PathBuf) -> Result<PathBuf> {
    ordinary_path(&path)?;
    match core::properties(&path).map_err(err)?.kind {
        Kind::File | Kind::Directory => {},
        _ => return Err("select a regular file or physical directory".into()),
    }
    let p = path.canonicalize().map_err(err)?;
    ordinary_path(&p)?;
    Ok(p)
}
#[cfg(windows)]
fn directory(path: PathBuf) -> Result<PathBuf> {
    let p = selected(path)?;
    if core::properties(&p).map_err(err)?.kind != Kind::Directory { return Err("select a directory".into()); }
    Ok(p)
}
#[cfg(windows)]
fn relative(base: &Path, path: &Path) -> Result<Option<String>> {
    let a = core::platform::shell_path(base);
    let b = core::platform::shell_path(path);
    let ac: Vec<_> = a.components().collect();
    let bc: Vec<_> = b.components().collect();
    // Canonical paths are used; only treat components with identical spelling
    // as common (case-sensitive directories are supported on Windows).
    if ac.first() != bc.first() { return Ok(None); }
    let common = ac.iter().zip(&bc).take_while(|(a,b)| a == b).count();
    let mut p = PathBuf::new();
    for _ in common..ac.len() { p.push(".."); }
    for part in &bc[common..] { p.push(part.as_os_str()); }
    if p.as_os_str().is_empty() { p.push("."); }
    Ok(Some(display(&p)?))
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::{
        collections::BTreeMap,
        ffi::c_void,
        io::Read,
        os::windows::{ffi::{OsStrExt,OsStringExt},io::FromRawHandle},
        ptr::{null,null_mut},
        time::{Duration,Instant},
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle,SetHandleInformation,HANDLE,HANDLE_FLAG_INHERIT,WAIT_OBJECT_0,WAIT_TIMEOUT},
        Security::SECURITY_ATTRIBUTES,
        System::{JobObjects::*,Registry::*,Threading::*},
    };
    const MAX_GIT_OUTPUT: usize = 4*1024*1024;
    const MAX_CONFIG_OUTPUT: usize = 256*1024;
    const MAX_STDERR: usize = 64*1024;

    // Use only OS-registered installation roots and system directories;
    // don't depend on a selected folder, PATH, COMSPEC or user registry.
    #[link(name="kernel32")]
    extern "system" {
        fn GetSystemDirectoryW(buffer: *mut u16, len: u32) -> u32;
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn CreatePipe(read: *mut HANDLE, write: *mut HANDLE, attrs: *const SECURITY_ATTRIBUTES, size: u32) -> i32;
    }
    fn wide(s: &OsStr) -> Vec<u16> { s.encode_wide().chain(Some(0)).collect() }
    fn os_error() -> String { err(std::io::Error::last_os_error()) }
    fn system_directory() -> Result<PathBuf> {
        let mut buf = vec![0u16;32768];
        let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(),buf.len() as u32) };
        if n==0 || n as usize>=buf.len() { return Err(os_error()); }
        Ok(PathBuf::from(OsString::from_wide(&buf[..n as usize])))
    }
    fn fixed_drive(p: &Path) -> Result<()> {
        let plain=core::platform::shell_path(p);
        let mut parts=plain.components();
        let prefix=parts.next().ok_or("missing drive")?;
        if !matches!(prefix, Component::Prefix(p) if matches!(p.kind(),std::path::Prefix::Disk(_))) {
            return Err("Git and terminal operations require a local fixed drive".into());
        }
        let mut root=PathBuf::from(prefix.as_os_str()); root.push("\\");
        // DRIVE_FIXED=3. Reject mapped remote drives, UNC and removable media.
        if unsafe{GetDriveTypeW(wide(root.as_os_str()).as_ptr())}!=3 {
            return Err("Git and terminal operations require a local fixed drive".into());
        }
        Ok(())
    }
    fn machine_string(key: &str, name: &str) -> Option<PathBuf> {
        let key=wide(OsStr::new(key)); let name=wide(OsStr::new(name));
        let mut bytes=vec![0u16;32768]; let mut len=(bytes.len()*2) as u32;
        let code=unsafe{RegGetValueW(HKEY_LOCAL_MACHINE,key.as_ptr(),name.as_ptr(),RRF_RT_REG_SZ|RRF_SUBKEY_WOW6464KEY,
            null_mut(),bytes.as_mut_ptr().cast(),&mut len)};
        if code!=0||len%2!=0||len as usize>bytes.len()*2{return None;}
        let n=bytes[..len as usize/2].iter().position(|c|*c==0)?;
        if n==0{return None;}
        Some(PathBuf::from(OsString::from_wide(&bytes[..n])))
    }
    pub(super) fn git_executable() -> Result<PathBuf> {
        let install=machine_string(r"SOFTWARE\GitForWindows","InstallPath")
            .ok_or("Git for Windows is not registered for all users; install it explicitly to enable Git status")?;
        let program_files=machine_string(r"SOFTWARE\Microsoft\Windows\CurrentVersion","ProgramFilesDir")
            .ok_or("Windows Program Files installation directory is unavailable")?;
        let root=directory(program_files)?;
        let install=directory(install)?;
        if install==root || !install.starts_with(&root) { return Err("Git is not installed under machine Program Files".into()); }
        fixed_drive(&install)?;
        let candidate=install.join("mingw64").join("bin").join("git.exe");
        let executable=selected(candidate.clone())?;
        if !executable.starts_with(&install) || core::properties(&executable).map_err(err)?.kind!=Kind::File {
            return Err("Git executable is outside the trusted installation directory".into());
        }
        // Use the real Git executable, not cmd/git.exe, a shell wrapper or a
        // PATH hit. The machine installation and its ACLs remain a trust assumption.
        Ok(executable)
    }

    struct Handle(HANDLE);
    impl Drop for Handle { fn drop(&mut self){ unsafe{CloseHandle(self.0);} } }
    impl Handle {
        fn file(self) -> fs::File {
            let raw=self.0; std::mem::forget(self);
            unsafe{fs::File::from_raw_handle(raw)}
        }
    }
    fn pipe() -> Result<(Handle,Handle)> {
        let mut r=null_mut();let mut w=null_mut();
        let attrs=SECURITY_ATTRIBUTES{nLength:std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,lpSecurityDescriptor:null_mut(),bInheritHandle:1};
        if unsafe{CreatePipe(&mut r,&mut w,&attrs,0)}==0 {return Err(os_error());}
        Ok((Handle(r),Handle(w)))
    }
    fn non_inherit(h:&Handle)->Result<()>{
        if unsafe{SetHandleInformation(h.0,HANDLE_FLAG_INHERIT,0)}==0{Err(os_error())}else{Ok(())}
    }
    struct Attributes{list:LPPROC_THREAD_ATTRIBUTE_LIST,_storage:Vec<usize>}
    impl Drop for Attributes{fn drop(&mut self){unsafe{DeleteProcThreadAttributeList(self.list);}}}
    impl Attributes{
        fn new(handles:&[HANDLE])->Result<Self>{
            let mut size=0usize;
            unsafe{InitializeProcThreadAttributeList(null_mut(),1,0,&mut size);}
            if size==0{return Err(os_error());}
            let mut storage=vec![0usize;size.div_ceil(std::mem::size_of::<usize>())];
            let list=storage.as_mut_ptr().cast();
            if unsafe{InitializeProcThreadAttributeList(list,1,0,&mut size)}==0{return Err(os_error());}
            let attrs=Self{list,_storage:storage};
            if unsafe{UpdateProcThreadAttribute(list,0,PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                handles.as_ptr().cast(),std::mem::size_of_val(handles),null_mut(),null())}==0{return Err(os_error());}
            Ok(attrs)
        }
    }
    fn resource_job()->Result<Handle>{
        let h=unsafe{CreateJobObjectW(null(),null())};
        if h.is_null(){return Err(os_error());}
        let guard=Handle(h);
        let mut info:JOBOBJECT_EXTENDED_LIMIT_INFORMATION=unsafe{std::mem::zeroed()};
        info.BasicLimitInformation.LimitFlags=JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE|JOB_OBJECT_LIMIT_ACTIVE_PROCESS|
            JOB_OBJECT_LIMIT_PROCESS_MEMORY|JOB_OBJECT_LIMIT_JOB_MEMORY;
        info.BasicLimitInformation.ActiveProcessLimit=1;
        info.ProcessMemoryLimit=256*1024*1024;info.JobMemoryLimit=info.ProcessMemoryLimit;
        if unsafe{SetInformationJobObject(h,JobObjectExtendedLimitInformation,(&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&info) as u32)}==0{return Err(os_error());}
        Ok(guard)
    }
    struct ProcessResult{code:u32,stdout:Vec<u8>,stderr:Vec<u8>}
    fn bounded_read(file:fs::File,limit:usize)->std::io::Result<Vec<u8>>{
        let mut bytes=Vec::new();file.take(limit as u64+1).read_to_end(&mut bytes)?;Ok(bytes)
    }
    fn environment(exe:&Path)->Result<Vec<u16>>{
        let sys=system_directory()?;
        let windir=sys.parent().ok_or("Windows directory unavailable")?;
        let bin=exe.parent().ok_or("Git binary directory unavailable")?;
        let mut env=BTreeMap::<String,String>::new();
        env.insert("SystemRoot".into(),display(windir)?);
        env.insert("WINDIR".into(),display(windir)?);
        env.insert("PATH".into(),format!("{};{}",display(bin)?,display(&sys)?));
        // Do not inherit GIT_CONFIG_COUNT, GIT_DIR, GIT_TRACE, PATH, HOME,
        // SSH agents or any other caller-controlled environment variables.
        for (k,v) in [
            ("GIT_CONFIG_NOSYSTEM","1"),("GIT_CONFIG_SYSTEM","NUL"),("GIT_CONFIG_GLOBAL","NUL"),
            ("GIT_ATTR_NOSYSTEM","1"),("GIT_OPTIONAL_LOCKS","0"),("GIT_NO_LAZY_FETCH","1"),
            ("GIT_ALLOW_PROTOCOL",""),("GIT_PROTOCOL_FROM_USER","0"),("GIT_TERMINAL_PROMPT","0"),
            ("GCM_INTERACTIVE","never"),("LANG","C"),("LC_ALL","C"),
        ] { env.insert(k.into(),v.into()); }
        let mut block=Vec::new();
        let mut ordered:Vec<_>=env.into_iter().collect();
        ordered.sort_by_key(|(k,_)|k.to_ascii_uppercase());
        for (key,value) in ordered {block.extend(format!("{key}={value}").encode_utf16());block.push(0);}
        block.push(0);Ok(block)
    }
    fn run(exe:&Path,args:&[String],limit:usize,cancel:&Cancel)->Result<ProcessResult>{
        if cancel.requested(){return Err("Git status cancelled".into());}
        let exe_plain=display(exe)?;
        let mut line=windows_argument(&exe_plain);
        for a in args {line.push(' ');line.push_str(&windows_argument(a));}
        let mut line:Vec<u16>=line.encode_utf16().chain(Some(0)).collect();
        if line.len()>32767{return Err("Git command line exceeds Windows limit".into());}
        let env=environment(exe)?;
        let cwd=display(exe.parent().ok_or("missing Git executable directory")?)?;
        let cwd=wide(OsStr::new(&cwd));let exe_wide=wide(OsStr::new(&exe_plain));
        let (stdin,stdin_writer)=pipe()?;non_inherit(&stdin_writer)?;
        let (stdout,stdout_writer)=pipe()?;non_inherit(&stdout)?;
        let (stderr,stderr_writer)=pipe()?;non_inherit(&stderr)?;
        let handles=[stdin.0,stdout_writer.0,stderr_writer.0];
        let attrs=Attributes::new(&handles)?;
        let job=resource_job()?;
        let mut si:STARTUPINFOEXW=unsafe{std::mem::zeroed()};
        si.StartupInfo.cb=std::mem::size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.dwFlags=STARTF_USESTDHANDLES;
        si.StartupInfo.hStdInput=stdin.0;
        si.StartupInfo.hStdOutput=stdout_writer.0;
        si.StartupInfo.hStdError=stderr_writer.0;
        si.lpAttributeList=attrs.list;
        let mut pi:PROCESS_INFORMATION=unsafe{std::mem::zeroed()};
        // The child cannot parse any configuration before being confined.
        // The explicit handle list also avoids inheriting unrelated host handles.
        if unsafe{CreateProcessW(exe_wide.as_ptr(),line.as_mut_ptr(),null(),null(),1,
            CREATE_SUSPENDED|CREATE_NO_WINDOW|CREATE_UNICODE_ENVIRONMENT|EXTENDED_STARTUPINFO_PRESENT,
            env.as_ptr().cast::<c_void>(),cwd.as_ptr(),&si.StartupInfo,&mut pi)}==0{return Err(os_error());}
        let process=Handle(pi.hProcess);let thread=Handle(pi.hThread);
        drop(stdin);drop(stdin_writer);drop(stdout_writer);drop(stderr_writer);
        if unsafe{AssignProcessToJobObject(job.0,process.0)}==0{
            let error=os_error();unsafe{TerminateProcess(process.0,1);WaitForSingleObject(process.0,5000);}
            return Err(format!("cannot enforce Git worker resource limits: {error}"));
        }
        if unsafe{ResumeThread(thread.0)}==u32::MAX{
            let error=os_error();unsafe{TerminateJobObject(job.0,1);WaitForSingleObject(process.0,5000);}
            return Err(error);
        }
        drop(thread);
        let out_file=stdout.file();let err_file=stderr.file();
        let out=std::thread::spawn(move||bounded_read(out_file,limit));
        let err_reader=std::thread::spawn(move||bounded_read(err_file,MAX_STDERR));
        let deadline=Instant::now()+Duration::from_secs(20);
        let result=loop{
            if cancel.requested()||Instant::now()>=deadline{
                unsafe{TerminateJobObject(job.0,1);WaitForSingleObject(process.0,5000);}
                break Err("Git status cancelled or exceeded 20-second process limit".to_owned());
            }
            match unsafe{WaitForSingleObject(process.0,20)}{
                WAIT_OBJECT_0=>{let mut code=0;if unsafe{GetExitCodeProcess(process.0,&mut code)}==0{break Err(os_error());}break Ok(code);},
                WAIT_TIMEOUT=>{},
                _=>{let error=os_error();unsafe{TerminateJobObject(job.0,1);WaitForSingleObject(process.0,5000);}break Err(error);},
            }
        };
        // Job close also kills the child if a wait or termination failed.
        drop(job);
        let stdout=out.join().map_err(|_|"Git stdout reader failed")?.map_err(err)?;
        let stderr=err_reader.join().map_err(|_|"Git stderr reader failed")?.map_err(err)?;
        let code=result?;
        if stdout.len()>limit||stderr.len()>MAX_STDERR{return Err("Git output exceeds byte budget; inspect a smaller repository".into());}
        Ok(ProcessResult{code,stdout,stderr})
    }
    fn absent(p:&Path)->Result<bool>{
        match fs::symlink_metadata(p){Ok(_)=>Ok(false),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(true),Err(e)=>Err(err(e))}
    }
    fn repo_root(start:PathBuf)->Result<Option<PathBuf>>{
        let start=selected(start)?;
        fixed_drive(&start)?;
        let dir=if core::properties(&start).map_err(err)?.kind==Kind::File {
            start.parent().ok_or("selected file has no directory")?.to_owned()
        } else {start};
        for ancestor in dir.ancestors(){
            let dot=ancestor.join(".git");
            match core::properties(&dot){
                Ok(e) if e.kind==Kind::Directory=>{
                    // Do not inspect internal .git directories as worktree contents.
                    if dir.starts_with(&dot){return Err("select a repository worktree directory, not .git metadata".into());}
                    return Ok(Some(ancestor.to_owned()));
                },
                Ok(_)=>return Err("linked worktrees, submodules and reparse .git entries are unsupported by this Git status adapter".into()),
                Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
                Err(e)=>return Err(err(e)),
            }
        }
        Ok(None)
    }
    fn guard_repo(dot:&Path)->Result<tasks::Stamp>{
        // These can redirect the repository or object lookups to other paths.
        for name in ["commondir","gitdir","config.worktree","objects/info/alternates","objects/info/http-alternates"]{
            if !absent(&dot.join(name))? {return Err(format!("unsupported Git repository indirection: {name}"));}
        }
        for name in ["objects","objects/info","objects/pack","refs","info","logs"]{
            let p=dot.join(name);
            if !absent(&p)? && core::properties(&p).map_err(err)?.kind!=Kind::Directory {
                return Err(format!("Git metadata path is not a physical directory: {name}"));
            }
        }
        for name in ["HEAD","index","packed-refs","shallow","info/exclude","info/attributes","objects/info/packs"]{
            let p=dot.join(name);
            if name=="HEAD" || !absent(&p)? {
                core::check_content_read(&p).map_err(err)?;
            }
        }
        let config=dot.join("config");
        core::check_content_read(&config).map_err(err)?;
        if fs::metadata(&config).map_err(err)?.len()>MAX_CONFIG_OUTPUT as u64{return Err("repository config exceeds 256 KiB".into());}
        tasks::Stamp::read(&config).map_err(err)
    }
    fn validate_config(raw:&[u8])->Result<()>{
        // git config --file --no-includes --null --list emits key LF value NUL.
        // Inspect keys, never evaluate values. A repository with any external
        // filter/command configuration is deliberately not inspected.
        for record in raw.split(|b|*b==0).filter(|r|!r.is_empty()){
            let k=record.split(|b|*b==b'\n').next().unwrap_or_default();
            let key=std::str::from_utf8(k).map_err(err)?.to_ascii_lowercase();
            if key.starts_with("include.")||key.starts_with("includeif.")||key.starts_with("filter.")||
                key.starts_with("extensions.") && key!="extensions.objectformat"||
                matches!(key.as_str(),"core.worktree"|"core.alternaterefscommand")||
                key.starts_with("remote.")&&key.ends_with(".promisor")||
                key.starts_with("diff.")&&(key.ends_with(".command")||key.ends_with(".textconv")) {
                return Err(format!("unsupported repository configuration for read-only inspection: {key}"));
            }
        }
        Ok(())
    }
    pub(super) fn git_status(path:PathBuf,max:usize,ignored:bool,cancel:&Cancel)->Result<Value>{
        let exe=git_executable()?;
        let Some(root)=repo_root(path)? else {return Ok(json!({"repository":false,"root":null,"rows":[],"truncated":false}));};
        let dot=root.join(".git");
        let stamp=guard_repo(&dot)?;
        let config=dot.join("config");
        let preflight=run(&exe,&["--no-pager".into(),"config".into(),"--file".into(),display(&config)?,
            "--no-includes".into(),"--null".into(),"--list".into()],MAX_CONFIG_OUTPUT,cancel)?;
        if preflight.code!=0{return Err(format!("cannot inspect Git repository config (exit {}): {}",preflight.code,String::from_utf8_lossy(&preflight.stderr)));}
        validate_config(&preflight.stdout)?;
        if !stamp.matches(&config){return Err("repository config changed during inspection; retry".into());}
        // Let normal Git worktree discovery retain its ownership/safe.directory
        // checks. -C is an argument after process startup, not the DLL search cwd.
        let mut args=vec!["--no-pager".to_owned(),"--no-optional-locks".to_owned(),
            "-C".to_owned(),display(&root)?];
        for kv in ["core.fsmonitor=false","core.hooksPath=NUL","core.untrackedCache=false","core.splitIndex=false",
            "core.attributesFile=NUL","core.excludesFile=NUL","core.preloadIndex=false","diff.external=","diff.renames=false",
            "diff.ignoreSubmodules=all","status.submoduleSummary=false","submodule.recurse=false","fetch.recurseSubmodules=false",
            "protocol.allow=never","protocol.file.allow=never","credential.helper="] {
            args.extend(["-c".into(),kv.into()]);
        }
        args.extend(["status","--porcelain=v2","--branch","--ahead-behind","-z","--no-renames","--ignore-submodules=all",
            "--untracked-files=normal",if ignored{"--ignored=matching"}else{"--ignored=no"},"--"].map(str::to_owned));
        let result=run(&exe,&args,MAX_GIT_OUTPUT,cancel)?;
        if !stamp.matches(&config){return Err("repository config changed during inspection; retry".into());}
        if result.code!=0{return Err(format!("Git status failed (exit {}): {}",result.code,String::from_utf8_lossy(&result.stderr)));}
        let mut data=parse_status(&result.stdout,max)?;
        data["repository"]=json!(true);data["root"]=json!(display(&root)?);
        data["gitExecutable"]=json!(display(&exe)?);
        data["scope"]=json!("Entire conventional worktree; untracked directories may be summarized; submodule contents and renames are not inspected. Read-only snapshot, no Git network transport.");
        if !result.stderr.is_empty(){data["warning"]=json!(String::from_utf8_lossy(&result.stderr));}
        Ok(data)
    }

    pub(super) fn terminal(path:PathBuf,shell:&str,confirmed:bool,cancel:&Cancel)->Result<Value>{
        if !confirmed{return Err("explicit terminal confirmation required".into());}
        let dir=directory(path)?;
        fixed_drive(&dir)?;
        let sys=system_directory()?;
        let (exe,args): (PathBuf,&[&str])=match shell{
            "powershell"=>(sys.join("WindowsPowerShell/v1.0/powershell.exe"),&["-NoLogo","-NoProfile","-NoExit"]),
            "cmd"=>(sys.join("cmd.exe"),&["/D","/Q"]),
            _=>return Err("supported terminal types are powershell and cmd".into()),
        };
        let exe=selected(exe)?;
        if !exe.starts_with(sys.canonicalize().map_err(err)?)||core::properties(&exe).map_err(err)?.kind!=Kind::File{
            return Err("system terminal executable is unavailable".into());
        }
        if cancel.requested(){return Err("terminal launch cancelled".into());}
        // Never put the selected directory into a command string. No /C,
        // -Command, profiles, CMD AutoRun, arbitrary argv or executable paths.
        let exe_plain=display(&exe)?;let dir_plain=display(&dir)?;
        let mut line=windows_argument(&exe_plain);
        for arg in args {line.push(' ');line.push_str(&windows_argument(arg));}
        let mut line:Vec<u16>=line.encode_utf16().chain(Some(0)).collect();
        let exe_wide=wide(OsStr::new(&exe_plain));let cwd=wide(OsStr::new(&dir_plain));
        // STARTF_USESTDHANDLES must stay unset so a GUI parent with no
        // console (or redirected output) gets genuine new console stdio.
        let mut si:STARTUPINFOW=unsafe{std::mem::zeroed()};
        si.cb=std::mem::size_of::<STARTUPINFOW>() as u32;
        let mut pi:PROCESS_INFORMATION=unsafe{std::mem::zeroed()};
        if unsafe{CreateProcessW(exe_wide.as_ptr(),line.as_mut_ptr(),null(),null(),0,
            CREATE_NEW_CONSOLE,null(),cwd.as_ptr(),&si,&mut pi)}==0{return Err(os_error());}
        let _process=Handle(pi.hProcess);let _thread=Handle(pi.hThread);
        Ok(json!({"launched":true,"pid":pi.dwProcessId,"shell":shell,"executable":exe_plain,"directory":dir_plain}))
    }
}

fn parse_status(bytes:&[u8],max:usize)->Result<Value>{
    // NUL framing preserves spaces, tabs and non-ASCII paths. All Git for
    // Windows path strings must be representable without lossy decoding.
    if !bytes.is_empty() && !bytes.ends_with(&[0]) {return Err("incomplete Git porcelain record".into());}
    let raw=std::str::from_utf8(bytes).map_err(err)?;
    let mut records=raw.split_terminator('\0');
    let mut head=None;let mut oid=None;let mut upstream=None;let(mut ahead,mut behind)=(None,None);
    let mut rows=Vec::new();let mut total=0usize;let mut changed=0usize;let mut ignored=0usize;
    let mut tracked=0usize;let mut untracked=0usize;let mut conflicts=0usize;
    while let Some(line)=records.next(){
        if let Some(value)=line.strip_prefix("# branch.head "){head=Some(value);continue;}
        if let Some(value)=line.strip_prefix("# branch.oid "){oid=Some(value);continue;}
        if let Some(value)=line.strip_prefix("# branch.upstream "){upstream=Some(value);continue;}
        if let Some(value)=line.strip_prefix("# branch.ab "){
            let (a,b)=value.split_once(' ').ok_or("invalid branch.ab record")?;
            ahead=Some(a.strip_prefix('+').ok_or("invalid ahead count")?.parse::<u64>().map_err(err)?);
            behind=Some(b.strip_prefix('-').ok_or("invalid behind count")?.parse::<u64>().map_err(err)?);continue;
        }
        if line.starts_with("# "){continue;}
        if line.is_empty(){return Err("empty Git porcelain record".into());}
        let (kind,path,xy,sub,original)=match line.as_bytes()[0]{
            b'1'|b'2'|b'u'=>{
                let kind=match line.as_bytes()[0]{b'1'=>"tracked",b'2'=>"rename",_=>"unmerged"};
                let count=match kind{"tracked"=>9,"rename"=>10,_=>11};
                let fields:Vec<_>=line.splitn(count,' ').collect();
                if fields.len()!=count||fields[1].len()!=2||!fields[1].is_ascii()||fields[count-1].is_empty(){return Err("invalid tracked Git record".into());}
                tracked+=1;if kind=="unmerged"{conflicts+=1;}
                let original=if kind=="rename"{Some(records.next().filter(|s|!s.is_empty()).ok_or("missing original path")?)}else{None};
                (kind,fields[count-1],fields[1],Some(fields[2]),original)
            },
            b'?'|b'!'=>{
                let path=line.get(2..).filter(|s|!s.is_empty()).ok_or("invalid untracked Git record")?;
                if line.as_bytes().get(1)!=Some(&b' '){return Err("invalid untracked Git prefix".into());}
                if line.starts_with('?'){untracked+=1;("untracked",path,"??",None,None)}
                else{ignored+=1;("ignored",path,"!!",None,None)}
            },
            _=>return Err("unsupported Git porcelain record".into()),
        };
        total+=1;if kind!="ignored"{changed+=1;}
        if rows.len()<max{
            rows.push(json!({"kind":kind,"path":path,"xy":xy,"index":&xy[..1],"worktree":&xy[1..],
                "submodule":sub,"originalPath":original}));
        }
    }
    let head=head.ok_or("Git status omitted branch.head")?;
    let oid=oid.ok_or("Git status omitted branch.oid")?;
    Ok(json!({"branch":if head=="(detached)"{None}else{Some(head)},"detached":head=="(detached)",
        "oid":if oid=="(initial)"{None}else{Some(oid)},"unborn":oid=="(initial)",
        "upstream":upstream,"ahead":ahead,"behind":behind,
        "clean":changed==0,"totalRows":total,"tracked":tracked,"untracked":untracked,"ignored":ignored,
        "conflicts":conflicts,"rows":rows,"truncated":total>max}))
}

pub fn git_available()->bool{
    #[cfg(windows)]{win::git_executable().is_ok()}
    #[cfg(not(windows))]{false}
}
impl Host{
    fn developer_lease(&self,cancel:&Cancel)->Result<core::plugins::Lease<()>>{
        self.plugins.runtime().acquire(ID,"tools",Trigger::Foreground,cancel,|_|Ok(())).map_err(err)
    }
    pub fn developer_git(&self,v:&Value)->Result<Value>{
        let job=self.begin()?;let lease=self.developer_lease(&job.cancel)?;
        let max=count(v,"maxResults",500,2000)?;
        if max==0{return Err("maxResults must be 1..2000".into());}
        #[cfg(windows)] let data=win::git_status(path_field(v,"path")?,max,bool_field(v,"includeIgnored"),lease.cancel())?;
        #[cfg(not(windows))] let data={return Err("Git status adapter requires Windows".into());};
        lease.check_current().map_err(err)?;Ok(data)
    }
    pub fn developer_paths(&self,v:&Value)->Result<Value>{
        let job=self.begin()?;let lease=self.developer_lease(&job.cancel)?;
        #[cfg(windows)] let data={
            let p=selected(path_field(v,"path")?)?;
            let absolute=display(&p)?;
            let relative=if v["base"].is_null(){None}else{relative(&directory(path_field(v,"base")?)?,&p)?};
            json!({"path":absolute,"name":p.file_name().and_then(OsStr::to_str),"relative":relative,
                "uri":file_uri(&absolute)?,"powershellLiteral":powershell_literal(&absolute),
                "windowsArgument":windows_argument(&absolute),"cmdArgument":cmd_argument(&absolute),
                "scope":"Canonical existing path; PowerShell uses a single-quoted argument (use -LiteralPath for cmdlets); Windows argument follows CRT quoting. CMD argument unavailable for percent/exclamation expansion. Strings are for copying only."})
        };
        #[cfg(not(windows))] let data={return Err("developer paths require Windows".into());};
        lease.check_current().map_err(err)?;Ok(data)
    }
    pub fn developer_terminal(&self,v:&Value)->Result<Value>{
        let job=self.begin()?;let lease=self.developer_lease(&job.cancel)?;
        lease.check_current().map_err(err)?;
        #[cfg(windows)] let data=win::terminal(path_field(v,"path")?,str_field(v,"shell")?,v["confirmed"]==true,lease.cancel())?;
        #[cfg(not(windows))] let data={return Err("system terminal requires Windows".into());};
        // Once the explicit launch happens, report the actual outcome even
        // if the plugin is disabled concurrently.
        Ok(data)
    }
}
