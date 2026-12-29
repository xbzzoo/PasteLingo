//! 翻译会话：小窗里正在显示的内容，以及「原文 → 译文」这一步。
//!
//! 每次新任务会换一个编号，旧任务晚到的结果按编号丢弃，不会盖住新内容。

use std::sync::{Mutex, MutexGuard};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::clipboard::{self, UPDATED_EVENT};
use crate::config::Settings;
use crate::core::language;
use crate::db::Db;
use crate::translate::{Engines, Error};
use crate::ui::popup;

const CHANGED_EVENT: &str = "session://changed";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    #[default]
    Recognizing,
    /// 等用户在输入框里打字
    Input,
    Translating,
    /// 有译文
    Translated,
    /// 只取字，没有译文
    Recognized,
    Failed,
}

/// 发给前端的完整状态。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// 前端据此判断是不是新任务，丢弃乱序的旧状态
    pub version: u64,
    pub phase: Phase,
    /// 原文是用户输入的，显示成输入框，可以改了再翻
    pub editable: bool,
    pub original: String,
    pub translated: String,
    /// 译文由谁提供
    pub engine: String,
    pub error: String,
    /// 失败原因是没有录屏权限，界面上给出去设置的按钮
    pub needs_screen_access: bool,
}

#[derive(Default)]
struct State {
    task: u64,
    item_id: Option<String>,
    snapshot: Snapshot,
}

#[derive(Default)]
pub struct Session(Mutex<State>);

impl Session {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn snapshot(&self) -> Snapshot {
        self.lock().snapshot.clone()
    }

    /// 开始一个新任务，返回任务编号。
    fn begin(&self, item_id: Option<String>, snapshot: Snapshot) -> u64 {
        let mut state = self.lock();
        state.task += 1;
        state.item_id = item_id;
        let version = state.snapshot.version + 1;
        state.snapshot = Snapshot {
            version,
            ..snapshot
        };
        state.task
    }

    /// 修改当前内容；任务已过期时什么也不做，返回 None。
    fn update(&self, task: u64, change: impl FnOnce(&mut Snapshot)) -> Option<Snapshot> {
        let mut state = self.lock();
        if state.task != task {
            return None;
        }
        change(&mut state.snapshot);
        state.snapshot.version += 1;
        Some(state.snapshot.clone())
    }

    /// 小窗关了：还在跑的任务不再更新界面。
    pub fn close(&self) {
        self.lock().task += 1;
    }
}

fn publish(app: &AppHandle, snapshot: &Snapshot) {
    let _ = app.emit_to(popup::LABEL, CHANGED_EVENT, snapshot);
}

/// 换上新内容并打开小窗。
pub fn open(app: &AppHandle, item_id: Option<String>, snapshot: Snapshot) -> anyhow::Result<u64> {
    let session = app.state::<Session>();
    let task = session.begin(item_id, snapshot);
    publish(app, &session.snapshot());
    popup::open(app)?;
    Ok(task)
}

/// 打开空的输入框。上次输入的内容由前端保留。
pub fn open_input(app: &AppHandle) {
    let snapshot = Snapshot {
        phase: Phase::Input,
        editable: true,
        ..Snapshot::default()
    };
    if let Err(err) = open(app, None, snapshot) {
        log::error!("open input failed: {err:#}");
    }
}

/// 翻译输入框里的文字，和截图识别的一样进历史。小窗已经开着，只换内容。
pub async fn submit_input(app: &AppHandle, text: &str) -> anyhow::Result<()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(());
    }
    let item_id = clipboard::save_text(app, text)?;
    let session = app.state::<Session>();
    let task = session.begin(
        item_id.clone(),
        Snapshot {
            phase: Phase::Translating,
            editable: true,
            original: text.to_owned(),
            ..Snapshot::default()
        },
    );
    publish(app, &session.snapshot());
    translate(app, task, item_id.as_deref(), text, true).await;
    Ok(())
}

/// 更新小窗内容，返回任务是否仍然有效。
pub fn update(app: &AppHandle, task: u64, change: impl FnOnce(&mut Snapshot)) -> bool {
    match app.state::<Session>().update(task, change) {
        Some(snapshot) => {
            publish(app, &snapshot);
            true
        }
        None => false,
    }
}

/// 识别完成，记下原文和它在历史里的记录。
pub fn set_original(app: &AppHandle, task: u64, item_id: Option<String>, text: &str, phase: Phase) {
    update(app, task, |s| {
        s.original = text.to_owned();
        s.phase = phase;
    });
    let session = app.state::<Session>();
    let mut state = session.lock();
    if state.task == task {
        state.item_id = item_id;
    }
}

pub fn fail(app: &AppHandle, task: u64, message: String) {
    update(app, task, |s| {
        s.phase = Phase::Failed;
        s.error = message;
    });
}

/// 翻译并显示。`reuse` 为 true 时优先用历史里存过的译文，不再发请求。
pub async fn translate(app: &AppHandle, task: u64, item_id: Option<&str>, text: &str, reuse: bool) {
    let engines = app.state::<Engines>();
    let db = app.state::<Db>();
    let target = language::target_for(text);
    let done = |engine: &str, translated: String| {
        let engine = engines.pick(engine).name().to_owned();
        update(app, task, |s| {
            s.phase = Phase::Translated;
            s.engine = engine;
            s.translated = translated;
        });
    };

    if let Some(id) = item_id.filter(|_| reuse) {
        match db.translation(id, target.id()) {
            Ok(Some((engine, saved))) => return done(&engine, saved),
            Ok(None) => {}
            Err(err) => log::warn!("read saved translation failed: {err:#}"),
        }
    }

    let id = app.state::<Settings>().get().translator;
    let engine = engines.pick(&id);
    update(app, task, |s| {
        s.phase = Phase::Translating;
        s.engine = engine.name().to_owned();
        s.error.clear();
        s.translated.clear();
    });

    match engines.translate(&id, text, target).await {
        Ok(translated) => {
            // 小窗已经关掉也照存：请求已经发出去了，下次不必再翻一遍
            if let Some(item_id) = item_id {
                match db.save_translation(item_id, target.id(), engine.id(), &translated) {
                    Ok(()) => {
                        let _ = app.emit(UPDATED_EVENT, ());
                    }
                    Err(err) => log::error!("save translation failed: {err:#}"),
                }
            }
            done(engine.id(), translated);
        }
        Err(err) => {
            if let Error::Network(detail) = &err {
                log::warn!("translate via {} failed: {detail}", engine.id());
            }
            fail(app, task, err.to_string());
        }
    }
}

/// 翻译小窗里现有的原文：取字之后想看译文，或失败后重试。
pub async fn translate_again(app: &AppHandle) {
    let (task, item_id, text) = {
        let session = app.state::<Session>();
        let state = session.lock();
        (
            state.task,
            state.item_id.clone(),
            state.snapshot.original.clone(),
        )
    };
    if !text.is_empty() {
        translate(app, task, item_id.as_deref(), &text, false).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_task_cannot_touch_new_content() {
        let session = Session::default();
        let old = session.begin(None, Snapshot::default());
        let new = session.begin(None, Snapshot::default());
        assert!(session
            .update(old, |s| s.translated = "旧".into())
            .is_none());
        let before = session.snapshot().version;
        assert!(session
            .update(new, |s| s.translated = "新".into())
            .is_some());
        assert_eq!(session.snapshot().translated, "新");
        assert!(session.snapshot().version > before);

        session.close();
        assert!(session.update(new, |s| s.translated.clear()).is_none());
        assert_eq!(session.snapshot().translated, "新");
    }
}
