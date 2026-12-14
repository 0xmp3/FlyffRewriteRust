// Ours, not upstream's: the sound of rain and storm wind (the user, 2026-12-15, after lightning: "we are sort of missing a rain sound").
// The game ships no ambient rain or wind loop, so the rain is generated (as many games do: rain is mostly shaped noise):
//
//   hiss      looping white noise, band-limited 500 Hz .. 7 kHz: the steady rush of rain on everything
//   body      the same noise low-passed at 350 Hz: the heavier roar of a downpour (grows faster than the hiss with the rain)
//   drops     a 4 s looping texture of short decaying ticks at random times and pitches, high-passed: the close patter
//   wind      in a storm: the game's PcSkillM-strongwind1.wav looped, slowed (0.55) and low-passed, its loudness swelling slowly
//             (gusts), following the weather's wind channel above the rain's own breeze
//
// Levels follow the weather channels every frame (state.ts: rain, wind), eased by the audio clock (0.6 s), so a shower fades in and
// out with the picture. On the game's SFX bus: its SFX volume, mute and hidden-tab policy apply. Built when first needed, stopped
// after 15 s of silence. Silent indoors and with Weather: Ours off (the channels are 0 there).
//
// The audio facade comes from thunder.ts (`oursAudio`, set at install).

import { soundFilePath } from '../../../audio/tables';
import { oursAudio } from './thunder';

const WIND_FILE = 'PcSkillM-strongwind1.wav';
const EASE_S = 0.6;
const STOP_AFTER_S = 15;
/** Full levels (gain) at rain 1 / wind 1. */
const HISS = 0.16;
const BODY = 0.12;
const DROPS = 0.1;
const WIND = 0.4;

interface Graph {
  readonly ctx: AudioContext;
  readonly sources: AudioScheduledSourceNode[];
  readonly hiss: GainNode;
  readonly body: GainNode;
  readonly drops: GainNode;
  readonly wind: GainNode;
  windSource: AudioBufferSourceNode | null;
}

let graph: Graph | null = null;
let silentSince = -1;
let windLoading = false;
let last = { hiss: 0, body: 0, drops: 0, wind: 0 };

function noiseBuffer(ctx: AudioContext, seconds: number): AudioBuffer {
  const n = Math.floor(ctx.sampleRate * seconds);
  const b = ctx.createBuffer(1, n, ctx.sampleRate);
  const d = b.getChannelData(0);
  let s = 0x1234567;
  for (let i = 0; i < n; i++) {
    s ^= s << 13;
    s ^= s >>> 17;
    s ^= s << 5;
    d[i] = ((s >>> 0) / 4294967296) * 2 - 1;
  }
  return b;
}

/** Short decaying ticks at random times: the patter of drops close by. */
function dropsBuffer(ctx: AudioContext, seconds: number): AudioBuffer {
  const sr = ctx.sampleRate;
  const n = Math.floor(sr * seconds);
  const b = ctx.createBuffer(1, n, sr);
  const d = b.getChannelData(0);
  let s = 0x7654321;
  const rnd = (): number => {
    s ^= s << 13;
    s ^= s >>> 17;
    s ^= s << 5;
    return (s >>> 0) / 4294967296;
  };
  const count = Math.floor(seconds * 55);
  for (let k = 0; k < count; k++) {
    const at = Math.floor(rnd() * n);
    const freq = 1800 + rnd() * 4200;
    const len = Math.floor(sr * (0.004 + rnd() * 0.012));
    const amp = 0.25 + rnd() * 0.75;
    for (let i = 0; i < len; i++) {
      const j = (at + i) % n;
      const env = Math.exp((-6 * i) / len);
      d[j] = (d[j] ?? 0) + amp * env * Math.sin((2 * Math.PI * freq * i) / sr);
    }
  }
  return b;
}

