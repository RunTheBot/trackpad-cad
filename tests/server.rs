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
