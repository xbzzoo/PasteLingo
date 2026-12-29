//! 前端可调用的命令。只做参数转发，逻辑在各模块里。
//!
//! 读写数据库的命令都是 async：同步命令跑在主线程上，查询再快也不该占着主线程。

use std::collections::BTreeMap;
use std::time::Duration;

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

use crate::capture;
use crate::clipboard::{self, UPDATED_EVENT};
use crate::config::{Action, Config, Period, Settings, Shortcuts};
use crate::core::accelerator::Keycaps;
use crate::core::language::{self, Lang};
use crate::db::{now_ms, Cursor, Db, Filter, ItemView, Search, TranslationView};
use crate::platform::{Os, Platform};
use crate::session::{self, Session, Snapshot};
use crate::translate::{Engines, Error, Model, Options, Translator};
use crate::ui::menu::PanelMenu;
use crate::ui::{menu, panel, popup, shortcut, storage, translator};

type CmdResult<T> = Result<T, String>;

/// 单页条数上限，防止前端传个超大值把整表拉过来。
const MAX_PAGE: u32 = 200;

fn to_msg(err: anyhow::Error) -> String {
    log::error!("{err:#}");
    format!("{err:#}")
}

/// 列表的起始时间。搜索时不受显示范围限制：显示范围是为了平时少翻几屏，搜索是为了把以前的找回来。
fn since(period: Period, search: Option<&Search>) -> i64 {
    match search {
        Some(_) => 0,
        None => period.since(now_ms()),
    }
}

/// 一页记录。`query` 为搜索框里的文字（空串即不搜），`cursor` 为上一页最后一条，首页传 null。
#[tauri::command]
pub async fn list_items(
    app: AppHandle,
    filter: Filter,
    query: String,
    cursor: Option<Cursor>,
    limit: u32,
) -> CmdResult<Vec<ItemView>> {
    let search = Search::parse(&query);
    let period = app.state::<Settings>().get().period;
    app.state::<Db>()
        .list(
            since(period, search.as_ref()),
            filter,
            search.as_ref(),
            cursor.as_ref(),
            limit.clamp(1, MAX_PAGE),
        )
        .map_err(to_msg)
}

/// 一页翻译记录，参数同 [`list_items`]。
#[tauri::command]
pub async fn list_translations(
    app: AppHandle,
    query: String,
    cursor: Option<Cursor>,
    limit: u32,
) -> CmdResult<Vec<TranslationView>> {
    let search = Search::parse(&query);
    let period = app.state::<Settings>().get().period;
    app.state::<Db>()
        .list_translations(
            since(period, search.as_ref()),
            search.as_ref(),
            cursor.as_ref(),
            limit.clamp(1, MAX_PAGE),
        )
        .map_err(to_msg)
}

#[derive(Serialize)]
pub struct Overview {
    period: Period,
    counts: BTreeMap<&'static str, i64>,
    translations: i64,
    /// 占用空间超过上限时是占用大小（如「320 MB」），提示用户清理；否则为 null
    #[serde(rename = "storageWarning")]
    storage_warning: Option<String>,
}

/// 当前显示范围，以及范围内（搜索时为全部记录中命中的）剪贴板各类型、翻译记录的条数。
#[tauri::command]
pub async fn get_overview(app: AppHandle, query: String) -> CmdResult<Overview> {
    let search = Search::parse(&query);
    let period = app.state::<Settings>().get().period;
    let since = since(period, search.as_ref());
    let db = app.state::<Db>();
    Ok(Overview {
        period,
        counts: db.counts(since, search.as_ref()).map_err(to_msg)?,
        translations: db
            .count_translations(since, search.as_ref())
            .map_err(to_msg)?,
        storage_warning: storage::warning(db.usage().map_err(to_msg)?.bytes),
    })
}

#[tauri::command]
pub async fn delete_item(app: AppHandle, id: String) -> CmdResult<()> {
    app.state::<Db>().delete(&id).map_err(to_msg)?;
    menu::refresh_usage(&app);
    Ok(())
}

#[tauri::command]
pub async fn delete_translation(app: AppHandle, id: String) -> CmdResult<()> {
    app.state::<Db>().delete_translation(&id).map_err(to_msg)?;
    menu::refresh_usage(&app);
    Ok(())
}

#[tauri::command]
pub fn hide_panel(app: AppHandle) -> CmdResult<()> {
    panel::hide(&app).map_err(to_msg)
}

