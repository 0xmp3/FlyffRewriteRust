// The PK sessions of the own character (`CNeuzEnemy g_Neuz.m_NeuzEnemy`, v5 src:Neuz/NeuzEnemy.cpp; before v8 only, the karma PK system).
//
// The server sends `UpdatePlayerEnemy` to both players on every PK hit between them; the session runs 60 s from the last one, or until a death
// or a logout ends it. While it runs the own character may attack the other player without Ctrl (a private shop too), and the other player
// carries the PK flag (`CMover::RenderName`, v5 src:_Common/moverrender.cpp:1323-1333; drawn by `app/skillFxHost`).

import type { ClientContext } from '../../app/context';
import type { FeatureModule } from '../common/module';
import { addProbeMember } from '../common/probe';

/** `MIN( 1 )`: how long a session runs after the last hit. */
export const PK_SESSION_MS = 60_000;

export class PkEnemies {
  /** object id -> the time of the last PK hit. */
  readonly #last = new Map<number, number>();

  /** `CNeuzEnemy::Add`. */
  add(objId: number, now: number): void {
    this.#last.set(objId, now);
  }

  /** `CNeuzEnemy::Remove`. */
  remove(objId: number): void {
    this.#last.delete(objId);
  }

  clear(): void {
    this.#last.clear();
  }

  /** `CNeuzEnemy::IsPKing`. */
  isPking(objId: number, now: number): boolean {
    const t = this.#last.get(objId);
    return t !== undefined && now - t <= PK_SESSION_MS;
  }

  /** The players of the running sessions; the lapsed ones are forgotten (`CheckInvalid`). */
  active(now: number): number[] {
    for (const id of [...this.#last.keys()]) if (!this.isPking(id, now)) this.#last.delete(id);
    return [...this.#last.keys()];
  }
}

const books = new WeakMap<ClientContext, PkEnemies>();

/** The PK sessions of a context (always empty from v8 on: the server never sends the message). */
export function pkEnemiesOf(ctx: ClientContext): PkEnemies {
  let book = books.get(ctx);
  if (!book) {
    book = new PkEnemies();
    books.set(ctx, book);
  }
  return book;
}

export const pkEnemiesModule: FeatureModule = {
  id: 'pvp',
  milestone: 5,
  register(fc) {
    const ctx = fc.app;
    const book = pkEnemiesOf(ctx);
    fc.net.on('updatePlayerEnemy', (m) => {
      if (m.active) book.add(m.target, ctx.now());
      else book.remove(m.target);
    });
    // the next world starts without sessions (`CWndWorld`: `m_NeuzEnemy.Clear()`)
    ctx.machine.subscribe((screen, previous) => {
      const left = previous.s === 'InGame' && screen.s !== 'InGame' && screen.s !== 'Reconnecting';
      // a reconnect that failed ends at the login or the character selection
      if (left || screen.s === 'Login' || screen.s === 'CharSelect' || screen.s === 'Entering') {
        book.clear();
      }
    });
    addProbeMember(ctx, 'pkEnemies', () => book.active(ctx.now()));
  },
};
