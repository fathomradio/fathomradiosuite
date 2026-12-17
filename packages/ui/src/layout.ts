/** Shared window and column sizes. The page grid is 8 px. */
export const layout = {
  window: { width: 1280, height: 820, minWidth: 960, minHeight: 640 },
  topBarPx: 48,
  decodeColumnPx: 360,
  composerPx: 56,
  controlGapPx: 8,
  pageGridPx: 8,
  focusOutlinePx: 2,
  focusOffsetPx: 1,
} as const

export type Layout = typeof layout
