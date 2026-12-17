using System;
using System.Runtime.InteropServices;

namespace TrackPadCad.SolidWorksAddIn;

/// <summary>COM entry point. The class id and name must match src/solidworks.rs, which registers them.</summary>
[ComVisible(true)]
[Guid("6E1F0B52-3C7D-4A94-8B6E-92D4A7C31F08")]
[ClassInterface(ClassInterfaceType.None)]
public sealed class AddIn : ISwAddin
{
    Host? _host;

    public bool ConnectToSW(object ThisSW, int Cookie)
    {
        try
        {
            _host = new Host((ISldWorks)ThisSW);
            Log.Write("connected");
            return true;
        }
        catch (Exception e)
        {
            Log.Write("connect failed: " + e);
            return false;
        }
    }

    public bool DisconnectFromSW()
    {
        try { _host?.Dispose(); }
        catch (Exception e) { Log.Write("disconnect failed: " + e); }
        _host = null;
        Log.Write("disconnected");
        return true;
    }
}