/// 在面板上弹出设置菜单或清理菜单。async：弹出后主线程进入菜单的事件循环，不能在 IPC 回调里同步等它。
#[tauri::command]
pub async fn show_menu(app: AppHandle, menu: PanelMenu, x: f64, y: f64) -> CmdResult<()> {
    menu::popup_on_panel(&app, menu, x, y).map_err(to_msg)
}

/// 提示音 → 写回剪贴板 → 收起面板 →（`auto_paste` 时）模拟粘贴。
///
/// 只有键盘回车才自动粘贴；鼠标双击只复制，由用户自己粘贴。用鼠标点面板时，
/// 原 App 里的光标位置用户未必留意，直接粘进去容易落到不想要的输入框里。
///
/// 必须是 async 命令：同步命令跑在主线程上，sleep 会卡住主线程，面板就没机会真正收起。
#[tauri::command]
pub async fn paste_item(app: AppHandle, id: String, auto_paste: bool) -> CmdResult<()> {
    if app.state::<Settings>().get().paste_sound {
        Os::play_paste_sound(&app);
    }
    {
        let db = app.state::<Db>();
        let item = db
            .get(&id)
            .map_err(to_msg)?
            .ok_or_else(|| "这条记录已不存在".to_owned())?;
        clipboard::write_back(&item, db.images_dir()).map_err(to_msg)?;
        db.touch(&id).map_err(to_msg)?;
    }
    finish_paste(&app, auto_paste).await
}

/// 粘贴一条翻译记录的译文（还没有译文时粘贴原文）。
#[tauri::command]
pub async fn paste_translation(app: AppHandle, id: String, auto_paste: bool) -> CmdResult<()> {
    if app.state::<Settings>().get().paste_sound {
        Os::play_paste_sound(&app);
    }
    {
        let db = app.state::<Db>();
        let record = db
            .translation(&id)
            .map_err(to_msg)?
            .ok_or_else(|| "这条记录已不存在".to_owned())?;
        clipboard::copy_text(record.translated.as_ref().unwrap_or(&record.original))
            .map_err(to_msg)?;
        db.touch_translation(&id).map_err(to_msg)?;
    }
    finish_paste(&app, auto_paste).await
}

/// 内容已写进剪贴板：收起面板，需要时替用户按下粘贴键。
async fn finish_paste(app: &AppHandle, auto_paste: bool) -> CmdResult<()> {
    let _ = app.emit(UPDATED_EVENT, ());

    panel::hide(app).map_err(to_msg)?;
    if !auto_paste {
        return Ok(());
    }
    // hide 是派发到主线程异步执行的；不等一下，粘贴键会赶在面板交还键盘焦点之前被面板自己吃掉
    tokio::time::sleep(Duration::from_millis(60)).await;

    if Os::ensure_paste_access() {
        Os::send_paste().map_err(to_msg)?;
    } else {
        log::info!("accessibility not granted; content copied, auto paste skipped");
    }
    Ok(())
}

/// 前端启动时取一次的固定信息：按键怎么显示、主修饰键是哪个、能译成哪些语言。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Environment {
    keycaps: Keycaps,
    primary_is_meta: bool,
    /// 目标语言选项。自动的 id 为 null
    languages: Vec<Language>,
}

#[derive(Serialize)]
pub struct Language {
    id: Option<Lang>,
    name: &'static str,
}

#[tauri::command]
pub fn get_environment() -> Environment {
    Environment {
        keycaps: Os::KEYCAPS,
        primary_is_meta: Os::PRIMARY_IS_META,
        languages: std::iter::once(None)
            .chain(Lang::ALL.map(Some))
            .map(|id| Language {
                id,
                name: id.map_or(language::AUTO_NAME, Lang::name),
            })
            .collect(),
    }
}

// ---- 翻译小窗 ----

/// 小窗当前内容。窗口首次打开时页面可能晚于事件加载完，所以要能主动取一次。
#[tauri::command]
pub fn get_session(app: AppHandle) -> Snapshot {
    app.state::<Session>().snapshot()
}

/// 翻译一条剪贴板记录（图片会先识别文字）。
#[tauri::command]
pub async fn translate_item(app: AppHandle, id: String) -> CmdResult<()> {
    capture::translate_item(&app, &id).await.map_err(to_msg)
}

/// 在小窗里打开一条翻译记录；还没有译文的会重新翻译。
#[tauri::command]
pub async fn open_translation(app: AppHandle, id: String) -> CmdResult<()> {
    let record = app
        .state::<Db>()
        .translation(&id)
        .map_err(to_msg)?
        .ok_or_else(|| "这条记录已不存在".to_owned())?;
    panel::hide(&app).map_err(to_msg)?;
    session::open_record(&app, &record.original, &record.target)
        .await
        .map_err(to_msg)
}

