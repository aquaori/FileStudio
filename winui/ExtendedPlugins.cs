using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;

namespace FileStudio.WinUI;

public sealed partial class MainWindow
{
    async Task ShowApps()
    {
        JsonElement? result=null;
        await Run("正在读取应用登记",async()=>result=await Call("apps_list"));
        if(!result.HasValue)return;
        var report=result.Value;
        var entries=report.GetProperty("apps").EnumerateArray().Select(e=>e.Clone()).ToArray();
        string Field(JsonElement e,string key)=>e.TryGetProperty(key,out var value)&&value.ValueKind==JsonValueKind.String?value.GetString()??"":"";
        bool Flag(JsonElement e,string key)=>e.TryGetProperty(key,out var value)&&value.ValueKind==JsonValueKind.True;
        var search=new TextBox{Header="筛选名称、发布者或版本",PlaceholderText="搜索已登记应用",MinWidth=380};
        var showSystem=new CheckBox{Content="显示系统组件"};
        var summary=Text("",13);
        var list=new ListView{Height=350,SelectionMode=ListViewSelectionMode.Single};
        var details=Wrap("选择应用查看登记信息。",12);
        JsonElement[] filtered=[];
        void Update()
        {
            var q=search.Text.Trim();
            filtered=entries.Where(e=>(showSystem.IsChecked==true||!Flag(e,"systemComponent"))&&(q.Length==0||new[]{"name","publisher","version"}.Any(k=>Field(e,k).Contains(q,StringComparison.OrdinalIgnoreCase)))).ToArray();
            list.ItemsSource=filtered.Select(e=>Field(e,"name")+(Field(e,"publisher") is {Length:>0} p?" · "+p:"")+(Field(e,"version") is {Length:>0} v?" · "+v:"")).ToArray();
            summary.Text=$"显示 {filtered.Length:N0} / {entries.Length:N0} 项"+(report.GetProperty("truncated").GetBoolean()?" · 达到读取上限":"")+$" · 遗漏 {report.GetProperty("omitted").GetInt32()} 项";
            details.Text="选择应用查看登记信息。";
        }
        search.TextChanged+=(_,_)=>Update();showSystem.Checked+=(_,_)=>Update();showSystem.Unchecked+=(_,_)=>Update();
        list.SelectionChanged+=(_,_)=>{
            if(list.SelectedIndex<0||list.SelectedIndex>=filtered.Length)return;
            var e=filtered[list.SelectedIndex];
            var size=e.TryGetProperty("estimatedBytes",out var bytes)&&bytes.TryGetInt64(out var n)?Display.Size(n):"未登记";
            details.Text=$"范围：{Field(e,"scope")} · {Field(e,"registryView")}\n登记安装位置：{Field(e,"installLocation")}\n登记估算大小：{size}\n卸载登记：{(Flag(e,"hasUninstallEntry")?"有":"无")}（不代表可安全自动卸载）";
        };
        Update();
        var content=new StackPanel{Spacing=8,Children={Wrap("仅显示 Windows 桌面应用登记信息，可能存在重复、过期或缺失记录。不会执行注册表中的命令，也不代表完整的 UWP 或实际磁盘占用清单。",12),search,showSystem,summary,list,details}};
        var d=Dialog("已登记桌面应用",new ScrollViewer{Content=content,MaxHeight=520},"打开 Windows 应用设置","关闭");Wide(d,850);
        if(await d.ShowAsync()==ContentDialogResult.Primary&&await Confirm("打开 Windows 设置？","将打开系统的已安装应用页面。任何卸载动作均由你在 Windows 设置中自行确认。","打开设置"))
        {
            if(!await Windows.System.Launcher.LaunchUriAsync(new Uri("ms-settings:appsfeatures")))Notify("无法打开 Windows 应用设置","请从 Windows 设置中手动进入已安装的应用。",InfoBarSeverity.Warning);
        }
    }
    async Task ShowDuplicates(string path,bool hidden)
    {
        if(!await Confirm("查找重复文件与空目录","将读取选定目录内符合预算的文件内容并逐组校验。仅报告结果，不删除或移动任何对象。\n"+Display.Path(path),"开始"))return;
        JsonElement? report=null;
        await Run("正在检查重复文件",async()=>report=await Call("plugin_duplicates",new{path,hidden}));
        if(!report.HasValue)return;
        var r=report.Value;
        var groups=r.GetProperty("groups").EnumerateArray().SelectMany(g=>new[]{ $"重复组 · {Display.Size(g.GetProperty("logicalBytes").GetInt64())} · {g.GetProperty("distinctObjects").GetInt32()} 个独立文件" }.Concat(g.GetProperty("members").EnumerateArray().Select(x=>"    "+Display.Path(x.GetProperty("path").GetString()??"")+(x.GetProperty("hardlinkAlias").GetBoolean()?" · 硬链接引用":"")))).ToArray();
        var empty=r.GetProperty("emptyDirectories").EnumerateArray().Select(x=>Display.Path(x.GetString()??"")).ToArray();
        var content=new StackPanel{Spacing=9,Children={Wrap(ScanSummary(r.GetProperty("scan"))),Wrap("已报告的重复组经过内容与备用数据流验证；硬链接引用不计作额外独立对象。"),Text($"重复组 {r.GetProperty("groups").GetArrayLength()} 组",16,true),new ListView{ItemsSource=groups,Height=210},Text($"空目录 {empty.Length} 项",16,true),new ListView{ItemsSource=empty,Height=140}}};
        if(r.GetProperty("budgetLimited").GetBoolean())content.Children.Add(Wrap("达到读取或候选预算，报告可能不完整。"));
        var d=Dialog("查重结果",new ScrollViewer{Content=content,MaxHeight=500},"","关闭");Wide(d,800);await d.ShowAsync();
    }
    async Task ShowIndex(string path)
    {
        while(true)
        {
            var status=await Call("index_status");
            var scopes=status.GetProperty("roots").EnumerateArray().Select(r=>r.Clone()).ToArray();
            string State(string? s)=>s switch{"ready-snapshot"=>"已核验快照","catching-up"=>"正在补偿","paused"=>"已暂停","stale"=>"待更新","unavailable"=>"目录不可用","partial-snapshot"=>"部分覆盖",_=>s??"未知"};
            var roots=new ListView{ItemsSource=scopes.Select(r=>Display.Path(r.GetProperty("path").GetString()??"")+" · "+State(r.GetProperty("state").GetString())+(r.GetProperty("maintenance").GetProperty("authorized").GetBoolean()?" · 持续授权":" · 手动快照")).ToArray(),Height=120,SelectionMode=ListViewSelectionMode.Single};
            var choice=new ComboBox{Header="操作",ItemsSource=new[]{"查询已建立的名称索引","授权并建立 / 更新当前目录索引","清除全部索引","授权持续维护当前目录","暂停 / 恢复所选范围","立即补偿所选范围","撤销所选范围持续授权","停用后台索引权限"},SelectedIndex=0,HorizontalAlignment=HorizontalAlignment.Stretch};
            var q=new TextBox{Header="名称关键词",PlaceholderText="查询时使用",MinWidth=350};
            var ext=new TextBox{Header="扩展名（可选）",PlaceholderText="例如 pdf"};
            var exclude=new TextBox{Header="构建时排除的相对子目录（每行一个）",AcceptsReturn=true,Height=65};
            var content=new StackPanel{Spacing=8,Children={Wrap("仅索引明确授权的文件名、路径和元数据，不读取内容。持续维护需单独授权，通过周期补偿更新，不保证实时完整。"),Text("已授权范围",14,true),Wrap(status.GetProperty("maintenanceRunning").GetBoolean()?"后台维护已运行":"后台维护未运行",12),roots,choice,q,ext,exclude,Wrap("当前目录："+Display.Path(path),12)}};
            var d=Dialog("名称索引",new ScrollViewer{Content=content,MaxHeight=510},"执行","关闭");Wide(d);
            if(await d.ShowAsync()!=ContentDialogResult.Primary)return;
            if(choice.SelectedIndex==1)
            {
                if(!await Confirm("授权索引","只索引当前目录及未排除的子目录。重建会替换该范围的旧索引并取消该范围持续维护授权。文件名与元数据保留在本地。\n"+Display.Path(path),"建立索引"))continue;
                var excluded=exclude.Text.Split(new[]{'\r','\n'},StringSplitOptions.RemoveEmptyEntries|StringSplitOptions.TrimEntries);
                await Run("正在建立名称索引",async()=>{var r=await Call("index_build",new{path,exclude=excluded,confirmed=true});Notify("索引构建结束",r.GetProperty("state").GetString()??"");});
            }
            else if(choice.SelectedIndex==2)
            {
                if(await Confirm("清除索引","删除本地名称索引，不删除任何原文件。","清除"))await Run("正在清除索引",async()=>{await Call("index_clear",new{confirmed=true});Notify("已清除本地索引");});
            }
            else if(choice.SelectedIndex==3||choice.SelectedIndex==7)
            {
                bool enable=choice.SelectedIndex==3;
                if(!await Confirm(enable?"允许后台维护名称索引？":"停用后台维护？",enable?"持续维护当前目录及未排除的子目录。仅本地固定磁盘元数据；允许已有持续授权范围恢复维护。可随时暂停或撤销。\n"+Display.Path(path):"停止所有范围的后台维护，保留现有快照和范围授权。","确认"))continue;
                var ps=await Call("plugin_status");
                var plugin=ps.EnumerateArray().First(p=>p.GetProperty("id").GetString()=="official.search");
                var grants=plugin.GetProperty("grants");
                await Run("更新索引权限",async()=>{
                    await Call("plugin_grants",new{id="official.search",prewarm=grants.GetProperty("prewarm").GetBoolean(),predictiveRead=grants.GetProperty("predictiveRead").GetBoolean(),background=enable});
                    if(enable)await Call("index_authorize",new{path,continuous=true,exclude=exclude.Text.Split(new[]{'\r','\n'},StringSplitOptions.RemoveEmptyEntries|StringSplitOptions.TrimEntries),confirmed=true});
                    Notify(enable?"持续维护已授权":"后台维护已停用");
                });
            }
            else if(choice.SelectedIndex>=4)
            {
                if(roots.SelectedIndex<0){Notify("请先选择已授权范围");continue;}
                var scope=scopes[roots.SelectedIndex];var target=scope.GetProperty("path").GetString()!;
                var maintenance=scope.GetProperty("maintenance");
                if(!maintenance.GetProperty("authorized").GetBoolean()){Notify("该范围没有持续维护授权");continue;}
                var paused=maintenance.GetProperty("paused").GetBoolean();
                if(!await Confirm("更新所选范围",Display.Path(target)+"\n仅修改索引或维护状态，不修改原文件。","确认"))continue;
                await Run("更新维护状态",async()=>{
                    if(choice.SelectedIndex==4)await Call("index_pause",new{path=target,paused=!paused,confirmed=true});
                    else if(choice.SelectedIndex==5)await Call("index_maintain",new{path=target,invalidate=true,confirmed=true});
                    else await Call("index_authorize",new{path=target,continuous=false,confirmed=true});
                    Notify("维护状态已更新");
                });
            }
            else
            {
                var request=new Dictionary<string,object>{{"query",q.Text},{"maxResults",1000}};
                if(!string.IsNullOrWhiteSpace(ext.Text))request["extension"]=ext.Text;
                JsonElement? results=null;await Run("正在查询索引",async()=>results=await Call("index_query",request));
                if(!results.HasValue)continue;
                var r=results.Value;var rows=Bridge.Decode<Entry[]>(r.GetProperty("rows"));var list=MakeList(rows,"list",ListViewSelectionMode.Single);list.Height=380;
                var result=Dialog("索引查询结果",new StackPanel{Spacing=8,Children={Wrap($"显示 {rows.Length} 项 · 已跳过 {r.GetProperty("staleCandidates").GetInt32()} 个失效候选"),list}},"定位","返回");Wide(result,800);
                if(await result.ShowAsync()==ContentDialogResult.Primary&&list.SelectedItem is Entry entry){await Navigate(Active,entry.Path,true);return;}
            }
        }
    }
    async Task ShowLocks(string[] paths)
    {
        if(paths.Length==0)throw new IOException("请先选中需要诊断的文件");
        if(!await Confirm("检查文件占用",$"通过 Windows Restart Manager 查询 {paths.Length} 个选中文件的关联进程。不会结束进程或强制释放句柄。","诊断"))return;
        JsonElement? result=null;await Run("正在诊断文件占用",async()=>result=await Call("lock_inspect",new{paths}));
        if(!result.HasValue)return;
        var rows=result.Value.GetProperty("processes").EnumerateArray().Select(p=>$"{p.GetProperty("name").GetString()} · PID {p.GetProperty("pid").GetUInt32()}").ToArray();
        var d=Dialog("文件占用结果",new StackPanel{Spacing=10,Children={Text($"报告 {rows.Length} 个关联进程",16,true),Wrap("结果来自 Windows Restart Manager。空结果不保证文件可写或未被其他机制占用。"),new ListView{ItemsSource=rows,Height=220}}},"","关闭");Wide(d);await d.ShowAsync();
    }
    async Task ShowArchive(Pane pane,string[] selection)
    {
        if(pane.Path is null||selection.Length==0)throw new IOException("请先选中归档或需要压缩的文件");
        var zip=selection.Length==1&&new[]{".zip",".tar",".tar.gz",".tgz"}.Any(x=>selection[0].EndsWith(x,StringComparison.OrdinalIgnoreCase));
        var choices=zip?new[]{"浏览归档内容","验证完整性","智能解压","创建 ZIP","创建 TAR","创建 TAR.GZ"}:new[]{"创建 ZIP","创建 TAR","创建 TAR.GZ"};
        var action=new ComboBox{Header="操作",ItemsSource=choices,SelectedIndex=0,HorizontalAlignment=HorizontalAlignment.Stretch};
        var name=new TextBox{Header="输出名称（创建必填，解压可选）",Text=zip?"":"压缩包.zip"};
        var compression=new ComboBox{Header="创建压缩方法",ItemsSource=new[]{"Deflate 压缩","仅存储"},SelectedIndex=0,HorizontalAlignment=HorizontalAlignment.Stretch};
        action.SelectionChanged+=(_,_)=>{var selected=choices[action.SelectedIndex];compression.Visibility=selected=="创建 ZIP"?Visibility.Visible:Visibility.Collapsed;if(selected.StartsWith("创建 "))name.Text=selected=="创建 TAR"?"归档.tar":selected=="创建 TAR.GZ"?"归档.tar.gz":"压缩包.zip";else name.Text="";};compression.Visibility=choices[action.SelectedIndex]=="创建 ZIP"?Visibility.Visible:Visibility.Collapsed;
        var d=Dialog("压缩与解压",new StackPanel{Spacing=10,Children={Wrap("支持 ZIP、TAR、TAR.GZ。TAR 只支持普通文件与目录，不验证内容哈希。解析在独立受限进程中进行，目标已存在时拒绝覆盖。"),Text($"{selection.Length} 项 · "+Display.Path(pane.Path)),action,name,compression}},"继续","取消");Wide(d);
        if(await d.ShowAsync()!=ContentDialogResult.Primary)return;
        var op=choices[action.SelectedIndex];
        if(op is "浏览归档内容" or "验证完整性")
        {
            JsonElement? report=null;await Run(op,async()=>report=await Call(op=="浏览归档内容"?"archive_inspect":"archive_test",new{path=selection[0]}));
            if(!report.HasValue)return;var r=report.Value;
            var rows=r.GetProperty("rows").EnumerateArray().Select(x=>x.GetProperty("name").GetString()+"    "+Display.Size(x.GetProperty("size").GetInt64())).ToArray();
            var info=Dialog(op,new StackPanel{Spacing=8,Children={Text($"{r.GetProperty("count").GetInt32()} 项 · {Display.Size(r.GetProperty("logicalBytes").GetInt64())}",16,true),Wrap("格式："+r.GetProperty("format").GetString()+" · "+(op=="验证完整性"?(r.GetProperty("format").GetString()=="tar"?"已验证结构与长度；普通 TAR 不包含成员数据校验和。":"已读取成员并验证格式提供的校验和。"):"已完成归档预检。")),new ListView{ItemsSource=rows,Height=350}}},"","关闭");Wide(info);await info.ShowAsync();return;
        }
        if(!string.IsNullOrEmpty(name.Text)&&Path.GetFileName(name.Text)!=name.Text)throw new IOException("输出名称不能包含路径");
        var args=new Dictionary<string,object>();
        if(op=="智能解压"){args["path"]=selection[0];args["directory"]=pane.Path;if(!string.IsNullOrWhiteSpace(name.Text))args["name"]=name.Text;}
        else{if(string.IsNullOrWhiteSpace(name.Text))throw new IOException("请输入归档文件名");args["paths"]=selection;args["target"]=Path.Combine(pane.Path,name.Text);args["format"]=op=="创建 TAR"?"tar":op=="创建 TAR.GZ"?"tar.gz":"zip";args["compression"]=op=="创建 TAR"?"store":op=="创建 TAR.GZ"?"gzip":compression.SelectedIndex==1?"store":"deflate";}
        JsonElement? prepared=null;await Run("正在预检归档",async()=>prepared=await Call(op=="智能解压"?"archive_prepare_extract":"archive_prepare_create",args));
        if(!prepared.HasValue)return;var p=prepared.Value;
        if(!await Confirm(op,"输出位置：\n"+p.GetProperty("target").GetString()+"\n不会覆盖已有文件，也不会删除源文件。","执行"))return;
        await Run(op,async()=>{var result=await Get<TransferResult>("transfer_execute",new{token=p.GetProperty("token").GetUInt64()});await Changed(result.Records,pane,result.Skipped,result.Unstarted,result.StoppedReason);});
    }
}
