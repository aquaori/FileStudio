[CmdletBinding()]
param([switch]$IncludeWin32,[switch]$Interactive,[switch]$OnlyInteractive,[switch]$Extended,[switch]$OnlyExtended,[ValidateSet('Test-ExtendedPlugins','Test-Preview','Test-DragExchange','Test-ExplorerDrag','Test-Pagination','Test-Organization','Test-MediaTools','Test-Apps','Test-Queue','Test-QueueRecovery','Test-Selection','Test-Av','Test-Developer','Test-PickerModes','Test-DirectoryViews','Test-PickerCaller','Test-SessionRestore','Test-PdfStructure','Test-QueueConflicts','Test-LargeDirectory','Test-SelectionCommands','Test-QueueSchedule','Test-SystemPicker','Test-Sync','Test-ViewDetails')][string[]]$ExtendedCase=@('Test-ExtendedPlugins','Test-Preview','Test-DragExchange'),[ValidateRange(1,10)][int]$RepeatCount=1)
$ErrorActionPreference='Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class FileStudioCapture {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L,T,R,B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd,out RECT rect);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdc,uint flags);
  [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr value);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr hwnd,uint command);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr hwnd,int id);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT point);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr hwnd,uint flags);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x,int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra);
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int index);
  [DllImport("user32.dll")] public static extern short GetAsyncKeyState(int key);
  public static void MoveMouse(int x,int y) {
    int left=GetSystemMetrics(76),top=GetSystemMetrics(77),width=GetSystemMetrics(78),height=GetSystemMetrics(79);
    uint ax=(uint)Math.Max(0,Math.Min(65535,Math.Round((x-left)*65535.0/Math.Max(1,width-1))));
    uint ay=(uint)Math.Max(0,Math.Min(65535,Math.Round((y-top)*65535.0/Math.Max(1,height-1))));
    mouse_event(0xC001,ax,ay,0,UIntPtr.Zero);
  }
  [DllImport("user32.dll")] public static extern void keybd_event(byte key,byte scan,uint flags,UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hwnd,int x,int y,int w,int h,bool repaint);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr hwnd,uint msg,IntPtr wParam,IntPtr lParam);
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X,Y; }
  [StructLayout(LayoutKind.Sequential)] public struct MINMAXINFO { public POINT Reserved,MaxSize,MaxPosition,MinTrack,MaxTrack; }
  public static POINT GetMinimum(IntPtr hwnd) {
    var info=new MINMAXINFO();
    var ptr=Marshal.AllocHGlobal(Marshal.SizeOf(info));
    try { Marshal.StructureToPtr(info,ptr,false); SendMessage(hwnd,0x24,IntPtr.Zero,ptr); return ((MINMAXINFO)Marshal.PtrToStructure(ptr,typeof(MINMAXINFO))).MinTrack; }
    finally { Marshal.FreeHGlobal(ptr); }
  }
}
'@
[void][FileStudioCapture]::SetThreadDpiAwarenessContext([IntPtr](-4))
$run=Join-Path $root ('test-results\native-'+[Guid]::NewGuid().ToString('N').Substring(0,8))
New-Item -ItemType Directory -Force $run | Out-Null
$fixture=Join-Path $run '示例项目'
New-Item -ItemType Directory -Force $fixture | Out-Null
foreach($dir in @('01 设计资料','02 项目文档','03 素材','04 归档')){New-Item -ItemType Directory -Force (Join-Path $fixture $dir)|Out-Null}
$sizes=@{'项目说明.md'=2434;'预算表.xlsx'=34280;'开发计划.txt'=6433;'需求评审.pdf'=210432;'设计稿.png'=314572;'Release Notes.txt'=1186;'file-studio.json'=1382;'备份.zip'=59212}
foreach($name in $sizes.Keys){[IO.File]::WriteAllBytes((Join-Path $fixture $name),(New-Object byte[] $sizes[$name]))}
Set-Content -LiteralPath (Join-Path $fixture '01 设计资料\参考.txt') -Value 'reference'
$exe=Join-Path $root 'bin\Release\net8.0-windows10.0.19041.0\win-x64\FileStudio.WinUI.exe'
$win32=Join-Path (Split-Path -Parent $root) 'target\release\file-studio-desktop.exe'
$reports=@()
function Get-Tree([int]$pidValue){
    $all=Get-CimInstance Win32_Process
    $ids=@($pidValue)
    do{$new=@($all|Where-Object{$_.ParentProcessId -in $ids -and $_.ProcessId -notin $ids}|ForEach-Object ProcessId);$ids+=$new}while($new.Count -gt 0)
    $rows=@(Get-Process -Id $ids -ErrorAction SilentlyContinue|Select-Object Id,ProcessName,PrivateMemorySize64,WorkingSet64,CPU)
    return [ordered]@{processes=$rows;privateCommitMiB=($rows|Measure-Object PrivateMemorySize64 -Sum).Sum/1MB;workingSetMiB=($rows|Measure-Object WorkingSet64 -Sum).Sum/1MB}
}
function Get-Ui([IntPtr]$handle){return [System.Windows.Automation.AutomationElement]::FromHandle($handle)}
function Find-Name($element,[string]$name){
    $cond=New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty,$name)
    return $element.FindFirst([System.Windows.Automation.TreeScope]::Descendants,$cond)
}
function Wait-Name($element,[string]$name,[int]$timeout=8000){
    $sw=[Diagnostics.Stopwatch]::StartNew()
    do{$found=Find-Name $element $name;if($found){return $found};Start-Sleep -Milliseconds 75}while($sw.ElapsedMilliseconds -lt $timeout)
    return $null
}
function Invoke-Ui($element){
    if(!$element){throw 'Missing UI element'}
    $pattern=$element.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
    $pattern.Invoke()
}
function Select-Ui($element){
    if(!$element){throw 'Missing UI selection'}
    $pattern=$element.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern)
    $pattern.Select()
}
function Require-Name($element,[string]$name,[int]$timeout=8000){
    $found=Wait-Name $element $name $timeout
    if(!$found){throw "Missing UI element: $name"}
    return $found
}
function Mouse-Click($p,$element){
    if(!$element){throw 'Missing click target'}
    $scroll=$null
    if($element.TryGetCurrentPattern([System.Windows.Automation.ScrollItemPattern]::Pattern,[ref]$scroll)){$scroll.ScrollIntoView()}
    [void][FileStudioCapture]::SetForegroundWindow($p.MainWindowHandle)
    Start-Sleep -Milliseconds 200
    $rect=$element.Current.BoundingRectangle
    if($rect.IsEmpty -or $rect.Width -le 0 -or $rect.Height -le 0){throw 'Target not visible'}
    [void][FileStudioCapture]::SetCursorPos([int]($rect.Left+$rect.Width/2),[int]($rect.Top+$rect.Height/2))
    [FileStudioCapture]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
    [FileStudioCapture]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
}
function Save-Capture([IntPtr]$handle,[string]$path){
    $rect=New-Object FileStudioCapture+RECT
    if(![FileStudioCapture]::GetWindowRect($handle,[ref]$rect)){throw 'GetWindowRect failed'}
    $bmp=New-Object Drawing.Bitmap(($rect.R-$rect.L),($rect.B-$rect.T))
    $g=[Drawing.Graphics]::FromImage($bmp);$dc=$g.GetHdc()
    try{$ok=[FileStudioCapture]::PrintWindow($handle,$dc,2)}finally{$g.ReleaseHdc($dc);$g.Dispose()}
    if(!$ok){$bmp.Dispose();throw 'PrintWindow failed'}
    $bmp.Save($path,[Drawing.Imaging.ImageFormat]::Png);$bmp.Dispose()
}
function Close-App($p){
    $p.Refresh()
    if(!$p.HasExited){[void]$p.CloseMainWindow();if(!$p.WaitForExit(8000)){throw "App $($p.Id) did not close safely"}}
}
function Start-Case([string]$name,[string]$path,[string]$arguments,[string]$readyName){
    $env:FILESTUDIO_WINUI_DATA_DIR=Join-Path $run ('data-'+$name)
    $env:FILESTUDIO_WINUI_READY_FILE=Join-Path $run ('ready-'+$name+'.txt')
    $env:FILESTUDIO_STARTUP_TRACE=Join-Path $run ('startup-'+$name+'.jsonl')
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $p=Start-Process -FilePath $path -ArgumentList $arguments -PassThru
    $handleMs=$null
    try{
        do{$p.Refresh();if($p.HasExited){throw "App exited $($p.ExitCode)"};if($p.MainWindowHandle -ne 0){$handleMs=$clock.ElapsedMilliseconds;break};Start-Sleep -Milliseconds 50}while($clock.ElapsedMilliseconds -lt 15000)
        if($null -eq $handleMs){throw 'Window not found'}
        $ui=Get-Ui $p.MainWindowHandle
        $ready=Wait-Name $ui $readyName 12000
        $listingMs=if($ready){$clock.ElapsedMilliseconds}else{$null}
        Start-Sleep -Seconds 8
        $tree=Get-Tree $p.Id
        $picture=Join-Path $run ($name+'.png');Save-Capture $p.MainWindowHandle $picture
        $report=[ordered]@{case=$name;windowHandleMs=$handleMs;listUiaMs=$listingMs;firstListMarker=(Test-Path -LiteralPath $env:FILESTUDIO_WINUI_READY_FILE);dpi=[FileStudioCapture]::GetDpiForWindow($p.MainWindowHandle);processTree=$tree;screenshot=$picture;startupPhases=@(if(Test-Path $env:FILESTUDIO_STARTUP_TRACE){Get-Content $env:FILESTUDIO_STARTUP_TRACE | ForEach-Object {$_|ConvertFrom-Json}})}
        if($name -like 'finder*' -and $ready){
            $folder=Wait-Name $ui '01 设计资料' 2000
            if($folder){try{Select-Ui $folder;Start-Sleep -Milliseconds 700;Save-Capture $p.MainWindowHandle (Join-Path $run ($name+'-selected.png'));$report.finderSelected=$true}catch{$report.finderSelected=$false}}
        }
        if($name -like 'studio*' -and $ready){
            try{$item=Require-Name $ui 'file-studio.json';Select-Ui $item;Start-Sleep -Milliseconds 300;Save-Capture $p.MainWindowHandle (Join-Path $run ($name+'-selected.png'));$report.studioSelected=$true}catch{$report.studioSelected=$false}
        }
        return $report
    }finally{Close-App $p;Remove-Item Env:FILESTUDIO_STARTUP_TRACE -ErrorAction SilentlyContinue}
}
function Start-Ui([string]$name,[string]$arguments){
    $env:FILESTUDIO_WINUI_DATA_DIR=Join-Path $run ('data-'+$name)
    $env:FILESTUDIO_WINUI_READY_FILE=Join-Path $run ('ready-'+$name+'.txt')
    $p=if($arguments){Start-Process -FilePath $exe -ArgumentList $arguments -PassThru}else{Start-Process -FilePath $exe -PassThru}
    $sw=[Diagnostics.Stopwatch]::StartNew()
    do{$p.Refresh();if($p.HasExited){throw "App exited $($p.ExitCode)"};if($p.MainWindowHandle -ne 0){return $p};Start-Sleep -Milliseconds 50}while($sw.ElapsedMilliseconds -lt 15000)
    throw 'Window did not open'
}
function Test-Onboarding {
    $p=Start-Ui 'onboarding' ''
    try{
        $ui=Get-Ui $p.MainWindowHandle
        $quick=Require-Name $ui '快速定制'
        Start-Sleep -Milliseconds 450
        Save-Capture $p.MainWindowHandle (Join-Path $run 'welcome.png')
        Invoke-Ui $quick
        $next=Require-Name $ui '下一步'
        Start-Sleep -Milliseconds 450
        Save-Capture $p.MainWindowHandle (Join-Path $run 'onboarding-shape.png')
        $choice=Require-Name $ui 'Studio'
        Select-Ui $choice
        Invoke-Ui $next
        $finish=Require-Name $ui '开始使用'
        Start-Sleep -Milliseconds 450
        Save-Capture $p.MainWindowHandle (Join-Path $run 'onboarding-profile.png')
        Invoke-Ui $finish
        $prefs=Join-Path $run 'data-onboarding\preferences.json'
        $sw=[Diagnostics.Stopwatch]::StartNew()
        while(!(Test-Path -LiteralPath $prefs) -and $sw.ElapsedMilliseconds -lt 8000){Start-Sleep -Milliseconds 100}
        $value=Get-Content -LiteralPath $prefs -Raw | ConvertFrom-Json
        if(!$value.onboarded -or $value.shape -ne 2){throw 'Onboarding did not persist Studio'}
        Start-Sleep -Milliseconds 650
        Save-Capture $p.MainWindowHandle (Join-Path $run 'onboarding-done.png')
        return [ordered]@{case='onboarding';passed=$true;preferences=$value}
    }finally{Close-App $p}
}
function Test-Picker {
    $result=Join-Path $run 'picker-result.json'
    $p=Start-Ui 'picker' ('--picker open "'+$fixture+'" "'+$result+'" --ext md')
    try{
        $ui=Get-Ui $p.MainWindowHandle
        $item=Require-Name $ui '项目说明.md'
        if(Find-Name $ui '设计稿.png'){throw 'Picker extension filter failed'}
        Select-Ui $item
        Start-Sleep -Milliseconds 350
        Save-Capture $p.MainWindowHandle (Join-Path $run 'picker.png')
        Invoke-Ui (Require-Name $ui '打开')
        if(!$p.WaitForExit(8000)){throw 'Picker did not close'}
        if($p.ExitCode -ne 0){throw "Picker exit code $($p.ExitCode)"}
        $value=Get-Content -LiteralPath $result -Raw -Encoding utf8|ConvertFrom-Json
        if(!(($value.paths | Select-Object -First 1) -like '*项目说明.md')){throw 'Picker returned wrong path'}
        return [ordered]@{case='picker';passed=$true;result=$value}
    }finally{Close-App $p}
}
function Test-Interactive {
    $dir=Join-Path $run 'data-interactive'
    New-Item -ItemType Directory -Force $dir | Out-Null
    '{"shape":0,"onboarded":true,"theme":"dark","density":"compact","profile":"极简","favorites":[]}' | Set-Content -LiteralPath (Join-Path $dir 'preferences.json') -Encoding utf8
    $p=Start-Ui 'interactive' ('--skip-onboarding "'+$fixture+'"')
    try{
        $ui=Get-Ui $p.MainWindowHandle
        $item=Require-Name $ui 'file-studio.json'
        Mouse-Click $p $item
        [System.Windows.Forms.SendKeys]::SendWait('{F2}')
        $field=Require-Name $ui '名称'
        $pattern=$field.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
        $pattern.SetValue('file-studio-renamed.json')
        Invoke-Ui (Require-Name $ui '确认')
        $renamed=Join-Path $fixture 'file-studio-renamed.json'
        $sw=[Diagnostics.Stopwatch]::StartNew()
        while(!(Test-Path -LiteralPath $renamed) -and $sw.ElapsedMilliseconds -lt 8000){Start-Sleep -Milliseconds 100}
        if(!(Test-Path -LiteralPath $renamed) -or (Test-Path -LiteralPath (Join-Path $fixture 'file-studio.json'))){throw 'Mouse/keyboard rename failed'}
        [void](Require-Name $ui 'file-studio-renamed.json')
        Start-Sleep -Milliseconds 450
        Save-Capture $p.MainWindowHandle (Join-Path $run 'dark.png')
        $dpi=[FileStudioCapture]::GetDpiForWindow($p.MainWindowHandle)
        $min=[FileStudioCapture]::GetMinimum($p.MainWindowHandle)
        if($min.X -lt 900*$dpi/96 -or $min.Y -lt 520*$dpi/96){throw "Native minimum failed: $($min.X)x$($min.Y) at DPI $dpi"}
        $transform=$ui.GetCurrentPattern([System.Windows.Automation.TransformPattern]::Pattern)
        if($transform.Current.CanResize){$transform.Resize($min.X,$min.Y);Start-Sleep -Milliseconds 500;Save-Capture $p.MainWindowHandle (Join-Path $run 'dark-minimum.png')}
        return [ordered]@{case='interactive';passed=$true;dpi=$dpi;minWidth=$min.X;minHeight=$min.Y;rename=$renamed;processTree=(Get-Tree $p.Id)}
    }finally{Close-App $p}
}
if($Extended -or $OnlyExtended){. (Join-Path $PSScriptRoot 'extended-smoke.ps1')}
if(!$OnlyInteractive -and !$OnlyExtended){
    for($i=1;$i -le $RepeatCount;$i++){
        foreach($shape in @('explorer','finder','studio')){
            $name=if($i -eq 1){$shape}else{"$shape-$i"}
            $report=Start-Case $name $exe ('--skip-onboarding --shape '+$shape+' "'+$fixture+'"') '项目说明.md'
            $reports+=,$report;Write-Host ($report|ConvertTo-Json -Depth 6)
        }
    }
}
if($IncludeWin32 -and (Test-Path -LiteralPath $win32)){
    $local=$env:LOCALAPPDATA
    try{$env:LOCALAPPDATA=Join-Path $run 'data-win32';New-Item -ItemType Directory -Force $env:LOCALAPPDATA|Out-Null
        $report=Start-Case 'win32' $win32 ('"'+$fixture+'"') '项目说明.md'
        $reports+=,$report;Write-Host ($report|ConvertTo-Json -Depth 6)
    }finally{$env:LOCALAPPDATA=$local}
}
if($Interactive -or $OnlyInteractive){
    foreach($test in @('Test-Onboarding','Test-Picker','Test-Interactive')){
        try{$report=& $test}catch{$report=[ordered]@{case=$test;passed=$false;error=$_.Exception.Message}}
        $reports+=,$report;Write-Host ($report|ConvertTo-Json -Depth 6)
    }
}
if($Extended -or $OnlyExtended){
    foreach($test in $ExtendedCase){
        try{$report=& $test}catch{$report=[ordered]@{case=$test;passed=$false;error=$_.Exception.Message;location=$_.ScriptStackTrace}}
        $reports+=,$report;Write-Host ($report|ConvertTo-Json -Depth 8)
    }
}
$reports|ConvertTo-Json -Depth 6|Set-Content -LiteralPath (Join-Path $run 'report.json') -Encoding utf8
Write-Host "Native screenshots and report: $run"
if(@($reports|Where-Object{($_.Contains('passed') -and !$_.passed) -or ($_.Contains('listUiaMs') -and $_.case -ne 'win32' -and $null -eq $_.listUiaMs)}).Count -gt 0){exit 1}
