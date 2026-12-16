[CmdletBinding()]
param([switch]$InstallSdk, [switch]$SkipRestore)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$sdk = Join-Path $root '.tools\dotnet-8.0.428\dotnet.exe'
if (!(Test-Path -LiteralPath $sdk)) {
    if (!$InstallSdk) { throw 'Run scripts/build.ps1 -InstallSdk to install the project-local .NET SDK.' }
    $toolsDir = Join-Path $root '.tools'
    New-Item -ItemType Directory -Force $toolsDir | Out-Null
    $zip = Join-Path $toolsDir 'dotnet-sdk-8.0.428-win-x64.zip'
    $sha512 = 'cce1dc5cfb2c5b73ddd9d3658f6009deb85be3a58dbec44a6dfe3910bb32b044ad2fc6bb28c77aded70c73270a204d207fe790dcb82ffca6c7b42c1335b51c21'
    if (!(Test-Path -LiteralPath $zip) -or (Get-FileHash -LiteralPath $zip -Algorithm SHA512).Hash.ToLowerInvariant() -ne $sha512) {
        curl.exe -L --fail --retry 2 --connect-timeout 15 -o $zip 'https://dotnetcli.blob.core.windows.net/dotnet/Sdk/8.0.428/dotnet-sdk-8.0.428-win-x64.zip'
        if ($LASTEXITCODE -ne 0) { throw "SDK download failed: $LASTEXITCODE" }
        if ((Get-FileHash -LiteralPath $zip -Algorithm SHA512).Hash.ToLowerInvariant() -ne $sha512) { throw 'SDK checksum mismatch' }
    }
    Expand-Archive -LiteralPath $zip -DestinationPath (Split-Path -Parent $sdk) -Force
}
$env:DOTNET_CLI_HOME = Join-Path $root '.tools\cli-home'
$env:NUGET_PACKAGES = Join-Path $root '.tools\nuget'
$env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
$env:DOTNET_NOLOGO = '1'
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
cargo build --release --locked --manifest-path bridge/Cargo.toml
if ($LASTEXITCODE -ne 0) { throw "Rust build failed: $LASTEXITCODE" }
cargo build --release --locked --manifest-path ../native-bridge/Cargo.toml
if ($LASTEXITCODE -ne 0) { throw "Native host build failed: $LASTEXITCODE" }
cargo build --release --locked --manifest-path ../archive-worker/Cargo.toml
if ($LASTEXITCODE -ne 0) { throw "Archive worker build failed: $LASTEXITCODE" }
if (!$SkipRestore) {
    & $sdk restore ../media-worker/FileStudio.MediaWorker.csproj -r win-x64
    if ($LASTEXITCODE -ne 0) { throw "Media worker restore failed: $LASTEXITCODE" }
    & $sdk restore ../av-worker/FileStudio.AvWorker.csproj -r win-x64
    if ($LASTEXITCODE -ne 0) { throw "AV worker restore failed: $LASTEXITCODE" }
    & $sdk restore FileStudio.WinUI.csproj -r win-x64
    if ($LASTEXITCODE -ne 0) { throw "NuGet restore failed: $LASTEXITCODE" }
}
& $sdk publish ../media-worker/FileStudio.MediaWorker.csproj -c Release -r win-x64 -o ../media-worker/publish --no-restore
if ($LASTEXITCODE -ne 0) { throw "Media worker build failed: $LASTEXITCODE" }
& $sdk publish ../av-worker/FileStudio.AvWorker.csproj -c Release -r win-x64 -o ../av-worker/publish --no-restore
if ($LASTEXITCODE -ne 0) { throw "AV worker build failed: $LASTEXITCODE" }
& $sdk build FileStudio.WinUI.csproj -c Release -r win-x64 --no-restore
if ($LASTEXITCODE -ne 0) { throw "WinUI build failed: $LASTEXITCODE" }
$output=Join-Path $root 'bin/Release/net8.0-windows10.0.19041.0/win-x64'
New-Item -ItemType Directory -Force (Join-Path $output 'media-worker'),(Join-Path $root '../native-bridge/target/release/media-worker')|Out-Null
Copy-Item ../media-worker/publish/* (Join-Path $output 'media-worker') -Recurse -Force
Copy-Item ../media-worker/publish/* (Join-Path $root '../native-bridge/target/release/media-worker') -Recurse -Force
New-Item -ItemType Directory -Force (Join-Path $output 'av-worker'),(Join-Path $root '../native-bridge/target/release/av-worker')|Out-Null
Copy-Item ../av-worker/publish/* (Join-Path $output 'av-worker') -Recurse -Force
Copy-Item ../av-worker/publish/* (Join-Path $root '../native-bridge/target/release/av-worker') -Recurse -Force
New-Item -ItemType Directory -Force (Join-Path $output 'archive-licenses')|Out-Null
Copy-Item ../archive-worker/licenses/* (Join-Path $output 'archive-licenses') -Recurse -Force
Write-Host "Run bin/Release/net8.0-windows10.0.19041.0/win-x64/FileStudio.WinUI.exe"
