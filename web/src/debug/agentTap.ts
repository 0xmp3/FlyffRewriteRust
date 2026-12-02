// The place where the agent recorder (`agentRecorder.ts`) listens to the messages of the connection. It is the inspector of the net client on
// `?e2e=1` pages (`app/context.ts`); a normal page has none, so playing costs nothing.

import type { ServerBatch } from '../gen/proto/flyff/v1/envelope_pb';
import type { ClientMsg } from '../net/codec';

export interface AgentTap {
  onBatch: ((batch: ServerBatch) => void) | null;
  onSend: ((msg: ClientMsg) => void) | null;
}

export const agentTap: AgentTap = { onBatch: null, onSend: null };
