const {test}=require('node:test');
const assert=require('node:assert/strict');
const vm=require('node:vm');
const fs=require('node:fs');
const {webcrypto}=require('node:crypto');
function harness(platform='Linux x86_64'){
  const sockets=[],fetches=[],requests=[],observers=[],timers=[],elements=[];
  const listeners=()=>{const all=new Map();return {addEventListener(name,fn){if(!all.has(name))all.set(name,[]);all.get(name).push(fn);},removeEventListener(name,fn){all.set(name,(all.get(name)||[]).filter(f=>f!==fn));},emit(name,event={}){for(const fn of all.get(name)||[])fn(event);}};};
  class Socket{
    static CONNECTING=0;static OPEN=1;static CLOSING=2;static CLOSED=3;
    constructor(url,protocols){Object.assign(this,listeners());this.url=String(url);this.protocols=protocols;this.readyState=0;this.sent=[];sockets.push(this);}
    send(value){this.sent.push(value);}open(){this.readyState=1;this.emit('open');}close(){this.readyState=3;this.emit('close');}
  }
  class Xhr{open(...args){requests.push(args);}}
  const canvas=()=>({isConnected:true,matches:()=>true,getBoundingClientRect:()=>({left:100,top:50,width:800,height:600})});
  let current=canvas(),under=current,focused=true;
  const document={...listeners(),visibilityState:'visible',hasFocus:()=>focused,querySelector:()=>current,elementFromPoint:()=>under,
    documentElement:{appendChild(element){elements.push(element);}},createElement(tagName){return {...listeners(),tagName,style:{},setAttribute(){},remove(){this.removed=true;}};}};
  const context={...listeners(),document,navigator:{platform},location:{href:'https://cad.onshape.com/documents/example'},crypto:webcrypto,WebSocket:Socket,XMLHttpRequest:Xhr,URL,Request,EventTarget,Event,MessageEvent,DOMException,CloseEvent:class extends Event{constructor(name,options){super(name);Object.assign(this,options);}},
    fetch:(...args)=>{fetches.push(args);return Promise.resolve({ok:true});},MutationObserver:class{constructor(fn){observers.push(fn);}observe(){}},
    setTimeout:fn=>{timers.push(fn);return timers.length;},clearTimeout(){},cancelAnimationFrame(){},requestAnimationFrame:fn=>{timers.push(fn);return timers.length;}};
  context.window=context;vm.createContext(context);for(const file of ['pivot-marker.js','driver-socket.js','onshape.js'])vm.runInContext(fs.readFileSync('extension/'+file,'utf8'),context);
  return {context,document,sockets,requests,fetches,timers,elements,setUnder(value){under=value;},setFocus(value){focused=value;},replaceCanvas(){current.isConnected=false;current=canvas();under=current;for(const fn of observers)fn();for(const fn of timers.splice(0))fn();},
    driver(){const socket=new context.WebSocket('wss://127.51.68.120:8181/','wamp');socket.socket.open();return socket;},
    ready(){sockets[0].open();sockets[0].emit('message',{data:JSON.stringify({kind:'settings',enabled:true,captureReady:true,toggleKey:'F8'})});},
    state(){return JSON.parse(sockets[0].sent.at(-1));}};
}
test('redirects driver discovery and six-axis socket while preserving unrelated traffic',async()=>{
  const h=harness();assert.equal(h.context.navigator.platform,'Win32');h.ready();const driver=h.driver();assert.match(driver.url,/^ws:\/\/127\.0\.0\.1:17831\/3dx\?tab=[a-f0-9]{32}$/);assert.equal(driver.protocols,'wamp');
  new h.context.XMLHttpRequest().open('GET','https://127.51.68.120:8181/3dconnexion/nlproxy',true);assert.equal(h.requests[0][1],'http://127.0.0.1:17831/3dconnexion/nlproxy');
  await h.context.fetch('https://cad.onshape.com/api/test');assert.equal(h.fetches[0][0],'https://cad.onshape.com/api/test');
  const other=new h.context.WebSocket('wss://example.com/events');assert.equal(other.url,'wss://example.com/events');assert.equal(harness('MacIntel').context.navigator.platform,'MacIntel');
});
test('canvas activation follows physical hover, focus, visibility and replacement',()=>{
  const h=harness();h.ready();h.driver();h.document.emit('pointermove',{clientX:10,clientY:10,shiftKey:true});assert.equal(h.state().active,true);assert.equal(h.state().shift,true);
  h.setUnder({});h.document.emit('pointermove',{clientX:10,clientY:10});assert.equal(h.state().active,false);
  h.replaceCanvas();assert.equal(h.state().active,true);
  h.setFocus(false);h.context.emit('blur');assert.equal(h.state().active,false);assert.equal(h.state().shift,false);
  h.setFocus(true);h.context.emit('focus');assert.equal(h.state().active,true);
  h.document.visibilityState='hidden';h.document.emit('visibilitychange');assert.equal(h.state().active,false);
});
test('wheel is only suppressed when native capture owns canvas; it never generates motion',()=>{
  const h=harness();h.ready();const driver=h.driver();h.document.emit('pointermove',{clientX:1,clientY:1});const original=h.sockets[0].sent.length;
  let prevented=0;const wheel={isTrusted:true,deltaX:30,deltaY:20,preventDefault(){prevented++;},stopImmediatePropagation(){}};
  h.document.emit('wheel',wheel);assert.equal(prevented,1);assert.equal(driver.socket.sent.length,0);assert.equal(h.sockets[0].sent.length,original);
  h.sockets[0].emit('message',{data:JSON.stringify({kind:'settings',enabled:true,captureReady:false,toggleKey:'F8'})});h.document.emit('wheel',wheel);assert.equal(prevented,1);
});
test('disconnect and page suspension release browser interception',()=>{
  const h=harness();h.ready();h.driver();h.document.emit('pointermove',{clientX:1,clientY:1});h.context.emit('pagehide');
  let prevented=0;h.document.emit('wheel',{isTrusted:true,preventDefault(){prevented++;},stopImmediatePropagation(){}});assert.equal(prevented,0);assert.equal(h.sockets[0].readyState,3);
});
test('toggle ignores typing fields and repeated/untrusted events',()=>{
  const h=harness();h.ready();const page=h.sockets[0],start=page.sent.length;let prevented=0;
  const key={key:'F8',isTrusted:true,target:{closest:()=>null},preventDefault(){prevented++;},stopImmediatePropagation(){}};
  h.document.emit('keydown',{...key,repeat:true});h.document.emit('keydown',{...key,isTrusted:false});h.document.emit('keydown',{...key,target:{closest:()=>({})}});assert.equal(page.sent.length,start);
  h.document.emit('keydown',key);assert.equal(prevented,1);assert.equal(JSON.parse(page.sent.at(-1)).kind,'toggle');
});
test('app restart restores the navigation session and active canvas without reloading Onshape',()=>{
  const h=harness();h.ready();const driver=h.driver();
  h.document.emit('pointermove',{clientX:10,clientY:10});
  const startup=[
    [1,'3dx_rpc','wss://127.51.68.120/3dconnexion#'],
    [2,'mouse','3dx_rpc:create','3dconnexion:3dmouse'],
    [2,'controller','3dx_rpc:create','3dconnexion:3dcontroller','mouse0',{name:'Onshape'}],
    [5,'wss://127.51.68.120/3dconnexion3dcontroller/controller0'],
    [2,'focus','3dx_rpc:update',{focus:true}]
  ];
  for(const value of startup)driver.send(JSON.stringify(value));
  for(const id of ['mouse','controller','focus'])driver.socket.emit('message',{data:JSON.stringify([3,id,{}])});
  let closes=0,messages=0;driver.addEventListener('close',()=>closes++);driver.addEventListener('message',()=>messages++);
  const first=driver.socket;first.close();h.sockets[0].close();
  for(const timer of h.timers.splice(0))timer();
  const control=h.sockets.find(s=>s!==h.sockets[0]&&s.url.includes('/page?'));assert.ok(control);control.open();
  const replacement=driver.socket;assert.notEqual(replacement,first);replacement.open();
  replacement.emit('message',{data:JSON.stringify([0,'fresh-session',1,'TrackPad CAD'])});
  const replay=replacement.sent.map(s=>JSON.parse(s));
  assert.equal(replay.filter(m=>m[2]==='3dx_rpc:create').length,2);assert.ok(replay.some(m=>m[0]===5));
  assert.equal(JSON.parse(control.sent.at(-1)).sdk,false);
  for(const id of ['mouse','controller','tpc-resume-focus'])replacement.emit('message',{data:JSON.stringify([3,id,{}])});
  assert.equal(closes,0);assert.equal(messages,0);assert.equal(JSON.parse(control.sent.at(-1)).sdk,true);assert.equal(JSON.parse(control.sent.at(-1)).active,true);
  replacement.emit('message',{data:JSON.stringify([8,'topic',[2,'live','self:read','','view.affine']])});assert.equal(messages,1);
});
test('an explicitly closed navigation socket does not reconnect',()=>{
  const h=harness();h.ready();const driver=h.driver();const count=h.sockets.length;let closes=0;driver.onclose=()=>closes++;
  driver.close();for(const timer of h.timers.splice(0))timer();h.context.emit('focus');
  assert.equal(closes,1);assert.equal(h.sockets.length,count);assert.equal(driver.readyState,3);
});
test('restart during initial controller creation still resolves the SDK request',()=>{
  const h=harness();h.ready();const driver=h.driver();let replies=0;driver.onmessage=event=>{if(JSON.parse(event.data)[1]==='mouse')replies++;};
  driver.send(JSON.stringify([2,'mouse','3dx_rpc:create','3dconnexion:3dmouse']));
  driver.socket.close();for(const timer of h.timers.splice(0))timer();
  driver.socket.open();driver.socket.emit('message',{data:JSON.stringify([0,'new-session',1,'TrackPad CAD'])});
  driver.socket.emit('message',{data:JSON.stringify([3,'mouse',{connexion:'mouse0'}])});assert.equal(replies,1);
});

