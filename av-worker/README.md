# FileStudio AV worker

Independent one-shot local audio/video tool for the official.media plugin.
Uses the installed Windows Media Foundation engine through Windows.Media.Core,
Windows.Media.Playback and Windows.Media.Transcoding. No FFmpeg executable or
additional codec is installed, bundled or required by the product.

## Build / deployment

From the repository root, use the same pinned .NET 8 SDK and NuGet cache as
the WinUI and image/PDF worker projects:

```powershell
$env:NUGET_PACKAGES = "$PWD\winui\.tools\nuget"
$env:DOTNET_CLI_HOME = "$PWD\winui\.tools\cli-home"
$sdk = "$PWD\winui\.tools\dotnet-8.0.428\dotnet.exe"
& $sdk restore av-worker/FileStudio.AvWorker.csproj -r win-x64
& $sdk publish av-worker/FileStudio.AvWorker.csproj -c Release -r win-x64 -o av-worker/publish --no-restore
python av-worker/smoke.py --worker av-worker/publish/file-studio-av-worker.exe --ffmpeg "D:\Program Files (x86)\ffmpeg\bin\ffmpeg.exe"
python native-bridge/tests/av_smoke.py --ffmpeg "D:\Program Files (x86)\ffmpeg\bin\ffmpeg.exe"
```

The complete self-contained publish directory must be deployed as
`av-worker/` beside `file_studio_native.dll`. Do not merge its runtime DLLs
into the WinUI or existing image/PDF worker directories. The native bridge
must register the separate official.media `av` unit and routes before the ABI
test. Its reservation is 96 MiB estimated, not measured memory; it has
OnDemand policy and zero idle retention. Published output was about 99.6 MB
uncompressed, 189 files, using the local SDK.

The FFmpeg argument in these test commands refers to an **already installed**
trusted executable solely for generating a synthetic H.264/AAC test clip.
The locally installed Gyan essentials FFmpeg 8.0.1 build enables GPL and
version3. It is not shipped or invoked by the production module; no download,
installation, or GPL redistribution is performed. A CI environment must
explicitly provision fixture generation or supply a suitable fixture.

## ABI

The native adapter is `native-bridge/src/av.rs`. Add `mod av`,
`Work::Av(av::AvPlan)`, `av::UNIT` and the three `av::COMMANDS` to the
existing official.media manifest. The AV worker has a separate
`av::available()` installation check, independent of the image/PDF worker.

| ABI op | Fields | Returns |
|---|---|---|
| media_av_inspect | path | container, durationMs, bytes, audio[], video[], timedMetadataTracks |
| media_prepare_av | path, target, operation: convert or extract, format: wav or m4a, allowReencode: true, allowVideoLoss: true for extract | token, target, media, output, warnings |
| execute | token | normal journaled records |

The `convert` operation is audio-only input conversion, while `extract`
requires a video with an audio track. Target extension must correspond to
the requested format and the file must not exist. Format `m4a` means AAC in
MP4; `wav` means PCM WAVE. Both use Windows Medium preset, with re-encoding
forced and hardware acceleration disabled. Actual sample rate, channel
count and bitrate can change. No lossless remux is promised.

Audio track fields: codec, channels, sampleRate, bitrate, bitsPerSample.
Video track fields: codec, width, height, bitrate, frameRateNumerator,
frameRateDenominator. A bitrate of zero or a zero denominator must be
displayed as unavailable rather than fabricated. Container "mp4" includes
M4A. Duration is the engine's reported timeline, not a frame-exact duration.
Prepare returns an expected duration and explicit re-encoding/loss warning.
Worker validates generated audio by reopening it and checking track count,
container and duration (500 ms or 5% tolerance, whichever is larger).
Re-encoding may add padding. Do not present the expected duration as an
exact output guarantee.

