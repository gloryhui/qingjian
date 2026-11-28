//! 候选排序。
//!
//! 词级排序规则：
//! 1. 音节数与输入完全一致的词优先（`kaifa` → 开发 排在 开发者 前）
//! 2. 覆盖输入字母多者优先（`kaif` → 开发者 排在 开 前）
//! 3. 切分里非末尾的简拼音节少者优先（`kaifa` 按 `kai fa` 读的 开放 排在按 `kai f a` 读的 开放啊 前）
//! 4. 最后一个音节完整匹配优先（`kaifa` → 开发 排在 开放 前）
//! 5. 同一结构内，语言模型上下文概率与近期个人偏好概率按证据强度插值。上下文分包含词频兜底、
//!    有界的用户词频加分与模糊音 / 敲错扣分（见 `sentence::transition_log_prob`）。
//! 6. 敲的原音节优先，词长短者优先，最后按字符串稳定排序保证结果可复现
//!
//! 词库静态词频只用于预选（命中太多时先按词频砍到够排的量）与兜底。

mod scored;

use std::collections::HashSet;

pub use scored::{PreselectKey, Scored, SortKey};

/// 用户选择次数的加分系数：加分 = 系数 × ln(1 + min(次数, [`WEIGHT_CAP`]))。
/// 这个加分只负责「同音词里偏向用户常选的那个」，所以既取对数又封顶（最多约 1.5 分，e^1.5 ≈ 4.5 倍），
/// 让上下文（bigram）仍能压过它；不封顶时选过 173 次的 的 会带着 5 分加分把任何含 的 的拆分路径抬到整词之上
/// （`haode` 出 号的 而不是 好的）。用户用得多的词另有个人 bigram 里的一元项撑腰，不靠这里。
pub const WEIGHT_BONUS: f64 = 0.5;

/// 加分里计入的选择次数上限。
pub const WEIGHT_CAP: u32 = 20;

/// 模糊音命中扣的分（词频减半）。敲错变体的代价见 `correction::TypoKind`。
pub const FUZZY_PENALTY: f64 = std::f64::consts::LN_2;

/// 用户选择次数换算成得分加成，词级排序与整句路径共用，见 [`WEIGHT_BONUS`]。
pub fn weight_bonus(count: u32) -> f64 {
    WEIGHT_BONUS * (1.0 + f64::from(count.min(WEIGHT_CAP))).ln()
}

/// 个人偏好的最大混合比例与置信度先验。一次主动改选的 3 分在无竞争历史时足以改变首选。
const MAX_PREFERENCE_MIX: f64 = 0.75;
const PREFERENCE_PRIOR: f64 = 3.0;

pub(crate) fn preference_mix(total: f64) -> f64 {
    (total / (total + PREFERENCE_PRIOR)).min(MAX_PREFERENCE_MIX)
}