function markerFixture() {
  const h = harness('Win32');
  h.ready();
  const driver = h.driver();
  const camera = {
    matrix: [1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,10,1],
    bounds: [-2,-2,-1,2,2,100], perspective: false, reads: [], defer: false, replies: []
  };
  // Reproduce Onshape's real behavior: setPivotVisible acknowledges without drawing.
  driver.onmessage = event => {
    const message = JSON.parse(event.data);
    if (message[0] !== 8) return;
    const call = message[2];
    let result = null;
    if (call[2] === 'self:read') {
      camera.reads.push(call[4]);
      result = {'view.affine': camera.matrix, 'view.perspective': camera.perspective,
        'view.extents': camera.bounds, 'view.frustum': camera.bounds}[call[4]];
    } else if (call[4] === 'view.affine') camera.matrix = call[5];
    else if (call[4] === 'view.extents') camera.bounds = call[5];
    const reply = JSON.stringify([3, call[1], result]);
    if (camera.defer && call[2] === 'self:read') camera.replies.push(reply);
    else driver.send(reply);
  };
  let id = 0;
  const update = (property, value) => driver.socket.emit('message', {
    data: JSON.stringify([8,'topic',[2,`server-${++id}`,'self:update','',property,value]])
  });
  const flush = () => { for (const fn of h.timers.splice(0)) fn(); };
  const show = point => { update('pivot.position', point); update('pivot.visible', true); update('transaction', 0); flush(); };
  return {h, driver, camera, update, flush, show};
}

