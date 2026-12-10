// Ink outlines (custom graphics switch `RenderOptions.outlines`, `notes/graphics.md` part 2b): the other half of the
// "half cel" look next to the rim light. Inverted hull: after the opaque and blended model passes, every solid model
// mesh in view is drawn once more with an OUTLINE twin of its own material: back faces only, each vertex pushed out
// along its normal by a constant number of screen pixels (`uOutline`, fading out with distance), in near-black with
// the fog (`modelShader.ts`, `#ifdef OUTLINE`). The front faces of the model hide the hull except at its silhouette.
//
// Why a hull and not a screen-space edge pass: lines only on characters, monsters, NPCs and solid props; grass and
// leaves (alpha-tested), terrain, water, the sky and effects are never outlined, so nothing needs tuning away.
//
// Which meshes: a model material (`userData.key`, rigid or skinned) of the opaque queue, not alpha-tested, not blended,
// not unlit (light objects, self-illuminated parts). The twin shares the material's `uniforms` OBJECT, so the skin
// palette, the instance attributes, the wind sway and the shared environment are the material's own; it is made on
// first use and disposed with the material.

import {
  BackSide,
  FrontSide,
  GLSL3,
  NoBlending,
  RawShaderMaterial,
  type Material,
  type Mesh,
  type Object3D,
} from 'three';
import { det3x3, type ModelMaterial } from './gl/materials/MaterialFactory';
import { Geo, type MaterialKey } from './gl/materials/key';
import { LAYER } from './layers';
import type { PassContext, RenderPass } from './passes';

/** The layer only this pass draws: an eligible mesh moves into it for the outline draw and back. */
export const OUTLINE_LAYER = 8;

/** The line width in pixels of a 1080-pixel-high frame (scaled with the frame height, at least 1). */
export const OUTLINE_WIDTH_1080 = 1.6;

/** `true` for a key whose blocks get an outline. */
export function outlined(key: MaterialKey): boolean {
  return (
    (key.geo === Geo.Rigid || key.geo === Geo.Skinned) &&
    key.queue === 'opaque' &&
    key.blend === 'none' &&
    !key.alphaTest &&
    !key.unlit &&
    !key.nightOnly
  );
}

const OPAQUE_MASK = 1 << LAYER.opaque;
const OUTLINE_MASK = 1 << OUTLINE_LAYER;

export class OutlinePass implements RenderPass {
  readonly name = 'outlines' as const;
  enabled = true;
  readonly #twins = new WeakMap<Material, RawShaderMaterial>();
  readonly #meshes: Mesh[] = [];
  readonly #saved: { mask: number; material: Material | Material[] }[] = [];
  /** Meshes outlined in the last frame (probe). */
  count = 0;

  render(ctx: PassContext): void {
    this.count = 0;
    if (ctx.options.outlineMode === 0) return;
    const meshes = this.#meshes;
    meshes.length = 0;
    ctx.scene.traverseVisible((o: Object3D) => {
      // `isMesh` is typed `true` on Mesh, so read it as an optional flag of any object
      const mesh = o as Mesh;
      if (!(o as { isMesh?: boolean }).isMesh || (mesh.layers.mask & OPAQUE_MASK) === 0) return;
      const m = mesh.material as ModelMaterial | ModelMaterial[];
      if (Array.isArray(m)) return;
      const key = m.userData.key as MaterialKey | undefined;
      if (key && outlined(key)) meshes.push(mesh);
    });
    if (meshes.length === 0) return;
    const saved = this.#saved;
    saved.length = 0;
    for (const mesh of meshes) {
      saved.push({ mask: mesh.layers.mask, material: mesh.material });
      mesh.layers.mask = OUTLINE_MASK;
      mesh.material = this.#twin(mesh.material as ModelMaterial);
    }
    ctx.device.renderLayer(ctx.scene, ctx.camera.camera, OUTLINE_LAYER, false);
    meshes.forEach((mesh, i) => {
      const s = saved[i];
      if (!s) return;
      mesh.layers.mask = s.mask;
      mesh.material = s.material;
    });
    this.count = meshes.length;
  }

  #twin(m: ModelMaterial): RawShaderMaterial {
    let t = this.#twins.get(m);
    if (t) return t;
    const key = m.userData.key;
    t = new RawShaderMaterial({
      name: `${m.name}#outline`,
      glslVersion: GLSL3,
      vertexShader: m.vertexShader,
      fragmentShader: m.fragmentShader,
      uniforms: m.uniforms,
      defines: { ...m.defines, OUTLINE: 1 },
      side: BackSide,
      blending: NoBlending,
      transparent: false,
      depthTest: true,
      depthWrite: true,
    });
    // the hull is the BACK faces; a mirrored mesh (negative determinant) flips the winding like the model itself does
    // (`MaterialFactory`); instanced draws keep their own matrices, so the identity mesh matrix decides nothing there
    if (!key.instanced) {
      const twin = t;
      twin.onBeforeRender = (_r, _s, _c, _g, object: Object3D) => {
        twin.side = det3x3(object.matrixWorld) < 0 ? FrontSide : BackSide;
      };
    }
    const twin = t;
    m.addEventListener('dispose', () => {
      twin.dispose();
    });
    this.#twins.set(m, t);
    return t;
  }
}
