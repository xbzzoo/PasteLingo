#!/bin/bash
# 把本地打好的 PasteLingo 安装到 /Applications：退出正在运行的 → 替换 → 重新打开。
# 用法：npm run install:app
#
# 用「移动」而不是「复制」：本机只留一份同 bundle id 的 App，LaunchServices 和登录项不会找错副本。
set -euo pipefail
cd "$(dirname "$0")/.."

SRC=src-tauri/target/release/bundle/macos/PasteLingo.app
DEST=/Applications/PasteLingo.app
BUNDLE_ID=com.pastelingo.app

[ -d "$SRC" ] || { echo "找不到 ${SRC}，先运行 npm run build:app" >&2; exit 1; }
if [ -e "$DEST" ]; then
  id=$(/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" "$DEST/Contents/Info.plist" 2>/dev/null || true)
  [ "$id" = "$BUNDLE_ID" ] || { echo "$DEST 不是 PasteLingo（bundle id 不符），已停止" >&2; exit 1; }
fi

# 用信号而不是 osascript quit：后者会弹自动化授权。退出没有额外的收尾工作，SIGTERM 等价于菜单里的「退出」
if pkill -x paste-lingo; then
  for _ in {1..30}; do pgrep -x paste-lingo >/dev/null || break; sleep 0.1; done
fi

rm -rf "$DEST"
mv "$SRC" "$DEST"
echo "已安装：$DEST"
if pgrep -x mini-paste >/dev/null; then
  echo "注意：MiniPaste 正在运行，打开面板的快捷键相同，建议先退出它"
fi
open "$DEST"
