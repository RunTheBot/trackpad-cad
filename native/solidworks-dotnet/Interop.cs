using System;
using System.Runtime.InteropServices;

namespace TrackPadCad.SolidWorksAddIn;

// The few SOLIDWORKS API members this add-in uses, declared here so that it builds on a machine without
// SOLIDWORKS, such as a CI runner. Calls go through IDispatch by member id, so the declarations do not
// depend on member order. To use another member, copy its DispId from SolidWorks.Interop.sldworks.dll.

[ComImport, Guid("83A33D22-27C5-11CE-BFD4-00400513BB57"), InterfaceType(ComInterfaceType.InterfaceIsIDispatch)]
public interface ISldWorks
{
    [DispId(1)] object? ActiveDoc { [return: MarshalAs(UnmanagedType.IDispatch)] get; }
    [DispId(132)][return: MarshalAs(UnmanagedType.IDispatch)] object GetMathUtility();
}

[ComImport, Guid("B90793FB-EF3D-4B80-A5C4-99959CDB6CEB"), InterfaceType(ComInterfaceType.InterfaceIsIDispatch)]
public interface IModelDoc2
{
    [DispId(65538)] object? ActiveView { [return: MarshalAs(UnmanagedType.IDispatch)] get; }
    [DispId(65609)] int GetType();
    [DispId(66008)] int RayIntersections([MarshalAs(UnmanagedType.Struct)] object bodies, [MarshalAs(UnmanagedType.Struct)] object basePoints, [MarshalAs(UnmanagedType.Struct)] object vectors, int options, double hitRadius, double offset);
    [DispId(66010)][return: MarshalAs(UnmanagedType.Struct)] object? GetRayIntersectionsPoints();
    [DispId(66054)][return: MarshalAs(UnmanagedType.IDispatch)] object? GetActiveSketch2();
}

[ComImport, Guid("83A33D32-27C5-11CE-BFD4-00400513BB57"), InterfaceType(ComInterfaceType.InterfaceIsIDispatch)]
public interface IPartDoc
{
    [DispId(132)][return: MarshalAs(UnmanagedType.Struct)] object? GetBodies2(int bodyType, bool visibleOnly);
}

[ComImport, Guid("83A33D35-27C5-11CE-BFD4-00400513BB57"), InterfaceType(ComInterfaceType.InterfaceIsIDispatch)]
public interface IAssemblyDoc
{
    [DispId(118)][return: MarshalAs(UnmanagedType.Struct)] object? GetComponents(bool topLevelOnly);
}

[ComImport, Guid("655D6F2A-5441-45D1-8CBA-D35FB26988E4"), InterfaceType(ComInterfaceType.InterfaceIsIDispatch)]
public interface IComponent2
{
    [DispId(18)][return: MarshalAs(UnmanagedType.Struct)] object? GetBox(bool includeRefPlanes, bool includeSketches);
    [DispId(26)] bool IsSuppressed();
    [DispId(28)] bool IsHidden(bool considerSuppressed);
    [DispId(78)] IMathTransform? Transform2 { get; }
    [DispId(124)][return: MarshalAs(UnmanagedType.Struct)] object? GetBodies3(int bodyType, [MarshalAs(UnmanagedType.Struct)] out object? bodiesInfo);
}

[ComImport, Guid("3A075BFD-9962-4431-8321-7AF4903C55AD"), InterfaceType(ComInterfaceType.InterfaceIsIDispatch)]
public interface IBody2
{
    [DispId(112)][return: MarshalAs(UnmanagedType.Struct)] object? GetBodyBox();
    [DispId(117)] bool Visible { get; }
}

[ComImport, Guid("83A33D4C-27C5-11CE-BFD4-00400513BB57"), InterfaceType(ComInterfaceType.InterfaceIsIDispatch)]
public interface IModelView
{
    [DispId(13)] bool HasPerspective();
    [DispId(14)][return: MarshalAs(UnmanagedType.Struct)] object? GetEyePoint();
    [DispId(16)] double GetViewPlaneDistance();
    [DispId(47)] double Scale2 { get; set; }
    [DispId(51)] IMathTransform Transform { get; }
    [DispId(52)] IMathTransform Orientation3 { get; set; }
    [DispId(53)] IMathVector Translation3 { get; set; }
    [DispId(59)] bool EnableGraphicsUpdate { get; set; }
    [DispId(60)] object? Camera { [return: MarshalAs(UnmanagedType.IDispatch)] get; }
    [DispId(67)] long GetViewHWndx64();
    [DispId(72)] void GraphicsRedraw([MarshalAs(UnmanagedType.Struct)] object? rect);
}

[ComImport, Guid("F7D97F80-162E-11D4-AEAB-00C04FA0AC51"), InterfaceType(ComInterfaceType.InterfaceIsIDispatch)]
public interface IMathUtility
{
    [DispId(1)][return: MarshalAs(UnmanagedType.IDispatch)] object CreateTransform([MarshalAs(UnmanagedType.Struct)] object data);
    [DispId(7)][return: MarshalAs(UnmanagedType.IDispatch)] object CreateVector([MarshalAs(UnmanagedType.Struct)] object data);
}

[ComImport, Guid("F7D97F82-162E-11D4-AEAB-00C04FA0AC51"), InterfaceType(ComInterfaceType.InterfaceIsIDispatch)]
public interface IMathTransform
{
    [DispId(3)] object ArrayData { [return: MarshalAs(UnmanagedType.Struct)] get; }
}

[ComImport, Guid("F7D97F86-162E-11D4-AEAB-00C04FA0AC51"), InterfaceType(ComInterfaceType.InterfaceIsIDispatch)]
public interface IMathVector
{
    [DispId(3)] object ArrayData { [return: MarshalAs(UnmanagedType.Struct)] get; }
}

/// <summary>Called by SOLIDWORKS through its vtable: the members and their order must not change.</summary>
[ComImport, Guid("DA306A0D-EAC5-4406-8610-B1DA805D9270"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface ISwAddin
{
    bool ConnectToSW([MarshalAs(UnmanagedType.IDispatch)] object ThisSW, int Cookie);
    bool DisconnectFromSW();
}
