//! End-to-end API tests against real PostgreSQL and Redis.
//!
//! Run with:
//!   TEST_DATABASE_URL=postgres://postgres:postgres@localhost:5432/fluxoryn_test \
//!   TEST_REDIS_URL=redis://localhost:6379 cargo test --test api
//!
//! Without these variables the tests are skipped (they print a notice and pass),
//! so `cargo test` works on machines without the services.

use std::time::Duration;

use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
    Router,
};
use fluxoryn::{build_state, config::Config, routes};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

fn test_config() -> Option<Config> {
    let database_url = std::env::var("TEST_DATABASE_URL").ok()?;
    let redis_url = std::env::var("TEST_REDIS_URL").ok()?;
    Some(Config {
        port: 0,
        database_url,
        redis_url,
        jwt_secret: "test-secret-test-secret-test-secret!".into(),
        jwt_ttl_hours: 1,
        frontend_origins: vec!["http://localhost:5173".into()],
        admin_emails: vec!["admin@fluxoryn.test".into()],
        db_max_connections: 5,
        run_migrations: true,
        max_concurrent_runs: 4,
        run_rate_limit_per_hour: 1000,
        guest_run_rate_limit_per_hour: 1000,
        instance_id: format!("test-{}", uuid::Uuid::new_v4()),
        log_json: false,
    })
}

async fn app() -> Option<Router> {
    let Some(cfg) = test_config() else {
        eprintln!("TEST_DATABASE_URL / TEST_REDIS_URL not set; skipping integration test");
        return None;
    };
    let (state, shutdown) = build_state(cfg).await.expect("state");
    // Keep background tasks alive for the duration of the test process.
    std::mem::forget(shutdown);
    Some(routes::router(state))
}

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("x-forwarded-for", format!("198.51.100.{}", rand_octet()));
    if let Some(t) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    let req = match body {
        Some(b) => req
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(b.to_string()))
            .unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, value)
}

fn rand_octet() -> u8 {
    (uuid::Uuid::new_v4().as_u128() % 250) as u8 + 1
}

