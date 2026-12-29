//! 菜单：托盘图标的菜单，以及面板右上角「⋯」弹出的同一套选项
//! （托盘图标隐藏后，面板里的「⋯」就是唯一入口）。
//!
//! 托盘菜单按剪贴板、翻译两个功能分组。两个菜单共用同一批菜单项实例（muda 允许一个菜单项挂在多个菜单下，状态自动同步），
//! 勾选状态、占用空间的文字只改一处。

use serde::Deserialize;
use tauri::image::Image;
use tauri::menu::{
    CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
};
use tauri::tray::{TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalPosition, Manager, Wry};

use super::{panel, shortcut, translator};
use crate::capture::{self, Mode};
use crate::clipboard::UPDATED_EVENT;
use crate::config::{Action, Config, Period, Settings};
use crate::core::accelerator;
use crate::core::language::{self, Lang};
use crate::db::{now_ms, Db, Records};
use crate::platform::{Autostart, Os, Platform};
use crate::session;
use crate::translate::Engines;

/// 显示范围变了，前端回到第一页重新加载。
pub const SETTINGS_EVENT: &str = "settings://changed";

/// 显示给用户的产品名，与 tauri.conf.json 的 productName 一致。
const APP_NAME: &str = "PasteLingo";
const TRAY_ID: &str = "main";
/// 占用超过它就醒目地提示清理。
const STORAGE_LIMIT: u64 = 300_000_000;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// 按时间清理的档位：删除「最近一次使用早于 N 之前」的记录。
#[derive(Debug, Clone, Copy)]
enum Age {
    Day,
    Week,
    Month,
    All,
}

impl Age {
    const ALL: [Age; 4] = [Age::Day, Age::Week, Age::Month, Age::All];

    fn id(self) -> &'static str {
        match self {
            Age::Day => "day",
            Age::Week => "week",
            Age::Month => "month",
            Age::All => "all",
        }
    }

    /// 菜单文字写完整句子：末尾带「…」的写法会被看成文字没显示全。
    fn menu_label(self) -> &'static str {
        match self {
            Age::Day => "删除 24 小时前的记录",
            Age::Week => "删除一周前的记录",
            Age::Month => "删除一个月前的记录",
            Age::All => "删除全部记录",
        }
    }

    /// 用在「…的记录」前面的时间描述。
    fn describe(self) -> &'static str {
        match self {
            Age::Day => " 24 小时前",
            Age::Week => "一周前",
            Age::Month => "一个月前",
            Age::All => "全部",
        }
    }

    fn before(self, now: i64) -> i64 {
        match self {
            Age::Day => now - DAY_MS,
            Age::Week => now - 7 * DAY_MS,
            Age::Month => now - 30 * DAY_MS,
            Age::All => i64::MAX,
        }
    }
}

fn target_id(target: Option<Lang>) -> String {
    format!("target:{}", target.map_or("auto", Lang::id))
}

fn clean_id(records: Records, age: Age) -> String {
    let records = match records {
        Records::Clipboard => "clipboard",
        Records::Translation => "translation",
    };
    format!("clean:{records}:{}", age.id())
}

fn parse_clean_id(id: &str) -> Option<(Records, Age)> {
    [Records::Clipboard, Records::Translation]
        .into_iter()
        .flat_map(|records| Age::ALL.map(|age| (records, age)))
        .find(|&(records, age)| clean_id(records, age) == id)
}

/// 「清理…」子菜单，两类记录各一个。
fn clean_menu(app: &AppHandle, records: Records) -> tauri::Result<Submenu<Wry>> {
    let title = match records {
        Records::Clipboard => "清理剪贴板记录",
        Records::Translation => "清理翻译记录",
    };
    let menu = Submenu::new(app, title, true)?;
    for age in Age::ALL {
        if let Age::All = age {
            menu.append(&PredefinedMenuItem::separator(app)?)?;
        }
        let id = clean_id(records, age);
        menu.append(&MenuItem::with_id(
            app,
            id,
            age.menu_label(),
            true,
            None::<&str>,
        )?)?;
    }
    Ok(menu)
}

