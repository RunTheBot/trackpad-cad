using System;
using System.ComponentModel;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Windows.Forms;

namespace TrackPadCad.SolidWorksAddIn;

/// <summary>
/// Orbit-point marker. A click-through window over the viewport, so nothing is ever added to the document.
/// A bare window rather than a Form: a Form hidden from the taskbar replaces its owner with a helper window,
/// which leaves the marker behind SOLIDWORKS.
/// </summary>
public sealed class Dot : NativeWindow, IDisposable
{
    const int Size = 15;
    const int Popup = unchecked((int)0x80000000);
    const int Transparent = 0x20, ToolWindow = 0x80, Layered = 0x80000, NoActivate = 0x8000000;
    public readonly IntPtr FrameWindow;
    public bool Visible { get; private set; }

    public Dot(IntPtr frame)
    {
        FrameWindow = frame;
        // Owned by the SOLIDWORKS frame: always above it, but never above other applications.
        CreateHandle(new CreateParams { Parent = frame, Style = Popup, ExStyle = Transparent | ToolWindow | Layered | NoActivate, Width = Size, Height = Size });
        Draw();
    }

    void Draw()
    {
        using var bitmap = new Bitmap(Size, Size, PixelFormat.Format32bppPArgb);
        using (var g = Graphics.FromImage(bitmap))
        using (var fill = new SolidBrush(Color.FromArgb(38, 132, 255)))
        {
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.FillEllipse(Brushes.White, 0.5f, 0.5f, Size - 2, Size - 2);
            g.FillEllipse(fill, 2, 2, Size - 5, Size - 5);
        }
        var memory = CreateCompatibleDC(IntPtr.Zero);
        var image = bitmap.GetHbitmap(Color.FromArgb(0));
        var previous = SelectObject(memory, image);
        try
        {
            var size = new Pair { X = Size, Y = Size };
            var origin = new Pair();
            var blend = new Blend { SourceAlpha = 255, Format = 1 };
            if (!UpdateLayeredWindow(Handle, IntPtr.Zero, IntPtr.Zero, ref size, memory, ref origin, 0, ref blend, 2)) throw new Win32Exception();
        }
        finally
        {
            SelectObject(memory, previous);
            DeleteObject(image);
            DeleteDC(memory);
        }
    }

    public void MoveTo(int x, int y)
    {
        // No size, z-order or activation change; show.
        SetWindowPos(Handle, IntPtr.Zero, x - Size / 2, y - Size / 2, 0, 0, 0x1 | 0x4 | 0x10 | 0x40);
        Visible = true;
    }

    public void Hide()
    {
        if (!Visible) return;
        SetWindowPos(Handle, IntPtr.Zero, 0, 0, 0, 0, 0x1 | 0x2 | 0x4 | 0x10 | 0x80);
        Visible = false;
    }

    /// <summary>False once SOLIDWORKS has destroyed the frame, which takes this window with it.</summary>
    public bool Alive => Handle != IntPtr.Zero;

    public void Dispose() => DestroyHandle();

    [StructLayout(LayoutKind.Sequential)] struct Pair { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct Blend { public byte Operation, Flags, SourceAlpha, Format; }
    [DllImport("user32")] static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32", SetLastError = true)] static extern bool UpdateLayeredWindow(IntPtr window, IntPtr screen, IntPtr position, ref Pair size, IntPtr source, ref Pair origin, int key, ref Blend blend, int flags);
    [DllImport("gdi32")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
    [DllImport("gdi32")] static extern bool DeleteDC(IntPtr dc);
    [DllImport("gdi32")] static extern IntPtr SelectObject(IntPtr dc, IntPtr item);
    [DllImport("gdi32")] static extern bool DeleteObject(IntPtr item);
}
