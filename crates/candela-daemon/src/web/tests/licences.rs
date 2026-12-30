//! `GET /api/licences/{which}`.

use super::{NOT_FOUND, TestApp};

#[tokio::test]
async fn candelas_own_licence_comes_with_its_notice() {
    let app = TestApp::new("licences");
    let v = app.get("/api/licences/candela").await;
    let text = v["text"].as_str().unwrap();
    assert!(text.starts_with("Candela\nCopyright") && text.contains("TERMS AND CONDITIONS FOR USE"), "{text}");
    // Open source: the plain Apache License, without a condition beside it.
    assert!(text.contains("Apache License, Version 2.0") && !text.contains("Commons Clause"), "{text}");
    // The others' file comes with the packages, not with a build from the source.
    let (status, v) = app.call("GET", "/api/licences/others", None, &[]).await;
    assert_eq!(status, NOT_FOUND, "{v}");
    assert!(v.to_string().contains("THIRD-PARTY-LICENSES.txt"), "{v}");
    assert_eq!(app.call("GET", "/api/licences/nothing", None, &[]).await.0, NOT_FOUND);
}
