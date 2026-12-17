using System;
using System.Linq;
using TrackPadCad.SolidWorksAddIn;

// Checks the parts of the SolidWorks add-in that need no SolidWorks: dotnet run --project tests/solidworks-addin
static class Program
{
    static int _failures;

    static void Check(string name, bool passed)
    {
        Console.WriteLine($"{(passed ? "ok  " : "FAIL")} {name}");
        if (!passed) _failures++;
    }
    static bool Near(double a, double b, double tolerance = 1e-9) => Math.Abs(a - b) <= tolerance;
    static bool Near(double[] a, double[] b) => a.Zip(b, (x, y) => Near(x, y)).All(x => x);
    static bool Near((double X, double Y)? at, double x, double y, double tolerance) =>
        at is { } p && Near(p.X, x, tolerance) && Near(p.Y, y, tolerance);

    // Values read from SOLIDWORKS 2027: a 40 x 20 x 10 mm box, isometric, zoomed to fit.
    static readonly double[] Isometric = { 0.707107, -0.408204, 0.577382, 0, 0.816541, 0.577288, -0.707107, -0.408204, 0.577382, 0, 0, 0, 1, 0, 0, 0 };
    static ViewState Orthographic() => ViewState.Read(Isometric, new[] { -0.026042, 0.010152, -0.10058 }, 4.97738091339653, 21025.342256, 1920, 912);
    static ViewState Perspective()
    {
        var view = ViewState.Read(Isometric, new[] { -0.031515, 0.011205, -0.111006 }, 5.49334791564742, 23204.878643, 1920, 912);
        view.EyeDepth = 3834.833951;
        view.FocalDepth = 3190.14338624411;
        return view;
    }

    static void Views()
    {
        Check("orthographic projection matches SOLIDWORKS", Near(Orthographic().Project(new double[3]), 849.993, 413.115, 0.02)
            && Near(Orthographic().Project(new[] { 0.01, 0, 0 }), 998.664, 498.941, 0.02));
        Check("perspective projection matches SOLIDWORKS", Near(Perspective().Project(new double[3]), 861.321, 420.916, 0.02)
            && Near(Perspective().Project(new[] { 0.01, 0, 0 }), 983.685, 492.258, 0.02));
        foreach (var view in new[] { Orthographic(), Perspective() })
        {
            var ray = view.Through(700, 300, 1);
            Check("a pixel ray projects back to its pixel", Near(view.Project(Vec.Add(ray.Origin, ray.Direction, 0.9)), 700, 300, 0.01));
            var camera = view.ToCamera();
            var same = view.With(camera, camera);
            Check("an unchanged camera keeps the view", Near(same.Scale, view.Scale)
                && same.Translation.Zip(view.Translation, (a, b) => Near(a, b, 1e-6)).All(x => x)
                && same.Orientation.Zip(view.Orientation, (a, b) => Near(a, b, 1e-4)).All(x => x));
        }
        var start = Orthographic().ToCamera();
        var zoomed = Orthographic().With(start, new Camera { Eye = start.Eye, Target = start.Target, Up = start.Up, Width = start.Width / 2, Height = start.Height / 2 });
        Check("half the width doubles the scale around the target", Near(zoomed.Scale, 2 * Orthographic().Scale) && Near(zoomed.Project(start.Target!), 960, 456, 1e-6));
    }

    static void Rays()
    {
        var box = new double[] { 0, 0, 0, 1, 1, 1 };
        Ray Down(double x) => new() { Origin = new[] { x, 0.5, 5 }, Direction = new[] { 0.0, 0, -1 } };
        Check("a ray enters the box in front of it", Scene.Enter(box, Down(0.5)) is { } at && Near(at, 4, 0.01));
        Check("a ray beside the box misses", Scene.Enter(box, Down(2)) is null);
        // A quarter turn about z, then a move, at twice the size: local (1, 2, 3) is (-4 + 10, 2, 6).
        var transform = new double[] { 0, 1, 0, -1, 0, 0, 0, 0, 1, 10, 0, 0, 2, 0, 0, 0 };
        var local = Scene.ToLocal(new Ray { Origin = new double[] { 6, 2, 6 }, Direction = new double[] { 0, 1, 0 } }, transform);
        Check("component transforms invert", Near(local.Origin, new double[] { 1, 2, 3 }) && Near(local.Direction, new double[] { 1, 0, 0 }));
    }

    static void Taps()
    {
        var now = 0.0;
        var shortcuts = new Shortcuts(() => now);
        (bool Toggle, bool Pick, bool Resume) Step(Keys keys) { now += 0.05; return shortcuts.Update(keys, true, false); }
        var control = new Keys { Control = true };
        Step(control); Step(default); Step(control);
        Check("double Control picks", Step(default).Pick);
        Step(new Keys { Control = true, Shift = true }); Step(new Keys { Shift = true }); Step(new Keys { Control = true, Shift = true });
        Check("Shift and double Control resumes auto", Step(new Keys { Shift = true }) is { Resume: true, Pick: false });
        Step(default); now += 1;
        Step(control); Step(new Keys { Control = true, Other = true }); Step(default); Step(control);
        Check("Control with another key or a click is not a tap", !Step(default).Pick);
        Check("the toggle key fires once per press", Step(new Keys { Toggle = true, Other = true }).Toggle && !Step(new Keys { Toggle = true, Other = true }).Toggle);
        Check("toggle key names", Shortcuts.KeyCode("F8") == 0x77 && Shortcuts.KeyCode("A") == 65 && Shortcuts.KeyCode("F25") is null && Shortcuts.KeyCode("f8") is null);
    }

    static void Frames()
    {
        var unsent = new Frame { Active = true, Context = "a", Toggle = true, Pick = new double[3] };
        var next = new Frame { Active = true, Context = "a" };
        next.Inherit(unsent);
        Check("a replaced frame passes on its key presses", next is { Toggle: true, Pick: not null });
        var other = new Frame { Active = true, Context = "b" };
        other.Inherit(unsent);
        Check("but not to another document", other is { Toggle: false, Pick: null });
    }

    static int Main()
    {
        Views();
        Rays();
        Taps();
        Frames();
        return _failures == 0 ? 0 : 1;
    }
}
