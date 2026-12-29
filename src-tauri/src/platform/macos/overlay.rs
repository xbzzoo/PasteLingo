//! 把 Tauri 窗口转成 NSPanel。
//!
//! 为什么要 NSPanel：普通窗口拿键盘焦点就得把整个 App 激活到前台，原来的 App 就"失焦"了。
//! nonactivating panel 能接收键盘输入，但不激活我们的 App——之前的 App 仍是当前应用，
//! 面板一收起，模拟的 ⌘V 就会落到它里面。

// tauri_panel! 宏的事件声明语法要求写 `-> ()`
#![allow(clippy::unused_unit)]

use anyhow::anyhow;
use tauri::{LogicalPosition, LogicalSize, Manager, Monitor, WebviewWindow};
use tauri_nspanel::{
    tauri_panel, CollectionBehavior, ManagerExt, PanelLevel, StyleMask, WebviewWindowExt,
};

use crate::core::geometry::{Rect, Screen};

tauri_panel! {
    panel!(OverlayPanel {
        config: {
            is_floating_panel: true,
            can_become_key_window: true,
            can_become_main_window: false
        }
    })

    panel_event!(OverlayEvents {
        window_did_resign_key(notification: &NSNotification) -> (),
    })
}

pub fn make(window: &WebviewWindow, on_blur: Box<dyn Fn()>) -> anyhow::Result<()> {
    let panel = window
        .to_panel::<OverlayPanel>()
        .map_err(|err| anyhow!("convert window to panel failed: {err:?}"))?;
    // Dock 层级：显示时压在程序坞之上
    panel.set_level(PanelLevel::Dock.value());
    panel
        .set_style_mask(StyleMask::empty().nonactivating_panel().into())
        .map_err(|err| anyhow!("set panel style mask failed: {err:?}"))?;
    panel.set_collection_behavior(behavior(false).into());

    let events = OverlayEvents::new();
    events.window_did_resign_key(move |_| on_blur());
    panel.set_event_handler(Some(events.as_ref()));
    Ok(())
}

/// 显示时 can_join_all_spaces：在当前桌面（包括全屏 App 上）出现；
/// 隐藏后切回 move_to_active_space：下次显示按当时所在桌面重新落位。
fn behavior(shown: bool) -> CollectionBehavior {
    let base = CollectionBehavior::new()
        .stationary()
        .full_screen_auxiliary();
    if shown {
        base.can_join_all_spaces()
    } else {
        base.move_to_active_space()
    }
}

pub fn show(window: &WebviewWindow) {
    if let Ok(panel) = window.app_handle().get_webview_panel(window.label()) {
        panel.show_and_make_key();
        panel.set_collection_behavior(behavior(true).into());
    }
}

pub fn hide(window: &WebviewWindow) {
    if let Ok(panel) = window.app_handle().get_webview_panel(window.label()) {
        panel.hide();
        panel.set_collection_behavior(behavior(false).into());
    }
}

/// 全程用逻辑坐标（macOS 的 point）计算。tao 给出的物理坐标里，光标是按「主屏」缩放比换算的，
/// 显示器位置尺寸是按「各自」缩放比换算的，先各自换回 point 再比较，混合 DPI 的多屏也不会找错屏。
pub fn cursor_screen(window: &WebviewWindow) -> anyhow::Result<Screen> {
    let primary = window.primary_monitor()?;
    let primary_scale = primary.as_ref().map_or(1.0, |m| m.scale_factor());
    let cursor = window.cursor_position()?.to_logical::<f64>(primary_scale);

    let monitor = window
        .available_monitors()?
        .into_iter()
        .find(|m| {
            let b = bounds(m);
            (b.x..b.x + b.width).contains(&cursor.x) && (b.y..b.y + b.height).contains(&cursor.y)
        })
        .or(primary)
        .ok_or_else(|| anyhow!("no monitor found"))?;

    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    Ok(Screen {
        bounds: bounds(&monitor),
        work: rect(area.position.to_logical(scale), area.size.to_logical(scale)),
        cursor: (cursor.x, cursor.y),
    })
}

fn bounds(m: &Monitor) -> Rect {
    let scale = m.scale_factor();
    rect(m.position().to_logical(scale), m.size().to_logical(scale))
}

fn rect(pos: LogicalPosition<f64>, size: LogicalSize<f64>) -> Rect {
    Rect {
        x: pos.x,
        y: pos.y,
        width: size.width,
        height: size.height,
    }
}

pub fn place(window: &WebviewWindow, r: Rect) -> anyhow::Result<()> {
    // 先改尺寸再定位：AppKit 改尺寸时固定的是左下角
    window.set_size(LogicalSize::new(r.width, r.height))?;
    window.set_position(LogicalPosition::new(r.x, r.y))?;
    Ok(())
}
