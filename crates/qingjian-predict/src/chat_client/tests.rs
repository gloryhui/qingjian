//! 聊天客户端的解析、接口地址识别与共享能力缓存。

use super::*;

#[test]
fn unknown_service_tier_does_not_break_parsing() {
    let raw = serde_json::json!({
        "id": "gen-1",
        "object": "chat.completion",
        "created": 1,
        "model": "deepseek/deepseek-v4.1-flash",
        "service_tier": "asap",
        "choices": [{
            "index": 0,
            "message": {"role": "assistant", "content": "{\"sentence\":\"hi\"}"},
            "finish_reason": "stop"
        }]
    });
    let response = chat_response(raw).unwrap();
    assert_eq!(
        response.choices[0].message.content.as_deref(),
        Some("{\"sentence\":\"hi\"}")
    );
}

#[test]
fn reasoning_effort_parses_known_values_and_ignores_the_rest() {
    assert!(matches!(
        parse_reasoning_effort("none"),
        Some(ReasoningEffort::None)
    ));
    assert!(matches!(
        parse_reasoning_effort(" High "),
        Some(ReasoningEffort::High)
    ));
    assert!(parse_reasoning_effort("").is_none());
    assert!(parse_reasoning_effort("maximum").is_none());
}

#[test]
fn temperature_is_sent_with_at_most_two_decimals() {
    let client = ChatClient::new(&PredictConfig::default(), "key".to_owned());
    let body = client.request_body("s", "u", 10).unwrap();
    assert_eq!(body["temperature"].as_f64(), Some(0.3), "值应等于 0.3");
    assert_eq!(
        body["temperature"].to_string(),
        "0.3",
        "序列化后不得出现 0.300000011920929 这类精度尾巴"
    );
}

#[test]
fn thinking_rejection_requires_explicit_disable_semantics_and_client_error() {
    let rejected = thinking_error("该模型始终思考，不支持关闭思考；请使用 low、high 或 max。");
    assert!(rejects_thinking_control(&rejected));
    assert!(rejects_thinking_control(&thinking_error(
        "Always thinking models cannot disable reasoning."
    )));
    assert!(!rejects_thinking_control(&thinking_error(
        "temperature参数非法：限制小数点[2]位"
    )));
    assert!(!rejects_thinking_control(&thinking_error(
        "思考模型余额不足"
    )));
    assert!(!rejects_thinking_control(&thinking_error(
        "thinking budget exhausted"
    )));
    for status in [
        reqwest::StatusCode::UNAUTHORIZED,
        reqwest::StatusCode::PAYMENT_REQUIRED,
        reqwest::StatusCode::TOO_MANY_REQUESTS,
    ] {
        assert!(!rejects_thinking_control(&thinking_error_with_status(
            status,
            "Always thinking models cannot disable reasoning; invalid key or balance"
        )));
    }
}

#[test]
fn thinking_params_are_stripped_together() {
    let mut body = serde_json::json!({
        "model": "glm-5.3-flash",
        "reasoning_effort": "none",
        "thinking": { "type": "disabled" },
        "temperature": 0.3
    });
    assert!(strip_thinking_params(&mut body));
    assert!(body.get("reasoning_effort").is_none());
    assert!(body.get("thinking").is_none());
    assert_eq!(body["temperature"], 0.3);
}

#[test]
fn zhipu_hosts_disable_thinking_with_their_own_field() {
    let mut body = serde_json::json!({ "model": "glm", "reasoning_effort": "none" });
    ThinkingSwitch::for_url("https://open.bigmodel.cn/api/paas/v4").disable(&mut body);
    assert_eq!(body["thinking"]["type"], "disabled");
    assert!(body.get("reasoning_effort").is_none());
    assert_eq!(
        ThinkingSwitch::for_url("https://api.z.ai/api/paas/v4"),
        ThinkingSwitch::ThinkingType
    );

    let mut body = serde_json::json!({ "model": "x", "reasoning_effort": "none" });
    ThinkingSwitch::for_url("https://api.deepseek.com").disable(&mut body);
    assert_eq!(body["reasoning_effort"], "none");
    assert!(body.get("thinking").is_none());
    assert_eq!(
        ThinkingSwitch::for_url("https://example.com/bigmodel.cn"),
        ThinkingSwitch::ReasoningEffort
    );
}

#[test]
fn opencode_is_recognized_by_host_only() {
    assert!(is_opencode("https://opencode.ai/zen/go/v1"));
    assert!(is_opencode("https://OpenCode.ai/zen/v1/"));
    assert!(is_opencode("https://api.opencode.ai/v1"));
    assert!(!is_opencode("https://api.deepseek.com"));
    assert!(!is_opencode("https://example.com/opencode.ai"));
    assert!(!is_opencode("not a url"));
}

#[test]
fn session_id_is_stable_within_the_process() {
    assert_eq!(*SESSION_ID, *SESSION_ID);
    assert_eq!(SESSION_ID.len(), 36);
}

#[test]
fn opencode_client_sends_the_session_header() {
    assert_eq!(
        header_seen_by_server(http_client("https://opencode.ai/zen/go/v1")),
        Some(SESSION_ID.clone())
    );
    assert_eq!(
        header_seen_by_server(http_client("https://api.deepseek.com")),
        None
    );
}

#[test]
fn cloned_clients_share_monotonic_reply_format_cache() {
    let client = ChatClient::new(&PredictConfig::default(), "key".to_owned());
    let peer = client.clone();
    assert_eq!(
        peer.remember_reply_format(ReplyFormat::Unconstrained),
        ReplyFormat::Unconstrained
    );
    assert_eq!(
        client.remember_reply_format(ReplyFormat::JsonSchema),
        ReplyFormat::Unconstrained
    );
    let mut body = serde_json::json!({ "model": "x" });
    let schema = ReplySchema::new(
        "cached",
        serde_json::json!({
            "type": "object",
            "properties": {},
            "required": [],
            "additionalProperties": false
        }),
    );
    assert_eq!(
        client.sync_reply_format(ReplyFormat::JsonObject, &mut body, &schema),
        ReplyFormat::Unconstrained
    );
    assert!(body.get("response_format").is_none());
}

fn thinking_error(message: &str) -> async_openai::error::OpenAIError {
    thinking_error_with_status(reqwest::StatusCode::BAD_REQUEST, message)
}

fn thinking_error_with_status(
    status: reqwest::StatusCode,
    message: &str,
) -> async_openai::error::OpenAIError {
    async_openai::error::OpenAIError::ApiError(async_openai::error::ApiErrorResponse {
        status_code: status,
        api_error: async_openai::error::ApiError {
            message: message.to_owned(),
            r#type: None,
            param: None,
            code: None,
            misalignment: None,
        },
    })
}

fn header_seen_by_server(client: reqwest::Client) -> Option<String> {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut header = None;
        for line in BufReader::new(&stream).lines() {
            let line = line.unwrap();
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case(OPENCODE_SESSION_HEADER)
            {
                header = Some(value.trim().to_owned());
            }
        }
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
            .unwrap();
        header
    });
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async { client.get(&url).send().await.unwrap() });
    server.join().unwrap()
}
