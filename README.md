# File Studio — core desktop candidate

Dependency-free Rust filesystem engine, official plugin host and a native Win32 verification desktop. A separate Tauri 2 + Microsoft Fluent UI React candidate in `ui/` is the new visual implementation; final framework acceptance depends on measured resource use and full interaction parity. See `docs/PRD-v1.3.md` and `docs/plugin-runtime.md`.

## Build
```
cargo test --locked --offline --all-targets
cargo build --release --locked --offline
```

On Windows, launch `file-studio-desktop.exe`; `file-studio.exe --help` provides the CLI. Test with disposable files. More and Settings expose secondary commands, layout/view switching, favorites, history and session persistence. Ctrl+K searches commands, locations and currently loaded files. Ctrl+L edits the address. Local recent-history tracking and layout persistence are opt-in.

## Fluent desktop candidate (Windows)

```powershell
cd ui
npm ci
npm run desktop:build
node scripts/native-smoke.mjs
```

Executable: `ui/src-tauri/target/release/file-studio-ui.exe`. The first build requires Node.js, Rust/MSVC and the Windows WebView2 runtime. The native smoke uses disposable fixture data and an isolated app profile, and writes actual WebView2 screenshots plus a process-tree report under `ui/test-results/native/`. The legacy Win32 binary is preserved as a verification and picker fallback. No system default is changed.

## Verified executable revision

`c2060008917578866d2887dbbadea710851e9d8d5401c656339f8df1e28ae1cf`, [CI 49693225957](https://github.com/aquaori/FileStudio/actions/runs/49693225957).
- Windows: 24 Rust tests; Linux: 23 Rust tests; release builds on both.
- Windows actual native-window smoke, CF_HDROP clipboard, create/rename, tabs/history, split copy and visible selection restoration.
- External caller picker: open, save, folder, path and cancel integration.
- Windows recycle and exact item restoration; cross-volume directory move.
- Actual HWND screenshots: 12 PNGs in the windows-ui-captures artifact.
- 100,000 real files, five samples: median 0.370 ms first 256 items, 82.488 ms enumeration, 103.144 ms enumeration and sort, 3.058 ms in-memory filter. OS cache uncontrolled; UI rendering excluded.

The earlier performance run 49692833307 measured 98.087 ms median enumeration and sort. See [acceptance ledger](docs/core-acceptance.md) and [picker contract](docs/picker.md). This is not yet a complete PRD release or production data-safety certification.

Safety: no implicit overwrite; staged copy; no automatic permanent-delete fallback; unsupported cross-volume EFS/reparse/offline/hardlink cases fail closed. The local journal records intent before mutation and outcome afterward. Pending operations are inspection-only, never automatically replayed. Full metadata, links/cloud/network and adversarial concurrent mutation compatibility are not certified.