pub struct AppMenu {
    panel_menu: Menu<Wry>,
    /// 点面板上的占用提示时弹出，只有清理选项
    clean_menu: Menu<Wry>,
    periods: Vec<(Period, CheckMenuItem<Wry>)>,
    /// 目标语言，None 为自动
    targets: Vec<(Option<Lang>, CheckMenuItem<Wry>)>,
    /// 当前翻译服务，点开可更换
    translator: MenuItem<Wry>,
    usage: MenuItem<Wry>,
    sound: CheckMenuItem<Wry>,
    show_tray: CheckMenuItem<Wry>,
    /// 带快捷键的入口，与 `Action::ALL` 一一对应
    actions: Vec<(Action, MenuItem<Wry>)>,
    autostart: CheckMenuItem<Wry>,
}

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let config = app.state::<Settings>().get();

    let period_title = MenuItem::with_id(app, "period", "显示范围", false, None::<&str>)?;
    let periods = Period::ALL
        .into_iter()
        .map(|period| {
            let id = format!("period:{}", period.id());
            let checked = period == config.period;
            CheckMenuItem::with_id(app, id, period.label(), true, checked, None::<&str>)
                .map(|item| (period, item))
        })
        .collect::<tauri::Result<Vec<_>>>()?;

    let usage = MenuItem::with_id(app, "usage", "已占用 …", false, None::<&str>)?;
    let clean_clipboard = clean_menu(app, Records::Clipboard)?;
    let clean_translations = clean_menu(app, Records::Translation)?;

    let translator_item =
        MenuItem::with_id(app, "translator", translator_label(app), true, None::<&str>)?;
    let target_menu = Submenu::new(app, "翻译成", true)?;
    let targets = std::iter::once(None)
        .chain(Lang::ALL.map(Some))
        .map(|target| {
            let name = target.map_or(language::AUTO_NAME, Lang::name);
            let checked = target == config.target;
            let item =
                CheckMenuItem::with_id(app, target_id(target), name, true, checked, None::<&str>)?;
            target_menu.append(&item)?;
            if target.is_none() {
                target_menu.append(&PredefinedMenuItem::separator(app)?)?;
            }
            Ok((target, item))
        })
        .collect::<tauri::Result<Vec<_>>>()?;

    let sound = CheckMenuItem::with_id(
        app,
        "sound",
        "粘贴时播放音效",
        true,
        config.paste_sound,
        None::<&str>,
    )?;
    let show_tray = CheckMenuItem::with_id(
        app,
        "tray",
        format!("在{}显示图标", Os::WORDING.tray_place),
        true,
        config.show_tray_icon,
        None::<&str>,
    )?;
    let change_shortcut = MenuItem::with_id(app, "shortcut", "修改快捷键", true, None::<&str>)?;
    let autostart_status = Os::autostart();
    let supported = autostart_status != Autostart::Unsupported;
    let autostart = CheckMenuItem::with_id(
        app,
        "autostart",
        if supported {
            "开机自动启动"
        } else {
            Os::WORDING.autostart_unsupported
        },
        supported,
        autostart_status == Autostart::Enabled,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "quit", format!("退出 {APP_NAME}"), true, None::<&str>)?;
    let actions = Action::ALL
        .into_iter()
        .map(|action| {
            let label = action_label(&config, action);
            MenuItem::with_id(app, action_id(action), label, true, None::<&str>)
                .map(|item| (action, item))
        })
        .collect::<tauri::Result<Vec<_>>>()?;

    let separator = || PredefinedMenuItem::separator(app);
    let heading = |text: &str| MenuItem::new(app, text, false, None::<&str>);
    let action = |wanted: Action| {
        let (_, item) = actions
            .iter()
            .find(|(action, _)| *action == wanted)
            .expect("every action has a menu item");
        item
    };
    // 两个菜单末尾相同的部分；分隔线各建一份，其余菜单项共用
    let append_settings = |menu: &Menu<Wry>| -> tauri::Result<()> {
        menu.append_items(&[
            &change_shortcut,
            &autostart,
            &sound,
            &show_tray,
            &separator()?,
            &quit,
        ])
    };

    // 托盘菜单按功能分组：剪贴板、翻译、通用
    let period_items: Vec<&dyn IsMenuItem<Wry>> = periods
        .iter()
        .map(|(_, item)| item as &dyn IsMenuItem<Wry>)
        .collect();
    let period_menu = Submenu::with_items(app, "显示范围", true, &period_items)?;
    let open_translations =
        MenuItem::with_id(app, "open:translations", "打开翻译记录", true, None::<&str>)?;
    let tray_menu = Menu::with_items(
        app,
        &[
            &heading("剪贴板")?,
            action(Action::Panel),
            action(Action::CaptureText),
            &clean_clipboard,
            &separator()?,
            &heading("翻译")?,
            action(Action::CaptureTranslate),
            action(Action::InputTranslate),
            &target_menu,
            &translator_item,
            &open_translations,
            &clean_translations,
            &separator()?,
            &period_menu,
            &usage,
        ],
    )?;
    append_settings(&tray_menu)?;

    let panel_menu = Menu::with_items(app, &[&period_title])?;
    panel_menu.append_items(&period_items)?;
    panel_menu.append_items(&[
        &separator()?,
        &target_menu,
        &translator_item,
        &separator()?,
        &usage,
        &clean_clipboard,
        &clean_translations,
        &separator()?,
    ])?;
    append_settings(&panel_menu)?;
    let clean_menu = Menu::with_items(app, &[&clean_clipboard, &clean_translations])?;

    let tray = TrayIconBuilder::with_id(TRAY_ID)
        .icon(Image::from_bytes(include_bytes!("../../icons/tray.png"))?)
        .icon_as_template(true)
        .tooltip(APP_NAME)
        .menu(&tray_menu)
        // 用户可能在系统设置里改了登录项：鼠标移到图标上（点开菜单之前）就重新读一次
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Enter { .. } = event {
                sync_autostart(tray.app_handle());
            }
        })
        .build(app)?;
    tray.set_visible(config.show_tray_icon || !shortcut::is_registered(app))?;

    app.manage(AppMenu {
        panel_menu,
        clean_menu,
        periods,
        targets,
        translator: translator_item,
        usage,
        sound,
        show_tray,
        actions,
        autostart,
    });
    // 托盘菜单和面板弹出菜单的点击都走这一个全局回调（在主线程上执行）
    app.on_menu_event(handle_menu_event);
    refresh_usage(app);
    Ok(())
}

