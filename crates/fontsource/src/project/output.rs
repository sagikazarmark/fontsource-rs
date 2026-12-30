use std::{collections::HashSet, path::PathBuf};

use crate::{Asset, Client};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    #[default]
    Flat,
    Family,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Output {
    pub dir: PathBuf,
    pub layout: Layout,
}

impl Default for Output {
    fn default() -> Self {
        Self {
            dir: "fonts".into(),
            layout: Layout::Flat,
        }
    }
}

impl Output {
    pub fn path(&self, file: &Asset) -> Result<PathBuf> {
        let name = file.filename()?;
        Ok(match self.layout {
            Layout::Flat => self.dir.join(name),
            Layout::Family => self.dir.join(&file.id).join(name),
        })
    }

    /// Copy a single family without a project or lockfile.
    pub async fn download(&self, client: &Client, request: &crate::Font) -> Result<Vec<PathBuf>> {
        let mut files = client.resolve(request).await?;
        self.write(client, files.iter_mut()).await
    }

    pub(super) async fn write<'a>(
        &self,
        client: &Client,
        files: impl Iterator<Item = &'a mut Asset>,
    ) -> Result<Vec<PathBuf>> {
        let mut names = HashSet::new();
        let mut targets = Vec::new();
        for file in files {
            let path = self.path(file)?;
            ensure!(
                names.insert(path.clone()),
                "duplicate output: {}",
                path.display()
            );
            targets.push((file, path));
        }
        let mut paths = Vec::new();
        for (file, path) in targets {
            let hash = client
                .download_to(file, path.parent().context("missing output directory")?)
                .await
                .with_context(|| format!("writing {} @ {}", path.display(), file.version))?;
            file.sha256 = Some(hash);
            paths.push(path);
        }
        Ok(paths)
    }
}
