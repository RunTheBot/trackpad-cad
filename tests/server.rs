use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;
use trackpad_cad::{
    config::Store,
    server::{App, router},
};

fn fixture() -> (tempfile::TempDir, Arc<App>) {
    let dir = tempfile::tempdir().unwrap();
    let app = App::new(Store::open(dir.path(), None).unwrap(), true);
    (dir, app)
}
fn request(path: &str) -> axum::http::request::Builder {
    Request::builder()
        .uri(path)
        .header("host", "127.0.0.1:17831")
}
async fn json_body(response: axum::response::Response) -> Value {
    serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap()).unwrap()
}
#[tokio::test]
async fn fusion_frames_require_auth_and_never_replay_released_motion() {
    native_frames_require_auth_and_never_replay_released_motion("/api/fusion/frame").await;
}
#[tokio::test]
async fn inventor_frames_share_the_native_camera_contract() {
    native_frames_require_auth_and_never_replay_released_motion("/api/inventor/frame").await;
}
#[tokio::test]
async fn solidworks_frames_share_the_native_camera_contract() {
    native_frames_require_auth_and_never_replay_released_motion("/api/solidworks/frame").await;
}
#[tokio::test]
async fn fusion_keeps_the_camera_when_inventor_overlaps() {
    first_host_keeps_the_camera("/api/fusion/frame", "/api/inventor/frame").await;
}
#[tokio::test]
async fn inventor_keeps_the_camera_when_solidworks_overlaps() {
    first_host_keeps_the_camera("/api/inventor/frame", "/api/solidworks/frame").await;
}
async fn first_host_keeps_the_camera(first: &str, second: &str) {
    use std::sync::atomic::Ordering;
    use trackpad_cad::gesture::Motion;
    let (_dir, app) = fixture();
    let routes = router(app.clone());
    let token = json_body(
        routes
            .clone()
            .oneshot(request("/api/session").body(Body::empty()).unwrap())
            .await
            .unwrap(),
    )
    .await["token"]
        .as_str()
        .unwrap()
        .to_owned();
    let frame = json!({"session":"abcdef0123456789abcdef0123456789","context":"doc","active":true,"shift":false,"toggle":false,"resumeAuto":false,"pick":null,
        "camera":{"eye":[0,0,10],"target":[0,0,0],"up":[0,1,0],"width":20,"height":12,"perspective":false}});
    let post = |path: &str| {
        request(path)
            .method("POST")
            .header("content-type", "application/json")
            .header("origin", "http://127.0.0.1:17831")
            .header("x-trackpad-token", &token)
            .body(Body::from(frame.to_string()))
            .unwrap()
    };
    app.set_enabled(true);
    let opening = routes.clone().oneshot(post(first)).await.unwrap();
    assert!(json_body(opening).await["camera"].is_null());
    app.control.contacts_down.store(true, Ordering::Release);
    app.motions
        .send(Motion {
            orbit_y: 0.1,
            generation: app.control.generation.load(Ordering::Acquire),
            ..Motion::default()
        })
        .unwrap();
    let loser = routes.clone().oneshot(post(second)).await.unwrap();
    assert!(json_body(loser).await["camera"].is_null());
    let winner = routes.oneshot(post(first)).await.unwrap();
    let body = json_body(winner).await;
    assert!(!body["camera"].is_null(), "{body}");
}
async fn native_frames_require_auth_and_never_replay_released_motion(path: &str) {
    use std::sync::atomic::Ordering;
    use trackpad_cad::gesture::Motion;
    let (_dir, app) = fixture();
    let routes = router(app.clone());
    let session = routes
        .clone()
        .oneshot(request("/api/session").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let token = json_body(session).await["token"]
        .as_str()
        .unwrap()
        .to_owned();
    let frame = json!({"session":"abcdef0123456789abcdef0123456789","context":"part1","active":true,"shift":false,"toggle":false,"resumeAuto":false,"pick":null,
        "camera":{"eye":[0,0,10],"target":[0,0,0],"up":[0,1,0],"width":20,"height":12,"perspective":false}});
    let post = |value: &Value, authenticated: bool| {
        let builder = request(path)
            .method("POST")
            .header("content-type", "application/json");
        let builder = if authenticated {
            builder
                .header("origin", "http://127.0.0.1:17831")
                .header("x-trackpad-token", &token)
        } else {
            builder
        };
        builder.body(Body::from(value.to_string())).unwrap()
    };
    assert_eq!(
        routes
            .clone()
            .oneshot(post(&frame, false))
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    app.set_enabled(true);
    let first = routes.clone().oneshot(post(&frame, true)).await.unwrap();
    assert!(json_body(first).await["camera"].is_null());
    assert!(app.control.active.load(Ordering::Acquire));
    app.control.contacts_down.store(true, Ordering::Release);
    app.motions
        .send(Motion {
            orbit_y: 0.1,
            ..Motion::default()
        })
        .unwrap();
    let moved = routes.clone().oneshot(post(&frame, true)).await.unwrap();
    assert_ne!(
        json_body(moved).await["camera"]["eye"],
        frame["camera"]["eye"]
    );
    app.motions
        .send(Motion {
            orbit_y: 0.1,
            ..Motion::default()
        })
        .unwrap();
    app.control.contacts_down.store(false, Ordering::Release);
    let released = routes.clone().oneshot(post(&frame, true)).await.unwrap();
    assert!(json_body(released).await["camera"].is_null());
    let mut inactive = frame.clone();
    inactive["active"] = json!(false);
    routes.clone().oneshot(post(&inactive, true)).await.unwrap();
    assert!(!app.control.active.load(Ordering::Acquire));
    let mut invalid = frame;
    invalid["camera"]["up"] = json!([0, 0, 1]);
    assert_eq!(
        routes.oneshot(post(&invalid, true)).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    assert!(!app.control.active.load(Ordering::Acquire));
}
#[tokio::test]
async fn dashboard_and_discovery_have_expected_boundaries() {
    let (_dir, app) = fixture();
    let routes = router(app);
    let bad = routes
        .clone()
        .oneshot(
            Request::builder()
                .uri("/")
                .header("host", "evil.test:17831")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad.status(), StatusCode::FORBIDDEN);
    let home = routes
        .clone()
        .oneshot(request("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(home.status(), StatusCode::OK);
    assert!(
        home.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("frame-ancestors 'none'")
    );
    let discovery = routes
        .clone()
        .oneshot(
            request("/3dconnexion/nlproxy")
                .header("origin", "https://cad.onshape.com")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        discovery.headers()["access-control-allow-origin"],
        "https://cad.onshape.com"
    );
    assert_eq!(json_body(discovery).await["port"], 8181);
    let status = routes
        .oneshot(request("/api/status").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert!(!status.headers().contains_key("access-control-allow-origin"));
    assert_eq!(json_body(status).await["enabled"], false);
}
#[tokio::test]
async fn changes_require_local_origin_and_token_and_persist_atomically() {
    let (dir, app) = fixture();
    let routes = router(app.clone());
    let rejected = routes
        .clone()
        .oneshot(
            request("/api/enabled")
                .method("PUT")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"enabled":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rejected.status(), StatusCode::FORBIDDEN);
    let session = routes
        .clone()
        .oneshot(request("/api/session").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let token = json_body(session).await["token"]
        .as_str()
        .unwrap()
        .to_owned();
    let enabled = routes
        .clone()
        .oneshot(
            request("/api/enabled")
                .method("PUT")
                .header("origin", "http://127.0.0.1:17831")
                .header("x-trackpad-token", &token)
                .header("content-type", "application/json")
                .body(Body::from(r#"{"enabled":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(enabled.status(), StatusCode::NO_CONTENT);
    let mut settings = serde_json::to_value(app.settings.read().unwrap().clone()).unwrap();
    settings["rollSpeed"] = json!(2.);
    settings["rollThresholdDegrees"] = json!(3.5);
    settings["rollFilterStrength"] = json!(0.1);
    let saved = routes
        .clone()
        .oneshot(
            request("/api/settings")
                .method("PUT")
                .header("origin", "http://127.0.0.1:17831")
                .header("x-trackpad-token", &token)
                .header("content-type", "application/json")
                .body(Body::from(settings.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(saved.status(), StatusCode::NO_CONTENT);
    let filter = *app.control.roll_filter.lock().unwrap();
    assert_eq!(filter.threshold_degrees, 3.5);
    assert_eq!(filter.strength, 0.1);
    let persisted = Store::open(dir.path(), None).unwrap().settings;
    assert_eq!(persisted.roll_threshold_degrees, 3.5);
    assert_eq!(persisted.roll_filter_strength, 0.1);
    assert_eq!(
        Store::open(dir.path(), None).unwrap().settings.roll_speed,
        2.
    );
    settings["zoomSpeed"] = json!(-1.);
    let invalid = routes
        .oneshot(
            request("/api/settings")
                .method("PUT")
                .header("origin", "http://127.0.0.1:17831")
                .header("x-trackpad-token", &token)
                .header("content-type", "application/json")
                .body(Body::from(settings.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        Store::open(dir.path(), None).unwrap().settings.zoom_speed,
        1.
    );
}
#[tokio::test]
async fn native_picks_are_ignored_until_manual_is_enabled() {
    let (_dir, app) = fixture();
    let routes = router(app.clone());
    let session = routes
        .clone()
        .oneshot(request("/api/session").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let token = json_body(session).await["token"]
        .as_str()
        .unwrap()
        .to_owned();
    app.set_enabled(true);
    let mut settings = app.settings.read().unwrap().clone();
    assert!(settings.auto_rotation_center && !settings.show_orbit_point);
    settings.show_orbit_point = true;
    app.preview_settings(settings.clone()).unwrap();
    let send = async |pick: Value| {
        let frame = json!({"session":"abcdef0123456789abcdef0123456789","context":"doc","active":true,"pick":pick,
            "camera":{"eye":[0,0,10],"target":[0,0,0],"up":[0,1,0],"width":20,"height":12,"perspective":false}});
        let post = request("/api/solidworks/frame")
            .method("POST")
            .header("content-type", "application/json")
            .header("origin", "http://127.0.0.1:17831")
            .header("x-trackpad-token", &token)
            .body(Body::from(frame.to_string()))
            .unwrap();
        json_body(routes.clone().oneshot(post).await.unwrap()).await["orbitPoint"].clone()
    };
    assert_eq!(send(json!([1., 2., 3.])).await, json!([0., 0., 0.]));
    assert!(app.settings.read().unwrap().auto_rotation_center);
    // The ignored pick must not surface once Manual is chosen.
    settings.auto_rotation_center = false;
    app.preview_settings(settings).unwrap();
    assert_eq!(send(Value::Null).await, json!([0., 0., 0.]));
    assert_eq!(send(json!([1., 2., 3.])).await, json!([1., 2., 3.]));
}
