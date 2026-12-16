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

## Iteration 4 — local Windows development, 2026-12-16

PRD v1.3 restored as `docs/PRD-v1.3.md`. Local `cargo test --locked --offline --all-targets` passed 31 core + 11 plugin tests; release build passed. Real C: to D: move of a disposable directory containing both a file ADS and directory ADS, byte/stream verification, exact recycle restore and post-restore verification passed. The native Win32 smoke first failed with clipboard access denied; bounded OS-lock retry was added and a second run passed create/rename, CF_HDROP paste, tabs/history, independent split panes, cross-pane copy and visible selection restoration. This is local evidence, not a newly completed GitHub CI run.

| Area | New implementation/evidence | Remaining |
|---|---|---|
| FM / SAFE | Immutable transfer preflight with reject/skip/keep-both; recheck source and destination identities; guarded group creation; real cross-volume directory ADS preservation; tree snapshot before recycle | Explicit safe overwrite/recovery, ACL/EFS/cloud/network/link compatibility, adversarial filesystem races, fault injection |
| NAV / VIEW | Bound history and tab count; shared incremental scanner and cancellation/omission reporting | Identity-based selection through external rename, all-window persistence, full drag/drop matrix, complete views and selection UX |
| HIST | All prepared and batch rename mutations share journal and per-item outcome reporting | Cross-session undo, crash/power-loss experiments, recovery UX |
| PLUG / WARM | Static official manifest registry; disabled zero factory activation, leases/generations, single-flight, grants, budget/pressure, shutdown; five actual initial modules | External isolation, scheduler integration, actual memory budgets, remaining PRD modules |
| UI | Separate Tauri/Fluent UI React candidate; root Win32 verification shell remains | Final framework acceptance depends on real process-tree metrics and UI feature/accessibility parity |

The base kernel is strengthened and suitable for further integration, but the full P0 product acceptance is not closed. See `docs/plugin-runtime.md` and `docs/ui-framework.md` for implementation details and measurements.

## Iteration 5 — formal WinUI and native DLL, 2026-12-16 (local)

WinUI 3 is the selected product UI; Win32 and Tauri remain comparison baselines. Rust 35 core + 13 plugin tests passed before the per-item queue checkpoint extension. Native ABI tests, including queue/media/AV/developer, passed locally. The previous remote CI revision above does not certify these changes.

| Requirement | Local evidence | Remaining |
|---|---|---|
| FM-02 | Native identity selection capture/restore; external rename recovered, replacement excluded; native-6987dd6e | across-page/large selection, marquee, checkbox/invert, every action path |
| NAV/VIEW | Three formal shapes, 256-item snapshot pages, organization, tabs, split | full view/session/layout persistence and DPI/accessibility matrix |
| SYS-03 | Actual XAML StorageItems Copy receipt; WinForms bidirectional and Explorer outbound, native-a638bb20 and native-534286ed | Explorer inbound dedicated test; directories, multiple selection, cancel, move semantics |
| TR-01/02 | FIFO, confirmation, skip/keepBoth, late conflict isolation, pause/resume/cancel, concurrent browsing, staged cleanup | complete lifecycle, device waiting and conflict center |
| TR-03 | Persistent queue and nonmodal task center with history/recovery, current-file progress; native-f773ea2e and native-b705b5b9 | aggregate byte progress, scheduling and resource policy |
| TR-04/05 | SQLite v3 durable admission before mutation; result after journal; real process exit with 180 items, 177 never-started explicitly requeued, prior results excluded; failed regular-file retry checks original manifest, absent target, no pending journal or staging; collision refused; native-b705b5b9 | byte-offset resume, uncertain item reconciliation, full conflict resolution, power-loss/device matrix |
| PLUG/WARM | Eleven registered official modules, real ZIP, FTS name index, duplicate/lock/app/organization/image/PDF/AV/developer operations | complete PRD features, warm pool, background authorized indexing, stronger isolation |
| Picker | save-existing confirmation, folder/path/cancel plus open; native-6987dd6e | explicit caller integration, multiple open, native fallback; no supported system-wide replacement |
| UI/A11Y | Three shape screenshots, first-run, dark/minimum, F2, 125% DPI; native-6987dd6e | mature design, full keyboard/screen-reader/DPI validation |
| PERF | Six native DLL runs, 464–707 ms HWND, 892–1108 ms UIA, 69.79–74.37 MiB private commit, 162.36–166.58 MiB summed WS | **50 MB/500 ms targets not met**; strict cold p95 and all profiles/worker peaks missing |

