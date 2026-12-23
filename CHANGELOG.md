# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.3] - 2026-12-23

### Fixed

- **`gpui-markdown-editor`**:
  - Propagate unhandled `Find` actions (`cx.propagate()`) when no `on_find` callback is registered so host applications can still handle `Cmd/Ctrl+F` globally.
  - Clear active IME `marked_range` (`unmark_text`) when selecting a search match to avoid stale composition ranges.

## [0.1.2] - 2026-12-23

### Added

- **`gpui-markdown-editor`**:
  - `actions::{Find, FindNext, FindPrevious}` actions and cross-platform default keybindings in `bind_default_keybindings` (`Cmd/Ctrl+F`, `Cmd/Ctrl+G`, `Cmd/Ctrl+Shift+G`, `F3`, `Shift+F3`) scoped to `KEY_CONTEXT`.
  - `MarkdownEditor::on_find(|window, cx| ...)` callback hook so host applications can open or focus a custom search bar and drive the existing `set_search_query` / `next_search_match` / `prev_search_match` / `clear_search` APIs.
  - Built-in `FindNext` / `FindPrevious` action handlers wired directly to `next_search_match` / `prev_search_match`.

### Fixed

- **`gpui-markdown-editor`**:
  - Prevented integer underflow in `refresh_search_matches` when document edits remove the last remaining search match.

## [0.1.1] - 2026-12-23

### Added

- **`gpui-markdown-core`**:
  - `EditorState::find_matches(query, case_sensitive)` for UTF-8 safe case-sensitive and case-insensitive document search.
- **`gpui-markdown-editor`**:
  - Runtime option mutation: `set_read_only`, `set_options`, and `set_text_preserving_scroll`.
  - Empty-document placeholder support (`with_placeholder`, `placeholder`, `set_placeholder`).
  - Document search API (`set_search_query`, `clear_search`, `search_query`, `search_matches`, `active_search_match`, `next_search_match`, `prev_search_match`) with canvas highlight tokens (`MarkdownTheme::search_match_bg`, `MarkdownTheme::search_active_match_bg`).

## [0.1.0] - 2026-12-23

### Added

- **`gpui-markdown-core`**:
  - Rope-backed UTF-8/UTF-16 text buffer (`TextBuffer`) with grapheme/word navigation and undo/redo history.
  - CommonMark + GFM line parser supporting headings (`H1`–`H6`), bold, italic, strikethrough, inline code, links, ordered/unordered lists, interactive task lists, blockquotes, horizontal rules, fenced code blocks, and GFM tables.
  - Bidirectional Live Preview projection (`ProjectedLine`) with cursor/selection/IME reveal and sticky preceding inline reveals.
  - Incremental single-line parsing (`apply_single_line_edit`) and zero-allocation fast paths for plain paragraphs and code block bodies.
- **`gpui-markdown-editor`**:
  - Single-canvas Live Preview `MarkdownEditor` entity, custom `MarkdownEditorElement`, and native IME `EntityInputHandler`.
  - Customizable `MarkdownTheme::light()` / `MarkdownTheme::dark()` design tokens and default keybindings (`bind_default_keybindings`).
  - Optional `syntax-highlight` feature using pure-Rust `syntect` (`default-fancy`) for fenced code blocks.
  - Optional `gpui-pre` compatibility feature alongside default upstream `gpui = "0.3"`.
  - Per-block click pinning (leftward X margin expansion, rightward caret index resolution, local vertical spacer) and per-line layout/shaping cache (`LineShapeCache`) with `O(log N)` binary-search hit testing and viewport clipping.
- **`desktop-demo`**:
  - Runnable macOS/Linux/Windows desktop demo showcasing Live Preview, theme switching, line numbers, GFM tables, and syntax highlighting.
