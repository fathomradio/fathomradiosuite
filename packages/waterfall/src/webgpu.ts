/** Optional WebGPU path. WebGL2 remains the waterfall that draws. */

export const WEBGPU_SHADER = `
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
`

type GpuAdapter = { info?: { description?: string } }

type Gpu = {
  requestAdapter: () => Promise<GpuAdapter | null>
}

function navigatorGpu(): Gpu | undefined {
  return (navigator as Navigator & { gpu?: Gpu }).gpu
}

/** Whether this browser exposes WebGPU. Absence is normal; WebGL2 still draws. */
export async function probeWebGpu(): Promise<{ adapter: string } | { error: string }> {
  const gpu = navigatorGpu()
  if (!gpu) return { error: "WebGPU is not available" }
  try {
    const adapter = await gpu.requestAdapter()
    if (!adapter) return { error: "no WebGPU adapter" }
    return { adapter: adapter.info?.description || "WebGPU" }
  } catch (error) {
    return { error: error instanceof Error ? error.message : String(error) }
  }
}
