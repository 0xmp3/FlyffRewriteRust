// Ours: the "Smooth cut-out edges" switch uniform (`uOursA2C`), in a module of its own that imports nothing: modelPatch.ts (imported
// by upstream's material code) owns the patch, and our mirrors (water.ts, imported back through the weather modules) turn the softened
// test off around their single-sample passes without importing modelPatch (an import cycle broke the boot, 2026-12-15).

export const a2cUniform = { value: 0 };

/**
 * Runs `fn` with the softened cut-out test off (review 2026-12-15): our mirrors draw into single-sample targets, where alpha to
 * coverage does nothing and the softened test only makes leaves fatter and writes partial alpha into the mirror's mask.
 */
export function withoutCoverage<T>(fn: () => T): T {
  const was = a2cUniform.value;
  a2cUniform.value = 0;
  try {
    return fn();
  } finally {
    a2cUniform.value = was;
  }
}
