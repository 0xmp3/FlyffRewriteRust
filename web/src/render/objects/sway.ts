// Which static objects sway in the wind (the custom `RenderOptions.windSway` switch, `notes/graphics.md` 2c). By model file
// name, from the January 2006 data's `Model/Obj_*.o3d` (693 files), checked against their textures (2026-12-11):
//
//   trees (1)        `..PrTr<n>` (MaCoPrTr, MaFlPrTr: leaves + bark), `..PrTree<n>` (MaDaPrTree, MaMaPrTree), `MaSaPrThTr`;
//                    NOT `MaDaPrMineTree` (a mine prop, mine texture), `MaDaPrRevTree` (revetment wood), `DuDkCoPrTreewall`
//                    (a tunnel wall). The whole model bends with the square of the height (still at the foot); its
//                    alpha-tested parts (the leaves) also flutter.
//   small plants (2) `MaCoPrGr<n>` (bushes and grass; NOT `MaCoPrGrGe`, stone gears), `MaCoPrFl<n>` (flowers), bracken, long
//                    grass, vines (not the `MaTaPrVine-Area` / `-bg` backdrops), `DuDkCoPrPlant`, flower beds, `MaTaPrLeaves`.
//
// Everything else (buildings, fences, flags, rocks) stays still. A per-model override in the model editor can come later.

/** `0` = still, `1` = a tree, `2` = a small plant (the `SWAY` define of the instanced model shader). */
export type SwayClass = 0 | 1 | 2;

const TREE = /^obj_(?:ma(?:co|fl)prtr\d|ma(?:da|ma)prtree(?:\d|\.|-)|masaprthtr)/;
const PLANT =
  /^obj_(?:macoprgr\d|macoprfl\d|matapr(?:bracken|longgrass|vine-vine|leaves)|maflprmarsevine|dudkcoprplant|masaprflowerbed)/;

/** The sway class of a model file (any path; the base name decides, case-insensitively). */
export function swayClass(path: string): SwayClass {
  const base = (path.split(/[\\/]/).pop() ?? '').toLowerCase();
  if (TREE.test(base)) return 1;
  if (PLANT.test(base)) return 2;
  return 0;
}