async fn guest_token(app: &Router) -> String {
    let (s, v) = call(app, Method::POST, "/api/auth/guest", None, None).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v["token"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn health_meta_and_presets() {
    let Some(app) = app().await else { return };
    let (s, v) = call(&app, Method::GET, "/health/ready", None, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["database"], json!(true));

    let (s, v) = call(&app, Method::GET, "/api/meta", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["nodes"].as_array().unwrap().len(), 4);

    let (s, v) = call(&app, Method::GET, "/api/scenarios", None, None).await;
    assert_eq!(s, StatusCode::OK);
    let presets = v
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["is_preset"] == json!(true))
        .count();
    assert!(presets >= 5);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn auth_flow_and_permissions() {
    let Some(app) = app().await else { return };

    // Anonymous users cannot start runs.
    let (s, _) = call(&app, Method::POST, "/api/runs", None, Some(json!({}))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // Guests cannot save scenarios.
    let guest = guest_token(&app).await;
    let body = json!({"name": "Mine", "params": {"days": 60}});
    let (s, _) = call(
        &app,
        Method::POST,
        "/api/scenarios",
        Some(guest.as_str()),
        Some(body.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // Upgrading the guest to a registered user.
    let email = format!("user-{}@fluxoryn.test", uuid::Uuid::new_v4().simple());
    let reg = json!({"email": email, "password": "a-long-password", "display_name": "Ada"});
    let (s, v) = call(
        &app,
        Method::POST,
        "/api/auth/register",
        Some(guest.as_str()),
        Some(reg.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["user"]["role"], json!("user"));
    let token = v["token"].as_str().unwrap().to_string();

    // Duplicate email is a conflict.
    let (s, _) = call(&app, Method::POST, "/api/auth/register", None, Some(reg)).await;
    assert_eq!(s, StatusCode::CONFLICT);

    // Login works, wrong password does not.
    let (s, _) = call(
        &app,
        Method::POST,
        "/api/auth/login",
        None,
        Some(json!({"email": email, "password": "a-long-password"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call(
        &app,
        Method::POST,
        "/api/auth/login",
        None,
        Some(json!({"email": email, "password": "nope-nope-nope"})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // Registered user can save scenarios; invalid params are rejected with details.
    let (s, v) = call(&app, Method::POST, "/api/scenarios", Some(token.as_str()), Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let bad = json!({"name": "Bad", "params": {"days": 1}});
    let (s, v) = call(&app, Method::POST, "/api/scenarios", Some(token.as_str()), Some(bad)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!v["error"]["details"].as_array().unwrap().is_empty());

    // Presets cannot be modified by regular users.
    let preset = "/api/scenarios/00000000-0000-4000-8000-000000000001";
    let (s, _) = call(&app, Method::DELETE, preset, Some(token.as_str()), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_executes_to_completion_and_persists_frames() {
    let Some(app) = app().await else { return };
    let token = guest_token(&app).await;
    let body = json!({
        "scenario_id": "00000000-0000-4000-8000-000000000001",
        "params": {"days": 40, "shock": {"start_day": 10, "duration": 5, "multiplier": 1.8}},
        "speed": 60
    });
    let (s, run) = call(&app, Method::POST, "/api/runs", Some(token.as_str()), Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{run}");
    let id = run["id"].as_str().unwrap().to_string();
    assert_eq!(run["total_days"], json!(40));

    let mut status = String::new();
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let (_, v) = call(&app, Method::GET, &format!("/api/runs/{id}"), None, None).await;
        status = v["status"].as_str().unwrap_or_default().to_string();
        if status == "completed" {
            assert!(v["summary"]["improvement"].is_object());
            break;
        }
    }
    assert_eq!(status, "completed");

    let (s, v) = call(&app, Method::GET, &format!("/api/runs/{id}/frames"), None, None).await;
    assert_eq!(s, StatusCode::OK);
    let frames = v["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 40);
    assert_eq!(frames[0]["day"], json!(0));
    assert_eq!(frames[39]["day"], json!(39));
    assert!(frames[20]["demand_driven"]["nodes"][0]["buffer"]["top_of_green"].is_number());

    // A finished run can no longer be cancelled.
    let (s, _) = call(
        &app,
        Method::POST,
        &format!("/api/runs/{id}/cancel"),
        Some(token.as_str()),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_can_be_cancelled_by_owner_only() {
    let Some(app) = app().await else { return };
    let owner = guest_token(&app).await;
    let other = guest_token(&app).await;
    let (s, run) = call(
        &app,
        Method::POST,
        "/api/runs",
        Some(owner.as_str()),
        Some(json!({"params": {"days": 365}, "speed": 2})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{run}");
    let id = run["id"].as_str().unwrap().to_string();

    let (s, _) = call(
        &app,
        Method::POST,
        &format!("/api/runs/{id}/cancel"),
        Some(other.as_str()),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = call(
        &app,
        Method::POST,
        &format!("/api/runs/{id}/cancel"),
        Some(owner.as_str()),
        None,
    )
    .await;
    assert!(s == StatusCode::ACCEPTED || s == StatusCode::OK);

    let mut status = String::new();
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let (_, v) = call(&app, Method::GET, &format!("/api/runs/{id}"), None, None).await;
        status = v["status"].as_str().unwrap_or_default().to_string();
        if status == "cancelled" {
            break;
        }
    }
    assert_eq!(status, "cancelled");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn inquiries_are_stored_and_admin_only_readable() {
    let Some(app) = app().await else { return };
    let good = json!({"name": "Ada Lovelace", "email": "ada@example.com", "company": "Analytical",
                      "role": "COO", "topic": "consulting", "message": "Our inventory decisions come too late."});
    let (s, v) = call(&app, Method::POST, "/api/inquiries", None, Some(good)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    assert!(v["id"].is_string());

    let bad = json!({"name": "A", "email": "nope", "topic": "pricing", "message": "short"});
    let (s, v) = call(&app, Method::POST, "/api/inquiries", None, Some(bad)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["error"]["details"].as_array().unwrap().len(), 4);

    // Honeypot submissions are acknowledged but not stored.
    let bot = json!({"name": "Bot", "email": "b@example.com", "topic": "other", "message": "buy cheap things now", "website": "x"});
    let (s, v) = call(&app, Method::POST, "/api/inquiries", None, Some(bot)).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    assert!(v["id"].is_null());

    // Reading requires the admin role.
    let guest = guest_token(&app).await;
    let (s, _) = call(&app, Method::GET, "/api/inquiries", Some(guest.as_str()), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let reg = json!({"email": "admin@fluxoryn.test", "password": "a-long-password", "display_name": "Admin"});
    let (s, v) = call(&app, Method::POST, "/api/auth/register", None, Some(reg.clone())).await;
    let token = if s == StatusCode::CREATED {
        v["token"].as_str().unwrap().to_string()
    } else {
        let login = json!({"email": "admin@fluxoryn.test", "password": "a-long-password"});
        let (_, v) = call(&app, Method::POST, "/api/auth/login", None, Some(login)).await;
        v["token"].as_str().unwrap().to_string()
    };
    let (s, v) = call(&app, Method::GET, "/api/inquiries", Some(token.as_str()), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["email"] == json!("ada@example.com")));
}
