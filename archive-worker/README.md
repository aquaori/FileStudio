# FileStudio isolated archive worker

Real ZIP, TAR and gzip-compressed TAR operations, dispatched through the
existing official.archive plugin. The worker is a Rust executable; there is
no shell command, external archiver, automatic runtime installation, network
operation or new host ABI route. It only receives a bounded UTF-8 JSON object
on stdin, and returns one JSON envelope on stdout.

## Build and deployment

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
cargo build --release --locked --offline --manifest-path archive-worker/Cargo.toml --target-dir archive-worker/target/multiformat
cargo build --release --locked --offline --manifest-path native-bridge/Cargo.toml --target-dir native-bridge/target/archive-headless
Copy-Item archive-worker/target/multiformat/release/file-studio-archive-worker.exe native-bridge/target/archive-headless/release/
python native-bridge/tests/archive_formats_smoke.py --worker archive-worker/target/multiformat/release/file-studio-archive-worker.exe --dll native-bridge/target/archive-headless/release/file_studio_native.dll
```

The build initially fetched tar and filetime from crates.io successfully;
subsequent locked offline builds worked. Install the executable beside the
native DLL, as for the original ZIP worker. For distribution, include the
`archive-worker/licenses/` directory of original license/notice texts and
its locked graph inventory. Final packaging remains the responsibility of
the host build; this module does not modify the shared build/workflow/UI.

## Public ABI

All existing routes and one-use tokens are preserved.

| Operation | Request (in addition to op) |
|---|---|
| archive_inspect | path |
| archive_test | path |
| archive_prepare_extract | path, directory, optional mode (smart or folder), optional name |
| archive_prepare_create | paths, target, optional format (zip, tar, tar.gz), optional compression |
| execute | token returned by prepare |

Reading uses the bytes (standard ZIP magic, gzip magic followed by a valid
TAR stream, or a valid raw TAR stream), not the extension. No arbitrary
compression format is passed to a generic resolver. Creating infers
format from the case-insensitive target suffix: .zip, .tar, .tar.gz or
.tgz. If an explicit format is supplied it must agree. Defaults:
ZIP deflate (or store), TAR store, TAR.GZ gzip. Other combinations fail.
For extraction with smart mode and a single root, the existing single-root
publication behavior applies. For folder mode the fallback removes the
complete .tar.gz suffix, or the last suffix for other names. Existing ZIP
clients can continue sending the old request unchanged.

Metadata includes `format`, `count`, `logicalBytes`, `singleRoot`,
`rows`, `rowsTruncated`, and `integrity`. Rows keep
`name/directory/size/compressedSize`; TAR and TAR.GZ report compressedSize
as null rather than inventing per-member compressed sizes. The TAR stream
also reports expandedBytes including headers/padding. ZIP inspection
reads metadata; ZIP test/extract drains all file data and verifies member
CRC32. TAR inspection, test and extract stream the entire archive and
validate header checksums, declared lengths, both end blocks and zero-only
padding. TAR.GZ additionally drains gzip through its actual end to verify
CRC32/ISIZE and detect truncation. Plain TAR contains no standard per-file
content checksum: its test does not detect arbitrary same-length changes
to file data. None of these checks authenticate the author of an archive.

Creation previews include the existing source fingerprint, count, byte
total, rows and format. Worker creation rereads source stamps before and
after operation. ZIP reopens and verifies every member CRC; TAR/TAR.GZ
reopens through the mature readers, compares member names/types/sizes and
every output file byte against the actual read-guarded source, checks the
source stamps again, and returns sourceBytesVerified=true on success.
The host checks format/count/bytes, one-use token, plugin generation,
target parent identity, absence of target, and physical staged output
before journaled publication.

## Safety and compatibility boundaries

* `zip=9.9.0`, `tar=0.4.47`, `flate2=1.1.11` (zlib-rs backend)
  are exact pinned. TAR uses tar crate raw-entry iteration and writing,
  never its unpack APIs. Raw mode avoids hidden PAX/GNU extension path or
  size overrides. Supported TAR subset: ordinary file/directory records
  with strict Unicode portable relative paths; USTAR generation. GNU
  plain entries can be read when they meet the same constraints.
* Reject every link/hardlink/sparse/special device/FIFO, PAX local/global,
  GNU longname/longlink and unknown extension record. PAX archives
  (including some ordinary tool-generated archives with timestamp-only
  extensions), GNU long paths, non-Unicode names, dot path components
  (including the common leading ./), self-extracting ZIP, RAR, 7z,
  standalone non-TAR gzip, encrypted ZIP and split volumes are not
  supported. USTAR path representability is checked before creation.
* Portable member validation rejects absolute paths, drive/ADS colon,
  backslashes, '..', reserved Windows device names, trailing dots/spaces,
  duplicate entries, case conflicts and file/directory conflicts. Bounds:
  128 components, 255 UTF-16 units per component, 8192 UTF-8 bytes per
  name and 8 MiB aggregate name-node accounting.
* Host and worker only use available physical local fixed-drive paths on
  Windows. Check every ancestor for reparse/offline/recall flags; reject
  network/removable drives and link roots. Extraction uses a private empty
  staging directory, creates each directory component explicitly and
  revalidates canonical spelling to reject aliases/escapes. All output
  files use CreateNew; no overwrite or source deletion; no imported
  ACLs, extended attributes, ownership, modes, links or timestamps.
  Worker accepts only trusted host-provided local paths. Direct standalone
  callers must clean their private partial outputs on failure.
* 50,000 explicit entries, 1 GiB per regular member, 4 GiB total
  logical payload, 2 GiB physical archive input/output (writer itself
  enforces the output ceiling, including ZIP seek-back), 4 GiB + 64 MiB
  expanded TAR framing/padding. TAR creation preflights the exact
  uncompressed USTAR size. Existing ZIP per-member compression ratio
  guard and gzip aggregate expanded-stream ratio guard (1000x, after the
  16 MiB floor) reject potentially legitimate highly compressible inputs.
  Preview rows limited to 5,000; metadata is not the whole archive.
* Host resource Job: one process, 256 MiB process and job commit ceiling,
  kill on job close, wall time 600 s, 1 MiB request/16 MiB response.
  Cancellation kills and waits for the worker; partial output remains in
  the tracked stage and is removed by the existing staging mechanism.
  Windows Job Objects are resource controls, not a filesystem/network
  sandbox. Local malicious same-user races and parser vulnerabilities
  are not ruled out; source stamps are not cryptographic hashes.

## Dependency audit

The Windows x64 Cargo graph and original license files are in
`licenses/`. Actual downloaded tar 0.4.47 declares MIT OR Apache-2.0;
filetime 0.2.30 declares MIT/Apache-2.0; flate2 1.1.11 already in the
ZIP graph declares MIT OR Apache-2.0; zlib-rs 0.6.10 declares Zlib;
existing zip 9.9.0 declares MIT. No new native library, GPL archiver,
runtime download or shell invocation. Cargo.lock fixes checksums and
versions; default tar xattr feature is disabled. Package-provided notices
for all resolved Windows x64 dependencies, including build/proc macro
dependencies, were copied from the registry packages (54 files,
279,591 bytes including inventory). This is a license inventory, not a
formal security or redistribution certification.

## Recorded validation

The independent Windows Release worker and Release bridge compiled.
The standalone/ABI smoke uses Python stdlib tarfile, gzip, zipfile as
fixture and output oracles; real Unicode nested files, empty directories,
byte equality, original SHA-256 unchanged, smart/folder targets and .tgz
creation. 27 malformed/unsafe fixtures cover traversal, absolute/drive/
ADS/device names, backslashes, trailing dot/space, links, FIFO,
case/duplicate/type conflicts, PAX and GNU long records, corrupt TAR
header, missing terminator, truncation/trailing data, oversized member,
gzip CRC/ISIZE/truncation, non-TAR gzip and expansion ratio. The ABI
test also exercises disabled plugin, one-shot plans, target collision,
changed source and archive, replaced output parent, disabled generation,
actual cancellation after a tracked payload exists, and zero stage or
recovery residue. No GUI, unified build or new shared route was used.
