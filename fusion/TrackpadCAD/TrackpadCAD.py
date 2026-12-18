"""Fusion API adapter. Run from Utilities > Scripts and Add-Ins > Add-Ins."""
import os
import struct
import time
import traceback
import uuid
import zlib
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
_saving_handler = None
_session = None
_context = 0
_shortcuts = None
_touching = False
_cast_camera = None
_cast_context = None
_cast_time = 0.
_dot = None
_dot_key = None
_swept = False
_sprite = None
_last_error = None


def _data_dir():
    # A per-user folder only: never a shared temp directory.
    base = os.environ.get("LOCALAPPDATA") or os.path.join(os.path.expanduser("~"), "Library", "Logs")
    path = os.path.join(base, "TrackPad CAD", "fusion")
    os.makedirs(path, exist_ok=True)
    return path


def _dot_image():
    """Path of the dot sprite: a blue disc with a white ring and a dark edge. Written once, atomically."""
    global _sprite
    if _sprite:
        return _sprite
    path = os.path.join(_data_dir(), "orbit_point_16.png")
    size, rows = 16, []
    for y in range(size):
        row = b"\0"
        for x in range(size):
            r = ((x + .5 - size / 2) ** 2 + (y + .5 - size / 2) ** 2) ** .5
            if r <= 4.2:
                pixel = (53, 137, 255, 255)
            elif r <= 6.2:
                pixel = (255, 255, 255, 255)
            elif r <= 7.4:
                pixel = (20, 36, 58, 255)
            else:
                pixel = (0, 0, 0, 0)
            row += bytes(pixel)
        rows.append(row)
    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))
    png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)) +
           chunk(b"IDAT", zlib.compress(b"".join(rows))) + chunk(b"IEND", b""))
    temporary = path + ".tmp"
    with open(temporary, "wb") as file:
        file.write(png)
    os.replace(temporary, path)
    _sprite = path
    return path


def _clear_dot(refresh=True):
    global _dot, _dot_key
    group, _dot, _dot_key = _dot, None, None
    if group:
        try:
            group.deleteMe()
            if refresh:
                _redraw()
        except Exception:
            pass


_DOT_ID = "TrackPadCAD.orbit"


def _note(message):
    try:
        path = os.path.join(_data_dir(), "addin.log")
        if os.path.exists(path) and os.path.getsize(path) > 256 * 1024:
            os.remove(path)
        with open(path, "a", encoding="utf-8") as file:
            file.write("[%s] %s\n" % (time.strftime("%H:%M:%S"), message))
    except Exception:
        pass


def _fail(what):
    """Log a failure once until the message changes, so a per-frame failure cannot flood the log."""
    global _last_error
    message = what + ": " + traceback.format_exc().strip().splitlines()[-1]
    if message != _last_error:
        _last_error = message
        _note(message)
        _app.log("TrackPad CAD " + message)


def _sweep():
    # Fusion stores custom graphics groups in the document, so a dot can outlive a save or a crash.
    for document in _app.documents:
        design = adsk.fusion.Design.cast(document.products.itemByProductType("DesignProductType"))
        if not design:
            continue
        components = [design.rootComponent] + [c for c in design.allComponents if c != design.rootComponent]
        for component in components:
            groups = component.customGraphicsGroups
            for i in range(groups.count - 1, -1, -1):
                try:
                    group = groups.item(i)
                    # Only our own dot: other add-ins' graphics must survive.
                    if group.id == _DOT_ID:
                        group.deleteMe()
                except Exception:
                    _fail("sweep failed")
    _redraw()


def _clean(reason):
    try:
        _sweep()
    except Exception:
        _fail("sweep (%s) failed" % reason)


def _redraw():
    # Custom graphics are only repainted on a refresh; without it a deleted dot lingers.
    viewport = _app.activeViewport
    if viewport:
        viewport.refresh()


def _show_dot(point, context):
    global _dot, _dot_key
    design = adsk.fusion.Design.cast(_app.activeProduct)
    if point is None or not design:
        return _clear_dot()
    key = (context, tuple(point))
    if _dot_key and _dot_key[0] == context and all(abs(a - b) < 1e-6 for a, b in zip(_dot_key[1], point)):
        return
    _clear_dot(refresh=False)
    group = design.rootComponent.customGraphicsGroups.add()
    _dot = group
    group.id = _DOT_ID  # The sweep recognises the dot by this id.
    coordinates = adsk.fusion.CustomGraphicsCoordinates.create(list(map(float, point)))
    points = group.addPointSet(coordinates, [0],
        adsk.fusion.CustomGraphicsPointTypes.UserDefinedCustomGraphicsPointType, _dot_image())
    # Draw over the model.
    for item in (group, points):
        try:
            item.depthPriority = 1000
        except Exception:
            _fail("dot depthPriority")
    # New entities are selectable by default; the dot must never be clickable.
    for item in (points, group):
        try:
            item.isSelectable = False
        except Exception:
            _fail("dot isSelectable")
    _dot_key = key
    _redraw()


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


