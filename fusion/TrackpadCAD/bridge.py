"""Loopback I/O on a worker thread. Fusion API calls belong in the event handler."""
import http.client
import json
import threading
import time


class Bridge:
    def __init__(self, wake):
        self.wake = wake
        self.stop_event = threading.Event()
        self.ready = threading.Event()
        self.lock = threading.Lock()
        self.snapshot = None
        self.reply = None
        self.thread = None

    def start(self):
        self.thread = threading.Thread(target=self._run, name="TrackPad CAD Fusion", daemon=True)
        self.thread.start()

    def publish(self, snapshot):
        with self.lock:
            self.snapshot = snapshot
        self.ready.set()

    def take_reply(self):
        with self.lock:
            reply, self.reply = self.reply, None
        return reply

    def stop(self):
        self.stop_event.set()
        self.ready.set()
        if self.thread:
            self.thread.join(timeout=1.5)

    def _run(self):
        connection, token = None, None
        while not self.stop_event.is_set():
            try:
                # Only one event/request is in flight. Never queue camera frames
                # while Fusion is busy or replay motion after a reconnect.
                self.ready.clear()
                self.wake()
                while not self.ready.wait(0.1):
                    if self.stop_event.is_set():
                        return
                if self.stop_event.is_set():
                    break
                with self.lock:
                    frame = self.snapshot
                if not connection:
                    connection = http.client.HTTPConnection("127.0.0.1", 17831, timeout=0.3)
                if not token:
                    connection.request("GET", "/api/session")
                    response = connection.getresponse()
                    if response.status != 200:
                        raise OSError("TrackPad CAD session unavailable")
                    token = json.loads(response.read())["token"]
                sent = time.monotonic()
                connection.request("POST", "/api/fusion/frame", json.dumps(frame), {
                    "Content-Type": "application/json", "Origin": "http://127.0.0.1:17831",
                    "x-trackpad-token": token,
                })
                response = connection.getresponse()
                body = response.read()
                if response.status != 200:
                    raise OSError("TrackPad CAD rejected Fusion frame: %s" % response.status)
                with self.lock:
                    self.reply = (json.loads(body), frame, sent)
                self.stop_event.wait(max(0, 1 / 60 - (time.monotonic() - sent)))
            except Exception:
                if connection:
                    connection.close()
                connection, token = None, None
                with self.lock:
                    self.reply = None
                self.stop_event.wait(1)
        if connection:
            connection.close()
