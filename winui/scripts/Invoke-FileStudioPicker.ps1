[CmdletBinding()]
param(
    [ValidateSet('open','save','folder','path')][string]$Mode='open',
    [Parameter(Mandatory)][string]$InitialDirectory,
    [string[]]$Extension=@(),
    [switch]$Multiple,
    [string]$Name='',
    [string]$Executable=(Join-Path (Split-Path -Parent $PSScriptRoot) 'bin\Release\net8.0-windows10.0.19041.0\win-x64\FileStudio.WinUI.exe'),
    [ValidateRange(0,86400)][int]$TimeoutSeconds=0
)
$ErrorActionPreference='Stop'
if($Multiple -and $Mode -ne 'open'){throw 'Multiple requires open mode'}
if($Name -and $Mode -ne 'save'){throw 'Name requires save mode'}
foreach($ext in $Extension){if($ext.TrimStart('.') -notmatch '^[a-zA-Z0-9_-]{1,32}$'){throw 'Invalid extension'}}
$initial=(Get-Item -LiteralPath $InitialDirectory).FullName
if(!(Test-Path -LiteralPath $initial -PathType Container)){throw 'Initial directory required'}
$exe=(Get-Item -LiteralPath $Executable).FullName
# Caller owns a unique result directory. No registry or COM changes.
$request=Join-Path ([IO.Path]::GetTempPath()) ('FileStudioCaller-'+[Guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($request)
$result=Join-Path $request 'result.json'
$argv=@('--picker',$Mode,$initial,$result)
if($Multiple){$argv+='--multiple'}
foreach($ext in $Extension){$argv+=@('--ext',$ext)}
if($Name){$argv+=@('--name',$Name)}
# Windows CRT argv quoting. Used only with UseShellExecute=false, never cmd.exe.
function Quote-Argument([string]$value){
    if($value.Length -gt 0 -and $value -notmatch '[\s"]'){return $value}
    $quoted=[regex]::Replace($value,'(\\*)"',{
        param($m)
        return ('\' * ($m.Groups[1].Value.Length*2+1))+'"'
    })
    $quoted=[regex]::Replace($quoted,'(\\+)$',{param($m) return ('\' * ($m.Value.Length*2))})
    return '"'+$quoted+'"'
}
$psi=New-Object Diagnostics.ProcessStartInfo
$psi.FileName=$exe;$psi.UseShellExecute=$false
if($psi.PSObject.Properties['ArgumentList']){foreach($arg in $argv){$psi.ArgumentList.Add($arg)}}
else{$psi.Arguments=($argv|ForEach-Object {Quote-Argument $_}) -join ' '}
$p=$null
try{
    $p=[Diagnostics.Process]::Start($psi)
    if($TimeoutSeconds -eq 0){$p.WaitForExit()}
    elseif(!$p.WaitForExit($TimeoutSeconds*1000)){
        [void]$p.CloseMainWindow()
        # This is the dedicated caller-owned picker, not an existing browser
        # window. Ensure it cannot publish a late result after timeout cleanup.
        if(!$p.WaitForExit(5000)){
            if(!$p.HasExited){$p.Kill()}
            if(!$p.WaitForExit(5000)){throw 'Picker timed out and could not be stopped; no result accepted'}
        }
        throw 'Picker timed out; no result accepted'
    }
    if($p.ExitCode -eq 1){return [pscustomobject]@{cancelled=$true;paths=@();existingSaveTarget=$false}}
    if($p.ExitCode -ne 0 -or !(Test-Path -LiteralPath $result -PathType Leaf)){throw "Picker failed with exit code $($p.ExitCode)"}
    $item=Get-Item -LiteralPath $result
    if($item.Length -gt 4194304 -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'Invalid result file'}
    $value=Get-Content -LiteralPath $result -Raw -Encoding UTF8|ConvertFrom-Json
    if($value.version -ne 1 -or $null -eq $value.paths -or @($value.paths).Count -eq 0 -or (!$Multiple -and @($value.paths).Count -ne 1)){throw 'Invalid picker result schema'}
    foreach($path in $value.paths){
        if($path -isnot [string] -or $path -notmatch '^(?:[a-zA-Z]:[\\/]|\\\\)'){throw 'Picker returned a nonabsolute path'}
        if($Mode -eq 'open' -and !(Test-Path -LiteralPath $path -PathType Leaf)){throw 'Selected file no longer exists'}
        if($Mode -eq 'folder' -and !(Test-Path -LiteralPath $path -PathType Container)){throw 'Selected directory no longer exists'}
    }
    [pscustomobject]@{cancelled=$false;paths=@($value.paths);existingSaveTarget=[bool]$value.existing_save_target}
}finally{
    if($p){$p.Dispose()}
    if(Test-Path -LiteralPath $result -PathType Leaf){Remove-Item -LiteralPath $result -Force}
    if((Test-Path -LiteralPath $request -PathType Container) -and @(Get-ChildItem -LiteralPath $request -Force).Count -eq 0){Remove-Item -LiteralPath $request}
}
