// The feature modules of the options and the help windows (M8): the ports of `ui.optionsWindow` (APP_OPTIONEX). Registered last: the window only
// reads the PvP option and the inspection feature when it is used.

import type { HandlerModule } from '../app/features';
import { createFeatureContext } from './common/module';
import { helpModule } from './help/helpModule';
import { optionsWindowModule } from './options/windowModule';

export const OPTIONS_M8_FEATURE_MODULES: readonly HandlerModule[] = [
  {
    id: 'options.window',
    register(ctx) {
      optionsWindowModule.register(createFeatureContext(ctx, optionsWindowModule.id));
    },
  },
  {
    id: 'help',
    register(ctx) {
      helpModule.register(createFeatureContext(ctx, helpModule.id));
    },
  },
];
