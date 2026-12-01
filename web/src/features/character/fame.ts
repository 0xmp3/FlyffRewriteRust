// The fame title of a player (`CMover::GetFameName`, V15 src:_Common/MoverParam.cpp:3024-3125; the same thresholds in the
// v5 source's `__NPP_050308` branch, MoverParam.cpp:2735-2835): the job line's title for the reached fame, `null` below
// 10 fame or for a Vagrant. Before v13 the name above a player reads `[title] name` (v5 / V15 `RenderName`; from v13 the
// honor title takes its place there); the character window shows it in every version.

import {
  JOB_ACROBAT,
  JOB_ASSIST,
  JOB_BILLPOSTER,
  JOB_BILLPOSTER_HERO,
  JOB_BILLPOSTER_MASTER,
  JOB_BLADE,
  JOB_BLADE_HERO,
  JOB_BLADE_MASTER,
  JOB_ELEMENTOR,
  JOB_ELEMENTOR_HERO,
  JOB_ELEMENTOR_MASTER,
  JOB_JESTER,
  JOB_JESTER_HERO,
  JOB_JESTER_MASTER,
  JOB_KNIGHT,
  JOB_KNIGHT_HERO,
  JOB_KNIGHT_MASTER,
  JOB_MAGICIAN,
  JOB_MERCENARY,
  JOB_PSYCHIKEEPER,
  JOB_PSYCHIKEEPER_HERO,
  JOB_PSYCHIKEEPER_MASTER,
  JOB_RANGER,
  JOB_RANGER_HERO,
  JOB_RANGER_MASTER,
  JOB_RINGMASTER,
  JOB_RINGMASTER_HERO,
  JOB_RINGMASTER_MASTER,
} from '../../gen/defs/job';
import {
  TID_GAME_ACR_FAME01,
  TID_GAME_ACR_FAME02,
  TID_GAME_ACR_FAME03,
  TID_GAME_ACR_FAME04,
  TID_GAME_ACR_FAME05,
  TID_GAME_ACR_FAME06,
  TID_GAME_ACR_FAME07,
  TID_GAME_ACR_FAME08,
  TID_GAME_ACR_FAME09,
  TID_GAME_ACR_FAME10,
  TID_GAME_ASS_FAME01,
  TID_GAME_ASS_FAME02,
  TID_GAME_ASS_FAME03,
  TID_GAME_ASS_FAME04,
  TID_GAME_ASS_FAME05,
  TID_GAME_ASS_FAME06,
  TID_GAME_ASS_FAME07,
  TID_GAME_ASS_FAME08,
  TID_GAME_ASS_FAME09,
  TID_GAME_ASS_FAME10,
  TID_GAME_MAG_FAME01,
  TID_GAME_MAG_FAME02,
  TID_GAME_MAG_FAME03,
  TID_GAME_MAG_FAME04,
  TID_GAME_MAG_FAME05,
  TID_GAME_MAG_FAME06,
  TID_GAME_MAG_FAME07,
  TID_GAME_MAG_FAME08,
  TID_GAME_MAG_FAME09,
  TID_GAME_MAG_FAME10,
  TID_GAME_MER_FAME01,
  TID_GAME_MER_FAME02,
  TID_GAME_MER_FAME03,
  TID_GAME_MER_FAME04,
  TID_GAME_MER_FAME05,
  TID_GAME_MER_FAME06,
  TID_GAME_MER_FAME07,
  TID_GAME_MER_FAME08,
  TID_GAME_MER_FAME09,
  TID_GAME_MER_FAME10,
} from '../../gen/defs/text';

/** The fame each title needs, highest first (titles 10 .. 1). */
const THRESHOLDS = [
  100_000_000, 5_000_000, 1_000_000, 50_000, 20_000, 10_000, 4_000, 1_000, 100, 10,
] as const;

