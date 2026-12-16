#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use file_studio as core;
use core::tasks::{self, journal::Journal, Action, History, Plan, Record, Stamp};
use core::plugins::official::{OfficialRuntime, RenameBatch};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, ffi::OsStr, path::PathBuf, sync::{Arc, Mutex}, time::UNIX_EPOCH};
use tauri::{Emitter, Manager, State};

type Result<T> = std::result::Result<T, String>;
fn error(e: impl std::fmt::Display) -> String { e.to_string() }
fn path(p: &str) -> Result<PathBuf> {
    let p = PathBuf::from(p);
    if !p.is_absolute() { return Err("需要绝对路径".into()); }
    Ok(p)
}
fn text(p: &OsStr) -> Result<String> { p.to_str().map(str::to_owned).ok_or_else(|| "路径无法无损表示为 Unicode".into()) }

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Entry { path: String, name: String, kind: &'static str, size: Option<u64>, modified: Option<u64>, hidden: bool, readonly: bool }
impl TryFrom<core::Entry> for Entry {
    type Error = String;
    fn try_from(e: core::Entry) -> Result<Self> {
        Ok(Self { path: text(e.path.as_os_str())?, name: text(&e.name)?, kind: match e.kind { core::Kind::Directory => "directory", core::Kind::File => "file", core::Kind::Link => "link", core::Kind::Other => "other" }, size: e.size, modified: e.modified.and_then(|v| v.duration_since(UNIX_EPOCH).ok()).map(|v| v.as_millis() as u64), hidden: e.hidden, readonly: e.readonly })
    }
}
#[derive(Serialize)] struct Location { label: &'static str, path: String }
#[derive(Serialize)] struct Volume { root: String, free: Option<u64>, total: Option<u64> }
#[derive(Serialize)] #[serde(rename_all = "camelCase")]
struct Bootstrap { locations: Vec<Location>, volumes: Vec<Volume>, recovery: usize, unreadable: usize, initial_directory: Option<String> }
#[derive(Serialize)] struct Listing { entries: Vec<Entry>, path: String, parent: Option<String>, crumbs: Vec<String>, omissions: Vec<String>, omitted: usize }
#[derive(Serialize)] struct Resolved { directory: String, selected: Option<String> }

#[derive(Clone)] struct Backend { inner: Arc<Mutex<Engine>>, journal: Journal, active_cancel: Arc<Mutex<Option<tasks::Cancel>>>, plugins: Result<OfficialRuntime>, clipboard: Arc<Mutex<Option<ClipboardSnapshot>>> }
struct ClipboardSnapshot { sequence: u32, cut: bool, stamps: HashMap<PathBuf, Stamp> }
struct Engine { history: History, pending: usize, unreadable: usize, stamps: HashMap<PathBuf, Stamp>, generation: u64, transfer: Option<(u64, core::operations::PreparedTransfer)>, rename_batch: Option<(u64, RenameBatch)> }
impl Backend {
    fn begin(&self) -> Result<tasks::Cancel> {
        let mut slot = self.active_cancel.lock().map_err(error)?;
        if slot.is_some() { return Err("已有任务正在运行".into()); }
        let cancel = tasks::Cancel::default(); *slot = Some(cancel.clone()); Ok(cancel)
    }
    fn end(&self) { if let Ok(mut slot) = self.active_cancel.lock() { *slot = None; } }
    fn plugin_runtime(&self) -> Result<&OfficialRuntime> { self.plugins.as_ref().map_err(Clone::clone) }
    fn plugin_work<T>(&self, f: impl FnOnce(&OfficialRuntime, &tasks::Cancel) -> Result<T>) -> Result<T> {
        let runtime = self.plugin_runtime()?;
        let cancel = self.begin()?;
        let result = f(runtime, &cancel);
        self.end(); runtime.runtime().reap(); result
    }
}

#[tauri::command]
async fn bootstrap(state: State<'_, Backend>) -> Result<Bootstrap> {
    let inner = state.inner.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let locations = core::platform::locations().into_iter().filter_map(|v| Some(Location { label: v.label, path: text(v.path.as_os_str()).ok()? })).collect();
        let volumes = core::platform::volumes().map_err(error)?.into_iter().filter_map(|v| Some(Volume { root: text(v.root.as_os_str()).ok()?, free: v.free, total: v.total })).collect();
        let engine = inner.lock().map_err(error)?;
        let initial_directory = std::env::args_os().nth(1).map(PathBuf::from).filter(|p| p.is_absolute() && p.is_dir()).and_then(|p| text(p.as_os_str()).ok());
        Ok(Bootstrap { locations, volumes, recovery: engine.pending, unreadable: engine.unreadable, initial_directory })
    }).await.map_err(error)?
}

