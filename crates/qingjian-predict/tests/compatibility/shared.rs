//! 联想、释义和连接测试共用请求格式与降级实现。

use serde_json::json;

use super::helpers::{connection, format_rejection, gloss, success, with_server};

#[test]
fn gloss_requests_use_the_shared_json_format_and_schema() {
    let (filled, calls) = with_server(
        vec![success(
            r#"{"items":[{"w":"开放","pos":"adj.","senses":[{"t":"open"}]}]}"#,
        )],
        1000,
        |config| gloss(config, "开放"),
    );
    assert_eq!(filled.word, "开放");
    assert_eq!(filled.translation.senses()[0].text, "open");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["response_format"]["type"], "json_object");
}

#[test]
fn connection_test_uses_the_shared_format_fallback_and_connection_schema() {
    let (result, calls) = with_server(
        vec![format_rejection(), success(r#"{"ok":true}"#)],
        1000,
        connection,
    );
    result.unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1]["response_format"]["type"], "json_schema");
    assert_eq!(
        calls[1]["response_format"]["json_schema"],
        json!({
            "name": "connection_test",
            "schema": {
                "type": "object",
                "properties": {"ok": {"type": "boolean"}},
                "required": ["ok"],
                "additionalProperties": false
            }
        })
    );
}
