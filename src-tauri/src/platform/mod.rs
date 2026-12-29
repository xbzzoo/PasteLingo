//! 平台层：所有和操作系统打交道的事都在这里，其余代码只通过 [`Os`] 调用。
//!
//! 支持一个新系统 = 在这里加一个目录，实现 [`Platform`] 的全部方法，再在下面接上 `Os`。
//! 编译期选定实现，没有运行时开销；漏实现任何一个方法都编译不过。
//! 系统专属的 crate 写在 Cargo.toml 对应的 `[target.'cfg(...)'.dependencies]` 里。

use std::future::Future;
use std::path::Path;

use tauri::{App, AppHandle, Builder, RunEvent, WebviewWindow, Wry};

use crate::config::Shortcuts;
use crate::core::accelerator::Keycaps;
use crate::core::geometry::{Rect, Screen};
use crate::core::language::Lang;
use crate::core::paragraph::TextLine;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::MacOs as Os;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::Windows as Os;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
compile_error!("还没有这个系统的平台实现，见 src/platform/mod.rs");

// 各平台不一定用得上每一种状态
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Autostart {
    /// 系统版本太低
    Unsupported,
    Enabled,
    Disabled,
    /// 已登记，但被用户在系统设置里关掉了，要去那边打开
    RequiresApproval,
}

/// 系统翻译失败的原因。`source` 是识别出的原文语言代码。
#[derive(Debug)]
pub enum TranslateError {
    /// 语言包没下载
    NotInstalled {
        source: String,
    },
    /// 不支持这两种语言互译
    Unsupported {
        source: String,
    },
    Failed(String),
}

/// 界面上随系统变化的说法。
pub struct Wording {
    /// 托盘图标所在的位置：菜单栏 / 任务栏
    pub tray_place: &'static str,
    pub autostart_unsupported: &'static str,
    /// 自动启动设置失败时，告诉用户去哪里手动设置
    pub autostart_manual: &'static str,
    pub screen_access_denied: &'static str,
}

pub trait Platform {
    const WORDING: Wording;
    const KEYCAPS: Keycaps;
    /// 界面内快捷键（复制、翻译选中项）的主修饰键，对应 DOM 事件的 `metaKey` / `ctrlKey`
    const PRIMARY_IS_META: bool;
    /// 系统或几乎所有 App 都在用的组合，不允许设成全局快捷键
    const RESERVED_SHORTCUTS: &'static [&'static str];
    fn default_shortcuts() -> Shortcuts;

    // ---- 应用 ----
    /// 注册平台专属的 Tauri 插件和选项
    fn install(builder: Builder<Wry>) -> Builder<Wry>;
    fn on_setup(app: &mut App);
    /// 用户再次打开了已经在运行的 App
    fn is_reopen(event: &RunEvent) -> bool;

    // ---- 浮层窗口：能收键盘，但不抢走原来 App 的前台 ----
    /// 把普通窗口改造成浮层，失去键盘焦点时回调 `on_blur`。必须在主线程调用
    fn make_overlay(window: &WebviewWindow, on_blur: Box<dyn Fn()>) -> anyhow::Result<()>;
    /// 必须在主线程调用
    fn show_overlay(window: &WebviewWindow);
    /// 必须在主线程调用
    fn hide_overlay(window: &WebviewWindow);
    fn cursor_screen(window: &WebviewWindow) -> anyhow::Result<Screen>;
    fn place(window: &WebviewWindow, rect: Rect) -> anyhow::Result<()>;
    /// 普通窗口或弹窗关掉后，把前台还给之前的 App。必须在主线程调用
    fn yield_focus();

    // ---- 弹窗与声音 ----
    /// 确认弹窗，返回是否点了 `action`。必须在主线程调用
    fn confirm(title: &str, message: &str, action: &str, destructive: bool) -> bool;
    /// 只有一个按钮的提示。必须在主线程调用
    fn inform(title: &str, message: &str);
    fn play_paste_sound(app: &AppHandle);

    // ---- 剪贴板（读写内容用跨平台的 clipboard-rs，这里只补它没有的） ----
    /// 每次有人写剪贴板就会变的计数
    fn clipboard_change_count() -> i64;
    /// 剪贴板里 PNG 原始数据的格式名
    const CLIPBOARD_PNG: &'static str;
    /// 带有这些格式的内容不记录（密码管理器等打的标记）
    const CLIPBOARD_CONCEALED: &'static [&'static str];

    // ---- 自动粘贴 ----
    /// 是否允许模拟按键；没有权限时负责（不频繁地）引导用户授权
    fn ensure_paste_access() -> bool;
    /// 向当前前台 App 发送「粘贴」组合键
    fn send_paste() -> anyhow::Result<()>;

    // ---- 截图与文字识别 ----
    /// 是否允许截屏；没有权限时触发系统的授权请求
    fn ensure_screen_access() -> bool;
    fn open_screen_access_settings();
    /// 让用户框选一块屏幕，存成 PNG。返回 false 表示用户取消。会阻塞到框选结束
    fn capture_region(png: &Path) -> anyhow::Result<bool>;
    /// 本地识别图片里的文字，返回逐行结果。会阻塞
    fn recognize_text(png: &Path) -> anyhow::Result<Vec<TextLine>>;

    // ---- 系统自带的翻译 ----
    /// 这台电脑能不能用。不能用时界面上不出现这个选项
    fn can_translate() -> bool;
    /// 在本机翻译，换行原样保留。`source` 为 None 时自动识别
    fn translate(
        text: &str,
        source: Option<Lang>,
        target: Lang,
    ) -> impl Future<Output = Result<String, TranslateError>> + Send;
    /// 打开下载翻译语言包的系统设置
    fn open_language_settings();

    // ---- 密钥与网页 ----
    /// 读取用户的密钥，没存过返回 None。存在系统的密钥库里，不写进配置文件
    fn secret(name: &str) -> anyhow::Result<Option<String>>;
    /// None 表示删除
    fn set_secret(name: &str, value: Option<&str>) -> anyhow::Result<()>;
    /// 用默认浏览器打开网页
    fn open_url(url: &str);

    // ---- 开机自动启动 ----
    fn autostart() -> Autostart;
    fn set_autostart(enabled: bool) -> anyhow::Result<()>;
    fn open_autostart_settings();
}
