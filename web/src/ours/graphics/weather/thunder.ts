// Ours, not upstream's: the thunder of lightning.ts (plan step 3). The game ships no ambient thunder, so its storm skill sounds are
// reworked through Web Audio: played slower (deeper and longer: 0.65 near, 0.42 far), through a low-pass (2.4 kHz near, 450 Hz far:
// distance takes the crack away), quieter with distance, plus a second, later, quieter and duller copy for the rumble rolling after.
// On the game's SFX bus (its SFX volume and mute apply) and only while the audio engine runs and accepts SFX (not in a hidden tab).
//
// The audio facade comes from installOursGraphics (index.ts): `setThunderAudio(ctx.audio)`.

import type { Audio } from '../../../audio';
import type { AudioApi } from '../../../game/ports';
import { soundFilePath } from '../../../audio/tables';

/** The game's sounds used (Resource/Sound). */
const FILES = ['PcSkillM-Lgtstorm.wav', 'PcSkillD-Thunderstk.wav'] as const;
/** Distances (metres) mapped to near .. far. */
const NEAR = 180;
const FAR = 1600;

let audio: Audio | null = null;
let played = 0;
let failed = 0;

/** The game's audio facade (rainAudio.ts plays through it too); `null` before the install. */
export function oursAudio(): Audio | null {
  return audio;
}

export function setThunderAudio(a: AudioApi): void {
  // the context types its audio by the narrow facade; the page's real one is the full `Audio` (engine, cache), a stand-in is not
  audio = 'engine' in a && 'cache' in a ? (a as unknown as Audio) : null;
  // warm the buffers so the first thunder is not late (they load on demand otherwise)
  for (const f of FILES) {
    const p = soundFilePath(f);
    if (p) void audio?.cache?.get(p, 'prefetch');
  }
}

/** One thunder for a strike `dist` metres away (`rand` in [0, 1)). */
export function playThunder(dist: number, rand: () => number): void {
  const eng = audio?.engine;
  const cache = audio?.cache;
  if (!eng || !cache || eng.state !== 'running' || !eng.acceptSfx() || !eng.sfxBus) return;
  const file = FILES[Math.floor(rand() * FILES.length)] ?? FILES[0];
  const path = soundFilePath(file);
  if (!path) return;
  const far = Math.min(1, Math.max(0, (dist - NEAR) / (FAR - NEAR)));
  void cache.get(path).then((buf) => {
    // the engine's types are structural (fakes in its tests); at run time these are the page's own Web Audio objects
    const ctx = eng.context as unknown as AudioContext | null;
    const bus = eng.sfxBus as unknown as AudioNode | null;
    if (!buf || !ctx || !bus) {
      failed++;
      return;
    }
    const voice = (delay: number, rate: number, cutoff: number, gain: number): void => {
      const src = ctx.createBufferSource();
      src.buffer = buf as unknown as AudioBuffer;
      src.playbackRate.value = rate;
      const lp = ctx.createBiquadFilter();
      lp.type = 'lowpass';
      lp.frequency.value = cutoff;
      const g = ctx.createGain();
      g.gain.value = gain;
      src.connect(lp);
      lp.connect(g);
      g.connect(bus);
      src.start(ctx.currentTime + delay);
      src.onended = () => {
        src.disconnect();
        lp.disconnect();
        g.disconnect();
      };
    };
    const rate = 0.65 - 0.23 * far + (rand() - 0.5) * 0.06;
    const cutoff = 2400 * Math.pow(450 / 2400, far);
    const gain = 0.9 - 0.55 * far;
    voice(0, rate, cutoff, gain);
    voice(0.35 + rand() * 0.4, rate * 0.8, cutoff * 0.5, gain * 0.45);
    played++;
  });
}

/** Probe. */
export function thunderDebug(): { played: number; failed: number; ready: boolean } {
  return { played, failed, ready: audio?.engine?.state === 'running' };
}
