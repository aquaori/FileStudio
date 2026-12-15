# File Studio

Early Rust filesystem core, derived from the product's PRD v1.3. This milestone is an engine and command-line verification harness, not a desktop UI. No business plugins, background services, or third-party runtime dependencies.

```
cargo test --locked --offline
cargo build --release --locked --offline
target/release/file-studio.exe --help
```

Commands: list, stat, mkdir, touch, copy, move, rename, open, recycle, delete-permanent. The library additionally provides bounded directory enumeration, sorting/filtering, navigation history and multi-item copy/cut clipboard state.

Safety scope: no implicit overwrite; copy uses sibling staging and atomic no-replace publication on Windows/Linux; ordinary recycle requests fail safely until the system recycle adapter is implemented. Permanent deletion requires an explicit CLI confirmation; recursive deletion additionally requires an explicit flag. Directory mutation rejects links/reparse points and special files. Same-volume move only; cross-volume move fails rather than automatically copying/deleting source. This early engine copies regular file data, not complete Windows ACLs, ADS, sparse layout or timestamps. Concurrent hostile filesystem changes, crash recovery, case-only renames, UNC/device namespace edge cases and native recycle-bin integration are not yet certified. Do not use for valuable data without backup.

CI builds/tests on Windows/Linux and runs a release executable smoke test on Windows. A separate vendor-probe job tests Cargo vendoring and uploads the source dependency bundle; it is not a product dependency.

The desktop UI and all optional plugins are outside this milestone.
