"""Renders the solid objects used by effects: distance fields drawn by WebGL in a headless browser.

usage: render3d.py chrome.exe [name ...]     (writes assets/effects/*/*.webp)
Objects that follow the head are rendered from nineteen sides, others as a loop or by mouth opening.
"""
import base64
import http.server
import json
import shutil
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent / "assets"
SIDES = [dict(yaw=(-45 + 5 * k)) for k in range(19)]
LOOP = lambda n: [dict(t=k / n) for k in range(n)]

objects = {}


def thing(path, w, h, columns, frames, code, view=1.0):
    objects[path] = dict(w=w, h=h, columns=columns, frames=frames, code=code, view=view)


POTATO = """
vec2 map(vec3 p) {
    vec3 q = p; q.x += .035 * sin(p.y * 2.3 + .6);
    q.x *= .91 + .03 * sin(p.y*4.);
    float d = caps(q * vec3(1., 1., 1.12), vec3(0, -.46, 0), vec3(0, .44, 0), .43);
    if (d < .12) {
        d += .05 * (noise(p * 2.6 + 3.) - .5) + .018 * (noise(p * 9.) - .5) + .005 * noise(p * vec3(68., 48., 68.));
        d = smax(d, -(length(p - vec3(-.25, .66, .30)) - .055), .06);
        d = smax(d, -(length(p - vec3(.27, -.30, .38)) - .05), .06);
        d = smax(d, -(length(p - vec3(-.22, -.62, .38)) - .06), .07);
        d = smax(d, -(length(p - vec3(.12, .86, .22)) - .04), .05);
    }
    return vec2(d * .8, 1.);
}
Surface surface(float m, vec3 p, vec3 n) {
    float a = fbm(p * 5.), b = fbm(p * vec3(21., 17., 21.) + 4.);
    vec3 c = mix(vec3(.16, .09, .057), vec3(.445, .28, .171), smoothstep(.25, .75, a * .6 + b * .5));
    c = mix(c, vec3(.62, .45, .28), smoothstep(.55, .8, b) * .5);
    c *= 1. - .45 * smoothstep(.66, .84, noise(p * 31.)) * smoothstep(.35, .6, noise(p * 6. + 9.));
    c *= .67 + .53 * noise(p * vec3(135.,173.,121.));
    c *= 1. - .46 * smoothstep(.14,.04,cells(p*16.));
    return Surface(c, .025, .36, 1.);
}"""
thing("effects/potato/potato.webp", 300, 560, 6, SIDES, POTATO, 1.02)

# Screen coordinates shared with the live face insets. Radii are in pixels.
HARVEST = [(115,158,147,184,-31), (392,217,155,193,22), (636,117,142,180,-15),
           (920,209,160,186,-32), (1200,133,145,194,26), (240,537,172,203,25),
           (613,490,209,232,-9), (998,581,180,214,29), (1267,477,147,187,-22)]
# Analytic ellipsoids. Render this static scene only once, including the shadows between potatoes.
HARVEST_SCENE = """
vec2 map(vec3 p){return vec2(p.z,1.);}
Surface surface(float m,vec3 p,vec3 normal_) {
    vec2 px=vec2(640.,360.)+vec2(p.x,-p.y)*360.;
    vec3 q=vec3(0),n=vec3(0);
    float best=-50., id=0., shade=1.;
    const vec4 pile[] = vec4[](""" + ",".join(f"vec4({x}.,{y}.,{w}.,{h}.)" for x,y,w,h,_ in HARVEST) + """);
    const float angles[] = float[](""" + ",".join(f"{a}." for *_,a in HARVEST) + """);
    for(int i=0;i<24;i++){
        float k=float(i), angle=k;
        vec2 xy=(px-vec2(mod(k,6.)*260.,floor(k/6.)*246.))/vec2(224.,197.);
        float z=-1.5;
        if(i>=15){
            vec4 a=pile[i-15];angle=radians(angles[i-15]);
            xy=(px-a.xy)*rot(angle)/a.zw;
            xy.x+=.047*sin(3.*xy.y+k);
            z=0.;
        }
        float d=dot(xy,xy)+.036*noise(vec3(xy*5.,k));
        float h=z+sqrt(max(0.,1.-d));
        if(i>=15 && d>1.) shade*=1.-.47*exp((1.-d)*4.);
        if(d<1. && h>best) {
            best=h;id=k;q=vec3(xy,h-z);
            n=normalize(vec3(xy*rot(-angle),h-z));
        }
    }
    vec3 r=q*6.+id;
    float spots=cells(r);
    vec3 c=mix(vec3(.79,.32,.061),vec3(1.,.69,.235),fbm(r*.76));
    c*=.8+.31*noise(r*13.);
    c*=1.-.68*smoothstep(.135,.04,spots);
    c*=.27+.84*max(0.,dot(n,normalize(vec3(-.5,-.7,1.))));
    c*=mix(.24,1.,smoothstep(-.1,.6,best))*mix(shade,1.,smoothstep(.25,.87,best));
    c+=.18*pow(max(0.,dot(n,normalize(vec3(-.24,-.4,1.)))),26.);
    return Surface(c,.0,.5,1.);
}"""
thing("effects/funny-potato/scene.webp",1280,720,1,[{}],HARVEST_SCENE)

PICKLE = """
vec2 hat(vec3 p) {
    vec3 q = p - vec3(0, .56, 0); 
    float bend = smoothstep(.1, .75, q.y); q.x -= bend * bend * .24; q.y -= bend * .02;
    float felt = cone(q, vec3(0, .02, 0), vec3(0, .56, 0), .36, .05) + .012 * sin(q.y * 26. + q.x * 9.) * smoothstep(0., .3, q.y);
    vec3 r = p - vec3(0, .53, 0); float ring = length(vec2(length(r.xz) - .35, r.y)) - .085;
    ring -= .035 * noise(p * 26.) + .018 * noise(p * 60.);
    float pom = length(p - vec3(.27, 1.04, 0)) - .10 - .035 * noise(p * 26.) - .015 * noise(p * 60.);
    return join(vec2(felt, 2.), vec2(min(ring, pom) * .8, 3.));
}
vec2 map(vec3 p) {
    vec3 q = p; q.x += .058 * (1. - cos(p.y * 2.8)); q.xz *= 1.32;
    float d = caps(q, vec3(.0, -.62, 0), vec3(0, .36, 0), .36);
    if (d < .15) {
        float a = atan(q.x, q.z);
        d += .012 * cos(a * 9. + sin(p.y * 4.)) ;
        float c = cells(vec3(a * 1.9, p.y * 5.2, 1.)); d -= .035 * smoothstep(.42, .05, c);
        d += .008 * noise(p * 14.);
    }
    return join(vec2(d * .75, 1.), hat(p * vec3(1.28,1.,1.28)));
}
Surface surface(float m, vec3 p, vec3 n) {
    if (m > 2.5) return Surface(vec3(.93, .94, .97), .02, .7, 1.);
    if (m > 1.5) return Surface(vec3(.72, .02, .03) * (.8 + .4 * noise(p * 50.)), .06, .3, 1.);
    float a = atan(p.x, p.z), c = cells(vec3((a + 0.) * 1.9, p.y * 5.2, 1.));
    vec3 g = mix(vec3(.026, .110, .017), vec3(.119, .32, .039), fbm(p * vec3(6., 2., 6.)));
    g = mix(g, vec3(.23, .418, .12), smoothstep(.35, .0, c) * .7);
    g *= .85 + .25 * cos(a * 9. + sin(p.y * 4.));
    return Surface(g, .55, .3, 1.);
}"""
thing("effects/pickle/pickle.webp", 320, 600, 6, SIDES, PICKLE, 1.26)

