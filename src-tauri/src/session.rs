//! 翻译会话：小窗里正在显示的内容，以及「原文 → 译文」这一步。
//!
//! 每次新任务会换一个编号，旧任务晚到的结果按编号丢弃，不会盖住新内容。

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::clipboard::UPDATED_EVENT;
use crate::config::Settings;
use crate::core::language::{self, Lang};
use crate::db::Db;
use crate::platform::{Os, Platform};
use crate::translate::{self, Engines, Error, Options, Translator};
use crate::ui::{menu, popup};

/// 边翻边显示时，最快多久刷新一次小窗。
const PARTIAL_INTERVAL: Duration = Duration::from_millis(60);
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
    /// 小窗里选中的目标语言，None 为自动
    pub target: Option<Lang>,
    pub original: String,
    /// 翻译中时是已经翻出来的部分
    pub translated: String,
    /// 译文由谁提供
    pub engine: String,
    pub error: String,
    /// 失败原因是没有录屏权限，界面上给出去设置的按钮
    pub needs_screen_access: bool,
    /// 失败原因是 API Key 没填或无效，界面上给出去设置的按钮
    pub needs_key: bool,
}

/// 什么情况下直接用以前的译文，不再发请求。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reuse {
    /// 打开翻译记录：存的是什么就显示什么
    Any,
    /// 平时翻译：换了翻译服务或模型就重新翻
    SameSource,
    /// 用户要求重试
    Never,
}

impl Reuse {
    fn allows(self, saved_by: &str, current: &str) -> bool {
        match self {
            Reuse::Any => true,
            Reuse::SameSource => saved_by == current,
            Reuse::Never => false,
        }
    }
}

