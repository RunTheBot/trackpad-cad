use crate::{
    capture::{Capture, Control},
    config::{Settings, Store},
    gesture::Motion,
    protocol::Protocol,
};
use anyhow::{Context, Result};
use axum::{
    Json, Router,
    body::Body,
    extract::{
        DefaultBodyLimit, Query, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, HeaderValue, Method, Request, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::{broadcast, watch};

const ORIGIN: &str = "https://cad.onshape.com";
pub struct App {
    pub store: Mutex<Store>,
    pub settings: RwLock<Settings>,
    pub enabled: AtomicBool,
    pub capture: Mutex<Capture>,
    pub control: Arc<Control>,
    pub motions: broadcast::Sender<Motion>,
    pub fusion: Mutex<crate::fusion::Bridge>,
    pub inventor: Mutex<crate::fusion::Bridge>,
    pub solidworks: Mutex<crate::fusion::Bridge>,
    pages: Mutex<HashMap<String, Page>>,
    settings_changed: watch::Sender<u64>,
    pub last_motion: Mutex<Motion>,
    token: String,
    no_capture: bool,
    shutdown_signal: watch::Sender<bool>,
    pub service_error: Mutex<Option<String>>,
}
#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Page {
    active: bool,
    sdk: bool,
    shift: bool,
    sketch: bool,
    url: String,
}
#[derive(Deserialize)]
struct Tab {
    tab: String,
}
impl App {
    pub fn new(store: Store, no_capture: bool) -> Arc<Self> {
        let settings = store.settings.clone();
        let (motions, _) = broadcast::channel(64);
        let fusion = Mutex::new(crate::fusion::Bridge::new(&motions));
        let inventor = Mutex::new(crate::fusion::Bridge::new(&motions));
        let solidworks = Mutex::new(crate::fusion::Bridge::new(&motions));
        let capture = Capture::start(settings.linux_device.clone(), motions.clone(), no_capture);
        let control = capture.control.clone();
        control
            .smoothing_ms
            .store(settings.smoothing_ms, Ordering::Relaxed);
        control
            .roll_smoothing_ms
            .store(settings.roll_smoothing_ms, Ordering::Relaxed);
        *control.roll_filter.lock().unwrap() = crate::gesture::RollFilter {
            threshold_degrees: settings.roll_threshold_degrees,
            strength: settings.roll_filter_strength,
        };
        let (settings_changed, _) = watch::channel(0);
        let (shutdown_signal, _) = watch::channel(false);
        let token = rand::random::<[u8; 32]>()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Arc::new(Self {
            enabled: AtomicBool::new(settings.start_enabled),
            settings: RwLock::new(settings),
            store: Mutex::new(store),
            capture: Mutex::new(capture),
            control,
            motions,
            fusion,
            inventor,
            solidworks,
            pages: Mutex::new(HashMap::new()),
            settings_changed,
            last_motion: Mutex::new(Motion::default()),
            token,
            no_capture,
            shutdown_signal,
            service_error: Mutex::new(None),
        })
    }
    fn refresh(&self) {
        // Only one native CAD host can own the pointer; the first in this order wins a tie.
        let native = NativeHost::ALL.into_iter().find_map(|host| {
            let bridge = host.bridge(self).lock().unwrap();
            bridge.active().then_some((bridge.shift, bridge.sketch))
        });
        let settings = self.settings.read().unwrap();
        let pages = self.pages.lock().unwrap();
        let active = pages
            .values()
            .find(|p| p.active && p.sdk && settings.allows_url(&p.url));
        self.control.fusion_scroll.store(
            native.is_some() && self.enabled.load(Ordering::Acquire),
            Ordering::Release,
        );
        self.control.shift.store(
            native.map_or_else(|| active.is_some_and(|p| p.shift), |(shift, _)| shift),
            Ordering::Release,
        );
        self.control.sketch.store(
            settings.sketch_pan
                && native.map_or_else(|| active.is_some_and(|p| p.sketch), |(_, sketch)| sketch),
            Ordering::Release,
        );
        self.control.active.store(
            self.enabled.load(Ordering::Acquire) && (native.is_some() || active.is_some()),
            Ordering::Release,
        );
    }
    pub fn allowed(&self, tab: &str) -> bool {
        if NativeHost::ALL.iter().any(|host| host.active(self)) {
            return false;
        }
        let settings = self.settings.read().unwrap();
        self.enabled.load(Ordering::Acquire)
            && self
                .pages
                .lock()
                .unwrap()
                .get(tab)
                .is_some_and(|p| p.active && p.sdk && settings.allows_url(&p.url))
    }
    fn changed(&self) {
        {
            let settings = self.settings.read().unwrap();
            *self.control.roll_filter.lock().unwrap() = crate::gesture::RollFilter {
                threshold_degrees: settings.roll_threshold_degrees,
                strength: settings.roll_filter_strength,
            };
        }
        self.control.roll_smoothing_ms.store(
            self.settings.read().unwrap().roll_smoothing_ms,
            Ordering::Relaxed,
        );
        self.control.smoothing_ms.store(
            self.settings.read().unwrap().smoothing_ms,
            Ordering::Relaxed,
        );
        self.refresh();
        self.settings_changed
            .send_modify(|n| *n = n.wrapping_add(1));
    }
    fn page_settings(&self) -> Value {
        let settings = self.settings.read().unwrap();
        let ready = self.capture.lock().unwrap().status.lock().unwrap().running;
        json!({"kind":"settings","enabled":self.enabled.load(Ordering::Acquire),"toggleKey":settings.toggle_key,"captureReady":ready,"showOrbitPoint":settings.show_orbit_point,"autoRotationCenter":settings.auto_rotation_center})
    }
    pub fn shutdown(&self) {
        self.enabled.store(false, Ordering::Release);
        self.control.active.store(false, Ordering::Release);
        self.capture.lock().unwrap().stop();
        self.shutdown_signal.send_replace(true);
        self.settings_changed
            .send_modify(|n| *n = n.wrapping_add(1));
    }
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Release);
        self.changed();
    }
    pub fn connected_tabs(&self) -> usize {
        self.pages.lock().unwrap().len()
    }
    pub fn apply_settings(&self, settings: Settings) -> Result<()> {
        settings.validate()?;
        let device_changed = settings.linux_device != self.settings.read().unwrap().linux_device;
        self.store.lock().unwrap().save(&settings)?;
        *self.settings.write().unwrap() = settings;
        if device_changed {
            self.retry_capture();
        }
        self.changed();
        Ok(())
    }
    pub fn preview_settings(&self, settings: Settings) -> Result<()> {
        settings.validate()?;
        let device = self.settings.read().unwrap().linux_device.clone();
        *self.settings.write().unwrap() = Settings {
            linux_device: device,
            ..settings
        };
        self.changed();
        Ok(())
    }
    pub fn retry_capture(&self) {
        self.set_enabled(false);
        let device = self.settings.read().unwrap().linux_device.clone();
        let mut capture = self.capture.lock().unwrap();
        capture.stop();
        *capture = Capture::restart_with_control(
            device,
            self.motions.clone(),
            self.no_capture,
            self.control.clone(),
        );
    }
}

