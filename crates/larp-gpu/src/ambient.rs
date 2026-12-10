//! The bounce light band (`LARP_AMBIENT_BAND`, off by default): a port of the earlier DILIH
//! runtime's `DILIH_AMBIENT_RT` band with `DILIH_AMBIENT_RT_RAISE` and
//! `DILIH_AMBIENT_CHROMA_SCRUB`, the set the owner called "might be best so far" (DILIH run
//! AO251: clean warm interiors, no blobs).
//!
//! With ray tracing the title traces its diffuse indirect light (screen probes) and resolves it
//! in `CS_ScreenProbes_TemporalResolve`. Where the structures its rays walk are partly wrong,
//! that light flickers, leaves blobs of shade and rooms black under lit lamps. The band keeps an
//! estimate of the indirect light running beside it, made from the frame: the light the visible
//! surfaces send out (the title keeps it for its screen traces, `CS_CacheScreenSpaceRadiance`) is
//! averaged in 64 x 36 cells, and every point gets the mean of the cells weighted by how much of
//! its surroundings they cover, as a directional value (first-order harmonics at 160 x 90
//! points). Right after the resolve the traced light is held between `least` and `most` times
//! that estimate: its detail inside the band, its swings and black rooms not. With the scrub,
//! the acid green, cyan and magenta of probes that hold no light are cleared first.
//!
//! Switches (read once):
//! - `LARP_AMBIENT_BAND=<least>,<most>` (`1`: `0.7,1.5`, the owner's pick). Unset: off, nothing
//!   of this module runs.
//! - `LARP_AMBIENT_SHARE=<share>` (default 0.8): the estimate's share of the light surfaces send.
//! - `LARP_AMBIENT_CHROMA_SCRUB=1`: the scrub (on in the owner's pick).
//! - `LARP_AMBIENT_BAND_VIEWS=light=<slot>/<entry>,depth=<slot>/<entry>,radiance=<slot>/<entry>`:
//!   where in the programs' view tables the images are. Default `light=1/22,depth=0/58,
//!   radiance=1/2`, DILIH's places (root parameter, dword 176 / 464 / 16, 32-byte entries),
//!   confirmed in larp by a log run (2026-12-08: the resolve `34fb51b8a0312e82` writes its light
//!   at 1/22, R32_UINT at the render size, and reads depth at 0/58, R32G8X24; the radiance
//!   program `e6d8226a6870f577` writes R11G11B10 at half size at 1/2).
//! - `LARP_AMBIENT_BAND_LOG=1` (alone or with the band): for the first dispatches of each of the
//!   two programs, a line with the program's hash and every view its tables name (slot/entry,
//!   unordered access or not, format and size), and which it takes; a line whenever a view is
//!   not what the band needs, so one run says the right entries.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

use crate::object::This;

/// The title programs the band follows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Role {
    /// `CS_ScreenProbes_TemporalResolve`: resolves the traced diffuse light.
    Resolve,
    /// `CS_CacheScreenSpaceRadiance`: keeps the light visible surfaces send out.
    Radiance,
}

/// The program's part, by its name in the container (as `crate::cullfirst`); `None` unless the
/// band or its log is on.
pub(crate) fn role_of(container: &[u8]) -> Option<Role> {
    if !on() && !log_on() {
        return None;
    }
    role(container)
}

