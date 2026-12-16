import { useEffect, useMemo, useRef, useState, type MouseEvent, type ReactElement } from 'react';
import { Button, Input, Menu, MenuTrigger, MenuPopover, MenuList, MenuItem, MenuDivider, ProgressBar, Spinner, Tooltip, Toolbar, ToolbarButton, ToolbarDivider } from '@fluentui/react-components';
import { AddRegular, ArrowLeftRegular, ArrowRightRegular, ArrowUpRegular, ArrowClockwiseRegular, ChevronRightRegular, ChevronDownRegular, FolderRegular, FolderAddRegular, DocumentAddRegular, ClipboardPasteRegular, CutRegular, CopyRegular, DeleteRegular, RenameRegular, ArrowSortRegular, GridRegular, ListRegular, MoreHorizontalRegular, PanelRightRegular, SearchRegular, DismissRegular, HomeRegular, StarRegular, DesktopRegular, ArrowDownloadRegular, DocumentRegular, ImageRegular, MusicNote2Regular, VideoRegular, HardDriveRegular, OpenRegular, ArrowUndoRegular, ArrowRedoRegular, CheckmarkRegular, ArrowExpandRegular, SplitHorizontalRegular } from '@fluentui/react-icons';
import { api, displayPath, nameOf, locationNames, formatSize, errorText, type Bootstrap, type Entry, type Listing, type Sort } from './api';
import ExplorerView, { type Density, type View } from './ExplorerView';
import { activeTab, type PaneData, type TabData } from './model';

export type Action = 'newFolder' | 'newFile' | 'copy' | 'cut' | 'paste' | 'rename' | 'recycle' | 'details' | 'undo' | 'redo' | 'pin' | 'restoreSelection' | 'split' | 'openSelection' | 'copyPath';
export type Content = { path: string | null; entries: Entry[]; loading: boolean };
export const sortLabels: Record<Sort, string> = { name: '名称', modified: '修改日期', kind: '类型', size: '大小' };
export const viewLabels: Record<View, string> = { details: '详细信息', list: '列表', grid: '图标网格' };
export function LocationIcon({ label }: { label: string }) {
  return label === 'Home' ? <HomeRegular/> : label === 'Desktop' ? <DesktopRegular/> : label === 'Downloads' ? <ArrowDownloadRegular/> : label === 'Documents' ? <DocumentRegular/> : label === 'Pictures' ? <ImageRegular/> : label === 'Music' ? <MusicNote2Regular/> : label === 'Videos' ? <VideoRegular/> : <FolderRegular/>;
}

type Props = {
  pane: PaneData; active: boolean; shape: 'explorer' | 'studio'; density: Density; data: Bootstrap | null; favorites: string[]; refresh: number; busy: boolean; detailOpen: boolean; split: boolean;
  addressFocus: number; searchFocus: number;
  activate: () => void; update: (tab: TabData, patch: Partial<TabData>) => void;
  onData: (paneId: number, content: Content) => void; navigate: (path: string | null, resolve?: boolean) => void; history: (dir: 'back' | 'forward') => void;
  newTab: () => void; switchTab: (id: number) => void; closeTab: (id: number) => void; restoreTab: () => void; closePane: () => void;
  refreshNow: () => void; action: (action: Action, paths?: string[]) => void; open: (entry: Entry) => void; context: (entry: Entry, event: MouseEvent) => void;
};

function IconButton({ icon, label, onClick, disabled, active }: { icon: ReactElement; label: string; onClick: () => void; disabled?: boolean; active?: boolean }) {
  return <Tooltip content={label} relationship="label"><Button size="small" appearance={active ? 'secondary' : 'subtle'} icon={icon} aria-label={label} onClick={onClick} disabled={disabled}/></Tooltip>;
}

