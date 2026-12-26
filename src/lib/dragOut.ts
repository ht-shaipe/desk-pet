import { startDrag } from "@crabnebula/tauri-plugin-drag";

/** 通用拖拽预览图标（48×48 圆角渐变 PNG，data URL）。 */
const DRAG_ICON =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAADAAAAAwCAYAAABXAvmHAAABLElEQVR42tXayW7CQBAE0PrXJCw2BgzG2BgwZN/+tE7ec0yHg6MIhJCIEDXSa5VGc+i+zgxw4rrpZLwknLsu3fC/DXTbzXjNjjffs0MCDjZ/18+oZG+AjpNRiXTze0N03ZyK2gF6g5yKfgfwbEPQrvn+MKcyOFaUwRlZEAZ3nFMZXL+gMgwmBZXBs6IM3tSCMAyDgsowmhVUhlFoQRjGYUll8OcllcGPLAjDJC6pDJOFBWGYJiWVIUgqKkOwtCAMs1VFZQjXFZUhTC0Iw9yKMkSbisoQbWsqQ3xfUxniBwvCsLCibHc/mjzWVNTeTidPtiGoHWD5XFNRO8DqpaGiP+9k0s3/rPVrQyUH34rTt4YKjr7Wp+926Iqd/Gdi89Hwmpz9e2X7+cVLOrWvb1ETuVIZ23UJAAAAAElFTkSuQmCC";

/**
 * 把本地文件拖出到其他 App（Finder 等）。
 * 在 HTML5 `draggable` 元素的 `dragstart` 中调用；用户取消或平台不支持时静默。
 */
export async function dragOut(
  paths: string[],
  mode: "copy" | "move" = "copy",
): Promise<void> {
  if (!paths.length) {
    return;
  }
  try {
    await startDrag({ item: paths, icon: DRAG_ICON, mode });
  } catch {
    // 用户取消 / 平台不支持：忽略
  }
}
