// The navigator (ATools' `CNavigator`, `WorldEditor/Navigator.cpp`): a small map of the whole world in a corner of the
// page. ATools draws a grid of lands (dark = a land file, light = none) with the camera as a blue dot, and a double
// click puts the camera there. Ours draws the game's own land minimaps (`<folder>XX-ZZ.dds`, as the game's navigator
// does, `features/navigator`), grey for a land without one, the continents' outlines, the camera with its view
// direction and reach; a click or a drag moves the camera, the wheel zooms the map (it then follows the camera).
//
// The minimaps come from the editor program (`/editor-file/`), so a minimap in the editor layer is what shows. They are
// drawn once into one map canvas per world (a few pixels per land), so a big world costs one bitmap, not a tile cache.

import { ddsToPixelImage } from '../ui/skin/ddsImage';
import { landPath } from '../render/world/ports';
import type { WorldRenderDesc } from '../render/types';
import type { WorkerPool } from '../workers/pool';
import { Prio } from '../workers/priority';
import { el } from './dom';

/** The navigator's longer side in CSS pixels. */
const SIZE = 220;
/** The map canvas aims at this many pixels on its longer side (then 8 to 64 per land). */
const MAP_TARGET = 1600;
/** At most this many minimaps load at once. */
const MAX_LOADING = 4;
const ZOOMS = [1, 2, 4, 8] as const;

const NO_LAND = '#14181e';
const LAND = '#3b424c';

export interface NavCamera {
  readonly x: number;
  readonly z: number;
  /** Degrees; 0 looks north (+z), 90 east (+x). */
  readonly yaw: number;
  readonly dist: number;
}

interface NavWorld {
  readonly folder: string;
  readonly landsW: number;
  readonly landsH: number;
  /** Metres per land. */
  readonly span: number;
  readonly present: ReadonlySet<number>;
}

/** The minimap file of land `(lx, lz)`: the `.lnd` name with `.dds` (`features/navigator/tiles.ts`). */
export function minimapPath(folder: string, lx: number, lz: number): string {
  return landPath(folder, lx, lz).replace(/\.lnd$/i, '.dds');
}

export class EditorNavigator {
  readonly root: HTMLElement;
  private readonly canvas = el('canvas', { class: 'nav-map' });
  private readonly info = el('span', { class: 'meta' });
  private readonly map = document.createElement('canvas');
  private world: NavWorld | null = null;
  /** Pixels per land in `map`. */
  private landPx = 8;
  private gen = 0;
  private queue: number[] = [];
  private loading = 0;
  private loaded = 0;
  private missing = 0;
  private continents: { name: string; points: [number, number][] }[] = [];
  private zoom: (typeof ZOOMS)[number] = 1;
  private collapsed = false;
  private dirty = true;
  private last = '';
  private cam: NavCamera = { x: 0, z: 0, yaw: 0, dist: 90 };
  private dragging = false;
  /** The map's box while a drag runs: it holds still under the mouse instead of following the camera. */
  private frozen: ReturnType<EditorNavigator['viewBox']> = null;

  constructor(
    private readonly pool: WorkerPool | null,
    private readonly profile: string,
    private readonly onJump: (x: number, z: number) => void,
    private readonly loadContinents: (
      worldId: number,
    ) => Promise<{ name: string; vertices: [number, number, number][] }[]>,
  ) {
    const toggle = el(
      'button',
      { class: 'nav-toggle', title: 'Show / hide the navigator (N)' },
      '-',
    );
    toggle.addEventListener('click', () => {
      this.setCollapsed(!this.collapsed);
    });
    this.root = el(
      'div',
      { class: 'navigator' },
      el('div', { class: 'nav-head' }, el('b', {}, 'Navigator'), this.info, toggle),
      this.canvas,
    );
    this.canvas.title = 'Click or drag: move the camera there. Wheel: zoom the map.';
    this.canvas.addEventListener('mousedown', (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation();
      this.dragging = true;
      this.frozen = this.viewBox();
      this.jumpAt(e);
    });
    window.addEventListener('mousemove', (e) => {
      if (this.dragging) this.jumpAt(e);
    });
    window.addEventListener('mouseup', () => {
      if (!this.dragging) return;
      this.dragging = false;
      this.frozen = null;
      this.dirty = true;
    });
    this.canvas.addEventListener(
      'wheel',
      (e) => {
        e.preventDefault();
        e.stopPropagation();
        const i = ZOOMS.indexOf(this.zoom) + (e.deltaY > 0 ? -1 : 1);
        this.zoom = ZOOMS[Math.min(ZOOMS.length - 1, Math.max(0, i))] ?? 1;
        this.dirty = true;
        this.updateInfo();
      },
      { passive: false },
    );
  }

