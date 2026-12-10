use std::{
    fs::{self, File},
    io::BufReader,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use epub::doc::EpubDoc;
use log::{debug, error, info};
use ratatui::{
    style::{Style, Stylize},
    text::{Line, Span},
};
use textwrap::{fill, wrap_algorithms::Penalties, Options, WrapAlgorithm};

use crate::bookmark::Bookmarks;
use crate::regex_patterns::RegexPatterns;
use crate::theme::ThemeColors;

pub const MIN_FONT_SCALE: i8 = -3;
pub const MAX_FONT_SCALE: i8 = 6;

const ITALIC_SENTINEL: char = '\x01';
const BOLD_SENTINEL: char = '\x02';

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

pub struct BookReader {
    current_epub: Option<EpubDoc<BufReader<File>>>,
    pub current_file: Option<String>,
    current_content: Option<String>,
    pub styled_lines: Vec<Line<'static>>,
    cached_render_lines: Vec<Line<'static>>,
    cached_render_width: u16,
    cached_render_prefs: Option<LayoutPrefs>,
    cached_wrap_width: u16,
    cached_wrapped_lines: usize,
    cached_line_spacing: bool,
    pub current_chapter: usize,
    pub total_chapters: usize,
    pub scroll_offset: usize,
    pub max_scroll: usize,
    pub font_scale: i8,
    last_scroll_time: Instant,
    scroll_speed: usize,
    regex: RegexPatterns,
    pub debug_mode: bool,

    pub search_query: String,
    pub search_case_sensitive: bool,
    pub search_matches: Vec<SearchMatch>,
    pub current_match_idx: Option<usize>,
    last_known_width: u16,
    last_known_height: usize,
}

impl BookReader {
    pub fn new(colors: ThemeColors) -> Result<Self> {
        let regex = RegexPatterns::new().context("Failed to compile regex patterns")?;
        let initial_lines = vec![Line::from(Span::styled(
            "Select a book and press Enter to read",
            Style::default().fg(colors.muted),
        ))];
        Ok(Self {
            current_epub: None,
            current_file: None,
            current_content: None,
            styled_lines: initial_lines.clone(),
            cached_render_lines: initial_lines,
            cached_render_width: 0,
            cached_render_prefs: None,
            cached_wrap_width: 0,
            cached_wrapped_lines: 0,
            cached_line_spacing: false,
            current_chapter: 0,
            total_chapters: 0,
            scroll_offset: 0,
            max_scroll: 0,
            font_scale: 0,
            last_scroll_time: Instant::now(),
            scroll_speed: 1,
            regex,
            debug_mode: false,
            search_query: String::new(),
            search_case_sensitive: false,
            search_matches: Vec::new(),
            current_match_idx: None,
            last_known_width: 0,
            last_known_height: 0,
        })
    }

    pub fn is_loaded(&self) -> bool {
        self.current_epub.is_some()
    }

    fn invalidate_caches(&mut self) {
        self.cached_wrap_width = 0;
        self.cached_render_width = 0;
        self.cached_render_prefs = None;
    }

    pub fn load_epub(
        &mut self,
        path: &Path,
        bookmarks: &Bookmarks,
        colors: ThemeColors,
        prefs: LayoutPrefs,
    ) -> bool {
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let path_str = canonical.to_string_lossy().to_string();
        info!("Attempting to load EPUB: {}", path_str);

        match EpubDoc::new(&canonical) {
            Ok(mut doc) => {
                self.total_chapters = doc.get_num_pages();

                if let Some(bookmark) = bookmarks.get_bookmark(&path_str).cloned() {
                    self.font_scale = bookmark.font_scale.clamp(MIN_FONT_SCALE, MAX_FONT_SCALE);
                    doc.set_current_page(0);
                    let mut reached = true;
                    for _ in 0..bookmark.chapter {
                        if !doc.go_next() {
                            reached = false;
                            break;
                        }
                    }

                    if reached && doc.get_current_page() == bookmark.chapter {
                        self.current_chapter = bookmark.chapter;
                        self.scroll_offset = bookmark.scroll_offset;
                    } else {
                        doc.set_current_page(0);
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
                self.current_file = Some(path_str);
                self.update_content(colors, prefs);
                true
            }
            Err(e) => {
                error!("Failed to load EPUB {}: {}", path_str, e);
                false
            }
        }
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
        let after_margin = inner_width.saturating_sub(margin.saturating_mul(2)) as i32;
        if after_margin <= 20 {
            return inner_width.max(1);
        }
        let scale_padding = (self.font_scale as i32) * 4;
        (after_margin - scale_padding).clamp(20, after_margin) as u16
    }

    fn effective_paragraph_blank_lines(&self, prefs: LayoutPrefs) -> usize {
        let scale_bonus = if self.font_scale >= 2 { 1 } else { 0 };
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
                    let text = Self::process_html_content(&content, &self.regex);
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

        let needle = if self.search_case_sensitive {
            self.search_query.clone()
        } else {
            self.search_query.to_lowercase()
        };
        let needle_char_len = self.search_query.chars().count();
        if needle_char_len == 0 {
            return;
        }

        for (line_idx, line) in self.styled_lines.iter().enumerate() {
            let plain: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
            if plain.is_empty() {
                continue;
            }

            if self.search_case_sensitive {
                let mut byte_offset = 0;
                while let Some(pos) = plain[byte_offset..].find(&needle) {
                    let abs_byte = byte_offset + pos;
                    let char_start = plain[..abs_byte].chars().count();
                    self.search_matches.push(SearchMatch {
                        line_idx,
                        char_start,
                        char_len: needle_char_len,
                    });
                    byte_offset = abs_byte + needle.len().max(1);
                }
            } else {
                let haystack_chars: Vec<char> = plain.chars().collect();
                let needle_chars: Vec<char> = needle.chars().collect();
                if haystack_chars.len() >= needle_chars.len() {
                    let mut i = 0;
                    while i <= haystack_chars.len() - needle_chars.len() {
                        let matched = haystack_chars[i..i + needle_chars.len()]
                            .iter()
                            .zip(needle_chars.iter())
                            .all(|(h, n)| h.to_lowercase().eq(n.to_lowercase()));
                        if matched {
                            self.search_matches.push(SearchMatch {
                                line_idx,
                                char_start: i,
                                char_len: needle_chars.len(),
                            });
                            i += needle_chars.len();
                        } else {
                            i += 1;
                        }
                    }
                }
            }
        }

        if !self.search_matches.is_empty() {
            self.current_match_idx = Some(0);
            self.apply_search_highlights(colors, prefs);
            if jump_to_first {
                self.scroll_to_current_match(bookmarks, prefs);
            }
        } else {
            self.invalidate_caches();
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

        let mut visual_row = 0usize;
        for line in self.styled_lines.iter().take(m.line_idx) {
            let chars: usize = line.spans.iter().map(|s| s.content.chars().count()).sum();
            let wrapped_rows = if chars == 0 {
                1
            } else {
                chars.div_ceil(width as usize)
            };
            visual_row += wrapped_rows * if prefs.line_spacing { 2 } else { 1 };
        }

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
        if self.debug_mode || text_width == 0 || (!prefs.line_spacing && !prefs.justified) {
            return &self.styled_lines;
        }

        if self.cached_render_width == text_width && self.cached_render_prefs == Some(prefs) {
            return &self.cached_render_lines;
        }

        let wrapped =
            wrap_and_align_lines(&self.styled_lines, text_width as usize, prefs.justified);

        if prefs.line_spacing {
            let mut spaced = Vec::with_capacity(wrapped.len() * 2);
            for line in wrapped {
                spaced.push(line);
                spaced.push(Line::from(""));
            }
            self.cached_render_lines = spaced;
        } else {
            self.cached_render_lines = wrapped;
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
        if let Some(doc) = &mut self.current_epub {
            if self.current_chapter < self.total_chapters.saturating_sub(1) && doc.go_next() {
                self.current_chapter += 1;
                self.scroll_offset = 0;
                self.update_content(colors, prefs);
                self.save_bookmark(bookmarks);
            }
        }
    }

    pub fn prev_chapter(
        &mut self,
        bookmarks: &mut Bookmarks,
        colors: ThemeColors,
        prefs: LayoutPrefs,
    ) {
        if let Some(doc) = &mut self.current_epub {
            if self.current_chapter > 0 && doc.go_prev() {
                self.current_chapter -= 1;
                self.scroll_offset = 0;
                self.update_content(colors, prefs);
                self.save_bookmark(bookmarks);
            }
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

    pub fn chapter_progress(
        &mut self,
        text_width: u16,
        visible_height: usize,
        prefs: LayoutPrefs,
    ) -> u32 {
        self.last_known_width = text_width;
        self.last_known_height = visible_height;

        if (prefs.justified || prefs.line_spacing) && !self.debug_mode && text_width > 0 {
            let total = self.render_lines(text_width, prefs).len();
            self.max_scroll = total.saturating_sub(visible_height);
            self.scroll_offset = self.scroll_offset.min(self.max_scroll);
            return if self.max_scroll > 0 {
                ((self.scroll_offset as f32 / self.max_scroll as f32) * 100.0).min(100.0) as u32
            } else {
                100
            };
        }

        if text_width > 0
            && (self.cached_wrap_width != text_width
                || self.cached_line_spacing != prefs.line_spacing)
        {
            if let Some(ref content) = self.current_content {
                let options = Options::new(text_width as usize)
                    .word_separator(textwrap::WordSeparator::AsciiSpace)
                    .wrap_algorithm(WrapAlgorithm::OptimalFit(Penalties::default()));
                let wrapped = fill(content, &options);
                let base_lines = wrapped.lines().count();
                let extra_para_lines =
                    content.lines().count() * self.effective_paragraph_blank_lines(prefs);
                let mut total = base_lines + extra_para_lines;
                if prefs.line_spacing && !self.debug_mode {
                    total *= 2;
                }
                self.cached_wrapped_lines = total;
                self.cached_wrap_width = text_width;
                self.cached_line_spacing = prefs.line_spacing;
            }
        }

        self.max_scroll = self.cached_wrapped_lines.saturating_sub(visible_height);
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
                self.scroll_offset,
                self.font_scale,
            );
        }
    }

    pub fn process_html_content(content: &str, regex: &RegexPatterns) -> String {
        let text = content
            .replace('\n', "")
            .replace([ITALIC_SENTINEL, BOLD_SENTINEL], "");
        let text = regex.css_rule.replace_all(&text, "");
        let text = regex.h_open.replace_all(&text, "\n");
        let text = regex.h_close.replace_all(&text, "\n");
        let text = regex.multi_space.replace_all(&text, " ");
        let text = regex.leading_space.replace_all(&text, "");
        let text = regex.line_leading_space.replace_all(&text, "\n");

        let mut first_paragraph = true;
        let text = regex.p_tag.replace_all(&text, |_: &regex::Captures| {
            if first_paragraph {
                first_paragraph = false;
                ""
            } else {
                "\n    "
            }
        });

        let italic_str = ITALIC_SENTINEL.to_string();
        let bold_str = BOLD_SENTINEL.to_string();

        let text = text
            .replace("</p>", "")
            .replace("<br>", "\n")
            .replace("<br/>", "\n")
            .replace("<br />", "\n")
            .replace("<blockquote>", "\n    ")
            .replace("</blockquote>", "\n")
            .replace("<em>", &italic_str)
            .replace("</em>", &italic_str)
            .replace("<i>", &italic_str)
            .replace("</i>", &italic_str)
            .replace("<strong>", &bold_str)
            .replace("</strong>", &bold_str)
            .replace("<b>", &bold_str)
            .replace("</b>", &bold_str);

        let text = regex.remaining_tags.replace_all(&text, "");

        let text = text
            .replace("&nbsp;", " ")
            .replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&mdash;", "—")
            .replace("&ndash;", "–")
            .replace("&hellip;", "...")
            .replace("&ldquo;", "\u{201C}")
            .replace("&rdquo;", "\u{201D}")
            .replace("&lsquo;", "\u{2018}")
            .replace("&rsquo;", "\u{2019}");

        let text = regex.empty_lines.replace_all(&text, "\n");
        let mut text = regex.multi_newline.replace_all(&text, "\n").into_owned();

        if text.starts_with("\n    ") {
            text.replace_range(1..5, "");
        }

        text.trim().to_string()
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

fn highlight_line_ranges(line: &Line<'static>, ranges: &[(usize, usize, Style)]) -> Line<'static> {
    let mut new_spans: Vec<Span<'static>> = Vec::new();
    let mut char_pos = 0usize;

    for span in &line.spans {
        let base_style = span.style;
        let mut buf = String::new();
        let mut current_style = base_style;

        for ch in span.content.chars() {
            let override_style = ranges
                .iter()
                .find(|(s, e, _)| char_pos >= *s && char_pos < *e)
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
) -> Vec<Line<'static>> {
    if max_width == 0 {
        return lines.to_vec();
    }

    let mut output = Vec::new();

    for line in lines {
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
            let w_len = word.text.chars().count();
            if current_row.is_empty() {
                current_row.push(word);
                current_len += w_len;
            } else if current_len + 1 + w_len <= max_width {
                current_row.push(word);
                current_len += 1 + w_len;
            } else {
                wrapped_rows.push((current_indent, std::mem::take(&mut current_row)));
                current_indent = 0;
                current_row.push(word);
                current_len = w_len;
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

            let even_extra = if gaps > 0 { extra_spaces / gaps } else { 0 };
            let remainder = if gaps > 0 { extra_spaces % gaps } else { 0 };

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

    output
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
        let mut reader = BookReader::new(colors).unwrap();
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
        let regex = RegexPatterns::new().unwrap();
        let html =
            "Use snake_case_var and 2 * 3 ** 4 with <em>italics</em> and <strong>bold</strong>.";
        let processed = BookReader::process_html_content(html, &regex);
        let lines = BookReader::build_styled_lines(&processed, 0, 0, colors);

        let plain: String = lines[0].spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(
            plain,
            "Use snake_case_var and 2 * 3 ** 4 with italics and bold."
        );
        assert_eq!(lines[0].spans.len(), 5);
    }
}
