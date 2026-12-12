use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap},
};

use crate::{App, Mode, reader::BookReader};

pub fn draw(f: &mut Frame, app: &mut App) {
    let colors = app.colors;
    let area = f.area();

    let bg_block = Block::default().style(Style::default().bg(colors.bg).fg(colors.fg));
    f.render_widget(bg_block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(0), Constraint::Length(1)])
        .split(area);

    let content_area = match app.mode {
        Mode::FileList | Mode::FileFilter => {
            if chunks[0].width >= 80 {
                let cols = Layout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Percentage(35), Constraint::Percentage(65)])
                    .split(chunks[0]);
                render_book_list(f, app, cols[0]);
                Some(cols[1])
            } else {
                render_book_list(f, app, chunks[0]);
                None
            }
        }
        Mode::Content | Mode::SearchInput | Mode::GlobalSearch | Mode::Toc | Mode::Help => {
            Some(chunks[0])
        }
    };

    if let Some(area) = content_area {
        render_reader(f, app, area);
    }

    if app.mode == Mode::GlobalSearch {
        render_global_search_modal(f, app, chunks[0]);
    }

    if app.mode == Mode::Toc {
        render_toc_modal(f, app, chunks[0]);
    }

    if app.mode == Mode::Help {
        render_help_modal(f, app, chunks[0]);
    }

    render_status_bar(f, app, chunks[1]);
}

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vertical[1])[1]
}

fn render_global_search_modal(f: &mut Frame, app: &mut App, area: Rect) {
    let colors = app.colors;
    let percent_x = if area.width < 70 { 94 } else { 78 };
    let percent_y = if area.height < 20 { 85 } else { 72 };
    let popup_area = centered_rect(percent_x, percent_y, area);

    f.render_widget(Clear, popup_area);

    let total_hits = app.reader.global_search_matches.len();
    let indexing_suffix = if app.reader.is_indexing() {
        " [Indexing…]"
    } else {
        ""
    };
    let title = if app.reader.global_search_query.chars().count() < 2 {
        format!(" Global Search (All Chapters){indexing_suffix} ")
    } else if total_hits == 0 {
        format!(" Global Search (0 matches){indexing_suffix} ")
    } else {
        let cur = app
            .reader
            .global_search_state
            .selected()
            .map_or(0, |i| i + 1);
        format!(" Global Search ({cur}/{total_hits}){indexing_suffix} ")
    };

    let outer_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(colors.accent_cyan))
        .title(Span::styled(
            title,
            Style::default().fg(colors.title).bold(),
        ))
        .style(Style::default().bg(colors.bg).fg(colors.fg));

    let inner = outer_block.inner(popup_area);
    f.render_widget(outer_block, popup_area);

    let modal_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(0)])
        .split(inner);

    let case_badge = if app.reader.search_case_sensitive {
        "[Aa]"
    } else {
        "[aa]"
    };

    let input_line = Line::from(vec![
        Span::styled(
            " ? ",
            Style::default().bg(colors.search_bg).fg(colors.bg).bold(),
        ),
        Span::styled(
            format!(" {case_badge} "),
            Style::default()
                .bg(colors.selection_bg)
                .fg(colors.accent_cyan)
                .bold(),
        ),
        Span::styled(
            format!(" {}█", app.reader.global_search_query),
            Style::default().fg(colors.fg_bright),
        ),
    ]);

    let input_box = Paragraph::new(input_line).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(colors.muted))
            .style(Style::default().bg(colors.status_bg)),
    );
    f.render_widget(input_box, modal_chunks[0]);

    let results_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(colors.muted))
        .style(Style::default().bg(colors.bg));
    let visible_rows = results_block.inner(modal_chunks[1]).height as usize;

    let mut view_state = ListState::default();
    let items: Vec<ListItem> = if app.reader.global_search_query.chars().count() < 2 {
        let hint = if app.reader.is_indexing() {
            "Indexing book chapters in background... Type 2+ characters to search."
        } else {
            "Type at least 2 characters to search across all chapters..."
        };
        vec![ListItem::new(Span::styled(
            hint,
            Style::default().fg(colors.muted),
        ))]
    } else if total_hits == 0 {
        let empty_msg = if app.reader.is_indexing() {
            "Still indexing chapters..."
        } else {
            "No matches found in any chapter."
        };
        vec![ListItem::new(Span::styled(
            empty_msg,
            Style::default().fg(colors.muted),
        ))]
    } else {
        let selected = app
            .reader
            .global_search_state
            .selected()
            .unwrap_or(0)
            .min(total_hits - 1);
        let window_size = visible_rows.max(1);
        let half = window_size / 2;
        let start = selected
            .saturating_sub(half)
            .min(total_hits.saturating_sub(window_size));
        let end = (start + window_size).min(total_hits);
        view_state.select(Some(selected - start));

        app.reader.global_search_matches[start..end]
            .iter()
            .map(|m| {
                let chap_label = format!("Part {} │ ", m.chapter + 1);
                ListItem::new(Line::from(vec![
                    Span::styled(chap_label, Style::default().fg(colors.accent_green).bold()),
                    Span::styled(m.prefix.as_str(), Style::default().fg(colors.fg_dark)),
                    Span::styled(
                        m.matched_text.as_str(),
                        Style::default().bg(colors.search_bg).fg(colors.bg).bold(),
                    ),
                    Span::styled(m.suffix.as_str(), Style::default().fg(colors.fg_dark)),
                ]))
            })
            .collect()
    };

    let results_list = List::new(items).block(results_block).highlight_style(
        Style::default()
            .bg(colors.selection_bg)
            .fg(colors.fg_bright)
            .bold(),
    );

    f.render_stateful_widget(results_list, modal_chunks[1], &mut view_state);
}

