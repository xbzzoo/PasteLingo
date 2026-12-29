import type { ReactNode } from "react";

/** 把 text 里的搜索词包上 <mark> */
export function highlight(text: string, terms: string[]): ReactNode {
  if (terms.length === 0) return text;
  // 长词优先，免得 "git" 先吃掉 "github" 的前半截；捕获组让 split 保留命中的部分
  const pattern = [...terms]
    .sort((a, b) => b.length - a.length)
    .map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"))
    .join("|");
  return text
    .split(new RegExp(`(${pattern})`, "i"))
    .map((part, i) => (i % 2 === 1 ? <mark key={i}>{part}</mark> : part));
}
