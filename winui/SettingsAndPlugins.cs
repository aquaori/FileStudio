using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Automation;
using System.Text.Json;

namespace FileStudio.WinUI;

public sealed partial class MainWindow
{
    static readonly Dictionary<string,string> pluginDescriptions = new()
    {
        ["official.storage"]="统计指定目录的逻辑大小、一级占用与大文件。",
        ["official.search"]="在明确指定目录及子目录中匹配文件名称或通配符。",
        ["official.compare"]="比较两个目录，验证内容或预演缺失项补齐，不覆盖原文件。",
        ["official.shelf"]="保存本地路径及身份引用，移除引用不会删除源文件。",
        ["official.batch"]="批量生成新名称，预检并确认后执行。",
        ["official.archive"]="浏览、验证、智能解压与创建 ZIP/TAR/TAR.GZ；独立进程按需启动。",
        ["official.locks"]="通过 Windows Restart Manager 检查选中文件的占用情况。",
        ["official.apps"]="读取 Windows 已登记的桌面应用，提供筛选和系统设置入口，不执行卸载命令。",
        ["official.organize"]="保存静态集合、多标签和目录工作空间；不移动源文件。",
        ["official.media"]="图片、PDF 和音视频属性；图片调整与转换、PDF 单页导出、页面提取、合并与旋转、音频转换与提取。",
        ["official.developer"]="本地 Git 状态、分支与路径引用，显式打开系统终端。"
    };
    static readonly (string Name, string Description, string[] Plugins)[] Profiles =
    [
        ("极简","基础浏览与文件操作",[]),
        ("日常","日常文件收集与整理",["official.shelf","official.organize"]),
        ("效率","范围搜索、空间、比较、暂存与批量处理",["official.storage","official.search","official.compare","official.shelf","official.batch"]),
        ("创作","素材整理、暂存与批量重命名",["official.search","official.shelf","official.batch","official.storage"]),
        ("开发","项目目录比较、搜索与批量处理",["official.search","official.compare","official.batch","official.storage","official.developer"]),
        ("维护","空间分析、搜索、目录比较与批量操作",["official.storage","official.search","official.compare","official.batch"]),
        ("完整","开启当前已实现的官方插件入口",["official.storage","official.search","official.compare","official.shelf","official.batch","official.archive","official.locks","official.apps","official.organize","official.media","official.developer"])
    ];
    string ShapeLabel(Shape shape) => shape switch { Shape.Explorer=>"Explorer · 详细列表", Shape.Finder=>"Finder · 多列浏览", _=>"Studio · 动态操作岛" };
    static Border PreviewBlock(byte r,byte g,byte b,double width,double height) => new() { Width=width,Height=height,CornerRadius=new CornerRadius(2),Background=Brush(r,g,b),HorizontalAlignment=HorizontalAlignment.Left };
    FrameworkElement LayoutPreview(Shape shape)
    {
        var frame=new Grid{Width=160,Height=100,RowSpacing=3,Padding=new Thickness(5),Background=Brush(240,243,248)};
        frame.RowDefinitions.Add(new RowDefinition{Height=new GridLength(13)});frame.RowDefinitions.Add(new RowDefinition{Height=Star()});
        var top=new StackPanel{Orientation=Orientation.Horizontal,Spacing=4,Children={PreviewBlock(189,203,223,19,7),PreviewBlock(208,216,229,45,7),PreviewBlock(224,229,238,62,7)}};Add(frame,top);
        var region=new Grid{ColumnSpacing=4};if(shape==Shape.Studio)region.ColumnDefinitions.Add(Col(12));region.ColumnDefinitions.Add(Col(33));region.ColumnDefinitions.Add(new ColumnDefinition{Width=Star()});
        if(shape==Shape.Studio){var track=new StackPanel{Background=Brush(226,233,243),Padding=new Thickness(3),Spacing=8};for(int i=0;i<4;i++)track.Children.Add(PreviewBlock(151,175,207,6,6));Add(region,track);}
        var side=new StackPanel{Background=Brush(229,234,242),Padding=new Thickness(4),Spacing=6};for(int i=0;i<6;i++)side.Children.Add(PreviewBlock(i==1?(byte)131:(byte)181,i==1?(byte)171:(byte)195,i==1?(byte)224:(byte)214,23-i%3*3,4));Add(region,side,0,shape==Shape.Studio?1:0);
        var content=new Grid{Background=Brush(255,255,255),Padding=new Thickness(5),RowSpacing=3};content.RowDefinitions.Add(new RowDefinition{Height=new GridLength(10)});content.RowDefinitions.Add(new RowDefinition{Height=Star()});content.RowDefinitions.Add(new RowDefinition{Height=new GridLength(shape==Shape.Studio?12:4)});Add(content,PreviewBlock(193,205,225,48,5));
        if(shape==Shape.Finder)
        {
            var columns=new Grid{ColumnSpacing=3};for(int i=0;i<3;i++){columns.ColumnDefinitions.Add(new ColumnDefinition{Width=Star()});var rows=new StackPanel{Spacing=5,Padding=new Thickness(1)};for(int j=0;j<5;j++)rows.Children.Add(PreviewBlock(j==1?(byte)151:(byte)207,j==1?(byte)186:(byte)217,j==1?(byte)233:(byte)232,18,4));Add(columns,rows,0,i);}Add(content,columns,1);
        }
        else
        {
            var rows=new StackPanel{Spacing=5};for(int i=0;i<6;i++){var row=new StackPanel{Orientation=Orientation.Horizontal,Spacing=4};row.Children.Add(PreviewBlock(i<3?(byte)224:(byte)164,i<3?(byte)179:(byte)188,i<3?(byte)71:(byte)218,7,6));row.Children.Add(PreviewBlock(194,205,221,shape==Shape.Studio?40:51,4));row.Children.Add(PreviewBlock(224,229,237,14,4));rows.Children.Add(row);}Add(content,rows,1);
            if(shape==Shape.Studio){var dock=new Border{CornerRadius=new CornerRadius(4),Background=Brush(222,234,251),Width=62,Height=10,HorizontalAlignment=HorizontalAlignment.Center};Add(content,dock,2);}
        }
        Add(region,content,0,shape==Shape.Studio?2:1);Add(frame,region,1);
        return new Border{CornerRadius=new CornerRadius(5),BorderThickness=new Thickness(1),BorderBrush=Brush(177,190,209),Child=frame};
    }
    (Grid Content,Func<Shape> Selected) ShapePicker(Shape initial)
    {
        var grid=new Grid{ColumnSpacing=8};var choices=new List<RadioButton>();
        foreach(var mode in Enum.GetValues<Shape>())
        {
            grid.ColumnDefinitions.Add(new ColumnDefinition{Width=Star()});
            var card=new StackPanel{Spacing=6};card.Children.Add(LayoutPreview(mode));card.Children.Add(Text(ShapeLabel(mode),12,true));card.Children.Add(Wrap(mode==Shape.Explorer?"熟悉的路径、工具栏与详细列表":mode==Shape.Finder?"并排查看父目录、当前目录和选区":"简洁资源轨道与选区命令",11));
            var choice=new RadioButton{GroupName="BrowseShape",Content=card,IsChecked=mode==initial,Tag=mode,VerticalAlignment=VerticalAlignment.Top,HorizontalAlignment=HorizontalAlignment.Stretch};
            AutomationProperties.SetName(choice,mode.ToString());choices.Add(choice);Add(grid,choice,0,choices.Count-1);
        }
        return(grid,()=>choices.FirstOrDefault(r=>r.IsChecked==true)?.Tag is Shape v?v:initial);
    }
    void Wide(ContentDialog d,double width=690){d.Resources["ContentDialogMaxWidth"]=width;d.Resources["ContentDialogMaxHeight"]=680d;}
    async Task ApplyProfile(string profile,HashSet<string>? chosen=null)
    {
        var spec=Profiles.First(x=>x.Name==profile);
        var enable=chosen??spec.Plugins.ToHashSet(StringComparer.Ordinal);
        foreach(var p in plugins.ToArray())if(p.Enabled!=enable.Contains(p.Id))plugins=await Get<Plugin[]>("plugin_enable",new{id=p.Id,enabled=enable.Contains(p.Id)});
        prefs.Profile=enable.SetEquals(spec.Plugins)?profile:"自定义 · "+profile;
    }
    async Task Onboarding()
    {
        if(IsPicker||onboardingOpen)return;
        onboardingOpen=true;
        try
        {
            var welcome=new StackPanel{Spacing=12,Children={Text("为你的文件选择熟悉的打开方式",19,true),Wrap("可直接进入基础文件管理器，也可以选择浏览形态、功能套餐与外观。所有插件按需使用，首次设置不扫描文件或启动索引。")}};
            var begin=Dialog("欢迎使用 File Studio",welcome,"快速定制","直接使用");
            if(await begin.ShowAsync()!=ContentDialogResult.Primary){prefs.Shape=Shape.Explorer;await ApplyProfile("极简");prefs.Onboarded=true;SavePrefs();LayoutBody();RenderPanes();return;}
            var selectedShape=prefs.Shape;
            while(true)
            {
                var (shapeGrid,selected)=ShapePicker(selectedShape);
                var shapeDialog=Dialog("选择浏览形态",new StackPanel{Spacing=12,Children={Wrap("三种形态使用相同的文件操作和插件设置。以后可以随时切换。"),shapeGrid}},"下一步","跳过");
                Wide(shapeDialog,760);
                if(await shapeDialog.ShowAsync()!=ContentDialogResult.Primary){prefs.Shape=Shape.Explorer;await ApplyProfile("极简");break;}
                selectedShape=selected();
                var profile=new ComboBox{Header="功能套餐",ItemsSource=Profiles.Select(x=>x.Name+" · "+x.Description).ToArray(),SelectedIndex=0,HorizontalAlignment=HorizontalAlignment.Stretch};
                var switches=new StackPanel{Spacing=3};
                var pluginChecks=plugins.Select(p=>new CheckBox{Content=p.Name,Tag=p.Id}).ToArray();
                foreach(var check in pluginChecks)switches.Children.Add(check);
                void sync(){var ids=Profiles[Math.Max(0,profile.SelectedIndex)].Plugins;foreach(var c in pluginChecks)c.IsChecked=ids.Contains((string)c.Tag);}
                sync();profile.SelectionChanged+=(_,_)=>sync();
                var theme=new ComboBox{Header="外观",ItemsSource=new[]{"跟随系统","浅色","深色"},SelectedIndex=prefs.Theme=="light"?1:prefs.Theme=="dark"?2:0,HorizontalAlignment=HorizontalAlignment.Stretch};
                var content=new StackPanel{Spacing=11,Children={profile,Wrap("以下仅列出当前已实现的官方插件。启用入口不授予索引、后台监控或管理员权限。",12),switches,theme}};
                var d=Dialog("选择功能与外观",new ScrollViewer{Content=content,MaxHeight=480,VerticalScrollBarVisibility=ScrollBarVisibility.Auto},"开始使用","跳过");d.SecondaryButtonText="返回";Wide(d);
                var result=await d.ShowAsync();
                if(result==ContentDialogResult.Secondary)continue;
                if(result!=ContentDialogResult.Primary){prefs.Shape=Shape.Explorer;await ApplyProfile("极简");break;}
                var ids=pluginChecks.Where(c=>c.IsChecked==true).Select(c=>(string)c.Tag).ToHashSet(StringComparer.Ordinal);
                prefs.Shape=selectedShape;prefs.Theme=theme.SelectedIndex==1?"light":theme.SelectedIndex==2?"dark":"system";
                await ApplyProfile(Profiles[profile.SelectedIndex].Name,ids);
                break;
            }
            prefs.Onboarded=true;SavePrefs();ApplyTheme();LayoutBody();RenderPanes();if(tabStates.Count>0&&Active.Path is not null)await Load(Active);
        }
        catch(Exception e){Notify("配置未完整保存",e.Message,InfoBarSeverity.Error);plugins=await Get<Plugin[]>("plugin_status");}
        finally { onboardingOpen=false; }
    }
    async Task ShowSettings()
    {
        if(IsPicker||onboardingOpen||tabStates.Count==0)return;
        await Safe(async()=>
        {
            var (shapeGrid,selected)=ShapePicker(prefs.Shape);
            var theme=new ComboBox{Header="主题",ItemsSource=new[]{"跟随系统","浅色","深色"},SelectedIndex=prefs.Theme=="light"?1:prefs.Theme=="dark"?2:0,HorizontalAlignment=HorizontalAlignment.Stretch};
            var density=new ComboBox{Header="文件列表密度",ItemsSource=new[]{"舒适","标准","紧凑"},SelectedIndex=prefs.Density=="comfortable"?0:prefs.Density=="compact"?2:1,HorizontalAlignment=HorizontalAlignment.Stretch};
            var startup=new ComboBox{Header="启动时打开",ItemsSource=new[]{"主页","指定目录","上次正常关闭的会话"},SelectedIndex=prefs.Startup=="directory"?1:prefs.Startup=="session"?2:0,HorizontalAlignment=HorizontalAlignment.Stretch};
            var startupDirectory=new TextBox{Header="启动目录（完整路径）",Text=prefs.StartupDirectory??"",Visibility=startup.SelectedIndex==1?Visibility.Visible:Visibility.Collapsed};
            startup.SelectionChanged+=(_,_)=>startupDirectory.Visibility=startup.SelectedIndex==1?Visibility.Visible:Visibility.Collapsed;
            var privacy=new CheckBox{Content="私人浏览：不保存新的目录视图或会话",IsChecked=prefs.PrivateBrowsing};
            var content=new StackPanel{Spacing=12,Children={Text("浏览形态",15,true),shapeGrid,theme,density,startup,startupDirectory,privacy,Wrap("会话恢复仅重新选择身份仍一致的首批可见项目，不自动执行上次的文件操作。",12),Wrap($"功能套餐：{prefs.Profile} · {plugins.Count(p=>p.Enabled)} 个插件已启用"),Wrap("形态切换保留当前目录、标签、窗格、选区及插件配置。",12)}};
            var d=Dialog("设置",new ScrollViewer{Content=content,VerticalScrollBarVisibility=ScrollBarVisibility.Auto,MaxHeight=495},"应用","取消");Wide(d,760);d.SecondaryButtonText="插件管理";
            var result=await d.ShowAsync();
            if(result==ContentDialogResult.Secondary){await ShowPlugins();return;}
            if(result!=ContentDialogResult.Primary)return;
            if(startup.SelectedIndex==1&&(string.IsNullOrWhiteSpace(startupDirectory.Text)||!SafeLocation(startupDirectory.Text))){Notify("启动目录无效","请输入完整路径。",InfoBarSeverity.Warning);return;}
            prefs.Startup=startup.SelectedIndex==1?"directory":startup.SelectedIndex==2?"session":"home";prefs.StartupDirectory=startupDirectory.Text;
            prefs.PrivateBrowsing=privacy.IsChecked==true;
            prefs.Shape=selected();prefs.Theme=theme.SelectedIndex==1?"light":theme.SelectedIndex==2?"dark":"system";prefs.Density=density.SelectedIndex==0?"comfortable":density.SelectedIndex==2?"compact":"standard";SavePrefs();ApplyTheme();LayoutBody();RenderPanes();
            if(Mode==Shape.Finder)await PopulateFinder(Active,Active.Revision);
        },"设置失败");
    }
    async Task ShowPlugins()
    {
        if(IsPicker||operation)return;
        await Safe(async()=>
        {
            plugins=await Get<Plugin[]>("plugin_status");
            var content=new StackPanel{Spacing=10};content.Children.Add(Wrap("官方插件按需执行，不会因显示入口自动扫描文件。",12));
            var statuses=new Dictionary<string,TextBlock>();var toggles=new Dictionary<string,ToggleSwitch>();Plugin? requested=null;ContentDialog? dialog=null;
            foreach(var p in plugins)
            {
                var row=new Grid{ColumnSpacing=10};row.ColumnDefinitions.Add(Col(40));row.ColumnDefinitions.Add(new ColumnDefinition{Width=Star()});row.ColumnDefinitions.Add(new ColumnDefinition{Width=GridLength.Auto});
                Add(row,Icon(pluginGlyphs.GetValueOrDefault(p.Id,"\uE90F"),25));
                var info=new StackPanel{Spacing=3};info.Children.Add(Text(p.Name,14,true));info.Children.Add(Wrap(pluginDescriptions.GetValueOrDefault(p.Id,""),12));
                var state=Text($"{(p.Enabled?"已启用":"未启用")} · 初始化 {p.Units.Sum(u=>u.InitializationCount)} 次",11);state.Opacity=.75;statuses[p.Id]=state;info.Children.Add(state);
                var open=Plain("打开",()=>{requested=plugins.First(x=>x.Id==p.Id);dialog?.Hide();return Task.CompletedTask;});open.IsEnabled=p.Enabled;open.HorizontalAlignment=HorizontalAlignment.Left;info.Children.Add(open);Add(row,info,0,1);
                var sw=new ToggleSwitch{IsOn=p.Enabled,OnContent="已启用",OffContent="未启用",MinWidth=96};AutomationProperties.SetName(sw,"启用"+p.Name);toggles[p.Id]=sw;
                bool updating=false;
                sw.Toggled+=async(_,_)=>{if(updating)return;var previous=plugins.First(x=>x.Id==p.Id).Enabled;if(sw.IsOn==previous)return;sw.IsEnabled=false;try{plugins=await Get<Plugin[]>("plugin_enable",new{id=p.Id,enabled=sw.IsOn});var updated=plugins.First(x=>x.Id==p.Id);open.IsEnabled=updated.Enabled;state.Text=$"{(updated.Enabled?"已启用":"未启用")} · 初始化 {updated.Units.Sum(u=>u.InitializationCount)} 次";prefs.Profile="自定义";SavePrefs();RenderNav();}catch(Exception ex){updating=true;sw.IsOn=previous;updating=false;state.Text=ex.Message;}finally{sw.IsEnabled=true;}};
                Add(row,sw,0,2);content.Children.Add(new Border{CornerRadius=new CornerRadius(7),BorderBrush=Brush(128,128,128,50),BorderThickness=new Thickness(1),Padding=new Thickness(13),Child=row});
            }
            dialog=Dialog("插件管理",new ScrollViewer{Content=content,VerticalScrollBarVisibility=ScrollBarVisibility.Auto,MaxHeight=500},"","完成");dialog.SecondaryButtonText="重新定制";Wide(dialog);
            var result=await dialog.ShowAsync();LayoutBody();RenderPanes();
            if(requested is not null&&requested.Enabled)await OpenPlugin(requested);
            else if(result==ContentDialogResult.Secondary)await Onboarding();
        },"无法读取插件");
    }
    static string ScanSummary(JsonElement scan)
    {
        int N(string key)=>scan.TryGetProperty(key,out var v)&&v.TryGetInt32(out var n)?n:0;
        bool B(string key)=>scan.TryGetProperty(key,out var v)&&v.ValueKind==JsonValueKind.True;
        var message=$"访问 {N("visited"):N0} 项 · {N("files"):N0} 个文件 · {N("directories"):N0} 个文件夹";
        if(B("truncated")||B("cancelled")||N("errors")+N("depthLimited")+N("skippedDevices")+N("skippedLinks")>0)message+="\n结果可能不完整："+string.Join("；",new[]{B("truncated")?"达到扫描上限":"",B("cancelled")?"已取消":"",N("errors")>0?$"{N("errors")} 项读取失败":"",N("depthLimited")>0?$"{N("depthLimited")} 项深度受限":"",N("skippedDevices")>0?$"{N("skippedDevices")} 个其他设备已跳过":"",N("skippedLinks")>0?$"{N("skippedLinks")} 个链接已跳过":""}.Where(v=>v.Length>0));
        if(N("skippedHidden")>0)message+=$"\n按设置跳过 {N("skippedHidden")} 个隐藏对象。";
        return message;
    }
    async Task OpenPlugin(Plugin plugin)
    {
        if(IsPicker||operation||!plugin.Enabled)return;
        var pane=Active;var path=pane.Path;var selection=pane.Selection.ToArray();await Safe(async()=>
        {
            switch(plugin.Id)
            {
                case "official.storage":
                    if(path is null)throw new IOException("请先打开一个文件夹");
                    var hidden=new CheckBox{Content="包含隐藏项目"};
                    var analysisDialog=Dialog("空间分析",new StackPanel{Spacing=8,Children={Wrap("分析范围："+Display.Path(path)),hidden}},"开始分析");
                    if(Environment.GetEnvironmentVariable("FILESTUDIO_BRIDGE_BASELINE")!="stdio")analysisDialog.SecondaryButtonText="查重与空目录";
                    var analysisChoice=await analysisDialog.ShowAsync();
                    if(analysisChoice==ContentDialogResult.Secondary){await ShowDuplicates(path,hidden.IsChecked==true);return;}
                    if(analysisChoice!=ContentDialogResult.Primary)return;
                    JsonElement? storage=null;await Run("正在分析空间",async()=>storage=await Call("storage",new{directory=path,hidden=hidden.IsChecked==true}));
                    if(storage.HasValue)await ShowStorage(storage.Value);break;
                case "official.search":
                    if(path is null)throw new IOException("请先打开一个文件夹");
                    var query=new TextBox{Header="名称或通配符",PlaceholderText="例如：报告 或 *.pdf",MinWidth=360};var glob=new CheckBox{Content="通配符匹配"};var include=new CheckBox{Content="包含隐藏项目"};
                    var searchDialog=Dialog("范围搜索",new StackPanel{Spacing=7,Children={Wrap("搜索范围："+Display.Path(path)),query,glob,include}},"搜索");
                    if(Environment.GetEnvironmentVariable("FILESTUDIO_BRIDGE_BASELINE")!="stdio")searchDialog.SecondaryButtonText="名称索引";
                    var searchChoice=await searchDialog.ShowAsync();
                    if(searchChoice==ContentDialogResult.Secondary){await ShowIndex(path);return;}
                    if(searchChoice!=ContentDialogResult.Primary||string.IsNullOrWhiteSpace(query.Text))return;
                    JsonElement? search=null;await Run("正在搜索",async()=>search=await Call("search",new{directory=path,query=query.Text,glob=glob.IsChecked==true,hidden=include.IsChecked==true}));
                    if(search.HasValue)await ShowSearch(search.Value);break;
                case "official.compare":
                    var other=pane==Current.Left?Current.Right:Current.Left;
                    var left=new TextBox{Header="左侧文件夹",Text=path is null?"":Display.Path(path),MinWidth=380};var right=new TextBox{Header="右侧文件夹",Text=other?.Path is null?"":Display.Path(other.Path)};var verify=new CheckBox{Content="验证实际内容（读取文件）"};
                    var compareDialog=Dialog("目录比较",new StackPanel{Spacing=8,Children={left,right,verify}},"比较");
                    if(Environment.GetEnvironmentVariable("FILESTUDIO_BRIDGE_BASELINE")!="stdio")compareDialog.SecondaryButtonText="补齐缺失项";
                    var compareAction=await compareDialog.ShowAsync();
                    if(compareAction==ContentDialogResult.Secondary){await ShowSync(left.Text,right.Text);return;}
                    if(compareAction!=ContentDialogResult.Primary)return;
                    JsonElement? comparison=null;await Run("正在比较目录",async()=>comparison=await Call("compare",new{left=left.Text,right=right.Text,verify=verify.IsChecked==true}));
                    if(comparison.HasValue)await ShowComparison(comparison.Value,left.Text,right.Text);break;
                case "official.shelf": await ShowShelf(selection);break;
                case "official.batch": await ShowBatch(pane,selection);break;
                case "official.archive": await ShowArchive(pane,selection);break;
                    case "official.locks": await ShowLocks(selection);break;
                    case "official.apps": await ShowApps();break;
                    case "official.organize": await ShowOrganization(pane,selection);break;
                    case "official.media": await ShowMedia(pane,selection);break;
                    case "official.developer": await ShowDeveloper(pane,selection);break;
            }
        },plugin.Name+"失败");
        await Safe(async()=>{plugins=await Get<Plugin[]>("plugin_status");RenderNav();});
    }
    async Task ShowStorage(JsonElement report)
    {
        var total=report.GetProperty("logicalBytes").GetInt64();
        var rows=report.GetProperty("groups").EnumerateArray().Select(x=>Display.Name(x.GetProperty("path").GetString())+"     "+Display.Size(x.GetProperty("logicalBytes").GetInt64())).ToArray();
        var large=report.GetProperty("largest").EnumerateArray().Select(x=>Display.Path(x.GetProperty("path").GetString()??"")+"     "+Display.Size(x.GetProperty("logicalBytes").GetInt64())).ToArray();
        var content=new StackPanel{Spacing=9,Children={Text("已统计逻辑大小",13),Text(Display.Size(total),31,true),Wrap("逻辑文件长度，不代表实际磁盘占用。",12),Wrap(ScanSummary(report.GetProperty("scan")),12),Text("一级目录与文件",14,true),new ListView{ItemsSource=rows,Height=170,SelectionMode=ListViewSelectionMode.None},Text("最大的文件",14,true),new ListView{ItemsSource=large,Height=170,SelectionMode=ListViewSelectionMode.None}}};
        if(report.GetProperty("otherGroupBytes").GetInt64()>0)content.Children.Add(Wrap("超出分组上限的其他项目："+Display.Size(report.GetProperty("otherGroupBytes").GetInt64()),12));
        var d=Dialog("空间分析",new ScrollViewer{Content=content,VerticalScrollBarVisibility=ScrollBarVisibility.Auto,MaxHeight=510},"","关闭");Wide(d);await d.ShowAsync();
    }
    async Task ShowSearch(JsonElement report)
    {
        var rows=Bridge.Decode<Entry[]>(report.GetProperty("rows"));var list=MakeList(rows,"list",ListViewSelectionMode.Single);list.Height=380;
        var content=new StackPanel{Spacing=8,Children={Text($"匹配 {report.GetProperty("matches").GetInt32():N0} 项 · 显示 {rows.Length:N0} 项",15,true),Wrap(ScanSummary(report.GetProperty("scan")),12),list}};
        var d=Dialog("搜索结果",content,"定位","关闭");Wide(d);if(await d.ShowAsync()==ContentDialogResult.Primary&&list.SelectedItem is Entry e)await Navigate(Active,e.Path,true);
    }
    async Task ShowComparison(JsonElement report,string left,string right)
    {
        var rows=report.GetProperty("rows").EnumerateArray().Select(x=>$"{x.GetProperty("difference").GetString()}     {x.GetProperty("relative").GetString()}").ToArray();
        var content=new StackPanel{Spacing=8,Children={Text($"共 {report.GetProperty("total").GetInt32():N0} 项 · 显示 {rows.Length:N0} 项",15,true),Wrap("左侧："+ScanSummary(report.GetProperty("leftScan")),12),Wrap("右侧："+ScanSummary(report.GetProperty("rightScan")),12),new ListView{ItemsSource=rows,Height=340,SelectionMode=ListViewSelectionMode.None}}};
        var d=Dialog("目录比较结果",content,Environment.GetEnvironmentVariable("FILESTUDIO_BRIDGE_BASELINE")!="stdio"?"补齐缺失项":"","关闭");Wide(d);
        if(await d.ShowAsync()==ContentDialogResult.Primary)await ShowSync(left,right);
    }
    async Task ShowSync(string left,string right)
    {
        var direction=new ComboBox{Header="方向",ItemsSource=new[]{"左侧 → 右侧","右侧 → 左侧"},SelectedIndex=0,HorizontalAlignment=HorizontalAlignment.Stretch};
        var mode=Dialog("补齐缺失项",new StackPanel{Spacing=8,Children={Wrap("左侧："+Display.Path(left)),Wrap("右侧："+Display.Path(right)),direction,Wrap("只复制目标不存在的文件，创建缺失目录。保留所有目标原有对象，不覆盖或删除；新建目录使用目标默认属性。仅支持本地固定磁盘的物理目录。")}},"预演","取消");Wide(mode);
        if(await mode.ShowAsync()!=ContentDialogResult.Primary)return;
        JsonElement? prepared=null;var source=direction.SelectedIndex==0?left:right;var target=direction.SelectedIndex==0?right:left;
        await Run("正在预演同步",async()=>prepared=await Call("sync_prepare",new{source,target}));
        if(!prepared.HasValue)return;var p=prepared.Value;
        var scheduled=p.GetProperty("scheduled").GetInt32();var retained=p.GetProperty("retained").GetInt32();
        var rows=p.GetProperty("items").EnumerateArray().Select(x=>{
            var action=x.GetProperty("action").GetString() switch{"copy"=>"复制文件","createDirectory"=>"新建目录","keepExisting"=>"保留原目标",_=>"上级冲突，跳过"};
            return action+" · "+Display.Path(x.GetProperty("source").GetString()??"")+"\n→ "+Display.Path(x.GetProperty("destination").GetString()??"");
        }).ToArray();
        var content=new StackPanel{Spacing=8,Children={Text($"执行 {scheduled:N0} 项 · 保留或跳过 {retained:N0} 项",18,true),Wrap("文件逻辑大小："+Display.Size(p.GetProperty("logicalBytes").GetInt64())+"（不含命名流）"),Wrap("执行前逐项复验身份；出现晚到冲突或不确定结果即停止，已完成项保留于历史。"),new ListView{ItemsSource=rows,Height=330,SelectionMode=ListViewSelectionMode.None}}};
        var confirm=Dialog("同步预演",content,scheduled>0?"确认补齐":"", "取消");Wide(confirm,940);
        if(await confirm.ShowAsync()!=ContentDialogResult.Primary||scheduled==0)return;
        await Run("正在补齐缺失项",async()=>{var result=await Get<TransferResult>("transfer_execute",new{token=p.GetProperty("token").GetUInt64()});await Changed(result.Records,Active,result.Skipped,result.Unstarted,result.StoppedReason);});
    }
    async Task ShowShelf(string[] selection)
    {
        while(true)
        {
            var refs=await Call("shelf_list");var values=refs.EnumerateArray().Select(x=>new{Id=x.GetProperty("id").GetUInt64(),Path=x.GetProperty("path").GetString()??"",Available=x.GetProperty("available").GetBoolean()}).ToArray();
            var list=new ListView{ItemsSource=values.Select(x=>Display.Path(x.Path)+(x.Available?"":" · 引用已失效")).ToArray(),Height=285,SelectionMode=ListViewSelectionMode.Single};var d=Dialog("文件暂存台",new StackPanel{Spacing=8,Children={Wrap("暂存仅保留引用，不复制或删除实际文件。"),Text($"已暂存 {values.Length} 项"),list}},"定位","关闭");d.SecondaryButtonText=selection.Length>0?"添加当前选区":"移除选中引用";Wide(d);
            var result=await d.ShowAsync();
            if(result==ContentDialogResult.Primary&&list.SelectedIndex>=0&&values[list.SelectedIndex].Available){await Navigate(Active,values[list.SelectedIndex].Path,true);return;}
            if(result!=ContentDialogResult.Secondary)return;
            if(selection.Length>0){await Call("shelf_add",new{paths=selection});selection=[];}
            else if(list.SelectedIndex>=0)await Call("shelf_remove",new{ids=new[]{values[list.SelectedIndex].Id}});
        }
    }
    async Task ShowBatch(Pane pane,string[] selection)
    {
        if(selection.Length==0||selection.Length>100)throw new IOException("请选择 1 至 100 个文件或文件夹");
        var prefix=new TextBox{Header="统一前缀",PlaceholderText="可选，例如：项目-"};var names=selection.Select(x=>new TextBox{Header=Display.Name(x),Text=Display.Name(x)}).ToArray();var edit=new StackPanel{Spacing=8};edit.Children.Add(prefix);edit.Children.Add(Plain("应用前缀",()=>{for(int i=0;i<names.Length;i++)names[i].Text=prefix.Text+Display.Name(selection[i]);return Task.CompletedTask;}));foreach(var name in names)edit.Children.Add(name);
        var d=Dialog("批量重命名",new ScrollViewer{Content=edit,MaxHeight=430},"预检","取消");Wide(d);
        if(await d.ShowAsync()!=ContentDialogResult.Primary)return;
        var preview=await Get<Preview>("batch_prepare",new{requests=selection.Select((x,i)=>new{path=x,name=names[i].Text}).ToArray()});
        if(preview.Items.All(x=>x.Skipped)){Notify("没有名称需要修改");return;}
        if(!await Confirm("确认批量重命名",string.Join("\n",preview.Items.Take(12).Select(x=>Display.Name(x.Source)+" → "+Display.Name(x.Destination)))+$"\n共 {preview.Items.Length} 项","执行"))return;
        await Run("批量重命名",async()=>{var result=await Get<TransferResult>("batch_execute",new{token=preview.Token});await Changed(result.Records,pane,result.Skipped,result.Unstarted,result.StoppedReason);});
    }
}
