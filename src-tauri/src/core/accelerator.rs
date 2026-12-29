//! 快捷键的显示。存储格式与 Tauri global-shortcut 一致，如 `Shift+Cmd+V`、`Alt+Space`。

use serde::Serialize;

/// 修饰键怎么显示，各平台不同（⌘ / Win）。前端也用这一份，见 `commands::get_environment`。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Keycaps {
    pub ctrl: &'static str,
    pub alt: &'static str,
    pub shift: &'static str,
    /// 存储格式里的 `Cmd` / `Super`
    pub meta: &'static str,
    /// 键与键之间的连接符
    pub separator: &'static str,
}

/// `Shift+Cmd+V` → `⇧⌘V`（macOS）/ `Shift+Win+V`（Windows）。与前端 `shortcut.ts` 的规则一致。
pub fn pretty(accelerator: &str, caps: &Keycaps) -> String {
    let order: [(&str, &[&str]); 4] = [
        (caps.ctrl, &["ctrl", "control"]),
        (caps.alt, &["alt", "option"]),
        (caps.shift, &["shift"]),
        (
            caps.meta,
            &["cmd", "command", "super", "cmdorctrl", "commandorcontrol"],
        ),
    ];
    let tokens: Vec<String> = accelerator
        .split('+')
        .map(|t| t.trim().to_lowercase())
        .collect();
    let is = |token: &String, names: &[&str]| names.contains(&token.as_str());
    let mods = order
        .iter()
        .filter(|(_, names)| tokens.iter().any(|t| is(t, names)))
        .map(|(symbol, _)| (*symbol).to_owned());
    let keys = tokens
        .iter()
        .filter(|t| !order.iter().any(|(_, names)| is(t, names)))
        .map(|t| key_label(t));
    mods.chain(keys).collect::<Vec<_>>().join(caps.separator)
}

/// 主键的显示：KeyV → V，Digit1 → 1，ArrowLeft → ←，Backquote → `
fn key_label(token: &str) -> String {
    let token = token
        .strip_prefix("key")
        .or_else(|| token.strip_prefix("digit"))
        .unwrap_or(token);
    let symbol = match token {
        "arrowup" | "up" => "↑",
        "arrowdown" | "down" => "↓",
        "arrowleft" | "left" => "←",
        "arrowright" | "right" => "→",
        "enter" => "↩",
        "backspace" => "⌫",
        "delete" => "⌦",
        "escape" | "esc" => "⎋",
        "tab" => "⇥",
        "pageup" => "⇞",
        "pagedown" => "⇟",
        "home" => "↖",
        "end" => "↘",
        "backquote" => "`",
        "minus" => "-",
        "equal" => "=",
        "bracketleft" => "[",
        "bracketright" => "]",
        "backslash" => "\\",
        "semicolon" => ";",
        "quote" => "'",
        "comma" => ",",
        "period" => ".",
        "slash" => "/",
        _ => "",
    };
    if !symbol.is_empty() {
        return symbol.to_owned();
    }
    // 单个字母大写；Space、F5、Numpad1 之类首字母大写
    let mut chars = token.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: Keycaps = Keycaps {
        ctrl: "⌃",
        alt: "⌥",
        shift: "⇧",
        meta: "⌘",
        separator: "",
    };
    const WIN: Keycaps = Keycaps {
        ctrl: "Ctrl",
        alt: "Alt",
        shift: "Shift",
        meta: "Win",
        separator: "+",
    };

    #[test]
    fn prints_in_platform_style() {
        for (input, mac) in [
            ("Shift+Cmd+V", "⇧⌘V"),
            ("Cmd+Shift+KeyV", "⇧⌘V"),
            ("Alt+Space", "⌥Space"),
            ("Ctrl+Alt+Shift+Cmd+P", "⌃⌥⇧⌘P"),
            ("Ctrl+ArrowLeft", "⌃←"),
            ("Cmd+Backquote", "⌘`"),
            ("Alt+1", "⌥1"),
            ("F5", "F5"),
        ] {
            assert_eq!(pretty(input, &MAC), mac);
        }
        assert_eq!(pretty("Shift+Ctrl+V", &WIN), "Ctrl+Shift+V");
    }
}
