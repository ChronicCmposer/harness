mod frontend_assets {
    include!(env!("DASHBOARD_FRONTEND_ASSETS_RS"));
}

#[test]
fn embedded_assets_round_trip() {
    let index = frontend_assets::get("index.html").expect("index.html");
    assert_eq!(index.content_type, "text/html; charset=utf-8");
    assert!(index.data.starts_with(b"<!DOCTYPE html>"));
    let boot = frontend_assets::get("assets/theme-boot.js").expect("assets/theme-boot.js");
    assert_eq!(boot.content_type, "text/javascript; charset=utf-8");
    assert!(!boot.data.is_empty());
    assert!(frontend_assets::get("missing-asset.txt").is_none());
}
