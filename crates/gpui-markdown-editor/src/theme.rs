use crate::compat::gpui::{Hsla, Pixels, SharedString, hsla, px, rgb, rgba};

/// Customizable design tokens for [`crate::MarkdownEditor`].
#[derive(Debug, Clone, PartialEq)]
pub struct MarkdownTheme {
    pub background: Hsla,
    pub text: Hsla,
    pub muted_text: Hsla,
    pub syntax_marker: Hsla,
    pub caret: Hsla,
    pub selection: Hsla,
    pub active_line_bg: Hsla,
    pub link: Hsla,
    pub inline_code_text: Hsla,
    pub inline_code_bg: Hsla,
    pub code_block_bg: Hsla,
    pub code_block_border: Hsla,
    pub code_block_label: Hsla,
    pub blockquote_bar: Hsla,
    pub blockquote_text: Hsla,
    pub hr_color: Hsla,
    pub list_marker: Hsla,
    pub checkbox_border: Hsla,
    pub checkbox_fill: Hsla,
    pub checkbox_check: Hsla,
    pub gutter_text: Hsla,
    pub gutter_active_text: Hsla,
    pub gutter_border: Hsla,
    pub table_header_bg: Hsla,
    pub table_border: Hsla,
    pub search_match_bg: Hsla,
    pub search_active_match_bg: Hsla,
    pub is_dark: bool,

    pub font_family: SharedString,
    pub mono_font_family: SharedString,
    pub base_font_size: Pixels,
    pub line_height_multiplier: f32,
    pub heading_scales: [f32; 6],
    pub padding_x: Pixels,
    pub padding_y: Pixels,
}

impl Default for MarkdownTheme {
    fn default() -> Self {
        Self::light()
    }
}

impl MarkdownTheme {
    pub fn light() -> Self {
        Self {
            background: rgb(0xffffff).into(),
            text: rgb(0x1f2328).into(),
            muted_text: rgb(0x6e7781).into(),
            syntax_marker: rgb(0x9ca3af).into(),
            caret: rgb(0x2563eb).into(),
            selection: rgba(0x3b82f633).into(),
            active_line_bg: rgba(0x00000008).into(),
            link: rgb(0x0969da).into(),
            inline_code_text: rgb(0xcf222e).into(),
            inline_code_bg: rgba(0xafb8c133).into(),
            code_block_bg: rgb(0xf6f8fa).into(),
            code_block_border: rgb(0xd0d7de).into(),
            code_block_label: rgb(0x57606a).into(),
            blockquote_bar: rgb(0xd0d7de).into(),
            blockquote_text: rgb(0x57606a).into(),
            hr_color: rgb(0xd8dee4).into(),
            list_marker: rgb(0x57606a).into(),
            checkbox_border: rgb(0x8c959f).into(),
            checkbox_fill: rgb(0x2563eb).into(),
            checkbox_check: rgb(0xffffff).into(),
            gutter_text: rgb(0x9ca3af).into(),
            gutter_active_text: rgb(0x374151).into(),
            gutter_border: rgb(0xe5e7eb).into(),
            table_header_bg: rgb(0xf6f8fa).into(),
            table_border: rgb(0xd0d7de).into(),
            search_match_bg: rgba(0xfacc1566).into(),
            search_active_match_bg: rgba(0xf9731680).into(),
            is_dark: false,

            font_family: ".SystemUIFont".into(),
            mono_font_family: "Menlo".into(),
            base_font_size: px(16.0),
            line_height_multiplier: 1.6,
            heading_scales: [2.0, 1.6, 1.35, 1.18, 1.05, 0.95],
            padding_x: px(56.0),
            padding_y: px(24.0),
        }
    }

    pub fn dark() -> Self {
        Self {
            background: rgb(0x14161a).into(),
            text: rgb(0xe6edf3).into(),
            muted_text: rgb(0x8b949e).into(),
            syntax_marker: rgb(0x6e7681).into(),
            caret: rgb(0x58a6ff).into(),
            selection: rgba(0x58a6ff40).into(),
            active_line_bg: hsla(0.0, 0.0, 1.0, 0.03),
            link: rgb(0x58a6ff).into(),
            inline_code_text: rgb(0xffa657).into(),
            inline_code_bg: rgba(0x6e768133).into(),
            code_block_bg: rgb(0x1c2128).into(),
            code_block_border: rgb(0x30363d).into(),
            code_block_label: rgb(0x8b949e).into(),
            blockquote_bar: rgb(0x3b434b).into(),
            blockquote_text: rgb(0x9da7b3).into(),
            hr_color: rgb(0x30363d).into(),
            list_marker: rgb(0x8b949e).into(),
            checkbox_border: rgb(0x6e7681).into(),
            checkbox_fill: rgb(0x388bfd).into(),
            checkbox_check: rgb(0xffffff).into(),
            gutter_text: rgb(0x484f58).into(),
            gutter_active_text: rgb(0xc9d1d9).into(),
            gutter_border: rgb(0x21262d).into(),
            table_header_bg: rgb(0x1c2128).into(),
            table_border: rgb(0x30363d).into(),
            search_match_bg: rgba(0xeab30840).into(),
            search_active_match_bg: rgba(0xf973168c).into(),
            is_dark: true,

            font_family: ".SystemUIFont".into(),
            mono_font_family: "Menlo".into(),
            base_font_size: px(16.0),
            line_height_multiplier: 1.6,
            heading_scales: [2.0, 1.6, 1.35, 1.18, 1.05, 0.95],
            padding_x: px(56.0),
            padding_y: px(24.0),
        }
    }

    pub fn heading_font_size(&self, level: u8) -> Pixels {
        let idx = (level.clamp(1, 6) - 1) as usize;
        self.base_font_size * self.heading_scales[idx]
    }
}
