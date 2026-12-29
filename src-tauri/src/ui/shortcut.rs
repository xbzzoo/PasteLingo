//! 全局快捷键：启动注册、修改快捷键窗口、录制期间暂停。
//!
//! 修改流程：打开窗口时先注销全部快捷键（否则按下它会直接触发，录不进去）→ 前端录到组合键后
//! 调 [`check`] 即时校验 → 保存时 [`change`] 试注册并写入配置 → 窗口销毁时按配置重新注册。

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

use super::{menu, panel};
use crate::capture::{self, Mode};
use crate::config::{Action, Settings, Shortcuts};
use crate::platform::{Os, Platform};
use crate::session;

pub const WINDOW_LABEL: &str = "shortcut";

/// 打开面板的快捷键是否注册成功。失败时托盘图标是唯一入口，不允许隐藏。
struct Registered(AtomicBool);

/// 启动时按配置注册。失败（被占用或格式不对）不阻断启动。
pub fn init(app: &AppHandle) {
    app.manage(Registered(AtomicBool::new(false)));
    register_all(app);
}

pub fn is_registered(app: &AppHandle) -> bool {
    app.try_state::<Registered>()
        .is_some_and(|r| r.0.load(Ordering::Relaxed))
}

fn register(app: &AppHandle, action: Action, accelerator: &str) -> anyhow::Result<()> {
    app.global_shortcut()
        .on_shortcut(accelerator, move |app, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                run(app, action);
            }
        })?;
    Ok(())
}

fn run(app: &AppHandle, action: Action) {
    match action {
        Action::Panel => {
            if let Err(err) = panel::toggle(app) {
                log::error!("toggle panel failed: {err:#}");
            }
        }
        Action::CaptureTranslate => capture::start(app, Mode::Translate),
        Action::InputTranslate => session::open_input(app),
        Action::CaptureText => capture::start(app, Mode::Text),
    }
}

/// 按当前配置重新注册全部快捷键。一个失败不影响其他的。
fn register_all(app: &AppHandle) {
    unregister_all(app);
    let shortcuts = app.state::<Settings>().get().shortcuts;
    for action in Action::ALL {
        let accelerator = shortcuts.get(action);
        let result = register(app, action, accelerator);
        match &result {
            Ok(()) => log::info!("{action:?} shortcut registered: {accelerator}"),
            Err(err) => log::error!("register {action:?} {accelerator:?} failed: {err:#}"),
        }
        if action == Action::Panel {
            app.state::<Registered>()
                .0
                .store(result.is_ok(), Ordering::Relaxed);
        }
    }
    menu::refresh_shortcut(app);
}

fn unregister_all(app: &AppHandle) {
    if let Err(err) = app.global_shortcut().unregister_all() {
        log::warn!("unregister global shortcuts failed: {err}");
    }
}

/// 校验录到的组合键，返回给用户看的错误说明。
pub fn check(accelerator: &str) -> Result<(), String> {
    let shortcut: Shortcut = accelerator
        .parse()
        .map_err(|_| "不支持这个按键，换一个试试".to_owned())?;

    let main_modifiers = Modifiers::SUPER | Modifiers::CONTROL | Modifiers::ALT;
    if !shortcut.mods.intersects(main_modifiers) && !is_function_key(shortcut.key) {
        let caps = Os::KEYCAPS;
        return Err(format!(
            "需要包含 {}、{}、{} 中的至少一个（F1～F20 可以单独使用）",
            caps.meta, caps.ctrl, caps.alt
        ));
    }
    let reserved = Os::RESERVED_SHORTCUTS.iter().any(|r| {
        r.parse::<Shortcut>()
            .is_ok_and(|s| s.mods == shortcut.mods && s.key == shortcut.key)
    });
    if reserved {
        return Err("这是系统常用快捷键，占用后会影响其他 App，换一个吧".to_owned());
    }
    Ok(())
}

fn is_function_key(key: Code) -> bool {
    use Code::*;
    matches!(
        key,
        F1 | F2
            | F3
            | F4
            | F5
            | F6
            | F7
            | F8
            | F9
            | F10
            | F11
            | F12
            | F13
            | F14
            | F15
            | F16
            | F17
            | F18
            | F19
            | F20
    )
}

