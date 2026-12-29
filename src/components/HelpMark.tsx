import { openHelpPage } from "../api";

/** 叹号：服务现在用不了，点开网页看原因和办法 */
export function HelpMark({ id, name }: { id: string; name: string }) {
  const label = `${name}现在用不了，点开看原因`;
  return (
    <button
      type="button"
      className="help-mark"
      title={label}
      aria-label={label}
      onClick={() => void openHelpPage(id)}
    >
      !
    </button>
  );
}
