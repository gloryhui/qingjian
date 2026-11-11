//! 非兼容故障不重试，思考参数只对明确的禁关闭语义降级。

use qingjian_predict::PredictError;
use serde_json::json;

use super::helpers::{MockReply, api_error, connection, with_server};

#[test]
fn authentication_rate_limit_balance_and_server_errors_are_not_retried() {
    for (status, code) in [
        (401, "invalid_api_key"),
        (429, "rate_limit_exceeded"),
        (402, "insufficient_quota"),
        (500, "server_error"),
    ] {
        let error = api_error(
            status,
            "Unsupported parameter: temperature (but this is not the request's primary failure)",
            Some("temperature"),
            code,
        );
        let (result, calls) = with_server(vec![error], 1000, connection);
        assert!(result.is_err(), "status={status}");
        assert_eq!(calls.len(), 1, "status={status}");
        assert_eq!(calls[0]["temperature"], 0.3);
    }
}

#[test]
fn network_errors_are_not_retried() {
    let disconnect = MockReply::new(200, json!({})).disconnect();
    let (result, calls) = with_server(vec![disconnect], 1000, connection);
    assert!(result.is_err());
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["temperature"], 0.3);
}

#[test]
fn unrelated_validation_errors_are_not_retried() {
    for error in [
        api_error(
            400,
            "max_tokens must be less than remaining context",
            Some("max_tokens"),
            "invalid_value",
        ),
        api_error(
            400,
            "unsupported model",
            Some("model"),
            "unsupported_parameter",
        ),
        api_error(
            400,
            "request could not be validated",
            None,
            "invalid_request_error",
        ),
        api_error(
            400,
            "Unsupported parameter: custom_temperature",
            None,
            "unsupported_parameter",
        ),
    ] {
        let (result, calls) = with_server(vec![error], 1000, connection);
        assert!(result.is_err());
        assert_eq!(calls.len(), 1);
    }
}

#[test]
fn thinking_words_in_auth_balance_and_unrelated_errors_do_not_drop_thinking_parameters() {
    for (status, message) in [
        (
            401,
            "Always thinking models cannot disable reasoning; invalid key",
        ),
        (
            402,
            "Always thinking models cannot disable reasoning; balance insufficient",
        ),
        (400, "思考模型余额不足"),
        (400, "thinking budget exhausted"),
    ] {
        let error = MockReply::new(
            status,
            json!({"error": {
                "message": message,
                "type": "invalid_request_error",
                "param": null,
                "code": "request_failed"
            }}),
        );
        let (result, calls) = with_server(vec![error], 1000, connection);
        assert!(result.is_err(), "status={status}, message={message}");
        assert_eq!(calls.len(), 1, "status={status}, message={message}");
        assert_eq!(calls[0]["reasoning_effort"], "none");
    }
}

#[test]
fn explicit_always_thinking_error_removes_both_thinking_parameters_once() {
    let error = api_error(
        400,
        "该模型始终思考，不支持关闭思考",
        None,
        "model_does_not_support_disabling_thinking",
    );
    let (result, calls) = with_server(
        vec![error, super::helpers::success(r#"{"ok":true}"#)],
        1000,
        connection,
    );
    result.unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0]["reasoning_effort"], "none");
    assert!(calls[1].get("reasoning_effort").is_none());
    assert_eq!(calls[1]["temperature"], 0.3);
    assert_eq!(calls[1]["max_tokens"], 32);
}

#[test]
fn timeout_has_the_configured_duration() {
    let (result, calls) = with_server(
        vec![
            super::helpers::success(r#"{"ok":true}"#)
                .delayed(std::time::Duration::from_millis(500)),
        ],
        50,
        connection,
    );
    assert!(matches!(result, Err(PredictError::Timeout(50))));
    assert_eq!(calls.len(), 1);
}
