# Shared UI specification

FathomCW, FathomDigital, FathomModem, and FathomLogger share one visual system. An operator with all four windows open should see one family of applications: same type, same colors, same window chrome, same waterfall language. The window title is the only thing that says which program it is. The shared core is [fathomradio/fathom](https://github.com/fathomradio/fathom). The applications are [fathomradio/fathomcw](https://github.com/fathomradio/fathomcw), [fathomradio/fathomdigital](https://github.com/fathomradio/fathomdigital), [fathomradio/fathommodem](https://github.com/fathomradio/fathommodem), and [fathomradio/fathomlogger](https://github.com/fathomradio/fathomlogger).

FathomCW is the reference for chrome that already ships. This document is the contract new screens follow, and the contract a change in any of the four has to update.

## Stack

Match the FathomCW desktop shell:

| Piece | Version in FathomCW |
| --- | --- |
| Desktop | Tauri v2 |
| UI | React 19, TypeScript |
| Bundler | Vite 8 |
| CSS | Tailwind CSS v4 |
| Type | `@fontsource/ibm-plex-sans`, `@fontsource/ibm-plex-mono` |
| Primitives | Radix UI (`@radix-ui/react-slot` and the unstyled primitives a control needs) |
| Icons | Lucide |
| Lint | oxlint |
| Class helpers | `class-variance-authority`, `clsx`, `tailwind-merge` |

Weights that load: IBM Plex Sans 400, 500, 600. IBM Plex Mono 400, 500. The sans face is the UI. The mono face is frequencies, callsigns, SNR, and decoded text.

Do not add a second component kit, a second icon set, or a second font.

## Windowing

| App | Title | Identifier | Dev server |
| --- | --- | --- | --- |
| FathomCW | Fathom | `radio.fathom.app` | `127.0.0.1:43117` |
| FathomDigital | Fathom Digital | `radio.fathom.digital` | `127.0.0.1:43118` |
| FathomModem | Fathom Modem | `radio.fathom.modem` | `127.0.0.1:43119` |
| FathomLogger | Fathom Logger | `radio.fathom.logger` | `127.0.0.1:43120` |

FathomLogger's identifier is the one that repository already uses. Its dev-server port is not pinned there yet; 43120 is reserved here so the four ports stay distinct. If a repository already chose a different port or identifier, this table changes to match it. The four ports and the four identifiers stay distinct.

Every window opens at 1280×820 and is resizable. The minimum useful size is the size at which the waterfall and the decode column are both still visible: 960×640. Below that, the decode column stacks under the waterfall instead of disappearing.

The title bar is the native title bar. There is no custom traffic-light strip. Settings, help, and modal dialogs are drawers and overlays inside the page, the same ones FathomCW already uses (`Drawer`, dialog focus trap, help overlay).

## Themes

Thirty themes. The attribute is `data-theme` on the document element. System is the default. Deep is the built-in dark shack palette.

| Theme | `data-theme` | Behavior |
| --- | --- | --- |
| System | `system` | Follows the OS light or dark setting and the OS accent. This is the default. |
| Deep | `deep` | The built-in dark tokens in the table below. FathomCW leaves these as the `@theme` defaults. |
| Night | `night` | Red, dim, for a dark shack. |
| Daylight | `daylight` | High contrast for a bright room. |
| 26 more | see `names.ts` of `@fathom/theme` | High contrast, colour-safe, few colours, black for OLED, other night colours, seasons, old equipment. |

The page-background token stays `--color-abyss`. The dark theme that uses those defaults is Deep (`data-theme="deep"`).

| Token | Deep | Night | Daylight |
| --- | --- | --- | --- |
| `--color-abyss` | `#07090c` | `#070101` | `#eef2f5` |
| `--color-panel` | `#10161c` | `#120404` | `#ffffff` |
| `--color-line` | `#243140` | `#3b1010` | `#b9c6d1` |
| `--color-ink` | `#e7eef2` | `#ff8f7a` | `#0b1620` |
| `--color-muted` | `#8aa0ae` | `#a8584c` | `#475b6a` |
| `--color-amber` | `#f0a202` | `#ff4d2e` | `#a05a00` |
| `--color-foam` | `#7dffe1` | `#ff7a5c` | `#005f4e` |

`--font-sans` is `"IBM Plex Sans", ui-sans-serif, system-ui, sans-serif`. `--font-mono` is `"IBM Plex Mono", ui-monospace, monospace`.

Night is red only, and dim, so a dark shack does not wipe out the operator's night vision. Do not introduce a blue or green accent in that theme.

Daylight is the high-contrast palette for a bright room.

`data-theme="system"` follows the OS. The page uses `color-scheme: light dark`, `Canvas` / `CanvasText`, and `AccentColor` shaded so it stays readable (the same mix FathomCW already applies: toward black in light mode, toward white in dark mode). On Linux the desktop shell may replace those with the Qt or GTK palette it already knows how to read. Windows and macOS follow the OS light/dark setting. System theme is allowed to look like the host. Deep, night, and daylight are not.

The desktop window zooms from 50 to 200 % with Ctrl and +, - or 0, or under **Settings**. A browser uses its own zoom.

`:focus-visible` is a 2 px amber outline, 1 px offset. Buttons and icon buttons use that ring and do not remove it.

## Controls

Buttons match the FathomCW variants:

- Default: amber fill, abyss text, height 36 px (`h-9`), horizontal padding 16 px, `rounded-md`, small type (14 px) at medium weight.
- Small: height 32 px, 12 px type.
- Outline: 1 px `--color-line` border, panel fill, ink text.
- Ghost: ink text, no border.
- Disabled: 40% opacity, no pointer.
- Hover on outline and ghost: a 5% white wash in the dark themes. Daylight uses a dark wash of the same strength.

Gaps inside a control are 8 px. The page grid is 8 px. Do not invent a 6 px or 10 px spacing step.

Decoded text, the dial, SNR, and offsets are mono. Labels and prose are sans.

## Digital layout

FathomDigital's window, top to bottom:

1. **Top bar.** App title, mode, dial, emission, UTC clock, overflow into settings. One row, 48 px, panel fill, 1 px line along the bottom.
2. **Waterfall.** Takes the remaining width beside the decode column. Frequency scale along the top of the waterfall, mono, in audio hertz relative to the dial. The passband overlay for the selected mode is an amber rectangle at about 30% opacity. Other decoded signals are foam ticks.
3. **Decode column.** 360 px on a 1280 px window, on the right. Mono rows: time, offset, SNR, text. The column stacks under the waterfall below 960 px wide.
4. **Composer.** One row at the bottom, 56 px. Mode parameters, the text to send, and one amber Send button. Send is disabled until a mode with an encoder is selected. Send is the operator's act. It is the only control that may lead to PTT, and only after the samples exist.

Settings open in the same drawer pattern as FathomCW. Help opens in the same overlay. Neither is a new visual language.

## Waterfall palettes

A palette is an ordered list of hex stops, weakest to strongest, identical to FathomCW so a saved palette file opens in any Fathom app. Storage key: `fathom.palettes`.

| Id | Name | Stops |
| --- | --- | --- |
| `ocean` | Ocean | `#04080e`, `#081c48`, `#0c5c8c`, `#28b496`, `#e6be28`, `#fff6d6` |
| `vivid` | Vivid (high contrast) | `#000000`, `#000008`, `#00002e`, `#061a8c`, `#0057ff`, `#00c8ff`, `#3dff9a`, `#e8ff1a`, `#ff9a00`, `#ff2a00`, `#ff0080`, `#ffffff` |
| `heat` | Heat | `#000000`, `#780000`, `#dc4600`, `#ffc828`, `#ffffec` |
| `gray` | Gray | `#080a0c`, `#ffffff` |
| `red` | Night red | `#020000`, `#3c0000`, `#960a00`, `#e63c1e`, `#ffaa8c` |

The GPU palette is a 256×1 texture. Stops are interpolated in the same way FathomCW already interpolates them: 256 RGB entries, weakest to strongest. User palettes are another list of stops, two to 256 colors, hex only.

Night theme does not force the red palette, but the red palette is the one offered first when the theme is night.

## GPU waterfall

The renderer is shared in behavior even while it still lives in each app.

**Backends.** WebGL2 is the baseline. WebGPU is optional. If the only GL renderer is a software rasterizer (llvmpipe, softpipe, swiftshader, lavapipe, and the other names that mean "this is the CPU"), do not use it. Draw the column on the CPU. A software GL path costs more than the CPU renderer and misses the frame budget.

**Textures.**

- History: one channel, 8-bit, one texel per FFT bin on X and one spectrum line on Y. Nearest filtering. Clamp to edge.
- Ranges: two floats per line, `db_min` and `db_max`, the same values as `WaterfallFrame`.
- Palette: 256×1, RGBA, nearest.

**Upload.** A new line is a single row write at the current head. The head advances. Old rows stay where they are. A palette change replaces the 256 texels and does not touch history. A resize allocates a new ring and clears it.

**Draw.** The fragment shader reads the row at `(head + y) mod rows`, expands the byte through that row's dB range, and looks up the palette. A row with `db_max <= db_min` draws the abyss color. Sampling is nearest so bin edges stay hard.

FathomDigital's bytes already count from the noise floor when the line was heard. It gives every row, and the level window, the range 0 to 255. A new noise floor then changes only new lines, on the GPU as on the CPU. The operator's darkest level and span change the palette, so they reach older lines too.

**Refresh.** The display runs at the display rate, 60 to 120 fps, vsync. New spectrum lines arrive at the FFT hop, which is slower. A frame with no new line still draws, so a resize or an overlay move is not stuck to the hop. If a paint is late, drop the paint. Do not drop audio to catch the display.

**Resolution.** The canvas backing store is CSS width and height times `devicePixelRatio`. The texture is one texel per bin, not per device pixel. The shader maps bins to pixels. Overlays (scale, passband, decode markers) are vectors in CSS pixels above the canvas, so they stay sharp when the spectrogram is soft-edged only by the FFT.

**Overlays.** `PassbandOverlay` is the selected mode: `low_hz`, `high_hz`, amber stroke. Decode marks use `DecodeEvent.offset_hz` and foam. Overlays are not written into the history texture, so a palette change does not bake old marks into the picture.

**CPU path.** The same bytes, the same range, the same 256-color ramp. It exists for machines that failed the GPU probe, and for tests. It is not a second design.

The shader below is the shape of that draw. `WaterfallFrame.levels` is 0..=255. An `r8unorm` history texture returns 0..1 from the load, and the shader multiplies by 255 before the same expansion. An `r8uint` texture already holds the byte.

```wgsl
struct Uniforms {
  row_count: u32,
  head: u32,
  height: f32,
  db_lo: f32,
  db_hi: f32,
}

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var rows: texture_2d<u32>;
@group(0) @binding(2) var ranges: texture_2d<f32>;
@group(0) @binding(3) var palette: texture_2d<f32>;

@fragment
fn fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {
  let x = i32(pos.x);
  let from_top = u.height - pos.y;
  let r = min(u.row_count - 1u, u32(from_top * f32(u.row_count) / u.height));
  let row = i32((u.head + r) % u.row_count);
  let byte = textureLoad(rows, vec2i(x, row), 0).r;
  let range = textureLoad(ranges, vec2i(row, 0), 0).rg;
  if (range.y <= range.x) {
    return vec4f(0.027, 0.035, 0.047, 1.0);
  }
  let db = range.x + f32(byte) * (range.y - range.x) / 255.0;
  let t = clamp((db - u.db_lo) / max(1.0, u.db_hi - u.db_lo), 0.0, 1.0);
  let index = i32(clamp(t * 255.0 + 0.5, 0.0, 255.0));
  return textureLoad(palette, vec2i(index, 0), 0);
}
```

The abyss fallback color in that shader is `#07090c`. The WebGL2 baseline uses the same uniforms and the same textures. FathomCW's current WebGL2 waterfall already stores history as a ring of rows with a per-row dB range and a 256-wide palette. Optional WebGPU uses that same layout. It does not invent a second history format.

## Cross-suite parity

A better pattern discovered in one Fathom app is a suite change. Promote the shared piece into [fathomradio/fathom](https://github.com/fathomradio/fathom), which owns the shared UI kit and the canonical suite docs. This document stays aligned with that kit.

- **Chrome, type, color, density, focus, drawers.** Update this document and land the shared control in `fathomradio/fathom`. When an existing screen already has a rule and this document disagrees, fix the document, then the apps.
- **Waterfall shader, palette file, overlay geometry.** One texture layout, one palette file, one overlay model. WebGL2 is the baseline and WebGPU is optional. A shader improvement lands with the app that found it and is promoted into `fathomradio/fathom` against this contract.
- **DSP primitives** (`Spectrum`, the ring, a window, a FEC block). They live in a leaf crate so another Fathom app can depend on them without taking the mode catalog. An improvement that more than one app needs moves into `fathomradio/fathom`. The pull request names that follow-up.
- **A local fork** of a token, a shader uniform, or a control variant is a bug. The pull request updates the shared contract in `fathomradio/fathom` and this document together.

Checklist for a visual or DSP change that is not private to one mode:

1. Does `fathomradio/fathom`, FathomCW, FathomDigital, FathomModem, or FathomLogger already have this pattern?
2. If yes, use it.
3. If this change is better, update this spec (or the architecture doc, for a DSP contract) in the same change, and promote the shared piece into `fathomradio/fathom`.
4. Name the follow-up for each app that does not have the new pattern yet.

## What is not in this repository yet

The React app, the Tailwind theme file, and the WebGL2 waterfall canvas. WebGPU stays optional. Phase 1 of [modes-roadmap.md](modes-roadmap.md) builds them to this contract. Until that lands, the Rust types `WaterfallFrame` and `PassbandOverlay` are the data the renderer will consume, and this document is the look.
