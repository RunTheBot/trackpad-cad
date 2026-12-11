const {test}=require('node:test');
const assert=require('node:assert/strict');
const vm=require('node:vm');
const fs=require('node:fs');
const {webcrypto}=require('node:crypto');
function harness(platform='Linux x86_64'){
  const sockets=[],fetches=[],requests=[],observers=[],timers=[];
  const listeners=()=>{const all=new Map();return {addEventListener(name,fn){if(!all.has(name))all.set(name,[]);all.get(name).push(fn);},emit(name,event={}){for(const fn of all.get(name)||[])fn(event);}};};
  class Socket{
    static CONNECTING=0;static OPEN=1;static CLOSING=2;static CLOSED=3;
    constructor(url,protocols){Object.assign(this,listeners());this.url=String(url);this.protocols=protocols;this.readyState=0;this.sent=[];sockets.push(this);}
    send(value){this.sent.push(value);}open(){this.readyState=1;this.emit('open');}close(){this.readyState=3;this.emit('close');}
  }
  class Xhr{open(...args){requests.push(args);}}
  let current={isConnected:true,matches:()=>true},under=current,focused=true;
  const document={...listeners(),visibilityState:'visible',hasFocus:()=>focused,querySelector:()=>current,elementFromPoint:()=>under};
  const context={...listeners(),document,navigator:{platform},location:{href:'https://cad.onshape.com/documents/example'},crypto:webcrypto,WebSocket:Socket,XMLHttpRequest:Xhr,URL,Request,EventTarget,Event,MessageEvent,DOMException,CloseEvent:class extends Event{constructor(name,options){super(name);Object.assign(this,options);}},
    fetch:(...args)=>{fetches.push(args);return Promise.resolve({ok:true});},MutationObserver:class{constructor(fn){observers.push(fn);}observe(){}},
    setTimeout:fn=>{timers.push(fn);return timers.length;},clearTimeout(){},requestAnimationFrame:fn=>{timers.push(fn);return timers.length;}};
  context.window=context;vm.createContext(context);for(const file of ['driver-socket.js','onshape.js'])vm.runInContext(fs.readFileSync('extension/'+file,'utf8'),context);
  return {context,document,sockets,requests,fetches,timers,setUnder(value){under=value;},setFocus(value){focused=value;},replaceCanvas(){current.isConnected=false;current={isConnected:true,matches:()=>true};under=current;for(const fn of observers)fn();for(const fn of timers.splice(0))fn();},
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
