// Ours, not upstream's: the "Upgrades" tab of the options window (the user, 2026-12-14: our rows were "cramped together on a single
// page"). It is upstream's own code-built page class (`OptionsAdvancedPage`: title rows, two columns, sliders, scrolling) shown with only
// our rows, and upstream's Advanced page gets every row but ours, so it is back to what he made.
//
// Hooks in `ui/windows/options/WndTotalOption.ts` (each marked ours:): the Advanced page is built with `withoutOurRows(ports)`, and
// `addUpgradesTab(tab, ports)` adds our page after his three tabs.

import type { TabCtrl } from '../../ui/controls/TabCtrl';
import { OptionsAdvancedPage } from '../../ui/windows/options/OptionsAdvancedPage';
import type { OptionRowView, OptionsPorts } from '../../ui/windows/options/ports';
import { OURS_GROUP_PREFIX } from './ids';

/** The page's id as a child of the tab control (upstream's Advanced page is 0x7d00). */
export const UPGRADES_PAGE_ID = 0x7c00;
export const UPGRADES_TAB_TEXT = 'Upgrades';

const ours = (r: OptionRowView): boolean => r.group.startsWith(OURS_GROUP_PREFIX);

function filtered(
  ports: () => OptionsPorts,
  keep: (r: OptionRowView) => boolean,
): () => OptionsPorts {
  return () => {
    const p = ports();
    return new Proxy(p, {
      get(target, key, receiver) {
        if (key === 'rows') return () => target.rows().filter(keep);
        const v: unknown = Reflect.get(target, key, receiver);
        return typeof v === 'function' ? (v as (...a: unknown[]) => unknown).bind(target) : v;
      },
    });
  };
}

/** Upstream's Advanced page without our rows. */
export function withoutOurRows(ports: () => OptionsPorts): () => OptionsPorts {
  return filtered(ports, (r) => !ours(r));
}

/** Builds our page and adds it as the last tab. */
export function addUpgradesTab(tab: TabCtrl, ports: () => OptionsPorts): OptionsAdvancedPage {
  const page = new OptionsAdvancedPage(filtered(ports, ours));
  page.attach(tab, UPGRADES_PAGE_ID);
  tab.insertItem(tab.getItemCount(), { text: UPGRADES_TAB_TEXT, page });
  return page;
}
