use std::{collections::BTreeMap, fs};

use crate::{CachedFile, Client, Format};
use anyhow::{Context, Result};
use serde::Serialize;
use ttf_parser::{Face, name_id};

use super::{LockedFont, inspect};

/// Selected resources in first-seen order. Paths point to read-only cache files.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    pub schema_version: u32,
    pub families: Vec<Family>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Family {
    pub id: String,
    pub family: String,
    pub packages: Vec<Package>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    pub name: String,
    pub version: String,
    pub variable: bool,
    pub license: License,
    pub variants: Vec<Variant>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct License {
    pub id: Option<&'static str>,
    #[serde(flatten)]
    pub file: CachedFile,
}

impl License {
    fn read(file: &CachedFile) -> Result<Self> {
        // Only identify known license headings in the exact pinned file.
        let text = fs::read_to_string(&file.path)?;
        let id = if text
            .lines()
            .any(|line| line.trim().starts_with("SIL OPEN FONT LICENSE Version 1.1"))
        {
            Some("OFL-1.1")
        } else if text.contains("Apache License") && text.contains("Version 2.0, January 2004") {
            Some("Apache-2.0")
        } else {
            None
        };
        Ok(Self {
            id,
            file: file.clone(),
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Variant {
    pub style: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub axis: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub axes: BTreeMap<String, Axis>,
    pub subsets: Vec<Subset>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Axis {
    pub min: f32,
    pub default: f32,
    pub max: f32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Subset {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slice_index: Option<i64>,
    pub unicode_range: String,
    pub files: Vec<Source>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub format: Format,
    #[serde(flatten)]
    pub file: CachedFile,
}

// Keep first-seen order when a family or variant spans several [[fonts]] tables.
fn group<T>(items: &mut Vec<T>, matches: impl Fn(&T) -> bool, new: impl FnOnce() -> T) -> &mut T {
    if let Some(index) = items.iter().position(matches) {
        &mut items[index]
    } else {
        items.push(new());
        items.last_mut().unwrap()
    }
}

fn family_name(face: &Face<'_>, fallback: &str) -> String {
    [name_id::TYPOGRAPHIC_FAMILY, name_id::FAMILY]
        .into_iter()
        .find_map(|id| {
            face.names()
                .into_iter()
                .filter(|name| name.name_id == id)
                .find_map(|name| name.to_string())
        })
        .unwrap_or_else(|| fallback.to_owned())
}

pub(super) async fn resolve(
    client: &Client,
    fonts: &mut [LockedFont],
    licenses: &BTreeMap<String, CachedFile>,
) -> Result<Metadata> {
    let mut metadata = Metadata {
        schema_version: 1,
        families: vec![],
    };
    for font in fonts {
        let first = &font.files[0];
        let license = License::read(&licenses[&first.npm_package()])?;
        for asset in &mut font.files {
            let selection = asset.selection(&font.request)?;
            let file = client.cache_font(asset).await?;
            asset.sha256 = Some(file.sha256.clone());
            let bytes = inspect::decode(fs::read(&file.path)?)
                .with_context(|| format!("decoding {}", file.path.display()))?;
            let face = Face::parse(&bytes, 0)
                .with_context(|| format!("parsing {}", file.path.display()))?;
            let family = group(
                &mut metadata.families,
                |f| f.id == asset.id,
                || Family {
                    id: asset.id.clone(),
                    family: family_name(&face, &asset.id),
                    packages: vec![],
                },
            );
            let package = group(
                &mut family.packages,
                |p| p.version == asset.version && p.variable == asset.variable,
                || Package {
                    name: asset.npm_name(),
                    version: asset.version.clone(),
                    variable: asset.variable,
                    license: license.clone(),
                    variants: vec![],
                },
            );
            let variant = group(
                &mut package.variants,
                |v| {
                    v.style == selection.style
                        && v.weight == selection.weight
                        && v.axis == selection.axis
                },
                || Variant {
                    style: selection.style.clone(),
                    weight: selection.weight,
                    axis: selection.axis.clone(),
                    axes: face
                        .variation_axes()
                        .into_iter()
                        .map(|axis| {
                            (
                                axis.tag.to_string(),
                                Axis {
                                    min: axis.min_value,
                                    default: axis.def_value,
                                    max: axis.max_value,
                                },
                            )
                        })
                        .collect(),
                    subsets: vec![],
                },
            );
            let slice_index = asset.manifest_face.as_ref().map(|face| face.slice_index);
            let unicode_range = match &asset.manifest_face {
                Some(face) => face.unicode_range.clone(),
                None => inspect::unicode_range(&face)?,
            };
            let subset = group(
                &mut variant.subsets,
                |s| {
                    s.name == selection.subset
                        && s.slice_index == slice_index
                        && s.unicode_range == unicode_range
                },
                || Subset {
                    name: selection.subset.clone(),
                    slice_index,
                    unicode_range: unicode_range.clone(),
                    files: vec![],
                },
            );
            if !subset
                .files
                .iter()
                .any(|source| source.file.path == file.path)
            {
                subset.files.push(Source {
                    format: font.request.format,
                    file,
                });
            }
        }
    }
    Ok(metadata)
}
