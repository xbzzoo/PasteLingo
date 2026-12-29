import { invoke } from "@tauri-apps/api/core";

export type Kind = "text" | "image" | "files";
export type SubKind = "url" | "email" | "color" | "path" | "html" | "rtf";

/** 与 Rust `db::Filter` 对应 */
export type Filter = "all" | "text" | "url" | "color" | "image" | "files";
/** 与 Rust `config::Period` 对应 */
export type Period = "day" | "week" | "all";

/** 与 Rust `db::ItemView` 对应 */
export interface Item {
  id: string;
  kind: Kind;
  subKind: SubKind | null;
  /** text：前 400 个字符（搜索时可能是命中处附近的一段）；files：换行分隔的全部路径 */
  preview: string;
  /** text：字符数；files：文件个数 */
  charCount: number;
  /** 图片：列表显示用的文件（大图是缩略图） */
  imagePath: string | null;
  width: number | null;
  height: number | null;
  updatedAt: number;
}

/** 与 Rust `db::TranslationView` 对应。kind 由前端补上，用来和剪贴板记录区分 */
export interface Translation {
  kind: "translation";
  id: string;
  /** 目标语言标识，见 Environment.languages */
  target: string;
  /** 原文、译文的开头；搜索时可能是命中处附近的一段 */
  original: string;
  /** 还没翻成时为 null */
  translated: string | null;
  /** 有几份译文，translated 是其中第一份 */
  results: number;
  charCount: number;
  updatedAt: number;
}

/** 面板里的两个标签，记录各自独立 */
export type Tab = "clipboard" | "translation";
export type Entry = Item | Translation;

/** 分页游标：上一页最后一条 */
export interface Cursor {
  updatedAt: number;
  id: string;
}

export interface Overview {
  period: Period;
  /** 剪贴板各类型的条数 */
  counts: Record<Filter, number>;
  translations: number;
  /** 占用空间过大时是占用大小（如「320 MB」），否则为 null */
  storageWarning: string | null;
}

/** 与 Rust 侧事件名常量保持一致 */
export const EVENTS = {
  updated: "clipboard://updated",
  willShow: "panel://will-show",
  didHide: "panel://did-hide",
  settings: "settings://changed",
  session: "session://changed",
} as const;

/**
 * query 为搜索框文字，空串即不搜。搜索时不受显示范围限制、不含图片；
 * 长文本的 preview 会换成命中处附近的一段（以「…」开头）
 */
export const listItems = (
  filter: Filter,
  query: string,
  cursor: Cursor | null,
  limit: number,
) => invoke<Item[]>("list_items", { filter, query, cursor, limit });
export const listTranslations = async (
  query: string,
  cursor: Cursor | null,
  limit: number,
): Promise<Translation[]> => {
  const rows = await invoke<Omit<Translation, "kind">[]>("list_translations", {
    query,
    cursor,
    limit,
  });
  return rows.map((row) => ({ ...row, kind: "translation" }));
};
/** 搜索时 counts 是全部记录里命中的条数 */
export const getOverview = (query: string) =>
  invoke<Overview>("get_overview", { query });
/** autoPaste 为 false 时只复制到剪贴板并收起面板，不自动粘贴 */
export const pasteItem = (id: string, autoPaste: boolean) =>
  invoke<void>("paste_item", { id, autoPaste });
/** 粘贴译文，autoPaste 含义同上 */
export const pasteTranslation = (id: string, autoPaste: boolean) =>
  invoke<void>("paste_translation", { id, autoPaste });
export const deleteTranslation = (id: string) =>
  invoke<void>("delete_translation", { id });
export const deleteItem = (id: string) => invoke<void>("delete_item", { id });
export const hidePanel = () => invoke<void>("hide_panel");
/** 坐标为相对面板左上角的 CSS 像素 */
export const showMenu = (menu: "settings" | "clean", x: number, y: number) =>
  invoke<void>("show_menu", { menu, x, y });

/** 翻译一条记录：文本直接翻译，图片先识别文字。结果显示在翻译小窗里 */
export const translateItem = (id: string) =>
  invoke<void>("translate_item", { id });

/** 在翻译小窗里打开一条翻译记录 */
export const openTranslation = (id: string) =>
  invoke<void>("open_translation", { id });

/** 与 Rust `commands::Environment` 对应 */
export interface Environment {
  keycaps: {
    ctrl: string;
    alt: string;
    shift: string;
    meta: string;
    separator: string;
  };
  primaryIsMeta: boolean;
  /** 能译成的语言，第一项是自动（id 为 null） */
  languages: { id: string | null; name: string }[];
}

