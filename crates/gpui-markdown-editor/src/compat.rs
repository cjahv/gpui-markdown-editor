//! Thin compatibility re-export for upstream `gpui` (crates.io) and `gpui-pre` (`gpui-kit` ecosystem).

#[cfg(all(feature = "gpui-upstream", not(feature = "gpui-pre")))]
pub use ::gpui;

#[cfg(feature = "gpui-pre")]
pub use ::gpui_pre as gpui;

#[cfg(not(any(feature = "gpui-upstream", feature = "gpui-pre")))]
compile_error!("Enable either the `gpui-upstream` (default) or `gpui-pre` feature.");
