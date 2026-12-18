using System;
using System.IO;
using System.Runtime.Serialization;
using System.Runtime.Serialization.Json;

namespace TrackPadCad.SolidWorksAddIn;

/// <summary>Camera as exchanged with the desktop app. Meters.</summary>
[DataContract]
public sealed class Camera
{
    [DataMember(Name = "eye")] public double[]? Eye;
    [DataMember(Name = "target")] public double[]? Target;
    [DataMember(Name = "up")] public double[]? Up;
    [DataMember(Name = "width")] public double Width;
    [DataMember(Name = "height")] public double Height;
    [DataMember(Name = "perspective")] public bool Perspective;

    /// <summary>Same view, within a ten-thousandth of the visible width.</summary>
    public static bool Same(Camera a, Camera b)
    {
        static bool Near(double[] p, double[] q, double tolerance) => Vec.Length(Vec.Sub(p, q)) <= tolerance;
        var size = 1e-4 * b.Width;
        return Math.Abs(a.Width - b.Width) <= size && Math.Abs(a.Height - b.Height) <= size
            && Near(a.Target!, b.Target!, size) && Near(a.Eye!, b.Eye!, size) && Near(a.Up!, b.Up!, 1e-4);
    }
}

[DataContract]
public sealed class Frame
{
    [DataMember(Name = "session")] public string Session = "";
    [DataMember(Name = "context")] public string Context = "";
    [DataMember(Name = "active")] public bool Active;
    [DataMember(Name = "shift")] public bool Shift;
    [DataMember(Name = "sketch")] public bool Sketch;
    [DataMember(Name = "toggle")] public bool Toggle;
    [DataMember(Name = "resumeAuto")] public bool ResumeAuto;
    [DataMember(Name = "camera")] public Camera? Camera;
    [DataMember(Name = "pick")] public double[]? Pick;
    [DataMember(Name = "centerChecked")] public bool CenterChecked;
    [DataMember(Name = "center")] public double[]? Center;

    /// <summary>Keep one-shot events from a frame that this one replaces before it was sent.</summary>
    public void Inherit(Frame unsent)
    {
        if (!Active || unsent.Context != Context) return;
        Toggle |= unsent.Toggle;
        ResumeAuto |= unsent.ResumeAuto && Pick is null;
        if (!ResumeAuto) Pick ??= unsent.Pick;
        if (!CenterChecked && unsent.CenterChecked) { CenterChecked = true; Center = unsent.Center; }
    }
}

[DataContract]
public sealed class Response
{
    [DataMember(Name = "camera")] public Camera? Camera;
    [DataMember(Name = "contactsDown")] public bool ContactsDown;
    [DataMember(Name = "toggleKey")] public string? ToggleKey;
    [DataMember(Name = "orbitPoint")] public double[]? OrbitPoint;
}

[DataContract]
public sealed class SessionToken
{
    [DataMember(Name = "token")] public string? Token;
}

static class Json
{
    public static byte[] Write<T>(T value)
    {
        using var stream = new MemoryStream();
        new DataContractJsonSerializer(typeof(T)).WriteObject(stream, value);
        return stream.ToArray();
    }

    public static T Read<T>(byte[] bytes)
    {
        using var stream = new MemoryStream(bytes);
        return (T)new DataContractJsonSerializer(typeof(T)).ReadObject(stream);
    }
}
