// The server's game data as JSON (`flyff export gamedata-json`), for the quest audit and the quest scenarios: quests,
// NPC definitions, movers, items and jobs. Exported once into `.dev/agent/gamedata` from the `FLYFF_RESOURCE` folder with
// the dev home's overrides; delete that folder (or pass `FLYFF_GAMEDATA=<dir>`) after changing the data.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');
const DEV = join(REPO, '.dev');

let cached = null;

export function loadGamedata(dir = process.env.FLYFF_GAMEDATA) {
  if (cached && !dir) return cached;
  dir ??= join(DEV, 'agent', 'gamedata');
  if (!existsSync(join(dir, 'quests.json'))) {
    mkdirSync(dir, { recursive: true });
    const exe = ['fasttest', 'debug'].map((p) => join(REPO, 'target', p, 'flyff.exe')).find(existsSync);
    if (!exe) throw new Error('no flyff.exe in target/: build the server or set FLYFF_GAMEDATA');
    const resource = process.env.FLYFF_RESOURCE;
    if (!resource) throw new Error('set FLYFF_RESOURCE (the game data folder) or FLYFF_GAMEDATA');
    execFileSync(exe, ['--home', DEV, '--resource', resource, 'export', 'gamedata-json', '--out', dir], { stdio: 'ignore' });
  }
  const load = (f) => JSON.parse(readFileSync(join(dir, f), 'utf8'));
  const quests = load('quests.json');
  const jobs = load('jobs.json');
  cached = {
    dir,
    quests: quests.quests,
    questTables: quests,
    npcs: load('npcs.json').by_key,
    movers: load('movers.json'),
    items: load('items.json'),
    jobs,
  };
  return cached;
}
