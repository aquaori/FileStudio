using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;

namespace FileStudio.WinUI;

public sealed partial class MainWindow
{
    async Task ShowDeveloper(Pane pane,string[] selection)
    {
        if(pane.Path is null)throw new IOException("请先打开一个目录");
        var current=pane.Path;var selected=selection.Length==1?selection[0]:current;
        var capabilities=await Call("developer_capabilities");
        var actions=new List<string>{"复制路径与引用","在当前目录打开 PowerShell","在当前目录打开 CMD"};
        if(capabilities.GetProperty("git").GetBoolean())actions.Insert(0,"Git 状态与分支");
        var action=new ComboBox{Header="工具",ItemsSource=actions,SelectedIndex=0,HorizontalAlignment=HorizontalAlignment.Stretch};
        var ignored=new CheckBox{Content="Git 状态包含忽略项"};
        var content=new StackPanel{Spacing=10,Children={Wrap("当前目录："+Display.Path(current)),action,ignored,Wrap("Git 仅执行有资源限制的本地只读状态查询，不提交、不切换分支、不访问远端。终端由你主动打开。",12)}};
        if(!capabilities.GetProperty("git").GetBoolean())content.Children.Add(Wrap("未检测到受支持的机器级 Git for Windows 安装。路径和终端功能仍可用。"));
        var d=Dialog("开发者工具",content,"继续","取消");Wide(d,680);
        if(await d.ShowAsync()!=ContentDialogResult.Primary)return;
        var choice=actions[action.SelectedIndex];
        if(choice=="复制路径与引用")
        {
            var data=await Call("developer_paths",new{path=selected,@base=current});
            var options=new List<(string Label,string Value)>();
            foreach(var (key,label) in new[]{("path","完整路径"),("name","文件名"),("relative","相对路径"),("uri","文件 URI"),("powershellLiteral","PowerShell 字面参数"),("windowsArgument","Windows argv 参数"),("cmdArgument","CMD 参数")})
                if(data.TryGetProperty(key,out var value)&&value.ValueKind==JsonValueKind.String)options.Add((label,value.GetString()!));
            var list=new ComboBox{Header="复制格式",ItemsSource=options.Select(x=>x.Label).ToArray(),SelectedIndex=0,HorizontalAlignment=HorizontalAlignment.Stretch};
            var preview=new TextBox{Header="实际内容",IsReadOnly=true,Text=options[0].Value,TextWrapping=TextWrapping.Wrap,AcceptsReturn=true};
            list.SelectionChanged+=(_,_)=>preview.Text=options[list.SelectedIndex].Value;
            var copy=Dialog("复制路径",new StackPanel{Spacing=10,Children={list,preview,Wrap("仅复制文本，不执行任何命令。",12)}},"复制","取消");Wide(copy,760);
            if(await copy.ShowAsync()==ContentDialogResult.Primary){await Call("clipboard_text",new{hwnd,text=preview.Text});Notify("已复制路径文本");}
            return;
        }
        if(choice!="Git 状态与分支"){
            var shell=choice.EndsWith("CMD")?"cmd":"powershell";
            if(await Confirm("打开系统终端？","启动 Windows 系统终端，工作目录为 "+Display.Path(current)+"，不执行项目中的命令。","打开"))
            {await Call("developer_terminal",new{path=current,shell,confirmed=true});Notify("已启动系统终端");}
            return;
        }
        JsonElement? result=null;
        await Run("读取 Git 状态",async()=>result=await Call("developer_git_status",new{path=current,includeIgnored=ignored.IsChecked==true,maxResults=500}));
        if(result is null)return;
        var r=result.Value;
        if(!r.GetProperty("repository").GetBoolean()||!r.TryGetProperty("rows",out var changes)){await Dialog("Git 状态",Wrap("当前目录未找到可用 Git 仓库。"),"","关闭").ShowAsync();return;}
        var rows=changes.EnumerateArray().Select(x=>$"{x.GetProperty("xy").GetString()}    {x.GetProperty("path").GetString()}").ToArray();
        var heading=r.GetProperty("branch").ValueKind==JsonValueKind.String?r.GetProperty("branch").GetString()!:"Detached HEAD";
        var report=new StackPanel{Spacing=10,Children={Text(heading,22,true),Wrap(r.TryGetProperty("root",out var repo)?repo.GetString()??"":current),Wrap(r.GetProperty("clean").GetBoolean()?"工作区干净":$"{r.GetProperty("totalRows").GetInt32()} 项状态记录"),new ListView{ItemsSource=rows,Height=Math.Clamp(rows.Length*36+12,90,350)},Wrap("状态只来自本地 Git，不代表远端的实时状态。",12)}};
        if(r.GetProperty("truncated").GetBoolean())report.Children.Add(Wrap("已达到结果上限，列表不完整。"));
        var view=Dialog("Git 状态",new ScrollViewer{Content=report,MaxHeight=500},"","关闭");Wide(view,850);await view.ShowAsync();
    }
}