#[tauri::command]
async fn resolve_location(input: String, base: Option<String>) -> Result<Resolved> {
    tauri::async_runtime::spawn_blocking(move || {
        let input = PathBuf::from(input.trim().trim_matches('"'));
        let full = if input.is_absolute() { input } else { path(&base.ok_or("请输入绝对路径")?)?.join(input) };
        let full = full.canonicalize().map_err(error)?;
        if full.is_dir() { return Ok(Resolved { directory: text(full.as_os_str())?, selected: None }); }
        let parent = full.parent().ok_or("没有父目录")?;
        Ok(Resolved { directory: text(parent.as_os_str())?, selected: Some(text(full.as_os_str())?) })
    }).await.map_err(error)?
}

#[tauri::command]
async fn list_directory(directory: String, sort: String, descending: bool, filter: String, hidden: bool) -> Result<Listing> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = path(&directory)?.canonicalize().map_err(error)?;
        let sort = match sort.as_str() { "size" => core::Sort::Size, "modified" => core::Sort::Modified, "kind" => core::Sort::Kind, _ => core::Sort::Name };
        let mut stream = core::DirectoryStream::open(&p).map_err(error)?;
        let mut raw = Vec::new();
        let mut omissions = Vec::new();
        let mut omitted = 0usize;
        let filter = filter.to_lowercase();
        loop {
            let batch = stream.batch(256).map_err(error)?;
            if batch.is_empty() { break; }
            for item in batch {
                match item {
                    Ok(e) if (hidden || !e.hidden) && (filter.is_empty() || e.name.to_string_lossy().to_lowercase().contains(&filter)) => raw.push(e),
                    Ok(_) => {},
                    Err(e) => { omitted += 1; if omissions.len() < 20 { omissions.push(error(e)); } }
                }
            }
        }
        core::sort_entries(&mut raw, sort, descending);
        let entries = raw.into_iter().filter_map(|e| match Entry::try_from(e) { Ok(e) => Some(e), Err(e) => { omitted += 1; if omissions.len() < 20 { omissions.push(e); } None } }).collect();
        let crumbs = core::navigation::crumbs(&p).into_iter().map(|v| text(v.as_os_str())).collect::<Result<Vec<_>>>()?;
        let parent = p.parent().map(|v| text(v.as_os_str())).transpose()?;
        Ok(Listing { entries, path: directory, parent, crumbs, omissions, omitted })
    }).await.map_err(error)?
}

#[tauri::command]
async fn open_entry(entry: String) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || core::open(&path(&entry)?).map_err(error)).await.map_err(error)?
}

// Freeze and validate objects before a confirmation dialog. Only one pending
// selection is retained; a new prepare invalidates earlier selections.
#[tauri::command]
async fn prepare_selection(paths: Vec<String>, state: State<'_, Backend>) -> Result<u64> {
    let inner = state.inner.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut engine = inner.lock().map_err(error)?;
        if paths.is_empty() || paths.len() > core::operations::MAX_BATCH { return Err("选择数量超出操作范围".into()); }
        engine.generation = engine.generation.wrapping_add(1);
        engine.stamps.clear();
        let mut stamps = HashMap::new();
        for p in paths { let p = path(&p)?; let stamp = Stamp::read(&p).map_err(error)?; stamps.insert(p, stamp); }
        engine.stamps = stamps;
        Ok(engine.generation)
    }).await.map_err(error)?
}

