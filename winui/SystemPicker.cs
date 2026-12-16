using Microsoft.Windows.Storage.Pickers;
using Microsoft.UI.Xaml.Controls;

namespace FileStudio.WinUI;

public sealed partial class MainWindow
{
    bool systemPickerOpen;
    // Use the App SDK path-based picker (not the old StorageFile save API).
    // The ordinary Rust request/commit contract remains the sole publisher.
    async Task ChooseSystemPicker()=>await Safe(async()=>{
        if(picker is null||systemPickerOpen||closing)return;
        systemPickerOpen=true;
        try{
            var mode=picker.Mode;
            var start=Display.Path(Active.Path??picker.Initial);
            if(mode=="path"){
                var choice=new ComboBox{Header="系统选择器类型",ItemsSource=new[]{"文件","文件夹"},SelectedIndex=0};
                var dialog=Dialog("选择路径",choice,"继续","取消");
                if(await dialog.ShowAsync()!=ContentDialogResult.Primary)return;
                mode=choice.SelectedIndex==1?"folder":"open";
            }
            if(mode=="save"){
                var native=new FileSavePicker(AppWindow.Id){SuggestedStartFolder=start,SuggestedFileName=pickerName?.Text??picker.DefaultName};
                foreach(var ext in picker.Extensions)native.FileTypeChoices.Add(ext.ToUpperInvariant()+" 文件",new List<string>{"."+ext});
                if(picker.Extensions.Length==0)native.FileTypeChoices.Add("所有文件",new List<string>{".*"});
                var result=await native.PickSaveFileAsync();
                if(result is not null&&!closing)await CommitPicker(Path.GetDirectoryName(result.Path)??throw new IOException("没有可用的保存目录"),[],Path.GetFileName(result.Path));
            }else if(mode=="folder"){
                var native=new FolderPicker(AppWindow.Id){SuggestedStartFolder=start};
                var result=await native.PickSingleFolderAsync();
                if(result is not null&&!closing)await CommitPicker(start,[result.Path],"");
            }else{
                var native=new FileOpenPicker(AppWindow.Id){SuggestedStartFolder=start};
                if(picker.Extensions.Length==0||picker.Mode=="path")native.FileTypeFilter.Add("*");
                else foreach(var ext in picker.Extensions)native.FileTypeFilter.Add("."+ext);
                var files=picker.Multiple?(await native.PickMultipleFilesAsync()).Select(x=>x.Path).ToArray():await native.PickSingleFileAsync() is { } file?new[]{file.Path}:Array.Empty<string>();
                if(files.Length>0&&!closing)await CommitPicker(start,files,"");
            }
        }finally{systemPickerOpen=false;}
    },"系统选择器失败");
}
