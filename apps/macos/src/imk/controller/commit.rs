//! 上屏：高亮候选、指定候选、拼音原样。

use qingjian_core::SelectionIntent;

use super::QingjianInputController;
use crate::host;
use crate::imk::TextClient;

impl QingjianInputController {
    pub(super) fn commit_highlighted(&self, client: TextClient<'_>) -> bool {
        let index = host::with(|h| h.session.highlighted).unwrap_or(0);
        self.commit_index(index, SelectionIntent::Default, client)
    }

    /// 隐式结束组句：候选本身不变，标点等方法不能用更高强度的偏好证据。
    pub(super) fn commit_highlighted_automatic(&self, client: TextClient<'_>) -> bool {
        let index = host::with(|h| h.session.highlighted).unwrap_or(0);
        self.commit_index(index, SelectionIntent::Automatic, client)
    }

    /// 按用户确认方式上屏第 `index` 个候选；没有候选时上屏拼音本身。
    pub(super) fn commit_index(
        &self,
        index: usize,
        intent: SelectionIntent,
        client: TextClient<'_>,
    ) -> bool {
        let intent = resolve_intent(index, intent);
        let candidate = host::with(|h| h.session.candidate(index)).flatten();
        let Some(candidate) = candidate else {
            if host::with(|h| index < h.session.layout.len()).unwrap_or(false) {
                return true;
            }
            return self.commit_raw(client);
        };
        let Some(text) = host::with(|h| h.engine.select_candidate_with_intent(&candidate, intent))
        else {
            return false;
        };
        if let Some(text) = text {
            tracing::debug!(%text, "commit");
            client.insert_text(&text);
        }
        self.refresh(client);
        true
    }

    /// 主动确认数字 / 快捷键 / 鼠标对应的全局候选。
    pub(super) fn commit_explicit(&self, index: usize, client: TextClient<'_>) -> bool {
        self.commit_index(index, SelectionIntent::Explicit, client)
    }

    /// 把拼音原样上屏并清空。缓冲区为空时返回 false。
    pub(super) fn commit_raw(&self, client: TextClient<'_>) -> bool {
        let Some(raw) = host::with(|h| h.engine.take_raw()) else {
            return false;
        };
        if raw.is_empty() {
            return false;
        }
        tracing::debug!(%raw, "commit raw");
        client.insert_text(&raw);
        self.refresh(client);
        true
    }
}

/// 非首选只按全局布局下标判断，分页不能重置这个下标。
fn resolve_intent(index: usize, intent: SelectionIntent) -> SelectionIntent {
    match intent {
        SelectionIntent::Automatic => SelectionIntent::Automatic,
        _ if index > 0 => SelectionIntent::Alternative,
        _ => intent,
    }
}

#[cfg(test)]
mod tests {
    use super::{SelectionIntent, resolve_intent};

    #[test]
    fn candidate_intent_uses_the_global_index() {
        assert_eq!(
            resolve_intent(0, SelectionIntent::Default),
            SelectionIntent::Default
        );
        assert_eq!(
            resolve_intent(0, SelectionIntent::Explicit),
            SelectionIntent::Explicit
        );
        assert_eq!(
            resolve_intent(1, SelectionIntent::Default),
            SelectionIntent::Alternative
        );
        assert_eq!(
            resolve_intent(9, SelectionIntent::Explicit),
            SelectionIntent::Alternative
        );
        assert_eq!(
            resolve_intent(9, SelectionIntent::Automatic),
            SelectionIntent::Automatic
        );
    }
}
