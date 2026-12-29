import { useCallback, useEffect, useState } from "react";
import {
  type ActionKey,
  checkShortcut,
  closeWindow,
  getShortcuts,
  type ShortcutInfo,
  type Shortcuts,
  setShortcuts,
} from "./api";
import { environment } from "./environment";
import { formatShortcut, recordKey, shortcutParts } from "./shortcut";

const ACTIONS: ActionKey[] = [
  "panel",
  "captureTranslate",
  "inputTranslate",
  "captureText",
];

/**
 * 修改快捷键窗口。窗口打开期间 Rust 侧已暂停全局快捷键，按什么都能录进来。
 * 点一行再按组合键即可录制；回车保存，esc 取消。
 */
export function ShortcutSettings() {
  const [info, setInfo] = useState<ShortcutInfo | null>(null);
  /** 编辑中的整组快捷键 */
  const [draft, setDraft] = useState<Shortcuts | null>(null);
  const [active, setActive] = useState<ActionKey>("panel");
  /** 正按住、还没按主键的修饰键 */
  const [held, setHeld] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    getShortcuts()
      .then((loaded) => {
        setInfo(loaded);
        setDraft(loaded.current);
      })
      .catch((err) => setError(String(err)));
  }, []);

  const choose = useCallback(
    async (accelerator: string) => {
      setHeld([]);
      try {
        await checkShortcut(accelerator);
        setDraft((prev) => prev && { ...prev, [active]: accelerator });
        setError(null);
      } catch (err) {
        // 不合法的组合不写进草稿，原来的保持不变
        setError(`${formatShortcut(accelerator)}：${String(err)}`);
      }
    },
    [active],
  );

  const same = (a: Shortcuts, b: Shortcuts) =>
    ACTIONS.every((key) => formatShortcut(a[key]) === formatShortcut(b[key]));
  const changed = !!info && !!draft && !same(draft, info.current);
  const canSave = changed && !saving;

  const save = async () => {
    if (!draft || !canSave) return;
    setSaving(true);
    try {
      await setShortcuts(draft);
      await closeWindow();
    } catch (err) {
      setError(String(err));
      setSaving(false);
    }
  };

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      event.preventDefault();
      const bare =
        !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey;
      if (bare && event.key === "Escape") {
        void closeWindow();
        return;
      }
      if (bare && event.key === "Enter") {
        void save();
        return;
      }
      const recorded = recordKey(event);
      if (recorded.accelerator) {
        void choose(recorded.accelerator);
      } else {
        setHeld(recorded.held);
      }
    };
    // 松开修饰键时更新「正按住」的显示
    const handleKeyUp = (event: KeyboardEvent) =>
      setHeld(recordKey(event).held);

    window.addEventListener("keydown", handleKeyDown);
    window.addEventListener("keyup", handleKeyUp);
    return () => {
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("keyup", handleKeyUp);
    };
  });

  const { meta, ctrl, alt } = environment.keycaps;
  let hint = `点选一项，直接按下新的组合键，需包含 ${meta}、${ctrl}、${alt} 中的至少一个`;
  if (held.length > 0) hint = "继续按下一个字母、数字或功能键";
  else if (error) hint = error;
  else if (changed) hint = "按回车或点「保存」生效";

  return (
    <div className="settings">
      <div className="shortcut-rows">
        {info && draft
          ? ACTIONS.map((key) => {
              const recording = key === active && held.length > 0;
              const parts = recording
                ? [...held, "…"]
                : shortcutParts(draft[key]);
              return (
                <button
                  key={key}
                  type="button"
                  className={`shortcut-row${key === active ? " active" : ""}`}
                  onClick={() => {
                    setActive(key);
                    setError(null);
                  }}
                >
                  <span>{info.labels[key]}</span>
                  <span className="keys">
                    {parts.map((part, index) => (
                      <kbd key={index}>{part}</kbd>
                    ))}
                  </span>
                </button>
              );
            })
          : null}
      </div>
      <p className={`settings-hint${error && !held.length ? " error" : ""}`}>
        {hint}
      </p>
      <footer className="settings-actions">
        <button
          type="button"
          className="btn-link"
          onClick={() => {
            if (info) setDraft(info.defaults);
            setError(null);
          }}
        >
          全部恢复默认
        </button>
        <span className="spacer" />
        <button type="button" className="btn" onClick={() => void closeWindow()}>
          取消
        </button>
        <button
          type="button"
          className="btn primary"
          disabled={!canSave}
          onClick={() => void save()}
        >
          保存
        </button>
      </footer>
    </div>
  );
}
