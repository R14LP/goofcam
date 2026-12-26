// All passes work on display-referred (gamma) colour, like the camera delivers it.
cbuffer Params : register(b0) { float4 p[40]; };
Texture2D t0 : register(t0);
Texture2D t1 : register(t1);
Texture2D t2 : register(t2);
SamplerState linearClamp : register(s0);
SamplerState linearBorder : register(s1);

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

struct Full { float4 pos : SV_Position; float2 uv : TEXCOORD0; };
struct MeshIn { float2 pos : POSITION; float2 uv : TEXCOORD0; };

Full vs_full(uint id : SV_VertexID) {
    Full o;
    o.uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(o.uv * float2(2, -2) + float2(-1, 1), 0, 1);
    return o;
}

// Mesh positions arrive in 0..1 frame coordinates.
Full vs_mesh(MeshIn v) {
    Full o;
    o.pos = float4(v.pos * float2(2, -2) + float2(-1, 1), 0, 1);
    o.uv = v.uv;
    return o;
}

// p0,p1: affine rows output uv -> source uv
float4 ps_crop(Full i) : SV_Target {
    float2 uv = float2(dot(p[0].xyz, float3(i.uv, 1)), dot(p[1].xyz, float3(i.uv, 1)));
    return float4(t0.Sample(linearBorder, uv).rgb, 1);
}

// Like ps_crop, but averages 4x4 points per pixel so strong shrinking stays clean. p2: 1/output size
float4 ps_shrink(Full i) : SV_Target {
    float3 sum = 0;
    [unroll] for (int y = 0; y < 4; y++) [unroll] for (int x = 0; x < 4; x++) {
        float3 q = float3(i.uv + (float2(x, y) - 1.5) * 0.25 * p[2].xy, 1);
        sum += t0.SampleLevel(linearBorder, float2(dot(p[0].xyz, q), dot(p[1].xyz, q)), 0).rgb;
    }
    return float4(sum / 16, 1);
}

float4 ps_copy(Full i) : SV_Target { return float4(t0.Sample(linearClamp, i.uv).rgb, 1); }

// BT.709 limited range NV12, as two passes.
float ps_nv12_y(Full i) : SV_Target {
    return (16.0 + 219.0 * dot(t0.Sample(linearClamp, i.uv).rgb, LUMA)) / 255.0;
}
float2 ps_nv12_uv(Full i) : SV_Target {
    float3 c = t0.Sample(linearClamp, i.uv).rgb;
    float y = dot(c, LUMA);
    return (128.0 + 224.0 * float2((c.b - y) / 1.8556, (c.r - y) / 1.5748)) / 255.0;
}

// p0: texture tint rgb, opacity. Output is premultiplied for the "normal" and "add" blend modes.
float4 ps_texture(Full i) : SV_Target {
    float4 c = t0.Sample(linearClamp, i.uv);
    c.rgb *= p[0].rgb;
    float a = c.a * p[0].a;
    return float4(c.rgb * a, a);
}
// Interpolate two views in premultiplied space before compositing, even across atlas rows.
float4 ps_views(Full i) : SV_Target {
    float4 a = t0.Sample(linearClamp, i.uv);
    float4 b = t0.Sample(linearClamp, i.uv + p[0].xy);
    float4 c = lerp(float4(a.rgb*a.a, a.a), float4(b.rgb*b.a, b.a), p[0].z) * p[0].w;
    if (p[1].x > 0) return float4(1 - c.a + c.rgb, 1);
    return c;
}
// For multiply blending: white where transparent.
float4 ps_multiply(Full i) : SV_Target {
    float4 c = t0.Sample(linearClamp, i.uv);
    return float4(lerp(float3(1, 1, 1), c.rgb * p[0].rgb, c.a * p[0].a), 1);
}
float ps_mask(Full i) : SV_Target { return t0.Sample(linearClamp, i.uv).a; }

