// The hairs of `hairs.rs`, line for line, on the graphics card. The pulls come sorted into sittings (`sittings`): within
// one no two can touch. For each sitting `dip` lets every pull pick up the wet colour under it, then `lay` lays them.
struct Pull {
    at: vec2f, d: vec2f,
    l: f32, w: f32, load: f32, opacity: f32,
    dry: f32, wander: f32, turn: f32, lean: f32,
    rounding: f32, fray: f32, seed: f32, spread: f32,
    lean2: f32, bend: f32, taper: f32, contrast: f32,
    tint: vec3f, chance: u32,
    pigment: vec3f, value: f32,
    amount: f32, soft: f32, tip: f32, wet: f32,
    nl: u32, nt: u32, nx: u32, ny: u32,
    way: u32, hairs: u32, carried: u32, pad: u32,
}
struct Hair { a: vec4f, relief: vec4f }
struct Job { first: u32, width: u32, height: u32, pad: u32, ground: vec4f }
@group(0) @binding(0) var<storage, read> pulls: array<Pull>;
@group(0) @binding(1) var<storage, read> work: array<vec2u>;
@group(0) @binding(2) var<storage, read> tooth: array<f32>;
@group(0) @binding(3) var<storage, read_write> canvas: array<vec4f>; // colour 0 to 255, thickness
@group(0) @binding(4) var<storage, read_write> way: array<vec4f>;
@group(0) @binding(5) var<storage, read_write> hairs: array<Hair>;
@group(0) @binding(6) var<storage, read_write> carried: array<vec4f>;
@group(0) @binding(7) var<storage, read_write> picture: array<u32>;
@group(0) @binding(8) var<uniform> job: Job;

fn hash(v: u32) -> u32 {
    var x = v;
    x ^= x >> 16u; x *= 0x7feb352du; x ^= x >> 15u; x *= 0x846ca68bu;
    return x ^ (x >> 16u);
}
fn ease(v: f32) -> f32 { let s = saturate(v); return s * s * (3.0 - 2.0 * s); }
fn corner(i: u32) -> f32 { return f32(hash(i) >> 8u) / 8388608.0 - 1.0; }
fn noise(x: f32, y: f32) -> f32 {
    let a = floor(x); let b = floor(y);
    let u = ease(x - a); let v = ease(y - b);
    let i = u32(i32(a)) * 372811u + u32(i32(b)) * 836237u;
    return mix(mix(corner(i), corner(i + 372811u), u), mix(corner(i + 836237u), corner(i + 1209048u), u), v);
}
fn spine(s: Pull, u: f32) -> f32 {
    return s.bend * u * u + s.wander * (u * u * u - u) + 0.017 * s.w * noise(u * 3.1, s.seed);
}
fn breadth(s: Pull, u: f32) -> f32 {
    let half = select(-0.51, 0.51, s.taper > 0.0);
    let point = 1.0 - abs(s.taper) * ease(0.49 + half * u);
    return max((1.0 - s.spread * u * u + s.turn * u + 0.046 * noise(u * 3.0, s.seed + 31.0)) * point, 0.06);
}

@compute @workgroup_size(8, 8)
fn prime(@builtin(global_invocation_id) g: vec3u) {
    if g.x < job.width && g.y < job.height { canvas[g.y * job.width + g.x] = job.ground; }
}

// The path (the top bit of the item clear) and the hairs of each pull, 64 entries at a time. They never look at the canvas.
@compute @workgroup_size(64)
fn load(@builtin(workgroup_id) g: vec3u, @builtin(local_invocation_index) k: u32) {
    let item = work[job.first + g.x];
    let s = pulls[item.x & 0x7fffffffu];
    let j = item.y + k;
    if (item.x >> 31u) == 0u {
        if j > s.nl { return; }
        let u = 2.4 * f32(j) / f32(s.nl) - 1.2;
        way[s.way + j] = vec4f(spine(s, u), 2.0 / (s.w * breadth(s, u)), 0.86 - 0.13 * u + 0.12 * noise(u * 1.8, s.seed + 82.0), 0.0);
        return;
    }
    if j > s.nt { return; }
    let v = 2.36 * f32(j) / f32(s.nt) - 1.18;
    let lump = noise(v * 6.7, s.seed);
    let fine = noise(v * s.w * 0.25, s.seed + 2.0);
    let own = 2.0 * (f32(hash(s.chance + j + 1u) >> 8u) / 16777216.0) - 1.0;
    let split = lump * 0.36 + fine * 0.33 + own * 0.31;
    let a = s.rounding * (1.0 - sqrt(max(1.0 - v * v, 0.0)));
    let ends = s.fray * (0.33 + 0.67 * s.dry);
    hairs[s.hairs + j] = Hair(vec4f(
        1.0 + split * (0.58 + s.dry) + lump * 0.1,
        -1.0 + v * s.lean + (a + ends * (noise(v * 9.0, s.seed + 11.0) + split)) * s.w / s.l,
        1.0 + v * s.lean + (s.lean2 * v - a + ends * (noise(v * 8.0, s.seed + 14.0) + split)) * s.w / s.l,
        (lump * 0.58 + fine * 0.46 + own * 0.22) * s.contrast,
    ), vec4f(0.55 * own + 0.35 * fine + 0.18 * lump));
}

