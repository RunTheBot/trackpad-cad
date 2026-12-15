import importlib.util
import pathlib
import unittest
import threading
from unittest.mock import patch

ROOT = pathlib.Path(__file__).resolve().parents[1]


def load(name):
    spec = importlib.util.spec_from_file_location(name, ROOT / "fusion/TrackpadCAD" / (name + ".py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class ShortcutsTest(unittest.TestCase):
    def setUp(self):
        self.keys = load("native_input").Shortcuts()

    def tap(self, at, shift=False):
        modifiers = {"Shift"} if shift else set()
        self.keys.update(modifiers | {"Control"}, True, at)
        return self.keys.update(modifiers, True, at + .05)

    def test_double_control_and_shift_resume_auto(self):
        self.assertEqual(self.tap(1), (False, False, False))
        self.assertEqual(self.tap(1.2), (False, True, False))
        self.tap(2, shift=True)
        self.assertEqual(self.tap(2.2, shift=True), (False, False, True))

    def test_copy_and_focus_loss_do_not_pick(self):
        self.tap(1)
        self.keys.update({"Control", "C"}, True, 1.1)
        self.assertFalse(self.keys.update(set(), True, 1.2)[1])
        self.tap(2)
        self.keys.update(set(), False, 2.1)
        self.assertFalse(self.tap(2.2)[1])

    def test_toggle_only_on_unmodified_rising_edge(self):
        self.assertTrue(self.keys.update({"F8"}, True, 1)[0])
        self.assertFalse(self.keys.update({"F8"}, True, 1.1)[0])
        self.keys.update(set(), True, 1.2)
        self.assertFalse(self.keys.update({"F8", "Shift"}, True, 1.3)[0])
        self.keys.update(set(), False, 2)
        self.assertFalse(self.keys.update({"F8"}, False, 2.1)[0])


    def test_pinch_generated_control_does_not_pick(self):
        self.keys.update({"Control"}, True, 1, touching=True)
        self.keys.update(set(), True, 1.1)
        self.keys.update({"Control"}, True, 1.2, touching=True)
        self.assertFalse(self.keys.update(set(), True, 1.3)[1])


class TransportTest(unittest.TestCase):
    def test_reconnect_refreshes_token_and_keeps_only_one_frame_in_flight(self):
        module = load("bridge")
        connections = []
        completed = threading.Event()
        calls = []

        class Response:
            def __init__(self, status, body):
                self.status, self.body = status, body
            def read(self):
                return self.body

        class Connection:
            def __init__(self, *args, **kwargs):
                connections.append(self)
                self.number = len(connections)
            def request(self, method, path, body=None, headers=None):
                self.path = path
                calls.append((self.number, path, headers))
            def getresponse(self):
                if self.path == "/api/session":
                    return Response(200, b'{"token":"token"}')
                if self.number == 1:
                    return Response(403, b'')
                return Response(200, b'{"camera":null,"enabled":false}')
            def close(self):
                pass

        frame = {"session": "a" * 32, "context": "part", "active": False, "camera": None}
        bridge = None
        def wake():
            reply = bridge.take_reply()
            if reply:
                self.assertEqual(reply[1], frame)
                completed.set()
            bridge.publish(frame)

        bridge = module.Bridge(wake)
        with patch.object(module.http.client, "HTTPConnection", Connection):
            bridge.start()
            self.assertTrue(completed.wait(3))
            bridge.stop()
        self.assertFalse(bridge.thread.is_alive())
        self.assertEqual(sum(path == "/api/session" for _, path, _ in calls), 2)
        self.assertEqual(connections[0].number, 1)
        for _, path, headers in calls:
            if path == "/api/fusion/frame":
                self.assertEqual(headers["Origin"], "http://127.0.0.1:17831")
                self.assertEqual(headers["x-trackpad-token"], "token")


if __name__ == "__main__":
    unittest.main()
