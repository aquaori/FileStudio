# Core acceptance ledger (PRD v1.3, iteration 2)

Scope: CORE, basic NAV/VIEW, directory-local filtering, baseline transfer and history, Windows platform adapters. Business plugins and plugin runtime excluded.

| Requirement | Implemented in this revision | Remaining acceptance |
|---|---|---|
| FM-01 | listing, open, create, rename, copy, cut/paste, same-volume move, explicit recycle and permanent delete, properties, group | actual recycle recovery; physical cross-volume test; link/cloud/ACL/ADS handling; open-with and system properties |
| FM-02 | native multi-select, Ctrl+A, selection restore model | marquee, pattern/type selection UI, identity across rename, full accessibility |
| NAV-01 | editable relative/absolute path, back/forward/up, copy full path | breadcrumbs, completion, recent suggestions, path localization |
| NAV-02 | tabs model, native tab chooser, new/close/restore tabs, new windows | drag/reorder/pin UI, disk session recovery, multi-window clipboard protocol |
| NAV-03/04 | not implemented | dual-pane and Miller columns |
| VIEW-01/02 | owner-data list, details/list, sorting, filtering, per-tab in-memory directory state | grid and gallery, persistent per-directory settings |
| FM-03 | known folder/drive sidebar | home, favorites, recent files, startup preferences |
| SYS-03 | CF_HDROP read/write, Preferred DropEffect, path clipboard, inbound WM_DROPFILES | full OLE drag source/drop target, external cut completion notification |
| HIST-01/02 | bounded in-memory operation records, identity-checked undo for same-volume move / empty creation | persisted history, redo, copy/recycle restoration |
| UI-01/02 | Win32 validation shell, separate directory/task workers, virtualized list, task status | final UI framework benchmark, three shapes, style/localization, complete keyboard/accessibility and responsive behavior |
| SAFE-01 | no replace, source stamp revalidation, explicit permanent confirmation, cancellation between items | adversarial TOCTOU, crash recovery, long-running per-file cancellation, metadata matrix |
| Plugin runtime | intentionally excluded | later stage |

This is an engineering alpha, not a claim that S1 or the full PRD has passed. Tests and real Windows UI/volume validation are independent acceptance gates.