BANANA = """
float peel(vec3 p, float a, float reach) {
    p.xz *= rot(a); vec2 q = vec2(p.x, p.y);
    q.y += .088 * cos((p.x-.16)*8.) + .71*p.z*p.z;
    float d = seg2(q, vec2(.17, -.10), vec2(.34, .067));
    d = smin(d, seg2(q, vec2(.34, .067), vec2(.56 * reach, .052)), .10);
    d = smin(d, seg2(q, vec2(.56 * reach, .052), vec2(.74 * reach, -.26)), .10);
    float along = clamp((q.x - .17) / .57, 0., 1.), w = mix(.17, .035, along * along);
    return (length(vec2(d, max(abs(p.z) - w, 0.))) - .022) * .8;
}
vec2 map(vec3 p) {
    vec3 q = p; q.x += .05 * p.y * p.y;
    float a = atan(q.x, q.z);
    float fruit = cone(q, vec3(0, -.2, 0), vec3(0, .72, 0), .235, .175) + .006 * cos(a * 5.) + .003 * cos(a * 26. + 2. * noise(p * 8.));
    float skin = cone(q, vec3(0, -.16, 0), vec3(0, -.82, 0), .26, .15) + .014 * cos(a * 5.);
    skin = smin(skin, caps(q, vec3(0, -.9, 0), vec3(.02, -1.02, 0), .055), .08);
    float peels = min(min(peel(p, .5, 1.), peel(p, 2.1, .95)), min(peel(p, 3.75, 1.02), peel(p, 5.3, .9)));
    return join(vec2(fruit, 1.), join(vec2(skin, 2.), vec2(peels, 3.)));
}
Surface surface(float m, vec3 p, vec3 n) {
    vec3 cream = mix(vec3(.9, .793, .57), vec3(.99, .96, .84), fbm(p * vec3(14., 3., 14.)));
    if (m < 1.5) return Surface(mix(cream, vec3(.45, .30, .13), smoothstep(.84, .92, p.y)), .08, .6, 1.);
    vec3 yellow = mix(vec3(.93, .62, .03), vec3(.98, .76, .08), fbm(p * 5.));
    yellow = mix(yellow, vec3(.28, .15, .04), smoothstep(.70, .90, noise(p * vec3(20., 7., 20.))) * .5);
    if (m > 2.5) return Surface(n.y > .05 ? cream * .96 : yellow, .12, .45, 1.);
    yellow = mix(yellow, vec3(.30, .20, .05), smoothstep(-.86, -.98, p.y));
    return Surface(yellow, .25, .3, 1.);
}"""
thing("effects/banana/banana.webp", 460, 600, 6, SIDES, BANANA, 1.1)

ICE = """
vec2 map(vec3 p) {
    float a = atan(p.x, p.z);
    float wafer = cone(p, vec3(0, -1.05, 0), vec3(0, -.18, 0), .045, .37);
    wafer = max(wafer, p.y + .14);
    if (wafer < .1) { float u = a * 2.6, v = p.y * 9.; wafer += .016 * (smoothstep(.72, 1., abs(sin(u * 1.6 + v))) + smoothstep(.72, 1., abs(sin(u * 1.6 - v)))) * -1. + .012; }
    float s1 = length(p - vec3(0, .16, 0)) - .43, s2 = length(p - vec3(.02, .70, 0)) - .33;
    s1 = smin(s1, length(vec2(length(p.xz) - .37, p.y + .08 + .035 * sin(a * 7.))) - .085, .08);
    s2 = smin(s2, length(vec2(length(p.xz - vec2(.02, 0)) - .29, p.y - .50 + .03 * sin(a * 6. + 1.))) - .075, .07);
    float r = .03 * (fbm(p * 9.) - .5) + .02 * (noise(p * 30.) - .5);
    if (s1 < .15) s1 += r; if (s2 < .15) s2 += r;
    return join(vec2(wafer * .8, 1.), join(vec2(s1 * .85, 2.), vec2(s2 * .85, 3.)));
}
Surface surface(float m, vec3 p, vec3 n) {
    float f = fbm(p * 12.);
    if (m < 1.5) return Surface(mix(vec3(.55, .28, .08), vec3(.80, .50, .20), f), .08, .3, 1.);
    if (m < 2.5) return Surface(mix(vec3(.86, .42, .55), vec3(.98, .66, .74), f), .22, .6, 1.);
    return Surface(mix(vec3(.13, .05, .025), vec3(.26, .12, .06), f), .30, .35, 1.);
}"""
thing("effects/icecream/icecream.webp", 300, 600, 6, SIDES, ICE, 1.12)

BROCCOLI = """
vec2 map(vec3 p) {
    float stem = cone(p, vec3(0, -.69, 0), vec3(0, .1, 0), .36, .33) + .012 * cos(atan(p.x, p.z) * 8.) + .03 * (noise(p * 3.) - .5);
    for (int i = 0; i < 5; i++) { float a = float(i) * 1.2566 + .3; stem = smin(stem, cone(p, vec3(0, -.05, 0), vec3(sin(a) * .62, .36, cos(a) * .5), .20, .13), .12); }
    float crown = ell(p - vec3(0, .52, 0), vec3(.98, .42, .74));
    for (int i = 0; i < 6; i++) { float a = float(i) * 1.047; crown = smin(crown, length(p - vec3(sin(a) * .66, .42, cos(a) * .48)) - .27, .06); }
    if (crown < .22) { crown += .10 * cells(p * 5.) - .05 + .035 * cells(p * 15.) + .012 * noise(p * 44.); }
    stem=smax(stem,-p.y-.882+.026*p.x,.055);
    return join(vec2(stem * .85, 1.), vec2(crown * .6, 2.));
}
Surface surface(float m, vec3 p, vec3 n) {
    if (m < 1.5) return Surface(mix(vec3(.38, .52, .16), vec3(.62, .74, .36), fbm(p * vec3(10., 3., 10.))), .14, .5, 1.);
    float c = cells(p * 15.);
    return Surface(mix(vec3(.10, .27, .05), vec3(.02, .09, .02), smoothstep(.1, .7, c)) * (.7 + .8 * noise(p * 5.)), .05, .3, 1.);
}"""
thing("effects/broccoli/broccoli.webp", 520, 520, 5, SIDES, BROCCOLI, 1.08)

PEANUT = """
float shell(vec3 p) {
    float d = smin(ell(p - vec3(0, .42, 0), vec3(.40, .46, .38)), ell(p + vec3(0, .44, 0), vec3(.45, .50, .43)), .16);
    return smin(d, cone(p, vec3(0, .84, 0), vec3(.05, .98, 0), .07, .03), .10);
}
float net(vec3 p) {
    float a = atan(p.x, p.z) * 8. + .5 * sin(p.y * 7.), y = p.y * 11. + .8 * sin(a);
    return max(smoothstep(.72, 1., cos(a)), smoothstep(.80, 1., cos(y + 3.1416 * step(0., sin(a * .5)))));
}
vec2 map(vec3 p) { float d = shell(p); if (d < .1) d -= .028 * net(p) + .010 * noise(p * 20.); return vec2(d * .7, 1.); }
Surface surface(float m, vec3 p, vec3 n) {
    vec3 c = mix(vec3(.48, .28, .10), vec3(.80, .58, .30), fbm(p * 8.));
    return Surface(mix(c * .72, c * 1.1, net(p)), .07, .35, 1.);
}"""
thing("effects/peanut/peanut.webp", 300, 600, 6, SIDES, PEANUT, 1.06)

