// The bounty board windows in chunks of their own (`ui/wnd/lazy.ts`): the only place that imports these shells dynamically.
import { LazyWnd } from '../../wnd/lazy';
import type * as WndReWanted from './WndReWanted';
import type * as WndWanted from './WndWanted';
import type * as WndWantedConfirm from './WndWantedConfirm';

export const BOUNTY_LAZY = {
  WndReWanted: new LazyWnd<typeof WndReWanted.WndReWanted>(
    'WndReWanted',
    async () => (await import('./WndReWanted')).WndReWanted,
  ),
  WndWanted: new LazyWnd<typeof WndWanted.WndWanted>(
    'WndWanted',
    async () => (await import('./WndWanted')).WndWanted,
  ),
  WndWantedConfirm: new LazyWnd<typeof WndWantedConfirm.WndWantedConfirm>(
    'WndWantedConfirm',
    async () => (await import('./WndWantedConfirm')).WndWantedConfirm,
  ),
} as const;
