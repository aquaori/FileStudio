import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type MouseEvent } from 'react';
import { Button, Spinner, Tooltip } from '@fluentui/react-components';
import { ArrowDownRegular, ArrowUpRegular, DocumentRegular, FolderFilled, ImageRegular, MusicNote2Regular, VideoRegular, DocumentPdfRegular, CodeRegular, LinkRegular, FolderOpenRegular, ArchiveRegular, ArrowClockwiseRegular } from '@fluentui/react-icons';
import { type Entry, type Sort, formatDate, formatSize, typeOf } from './api';

export type View = 'details' | 'list' | 'grid';
export type Density = 'comfortable' | 'standard' | 'compact';
export function FileIcon({ entry, large = false }: { entry: Entry; large?: boolean }) {
  const ext = entry.name.toLowerCase().split('.').pop() ?? '';
  const icon = entry.kind === 'directory' ? <FolderFilled /> : entry.kind === 'link' ? <LinkRegular /> : /^(png|jpe?g|gif|webp|svg|bmp|ico|heic)$/.test(ext) ? <ImageRegular /> : /^(mp4|mov|avi|mkv|webm)$/.test(ext) ? <VideoRegular /> : /^(mp3|wav|flac|m4a)$/.test(ext) ? <MusicNote2Regular /> : ext === 'pdf' ? <DocumentPdfRegular /> : /^(zip|rar|7z|tar|gz)$/.test(ext) ? <ArchiveRegular /> : /^(js|ts|tsx|jsx|rs|py|go|html|css|json|cpp|c|cs|vue)$/.test(ext) ? <CodeRegular /> : <DocumentRegular />;
  const tone = entry.kind === 'directory' ? 'folder' : ext === 'pdf' ? 'pdf' : /^(png|jpe?g|svg|gif|webp)$/.test(ext) ? 'image' : 'file';
  return <span aria-hidden="true" className={`file-icon ${tone} ${large ? 'large' : ''}`}>{icon}</span>;
}

type Props = {
  entries: Entry[]; selection: string[]; view: View; density: Density; sort: Sort; descending: boolean;
  loading: boolean; error: string | null; filtered: boolean; scroll: number; directory: string;
  onSort: (sort: Sort) => void; onSelection: (paths: string[]) => void; onScroll: (value: number) => void;
  onOpen: (entry: Entry) => void; onContext: (entry: Entry, event: MouseEvent) => void;
  onRefresh: () => void; onNewFolder: () => void; onClearFilter: () => void;
};

