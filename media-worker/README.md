# FileStudio media worker

One-shot Windows x64 helper; no GUI, network service, background scheduler or resident media engine. Uses .NET 8 Windows SDK projections, Windows Graphics Imaging (WIC), Windows.Data.Pdf and PDFsharp 6.2.4 for PDF page import/structure editing. The native bridge locates the installed worker beside its own DLL under `media-worker/` and uses the existing official-plugin lease, cancellation and journal machinery.

## Build and verification

From the repository root (the project-local SDK and NuGet cache are reused):

```powershell
$env:NUGET_PACKAGES = "$PWD\winui\.tools\nuget"
$env:DOTNET_CLI_HOME = "$PWD\winui\.tools\cli-home"
$sdk = "$PWD\winui\.tools\dotnet-8.0.428\dotnet.exe"
& $sdk restore media-worker/FileStudio.MediaWorker.csproj -r win-x64 --locked-mode
& $sdk publish media-worker/FileStudio.MediaWorker.csproj -c Release -r win-x64 -o media-worker/publish --no-restore
& ./media-worker/smoke.ps1 -Worker ./media-worker/publish/file-studio-media-worker.exe
python native-bridge/tests/media_smoke.py
python media-worker/pdf_structure_smoke.py --worker media-worker/publish/file-studio-media-worker.exe
python native-bridge/tests/pdf_structure_smoke.py
```

The ABI tests require the integrated Release native DLL and its adjacent installed worker folder, as deployed by the WinUI build script. Copy the whole self-contained publish directory; don't mix its runtime DLLs with the WinUI runtime. The current local structure-editing publish was 208 files / 101,839,282 bytes (uncompressed), including third-party notices; the previous publish was 189 files / 99,572,367 bytes. Neither is a resident-memory figure. Requires Windows 10 version 2004 (19041) or newer and the relevant system codecs; only the actual local Windows installation has been exercised. The two structure tests require an independently installed PyMuPDF for synthetic fixtures and validation; it is not used or distributed by FileStudio.

## Native ABI

Manifest: `official.media`, unit `worker` (OnDemand, estimated reservation 64 MiB, idle retention 0); disabled by default. Commands:

| Request `op` | Fields |
|---|---|
| `media_image_inspect` | `path` |
| `media_pdf_inspect` | `path`, optional zero-based `page` (default 0) |
| `media_prepare_image` | `path`, new `target`, `format` = png/jpeg/bmp/tiff, optional `width`/`height` in EXIF-oriented coordinates **before** additional rotation (default source dimensions), `rotation` = 0/90/180/270, `allowMetadataLoss:true`, `allowAlphaLoss:true` for JPEG/BMP |
| `media_prepare_pdf` | `path`, new PNG `target`, optional zero-based `page` (default 0), optional `width` (default 1024; height computed by page aspect ratio) |
| `media_prepare_pdf` | `action:"extract"`, `paths:[one PDF]`, `pages:[zero-based distinct page indexes in output order]`, new PDF `target`, `allowDocumentLoss:true` |
| `media_prepare_pdf` | `action:"merge"`, `paths:[2–16 PDFs in output order]`, new PDF `target`, `allowDocumentLoss:true`; no pages/rotation |
| `media_prepare_pdf` | `action:"rotate"`, `paths:[one PDF]`, optional `pages:[distinct zero-based indexes]` (absent = all), `rotation:90|180|270` clockwise relative to existing rotation, new PDF `target`, `allowDocumentLoss:true` |

Prepare returns `{token,target,media,output:{format,width,height},warnings}`. The existing `execute` operation consumes the token. Image metadata includes raw and oriented dimensions, frame count, DPI, pixel/alpha format, bytes, animation status and conversion availability. PDF metadata includes page count, selected page dimensions in DIPs, rotation, bytes and password-protected flag for documents that can be opened. Explicitly do not interpret the absence of signature information as unsigned.