ALIEN = """
vec2 map(vec3 p) {
    float d = smin(ell(p - vec3(0, .42, -.04), vec3(.56, .54, .52)), ell(p - vec3(0, -.08, .04), vec3(.33, .44, .34)), .22);
    d = smin(d, caps(p, vec3(0, -.4, -.12), vec3(0, -1.1, -.14), .13), .12);
    d = smin(d, ell(p - vec3(0, -1.28, -.12), vec3(.82, .24, .26)), .22);
    d = smin(d, ell(vec3(abs(p.x), p.yz) - vec3(.20, .25, .36), vec3(.15, .05, .09)), .14); // brow
    d = smin(d, ell(p - vec3(0, .0, .43), vec3(.045, .10, .05)), .06);
    d = smax(d, -(length(vec3(abs(p.x), p.yz) - vec3(.035, -.075, .47)) - .016), .02);
    d += .003 * noise(p * 30.);
    return vec2(d * .85, 1.);
}
Surface surface(float m, vec3 p, vec3 n) {
    vec3 c = mix(vec3(.03, .42, .13), vec3(.10, .66, .24), fbm(p * 4.));
    return Surface(mix(c, vec3(.02, .24, .10), smoothstep(.55, .85, noise(p * 9.)) * smoothstep(.3, .6, p.y) * .7), .5, .55, 1.);
}"""
thing("effects/alien/alien.webp", 440, 600, 6, SIDES, ALIEN, 1.2)

JELLY = """
vec2 map(vec3 p) {
    float beat = sin(t * TAU), a = atan(p.x, p.z);
    float wide = 1. + .06 * beat;
    vec3 q = p - vec3(0, .34, 0); q.xz /= wide;
    float bell = ell(q, vec3(.62, .54, .60));
    bell = max(bell, -ell(q + vec3(0, .10, 0), vec3(.55, .50, .53)));
    bell = max(bell, -(q.y + .13 + .045 * cos(a * 10.)));
    float arms = 9.;
    for (int i = 0; i < 16; i++) {
        float k = float(i), b = k * 2.39 + .2, r = (i < 12 ? .41 : .16);
        vec2 c = vec2(sin(b), cos(b)) * r * wide;
        float y = p.y, sway = smoothstep(.25, -1., y);
        c += vec2(sin(y * 6. - t * TAU + k), cos(y * 5. - t * TAU + k * 2.)) * .075 * sway;
        float thick = i < 12 ? mix(.017, .004, sway) : mix(.085, .02, sway) + .022 * sin(y * 24. + k) * (1. - sway);
        arms = min(arms, max(length(p.xz - c) - thick, max(y - .32, -1.02 - y + .12 * sin(k * 2.4))));
    }
    return join(vec2(bell * .7, 1.), vec2(arms * .55, 2.));
}
Surface surface(float m, vec3 p, vec3 n) {
    float a = atan(p.x, p.z);
    if (m > 1.5) return Surface(mix(vec3(.85, .74, 1.), vec3(.24, .67, .95), smoothstep(.2, -.9, p.y)), .3, 1., mix(.92, .55, smoothstep(0., -1., p.y)));
    float line = smoothstep(.86, 1., abs(cos(a * 5.))), spot = smoothstep(.62, .75, noise(p * 11.));
    vec3 c = mix(vec3(.24, .43, .93), vec3(.89, .71, .95), smoothstep(-.1, .85, p.y));
    float rim=pow(1.-abs(n.z),2.);
    c+=.15*sin(33.*a+8.*p.y+sin(a*11.))*smoothstep(.62,.21,p.y);
    return Surface(c + line * .22 + spot * vec3(.22, .16, .10) + rim*.5, .92, .93, .75+.23*rim);
}"""
thing("effects/jellyfish/jellyfish.webp", 380, 600, 6, LOOP(12), JELLY, 1.05)

SLIME = """
vec2 map(vec3 p) {
    float cap = ell(p - vec3(0, .12, -.05), vec3(.86, .62, .62));
    cap = smax(cap, -(p.y - .02 - .10 * sin(p.x * 7. + 1.) - .08 * p.x * p.x), .10);
    float d = cap;
    for (int i = 0; i < 9; i++) {
        float k = float(i), x = (k - 4.) * .195, phase = fract(t + hash(vec3(k, 2., 5.)));
        float z = sqrt(max(.02, 1. - x * x * 1.35)) * .55 - .05;
        float len = .16 + .34 * hash(vec3(k, 7., 1.)) + .06 * sin(phase * TAU);
        d = smin(d, cone(p, vec3(x, .06, z), vec3(x * 1.03, .06 - len, z + .02), .072, .040), .09);
        d = smin(d, length((p - vec3(x * 1.03, .04 - len, z + .02)) * vec3(1., .8, 1.)) - .062, .05);
        // One drop at a time lets go and falls.
        if (i % 3 == 1) d = min(d, length((p - vec3(x * 1.03, .02 - len - phase * phase * 1.1, z + .02)) * vec3(1., .75, 1.)) - .046 * smoothstep(1., .7, phase));
    }
    d += .018 * sin(p.x * 9. + t * TAU) * sin(p.y * 8.) * .6;
    return vec2(d * .75, 1.);
}
Surface surface(float m, vec3 p, vec3 n) {
    vec3 c = mix(vec3(.01, .35, .024), vec3(.415, .98, .036), .5 + .5 * n.y);
    float bubble = smoothstep(.16, .10, cells(p * 5.));
    float swirl=fbm(p*4.+vec3(.4*sin(t*TAU),.4*cos(t*TAU),0.));
    c=mix(c,vec3(.01,.71,.35),smoothstep(.40,.71,swirl)*.82);
    return Surface(c + bubble * .27 + .065*sin(swirl*65.), 1., .62, .86+.13*abs(n.y));
}"""
thing("effects/slime/slime.webp", 560, 520, 4, LOOP(12), SLIME, .92)