def _grid_cast(viewport):
    """Viewport center first, else the hit nearest the center on a 5x5 grid over the central 40%."""
    w, h = viewport.width, viewport.height
    center = (w / 2, h / 2)
    camera = viewport.camera
    eye = camera.eye
    # A hit far behind the view target is background, not what you are looking at.
    reach = 1.5 * eye.distanceTo(camera.target)

    def near(point):
        hit = _pick(viewport, point)
        depth = eye.distanceTo(adsk.core.Point3D.create(*hit)) if hit is not None else None
        return (depth, hit) if depth is not None and depth <= reach else None

    found = near(adsk.core.Point2D.create(*center))
    if found:
        return found[1]
    cells = sorted(((i * .1 * w) ** 2 + (j * .1 * h) ** 2, i, j)
                   for i in range(-2, 3) for j in range(-2, 3) if i or j)
    best, ring = None, None
    for dist, i, j in cells:
        if best and dist > ring + 1e-9:
            break  # farther than the nearest hit's ring; only equal-distance ties remain
        found = near(adsk.core.Point2D.create(center[0] + i * .1 * w, center[1] + j * .1 * h))
        if not found:
            continue
        if best is None:
            best, ring = found, dist
        elif found[0] < best[0]:
            best = found
    return best[1] if best else None


def _should_cast(current, context, touching):
    global _cast_camera, _cast_context, _cast_time
    now = time.monotonic()
    if touching or current is None:
        return False
    # A new document/context casts once even if the camera is unchanged.
    if context == _cast_context and (
            now - _cast_time < .15 or (_cast_camera and _same_camera(current, _cast_camera))):
        return False
    _cast_camera, _cast_context, _cast_time = current, context, now
    return True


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


def _in_sketch():
    try:
        return adsk.fusion.Sketch.cast(_app.activeEditObject) is not None
    except Exception:
        return False


class FrameHandler(adsk.core.CustomEventHandler):
    def notify(self, args):
        global _touching, _swept
        if not _bridge or _bridge.stop_event.is_set():
            return
        frame = {"session": _session, "context": str(_context), "active": False,
                 "shift": False, "sketch": False, "toggle": False, "resumeAuto": False, "camera": None, "pick": None}
        try:
            viewport = _app.activeViewport
            document = _app.activeDocument
            if not _swept and document:
                _swept = True
                _clean("first frame")
            reply = _bridge.take_reply()
            if viewport and document:
                active, point, keys = _cursor(viewport)
                # A dialog or another window never receives camera motion.
                active = active and _app.userInterface.isUIEnabled
                context = "%s:%s" % (_context, document.name)
                try:
                    current = _camera(viewport) if active else None
                except Exception:
                    current = None  # Shortcuts below must still run when the camera cannot be read.
                    _fail("camera read")
                if reply:
                    result, source, sent = reply
                    _touching = result.get("contactsDown", False)
                    _shortcuts.toggle_key = result.get("toggleKey", "F8")
                    camera = result.get("camera")
                    orbit = result.get("orbitPoint")
                    try:
                        _show_dot(orbit if active and isinstance(orbit, list) and len(orbit) == 3 else None, context)
                    except Exception:
                        _clear_dot()
                        _fail("orbit point failed")
                    if (camera and _touching and active and current and source["context"] == context and
                            time.monotonic() - sent < 0.1 and source.get("camera") and
                            _same_camera(current, source["camera"])):
                        _apply(viewport, camera)
                        current = _camera(viewport)
                toggle, pick, resume = _shortcuts.update(keys, active, touching=_touching)
                if _should_cast(current if active else None, context, _touching):
                    try:
                        frame.update(centerChecked=True, center=_grid_cast(viewport))
                    except Exception:
                        _fail("center cast failed")
                frame.update(context=context, active=active, shift="Shift" in keys, sketch=_in_sketch(),
                             toggle=toggle, resumeAuto=resume, camera=current,
                             pick=_pick(viewport, point) if pick else None)
        except Exception:
            _fail("frame failed")
        finally:
            _bridge.publish(frame)


class DocumentHandler(adsk.core.DocumentEventHandler):
    def notify(self, args):
        global _context
        _context += 1
        _clear_dot()


class SavingHandler(adsk.core.DocumentEventHandler):
    def notify(self, args):
        # The dot must not be written into the user's file; the next frame draws it again.
        _clear_dot()


def run(context):
    global _app, _bridge, _event, _handler, _document_handler, _saving_handler, _session, _shortcuts
    try:
        _app = adsk.core.Application.get()
        _session = uuid.uuid4().hex
        _shortcuts = Shortcuts()
        _event = _app.registerCustomEvent(_EVENT)
        _handler = FrameHandler()
        _event.add(_handler)
        _document_handler = DocumentHandler()
        _app.documentActivated.add(_document_handler)
        _saving_handler = SavingHandler()
        _app.documentSaving.add(_saving_handler)
        _clean("start")
        _bridge = Bridge(lambda: _app.fireCustomEvent(_EVENT))
        _bridge.start()
        _app.log("TrackPad CAD add-in started. Enable navigation in the desktop app.")
    except Exception:
        if _app:
            _app.log("TrackPad CAD startup failed: " + traceback.format_exc())
        stop(context)


def stop(context):
    global _bridge, _event, _handler, _document_handler, _saving_handler
    _clear_dot()
    if _bridge:
        _bridge.stop()
        _bridge = None
    if _app and _document_handler:
        _app.documentActivated.remove(_document_handler)
    if _app and _saving_handler:
        _app.documentSaving.remove(_saving_handler)
    _clean("stop")
    if _event and _handler:
        _event.remove(_handler)
    if _app and _event:
        _app.unregisterCustomEvent(_EVENT)
    _event = _handler = _document_handler = _saving_handler = None
