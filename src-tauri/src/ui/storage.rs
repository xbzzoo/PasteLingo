//! 占用空间与清理：超限提示、「清理…」子菜单、确认并删除。

use tauri::menu::{MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, Wry};

use super::menu;
use crate::clipboard::UPDATED_EVENT;
use crate::db::{now_ms, Db, Records};
use crate::platform::{Os, Platform};

/// 占用超过它就醒目地提示清理。
const STORAGE_LIMIT: u64 = 300_000_000;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// 按时间清理的档位：删除「最近一次使用早于 N 之前」的记录。
#[derive(Debug, Clone, Copy)]
pub enum Age {
    Day,
    Week,
    Month,
    All,
}

impl Age {
    const ALL: [Age; 4] = [Age::Day, Age::Week, Age::Month, Age::All];

    fn id(self) -> &'static str {
        match self {
            Age::Day => "day",
            Age::Week => "week",
            Age::Month => "month",
            Age::All => "all",
        }
    }

    /// 菜单文字写完整句子：末尾带「…」的写法会被看成文字没显示全。
    fn menu_label(self) -> &'static str {
        match self {
            Age::Day => "删除 24 小时前的记录",
            Age::Week => "删除一周前的记录",
            Age::Month => "删除一个月前的记录",
            Age::All => "删除全部记录",
        }
    }

    /// 用在「…的记录」前面的时间描述。
    fn describe(self) -> &'static str {
        match self {
            Age::Day => " 24 小时前",
            Age::Week => "一周前",
            Age::Month => "一个月前",
            Age::All => "全部",
        }
    }

    fn before(self, now: i64) -> i64 {
        match self {
            Age::Day => now - DAY_MS,
            Age::Week => now - 7 * DAY_MS,
            Age::Month => now - 30 * DAY_MS,
            Age::All => i64::MAX,
        }
    }
}

fn clean_id(records: Records, age: Age) -> String {
    let records = match records {
        Records::Clipboard => "clipboard",
        Records::Translation => "translation",
    };
    format!("clean:{records}:{}", age.id())
}

pub fn parse_clean_id(id: &str) -> Option<(Records, Age)> {
    [Records::Clipboard, Records::Translation]
        .into_iter()
        .flat_map(|records| Age::ALL.map(|age| (records, age)))
        .find(|&(records, age)| clean_id(records, age) == id)
}

/// 「清理…」子菜单，两类记录各一个。
pub fn clean_menu(app: &AppHandle, records: Records) -> tauri::Result<Submenu<Wry>> {
    let title = match records {
        Records::Clipboard => "清理剪贴板记录",
        Records::Translation => "清理翻译记录",
    };
    let menu = Submenu::new(app, title, true)?;
    for age in Age::ALL {
        if let Age::All = age {
            menu.append(&PredefinedMenuItem::separator(app)?)?;
        }
        let id = clean_id(records, age);
        menu.append(&MenuItem::with_id(
            app,
            id,
            age.menu_label(),
            true,
            None::<&str>,
        )?)?;
    }
    Ok(menu)
}

pub fn clean(app: &AppHandle, records: Records, age: Age) {
    let db = app.state::<Db>();
    let name = match records {
        Records::Clipboard => "剪贴板",
        Records::Translation => "翻译",
    };
    let before = age.before(now_ms());
    let stats = match db.stats_before(records, before) {
        Ok(stats) => stats,
        Err(err) => {
            log::error!("count items to clean failed: {err:#}");
            return;
        }
    };
    if stats.count == 0 {
        let message = match age {
            Age::All => format!("{name}记录是空的。"),
            _ => format!("没有{}的{name}记录。", age.describe()),
        };
        Os::inform("没有可清理的记录", &message);
        return;
    }

    let title = format!(
        "删除{}的 {} 条{name}记录？",
        age.describe(),
        format_count(stats.count)
    );
    let message = format!("大约释放 {}，删除后无法恢复。", format_bytes(stats.bytes));
    if !Os::confirm(&title, &message, "删除", true) {
        return;
    }

    // VACUUM 可能要几百毫秒，别卡主线程
    let app = app.clone();
    std::thread::spawn(move || {
        match app.state::<Db>().delete_before(records, before) {
            Ok(deleted) => log::info!("cleaned {deleted} {records:?} records ({})", age.id()),
            Err(err) => log::error!("clean history failed: {err:#}"),
        }
        let _ = app.emit(UPDATED_EVENT, ());
        menu::refresh_usage(&app);
    });
}

/// 占用超过上限时返回占用大小的文字，否则为 None。
pub fn warning(bytes: u64) -> Option<String> {
    (bytes > STORAGE_LIMIT).then(|| format_bytes(bytes))
}

/// 与访达一致按 1000 进位。
pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB"] {
        value /= 1000.0;
        unit = next;
        if value < 1000.0 {
            break;
        }
    }
    if value < 100.0 {
        format!("{value:.1} {unit}")
    } else {
        format!("{value:.0} {unit}")
    }
}

pub fn format_count(count: i64) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_ids_round_trip() {
        let (records, age) = parse_clean_id("clean:translation:week").unwrap();
        assert_eq!(records, Records::Translation);
        assert_eq!(age.id(), "week");
        assert!(parse_clean_id("clean:week").is_none());
    }

    #[test]
    fn warns_only_above_the_limit() {
        assert_eq!(warning(STORAGE_LIMIT), None);
        assert_eq!(warning(320_000_000).as_deref(), Some("320 MB"));
    }

    #[test]
    fn formats_bytes_like_finder() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1_500), "1.5 KB");
        assert_eq!(format_bytes(12_345_678), "12.3 MB");
        assert_eq!(format_bytes(345_000_000), "345 MB");
        assert_eq!(format_bytes(2_100_000_000), "2.1 GB");
    }

    #[test]
    fn formats_count_with_separators() {
        assert_eq!(format_count(7), "7");
        assert_eq!(format_count(1234), "1,234");
        assert_eq!(format_count(1_234_567), "1,234,567");
    }
}
