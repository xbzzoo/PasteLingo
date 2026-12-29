# PasteLingo

剪贴板历史、截图取字、翻译，合在一个菜单栏小工具里。目前支持 macOS 11 及以上，Windows 待实现。

## 功能

- 自动记录复制过的文本、图片、文件，随时搜索、粘贴
- 截图翻译：框选屏幕，译文显示在光标旁
- 输入翻译：打字或粘贴一段文字，回车出译文
- 截图取字：框选屏幕，文字直接进剪贴板
- 翻译任意一条历史记录，图片会先识别文字
- 剪贴板和翻译是两份独立的记录，互不影响；翻译的原文、译文都能搜到

## 安装

需要 macOS 11 以上。

**下载 zip**：[PasteLingo.zip](https://github.com/xbzzoo/PasteLingo/releases/latest/download/PasteLingo.zip)，解压后拖进「应用程序」。没有做 Apple 公证，第一次打开会被拦下：先双击一次，再到「系统设置 → 隐私与安全性」点「仍要打开」（macOS 14 及更早：右键点图标，选「打开」）。

**命令行**：先装好 Node.js、Rust 和 Xcode 命令行工具（低于 26 版时编译出来不含苹果翻译）。

```bash
git clone https://github.com/xbzzoo/PasteLingo.git
cd PasteLingo
npm install && npm run install:app
```

自动粘贴需要「辅助功能」权限，截图需要「录屏」权限，按系统提示打开即可。

## 使用

| 按键 | 作用 |
| --- | --- |
| `⇧⌘V` | 打开 / 关闭历史面板 |
| `⌥S` | 截图翻译 |
| `⌥A` | 输入翻译（`⇧↵` 换行） |
| `⌥D` | 截图取字 |
| 面板里 `↵` / 双击 | 粘贴 / 只复制（翻译记录用译文） |
| 面板里 `tab` / `⇧tab` | 切换剪贴板和翻译 / 切换类型 |
| 面板里 `⌘T` | 翻译选中的记录 |
| 小窗里 `↵` / `esc` | 复制并关闭 / 关闭 |

默认中文译成英文、其他语言译成中文；也可以在菜单或翻译小窗里指定译成某种语言。快捷键和其他设置在菜单栏图标的菜单里。

## 数据

占用超过 300 MB 时，面板和菜单里会提示清理。

历史保存在本机 `~/Library/Application Support/com.pastelingo.app/`，文字识别也在本机完成。
只有主动翻译时，那段文字才会发给选中的翻译服务：

- 普通翻译：微软翻译（默认，非官方接口）、苹果翻译（在本机完成，不发出去；需 macOS 26 和下载好的语言包）
- 大模型翻译：智谱 GLM、DeepSeek，需要自己的 API Key，存在系统钥匙串里

可以同时选几个，译文会一起显示。

## 开发

- `npm run tauri dev`：开发运行
- `cd src-tauri && cargo test`：测试；加 `-- --ignored live` 跑真实翻译
- `bash scripts/release-macos.sh`：打给别人下载的 zip（两种芯片通用）
- 支持新系统：实现 `src-tauri/src/platform/mod.rs` 里的 `Platform`
- 接入新翻译引擎：实现 `src-tauri/src/translate/mod.rs` 里的 `Translator`，并在 `Engines::new` 登记；兼容 OpenAI 格式的大模型照着 `deepseek.rs` 写一份配置即可
