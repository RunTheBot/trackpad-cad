using System;
using System.Diagnostics;
using System.Net;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Threading;

namespace TrackPadCad.SolidWorksAddIn;

public sealed class Reply
{
    public Response Response = null!;
    public Frame Source = null!;
    public long SentTicks;
    public double AgeMs => (Stopwatch.GetTimestamp() - SentTicks) * 1000.0 / Stopwatch.Frequency;
}

/// <summary>Loopback I/O on a worker thread. SOLIDWORKS objects never leave the UI thread.</summary>
public sealed class Bridge : IDisposable
{
    const int FrameMs = 16, MaxFrameAgeMs = 250, RetryMs = 1000;
    readonly string _origin;
    readonly Action _replied;
    readonly object _gate = new();
    readonly AutoResetEvent _ready = new(false);
    readonly CancellationTokenSource _stop = new();
    readonly Thread _thread;
    Frame? _snapshot;
    long _snapshotTicks;
    Reply? _reply;
    /// <summary>The snapshot predates a camera that the UI thread is applying now.</summary>
    bool _outdated;

    /// <param name="replied">Called on the worker thread when a new camera is waiting.</param>
    public Bridge(Action replied, string origin = "http://127.0.0.1:17831")
    {
        _origin = origin;
        _replied = replied;
        _thread = new Thread(Run) { IsBackground = true, Name = "TrackPad CAD SOLIDWORKS" };
        _thread.Start();
    }

    public void Publish(Frame frame)
    {
        lock (_gate)
        {
            if (_snapshot is { } unsent) frame.Inherit(unsent);
            _snapshot = frame;
            _snapshotTicks = Stopwatch.GetTimestamp();
            _outdated = false;
        }
        _ready.Set();
    }

    public Reply? TakeReply()
    {
        lock (_gate)
        {
            var reply = _reply;
            _reply = null;
            _outdated |= reply?.Response.Camera is not null;
            return reply;
        }
    }

    void Run()
    {
        using var handler = new HttpClientHandler { UseProxy = false, UseCookies = false };
        using var http = new HttpClient(handler) { Timeout = TimeSpan.FromMilliseconds(400) };
        http.DefaultRequestHeaders.ExpectContinue = false;
        ServicePointManager.FindServicePoint(new Uri(_origin)).UseNagleAlgorithm = false;
        string? token = null, logged = null;
        while (!_stop.IsCancellationRequested)
        {
            _ready.WaitOne();
            if (_stop.IsCancellationRequested) return;
            Frame? frame;
            lock (_gate)
            {
                // A frame captured before the last reply was applied still holds the old camera. Sending it
                // would spend queued motion on an answer that the UI thread must then reject.
                if (_reply is not null || _outdated) continue;
                frame = _snapshot;
                _snapshot = null;
                if ((Stopwatch.GetTimestamp() - _snapshotTicks) * 1000 / Stopwatch.Frequency > MaxFrameAgeMs) frame = null;
            }
            if (frame is null) continue;
            try
            {
                token ??= Json.Read<SessionToken>(http.GetByteArrayAsync(_origin + "/api/session").GetAwaiter().GetResult()).Token;
                var sent = Stopwatch.GetTimestamp();
                using var request = new HttpRequestMessage(HttpMethod.Post, _origin + "/api/solidworks/frame") { Content = new ByteArrayContent(Json.Write(frame)) };
                request.Content.Headers.ContentType = new MediaTypeHeaderValue("application/json");
                request.Headers.TryAddWithoutValidation("Origin", _origin);
                request.Headers.TryAddWithoutValidation("x-trackpad-token", token);
                using var response = http.SendAsync(request, _stop.Token).GetAwaiter().GetResult();
                // The service answers 400 when one motion cannot be applied, such as a zoom past its limit.
                if (response.StatusCode != HttpStatusCode.BadRequest)
                {
                    response.EnsureSuccessStatusCode();
                    var body = Json.Read<Response>(response.Content.ReadAsByteArrayAsync().GetAwaiter().GetResult());
                    lock (_gate) _reply = new Reply { Response = body, Source = frame, SentTicks = sent };
                    if (body.Camera is not null) _replied();
                }
                logged = null;
                var elapsed = (int)((Stopwatch.GetTimestamp() - sent) * 1000 / Stopwatch.Frequency);
                if (_stop.Token.WaitHandle.WaitOne(Math.Max(0, FrameMs - elapsed))) return;
            }
            catch (Exception e)
            {
                if (_stop.IsCancellationRequested) return;
                // Normal whenever the desktop app is closed, so log a run of failures once.
                var message = e.GetBaseException().Message;
                if (message != logged) Log.Write("service unavailable: " + (logged = message));
                token = null;
                lock (_gate) { _reply = null; _snapshot = null; }
                if (_stop.Token.WaitHandle.WaitOne(RetryMs)) return;
            }
        }
    }

    public void Dispose()
    {
        _stop.Cancel();
        _ready.Set();
        _thread.Join(500);
    }
}
