use std::{fs, io, path::Path};

use crate::{Client, Result};

fn is_digest(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|c| c.is_ascii_hexdigit())
}

impl Client {
    /// Root of the native cache, or `None` for a memory-only client.
    pub fn cache_dir(&self) -> Option<&Path> {
        self.cache.as_deref()
    }

    /// Remove cached payloads and URL indices, leaving other files alone.
    /// Previously returned `CachedFile` paths may become invalid.
    pub fn clean_cache(&self) -> Result<usize> {
        let Some(dir) = self.cache_dir() else {
            return Ok(0);
        };
        let entries = match fs::read_dir(dir) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
            other => other?,
        };
        let mut removed = 0;
        // A custom cache directory may be shared. Never recursively delete it
        // or follow symlinks inside it.
        for entry in entries {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_file()
                && is_digest(&entry.file_name().to_string_lossy())
                && entry.metadata()?.len() == 32
            {
                fs::remove_file(entry.path())?;
                removed += 1;
            } else if kind.is_dir() && entry.file_name() == "files" {
                for object in fs::read_dir(entry.path())? {
                    let object = object?;
                    if !object.file_type()?.is_dir()
                        || !is_digest(&object.file_name().to_string_lossy())
                    {
                        continue;
                    }
                    for file in fs::read_dir(object.path())? {
                        let file = file?;
                        let path = file.path();
                        if file.file_type()?.is_file()
                            && (file.file_name() == "LICENSE"
                                || matches!(
                                    path.extension().and_then(|s| s.to_str()),
                                    Some("ttf" | "woff" | "woff2")
                                ))
                        {
                            fs::remove_file(path)?;
                            removed += 1;
                        }
                    }
                    if fs::read_dir(object.path())?.next().is_none() {
                        fs::remove_dir(object.path())?;
                    }
                }
            }
        }
        Ok(removed)
    }
}
