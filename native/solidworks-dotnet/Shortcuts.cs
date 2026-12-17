using System;
using System.Globalization;

namespace TrackPadCad.SolidWorksAddIn;

/// <summary>Key state for one tick. Other is any key or mouse button besides Control and Shift.</summary>
public struct Keys
{
    public bool Control, Shift, Alt, Meta, Toggle, Other;
}

/// <summary>Toggle key edge, double-tap Control (pick) and Shift + double-tap Control (resume auto center).</summary>
public sealed class Shortcuts
{
    const double TapSeconds = 0.35, GapSeconds = 0.4;
    readonly Func<double> _clock;
    Keys _previous;
    double? _controlAt, _lastTap;
    bool _clean;

    public Shortcuts(Func<double>? clock = null) =>
        _clock = clock ?? (() => (double)System.Diagnostics.Stopwatch.GetTimestamp() / System.Diagnostics.Stopwatch.Frequency);

    /// <summary>Virtual key for a toggle-key name: A-Z, 0-9 or F1-F24.</summary>
    public static int? KeyCode(string name)
    {
        if (name.Length == 1 && name[0] is (>= 'A' and <= 'Z') or (>= '0' and <= '9')) return name[0];
        if (name.Length > 1 && name[0] == 'F' && int.TryParse(name.Substring(1), NumberStyles.None, CultureInfo.InvariantCulture, out var n)
            && n is >= 1 and <= 24) return 0x6F + n;
        return null;
    }

    public (bool Toggle, bool Pick, bool Resume) Update(Keys keys, bool active, bool touching)
    {
        var now = _clock();
        var toggle = active && keys.Toggle && !_previous.Toggle && !keys.Control && !keys.Alt && !keys.Meta && !keys.Shift;
        bool pick = false, resume = false;
        // Any other key or a click between the taps means Control was used for something else.
        if (!active || touching || keys.Other) { _controlAt = _lastTap = null; _clean = false; }
        else if (keys.Control)
        {
            if (!_previous.Control) { _controlAt = now; _clean = true; }
        }
        else if (_previous.Control)
        {
            if (_clean && _controlAt is { } at && now - at < TapSeconds)
            {
                if (_lastTap is { } last && now - last < GapSeconds) { resume = keys.Shift; pick = !resume; _lastTap = null; }
                else _lastTap = now;
            }
            _controlAt = null;
        }
        _previous = keys;
        return (toggle, pick, resume);
    }
}