/** The ten titles of each job line, title 1 first. */
const LINES = {
  acr: [
    TID_GAME_ACR_FAME01,
    TID_GAME_ACR_FAME02,
    TID_GAME_ACR_FAME03,
    TID_GAME_ACR_FAME04,
    TID_GAME_ACR_FAME05,
    TID_GAME_ACR_FAME06,
    TID_GAME_ACR_FAME07,
    TID_GAME_ACR_FAME08,
    TID_GAME_ACR_FAME09,
    TID_GAME_ACR_FAME10,
  ],
  mer: [
    TID_GAME_MER_FAME01,
    TID_GAME_MER_FAME02,
    TID_GAME_MER_FAME03,
    TID_GAME_MER_FAME04,
    TID_GAME_MER_FAME05,
    TID_GAME_MER_FAME06,
    TID_GAME_MER_FAME07,
    TID_GAME_MER_FAME08,
    TID_GAME_MER_FAME09,
    TID_GAME_MER_FAME10,
  ],
  mag: [
    TID_GAME_MAG_FAME01,
    TID_GAME_MAG_FAME02,
    TID_GAME_MAG_FAME03,
    TID_GAME_MAG_FAME04,
    TID_GAME_MAG_FAME05,
    TID_GAME_MAG_FAME06,
    TID_GAME_MAG_FAME07,
    TID_GAME_MAG_FAME08,
    TID_GAME_MAG_FAME09,
    TID_GAME_MAG_FAME10,
  ],
  ass: [
    TID_GAME_ASS_FAME01,
    TID_GAME_ASS_FAME02,
    TID_GAME_ASS_FAME03,
    TID_GAME_ASS_FAME04,
    TID_GAME_ASS_FAME05,
    TID_GAME_ASS_FAME06,
    TID_GAME_ASS_FAME07,
    TID_GAME_ASS_FAME08,
    TID_GAME_ASS_FAME09,
    TID_GAME_ASS_FAME10,
  ],
} as const;

/** The job line of each job (`switch( GetJob() )`); Vagrant and the unused jobs have none. */
const LINE_OF = new Map<number, keyof typeof LINES>([
  ...[
    JOB_ACROBAT,
    JOB_JESTER,
    JOB_RANGER,
    JOB_JESTER_MASTER,
    JOB_RANGER_MASTER,
    JOB_JESTER_HERO,
    JOB_RANGER_HERO,
  ].map((j) => [j, 'acr'] as const),
  ...[
    JOB_MERCENARY,
    JOB_KNIGHT,
    JOB_BLADE,
    JOB_KNIGHT_MASTER,
    JOB_BLADE_MASTER,
    JOB_KNIGHT_HERO,
    JOB_BLADE_HERO,
  ].map((j) => [j, 'mer'] as const),
  ...[
    JOB_MAGICIAN,
    JOB_PSYCHIKEEPER,
    JOB_ELEMENTOR,
    JOB_PSYCHIKEEPER_MASTER,
    JOB_ELEMENTOR_MASTER,
    JOB_PSYCHIKEEPER_HERO,
    JOB_ELEMENTOR_HERO,
  ].map((j) => [j, 'mag'] as const),
  ...[
    JOB_ASSIST,
    JOB_BILLPOSTER,
    JOB_RINGMASTER,
    JOB_BILLPOSTER_MASTER,
    JOB_RINGMASTER_MASTER,
    JOB_BILLPOSTER_HERO,
    JOB_RINGMASTER_HERO,
  ].map((j) => [j, 'ass'] as const),
]);

/** `GetFameName()` as a text id: the title of `job`'s line for `fame`, `null` for none. */
export function fameTitleTid(job: number, fame: number): number | null {
  const line = LINE_OF.get(job);
  if (line === undefined) return null;
  const i = THRESHOLDS.findIndex((t) => fame >= t);
  if (i < 0) return null;
  return LINES[line][THRESHOLDS.length - 1 - i] ?? null;
}

/** The honor title (`__HONORABLE_TITLE`) took the fame title's place over the name in v13. */
export const FAME_TITLE_OVER_NAME_BEFORE = 13;