fn render_toc_modal(f: &mut Frame, app: &mut App, area: Rect) {
    let colors = app.colors;
    let percent_x = if area.width < 70 { 92 } else { 72 };
    let percent_y = if area.height < 20 { 85 } else { 75 };
    let popup_area = centered_rect(percent_x, percent_y, area);

    f.render_widget(Clear, popup_area);

    let total = app.reader.toc_items.len();
    let cur = app.reader.toc_state.selected().map_or(0, |i| i + 1);
    let title = format!(" Table of Contents ({cur}/{total}) ");

    let outer_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(colors.accent_cyan))
        .title(Span::styled(
            title,
            Style::default().fg(colors.title).bold(),
        ))
        .style(Style::default().bg(colors.bg).fg(colors.fg));

    let visible_rows = outer_block.inner(popup_area).height as usize;

    let mut view_state = ListState::default();
    let items: Vec<ListItem> = if total == 0 {
        vec![ListItem::new(Span::styled(
            "No chapters available.",
            Style::default().fg(colors.muted),
        ))]
    } else {
        let selected = app.reader.toc_state.selected().unwrap_or(0).min(total - 1);
        let window_size = visible_rows.max(1);
        let half = window_size / 2;
        let start = selected
            .saturating_sub(half)
            .min(total.saturating_sub(window_size));
        let end = (start + window_size).min(total);
        view_state.select(Some(selected - start));

        app.reader.toc_items[start..end]
            .iter()
            .map(|item| {
                let is_current = item.chapter == app.reader.current_chapter;
                let indent = "  ".repeat(item.depth.min(4));
                let marker = if is_current { "▸ " } else { "  " };
                let label_style = if is_current {
                    Style::default().fg(colors.accent_green).bold()
                } else {
                    Style::default().fg(colors.fg)
                };

                let words = app
                    .reader
                    .chapter_word_counts
                    .get(item.chapter)
                    .copied()
                    .unwrap_or(0);
                let meta = if words > 0 {
                    format!(
                        "  (Part {} • ~{})",
                        item.chapter + 1,
                        BookReader::format_reading_time(words, app.config.wpm)
                    )
                } else {
                    format!("  (Part {})", item.chapter + 1)
                };

                ListItem::new(Line::from(vec![
                    Span::styled(marker, Style::default().fg(colors.accent_green).bold()),
                    Span::styled(indent, Style::default()),
                    Span::styled(item.label.as_str(), label_style),
                    Span::styled(meta, Style::default().fg(colors.muted)),
                ]))
            })
            .collect()
    };

    let list = List::new(items).block(outer_block).highlight_style(
        Style::default()
            .bg(colors.selection_bg)
            .fg(colors.fg_bright)
            .bold(),
    );

    f.render_stateful_widget(list, popup_area, &mut view_state);
}