DOG_EARS = """
vec2 map(vec3 p) {
    // The thin, hollow inner ear rises from the hairline; the heavy outer fold falls forwards.
    vec3 q = vec3(abs(p.x) - .64, p.y + .36, p.z);
    q.x -= .26 * q.y;
    float inner = ell(q - vec3(0, .25, 0), vec3(.26, .39, .13));
    inner = smax(inner, -ell(q - vec3(-.06, .23, .13), vec3(.15, .31, .105)), .044);
    vec3 f = q - vec3(.237, .32, .15);
    f.xy *= rot(-.55);
    f.x += .23 * f.y;
    f.z += .85 * f.y * f.y;
    float flap = ell(f, vec3(.225 + .09 * clamp(f.y, -.4, .4), .36, .13));
    float d = smin(inner, flap, .068);
    d += .017 * (noise(p * vec3(44., 13., 40.)) - .5) + .006 * noise(p * 85.);
    return vec2(d * .45, 1.);
}
Surface surface(float m, vec3 p, vec3 n) {
    vec3 q = vec3(abs(p.x) - .64, p.y + .36, p.z); q.x -= .26 * q.y;
    float hair = fbm(vec3((q.x + .46*q.y)*100. + 6.*noise(p*7.), q.y*14., q.z*30.));
    vec3 c = mix(vec3(.095,.031,.012), vec3(.53,.255,.09), hair * 1.25 + .26 * q.y);
    c *= .66 + .44 * smoothstep(-.04,.34,q.y);
    float inside = smoothstep(1.1, .66, length((q.xy - vec2(-.06,.23))/vec2(.15,.31))) * smoothstep(.16,.065,q.z);
    c = mix(c, mix(vec3(.53,.215,.145),vec3(.96,.53,.42),hair),inside);
    return Surface(c,.035,.46,smoothstep(-.13,.075,q.y));
}"""
thing("effects/dog/ears.webp", 660, 344, 4, SIDES, DOG_EARS, .73)

DOG_NOSE = """
vec2 map(vec3 p) {
    vec3 q = vec3(abs(p.x), p.yz);
    float d = ell(q - vec3(.228, -.067, .0), vec3(.34, .265, .29));
    d = smin(d, ell(p - vec3(0, -.05, .06), vec3(.24, .28, .30)), .12);
    d = smin(d, ell(p - vec3(0, .20, -.10), vec3(.20, .40, .20)), .20);
    d = smax(d, -caps(p, vec3(0, -.10, .40), vec3(0, -.50, .34), .012), .05);
    d += .004 * noise(p * vec3(50., 22., 50.));
    vec3 k = p - vec3(0, .20, .33);
    float nose = ell(k, vec3(.245, .18, .17)); nose = smin(nose, ell(k + vec3(0, .08, 0.), vec3(.10, .12, .10)), .05);
    nose = smax(nose, -ell(vec3(abs(k.x), k.yz) - vec3(.113, -.035, .15), vec3(.064, .052, .084)), .025);
    return join(vec2(d * .85, 1.), vec2(nose * .85, 2.));
}
Surface surface(float m, vec3 p, vec3 n) {
    if (m > 1.5) return Surface(mix(vec3(.075, .032, .026), vec3(.17, .08, .065), noise(p * 26.)), .75, .3, 1.);
    float hair = fbm(vec3((abs(p.x)+.52*p.y)*110., p.y*23., p.z*60.));
    vec3 c = mix(vec3(.16, .056, .023), vec3(.67, .38, .15), .95 * hair + .18 * smoothstep(-.4, .3, p.y + .3 * n.y));
    c = mix(c, vec3(.20, .085, .025), smoothstep(-.33, -.47, p.y) * .7);
    vec2 q = vec2(abs(p.x), p.y);
    float dots = 9.; dots = min(dots, length(q - vec2(.24, -.12))); dots = min(dots, length(q - vec2(.36, -.17))); dots = min(dots, length(q - vec2(.30, -.24))); dots = min(dots, length(q - vec2(.43, -.26))); dots = min(dots, length(q - vec2(.20, -.29)));
    c = mix(c, vec3(.07, .025, .01), smoothstep(.026, .006, dots) * .65);
    return Surface(c, .05, .5, smoothstep(.5, .16, p.y) * smoothstep(-.36, -.25, p.y));
}"""
thing("effects/dog/snout.webp", 360, 380, 4, SIDES, DOG_NOSE, .74)

LONG_EARS = """
vec2 map(vec3 p) {
    vec3 q = vec3(abs(p.x), p.yz) - vec3(.80, .78, -.05);
    q.x -= .10 * sin(clamp(-q.y, 0., 1.6) * 2.0);
    float w = mix(.12, .31, smoothstep(0., -1.05, q.y));
    float d = ell(q - vec3(.03, -.72, 0), vec3(w, .80, .075));
    d += .014 * (noise(vec3(p.x * 26., p.y * 4., p.z * 26.)) - .5) + .006 * noise(vec3(p.x * 70., p.y * 9., p.z * 60.));
    return join(vec2(d * .6, 1.), vec2(ell(p - vec3(0., .12, -.04), vec3(.63, 1.08, .62)), 99.));
}
Surface surface(float m, vec3 p, vec3 n) {
    float hair = noise(vec3(p.x * 60. + 4. * noise(p * 5.), p.y * 7., p.z * 40.));
    return Surface(mix(vec3(.16, .035, .008), vec3(.52, .17, .04), hair * .6 + .4 * noise(p * 4.)), .16, .45, 1.);
}"""
thing("effects/puppy/ears.webp", 560, 420, 4, SIDES, LONG_EARS, .92)

BLACK_NOSE = """
vec2 map(vec3 k) {
    float d = ell(k, vec3(.72, .46, .46)); d = smin(d, ell(k + vec3(0, .30, 0), vec3(.34, .36, .34)), .16);
    d = smax(d, -ell(vec3(abs(k.x), k.yz) - vec3(.33, -.12, .42), vec3(.16, .11, .2)), .08);
    d = smax(d, -caps(k, vec3(0, -.2, .46), vec3(0, -.7, .36), .02), .06);
    return vec2((d + .012 * noise(k * 22.)) * .85, 1.);
}
Surface surface(float m, vec3 p, vec3 n) { return Surface(vec3(.022, .020, .022), .8, .3, 1.); }"""
thing("effects/puppy/nose.webp", 220, 200, 4, SIDES, BLACK_NOSE, .74)

CAT_EARS = """
vec2 map(vec3 p) {
    vec3 q = vec3(abs(p.x), p.yz) - vec3(.54, -.49, 0); q.xy *= rot(.27);
    float lean = clamp(q.y / .95, 0., 1.);
    float w = mix(.33, .02, pow(lean, 1.25));
    float d = max(length(vec2(q.x, q.z * 2.1)) - w, max(q.y - .95, -q.y - .05)) * .62;
    float hollow = length(vec2(q.x + .01, (q.z - .13) * 1.7)) - w * .80;
    d = smax(d, -max(hollow, q.y - .74) * .62, .035);
    d += .010 * (noise(vec3(p.x * 40., p.y * 14., p.z * 40.)) - .5);
    return vec2(d * .8, 1.);
}
Surface surface(float m, vec3 p, vec3 n) {
    vec3 q = vec3(abs(p.x), p.yz) - vec3(.54, -.49, 0); q.xy *= rot(.27);
    float hair = noise(vec3(q.x * 60. + 3. * noise(p * 8.), q.y * 10., q.z * 40.));
    vec3 c = mix(vec3(.008, .007, .009), vec3(.107, .082, .083), hair);
    float w = mix(.33, .02, pow(clamp(q.y / .95, 0., 1.), 1.25));
    float inside = smoothstep(1., .55, abs(q.x + .01) / (w * .80)) * smoothstep(.76, .55, q.y) * smoothstep(.12, .0, q.z);
    c = mix(c, mix(vec3(.85, .42, .46), vec3(.95, .80, .80), smoothstep(.55, .85, hair) * smoothstep(.4, 0., q.y)), inside);
    return Surface(c, .10, .45, smoothstep(-.035, .23, q.y));
}"""
thing("effects/cat/ears.webp", 620, 340, 4, SIDES, CAT_EARS, .62)

