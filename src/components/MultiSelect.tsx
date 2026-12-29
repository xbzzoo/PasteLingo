import { useEffect, useRef, useState } from "react";
import { HelpMark } from "./HelpMark";

interface MultiSelectProps {
  label: string;
  /** 一个都没选时显示的文字 */
  empty: string;
  options: { id: string; name: string; description: string }[];
  selected: string[];
  /** 现在用不了的，旁边显示叹号 */
  broken: string[];
  onToggle: (id: string) => void;
}

/** 可多选的下拉框。系统自带的 select 多选时不能收起来 */
export function MultiSelect(props: MultiSelectProps) {
  const { label, empty, options, selected, broken, onToggle } = props;
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const handlePointer = (event: PointerEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setOpen(false);
    };
    // 抢在窗口之前：esc 先收起下拉框，回车只管勾选，不触发保存
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        setOpen(false);
      } else if (event.key !== "Enter") return;
      event.stopPropagation();
    };
    window.addEventListener("pointerdown", handlePointer);
    window.addEventListener("keydown", handleKey, true);
    return () => {
      window.removeEventListener("pointerdown", handlePointer);
      window.removeEventListener("keydown", handleKey, true);
    };
  }, [open]);

  const chosen = options.filter(({ id }) => selected.includes(id));
  const names = chosen.map(({ name }) => name);

  return (
    <div ref={rootRef} className="multi">
      <span className="multi-label">{label}</span>
      <button
        type="button"
        className={`popup-target multi-value${names.length ? "" : " none"}`}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={label}
        onClick={() => setOpen(!open)}
      >
        {names.join("、") || empty}
      </button>
      {chosen
        .filter(({ id }) => broken.includes(id))
        .map(({ id, name }) => (
          <HelpMark key={id} id={id} name={name} />
        ))}
      {open ? (
        <div className="multi-menu" role="listbox" aria-multiselectable>
          {options.map(({ id, name, description }) => {
            const checked = selected.includes(id);
            return (
              <div key={id} className="multi-row">
              <button
                type="button"
                role="option"
                aria-selected={checked}
                className="multi-option"
                onClick={() => onToggle(id)}
              >
                <span className="multi-check">{checked ? "✓" : ""}</span>
                <strong>{name}</strong>
                <span>{description}</span>
              </button>
              {broken.includes(id) ? <HelpMark id={id} name={name} /> : null}
              </div>
            );
          })}
        </div>
      ) : null}
    </div>
  );
}
