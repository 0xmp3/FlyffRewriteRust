// The data of the help windows (`ui.help`): the lazy `help` bundle, loaded when the first of them opens.

import type { FeatureModule } from '../common/module';

export const helpModule: FeatureModule = {
  id: 'help',
  milestone: 8,
  register(fc) {
    const ctx = fc.app;
    fc.ui?.help.setSource((use) => {
      const have = ctx.data?.bundle('help');
      if (have) {
        use(have);
        return;
      }
      ctx.bundles.ensure('help').then(
        () => {
          const loaded = ctx.data?.bundle('help');
          if (loaded) use(loaded);
        },
        () => undefined, // the windows stay empty
      );
    });
  },
};
