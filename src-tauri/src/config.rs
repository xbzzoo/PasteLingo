//! 用户配置：`<app_config_dir>/config.json`，首次启动写入默认值。
//!
//! - `maxItems`：手改文件，重启生效
//! - `translators` / `models`：在「翻译服务」窗口里选；API Key 不在这里，存在系统密钥库
//! - `shortcuts`：在「修改快捷键」窗口里改
//! - `target`：在菜单或翻译小窗里选
//! - `period` / `showTrayIcon` / `pasteSound`：在菜单里切换，立即生效并写回文件

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use anyhow::Context;
use serde::{Deserialize, Deserializer, Serialize};

use crate::core::language::Lang;
use crate::platform::{Os, Platform};

const CONFIG_FILE: &str = "config.json";

const HOUR_MS: i64 = 60 * 60 * 1000;
const DAY_MS: i64 = 24 * HOUR_MS;

/// 面板显示多长时间内的记录（按「最近一次复制或粘贴」的时间算）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Period {
    Day,
    Week,
    All,
}

impl Period {
    pub const ALL: [Period; 3] = [Period::Day, Period::Week, Period::All];

    pub fn id(self) -> &'static str {
        match self {
            Period::Day => "day",
            Period::Week => "week",
            Period::All => "all",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Period::Day => "最近 24 小时",
            Period::Week => "最近一周",
            Period::All => "全部",
        }
    }

    /// 起始时间戳（毫秒），`All` 为 0。
    pub fn since(self, now_ms: i64) -> i64 {
        match self {
            Period::Day => now_ms - DAY_MS,
            Period::Week => now_ms - 7 * DAY_MS,
            Period::All => 0,
        }
    }
}

/// 能绑定全局快捷键的动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Panel,
    CaptureTranslate,
    InputTranslate,
    CaptureText,
}

impl Action {
    pub const ALL: [Action; 4] = [
        Action::Panel,
        Action::CaptureTranslate,
        Action::InputTranslate,
        Action::CaptureText,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Action::Panel => "打开剪贴板历史",
            Action::CaptureTranslate => "截图翻译",
            Action::InputTranslate => "输入翻译",
            Action::CaptureText => "截图取字",
        }
    }
}

/// 全局快捷键，语法同 Tauri global-shortcut，如 `Shift+Cmd+V`、`Alt+Space`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Shortcuts {
    pub panel: String,
    pub capture_translate: String,
    pub input_translate: String,
    pub capture_text: String,
}

impl Shortcuts {
    pub fn get(&self, action: Action) -> &str {
        match action {
            Action::Panel => &self.panel,
            Action::CaptureTranslate => &self.capture_translate,
            Action::InputTranslate => &self.input_translate,
            Action::CaptureText => &self.capture_text,
        }
    }
}

impl Default for Shortcuts {
    fn default() -> Self {
        Os::default_shortcuts()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub shortcuts: Shortcuts,
    /// 选用的翻译引擎 id，可以有多个，见 `translate` 模块。以前叫 `translator`，只有一个。
    #[serde(alias = "translator", deserialize_with = "one_or_many")]
    pub translators: Vec<String>,
    /// 引擎 id → 用户指定的模型名，没有就用引擎默认的。
    pub models: BTreeMap<String, String>,
    /// 翻译成哪种语言，null 为自动（中英互译）。
    pub target: Option<Lang>,
    /// 最多保留多少条历史，超出按最近使用时间淘汰。
    pub max_items: usize,
    /// 面板显示范围，默认最近 24 小时。
    pub period: Period,
    /// 是否显示托盘图标。
    pub show_tray_icon: bool,
    /// 粘贴（回车 / 双击）时播放提示音。
    pub paste_sound: bool,
}

fn one_or_many<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
    }
    Ok(match OneOrMany::deserialize(from)? {
        OneOrMany::One(id) => vec![id],
        OneOrMany::Many(ids) => ids,
    })
}

impl Default for Config {
    fn default() -> Self {
        Self {
            shortcuts: Shortcuts::default(),
            translators: vec!["microsoft".to_owned()],
            models: BTreeMap::new(),
            target: None,
            max_items: 10_000,
            period: Period::Day,
            show_tray_icon: true,
            paste_sound: true,
        }
    }
}

/// 运行期配置。菜单改动通过 [`Settings::update`] 写回文件。
pub struct Settings {
    path: PathBuf,
    config: Mutex<Config>,
    /// 用户文件解析失败时为 false：此时只改内存，不覆盖用户的文件。
    writable: bool,
}

impl Settings {
    /// 读取配置；文件不存在时写入默认配置，解析失败时回退默认值。
    pub fn load(dir: &Path) -> anyhow::Result<Self> {
        fs::create_dir_all(dir).with_context(|| format!("create config dir {dir:?}"))?;
        let path = dir.join(CONFIG_FILE);

        let (config, writable) = if path.exists() {
            let raw = fs::read_to_string(&path).with_context(|| format!("read config {path:?}"))?;
            match serde_json::from_str::<Config>(&raw) {
                Ok(config) => (config, true),
                Err(err) => {
                    log::warn!("invalid config at {path:?}, falling back to defaults: {err}");
                    (Config::default(), false)
                }
            }
        } else {
            (Config::default(), true)
        };

        let settings = Self {
            path,
            config: Mutex::new(config),
            writable,
        };
        // 补齐新版本加的字段，用户打开文件就能看到所有可配置项
        settings.save(&settings.lock());
        Ok(settings)
    }

    pub fn get(&self) -> Config {
        self.lock().clone()
    }

    /// 修改并写回文件，返回修改后的配置。
    pub fn update(&self, change: impl FnOnce(&mut Config)) -> Config {
        let mut config = self.lock();
        change(&mut config);
        self.save(&config);
        config.clone()
    }

    fn lock(&self) -> MutexGuard<'_, Config> {
        self.config.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn save(&self, config: &Config) {
        if !self.writable {
            return;
        }
        let result = serde_json::to_string_pretty(config)
            .map_err(anyhow::Error::from)
            .and_then(|json| fs::write(&self.path, json).map_err(Into::into));
        if let Err(err) = result {
            log::error!("save config to {:?} failed: {err:#}", self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let config: Config = serde_json::from_str(r#"{"shortcuts":{"panel":"F5"}}"#).unwrap();
        assert_eq!(config.shortcuts.panel, "F5");
        assert_eq!(
            config.shortcuts.capture_translate,
            Shortcuts::default().capture_translate
        );
        assert_eq!(config.translators, ["microsoft"]);
        assert_eq!(config.target, None);

        let config: Config = serde_json::from_str(r#"{"target":"ja"}"#).unwrap();
        assert_eq!(config.target, Some(Lang::Ja));
    }

    #[test]
    fn reads_the_single_translator_of_older_versions() {
        let config: Config = serde_json::from_str(r#"{"translator":"glm"}"#).unwrap();
        assert_eq!(config.translators, ["glm"]);
        let saved = serde_json::to_string(&Config {
            translators: vec!["microsoft".into(), "glm".into()],
            ..config
        })
        .unwrap();
        let config: Config = serde_json::from_str(&saved).unwrap();
        assert_eq!(config.translators, ["microsoft", "glm"]);
    }
}
