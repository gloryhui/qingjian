//! 组句内稳定的生成型快捷候选：UUID 与时间戳。

use std::cell::RefCell;

use super::Engine;
use crate::shortcut;

/// 当前组句生成过的关键字与完整写法。会话切换时随输入状态一起交换。
pub(super) type GeneratedForms = RefCell<Option<(String, Vec<String>)>>;

impl Engine {
    /// 清掉生成型候选；任何会改变组句文本或放弃当前组句的编辑都要调用。
    pub(super) fn clear_generated_forms(&self) {
        *self.generated_forms.borrow_mut() = None;
    }

    /// `keyword`（`uuid` / `ts`）的候选：同一段组句第一次查询时生成，之后刷新复用同一组值。
    pub(super) fn generated_candidates(&self, keyword: &str) -> Vec<crate::Candidate> {
        let mut cache = self.generated_forms.borrow_mut();
        if cache.as_ref().is_none_or(|(cached, _)| cached != keyword) {
            let forms = shortcut::generated_forms(keyword, &jiff::Zoned::now()).unwrap_or_default();
            *cache = Some((keyword.to_owned(), forms));
        }
        let forms = cache
            .as_ref()
            .map(|(_, forms)| forms.clone())
            .unwrap_or_default();
        shortcut::as_candidates(forms)
    }
}
