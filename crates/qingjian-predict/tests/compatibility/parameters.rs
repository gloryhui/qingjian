//! 可选参数只在接口明确拒绝时降级，结果由同一客户端记住。

use qingjian_predict::CloudPredictor;

use super::helpers::{api_error, connection, prediction, rejection, success, with_server};

#[test]
fn supported_parameters_are_not_changed_by_the_model_name() {
    for model in ["gpt-6.1-sol", "vendor/unlisted-model"] {
        let (result, calls) = with_server(vec![success(r#"{"ok":true}"#)], 1000, |config| {
            let mut config = config.clone();
            config.model = model.to_owned();
            connection(&config)
        });
        result.unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0]["model"], model);
        assert_eq!(calls[0]["max_tokens"], 32);
        assert_eq!(calls[0]["temperature"], 0.3);
        assert_eq!(calls[0]["reasoning_effort"], "none");
        assert!(calls[0].get("max_completion_tokens").is_none());
    }
}

#[test]
fn prediction_learns_each_parameter_rejection_and_reuses_the_result() {
    let reasoning = api_error(
        400,
        "Invalid option: expected one of low, medium, high",
        Some("reasoning_effort"),
        "invalid_value",
    );
    let completion = success(r#"{"words":[],"sentence":"你好"}"#);
    let ((), calls) = with_server(
        vec![
            rejection("max_tokens"),
            rejection("temperature"),
            reasoning,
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
    assert_eq!(calls.len(), 5);
    assert_eq!(calls[0]["max_tokens"], 200);
    assert_eq!(calls[0]["temperature"], 0.3);
    assert_eq!(calls[0]["reasoning_effort"], "none");
    for body in &calls[1..] {
        assert!(body.get("max_tokens").is_none());
        assert_eq!(body["max_completion_tokens"], 4296);
        assert_eq!(body["response_format"]["type"], "json_object");
    }
    assert_eq!(calls[1]["temperature"], 0.3);
    assert_eq!(calls[2]["reasoning_effort"], "none");
    for body in &calls[2..] {
        assert!(body.get("temperature").is_none());
    }
    for body in &calls[3..] {
        assert!(body.get("reasoning_effort").is_none());
    }
}

#[test]
fn unsupported_value_removes_optional_temperature_but_not_the_token_budget() {
    let temperature = api_error(
        400,
        "Unsupported value: temperature does not support 0.3; only default (1)",
        Some("temperature"),
        "unsupported_value",
    );
    let (result, calls) = with_server(
        vec![temperature, success(r#"{"ok":true}"#)],
        1000,
        connection,
    );
    result.unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0]["temperature"], 0.3);
    assert!(calls[1].get("temperature").is_none());
    assert_eq!(calls[1]["max_tokens"], 32);

    let max_tokens = api_error(
        400,
        "Unsupported value: max_tokens exceeds the remaining context",
        Some("max_tokens"),
        "unsupported_value",
    );
    let (result, calls) = with_server(vec![max_tokens], 1000, connection);
    assert!(result.is_err());
    assert_eq!(calls.len(), 1);
}

#[test]
fn structured_parameter_wins_and_multi_parameter_errors_do_not_guess() {
    let structured = api_error(
        422,
        "Unsupported temperature; reasoning_effort remains available",
        Some("temperature"),
        "unsupported_parameter",
    );
    let (result, calls) = with_server(
        vec![structured, success(r#"{"ok":true}"#)],
        1000,
        connection,
    );
    result.unwrap();
    assert_eq!(calls.len(), 2);
    assert!(calls[1].get("temperature").is_none());
    assert_eq!(calls[1]["reasoning_effort"], "none");

    let multiple = api_error(
        400,
        "Unsupported parameters: temperature and reasoning_effort",
        None,
        "unsupported_parameter",
    );
    let (result, calls) = with_server(vec![multiple], 1000, connection);
    assert!(result.is_err());
    assert_eq!(calls.len(), 1);
}

#[test]
fn repeating_the_same_rejection_stops_once_the_field_is_absent() {
    let error = rejection("temperature");
    let (result, calls) = with_server(vec![error.clone(), error], 1000, connection);
    assert!(result.is_err());
    assert_eq!(calls.len(), 2);
    assert!(calls[1].get("temperature").is_none());
    assert_eq!(calls[1]["max_tokens"], 32);
}

#[test]
fn unsupported_values_for_essential_or_unknown_fields_are_not_retried() {
    for (message, param) in [
        (
            "Unsupported value: max_tokens must be less than remaining context",
            Some("max_tokens"),
        ),
        (
            "Unsupported value: custom_temperature is not allowed",
            Some("other_parameter"),
        ),
        ("Unsupported value in request", None),
    ] {
        let error = api_error(400, message, param, "unsupported_value");
        let (result, calls) = with_server(vec![error], 1000, connection);
        assert!(result.is_err(), "message={message}");
        assert_eq!(calls.len(), 1, "message={message}");
    }
}
