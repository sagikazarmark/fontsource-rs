use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::api::types;

/// One family in the catalog returned by [`crate::Client::list_fonts`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct FontSummary {
    pub id: String,
    pub family: String,
    pub subsets: Vec<String>,
    pub weights: Vec<i64>,
    pub styles: Vec<String>,
    pub def_subset: String,
    pub variable: bool,
    pub last_modified: String,
    pub category: String,
    pub license: String,
    pub r#type: String,
}

/// Catalog details and static variant URLs returned by [`crate::Client::get_font`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct FontDetails {
    pub id: String,
    pub family: String,
    pub subsets: Vec<String>,
    pub weights: Vec<i64>,
    pub styles: Vec<String>,
    pub def_subset: String,
    pub variable: bool,
    pub last_modified: String,
    pub category: String,
    pub license: String,
    pub r#type: String,
    /// Upstream font revision, distinct from the npm package version.
    pub version: String,
    pub source: String,
    pub npm_version: Option<String>,
    pub unicode_range: HashMap<String, String>,
    /// Static variants indexed by weight, style and subset, in that order.
    pub variants: HashMap<String, HashMap<String, HashMap<String, FontVariant>>>,
}

/// One static face in the catalog.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct FontVariant {
    pub url: FontVariantUrl,
}

/// Download URLs advertised for a static face.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct FontVariantUrl {
    pub woff2: String,
    /// Empty when the catalog does not advertise a WOFF URL.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub woff: String,
    /// Empty when the catalog does not advertise a TTF URL.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ttf: String,
}

/// Currently promoted npm package versions for a family.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PackageVersions {
    pub r#static: Option<String>,
    pub variable: Option<String>,
}

impl FontSummary {
    pub(crate) fn from_api(font: types::FontSummary) -> Self {
        Self {
            id: font.id,
            family: font.family,
            subsets: font.subsets,
            weights: font.weights,
            styles: font.styles,
            def_subset: font.def_subset,
            variable: font.variable,
            last_modified: font.last_modified,
            category: font.category,
            license: font.license,
            r#type: font.r#type,
        }
    }
}

impl FontDetails {
    pub(crate) fn from_api(font: types::FontDetails) -> Self {
        fn map_values<T, U>(
            values: HashMap<String, T>,
            convert: impl Fn(T) -> U,
        ) -> HashMap<String, U> {
            values
                .into_iter()
                .map(|(key, value)| (key, convert(value)))
                .collect()
        }

        Self {
            id: font.id,
            family: font.family,
            subsets: font.subsets,
            weights: font.weights,
            styles: font.styles,
            def_subset: font.def_subset,
            variable: font.variable,
            last_modified: font.last_modified,
            category: font.category,
            license: font.license,
            r#type: font.r#type,
            version: font.version,
            source: font.source,
            npm_version: font.npm_version,
            unicode_range: font.unicode_range,
            variants: map_values(font.variants, |styles| {
                map_values(styles, |subsets| {
                    map_values(subsets, |variant| FontVariant {
                        url: FontVariantUrl {
                            woff2: variant.url.woff2,
                            woff: variant.url.woff.unwrap_or_default(),
                            ttf: variant.url.ttf.unwrap_or_default(),
                        },
                    })
                })
            }),
        }
    }
}

impl PackageVersions {
    pub(crate) fn from_api(versions: types::PackageVersions) -> Self {
        Self {
            r#static: versions.r#static,
            variable: versions.variable,
        }
    }
}
