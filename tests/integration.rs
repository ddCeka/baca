use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use ratatui::{Terminal, backend::TestBackend, widgets::ListState};

use baca::{
    App, Mode,
    bookmark::Bookmarks,
    config::{AppConfig, BookSort, scan_epubs},
    reader::BookReader,
    theme::ThemePreset,
    ui,
};

fn temp_test_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("baca_test_{prefix}_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn mock_app(dir: PathBuf) -> App {
    let config = AppConfig {
        books_dir: dir.clone(),
        theme: ThemePreset::Dark,
        custom_palette: None,
        paragraph_spacing: 0,
        margin: 1,
        line_spacing: false,
        justified: false,
        wpm: 200,
        book_sort: BookSort::default(),
    };
    let colors = config.active_colors();
    let sample = dir.join("sample.epub");
    App {
        config,
        colors,
        epub_files: vec![sample.clone()],
        visible_books: vec![sample],
        book_filter: String::new(),
        list_state: ListState::default(),
        reader: BookReader::new(colors),
        mode: Mode::FileList,
        bookmarks: Bookmarks::new(dir.join("bookmarks.json")),
        books_dir: dir,
        status_error: None,
        help_scroll: 0,
    }
}

#[test]
fn test_ui_renders_desktop_and_narrow_viewports_without_panic() {
    let dir = temp_test_dir("ui");
    let mut app = mock_app(dir.clone());

    for (width, height) in [(100, 30), (40, 15)] {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();

        for mode in [
            Mode::FileList,
            Mode::FileFilter,
            Mode::Content,
            Mode::SearchInput,
            Mode::GlobalSearch,
            Mode::Toc,
            Mode::Help,
        ] {
            app.mode = mode;
            terminal.draw(|f| ui::draw(f, &mut app)).unwrap();
        }

        app.mode = Mode::FileList;
        app.status_error = Some("Failed to open 'broken.epub': invalid EPUB".into());
        terminal.draw(|f| ui::draw(f, &mut app)).unwrap();
        let buffer_text = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_text.contains("ERROR"),
            "Expected 'ERROR' in rendered buffer, got:\n{buffer_text}"
        );
        app.status_error = None;
    }

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn test_bookmark_persistence_roundtrip() {
    let dir = temp_test_dir("bookmarks");
    let bm_path = dir.join("bookmarks.json");

    {
        let mut bm = Bookmarks::new(bm_path.clone());
        bm.update_bookmark("/books/test.epub", 4, 20, 120, 2);
        bm.save().unwrap();
    }

    let content = fs::read_to_string(&bm_path).unwrap();
    let loaded: Bookmarks = serde_json::from_str(&content).unwrap();
    let entry = loaded.get_bookmark("/books/test.epub").unwrap();
    assert_eq!(entry.chapter, 4);
    assert_eq!(entry.total_chapters, 20);
    assert_eq!(entry.scroll_offset, 120);
    assert_eq!(entry.font_scale, 2);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn test_scan_epubs_and_invalid_epub_error() {
    let dir = temp_test_dir("scan");
    let valid_ext = dir.join("book_one.epub");
    let upper_ext = dir.join("BOOK_TWO.EPUB");
    let ignored = dir.join("notes.txt");

    fs::write(&valid_ext, b"not a real zip").unwrap();
    fs::write(&upper_ext, b"not a real zip").unwrap();
    fs::write(&ignored, b"plain text").unwrap();

    let found = scan_epubs(&dir);
    assert_eq!(found.len(), 2);

    let mut app = mock_app(dir.clone());
    let prefs = app.layout_prefs();
    let res = app
        .reader
        .load_epub(&valid_ext, &mut app.bookmarks, app.colors, prefs);
    assert!(res.is_err());

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn test_book_list_filtering_and_sorting() {
    let dir = temp_test_dir("filter_sort");
    let alpha = dir.join("Alpha.epub");
    let beta = dir.join("Beta.epub");
    let dune = dir.join("Dune.epub");

    let mut app = mock_app(dir.clone());
    app.epub_files = vec![alpha.clone(), beta.clone(), dune.clone()];
    app.bookmarks
        .update_bookmark(&beta.to_string_lossy(), 1, 10, 0, 0);

    app.rebuild_visible_books(None);
    assert_eq!(
        app.visible_books,
        vec![beta.clone(), alpha.clone(), dune.clone()]
    );

    app.cycle_book_sort();
    assert_eq!(app.config.book_sort, BookSort::NameAsc);
    assert_eq!(
        app.visible_books,
        vec![alpha.clone(), beta.clone(), dune.clone()]
    );

    app.cycle_book_sort();
    assert_eq!(app.config.book_sort, BookSort::NameDesc);
    assert_eq!(
        app.visible_books,
        vec![dune.clone(), beta.clone(), alpha.clone()]
    );

    app.set_book_filter("du".to_string());
    assert_eq!(app.visible_books, vec![dune]);

    app.clear_book_filter();
    assert_eq!(app.visible_books.len(), 3);

    let _ = fs::remove_dir_all(dir);
}
