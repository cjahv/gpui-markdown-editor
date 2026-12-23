//! Inline WYSIWYG (Typora / Obsidian Live Preview style) Markdown editor for GPUI.
//!
//! # Quick Start
//! ```no_run
//! use gpui::prelude::*;
//! use gpui_markdown_editor::{MarkdownEditor, MarkdownTheme, bind_default_keybindings};
//!
//! // During app startup:
//! // bind_default_keybindings(cx);
//! //
//! // Inside a view:
//! // let editor = cx.new(|cx| MarkdownEditor::new("# Hello **GPUI**", cx));
//! ```

pub mod actions;
pub mod compat;
pub mod editor;
pub mod element;
pub mod highlight;
pub mod theme;

pub use actions::bind_default_keybindings;
pub use editor::{EditorOptions, MarkdownEditor};
pub use gpui_markdown_core as core;
pub use theme::MarkdownTheme;
