using System.Collections.Concurrent;
using System.Diagnostics;
using System.Text;
using System.Text.Json;

namespace FileStudio.WinUI;

internal sealed class Bridge : IAsyncDisposable
{
    readonly NativeBridge? native;
    readonly Process process;
    readonly ConcurrentDictionary<long, TaskCompletionSource<JsonElement>> pending = new();
    readonly SemaphoreSlim writeLock = new(1);
    readonly Task reader;
    readonly Task stderr;
    long nextId;
    bool disposed;
    static readonly JsonSerializerOptions Options = new(JsonSerializerDefaults.Web);
    public Bridge(string data)
    {
        // Keep the earlier process transport only as an explicit benchmark baseline.
        if (Environment.GetEnvironmentVariable("FILESTUDIO_BRIDGE_BASELINE") != "stdio")
        {
            native = new NativeBridge(data);
            process = null!;
            reader = stderr = Task.CompletedTask;
            return;
        }
        var exe = Path.Combine(AppContext.BaseDirectory, "file-studio-bridge.exe");
        var psi = new ProcessStartInfo(exe) { UseShellExecute = false, CreateNoWindow = true, RedirectStandardInput = true, RedirectStandardOutput = true, RedirectStandardError = true, StandardInputEncoding = new UTF8Encoding(false), StandardOutputEncoding = Encoding.UTF8, StandardErrorEncoding = Encoding.UTF8 };
        psi.ArgumentList.Add(data);
        process = Process.Start(psi) ?? throw new IOException("无法启动 Rust 核心桥接");
        reader = ReadLoop();
        stderr = process.StandardError.ReadToEndAsync();
    }
    async Task ReadLoop()
    {
        Exception failure = new IOException("Rust 核心桥接已关闭");
        try
        {
            while (await process.StandardOutput.ReadLineAsync().ConfigureAwait(false) is string line)
            {
                using var document = JsonDocument.Parse(line);
                var root = document.RootElement;
                if (!pending.TryRemove(root.GetProperty("id").GetInt64(), out var completion)) continue;
                if (root.GetProperty("ok").GetBoolean()) completion.TrySetResult(root.GetProperty("value").Clone());
                else completion.TrySetException(new IOException(root.GetProperty("error").GetString() ?? "核心操作失败"));
            }
        }
        catch (Exception e) { failure = e; }
        finally { foreach (var item in pending) if (pending.TryRemove(item.Key, out var c)) c.TrySetException(failure); }
    }
    public async Task<JsonElement> Call(string op, object? args = null)
    {
        if (native is not null) return await native.Call(op, args).ConfigureAwait(false);
        if (disposed || process.HasExited) throw new IOException("Rust 核心未运行");
        long id = Interlocked.Increment(ref nextId);
        var completion = new TaskCompletionSource<JsonElement>(TaskCreationOptions.RunContinuationsAsynchronously);
        pending[id] = completion;
        try
        {
            await writeLock.WaitAsync().ConfigureAwait(false);
            try
            {
                var line = JsonSerializer.Serialize(new { id, op, args = args ?? new { } }, Options);
                if (line.Length > 2_000_000) throw new IOException("请求过大");
                await process.StandardInput.WriteLineAsync(line).ConfigureAwait(false);
                await process.StandardInput.FlushAsync().ConfigureAwait(false);
            }
            finally { writeLock.Release(); }
            return await completion.Task.ConfigureAwait(false);
        }
        catch { pending.TryRemove(id, out _); throw; }
    }
    public async ValueTask DisposeAsync()
    {
        if (disposed) return;
        disposed = true;
        if (native is not null) { await native.DisposeAsync(); writeLock.Dispose(); return; }
        // EOF causes the Rust bridge to request cancellation and join its worker.
        // Never kill a process in the middle of a journaled write.
        try { process.StandardInput.Close(); await process.WaitForExitAsync().ConfigureAwait(false); await reader.ConfigureAwait(false); await stderr.ConfigureAwait(false); } catch { }
        process.Dispose(); writeLock.Dispose();
    }
    public static T Decode<T>(JsonElement element) => element.Deserialize<T>(Options) ?? throw new IOException("无效的核心响应");
    public bool SupportsShellDrag=>native is not null;
    public Task<bool> DragCopy(nint hwnd,string[] paths)=>(native??throw new IOException("当前基线不支持此拖放方式")).DragCopy(hwnd,paths);
}

