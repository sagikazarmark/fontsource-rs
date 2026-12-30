use std::{collections::BTreeSet, fmt::Write, fs};

use crate::sha256;
use anyhow::{Context, Result, ensure};
use ttf_parser::Face;

use super::{LockedFont, Output, Project};

#[derive(Debug)]
pub struct Coverage {
    pub characters: usize,
    pub files: usize,
}

impl Project {
    /// Check the locked local output for all non-control characters in `text`.
    pub fn coverage(&self, text: &str, family: Option<&str>) -> Result<Coverage> {
        let lock = self.lock(true)?;
        check(&self.manifest.output, &lock.fonts, family, text)
    }
}

pub(super) fn check(
    output: &Output,
    fonts: &[LockedFont],
    family: Option<&str>,
    text: &str,
) -> Result<Coverage> {
    let required = text
        .chars()
        .filter(|c| !c.is_control())
        .collect::<BTreeSet<_>>();
    let mut missing = required.clone();
    let mut count = 0;
    for file in fonts
        .iter()
        .flat_map(|f| &f.files)
        .filter(|f| family.is_none_or(|id| id == f.id))
    {
        let path = output.path(file)?;
        let name = path.display();
        let bytes = fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        ensure!(
            file.sha256.as_ref() == Some(&sha256(&bytes)),
            "SHA-256 mismatch for {name}"
        );
        let bytes = decode(bytes).with_context(|| format!("decoding {name}"))?;
        let face = Face::parse(&bytes, 0).with_context(|| format!("parsing {name}"))?;
        missing.retain(|c| face.glyph_index(*c).is_none());
        count += 1;
    }
    ensure!(count > 0, "no matching font files");
    ensure!(
        missing.is_empty(),
        "missing glyphs: {}",
        missing
            .iter()
            .map(|&c| format!("{c} (U+{:04X})", c as u32))
            .collect::<Vec<_>>()
            .join(", ")
    );
    Ok(Coverage {
        characters: required.len(),
        files: count,
    })
}

pub fn decode(bytes: Vec<u8>) -> Result<Vec<u8>> {
    if !bytes.starts_with(b"wOF") {
        return Ok(bytes);
    }
    // Both WOFF versions put the uncompressed SFNT size at offset 16.
    ensure!(bytes.len() >= 44, "truncated WOFF header");
    let size = u32::from_be_bytes(bytes[16..20].try_into()?);
    ensure!(
        (12..=128 * 1024 * 1024).contains(&size),
        "invalid uncompressed font size"
    );
    if bytes.starts_with(b"wOF2") {
        woff::version2::decompress(&bytes)
    } else {
        woff::version1::decompress(&bytes)
    }
    .context("invalid WOFF data")
}

pub fn unicode_range(face: &Face<'_>) -> Result<String> {
    let mut codes = BTreeSet::new();
    for table in face.tables().cmap.context("missing cmap")?.subtables {
        if table.is_unicode() {
            table.codepoints(|cp| {
                if char::from_u32(cp).is_some() && table.glyph_index(cp).is_some() {
                    codes.insert(cp);
                }
            });
        }
    }
    ensure!(!codes.is_empty(), "no Unicode mappings");
    let mut codes = codes.into_iter().peekable();
    let mut out = String::new();
    while let Some(start) = codes.next() {
        let mut end = start;
        while codes.next_if_eq(&(end + 1)).is_some() {
            end += 1;
        }
        if !out.is_empty() {
            out.push_str(", ");
        }
        write!(out, "U+{start:04X}").unwrap();
        if end != start {
            write!(out, "-{end:04X}").unwrap();
        }
    }
    Ok(out)
}