fn render_status_bar(f: &mut Frame, app: &App, area: Rect) {
    let colors = app.colors;

    if app.mode == Mode::FileFilter {
        let count_info = format!(" ({}/{})", app.visible_books.len(), app.epub_files.len());
        let bar = Line::from(vec![
            Span::styled(
                " / FILTER ",
                Style::default().bg(colors.search_bg).fg(colors.bg).bold(),
            ),
            Span::styled(
                format!(" {}█", app.book_filter),
                Style::default().bg(colors.status_bg).fg(colors.fg_bright),
            ),
            Span::styled(
                count_info,
                Style::default().bg(colors.status_bg).fg(colors.search_bg),
            ),
            Span::styled(
                "  [Enter: Keep | Esc: Clear]",
                Style::default().bg(colors.status_bg).fg(colors.muted),
            ),
        ]);
        let status = Paragraph::new(bar).style(Style::default().bg(colors.status_bg));
        f.render_widget(status, area);
        return;
    }

    if app.mode == Mode::GlobalSearch {
        let bar = Line::from(vec![
            Span::styled(
                " ? GLOBAL ",
                Style::default().bg(colors.accent_cyan).fg(colors.bg).bold(),
            ),
            Span::styled(
                "  [↑/↓: Select | Enter: Jump | Ctrl+C/Alt+C: Case | Esc: Close]",
                Style::default().bg(colors.status_bg).fg(colors.muted),
            ),
        ]);
        let status = Paragraph::new(bar).style(Style::default().bg(colors.status_bg));
        f.render_widget(status, area);
        return;
    }

    if app.mode == Mode::SearchInput {
        let case_badge = if app.reader.search_case_sensitive {
            " [Aa] "
        } else {
            " [aa] "
        };
        let match_info = if app.reader.search_query.is_empty() {
            String::new()
        } else if app.reader.search_matches.is_empty() {
            " (0 matches)".to_string()
        } else {
            let cur = app.reader.current_match_idx.map_or(0, |i| i + 1);
            format!(" ({}/{})", cur, app.reader.search_matches.len())
        };

        let bar = Line::from(vec![
            Span::styled(
                " / ",
                Style::default().bg(colors.search_bg).fg(colors.bg).bold(),
            ),
            Span::styled(
                case_badge,
                Style::default()
                    .bg(colors.selection_bg)
                    .fg(colors.accent_cyan)
                    .bold(),
            ),
            Span::styled(
                format!(" {}█", app.reader.search_query),
                Style::default().bg(colors.status_bg).fg(colors.fg_bright),
            ),
            Span::styled(
                match_info,
                Style::default().bg(colors.status_bg).fg(colors.search_bg),
            ),
            Span::styled(
                "  [Enter: Jump | Ctrl+C/Alt+C: Case | Esc: Cancel]",
                Style::default().bg(colors.status_bg).fg(colors.muted),
            ),
        ]);
        let status = Paragraph::new(bar).style(Style::default().bg(colors.status_bg));
        f.render_widget(status, area);
        return;
    }

    if app.mode == Mode::Toc {
        let bar = Line::from(vec![
            Span::styled(
                " TOC ",
                Style::default().bg(colors.accent_cyan).fg(colors.bg).bold(),
            ),
            Span::styled(
                "  [j/k or ↑/↓: Select | Enter: Jump | Esc/T: Close]",
                Style::default().bg(colors.status_bg).fg(colors.muted),
            ),
        ]);
        let status = Paragraph::new(bar).style(Style::default().bg(colors.status_bg));
        f.render_widget(status, area);
        return;
    }

    if app.mode == Mode::Help {
        let bar = Line::from(vec![
            Span::styled(
                " HELP ",
                Style::default().bg(colors.accent_cyan).fg(colors.bg).bold(),
            ),
            Span::styled(
                "  [j/k or ↑/↓: Scroll | Esc/H/F1: Close]",
                Style::default().bg(colors.status_bg).fg(colors.muted),
            ),
        ]);
        let status = Paragraph::new(bar).style(Style::default().bg(colors.status_bg));
        f.render_widget(status, area);
        return;
    }

    if let Some(ref err) = app.status_error {
        let bar = Line::from(vec![
            Span::styled(
                " ERROR ",
                Style::default().bg(colors.error).fg(colors.bg).bold(),
            ),
            Span::styled(
                format!(" {err}"),
                Style::default().bg(colors.status_bg).fg(colors.error),
            ),
        ]);
        let status = Paragraph::new(bar).style(Style::default().bg(colors.status_bg));
        f.render_widget(status, area);
        return;
    }

    let theme_badge = format!(" [{}] ", app.config.theme.label());

    let search_badge = if matches!(app.mode, Mode::FileList | Mode::FileFilter) {
        if app.book_filter.is_empty() {
            String::new()
        } else {
            format!(
                " [/{}: {}/{}] ",
                app.book_filter,
                app.visible_books.len(),
                app.epub_files.len()
            )
        }
    } else if app.reader.search_query.is_empty() {
        String::new()
    } else if app.reader.search_matches.is_empty() {
        format!(" [/{}: 0] ", app.reader.search_query)
    } else {
        let cur = app.reader.current_match_idx.map_or(0, |i| i + 1);
        format!(
            " [/{}: {}/{}] ",
            app.reader.search_query,
            cur,
            app.reader.search_matches.len()
        )
    };

    let narrow = area.width < 65;
    let help_text = match app.mode {
        Mode::FileList => {
            if !app.book_filter.is_empty() {
                if narrow {
                    "/:Flt Esc:Clr o:Sort Enter:Open"
                } else {
                    "/: Filter | Esc: Clear | o: Sort | Enter: Open | t: Theme | q: Quit"
                }
            } else if narrow {
                "/:Flt o:Sort Enter:Open t:Theme q:Quit"
            } else {
                "/: Filter | o: Sort | Enter: Open | t: Theme | r: Refresh | q: Quit"
            }
        }
        Mode::Content => {
            if !app.reader.search_query.is_empty() {
                if narrow {
                    "n/N:Hit /:Find ?:All Esc:Clr b:List"
                } else {
                    "n/N: Next/Prev | /: Search | ?: All | c: Case | Esc: Clear | b: Books"
                }
            } else if narrow {
                "/:Find ?:All T:TOC ↑↓:Scrl ←→:Ch b:List"
            } else {
                "/: Search | ?: All | T: TOC | ↑/↓: Scroll | ←/→: Chap | w/W: WPM | b: Books"
            }
        }
        Mode::Toc => "T: TOC",
        Mode::FileFilter | Mode::SearchInput | Mode::GlobalSearch | Mode::Help => "",
    };

    let mut spans = vec![Span::styled(
        theme_badge,
        Style::default()
            .bg(colors.selection_bg)
            .fg(colors.accent_cyan)
            .bold(),
    )];

    if !search_badge.is_empty() {
        spans.push(Span::styled(
            search_badge,
            Style::default().bg(colors.search_bg).fg(colors.bg).bold(),
        ));
    }

    spans.push(Span::styled(
        format!(" {help_text}"),
        Style::default().bg(colors.status_bg).fg(colors.fg_dark),
    ));

    let status = Paragraph::new(Line::from(spans)).style(Style::default().bg(colors.status_bg));
    f.render_widget(status, area);
}

