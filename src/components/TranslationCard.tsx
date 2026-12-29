import type { CSSProperties, MouseEvent } from "react";
import type { Translation } from "../api";
import { languageName } from "../environment";
import { relativeTime } from "../itemType";
import { highlight } from "./highlight";
import { TypeIcon } from "./TypeIcon";

interface TranslationCardProps {
  item: Translation;
  terms: string[];
  selected: boolean;
  onSelect: () => void;
  /** 双击：只复制译文，不自动粘贴 */
  onCopy: () => void;
  onOpen: () => void;
  onDelete: () => void;
  style?: CSSProperties;
}

/** 翻译记录：上面小字是原文，下面是译文 */
export function TranslationCard(props: TranslationCardProps) {
  const { item, terms, selected, onSelect, onCopy, onOpen, onDelete, style } =
    props;
  const run = (action: () => void) => (event: MouseEvent) => {
    event.stopPropagation();
    action();
  };
  const ignore = (event: MouseEvent) => event.stopPropagation();

  return (
    <div
      style={style}
      className={`card type-translation${selected ? " selected" : ""}`}
      onClick={onSelect}
      onDoubleClick={onCopy}
    >
      <div className="card-head">
        <span className="card-type">
          <TypeIcon type="translation" />
          译成{languageName(item.target)}
        </span>
        <span className="card-time">{relativeTime(item.updatedAt)}</span>
        <button
          type="button"
          className="card-action"
          title="打开翻译小窗"
          onClick={run(onOpen)}
          onDoubleClick={ignore}
        >
          译
        </button>
        <button
          type="button"
          className="card-action"
          title="删除"
          onClick={run(onDelete)}
          onDoubleClick={ignore}
        >
          ×
        </button>
      </div>
      <div className="card-translation">
        <p className="card-original">{highlight(item.original, terms)}</p>
        {item.translated === null ? (
          <p className="card-untranslated">还没有译文</p>
        ) : (
          <p className="card-result">{highlight(item.translated, terms)}</p>
        )}
      </div>
      <div className="card-foot">
        原文 {item.charCount} 个字符
        {item.results > 1 ? ` · ${item.results} 份译文` : ""}
      </div>
    </div>
  );
}
