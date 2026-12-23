# gpui-markdown-editor

[![CI](https://github.com/cjahv/gpui-markdown-editor/actions/workflows/ci.yml/badge.svg)](https://github.com/cjahv/gpui-markdown-editor/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](./LICENSE-MIT)
[![Rust Edition 2024](https://img.shields.io/badge/rust-2024%20edition-orange.svg)](https://www.rust-lang.org)

[中文文档](./README.zh-CN.md) | [Changelog](./CHANGELOG.md)

An inline WYSIWYG (**Typora / Obsidian Live Preview** style) Markdown editor and rendering library for the [GPUI](https://gpui.rs) ecosystem.

<p align="center">
  <img src="./assets/demo.gif" alt="gpui-markdown-editor Live Preview demo" width="800" />
</p>

| Light Theme | Dark Theme |
| :---: | :---: |
| ![Light Theme](./assets/preview-light.png) | ![Dark Theme](./assets/preview-dark.png) |

## Features

- **Single-Canvas Live Preview**: Renders headings (`#`–`######`), **bold**, *italic*, ~~strikethrough~~, `inline code`, links, ordered/unordered lists, interactive GFM task lists (`- [ ]` / `- [x]`), blockquotes, horizontal rules, GFM tables, and fenced code blocks inline.
- **Cursor-Aware Syntax Reveal & Click Pinning**: Reveals raw Markdown markers (`# `, `**`, `` ` ``, `[text](url)`) when the caret, selection, or IME composition enters a block or inline span, keeps preceding expanded inline spans stable on the same line, and pins the clicked character under the pointer without layout jitter.
- **Optional Code Block Syntax Highlighting**: Enable the `syntax-highlight` feature (`syntect` with pure-Rust `default-fancy`, zero C dependencies) for language-aware fenced code highlighting in light and dark themes.
- **Full Editing & CJK IME Support**: Rope-backed buffer (`ropey`), strict UTF-8/UTF-16 offset mapping for native macOS/Windows/Linux IME composition, multi-line selection, clipboard copy/cut/paste, undo/redo, soft wrapping, smart Enter list continuation, `Tab` / `Shift+Tab` indent/outdent, and optional line numbers.
- **High Performance**: Incremental single-line parsing, plain-line projection fast paths, per-line projection/shaping cache (`LineShapeCache`), and `O(log N)` binary-search hit testing and viewport clipping.
- **Decoupled Architecture**:
  - `gpui-markdown-core`: Pure-Rust document engine, rope buffer, CommonMark/GFM parser, and bidirectional Live Preview projection (zero GPUI dependency).
  - `gpui-markdown-editor`: GPUI `Entity`, custom `Element`, `EntityInputHandler`, and theme layer (`MarkdownTheme::light()` / `MarkdownTheme::dark()`).

## Installation

Add `gpui-markdown-editor` to your `Cargo.toml`:

```toml
[dependencies]
gpui = "0.3"
gpui-markdown-editor = { git = "https://github.com/cjahv/gpui-markdown-editor", tag = "v0.1.0" }
```

Enable fenced code block syntax highlighting:

```toml
gpui-markdown-editor = { git = "https://github.com/cjahv/gpui-markdown-editor", tag = "v0.1.0", features = ["syntax-highlight"] }
```

Use with `gpui-pre` (for `gpui-kit` / `gpui-component` projects):

```toml
gpui-markdown-editor = { git = "https://github.com/cjahv/gpui-markdown-editor", tag = "v0.1.0", default-features = false, features = ["gpui-pre"] }
```

Or use only the headless pure-Rust engine (`gpui-markdown-core`):

```toml
gpui-markdown-core = { git = "https://github.com/cjahv/gpui-markdown-editor", tag = "v0.1.0" }
```

## Feature Flags (`gpui-markdown-editor`)

| Feature | Default | Description |
|---|---|---|
| `gpui-upstream` | Yes | Links against upstream `gpui = "0.3"` from crates.io |
| `gpui-pre` | No | Links against `gpui-pre = "0.3"` (disable default features when enabling) |
| `syntax-highlight` | No | Enables `syntect` syntax highlighting for fenced code blocks |

## Quick Start

### 1. Run the Desktop Demo

```bash
cargo run -p desktop-demo
```

### 2. Embed in a GPUI Application

```rust
use gpui::{Context, Entity, Window, div, prelude::*};
use gpui_markdown_editor::{
    EditorOptions, MarkdownEditor, MarkdownTheme, bind_default_keybindings,
};

// Call once during Application::new().run(|cx| { ... }) startup:
// bind_default_keybindings(cx);

struct MyView {
    editor: Entity<MarkdownEditor>,
}

impl MyView {
    fn new(cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            MarkdownEditor::new("# Hello **GPUI**\n\n- [ ] Try Live Preview", cx)
                .with_theme(MarkdownTheme::light())
                .with_options(EditorOptions {
                    show_line_numbers: false,
                    highlight_active_line: true,
                    read_only: false,
                })
                .on_change(|markdown, _window, _cx| {
                    let _ = markdown;
                })
                .on_link_click(|url, _window, _cx| {
                    let _ = url;
                })
                .on_find(|_window, _cx| {
                    // Open or focus your host app's search bar, then call
                    // `set_search_query`, `next_search_match`, `prev_search_match`, `clear_search`.
                })
        });
        Self { editor }
    }
}

impl Render for MyView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.editor.clone())
    }
}
```

### Common Runtime Methods

- `editor.read(cx).text()` — read the current Markdown source string
- `editor.update(cx, |e, cx| e.set_text(md, cx))` — replace document text (`set_text_preserving_scroll` keeps the current scroll offset)
- `editor.update(cx, |e, cx| e.set_theme(MarkdownTheme::dark(), cx))` — switch theme dynamically
- `editor.update(cx, |e, cx| e.set_show_line_numbers(true, cx))` — toggle gutter line numbers
- `editor.update(cx, |e, cx| e.set_search_query("query", false, cx))` — highlight all matches and jump to the nearest match (pair with `.on_find(|window, cx| ...)` to open a host-styled search bar, plus `next_search_match`, `prev_search_match`, and `clear_search`; if `on_find` is not registered, `Find` propagates to outer host handlers while `FindNext` / `FindPrevious` still navigate active matches)

## Default Keybindings

| Action | macOS | Windows / Linux |
|---|---|---|
| Find (invokes `.on_find`) | `Cmd+F` | `Ctrl+F` |
| Find Next / Previous | `Cmd+G` / `Cmd+Shift+G` (`F3` / `Shift+F3`) | `Ctrl+G` / `Ctrl+Shift+G` (`F3` / `Shift+F3`) |
| Bold / Italic / Code | `Cmd+B` / `Cmd+I` / `Cmd+E` | `Ctrl+B` / `Ctrl+I` / `Ctrl+E` |
| Strikethrough | `Cmd+Shift+X` | `Ctrl+Shift+X` |
| Undo / Redo | `Cmd+Z` / `Cmd+Shift+Z` | `Ctrl+Z` / `Ctrl+Shift+Z` |
| Copy / Cut / Paste / Select All | `Cmd+C` / `X` / `V` / `A` | `Ctrl+C` / `X` / `V` / `A` |
| Indent / Outdent | `Tab` / `Shift+Tab` | `Tab` / `Shift+Tab` |
| Open Link | `Cmd+Click` | `Ctrl+Click` |

## License

Dual-licensed under [MIT](./LICENSE-MIT) or [Apache-2.0](./LICENSE-APACHE), at your option.
