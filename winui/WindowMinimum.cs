using System.Runtime.InteropServices;

namespace FileStudio.WinUI;

public sealed partial class MainWindow
{
    // Keep the native resize behavior and scale the minimum in device pixels.
    // WinUI layout remains in DIPs; only sizing negotiation uses Win32.
    [StructLayout(LayoutKind.Sequential)]
    struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)]
    struct MinMaxInfo { public Point Reserved, MaxSize, MaxPosition, MinTrack, MaxTrack; }
    [StructLayout(LayoutKind.Sequential)]
    struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    struct MonitorInfo { public int Size; public Rect Monitor, Work; public uint Flags; }
    delegate nint WindowSubclass(nint window, uint message, nuint wParam, nint lParam, nuint id, nuint data);
    [DllImport("comctl32.dll")] static extern bool SetWindowSubclass(nint window, WindowSubclass procedure, nuint id, nuint data);
    [DllImport("comctl32.dll")] static extern bool RemoveWindowSubclass(nint window, WindowSubclass procedure, nuint id);
    [DllImport("comctl32.dll")] static extern nint DefSubclassProc(nint window, uint message, nuint wParam, nint lParam);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(nint window);
    [DllImport("user32.dll")] static extern nint MonitorFromWindow(nint window,uint flags);
    [DllImport("user32.dll",EntryPoint="GetMonitorInfoW")] static extern bool GetMonitorInfo(nint monitor,ref MonitorInfo info);
    WindowSubclass? minimumProcedure;
    void InstallWindowMinimum()
    {
        var handle=(nint)hwnd;
        minimumProcedure=MinimumWindowProc;
        if(SetWindowSubclass(handle,minimumProcedure,1,0))
            Closed+=(_,_)=>{if(minimumProcedure is not null)RemoveWindowSubclass(handle,minimumProcedure,1);};
    }
    nint MinimumWindowProc(nint window,uint message,nuint wParam,nint lParam,nuint id,nuint data)
    {
        var result=DefSubclassProc(window,message,wParam,lParam);
        if(message==0x24&&lParam!=0)
        {
            var info=Marshal.PtrToStructure<MinMaxInfo>(lParam);
            var dpi=Math.Max(96u,GetDpiForWindow(window));
            var width=(int)Math.Ceiling((IsPicker?720:900)*dpi/96d);var height=(int)Math.Ceiling(520*dpi/96d);
            var work=new MonitorInfo{Size=Marshal.SizeOf<MonitorInfo>()};
            if(GetMonitorInfo(MonitorFromWindow(window,2),ref work)){width=Math.Min(width,work.Work.Right-work.Work.Left);height=Math.Min(height,work.Work.Bottom-work.Work.Top);}
            info.MinTrack.X=Math.Max(info.MinTrack.X,width);
            info.MinTrack.Y=Math.Max(info.MinTrack.Y,height);
            Marshal.StructureToPtr(info,lParam,false);
        }
        return result;
    }
}