/// 翻译（或重新翻译）小窗里的原文。
/// 重试小窗里失败的那个翻译服务。
#[tauri::command]
pub async fn retry_translation(app: AppHandle, id: String) {
    session::retry(&app, &id).await;
}

#[tauri::command]
pub async fn translate_again(app: AppHandle) {
    session::translate_current(&app).await;
}

/// 在小窗里换目标语言，并记住选择。
#[tauri::command]
pub async fn set_target(app: AppHandle, target: Option<Lang>) {
    menu::set_target(&app, target);
    session::change_target(&app, target).await;
}

/// 翻译输入框里的文字。
#[tauri::command]
pub async fn translate_input(app: AppHandle, text: String) {
    session::submit_input(&app, &text).await;
}

/// 输入框里粘贴用。macOS 上没有「编辑」菜单，系统不会替我们处理粘贴键。
#[tauri::command]
pub fn read_clipboard_text() -> String {
    clipboard::read_text()
}

/// 复制小窗里的文字并关闭小窗。
#[tauri::command]
pub fn copy_and_close(app: AppHandle, text: String) -> CmdResult<()> {
    clipboard::copy_text(&text).map_err(to_msg)?;
    popup::hide(&app).map_err(to_msg)
}

/// 只复制选中的一段，小窗保持打开。
#[tauri::command]
pub fn copy_selection(text: String) -> CmdResult<()> {
    clipboard::copy_text(&text).map_err(to_msg)
}

#[tauri::command]
pub fn hide_popup(app: AppHandle) -> CmdResult<()> {
    popup::hide(&app).map_err(to_msg)
}

/// 内容高度变了，窗口跟着变。
#[tauri::command]
pub fn resize_popup(app: AppHandle, height: f64) -> CmdResult<()> {
    popup::resize(&app, height).map_err(to_msg)
}

#[tauri::command]
pub fn open_screen_access_settings() {
    Os::open_screen_access_settings();
}

#[tauri::command]
pub fn open_language_settings() {
    Os::open_language_settings();
}

// ---- 翻译服务 ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineInfo {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    needs_key: bool,
    /// 已存过 Key。Key 本身不给前端
    has_key: bool,
    is_local: bool,
    is_llm: bool,
    selected: bool,
    /// 当前模型名，不能换模型的引擎为 null
    model: Option<String>,
    models: &'static [Model],
}

/// 从小窗打开「翻译服务」窗口。
#[tauri::command]
pub fn open_translator_settings(app: AppHandle) -> CmdResult<()> {
    popup::hide(&app).map_err(to_msg)?;
    let handle = app.clone();
    app.run_on_main_thread(move || {
        if let Err(err) = translator::open_window(&handle) {
            log::error!("open translator window failed: {err:#}");
        }
    })
    .map_err(|err| to_msg(err.into()))
}

#[tauri::command]
pub async fn get_translators(app: AppHandle) -> CmdResult<Vec<EngineInfo>> {
    let engines = app.state::<Engines>();
    let selected = engines.selected(&app.state::<Settings>().get().translators);
    let info = |engine: &dyn Translator| -> anyhow::Result<EngineInfo> {
        let options = session::engine_options(&app, engine)?;
        Ok(EngineInfo {
            id: engine.id(),
            name: engine.name(),
            description: engine.description(),
            needs_key: engine.key_url().is_some(),
            has_key: options.key.is_some(),
            is_local: engine.is_local(),
            is_llm: engine.is_llm(),
            selected: selected.iter().any(|e| e.id() == engine.id()),
            model: engine
                .default_model()
                .map(|name| options.model.unwrap_or_else(|| name.to_owned())),
            models: engine.models(),
        })
    };
    engines
        .iter()
        .map(info)
        .collect::<Result<_, _>>()
        .map_err(to_msg)
}

/// 选用的一个引擎。`key` 为空表示沿用已存的，`model` 为空表示用默认的。
#[derive(Deserialize)]
pub struct EngineChoice {
    id: String,
    key: String,
    model: String,
}

