using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Windowing;
using System.Text.Json;

namespace FileStudio.WinUI;

public sealed partial class MainWindow
{
    Window? taskCenterWindow;
    Func<Task>? refreshTaskCenter;
    bool queueBatchActive,queueBatchStop;
    async Task CancelActiveTask()
    {
        if(queueBatchActive)queueBatchStop=true;
        if(bridge is not null&&!(await bridge.Call("cancel")).GetBoolean()&&!queueBatchActive)Notify("当前没有可取消任务");
    }
    static string QueuePhase(string phase)=>phase switch{"pending"=>"尚未开始","attempting"=>"已开始 / 状态需核对","completed"=>"已完成","failed"=>"失败 / 需核对","skipped"=>"已跳过","uncertain"=>"结果需核对","requeued"=>"已转入新任务","abandoned"=>"已放弃",_=>phase};
    sealed record QueueItem(long Id,string State,bool Runnable,bool CanRecheck,bool CanRetryUnstarted,bool CanRetryFailed,bool CanRemove,int Count,JsonElement[] Items,JsonElement? Result,Dictionary<string,int>? ItemCounts)
    {
        public string StateLabel=>State switch{"queued"=>"等待执行","running"=>"执行中","requires-review"=>"重启后需检查","completed"=>"已完成","partial"=>"部分完成 / 失败","cancelled"=>"已移除",_=>State};
        public string Label=>$"#{Id}  ·  {StateLabel}  ·  {Count} 项";
    }
    sealed record FailedQueueItem(int Ordinal,string Source,string Destination,JsonElement? Result)
    {
        public string Label=>$"{Display.Name(Source)} → {Display.Name(Destination)}";
    }
    sealed record FailedPage(int Total,int Offset,FailedQueueItem[] Items);
    static string QueueError(string? error)=>error switch{
        "destination already exists; no overwrite"=>"目标已存在，未覆盖原文件。",
        "source changed since operation was planned"=>"源文件身份或元数据发生变化，操作已拒绝。",
        "operation cancelled"=>"操作已取消。",
        _=>error??"未知错误"
    };
    void CloseTaskCenter(){taskCenterWindow?.Close();}
    async Task RefreshTaskCenter(){if(refreshTaskCenter is not null)await refreshTaskCenter();}
    async Task ShowTaskCenter()
    {
        if(taskCenterWindow is not null){taskCenterWindow.Activate();await RefreshTaskCenter();return;}
        var host=bridge??throw new IOException("核心未连接");
        var window=new Window{Title="File Studio · 任务中心"};
        taskCenterWindow=window;
        try{window.SystemBackdrop=new MicaBackdrop();}catch{}
        var work=DisplayArea.GetFromWindowId(AppWindow.Id,DisplayAreaFallback.Nearest).WorkArea;
        var w=Math.Min(1020,work.Width);var h=Math.Min(720,work.Height);
        window.AppWindow.MoveAndResize(new Windows.Graphics.RectInt32(work.X+(work.Width-w)/2,work.Y+(work.Height-h)/2,w,h));
        var panel=new Grid{Padding=new Thickness(18,14,18,14),RowSpacing=10,RequestedTheme=root.RequestedTheme};
        panel.RowDefinitions.Add(new RowDefinition{Height=GridLength.Auto});
        panel.RowDefinitions.Add(new RowDefinition{Height=GridLength.Auto});
        panel.RowDefinitions.Add(new RowDefinition{Height=Star()});
        panel.RowDefinitions.Add(new RowDefinition{Height=GridLength.Auto});
        var heading=new Grid{ColumnSpacing=8};
        heading.ColumnDefinitions.Add(new ColumnDefinition{Width=Star()});
        heading.ColumnDefinitions.Add(new ColumnDefinition{Width=GridLength.Auto});
        Add(heading,Text("任务中心",22,true));
        var close=Plain("关闭",()=>{window.Close();return Task.CompletedTask;});
        Add(heading,close,0,1);Add(panel,heading);
        var statusText=Wrap("正在读取任务…",12);
        AutomationProperties.SetLiveSetting(statusText,Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
        Add(panel,statusText,1);
        var info=new InfoBar{IsClosable=true,IsOpen=false};
        Add(panel,info,3);
        void message(string title,string detail="",InfoBarSeverity severity=InfoBarSeverity.Informational){info.Title=title;info.Message=detail;info.Severity=severity;info.IsOpen=true;}
        bool closed=false,refreshing=false,acting=false,wasActive=false,needsFull=false;
        string? queueSignature=null,historySignature=null,recoverySignature=null;
        QueueItem[] queued=[];
        var list=new ListView{DisplayMemberPath="Label",SelectionMode=ListViewSelectionMode.Single};
        AutomationProperties.SetName(list,"传输任务");
        var empty=Wrap("暂无传输任务。复制或移动文件时可选择加入队列。");
        var queueList=new Grid();
        Add(queueList,list);Add(queueList,empty);
        var detailTitle=Text("任务详情",16,true);
        var detail=Wrap("选择任务查看预检路径、处理状态和错误。");
        detail.IsTextSelectionEnabled=true;
        var detailScroll=new ScrollViewer{Content=detail,VerticalScrollBarVisibility=ScrollBarVisibility.Auto};
        var details=new Grid{RowSpacing=8,Padding=new Thickness(12)};
        details.RowDefinitions.Add(new RowDefinition{Height=GridLength.Auto});
        details.RowDefinitions.Add(new RowDefinition{Height=Star()});
        details.RowDefinitions.Add(new RowDefinition{Height=GridLength.Auto});
        details.RowDefinitions.Add(new RowDefinition{Height=GridLength.Auto});
        Add(details,detailTitle);Add(details,detailScroll,1);
        var progress=new ProgressBar{Visibility=Visibility.Collapsed,Minimum=0,Maximum=100};
        Add(details,progress,2);
        var actions=new StackPanel{Spacing=6};Add(details,actions,3);
        var queuePage=new Grid{ColumnSpacing=10,RowSpacing=8};
        queuePage.ColumnDefinitions.Add(new ColumnDefinition{Width=Star(.8)});
        queuePage.ColumnDefinitions.Add(new ColumnDefinition{Width=Star(1.2)});
        queuePage.RowDefinitions.Add(new RowDefinition{Height=GridLength.Auto});
        queuePage.RowDefinitions.Add(new RowDefinition{Height=Star()});
        var summary=Text("传输队列",14,true);
        var queueHeader=new Grid{ColumnSpacing=8};
        queueHeader.ColumnDefinitions.Add(new ColumnDefinition{Width=Star()});queueHeader.ColumnDefinitions.Add(new ColumnDefinition{Width=GridLength.Auto});
        Add(queueHeader,summary);
        var refresh=Plain("刷新任务",async()=>await RefreshTaskCenter());Add(queueHeader,refresh,0,1);
        Grid.SetColumnSpan(queueHeader,2);Add(queuePage,queueHeader);
        Add(queuePage,new Border{CornerRadius=new CornerRadius(8),BorderThickness=new Thickness(1),BorderBrush=ResourceBrush("CardStrokeColorDefaultBrush",Brush(128,128,128,55)),Background=ResourceBrush("CardBackgroundFillColorDefaultBrush",Brush(128,128,128,10)),Padding=new Thickness(6),Child=queueList},1,0);
        Add(queuePage,new Border{CornerRadius=new CornerRadius(8),BorderThickness=new Thickness(1),BorderBrush=ResourceBrush("CardStrokeColorDefaultBrush",Brush(128,128,128,55)),Background=ResourceBrush("CardBackgroundFillColorDefaultBrush",Brush(128,128,128,10)),Child=details},1,1);
        var historyList=new ListView{SelectionMode=ListViewSelectionMode.None};
        AutomationProperties.SetName(historyList,"最近操作记录");
        var recoveryList=new ListView{SelectionMode=ListViewSelectionMode.None};
        AutomationProperties.SetName(recoveryList,"待检查恢复记录");
        var historyEmpty=Wrap("暂无操作记录。");
        var recoveryEmpty=Wrap("没有待检查的恢复记录。");
        Grid RecordsPage(TextBlock hint,ListView rows,TextBlock blank){
            var g=new Grid{RowSpacing=10};
            g.RowDefinitions.Add(new RowDefinition{Height=GridLength.Auto});g.RowDefinitions.Add(new RowDefinition{Height=Star()});
            Add(g,hint);var box=new Grid();Add(box,rows);Add(box,blank);Add(g,box,1);return g;
        }
        var recoveryHint=Wrap("恢复记录仅供检查，不会自动重放或删除任何文件。");
        var pivot=new Pivot();
        pivot.Items.Add(new PivotItem{Header="传输队列",Content=queuePage});
        var conflictPage=new Grid{RowSpacing=8};
        conflictPage.RowDefinitions.Add(new RowDefinition{Height=GridLength.Auto});conflictPage.RowDefinitions.Add(new RowDefinition{Height=Star()});conflictPage.RowDefinitions.Add(new RowDefinition{Height=GridLength.Auto});
        var failedTask=new ComboBox{Header="选择部分失败的任务",DisplayMemberPath="Label",HorizontalAlignment=HorizontalAlignment.Stretch};
        AutomationProperties.SetName(failedTask,"失败任务");
        Add(conflictPage,failedTask);
        var failedList=new ListView{DisplayMemberPath="Label",SelectionMode=ListViewSelectionMode.Single};
        AutomationProperties.SetName(failedList,"失败文件");
        var failureDetail=Wrap("选择失败文件，查看原目标及错误。");failureDetail.IsTextSelectionEnabled=true;
        var failures=new Grid{ColumnSpacing=12};failures.ColumnDefinitions.Add(new ColumnDefinition{Width=Star(.8)});failures.ColumnDefinitions.Add(new ColumnDefinition{Width=Star(1.2)});
        Add(failures,failedList);Add(failures,new ScrollViewer{Content=failureDetail,VerticalScrollBarVisibility=ScrollBarVisibility.Auto},0,1);Add(conflictPage,failures,1);
        var failureActions=new StackPanel{Spacing=6};Add(conflictPage,failureActions,2);
        var failureStatus=Wrap("仅显示明确失败记录。状态不确定的项目请在异常恢复中核对。",12);failureActions.Children.Add(failureStatus);
        var conflictTab=new PivotItem{Header="失败与冲突",Content=conflictPage};pivot.Items.Add(conflictTab);
        pivot.Items.Add(new PivotItem{Header="操作历史",Content=RecordsPage(Wrap("最近 100 条操作记录，包括失败与警告。"),historyList,historyEmpty)});
        pivot.Items.Add(new PivotItem{Header="异常恢复",Content=RecordsPage(recoveryHint,recoveryList,recoveryEmpty)});
        Add(panel,pivot,2);
        window.Content=panel;
        async Task<bool> confirm(string title,string body,string action){
            if(closed||panel.XamlRoot is null)return false;
            var d=new ContentDialog{Title=title,Content=Wrap(body),PrimaryButtonText=action,CloseButtonText="取消",DefaultButton=ContentDialogButton.Close,XamlRoot=panel.XamlRoot};
            return await d.ShowAsync()==ContentDialogResult.Primary;
        }
        Button start=null!,startAll=null!,recheck=null!,retry=null!,retryFailed=null!,remove=null!,pause=null!,cancel=null!;
        Button keepBoth=null!,abandon=null!,previousFailure=null!,nextFailure=null!;
        int failureOffset=0,failureTotal=0,failureRevision=0;
        void buttons(){
            var selected=list.SelectedItem as QueueItem;
            start.IsEnabled=!acting&&!operation&&queued.Any(q=>q.Runnable);
            startAll.IsEnabled=start.IsEnabled;
            recheck.IsEnabled=!acting&&!operation&&selected?.CanRecheck==true;
            retry.IsEnabled=!acting&&!operation&&selected?.CanRetryUnstarted==true;
            retryFailed.IsEnabled=!acting&&!operation&&selected?.CanRetryFailed==true;
            remove.IsEnabled=!acting&&selected?.CanRemove==true;
            recheck.Visibility=selected?.CanRecheck==true?Visibility.Visible:Visibility.Collapsed;
            retry.Visibility=selected?.CanRetryUnstarted==true?Visibility.Visible:Visibility.Collapsed;
            retryFailed.Visibility=selected?.CanRetryFailed==true?Visibility.Visible:Visibility.Collapsed;
            remove.Visibility=selected?.CanRemove==true?Visibility.Visible:Visibility.Collapsed;
            pause.IsEnabled=cancel.IsEnabled=operation;
            if(keepBoth is not null){
                keepBoth.IsEnabled=abandon.IsEnabled=!acting&&!operation&&failedTask.SelectedItem is QueueItem&&failedList.SelectedItem is FailedQueueItem;
                previousFailure.IsEnabled=!acting&&failureOffset>0;nextFailure.IsEnabled=!acting&&failureOffset+50<failureTotal;
            }
        }
        void selectedDetail(){
            if(list.SelectedItem is not QueueItem q){detailTitle.Text="任务详情";detail.Text="选择任务查看预检路径、处理状态和错误。";buttons();return;}
            detailTitle.Text=$"任务 #{q.Id} · {q.StateLabel}";
            var counts=q.ItemCounts is {Count:>0}?string.Join(" · ",q.ItemCounts.Select(x=>$"{QueuePhase(x.Key)} {x.Value}"))+"\n\n":"";
            detail.Text=counts+string.Join("\n\n",q.Items.Select(i=>{
                var phase=i.TryGetProperty("state",out var s)?$"[{QueuePhase(s.GetString()??"")}] ":"";
                var error="";
                if(i.TryGetProperty("result",out var r)&&r.ValueKind==JsonValueKind.Object){
                    if(r.TryGetProperty("queueId",out var next)&&next.ValueKind==JsonValueKind.Number)error+="\n新任务 #"+next.GetInt64();
                    if(r.TryGetProperty("previous",out var previous)&&previous.ValueKind==JsonValueKind.Object)r=previous;
                    if(r.TryGetProperty("error",out var e)&&e.ValueKind==JsonValueKind.String)error+="\n错误："+QueueError(e.GetString());
                }
                return phase+Display.Path(i.GetProperty("source").GetString()??"")+"\n→ "+Display.Path(i.GetProperty("destination").GetString()??"")+error;
            }))+(q.Count>q.Items.Length?$"\n另有 {q.Count-q.Items.Length} 项（摘要最多显示 20 项）":"");
            buttons();
        }
        async Task act(Func<Task> action){
            if(acting||closed)return;acting=true;buttons();
            try{await action();}
            catch(Exception ex){if(!closed)message("任务操作失败",ex.Message,InfoBarSeverity.Error);}
            finally{acting=false;if(!closed){buttons();await RefreshTaskCenter();}}
        }
        async Task readFailures(){
            var revision=++failureRevision;
            failedList.ItemsSource=null;failureTotal=0;failureDetail.Text="选择失败文件，查看原目标及错误。";
            if(failedTask.SelectedItem is not QueueItem task){failureStatus.Text="没有待处理的明确失败文件。";buttons();return;}
            try{
                var page=await BridgeCallFailedPage(task.Id,failureOffset);
                if(closed||revision!=failureRevision)return;
                failureTotal=page.Total;
                if(failureOffset>=failureTotal&&failureOffset>0){failureOffset=Math.Max(0,(failureTotal-1)/50*50);await readFailures();return;}
                failedList.ItemsSource=page.Items;
                failureStatus.Text=$"失败文件 {failureTotal} 项 · 当前 {Math.Min(failureTotal,failureOffset+1)}–{Math.Min(failureTotal,failureOffset+page.Items.Length)} · 不覆盖原目标";
                buttons();
            }catch(Exception ex){if(!closed&&revision==failureRevision)message("读取失败项失败",ex.Message,InfoBarSeverity.Error);}
        }
        async Task<FailedPage> BridgeCallFailedPage(long id,int offset)=>Bridge.Decode<FailedPage>(await host.Call("queue_failed_items",new{id,offset}));
        async Task resolveFailure(string decision){
            if(failedTask.SelectedItem is not QueueItem task||failedList.SelectedItem is not FailedQueueItem item)return;
            await act(async()=>{
                var proposed=await host.Call("queue_resolve_failed",new{id=task.Id,ordinal=item.Ordinal,decision,confirmed=false});
                var original=proposed.GetProperty("original").GetString();
                var destination=proposed.GetProperty("destination").GetString();
                var description=decision=="keepBoth"?$"源：{item.Source}\n原目标保留：{original}\n新目标：{destination}\n仅为此文件创建待执行任务，不立即写入。":$"放弃该失败文件的重试。保留原文件、目标文件和错误记录。\n{item.Source}";
                if(await confirm(decision=="keepBoth"?"保留两者并重新入队？":"放弃失败项？",description,decision=="keepBoth"?"重新入队":"放弃")){
                    var result=await host.Call("queue_resolve_failed",new{id=task.Id,ordinal=item.Ordinal,decision,confirmed=true,expectedOriginal=original,expectedDestination=destination});
                    message(result.GetProperty("queueId").ValueKind==JsonValueKind.Number?$"已创建任务 #{result.GetProperty("queueId").GetInt64()}":"已放弃该失败项","原文件和已存在目标未被修改。");
                }
            });
            if(!closed)await readFailures();
        }
        keepBoth=Plain("保留两者并重新入队",()=>resolveFailure("keepBoth"));
        abandon=Plain("放弃此失败项",()=>resolveFailure("abandon"));
        previousFailure=Plain("上一页",async()=>{failureOffset=Math.Max(0,failureOffset-50);await readFailures();});
        nextFailure=Plain("下一页",async()=>{failureOffset+=50;await readFailures();});
        failureActions.Children.Add(new StackPanel{Orientation=Orientation.Horizontal,Spacing=6,Children={keepBoth,abandon}});
        failureActions.Children.Add(new StackPanel{Orientation=Orientation.Horizontal,Spacing=6,Children={previousFailure,nextFailure}});
        failedTask.SelectionChanged+=async(_,_)=>{failureOffset=0;await readFailures();};
        failedList.SelectionChanged+=(_,_)=>{
            if(failedList.SelectedItem is FailedQueueItem item){
                var r=item.Result;var error=r is JsonElement e&&e.ValueKind==JsonValueKind.Object&&e.TryGetProperty("error",out var reason)?reason.GetString():"未知";
                failureDetail.Text=$"源：{item.Source}\n\n目标：{item.Destination}\n\n失败原因：{QueueError(error)}";
            }
            buttons();
        };
        start=Plain("开始下一任务",async()=>await act(async()=>{
            await Run("队列传输",async()=>{
                var result=await Call("queue_next");
                if(result.ValueKind==JsonValueKind.Null)return;
                var outcome=Bridge.Decode<TransferResult>(result);
                await Changed(outcome.Records,Active,outcome.Skipped,outcome.Unstarted,outcome.StoppedReason);
                if(!closed)message("传输结果",$"{outcome.Records.Count(r=>r.Success)} 项完成 · {outcome.Records.Count(r=>!r.Success)} 项失败 · {outcome.Skipped} 项跳过 · {outcome.Unstarted} 项未执行");
                if(result.TryGetProperty("queueWarning",out var warning))Notify("队列记录需要检查",warning.GetString()??"",InfoBarSeverity.Warning);
            });
        }));SetAccent(start);
        startAll=Plain("开始全部待运行任务",async()=>await act(async()=>{
            var ids=Bridge.Decode<long[]>(await host.Call("queue_schedule"));
            if(ids.Length==0||!await confirm("开始当前待运行队列？",$"按当前顺序依次执行 {ids.Length} 个已预检任务。新增任务不会自动加入本轮；取消会停止本轮后续任务，失败和冲突留待处理。","开始"))return;
            queueBatchActive=true;queueBatchStop=false;
            int done=0,failed=0,files=0;
            try{
                await Run("批量队列传输",async()=>{
                    foreach(var id in ids){
                        if(queueBatchStop||closing)break;
                        var result=await host.Call("queue_next",new{expectedId=id});
                        if(result.ValueKind==JsonValueKind.Null)break;
                        var outcome=Bridge.Decode<TransferResult>(result);
                        done++;files+=outcome.Records.Count(r=>r.Success);
                        failed+=outcome.Records.Count(r=>!r.Success)+outcome.Skipped+outcome.Unstarted;
                        await Changed(outcome.Records,Active,outcome.Skipped,outcome.Unstarted,outcome.StoppedReason);
                        if(result.TryGetProperty("queueWarning",out var warning)){
                            Notify("队列记录需要检查",warning.GetString()??"",InfoBarSeverity.Warning);break;
                        }
                        if(result.GetProperty("cancelled").GetBoolean()||queueBatchStop)break;
                        await Task.Yield();
                    }
                });
            }finally{queueBatchActive=false;queueBatchStop=false;}
            if(!closed)message("批量调度结束",$"已处理 {done}/{ids.Length} 个任务 · {files} 项完成 · {failed} 项未完成。其余任务仍保留在队列。");
        }));
        recheck=Plain("重新预检未开始的任务",async()=>{if(list.SelectedItem is QueueItem item&&item.CanRecheck)await act(async()=>{
            if(await confirm("重新预检？","仅恢复此前从未开始的任务。必须验证源文件、目标目录身份和完整预检映射均未改变。","重新预检")){
                await Call("queue_recheck",new{id=item.Id,confirmed=true});message("预检一致","可手动开始队列任务。");
            }
        });});
        retry=Plain("将尚未开始的文件重新入队",async()=>{if(list.SelectedItem is QueueItem item&&item.CanRetryUnstarted)await act(async()=>{
            if(await confirm("重新入队尚未开始的文件？","仅对持久记录证明尚未开始的文件重新预检，并创建独立任务。已完成、失败或可能已写入的文件不会重放；请检查原任务及恢复记录。","重新入队")){
                var id=await Get<long>("queue_retry_unstarted",new{id=item.Id,confirmed=true});message($"已创建任务 #{id}","原任务保留，需手动开始新任务。");
            }
        });});
        retryFailed=Plain("重试失败文件",async()=>{if(list.SelectedItem is QueueItem item&&item.CanRetryFailed)await act(async()=>{
            if(await confirm("重新预检失败文件？","只重新入队有明确失败记录的普通文件，且原始源身份、目标目录和预检路径必须一致，原目标不存在，日志与暂存无未处理异常。不会重试已完成或状态不确定的文件。","重新入队")){
                var id=await Get<long>("queue_retry_failed",new{id=item.Id,confirmed=true});message($"已创建任务 #{id}","原任务与错误记录保留，需手动开始新任务。");
            }
        });});
        remove=Plain("移除选中任务",async()=>{if(list.SelectedItem is QueueItem item)await act(async()=>{
            if(await confirm("移除任务？","放弃剩余队列任务，保留已完成和失败记录；不删除任何实际文件或恢复日志。","移除"))await Call("queue_remove",new{id=item.Id,confirmed=true});
        });});
        pause=Plain("暂停",async()=>{try{var s=await host.Call("jobs");await host.Call(s.GetProperty("pauseRequested").GetBoolean()?"resume":"pause");await RefreshTaskCenter();}catch(Exception ex){message("控制任务失败",ex.Message,InfoBarSeverity.Error);}});
        cancel=Plain("取消任务",async()=>{try{await CancelActiveTask();await RefreshTaskCenter();}catch(Exception ex){message("取消失败",ex.Message,InfoBarSeverity.Error);}});
        var controls=new StackPanel{Orientation=Orientation.Horizontal,Spacing=6,Children={start,pause,cancel}};
        actions.Children.Add(controls);actions.Children.Add(startAll);actions.Children.Add(recheck);actions.Children.Add(retry);actions.Children.Add(retryFailed);actions.Children.Add(remove);
        list.SelectionChanged+=(_,_)=>selectedDetail();
        buttons();
        async Task update(bool full){
            if(closed)return;
            if(refreshing){needsFull|=full;return;}
            full|=needsFull;needsFull=false;refreshing=true;
            try{
                var status=await host.Call("jobs");
                if(closed)return;
                var active=status.GetProperty("active").GetBoolean();
                var paused=status.GetProperty("paused").GetBoolean();
                var requested=status.GetProperty("pauseRequested").GetBoolean();
                var cancelling=status.GetProperty("cancelling").GetBoolean();
                var current=status.GetProperty("progress");
                var transfer=current.ValueKind==JsonValueKind.Object&&current.GetProperty("kind").GetString()=="transfer";
                statusText.Text=!active?"任务未运行 · 已确认的任务须手动开始":cancelling?"正在取消，保留已完成文件":paused?"已暂停":requested?"等待安全暂停点":transfer?$"正在传输第 {current.GetProperty("itemIndex").GetInt32()+1} 项":"正在执行其他文件操作";
                pause.Content=requested?"继续":"暂停";pause.Visibility=transfer?Visibility.Visible:Visibility.Collapsed;cancel.Visibility=active||queueBatchActive?Visibility.Visible:Visibility.Collapsed;
                progress.Visibility=transfer?Visibility.Visible:Visibility.Collapsed;
                if(transfer){
                    var total=current.GetProperty("totalBytes").GetUInt64();
                    if(current.TryGetProperty("aggregate",out var all)&&all.ValueKind==JsonValueKind.Object){
                        var planned=all.GetProperty("plannedBytes").GetUInt64();var committed=all.GetProperty("committedBytes").GetUInt64();var staged=all.GetProperty("stagedBytes").GetUInt64();
                        progress.IsIndeterminate=planned==0;
                        if(planned>0)progress.Value=Math.Clamp(100d*(committed+(double)staged)/planned,0,100);
                        statusText.Text+=$" · 已提交 {Display.Size((long)committed)} / {Display.Size((long)planned)} · 暂存 {Display.Size((long)staged)}";
                    }else{
                        progress.IsIndeterminate=true;
                        if(total>0)statusText.Text+=$" · 当前复制流 {Display.Size((long)current.GetProperty("bytes").GetUInt64())} / {Display.Size((long)total)}";
                    }
                }
                if(full||active||wasActive){
                    var raw=await host.Call("queue_list");if(closed)return;
                    var signature=raw.GetRawText();
                    if(signature!=queueSignature){
                        queueSignature=signature;var id=(list.SelectedItem as QueueItem)?.Id;queued=Bridge.Decode<QueueItem[]>(raw);
                        list.ItemsSource=queued;list.SelectedItem=queued.FirstOrDefault(q=>q.Id==id);
                        var failedId=(failedTask.SelectedItem as QueueItem)?.Id;
                        var failed=queued.Where(q=>q.CanRetryFailed).ToArray();
                        failedTask.ItemsSource=failed;failedTask.SelectedItem=failed.FirstOrDefault(q=>q.Id==failedId);
                        if(failedTask.SelectedIndex<0&&failed.Length>0)failedTask.SelectedIndex=0;
                        summary.Text=$"传输队列 · {queued.Count(q=>q.Runnable)} 项待运行";
                        empty.Visibility=queued.Length==0?Visibility.Visible:Visibility.Collapsed;selectedDetail();
                    }
                }
                if(full||wasActive&&!active){
                    var history=await host.Call("history");var recovery=await host.Call("recovery");if(closed)return;
                    var hs=history.GetRawText();var rs=recovery.GetRawText();
                    if(hs!=historySignature){historySignature=hs;var rows=Bridge.Decode<Operation[]>(history).Take(100).Select(r=>$"{(r.Success?"✓":"!")}  {actionNames.GetValueOrDefault(r.Action,r.Action)}  {Display.Path(r.Source)}"+(r.Target is null?"":"  →  "+Display.Path(r.Target))+(r.Error is null?"":"  ·  "+r.Error)+(r.Warning is null?"":"  ·  "+r.Warning)).ToArray();historyList.ItemsSource=rows;historyEmpty.Visibility=rows.Length==0?Visibility.Visible:Visibility.Collapsed;}
                    if(rs!=recoverySignature){recoverySignature=rs;var pending=recovery.GetProperty("pending").EnumerateArray().Select(x=>x.GetString()??"").ToArray();recoveryList.ItemsSource=pending;recoveryEmpty.Visibility=pending.Length==0?Visibility.Visible:Visibility.Collapsed;recoveryHint.Text=$"待检查恢复记录 · {recovery.GetProperty("count").GetInt32()}。仅供检查，不自动重复或删除文件。";}
                }
                wasActive=active;buttons();
            }catch(Exception ex){if(!closed)message("读取任务失败",ex.Message,InfoBarSeverity.Error);}
            finally{refreshing=false;if(needsFull&&!closed)DispatcherQueue.TryEnqueue(async()=>await update(true));}
        }
        refreshTaskCenter=()=>update(true);
        var timer=DispatcherQueue.CreateTimer();timer.Interval=TimeSpan.FromSeconds(1);
        timer.Tick+=async(_,_)=>await update(false);
        window.Closed+=(_,_)=>{closed=true;timer.Stop();if(ReferenceEquals(taskCenterWindow,window)){taskCenterWindow=null;refreshTaskCenter=null;}};
        window.Activate();timer.Start();await update(true);
    }
}
