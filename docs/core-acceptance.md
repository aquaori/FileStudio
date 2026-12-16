# Core acceptance ledger — PRD v1.3, iteration 2

Scope: CORE, basic NAV/VIEW, directory-local filtering, baseline transfer and history, Windows platform adapters. All optional business plugins and plugin runtime excluded.

Verified executable baseline: commit 7409f6e7d3137548a506b299f2e529b0b302d7d4ac38f75c5e5b1a78f9e40286, CI 49679734865. Both platform test suites: 16 passed each. Windows Server runner smoke: actual native window, asynchronous create/rename, CF_HDROP paste, history, tabs, independent split panes and cross-pane copy; actual recycle count 0 to 1; distinct-volume directory move C: to D:. Cancellation test passed on both platforms. The runner is not a manual Windows 11 desktop UX test.

| Requirement | Implemented | Remaining acceptance |
|---|---|---|
| FM-01 | listing, open, create, rename, copy, cut/paste, same-volume move, verified cross-volume move, recycle and explicit permanent delete, properties, group, Open With | individual recycle recovery; broader links/cloud/ACL/ADS and system properties |
| FM-02 | native multi-select, Ctrl+A, selection restoration, invert/same extension | marquee, full pattern selection UI, identity across rename, accessibility |
| NAV-01 | editable relative/absolute path, back/forward/up, copy full path | full breadcrumbs, completion, recent suggestions, localization |
| NAV-02 | tabs, new/close/restore, pin/rename/reorder, new windows, opt-in local session serialization | cross-window tab drag, complete multi-window session persistence |
| NAV-03/04 | independent dual panes, side-by-side/stacked, swap/activate and cross-pane copy/move | Miller columns, full pane resizing, persisted split layouts |
| VIEW-01/02 | owner-data virtualized list, details/list, sort/filter, per-tab directory state | icon/thumbnail grid, gallery, comprehensive persistent directory settings |
| FM-03 | known folder and drive sidebar | full home, favorites, recent files |
| SYS-03 | CF_HDROP read/write, Preferred DropEffect, path clipboard, inbound WM_DROPFILES, native outgoing copy drag adapter | real interactive outgoing drag test, full OLE drop target and external cut completion |
| HIST-01/02 | bounded operation records, guarded undo/redo for supported operations, verified copy undo | persistent history, individual recycle restore, arbitrary recovery |
| UI-01/02 | Win32 validation shell, separate browsing/task workers, virtualized lists, progress | final GPUI/framework benchmark, three shapes, visual design, accessibility, DPI/keyboard and responsive verification |
| SAFE-01 | no replace, source stamp checks, staged copy, explicit permanent confirmation, cancellation within copy, data/stream verification, guarded cleanup | crash-recovery journal, adversarial TOCTOU, full metadata matrix and stress/performance budgets |
| Plugin runtime | intentionally excluded | later stage |

Implemented does not imply every UI path has been exercised. Do not use the alpha as sole manager of valuable data. No complete PRD acceptance claim.
