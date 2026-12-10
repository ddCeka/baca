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
2. Clone this repository and enter the directory:
   ```bash
   git clone https://github.com/ddCeka/baca.git
   cd baca
   ```
3. Build and install:
   ```bash
   cargo build --release
   cp target/release/baca $PREFIX/bin/
   ```

## Usage

```bash
baca [OPTIONS] [PATH]
```

- `baca` — Opens the library browser using the configured `books_dir` (`~/doc/books` by default, created automatically on first run).
- `baca book.epub` — Opens a specific `.epub` file directly in reader view.
- `baca ~/downloads` — Scans a specific directory for `.epub` files.
- `baca -d <DIR>` / `--books-dir <DIR>` — Launches with a custom books directory.
- `baca -h` / `--help` — Displays CLI usage information.

## Controls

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

All data files are stored in `~/.config/baca/`:

- `config.json`: Stores `books_dir`, active `theme`, `custom_palette` (Base16 hex values), and typography preferences (`paragraph_spacing`, `margin`, `line_spacing`, `justified`).
- `bookmarks.json`: Stores reading progress (`chapter`, `scroll_offset`, `font_scale`, `last_read`) per book.
- `baca.log`: Application runtime logs.

## License

[MIT License](LICENSE)