test('two standalone Control presses set the orbit point once without suppressing keyboard input', () => {
  const h = harness(); h.ready(); h.driver();
  let prevented = 0;
  const key = (name, timeStamp, extra={}) => h.document.emit(name, {key:'Control', isTrusted:true,
    timeStamp, ctrlKey:name==='keydown', target:{closest:()=>null}, preventDefault(){prevented++;}, ...extra});
  key('keydown', 0); key('keyup', 30);
  assert.equal(h.sockets[0].sent.filter(s=>JSON.parse(s).kind==='setOrbitPoint').length, 0);
  key('keydown', 150); key('keydown', 170, {repeat:true}); key('keyup', 190);
  assert.equal(h.sockets[0].sent.filter(s=>JSON.parse(s).kind==='setOrbitPoint').length, 1);
  key('keydown', 220); key('keyup', 250);
  assert.equal(h.sockets[0].sent.filter(s=>JSON.parse(s).kind==='setOrbitPoint').length, 1);
  assert.equal(prevented, 0);
});

test('Control shortcuts, long holds, typing, focus loss, repeats and untrusted keys cannot select a pivot', () => {
  for (const reason of ['shortcut','hold','typing','blur','repeat','untrusted','timeout','toolbar']) {
    const h = harness(); h.ready(); h.driver();
    const key = (name, timeStamp, extra={}) => h.document.emit(name, {key:'Control',isTrusted:true,
      timeStamp,ctrlKey:name==='keydown',target:{closest:()=>null},...extra});
    key('keydown', 0); key('keyup', 20);
    if (reason==='blur') { h.setFocus(false); h.context.emit('blur'); h.setFocus(true); h.context.emit('focus'); }
    if (reason==='toolbar') { h.setUnder({}); h.document.emit('pointermove',{clientX:1,clientY:1}); }
    key('keydown', 100, {repeat:reason==='repeat',isTrusted:reason!=='untrusted',target:{closest:()=>reason==='typing'?{}:null}});
    if (reason==='shortcut') key('keydown',110,{key:'c'});
    key('keyup', reason==='hold'||reason==='timeout'?500:140);
    assert.equal(h.sockets[0].sent.filter(s=>JSON.parse(s).kind==='setOrbitPoint').length,0,reason);
  }
});

