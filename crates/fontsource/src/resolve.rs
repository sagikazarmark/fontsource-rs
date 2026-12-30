use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Client, Error, Result, api::types};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Woff2,
    Woff,
    Ttf,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Woff2 => "woff2",
            Self::Woff => "woff",
            Self::Ttf => "ttf",
        }
    }
}

/// A selection of faces. Defaults to static Latin 400 normal in WOFF2.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Font {
    pub id: String,
    /// Exact package version, or the currently promoted version.
    pub version: Option<String>,
    pub subsets: Vec<String>,
    pub styles: Vec<String>,
    /// Empty selects 400 for static fonts.
    pub weights: Vec<u16>,
    /// Select a variable package (e.g. `wght`) instead of static weights.
    pub axis: Option<String>,
    pub format: Format,
}

impl Default for Font {
    fn default() -> Self {
        Self {
            id: String::new(),
            version: None,
            subsets: vec!["latin".into()],
            styles: vec!["normal".into()],
            weights: vec![],
            axis: None,
            format: Format::default(),
        }
    }
}

impl Font {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            ..Self::default()
        }
    }

    pub fn validate(&self) -> Result<()> {
        if let Some(version) = &self.version {
            major(version)?;
        }
        if !identifier(&self.id)
            || self.subsets.is_empty()
            || self.styles.is_empty()
            || !self
                .subsets
                .iter()
                .chain(&self.styles)
                .all(|s| identifier(s))
            || self.weights.iter().any(|w| !(1..=1000).contains(w))
        {
            return Err(Error::Invalid(format!(
                "invalid id, subsets, styles or weights for '{}'",
                self.id
            )));
        }
        if let Some(axis) = &self.axis
            && (!identifier(axis) || !self.weights.is_empty() || self.format != Format::Woff2)
        {
            return Err(Error::Invalid(format!(
                "{}: use a variable axis with woff2 and no static weights",
                self.id
            )));
        }
        Ok(())
    }

    pub(crate) fn faces(&self) -> impl Iterator<Item = FaceSelection> + '_ {
        let weights = if self.weights.is_empty() {
            &[400][..]
        } else {
            &self.weights
        };
        self.subsets.iter().flat_map(move |subset| {
            self.styles.iter().flat_map(move |style| {
                weights.iter().map(move |&weight| FaceSelection {
                    subset: subset.clone(),
                    style: style.clone(),
                    weight: self.axis.is_none().then_some(weight),
                    axis: self.axis.clone(),
                })
            })
        })
    }
}

/// One requested combination, before splitting it into package slices.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FaceSelection {
    pub subset: String,
    pub style: String,
    pub weight: Option<u16>,
    pub axis: Option<String>,
}

impl FaceSelection {
    pub(crate) fn filename(&self, format: Format) -> String {
        let variant = self
            .axis
            .clone()
            .unwrap_or_else(|| self.weight.unwrap().to_string());
        format!(
            "{}-{variant}-{}.{}",
            self.subset,
            self.style,
            format.extension()
        )
    }
}

/// V6 filenames are opaque; preserve their manifest mapping for offline builds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFace {
    pub selection: FaceSelection,
    pub slice_index: i64,
    /// Number of slices returned by the manifest for this exact face.
    pub slice_count: usize,
    pub unicode_range: String,
}

fn identifier(value: &str) -> bool {
    value
        .split('-')
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric()))
}

pub(crate) fn major(version: &str) -> Result<u64> {
    semver::Version::parse(version)
        .ok()
        .filter(|v| v.pre.is_empty() && v.build.is_empty())
        .map(|v| v.major)
        .ok_or_else(|| Error::Invalid(format!("expected exact x.y.z version, got {version}")))
}

/// One version-pinned file. A checksum, when present, is mandatory on every read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    pub id: String,
    pub version: String,
    pub variable: bool,
    /// CDN filename without the family prefix.
    pub file: String,
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_face: Option<ManifestFace>,
}

impl Asset {
    /// Recover the selected face without parsing hyphenated subset or style names.
    pub fn selection(&self, font: &Font) -> Result<FaceSelection> {
        if let Some(face) = &self.manifest_face {
            return Ok(face.selection.clone());
        }
        font.faces()
            .find(|face| face.filename(font.format) == self.file)
            .ok_or_else(|| {
                Error::Invalid(format!(
                    "missing face mapping for {}; refresh the lock with --update",
                    self.file
                ))
            })
    }

    pub(crate) fn tag(&self) -> String {
        let suffix = if self.variable { ":vf" } else { "" };
        format!("{}{suffix}@{}", self.id, self.version)
    }

