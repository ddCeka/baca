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
    style::{Color, Style, Stylize},
    text::{Line, Span},
};
use textwrap::{fill, wrap_algorithms::Penalties, Options, WrapAlgorithm};

use crate::bookmark::Bookmarks;
use crate::regex_patterns::RegexPatterns;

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
    last_scroll_time: Instant,
    scroll_speed: usize,
    regex: RegexPatterns,
    pub debug_mode: bool,
}

impl BookReader {
    pub fn new() -> Result<Self> {
        let regex = RegexPatterns::new().context("Failed to compile regex patterns")?;
        Ok(Self {
            current_epub: None,
            current_file: None,
            current_content: None,
            styled_lines: vec![Line::from("Select a book and press Enter to read")],
            cached_wrap_width: 0,
            cached_wrapped_lines: 0,
            current_chapter: 0,
            total_chapters: 0,
            scroll_offset: 0,
            last_scroll_time: Instant::now(),
            scroll_speed: 1,
            regex,
            debug_mode: false,
        })
    }

    pub fn is_loaded(&self) -> bool {
        self.current_epub.is_some()
    }

    pub fn load_epub(&mut self, path: &Path, bookmarks: &Bookmarks) -> bool {
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let path_str = canonical.to_string_lossy().to_string();
        info!("Attempting to load EPUB: {}", path_str);

        match EpubDoc::new(&canonical) {
            Ok(mut doc) => {
                self.total_chapters = doc.get_num_pages();

                if let Some(bookmark) = bookmarks.get_bookmark(&path_str).cloned() {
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
                } else if self.total_chapters > 1 && doc.go_next() {
                    self.current_chapter = 1;
                    self.scroll_offset = 0;
                } else {
                    self.current_chapter = 0;
                    self.scroll_offset = 0;
                }

                self.current_epub = Some(doc);
                self.current_file = Some(path_str);
                self.update_content();
                true
            }
            Err(e) => {
                error!("Failed to load EPUB {}: {}", path_str, e);
                false
            }
        }
    }

    pub fn update_content(&mut self) {
        self.cached_wrap_width = 0;

        if let Some(doc) = &mut self.current_epub {
            if let Some((content, _mime)) = doc.get_current_str() {
                if self.debug_mode {
                    self.styled_lines =
                        content.lines().map(|l| Line::from(l.to_string())).collect();
                    self.current_content = Some(content);
                } else {
                    let text = Self::process_html_content(&content, &self.regex);
                    if text.is_empty() {
                        let msg = "No content available in this chapter.".to_string();
                        self.styled_lines = vec![Line::from(msg.clone())];
                        self.current_content = Some(msg);
                    } else {
                        self.styled_lines = Self::build_styled_lines(&text);
                        self.current_content = Some(text);
                    }
                }
            } else {
                let msg = "Error reading chapter content.".to_string();
                self.styled_lines = vec![Line::from(msg.clone())];
                self.current_content = Some(msg);
            }
        }
    }

    pub fn next_chapter(&mut self, bookmarks: &mut Bookmarks) {
        if let Some(doc) = &mut self.current_epub {
            if self.current_chapter < self.total_chapters.saturating_sub(1) && doc.go_next() {
                self.current_chapter += 1;
                self.scroll_offset = 0;
                self.update_content();
                self.save_bookmark(bookmarks);
            }
        }
    }

    pub fn prev_chapter(&mut self, bookmarks: &mut Bookmarks) {
        if let Some(doc) = &mut self.current_epub {
            if self.current_chapter > 0 && doc.go_prev() {
                self.current_chapter -= 1;
                self.scroll_offset = 0;
                self.update_content();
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

    pub fn toggle_debug(&mut self) {
        self.debug_mode = !self.debug_mode;
        self.update_content();
    }

    pub fn chapter_progress(&mut self, visible_width: u16, visible_height: usize) -> u32 {
        if visible_width > 0 && self.cached_wrap_width != visible_width {
            if let Some(ref content) = self.current_content {
                let options = Options::new(visible_width as usize)
                    .word_separator(textwrap::WordSeparator::AsciiSpace)
                    .wrap_algorithm(WrapAlgorithm::OptimalFit(Penalties::default()));
                let wrapped = fill(content, &options);
                self.cached_wrapped_lines = wrapped.lines().count();
                self.cached_wrap_width = visible_width;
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
            bookmarks.update_bookmark(path, self.current_chapter, self.scroll_offset);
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

    fn build_styled_lines(content_str: &str) -> Vec<Line<'static>> {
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
                        ));
                    }
                    is_bold = !is_bold;
                } else {
                    current_text.push(c);
                }
            }

            if !current_text.is_empty() {
                spans.push(Self::make_span(current_text, is_italic, is_bold));
            }

            styled_lines.push(Line::from(spans));
        }

        styled_lines
    }

    fn make_span(text: String, italic: bool, bold: bool) -> Span<'static> {
        let mut style = Style::default().fg(Color::White);
        if italic {
            style = style.italic();
        }
        if bold {
            style = style.bold();
        }
        Span::styled(text, style)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get_test_regex() -> RegexPatterns {
        RegexPatterns::new().unwrap()
    }

    #[test]
    fn test_html_formatting() {
        let regex = get_test_regex();
        let test_content = r#"
            <h1>Header 1</h1>
            <p>First paragraph with <em>italic</em> text.</p>
            <p>Second paragraph with <strong>bold</strong> text.</p>
            <blockquote>A blockquote</blockquote>
            <p>Third paragraph with <br/> line break.</p>
            <p>Fourth paragraph with &quot;quotes&quot; and &mdash; dash.</p>
        "#;

        let content = BookReader::process_html_content(test_content, &regex);

        assert!(content.contains("Header 1"));
        assert!(content.contains("First paragraph with _italic_ text."));
        assert!(content.contains("Second paragraph with **bold** text."));
        assert!(content.contains("Third paragraph with \n line break."));
        assert!(content.contains("Fourth paragraph with \"quotes\" and — dash."));
        assert!(content.contains("    A blockquote"));
    }

    #[test]
    fn test_empty_content() {
        let regex = get_test_regex();
        assert!(BookReader::process_html_content("", &regex).is_empty());
    }

    #[test]
    fn test_html_entities() {
        let regex = get_test_regex();
        let test_content = r#"<p>&amp; &lt; &gt; &apos; &ldquo; &rdquo; &lsquo; &rsquo;</p>"#;
        let content = BookReader::process_html_content(test_content, &regex);
        let expected = "& < > ' \u{201C} \u{201D} \u{2018} \u{2019}";
        assert_eq!(content, expected);
    }

    #[test]
    fn test_paragraph_indentation() {
        let regex = get_test_regex();
        let test_content = r#"<p>First paragraph</p><p>Second paragraph</p><p>Third paragraph</p>"#;
        let content = BookReader::process_html_content(test_content, &regex);
        assert_eq!(
            content,
            "First paragraph\n    Second paragraph\n    Third paragraph"
        );
    }
}
