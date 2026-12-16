import type { Sort } from './api';
import type { View } from './ExplorerView';

export type DirectoryState = { view: View; sort: Sort; descending: boolean; hidden: boolean; filter: string; selection: string[]; previousSelection: string[]; scroll: number };
export type TabData = DirectoryState & { id: number; path: string | null; back: (string | null)[]; forward: (string | null)[]; saved: Record<string, DirectoryState> };
export type PaneData = { id: number; tabs: TabData[]; active: number; closed: TabData[] };
let serial = 0;
const defaultDirectory = (): DirectoryState => ({ view: 'details', sort: 'name', descending: false, hidden: false, filter: '', selection: [], previousSelection: [], scroll: 0 });
export function makeTab(path: string | null = null): TabData { return { ...defaultDirectory(), id: ++serial, path, back: [], forward: [], saved: {} }; }
export function makePane(path: string | null = null): PaneData { const tab = makeTab(path); return { id: ++serial, tabs: [tab], active: tab.id, closed: [] }; }
export const activeTab = (pane: PaneData) => pane.tabs.find(t => t.id === pane.active) ?? pane.tabs[0];
export function saveDirectory(tab: TabData): Record<string, DirectoryState> {
  const key = tab.path ?? '';
  const { view, sort, descending, hidden, filter, selection, previousSelection, scroll } = tab;
  const saved = { ...tab.saved, [key]: { view, sort, descending, hidden, filter, selection: selection.slice(0, 10000), previousSelection: previousSelection.slice(0, 10000), scroll } };
  const keys = Object.keys(saved);
  while (keys.length > 24) delete saved[keys.shift()!];
  return saved;
}
export function changeDirectory(tab: TabData, path: string | null, direction: 'navigate' | 'back' | 'forward' = 'navigate', selected?: string | null): TabData {
  if (path === tab.path) return selected ? { ...tab, selection: [selected] } : tab;
  const saved = saveDirectory(tab);
  const restored = saved[path ?? ''] ?? { ...defaultDirectory(), view: tab.view, hidden: tab.hidden };
  const back = direction === 'back' ? tab.back.slice(0, -1) : [...tab.back, tab.path].slice(-64);
  const forward = direction === 'back' ? [...tab.forward, tab.path].slice(-64) : direction === 'forward' ? tab.forward.slice(0, -1) : [];
  return { ...tab, ...restored, saved, path, back, forward, ...(selected ? { selection: [selected] } : {}) };
}
