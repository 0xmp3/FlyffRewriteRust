// The two patterns of the option tabs: `SetCheck` of a check box and the radio group of `pWndButton[0]->SetGroup(TRUE);
// pWndButton[i]->SetCheck(TRUE)`.

import type { Button } from '../../controls/Button';
import type { WidcKey } from '../../layout/registry';
import type { WndNeuz } from '../../wnd/WndNeuz';

export function setChecked(wnd: WndNeuz, id: WidcKey, on: boolean): void {
  wnd.getDlgItem<Button>(id)?.setCheck(on);
}

export function isChecked(wnd: WndNeuz, id: WidcKey): boolean {
  return (wnd.getDlgItem<Button>(id)?.getCheck() ?? 0) !== 0;
}

/** Marks `ids[0]` as the group start (once) and checks `ids[index]` alone. */
export function setRadio(wnd: WndNeuz, ids: readonly WidcKey[], index: number): void {
  ids.forEach((id, i) => {
    const b = wnd.getDlgItem<Button>(id);
    if (!b) return;
    if (i === 0) b.setGroup(true);
    b.setCheck(i === index);
  });
}

/** Hides and disables a control (`EnableWindow(FALSE); SetVisible(FALSE)`). */
export function hide(wnd: WndNeuz, id: WidcKey): void {
  const c = wnd.getDlgItem(id);
  c?.enableWindow(false);
  c?.setVisible(false);
}

/** Moves the control `id` to the top-left corner of the layout rect of `to` (`Move(GetWndCtrl(to)->rect.TopLeft())`). */
export function moveTo(wnd: WndNeuz, id: WidcKey, to: WidcKey): void {
  const r = wnd.getWndCtrl(to)?.rect;
  if (r) wnd.getDlgItem(id)?.move({ x: r.l, y: r.t });
}
