# File Studio Core Alpha

Dependency-free Rust filesystem engine with a native Win32 verification desktop. No plugin runtime or business plugins. The current desktop is a functional test host, not the final PRD visual design.

## Build
```
cargo test --locked --offline --all-targets
cargo build --release --locked --offline
```

On Windows, launch `file-studio-desktop.exe`; `file-studio.exe --help` provides the CLI. Test with disposable files. Use the location field to navigate; the Name field supplies create/rename/group names. The desktop provides virtualized list browsing, selection, tabs, independent split panes, clipboard, copy/move/recycle, basic task status, history and undo/redo. Session persistence is opt-in and local. The native shell is currently English.

## Verified baseline
Commit 7409f6e7d3137548a506b299f2e529b0b302d7d4ac38f75c5e5b1a78f9e40286, [CI run 49679734865](https://github.com/aquaori/FileStudio/actions/runs/49679734865): Windows and Linux 16 tests each, release builds, Windows CLI and native-window smoke, actual CF_HDROP paste, tab/history and cross-pane copy, recycle-bin item count increase and directory move from C: to D:. Cancellation of an in-flight copy leaves no published partial destination.

Safety: no implicit overwrite; staged copy; Windows recycle adapter explicitly requests recycling on eligible local fixed disks; no automatic permanent deletion fallback. Cross-volume move verifies file data and named streams before attempting recoverable source recycling. Failure or cancellation can retain both copies. Undo/redo is conditional on identity and content guards; arbitrary recycle restoration is not implemented. Full ACL, hard-link, EFS, directory ADS, cloud/network compatibility and adversarial concurrent mutation are not certified.

See [acceptance ledger](docs/core-acceptance.md). This engineering alpha is not a complete S1/S2 release or production data-safety certification.