fn role(container: &[u8]) -> Option<Role> {
    let has = |name: &[u8]| container.windows(name.len()).any(|w| w == name);
    if has(b"CS_ScreenProbes_TemporalResolve") {
        Some(Role::Resolve)
    } else if has(b"CS_CacheScreenSpaceRadiance") {
        Some(Role::Radiance)
    } else {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Band {
    least: f32,
    most: f32,
}

/// The band from the switch: `1` the owner's pick; else `<least>[,<most>]`, both multiples of the
/// estimate, 0 or more; the top never under the floor (and at least 0.001), four times when left
/// out. `None`: off. Pure, for testing.
fn parse_band(text: &str) -> Option<Band> {
    let text = text.trim();
    if text == "1" {
        return Some(Band { least: 0.7, most: 1.5 });
    }
    let mut parts = text.split(',').map(|p| p.trim().parse::<f32>().ok().filter(|v| v.is_finite() && *v >= 0.0));
    let least = parts.next().flatten()?;
    let most = parts.next().flatten().unwrap_or(4.0).max(least).max(1e-3);
    Some(Band { least, most })
}

fn band() -> Option<Band> {
    static SET: OnceLock<Option<Band>> = OnceLock::new();
    *SET.get_or_init(|| {
        let text = std::env::var("LARP_AMBIENT_BAND").ok()?;
        let band = parse_band(&text);
        match band {
            Some(b) => tracing::info!(
                least = b.least,
                most = b.most,
                share = share(),
                scrub = scrub(),
                "ambient band: the traced diffuse light is held in a band of an estimate made from the frame (LARP_AMBIENT_BAND)"
            ),
            None => tracing::warn!(set = %text, "LARP_AMBIENT_BAND is not 1 or <least>,<most>: off"),
        }
        band
    })
}

/// Whether the band is on.
pub(crate) fn on() -> bool {
    band().is_some()
}

fn log_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_AMBIENT_BAND_LOG").is_some_and(|v| v == "1"))
}

fn share() -> f32 {
    static SET: OnceLock<f32> = OnceLock::new();
    *SET.get_or_init(|| {
        std::env::var("LARP_AMBIENT_SHARE")
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(0.8)
    })
}

fn scrub() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_AMBIENT_CHROMA_SCRUB").is_some_and(|v| v == "1"))
}

/// Where the images are: (slot, entry) of the resolve's light and depth and of the radiance.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Places {
    light: (u8, u32),
    depth: (u8, u32),
    radiance: (u8, u32),
}

const DEFAULT_PLACES: Places = Places { light: (1, 22), depth: (0, 58), radiance: (1, 2) };

/// `LARP_AMBIENT_BAND_VIEWS` over [`DEFAULT_PLACES`]; a part not understood keeps its default.
/// Pure, for testing.
fn parse_places(text: Option<&str>) -> Places {
    let mut places = DEFAULT_PLACES;
    for part in text.unwrap_or_default().split(',') {
        let Some((name, at)) = part.split_once('=') else { continue };
        let Some((slot, entry)) = at.split_once('/') else { continue };
        let (Ok(slot), Ok(entry)) = (slot.trim().parse::<u8>(), entry.trim().parse::<u32>()) else { continue };
        match name.trim() {
            "light" => places.light = (slot, entry),
            "depth" => places.depth = (slot, entry),
            "radiance" => places.radiance = (slot, entry),
            _ => {}
        }
    }
    places
}

fn places() -> Places {
    static SET: OnceLock<Places> = OnceLock::new();
    *SET.get_or_init(|| parse_places(std::env::var("LARP_AMBIENT_BAND_VIEWS").ok().as_deref()))
}

const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=14, b0), DescriptorTable(SRV(t0)), DescriptorTable(UAV(u0)), UAV(u1), UAV(u2)"
#define CX 64
#define CY 36
#define CELLS (CX * CY)
#define PX 160
#define PY 90
cbuffer Set : register(b0) {
    float level; float constant_unused; float strength; float radius;
    float near; float tan_y; uint width; uint height;
    float follow; float most; float air_unused; float once_unused;
    uint scrub; float least_now;
};
Texture2D<float> depth : register(t0);
// Cells: the light they send out, then at CELLS the slow mean, from CELLS + 1 on where they are.
RWStructuredBuffer<float4> cells : register(u1);
// Three a point: red, green and blue, each a mean and a direction.
RWStructuredBuffer<float4> points : register(u2);
static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);
static const float MEAN_SHARE = 0.2;