#[derive(Deserialize)] #[serde(rename_all = "camelCase")]
struct Mutation { action: String, paths: Vec<String>, directory: Option<String>, name: Option<String>, selection_token: Option<u64> }
#[derive(Serialize)] #[serde(rename_all = "camelCase")]
struct Operation { action: String, source: String, target: Option<String>, success: bool, error: Option<String>, warning: Option<String>, modified: Option<u64>, reversible: bool }
impl From<&Record> for Operation {
    fn from(r: &Record) -> Self {
        Self { action: format!("{:?}", r.action), source: r.source.to_string_lossy().into_owned(), target: r.target.as_ref().map(|p| p.to_string_lossy().into_owned()), success: r.result.is_ok(), error: r.result.as_ref().err().cloned(), warning: r.warning.clone(), modified: r.when.duration_since(UNIX_EPOCH).ok().map(|d| d.as_millis() as u64), reversible: r.reversible }
    }
}
fn plan_existing(engine: &Engine, action: Action, p: PathBuf, dest: Option<PathBuf>) -> Result<Plan> {
    let stamp = engine.stamps.get(&p).ok_or("操作对象尚未确认")?;
    if !stamp.matches(&p) { return Err("操作对象已变化，请刷新后重试".into()); }
    let mut plan = Plan::existing(action, p, dest).map_err(error)?;
    // The operation runner checks the originally captured identity again.
    plan.expected = Some(stamp.clone());
    Ok(plan)
}
fn leaf(name: Option<String>) -> Result<String> {
    let name = name.ok_or("需要文件名称")?;
    core::validate_name(OsStr::new(&name)).map_err(error)?;
    Ok(name)
}
fn make_plans(engine: &Engine, m: Mutation) -> Result<Vec<Plan>> {
    if matches!(m.action.as_str(), "rename" | "copy" | "move" | "recycle") && m.selection_token != Some(engine.generation) { return Err("确认对象已失效，请重新选择".into()); }
    let directory = m.directory.as_deref().map(path).transpose()?;
    let mut plans = Vec::new();
    match m.action.as_str() {
        "mkdir" | "touch" => plans.push(Plan::create(directory.ok_or("需要目标文件夹")?.join(leaf(m.name)?), m.action == "mkdir")),
        "rename" => {
            if m.paths.len() != 1 { return Err("重命名需要单个对象".into()); }
            let p = path(&m.paths[0])?;
            let dest = p.parent().ok_or("不能重命名磁盘根目录")?.join(leaf(m.name)?);
            plans.push(plan_existing(engine, Action::Move, p, Some(dest))?);
        }
        "recycle" => {
            let action = Action::Recycle;
            for raw in m.paths {
                let p = path(&raw)?;
                plans.push(plan_existing(engine, action, p, None)?);
            }
        }
        "undo" => plans.push(engine.history.undo_last().map_err(error)?),
        "redo" => plans.push(engine.history.redo_last().map_err(error)?),
        _ => return Err("未知操作".into()),
    }
    if plans.is_empty() { return Err("未选择文件".into()); }
    Ok(plans)
}

#[tauri::command]
async fn mutate(mutation: Mutation, state: State<'_, Backend>, app: tauri::AppHandle) -> Result<Vec<Operation>> {
    let backend = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut engine = backend.inner.lock().map_err(error)?;
        let plans = make_plans(&engine, mutation)?;
        engine.stamps.clear();
        let mut out = Vec::new();
        let cancel = backend.begin()?;
        tasks::run_batch_journaled(plans, &cancel, false, Some(&backend.journal), |_, record| { out.push(Operation::from(&record)); engine.history.push(record); }, |bytes, total| { let _ = app.emit("file-studio-progress", Progress { index: 0, bytes, total }); });
        backend.end();
        Ok(out)
    }).await.map_err(error)?
}