WHISKERS = """
vec2 map(vec3 p) {
    vec3 q=vec3(abs(p.x),p.yz);
    vec3 sn=p-vec3(0,.051,.108);
    float nose=ell(sn,vec3(.142+clamp(sn.y*.68,-.057,.012),.086,.079));
    nose=smax(nose,-ell(vec3(abs(sn.x),sn.yz)-vec3(.067,-.018,.069),vec3(.028,.014,.031)),.012);
    float pads=ell(q-vec3(.129,-.026,-.021),vec3(.181,.135,.143));
    pads=smin(pads,ell(p-vec3(0,.065,-.046),vec3(.145,.17,.132)),.052);
    pads+=.008*(noise(p*vec3(60.,110.,60.))-.5);
    vec2 best=join(vec2(nose*.63,2.),vec2(pads*.75,1.));
    float hair=9.;
    for(int i=0;i<3;i++){
        float a=float(i);
        float u=clamp((q.x-.224)/(.85-.052*a),0.,1.);
        vec3 r=vec3(.224+(.85-.052*a)*u, .003-.052*a+(.18-.123*a)*u-.095*u*u,.10+.117*u);
        hair=min(hair,length(q-r)-mix(.013,.003,u));
    }
    return join(best,vec2(hair*.83,3.));
}
Surface surface(float m,vec3 p,vec3 n){
    if(m>2.5) return Surface(vec3(.035,.018,.024),.18,.55,1.);
    if(m>1.5) return Surface(mix(vec3(.145,.022,.034),vec3(.594,.149,.20),smoothstep(-.012,.12,p.y)),.84,.45,1.);
    vec2 q=vec2(abs(p.x),p.y);
    float spots=min(min(length(q-vec2(.118,-.069)),length(q-vec2(.15,-.026))),length(q-vec2(.187,-.084)));
    float fringe=fbm(vec3(q.x*30.,(q.y-.25*q.x)*126.,p.z*30.));
    vec3 cream=mix(vec3(.56,.401,.336),vec3(1.,.955,.905),fringe);
    float alpha=smoothstep(.31,.155,q.x+.06*(fringe-.5))*smoothstep(.20,.06,q.y)*smoothstep(-.16,-.079,q.y);
    return Surface(mix(cream,vec3(.094,.025,.02),smoothstep(.018,.01,spots)),.06,.48,alpha*.97);
}"""
thing("effects/cat/whiskers.webp", 524, 164, 5, SIDES, WHISKERS, .38)

HEART = """
float heart2(vec2 p) {
    p.x = abs(p.x); p.y += .5;
    if (p.y + p.x > 1.) return sqrt(dot(p - vec2(.25, .75), p - vec2(.25, .75))) - sqrt(2.) / 4.;
    vec2 a = p - vec2(0., 1.), b = p - .5 * max(p.x + p.y, 0.);
    return sqrt(min(dot(a, a), dot(b, b))) * sign(p.x - p.y);
}
vec2 map(vec3 p) {
    float beat = 1. + .09 * pow(.5 + .5 * sin(t * TAU), 3.);
    p /= beat; vec2 w = vec2(heart2(p.xy * .78) / .78 + .24, abs(p.z) - .02);
    return vec2((min(max(w.x, w.y), 0.) + length(max(w, 0.)) - .25) * beat * .8, 1.);
}
Surface surface(float m, vec3 p, vec3 n) { return Surface(mix(vec3(.62, .002, .018), vec3(1., .037, .062), .5 + .5 * n.y), 1., .46, .99); }"""
thing("effects/hearts/heart.webp", 260, 240, 6, LOOP(12), HEART, .86)

POPCAT = """
// Two discrete silhouettes. The muzzle lifts and the lower jaw drops in the open pose.
vec2 map(vec3 p) {
    float o = open_;
    vec3 q = vec3(abs(p.x),p.yz);
    float head = ell(p-vec3(0,.46,0),vec3(.54,.43,.45));
    float cheek = ell(q-vec3(.16,.306,.256),vec3(.32,.18,.26));
    head = smin(head,cheek,.11);
    float jaw = ell(p-vec3(0,.185-.125*o,.226),vec3(.35,.16+.16*o,.275));
    head = smin(head,jaw,.095);
    float neck = cone(p,vec3(0,.16,-.04),vec3(.01,-1.1,-.15),.36,.56);
    float d = smin(head,neck,.13);
    vec3 e = q - vec3(.33,.67,0); e.xy *= rot(.65);
    float w = mix(.225,.01,clamp(e.y/.475,0.,1.));
    float ear = max(length(vec2(e.x,e.z*1.8))-w,max(e.y-.475,-e.y-.13))*.6;
    ear = smax(ear,-max(length(vec2(e.x,(e.z-.11)*1.6))-w*.8,e.y-.40)*.6,.03);
    d = smin(d,ear,.08);
    vec3 sn = q-vec3(.09,.32,.445);
    d = smin(d,ell(sn,vec3(.17,.09,.105)),.035);
    if(o>.5) d = smax(d,-ell(p-vec3(0,.039,.49),vec3(.272,.273,.39)),.022);
    d += .009*(noise(p*vec3(94.,42.,90.))-.5);
    float eye = ell(q-vec3(.222,.506,.396),vec3(.10,.079,.080));
    vec3 k=p-vec3(0,.395,.538);
    float nose = ell(k,vec3(.065+clamp(.55*k.y,-.03,.015),.037,.034));
    return join(join(vec2(d*.66,1.),vec2(eye,2.)),vec2(nose*.7,3.));
}
Surface surface(float m, vec3 p, vec3 n) {
    if(m>2.5) return Surface(vec3(.42,.164,.135),.28,.4,1.);
    if(m>1.5) return Surface(mix(vec3(.009,.005,.004),vec3(.16,.093,.042),smoothstep(.72,1.,abs(n.x))),.91,.36,1.);
    vec3 q=vec3(abs(p.x),p.yz);
    float hair=fbm(vec3((q.x+q.y*.27)*116.+5.*noise(p*12.),q.y*31.,p.z*66.));
    vec3 c=mix(vec3(.56,.44,.365),vec3(1.,.945,.87),hair);
    float edge=q.x-.275 + (p.y-.53)*.47 + .045*sin(p.y*13.+p.x*4.) + .10*(hair-.5);
    float patch_=smoothstep(-.04,.04,edge)*smoothstep(.20,.50,p.y);
    float bars=sin(34.*(q.x-.5*q.y)+noise(q*9.)*4.);
    c=mix(c,mix(vec3(.023,.012,.011),vec3(.27,.152,.086),hair+.21*bars),patch_);
    vec3 e=q-vec3(.33,.67,0); e.xy*=rot(.65);
    float w=mix(.225,.01,clamp(e.y/.475,0.,1.));
    c=mix(c,vec3(.59,.295,.236)*(.6+hair),smoothstep(.92,.45,abs(e.x)/w)*smoothstep(.035,.15,e.y)*smoothstep(.42,.28,e.y)*smoothstep(.075,.02,e.z));
    if(p.z>.23) {
        float line = min(seg2(q.xy,vec2(0,.38),vec2(0,.31)), abs(q.y-.302+.032*sin(q.x*15.))*step(q.x,.21)+step(.21,q.x));
        if(open_<.5) c=mix(c,vec3(.105,.042,.031),smoothstep(.016,.005,line));
        c=mix(c,vec3(.20,.111,.086),.48*smoothstep(.022,.008,cells(q*25.)*.07)*smoothstep(.10,.21,q.x)*smoothstep(.38,.29,q.y)*smoothstep(.18,.27,q.y));
    }
    if(open_>.5 && p.z>.045) {
        float r=length((p.xy-vec2(0,.039))/vec2(.272,.273));
        float throat=smoothstep(1.03,.92,r);
        c=mix(c,vec3(.25,.062,.050),smoothstep(.072,.018,abs(r-1.)));
        c=mix(c,vec3(.011,.0015,.003)+vec3(.108,.018,.016)*pow(r,5.),throat);
    }
    return Surface(c,.023,.48,1.);
}"""
thing("effects/popcat/popcat.webp", 456, 576, 5, [dict(yaw=8*k, open=o) for o in (0,1) for k in range(-4,5)], POPCAT, 1.17)