// The point seen at a texel, in metres from the eye (x right, y up, z away).
float3 seen(int2 p, float2 size) {
    float d = depth.Load(int3(clamp(p, int2(0, 0), int2(size) - 1), 0));
    float z = min(near / max(d, 1e-7), 1000.0);
    float2 ndc = (float2(p) + 0.5) / size * 2.0 - 1.0;
    return float3(ndc.x * tan_y * size.x / size.y * z, -ndc.y * tan_y * z, z);
}

#ifdef KEEP
RWTexture2D<float3> radiance : register(u0);
[RootSignature(RS)]
[numthreads(8, 4, 1)]
void keep(uint3 at : SV_DispatchThreadID) {
    uint w, h;
    radiance.GetDimensions(w, h);
    float3 sum = 0;
    for (uint y = 0; y < 5; y++) for (uint x = 0; x < 5; x++) {
        uint2 p = uint2((float2(at.xy) + (float2(x, y) + 0.5) / 5.0) * float2(w, h) / float2(CX, CY));
        float3 c = max(radiance[p], 0.0);
        c = any(isnan(c)) || any(isinf(c)) ? 0.0 : c;
        // Lamps and glints count, but not for everything.
        c /= max(1.0, dot(c, LUMA) / 20.0);
        sum += c;
    }
    cells[at.y * CX + at.x] = float4(sum / 25.0, 1.0);
}
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void mean() {
    float3 sum = 0;
    for (uint i = 0; i < CELLS; i++) sum += cells[i].rgb;
    float4 was = cells[CELLS];
    float3 now = sum / CELLS;
    cells[CELLS] = float4(was.a > 0.0 ? lerp(was.rgb, now, follow) : now, 1.0);
}
#endif

#ifdef PLACE
[RootSignature(RS)]
[numthreads(8, 4, 1)]
void place(uint3 at : SV_DispatchThreadID) {
    float2 size = float2(width, height);
    float3 p = seen(int2((float2(at.xy) + 0.5) * size / float2(CX, CY)), size);
    cells[CELLS + 1 + at.y * CX + at.x] = float4(p, p.z * p.z);
}
#endif

#ifdef GATHER
[RootSignature(RS)]
[numthreads(8, 2, 1)]
void gather(uint3 at : SV_DispatchThreadID) {
    float2 size = float2(width, height);
    float3 p = seen(int2((float2(at.xy) + 0.5) * size / float2(PX, PY)), size);
    float r2 = 0.25 + 0.0025 * p.z * p.z;
    float whole = 0;
    float3 toward = 0, light = 0, red = 0, green = 0, blue = 0;
    for (uint i = 0; i < CELLS; i++) {
        float4 c = cells[CELLS + 1 + i];
        float3 L = cells[i].rgb;
        float3 d = c.xyz - p;
        float dd = dot(d, d);
        float w = c.w / (dd + r2);
        float3 dir = d / sqrt(dd + 0.25 * r2);
        whole += w;
        toward += w * dir;
        light += w * L;
        red += w * L.r * dir;
        green += w * L.g * dir;
        blue += w * L.b * dir;
    }
    whole = max(whole, 1e-6);
    light /= whole;
    toward /= whole;
    uint at0 = (at.y * PX + at.x) * 3;
    points[at0] = float4(red / whole - light.r * toward, light.r);
    points[at0 + 1] = float4(green / whole - light.g * toward, light.g);
    points[at0 + 2] = float4(blue / whole - light.b * toward, light.b);
}
#endif

