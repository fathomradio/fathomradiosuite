// The desktop app's own folders. A browser page has none.

type Invoke = (command: string, args?: object) => Promise<unknown>

/** Shows this window's settings or log folder in the file manager. */
export async function openFolder(kept: "settings" | "log"): Promise<void> {
  const invoke = (globalThis as { __TAURI__?: { core?: { invoke?: Invoke } } }).__TAURI__?.core?.invoke
  await invoke?.("open_folder", { kept })
}