#[derive(Serialize)] struct Preview { source: String, destination: String, existing: bool, skipped: bool }
#[derive(Serialize)] struct TransferPreview { token: u64, items: Vec<Preview> }
#[derive(Serialize)] #[serde(rename_all = "camelCase")]
struct TransferResult { records: Vec<Operation>, skipped: usize, unstarted: usize, stopped_reason: Option<String> }
#[derive(Clone, Serialize)] struct Progress { index: usize, bytes: u64, total: u64 }
#[tauri::command]
async fn prepare_transfer(paths: Vec<String>, directory: String, cut: bool, collision: String, clipboard_sequence: Option<u32>, state: State<'_, Backend>) -> Result<TransferPreview> {
    let inner = state.inner.clone();
    let clipboard = state.clipboard.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut engine = inner.lock().map_err(error)?;
        engine.transfer = None;
        let paths = paths.iter().map(|p| path(p)).collect::<Result<Vec<_>>>()?;
        let check_clipboard = || -> Result<()> {
            let stored = clipboard.lock().map_err(error)?;
            if let Some(snapshot) = stored.as_ref().filter(|s| Some(s.sequence) == clipboard_sequence) {
                if snapshot.cut != cut || paths.len() != snapshot.stamps.len() { return Err("剪贴板来源不一致，请重新复制或剪切".into()); }
                for p in &paths {
                    let canonical = p.canonicalize().map_err(error)?;
                    if !snapshot.stamps.get(&canonical).is_some_and(|s| s.matches(&canonical)) { return Err("剪贴板中的源对象已变化，请重新复制或剪切".into()); }
                }
            }
            Ok(())
        };
        check_clipboard()?;
        let collision = match collision.as_str() { "skip" => core::operations::Collision::Skip, "keepBoth" => core::operations::Collision::KeepBoth, _ => core::operations::Collision::Reject };
        let transfer = core::operations::PreparedTransfer::prepare(&paths, &path(&directory)?, if cut { core::operations::Transfer::Move } else { core::operations::Transfer::Copy }, collision).map_err(error)?;
        check_clipboard()?;
        let items = transfer.preview().map(|p| Ok(Preview { source: text(p.source.as_os_str())?, destination: text(p.destination.as_os_str())?, existing: p.existing, skipped: p.skipped })).collect::<Result<Vec<_>>>()?;
        engine.generation = engine.generation.wrapping_add(1);
        let token = engine.generation;
        engine.transfer = Some((token, transfer));
        Ok(TransferPreview { token, items })
    }).await.map_err(error)?
}
#[tauri::command]
async fn execute_transfer(token: u64, state: State<'_, Backend>, app: tauri::AppHandle) -> Result<TransferResult> {
    let backend = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut engine = backend.inner.lock().map_err(error)?;
        let (current, transfer) = engine.transfer.take().ok_or("传输预检已失效")?;
        if current != token { return Err("传输预检已失效".into()); }
        let cancel = backend.begin()?;
        let outcome = transfer.execute(&backend.journal, &cancel, |index, bytes, total| { let _ = app.emit("file-studio-progress", Progress { index, bytes, total }); });
        backend.end();
        let records = outcome.records.iter().map(Operation::from).collect();
        for record in outcome.records { engine.history.push(record); }
        Ok(TransferResult { records, skipped: outcome.skipped.len(), unstarted: outcome.unstarted, stopped_reason: outcome.stopped_reason })
    }).await.map_err(error)?
}
#[tauri::command]
fn cancel_operation(state: State<'_, Backend>) -> Result<bool> {
    let active = state.active_cancel.lock().map_err(error)?;
    if let Some(cancel) = active.as_ref() { cancel.cancel(); Ok(true) } else { Ok(false) }
}

#[tauri::command]
async fn operation_history(state: State<'_, Backend>) -> Result<Vec<Operation>> {
    let inner = state.inner.clone();
    tauri::async_runtime::spawn_blocking(move || Ok(inner.lock().map_err(error)?.history.records().iter().rev().map(Operation::from).collect())).await.map_err(error)?
}

#[derive(Serialize)] struct Clipboard { paths: Vec<String>, cut: bool, sequence: u32 }
#[tauri::command]
fn write_file_clipboard(window: tauri::Window, paths: Vec<String>, cut: bool, state: State<'_, Backend>) -> Result<()> {
    #[cfg(windows)] {
        let paths = paths.iter().map(|p| path(p)).collect::<Result<Vec<_>>>()?;
        if paths.is_empty() || paths.len() > core::operations::MAX_BATCH { return Err("选择数量超出操作范围".into()); }
        let mut stamps = HashMap::new();
        for p in &paths { let canonical = p.canonicalize().map_err(error)?; let stamp = Stamp::read(p).map_err(error)?; stamps.insert(canonical, stamp); }
        let hwnd = window.hwnd().map_err(error)?.0 as isize;
        core::platform::write_clipboard(hwnd, &paths, cut).map_err(error)?;
        let sequence = core::platform::clipboard_sequence();
        let (actual, actual_cut) = core::platform::read_clipboard(hwnd).map_err(error)?;
        if sequence != core::platform::clipboard_sequence() || actual_cut != cut || actual.len() != stamps.len() || actual.iter().any(|p| !p.canonicalize().ok().and_then(|p| stamps.get(&p)).is_some()) { return Err("剪贴板在写入后发生变化，请重试".into()); }
        *state.clipboard.lock().map_err(error)? = Some(ClipboardSnapshot { sequence, cut, stamps });
        Ok(())
    }
    #[cfg(not(windows))] { let _ = (window, paths, cut, state); Err("此平台未提供系统文件剪贴板".into()) }
}
#[tauri::command]
fn read_file_clipboard(window: tauri::Window) -> Result<Clipboard> {
    #[cfg(windows)] {
        let before = core::platform::clipboard_sequence();
        let (paths, cut) = core::platform::read_clipboard(window.hwnd().map_err(error)?.0 as isize).map_err(error)?;
        let sequence = core::platform::clipboard_sequence();
        if before != sequence { return Err("剪贴板已变化，请重试".into()); }
        Ok(Clipboard { paths: paths.iter().map(|p| text(p.as_os_str())).collect::<Result<Vec<_>>>()?, cut, sequence })
    }
    #[cfg(not(windows))] { let _ = window; Err("此平台未提供系统文件剪贴板".into()) }
}
#[tauri::command]
fn clear_cut_clipboard(window: tauri::Window, sequence: u32) -> Result<bool> {
    #[cfg(windows)] { core::platform::clear_clipboard_if_current(window.hwnd().map_err(error)?.0 as isize, sequence).map_err(error) }
    #[cfg(not(windows))] { let _ = (window, sequence); Ok(false) }
}

