pub mod bookmark;
pub mod config;
pub mod html;
pub mod reader;
pub mod theme;
pub mod ui;

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use log::info;
use ratatui::widgets::ListState;

use crate::bookmark::Bookmarks;
use crate::config::{AppConfig, LaunchTarget, scan_epubs};
use crate::reader::{BookReader, LayoutPrefs};
use crate::theme::ThemeColors;

#[derive(PartialEq, Clone, Copy)]
pub enum Mode {
    FileList,
    Content,
    SearchInput,
    GlobalSearch,
    Toc,
}

pub struct App {
    pub config: AppConfig,
    pub colors: ThemeColors,
    pub epub_files: Vec<PathBuf>,
    pub list_state: ListState,
    pub reader: BookReader,
    pub mode: Mode,
    pub bookmarks: Bookmarks,
    pub books_dir: PathBuf,
    pub status_error: Option<String>,
}

impl App {
    pub fn new(
        config: AppConfig,
        target: LaunchTarget,
        config_warn: Option<String>,
    ) -> Result<Self> {
        let colors = config.active_colors();
        let (bookmarks, bm_warn) = Bookmarks::load().context("Failed to load bookmarks")?;
        let status_error = config_warn.or(bm_warn);
        let reader = BookReader::new(colors);

        let (books_dir, initial_file) = match target {
            LaunchTarget::Directory(dir) => {
                fs::create_dir_all(&dir)
                    .with_context(|| format!("Failed to create books directory: {dir:?}"))?;
                (dir, None)
            }
            LaunchTarget::SingleFile(file_path) => {
                let parent = file_path
                    .parent()
                    .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
                (parent, Some(file_path))
            }
        };

        let mut epub_files = scan_epubs(&books_dir);
        if let Some(ref f) = initial_file
            && !epub_files.contains(f)
        {
            epub_files.push(f.clone());
            epub_files.sort();
        }
        info!("Found {} EPUB files in {:?}", epub_files.len(), books_dir);
        if log::log_enabled!(log::Level::Debug) {
            for file in &epub_files {
                log::debug!(
                    "  - {}",
                    file.file_name().unwrap_or_default().to_string_lossy()
                );
            }
        }

        let mut list_state = ListState::default();
        if !epub_files.is_empty() {
            list_state.select(Some(0));
        }

        let mut app = Self {
            config,
            colors,
            epub_files,
            list_state,
            reader,
            mode: Mode::FileList,
            bookmarks,
            books_dir,
            status_error,
        };

        if let Some(file_path) = initial_file {
            if let Some(pos) = app.epub_files.iter().position(|p| p == &file_path) {
                app.list_state.select(Some(pos));
            }
            let prefs = app.layout_prefs();
            match app
                .reader
                .load_epub(&file_path, &app.bookmarks, app.colors, prefs)
            {
                Ok(()) => app.mode = Mode::Content,
                Err(err) => app.status_error = Some(err),
            }
        }

        Ok(app)
    }

    #[must_use]
    pub fn layout_prefs(&self) -> LayoutPrefs {
        LayoutPrefs {
            paragraph_spacing: self.config.paragraph_spacing,
            margin: self.config.margin,
            line_spacing: self.config.line_spacing,
            justified: self.config.justified,
        }
    }

    pub fn refresh_books(&mut self) {
        self.epub_files = scan_epubs(&self.books_dir);
        if self.epub_files.is_empty() {
            self.list_state.select(None);
        } else if self.list_state.selected().is_none() {
            self.list_state.select(Some(0));
        }
    }

    pub fn apply_pref_change<F: FnOnce(&mut AppConfig)>(&mut self, f: F) {
        f(&mut self.config);
        let prefs = self.layout_prefs();
        self.reader.update_content(self.colors, prefs);
    }

    pub fn cycle_theme(&mut self) {
        self.colors = self.config.cycle_theme();
        let prefs = self.layout_prefs();
        self.reader.update_content(self.colors, prefs);
    }
}
