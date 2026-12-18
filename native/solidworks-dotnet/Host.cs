using System;
using System.Diagnostics;
using System.Windows.Forms;

namespace TrackPadCad.SolidWorksAddIn;

/// <summary>All SOLIDWORKS API calls. Runs only on the SOLIDWORKS UI thread, from a timer and from bridge replies.</summary>
public sealed class Host : IDisposable
{
    const int PartDocument = 1, AssemblyDocument = 2;
    const double MaxReplyAgeMs = 100, SettleMs = 150, SilenceMs = 500;

    readonly ISldWorks _app;
    readonly IMathUtility _math;
    readonly Shortcuts _shortcuts = new();
    readonly Control _ui = new();
    readonly Timer _timer = new() { Interval = 10 };
    readonly Bridge _bridge;
    readonly string _session = Guid.NewGuid().ToString("N");
    readonly Stopwatch _clock = Stopwatch.StartNew();

    IModelDoc2? _document;
    long _context;
    string _toggleKey = "F8";
    bool _ticking, _touching, _disposed;
    double _repliedAt;
    double[]? _orbit;
    Dot? _dot;

    // The view the center was last cast for, and when the view last moved.
    Camera? _castCamera, _lastCamera;
    double _movedAt;
    Scene? _scene;
    double _sceneExpires;

    public Host(ISldWorks app)
    {
        _app = app;
        _math = (IMathUtility)app.GetMathUtility();
        // Create the handle on this thread so worker replies can be posted to it.
        _ = _ui.Handle;
        _bridge = new Bridge(() =>
        {
            try { _ui.BeginInvoke((Action)Tick); }
            catch (InvalidOperationException) { } // unloading
        });
        _timer.Tick += (_, _) => Tick();
        _timer.Start();
    }

    sealed class Observed
    {
        public IModelView View = null!;
        public IntPtr Window;
        public ViewState State = null!;
        public Camera Camera = null!;
    }

    double Now => _clock.Elapsed.TotalMilliseconds;

    Observed? Observe()
    {
        var document = _app.ActiveDoc as IModelDoc2;
        if (document is not null && document.GetType() is not (PartDocument or AssemblyDocument)) document = null;
        if (!ReferenceEquals(document, _document))
        {
            _document = document;
            _context++;
            _orbit = null;
            _scene = null;
            _castCamera = _lastCamera = null;
        }
        // Moving a view locked to a document camera would edit that camera, which is part of the model.
        if (document?.ActiveView is not IModelView view || view.Camera is not null) return null;
        var window = new IntPtr(view.GetViewHWndx64());
        var (width, height) = Native.ClientSize(window);
        if (width < 2 || height < 2) return null;
        var state = ViewState.Read((double[])view.Orientation3.ArrayData, (double[])view.Translation3.ArrayData, view.Scale2,
            ((double[])view.Transform.ArrayData)[12], width, height);
        if (view.HasPerspective() && view.GetEyePoint() is double[] { Length: 3 } eye && eye[2] < 0)
        {
            state.EyeDepth = -eye[2];
            state.FocalDepth = view.GetViewPlaneDistance();
        }
        return new Observed { View = view, Window = window, State = state, Camera = state.ToCamera() };
    }

    void Apply(Observed observed, Camera next)
    {
        var state = observed.State.With(observed.Camera, next);
        var view = observed.View;
        // Every setter redraws on its own, so hold drawing until the view is complete.
        view.EnableGraphicsUpdate = false;
        try
        {
            // Setting the scale also rescales the translation, so the translation must come last.
            if (state.Scale != observed.State.Scale) view.Scale2 = state.Scale;
            view.Orientation3 = (IMathTransform)_math.CreateTransform(state.Orientation);
            view.Translation3 = (IMathVector)_math.CreateVector(state.Translation);
        }
        finally { view.EnableGraphicsUpdate = true; }
        view.GraphicsRedraw(null);
    }

