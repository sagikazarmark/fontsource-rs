use std::{fs, path::Path, process::Command};

use serde_json::{Value, json};
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

const MANIFEST_SCHEMA: &str = include_str!("../../../schemas/fonts.schema.json");
const METADATA_SCHEMA: &str = include_str!("../../../schemas/metadata.schema.json");

fn validate_schema(schema: &str, value: &Value) {
    let schema = serde_json::from_str(schema).unwrap();
    let validator = jsonschema::draft7::new(&schema).unwrap();
    if let Err(error) = validator.validate(value) {
        panic!("{}: {error}", error.instance_path());
    }
}

#[test]
fn example_manifest_matches_schema() {
    let manifest = toml::from_str(include_str!("../../../fontsource.toml")).unwrap();
    validate_schema(MANIFEST_SCHEMA, &manifest);
}

#[test]
#[ignore = "downloads the locked example fonts and licenses"]
fn live_metadata_matches_schema_and_replays_offline() {
    let metadata = |mode: &str| {
        let result = Command::new(env!("CARGO_BIN_EXE_fontsource"))
            .args(["metadata", "--manifest", "../../fontsource.toml", mode])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        result.stdout
    };
    let locked = metadata("--locked");
    let document: Value = serde_json::from_slice(&locked).unwrap();
    validate_schema(METADATA_SCHEMA, &document);
    let families = document["families"].as_array().unwrap();
    assert_eq!(families.len(), 2);
    let inter = families.iter().find(|f| f["id"] == "inter").unwrap();
    assert_eq!(
        inter["packages"][0]["variants"][0]["axes"]["wght"]["max"].as_f64(),
        Some(900.0)
    );
    let verify = |file: &Value| {
        let path = file["path"].as_str().unwrap();
        let bytes = fs::read(path).unwrap();
        assert_eq!(file["sha256"], fontsource::sha256(&bytes), "{path}");
    };
    let mut count = 0;
    for package in families
        .iter()
        .flat_map(|f| f["packages"].as_array().unwrap())
    {
        verify(&package["license"]);
        let files = package["variants"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|v| v["subsets"].as_array().unwrap())
            .flat_map(|s| s["files"].as_array().unwrap());
        for file in files {
            verify(file);
            count += 1;
        }
    }
    assert_eq!(count, 5);
    assert_eq!(locked, metadata("--offline"));
}

fn sync(dir: &Path, url: &str, flags: &[&str], success: bool) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_fontsource"))
        .current_dir(dir)
        .args([
            "sync",
            "--base-url",
            url,
            "--npm-base-url",
            url,
            "--cache-dir",
            "cache",
        ])
        .args(flags)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr).into_owned();
    assert_eq!(result.status.success(), success, "{stderr}");
    stderr
}

