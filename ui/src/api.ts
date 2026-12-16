import { invoke } from '@tauri-apps/api/core';

export type Entry = { path: string; name: string; kind: 'directory' | 'file' | 'link' | 'other'; size: number | null; modified: number | null; hidden: boolean; readonly: boolean };
export type Location = { label: string; path: string };
export type Volume = { root: string; free: number | null; total: number | null };
export type Bootstrap = { locations: Location[]; volumes: Volume[]; recovery: number; unreadable: number; initialDirectory?: string | null };
export type Listing = { entries: Entry[]; path: string; parent: string | null; crumbs: string[]; omissions: string[]; omitted: number };
export type Sort = 'name' | 'size' | 'modified' | 'kind';
export type Mutation = { action: 'mkdir' | 'touch' | 'rename' | 'copy' | 'move' | 'recycle' | 'undo' | 'redo'; paths: string[]; directory?: string; name?: string; selectionToken?: number };
export type Operation = { action: string; source: string; target: string | null; success: boolean; error: string | null; warning: string | null; modified: number | null; reversible: boolean };
export type FileClipboard = { paths: string[]; cut: boolean; sequence: number };
export type TransferPreview = { token: number; items: { source: string; destination: string; existing: boolean; skipped: boolean }[] };
export type TransferResult = { records: Operation[]; skipped: number; unstarted: number; stoppedReason: string | null };
export type Progress = { index: number; bytes: number; total: number };
export type PluginId = 'official.storage' | 'official.search' | 'official.compare' | 'official.shelf' | 'official.batch';
export type PluginStatus = { id: PluginId; name: string; version: string; enabled: boolean; units: { id: string; phase: string; active: number; initializationCount: number; estimatedMib: number; fault: string | null }[] };
export type ScanSummary = { visited: number; files: number; directories: number; skippedLinks: number; skippedDevices: number; skippedHidden: number; errors: number; depthLimited: number; truncated: boolean; cancelled: boolean };
export type Omission = { path: string; reason: string };
export type SizeRow = { path: string; logicalBytes: number; files: number };
export type StorageReport = { logicalBytes: number; otherGroupBytes: number; groups: SizeRow[]; largest: SizeRow[]; scan: ScanSummary; omissions: Omission[] };
export type SearchReport = { rows: Entry[]; matches: number; scan: ScanSummary; omissions: Omission[] };
export type CompareRow = { relative: string; difference: string; leftSize: number | null; rightSize: number | null };
export type CompareReport = { rows: CompareRow[]; total: number; leftScan: ScanSummary; rightScan: ScanSummary; omissions: Omission[] };
export type ShelfRef = { id: number; path: string; available: boolean };

export const api = {
  bootstrap: () => invoke<Bootstrap>('bootstrap'),
  list: (directory: string, sort: Sort, descending: boolean, filter: string, hidden: boolean) => invoke<Listing>('list_directory', { directory, sort, descending, filter, hidden }),
  resolve: (input: string, base: string | null) => invoke<{ directory: string; selected: string | null }>('resolve_location', { input, base }),
  open: (entry: string) => invoke<void>('open_entry', { entry }),
  prepare: (paths: string[]) => invoke<number>('prepare_selection', { paths }),
  mutate: (mutation: Mutation) => invoke<Operation[]>('mutate', { mutation }),
  history: () => invoke<Operation[]>('operation_history'),
  writeClipboard: (paths: string[], cut: boolean) => invoke<void>('write_file_clipboard', { paths, cut }),
  readClipboard: () => invoke<FileClipboard>('read_file_clipboard'),
  clearClipboard: (sequence: number) => invoke<boolean>('clear_cut_clipboard', { sequence }),
  prepareTransfer: (paths: string[], directory: string, cut: boolean, collision: 'reject' | 'keepBoth' | 'skip', clipboardSequence?: number) => invoke<TransferPreview>('prepare_transfer', { paths, directory, cut, collision, clipboardSequence }),
  executeTransfer: (token: number) => invoke<TransferResult>('execute_transfer', { token }),
  cancel: () => invoke<boolean>('cancel_operation'),
  uiReady: () => invoke<void>('ui_ready'),
  pluginStatus: () => invoke<PluginStatus[]>('plugin_status'),
  setPluginEnabled: (id: PluginId, enabled: boolean) => invoke<PluginStatus[]>('set_plugin_enabled', { id, enabled }),
  storage: (directory: string, hidden: boolean) => invoke<StorageReport>('plugin_storage', { directory, hidden }),
  search: (directory: string, query: string, glob: boolean, hidden: boolean) => invoke<SearchReport>('plugin_search', { directory, query, glob, hidden }),
  compare: (left: string, right: string, verify: boolean) => invoke<CompareReport>('plugin_compare', { left, right, verify }),
  shelfList: () => invoke<ShelfRef[]>('plugin_shelf_list'),
  shelfAdd: (paths: string[]) => invoke<ShelfRef[]>('plugin_shelf_add', { paths }),
  shelfRemove: (ids: number[]) => invoke<number>('plugin_shelf_remove', { ids }),
  batchPreview: (requests: { path: string; name: string }[]) => invoke<TransferPreview>('plugin_batch_preview', { requests }),
  batchExecute: (token: number) => invoke<TransferResult>('plugin_batch_execute', { token }),
};

export const locationNames: Record<string, string> = { Home: '用户文件夹', Desktop: '桌面', Downloads: '下载', Documents: '文档', Pictures: '图片', Music: '音乐', Videos: '视频' };
export function displayPath(path: string) {
  if (path.startsWith('\\\\?\\UNC\\')) return '\\\\' + path.slice(8);
  if (path.startsWith('\\\\?\\')) return path.slice(4);
  return path;
}
export function nameOf(path: string | null) {
  if (!path) return '主页';
  const display = displayPath(path);
  const name = display.replace(/[\\/]+$/, '').split(/[\\/]/).pop();
  return name || display;
}
export function formatSize(size: number | null) {
  if (size === null) return '—';
  if (size === 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
  const unit = Math.min(Math.floor(Math.log(size) / Math.log(1024)), units.length - 1);
  return `${(size / 1024 ** unit).toLocaleString('zh-CN', { maximumFractionDigits: unit === 0 ? 0 : 1 })} ${units[unit]}`;
}
const dateFormat = new Intl.DateTimeFormat('zh-CN', { year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hour12: false });
export const formatDate = (time: number | null) => time === null ? '—' : dateFormat.format(new Date(time));
export function typeOf(entry: Entry) {
  if (entry.kind === 'directory') return '文件夹';
  if (entry.kind === 'link') return '链接 / 重解析点';
  if (entry.kind === 'other') return '其他';
  const ext = entry.name.includes('.') ? entry.name.split('.').pop()?.toUpperCase() : '';
  return ext ? `${ext} 文件` : '文件';
}
export const errorText = (e: unknown) => typeof e === 'string' ? e : e instanceof Error ? e.message : String(e);
