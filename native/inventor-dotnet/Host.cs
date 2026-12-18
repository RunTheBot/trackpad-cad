using System.Runtime.InteropServices;
using Inv = Inventor;

namespace TrackPadCad.Inventor;

/// <summary>All Inventor API calls. Runs only on Inventor's UI thread from a timer.</summary>
public sealed class Host : IDisposable
{
    const int PartDocument = 12290, AssemblyDocument = 12291;
    static readonly TimeSpan MaxReplyAge = TimeSpan.FromMilliseconds(100);

    readonly Inv.Application _app;
    readonly Bridge _bridge = new();
    readonly Shortcuts _shortcuts = new();
    readonly Dot _dot;
    readonly string _session = Guid.NewGuid().ToString("N");
    string _document = "";
    long _context;
    bool _touching;
    bool _ticked;
    double[]? _orbit;
    Camera? _castCamera;
    string _castContext = "";
    long _castTicks;

    public Host(Inv.Application app) { _app = app; _dot = new Dot(app); }

    sealed record Observed(string Name, Camera Camera, Inv.Camera Handle, int[] Rect, nint Window);

    static double[] P(Inv.Point p) => new[] { p.X, p.Y, p.Z };
    static double[] V(Inv.UnitVector v) => new[] { v.X, v.Y, v.Z };

    Observed? Observe()
    {
        var document = _app.ActiveDocument;
        if (document is null || (int)document.DocumentType is not (PartDocument or AssemblyDocument)) return null;
        var view = _app.ActiveView;
        var camera = view.Camera;
        camera.GetExtents(out double w, out double h);
        return new Observed(document.FullDocumentName,
            new Camera(P(camera.Eye), P(camera.Target), V(camera.UpVector), w, h, camera.Perspective),
            camera, new[] { view.Left, view.Top, view.Width, view.Height }, (nint)_app.MainFrameHWND);
    }

    void Apply(Observed observed, Camera next)
    {
        var geometry = _app.TransientGeometry;
        var camera = observed.Handle;
        camera.Eye = geometry.CreatePoint(next.Eye[0], next.Eye[1], next.Eye[2]);
        camera.Target = geometry.CreatePoint(next.Target[0], next.Target[1], next.Target[2]);
        camera.UpVector = geometry.CreateUnitVector(next.Up[0], next.Up[1], next.Up[2]);
        if (!next.Perspective) camera.SetExtents(next.Width, next.Height);
        camera.ApplyWithoutTransition();
    }

    /// <summary>Nearest model point under the cursor, or null.</summary>
    double[]? Pick(Observed observed)
    {
        if (Native.ClientCursor(observed.Window) is not { } c) return null;
        var view = _app.ActiveView;
        return Cast(observed, c.X - view.Left, c.Y - view.Top);
    }

