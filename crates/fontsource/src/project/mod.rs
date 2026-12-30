//! Native font dependency management (enable the `project` feature).
//!
//! ```no_run
//! # #[cfg(feature = "reqwest")]
//! # async fn build() -> anyhow::Result<()> {
//! use fontsource::{Client, Project, project::Mode};
//! let project = Project::load("fontsource.toml")?.with_mode(Mode::Locked);
//! let metadata = project.metadata(&Client::new()).await?;
//! for family in metadata.families {
//!     println!("{}", family.family);
//! }
//! # Ok(())
//! # }
//! ```

mod inspect;
pub mod metadata;
mod output;
mod sync;

pub use inspect::Coverage;
pub use metadata::Metadata;
pub use output::{Layout, Output};

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use crate::{Asset, Client, Font, resolve::major};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use toml_edit::{ArrayOfTables, DocumentMut, Item};

/// How sync and metadata handle a project's lockfile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Reuse existing pins and resolve new selections.
    #[default]
    Normal,
    /// Require a complete matching lockfile and never write it.
    Locked,
    /// Refresh promoted versions, respecting explicit versions.
    Update,
}

/// A loaded project. Output overrides on `manifest` are in-memory only.
#[derive(Debug)]
pub struct Project {
    path: PathBuf,
    pub manifest: Manifest,
    mode: Mode,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    #[serde(default, alias = "export")]
    pub output: Output,
    pub coverage: Option<String>,
    pub fonts: Vec<Font>,
}

#[derive(Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Lock {
    pub version: u32,
    pub fonts: Vec<LockedFont>,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct LockedFont {
    pub request: Font,
    pub license_sha256: Option<String>,
    pub files: Vec<Asset>,
}

fn valid_pin(pin: &str) -> bool {
    pin.len() == 64 && pin.bytes().all(|b| b.is_ascii_hexdigit())
}

impl LockedFont {
    fn validate(&self) -> Result<()> {
        self.request.validate()?;
        ensure!(
            !self.files.is_empty() && self.license_sha256.as_deref().is_none_or(valid_pin),
            "invalid lock entry for {}",
            self.request.id
        );
        let v6 = major(&self.files[0].version)? >= 6;
        let mut names = BTreeSet::new();
        let mut faces = self
            .request
            .faces()
            .map(|face| (face, (0, BTreeSet::new())))
            .collect::<BTreeMap<_, _>>();
        for file in &self.files {
            file.filename()?;
            ensure!(
                file.id == self.request.id
                    && names.insert(&file.file)
                    && file
                        .file
                        .rsplit_once('.')
                        .is_some_and(|(_, ext)| ext == self.request.format.extension())
                    && file.manifest_face.is_some() == v6
                    && file.variable == self.request.axis.is_some()
                    && file.version == self.files[0].version
                    && self
                        .request
                        .version
                        .as_ref()
                        .is_none_or(|v| v == &file.version)
                    && file.sha256.as_deref().is_some_and(valid_pin),
                "invalid lock entry for {}",
                self.request.id
            );
            let selection = file.selection(&self.request)?;
            let (expected, indices) = faces
                .get_mut(&selection)
                .with_context(|| format!("unexpected face in lockfile: {}", file.file))?;
            let (count, index) = match &file.manifest_face {
                Some(face) => (face.slice_count, face.slice_index),
                None => (1, 0),
            };
            ensure!(
                count > 0
                    && (*expected == 0 || *expected == count)
                    && index >= 0
                    && indices.insert(index),
                "invalid or duplicate slice for {}",
                file.file
            );
            *expected = count;
        }
        for (face, (expected, indices)) in faces {
            ensure!(
                expected > 0 && indices.len() == expected,
                "incomplete lock entry for {}: missing file or slice for {}",
                self.request.id,
                face.filename(self.request.format)
            );
        }
        Ok(())
    }
}

fn write(path: &Path, contents: &[u8]) -> Result<()> {
    let dir = path.parent().context("missing parent directory")?;
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(contents)?;
    tmp.persist(path)?;
    Ok(())
}