function HomePage({ data, favorites, navigate }: Pick<Props, 'data' | 'favorites' | 'navigate'>) {
  if (!data) return <div className="empty-state"><Spinner label="正在读取位置与磁盘…"/></div>;
  return <div className="home-page">
    <h2>常用位置</h2><div className="quick-grid">{data.locations.map(location => <Button key={location.path} appearance="subtle" className="quick-location" icon={<LocationIcon label={location.label}/>} onClick={() => navigate(location.path)}><span>{locationNames[location.label] ?? location.label}</span><small>{displayPath(location.path)}</small></Button>)}</div>
    {!!favorites.length && <><h2>收藏夹</h2><div className="quick-grid">{favorites.map(path => <Button key={path} appearance="subtle" className="quick-location" icon={<FolderRegular/>} onClick={() => navigate(path)}><span>{nameOf(path)}</span><small>{displayPath(path)}</small></Button>)}</div></>}
    <h2>设备和驱动器</h2><div className="drive-grid">{data.volumes.map(volume => <Button key={volume.root} appearance="subtle" className="drive-item" icon={<HardDriveRegular/>} onClick={() => navigate(volume.root)}><span className="drive-info"><strong>本地磁盘 ({nameOf(volume.root)})</strong>{volume.total !== null && volume.free !== null && volume.total > 0 ? <><ProgressBar thickness="medium" value={Math.max(0, Math.min(1, (volume.total - volume.free) / volume.total))}/><small>{formatSize(volume.free)} 可用，共 {formatSize(volume.total)}</small></> : <small>空间信息不可用</small>}</span></Button>)}</div>
  </div>;
}

