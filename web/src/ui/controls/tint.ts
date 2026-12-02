// A sprite multiplied with a colour (the vertex colour of `MakeVertex`): the colour under the image with `multiply`, cut to the image's alpha.

import type { CSSProperties } from 'react';

/** The extra styles of a cut-out at (`sx`, `sy`) of `sprite` drawn at scale 1; none without a tint. */
export function tintedSprite(
  tint: string | undefined,
  sprite: { readonly url: string; readonly width: number; readonly height: number },
  sx: number,
  sy: number,
): CSSProperties {
  if (tint === undefined || tint === '') return {};
  return {
    backgroundColor: tint,
    backgroundBlendMode: 'multiply',
    maskImage: `url("${sprite.url}")`,
    maskSize: `${String(sprite.width)}px ${String(sprite.height)}px`,
    maskPosition: `${String(-sx)}px ${String(-sy)}px`,
    maskRepeat: 'no-repeat',
  };
}
