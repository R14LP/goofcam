#version 300 es
precision highp float;
uniform vec2 res;      // pixels of one frame
uniform float yaw;     // radians, positive turns the front towards the right of the picture
uniform float t;       // 0..1 through a looping animation
uniform float open_;   // 0..1 mouth
uniform float view;    // half height of the picture in object units
out vec4 result;

const float TAU = 6.2831853;
float hash(vec3 p) { p = fract(p * .3183099 + .1); p *= 17.; return fract(p.x * p.y * p.z * (p.x + p.y + p.z)); }
float noise(vec3 x) {
    vec3 i = floor(x), f = fract(x); f = f * f * (3. - 2. * f);
    return mix(mix(mix(hash(i), hash(i + vec3(1,0,0)), f.x), mix(hash(i + vec3(0,1,0)), hash(i + vec3(1,1,0)), f.x), f.y),
               mix(mix(hash(i + vec3(0,0,1)), hash(i + vec3(1,0,1)), f.x), mix(hash(i + vec3(0,1,1)), hash(i + vec3(1,1,1)), f.x), f.y), f.z);
}
float fbm(vec3 p) { float s = 0., a = .5; for (int i = 0; i < 5; i++) { s += a * noise(p); p = p * 2.03 + 7.1; a *= .5; } return s; }
float cells(vec3 p) {
    vec3 i = floor(p), f = fract(p); float d = 9.;
    for (int z = -1; z <= 1; z++) for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) {
        vec3 g = vec3(x, y, z), o = vec3(hash(i + g), hash(i + g + 31.7), hash(i + g + 57.3));
        vec3 r = g + o - f; d = min(d, dot(r, r));
    }
    return sqrt(d);
}
float smin(float a, float b, float k) { float h = clamp(.5 + .5 * (b - a) / k, 0., 1.); return mix(b, a, h) - k * h * (1. - h); }
float smax(float a, float b, float k) { return -smin(-a, -b, k); }
mat2 rot(float a) { float s = sin(a), c = cos(a); return mat2(c, -s, s, c); }
float ell(vec3 p, vec3 r) { float k0 = length(p / r), k1 = length(p / (r * r)); return k0 < .05 ? -min(r.x, min(r.y, r.z)) : k0 * (k0 - 1.) / max(k1, 1e-4); }
float caps(vec3 p, vec3 a, vec3 b, float r) { vec3 pa = p - a, ba = b - a; return length(pa - ba * clamp(dot(pa, ba) / dot(ba, ba), 0., 1.)) - r; }
float cone(vec3 p, vec3 a, vec3 b, float ra, float rb) { vec3 pa = p - a, ba = b - a; float h = clamp(dot(pa, ba) / dot(ba, ba), 0., 1.); return (length(pa - ba * h) - mix(ra, rb, h)) * .9; }
float seg2(vec2 p, vec2 a, vec2 b) { vec2 pa = p - a, ba = b - a; return length(pa - ba * clamp(dot(pa, ba) / dot(ba, ba), 0., 1.)); }
vec2 join(vec2 a, vec2 b) { return a.x < b.x ? a : b; }

struct Surface { vec3 color; float gloss; float soft; float alpha; };

//OBJECT

vec3 normal(vec3 p) {
    vec3 n = vec3(0);
    for (int i = 0; i < 4; i++) { vec3 e = .5773 * (2. * vec3((((i + 3) >> 1) & 1), ((i >> 1) & 1), (i & 1)) - 1.); n += e * map(p + e * .0012).x; }
    return normalize(n);
}
float shadow(vec3 p, vec3 l) { float s = 1., d = .03; for (int i = 0; i < 26; i++) { float h = map(p + l * d).x; s = min(s, 9. * h / d); d += clamp(h, .02, .12); if (s < .01 || d > 2.) break; } s = clamp(s, 0., 1.); return s * s * (3. - 2. * s); }
float occlusion(vec3 p, vec3 n) { float o = 0., k = 1.; for (int i = 1; i <= 5; i++) { float h = .035 * float(i); o += (h - map(p + n * h).x) * k; k *= .75; } return clamp(1. - 2.4 * o, 0., 1.); }

void main() {
    vec2 uv = (gl_FragCoord.xy * 2. - res) / res.y * view;
    float s = sin(yaw), c = cos(yaw);
    mat3 turn = mat3(c, 0., s, 0., 1., 0., -s, 0., c); // picture -> object
    vec3 ro = turn * vec3(uv, 3.), rd = turn * vec3(0., 0., -1.);
    float d = 0.; vec2 h = vec2(1., 0.); bool hit = false;
    for (int i = 0; i < 260; i++) { h = map(ro + rd * d); if (h.x < .0012) { hit = true; break; } d += h.x * .8; if (d > 6.) break; }
    if (!hit) { result = vec4(0); return; }
    if (h.y > 98.) { result = vec4(0); return; } // the invisible head hides what is behind it
    vec3 p = ro + rd * d, n = normal(p);
    Surface m = surface(h.y, p, n);
    vec3 key = turn * normalize(vec3(-.55, .75, .85)), fill = turn * normalize(vec3(.8, .1, .6)), back = turn * normalize(vec3(.3, .6, -.8));
    float ao = occlusion(p, n), sh = shadow(p + n * .01, key);
    float wrap = m.soft;
    float kd = max(0., (dot(n, key) + wrap) / (1. + wrap)) * mix(sh, 1., wrap * .7);
    float fd = max(0., dot(n, fill) * .6 + .4), facing = max(0., dot(n, -rd)), rim = pow(1. - facing, 3.);
    vec3 light = kd * vec3(1.18, 1.10, 1.00) + fd * ao * vec3(.20, .23, .29) + ao * vec3(.10);
    vec3 col = m.color * light;
    vec3 hv = normalize(key - rd), hf = normalize(fill - rd);
    float power = mix(12., 140., m.gloss);
    col += m.gloss * (pow(max(0., dot(n, hv)), power) * sh * 1.1 + pow(max(0., dot(n, hf)), power) * .22);
    col += rim * ao * (m.color * .5 + .06) * (.35 + max(0., dot(n, back)));
    col = col / (1. + max(max(col.r, col.g), col.b) * .16);
    result = vec4(pow(clamp(col, 0., 1.), vec3(1. / 2.2)), m.alpha);
    result.rgb *= result.a;
}