TONGUE = """
// Sweep a grooved, tapering ribbon along a curling centreline, out, up the glass, then back.
vec3 spine(float u) {
    float reach=smoothstep(0.,.18,t)*(1.-smoothstep(.72,1.,t));
    float rise=smoothstep(.285,.604,t)*(1.-smoothstep(.675,.93,t));
    float curl=sin(u*3.14159);
    float x=(.115*sin(t*TAU)+.20*sin(rise*3.14159))*u;
    float y=mix(-.04,-.662,reach)*u + 1.535*rise*u*u - .105*curl;
    return vec3(x,y,.90*reach*u+.092*curl);
}
vec2 map(vec3 p) {
    float spread=smoothstep(.115,.42,t)*(1.-smoothstep(.688,.92,t));
    vec3 a=spine(0.);
    float d=9.;
    // Work in stretched depth throughout, including the projection onto each segment.
    vec3 metric=vec3(1.,1.22,2.58);
    for(int i=1;i<=14;i++){
        float u=float(i)/14.;
        vec3 b=spine(u), ab=(b-a)*metric;
        float f=clamp(dot((p-a)*metric,ab)/max(dot(ab,ab),1.e-6),0.,1.);
        vec3 q=(p-a)*metric-f*ab;
        float k=(float(i-1)+f)/14.;
        float w=.133+(.134+.103*spread)*smoothstep(.18,.94,k);
        d=smin(d,length(q)-w,.026);
        a=b;
    }
    return vec2((d+.006*(noise(p*vec3(80.,60.,75.))-.5))*.335,1.);
}
Surface surface(float m,vec3 p,vec3 n){
    float u=clamp(p.z/.93,0.,1.), x=p.x-spine(u).x;
    float grain=noise(p*75.);
    vec3 c=mix(vec3(.24,.019,.033),vec3(.77,.178,.205),smoothstep(.0,.89,u)*.83+grain*.17);
    c*=1.-.38*exp(-x*x*780.);
    c+=.051*exp(-pow(abs(abs(x)-.06)*27.,2.));
    return Surface(c,.38,.68,smoothstep(.0,.08,t)*(1.-smoothstep(.89,1.,t)));
}"""
thing("effects/dog/tongue.webp", 300, 510, 6, LOOP(30), TONGUE, 1.38)

PANT = """
vec2 map(vec3 p) {
    p.y -= .70; float beat = sin(t * TAU), len = 1.28 + .07 * beat;
    float h = clamp(-p.y / len, 0., 1.), x = p.x - .05 * sin(h * 3. + t * TAU) * h;
    float w = .21 + .06 * smoothstep(.1, .8, h); w *= sqrt(max(0., 1. - pow(max(0., (h - .72) / .29), 2.)));
    float z = p.z - .16 * sin(h * 3.1) - .045 * exp(-x * x * 130.) * -1.;
    float d = length(vec2(max(abs(x) - w + .06, 0.), z)) - .065; d = max(d, max(p.y, -len - p.y));
    return vec2((d + .005 * noise(p * 40.)) * .6, 1.);
}
Surface surface(float m, vec3 p, vec3 n) {
    p.y -= .70; float x = p.x - .05 * sin(-p.y / 1.28 * 3. + t * TAU) * -p.y / 1.28;
    vec3 c = mix(vec3(.60, .07, .11), vec3(.95, .30, .38), smoothstep(0., -.7, p.y));
    return Surface(mix(c, vec3(.50, .04, .10), exp(-x * x * 1400.) * .8 * smoothstep(-1.2, -.9, p.y)), .85, .7, 1.);
}"""
thing("effects/puppy/tongue.webp", 180, 400, 6, LOOP(12), PANT, .8)

GLASSES = """
float lens(vec2 q) { q = abs(q) - vec2(.27, .20); return length(max(q + .16, 0.)) + min(max(q.x, q.y) + .16, 0.) - .16; }
vec2 map(vec3 p) {
    vec3 q = vec3(abs(p.x), p.yz); vec2 c = q.xy - vec2(.375, -.02 + .04 * q.x); c.x *= 1. + .16 * c.y; 
    float curve = q.z + .22 * q.x * q.x - .25, l = lens(c);
    float rim = length(vec2(l, curve)) - .036;
    float glass = max(l, abs(curve) - .010);
    float bridge = length(vec2(length(p.xy - vec2(0, -.02)) - .13, p.z - .24)) - .032; bridge = max(bridge, -p.y + .02);
    float arm = caps(q, vec3(.68, .12, .13), vec3(.72, .10, -.75), .030);
    float hinge = length(max(abs(q - vec3(.67, .12, .14)) - vec3(.025, .035, .04), 0.)) - .012;
    return join(vec2(min(min(rim, bridge), min(arm, hinge)) * .8, 1.), vec2(glass * .8, 2.));
}
Surface surface(float m, vec3 p, vec3 n) {
    if (m < 1.5) return Surface(vec3(.012, .012, .014), .95, .2, 1.);
    float sheen = smoothstep(.05, .0, abs(fract((p.x + p.y * .8) * 1.1 + .22) - .5) - .07);
    return Surface(mix(vec3(.015, .013, .022), vec3(.09, .06, .13), smoothstep(.1, -.25, p.y)) + sheen * .035, 1., .2, .95);
}"""
thing("effects/sunglasses/glasses.webp", 560, 220, 3, SIDES, GLASSES, .34)