test('Shift plus double Control resumes Auto without picking a point or opening settings', () => {
  const h = harness(); h.ready(); h.driver();
  const key = (name, timeStamp, shiftKey=true) => h.document.emit(name, {key:'Control',isTrusted:true,
    timeStamp,shiftKey,ctrlKey:name==='keydown',target:{closest:()=>null}});
  key('keydown',0); key('keyup',20); key('keydown',120); key('keyup',140);
  assert.equal(h.sockets[0].sent.filter(s=>JSON.parse(s).kind==='autoRotationCenter').length,1);
  assert.equal(h.sockets[0].sent.filter(s=>JSON.parse(s).kind==='setOrbitPoint').length,0);
  key('keydown',200,false); key('keyup',220,false); key('keydown',260,true); key('keyup',280,true);
  assert.equal(h.sockets[0].sent.filter(s=>JSON.parse(s).kind==='autoRotationCenter').length,1, 'Mixed modifiers must not form a shortcut');
});

test('helper draws a projected dot despite the SDK visibility no-op without extra bridge traffic', () => {
  const {h, driver, camera, update, flush} = markerFixture();
  update('pivot.position', [0.4, 0.2, 0]);
  update('pivot.visible', true);
  update('transaction', 0);
  const before = driver.socket.sent.length;
  flush();
  assert.equal(driver.socket.sent.length, before, 'Local camera queries must not enter the bridge');
  assert.deepEqual(camera.reads, ['view.affine', 'view.perspective', 'view.extents']);
  assert.equal(h.elements.filter(e=>e.tagName==='div').length, 1);
  const dot = h.elements.find(e=>e.tagName==='div');
  assert.equal(dot.style.display, 'block');
  assert.equal(dot.style.left, '580px');
  assert.equal(dot.style.top, '320px');
  assert.match(dot.style.cssText, /pointer-events:none/);
  // Keep the marker attached to the world point after camera pan and zoom.
  const matrix = [...camera.matrix]; matrix[12] = 0.4;
  update('view.affine', matrix); update('transaction', 0); flush();
  assert.equal(dot.style.left, '500px');
  update('view.extents', [-1,-1,-1,1,1,100]); update('transaction', 0); flush();
  assert.equal(dot.style.top, '290px');
  update('pivot.visible', false);
  assert.equal(dot.style.display, 'none');
});

test('marker uses perspective projection and hides offscreen, behind camera and invalid points', () => {
  const {h, camera, show} = markerFixture();
  camera.perspective = true; camera.bounds = [-1,-1,1,1,1,100];
  show([1, 0.5, 0]);
  const dot = h.elements.find(e=>e.tagName==='div');
  assert.equal(dot.style.left, '540px'); assert.equal(dot.style.top, '335px');
  assert.ok(camera.reads.includes('view.frustum'));
  for (const point of [[100,0,0], [0,0,11], null, [0,'bad',0]]) {
    show(point); assert.equal(dot.style.display, 'none');
  }
});

test('Show orbit point setting hides immediately and preserves point selection when reenabled', () => {
  const {h, camera, show, flush} = markerFixture();
  show([0.4, 0.2, 0]); const dot = h.elements.find(e=>e.tagName==='div');
  const settings = showOrbitPoint => h.sockets[0].emit('message', {
    data: JSON.stringify({kind:'settings', enabled:true, captureReady:true, toggleKey:'F8', showOrbitPoint})
  });
  settings(false); assert.equal(dot.style.display, 'none');
  const readCount = camera.reads.length;
  show([0.8, 0, 0]); assert.equal(camera.reads.length, readCount);
  settings(true); flush();
  assert.equal(dot.style.display, 'block'); assert.equal(dot.style.left, '660px');
  h.setFocus(false); h.context.emit('blur'); assert.equal(dot.style.display, 'none');
  h.setFocus(true); h.context.emit('focus'); flush(); assert.equal(dot.style.display, 'block');
  h.sockets[0].close(); assert.equal(dot.style.display, 'none');
});

test('disconnect and late local replies never redraw a stale dot or enter reconnect queue', () => {
  const {h, driver, camera, show, flush} = markerFixture();
  show([0,0,0]); const dot = h.elements.find(e=>e.tagName==='div');
  camera.defer = true; h.context.emit('resize'); flush();
  assert.equal(camera.replies.length, 1);
  driver.socket.close(); assert.equal(dot.style.display, 'none');
  driver.send(camera.replies[0]);
  assert.equal(driver.queue.length, 0);
  assert.equal(dot.style.display, 'none');
});

test('canvas replacement and resizing reproject the dot and socket close disposes it', () => {
  const {h, driver, show, flush} = markerFixture();
  show([0,0,0]); const dot = h.elements.find(e=>e.tagName==='div');
  h.replaceCanvas(); h.context.emit('resize'); flush();
  assert.equal(dot.style.display, 'block');
  driver.close(); assert.equal(dot.removed, true);
});
