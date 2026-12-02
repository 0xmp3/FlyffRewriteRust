// The requests of the bounty board windows (the karma PK system before v8; `features/pvp/bounty` fills them). The windows draw and
// report; the checks, the message boxes and the sends are the feature's.

/** `APP_REWARD_INPUT` (`CWndReWanted`): a bounty on the player's last killer. */
export interface RewardInputRequest {
  /** The killer's name (`WIDC_STATIC_TARGETNAME`). */
  readonly wanted: string;
  /**
   * Yes / Enter in the gold box (`OnChildNotify`): the typed amount and message. `true` closes the window (the feature took it
   * or answered with a message box that keeps it open: `false`).
   */
  ok(gold: string, msg: string): boolean;
  closed?(): void;
}

/** One row of the board (`WANTED_ENTRY` as the window shows it). */
export interface WantedRow {
  readonly name: string;
  readonly gold: number;
  /** The end date as the window prints it. */
  readonly date: string;
  readonly msg: string;
}

/** `APP_WANTED` (`CWndWanted`): the board. */
export interface WantedListRequest {
  /** Appended to the layout's title: the time the list was made (`TID_PK_DATA_SHOWTIME`). */
  readonly titleSuffix: string;
  readonly rows: readonly WantedRow[];
  /** A double click on the selected row: the position query (`CWndWantedConfirm`). */
  locate(row: WantedRow): void;
  closed?(): void;
}

/** `APP_WANTED_CONFIRM` (`CWndWantedConfirm`): "Do you want to check the position information? (consuming 1000 Penya)". */
export interface WantedConfirmRequest {
  /** `WIDC_STATIC1`: the wanted player. */
  readonly name: string;
  /** `WIDC_STATIC2`: the question with the price. */
  readonly question: string;
  yes(): void;
  closed?(): void;
}