#[derive(Serialize)] #[serde(rename_all = "camelCase")]
struct PluginUnit { id: &'static str, phase: String, active: usize, initialization_count: u64, estimated_mib: u32, fault: Option<String> }
#[derive(Serialize)] struct PluginStatus { id: &'static str, name: &'static str, version: &'static str, enabled: bool, units: Vec<PluginUnit> }
fn plugin_statuses(runtime: &OfficialRuntime) -> Vec<PluginStatus> {
    runtime.runtime().reap();
    runtime.runtime().status().into_iter().map(|p| PluginStatus { id: p.id, name: p.name, version: p.version, enabled: p.enabled, units: p.units.into_iter().map(|u| PluginUnit { id: u.id, phase: format!("{:?}", u.phase), active: u.active, initialization_count: u.initialization_count, estimated_mib: u.estimated_mib, fault: u.fault }).collect() }).collect()
}
#[tauri::command]
async fn plugin_status(state: State<'_, Backend>) -> Result<Vec<PluginStatus>> {
    let backend = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || Ok(plugin_statuses(backend.plugin_runtime()?))).await.map_err(error)?
}
#[tauri::command]
async fn set_plugin_enabled(id: String, enabled: bool, state: State<'_, Backend>) -> Result<Vec<PluginStatus>> {
    let backend = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || { let runtime = backend.plugin_runtime()?; runtime.runtime().set_enabled(&id, enabled).map_err(error)?; Ok(plugin_statuses(runtime)) }).await.map_err(error)?
}
#[tauri::command]
fn ui_ready(state: State<'_, Backend>) { if let Ok(runtime) = state.plugin_runtime() { runtime.runtime().set_ui_ready(); } }

#[derive(Serialize)] #[serde(rename_all = "camelCase")]
struct ScanSummary { visited: usize, files: usize, directories: usize, skipped_links: usize, skipped_devices: usize, skipped_hidden: usize, errors: usize, depth_limited: usize, truncated: bool, cancelled: bool }
impl From<core::scan::Summary> for ScanSummary {
    fn from(s: core::scan::Summary) -> Self { Self { visited: s.visited, files: s.files, directories: s.directories, skipped_links: s.skipped_links, skipped_devices: s.skipped_devices, skipped_hidden: s.skipped_hidden, errors: s.errors, depth_limited: s.depth_limited, truncated: s.truncated, cancelled: s.cancelled } }
}
#[derive(Serialize)] struct Omission { path: String, reason: String }
fn omissions(rows: Vec<core::scan::Omission>) -> Vec<Omission> { rows.into_iter().map(|o| Omission { path: o.path.to_string_lossy().into_owned(), reason: o.reason }).collect() }
#[derive(Serialize)] #[serde(rename_all = "camelCase")]
struct SizeRow { path: String, logical_bytes: u64, files: u64 }
impl From<core::plugins::official::SizeRow> for SizeRow {
    fn from(s: core::plugins::official::SizeRow) -> Self { Self { path: s.path.to_string_lossy().into_owned(), logical_bytes: s.logical_bytes, files: s.files } }
}
#[derive(Serialize)] #[serde(rename_all = "camelCase")]
struct StorageReport { logical_bytes: u64, other_group_bytes: u64, groups: Vec<SizeRow>, largest: Vec<SizeRow>, scan: ScanSummary, omissions: Vec<Omission> }
#[tauri::command]
async fn plugin_storage(directory: String, hidden: bool, state: State<'_, Backend>) -> Result<StorageReport> {
    let backend = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || backend.plugin_work(|runtime, cancel| {
        let r = runtime.storage(&path(&directory)?, core::scan::Limits { include_hidden: hidden, ..Default::default() }, cancel).map_err(error)?;
        Ok(StorageReport { logical_bytes: r.logical_bytes, other_group_bytes: r.other_group_bytes, groups: r.groups.into_iter().map(SizeRow::from).collect(), largest: r.largest.into_iter().map(SizeRow::from).collect(), scan: r.scan.into(), omissions: omissions(r.omissions) })
    })).await.map_err(error)?
}
#[derive(Serialize)] struct SearchReport { rows: Vec<Entry>, matches: usize, scan: ScanSummary, omissions: Vec<Omission> }
#[tauri::command]
async fn plugin_search(directory: String, query: String, glob: bool, hidden: bool, state: State<'_, Backend>) -> Result<SearchReport> {
    let backend = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || backend.plugin_work(|runtime, cancel| {
        let r = runtime.search(&path(&directory)?, &query, glob, core::scan::Limits { include_hidden: hidden, ..Default::default() }, 2000, cancel).map_err(error)?;
        Ok(SearchReport { rows: r.rows.into_iter().map(Entry::try_from).collect::<Result<Vec<_>>>()?, matches: r.matches, scan: r.scan.into(), omissions: omissions(r.omissions) })
    })).await.map_err(error)?
}
#[derive(Serialize)] #[serde(rename_all = "camelCase")]
struct CompareRow { relative: String, difference: String, left_size: Option<u64>, right_size: Option<u64> }
#[derive(Serialize)] #[serde(rename_all = "camelCase")]
struct CompareReport { rows: Vec<CompareRow>, total: usize, left_scan: ScanSummary, right_scan: ScanSummary, omissions: Vec<Omission> }
#[tauri::command]
async fn plugin_compare(left: String, right: String, verify: bool, state: State<'_, Backend>) -> Result<CompareReport> {
    let backend = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || backend.plugin_work(|runtime, cancel| {
        let r = runtime.compare(&path(&left)?, &path(&right)?, verify, cancel).map_err(error)?;
        let total = r.rows.len();
        let rows = r.rows.into_iter().take(2000).map(|row| CompareRow { relative: row.relative.to_string_lossy().into_owned(), difference: format!("{:?}", row.difference), left_size: row.left.and_then(|e| e.size), right_size: row.right.and_then(|e| e.size) }).collect();
        Ok(CompareReport { rows, total, left_scan: r.left_scan.into(), right_scan: r.right_scan.into(), omissions: omissions(r.omissions) })
    })).await.map_err(error)?
}
#[derive(Serialize)] struct ShelfRef { id: u64, path: String, available: bool }
fn shelf_refs(rows: Vec<core::plugins::official::ShelfRef>) -> Result<Vec<ShelfRef>> {
    rows.into_iter().map(|r| Ok(ShelfRef { id: r.id, path: text(r.path.as_os_str())?, available: r.available })).collect()
}
#[tauri::command]
async fn plugin_shelf_list(state: State<'_, Backend>) -> Result<Vec<ShelfRef>> {
    let backend = state.inner().clone(); tauri::async_runtime::spawn_blocking(move || backend.plugin_work(|runtime, cancel| shelf_refs(runtime.shelf_list(cancel).map_err(error)?))).await.map_err(error)?
}
#[tauri::command]
async fn plugin_shelf_add(paths: Vec<String>, state: State<'_, Backend>) -> Result<Vec<ShelfRef>> {
    let backend = state.inner().clone(); tauri::async_runtime::spawn_blocking(move || backend.plugin_work(|runtime, cancel| {
        let paths = paths.iter().map(|p| path(p)).collect::<Result<Vec<_>>>()?;
        shelf_refs(runtime.shelf_add(&paths, cancel).map_err(error)?)
    })).await.map_err(error)?
}
#[tauri::command]
async fn plugin_shelf_remove(ids: Vec<u64>, state: State<'_, Backend>) -> Result<usize> {
    let backend = state.inner().clone(); tauri::async_runtime::spawn_blocking(move || backend.plugin_work(|runtime, cancel| runtime.shelf_remove(&ids, cancel).map_err(error))).await.map_err(error)?
}
#[derive(Deserialize)] struct RenameRequest { path: String, name: String }
#[tauri::command]
async fn plugin_batch_preview(requests: Vec<RenameRequest>, state: State<'_, Backend>) -> Result<TransferPreview> {
    let backend = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut engine = backend.inner.lock().map_err(error)?; engine.rename_batch = None;
        let requests = requests.into_iter().map(|r| Ok((path(&r.path)?, std::ffi::OsString::from(r.name)))).collect::<Result<Vec<_>>>()?;
        let batch = backend.plugin_work(|runtime, cancel| runtime.batch_preview(&requests, cancel).map_err(error))?;
        let items = batch.preview().map(|p| Ok(Preview { source: text(p.source.as_os_str())?, destination: text(p.destination.as_os_str())?, existing: p.existing, skipped: p.skipped })).collect::<Result<Vec<_>>>()?;
        engine.generation = engine.generation.wrapping_add(1); let token = engine.generation; engine.rename_batch = Some((token, batch));
        Ok(TransferPreview { token, items })
    }).await.map_err(error)?
}
#[tauri::command]
async fn plugin_batch_execute(token: u64, state: State<'_, Backend>) -> Result<TransferResult> {
    let backend = state.inner().clone(); tauri::async_runtime::spawn_blocking(move || {
        let mut engine = backend.inner.lock().map_err(error)?;
        let (current, batch) = engine.rename_batch.take().ok_or("批量重命名预检已失效")?;
        if token != current { return Err("批量重命名预检已失效".into()); }
        let outcome = backend.plugin_work(|runtime, cancel| runtime.batch_execute(batch, &backend.journal, cancel).map_err(error))?;
        let records = outcome.records.iter().map(Operation::from).collect(); for record in outcome.records { engine.history.push(record); }
        Ok(TransferResult { records, skipped: outcome.skipped.len(), unstarted: outcome.unstarted, stopped_reason: outcome.stopped_reason })
    }).await.map_err(error)?
}

