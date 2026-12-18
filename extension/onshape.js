(() => {
  'use strict';
  const endpoint = '127.0.0.1:17831';
  const tab = Array.from(crypto.getRandomValues(new Uint8Array(16)), n => n.toString(16).padStart(2, '0')).join('');
  const NativeWebSocket = window.WebSocket;
  const nativeFetch = window.fetch;
  const nativeOpen = XMLHttpRequest.prototype.open;
  const sdkSockets = new Set();
  const drivers = new Set();
  let controls = { enabled: false, captureReady: false, toggleKey: 'F8' };
  let page = null, retry = 0, delay = 250, suspended = false;
  let hovered = null, pointer = null, shift = false, sketch = false, lastState = '';
  // An open sketch shows its feature dialog, with options found in no other dialog.
  const sketchXPath = '//*[normalize-space(text())="Disable imprinting" or normalize-space(text())="Show constraints"]';
  const sketchOpen = () => {
    try {
      const found = document.evaluate(sketchXPath, document, null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
      for (let i = 0; i < found.snapshotLength; i++) if (found.snapshotItem(i).getClientRects().length > 0) return true;
    } catch {}
    return false;
  };
  let controlDown = null, lastControl = null;
  let controlShift = false, lastControlShift = false;
  const resetControl = () => { controlDown = null; lastControl = null; };
  const canvas = () => document.querySelector('canvas#canvas');
  const driverUrl = value => {
    try {
      const url = new URL(String(value), location.href);
      return url.hostname === '127.51.68.120' && ['8181', '8182'].includes(url.port) ? url : null;
    } catch { return null; }
  };
  const discovery = value => {
    const url = driverUrl(value);
    return url?.pathname === '/3dconnexion/nlproxy' ? `http://${endpoint}/3dconnexion/nlproxy` : null;
  };
  // Onshape otherwise skips its 3D-mouse integration on Linux. macOS keeps its own key conventions.
  if (/Linux|X11/i.test(navigator.platform)) {
    try { Object.defineProperty(navigator, 'platform', { configurable: true, get: () => 'Win32' }); } catch {}
  }
  if (nativeFetch) window.fetch = function(input, init) {
    const redirect = discovery(input instanceof Request ? input.url : input);
    if (!redirect) return nativeFetch.call(this, input, init);
    return nativeFetch.call(this, input instanceof Request ? new Request(redirect, input) : redirect, init);
  };
  XMLHttpRequest.prototype.open = function(...args) {
    args[1] = discovery(args[1]) || args[1];
    return nativeOpen.apply(this, args);
  };
  const active = () => document.visibilityState === 'visible' && document.hasFocus() && hovered !== null && hovered === canvas();
  const announce = (force = false) => {
    if (!active() || !controls.enabled || !sdkSockets.size) resetControl();
    for (const driver of drivers) driver.setMarkerActive(controls.showOrbitPoint !== false && controls.enabled && controls.captureReady && active() && sdkSockets.has(driver));
    const message = JSON.stringify({ active: active(), sdk: sdkSockets.size > 0, shift, sketch, url: location.href });
    if (page?.readyState !== NativeWebSocket.OPEN || (!force && message === lastState)) return;
    lastState = message; page.send(message);
  };
  function TrackPadWebSocket(url, protocols) {
    if (!driverUrl(url)) return protocols === undefined ? new NativeWebSocket(url) : new NativeWebSocket(url, protocols);
    const driver = new window.TrackPadDriverSocket(`ws://${endpoint}/3dx?tab=${tab}`, protocols, (available, socket) => {
      if (available) sdkSockets.add(socket); else sdkSockets.delete(socket);
      announce();
    });
    drivers.add(driver);return driver;
  }
  Object.setPrototypeOf(TrackPadWebSocket, NativeWebSocket);
  TrackPadWebSocket.prototype = window.TrackPadDriverSocket.prototype;
  window.WebSocket = TrackPadWebSocket;
  const refresh = () => {
    const target = canvas();
    hovered = document.visibilityState === 'visible' && document.hasFocus() && target &&
      (pointer ? document.elementFromPoint(pointer.x, pointer.y) === target : target.matches(':hover')) ? target : null;
    announce();
  };
  const connect = () => {
    if (suspended || page || retry) return;
    const socket = new NativeWebSocket(`ws://${endpoint}/page?tab=${tab}`);
    page = socket;
    socket.addEventListener('open', () => { delay = 250; lastState = ''; for (const driver of drivers) driver.reconnectNow(); refresh(); announce(true); });
    socket.addEventListener('message', event => {
      if (page !== socket) return;
      try {
        const state = JSON.parse(event.data);
        if (state.kind !== 'settings' || typeof state.enabled !== 'boolean' || typeof state.captureReady !== 'boolean' || typeof state.toggleKey !== 'string') return;
        controls = state;
        announce();
      } catch {}
    });
    socket.addEventListener('close', () => {
      if (page !== socket) return;
      page = null; controls.enabled = false; controls.captureReady = false;
      announce();
      if (!suspended) { retry = setTimeout(() => { retry = 0; connect(); }, delay); delay = Math.min(delay * 2, 10000); }
    });
    socket.addEventListener('error', () => socket.close());
  };
  const wake = () => { if (retry) { clearTimeout(retry); retry = 0; } connect(); for (const driver of drivers) driver.resume(); refresh(); };
  const move = event => {
    if (Number.isFinite(event.clientX) && Number.isFinite(event.clientY)) pointer = { x: event.clientX, y: event.clientY };
    shift = event.shiftKey === true;
    refresh();
  };
  for (const name of ['pointerover', 'pointermove', 'pointerout']) document.addEventListener(name, move, true);
  document.addEventListener('pointerleave', () => { hovered = null; pointer = null; announce(); });
  document.addEventListener('visibilitychange', refresh);
  window.addEventListener('focus', wake);
  window.addEventListener('blur', () => { hovered = null; shift = false; announce(); });
  window.addEventListener('online', wake);
  window.addEventListener('pagehide', () => {
    suspended = true; hovered = null; shift = false; announce(true);
    if (retry) { clearTimeout(retry); retry = 0; }
    const socket = page; page = null; controls.enabled = false; socket?.close();
    for (const driver of drivers) driver.suspend();
  });
  window.addEventListener('pageshow', () => { suspended = false; wake(); });
  for (const name of ['keydown', 'keyup']) document.addEventListener(name, event => {
    const typing = event.target?.closest?.('input,textarea,select,[contenteditable="true"]');
    if (!event.isTrusted || typing || !active() || !controls.enabled || !sdkSockets.size || event.altKey || event.metaKey) resetControl();
    else if (event.key === 'Control') {
      if (name === 'keydown' && !event.repeat && controlDown === null) { controlDown = event.timeStamp; controlShift = event.shiftKey === true; }
      if (name === 'keyup') {
        const now = event.timeStamp;
        if (controlDown !== null && now >= controlDown && now - controlDown <= 250 && !event.ctrlKey && (event.shiftKey === true) === controlShift) {
          if (lastControl !== null && now >= lastControl && now - lastControl <= 350 && lastControlShift === controlShift) {
            const kind = controlShift ? 'autoRotationCenter' : 'setOrbitPoint';
            resetControl();
            if (page?.readyState === NativeWebSocket.OPEN) page.send(JSON.stringify({ kind }));
          } else { lastControl = now; lastControlShift = controlShift; controlDown = null; }
        } else resetControl();
      }
    } else if (name === 'keydown') resetControl();
    if (event.key === 'Shift') { shift = name === 'keydown'; announce(); }
    if (name !== 'keydown' || event.repeat || !event.isTrusted || event.ctrlKey || event.altKey || event.metaKey ||
        event.key.toUpperCase() !== controls.toggleKey.toUpperCase() || event.target?.closest?.('input,textarea,select,[contenteditable="true"]')) return;
    if (page?.readyState === NativeWebSocket.OPEN) {
      event.preventDefault(); event.stopImmediatePropagation(); page.send(JSON.stringify({ kind: 'toggle' }));
    }
  }, true);
  // Suppress the browser's duplicate scroll/zoom only while native capture owns this canvas.
  // No wheel deltas, gesture angles, synthetic mouse events, or browser touch data drive navigation.
  const suppress = event => {
    if (!event.isTrusted || !controls.enabled || !controls.captureReady || !sdkSockets.size) return;
    refresh();
    if (active()) { event.preventDefault(); event.stopImmediatePropagation(); }
  };
  for (const name of ['wheel', 'gesturestart', 'gesturechange', 'gestureend'])
    document.addEventListener(name, suppress, { capture: true, passive: false });
  let observed = canvas(), pending = 0, sketchCheck = 0;
  // Opening or closing a sketch changes the page; check at most four times a second.
  const checkSketch = () => {
    if (!sketchCheck) sketchCheck = setTimeout(() => {
      sketchCheck = 0;
      const open = sketchOpen();
      if (open !== sketch) { sketch = open; announce(); }
    }, 250);
  };
  new MutationObserver(() => {
    checkSketch();
    if (observed?.isConnected) return;
    const replacement = canvas(); if (observed === replacement) return;
    observed = replacement;
    if (!pending) pending = requestAnimationFrame(() => { pending = 0; refresh(); });
  }).observe(document, { childList: true, subtree: true });
  connect(); refresh(); checkSketch();
})();
