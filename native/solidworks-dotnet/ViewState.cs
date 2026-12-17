using System;

namespace TrackPadCad.SolidWorksAddIn;

static class Vec
{
    public static double[] Add(double[] a, double[] b, double scale = 1) =>
        new[] { a[0] + b[0] * scale, a[1] + b[1] * scale, a[2] + b[2] * scale };
    public static double[] Sub(double[] a, double[] b) => Add(a, b, -1);
    public static double Dot(double[] a, double[] b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    public static double[] Cross(double[] a, double[] b) =>
        new[] { a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0] };
    public static double Length(double[] a) => Math.Sqrt(Dot(a, a));
    public static double[] Unit(double[] a)
    {
        var n = Length(a);
        return new[] { a[0] / n, a[1] / n, a[2] / n };
    }
}

public struct Ray
{
    public double[] Origin, Direction;
}

/// <summary>
/// Conversion between a SOLIDWORKS model view and the wire camera. Makes no SOLIDWORKS calls.
///
/// SOLIDWORKS places a model point p at view coordinates  scale * R * p + translation  (x right, y up,
/// z toward the viewer), then at client pixel  center + density * (x, -y). The wire target is the
/// model point at the origin of view space.
///
/// SOLIDWORKS perspective zooms by scale and keeps its eye fixed in view space, so the view is always
/// sent as orthographic. That keeps the orbit point still on screen in both projections.
/// </summary>
public sealed class ViewState
{
    public double[] X = { 1, 0, 0 }, Y = { 0, 1, 0 }, Z = { 0, 0, 1 };
    public double[] Translation = new double[3];
    public double Scale = 1;
    /// <summary>Pixels per unit of view space.</summary>
    public double Density = 1;
    public int ClientWidth, ClientHeight;
    /// <summary>Perspective only, in pixels: eye distance from the target plane, and the distance at which the model is drawn at its nominal scale.</summary>
    public double? EyeDepth, FocalDepth;

    double PixelsPerMeter => Density * Scale;
    /// <summary>Perspective size factor in the target plane.</summary>
    double Shrink => EyeDepth is { } eye && FocalDepth is { } focal ? focal / eye : 1;

    public static ViewState Read(double[] orientation, double[] translation, double scale, double pixelsPerMeter, int width, int height) => new()
    {
        // SOLIDWORKS transforms multiply row vectors, so the view axes are the columns.
        X = new[] { orientation[0], orientation[3], orientation[6] },
        Y = new[] { orientation[1], orientation[4], orientation[7] },
        Z = new[] { orientation[2], orientation[5], orientation[8] },
        Translation = translation,
        Scale = scale,
        Density = pixelsPerMeter / scale,
        ClientWidth = width,
        ClientHeight = height,
    };

    public double[] Target =>
        Vec.Add(Vec.Add(Vec.Add(new double[3], X, -Translation[0] / Scale), Y, -Translation[1] / Scale), Z, -Translation[2] / Scale);

    public Camera ToCamera()
    {
        var width = ClientWidth / (PixelsPerMeter * Shrink);
        var target = Target;
        return new Camera
        {
            Eye = Vec.Add(target, Z, width),
            Target = target,
            Up = Y,
            Width = width,
            Height = ClientHeight / (PixelsPerMeter * Shrink),
        };
    }

    /// <summary>The view that shows <paramref name="next"/>, given that this view shows <paramref name="current"/>.</summary>
    public ViewState With(Camera current, Camera next)
    {
        var target = next.Target!;
        var z = Vec.Unit(Vec.Sub(next.Eye!, target));
        var x = Vec.Unit(Vec.Cross(next.Up!, z));
        var y = Vec.Cross(z, x);
        var scale = Scale * current.Width / next.Width;
        return new ViewState
        {
            X = x, Y = y, Z = z, Scale = scale, Density = Density, ClientWidth = ClientWidth, ClientHeight = ClientHeight,
            Translation = new[] { -scale * Vec.Dot(x, target), -scale * Vec.Dot(y, target), -scale * Vec.Dot(z, target) },
        };
    }

    /// <summary>SOLIDWORKS MathTransform data for the orientation alone.</summary>
    public double[] Orientation => new[] { X[0], Y[0], Z[0], X[1], Y[1], Z[1], X[2], Y[2], Z[2], 0, 0, 0, 1, 0, 0, 0 };

    /// <summary>Client pixel of a model point, or null behind the eye.</summary>
    public (double X, double Y)? Project(double[] point)
    {
        var d = Vec.Sub(point, Target);
        var s = PixelsPerMeter;
        if (EyeDepth is { } eye && FocalDepth is { } focal)
        {
            var depth = eye - Vec.Dot(d, Z) * PixelsPerMeter;
            if (depth <= 1) return null;
            s *= focal / depth;
        }
        return (ClientWidth / 2.0 + Vec.Dot(d, X) * s, ClientHeight / 2.0 - Vec.Dot(d, Y) * s);
    }

    /// <summary>Ray through a client pixel. Orthographic rays start <paramref name="reach"/> meters in front of the target plane.</summary>
    public Ray Through(double px, double py, double reach)
    {
        var s = PixelsPerMeter * Shrink;
        var on = Vec.Add(Vec.Add(Target, X, (px - ClientWidth / 2.0) / s), Y, (ClientHeight / 2.0 - py) / s);
        if (EyeDepth is not { } eye)
            return new Ray { Origin = Vec.Add(on, Z, reach), Direction = new[] { -Z[0], -Z[1], -Z[2] } };
        var origin = Vec.Add(Target, Z, eye / PixelsPerMeter);
        return new Ray { Origin = origin, Direction = Vec.Unit(Vec.Sub(on, origin)) };
    }
}
