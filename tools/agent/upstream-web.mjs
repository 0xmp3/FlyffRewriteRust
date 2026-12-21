#!/usr/bin/env node
// Ours: upstream's own web client beside ours, on the same server, as the reference of "every upgrade off = upstream's picture".
//
//   node tools/agent/upstream-web.mjs [--port 5185] [--ref <commit>]
//
// Takes `web/` as it is at the last upstream commit we merged (`git merge-base HEAD upstream/main`), puts it into `.dev/upstream-web`
// (git-ignored), gives it our built WASM rules (the same server answers both clients), installs its packages from pnpm's store and runs
// Vite there. `FLYFF_DEV_PORT` is the game server's port, as for our own client. Runs until it is stopped.

import { execFileSync, spawn } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');
const DIR = join(REPO, '.dev', 'upstream-web');
const arg = (name, def) => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : def;
};
const git = (...a) => execFileSync('git', a, { cwd: REPO, maxBuffer: 1 << 30 });

const ref = git('rev-parse', arg('ref', git('merge-base', 'HEAD', 'upstream/main').toString().trim())).toString().trim();
const port = arg('port', '5185');
const pkg = join(REPO, 'web', 'src', 'wasm', 'pkg');
if (!existsSync(join(pkg, 'flyff_wasm.js'))) throw new Error('no WASM rules: run `cargo xtask build-wasm --dev` first');

const stampFile = join(DIR, 'ref.txt');
const run = (cmd, args, cwd) => execFileSync(cmd, args, { cwd, stdio: 'inherit', shell: process.platform === 'win32' });
if (!existsSync(stampFile) || readFileSync(stampFile, 'utf8') !== ref) {
  rmSync(DIR, { recursive: true, force: true });
  mkdirSync(DIR, { recursive: true });
  const tar = join(DIR, 'web.tar');
  git('archive', '--format=tar', '-o', tar, ref, 'web');
  execFileSync('tar', ['-xf', 'web.tar'], { cwd: DIR });
  rmSync(tar);
  run('corepack', ['pnpm', 'install', '--frozen-lockfile', '--prefer-offline'], join(DIR, 'web'));
  writeFileSync(stampFile, ref);
}
// the same rules as our client, always the newest build
cpSync(pkg, join(DIR, 'web', 'src', 'wasm', 'pkg'), { recursive: true });
console.log(`upstream's client ${ref.slice(0, 9)} on http://127.0.0.1:${port}/`);
const vite = spawn(process.execPath, [join('node_modules', 'vite', 'bin', 'vite.js'), '--port', port], { cwd: join(DIR, 'web'), stdio: 'inherit' });
vite.on('exit', (code) => process.exit(code ?? 0));
for (const s of ['SIGINT', 'SIGTERM']) process.on(s, () => vite.kill());