DISGUISE = """
vec2 map(vec3 p) {
    vec3 q = vec3(abs(p.x), p.yz);
    float rim = length(vec2(length(q.xy - vec2(.36, .28)) - .25, q.z - .16 + .15 * q.x * q.x)) - .036;
    rim = min(rim, caps(p, vec3(-.13, .33, .18), vec3(.13, .33, .18), .034));
    rim = min(rim, caps(q, vec3(.60, .33, .11), vec3(.68, .32, -.75), .030));
    vec3 b = q - vec3(.35, .67, .20); b.xy *= rot(.12 - .35 * b.x);
    float brow = ell(b, vec3(.29, .085, .075)) + .014 * (noise(vec3(p.x * 60., p.y * 16., p.z * 40.)) - .5);
    float nose = smin(ell(p - vec3(0, .20, .22), vec3(.115, .34, .16)), ell(p - vec3(0, -.06, .32), vec3(.215, .185, .22)), .12);
    nose = smin(nose, ell(q - vec3(.15, -.10, .22), vec3(.10, .09, .12)), .06);
    vec3 u = q - vec3(.24, -.345 - .22 * q.x * q.x, .22);
    float stache = ell(u, vec3(.33, .125, .115)) + .018 * (noise(vec3(p.x * 60., p.y * 13., p.z * 40.)) - .5);
    return join(join(vec2(rim * .8, 1.), vec2(min(brow, stache) * .7, 2.)), vec2(nose * .85, 3.));
}
Surface surface(float m, vec3 p, vec3 n) {
    if (m < 1.5) return Surface(vec3(.012), .9, .2, 1.);
    if (m < 2.5) return Surface(mix(vec3(.012, .010, .010), vec3(.075, .055, .045), noise(vec3(p.x * 60., p.y * 20., p.z * 50.))), .25, .3, 1.);
    return Surface(mix(vec3(.80, .42, .28), vec3(.88, .30, .22), smoothstep(.12, -.1, p.y)), .45, .7, 1.);
}"""
thing("effects/disguise/disguise.webp", 480, 420, 4, SIDES, DISGUISE, .80)

CROWN = """
vec2 map(vec3 p) {
    float a = atan(p.x, p.z), r = length(p.xz), k = 9., cell = TAU / k;
    float b = mod(a + cell * .5, cell) - cell * .5, up = 1. - abs(b) / (cell * .5);
    float R = .62 + .16 * clamp(p.y + .35, 0., 1.);
    float top = -.12 + .46 * up;
    float wall = max(abs(r - R) - .026, max(p.y - top, -.42 - p.y)) * .62;
    float band = length(vec2(r - R, abs(p.y + .33) - .08)) - .034; band = min(band, length(vec2(r - .635, p.y + .22)) - .03);
    vec3 q = vec3(sin(b) * r, p.y, cos(b) * r);
    float ball = length(q - vec3(0, .40, .74)) - .062;
    float gem = ell(q - vec3(0, -.33, .655), vec3(.062, .062, .04));
    return join(vec2(min(min(wall, band), ball) * .8, 1.), vec2(gem * .8, 2. + mod(floor((a + cell * .5) / cell), 2.)));
}
Surface surface(float m, vec3 p, vec3 n) {
    if (m > 2.5) return Surface(vec3(.02, .10, .75), 1., .6, 1.);
    if (m > 1.5) return Surface(vec3(.80, .01, .06), 1., .6, 1.);
    float shine = .5 + .5 * sin(n.x * 5. + n.y * 6. + n.z * 2.);
    return Surface(mix(vec3(.50, .24, .02), vec3(1., .72, .18), shine), .8, .2, 1.);
}"""
thing("effects/king/crown.webp", 460, 300, 4, SIDES, CROWN, .56)

FLOWERS = """
float wide(float i) { return mod(i, 3.) < .5 ? .24 : (mod(i, 3.) < 1.5 ? .19 : .21); }
vec2 map(vec3 p) {
    vec3 q = p; q.y += .30 * (p.z - .2) - .0; q.y -= .06;
    float a = atan(q.x, q.z), cell = TAU / 17., i0 = floor(a / cell + .5);
    vec2 best = vec2(length(vec2(length(q.xz) - .70, q.y)) - .035, 1.);
    for (float o = -1.; o <= 1.; o++) {
        float i = i0 + o, id = mod(i + 34., 17.), b = i * cell, s = wide(id);
        vec3 c = vec3(sin(b), 0., cos(b)) * .74; c.y = .05 * sin(id * 2.4);
        vec3 l = q - c; l.xz *= rot(b); // l.z points outwards
        l.xy *= rot(id * 1.3);
        float e = atan(l.y, l.x), pc = TAU / (mod(id,2.) < .5 ? 14. : 9.); float f = mod(e + pc * .5, pc) - pc * .5, rr = length(l.xy);
        vec3 w = vec3(rr * cos(f), rr * sin(f), l.z - .5 * rr * rr / s);
        float petal = ell(w - vec3(s * .56, 0, .0), vec3(s * .53, s * .15, s * .083));
        vec3 under=vec3(rr*cos(f-pc*.5),rr*sin(f-pc*.5),l.z-.20*rr*rr/s+.009);
        petal=min(petal,ell(under-vec3(s*.55,0,0),vec3(s*.50,s*.18,s*.078)));
        float heart = ell(l - vec3(0, 0, s * .12), vec3(s * .25, s * .25, s * .17));
        best = join(best, vec2(petal * .7, 10. + id)); best = join(best, vec2(heart, 2.));
        vec3 g = q - vec3(sin(b + cell * .5), 0., cos(b + cell * .5)) * .70; g.y -= .10 * (mod(id, 2.) * 2. - 1.);
        g.xz *= rot(b + cell * .5); g.xy *= rot(.6 * (mod(id, 2.) * 2. - 1.));
        best = join(best, vec2(ell(g, vec3(.059, .207, .042)), 3.));
    }
    return vec2(max(best.x, -p.z - .08) * .7, best.y);
}
Surface surface(float m, vec3 p, vec3 n) {
    if (m < 1.5) return Surface(vec3(.10, .20, .04), .1, .3, 1.);
    if (m < 2.5) return Surface(vec3(.90, .52, .04) * (.7 + .5 * noise(p * 60.)), .05, .4, 1.);
    if (m < 3.5) return Surface(mix(vec3(.05, .20, .04), vec3(.16, .38, .09), noise(p * 14.)), .25, .4, 1.);
    float k = mod(m - 10., 5.);
    vec3 c = k < .5 ? vec3(.98, .82, .72) : k < 1.5 ? vec3(.96, .86, .84) : k < 2.5 ? vec3(.94, .255, .32) : k < 3.5 ? vec3(.83, .63, .97) : vec3(.96, .56, .68);
    return Surface(c * (.82 + .25 * noise(p * 24.)), .08, .75, 1.);
}"""
thing("effects/flowers/flowers.webp", 560, 240, 3, SIDES, FLOWERS, .42)

BUNNY = """
vec2 map(vec3 p) {
    vec3 q = vec3(abs(p.x), p.yz) - vec3(.30, -.80, 0); q.xy *= rot(-.10); q.x -= .05 * sin(q.y * 2.);
    float d = ell(q - vec3(0, .82, 0), vec3(.20, .86, .10));
    d = smax(d, -ell(q - vec3(0, .78, .115), vec3(.120, .70, .085)), .04);
    return vec2((d + .008 * noise(vec3(p.x * 40., p.y * 14., p.z * 40.))) * .8, 1.);
}
Surface surface(float m, vec3 p, vec3 n) {
    vec3 q = vec3(abs(p.x), p.yz) - vec3(.30, -.80, 0); q.xy *= rot(-.10); q.x -= .05 * sin(q.y * 2.);
    float inside = smoothstep(1.05, .7, length((q.xy - vec2(0, .78)) / vec2(.120, .70))) * smoothstep(.12, .05, q.z) * step(0., n.z + .5);
    vec3 c = mix(vec3(.74, .72, .72), vec3(.93, .92, .91), noise(vec3(p.x * 50., p.y * 12., p.z * 50.)));
    return Surface(mix(c, vec3(.92, .48, .52), inside), .05, .7, smoothstep(-.02, .12, q.y));
}"""
thing("effects/bunny/ears.webp", 320, 440, 6, SIDES, BUNNY, .92)

