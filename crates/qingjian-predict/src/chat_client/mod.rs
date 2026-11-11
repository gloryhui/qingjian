//! OpenAI 兼容聊天客户端：请求、接口能力降级与回复解析。

mod parameters;
mod service;
mod thinking;

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use async_openai::Client;
use async_openai::config::OpenAIConfig;
use async_openai::types::chat::{
    ChatCompletionRequestMessage, ChatCompletionRequestSystemMessage,
    ChatCompletionRequestUserMessage, CreateChatCompletionRequestArgs,
    CreateChatCompletionResponse, FinishReason, ReasoningEffort,
};
use qingjian_core::PredictionRequest;
use reqwest::header::{HeaderMap, HeaderValue};

use crate::config::PredictConfig;
use crate::error::PredictError;
use crate::prompt::{self, Reply};
use crate::reply::{self, ReplyFormat, ReplySchema};
use parameters::RequestParameters;
use service::CompatibilityService;
use thinking::ThinkingSwitch;

/// 联想回复的 token 上限：几条短句足够，防止模型长篇大论。
const MAX_TOKENS: u32 = 200;

/// 采样温度：联想要稳，不要花。
const TEMPERATURE: f32 = 0.3;

/// 单次聊天最多发几个 HTTP 请求。能力只单向降级，正常不会接近这个上限。
const MAX_CHAT_ATTEMPTS: usize = 8;

/// OpenCode Zen / Go 自 2026-09-06 起要求每个请求带这个头，值是同一会话内稳定的 ID，
/// 他们靠它把同一会话路由到同一上游复用 prompt 缓存，缺了直接 400。
const OPENCODE_SESSION_HEADER: &str = "x-opencode-session";

/// 本进程的会话 ID：输入法没有「会话」概念，一个进程算一个，进程内所有客户端共用。
static SESSION_ID: LazyLock<String> = LazyLock::new(|| uuid::Uuid::new_v4().to_string());

/// OpenAI 兼容聊天接口的封装：一个请求进、若干联想条目出。
#[derive(Clone)]
pub struct ChatClient {
    /// 底层客户端。
    client: Client<OpenAIConfig>,

    /// 模型名。
    model: String,

    /// 整个请求（含所有兼容降级重试）的总超时。
    timeout: Duration,

    /// 推理强度；`None` 表示不发这个参数。
    reasoning_effort: Option<ReasoningEffort>,

    /// 接口关思考用的是哪种参数（按接口地址定）。
    thinking_switch: ThinkingSwitch,

    /// 回复格式降到了哪一级：接口拒过一次就记住。
    reply_format: Arc<AtomicU8>,

    /// 这个客户端已被接口明确拒绝的可选参数。
    parameters: Arc<RequestParameters>,
}

impl ChatClient {
    pub fn new(config: &PredictConfig, api_key: String) -> Self {
        let openai = OpenAIConfig::new()
            .with_api_base(config.base_url.trim_end_matches('/'))
            .with_api_key(api_key);
        Self {
            client: Client::with_config(openai)
                .with_http_service(CompatibilityService::new(http_client(&config.base_url))),
            model: config.model.clone(),
            timeout: Duration::from_millis(config.timeout_ms),
            reasoning_effort: parse_reasoning_effort(&config.reasoning_effort),
            thinking_switch: ThinkingSwitch::for_url(&config.base_url),
            reply_format: Arc::new(AtomicU8::new(ReplyFormat::JsonObject.index())),
            parameters: Arc::default(),
        }
    }

    pub async fn complete(&self, request: &PredictionRequest) -> Result<Reply, PredictError> {
        let user = prompt::user_prompt(request);
        tracing::debug!(sequence = request.sequence, %user, "联想请求");
        let content = self
            .chat(
                prompt::system_prompt(request),
                &user,
                MAX_TOKENS,
                &prompt::reply_schema(request),
            )
            .await?;
        Ok(prompt::parse_reply(&content, request))
    }

    /// 一问一答：系统提示 + 用户消息，要 `schema` 形状的 JSON 对象，返回正文。
    /// 联想、释义兜底和连接测试共用同一套格式与参数兼容缓存。
    pub async fn chat(
        &self,
        system: &str,
        user: &str,
        max_tokens: u32,
        schema: &ReplySchema,
    ) -> Result<String, PredictError> {
        let timeout = self.timeout;
        tokio::time::timeout(
            timeout,
            self.chat_with_fallback(system, user, max_tokens, schema),
        )
        .await
        .map_err(|_| PredictError::Timeout(timeout.as_millis() as u64))?
    }

