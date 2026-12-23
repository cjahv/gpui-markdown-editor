# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
