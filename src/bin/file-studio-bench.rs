use file_studio::{DirectoryStream,Entry,Sort,sort_entries};
use std::{fs,io,path::Path,time::Instant};
fn main()->io::Result<()>{
    let mut args=std::env::args_os().skip(1);let root=args.next().ok_or_else(||io::Error::other("fixture directory required"))?;
    let count:usize=args.next().and_then(|v|v.to_str()?.parse().ok()).unwrap_or(100_000);
    if !(1..=100_000).contains(&count){return Err(io::Error::other("invalid fixture size"));}
    let root=Path::new(&root);fs::create_dir(root)?;
    for i in 0..count{fs::OpenOptions::new().create_new(true).write(true).open(root.join(format!("file-{i:06}.txt")))?;}
    println!("fixture_count={count}; first_batch=256; measurements_ms; initial_enumeration=OS-cache-uncontrolled");
    for i in 0..5{let start=Instant::now();let mut dir=DirectoryStream::open(root)?;let mut entries:Vec<Entry>=dir.batch(256)?.into_iter().collect::<io::Result<_>>()?;let first=start.elapsed();
        loop{let b=dir.batch(4096)?;if b.is_empty(){break;}entries.extend(b.into_iter().collect::<io::Result<Vec<_>>>()?);}
        let enumerate=start.elapsed();sort_entries(&mut entries,Sort::Name,false);let total=start.elapsed();let s=Instant::now();let found=entries.iter().filter(|e|e.name.to_string_lossy().contains("000")).count();
        if entries.len()!=count{return Err(io::Error::other("fixture count mismatch"));}
        println!("sample={i}; first_batch_ms={:.3}; enumeration_ms={:.3}; sorted_total_ms={:.3}; filter_ms={:.3}; matches={found}",first.as_secs_f64()*1000.,enumerate.as_secs_f64()*1000.,total.as_secs_f64()*1000.,s.elapsed().as_secs_f64()*1000.);
    }
    // The CI runner owns the explicitly provided fixture directory and cleans it.
    Ok(())
}