    async fn chat_with_fallback(
        &self,
        system: &str,
        user: &str,
        max_tokens: u32,
        schema: &ReplySchema,
    ) -> Result<String, PredictError> {
        let mut format = ReplyFormat::from_index(self.reply_format.load(Ordering::Relaxed));
        let mut body = self.request_body(system, user, max_tokens)?;
        format.apply(&mut body, schema);

        let mut attempts = 0;
        let raw = loop {
            format = self.sync_reply_format(format, &mut body, schema);
            attempts += 1;
            match self.send(&body).await {
                Ok(raw) => break raw,
                Err(PredictError::Api(error)) => {
                    if attempts >= MAX_CHAT_ATTEMPTS {
                        return Err(PredictError::Api(error));
                    }
                    if self.parameters.reject(&error, &mut body) {
                        tracing::info!(
                            model = %self.model,
                            error = %error,
                            "接口拒绝可选参数，按缓存能力降级重试"
                        );
                        continue;
                    }
                    if rejects_thinking_control(&error) && strip_thinking_params(&mut body) {
                        self.parameters.disable_thinking();
                        tracing::info!(
                            model = %self.model,
                            error = %error,
                            "模型拒绝关思考，去掉该参数重试"
                        );
                        continue;
                    }
                    if format.fallback().is_some() && reply::rejects_reply_format(&error) {
                        let next = format.fallback().unwrap_or(format);
                        tracing::info!(
                            model = %self.model,
                            error = %error,
                            from = ?format,
                            to = ?next,
                            "接口不认这种回复格式，降一级重试"
                        );
                        format = self.remember_reply_format(next);
                        format.apply(&mut body, schema);
                        continue;
                    }
                    return Err(PredictError::Api(error));
                }
                Err(error) => return Err(error),
            }
        };
        self.parse_content(raw)
    }

    /// 同步同客户端克隆共享的最新能力；并发请求可能已经降到更宽松的级别。
    fn sync_reply_format(
        &self,
        current: ReplyFormat,
        body: &mut serde_json::Value,
        schema: &ReplySchema,
    ) -> ReplyFormat {
        let cached = ReplyFormat::from_index(self.reply_format.load(Ordering::Relaxed));
        if cached.index() <= current.index() {
            return current;
        }
        cached.apply(body, schema);
        cached
    }

    /// 能力只向下降级；并发线程不能把已记住的 Unconstrained 写回 JsonSchema。
    fn remember_reply_format(&self, next: ReplyFormat) -> ReplyFormat {
        let index = self.reply_format.fetch_max(next.index(), Ordering::Relaxed);
        ReplyFormat::from_index(index.max(next.index()))
    }

    /// 组请求体：类型化参数先构建成 JSON，再修温度精度、按接口改写关思考参数。
    fn request_body(
        &self,
        system: &str,
        user: &str,
        max_tokens: u32,
    ) -> Result<serde_json::Value, PredictError> {
        let messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessage::from(system).into(),
            ChatCompletionRequestUserMessage::from(user).into(),
        ];
        let mut args = CreateChatCompletionRequestArgs::default();
        args.model(&self.model)
            .messages(messages)
            .max_tokens(max_tokens)
            .temperature(TEMPERATURE);
        if let Some(effort) = self.reasoning_effort.clone() {
            args.reasoning_effort(effort);
        }
        let mut body = serde_json::to_value(args.build()?)?;
        quantize_temperature(&mut body);
        if matches!(self.reasoning_effort, Some(ReasoningEffort::None)) {
            self.thinking_switch.disable(&mut body);
        }
        self.parameters.apply(&mut body);
        Ok(body)
    }

    /// 发一次请求，返回原始 JSON。总超时由 [`chat`](Self::chat) 包住整个降级循环。
    async fn send(&self, body: &serde_json::Value) -> Result<serde_json::Value, PredictError> {
        self.client
            .chat()
            .create_byot(body.clone())
            .await
            .map_err(PredictError::from)
    }

    /// 从原始响应里取正文；空正文时把原始响应记进日志，方便排查思考占满预算、模型名不对这类问题。
    fn parse_content(&self, raw: serde_json::Value) -> Result<String, PredictError> {
        let response = chat_response(raw.clone())?;
        let cut_off = response
            .choices
            .iter()
            .any(|choice| choice.finish_reason == Some(FinishReason::Length));
        let content = response
            .choices
            .into_iter()
            .inspect(
                |choice| tracing::debug!(finish_reason = ?choice.finish_reason, "联想回复结束原因"),
            )
            .find_map(|choice| choice.message.content.filter(|c| !c.trim().is_empty()))
            .ok_or_else(|| {
                tracing::warn!(model = %self.model, response = %truncated(&raw), "接口回复里没有正文");
                if cut_off {
                    PredictError::BudgetExhausted
                } else {
                    PredictError::EmptyReply
                }
            })?;
        tracing::debug!(%content, "模型回复");
        Ok(reply::unfenced(&content).to_owned())
    }
}

