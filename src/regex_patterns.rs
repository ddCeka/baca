use anyhow::{Context, Result};
use regex::Regex;

pub struct RegexPatterns {
    pub p_tag: Regex,
    pub h_open: Regex,
    pub h_close: Regex,
    pub remaining_tags: Regex,
    pub multi_space: Regex,
    pub multi_newline: Regex,
    pub leading_space: Regex,
    pub line_leading_space: Regex,
    pub empty_lines: Regex,
    pub css_rule: Regex,
}

impl RegexPatterns {
    pub fn new() -> Result<Self> {
        Ok(Self {
            p_tag: Regex::new(r"<p[^>]*>").context("Failed to compile p_tag regex")?,
            h_open: Regex::new(r"<h[1-6][^>]*>").context("Failed to compile h_open regex")?,
            h_close: Regex::new(r"</h[1-6]>").context("Failed to compile h_close regex")?,
            remaining_tags: Regex::new(r"<[^>]*>")
                .context("Failed to compile remaining_tags regex")?,
            multi_space: Regex::new(r" +").context("Failed to compile multi_space regex")?,
            multi_newline: Regex::new(r"\n{3,}")
                .context("Failed to compile multi_newline regex")?,
            leading_space: Regex::new(r"^ +").context("Failed to compile leading_space regex")?,
            line_leading_space: Regex::new(r"\n +")
                .context("Failed to compile line_leading_space regex")?,
            empty_lines: Regex::new(r"\n\s*\n\s*\n+")
                .context("Failed to compile empty_lines regex")?,
            css_rule: Regex::new(r"[a-zA-Z0-9#\.@]+\s*\{[^}]*\}")
                .context("Failed to compile css_rule regex")?,
        })
    }
}
