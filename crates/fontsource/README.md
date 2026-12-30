# fontsource

[![crates.io](https://img.shields.io/crates/v/fontsource?style=flat-square)](https://crates.io/crates/fontsource)
[![docs.rs](https://img.shields.io/docsrs/fontsource?style=flat-square)](https://docs.rs/fontsource)
[![Rust version](https://img.shields.io/crates/msrv/fontsource?style=flat-square)](https://crates.io/crates/fontsource)

**Query the Fontsource catalog, resolve package versions and download verified font files in Rust.**

Use `Client` for catalog queries and downloads, or `Project` to share a
manifest and lockfile with the [command-line tool](https://github.com/sagikazarmark/fontsource).

## Quick start

With Rust 1.91 or later, add the library and Tokio to a native application:

```bash
cargo add fontsource
cargo add tokio --features rt,macros
```

In `src/main.rs`, print the IDs of families with a Latin Extended subset:

```rust
use fontsource::Client;

#[tokio::main(flavor = "current_thread")]
async fn main() -> fontsource::Result<()> {
    let client = Client::new();
    for font in client.list_fonts().subsets(["latin-ext"]).send().await? {
        println!("{}", font.id);
    }
    Ok(())
}
```

Run `cargo run` with internet access to query the catalog.

## Feature flags

| Feature | Default | Description |
|---|:---:|---|
| `reqwest` | ✅ | Enable `Client::new()` and configure a custom `reqwest::Client`. Disable for a Tower-only client. |
| `project` | | Enable `Project` on native targets with either transport. Needs C/C++ for WOFF and WOFF2 decoding. |

## Project API

Start with a locked manifest created by `fontsource sync` and enable project support:

```bash
cargo add fontsource --features project
cargo add anyhow
```

```rust
use fontsource::{Client, Project, project::Mode};

async fn build_fonts() -> anyhow::Result<()> {
    let client = Client::new();
    let project = Project::load("fontsource.toml")?.with_mode(Mode::Locked);
    for family in project.metadata(&client).await?.families {
        for package in family.packages {
            println!("{}: {}", package.name, package.license.file.path.display());
            for variant in package.variants {
                for subset in variant.subsets {
                    for source in subset.files {
                        println!("{}", source.file.path.display());
                    }
                }
            }
        }
    }
    Ok(())
}
```

`Project::load` reads the manifest. `Mode::Normal` (default) permits lockfile
creation, `Mode::Locked` requires matching pins, and `Mode::Update` refreshes
promoted versions. An offline client always requires a lock. `project.sync()`,
`project.update()` and `project.outdated()` take a client; `update` also
takes an optional family ID. Pass a text sample and optional family ID to
`project.coverage()` to check local files. The project API returns typed
results without printing. `Project::add` and `Project::remove` edit a manifest
on disk; reload it before resolving again.

## Client API

The `reqwest` feature is enabled by default. It provides `Client::new()`,
`Client::default()` and `ClientBuilder::http_client()` for a custom
`reqwest::Client`. To select that backend explicitly:

```toml
[dependencies]
fontsource = { version = "0.1", default-features = false, features = ["reqwest"] }
```

The optional `project` feature works with either HTTP backend.

```rust
use fontsource::{Client, Font, Format};

async fn example() -> fontsource::Result<()> {
    let client = Client::new();
    let catalog = client.list_fonts()
        .subsets(["latin", "latin-ext"])
        .weights([400, 700])
        .variable(true)
        .send().await?;
    let details = client.get_font("roboto").await?;

    let font = Font { format: Format::Ttf, ..Font::new("roboto") };
    for asset in client.resolve(&font).await? {
        let bytes = client.download(&asset).await?;
        let license = client.download_license(&asset, None).await?;
        // Or write to a directory on native targets:
        let checksum = client.download_to(&asset, "fonts").await?;
    }
    Ok(())
}
```

`list_fonts().send()` returns `Vec<FontSummary>` and `get_font()` returns
`FontDetails`, including static variants indexed by weight, style and subset.
`versions()` returns a map of family IDs to `PackageVersions`. Its first call
(including implicit calls during unpinned resolution) snapshots `/v1/packages`
for the client and its clones.

Pre-v6 files use versioned CDN names; availability is checked
when fetching the bytes. For v6 the resolver reads the package manifest and
includes every matching slice. In `get_font` results, `url.woff` and `url.ttf`
are empty strings when the catalog only advertises WOFF2. They are omitted
from the corresponding JSON output.
Pass a stored `Asset` with `sha256` set to verify an exact file on download.

On native targets `client.cache_font(&asset)` and `client.cache_license(&asset,
None)` return a `CachedFile` with the absolute path and SHA-256 when awaited.
Native clients use Tokio and cache verified downloads in the platform cache
directory (`$XDG_CACHE_HOME/fontsource` or `~/.cache/fontsource` on Linux).
Override with `--cache-dir` or `Client::builder().cache_dir(Some(path))`;
use `.cache_dir(None)` for memory-only operation. The browser WASM build
supports catalog access, resolution and byte downloads without filesystem APIs.
The builder also accepts `.base_url(...)` and `.http_client(...)` for a custom
`reqwest::Client` with your own timeouts.

## Tower and Cloudflare Workers

Tower works without `reqwest`. For a Cloudflare Worker on `wasm32-unknown-unknown`:

```toml
[dependencies]
fontsource = { version = "0.1", default-features = false }
tower-worker-fetch = "0.4"
```

With `reqwest` disabled, supply a transport to the builder. Catalog queries,
package lookups, font downloads and license requests all use it.

```rust
use fontsource::{Client, TowerTransport};
use tower_worker_fetch::FetchService;

async fn catalog() -> fontsource::Result<Vec<fontsource::FontSummary>> {
    let client = Client::builder()
        .http_transport(TowerTransport::new(FetchService::new()))
        .build()?;
    client.list_fonts().subsets(["latin-ext"]).send().await
}
```

See [the Worker example](https://github.com/sagikazarmark/fontsource/blob/main/crates/fontsource/examples/worker.rs). A custom
service receives `http::Request<fontsource::RequestBody>` (`Full<Bytes>`)
and returns `http::Response<B>` for an `http_body::Body`. Each request
polls readiness on its own service clone, then collects the response body
before decoding it. Configure deadlines, redirects and middleware on the
service. Worker builds do not need a Tokio runtime.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.
