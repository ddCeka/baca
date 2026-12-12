mod bookmark;
mod config;
mod html;
mod reader;
mod theme;
mod ui;

use std::{
    fs::{self, File},
    io::{Write, stdout},
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use anyhow::{Context, Result};
use jiff::Timestamp;
use log::{LevelFilter, Log, Metadata, Record, info};
use ratatui::{
    DefaultTerminal,
    crossterm::{
        event::{
            self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind,
            KeyModifiers, MouseEventKind,
        },
        execute,
    },
    widgets::ListState,
};

use crate::bookmark::Bookmarks;
use crate::config::{AppConfig, LaunchTarget, parse_launch_target, scan_epubs};
use crate::reader::{BookReader, LayoutPrefs};
use crate::theme::ThemeColors;

struct FileLogger {
    file: Mutex<File>,
    level: LevelFilter,
}

impl FileLogger {
    fn init(level: LevelFilter, file: File) {
        let logger = Box::leak(Box::new(Self {
            file: Mutex::new(file),
            level,
        }));
        if log::set_logger(logger).is_ok() {
            log::set_max_level(level);
        }
    }
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata())
            && let Ok(mut file) = self.file.lock()
        {
            let _ = writeln!(
                file,
                "{} [{}] {}",
                Timestamp::now(),
                record.level(),
                record.args()
            );
        }
    }

    fn flush(&self) {
        if let Ok(mut file) = self.file.lock() {
            let _ = file.flush();
        }
    }
}

struct MouseCaptureGuard;

impl MouseCaptureGuard {
    fn new() -> Result<Self> {
        execute!(stdout(), EnableMouseCapture).context("Failed to enable mouse capture")?;
        Ok(Self)
    }
}

impl Drop for MouseCaptureGuard {
    fn drop(&mut self) {
        let _ = execute!(stdout(), DisableMouseCapture);
    }
}