The worker uses a private EOF-framed UTF-8 JSON request and returns exactly
one JSON envelope, `{ok:true,data:{...}}` or `{ok:false,error,hresult}`.
Operations are inspect and convert. Host supplies its own staging payload
as output; no command-line executable, FFmpeg options, user-defined codec
arguments, URLs or arbitrary command strings are accepted.

## Limits and trust boundary

* Only physical ordinary local fixed-drive files/directories, including
  validation of ancestors. No UNC/mapped network drives, reparse points,
  offline placeholders, alternate streams or playlists. File streams are
  supplied directly to Windows APIs; no URL-based media source.
* Content allowlist: ordinary RIFF/WAVE PCM/IEEE float and conventional
  self-contained ISO BMFF with H.264 (avc1/avc3) and MPEG-4 audio (mp4a)
  sample entries. Structural bounded preflight rejects fragmented/reference
  movies, known protected sample entry types, non-self-contained or external
  data references, and other sample-entry codecs. This is a deliberately
  limited compatibility filter, not a complete adversarial file validator.
* Source limit 512 MiB. Conversion limit ten minutes; exactly one audio
  track, at most one video track, no timed metadata tracks, mono/stereo
  up to 96 kHz, video up to 4096 pixels per side and 8.4 MP. Inspect can
  return other track counts within bounded limits without offering conversion.
* Host starts the trusted worker with pipes and assigns a Windows job before
  sending the request: one process, 512 MiB process/job commit limit, kill
  on job close. Request 128 KiB, response 1 MiB, wall time 120 seconds.
  Polls stage size and terminates above 256 MiB; validates final size again.
  This is a polling/post-encoding disk bound, not an atomic disk quota.
  Cancellation kills and waits for the worker.
* Host verifies source identity stamp at prepare and execute, keeps
  read-only handles denying ordinary concurrent writes/delete while working,
  checks the target parent's identity and plugin generation, and uses tracked
  StagedOutput publication. Only new files are created, and partial results
  are not published. Direct standalone worker callers own any partial output
  cleanup. No hard claim of same-user race resistance.
* Job Objects are resource limits, not filesystem or network security
  sandboxes. The application provides no network/URL operation and rejects
  known media reference mechanisms; Windows codecs and system services still
  run in the user's OS security context. No independent socket/firewall or
  AppContainer boundary is implemented. Codec availability and behavior depend
  on the OS installation (including Windows N or missing codecs).

## Validation and unimplemented work

Local Release build and published worker smoke pass: WAV PCM metadata;
H.264/AAC MP4 metadata with 320x180 at 25 fps; actual 16 kHz mono WAV -> AAC
M4A (local result 44.1 kHz stereo, 128 kbps); actual MP4 audio -> PCM WAV
(local result 44.1 kHz stereo with non-silent samples); source SHA-256
unchanged; output collision/acknowledgement, playlist and external-reference
rejection. The independent ABI smoke also passed against the integrated
Release DLL and deployed worker, including dormant/disabled unit behavior,
new-file journaled publication, source replacement and stale-token
rejection, destination collision, protected sample entry rejection,
actual active cancellation after a staging payload appeared, and zero
remaining staging directories or pending recovery records.

No video transcoding, frame extraction, MP3/FLAC/MKV/WebM/HEVC support,
encrypted media, multiple-track selection, subtitle/metadata preservation,
quality configuration, streaming, batch operation, GPU acceleration or
measured production peak memory is claimed. Broader support needs additional
engine/compatibility testing rather than exposing a catch-all media resolver.

References:
- https://learn.microsoft.com/en-us/uwp/api/windows.media.core.mediasource
- https://learn.microsoft.com/en-us/uwp/api/windows.media.transcoding.mediatranscoder.preparestreamtranscodeasync
- https://learn.microsoft.com/en-us/uwp/api/windows.media.mediaproperties.mediaencodingprofile
- https://learn.microsoft.com/en-us/windows/apps/develop/media-authoring-processing/transcode-media-files
