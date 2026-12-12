use std::{
    fs::{self, File},
    io::BufReader,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

use epub::doc::{EpubDoc, NavPoint};
use log::{debug, error, info};
use ratatui::{
    style::Style,
    text::{Line, Span},
    widgets::ListState,
};
use regex::RegexBuilder;

use crate::bookmark::Bookmarks;
use crate::html::{BOLD_SENTINEL, ITALIC_SENTINEL, process_html_content, strip_sentinels};
use crate::theme::ThemeColors;

pub const MIN_FONT_SCALE: i8 = -3;
pub const MAX_FONT_SCALE: i8 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutPrefs {
    pub paragraph_spacing: u8,
    pub margin: u16,
    pub line_spacing: bool,
    pub justified: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchMatch {
    pub line_idx: usize,
    pub char_start: usize,
    pub char_len: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalSearchMatch {
    pub chapter: usize,
    pub match_idx_in_chapter: usize,
    pub prefix: String,
    pub matched_text: String,
    pub suffix: String,
}

struct ChapterIndexResult {
    file_path: String,
    chapters: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocItem {
    pub label: String,
    pub chapter: usize,
    pub depth: usize,
}

pub struct BookReader {
    current_epub: Option<EpubDoc<BufReader<File>>>,
    pub current_file: Option<String>,
    current_content: Option<String>,
    pub styled_lines: Vec<Line<'static>>,
    cached_render_lines: Vec<Line<'static>>,
    cached_line_to_visual_row: Vec<usize>,
    cached_render_width: u16,
    cached_render_prefs: Option<LayoutPrefs>,
    pub current_chapter: usize,
    pub total_chapters: usize,
    pub scroll_offset: usize,
    pub max_scroll: usize,
    pub font_scale: i8,
    last_scroll_time: Instant,
    scroll_speed: usize,
    pub debug_mode: bool,

    pub search_query: String,
    pub search_case_sensitive: bool,
    pub search_matches: Vec<SearchMatch>,
    pub current_match_idx: Option<usize>,

    chapter_text_cache: Vec<Option<String>>,
    pub chapter_word_counts: Vec<usize>,
    all_chapters_indexed: bool,
    index_rx: Option<Receiver<ChapterIndexResult>>,
    index_cancel: Option<Arc<AtomicBool>>,
    pub global_search_query: String,
    pub global_search_matches: Vec<GlobalSearchMatch>,
    pub global_search_state: ListState,

    pub toc_items: Vec<TocItem>,
    pub toc_state: ListState,

    last_known_width: u16,
    last_known_height: usize,
}

impl BookReader {
    pub fn new(colors: ThemeColors) -> Self {
        let initial_lines = vec![Line::from(Span::styled(
            "Select a book and press Enter to read",
            Style::default().fg(colors.muted),
        ))];
        Self {
            current_epub: None,
            current_file: None,
            current_content: None,
            styled_lines: initial_lines.clone(),
            cached_render_lines: initial_lines,
            cached_line_to_visual_row: vec![0],
            cached_render_width: 0,
            cached_render_prefs: None,
            current_chapter: 0,
            total_chapters: 0,
            scroll_offset: 0,
            max_scroll: 0,
            font_scale: 0,
            last_scroll_time: Instant::now(),
            scroll_speed: 1,
            debug_mode: false,
            search_query: String::new(),
            search_case_sensitive: false,
            search_matches: Vec::new(),
            current_match_idx: None,
            chapter_text_cache: Vec::new(),
            chapter_word_counts: Vec::new(),
            all_chapters_indexed: false,
            index_rx: None,
            index_cancel: None,
            global_search_query: String::new(),
            global_search_matches: Vec::new(),
            global_search_state: ListState::default(),
            toc_items: Vec::new(),
            toc_state: ListState::default(),
            last_known_width: 0,
            last_known_height: 0,
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.current_epub.is_some()
    }

    pub fn is_indexing(&self) -> bool {
        self.index_rx.is_some() && !self.all_chapters_indexed
    }

    pub fn poll_background_index(&mut self) -> bool {
        let Some(rx) = &self.index_rx else {
            return false;
        };

        match rx.try_recv() {
            Ok(result) => {
                self.index_rx = None;
                self.index_cancel = None;
                if self.current_file.as_deref() == Some(result.file_path.as_str()) {
                    self.chapter_word_counts = result
                        .chapters
                        .iter()
                        .map(|text| text.split_whitespace().count())
                        .collect();
                    self.chapter_text_cache = result.chapters.into_iter().map(Some).collect();
                    self.all_chapters_indexed = true;
                    if !self.global_search_query.is_empty() {
                        self.recompute_global_search();
                    }
                    return true;
                }
                false
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.index_rx = None;
                self.index_cancel = None;
                false
            }
            Err(mpsc::TryRecvError::Empty) => false,
        }
    }

    fn spawn_background_indexer(&mut self, canonical_path: PathBuf, path_str: String) {
        self.cancel_background_indexer();

        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.index_rx = Some(rx);
        self.index_cancel = Some(Arc::clone(&cancel));
        self.all_chapters_indexed = false;

        thread::spawn(move || {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let Ok(mut doc) = EpubDoc::new(&canonical_path) else {
                return;
            };
            let total = doc.get_num_chapters();
            let mut chapters = Vec::with_capacity(total);
            doc.set_current_chapter(0);

            for idx in 0..total {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                if idx > 0 && !doc.go_next() {
                    break;
                }
                let plain = if let Some((raw_html, _)) = doc.get_current_str() {
                    let processed = process_html_content(&raw_html);
                    strip_sentinels(&processed)
                } else {
                    String::new()
                };
                chapters.push(plain);
            }

            if !cancel.load(Ordering::Relaxed) {
                let _ = tx.send(ChapterIndexResult {
                    file_path: path_str,
                    chapters,
                });
            }
        });
    }

    fn cancel_background_indexer(&mut self) {
        if let Some(flag) = self.index_cancel.take() {
            flag.store(true, Ordering::Relaxed);
        }
        self.index_rx = None;
    }

    fn invalidate_caches(&mut self) {
        self.cached_render_width = 0;
        self.cached_render_prefs = None;
        self.cached_line_to_visual_row.clear();
    }

    pub fn load_epub(
        &mut self,
        path: &Path,
        bookmarks: &mut Bookmarks,
        colors: ThemeColors,
        prefs: LayoutPrefs,
    ) -> Result<(), String> {
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let path_str = canonical.to_string_lossy().to_string();
        info!("Attempting to load EPUB: {path_str}");

        match EpubDoc::new(&canonical) {
            Ok(mut doc) => {
                self.cancel_background_indexer();
                self.total_chapters = doc.get_num_chapters();
                self.toc_items = Self::build_toc(&doc, self.total_chapters);
                self.toc_state.select(None);
                self.chapter_text_cache = vec![None; self.total_chapters];
                self.chapter_word_counts = vec![0; self.total_chapters];
                self.all_chapters_indexed = false;
                self.global_search_query.clear();
                self.global_search_matches.clear();
                self.global_search_state.select(None);

                if let Some(bookmark) = bookmarks.get_bookmark(&path_str) {
                    self.font_scale = bookmark.font_scale.clamp(MIN_FONT_SCALE, MAX_FONT_SCALE);
                    if Self::seek_doc_chapter(&mut doc, bookmark.chapter) {
                        self.current_chapter = bookmark.chapter;
                        self.scroll_offset = bookmark.scroll_offset;
                    } else {
                        doc.set_current_chapter(0);
                        self.current_chapter = 0;
                        self.scroll_offset = 0;
                    }
                } else {
                    self.font_scale = 0;
                    if self.total_chapters > 1 && doc.go_next() {
                        self.current_chapter = 1;
                        self.scroll_offset = 0;
                    } else {
                        self.current_chapter = 0;
                        self.scroll_offset = 0;
                    }
                }

                self.current_epub = Some(doc);
                self.current_file = Some(path_str.clone());
                self.update_content(colors, prefs);
                self.save_bookmark(bookmarks);
                self.spawn_background_indexer(canonical, path_str);
                Ok(())
            }
            Err(e) => {
                error!("Failed to load EPUB {path_str}: {e}");
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                Err(format!("Failed to open '{name}': invalid EPUB"))
            }
        }
    }

    fn build_toc(doc: &EpubDoc<BufReader<File>>, total_chapters: usize) -> Vec<TocItem> {
        let mut items = Vec::new();
        Self::flatten_nav_points(doc, &doc.toc, 0, &mut items);

        if items.is_empty() {
            for idx in 0..total_chapters {
                items.push(TocItem {
                    label: format!("Part {}", idx + 1),
                    chapter: idx,
                    depth: 0,
                });
            }
        }
        items
    }

    fn flatten_nav_points(
        doc: &EpubDoc<BufReader<File>>,
        points: &[NavPoint],
        depth: usize,
        out: &mut Vec<TocItem>,
    ) {
        for point in points {
            let label = point.label.trim();
            if !label.is_empty()
                && let Some(chapter) = Self::resolve_nav_chapter(doc, &point.content)
            {
                out.push(TocItem {
                    label: label.to_string(),
                    chapter,
                    depth,
                });
            }
            if !point.children.is_empty() {
                Self::flatten_nav_points(doc, &point.children, depth + 1, out);
            }
        }
    }

    fn resolve_nav_chapter(doc: &EpubDoc<BufReader<File>>, content_path: &Path) -> Option<usize> {
        let raw = content_path.to_string_lossy();
        let no_anchor = raw.split('#').next().unwrap_or(&raw);
        let trimmed = no_anchor.trim_start_matches(['.', '/']);
        let clean_path = PathBuf::from(trimmed);

        if let Some(chapter) = doc.resource_uri_to_chapter(&clean_path) {
            return Some(chapter);
        }

        doc.spine.iter().position(|item| {
            doc.resources
                .get(&item.idref)
                .is_some_and(|res| res.path.ends_with(&clean_path))
        })
    }

    pub fn open_toc(&mut self) {
        if self.toc_items.is_empty() {
            return;
        }
        let initial = self
            .toc_items
            .iter()
            .rposition(|item| item.chapter <= self.current_chapter)
            .unwrap_or(0);
        self.toc_state.select(Some(initial));
    }

    pub fn toc_next(&mut self) {
        let len = self.toc_items.len();
        if len == 0 {
            return;
        }
        let next = match self.toc_state.selected() {
            Some(i) => (i + 1) % len,
            None => 0,
        };
        self.toc_state.select(Some(next));
    }

    pub fn toc_prev(&mut self) {
        let len = self.toc_items.len();
        if len == 0 {
            return;
        }
        let prev = match self.toc_state.selected() {
            Some(0) | None => len - 1,
            Some(i) => i - 1,
        };
        self.toc_state.select(Some(prev));
    }

    pub fn jump_to_selected_toc(
        &mut self,
        bookmarks: &mut Bookmarks,
        colors: ThemeColors,
        prefs: LayoutPrefs,
    ) -> bool {
        let Some(selected_idx) = self.toc_state.selected() else {
            return false;
        };
        let Some(target) = self.toc_items.get(selected_idx).cloned() else {
            return false;
        };

        if target.chapter != self.current_chapter {
            let Some(doc) = &mut self.current_epub else {
                return false;
            };
            if !Self::seek_doc_chapter(doc, target.chapter) {
                return false;
            }
            self.current_chapter = target.chapter;
        }

        self.scroll_offset = 0;
        if self.debug_mode {
            self.debug_mode = false;
        }
        self.update_content(colors, prefs);
        self.save_bookmark(bookmarks);
        true
    }

    fn seek_doc_chapter(doc: &mut EpubDoc<BufReader<File>>, target_chapter: usize) -> bool {
        doc.set_current_chapter(0);
        for _ in 0..target_chapter {
            if !doc.go_next() {
                return false;
            }
        }
        doc.get_current_chapter() == target_chapter
    }

    pub fn adjust_font_scale(
        &mut self,
        delta: i8,
        bookmarks: &mut Bookmarks,
        colors: ThemeColors,
        prefs: LayoutPrefs,
    ) {
        let new_scale = (self.font_scale + delta).clamp(MIN_FONT_SCALE, MAX_FONT_SCALE);
        if new_scale != self.font_scale {
            self.font_scale = new_scale;
            self.invalidate_caches();
            self.update_content(colors, prefs);
            self.save_bookmark(bookmarks);
        }
    }

    pub fn reset_font_scale(
        &mut self,
        bookmarks: &mut Bookmarks,
        colors: ThemeColors,
        prefs: LayoutPrefs,
    ) {
        if self.font_scale != 0 {
            self.font_scale = 0;
            self.invalidate_caches();
            self.update_content(colors, prefs);
            self.save_bookmark(bookmarks);
        }
    }

    pub fn effective_text_width(&self, inner_width: u16, margin: u16) -> u16 {
        let after_margin = i32::from(inner_width.saturating_sub(margin.saturating_mul(2)));
        if after_margin <= 20 {
            return inner_width.max(1);
        }
        let scale_padding = i32::from(self.font_scale) * 4;
        (after_margin - scale_padding).clamp(20, after_margin) as u16
    }

    fn effective_paragraph_blank_lines(&self, prefs: LayoutPrefs) -> usize {
        let scale_bonus = usize::from(self.font_scale >= 2);
        (prefs.paragraph_spacing as usize) + scale_bonus
    }

    pub fn update_content(&mut self, colors: ThemeColors, prefs: LayoutPrefs) {
        self.invalidate_caches();

        if let Some(doc) = &mut self.current_epub {
            if let Some((content, _mime)) = doc.get_current_str() {
                if self.debug_mode {
                    self.styled_lines = content
                        .lines()
                        .map(|l| {
                            Line::from(Span::styled(
                                l.to_string(),
                                Style::default().fg(colors.fg_dark),
                            ))
                        })
                        .collect();
                    self.current_content = Some(content);
                } else {
                    let text = process_html_content(&content);
                    let stripped = strip_sentinels(&text);
                    if self.current_chapter < self.chapter_word_counts.len() {
                        self.chapter_word_counts[self.current_chapter] =
                            stripped.split_whitespace().count();
                    }
                    if self.current_chapter < self.chapter_text_cache.len()
                        && self.chapter_text_cache[self.current_chapter].is_none()
                    {
                        self.chapter_text_cache[self.current_chapter] = Some(stripped);
                    }
                    if text.is_empty() {
                        let msg = "No content available in this chapter.".to_string();
                        self.styled_lines = vec![Line::from(Span::styled(
                            msg.clone(),
                            Style::default().fg(colors.muted),
                        ))];
                        self.current_content = Some(msg);
                    } else {
                        let blank_lines = self.effective_paragraph_blank_lines(prefs);
                        self.styled_lines =
                            Self::build_styled_lines(&text, self.font_scale, blank_lines, colors);
                        self.current_content = Some(text);
                    }
                }
            } else {
                let msg = "Error reading chapter content.".to_string();
                self.styled_lines = vec![Line::from(Span::styled(
                    msg.clone(),
                    Style::default().fg(colors.error),
                ))];
                self.current_content = Some(msg);
            }
        } else {
            self.styled_lines = vec![Line::from(Span::styled(
                "Select a book and press Enter to read",
                Style::default().fg(colors.muted),
            ))];
        }

        if !self.search_query.is_empty() {
            self.recompute_search(colors, prefs, false, None);
        }
    }

    pub fn open_global_search(&mut self) {
        if !self.is_loaded() {
            return;
        }
        if !self.search_query.is_empty() && self.global_search_query.is_empty() {
            self.global_search_query = self.search_query.clone();
        }
        if !self.global_search_query.is_empty() {
            self.recompute_global_search();
        }
    }

    pub fn set_global_search_query(&mut self, query: String) {
        self.global_search_query = query;
        self.recompute_global_search();
    }

    pub fn toggle_global_search_case(&mut self) {
        self.search_case_sensitive = !self.search_case_sensitive;
        if !self.global_search_query.is_empty() {
            self.recompute_global_search();
        }
    }

    pub fn global_search_next(&mut self) {
        let len = self.global_search_matches.len();
        if len == 0 {
            return;
        }
        let next = match self.global_search_state.selected() {
            Some(i) => (i + 1) % len,
            None => 0,
        };
        self.global_search_state.select(Some(next));
    }

    pub fn global_search_prev(&mut self) {
        let len = self.global_search_matches.len();
        if len == 0 {
            return;
        }
        let prev = match self.global_search_state.selected() {
            Some(0) | None => len - 1,
            Some(i) => i - 1,
        };
        self.global_search_state.select(Some(prev));
    }

    pub fn jump_to_selected_global_match(
        &mut self,
        bookmarks: &mut Bookmarks,
        colors: ThemeColors,
        prefs: LayoutPrefs,
    ) -> bool {
        let Some(selected_idx) = self.global_search_state.selected() else {
            return false;
        };
        let Some(target) = self.global_search_matches.get(selected_idx).cloned() else {
            return false;
        };

        if target.chapter != self.current_chapter {
            let Some(doc) = &mut self.current_epub else {
                return false;
            };
            if !Self::seek_doc_chapter(doc, target.chapter) {
                return false;
            }
            self.current_chapter = target.chapter;
            self.scroll_offset = 0;
        }

        if self.debug_mode {
            self.debug_mode = false;
        }

        self.search_query = self.global_search_query.clone();
        self.update_content(colors, prefs);

        if self.search_matches.is_empty() {
            self.save_bookmark(bookmarks);
        } else {
            let idx = target
                .match_idx_in_chapter
                .min(self.search_matches.len() - 1);
            self.current_match_idx = Some(idx);
            self.apply_search_highlights(colors, prefs);
            self.scroll_to_current_match(Some(bookmarks), prefs);
        }

        true
    }

    fn recompute_global_search(&mut self) {
        self.global_search_matches.clear();
        self.global_search_state.select(None);

        if self.global_search_query.chars().count() < 2 {
            return;
        }

        let Ok(matcher) = RegexBuilder::new(&regex::escape(&self.global_search_query))
            .case_insensitive(!self.search_case_sensitive)
            .build()
        else {
            return;
        };

        for (chapter_idx, maybe_text) in self.chapter_text_cache.iter().enumerate() {
            let Some(text) = maybe_text else {
                continue;
            };
            if text.is_empty() {
                continue;
            }

            let mut chapter_match_idx = 0usize;
            for line in text.lines() {
                if line.is_empty() {
                    continue;
                }
                for mat in matcher.find_iter(line) {
                    let (prefix, matched_text, suffix) =
                        build_match_snippet(line, mat.start(), mat.end(), 28, 36);
                    self.global_search_matches.push(GlobalSearchMatch {
                        chapter: chapter_idx,
                        match_idx_in_chapter: chapter_match_idx,
                        prefix,
                        matched_text,
                        suffix,
                    });
                    chapter_match_idx += 1;
                }
            }
        }

        if !self.global_search_matches.is_empty() {
            let initial = self
                .global_search_matches
                .iter()
                .position(|m| m.chapter >= self.current_chapter)
                .unwrap_or(0);
            self.global_search_state.select(Some(initial));
        }
    }

    pub fn set_search_query(
        &mut self,
        query: String,
        colors: ThemeColors,
        prefs: LayoutPrefs,
        jump_to_first: bool,
        bookmarks: Option<&mut Bookmarks>,
    ) {
        self.search_query = query;
        self.recompute_search(colors, prefs, jump_to_first, bookmarks);
    }

    pub fn toggle_search_case(
        &mut self,
        colors: ThemeColors,
        prefs: LayoutPrefs,
        bookmarks: Option<&mut Bookmarks>,
    ) {
        self.search_case_sensitive = !self.search_case_sensitive;
        if !self.search_query.is_empty() {
            self.recompute_search(colors, prefs, true, bookmarks);
        }
    }

    pub fn clear_search(&mut self, colors: ThemeColors, prefs: LayoutPrefs) {
        if !self.search_query.is_empty() || !self.search_matches.is_empty() {
            self.search_query.clear();
            self.search_matches.clear();
            self.current_match_idx = None;
            self.update_content(colors, prefs);
        }
    }

    pub fn confirm_search(&mut self, bookmarks: &mut Bookmarks) {
        if !self.search_matches.is_empty() {
            self.save_bookmark(bookmarks);
        }
    }

    pub fn next_search_match(
        &mut self,
        bookmarks: &mut Bookmarks,
        colors: ThemeColors,
        prefs: LayoutPrefs,
    ) {
        if self.search_matches.is_empty() {
            return;
        }
        let next = match self.current_match_idx {
            Some(i) => (i + 1) % self.search_matches.len(),
            None => 0,
        };
        self.current_match_idx = Some(next);
        self.apply_search_highlights(colors, prefs);
        self.scroll_to_current_match(Some(bookmarks), prefs);
    }

    pub fn prev_search_match(
        &mut self,
        bookmarks: &mut Bookmarks,
        colors: ThemeColors,
        prefs: LayoutPrefs,
    ) {
        if self.search_matches.is_empty() {
            return;
        }
        let prev = match self.current_match_idx {
            Some(0) | None => self.search_matches.len() - 1,
            Some(i) => i - 1,
        };
        self.current_match_idx = Some(prev);
        self.apply_search_highlights(colors, prefs);
        self.scroll_to_current_match(Some(bookmarks), prefs);
    }

    fn recompute_search(
        &mut self,
        colors: ThemeColors,
        prefs: LayoutPrefs,
        jump_to_first: bool,
        bookmarks: Option<&mut Bookmarks>,
    ) {
        self.search_matches.clear();
        self.current_match_idx = None;

        self.rebuild_base_lines(colors, prefs);

        if self.search_query.is_empty() {
            self.invalidate_caches();
            return;
        }

        let Ok(matcher) = RegexBuilder::new(&regex::escape(&self.search_query))
            .case_insensitive(!self.search_case_sensitive)
            .build()
        else {
            self.invalidate_caches();
            return;
        };

        let mut plain = String::new();
        for (line_idx, line) in self.styled_lines.iter().enumerate() {
            plain.clear();
            for span in &line.spans {
                plain.push_str(span.content.as_ref());
            }
            if plain.is_empty() {
                continue;
            }

            let mut last_byte = 0;
            let mut last_char = 0;
            for mat in matcher.find_iter(&plain) {
                let char_start = last_char + plain[last_byte..mat.start()].chars().count();
                let char_len = plain[mat.start()..mat.end()].chars().count();
                last_byte = mat.end();
                last_char = char_start + char_len;

                self.search_matches.push(SearchMatch {
                    line_idx,
                    char_start,
                    char_len,
                });
            }
        }

        if self.search_matches.is_empty() {
            self.invalidate_caches();
        } else {
            self.current_match_idx = Some(0);
            self.apply_search_highlights(colors, prefs);
            if jump_to_first {
                self.scroll_to_current_match(bookmarks, prefs);
            }
        }
    }

    fn rebuild_base_lines(&mut self, colors: ThemeColors, prefs: LayoutPrefs) {
        if let Some(ref content) = self.current_content {
            if self.debug_mode {
                self.styled_lines = content
                    .lines()
                    .map(|l| {
                        Line::from(Span::styled(
                            l.to_string(),
                            Style::default().fg(colors.fg_dark),
                        ))
                    })
                    .collect();
            } else {
                let blank_lines = self.effective_paragraph_blank_lines(prefs);
                self.styled_lines =
                    Self::build_styled_lines(content, self.font_scale, blank_lines, colors);
            }
        }
    }

    fn apply_search_highlights(&mut self, colors: ThemeColors, prefs: LayoutPrefs) {
        self.rebuild_base_lines(colors, prefs);
        self.invalidate_caches();

        if self.search_matches.is_empty() {
            return;
        }

        let active_idx = self.current_match_idx;
        let passive_style = Style::default().bg(colors.search_bg).fg(colors.bg).bold();
        let active_style = Style::default().bg(colors.accent_warm).fg(colors.bg).bold();

        let mut idx = 0;
        while idx < self.search_matches.len() {
            let line_idx = self.search_matches[idx].line_idx;
            let mut ranges = Vec::new();
            while idx < self.search_matches.len() && self.search_matches[idx].line_idx == line_idx {
                let m = self.search_matches[idx];
                let style = if active_idx == Some(idx) {
                    active_style
                } else {
                    passive_style
                };
                ranges.push((m.char_start, m.char_start + m.char_len, style));
                idx += 1;
            }

            if let Some(line) = self.styled_lines.get_mut(line_idx) {
                *line = highlight_line_ranges(line, &ranges);
            }
        }
    }

    fn scroll_to_current_match(&mut self, bookmarks: Option<&mut Bookmarks>, prefs: LayoutPrefs) {
        let Some(match_idx) = self.current_match_idx else {
            return;
        };
        let Some(&m) = self.search_matches.get(match_idx) else {
            return;
        };

        let width = self.last_known_width.max(40);
        let height = self.last_known_height.max(10);

        let total_visual_lines = self.render_lines(width, prefs).len();
        self.max_scroll = total_visual_lines.saturating_sub(height);

        let visual_row = if self.debug_mode {
            m.line_idx
        } else {
            self.cached_line_to_visual_row
                .get(m.line_idx)
                .copied()
                .unwrap_or(m.line_idx)
        };

        let target = visual_row.saturating_sub(height / 3);
        self.scroll_offset = if self.max_scroll > 0 {
            target.min(self.max_scroll)
        } else {
            target
        };

        if let Some(bm) = bookmarks {
            self.save_bookmark(bm);
        }
    }

    pub fn render_lines(&mut self, text_width: u16, prefs: LayoutPrefs) -> &[Line<'static>] {
        if self.debug_mode || text_width == 0 {
            return &self.styled_lines;
        }

        if self.cached_render_width == text_width && self.cached_render_prefs == Some(prefs) {
            return &self.cached_render_lines;
        }

        let (wrapped, line_map) =
            wrap_and_align_lines(&self.styled_lines, text_width as usize, prefs.justified);

        if prefs.line_spacing {
            let mut spaced = Vec::with_capacity(wrapped.len() * 2);
            for line in wrapped {
                spaced.push(line);
                spaced.push(Line::from(""));
            }
            self.cached_render_lines = spaced;
            self.cached_line_to_visual_row = line_map.into_iter().map(|r| r * 2).collect();
        } else {
            self.cached_render_lines = wrapped;
            self.cached_line_to_visual_row = line_map;
        }

        self.cached_render_width = text_width;
        self.cached_render_prefs = Some(prefs);
        &self.cached_render_lines
    }

    pub fn next_chapter(
        &mut self,
        bookmarks: &mut Bookmarks,
        colors: ThemeColors,
        prefs: LayoutPrefs,
    ) {
        if let Some(doc) = &mut self.current_epub
            && self.current_chapter < self.total_chapters.saturating_sub(1)
            && doc.go_next()
        {
            self.current_chapter += 1;
            self.scroll_offset = 0;
            self.update_content(colors, prefs);
            self.save_bookmark(bookmarks);
        }
    }

    pub fn prev_chapter(
        &mut self,
        bookmarks: &mut Bookmarks,
        colors: ThemeColors,
        prefs: LayoutPrefs,
    ) {
        if let Some(doc) = &mut self.current_epub
            && self.current_chapter > 0
            && doc.go_prev()
        {
            self.current_chapter -= 1;
            self.scroll_offset = 0;
            self.update_content(colors, prefs);
            self.save_bookmark(bookmarks);
        }
    }

    pub fn page_down(
        &mut self,
        bookmarks: &mut Bookmarks,
        colors: ThemeColors,
        prefs: LayoutPrefs,
    ) {
        if !self.is_loaded() {
            return;
        }
        if self.scroll_offset >= self.max_scroll {
            self.next_chapter(bookmarks, colors, prefs);
        } else {
            let step = self.last_known_height.saturating_sub(2).max(1);
            self.scroll_offset = self.scroll_offset.saturating_add(step).min(self.max_scroll);
            self.save_bookmark(bookmarks);
        }
    }

    pub fn page_up(&mut self, bookmarks: &mut Bookmarks, colors: ThemeColors, prefs: LayoutPrefs) {
        if !self.is_loaded() {
            return;
        }
        if self.scroll_offset == 0 {
            self.prev_chapter(bookmarks, colors, prefs);
        } else {
            let step = self.last_known_height.saturating_sub(2).max(1);
            self.scroll_offset = self.scroll_offset.saturating_sub(step);
            self.save_bookmark(bookmarks);
        }
    }

    pub fn scroll_by(&mut self, delta: isize, bookmarks: &mut Bookmarks) {
        if self.current_content.is_none() {
            return;
        }
        let now = Instant::now();
        if now.duration_since(self.last_scroll_time) < Duration::from_millis(120) {
            self.scroll_speed = (self.scroll_speed + 1).min(8);
        } else {
            self.scroll_speed = 1;
        }
        self.last_scroll_time = now;

        let step = delta.unsigned_abs() * self.scroll_speed;
        let prev_offset = self.scroll_offset;
        if delta > 0 {
            self.scroll_offset = self.scroll_offset.saturating_add(step).min(self.max_scroll);
        } else {
            self.scroll_offset = self.scroll_offset.saturating_sub(step);
        }

        if self.scroll_offset != prev_offset {
            debug!("Scroll offset: {}", self.scroll_offset);
            self.save_bookmark(bookmarks);
        }
    }

    pub fn toggle_debug(&mut self, colors: ThemeColors, prefs: LayoutPrefs) {
        self.debug_mode = !self.debug_mode;
        self.update_content(colors, prefs);
    }

    pub fn format_reading_time(words: usize, wpm: u16) -> String {
        if words == 0 {
            return "0m".to_string();
        }
        let wpm = usize::from(wpm).max(1);
        let total_mins = words.div_ceil(wpm);
        if total_mins < 60 {
            format!("{total_mins}m")
        } else {
            let hours = total_mins / 60;
            let mins = total_mins % 60;
            if mins == 0 {
                format!("{hours}h")
            } else {
                format!("{hours}h {mins}m")
            }
        }
    }

    pub fn remaining_words(&self) -> (usize, usize) {
        let current_words = self
            .chapter_word_counts
            .get(self.current_chapter)
            .copied()
            .unwrap_or(0);

        let chapter_left = if self.max_scroll == 0 {
            current_words
        } else {
            let ratio = 1.0 - (self.scroll_offset as f64 / self.max_scroll as f64).clamp(0.0, 1.0);
            ((current_words as f64) * ratio).round() as usize
        };

        let future_chapters: usize = self
            .chapter_word_counts
            .iter()
            .skip(self.current_chapter.saturating_add(1))
            .sum();

        (chapter_left, chapter_left.saturating_add(future_chapters))
    }

    pub fn chapter_progress(
        &mut self,
        text_width: u16,
        visible_height: usize,
        prefs: LayoutPrefs,
    ) -> u32 {
        self.last_known_width = text_width;
        self.last_known_height = visible_height;

        let total = self.render_lines(text_width, prefs).len();
        self.max_scroll = total.saturating_sub(visible_height);
        self.scroll_offset = self.scroll_offset.min(self.max_scroll);

        if self.max_scroll > 0 {
            ((self.scroll_offset as f32 / self.max_scroll as f32) * 100.0).min(100.0) as u32
        } else {
            100
        }
    }

    fn save_bookmark(&self, bookmarks: &mut Bookmarks) {
        if let Some(path) = &self.current_file {
            bookmarks.update_bookmark(
                path,
                self.current_chapter,
                self.total_chapters,
                self.scroll_offset,
                self.font_scale,
            );
        }
    }

    fn build_styled_lines(
        content_str: &str,
        font_scale: i8,
        paragraph_blank_lines: usize,
        colors: ThemeColors,
    ) -> Vec<Line<'static>> {
        let mut styled_lines = Vec::new();
        let mut is_italic = false;
        let mut is_bold = false;

        let all_lines: Vec<&str> = content_str.lines().collect();
        let last_idx = all_lines.len().saturating_sub(1);

        for (idx, line) in all_lines.into_iter().enumerate() {
            let mut spans = Vec::new();
            let mut current_text = String::new();

            for c in line.chars() {
                if c == ITALIC_SENTINEL {
                    if !current_text.is_empty() {
                        spans.push(Self::make_span(
                            std::mem::take(&mut current_text),
                            is_italic,
                            is_bold,
                            font_scale,
                            colors,
                        ));
                    }
                    is_italic = !is_italic;
                } else if c == BOLD_SENTINEL {
                    if !current_text.is_empty() {
                        spans.push(Self::make_span(
                            std::mem::take(&mut current_text),
                            is_italic,
                            is_bold,
                            font_scale,
                            colors,
                        ));
                    }
                    is_bold = !is_bold;
                } else {
                    current_text.push(c);
                }
            }

            if !current_text.is_empty() {
                spans.push(Self::make_span(
                    current_text,
                    is_italic,
                    is_bold,
                    font_scale,
                    colors,
                ));
            }

            styled_lines.push(Line::from(spans));
            if idx < last_idx {
                for _ in 0..paragraph_blank_lines {
                    styled_lines.push(Line::from(""));
                }
            }
        }

        styled_lines
    }

    fn make_span(
        text: String,
        italic: bool,
        bold: bool,
        font_scale: i8,
        colors: ThemeColors,
    ) -> Span<'static> {
        let mut style = Style::default().fg(colors.fg);
        if italic {
            style = style.fg(colors.italic_fg).italic();
        }
        if bold || font_scale >= 4 {
            style = style.fg(colors.fg_bright).bold();
        }
        Span::styled(text, style)
    }
}

impl Drop for BookReader {
    fn drop(&mut self) {
        self.cancel_background_indexer();
    }
}

fn build_match_snippet(
    line: &str,
    match_start: usize,
    match_end: usize,
    before_chars: usize,
    after_chars: usize,
) -> (String, String, String) {
    let trimmed = line.trim_start();
    let trim_offset = line.len() - trimmed.len();
    let rel_start = match_start.saturating_sub(trim_offset);
    let rel_end = match_end.saturating_sub(trim_offset).min(trimmed.len());

    let before_str = &trimmed[..rel_start];
    let matched_text = trimmed[rel_start..rel_end].to_string();
    let after_str = &trimmed[rel_end..];

    let before_count = before_str.chars().count();
    let prefix = if before_count > before_chars {
        let skip = before_count - before_chars;
        let start_byte = before_str.char_indices().nth(skip).map_or(0, |(i, _)| i);
        format!("…{}", &before_str[start_byte..])
    } else {
        before_str.to_string()
    };

    let after_count = after_str.chars().count();
    let suffix = if after_count > after_chars {
        let end_byte = after_str
            .char_indices()
            .nth(after_chars)
            .map_or(after_str.len(), |(i, _)| i);
        format!("{}…", &after_str[..end_byte])
    } else {
        after_str.to_string()
    };

    (prefix, matched_text, suffix)
}

fn highlight_line_ranges(line: &Line<'static>, ranges: &[(usize, usize, Style)]) -> Line<'static> {
    let mut new_spans: Vec<Span<'static>> = Vec::new();
    let mut char_pos = 0usize;
    let mut range_idx = 0usize;

    for span in &line.spans {
        let base_style = span.style;
        let mut buf = String::new();
        let mut current_style = base_style;

        for ch in span.content.chars() {
            while range_idx < ranges.len() && ranges[range_idx].1 <= char_pos {
                range_idx += 1;
            }
            let override_style = ranges
                .get(range_idx)
                .filter(|(s, e, _)| char_pos >= *s && char_pos < *e)
                .map(|(_, _, st)| *st);
            let target_style = override_style.unwrap_or(base_style);

            if target_style != current_style {
                if !buf.is_empty() {
                    new_spans.push(Span::styled(std::mem::take(&mut buf), current_style));
                }
                current_style = target_style;
            }
            buf.push(ch);
            char_pos += 1;
        }

        if !buf.is_empty() {
            new_spans.push(Span::styled(buf, current_style));
        }
    }

    Line::from(new_spans)
}

#[derive(Clone)]
struct StyledWord {
    text: String,
    style: Style,
}

fn wrap_and_align_lines(
    lines: &[Line<'static>],
    max_width: usize,
    justified: bool,
) -> (Vec<Line<'static>>, Vec<usize>) {
    if max_width == 0 {
        let map = (0..lines.len()).collect();
        return (lines.to_vec(), map);
    }

    let mut output = Vec::new();
    let mut line_to_visual_row = Vec::with_capacity(lines.len());

    for line in lines {
        line_to_visual_row.push(output.len());

        if line.spans.is_empty() {
            output.push(Line::from(""));
            continue;
        }

        let mut leading_spaces = 0usize;
        let mut leading_style = line.spans[0].style;
        let mut found_non_space = false;

        for span in &line.spans {
            for ch in span.content.chars() {
                if ch == ' ' {
                    leading_spaces += 1;
                    leading_style = span.style;
                } else {
                    found_non_space = true;
                    break;
                }
            }
            if found_non_space {
                break;
            }
        }

        if !found_non_space {
            output.push(Line::from(""));
            continue;
        }

        let mut words: Vec<StyledWord> = Vec::new();
        for span in &line.spans {
            let style = span.style;
            let mut word_buf = String::new();
            for ch in span.content.chars() {
                if ch.is_whitespace() {
                    if !word_buf.is_empty() {
                        words.push(StyledWord {
                            text: std::mem::take(&mut word_buf),
                            style,
                        });
                    }
                } else {
                    word_buf.push(ch);
                }
            }
            if !word_buf.is_empty() {
                words.push(StyledWord {
                    text: word_buf,
                    style,
                });
            }
        }

        if words.is_empty() {
            output.push(Line::from(""));
            continue;
        }

        let mut wrapped_rows: Vec<(usize, Vec<StyledWord>)> = Vec::new();
        let mut current_row: Vec<StyledWord> = Vec::new();
        let mut current_indent = leading_spaces.min(max_width.saturating_sub(4));
        let mut current_len = current_indent;

        for word in words {
            let mut remaining_word = word.text;
            let style = word.style;

            loop {
                let w_len = remaining_word.chars().count();
                if w_len == 0 {
                    break;
                }

                let avail = if current_row.is_empty() {
                    max_width.saturating_sub(current_indent).max(1)
                } else {
                    max_width.saturating_sub(current_len + 1)
                };

                if w_len <= avail {
                    if !current_row.is_empty() {
                        current_len += 1;
                    }
                    current_row.push(StyledWord {
                        text: remaining_word,
                        style,
                    });
                    current_len += w_len;
                    break;
                } else if current_row.is_empty() {
                    let split_byte = remaining_word
                        .char_indices()
                        .nth(avail)
                        .map_or(remaining_word.len(), |(idx, _)| idx);
                    let head = remaining_word[..split_byte].to_string();
                    remaining_word = remaining_word[split_byte..].to_string();
                    wrapped_rows.push((current_indent, vec![StyledWord { text: head, style }]));
                    current_indent = 0;
                    current_len = 0;
                } else {
                    wrapped_rows.push((current_indent, std::mem::take(&mut current_row)));
                    current_indent = 0;
                    current_len = 0;
                }
            }
        }

        if !current_row.is_empty() {
            wrapped_rows.push((current_indent, current_row));
        }

        let last_row_idx = wrapped_rows.len().saturating_sub(1);
        for (row_idx, (indent, row_words)) in wrapped_rows.into_iter().enumerate() {
            let is_last_line = row_idx == last_row_idx;
            let gaps = row_words.len().saturating_sub(1);

            let words_char_len: usize = row_words.iter().map(|w| w.text.chars().count()).sum();
            let base_used = indent + words_char_len + gaps;
            let extra_spaces = if justified && !is_last_line && gaps > 0 && max_width > base_used {
                max_width - base_used
            } else {
                0
            };

            let even_extra = extra_spaces.checked_div(gaps).unwrap_or(0);
            let remainder = extra_spaces.checked_rem(gaps).unwrap_or(0);

            let mut spans: Vec<Span<'static>> = Vec::new();
            if indent > 0 {
                spans.push(Span::styled(" ".repeat(indent), leading_style));
            }

            for (w_idx, word) in row_words.into_iter().enumerate() {
                if w_idx > 0 {
                    let gap_idx = w_idx - 1;
                    let spaces = 1 + even_extra + usize::from(gap_idx < remainder);
                    spans.push(Span::styled(" ".repeat(spaces), word.style));
                }
                spans.push(Span::styled(word.text, word.style));
            }

            output.push(Line::from(spans));
        }
    }

    (output, line_to_visual_row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Base16Palette;

    #[test]
    fn test_in_chapter_search_case_insensitive_and_navigation() {
        let colors = Base16Palette::default_dark().resolve();
        let prefs = LayoutPrefs {
            paragraph_spacing: 0,
            margin: 1,
            line_spacing: false,
            justified: false,
        };
        let mut reader = BookReader::new(colors);
        reader.current_content = Some("Hello world\nAnother WORLD here".to_string());
        reader.set_search_query("world".to_string(), colors, prefs, false, None);

        assert_eq!(reader.search_matches.len(), 2);
        assert_eq!(reader.current_match_idx, Some(0));

        let mut bm = Bookmarks::default();
        reader.next_search_match(&mut bm, colors, prefs);
        assert_eq!(reader.current_match_idx, Some(1));

        reader.prev_search_match(&mut bm, colors, prefs);
        assert_eq!(reader.current_match_idx, Some(0));
    }

    #[test]
    fn test_literal_underscores_and_asterisks_preserved() {
        let colors = Base16Palette::default_dark().resolve();
        let html =
            "Use snake_case_var and 2 * 3 ** 4 with <em>italics</em> and <strong>bold</strong>.";
        let processed = process_html_content(html);
        let lines = BookReader::build_styled_lines(&processed, 0, 0, colors);

        let plain: String = lines[0].spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(
            plain,
            "Use snake_case_var and 2 * 3 ** 4 with italics and bold."
        );
        assert_eq!(lines[0].spans.len(), 5);
    }

    #[test]
    fn test_long_paragraph_wrapping_and_search_jump_alignment() {
        let colors = Base16Palette::default_dark().resolve();
        let prefs = LayoutPrefs {
            paragraph_spacing: 1,
            margin: 1,
            line_spacing: true,
            justified: false,
        };
        let mut reader = BookReader::new(colors);
        reader.last_known_width = 40;
        reader.last_known_height = 10;

        let long_para = "word ".repeat(100);
        reader.current_content = Some(format!(
            "{}\nSecond paragraph target_needle here",
            long_para.trim()
        ));
        reader.set_search_query("target_needle".to_string(), colors, prefs, true, None);

        let expected_visual_row = reader.cached_line_to_visual_row[2];
        assert!(expected_visual_row > 10);
        assert_eq!(
            reader.scroll_offset,
            expected_visual_row
                .saturating_sub(10 / 3)
                .min(reader.max_scroll)
        );
    }

    #[test]
    fn test_global_search_across_cached_chapters_and_selection() {
        let colors = Base16Palette::default_dark().resolve();
        let mut reader = BookReader::new(colors);
        reader.total_chapters = 3;
        reader.current_chapter = 1;
        reader.all_chapters_indexed = true;
        reader.chapter_text_cache = vec![
            Some("Intro chapter without match".to_string()),
            Some("First dragon appears in chapter two".to_string()),
            Some("Another DRAGON and a second dragon here".to_string()),
        ];

        reader.set_global_search_query("dragon".to_string());
        assert_eq!(reader.global_search_matches.len(), 3);
        assert_eq!(reader.global_search_matches[0].chapter, 1);
        assert_eq!(reader.global_search_matches[0].match_idx_in_chapter, 0);
        assert_eq!(reader.global_search_matches[1].chapter, 2);
        assert_eq!(reader.global_search_matches[1].match_idx_in_chapter, 0);
        assert_eq!(reader.global_search_matches[2].chapter, 2);
        assert_eq!(reader.global_search_matches[2].match_idx_in_chapter, 1);
        assert_eq!(reader.global_search_state.selected(), Some(0));

        reader.global_search_next();
        assert_eq!(reader.global_search_state.selected(), Some(1));

        reader.toggle_global_search_case();
        assert_eq!(reader.global_search_matches.len(), 2);
    }

    #[test]
    fn test_reading_time_estimates() {
        assert_eq!(BookReader::format_reading_time(0, 200), "0m");
        assert_eq!(BookReader::format_reading_time(150, 150), "1m");
        assert_eq!(BookReader::format_reading_time(300, 150), "2m");
        assert_eq!(BookReader::format_reading_time(9_000, 150), "1h");
        assert_eq!(BookReader::format_reading_time(11_250, 150), "1h 15m");
    }
}