fn render_reader(f: &mut Frame, app: &mut App, area: Rect) {
    let colors = app.colors;
    let prefs = app.layout_prefs();

    let outer_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(colors.muted))
        .style(Style::default().bg(colors.bg).fg(colors.fg));

    let inner_area = outer_block.inner(area);
    let target_width = app
        .reader
        .effective_text_width(inner_area.width, prefs.margin);
    let visible_height = inner_area.height as usize;

    let title = if app.reader.is_loaded() && !app.reader.debug_mode {
        let progress = app
            .reader
            .chapter_progress(target_width, visible_height, prefs);

        let (chap_words, book_words) = app.reader.remaining_words();
        let time_info = if book_words > chap_words {
            format!(
                " | ~{} left ({} book)",
                BookReader::format_reading_time(chap_words, app.config.wpm),
                BookReader::format_reading_time(book_words, app.config.wpm)
            )
        } else if chap_words > 0 {
            format!(
                " | ~{} left",
                BookReader::format_reading_time(chap_words, app.config.wpm)
            )
        } else {
            String::new()
        };

        let mut badges = Vec::new();
        if app.reader.font_scale != 0 {
            badges.push(format!("Sz:{:+}", app.reader.font_scale));
        }
        if prefs.justified {
            badges.push("Justify".to_string());
        }
        if prefs.paragraph_spacing > 0 {
            badges.push(format!("P:+{}", prefs.paragraph_spacing));
        }
        if prefs.line_spacing {
            badges.push("2xLine".to_string());
        }
        if prefs.margin > 0 {
            badges.push(format!("M:{}", prefs.margin));
        }

        let badge_str = if badges.is_empty() {
            String::new()
        } else {
            format!(" | {}", badges.join(" "))
        };

        format!(
            " Part {}/{} | {}%{}{} ",
            app.reader.current_chapter + 1,
            app.reader.total_chapters,
            progress,
            time_info,
            badge_str
        )
    } else if app.reader.debug_mode && app.reader.is_loaded() {
        format!(
            " Part {}/{} [DEBUG] ",
            app.reader.current_chapter + 1,
            app.reader.total_chapters
        )
    } else {
        " Reader ".to_string()
    };

    let outer_block = outer_block.title(Span::styled(
        title,
        Style::default().fg(colors.title).bold(),
    ));
    f.render_widget(outer_block, area);

    let text_area = if target_width < inner_area.width {
        let side_pad = (inner_area.width - target_width) / 2;
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(side_pad),
                Constraint::Length(target_width),
                Constraint::Min(0),
            ])
            .split(inner_area)[1]
    } else {
        inner_area
    };

    let scroll_offset = app.reader.scroll_offset;
    let debug_mode = app.reader.debug_mode;
    let all_lines = app.reader.render_lines(text_area.width, prefs);

    let paragraph = if debug_mode {
        let window_start = scroll_offset.saturating_sub(visible_height * 2);
        let window_len = visible_height * 5 + 32;
        let sliced_lines: Vec<Line<'_>> = all_lines
            .iter()
            .skip(window_start)
            .take(window_len)
            .map(|line| {
                let spans: Vec<Span<'_>> = line
                    .spans
                    .iter()
                    .map(|s| Span::styled(s.content.as_ref(), s.style))
                    .collect();
                Line::from(spans)
            })
            .collect();
        let relative_scroll = scroll_offset
            .saturating_sub(window_start)
            .min(u16::MAX as usize) as u16;
        Paragraph::new(sliced_lines)
            .wrap(Wrap { trim: false })
            .scroll((relative_scroll, 0))
    } else {
        let visible_lines: Vec<Line<'_>> = all_lines
            .iter()
            .skip(scroll_offset)
            .take(visible_height)
            .map(|line| {
                let spans: Vec<Span<'_>> = line
                    .spans
                    .iter()
                    .map(|s| Span::styled(s.content.as_ref(), s.style))
                    .collect();
                Line::from(spans)
            })
            .collect();
        Paragraph::new(visible_lines)
    };

    f.render_widget(paragraph, text_area);
}