// p0: saturation, contrast, brightness, vignette   p1: tint rgb, tint amount
// p2: shadows rgb, amount   p3: highlights rgb, amount   p4: grain, time, posterize levels, hue shift
float4 ps_color(Full i) : SV_Target {
    float3 c = t0.Sample(linearClamp, i.uv).rgb;
    if (p[4].w != 0) {
        float s, k; sincos(p[4].w, s, k);
        const float3 axis = 0.57735;
        c = c * k + cross(axis, c) * s + axis * dot(axis, c) * (1 - k);
    }
    float y = dot(c, LUMA);
    c = lerp(y.xxx, c, p[0].x);
    c = (c - 0.5) * p[0].y + 0.5 + p[0].z;
    c = lerp(c, y * p[1].rgb, p[1].a);
    c = lerp(c, c + p[2].rgb * (1 - y) * (1 - y), p[2].a);
    c = lerp(c, c + p[3].rgb * y * y, p[3].a);
    if (p[4].z > 1) c = floor(saturate(c) * p[4].z + 0.5) / p[4].z;
    float2 d = i.uv - 0.5;
    c *= 1 - p[0].w * smoothstep(0.15, 0.75, dot(d, d) * 2);
    float n = frac(sin(dot(i.pos.xy + p[4].y * 60, float2(12.9898, 78.233))) * 43758.5453) - 0.5;
    return float4(saturate(c + n * p[4].x), 1);
}

// p0: aspect, count   then per point: (cx, cy, radius, bulge) (shift x, shift y, 0, 0); units are frame heights
float4 ps_warp(Full i) : SV_Target {
    float2 aspect = float2(p[0].x, 1);
    float2 q = i.uv * aspect, src = q;
    for (int k = 0; k < (int)p[0].y; k++) {
        float4 a = p[1 + k * 2], b = p[2 + k * 2];
        float2 d = q - a.xy;
        float r2 = dot(d, d) / (a.z * a.z);
        if (r2 < 1) {
            float w = (1 - r2) * (1 - r2);
            src -= d * a.w * w + b.xy * w;
        }
    }
    return float4(t0.Sample(linearClamp, src / aspect).rgb, 1);
}

// Edge-keeping smoothing inside the skin mask. p0: step uv, amount, brighten
float4 ps_retouch(Full i) : SV_Target {
    float3 c = t0.Sample(linearClamp, i.uv).rgb;
    float m = t1.Sample(linearClamp, i.uv).r;
    if (m < 0.01) return float4(c, 1);
    float3 sum = c; float total = 1;
    [loop] for (int k = 0; k < 24; k++) {
        float a = k * 2.39996, r = sqrt((k + 0.5) / 24.0);
        float s, co; sincos(a, s, co);
        float3 n = t0.SampleLevel(linearClamp, i.uv + float2(co, s) * r * p[0].xy, 0).rgb;
        float3 d = n - c;
        float w = exp(-dot(d, d) * 90.0);
        sum += n * w; total += w;
    }
    float3 smooth = sum / total;
    // Keep a little texture so skin does not look like plastic.
    float3 o = lerp(c, smooth + (c - smooth) * 0.25, p[0].z);
    o += p[0].w * o * (1 - o);
    return float4(lerp(c, o, m), 1);
}

// Recolours the iris. uv carries frame position. p0: aspect, opacity  p1: colour
// p2, p3: iris centre xy, radius (frame heights) for each eye
float4 ps_iris(Full i) : SV_Target {
    float2 q = i.uv * float2(p[0].x, 1);
    float a = 0, detail = 0;
    for (int k = 0; k < 2; k++) {
        float2 d = (q - p[2 + k].xy) / max(p[2 + k].z, 1e-5);
        float r = length(d);
        // Warm inner ring, radial fibres and a deeper limbal rim.
        if (r < 1.02 && r > 0.30) {
            float angle = atan2(d.y, d.x);
            detail = .10 * sin(43*angle + 3*r) * sin(19*angle) + .18 * (1-r) - .32 * smoothstep(.74, 1, r);
        }
        a = max(a, smoothstep(1.02, 0.86, r) * smoothstep(0.30, 0.46, r));
    }
    float3 c = t0.Sample(linearClamp, i.uv).rgb;
    float y = dot(c, LUMA);
    // Bright reflections stay white, the dark ring stays dark.
    float3 dyed = p[1].rgb * (0.25 + 1.5 * y + detail);
    a *= p[0].y * (1 - smoothstep(0.55, 0.8, y));
    return float4(dyed * a, a);
}

