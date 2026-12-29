import { type Environment, getEnvironment } from "./api";

/**
 * 平台差异（按键怎么显示、主修饰键是哪个）和语言列表全部由 Rust 给出，
 * 前端不自己判断操作系统。渲染前加载一次。
 */
export let environment: Environment = {
  keycaps: { ctrl: "", alt: "", shift: "", meta: "", separator: "" },
  primaryIsMeta: true,
  languages: [],
};

export async function loadEnvironment() {
  environment = await getEnvironment();
}

/** 界面内快捷键的主修饰键：macOS 是 ⌘，Windows 是 Ctrl */
export const primaryPressed = (event: KeyboardEvent) =>
  environment.primaryIsMeta ? event.metaKey : event.ctrlKey;

export const primaryKeycap = () =>
  environment.primaryIsMeta
    ? environment.keycaps.meta
    : environment.keycaps.ctrl;

/** 目标语言选项，第一项是自动（id 为 null） */
export const languages = () => environment.languages;

export const languageName = (id: string) =>
  environment.languages.find((language) => language.id === id)?.name ?? id;
