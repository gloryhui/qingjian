//! 一次候选窗定位所用锚点的来源。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::candidates) enum AnchorSource {
    Caret,
    Remembered,
    Mouse,
}
