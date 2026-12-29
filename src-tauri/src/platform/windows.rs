//! Windows 实现：还没做。这里只保证契约完整、整个工程能通过 Windows 目标的类型检查；
//! 现在启动会在 `make_overlay` 处报错退出。每个方法旁边写了打算用的系统接口。

use std::path::Path;

use anyhow::bail;
use tauri::{App, AppHandle, Builder, RunEvent, WebviewWindow, Wry};

use super::{Autostart, Platform, TranslateError, Wording};
use crate::config::Shortcuts;
use crate::core::accelerator::Keycaps;
use crate::core::geometry::{Rect, Screen};
use crate::core::language::Lang;
use crate::core::paragraph::TextLine;

const TODO: &str = "Windows 版还没有实现";

pub struct Windows;

impl Platform for Windows {
    const WORDING: Wording = Wording {
        tray_place: "任务栏",
        autostart_unsupported: "开机自动启动（暂不支持）",
        autostart_manual: "也可以在「设置 → 应用 → 启动」里查看。",
        screen_access_denied: "无法截图。",
    };
    const KEYCAPS: Keycaps = Keycaps {
        ctrl: "Ctrl",
        alt: "Alt",
        shift: "Shift",
        meta: "Win",
        separator: "+",
    };
    const PRIMARY_IS_META: bool = false;
    const RESERVED_SHORTCUTS: &'static [&'static str] = &[
        "Ctrl+C",
        "Ctrl+V",
        "Ctrl+X",
        "Ctrl+Z",
        "Ctrl+Y",
        "Ctrl+A",
        "Ctrl+S",
        "Ctrl+W",
        "Alt+Tab",
        "Alt+F4",
        "Ctrl+Space",
    ];

    fn default_shortcuts() -> Shortcuts {
        Shortcuts {
            // Win+V 是系统自带的剪贴板历史；Ctrl+Alt 在部分键盘布局上等于 AltGr，也避开
            panel: "Alt+V".to_owned(),
            capture_translate: "Alt+Shift+S".to_owned(),
            input_translate: "Alt+Shift+A".to_owned(),
            capture_text: "Alt+Shift+D".to_owned(),
        }
    }

    fn install(builder: Builder<Wry>) -> Builder<Wry> {
        builder
    }
    fn on_setup(_app: &mut App) {}
    fn is_reopen(_event: &RunEvent) -> bool {
        false // 用 single-instance 插件
    }

    // 显示前记住 GetForegroundWindow，收起后 SetForegroundWindow 还回去
    fn make_overlay(_window: &WebviewWindow, _on_blur: Box<dyn Fn()>) -> anyhow::Result<()> {
        bail!(TODO)
    }
    fn show_overlay(_window: &WebviewWindow) {}
    fn hide_overlay(_window: &WebviewWindow) {}
    // Windows 的虚拟桌面是统一的物理坐标，不能照搬 macOS 的换算
    fn cursor_screen(_window: &WebviewWindow) -> anyhow::Result<Screen> {
        bail!(TODO)
    }
    fn place(_window: &WebviewWindow, _rect: Rect) -> anyhow::Result<()> {
        bail!(TODO)
    }
    fn yield_focus() {}

    // TaskDialogIndirect
    fn confirm(_title: &str, _message: &str, _action: &str, _destructive: bool) -> bool {
        false
    }
    fn inform(title: &str, message: &str) {
        log::info!("{title}: {message}");
    }
    fn play_paste_sound(_app: &AppHandle) {} // PlaySoundW

    fn clipboard_change_count() -> i64 {
        0 // GetClipboardSequenceNumber
    }
    const CLIPBOARD_PNG: &'static str = "PNG";
    const CLIPBOARD_CONCEALED: &'static [&'static str] =
        &["ExcludeClipboardContentFromMonitorProcessing"];

    fn ensure_paste_access() -> bool {
        true // 不需要授权；管理员权限的窗口除外
    }
    fn send_paste() -> anyhow::Result<()> {
        bail!(TODO) // SendInput
    }

    fn ensure_screen_access() -> bool {
        true
    }
    fn open_screen_access_settings() {}
    fn capture_region(_png: &Path) -> anyhow::Result<bool> {
        bail!(TODO) // 自绘遮罩 + Windows.Graphics.Capture，或系统截图工具 ms-screenclip
    }
    fn recognize_text(_png: &Path) -> anyhow::Result<Vec<TextLine>> {
        bail!(TODO) // Windows.Media.Ocr，效果不够再考虑内置模型
    }

    fn can_translate() -> bool {
        false // 系统没有公开的离线翻译接口
    }
    async fn translate(
        _text: &str,
        _source: Option<Lang>,
        _target: Lang,
    ) -> Result<String, TranslateError> {
        Err(TranslateError::Failed(TODO.to_owned()))
    }
    fn open_language_settings() {}

    fn secret(_name: &str) -> anyhow::Result<Option<String>> {
        bail!(TODO) // 凭据管理器 CredReadW
    }
    fn set_secret(_name: &str, _value: Option<&str>) -> anyhow::Result<()> {
        bail!(TODO) // CredWriteW / CredDeleteW
    }
    fn open_url(_url: &str) {} // ShellExecuteW

    fn autostart() -> Autostart {
        Autostart::Unsupported // HKCU\...\CurrentVersion\Run
    }
    fn set_autostart(_enabled: bool) -> anyhow::Result<()> {
        bail!(TODO)
    }
    fn open_autostart_settings() {}
}
