// The lists of the messenger before v7 (`CWndFriendCtrl`, `CWndGuildCtrl`, `CWndPartyCtrl`): a hat, a state badge, the channel digit and the
// name per row, 20 px apart (the party rows 23 px, with an HP gauge below the name). The cells of a row:
//   hat / badge / channel   `a:<n>`, sprite `n` of the messenger atlas; the text of `hat` is the tint of an offline character
//   name                    the text (and its colour); it starts at x 40, in the party list at 20

import { viewOf } from '../../controls/bind';
import { MemberList, type MemberListDelegate } from '../../lists/MemberList';
import { EarlyMessengerListView } from './EarlyMessengerListView';
import { ROWS_TOP } from './icons';

export const EARLY_ROW = 20;
export const EARLY_PARTY_ROW = 23;

export class EarlyMessengerList extends MemberList {
  /** The x of the names. */
  readonly nameX: number;

  constructor(party: boolean, delegate: MemberListDelegate) {
    super(
      {
        columns: [{ id: 'name', title: '', width: 120 }],
        rowHeight: party ? EARLY_PARTY_ROW : EARLY_ROW,
        header: 0,
        externalSort: true,
        frame: false,
      },
      delegate,
    );
    this.nameX = party ? 20 : 40;
    this.view = viewOf<EarlyMessengerList>(EarlyMessengerListView);
  }

  /** The rows start 3 px below the top (`CPoint pt( 3, 3 )`). */
  override get rowsTop(): number {
    return ROWS_TOP;
  }
}
