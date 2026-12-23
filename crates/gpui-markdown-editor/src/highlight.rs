//! Optional syntax highlighting for fenced code blocks.
//!
//! Enabled by the `syntax-highlight` feature, which pulls in `syntect`
//! (pure-Rust regex engine via `default-fancy`, no `onig` C dependency).
//! Without the feature, [`highlight_code_line`] always returns `None` and the
//! crate has zero extra dependencies or runtime cost.

use std::ops::Range;

use crate::compat::gpui::Hsla;

/// A colored byte range within a single highlighted line.
#[derive(Debug, Clone, PartialEq)]
pub struct HighlightSpan {
    /// Byte range into the source line (always within `0..line.len()`).
    pub range: Range<usize>,
    /// Foreground color for this range.
    pub color: Hsla,
}

/// Highlight a single line of code for the given language.
///
/// Returns `None` when the feature is disabled, the language is empty, or the
/// language cannot be resolved to a syntax definition. Otherwise returns spans
/// whose ranges are contiguous, in bounds, and together cover `0..line.len()`.
#[cfg(feature = "syntax-highlight")]
pub fn highlight_code_line(
    language: &str,
    line: &str,
    dark_mode: bool,
) -> Option<Vec<HighlightSpan>> {
    use std::sync::OnceLock;

    use syntect::easy::HighlightLines;
    use syntect::highlighting::{Color, Theme, ThemeSet};
    use syntect::parsing::SyntaxSet;

    use crate::compat::gpui::Rgba;

    static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();
    static THEME_SET: OnceLock<ThemeSet> = OnceLock::new();

    let language = language.trim();
    if language.is_empty() {
        return None;
    }

    let syntax_set = SYNTAX_SET.get_or_init(SyntaxSet::load_defaults_newlines);
    let syntax = syntax_set
        .find_syntax_by_token(language)
        .or_else(|| syntax_set.find_syntax_by_extension(language))?;

    let theme_set = THEME_SET.get_or_init(ThemeSet::load_defaults);
    let preferred = if dark_mode {
        "base16-ocean.dark"
    } else {
        "InspiredGitHub"
    };
    let theme: &Theme = theme_set
        .themes
        .get(preferred)
        .or_else(|| theme_set.themes.values().next())?;

    let default_color = theme.settings.foreground.unwrap_or(Color::WHITE);
    let to_hsla = |c: Color| -> Hsla {
        Rgba {
            r: c.r as f32 / 255.0,
            g: c.g as f32 / 255.0,
            b: c.b as f32 / 255.0,
            a: c.a as f32 / 255.0,
        }
        .into()
    };

    if line.is_empty() {
        return Some(Vec::new());
    }

    let mut highlighter = HighlightLines::new(syntax, theme);
    let regions = highlighter.highlight_line(line, syntax_set).ok()?;

    let line_len = line.len();
    let mut spans: Vec<HighlightSpan> = Vec::with_capacity(regions.len() + 1);
    let mut cursor = 0usize;
    for (style, text) in regions {
        let start = cursor;
        let end = start.saturating_add(text.len()).min(line_len);
        if end > start {
            spans.push(HighlightSpan {
                range: start..end,
                color: to_hsla(style.foreground),
            });
        }
        cursor = end;
        if cursor >= line_len {
            break;
        }
    }
    // Guarantee full coverage of the line even if syntect left a tail behind.
    if cursor < line_len {
        spans.push(HighlightSpan {
            range: cursor..line_len,
            color: to_hsla(default_color),
        });
    }
    Some(spans)
}

/// Highlight a single line of code for the given language.
///
/// Always returns `None` unless the `syntax-highlight` feature is enabled.
#[cfg(not(feature = "syntax-highlight"))]
pub fn highlight_code_line(
    language: &str,
    line: &str,
    dark_mode: bool,
) -> Option<Vec<HighlightSpan>> {
    let _ = (language, line, dark_mode);
    None
}

#[cfg(all(test, feature = "syntax-highlight"))]
mod tests {
    use super::*;

    #[test]
    fn highlights_rust_line_with_full_coverage() {
        let line = "let x = 42; // answer";
        let spans = highlight_code_line("rust", line, true).expect("rust syntax should resolve");
        assert!(!spans.is_empty());

        let mut cursor = 0;
        for span in &spans {
            assert!(
                span.range.start >= cursor,
                "spans must be ordered and contiguous"
            );
            assert!(
                span.range.end <= line.len(),
                "span out of bounds: {:?}",
                span.range
            );
            assert!(span.range.start < span.range.end, "span must be non-empty");
            cursor = span.range.end;
        }
        assert_eq!(cursor, line.len(), "spans must cover the whole line");

        // Keywords, numbers and comments should not all share one color.
        let mut distinct: Vec<(u32, u32, u32)> = spans
            .iter()
            .map(|s| {
                (
                    s.color.h.to_bits(),
                    s.color.s.to_bits(),
                    s.color.l.to_bits(),
                )
            })
            .collect();
        distinct.sort_unstable();
        distinct.dedup();
        assert!(distinct.len() > 1, "expected multiple token colors");
    }

    #[test]
    fn highlights_by_extension_fallback() {
        let line = "fn main() {}";
        let spans = highlight_code_line("rs", line, false).expect("rs extension should resolve");
        assert_eq!(spans.last().unwrap().range.end, line.len());
    }

    #[test]
    fn empty_language_returns_none() {
        assert!(highlight_code_line("", "let x = 1;", true).is_none());
        assert!(highlight_code_line("   ", "let x = 1;", true).is_none());
    }

    #[test]
    fn unknown_language_returns_none() {
        assert!(highlight_code_line("definitely-not-a-language", "x", true).is_none());
    }

    #[test]
    fn empty_line_has_no_out_of_bounds_spans() {
        let spans = highlight_code_line("rust", "", true).expect("rust syntax should resolve");
        assert!(spans.is_empty());
    }

    #[test]
    fn spans_stay_in_bounds_for_multibyte_line() {
        let line = "let s = \"你好\"; // ok";
        let spans = highlight_code_line("rust", line, false).expect("rust syntax should resolve");
        let mut cursor = 0;
        for span in &spans {
            assert!(line.is_char_boundary(span.range.start));
            assert!(line.is_char_boundary(span.range.end));
            assert!(span.range.end <= line.len());
            cursor = span.range.end;
        }
        assert_eq!(cursor, line.len());
    }
}

#[cfg(all(test, not(feature = "syntax-highlight")))]
mod tests_disabled {
    use super::*;

    #[test]
    fn returns_none_without_feature() {
        assert!(highlight_code_line("rust", "let x = 1;", true).is_none());
    }
}
