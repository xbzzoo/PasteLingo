# PasteLingo

剪贴板历史、截图取字、翻译，合在一个菜单栏小工具里。目前支持 macOS 11 及以上，Windows 待实现。

## 功能

- 自动记录复制过的文本、图片、文件，随时搜索、粘贴
- 截图翻译：框选屏幕，译文显示在光标旁
- 截图取字：框选屏幕，文字直接进剪贴板
- 翻译任意一条历史记录，图片会先识别文字
- 识别出的原文和译文都进历史，两种语言都能搜到

## 安装

```bash
npm install && npm run install:app
```

自动粘贴需要「辅助功能」权限，截图需要「录屏」权限，按系统提示打开即可。

## 使用

| 按键 | 作用 |
| --- | --- |
| `⇧⌘V` | 打开 / 关闭历史面板 |
| `⌃⌥S` | 截图翻译 |
| `⌃⌥D` | 截图取字 |
| 面板里 `↵` / 双击 | 粘贴 / 只复制 |
| 面板里 `⌘T` | 翻译选中的记录 |
| 小窗里 `↵` / `esc` | 复制并关闭 / 关闭 |

中文译成英文，其他语言译成中文。快捷键和其他设置在菜单栏图标的菜单里。

## 数据

历史保存在本机 `~/Library/Application Support/com.pastelingo.app/`，文字识别也在本机完成。
只有主动翻译时，那段文字才会发给翻译服务（目前是微软翻译的非官方接口）。

## 开发

- `npm run tauri dev`：开发运行
- `cd src-tauri && cargo test`：测试；加 `-- --ignored live` 跑真实翻译
- 支持新系统：实现 `src-tauri/src/platform/mod.rs` 里的 `Platform`
- 接入新翻译引擎：实现 `src-tauri/src/translate/mod.rs` 里的 `Translator`，并在 `Engines::new` 登记
