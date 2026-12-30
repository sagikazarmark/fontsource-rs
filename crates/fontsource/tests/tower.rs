use bytes::Bytes;
use fontsource::{Client, Font, PackageVersions, RequestBody, TowerTransport};
use http::{Request, Response};
use http_body_util::Full;
use std::convert::Infallible;

#[tokio::test]
async fn tower_carries_catalog_package_font_and_license_requests() {
    let service = tower::service_fn(|request: Request<RequestBody>| async move {
        assert_eq!(request.method(), http::Method::GET);
        let uri = request.uri().to_string();
        let (mime, data): (_, &[u8]) = match uri.as_str() {
            "https://example.test/api/v1/fonts?weights=400%2C700" => ("application/json", b"[]"),
            "https://example.test/api/v1/fonts/abel" => {
                ("application/json", include_bytes!("fixtures/abel.json"))
            }
            "https://example.test/api/v1/packages" => {
                ("application/json", br#"{"demo":{"static":"5.0.0"}}"#)
            }
            "https://example.test/api/fonts/demo@5.0.0/latin-400-normal.woff2" => {
                ("font/woff2", b"wOF2\xff\xfe")
            }
            "https://cdn.jsdelivr.net/npm/@fontsource/demo@5.0.0/LICENSE" => {
                ("text/plain", b"my license")
            }
            _ => panic!("unexpected URI: {uri}"),
        };
        Ok::<_, Infallible>(
            Response::builder()
                .header("Content-Type", mime)
                .body(Full::new(Bytes::copy_from_slice(data)))
                .unwrap(),
        )
    });
    let client = Client::builder()
        .cache_dir(None)
        .base_url("https://example.test/api/")
        .http_transport(TowerTransport::new(service))
        .build()
        .unwrap();
    assert!(
        client
            .list_fonts()
            .weights([400, 700])
            .send()
            .await
            .unwrap()
            .is_empty()
    );
    let details = client.get_font("abel").await.unwrap();
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/abel.json")).unwrap();
    assert_eq!(serde_json::to_value(details).unwrap(), expected);
    let versions: &PackageVersions = &client.versions().await.unwrap()["demo"];
    assert_eq!(versions.r#static.as_deref(), Some("5.0.0"));
    let files = client.resolve(&Font::new("demo")).await.unwrap();
    assert_eq!(client.download(&files[0]).await.unwrap(), b"wOF2\xff\xfe");
    assert_eq!(
        client.download_license(&files[0], None).await.unwrap(),
        b"my license"
    );
}
