namespace TrackPadCad.Inventor;

/// <summary>Toggle-key edge detection. Reads key state only; injects no input.</summary>
public sealed class Shortcuts
{
    public string ToggleKey { get; set; } = "F8";
    HashSet<string> _previous = new();

    public static int? KeyCode(string name)
    {
        if (name.Length == 1 && (char.IsAsciiLetterUpper(name[0]) || char.IsAsciiDigit(name[0]))) return name[0];
        if (name.Length > 1 && name[0] == 'F' && int.TryParse(name.AsSpan(1), out var n) && n is >= 1 and <= 24 && name == $"F{n}") return 0x6F + n;
        return null;
    }

    readonly Func<double> _clock;
    double? _controlAt, _lastTap;
    bool _controlClean;

    public Shortcuts(Func<double>? clock = null) =>
        _clock = clock ?? (() => (double)System.Diagnostics.Stopwatch.GetTimestamp() / System.Diagnostics.Stopwatch.Frequency);

    /// <summary>Toggle key edge, plus double-tap Control (pick) and Shift+double-tap Control (resume auto center).</summary>
    public (bool Toggle, bool Pick, bool Resume) Update(HashSet<string> keys, bool active, bool touching = false)
    {
        var now = _clock();
        var control = keys.Contains("Control");
        var wasControl = _previous.Contains("Control");
        var toggle = active && keys.Contains(ToggleKey) && !_previous.Contains(ToggleKey)
            && !keys.Overlaps(new[] { "Control", "Alt", "Meta", "Shift" });
        bool pick = false, resume = false;
        if (!active || touching) { _controlAt = _lastTap = null; _controlClean = false; }
        else if (control)
        {
            if (!wasControl) { _controlAt = now; _controlClean = true; }
            if (keys.Any(k => k is not ("Control" or "Shift"))) { _controlClean = false; _lastTap = null; }
        }
        else if (wasControl)
        {
            if (_controlClean && _controlAt is { } at && now - at < 0.35)
            {
                if (_lastTap is { } last && now - last < 0.4) { resume = keys.Contains("Shift"); pick = !resume; _lastTap = null; }
                else _lastTap = now;
            }
            _controlAt = null;
        }
        _previous = new HashSet<string>(keys);
        return (toggle, pick, resume);
    }
}
