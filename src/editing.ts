import { copySelection, readClipboardText } from "./api";
import { primaryPressed } from "./environment";

/**
 * 输入框里的复制、剪切、粘贴、全选、撤销。
 *
 * macOS 上这些键由「编辑」菜单派发，而本 App 没有菜单（见 Rust `platform::macos::install`），
 * 所以要自己处理。用 execCommand 改内容，撤销记录才能保留。返回是否已处理。
 */
export function handleEditingKey(
  event: KeyboardEvent,
  input: HTMLTextAreaElement | HTMLInputElement,
): boolean {
  if (!primaryPressed(event) || document.activeElement !== input) return false;
  const selected = input.value.slice(
    input.selectionStart ?? 0,
    input.selectionEnd ?? 0,
  );

  switch (event.key.toLowerCase()) {
    case "v":
      void readClipboardText().then((text) => {
        if (text) document.execCommand("insertText", false, text);
      });
      return true;
    case "c":
      // 没选中文字时交回小窗，复制译文
      if (selected) void copySelection(selected);
      return selected !== "";
    case "x":
      if (selected) {
        void copySelection(selected);
        document.execCommand("delete");
      }
      return true;
    case "a":
      input.select();
      return true;
    case "z":
      document.execCommand(event.shiftKey ? "redo" : "undo");
      return true;
    default:
      return false;
  }
}