fn render_book_list(f: &mut Frame, app: &mut App, area: Rect) {
    let colors = app.colors;

    let items: Vec<ListItem> = if app.epub_files.is_empty() {
        vec![ListItem::new(Span::styled(
            format!("No .epub files in {}", app.books_dir.display()),
            Style::default().fg(colors.muted),
        ))]
    } else if app.visible_books.is_empty() {
        vec![ListItem::new(Span::styled(
            format!("No books match '{}'", app.book_filter),
            Style::default().fg(colors.muted),
        ))]
    } else {
        app.visible_books
            .iter()
            .map(|file| {
                let display_name = file
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();

                let key = file.to_string_lossy();
                let (meta_text, meta_color) = match app.bookmarks.get_bookmark(&key) {
                    None => (" (New)".to_string(), colors.accent_green),
                    Some(b) => {
                        let date = b.last_read.strftime("%Y-%m-%d");
                        let label = if b.total_chapters > 0 {
                            let pct = ((b.chapter + 1) * 100) / b.total_chapters.max(1);
                            format!(
                                " (Ch {}/{} • {}% • {date})",
                                b.chapter + 1,
                                b.total_chapters,
                                pct
                            )
                        } else {
                            format!(" (Ch {} • {date})", b.chapter + 1)
                        };
                        (label, colors.muted)
                    }
                };

                ListItem::new(Line::from(vec![
                    Span::styled(display_name, Style::default().fg(colors.fg)),
                    Span::styled(meta_text, Style::default().fg(meta_color)),
                ]))
            })
            .collect()
    };

    let sort_label = app.config.book_sort.label();
    let title = if app.book_filter.is_empty() {
        format!(" Books [{}] ({}) ", sort_label, app.books_dir.display())
    } else {
        format!(
            " Books [{}] [/{}: {}/{}] ",
            sort_label,
            app.book_filter,
            app.visible_books.len(),
            app.epub_files.len()
        )
    };

    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(colors.muted))
                .title(Span::styled(
                    title,
                    Style::default().fg(colors.title).bold(),
                ))
                .style(Style::default().bg(colors.bg)),
        )
        .highlight_style(
            Style::default()
                .bg(colors.selection_bg)
                .fg(colors.fg_bright)
                .bold(),
        );

    f.render_stateful_widget(list, area, &mut app.list_state);
}

