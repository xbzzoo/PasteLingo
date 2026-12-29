//! 智谱 GLM：官方开放平台，用户自己申请 API Key、自己选模型，国内可直连。

use reqwest::StatusCode;

use super::chat::{Failed, FailureDetail, Service};
use super::{Error, Model};

pub static SERVICE: Service = Service {
    id: "glm",
    name: "智谱 GLM",
    description: "有免费模型，需要自己的 API Key",
    endpoint: "https://open.bigmodel.cn/api/paas/v4/chat/completions",
    key_url: "https://bigmodel.cn/usercenter/proj-mgmt/apikeys",
    // 是否收费以官方价格页为准（2026-12 核对）：https://docs.bigmodel.cn/cn/guide/start/pricing
    models: &[
        Model {
            id: "glm-4.7-flash",
            note: "免费，推荐",
        },
        Model {
            id: "glm-4-flash-250414",
            note: "免费，旧版",
        },
        Model {
            id: "glm-4.7-flashx",
            note: "收费，低价",
        },
        Model {
            id: "glm-4.7",
            note: "收费",
        },
        Model {
            id: "glm-5.3-flash",
            note: "收费，会先思考",
        },
        Model {
            id: "glm-5.3-flashx",
            note: "收费，会先思考",
        },
        Model {
            id: "glm-5.4",
            note: "收费，旗舰，会先思考",
        },
    ],
    classify,
};

/// 429 不都是太频繁，欠费、额度用完也是它，要看业务码。
fn classify(status: StatusCode, detail: Option<FailureDetail>) -> Failed {
    let Some(FailureDetail { code, message }) = detail else {
        return match status {
            StatusCode::TOO_MANY_REQUESTS => Error::RateLimited.into(),
            _ => Error::Service(format!("HTTP {}", status.as_u16())).into(),
        };
    };
    match code.as_deref() {
        Some("1302" | "1305") => Error::RateLimited.into(),
        Some("1210" | "1213" | "1214" | "1215") => Failed::BadParameter(message),
        _ => Error::Service(message).into(),
    }
}