#[derive(PartialEq, Clone, Copy)]
pub enum Mode {
    FileList,
    Content,
    SearchInput,
    GlobalSearch,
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
    fn new(config: AppConfig, target: LaunchTarget, config_warn: Option<String>) -> Result<Self> {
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

    fn refresh_books(&mut self) {
        self.epub_files = scan_epubs(&self.books_dir);
        if self.epub_files.is_empty() {
            self.list_state.select(None);
        } else if self.list_state.selected().is_none() {
            self.list_state.select(Some(0));
        }
    }

    fn apply_pref_change<F: FnOnce(&mut AppConfig)>(&mut self, f: F) {
        f(&mut self.config);
        let prefs = self.layout_prefs();
        self.reader.update_content(self.colors, prefs);
    }

    fn cycle_theme(&mut self) {
        self.colors = self.config.cycle_theme();
        let prefs = self.layout_prefs();
        self.reader.update_content(self.colors, prefs);
    }
}

fn main() -> Result<()> {
    if let Ok(bm_path) = Bookmarks::default_path()
        && let Some(dir) = bm_path.parent()
        && let Ok(log_file) = File::create(dir.join("baca.log"))
    {
        FileLogger::init(LevelFilter::Info, log_file);
    }

    if let Err(e) = run() {
        log::error!("Fatal error: {e:#}");
        return Err(e);
    }
    Ok(())
}

fn run() -> Result<()> {
    let (app_config, config_warn) = AppConfig::load_or_create()?;
    let target = parse_launch_target(&app_config)?;
    let mut app = App::new(app_config, target, config_warn)?;

    let res = ratatui::run(|terminal| {
        let _mouse_guard = MouseCaptureGuard::new()?;
        run_app(terminal, &mut app)
    });
    app.bookmarks.flush();
    res
}

fn run_app(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    let flush_delay = Duration::from_millis(500);
    let index_poll_interval = Duration::from_millis(120);
    let mut needs_redraw = true;

    loop {
        if app.reader.poll_background_index() {
            needs_redraw = true;
        }

        if needs_redraw {
            terminal.draw(|f| ui::draw(f, app))?;
            needs_redraw = false;
        }

        let poll_timeout = match (app.bookmarks.dirty_since(), app.reader.is_indexing()) {
            (Some(dirty_at), true) => Some(
                flush_delay
                    .saturating_sub(dirty_at.elapsed())
                    .min(index_poll_interval),
            ),
            (Some(dirty_at), false) => Some(flush_delay.saturating_sub(dirty_at.elapsed())),
            (None, true) => Some(index_poll_interval),
            (None, false) => None,
        };

        let event = if let Some(timeout) = poll_timeout {
            if event::poll(timeout)? {
                Some(event::read()?)
            } else {
                if let Some(dirty_at) = app.bookmarks.dirty_since()
                    && dirty_at.elapsed() >= flush_delay
                {
                    app.bookmarks.flush();
                }
                None
            }
        } else {
            Some(event::read()?)
        };

        match event {
            Some(Event::Resize(_, _)) => {
                needs_redraw = true;
            }
            Some(Event::Mouse(mouse)) => {
                app.status_error = None;
                match mouse.kind {
                    MouseEventKind::ScrollDown => {
                        needs_redraw = true;
                        match app.mode {
                            Mode::FileList => {
                                if !app.epub_files.is_empty() {
                                    let next = match app.list_state.selected() {
                                        Some(i) => (i + 1).min(app.epub_files.len() - 1),
                                        None => 0,
                                    };
                                    app.list_state.select(Some(next));
                                }
                            }
                            Mode::GlobalSearch => {
                                app.reader.global_search_next();
                            }
                            Mode::Content | Mode::SearchInput => {
                                app.reader.scroll_by(3, &mut app.bookmarks);
                            }
                        }
                    }
                    MouseEventKind::ScrollUp => {
                        needs_redraw = true;
                        match app.mode {
                            Mode::FileList => {
                                if !app.epub_files.is_empty() {
                                    let prev =
                                        app.list_state.selected().unwrap_or(0).saturating_sub(1);
                                    app.list_state.select(Some(prev));
                                }
                            }
                            Mode::GlobalSearch => {
                                app.reader.global_search_prev();
                            }
                            Mode::Content | Mode::SearchInput => {
                                app.reader.scroll_by(-3, &mut app.bookmarks);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Some(Event::Key(key)) if key.kind == KeyEventKind::Press => {
                app.status_error = None;
                needs_redraw = true;
                let prefs = app.layout_prefs();

                if app.mode == Mode::SearchInput {
                    match key.code {
                        KeyCode::Esc => {
                            app.reader.clear_search(app.colors, prefs);
                            app.mode = Mode::Content;
                        }
                        KeyCode::Enter => {
                            app.reader.confirm_search(&mut app.bookmarks);
                            app.bookmarks.flush();
                            app.mode = Mode::Content;
                        }
                        KeyCode::Backspace => {
                            let mut q = std::mem::take(&mut app.reader.search_query);
                            q.pop();
                            app.reader
                                .set_search_query(q, app.colors, prefs, true, None);
                        }
                        KeyCode::Char('c')
                            if key.modifiers.contains(KeyModifiers::CONTROL)
                                || key.modifiers.contains(KeyModifiers::ALT) =>
                        {
                            app.reader.toggle_search_case(app.colors, prefs, None);
                        }
                        KeyCode::Char(c)
                            if !key.modifiers.contains(KeyModifiers::CONTROL)
                                && !key.modifiers.contains(KeyModifiers::ALT) =>
                        {
                            let mut q = std::mem::take(&mut app.reader.search_query);
                            q.push(c);
                            app.reader
                                .set_search_query(q, app.colors, prefs, true, None);
                        }
                        _ => {}
                    }
                    continue;
                }

                if app.mode == Mode::GlobalSearch {
                    match key.code {
                        KeyCode::Esc => {
                            app.mode = Mode::Content;
                        }
                        KeyCode::Enter => {
                            if app.reader.jump_to_selected_global_match(
                                &mut app.bookmarks,
                                app.colors,
                                prefs,
                            ) {
                                app.bookmarks.flush();
                                app.mode = Mode::Content;
                            }
                        }
                        KeyCode::Down => {
                            app.reader.global_search_next();
                        }
                        KeyCode::Up => {
                            app.reader.global_search_prev();
                        }
                        KeyCode::Char('n') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            app.reader.global_search_next();
                        }
                        KeyCode::Char('p') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            app.reader.global_search_prev();
                        }
                        KeyCode::Char('c')
                            if key.modifiers.contains(KeyModifiers::CONTROL)
                                || key.modifiers.contains(KeyModifiers::ALT) =>
                        {
                            app.reader.toggle_global_search_case();
                        }
                        KeyCode::Backspace => {
                            let mut q = std::mem::take(&mut app.reader.global_search_query);
                            q.pop();
                            app.reader.set_global_search_query(q);
                        }
                        KeyCode::Char(c)
                            if !key.modifiers.contains(KeyModifiers::CONTROL)
                                && !key.modifiers.contains(KeyModifiers::ALT) =>
                        {
                            let mut q = std::mem::take(&mut app.reader.global_search_query);
                            q.push(c);
                            app.reader.set_global_search_query(q);
                        }
                        _ => {}
                    }
                    continue;
                }

                match key.code {
                    KeyCode::Char('q') => {
                        app.bookmarks.flush();
                        return Ok(());
                    }
                    KeyCode::Char('t') => app.cycle_theme(),
                    KeyCode::Char('/') => {
                        if app.mode == Mode::Content && app.reader.is_loaded() {
                            app.mode = Mode::SearchInput;
                        }
                    }
                    KeyCode::Char('?') => {
                        if app.mode == Mode::Content && app.reader.is_loaded() {
                            app.reader.open_global_search();
                            app.mode = Mode::GlobalSearch;
                        }
                    }
                    KeyCode::Char('n') => {
                        if app.mode == Mode::Content && !app.reader.search_matches.is_empty() {
                            app.reader
                                .next_search_match(&mut app.bookmarks, app.colors, prefs);
                        }
                    }
                    KeyCode::Char('N') => {
                        if app.mode == Mode::Content && !app.reader.search_matches.is_empty() {
                            app.reader
                                .prev_search_match(&mut app.bookmarks, app.colors, prefs);
                        }
                    }
                    KeyCode::Char('c') => {
                        if app.mode == Mode::Content && !app.reader.search_query.is_empty() {
                            app.reader.toggle_search_case(
                                app.colors,
                                prefs,
                                Some(&mut app.bookmarks),
                            );
                        }
                    }
                    KeyCode::Char('j') | KeyCode::Down => {
                        if app.mode == Mode::FileList {
                            if !app.epub_files.is_empty() {
                                let next = match app.list_state.selected() {
                                    Some(i) => (i + 1).min(app.epub_files.len() - 1),
                                    None => 0,
                                };
                                app.list_state.select(Some(next));
                            }
                        } else {
                            app.reader.scroll_by(1, &mut app.bookmarks);
                        }
                    }
                    KeyCode::Char('k') | KeyCode::Up => {
                        if app.mode == Mode::FileList {
                            if !app.epub_files.is_empty() {
                                let prev = app.list_state.selected().unwrap_or(0).saturating_sub(1);
                                app.list_state.select(Some(prev));
                            }
                        } else {
                            app.reader.scroll_by(-1, &mut app.bookmarks);
                        }
                    }
                    KeyCode::PageDown | KeyCode::Char(' ') => {
                        if app.mode == Mode::Content {
                            app.reader.scroll_by(10, &mut app.bookmarks);
                        }
                    }
                    KeyCode::PageUp => {
                        if app.mode == Mode::Content {
                            app.reader.scroll_by(-10, &mut app.bookmarks);
                        }
                    }
                    KeyCode::Char('h') | KeyCode::Left => {
                        if app.mode == Mode::Content {
                            app.reader
                                .prev_chapter(&mut app.bookmarks, app.colors, prefs);
                            app.bookmarks.flush();
                        }
                    }
                    KeyCode::Char('l') | KeyCode::Right => {
                        if app.mode == Mode::Content {
                            app.reader
                                .next_chapter(&mut app.bookmarks, app.colors, prefs);
                            app.bookmarks.flush();
                        }
                    }
                    KeyCode::Char('+' | '=') => {
                        if app.mode == Mode::Content {
                            app.reader
                                .adjust_font_scale(1, &mut app.bookmarks, app.colors, prefs);
                        }
                    }
                    KeyCode::Char('-' | '_') => {
                        if app.mode == Mode::Content {
                            app.reader
                                .adjust_font_scale(-1, &mut app.bookmarks, app.colors, prefs);
                        }
                    }
                    KeyCode::Char('0') => {
                        if app.mode == Mode::Content {
                            app.reader
                                .reset_font_scale(&mut app.bookmarks, app.colors, prefs);
                        }
                    }
                    KeyCode::Char('a') => {
                        if app.mode == Mode::Content {
                            app.apply_pref_change(|c| {
                                c.toggle_justified();
                            });
                        }
                    }
                    KeyCode::Char('p') => {
                        if app.mode == Mode::Content {
                            app.apply_pref_change(|c| {
                                c.cycle_paragraph_spacing();
                            });
                        }
                    }
                    KeyCode::Char('s') => {
                        if app.mode == Mode::Content {
                            app.apply_pref_change(|c| {
                                c.toggle_line_spacing();
                            });
                        }
                    }
                    KeyCode::Char(']') => {
                        if app.mode == Mode::Content {
                            app.apply_pref_change(|c| {
                                c.adjust_margin(1);
                            });
                        }
                    }
                    KeyCode::Char('[') => {
                        if app.mode == Mode::Content {
                            app.apply_pref_change(|c| {
                                c.adjust_margin(-1);
                            });
                        }
                    }
                    KeyCode::Enter => {
                        if app.mode == Mode::FileList
                            && let Some(idx) = app.list_state.selected()
                            && let Some(path) = app.epub_files.get(idx).cloned()
                        {
                            app.bookmarks.flush();
                            match app
                                .reader
                                .load_epub(&path, &app.bookmarks, app.colors, prefs)
                            {
                                Ok(()) => app.mode = Mode::Content,
                                Err(err) => app.status_error = Some(err),
                            }
                        }
                    }
                    KeyCode::Esc => {
                        if app.mode == Mode::Content && !app.reader.search_query.is_empty() {
                            app.reader.clear_search(app.colors, prefs);
                        } else if app.mode == Mode::Content {
                            app.bookmarks.flush();
                            if let Some(ref current_file) = app.reader.current_file
                                && let Some(pos) = app
                                    .epub_files
                                    .iter()
                                    .position(|f| f.to_string_lossy() == *current_file)
                            {
                                app.list_state.select(Some(pos));
                            }
                            app.mode = Mode::FileList;
                        }
                    }
                    KeyCode::Tab | KeyCode::Char('b') => {
                        app.mode = if app.mode == Mode::FileList {
                            if app.reader.is_loaded() {
                                Mode::Content
                            } else {
                                Mode::FileList
                            }
                        } else {
                            app.bookmarks.flush();
                            if let Some(ref current_file) = app.reader.current_file
                                && let Some(pos) = app
                                    .epub_files
                                    .iter()
                                    .position(|f| f.to_string_lossy() == *current_file)
                            {
                                app.list_state.select(Some(pos));
                            }
                            Mode::FileList
                        };
                    }
                    KeyCode::Char('r') => {
                        if app.mode == Mode::FileList {
                            app.refresh_books();
                        }
                    }
                    KeyCode::Char('d') if app.mode == Mode::Content => {
                        app.reader.toggle_debug(app.colors, prefs);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}