// Separable blur that ignores the person, so the background never glows around them.
// p0: step uv. t1: person mask
float4 ps_blur(Full i) : SV_Target {
    float4 sum = 0;
    for (int k = -6; k <= 6; k++) {
        float2 uv = i.uv + p[0].xy * k;
        float w = exp(-k * k / 18.0) * (1.02 - t1.Sample(linearClamp, uv).r);
        sum += float4(t0.Sample(linearClamp, uv).rgb, 1) * w;
    }
    return float4(sum.rgb / sum.w, 1);
}

// The mask is much coarser than the picture. Averaging only neighbours of similar
// colour pulls its edge onto the real outline of hair and shoulders.
float refined_mask(float2 uv, float3 c) {
    float sum = 0, total = 1e-4;
    [unroll] for (int y = -2; y <= 2; y++) [unroll] for (int x = -2; x <= 2; x++) {
        float2 q = uv + float2(x, y) * float2(1.0 / 256, 1.0 / 144) * 0.9;
        float3 d = t0.SampleLevel(linearClamp, q, 0).rgb - c;
        float w = exp(-dot(d, d) * 60.0 - (x * x + y * y) * 0.12);
        sum += t1.SampleLevel(linearClamp, q, 0).r * w; total += w;
    }
    return sum / total;
}

// t0: frame, t1: person mask, t2: replacement. p0: use solid colour, _, _, _  p1: colour
float4 ps_background(Full i) : SV_Target {
    float3 c = t0.Sample(linearClamp, i.uv).rgb;
    float m = smoothstep(0.35, 0.7, refined_mask(i.uv, c));
    float3 back = p[0].x > 0 ? p[1].rgb : t2.Sample(linearClamp, float2(dot(p[2].xy, float2(i.uv.x, 1)), dot(p[2].zw, float2(i.uv.y, 1)))).rgb;
    return float4(lerp(back, c, m), 1);
}

// Ovals: two rows per oval from p[first]: (centre xy, m00, m01) (m10, m11, _, _); units are frame heights.
// Returns 0 in the middle, 1 on the edge.
float oval(float2 q, int at) {
    float2 d = q - p[at].xy;
    return length(float2(dot(p[at].zw, d), dot(p[at + 1].xy, d)));
}
float ovals(float2 uv, float inner, float outer) {
    float2 q = uv * float2(p[0].x, 1);
    float m = 0;
    for (int k = 0; k < (int)p[0].y; k++) m = max(m, smoothstep(outer, inner, oval(q, 1 + k * 2)));
    return m;
}

