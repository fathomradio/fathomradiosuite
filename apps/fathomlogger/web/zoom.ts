/** The window's own zoom. A browser has its own way. */
export const windowZoom = "__TAURI_INTERNALS__" in window
  ? async (factor: number) => (await import("@tauri-apps/api/webview")).getCurrentWebview().setZoom(factor)
  : null