impl Project {
    /// Read a manifest, resolving its output directory relative to the manifest.
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_owned();
        let mut manifest: Manifest = toml::from_str(
            &fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?,
        )
        .with_context(|| format!("parsing {}", path.display()))?;
        for font in &manifest.fonts {
            font.validate()?;
        }
        let dir = path.parent().context("missing manifest directory")?;
        manifest.output.dir = dir.join(manifest.output.dir);
        Ok(Self {
            path,
            manifest,
            mode: Mode::Normal,
        })
    }

    pub fn with_mode(mut self, mode: Mode) -> Self {
        self.mode = mode;
        self
    }

    pub fn lock_path(&self) -> Result<PathBuf> {
        let path = self.path.with_extension("lock");
        ensure!(path != self.path, "manifest and lockfile must be different");
        Ok(path)
    }

    fn lock(&self, required: bool) -> Result<Lock> {
        let path = self.lock_path()?;
        let data = match fs::read_to_string(&path) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !required => {
                return Ok(Lock::default());
            }
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        let lock: Lock =
            toml::from_str(&data).with_context(|| format!("parsing {}", path.display()))?;
        ensure!(
            lock.version == 1,
            "unsupported lockfile version {}",
            lock.version
        );
        for font in &lock.fonts {
            font.validate()
                .with_context(|| format!("invalid lockfile {}", path.display()))?;
        }
        if required {
            ensure!(
                lock.fonts
                    .iter()
                    .map(|f| &f.request)
                    .eq(&self.manifest.fonts),
                "{} is out of date; run fontsource sync",
                path.display()
            );
        }
        Ok(lock)
    }

    /// Append a selection without reformatting the rest of the manifest.
    pub fn add(path: impl AsRef<Path>, font: Font) -> Result<()> {
        let path = path.as_ref();
        font.validate()?;
        let mut doc = match fs::read_to_string(path) {
            Ok(data) => data.parse::<DocumentMut>()?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => DocumentMut::new(),
            Err(e) => return Err(e.into()),
        };
        if !doc.contains_key("fonts") || doc["fonts"].as_array().is_some_and(|a| a.is_empty()) {
            doc["fonts"] = Item::ArrayOfTables(ArrayOfTables::new());
        }
        let table = toml::to_string(&font)?.parse::<DocumentMut>()?.into_table();
        doc["fonts"]
            .as_array_of_tables_mut()
            .context("expected [[fonts]] tables")?
            .push(table);
        let text = doc.to_string();
        let manifest: Manifest = toml::from_str(&text)?;
        ensure!(
            manifest.fonts.iter().filter(|f| **f == font).count() == 1,
            "selection already present"
        );
        write(path, text.as_bytes())
    }

    /// Remove all selections of a family from a manifest.
    pub fn remove(path: impl AsRef<Path>, id: &str) -> Result<()> {
        let path = path.as_ref();
        let mut doc = fs::read_to_string(path)?.parse::<DocumentMut>()?;
        let tables = doc
            .get_mut("fonts")
            .and_then(Item::as_array_of_tables_mut)
            .context("expected [[fonts]] tables")?;
        let count = tables.len();
        tables.retain(|table| table.get("id").and_then(Item::as_str) != Some(id));
        ensure!(count != tables.len(), "{id} not found");
        if tables.is_empty() {
            doc["fonts"] = toml_edit::value(toml_edit::Array::new());
        }
        write(path, doc.to_string().as_bytes())
    }

    /// Compare locked versions to current promotions, including explicit pins.
    pub async fn outdated(&self, client: &Client) -> Result<Vec<Outdated>> {
        let lock = self.lock(true)?;
        let versions = client.versions().await?;
        let mut result = Vec::new();
        for font in lock.fonts {
            let file = &font.files[0];
            let latest = versions.get(&file.id).and_then(|v| {
                if file.variable {
                    v.variable.as_deref()
                } else {
                    v.r#static.as_deref()
                }
            });
            if latest != Some(file.version.as_str()) {
                result.push(Outdated {
                    id: file.id.clone(),
                    variable: file.variable,
                    version: file.version.clone(),
                    latest: latest.map(str::to_owned),
                    pinned: font.request.version.is_some(),
                });
            }
        }
        Ok(result)
    }
}

#[derive(Debug)]
pub struct Outdated {
    pub id: String,
    pub variable: bool,
    pub version: String,
    pub latest: Option<String>,
    pub pinned: bool,
}
