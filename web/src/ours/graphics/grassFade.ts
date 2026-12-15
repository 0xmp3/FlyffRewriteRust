// Ours, not upstream's: the edge fade of our grass clumps (grass.ts), in the model shader (modelPatch.ts). A leaf module (imports nothing):
// the model patch reads it while the modules load, and grass.ts sets it.
//
// The clumps shrink away over the last third of their range, measured from the LIVE centre (the point the camera looks at, every frame),
// not from the centre of the last re-place, which moves in 4 m steps: baked per clump on the CPU, the whole edge ring jumped a step and
// new clumps appeared at once at ~12 % size (B38). Our clump draws mark their sway attribute with class 3 (a plant that fades); upstream's
// own placements of the same models (class 2 or none) never fade.

/** x, y = the centre (THREE x, z), z = the range in metres (0 = no fade). */
export const clumpFadeUniforms = {
  uOursClumpFade: { value: [0, 0, 0, 0] as [number, number, number, number] },
};

export const CLUMP_FADE_DECL_GLSL = /* glsl */ `#ifdef INSTANCED
uniform vec4 uOursClumpFade; // ours: our grass clumps' edge fade (grassFade.ts)
#endif
`;

/** Before the sway: shrinks the clump towards its foot (`aOursSway.yzw`, the model's origin in the object's coordinates). */
export const CLUMP_FADE_GLSL = /* glsl */ `#ifdef INSTANCED
  if (aOursSway.x > 2.5 && uOursClumpFade.z > 0.0) {
    // ours: our grass clumps shrink away towards the edge of their range, from the live centre (grassFade.ts, B38)
    vec3 oursFoot = mat3(aInst0.xyz, aInst1.xyz, aInst2.xyz) * aOursSway.yzw + vec3(aInst0.w, aInst1.w, aInst2.w);
    float oursDn = length(oursFoot.xz - uOursClumpFade.xy) / uOursClumpFade.z;
    float oursK = 1.0 - pow(clamp((oursDn - 0.66) / 0.34, 0.0, 1.0), 1.5);
    pos = oursFoot + (pos - oursFoot) * oursK;
  }
#endif
`;
