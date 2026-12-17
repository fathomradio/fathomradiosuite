import "./theme.css"

/** Theme names. `system` follows the OS. `deep` is the built-in dark palette. */
export const THEMES = ["system", "deep", "night", "daylight"] as const

export type ThemeName = (typeof THEMES)[number]

/** The selection apps apply at startup. */
export const DEFAULT_THEME: ThemeName = "system"

export function isThemeName(value: string | null | undefined): value is ThemeName {
  return THEMES.some((theme) => theme === value)
}

/** Put `data-theme` on `root`. Unknown values become System. */
export function applyTheme(theme: string, root: HTMLElement = document.documentElement): ThemeName {
  const name = isThemeName(theme) ? theme : DEFAULT_THEME
  root.dataset.theme = name
  return name
}

/** Read `data-theme`. Missing or unknown values are System. */
export function readTheme(root: HTMLElement = document.documentElement): ThemeName {
  return isThemeName(root.dataset.theme) ? root.dataset.theme : DEFAULT_THEME
}

export type SystemPalette = {
  window: string
  panel: string
  text: string
  muted: string
  accent: string
  line: string
}

export type SystemTheme = {
  source: "qt" | "gtk" | "none"
  name: string
  dark: boolean | null
  palette: SystemPalette | null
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

/** Put a desktop palette on the page, or clear it when `palette` is null. */
export function applySystemPalette(root: HTMLElement, palette: SystemPalette | null, dark: boolean | null) {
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
  return theme.name ? `Following your ${kind} theme (${theme.name}).` : `Following your ${kind} theme.`
}
