# Official plugin host — implementation baseline

The dependency-free Rust core owns `plugins::Runtime` and `plugins::official::OfficialRuntime`. This is a trusted, statically linked host for official modules. It is not a public ABI, third-party package loader, or isolation sandbox.

## Lifecycle and resource contract

- All eleven official modules in the native DLL registry start disabled on a new profile. Reading manifests, commands and settings does not instantiate an engine, scan files, create plugin threads or start a service.
- Enabling a module changes persisted settings and exposes its declared commands. A foreground invocation acquires a typed lease; concurrent initialization is single-flight. Runtime generation, cancellation and admission checks reject stale or disabled work.
- Foreground, prewarm, predictive read, maintenance and scheduled triggers are distinct. Background/prewarm/predictive work requires the declared policy, explicit grants and a ready UI. The official modules shipped here do not autonomously schedule background work.
- The host supports bounded engine/job admission, estimated memory reservations (not measured memory), idle eviction, pressure-sensitive reaping, cancellation and shutdown. The default budget is 4 engines, 4 jobs and 96 MiB of **estimated** engine reservations. Real process-tree memory must be measured separately.
- Disabling closes admission before draining work; no new factory can run. Active jobs cooperate with cancellation, and completed filesystem mutations still produce their real outcomes. Shutdown does not reset enabled preferences.
- The host has no autonomous housekeeping thread. UI/host integration calls `reap`; an idle timer and OS pressure signal integration remain necessary for future costly warm engines.

## Native DLL registry and shipped capability boundaries

| ID | Real capability | Boundary |
|---|---|---|
| official.storage | Recursive logical-size aggregation, immediate-child totals, largest files, omissions, verified duplicate groups and empty directories | Logical size is not disk allocation; no automatic cleanup/delete |
| official.search | Explicit scope filename search and persistent SQLite FTS5 filename index, incremental refresh | No autonomous full-disk crawl or content indexing |
| official.compare | Two-directory relative-path comparison, optional actual content verification | Inspection only; no sync, no automatic overwrite |
| official.shelf | Persisted file references, identity deduplication, unavailable/replaced detection | One reference collection; removal never deletes the file |
| official.batch | Explicit rename pairs, collision/overlap checks, preview then journaled execution | No cyclic/two-phase rename or all-or-nothing transaction |
| official.archive | Separate Rust ZIP worker, member enumeration, integrity test, create/extract, staged publication | ZIP only; no encrypted, multipart, 7z/TAR/RAR support |
| official.locks | Restart Manager diagnosis of registered file resources, process information | Not exhaustive handle enumeration; no forced process termination |
| official.apps | Read-only installed desktop application registry inventory | No uninstall or residue deletion |
| official.organize | Persistent collections, labels/references and workspaces | Does not relocate referenced objects automatically |
| official.media | Isolated Windows image/PDF and AV workers; metadata, raster conversion/resize/rotate, PDF page export, PCM/AAC conversion and H.264/AAC audio extraction | Single-frame images; no PDF structural editing, Office editing, video transcode or universal codecs |
| official.developer | Bounded local Git status/branch, canonical path/URI and shell argument references, explicitly launched system terminal | Trusted installed Git only, no network or Git mutations; restrictive repository preflight |

The transfer queue is an always-available core service rather than an opt-in plugin. Archive, media and AV outputs use guarded temporary staging, cancellation and no-overwrite publication. Worker processes are launched only on demand, with Windows Job Object resource limits and termination on job close. Git execution also uses a bounded job. These controls are not an OS filesystem/network sandbox. Media uses Microsoft Windows codecs; FFmpeg is used only to generate the small synthetic test fixture, and is not shipped or needed at runtime.

All writes go through the same operation guard/journal as core actions. Scans are bounded, cancellable and refuse direct reparse roots, link traversal and filesystem crossing under ordinary stable filesystem conditions. A complete adversarial race-proof sandbox is not claimed. Incomplete comparisons label unmatched rows uncertain; metadata equality is not content equality.

## Validation and remaining work

`cargo test --locked --offline --test plugins` covers disabled/dormant zero initialization, dependency rules, grants, pressure, single-flight, disable races, retry, shutdown, real filesystem results and rename/shelf identity guards. Thirteen plugin tests pass locally. Native ABI tests `smoke.py`, `queue_smoke.py`, `media_smoke.py`, `av_smoke.py`, `developer_smoke.py` exercise actual installed Windows components, fixtures and mutations. Disabled/dormant state is checked through the real DLL; startup with plugins disabled has no worker children. Stable extension ABI, stronger OS isolation, per-plugin UI policy tuning, automated OS pressure/idle scheduling and complete lifecycle resource benchmarks remain open. Capability coverage is partial against PRD v1.3; a registered plugin is not evidence that all its requirements are complete.
