#![cfg(all(feature = "reqwest", feature = "project", not(target_arch = "wasm32")))]

use std::fs;

use fontsource::{Client, Project, project::Mode};
use serde_json::json;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

async fn package(server: &MockServer, id: &str, version: &str) {
    Mock::given(path(format!(
        "/fonts/{id}@{version}/latin-400-normal.woff2"
    )))
    .respond_with(
        ResponseTemplate::new(200).set_body_raw(format!("wOF2{id}{version}"), "font/woff2"),
    )
    .expect(1)
    .mount(server)
    .await;
    Mock::given(path(format!("/@fontsource/{id}@{version}/LICENSE")))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!("License for {id}")))
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn selective_update_leaves_output_and_other_pins_alone() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let manifest = tmp.path().join("fontsource.toml");
    let cache = tmp.path().join("cache");
    fs::write(&manifest, "[[fonts]]\nid='abel'\n[[fonts]]\nid='roboto'\n")?;
    let project = Project::load(&manifest)?;
    let server = MockServer::start().await;
    let client = |offline| {
        Client::builder()
            .base_url(server.uri())
            .npm_base_url(server.uri())
            .cache_dir(Some(cache.clone()))
            .offline(offline)
            .build()
            .unwrap()
    };
    Mock::given(path("/v1/packages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "abel":{"static":"5.0.0"}, "roboto":{"static":"5.0.0"}
        })))
        .expect(1)
        .mount(&server)
        .await;
    package(&server, "abel", "5.0.0").await;
    package(&server, "roboto", "5.0.0").await;
    project.update(&client(false), None).await?;
    assert!(!tmp.path().join("fonts").exists());
    let paths = project.sync(&client(true)).await?;
    assert_eq!(fs::read(&paths[0])?, b"wOF2abel5.0.0");
    server.verify().await;
    server.reset().await;
    Mock::given(path("/v1/packages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "abel":{"static":"5.1.0"}, "roboto":{"static":"5.2.0"}
        })))
        .expect(1)
        .mount(&server)
        .await;
    package(&server, "abel", "5.1.0").await;
    project.update(&client(false), Some("abel")).await?;
    assert_eq!(fs::read(&paths[0])?, b"wOF2abel5.0.0");
    assert!(!fs::read_to_string(project.lock_path()?)?.contains("5.2.0"));
    project.with_mode(Mode::Locked).sync(&client(true)).await?;
    assert_eq!(fs::read(&paths[0])?, b"wOF2abel5.1.0");
    assert_eq!(fs::read(&paths[1])?, b"wOF2roboto5.0.0");
    fs::write(cache.join("keep.txt"), "unrelated")?;
    assert!(client(false).clean_cache()? > 0);
    assert_eq!(fs::read(cache.join("keep.txt"))?, b"unrelated");
    assert_eq!(client(false).clean_cache()?, 0);
    assert!(
        Project::load(manifest)?
            .metadata(&client(true))
            .await
            .is_err()
    );
    Ok(())
}