#ifdef RAISE
RWTexture2D<uint> light : register(u0);
float3 unpack(uint v) {
    return float3(v & 511, (v >> 9) & 511, (v >> 18) & 511) * exp2(float(v >> 27) - 24.0);
}
uint pack(float3 c) {
    c = clamp(c, 0.0, 65408.0);
    float top = max(c.r, max(c.g, c.b));
    int e = clamp(int(floor(log2(max(top, 1e-9)))) + 16, 0, 31);
    float scale = exp2(float(24 - e));
    if (top * scale >= 511.5) { e = min(e + 1, 31); scale = exp2(float(24 - e)); }
    uint3 m = min(uint3(c * scale + 0.5), 511u);
    return m.r | (m.g << 9) | (m.b << 18) | (uint(e) << 27);
}
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void raise(uint3 at : SV_DispatchThreadID) {
    float2 size = float2(width, height);
    uint lw, lh;
    light.GetDimensions(lw, lh);
    if (at.x >= lw || at.y >= lh) return;
    // The light's texel and the depth's (their sizes may differ).
    int2 pl = int2(at.xy);
    int2 p = int2((float2(at.xy) + 0.5) * size / float2(lw, lh));
    float3 c = seen(p, size);
    float3 l = seen(p + int2(-1, 0), size), r = seen(p + int2(1, 0), size);
    float3 u = seen(p + int2(0, -1), size), d = seen(p + int2(0, 1), size);
    float3 dx = abs(l.z - c.z) < abs(r.z - c.z) ? c - l : r - c;
    float3 dy = abs(u.z - c.z) < abs(d.z - c.z) ? c - u : d - c;
    float3 n = normalize(cross(dy, dx) + float3(0, 0, -1e-9));
    if (dot(n, c) > 0.0) n = -n;
    // How open it is: the creases' shade.
    float open = 1.0;
    float px = min(radius * size.y / (2.0 * tan_y * c.z), 128.0);
    float noise = frac(52.9829189 * frac(dot(float2(p), float2(0.06711056, 0.00583715))));
    if (strength > 0.0 && px >= 1.5 && c.z < 400.0) {
        float sum = 0.0;
        const int N = 12;
        for (int i = 0; i < N; i++) {
            float a = i * 2.399963 + noise * 6.2831853;
            float2 o = float2(cos(a), sin(a)) * (sqrt((i + 0.5) / N) * px);
            float3 v = seen(p + int2(round(o)), size) - c;
            float vv = dot(v, v);
            float over = dot(v, n) - 0.004 * c.z - 0.005;
            sum += max(over, 0.0) / sqrt(vv + 1e-6) * saturate(1.0 - vv / (radius * radius));
        }
        open = saturate(1.0 - strength * 2.0 * sum / N);
    }
    // Between the four points around, those at its own depth first; which four is dithered.
    float2 g = (float2(p) + 0.5) / size * float2(PX, PY) - 0.5 + (noise - 0.5) * 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float4 sr = 0, sg = 0, sb = 0;
    float sum = 0;
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        float z = seen(int2((float2(q) + 0.5) * size / float2(PX, PY)), size).z;
        float2 b = float2(k & 1 ? f.x : 1 - f.x, k >> 1 ? f.y : 1 - f.y);
        float w = (b.x * b.y + 1e-3) / (0.02 + abs(z - c.z) / c.z);
        uint at0 = (q.y * PX + q.x) * 3;
        sr += w * points[at0];
        sg += w * points[at0 + 1];
        sb += w * points[at0 + 2];
        sum += w;
    }
    float3 all = float3(sr.w, sg.w, sb.w) / sum;
    float3 found = all + 1.2 * float3(dot(sr.xyz, n), dot(sg.xyz, n), dot(sb.xyz, n)) / sum;
    found = clamp(found, 0.2 * all, 2.5 * all);
    found = lerp(found, cells[CELLS].rgb, MEAN_SHARE) * level * open;
    found = any(isnan(found)) || any(isinf(found)) ? 0.0 : max(found, 0.0);
    float3 was = unpack(light[pl]);
    // (LARP_AMBIENT_CHROMA_SCRUB) The acid green, cyan and magenta of probes that hold no light.
    if (scrub != 0) {
        if (was.g < 0.5 * min(was.r, was.b) && max(was.r, was.b) > 0.02) was = 0.0;
        if (was.b > 2.5 * was.g && was.b > was.r && was.b > 0.02) was = 0.0;
        if (was.g > 2.5 * max(was.r, was.b) && was.g > 0.02) was = 0.0;
        if (was.r < 0.35 * min(was.g, was.b) && max(was.g, was.b) > 0.02) was = 0.0;
    }
    // The band: no more than `most` times the estimate (brightness), no less than `least_now`.
    float top = max(dot(found, LUMA) * most, 1e-6);
    float has = dot(was, LUMA);
    was *= min(1.0, top / max(has, 1e-6));
    light[pl] = pack(max(was, found * least_now));
}
#endif
"#;

