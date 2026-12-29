//! 翻译层。加一个新引擎 = 新建一个文件实现 [`Translator`]，再在 [`Engines::new`] 里登记。
//! 用哪个由配置 `translator`（引擎 id）决定，其他代码不用改。

mod apple;
mod chat;
mod deepseek;
mod glm;
mod microsoft;

use std::fmt;

use async_trait::async_trait;
use serde::Serialize;

use crate::core::language::Lang;
use crate::platform::{Os, Platform};

/// 可选的模型。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Model {
    pub id: &'static str,
    /// 选择时的说明，要写明是否免费
    pub note: &'static str,
}

/// 用户给某个引擎填的设置。存取由上层负责，这一层不关心存在哪。
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub key: Option<String>,
    /// 只有能选模型的引擎用得到，见 [`Translator::models`]
    pub model: Option<String>,
}

/// 单次翻译的长度上限（字符）。小窗里也读不了更长的，还能避免误把整份日志发出去。
const MAX_CHARS: usize = 20_000;

pub fn fits(text: &str) -> bool {
    text.chars().count() <= MAX_CHARS
}

/// 收到部分译文时的回调。
pub type OnPartial<'a> = &'a (dyn Fn(&str) + Send + Sync);

#[async_trait]
pub trait Translator: Send + Sync {
    /// 存进配置和数据库的标识，定下来就不能改。
    fn id(&self) -> &'static str;
    /// 显示给用户的名字。原文会发给谁，界面上要写清楚。
    fn name(&self) -> &'static str;
    /// 选择引擎时的一句话说明。
    fn description(&self) -> &'static str;
    /// 需要用户自己的 API Key 时，返回申请 Key 的网址。
    fn key_url(&self) -> Option<&'static str> {
        None
    }
    /// 服务可能自己失效的，返回一个说明原因和办法的网页，用不了时界面上给出入口。
    fn help_url(&self) -> Option<&'static str> {
        None
    }
    /// 大模型翻译。设置界面据此分成两类。
    fn is_llm(&self) -> bool {
        false
    }
    /// 在本机翻译，文字不会发出去，语言包在系统设置里下载。
    fn is_local(&self) -> bool {
        false
    }
    /// 能换模型的引擎返回可选的模型，第一个是默认的。
    fn models(&self) -> &'static [Model] {
        &[]
    }
    fn default_model(&self) -> Option<&'static str> {
        self.models().first().map(|model| model.id)
    }
    /// 试一下服务和填的设置能不能用。
    async fn verify(&self, _options: &Options) -> Result<(), Error> {
        Ok(())
    }
    /// 原文语言由引擎自己识别；换行要原样保留。
    ///
    /// 能边翻边出结果的引擎，每多翻出一点就用「目前为止的全部译文」调一次 `on_partial`；
    /// 一次出全文的引擎不用管它。
    async fn translate(
        &self,
        text: &str,
        target: Lang,
        options: &Options,
        on_partial: OnPartial<'_>,
    ) -> Result<String, Error>;

    /// 译文出自哪里，跟译文一起存：`引擎` 或 `引擎:模型`。换了引擎或模型，旧译文就不再复用。
    fn source(&self, options: &Options) -> String {
        match options.model.as_deref().or(self.default_model()) {
            Some(model) => format!("{}:{model}", self.id()),
            None => self.id().to_owned(),
        }
    }
}

