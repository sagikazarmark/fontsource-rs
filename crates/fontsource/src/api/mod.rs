//! Private HTTP operations. Only the response models in `types` are generated.
use std::collections::HashMap;

use anyhow::Context;
use bytes::Bytes;
use serde::{Deserialize, de::DeserializeOwned};
use url::Url;

use crate::{Error, Result, transport::HttpClient};

#[rustfmt::skip]
#[allow(clippy::all)]
pub(crate) mod types;

pub(crate) const BASE_URL: &str = "https://api.fontsource.org";

#[derive(Clone, Debug)]
pub(crate) struct Api {
    pub(crate) base_url: Url,
    http: HttpClient,
}

#[derive(Default)]
pub(crate) struct FontQuery {
    pub subsets: Option<String>,
    pub weights: Option<String>,
    pub styles: Option<String>,
    pub variable: Option<bool>,
}

impl Api {
    pub(crate) fn new(base_url: &str, http: HttpClient) -> Result<Self> {
        let base_url = Url::parse(base_url.trim_end_matches('/')).context("parsing API URL")?;
        if base_url.cannot_be_a_base() {
            return Err(Error::Invalid("invalid API base URL".into()));
        }
        Ok(Self { base_url, http })
    }

    fn url(&self, path: &[&str]) -> Url {
        let mut url = self.base_url.clone();
        url.path_segments_mut()
            .expect("validated base URL")
            .pop_if_empty()
            .extend(path);
        url
    }

    pub(crate) async fn list_fonts(&self, query: FontQuery) -> Result<Vec<types::FontSummary>> {
        let mut url = self.url(&["v1", "fonts"]);
        for (key, value) in [
            ("subsets", query.subsets),
            ("weights", query.weights),
            ("styles", query.styles),
        ] {
            if let Some(value) = value {
                url.query_pairs_mut().append_pair(key, &value);
            }
        }
        if let Some(variable) = query.variable {
            url.query_pairs_mut()
                .append_pair("variable", if variable { "true" } else { "false" });
        }
        self.json(url).await
    }

    pub(crate) async fn get_font(&self, id: &str) -> Result<types::FontDetails> {
        self.json(self.url(&["v1", "fonts", id])).await
    }

    pub(crate) async fn versions(&self) -> Result<HashMap<String, types::PackageVersions>> {
        self.json(self.url(&["v1", "packages"])).await
    }

    pub(crate) async fn package(
        &self,
        id: &str,
        kind: &types::PackageOutputKind,
        version: &str,
    ) -> Result<types::PackageOutput> {
        self.json(self.url(&["v1", "packages", id, &kind.to_string(), version]))
            .await
    }

    pub(crate) async fn asset(&self, tag: &str, file: &str) -> Result<Vec<u8>> {
        self.download(&self.url(&["fonts", tag, file])).await
    }

    pub(crate) async fn download(&self, url: &Url) -> Result<Vec<u8>> {
        Ok(self.get(url).await?.into())
    }

    async fn json<T: DeserializeOwned>(&self, url: Url) -> Result<T> {
        let body = self.get(&url).await?;
        let json = body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&body);
        let mut decoder = serde_json::Deserializer::from_slice(json);
        let value = serde_path_to_error::deserialize(&mut decoder)
            .with_context(|| format!("decoding JSON from {url}"))?;
        decoder
            .end()
            .with_context(|| format!("trailing data from {url}"))?;
        Ok(value)
    }

    async fn get(&self, url: &Url) -> Result<Bytes> {
        #[derive(Deserialize)]
        struct ErrorBody {
            error: String,
        }

        let response = self
            .http
            .get(url)
            .await
            .with_context(|| format!("GET {url}"))?;
        let status = response.status();
        let body = response.into_body();
        if status != http::StatusCode::OK {
            let message = serde_json::from_slice::<ErrorBody>(&body)
                .map(|body| body.error)
                .unwrap_or_else(|_| format!("unexpected response from {url}"));
            return Err(Error::Http { status, message });
        }
        Ok(body)
    }
}
