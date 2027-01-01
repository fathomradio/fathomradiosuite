// SPDX-License-Identifier: GPL-2.0-or-later

/** The themes as a list to choose from shows them. No DOM here. */
export const THEME_GROUPS = [
  { label: "Standard", themes: ["system", "deep", "daylight", "slate", "harbour", "forest", "plum", "copper"] },
  { label: "Light", themes: ["paper", "rose", "quiet-light"] },
  { label: "Night", themes: ["night", "night-amber", "night-green", "oled"] },
  { label: "Accessible", themes: ["contrast", "contrast-light", "safe", "safe-light"] },
  { label: "Few colors", themes: ["quiet", "mono", "mono-light"] },
  { label: "Seasons", themes: ["spring", "summer", "autumn", "winter"] },
  { label: "Retro", themes: ["tube-green", "tube-amber", "cassette", "blueprint"] },
] as const

export type ThemeName = (typeof THEME_GROUPS)[number]["themes"][number]

/** Theme names. `system` follows the OS. `deep` is the built-in dark palette. */
export const THEMES: readonly ThemeName[] = THEME_GROUPS.flatMap((group): readonly ThemeName[] => group.themes)

const LABELS: Partial<Record<ThemeName, string>> = {
  harbour: "Harbor",
  night: "Night, red",
  "night-amber": "Night, amber",
  "night-green": "Night, green",
  oled: "Black, for OLED",
  contrast: "High contrast, dark",
  "contrast-light": "High contrast, light",
  safe: "Color-blind safe, dark",
  "safe-light": "Color-blind safe, light",
  quiet: "Quiet, dark",
  "quiet-light": "Quiet, light",
  mono: "Gray, dark",
  "mono-light": "Gray, light",
  "tube-green": "Green phosphor",
  "tube-amber": "Amber phosphor",
}

export const themeLabel = (name: ThemeName) => LABELS[name] ?? name[0]!.toUpperCase() + name.slice(1)

export const isThemeName = (value: unknown): value is ThemeName => THEMES.some((theme) => theme === value)
