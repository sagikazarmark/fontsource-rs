#![cfg(feature = "reqwest")]

use fontsource::{Client, Font};

#[tokio::test]
#[ignore = "uses api.fontsource.org"]
async fn catalog_details_and_binary() -> fontsource::Result<()> {
    let client = Client::builder().cache_dir(None).build()?;
    let fonts = client.list_fonts().send().await?;
    assert!(fonts.iter().any(|f| f.id == "roboto"));
    assert_eq!(client.get_font("roboto").await?.family, "Roboto");
    let files = client.resolve(&Font::new("roboto")).await?;
    assert!(client.download(&files[0]).await?.len() > 1000);
    Ok(())
}
