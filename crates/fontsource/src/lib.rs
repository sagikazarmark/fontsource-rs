//! Fontsource catalog and font downloads.
//!
//! Use [`Client`] for catalog queries and verified downloads, or enable
//! `project` on native targets to manage manifests, version locks and build
//! metadata.
//!
//! # Cargo features
//!
//! - `reqwest` (default): enables `Client::new()`, `Client::default()` and
//!   `ClientBuilder::http_client()` with the reqwest backend. Disable default
//!   features and pass a [`TowerTransport`] to [`ClientBuilder::http_transport`]
//!   to build without reqwest.
//! - `project`: native project management, independent of the HTTP backend.
//!
//! ```no_run
//! # #[cfg(feature = "reqwest")]
//! # {
//! use fontsource::{Client, Font, Format};
//!
//! # async fn example() -> fontsource::Result<()> {
//! let client = Client::new();
//! let catalog = client.list_fonts().subsets(["latin-ext"]).send().await?;
//! let font = Font { format: Format::Ttf, ..Font::new("roboto") };
//! for file in client.resolve(&font).await? {
//!     let bytes = client.download(&file).await?;
//!     // Pass `bytes` to the application's font loader.
//! }
//! # Ok(())
//! # }
//! # }
//! ```

mod api;
#[cfg(not(target_arch = "wasm32"))]
mod cache;
mod client;
mod download;
mod models;
#[cfg(all(feature = "project", not(target_arch = "wasm32")))]
pub mod project;
#[cfg(all(feature = "project", not(target_arch = "wasm32")))]
pub use project::Project;
mod resolve;
pub mod transport;

pub use client::{Client, ClientBuilder, ListFonts};
#[cfg(not(target_arch = "wasm32"))]
pub use download::CachedFile;
pub use download::sha256;
pub use models::{FontDetails, FontSummary, FontVariant, FontVariantUrl, PackageVersions};
pub use resolve::{Asset, FaceSelection, Font, Format, ManifestFace};
pub use transport::{RequestBody, TowerTransport};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("Fontsource returned HTTP {status}: {message}")]
    Http {
        status: http::StatusCode,
        message: String,
    },
    #[error("Fontsource request failed: {0:#}")]
    Request(#[from] anyhow::Error),
    #[error("invalid font selection: {0}")]
    Invalid(String),
    #[error("not available offline: {0}")]
    Offline(String),
    #[error("invalid downloaded data for {0}")]
    InvalidData(String),
    #[error("SHA-256 mismatch for {0}")]
    Checksum(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
