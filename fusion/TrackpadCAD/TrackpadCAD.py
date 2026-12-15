"""Fusion API adapter. Run from Utilities > Scripts and Add-Ins > Add-Ins."""
import time
import traceback
import uuid
import adsk.core
import adsk.fusion
from .bridge import Bridge
from .native_input import Shortcuts, read

_EVENT = "app.trackpadcad.fusion.frame.v1"
_app = None
_bridge = None
_event = None
_handler = None
_document_handler = None
_session = None
_context = 0
_shortcuts = None
_touching = False


def _array(point):
    return [point.x, point.y, point.z]


def _camera(viewport):
    camera = viewport.camera
    perspective = camera.cameraType != adsk.core.CameraTypes.OrthographicCameraType
    if not perspective:
        ok, width, height = camera.getExtents()
        if not ok:
            raise RuntimeError("Cannot read Fusion camera extents")
    else:
        # Measure the visible span on the target plane. This avoids guessing
        # Fusion's field-of-view convention or the viewport's aspect ratio.
        direction = camera.eye.vectorTo(camera.target)
        distance = direction.length
        direction.normalize()
        def plane(x, y):
            point = viewport.viewToModelSpace(adsk.core.Point2D.create(x, y))
            ray = camera.eye.vectorTo(point)
            ray.scaleBy(distance / ray.dotProduct(direction))
            point = camera.eye.copy()
            point.translateBy(ray)
            return point
        center = plane(viewport.width / 2, viewport.height / 2)
        width = 2 * center.distanceTo(plane(0, viewport.height / 2))
        height = 2 * center.distanceTo(plane(viewport.width / 2, 0))
    return {"eye": _array(camera.eye), "target": _array(camera.target),
            "up": _array(camera.upVector), "width": width, "height": height,
            "perspective": perspective}


def _cursor(viewport):
    foreground, position, keys = read()
    point = viewport.screenToView(adsk.core.Point2D.create(*position)) if foreground else None
    active = point is not None and 0 <= point.x < viewport.width and 0 <= point.y < viewport.height
    return active, point, keys


def _pick(viewport, point):
    design = adsk.fusion.Design.cast(_app.activeProduct)
    if not design:
        return None
    camera = viewport.camera
    point = viewport.viewToModelSpace(point)
    direction = camera.eye.vectorTo(camera.target)
    direction.normalize()
    if camera.cameraType != adsk.core.CameraTypes.OrthographicCameraType:
        direction = camera.eye.vectorTo(point)
        direction.normalize()
        origin = camera.eye
    else:
        bounds = design.rootComponent.boundingBox
        reach = max(camera.eye.distanceTo(camera.target), bounds.minPoint.distanceTo(bounds.maxPoint), 1.) * 2
        back = direction.copy()
        back.scaleBy(-reach)
        origin = point.copy()
        origin.translateBy(back)
    hits = adsk.core.ObjectCollection.create()
    design.rootComponent.findBRepUsingRay(origin, direction,
        adsk.fusion.BRepEntityTypes.BRepFaceEntityType, -1., True, hits)
    return _array(hits.item(0)) if hits.count else None


def _same_camera(current, source):
    if current["perspective"] != source["perspective"]:
        return False
    for key in ("eye", "target", "up"):
        if any(abs(a-b) > 1e-7 * max(1., abs(a), abs(b)) for a,b in zip(current[key], source[key])):
            return False
    return all(abs(current[k]-source[k]) < 1e-7 * max(1., abs(source[k])) for k in ("width", "height"))


def _apply(viewport, value):
    camera = viewport.camera
    camera.isSmoothTransition = False
    camera.isFitView = False
    camera.eye = adsk.core.Point3D.create(*value["eye"])
    camera.target = adsk.core.Point3D.create(*value["target"])
    camera.upVector = adsk.core.Vector3D.create(*value["up"])
    if not value["perspective"]:
        if not camera.setExtents(value["width"], value["height"]):
            raise RuntimeError("Cannot set Fusion camera extents")
    viewport.camera = camera
    viewport.refresh()


class FrameHandler(adsk.core.CustomEventHandler):
    def notify(self, args):
        global _touching
        if not _bridge or _bridge.stop_event.is_set():
            return
        frame = {"session": _session, "context": str(_context), "active": False,
                 "shift": False, "toggle": False, "resumeAuto": False, "camera": None, "pick": None}
        try:
            viewport = _app.activeViewport
            document = _app.activeDocument
            reply = _bridge.take_reply()
            if viewport and document:
                active, point, keys = _cursor(viewport)
                # A dialog or another window never receives camera motion.
                active = active and _app.userInterface.isUIEnabled
                context = "%s:%s" % (_context, document.name)
                current = _camera(viewport) if active else None
                if reply:
                    result, source, sent = reply
                    _touching = result.get("contactsDown", False)
                    _shortcuts.toggle_key = result.get("toggleKey", "F8")
                    camera = result.get("camera")
                    if (camera and _touching and active and source["context"] == context and
                            time.monotonic() - sent < 0.1 and source.get("camera") and
                            _same_camera(current, source["camera"])):
                        _apply(viewport, camera)
                        current = _camera(viewport)
                toggle, pick, resume = _shortcuts.update(keys, active, touching=_touching)
                frame.update(context=context, active=active, shift="Shift" in keys,
                             toggle=toggle, resumeAuto=resume, camera=current,
                             pick=_pick(viewport, point) if pick else None)
        except Exception:
            _app.log("TrackPad CAD: " + traceback.format_exc())
        finally:
            _bridge.publish(frame)


class DocumentHandler(adsk.core.DocumentEventHandler):
    def notify(self, args):
        global _context
        _context += 1


def run(context):
    global _app, _bridge, _event, _handler, _document_handler, _session, _shortcuts
    try:
        _app = adsk.core.Application.get()
        _session = uuid.uuid4().hex
        _shortcuts = Shortcuts()
        _event = _app.registerCustomEvent(_EVENT)
        _handler = FrameHandler()
        _event.add(_handler)
        _document_handler = DocumentHandler()
        _app.documentActivated.add(_document_handler)
        _bridge = Bridge(lambda: _app.fireCustomEvent(_EVENT))
        _bridge.start()
        _app.log("TrackPad CAD add-in started. Enable navigation in the desktop app.")
    except Exception:
        if _app:
            _app.log("TrackPad CAD startup failed: " + traceback.format_exc())
        stop(context)


def stop(context):
    global _bridge, _event, _handler, _document_handler
    if _bridge:
        _bridge.stop()
        _bridge = None
    if _app and _document_handler:
        _app.documentActivated.remove(_document_handler)
    if _event and _handler:
        _event.remove(_handler)
    if _app and _event:
        _app.unregisterCustomEvent(_EVENT)
    _event = _handler = _document_handler = None
