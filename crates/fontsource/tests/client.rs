#![cfg(feature = "reqwest")]

use fontsource::{Client, Error, Font, FontDetails, FontSummary, Format};
use serde_json::json;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path, query_param},
};

fn client(server: &MockServer) -> Client {
    Client::builder()
        .base_url(server.uri())
        .cache_dir(None)
        .build()
        .unwrap()
}

#[tokio::test]
async fn legacy_variants_and_additive_catalog_changes() {
    let mut details: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/abel.json")).unwrap();
    let abel: FontDetails = serde_json::from_value(details.clone()).unwrap();
    assert!(
        abel.variants["400"]["normal"]["latin"]
            .url
            .ttf
            .ends_with("latin-400-normal.ttf")
    );
    details["variants"] = json!({});
    assert!(
        serde_json::from_value::<FontDetails>(details)
            .unwrap()
            .variants
            .is_empty()
    );

    let mut catalog: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/fonts.json")).unwrap();
    catalog[0]["styles"] = json!(["oblique"]);
    catalog[0]["category"] = json!("new category");
    catalog[0]["futureField"] = json!(true);
    let server = MockServer::start().await;
    Mock::given(path("/v1/fonts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&catalog))
        .mount(&server)
        .await;
    let fonts: Vec<FontSummary> = client(&server).list_fonts().send().await.unwrap();
    catalog[0].as_object_mut().unwrap().remove("futureField");
    assert_eq!(serde_json::to_value(&fonts).unwrap(), catalog);
    assert_eq!(fonts[0].styles, ["oblique"]);
    assert!(
        fonts
            .iter()
            .any(|f| f.variable && f.subsets.contains(&"japanese".into()))
    );
}

#[tokio::test]
async fn v6_variant_with_only_a_woff2_url() {
    let server = MockServer::start().await;
    let mut details: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/abel.json")).unwrap();
    let url = json!({"woff2": "https://cdn.jsdelivr.net/fontsource/fonts/abel@6.0.0/latin-400-normal.woff2"});
    details["variants"]["400"]["normal"]["latin"]["url"] = url.clone();
    Mock::given(path("/v1/fonts/abel"))
        .respond_with(ResponseTemplate::new(200).set_body_json(details))
        .mount(&server)
        .await;

    let font = client(&server).get_font("abel").await.unwrap();
    let variant = &font.variants["400"]["normal"]["latin"];
    assert_eq!(serde_json::to_value(&variant.url).unwrap(), url);
}

#[tokio::test]
async fn malformed_json_identifies_the_endpoint_and_field() {
    let server = MockServer::start().await;
    let mut details: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/abel.json")).unwrap();
    details["variants"]["400"]["normal"]["latin"]["url"]["woff2"] = json!(42);
    Mock::given(path("/v1/fonts/abel"))
        .respond_with(ResponseTemplate::new(200).set_body_json(details))
        .mount(&server)
        .await;
    let error = client(&server)
        .get_font("abel")
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("/v1/fonts/abel"), "{error}");
    assert!(
        error.contains("variants.400.normal.latin.url.woff2"),
        "{error}"
    );
}

#[tokio::test]
async fn catalog_filters_are_comma_separated() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/fonts"))
        .and(query_param("weights", "400,700"))
        .and(query_param("subsets", "latin,latin-ext"))
        .and(query_param("styles", "normal,italic"))
        .and(query_param("variable", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&server)
        .await;
    client(&server)
        .list_fonts()
        .weights([400, 700])
        .subsets(["latin", "latin-ext"])
        .styles(["normal", "italic"])
        .variable(true)
        .send()
        .await
        .unwrap();
}

#[tokio::test]
async fn http_status_survives_declared_and_undeclared_errors() {
    let server = MockServer::start().await;
    for status in [404, 429] {
        let id = format!("font-{status}");
        Mock::given(path(format!("/v1/fonts/{id}")))
            .respond_with(
                ResponseTemplate::new(status)
                    .set_body_json(json!({"status":status,"error":"test"})),
            )
            .mount(&server)
            .await;
        let error = client(&server).get_font(&id).await.unwrap_err();
        assert!(
            matches!(error, Error::Http {status: code, message} if code == status && message == "test")
        );
    }
}

#[tokio::test]
async fn package_snapshot_distinguishes_static_and_variable_versions() {
    let server = MockServer::start().await;
    Mock::given(path("/v1/packages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "inter":{"static":"5.3.1","variable":"5.3.2","future":true}
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/fonts/inter:vf@5.3.2/latin-wght-normal.woff2"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(b"wOF2\xff\x01", "font/woff2"))
        .expect(1)
        .mount(&server)
        .await;
    let client = client(&server);
    let mut font = Font::new("inter");
    assert_eq!(client.resolve(&font).await.unwrap()[0].version, "5.3.1");
    font.axis = Some("wght".into());
    let files = client.resolve(&font).await.unwrap();
    assert_eq!(client.download(&files[0]).await.unwrap(), b"wOF2\xff\x01");
    font.weights = vec![400];
    assert!(matches!(
        client.resolve(&font).await,
        Err(Error::Invalid(_))
    ));
}

#[tokio::test]
async fn v6_uses_manifest_filenames_and_requires_every_requested_face() {
    let server = MockServer::start().await;
    let face = |index: i32| {
        json!({
            "subset":"latin", "style":"normal", "weight":400, "sliceIndex":index,
            "isVariable":false, "unicodeRange":"U+0000-00FF",
            "sources":[{"filename":format!("demo-custom-{index}.woff2"),"format":"woff2"}]
        })
    };
    Mock::given(path("/v1/packages/demo/static/6.0.1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id":"demo", "kind":"static", "version":"6.0.1",
            "manifest":{"schemaVersion":1,"family":"Demo","sourceModified":"2026-01-01",
                "faces":[face(2),face(1)],"entrypoints":{"index":[0,1]}},
            "metadata":{"schemaVersion":1,"id":"demo","family":"Demo","provider":"google",
                "category":"serif","variable":false,"weights":[400],"styles":["normal"],
                "subsets":["latin"],"defaultSubset":"latin"}
        })))
        .mount(&server)
        .await;
    let client = client(&server);
    let mut font = Font {
        version: Some("6.0.1".into()),
        ..Font::new("demo")
    };
    let files = client.resolve(&font).await.unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].filename().unwrap(), "demo-custom-1.woff2");
    assert_eq!(files[1].file, "custom-2.woff2");
    font.format = Format::Ttf;
    assert_eq!(client.resolve(&font).await.unwrap()[0].file, "custom-1.ttf");
    font.weights = vec![400, 700];
    assert!(matches!(
        client.resolve(&font).await,
        Err(Error::Invalid(_))
    ));
}
