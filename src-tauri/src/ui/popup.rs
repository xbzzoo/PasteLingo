//! 翻译小窗：显示在光标旁，截图翻译、截图取字、翻译历史记录共用。
//!
//! 内容由 [`Session`](crate::session::Session) 决定，这里只管窗口本身。

use std::sync::Mutex;

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::core::geometry::{self, Screen};
use crate::platform::{Os, Platform};
use crate::session::Session;

pub const LABEL: &str = "popup";
/// 与 styles.css 的 `.popup` 一致
const WIDTH: f64 = 420.0;
/// 内容还没渲染时的高度，之后由前端按实际内容调整
const INITIAL_HEIGHT: f64 = 96.0;

/// 打开时光标所在的位置。内容变高后仍以它为准重新摆放，窗口不会跟着鼠标跑。
static ANCHOR: Mutex<Option<Screen>> = Mutex::new(None);

/// 在光标旁打开。首次打开才创建窗口，不用翻译功能就不占这份内存。
pub fn open(app: &AppHandle) -> anyhow::Result<()> {
    let handle = app.clone();
    app.run_on_main_thread(move || {
        if let Err(err) = open_on_main(&handle) {
            log::error!("open popup failed: {err:#}");
        }
    })?;
    Ok(())
}

fn open_on_main(app: &AppHandle) -> anyhow::Result<()> {
    let window = match app.get_webview_window(LABEL) {
        Some(window) => window,
        None => create(app)?,
    };
    let screen = Os::cursor_screen(&window)?;
    *ANCHOR.lock().unwrap_or_else(|p| p.into_inner()) = Some(screen);
    Os::place(&window, geometry::popup(&screen, WIDTH, INITIAL_HEIGHT))?;
    Os::show_overlay(&window);
    Ok(())
}

fn create(app: &AppHandle) -> anyhow::Result<WebviewWindow> {
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title("翻译")
        .inner_size(WIDTH, INITIAL_HEIGHT)
        .visible(false)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .accept_first_mouse(true)
        .build()?;
    let handle = app.clone();
    Os::make_overlay(
        &window,
        Box::new(move || {
            if let Err(err) = hide(&handle) {
                log::warn!("hide popup on blur failed: {err:#}");
            }
        }),
    )?;
    Ok(window)
}

pub fn hide(app: &AppHandle) -> anyhow::Result<()> {
    if let Some(window) = app.get_webview_window(LABEL) {
        app.state::<Session>().close();
        app.run_on_main_thread(move || Os::hide_overlay(&window))?;
    }
    Ok(())
}

pub fn resize(app: &AppHandle, height: f64) -> anyhow::Result<()> {
    let anchor = *ANCHOR.lock().unwrap_or_else(|p| p.into_inner());
    if let (Some(window), Some(screen)) = (app.get_webview_window(LABEL), anchor) {
        Os::place(&window, geometry::popup(&screen, WIDTH, height))?;
    }
    Ok(())
}