fn render_help_modal(f: &mut Frame, app: &mut App, area: Rect) {
    let colors = app.colors;
    let percent_x = if area.width < 70 { 94 } else { 70 };
    let percent_y = if area.height < 20 { 88 } else { 78 };
    let popup_area = centered_rect(percent_x, percent_y, area);

    f.render_widget(Clear, popup_area);

    let sections: &[(&str, &[(&str, &str)])] = &[
        (
            "Navigation & Taps",
            &[
                ("Left 25% Tap / Space", "Page up / Page down"),
                ("Right 25% Tap / PgDn", "Page down (auto-next chapter)"),
                ("Center 50% Tap / T", "Open Table of Contents"),
                ("j/k or ↑/↓", "Scroll line by line"),
                ("h/l or ←/→", "Previous / Next chapter"),
                ("b / Tab / Esc", "Back to book list"),
            ],
        ),
        (
            "Search",
            &[
                ("/", "Search in current chapter"),
                ("n / N", "Next / Previous match"),
                ("?", "Global search across all chapters"),
                ("c", "Toggle case sensitivity"),
            ],
        ),
        (
            "Typography & Speed",
            &[
                ("+ / - / 0", "Increase / Decrease / Reset text width"),
                ("a / s / p", "Toggle justify / 2x line / para spacing"),
                ("[ / ]", "Decrease / Increase side margin"),
                ("w / W", "Increase / Decrease WPM (+/- 25)"),
                ("t", "Cycle color theme"),
            ],
        ),
        (
            "Book List",
            &[
                ("/", "Filter books by title"),
                ("o", "Cycle sort (Recent / A-Z / Z-A)"),
                ("r", "Rescan books folder"),
                ("q", "Quit baca"),
            ],
        ),
    ];

    let mut lines = Vec::new();
    for (header, bindings) in sections {
        lines.push(Line::from(Span::styled(
            format!(" {header}"),
            Style::default().fg(colors.accent_cyan).bold(),
        )));
        for (key, desc) in *bindings {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("   {key:<22}"),
                    Style::default().fg(colors.accent_green).bold(),
                ),
                Span::styled(*desc, Style::default().fg(colors.fg)),
            ]));
        }
        lines.push(Line::from(""));
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(colors.accent_cyan))
        .title(Span::styled(
            " Keybindings & Touch Zones ",
            Style::default().fg(colors.title).bold(),
        ))
        .style(Style::default().bg(colors.bg).fg(colors.fg));

    let inner_height = block.inner(popup_area).height as usize;
    let max_scroll = lines.len().saturating_sub(inner_height);
    app.help_scroll = app.help_scroll.min(max_scroll);

    let paragraph = Paragraph::new(lines)
        .block(block)
        .scroll((app.help_scroll.min(u16::MAX as usize) as u16, 0));

    f.render_widget(paragraph, popup_area);
}
