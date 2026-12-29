import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import {
  copyAndClose,
  copySelection,
  EVENTS,
  getSession,
  hidePopup,
  openScreenAccessSettings,
  resizePopup,
  type Session,
  translateAgain,
} from "./api";
import { primaryPressed } from "./environment";

/** 翻译小窗。内容全部来自 Rust 的 Session，这里不保存业务状态 */
export function Popup() {
  const [session, setSession] = useState<Session | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    // 事件和主动获取可能乱序到达，只接受更新的版本
    const accept = (next: Session) =>
      setSession((prev) => (prev && prev.version > next.version ? prev : next));
    const unlisten = listen<Session>(EVENTS.session, (e) => accept(e.payload));
    // 监听就绪后再取一次，页面加载期间错过的变化也不会丢
    void unlisten.then(getSession).then(accept);
    return () => void unlisten.then((off) => off());
  }, []);

  // 窗口高度跟着内容走
  useEffect(() => {
    const el = rootRef.current;
    if (!el) return;
    const observer = new ResizeObserver(() => void resizePopup(el.offsetHeight));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  /** 主要结果：有译文是译文，只取字时是原文 */
  const result =
    session?.phase === "translated"
      ? session.translated
      : session?.phase === "recognized"
        ? session.original
        : "";

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        void hidePopup();
      } else if (event.key === "Enter" && result) {
        void copyAndClose(result);
      } else if (primaryPressed(event) && event.key.toLowerCase() === "c") {
        // App 没有「编辑」菜单，系统不会自己处理复制
        const selection = window.getSelection()?.toString();
        if (selection) void copySelection(selection);
        else if (result) void copyAndClose(result);
      } else {
        return;
      }
      event.preventDefault();
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [result]);

  return (
    <div ref={rootRef} className="popup">
      {session ? <Content session={session} result={result} /> : null}
    </div>
  );
}

function Content({ session, result }: { session: Session; result: string }) {
  const { phase } = session;
  const busy = phase === "recognizing" || phase === "translating";

  return (
    <>
      <header className="popup-head">
        <span className="popup-title">{title(session)}</span>
        {phase === "recognized" ? (
          <button type="button" className="btn" onClick={() => void translateAgain()}>
            翻译
          </button>
        ) : null}
        {phase === "translated" ? (
          <button
            type="button"
            className="btn primary"
            onClick={() => void copyAndClose(result)}
          >
            复制译文
          </button>
        ) : null}
      </header>

      {busy ? <div className="popup-progress" /> : null}
      {phase === "translated" ? (
        <p className="popup-result">{session.translated}</p>
      ) : null}
      {phase === "failed" ? (
        <div className="popup-error">
          <p>{session.error}</p>
          {session.needsScreenAccess ? (
            <button
              type="button"
              className="btn"
              onClick={() => void openScreenAccessSettings()}
            >
              打开系统设置
            </button>
          ) : null}
          {session.original ? (
            <button type="button" className="btn" onClick={() => void translateAgain()}>
              重试
            </button>
          ) : null}
        </div>
      ) : null}
      {session.original ? (
        <p className={phase === "recognized" ? "popup-result" : "popup-original"}>
          {session.original}
        </p>
      ) : null}
    </>
  );
}

/** 原文发给了谁，要让用户看得到 */
function title(session: Session): string {
  switch (session.phase) {
    case "recognizing":
      return "正在识别文字";
    case "translating":
      return session.engine ? `正在用${session.engine}翻译` : "正在翻译";
    case "translated":
      return session.engine;
    case "recognized":
      return "文字已复制";
    case "failed":
      return session.original ? "翻译失败" : "没有完成";
  }
}
