using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Markup;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Animation;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Data;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.UI.Windowing;
using Microsoft.UI.Dispatching;
using System.Collections.ObjectModel;
using System.Text.Json;
using Windows.Foundation;
using Windows.System;
using Windows.UI;

namespace FileStudio.WinUI;

internal enum Shape { Explorer, Finder, Studio }
internal sealed class Preferences { public Shape Shape { get; set; } = Shape.Explorer; public bool Onboarded { get; set; } public string Theme { get; set; } = "system"; public string Density { get; set; } = "standard"; public string Profile { get; set; } = "极简"; public List<string> Favorites { get; set; } = []; public Dictionary<string,DirectoryViewPreference> DirectoryViews {get;set;}=new(StringComparer.Ordinal); public string Startup {get;set;}="home"; public string StartupDirectory {get;set;}=""; public bool PrivateBrowsing {get;set;} public SavedSession? Session {get;set;} }
internal sealed record DirectoryViewPreference(string View,string Sort,bool Descending,bool Hidden,string IconScale,long Updated,bool Checkboxes=false,int[]? ColumnWidths=null,string? ScrollAnchor=null,int ScrollIndex=0);
internal sealed class Pane
{
    public string? Path; public Listing? Listing; public string Filter = ""; public string Sort = "name"; public string View = "details"; public string IconScale="medium"; public bool Descending, Hidden, Checkboxes;
    public int[] ColumnWidths=[150,94,83];
    public string? ScrollAnchor;public int ScrollIndex;public bool RestoringScroll;
    public List<string?> Back = [], Forward = [];
    public List<string> Selection = [], PreviousSelection = [];
    public Dictionary<string, string[]> SavedSelection = new(StringComparer.OrdinalIgnoreCase);
    public Dictionary<string,string> SelectionKeys = new(StringComparer.Ordinal);
    public Task SelectionCapture=Task.CompletedTask;
    public string? PreviousSelectionKey;
    public string[]? ExplicitSelection;
    public SavedSelectionItem[]? PendingSessionSelection;
    public int Revision;
    public readonly string ViewId = "pane-" + Guid.NewGuid().ToString("N");
    public int NextOffset;
    public bool LoadingMore, Loading, DeferredRestore;
    public Button? MoreButton;
    public ListView? List; public Grid? Body; public TextBlock? Title, Status; public BreadcrumbBar? Crumbs; public TextBox? Address, Search; public StackPanel? Dock; public Grid? FinderColumns;
    public Pane(string? path) { Path = path; }
}
internal sealed class TabState { public Pane Left; public Pane? Right; public bool RightActive; public TabState(string? path) { Left = new(path); } public Pane Active => RightActive && Right is not null ? Right : Left; }

public sealed partial class MainWindow : Window
{
    readonly string[] args;
    readonly string data;
    readonly Grid root = new();
    readonly Grid body = new();
    readonly StackPanel nav = new() { Spacing = 2, Padding = new Thickness(9, 8, 9, 8) };
    readonly StackPanel rail = new() { Spacing = 5, Padding = new Thickness(5, 8, 5, 8) };
    readonly Grid panesHost = new();
    readonly TabView tabs = new() { IsAddTabButtonVisible = true, TabWidthMode = TabViewWidthMode.SizeToContent, Height = 43, VerticalAlignment = VerticalAlignment.Center };
    readonly InfoBar notice = new() { IsOpen = false, IsClosable = true };
    readonly ProgressRing busyRing = new() { Width = 20, Height = 20, IsActive = false };
    readonly TextBlock busyText = new() { VerticalAlignment = VerticalAlignment.Center, FontSize = 12 };
    readonly Button cancelTask = new() { Content = "取消任务", Visibility = Visibility.Collapsed };
    readonly Button pauseTask = new() { Content = "暂停", Visibility = Visibility.Collapsed };
    readonly ProgressBar taskProgress = new() { Width=100, Visibility=Visibility.Collapsed, Minimum=0, Maximum=100 };
    readonly StackPanel global = new() { Orientation = Orientation.Horizontal, Spacing = 5, VerticalAlignment = VerticalAlignment.Center };
    readonly Border detailsHost = new() { Visibility = Visibility.Collapsed, Padding = new Thickness(16), BorderThickness = new Thickness(1, 0, 0, 0) };
    readonly StackPanel detailPanel = new() { Spacing = 8 };
    readonly ScrollViewer sideScroll = new() { VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };
    readonly Border panesFrame = new() { CornerRadius = new CornerRadius(8), BorderThickness = new Thickness(1) };
    readonly SemaphoreSlim coreGate = new(1);
    readonly SemaphoreSlim browseGate = new(1);
    readonly List<TabState> tabStates = [];
    readonly Stack<TabState> closedTabs = [];
    Preferences prefs = new();
    Bootstrap? bootstrap;
    Bridge? bridge;
    Plugin[] plugins = [];
    PickerConfig? picker;
    TextBox? pickerName;
    bool initialized, suppressTabs, changingSelection, operation, closing, sidebarVisible = true, detailsVisible, onboardingOpen;
    int activeIndex;
    long hwnd => WinRT.Interop.WindowNative.GetWindowHandle(this).ToInt64();
    new TabState Current => tabStates[Math.Clamp(activeIndex, 0, tabStates.Count - 1)];
    Pane Active => Current.Active;
    bool IsPicker => picker is not null || args.FirstOrDefault() == "--picker";
    Shape Mode => IsPicker ? Shape.Explorer : prefs.Shape;
    string prefPath => Path.Combine(data, "preferences.json");
    static readonly JsonSerializerOptions JsonOptions = new(JsonSerializerDefaults.Web) { WriteIndented = true };
    static readonly Dictionary<string, string> actionNames = new() { ["CreateFile"]="新建文件",["CreateDir"]="新建文件夹",["Move"]="移动 / 重命名",["Copy"]="复制",["Recycle"]="移到回收站",["Undo"]="撤销",["UndoCopy"]="撤销复制" };
    static readonly Dictionary<string, string> pluginGlyphs = new() { ["official.storage"]="\uE9D9",["official.search"]="\uE721",["official.compare"]="\uE8AB",["official.shelf"]="\uE77F",["official.batch"]="\uE8AC" };