fn same(a: &str, b: &str) -> bool {
    match (a.parse::<Shortcut>(), b.parse::<Shortcut>()) {
        (Ok(a), Ok(b)) => a.mods == b.mods && a.key == b.key,
        _ => false,
    }
}

/// 整组校验：每个都合法，且互不重复。
fn check_all(shortcuts: &Shortcuts) -> Result<(), String> {
    for (i, action) in Action::ALL.into_iter().enumerate() {
        let accelerator = shortcuts.get(action);
        check(accelerator).map_err(|err| format!("{}：{err}", action.label()))?;
        for other in &Action::ALL[..i] {
            if same(accelerator, shortcuts.get(*other)) {
                return Err(format!(
                    "「{}」和「{}」不能用同一个快捷键",
                    other.label(),
                    action.label()
                ));
            }
        }
    }
    Ok(())
}

/// 切换到新快捷键并写入配置。有一个注册失败就都不改，返回错误说明。
///
/// 只在修改窗口里调用：此时全局快捷键已暂停，这里只是试注册一遍；
/// 窗口关闭时 [`register_all`] 按配置正式注册。
pub fn change(app: &AppHandle, shortcuts: Shortcuts) -> Result<(), String> {
    check_all(&shortcuts)?;
    let failed = Action::ALL.into_iter().find(|action| {
        match register(app, *action, shortcuts.get(*action)) {
            Ok(()) => false,
            Err(err) => {
                log::warn!("try register {action:?} failed: {err:#}");
                true
            }
        }
    });
    unregister_all(app);
    if let Some(action) = failed {
        return Err(format!(
            "「{}」注册失败，可能已被其他 App 占用，换一个试试",
            action.label()
        ));
    }
    app.state::<Settings>().update(|c| c.shortcuts = shortcuts);
    Ok(())
}

/// 打开（或聚焦）修改快捷键窗口。必须在主线程调用（菜单回调即主线程）。
pub fn open_window(app: &AppHandle) -> anyhow::Result<()> {
    if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
        window.show()?;
        window.set_focus()?;
        return Ok(());
    }

    unregister_all(app);
    let built = WebviewWindowBuilder::new(app, WINDOW_LABEL, WebviewUrl::App("index.html".into()))
        .title("修改快捷键")
        .inner_size(440.0, 390.0)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .always_on_top(true)
        .center()
        .build();
    let window = match built {
        Ok(window) => window,
        Err(err) => {
            register_all(app);
            return Err(err.into());
        }
    };

    let handle = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            // 保存过就是注册新的，取消就是恢复旧的
            register_all(&handle);
            Os::yield_focus();
        }
    });
    // 菜单栏 App 平时不在前台，要先激活，窗口才会到最前并接收键盘
    window.set_focus()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_reasonable_shortcuts() {
        assert_eq!(check_all(&Shortcuts::default()), Ok(()));
        for s in [
            "Alt+Space",
            "Ctrl+Shift+V",
            "Cmd+Backquote",
            "F5",
            "Shift+F13",
        ] {
            assert_eq!(check(s), Ok(()), "{s}");
        }
    }

    #[test]
    fn rejects_shortcuts_that_break_typing_or_system() {
        assert!(check("Shift+A").is_err(), "只有 Shift 会影响打字");
        assert!(check("V").is_err());
        for reserved in Os::RESERVED_SHORTCUTS {
            assert!(check(reserved).is_err(), "{reserved}");
        }
        assert!(check("Cmd+IntlBackslash").is_err(), "解析不了的键");
    }

    #[test]
    fn rejects_duplicates_across_actions() {
        let shortcuts = Shortcuts {
            panel: "Shift+Alt+V".to_owned(),
            capture_text: "Alt+Shift+KeyV".to_owned(),
            ..Shortcuts::default()
        };
        assert!(check_all(&shortcuts).unwrap_err().contains("截图取字"));
    }
}
