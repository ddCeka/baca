use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, Paragraph, Wrap},
    Frame,
};

use crate::{App, Mode};

pub fn draw(f: &mut Frame, app: &mut App) {
    let colors = app.colors;

    // Paint the entire frame with Base16 base00 background
    let bg_block = Block::default().style(Style::default().bg(colors.bg).fg(colors.fg));
    f.render_widget(bg_block, f.size());

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(0), Constraint::Length(1)])
        .split(f.size());

    let content_area = match app.mode {
        Mode::FileList => {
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
        Mode::Content => Some(chunks[0]),
    };

    if let Some(area) = content_area {
        render_reader(f, app, area);
    }

    render_status_bar(f, app, chunks[1]);
}

fn render_status_bar(f: &mut Frame, app: &App, area: Rect) {
    let colors = app.colors;
    let theme_badge = format!(" [{}] ", app.config.theme.label());

    let help_text = match app.mode {
        Mode::FileList => "↑/↓: Move | Enter: Open | t: Theme | r: Refresh | q: Quit",
        Mode::Content => "↑/↓: Scroll | ←/→: Chap | +/-: Size | t: Theme | b: Books | q: Quit",
    };

    let bar = Line::from(vec![
        Span::styled(
            theme_badge,
            Style::default()
                .bg(colors.selection_bg)
                .fg(colors.accent_cyan)
                .bold(),
        ),
        Span::styled(
            format!(" {}", help_text),
            Style::default().bg(colors.status_bg).fg(colors.fg_dark),
        ),
    ]);

    let status = Paragraph::new(bar).style(Style::default().bg(colors.status_bg));
    f.render_widget(status, area);
}

fn render_reader(f: &mut Frame, app: &mut App, area: Rect) {
    let colors = app.colors;
    let visible_width = area.width.saturating_sub(2);
    let visible_height = area.height.saturating_sub(2) as usize;

    let title = if app.reader.is_loaded() && !app.reader.debug_mode {
        let progress = app.reader.chapter_progress(visible_width, visible_height);
        let scale_label = match app.reader.font_scale.cmp(&0) {
            std::cmp::Ordering::Greater => format!(" | Size +{}", app.reader.font_scale),
            std::cmp::Ordering::Less => format!(" | Size {}", app.reader.font_scale),
            std::cmp::Ordering::Equal => String::new(),
        };
        format!(
            " Part {}/{} | {}%{} ",
            app.reader.current_chapter + 1,
            app.reader.total_chapters,
            progress,
            scale_label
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

    let outer_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(colors.muted))
        .title(Span::styled(
            title,
            Style::default().fg(colors.title).bold(),
        ))
        .style(Style::default().bg(colors.bg).fg(colors.fg));

    let inner_area = outer_block.inner(area);
    f.render_widget(outer_block, area);

    let target_width = app.reader.effective_width(area.width).saturating_sub(2);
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

    let paragraph = Paragraph::new(app.reader.styled_lines.clone())
        .wrap(Wrap { trim: false })
        .scroll((app.reader.scroll_offset.min(u16::MAX as usize) as u16, 0));

    f.render_widget(paragraph, text_area);
}

fn render_book_list(f: &mut Frame, app: &mut App, area: Rect) {
    let colors = app.colors;

    let items: Vec<ListItem> = if app.epub_files.is_empty() {
        vec![ListItem::new(Span::styled(
            format!("No .epub files in {}", app.books_dir.display()),
            Style::default().fg(colors.muted),
        ))]
    } else {
        app.epub_files
            .iter()
            .map(|file| {
                let key = file.to_string_lossy();
                let last_read = app
                    .bookmarks
                    .get_bookmark(&key)
                    .map(|b| b.last_read.format("%Y-%m-%d").to_string())
                    .unwrap_or_else(|| "New".to_string());

                let display_name = file
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();

                let date_color = if last_read == "New" {
                    colors.accent_green
                } else {
                    colors.muted
                };

                ListItem::new(Line::from(vec![
                    Span::styled(display_name, Style::default().fg(colors.fg)),
                    Span::styled(format!(" ({})", last_read), Style::default().fg(date_color)),
                ]))
            })
            .collect()
    };

    let title = format!(" Books ({}) ", app.books_dir.display());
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
