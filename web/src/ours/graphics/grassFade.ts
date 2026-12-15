// Ours, not upstream's: the edge of our grass clumps (grass.ts), in the model shader (modelPatch.ts). A leaf module (imports nothing):
// the model patch reads it while the modules load, and grass.ts sets it.
//
// The clumps DISSOLVE in over the outer part of their range (a screen-door dither, as Object range's edge fade), measured from the LIVE
// centre (the point the camera looks at, every frame). History: a shrink baked per clump on the CPU at each 4 m re-place popped a whole
// ring at ~12 % size (B38); a shrink from the live centre then made the clumps visibly grow in front of the player while walking, clear at
// a high Grass height (B58, the user). A dissolve keeps every clump at its size. Our clump draws mark their sway attribute with class 3
// (a plant whose edge dissolves); upstream's own placements of the same models (class 2 or none) never do.

/** x, y = the centre (THREE x, z), z = the range in metres (0 = no fade). */
export const clumpFadeUniforms = {
  uOursClumpFade: { value: [0, 0, 0, 0] as [number, number, number, number] },
};

/** The dissolve band: from this share of the range out to the range. */
export const CLUMP_FADE_START = 0.7;

export const CLUMP_FADE_DECL_GLSL = /* glsl */ `#ifdef INSTANCED
uniform vec4 uOursClumpFade; // ours: our grass clumps' edge (grassFade.ts)
out float vOursClumpKeep;
#endif
`;

/** Vertex, before the sway: how much of the clump stays (1 = all), from its foot's distance to the live centre. */
export const CLUMP_FADE_GLSL = /* glsl */ `#ifdef INSTANCED
  vOursClumpKeep = 1.0;
  if (aOursSway.x > 2.5 && uOursClumpFade.z > 0.0) {
    // ours: our grass clumps dissolve in over the edge of their range, from the live centre (grassFade.ts, B38 / B58)
    vec3 oursFoot = mat3(aInst0.xyz, aInst1.xyz, aInst2.xyz) * aOursSway.yzw + vec3(aInst0.w, aInst1.w, aInst2.w);
    float oursDn = length(oursFoot.xz - uOursClumpFade.xy) / uOursClumpFade.z;
    vOursClumpKeep = 1.0 - smoothstep(${CLUMP_FADE_START.toFixed(2)}, 1.0, oursDn);
    // past the edge (the outer ring of the placed disc): nothing to draw, the clump collapses to its foot
    if (vOursClumpKeep <= 0.0) pos = oursFoot;
  }
#endif
`;

/** Fragment declarations (after upstream's caster switch). */
export const CLUMP_FADE_FRAG_DECL_GLSL = /* glsl */ `#ifdef INSTANCED
in float vOursClumpKeep; // ours: grassFade.ts
#endif
`;

/** Fragment, before the output: drop a share of the pixels (interleaved gradient noise); a shadow caster cuts at half. */
export const CLUMP_FADE_FRAG_GLSL = /* glsl */ `#ifdef INSTANCED
  if (vOursClumpKeep < 1.0) {
    // ours: our grass clumps' edge dissolve (grassFade.ts)
    float oursCn = uCaster > 0.5 ? 0.5 : fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
    if (oursCn >= vOursClumpKeep) discard;
  }
#endif
`;