/// 原始响应解析成 async-openai 的类型。`service_tier` 取正文用不着，各家写法却不一（有的服务回 `"asap"`），
/// 那边是封闭枚举，认不得就整条解析失败，先去掉。
fn chat_response(
    mut raw: serde_json::Value,
) -> Result<CreateChatCompletionResponse, serde_json::Error> {
    if let Some(object) = raw.as_object_mut() {
        object.remove("service_tier");
    }
    serde_json::from_value(raw)
}

/// 日志里的原始响应最多留这么多字符。
const LOGGED_RESPONSE_CHARS: usize = 2000;

fn truncated(response: &serde_json::Value) -> String {
    let text = response.to_string();
    match text.char_indices().nth(LOGGED_RESPONSE_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

fn host_of(base_url: &str) -> Option<String> {
    reqwest::Url::parse(base_url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
}

/// 请求体里的温度修成两位小数。f32 一进 `serde_json::Value` 就按 f64 存，会带上精度尾巴
/// （0.3 → 0.300000011920929），智谱这类限制两位小数的接口直接 400（code 1210）。
/// 各家接口都不拒绝合法值的两位小数表示，统一修无副作用。
fn quantize_temperature(body: &mut serde_json::Value) {
    let Some(fields) = body.as_object_mut() else {
        return;
    };
    let Some(t) = fields.get("temperature").and_then(|v| v.as_f64()) else {
        return;
    };
    let rounded = (t * 100.0).round() / 100.0;
    fields.insert(
        "temperature".to_owned(),
        serde_json::Number::from_f64(rounded).into(),
    );
}

/// 去掉请求里所有关思考参数，交给模型默认行为。返回是否真去掉了什么。
fn strip_thinking_params(body: &mut serde_json::Value) -> bool {
    body.as_object_mut().is_some_and(|fields| {
        let effort = fields.remove("reasoning_effort").is_some();
        let thinking = fields.remove("thinking").is_some();
        effort || thinking
    })
}

/// 报错是不是「模型始终思考，不支持关闭」类：去掉关思考参数重试或许能通。
/// 智谱的报错是中文（「该模型始终思考，不支持关闭思考」），z.ai 国际站可能给英文；温度之类的 1210 不能误伤。
fn rejects_thinking_control(error: &async_openai::error::OpenAIError) -> bool {
    let async_openai::error::OpenAIError::ApiError(response) = error else {
        return false;
    };
    if !matches!(
        response.status_code,
        reqwest::StatusCode::BAD_REQUEST | reqwest::StatusCode::UNPROCESSABLE_ENTITY
    ) {
        return false;
    }
    let message = &response.api_error.message;
    let lower = message.to_lowercase();
    message.contains("始终思考")
        || message.contains("不支持关闭思考")
        || lower.contains("always think")
        || lower.contains("always-thinking")
        || (message.contains("思考")
            && (message.contains("无法关闭") || message.contains("不能关闭")))
        || (lower.contains("think")
            && (lower.contains("cannot disable") || lower.contains("can't disable")))
}

/// 按接口地址决定 HTTP 客户端：OpenCode 带上它要求的会话头，其他服务用默认客户端。
/// 头装不上（理论上不会）就退回默认客户端，请求照发，让服务端的报错说明问题。
fn http_client(base_url: &str) -> reqwest::Client {
    if !is_opencode(base_url) {
        return reqwest::Client::new();
    }
    let Ok(value) = HeaderValue::from_str(&SESSION_ID) else {
        return reqwest::Client::new();
    };
    let mut headers = HeaderMap::new();
    headers.insert(OPENCODE_SESSION_HEADER, value);
    reqwest::Client::builder()
        .default_headers(headers)
        .build()
        .unwrap_or_default()
}

/// 接口地址是否指向 OpenCode（`opencode.ai` 及其子域）。
fn is_opencode(base_url: &str) -> bool {
    host_of(base_url).is_some_and(|host| host == "opencode.ai" || host.ends_with(".opencode.ai"))
}

/// 配置里的推理强度字符串转成接口枚举；留空不发，认不得的值当留空并记一条警告。
fn parse_reasoning_effort(value: &str) -> Option<ReasoningEffort> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" => None,
        "none" => Some(ReasoningEffort::None),
        "minimal" => Some(ReasoningEffort::Minimal),
        "low" => Some(ReasoningEffort::Low),
        "medium" => Some(ReasoningEffort::Medium),
        "high" => Some(ReasoningEffort::High),
        "xhigh" => Some(ReasoningEffort::Xhigh),
        other => {
            tracing::warn!(value = other, "reasoning_effort 不认识，不发这个参数");
            None
        }
    }
}

#[cfg(test)]
mod tests;
