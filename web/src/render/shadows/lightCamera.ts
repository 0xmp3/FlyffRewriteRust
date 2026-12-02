// The light camera and the receiver texture matrix of the projected shadow map (Plan/41 section 13.2, WP-REND-30;
// World3D.cpp:1424-1540 `RenderShadowMap`, ModelGlobal.cpp:290-330 `SetStateShadowMap`). Pure, left-handed, row vectors (`d3dx.ts`).
//
//   dir        = normalize(0.5, 1, -0.5)                             the light's direction (towards the "sun" above the scene)
//   distLight  = 20 + (distCamera - 4) * 5.375                       not clamped, as the original
//   camXZ      = (eye.x, player.y, eye.z)
//   lookAt     = player + 1.5 * (player - camXZ)
//   lightPos   = lookAt - dir * distLight                            BELOW the ground looking up along +dir (the C++ and the plan state it)
//   view       = lookAtLH(lightPos, lookAt, (0, 1, 0)),  proj = perspectiveFovLH(pi/4, 1, 0.5, 128)
//   T          = view * proj * S(0.5, -0.5, 1) * Translate(0.5, 0.5, 0)      applied to the WORLD position (row vector)
//
// The fixed-function unit divides the three texture coordinates by the THIRD one (`D3DTTFF_COUNT3 | D3DTTFF_PROJECTED`), which is
// the clip z, not w: `u = x' / z'`, `v = y' / z'` (KEEP-QUIRK; a point on the light axis at depth 22.54 gets u = 0.50935, not 0.5).
// FIX: a point whose divisor is not positive lies behind the light camera and gets no shadow (the unit showed mirrored garbage).
//
// The shader takes THREE-space world positions: `shaderMatrix` is `transpose(T) * diag(1, 1, -1, 1)` in column-major memory
// (the flat D3D array IS the transpose), i.e. the input z only is mirrored - the output z is the divisor and must not change.

import { lookAtLH, multiply, perspectiveFovLH, scaling, translation, type Mat4 } from '../d3dx';
import type { Vec3LH } from '../types';

/** `D3DXVec3Normalize(0.5, 1, -0.5)`. */
export const LIGHT_DIR: Vec3LH = (() => {
  const l = Math.hypot(0.5, 1, 0.5);
  return [0.5 / l, 1 / l, -0.5 / l];
})();

/** `D3DX_PI / 4`, 1, 0.5, 128. */
export const LIGHT_FOV = Math.PI / 4;
export const LIGHT_NEAR = 0.5;
export const LIGHT_FAR = 128;

/** Everything one frame needs of the light camera. */
export interface LightCameraState {
  /** `m_fDistCamera` of the active mover: the distance from the camera eye to him. */
  readonly distCamera: number;
  readonly distLight: number;
  readonly lookAt: Vec3LH;
  readonly lightPos: Vec3LH;
  /** `g_mViewLight` (D3D row-major). */
  readonly view: Mat4;
  /** `g_mShadowProj`. */
  readonly proj: Mat4;
  /** The receiver texture matrix `T` (D3D row-major, applied to LH world positions). */
  readonly texture: Mat4;
  /** `transpose(T) * diag(1, 1, -1, 1)`: the 16 floats the shader's `uShadowMatrix` takes (column-major, THREE-space input). */
  readonly shaderMatrix: Mat4;
}

const sub = (a: Vec3LH, b: Vec3LH): Vec3LH => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];

/** The light camera for the active mover at `player` (feet) seen from the camera `eye`. */
export function lightCameraOf(player: Vec3LH, eye: Vec3LH): LightCameraState {
  const distCamera = Math.hypot(player[0] - eye[0], player[1] - eye[1], player[2] - eye[2]);
  const distLight = 20 + (distCamera - 4) * 5.375;
  const camXZ: Vec3LH = [eye[0], player[1], eye[2]];
  const ahead = sub(player, camXZ);
  const lookAt: Vec3LH = [
    player[0] + ahead[0] * 1.5,
    player[1] + ahead[1] * 1.5,
    player[2] + ahead[2] * 1.5,
  ];
  const lightPos: Vec3LH = [
    lookAt[0] - LIGHT_DIR[0] * distLight,
    lookAt[1] - LIGHT_DIR[1] * distLight,
    lookAt[2] - LIGHT_DIR[2] * distLight,
  ];
  const view = lookAtLH(lightPos, lookAt, [0, 1, 0]);
  const proj = perspectiveFovLH(LIGHT_FOV, 1, LIGHT_NEAR, LIGHT_FAR);
  const texture = multiply(
    multiply(multiply(view, proj), scaling(0.5, -0.5, 1)),
    translation(0.5, 0.5, 0),
  );
  // the flat D3D array read column-major is the transpose; the input z (the third COLUMN of that matrix) is mirrored
  const shaderMatrix = texture.slice();
  for (const i of [8, 9, 10, 11]) shaderMatrix[i] = -(shaderMatrix[i] ?? 0);
  return { distCamera, distLight, lookAt, lightPos, view, proj, texture, shaderMatrix };
}

/** The projected texture coordinate of an LH world point: `(u, v)` in the D3D convention (`v = 0` is the top row), `divisor` = z'. */
export interface ShadowTexCoord {
  readonly u: number;
  readonly v: number;
  /** The third texture coordinate: the divisor of the projection. */
  readonly divisor: number;
  /** `false` when the divisor is not positive (behind the light camera): no shadow. */
  readonly valid: boolean;
}

/** `(p, 1) * T`, projected by its third component (`D3DTTFF_COUNT3 | PROJECTED`). */
export function shadowTexCoord(texture: readonly number[], p: Vec3LH): ShadowTexCoord {
  const t = (c: number): number =>
    p[0] * (texture[c] ?? 0) +
    p[1] * (texture[4 + c] ?? 0) +
    p[2] * (texture[8 + c] ?? 0) +
    (texture[12 + c] ?? 0);
  const x = t(0);
  const y = t(1);
  const z = t(2);
  if (!(z > 0)) return { u: Number.NaN, v: Number.NaN, divisor: z, valid: false };
  return { u: x / z, v: y / z, divisor: z, valid: true };
}

/** The same point through the shader's matrix with a THREE-space position: `(x', y', z')` before the divide. */
export function shaderTexCoord(
  shaderMatrix: readonly number[],
  pThree: readonly [number, number, number],
): [number, number, number] {
  // column-major: out_i = sum_j m[4 j + i] * p_j, with the translation column j = 3
  const m = (i: number): number =>
    (shaderMatrix[i] ?? 0) * pThree[0] +
    (shaderMatrix[4 + i] ?? 0) * pThree[1] +
    (shaderMatrix[8 + i] ?? 0) * pThree[2] +
    (shaderMatrix[12 + i] ?? 0);
  return [m(0), m(1), m(2)];
}