  setCollapsed(on: boolean): void {
    this.collapsed = on;
    this.root.classList.toggle('collapsed', on);
    const b = this.root.querySelector('.nav-toggle');
    if (b) b.textContent = on ? '+' : '-';
    this.dirty = true;
  }

  get isCollapsed(): boolean {
    return this.collapsed;
  }

  /** A new world: the map starts over and every minimap of its lands loads, nearest to `near` first. */
  setWorld(worldId: number, desc: WorldRenderDesc, near: [number, number]): void {
    this.gen++;
    this.frozen = null;
    this.zoom = 1;
    const span = 128 * desc.mpu;
    const w: NavWorld = {
      folder: desc.folder,
      landsW: desc.landsW,
      landsH: desc.landsH,
      span,
      present: new Set(desc.present),
    };
    this.world = w;
    this.landPx = Math.min(
      64,
      Math.max(8, Math.floor(MAP_TARGET / Math.max(w.landsW, w.landsH, 1))),
    );
    this.map.width = w.landsW * this.landPx;
    this.map.height = w.landsH * this.landPx;
    const g = this.map.getContext('2d');
    if (g) {
      g.fillStyle = NO_LAND;
      g.fillRect(0, 0, this.map.width, this.map.height);
      g.fillStyle = LAND;
      for (const i of w.present) {
        const lx = i % w.landsW;
        const lz = Math.floor(i / w.landsW);
        g.fillRect(lx * this.landPx, (w.landsH - 1 - lz) * this.landPx, this.landPx, this.landPx);
      }
    }
    // nearest first
    const [nx, nz] = [near[0] / span, near[1] / span];
    this.queue = [...w.present].sort((a, b) => {
      const da = (a % w.landsW) + 0.5 - nx;
      const ea = Math.floor(a / w.landsW) + 0.5 - nz;
      const db = (b % w.landsW) + 0.5 - nx;
      const eb = Math.floor(b / w.landsW) + 0.5 - nz;
      return da * da + ea * ea - (db * db + eb * eb);
    });
    this.loading = 0;
    this.loaded = 0;
    this.missing = 0;
    this.continents = desc.continents.map((c) => ({
      name: c.name,
      points: c.vertices.map((v) => [v[0], v[2]] as [number, number]),
    }));
    this.dirty = true;
    this.pump();
    this.refreshContinents(worldId);
  }

  /** Reads the continents again (after a save or an undo: the editor layer's `.wld.cnt`). */
  refreshContinents(worldId: number): void {
    const gen = this.gen;
    this.loadContinents(worldId).then(
      (list) => {
        if (gen !== this.gen) return;
        this.continents = list.map((c) => ({
          name: c.name,
          points: c.vertices.map((v) => [v[0], v[2]] as [number, number]),
        }));
        this.dirty = true;
      },
      () => {
        // keep the client data's outlines
      },
    );
  }

  /** Counters for the browser checks. */
  stats(): { lands: number; loaded: number; missing: number; queued: number; zoom: number } {
    return {
      lands: this.world?.present.size ?? 0,
      loaded: this.loaded,
      missing: this.missing,
      queued: this.queue.length + this.loading,
      zoom: this.zoom,
    };
  }

