using System.Runtime.InteropServices;
using Inv = Inventor;

namespace TrackPadCad.Inventor;

[ComVisible(true)]
[Guid("0D5B7C1A-8E24-4F6B-A9D3-5C7E2B418F60")]
public sealed class AddIn : Inv.ApplicationAddInServer
{
    Host? _host;
    System.Windows.Forms.Timer? _timer;

    public void Activate(Inv.ApplicationAddInSite site, bool firstTime)
    {
        Log.Write("Activate called");
        try
        {
            _host = new Host(site.Application);
            // WinForms timers tick on the creating thread, which is Inventor's UI thread.
            _timer = new System.Windows.Forms.Timer { Interval = 16 };
            _timer.Tick += (_, _) => _host?.Tick();
            _timer.Start();
            Log.Write("Activate finished");
        }
        catch (Exception e) { Log.Write("Activate failed: " + e); throw; }
    }

    public void Deactivate()
    {
        Log.Write("Deactivate called");
        _timer?.Stop();
        _timer?.Dispose();
        _timer = null;
        _host?.Dispose();
        _host = null;
    }

    public void ExecuteCommand(int commandId) { }
    public object? Automation => null;
}
