//! 在 SDK 解析响应前规范化非 2xx 错误体，确保后续兼容判定始终拿得到 HTTP 状态。

use std::future::Future;
use std::pin::Pin;

use async_openai::error::{ApiError, ApiErrorResponse, OpenAIError, WrappedError};
use async_openai::middleware::{HttpRequestFactory, ReqwestService};
use reqwest::Response;
use tower::Service;

type ServiceFuture = Pin<Box<dyn Future<Output = Result<Response, OpenAIError>> + Send + 'static>>;

/// 不叠加 SDK 默认重试，并把非标准错误体统一成带状态码的 [`OpenAIError::ApiError`]。
#[derive(Clone)]
pub(super) struct CompatibilityService {
    inner: ReqwestService,
}

impl CompatibilityService {
    pub fn new(client: reqwest::Client) -> Self {
        Self {
            inner: ReqwestService::new(client),
        }
    }
}

impl Service<HttpRequestFactory> for CompatibilityService {
    type Response = Response;
    type Error = OpenAIError;
    type Future = ServiceFuture;

    fn poll_ready(
        &mut self,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(context)
    }

    fn call(&mut self, request: HttpRequestFactory) -> Self::Future {
        let mut inner = self.inner.clone();
        Box::pin(async move {
            let response = inner.call(request).await?;
            if response.status().is_success() {
                return Ok(response);
            }
            normalize_error(response).await
        })
    }
}

async fn normalize_error(response: Response) -> Result<Response, OpenAIError> {
    let status_code = response.status();
    let body = response.text().await?;
    let api_error = serde_json::from_str::<WrappedError>(&body)
        .map(|wrapped| wrapped.error)
        .unwrap_or_else(|_| ApiError {
            message: if body.trim().is_empty() {
                status_code
                    .canonical_reason()
                    .unwrap_or("HTTP request failed")
                    .to_owned()
            } else {
                body
            },
            r#type: Some("http_error".to_owned()),
            param: None,
            code: Some(format!("http_status_{}", status_code.as_u16())),
            misalignment: None,
        });
    Err(OpenAIError::ApiError(ApiErrorResponse {
        status_code,
        api_error,
    }))
}
