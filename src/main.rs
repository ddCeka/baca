use std::{
    fs::File,
    io::{Write, stdout},
    sync::Mutex,
    time::Duration,
};

use anyhow::{Context, Result};
use jiff::Timestamp;
use log::{LevelFilter, Log, Metadata, Record};
use ratatui::{
    DefaultTerminal,
    crossterm::{
        event::{
            self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind,
            KeyModifiers, MouseButton, MouseEventKind,
        },
        execute,
    },
};

use baca::{
    App, Mode,
    config::{AppConfig, parse_launch_target},
    ui,
};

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

fn main() -> Result<()> {
    if let Ok(dir) = AppConfig::data_dir()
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

fn switch_to_file_list(app: &mut App) {
    app.bookmarks.flush();
    let current = app
        .reader
        .current_file
        .as_ref()
        .map(std::path::PathBuf::from);
    app.rebuild_visible_books(current.as_deref());
    app.mode = Mode::FileList;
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
                            Mode::FileList | Mode::FileFilter => {
                                if !app.visible_books.is_empty() {
                                    let next = match app.list_state.selected() {
                                        Some(i) => (i + 1).min(app.visible_books.len() - 1),
                                        None => 0,
                                    };
                                    app.list_state.select(Some(next));
                                }
                            }
                            Mode::GlobalSearch => {
                                app.reader.global_search_next();
                            }
                            Mode::Toc => {
                                app.reader.toc_next();
                            }
                            Mode::Content | Mode::SearchInput => {
                                app.reader.scroll_by(3, &mut app.bookmarks);
                            }
                            Mode::Help => {
                                app.help_scroll = app.help_scroll.saturating_add(3);
                            }
                        }
                    }
                    MouseEventKind::ScrollUp => {
                        needs_redraw = true;
                        match app.mode {
                            Mode::FileList | Mode::FileFilter => {
                                if !app.visible_books.is_empty() {
                                    let prev =
                                        app.list_state.selected().unwrap_or(0).saturating_sub(1);
                                    app.list_state.select(Some(prev));
                                }
                            }
                            Mode::GlobalSearch => {
                                app.reader.global_search_prev();
                            }
                            Mode::Toc => {
                                app.reader.toc_prev();
                            }
                            Mode::Content | Mode::SearchInput => {
                                app.reader.scroll_by(-3, &mut app.bookmarks);
                            }
                            Mode::Help => {
                                app.help_scroll = app.help_scroll.saturating_sub(3);
                            }
                        }
                    }
                    MouseEventKind::Down(MouseButton::Left)
                        if app.mode == Mode::Content && app.reader.is_loaded() =>
                    {
                        needs_redraw = true;
                        let prefs = app.layout_prefs();
                        let width = terminal.size()?.width;
                        let zone = (width / 4).max(1);

                        if mouse.column < zone {
                            app.reader.page_up(&mut app.bookmarks, app.colors, prefs);
                        } else if mouse.column >= width.saturating_sub(zone) {
                            app.reader.page_down(&mut app.bookmarks, app.colors, prefs);
                        } else {
                            app.reader.open_toc();
                            app.mode = Mode::Toc;
                        }
                    }
                    _ => {}
                }
            }
            Some(Event::Key(key)) if key.kind == KeyEventKind::Press => {
                app.status_error = None;
                needs_redraw = true;
                let prefs = app.layout_prefs();

                if app.mode == Mode::FileFilter {
                    match key.code {
                        KeyCode::Esc => {
                            app.clear_book_filter();
                            app.mode = Mode::FileList;
                        }
                        KeyCode::Enter => {
                            app.mode = Mode::FileList;
                        }
                        KeyCode::Down => {
                            if !app.visible_books.is_empty() {
                                let next = match app.list_state.selected() {
                                    Some(i) => (i + 1).min(app.visible_books.len() - 1),
                                    None => 0,
                                };
                                app.list_state.select(Some(next));
                            }
                        }
                        KeyCode::Up => {
                            if !app.visible_books.is_empty() {
                                let prev = app.list_state.selected().unwrap_or(0).saturating_sub(1);
                                app.list_state.select(Some(prev));
                            }
                        }
                        KeyCode::Backspace => {
                            let mut q = std::mem::take(&mut app.book_filter);
                            q.pop();
                            app.set_book_filter(q);
                        }
                        KeyCode::Char(c)
                            if !key.modifiers.contains(KeyModifiers::CONTROL)
                                && !key.modifiers.contains(KeyModifiers::ALT) =>
                        {
                            let mut q = std::mem::take(&mut app.book_filter);
                            q.push(c);
                            app.set_book_filter(q);
                        }
                        _ => {}
                    }
                    continue;
                }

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

                if app.mode == Mode::Toc {
                    match key.code {
                        KeyCode::Esc | KeyCode::Char('T' | 'q') => {
                            app.mode = Mode::Content;
                        }
                        KeyCode::Enter => {
                            if app.reader.jump_to_selected_toc(
                                &mut app.bookmarks,
                                app.colors,
                                prefs,
                            ) {
                                app.bookmarks.flush();
                                app.mode = Mode::Content;
                            }
                        }
                        KeyCode::Down | KeyCode::Char('j') => {
                            app.reader.toc_next();
                        }
                        KeyCode::Up | KeyCode::Char('k') => {
                            app.reader.toc_prev();
                        }
                        _ => {}
                    }
                    continue;
                }

                if app.mode == Mode::Help {
                    match key.code {
                        KeyCode::Esc | KeyCode::F(1) | KeyCode::Char('H' | 'q') => {
                            app.mode = if app.reader.is_loaded() {
                                Mode::Content
                            } else {
                                Mode::FileList
                            };
                        }
                        KeyCode::Down | KeyCode::Char('j') => {
                            app.help_scroll = app.help_scroll.saturating_add(1);
                        }
                        KeyCode::Up | KeyCode::Char('k') => {
                            app.help_scroll = app.help_scroll.saturating_sub(1);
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
                    KeyCode::Char('o') if app.mode == Mode::FileList => {
                        app.cycle_book_sort();
                    }
                    KeyCode::Char('T') => {
                        if app.mode == Mode::Content && app.reader.is_loaded() {
                            app.reader.open_toc();
                            app.mode = Mode::Toc;
                        }
                    }
                    KeyCode::Char('/') => {
                        if app.mode == Mode::FileList {
                            app.mode = Mode::FileFilter;
                        } else if app.mode == Mode::Content && app.reader.is_loaded() {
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
                            if !app.visible_books.is_empty() {
                                let next = match app.list_state.selected() {
                                    Some(i) => (i + 1).min(app.visible_books.len() - 1),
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
                            if !app.visible_books.is_empty() {
                                let prev = app.list_state.selected().unwrap_or(0).saturating_sub(1);
                                app.list_state.select(Some(prev));
                            }
                        } else {
                            app.reader.scroll_by(-1, &mut app.bookmarks);
                        }
                    }
                    KeyCode::PageDown | KeyCode::Char(' ') => {
                        if app.mode == Mode::Content {
                            app.reader.page_down(&mut app.bookmarks, app.colors, prefs);
                        }
                    }
                    KeyCode::PageUp => {
                        if app.mode == Mode::Content {
                            app.reader.page_up(&mut app.bookmarks, app.colors, prefs);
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
                    KeyCode::Char('w') if app.mode == Mode::Content => {
                        app.config.adjust_wpm(25);
                    }
                    KeyCode::Char('W') if app.mode == Mode::Content => {
                        app.config.adjust_wpm(-25);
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
                            && let Some(path) = app.visible_books.get(idx).cloned()
                        {
                            app.bookmarks.flush();
                            match app
                                .reader
                                .load_epub(&path, &mut app.bookmarks, app.colors, prefs)
                            {
                                Ok(()) => app.mode = Mode::Content,
                                Err(err) => app.status_error = Some(err),
                            }
                        }
                    }
                    KeyCode::Esc => {
                        if app.mode == Mode::FileList && !app.book_filter.is_empty() {
                            app.clear_book_filter();
                        } else if app.mode == Mode::Content && !app.reader.search_query.is_empty() {
                            app.reader.clear_search(app.colors, prefs);
                        } else if app.mode == Mode::Content {
                            switch_to_file_list(app);
                        }
                    }
                    KeyCode::Tab | KeyCode::Char('b') => {
                        if app.mode == Mode::FileList {
                            if app.reader.is_loaded() {
                                app.mode = Mode::Content;
                            }
                        } else {
                            switch_to_file_list(app);
                        }
                    }
                    KeyCode::Char('r') => {
                        if app.mode == Mode::FileList {
                            app.refresh_books();
                        }
                    }
                    KeyCode::F(1) | KeyCode::Char('H') => {
                        app.help_scroll = 0;
                        app.mode = Mode::Help;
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