HAT = """
vec2 map(vec3 p) {
    float r = length(p.xz), brim = p.y + .52 - .10 * smoothstep(.5, .95, r) * p.x * p.x / (r * r + .01);
    float d = length(vec2(max(r - .88, 0.), brim)) - .035;
    float R = .56 + .10 * smoothstep(-.2, .7, p.y);
    float body = (length(max(vec2(r - R + .05, abs(p.y - .10) - .57), 0.)) - .05) * .9;
    float band = max(r - R - .018, abs(p.y + .36) - .11) * .9;
    return join(vec2(smin(d, body, .05) * .85, 1.), vec2(band, 2.));
}
Surface surface(float m, vec3 p, vec3 n) {
    float silk = noise(vec3(atan(p.x, p.z) * 30., p.y * 5., 1.));
    if (m > 1.5) return Surface(vec3(.42, .015, .035) * (.8 + .4 * silk), .35, .3, 1.);
    return Surface(mix(vec3(.012, .012, .016), vec3(.045, .044, .055), silk), .55, .3, 1.);
}"""
thing("effects/gentleman/hat.webp", 480, 360, 4, SIDES, HAT, .74)

MUSTACHE = """
vec2 map(vec3 p) {
    vec3 q = vec3(abs(p.x), p.yz); float x = clamp(q.x / .92, 0., 1.);
    float mid = -.10 * sin(x * 3.4) + .34 * smoothstep(.55, 1., x), w = .15 * pow(sin(min(1., x * .85 + .22) * 3.14159), .7) + .012;
    float d = (length(vec2(q.y - mid, (q.z - .12 + .30 * x * x) * 1.1)) - w); d = max(d, q.x - .93);
    d += .030 * (noise(vec3(q.x * 9. + q.y * 6., (q.y - mid) * 46., q.z * 30.)) - .5);
    return vec2(d * .6, 1.);
}
Surface surface(float m, vec3 p, vec3 n) { return Surface(mix(vec3(.030, .014, .007), vec3(.20, .095, .045), noise(vec3(abs(p.x) * 9., p.y * 60., p.z * 40.))), .3, .3, 1.); }"""
thing("effects/gentleman/mustache.webp", 400, 180, 4, SIDES, MUSTACHE, .42)

HORNS = """
vec2 map(vec3 p) {
    vec3 q = vec3(abs(p.x), p.yz) - vec3(.50, -.45, 0); float h = clamp(q.y / .95, 0., 1.);
    q.x -= .22 * sin(h * 2.6); q.z += .10 * h * h;
    float r = .165 * (1. - h) + .006;
    float d = max(length(q.xz) - r, max(q.y - .95, -q.y - .05)); d += .010 * sin(q.y * 38.) * (1. - h);
    return vec2(d * .7, 1.);
}
Surface surface(float m, vec3 p, vec3 n) {
    float h = clamp((p.y + .45) / .95, 0., 1.);
    return Surface(mix(vec3(.62, .02, .015), vec3(.05, .004, .004), smoothstep(.1, .95, h)) * (.75 + .5 * noise(p * 12.)), .75, .3, smoothstep(-.02, .06, p.y + .45));
}"""
thing("effects/devil/horns.webp", 480, 280, 4, SIDES, HORNS, .56)

PAGE = """<script>(async()=>{
const jobs=await(await fetch('/jobs')).json(),base=await(await fetch('/glsl')).text(),SS=2;
for(const j of jobs){
 const c=document.createElement('canvas');c.width=j.w*SS;c.height=j.h*SS;
 const g=c.getContext('webgl2',{alpha:true,premultipliedAlpha:true,preserveDrawingBuffer:true});if(!g)throw 'no WebGL';
 const p=g.createProgram();for(const[k,s]of[[g.VERTEX_SHADER,'#version 300 es\\nvoid main(){vec2 q=vec2((gl_VertexID<<1)&2,gl_VertexID&2);gl_Position=vec4(q*2.-1.,0,1);}'],[g.FRAGMENT_SHADER,base.replace('//OBJECT',j.code)]]){
  const x=g.createShader(k);g.shaderSource(x,s);g.compileShader(x);if(!g.getShaderParameter(x,g.COMPILE_STATUS))throw j.path+'\\n'+g.getShaderInfoLog(x);g.attachShader(p,x)}
 g.linkProgram(p);if(!g.getProgramParameter(p,g.LINK_STATUS))throw j.path+' link '+g.getProgramInfoLog(p);g.useProgram(p);
 const u=n=>g.getUniformLocation(p,n),out=document.createElement('canvas'),rows=Math.ceil(j.frames.length/j.columns);out.width=j.w*j.columns;out.height=j.h*rows;
 const o=out.getContext('2d');o.imageSmoothingQuality='high';g.viewport(0,0,c.width,c.height);
 for(let k=0;k<j.frames.length;k++){const f=j.frames[k];
  g.uniform2f(u('res'),c.width,c.height);g.uniform1f(u('yaw'),(f.yaw||0)*Math.PI/180);g.uniform1f(u('t'),f.t||0);g.uniform1f(u('open_'),f.open||0);g.uniform1f(u('view'),j.view);
  g.clearColor(0,0,0,0);g.clear(g.COLOR_BUFFER_BIT);g.drawArrays(g.TRIANGLES,0,3);g.finish();
  o.drawImage(c,k%j.columns*j.w,Math.floor(k/j.columns)*j.h,j.w,j.h);await new Promise(r=>setTimeout(r,15))}
 if(g.isContextLost())throw j.path+' context lost';
 await fetch('/save?'+j.path,{method:'POST',body:out.toDataURL('image/webp',.9).split(',')[1]});g.getExtension('WEBGL_lose_context').loseContext()}
await fetch('/done',{method:'POST'})})().catch(e=>fetch('/error',{method:'POST',body:String(e.message||e)}))</script>"""


def main():
    import portraits
    wanted = {p: o for p, o in objects.items() if portraits.original(p) and (not sys.argv[2:] or any(n in p for n in sys.argv[2:]))}
    done, errors = threading.Event(), []

    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def reply(self, body=b""):
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            self.reply({"/jobs": json.dumps([dict(path=p, **o) for p, o in wanted.items()]).encode(), "/glsl": (HERE / "render3d.glsl").read_bytes()}.get(self.path, PAGE.encode()))

        def do_POST(self):
            body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
            if self.path.startswith("/save?") and self.path[6:] in wanted:
                out = ROOT / self.path[6:]
                out.parent.mkdir(parents=True, exist_ok=True)
                out.write_bytes(base64.b64decode(body))
                print(self.path[6:], len(body) * 3 // 4096, "KB", flush=True)
            elif self.path == "/error":
                errors.append(body.decode())
            self.reply()
            if self.path in ("/done", "/error"):
                done.set()

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    profile = tempfile.mkdtemp()
    p = subprocess.Popen([sys.argv[1], "--headless=new", "--no-first-run", f"--user-data-dir={profile}", f"http://127.0.0.1:{server.server_port}/"], stderr=subprocess.DEVNULL)
    ok = done.wait(360)
    p.terminate()
    p.wait(45)
    shutil.rmtree(profile, ignore_errors=True)
    if errors or not ok:
        sys.exit(f"rendering failed: {errors[0] if errors else 'timeout'}")


if __name__ == "__main__":
    main()