/// 面板上能弹出的菜单。
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelMenu {
    Settings,
    Clean,
}

/// 在面板上弹出菜单，坐标是相对面板左上角的逻辑坐标。
pub fn popup_on_panel(app: &AppHandle, which: PanelMenu, x: f64, y: f64) -> anyhow::Result<()> {
    let window = app
        .get_webview_window(panel::LABEL)
        .ok_or_else(|| anyhow::anyhow!("main window not found"))?;
    sync_autostart(app);
    let menu = app.state::<AppMenu>();
    let menu = match which {
        PanelMenu::Settings => &menu.panel_menu,
        PanelMenu::Clean => &menu.clean_menu,
    };
    window.popup_menu_at(menu, LogicalPosition::new(x, y))?;
    Ok(())
}

/// 重新计算占用空间并更新菜单文字。入库、删除、清理之后调用。
pub fn refresh_usage(app: &AppHandle) {
    // 剪贴板监听可能比菜单先跑起来
    let Some(menu) = app.try_state::<AppMenu>() else {
        return;
    };
    match app.state::<Db>().usage() {
        Ok(usage) => {
            let warning = storage_warning(usage.bytes);
            // 平时只是一行灰字；超限时变成可点的，点了打开面板去清理
            let enabled = warning.is_some();
            let text = match warning {
                Some(size) => format!("⚠️ 已占用 {size}，建议清理"),
                None => format!(
                    "已占用 {} · 剪贴板 {} 条 · 翻译 {} 条",
                    format_bytes(usage.bytes),
                    format_count(usage.items),
                    format_count(usage.translations)
                ),
            };
            let result = menu
                .usage
                .set_text(text)
                .and_then(|()| menu.usage.set_enabled(enabled));
            if let Err(err) = result {
                log::warn!("update usage menu item failed: {err}");
            }
        }
        Err(err) => log::warn!("compute storage usage failed: {err:#}"),
    }
}

