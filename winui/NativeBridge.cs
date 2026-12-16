using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace FileStudio.WinUI;

// The native bridge is the shared Rust host. This adapter keeps the existing
// presentation contract while avoiding an extra long-lived bridge process.
internal sealed class NativeBridge : IAsyncDisposable
{
    const string Dll = "file_studio_native.dll";
    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)] static extern ulong fs_open(byte[] profile, nuint len);
    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)] static extern IntPtr fs_call(ulong handle, byte[] input, nuint len, out nuint outputLength);
    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)] static extern void fs_free(IntPtr output, nuint len);
    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)] static extern void fs_close(ulong handle);
    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)] static extern int fs_drag_copy(ulong handle, nint hwnd, byte[] request, nuint len);
    static readonly JsonSerializerOptions Options = new(JsonSerializerDefaults.Web);
    readonly ulong handle;
    int disposed;
    public NativeBridge(string profile)
    {
        var bytes = Encoding.UTF8.GetBytes(Path.GetFullPath(profile));
        handle = fs_open(bytes, (nuint)bytes.Length);
        if (handle == 0) throw new IOException("无法打开 Rust 宿主配置；请检查是否被另一个窗口占用，或配置是否损坏。");
    }
    JsonElement Raw(JsonObject request)
    {
        if (Volatile.Read(ref disposed) != 0) throw new IOException("Rust 宿主已关闭");
        var bytes = Encoding.UTF8.GetBytes(request.ToJsonString());
        var ptr = fs_call(handle, bytes, (nuint)bytes.Length, out var n);
        if (ptr == IntPtr.Zero) throw new IOException("Rust 宿主未返回结果");
        try
        {
            if (n == 0 || n > 32 * 1024 * 1024) throw new IOException("Rust 宿主响应超出边界");
            var result = new byte[(int)n];
            Marshal.Copy(ptr, result, 0, result.Length);
            using var doc = JsonDocument.Parse(result);
            var root = doc.RootElement;
            if (!root.GetProperty("ok").GetBoolean()) throw new IOException(root.GetProperty("error").GetString());
            return root.GetProperty("data").Clone();
        }
        finally { fs_free(ptr, n); }
    }
    static JsonObject Request(string op, object? args)
    {
        var obj = JsonSerializer.SerializeToNode(args ?? new { }, Options) as JsonObject ?? throw new IOException("无效参数");
        obj["op"] = op;
        return obj;
    }
    static JsonObject CloneObject(JsonElement element) => JsonNode.Parse(element.GetRawText())!.AsObject();
    static JsonElement Element(JsonNode node) => JsonSerializer.SerializeToElement(node, Options);
    JsonElement Dispatch(string op, object? args)
    {
        var request = Request(op, args);
        void Rename(string oldKey, string newKey) { if (request.TryGetPropertyValue(oldKey, out var value)) { request.Remove(oldKey); request[newKey] = value; } }
        switch (op)
        {
            case "list":
                Rename("directory", "path");
                if (!request.ContainsKey("limit")) request["limit"] = 256;
                break;
            case "resolve": Rename("input", "path"); break;
            case "plugin_status": request["op"] = "plugins"; break;
            case "plugin_enable":
                Raw(request); return Raw(Request("plugins", null));
            case "storage": request["op"] = "plugin_storage"; Rename("directory", "path"); break;
            case "search": request["op"] = "plugin_search"; Rename("directory", "path"); break;
            case "compare":
                request["op"] = "plugin_compare";
                var comparison = CloneObject(Raw(request));
                comparison["total"] = comparison["rows"]!.AsArray().Count;
                return Element(comparison);
            case "batch_prepare": Rename("requests", "items"); break;
            case "batch_execute": case "transfer_execute": request["op"] = "execute"; break;
            case "prepare": request["op"] = "confirm_selection"; break;
            case "mutate":
                request["op"] = "prepare"; Rename("token", "selectionToken");
                var prep = Raw(request);
                return Raw(Request("execute", new { token = prep.GetProperty("token").GetUInt64() })).GetProperty("records").Clone();
            case "transfer_prepare":
                request["op"] = "prepare";
                request["action"] = request["cut"]?.GetValue<bool>() == true ? "move" : "copy";
                break;
            case "picker_init":
                request["op"] = "picker_begin"; Rename("arguments", "args");
                var picker = CloneObject(Raw(request));
                picker["defaultName"] = picker["name"]?.DeepClone();
                return Element(picker);
        }
        return Raw(request);
    }
    public Task<JsonElement> Call(string op, object? args = null) => Task.Run(() => Dispatch(op, args));
    public Task<bool> DragCopy(nint hwnd,string[] paths)
    {
        if(Volatile.Read(ref disposed)!=0)throw new IOException("Rust 宿主已关闭");
        var bytes=JsonSerializer.SerializeToUtf8Bytes(new{paths},Options);
        var completion=new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        var thread=new Thread(()=>{
            try{
                var result=fs_drag_copy(handle,hwnd,bytes,(nuint)bytes.Length);
                if(result<0)throw new IOException("Shell 无法建立文件拖放会话");
                completion.TrySetResult(result==1);
            }catch(Exception ex){completion.TrySetException(ex);}
        }){IsBackground=true,Name="FileStudio Shell drag STA"};
        thread.SetApartmentState(ApartmentState.STA);thread.Start();
        return completion.Task;
    }
    public ValueTask DisposeAsync()
    {
        if (Interlocked.Exchange(ref disposed, 1) == 0) fs_close(handle);
        return ValueTask.CompletedTask;
    }
}
