import { useCallback, useEffect, useMemo, useRef, useState, type MouseEvent } from 'react';
import { FluentProvider, webLightTheme, webDarkTheme, teamsHighContrastTheme, Button, Input, Dialog, DialogSurface, DialogBody, DialogTitle, DialogContent, DialogActions, Field, RadioGroup, Radio, Select, Switch, Spinner, ProgressBar, MessageBar, MessageBarBody, MessageBarTitle, Tooltip, Divider } from '@fluentui/react-components';
import { AddRegular, HomeRegular, FolderRegular, StarRegular, HardDriveRegular, SettingsRegular, HistoryRegular, SearchRegular, DismissRegular, PanelRightRegular, OpenRegular, CopyRegular, CutRegular, DeleteRegular, RenameRegular, ClipboardPasteRegular, ArrowUndoRegular, ArrowRedoRegular, ArrowClockwiseRegular, CheckmarkRegular, InfoRegular, SplitHorizontalRegular, DocumentAddRegular, FolderAddRegular, ChevronRightRegular, PlugConnectedRegular } from '@fluentui/react-icons';
import { listen } from '@tauri-apps/api/event';
import BrowserPane, { LocationIcon, type Action, type Content } from './BrowserPane';
import { FileIcon, type Density } from './ExplorerView';
import { PluginCenter, PluginIcon, PluginToolDialog } from './PluginTools';
import type { PluginId, PluginStatus } from './api';
import { api, displayPath, errorText, formatDate, formatSize, locationNames, nameOf, typeOf, type Bootstrap, type Entry, type FileClipboard, type Mutation, type Operation, type Progress, type TransferPreview } from './api';
import { activeTab, changeDirectory, makePane, makeTab, type PaneData, type TabData } from './model';

type ThemeName = 'system' | 'light' | 'dark' | 'contrast';
type Preferences = { theme: ThemeName; density: Density; shape: 'explorer' | 'studio'; favorites: string[] };
type Target = { pane: number; tab: number; path: string | null; selection: string[] };
type Prompt = { kind: 'name'; action: 'mkdir' | 'touch' | 'rename'; title: string; target: Target; name: string; token?: number }
  | { kind: 'delete'; target: Target; token: number }
  | { kind: 'transfer'; target: Target; paths: string[]; cut: boolean; preview: TransferPreview; clipboard?: FileClipboard; policy: 'skip' | 'keepBoth' }
  | { kind: 'undo'; target: Target; action: 'undo' | 'redo' };
type Notice = { intent: 'success' | 'warning' | 'error' | 'info'; title: string; detail?: string };
const defaultPreferences: Preferences = { theme: 'system', density: 'standard', shape: 'explorer', favorites: [] };
function readPreferences(): Preferences { try { return { ...defaultPreferences, ...JSON.parse(localStorage.getItem('filestudio-ui-preferences') ?? '{}') }; } catch { return defaultPreferences; } }
const actionNames: Record<string, string> = { CreateFile: '新建文件', CreateDir: '新建文件夹', Copy: '复制', Move: '移动 / 重命名', Recycle: '移到回收站', Undo: '撤销', UndoCopy: '撤销复制' };
const commandNames: { label: string; keys?: string; action: Action | 'refresh' | 'settings' | 'history' | 'newTab'; icon: React.ReactElement }[] = [
  { label: '新建文件夹', action: 'newFolder', keys: 'Ctrl+Shift+N', icon: <FolderAddRegular/> }, { label: '新建空文件', action: 'newFile', icon: <DocumentAddRegular/> },
  { label: '复制', action: 'copy', keys: 'Ctrl+C', icon: <CopyRegular/> }, { label: '剪切', action: 'cut', keys: 'Ctrl+X', icon: <CutRegular/> }, { label: '粘贴', action: 'paste', keys: 'Ctrl+V', icon: <ClipboardPasteRegular/> },
  { label: '重命名', action: 'rename', keys: 'F2', icon: <RenameRegular/> }, { label: '移到回收站', action: 'recycle', keys: 'Delete', icon: <DeleteRegular/> },
  { label: '刷新', action: 'refresh', keys: 'F5', icon: <ArrowClockwiseRegular/> }, { label: '新建标签页', action: 'newTab', keys: 'Ctrl+T', icon: <AddRegular/> },
  { label: '双窗格', action: 'split', icon: <SplitHorizontalRegular/> }, { label: '详细信息', action: 'details', icon: <PanelRightRegular/> },
  { label: '撤销', action: 'undo', keys: 'Ctrl+Z', icon: <ArrowUndoRegular/> }, { label: '重做', action: 'redo', keys: 'Ctrl+Y', icon: <ArrowRedoRegular/> },
  { label: '任务与历史', action: 'history', icon: <HistoryRegular/> }, { label: '设置', action: 'settings', icon: <SettingsRegular/> },
];

function TopIcon({ label, icon, onClick, active }: { label: string; icon: React.ReactElement; onClick: () => void; active?: boolean }) { return <Tooltip content={label} relationship="label"><Button appearance={active ? 'secondary' : 'subtle'} icon={icon} aria-label={label} onClick={onClick}/></Tooltip>; }

