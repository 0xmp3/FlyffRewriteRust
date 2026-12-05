// Move / turn / scale handles for the selected static object (round 2 of the world editor feature plan,
// `notes/editor-tools.md`): three.js's TransformControls on a proxy object at the object's placement. The page maps
// the proxy back to a draft placement on every change; Save sends it like the fields do (`object_edit`).
//
// Space: three.js position (x, y, -z) of the game's (x, y, z), and the yaw `angle` (degrees) is the proxy's
// rotation about Y in radians (`worldMatrixThree`: yawPitchRoll(-angle) in LH, mirrored in z, is RotationY(+angle)).
// Turning shows only the Y ring: the tools edit the yaw only (pitch and roll stay as stored). The renderer draws only
// its pass layers, so every handle mesh also gets `LAYER.translucent` (layer 0 stays for the handles' own picking).

import { Object3D, type PerspectiveCamera, type Scene } from 'three';
import { TransformControls } from 'three/examples/jsm/controls/TransformControls.js';
import { LAYER } from '../render/layers';

export type GizmoMode = 'off' | 'move' | 'turn' | 'scale';

export interface GizmoPlacement {
  pos: [number, number, number];
  angle: number;
  scale: [number, number, number];
}

const RAD = Math.PI / 180;
const r2 = (v: number): number => Math.round(v * 100) / 100;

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
    this.proxy.rotation.set(0, p.angle * RAD, 0);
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
    const turn = this.mode === 'turn';
    c.showX = !turn && !this.locks.x;
    c.showY = turn || !this.locks.y;
    c.showZ = !turn && !this.locks.z;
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
    // a pure Y turn: read it from the quaternion (the Euler y folds back past 90 degrees)
    const yaw = (2 * Math.atan2(p.quaternion.y, p.quaternion.w)) / RAD;
    const angle = ((yaw % 360) + 360) % 360;
    this.changed({
      pos: [r2(p.position.x), r2(p.position.y), r2(-p.position.z)],
      angle: r2(angle),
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
