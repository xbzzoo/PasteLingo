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

/// 日语独有的字形，简体和繁体中文都不用。没有假名的日语（`営業時間`）靠它认出来。
/// 中文里也会出现的不收，如 `浜`（沙家浜）、`国`、`会`。
const JAPANESE_ONLY: &str = "営駅広円図気売読辺応圧団対発変経済継続総絵観覧権検験険剣県顕鉄銭薬楽労働込畑峠枠\
歩毎渋渓焼両亜悪囲壱隠栄鋭塩桜仮価拡覚帰犠戯拠挙暁勲薫恵掲鶏撃倹圏厳鉱砕斎剤桟賛児実釈収従縦粛処奨乗浄剰畳\
嬢譲醸粋酔穂髄瀬斉摂専戦繊捜巣騒蔵臓帯滝択沢単遅鋳庁聴逓転稲闘弐悩脳覇廃拝髪抜払仏黙訳謡頼竜猟塁霊齢";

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
    if kana_hangul * 10 > han || text.chars().any(|c| JAPANESE_ONLY.contains(c)) {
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
    fn everything_but_chinese_goes_to_chinese() {
        for s in [
            "Bonjour tout le monde",
            "Доброе утро",
            "صباح الخير",
            "สวัสดีตอนเช้า",
            "営業時間",
            "東京駅前広場",
        ] {
            assert_eq!(target_for(s), Lang::ZhHans, "{s:?}");
        }
        // 繁体、日中共用的字形仍算中文
        for s in [
            "早安，請問車站在哪裡",
            "沙家浜",
            "路径",
            "滞留",
            "国会",
            "發展經濟與圖書館",
            "发展经济与图书馆",
        ] {
            assert_eq!(target_for(s), Lang::En, "{s:?}");
        }
    }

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
