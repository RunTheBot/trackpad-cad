use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{sync::atomic::Ordering, time::Duration};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};
use trackpad_cad::{
    config::Store,
    gesture::Motion,
    server::{App, router},
};

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;
async fn connect(port: u16, path: &str, origin: &str) -> anyhow::Result<Socket> {
    let mut request = format!("ws://127.0.0.1:{port}{path}").into_client_request()?;
    request
        .headers_mut()
        .insert("host", "127.0.0.1:17831".parse()?);
    request.headers_mut().insert("origin", origin.parse()?);
    Ok(connect_async(request).await?.0)
}
async fn receive(socket: &mut Socket) -> Value {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            match socket.next().await.unwrap().unwrap() {
                Message::Text(text) => return serde_json::from_str(&text).unwrap(),
                Message::Ping(data) => socket.send(Message::Pong(data)).await.unwrap(),
                _ => {}
            }
        }
    })
    .await
    .expect("Timed out waiting for bridge message")
}
async fn send(socket: &mut Socket, value: Value) {
    socket
        .send(Message::Text(value.to_string().into()))
        .await
        .unwrap();
}
fn camera_read(property: &str) -> Value {
    match property {
        "model.extents" => json!([-1., -1., -1., 1., 1., 1.]),
        "pivot.position" => json!([0., 0., 0.]),
        "view.perspective" => json!(false),
        "view.affine" => json!([
            1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 10., 1.
        ]),
        "view.extents" => json!([-2., -2., -2., 2., 2., 2.]),
        _ => panic!("Unexpected read {property}"),
    }
}