#[derive(Default)]
struct State {
    task: u64,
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
    fn begin(&self, snapshot: Snapshot) -> u64 {
        let mut state = self.lock();
        state.task += 1;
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

    /// 换目标语言。需要重翻时返回新任务和原文：换了编号，旧语言晚到的译文就不会盖上来。
    fn change_target(&self, target: Option<Lang>) -> Option<(u64, String)> {
        let mut state = self.lock();
        state.snapshot.target = target;
        state.snapshot.version += 1;
        let snapshot = &state.snapshot;
        let translating = matches!(
            snapshot.phase,
            Phase::Translating | Phase::Translated | Phase::Failed
        );
        if snapshot.editable || !translating || snapshot.original.is_empty() {
            return None;
        }
        state.task += 1;
        Some((state.task, state.snapshot.original.clone()))
    }

    /// 任务对应的目标语言；任务已过期时返回 None。
    fn target(&self, task: u64) -> Option<Option<Lang>> {
        let state = self.lock();
        (state.task == task).then_some(state.snapshot.target)
    }

    /// 小窗关了：还在跑的任务不再更新界面。
    pub fn close(&self) {
        self.lock().task += 1;
    }
}

/// 翻译记录变了：面板刷新列表，菜单刷新占用空间。
fn notify(app: &AppHandle) {
    let _ = app.emit(UPDATED_EVENT, ());
    menu::refresh_usage(app);
}

fn publish(app: &AppHandle, snapshot: &Snapshot) {
    let _ = app.emit_to(popup::LABEL, CHANGED_EVENT, snapshot);
}

/// 换上新内容并打开小窗。
pub fn open(app: &AppHandle, snapshot: Snapshot) -> anyhow::Result<u64> {
    let session = app.state::<Session>();
    let task = session.begin(snapshot);
    publish(app, &session.snapshot());
    popup::open(app)?;
    Ok(task)
}

/// 新内容的初始状态，目标语言用用户的设置。
pub fn fresh(app: &AppHandle) -> Snapshot {
    Snapshot {
        target: app.state::<Settings>().get().target,
        ..Snapshot::default()
    }
}

/// 打开空的输入框。上次输入的内容由前端保留。
pub fn open_input(app: &AppHandle) {
    let snapshot = Snapshot {
        phase: Phase::Input,
        editable: true,
        ..fresh(app)
    };
    if let Err(err) = open(app, snapshot) {
        log::error!("open input failed: {err:#}");
    }
}

/// 打开小窗翻译一段现成的文字，翻过的直接显示。
pub async fn open_text(app: &AppHandle, text: &str) -> anyhow::Result<()> {
    let snapshot = Snapshot {
        phase: Phase::Translating,
        original: text.to_owned(),
        ..fresh(app)
    };
    let task = open(app, snapshot)?;
    translate(app, task, text, Reuse::SameSource).await;
    Ok(())
}

/// 打开一条翻译记录。它译成的语言与现在的设置不同时，以记录为准，不改设置。
pub async fn open_record(app: &AppHandle, text: &str, target: &str) -> anyhow::Result<()> {
    let mut snapshot = Snapshot {
        phase: Phase::Translating,
        original: text.to_owned(),
        ..fresh(app)
    };
    let current = snapshot
        .target
        .unwrap_or_else(|| language::target_for(text));
    if let Some(lang) = Lang::from_id(target).filter(|lang| *lang != current) {
        snapshot.target = Some(lang);
    }
    let task = open(app, snapshot)?;
    translate(app, task, text, Reuse::Any).await;
    Ok(())
}

/// 在小窗里换目标语言。截图和历史记录立刻按新语言重翻；
/// 输入框里的文字可能已经改过，由前端拿着最新的内容重新提交。
pub async fn change_target(app: &AppHandle, target: Option<Lang>) {
    let session = app.state::<Session>();
    let Some((task, text)) = session.change_target(target) else {
        publish(app, &session.snapshot());
        return;
    };
    publish(app, &session.snapshot());
    translate(app, task, &text, Reuse::SameSource).await;
}

/// 翻译输入框里的文字。小窗已经开着，只换内容。
pub async fn submit_input(app: &AppHandle, text: &str) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let session = app.state::<Session>();
    let task = session.begin(Snapshot {
        phase: Phase::Translating,
        editable: true,
        target: session.snapshot().target,
        original: text.to_owned(),
        ..Snapshot::default()
    });
    publish(app, &session.snapshot());
    translate(app, task, text, Reuse::SameSource).await;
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

/// 识别完成，记下原文。
pub fn set_original(app: &AppHandle, task: u64, text: &str, phase: Phase) {
    update(app, task, |s| {
        s.original = text.to_owned();
        s.phase = phase;
    });
}

pub fn fail(app: &AppHandle, task: u64, message: String) {
    update(app, task, |s| {
        s.phase = Phase::Failed;
        s.error = message;
    });
}

/// 用户给引擎填的设置：Key 在系统密钥库里以引擎 id 命名，模型名在配置里。
pub fn engine_options(app: &AppHandle, engine: &dyn Translator) -> anyhow::Result<Options> {
    Ok(Options {
        key: match engine.key_url() {
            Some(_) => Os::secret(engine.id())?,
            None => None,
        },
        model: app
            .state::<Settings>()
            .get()
            .models
            .get(engine.id())
            .cloned(),
    })
}

/// 翻译并显示，同时存进翻译记录。`reuse` 决定能不能用以前的译文。
pub async fn translate(app: &AppHandle, task: u64, text: &str, reuse: Reuse) {
    let engines = app.state::<Engines>();
    let db = app.state::<Db>();
    let target = app
        .state::<Session>()
        .target(task)
        .unwrap_or_else(|| app.state::<Settings>().get().target)
        .unwrap_or_else(|| language::target_for(text));
    let done = |engine: &str, translated: String| {
        let engine = engines.pick(engine).name().to_owned();
        update(app, task, |s| {
            s.phase = Phase::Translated;
            s.engine = engine;
            s.translated = translated;
        });
    };

    let recorded = if translate::fits(text) {
        db.record_translation(text, target.id(), app.state::<Settings>().get().max_items)
            .inspect_err(|err| log::error!("record translation failed: {err:#}"))
            .ok()
    } else {
        None // 太长，下面会直接报错，不必存
    };
    notify(app);
    let (record_id, saved) = recorded.map_or((None, None), |r| (Some(r.id), r.saved));
    let id = app.state::<Settings>().get().translator;
    let engine = engines.pick(&id);
    let options = engine_options(app, engine).unwrap_or_else(|err| {
        log::error!("read settings of {id} failed: {err:#}");
        Options::default()
    });
    let source = engine.source(&options);
    if let Some((by, translated)) = saved.filter(|(by, _)| reuse.allows(by, &source)) {
        return done(&by, translated);
    }

    update(app, task, |s| {
        s.phase = Phase::Translating;
        s.engine = engine.name().to_owned();
        s.error.clear();
        s.needs_key = false;
        s.translated.clear();
    });

    let last_shown = Mutex::new(Instant::now());
    let show_partial = |translated: &str| {
        let mut last = last_shown.lock().unwrap_or_else(|p| p.into_inner());
        if last.elapsed() >= PARTIAL_INTERVAL {
            *last = Instant::now();
            update(app, task, |s| s.translated = translated.to_owned());
        }
    };
    let result = engines
        .translate(&id, text, target, &options, &show_partial)
        .await;
    match result {
        Ok(translated) => {
            // 小窗已经关掉也照存：请求已经发出去了，下次不必再翻一遍
            if let Some(record_id) = record_id {
                match db.finish_translation(&record_id, &source, &translated) {
                    Ok(()) => notify(app),
                    Err(err) => log::error!("save translation failed: {err:#}"),
                }
            }
            done(engine.id(), translated);
        }
        Err(err) => {
            if let Error::Network(detail) = &err {
                log::warn!("translate via {} failed: {detail}", engine.id());
            }
            let needs_key = matches!(err, Error::MissingKey | Error::InvalidKey);
            update(app, task, |s| {
                s.phase = Phase::Failed;
                s.translated.clear();
                s.error = err.to_string();
                s.needs_key = needs_key;
            });
        }
    }
}

/// 翻译小窗里现有的原文：取字之后想看译文，或失败后重试。
pub async fn translate_again(app: &AppHandle) {
    let (task, text) = {
        let session = app.state::<Session>();
        let state = session.lock();
        (state.task, state.snapshot.original.clone())
    };
    if !text.is_empty() {
        translate(app, task, &text, Reuse::Never).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_target_retranslates_only_when_there_is_a_translation() {
        let session = Session::default();
        let task = session.begin(Snapshot::default());
        assert!(session.change_target(Some(Lang::Ja)).is_none(), "还在识别");
        assert_eq!(
            session.target(task),
            Some(Some(Lang::Ja)),
            "识别完按新语言翻"
        );

        session.update(task, |s| {
            s.phase = Phase::Translating;
            s.original = "hi".into();
        });
        let (new, text) = session.change_target(None).unwrap();
        assert_eq!(text, "hi");
        assert!(session.update(task, |_| {}).is_none(), "旧语言的结果作废");
        assert_eq!(session.target(new), Some(None));

        session.update(new, |s| s.editable = true);
        assert!(session.change_target(Some(Lang::Ko)).is_none());
    }

    #[test]
    fn switching_engine_retranslates_but_records_open_as_saved() {
        assert!(Reuse::SameSource.allows("glm", "glm"));
        assert!(!Reuse::SameSource.allows("microsoft", "glm"));
        assert!(Reuse::Any.allows("microsoft", "glm"));
        assert!(!Reuse::Never.allows("glm", "glm"));
    }

    #[test]
    fn stale_task_cannot_touch_new_content() {
        let session = Session::default();
        let old = session.begin(Snapshot::default());
        let new = session.begin(Snapshot::default());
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
