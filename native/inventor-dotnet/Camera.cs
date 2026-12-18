namespace TrackPadCad.Inventor;

/// <summary>Wire camera. Inventor units are centimeters; the server math is unit-agnostic.</summary>
public sealed record Camera(double[] Eye, double[] Target, double[] Up, double Width, double Height, bool Perspective)
{
    public static bool Same(Camera a, Camera b)
    {
        static bool Near(double[] x, double[] y)
        {
            for (var i = 0; i < 3; i++)
                if (Math.Abs(x[i] - y[i]) > 1e-7 * Math.Max(1, Math.Max(Math.Abs(x[i]), Math.Abs(y[i])))) return false;
            return true;
        }
        return a.Perspective == b.Perspective && Near(a.Eye, b.Eye) && Near(a.Target, b.Target) && Near(a.Up, b.Up)
            && Math.Abs(a.Width - b.Width) < 1e-7 * Math.Max(1, b.Width) && Math.Abs(a.Height - b.Height) < 1e-7 * Math.Max(1, b.Height);
    }
}

public sealed class Frame
{
    public string Session { get; set; } = "";
    public string Context { get; set; } = "";
    public bool Active { get; set; }
    public bool Shift { get; set; }
    public bool Sketch { get; set; }
    public bool Toggle { get; set; }
    public bool ResumeAuto { get; set; }
    public Camera? Camera { get; set; }
    public double[]? Pick { get; set; }
    public bool CenterChecked { get; set; }
    public double[]? Center { get; set; }
}

public sealed class Response
{
    public Camera? Camera { get; set; }
    public bool ContactsDown { get; set; }
    public string ToggleKey { get; set; } = "F8";
    public bool Enabled { get; set; }
    public double[]? OrbitPoint { get; set; }
}
