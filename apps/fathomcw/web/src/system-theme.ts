// The desktop's own colours. The desktop app reads the Qt (KDE, qt6ct, qt5ct)
// or GTK (GTK 4 / GTK 3, GNOME accent) palette on Linux; everywhere else the
// OS light/dark preference in the shared theme does the job.

export type SystemPalette = { window: string; panel: string; text: string; muted: string; accent: string; line: string }
export type SystemTheme = { source: "qt" | "gtk" | "none"; name: string; dark: boolean | null; palette: SystemPalette | null }

type Invoke = (command: string, args?: object) => Promise<unknown>

export async function readSystemTheme(): Promise<SystemTheme | null> {
  const invoke = (globalThis as { __TAURI__?: { core?: { invoke?: Invoke } } }).__TAURI__?.core?.invoke
  if (!invoke) return null
  try {
    return (await invoke("system_theme")) as SystemTheme
  } catch {
    return null
  }
}

const VARS: [keyof SystemPalette, string][] = [
  ["window", "--color-abyss"],
  ["panel", "--color-panel"],
  ["line", "--color-line"],
  ["text", "--color-ink"],
  ["muted", "--color-muted"],
  ["accent", "--color-amber"],
]

const HEX = /^#[0-9a-f]{6}$/i

/** Put the desktop palette on the page, or take it off again (`null`). */
export function applyPalette(root: HTMLElement, palette: SystemPalette | null, dark: boolean | null) {
  for (const [key, name] of VARS) {
    const value = palette?.[key]
    if (value && HEX.test(value)) root.style.setProperty(name, value)
    else root.style.removeProperty(name)
  }
  if (palette) {
    root.style.setProperty("--color-foam", dark === false ? "#005f4e" : "#7dffe1")
    root.style.colorScheme = dark === false ? "light" : "dark"
  } else {
    root.style.removeProperty("--color-foam")
    root.style.removeProperty("color-scheme")
  }
}

export function describeSystemTheme(theme: SystemTheme | null): string {
  if (!theme || theme.source === "none" || !theme.palette) return "Following your system's light or dark setting."
  const kind = theme.source === "qt" ? "Qt / KDE" : "GTK"
  return `Following your ${kind} theme${theme.name ? ` (${theme.name})` : ""}.`
}
