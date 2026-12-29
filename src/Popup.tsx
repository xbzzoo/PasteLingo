import { listen } from "@tauri-apps/api/event";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  copyAndClose,
  copySelection,
  EVENTS,
  getSession,
  hidePopup,
  openLanguageSettings,
  openScreenAccessSettings,
  openTranslatorSettings,
  type Output,
  resizePopup,
  retryTranslation,
  setTarget,
  type Session,
  translateAgain,
  translateInput,
} from "./api";
import { HelpMark } from "./components/HelpMark";
import { handleEditingKey } from "./editing";
import { languages, primaryPressed } from "./environment";

/** 翻译小窗。内容全部来自 Rust 的 Session，这里不保存业务状态 */
export function Popup() {
  const [session, setSession] = useState<Session | null>(null);
  /** 输入框里的文字。小窗关掉再打开仍在，误点别处不会丢 */
  const [draft, setDraft] = useState("");
  const inputRef = useRef<HTMLTextAreaElement>(null);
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

  /** 回车复制的内容：排在最前的译文，只取字时是原文 */
  const main = session?.outputs.find(({ status }) => status === "done");
  const result =
    main?.text ?? (session?.phase === "recognized" ? session.original : "");

  const editable = session?.editable ?? false;
  /** 当前译文就是输入框里这段文字的译文 */
  const upToDate = !!result && draft.trim() === session?.original;

  // 每次按快捷键打开（phase 回到 input）都聚焦并全选，直接打字就能换掉上次的内容
  const opened = session?.phase === "input" ? session.version : 0;
  useEffect(() => {
    if (opened) inputRef.current?.select();
  }, [opened]);

  // 窗口成为键盘焦点可能晚于页面渲染
  useEffect(() => {
    const focus = () => inputRef.current?.focus();
    window.addEventListener("focus", focus);
    return () => window.removeEventListener("focus", focus);
  }, []);

  // 输入框随内容长高，上限在 CSS 里
  useLayoutEffect(() => {
    const el = inputRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight}px`;
  }, [draft, editable]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      // 输入法组字中，回车、esc 都归输入法。WebKit 确认候选的那下回车只能靠 229 认出来
      if (event.isComposing || event.keyCode === 229) return;
      const input = inputRef.current;
      if (input && event.key === "Enter" && !upToDate) {
        if (event.shiftKey) return; // 换行
        void translateInput(draft);
        event.preventDefault();
        return;
      }
      if (input && handleEditingKey(event, input)) {
        event.preventDefault();
        return;
      }
      if (event.key === "Escape") {
        void hidePopup();
      } else if (event.key === "Enter" && !event.shiftKey && result) {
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
  }, [result, draft, upToDate]);

  const changeTarget = async (target: string | null) => {
    await setTarget(target);
    // 输入框里的字可能改过还没提交，拿最新的翻；刚打开、还没翻过时只换语言
    if (editable && session?.phase !== "input") await translateInput(draft);
  };

  return (
    <div ref={rootRef} className="popup">
      {editable ? (
        <textarea
          ref={inputRef}
          className="popup-input"
          value={draft}
          rows={2}
          placeholder="输入要翻译的文字，回车翻译"
          spellCheck={false}
          autoCorrect="off"
          autoFocus
          onChange={(event) => setDraft(event.target.value)}
        />
      ) : null}
      {session ? (
        <Content
          session={session}
          main={main}
          onChangeTarget={(target) => {
            inputRef.current?.focus();
            void changeTarget(target);
          }}
        />
      ) : null}
    </div>
  );
}

function Content(props: {
  session: Session;
  /** 回车会复制的那份译文 */
  main: Output | undefined;
  onChangeTarget: (target: string | null) => void;
}) {
  const { session, main, onChangeTarget } = props;
  const { phase, outputs } = session;
  /** 只有一个翻译服务时，名字和按钮直接放在最上面一行 */
  const only = outputs.length === 1 ? outputs[0] : undefined;

  return (
    <>
      <header className="popup-head">
        <span className="popup-title">
          {title(session)}
          {only?.hasHelp ? <HelpMark id={only.id} name={only.name} /> : null}
        </span>
        {phase === "failed" && !session.original ? null : (
          <select
            className="popup-target"
            title="翻译成"
            value={session.target ?? ""}
            onChange={(event) => onChangeTarget(event.target.value || null)}
          >
            {languages().map(({ id, name }) => (
              <option key={id ?? ""} value={id ?? ""}>
                {name}
              </option>
            ))}
          </select>
        )}
        {phase === "recognized" ? (
          <button type="button" className="btn" onClick={() => void translateAgain()}>
            翻译
          </button>
        ) : null}
        {only?.status === "done" ? <CopyButton output={only} primary /> : null}
      </header>

      {phase === "recognizing" ? <div className="popup-progress" /> : null}
      {only ? <OutputBody output={only} /> : null}
      {outputs.length > 1 ? (
        <div className="popup-outputs">
          {outputs.map((output) => (
            <section key={output.id} className="popup-output">
              <header className="popup-head">
                <span className="popup-title">
                  {output.name}
                  {output.hasHelp ? (
                    <HelpMark id={output.id} name={output.name} />
                  ) : null}
                </span>
                {output.status === "done" ? (
                  <CopyButton output={output} primary={output === main} />
                ) : null}
              </header>
              <OutputBody output={output} />
            </section>
          ))}
        </div>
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
        </div>
      ) : null}
      {session.original && !session.editable ? (
        <p className={phase === "recognized" ? "popup-result" : "popup-original"}>
          {session.original}
        </p>
      ) : null}
    </>
  );
}

function CopyButton({ output, primary }: { output: Output; primary: boolean }) {
  return (
    <button
      type="button"
      className={`btn${primary ? " primary" : ""}`}
      onClick={() => void copyAndClose(output.text)}
    >
      复制译文
    </button>
  );
}

/** 一个翻译服务的进度、译文或失败原因 */
function OutputBody({ output }: { output: Output }) {
  if (output.status === "failed") {
    return (
      <div className="popup-error">
        <p>{output.error}</p>
        {output.needsLanguages ? (
          <button
            type="button"
            className="btn"
            onClick={() => void openLanguageSettings()}
          >
            去下载
          </button>
        ) : null}
        {output.needsKey ? (
          <button
            type="button"
            className="btn"
            onClick={() => void openTranslatorSettings()}
          >
            设置翻译服务
          </button>
        ) : null}
        <button
          type="button"
          className="btn"
          onClick={() => void retryTranslation(output.id)}
        >
          重试
        </button>
      </div>
    );
  }
  return (
    <>
      {output.status === "translating" ? <div className="popup-progress" /> : null}
      {output.text ? <p className="popup-result">{output.text}</p> : null}
    </>
  );
}

/** 原文发给了谁，要让用户看得到 */
function title(session: Session): string {
  const { phase, outputs } = session;
  const only = outputs.length === 1 ? outputs[0] : undefined;
  switch (phase) {
    case "recognizing":
      return "正在识别文字";
    case "input":
      return "翻译成";
    case "translating":
      return only ? `正在用${only.name}翻译` : "正在翻译";
    case "translated":
      return only
        ? only.status === "failed"
          ? `${only.name}没有翻译成功`
          : only.name
        : `${outputs.length} 个翻译服务`;
    case "recognized":
      return "文字已复制";
    case "failed":
      return session.original ? "翻译失败" : "没有完成";
  }
}
