using System.Diagnostics;
using System.Text.Json;

namespace FileStudio.WinUI;

// Opt-in benchmark markers. No file writes or process queries in normal startup.
internal static class StartupTrace
{
    static readonly string? PathName=Environment.GetEnvironmentVariable("FILESTUDIO_STARTUP_TRACE");
    static readonly long Origin=Stopwatch.GetTimestamp();
    static readonly object Gate=new();
    internal static void Mark(string phase)
    {
        if(string.IsNullOrEmpty(PathName)||!Path.IsPathFullyQualified(PathName))return;
        try{
            lock(Gate)File.AppendAllText(PathName,JsonSerializer.Serialize(new{phase,elapsedMs=Stopwatch.GetElapsedTime(Origin).TotalMilliseconds,utc=DateTimeOffset.UtcNow.ToUnixTimeMilliseconds()})+Environment.NewLine);
        }catch{}
    }
}