/// 显示或隐藏托盘图标，并记住选择。
pub fn set_tray_visible(app: &AppHandle, visible: bool) {
    let settings = app.state::<Settings>();
    if settings.get().show_tray_icon == visible {
        return;
    }
    let config = settings.update(|c| c.show_tray_icon = visible);
    apply_tray_visibility(app, &config);
    sync_checks(app, &config);
}

/// 快捷键没注册上时强制显示图标，否则就没有入口打开面板了。
fn apply_tray_visibility(app: &AppHandle, config: &Config) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let visible = config.show_tray_icon || !shortcut::is_registered(app);
        if let Err(err) = tray.set_visible(visible) {
            log::error!("set tray visibility failed: {err}");
        }
    }
}

/// 快捷键变化（修改、注册失败、恢复）后，更新菜单上显示的快捷键和图标显隐。
pub fn refresh_shortcut(app: &AppHandle) {
    let Some(menu) = app.try_state::<AppMenu>() else {
        return;
    };
    let config = app.state::<Settings>().get();
    for (action, item) in &menu.actions {
        if let Err(err) = item.set_text(action_label(&config, *action)) {
            log::warn!("update menu item failed: {err}");
        }
    }
    apply_tray_visibility(app, &config);
}

fn translator_label(app: &AppHandle) -> String {
    let id = app.state::<Settings>().get().translator;
    format!("翻译服务：{}", app.state::<Engines>().pick(&id).name())
}

/// 换了翻译服务后更新菜单文字。
pub fn refresh_translator(app: &AppHandle) {
    if let Err(err) = app
        .state::<AppMenu>()
        .translator
        .set_text(translator_label(app))
    {
        log::warn!("update translator menu item failed: {err}");
    }
}

fn action_id(action: Action) -> &'static str {
    match action {
        Action::Panel => "open",
        Action::CaptureTranslate => "capture:translate",
        Action::InputTranslate => "input:translate",
        Action::CaptureText => "capture:text",
    }
}

fn action_label(config: &Config, action: Action) -> String {
    format!(
        "{}    {}",
        action.label(),
        accelerator::pretty(config.shortcuts.get(action), &Os::KEYCAPS)
    )
}

fn open_panel(app: &AppHandle, tab: Records) {
    if let Err(err) = panel::show(app, tab) {
        log::error!("show panel from menu failed: {err:#}");
    }
}

