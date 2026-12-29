//! DeepSeek：官方开放平台，用户自己申请 API Key，按量收费，国内可直连。

use reqwest::StatusCode;

use super::chat::{Failed, FailureDetail, Service};
use super::{Error, Model};

pub static SERVICE: Service = Service {
    id: "deepseek",
    name: "DeepSeek",
    description: "按量收费，需要自己的 API Key",
    endpoint: "https://api.deepseek.com/chat/completions",
    key_url: "https://platform.deepseek.com/api_keys",
    // 2026-12 核对：https://api-docs.deepseek.com/zh-cn/quick_start/pricing
    models: &[
        Model {
            id: "deepseek-flash",
            note: "收费，低价，推荐",
        },
        Model {
            id: "deepseek-v4-pro",
            note: "收费，更贵",
        },
    ],
    classify,
};

/// 各状态码的含义见 https://api-docs.deepseek.com/zh-cn/quick_start/error_codes
fn classify(status: StatusCode, detail: Option<FailureDetail>) -> Failed {
    let message = detail.map_or_else(|| format!("HTTP {}", status.as_u16()), |d| d.message);
    match status.as_u16() {
        400 | 422 => Failed::BadParameter(message),
        402 => Error::Service("账号余额不足，请到 DeepSeek 开放平台充值".to_owned()).into(),
        429 => Error::RateLimited.into(),
        500 | 503 => Error::Service("服务器繁忙，请稍后重试".to_owned()).into(),
        _ => Error::Service(message).into(),
    }
}