    Scene CurrentScene()
    {
        var now = Now;
        if (_scene is not null && now < _sceneExpires) return _scene;
        _scene = new Scene(_document!);
        // Geometry can change at any time, so rebuild often but spend at most 2% of the time on it.
        _sceneExpires = now + Math.Max(2000, 50 * (Now - now));
        return _scene;
    }

    void UpdateDot(Observed? observed)
    {
        if (observed is not null && _orbit is { Length: 3 } point && observed.State.Project(point) is { } at
            && at.X >= 0 && at.Y >= 0 && at.X < observed.State.ClientWidth && at.Y < observed.State.ClientHeight)
        {
            var frame = Native.Root(observed.Window);
            if (_dot is null || !_dot.Alive || _dot.FrameWindow != frame)
            {
                _dot?.Dispose();
                _dot = new Dot(frame);
            }
            var screen = Native.ToScreen(observed.Window, at.X, at.Y);
            _dot.MoveTo(screen.X, screen.Y);
        }
        else _dot?.Hide();
    }

    void Tick()
    {
        // SOLIDWORKS can pump messages inside an API call.
        if (_ticking || _disposed) return;
        _ticking = true;
        var frame = new Frame { Session = _session };
        try { Update(frame); }
        catch (Exception e)
        {
            Log.Write("update failed: " + e);
            frame = new Frame { Session = _session };
        }
        finally { _ticking = false; }
        _bridge.Publish(frame);
    }

    void Update(Frame frame)
    {
        var reply = _bridge.TakeReply();
        if (reply is not null)
        {
            _repliedAt = Now;
            _touching = reply.Response.ContactsDown;
            _toggleKey = reply.Response.ToggleKey ?? _toggleKey;
            _orbit = reply.Response.OrbitPoint;
        }
        else if (Now - _repliedAt > SilenceMs)
        {
            _touching = false;
            _orbit = null;
        }
        // Leave the API alone while another application is in front.
        var observed = Native.Foreground() ? Observe() : null;
        var cursor = observed is null ? null : Native.CursorOver(observed.Window);
        var active = cursor is not null;
        var keys = active ? Native.ReadKeys(_toggleKey) : default;
        var (toggle, pick, resume) = _shortcuts.Update(keys, active, _touching);
        if (observed is null || cursor is null) { UpdateDot(null); return; }

        var context = $"{_context}:{observed.Window}";
        if (reply is { Response.Camera: { } next } && _touching && reply.Source.Context == context
            && reply.AgeMs < MaxReplyAgeMs && Camera.Same(observed.Camera, reply.Source.Camera!))
        {
            Apply(observed, next);
            observed = Observe();
            if (observed is null) return;
        }

        if (pick)
        {
            var scene = CurrentScene();
            frame.Pick = scene.Cast(observed.State.Through(cursor.Value.X, cursor.Value.Y, scene.Reach(observed.State.Target)));
        }
        if (_lastCamera is null || !Camera.Same(observed.Camera, _lastCamera))
        {
            _lastCamera = observed.Camera;
            _movedAt = Now;
        }
        if (!_touching && Now - _movedAt >= SettleMs && (_castCamera is null || !Camera.Same(observed.Camera, _castCamera)))
        {
            _castCamera = observed.Camera;
            frame.CenterChecked = true;
            frame.Center = CurrentScene().CastCenter(observed.State);
        }
        UpdateDot(observed);
        frame.Active = true;
        frame.Context = context;
        frame.Camera = observed.Camera;
        frame.Shift = keys.Shift;
        frame.Sketch = _document?.GetActiveSketch2() is not null;
        frame.Toggle = toggle;
        frame.ResumeAuto = resume;
    }

    public void Dispose()
    {
        _disposed = true;
        _timer.Dispose();
        _bridge.Dispose();
        _dot?.Dispose();
        _ui.Dispose();
    }
}
