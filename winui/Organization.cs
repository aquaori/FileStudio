using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;

namespace FileStudio.WinUI;

public sealed partial class MainWindow
{
    sealed record OrganizationGroup(long Id,string Kind,string Name,string? Color,int Count)
    {
        public string Label => $"{(Kind=="workspace"?"工作空间":Kind=="tag"?"标签":"集合")}  ·  {Name}  ({Count})";
    }
    sealed record OrganizationMember(long Id,string Path,bool Available,Entry? Entry)
    {
        public string Label => $"{(Available?"":"[失效] ")}{Display.Path(Path)}";
    }
    async Task ShowOrganization(Pane pane,string[] selected)
    {
        while(true)
        {
            var groups=await Get<OrganizationGroup[]>("organize_list");
            var list=new ListView{ItemsSource=groups,DisplayMemberPath="Label",SelectionMode=ListViewSelectionMode.Single,Height=230};
            var body=new StackPanel{Spacing=9,Children={
                Wrap("集合与标签保存文件引用；工作空间保存常用目录。原文件不移动、不复制。"),
                Text("我的组织",16,true),list}};
            var d=Dialog("集合与工作空间",body,"打开","关闭");d.SecondaryButtonText="新建";Wide(d,750);
            d.IsPrimaryButtonEnabled=false;list.SelectionChanged+=(_,_)=>d.IsPrimaryButtonEnabled=list.SelectedItem is OrganizationGroup;
            var result=await d.ShowAsync();
            if(result==ContentDialogResult.Secondary)
            {
                var name=new TextBox{Header="名称",PlaceholderText="例如：项目资料"};
                var kind=new ComboBox{Header="类型",ItemsSource=new[]{"静态集合","标签","工作空间"},SelectedIndex=0,HorizontalAlignment=HorizontalAlignment.Stretch};
                var color=new TextBox{Header="标签颜色（可选）",PlaceholderText="#3378C5"};
                var create=Dialog("新建组织",new StackPanel{Spacing=9,Children={name,kind,color}},"新建");
                if(await create.ShowAsync()!=ContentDialogResult.Primary)continue;
                var newId=await Get<long>("organize_create",new{kind=new[]{"collection","tag","workspace"}[kind.SelectedIndex],name=name.Text,color=string.IsNullOrWhiteSpace(color.Text)?null:color.Text});
                Notify("已新建组织",name.Text);
                continue;
            }
            if(result!=ContentDialogResult.Primary||list.SelectedItem is not OrganizationGroup group)return;
            await ShowOrganizationGroup(group,pane,selected);
        }
    }
    async Task ShowOrganizationGroup(OrganizationGroup group,Pane pane,string[] selected)
    {
        while(true)
        {
            var members=await Get<OrganizationMember[]>("organize_members",new{id=group.Id});
            group=group with{Count=members.Length};
            var list=new ListView{ItemsSource=members,DisplayMemberPath="Label",SelectionMode=ListViewSelectionMode.Extended,Height=Math.Clamp(members.Length*40+12,92,250)};
            var action=new ComboBox{Header="操作",HorizontalAlignment=HorizontalAlignment.Stretch,ItemsSource=new[]{"打开 / 定位所选引用","加入当前选区","加入当前目录","移除所选引用","重命名 / 修改颜色","删除该组织"},SelectedIndex=0};
            var content=new StackPanel{Spacing=9,Children={Text(group.Label,16,true),Wrap($"当前有 {members.Length} 项引用，{members.Count(m=>!m.Available)} 项失效。选择引用后可以打开；失效引用不会指向同名新文件。"),list,action}};
            if(group.Kind=="workspace")content.Children.Add(Wrap("打开工作空间可将所选有效目录加入标签页；不会运行命令、自动索引或同步。"));
            var d=Dialog(group.Name,content,"执行","返回");Wide(d,820);
            if(await d.ShowAsync()!=ContentDialogResult.Primary)return;
            var targets=list.SelectedItems.OfType<OrganizationMember>().ToArray();
            switch(action.SelectedIndex)
            {
                case 0:
                    if(targets.Length==0&&group.Kind=="workspace")targets=members;
                    var valid=targets.Where(m=>m.Available&&m.Entry is not null).ToArray();
                    if(valid.Length==0){Notify("没有可打开的引用");break;}
                    if(group.Kind=="workspace")
                    {
                        foreach(var m in valid.Where(m=>m.Entry!.Kind=="directory").Take(32))AddTab(m.Path);
                        return;
                    }
                    await Navigate(pane,valid[0].Path,true);return;
                case 1:
                    if(selected.Length==0){Notify("当前没有选择文件");break;}
                    var added=await Get<int>("organize_add",new{id=group.Id,paths=selected});Notify("已添加引用",$"{added} 项新增");break;
                case 2:
                    if(pane.Path is null){Notify("当前没有物理目录");break;}
                    await Call("organize_add",new{id=group.Id,paths=new[]{pane.Path}});Notify("已添加当前目录");break;
                case 3:
                    if(targets.Length==0)break;
                    if(await Confirm("移除引用？",$"移除 {targets.Length} 项组织引用，不删除原文件。","移除"))await Call("organize_remove",new{id=group.Id,members=targets.Select(m=>m.Id).ToArray()});break;
                case 4:
                    var name=new TextBox{Header="名称",Text=group.Name};
                    var color=new TextBox{Header="颜色（可选）",Text=group.Color??""};
                    if(await Dialog("编辑组织",new StackPanel{Spacing=8,Children={name,color}},"保存").ShowAsync()==ContentDialogResult.Primary)
                    {
                        await Call("organize_rename",new{id=group.Id,name=name.Text,color=string.IsNullOrWhiteSpace(color.Text)?null:color.Text});
                        group=group with{Name=name.Text,Color=color.Text};
                    }
                    break;
                case 5:
                    if(await Confirm("删除组织？","仅删除该集合、标签或工作空间及其中的引用，不删除任何原文件。","删除"))
                    {await Call("organize_delete",new{id=group.Id,confirmed=true});return;}
                    break;
            }
        }
    }
}
