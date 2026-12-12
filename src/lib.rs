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
    FileFilter,
    Content,
    SearchInput,
    GlobalSearch,
    Toc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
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

pub struct App {
    pub config: AppConfig,
    pub colors: ThemeColors,
    pub epub_files: Vec<PathBuf>,
    pub visible_books: Vec<PathBuf>,
    pub book_filter: String,
    pub book_sort: BookSort,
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

        let mut app = Self {
            config,
            colors,
            epub_files,
            visible_books: Vec::new(),
            book_filter: String::new(),
            book_sort: BookSort::default(),
            list_state: ListState::default(),
            reader,
            mode: Mode::FileList,
            bookmarks,
            books_dir,
            status_error,
        };

        app.rebuild_visible_books(initial_file.as_deref());

        if let Some(file_path) = initial_file {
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

    pub fn rebuild_visible_books(&mut self, preserve_path: Option<&Path>) {
        let target_path = preserve_path.map(Path::to_path_buf).or_else(|| {
            self.list_state
                .selected()
                .and_then(|idx| self.visible_books.get(idx).cloned())
        });

        let query = self.book_filter.trim().to_lowercase();
        let mut filtered: Vec<PathBuf> = self
            .epub_files
            .iter()
            .filter(|path| {
                if query.is_empty() {
                    return true;
                }
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase()
                    .contains(&query)
            })
            .cloned()
            .collect();

        match self.book_sort {
            BookSort::NameAsc => {
                filtered.sort_by_key(|p| {
                    p.file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase()
                });
            }
            BookSort::NameDesc => {
                filtered.sort_by(|a, b| {
                    let a_name = a
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase();
                    let b_name = b
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase();
                    b_name.cmp(&a_name)
                });
            }
            BookSort::RecentFirst => {
                filtered.sort_by(|a, b| {
                    let a_key = a.to_string_lossy();
                    let b_key = b.to_string_lossy();
                    let a_ts = self.bookmarks.get_bookmark(&a_key).map(|bm| bm.last_read);
                    let b_ts = self.bookmarks.get_bookmark(&b_key).map(|bm| bm.last_read);

                    match (a_ts, b_ts) {
                        (Some(ta), Some(tb)) => tb.cmp(&ta),
                        (Some(_), None) => std::cmp::Ordering::Less,
                        (None, Some(_)) => std::cmp::Ordering::Greater,
                        (None, None) => {
                            let a_name = a
                                .file_stem()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .to_lowercase();
                            let b_name = b
                                .file_stem()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .to_lowercase();
                            a_name.cmp(&b_name)
                        }
                    }
                });
            }
        }

        self.visible_books = filtered;

        if self.visible_books.is_empty() {
            self.list_state.select(None);
        } else if let Some(ref wanted) = target_path
            && let Some(pos) = self.visible_books.iter().position(|p| p == wanted)
        {
            self.list_state.select(Some(pos));
        } else {
            let clamped = self
                .list_state
                .selected()
                .unwrap_or(0)
                .min(self.visible_books.len() - 1);
            self.list_state.select(Some(clamped));
        }
    }

    pub fn cycle_book_sort(&mut self) {
        self.book_sort = self.book_sort.next();
        self.rebuild_visible_books(None);
    }

    pub fn set_book_filter(&mut self, filter: String) {
        self.book_filter = filter;
        self.rebuild_visible_books(None);
    }

    pub fn clear_book_filter(&mut self) {
        if !self.book_filter.is_empty() {
            self.book_filter.clear();
            self.rebuild_visible_books(None);
        }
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
        self.rebuild_visible_books(None);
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