    public MainWindow(string[] arguments)
    {
        StartupTrace.Mark("window-constructor");
        args = arguments;
        data = Environment.GetEnvironmentVariable("FILESTUDIO_WINUI_DATA_DIR") is { Length: > 0 } overrideData && Path.IsPathFullyQualified(overrideData) ? overrideData : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "FileStudio", "WinUI");
        if (!IsPicker) { try { prefs = JsonSerializer.Deserialize<Preferences>(File.ReadAllText(prefPath), JsonOptions) ?? new(); } catch { } }
        if (TryArgument("--shape") is string mode && Enum.TryParse<Shape>(mode, true, out var shape)) prefs.Shape = shape;
        Title = IsPicker ? "File Studio · 文件选择器" : "File Studio";
        try { SystemBackdrop = new MicaBackdrop(); } catch { }
        var workArea = DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Nearest).WorkArea;
        AppWindow.Resize(new Windows.Graphics.SizeInt32(Math.Min(IsPicker ? 1100 : 1320,workArea.Width), Math.Min(IsPicker ? 720 : 850,workArea.Height)));
        InstallWindowMinimum();
        root.Padding = new Thickness(8, 0, 8, 8);
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        Content = root;
        ApplyTheme();
        root.ActualThemeChanged+=(_,_)=>{UpdateWindowTheme();if(initialized&&tabStates.Count>0){RenderNav();RenderPanes();_=EnsureLoaded(Active);}};
        BuildShell();
        StartupTrace.Mark("shell-ready");
        root.Loaded += async (_, _) => { if (!initialized) { initialized = true; await Start(); } };
        AppWindow.Closing += async (_, e) =>
        {
            if (closing) return;
            e.Cancel = true;
            if (operation) { Notify("正在执行文件操作", "请等待任务结束或使用取消任务。", InfoBarSeverity.Warning); return; }
            closing = true;
            await SaveSession();
            CloseTaskCenter();
            if (bridge is not null) await bridge.DisposeAsync();
            if (IsPicker && Environment.ExitCode != 0) Environment.ExitCode = 1;
            Close();
        };
        AddShortcuts();
    }
    string? TryArgument(string option) { var i = Array.IndexOf(args, option); return i >= 0 && i + 1 < args.Length ? args[i + 1] : null; }
    string? InitialPath() { if (IsPicker) return null; for (int i = 0; i < args.Length; i++) { if (args[i] == "--shape") { i++; continue; } if (!args[i].StartsWith("--") && Path.IsPathFullyQualified(args[i])) return args[i]; } return null; }
    static void Add(Grid grid, FrameworkElement child, int row = 0, int col = 0) { Grid.SetRow(child, row); Grid.SetColumn(child, col); grid.Children.Add(child); }
    static GridLength Star(double n = 1) => new(n, GridUnitType.Star);
    static ColumnDefinition Col(double n) => new() { Width = new GridLength(n) };
    static FontIcon Icon(string glyph, double size = 16) => new() { Glyph = glyph, FontSize = size, FontFamily = new FontFamily("Segoe Fluent Icons") };
    static TextBlock Text(string text, double size = 13, bool strong = false) => new() { Text = text, FontSize = size, FontWeight = strong ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal, TextTrimming = TextTrimming.CharacterEllipsis, VerticalAlignment = VerticalAlignment.Center };
    static TextBlock Wrap(string text, double size = 13) => new() { Text = text, FontSize = size, TextWrapping = TextWrapping.Wrap };
    static SolidColorBrush Brush(byte r, byte g, byte b, byte a = 255) => new(Color.FromArgb(a, r, g, b));
    Brush ResourceBrush(string key, Brush fallback) => root.Resources.TryGetValue(key, out var value) && value is Brush b ? b : Application.Current.Resources.TryGetValue(key, out value) && value is Brush c ? c : fallback;
    static Button Btn(string glyph, string label, Func<Task> click, bool iconOnly = false)
    {
        var b = new Button { Padding = iconOnly ? new Thickness(8, 6, 8, 6) : new Thickness(10, 6, 10, 6), MinHeight = 34, VerticalAlignment = VerticalAlignment.Center };
        b.Content = iconOnly ? Icon(glyph) : new StackPanel { Orientation = Orientation.Horizontal, Spacing = 7, Children = { Icon(glyph), Text(label) } };
        if (iconOnly) { b.BorderThickness = new Thickness(0); b.Background = Brush(0,0,0,0); }
        ToolTipService.SetToolTip(b, label); AutomationProperties.SetName(b, label);
        b.Click += async (_, _) => await click(); return b;
    }
    static Button Plain(string label, Func<Task> click) { var b = new Button { Content = label, MinHeight = 34 }; b.Click += async (_, _) => await click(); return b; }
    static Border Line() => new() { Height = 1, Background = Brush(128,128,128,55), Margin = new Thickness(5, 7, 5, 7) };
    static void Transparent(Button b) { b.Background = Brush(0,0,0,0); b.BorderThickness = new Thickness(0); }
    static void SetAccent(Button b) { if (Application.Current.Resources.TryGetValue("AccentButtonStyle", out var s) && s is Style style) b.Style = style; }
    bool Dark => prefs.Theme=="dark"||(prefs.Theme=="system"&&root.ActualTheme==ElementTheme.Dark);
    void ApplyTheme()
    {
        root.RequestedTheme=prefs.Theme switch { "dark"=>ElementTheme.Dark,"light"=>ElementTheme.Light,_=>ElementTheme.Default };
        UpdateWindowTheme();
    }
    void UpdateWindowTheme()
    {
        if(AppWindowTitleBar.IsCustomizationSupported())
        {
            var titleBar=AppWindow.TitleBar;var dark=Dark;
            var background=dark?Color.FromArgb(255,26,31,37):Color.FromArgb(255,235,241,247);
            var foreground=dark?Colors.White:Colors.Black;
            titleBar.BackgroundColor=background;titleBar.ForegroundColor=foreground;
            titleBar.ButtonBackgroundColor=background;titleBar.ButtonForegroundColor=foreground;
            titleBar.ButtonHoverBackgroundColor=dark?Color.FromArgb(255,57,63,70):Color.FromArgb(255,216,225,233);
            titleBar.ButtonHoverForegroundColor=foreground;
            titleBar.InactiveBackgroundColor=background;titleBar.InactiveForegroundColor=dark?Colors.LightGray:Colors.DarkGray;
            titleBar.ButtonInactiveBackgroundColor=background;titleBar.ButtonInactiveForegroundColor=titleBar.InactiveForegroundColor;
        }
        panesFrame.BorderBrush=Dark?Brush(68,74,82):Brush(216,223,232);
        panesFrame.Background=Dark?Brush(35,40,47,245):Brush(255,255,255,220);
    }
    void SavePrefs() { if (IsPicker) return; try { Directory.CreateDirectory(data); var temp = prefPath + ".tmp"; File.WriteAllText(temp, JsonSerializer.Serialize(prefs, JsonOptions)); File.Move(temp, prefPath, true); } catch (Exception e) { Notify("保存设置失败", e.Message, InfoBarSeverity.Warning); } }
    void Notify(string title, string message = "", InfoBarSeverity severity = InfoBarSeverity.Informational) { notice.Title = title; notice.Message = message; notice.Severity = severity; notice.IsOpen = true; AutomationProperties.SetName(notice,title+" "+message); if(Microsoft.UI.Xaml.Automation.Peers.FrameworkElementAutomationPeer.FromElement(notice) is {} peer)peer.RaiseAutomationEvent(Microsoft.UI.Xaml.Automation.Peers.AutomationEvents.LiveRegionChanged); }
    async Task<JsonElement> Call(string op, object? payload = null)
    {
        var gate = Environment.GetEnvironmentVariable("FILESTUDIO_BRIDGE_BASELINE")!="stdio"&&(op=="list"||op=="resolve"||op=="selection_capture"||op=="selection_restore"||op=="transfer_prepare"||op=="queue_add"||op=="queue_list"||op=="queue_remove"||op=="clipboard_read")?browseGate:coreGate;
        await gate.WaitAsync();
        try { return await (bridge ?? throw new IOException("核心未连接")).Call(op, payload); }
        finally { gate.Release(); }
    }
    async Task<T> Get<T>(string op, object? payload = null) => Bridge.Decode<T>(await Call(op, payload));
    async Task Safe(Func<Task> work, string title = "操作失败")
    {
        try { await work(); } catch (Exception e) { Notify(title, e.Message, InfoBarSeverity.Error); }
    }
    async Task Run(string label, Func<Task> work)
    {
        if (operation) { Notify("已有任务正在运行"); return; }
        operation = true; busyRing.IsActive = true; busyText.Text = label; cancelTask.Visibility = Visibility.Visible;
        var timer=DispatcherQueue.CreateTimer();timer.Interval=TimeSpan.FromMilliseconds(250);
        bool reading=false;
        timer.Tick+=async(_,_)=>{
            if(reading||!operation||bridge is null)return;
            reading=true;
            try{
                var status=await bridge.Call("jobs");
                if(!operation)return;
                var progress=status.GetProperty("progress");
                if(progress.ValueKind!=JsonValueKind.Object)return;
                var transfer=progress.GetProperty("kind").GetString()=="transfer";
                var paused=status.GetProperty("paused").GetBoolean();
                var requested=status.GetProperty("pauseRequested").GetBoolean();
                var cancelling=status.GetProperty("cancelling").GetBoolean();
                pauseTask.Visibility=transfer?Visibility.Visible:Visibility.Collapsed;
                pauseTask.Content=requested?"继续":"暂停";
                pauseTask.IsEnabled=!cancelling;
                var bytes=progress.GetProperty("bytes").GetUInt64();var total=progress.GetProperty("totalBytes").GetUInt64();
                taskProgress.Visibility=transfer?Visibility.Visible:Visibility.Collapsed;
                string detail="";
                if(transfer&&progress.TryGetProperty("aggregate",out var all)&&all.ValueKind==JsonValueKind.Object){
                    var planned=all.GetProperty("plannedBytes").GetUInt64();var committed=all.GetProperty("committedBytes").GetUInt64();var staged=all.GetProperty("stagedBytes").GetUInt64();
                    taskProgress.IsIndeterminate=planned==0;
                    if(planned>0)taskProgress.Value=Math.Clamp(100d*(committed+(double)staged)/planned,0,100);
                    detail=$" · 已提交 {Display.Size((long)committed)} / {Display.Size((long)planned)}";
                }else{
                    taskProgress.IsIndeterminate=true;
                    if(transfer&&total>0)detail=$" · 当前复制流 {bytes*100d/total:F0}%";
                }
                busyText.Text=label+(cancelling?" · 正在取消":paused?" · 已暂停":requested?" · 等待安全暂停点":transfer?$" · 第 {progress.GetProperty("itemIndex").GetInt32()+1} 项":"")+detail;
            }catch{}finally{reading=false;}
        };
        if(Environment.GetEnvironmentVariable("FILESTUDIO_BRIDGE_BASELINE")!="stdio")timer.Start();
        try { await work(); } catch (Exception e) { Notify(label + "失败", e.Message, InfoBarSeverity.Error); }
        finally { operation = false;timer.Stop();busyRing.IsActive = false; busyText.Text = ""; cancelTask.Visibility = Visibility.Collapsed;pauseTask.Visibility=Visibility.Collapsed;taskProgress.Visibility=Visibility.Collapsed; }
    }
    void BuildShell()
    {
        root.Children.Clear();
        AutomationProperties.SetLiveSetting(notice,Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
        AutomationProperties.SetLiveSetting(busyText,Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
        var top = new Grid { MinHeight = 49, Padding = new Thickness(6, 4, 5, 3), ColumnSpacing = 10 };
        top.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        top.ColumnDefinitions.Add(new ColumnDefinition { Width = Star() });
        top.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var toggle = Btn("\uE700", "位置导航", () => { sidebarVisible = !sidebarVisible; LayoutBody(); return Task.CompletedTask; }, true);
        Add(top, toggle);
        if (!IsPicker) Add(top, tabs, 0, 1);
        else Add(top, Text("选择文件 / 路径", 18, true), 0, 1);
        global.Children.Clear();
        if (!IsPicker)
        {
            global.Children.Add(Btn("\uE721", "搜索文件、位置或操作  Ctrl+K", ShowPalette));
            global.Children.Add(Btn("\uE81C", "任务与历史", ShowHistory, true));
            global.Children.Add(Btn("\uE713", "设置", ShowSettings, true));
        }
        Add(top, global, 0, 2); Add(root, top);
        tabs.SelectionChanged += (_, _) =>
        {
            if (suppressTabs || tabs.SelectedIndex < 0 || tabs.SelectedIndex >= tabStates.Count) return;
            activeIndex = tabs.SelectedIndex; RenderPanes(); _ = EnsureLoaded(Current.Left); if (Current.Right is not null) _ = EnsureLoaded(Current.Right);
        };
        tabs.AddTabButtonClick += (_, _) => AddTab(Active.Path);
        tabs.TabCloseRequested += (_, e) => CloseTab(tabs.TabItems.IndexOf(e.Tab));
        Add(root, body, 1);
        var bottom = new Grid { ColumnSpacing = 8, Margin = new Thickness(3, 4, 3, 0) };
        bottom.ColumnDefinitions.Add(new ColumnDefinition { Width = Star() }); bottom.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        Add(bottom, notice);
        var task = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 7, Children = { busyRing, busyText,taskProgress,pauseTask, cancelTask } };
        pauseTask.Click+=async(_,_)=>await Safe(async()=>{
            if(bridge is null)return;
            var status=await bridge.Call("jobs");
            await bridge.Call(status.GetProperty("pauseRequested").GetBoolean()?"resume":"pause");
        });
        cancelTask.Click += async (_, _) => await Safe(CancelActiveTask);
        Add(bottom, task, 0, 1); Add(root, bottom, 2);
        detailsHost.Child = new ScrollViewer { Content = detailPanel, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
        LayoutBody();
    }
    void LayoutBody()
    {
        body.Children.Clear(); body.ColumnDefinitions.Clear();
        bool showRail = Mode == Shape.Studio && !IsPicker;
        body.ColumnDefinitions.Add(Col(showRail ? 49 : 0)); body.ColumnDefinitions.Add(Col(sidebarVisible ? 200 : 0));
        body.ColumnDefinitions.Add(new ColumnDefinition { Width = Star() }); body.ColumnDefinitions.Add(Col(detailsVisible && !IsPicker ? 244 : 0));
        rail.Children.Clear();
        if (showRail)
        {
            rail.Children.Add(Btn("\uE8B7", "文件", () => { sidebarVisible = !sidebarVisible; LayoutBody(); return Task.CompletedTask; }, true));
            if (prefs.Favorites.Count > 0) rail.Children.Add(Btn("\uE734", "收藏夹", () => { sidebarVisible = true; LayoutBody(); return Task.CompletedTask; }, true));
            if (plugins.Any(p => p.Enabled)) rail.Children.Add(Btn("\uE90F", "工具", ShowPlugins, true));
            rail.Children.Add(Btn("\uE713", "设置", ShowSettings, true));
        }
        Add(body, rail, 0, 0);
        if(sideScroll.Content is null)sideScroll.Content=nav;
        Add(body, sideScroll, 0, 1);
        UpdateWindowTheme();
        if(panesFrame.Child is null)panesFrame.Child=panesHost;
        Add(body,panesFrame,0,2);
        detailsHost.Visibility = detailsVisible && !IsPicker ? Visibility.Visible : Visibility.Collapsed; detailsHost.BorderBrush = Brush(140,140,140,55);
        Add(body, detailsHost, 0, 3);
        RenderNav(); RenderDetails();
    }
    async Task Start()
    {
        if (IsPicker) Environment.ExitCode = 1;
        try
        {
            var actualData = IsPicker ? Path.Combine(Path.GetTempPath(), "FileStudioPicker", Guid.NewGuid().ToString("N")) : data;
            StartupTrace.Mark("host-open-start");
            var opened = await Task.Run(()=>new Bridge(actualData));
            if(closing){await opened.DisposeAsync();return;}
            bridge=opened;
            StartupTrace.Mark("host-opened");
            if (IsPicker)
            {
                picker = await Get<PickerConfig>("picker_init", new { arguments = args.Skip(1).ToArray() });
                Title = picker.Mode switch { "save"=>"另存为", "folder"=>"选择文件夹", "path"=>"选择路径", _=>"打开文件" };
            }
            var host=bridge;
            var bootstrapTask=host.Call("bootstrap");
            var pluginTask=IsPicker?Task.FromResult<JsonElement>(default):host.Call("plugin_status");
            RestoreStartup();
            RebuildTabs(); RenderPanes();
            if (picker is not null) BuildPickerFooter();
            var initialLoad=EnsureLoaded(Current.Left);
            var secondaryLoad=Current.Right is not null?EnsureLoaded(Current.Right):Task.CompletedTask;
            bootstrap=Bridge.Decode<Bootstrap>(await bootstrapTask);
            if(!IsPicker)plugins=Bridge.Decode<Plugin[]>(await pluginTask);
            StartupTrace.Mark("bootstrap-ready");
            RenderNav();if(Active.Path is null)UpdatePane(Active);
            if (!IsPicker&&!prefs.Onboarded && !args.Contains("--skip-onboarding") && InitialPath() is null) await Onboarding();
            await initialLoad;
            await secondaryLoad;
            if (!IsPicker) await Call("ui_ready");
            if (bootstrap.Recovery + bootstrap.Unreadable > 0 && !IsPicker) Notify("存在未确认操作记录", $"{bootstrap.Recovery} 项待检查，{bootstrap.Unreadable} 项无法读取；不会自动重复执行。", InfoBarSeverity.Warning);
        }
        catch (Exception e) { Notify("初始化失败", e.Message, InfoBarSeverity.Error); if (IsPicker) Environment.ExitCode = 2; }
    }
    void RebuildTabs()
    {
        if (IsPicker) return;
        suppressTabs = true; tabs.TabItems.Clear();
        foreach (var t in tabStates) tabs.TabItems.Add(new TabViewItem { Header = Display.Name(t.Left.Path), IconSource = new FontIconSource { Glyph = t.Left.Path is null ? "\uE80F" : "\uE8B7", FontFamily = new FontFamily("Segoe Fluent Icons") }, IsClosable = tabStates.Count > 1 });
        tabs.SelectedIndex = activeIndex; suppressTabs = false;
    }
    void AddTab(string? path)
    {
        if (IsPicker || tabStates.Count >= 64) return;
        tabStates.Add(new TabState(path)); activeIndex = tabStates.Count - 1; RestoreDirectoryView(Active); RebuildTabs(); RenderPanes(); _ = EnsureLoaded(Active);
    }
    void CloseTab(int index)
    {
        if (index < 0 || index >= tabStates.Count || tabStates.Count <= 1) return;
        closedTabs.Push(tabStates[index]); tabStates.RemoveAt(index); activeIndex = Math.Min(index, tabStates.Count - 1); RebuildTabs(); RenderPanes(); _ = EnsureLoaded(Current.Left); if (Current.Right is not null) _ = EnsureLoaded(Current.Right);
    }
    void RestoreTab()
    {
        if (closedTabs.Count == 0 || tabStates.Count >= 64 || IsPicker) return;
        tabStates.Add(closedTabs.Pop()); activeIndex = tabStates.Count - 1; RebuildTabs(); RenderPanes(); _ = EnsureLoaded(Current.Left); if (Current.Right is not null) _ = EnsureLoaded(Current.Right);
    }
    string? navSignature;
    Bootstrap? navBootstrap;
    void RenderNav()
    {
        var signature=string.Join("|",IsPicker,Mode,root.ActualTheme,tabStates.Count>0?Active.Path:null,
            string.Join("\0",prefs.Favorites),string.Join("\0",plugins.Where(p=>p.Enabled).Select(p=>p.Id+":"+p.Name)));
        if(ReferenceEquals(navBootstrap,bootstrap)&&navSignature==signature)return;
        navSignature=signature;navBootstrap=bootstrap;
        nav.Children.Clear();
        void heading(string s) => nav.Children.Add(new TextBlock { Text=s, FontSize=11, Opacity=.70, FontWeight=Microsoft.UI.Text.FontWeights.SemiBold, Margin=new Thickness(10,13,0,4) });
        void item(string glyph, string label, string? path, Func<Task> go)
        {
            var b = Btn(glyph, label, go); b.HorizontalAlignment = HorizontalAlignment.Stretch; b.HorizontalContentAlignment = HorizontalAlignment.Left; b.Padding = new Thickness(10,6,7,6); Transparent(b);
            b.Content=new Grid{ColumnSpacing=7,ColumnDefinitions={Col(18),new ColumnDefinition{Width=Star()}},Children={Icon(glyph)}};
            var labelText=Text(label);Grid.SetColumn(labelText,1);((Grid)b.Content).Children.Add(labelText);
            b.HorizontalContentAlignment=HorizontalAlignment.Stretch;
            if (tabStates.Count > 0 && path is not null && Active.Path is not null && Display.Path(path).Equals(Display.Path(Active.Path), StringComparison.OrdinalIgnoreCase)) b.Background = ResourceBrush("SubtleFillColorSecondaryBrush", Brush(80,130,190,28));
            ToolTipService.SetToolTip(b, path is null ? label : Display.Path(path)); nav.Children.Add(b);
        }
        if (!IsPicker) item("\uE80F","主页",null,()=>Navigate(Active,null));
        if (bootstrap is null) { nav.Children.Add(Text("正在读取位置…")); return; }
        heading("常用位置");
        foreach (var l in bootstrap.Locations)
        {
            var glyph = l.Label switch { "Desktop"=>"\uE7F4","Documents"=>"\uE8A5","Downloads"=>"\uE896","Pictures"=>"\uEB9F","Music"=>"\uE8D6","Videos"=>"\uE714",_=>"\uE8B7" };
            item(glyph,Display.Location(l.Label),l.Path,()=>Navigate(Active,l.Path));
        }
        if (!IsPicker && prefs.Favorites.Count > 0)
        {
            heading("收藏夹"); foreach (var p in prefs.Favorites.ToArray()) item("\uE734",Display.Name(p),p,()=>Navigate(Active,p));
        }
        nav.Children.Add(Line()); heading("此电脑");
        foreach (var v in bootstrap.Volumes) item("\uEDA2","本地磁盘 (" + Display.Name(v.Root) + ")",v.Root,()=>Navigate(Active,v.Root));
        if (!IsPicker && plugins.Any(p=>p.Enabled))
        {
            nav.Children.Add(Line()); heading("工具");
            foreach (var p in plugins.Where(p=>p.Enabled)) item(pluginGlyphs.GetValueOrDefault(p.Id,"\uE90F"),p.Name,null,()=>OpenPlugin(p));
        }
        if (!IsPicker) { nav.Children.Add(Line()); item("\uE81C","任务与历史",null,ShowHistory); item("\uE713","设置",null,ShowSettings); }
    }
    void RenderPanes()
    {
        if (tabStates.Count == 0) return;
        panesHost.Children.Clear(); panesHost.ColumnDefinitions.Clear();
        panesHost.ColumnDefinitions.Add(new ColumnDefinition { Width = Star() });
        if (Current.Right is not null) panesHost.ColumnDefinitions.Add(new ColumnDefinition { Width = Star() });
        Add(panesHost, BuildPane(Current.Left));
        if (Current.Right is not null) Add(panesHost, BuildPane(Current.Right), 0, 1);
        RenderNav(); RenderDetails();
    }
    void FocusPane(Pane p)
    {
        if (tabStates.Count == 0) return;
        if(Current.Active==p){RenderDetails();return;}
        Current.RightActive = p == Current.Right;
        RenderNav(); RenderDetails();
    }
    Grid BuildPane(Pane p)
    {
        var frame = new Grid { RowSpacing = 0, MinWidth = 0 };
        for (int i = 0; i < 4; i++) frame.RowDefinitions.Add(new RowDefinition { Height = i==2 ? Star() : GridLength.Auto });
        frame.PointerPressed += (_, _) => { if (Current.Active != p) FocusPane(p); };
        var navigation = new Grid { Padding = new Thickness(12,9,12,7), ColumnSpacing=8 };
        navigation.ColumnDefinitions.Add(new ColumnDefinition { Width=GridLength.Auto });
        navigation.ColumnDefinitions.Add(new ColumnDefinition { Width=Star() });
        navigation.ColumnDefinitions.Add(Col(Current.Right is null ? 210 : 135));
        var buttons = new StackPanel { Orientation=Orientation.Horizontal,Spacing=1 };
        buttons.Children.Add(Btn("\uE72B","后退 (Alt+Left)",()=>GoHistory(p,true),true));
        buttons.Children.Add(Btn("\uE72A","前进 (Alt+Right)",()=>GoHistory(p,false),true));
        buttons.Children.Add(Btn("\uE74A","向上一级 (Alt+Up)",()=>Navigate(p,p.Listing?.Parent),true));
        buttons.Children.Add(Btn("\uE72C","刷新 (F5)",()=>Load(p),true));
        Add(navigation,buttons);
        var addr = new Grid { ColumnSpacing=3 };
        addr.ColumnDefinitions.Add(new ColumnDefinition { Width=Star() }); addr.ColumnDefinitions.Add(new ColumnDefinition { Width=GridLength.Auto });
        p.Crumbs = new BreadcrumbBar { VerticalAlignment=VerticalAlignment.Center, MinWidth=0 };
        p.Crumbs.ItemClicked += async (_, e)=> { if(p.Listing is not null && e.Index>=0 && e.Index<p.Listing.Crumbs.Length) await Navigate(p,p.Listing.Crumbs[e.Index]); };
        p.Address = new TextBox { PlaceholderText="输入完整路径", Visibility=Visibility.Collapsed, Text=p.Path is null?"":Display.Path(p.Path), VerticalAlignment=VerticalAlignment.Center };
        AutomationProperties.SetName(p.Address,"地址栏");
        p.Address.KeyDown += async (_, e)=> { if(e.Key==VirtualKey.Enter) { e.Handled=true; var input=p.Address.Text; EndAddress(p); await Navigate(p,input,true); } else if(e.Key==VirtualKey.Escape){e.Handled=true;EndAddress(p);} };
        p.Address.LostFocus += (_,_)=>EndAddress(p);
        var addressBox = new Border { Background=Dark?Brush(45,51,59):Brush(248,250,252), BorderBrush=Dark?Brush(73,81,91):Brush(218,225,233), BorderThickness=new Thickness(1), CornerRadius=new CornerRadius(6), Padding=new Thickness(6,0,0,0), Child=addr };
        Add(addr,p.Crumbs); Add(addr,p.Address); Add(addr,Btn("\uE70D","编辑地址 (Ctrl+L)",()=>{EditAddress(p);return Task.CompletedTask;},true),0,1);
        Add(navigation,addressBox,0,1);
        p.Search = new TextBox { PlaceholderText="搜索当前文件夹",Text=p.Filter, VerticalAlignment=VerticalAlignment.Center };
        AutomationProperties.SetName(p.Search,"搜索当前文件夹");
        var timer = DispatcherQueue.CreateTimer(); timer.Interval=TimeSpan.FromMilliseconds(180); timer.IsRepeating=false; timer.Tick+=async(_,_)=>await Load(p);
        p.Search.TextChanged+=(_,_)=>{p.Filter=p.Search.Text;timer.Stop();timer.Start();};
        Add(navigation,p.Search,0,2); Add(frame,navigation);
        var tool = new CommandBar { Background=Brush(0,0,0,0), DefaultLabelPosition=CommandBarDefaultLabelPosition.Right, Padding=new Thickness(11,1,10,2), IsDynamicOverflowEnabled=true, HorizontalAlignment=HorizontalAlignment.Left };
        AppBarButton Command(string glyph,string label,Func<Task> click)
        {
            var b = new AppBarButton { Icon=Icon(glyph), Label=label }; AutomationProperties.SetName(b,label); b.Click+=async(_,_)=>{FocusPane(p);await click();}; return b;
        }
        AppBarButton Menu(string glyph,string label,params (string,Func<Task>)[] items)
        {
            var b = new AppBarButton {Icon=Icon(glyph),Label=label}; var f=new MenuFlyout();
            foreach(var item in items){var m=new MenuFlyoutItem{Text=item.Item1};m.Click+=async(_,_)=>{FocusPane(p);await item.Item2();};f.Items.Add(m);}b.Flyout=f;return b;
        }
        tool.PrimaryCommands.Add(IsPicker?Menu("\uE710","新建",("文件夹",()=>Create(p,true))):Menu("\uE710","新建",("文件夹",()=>Create(p,true)),("空文件",()=>Create(p,false))));
        if (!IsPicker)
        {
            tool.PrimaryCommands.Add(new AppBarSeparator());
            if (Mode != Shape.Studio)
            {
                tool.PrimaryCommands.Add(Command("\uE8C6","剪切",()=>ClipboardWrite(p,true)));
                tool.PrimaryCommands.Add(Command("\uE8C8","复制",()=>ClipboardWrite(p,false)));
            }
            tool.PrimaryCommands.Add(Command("\uE77F","粘贴",()=>Paste(p)));
            if(Mode!=Shape.Studio){tool.PrimaryCommands.Add(Command("\uE8AC","重命名",()=>Rename(p)));tool.PrimaryCommands.Add(Command("\uE74D","回收",()=>Recycle(p)));}
            tool.PrimaryCommands.Add(new AppBarSeparator());
        }
        tool.PrimaryCommands.Add(Menu("\uE8CB","排序",("名称",()=>Sort(p,"name")),("修改日期",()=>Sort(p,"modified")),("类型",()=>Sort(p,"kind")),("大小",()=>Sort(p,"size"))));
        tool.PrimaryCommands.Add(Menu("\uE8A9","视图",("详细信息",()=>SetView(p,"details")),("列表",()=>SetView(p,"list")),("图标网格",()=>SetView(p,"grid")),("小图标",()=>SetIconScale(p,"small")),("中图标",()=>SetIconScale(p,"medium")),("大图标",()=>SetIconScale(p,"large")),("调整详细信息列宽",()=>EditColumnWidths(p)),("显示 / 隐藏隐藏项目",async()=>{p.Hidden=!p.Hidden;RememberDirectoryView(p);await Load(p);}),("切换复选框模式",()=>ToggleCheckboxSelection(p)),("恢复此目录默认视图",()=>ResetDirectoryView(p))));
        if(!IsPicker)
        {
            tool.SecondaryCommands.Add(Command("\uE7C4","撤销",()=>Undo(false)));
            tool.SecondaryCommands.Add(Command("\uE7A6","重做",()=>Undo(true)));
            tool.SecondaryCommands.Add(Command("\uE734","固定 / 移除收藏",()=>Pin(p)));
            tool.SecondaryCommands.Add(Command("\uE8C8","复制完整路径",()=>CopyPath(p)));
            tool.SecondaryCommands.Add(Command("\uE14C","双窗格",ToggleSplit));
            tool.SecondaryCommands.Add(Command("\uE8A7","详细信息窗格",ToggleDetails));
            tool.SecondaryCommands.Add(Command("\uE777","恢复上次选择",()=>RestorePreviousSelection(p)));
            tool.SecondaryCommands.Add(Menu("\uE762","选择",("选择已加载项目",()=>SelectLoaded(p,false)),("反选已加载项目",()=>SelectLoaded(p,true)),("清空选区",()=>ClearSelection(p)),("切换复选框模式",()=>ToggleCheckboxSelection(p))));
        }
        Add(frame,tool,1);
        p.Body = new Grid { RowSpacing=0, Padding=new Thickness(13,5,13,0) };
        p.Body.RowDefinitions.Add(new RowDefinition { Height=GridLength.Auto });
        p.Body.RowDefinitions.Add(new RowDefinition { Height=Star() });
        p.Body.RowDefinitions.Add(new RowDefinition { Height=GridLength.Auto });
        p.Title=Text(Display.Name(p.Path),20,true);p.Title.Margin=new Thickness(3,5,0,4);Add(p.Body,p.Title);
        p.Dock = new StackPanel { Orientation=Orientation.Horizontal,Spacing=4, HorizontalAlignment=HorizontalAlignment.Center, Margin=new Thickness(0,5,0,5), Visibility=Visibility.Collapsed };
        Add(p.Body,p.Dock,2);
        Add(frame,p.Body,2);
        p.Status=Text("正在读取…",11);p.Status.Opacity=.72;
        var status = new Grid { Padding=new Thickness(14,4,14,4),ColumnSpacing=8 };
        status.ColumnDefinitions.Add(new ColumnDefinition{Width=Star()});status.ColumnDefinitions.Add(new ColumnDefinition{Width=GridLength.Auto});
        Add(status,p.Status);
        var statusButtons=new StackPanel {Orientation=Orientation.Horizontal,Spacing=2};
        statusButtons.Children.Add(Btn("\uE8FD","详细信息视图",()=>SetView(p,"details"),true));
        statusButtons.Children.Add(Btn("\uE91D","图标网格视图",()=>SetView(p,"grid"),true));
        if(!IsPicker)statusButtons.Children.Add(Btn("\uE8A7","详细信息窗格",ToggleDetails,true));
        if(Current.Right is not null) statusButtons.Children.Add(Btn("\uE711","关闭此窗格",()=>ClosePane(p),true));
        Add(status,statusButtons,0,1);Add(frame,status,3);
        UpdatePane(p);
        return frame;
    }
    void EditAddress(Pane p)
    {
        if(p.Address is null||p.Crumbs is null)return;p.Address.Text=p.Path is null?"":Display.Path(p.Path);p.Crumbs.Visibility=Visibility.Collapsed;p.Address.Visibility=Visibility.Visible;p.Address.Focus(FocusState.Programmatic);p.Address.SelectAll();
    }
    void EndAddress(Pane p){if(p.Address is not null&&p.Crumbs is not null){p.Address.Visibility=Visibility.Collapsed;p.Crumbs.Visibility=Visibility.Visible;}}
    async Task Navigate(Pane p,string? target,bool resolve=false,bool history=true)
    {
        if(operation&&Environment.GetEnvironmentVariable("FILESTUDIO_BRIDGE_BASELINE")=="stdio"){Notify("文件任务正在执行","请等待当前任务完成后切换目录。");return;}
        await Safe(async()=>
        {
            string? selected=null;
            if(target is not null&&resolve){var r=await Call("resolve",new{input=target,@base=p.Path});target=r.GetProperty("directory").GetString();selected=r.GetProperty("selected").ValueKind==JsonValueKind.String?r.GetProperty("selected").GetString():null;}
            if(target is null&&IsPicker)return;
            if(!string.Equals(p.Path,target,StringComparison.Ordinal))
            {
                CaptureScroll(p);RememberDirectoryView(p);
                await p.SelectionCapture;
                if(p.Path is not null){p.SavedSelection[p.Path]=p.Selection.ToArray();if(p.SavedSelection.Count>64)p.SavedSelection.Remove(p.SavedSelection.Keys.First());}
                if(history){p.Back.Add(p.Path);if(p.Back.Count>64)p.Back.RemoveAt(0);p.Forward.Clear();}
                p.Path=target;p.PreviousSelectionKey=null;p.ExplicitSelection=null;p.PendingSessionSelection=null;p.Selection=!IdentitySelection&&target is not null&&p.SavedSelection.TryGetValue(target,out var saved)?saved.ToList():[];
                p.Listing=null;p.Filter="";RestoreDirectoryView(p);if(p.Search is not null)p.Search.Text="";
            }
            if(selected is not null){p.Selection=[selected];p.ExplicitSelection=[selected];}
            FocusPane(p);await Load(p);RebuildTabs();
        },"无法访问路径");
    }
    async Task GoHistory(Pane p,bool back)
    {
        var from=back?p.Back:p.Forward;var to=back?p.Forward:p.Back;if(from.Count==0||(operation&&Environment.GetEnvironmentVariable("FILESTUDIO_BRIDGE_BASELINE")=="stdio"))return;
        var target=from[^1];from.RemoveAt(from.Count-1);to.Add(p.Path);await Navigate(p,target,false,false);
    }
    Task EnsureLoaded(Pane p)=>p.DeferredRestore?Task.CompletedTask:p.Listing is null&&p.Path is not null?Load(p):Mode==Shape.Finder&&p.FinderColumns is not null?PopulateFinder(p,p.Revision):Task.CompletedTask;
    async Task Load(Pane p)
    {
        CaptureScroll(p);
        var revision=++p.Revision;var path=p.Path;
        p.DeferredRestore=false;p.LoadingMore=false;p.Loading=true;
        if(path is null){p.Listing=null;p.Loading=false;UpdatePane(p);return;}
        if(p.Status is not null)p.Status.Text="正在读取文件夹…";
        try
        {
            await p.SelectionCapture;
            if(revision!=p.Revision)return;
            var listing=await Get<Listing>("list",new{directory=path,sort=p.Sort,descending=p.Descending,filter=p.Filter,hidden=p.Hidden,view=p.ViewId,limit=256});
            if(revision!=p.Revision)return;
            StartupTrace.Mark("listing-received");
            p.NextOffset=listing.Entries.Length;
            p.Listing=listing with {Entries=PickerEntries(listing.Entries)};p.Path=listing.Path;
            if(IdentitySelection){
                if(p.ExplicitSelection is string[] explicitPaths)p.Selection=explicitPaths.ToList();
                else if(p.PendingSessionSelection is {Length:>0} sessionSelection){
                    p.PendingSessionSelection=null;
                    try{
                        var key=Guid.NewGuid().ToString("N");
                        var imported=await Call("selection_import",new{view=p.ViewId,snapshot=listing.Snapshot,selectionKey=key,items=sessionSelection,visibleLimit=listing.Entries.Length});
                        if(revision!=p.Revision)return;
                        p.Selection=imported.GetProperty("paths").EnumerateArray().Select(x=>x.GetString()!).ToList();
                        if(p.Selection.Count>0)p.SelectionKeys[listing.Path]=key;
                        if(imported.GetProperty("missing").GetInt32()>0)Notify("部分上次选区未恢复","仅恢复当前首批可见且身份、元数据一致的对象。");
                    }catch{if(revision!=p.Revision)return;p.Selection.Clear();}
                }
                else if(p.SelectionKeys.TryGetValue(listing.Path,out var key)){
                    try{var restored=await Call("selection_restore",new{view=p.ViewId,snapshot=listing.Snapshot,selectionKey=key});if(revision!=p.Revision)return;p.Selection=restored.GetProperty("paths").EnumerateArray().Select(x=>x.GetString()!).ToList();}
                    catch{if(revision!=p.Revision)return;p.Selection.Clear();p.SelectionKeys.Remove(listing.Path);}
                }else p.Selection.Clear();
            }
            var explicitSelection=p.ExplicitSelection is not null;p.ExplicitSelection=null;p.Loading=false;
            UpdatePane(p);RenderNav();RenderDetails();
            if(explicitSelection)RememberSelection(p);
            StartupTrace.Mark("listing-controls-ready");
            if(Mode==Shape.Finder&&p==Active)await PopulateFinder(p,revision);
            if(Environment.GetEnvironmentVariable("FILESTUDIO_WINUI_READY_FILE") is string ready&&Path.IsPathFullyQualified(ready)&&!File.Exists(ready)){try{File.WriteAllText(ready,DateTimeOffset.UtcNow.ToUnixTimeMilliseconds().ToString());}catch{}}
        }
        catch(Exception e){if(revision!=p.Revision)return;p.Loading=false;p.Listing=null;UpdatePane(p,e.Message);Notify("无法读取文件夹",e.Message,InfoBarSeverity.Error);}
    }
    Entry[] PickerEntries(Entry[] rows)=>picker is null?rows:rows.Where(e=>e.Kind=="directory"||(picker.Mode!="folder"&&e.Kind=="file"&&(picker.Extensions.Length==0||picker.Extensions.Any(ext=>string.Equals(ext,Path.GetExtension(e.Name).TrimStart('.'),StringComparison.OrdinalIgnoreCase))))).ToArray();
    bool HasMore(Pane p)=>p.Listing is {Snapshot:>0} l&&p.NextOffset<l.Total;
    async Task LoadMore(Pane p)
    {
        if(p.Loading||p.LoadingMore||!HasMore(p)||p.Listing is not Listing listing)return;
        var revision=p.Revision;var offset=p.NextOffset;p.LoadingMore=true;
        if(p.MoreButton is not null){p.MoreButton.IsEnabled=false;p.MoreButton.Content="正在加载…";}
        try
        {
            var page=await Get<Listing>("list",new{directory=listing.Path,view=p.ViewId,snapshot=listing.Snapshot,offset,limit=256});
            if(revision!=p.Revision||p.Listing?.Snapshot!=listing.Snapshot)return;
            if(page.Entries.Length==0)throw new IOException("目录快照未返回下一页，请刷新。");
            p.NextOffset=offset+page.Entries.Length;
            var rows=PickerEntries(page.Entries);
            p.Listing=listing with {Entries=listing.Entries.Concat(rows).ToArray()};
            if(p.List?.ItemsSource is ObservableCollection<Entry> items){foreach(var e in rows)items.Add(e);}
            else UpdatePane(p);
            UpdateStatus(p);
        }
        catch(Exception e){if(revision==p.Revision){Notify("目录快照已失效",e.Message+"。请刷新目录。",InfoBarSeverity.Warning);}}
        finally{if(revision==p.Revision){p.LoadingMore=false;UpdateMore(p);}}
    }
    void UpdateMore(Pane p)
    {
        if(p.MoreButton is null)return;
        p.MoreButton.Visibility=HasMore(p)?Visibility.Visible:Visibility.Collapsed;
        p.MoreButton.IsEnabled=!p.LoadingMore;
        p.MoreButton.Content=p.LoadingMore?"正在加载…":$"加载更多 · 已读取 {p.NextOffset:N0} / {p.Listing?.Total??0:N0}";
    }
    Task Sort(Pane p,string sort){p.Descending=p.Sort==sort&&!p.Descending;p.Sort=sort;RememberDirectoryView(p);return Load(p);}
    Task SetView(Pane p,string view){p.View=view;RememberDirectoryView(p);UpdatePane(p);return Mode==Shape.Finder?PopulateFinder(p,p.Revision):Task.CompletedTask;}
    readonly Dictionary<string,DataTemplate> itemTemplates=new();
    DataTemplate ItemTemplate(string view,string scale="medium",int[]? widths=null)
    {
        widths=NormalizeWidths(widths);
        var key=view=="grid"?view+":"+scale:view=="details"?view+":"+string.Join(",",widths):view;
        if(itemTemplates.TryGetValue(key,out var cached))return cached;
        var name = "<StackPanel Orientation='Horizontal' Spacing='9' VerticalAlignment='Center'><FontIcon FontFamily='Segoe Fluent Icons' Glyph='{Binding Glyph}' Foreground='{Binding IconBrush}' FontSize='20'/><TextBlock Text='{Binding Name}' TextTrimming='CharacterEllipsis' VerticalAlignment='Center'/></StackPanel>";
        var (width,height,glyph)=GridMetrics(scale);
        var content = view=="grid" ? $"<StackPanel Width='{width-12}' Height='{height-12}' Spacing='7' HorizontalAlignment='Center' VerticalAlignment='Center'><FontIcon FontFamily='Segoe Fluent Icons' Glyph='{{Binding Glyph}}' Foreground='{{Binding IconBrush}}' FontSize='{glyph}'/><TextBlock Text='{{Binding Name}}' TextWrapping='Wrap' MaxLines='2' TextAlignment='Center' TextTrimming='CharacterEllipsis'/></StackPanel>" : view=="details" ? $"<Grid ColumnSpacing='10' Padding='3,0'><Grid.ColumnDefinitions><ColumnDefinition Width='*'/><ColumnDefinition Width='{widths[0]}'/><ColumnDefinition Width='{widths[1]}'/><ColumnDefinition Width='{widths[2]}'/></Grid.ColumnDefinitions>"+name+"<TextBlock Grid.Column='1' Text='{Binding DateText}' FontSize='12' Opacity='.72' TextTrimming='CharacterEllipsis' VerticalAlignment='Center'/><TextBlock Grid.Column='2' Text='{Binding TypeText}' FontSize='12' Opacity='.72' TextTrimming='CharacterEllipsis' VerticalAlignment='Center'/><TextBlock Grid.Column='3' Text='{Binding SizeText}' FontSize='12' Opacity='.72' TextTrimming='CharacterEllipsis' TextAlignment='Right' VerticalAlignment='Center'/></Grid>" : name;
        var template=(DataTemplate)XamlReader.Load("<DataTemplate xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation'>"+content+"</DataTemplate>");
        if(itemTemplates.Count>=24)itemTemplates.Clear();itemTemplates[key]=template;return template;
    }
    ListView MakeList(Entry[] entries,string view,ListViewSelectionMode selection=ListViewSelectionMode.Extended,string scale="medium",int[]? widths=null)
    {
        var list=new ListView {ItemsSource=entries,ItemTemplate=ItemTemplate(view,scale,widths),SelectionMode=selection,IsItemClickEnabled=false,HorizontalContentAlignment=HorizontalAlignment.Stretch};
        list.ContainerContentChanging+=(_,e)=>{if(e.Item is Entry item&&e.ItemContainer is FrameworkElement container){AutomationProperties.SetName(container,item.Name);AutomationProperties.SetHelpText(container,$"{item.TypeText}，{item.SizeText}，{item.DateText}");}};
        var style=new Style(typeof(ListViewItem));style.Setters.Add(new Setter(Control.HorizontalContentAlignmentProperty,HorizontalAlignment.Stretch));style.Setters.Add(new Setter(FrameworkElement.MinHeightProperty,prefs.Density=="compact"?28d:prefs.Density=="comfortable"?44d:35d));style.Setters.Add(new Setter(Control.PaddingProperty,new Thickness(8,2,8,2)));list.ItemContainerStyle=style;
        if(view=="grid"){var (width,height,_)=GridMetrics(scale);list.ItemsPanel=(ItemsPanelTemplate)XamlReader.Load($"<ItemsPanelTemplate xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation'><ItemsWrapGrid Orientation='Horizontal' ItemWidth='{width}' ItemHeight='{height}'/></ItemsPanelTemplate>");}
        ScrollViewer.SetHorizontalScrollMode(list,ScrollMode.Disabled);ScrollViewer.SetHorizontalScrollBarVisibility(list,ScrollBarVisibility.Disabled);
        return list;
    }
    void UpdatePane(Pane p,string? error=null)
    {
        if(p.Body is null||p.Title is null||p.Crumbs is null)return;
        p.Title.Text=Display.Name(p.Path);p.Crumbs.ItemsSource=p.Listing?.Crumbs.Select(Display.Name).ToArray()??[Display.Name(p.Path)];
        foreach(var child in p.Body.Children.OfType<FrameworkElement>().Where(c=>Grid.GetRow(c)==1).ToArray())p.Body.Children.Remove(child);
        p.List=null;p.FinderColumns=null;p.MoreButton=null;
        if(p.Path is null){Add(p.Body,Home(p),1);p.Status!.Text="主页";UpdateDock(p);return;}
        if(p.Listing is null){var msg=new StackPanel{HorizontalAlignment=HorizontalAlignment.Center,VerticalAlignment=VerticalAlignment.Center,Spacing=12};msg.Children.Add(Icon(error is null?"\uE8B7":"\uE783",42));msg.Children.Add(Wrap(error??(p.DeferredRestore?"已保存的网络位置，等待手动连接。":"正在读取文件夹…")));if(p.DeferredRestore)msg.Children.Add(Plain("连接已保存位置",()=>Load(p)));else if(error is not null)msg.Children.Add(Plain("重试",()=>Load(p)));Add(p.Body,msg,1);return;}
        var entries=p.Listing.Entries;
        var columnsMode=Mode==Shape.Finder&&p.View=="details"&&Current.Right is null;
        var view=columnsMode?"list":p.View;
        if(view=="details"&&(Current.Right is not null||detailsVisible))view="list";
        p.List=MakeList(entries,view,picker is not null&&!picker.Multiple?ListViewSelectionMode.Single:!IsPicker&&p.Checkboxes?ListViewSelectionMode.Multiple:ListViewSelectionMode.Extended,p.IconScale,p.ColumnWidths);
        if(!IsPicker&&p.Checkboxes)p.List.IsMultiSelectCheckBoxEnabled=true;
        p.List.ItemsSource=new ObservableCollection<Entry>(entries);
        AutomationProperties.SetName(p.List,"文件列表");
        p.List.SelectionChanged+=(sender,eventArgs)=>{if(changingSelection||p.Loading||!ReferenceEquals(sender,p.List))return;var selected=p.List.SelectedItems.OfType<Entry>().Select(e=>e.Path).ToList();if(p.Selection.Count>0&&!p.Selection.SequenceEqual(selected)){p.PreviousSelection=p.Selection.ToList();if(p.Path is not null)p.PreviousSelectionKey=p.SelectionKeys.GetValueOrDefault(p.Path);}p.Selection=selected;RememberSelection(p);FocusPane(p);UpdateStatus(p);UpdateDock(p);if(Mode==Shape.Finder)_=UpdateFinderPreview(p);if(picker?.Mode=="save"&&p.List.SelectedItem is Entry e&&e.Kind=="file"&&pickerName is not null)pickerName.Text=e.Name;};
        p.List.DoubleTapped+=async(_,_)=>{if(p.List.SelectedItem is Entry e)await OpenEntry(p,e);};
        p.List.KeyDown+=async(_,e)=>{if(e.Key==VirtualKey.Enter&&p.List.SelectedItem is Entry item){e.Handled=true;await OpenEntry(p,item);}};
        if(!IsPicker){p.List.ContextFlyout=Context(p);WireFileDrag(p,p.List);p.List.PreviewKeyDown+=async(_,e)=>{if(e.Key==VirtualKey.Space&&!p.Checkboxes&&!previewOpen&&p.List.SelectedItem is Entry){e.Handled=true;await Safe(()=>QuickLook(p));}};}
        var area=new Grid{RowSpacing=3};area.RowDefinitions.Add(new RowDefinition{Height=GridLength.Auto});area.RowDefinitions.Add(new RowDefinition{Height=Star()});area.RowDefinitions.Add(new RowDefinition{Height=GridLength.Auto});
        if(view=="details")
        {
            var header=new Grid{Padding=new Thickness(11,2,18,5),ColumnSpacing=10};
            header.ColumnDefinitions.Add(new ColumnDefinition{Width=Star()});foreach(var width in p.ColumnWidths)header.ColumnDefinitions.Add(Col(width));
            foreach(var (label,key,index) in new[]{("名称","name",0),("修改日期","modified",1),("类型","kind",2),("大小","size",3)})
            {var b=Plain(label+(p.Sort==key?(p.Descending?" ↓":" ↑"):""),()=>Sort(p,key));Transparent(b);b.FontSize=12;b.HorizontalAlignment=HorizontalAlignment.Stretch;b.HorizontalContentAlignment=index==3?HorizontalAlignment.Right:HorizontalAlignment.Left;Add(header,b,0,index);}
            WireColumnResize(p,header);Add(area,header);
        }
        Add(area,p.List,1);
        p.MoreButton=Plain("加载更多",()=>LoadMore(p));p.MoreButton.HorizontalAlignment=HorizontalAlignment.Right;p.MoreButton.FontSize=12;p.MoreButton.Padding=new Thickness(10,3,10,3);Add(area,p.MoreButton,2);UpdateMore(p);
        p.List.ContainerContentChanging+=(_,e)=>{if(!e.InRecycleQueue&&HasMore(p)&&!p.LoadingMore&&p.Listing is Listing l&&e.ItemIndex>=Math.Max(0,l.Entries.Length-12)&&l.Entries.Length>0)DispatcherQueue.TryEnqueue(async()=>await LoadMore(p));};
        if(columnsMode)
        {
            var cols=new Grid{ColumnSpacing=1};cols.ColumnDefinitions.Add(new ColumnDefinition{Width=Star(.8)});cols.ColumnDefinitions.Add(new ColumnDefinition{Width=Star(1.1)});cols.ColumnDefinitions.Add(new ColumnDefinition{Width=Star(1)});
            p.FinderColumns=cols;Add(cols,Text("上一级"),0,0);Add(cols,area,0,1);Add(cols,Text("选择项目查看内容"),0,2);Add(p.Body,cols,1);
        }
        else Add(p.Body,area,1);
        SelectPaths(p,p.Selection.ToArray());UpdateStatus(p);UpdateDock(p);WireScroll(p,p.List);
    }
    Grid Home(Pane p)
    {
        var layout=new Grid();var stack=new StackPanel{Spacing=12,Padding=new Thickness(5,4,5,20)};
        stack.Children.Add(Text("常用位置",15,true));
        var quick=new Grid{ColumnSpacing=9,RowSpacing=8};for(int i=0;i<3;i++)quick.ColumnDefinitions.Add(new ColumnDefinition{Width=Star()});
        int count=0;
        foreach(var l in bootstrap?.Locations??[])
        {
            if(count%3==0)quick.RowDefinitions.Add(new RowDefinition{Height=GridLength.Auto});
            var b=Btn("\uE8B7",Display.Location(l.Label),()=>Navigate(p,l.Path));b.HorizontalAlignment=HorizontalAlignment.Stretch;b.HorizontalContentAlignment=HorizontalAlignment.Left;b.Padding=new Thickness(15,14,10,14);ToolTipService.SetToolTip(b,Display.Path(l.Path));Add(quick,b,count/3,count%3);count++;
        }
        stack.Children.Add(quick);
        if(prefs.Favorites.Count>0){stack.Children.Add(Text("收藏夹",15,true));foreach(var f in prefs.Favorites){var b=Btn("\uE734",Display.Name(f),()=>Navigate(p,f));b.HorizontalAlignment=HorizontalAlignment.Stretch;b.HorizontalContentAlignment=HorizontalAlignment.Left;stack.Children.Add(b);}}
        stack.Children.Add(Text("设备和驱动器",15,true));
        foreach(var v in bootstrap?.Volumes??[])
        {
            var row=new Grid{ColumnSpacing=12};row.ColumnDefinitions.Add(Col(40));row.ColumnDefinitions.Add(new ColumnDefinition{Width=Star()});Add(row,Icon("\uEDA2",29));
            var info=new StackPanel{Spacing=6};info.Children.Add(Text("本地磁盘 ("+Display.Name(v.Root)+")",14,true));
            if(v.Total is>0&&v.Free.HasValue){info.Children.Add(new ProgressBar{Value=100d*(v.Total.Value-v.Free.Value)/v.Total.Value,Maximum=100});info.Children.Add(Text(Display.Size(v.Free.Value)+" 可用，共 "+Display.Size(v.Total.Value),12));}
            Add(row,info,0,1);var button=new Button{Content=row,HorizontalAlignment=HorizontalAlignment.Stretch,HorizontalContentAlignment=HorizontalAlignment.Stretch,Padding=new Thickness(12)};button.Click+=async(_,_)=>await Navigate(p,v.Root);stack.Children.Add(button);
        }
        Add(layout,new ScrollViewer{Content=stack,VerticalScrollBarVisibility=ScrollBarVisibility.Auto});return layout;
    }
    void SelectPaths(Pane p,IEnumerable<string> paths)
    {
        var wanted=new HashSet<string>(paths.Select(Display.Path),IdentitySelection?StringComparer.Ordinal:StringComparer.OrdinalIgnoreCase);
        if(p.List is null)return;changingSelection=true;
        if(p.List.SelectionMode==ListViewSelectionMode.Single)p.List.SelectedItem=p.List.Items.OfType<Entry>().FirstOrDefault(item=>wanted.Contains(Display.Path(item.Path)));
        else{p.List.SelectedItems.Clear();foreach(var item in p.List.Items.OfType<Entry>())if(wanted.Contains(Display.Path(item.Path)))p.List.SelectedItems.Add(item);}
        changingSelection=false;p.Selection=p.List.SelectedItems.OfType<Entry>().Select(e=>e.Path).ToList();
    }
    void UpdateStatus(Pane p)
    {
        if(p.Status is null||p.Listing is null)return;
        p.Status.Text=(HasMore(p)?$"已加载 {p.NextOffset:N0} / {p.Listing.Total:N0} 项":$"{p.Listing.Entries.Length:N0} 项")+(p.Selection.Count>0?$"    已选择 {p.Selection.Count:N0} 项":"")+(p.Listing.Omitted>0?$"    {p.Listing.Omitted} 项读取失败":"")+(p.Listing.Truncated?"    已达扫描预算":"");
        if(p.Listing.Omitted>0)ToolTipService.SetToolTip(p.Status,string.Join("\n",p.Listing.Omissions));
    }
    void UpdateDock(Pane p)
    {
        if(p.Dock is null)return;p.Dock.Children.Clear();p.Dock.Visibility=Mode==Shape.Studio&&!IsPicker&&p.Selection.Count>0?Visibility.Visible:Visibility.Collapsed;
        if(p.Dock.Visibility==Visibility.Collapsed)return;
        p.Dock.Children.Add(Text($"{p.Selection.Count} 项",12));
        if(p.Selection.Count==1){p.Dock.Children.Add(Btn("\uE8E5","打开",()=>OpenSelected(p)));p.Dock.Children.Add(Btn("\uE8A7","快速预览（空格）",()=>QuickLook(p),true));}
        p.Dock.Children.Add(Btn("\uE8C8","复制",()=>ClipboardWrite(p,false),true));p.Dock.Children.Add(Btn("\uE8C6","剪切",()=>ClipboardWrite(p,true),true));
        if(p.Selection.Count==1)p.Dock.Children.Add(Btn("\uE8AC","重命名",()=>Rename(p),true));
        p.Dock.Children.Add(Btn("\uE74D","移到回收站",()=>Recycle(p),true));p.Dock.Children.Add(Btn("\uE8A7","详细信息",ToggleDetails,true));
    }
    async Task PopulateFinder(Pane p,int revision)
    {
        var cols=p.FinderColumns;if(cols is null||p.Listing is null||p.Listing.Parent is null)return;
        try
        {
            var parent=await Get<Listing>("list",new{directory=p.Listing.Parent,sort="name",filter="",hidden=p.Hidden,view="preview-parent",cache=false,limit=256});
            if(p.Revision!=revision||p.FinderColumns!=cols)return;
            var list=MakeList(parent.Entries,"list",ListViewSelectionMode.Single);list.SelectedItem=parent.Entries.FirstOrDefault(e=>Display.Path(e.Path).Equals(Display.Path(p.Path!),StringComparison.OrdinalIgnoreCase));list.DoubleTapped+=async(_,_)=>{if(list.SelectedItem is Entry e)await OpenEntry(p,e);};
            var stack=new Grid{RowSpacing=6};stack.RowDefinitions.Add(new RowDefinition{Height=GridLength.Auto});stack.RowDefinitions.Add(new RowDefinition{Height=Star()});Add(stack,Btn("\uE74A",Display.Name(parent.Path),()=>Navigate(p,parent.Path)));Add(stack,list,1);ReplaceColumn(cols,0,stack);
            await UpdateFinderPreview(p);
        }catch(Exception e){if(p.FinderColumns==cols)ReplaceColumn(cols,0,Wrap(e.Message));}
    }
    static void ReplaceColumn(Grid cols,int index,FrameworkElement content){foreach(var old in cols.Children.OfType<FrameworkElement>().Where(c=>Grid.GetColumn(c)==index).ToArray())cols.Children.Remove(old);Add(cols,content,0,index);}
    async Task UpdateFinderPreview(Pane p)
    {
        var cols=p.FinderColumns;var chosen=p.List?.SelectedItem as Entry;if(cols is null)return;
        if(chosen is null){ReplaceColumn(cols,2,Wrap("选择文件夹以浏览内容，或查看文件信息。"));return;}
        if(chosen.Kind!="directory"){var s=new StackPanel{Spacing=10,Padding=new Thickness(13),Children={Icon(chosen.Glyph,48),Wrap(chosen.Name,15),Text(chosen.TypeText),Text(chosen.SizeText),Text(chosen.DateText)}};ReplaceColumn(cols,2,s);return;}
        try
        {
            var child=await Get<Listing>("list",new{directory=chosen.Path,sort="name",hidden=p.Hidden,filter="",view="preview-child",cache=false,limit=256});
            if(p.FinderColumns!=cols||(p.List?.SelectedItem as Entry)?.Path!=chosen.Path)return;
            var list=MakeList(child.Entries,"list",ListViewSelectionMode.Single);list.DoubleTapped+=async(_,_)=>{if(list.SelectedItem is Entry entry)await OpenEntry(p,entry);};
            var box=new Grid{RowSpacing=6};box.RowDefinitions.Add(new RowDefinition{Height=GridLength.Auto});box.RowDefinitions.Add(new RowDefinition{Height=Star()});Add(box,Btn("\uE8B7",chosen.Name,()=>Navigate(p,chosen.Path)));Add(box,list,1);ReplaceColumn(cols,2,box);
        }catch(Exception e){if(p.FinderColumns==cols&&(p.List?.SelectedItem as Entry)?.Path==chosen.Path)ReplaceColumn(cols,2,Wrap(e.Message));}
    }
    Task ToggleSplit()
    {
        if(IsPicker||tabStates.Count==0)return Task.CompletedTask;
        if(Current.Right is null){Current.Right=new Pane(Active.Path);RestoreDirectoryView(Current.Right);RenderPanes();_=EnsureLoaded(Current.Right);}else{Current.Right=null;Current.RightActive=false;RenderPanes();}return Task.CompletedTask;
    }
    Task ClosePane(Pane p){if(Current.Right is null)return Task.CompletedTask;if(p==Current.Left)Current.Left=Current.Right;Current.Right=null;Current.RightActive=false;RenderPanes();return Task.CompletedTask;}
    Task ToggleDetails(){detailsVisible=!detailsVisible;LayoutBody();RenderPanes();return Task.CompletedTask;}
    void RenderDetails()
    {
        detailPanel.Children.Clear();if(!detailsVisible||tabStates.Count==0)return;
        var head=new Grid();head.ColumnDefinitions.Add(new ColumnDefinition{Width=Star()});head.ColumnDefinitions.Add(new ColumnDefinition{Width=GridLength.Auto});Add(head,Text("详细信息",14,true));Add(head,Btn("\uE711","关闭详情",ToggleDetails,true),0,1);detailPanel.Children.Add(head);
        if(Active.List?.SelectedItem is not Entry item||Active.Selection.Count!=1){detailPanel.Children.Add(Wrap(Active.Selection.Count>1?$"已选择 {Active.Selection.Count} 项":"选择一个文件以查看详细信息。"));return;}
        detailPanel.Children.Add(Icon(item.Glyph,56));detailPanel.Children.Add(Wrap(item.Name,16));detailPanel.Children.Add(Text(item.TypeText));detailPanel.Children.Add(Line());
        foreach(var (name,value) in new[]{("大小",item.SizeText),("修改日期",item.DateText),("完整路径",Display.Path(item.Path)),("属性",item.Readonly?"只读":item.Hidden?"隐藏":"普通")}){detailPanel.Children.Add(Text(name,11));detailPanel.Children.Add(Wrap(value));}
        detailPanel.Children.Add(Btn("\uE8E5","打开",()=>OpenEntry(Active,item)));detailPanel.Children.Add(Btn("\uE8C8","复制路径",()=>CopyPath(Active)));
    }
    async Task OpenEntry(Pane p,Entry e){if(e.Kind=="directory")await Navigate(p,e.Path);else if(IsPicker){if(picker?.Mode=="save"&&pickerName is not null)pickerName.Text=e.Name;else await ChoosePicker();}else await Safe(async()=>{await Call("open",new{path=e.Path});},"无法打开");}
    Task OpenSelected(Pane p)=>p.List?.SelectedItem is Entry e?OpenEntry(p,e):Task.CompletedTask;
    string[] Selected(Pane p){var paths=p.List?.SelectedItems.OfType<Entry>().Select(e=>e.Path).ToArray()??[];if(paths.Length==0)throw new IOException("请先选择文件或文件夹");return paths;}
    MenuFlyout Context(Pane p)
    {
        var menu=new MenuFlyout();
        void add(string label,string glyph,Func<Task> click){var item=new MenuFlyoutItem{Text=label,Icon=Icon(glyph)};item.Click+=async(_,_)=>await click();menu.Items.Add(item);}
        add("打开","\uE8E5",()=>OpenSelected(p));add("快速预览（空格）","\uE8A7",()=>QuickLook(p));add("复制","\uE8C8",()=>ClipboardWrite(p,false));add("剪切","\uE8C6",()=>ClipboardWrite(p,true));add("重命名","\uE8AC",()=>Rename(p));add("复制完整路径","\uE8C8",()=>CopyPath(p));add("移到回收站","\uE74D",()=>Recycle(p));
        if(Current.Right is not null){menu.Items.Add(new MenuFlyoutSeparator());add("复制到另一窗格","\uE8C8",()=>TransferSelected(p,false));add("移动到另一窗格","\uE8C6",()=>TransferSelected(p,true));}
        foreach(var plugin in plugins.Where(x=>x.Enabled&&x.Id is "official.shelf" or "official.batch"))add(plugin.Name,pluginGlyphs[plugin.Id],()=>OpenPlugin(plugin));
        return menu;
    }
    ContentDialog Dialog(string title,object content,string primary="确认",string close="取消")=>new(){Title=title,Content=content,PrimaryButtonText=primary,CloseButtonText=close,DefaultButton=ContentDialogButton.Primary,XamlRoot=root.XamlRoot};
    async Task<string?> NameDialog(string title,string initial)
    {
        var input=new TextBox{Header="名称",Text=initial,MinWidth=280};var d=Dialog(title,input);
        d.Opened+=(_,_)=>{input.Focus(FocusState.Programmatic);input.SelectAll();};
        return await d.ShowAsync()==ContentDialogResult.Primary?input.Text:null;
    }
    async Task<bool> Confirm(string title,string text,string primary="确认")=>await Dialog(title,Wrap(text),primary).ShowAsync()==ContentDialogResult.Primary;
    async Task Create(Pane p,bool folder)
    {
        if(p.Path is null)return;
        var directory=p.Path;var name=await NameDialog(folder?"新建文件夹":"新建空文件",folder?"新建文件夹":"新建文件.txt");if(name is null)return;
        await Run("新建",async()=>{var rows=await Get<Operation[]>("mutate",new{action=folder?"mkdir":"touch",directory,name});await Changed(rows,p);});
    }
    async Task Rename(Pane p)=>await Safe(async()=>
    {
        if(IsPicker||operation)return;var selected=Selected(p);if(selected.Length!=1)throw new IOException("请选择一个对象");
        var selectionKey=await CheckedSelectionKey(p);var token=await Get<long>("prepare",new{paths=selected,selectionKey});var name=await NameDialog("重命名",Display.Name(selected[0]));if(name is null)return;
        await Run("重命名",async()=>{var rows=await Get<Operation[]>("mutate",new{action="rename",paths=selected,token,name});await Changed(rows,p);});
    });
    async Task Recycle(Pane p)=>await Safe(async()=>
    {
        if(IsPicker||operation)return;var selected=Selected(p);var selectionKey=await CheckedSelectionKey(p);var token=await Get<long>("prepare",new{paths=selected,selectionKey});
        if(!await Confirm("移到回收站？",$"将 {selected.Length} 个对象移到系统回收站。\n"+string.Join("\n",selected.Take(6).Select(Display.Name)),"移到回收站"))return;
        await Run("移到回收站",async()=>{var rows=await Get<Operation[]>("mutate",new{action="recycle",paths=selected,token});await Changed(rows,p);});
    });
    async Task ClipboardWrite(Pane p,bool cut)=>await Safe(async()=>{if(IsPicker||operation)return;var paths=Selected(p);var selectionKey=await CheckedSelectionKey(p);await Call("clipboard_write",new{paths,cut,hwnd,selectionKey});Notify(cut?"已剪切到剪贴板":"已复制到剪贴板",$"{paths.Length} 项，打开目标文件夹后粘贴。");});
    async Task CopyPath(Pane p)=>await Safe(async()=>{var paths=p.Selection.Count>0?p.Selection.ToArray():p.Path is not null?[p.Path]:[];await Call("clipboard_text",new{hwnd,text=string.Join("\r\n",paths.Select(Display.Path))});Notify("已复制路径");});
    async Task Paste(Pane p)=>await Safe(async()=>{if(IsPicker||p.Path is null)return;var clipboard=await Get<ClipboardData>("clipboard_read",new{hwnd});await Transfer(p,clipboard.Paths,clipboard.Cut,clipboard.Sequence);});
    async Task TransferSelected(Pane p,bool cut)=>await Safe(async()=>{var other=p==Current.Left?Current.Right:Current.Left;if(other?.Path is null)throw new IOException("另一窗格没有目标目录");await Transfer(other,Selected(p),cut,null,true,await CheckedSelectionKey(p));});
    async Task<bool> Transfer(Pane target,string[] paths,bool cut,uint? sequence,bool allowQueue=true,string? selectionKey=null)
    {
        var canQueue=allowQueue&&Environment.GetEnvironmentVariable("FILESTUDIO_BRIDGE_BASELINE")!="stdio"&&!(cut&&sequence.HasValue);
        if((operation&&!canQueue)||target.Path is null)return false;var directory=target.Path;var policy="skip";
        Preview preview=await Get<Preview>("transfer_prepare",new{paths,directory,cut,sequence,collision=policy,selectionKey});
        var collisions=preview.Items.Count(x=>x.Existing);
        if(collisions>0)
        {
            var option=new ComboBox{Header=$"有 {collisions} 项名称冲突",ItemsSource=new[]{"跳过同名对象","保留两者（自动生成名称）"},SelectedIndex=0,HorizontalAlignment=HorizontalAlignment.Stretch};
            if(await Dialog("处理名称冲突",option,"继续预检").ShowAsync()!=ContentDialogResult.Primary)return false;
            if(option.SelectedIndex==1){policy="keepBoth";preview=await Get<Preview>("transfer_prepare",new{paths,directory,cut,sequence,collision=policy,selectionKey});}
        }
        if(preview.Items.All(x=>x.Skipped)){Notify("没有可以执行的对象");return false;}
        var summary=string.Join("\n",preview.Items.Take(10).Select(x=>Display.Name(x.Source)+" → "+Display.Name(x.Destination)+(x.Skipped?"（跳过）":"")));
        var confirm=Dialog(cut?"确认移动":"确认复制",Wrap($"目标：{Display.Path(directory)}\n共 {preview.Items.Length} 项\n\n{summary}"),operation?"加入队列":cut?"移动":"复制");
        if(canQueue&&!operation)confirm.SecondaryButtonText="加入队列";
        var queuedOnly=operation;
        var decision=await confirm.ShowAsync();
        if(decision==ContentDialogResult.Secondary||(queuedOnly&&decision==ContentDialogResult.Primary)){
            if(!canQueue)return false;
            await Call("queue_add",new{token=preview.Token});
            await RefreshTaskCenter();
            Notify("已加入传输队列","可在任务与历史中开始、暂停、取消或移除任务。");
            return false;
        }
        if(decision!=ContentDialogResult.Primary||operation)return false;
        bool completed=false;
        await Run(cut?"移动":"复制",async()=>
        {
            var result=await Get<TransferResult>("transfer_execute",new{token=preview.Token});
            completed=result.Records.Any(x=>x.Success);
            await Changed(result.Records,target,result.Skipped,result.Unstarted,result.StoppedReason);
            if(cut&&sequence.HasValue&&result.Records.Length==preview.Items.Length&&result.Records.All(x=>x.Success)&&result.Skipped==0&&result.Unstarted==0)await Call("clipboard_clear",new{hwnd,sequence});
        });
        return completed;
    }
    async Task Undo(bool redo)
    {
        if(IsPicker||operation)return;if(!await Confirm(redo?"重做上一项操作？":"撤销上一项操作？","仅处理当前会话内仍能验证身份的对象。"))return;
        await Run(redo?"重做":"撤销",async()=>await Changed(await Get<Operation[]>("mutate",new{action=redo?"redo":"undo"}),Active));
    }
    async Task Changed(Operation[] rows,Pane p,int skipped=0,int unstarted=0,string? reason=null)
    {
        var ok=rows.Count(r=>r.Success);var bad=rows.Length-ok;var detail=string.Join("；",new[]{bad>0?$"{bad} 项失败：{rows.First(r=>!r.Success).Error}":"",skipped>0?$"{skipped} 项跳过":"",unstarted>0?$"{unstarted} 项未执行":"",reason??"",rows.FirstOrDefault(r=>r.Warning is not null)?.Warning??""}.Where(v=>v.Length>0));
        p.Selection=rows.Where(r=>r.Success&&r.Target is not null&&p.Path is not null&&string.Equals(Path.GetDirectoryName(Display.Path(r.Target))?.TrimEnd('\\'),Display.Path(p.Path).TrimEnd('\\'),StringComparison.OrdinalIgnoreCase)).Select(r=>r.Target!).ToList();p.ExplicitSelection=p.Selection.ToArray();
        Notify($"{ok} 项完成",detail,bad+skipped+unstarted>0||detail.Length>0?InfoBarSeverity.Warning:InfoBarSeverity.Success);
        await Load(Current.Left);if(Current.Right is not null)await Load(Current.Right);
    }
    Task Pin(Pane p){if(p.Path is null)return Task.CompletedTask;var existing=prefs.Favorites.FindIndex(x=>Display.Path(x).Equals(Display.Path(p.Path),StringComparison.OrdinalIgnoreCase));if(existing>=0)prefs.Favorites.RemoveAt(existing);else if(prefs.Favorites.Count<128)prefs.Favorites.Add(p.Path);SavePrefs();RenderNav();return Task.CompletedTask;}
    async Task ShowHistory()=>await Safe(async()=>
    {
        if(Environment.GetEnvironmentVariable("FILESTUDIO_BRIDGE_BASELINE")!="stdio"){
            await ShowTaskCenter();return;
        }
        var rows=Bridge.Decode<Operation[]>(await (bridge??throw new IOException("核心未连接")).Call("history"));
        var list=new ListView{ItemsSource=rows.Select(r=>$"{(r.Success?"✓":"!")}  {actionNames.GetValueOrDefault(r.Action,r.Action)}    {Display.Path(r.Source)}"+(r.Target is null?"":"  →  "+Display.Path(r.Target))+(r.Error is null?"":"  ·  "+r.Error)).ToArray(),SelectionMode=ListViewSelectionMode.None,MaxHeight=440,MinWidth=460};
        var recovery=await (bridge??throw new IOException("核心未连接")).Call("recovery");
        var pending=recovery.GetProperty("pending").EnumerateArray().Select(x=>x.GetString()??"").ToArray();
        var panel=new StackPanel{Spacing=8,Children={Text("操作记录",16,true),rows.Length==0?Wrap("暂无操作记录。"):list,Text($"待检查的恢复记录 · {recovery.GetProperty("count").GetInt32()}",14,true),Wrap("未完成的操作只供检查，不会自动重复或删除任何文件。"),new ListView{ItemsSource=pending,MaxHeight=180}}};
        var d=Dialog("任务与历史",new ScrollViewer{Content=panel,MaxHeight=510},"","关闭");Wide(d,850);await d.ShowAsync();
    });
    async Task ShowPalette()
    {
        if(IsPicker||tabStates.Count==0)return;
        var input=new TextBox{PlaceholderText="输入名称、路径或命令（>）",MinWidth=420};var list=new ListView{SelectionMode=ListViewSelectionMode.Single,Height=290};
        var actions=new List<(string Label,Func<Task> Run)>();
        var commands=new (string,Func<Task>)[]{("新建文件夹",()=>Create(Active,true)),("复制",()=>ClipboardWrite(Active,false)),("粘贴",()=>Paste(Active)),("重命名",()=>Rename(Active)),("移到回收站",()=>Recycle(Active)),("双窗格",ToggleSplit),("任务与历史",ShowHistory),("设置",ShowSettings),("刷新",()=>Load(Active)),("插件管理",ShowPlugins)};
        void update(){var q=input.Text.Trim();actions.Clear();if(!q.StartsWith(">")){foreach(var l in bootstrap?.Locations??[])if(Display.Location(l.Label).Contains(q,StringComparison.OrdinalIgnoreCase)||l.Path.Contains(q,StringComparison.OrdinalIgnoreCase))actions.Add(("位置 · "+Display.Location(l.Label),()=>Navigate(Active,l.Path)));if(q.Length>0)foreach(var e in Active.Listing?.Entries.Where(e=>e.Name.Contains(q,StringComparison.OrdinalIgnoreCase)).Take(16)??[])actions.Add(("当前目录 · "+e.Name,()=>OpenEntry(Active,e)));}foreach(var (label,run) in commands)if(label.Contains(q.TrimStart('>').Trim(),StringComparison.OrdinalIgnoreCase))actions.Add(("命令 · "+label,run));foreach(var p in plugins.Where(p=>p.Enabled&&p.Name.Contains(q.TrimStart('>').Trim(),StringComparison.OrdinalIgnoreCase)))actions.Add(("工具 · "+p.Name,()=>OpenPlugin(p)));list.ItemsSource=actions.Select(a=>a.Label).ToArray();if(actions.Count>0)list.SelectedIndex=0;}
        update();input.TextChanged+=(_,_)=>update();var content=new StackPanel{Spacing=8,Children={input,list,Text("文件匹配仅限当前目录，未启动全盘索引。",11)}};var d=Dialog("搜索文件、位置或操作",content,"打开");bool accepted=false;d.Opened+=(_,_)=>input.Focus(FocusState.Programmatic);list.DoubleTapped+=(_,_)=>{accepted=true;d.Hide();};input.KeyDown+=(_,e)=>{if(e.Key==VirtualKey.Enter){e.Handled=true;accepted=true;d.Hide();}};
        var result=await d.ShowAsync();if(result==ContentDialogResult.Primary||accepted){if(Path.IsPathFullyQualified(input.Text)){await Navigate(Active,input.Text,true);return;}if(list.SelectedIndex>=0&&list.SelectedIndex<actions.Count)await actions[list.SelectedIndex].Run();}
    }
    void BuildPickerFooter()
    {
        var footer=new Grid{ColumnSpacing=10,Padding=new Thickness(12,8,12,4)};footer.ColumnDefinitions.Add(new ColumnDefinition{Width=Star()});footer.ColumnDefinitions.Add(new ColumnDefinition{Width=GridLength.Auto});footer.ColumnDefinitions.Add(new ColumnDefinition{Width=GridLength.Auto});footer.ColumnDefinitions.Add(new ColumnDefinition{Width=GridLength.Auto});
        if(picker?.Mode=="save"){pickerName=new TextBox{Header="文件名",Text=picker.DefaultName};AutomationProperties.SetName(pickerName,"文件名");Add(footer,pickerName);}else Add(footer,Text(picker?.Extensions.Length>0?"文件类型："+string.Join(", ",picker.Extensions.Select(x=>"*."+x)):"请选择所需文件或位置。",13));
        Add(footer,Plain("使用系统选择器",ChooseSystemPicker),0,1);var ok=Plain(picker?.Mode=="save"?"保存":picker?.Mode=="open"?"打开":"选择",ChoosePicker);SetAccent(ok);Add(footer,ok,0,2);Add(footer,Plain("取消",async()=>{closing=true;Environment.ExitCode=1;if(bridge is not null)await bridge.DisposeAsync();Close();}),0,3);Add(root,footer,3);
    }
    async Task ChoosePicker()=>await Safe(async()=>
    {
        if(picker is null||Active.Path is null)return;
        await CommitPicker(Active.Path,Active.Selection.ToArray(),pickerName?.Text??"");
    },"选择失败");
    async Task CommitPicker(string directory,string[] paths,string name)
    {
        var value=await Call("picker_prepare",new{directory,paths,name});
        if(value.GetProperty("existing").GetBoolean()&&!await Confirm("目标文件已存在","此选择器只返回路径，不会写入或覆盖现有文件。确认使用该路径？","使用此路径"))return;
        await Call("picker_commit",new{token=value.GetProperty("token").GetInt64()});Environment.ExitCode=0;closing=true;if(bridge is not null)await bridge.DisposeAsync();Close();
    }
    void AddShortcuts()
    {
        void key(VirtualKey k,VirtualKeyModifiers modifiers,Func<Task> action,bool editing=false)
        {var a=new KeyboardAccelerator{Key=k,Modifiers=modifiers};a.Invoked+=async(_,e)=>{if(!initialized||tabStates.Count==0||onboardingOpen||previewOpen)return;if(!editing&&FocusManager.GetFocusedElement(root.XamlRoot) is TextBox)return;e.Handled=true;await Safe(action);};root.KeyboardAccelerators.Add(a);}
        key(VirtualKey.L,VirtualKeyModifiers.Control,()=>{EditAddress(Active);return Task.CompletedTask;},true);
        key(VirtualKey.F,VirtualKeyModifiers.Control,()=>{Active.Search?.Focus(FocusState.Programmatic);return Task.CompletedTask;},true);
        key(VirtualKey.Left,VirtualKeyModifiers.Menu,()=>GoHistory(Active,true));key(VirtualKey.Right,VirtualKeyModifiers.Menu,()=>GoHistory(Active,false));key(VirtualKey.Up,VirtualKeyModifiers.Menu,()=>Navigate(Active,Active.Listing?.Parent));key(VirtualKey.F5,VirtualKeyModifiers.None,()=>Load(Active));
        if(IsPicker)return;
        key(VirtualKey.A,VirtualKeyModifiers.Control,()=>SelectLoaded(Active,false));key(VirtualKey.I,VirtualKeyModifiers.Control,()=>SelectLoaded(Active,true));key(VirtualKey.A,VirtualKeyModifiers.Control|VirtualKeyModifiers.Shift,()=>ClearSelection(Active));
        key(VirtualKey.K,VirtualKeyModifiers.Control,ShowPalette,true);key(VirtualKey.T,VirtualKeyModifiers.Control,()=>{AddTab(Active.Path);return Task.CompletedTask;});key(VirtualKey.T,VirtualKeyModifiers.Control|VirtualKeyModifiers.Shift,()=>{RestoreTab();return Task.CompletedTask;});key(VirtualKey.W,VirtualKeyModifiers.Control,()=>{CloseTab(activeIndex);return Task.CompletedTask;});key(VirtualKey.F2,VirtualKeyModifiers.None,()=>Rename(Active));key(VirtualKey.Delete,VirtualKeyModifiers.None,()=>Recycle(Active));key(VirtualKey.C,VirtualKeyModifiers.Control,()=>ClipboardWrite(Active,false));key(VirtualKey.X,VirtualKeyModifiers.Control,()=>ClipboardWrite(Active,true));key(VirtualKey.V,VirtualKeyModifiers.Control,()=>Paste(Active));key(VirtualKey.Z,VirtualKeyModifiers.Control,()=>Undo(false));key(VirtualKey.Y,VirtualKeyModifiers.Control,()=>Undo(true));key(VirtualKey.N,VirtualKeyModifiers.Control|VirtualKeyModifiers.Shift,()=>Create(Active,true));
    }
}