/// Cells (2 * 64 * 36 + 1 float4) and points (160 * 90 * 3 float4).
const CELL_BYTES: u64 = (2 * 64 * 36 + 1) * 16;
const POINT_BYTES: u64 = 160 * 90 * 48;
/// Descriptor heaps in turn, two views each.
const HEAPS: usize = 32;

struct Pass {
    root: ID3D12RootSignature,
    keep: ID3D12PipelineState,
    mean: ID3D12PipelineState,
    place: ID3D12PipelineState,
    gather: ID3D12PipelineState,
    raise: ID3D12PipelineState,
    cells: ID3D12Resource,
    points: ID3D12Resource,
    heaps: Vec<ID3D12DescriptorHeap>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn make() -> Option<Pass> {
    let host = crate::host::host()?;
    let device = &host.device;
    let mut root: Option<ID3D12RootSignature> = None;
    let mut pipeline = |part: &str, entry| -> windows::core::Result<ID3D12PipelineState> {
        let code = crate::host::compile(&format!("#define {part}\n{SOURCE}"), entry, s!("cs_5_1"))?;
        // SAFETY: the root signature is inside the shader; plain creations.
        unsafe {
            if root.is_none() {
                root = Some(device.CreateRootSignature(0, &code)?);
            }
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            device.CreateComputePipelineState(&desc)
        }
    };
    let made = (|| -> windows::core::Result<_> {
        Ok((
            pipeline("KEEP", s!("keep"))?,
            pipeline("KEEP", s!("mean"))?,
            pipeline("PLACE", s!("place"))?,
            pipeline("GATHER", s!("gather"))?,
            pipeline("RAISE", s!("raise"))?,
        ))
    })();
    let (keep, mean, place, gather, raise) = match made {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(error = %e, "ambient band: its passes did not compile; off");
            return None;
        }
    };
    let cells = host.uav_buffer(crate::hostmem::Pool::Sharpen, CELL_BYTES)?;
    let points = host.uav_buffer(crate::hostmem::Pool::Sharpen, POINT_BYTES)?;
    let mut heaps = Vec::with_capacity(HEAPS);
    for _ in 0..HEAPS {
        // SAFETY: plain creation.
        let heap = unsafe {
            device.CreateDescriptorHeap::<ID3D12DescriptorHeap>(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 2,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
        };
        heaps.push(heap.ok()?);
    }
    tracing::info!("ambient band: passes made");
    Some(Pass { root: root?, keep, mean, place, gather, raise, cells, points, heaps })
}

/// The passes once made; the first ask makes them on a thread of their own (as `crate::rrspec`).
fn pass() -> Option<&'static Pass> {
    static MADE: OnceLock<Option<Pass>> = OnceLock::new();
    static STARTED: AtomicBool = AtomicBool::new(false);
    if let Some(made) = MADE.get() {
        return made.as_ref();
    }
    if !STARTED.swap(true, Relaxed) {
        let spawned = std::thread::Builder::new().name("larp-ambient-compile".into()).spawn(|| {
            let _ = MADE.set(make());
        });
        if spawned.is_err() {
            let _ = MADE.set(None);
        }
    }
    None
}

static NEXT_HEAP: AtomicUsize = AtomicUsize::new(0);
/// Whether a frame's radiance has been kept: the estimate has something to begin with.
static KEPT: AtomicBool = AtomicBool::new(false);

/// A UAV barrier on every resource: the title's writes before our passes, ours before the next.
fn uav_barrier(list: &ID3D12GraphicsCommandList) {
    let barrier = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
    // SAFETY: an open list; the barrier names no resource.
    unsafe { list.ResourceBarrier(&[barrier]) };
}

