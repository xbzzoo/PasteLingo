import { useEffect, useState } from "react";
import {
  checkTranslator,
  closeWindow,
  deleteTranslatorKey,
  type Engine,
  getTranslators,
  openKeyPage,
  openLanguageSettings,
  saveTranslators,
} from "./api";
import { MultiSelect } from "./components/MultiSelect";
import { handleEditingKey } from "./editing";

/** 还没保存的修改。model 没改过时为 undefined，显示已存的 */
interface Draft {
  key?: string;
  model?: string;
}

/** 「翻译服务」窗口。Key 只往 Rust 送，不会读回来，这里只知道有没有存过 */
export function TranslatorSettings() {
  const [engines, setEngines] = useState<Engine[]>([]);
  const [selected, setSelected] = useState<string[]>([]);
  const [drafts, setDrafts] = useState<Record<string, Draft>>({});
  const [broken, setBroken] = useState<string[]>([]);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    getTranslators()
      .then((loaded) => {
        setEngines(loaded);
        setSelected(loaded.filter((e) => e.selected).map(({ id }) => id));
        for (const { id } of loaded) {
          void checkTranslator(id).then((ok) => {
            if (!ok) setBroken((ids) => [...ids, id]);
          });
        }
      })
      .catch((err) => setError(String(err)));
  }, []);

  const chosen = engines.filter(({ id }) => selected.includes(id));
  const keyOf = (id: string) => drafts[id]?.key?.trim() ?? "";
  const missingKey = chosen.find(
    ({ id, needsKey, hasKey }) => needsKey && !hasKey && !keyOf(id),
  );
  const ready = chosen.length > 0 && !missingKey && !saving;

  const toggle = (id: string) => {
    setError("");
    setSelected((ids) =>
      ids.includes(id) ? ids.filter((other) => other !== id) : [...ids, id],
    );
  };

  const change = (id: string, draft: Draft) => {
    setError("");
    setDrafts((all) => ({ ...all, [id]: { ...all[id], ...draft } }));
  };

  const save = async () => {
    if (!ready) return;
    setSaving(true);
    setError("");
    try {
      await saveTranslators(
        chosen.map(({ id, model }) => ({
          id,
          key: keyOf(id),
          model: drafts[id]?.model ?? model ?? "",
        })),
      );
      await closeWindow();
    } catch (err) {
      setError(String(err));
      setSaving(false);
    }
  };

  const forgetKey = async (id: string) => {
    try {
      await deleteTranslatorKey(id);
      setEngines(await getTranslators());
      change(id, { key: "" });
    } catch (err) {
      setError(String(err));
    }
  };

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.isComposing || event.keyCode === 229) return;
      const input = document.activeElement;
      if (input instanceof HTMLInputElement && handleEditingKey(event, input)) {
        event.preventDefault();
      } else if (event.key === "Escape") void closeWindow();
      else if (event.key === "Enter") {
        event.preventDefault();
        void save();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  });

  let hint = hintFor(chosen);
  if (error) hint = error;
  else if (saving) hint = "正在保存";
  else if (missingKey) hint = `${missingKey.name}还没有填 API Key`;

  const group = (label: string, isLlm: boolean) => (
    <MultiSelect
      label={label}
      empty="不使用"
      options={engines.filter((engine) => engine.isLlm === isLlm)}
      selected={selected}
      broken={broken}
      onToggle={toggle}
    />
  );

  return (
    <div className="settings">
      {group("普通翻译", false)}
      {group("大模型翻译", true)}
      <div className="engine-list">
        {chosen
          .filter(({ needsKey, isLocal }) => needsKey || isLocal)
          .map((engine) => (
            <EngineFields
              key={engine.id}
              engine={engine}
              draft={drafts[engine.id] ?? {}}
              onChange={(draft) => change(engine.id, draft)}
              onForgetKey={() => void forgetKey(engine.id)}
            />
          ))}
      </div>
      <p className={`settings-hint${error ? " error" : ""}`}>{hint}</p>
      <footer className="settings-actions">
        <span className="spacer" />
        <button type="button" className="btn" onClick={() => void closeWindow()}>
          取消
        </button>
        <button
          type="button"
          className="btn primary"
          disabled={!ready}
          onClick={() => void save()}
        >
          保存
        </button>
      </footer>
    </div>
  );
}

/** 选了几个、文字会不会发出去，都要说清楚 */
function hintFor(chosen: Engine[]): string {
  if (chosen.length === 0) return "至少选一个翻译服务";
  const remote = chosen.filter(({ isLocal }) => !isLocal);
  if (remote.length === 0) return "在本机翻译，文字不会发出去";
  const names = remote.map(({ name }) => name).join("、");
  return chosen.length > 1
    ? `翻译时同时显示 ${chosen.length} 份译文，文字会发给${names}`
    : `要翻译的文字会发给${names}`;
}

function EngineFields(props: {
  engine: Engine;
  draft: Draft;
  onChange: (draft: Draft) => void;
  onForgetKey: () => void;
}) {
  const { engine, draft, onChange, onForgetKey } = props;
  return (
    <section className="engine-fields">
      <strong>{engine.name}</strong>
      {engine.needsKey ? (
        <label className="engine-field">
          <span>API Key</span>
          <input
            type="password"
            value={draft.key ?? ""}
            autoComplete="off"
            placeholder={engine.hasKey ? "已保存，填写新的可替换" : "粘贴到这里"}
            onChange={(event) => onChange({ key: event.target.value })}
          />
          <button
            type="button"
            className="btn-link"
            onClick={() =>
              engine.hasKey ? onForgetKey() : void openKeyPage(engine.id)
            }
          >
            {engine.hasKey ? "删除 Key" : "去申请"}
          </button>
        </label>
      ) : null}
      {engine.model !== null ? (
        <label className="engine-field">
          <span>模型</span>
          <select
            className="popup-target"
            value={draft.model ?? engine.model}
            onChange={(event) => onChange({ model: event.target.value })}
          >
            {modelOptions(engine).map(({ id, note }) => (
              <option key={id} value={id}>
                {note ? `${id}（${note}）` : id}
              </option>
            ))}
          </select>
        </label>
      ) : null}
      {engine.isLocal ? (
        <div className="engine-field">
          <span>语言包</span>
          <p>要翻的语言各下载一次，中文也要</p>
          <button
            type="button"
            className="btn-link"
            onClick={() => void openLanguageSettings()}
          >
            去下载
          </button>
        </div>
      ) : null}
    </section>
  );
}

/** 配置文件里手填的模型可能不在列表里，也要显示出来 */
function modelOptions({ model, models }: Engine) {
  return model === null || models.some(({ id }) => id === model)
    ? models
    : [...models, { id: model, note: "" }];
}
