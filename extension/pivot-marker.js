(() => {
  'use strict';
  const topic = 'wss://127.51.68.120/3dconnexion3dcontroller/controller0';
  const vector = (value, size) => Array.isArray(value) && value.length === size && value.every(Number.isFinite);
  // Onshape accepts pivot.visible but its SDK callback is a no-op. Draw a small,
  // non-interactive marker using camera data read through the same SDK instead.
  class PivotMarker {
    constructor(deliver) {
      this.deliver = deliver;
      this.active = false; this.visible = false; this.point = null;
      this.element = null; this.frame = 0; this.sequence = 0; this.pending = new Map();
      this.revision = 0; this.disposed = false;
      this.layout = () => this.schedule();
      window.addEventListener('resize', this.layout);
      window.addEventListener('scroll', this.layout, true);
      this.resize = typeof ResizeObserver === 'function' ? new ResizeObserver(this.layout) : null;
    }
    setActive(active) {
      if (active === this.active) return;
      this.active = active;
      if (active) this.schedule(); else this.hide();
    }
    observe(text) {
      let message;
      try { message = JSON.parse(text); } catch { return; }
      if (message[0] !== 8) return;
      const call = message[2];
      if (call?.[2] !== 'self:update') return;
      if (call[4] === 'pivot.position') {
        this.point = vector(call[5], 3) ? call[5] : null;
        this.schedule();
      } else if (call[4] === 'pivot.visible') {
        this.visible = call[5] === true;
        if (this.visible) this.schedule(); else this.hide();
      } else if (call[4] === 'transaction' && call[5] === 0) this.schedule();
    }
    // These local read replies never go to the native bridge or its reconnect queue.
    reply(text) {
      let message;
      try { message = JSON.parse(text); } catch { return false; }
      if (![3, 4].includes(message[0]) || typeof message[1] !== 'string' || !message[1].startsWith('tpc-marker-')) return false;
      const callback = this.pending.get(message[1]);
      this.pending.delete(message[1]);
      callback?.(message[0] === 3 ? message[2] : null);
      return true;
    }
    read(property, callback) {
      const id = `tpc-marker-${++this.sequence}`;
      this.pending.set(id, callback);
      this.deliver(JSON.stringify([8, topic, [2, id, 'self:read', '', property]]));
    }
    schedule() {
      if (this.frame || !this.active || !this.visible || !this.point || this.disposed) return;
      this.frame = requestAnimationFrame(() => { this.frame = 0; this.refresh(); });
    }
    refresh() {
      if (!this.active || !this.visible || !this.point || this.disposed) return;
      const canvas = document.querySelector('canvas#canvas');
      if (!canvas?.isConnected) { this.hide(); return; }
      if (this.canvas !== canvas) {
        this.resize?.disconnect(); this.resize?.observe(canvas); this.canvas = canvas;
      }
      const revision = ++this.revision;
      this.pending.clear();
      this.read('view.affine', matrix => {
        if (revision !== this.revision || !vector(matrix, 16)) { this.hide(); return; }
        this.read('view.perspective', value => {
          if (revision !== this.revision) return;
          if (typeof value !== 'boolean' && !(typeof value === 'number' && Number.isFinite(value))) { this.hide(); return; }
          const perspective = !!value;
          this.read(perspective ? 'view.frustum' : 'view.extents', bounds => {
            if (revision === this.revision) this.draw(canvas, matrix, bounds, perspective);
          });
        });
      });
    }
    draw(canvas, matrix, bounds, perspective) {
      if (!this.active || !this.visible || !this.point || !canvas.isConnected || !vector(bounds, 6)) { this.hide(); return; }
      const delta = this.point.map((v, i) => v - matrix[12 + i]);
      const camera = [0, 4, 8].map(offset => delta.reduce((sum, v, i) => sum + matrix[offset + i] * v, 0));
      let [x, y, z] = camera;
      if (perspective) {
        if (z >= -1e-12 || Math.abs(bounds[2]) < 1e-12) { this.hide(); return; }
        const scale = Math.abs(bounds[2]) / -z; x *= scale; y *= scale;
      }
      const width = bounds[3] - bounds[0], height = bounds[4] - bounds[1];
      const u = (x - bounds[0]) / width, v = (bounds[4] - y) / height;
      const rect = canvas.getBoundingClientRect();
      if (!(width > 0 && height > 0 && rect.width > 0 && rect.height > 0) || !Number.isFinite(u + v) || u < 0 || u > 1 || v < 0 || v > 1) { this.hide(); return; }
      if (!this.element) {
        this.element = document.createElement('div');
        this.element.setAttribute('aria-hidden', 'true');
        this.element.setAttribute('data-trackpad-cad-pivot', '');
        this.element.style.cssText = 'all:initial;position:fixed;pointer-events:none;z-index:2147483647;width:10px;height:10px;box-sizing:border-box;border:2px solid white;border-radius:50%;background:#3589ff;box-shadow:0 0 0 1px #14243a,0 1px 5px #0008;transform:translate(-50%,-50%);';
        document.documentElement.appendChild(this.element);
      }
      this.element.style.left = `${rect.left + u * rect.width}px`;
      this.element.style.top = `${rect.top + v * rect.height}px`;
      this.element.style.display = 'block';
    }
    hide() {
      ++this.revision; this.pending.clear();
      if (this.frame) cancelAnimationFrame(this.frame);
      this.frame = 0;
      if (this.element) this.element.style.display = 'none';
    }
    reset() { this.visible = false; this.point = null; this.hide(); }
    dispose() {
      this.disposed = true; this.reset(); this.element?.remove(); this.resize?.disconnect();
      window.removeEventListener('resize', this.layout);
      window.removeEventListener('scroll', this.layout, true);
    }
  }
  window.TrackPadPivotMarker = PivotMarker;
})();