function build(ctx: AudioContext, bus: AudioNode): Graph {
  const noise = noiseBuffer(ctx, 3);
  const loop = (buf: AudioBuffer): AudioBufferSourceNode => {
    const src = ctx.createBufferSource();
    src.buffer = buf;
    src.loop = true;
    return src;
  };
  const gain = (): GainNode => {
    const g = ctx.createGain();
    g.gain.value = 0;
    g.connect(bus);
    return g;
  };
  const filter = (type: BiquadFilterType, f: number): BiquadFilterNode => {
    const b = ctx.createBiquadFilter();
    b.type = type;
    b.frequency.value = f;
    return b;
  };
  const hiss = gain();
  const body = gain();
  const drops = gain();
  const wind = gain();
  // hiss: noise -> high-pass 500 -> low-pass 7000
  const s1 = loop(noise);
  const hp = filter('highpass', 500);
  const lp = filter('lowpass', 7000);
  s1.connect(hp);
  hp.connect(lp);
  lp.connect(hiss);
  // body: the noise from another offset -> low-pass 350
  const s2 = loop(noise);
  const lp2 = filter('lowpass', 350);
  s2.connect(lp2);
  lp2.connect(body);
  // drops: the tick texture -> high-pass 1200
  const s3 = loop(dropsBuffer(ctx, 4));
  const hp3 = filter('highpass', 1200);
  s3.connect(hp3);
  hp3.connect(drops);
  const t = ctx.currentTime;
  s1.start(t);
  s2.start(t, 1.37);
  s3.start(t);
  return { ctx, sources: [s1, s2, s3], hiss, body, drops, wind, windSource: null };
}

function stop(g: Graph): void {
  for (const s of [...g.sources, ...(g.windSource ? [g.windSource] : [])]) {
    try {
      s.stop();
    } catch {
      // already stopped
    }
    s.disconnect();
  }
  for (const n of [g.hiss, g.body, g.drops, g.wind]) n.disconnect();
}

/** The storm wind's loop, once its buffer is loaded (the game's file through the audio cache). */
function startWind(g: Graph): void {
  if (g.windSource || windLoading) return;
  const cache = oursAudio()?.cache;
  const path = soundFilePath(WIND_FILE);
  if (!cache || !path) return;
  windLoading = true;
  void cache.get(path).then((buf) => {
    windLoading = false;
    if (!buf || graph !== g) return;
    const src = g.ctx.createBufferSource();
    src.buffer = buf as unknown as AudioBuffer;
    src.loop = true;
    src.playbackRate.value = 0.55;
    const lp = g.ctx.createBiquadFilter();
    lp.type = 'lowpass';
    lp.frequency.value = 900;
    src.connect(lp);
    lp.connect(g.wind);
    src.start();
    g.windSource = src;
  });
}

/** Every frame (rainMood.ts): the levels of the rain (channel 0..1.4) and the wind (0..1). */
export function stepRainAudio(rain: number, wind: number): void {
  const eng = oursAudio()?.engine;
  if (eng?.state !== 'running' || !eng.sfxBus || !eng.context) return;
  const ctx = eng.context as unknown as AudioContext;
  const now = ctx.currentTime;
  const r = Math.min(1.4, Math.max(0, rain));
  // the storm's wind above the breeze rain brings (the rain preset's wind is 0.35)
  const w = Math.min(1, Math.max(0, (wind - 0.35) / 0.65));
  const audible = r > 0.01 || w > 0.01;
  if (!audible) {
    if (graph && silentSince < 0) silentSince = now;
    if (graph && now - silentSince > STOP_AFTER_S) {
      stop(graph);
      graph = null;
      // a new graph starts from silence: its gains must be set again
      last = { hiss: 0, body: 0, drops: 0, wind: 0 };
    }
  } else {
    silentSince = -1;
    graph ??= build(ctx, eng.sfxBus as unknown as AudioNode);
  }
  const g = graph;
  if (!g) return;
  if (w > 0.01) startWind(g);
  // gusts: a slow swell on the wind (two incommensurate periods)
  const gust = 0.65 + 0.25 * Math.sin(now * 0.41) + 0.1 * Math.sin(now * 1.37);
  const target = {
    hiss: HISS * Math.min(1, r),
    body: BODY * r * r,
    drops: DROPS * Math.min(1, r),
    wind: WIND * w * gust,
  };
  for (const k of ['hiss', 'body', 'drops', 'wind'] as const) {
    if (Math.abs(target[k] - last[k]) > 0.001) {
      g[k].gain.setTargetAtTime(target[k], now, EASE_S);
      last[k] = target[k];
    }
  }
}

/** Probe. */
export function rainAudioDebug(): { playing: boolean; wind: boolean; levels: Record<string, number> } {
  const r = (x: number): number => Math.round(x * 1000) / 1000;
  return {
    playing: graph !== null,
    wind: graph?.windSource != null,
    levels: { hiss: r(last.hiss), body: r(last.body), drops: r(last.drops), wind: r(last.wind) },
  };
}

