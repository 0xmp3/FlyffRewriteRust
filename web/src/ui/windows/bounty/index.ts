// `BountyWindowsService` (`ui.bounty`): the bounty board windows of the karma PK system before v8 (the "Guardian Master" NPC).
//
//   ui.bounty.openInput(request)     APP_REWARD_INPUT: a bounty on the last killer (`CWndReWanted`)
//   ui.bounty.openList(request)      APP_WANTED: the board (`CWndWanted`)
//   ui.bounty.openConfirm(request)   APP_WANTED_CONFIRM (modal): the position query of a wanted player (`CWndWantedConfirm`)
//
// Each `open*` replaces the window of the same kind that is still open (`SAFE_DELETE( ... ); new ...`). What the requests do is the
// feature's (`features/pvp/bounty`).

import { APP_REWARD_INPUT, APP_WANTED, APP_WANTED_CONFIRM } from '../../../gen/defs/resdata';
import type { WindowManager } from '../../wm/WindowManager';
import { type LazyWnd, openLazy, type WndClass } from '../../wnd/lazy';
import { BOUNTY_LAZY } from './lazy';
import type { RewardInputRequest, WantedConfirmRequest, WantedListRequest } from './ports';
import type { WndReWanted } from './WndReWanted';
import type { WndWanted } from './WndWanted';
import type { WndWantedConfirm } from './WndWantedConfirm';

export * from './ports';
export type { WndReWanted } from './WndReWanted';
export type { WndWanted } from './WndWanted';
export type { WndWantedConfirm } from './WndWantedConfirm';

export interface BountyWindowsDeps {
  readonly wm: WindowManager;
}

export class BountyWindowsService {
  readonly #wm: WindowManager;

  constructor(deps: BountyWindowsDeps) {
    this.#wm = deps.wm;
  }

  #replace(app: number): void {
    const old = this.#wm.get(app);
    if (!old) return;
    old.destroy();
    this.#wm.flushDestroyed();
  }

  #open<C extends WndClass>(
    app: number,
    lazy: LazyWnd<C>,
    build: (ctor: C) => InstanceType<C>,
  ): InstanceType<C> | null {
    return openLazy(this.#wm, app, lazy, build, (a) => {
      this.#replace(a);
    });
  }

  openInput(request: RewardInputRequest): WndReWanted | null {
    return this.#open(APP_REWARD_INPUT, BOUNTY_LAZY.WndReWanted, (C) => new C(request));
  }

  openList(request: WantedListRequest): WndWanted | null {
    return this.#open(APP_WANTED, BOUNTY_LAZY.WndWanted, (C) => new C(request));
  }

  openConfirm(request: WantedConfirmRequest): WndWantedConfirm | null {
    return this.#open(APP_WANTED_CONFIRM, BOUNTY_LAZY.WndWantedConfirm, (C) => new C(request));
  }

  isOpen(app: number): boolean {
    const w = this.#wm.get(app);
    return w !== null && !this.#wm.isDestroying(w);
  }

  closeAll(): void {
    for (const app of [APP_WANTED_CONFIRM, APP_WANTED, APP_REWARD_INPUT])
      this.#wm.get(app)?.destroy();
  }
}