export default function ExplorerView(p: Props) {
  const viewport = useRef<HTMLDivElement>(null);
  const anchor = useRef<string | null>(null);
  const focus = useRef<string | null>(null);
  const [metrics, setMetrics] = useState({ width: 800, height: 450, top: p.scroll });
  const [focused, setFocused] = useState<string | null>(null);
  const grid = p.view === 'grid';
  const columns = grid ? Math.max(1, Math.floor(metrics.width / 126)) : 1;
  const rowHeight = grid ? 112 : p.density === 'compact' ? 28 : p.density === 'comfortable' ? 44 : 36;
  const rowCount = Math.ceil(p.entries.length / columns);
  const first = Math.max(0, Math.floor(metrics.top / rowHeight) - 4);
  const end = Math.min(rowCount, Math.ceil((metrics.top + metrics.height) / rowHeight) + 4);
  const selected = new Set(p.selection);

  useLayoutEffect(() => {
    const node = viewport.current;
    if (!node) return;
    const update = () => setMetrics(m => ({ ...m, width: node.clientWidth, height: node.clientHeight, top: node.scrollTop }));
    const resize = new ResizeObserver(update); resize.observe(node); update();
    return () => resize.disconnect();
  }, [p.loading, p.error, p.entries.length === 0]);
  useLayoutEffect(() => {
    if (viewport.current) viewport.current.scrollTop = p.scroll;
    anchor.current = null; focus.current = null; setFocused(null);
  }, [p.directory, p.view]);
  useEffect(() => {
    if (viewport.current && metrics.top > rowCount * rowHeight) viewport.current.scrollTop = 0;
  }, [rowCount, rowHeight, metrics.top]);

  function select(entry: Entry, ctrl: boolean, shift: boolean) {
    let next: string[];
    if (shift && anchor.current) {
      const a = p.entries.findIndex(e => e.path === anchor.current), b = p.entries.indexOf(entry);
      const range = a < 0 ? [entry.path] : p.entries.slice(Math.min(a, b), Math.max(a, b) + 1).map(e => e.path);
      next = ctrl ? [...new Set([...p.selection, ...range])] : range;
    } else if (ctrl) {
      next = selected.has(entry.path) ? p.selection.filter(v => v !== entry.path) : [...p.selection, entry.path];
      anchor.current = entry.path;
    } else {
      next = [entry.path]; anchor.current = entry.path;
    }
    focus.current = entry.path; setFocused(entry.path); p.onSelection(next);
  }
  function keydown(event: KeyboardEvent<HTMLDivElement>) {
    if (!p.entries.length) return;
    const index = Math.max(0, p.entries.findIndex(e => e.path === focus.current || e.path === p.selection.at(-1)));
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'a') { event.preventDefault(); p.onSelection(p.entries.map(e => e.path)); return; }
    if (event.key === 'Enter' && p.selection.length === 1) { const e = p.entries.find(e => e.path === p.selection[0]); if (e) { event.preventDefault(); p.onOpen(e); } return; }
    const offset = event.key === 'ArrowDown' ? columns : event.key === 'ArrowUp' ? -columns : grid && event.key === 'ArrowRight' ? 1 : grid && event.key === 'ArrowLeft' ? -1 : 0;
    if (!offset && event.key !== 'Home' && event.key !== 'End' && event.key !== ' ') return;
    event.preventDefault();
    if (event.key === ' ') { select(p.entries[index], true, false); return; }
    const next = event.key === 'Home' ? 0 : event.key === 'End' ? p.entries.length - 1 : Math.min(p.entries.length - 1, Math.max(0, index + offset));
    select(p.entries[next], false, event.shiftKey);
    const top = Math.floor(next / columns) * rowHeight;
    const node = viewport.current;
    if (node && top < node.scrollTop) node.scrollTop = top;
    else if (node && top + rowHeight > node.scrollTop + node.clientHeight) node.scrollTop = top + rowHeight - node.clientHeight;
  }
  if (p.loading && !p.entries.length) return <div className="empty-state" role="status"><Spinner size="medium" label="正在读取文件夹…" /></div>;
  if (p.error) return <div className="empty-state"><FolderOpenRegular className="empty-icon"/><strong>无法访问此位置</strong><span className="error-detail">{p.error}</span><Button icon={<ArrowClockwiseRegular/>} onClick={p.onRefresh}>重试</Button></div>;
  if (!p.entries.length) return <div className="empty-state"><FolderOpenRegular className="empty-icon"/><strong>{p.filtered ? '没有匹配的文件' : '此文件夹为空'}</strong><span>{p.filtered ? '试试其他关键词或清除筛选。' : '在这里创建文件或文件夹。'}</span><Button onClick={p.filtered ? p.onClearFilter : p.onNewFolder}>{p.filtered ? '清除筛选' : '新建文件夹'}</Button></div>;

  const headers: { key: Sort; label: string }[] = [{ key: 'name', label: '名称' }, { key: 'modified', label: '修改日期' }, { key: 'kind', label: '类型' }, { key: 'size', label: '大小' }];
  return <div className={`explorer-view ${p.view}`}>
    {!grid && <div className="file-table-header" role="row">{(p.view === 'list' ? headers.slice(0, 1) : headers).map(h => <Button role="columnheader" key={h.key} className="column-label" appearance="subtle" size="small" iconPosition="after" icon={p.sort === h.key ? p.descending ? <ArrowDownRegular/> : <ArrowUpRegular/> : undefined} onClick={() => p.onSort(h.key)}>{h.label}</Button>)}</div>}
    <div ref={viewport} className="file-viewport" role="grid" aria-label="文件列表" aria-multiselectable="true" aria-rowcount={rowCount} tabIndex={0} onKeyDown={keydown} onScroll={e => { const top = e.currentTarget.scrollTop; setMetrics(m => ({ ...m, top })); p.onScroll(top); }} onClick={e => { if (e.target === e.currentTarget || (e.target as HTMLElement).classList.contains('virtual-space')) p.onSelection([]); }}>
      <div className="virtual-space" style={{ height: rowCount * rowHeight }}>
        {p.entries.slice(first * columns, end * columns).map((entry, i) => {
          const index = first * columns + i;
          const row = Math.floor(index / columns);
          const style: CSSProperties = { top: row * rowHeight, height: rowHeight, ...(grid ? { left: `${(index % columns) * 100 / columns}%`, width: `${100 / columns}%` } : {}) };
          return <div key={entry.path} role="row" aria-selected={selected.has(entry.path)} aria-rowindex={row + 1} title={entry.name} className={`file-row ${selected.has(entry.path) ? 'selected' : ''} ${focused === entry.path ? 'focused' : ''} ${entry.hidden ? 'hidden-file' : ''}`} style={style} onClick={e => { viewport.current?.focus({ preventScroll: true }); select(entry, e.ctrlKey || e.metaKey, e.shiftKey); }} onDoubleClick={() => p.onOpen(entry)} onContextMenu={e => { e.preventDefault(); p.onContext(entry, e); }}>
            <span className="file-name" role="gridcell"><FileIcon entry={entry} large={grid}/><span className="file-label">{entry.name}{entry.readonly && <span className="readonly-marker" title="只读"> · 只读</span>}</span></span>
            {p.view === 'details' && <><span className="file-meta" role="gridcell">{formatDate(entry.modified)}</span><span className="file-meta" role="gridcell">{typeOf(entry)}</span><span className="file-meta file-size" role="gridcell">{formatSize(entry.size)}</span></>}
          </div>;
        })}
      </div>
    </div>
  </div>;
}
