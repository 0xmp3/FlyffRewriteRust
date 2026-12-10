// Which static objects receive the projected shadow (Plan/41 section 13.2, WP-REND-30; World3D.cpp:880-980 `RenderObject`,
// Obj.cpp:770-830 `GetRadius` / `IsRangeObj`): the terrain always receives (a uniform branch in the splat shader); of the static
// objects (OT_OBJ, rigid blocks, fully opaque) only those close to the active mover do, FROM V14 (`__BS_FIX_SHADOW_ONOBJECT`; before
// it every opaque OT_OBJ received, v5 and V15's `#else`: `StaticDeps.allReceivers`, set for game versions below 14):
//
//   r        = (|dx| + |dy| + |dz|) / 6 * scale.x           of the MODEL box (`CObj::GetRadius`)
//   range    = 0.8 + 0.8 r + 1.0                            `IsRangeObj(vDest, 1.0)`: the pivot of the object within `range` of the player
//   and      objPos.y < player.y + 0.5                      so nothing above the player's head shades a bridge or a roof
//   never    in a guild-house world (212-214, `IsWorldGuildHouse`), and no shadow at all in the mini room (209, Neuz.cpp:738-750)
//
// Skinned meshes, movers, ctrls and items never receive. The original also left the receiver state ON for the objects after a skinned
// static in the cull list; that quirk is NOT reproduced - the range rule alone decides.

import { WI_GUILDHOUSE_LARGE, WI_GUILDHOUSE_SMALL, WI_WORLD_MINIROOM } from '../../gen/defs/world';
import type { Vec3LH } from '../types';

/** `IsRangeObj(vDest, 1.0)`: the extra range added to the radii. */
export const RECEIVER_RANGE = 1.0;
/** `objPos.y < player.y + 0.5`. */
export const RECEIVER_HEIGHT = 0.5;

/** `CObj::GetRadius`: a third of the box extents summed, halved, scaled (`INV_6`). `size` is the model box size, `scaleX` the placement scale. */
export function modelRadius(size: { x: number; y: number; z: number }, scaleX: number): number {
  return ((Math.abs(size.x) + Math.abs(size.y) + Math.abs(size.z)) / 6) * scaleX;
}

/** The distance within which the pivot of an object of radius `r` receives: `0.8 + 0.8 r + 1.0`. */
export function receiverReach(r: number): number {
  return 0.8 + 0.8 * r + RECEIVER_RANGE;
}

/**
 * `true` when a static object at `objPos` (LH pivot) with the model radius `r` receives the shadow of the mover at `player` (LH feet):
 * within reach in 3-D and not above the player's head height.
 */
export function isStaticReceiver(player: Vec3LH, objPos: Vec3LH, r: number): boolean {
  if (!(objPos[1] < player[1] + RECEIVER_HEIGHT)) return false;
  const dx = player[0] - objPos[0];
  const dy = player[1] - objPos[1];
  const dz = player[2] - objPos[2];
  const reach = receiverReach(r);
  return dx * dx + dy * dy + dz * dz < reach * reach;
}

/** `IsWorldGuildHouse`: the objects of a guild house never receive (the terrain does). */
export function isGuildHouseWorld(worldId: number): boolean {
  return worldId >= WI_GUILDHOUSE_SMALL && worldId <= WI_GUILDHOUSE_LARGE;
}

/** `WI_WORLD_MINIROOM`: the original never ran the shadow pass there and sampled the stale map of the previous world (FIX: nothing receives). */
export function isMiniRoomWorld(worldId: number): boolean {
  return worldId === WI_WORLD_MINIROOM;
}
