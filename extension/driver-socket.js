(() => {
  'use strict';
  const NativeWebSocket = window.WebSocket;
  // Keep Onshape's logical connection alive across native-app restarts. A fresh transport
  // recreates the same mouse/controller subscription before native input is allowed again.
  class DriverSocket extends EventTarget {
    constructor(destination, protocols, availability) {
      super();
      this.url = destination; this.protocols = protocols; this.availability = availability;
      this.readyState = 0; this.binaryType = 'blob'; this.extensions = ''; this.protocol = '';
      this.bufferedAmount = 0; this.onopen = this.onmessage = this.onclose = this.onerror = null;
      this.socket = null; this.retry = 0; this.delay = 250; this.closed = false; this.suspended = false;
      this.opened = false; this.resuming = false; this.replaying = null; this.available = false;
      this.prefixes = new Map(); this.creates = new Map(); this.topics = new Set();
      this.focus = null; this.queue = []; this.queueBytes = 0;
      this.pendingCalls = new Set();
      this.marker = new window.TrackPadPivotMarker(data => this.emit('message', new MessageEvent('message', { data })));
      this.reconnectNow();
    }
    emit(name, event) {
      this.dispatchEvent(event); if (typeof this[`on${name}`] === 'function') this[`on${name}`].call(this, event);
      if (name === 'message') this.marker.observe(event.data);
    }
    mark(value) { if (this.available === value) return; this.available = value; if (!value) this.marker.reset(); this.availability(value, this); }
    setMarkerActive(value) { this.marker.setActive(value && this.available); }
    remember(text) {
      try {
        const a = JSON.parse(text);
        if (a[0] === 2) this.pendingCalls.add(a[1]);
        if (a[0] === 1) this.prefixes.set(a[1], text);
        if (a[0] === 2 && a[2] === '3dx_rpc:create') this.creates.set(a[3], text);
        if (a[0] === 5) this.topics.add(a[1]);
        if (a[0] === 6) this.topics.delete(a[1]);
        if (a[0] === 2 && typeof a[3]?.focus === 'boolean') this.focus = [2, 'tpc-resume-focus', a[2], { focus: a[3].focus }];
      } catch {}
    }
    send(data) {
      if (this.closed || !this.opened) throw new DOMException('WebSocket is not open', 'InvalidStateError');
      if (typeof data === 'string' && this.marker.reply(data)) return;
      if (typeof data === 'string') this.remember(data);
      if (this.socket?.readyState === NativeWebSocket.OPEN && !this.resuming) { this.socket.send(data); return; }
      if (typeof data !== 'string' || this.queue.length >= 64 || this.queueBytes + data.length > 1048576)
        throw new DOMException('Reconnect queue is full', 'QuotaExceededError');
      this.queue.push(data); this.queueBytes += data.length;
    }
    restore() {
      this.replaying = new Set();
      const messages = [...this.prefixes.values(), ...this.creates.values()];
      for (const text of messages) { const a = JSON.parse(text); if (a[0] === 2) this.replaying.add(a[1]); this.socket.send(text); }
      for (const topic of this.topics) this.socket.send(JSON.stringify([5, topic]));
      if (this.focus) { this.replaying.add(this.focus[1]); this.socket.send(JSON.stringify(this.focus)); }
      if (!this.replaying.size) this.restored();
    }
    restored() {
      this.resuming = false; this.replaying = null;
      for (const text of this.queue) this.socket.send(text);
      this.queue = []; this.queueBytes = 0; this.mark(true);
    }
    reconnectNow() {
      if (this.closed || this.suspended || (this.socket && this.socket.readyState < NativeWebSocket.CLOSING)) return;
      if (this.retry) { clearTimeout(this.retry); this.retry = 0; }
      const connection = this.protocols === undefined ? new NativeWebSocket(this.url) : new NativeWebSocket(this.url, this.protocols);
      this.socket = connection;
      connection.addEventListener('open', () => {
        if (this.socket !== connection) return;
        this.delay = 250; this.resuming = this.opened; this.protocol = connection.protocol || '';
        if (!this.opened) { this.opened = true; this.readyState = NativeWebSocket.OPEN; this.mark(true); this.emit('open', new Event('open')); }
      });
      connection.addEventListener('message', event => {
        if (this.socket !== connection) return;
        if (this.resuming) {
          let a; try { a = JSON.parse(event.data); } catch { connection.close(); return; }
          if (a[0] === 0) {
            if (!this.creates.size) { this.resuming = false; this.mark(true); this.emit('message', new MessageEvent('message', { data: event.data })); }
            else this.restore();
            return;
          }
          if ((a[0] === 3 || a[0] === 4) && this.replaying?.has(a[1])) {
            if (a[0] === 4) { connection.close(); return; }
            this.replaying.delete(a[1]);
            // If the app died during initial creation, the SDK still needs that original reply.
            if (this.pendingCalls.delete(a[1])) this.emit('message', new MessageEvent('message', { data: event.data }));
            if (!this.replaying.size) this.restored(); return;
          }
          return;
        }
        try { const a = JSON.parse(event.data); if (a[0] === 3 || a[0] === 4) this.pendingCalls.delete(a[1]); } catch {}
        this.emit('message', new MessageEvent('message', { data: event.data, origin: event.origin }));
      });
      connection.addEventListener('close', () => {
        if (this.socket !== connection) return;
        this.mark(false); this.socket = null;
        if (this.closed) return;
        if (!this.suspended) {
          this.retry = setTimeout(() => { this.retry = 0; this.reconnectNow(); }, this.delay);
          this.delay = Math.min(this.delay * 2, 5000);
        }
      });
      connection.addEventListener('error', () => connection.close());
    }
    suspend() { this.suspended = true; if (this.retry) clearTimeout(this.retry); this.retry = 0; this.mark(false); this.socket?.close(); }
    resume() { this.suspended = false; this.reconnectNow(); }
    close(code = 1000, reason = '') {
      if (this.closed) return;
      this.closed = true; this.readyState = NativeWebSocket.CLOSED;
      if (this.retry) clearTimeout(this.retry); this.retry = 0;
      this.mark(false); this.socket?.close(code, reason);
      this.marker.dispose();
      this.emit('close', new CloseEvent('close', { code, reason, wasClean: true }));
    }
  }
  window.TrackPadDriverSocket = DriverSocket;
})();
