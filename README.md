# Baca

A terminal user interface (TUI) EPUB reader written in Rust, tailored for Termux.

## Features

- **Library Browser**: Automatically scans your books directory (`~/doc/books` by default) and tracks last-read dates.
- **Direct File Opening**: Open any `.epub` file or directory directly from the command line.
- **Persistent Bookmarks**: Automatically saves your chapter, scroll position, and font scale per book.
- **Typography & Layout Controls**: Adjust text width/scale, margins, line spacing, paragraph spacing, and full text justification on the fly.
- **In-Chapter & Global Search**: Search within the active chapter (`/`) or across all chapters (`?`) with live match snippets, chapter numbers, match counters, and case-sensitivity toggling.
- **Base16 Themes**: Built-in **Dark**, **Light**, and **AMOLED** (true black for OLED screens) presets, plus support for custom Base16 palettes.
- **Debug Mode**: Inspect raw chapter XHTML/content directly inside the reader.

## Installation (Termux)

1. Install Rust in Termux:
   ```bash
   pkg update && pkg install rust
   ```
2. *(Optional)* Grant storage access if your EPUBs are stored in Android's `Download` folder:
   ```bash
   termux-setup-storage
   ```
3. Clone this repository and install:
   ```bash
   git clone https://github.com/ddCeka/baca.git
   cd baca
   cargo install --path .
   ```
   *(Alternatively, run `cargo build --release` and copy `target/release/baca` to `$PREFIX/bin/`.)*

## Usage

```bash
baca [OPTIONS] [PATH]
```

- `baca`: Opens the library browser using the configured `books_dir` (`~/doc/books` by default, created automatically on first run).
- `baca book.epub`: Opens a specific `.epub` file directly in reader view.
- `baca ~/downloads`: Scans a specific directory for `.epub` files.
- `baca -d <DIR>` / `--books-dir <DIR>`: Launches with a custom books directory.
- `baca -h` / `--help`: Displays CLI usage information.

## Controls

Mouse wheel and Termux touch-drag scrolling are supported across the Library, Reader, and Global Search views.

### Global

| Key | Action |
| :--- | :--- |
| `t` | Cycle theme (`Dark` → `Light` → `AMOLED` → `Custom`) |
| `Tab` / `b` | Toggle between Library and Reader views |
| `q` | Quit application |

### Library View

| Key | Action |
| :--- | :--- |
| `j` / `Down` | Move selection down |
| `k` / `Up` | Move selection up |
| `Enter` | Open selected book |
| `r` | Refresh book list |

### Reader View

| Key | Action |
| :--- | :--- |
| `j` / `Down` | Scroll down (accelerates when held) |
| `k` / `Up` | Scroll up (accelerates when held) |
| `Space` / `PageDown` | Scroll down 10 lines |
| `PageUp` | Scroll up 10 lines |
| `h` / `Left` | Previous chapter |
| `l` / `Right` | Next chapter |
| `+` / `=` | Increase text scale (narrows column & enlarges emphasis) |
| `-` / `_` | Decrease text scale |
| `0` | Reset text scale |
| `a` | Toggle text justification |
| `p` | Cycle paragraph spacing (`0`–`3` blank lines) |
| `s` | Toggle double line spacing |
| `[` / `]` | Decrease / increase horizontal margin (`0`–`20`) |
| `/` | Start in-chapter search |
| `?` | Open global search across all chapters |
| `n` / `N` | Jump to next / previous search match |
| `c` | Toggle search case sensitivity |
| `Esc` | Clear active search (or return to Library view) |
| `d` | Toggle raw HTML debug view |

### Search Input Mode (`/`)

| Key | Action |
| :--- | :--- |
| `Enter` | Confirm search and save position |
| `Ctrl+C` / `Alt+C` | Toggle case sensitivity |
| `Esc` | Cancel search and clear highlights |

### Global Search Modal (`?`)

| Key | Action |
| :--- | :--- |
| `Up` / `Down` (`Ctrl+P` / `Ctrl+N`) | Select previous / next match across chapters |
| `Enter` | Jump to selected chapter and match |
| `Ctrl+C` / `Alt+C` | Toggle case sensitivity |
| `Esc` | Close global search modal |

## Configuration & Data

All data files are stored in `~/.config/baca/` (corrupted JSON files are automatically backed up to `.json.bak`):

- `config.json`: Stores `books_dir`, active `theme` (`dark`, `light`, `amoled`, `custom`), `custom_palette` (Base16 hex values), and layout preferences.
- `bookmarks.json`: Stores reading progress (`chapter`, `scroll_offset`, `font_scale`, `last_read`) per book, flushed automatically after scrolling stops or on exit.
- `baca.log`: Application runtime logs.

Example `config.json` pointing to Android's shared Downloads folder:

```json
{
  "books_dir": "~/storage/downloads",
  "theme": "amoled",
  "paragraph_spacing": 1,
  "margin": 2,
  "line_spacing": false,
  "justified": true
}
```

## Development

### Project Structure

- `src/main.rs`: Terminal setup, file logger, and the main input/render event loop.
- `src/lib.rs`: Core `App` state, `Mode` transitions, and library refresh logic.
- `src/reader.rs`: EPUB loading, background chapter indexing, word wrapping, search, and scroll caching.
- `src/html.rs`: Lightweight XHTML-to-text parser with inline bold/italic sentinel markers and entity decoding.
- `src/ui.rs`: Ratatui layout and widget rendering (adaptive to narrow mobile viewports).
- `src/config.rs`: CLI argument parsing, `AppConfig` persistence, and EPUB directory scanning.
- `src/bookmark.rs`: Debounced JSON bookmark persistence with `Drop` safety flush.
- `src/theme.rs`: Base16 color palettes and theme presets.

### Testing & API Docs

- **Run unit & integration tests:**
  ```bash
  cargo test
  ```
- **Run HTML parser performance benchmark:**
  ```bash
  cargo test --release --test perf -- --ignored --nocapture
  ```
- **Generate and view crate API documentation:**
  ```bash
  cargo doc --no-deps --open
  ```

## License

[MIT License](LICENSE)
