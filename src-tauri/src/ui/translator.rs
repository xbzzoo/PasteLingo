//! 「翻译服务」窗口：选用哪几个引擎，填写它们的 API Key 和模型。

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::platform::{Os, Platform};

const WINDOW_LABEL: &str = "translator";

/// 打开（或聚焦）窗口。必须在主线程调用。
pub fn open_window(app: &AppHandle) -> anyhow::Result<()> {
    if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
        window.show()?;
        window.set_focus()?;
        return Ok(());
    }
    let window = WebviewWindowBuilder::new(app, WINDOW_LABEL, WebviewUrl::App("index.html".into()))
        .title("翻译服务")
        .inner_size(460.0, 500.0)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .always_on_top(true)
        .center()
        .build()?;
    window.on_window_event(|event| {
        if let WindowEvent::Destroyed = event {
            Os::yield_focus();
        }
    });
    window.set_focus()?;
    Ok(())
}
