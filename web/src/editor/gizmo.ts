// Move / turn / scale handles for the selected static object (round 2 of the world editor feature plan,
// `notes/editor-tools.md`): three.js's TransformControls on a proxy object at the object's placement. The page maps
// the proxy back to a draft placement on every change; Save sends it like the fields do (`object_edit`).
//
// Space: three.js position (x, y, -z) of the game's (x, y, z). The rotation: `worldMatrixThree` is
// yawPitchRoll(-angle, -pitch, +roll) in LH (row vectors: Rz(roll) * Rx(pitch) * Ry(yaw)), mirrored in z. As column
// matrices that is Ry(-angle) * Rx(-pitch) * Rz(roll) in LH numbers, and the mirror flips the turns about x and y:
// Ry(angle) * Rx(pitch) * Rz(roll), i.e. three.js's Euler (pitch, angle, roll) in order 'YXZ'. So the proxy carries
// the record's three angles as they are, and turning shows all three rings (yaw, pitch, roll; 2026-12-06). The
// renderer draws only its pass layers, so every handle mesh also gets `LAYER.translucent` (layer 0 stays for the
// handles' own picking).

import { Euler, Object3D, type PerspectiveCamera, type Scene } from 'three';
import { TransformControls } from 'three/examples/jsm/controls/TransformControls.js';
import { LAYER } from '../render/layers';

export type GizmoMode = 'off' | 'move' | 'turn' | 'scale';

export interface GizmoPlacement {
  pos: [number, number, number];
  /** Yaw, pitch and roll in degrees, as the record stores them. */
  angle: number;
  pitch: number;
  roll: number;
  scale: [number, number, number];
}

/** A fresh placement of a stored object (a draft to edit). */
export function objPlacement(o: {
  readonly pos: readonly [number, number, number];
  readonly angle: number;
  readonly pitch?: number;
  readonly roll?: number;
  readonly scale: readonly [number, number, number];
}): GizmoPlacement {
  return {
    pos: [...o.pos],
    angle: o.angle,
    pitch: o.pitch ?? 0,
    roll: o.roll ?? 0,
    scale: [...o.scale],
  };
}

const RAD = Math.PI / 180;
const r2 = (v: number): number => Math.round(v * 100) / 100;
const EULER = new Euler(0, 0, 0, 'YXZ');

export class ObjectGizmo {
  mode: GizmoMode = 'off';
  /** Axes that the move and scale handles leave alone. */
  readonly locks = { x: false, y: false, z: false };
  /** Scale all three axes together. */
  uniform = true;
  /** 1 m, 15 degrees, 0.1 scale steps. */
  snap = false;
  private readonly proxy = new Object3D();
  private readonly controls: TransformControls;
  private attached = false;
  private lastScale: [number, number, number] = [1, 1, 1];

  constructor(
    scene: Scene,
    camera: PerspectiveCamera,
    dom: HTMLElement,
    /** Called on every handle change with the new placement. */
    private readonly changed: (p: GizmoPlacement) => void,
    /** Called when a drag ends. */
    private readonly released: () => void,
  ) {
    this.controls = new TransformControls(camera, dom);
    this.controls.setSpace('world');
    scene.add(this.proxy);
    const helper = this.controls.getHelper();
    helper.traverse((o) => {
      o.layers.enable(LAYER.translucent);
    });
    scene.add(helper);
    this.controls.addEventListener('objectChange', () => {
      this.onChange();
    });
    this.controls.addEventListener('dragging-changed', (e) => {
      if (!(e as { value?: boolean }).value) this.released();
    });
    this.apply();
  }

  /** A handle is under the mouse or being dragged: the page's own mouse handling stays out. */
  get busy(): boolean {
    return this.attached && (this.controls.dragging || this.controls.axis !== null);
  }

  /** Puts the handles on a placement (or takes them away with null). */
  attach(p: GizmoPlacement | null): void {
    if (!p || this.mode === 'off') {
      if (this.attached) this.controls.detach();
      this.attached = false;
      return;
    }
    if (this.controls.dragging) return;
    this.proxy.position.set(p.pos[0], p.pos[1], -p.pos[2]);
    this.proxy.rotation.set(p.pitch * RAD, p.angle * RAD, p.roll * RAD, 'YXZ');
    this.proxy.scale.set(p.scale[0], p.scale[1], p.scale[2]);
    this.proxy.updateMatrixWorld();
    this.lastScale = [...p.scale];
    if (!this.attached) this.controls.attach(this.proxy);
    this.attached = true;
  }

  setMode(m: GizmoMode): void {
    this.mode = m;
    this.apply();
  }

  /** Applies the mode, the locks and the snap to the controls. */
  apply(): void {
    const c = this.controls;
    if (this.mode !== 'off')
      c.setMode(this.mode === 'move' ? 'translate' : this.mode === 'turn' ? 'rotate' : 'scale');
    // turning: all three rings (the locks are for moving and scaling)
    const turn = this.mode === 'turn';
    c.showX = turn || !this.locks.x;
    c.showY = turn || !this.locks.y;
    c.showZ = turn || !this.locks.z;
    c.setTranslationSnap(this.snap ? 1 : null);
    c.setRotationSnap(this.snap ? 15 * RAD : null);
    c.setScaleSnap(this.snap ? 0.1 : null);
    if (this.mode === 'off' && this.attached) {
      c.detach();
      this.attached = false;
    }
  }

  private onChange(): void {
    const p = this.proxy;
    let scale: [number, number, number] = [p.scale.x, p.scale.y, p.scale.z];
    if (this.uniform && this.mode === 'scale') {
      // the axis that moved most sets all three
      const d = scale.map((v, i) => Math.abs(v - (this.lastScale[i] ?? v)));
      const k = d.indexOf(Math.max(...d));
      const v = scale[k] ?? 1;
      scale = [v, v, v];
      p.scale.set(v, v, v);
    }
    scale = scale.map((v) => Math.max(0.01, r2(v))) as [number, number, number];
    this.lastScale = scale;
    // the three angles from the quaternion in the record's order (YXZ: the yaw keeps its full circle; the
    // pitch comes back within -90..90, the same turn written the other way)
    EULER.setFromQuaternion(p.quaternion, 'YXZ');
    const angle = (((EULER.y / RAD) % 360) + 360) % 360;
    const tidy = (v: number): number => {
      const d = r2(v);
      return Object.is(d, -0) ? 0 : d;
    };
    this.changed({
      pos: [r2(p.position.x), r2(p.position.y), r2(-p.position.z)],
      angle: r2(angle) % 360,
      pitch: tidy(EULER.x / RAD),
      roll: tidy(EULER.z / RAD),
      scale,
    });
  }

  /**
   * Updates the handles' pose for this frame: the renderer's scene has `matrixWorldAutoUpdate` off, and the helper
   * places and sizes its handles in its own `updateMatrixWorld` (from the camera). Call it after the frame's camera
   * update.
   */
  update(): void {
    if (!this.attached) return;
    this.proxy.updateMatrixWorld();
    this.controls.getHelper().updateMatrixWorld(true);
  }

  dispose(): void {
    this.controls.detach();
    this.controls.getHelper().removeFromParent();
    this.proxy.removeFromParent();
    this.controls.dispose();
  }
}