export default function BrowserPane(p: Props) {
  const tab = activeTab(p.pane);
  const [listing, setListing] = useState<Listing | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [address, setAddress] = useState('');
  const [editing, setEditing] = useState(false);
  const addressInput = useRef<HTMLInputElement>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  const request = useRef(0);
  const currentListing = listing?.path === tab.path ? listing : null;
  const entries = currentListing?.entries ?? [];
  const selectedCount = tab.selection.length;
  const selectionStats = useMemo(() => { const selected = new Set(tab.selection); let visible = 0, bytes = 0; for (const entry of entries) if (selected.has(entry.path)) { visible++; bytes += entry.size ?? 0; } return { hidden: selectedCount - visible, bytes }; }, [entries, tab.selection, selectedCount]);
  const hiddenSelected = selectionStats.hidden;
  const selectedBytes = selectionStats.bytes;

  useEffect(() => {
    const id = ++request.current;
    if (!tab.path) { setListing(null); setLoading(false); setError(null); return; }
    setLoading(true); setError(null);
    const timer = window.setTimeout(() => {
      api.list(tab.path!, tab.sort, tab.descending, tab.filter, tab.hidden).then(value => {
        if (id !== request.current) return;
        setListing(value); setLoading(false);
      }, reason => { if (id !== request.current) return; setLoading(false); setError(errorText(reason)); });
    }, tab.filter ? 100 : 0);
    return () => { clearTimeout(timer); request.current++; };
  }, [tab.id, tab.path, tab.sort, tab.descending, tab.filter, tab.hidden, p.refresh]);
  useEffect(() => { p.onData(p.pane.id, { path: tab.path, entries: currentListing?.entries ?? [], loading }); }, [p.pane.id, tab.path, currentListing, loading, p.onData]);
  useEffect(() => { setEditing(false); setAddress(tab.path ? displayPath(tab.path) : ''); }, [tab.id, tab.path]);
  function editAddress() { setAddress(tab.path ? displayPath(tab.path) : ''); setEditing(true); }
  useEffect(() => { if (editing) { addressInput.current?.focus(); addressInput.current?.select(); } }, [editing]);
  useEffect(() => { if (p.active && p.addressFocus) editAddress(); }, [p.addressFocus]);
  useEffect(() => { if (p.active && p.searchFocus) { searchInput.current?.focus(); searchInput.current?.select(); } }, [p.searchFocus]);
  const update = (patch: Partial<TabData>) => p.update(tab, patch);
  const select = (selection: string[]) => update({ selection, ...(tab.selection.length ? { previousSelection: tab.selection } : {}) });
  const sortBy = (sort: Sort) => update({ sort, descending: sort === tab.sort ? !tab.descending : false });
  function toolbarAction(action: Action) { p.activate(); p.action(action); }
  return <section className={`browser-pane ${p.active ? 'active-pane' : ''}`} onPointerDownCapture={p.activate} aria-label="文件浏览窗格">
    <div className="tab-strip" role="tablist" aria-label="标签页">{p.pane.tabs.map(t => <div key={t.id} className={`tab-shell ${t.id === tab.id ? 'active-tab' : ''}`}><Button className="tab-main" role="tab" aria-selected={t.id === tab.id} appearance="subtle" icon={t.path ? <FolderRegular/> : <HomeRegular/>} title={t.path ? displayPath(t.path) : '主页'} onClick={() => p.switchTab(t.id)}>{nameOf(t.path)}</Button>{p.pane.tabs.length > 1 && <IconButton icon={<DismissRegular/>} label={`关闭 ${nameOf(t.path)}`} onClick={() => p.closeTab(t.id)}/>}</div>)}<IconButton icon={<AddRegular/>} label="新建标签页 (Ctrl+T)" onClick={p.newTab}/><Menu><MenuTrigger disableButtonEnhancement><Button appearance="subtle" size="small" icon={<MoreHorizontalRegular/>} aria-label="标签页选项"/></MenuTrigger><MenuPopover><MenuList><MenuItem onClick={p.restoreTab} disabled={!p.pane.closed.length}>恢复已关闭标签页</MenuItem><MenuItem onClick={() => p.action('split')}>{p.split ? '关闭另一窗格' : '打开双窗格'}</MenuItem></MenuList></MenuPopover></Menu><span className="spacer"/>{p.split && <IconButton icon={<DismissRegular/>} label="关闭此窗格" onClick={p.closePane}/>}</div>
    <div className="address-row">
      <div className="navigation-buttons"><IconButton icon={<ArrowLeftRegular/>} label="后退 (Alt+Left)" onClick={() => p.history('back')} disabled={!tab.back.length}/><IconButton icon={<ArrowRightRegular/>} label="前进 (Alt+Right)" onClick={() => p.history('forward')} disabled={!tab.forward.length}/><IconButton icon={<ArrowUpRegular/>} label="向上一级 (Alt+Up)" onClick={() => p.navigate(currentListing?.parent ?? null)} disabled={!tab.path}/><IconButton icon={<ArrowClockwiseRegular/>} label="刷新 (F5)" onClick={p.refreshNow}/></div>
      {editing ? <form className="address-control" onSubmit={e => { e.preventDefault(); const value = address.trim(); if (value) p.navigate(value, true); setEditing(false); }}><Input ref={addressInput} value={address} onChange={(_, v) => setAddress(v.value)} aria-label="地址栏" onKeyDown={e => { if (e.key === 'Escape') { e.preventDefault(); setEditing(false); } }} onBlur={() => setEditing(false)}/></form> : <div className="breadcrumb" onDoubleClick={editAddress}>
        <Button appearance="subtle" size="small" icon={<HomeRegular/>} aria-label="主页" onClick={() => p.navigate(null)}/>
        {tab.path && (currentListing?.crumbs ?? [tab.path]).map((path, index, all) => <span className="crumb" key={path}><ChevronRightRegular className="crumb-divider"/><Button size="small" className="crumb-button" appearance="subtle" onClick={() => index === all.length - 1 ? editAddress() : p.navigate(path)} title={displayPath(path)}>{nameOf(path)}</Button></span>)}
        {!tab.path && <span className="home-crumb">主页</span>}<button type="button" className="address-edit-area" aria-label="编辑地址 (Ctrl+L)" onClick={editAddress}/><IconButton icon={<ChevronDownRegular/>} label="编辑地址" onClick={editAddress}/>
      </div>}
      <Input className="folder-search" ref={searchInput} placeholder={tab.path ? `搜索 ${nameOf(tab.path)}` : '在文件夹中搜索'} aria-label="搜索当前文件夹" contentBefore={<SearchRegular/>} value={tab.filter} disabled={!tab.path} onChange={(_, v) => update({ filter: v.value, scroll: 0 })} contentAfter={tab.filter ? <Button appearance="transparent" size="small" icon={<DismissRegular/>} aria-label="清除搜索" onClick={() => update({ filter: '' })}/> : null}/>
    </div>
    <Toolbar className="file-toolbar" aria-label="文件操作">
      <Menu><MenuTrigger disableButtonEnhancement><ToolbarButton disabled={!tab.path || p.busy} icon={<AddRegular/>} className="new-button">新建 <ChevronDownRegular className="tiny-chevron"/></ToolbarButton></MenuTrigger><MenuPopover><MenuList><MenuItem icon={<FolderAddRegular/>} onClick={() => toolbarAction('newFolder')}>文件夹</MenuItem><MenuItem icon={<DocumentAddRegular/>} onClick={() => toolbarAction('newFile')}>空文件</MenuItem></MenuList></MenuPopover></Menu>
      <ToolbarDivider/>
      {p.shape === 'explorer' && <><IconButton icon={<CutRegular/>} label="剪切 (Ctrl+X)" onClick={() => toolbarAction('cut')} disabled={!selectedCount || p.busy}/><IconButton icon={<CopyRegular/>} label="复制 (Ctrl+C)" onClick={() => toolbarAction('copy')} disabled={!selectedCount || p.busy}/></>}
      <IconButton icon={<ClipboardPasteRegular/>} label="粘贴 (Ctrl+V)" onClick={() => toolbarAction('paste')} disabled={!tab.path || p.busy}/>
      {p.shape === 'explorer' && <><IconButton icon={<RenameRegular/>} label="重命名 (F2)" onClick={() => toolbarAction('rename')} disabled={selectedCount !== 1 || p.busy}/><IconButton icon={<DeleteRegular/>} label="移到回收站 (Delete)" onClick={() => toolbarAction('recycle')} disabled={!selectedCount || p.busy}/></>}
      <ToolbarDivider/>
      <Menu><MenuTrigger disableButtonEnhancement><ToolbarButton icon={<ArrowSortRegular/>} disabled={!tab.path}>排序 <ChevronDownRegular className="tiny-chevron"/></ToolbarButton></MenuTrigger><MenuPopover><MenuList>{Object.entries(sortLabels).map(([key, label]) => <MenuItem key={key} icon={key === tab.sort ? <CheckmarkRegular/> : undefined} onClick={() => sortBy(key as Sort)}>{label}</MenuItem>)}<MenuDivider/><MenuItem icon={!tab.descending ? <CheckmarkRegular/> : undefined} onClick={() => update({ descending: false })}>升序</MenuItem><MenuItem icon={tab.descending ? <CheckmarkRegular/> : undefined} onClick={() => update({ descending: true })}>降序</MenuItem></MenuList></MenuPopover></Menu>
      <Menu><MenuTrigger disableButtonEnhancement><ToolbarButton icon={tab.view === 'grid' ? <GridRegular/> : <ListRegular/>} disabled={!tab.path}>视图 <ChevronDownRegular className="tiny-chevron"/></ToolbarButton></MenuTrigger><MenuPopover><MenuList>{Object.entries(viewLabels).map(([key, label]) => <MenuItem key={key} icon={key === tab.view ? <CheckmarkRegular/> : undefined} onClick={() => update({ view: key as View, scroll: 0 })}>{label}</MenuItem>)}<MenuDivider/><MenuItem icon={tab.hidden ? <CheckmarkRegular/> : undefined} onClick={() => update({ hidden: !tab.hidden })}>显示隐藏项目</MenuItem><MenuItem icon={p.detailOpen ? <CheckmarkRegular/> : undefined} onClick={() => toolbarAction('details')}>详细信息窗格</MenuItem></MenuList></MenuPopover></Menu>
      <Menu><MenuTrigger disableButtonEnhancement><ToolbarButton icon={<MoreHorizontalRegular/>} aria-label="更多操作"/></MenuTrigger><MenuPopover><MenuList><MenuItem icon={<ArrowUndoRegular/>} disabled={p.busy} onClick={() => toolbarAction('undo')}>撤销</MenuItem><MenuItem icon={<ArrowRedoRegular/>} disabled={p.busy} onClick={() => toolbarAction('redo')}>重做</MenuItem><MenuDivider/><MenuItem icon={<StarRegular/>} disabled={!tab.path} onClick={() => toolbarAction('pin')}>{tab.path && p.favorites.includes(tab.path) ? '从收藏夹移除' : '固定到收藏夹'}</MenuItem><MenuItem disabled={!tab.previousSelection.length} onClick={() => toolbarAction('restoreSelection')}>恢复上次选择</MenuItem><MenuItem icon={<CopyRegular/>} disabled={!selectedCount && !tab.path} onClick={() => toolbarAction('copyPath')}>复制完整路径</MenuItem><MenuItem icon={<SplitHorizontalRegular/>} onClick={() => toolbarAction('split')}>{p.split ? '关闭另一窗格' : '双窗格'}</MenuItem></MenuList></MenuPopover></Menu>
      <span className="spacer"/><IconButton icon={<PanelRightRegular/>} label="详细信息窗格" active={p.detailOpen} onClick={() => toolbarAction('details')}/>
    </Toolbar>
    {tab.path ? <><div className="directory-heading"><h1 title={displayPath(tab.path)}>{nameOf(tab.path)}</h1>{tab.filter && <span className="directory-caption">筛选：{tab.filter}</span>}{loading && entries.length > 0 && <Spinner size="tiny" label="更新中"/>}</div><ExplorerView key={tab.id} directory={tab.path} entries={entries} selection={tab.selection} view={tab.view} density={p.density} sort={tab.sort} descending={tab.descending} loading={loading || (!currentListing && !error)} error={error} filtered={!!tab.filter} scroll={tab.scroll} onSort={sortBy} onSelection={select} onScroll={scroll => update({ scroll })} onOpen={p.open} onContext={p.context} onRefresh={p.refreshNow} onNewFolder={() => toolbarAction('newFolder')} onClearFilter={() => update({ filter: '' })}/></> : <><div className="directory-heading"><h1>主页</h1></div><HomePage data={p.data} favorites={p.favorites} navigate={p.navigate}/></>}
    {p.shape === 'studio' && tab.path && selectedCount > 0 && <div className="action-dock"><span>{selectedCount} 项</span><Button appearance="subtle" icon={<OpenRegular/>} disabled={selectedCount !== 1} onClick={() => toolbarAction('openSelection')}>打开</Button><IconButton icon={<CopyRegular/>} label="复制" onClick={() => toolbarAction('copy')} disabled={p.busy}/><IconButton icon={<CutRegular/>} label="剪切" onClick={() => toolbarAction('cut')} disabled={p.busy}/><IconButton icon={<RenameRegular/>} label="重命名" onClick={() => toolbarAction('rename')} disabled={selectedCount !== 1 || p.busy}/><IconButton icon={<DeleteRegular/>} label="移到回收站" onClick={() => toolbarAction('recycle')} disabled={p.busy}/></div>}
    <div className="pane-status" aria-live="polite"><span>{tab.path ? `${entries.length.toLocaleString('zh-CN')} 项` : '主页'}</span>{selectedCount > 0 && <><span className="status-divider"/><span>已选择 {selectedCount.toLocaleString('zh-CN')} 项{hiddenSelected > 0 ? `（${hiddenSelected} 项不可见）` : ''}</span>{selectedBytes > 0 && <span>{formatSize(selectedBytes)}</span>}</>}{!!currentListing?.omitted && <span title={currentListing.omissions.join('\n')}>未显示 {currentListing.omitted} 项（读取失败）</span>}<span className="spacer"/>{tab.path && <><IconButton icon={<ListRegular/>} label="详细信息视图" active={tab.view === 'details'} onClick={() => update({ view: 'details', scroll: 0 })}/><IconButton icon={<GridRegular/>} label="图标网格视图" active={tab.view === 'grid'} onClick={() => update({ view: 'grid', scroll: 0 })}/></>}</div>
  </section>;
}