/// 在同一结构档内混合归一化的上下文概率与近期选择证据。
/// 先去掉同文本的重复命中，避免多读音词重复获得偏好质量。
pub fn rank(
    items: &mut Vec<Scored<'_>>,
    limit: usize,
    preference: impl Fn(&Scored<'_>) -> f64,
    context: impl Fn(&Scored<'_>) -> f64,
) {
    let preselect = limit.saturating_mul(2);
    if items.len() > preselect.saturating_mul(2) {
        let mut keyed: Vec<_> = items
            .drain(..)
            .map(|item| {
                let key = item.preselect_key();
                // 先保留结构更好的候选，再保护近期选择，避免它们被词频预选提前淘汰。
                let evidence = (preference(&item) * 1000.0) as u32;
                ((key >> 73, evidence, key), item)
            })
            .collect();
        keyed.select_nth_unstable_by(preselect, |a, b| b.0.cmp(&a.0));
        keyed.truncate(preselect);
        items.extend(keyed.into_iter().map(|(_, item)| item));
    }
    let mut scored: Vec<_> = items
        .drain(..)
        .map(|item| {
            let evidence = preference(&item).max(0.0);
            let score = context(&item) + weight_bonus(item.weight) - item.penalty;
            (item, evidence, score)
        })
        .collect();
    scored.sort_unstable_by_key(|item| item.0.key(item.2));
    let mut seen = HashSet::with_capacity(scored.len());
    scored.retain(|(item, _, _)| seen.insert(item.hit.text));
    for group in scored.chunk_by_mut(|a, b| a.0.structure() == b.0.structure()) {
        let total: f64 = group.iter().map(|(_, evidence, _)| evidence).sum();
        if total > 0.0 {
            let alpha = preference_mix(total);
            let best = group
                .iter()
                .map(|(_, _, score)| *score)
                .fold(f64::NEG_INFINITY, f64::max);
            let normalizer: f64 = group
                .iter()
                .map(|(_, _, score)| (*score - best).exp())
                .sum();
            for (_, evidence, score) in group.iter_mut() {
                let base = (*score - best).exp() / normalizer;
                *score = ((1.0 - alpha) * base + alpha * *evidence / total).ln();
            }
            group.sort_unstable_by_key(|item| item.0.key(item.2));
        }
    }
    items.extend(scored.into_iter().take(limit).map(|(item, _, _)| item));
}

#[cfg(test)]
mod tests {
    use super::*;
    use qingjian_dictionary::Match;

    fn hit<'a>(text: &'a str, pinyin: &'a str, frequency: u32, exact: bool) -> Match<'a> {
        Match {
            reading_total: 0,
            text,
            pinyin,
            frequency,
            exact,
        }
    }

    #[test]
    fn exact_beats_frequency_and_weight_beats_static_frequency() {
        let mut items = vec![
            Scored {
                hit: hit("开发者", "kai fa zhe", 99999, false),
                full_last: true,
                coverage: 5,
                abbreviated: 0,
                weight: 0,
                penalty: 0.0,
            },
            Scored {
                hit: hit("开放", "kai fang", 20000, true),
                full_last: false,
                coverage: 5,
                abbreviated: 0,
                weight: 5,
                penalty: 0.0,
            },
            Scored {
                hit: hit("开发", "kai fa", 9000, true),
                full_last: true,
                coverage: 5,
                abbreviated: 0,
                weight: 0,
                penalty: 0.0,
            },
        ];
        rank(&mut items, usize::MAX, |_| 0.0, |_| 0.0);
        let texts: Vec<&str> = items.iter().map(|s| s.hit.text).collect();
        assert_eq!(texts, ["开发", "开放", "开发者"]);
    }

    #[test]
    fn context_score_orders_within_the_same_structure() {
        let mut items = vec![
            Scored {
                hit: hit("把", "ba", 3_000_000, true),
                full_last: true,
                coverage: 2,
                abbreviated: 0,
                weight: 0,
                penalty: 0.0,
            },
            Scored {
                hit: hit("吧", "ba", 2_000_000, true),
                full_last: true,
                coverage: 2,
                abbreviated: 0,
                weight: 0,
                penalty: 0.0,
            },
        ];
        // 上下文说 吧 更像：词频高的 把 让位
        let by_context = |s: &Scored<'_>| if s.hit.text == "吧" { -1.0 } else { -6.0 };
        rank(&mut items, usize::MAX, |_| 0.0, by_context);
        let texts: Vec<&str> = items.iter().map(|s| s.hit.text).collect();
        assert_eq!(texts, ["吧", "把"]);
        // 一次选择不足以压倒很强的上下文，多次主动选择则可以。
        rank(
            &mut items,
            usize::MAX,
            |s| if s.hit.text == "把" { 1.0 } else { 0.0 },
            by_context,
        );
        assert_eq!(items[0].hit.text, "吧");
        rank(
            &mut items,
            usize::MAX,
            |s| if s.hit.text == "把" { 9.0 } else { 0.0 },
            by_context,
        );
        assert_eq!(items[0].hit.text, "把");
        // 同分时用户选过的、非模糊音的靠前
        for item in &mut items {
            item.weight = u32::from(item.hit.text == "把") * 3;
        }
        rank(&mut items, usize::MAX, |_| 0.0, |_| -2.0);
        assert_eq!(items[0].hit.text, "把");
        for item in &mut items {
            item.weight = 3;
            item.penalty = if item.hit.text == "把" {
                FUZZY_PENALTY
            } else {
                0.0
            };
        }
        rank(&mut items, usize::MAX, |_| 0.0, |_| -2.0);
        assert_eq!(items[0].hit.text, "吧");
    }

    #[test]
    fn fewer_abbreviated_syllables_win_at_equal_coverage() {
        let mut items = vec![
            Scored {
                hit: hit("开放啊", "kai fang a", 132, true),
                full_last: true,
                coverage: 5,
                abbreviated: 1,
                weight: 0,
                penalty: 0.0,
            },
            Scored {
                hit: hit("开放", "kai fang", 500_000, true),
                full_last: false,
                coverage: 5,
                abbreviated: 0,
                weight: 0,
                penalty: 0.0,
            },
        ];
        rank(&mut items, usize::MAX, |_| 0.0, |_| 0.0);
        assert_eq!(items[0].hit.text, "开放");
    }

    #[test]
    fn weight_bonus_is_logarithmic_and_capped() {
        assert_eq!(weight_bonus(0), 0.0);
        assert!(weight_bonus(1) < weight_bonus(10));
        assert_eq!(weight_bonus(WEIGHT_CAP), weight_bonus(WEIGHT_CAP * 50));
        assert!(weight_bonus(u32::MAX) < 1.6);
    }

    #[test]
    fn deduplicates_by_text_keeping_best() {
        let mut items = vec![
            Scored {
                hit: hit("西安", "xi an", 4000, false),
                full_last: true,
                coverage: 4,
                abbreviated: 0,
                weight: 0,
                penalty: 0.0,
            },
            Scored {
                hit: hit("西安", "xi an", 4000, true),
                full_last: true,
                coverage: 4,
                abbreviated: 0,
                weight: 0,
                penalty: 0.0,
            },
        ];
        rank(&mut items, usize::MAX, |_| 0.0, |_| 0.0);
        assert_eq!(items.len(), 1);
        assert!(items[0].hit.exact);
    }
}
