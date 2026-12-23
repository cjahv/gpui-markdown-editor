# gpui-markdown-editor

[中文文档](./README.zh-CN.md)

An inline WYSIWYG (**Typora / Obsidian Live Preview** style) Markdown editor and rendering library for the [GPUI](https://gpui.rs) ecosystem.

## Features

- **Single-Canvas Live Preview**: Renders headings (`#`–`######`), **bold**, *italic*, ~~strikethrough~~, `inline code`, links, ordered/unordered lists, interactive GFM task lists (`- [ ]` / `- [x]`), blockquotes, horizontal rules, and fenced code blocks inline.
- **Cursor-Aware Syntax Reveal**: Automatically reveals raw Markdown markers (`# `, `**`, `` ` ``, `[text](url)`) when the caret, selection, or IME composition enters a block or inline span, and folds them back cleanly when leaving.
- **Full Editing & CJK IME Support**: Rope-backed buffer (`ropey`), UTF-8/UTF-16 offset mapping for native macOS/Windows/Linux IME composition, multi-line selection, clipboard copy/cut/paste, undo/redo, soft wrapping, smart Enter list continuation, and optional line numbers.
- **Customizable Theme Tokens**: Built-in `MarkdownTheme::light()` and `MarkdownTheme::dark()` presets with full color, typography, heading scale, and spacing tokens.
- **Decoupled Architecture**:
  - `gpui-markdown-core`: Pure-Rust document engine, rope buffer, CommonMark/GFM parser, and bidirectional Live Preview projection (zero GPUI dependency).
  - `gpui-markdown-editor`: GPUI `Entity`, custom `Element`, `EntityInputHandler`, and theme layer. Supports upstream `gpui = "0.3"` by default, with an optional `gpui-pre` feature for `gpui-kit` / `gpui-component` projects.

## Quick Start

Run the included desktop demo:

```bash
cargo run -p desktop-demo
```

Embed in a GPUI application:

```rust
use gpui::{App, Context, Entity, Window, prelude::*};
use gpui_markdown_editor::{MarkdownEditor, MarkdownTheme, bind_default_keybindings};

// Call once during app startup:
// bind_default_keybindings(cx);

struct MyView {
    editor: Entity<MarkdownEditor>,
}

impl MyView {
    fn new(cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            MarkdownEditor::new("# Hello **GPUI**", cx)
                .with_theme(MarkdownTheme::dark())
        });
        Self { editor }
    }
}
```

## License

Dual-licensed under [MIT](./LICENSE-MIT) or [Apache-2.0](./LICENSE-APACHE), at your option.
