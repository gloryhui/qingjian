//! 候选确认方式决定个人偏好证据的强度。

use serde::{Deserialize, Serialize};

/// 用户确认候选的方式，由平台按实际显示的候选和操作传入。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectionIntent {
    /// 空格接受默认首选。
    Default,
    /// 数字键或鼠标明确确认首选。
    Explicit,
    /// 主动选择非首选候选。
    Alternative,
    /// 标点等触发的隐式上屏。
    Automatic,
}

impl SelectionIntent {
    pub(super) fn strength(self) -> f64 {
        match self {
            Self::Default => 1.0,
            Self::Explicit => 2.0,
            Self::Alternative => 3.0,
            Self::Automatic => 0.25,
        }
    }
}
