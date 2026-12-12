use anyhow::{Context, Result};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

fn default_font_scale() -> i8 {
    0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bookmark {
    pub chapter: usize,
    pub scroll_offset: usize,
    pub last_read: Timestamp,
    #[serde(default = "default_font_scale")]
    pub font_scale: i8,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Bookmarks {
    books: HashMap<String, Bookmark>,
    #[serde(skip)]
    file_path: PathBuf,
    #[serde(skip)]
    dirty_since: Option<Instant>,
}

impl Bookmarks {
    pub fn new(file_path: PathBuf) -> Self {
        Self {
            books: HashMap::new(),
            file_path,
            dirty_since: None,
        }
    }

    pub fn default_path() -> Result<PathBuf> {
        let base_dir = dirs::config_dir()
            .or_else(|| dirs::home_dir().map(|h| h.join(".config")))
            .context("Could not determine config directory")?
            .join("baca");
        fs::create_dir_all(&base_dir)
            .with_context(|| format!("Failed to create config directory: {base_dir:?}"))?;
        Ok(base_dir.join("bookmarks.json"))
    }

    pub fn load() -> Result<(Self, Option<String>)> {
        let path = Self::default_path()?;
        if path.exists() {
            let content =
                fs::read_to_string(&path).with_context(|| format!("Failed to read {path:?}"))?;
            match serde_json::from_str::<Self>(&content) {
                Ok(mut bookmarks) => {
                    bookmarks.file_path = path;
                    bookmarks.dirty_since = None;
                    return Ok((bookmarks, None));
                }
                Err(e) => {
                    log::error!("Corrupted bookmarks.json ({e}); backing up to .bak");
                    let _ = fs::rename(&path, path.with_extension("json.bak"));
                    return Ok((
                        Self::new(path),
                        Some("Invalid bookmarks.json (backed up to .bak)".into()),
                    ));
                }
            }
        }
        Ok((Self::new(path), None))
    }

    pub fn save(&mut self) -> Result<()> {
        if self.file_path.as_os_str().is_empty() {
            return Ok(());
        }
        if let Some(parent) = self.file_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let content = serde_json::to_string_pretty(self)?;
        fs::write(&self.file_path, content)?;
        self.dirty_since = None;
        Ok(())
    }

    pub fn flush(&mut self) {
        if self.dirty_since.is_some()
            && let Err(e) = self.save()
        {
            log::error!("Failed to flush bookmarks: {e}");
        }
    }

    pub fn dirty_since(&self) -> Option<Instant> {
        self.dirty_since
    }

    pub fn get_bookmark(&self, path: &str) -> Option<&Bookmark> {
        self.books.get(path)
    }

    pub fn update_bookmark(
        &mut self,
        path: &str,
        chapter: usize,
        scroll_offset: usize,
        font_scale: i8,
    ) {
        self.books.insert(
            path.to_string(),
            Bookmark {
                chapter,
                scroll_offset,
                last_read: Timestamp::now(),
                font_scale,
            },
        );
        self.dirty_since.get_or_insert_with(Instant::now);
    }
}

impl Drop for Bookmarks {
    fn drop(&mut self) {
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_deserialize_legacy_chrono_bookmarks_json() {
        let json = r#"{
            "books": {
                "/data/data/com.termux/files/home/doc/books/dune.epub": {
                    "chapter": 3,
                    "scroll_offset": 42,
                    "last_read": "2026-08-15T14:22:09.123456Z",
                    "font_scale": 1
                }
            }
        }"#;

        let parsed: Bookmarks = serde_json::from_str(json).unwrap();
        let bm = parsed
            .get_bookmark("/data/data/com.termux/files/home/doc/books/dune.epub")
            .unwrap();
        assert_eq!(bm.chapter, 3);
        assert_eq!(bm.scroll_offset, 42);
        assert_eq!(bm.font_scale, 1);
        assert_eq!(bm.last_read.strftime("%Y-%m-%d").to_string(), "2026-08-15");
    }
}
