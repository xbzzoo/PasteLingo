//! 系统自带的翻译，实现在 `swift/Translation.swift`。编译时 SDK 太老就没有它（见 build.rs）。

use std::process::Command;

use crate::core::language::Lang;
use crate::platform::TranslateError;

pub fn open_language_settings() {
    let url = "x-apple.systempreferences:com.apple.Localization-Settings.extension";
    if let Err(err) = Command::new("/usr/bin/open").arg(url).status() {
        log::error!("open language settings failed: {err}");
    }
}

#[cfg(not(system_translation))]
pub fn available() -> bool {
    false
}

#[cfg(not(system_translation))]
pub async fn translate(
    _text: &str,
    _source: Option<Lang>,
    _target: Lang,
) -> Result<String, TranslateError> {
    Err(TranslateError::Failed("这个版本不含系统翻译".to_owned()))
}

#[cfg(system_translation)]
pub use bridge::{available, translate};

#[cfg(system_translation)]
mod bridge {
    use std::ffi::{c_char, c_void, CStr, CString};

    use tokio::sync::oneshot;

    use super::{Lang, TranslateError};

    type Reply = Result<String, TranslateError>;

    extern "C" {
        fn pl_translation_available() -> bool;
        fn pl_translate(
            text: *const c_char,
            source: *const c_char,
            target: *const c_char,
            context: *mut c_void,
            callback: extern "C" fn(*mut c_void, i32, *const c_char),
        );
    }

    pub fn available() -> bool {
        unsafe { pl_translation_available() }
    }

    pub async fn translate(text: &str, source: Option<Lang>, target: Lang) -> Reply {
        let (sender, receiver) = oneshot::channel::<Reply>();
        start(text, source, target, sender);
        receiver
            .await
            .unwrap_or_else(|_| Err(TranslateError::Failed("没有返回结果".to_owned())))
    }

    /// 单独一个函数：裸指针不能跨 await 存在。
    fn start(text: &str, source: Option<Lang>, target: Lang, sender: oneshot::Sender<Reply>) {
        // C 字符串里不能有 NUL，正常文字也不会有
        let c = |text: &str| CString::new(text.replace('\0', "")).unwrap_or_default();
        let (text, source, target) = (c(text), c(source.map_or("", Lang::id)), c(target.id()));
        let context = Box::into_raw(Box::new(sender)).cast();
        // Swift 在返回前就把三个字符串复制走了；context 由恰好一次的回调收回
        unsafe {
            pl_translate(
                text.as_ptr(),
                source.as_ptr(),
                target.as_ptr(),
                context,
                finish,
            )
        }
    }

    extern "C" fn finish(context: *mut c_void, outcome: i32, detail: *const c_char) {
        let sender = unsafe { Box::from_raw(context.cast::<oneshot::Sender<Reply>>()) };
        let detail = unsafe { CStr::from_ptr(detail) }
            .to_string_lossy()
            .into_owned();
        let reply = match outcome {
            0 => Ok(detail),
            1 => Err(TranslateError::NotInstalled { source: detail }),
            2 => Err(TranslateError::Unsupported { source: detail }),
            _ => Err(TranslateError::Failed(detail)),
        };
        // 对方可能已经不等了
        let _ = sender.send(reply);
    }
}
