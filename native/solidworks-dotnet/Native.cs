using System;
using System.IO;
using System.Runtime.InteropServices;

namespace TrackPadCad.SolidWorksAddIn;

static class Native
{
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32")] static extern short GetAsyncKeyState(int key);
    [DllImport("user32")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32")] static extern bool GetCursorPos(out Point point);
    [DllImport("user32")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32")] static extern IntPtr GetAncestor(IntPtr window, uint flags);
    [DllImport("user32")] static extern bool IsChild(IntPtr parent, IntPtr window);
    [DllImport("user32")] static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32")] static extern bool ScreenToClient(IntPtr window, ref Point point);
    [DllImport("user32")] static extern bool ClientToScreen(IntPtr window, ref Point point);
    [DllImport("user32")] static extern bool GetClientRect(IntPtr window, out Rect rect);
    [DllImport("kernel32")] static extern uint GetCurrentProcessId();

    public static IntPtr Root(IntPtr window) => GetAncestor(window, 2);

    public static bool Foreground()
    {
        GetWindowThreadProcessId(GetForegroundWindow(), out var process);
        return process == GetCurrentProcessId();
    }

    /// <summary>Cursor in client pixels when it is over this window itself: not over a panel or dialog covering it, and not while a modal dialog disables the frame.</summary>
    public static Point? CursorOver(IntPtr window)
    {
        if (!GetCursorPos(out var cursor)) return null;
        var hit = WindowFromPoint(cursor);
        if (hit != window && !IsChild(window, hit)) return null;
        if (!IsWindowEnabled(Root(window)) || !ScreenToClient(window, ref cursor)) return null;
        return cursor;
    }

    public static (int Width, int Height) ClientSize(IntPtr window) => GetClientRect(window, out var r) ? (r.Right, r.Bottom) : (0, 0);

    public static Point ToScreen(IntPtr window, double x, double y)
    {
        var p = new Point { X = (int)Math.Round(x), Y = (int)Math.Round(y) };
        ClientToScreen(window, ref p);
        return p;
    }

    static bool Down(int key) => (GetAsyncKeyState(key) & 0x8000) != 0;

    public static Keys ReadKeys(string toggleKey)
    {
        var keys = new Keys
        {
            Shift = Down(0x10), Control = Down(0x11), Alt = Down(0x12), Meta = Down(0x5B) || Down(0x5C),
            Toggle = Shortcuts.KeyCode(toggleKey) is { } code && Down(code),
        };
        // 0x10-0x11 and 0xA0-0xA3 are Shift and Control.
        for (var key = 1; key < 0xFF && !keys.Other; key++)
            keys.Other = key is not (0x10 or 0x11 or (>= 0xA0 and <= 0xA3)) && Down(key);
        return keys;
    }
}

static class Log
{
    static readonly object Gate = new();
    static readonly string Target = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "TrackPad CAD", "SolidWorks", "addin.log");
    static string _last = "";

    public static void Write(string message)
    {
        lock (Gate)
        {
            if (message == _last) return;
            _last = message;
            try
            {
                Directory.CreateDirectory(Path.GetDirectoryName(Target)!);
                if (File.Exists(Target) && new FileInfo(Target).Length > 256 * 1024) File.Delete(Target);
                File.AppendAllText(Target, $"[{DateTime.Now:HH:mm:ss.fff}] {message}{Environment.NewLine}");
            }
            catch { }
        }
    }
}
