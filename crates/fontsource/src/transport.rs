//! Shared HTTP transport for catalog, font and license requests.
use std::{fmt, future::poll_fn, pin::Pin, sync::Arc};

use anyhow::{Context, Result};
use bytes::Bytes;
use http::{Request, Response};
use http_body_util::{BodyExt, Full};
use tower_service::Service;
use url::Url;

pub type RequestBody = Full<Bytes>;
type BoxError = Box<dyn std::error::Error + Send + Sync>;
type Exchange = Pin<Box<dyn Future<Output = Result<http::Response<Bytes>>> + Send>>;

/// A cloneable Tower stack. Each request polls readiness on the same clone
/// that receives the call. Configure timeouts and redirects on the stack.
#[derive(Clone, Debug)]
pub struct TowerTransport<S>(S);

impl<S> TowerTransport<S> {
    pub fn new(service: S) -> Self {
        Self(service)
    }
}

#[derive(Clone)]
pub struct HttpClient(Backend);

#[derive(Clone)]
enum Backend {
    #[cfg(feature = "reqwest")]
    Reqwest(reqwest::Client),
    Tower(Arc<dyn Fn(Request<RequestBody>) -> Exchange + Send + Sync>),
}

impl fmt::Debug for HttpClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpClient").finish_non_exhaustive()
    }
}

#[cfg(feature = "reqwest")]
impl From<reqwest::Client> for HttpClient {
    fn from(client: reqwest::Client) -> Self {
        Self(Backend::Reqwest(client))
    }
}

impl<S, B> From<TowerTransport<S>> for HttpClient
where
    S: Service<Request<RequestBody>, Response = http::Response<B>> + Clone + Send + Sync + 'static,
    S::Future: Send,
    S::Error: Into<BoxError>,
    B: http_body::Body + Send + 'static,
    B::Data: Send,
    B::Error: Into<BoxError>,
{
    fn from(transport: TowerTransport<S>) -> Self {
        fn boxed(e: impl Into<BoxError>) -> anyhow::Error {
            anyhow::Error::from_boxed(e.into())
        }
        Self(Backend::Tower(Arc::new(move |request| {
            let mut service = transport.0.clone();
            Box::pin(async move {
                poll_fn(|cx| service.poll_ready(cx))
                    .await
                    .map_err(boxed)
                    .context("Tower readiness")?;
                let response = service
                    .call(request)
                    .await
                    .map_err(boxed)
                    .context("Tower request")?;
                let (parts, body) = response.into_parts();
                let bytes = body
                    .collect()
                    .await
                    .map_err(boxed)
                    .context("reading Tower body")?
                    .to_bytes();
                Ok(http::Response::from_parts(parts, bytes))
            })
        })))
    }
}

impl HttpClient {
    pub(crate) async fn get(&self, url: &Url) -> Result<Response<Bytes>> {
        match &self.0 {
            #[cfg(feature = "reqwest")]
            Backend::Reqwest(client) => {
                let response = client.get(url.clone()).send().await?;
                Ok(Response::builder()
                    .status(response.status())
                    .body(response.bytes().await?)?)
            }
            Backend::Tower(send) => send(Request::get(url.as_str()).body(Full::default())?).await,
        }
    }
}
