// The level, the job and the fame of OTHER players (WP-REND-26): the master / hero icon above a name reads `visual.level` and `visual.job`, the
// fame title before v13 (`[title] name`) `visual.job` and `visual.fame`. The spawn fills them (`game/world/visual.ts: playerVisual`), `SetLevel`,
// `JobChanged` and `SetFame` of another mover keep them current. The own values come from `selfStore`
// (its level-ups never reach `visual`); the values go with the entity record.

import type { FeatureContext } from '../common/module';

/** Registers the three handlers. */
export function registerMirror(fc: FeatureContext): void {
  const other = (objId: number) => {
    const rec = fc.entities.get(objId);
    return rec && !rec.removed && !rec.isSelf && rec.visual?.kind === 'player' ? rec : undefined;
  };
  fc.net.on('setLevel', (m, objId) => {
    const rec = other(objId);
    if (rec?.visual) rec.visual.level = m.level;
  });
  fc.net.on('jobChanged', (m, objId) => {
    const rec = other(objId);
    if (rec?.visual) rec.visual.job = m.job;
  });
  fc.net.on('setFame', (m, objId) => {
    const rec = other(objId);
    if (rec?.visual) rec.visual.fame = m.fame;
  });
}