    /// <summary>Nearest model point along the ray through view pixel (x, y), or null. Assemblies are searched through their occurrences' face proxies.</summary>
    double[]? Cast(Observed observed, double x, double y)
    {
        var document = _app.ActiveDocument;
        var geometry = _app.TransientGeometry;
        var camera = observed.Handle;
        var on = camera.ViewToModelSpace(geometry.CreatePoint2d(x, y));
        var eye = observed.Camera.Eye;
        var look = Sub(observed.Camera.Target, eye);
        var len = Math.Sqrt(look[0] * look[0] + look[1] * look[1] + look[2] * look[2]);
        if (len < 1e-12) return null;
        var forward = new[] { look[0] / len, look[1] / len, look[2] / len };
        var dir = forward;
        if (observed.Camera.Perspective)
        {
            var d = Sub(P(on), eye);
            var n = Math.Sqrt(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
            if (n < 1e-12) return null;
            dir = new[] { d[0] / n, d[1] / n, d[2] / n };
        }
        var origin = geometry.CreatePoint(on.X, on.Y, on.Z);
        var vector = geometry.CreateUnitVector(dir[0], dir[1], dir[2]);
        var filter = new[] { Inv.SelectionFilterEnum.kPartFaceFilter };
        object? points;
        if (document is Inv.AssemblyDocument assembly)
            assembly.ComponentDefinition.FindUsingVector(origin, vector, filter, true, Type.Missing, true, out points);
        else if (document is Inv.PartDocument part)
            part.ComponentDefinition.FindUsingVector(origin, vector, filter, true, Type.Missing, true, out points);
        else return null;
        double[]? best = null;
        var bestT = double.MaxValue;
        if (points is not System.Collections.IEnumerable hits) return null;
        foreach (var item in hits)
        {
            if (item is not Inv.Point hit) continue;
            var t = Dot3(Sub(P(hit), eye), forward);
            if (t > 0 && t < bestT) { bestT = t; best = P(hit); }
        }
        return best;
    }

    /// <summary>Ray at the viewport center, else the hit nearest the center on a 5x5 grid over the central 40% (ring by ring, early exit).</summary>
    double[]? CastCenter(Observed observed)
    {
        double w = observed.Rect[2], h = observed.Rect[3];
        if (Cast(observed, w / 2, h / 2) is { } exact) return exact;
        var eye = observed.Camera.Eye;
        // A grid hit far behind the view target is background, not what you are looking at.
        var toTarget = Sub(observed.Camera.Target, eye);
        var reach = 2.25 * Dot3(toTarget, toTarget);
        for (var ring = 1; ring <= 2; ring++)
        {
            double[]? best = null;
            double bestScreen = double.MaxValue, bestEye = double.MaxValue;
            for (var i = -ring; i <= ring; i++)
                for (var j = -ring; j <= ring; j++)
                {
                    if (Math.Max(Math.Abs(i), Math.Abs(j)) != ring) continue;
                    double dx = i * 0.1 * w, dy = j * 0.1 * h;
                    if (Cast(observed, w / 2 + dx, h / 2 + dy) is not { } hit) continue;
                    var screen = dx * dx + dy * dy;
                    var d = Sub(hit, eye);
                    var dist = Dot3(d, d);
                    if (dist > reach) continue;
                    if (screen < bestScreen - 1e-9 || (Math.Abs(screen - bestScreen) <= 1e-9 && dist < bestEye))
                    { best = hit; bestScreen = screen; bestEye = dist; }
                }
            if (best is not null) return best;
        }
        return null;
    }

    static double[] Sub(double[] a, double[] b) => new[] { a[0] - b[0], a[1] - b[1], a[2] - b[2] };
    static double Dot3(double[] a, double[] b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];

    (bool Active, HashSet<string> Keys) Input(Observed observed)
    {
        var keys = new HashSet<string>();
        foreach (var (name, code) in new[] { ("Shift", 0x10), ("Control", 0x11), ("Alt", 0x12), ("Meta", 0x5B) })
            if (Native.Down(code)) keys.Add(name);
        if (Shortcuts.KeyCode(_shortcuts.ToggleKey) is { } toggle && Native.Down(toggle)) keys.Add(_shortcuts.ToggleKey);
        var inside = Native.PointerInside(observed.Window, observed.Rect);
        return (inside, keys);
    }

    void UpdateDot(double[]? point)
    {
        try
        {
            if (point is { Length: 3 } && _app.ActiveDocument is { } document) _dot.Show(document, point);
            else _dot.Clear();
        }
        catch (Exception e) { Log.Write("dot failed: " + e.Message); _dot.Clear(); }
    }

    public void Tick()
    {
        if (!_ticked) { _ticked = true; Log.Write("first timer tick"); }
        var reply = _bridge.TakeReply();
        var frame = new Frame { Session = _session };
        try
        {
            if (Observe() is { } observed)
            {
                if (observed.Name != _document) { _document = observed.Name; _context++; _orbit = null; }
                var context = $"{_context}:{observed.Name}";
                var (active, keys) = Input(observed);
                if (reply is not null)
                {
                    _touching = reply.Response.ContactsDown;
                    _shortcuts.ToggleKey = reply.Response.ToggleKey;
                    var age = TimeSpan.FromSeconds((double)(System.Diagnostics.Stopwatch.GetTimestamp() - reply.SentTicks) / System.Diagnostics.Stopwatch.Frequency);
                    if (reply.Response.Camera is { } next && reply.Source.Camera is { } source && _touching && active
                        && reply.Source.Context == context && age < MaxReplyAge && Camera.Same(observed.Camera, source))
                    {
                        Apply(observed, next);
                        observed = Observe() ?? observed;
                    }
                }
                var (toggle, pick, resume) = _shortcuts.Update(keys, active, _touching);
                frame.Toggle = toggle;
                frame.ResumeAuto = resume;
                if (pick)
                {
                    try { frame.Pick = Pick(observed); }
                    catch (Exception e) { Log.Write("pick failed: " + e.Message); }
                }
                if (active && !_touching && (_castCamera is null || _castContext != context || !Camera.Same(observed.Camera, _castCamera))
                    && System.Diagnostics.Stopwatch.GetTimestamp() - _castTicks >= System.Diagnostics.Stopwatch.Frequency * 150 / 1000)
                {
                    _castCamera = observed.Camera;
                    _castContext = context;
                    frame.CenterChecked = true;
                    try { frame.Center = CastCenter(observed); }
                    catch (Exception e) { Log.Write("center cast failed: " + e.Message); }
                    _castTicks = System.Diagnostics.Stopwatch.GetTimestamp();
                }
                if (reply is not null) _orbit = reply.Response.OrbitPoint;
                UpdateDot(active ? _orbit : null);
                frame.Shift = keys.Contains("Shift");
                try { frame.Sketch = _app.ActiveEditObject is Inv.PlanarSketch or Inv.Sketch3D; }
                catch (COMException) { }
                frame.Active = active;
                frame.Context = context;
                frame.Camera = observed.Camera;
            }
            else UpdateDot(null);
        }
        catch (Exception e) { Log.Write("tick failed: " + e.Message); }
        _bridge.Publish(frame);
    }

    public void Dispose() { try { _dot.Clear(); } catch { } _bridge.Dispose(); }
}

static class Native
{
    [StructLayout(LayoutKind.Sequential)] struct Point { public int X, Y; }
    [DllImport("user32")] static extern short GetAsyncKeyState(int key);
    [DllImport("user32")] static extern nint GetForegroundWindow();
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(nint window, out uint process);
    [DllImport("user32")] static extern bool GetCursorPos(out Point point);
    [DllImport("user32")] static extern nint WindowFromPoint(Point point);
    [DllImport("user32")] static extern nint GetAncestor(nint window, uint flags);
    [DllImport("user32")] static extern bool ScreenToClient(nint window, ref Point point);

