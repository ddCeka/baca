use std::{
    env, fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use log::warn;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub struct AppConfig {
    pub books_dir: PathBuf,
}

impl AppConfig {
    pub fn default_books_dir() -> Result<PathBuf> {
        let home = dirs::home_dir().context("Could not determine home directory")?;
        Ok(home.join("doc").join("books"))
    }

    pub fn config_path() -> Result<PathBuf> {
        let home = dirs::home_dir().context("Could not determine home directory")?;
        Ok(home.join(".config").join("bookrat").join("config.json"))
    }

    pub fn load_or_create() -> Result<Self> {
        let path = Self::config_path()?;
        if path.exists() {
            let content = fs::read_to_string(&path)
                .with_context(|| format!("Failed to read config file: {:?}", path))?;
            let mut cfg: Self = serde_json::from_str(&content)
                .with_context(|| format!("Failed to parse config file: {:?}", path))?;
            cfg.books_dir = expand_tilde(&cfg.books_dir)?;
            Ok(cfg)
        } else {
            let cfg = Self {
                books_dir: Self::default_books_dir()?,
            };
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            if let Ok(json) = serde_json::to_string_pretty(&cfg) {
                let _ = fs::write(&path, json);
            }
            Ok(cfg)
        }
    }
}

pub enum LaunchTarget {
    Directory(PathBuf),
    SingleFile(PathBuf),
}

pub fn expand_tilde(path: &Path) -> Result<PathBuf> {
    if let Ok(stripped) = path.strip_prefix("~") {
        let home = dirs::home_dir().context("Could not determine home directory")?;
        Ok(home.join(stripped))
    } else {
        Ok(path.to_path_buf())
    }
}

pub fn parse_launch_target() -> Result<LaunchTarget> {
    let mut args = env::args().skip(1);
    let mut cli_dir: Option<PathBuf> = None;
    let mut positional: Option<PathBuf> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!(
                    "bookrat - Terminal EPUB Reader\n\n\
                     USAGE:\n    \
                     bookrat [OPTIONS] [PATH]\n\n\
                     ARGS:\n    \
                     [PATH]                   An .epub file to open directly, or a books directory\n\n\
                     OPTIONS:\n    \
                     -d, --books-dir <DIR>    Directory containing .epub files\n    \
                     -h, --help               Show this help message\n\n\
                     CONFIG:\n    \
                     ~/.config/bookrat/config.json (default books_dir: ~/doc/books)"
                );
                std::process::exit(0);
            }
            "-d" | "--books-dir" => {
                let val = args
                    .next()
                    .context("Missing directory path after --books-dir / -d")?;
                cli_dir = Some(PathBuf::from(val));
            }
            val if val.starts_with("--books-dir=") => {
                let path_part = &val["--books-dir=".len()..];
                cli_dir = Some(PathBuf::from(path_part));
            }
            val if !val.starts_with('-') && positional.is_none() => {
                positional = Some(PathBuf::from(val));
            }
            other => {
                anyhow::bail!("Unknown argument: '{}'. Run with --help for usage.", other);
            }
        }
    }

    if let Some(dir) = cli_dir {
        return Ok(LaunchTarget::Directory(expand_tilde(&dir)?));
    }

    if let Some(raw_path) = positional {
        let path = expand_tilde(&raw_path)?;
        let is_epub = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("epub"))
            .unwrap_or(false);

        if is_epub || path.is_file() {
            let abs_path = fs::canonicalize(&path).unwrap_or(path);
            return Ok(LaunchTarget::SingleFile(abs_path));
        }
        return Ok(LaunchTarget::Directory(path));
    }

    Ok(LaunchTarget::Directory(
        AppConfig::load_or_create()?.books_dir,
    ))
}

pub fn scan_epubs(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        warn!("Failed to read directory: {:?}", dir);
        return out;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|s| s.to_str())
                .map(|ext| ext.eq_ignore_ascii_case("epub"))
                .unwrap_or(false)
        {
            let canonical = fs::canonicalize(&path).unwrap_or(path);
            out.push(canonical);
        }
    }

    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_expand_tilde() {
        let expanded = expand_tilde(Path::new("~/doc/books")).unwrap();
        assert!(expanded.ends_with("doc/books"));
        assert!(!expanded.starts_with("~"));

        let unchanged = expand_tilde(Path::new("/tmp/books")).unwrap();
        assert_eq!(unchanged, PathBuf::from("/tmp/books"));
    }
}