#[tokio::test]
async fn locked_sync_replays_without_metadata_and_detects_corruption() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let manifest = dir.join("fontsource.toml");
    let lock = dir.join("fontsource.lock");
    let output = dir.join("fonts/abel-latin-400-normal.woff2");
    fs::write(&manifest, "[[fonts]]\nid='abel'\n").unwrap();
    let server = MockServer::start().await;
    let url = server.uri();
    sync(dir, &url, &["--locked"], false);
    Mock::given(path("/v1/packages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"abel":{"static":"5.3.1"}})))
        .expect(1)
        .mount(&server)
        .await;
    let bytes = b"wOF2demo data";
    Mock::given(path("/@fontsource/abel@5.3.1/LICENSE"))
        .respond_with(ResponseTemplate::new(200).set_body_string("demo license"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/fonts/abel@5.3.1/latin-400-normal.woff2"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(bytes, "font/woff2"))
        .expect(1)
        .mount(&server)
        .await;
    sync(dir, &url, &[], true);
    let pin = fs::read_to_string(&lock).unwrap();
    assert!(pin.contains(&fontsource::sha256(bytes)));
    assert!(pin.contains(&fontsource::sha256(b"demo license")));
    assert_eq!(fs::read_dir(dir.join("fonts")).unwrap().count(), 1);
    assert_eq!(fs::read(&output).unwrap(), bytes);

    fs::write(&output, "wOF2damaged").unwrap();
    sync(dir, &url, &["--offline"], true);
    assert_eq!(fs::read(&output).unwrap(), bytes);
    assert!(!dir.join("fonts/fonts.css").exists());
    // The mock has a WOFF2 signature but no valid tables. A late inspection
    // failure must not leak progress lines or a partial report to a consumer.
    let failed = Command::new(env!("CARGO_BIN_EXE_fontsource"))
        .current_dir(dir)
        .args([
            "metadata",
            "--offline",
            "--base-url",
            &url,
            "--npm-base-url",
            &url,
            "--cache-dir",
            "cache",
        ])
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert!(failed.stdout.is_empty());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("decoding"));
    server.verify().await;
    server.reset().await;
    let raw = dir
        .join("cache/files")
        .join(fontsource::sha256(bytes))
        .join(output.file_name().unwrap());
    fs::write(raw, b"wOF2broken").unwrap();
    fs::remove_file(&output).unwrap();
    sync(dir, &url, &["--offline"], false);
    Mock::given(path("/fonts/abel@5.3.1/latin-400-normal.woff2"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(b"wOF2changed", "font/woff2"))
        .expect(2)
        .mount(&server)
        .await;
    assert!(sync(dir, &url, &["--locked"], false).contains("SHA-256 mismatch"));
    Mock::given(path("/v1/packages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"abel":{"static":"5.3.1"}})))
        .expect(1)
        .mount(&server)
        .await;
    assert!(sync(dir, &url, &["--update"], false).contains("SHA-256 mismatch"));
    assert!(!output.exists());
    fs::write(&manifest, "[[fonts]]\nid='inter'\n").unwrap();
    assert!(sync(dir, &url, &["--locked"], false).contains("out of date"));
    assert_eq!(fs::read_to_string(lock).unwrap(), pin);
}

#[tokio::test]
async fn project_edits_output_and_outdated() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let manifest = dir.join("project/fontsource.toml");
    fs::create_dir(dir.join("project")).unwrap();
    fs::write(&manifest, "# web assets\n[output]\ndir = 'public'\n").unwrap();
    let server = MockServer::start().await;
    let url = server.uri();
    let run = |cmd: &str, args: &[&str]| {
        let result = Command::new(env!("CARGO_BIN_EXE_fontsource"))
            .current_dir(dir)
            .args([
                cmd,
                "--manifest",
                "project/fontsource.toml",
                "--base-url",
                &url,
                "--npm-base-url",
                &url,
                "--cache-dir",
                "cache",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap()
    };
    run("add", &["inter", "--axis", "wght", "--version", "5.2.0"]);
    assert!(
        fs::read_to_string(&manifest)
            .unwrap()
            .starts_with("# web assets")
    );
    Mock::given(path("/fonts/inter:vf@5.2.0/latin-wght-normal.woff2"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(b"wOF2abc", "font/woff2"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/@fontsource-variable/inter@5.2.0/LICENSE"))
        .respond_with(ResponseTemplate::new(200).set_body_string("demo license"))
        .expect(1)
        .mount(&server)
        .await;
    run("sync", &[]);
    assert!(
        dir.join("project/public/inter-latin-wght-normal.woff2")
            .exists()
    );
    run("sync", &["--offline", "--output", "elsewhere"]);
    assert!(dir.join("elsewhere/inter-latin-wght-normal.woff2").exists());
    Mock::given(path("/v1/packages"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"inter":{"static":"5.4.0","variable":"5.3.2"}})),
        )
        .expect(1)
        .mount(&server)
        .await;
    assert!(run("outdated", &[]).contains("5.2.0 -> 5.3.2 (pinned)"));
    run("remove", &["inter"]);
    run("add", &["abel", "--offline"]);
    let text = fs::read_to_string(&manifest).unwrap();
    assert!(text.contains("abel") && !text.contains("inter"));
}

#[tokio::test]
async fn output_and_cli_overrides_reuse_one_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let manifest = dir.join("config/fontsource.toml");
    fs::create_dir(dir.join("config")).unwrap();
    let config = r#"
[output]
dir = "public"
layout = "family"

[[fonts]]
id = "abel"
version = "5.3.1"
"#;
    fs::write(&manifest, config).unwrap();
    let server = MockServer::start().await;
    let url = server.uri();
    Mock::given(path("/fonts/abel@5.3.1/latin-400-normal.woff2"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(b"wOF2demo", "font/woff2"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/@fontsource/abel@5.3.1/LICENSE"))
        .respond_with(ResponseTemplate::new(200).set_body_string("demo license"))
        .expect(1)
        .mount(&server)
        .await;

    sync(dir, &url, &["-m", "config/fontsource.toml"], true);
    let family = dir.join("config/public/abel");
    assert!(family.join("abel-latin-400-normal.woff2").is_file());
    assert!(!family.join("licenses").exists());
    assert!(!dir.join("config/public/fonts.css").exists());
    let lock = dir.join("config/fontsource.lock");
    let original = fs::read(&lock).unwrap();

    sync(
        dir,
        &url,
        &[
            "-m",
            "config/fontsource.toml",
            "--offline",
            "--layout",
            "flat",
            "-o",
            "bundle",
        ],
        true,
    );
    assert!(dir.join("bundle/abel-latin-400-normal.woff2").is_file());
    assert!(!dir.join("bundle/licenses").exists());
    assert_eq!(fs::read(lock).unwrap(), original);
    assert_eq!(fs::read_to_string(manifest).unwrap(), config);
}

// Minimal SFNT with the required metric tables and a single mapping A -> glyph 1.
fn test_font() -> Vec<u8> {
    let mut data = vec![0u8; 12 + 4 * 16];
    data[..6].copy_from_slice(&[0, 1, 0, 0, 0, 4]);
    let cmap = vec![
        0, 0, 0, 1, 0, 3, 0, 1, 0, 0, 0, 12, 0, 6, 0, 12, 0, 0, 0, 65, 0, 1, 0, 1,
    ];
    let mut head = vec![0; 54];
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    for (i, (tag, table)) in [
        (b"cmap", cmap),
        (b"head", head),
        (b"hhea", vec![0; 36]),
        (b"maxp", vec![0, 0, 80, 0, 0, 2]),
    ]
    .into_iter()
    .enumerate()
    {
        let start = 12 + 16 * i;
        let offset = data.len() as u32;
        data[start..start + 4].copy_from_slice(tag);
        data[start + 8..start + 12].copy_from_slice(&offset.to_be_bytes());
        data[start + 12..start + 16].copy_from_slice(&(table.len() as u32).to_be_bytes());
        data.extend(table);
    }
    data
}

#[tokio::test]
async fn metadata_matches_schema_and_replays_offline_without_output() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(
        dir.join("fontsource.toml"),
        r#"
[output]
layout = "family"

[[fonts]]
id = "demo"
version = "5.0.0"
weights = [400]
format = "ttf"
subsets = ["latin", "latin-ext"]

[[fonts]]
id = "demo"
version = "5.0.0"
weights = [700]
format = "ttf"

[[fonts]]
id = "demo"
version = "6.0.1"
format = "ttf"
"#,
    )
    .unwrap();
    let server = MockServer::start().await;
    let url = server.uri();
    Mock::given(path("/v1/packages/demo/static/6.0.1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id":"demo", "kind":"static", "version":"6.0.1",
            "manifest":{"schemaVersion":1,"family":"Demo","sourceModified":"2026-01-01",
                "faces":[{"subset":"latin","style":"normal","weight":400,"sliceIndex":3,
                    "isVariable":false,"unicodeRange":"U+0041",
                    "sources":[{"filename":"demo-custom.woff2","format":"woff2"}]},
                    {"subset":"latin","style":"normal","weight":400,"sliceIndex":7,
                    "isVariable":false,"unicodeRange":"U+0042",
                    "sources":[{"filename":"demo-extra.woff2","format":"woff2"}]}],
                "entrypoints":{"index":[0,1]}},
            "metadata":{"schemaVersion":1,"id":"demo","family":"Demo","provider":"google",
                "category":"serif","variable":false,"weights":[400],"styles":["normal"],
                "subsets":["latin"],"defaultSubset":"latin"}
        })))
        .expect(1)
        .mount(&server)
        .await;
    for path_name in [
        "/fonts/demo@5.0.0/latin-400-normal.ttf",
        "/fonts/demo@5.0.0/latin-ext-400-normal.ttf",
        "/fonts/demo@5.0.0/latin-700-normal.ttf",
        "/fonts/demo@6.0.1/custom.ttf",
        "/fonts/demo@6.0.1/extra.ttf",
    ] {
        Mock::given(path(path_name))
            .respond_with(ResponseTemplate::new(200).set_body_raw(test_font(), "font/ttf"))
            .expect(1)
            .mount(&server)
            .await;
    }
    let licenses = [
        (
            "@fontsource/demo@5.0.0",
            "Static copyright\r\nLicense text\r\n",
        ),
        ("@fontsource/demo@6.0.1", "Another copyright\nLicense text"),
    ];
    for (package, text) in licenses {
        Mock::given(path(format!("/{package}/LICENSE")))
            .respond_with(ResponseTemplate::new(200).set_body_string(text))
            .expect(1)
            .mount(&server)
            .await;
    }
    let metadata = |flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_fontsource"))
            .current_dir(dir)
            .args([
                "metadata",
                "--base-url",
                &url,
                "--npm-base-url",
                &url,
                "--cache-dir",
                "cache",
            ])
            .args(flags)
            .output()
            .unwrap()
    };
    assert!(!metadata(&["--locked"]).status.success());
    let result = metadata(&[]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let json: Value = serde_json::from_slice(&result.stdout).unwrap();
    validate_schema(METADATA_SCHEMA, &json);
    assert_eq!(json["schemaVersion"], 1);
    assert_eq!(json.as_object().unwrap().len(), 2);
    assert!(!dir.join("fonts").exists());
    let lock = fs::read_to_string(dir.join("fontsource.lock")).unwrap();
    assert!(!lock.contains("cache"));
    let families = json["families"].as_array().unwrap();
    assert_eq!(families.len(), 1);
    assert_eq!(families[0]["id"], "demo");
    let packages = families[0]["packages"].as_array().unwrap();
    assert_eq!(packages.len(), 2);
    for (package, (_, text)) in packages.iter().zip(licenses) {
        let path = Path::new(package["license"]["path"].as_str().unwrap());
        assert!(path.is_absolute());
        assert_eq!(fs::read_to_string(path).unwrap(), text);
        assert!(lock.contains(&fontsource::sha256(text.as_bytes())));
    }
    let variants = &packages[0]["variants"];
    assert_eq!(variants[1]["weight"], 700);
    let subset = &variants[0]["subsets"][1];
    assert_eq!(subset["name"], "latin-ext");
    assert_eq!(subset["unicodeRange"], "U+0041");
    let file = Path::new(subset["files"][0]["path"].as_str().unwrap());
    assert!(file.is_absolute());
    assert_eq!(fs::read(file).unwrap(), test_font());
    assert_eq!(packages[1]["variants"][0]["subsets"][0]["sliceIndex"], 3);
    // Drop one ordinary face, then one opaque v6 slice. Both commands must
    // reject the partial lock even though all remaining hashes are correct.
    for index in [0, 2] {
        let mut partial: toml::Value = toml::from_str(&lock).unwrap();
        partial["fonts"][index]["files"]
            .as_array_mut()
            .unwrap()
            .pop();
        fs::write(
            dir.join("fontsource.lock"),
            toml::to_string(&partial).unwrap(),
        )
        .unwrap();
        let failed = metadata(&["--offline"]);
        assert!(!failed.status.success() && failed.stdout.is_empty());
        assert!(String::from_utf8_lossy(&failed.stderr).contains("incomplete lock entry"));
        assert!(sync(dir, &url, &["--locked"], false).contains("incomplete lock entry"));
        assert!(!dir.join("fonts").exists());
    }
    fs::write(dir.join("fontsource.lock"), &lock).unwrap();
    let offline = metadata(&["--offline"]);
    assert!(
        offline.status.success(),
        "{}",
        String::from_utf8_lossy(&offline.stderr)
    );
    assert_eq!(offline.stdout, result.stdout);
    sync(dir, &url, &["--offline"], true);
    assert_eq!(
        fs::read(dir.join("fonts/demo/demo-custom.ttf")).unwrap(),
        test_font()
    );
    assert_eq!(fs::read_dir(dir.join("fonts/demo")).unwrap().count(), 5);
    fs::write(packages[0]["license"]["path"].as_str().unwrap(), "tampered").unwrap();
    assert!(!metadata(&["--offline"]).status.success());
    assert_eq!(
        fs::read_to_string(dir.join("fontsource.lock")).unwrap(),
        lock
    );
}

#[tokio::test]
async fn info_and_add_use_catalog_details_before_editing() {
    let tmp = tempfile::tempdir().unwrap();
    let server = MockServer::start().await;
    let details = json!({
        "id":"abel", "family":"Abel", "subsets":["latin"], "weights":[400],
        "styles":["normal"], "defSubset":"latin", "variable":false, "lastModified":"2025-05-30",
        "category":"sans-serif","license":"OFL-1.1","type":"google","version":"v18","source":"demo",
        "npmVersion":"5.3.1","unicodeRange":{"latin":"U+0041"},"variants":{}
    });
    Mock::given(path("/v1/fonts/abel"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&details))
        .expect(3)
        .mount(&server)
        .await;
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_fontsource"))
            .current_dir(tmp.path())
            .args(["--base-url", &server.uri()])
            .args(args)
            .output()
            .unwrap()
    };
    let info = run(&["info", "abel", "--json"]);
    assert_eq!(
        serde_json::from_slice::<Value>(&info.stdout).unwrap(),
        details
    );
    let invalid = run(&["add", "abel", "--weights", "950"]);
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("available weights: [400]"));
    assert!(!tmp.path().join("fontsource.toml").exists());
    assert!(run(&["add", "abel"]).status.success());
}
