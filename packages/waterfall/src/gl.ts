// WebGL2 drawing for the waterfall body.
//
// The history lives on the GPU in a ring of rows: one byte per screen column,
// the same bytes the spectrum rows carry, plus each row's dBFS range. A new
// spectrum line is one texSubImage2D of one row. The fragment shader turns a
// byte into dBFS, places it in the level window and looks the color up in the
// palette, and it reads the ring from the newest row, so scrolling, the
// palette and the levels are all uniforms or a 256-texel upload: changing them
// never uploads the history again.

const VERTEX = `#version 300 es
void main() {
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
`

const FRAGMENT = `#version 300 es
precision highp float;
precision highp int;
uniform sampler2D uRows;
uniform sampler2D uRanges;
uniform sampler2D uPalette;
uniform int uRowCount;
uniform int uHead;
uniform float uHeight;
uniform float uLo;
uniform float uHi;
out vec4 color;
void main() {
  int x = int(gl_FragCoord.x);
  float fromTop = uHeight - gl_FragCoord.y;
  int r = min(uRowCount - 1, int(floor(fromTop * float(uRowCount) / uHeight)));
  int row = (uHead + r) % uRowCount;
  float v = floor(texelFetch(uRows, ivec2(x, row), 0).r * 255.0 + 0.5);
  vec2 range = texelFetch(uRanges, ivec2(row, 0), 0).rg;
  if (range.y <= range.x) {
    color = vec4(0.027, 0.035, 0.047, 1.0);
    return;
  }
  float db = range.x + v * (range.y - range.x) / 255.0;
  float t = (db - uLo) / max(1.0, uHi - uLo);
  int index = int(clamp(floor(t * 255.0 + 0.5), 0.0, 255.0));
  color = texelFetch(uPalette, ivec2(index, 0), 0);
}
`

/** What draws the waterfall body: the setting, what is drawing now, and the GPU's name or why the CPU draws. */
export type RendererStatus = { setting: "auto" | "gpu" | "cpu"; active: "gpu" | "cpu"; detail: string; measuring: boolean }

/** One line for Settings and Diagnostics. */
export function rendererLine(status: RendererStatus | null): string {
  if (!status) return "Now: not drawn yet."
  if (status.measuring) return `Now: comparing the GPU (${status.detail}) with the CPU.`
  return status.active === "gpu" ? `Now: GPU, ${status.detail}.` : `Now: CPU, ${status.detail}.`
}

/** Renderer names that mean the "GPU" is drawn by the CPU. */
const SOFTWARE = /swiftshader|llvmpipe|softpipe|lavapipe|software|basic render|mesa offscreen|gdi generic/i

export function isSoftwareRenderer(name: string) {
  return SOFTWARE.test(name)
}

let probed: { renderer: string } | { error: string } | null = null

/**
 * The GPU WebGL2 would use, read once from a throwaway context that is then
 * given back, so a page that ends up drawing on the CPU holds no GPU context.
 * Refuses a context the browser itself says would be slow.
 */
export function probeGpu(): { renderer: string } | { error: string } {
  if (probed) return probed
  try {
    const gl = document.createElement("canvas").getContext("webgl2", { failIfMajorPerformanceCaveat: true })
    if (!gl) probed = { error: "no fast WebGL2" }
    else {
      try {
        const debug = gl.getExtension("WEBGL_debug_renderer_info")
        const name = debug ? gl.getParameter(debug.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER)
        probed = { renderer: typeof name === "string" && name ? name : "unknown GPU" }
      } finally {
        gl.getExtension("WEBGL_lose_context")?.loseContext()
      }
    }
  } catch (error) {
    probed = { error: `WebGL2 failed: ${error instanceof Error ? error.message : String(error)}` }
  }
  return probed
}

export type GlOpen = { body: GlBody } | { error: string }

export class GlBody {
  readonly gl: WebGL2RenderingContext
  readonly renderer: string
  readonly maxTexture: number
  private program: WebGLProgram
  private rowsTex: WebGLTexture
  private rangesTex: WebGLTexture
  private paletteTex: WebGLTexture
  private vao: WebGLVertexArrayObject
  private loc: Record<"rowCount" | "head" | "height" | "lo" | "hi", WebGLUniformLocation | null>
  private range = new Float32Array(2)
  width = 0
  rows = 0
  paletteId = ""
  lost = false

