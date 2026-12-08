// The Playerbots window (a custom addition of the fork, session 49) as a handler module of `app/features.ts` (`FEATURE_MODULES`):
// the `playerbots` feature. Registered after the NPC menu table (it adds the player menu's "Playerbot" entry) and the messenger.

import type { HandlerModule } from '../app/features';
import { toHandlerModule } from './common/module';
import { playerbotsModule } from './playerbots/playerbotsModule';

export const PLAYERBOTS_M8_FEATURE_MODULES: readonly HandlerModule[] = [playerbotsModule].map(
  toHandlerModule,
);
