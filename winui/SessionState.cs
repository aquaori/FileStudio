namespace FileStudio.WinUI;

internal sealed record SavedSelectionItem(string Path,string Fingerprint);
internal sealed record SavedPane(string? Path,string Filter,string?[]? Back,string?[]? Forward,SavedSelectionItem[]? Selection=null);
internal sealed record SavedTab(SavedPane Left,SavedPane? Right,bool RightActive);
internal sealed record SavedSession(SavedTab[] Tabs,int Active);

public sealed partial class MainWindow
{
    static bool SafeLocation(string? path)=>path is null||path.Length<=32768&&!path.Contains('\0')&&Path.IsPathFullyQualified(path);
    static bool NetworkLocation(string? path)=>path is not null&&Display.Path(path).StartsWith(@"\\",StringComparison.Ordinal);
    void RestoreStartup()
    {
        var explicitPath=picker?.Initial??InitialPath();
        if(!IsPicker&&explicitPath is null&&prefs.Onboarded&&!prefs.PrivateBrowsing&&prefs.Startup=="session"&&prefs.Session?.Tabs is {Length:>0} saved)
        {
            Pane Restore(SavedPane state)
            {
                var p=new Pane(SafeLocation(state.Path)?state.Path:null);
                RestoreDirectoryView(p);
                p.Filter=state.Filter is {Length:<=4096}?state.Filter:"";
                p.Back=(state.Back??[]).Where(SafeLocation).TakeLast(64).ToList();
                p.Forward=(state.Forward??[]).Where(SafeLocation).TakeLast(64).ToList();
                p.DeferredRestore=NetworkLocation(p.Path);
                p.PendingSessionSelection=state.Selection is {Length:<=1024}?state.Selection:null;
                return p;
            }
            foreach(var tab in saved.Take(64))
            {
                if(tab?.Left is null)continue;
                var t=new TabState(null){Left=Restore(tab.Left),Right=tab.Right is null?null:Restore(tab.Right),RightActive=tab.Right is not null&&tab.RightActive};
                tabStates.Add(t);
            }
            if(tabStates.Count>0){activeIndex=Math.Clamp(prefs.Session.Active,0,tabStates.Count-1);return;}
        }
        var path=explicitPath;
        if(!IsPicker&&path is null&&prefs.Onboarded&&prefs.Startup=="directory"&&!string.IsNullOrEmpty(prefs.StartupDirectory)&&SafeLocation(prefs.StartupDirectory))path=prefs.StartupDirectory;
        var initial=new TabState(path);
        RestoreDirectoryView(initial.Left);
        initial.Left.DeferredRestore=!IsPicker&&explicitPath is null&&NetworkLocation(path);
        tabStates.Add(initial);activeIndex=0;
    }
    async Task SaveSession()
    {
        if(!IsPicker&&!prefs.PrivateBrowsing&&tabStates.Count>0){CaptureScroll(Current.Left);RememberDirectoryView(Current.Left);if(Current.Right is Pane right){CaptureScroll(right);RememberDirectoryView(right);}}
        if(IsPicker||!prefs.Onboarded||prefs.PrivateBrowsing||prefs.Startup!="session"||tabStates.Count==0)return;
        var budget=4096;
        async Task<SavedPane> Capture(Pane p){
            SavedSelectionItem[]? selected=null;
            if(IdentitySelection&&p.Path is not null&&budget>0){
                try{
                    await p.SelectionCapture;
                    if(p.Selection.Count>0&&p.Selection.Count<=budget&&p.SelectionKeys.TryGetValue(p.Path,out var key)){
                        var live=p.Selection.ToHashSet(StringComparer.Ordinal);
                        selected=(await Get<SavedSelectionItem[]>("selection_export",new{selectionKey=key})).Where(x=>live.Contains(x.Path)).Take(budget).ToArray();
                    }else if(p.Listing is null&&p.PendingSessionSelection is {Length:>0} pending)selected=pending.Take(budget).ToArray();
                    budget-=selected?.Length??0;
                }catch{/* An expired selection is not persisted. */}
            }
            return new(p.Path,p.Filter.Length<=4096?p.Filter:"",p.Back.TakeLast(64).ToArray(),p.Forward.TakeLast(64).ToArray(),selected);
        }
        var saved=new List<SavedTab>();
        foreach(var t in tabStates.Take(64))saved.Add(new(await Capture(t.Left),t.Right is null?null:await Capture(t.Right),t.RightActive));
        prefs.Session=new(saved.ToArray(),activeIndex);
        SavePrefs();
    }
}
