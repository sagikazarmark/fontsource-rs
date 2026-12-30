//! Call this from a Cloudflare Worker fetch handler.
#[cfg(target_arch = "wasm32")]
pub async fn catalog() -> fontsource::Result<Vec<fontsource::FontSummary>> {
    let service = tower_worker_fetch::FetchService::new();
    let client = fontsource::Client::builder()
        .http_transport(fontsource::TowerTransport::new(service))
        .build()?;
    client.list_fonts().subsets(["latin-ext"]).send().await
}

fn main() {}