// Fills the ovals with the surrounding skin, going from wide to narrow blurs so the edges match.
// t0: frame, t1: skin mask, t2: result of the wider round. p0: aspect, count, has wider round
float4 ps_fill_start(Full i) : SV_Target {
    float3 c = t0.Sample(linearClamp, i.uv).rgb;
    float w = smoothstep(0.6, 0.95, t1.Sample(linearClamp, i.uv).r) * (1 - ovals(i.uv, 1.0, 1.1));
    float4 o = float4(c * w, w);
    if (p[0].z > 0) {
        float4 wide = t2.Sample(linearClamp, i.uv);
        if (wide.a > 1e-4) o += float4(wide.rgb / wide.a, 1) * 0.02;
    }
    return o;
}
// p0: step uv
float4 ps_fill_blur(Full i) : SV_Target {
    float4 sum = 0;
    for (int k = -6; k <= 6; k++) sum += t0.Sample(linearClamp, i.uv + p[0].xy * k) * exp(-k * k / 14.0);
    return sum / 6.6;
}
// t0: frame, t1: fill
float4 ps_fill(Full i) : SV_Target {
    float3 c = t0.Sample(linearClamp, i.uv).rgb;
    float4 f = t1.Sample(linearClamp, i.uv);
    float m = f.a > 1e-4 ? ovals(i.uv, 0.82, 1.0) : 0;
    float n = frac(sin(dot(i.pos.xy, float2(12.9898, 78.233))) * 43758.5453) - 0.5;
    return float4(lerp(c, f.rgb / max(f.a, 1e-4) + n * 0.012, m), 1);
}
// A piece of the camera picture; uv is its place there. p0: aspect, feather, melt   p1, p2: oval
// p3, p4: places of plain skin (xy, zw)
float4 ps_patch(Full i) : SV_Target {
    float r = oval(i.uv * float2(p[0].x, 1), 1);
    float a = smoothstep(1.0, 1.0 - p[0].y, r);
    // Keep the actual lips, including the corners of a smile. Outside, only
    // carry a thin feather of skin instead of magnifying an entire cheek.
    if (p[0].w > 0) {
        float2 uv = i.uv * float2(p[0].x, 1);
        float d2 = 1;
        bool inside = false;
        [loop] for (int k = 5; k < 25; ++k) {
            float2 q = uv - p[k].xy, edge = p[k].zw;
            float2 d = q - edge * saturate(dot(q, edge) / max(dot(edge, edge), 1e-10));
            d2 = min(d2, dot(d,d));
            if ((q.y > 0) != (q.y > edge.y) && (q.x*edge.y < q.y*edge.x) == (edge.y > 0)) inside = !inside;
        }
        float boundary = inside ? 1 : 1 - smoothstep(0, p[0].w, sqrt(d2));
        a = boundary * smoothstep(1.0, 0.85, r);
    }
    float3 c = t0.Sample(linearClamp, i.uv).rgb;
    if (p[0].z > 0) {
        float3 skin = 0;
        float2 spots[4] = { p[3].xy, p[3].zw, p[4].xy, p[4].zw };
        [unroll] for (int k = 0; k < 4; k++) [unroll] for (int j = 0; j < 4; j++) skin += t0.SampleLevel(linearClamp, spots[k] + float2(j & 1, j >> 1) * 0.008 - 0.004, 0).rgb / 16;
        // Skin is a brighter or darker version of the average; eyes, teeth and lips differ in hue too.
        float s = dot(c, skin) / max(dot(skin, skin), 1e-3);
        float hue = length(c - skin * s) / max(length(skin), 0.05);
        float same = exp(-hue * hue * 130.0 - (s - 1) * (s - 1) * 7.0);
        a *= 1 - p[0].z * same * smoothstep(0.25, 0.75, r);
        a *= 1 - 0.55 * p[0].z * same;
    }
    return float4(c * a, a);
}

// Another face's pixels in this face's light. uv: place in the picture, t1: face mask, t2: soft skin tones
float4 ps_swap(Full i) : SV_Target {
    float2 here = i.pos.xy * p[0].xy;
    float m = t1.Sample(linearClamp, here).r;
    float4 a = t2.Sample(linearClamp, i.uv), b = t2.Sample(linearClamp, here);
    float3 gain = clamp((b.rgb / max(b.a, 1e-3)) / max(a.rgb / max(a.a, 1e-3), 0.02), 0.45, 2.0);
    float3 c = t0.Sample(linearClamp, i.uv).rgb;
    // Preserve teeth, sclera and catchlights when the two skin tones differ.
    float white = smoothstep(.56, .9, min(c.r, min(c.g, c.b)));
    float confidence = smoothstep(.0, .12, min(a.a,b.a));
    return float4(saturate(c * lerp(1, gain, confidence * (1-white))) * m, m);
}