export default function App() {
  const [preferences, setPreferences] = useState<Preferences>(readPreferences);
  const [systemDark, setSystemDark] = useState(() => window.matchMedia('(prefers-color-scheme: dark)').matches);
  const [systemContrast, setSystemContrast] = useState(() => window.matchMedia('(forced-colors: active)').matches);
  const [panes, setPanes] = useState<PaneData[]>(() => [makePane()]);
  const [activePaneId, setActivePaneId] = useState(panes[0].id);
  const pane = panes.find(p => p.id === activePaneId) ?? panes[0];
  const tab = activeTab(pane);
  const [bootstrap, setBootstrap] = useState<Bootstrap | null>(null);
  const [bootError, setBootError] = useState<string | null>(null);
  const [contents, setContents] = useState<Record<number, Content>>({});
  const [refresh, setRefresh] = useState(0);
  const [addressFocus, setAddressFocus] = useState(0);
  const [searchFocus, setSearchFocus] = useState(0);
  const [details, setDetails] = useState(false);
  const [settings, setSettings] = useState(false);
  const [settingPage, setSettingPage] = useState<'appearance' | 'plugins'>('appearance');
  const [plugins, setPlugins] = useState<PluginStatus[]>([]);
  const [pluginError, setPluginError] = useState<string | null>(null);
  const [pluginTool, setPluginTool] = useState<{ id: PluginId; title: string; path: string | null; otherPath: string | null; selection: string[] } | null>(null);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [history, setHistory] = useState<Operation[]>([]);
  const [historyError, setHistoryError] = useState<string | null>(null);
  const [palette, setPalette] = useState(false);
  const [query, setQuery] = useState('');
  const [prompt, setPrompt] = useState<Prompt | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const busyRef = useRef(false);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [context, setContext] = useState<{ x: number; y: number; target: Target } | null>(null);
  const [sidebar, setSidebar] = useState(true);
  const navRequests = useRef(new Map<number, number>());
  const dark = preferences.theme === 'dark' || (preferences.theme === 'system' && systemDark);
  const contrast = preferences.theme === 'contrast' || (preferences.theme === 'system' && systemContrast);
  const currentContents = contents[pane.id]?.path === tab.path ? contents[pane.id] : undefined;
  const currentEntries = currentContents?.entries ?? [];
  const selectedEntry = tab.selection.length === 1 ? currentEntries.find(e => e.path === tab.selection[0]) : undefined;

  const loadBootstrap = useCallback(() => {
    setBootError(null);
    api.bootstrap().then(result => {
      setBootstrap(result);
      if (result.initialDirectory) setPanes(current => current.map((p, index) => index === 0 ? { ...p, tabs: p.tabs.map(t => t.id === p.active ? changeDirectory(t, result.initialDirectory!) : t) } : p));
    }, error => setBootError(errorText(error)));
  }, []);
  useEffect(loadBootstrap, [loadBootstrap]);
  const loadPlugins = useCallback(() => { setPluginError(null); api.pluginStatus().then(setPlugins, e => setPluginError(errorText(e))); }, []);
  useEffect(() => { if (bootstrap) api.uiReady().then(loadPlugins, e => setPluginError(errorText(e))); }, [bootstrap, loadPlugins]);
  async function togglePlugin(id: PluginId, enabled: boolean) { setPluginError(null); try { setPlugins(await api.setPluginEnabled(id, enabled)); } catch (e) { setPluginError(errorText(e)); } }
  useEffect(() => {
    const mq = window.matchMedia('(prefers-color-scheme: dark)'); const cq = window.matchMedia('(forced-colors: active)');
    const update = () => { setSystemDark(mq.matches); setSystemContrast(cq.matches); };
    mq.addEventListener('change', update); cq.addEventListener('change', update);
    return () => { mq.removeEventListener('change', update); cq.removeEventListener('change', update); };
  }, []);
  useEffect(() => { try { localStorage.setItem('filestudio-ui-preferences', JSON.stringify(preferences)); } catch { /* Settings still work for this session. */ } }, [preferences]);
  useEffect(() => {
    const listener = listen<Progress>('file-studio-progress', event => setProgress(event.payload));
    listener.catch(() => {}); return () => { listener.then(unlisten => unlisten()).catch(() => {}); };
  }, []);
  const onData = useCallback((id: number, content: Content) => setContents(current => ({ ...current, [id]: content })), []);
  function patchTab(paneId: number, tabId: number, patch: Partial<TabData> | ((tab: TabData) => TabData)) {
    setPanes(current => current.map(p => p.id !== paneId ? p : { ...p, tabs: p.tabs.map(t => t.id !== tabId ? t : typeof patch === 'function' ? patch(t) : { ...t, ...patch }) }));
  }
  function target(p: PaneData = pane, selection?: string[]): Target { const t = activeTab(p); return { pane: p.id, tab: t.id, path: t.path, selection: [...(selection ?? t.selection)] }; }
  function invalidateNavigation(tabId: number) { navRequests.current.set(tabId, (navRequests.current.get(tabId) ?? 0) + 1); return navRequests.current.get(tabId)!; }
  async function navigate(p: PaneData, value: string | null, resolve = false) {
    const t = activeTab(p), request = invalidateNavigation(t.id);
    try {
      const result = value !== null && resolve ? await api.resolve(value, t.path) : { directory: value, selected: null };
      if (navRequests.current.get(t.id) !== request) return;
      patchTab(p.id, t.id, old => changeDirectory(old, result.directory, 'navigate', result.selected));
    } catch (e) { if (navRequests.current.get(t.id) === request) setNotice({ intent: 'error', title: '无法打开路径', detail: errorText(e) }); }
  }
  function historyNav(p: PaneData, direction: 'back' | 'forward') {
    const t = activeTab(p); const list = direction === 'back' ? t.back : t.forward;
    invalidateNavigation(t.id); if (list.length) patchTab(p.id, t.id, old => changeDirectory(old, list.at(-1)!, direction));
  }
  function newTab(p: PaneData = pane, path: string | null = activeTab(p).path) {
    if (p.tabs.length >= 64) return setNotice({ intent: 'warning', title: '已达到标签页数量上限' });
    const created = makeTab(path); setPanes(current => current.map(v => v.id === p.id ? { ...v, tabs: [...v.tabs, created], active: created.id } : v));
  }
  function closeTab(p: PaneData, id: number) {
    if (p.tabs.length === 1) { patchTab(p.id, id, t => changeDirectory(t, null)); return; }
    invalidateNavigation(id); setPanes(current => current.map(v => { if (v.id !== p.id) return v; const i = v.tabs.findIndex(t => t.id === id); if (i < 0) return v; const tabs = v.tabs.filter(t => t.id !== id); return { ...v, tabs, active: id === v.active ? tabs[Math.min(i, tabs.length - 1)].id : v.active, closed: [...v.closed, v.tabs[i]].slice(-16) }; }));
  }
  function restoreTab(p: PaneData) { if (!p.closed.length) return; const last = p.closed.at(-1)!; setPanes(current => current.map(v => v.id === p.id ? { ...v, tabs: [...v.tabs, last], active: last.id, closed: v.closed.slice(0, -1) } : v)); }
  function closePane(p: PaneData) { const remaining = panes.filter(v => v.id !== p.id); if (!remaining.length) return; setPanes(remaining); setActivePaneId(remaining[0].id); setContents(current => { const next = { ...current }; delete next[p.id]; return next; }); }
  function split(p: PaneData) { if (panes.length === 2) { closePane(panes.find(v => v.id !== p.id)!); return; } const other = makePane(activeTab(p).path); setPanes(current => [...current, other]); }
  function refreshNow() { setRefresh(v => v + 1); }
  function showError(title: string, e: unknown) { setNotice({ intent: 'error', title, detail: errorText(e) }); }
  async function openEntry(p: PaneData, entry: Entry) { if (entry.kind === 'directory') { await navigate(p, entry.path); } else { try { await api.open(entry.path); } catch (e) { showError('无法打开文件', e); } } }
  async function work<T>(label: string, fn: () => Promise<T>): Promise<T | undefined> {
    if (busyRef.current) return;
    busyRef.current = true; setBusy(label); setProgress(null);
    try { return await fn(); }
    catch (e) { showError(label + '失败', e); return undefined; }
    finally { setBusy(null); setProgress(null); busyRef.current = false; }
  }
  function showResult(label: string, records: Operation[], expected = records.length, skipped = 0, unstarted = 0, stoppedReason?: string | null) {
    const ok = records.filter(r => r.success).length, failed = records.filter(r => !r.success).length, incomplete = Math.max(unstarted, expected - records.length - skipped), warning = records.find(r => r.warning)?.warning;
    const detail = [failed ? `${failed} 项失败：${records.find(r => !r.success)?.error}` : '', skipped ? `${skipped} 项跳过` : '', incomplete ? `${incomplete} 项未执行` : '', stoppedReason ?? '', warning ?? ''].filter(Boolean).join('；');
    setNotice({ intent: failed === 0 && !skipped && !incomplete && !warning ? 'success' : ok > 0 || skipped > 0 ? 'warning' : 'error', title: `${label}：${ok} 项完成`, detail });
    refreshNow(); if (historyOpen) loadHistory();
  }
  async function runMutation(label: string, mutation: Mutation, t: Target) {
    await work(label, async () => {
      const records = await api.mutate(mutation);
      showResult(label, records, Math.max(1, mutation.paths.length));
      const results = records.filter(r => r.success && r.target).map(r => r.target!);
      if (mutation.action === 'mkdir' || mutation.action === 'touch' || mutation.action === 'rename') patchTab(t.pane, t.tab, old => old.path === t.path && results.length ? { ...old, selection: results } : old);
      if (mutation.action === 'recycle') { const removed = new Set(records.filter(r => r.success).map(r => displayPath(r.source).toLowerCase())); patchTab(t.pane, t.tab, old => ({ ...old, selection: old.selection.filter(p => !removed.has(displayPath(p).toLowerCase())) })); }
    });
  }
  async function prepareTransfer(t: Target, paths: string[], cut: boolean, clipboard?: FileClipboard, policy: 'skip' | 'keepBoth' = 'skip') {
    if (!t.path) return;
    const preview = await work('检查传输目标', () => api.prepareTransfer(paths, t.path!, cut, policy, clipboard?.sequence));
    if (preview) setPrompt({ kind: 'transfer', target: t, paths, cut, clipboard, preview, policy });
  }
  async function paste(t: Target) { if (!t.path) return; const clipboard = await work('读取剪贴板', () => api.readClipboard()); if (clipboard?.paths.length) await prepareTransfer(t, clipboard.paths, clipboard.cut, clipboard); else if (clipboard) setNotice({ intent: 'info', title: '剪贴板中没有文件' }); }
  async function executeTransfer(p: Extract<Prompt, { kind: 'transfer' }>) {
    setPrompt(null); await work(p.cut ? '移动' : '复制', async () => {
      const result = await api.executeTransfer(p.preview.token);
      showResult(p.cut ? '移动' : '复制', result.records, p.preview.items.length, result.skipped, result.unstarted, result.stoppedReason);
      const destination = result.records.filter(r => r.success && r.target).map(r => r.target!);
      patchTab(p.target.pane, p.target.tab, old => old.path === p.target.path ? { ...old, selection: destination } : old);
      if (p.cut && p.clipboard && result.records.every(r => r.success) && !result.skipped && !result.unstarted && result.records.length === p.preview.items.length) {
        try { await api.clearClipboard(p.clipboard.sequence); } catch (e) { setNotice({ intent: 'warning', title: '文件已移动，未能清空原剪贴板', detail: errorText(e) }); }
      }
    });
  }
  function resolveSelection(t: Target) { const selected = new Set(t.selection); return contents[t.pane]?.path === t.path && !contents[t.pane].loading ? contents[t.pane].entries.filter(e => selected.has(e.path)) : []; }
  function visibleSelection(t: Target) { if (resolveSelection(t).length === t.selection.length) return true; setNotice({ intent: 'warning', title: '部分选中对象当前不可见', detail: '请清除筛选或重新选择，确认实际操作范围。' }); return false; }
  function openPlugin(id: PluginId) { const plugin = plugins.find(v => v.id === id && v.enabled); if (!plugin || busyRef.current) return; const t = target(); if ((id === 'official.batch' || id === 'official.shelf') && !visibleSelection(t)) { setSettings(false); return; } setSettings(false); setPalette(false); setPluginTool({ id, title: plugin.name, path: t.path, otherPath: panes.find(p => p.id !== pane.id) ? activeTab(panes.find(p => p.id !== pane.id)!).path : null, selection: t.selection }); }
  async function action(kind: Action, p: PaneData = pane, override?: string[]) {
    setContext(null); const t = target(p, override); const selected = t.selection; const selectedCount = selected.length;
    if (kind === 'details') { setDetails(v => !v); return; }
    if (kind === 'split') { split(p); return; }
    if (kind === 'pin' && t.path) { setPreferences(old => ({ ...old, favorites: old.favorites.includes(t.path!) ? old.favorites.filter(v => v !== t.path) : [...old.favorites, t.path!].slice(0, 128) })); return; }
    if (kind === 'restoreSelection') { const visible = new Set((contents[p.id]?.entries ?? []).map(e => e.path)); patchTab(p.id, t.tab, old => ({ ...old, selection: old.previousSelection.filter(v => visible.has(v)) })); return; }
    if (kind === 'openSelection') { if (selectedCount === 1) { const entry = resolveSelection(t)[0]; if (entry) await openEntry(p, entry); else showError('无法打开', '选中项当前不可见'); } return; }
    if (kind === 'copyPath') { try { await navigator.clipboard.writeText((selectedCount ? selected : t.path ? [t.path] : []).map(displayPath).join('\r\n')); setNotice({ intent: 'success', title: '已复制路径' }); } catch (e) { showError('复制路径失败', e); } return; }
    if (busyRef.current) return;
    if (kind === 'newFolder' || kind === 'newFile') { if (t.path) setPrompt({ kind: 'name', action: kind === 'newFolder' ? 'mkdir' : 'touch', title: kind === 'newFolder' ? '新建文件夹' : '新建空文件', name: kind === 'newFolder' ? '新建文件夹' : '新建文件.txt', target: t }); return; }
    if (kind === 'paste') { await paste(t); return; }
    if (kind === 'undo' || kind === 'redo') { setPrompt({ kind: 'undo', action: kind, target: t }); return; }
    if (!selectedCount) return;
    if (!visibleSelection(t)) return;
    if (kind === 'copy' || kind === 'cut') { await work(kind === 'copy' ? '复制到剪贴板' : '剪切到剪贴板', async () => { await api.writeClipboard(selected, kind === 'cut'); setNotice({ intent: 'success', title: `已${kind === 'copy' ? '复制' : '剪切'} ${selectedCount} 项，可粘贴到目标文件夹` }); }); return; }
    if (kind === 'rename' || kind === 'recycle') {
      if (kind === 'rename' && selectedCount !== 1) return;
      const token = await work('检查选择对象', () => api.prepare(selected));
      if (token === undefined) return;
      if (kind === 'rename') setPrompt({ kind: 'name', action: 'rename', title: '重命名', target: t, token, name: nameOf(selected[0]) });
      else setPrompt({ kind: 'delete', target: t, token });
    }
  }
  async function confirmPrompt() {
    const p = prompt; if (!p || busyRef.current) return;
    if (p.kind === 'transfer') return executeTransfer(p);
    setPrompt(null);
    if (p.kind === 'name') await runMutation(p.title, { action: p.action, paths: p.action === 'rename' ? p.target.selection : [], directory: p.target.path ?? undefined, name: p.name, selectionToken: p.token }, p.target);
    else if (p.kind === 'delete') await runMutation('移到回收站', { action: 'recycle', paths: p.target.selection, selectionToken: p.token }, p.target);
    else await runMutation(p.action === 'undo' ? '撤销' : '重做', { action: p.action, paths: [] }, p.target);
  }
  function loadHistory() { setHistoryError(null); api.history().then(setHistory, e => setHistoryError(errorText(e))); }
  function openHistory() { setHistoryOpen(true); if (!busy) loadHistory(); }
  function openSettings() { setSettings(true); setSettingPage('appearance'); loadPlugins(); }
  function command(actionName: typeof commandNames[number]['action']) { setPalette(false); if (actionName === 'refresh') refreshNow(); else if (actionName === 'settings') openSettings(); else if (actionName === 'history') openHistory(); else if (actionName === 'newTab') newTab(); else void action(actionName); }
  function showContext(p: PaneData, entry: Entry, event: MouseEvent) { const t = activeTab(p); const selection = t.selection.includes(entry.path) ? t.selection : [entry.path]; setActivePaneId(p.id); patchTab(p.id, t.id, { selection, previousSelection: t.selection }); setContext({ x: Math.min(event.clientX, innerWidth - 215), y: Math.min(event.clientY, innerHeight - 310), target: target(p, selection) }); }
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      const ctrl = e.ctrlKey || e.metaKey, k = e.key.toLowerCase();
      if (e.key === 'Escape' && context) { setContext(null); e.preventDefault(); return; }
      if (prompt || settings || historyOpen || palette || pluginTool) return;
      if (ctrl && k === 'k') { e.preventDefault(); setQuery(''); setPalette(true); return; }
      if (ctrl && k === 'l') { e.preventDefault(); setAddressFocus(v => v + 1); return; }
      if (ctrl && k === 'f') { e.preventDefault(); setSearchFocus(v => v + 1); return; }
      const editing = (e.target as HTMLElement | null)?.closest('input, textarea, [contenteditable=true]');
      if (editing) return;
      if (ctrl && k === 't' && !e.shiftKey) { e.preventDefault(); newTab(); }
      else if (ctrl && e.shiftKey && k === 't') { e.preventDefault(); restoreTab(pane); }
      else if (ctrl && k === 'w') { e.preventDefault(); closeTab(pane, tab.id); }
      else if (e.altKey && e.key === 'ArrowLeft') { e.preventDefault(); historyNav(pane, 'back'); }
      else if (e.altKey && e.key === 'ArrowRight') { e.preventDefault(); historyNav(pane, 'forward'); }
      else if (e.altKey && e.key === 'ArrowUp' && tab.path) { e.preventDefault(); void navigate(pane, '..', true); }
      else if (e.key === 'F5') { e.preventDefault(); refreshNow(); }
      else if (e.key === 'F2') { e.preventDefault(); void action('rename'); }
      else if (e.key === 'Delete' && !e.shiftKey) { e.preventDefault(); void action('recycle'); }
      else if (ctrl && e.shiftKey && k === 'n') { e.preventDefault(); void action('newFolder'); }
      else if (ctrl && ['c', 'x', 'v', 'z', 'y'].includes(k)) { e.preventDefault(); void action(({ c: 'copy', x: 'cut', v: 'paste', z: 'undo', y: 'redo' } as const)[k as 'c' | 'x' | 'v' | 'z' | 'y']); }
    };
    window.addEventListener('keydown', onKey); return () => window.removeEventListener('keydown', onKey);
  });

  const q = query.trim().toLowerCase();
  const matchingCommands = commandNames.filter(c => c.label.toLowerCase().includes(q.replace(/^>/, '').trim()) || c.keys?.toLowerCase().includes(q));
  const matchingLocations = q.startsWith('>') ? [] : (bootstrap?.locations ?? []).filter(l => (locationNames[l.label] ?? l.label).toLowerCase().includes(q) || l.path.toLowerCase().includes(q)).slice(0, 8);
  const matchingFiles = useMemo(() => !q || q.startsWith('>') ? [] : currentEntries.filter(e => e.name.toLowerCase().includes(q)).slice(0, 10), [currentEntries, q]);
  const collisionCount = prompt?.kind === 'transfer' ? prompt.preview.items.filter(i => i.existing).length : 0;
  const theme = contrast ? teamsHighContrastTheme : dark ? webDarkTheme : webLightTheme;

  return <FluentProvider theme={theme} className={`app-root ${dark ? 'dark' : ''} ${contrast ? 'contrast' : ''} ${preferences.shape}`}>
    <header className="global-bar"><Button appearance="subtle" className="navigation-toggle" icon={<FolderRegular/>} aria-label={sidebar ? '收起导航' : '展开导航'} onClick={() => setSidebar(v => !v)}><span>文件</span></Button><span className="global-title">File Studio</span><div className="spacer"/><Button appearance="secondary" className="global-search" icon={<SearchRegular/>} onClick={() => { setQuery(''); setPalette(true); }}>搜索文件、位置或操作 <kbd>Ctrl K</kbd></Button><div className="spacer"/><TopIcon label="任务与历史" icon={<HistoryRegular/>} onClick={openHistory} active={!!busy}/><TopIcon label="设置" icon={<SettingsRegular/>} onClick={openSettings}/></header>
    {bootError && <MessageBar intent="error" className="boot-message"><MessageBarBody><MessageBarTitle>原生宿主未连接</MessageBarTitle>{bootError}。请通过 File Studio 桌面程序打开。</MessageBarBody><Button appearance="subtle" onClick={loadBootstrap}>重试</Button></MessageBar>}
    {!!bootstrap && !!(bootstrap.recovery || bootstrap.unreadable) && <MessageBar intent="warning"><MessageBarBody><MessageBarTitle>存在待检查的操作记录</MessageBarTitle>{bootstrap.recovery} 项未确认完成，{bootstrap.unreadable} 项无法读取。系统不会自动重复执行。</MessageBarBody></MessageBar>}
    <div className="main-layout">
      {preferences.shape === 'studio' && <nav className="studio-rail" aria-label="资源入口"><TopIcon label="文件" icon={<FolderRegular/>} onClick={() => setSidebar(v => !v)} active={sidebar}/><TopIcon label="主页" icon={<HomeRegular/>} onClick={() => void navigate(pane, null)}/><TopIcon label="任务与历史" icon={<HistoryRegular/>} onClick={openHistory}/><div className="spacer"/><TopIcon label="设置" icon={<SettingsRegular/>} onClick={openSettings}/></nav>}
      {sidebar && <nav className="sidebar" aria-label="位置导航"><div className="sidebar-scroll">
        <Button appearance="subtle" className={`nav-row ${tab.path === null ? 'current-location' : ''}`} icon={<HomeRegular/>} onClick={() => void navigate(pane, null)}>主页</Button>
        <div className="nav-heading">常用位置</div>{bootstrap?.locations.map(l => <Button key={l.path} appearance="subtle" className={`nav-row ${tab.path && displayPath(tab.path).toLowerCase() === displayPath(l.path).toLowerCase() ? 'current-location' : ''}`} icon={<LocationIcon label={l.label}/>} title={displayPath(l.path)} onClick={() => void navigate(pane, l.path)}>{locationNames[l.label] ?? l.label}</Button>)}
        {!!preferences.favorites.length && <><div className="nav-heading">收藏夹</div>{preferences.favorites.map(path => <Button key={path} appearance="subtle" className={`nav-row ${tab.path === path ? 'current-location' : ''}`} icon={<StarRegular/>} title={displayPath(path)} onClick={() => void navigate(pane, path)}>{nameOf(path)}</Button>)}</>}
        <Divider className="nav-divider"/><div className="nav-heading">此电脑</div>{bootstrap?.volumes.map(v => <Button key={v.root} appearance="subtle" className={`nav-row ${tab.path === v.root ? 'current-location' : ''}`} icon={<HardDriveRegular/>} title={v.free === null ? v.root : `${formatSize(v.free)} 可用`} onClick={() => void navigate(pane, v.root)}>本地磁盘 ({nameOf(v.root)})</Button>)}
        {plugins.some(p => p.enabled) && <><Divider className="nav-divider"/><div className="nav-heading">工具</div>{plugins.filter(p => p.enabled).map(p => <Button appearance="subtle" className="nav-row" key={p.id} icon={<PluginIcon id={p.id}/>} onClick={() => openPlugin(p.id)}>{p.name}</Button>)}</>}
      </div><div className="sidebar-bottom"><Button appearance="subtle" className="nav-row" icon={<HistoryRegular/>} onClick={openHistory}>任务与历史</Button><Button appearance="subtle" className="nav-row" icon={<SettingsRegular/>} onClick={openSettings}>设置</Button></div></nav>}
      <main className="workspace">
        <div className={`panes ${panes.length > 1 ? 'split' : ''}`}>
          {panes.map(p => <BrowserPane key={p.id} pane={p} active={p.id === pane.id} shape={preferences.shape} density={preferences.density} data={bootstrap} favorites={preferences.favorites} refresh={refresh} busy={!!busy} detailOpen={details} split={panes.length > 1} addressFocus={addressFocus} searchFocus={searchFocus} activate={() => setActivePaneId(p.id)} update={(t, patch) => patchTab(p.id, t.id, patch)} onData={onData} navigate={(path, resolve) => void navigate(p, path, resolve)} history={d => historyNav(p, d)} newTab={() => newTab(p)} switchTab={id => setPanes(current => current.map(v => v.id === p.id ? { ...v, active: id } : v))} closeTab={id => closeTab(p, id)} restoreTab={() => restoreTab(p)} closePane={() => closePane(p)} refreshNow={refreshNow} action={(kind, paths) => void action(kind, p, paths)} open={entry => void openEntry(p, entry)} context={(entry, event) => showContext(p, entry, event)}/>)}
        </div>
        {details && <aside className="details-pane" aria-label="详细信息"><div className="details-header"><strong>详细信息</strong><TopIcon label="关闭详细信息" icon={<DismissRegular/>} onClick={() => setDetails(false)}/></div>{selectedEntry ? <><div className="detail-file"><FileIcon entry={selectedEntry} large/><h3 title={selectedEntry.name}>{selectedEntry.name}</h3><span>{typeOf(selectedEntry)}</span></div><Divider/><dl><dt>大小</dt><dd>{formatSize(selectedEntry.size)}</dd><dt>修改日期</dt><dd>{formatDate(selectedEntry.modified)}</dd><dt>完整路径</dt><dd>{displayPath(selectedEntry.path)}</dd><dt>属性</dt><dd>{[selectedEntry.hidden ? '隐藏' : '', selectedEntry.readonly ? '只读' : ''].filter(Boolean).join('、') || '普通'}</dd></dl><Button icon={<OpenRegular/>} onClick={() => void openEntry(pane, selectedEntry)}>打开</Button><Button appearance="subtle" icon={<CopyRegular/>} onClick={() => void action('copyPath')}>复制路径</Button></> : <div className="detail-empty"><InfoRegular/>{tab.selection.length > 1 ? `已选择 ${tab.selection.length} 项` : '选择一个文件以查看信息'}</div>}</aside>}
      </main>
    </div>
    {(busy || notice) && <div className="feedback-bar">{busy ? <><Spinner size="tiny"/><span>{busy}</span>{progress && progress.total > 0 && <><ProgressBar value={progress.bytes / progress.total}/><small>{formatSize(progress.bytes)} / {formatSize(progress.total)}</small></>}<span className="spacer"/><Button size="small" onClick={() => void api.cancel().then(result => { if (!result) setNotice({ intent: 'info', title: '当前阶段不可取消' }); }).catch(e => showError('取消失败', e))}>取消</Button></> : notice && <MessageBar intent={notice.intent}><MessageBarBody><MessageBarTitle>{notice.title}</MessageBarTitle>{notice.detail}</MessageBarBody><Button appearance="transparent" size="small" icon={<DismissRegular/>} aria-label="关闭提示" onClick={() => setNotice(null)}/></MessageBar>}</div>}

    {context && <><div className="context-backdrop" onClick={() => setContext(null)} onContextMenu={e => { e.preventDefault(); setContext(null); }}/><div className="context-menu" role="menu" aria-label="文件上下文操作" style={{ left: context.x, top: context.y }}>{([{ label: '打开', action: 'openSelection', icon: <OpenRegular/> }, { label: '复制', action: 'copy', icon: <CopyRegular/> }, { label: '剪切', action: 'cut', icon: <CutRegular/> }, { label: '重命名', action: 'rename', icon: <RenameRegular/> }, { label: '复制路径', action: 'copyPath', icon: <CopyRegular/> }, { label: '详细信息', action: 'details', icon: <InfoRegular/> }, { label: '移到回收站', action: 'recycle', icon: <DeleteRegular/> }] as { label: string; action: Action; icon: React.ReactElement }[]).map(c => <Button key={c.action} role="menuitem" appearance="subtle" icon={c.icon} className="context-item" disabled={(c.action === 'rename' || c.action === 'openSelection') && context.target.selection.length !== 1} onClick={() => { const p = panes.find(v => v.id === context.target.pane); if (p) void action(c.action, p, context.target.selection); }}>{c.label}</Button>)}{panes.length === 2 && <><Divider/><Button appearance="subtle" icon={<CopyRegular/>} className="context-item" onClick={() => { const other = panes.find(v => v.id !== context.target.pane); if (other && activeTab(other).path && visibleSelection(context.target)) { const source = context.target.selection; setContext(null); void prepareTransfer(target(other), source, false); } }}>复制到另一窗格</Button><Button appearance="subtle" icon={<CutRegular/>} className="context-item" onClick={() => { const other = panes.find(v => v.id !== context.target.pane); if (other && activeTab(other).path && visibleSelection(context.target)) { const source = context.target.selection; setContext(null); void prepareTransfer(target(other), source, true); } }}>移动到另一窗格</Button></>}</div></>}

    <Dialog open={!!prompt} onOpenChange={(_, data) => { if (!data.open && !busy) setPrompt(null); }}><DialogSurface><DialogBody><DialogTitle>{prompt?.kind === 'name' ? prompt.title : prompt?.kind === 'delete' ? '移到回收站？' : prompt?.kind === 'transfer' ? prompt.cut ? '确认移动文件' : '确认复制文件' : prompt?.kind === 'undo' ? prompt.action === 'undo' ? '撤销上一项操作？' : '重做上一项操作？' : ''}</DialogTitle><DialogContent>
      {prompt?.kind === 'name' && <Field label="名称" required><Input autoFocus value={prompt.name} onChange={(_, v) => setPrompt({ ...prompt, name: v.value })} onKeyDown={e => { if (e.key === 'Enter' && prompt.name.trim()) { e.preventDefault(); void confirmPrompt(); } }}/></Field>}
      {prompt?.kind === 'delete' && <><p>将 {prompt.target.selection.length} 个选中的对象移到系统回收站。若当前位置无法回收，操作将失败。</p><div className="operation-preview">{prompt.target.selection.slice(0, 8).map(path => <div key={path} title={displayPath(path)}>{nameOf(path)}</div>)}{prompt.target.selection.length > 8 && <small>另有 {prompt.target.selection.length - 8} 项</small>}</div></>}
      {prompt?.kind === 'undo' && <p>仅处理当前会话内仍能验证身份的上一项操作。若文件或目标位置已经改变，操作会被拒绝。</p>}
      {prompt?.kind === 'transfer' && <><p>目标：<strong className="wrapped-path">{displayPath(prompt.target.path!)}</strong></p><p>{prompt.preview.items.length} 项已完成预检。{collisionCount ? `发现 ${collisionCount} 项名称冲突。` : '没有名称冲突。'}</p>{collisionCount > 0 && <Field label="冲突处理"><RadioGroup value={prompt.policy} onChange={(_, v) => { const p = prompt; void prepareTransfer(p.target, p.paths, p.cut, p.clipboard, v.value as 'skip' | 'keepBoth'); }}><Radio value="skip" label="跳过同名对象"/><Radio value="keepBoth" label="保留两者（自动生成新名称）"/></RadioGroup></Field>}<div className="operation-preview">{prompt.preview.items.slice(0, 10).map(item => <div key={item.source} title={displayPath(item.destination)}><span>{nameOf(item.source)}</span><ChevronRightRegular/><span>{nameOf(item.destination)}{item.skipped ? '（跳过）' : ''}</span></div>)}{prompt.preview.items.length > 10 && <small>另有 {prompt.preview.items.length - 10} 项</small>}</div></>}
    </DialogContent><DialogActions><Button onClick={() => setPrompt(null)} disabled={!!busy}>取消</Button><Button appearance="primary" disabled={!!busy || (prompt?.kind === 'name' && !prompt.name.trim()) || (prompt?.kind === 'transfer' && prompt.preview.items.every(i => i.skipped))} onClick={() => void confirmPrompt()}>{prompt?.kind === 'delete' ? '移到回收站' : prompt?.kind === 'transfer' ? prompt.cut ? '移动' : '复制' : '确认'}</Button></DialogActions></DialogBody></DialogSurface></Dialog>

    <Dialog open={settings} onOpenChange={(_, d) => setSettings(d.open)}><DialogSurface className="settings-surface"><DialogBody><DialogTitle>设置</DialogTitle><DialogContent className="settings-layout"><nav className="settings-nav"><Button appearance={settingPage === 'appearance' ? 'secondary' : 'subtle'} icon={<SettingsRegular/>} onClick={() => setSettingPage('appearance')}>外观与布局</Button><Button appearance={settingPage === 'plugins' ? 'secondary' : 'subtle'} icon={<PlugConnectedRegular/>} onClick={() => setSettingPage('plugins')}>插件管理</Button></nav><div className="settings-content">{settingPage === 'appearance' ? <><Field label="应用主题"><Select value={preferences.theme} onChange={(_, d) => setPreferences(p => ({ ...p, theme: d.value as ThemeName }))}><option value="system">跟随系统</option><option value="light">浅色</option><option value="dark">深色</option><option value="contrast">高对比度</option></Select></Field><Field label="文件列表密度"><Select value={preferences.density} onChange={(_, d) => setPreferences(p => ({ ...p, density: d.value as Density }))}><option value="comfortable">舒适</option><option value="standard">标准</option><option value="compact">紧凑</option></Select></Field><Field label="浏览形态"><RadioGroup value={preferences.shape} onChange={(_, d) => setPreferences(p => ({ ...p, shape: d.value as Preferences['shape'] }))}><Radio value="explorer" label="Explorer · 传统工具栏"/><Radio value="studio" label="Studio · 上下文操作岛"/></RadioGroup></Field><Switch checked={sidebar} onChange={(_, d) => setSidebar(d.checked)} label="显示位置导航"/><div className="settings-note">主题、密度、形态和手动收藏保存在本机。本界面默认不会保存访问记录。</div></> : <PluginCenter statuses={plugins} error={pluginError} onToggle={togglePlugin} onOpen={openPlugin} onRefresh={loadPlugins}/>}</div></DialogContent><DialogActions><Button appearance="primary" onClick={() => setSettings(false)}>完成</Button></DialogActions></DialogBody></DialogSurface></Dialog>

    <Dialog open={historyOpen} onOpenChange={(_, d) => setHistoryOpen(d.open)}><DialogSurface className="history-surface"><DialogBody><DialogTitle>任务与历史</DialogTitle><DialogContent><div className="history-tools"><span>{busy ? `正在执行：${busy}` : '已记录的文件操作'}</span><Button size="small" icon={<ArrowClockwiseRegular/>} disabled={!!busy} onClick={loadHistory}>刷新</Button></div>{historyError && <MessageBar intent="error"><MessageBarBody>{historyError}</MessageBarBody></MessageBar>}{busy && progress && <ProgressBar value={progress.total > 0 ? progress.bytes / progress.total : undefined}/>}<div className="history-list">{!history.length && !historyError ? <p className="settings-note">尚无已加载的操作记录。</p> : history.map((r, i) => <div className="history-row" key={`${r.modified}-${i}`}><span className={`history-icon ${r.success ? 'ok' : 'failure'}`}>{r.success ? <CheckmarkRegular/> : <InfoRegular/>}</span><div><strong>{actionNames[r.action] ?? r.action}</strong><small title={displayPath(r.source)}>{displayPath(r.source)}</small>{r.target && <small title={displayPath(r.target)}>目标：{displayPath(r.target)}</small>}{r.error && <small>{r.error}</small>}{r.warning && <small>{r.warning}</small>}</div><span>{formatDate(r.modified)}</span></div>)}</div></DialogContent><DialogActions><Button onClick={() => setHistoryOpen(false)}>关闭</Button></DialogActions></DialogBody></DialogSurface></Dialog>

    <Dialog open={palette} onOpenChange={(_, d) => setPalette(d.open)}><DialogSurface className="palette-surface"><DialogBody><DialogTitle>搜索位置、文件和命令</DialogTitle><DialogContent><Input autoFocus className="palette-input" placeholder="输入名称、路径或命令（>）" value={query} contentBefore={<SearchRegular/>} onChange={(_, d) => setQuery(d.value)} onKeyDown={e => { if (e.key === 'Enter' && (/^(?:[a-z]:[\\/]|\\\\|\/)/i.test(query.trim()))) { setPalette(false); void navigate(pane, query.trim(), true); } }}/><div className="palette-results">{matchingLocations.length > 0 && <><div className="nav-heading">位置</div>{matchingLocations.map(l => <Button appearance="subtle" key={l.path} className="palette-row" icon={<LocationIcon label={l.label}/>} onClick={() => { setPalette(false); void navigate(pane, l.path); }}><span>{locationNames[l.label] ?? l.label}</span><small>{displayPath(l.path)}</small></Button>)}</>}{matchingFiles.length > 0 && <><div className="nav-heading">当前目录</div>{matchingFiles.map(entry => <Button appearance="subtle" className="palette-row" key={entry.path} icon={<FileIcon entry={entry}/>} onClick={() => { setPalette(false); void openEntry(pane, entry); }}>{entry.name}</Button>)}</>}{matchingCommands.length > 0 && <><div className="nav-heading">命令</div>{matchingCommands.map(c => <Button appearance="subtle" className="palette-row" key={c.action} icon={c.icon} onClick={() => command(c.action)}><span>{c.label}</span><span className="spacer"/>{c.keys && <kbd>{c.keys}</kbd>}</Button>)}</>}{!matchingLocations.length && !matchingFiles.length && !matchingCommands.length && <p className="settings-note">没有匹配结果。</p>}</div><small className="settings-note">文件搜索范围为当前已加载目录，未启动全盘索引。</small></DialogContent></DialogBody></DialogSurface></Dialog>
    {pluginTool && <PluginToolDialog key={pluginTool.id} tool={pluginTool} onClose={() => setPluginTool(null)} onLocate={path => { setPluginTool(null); void navigate(pane, path, true); }} onChanged={r => showResult('批量重命名', r.records, r.records.length + r.skipped + r.unstarted, r.skipped, r.unstarted, r.stoppedReason)} onStatus={loadPlugins}/>}
  </FluentProvider>;
}
