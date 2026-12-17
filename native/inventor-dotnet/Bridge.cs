using System.Diagnostics;
using System.Net.Http.Json;
using System.Text.Json;

namespace TrackPadCad.Inventor;

public sealed record Reply(Response Response, Frame Source, long SentTicks);

/// <summary>Loopback I/O on a worker thread. Inventor API objects never leave the UI thread.</summary>
public sealed class Bridge : IDisposable
{
    static readonly JsonSerializerOptions Json = new(JsonSerializerDefaults.Web);
    readonly string _origin;
    readonly object _gate = new();
    readonly ManualResetEventSlim _ready = new();
    readonly CancellationTokenSource _stop = new();
    readonly Thread _thread;
    Frame? _snapshot;
    DateTime _snapshotAt;
    Reply? _reply;

    public Bridge(string origin = "http://127.0.0.1:17831")
    {
        _origin = origin;
        _thread = new Thread(Run) { IsBackground = true, Name = "TrackPad CAD Inventor" };
        _thread.Start();
    }

    public void Publish(Frame frame)
    {
        lock (_gate)
        {
            // A toggle press must survive being overwritten before it is sent.
            if (_snapshot is { Toggle: true }) frame.Toggle = true;
            _snapshot = frame;
            _snapshotAt = DateTime.UtcNow;
        }
        _ready.Set();
    }

    public Reply? TakeReply()
    {
        lock (_gate) { var r = _reply; _reply = null; return r; }
    }

    void Run()
    {
        using var http = new HttpClient { Timeout = TimeSpan.FromMilliseconds(400) };
        string? token = null;
        while (!_stop.IsCancellationRequested)
        {
            try
            {
                _ready.Wait(_stop.Token);
                _ready.Reset();
                Frame? frame;
                lock (_gate)
                {
                    frame = _snapshot;
                    // Never replay a frame that sat through a reconnect delay.
                    if (frame is not null && DateTime.UtcNow - _snapshotAt > TimeSpan.FromMilliseconds(250)) frame = null;
                    _snapshot = null;
                }
                if (frame is null) continue;
                token ??= JsonDocument.Parse(http.GetStringAsync(_origin + "/api/session", _stop.Token).GetAwaiter().GetResult())
                    .RootElement.GetProperty("token").GetString();
                var sent = Stopwatch.GetTimestamp();
                using var request = new HttpRequestMessage(HttpMethod.Post, _origin + "/api/inventor/frame") { Content = JsonContent.Create(frame, options: Json) };
                request.Headers.Add("Origin", _origin);
                request.Headers.Add("x-trackpad-token", token);
                using var response = http.Send(request, _stop.Token);
                response.EnsureSuccessStatusCode();
                var body = response.Content.ReadFromJsonAsync<Response>(Json, _stop.Token).GetAwaiter().GetResult();
                if (body is not null) lock (_gate) _reply = new Reply(body, frame, sent);
                // About 60 updates per second.
                _stop.Token.WaitHandle.WaitOne(Math.Max(0, 16 - (int)((Stopwatch.GetTimestamp() - sent) * 1000 / Stopwatch.Frequency)));
            }
            catch (OperationCanceledException) { return; }
            catch (Exception)
            {
                token = null;
                lock (_gate) { _reply = null; _snapshot = null; }
                if (_stop.Token.WaitHandle.WaitOne(1000)) return;
            }
        }
    }

    public void Dispose()
    {
        _stop.Cancel();
        _ready.Set();
        _thread.Join(1500);
    }
}
