use sha2::{Digest, Sha256};

use crate::{Asset, Client, Error, Result};

#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

/// A verified, directly readable file. Copy it before making modifications.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, serde::Serialize)]
pub struct CachedFile {
    pub path: PathBuf,
    pub sha256: String,
}

pub fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn verify(asset: &Asset, data: &[u8]) -> Result<()> {
    if let Some(expected) = &asset.sha256
        && sha256(data) != *expected
    {
        return Err(Error::Checksum(asset.file.clone()));
    }
    let signature = match asset.file.rsplit('.').next() {
        Some("woff2") => b"wOF2",
        Some("woff") => b"wOFF",
        _ => b"\0\x01\0\0",
    };
    if !data.starts_with(signature) {
        return Err(Error::InvalidData(asset.file.clone()));
    }
    Ok(())
}

impl Client {
    /// Fetch a file into memory, checking the cache and any locked checksum first.
    pub async fn download(&self, asset: &Asset) -> Result<Vec<u8>> {
        let name = asset.filename()?;
        let tag = asset.tag();
        let key = format!("{}/fonts/{tag}/{}", self.api.base_url, asset.file);
        self.cached(
            &key,
            &name,
            |data| verify(asset, data),
            self.api.asset(&tag, &asset.file),
        )
        .await
    }

    /// Fetch LICENSE from the exact static or variable npm package.
    pub async fn download_license(&self, asset: &Asset, expected: Option<&str>) -> Result<Vec<u8>> {
        asset.filename()?;
        let name = format!("{}/LICENSE", asset.npm_package());
        let url = self.npm_base_url.join(&name).map_err(anyhow::Error::from)?;
        self.cached(
            url.as_str(),
            "LICENSE",
            |data| {
                if expected.is_some_and(|pin| sha256(data) != pin) {
                    return Err(Error::Checksum(name.clone()));
                }
                if std::str::from_utf8(data).map_or(true, |s| {
                    s.trim().is_empty() || s.trim_start().starts_with('<')
                }) {
                    return Err(Error::InvalidData(name.clone()));
                }
                Ok(())
            },
            self.api.download(&url),
        )
        .await
    }

    async fn cached(
        &self,
        key: &str,
        name: &str,
        verify: impl Fn(&[u8]) -> Result<()>,
        fetch: impl Future<Output = Result<Vec<u8>>>,
    ) -> Result<Vec<u8>> {
        #[cfg(target_arch = "wasm32")]
        let _ = key;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(dir) = &self.cache
            && let Ok(entry) = tokio::fs::read(dir.join(sha256(key.as_bytes()))).await
            && let Some((digest, legacy)) = entry.split_at_checked(32)
        {
            let path = object_path(dir, &hex::encode(digest), name);
            // Older caches stored the payload after the checksum in the index.
            let bytes = if legacy.is_empty() {
                tokio::fs::read(&path).await.ok()
            } else {
                Some(legacy.to_vec())
            };
            if let Some(bytes) = bytes
                && Sha256::digest(&bytes).as_slice() == digest
                && verify(&bytes).is_ok()
            {
                if !legacy.is_empty() {
                    store(dir, key, name, &bytes).await?;
                }
                return Ok(bytes);
            }
        }

        self.require_network(name)?;
        let data = fetch.await?;
        verify(&data)?;

        #[cfg(not(target_arch = "wasm32"))]
        if let Some(dir) = &self.cache {
            store(dir, key, name, &data).await?;
        }
        Ok(data)
    }

    /// Fetch a font into the native cache and return its absolute path.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn cache_font(&self, asset: &Asset) -> Result<CachedFile> {
        self.cached_file(&asset.filename()?, &self.download(asset).await?)
    }

    /// Fetch the exact package license into the native cache.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn cache_license(&self, asset: &Asset, expected: Option<&str>) -> Result<CachedFile> {
        self.cached_file("LICENSE", &self.download_license(asset, expected).await?)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn cached_file(&self, name: &str, data: &[u8]) -> Result<CachedFile> {
        let dir = self
            .cache
            .as_ref()
            .ok_or_else(|| Error::Invalid("file cache disabled".into()))?;
        let sha256 = sha256(data);
        let path = std::path::absolute(object_path(dir, &sha256, name))?;
        Ok(CachedFile { path, sha256 })
    }

    /// Write under `directory` atomically, returning the SHA-256 for a lockfile.
    /// A matching existing export is usable even with an empty offline cache.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn download_to(
        &self,
        asset: &Asset,
        directory: impl AsRef<std::path::Path>,
    ) -> Result<String> {
        let path = directory.as_ref().join(asset.filename()?);
        if let Some(expected) = &asset.sha256
            && let Ok(bytes) = tokio::fs::read(&path).await
            && verify(asset, &bytes).is_ok()
        {
            return Ok(expected.clone());
        }
        let bytes = self.download(asset).await?;
        let digest = sha256(&bytes);
        write_atomic(path, bytes).await?;
        Ok(digest)
    }
}

impl Asset {
    /// Name of the static or variable npm package providing the asset.
    pub fn npm_name(&self) -> String {
        let scope = if self.variable {
            "@fontsource-variable"
        } else {
            "@fontsource"
        };
        format!("{scope}/{}", self.id)
    }

    /// Versioned npm package providing the asset and its license.
    pub fn npm_package(&self) -> String {
        format!("{}@{}", self.npm_name(), self.version)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn object_path(dir: &Path, digest: &str, name: &str) -> PathBuf {
    dir.join("files").join(digest).join(name)
}

#[cfg(not(target_arch = "wasm32"))]
async fn store(dir: &Path, key: &str, name: &str, data: &[u8]) -> Result<()> {
    // Publish the URL -> digest index only after the raw file is complete.
    let digest = Sha256::digest(data);
    write_atomic(object_path(dir, &hex::encode(digest), name), data.to_vec()).await?;
    write_atomic(dir.join(sha256(key.as_bytes())), digest.to_vec()).await?;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
async fn write_atomic(path: std::path::PathBuf, bytes: Vec<u8>) -> std::io::Result<()> {
    use std::{fs, io::Write};
    tokio::task::spawn_blocking(move || {
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&bytes)?;
        file.persist(path)?;
        Ok(())
    })
    .await?
}
