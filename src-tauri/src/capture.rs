//! 截图 → 识别文字 → 存进历史 → 翻译或复制；翻译历史记录也走这里。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Context;
use tauri::{AppHandle, Manager};

use crate::clipboard;
use crate::core::paragraph;
use crate::db::Db;
use crate::platform::{Os, Platform};
use crate::session::{self, Phase, Snapshot};
use crate::ui::{panel, popup};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// 识别后翻译
    Translate,
    /// 只识别，结果直接进剪贴板
    Text,
}

/// 正在框选。重复按快捷键不会叠出第二个框选界面。
static SELECTING: AtomicBool = AtomicBool::new(false);

pub fn start(app: &AppHandle, mode: Mode) {
    if SELECTING.swap(true, Ordering::Relaxed) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let file = std::env::temp_dir().join(format!("pastelingo-{}.png", uuid::Uuid::new_v4()));
        let selected = select(&app, &file).await;
        SELECTING.store(false, Ordering::Relaxed);
        let result = match selected {
            Ok(true) => recognize(&app, file.clone(), mode).await,
            Ok(false) => Ok(()),
            Err(err) => Err(err),
        };
        if let Err(err) = result {
            log::error!("capture failed: {err:#}");
            show_error(&app, format!("{err:#}"), false);
        }
        // 截图用完即删
        let _ = std::fs::remove_file(&file);
    });
}

/// 收起自己的窗口，让用户框选。返回 false 表示取消，或者没有权限（已提示）。
async fn select(app: &AppHandle, file: &Path) -> anyhow::Result<bool> {
    panel::hide(app)?;
    popup::hide(app)?;
    if !Os::ensure_screen_access() {
        show_error(app, Os::WORDING.screen_access_denied.to_owned(), true);
        return Ok(false);
    }
    let file = file.to_owned();
    tauri::async_runtime::spawn_blocking(move || Os::capture_region(&file)).await?
}

fn show_error(app: &AppHandle, error: String, needs_screen_access: bool) {
    let snapshot = Snapshot {
        phase: Phase::Failed,
        error,
        needs_screen_access,
        ..Snapshot::default()
    };
    if let Err(err) = session::open(app, None, snapshot) {
        log::error!("show error failed: {err:#}");
    }
}

async fn recognize(app: &AppHandle, image: PathBuf, mode: Mode) -> anyhow::Result<()> {
    let task = session::open(app, None, Snapshot::default())?;
    let text = tauri::async_runtime::spawn_blocking(move || {
        Os::recognize_text(&image).map(paragraph::merge)
    })
    .await?;
    let text = match text {
        Ok(text) if !text.trim().is_empty() => text,
        Ok(_) => {
            session::fail(app, task, "没有识别到文字".to_owned());
            return Ok(());
        }
        Err(err) => {
            log::error!("recognize text failed: {err:#}");
            session::fail(app, task, err.to_string());
            return Ok(());
        }
    };

    let item_id = clipboard::save_text(app, &text)?;
    match mode {
        Mode::Translate => {
            session::set_original(app, task, item_id.clone(), &text, Phase::Translating);
            session::translate(app, task, item_id.as_deref(), &text, true).await;
        }
        Mode::Text => {
            clipboard::copy_text(&text)?;
            session::set_original(app, task, item_id, &text, Phase::Recognized);
        }
    }
    Ok(())
}

/// 翻译一条历史记录。图片先识别文字，识别结果作为新的文本记录保存。
pub async fn translate_item(app: &AppHandle, id: &str) -> anyhow::Result<()> {
    let (item, images_dir) = {
        let db = app.state::<Db>();
        let item = db.get(id)?.context("这条记录已不存在")?;
        (item, db.images_dir().to_owned())
    };
    match item.kind.as_str() {
        "text" => {
            panel::hide(app)?;
            let snapshot = Snapshot {
                phase: Phase::Translating,
                original: item.content.clone(),
                ..Snapshot::default()
            };
            let task = session::open(app, Some(id.to_owned()), snapshot)?;
            session::translate(app, task, Some(id), &item.content, true).await;
            Ok(())
        }
        "image" => {
            panel::hide(app)?;
            recognize(app, images_dir.join(&item.content), Mode::Translate).await
        }
        // 文件没有可翻译的内容，面板保持原样
        _ => Ok(()),
    }
}
