# Core acceptance ledger — PRD v1.3, iteration 3

Verified code revision c2060008917578866d2887dbbadea710851e9d8d5401c656339f8df1e28ae1cf, CI 49693225957. Windows 24 tests, Linux 23 tests; vendor probe, release builds, native GUI smoke, picker, recycle/cross-volume integration, real directory benchmark and screenshot capture all successful. Business plugins and plugin runtime remain excluded. "Implemented" means code exists, not every interactive case is certified.

| Area | Implemented / evidence | Remaining acceptance |
|---|---|---|
| FM-01 | basic create/open/rename/copy/move/delete/properties; confirmed exact recycle restore; verified cross-volume directory move | broader link/cloud/network/ACL/ADS/EFS/hard-link compatibility and system properties |
| FM-02 | native multi-select, invert/type/extension/pattern selection; visible selection restore exercised in native smoke | reliable checkbox selection (unsafe incomplete control removed), selection identity after rename, marquee and accessibility |
| NAV-01 | clickable breadcrumbs, editable address, Shell path completion, back/forward/up, file location and path copy | exhaustive path/UNC and keyboard/accessibility testing |
| NAV-02 | tabs, pin/group/duplicate/reorder, drag and acknowledged cross-window transfer, saved layouts | actual mouse drag/cross-window integration acceptance, all-window persistence and transfer privacy hardening |
| NAV-03/04 | independent panes, side-by-side/stacked, ratio/maximize, cross-pane copy/move, persisted split layout, Miller columns | complete mouse/keyboard/DPI resize and column interaction validation |
| VIEW-01/02 | virtualized details/list, grid, local-image thumbnail/gallery, basic Quick Look, per-tab directory state | full view customization, persistent per-directory column widths/icon scale, broader preview integration |
| FM-03 | home, favorites, recent locations/files, startup preferences | full customized homepage and comprehensive first-run flow |
| SYS-03 | real CF_HDROP paste, copy/move clipboard and incoming drops, native outgoing copy drag | full OLE drop target/move semantics, real interactive drag matrix, external cut completion |
| HIST-01/02 | operation history, guarded undo/redo, durable intent/result journal, pending inspection, actual selected recycle restoration | cross-session undo chain, crash/power-loss fault injection, interactive recovery validation |
| UI-01/02 | Win32 shell with Explorer/Finder/Studio modes, command palette, partial Chinese translation; 12 actual Windows screenshot scenes | final GPUI/high-fidelity UI, full localization, accessibility, high-DPI and interactive Windows 11 acceptance |
| SAFE-01 | no overwrite, guarded copy/move, cancellation, verification, preflight rejection of uncertified cross-volume source features | adversarial TOCTOU, metadata matrix, fault injection and product-grade data safety |
| PERF | real 100k-file benchmark, 5 samples, median sorted enumeration 103.144 ms; first 256 0.370 ms; in-memory filter 3.058 ms | cold startup, memory, actual first paint and end-to-end responsiveness budgets |
| Picker | app-owned open/save/folder/path UI and caller contract, real integration tests | system-wide global replacement not supported by documented Windows interface; unrelated third-party apps require explicit integration; interactive conflict and accessibility tests |
| Plugin runtime | intentionally excluded | later stage |

Artifacts: [verified run](https://github.com/aquaori/FileStudio/actions/runs/49693225957). Do not use the candidate as sole manager of valuable data. Not a complete PRD acceptance claim.
