// SPDX-License-Identifier: GPL-2.0-or-later

/** The themes as a list to choose from shows them. No DOM here. */
export const THEME_GROUPS = [
  { label: "Usual", themes: ["system", "deep", "daylight", "slate", "harbour", "forest", "plum", "copper"] },
  { label: "Light", themes: ["paper", "rose", "quiet-light"] },
  { label: "At night", themes: ["night", "night-amber", "night-green", "oled"] },
  { label: "Easier to see", themes: ["contrast", "contrast-light", "safe", "safe-light"] },
  { label: "Few colours", themes: ["quiet", "mono", "mono-light"] },
  { label: "Seasons", themes: ["spring", "summer", "autumn", "winter"] },
  { label: "Old equipment", themes: ["tube-green", "tube-amber", "cassette", "blueprint"] },
] as const

export type ThemeName = (typeof THEME_GROUPS)[number]["themes"][number]

/** Theme names. `system` follows the OS. `deep` is the built-in dark palette. */
export const THEMES: readonly ThemeName[] = THEME_GROUPS.flatMap((group): readonly ThemeName[] => group.themes)

const LABELS: Partial<Record<ThemeName, string>> = {
  night: "Night, red",
  "night-amber": "Night, amber",
  "night-green": "Night, green",
  oled: "Black, for OLED",
  contrast: "High contrast, dark",
  "contrast-light": "High contrast, light",
  safe: "Colour-safe, dark",
  "safe-light": "Colour-safe, light",
  quiet: "Quiet, dark",
  "quiet-light": "Quiet, light",
  mono: "Grey, dark",
  "mono-light": "Grey, light",
  "tube-green": "Green tube",
  "tube-amber": "Amber tube",
}

export const themeLabel = (name: ThemeName) => LABELS[name] ?? name[0]!.toUpperCase() + name.slice(1)

export const isThemeName = (value: unknown): value is ThemeName => THEMES.some((theme) => theme === value)