/// 选用一个或几个引擎。Key 或模型有变化的先验证，全都能用才保存。
#[tauri::command]
pub async fn save_translators(app: AppHandle, choices: Vec<EngineChoice>) -> CmdResult<()> {
    if choices.is_empty() {
        return Err("至少选一个翻译服务".to_owned());
    }
    let engines = app.state::<Engines>();
    let mut plans = Vec::new();
    for EngineChoice { id, key, model } in choices {
        let engine = engines.find(&id).ok_or("没有这个翻译服务")?;
        let saved = session::engine_options(&app, engine).map_err(to_msg)?;
        let new_key = Some(key).filter(|key| !key.is_empty() && engine.key_url().is_some());
        let options = Options {
            key: new_key.clone().or(saved.key),
            model: engine
                .default_model()
                .filter(|default| !model.is_empty() && model != *default)
                .map(|_| model),
        };
        if engine.key_url().is_some() && options.key.is_none() {
            return Err(format!("{}：{}", engine.name(), Error::MissingKey));
        }
        let changed = new_key.is_some() || options.model != saved.model;
        plans.push((engine, options, new_key, changed));
    }

    let checks = plans
        .iter()
        .map(|(engine, options, _, changed)| async move {
            if !changed {
                return Ok(());
            }
            match engine.verify(options).await {
                // 服务忙不代表填的有问题
                Ok(()) | Err(Error::RateLimited) => Ok(()),
                Err(err) => Err(format!("{}：{err}", engine.name())),
            }
        });
    join_all(checks)
        .await
        .into_iter()
        .collect::<Result<(), _>>()?;

    for (engine, _, new_key, _) in &plans {
        if let Some(key) = new_key {
            Os::set_secret(engine.id(), Some(key)).map_err(to_msg)?;
        }
    }
    app.state::<Settings>().update(|c| {
        c.translators = plans.iter().map(|(e, ..)| e.id().to_owned()).collect();
        for (engine, options, ..) in plans {
            match options.model {
                Some(model) => c.models.insert(engine.id().to_owned(), model),
                None => c.models.remove(engine.id()),
            };
        }
    });
    menu::refresh_translator(&app);
    Ok(())
}

/// 删除已存的 Key，不再选用这个引擎。一个都不剩时换回默认的。
#[tauri::command]
pub async fn delete_translator_key(app: AppHandle, id: String) -> CmdResult<()> {
    Os::set_secret(&id, None).map_err(to_msg)?;
    app.state::<Settings>().update(|c| {
        c.translators.retain(|selected| *selected != id);
        if c.translators.is_empty() {
            c.translators = Config::default().translators;
        }
    });
    menu::refresh_translator(&app);
    Ok(())
}

/// 打开窗口时试一下服务还能不能用。只查有说明网页的，其他的服务出错时自己会说清楚。
#[tauri::command]
pub async fn check_translator(app: AppHandle, id: String) -> bool {
    let engines = app.state::<Engines>();
    let Some(engine) = engines.find(&id).filter(|e| e.help_url().is_some()) else {
        return true;
    };
    engine
        .verify(&Options::default())
        .await
        .inspect_err(|err| log::warn!("{id} is unavailable: {err}"))
        .is_ok()
}

/// 打开说明服务为什么用不了的网页。
#[tauri::command]
pub async fn open_help_page(app: AppHandle, id: String) {
    let engines = app.state::<Engines>();
    if let Some(url) = engines.find(&id).and_then(|engine| engine.help_url()) {
        Os::open_url(url);
    }
}

/// 打开申请 Key 的网页。
#[tauri::command]
pub async fn open_key_page(app: AppHandle, id: String) {
    let engines = app.state::<Engines>();
    if let Some(url) = engines.find(&id).and_then(|engine| engine.key_url()) {
        Os::open_url(url);
    }
}

// ---- 快捷键 ----

#[derive(Serialize)]
pub struct ShortcutInfo {
    labels: Shortcuts,
    current: Shortcuts,
    defaults: Shortcuts,
}

#[tauri::command]
pub fn get_shortcuts(app: AppHandle) -> ShortcutInfo {
    let label = |action: Action| action.label().to_owned();
    ShortcutInfo {
        // 借用同样的字段结构，前端按键名一一对应
        labels: Shortcuts {
            panel: label(Action::Panel),
            capture_translate: label(Action::CaptureTranslate),
            input_translate: label(Action::InputTranslate),
            capture_text: label(Action::CaptureText),
        },
        current: app.state::<Settings>().get().shortcuts,
        defaults: Shortcuts::default(),
    }
}

/// 录到组合键时即时校验，错误说明直接显示给用户。
#[tauri::command]
pub fn check_shortcut(accelerator: String) -> Result<(), String> {
    shortcut::check(&accelerator)
}

#[tauri::command]
pub fn set_shortcuts(app: AppHandle, shortcuts: Shortcuts) -> Result<(), String> {
    shortcut::change(&app, shortcuts)
}

/// 关闭调用方自己的窗口（修改快捷键窗口用，免得给前端开放窗口权限）。
#[tauri::command]
pub fn close_window(window: WebviewWindow) -> CmdResult<()> {
    window.close().map_err(|err| to_msg(err.into()))
}
