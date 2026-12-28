use std::fs;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, OnceLock};

use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use axum::Router;
use magic_context_dashboard_lib::serve::token_file::{read_token_file, TokenFile};
use magic_context_dashboard_lib::serve::{self, ServeOptions};
use magic_context_dashboard_lib::AppState;
use serde_json::json;
use tempfile::tempdir;
use tower::ServiceExt;

static FIXTURE_DB: OnceLock<PathBuf> = OnceLock::new();

fn fixture_db_path() -> Option<PathBuf> {
    FIXTURE_DB.get().cloned()
}

fn serve_options() -> ServeOptions {
    ServeOptions {
        host: IpAddr::V4(Ipv4Addr::LOCALHOST),
        port: 9077,
        allow_remote: false,
    }
}

fn request(path: &str) -> Request<Body> {
    Request::builder()
        .uri(path)
        .header(header::HOST, "127.0.0.1:9077")
        .body(Body::empty())
        .expect("request")
}

fn argv(values: &[&str]) -> Vec<String> {
    std::iter::once("magic-context-dashboard")
        .chain(values.iter().copied())
        .map(str::to_string)
        .collect()
}

fn dashboard_binary() -> PathBuf {
    PathBuf::from(std::env::var("DASHBOARD_BIN").expect("DASHBOARD_BIN"))
}

#[cfg(unix)]
fn set_mode(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("set permissions");
}

#[cfg(unix)]
#[test]
fn stable_token_file_accepts_owner_only_valid_file_and_rejects_other_modes() {
    let dir = tempdir().expect("tempdir");
    let token = "Abcdefghijklmnopqrstuvwxyz0123456789-._~";
    let path = dir.path().join("dashboard-token");
    fs::write(&path, format!("{token}\n")).expect("write token");
    set_mode(&path, 0o600);
    assert!(matches!(read_token_file(&path), TokenFile::Loaded(value) if value == token));
    assert!(matches!(
        read_token_file(&dir.path().join("missing")),
        TokenFile::Missing
    ));
    set_mode(&path, 0o644);
    assert!(matches!(read_token_file(&path), TokenFile::Rejected(_)));
}

#[test]
fn serve_args_default_to_loopback_and_require_remote_ack() {
    let defaults = serve::parse_serve_args(&argv(&["--serve"]))
        .expect("parse")
        .expect("serve options");
    assert_eq!(defaults.host, IpAddr::V4(Ipv4Addr::LOCALHOST));
    assert_eq!(defaults.port, 9077);
    assert!(!defaults.allow_remote);

    assert!(serve::parse_serve_args(&argv(&["--host", "0.0.0.0"]))
        .expect("parse")
        .is_none());
    assert!(serve::parse_serve_args(&argv(&["--serve", "--host", "0.0.0.0"])).is_err());

    let remote = serve::parse_serve_args(&argv(&[
        "--serve",
        "--host",
        "0.0.0.0",
        "--allow-remote",
    ]))
    .expect("parse")
    .expect("serve options");
    assert_eq!(remote.host, IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    assert!(remote.allow_remote);

    let custom_port = serve::parse_serve_args(&argv(&["--serve", "18080"]))
        .expect("parse")
        .expect("serve options");
    assert_eq!(custom_port.port, 18080);
}

#[test]
fn binary_without_serve_prints_usage_and_fails() {
    let output = Command::new(dashboard_binary())
        .output()
        .expect("run dashboard without arguments");
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).expect("stderr");
    assert!(stderr.contains("usage: magic-context-dashboard --serve"));
}

#[test]
fn binary_help_and_version_succeed() {
    let help = Command::new(dashboard_binary())
        .arg("--help")
        .output()
        .expect("run --help");
    assert!(help.status.success());
    let help_stdout = String::from_utf8(help.stdout).expect("help stdout");
    assert!(help_stdout.contains("usage: magic-context-dashboard --serve"));
    assert!(help_stdout.contains("[<port>]"));

    let version = Command::new(dashboard_binary())
        .arg("--version")
        .output()
        .expect("run --version");
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8(version.stdout).expect("version stdout"),
        "magic-context-dashboard 0.21.8\n"
    );
}

async fn get(app: &Router, path: &str) -> axum::response::Response {
    app.clone().oneshot(request(path)).await.expect("response")
}

#[tokio::test]
async fn router_serves_embedded_spa_assets_with_content_types() {
    let app = serve::build_router(
        Arc::new(AppState::with_resolver(|| None)),
        &serve_options(),
        "test-token".to_string(),
    );

    let index = get(&app, "/").await;
    assert_eq!(index.status(), StatusCode::OK);
    assert_eq!(
        index.headers()[header::CONTENT_TYPE],
        "text/html; charset=utf-8"
    );
    let body = to_bytes(index.into_body(), usize::MAX)
        .await
        .expect("index body");
    assert!(body.starts_with(b"<!DOCTYPE html>"));

    let asset = get(&app, "/assets/theme-boot.js").await;
    assert_eq!(asset.status(), StatusCode::OK);
    assert_eq!(
        asset.headers()[header::CONTENT_TYPE],
        "text/javascript; charset=utf-8"
    );

    let missing = get(&app, "/assets/missing.js").await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let nested_missing = get(&app, "/assets/nested/missing.js").await;
    assert_eq!(nested_missing.status(), StatusCode::NOT_FOUND);

    let api_wildcard = get(&app, "/api/unknown/path").await;
    assert_eq!(api_wildcard.status(), StatusCode::UNAUTHORIZED);

    let fallback = get(&app, "/sessions").await;
    assert_eq!(fallback.status(), StatusCode::OK);
    assert_eq!(
        fallback.headers()[header::CONTENT_TYPE],
        "text/html; charset=utf-8"
    );
}

#[tokio::test]
async fn dispatch_reads_fixture_database_health() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("context.db");
    {
        let conn = rusqlite::Connection::open(&db_path).expect("open fixture DB");
        conn.execute_batch(
            "CREATE TABLE memories (id INTEGER PRIMARY KEY);
             INSERT INTO memories (id) VALUES (1);",
        )
        .expect("create fixture schema");
    }
    FIXTURE_DB
        .set(db_path.clone())
        .expect("fixture DB path set once");
    let state = AppState::with_resolver(fixture_db_path);
    let health = serve::dispatch::dispatch(&state, "get_db_health", json!({}))
        .await
        .expect("dispatch get_db_health");
    assert_eq!(health["exists"], true);
    assert_eq!(health["path"], db_path.to_string_lossy().as_ref());
    let tables = health["table_counts"]
        .as_array()
        .expect("table_counts array");
    let memories = tables
        .iter()
        .find(|entry| entry["table_name"] == "memories")
        .expect("memories table count");
    assert_eq!(memories["row_count"], 1);
}
