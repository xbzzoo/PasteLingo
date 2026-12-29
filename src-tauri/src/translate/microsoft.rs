//! 微软翻译：Edge 浏览器用的接口，免 Key、国内可直连。
//!
//! 这是非官方接口，可能随时变化。换成官方 Azure 接口时请求和返回格式基本一致，
//! 主要是地址和多一个 Key 请求头。

use async_trait::async_trait;
use reqwest::{Client, StatusCode};
use serde::Deserialize;

use super::{Error, Translator};
use crate::core::language::Lang;

const ENDPOINT: &str = "https://edge.microsoft.com/translate/translatetext";
/// 接口一次最多 1000 条（实测 1001 条报 400）；总长 5 万字符的限制由 `MAX_CHARS` 保证。
const MAX_LINES: usize = 1000;

pub struct Microsoft {
    http: Client,
    endpoint: String,
}

#[derive(Deserialize)]
struct Item {
    translations: Vec<Translation>,
}

#[derive(Deserialize)]
struct Translation {
    text: String,
}

impl Microsoft {
    pub fn new(http: Client) -> Self {
        Self {
            http,
            endpoint: ENDPOINT.to_owned(),
        }
    }

    async fn request(&self, lines: &[&str], target: Lang) -> Result<Vec<String>, Error> {
        // 接口的语言代码与我们的标识恰好全部相同，有例外时在这里映射
        let to = target.id();
        // from 留空由服务端识别原文语言
        let response = self
            .http
            .post(format!("{}?from=&to={to}", self.endpoint))
            .json(lines)
            .send()
            .await?;
        match response.status() {
            StatusCode::OK => {}
            StatusCode::TOO_MANY_REQUESTS => return Err(Error::RateLimited),
            status => return Err(Error::Service(format!("HTTP {}", status.as_u16()))),
        }
        let items: Vec<Item> = response.json().await?;
        if items.len() != lines.len() {
            return Err(Error::Service("返回条数对不上".to_owned()));
        }
        Ok(items
            .into_iter()
            .map(|i| {
                i.translations
                    .into_iter()
                    .next()
                    .map_or_else(String::new, |t| t.text)
            })
            .collect())
    }
}

#[async_trait]
impl Translator for Microsoft {
    fn id(&self) -> &'static str {
        "microsoft"
    }

    fn name(&self) -> &'static str {
        "微软翻译"
    }

    /// 每行作为一条发送，换行和空行就能原样保留。
    async fn translate(&self, text: &str, target: Lang) -> Result<String, Error> {
        let lines: Vec<&str> = text.lines().collect();
        let mut out = Vec::with_capacity(lines.len());
        for chunk in lines.chunks(MAX_LINES) {
            out.extend(self.request(chunk, target).await?);
        }
        Ok(out.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    /// 只应答一次的本地假服务。
    fn against(status: &str, body: &str, text: &str) -> Result<String, Error> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/", listener.local_addr().unwrap());
        let reply = format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]);
            stream.write_all(reply.as_bytes()).unwrap();
        });
        let http = Client::builder().no_proxy().build().unwrap();
        let result = tauri::async_runtime::block_on(
            Microsoft { http, endpoint }.translate(text, Lang::ZhHans),
        );
        server.join().unwrap();
        result
    }

    #[test]
    fn keeps_line_structure() {
        let body = r#"[{"translations":[{"text":"甲","to":"zh-Hans"}]},{"translations":[{"text":""}]},{"translations":[{"text":"乙"}]}]"#;
        assert_eq!(against("200 OK", body, "a\n\nb").unwrap(), "甲\n\n乙");
    }

    #[test]
    fn maps_failures() {
        assert!(matches!(
            against("429 Too Many", "", "a"),
            Err(Error::RateLimited)
        ));
        assert!(matches!(
            against("500 Oops", "", "a"),
            Err(Error::Service(_))
        ));
        assert!(matches!(
            against("200 OK", "<html>", "a"),
            Err(Error::Service(_))
        ));
        assert!(matches!(
            against("200 OK", "[]", "a"),
            Err(Error::Service(_))
        ));
    }

    /// 真实联网：`cargo test -- --ignored live`
    #[test]
    #[ignore = "needs network"]
    fn live_translates_both_directions() {
        let engine = Microsoft::new(crate::translate::http_client().unwrap());
        let run =
            |text: &str, to| tauri::async_runtime::block_on(engine.translate(text, to)).unwrap();
        assert_eq!(run("hello\n\nworld", Lang::ZhHans), "你好\n\n世界");
        assert!(run("今天天气很好", Lang::En).contains("weather"));
        for lang in Lang::ALL {
            let text = if lang == Lang::ZhHans {
                "Good morning"
            } else {
                "早上好，朋友们"
            };
            let translated = run(text, lang);
            assert!(!translated.is_empty() && translated != text, "{lang:?}");
        }
        let many = vec!["good"; MAX_LINES + 1].join("\n");
        assert_eq!(run(&many, Lang::ZhHans).lines().count(), MAX_LINES + 1);
    }
}
