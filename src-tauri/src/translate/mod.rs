//! 翻译层。加一个新引擎 = 新建一个文件实现 [`Translator`]，再在 [`Engines::new`] 里登记。
//! 用哪个由配置 `translator`（引擎 id）决定，其他代码不用改。

mod microsoft;

use std::fmt;

use async_trait::async_trait;

use crate::core::language::Lang;

/// 单次翻译的长度上限（字符）。小窗里也读不了更长的，还能避免误把整份日志发出去。
const MAX_CHARS: usize = 20_000;

pub fn fits(text: &str) -> bool {
    text.chars().count() <= MAX_CHARS
}

#[async_trait]
pub trait Translator: Send + Sync {
    /// 存进配置和数据库的标识，定下来就不能改。
    fn id(&self) -> &'static str;
    /// 显示给用户的名字。原文会发给谁，界面上要写清楚。
    fn name(&self) -> &'static str;
    /// 原文语言由引擎自己识别；换行要原样保留。
    async fn translate(&self, text: &str, target: Lang) -> Result<String, Error>;
}

/// 各引擎的错误统一成这几类，界面文案只写一份。
#[derive(Debug)]
pub enum Error {
    TooLong,
    Network(String),
    RateLimited,
    Service(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::TooLong => write!(f, "文字太长，一次最多翻译 {MAX_CHARS} 个字符"),
            Error::Network(_) => write!(f, "连不上翻译服务，请检查网络后重试"),
            Error::RateLimited => write!(f, "请求太频繁，请稍后重试"),
            Error::Service(detail) => write!(f, "翻译服务出错：{detail}"),
        }
    }
}

impl From<reqwest::Error> for Error {
    fn from(err: reqwest::Error) -> Self {
        if err.is_decode() {
            Error::Service("返回内容无法识别".to_owned())
        } else {
            Error::Network(format!("{:#}", anyhow::Error::from(err)))
        }
    }
}

/// 各引擎共用的 HTTP 客户端。必须带 User-Agent：reqwest 默认不发，微软接口会直接返回 400。
fn http_client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("PasteLingo/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(15))
        .build()
}

/// 所有可用的引擎。
pub struct Engines(Vec<Box<dyn Translator>>);

impl Engines {
    pub fn new() -> anyhow::Result<Self> {
        let http = http_client()?;
        Ok(Self(vec![Box::new(microsoft::Microsoft::new(http))]))
    }

    /// 按 id 找引擎，配置里写错或引擎已下线时用第一个。
    pub fn pick(&self, id: &str) -> &dyn Translator {
        let engine = self.0.iter().find(|e| e.id() == id).unwrap_or(&self.0[0]);
        engine.as_ref()
    }

    pub async fn translate(&self, id: &str, text: &str, target: Lang) -> Result<String, Error> {
        if !fits(text) {
            return Err(Error::TooLong);
        }
        self.pick(id).translate(text, target).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo;

    #[async_trait]
    impl Translator for Echo {
        fn id(&self) -> &'static str {
            "echo"
        }
        fn name(&self) -> &'static str {
            "回声"
        }
        async fn translate(&self, text: &str, target: Lang) -> Result<String, Error> {
            Ok(format!("{}:{text}", target.id()))
        }
    }

    #[test]
    fn picks_by_id_and_falls_back_to_first() {
        let mut engines = Engines::new().unwrap();
        engines.0.push(Box::new(Echo));
        assert_eq!(engines.pick("echo").name(), "回声");
        assert_eq!(engines.pick("gone").id(), "microsoft");
        let run =
            |text: &str| tauri::async_runtime::block_on(engines.translate("echo", text, Lang::En));
        assert_eq!(run("a").unwrap(), "en:a");
        assert!(matches!(
            run(&"字".repeat(MAX_CHARS + 1)),
            Err(Error::TooLong)
        ));
    }
}
