# Dot-sourced by native-smoke.ps1. All operations target the isolated fixture.
Add-Type -AssemblyName System.IO.Compression.FileSystem
function Click-Name($ui,[string]$name,[int]$timeout=8000){Invoke-Ui (Require-Name $ui $name $timeout);Start-Sleep -Milliseconds 350}
function Set-Value($ui,[string]$name,[string]$value){$e=Require-Name $ui $name;$e.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue($value)}
function Select-Combo($ui,[string]$name,[string]$choice){
    $combo=Require-Name $ui $name
    $combo.GetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern).Expand()
    Start-Sleep -Milliseconds 300
    $item=Require-Name $ui $choice
    Select-Ui $item
    Start-Sleep -Milliseconds 250
}
function Wait-File([string]$path,[int]$timeout=12000){
    $sw=[Diagnostics.Stopwatch]::StartNew()
    while(!(Test-Path -LiteralPath $path) -and $sw.ElapsedMilliseconds -lt $timeout){Start-Sleep -Milliseconds 100}
    if(!(Test-Path -LiteralPath $path)){throw "Missing expected output $path"}
}
function Capture-Case($p,[string]$name){Start-Sleep -Milliseconds 400;Save-Capture $p.MainWindowHandle (Join-Path $run ($name+'.png'))}
function Get-TaskCenter($p){
    $desktop=[System.Windows.Automation.AutomationElement]::RootElement
    $name=New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty,'File Studio · 任务中心')
    $pidMatch=New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty,$p.Id)
    $cond=New-Object System.Windows.Automation.AndCondition($name,$pidMatch)
    $clock=[Diagnostics.Stopwatch]::StartNew()
    do{
        $window=$desktop.FindFirst([System.Windows.Automation.TreeScope]::Children,$cond)
        if($window){return $window}
        Start-Sleep -Milliseconds 100
    }while($clock.ElapsedMilliseconds -lt 8000)
    throw 'Nonmodal task center window not found'
}
function Capture-TaskCenter($center,[string]$name){Start-Sleep -Milliseconds 400;Save-Capture ([IntPtr]$center.Current.NativeWindowHandle) (Join-Path $run ($name+'.png'))}
function Test-Queue {
    $src=Join-Path $run 'queue-source';$dest=Join-Path $run 'queue-destination'
    New-Item -ItemType Directory -Force $src,$dest|Out-Null
    [IO.File]::WriteAllText((Join-Path $src 'queued.txt'),'confirmed queue payload')
    $p=Start-Ui 'queue' ('--skip-onboarding "'+$src+'"')
    try{
        $ui=Get-Ui $p.MainWindowHandle
        Select-Ui (Require-Name $ui 'queued.txt')
        [void][FileStudioCapture]::SetForegroundWindow($p.MainWindowHandle)
        (Require-Name $ui 'queued.txt').SetFocus()
        [System.Windows.Forms.SendKeys]::SendWait('^c')
        Start-Sleep -Milliseconds 350
        Set-Address $p $ui $dest
        [System.Windows.Forms.SendKeys]::SendWait('^v')
        Click-Name $ui '加入队列'
        if(Test-Path (Join-Path $dest 'queued.txt')){throw 'Queue executed before user start'}
        Click-Name $ui '任务与历史'
        $center=Get-TaskCenter $p
        [void](Require-Name $center '#1  ·  等待执行  ·  1 项')
        if(!$ui.Current.IsEnabled){throw 'Task center disabled file browser'}
        Click-Name $ui '刷新 (F5)'
        [void](Require-Name $ui '文件列表')
        Capture-TaskCenter $center 'queue-pending'
        Click-Name $center '关闭'
        Close-App $p
        $p=Start-Ui 'queue' ('--skip-onboarding "'+$dest+'"')
        $ui=Get-Ui $p.MainWindowHandle
        Click-Name $ui '任务与历史'
        $center=Get-TaskCenter $p
        Select-Ui (Require-Name $center '#1  ·  重启后需检查  ·  1 项')
        Capture-TaskCenter $center 'queue-recovery'
        Click-Name $center '重新预检未开始的任务'
        Click-Name $center '重新预检'
        [void](Require-Name $center '#1  ·  等待执行  ·  1 项')
        if(Test-Path (Join-Path $dest 'queued.txt')){throw 'Recovery unexpectedly started transfer'}
        Click-Name $center '开始下一任务'
        Wait-File (Join-Path $dest 'queued.txt')
        [void](Require-Name $center '#1  ·  已完成  ·  1 项')
        Capture-TaskCenter $center 'queue-completed'
        Click-Name $center '关闭'
        if([IO.File]::ReadAllText((Join-Path $dest 'queued.txt')) -ne 'confirmed queue payload' -or !(Test-Path (Join-Path $src 'queued.txt'))){throw 'Wrong file contents'}
        return [ordered]@{case='queue';passed=$true;sourcePreserved=$true;confirmedStart=$true;restartRecheck=$true;nonmodal=$true}
    }finally{Close-App $p}
}
function Test-QueueRecovery {
    $nativeTest=Join-Path (Split-Path -Parent $root) 'native-bridge/tests/queue_smoke.py'
    $work=Join-Path $run 'queue-running-fixture'
    $bulk=Join-Path $work 'bulk';$target=Join-Path $work 'target'
    $profile=Join-Path $run 'data-queue-running'
    New-Item -ItemType Directory -Force $bulk,$target|Out-Null
    $bytes=New-Object byte[] 4096
    for($i=0;$i -lt 180;$i++){[IO.File]::WriteAllBytes((Join-Path $bulk ("file-{0:D4}.txt" -f $i)),$bytes)}
    python $nativeTest --crash-running $work $profile
    if($LASTEXITCODE -ne 92){throw 'Expected a genuine interrupted transfer process'}
    $inspect=python $nativeTest --inspect $profile|ConvertFrom-Json
    if($LASTEXITCODE -ne 0 -or !$inspect[0].canRetryUnstarted){throw 'No proven unstarted items after interruption'}
    $pending=[int]$inspect[0].itemCounts.pending
    $before=@{}
    Get-ChildItem -LiteralPath $target -File|ForEach-Object{$before[$_.Name]=(Get-FileHash $_.FullName).Hash}
    $p=Start-Ui 'queue-running' ('--skip-onboarding "'+$target+'"')
    try{
        $ui=Get-Ui $p.MainWindowHandle
        Click-Name $ui '任务与历史';$center=Get-TaskCenter $p
        Select-Ui (Require-Name $center '#1  ·  重启后需检查  ·  180 项')
        Capture-TaskCenter $center 'queue-interrupted'
        Click-Name $center '将尚未开始的文件重新入队'
        Click-Name $center '重新入队'
        [void](Require-Name $center ("#2  ·  等待执行  ·  $pending 项") 20000)
        Click-Name $center '开始下一任务'
        [void](Require-Name $center ("#2  ·  已完成  ·  $pending 项") 45000)
        if(@(Get-ChildItem -LiteralPath $target -File).Count -ne ($before.Count+$pending)){throw 'Recovered queue replayed or omitted items'}
        foreach($name in $before.Keys){if((Get-FileHash (Join-Path $target $name)).Hash -ne $before[$name]){throw 'Previously published output changed'}}
        if(@(Get-ChildItem -LiteralPath $bulk -File).Count -ne 180){throw 'Copy source modified'}
        Capture-TaskCenter $center 'queue-resumed'
        Click-Name $center '关闭'
    }finally{Close-App $p}
    $work=Join-Path $run 'queue-failed-fixture'
    $bulk=Join-Path $work 'bulk';$target=Join-Path $work 'target'
    $profile=Join-Path $run 'data-queue-failed'
    New-Item -ItemType Directory -Force $bulk,$target|Out-Null
    [IO.File]::WriteAllText((Join-Path $bulk 'a.txt'),'retry payload')
    [IO.File]::WriteAllText((Join-Path $bulk 'b.txt'),'already published')
    python $nativeTest --failed-fixture $work $profile
    if($LASTEXITCODE){throw 'Failed-item fixture failed'}
    $p=Start-Ui 'queue-failed' ('--skip-onboarding "'+$target+'"')
    try{
        $ui=Get-Ui $p.MainWindowHandle
        Click-Name $ui '任务与历史';$center=Get-TaskCenter $p
        Select-Ui (Require-Name $center '#1  ·  部分完成 / 失败  ·  2 项')
        Click-Name $center '重试失败文件';Click-Name $center '重新入队'
        [void](Require-Name $center '任务操作失败')
        if([IO.File]::ReadAllText((Join-Path $target 'a.txt')) -ne 'late conflict'){throw 'Failed retry overwrote conflict'}
        # Explicit test-fixture conflict resolution; not performed by FileStudio.
        Remove-Item -LiteralPath (Join-Path $target 'a.txt')
        Click-Name $center '重试失败文件';Click-Name $center '重新入队'
        [void](Require-Name $center '#2  ·  等待执行  ·  1 项')
        Click-Name $center '开始下一任务'
        [void](Require-Name $center '#2  ·  已完成  ·  1 项')
        if([IO.File]::ReadAllText((Join-Path $target 'a.txt')) -ne 'retry payload' -or [IO.File]::ReadAllText((Join-Path $target 'b.txt')) -ne 'already published'){throw 'Failed retry output incorrect'}
        Capture-TaskCenter $center 'queue-failed-retried'
        Click-Name $center '关闭'
    }finally{Close-App $p}
    return [ordered]@{case='queue-recovery';passed=$true;interrupted=$true;unstartedRetried=$pending;failedRetried=$true;lateConflictProtected=$true}
}
function Test-QueueConflicts {
    $nativeTest=Join-Path (Split-Path -Parent $root) 'native-bridge/tests/queue_smoke.py'
    $work=Join-Path $run 'conflicts-fixture';$bulk=Join-Path $work 'bulk';$target=Join-Path $work 'target'
    $profile=Join-Path $run 'data-conflicts'
    New-Item -ItemType Directory -Force $bulk,$target|Out-Null
    [IO.File]::WriteAllText((Join-Path $bulk 'a.txt'),'retry payload')
    [IO.File]::WriteAllText((Join-Path $bulk 'b.txt'),'already published')
    python $nativeTest --failed-fixture $work $profile
    if($LASTEXITCODE){throw 'Failed-item fixture failed'}
    $p=Start-Ui 'conflicts' ('--skip-onboarding "'+$target+'"')
    try{
        $ui=Get-Ui $p.MainWindowHandle
        Click-Name $ui '任务与历史';$center=Get-TaskCenter $p
        Select-Ui (Require-Name $center '失败与冲突')
        Select-Ui (Require-Name $center 'a.txt → a.txt')
        Capture-TaskCenter $center 'conflict-center'
        Click-Name $center '保留两者并重新入队'
        Capture-TaskCenter $center 'conflict-preview'
        Click-Name $center '重新入队'
        Select-Ui (Require-Name $center '传输队列')
        [void](Require-Name $center '#2  ·  等待执行  ·  1 项')
        Click-Name $center '开始下一任务'
        [void](Require-Name $center '#2  ·  已完成  ·  1 项')
        if([IO.File]::ReadAllText((Join-Path $target 'a.txt')) -ne 'late conflict' -or [IO.File]::ReadAllText((Join-Path $target 'a (2).txt')) -ne 'retry payload' -or [IO.File]::ReadAllText((Join-Path $target 'b.txt')) -ne 'already published'){throw 'Conflict resolution changed original output'}
        Capture-TaskCenter $center 'conflict-completed'
        Click-Name $center '关闭'
        return [ordered]@{case='queue-conflicts';passed=$true;keepBoth=$true;originalPreserved=$true;requeued=$true}
    }finally{Close-App $p}
}
function Test-QueueSchedule {
    $src=Join-Path $run 'schedule-source';$dest=Join-Path $run 'schedule-dest'
    New-Item -ItemType Directory -Force $src,$dest|Out-Null
    foreach($name in @('first.txt','second.txt')){[IO.File]::WriteAllText((Join-Path $src $name),$name)}
    $p=Start-Ui 'schedule' ('--skip-onboarding "'+$src+'"')
    try{
        $ui=Get-Ui $p.MainWindowHandle
        foreach($name in @('first.txt','second.txt')){
            Set-Address $p $ui $src
            $item=Require-Name $ui $name;Select-Ui $item;$item.SetFocus()
            [void][FileStudioCapture]::SetForegroundWindow($p.MainWindowHandle)
            [System.Windows.Forms.SendKeys]::SendWait('^c');Start-Sleep -Milliseconds 350
            Set-Address $p $ui $dest
            [System.Windows.Forms.SendKeys]::SendWait('^v');Click-Name $ui '加入队列'
        }
        if(@(Get-ChildItem $dest).Count -ne 0){throw 'Queue started before confirmation'}
        Click-Name $ui '任务与历史';$center=Get-TaskCenter $p
        [void](Require-Name $center '#1  ·  等待执行  ·  1 项');[void](Require-Name $center '#2  ·  等待执行  ·  1 项')
        Click-Name $center '开始全部待运行任务';Click-Name $center '开始'
        [void](Require-Name $center '#1  ·  已完成  ·  1 项');[void](Require-Name $center '#2  ·  已完成  ·  1 项')
        foreach($name in @('first.txt','second.txt')){if([IO.File]::ReadAllText((Join-Path $dest $name)) -ne $name -or !(Test-Path (Join-Path $src $name))){throw 'Incorrect scheduled transfer'}}
        Capture-TaskCenter $center 'queue-schedule';Click-Name $center '关闭'
        return [ordered]@{case='queue-schedule';passed=$true;confirmed=$true;completed=2;sourcePreserved=$true}
    }finally{Close-App $p}
}
function Test-Selection {
    $work=Join-Path $run 'selection-fixture';New-Item -ItemType Directory $work|Out-Null
    $old=Join-Path $work 'original.txt';$moved=Join-Path $work 'renamed.txt'
    [IO.File]::WriteAllText($old,'original identity')
    $p=Start-Ui 'selection' ('--skip-onboarding "'+$work+'"')
    try{
        $ui=Get-Ui $p.MainWindowHandle
        Select-Ui (Require-Name $ui 'original.txt')
        Start-Sleep -Milliseconds 600
        [IO.File]::Move($old,$moved);[IO.File]::WriteAllText($old,'replacement')
        Click-Name $ui '刷新 (F5)'
        $item=Require-Name $ui 'renamed.txt'
        $selection=[System.Windows.Automation.SelectionItemPattern]::Pattern
        if(!$item.GetCurrentPattern($selection).Current.IsSelected -or (Require-Name $ui 'original.txt').GetCurrentPattern($selection).Current.IsSelected){throw 'Selection restored to wrong identity'}
        Capture-Case $p 'selection-identity'
        return [ordered]@{case='selection';passed=$true;externalRename=$true;replacementExcluded=$true}
    }finally{Close-App $p}
}
function Test-Av {
    $work=Join-Path $run 'av-fixture';New-Item -ItemType Directory $work|Out-Null
    $source=Join-Path $work 'clip.mp4'
    Copy-Item -LiteralPath (Join-Path (Split-Path -Parent $root) 'native-bridge/tests/fixtures/av-h264-aac.mp4') -Destination $source
    $hash=(Get-FileHash $source).Hash
    $p=Start-Ui 'av' ''
    try{
        $ui=Get-Ui $p.MainWindowHandle;Click-Name $ui '快速定制';Click-Name $ui '下一步'
        (Require-Name $ui '图片、PDF 与音视频工具').GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
        Click-Name $ui '开始使用';Wait-File (Join-Path $run 'data-av\preferences.json')
        Set-Address $p $ui $work;Select-Ui (Require-Name $ui 'clip.mp4');Click-Name $ui '图片、PDF 与音视频工具'
        Select-Combo $ui '输出音频格式' 'PCM (.wav)'
        (Require-Name $ui '确认仅导出音轨，视频及容器元数据不会保留。').GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
        Capture-Case $p 'av-extract'
        Click-Name $ui '预检';Click-Name $ui '生成'
        $out=Join-Path $work 'clip-audio.wav';Wait-File $out 30000
        $bytes=[IO.File]::ReadAllBytes($out)
        if($bytes.Length -lt 1000 -or [Text.Encoding]::ASCII.GetString($bytes,0,4) -ne 'RIFF' -or (Get-FileHash $source).Hash -ne $hash){throw 'Invalid audio output or source modified'}
        Capture-Case $p 'av-result'
        return [ordered]@{case='av';passed=$true;bytes=$bytes.Length;sourcePreserved=$true}
    }finally{Close-App $p}
}
function Test-Developer {
    $work=Join-Path $run 'developer-fixture';New-Item -ItemType Directory $work|Out-Null
    $git=Join-Path $env:ProgramFiles 'Git\mingw64\bin\git.exe'
    if(!(Test-Path $git)){throw 'Trusted Git fixture executable absent'}
    & $git -C $work init --initial-branch=fixture-main --quiet
    if($LASTEXITCODE){throw 'Git fixture init failed'}
    [IO.File]::WriteAllText((Join-Path $work 'untracked.txt'),'fixture')
    $p=Start-Ui 'developer' ''
    try{
        $ui=Get-Ui $p.MainWindowHandle;Click-Name $ui '快速定制';Click-Name $ui '下一步'
        (Require-Name $ui '开发者工具').GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
        Click-Name $ui '开始使用';Wait-File (Join-Path $run 'data-developer\preferences.json')
        Set-Address $p $ui $work;Select-Ui (Require-Name $ui 'untracked.txt');Click-Name $ui '开发者工具'
        Click-Name $ui '继续'
        [void](Require-Name $ui 'fixture-main');[void](Require-Name $ui '??    untracked.txt')
        Capture-Case $p 'developer-git';Click-Name $ui '关闭'
        Click-Name $ui '开发者工具';Select-Combo $ui '工具' '复制路径与引用';Click-Name $ui '继续'
        Select-Combo $ui '复制格式' '文件 URI'
        $field=Require-Name $ui '实际内容'
        $actual=$field.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value
        if($actual -notlike 'file:///*untracked.txt'){throw "Wrong URI: $actual"}
        Capture-Case $p 'developer-uri';Click-Name $ui '取消'
        return [ordered]@{case='developer';passed=$true;gitStatus=$true;fileUri=$actual}
    }finally{Close-App $p}
}
function Test-PickerModes {
    $work=Join-Path $run 'picker modes';New-Item -ItemType Directory $work|Out-Null
    $sub=Join-Path $work 'folder';New-Item -ItemType Directory $sub|Out-Null
    $existing=Join-Path $work 'existing.txt';[IO.File]::WriteAllText($existing,'preserve me')
    foreach($mode in @('save','folder','path','cancel')){
        $result=Join-Path $run ('picker-'+$mode+'.json')
        $actual=if($mode -eq 'cancel'){'open'}else{$mode}
        $p=Start-Ui ('picker-'+$mode) ('--picker '+$actual+' "'+$work+'" "'+$result+'"')
        try{
            $ui=Get-Ui $p.MainWindowHandle
            if($mode -eq 'save'){
                [void](Require-Name $ui 'existing.txt');Set-Value $ui '文件名' 'existing.txt';Click-Name $ui '保存'
                Capture-Case $p 'picker-existing';Click-Name $ui '使用此路径'
            }elseif($mode -eq 'cancel'){[void](Require-Name $ui 'existing.txt');Click-Name $ui '取消'}
            else{Select-Ui (Require-Name $ui $(if($mode -eq 'folder'){'folder'}else{'existing.txt'}));Capture-Case $p ('picker-'+$mode);Click-Name $ui '选择'}
            if(!$p.WaitForExit(8000)){throw 'Picker not closed'}
            if($mode -eq 'cancel'){if($p.ExitCode -ne 1 -or (Test-Path $result)){throw 'Cancelled picker returned a path'};continue}
            if($p.ExitCode -ne 0){throw "Picker exit $($p.ExitCode)"}
            $value=Get-Content $result -Raw -Encoding UTF8|ConvertFrom-Json
            $expected=if($mode -eq 'folder'){$sub}else{$existing}
            if(@($value.paths).Count -ne 1 -or $value.paths[0] -ne $expected){throw "Wrong picker path for $mode"}
            if([IO.File]::ReadAllText($existing) -ne 'preserve me'){throw 'Picker wrote file'}
        }finally{Close-App $p}
    }
    return [ordered]@{case='picker-modes';passed=$true;save=$true;folder=$true;path=$true;cancel=$true;noOverwrite=$true}
}
function Test-SystemPicker {
    $work=Join-Path $run 'system-picker-fixture';New-Item -ItemType Directory $work|Out-Null
    $existing=Join-Path $work 'existing.txt';[IO.File]::WriteAllText($existing,'preserve')
    $results=@{}
    foreach($mode in @('open','save','folder','cancel')){
        $result=Join-Path $run ('system-picker-'+$mode+'.json')
        $actual=if($mode -eq 'cancel'){'open'}else{$mode}
        $args='--picker '+$actual+' "'+$work+'" "'+$result+'"'
        if($actual -eq 'save'){$args+=' --name fresh.txt --ext txt'}
        if($actual -eq 'open'){$args+=' --ext txt'}
        $p=Start-Ui ('system-picker-'+$mode) $args;$main=$p.MainWindowHandle;$dialog=[IntPtr]::Zero
        try{
            $ui=Get-Ui $main;[void][FileStudioCapture]::SetForegroundWindow($main)
            Click-Name $ui '使用系统选择器'
            $watch=[Diagnostics.Stopwatch]::StartNew()
            do{
                $candidate=[FileStudioCapture]::GetForegroundWindow()
                $owner=[FileStudioCapture]::GetWindow($candidate,4)
                while($owner -ne [IntPtr]::Zero -and $owner -ne $main){$owner=[FileStudioCapture]::GetWindow($owner,4)}
                if($owner -eq $main){$dialog=$candidate;break};Start-Sleep -Milliseconds 100
            }while($watch.ElapsedMilliseconds -lt 10000)
            if($dialog -eq [IntPtr]::Zero){throw 'No foreground system dialog owned by picker'}
            $native=Get-Ui $dialog
            Save-Capture $dialog (Join-Path $run ('system-dialog-'+$mode+'.png'))
            if($mode -eq 'cancel'){
                [System.Windows.Forms.SendKeys]::SendWait('{ESC}');Start-Sleep -Milliseconds 500
                if($p.HasExited -or (Test-Path $result)){throw 'Native cancel changed picker result'}
                Click-Name $ui '取消'
            }else{
                $button=New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::AutomationIdProperty,'1')
                $buttonType=New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty,[System.Windows.Automation.ControlType]::Button)
                $ok=$native.FindFirst([System.Windows.Automation.TreeScope]::Descendants,(New-Object System.Windows.Automation.AndCondition($button,$buttonType)))
                if(!$ok){
                    $buttonName=if($actual -eq 'open'){'^(打开|Open)(\s|\(|$)'}elseif($actual -eq 'save'){'^(保存|Save)(\s|\(|$)'}else{'^(选择文件夹|Select Folder|选择|Select)(\s|\(|$)'}
                    $ok=$native.FindAll([System.Windows.Automation.TreeScope]::Descendants,$buttonType)|Where-Object{$_.Current.Name -match $buttonName}|Select-Object -First 1
                }
                if($actual -eq 'open'){
                    $filename=Require-Name $native 'existing.txt';Select-Ui $filename
                }
                $pattern=$null
                if($ok -and $ok.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern,[ref]$pattern)){$pattern.Invoke()}elseif($ok){
                    $rect=$ok.Current.BoundingRectangle
                    $hit=[System.Windows.Automation.AutomationElement]::FromPoint([System.Windows.Point]::new(($rect.Left+$rect.Right)/2,($rect.Top+$rect.Bottom)/2))
                    if($hit.Current.ProcessId -ne $native.Current.ProcessId -or [FileStudioCapture]::GetForegroundWindow() -ne $dialog){throw 'Native dialog confirmation is occluded'}
                    [FileStudioCapture]::MoveMouse([int](($rect.Left+$rect.Right)/2),[int](($rect.Top+$rect.Bottom)/2));[FileStudioCapture]::mouse_event(2,0,0,0,[UIntPtr]::Zero);[FileStudioCapture]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
                }else{
                    $idok=[FileStudioCapture]::GetDlgItem($dialog,1)
                    $rect=New-Object FileStudioCapture+RECT
                    if($idok -eq [IntPtr]::Zero -or ![FileStudioCapture]::GetWindowRect($idok,[ref]$rect)){throw 'Native dialog IDOK not found'}
                    $point=New-Object FileStudioCapture+POINT;$point.X=[int](($rect.L+$rect.R)/2);$point.Y=[int](($rect.T+$rect.B)/2)
                    if([FileStudioCapture]::GetAncestor([FileStudioCapture]::WindowFromPoint($point),2) -ne $dialog -or [FileStudioCapture]::GetForegroundWindow() -ne $dialog){throw 'Native dialog IDOK is occluded'}
                    [FileStudioCapture]::MoveMouse($point.X,$point.Y);[FileStudioCapture]::mouse_event(2,0,0,0,[UIntPtr]::Zero);[FileStudioCapture]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
                }
            }
            if(!$p.WaitForExit(10000)){throw 'System picker did not publish result and exit'}
            if($mode -eq 'cancel'){if($p.ExitCode -ne 1 -or (Test-Path $result)){throw 'Wrong cancel result'}}else{
                if($p.ExitCode -ne 0 -or !(Test-Path $result)){throw 'Wrong system picker exit'}
                $value=Get-Content $result -Raw -Encoding UTF8|ConvertFrom-Json
                $expected=if($mode -eq 'open'){$existing}elseif($mode -eq 'save'){Join-Path $work 'fresh.txt'}else{$work}
                if(@($value.paths).Count -ne 1 -or $value.paths[0] -ne $expected){throw ('Wrong system picker path: '+$value.paths[0])}
            }
            if((Test-Path (Join-Path $work 'fresh.txt')) -or [IO.File]::ReadAllText($existing) -ne 'preserve'){throw 'System picker wrote a file'}
            $results[$mode]=$true
        }finally{
            if(!$p.HasExited -and $dialog -ne [IntPtr]::Zero -and [FileStudioCapture]::GetForegroundWindow() -eq $dialog){[System.Windows.Forms.SendKeys]::SendWait('{ESC}');Start-Sleep -Milliseconds 300}
            Close-App $p
        }
    }
    return [ordered]@{case='system-picker';passed=$true;open=$results.open;save=$results.save;folder=$results.folder;cancel=$results.cancel;noWrites=$true}
}
function Test-PickerCaller {
    $work=Join-Path $run 'caller 空格 & 中文';$tmp=Join-Path $run 'caller-temp'
    New-Item -ItemType Directory -Force $work,$tmp|Out-Null
    $one=Join-Path $work '一号.txt';$two=Join-Path $work '二号.txt'
    [IO.File]::WriteAllText($one,'one');[IO.File]::WriteAllText($two,'two')
    $adapter=Join-Path $root 'scripts/Invoke-FileStudioPicker.ps1'
    $results=@{}
    foreach($mode in @('open','save','cancel','timeout')){
        $old=@(Get-Process FileStudio.WinUI -ErrorAction SilentlyContinue|ForEach-Object Id)
        $job=Start-Job -ArgumentList $adapter,$exe,$work,$tmp,$mode -ScriptBlock {
            param($adapter,$exe,$work,$tmp,$mode)
            $ErrorActionPreference='Stop';$env:TEMP=$tmp;$env:TMP=$tmp
            if($mode -eq 'timeout'){
                try{& $adapter -Mode open -InitialDirectory $work -Executable $exe -TimeoutSeconds 1;throw 'Timeout unexpectedly succeeded'}
                catch{if($_.Exception.Message -notlike 'Picker timed out*'){throw};[pscustomobject]@{timedOut=$true}}
            }elseif($mode -eq 'save'){& $adapter -Mode save -InitialDirectory $work -Executable $exe -Name '新 文档.txt' -Extension txt -TimeoutSeconds 30}
            elseif($mode -eq 'open'){& $adapter -Mode open -InitialDirectory $work -Executable $exe -Extension txt -Multiple -TimeoutSeconds 30}
            else{& $adapter -Mode open -InitialDirectory $work -Executable $exe -TimeoutSeconds 30}
        }
        $p=$null
        try{
            if($mode -ne 'timeout'){
                $sw=[Diagnostics.Stopwatch]::StartNew()
                do{
                    $p=Get-Process FileStudio.WinUI -ErrorAction SilentlyContinue|Where-Object {$_.Id -notin $old -and $_.MainWindowHandle -ne 0 -and $_.Path -eq $exe}|Select-Object -First 1
                    if(!$p){Start-Sleep -Milliseconds 100}
                }while(!$p -and $sw.ElapsedMilliseconds -lt 15000 -and $job.State -eq 'Running')
                if(!$p){throw "Caller did not open picker for $mode"}
                $ui=Get-Ui $p.MainWindowHandle
                [void](Require-Name $ui '一号.txt')
                if($mode -eq 'open'){
                    Select-Ui (Require-Name $ui '一号.txt')
                    (Require-Name $ui '二号.txt').GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).AddToSelection()
                    Capture-Case $p 'caller-multiple'
                    Click-Name $ui '打开'
                }elseif($mode -eq 'save'){
                    if((Require-Name $ui '文件名').GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value -ne '新 文档.txt'){throw 'Default filename quoting failed'}
                    Click-Name $ui '保存'
                }else{Click-Name $ui '取消'}
            }
            if(!(Wait-Job $job -Timeout 40)){throw "Caller job stalled: $mode"}
            $value=Receive-Job $job -ErrorAction Stop
            if($job.State -ne 'Completed'){throw "Caller failed: $mode"}
            if($mode -eq 'open'){
                if($value.cancelled -or @($value.paths).Count -ne 2 -or $one -notin $value.paths -or $two -notin $value.paths){throw 'Invalid multiple-open caller result'}
            }elseif($mode -eq 'save'){
                $expected=Join-Path $work '新 文档.txt'
                if($value.cancelled -or $value.existingSaveTarget -or @($value.paths).Count -ne 1 -or $value.paths[0] -ne $expected -or (Test-Path -LiteralPath $expected)){throw 'Invalid save caller result or unexpected file write'}
            }elseif($mode -eq 'cancel'){
                if(!$value.cancelled -or @($value.paths).Count -ne 0){throw 'Invalid cancelled caller result'}
            }elseif(!$value.timedOut){throw 'Timeout not reported'}
            if(@(Get-ChildItem -LiteralPath $tmp -Directory -Filter 'FileStudioCaller-*').Count){throw 'Caller result directory leaked'}
            if($p){$p.Refresh();if(!$p.HasExited){throw 'Caller picker did not exit'}}
            $results[$mode]=$true
        }finally{
            if($p){Close-App $p}
            if($job.State -eq 'Running'){Stop-Job $job}
            Remove-Job $job -Force
        }
    }
    return [ordered]@{case='picker-caller';passed=$true;unicodeAndSpaces=$true;multiple=$results.open;saveNew=$results.save;cancel=$results.cancel;timeout=$results.timeout;resultCleanup=$true}
}
function Test-MediaTools {
    $work=Join-Path $run 'media-fixture';New-Item -ItemType Directory -Force $work|Out-Null
    $source=Join-Path $work 'source.png'
    $bmp=New-Object Drawing.Bitmap(120,80)
    $g=[Drawing.Graphics]::FromImage($bmp)
    try{$g.Clear([Drawing.Color]::CornflowerBlue);$bmp.Save($source,[Drawing.Imaging.ImageFormat]::Png)}finally{$g.Dispose();$bmp.Dispose()}
    $hash=(Get-FileHash $source).Hash
    $p=Start-Ui 'media' ''
    try{
        $ui=Get-Ui $p.MainWindowHandle;Click-Name $ui '快速定制';Click-Name $ui '下一步'
        (Require-Name $ui '图片、PDF 与音视频工具').GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
        Click-Name $ui '开始使用';Wait-File (Join-Path $run 'data-media\preferences.json')
        Set-Address $p $ui $work;Select-Ui (Require-Name $ui 'source.png');Click-Name $ui '图片、PDF 与音视频工具'
        Set-Value $ui '缩放宽度（像素）' '60';Set-Value $ui '缩放高度（像素）' '40'
        Select-Combo $ui '旋转角度' '90°'
        (Require-Name $ui '确认重新编码会移除原始 EXIF / ICC 等元数据；JPEG、BMP 将透明区域填白。').GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
        Capture-Case $p 'media-convert'
        Click-Name $ui '预检';Click-Name $ui '生成'
        $out=Join-Path $work 'source-converted.png';Wait-File $out
        $image=[Drawing.Image]::FromFile($out)
        try{if($image.Width -ne 40 -or $image.Height -ne 60){throw 'Wrong output dimensions'}}finally{$image.Dispose()}
        if((Get-FileHash $source).Hash -ne $hash){throw 'Source modified'}
        Capture-Case $p 'media-result'
        return [ordered]@{case='media';passed=$true;width=40;height=60;sourcePreserved=$true}
    }finally{Close-App $p}
}
function Test-PdfStructure {
    $work=Join-Path $run 'pdf-fixture';New-Item -ItemType Directory $work|Out-Null
    $fixture=Join-Path (Split-Path -Parent $root) 'native-bridge/tests/pdf_ui_fixture.py'
    python $fixture create $work
    if($LASTEXITCODE){throw 'PDF fixture creation failed'}
    $hashA=(Get-FileHash (Join-Path $work 'a.pdf')).Hash
    $hashB=(Get-FileHash (Join-Path $work 'b.pdf')).Hash
    $p=Start-Ui 'pdf-structure' ''
    try{
        $ui=Get-Ui $p.MainWindowHandle;Click-Name $ui '快速定制';Click-Name $ui '下一步'
        (Require-Name $ui '图片、PDF 与音视频工具').GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
        Click-Name $ui '开始使用';Wait-File (Join-Path $run 'data-pdf-structure/preferences.json')
        Set-Address $p $ui $work
        $consent='确认新 PDF 不保留原文档级元数据、书签等；检测到签名、加密、交互表单、注释等不支持的内容时拒绝操作。'
        Select-Ui (Require-Name $ui 'a.pdf');Click-Name $ui '图片、PDF 与音视频工具'
        Select-Combo $ui 'PDF 操作' '提取页面'
        Set-Value $ui '页码范围（例如 1,3-5；按输入顺序提取）' '3,1'
        (Require-Name $ui $consent).GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
        Capture-Case $p 'pdf-extract'
        Click-Name $ui '预检';Click-Name $ui '生成';Wait-File (Join-Path $work 'a-extracted.pdf') 30000
        [void](Require-Name $ui 'a-extracted.pdf')
        Select-Ui (Require-Name $ui 'a.pdf');Click-Name $ui '图片、PDF 与音视频工具'
        Select-Combo $ui 'PDF 操作' '旋转页面'
        Set-Value $ui '页码范围（例如 1,3-5；按输入顺序提取）' '2'
        (Require-Name $ui $consent).GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
        Click-Name $ui '预检';Click-Name $ui '生成';Wait-File (Join-Path $work 'a-rotated.pdf') 30000
        [void](Require-Name $ui 'a-rotated.pdf')
        Start-Sleep -Milliseconds 650
        Select-Ui (Require-Name $ui 'a.pdf')
        (Require-Name $ui 'b.pdf').GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).AddToSelection()
        Click-Name $ui '图片、PDF 与音视频工具'
        (Require-Name $ui $consent).GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
        Select-Ui (Require-Name $ui '2. b.pdf');Click-Name $ui '上移'
        Capture-Case $p 'pdf-merge-order'
        Set-Value $ui '输出文件名' 'merged.pdf'
        Click-Name $ui '预检';Click-Name $ui '生成';Wait-File (Join-Path $work 'merged.pdf') 30000
        python $fixture verify $work
        if($LASTEXITCODE -or (Get-FileHash (Join-Path $work 'a.pdf')).Hash -ne $hashA -or (Get-FileHash (Join-Path $work 'b.pdf')).Hash -ne $hashB){throw 'PDF output verification failed'}
        Capture-Case $p 'pdf-structure-result'
        return [ordered]@{case='pdf-structure';passed=$true;extract=$true;rotate=$true;merge=$true;vectorAndTextPreserved=$true;sourcePreserved=$true}
    }finally{Close-App $p}
}
function Test-Apps {
    $p=Start-Ui 'apps' ''
    try{
        $ui=Get-Ui $p.MainWindowHandle;Click-Name $ui '快速定制';Click-Name $ui '下一步'
        (Require-Name $ui '应用管理').GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
        Click-Name $ui '开始使用';Wait-File (Join-Path $run 'data-apps\preferences.json')
        Click-Name $ui '应用管理'
        [void](Require-Name $ui '已登记桌面应用')
        Capture-Case $p 'apps'
        Click-Name $ui '关闭'
        return [ordered]@{case='apps';passed=$true;readOnly=$true}
    }finally{Close-App $p}
}
function Test-Pagination {
    $work=Join-Path $run 'pagination-fixture';New-Item -ItemType Directory -Force $work|Out-Null
    for($i=0;$i -lt 700;$i++){[IO.File]::WriteAllText((Join-Path $work ('row-{0:d4}.txt' -f $i)),'page')}
    $p=Start-Ui 'pagination' ('--skip-onboarding "'+$work+'"')
    try{
        $ui=Get-Ui $p.MainWindowHandle
        [void](Require-Name $ui 'row-0000.txt')
        [void](Require-Name $ui '加载更多 · 已读取 256 / 700')
        Capture-Case $p 'pagination-first'
        Click-Name $ui '加载更多 · 已读取 256 / 700'
        [void](Require-Name $ui '加载更多 · 已读取 512 / 700')
        Click-Name $ui '加载更多 · 已读取 512 / 700'
        [void](Require-Name $ui '700 项')
        Capture-Case $p 'pagination-complete'
        Set-Value $ui '搜索当前文件夹' 'row-0699'
        [void](Require-Name $ui 'row-0699.txt')
        Capture-Case $p 'pagination-filter'
        return [ordered]@{case='pagination';passed=$true;files=700;firstBatch=256;lastRowFound=$true}
    }finally{Close-App $p}
}
function Test-LargeDirectory {
    $work=Join-Path $run 'large';New-Item -ItemType Directory -Force $work|Out-Null
    python -c "import pathlib,sys;p=pathlib.Path(sys.argv[1]);[(p/('row-%06d.txt'%i)).touch() for i in range(100000)]" $work
    if($LASTEXITCODE){throw '100k file fixture failed'}
    $clock=[Diagnostics.Stopwatch]::StartNew()
    $env:FILESTUDIO_STARTUP_TRACE=Join-Path $run 'startup-large.jsonl'
    try{$p=Start-Ui 'large-directory' ('--skip-onboarding "'+$work+'"')}finally{Remove-Item Env:FILESTUDIO_STARTUP_TRACE -ErrorAction SilentlyContinue}
    $handleMs=$clock.ElapsedMilliseconds
    try{
        $ui=Get-Ui $p.MainWindowHandle
        [void](Require-Name $ui 'row-000000.txt' 60000)
        $firstMs=$clock.ElapsedMilliseconds
        [void](Require-Name $ui '加载更多 · 已读取 256 / 100,000')
        Capture-Case $p 'large-first-page'
        $clock.Restart()
        Invoke-Ui (Require-Name $ui '加载更多 · 已读取 256 / 100,000')
        [void](Require-Name $ui '加载更多 · 已读取 512 / 100,000')
        $pageMs=$clock.ElapsedMilliseconds
        Start-Sleep -Seconds 2;$full=Get-Tree $p.Id
        $clock.Restart()
        Set-Value $ui '搜索当前文件夹' 'row-099999'
        [void](Require-Name $ui 'row-099999.txt' 60000)
        $filterMs=$clock.ElapsedMilliseconds
        $clock.Restart();Select-Ui (Require-Name $ui 'row-099999.txt')
        [void](Require-Name $ui '1 项    已选择 1 项')
        $selectMs=$clock.ElapsedMilliseconds
        Capture-Case $p 'large-filtered'
        Start-Sleep -Seconds 2;$filtered=Get-Tree $p.Id
        return [ordered]@{case='large-directory';passed=$true;files=100000;windowHandleMs=$handleMs;firstRowUiaMs=$firstMs;nextPageUiaMs=$pageMs;filterUiaMs=$filterMs;selectionUiaMs=$selectMs;fullSnapshot=$full;filteredSnapshot=$filtered;measurement='Real filesystem and UIA, includes UIA polling; OS cache uncontrolled'}
    }finally{Close-App $p}
}
function Test-SelectionCommands {
    $work=Join-Path $run 'selection-commands';New-Item -ItemType Directory -Force $work|Out-Null
    foreach($name in @('a.txt','b.txt','c.txt')){[IO.File]::WriteAllText((Join-Path $work $name),$name)}
    $p=Start-Ui 'selection-commands' ('--skip-onboarding "'+$work+'"')
    try{
        $ui=Get-Ui $p.MainWindowHandle
        Select-Ui (Require-Name $ui 'a.txt')
        Click-Name $ui '视图';Click-Name $ui '切换复选框模式'
        $selection=[System.Windows.Automation.SelectionItemPattern]::Pattern
        $a=Require-Name $ui 'a.txt';$b=Require-Name $ui 'b.txt';$c=Require-Name $ui 'c.txt'
        if(!$a.GetCurrentPattern($selection).Current.IsSelected){throw 'Selection lost when switching checkbox mode'}
        $b.GetCurrentPattern($selection).AddToSelection()
        if(!$b.GetCurrentPattern($selection).Current.IsSelected){throw 'Checkbox multiselection not active'}
        [void][FileStudioCapture]::SetForegroundWindow($p.MainWindowHandle);$a.SetFocus()
        [System.Windows.Forms.SendKeys]::SendWait('^i');Start-Sleep -Milliseconds 350
        if($a.GetCurrentPattern($selection).Current.IsSelected -or $b.GetCurrentPattern($selection).Current.IsSelected -or !$c.GetCurrentPattern($selection).Current.IsSelected){throw 'Invert did not use loaded selection'}
        Capture-Case $p 'selection-checkbox-invert'
        [System.Windows.Forms.SendKeys]::SendWait('^a');Start-Sleep -Milliseconds 350
        if(@($a,$b,$c|Where-Object{$_.GetCurrentPattern($selection).Current.IsSelected}).Count -ne 3){throw 'Select loaded failed'}
        [System.Windows.Forms.SendKeys]::SendWait('^+a');Start-Sleep -Milliseconds 350
        if(@($a,$b,$c|Where-Object{$_.GetCurrentPattern($selection).Current.IsSelected}).Count -ne 0){throw 'Clear selection failed'}
        return [ordered]@{case='selection-commands';passed=$true;checkbox=$true;invert=$true;selectLoaded=$true;clear=$true}
    }finally{Close-App $p}
}
function Test-DirectoryViews {
    $a=Join-Path $run 'view-a';$b=Join-Path $run 'view-b'
    New-Item -ItemType Directory -Force $a,$b|Out-Null
    [IO.File]::WriteAllText((Join-Path $a 'visible.txt'),'a')
    [IO.File]::WriteAllText((Join-Path $a 'hidden.txt'),'hidden')
    [IO.File]::SetAttributes((Join-Path $a 'hidden.txt'),[IO.FileAttributes]::Hidden)
    [IO.File]::WriteAllText((Join-Path $b 'other.txt'),'b')
    $p=Start-Ui 'directory-views' ('--skip-onboarding "'+$a+'"')
    try{
        $ui=Get-Ui $p.MainWindowHandle
        [void](Require-Name $ui 'visible.txt')
        Click-Name $ui '名称 ↑'
        [void](Require-Name $ui '名称 ↓')
        Click-Name $ui '视图';Click-Name $ui '显示 / 隐藏隐藏项目'
        [void](Require-Name $ui 'hidden.txt')
        Click-Name $ui '图标网格视图'
        Start-Sleep -Milliseconds 350
        $medium=(Require-Name $ui 'visible.txt').Current.BoundingRectangle.Height
        Click-Name $ui '视图';Click-Name $ui '大图标'
        Start-Sleep -Milliseconds 350
        $large=(Require-Name $ui 'visible.txt').Current.BoundingRectangle.Height
        if($large -le $medium){throw "Icon size did not increase: $medium -> $large"}
        Capture-Case $p 'directory-view-large'
        Set-Address $p $ui $b
        [void](Require-Name $ui 'other.txt')
        [void](Require-Name $ui '名称 ↑')
        Set-Address $p $ui $a
        [void](Require-Name $ui 'hidden.txt')
        if((Require-Name $ui 'visible.txt').Current.BoundingRectangle.Height -lt ($large-2)){throw 'Directory view not restored'}
        Close-App $p
        $p=Start-Ui 'directory-views' ('--skip-onboarding "'+$a+'"')
        $ui=Get-Ui $p.MainWindowHandle
        [void](Require-Name $ui 'hidden.txt')
        if((Require-Name $ui 'visible.txt').Current.BoundingRectangle.Height -lt ($large-2)){throw 'Grid size not restored across restart'}
        Click-Name $ui '详细信息视图'
        [void](Require-Name $ui '名称 ↓')
        Click-Name $ui '视图';Click-Name $ui '恢复此目录默认视图'
        [void](Require-Name $ui '名称 ↑')
        if(Wait-Name $ui 'hidden.txt' 800){throw 'Hidden flag was not reset'}
        Capture-Case $p 'directory-view-reset'
        return [ordered]@{case='directory-views';passed=$true;separateDirectory=$true;restart=$true;sortRestored=$true;hiddenRestored=$true;mediumHeight=$medium;largeHeight=$large;reset=$true}
    }finally{Close-App $p}
}
function Test-SessionRestore {
    $a=Join-Path $run 'session-a';$b=Join-Path $run 'session-b';$c=Join-Path $run 'session-c'
    New-Item -ItemType Directory -Force $a,$b,$c|Out-Null
    [IO.File]::WriteAllText((Join-Path $a 'a.txt'),'a');[IO.File]::WriteAllText((Join-Path $b 'b.txt'),'b');[IO.File]::WriteAllText((Join-Path $c 'c.txt'),'c')
    $p=Start-Ui 'session-restore' ''
    $prefs=Join-Path $run 'data-session-restore/preferences.json'
    try{
        $ui=Get-Ui $p.MainWindowHandle;Click-Name $ui '直接使用';Wait-File $prefs
        Set-Address $p $ui $a;[void](Require-Name $ui 'a.txt')
        Click-Name $ui '设置'
        Select-Combo $ui '启动时打开' '上次正常关闭的会话'
        Click-Name $ui '应用'
        [void][FileStudioCapture]::SetForegroundWindow($p.MainWindowHandle)
        (Require-Name $ui 'a.txt').SetFocus()
        [System.Windows.Forms.SendKeys]::SendWait('^t')
        Start-Sleep -Milliseconds 500
        Set-Address $p $ui $b;[void](Require-Name $ui 'b.txt')
        Click-Name $ui '搜索文件、位置或操作  Ctrl+K'
        Select-Ui (Require-Name $ui '命令 · 双窗格')
        Click-Name $ui '打开'
        Start-Sleep -Milliseconds 500
        $condition=New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty,'编辑地址 (Ctrl+L)')
        $edit=$ui.FindAll([System.Windows.Automation.TreeScope]::Descendants,$condition)
        if($edit.Count -ne 2){throw "Expected two panes, got $($edit.Count)"}
        Invoke-Ui $edit[1];Start-Sleep -Milliseconds 200
        Set-Value $ui '地址栏' $c;[System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
        [void](Require-Name $ui 'c.txt')
        [void](Require-Name $ui 'b.txt')
        Select-Ui (Require-Name $ui 'b.txt');Select-Ui (Require-Name $ui 'c.txt')
        Start-Sleep -Milliseconds 500
        Capture-Case $p 'session-before-close'
        Close-App $p
        $value=Get-Content -LiteralPath $prefs -Raw -Encoding UTF8|ConvertFrom-Json
        if($value.startup -ne 'session' -or @($value.session.tabs).Count -ne 2 -or $value.session.active -ne 1 -or $value.session.tabs[1].right.path -ne $c){throw 'Saved session does not match actual layout'}
        if(@($value.session.tabs[1].left.selection).Count -ne 1 -or @($value.session.tabs[1].right.selection).Count -ne 1){throw 'Selection identity not saved'}
        [IO.File]::Move((Join-Path $c 'c.txt'),(Join-Path $c 'renamed.txt'));[IO.File]::WriteAllText((Join-Path $c 'c.txt'),'replacement')
        $p=Start-Ui 'session-restore' ''
        $ui=Get-Ui $p.MainWindowHandle
        [void](Require-Name $ui 'b.txt');[void](Require-Name $ui 'c.txt')
        $pattern=[System.Windows.Automation.SelectionItemPattern]::Pattern
        if(!(Require-Name $ui 'b.txt').GetCurrentPattern($pattern).Current.IsSelected -or (Require-Name $ui 'c.txt').GetCurrentPattern($pattern).Current.IsSelected){throw 'Cross-session selection identity mismatch'}
        Capture-Case $p 'session-restored'
        $tab=Require-Name $ui 'session-a'
        Select-Ui $tab;[void](Require-Name $ui 'a.txt')
        Click-Name $ui '设置'
        $private=Require-Name $ui '私人浏览：不保存新的目录视图或会话'
        $private.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
        Click-Name $ui '应用'
        Close-App $p
        $p=Start-Ui 'session-restore' ''
        $ui=Get-Ui $p.MainWindowHandle
        [void](Require-Name $ui '常用位置')
        if(Wait-Name $ui 'a.txt' 500){throw 'Private browsing restored session'}
        return [ordered]@{case='session-restore';passed=$true;tabs=2;split=$true;activeTabRestored=$true;privateStartup=$true;selectionRestored=$true;replacementExcluded=$true}
    }finally{Close-App $p}
}
function Test-Organization {
    $work=Join-Path $run 'organization-fixture';New-Item -ItemType Directory -Force $work|Out-Null
    $file=Join-Path $work 'reference.txt';[IO.File]::WriteAllText($file,'reference')
    $p=Start-Ui 'organization' ''
    try{
        $ui=Get-Ui $p.MainWindowHandle
        Click-Name $ui '快速定制';Click-Name $ui '下一步'
        $check=Require-Name $ui '集合与工作空间'
        $check.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
        Click-Name $ui '开始使用'
        Wait-File (Join-Path $run 'data-organization\preferences.json')
        Set-Address $p $ui $work
        Select-Ui (Require-Name $ui 'reference.txt')
        Click-Name $ui '集合与工作空间';Click-Name $ui '新建'
        Set-Value $ui '名称' '验收集合';Click-Name $ui '新建'
        Select-Ui (Require-Name $ui '集合  ·  验收集合  (0)')
        Click-Name $ui '打开';Select-Combo $ui '操作' '加入当前选区';Click-Name $ui '执行'
        [void](Require-Name $ui $file)
        Capture-Case $p 'organization-reference'
        Click-Name $ui '返回';Click-Name $ui '关闭'
        if([IO.File]::ReadAllText($file) -ne 'reference'){throw 'Original changed'}
        return [ordered]@{case='organization';passed=$true;referenceAdded=$true;sourcePreserved=$true}
    }finally{Close-App $p}
}
function Set-Address($p,$ui,[string]$path){
    Click-Name $ui '编辑地址 (Ctrl+L)'
    Set-Value $ui '地址栏' $path
    [void][FileStudioCapture]::SetForegroundWindow($p.MainWindowHandle)
    [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
    Start-Sleep -Milliseconds 600
}
function Test-ExtendedPlugins {
    $work=Join-Path $run 'plugin-fixture'
    New-Item -ItemType Directory -Force $work,(Join-Path $work 'empty-dir')|Out-Null
    $archiveSource=Join-Path $run 'archive-source'
    New-Item -ItemType Directory -Force $archiveSource|Out-Null
    [IO.File]::WriteAllText((Join-Path $archiveSource 'member.txt'),'zip payload')
    [IO.Compression.ZipFile]::CreateFromDirectory($archiveSource,(Join-Path $work 'sample.zip'))
    [IO.File]::WriteAllText((Join-Path $work 'duplicate-a.txt'),'same payload')
    [IO.File]::WriteAllText((Join-Path $work 'duplicate-b.txt'),'same payload')
    [IO.File]::WriteAllText((Join-Path $work 'unique-index-name.md'),'unique text')
    [IO.File]::WriteAllText((Join-Path $work 'locked.txt'),'locked payload')
    $p=Start-Ui 'extended-plugins' ''
    $results=[ordered]@{case='extended-plugins';passed=$false}
    try{
        $ui=Get-Ui $p.MainWindowHandle
        Click-Name $ui '快速定制'
        Click-Name $ui '下一步'
        foreach($name in @('空间分析','搜索与名称索引','压缩与解压 (ZIP/TAR/TAR.GZ)','文件占用诊断')){
            $check=Require-Name $ui $name
            $toggle=$check.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
            if($toggle.Current.ToggleState -ne [System.Windows.Automation.ToggleState]::On){$toggle.Toggle()}
        }
        Click-Name $ui '开始使用'
        Wait-File (Join-Path $run 'data-extended-plugins\preferences.json')
        Set-Address $p $ui $work
        $zip=Require-Name $ui 'sample.zip'
        Select-Ui $zip
        Click-Name $ui '压缩与解压 (ZIP/TAR/TAR.GZ)'
        Click-Name $ui '继续'
        [void](Require-Name $ui 'member.txt    11 B')
        Capture-Case $p 'zip-inspect'
        Click-Name $ui '关闭'
        $results.zipInspect=$true
        Select-Ui (Require-Name $ui 'sample.zip')
        Click-Name $ui '压缩与解压 (ZIP/TAR/TAR.GZ)'
        Select-Combo $ui '操作' '验证完整性'
        Click-Name $ui '继续'
        [void](Require-Name $ui '格式：zip · 已读取成员并验证格式提供的校验和。')
        Capture-Case $p 'zip-test'
        Click-Name $ui '关闭'
        $results.zipTest=$true
        Select-Ui (Require-Name $ui 'sample.zip')
        Click-Name $ui '压缩与解压 (ZIP/TAR/TAR.GZ)'
        Select-Combo $ui '操作' '智能解压'
        Set-Value $ui '输出名称（创建必填，解压可选）' 'extracted'
        Click-Name $ui '继续'
        Click-Name $ui '执行'
        # Smart extraction of a single top-level regular file preserves a single
        # file output; the explicit name here replaces the member filename.
        $member=Join-Path $work 'extracted'
        Wait-File $member
        if([IO.File]::ReadAllText($member) -ne 'zip payload'){throw 'Wrong extracted payload'}
        $results.zipExtract=$true
        [void](Require-Name $ui 'extracted')
        Select-Ui (Require-Name $ui 'duplicate-a.txt')
        Click-Name $ui '压缩与解压 (ZIP/TAR/TAR.GZ)'
        Set-Value $ui '输出名称（创建必填，解压可选）' 'created.zip'
        Click-Name $ui '继续'
        Click-Name $ui '执行'
        $created=Join-Path $work 'created.zip'
        Wait-File $created
        $archive=[IO.Compression.ZipFile]::OpenRead($created)
        try{if($archive.Entries.Count -ne 1 -or $archive.Entries[0].Name -ne 'duplicate-a.txt'){throw 'Wrong created ZIP'}}finally{$archive.Dispose()}
        $results.zipCreate=$true
        foreach($format in @('TAR','TAR.GZ')){
            $suffix=if($format -eq 'TAR'){'tar'}else{'tar.gz'}
            $archiveName='created.'+$suffix
            Select-Ui (Require-Name $ui 'duplicate-a.txt')
            Click-Name $ui '压缩与解压 (ZIP/TAR/TAR.GZ)'
            Select-Combo $ui '操作' ('创建 '+$format)
            Set-Value $ui '输出名称（创建必填，解压可选）' $archiveName
            Click-Name $ui '继续';Click-Name $ui '执行'
            Wait-File (Join-Path $work $archiveName)
            Select-Ui (Require-Name $ui $archiveName)
            Click-Name $ui '压缩与解压 (ZIP/TAR/TAR.GZ)'
            Select-Combo $ui '操作' '验证完整性';Click-Name $ui '继续'
            [void](Require-Name $ui $(if($format -eq 'TAR'){'格式：tar · 已验证结构与长度；普通 TAR 不包含成员数据校验和。'}else{'格式：tar.gz · 已读取成员并验证格式提供的校验和。'}))
            Capture-Case $p ('archive-test-'+$suffix);Click-Name $ui '关闭'
            Select-Ui (Require-Name $ui $archiveName)
            Click-Name $ui '压缩与解压 (ZIP/TAR/TAR.GZ)';Select-Combo $ui '操作' '智能解压'
            $extracted='extracted-'+$suffix
            Set-Value $ui '输出名称（创建必填，解压可选）' $extracted
            Click-Name $ui '继续';Click-Name $ui '执行'
            Wait-File (Join-Path $work $extracted)
            if((Get-FileHash (Join-Path $work $extracted)).Hash -ne (Get-FileHash (Join-Path $work 'duplicate-a.txt')).Hash){throw 'Archive extraction changed payload'}
            $results[$suffix]=$true
        }
        [void](Require-Name $ui 'created.zip')
        Click-Name $ui '搜索与名称索引'
        Click-Name $ui '名称索引'
        Select-Combo $ui '操作' '授权并建立 / 更新当前目录索引'
        Click-Name $ui '执行'
        Click-Name $ui '建立索引'
        [void](Require-Name $ui '执行' 15000)
        Set-Value $ui '名称关键词' 'unique-index-name'
        Click-Name $ui '执行'
        [void](Require-Name $ui '索引查询结果' 15000)
        [void](Require-Name $ui 'unique-index-name.md')
        Capture-Case $p 'index-results'
        Click-Name $ui '返回'
        Select-Combo $ui '操作' '授权持续维护当前目录'
        Click-Name $ui '执行'
        Click-Name $ui '确认'
        [void](Require-Name $ui '后台维护已运行' 15000)
        Capture-Case $p 'index-maintenance'
        [IO.File]::WriteAllText((Join-Path $work 'background-index-new.md'),'not indexed content')
        Start-Sleep -Seconds 12
        Set-Value $ui '名称关键词' 'background-index-new'
        Click-Name $ui '执行'
        [void](Require-Name $ui 'background-index-new.md' 15000)
        Capture-Case $p 'index-maintenance-results'
        Click-Name $ui '返回'
        Select-Combo $ui '操作' '停用后台索引权限'
        Click-Name $ui '执行'
        Click-Name $ui '确认'
        [void](Require-Name $ui '后台维护未运行' 15000)
        Click-Name $ui '关闭'
        $results.indexBuildQuery=$true
        $results.indexMaintenance=$true
        Click-Name $ui '空间分析'
        Click-Name $ui '查重与空目录'
        Click-Name $ui '开始'
        [void](Require-Name $ui '查重结果' 15000)
        [void](Require-Name $ui '重复组 1 组')
        Capture-Case $p 'duplicates'
        Click-Name $ui '关闭'
        $results.duplicates=$true
        $locked=[IO.File]::Open((Join-Path $work 'locked.txt'),[IO.FileMode]::Open,[IO.FileAccess]::ReadWrite,[IO.FileShare]::None)
        try{
            Select-Ui (Require-Name $ui 'locked.txt')
            Click-Name $ui '文件占用诊断'
            Click-Name $ui '诊断'
            [void](Require-Name $ui '文件占用结果' 15000)
            $all=$ui.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition)
            if(!@($all|Where-Object{$_.Current.Name -like "*PID $PID*"})){throw 'Own exclusive lock process not present'}
            Capture-Case $p 'locks'
            Click-Name $ui '关闭'
            $results.locks=$true
        }finally{$locked.Dispose()}
        $results.passed=$true
    }catch{$results.error=$_.Exception.Message;$results.location=$_.ScriptStackTrace;Capture-Case $p 'extended-failure'}
    finally{Close-App $p}
    return $results
}
function Test-Preview {
    $work=Join-Path $run 'preview-fixture';New-Item -ItemType Directory -Force $work|Out-Null
    [IO.File]::WriteAllText((Join-Path $work 'preview.txt'),'Quick Look verification', [Text.UTF8Encoding]::new($false))
    $bitmap=New-Object Drawing.Bitmap(120,80);$graphics=[Drawing.Graphics]::FromImage($bitmap)
    try{$graphics.Clear([Drawing.Color]::CornflowerBlue);$bitmap.Save((Join-Path $work 'preview.png'),[Drawing.Imaging.ImageFormat]::Png)}finally{$graphics.Dispose();$bitmap.Dispose()}
    $p=Start-Ui 'preview' ('--skip-onboarding "'+$work+'"')
    try{
        $ui=Get-Ui $p.MainWindowHandle
        Mouse-Click $p (Require-Name $ui 'preview.txt')
        (Require-Name $ui 'preview.txt').SetFocus()
        Start-Sleep -Milliseconds 200
        [System.Windows.Forms.SendKeys]::SendWait(' ')
        Capture-Case $p 'preview-text-attempt'
        $text=Require-Name $ui '文本预览'
        if($text.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value -ne 'Quick Look verification'){throw 'Wrong preview text'}
        Capture-Case $p 'preview-text'
        Click-Name $ui '关闭'
        Mouse-Click $p (Require-Name $ui 'preview.png')
        (Require-Name $ui 'preview.png').SetFocus()
        Start-Sleep -Milliseconds 200
        [System.Windows.Forms.SendKeys]::SendWait(' ')
        Capture-Case $p 'preview-image-attempt'
        [void](Require-Name $ui '图像预览：preview.png')
        Capture-Case $p 'preview-image'
        [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
        return [ordered]@{case='preview';passed=$true;text=$true;image=$true}
    }finally{Close-App $p}
}
function Test-DragExchange {
    $work=Join-Path $run 'drop-fixture';New-Item -ItemType Directory -Force $work|Out-Null
    $incoming=Join-Path $run 'incoming.txt';[IO.File]::WriteAllText($incoming,'drag-in')
    [IO.File]::WriteAllText((Join-Path $work 'outgoing.txt'),'drag-out')
    $result=Join-Path $run 'drag-result.txt'
    $h=Start-Process powershell.exe -ArgumentList ('-NoProfile -STA -ExecutionPolicy Bypass -File "'+(Join-Path $PSScriptRoot 'drag-harness.ps1')+'" -Source "'+$incoming+'" -Result "'+$result+'"') -PassThru
    $env:FILESTUDIO_WINUI_DRAG_TRACE=Join-Path $run 'drag-source.log'
    $p=Start-Ui 'drag' ('--skip-onboarding "'+$work+'"')
    Remove-Item Env:FILESTUDIO_WINUI_DRAG_TRACE -ErrorAction SilentlyContinue
    try{
        $ui=Get-Ui $p.MainWindowHandle
        $out=Require-Name $ui 'outgoing.txt'
        $screen=[System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
        $transform=$ui.GetCurrentPattern([System.Windows.Automation.TransformPattern]::Pattern)
        $transform.Move($screen.Left,$screen.Top);$transform.Resize([Math]::Min(1320,$screen.Width-360),[Math]::Min(850,$screen.Height))
        $sw=[Diagnostics.Stopwatch]::StartNew()
        do{$h.Refresh();if($h.MainWindowHandle -ne 0){break};Start-Sleep -Milliseconds 100}while($sw.ElapsedMilliseconds -lt 10000)
        if($h.MainWindowHandle -eq 0){throw 'Drag fixture window not found'}
        $hui=Get-Ui $h.MainWindowHandle
        $source=Require-Name $hui 'drag-source'
        $target=Require-Name $hui 'drag-target'
        function Move-Drag($from,$to,[bool]$lower=$false){
            $a=$from.Current.BoundingRectangle;$b=$to.Current.BoundingRectangle
            $x=[int]($a.Left+$a.Width/2);$y=[int]($a.Top+$a.Height/2)
            $fraction=if($lower){0.8}else{0.5}
            $tx=[int]($b.Left+$b.Width/2);$ty=[int]($b.Top+$b.Height*$fraction)
            [FileStudioCapture]::MoveMouse($x,$y);Start-Sleep -Milliseconds 150
            [FileStudioCapture]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
            try{Start-Sleep -Milliseconds 150;for($i=1;$i -le 30;$i++){[FileStudioCapture]::MoveMouse([int]($x+($tx-$x)*$i/30),[int]($y+($ty-$y)*$i/30));Start-Sleep -Milliseconds 45};Start-Sleep -Milliseconds 800}
            finally{[FileStudioCapture]::mouse_event(4,0,0,0,[UIntPtr]::Zero)}
        }
        [void][FileStudioCapture]::SetForegroundWindow($h.MainWindowHandle);Start-Sleep -Milliseconds 250
        Move-Drag $source (Require-Name $ui '文件列表') $true
        Capture-Case $p 'drag-in-attempt'
        [void](Require-Name $ui '确认复制')
        Click-Name $ui '复制'
        Wait-File (Join-Path $work 'incoming.txt')
        if([IO.File]::ReadAllText((Join-Path $work 'incoming.txt')) -ne 'drag-in' -or !(Test-Path $incoming)){throw 'Drag in changed source or content'}
        if(Test-Path ($result+'.log')){Move-Item -LiteralPath ($result+'.log') -Destination (Join-Path $run 'drag-ingress.log')}
        $out=Require-Name $ui 'outgoing.txt'
        Mouse-Click $p $out
        Start-Sleep -Milliseconds ([Math]::Max(800,[System.Windows.Forms.SystemInformation]::DoubleClickTime+100))
        Move-Drag $out $target
        Start-Sleep -Milliseconds 500
        Capture-Case $p 'drag-out-attempt'
        Wait-File $result
        $value=Get-Content -LiteralPath $result -Raw -Encoding utf8
        if($value.Trim() -ne (Join-Path $work 'outgoing.txt')){throw "Wrong shell drag payload: $value"}
        if(!(Test-Path (Join-Path $work 'outgoing.txt'))){throw 'Drag out removed source'}
        return [ordered]@{case='drag';passed=$true;ingress=$true;egress=$true}
    }finally{Close-App $p;Close-App $h}
}
function Test-ExplorerDrag {
    $work=Join-Path $run 'explorer-source';$destination=Join-Path $run 'explorer-destination'
    New-Item -ItemType Directory -Force $work,$destination|Out-Null
    [IO.File]::WriteAllText((Join-Path $work 'outgoing-explorer.txt'),'shell file exchange')
    $env:FILESTUDIO_WINUI_DRAG_TRACE=Join-Path $run 'explorer-drag-source.log'
    try{$p=Start-Ui 'explorer-drag' ('--skip-onboarding "'+$work+'"')}finally{Remove-Item Env:FILESTUDIO_WINUI_DRAG_TRACE -ErrorAction SilentlyContinue}
    $shell=New-Object -ComObject Shell.Application
    $window=$null
    try{
        $ui=Get-Ui $p.MainWindowHandle
        [void](Require-Name $ui 'outgoing-explorer.txt')
        Start-Process explorer.exe -ArgumentList ('/n,"'+$destination+'"')|Out-Null
        $sw=[Diagnostics.Stopwatch]::StartNew()
        do{
            $window=$shell.Windows()|Where-Object{try{$_.Document.Folder.Self.Path -eq $destination}catch{$false}}|Select-Object -First 1
            if($window){break};Start-Sleep -Milliseconds 150
        }while($sw.ElapsedMilliseconds -lt 12000)
        if(!$window){throw 'No independent Explorer destination window found'}
        $handle=[IntPtr][int64]$window.HWND
        $screen=[System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
        if($screen.Width -lt 1500){throw 'Test requires enough screen width for independent windows'}
        $width=[Math]::Min(1320,$screen.Width-520)
        [void][FileStudioCapture]::MoveWindow($p.MainWindowHandle,$screen.Left,$screen.Top,$width,[Math]::Min(850,$screen.Height),$true)
        [void][FileStudioCapture]::MoveWindow($handle,($screen.Right-510),($screen.Top+25),510,([Math]::Min(700,$screen.Height-35)),$true)
        if(-not ('FileStudioDragWindows' -as [type])){
            Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class FileStudioDragWindows {
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
}
'@
        }
        # These two isolated, non-overlapping fixture windows must be above
        # unrelated desktop applications. Never dismiss other apps.
        if(![FileStudioDragWindows]::SetWindowPos($p.MainWindowHandle,[IntPtr](-1),0,0,0,0,0x13)){throw 'Unable to expose FileStudio fixture'}
        if(![FileStudioDragWindows]::SetWindowPos($handle,[IntPtr](-1),0,0,0,0,0x13)){throw 'Unable to expose Explorer fixture'}
        Start-Sleep -Milliseconds 600
        $target=New-Object FileStudioCapture+RECT
        [void][FileStudioCapture]::GetWindowRect($handle,[ref]$target)
        $tx=[int]($target.R-80);$ty=[int](($target.T+$target.B)/2)
        $source=Require-Name $ui 'outgoing-explorer.txt'
        Mouse-Click $p $source
        Start-Sleep -Milliseconds ([Math]::Max(800,[System.Windows.Forms.SystemInformation]::DoubleClickTime+100))
        $rect=$source.Current.BoundingRectangle
        $x=[int](($rect.Left+$rect.Right)/2);$y=[int](($rect.Top+$rect.Bottom)/2)
        $hit=[System.Windows.Automation.AutomationElement]::FromPoint([System.Windows.Point]::new($x,$y))
        $dropHit=[System.Windows.Automation.AutomationElement]::FromPoint([System.Windows.Point]::new($tx,$ty))
        [IO.File]::WriteAllText((Join-Path $run 'explorer-drag-hit.txt'),"source: $x,$y $($hit.Current.Name) pid=$($hit.Current.ProcessId)`r`ndestination: $tx,$ty $($dropHit.Current.Name) pid=$($dropHit.Current.ProcessId)")
        if($hit.Current.ProcessId -ne $p.Id -or $dropHit.Current.ProcessId -eq $p.Id){throw 'Source or destination is occluded'}
        [FileStudioCapture]::MoveMouse($x,$y);Start-Sleep -Milliseconds 150
        [FileStudioCapture]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
        try{
            Start-Sleep -Milliseconds 150
            for($i=1;$i -le 30;$i++){
                [FileStudioCapture]::MoveMouse([int]($x+($tx-$x)*$i/30),[int]($y+($ty-$y)*$i/30))
                Start-Sleep -Milliseconds 45
            }
            Start-Sleep -Milliseconds 800
        }finally{
            [FileStudioCapture]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
        }
        Start-Sleep -Milliseconds 500
        Save-Capture $handle (Join-Path $run 'explorer-drag-destination.png')
        $result=Join-Path $destination 'outgoing-explorer.txt'
        Wait-File $result
        if([IO.File]::ReadAllText($result) -ne 'shell file exchange' -or !(Test-Path (Join-Path $work 'outgoing-explorer.txt'))){throw 'Explorer drag changed source or content'}
        return [ordered]@{case='explorer-drag';passed=$true;sourcePreserved=$true;destination=$result}
    }finally{
        if($handle -and ('FileStudioDragWindows' -as [type])){[void][FileStudioDragWindows]::SetWindowPos($handle,[IntPtr](-2),0,0,0,0,0x13)}
        if($window){try{if($window.Document.Folder.Self.Path -eq $destination){$window.Quit()}}catch{}}
        Close-App $p
    }
}
function Test-Sync {
    $a=Join-Path $run 'sync-source';$b=Join-Path $run 'sync-target'
    New-Item -ItemType Directory -Force $a,$b,(Join-Path $a 'nested')|Out-Null
    [IO.File]::WriteAllText((Join-Path $a 'nested\copy.txt'),'missing source')
    [IO.File]::WriteAllText((Join-Path $a 'conflict.txt'),'source')
    [IO.File]::WriteAllText((Join-Path $b 'conflict.txt'),'target')
    [IO.File]::WriteAllText((Join-Path $b 'extra.txt'),'keep')
    $p=Start-Ui 'sync' ''
    try{
        $ui=Get-Ui $p.MainWindowHandle;Click-Name $ui '快速定制';Click-Name $ui '下一步'
        (Require-Name $ui '目录比较').GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
        Click-Name $ui '开始使用';Wait-File (Join-Path $run 'data-sync/preferences.json')
        Set-Address $p $ui $a
        Click-Name $ui '目录比较';Set-Value $ui '右侧文件夹' $b;Click-Name $ui '补齐缺失项';Click-Name $ui '预演'
        [void](Require-Name $ui '确认补齐')
        if(Test-Path (Join-Path $b 'nested')){throw 'Preview modified filesystem'}
        Capture-Case $p 'sync-preview'
        Click-Name $ui '确认补齐'
        Wait-File (Join-Path $b 'nested\copy.txt')
        if([IO.File]::ReadAllText((Join-Path $b 'nested\copy.txt')) -ne 'missing source' -or [IO.File]::ReadAllText((Join-Path $b 'conflict.txt')) -ne 'target' -or [IO.File]::ReadAllText((Join-Path $b 'extra.txt')) -ne 'keep' -or [IO.File]::ReadAllText((Join-Path $a 'conflict.txt')) -ne 'source'){throw 'Unexpected sync contents'}
        Capture-Case $p 'sync-complete'
        return [ordered]@{case='sync';passed=$true;previewReadOnly=$true;nestedCopy=$true;conflictPreserved=$true;extraPreserved=$true}
    }finally{Close-App $p}
}
function Test-ViewDetails {
    $a=Join-Path $run 'detail-a';$b=Join-Path $run 'detail-b'
    New-Item -ItemType Directory -Force $a,$b|Out-Null
    for($i=0;$i -lt 180;$i++){[IO.File]::WriteAllText((Join-Path $a ('row-{0:D3}.txt' -f $i)),'x')}
    [IO.File]::WriteAllText((Join-Path $b 'other.txt'),'x')
    $p=Start-Ui 'view-details' ('--skip-onboarding "'+$a+'"')
    try {
        $ui=Get-Ui $p.MainWindowHandle
        [void](Require-Name $ui 'row-000.txt')
        $before=(Require-Name $ui '修改日期').Current.BoundingRectangle
        Click-Name $ui '视图';Click-Name $ui '调整详细信息列宽'
        $box=Require-Name $ui '修改日期（逻辑像素）'
        $vp=$null
        if($box.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern,[ref]$vp)){$vp.SetValue('220')}
        else{$child=$box.FindFirst([System.Windows.Automation.TreeScope]::Descendants,(New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty,[System.Windows.Automation.ControlType]::Edit)));if(!$child){throw 'NumberBox edit not found'};$child.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue('220');$child.SetFocus();[System.Windows.Forms.SendKeys]::SendWait('{TAB}')}
        Click-Name $ui '应用'
        $after=(Require-Name $ui '修改日期').Current.BoundingRectangle
        if($after.Width -le $before.Width+20){throw "Column width did not grow: $($before.Width) -> $($after.Width)"}
        $row=Require-Name $ui 'row-000.txt';Select-Ui $row;$row.SetFocus()
        [void][FileStudioCapture]::SetForegroundWindow($p.MainWindowHandle)
        [System.Windows.Forms.SendKeys]::SendWait('{END}')
        Start-Sleep -Milliseconds 900
        [void](Require-Name $ui 'row-179.txt')
        Capture-Case $p 'view-details-scrolled'
        Set-Address $p $ui $b;[void](Require-Name $ui 'other.txt')
        Set-Address $p $ui $a;Start-Sleep -Milliseconds 900
        $anchor=Require-Name $ui 'row-179.txt'
        if($anchor.Current.IsOffscreen){throw 'Scroll anchor not restored'}
        Close-App $p
        $p=Start-Ui 'view-details' ('--skip-onboarding "'+$a+'"')
        $ui=Get-Ui $p.MainWindowHandle;[void](Require-Name $ui 'row-179.txt')
        $restored=(Require-Name $ui '修改日期').Current.BoundingRectangle.Width
        if([Math]::Abs($restored-$after.Width) -gt 3){throw 'Column width not restored after restart'}
        Capture-Case $p 'view-details-restored'
        return [ordered]@{case='view-details';passed=$true;widthBefore=$before.Width;widthAfter=$after.Width;widthRestored=$restored;scrollAnchor=$true}
    }finally{Close-App $p}
}
