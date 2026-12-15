# File Studio

Rust filesystem engine and Windows native validation desktop (Alpha). The Win32 shell is a functional verification host, not the final GPUI / Explorer / Finder / Studio visual design. No business plugins or plugin runtime are initialized or linked.

## Build
```
cargo test --locked --offline --all-targets
cargo build --release --locked --offline
```

On Windows, run `target/release/file-studio-desktop.exe` for the native desktop; `file-studio.exe --help` for the CLI. Use test files only. Name field supplies new file/folder, rename and group names. Native list view is virtualized, with independent directory and mutation workers; tabs, back/forward/up, sorting, filtering, selection, clipboard, file drop-in, basic task progress and history are provided. No outgoing OLE drag/drop or full shell clipboard protocol yet.

Safety: no implicit overwrite; staged native file copy; Windows IFileOperation explicitly requests recycling on local fixed disks. No automatic permanent-delete fallback. Cross-volume moves publish and compare the regular data tree before attempting recoverable source recycling. A failure may retain both copies. Non-default streams, ACL, directory metadata, hard-link topology and concurrent external changes are not fully certified. The source is never intentionally permanently deleted by the cross-volume fallback. Permanent deletion requires explicit confirmation; recursive deletion additionally requires explicit consent. Undo only applies to identity-checked same-volume moves and unchanged empty creations (recycling); not to arbitrary copies, cross-volume moves, or deleted items.

CI runs Windows/Linux library tests, Windows CLI smoke and hidden native-window smoke. Real interactive Windows 11, recycle bin behavior and actual distinct-volume moves must still be validated before production. UI currently English, no full PRD design/setting persistence, split/Miller views, outgoing OLE drag/drop or system association changes. The acceptance ledger records missing work.
