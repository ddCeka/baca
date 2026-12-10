use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, Paragraph, Wrap},
    Frame,
};

use crate::{App, Mode};

pub fn draw(f: &mut Frame, app: &mut App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(0), Constraint::Length(2)])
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

    let help_text = match app.mode {
        Mode::FileList => "↑/↓ j/k: Move | Enter: Open | r: Refresh | q: Quit",
        Mode::Content => "↑/↓: Scroll | ←/→: Chap | +/-: Size | 0: Reset | b: Books | q: Quit",
    };
    let help = Paragraph::new(help_text).style(Style::default().fg(Color::DarkGray));
    f.render_widget(help, chunks[1]);
}

fn render_reader(f: &mut Frame, app: &mut App, area: Rect) {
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
            "Part {}/{} | {}%{}",
            app.reader.current_chapter + 1,
            app.reader.total_chapters,
            progress,
            scale_label
        )
    } else if app.reader.debug_mode && app.reader.is_loaded() {
        format!(
            "Part {}/{} [DEBUG]",
            app.reader.current_chapter + 1,
            app.reader.total_chapters
        )
    } else {
        "Reader".to_string()
    };

    let outer_block = Block::default().borders(Borders::ALL).title(title);
    let inner_area = outer_block.inner(area);
    f.render_widget(outer_block, area);

    // Center the reading column inside inner_area based on font_scale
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
    let items: Vec<ListItem> = if app.epub_files.is_empty() {
        vec![ListItem::new(format!(
            "No .epub files in {}",
            app.books_dir.display()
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

                ListItem::new(Line::from(vec![
                    Span::raw(display_name),
                    Span::styled(
                        format!(" ({})", last_read),
                        Style::default().fg(Color::DarkGray),
                    ),
                ]))
            })
            .collect()
    };

    let title = format!("Books ({})", app.books_dir.display());
    let list = List::new(items)
        .block(Block::default().borders(Borders::ALL).title(title))
        .highlight_style(Style::default().bg(Color::White).fg(Color::Black));

    f.render_stateful_widget(list, area, &mut app.list_state);
}
