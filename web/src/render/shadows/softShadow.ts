// The lookup of the projected shadow map shared by its two receivers (`modelShader.ts`, `terrain/splatMaterial.ts`), so the
// two cannot drift. The map is a COVERAGE map (casters drawn flat grey 192/255, `ShadowMap.ts`), not depth.
//
//   uSoftShadow = 0   the original: one linear tap, `c *= s` (a hard grey edge);
//   uSoftShadow = 1   custom (`RenderOptions.softShadows`, `notes/graphics.md` 2b): 9 taps 1.5 texels apart (the linear
//                     filter blends between them: a soft edge), and the shadow takes the colour of the hour's ambient light
//                     at the original's darkness (192/255 by luminance), mixed 70 % with the original grey.
//
// The including shader declares `uAmb` (vec3) and `uSoftShadow` (float) itself; the result multiplies the colour.

export const SHADOW_LOOKUP_GLSL = /* glsl */ `
vec3 shadowFactor(sampler2D map, vec2 uv) {
  if (uSoftShadow < 0.5) return vec3(textureLod(map, uv, 0.0).r);
  vec2 ts = 1.5 / vec2(textureSize(map, 0));
  float s = 0.0;
  for (int y = -1; y <= 1; y++) {
    for (int x = -1; x <= 1; x++) s += textureLod(map, uv + vec2(float(x), float(y)) * ts, 0.0).r;
  }
  s /= 9.0;
  const float G = 192.0 / 255.0;
  // 0 = lit, 1 = the full shadow
  float k = clamp((1.0 - s) / (1.0 - G), 0.0, 1.0);
  float l = dot(uAmb, vec3(0.299, 0.587, 0.114));
  vec3 tint = l > 0.001 ? min(uAmb * (G / l), vec3(1.0)) : vec3(G);
  return mix(vec3(1.0), mix(vec3(G), tint, 0.7), k);
}
`;
