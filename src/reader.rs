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

pub struct BookReader {
    current_epub: Option<EpubDoc<BufReader<File>>>,
    pub current_file: Option<String>,
    current_content: Option<String>,
    pub styled_lines: Vec<Line<'static>>,
    cached_wrap_width: u16,
    cached_wrapped_lines: usize,
    pub current_chapter: usize,
    pub total_chapters: usize,
    pub scroll_offset: usize,
    pub font_scale: i8,
    last_scroll_time: Instant,
    scroll_speed: usize,
    regex: RegexPatterns,
    pub debug_mode: bool,
}

impl BookReader {
    pub fn new(colors: ThemeColors) -> Result<Self> {
        let regex = RegexPatterns::new().context("Failed to compile regex patterns")?;
        Ok(Self {
            current_epub: None,
            current_file: None,
            current_content: None,
            styled_lines: vec![Line::from(Span::styled(
                "Select a book and press Enter to read",
                Style::default().fg(colors.muted),
            ))],
            cached_wrap_width: 0,
            cached_wrapped_lines: 0,
            current_chapter: 0,
            total_chapters: 0,
            scroll_offset: 0,
            font_scale: 0,
            last_scroll_time: Instant::now(),
            scroll_speed: 1,
            regex,
            debug_mode: false,
        })
    }

    pub fn is_loaded(&self) -> bool {
        self.current_epub.is_some()
    }

    pub fn load_epub(&mut self, path: &Path, bookmarks: &Bookmarks, colors: ThemeColors) -> bool {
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
                self.update_content(colors);
                true
            }
            Err(e) => {
                error!("Failed to load EPUB {}: {}", path_str, e);
                false
            }
        }
    }

    pub fn adjust_font_scale(&mut self, delta: i8, bookmarks: &mut Bookmarks, colors: ThemeColors) {
        let new_scale = (self.font_scale + delta).clamp(MIN_FONT_SCALE, MAX_FONT_SCALE);
        if new_scale != self.font_scale {
            self.font_scale = new_scale;
            self.cached_wrap_width = 0;
            self.update_content(colors);
            self.save_bookmark(bookmarks);
        }
    }

    pub fn reset_font_scale(&mut self, bookmarks: &mut Bookmarks, colors: ThemeColors) {
        if self.font_scale != 0 {
            self.font_scale = 0;
            self.cached_wrap_width = 0;
            self.update_content(colors);
            self.save_bookmark(bookmarks);
        }
    }

    pub fn effective_width(&self, area_width: u16) -> u16 {
        let base = area_width.saturating_sub(2) as i32;
        if base <= 20 {
            return area_width;
        }
        let padding = (self.font_scale as i32) * 4;
        (base - padding).clamp(24, area_width as i32) as u16
    }

    pub fn update_content(&mut self, colors: ThemeColors) {
        self.cached_wrap_width = 0;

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
                        self.styled_lines =
                            Self::build_styled_lines(&text, self.font_scale, colors);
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
    }

    pub fn next_chapter(&mut self, bookmarks: &mut Bookmarks, colors: ThemeColors) {
        if let Some(doc) = &mut self.current_epub {
            if self.current_chapter < self.total_chapters.saturating_sub(1) && doc.go_next() {
                self.current_chapter += 1;
                self.scroll_offset = 0;
                self.update_content(colors);
                self.save_bookmark(bookmarks);
            }
        }
    }

    pub fn prev_chapter(&mut self, bookmarks: &mut Bookmarks, colors: ThemeColors) {
        if let Some(doc) = &mut self.current_epub {
            if self.current_chapter > 0 && doc.go_prev() {
                self.current_chapter -= 1;
                self.scroll_offset = 0;
                self.update_content(colors);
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
        if delta > 0 {
            self.scroll_offset = self.scroll_offset.saturating_add(step);
        } else {
            self.scroll_offset = self.scroll_offset.saturating_sub(step);
        }
        debug!("Scroll offset: {}", self.scroll_offset);
        self.save_bookmark(bookmarks);
    }

    pub fn toggle_debug(&mut self, colors: ThemeColors) {
        self.debug_mode = !self.debug_mode;
        self.update_content(colors);
    }

    pub fn chapter_progress(&mut self, visible_width: u16, visible_height: usize) -> u32 {
        let effective_w = self.effective_width(visible_width + 2).saturating_sub(2);
        if effective_w > 0 && self.cached_wrap_width != effective_w {
            if let Some(ref content) = self.current_content {
                let options = Options::new(effective_w as usize)
                    .word_separator(textwrap::WordSeparator::AsciiSpace)
                    .wrap_algorithm(WrapAlgorithm::OptimalFit(Penalties::default()));
                let wrapped = fill(content, &options);
                let base_lines = wrapped.lines().count();
                let extra_spacing = if self.font_scale >= 2 {
                    content.lines().count()
                } else {
                    0
                };
                self.cached_wrapped_lines = base_lines + extra_spacing;
                self.cached_wrap_width = effective_w;
            }
        }

        let max_scroll = self.cached_wrapped_lines.saturating_sub(visible_height);
        if max_scroll > 0 {
            ((self.scroll_offset as f32 / max_scroll as f32) * 100.0).min(100.0) as u32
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
        let text = content.replace('\n', "");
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

        let text = text
            .replace("</p>", "")
            .replace("<br>", "\n")
            .replace("<br/>", "\n")
            .replace("<br />", "\n")
            .replace("<blockquote>", "\n    ")
            .replace("</blockquote>", "\n")
            .replace("<em>", "_")
            .replace("</em>", "_")
            .replace("<i>", "_")
            .replace("</i>", "_")
            .replace("<strong>", "**")
            .replace("</strong>", "**")
            .replace("<b>", "**")
            .replace("</b>", "**");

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
        colors: ThemeColors,
    ) -> Vec<Line<'static>> {
        let mut styled_lines = Vec::new();
        let mut is_italic = false;
        let mut is_bold = false;

        for line in content_str.lines() {
            let mut spans = Vec::new();
            let mut current_text = String::new();
            let mut chars = line.chars().peekable();

            while let Some(c) = chars.next() {
                if c == '_' {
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
                } else if c == '*' && chars.peek() == Some(&'*') {
                    chars.next();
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
            if font_scale >= 2 {
                styled_lines.push(Line::from(""));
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
            // Use Base16 base0E subtle accent + italic so emphasis stands out even on fonts lacking true italics
            style = style.fg(colors.italic_fg).italic();
        }
        if bold || font_scale >= 4 {
            // Use Base16 base07 brightest foreground for bold emphasis
            style = style.fg(colors.fg_bright).bold();
        }
        Span::styled(text, style)
    }
}