// Oil-paint smoothing: takes the calmest of four neighbourhoods. p0: texel
float4 ps_paint(Full i) : SV_Target {
    float best = 1e9; float3 o = 0;
    [unroll] for (int q = 0; q < 4; q++) {
        float2 dir = float2(q & 1 ? 1 : -1, q & 2 ? 1 : -1);
        float3 sum = 0, sq = 0;
        [unroll] for (int y = 0; y < 5; y++) [unroll] for (int x = 0; x < 5; x++) {
            float3 c = t0.SampleLevel(linearClamp, i.uv + float2(x, y) * dir * p[0].xy * 1.5, 0).rgb;
            sum += c; sq += c * c;
        }
        sum /= 25; float v = dot(abs(sq / 25 - sum * sum), 1);
        if (v < best) { best = v; o = sum; }
    }
    return float4(o, 1);
}
float edge(float2 uv, float2 d) {
    float g[8]; float2 o[8] = { float2(-1, -1), float2(0, -1), float2(1, -1), float2(-1, 0), float2(1, 0), float2(-1, 1), float2(0, 1), float2(1, 1) };
    [unroll] for (int k = 0; k < 8; k++) g[k] = dot(t0.SampleLevel(linearClamp, uv + o[k] * d, 0).rgb, LUMA);
    float gx = g[2] + 2 * g[4] + g[7] - g[0] - 2 * g[3] - g[5], gy = g[5] + 2 * g[6] + g[7] - g[0] - 2 * g[1] - g[2];
    return sqrt(gx * gx + gy * gy);
}
// Flat colours with ink lines, after ps_paint. p0: texel
float4 ps_ink(Full i) : SV_Target {
    float3 c = t0.Sample(linearClamp, i.uv).rgb;
    float y = max(dot(c, LUMA), 1e-3), q = y * 7;
    float level = (floor(q) + smoothstep(0.22, 0.78, frac(q))) / 7;
    c *= lerp(1, level / y, 0.21);
    c = lerp(dot(c, LUMA).xxx, c, 1.32) * 1.05 + 0.012;
    c += c * (1-c) * lerp(float3(-.1,-.05,.19),float3(.28,.14,.04),y);
    float line_ = smoothstep(0.22, 0.60, edge(i.uv, p[0].xy * 1.6));
    return float4(saturate(lerp(c, float3(0.10, 0.06, 0.09), line_ * 0.37)), 1);
}
float3 rainbow(float h) { return saturate(abs(frac(h + float3(0, 2, 1) / 3) * 6 - 3) - 1); }
// Glowing outlines in the dark. p0: texel, time
float4 ps_neon(Full i) : SV_Target {
    float3 c = t0.Sample(linearClamp, i.uv).rgb;
    float core = smoothstep(0.16, 0.5, edge(i.uv, p[0].xy)), glow = 0;
    [unroll] for (int k = 0; k < 8; k++) { float s, co; sincos(k * 0.7854, s, co); glow += edge(i.uv + float2(co, s) * p[0].xy * 6, p[0].xy * 3) / 8; }
    float3 tube = lerp(rainbow(0.55 + 0.30 * sin(i.uv.x * 3 + p[0].z * 0.9) + i.uv.y * 0.25), 1, 0.12);
    float3 dark = dot(c, LUMA) * float3(0.16, 0.08, 0.30) + float3(0.015, 0.0, 0.04);
    return float4(saturate(dark + tube * (core * 0.95 + smoothstep(0.05, 0.8, glow) * 0.75) + core * core * 0.35), 1);
}
float rand(float2 q) { return frac(sin(dot(q, float2(12.9898, 78.233))) * 43758.5453); }
// Colour split, torn rows and scan lines in bursts. p0: time
float4 ps_glitch(Full i) : SV_Target {
    float beat = floor(p[0].x * 11), burst = step(0.45, rand(float2(floor(p[0].x * 1.7), 3)));
    float amount = 0.25 + burst * rand(float2(beat, 1));
    float row = floor(i.uv.y * lerp(9, 34, rand(float2(beat, 7))));
    float tear = step(1 - 0.30 * amount * burst, rand(float2(row, beat))) * (rand(float2(row, beat + 5)) - 0.5) * 0.22;
    float2 uv = float2(i.uv.x + tear + sin(i.uv.y * 60 + p[0].x * 30) * 0.0012, i.uv.y);
    float split = 0.004 + 0.012 * amount;
    float3 c = float3(t0.Sample(linearClamp, uv + float2(split, 0)).r, t0.Sample(linearClamp, uv).g, t0.Sample(linearClamp, uv - float2(split, 0)).b);
    float2 block = floor(i.uv * float2(16, 12));
    if (rand(block + beat) > 1 - 0.025 * burst) c = c.gbr * float3(1.3, 0.8, 1.5);
    c *= 0.90 + 0.10 * sin(i.pos.y * 1.8);
    c += (rand(i.pos.xy + frac(p[0].x) * 97) - 0.5) * 0.07 + float3(0.02, -0.01, 0.04);
    return float4(saturate((c - 0.5) * 1.12 + 0.5), 1);
}