internal sealed record Entry(string Path, string Name, string Kind, long? Size, long? Modified, bool Hidden, bool Readonly)
{
    public string Glyph => Kind == "directory" ? "\uE8B7" : Kind == "link" ? "\uE71B" : System.IO.Path.GetExtension(Name).ToLowerInvariant() switch { ".png" or ".jpg" or ".jpeg" or ".webp" or ".svg" => "\uEB9F", ".pdf" => "\uEA90", ".mp4" or ".mkv" => "\uE714", ".mp3" or ".wav" => "\uE8D6", ".zip" or ".7z" or ".rar" => "\uF012", _ => "\uE8A5" };
    public string TypeText => Kind == "directory" ? "文件夹" : Kind == "link" ? "链接 / 重解析点" : string.IsNullOrEmpty(System.IO.Path.GetExtension(Name)) ? "文件" : System.IO.Path.GetExtension(Name).TrimStart('.').ToUpperInvariant() + " 文件";
    public string SizeText => Size.HasValue ? Display.Size(Size.Value) : "—";
    public string DateText => Modified.HasValue ? DateTimeOffset.FromUnixTimeMilliseconds(Modified.Value).ToLocalTime().ToString("yyyy/MM/dd HH:mm") : "—";
    public string IconColor => Kind == "directory" ? "#D9A322" : "#70849E";
    public Microsoft.UI.Xaml.Media.Brush IconBrush => new Microsoft.UI.Xaml.Media.SolidColorBrush(Kind=="directory"?Windows.UI.Color.FromArgb(255,211,159,37):Windows.UI.Color.FromArgb(255,111,132,158));
}
internal sealed record Listing(Entry[] Entries, string Path, string? Parent, string[] Crumbs, int Omitted, string[] Omissions, int Total=0, int Offset=0, ulong Snapshot=0, bool Truncated=false);
internal sealed record Location(string Label, string Path);
internal sealed record Volume(string Root, long? Free, long? Total);
internal sealed record Bootstrap(Location[] Locations, Volume[] Volumes, int Recovery, int Unreadable);
internal sealed record PreviewItem(string Source, string Destination, bool Existing, bool Skipped);
internal sealed record Preview(long Token, PreviewItem[] Items);
internal sealed record Operation(string Action, string Source, string? Target, bool Success, string? Error, string? Warning, bool Reversible);
internal sealed record TransferResult(Operation[] Records, int Skipped, int Unstarted, string? StoppedReason);
internal sealed record ClipboardData(string[] Paths, bool Cut, uint Sequence);
internal sealed record PickerConfig(string Mode, string Initial, bool Multiple, string[] Extensions, string DefaultName);
internal sealed record PluginUnit(string Id, string Phase, int Active, long InitializationCount, string? Fault);
internal sealed record Plugin(string Id, string Name, string Version, bool Enabled, PluginUnit[] Units);
internal static class Display
{
    public static string Path(string p) => p.StartsWith(@"\\?\UNC\", StringComparison.OrdinalIgnoreCase) ? @"\\" + p[8..] : p.StartsWith(@"\\?\") ? p[4..] : p;
    public static string Name(string? p) { if (p is null) return "主页"; var d = Path(p).TrimEnd('\\', '/'); return System.IO.Path.GetFileName(d) is { Length: > 0 } n ? n : d; }
    public static string Size(long v) { string[] units = ["B", "KB", "MB", "GB", "TB", "PB"]; double n = v; int i = 0; while (n >= 1024 && i < units.Length - 1) { n /= 1024; i++; } return $"{n:0.#} {units[i]}"; }
    public static string Location(string label) => label switch { "Home" => "用户文件夹", "Desktop" => "桌面", "Documents" => "文档", "Downloads" => "下载", "Pictures" => "图片", "Music" => "音乐", "Videos" => "视频", _ => label };
}
