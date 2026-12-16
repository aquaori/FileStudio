using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Automation;

namespace FileStudio.WinUI;

public sealed partial class MainWindow
{
    // Preferences are presentation-only. They must not re-authorize a selection
    // or a file operation after restart. Keep case-sensitive directory keys.
    static string ViewKey(string path)=>Display.Path(path).TrimEnd('\\','/');
    static (int Width,int Height,int Glyph) GridMetrics(string scale)=>scale switch
    {
        "small"=>(96,84,24), "large"=>(164,146,64), _=>(128,108,40)
    };

    void RestoreDirectoryView(Pane p)
    {
        p.View="details";p.Sort="name";p.Descending=false;p.Hidden=false;p.IconScale="medium";p.Checkboxes=false;p.ColumnWidths=NormalizeWidths(null);p.ScrollAnchor=null;p.ScrollIndex=0;p.RestoringScroll=false;
        if(IsPicker||p.Path is null)return;
        if(prefs.DirectoryViews?.TryGetValue(ViewKey(p.Path),out var v)!=true||v is null)return;
        p.View=v.View is "details" or "list" or "grid"?v.View:"details";
        p.Sort=v.Sort is "name" or "modified" or "kind" or "size"?v.Sort:"name";
        p.Descending=v.Descending;p.Hidden=v.Hidden;
        p.IconScale=v.IconScale is "small" or "medium" or "large"?v.IconScale:"medium";
        p.Checkboxes=v.Checkboxes;
        p.ColumnWidths=NormalizeWidths(v.ColumnWidths);
        p.ScrollAnchor=v.ScrollAnchor is {Length:<=65536}?v.ScrollAnchor:null;p.ScrollIndex=Math.Clamp(v.ScrollIndex,0,4095);
    }
    void RememberDirectoryView(Pane p)
    {
        if(IsPicker||prefs.PrivateBrowsing||p.Path is null||p.Listing is null)return;
        prefs.DirectoryViews??=new(StringComparer.Ordinal);
        prefs.DirectoryViews[ViewKey(p.Path)]=new(p.View,p.Sort,p.Descending,p.Hidden,p.IconScale,DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(),p.Checkboxes,p.ColumnWidths.ToArray(),p.ScrollAnchor,p.ScrollIndex);
        foreach(var key in prefs.DirectoryViews.OrderByDescending(x=>x.Value?.Updated??0).Skip(128).Select(x=>x.Key).ToArray())prefs.DirectoryViews.Remove(key);
        SavePrefs();
    }
    Task SetIconScale(Pane p,string scale)
    {
        p.IconScale=scale;return SetView(p,"grid");
    }
    static readonly int[] minColumns=[90,60,60];
    static readonly int[] maxColumns=[260,160,140];
    static readonly string[] columnNames=["修改日期","类型","大小"];
    static int[] NormalizeWidths(int[]? values)=>values is {Length:3}?values.Select((v,i)=>Math.Clamp(v,minColumns[i],maxColumns[i])).ToArray():[150,94,83];
    async Task EditColumnWidths(Pane p)
    {
        if(p.Listing is null)return;
        var fields=p.ColumnWidths.Select((w,i)=>new NumberBox{Header=columnNames[i]+"（逻辑像素）",Value=w,Minimum=minColumns[i],Maximum=maxColumns[i],SmallChange=10,LargeChange=30,SpinButtonPlacementMode=NumberBoxSpinButtonPlacementMode.Compact,HorizontalAlignment=HorizontalAlignment.Stretch}).ToArray();
        var panel=new StackPanel{Spacing=9,Children={Wrap("名称列自动填充剩余空间；其余列宽独立保存到当前目录。")}};
        foreach(var field in fields)panel.Children.Add(field);
        if(await Dialog("调整详细信息列宽",panel,"应用","取消").ShowAsync()!=ContentDialogResult.Primary)return;
        if(fields.Any(f=>!double.IsFinite(f.Value)))return;
        CaptureScroll(p);p.ColumnWidths=NormalizeWidths(fields.Select(f=>(int)Math.Round(f.Value)).ToArray());RememberDirectoryView(p);UpdatePane(p);
    }
    void WireColumnResize(Pane p,Grid header)
    {
        for(var index=0;index<3;index++){
            var i=index;
            var thumb=new Thumb{Width=8,HorizontalAlignment=HorizontalAlignment.Left,VerticalAlignment=VerticalAlignment.Stretch,Margin=new Thickness(-5,0,0,0),Background=Brush(128,128,128,35)};
            AutomationProperties.SetName(thumb,"调整"+columnNames[i]+"列宽");ToolTipService.SetToolTip(thumb,"拖动调整"+columnNames[i]+"列宽");
            double width=p.ColumnWidths[i];
            thumb.DragStarted+=(_,_)=>{width=p.ColumnWidths[i];};
            thumb.DragDelta+=(_,e)=>{width=Math.Clamp(width-e.HorizontalChange,minColumns[i],maxColumns[i]);p.ColumnWidths[i]=(int)Math.Round(width);header.ColumnDefinitions[i+1].Width=new GridLength(p.ColumnWidths[i]);};
            thumb.DragCompleted+=(_,_)=>{CaptureScroll(p);if(p.List is not null)p.List.ItemTemplate=ItemTemplate("details",p.IconScale,p.ColumnWidths);RememberDirectoryView(p);};
            Add(header,thumb,0,i+1);
        }
    }
    static T? VisualChild<T>(DependencyObject? root) where T:DependencyObject
    {
        if(root is null)return null;
        if(root is T found)return found;
        for(var i=0;i<VisualTreeHelper.GetChildrenCount(root);i++)if(VisualChild<T>(VisualTreeHelper.GetChild(root,i)) is T child)return child;
        return null;
    }
    void CaptureScroll(Pane p)
    {
        if(IsPicker||prefs.PrivateBrowsing||p.Loading||p.RestoringScroll||p.Listing is null||p.List is not ListView list||p.Filter.Length!=0)return;
        var index=list.ItemsPanelRoot switch{ItemsStackPanel stack=>stack.FirstVisibleIndex,ItemsWrapGrid grid=>grid.FirstVisibleIndex,_=>-1};
        if(index>=0&&index<list.Items.Count&&list.Items[index] is Entry entry){
            p.ScrollAnchor=entry.Path;p.ScrollIndex=Math.Min(index,4095);
        }
    }
    void WireScroll(Pane p,ListView list)
    {
        if(IsPicker||prefs.PrivateBrowsing)return;
        var revision=p.Revision;
        var wired=false;
        async void Attach()
        {
            if(wired||!ReferenceEquals(p.List,list)||p.Revision!=revision)return;wired=true;
            if(VisualChild<ScrollViewer>(list) is ScrollViewer viewer){
                var timer=DispatcherQueue.CreateTimer();timer.IsRepeating=false;timer.Interval=TimeSpan.FromMilliseconds(500);
                timer.Tick+=(_,_)=>{if(ReferenceEquals(p.List,list)&&p.Revision==revision&&!p.RestoringScroll){CaptureScroll(p);RememberDirectoryView(p);}};
                viewer.ViewChanged+=(_,e)=>{if(!e.IsIntermediate&&!p.RestoringScroll){timer.Stop();timer.Start();}};
                list.Unloaded+=(_,_)=>timer.Stop();
            }
            var anchor=p.ScrollAnchor;
            if(anchor is null||p.Filter.Length!=0)return;
            p.RestoringScroll=true;
            try{
                // First render remains a 256-item page. Restore a bounded
                // prefix later, with no filesystem mutation or selection.
                var stop=Math.Min(4096,Math.Max(256,p.ScrollIndex+512));
                Entry? Find()=>list.Items.OfType<Entry>().FirstOrDefault(e=>string.Equals(e.Path,anchor,StringComparison.Ordinal));
                var attempts=0;
                while(Find() is null&&p.NextOffset<stop&&HasMore(p)&&ReferenceEquals(p.List,list)&&p.Revision==revision&&attempts++<120){
                    if(p.LoadingMore)await Task.Delay(35);else await LoadMore(p);
                }
                if(ReferenceEquals(p.List,list)&&p.Revision==revision&&Find() is Entry item)list.ScrollIntoView(item,ScrollIntoViewAlignment.Leading);
            }catch{/* Stale anchors never authorize operations. */}
            finally{if(ReferenceEquals(p.List,list))p.RestoringScroll=false;}
        }
        list.Loaded+=(_,_)=>Attach();
        if(list.IsLoaded)DispatcherQueue.TryEnqueue(Attach);
    }
    async Task ResetDirectoryView(Pane p)
    {
        if(!IsPicker&&p.Path is not null){prefs.DirectoryViews?.Remove(ViewKey(p.Path));SavePrefs();}
        RestoreDirectoryView(p);
        p.List=null;
        await Load(p);
    }
}