fn main() {
    if let Some(path)=std::env::var_os("FILESTUDIO_UI_STARTUP_LOG").map(PathBuf::from).filter(|p|p.is_absolute()){
        let _=std::fs::write(&path,"main entered\n");
        let previous=std::panic::take_hook();
        std::panic::set_hook(Box::new(move|info|{
            use std::io::Write;
            if let Ok(mut f)=std::fs::OpenOptions::new().append(true).open(&path){let _=writeln!(f,"{info}");}
            previous(info);
        }));
    }
    tauri::Builder::default().setup(|app| {
        let local = if let Some(dir) = std::env::var_os("FILESTUDIO_UI_DATA_DIR") {
            let dir = PathBuf::from(dir);
            if !dir.is_absolute() { return Err(std::io::Error::other("FILESTUDIO_UI_DATA_DIR must be absolute").into()); }
            dir
        } else { app.path().app_local_data_dir()? };
        let journal = Journal::new(local.join("journal"));
        let plugins = OfficialRuntime::open(Some(local.join("plugins.cfg"))).map_err(error);
        let mut engine = Engine { history: History::default(), pending: 0, unreadable: 0, stamps: HashMap::new(), generation: 0, transfer: None, rename_batch: None };
        match journal.load() {
            Ok(recovery) => { engine.pending = recovery.pending.len(); engine.unreadable = recovery.unreadable; engine.history.import_inspection_records(recovery.records); }
            Err(_) => engine.unreadable = 1,
        }
        app.manage(Backend { inner: Arc::new(Mutex::new(engine)), journal, active_cancel: Arc::new(Mutex::new(None)), plugins, clipboard: Arc::new(Mutex::new(None)) });
        Ok(())
    }).invoke_handler(tauri::generate_handler![bootstrap, list_directory, resolve_location, open_entry, prepare_selection, mutate, prepare_transfer, execute_transfer, cancel_operation, operation_history, write_file_clipboard, read_file_clipboard, clear_cut_clipboard, plugin_status, set_plugin_enabled, ui_ready, plugin_storage, plugin_search, plugin_compare, plugin_shelf_list, plugin_shelf_add, plugin_shelf_remove, plugin_batch_preview, plugin_batch_execute])
        .run(tauri::generate_context!()).expect("File Studio UI could not start");
}