/// Whether anything of this module runs (the band or its log): with neither, the dispatch path
/// is as before.
pub(crate) fn active() -> bool {
    on() || log_on()
}

/// The typed formats the band views each image with; `None`: not an image it can use.
fn light_format(f: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    matches!(f, DXGI_FORMAT_R32_UINT | DXGI_FORMAT_R32_TYPELESS).then_some(DXGI_FORMAT_R32_UINT)
}

fn depth_format(f: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    match f {
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_R32_FLOAT | DXGI_FORMAT_D32_FLOAT => Some(DXGI_FORMAT_R32_FLOAT),
        DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_D32_FLOAT_S8X24_UINT => Some(DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS),
        DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_D24_UNORM_S8_UINT => Some(DXGI_FORMAT_R24_UNORM_X8_TYPELESS),
        DXGI_FORMAT_R16_TYPELESS | DXGI_FORMAT_D16_UNORM => Some(DXGI_FORMAT_R16_UNORM),
        _ => None,
    }
}

fn radiance_format(f: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    match f {
        DXGI_FORMAT_R11G11B10_FLOAT => Some(DXGI_FORMAT_R11G11B10_FLOAT),
        DXGI_FORMAT_R16G16B16A16_TYPELESS | DXGI_FORMAT_R16G16B16A16_FLOAT => Some(DXGI_FORMAT_R16G16B16A16_FLOAT),
        DXGI_FORMAT_R32G32B32A32_TYPELESS | DXGI_FORMAT_R32G32B32A32_FLOAT => Some(DXGI_FORMAT_R32G32B32A32_FLOAT),
        _ => None,
    }
}

/// A view a table names, as the log says it: `slot/entry` and, for a texture, `uav` or `srv`,
/// its format and size.
fn describe(v: &crate::descriptor::TableView) -> String {
    let Some((r, uav)) = crate::descriptor::texture_of(&v.view) else {
        return format!("{}/{} (not a texture)", v.slot, v.entry);
    };
    match crate::resource::host_resource(r as This) {
        // SAFETY: a live texture.
        Some(t) => {
            let d = unsafe { t.GetDesc() };
            format!("{}/{} {} fmt {} {}x{}", v.slot, v.entry, if uav { "uav" } else { "srv" }, d.Format.0, d.Width, d.Height)
        }
        None => format!("{}/{} {} (no host texture)", v.slot, v.entry, if uav { "uav" } else { "srv" }),
    }
}

/// Lines said so far, per role (the first [`LOG_LINES`] dispatches).
static LOGGED: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
const LOG_LINES: u32 = 3;

fn say_once(what: &'static str, detail: String) {
    static SAID: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.contains(&what) {
        said.push(what);
        tracing::warn!("ambient band: {what} ({detail}); the band leaves this dispatch as the title wrote it (said once)");
    }
}

/// The title texture at `at` among `views`, under unordered access or not as `uav` asks.
fn at(views: &[crate::descriptor::TableView], at: (u8, u32), uav: bool) -> Option<usize> {
    views
        .iter()
        .filter(|v| v.slot == at.0 && v.entry == at.1)
        .find_map(|v| crate::descriptor::texture_of(&v.view).filter(|&(_, u)| u == uav).map(|(r, _)| r))
}

