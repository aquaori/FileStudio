using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;

namespace FileStudio.WinUI;

public sealed partial class MainWindow
{
    async Task ShowMedia(Pane pane,string[] paths)
    {
        if(paths.Length>=1&&paths.All(p=>Path.GetExtension(p).Equals(".pdf",StringComparison.OrdinalIgnoreCase))){await ShowPdf(pane,paths);return;}
        if(paths.Length!=1)throw new IOException("请选择一个图片、PDF 或受支持的音视频文件");
        var source=paths[0];
        if(new[]{".wav",".mp4",".m4a"}.Contains(Path.GetExtension(source),StringComparer.OrdinalIgnoreCase)){await ShowAv(pane,source);return;}
        JsonElement? details=null;
        await Run("读取属性",async()=>details=await Call("media_image_inspect",new{path=source}));
        if(details is null)return;
        var info=details.Value;
        string Field(string key)=>info.TryGetProperty(key,out var value)?value.ToString():"未知";
        var panel=new StackPanel{Spacing=10};
        panel.Children.Add(Text(Display.Name(source),17,true));
        panel.Children.Add(Wrap($"原始尺寸：{Field("width")} × {Field("height")}　帧数：{Field("frames")}"));
        var format=new ComboBox{Header="输出格式",ItemsSource=new[]{"PNG","JPEG","BMP","TIFF"},SelectedIndex=0,HorizontalAlignment=HorizontalAlignment.Stretch};
        var rotation=new ComboBox{Header="旋转角度",ItemsSource=new[]{"0°","90°","180°","270°"},SelectedIndex=0,HorizontalAlignment=HorizontalAlignment.Stretch};
        var width=new TextBox{Header="缩放宽度（像素）",Text=Field("orientedWidth")};
        var height=new TextBox{Header="缩放高度（像素）",Text=Field("orientedHeight")};
        var name=new TextBox{Header="输出文件名",Text=Path.GetFileNameWithoutExtension(source)+"-converted.png"};
        var consent=new CheckBox{Content="确认重新编码会移除原始 EXIF / ICC 等元数据；JPEG、BMP 将透明区域填白。"};
        panel.Children.Add(format);panel.Children.Add(width);panel.Children.Add(height);panel.Children.Add(rotation);panel.Children.Add(consent);panel.Children.Add(Wrap("当前仅处理单帧图片，不会静默丢弃动画帧。"));
        panel.Children.Add(name);
        format.SelectionChanged+=(_,_)=>name.Text=Path.GetFileNameWithoutExtension(source)+"-converted."+new[]{"png","jpg","bmp","tiff"}[format.SelectedIndex];
        var d=Dialog("图片转换与调整",new ScrollViewer{Content=panel,MaxHeight=490},"预检","关闭");Wide(d,680);
        if(await d.ShowAsync()!=ContentDialogResult.Primary)return;
        if(pane.Path is null||string.IsNullOrWhiteSpace(name.Text)||Path.GetFileName(name.Text)!=name.Text)throw new IOException("请输入有效的输出文件名");
        if(!uint.TryParse(width.Text,out var w)||w==0)throw new IOException("请输入有效的输出宽度");
        var target=Path.Combine(pane.Path,name.Text);
        var request=new Dictionary<string,object>{{"path",source},{"target",target},{"width",w}};
        if(!uint.TryParse(height.Text,out var h)||h==0)throw new IOException("请输入有效的高度");
        if(consent.IsChecked!=true)throw new IOException("请确认重新编码的兼容性限制");
        request["height"]=h;request["rotation"]=rotation.SelectedIndex*90;request["format"]=new[]{"png","jpeg","bmp","tiff"}[format.SelectedIndex];request["allowMetadataLoss"]=true;request["allowAlphaLoss"]=true;
        JsonElement? planned=null;
        await Run("预检输出",async()=>planned=await Call("media_prepare_image",request));
        if(planned is null)return;
        var plan=planned.Value;var output=plan.GetProperty("output");
        if(!await Confirm("确认生成新文件",$"{output.GetProperty("width")} × {output.GetProperty("height")} · {output.GetProperty("format")}\n{plan.GetProperty("target").GetString()}\n\n原文件保持不变；输出不得覆盖现有文件。","生成"))return;
        await Run("生成文件",async()=>{var result=await Get<TransferResult>("transfer_execute",new{token=plan.GetProperty("token").GetUInt64()});await Changed(result.Records,pane,result.Skipped,result.Unstarted,result.StoppedReason);});
    }
    static uint[] PdfPageSelection(string text,int count)
    {
        if(string.IsNullOrWhiteSpace(text))throw new IOException("请输入页码或页码范围");
        var pages=new List<uint>();var seen=new HashSet<uint>();
        foreach(var part in text.Split(new[]{',','，'},StringSplitOptions.TrimEntries)){
            var range=part.Split('-',StringSplitOptions.TrimEntries);
            if(range.Length is <1 or >2||!uint.TryParse(range[0],out var first)||first==0||first>count)
                throw new IOException("页码超出范围");
            uint last=first;
            if(range.Length==2&&(!uint.TryParse(range[1],out last)||last<first||last>count))throw new IOException("页码范围无效");
            for(uint n=first;n<=last;n++){
                if(!seen.Add(n)||pages.Count>=1000)throw new IOException("页码重复或超过 1000 页");
                pages.Add(n-1);
            }
        }
        return pages.ToArray();
    }
    async Task ShowPdf(Pane pane,string[] paths)
    {
        if(paths.Length>16)throw new IOException("每次最多选择 16 个 PDF");
        var merge=paths.Length>1;
        var ordered=paths.ToList();
        JsonElement? details=null;
        if(!merge){await Run("读取 PDF 属性",async()=>details=await Call("media_pdf_inspect",new{path=paths[0]}));if(details is null)return;}
        int count=merge?0:details!.Value.GetProperty("pages").GetInt32();
        var panel=new StackPanel{Spacing=10};
        var operationBox=new ComboBox{Header="PDF 操作",ItemsSource=merge?new[]{"合并 PDF"}:new[]{"单页导出 PNG","提取页面","旋转页面"},SelectedIndex=0,HorizontalAlignment=HorizontalAlignment.Stretch};
        var name=new TextBox{Header="输出文件名",Text=merge?"合并.pdf":Path.GetFileNameWithoutExtension(paths[0])+"-page.png"};
        var page=new TextBox{Header="页码（从 1 开始）",Text="1"};
        var range=new TextBox{Header="页码范围（例如 1,3-5；按输入顺序提取）",Text="1"};
        var width=new TextBox{Header="输出宽度（像素）",Text="1024"};
        var rotation=new ComboBox{Header="顺时针旋转",ItemsSource=new[]{"90°","180°","270°"},SelectedIndex=0,HorizontalAlignment=HorizontalAlignment.Stretch};
        var consent=new CheckBox{Content="确认新 PDF 不保留原文档级元数据、书签等；检测到签名、加密、交互表单、注释等不支持的内容时拒绝操作。"};
        panel.Children.Add(Text(merge?"合并文件顺序":Display.Name(paths[0]),17,true));
        if(merge){
            var list=new ListView{Height=Math.Clamp(ordered.Count*40,84,180),SelectionMode=ListViewSelectionMode.Single};
            void RefreshOrder(int i){list.ItemsSource=ordered.Select((p,n)=>$"{n+1}. {Display.Name(p)}").ToArray();list.SelectedIndex=i;}
            RefreshOrder(0);
            var controls=new StackPanel{Orientation=Orientation.Horizontal,Spacing=8};
            var up=new Button{Content="上移"};var down=new Button{Content="下移"};
            void Shift(int delta){int i=list.SelectedIndex,j=i+delta;if(i<0||j<0||j>=ordered.Count)return;(ordered[i],ordered[j])=(ordered[j],ordered[i]);RefreshOrder(j);}
            up.Click+=(_,_)=>Shift(-1);down.Click+=(_,_)=>Shift(1);
            controls.Children.Add(up);controls.Children.Add(down);panel.Children.Add(list);panel.Children.Add(controls);
        }else panel.Children.Add(Wrap($"页数：{count}　第一页：{details!.Value.GetProperty("widthDip").GetDouble():0.#} × {details.Value.GetProperty("heightDip").GetDouble():0.#} DIP"));
        if(!merge)panel.Children.Add(operationBox);
        panel.Children.Add(page);panel.Children.Add(width);panel.Children.Add(range);panel.Children.Add(rotation);panel.Children.Add(consent);panel.Children.Add(name);
        panel.Children.Add(Wrap("PDF 结构操作保留页面文本和图形，不栅格化；最多 1000 页、合计输入 128 MiB。仅输出新文件。",12));
        void RefreshMode(){
            int selectedMode=merge?3:operationBox.SelectedIndex;
            page.Visibility=width.Visibility=selectedMode==0?Visibility.Visible:Visibility.Collapsed;
            range.Visibility=selectedMode is 1 or 2?Visibility.Visible:Visibility.Collapsed;
            rotation.Visibility=selectedMode==2?Visibility.Visible:Visibility.Collapsed;
            consent.Visibility=selectedMode==0?Visibility.Collapsed:Visibility.Visible;
            if(!merge)name.Text=Path.GetFileNameWithoutExtension(paths[0])+(selectedMode==0?"-page.png":selectedMode==1?"-extracted.pdf":"-rotated.pdf");
        }
        RefreshMode();operationBox.SelectionChanged+=(_,_)=>RefreshMode();
        // Retain existing single-page dialog name for the native smoke.
        var dialog=Dialog(merge?"PDF 合并":"PDF 页面导出",new ScrollViewer{Content=panel,MaxHeight=490},"预检","关闭");Wide(dialog,680);
        if(await dialog.ShowAsync()!=ContentDialogResult.Primary)return;
        if(pane.Path is null||string.IsNullOrWhiteSpace(name.Text)||Path.GetFileName(name.Text)!=name.Text)throw new IOException("请输入有效的输出文件名");
        var request=new Dictionary<string,object>{{"target",Path.Combine(pane.Path,name.Text)}};
        int mode=merge?3:operationBox.SelectedIndex;
        if(mode==0){
            if(!uint.TryParse(page.Text,out var pg)||pg==0||pg>count||!uint.TryParse(width.Text,out var w)||w==0)throw new IOException("请输入有效页码和宽度");
            request["path"]=paths[0];request["page"]=pg-1;request["width"]=w;
        }else{
            if(consent.IsChecked!=true)throw new IOException("请确认 PDF 结构编辑的兼容性限制");
            request["paths"]=ordered.ToArray();request["action"]=mode==1?"extract":mode==2?"rotate":"merge";request["allowDocumentLoss"]=true;
            if(!merge)request["pages"]=PdfPageSelection(range.Text,count);
            if(mode==2)request["rotation"]=(rotation.SelectedIndex+1)*90;
        }
        JsonElement? planned=null;
        await Run("预检输出",async()=>planned=await Call("media_prepare_pdf",request));
        if(planned is null)return;
        var plan=planned.Value;var output=plan.GetProperty("output");
        var description=mode==0?$"{output.GetProperty("width")} × {output.GetProperty("height")} · PNG":$"{output.GetProperty("pages")} 页 · PDF";
        if(!await Confirm("确认生成新文件",$"{description}\n{plan.GetProperty("target").GetString()}\n\n原文件保持不变；输出不得覆盖现有文件。","生成"))return;
        await Run("生成文件",async()=>{var result=await Get<TransferResult>("transfer_execute",new{token=plan.GetProperty("token").GetUInt64()});await Changed(result.Records,pane,result.Skipped,result.Unstarted,result.StoppedReason);});
    }
    async Task ShowAv(Pane pane,string source)
    {
        var capabilities=await Call("media_av_capabilities");
        if(!capabilities.GetProperty("av").GetBoolean())throw new IOException("音视频组件未安装");
        JsonElement? details=null;
        await Run("读取音视频属性",async()=>details=await Call("media_av_inspect",new{path=source}));
        if(details is null)return;
        var info=details.Value;
        var audio=info.GetProperty("audio").EnumerateArray().ToArray();
        var video=info.GetProperty("video").EnumerateArray().ToArray();
        var extract=video.Length>0;
        var panel=new StackPanel{Spacing=10};
        panel.Children.Add(Text(Display.Name(source),17,true));
        panel.Children.Add(Wrap($"容器：{info.GetProperty("container")} · 时长：{TimeSpan.FromMilliseconds(info.GetProperty("durationMs").GetDouble()):g}"));
        foreach(var track in audio)panel.Children.Add(Wrap($"音频 · {track.GetProperty("codec")} · {track.GetProperty("channels")} 声道 · {track.GetProperty("sampleRate")} Hz"));
        foreach(var track in video)panel.Children.Add(Wrap($"视频 · {track.GetProperty("codec")} · {track.GetProperty("width")} × {track.GetProperty("height")}"));
        var format=new ComboBox{Header="输出音频格式",ItemsSource=new[]{"AAC (.m4a)","PCM (.wav)"},SelectedIndex=0,HorizontalAlignment=HorizontalAlignment.Stretch};
        var name=new TextBox{Header="输出文件名",Text=Path.GetFileNameWithoutExtension(source)+(extract?"-audio.m4a":"-converted.m4a")};
        format.SelectionChanged+=(_,_)=>name.Text=Path.GetFileNameWithoutExtension(source)+(extract?"-audio.":"-converted.")+(format.SelectedIndex==0?"m4a":"wav");
        var consent=new CheckBox{Content=extract?"确认仅导出音轨，视频及容器元数据不会保留。":"确认重新编码可能改变音质、采样率及元数据。"};
        panel.Children.Add(format);panel.Children.Add(name);panel.Children.Add(consent);
        panel.Children.Add(Wrap("使用 Windows Media Foundation；仅支持本地受支持的 PCM WAV、H.264/AAC MP4/M4A 文件。最长 10 分钟，单音轨，最多双声道。输出为新文件。",12));
        var d=Dialog(extract?"提取视频音频":"音频格式转换",new ScrollViewer{Content=panel,MaxHeight=490},"预检","关闭");Wide(d,680);
        if(await d.ShowAsync()!=ContentDialogResult.Primary)return;
        if(consent.IsChecked!=true)throw new IOException("请确认重新编码及元数据限制");
        if(pane.Path is null||string.IsNullOrWhiteSpace(name.Text)||Path.GetFileName(name.Text)!=name.Text)throw new IOException("请输入有效的输出文件名");
        var target=Path.Combine(pane.Path,name.Text);
        JsonElement? planned=null;
        await Run("预检音频输出",async()=>planned=await Call("media_prepare_av",new{path=source,target,operation=extract?"extract":"convert",format=format.SelectedIndex==0?"m4a":"wav",allowReencode=true,allowVideoLoss=extract}));
        if(planned is null)return;
        var plan=planned.Value;
        if(!await Confirm("确认生成音频文件",$"{plan.GetProperty("target")}\n\n原文件不修改，不覆盖现有文件。","生成"))return;
        await Run("生成音频",async()=>{var result=await Get<TransferResult>("transfer_execute",new{token=plan.GetProperty("token").GetUInt64()});await Changed(result.Records,pane,result.Skipped,result.Unstarted,result.StoppedReason);});
    }
}