For structure editing the prepare reply instead has `output:{format:"pdf",pages,action,rasterized:false}` and `media:{format:"pdf",action,sourcePages,pages,inputBytes,engine}`. Source order is explicit; rotation retains the original page order and modifies only the selected pages. Extracting successive subsets provides a manual split workflow; there is no multi-output split transaction. The existing one-use `execute {token}` publishes exactly one new PDF through tracked staging.

The private worker accepts one UTF-8 JSON object on stdin, EOF-delimited, and emits exactly one JSON object on stdout: `{ok:true,data:{...}}` or `{ok:false,error,hresult}`. Its operations are `image_inspect`, `image_convert`, `pdf_inspect`, `pdf_render`, `pdf_structure_probe` and `pdf_structure_edit`; generation requires an `output` path instead of the public ABI's `target`. The host supplies only its private staging payload. This is not a public IPC or untrusted caller API.

## Safety and compatibility

- Input must be an available regular file; no automatic hydration, leaf reparse point or offline read. Host validates source stamp and target parent identity, plugin generation, target extension and absence, output dimensions/format/size, then calls tracked StagedOutput publication. Existing targets are never overwritten. Worker opens source read-only with sharing for readers and output using CreateNew. Worker reopens generated stream with WIC to verify real output dimensions/format. Failed/cancelled work is cleaned by the host; direct CLI callers own partial output cleanup.
- Windows Job Object: kill on close, one process, 512 MiB process/job commit limit, 120-second wall time; bounded 128 KiB request and 1 MiB response. Process is assigned before JSON is delivered. Host handles stdin/stdout concurrently, kills and waits on cancellation or timeout. Job object provides resource limits, not a filesystem/security sandbox. The 64 MiB admission reservation is an estimate; no claim of 64 MiB measured memory.
- Input cap 256 MiB, generated output cap 128 MiB (checked before publication), conversion/render max 16 MP and 16384 pixels per side, PDF max 10,000 pages. Output-byte bound is post-encoding, not a preallocation/quota guarantee.
- Image conversion re-encodes pixels to 8-bit sRGB at 96 DPI, normalizes EXIF orientation, drops original EXIF/ICC/other metadata, and requires acknowledgement. JPEG/BMP flatten on white with separate acknowledgement. PNG/TIFF preserve alpha in the tested cases. WIC Fant scaling/rotation; no crop, quality tuning, OCR or batch conversion. Recognized single-frame PNG/JPEG/BMP/TIFF/GIF are conversion candidates; actual codec errors are returned. GIF/TIFF multi-frame input is rejected; APNG chunks are independently detected because WIC may expose only the default frame. Unknown codec metadata may be inspectable but conversion is disabled; no WebP/HEIF/RAW or animated conversion promises.
- PDF raster export: exports a single page. Password-required files are rejected with an engine error; password entry and signature validation are not implemented. Exporting a PNG does not rewrite the source PDF or validate its signatures; interactive content is flattened to what the system renderer draws.
- PDF structure editing: PDFsharp imports existing page objects, not raster images. Uses fixed local drive paths with ancestor checks; refuses reparse/offline/remote paths, duplicate file identities (including hard links), and existing targets. Limits: 16 documents, 1,000 combined pages, 128 MiB combined source bytes, 128 MiB output, 500,000 visited PDF objects, 14,400 points per side. Worker reopens the result with PDFsharp and checks page count, media-box width/height and rotation. Host holds read-sharing handles denying ordinary writes and deletion for all sources during preflight and execution, revalidates each source stamp and the target parent and generation before publishing. Stamp is identity/size/time, not a content hash or an adversarial-race proof.
- Structure edits deliberately reconstruct a new document catalog and require acknowledgement that document-level metadata, bookmarks and other document-level features are not preserved. Detected forms, annotations (including links), signatures, embedded files, active actions, external stream references, tagged structure and optional content/layers are rejected rather than silently preserved/dropped. Object-graph screening is a conservative compatibility filter, not a complete malware scanner or digital-signature validator. Unusual fonts, transparency, color profiles, crop boxes and other features have not received a comprehensive fidelity certification; no claim of byte-for-byte equivalence. The Job is not an OS-level network or filesystem sandbox.
- Encryption rejection uses Windows.Data.Pdf and a check of PDFsharp's parsed trailer. PDFsharp v6.2.4 clears its active encryption state during import, so `SecuritySettings.IsEncrypted` alone is insufficient; Windows.Data.Pdf can also recognize some encrypted files with empty user passwords as openable. The worker reads the pinned library's internal Trailer property via reflection and refuses /Encrypt; incompatible library internals fail closed. The upstream implementation was reviewed at tag v6.2.4 (PdfReader.OpenFromStream, PdfTrailer.Finish). No password input or retry is exposed. The check is version-specific and must be regression-tested before dependency upgrades.
- All output uses CreateNew inside a tracked stage; host polls the byte cap during worker execution, also checks actual size at publication, and cancels/kills on excess. This is not a hard atomic disk quota.
- Local FFprobe is 8.0.1 Gyan essentials, and actually identified a synthetic 1s WAV as PCM s16le, 8 kHz mono, 128 kbps. Local build enables GPL and version3; not bundled, no media probing command advertised. A future explicit, versioned FFprobe installation could run as the sole child in its own job (avoid spawning it through this single-process C# worker), restrict allowed protocols/input formats, cap output and review distribution/codec licenses first.

## Recorded validation

Release build and self-contained publish succeeded. Published worker smoke passed real PNG/JPEG/BMP/TIFF encoding, 90° rotation and dimensions, PNG/TIFF alpha and corner color, source hash and overwrite protection, explicit acknowledgements, limit checks, 2-frame GIF and APNG rejection, EXIF-oriented JPEG normalization, two-page PDF metadata, real red rectangle raster at 200×100, out-of-range page, corrupt PDF, AES-128 password-required PDF rejection. Native ABI smoke passed the disabled/dormant gate, real conversion/render, one-use token, collision introduced after preview, source mutation and plugin disable invalidation, actual cancellation after 16 MP conversion staging payload existed, journalled publication and recovery count zero. These are local functional tests, not comprehensive codec interoperability, peak memory or adversarial sandbox certification.

Structure edit candidate: independent Release worker and headless Rust Release DLL built successfully. Independent PDF test verified exact text order, vector drawings and rotation for extraction/reordering, merge and rotation, with original SHA-256 hashes unchanged. Twelve real encrypted fixtures (RC4-40, RC4-128, AES-128, AES-256 with owner-only, both empty, and user/owner passwords) were refused. The structure ABI smoke passed disabled/dormant gating, hard-link duplicate identity refusal, changed secondary source and output parent, collision, stale token, disabled generation, cancellation after the tracked stage appeared, and recovery count zero. Existing `media_smoke.py` also passed against the independent candidate. No GUI or unified build was performed by this worker.

## Dependency licensing

PDFsharp 6.2.4 is exact-pinned in the project and the transitive graph/content hashes are locked by `packages.lock.json`; RestoreLockedMode is enabled. The actual package's nuspec and upstream tag LICENSE declare MIT. Microsoft.Extensions.DependencyInjection.Abstractions 8.0.2, Microsoft.Extensions.Logging.Abstractions 8.0.3 and System.Security.Cryptography.Pkcs 8.0.1 declare MIT in their downloaded packages. The official tagged PDFsharp license and package-provided Microsoft LICENSE/THIRD-PARTY-NOTICES are copied into the published worker. NuGet restore completed without vulnerability warnings at the time of this check; this is not a guarantee of absence of vulnerabilities. No silent runtime installation; do not auto-upgrade across license or API changes. The existing .NET runtime notices and final product redistribution review remain required.
