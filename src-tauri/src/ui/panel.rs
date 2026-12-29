//! 剪贴板历史面板：在光标所在屏幕的底边全宽弹出。

use std::time::Duration;

use anyhow::anyhow;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

use crate::core::geometry;
use crate::db::Records;
use crate::platform::{Os, Platform};

pub const LABEL: &str = "main";
/// 面板即将显示，前端借此切到指定标签并刷新列表。
const WILL_SHOW_EVENT: &str = "panel://will-show";
/// 面板已收起，前端趁看不见时把筛选、选中、滚动位置复位，下次弹出不闪。
const DID_HIDE_EVENT: &str = "panel://did-hide";

const HEIGHT: f64 = 360.0;
/// 调整完位置尺寸后等一帧再显示，避免先闪一下旧布局。
const SHOW_DELAY: Duration = Duration::from_millis(16);

/// setup 阶段调用一次。
pub fn setup(app: &AppHandle) -> anyhow::Result<()> {
    let handle = app.clone();
    // 点到别的地方就收起
    Os::make_overlay(
        &window(app)?,
        Box::new(move || {
            if let Err(err) = hide(&handle) {
                log::warn!("hide panel on blur failed: {err:#}");
            }
        }),
    )
}

pub fn show(app: &AppHandle, tab: Records) -> anyhow::Result<()> {
    let window = window(app)?;
    let screen = Os::cursor_screen(&window)?;
    Os::place(&window, geometry::sheet(&screen, HEIGHT))?;
    let _ = app.emit_to(LABEL, WILL_SHOW_EVENT, tab);

    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(SHOW_DELAY).await;
        let _ = handle.run_on_main_thread(move || Os::show_overlay(&window));
    });
    Ok(())
}

pub fn hide(app: &AppHandle) -> anyhow::Result<()> {
    let window = window(app)?;
    app.run_on_main_thread(move || Os::hide_overlay(&window))?;
    let _ = app.emit_to(LABEL, DID_HIDE_EVENT, ());
    Ok(())
}

pub fn toggle(app: &AppHandle) -> anyhow::Result<()> {
    if window(app)?.is_visible()? {
        hide(app)
    } else {
        show(app, Records::Clipboard)
    }
}

fn window(app: &AppHandle) -> anyhow::Result<WebviewWindow> {
    app.get_webview_window(LABEL)
        .ok_or_else(|| anyhow!("main window not found"))
}
