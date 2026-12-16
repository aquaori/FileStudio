use file_studio as core;
use std::{env, ffi::OsString, io, path::Path, process::ExitCode};

fn run(a: &[OsString]) -> io::Result<()> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput,"invalid command or arguments; run --help");
    let arg = |i: usize| a.get(i).map(Path::new).ok_or_else(invalid);
    let cmd = a.first().and_then(|x| x.to_str()).unwrap_or("--help");
    match cmd {
        "--help" | "help" => println!("File Studio core 0.1.0\nlist [path] [filter] | stat PATH | mkdir PATH | touch PATH\ncopy SRC DST | move SRC DST | rename PATH NAME | open PATH\nvolumes | locations | verify SRC DST | recycle PATH | recycle-stats DRIVE | recycle-list | restore-recycle ORIGINAL | delete-permanent PATH --confirm [--recursive]"),
        "list" if a.len() <= 3 => {
            let path = a.get(1).map(Path::new).unwrap_or(Path::new("."));
            let filter = a.get(2).and_then(|v| v.to_str());
            for e in core::list(path,core::Sort::Name,false,filter)? { println!("{:?}\t{:?}\t{}",e.kind,e.size,e.name.to_string_lossy()); }
        }
        "stat" if a.len()==2 => println!("{:#?}",core::properties(arg(1)?)?),
        "mkdir" if a.len()==2 => println!("{:?}",core::create_directory(arg(1)?)?),
        "touch" if a.len()==2 => println!("{:?}",core::create_file(arg(1)?)?),
        "copy" if a.len()==3 => println!("{:?}",core::copy_path(arg(1)?,arg(2)?)?),
        "move" if a.len()==3 => println!("{:?}",core::move_path(arg(1)?,arg(2)?)?),
        "rename" if a.len()==3 => println!("{:?}",core::rename(arg(1)?,&a[2])?),
        "open" if a.len()==2 => core::open(arg(1)?)?,
        "recycle" if a.len()==2 => core::recycle(arg(1)?)?,
        #[cfg(windows)]
        "recycle-stats" if a.len()==2 => {let (items,bytes)=core::platform::recycle_stats(arg(1)?)?;println!("{items} {bytes}");}
        #[cfg(windows)]
        "recycle-list" if a.len()==1 => for item in core::platform::recycle_items()?{println!("{:?}\t{:?}",item.id,item.original);},
        #[cfg(windows)]
        "restore-recycle" if a.len()==2 => println!("{:?}",core::platform::restore_recycle_unique(arg(1)?)?),
        "volumes" if a.len()==1 => for v in core::platform::volumes()?{println!("{:?}",v);},
        "locations" if a.len()==1 => for v in core::platform::locations(){println!("{:?}",v);},
        "verify" if a.len()==3 => core::verify_tree(arg(1)?,arg(2)?)?,
        "delete-permanent" if (a.len()==3 || a.len()==4) && a[2]=="--confirm" && (a.len()==3 || a[3]=="--recursive") => core::delete_permanent(arg(1)?,a.len()==4)?,
        _ => return Err(invalid()),
    }
    Ok(())
}
fn main() -> ExitCode {
    match run(&env::args_os().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => { eprintln!("File Studio: {e}"); ExitCode::FAILURE }
    }
}