fn handle_menu_event(app: &AppHandle, event: MenuEvent) {
    let id = event.id().as_ref();
    match id {
        "open" | "usage" => open_panel(app, Records::Clipboard),
        "open:translations" => open_panel(app, Records::Translation),
        "capture:translate" => capture::start(app, Mode::Translate),
        "capture:text" => capture::start(app, Mode::Text),
        "input:translate" => session::open_input(app),
        "quit" => app.exit(0),
        "sound" => {
            let config = app
                .state::<Settings>()
                .update(|c| c.paste_sound = !c.paste_sound);
            sync_checks(app, &config);
        }
        "tray" => toggle_tray(app),
        "autostart" => toggle_autostart(app),
        "translator" => {
            if let Err(err) = translator::open_window(app) {
                log::error!("open translator window failed: {err:#}");
            }
        }
        "shortcut" => {
            if let Err(err) = shortcut::open_window(app) {
                log::error!("open shortcut window failed: {err:#}");
            }
        }
        _ => {
            if let Some(period) = Period::ALL
                .into_iter()
                .find(|p| id.strip_prefix("period:") == Some(p.id()))
            {
                set_period(app, period);
            } else if let Some(target) = std::iter::once(None)
                .chain(Lang::ALL.map(Some))
                .find(|target| target_id(*target) == id)
            {
                set_target(app, target);
            } else if let Some((records, age)) = parse_clean_id(id) {
                clean(app, records, age);
            }
        }
    }
}

/// 点击勾选项时 muda 已经自己翻转了勾选状态，这里统一按配置重新校正一遍
/// （单选组要取消其他项；用户取消操作时要翻回去）。
fn sync_checks(app: &AppHandle, config: &Config) {
    let menu = app.state::<AppMenu>();
    let results = menu
        .periods
        .iter()
        .map(|(period, item)| item.set_checked(*period == config.period))
        .chain(
            menu.targets
                .iter()
                .map(|(target, item)| item.set_checked(*target == config.target)),
        )
        .chain([
            menu.sound.set_checked(config.paste_sound),
            menu.show_tray.set_checked(config.show_tray_icon),
        ]);
    for result in results {
        if let Err(err) = result {
            log::warn!("sync menu check state failed: {err}");
        }
    }
}

/// 开机自动启动的勾选状态以系统为准。
fn sync_autostart(app: &AppHandle) {
    let Some(menu) = app.try_state::<AppMenu>() else {
        return;
    };
    let enabled = Os::autostart() == Autostart::Enabled;
    if let Err(err) = menu.autostart.set_checked(enabled) {
        log::warn!("sync autostart menu item failed: {err}");
    }
}

fn toggle_autostart(app: &AppHandle) {
    let enable = Os::autostart() != Autostart::Enabled;
    match Os::set_autostart(enable) {
        Ok(()) => log::info!("autostart {}", if enable { "enabled" } else { "disabled" }),
        Err(err) => {
            log::error!("set autostart {enable} failed: {err:#}");
            Os::inform(
                "开机自动启动设置失败",
                &format!("{err}\n{}", Os::WORDING.autostart_manual),
            );
        }
    }
    // 之前在系统设置里被关掉过的，要用户去那边重新打开，App 自己改不了
    if enable && Os::autostart() == Autostart::RequiresApproval {
        let go = Os::confirm(
            "需要在系统设置里打开",
            &format!("{APP_NAME} 已加入登录项，但之前在系统设置里被关掉了，需要你在那边重新打开。"),
            "去设置",
            false,
        );
        if go {
            Os::open_autostart_settings();
        }
    }
    sync_autostart(app);
}

fn set_period(app: &AppHandle, period: Period) {
    let config = app.state::<Settings>().update(|c| c.period = period);
    sync_checks(app, &config);
    let _ = app.emit_to(panel::LABEL, SETTINGS_EVENT, ());
}

/// 记住目标语言，之后的翻译都用它。菜单和翻译小窗里都能改。
pub fn set_target(app: &AppHandle, target: Option<Lang>) {
    let config = app.state::<Settings>().update(|c| c.target = target);
    sync_checks(app, &config);
}