/// 各引擎的错误统一成这几类，界面文案只写一份。
#[derive(Debug)]
pub enum Error {
    TooLong,
    MissingKey,
    InvalidKey,
    /// 语言包没下载，两个都是显示用的名字
    MissingLanguages {
        source: String,
        target: String,
    },
    Network(String),
    RateLimited,
    Service(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::TooLong => write!(f, "文字太长，一次最多翻译 {MAX_CHARS} 个字符"),
            Error::MissingKey => write!(f, "还没有填写 API Key"),
            Error::InvalidKey => write!(f, "API Key 无效或已过期，请重新填写"),
            Error::MissingLanguages { source, target } => write!(
                f,
                "还没有下载{source}或{target}的语言包。请在「系统设置 → 通用 → 语言与地区」最下面点「翻译语言…」下载，然后重试。"
            ),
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
        let mut engines: Vec<Box<dyn Translator>> =
            vec![Box::new(microsoft::Microsoft::new(http.clone()))];
        if Os::can_translate() {
            engines.push(Box::new(apple::Apple));
        }
        for service in [&glm::SERVICE, &deepseek::SERVICE] {
            engines.push(Box::new(chat::Chat::new(service, http.clone())));
        }
        Ok(Self(engines))
    }

    pub fn iter(&self) -> impl Iterator<Item = &dyn Translator> {
        self.0.iter().map(|engine| engine.as_ref())
    }

    /// 没有就是配置里写错了，或者引擎在这台电脑上用不了。
    pub fn find(&self, id: &str) -> Option<&dyn Translator> {
        self.iter().find(|engine| engine.id() == id)
    }

    /// 选用的引擎，按登记的顺序；一个都没有时用第一个。
    pub fn selected(&self, ids: &[String]) -> Vec<&dyn Translator> {
        let chosen: Vec<_> = self
            .iter()
            .filter(|engine| ids.iter().any(|id| id == engine.id()))
            .collect();
        if chosen.is_empty() {
            self.iter().take(1).collect()
        } else {
            chosen
        }
    }

    /// 显示时排第几。
    pub fn position(&self, id: &str) -> usize {
        self.iter()
            .position(|engine| engine.id() == id)
            .unwrap_or(self.0.len())
    }
}

#[cfg(test)]
mod testing {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread::JoinHandle;
    use std::time::Duration;

    /// 按顺序应答的本地假服务。返回地址；线程结束时给出收到的各个请求。
    pub fn serve(replies: &[(&str, &str)]) -> (String, JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/", listener.local_addr().unwrap());
        let replies: Vec<String> = replies
            .iter()
            .map(|(status, body)| {
                format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                )
            })
            .collect();
        let server = std::thread::spawn(move || {
            let answer = |reply: String| {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_millis(200)))
                    .unwrap();
                // 请求头和正文可能分几次到，读到没有新数据为止
                let mut request = Vec::new();
                let mut buffer = [0; 4096];
                while let Ok(n @ 1..) = stream.read(&mut buffer) {
                    request.extend_from_slice(&buffer[..n]);
                }
                stream.write_all(reply.as_bytes()).unwrap();
                String::from_utf8_lossy(&request).into_owned()
            };
            replies.into_iter().map(answer).collect()
        });
        (endpoint, server)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_in_registered_order_and_falls_back_to_first() {
        let engines = Engines::new().unwrap();
        let ids = |ids: &[&str]| -> Vec<&str> {
            let ids: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
            engines.selected(&ids).iter().map(|e| e.id()).collect()
        };
        assert_eq!(
            ids(&["deepseek", "gone", "microsoft"]),
            ["microsoft", "deepseek"]
        );
        assert_eq!(ids(&["gone"]), ["microsoft"]);
        assert_eq!(ids(&[]), ["microsoft"]);
        assert!(engines.position("microsoft") < engines.position("glm"));
    }

    #[test]
    fn source_tells_models_apart() {
        let engines = Engines::new().unwrap();
        let glm = engines.find("glm").unwrap();
        let custom = Options {
            model: Some("glm-5".to_owned()),
            ..Options::default()
        };
        assert_eq!(glm.source(&custom), "glm:glm-5");
        assert_eq!(glm.source(&Options::default()), "glm:glm-4.7-flash");
        let microsoft = engines.find("microsoft").unwrap();
        assert_eq!(microsoft.source(&Options::default()), "microsoft");
    }
}