/// Right after a dispatch of the title's program `p` on `list`, with the views its tables name
/// (`views`): the band's passes for its role. True if anything was recorded: the list's heaps,
/// root signature and pipeline are then ours (the caller sets the title's again).
pub(crate) fn after_dispatch(
    list: &crate::host::HostList,
    p: &crate::pipeline::host::HostPipeline,
    views: impl FnOnce() -> Vec<crate::descriptor::TableView>,
) -> bool {
    let Some((role, hash)) = p.stages.iter().find_map(|s| s.shader.ambient.map(|r| (r, s.shader.hash.as_str()))) else {
        return false;
    };
    let views = views();
    let k = usize::from(role == Role::Radiance);
    if log_on() && LOGGED[k].fetch_add(1, Relaxed) < LOG_LINES {
        let named: Vec<String> = views.iter().map(describe).collect();
        let pl = places();
        tracing::info!(
            ?role,
            hash,
            places = format_args!("light={}/{} depth={}/{} radiance={}/{}", pl.light.0, pl.light.1, pl.depth.0, pl.depth.1, pl.radiance.0, pl.radiance.1),
            "ambient band log: the program's views: {}",
            named.join("; ")
        );
    }
    let Some(band) = band() else { return false };
    let Some(pass) = pass() else { return false };
    let places = places();
    let host = match crate::host::host() {
        Some(h) => h,
        None => return false,
    };
    let device = &host.device;
    // The image the program wrote, its view format; and (the resolve) the depth.
    let (image_at, image_format) = match role {
        Role::Resolve => (places.light, light_format as fn(DXGI_FORMAT) -> Option<DXGI_FORMAT>),
        Role::Radiance => (places.radiance, radiance_format as fn(DXGI_FORMAT) -> Option<DXGI_FORMAT>),
    };
    let Some(image) = at(&views, image_at, true) else {
        say_once(
            if role == Role::Resolve { "the resolve has no light image (uav) at its place" } else { "the radiance program has no radiance image (uav) at its place" },
            format!("place {}/{}; LARP_AMBIENT_BAND_LOG=1 lists its views", image_at.0, image_at.1),
        );
        return false;
    };
    let depth = if role == Role::Resolve {
        let Some(d) = at(&views, places.depth, false) else {
            say_once("the resolve has no depth (srv) at its place", format!("place {}/{}", places.depth.0, places.depth.1));
            return false;
        };
        Some(d)
    } else {
        None
    };
    if role == Role::Resolve && !KEPT.load(Relaxed) {
        return false;
    }
    let Some(image_host) = crate::dlss::output_resource(list, image as This) else { return false };
    // SAFETY: a live texture.
    let id = unsafe { image_host.GetDesc() };
    let Some(image_view_format) = image_format(id.Format).filter(|_| id.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D) else {
        say_once("the image at its place is not of a format the band reads", format!("format {}", id.Format.0));
        return false;
    };
    let depth_host = match depth {
        Some(d) => {
            let Some(t) = crate::dlss::input_resource(list, d as This) else { return false };
            // SAFETY: a live texture.
            let dd = unsafe { t.GetDesc() };
            let Some(f) = depth_format(dd.Format).filter(|_| dd.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D) else {
                say_once("the depth at its place is not of a format the band reads", format!("format {}", dd.Format.0));
                return false;
            };
            Some((t, f, [dd.Width as u32, dd.Height]))
        }
        None => None,
    };
    let heap = pass.heaps[NEXT_HEAP.fetch_add(1, Relaxed) % HEAPS].clone();
    let mut words = [0u32; 14];
    let size = depth_host.as_ref().map_or([0, 0], |d| d.2);
    for (to, v) in words.iter_mut().zip([share(), 0.0, 1.0, 0.6, 0.1, 0.45]) {
        *to = v.to_bits();
    }
    words[6] = size[0];
    words[7] = size[1];
    words[8] = 0.04f32.to_bits();
    words[9] = band.most.to_bits();
    words[13] = band.least.to_bits();
    words[12] = u32::from(scrub());
    static SAID: AtomicU32 = AtomicU32::new(0);
    if SAID.fetch_add(1, Relaxed) < 4 {
        tracing::info!(?role, hash, image = format_args!("{}x{}", id.Width, id.Height), depth = format_args!("{}x{}", size[0], size[1]), "ambient band: runs after the program");
    }
    let l = &list.list;
    // SAFETY: an open list; views of live textures in a heap taken in turn (no frame in flight
    // reads it again before it comes round); the program has just used the image as unordered
    // access and the depth as a shader resource (`crate::list::uses` says so for this list); our
    // buffers live as long as the process.
    unsafe {
        let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
        let cpu = heap.GetCPUDescriptorHandleForHeapStart();
        let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: depth_host.as_ref().map_or(DXGI_FORMAT_R32_FLOAT, |d| d.1),
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
        };
        device.CreateShaderResourceView(depth_host.as_ref().map(|d| d.0), Some(&srv), cpu);
        let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: image_view_format,
            ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
        };
        device.CreateUnorderedAccessView(Some(image_host), None::<&ID3D12Resource>, Some(&uav), D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + step });
        let gpu = heap.GetGPUDescriptorHandleForHeapStart();
        uav_barrier(l);
        l.SetDescriptorHeaps(&[Some(heap.clone())]);
        l.SetComputeRootSignature(&pass.root);
        l.SetComputeRoot32BitConstants(0, 14, words.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, gpu);
        l.SetComputeRootDescriptorTable(2, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: gpu.ptr + step as u64 });
        l.SetComputeRootUnorderedAccessView(3, pass.cells.GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(4, pass.points.GetGPUVirtualAddress());
        let run = |pso: &ID3D12PipelineState, x, y| {
            l.SetPipelineState(pso);
            l.Dispatch(x, y, 1);
            uav_barrier(l);
        };
        match role {
            Role::Radiance => {
                run(&pass.keep, 8, 9);
                run(&pass.mean, 1, 1);
                KEPT.store(true, Relaxed);
            }
            Role::Resolve => {
                run(&pass.place, 8, 9);
                run(&pass.gather, 20, 45);
                run(&pass.raise, (id.Width as u32).div_ceil(8), id.Height.div_ceil(8));
            }
        }
    }
    list.keep(&heap);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_by_name() {
        assert_eq!(role(b"..CS_ScreenProbes_TemporalResolve_a911b49c_Wrapped.."), Some(Role::Resolve));
        assert_eq!(role(b"..CS_CacheScreenSpaceRadiance_eed2fc35.."), Some(Role::Radiance));
        assert_eq!(role(b"CS_TemporalResolve"), None);
    }

    #[test]
    fn band_settings() {
        assert_eq!(parse_band("1"), Some(Band { least: 0.7, most: 1.5 }));
        assert_eq!(parse_band("0.7,1.5"), Some(Band { least: 0.7, most: 1.5 }));
        assert_eq!(parse_band("2,1"), Some(Band { least: 2.0, most: 2.0 }));
        assert_eq!(parse_band("0.7"), Some(Band { least: 0.7, most: 4.0 }));
        assert_eq!(parse_band(""), None);
        assert_eq!(parse_band("x,1"), None);
        assert_eq!(parse_band("-1,1"), None);
    }

    #[test]
    fn places_default_to_dilihs_and_take_overrides() {
        assert_eq!(parse_places(None), DEFAULT_PLACES);
        let p = parse_places(Some("light=2/7, depth = 0/3,bogus,radiance=1/x"));
        assert_eq!(p.light, (2, 7));
        assert_eq!(p.depth, (0, 3));
        assert_eq!(p.radiance, DEFAULT_PLACES.radiance);
    }

    #[test]
    fn formats() {
        assert_eq!(light_format(DXGI_FORMAT_R32_TYPELESS), Some(DXGI_FORMAT_R32_UINT));
        assert_eq!(light_format(DXGI_FORMAT_R11G11B10_FLOAT), None);
        assert_eq!(depth_format(DXGI_FORMAT_R32_TYPELESS), Some(DXGI_FORMAT_R32_FLOAT));
        assert_eq!(radiance_format(DXGI_FORMAT_R16G16B16A16_TYPELESS), Some(DXGI_FORMAT_R16G16B16A16_FLOAT));
    }

    /// The passes compile with the system's compiler.
    #[test]
    fn the_passes_compile() {
        for (part, entry) in [("KEEP", s!("keep")), ("KEEP", s!("mean")), ("PLACE", s!("place")), ("GATHER", s!("gather")), ("RAISE", s!("raise"))] {
            crate::host::compile(&format!("#define {part}\n{SOURCE}"), entry, s!("cs_5_1")).expect(part);
        }
    }
}