fn toggle_tray(app: &AppHandle) {
    let settings = app.state::<Settings>();
    let show = !settings.get().show_tray_icon;
    if !show {
        let shortcut = accelerator::pretty(&settings.get().shortcuts.panel, &Os::KEYCAPS);
        let allowed = if shortcut::is_registered(app) {
            Os::confirm(
                &format!("隐藏{}图标？", Os::WORDING.tray_place),
                &format!(
                    "隐藏后按 {shortcut} 打开面板，点面板右上角的「⋯」可以重新显示图标。\n再次打开 {APP_NAME} 也会恢复图标。"
                ),
                "隐藏",
                false,
            )
        } else {
            Os::inform(
                &format!("现在不能隐藏{}图标", Os::WORDING.tray_place),
                &format!(
                    "快捷键 {shortcut} 没有注册成功（可能被别的 App 占用），隐藏后就没有入口打开面板了。\n可以先在菜单里「修改快捷键」换一个。"
                ),
            );
            false
        };
        if !allowed {
            sync_checks(app, &settings.get());
            return;
        }
    }
    set_tray_visible(app, show);
}

fn clean(app: &AppHandle, records: Records, age: Age) {
    let db = app.state::<Db>();
    let name = match records {
        Records::Clipboard => "剪贴板",
        Records::Translation => "翻译",
    };
    let before = age.before(now_ms());
    let stats = match db.stats_before(records, before) {
        Ok(stats) => stats,
        Err(err) => {
            log::error!("count items to clean failed: {err:#}");
            return;
        }
    };
    if stats.count == 0 {
        let message = match age {
            Age::All => format!("{name}记录是空的。"),
            _ => format!("没有{}的{name}记录。", age.describe()),
        };
        Os::inform("没有可清理的记录", &message);
        return;
    }

    let title = format!(
        "删除{}的 {} 条{name}记录？",
        age.describe(),
        format_count(stats.count)
    );
    let message = format!("大约释放 {}，删除后无法恢复。", format_bytes(stats.bytes));
    if !Os::confirm(&title, &message, "删除", true) {
        return;
    }

    // VACUUM 可能要几百毫秒，别卡主线程
    let app = app.clone();
    std::thread::spawn(move || {
        match app.state::<Db>().delete_before(records, before) {
            Ok(deleted) => log::info!("cleaned {deleted} {records:?} records ({})", age.id()),
            Err(err) => log::error!("clean history failed: {err:#}"),
        }
        let _ = app.emit(UPDATED_EVENT, ());
        refresh_usage(&app);
    });
}

/// 占用超过上限时返回占用大小的文字，否则为 None。
pub fn storage_warning(bytes: u64) -> Option<String> {
    (bytes > STORAGE_LIMIT).then(|| format_bytes(bytes))
}

/// 与访达一致按 1000 进位。
fn format_bytes(bytes: u64) -> String {
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB"] {
        value /= 1000.0;
        unit = next;
        if value < 1000.0 {
            break;
        }
    }
    if value < 100.0 {
        format!("{value:.1} {unit}")
    } else {
        format!("{value:.0} {unit}")
    }
}

fn format_count(count: i64) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_ids_round_trip() {
        let (records, age) = parse_clean_id("clean:translation:week").unwrap();
        assert_eq!(records, Records::Translation);
        assert_eq!(age.id(), "week");
        assert!(parse_clean_id("clean:week").is_none());
    }

    #[test]
    fn warns_only_above_the_limit() {
        assert_eq!(storage_warning(STORAGE_LIMIT), None);
        assert_eq!(storage_warning(320_000_000).as_deref(), Some("320 MB"));
    }

    #[test]
    fn formats_bytes_like_finder() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1_500), "1.5 KB");
        assert_eq!(format_bytes(12_345_678), "12.3 MB");
        assert_eq!(format_bytes(345_000_000), "345 MB");
        assert_eq!(format_bytes(2_100_000_000), "2.1 GB");
    }

    #[test]
    fn formats_count_with_separators() {
        assert_eq!(format_count(7), "7");
        assert_eq!(format_count(1234), "1,234");
        assert_eq!(format_count(1_234_567), "1,234,567");
    }
}