async fn guard(State(app): State<Arc<App>>, request: Request<Body>, next: Next) -> Response {
    let host = request.headers().get("host").and_then(|h| h.to_str().ok());
    if host != Some("127.0.0.1:17831") {
        return StatusCode::FORBIDDEN.into_response();
    }
    let discovery = request.uri().path() == "/3dconnexion/nlproxy";
    if !matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    ) && (request
        .headers()
        .get("x-trackpad-token")
        .and_then(|h| h.to_str().ok())
        != Some(&app.token)
        || request
            .headers()
            .get("origin")
            .and_then(|h| h.to_str().ok())
            != Some("http://127.0.0.1:17831"))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("cache-control", HeaderValue::from_static("no-store"));
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    headers.insert("content-security-policy",HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self'; connect-src 'self' ws://127.0.0.1:17831; frame-ancestors 'none'"));
    if discovery {
        headers.insert(
            "access-control-allow-origin",
            HeaderValue::from_static(ORIGIN),
        );
        headers.insert(
            "access-control-allow-methods",
            HeaderValue::from_static("GET, OPTIONS"),
        );
        headers.insert(
            "access-control-allow-private-network",
            HeaderValue::from_static("true"),
        );
    }
    response
}
pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route(
            "/",
            get(|| async {
                Json(json!({"application":"TrackPad CAD","interface":"native desktop"}))
            }),
        )
        .route("/api/session", get(session))
        .route("/api/status", get(status))
        .route("/api/settings", put(settings))
        .route("/api/enabled", put(enabled))
        .route("/api/capture/retry", post(retry))
        .route("/api/fusion/frame", post(fusion_frame))
        .route("/api/inventor/frame", post(inventor_frame))
        .route("/api/solidworks/frame", post(solidworks_frame))
        // Compatibility discovery values. The helper redirects the resulting driver socket.
        .route(
            "/3dconnexion/nlproxy",
            get(|| async { Json(json!({"port":8181,"version":"1.4.8.21486"})) })
                .options(|| async { StatusCode::NO_CONTENT }),
        )
        .route("/page", get(page_upgrade))
        .route("/3dx", get(driver_upgrade))
        .layer(DefaultBodyLimit::max(32 * 1024))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}