// Before any paint goes down, the hairs run along the pull and carry the wet colour they meet.
@compute @workgroup_size(37)
fn dip(@builtin(workgroup_id) g: vec3u, @builtin(local_invocation_index) j: u32) {
    let s = pulls[work[job.first + g.x].x];
    if j > s.ny { return; }
    let v = 2.2 * f32(j) / f32(s.ny) - 1.1;
    let n = vec2f(-s.d.y, s.d.x);
    let most = vec2i(i32(job.width) - 1, i32(job.height) - 1);
    var picked = s.pigment;
    for (var h = 0u; h <= s.nx; h++) {
        let u = 2.3 * f32(h) / f32(s.nx) - 1.15;
        let off = spine(s, u) + 0.5 * s.w * breadth(s, u) * v;
        let p = clamp(vec2i(s.at + s.d * (u * s.l * 0.5) + n * off + 0.5), vec2i(0), most);
        let below = canvas[u32(p.y) * job.width + u32(p.x)];
        picked = mix(picked, below.xyz, saturate(0.24 + 0.2 * below.w));
        let own = s.pigment + s.tint * (v + 0.2 * u);
        carried[s.carried + h * (s.ny + 1u) + j] = vec4f(mix(own, picked, s.wet * saturate(0.78 + 0.33 * u + 0.28 * v * v)), 0.0);
    }
}

@compute @workgroup_size(16, 16)
fn lay(@builtin(workgroup_id) g: vec3u, @builtin(local_invocation_id) k: vec3u) {
    let item = work[job.first + g.x];
    let s = &pulls[item.x];
    let p = vec2u(item.y & 0xffffu, item.y >> 16u) * 16u + k.xy;
    if p.x >= job.width || p.y >= job.height { return; }
    let by = vec2f(p) - (*s).at;
    let d = (*s).d;
    let l = (*s).l;
    let nl = f32((*s).nl);
    let z = dot(d, by) / l * (nl / 1.2) + 0.5 * nl;
    if !(z >= 0.0 && z < nl) { return; }
    let b = u32(z);
    let t = mix(way[(*s).way + b], way[(*s).way + b + 1u], z - f32(b));
    let v = (d.x * by.y - d.y * by.x - t.x) * t.y;
    if !(abs(v) < 1.16) { return; }
    let u = 2.4 * z / nl - 1.2;
    let q = (v + 1.18) * (f32((*s).nt) / 2.36);
    let e = u32(q);
    let ef = q - f32(e);
    let h = mix(hairs[(*s).hairs + e].a, hairs[(*s).hairs + e + 1u].a, ef);
    let edge = (1.0 - abs(v) + 0.17 * (h.x - 1.0)) / t.y;
    let tail = min(u - h.y, h.z - u) * 0.5 * l;
    let cover = saturate(0.5 + edge * (*s).soft) * saturate(0.5 + tail * (*s).tip);
    if cover <= 0.0 { return; }
    let i = p.y * job.width + p.x;
    let grain = tooth[i];
    let dry = (*s).dry;
    let flow = h.x * t.z + grain * (0.1 + 0.29 * dry);
    let alpha = saturate((*s).load * (0.32 + flow * 0.84) - dry * max(0.85 - flow, 0.0)) * cover * (*s).opacity;
    if alpha <= 0.001 { return; }
    let nx = f32((*s).nx);
    let ny = f32((*s).ny);
    let hx = clamp((u + 1.15) * (nx / 2.3), 0.0, nx - 0.001);
    let hy = clamp((v + 1.10) * (ny / 2.2), 0.0, ny - 0.001);
    let c0 = (*s).carried + u32(hx) * ((*s).ny + 1u) + u32(hy);
    let c1 = c0 + (*s).ny + 1u;
    let paint = mix(mix(carried[c0].xyz, carried[c0 + 1u].xyz, fract(hy)), mix(carried[c1].xyz, carried[c1 + 1u].xyz, fract(hy)), fract(hx));
    let relief = mix(hairs[(*s).hairs + e].relief.x, hairs[(*s).hairs + e + 1u].relief.x, ef);
    let streak = (h.w + 0.17 * grain) * (0.041 * (*s).value + 2.3);
    let old = canvas[i];
    let rim = saturate(1.0 - abs(min(edge, tail) - 1.15) / 1.65);
    let laid = (*s).amount * alpha * (0.66 + 0.35 * relief + 0.1 * grain + 0.4 * rim);
    canvas[i] = vec4f(mix(old.xyz, paint + streak, alpha), old.w * (1.0 - 0.48 * alpha) + laid);
}

fn lit(i: u32, last: u32) -> vec3u {
    if i > last { return vec3u(0u); }
    let rise = canvas[min(i + job.width + 1u, last)].w - canvas[i - min(i, job.width + 1u)].w;
    let light = rise * 14.0 + max(rise - 0.32, 0.0) * 12.0;
    return vec3u(clamp(canvas[i].xyz + light + 0.5, vec3f(0.0), vec3f(255.0)));
}
// The raking light (`lit_raking`), four pixels to three words: the bytes of an RGB picture.
@compute @workgroup_size(64)
fn light(@builtin(workgroup_id) g: vec3u, @builtin(local_invocation_index) k: u32) {
    let last = job.width * job.height - 1u;
    let at = (job.first + g.x) * 64u + k;
    if at * 4u > last { return; }
    let a = lit(at * 4u, last); let b = lit(at * 4u + 1u, last); let c = lit(at * 4u + 2u, last); let d = lit(at * 4u + 3u, last);
    picture[at * 3u] = a.x | (a.y << 8u) | (a.z << 16u) | (b.x << 24u);
    picture[at * 3u + 1u] = b.y | (b.z << 8u) | (c.x << 16u) | (c.y << 24u);
    picture[at * 3u + 2u] = c.z | (d.x << 8u) | (d.y << 16u) | (d.z << 24u);
}
