//! 回复格式按 json_object → json_schema → 无约束逐级降级并缓存。

use std::time::Instant;

use qingjian_predict::{CloudPredictor, PredictError};
use serde_json::json;

use super::helpers::{
    MockReply, api_error, connection, format_rejection, prediction, success, with_server,
};

#[test]
fn format_fallbacks_are_cached_across_prediction_requests() {
    let completion = success(r#"{"words":[],"sentence":"你好"}"#);
    let ((), calls) = with_server(
        vec![
            format_rejection(),
            format_rejection(),
            completion.clone(),
            completion,
        ],
        1000,
        |config| {
            let mut predictor = CloudPredictor::new(config).unwrap();
            assert_eq!(
                prediction(&mut predictor, 1).sentence.as_deref(),
                Some("你好")
            );
            assert_eq!(
                prediction(&mut predictor, 2).sentence.as_deref(),
                Some("你好")
            );
        },
    );
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[0]["response_format"]["type"], "json_object");
    assert_eq!(calls[1]["response_format"]["type"], "json_schema");
    assert_eq!(
        calls[1]["response_format"]["json_schema"]["name"],
        "compose"
    );
    assert!(calls[2].get("response_format").is_none());
    assert!(calls[3].get("response_format").is_none());
}

#[test]
fn unconstrained_rejection_stops_instead_of_looping() {
    let (result, calls) = with_server(
        vec![format_rejection(), format_rejection(), format_rejection()],
        1000,
        connection,
    );
    assert!(result.is_err());
    assert_eq!(calls.len(), 3);
    assert!(calls[2].get("response_format").is_none());
}

#[test]
fn nonstandard_auth_rate_and_balance_bodies_with_format_words_are_not_retried() {
    for status in [401, 429, 402] {
        let error = MockReply::new(
            status,
            json!({"error": format!(
                "authentication, rate limit or balance failed; response_format is not supported ({status})"
            )}),
        );
        let (result, calls) = with_server(vec![error], 1000, connection);
        assert!(result.is_err(), "status={status}");
        assert_eq!(calls.len(), 1, "status={status}");
        assert_eq!(calls[0]["response_format"]["type"], "json_object");
    }
}

#[test]
fn one_total_timeout_covers_every_format_retry() {
    let timeout_ms = 600;
    let started = Instant::now();
    let (result, calls) = with_server(
        vec![
            format_rejection().delayed(std::time::Duration::from_millis(400)),
            success(r#"{"ok":true}"#).delayed(std::time::Duration::from_millis(1200)),
        ],
        timeout_ms,
        connection,
    );
    let elapsed = started.elapsed();
    assert!(matches!(result, Err(PredictError::Timeout(ms)) if ms == timeout_ms));
    assert_eq!(calls.len(), 2);
    assert!(
        elapsed < std::time::Duration::from_millis(900),
        "elapsed={elapsed:?}; each retry must share one total timeout"
    );
}

#[test]
fn format_words_in_server_errors_do_not_downgrade() {
    let error = api_error(
        500,
        "response_format is not supported because the server failed",
        None,
        "server_error",
    );
    let (result, calls) = with_server(vec![error], 1000, connection);
    assert!(result.is_err());
    assert_eq!(calls.len(), 1);
}
