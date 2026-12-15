// Ours, not upstream's: the depth of the frame from the game camera, at half resolution, for the upgrades that need it (ambient
// occlusion, bloom). Upstream's frame has no depth texture (a multisampled colour target with a depth renderbuffer), so right after
// our shadow map (the `shadowMap` pass hook) the opaque queue is drawn once more from the game camera in upstream's caster mode (his
// skinning, instancing and alpha test), and the ground (upstream's own terrain scene, depth only), into our own target: depth
// texture + a colour buffer that bloom reuses for its glow.
//
// Drawn only while an upgrade that needs it is on; released otherwise.

import {
  DepthTexture,
  GLSL3,
  RawShaderMaterial,
  LinearFilter,
  Matrix4,
  NearestFilter,
  NoColorSpace,
  UnsignedIntType,
  Vector2,
  WebGLRenderTarget,
} from 'three';
import { LAYER } from '../../render/layers';
import type { PassContext } from '../../render/passes';
import { terrainScenes } from './terrainRef';

/** The ground's depth-only material (its own splat shader would cost the whole layer blend for a depth). */
const groundDepth = new RawShaderMaterial({
  glslVersion: GLSL3,
  vertexShader: `precision highp float;
uniform mat4 modelViewMatrix;
uniform mat4 projectionMatrix;
in vec3 position;
void main() { gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`,
  fragmentShader: `precision highp float;
layout(location = 0) out highp vec4 o;
void main() { o = vec4(0.75); }`,
});

class ViewDepth {
  target: WebGLRenderTarget | null = null;
  readonly proj = new Matrix4();
  readonly invProj = new Matrix4();
  readonly size = new Vector2();
  /** Counts the drawn frames: a consumer remembers the last one it used. */
  frame = 0;
  /** Drawn this frame (viewPasses.ts clears it first): a kept target may be from another place or size (the cloud sea reads it). */
  fresh = false;
  calls = 0;

  release(): void {
    this.target?.depthTexture?.dispose();
    this.target?.dispose();
    this.target = null;
  }

  draw(ctx: PassContext, caster: { value: number } | null): WebGLRenderTarget {
    const w = Math.max(1, Math.ceil(ctx.device.bufferWidth / 2));
    const h = Math.max(1, Math.ceil(ctx.device.bufferHeight / 2));
    if (this.target?.width !== w || this.target.height !== h) {
      this.release();
      const depth = new DepthTexture(w, h, UnsignedIntType);
      depth.minFilter = NearestFilter;
      depth.magFilter = NearestFilter;
      this.target = new WebGLRenderTarget(w, h, {
        depthBuffer: true,
        depthTexture: depth,
        generateMipmaps: false,
        // the colour buffer holds bloom's glow (linear: the blur reads between texels)
        minFilter: LinearFilter,
        magFilter: LinearFilter,
      });
      this.target.texture.colorSpace = NoColorSpace;
    }
    const target = this.target;
    const cam = ctx.camera.camera;
    const before = ctx.device.callsSoFar;
    const renderer = ctx.device.renderer;
    renderer.setRenderTarget(target);
    renderer.clear(true, true, false);
    if (caster) caster.value = 1;
    try {
      ctx.device.renderTo(target, ctx.scene, cam, [LAYER.opaque]);
      // the ground: upstream draws it in a scene of its own (terrainRef.ts); depth only, with a plain material
      const t = terrainScenes();
      if (t) {
        const prev = t.scene.overrideMaterial;
        t.scene.overrideMaterial = groundDepth;
        // our grass blades live in that scene (grass.ts): under the plain override they would draw every tuft, uninstanced, at the
        // world's origin (B54); the ground's depth is what this pass wants
        const grass = t.scene.getObjectByName('ours:grass');
        const grassShown = grass?.visible ?? false;
        if (grass) grass.visible = false;
        try {
          cam.layers.enableAll();
          renderer.setRenderTarget(target);
          renderer.render(t.scene, cam);
        } finally {
          t.scene.overrideMaterial = prev;
          if (grass) grass.visible = grassShown;
        }
      }
    } finally {
      if (caster) caster.value = 0;
    }
    this.calls = ctx.device.callsSoFar - before;
    this.proj.copy(cam.projectionMatrix);
    this.invProj.copy(cam.projectionMatrixInverse);
    this.size.set(w, h);
    this.frame++;
    return target;
  }
}

export const viewDepth = new ViewDepth();
