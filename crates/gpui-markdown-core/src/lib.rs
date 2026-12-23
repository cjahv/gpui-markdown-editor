//! Pure-Rust Live Preview Markdown document engine.
//!
//! `gpui-markdown-core` has zero UI framework dependencies and provides:
//! - [`TextBuffer`]: Rope-backed UTF-8 text buffer with UTF-16 offset conversion and undo/redo.
//! - [`ParsedDocument`]: CommonMark + GFM block and inline span parser with source byte ranges.
//! - [`project_line`]: Live Preview bidirectional projection (source <-> visual text + style runs).
//! - [`EditorState`]: Complete cursor, selection, IME composition, and editing state machine.

pub mod buffer;
pub mod editor_state;
pub mod parser;
pub mod projection;

pub use buffer::{Selection, TextBuffer};
pub use editor_state::EditorState;
pub use parser::{BlockKind, InlineKind, InlineNode, LineInfo, ParsedDocument, TableAlignment};
pub use projection::{
    InlineStyle, ProjectedLine, ProjectionSegment, RevealContext, StyledSpan, project_line,
};
