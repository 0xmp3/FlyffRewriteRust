// Ours, not upstream's: "Wet ground and puddles" in the shaders of the ground (terrainPatch.ts) and of the static models (modelPatch.ts:
// the plaza squares, bridges, roofs). No imports: both patches are imported by upstream's material code (see nightDark.ts).
//
// With the wetness w (rainState.ts, rising over a shower, drying slowly):
//   - surfaces darken (wet soil and stone absorb more light), upward faces most, walls less;
//   - a gloss: the sky's colour (the fog colour, which the rain's mood turns grey) at grazing angles, and the sun's or moon's glint;
//   - puddles on flat ground: a low-frequency noise in world space over a threshold that falls as w rises, so puddles start in the
//     same hollows and grow; dark under, a mirror of the sky on top, with a damp rim;
//   - while rain falls (uOursRain), rings of ripples in the puddles (and faintly on the wet ground) bend that mirror.
// The procedural detail fades out with distance (no shimmer); at w = 0 the colour is returned as it was (bit for bit).
//
// Needs POINT_LIGHT_GLSL (pointLights.ts) declared before it (oursPointGlint, uOursPLN): both patches include it first.
//
// The colour may be premultiplied by a coverage k (the ground's passes are composited premultiplied); every term is scaled by k,
// so the passes still compose exactly (the edit is affine in the colour).

export const WET_GLSL = /* glsl */ `
uniform float uOursWet;
uniform float uOursRain;
uniform float uOursRainTime;
uniform float uOursPudOn;
uniform sampler2D uOursPudRefl;
uniform mat4 uOursPudMatrix;
uniform float uOursPudH;
float oursWetHash(vec2 p) {
  p = fract(p * vec2(123.34, 456.21));
  p += dot(p, p + 45.32);
  return fract(p.x * p.y);
}
float oursWetNoise(vec2 p) {
  vec2 i = floor(p);
  vec2 f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  float a = oursWetHash(i);
  float b = oursWetHash(i + vec2(1.0, 0.0));
  float c = oursWetHash(i + vec2(0.0, 1.0));
  float d = oursWetHash(i + vec2(1.0, 1.0));
  return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}
// the slope of the ripple rings at p (metres): two offset grids of cells, one ring per cell growing and fading
vec2 oursRipples(vec2 p, float t) {
  vec2 acc = vec2(0.0);
  for (int k = 0; k < 2; k++) {
    vec2 q = p * 1.6 + float(k) * vec2(0.37, 0.71);
    vec2 cell = floor(q);
    vec2 f = fract(q) - 0.5;
    float h = oursWetHash(cell + float(k) * 19.7);
    vec2 c = (vec2(h, oursWetHash(cell.yx + 3.1)) - 0.5) * 0.5;
    float ph = fract(t * 1.1 + h);
    vec2 d = f - c;
    float dl = length(d);
    float x = (dl - ph * 0.42) * 22.0;
    float ring = x * exp(-x * x) * (1.0 - ph) * (1.0 - ph);
    acc += (dl > 1e-4 ? d / dl : vec2(0.0)) * ring;
  }
  return acc;
}
// c: the lit colour (premultiplied by k); wp: world position; n: world normal; eye: camera position; fog: the fog colour (the sky
// around); dif / ldir: the direct light and its travel direction; vis: how much of the sun reaches the point (our shadows, 1 = all);
// plant: 1 on trees and plants (wet, but no puddles: the user saw grass clumps in a puddle turn to grey mirror)
vec3 oursWet(vec3 c, float k, vec3 wp, vec3 n, vec3 eye, vec3 fog, vec3 dif, vec3 ldir, float vis, float plant) {
  if (uOursWet <= 0.0) return c;
  float w = uOursWet;
  float dist = length(eye - wp);
  float up = smoothstep(0.55, 0.95, n.y);
  float near = 1.0 - smoothstep(30.0, 70.0, dist);
  // puddles: two octaves of noise; the threshold falls as the world gets wetter (first puddles at w ~ 0.3, large at 1)
  float nz = oursWetNoise(wp.xz * 0.11) * 0.65 + oursWetNoise(wp.xz * 0.43 + 7.0) * 0.35;
  float th = 0.84 - 0.2 * smoothstep(0.25, 1.0, w);
  // flat enough for water to stand; wide, so the noise shapes the puddles (a narrow band makes smears along gentle creases)
  float flat_ = smoothstep(0.86, 0.95, n.y) * (1.0 - plant);
  float puddle = smoothstep(th, th + 0.07, nz) * flat_ * smoothstep(0.25, 0.45, w);
  float rim = smoothstep(th - 0.09, th + 0.02, nz) * flat_ * smoothstep(0.2, 0.4, w);
  // wet darkening (walls take less rain), more at a puddle's damp rim
  float wetDark = w * mix(0.45, 1.0, up);
  c *= 1.0 - 0.36 * wetDark - 0.12 * rim;
  // the surface normal: ripples in the puddles while it rains, faint on the wet ground
  vec3 v = normalize(eye - wp);
  vec3 nn = n;
  if (uOursRain > 0.0 && near > 0.0) {
    vec2 r = oursRipples(wp.xz, uOursRainTime) * uOursRain * near * (0.25 + 0.75 * puddle) * flat_;
    nn = normalize(n + vec3(r.x, 0.0, r.y) * 0.9);
  }
  float ndv = clamp(dot(nn, v), 0.0, 1.0);
  float fres = pow(1.0 - ndv, 5.0);
  // the puddle: its floor sinks to dark, the sky's mirror on top (stronger than physics: the game's camera looks down steeply). The
  // mirror reads a sky gradient along the reflected ray: the overcast zenith darker, the horizon the fog's colour, so a puddle seen
  // from above is dark and one far away shines; the ripples move the ray and so show as bright and dark rings.
  float horizon = pow(1.0 - ndv, 2.0);
  vec3 sky = fog * mix(0.5, 1.05, horizon);
  // the mirrored world (puddleReflect.ts) where the puddle lies at about the mirror's height; the ripples bend it
  if (uOursPudOn > 0.5 && puddle > 0.0) {
    float hk = 1.0 - smoothstep(0.25, 0.7, abs(wp.y - uOursPudH));
    if (hk > 0.0) {
      vec4 pr = uOursPudMatrix * vec4(wp, 1.0);
      vec4 r = textureLod(uOursPudRefl, pr.xy / pr.w + nn.xz * 0.05, 0.0);
      sky = mix(sky, r.rgb * 0.85, r.a * hk);
    }
  }
  float mirror = puddle * (0.4 + 0.55 * fres);
  c = c * (1.0 - puddle * 0.65) * (1.0 - mirror) + sky * mirror * k;
  // the wet gloss elsewhere: the sky at grazing angles
  c += fog * fres * 0.35 * wetDark * (1.0 - puddle) * k;
  // the glint of the sun or moon, tighter on the puddles
  vec3 h = normalize(v - ldir);
  float nh = max(dot(nn, h), 0.0);
  // only where the sun reaches (a review found glints in houses' shadows), and only from a light above the surface
  float spec = mix(pow(nh, 60.0) * 0.25 * wetDark, pow(nh, 400.0) * 2.5, puddle) * vis * step(0.0, dot(n, -ldir));
  c += min(dif, vec3(1.2)) * spec * k;
  // the night lights' glints (pointLights.ts): wet streets catch every lamp, the puddles most
  if (uOursPLN > 0.0) c += oursPointGlint(wp, nn, v) * (0.6 * wetDark + 1.6 * puddle) * k;
  return c;
}
`;
