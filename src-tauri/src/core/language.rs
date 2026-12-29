//! 语言与翻译方向。

/// 目标语言。加新语言时在这里加一项，各翻译引擎自己把它映射成接口要的代码。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    ZhHans,
    En,
}

impl Lang {
    /// 存进数据库的标识，定下来就不能改。
    pub fn id(self) -> &'static str {
        match self {
            Lang::ZhHans => "zh-Hans",
            Lang::En => "en",
        }
    }
}

/// 中文译成英文，其他语言都译成中文。
///
/// 中英混排按「汉字数 vs 拉丁单词数」判断；假名或谚文占到一定比例就不是中文
/// （中文里偶尔夹一两个假名仍算中文）。
pub fn target_for(text: &str) -> Lang {
    let (mut han, mut kana_hangul) = (0usize, 0usize);
    for ch in text.chars() {
        match ch {
            '\u{4e00}'..='\u{9fff}' | '\u{3400}'..='\u{4dbf}' => han += 1,
            '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}' | '\u{ac00}'..='\u{d7a3}' => {
                kana_hangul += 1
            }
            _ => {}
        }
    }
    if kana_hangul * 10 > han {
        return Lang::ZhHans;
    }
    let words = text
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| !w.is_empty())
        .count();
    if han > 0 && han >= words {
        Lang::En
    } else {
        Lang::ZhHans
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_direction() {
        for s in [
            "Hello world",
            "The word 你好 means hello in Chinese",
            "東京都の天気予報",
            "안녕하세요",
            "123",
            "",
        ] {
            assert_eq!(target_for(s), Lang::ZhHans, "{s:?}");
        }
        for s in ["你好，世界", "在 Swift 里调用 API"] {
            assert_eq!(target_for(s), Lang::En, "{s:?}");
        }
    }
}