  /**
   * A context on `canvas`, or why there is none. `strict` refuses a context
   * the browser itself says would be slow (a software fallback).
   */
  static open(canvas: HTMLCanvasElement, strict: boolean): GlOpen {
    let gl: WebGL2RenderingContext | null = null
    try {
      gl = canvas.getContext("webgl2", {
        alpha: false,
        antialias: false,
        depth: false,
        stencil: false,
        premultipliedAlpha: false,
        preserveDrawingBuffer: false,
        failIfMajorPerformanceCaveat: strict,
      })
    } catch (error) {
      return { error: `WebGL2 failed: ${error instanceof Error ? error.message : String(error)}` }
    }
    if (!gl) return { error: strict ? "no fast WebGL2" : "no WebGL2" }
    if (gl.isContextLost()) return { error: "GPU context lost" }
    try {
      return { body: new GlBody(gl) }
    } catch (error) {
      return { error: error instanceof Error ? error.message : String(error) }
    }
  }

  private constructor(gl: WebGL2RenderingContext) {
    this.gl = gl
    const debug = gl.getExtension("WEBGL_debug_renderer_info")
    const name = debug ? gl.getParameter(debug.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER)
    this.renderer = typeof name === "string" && name ? name : "unknown GPU"
    this.maxTexture = Number(gl.getParameter(gl.MAX_TEXTURE_SIZE)) || 2048
    this.program = link(gl, VERTEX, FRAGMENT)
    const vao = gl.createVertexArray()
    const rowsTex = gl.createTexture()
    const rangesTex = gl.createTexture()
    const paletteTex = gl.createTexture()
    if (!vao || !rowsTex || !rangesTex || !paletteTex) throw new Error("WebGL2 out of resources")
    this.vao = vao
    this.rowsTex = rowsTex
    this.rangesTex = rangesTex
    this.paletteTex = paletteTex
    gl.useProgram(this.program)
    gl.uniform1i(gl.getUniformLocation(this.program, "uRows"), 0)
    gl.uniform1i(gl.getUniformLocation(this.program, "uRanges"), 1)
    gl.uniform1i(gl.getUniformLocation(this.program, "uPalette"), 2)
    this.loc = {
      rowCount: gl.getUniformLocation(this.program, "uRowCount"),
      head: gl.getUniformLocation(this.program, "uHead"),
      height: gl.getUniformLocation(this.program, "uHeight"),
      lo: gl.getUniformLocation(this.program, "uLo"),
      hi: gl.getUniformLocation(this.program, "uHi"),
    }
    for (const [unit, tex] of [rowsTex, rangesTex, paletteTex].entries()) {
      gl.activeTexture(gl.TEXTURE0 + unit)
      gl.bindTexture(gl.TEXTURE_2D, tex)
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST)
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST)
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)
    }
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1)
    const error = gl.getError()
    if (error !== gl.NO_ERROR && !gl.isContextLost()) throw new Error(`WebGL2 setup error ${error}`)
  }

  /** Whether a ring this size fits in one texture. */
  fits(width: number, rows: number) {
    return width <= this.maxTexture && rows <= this.maxTexture
  }

  /** A new, black ring of `rows` lines, `width` columns each. */
  resize(width: number, rows: number) {
    const gl = this.gl
    this.width = width
    this.rows = rows
    gl.activeTexture(gl.TEXTURE0)
    gl.bindTexture(gl.TEXTURE_2D, this.rowsTex)
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, width, rows, 0, gl.RED, gl.UNSIGNED_BYTE, null)
    gl.activeTexture(gl.TEXTURE1)
    gl.bindTexture(gl.TEXTURE_2D, this.rangesTex)
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RG32F, rows, 1, 0, gl.RG, gl.FLOAT, null)
  }

  /** Replace the whole ring: `width` bytes per row and two floats (dBFS low, high) per row. Rows with no range draw black. */
  putAll(bytes: Uint8Array, ranges: Float32Array) {
    const gl = this.gl
    gl.activeTexture(gl.TEXTURE0)
    gl.bindTexture(gl.TEXTURE_2D, this.rowsTex)
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, this.width, this.rows, gl.RED, gl.UNSIGNED_BYTE, bytes)
    gl.activeTexture(gl.TEXTURE1)
    gl.bindTexture(gl.TEXTURE_2D, this.rangesTex)
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, this.rows, 1, gl.RG, gl.FLOAT, ranges)
  }

  setPalette(id: string, words: Uint32Array) {
    if (id === this.paletteId) return
    const gl = this.gl
    gl.activeTexture(gl.TEXTURE2)
    gl.bindTexture(gl.TEXTURE_2D, this.paletteTex)
    const bytes = new Uint8Array(words.buffer, words.byteOffset, 256 * 4)
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, 256, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, bytes)
    this.paletteId = id
  }

  /** Store one line (`width` bytes) and its dBFS range at ring row `y`. */
  putRow(y: number, bytes: Uint8Array, range: [number, number]) {
    const gl = this.gl
    gl.activeTexture(gl.TEXTURE0)
    gl.bindTexture(gl.TEXTURE_2D, this.rowsTex)
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, y, this.width, 1, gl.RED, gl.UNSIGNED_BYTE, bytes)
    this.range[0] = range[0]
    this.range[1] = range[1]
    gl.activeTexture(gl.TEXTURE1)
    gl.bindTexture(gl.TEXTURE_2D, this.rangesTex)
    gl.texSubImage2D(gl.TEXTURE_2D, 0, y, 0, 1, 1, gl.RG, gl.FLOAT, this.range)
  }

  /** Draw the ring starting at row `head` at the top, with the given level window. */
  draw(head: number, lo: number, hi: number) {
    const gl = this.gl
    const canvas = gl.canvas as HTMLCanvasElement
    gl.viewport(0, 0, canvas.width, canvas.height)
    gl.useProgram(this.program)
    for (const [unit, tex] of [this.rowsTex, this.rangesTex, this.paletteTex].entries()) {
      gl.activeTexture(gl.TEXTURE0 + unit)
      gl.bindTexture(gl.TEXTURE_2D, tex)
    }
    gl.uniform1i(this.loc.rowCount, Math.max(1, this.rows))
    gl.uniform1i(this.loc.head, head)
    gl.uniform1f(this.loc.height, canvas.height)
    gl.uniform1f(this.loc.lo, lo)
    gl.uniform1f(this.loc.hi, hi)
    gl.bindVertexArray(this.vao)
    gl.drawArrays(gl.TRIANGLES, 0, 3)
    gl.bindVertexArray(null)
  }

  /** Wait for the GPU, to time a frame honestly. */
  finish() {
    this.gl.finish()
  }
}

