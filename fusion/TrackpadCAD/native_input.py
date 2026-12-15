"""Read foreground state, pointer and shortcuts. No injected input or global hooks."""
import ctypes
import os
import sys
import time


class Shortcuts:
    def __init__(self):
        self.toggle_key = "F8"
        self.previous = set()
        self.control_at = None
        self.control_clean = False
        self.last_tap = None

    def update(self, keys, active, now=None, touching=False):
        now = time.monotonic() if now is None else now
        control = "Control" in keys
        was_control = "Control" in self.previous
        toggle = active and self.toggle_key in keys and self.toggle_key not in self.previous and not keys.intersection({"Control", "Alt", "Meta", "Shift"})
        pick = resume = False
        if not active or touching:
            self.control_at = self.last_tap = None
            self.control_clean = False
        elif control:
            if not was_control:
                self.control_at = now
                self.control_clean = True
            if keys - {"Control", "Shift"}:
                self.control_clean = False
                self.last_tap = None
        elif was_control:
            if self.control_clean and self.control_at is not None and now - self.control_at < 0.35:
                if self.last_tap is not None and now - self.last_tap < 0.4:
                    resume = "Shift" in keys
                    pick = not resume
                    self.last_tap = None
                else:
                    self.last_tap = now
            self.control_at = None
        self.previous = set(keys)
        return toggle, pick, resume


if sys.platform == "win32":
    from ctypes import wintypes
    _user = ctypes.WinDLL("user32", use_last_error=True)
    _user.GetForegroundWindow.restype = wintypes.HWND
    _user.WindowFromPoint.argtypes = [wintypes.POINT]
    _user.WindowFromPoint.restype = wintypes.HWND
    _user.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
    _user.GetCursorPos.argtypes = [ctypes.POINTER(wintypes.POINT)]
    _user.GetAsyncKeyState.argtypes = [ctypes.c_int]
    _user.GetAsyncKeyState.restype = ctypes.c_short
    _user.GetAncestor.argtypes = [wintypes.HWND, wintypes.UINT]
    _user.GetAncestor.restype = wintypes.HWND
    _codes = {"Shift": 0x10, "Control": 0x11, "Alt": 0x12, "Meta": 0x5B}
    _codes.update({chr(i): i for i in range(0x30, 0x5B)})
    _codes.update({"F%s" % (i + 1): 0x70 + i for i in range(24)})
    _known = set(_codes.values()) | set(range(0xA0, 0xA6)) | {0x5C}
    _codes.update({"Key%s" % code: code for code in range(8, 256) if code not in _known})

    def read():
        point, pid = wintypes.POINT(), wintypes.DWORD()
        if not _user.GetCursorPos(ctypes.byref(point)):
            return False, (0, 0), set()
        foreground = _user.GetForegroundWindow()
        _user.GetWindowThreadProcessId(foreground, ctypes.byref(pid))
        under_pointer = _user.WindowFromPoint(point)
        active = pid.value == os.getpid() and _user.GetAncestor(under_pointer, 2) == foreground
        keys = {name for name, code in _codes.items() if _user.GetAsyncKeyState(code) & 0x8000}
        return active, (point.x, point.y), keys

elif sys.platform == "darwin":
    class _Point(ctypes.Structure):
        _fields_ = [("x", ctypes.c_double), ("y", ctypes.c_double)]
    _cg = ctypes.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
    _cf = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
    _objc = ctypes.CDLL("/usr/lib/libobjc.A.dylib")
    _objc.objc_getClass.argtypes = [ctypes.c_char_p]
    _objc.objc_getClass.restype = ctypes.c_void_p
    _objc.sel_registerName.argtypes = [ctypes.c_char_p]
    _objc.sel_registerName.restype = ctypes.c_void_p
    _send_id = ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p)(("objc_msgSend", _objc))
    _send_bool = ctypes.CFUNCTYPE(ctypes.c_bool, ctypes.c_void_p, ctypes.c_void_p)(("objc_msgSend", _objc))
    _cg.CGEventCreate.argtypes = [ctypes.c_void_p]
    _cg.CGEventCreate.restype = ctypes.c_void_p
    _cg.CGEventGetLocation.argtypes = [ctypes.c_void_p]
    _cg.CGEventGetLocation.restype = _Point
    _cg.CGEventSourceKeyState.argtypes = [ctypes.c_int, ctypes.c_ushort]
    _cg.CGEventSourceKeyState.restype = ctypes.c_bool
    _cf.CFRelease.argtypes = [ctypes.c_void_p]
    _codes = {"Shift":56, "Control":59, "Alt":58, "Meta":55,
              **dict(zip("ABCDEFGHIJKLMNOPQRSTUVWXYZ", [0,11,8,2,14,3,5,4,34,38,40,37,46,45,31,35,12,15,1,17,32,9,13,7,16,6])),
              **{"F%s" % (i+1): code for i,code in enumerate([122,120,99,118,96,97,98,100,101,109,103,111,105,107,113,106,64,79,80,90])}}

    def read():
        app = _send_id(_objc.objc_getClass(b"NSApplication"), _objc.sel_registerName(b"sharedApplication"))
        active = _send_bool(app, _objc.sel_registerName(b"isActive"))
        event = _cg.CGEventCreate(None)
        if not event:
            return False, (0, 0), set()
        point = _cg.CGEventGetLocation(event)
        _cf.CFRelease(event)
        keys = {name for name, code in _codes.items() if _cg.CGEventSourceKeyState(1, code)}
        return active, (point.x, point.y), keys
else:
    def read():
        return False, (0, 0), set()
