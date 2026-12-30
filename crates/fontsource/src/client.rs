use std::{collections::HashMap, sync::Arc};

use tokio::sync::OnceCell;

use crate::{Error, FontDetails, FontSummary, PackageVersions, Result, api, transport::HttpClient};

/// Reuse one client for a catalog session. The first unpinned resolution
/// takes a snapshot of the published versions, shared across clones.
#[derive(Clone, Debug)]
pub struct Client {
    pub(crate) api: api::Api,
    pub(crate) npm_base_url: url::Url,
    versions: Arc<OnceCell<HashMap<String, PackageVersions>>>,
    pub(crate) offline: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) cache: Option<std::path::PathBuf>,
}

pub struct ClientBuilder {
    base_url: String,
    npm_base_url: String,
    http: Option<HttpClient>,
    offline: bool,
    #[cfg(not(target_arch = "wasm32"))]
    cache: Option<std::path::PathBuf>,
}

impl ClientBuilder {
    /// Root of a jsDelivr-compatible npm mirror for versioned license files.
    pub fn npm_base_url(mut self, url: impl Into<String>) -> Self {
        self.npm_base_url = url.into();
        self
    }

    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }

    /// Supply your own timeouts, user agent, proxy or TLS configuration.
    #[cfg(feature = "reqwest")]
    pub fn http_client(mut self, client: reqwest::Client) -> Self {
        self.http = Some(client.into());
        self
    }

    /// Use a custom HTTP stack, e.g. `TowerTransport::new(service)`.
    pub fn http_transport(mut self, transport: impl Into<HttpClient>) -> Self {
        self.http = Some(transport.into());
        self
    }

    /// Disable network access, allowing downloads only from the local cache.
    pub fn offline(mut self, offline: bool) -> Self {
        self.offline = offline;
        self
    }

    /// Override the platform cache directory, or pass `None` for memory-only use.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn cache_dir(mut self, dir: Option<std::path::PathBuf>) -> Self {
        self.cache = dir;
        self
    }

    pub fn build(self) -> Result<Client> {
        let http = match self.http {
            Some(client) => client,
            #[cfg(not(feature = "reqwest"))]
            None => {
                return Err(Error::Request(anyhow::anyhow!(
                    "set http_transport or enable the reqwest feature"
                )));
            }
            #[cfg(feature = "reqwest")]
            None => {
                let builder = reqwest::Client::builder();
                #[cfg(not(target_arch = "wasm32"))]
                let builder = builder
                    .timeout(std::time::Duration::from_secs(30))
                    .user_agent(concat!("fontsource/", env!("CARGO_PKG_VERSION")));
                builder.build().map_err(anyhow::Error::from)?.into()
            }
        };
        let api = api::Api::new(&self.base_url, http)?;
        let npm_base_url =
            url::Url::parse(&format!("{}/", self.npm_base_url.trim_end_matches('/')))
                .map_err(anyhow::Error::from)?;
        Ok(Client {
            api,
            npm_base_url,
            versions: Arc::default(),
            offline: self.offline,
            #[cfg(not(target_arch = "wasm32"))]
            cache: self.cache,
        })
    }
}

#[cfg(feature = "reqwest")]
impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    #[cfg(feature = "reqwest")]
    pub fn new() -> Self {
        Self::builder().build().expect("initializing HTTP client")
    }

    pub fn builder() -> ClientBuilder {
        ClientBuilder {
            base_url: api::BASE_URL.to_owned(),
            npm_base_url: "https://cdn.jsdelivr.net/npm/".into(),
            http: None,
            offline: false,
            #[cfg(not(target_arch = "wasm32"))]
            cache: dirs::cache_dir().map(|dir| dir.join("fontsource")),
        }
    }

    /// Query the catalog with optional subset, style, weight and variable filters.
    pub fn list_fonts(&self) -> ListFonts<'_> {
        ListFonts {
            client: self,
            query: Default::default(),
        }
    }

    /// Fetch catalog details, including the available static variants and sources.
    pub async fn get_font(&self, id: &str) -> Result<FontDetails> {
        crate::Font::new(id).validate()?;
        self.require_network(id)?;
        self.api.get_font(id).await.map(FontDetails::from_api)
    }

    /// Check an unpinned request against today's catalog. Explicit versions are
    /// validated locally because their available faces can differ from today's.
    pub async fn validate_selection(&self, font: &crate::Font) -> Result<()> {
        font.validate()?;
        if font.version.is_some() {
            return Ok(());
        }
        let details = self.get_font(&font.id).await?;
        if font.axis.is_some() && !details.variable {
            return Err(Error::Invalid(format!(
                "{} has no variable package",
                details.family
            )));
        }
        for face in font.faces() {
            for (kind, value, choices) in [
                ("subset", &face.subset, &details.subsets),
                ("style", &face.style, &details.styles),
            ] {
                if !choices.contains(value) {
                    return Err(Error::Invalid(format!(
                        "{} has no {kind} '{value}'; available: {}",
                        details.family,
                        choices.join(", ")
                    )));
                }
            }
            if let Some(weight) = face.weight {
                if !details.weights.contains(&i64::from(weight)) {
                    return Err(Error::Invalid(format!(
                        "{} does not support weight {weight}; available weights: {:?}",
                        details.family, details.weights
                    )));
                }
                if !details.variants.is_empty()
                    && details
                        .variants
                        .get(&weight.to_string())
                        .and_then(|styles| styles.get(&face.style))
                        .is_none_or(|subsets| !subsets.contains_key(&face.subset))
                {
                    return Err(Error::Invalid(format!(
                        "{} has no {weight} {} variant for {}",
                        details.family, face.style, face.subset
                    )));
                }
            }
        }
        Ok(())
    }

    pub(crate) fn require_network(&self, resource: &str) -> Result<()> {
        if self.offline {
            return Err(Error::Offline(resource.into()));
        }
        Ok(())
    }

    /// Snapshot of promoted versions by family ID, shared by all clones of this client.
    pub async fn versions(&self) -> Result<&HashMap<String, PackageVersions>> {
        self.versions
            .get_or_try_init(|| async {
                self.require_network("package index")?;
                Ok(self
                    .api
                    .versions()
                    .await?
                    .into_iter()
                    .map(|(id, versions)| (id, PackageVersions::from_api(versions)))
                    .collect())
            })
            .await
    }
}

pub struct ListFonts<'a> {
    client: &'a Client,
    query: api::FontQuery,
}

fn csv(values: impl IntoIterator<Item = impl ToString>) -> Option<String> {
    let values = values
        .into_iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>();
    (!values.is_empty()).then(|| values.join(","))
}

impl ListFonts<'_> {
    pub fn weights(mut self, weights: impl IntoIterator<Item = u16>) -> Self {
        self.query.weights = csv(weights);
        self
    }

    pub fn subsets(mut self, subsets: impl IntoIterator<Item = impl ToString>) -> Self {
        self.query.subsets = csv(subsets);
        self
    }

    pub fn styles(mut self, styles: impl IntoIterator<Item = impl ToString>) -> Self {
        self.query.styles = csv(styles);
        self
    }

    pub fn variable(mut self, variable: bool) -> Self {
        self.query.variable = Some(variable);
        self
    }

    pub async fn send(self) -> Result<Vec<FontSummary>> {
        self.client.require_network("catalog")?;
        Ok(self
            .client
            .api
            .list_fonts(self.query)
            .await?
            .into_iter()
            .map(FontSummary::from_api)
            .collect())
    }
}
