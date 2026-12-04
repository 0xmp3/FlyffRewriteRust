// The editor page's camera: an orbit around a target on the ground (game coordinates, left-handed, y up). Right drag
// turns, middle drag or WASD / arrows pan, the wheel zooms. Produces the renderer's `CameraState` (`render/types.ts`); the
// renderer streams the terrain around `activePos`, which is the target here.
//
// The far plane of the renderer is 512 m (`render/camera.ts`), so the distance stays well inside it.

import type { CameraState, Vec3LH } from '../render/types';

export const MIN_DIST = 8;
export const MAX_DIST = 320;
const MIN_PITCH = 5;
const MAX_PITCH = 89;

export class OrbitCamera {
  /** The point looked at: x, y (ground), z. */
  target: [number, number, number];
  /** Degrees; 0 looks north (+z), 90 east (+x). */
  yaw = 0;
  /** Degrees above the horizon. */
  pitch = 45;
  dist = 90;

  constructor(x: number, y: number, z: number) {
    this.target = [x, y, z];
  }

  eye(): [number, number, number] {
    const yr = (this.yaw * Math.PI) / 180;
    const pr = (this.pitch * Math.PI) / 180;
    const h = Math.cos(pr) * this.dist;
    return [
      this.target[0] - Math.sin(yr) * h,
      this.target[1] + Math.sin(pr) * this.dist,
      this.target[2] - Math.cos(yr) * h,
    ];
  }

  state(): CameraState {
    const pos = this.eye() as Vec3LH;
    return {
      pos,
      lookAt: [this.target[0], this.target[1], this.target[2]],
      up: [0, 1, 0],
      fovDiv: 4,
      telescope: 0,
      yawDeg: this.yaw,
      mode: 'normal',
    };
  }

  rotate(dYaw: number, dPitch: number): void {
    this.yaw = (((this.yaw + dYaw) % 360) + 360) % 360;
    this.pitch = Math.min(MAX_PITCH, Math.max(MIN_PITCH, this.pitch + dPitch));
  }

  zoom(factor: number): void {
    this.dist = Math.min(MAX_DIST, Math.max(MIN_DIST, this.dist * factor));
  }

  /** Moves the target `right` metres to the right of the view and `forward` metres along it (on the ground plane). */
  pan(right: number, forward: number): void {
    const yr = (this.yaw * Math.PI) / 180;
    const fx = Math.sin(yr);
    const fz = Math.cos(yr);
    // left-handed, y up: the right of a view looking along (fx, fz) is (fz, -fx)
    this.target[0] += fx * forward + fz * right;
    this.target[2] += fz * forward - fx * right;
  }

  /** Puts the target on `(x, z)` (the height follows the ground on the next frame). */
  moveTo(x: number, z: number, y?: number): void {
    this.target = [x, y ?? this.target[1], z];
  }
}
