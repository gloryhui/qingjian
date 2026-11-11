//! 候选窗锚点：当前光标、组句内沿用值与失效判断。

mod cache;
mod source;

pub(super) use cache::{AnchorCache, finite_anchor_geometry, finite_anchor_size, mouse_anchor};
pub(super) use source::AnchorSource;