  private pump(): void {
    const w = this.world;
    if (!w) return;
    while (this.loading < MAX_LOADING && this.queue.length > 0) {
      const i = this.queue.shift();
      if (i === undefined) break;
      this.loading++;
      const gen = this.gen;
      const lx = i % w.landsW;
      const lz = Math.floor(i / w.landsW);
      void this.loadTile(w.folder, lx, lz)
        .then((img) => {
          if (gen !== this.gen) return;
          if (!img) {
            this.missing++;
            return;
          }
          this.loaded++;
          const g = this.map.getContext('2d');
          if (!g) return;
          g.imageSmoothingQuality = 'high';
          g.drawImage(
            img,
            lx * this.landPx,
            (w.landsH - 1 - lz) * this.landPx,
            this.landPx,
            this.landPx,
          );
          this.dirty = true;
        })
        .catch(() => {
          if (gen === this.gen) this.missing++;
        })
        .finally(() => {
          if (gen !== this.gen) return;
          this.loading--;
          this.updateInfo();
          this.pump();
        });
    }
    this.updateInfo();
  }

  private updateInfo(): void {
    const left = this.queue.length + this.loading;
    this.info.textContent =
      left > 0 ? `${String(left)} lands loading` : `zoom ${String(this.zoom)}x`;
  }

  private async loadTile(
    folder: string,
    lx: number,
    lz: number,
  ): Promise<HTMLCanvasElement | null> {
    const path = minimapPath(folder, lx, lz);
    const res = await fetch(`/editor-file/${path}?profile=${this.profile}`, { cache: 'no-store' });
    // 204: the land has no minimap
    if (!res.ok || res.status === 204) return null;
    const bytes = await res.arrayBuffer();
    if (!this.pool) return null;
    const r = await this.pool.submit({ kind: 'dds_bc', bytes, prio: Prio.Prefetch }).promise;
    if (!r.blob) return null;
    const img = ddsToPixelImage({ meta: r.meta, blob: new Uint8Array(r.blob) });
    if (!img) return null;
    const c = document.createElement('canvas');
    c.width = img.width;
    c.height = img.height;
    const g = c.getContext('2d');
    if (!g) return null;
    g.putImageData(
      new ImageData(img.data as Uint8ClampedArray<ArrayBuffer>, img.width, img.height),
      0,
      0,
    );
    return c;
  }

  /** The part of the world shown: `[x0, zTop, metres per CSS pixel]`, and the canvas size. */
  private viewBox(): { x0: number; zTop: number; mpp: number; w: number; h: number } | null {
    if (this.frozen) return this.frozen;
    const wd = this.world;
    if (!wd) return null;
    const ww = wd.landsW * wd.span;
    const wh = wd.landsH * wd.span;
    const fit = SIZE / Math.max(ww, wh, 1);
    const w = Math.max(40, Math.round(ww * fit));
    const h = Math.max(40, Math.round(wh * fit));
    const mpp = 1 / (fit * this.zoom);
    // zoomed: centred on the camera, kept inside the world
    const vw = w * mpp;
    const vh = h * mpp;
    const x0 = Math.min(Math.max(0, this.cam.x - vw / 2), Math.max(0, ww - vw));
    const zTop = Math.max(Math.min(wh, this.cam.z + vh / 2), Math.min(wh, vh));
    return { x0, zTop, mpp, w, h };
  }

  private jumpAt(e: MouseEvent): void {
    const v = this.viewBox();
    const wd = this.world;
    if (!v || !wd) return;
    const r = this.canvas.getBoundingClientRect();
    const px = Math.min(v.w, Math.max(0, e.clientX - r.left));
    const py = Math.min(v.h, Math.max(0, e.clientY - r.top));
    const x = Math.min(wd.landsW * wd.span - 1, Math.max(1, v.x0 + px * v.mpp));
    const z = Math.min(wd.landsH * wd.span - 1, Math.max(1, v.zTop - py * v.mpp));
    this.onJump(x, z);
  }