function compile(gl: WebGL2RenderingContext, type: number, source: string) {
  const shader = gl.createShader(type)
  if (!shader) throw new Error("WebGL2 could not create a shader")
  gl.shaderSource(shader, source)
  gl.compileShader(shader)
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS) && !gl.isContextLost()) {
    const log = gl.getShaderInfoLog(shader) ?? ""
    gl.deleteShader(shader)
    throw new Error(`WebGL2 shader failed: ${log.trim().slice(0, 200)}`)
  }
  return shader
}

function link(gl: WebGL2RenderingContext, vertex: string, fragment: string) {
  const program = gl.createProgram()
  if (!program) throw new Error("WebGL2 could not create a program")
  const vs = compile(gl, gl.VERTEX_SHADER, vertex)
  const fs = compile(gl, gl.FRAGMENT_SHADER, fragment)
  gl.attachShader(program, vs)
  gl.attachShader(program, fs)
  gl.linkProgram(program)
  gl.deleteShader(vs)
  gl.deleteShader(fs)
  if (!gl.getProgramParameter(program, gl.LINK_STATUS) && !gl.isContextLost()) {
    throw new Error(`WebGL2 program failed: ${(gl.getProgramInfoLog(program) ?? "").trim().slice(0, 200)}`)
  }
  return program
}