async fn session(State(app): State<Arc<App>>) -> Json<Value> {
    Json(json!({"token":app.token}))
}
async fn status(State(app): State<Arc<App>>) -> Json<Value> {
    let capture = app.capture.lock().unwrap().status.lock().unwrap().clone();
    let settings = app.settings.read().unwrap().clone();
    let (settings_path, imported) = {
        let store = app.store.lock().unwrap();
        (store.path.clone(), store.imported)
    };
    let tabs = app.connected_tabs();
    let fusion_connected = app.fusion.lock().unwrap().connected();
    let inventor_connected = app.inventor.lock().unwrap().connected();
    let solidworks_connected = app.solidworks.lock().unwrap().connected();
    Json(
        json!({"platform":std::env::consts::OS,"enabled":app.enabled.load(Ordering::Acquire),"routing":app.control.active.load(Ordering::Acquire),"settings":settings,"settingsPath":settings_path,"importedLegacy":imported,"capture":capture,"connectedTabs":tabs,"fusionConnected":fusion_connected,"inventorConnected":inventor_connected,"solidworksConnected":solidworks_connected,"lastMotion":*app.last_motion.lock().unwrap()}),
    )
}
async fn settings(State(app): State<Arc<App>>, Json(settings): Json<Settings>) -> Response {
    match app.apply_settings(settings) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => bad(error),
    }
}
#[derive(Deserialize)]
struct Enabled {
    enabled: bool,
}
async fn enabled(State(app): State<Arc<App>>, Json(value): Json<Enabled>) -> StatusCode {
    app.set_enabled(value.enabled);
    StatusCode::NO_CONTENT
}
async fn retry(State(app): State<Arc<App>>) -> Response {
    app.enabled.store(false, Ordering::Release);
    app.changed();
    // Retry reuses the same control Arc so every focus gate still points at the current source.
    let result = tokio::task::spawn_blocking(move || {
        app.retry_capture();
    })
    .await;
    match result {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => bad(e.into()),
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum NativeHost {
    Fusion,
    Inventor,
    SolidWorks,
}
impl NativeHost {
    /// In order of precedence when two hosts claim the pointer during a lease overlap.
    const ALL: [Self; 3] = [Self::Fusion, Self::Inventor, Self::SolidWorks];
    fn bridge(self, app: &App) -> &Mutex<crate::fusion::Bridge> {
        match self {
            Self::Fusion => &app.fusion,
            Self::Inventor => &app.inventor,
            Self::SolidWorks => &app.solidworks,
        }
    }
    fn active(self, app: &App) -> bool {
        self.bridge(app).lock().unwrap().active()
    }
}
async fn fusion_frame(
    State(app): State<Arc<App>>,
    Json(frame): Json<crate::fusion::Frame>,
) -> Response {
    native_frame(app, frame, NativeHost::Fusion)
}
async fn inventor_frame(
    State(app): State<Arc<App>>,
    Json(frame): Json<crate::fusion::Frame>,
) -> Response {
    native_frame(app, frame, NativeHost::Inventor)
}
async fn solidworks_frame(
    State(app): State<Arc<App>>,
    Json(frame): Json<crate::fusion::Frame>,
) -> Response {
    native_frame(app, frame, NativeHost::SolidWorks)
}
fn native_frame(app: Arc<App>, mut frame: crate::fusion::Frame, host: NativeHost) -> Response {
    if let Err(error) = frame.validate() {
        return bad(error);
    }
    // Picking a point is opt-in: it does nothing until Manual is chosen in settings.
    if app.settings.read().unwrap().auto_rotation_center {
        frame.pick = None;
    }
    host.bridge(&app).lock().unwrap().update(&frame);
    // An earlier host owns the pointer during a lease overlap. The others still
    // drain their queued motion below but cannot move a camera or edit settings.
    let owner = !NativeHost::ALL
        .into_iter()
        .take_while(|other| *other != host)
        .any(|other| other.active(&app));
    if owner && frame.active && frame.toggle {
        app.enabled.fetch_xor(true, Ordering::AcqRel);
        app.changed();
    }
    if owner && frame.active && app.enabled.load(Ordering::Acquire) && frame.resume_auto {
        app.settings.write().unwrap().auto_rotation_center = true;
        app.changed();
    }
    app.refresh();
    let settings = app.settings.read().unwrap().clone();
    let allowed = owner && frame.active && app.enabled.load(Ordering::Acquire);
    let (camera, orbit_point) = {
        let mut bridge = host.bridge(&app).lock().unwrap();
        let camera = bridge.camera(&frame, &settings, &app.control, allowed);
        (camera, bridge.orbit_point(&frame, &settings))
    };
    let orbit_point = orbit_point.filter(|_| allowed && settings.show_orbit_point);
    match camera {
        Ok(camera) => Json(
            json!({"camera":camera,"orbitPoint":orbit_point,"enabled":app.enabled.load(Ordering::Acquire),
            "contactsDown":app.control.contacts_down.load(Ordering::Acquire),
            "toggleKey":settings.toggle_key,"autoRotationCenter":settings.auto_rotation_center}),
        )
        .into_response(),
        Err(error) => bad(error),
    }
}
fn bad(error: anyhow::Error) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"error":error.to_string()})),
    )
        .into_response()
}
fn allowed_origin(headers: &HeaderMap) -> bool {
    headers.get("origin").and_then(|h| h.to_str().ok()) == Some(ORIGIN)
}
fn valid_tab(tab: &str) -> bool {
    tab.len() == 32 && tab.bytes().all(|b| b.is_ascii_hexdigit())
}
async fn page_upgrade(
    State(app): State<Arc<App>>,
    Query(tab): Query<Tab>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !allowed_origin(&headers) || !valid_tab(&tab.tab) || app.pages.lock().unwrap().len() >= 16 {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.max_message_size(16 * 1024)
        .on_upgrade(move |socket| page_connection(app, tab.tab, socket))
}
async fn driver_upgrade(
    State(app): State<Arc<App>>,
    Query(tab): Query<Tab>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !allowed_origin(&headers) || !valid_tab(&tab.tab) {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.protocols(["wamp"])
        .max_message_size(1024 * 1024)
        .on_upgrade(move |socket| driver_connection(app, tab.tab, socket))
}
async fn page_connection(app: Arc<App>, tab: String, mut socket: WebSocket) {
    // Only one owner may update a tab's activation state.
    {
        let mut pages = app.pages.lock().unwrap();
        if pages.contains_key(&tab) {
            return;
        }
        pages.insert(tab.clone(), Page::default());
    }
    let mut changed = app.settings_changed.subscribe();
    let mut ping = tokio::time::interval(Duration::from_secs(1));
    let mut last_seen = std::time::Instant::now();
    let mut last_settings = app.page_settings();
    let initial = socket
        .send(Message::Text(last_settings.to_string().into()))
        .await;
    if initial.is_err() {
        app.pages.lock().unwrap().remove(&tab);
        app.refresh();
        return;
    }
    loop {
        tokio::select! {
            incoming=socket.recv()=>match incoming{
                Some(Ok(Message::Text(text)))=>{
                    last_seen=std::time::Instant::now();
                    let Ok(value)=serde_json::from_str::<Value>(&text)else{break};
                    if value.get("kind").and_then(Value::as_str)==Some("toggle") {app.enabled.fetch_xor(true,Ordering::AcqRel);app.changed();}
                    else if value.get("kind").and_then(Value::as_str)==Some("setOrbitPoint") {
                        if app.allowed(&tab)&&!app.settings.read().unwrap().auto_rotation_center {
                            let _=app.motions.send(Motion {set_orbit_point:true,generation:app.control.generation.load(Ordering::Acquire),..Motion::default()});
                        }
                    }
                    else if value.get("kind").and_then(Value::as_str)==Some("autoRotationCenter") {
                        if app.allowed(&tab) {
                            app.settings.write().unwrap().auto_rotation_center=true;
                            app.changed();
                        }
                    }
                    else if let Ok(page)=serde_json::from_value::<Page>(value){app.pages.lock().unwrap().insert(tab.clone(),page);app.changed();}
                },
                Some(Ok(Message::Pong(_)))=>last_seen=std::time::Instant::now(),
                Some(Ok(Message::Close(_)))|None|Some(Err(_))=>break,
                _=>{}
            },
            _=changed.changed()=>{last_settings=app.page_settings();if socket.send(Message::Text(last_settings.to_string().into())).await.is_err(){break;}},
            _=ping.tick()=>{
                let settings=app.page_settings();
                if settings!=last_settings {last_settings=settings;if socket.send(Message::Text(last_settings.to_string().into())).await.is_err(){break;}}
                if last_seen.elapsed()>Duration::from_secs(5)||socket.send(Message::Ping(Vec::new().into())).await.is_err(){break;}
            }
        }
    }
    app.pages.lock().unwrap().remove(&tab);
    app.changed();
}
async fn driver_connection(app: Arc<App>, tab: String, socket: WebSocket) {
    let (mut sender, mut receiver) = socket.split();
    let mut protocol = Protocol::default();
    protocol.configure(&app.settings.read().unwrap());
    let mut motions = app.motions.subscribe();
    let mut changes = app.settings_changed.subscribe();
    let mut watchdog = tokio::time::interval(Duration::from_millis(8));
    watchdog.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    if sender
        .send(Message::Text(Protocol::welcome().to_string().into()))
        .await
        .is_err()
    {
        return;
    }
    loop {
        let outgoing = tokio::select! {
            incoming=receiver.next()=>match incoming {
                Some(Ok(Message::Text(text)))=>{
                    let mut outgoing=synchronize_source(&app,&tab,&mut protocol);
                    let settings=app.settings.read().unwrap().clone();
                    match serde_json::from_str(&text).map_err(anyhow::Error::from).and_then(|value|protocol.message(&value,&settings,app.allowed(&tab))){Ok(out)=>{outgoing.extend(out);outgoing},Err(error)=>{tracing::warn!("Onshape protocol: {error}");break;}}
                },
                Some(Ok(Message::Ping(bytes)))=>{if sender.send(Message::Pong(bytes)).await.is_err(){break;}continue;},
                Some(Ok(Message::Close(_)))|None|Some(Err(_))=>break,
                _=>continue
            },
            incoming=motions.recv()=>match incoming {
                Ok(motion)=>{
                    let mut outgoing=synchronize_source(&app,&tab,&mut protocol);
                    if app.allowed(&tab)&&(motion.set_orbit_point||app.control.contacts_down.load(Ordering::Acquire))
                        &&motion.generation==app.control.generation.load(Ordering::Acquire){
                        *app.last_motion.lock().unwrap()=motion;
                        if motion.set_orbit_point {outgoing.extend(protocol.select_pivot());}
                        else {outgoing.extend(protocol.motion(motion));}
                    }
                    outgoing
                },
                Err(broadcast::error::RecvError::Lagged(_))=>protocol.cancel(),
                Err(broadcast::error::RecvError::Closed)=>break
            },
            _=changes.changed()=>{protocol.configure(&app.settings.read().unwrap());synchronize_source(&app,&tab,&mut protocol)},
            _=watchdog.tick()=>{let mut outgoing=synchronize_source(&app,&tab,&mut protocol);outgoing.extend(protocol.expire());outgoing}
        };
        let prepared_generation = protocol.source_generation();
        let picking_pivot = protocol.picking_pivot();
        // Cleanup may need its own transaction to redraw a hidden pivot. Permit
        // that begin only in a batch containing exclusively teardown messages.
        let cleanup_batch = outgoing.iter().all(|message| {
            message[0] != 8 || navigation_release(message) || transaction_begin(message)
        });
        for message in outgoing {
            let navigation_request = message[0] == 8;
            let release =
                navigation_release(&message) || (cleanup_batch && transaction_begin(&message));
            if navigation_request
                && !release
                && (!app.allowed(&tab)
                    || (!picking_pivot && !app.control.contacts_down.load(Ordering::Acquire))
                    || prepared_generation != app.control.generation.load(Ordering::Acquire))
            {
                for release in protocol.cancel() {
                    let _ = sender.send(Message::Text(release.to_string().into())).await;
                }
                break;
            }
            if sender
                .send(Message::Text(message.to_string().into()))
                .await
                .is_err()
            {
                return;
            }
        }
    }
}
fn navigation_release(message: &Value) -> bool {
    message[0] == 8
        && ((message[2][4] == "motion" && message[2][5] == false)
            || (message[2][4] == "pivot.visible" && message[2][5] == false)
            || (message[2][4] == "transaction" && message[2][5] == 0))
}
fn transaction_begin(message: &Value) -> bool {
    message[0] == 8 && message[2][4] == "transaction" && message[2][5] == 1
}
fn synchronize_source(app: &App, tab: &str, protocol: &mut Protocol) -> Vec<Value> {
    let context = app
        .pages
        .lock()
        .unwrap()
        .get(tab)
        .map(|page| page.url.clone());
    let mut outgoing = protocol.set_context(context.as_deref());
    if !app.allowed(tab) {
        outgoing.extend(protocol.cancel());
    }
    outgoing.extend(protocol.synchronize_source(
        app.control.generation.load(Ordering::Acquire),
        app.control.contacts_down.load(Ordering::Acquire),
    ));
    outgoing
}
pub async fn serve(app: Arc<App>) -> Result<()> {
    let listener=tokio::net::TcpListener::bind("127.0.0.1:17831").await.context("Port 17831 is in use. Exit the old TrackPad CAD tray application before starting this version.")?;
    let shutdown_app = app.clone();
    let mut shutdown = app.shutdown_signal.subscribe();
    // A suspended/closed Fusion process must not keep capture active. Recompute
    // its short focus lease even when no browser helper is connected.
    let lease_app = app.clone();
    let lease_watchdog = tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(50));
        loop {
            tick.tick().await;
            lease_app.refresh();
        }
    });
    let solidworks_loader = tokio::spawn(crate::solidworks::watch(app.clone()));
    let result = axum::serve(listener, router(app))
        .with_graceful_shutdown(async move {
            if !*shutdown.borrow() {
                tokio::select! {_=tokio::signal::ctrl_c()=>{},_=shutdown.changed()=>{}}
            }
            shutdown_app.shutdown();
        })
        .await;
    lease_watchdog.abort();
    solidworks_loader.abort();
    result.map_err(Into::into)
}
