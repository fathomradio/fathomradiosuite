type Webview = { setZoom(factor: number): Promise<void> }

const tauri = (globalThis as { __TAURI__?: { webview?: { getCurrentWebview(): Webview } } }).__TAURI__

/** The window's own zoom. A browser has its own way. */
export const windowZoom = tauri?.webview
  ? (factor: number) => tauri.webview!.getCurrentWebview().setZoom(factor)
  : null
