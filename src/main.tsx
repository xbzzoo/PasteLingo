import { getCurrentWindow } from "@tauri-apps/api/window";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { loadEnvironment } from "./environment";
import { Popup } from "./Popup";
import { ShortcutSettings } from "./ShortcutSettings";
import { TranslatorSettings } from "./TranslatorSettings";
import "./styles.css";

// 几个窗口共用一个页面，按窗口 label 决定渲染哪个（与 Rust 侧 label 常量一致）
const label = getCurrentWindow().label;
document.documentElement.dataset.view = label;

// 正式包里屏蔽 WebView 默认右键菜单（重新载入等），开发时保留以便「检查元素」
if (!import.meta.env.DEV) {
  window.addEventListener("contextmenu", (event) => event.preventDefault());
}

function view() {
  switch (label) {
    case "popup":
      return <Popup />;
    case "shortcut":
      return <ShortcutSettings />;
    case "translator":
      return <TranslatorSettings />;
    default:
      return <App />;
  }
}

const root = document.getElementById("root");
if (root) {
  void loadEnvironment().then(() =>
    createRoot(root).render(<StrictMode>{view()}</StrictMode>),
  );
}
