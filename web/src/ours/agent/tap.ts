// Ours, not upstream's (ported from the old line). The place where the agent recorder (`recorder.ts`) listens to the messages of the
// connection: on `?e2e=1` pages it wraps the net client's inspector (`app/context.ts`, one ours: line); a normal page keeps upstream's
// (none unless `?debug=net`), so playing costs nothing.

import type { ServerBatch } from '../../gen/proto/flyff/v1/envelope_pb';
import type { ClientMsg } from '../../net/codec';
import type { Inspector } from '../../net/inspector';
import { e2eEnabled } from '../../debug/probe';

export interface AgentTap {
  onBatch: ((batch: ServerBatch) => void) | null;
  onSend: ((msg: ClientMsg) => void) | null;
}

export const agentTap: AgentTap = { onBatch: null, onSend: null };

/** The inspector the net client gets: upstream's (or none), plus our tap on `?e2e=1` pages. */
export function withAgentTap(inner: Inspector | null): Inspector | null {
  if (typeof location === 'undefined' || !e2eEnabled(location.search)) return inner;
  return {
    onBatch(batch, ctx) {
      inner?.onBatch(batch, ctx);
      agentTap.onBatch?.(batch);
    },
    onSend(msg) {
      inner?.onSend(msg);
      agentTap.onSend?.(msg);
    },
    get logged() {
      return inner?.logged ?? 0;
    },
  };
}
