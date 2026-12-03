// `EarlyColorBar`: the colour bars of the hair shop of 2006 (`CWndBeautyShop::OnMouseWndSurface`, v5 `WndShop.cpp`). The bars are painted in the window's
// picture; this control only takes the pointer, the window draws the knobs (`yellowbuttten.tga`). A bar goes from 0.3 (left) to 1.0 (right) of a channel.

import { WTYPE_CUSTOM } from '../../layout/styles';
import type { FrameRects, Point, Rect } from '../../layout/geometry';
import { viewOf } from '../../controls/bind';
import { Control } from '../../wnd/Control';

/** The darkest value of a channel (`D3DXVec2Lerp` from 0.3). */
const DARK = 0.3;

/** `m_fColor * 255` at the fraction `t` of a bar. */
export const channelAt = (t: number): number =>
  Math.trunc((DARK + (1 - DARK) * Math.min(1, Math.max(0, t))) * 255);

/** `ReSetBar`: the fraction of a bar for a channel value. */
export const barFraction = (value: number): number =>
  Math.min(1, Math.max(0, (value / 255 - DARK) / (1 - DARK)));

function EarlyColorBarView() {
  return <div data-testid="color-bar" style={{ width: '100%', height: '100%' }} />;
}

export class EarlyColorBar extends Control {
  #dragging = false;

  constructor(readonly onChange: (value: number) => void) {
    super(WTYPE_CUSTOM, null);
    this.view = viewOf<EarlyColorBar>(EarlyColorBarView);
  }

  protected override computeRects(window: Rect): FrameRects {
    return { window: { ...window }, client: { ...window }, layout: { ...window } };
  }

  #apply(pt: Point): void {
    const w = this.rectWindowValue;
    this.onChange(channelAt(pt.x / Math.max(1, w.r - w.l)));
  }

  override onLButtonDown(pt: Point): void {
    this.#dragging = true;
    this.setCapture();
    this.#apply(pt);
  }

  override onMouseMove(pt: Point): void {
    if (this.#dragging) this.#apply(pt);
  }

  override onLButtonUp(): void {
    this.#end();
  }

  override onPointerRelease(): void {
    this.#end();
  }

  #end(): void {
    if (!this.#dragging) return;
    this.#dragging = false;
    this.releaseCapture();
  }
}
