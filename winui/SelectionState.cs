using System.Text.Json;

namespace FileStudio.WinUI;

public sealed partial class MainWindow
{
    Task ToggleCheckboxSelection(Pane p)
    {
        if(IsPicker||p.Loading||p.Listing is null)return Task.CompletedTask;
        p.Checkboxes=!p.Checkboxes;RememberDirectoryView(p);UpdatePane(p);
        if(Mode==Shape.Finder)_=PopulateFinder(p,p.Revision);
        return Task.CompletedTask;
    }
    Task SelectLoaded(Pane p,bool invert)
    {
        if(IsPicker||p.Loading||p.List is null)return Task.CompletedTask;
        var old=p.Selection.ToHashSet(StringComparer.Ordinal);
        var paths=p.List.Items.OfType<Entry>().Where(e=>!invert||!old.Contains(e.Path)).Select(e=>e.Path).ToArray();
        if(paths.Length>1024){Notify("选区超出安全操作上限","请选择不超过 1024 个已加载项目。");return Task.CompletedTask;}
        ApplySelectionCommand(p,paths);
        if(HasMore(p))Notify("仅操作已加载项目",$"当前已加载 {p.NextOffset:N0} / {p.Listing!.Total:N0} 项。");
        return Task.CompletedTask;
    }
    Task ClearSelection(Pane p){if(!p.Loading&&p.List is not null)ApplySelectionCommand(p,[]);return Task.CompletedTask;}
    void ApplySelectionCommand(Pane p,string[] paths)
    {
        if(p.Selection.Count>0){p.PreviousSelection=p.Selection.ToList();p.PreviousSelectionKey=p.Path is null?null:p.SelectionKeys.GetValueOrDefault(p.Path);}
        SelectPaths(p,paths);RememberSelection(p);UpdateStatus(p);UpdateDock(p);RenderDetails();
        if(Mode==Shape.Finder)_=UpdateFinderPreview(p);
    }
    bool IdentitySelection=>!IsPicker&&Environment.GetEnvironmentVariable("FILESTUDIO_BRIDGE_BASELINE")!="stdio";
    void RememberSelection(Pane pane)
    {
        if(!IdentitySelection||pane.Path is null||pane.Listing is not Listing listing)return;
        var directory=listing.Path;var paths=pane.Selection.ToArray();var key=Guid.NewGuid().ToString("N");
        if(paths.Length==0||paths.Length>1024){pane.SelectionKeys.Remove(directory);return;}
        pane.SelectionKeys[directory]=key;
        if(pane.SelectionKeys.Count>64)pane.SelectionKeys.Remove(pane.SelectionKeys.Keys.First());
        var previous=pane.SelectionCapture;
        async Task Capture()
        {
            try{
                await previous;
                await Call("selection_capture",new{view=pane.ViewId,snapshot=listing.Snapshot,selectionKey=key,paths});
            }catch{
                if(pane.SelectionKeys.GetValueOrDefault(directory)==key)pane.SelectionKeys.Remove(directory);
            }
        }
        pane.SelectionCapture=Capture();
    }
    async Task<string?> CheckedSelectionKey(Pane pane)
    {
        if(!IdentitySelection)return null;
        await pane.SelectionCapture;
        if(pane.Loading||pane.Path is null||!pane.SelectionKeys.TryGetValue(pane.Path,out var key))throw new IOException("选区身份未通过校验，请刷新后重新选择");
        return key;
    }
    async Task RestorePreviousSelection(Pane pane)
    {
        if(!IdentitySelection){SelectPaths(pane,pane.PreviousSelection);UpdateStatus(pane);return;}
        await Safe(async()=>{
            await pane.SelectionCapture;
            if(pane.Loading||pane.Path is null||pane.Listing is not Listing listing||pane.PreviousSelectionKey is not string key)return;
            var result=await Call("selection_restore",new{view=pane.ViewId,snapshot=listing.Snapshot,selectionKey=key});
            var paths=result.GetProperty("paths").EnumerateArray().Select(x=>x.GetString()!).ToArray();
            var previous=pane.SelectionKeys.GetValueOrDefault(pane.Path);
            SelectPaths(pane,paths);pane.SelectionKeys[pane.Path]=key;pane.PreviousSelectionKey=previous;
            UpdateStatus(pane);UpdateDock(pane);RenderDetails();
            if(result.GetProperty("missing").GetInt32()>0)Notify("部分选区无法恢复","已跳过身份变化或无法唯一识别的文件。");
        },"恢复选区失败");
    }
}
