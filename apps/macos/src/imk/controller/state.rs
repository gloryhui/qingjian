//! 控制器会话的诊断与重复退格状态，激活时重新初始化。

use std::cell::Cell;

pub struct ControllerState {
    /// 本次激活尚未记录首个 KeyDown 路由。
    pub(super) first_key: Cell<bool>,

    /// 当前持续按住的退格是否已由组句处理。
    composing_backspace: Cell<bool>,
}

impl ControllerState {
    pub(super) fn new() -> Self {
        Self {
            first_key: Cell::new(true),
            composing_backspace: Cell::new(false),
        }
    }

    pub(super) fn reset(&self) {
        self.first_key.set(true);
        self.reset_backspace();
    }

    pub(super) fn reset_backspace(&self) {
        self.composing_backspace.set(false);
    }

    /// 退格删空组句后只吞同一次长按的重复事件；新的按下仍交给应用。
    pub(super) fn backspace_event(&self, backspace: bool, repeat: bool, composing: bool) -> bool {
        if !backspace || !repeat {
            self.reset_backspace();
        }
        if !backspace {
            return false;
        }
        if composing {
            self.composing_backspace.set(true);
            return false;
        }
        repeat && self.composing_backspace.get()
    }
}

#[cfg(test)]
mod tests {
    use super::ControllerState;

    #[test]
    fn repeated_delete_stops_after_composition_is_empty() {
        let state = ControllerState::new();
        assert!(!state.backspace_event(true, false, true));
        assert!(!state.backspace_event(true, true, true));
        assert!(state.backspace_event(true, true, false));
        assert!(state.backspace_event(true, true, false));
        assert!(!state.backspace_event(true, false, false));
        assert!(!state.backspace_event(true, true, false));
    }

    #[test]
    fn different_key_or_activation_ends_the_guard() {
        let state = ControllerState::new();
        assert!(!state.backspace_event(true, false, true));
        assert!(!state.backspace_event(false, false, false));
        assert!(!state.backspace_event(true, true, false));
        assert!(!state.backspace_event(true, false, true));
        state.reset();
        assert!(!state.backspace_event(true, true, false));
    }
}