Queue retry is conservative: source identity/metadata stamps are not full content hashes; no uncertain mutation is replayed. No automatic overwrite or source deletion is introduced. Reports and PNG captures are local generated artifacts under `winui/test-results/`; CI must reproduce them.

Directory view preferences (VIEW-01/02): per-directory view, sort/direction, hidden flag and three icon sizes persisted, bounded to 128 records, independent of picker and selection authorization. Actual folder switching, restart, 134-to-182 px icon row size change, sorting, hidden flag and reset passed in `native-16de4958`. Column widths, scroll and full session restoration remain.

External Picker caller: actual Windows PowerShell adapter launched the dedicated executable with Unicode/space/ampersand paths, returned two selected files, returned a new save name without writing it, cancelled and timed out with caller result cleanup. `native-bc3d175b` passed. Timeout only closes/terminates the caller-owned process. System-wide picker substitution remains unsupported.

Full requirement-ID coverage: [PRD acceptance matrix](prd-acceptance-matrix.md), 114 unique IDs checked against §26.1.

Session settings (NAV-02): home, specified directory or previous normal-close session; opt-in restore of tab/pane paths, active tab/pane, filter and bounded navigation history. No persisted selection authorization or operation confirmation. UNC restores are deferred until explicit connection. Private browsing disables new directory-view/session persistence and automatic session restore. Actual two-tab, distinct split locations, active tab and private startup passed in `native-6ed09325`; network/disconnected-device matrix, crash prompt, complete multi-window restoration remain.

## Iteration 6 — integrated Windows implementation and evidence

- Transfer: committed/staged bytes for regular copies, including named streams; no fabricated denominator for directory/move. Confirmed FIFO batch snapshot; failure conflict center supports re-previewed keep-both and abandonment, excludes uncertain items. native-958e83c1; native-93810e2a individual queue case.
- Selection: checkbox, invert, clear, loaded-all native-9c7c74e0; persisted path+identity fingerprint and first loaded page session import, replacement excluded native-93810e2a. No persisted mutation authorization.
- Picker: documented Windows App SDK path-only native fallback, open/save/folder/cancel individual cases native-93810e2a. System-wide replacement remains unsupported.
- Index: separate background and root grants, local fixed physical paths, durable periodic per-directory FTS reconciliation only after UI-ready; ABI increment/pause/revoke/restart and GUI native-756e1ea4. Not USN, event-driven or guaranteed real-time.
- PDF: PDFsharp locked license notices; extraction/reorder, rotation and merge preserve tested vector/text and source SHA-256, native-303a734c. Signature/complex-document fidelity not certified.
- Sync: fill-only local fixed roots, immutable preview, rechecked identity, no overwrite/deletion, journal and stop on late conflict. Actual ABI and GUI native-62708953 passed. Directory attributes use target defaults.
- Archive: ZIP/TAR/TAR.GZ independent Release worker and ABI passed including 27 abnormal fixtures; strict ordinary TAR subset, no links, PAX or GNU extension records. Plain TAR integrity is structural rather than content authentication. License inventory under archive-worker/licenses. Unified build and actual WinUI create/test/extract for all three formats passed in native-10aaa6b7.
- Performance: real 100,000 files, native-9c7c74e0: HWND 571ms, first row UIA 1109ms, page 149ms, filter 514ms, selection 51ms; whole snapshot private commit 112.93MiB, filtered 88.58MiB. OS cache uncontrolled; not strict cold p95. Startup and resource targets remain open.
- View: persistent column widths and bounded first-visible scroll anchor implemented and built. First UI driver failed at NumberBox focus; rerun native-10aaa6b7 passed (188 → 275 px, restart 275 px; scroll restored).

All requirement statuses remain conservative in the 114-ID matrix. Native-93810e2a includes individual successful cases but its complete run failed a later index UI driver action; subsequent native-756e1ea4 index/extended-plugin run succeeded.

Additional startup regression native-4e80c3b3 (two runs per shape, 125% DPI, uncontrolled cache): WinUI HWND 479–597 ms, list UIA 1005–1164 ms, whole process tree private commit 70.52–73.44 MiB, working set 163.52–166.11 MiB. Win32 baseline HWND 245 ms, private commit 11.72 MiB, working set 36.81 MiB; list UIA unavailable (not compared). No claim of 500 ms/50 MB compliance. Source and implementation commit 0568bb5b3bfb84b78770d5666c8bb23683fa62ba7bb9aeb9cd90939cc7e7cbb3 pushed; remote native CI run 49753534870, core 49753534549, Tauri 49753534853 initiated. See actual GitHub job conclusions rather than inferring success.