  /** Draws the navigator when something changed (call once per frame). */
  draw(cam: NavCamera): void {
    if (this.collapsed || !this.world) return;
    const key = `${cam.x.toFixed(1)} ${cam.z.toFixed(1)} ${cam.yaw.toFixed(1)} ${cam.dist.toFixed(0)}`;
    if (!this.dirty && key === this.last) return;
    this.dirty = false;
    this.last = key;
    this.cam = cam;
    const v = this.viewBox();
    if (!v) return;
    const dpr = window.devicePixelRatio || 1;
    if (
      this.canvas.width !== Math.round(v.w * dpr) ||
      this.canvas.height !== Math.round(v.h * dpr)
    ) {
      this.canvas.width = Math.round(v.w * dpr);
      this.canvas.height = Math.round(v.h * dpr);
      this.canvas.style.width = `${String(v.w)}px`;
      this.canvas.style.height = `${String(v.h)}px`;
    }
    const g = this.canvas.getContext('2d');
    if (!g) return;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.fillStyle = NO_LAND;
    g.fillRect(0, 0, v.w, v.h);
    // the map canvas: one land = landPx pixels = span metres
    const wd = this.world;
    const k = this.landPx / wd.span;
    const mapH = wd.landsH * wd.span;
    g.imageSmoothingEnabled = true;
    g.drawImage(
      this.map,
      v.x0 * k,
      (mapH - v.zTop) * k,
      v.w * v.mpp * k,
      v.h * v.mpp * k,
      0,
      0,
      v.w,
      v.h,
    );
    const sx = (x: number): number => (x - v.x0) / v.mpp;
    const sy = (z: number): number => (v.zTop - z) / v.mpp;
    // the land grid when zoomed in far enough to read it
    if (wd.span / v.mpp >= 12) {
      g.strokeStyle = 'rgb(255 255 255 / 10%)';
      g.lineWidth = 1;
      g.beginPath();
      for (let lx = 0; lx <= wd.landsW; lx++) {
        const x = Math.round(sx(lx * wd.span)) + 0.5;
        g.moveTo(x, 0);
        g.lineTo(x, v.h);
      }
      for (let lz = 0; lz <= wd.landsH; lz++) {
        const y = Math.round(sy(lz * wd.span)) + 0.5;
        g.moveTo(0, y);
        g.lineTo(v.w, y);
      }
      g.stroke();
    }
    // the continents
    g.lineWidth = 1.5;
    g.strokeStyle = 'rgb(255 214 110 / 85%)';
    g.font = '10px system-ui, sans-serif';
    g.fillStyle = 'rgb(255 230 160 / 90%)';
    for (const c of this.continents) {
      if (c.points.length < 2) continue;
      g.beginPath();
      c.points.forEach(([x, z], i) => {
        if (i === 0) g.moveTo(sx(x), sy(z));
        else g.lineTo(sx(x), sy(z));
      });
      g.closePath();
      g.stroke();
      if (this.zoom >= 2 && c.name) {
        const cx = c.points.reduce((s, p) => s + p[0], 0) / c.points.length;
        const cz = c.points.reduce((s, p) => s + p[1], 0) / c.points.length;
        g.fillText(c.name, sx(cx) + 3, sy(cz));
      }
    }
    // the camera: its reach, the view direction, the point looked at
    const cx = sx(cam.x);
    const cy = sy(cam.z);
    const yr = (cam.yaw * Math.PI) / 180;
    const reach = Math.max(4, (cam.dist * 1.5) / v.mpp);
    g.fillStyle = 'rgb(90 170 255 / 22%)';
    g.strokeStyle = 'rgb(120 190 255 / 90%)';
    g.lineWidth = 1;
    g.beginPath();
    g.moveTo(cx, cy);
    // screen y grows to the south: north (+z) is -y
    g.arc(cx, cy, reach, -Math.PI / 2 + yr - 0.6, -Math.PI / 2 + yr + 0.6);
    g.closePath();
    g.fill();
    g.stroke();
    g.fillStyle = '#4da3ff';
    g.strokeStyle = '#fff';
    g.beginPath();
    g.arc(cx, cy, 3, 0, Math.PI * 2);
    g.fill();
    g.stroke();
  }
}