// Datamosh: one backward vector per 8x8 block. Each tap averages a 2x2
// footprint with the linear sampler. Cache the four live lumas across probes.
float4 mosh_block(Texture2D frame, float2 center) {
    float2 uv = center / float2(1280, 720);
    return float4(
        dot(frame.SampleLevel(linearClamp, uv, 0, int2(-2, -2)).rgb, LUMA),
        dot(frame.SampleLevel(linearClamp, uv, 0, int2( 2, -2)).rgb, LUMA),
        dot(frame.SampleLevel(linearClamp, uv, 0, int2(-2,  2)).rgb, LUMA),
        dot(frame.SampleLevel(linearClamp, uv, 0, int2( 2,  2)).rgb, LUMA));
}

float4 ps_mosh_flow(Full i) : SV_Target {
    float2 center = i.pos.xy * 8;
    float4 live = mosh_block(t0, center);
    float2 best = 0;
    float cost = dot(abs(live - mosh_block(t1, center)), float4(1, 1, 1, 1));
    // Keep the center on ties. Refine around a fixed winner from the last level.
    [loop] for (int stride = 12; stride > 0 && cost > 0; stride = (stride == 1 ? 0 : (stride + 1) / 2)) {
        float2 origin = best;
        [unroll] for (int y = -1; y <= 1; y++) [unroll] for (int x = -1; x <= 1; x++) {
            if (x == 0 && y == 0) continue;
            float2 offset = origin + float2(x, y) * stride;
            float4 diff = abs(live - mosh_block(t1, center + offset));
            float score = dot(diff, float4(1, 1, 1, 1));
            if (score < cost) {
                best = offset;
                cost = score;
            }
        }
    }
    return float4((best + 128) / 255, 0, 1);
}

// Byte 128 is exactly zero for both vectors and RGB residuals. Integer
// loads keep adjacent blocks separate and avoid filtering on repeated replay.
int2 mosh_source(int2 pixel, Texture2D flow) {
    int2 offset = int2(round(flow.Load(int3(pixel / 8, 0)).rg * 255)) - 128;
    return clamp(pixel + offset, int2(0, 0), int2(1279, 719));
}

float4 ps_mosh_delta(Full i) : SV_Target {
    int2 pixel = int2(i.pos.xy);
    float3 live = t0.Load(int3(pixel, 0)).rgb;
    float3 predicted = t1.Load(int3(mosh_source(pixel, t2), 0)).rgb;
    return float4((round((live - predicted) * 127) + 128) / 255, 1);
}

float4 ps_mosh_apply(Full i) : SV_Target {
    int2 pixel = int2(i.pos.xy);
    float3 predicted = t0.Load(int3(mosh_source(pixel, t1), 0)).rgb;
    float3 delta = round(t2.Load(int3(pixel, 0)).rgb * 255) - 128;
    return float4(saturate(predicted + delta / 127), 1);
}

float4 ps_mosh_break(Full i) : SV_Target {
    int3 pixel = int3(i.pos.xy, 0);
    return float4(lerp(t0.Load(pixel).rgb, t1.Load(pixel).rgb, p[0].x), 1);
}

// --- user interface ---
struct UiIn { float2 pos : POSITION; float2 uv : TEXCOORD0; float4 color : COLOR0; };
struct UiOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; float4 color : COLOR0; };
// p0: 2/width, 2/height in points
UiOut vs_ui(UiIn v) {
    UiOut o;
    o.pos = float4(v.pos.x * p[0].x - 1, 1 - v.pos.y * p[0].y, 0, 1);
    o.uv = v.uv; o.color = v.color;
    return o;
}
float4 ps_ui(UiOut i) : SV_Target { return i.color * t0.Sample(linearClamp, i.uv); }
