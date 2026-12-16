using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.ApplicationModel.DataTransfer;
using Windows.Storage;
using Windows.Storage.Streams;
using Windows.Graphics.Imaging;
using Windows.System;
using System.Text;
using System.Runtime.InteropServices;
using FileAttributes = System.IO.FileAttributes;
using UnicodeEncoding = System.Text.UnicodeEncoding;

namespace FileStudio.WinUI;

public sealed partial class MainWindow
{
    bool dragSessionActive;
    [DllImport("user32.dll")] static extern int GetSystemMetricsForDpi(int index,uint dpi);
    // Copy-only shell interchange: never report Move to a foreign drag source.
    // All writes initiated by a drop go through the same Rust preflight and confirmation as Paste.
    void WireFileDrag(Pane pane,ListView list)
    {
        void Trace(string message){if(Environment.GetEnvironmentVariable("FILESTUDIO_WINUI_DRAG_TRACE") is string file&&Path.IsPathFullyQualified(file)){try{File.AppendAllText(file,DateTimeOffset.Now.ToString("O")+" "+message+Environment.NewLine);}catch{}}}
        list.AllowDrop=true;
        // Start a platform drag from the actual XAML pointer gesture. A
        // separate native OLE STA cannot reliably own this XAML input stream.
        Entry? start=null;
        Windows.Foundation.Point origin=default;
        uint pointerId=0;
        Entry[]? payload=null;
        void Reset(){start=null;pointerId=0;}
        list.AddHandler(UIElement.PointerPressedEvent,new PointerEventHandler((_,e)=>{
            if(operation||closing||dragSessionActive||e.Pointer.PointerDeviceType!=Microsoft.UI.Input.PointerDeviceType.Mouse)return;
            var point=e.GetCurrentPoint(list);
            if(!point.Properties.IsLeftButtonPressed)return;
            var node=e.OriginalSource as DependencyObject;
            while(node is not null&&node is not ListViewItem)node=Microsoft.UI.Xaml.Media.VisualTreeHelper.GetParent(node);
            start=(node as ListViewItem)?.Content as Entry;
            origin=point.Position;pointerId=point.PointerId;
            Trace(start is null?"press without item":"press on item");
        }),true);
        list.AddHandler(UIElement.PointerReleasedEvent,new PointerEventHandler((_,_)=>Reset()),true);
        list.AddHandler(UIElement.PointerCanceledEvent,new PointerEventHandler((_,_)=>Reset()),true);
        list.Unloaded+=(_,_)=>Reset();
        list.DragStarting+=async(_,e)=>{
            // Every source operation is explicitly copy-only; neither the
            // app nor its drag completion handler removes source files.
            e.AllowedOperations=DataPackageOperation.Copy;
            e.Data.RequestedOperation=DataPackageOperation.Copy;
            if(operation||closing||payload is null){e.Cancel=true;return;}
            var deferral=e.GetDeferral();
            try{
                var items=new List<IStorageItem>();
                foreach(var entry in payload){
                    var path=Display.Path(entry.Path);
                    if(!Path.IsPathFullyQualified(path))throw new IOException("拖出项目没有可用的文件路径");
                    var attrs=File.GetAttributes(path);
                    if((attrs&(FileAttributes.ReparsePoint|FileAttributes.Offline))!=0||
                       ((uint)attrs&(0x40000|0x400000))!=0)throw new IOException("不拖出重解析点或离线占位");
                    items.Add(entry.Kind=="directory"?(IStorageItem)await StorageFolder.GetFolderFromPathAsync(path):await StorageFile.GetFileFromPathAsync(path));
                }
                e.Data.SetStorageItems(items,true);
                Trace("XAML storage payload ready count="+items.Count);
            }catch(Exception ex){e.Cancel=true;Trace("XAML payload error "+ex.Message);if(!closing)Notify("拖出失败",ex.Message,InfoBarSeverity.Error);}
            finally{deferral.Complete();}
        };
        list.AddHandler(UIElement.PointerMovedEvent,new PointerEventHandler(async(_,e)=>{
            if(start is null||operation||closing||dragSessionActive)return;
            var point=e.GetCurrentPoint(list);
            if(point.PointerId!=pointerId||!point.Properties.IsLeftButtonPressed){Reset();return;}
            var dpi=Math.Max(96u,GetDpiForWindow((nint)hwnd));
            var scale=list.XamlRoot?.RasterizationScale??1;
            if(Math.Abs(point.Position.X-origin.X)*scale<Math.Max(4,GetSystemMetricsForDpi(68,dpi))&&
               Math.Abs(point.Position.Y-origin.Y)*scale<Math.Max(4,GetSystemMetricsForDpi(69,dpi)))return;
            var source=start;Reset();
            var entries=list.SelectedItems.Contains(source)?list.SelectedItems.OfType<Entry>().ToArray():new[]{source};
            if(entries.Length==0||entries.Length>1000||entries.Any(x=>x.Kind is not ("file" or "directory")))return;
            payload=entries;dragSessionActive=true;e.Handled=true;
            try{
                Trace("XAML StartDragAsync");
                var effect=await list.StartDragAsync(point);
                Trace("XAML completed effect="+effect);
                if(effect==DataPackageOperation.Copy&&!closing)Notify("已将文件交给目标窗口","复制操作由目标应用处理。");
            }catch(Exception ex){Trace("XAML drag error "+ex.Message);if(!closing)Notify("拖出失败",ex.Message,InfoBarSeverity.Error);}
            finally{dragSessionActive=false;payload=null;Reset();}
        }),true);
        list.DragOver+=(_,e)=>
        {
            e.AcceptedOperation=!operation&&!closing&&pane.Path is not null&&e.AllowedOperations.HasFlag(DataPackageOperation.Copy)&&e.DataView.Contains(StandardDataFormats.StorageItems)?DataPackageOperation.Copy:DataPackageOperation.None;
            e.DragUIOverride.Caption="复制到 "+Display.Name(pane.Path);
            e.Handled=true;
        };
        list.Drop+=async(_,e)=>
        {
            var deferral=e.GetDeferral();e.Handled=true;e.AcceptedOperation=DataPackageOperation.None;
            try
            {
                if(operation||closing||pane.Path is null||!e.AllowedOperations.HasFlag(DataPackageOperation.Copy)||!e.DataView.Contains(StandardDataFormats.StorageItems))return;
                var data=await e.DataView.GetStorageItemsAsync();
                if(data.Count==0||data.Count>1000||data.Any(x=>!Path.IsPathFullyQualified(x.Path)))throw new IOException("只支持最多 1000 个本地可寻址文件或文件夹");
                var paths=data.Select(x=>x.Path).Distinct(StringComparer.OrdinalIgnoreCase).ToArray();
                // Preserve the actual target and normal selection while the dialog is displayed.
                FocusPane(pane);
                if(await Transfer(pane,paths,false,null,false))e.AcceptedOperation=DataPackageOperation.Copy;
            }
            catch(Exception ex){Notify("拖入失败",ex.Message,InfoBarSeverity.Error);}
            finally{deferral.Complete();}
        };
    }
    static readonly HashSet<string> TextPreviewExtensions=new(StringComparer.OrdinalIgnoreCase){".txt",".md",".json",".xml",".csv",".tsv",".log",".ini",".yaml",".yml",".toml",".cs",".rs",".js",".ts",".py",".c",".cpp",".h",".css",".html",".sql",".ps1",".sh"};
    static readonly HashSet<string> ImagePreviewExtensions=new(StringComparer.OrdinalIgnoreCase){".png",".jpg",".jpeg",".bmp",".gif",".webp"};
    static async Task<byte[]> ReadPreviewBytes(string path,int budget,bool allowPrefix)
    {
        var attrs=File.GetAttributes(path);
        if((attrs&(FileAttributes.ReparsePoint|FileAttributes.Offline|FileAttributes.Directory))!=0)throw new IOException("不自动读取重解析点、离线占位或目录");
        await using var file=new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.ReadWrite|FileShare.Delete,4096,FileOptions.Asynchronous|FileOptions.SequentialScan);
        if(!allowPrefix&&file.Length>budget)throw new IOException("超过预览文件大小预算");
        var bytes=new byte[(int)Math.Min(file.Length,budget)];
        int n=0;while(n<bytes.Length){int read=await file.ReadAsync(bytes.AsMemory(n));if(read==0)break;n+=read;}
        return n==bytes.Length?bytes:bytes[..n];
    }
    static string DecodePreviewText(byte[] bytes)
    {
        Encoding encoding=new UTF8Encoding(false,true);int skip=0;
        if(bytes.AsSpan().StartsWith(new byte[]{0xEF,0xBB,0xBF}))skip=3;
        else if(bytes.AsSpan().StartsWith(new byte[]{0xFF,0xFE})){encoding=new UnicodeEncoding(false,true,true);skip=2;}
        else if(bytes.AsSpan().StartsWith(new byte[]{0xFE,0xFF})){encoding=new UnicodeEncoding(true,true,true);skip=2;}
        // A bounded prefix can end halfway through a character; do not silently decode arbitrary binary.
        for(int trim=0;trim<=Math.Min(3,bytes.Length-skip);trim++)
        {
            try{var value=encoding.GetString(bytes,skip,bytes.Length-skip-trim);if(value.IndexOf('\0')>=0)throw new IOException("文件包含二进制内容");return value;}
            catch(DecoderFallbackException){if(trim==Math.Min(3,bytes.Length-skip))throw new IOException("仅支持 UTF-8 或带 BOM 的 UTF-16 文本");}
        }
        return "";
    }
    async Task<FrameworkElement> PreviewContent(Entry entry)
    {
        var path=Display.Path(entry.Path);var ext=Path.GetExtension(path);
        if(entry.Kind=="file"&&TextPreviewExtensions.Contains(ext))
        {
            var bytes=await ReadPreviewBytes(path,128*1024,true);
            var value=DecodePreviewText(bytes);
            var box=new TextBox{Text=value,IsReadOnly=true,AcceptsReturn=true,TextWrapping=TextWrapping.Wrap,FontFamily=new Microsoft.UI.Xaml.Media.FontFamily("Consolas"),Height=330,MinWidth=380};
            AutomationProperties.SetName(box,"文本预览");
            return new StackPanel{Spacing=7,Children={Wrap(bytes.Length==128*1024?"仅显示前 128 KiB。":"只读文本预览。",12),box}};
        }
        if(entry.Kind=="file"&&ImagePreviewExtensions.Contains(ext))
        {
            var bytes=await ReadPreviewBytes(path,16*1024*1024,false);
            using var stream=new InMemoryRandomAccessStream();
            using(var writer=new DataWriter(stream)){writer.WriteBytes(bytes);await writer.StoreAsync();writer.DetachStream();}
            stream.Seek(0);
            var decoder=await BitmapDecoder.CreateAsync(stream);
            if(decoder.PixelWidth==0||decoder.PixelHeight==0||(ulong)decoder.PixelWidth*decoder.PixelHeight>40_000_000)throw new IOException("图像尺寸超出安全预览预算");
            var scale=Math.Min(1.0,1600d/Math.Max(decoder.PixelWidth,decoder.PixelHeight));
            using var bitmap=await decoder.GetSoftwareBitmapAsync(BitmapPixelFormat.Bgra8,BitmapAlphaMode.Premultiplied,new BitmapTransform{ScaledWidth=Math.Max(1u,(uint)(decoder.PixelWidth*scale)),ScaledHeight=Math.Max(1u,(uint)(decoder.PixelHeight*scale))},ExifOrientationMode.RespectExifOrientation,ColorManagementMode.ColorManageToSRgb);
            var source=new SoftwareBitmapSource();await source.SetBitmapAsync(bitmap);
            var image=new Image{Source=source,MaxWidth=640,MaxHeight=390,Stretch=Microsoft.UI.Xaml.Media.Stretch.Uniform};
            AutomationProperties.SetName(image,"图像预览："+entry.Name);
            return new StackPanel{Spacing=7,Children={Wrap($"{decoder.PixelWidth} × {decoder.PixelHeight} · 首帧只读预览",12),image}};
        }
        return new StackPanel{Spacing=10,Children={Icon(entry.Glyph,48),Wrap(entry.Kind=="directory"?"目录仅显示基本信息。":"此文件类型没有内置安全预览，可使用关联应用打开。")}};
    }
    bool previewOpen;
    async Task QuickLook(Pane pane)
    {
        if(IsPicker||operation||previewOpen||pane.List?.SelectedItem is not Entry selected||pane.Listing is null)return;
        var entries=pane.Listing.Entries;int index=Array.FindIndex(entries,x=>x.Path==selected.Path);if(index<0)return;
        previewOpen=true;
        var name=Text(selected.Name,18,true);var metadata=Wrap("",12);
        var body=new ContentControl{HorizontalContentAlignment=HorizontalAlignment.Stretch,MinHeight=100};
        var stack=new StackPanel{Spacing=10,Children={name,metadata,body}};
        var dialog=Dialog("快速预览",stack,"打开关联应用","关闭");Wide(dialog,820);
        int revision=0;bool closed=false;
        async Task Refresh()
        {
            var stamp=++revision;var entry=entries[index];name.Text=entry.Name;metadata.Text=$"{entry.TypeText} · {entry.SizeText} · {entry.DateText}\n{Display.Path(entry.Path)}";body.Content=Text("正在读取预览…");
            try{var content=await PreviewContent(entry);if(!closed&&revision==stamp)body.Content=content;}
            catch(Exception ex){if(!closed&&revision==stamp)body.Content=Wrap("无法预览："+ex.Message);}
        }
        async Task Step(int delta){int next=Math.Clamp(index+delta,0,entries.Length-1);if(next==index)return;index=next;await Refresh();}
        dialog.PreviewKeyDown+=async(_,e)=>{if(e.Key==VirtualKey.Space){e.Handled=true;dialog.Hide();}else if(e.Key==VirtualKey.Left||e.Key==VirtualKey.Right){e.Handled=true;await Step(e.Key==VirtualKey.Left?-1:1);}};
        dialog.Opened+=async(_,_)=>await Refresh();
        dialog.Closed+=(_,_)=>{closed=true;revision++;};
        try
        {
            var result=await dialog.ShowAsync();
            if(pane.List is not null){SelectPaths(pane,new[]{entries[index].Path});RememberSelection(pane);pane.List.Focus(FocusState.Programmatic);UpdateStatus(pane);UpdateDock(pane);}
            if(result==ContentDialogResult.Primary)await OpenEntry(pane,entries[index]);
        }
        finally{closed=true;previewOpen=false;}
    }
}
