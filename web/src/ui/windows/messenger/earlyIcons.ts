// The icons of the messenger before v7 (`icon\icon_IconMessenger.inc`, `CWndWorld::m_texMsgIcon`, 86 sprites; v5 `WndMessenger.cpp`,
// `WndFriendCtrl.cpp`, `WndPartyCtrl.cpp`, `wndguildctrl.cpp`): hats by job and sex, state badges, the channel digit.
//
//     0-11   the hats of the vagrant and the first jobs, 32 x 32 (6 male, 6 female)    12-23  the same at 16 x 16
//     27-32  the state badges 12 x 12 (block, absent, levelling, eating, resting, moving)   33-38  the same at 8 x 8
//     39-48  the channel digits 1..10                                                    54-85  the second jobs (8 male, 8 female; big, small)

import {
  TID_FRS_ABSENT,
  TID_FRS_BLOCK,
  TID_FRS_EAT,
  TID_FRS_HARDPLAY,
  TID_FRS_MOVE,
  TID_FRS_OFFLINE,
  TID_FRS_ONLINE,
  TID_FRS_REST,
} from '../../../gen/defs/text';
import { FRS, type MessengerRow } from './ports';

/** `MAX_EXPERT`: the first job id of the second jobs. */
const MAX_EXPERT = 6;
const FIRST_JOBS = 6;
const SECOND_JOBS = 8;

/** The colour an offline character's hat is multiplied with (`0xffff6464`). */
export const OFFLINE_TINT = '#ff6464';

/** The hat of a character; `null` for a job without one. */
export function hatSprite(job: number, sex: number, big: boolean): number | null {
  if (job >= MAX_EXPERT + SECOND_JOBS) return null;
  if (job >= MAX_EXPERT) return (big ? 54 : 70) + job - MAX_EXPERT + SECOND_JOBS * sex;
  return (big ? 0 : 12) + job + FIRST_JOBS * sex;
}

/** The badge over a hat: the states BLOCK (2) .. MOVE (7), `null` for the others. */
export function badgeSprite(state: number, big: boolean): number | null {
  return state >= FRS.BLOCK && state <= FRS.MOVE ? (big ? 27 : 33) + state - FRS.BLOCK : null;
}

/** The channel digit (`38 + m_uIdofMulti`). */
export function channelDigit(channel: number): number | null {
  return channel >= 1 && channel <= 10 ? 38 + channel : null;
}

const STATE_TEXT: Readonly<Record<number, number>> = {
  [FRS.ONLINE]: TID_FRS_ONLINE,
  [FRS.OFFLINE]: TID_FRS_OFFLINE,
  [FRS.BLOCK]: TID_FRS_BLOCK,
  [FRS.ABSENT]: TID_FRS_ABSENT,
  [FRS.HARDPLAY]: TID_FRS_HARDPLAY,
  [FRS.EAT]: TID_FRS_EAT,
  [FRS.REST]: TID_FRS_REST,
  [FRS.MOVE]: TID_FRS_MOVE,
};

/** `(TID_FRS_ONLINE + state)`, `''` for a state without a text. */
export function earlyStateText(state: number, getText: (tid: number) => string): string {
  const tid = STATE_TEXT[state];
  return tid === undefined ? '' : `(${getText(tid)})`;
}

/** The state a row shows: `AUTOABSENT` as absent, a blocked friend as blocked, or offline when it is (`FRS_OFFLINEBLOCK`). */
export function earlyRowState(r: Pick<MessengerRow, 'state' | 'blocked'>): number {
  if (r.state === FRS.OFFLINE || r.state === FRS.OFFLINEBLOCK) return FRS.OFFLINE;
  if (r.blocked) return FRS.BLOCK;
  return r.state === FRS.AUTOABSENT ? FRS.ABSENT : r.state;
}

/** The text of a row: the name, with the state behind it unless the character is simply online or offline. */
export function earlyRowText(r: MessengerRow, getText: (tid: number) => string): string {
  if (r.blocked) return r.name + earlyStateText(FRS.BLOCK, getText);
  const state = earlyRowState(r);
  return state === FRS.ONLINE || state === FRS.OFFLINE
    ? r.name
    : r.name + earlyStateText(state, getText);
}
