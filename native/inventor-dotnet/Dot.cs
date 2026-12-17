using Inv = Inventor;

namespace TrackPadCad.Inventor;

/// <summary>Orbit-point marker: non-transacting client graphics, so the document is not dirtied and undo is untouched.</summary>
sealed class Dot
{
    const string Id = "{0D5B7C1A-8E24-4F6B-A9D3-5C7E2B418F60}.orbit";
    Inv.Document? _document;
    Inv.GraphicsDataSets? _data;
    Inv.ClientGraphics? _graphics;
    Inv.GraphicsCoordinateSet? _coords;
    double[]? _at;
    readonly Inv.Application _app;

    public Dot(Inv.Application app) => _app = app;

    public void Show(Inv.Document document, double[] point)
    {
        if (!ReferenceEquals(_document, document)) Clear();
        if (_at is not null && _at.AsSpan().SequenceEqual(point)) return;
        // Overwriting a coordinate in place does not redraw, so rebuild the graphics for each new point.
        if (_graphics is not null) Clear(update: false);
        var p = _app.TransientGeometry.CreatePoint(point[0], point[1], point[2]);
        if (_graphics is null)
        {
            RemoveStale(document);
            _data = document.NonTransactingGraphicsDataSetsCollection.Add(Id);
            _coords = _data.CreateCoordinateSet(1);
            _coords.Add(1, p);
            _graphics = document.NonTransactingClientGraphicsCollection.Add(Id);
            var point2 = _graphics.AddNode(1).AddPointGraphics();
            point2.CoordinateSet = _coords;
            point2.PointRenderStyle = Inv.PointRenderStyleEnum.kFilledCirclePointStyle;
            point2.BurnThrough = true;
            _document = document;
        }
        _at = point;
        _app.ActiveView.Update();
    }

    // A crash or an aborted rebuild can leave an entry with our fixed id, which would make Add throw forever.
    static void RemoveStale(Inv.Document document)
    {
        try { document.NonTransactingClientGraphicsCollection[Id].Delete(); } catch { }
        try { document.NonTransactingGraphicsDataSetsCollection[Id].Delete(); } catch { }
    }

    public void Clear(bool update = true)
    {
        if (_graphics is null && _data is null) return;
        var document = _document;
        try { _graphics?.Delete(); } catch (Exception e) { Log.Write("dot clear: " + e.Message); }
        try { _data?.Delete(); } catch (Exception e) { Log.Write("dot clear: " + e.Message); }
        _graphics = null; _data = null; _coords = null; _document = null; _at = null;
        try { if (update && document is not null) _app.ActiveView.Update(); } catch { }
    }
}
