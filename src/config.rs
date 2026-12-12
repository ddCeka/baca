use std::{
    env, fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use log::warn;
use serde::{Deserialize, Serialize};

use crate::theme::{Base16Palette, ThemeColors, ThemePreset};

pub const MIN_PARAGRAPH_SPACING: u8 = 0;
pub const MAX_PARAGRAPH_SPACING: u8 = 3;
pub const MIN_MARGIN: u16 = 0;
pub const MAX_MARGIN: u16 = 20;
pub const MIN_WPM: u16 = 50;
pub const MAX_WPM: u16 = 1000;

fn default_paragraph_spacing() -> u8 {
    0
}

fn default_margin() -> u16 {
    1
}

fn default_wpm() -> u16 {
    200
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BookSort {
    #[default]
    RecentFirst,
    NameAsc,
    NameDesc,
}

impl BookSort {
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::RecentFirst => Self::NameAsc,
            Self::NameAsc => Self::NameDesc,
            Self::NameDesc => Self::RecentFirst,
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::RecentFirst => "Recent",
            Self::NameAsc => "A-Z",
            Self::NameDesc => "Z-A",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub books_dir: PathBuf,
    #[serde(default)]
    pub theme: ThemePreset,
    #[serde(default)]
    pub custom_palette: Option<Base16Palette>,
    #[serde(default = "default_paragraph_spacing")]
    pub paragraph_spacing: u8,
    #[serde(default = "default_margin")]
    pub margin: u16,
    #[serde(default)]
    pub line_spacing: bool,
    #[serde(default)]
    pub justified: bool,
    #[serde(default = "default_wpm")]
    pub wpm: u16,
    #[serde(default)]
    pub book_sort: BookSort,
}

impl AppConfig {
    pub fn data_dir() -> Result<PathBuf> {
        let base = dirs::config_dir()
            .or_else(|| dirs::home_dir().map(|h| h.join(".config")))
            .context("Could not determine config directory")?
            .join("baca");
        fs::create_dir_all(&base)
            .with_context(|| format!("Failed to create config directory: {base:?}"))?;
        Ok(base)
    }

    pub fn default_books_dir() -> Result<PathBuf> {
        let home = dirs::home_dir().context("Could not determine home directory")?;
        Ok(home.join("doc").join("books"))
    }

    pub fn config_path() -> Result<PathBuf> {
        Ok(Self::data_dir()?.join("config.json"))
    }

    pub fn load_or_create() -> Result<(Self, Option<String>)> {
        let path = Self::config_path()?;
        if path.exists() {
            let content = fs::read_to_string(&path)
                .with_context(|| format!("Failed to read config file: {path:?}"))?;
            match serde_json::from_str::<Self>(&content) {
                Ok(mut cfg) => {
                    cfg.books_dir = expand_tilde(&cfg.books_dir)?;
                    cfg.paragraph_spacing = cfg
                        .paragraph_spacing
                        .clamp(MIN_PARAGRAPH_SPACING, MAX_PARAGRAPH_SPACING);
                    cfg.margin = cfg.margin.clamp(MIN_MARGIN, MAX_MARGIN);
                    cfg.wpm = cfg.wpm.clamp(MIN_WPM, MAX_WPM);
                    return Ok((cfg, None));
                }
                Err(e) => {
                    log::error!("Corrupted config.json ({e}); backing up to .bak");
                    let _ = fs::rename(&path, path.with_extension("json.bak"));
                    let cfg = Self::default_config()?;
                    cfg.save()?;
                    return Ok((cfg, Some("Invalid config.json (backed up to .bak)".into())));
                }
            }
        }
        let cfg = Self::default_config()?;
        cfg.save()?;
        Ok((cfg, None))
    }

    fn default_config() -> Result<Self> {
        Ok(Self {
            books_dir: Self::default_books_dir()?,
            theme: ThemePreset::Dark,
            custom_palette: Some(Base16Palette::default_dark()),
            paragraph_spacing: default_paragraph_spacing(),
            margin: default_margin(),
            line_spacing: false,
            justified: false,
            wpm: default_wpm(),
            book_sort: BookSort::default(),
        })
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::config_path()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        fs::write(&path, json)?;
        Ok(())
    }

    pub fn active_colors(&self) -> ThemeColors {
        let palette = match self.theme {
            ThemePreset::Dark => Base16Palette::default_dark(),
            ThemePreset::Light => Base16Palette::daylight_paper(),
            ThemePreset::Amoled => Base16Palette::amoled_night(),
            ThemePreset::Custom => self
                .custom_palette
                .clone()
                .unwrap_or_else(Base16Palette::default_dark),
        };
        palette.resolve()
    }

    pub fn cycle_theme(&mut self) -> ThemeColors {
        self.theme = self.theme.next(self.custom_palette.is_some());
        self.persist();
        self.active_colors()
    }

    pub fn cycle_book_sort(&mut self) -> BookSort {
        self.book_sort = self.book_sort.next();
        self.persist();
        self.book_sort
    }

    pub fn cycle_paragraph_spacing(&mut self) -> u8 {
        self.paragraph_spacing = if self.paragraph_spacing >= MAX_PARAGRAPH_SPACING {
            MIN_PARAGRAPH_SPACING
        } else {
            self.paragraph_spacing + 1
        };
        self.persist();
        self.paragraph_spacing
    }

    pub fn toggle_line_spacing(&mut self) -> bool {
        self.line_spacing = !self.line_spacing;
        self.persist();
        self.line_spacing
    }

    pub fn toggle_justified(&mut self) -> bool {
        self.justified = !self.justified;
        self.persist();
        self.justified
    }

    pub fn adjust_margin(&mut self, delta: i16) -> u16 {
        let next = (self.margin as i16 + delta).clamp(MIN_MARGIN as i16, MAX_MARGIN as i16) as u16;
        if next != self.margin {
            self.margin = next;
            self.persist();
        }
        self.margin
    }

    pub fn adjust_wpm(&mut self, delta: i16) -> u16 {
        let next = (self.wpm as i16 + delta).clamp(MIN_WPM as i16, MAX_WPM as i16) as u16;
        if next != self.wpm {
            self.wpm = next;
            self.persist();
        }
        self.wpm
    }

    fn persist(&self) {
        if let Err(e) = self.save() {
            warn!("Failed to persist config preference: {e}");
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

pub fn parse_launch_target(cfg: &AppConfig) -> Result<LaunchTarget> {
    let mut args = env::args().skip(1);
    let mut cli_dir: Option<PathBuf> = None;
    let mut positional: Option<PathBuf> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!(
                    "baca - Terminal EPUB Reader\n\n\
                     USAGE:\n    \
                     baca [OPTIONS] [PATH]\n\n\
                     ARGS:\n    \
                     [PATH]                   An .epub file to open directly, or a books directory\n\n\
                     OPTIONS:\n    \
                     -d, --books-dir <DIR>    Directory containing .epub files\n    \
                     -h, --help               Show this help message\n\n\
                     CONFIG:\n    \
                     ~/.config/baca/config.json (default books_dir: ~/doc/books)"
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
                anyhow::bail!("Unknown argument: '{other}'. Run with --help for usage.");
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
            .is_some_and(|ext| ext.eq_ignore_ascii_case("epub"));

        if is_epub || path.is_file() {
            let abs_path = fs::canonicalize(&path).unwrap_or(path);
            return Ok(LaunchTarget::SingleFile(abs_path));
        }
        return Ok(LaunchTarget::Directory(path));
    }

    Ok(LaunchTarget::Directory(cfg.books_dir.clone()))
}

pub fn scan_epubs(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        warn!("Failed to read directory: {dir:?}");
        return out;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("epub"))
        {
            let canonical = fs::canonicalize(&path).unwrap_or(path);
            out.push(canonical);
        }
    }

    out.sort();
    out
}