    /// Stable relative export name, also validated when reading a lockfile.
    pub fn filename(&self) -> Result<String> {
        major(&self.version)?;
        if !identifier(&self.id)
            || !self.file.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !self
                .file
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || !matches!(
                self.file.rsplit_once('.'),
                Some((_, "woff2" | "woff" | "ttf"))
            )
        {
            return Err(Error::Invalid(format!(
                "unsafe asset: {}/{}",
                self.id, self.file
            )));
        }
        Ok(format!("{}-{}", self.id, self.file))
    }
}

impl Client {
    /// Resolve the complete subset × style × weight selection. A V6 face can
    /// have multiple slices; all of them are included, in stable order.
    pub async fn resolve(&self, font: &Font) -> Result<Vec<Asset>> {
        font.validate()?;
        let variable = font.axis.is_some();
        let version = match &font.version {
            Some(version) => version,
            None => self
                .versions()
                .await?
                .get(&font.id)
                .and_then(|v| {
                    if variable {
                        v.variable.as_ref()
                    } else {
                        v.r#static.as_ref()
                    }
                })
                .ok_or_else(|| {
                    Error::Invalid(format!(
                        "no published {} package for {}",
                        if variable { "variable" } else { "static" },
                        font.id
                    ))
                })?,
        };
        let manifest = if major(version)? >= 6 {
            self.require_network(&font.id)?;
            let kind = if variable {
                types::PackageOutputKind::Variable
            } else {
                types::PackageOutputKind::Static
            };
            let package = self.api.package(&font.id, &kind, version).await?;
            if package.id != font.id || package.kind != kind || package.version != *version {
                return Err(Error::Invalid(format!(
                    "unexpected package for {}@{version}",
                    font.id
                )));
            }
            Some(package.manifest)
        } else {
            None
        };

        let mut files = BTreeMap::new();
        for selection in font.faces() {
            if let Some(manifest) = &manifest {
                let slices = manifest_files(font, manifest, &selection)?;
                let slice_count = slices.len();
                for (file, mut face) in slices {
                    face.slice_count = slice_count;
                    files.insert(file, Some(face));
                }
            } else {
                files.insert(selection.filename(font.format), None);
            }
        }
        files
            .into_iter()
            .map(|(file, manifest_face)| {
                let asset = Asset {
                    id: font.id.clone(),
                    version: version.clone(),
                    variable,
                    file,
                    sha256: None,
                    manifest_face,
                };
                asset.filename()?;
                Ok(asset)
            })
            .collect()
    }
}

fn manifest_files(
    font: &Font,
    manifest: &types::PackageOutputManifest,
    selection: &FaceSelection,
) -> Result<Vec<(String, ManifestFace)>> {
    use types::PackageOutputManifestFaceWeight as Weight;

    let mut files = vec![];
    let subset = &selection.subset;
    let style = &selection.style;
    let weight = selection.weight.unwrap_or(400);
    let prefix = format!("{}-", font.id);
    let missing = || {
        Error::Invalid(format!(
            "{}: no matching {} for {subset}, {style}, {}",
            font.id,
            font.format.extension(),
            font.axis.clone().unwrap_or_else(|| weight.to_string())
        ))
    };
    for face in &manifest.faces {
        let matches = match &font.axis {
            Some(axis) => face.is_variable && face.axis_key.as_ref() == Some(axis),
            None => {
                !face.is_variable
                    && match &face.weight {
                        Weight::Number(n) => *n == f64::from(weight),
                        Weight::String(s) => *s == weight.to_string(),
                    }
            }
        };
        if !matches
            || &face.subset != subset
            || face
                .variant_style
                .as_ref()
                .unwrap_or(&face.style)
                .to_string()
                != *style
        {
            continue;
        }
        let source = face
            .sources
            .iter()
            .find(|s| s.format.to_string() == font.format.extension())
            // The CDN also decodes static WOFF2 sources to desktop TTF.
            .or_else(|| {
                face.sources
                    .iter()
                    .find(|s| font.format == Format::Ttf && s.format.to_string() == "woff2")
            })
            .ok_or_else(missing)?;
        let filename = source
            .filename
            .strip_prefix(&prefix)
            .unwrap_or(&source.filename);
        let stem = filename
            .strip_suffix(&format!(".{}", source.format))
            .ok_or_else(missing)?;
        files.push((
            format!("{stem}.{}", font.format.extension()),
            ManifestFace {
                selection: selection.clone(),
                slice_index: face.slice_index,
                slice_count: 0,
                unicode_range: face.unicode_range.clone(),
            },
        ));
    }
    if files.is_empty() {
        return Err(missing());
    }
    Ok(files)
}