#[tokio::test]
async fn released_double_tap_selects_surface_and_next_orbit_uses_it() {
    let directory = tempfile::tempdir().unwrap();
    let app = App::new(Store::open(directory.path(), None).unwrap(), true);
    app.enabled.store(true, Ordering::Release);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let routes = router(app.clone());
    let server = tokio::spawn(async move {
        axum::serve(listener, routes).await.unwrap();
    });
    let tab = "0123456789abcdef0123456789abcdef";
    let mut page = connect(port, &format!("/page?tab={tab}"), "https://cad.onshape.com")
        .await
        .unwrap();
    receive(&mut page).await;
    send(&mut page, json!({"active":true,"sdk":true,"shift":false,"url":"https://cad.onshape.com/documents/test"})).await;
    let mut socket = connect(port, &format!("/3dx?tab={tab}"), "https://cad.onshape.com")
        .await
        .unwrap();
    receive(&mut socket).await;
    send(
        &mut socket,
        json!([2, "mouse", "3dx_rpc:create", "3dconnexion:3dmouse"]),
    )
    .await;
    receive(&mut socket).await;
    send(&mut socket, json!([2,"controller","3dx_rpc:create","3dconnexion:3dcontroller","mouse0",{"name":"Onshape"}])).await;
    receive(&mut socket).await;
    send(
        &mut socket,
        json!([5, "wss://127.51.68.120/3dconnexion3dcontroller/controller0"]),
    )
    .await;
    send(
        &mut socket,
        json!([2,"ready","wss://127.51.68.120/3dconnexion#update",{"focus":true}]),
    )
    .await;
    assert_eq!(receive(&mut socket).await[1], "ready");
    assert!(!app.control.contacts_down.load(Ordering::Acquire));
    let mut manual = app.settings.read().unwrap().clone();
    manual.auto_rotation_center = false;
    app.preview_settings(manual).unwrap();
    send(&mut page, json!({"kind":"setOrbitPoint"})).await;
    let point = json!([0.7, 0.3, 0.]);
    let mut ray_writes = 0;
    let mut marker = false;
    loop {
        let event = receive(&mut socket).await;
        let call = &event[2];
        let property = call[4].as_str().unwrap();
        let read = call[2] == "self:read";
        let result = if read {
            match property {
                "pointer.position" => json!([0.7, 0.3, 9.]),
                "hit.lookat" => {
                    assert_eq!(ray_writes, 4);
                    point.clone()
                }
                _ => camera_read(property),
            }
        } else {
            match property {
                "hit.lookfrom" => {
                    ray_writes += 1;
                    assert_eq!(call[5], json!([0.7, 0.3, 9.]));
                }
                "hit.direction" => {
                    ray_writes += 1;
                    assert_eq!(call[5], json!([0., 0., -1.]));
                }
                "hit.aperture" | "hit.selectionOnly" => ray_writes += 1,
                "pivot.position" => assert_eq!(call[5], point),
                "pivot.visible" => marker = call[5].as_bool().unwrap(),
                "transaction" => {}
                _ => panic!("Double tap must not move the camera: {property}"),
            }
            Value::Null
        };
        send(&mut socket, json!([3, call[1], result])).await;
        if !read && property == "transaction" && call[5] == 0 {
            break;
        }
    }
    assert!(marker);
    // A round trip ensures the marker's commit was processed before a new contact generation.
    send(
        &mut socket,
        json!([2,"picked","wss://127.51.68.120/3dconnexion#update",{"focus":true}]),
    )
    .await;
    assert_eq!(receive(&mut socket).await[1], "picked");
    assert!(
        !app.settings.read().unwrap().auto_rotation_center,
        "A pick must stay in Manual mode"
    );
    app.control.contacts_down.store(true, Ordering::Release);
    let generation = app.control.generation.fetch_add(1, Ordering::AcqRel) + 1;
    app.motions
        .send(Motion {
            generation,
            roll: 0.1,
            ..Motion::default()
        })
        .unwrap();
    let mut selected_marker = false;
    let mut camera_written = false;
    loop {
        let event = receive(&mut socket).await;
        let call = &event[2];
        let property = call[4].as_str().unwrap();
        let read = call[2] == "self:read";
        if !read && property == "pivot.position" {
            assert_eq!(call[5], point);
            selected_marker = true;
        }
        if !read && property == "view.affine" {
            assert!(selected_marker);
            camera_written = true;
            let affine: [f64; 16] = serde_json::from_value(call[5].clone()).unwrap();
            let camera = glam::DMat4::from_cols_array(&affine);
            let screen = camera
                .inverse()
                .transform_point3(glam::DVec3::new(0.7, 0.3, 0.));
            assert!((screen - glam::DVec3::new(0.7, 0.3, -10.)).length() < 1e-10);
        }
        let result = if read {
            camera_read(property)
        } else {
            Value::Null
        };
        send(&mut socket, json!([3, call[1], result])).await;
        if camera_written && !read && property == "transaction" && call[5] == 0 {
            break;
        }
    }
    assert!(selected_marker);
    assert!(camera_written);
    send(&mut page, json!({"kind":"autoRotationCenter"})).await;
    tokio::time::timeout(Duration::from_secs(1), async {
        while !app.settings.read().unwrap().auto_rotation_center {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    page.close(None).await.unwrap();
    socket.close(None).await.unwrap();
    app.shutdown();
    server.abort();
}

#[tokio::test]
async fn native_roll_reaches_camera_and_canvas_loss_stops_it() {
    let directory = tempfile::tempdir().unwrap();
    let app = App::new(Store::open(directory.path(), None).unwrap(), true);
    app.enabled.store(true, Ordering::Release);
    app.control.contacts_down.store(true, Ordering::Release);
    let generation = app.control.generation.load(Ordering::Acquire);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let routes = router(app.clone());
    let server = tokio::spawn(async move {
        axum::serve(listener, routes).await.unwrap();
    });
    let tab = "0123456789abcdef0123456789abcdef";
    assert!(
        connect(port, &format!("/page?tab={tab}"), "https://evil.example")
            .await
            .is_err()
    );
    let mut page = connect(port, &format!("/page?tab={tab}"), "https://cad.onshape.com")
        .await
        .unwrap();
    assert_eq!(receive(&mut page).await["kind"], "settings");
    send(&mut page,json!({"active":true,"sdk":true,"shift":false,"url":"https://cad.onshape.com/documents/test"})).await;
    let mut socket = connect(port, &format!("/3dx?tab={tab}"), "https://cad.onshape.com")
        .await
        .unwrap();
    assert_eq!(receive(&mut socket).await[0], 0);
    send(
        &mut socket,
        json!([2, "mouse", "3dx_rpc:create", "3dconnexion:3dmouse"]),
    )
    .await;
    assert_eq!(receive(&mut socket).await[0], 3);
    send(&mut socket,json!([2,"controller","3dx_rpc:create","3dconnexion:3dcontroller","mouse0",{"name":"Onshape"}])).await;
    assert_eq!(receive(&mut socket).await[0], 3);
    send(
        &mut socket,
        json!([5, "wss://127.51.68.120/3dconnexion3dcontroller/controller0"]),
    )
    .await;
    // Onshape sends a large command/icon tree during startup; it must not tear down the session.
    send(
        &mut socket,
        json!([2,"icons","wss://127.51.68.120/3dconnexion#update",{"images":"x".repeat(400_000)}]),
    )
    .await;
    assert_eq!(receive(&mut socket).await[1], "icons");
    app.motions
        .send(Motion {
            generation,
            roll: 0.2,
            ..Motion::default()
        })
        .unwrap();
    let mut observed = false;
    let mut marker_visible = false;
    loop {
        let request = receive(&mut socket).await;
        let call = &request[2];
        let id = call[1].as_str().unwrap();
        let property = call[4].as_str().unwrap();
        let read = call[2] == "self:read";
        let result = if read {
            camera_read(property)
        } else {
            if property == "pivot.position" {
                assert_eq!(call[5], json!([0., 0., 0.]));
            } else if property == "pivot.visible" {
                marker_visible = call[5].as_bool().unwrap();
            }
            if property == "view.affine" {
                assert!(
                    marker_visible,
                    "Orbit marker must be shown before the camera frame"
                );
                assert!(!observed, "Queued motion was replayed after finger release");
                observed = true;
                assert!(call[5][1].as_f64().unwrap() > 0.1);
                assert_eq!(call[5][14], 10.);
                // Build a real backlog while the first camera write is awaiting its ACK.
                app.motions
                    .send(Motion {
                        generation,
                        roll: 0.4,
                        ..Motion::default()
                    })
                    .unwrap();
                tokio::time::timeout(Duration::from_secs(1), async {
                    while app.last_motion.lock().unwrap().roll != 0.4 {
                        tokio::task::yield_now().await;
                    }
                })
                .await
                .unwrap();
                // Physical lift must discard that backlog before the delayed ACK arrives.
                app.control.contacts_down.store(false, Ordering::Release);
                let released = app.control.generation.fetch_add(1, Ordering::AcqRel) + 1;
                app.motions
                    .send(Motion {
                        generation: released,
                        ..Motion::default()
                    })
                    .unwrap();
            }
            Value::Null
        };
        let ended = !read && property == "motion" && call[5] == false;
        send(&mut socket, json!([3, id, result])).await;
        if ended {
            break;
        }
    }
    assert!(observed);
    assert!(!marker_visible, "Finger release must hide the orbit marker");
    // Begin another orbit and let its frame commit before losing canvas focus.
    // This exercises a fresh cleanup transaction, not only closing an open frame.
    app.control.contacts_down.store(true, Ordering::Release);
    let resumed = app.control.generation.fetch_add(1, Ordering::AcqRel) + 1;
    app.motions
        .send(Motion {
            generation: resumed,
            roll: 0.1,
            ..Motion::default()
        })
        .unwrap();
    loop {
        let request = receive(&mut socket).await;
        let call = &request[2];
        let read = call[2] == "self:read";
        let property = call[4].as_str().unwrap();
        let result = if read {
            camera_read(property)
        } else {
            Value::Null
        };
        if property == "pivot.visible" {
            marker_visible = call[5].as_bool().unwrap();
        }
        send(&mut socket, json!([3, call[1], result])).await;
        if !read && property == "transaction" && call[5] == 0 {
            break;
        }
    }
    assert!(marker_visible);
    send(
        &mut socket,
        json!([2,"committed","wss://127.51.68.120/3dconnexion#update",{"focus":true}]),
    )
    .await;
    assert_eq!(receive(&mut socket).await[1], "committed");
    send(&mut page,json!({"active":false,"sdk":true,"shift":false,"url":"https://cad.onshape.com/documents/test"})).await;
    tokio::time::timeout(Duration::from_secs(1), async {
        while app.allowed(tab) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let mut cleanup = Vec::new();
    loop {
        let request = receive(&mut socket).await;
        let call = &request[2];
        cleanup.push((call[4].as_str().unwrap().to_owned(), call[5].clone()));
        if call[4] == "pivot.visible" {
            marker_visible = call[5].as_bool().unwrap();
        }
        let ended = call[4] == "motion" && call[5] == false;
        send(&mut socket, json!([3, call[1], null])).await;
        if ended {
            break;
        }
    }
    assert_eq!(
        cleanup,
        vec![
            ("transaction".into(), json!(1)),
            ("pivot.visible".into(), json!(false)),
            ("transaction".into(), json!(0)),
            ("motion".into(), json!(false)),
        ]
    );
    assert!(!marker_visible);
    app.motions
        .send(Motion {
            generation,
            roll: 0.4,
            ..Motion::default()
        })
        .unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_millis(75);
    while let Ok(Some(Ok(Message::Text(text)))) =
        tokio::time::timeout_at(deadline, socket.next()).await
    {
        let value: Value = serde_json::from_str(&text).unwrap();
        // A release is allowed; no new camera read or write may follow canvas loss.
        assert!(
            (value[2][4] == "motion" && value[2][5] == false)
                || (value[2][4] == "transaction" && value[2][5] == 0)
                || (value[2][4] == "pivot.visible" && value[2][5] == false)
        );
    }
    page.close(None).await.unwrap();
    socket.close(None).await.unwrap();
    app.shutdown();
    server.abort();
}

#[tokio::test]
async fn helper_is_notified_when_capture_becomes_ready_after_connecting() {
    let directory = tempfile::tempdir().unwrap();
    let app = App::new(Store::open(directory.path(), None).unwrap(), true);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let routes = router(app.clone());
    let server = tokio::spawn(async move {
        axum::serve(listener, routes).await.unwrap();
    });
    let mut socket = connect(
        port,
        "/page?tab=0123456789abcdef0123456789abcdef",
        "https://cad.onshape.com",
    )
    .await
    .unwrap();
    let settings = receive(&mut socket).await;
    assert_eq!(settings["captureReady"], false);
    assert_eq!(settings["showOrbitPoint"], false);
    app.capture.lock().unwrap().status.lock().unwrap().running = true;
    assert_eq!(receive(&mut socket).await["captureReady"], true);
    let mut next = app.settings.read().unwrap().clone();
    next.show_orbit_point = true;
    app.preview_settings(next).unwrap();
    assert_eq!(receive(&mut socket).await["showOrbitPoint"], true);
    socket.close(None).await.unwrap();
    app.shutdown();
    server.abort();
}