export const getEnvironment = () => invoke<Environment>("get_environment");

/** 与 Rust `session::Snapshot` 对应 */
export interface Session {
  version: number;
  phase:
    | "recognizing"
    | "input"
    | "translating"
    | "translated"
    | "recognized"
    | "failed";
  /** 原文由用户输入，显示成输入框 */
  editable: boolean;
  /** 目标语言，null 为自动 */
  target: string | null;
  original: string;
  /** 每个翻译服务一份 */
  outputs: Output[];
  error: string;
  needsScreenAccess: boolean;
}

/** 与 Rust `session::Output` 对应 */
export interface Output {
  id: string;
  name: string;
  status: "translating" | "done" | "failed";
  /** 翻译中时是已经翻出来的部分 */
  text: string;
  error: string;
  needsKey: boolean;
  needsLanguages: boolean;
  /** 服务用不了，有网页说明原因 */
  hasHelp: boolean;
}

export const getSession = () => invoke<Session>("get_session");
export const translateAgain = () => invoke<void>("translate_again");
/** 重试一个翻译服务 */
export const retryTranslation = (id: string) =>
  invoke<void>("retry_translation", { id });
/** 换目标语言并记住。不是输入框的内容会自动重翻 */
export const setTarget = (target: string | null) =>
  invoke<void>("set_target", { target });
export const translateInput = (text: string) =>
  invoke<void>("translate_input", { text });
export const readClipboardText = () =>
  invoke<string>("read_clipboard_text");
export const copyAndClose = (text: string) =>
  invoke<void>("copy_and_close", { text });
export const copySelection = (text: string) =>
  invoke<void>("copy_selection", { text });
export const hidePopup = () => invoke<void>("hide_popup");
export const resizePopup = (height: number) =>
  invoke<void>("resize_popup", { height });
export const openScreenAccessSettings = () =>
  invoke<void>("open_screen_access_settings");
export const openLanguageSettings = () =>
  invoke<void>("open_language_settings");

/** 与 Rust `commands::EngineInfo` 对应 */
export interface Engine {
  id: string;
  name: string;
  description: string;
  selected: boolean;
  /** 大模型翻译，否则是普通翻译 */
  isLlm: boolean;
  /** 在本机翻译，语言包在系统设置里下载 */
  isLocal: boolean;
  needsKey: boolean;
  hasKey: boolean;
  /** 当前模型名，不能换模型时为 null */
  model: string | null;
  /** 可选的模型 */
  models: { id: string; note: string }[];
}

export const openTranslatorSettings = () =>
  invoke<void>("open_translator_settings");
export const getTranslators = () => invoke<Engine[]>("get_translators");
/**
 * 选用这几个。key 为空表示沿用已存的，model 为空表示用默认的。
 * 有变化会先验证，不能用时 reject，错误信息可直接展示
 */
export const saveTranslators = (
  choices: { id: string; key: string; model: string }[],
) => invoke<void>("save_translators", { choices });
export const deleteTranslatorKey = (id: string) =>
  invoke<void>("delete_translator_key", { id });
/** 服务现在能不能用 */
export const checkTranslator = (id: string) =>
  invoke<boolean>("check_translator", { id });
/** 打开说明服务为什么用不了的网页 */
export const openHelpPage = (id: string) =>
  invoke<void>("open_help_page", { id });
export const openKeyPage = (id: string) =>
  invoke<void>("open_key_page", { id });

/** 与 Rust `config::Shortcuts` 对应 */
export type ActionKey = 
  | "panel"
  | "captureTranslate"
  | "inputTranslate"
  | "captureText";
export type Shortcuts = Record<ActionKey, string>;

export interface ShortcutInfo {
  labels: Record<ActionKey, string>;
  current: Shortcuts;
  defaults: Shortcuts;
}

export const getShortcuts = () => invoke<ShortcutInfo>("get_shortcuts");
/** 校验失败时 reject，错误信息可直接展示 */
export const checkShortcut = (accelerator: string) =>
  invoke<void>("check_shortcut", { accelerator });
/** 有一个不能用就整组不生效，并 reject 原因 */
export const setShortcuts = (shortcuts: Shortcuts) =>
  invoke<void>("set_shortcuts", { shortcuts });
/** 关闭调用方自己的窗口 */
export const closeWindow = () => invoke<void>("close_window");
