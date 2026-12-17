using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Runtime.InteropServices;

namespace TrackPadCad.SolidWorksAddIn;

/// <summary>Visible bodies of a part or assembly, for ray casts. Bounding boxes keep most SOLIDWORKS calls away.</summary>
public sealed class Scene
{
    const int AllBodies = -1;
    static readonly TimeSpan CastBudget = TimeSpan.FromMilliseconds(40);

    sealed class Body
    {
        public DispatchWrapper Handle = null!;
        public double[] Box = null!;
    }

    sealed class Item
    {
        /// <summary>Null for the bodies of a part document, which are already in document space.</summary>
        public IComponent2? Component;
        public double[]? Transform;
        public double[] Box = null!;
        public List<Body>? Bodies;
    }

    readonly IModelDoc2 _document;
    readonly List<Item> _items = new();
    readonly double[]? _box;

    public Scene(IModelDoc2 document)
    {
        _document = document;
        if (document is IPartDoc part)
        {
            var bodies = Bodies(part.GetBodies2(AllBodies, true));
            if (bodies.Count > 0) _items.Add(new Item { Bodies = bodies, Box = bodies.Select(b => b.Box).Aggregate(Union) });
        }
        else if (document is IAssemblyDoc assembly)
            foreach (var entry in assembly.GetComponents(false) as object[] ?? Array.Empty<object>())
            {
                var component = (IComponent2)entry;
                if (component.IsSuppressed() || component.IsHidden(true)) continue;
                if (component.GetBox(false, false) is not double[] { Length: 6 } box) continue;
                if (component.Transform2?.ArrayData is not double[] transform) continue;
                _items.Add(new Item { Component = component, Transform = transform, Box = box });
            }
        if (_items.Count > 0) _box = _items.Select(i => i.Box).Aggregate(Union);
    }

    static List<Body> Bodies(object? found)
    {
        var bodies = new List<Body>();
        foreach (var entry in found as object[] ?? Array.Empty<object>())
            if (entry is IBody2 body && body.Visible && body.GetBodyBox() is double[] { Length: 6 } box)
                bodies.Add(new Body { Handle = new DispatchWrapper(entry), Box = box });
        return bodies;
    }

    static double[] Union(double[] a, double[] b) => new[]
    {
        Math.Min(a[0], b[0]), Math.Min(a[1], b[1]), Math.Min(a[2], b[2]),
        Math.Max(a[3], b[3]), Math.Max(a[4], b[4]), Math.Max(a[5], b[5]),
    };

    static double[] Middle(double[] b) => new[] { (b[0] + b[3]) / 2, (b[1] + b[4]) / 2, (b[2] + b[5]) / 2 };

    /// <summary>A distance from <paramref name="point"/> that is outside the model in every direction.</summary>
    public double Reach(double[] point) => _box is not { } b ? 1
        : Vec.Length(Vec.Sub(Middle(b), point)) + Vec.Length(new[] { b[3] - b[0], b[4] - b[1], b[5] - b[2] }) + 1e-3;

    /// <summary>Distance along the ray to the box, or null for a miss. Boxes can be slightly tight, so pad them.</summary>
    public static double? Enter(double[] box, Ray ray)
    {
        var pad = 1e-6 + 1e-3 * Math.Max(box[3] - box[0], Math.Max(box[4] - box[1], box[5] - box[2]));
        double near = 0, far = double.MaxValue;
        for (var i = 0; i < 3; i++)
        {
            double low = box[i] - pad - ray.Origin[i], high = box[i + 3] + pad - ray.Origin[i], d = ray.Direction[i];
            if (Math.Abs(d) < 1e-12)
            {
                if (low > 0 || high < 0) return null;
                continue;
            }
            near = Math.Max(near, Math.Min(low / d, high / d));
            far = Math.Min(far, Math.Max(low / d, high / d));
        }
        return near <= far ? near : null;
    }

    /// <summary>MathTransform data maps p to scale * p * R + t. This is the inverse for a ray; lengths along the ray divide by scale.</summary>
    public static Ray ToLocal(Ray ray, double[] t)
    {
        double[] Rotate(double[] v) => new[]
        {
            v[0] * t[0] + v[1] * t[1] + v[2] * t[2],
            v[0] * t[3] + v[1] * t[4] + v[2] * t[5],
            v[0] * t[6] + v[1] * t[7] + v[2] * t[8],
        };
        var p = Rotate(new[] { ray.Origin[0] - t[9], ray.Origin[1] - t[10], ray.Origin[2] - t[11] });
        return new Ray { Origin = new[] { p[0] / t[12], p[1] / t[12], p[2] / t[12] }, Direction = Rotate(ray.Direction) };
    }

    /// <summary>Nearest visible surface along the ray, or null. Stops after a short budget so a huge assembly cannot stall the UI.</summary>
    public double[]? Cast(Ray ray)
    {
        var clock = Stopwatch.StartNew();
        var best = double.MaxValue;
        var candidates = _items.Select(item => (Item: item, At: Enter(item.Box, ray))).Where(c => c.At is not null).OrderBy(c => c.At);
        foreach (var (item, at) in candidates)
        {
            if (at > best || clock.Elapsed > CastBudget) break;
            item.Bodies ??= Bodies(item.Component!.GetBodies3(AllBodies, out _));
            var scale = item.Transform is { } t ? t[12] : 1;
            var local = item.Transform is null ? ray : ToLocal(ray, item.Transform);
            var bodies = item.Bodies.Where(b => Enter(b.Box, local) is { } near && near * scale < best).Select(b => b.Handle).ToArray();
            if (bodies.Length == 0 || _document.RayIntersections(bodies, local.Origin, local.Direction, 0, 0, 0) <= 0) continue;
            // Six numbers per hit: body index, ray index, hit type, x, y, z.
            if (_document.GetRayIntersectionsPoints() is not double[] points) continue;
            for (var i = 0; i + 5 < points.Length; i += 6)
            {
                var along = scale * Vec.Dot(Vec.Sub(new[] { points[i + 3], points[i + 4], points[i + 5] }, local.Origin), local.Direction);
                if (along > 0 && along < best) best = along;
            }
        }
        return best < double.MaxValue ? Vec.Add(ray.Origin, ray.Direction, best) : null;
    }

    /// <summary>
    /// What the view is centered on: the surface at the viewport center, else the hit nearest to it on a 5x5 grid over
    /// the central 40%, else the point on the view axis level with the middle of the model.
    /// </summary>
    public double[]? CastCenter(ViewState view)
    {
        if (_box is null) return null;
        var clock = Stopwatch.StartNew();
        var target = view.Target;
        var reach = Reach(target);
        double w = view.ClientWidth, h = view.ClientHeight;
        var offsets = from i in Enumerable.Range(-2, 5)
                      from j in Enumerable.Range(-2, 5)
                      let x = 0.1 * i * w
                      let y = 0.1 * j * h
                      orderby x * x + y * y
                      select (X: x, Y: y);
        foreach (var offset in offsets)
        {
            if (Cast(view.Through(w / 2 + offset.X, h / 2 + offset.Y, reach)) is { } hit) return hit;
            if (clock.Elapsed > CastBudget) break;
        }
        return Vec.Add(target, view.Z, Vec.Dot(Vec.Sub(Middle(_box), target), view.Z));
    }
}
