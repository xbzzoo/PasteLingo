//! 分层：
//!
//! ```text
//! ui/  commands  capture  session  clipboard     产品逻辑，不出现任何系统接口
//!        │                   │
//!   platform::Os       translate::Engines         两个可替换的接口
//!   (macos / windows)  (microsoft / …)
//!        └──── core/（纯逻辑） db  config ────┘
//! ```

mod capture;
mod clipboard;
mod commands;
mod config;
mod core;
mod db;
mod platform;
mod session;
mod translate;
mod ui;

use platform::{Os, Platform};
use tauri::Manager;
use ui::{menu, panel, shortcut};

/// 引擎的 API Key，在系统密钥库里以引擎 id 命名。
fn api_key(engine: &str) -> Option<String> {
    Os::secret(engine).unwrap_or_else(|err| {
        log::error!("read api key of {engine} failed: {err:#}");
        None
    })
}

pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Info)
                .build(),
        )
        .plugin(tauri_plugin_global_shortcut::Builder::new().build());
    Os::install(builder)
        .invoke_handler(tauri::generate_handler![
            commands::list_items,
            commands::list_translations,
            commands::get_overview,
            commands::paste_item,
            commands::paste_translation,
            commands::delete_item,
            commands::delete_translation,
            commands::hide_panel,
            commands::show_menu,
            commands::get_environment,
            commands::get_session,
            commands::translate_item,
            commands::open_translation,
            commands::translate_again,
            commands::translate_input,
            commands::set_target,
            commands::open_translator_settings,
            commands::get_translators,
            commands::save_translator,
            commands::delete_translator_key,
            commands::open_key_page,
            commands::read_clipboard_text,
            commands::copy_and_close,
            commands::copy_selection,
            commands::hide_popup,
            commands::resize_popup,
            commands::open_screen_access_settings,
            commands::get_shortcuts,
            commands::check_shortcut,
            commands::set_shortcuts,
            commands::close_window,
        ])
        .setup(|app| {
            Os::on_setup(app);

            let handle = app.handle();
            app.manage(config::Settings::load(&handle.path().app_config_dir()?)?);
            app.manage(db::Db::open(&handle.path().app_data_dir()?)?);
            app.manage(translate::Engines::new(api_key)?);
            app.manage(session::Session::default());

            panel::setup(handle)?;
            shortcut::init(handle);
            menu::setup(handle)?;
            clipboard::start_watcher(handle.clone());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building PasteLingo")
        .run(|app, event| {
            // 托盘图标被隐藏后，再次打开 App 把它找回来
            if Os::is_reopen(&event) {
                menu::set_tray_visible(app, true);
            }
        });
}
