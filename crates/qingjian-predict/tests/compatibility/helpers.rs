//! 有界本地模拟接口与三个公共请求入口。

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use qingjian_core::{
    FilledGloss, GlossFiller, Language, Prediction, PredictionKind, PredictionRequest, Predictor,
};
use qingjian_predict::{
    CloudGlossFiller, CloudPredictor, ConnectionTest, PredictConfig, PredictError,
};
use serde_json::{Value, json};

#[derive(Clone)]
pub struct MockReply {
    pub status: u16,
    pub body: Value,
    pub delay: Duration,
    pub disconnect: bool,
}

impl MockReply {
    pub fn new(status: u16, body: Value) -> Self {
        Self {
            status,
            body,
            delay: Duration::ZERO,
            disconnect: false,
        }
    }

    pub fn delayed(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    pub fn disconnect(mut self) -> Self {
        self.disconnect = true;
        self
    }
}

pub fn success(content: &str) -> MockReply {
    MockReply::new(
        200,
        json!({
            "id": "compat-test",
            "object": "chat.completion",
            "created": 0,
            "model": "mock",
            "choices": [{
                "index": 0,
                "finish_reason": "stop",
                "message": {"role": "assistant", "content": content}
            }]
        }),
    )
}

pub fn api_error(status: u16, message: &str, param: Option<&str>, code: &str) -> MockReply {
    MockReply::new(
        status,
        json!({"error": {
            "message": message,
            "type": "invalid_request_error",
            "param": param,
            "code": code
        }}),
    )
}

pub fn rejection(parameter: &str) -> MockReply {
    api_error(
        400,
        &format!("Unsupported parameter: '{parameter}' is not supported with this model."),
        Some(parameter),
        "unsupported_parameter",
    )
}

pub fn format_rejection() -> MockReply {
    MockReply::new(
        400,
        json!({"error": "'response_format.type' must be 'json_schema' or 'text'"}),
    )
}

pub fn connection(config: &PredictConfig) -> Result<(), PredictError> {
    let test = ConnectionTest::start(config)?;
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(result) = test.poll() {
            return result.map(|_| ());
        }
        assert!(Instant::now() < deadline, "connection test timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub fn prediction(predictor: &mut CloudPredictor, sequence: u64) -> Prediction {
    predictor.submit(PredictionRequest {
        sequence,
        kind: PredictionKind::Compose,
        before: format!("context-{sequence}"),
        after: String::new(),
        pinyin: "ni'hao".to_owned(),
        letters: "nihao".to_owned(),
        syllables: 2,
        candidates: Vec::new(),
        guess: String::new(),
        max_items: 2,
        want_sentence: true,
        text: String::new(),
        target_language: String::new(),
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(reply) = predictor.poll() {
            assert_eq!(reply.sequence, sequence);
            return reply;
        }
        assert!(
            Instant::now() < deadline,
            "public predictor returned no result"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub fn gloss(config: &PredictConfig, word: &str) -> FilledGloss {
    let mut filler = CloudGlossFiller::new(config).unwrap();
    filler.request(Language::English, word);
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        if let Some(result) = filler.poll().into_iter().next() {
            return result;
        }
        assert!(Instant::now() < deadline, "gloss filler returned no result");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn with_server<R>(
    replies: Vec<MockReply>,
    timeout_ms: u64,
    test: impl FnOnce(&PredictConfig) -> R,
) -> (R, Vec<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let config = PredictConfig {
        base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
        model: "unlisted-model".to_owned(),
        api_key: Some("test-only-key".to_owned()),
        timeout_ms,
        debounce_ms: 0,
        ..PredictConfig::default()
    };
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = Arc::clone(&stop);
    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(12);
        let mut replies = replies.into_iter();
        let mut calls = Vec::new();
        while !stopping.load(Ordering::Relaxed) && Instant::now() < deadline {
            let (mut stream, _) = match listener.accept() {
                Ok(connection) => connection,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                }
                Err(error) => panic!("accept: {error}"),
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let Ok(body) = read_request(&mut stream) else {
                continue;
            };
            calls.push(serde_json::from_slice(&body).unwrap());
            let reply = replies.next().unwrap_or_else(|| {
                api_error(500, "unexpected extra request", None, "unexpected_request")
            });
            if !wait_or_stop(reply.delay, &stopping) {
                continue;
            }
            if reply.disconnect {
                continue;
            }
            let body = reply.body.to_string();
            let response = format!(
                "HTTP/1.1 {} Test\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                reply.status,
                body.len(),
                body
            );
            if stream.write_all(response.as_bytes()).is_err() {
                continue;
            }
        }
        calls
    });
    let result = catch_unwind(AssertUnwindSafe(|| test(&config)));
    stop.store(true, Ordering::Relaxed);
    let calls = server.join().unwrap();
    match result {
        Ok(value) => (value, calls),
        Err(panic) => resume_unwind(panic),
    }
}

fn read_request(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut reader = BufReader::new(stream);
    let mut first_line = String::new();
    reader.read_line(&mut first_line)?;
    if first_line.is_empty() {
        return Ok(Vec::new());
    }
    assert_eq!(first_line, "POST /v1/chat/completions HTTP/1.1\r\n");
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        if line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(body)
}

fn wait_or_stop(delay: Duration, stop: &AtomicBool) -> bool {
    let deadline = Instant::now() + delay;
    while Instant::now() < deadline {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        std::thread::sleep(
            deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(10)),
        );
    }
    true
}