    public static (int X, int Y)? ClientCursor(nint mainWindow) =>
        GetCursorPos(out var p) && ScreenToClient(mainWindow, ref p) ? (p.X, p.Y) : null;

    public static bool Down(int key) => (GetAsyncKeyState(key) & 0x8000) != 0;

    /// <summary>True only when Inventor is foreground, the pointer is over its window, and inside the viewport.</summary>
    public static bool PointerInside(nint mainWindow, int[] rect)
    {
        var foreground = GetForegroundWindow();
        GetWindowThreadProcessId(foreground, out var process);
        if (process != Environment.ProcessId || !GetCursorPos(out var cursor)) return false;
        if (GetAncestor(WindowFromPoint(cursor), 2) != foreground || !ScreenToClient(mainWindow, ref cursor)) return false;
        return cursor.X >= rect[0] && cursor.X < rect[0] + rect[2] && cursor.Y >= rect[1] && cursor.Y < rect[1] + rect[3];
    }
}

static class Log
{
    static readonly string Path = System.IO.Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "TrackPad CAD", "inventor", "addin.log");
    static string _last = "";
    public static void Write(string message)
    {
        if (message == _last) return;
        _last = message;
        try
        {
            Directory.CreateDirectory(System.IO.Path.GetDirectoryName(Path)!);
            if (File.Exists(Path) && new FileInfo(Path).Length > 256 * 1024) File.Delete(Path);
            File.AppendAllText(Path, $"[{DateTime.Now:HH:mm:ss}] {message}{Environment.NewLine}");
        }
        catch { }
    }
}
