/**
 * macOS 听写输入兜底：系统听写（及 FluidVoice 等 AX 合成输入）在 WKWebView 中
 * 的注入签名是一次携带整句文本的 keydown —— key 为完整语句、keyCode 为首字符
 * 编码（事件跟踪见 xterm.js#6185，macOS 27 + Tauri 2 可复现）。WKWebView 对这种
 * 非常规 keydown 的默认插入行为并不可靠，表现为听写时输入框"无反应"。
 *
 * 这里在捕获阶段识别该签名（key 为多字符可打印文本），接管默认行为并手动把
 * 语句插入焦点输入框，保证 v-model 与原生 input 事件正常更新：
 * - 正常键盘输入（单字符 key）与组合键完全不受影响；
 * - 若系统听写走 NSTextInputClient 原生路径正常插入（无多字符 keydown），
 *   本兜底天然不触发，二者互斥不会重复插入。
 */

/** UI Events 规范中长度大于 1 的具名按键值，命中则绝不是听写文本。 */
const NAMED_KEYS = new Set([
  "Enter", "Tab", "Shift", "Control", "Alt", "Meta", "CapsLock", "Escape",
  "Backspace", "Delete", "Insert", "Home", "End", "PageUp", "PageDown",
  "PrintScreen", "ScrollLock", "Pause", "NumLock", "ContextMenu", "Help",
  "Clear", "Copy", "Cut", "Paste", "Undo", "Redo", "Find", "Again", "Props",
  "Select", "Cancel", "Accept", "Execute", "ModeChange", "Space", "Process",
  "HangulMode", "JunjaMode", "FinalMode", "KanjiMode", "HanziMode", "Eisu",
  "KanaMode", "NonConvert", "Convert", "Muhenkan", "Henkan", "Romaji",
  "ZoomIn", "ZoomOut", "ZoomToggle", "SpellCheck", "Calendar", "Escape",
]);

/** keydown 是否符合听写/AX 合成输入签名：多字符且全为可打印文本。 */
function isDictationKey(event: KeyboardEvent): boolean {
  if (event.isComposing) return false;
  const key = event.key;
  if (key.length < 2 || NAMED_KEYS.has(key)) return false;
  if (/^(Arrow|Dead|Unidentified|F\d{1,2}$|Media|Audio|Meta|Logo|Alt)/.test(key)) return false;
  for (const ch of key) {
    const code = ch.codePointAt(0);
    if (code === undefined || code < 0x20 || code === 0x7f) return false;
  }
  return true;
}

/** event 目标是否为可输入元素（文本 input / textarea / contenteditable）。 */
function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target instanceof HTMLTextAreaElement) return !target.disabled && !target.readOnly;
  if (target instanceof HTMLInputElement) {
    const nonTextInput = ["checkbox", "radio", "button", "submit", "reset", "file", "range", "color", "image"];
    return !nonTextInput.includes(target.type) && !target.disabled && !target.readOnly;
  }
  return target.isContentEditable;
}

/** 把整句插入当前焦点处；优先 execCommand（保留撤销栈并原生触发 input 事件）。 */
function insertUtterance(text: string): boolean {
  if (document.execCommand("insertText", false, text)) return true;
  const active = document.activeElement;
  if (active instanceof HTMLTextAreaElement || active instanceof HTMLInputElement) {
    const start = active.selectionStart ?? active.value.length;
    const end = active.selectionEnd ?? start;
    active.setRangeText(text, start, end, "end");
    active.dispatchEvent(new Event("input", { bubbles: true }));
    return true;
  }
  return false;
}

/** 仅 macOS 安装：捕获阶段识别听写 keydown 并手动插入。 */
export function installDictationPolyfill(): void {
  if (!/Mac/i.test(navigator.userAgent)) return;
  window.addEventListener(
    "keydown",
    (event) => {
      if (!isDictationKey(event) || !isEditableTarget(event.target)) return;
      if (insertUtterance(event.key)) event.preventDefault();
    },
    { capture: true },
  );
}
