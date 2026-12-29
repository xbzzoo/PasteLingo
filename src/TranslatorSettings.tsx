import { useEffect, useRef, useState } from "react";
import {
  closeWindow,
  deleteTranslatorKey,
  getTranslators,
  openKeyPage,
  saveTranslator,
  type TranslatorInfo,
} from "./api";
import { handleEditingKey } from "./editing";

/** 「翻译服务」窗口。Key 只往 Rust 送，不会读回来，这里只知道有没有存过 */
export function TranslatorSettings() {
  const [info, setInfo] = useState<TranslatorInfo | null>(null);
  const [selected, setSelected] = useState("");
  const [key, setKey] = useState("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    getTranslators()
      .then((loaded) => {
        setInfo(loaded);
        setSelected(loaded.current);
      })
      .catch((err) => setError(String(err)));
  }, []);

  const engine = info?.engines.find(({ id }) => id === selected);
  const missingKey = !!engine?.needsKey && !engine.hasKey && !key.trim();

  const save = async () => {
    if (!engine || missingKey || saving) return;
    setSaving(true);
    setError("");
    try {
      await saveTranslator(engine.id, key.trim());
      await closeWindow();
    } catch (err) {
      setError(String(err));
      setSaving(false);
    }
  };

  const forgetKey = async () => {
    try {
      await deleteTranslatorKey(selected);
      setInfo(await getTranslators());
      setKey("");
    } catch (err) {
      setError(String(err));
    }
  };

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.isComposing || event.keyCode === 229) return;
      const input = inputRef.current;
      if (input && handleEditingKey(event, input)) event.preventDefault();
      else if (event.key === "Escape") void closeWindow();
      else if (event.key === "Enter") {
        event.preventDefault();
        void save();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  });

  let hint = "要翻译的文字会发给所选的服务";
  if (error) hint = error;
  else if (saving) hint = engine?.needsKey ? "正在验证 API Key" : "正在保存";

  return (
    <div className="settings">
      <div className="shortcut-rows">
        {info?.engines.map(({ id, name, description }) => (
          <button
            key={id}
            type="button"
            className={`engine-row${id === selected ? " active" : ""}`}
            onClick={() => {
              setSelected(id);
              setKey("");
              setError("");
            }}
          >
            <strong>{name}</strong>
            <span>{description}</span>
          </button>
        ))}
      </div>
      {engine?.needsKey ? (
        <div className="engine-key">
          <input
            ref={inputRef}
            type="password"
            value={key}
            autoFocus
            autoComplete="off"
            placeholder={
              engine.hasKey ? "已保存，填写新的可替换" : "粘贴 API Key"
            }
            onChange={(event) => {
              setKey(event.target.value);
              setError("");
            }}
          />
          <button
            type="button"
            className="btn-link"
            onClick={() =>
              void (engine.hasKey ? forgetKey() : openKeyPage(engine.id))
            }
          >
            {engine.hasKey ? "删除 Key" : "去申请"}
          </button>
        </div>
      ) : null}
      <p className={`settings-hint${error ? " error" : ""}`}>{hint}</p>
      <footer className="settings-actions">
        <span className="spacer" />
        <button type="button" className="btn" onClick={() => void closeWindow()}>
          取消
        </button>
        <button
          type="button"
          className="btn primary"
          disabled={!engine || missingKey || saving}
          onClick={() => void save()}
        >
          保存
        </button>
      </footer>
    </div>
  );
}
