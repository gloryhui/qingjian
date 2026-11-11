//! UUID 的几种常用写法：表达式模式下敲 `vuuid`，全拼问字模式下可直接敲 `uuid`。

use uuid::Uuid;

/// 表达式键之后（或问字前缀之后）是这个词时出 UUID。
pub const UUID_KEYWORD: &str = "uuid";

/// 随机的 v4、按时间排序的 v7，以及和 v4 同值的全大写、去连字符写法。
pub fn uuid_forms() -> Vec<String> {
    let v4 = Uuid::new_v4();
    vec![
        v4.hyphenated().to_string(),
        Uuid::now_v7().hyphenated().to_string(),
        v4.hyphenated().to_string().to_ascii_uppercase(),
        v4.simple().to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use super::uuid_forms;

    #[test]
    fn forms_share_one_v4_and_add_a_v7() {
        let forms = uuid_forms();
        let [v4, v7, upper, simple] = forms.as_slice() else {
            panic!("{forms:?}");
        };
        assert_eq!(&v4[14..15], "4");
        assert_eq!(&v7[14..15], "7");
        assert_eq!(upper, &v4.to_ascii_uppercase());
        assert_eq!(simple, &v4.replace('-', ""));
        assert_ne!(uuid_forms()[0], *v4);
    }
}
