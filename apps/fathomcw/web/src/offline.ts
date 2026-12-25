// The desktop app's switch that keeps it off the internet. A browser page and
// the listener have none: the listener's only use of it is PSK Reporter.

type Invoke = (command: string, args?: object) => Promise<unknown>

const tauriInvoke = () => (globalThis as { __TAURI__?: { core?: { invoke?: Invoke } } }).__TAURI__?.core?.invoke

export async function readOffline(): Promise<boolean> {
  const invoke = tauriInvoke()
  return invoke ? (await invoke("net_offline")) as boolean : false
}

export async function setOffline(off: boolean): Promise<void> {
  await tauriInvoke()?.("net_set_offline", { off })
}

/** What PSK Reporter says while the app is kept off the internet, or null when it speaks for itself. */
export const pausedPsk = (offline: boolean, chosen: boolean): string | null =>
  offline && chosen ? "Paused: the app is kept off the internet (Settings → Diagnostics). Nothing is sent." : null
