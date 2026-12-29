//! 苹果翻译：系统自带，在本机完成，文字不会发出去。语言包要用户先在系统设置里下载。

use std::time::Duration;

use async_trait::async_trait;

use super::{Error, OnPartial, Options, Translator};
use crate::core::language::{self, Lang};
use crate::platform::{Os, Platform, TranslateError};

const TIMEOUT: Duration = Duration::from_secs(60);

pub struct Apple;

#[async_trait]
impl Translator for Apple {
    fn id(&self) -> &'static str {
        "apple"
    }

    fn name(&self) -> &'static str {
        "苹果翻译"
    }

    fn description(&self) -> &'static str {
        "免费，不联网，要先下载语言包"
    }

    fn is_local(&self) -> bool {
        true
    }

    async fn translate(
        &self,
        text: &str,
        target: Lang,
        _: &Options,
        _: OnPartial<'_>,
    ) -> Result<String, Error> {
        // 夹着英文单词的中文，系统会认成英文；这一点我们自己的规则更准
        let source = (language::target_for(text) == Lang::En).then_some(Lang::ZhHans);
        match tokio::time::timeout(TIMEOUT, Os::translate(text, source, target)).await {
            Ok(result) => result.map_err(|err| explain(err, target)),
            Err(_) => Err(Error::Service("等了太久没有结果".to_owned())),
        }
    }
}

fn explain(err: TranslateError, target: Lang) -> Error {
    let name = |id: &str| Lang::from_id(id).map_or_else(|| id.to_owned(), |l| l.name().to_owned());
    match err {
        TranslateError::NotInstalled { source } => Error::MissingLanguages {
            source: name(&source),
            target: target.name().to_owned(),
        },
        TranslateError::Unsupported { source } => Error::Service(format!(
            "苹果翻译不支持从{}译成{}",
            name(&source),
            target.name()
        )),
        TranslateError::Failed(detail) => Error::Service(detail),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, target: Lang) -> Result<String, Error> {
        tauri::async_runtime::block_on(Apple.translate(text, target, &Options::default(), &|_| {}))
    }

    /// 不需要语言包的部分：简繁转换、没什么可翻的内容、原文就是目标语言。
    #[test]
    fn works_without_language_packs() {
        if !Os::can_translate() {
            return;
        }
        assert_eq!(run("明天見", Lang::ZhHans).unwrap(), "明天见");
        assert_eq!(run("头发和发票", Lang::ZhHant).unwrap(), "頭髮和發票");
        assert_eq!(run("123", Lang::En).unwrap(), "123");
        assert_eq!(run("Hello", Lang::En).unwrap(), "Hello");
    }

    #[test]
    fn says_which_language_packs_are_missing() {
        let missing = TranslateError::NotInstalled {
            source: "ja".to_owned(),
        };
        let message = explain(missing, Lang::ZhHans).to_string();
        assert!(message.contains("日语") && message.contains("简体中文"));
    }
}
