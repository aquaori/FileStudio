using Microsoft.UI.Xaml;
namespace FileStudio.WinUI;

public partial class App : Application
{
    private MainWindow? window;
    public App() { StartupTrace.Mark("app-constructor");InitializeComponent();StartupTrace.Mark("app-resources-ready"); UnhandledException += (_, e) => { try { File.AppendAllText(Path.Combine(Path.GetTempPath(), "FileStudio.WinUI-errors.log"), e.Exception + Environment.NewLine); } catch { } }; }
    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        StartupTrace.Mark("launch");
        window = new MainWindow(Environment.GetCommandLineArgs().Skip(1).ToArray());
        window.Activate();
        StartupTrace.Mark("window-activated");
    }
}
