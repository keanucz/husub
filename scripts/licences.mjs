// Prints the licences of everything that ends up inside the helper program, because they have to go along with it.
// What a part does not bring along itself is in `licences`, for one version of it. Look again when that changes.
// Usage: node scripts/licences.mjs
import { execFileSync } from 'node:child_process';
import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const HELPER = fileURLToPath(new URL('../helper', import.meta.url));
const MISSING = fileURLToPath(new URL('licences', import.meta.url));
const LICENCE = /^(third-party-|un)?licen[cs]e|^copying|^notice/i;
const LINE = '='.repeat(80);

const cargo = (...words) => execFileSync('cargo', words, { cwd: HELPER, encoding: 'utf8', maxBuffer: 1 << 28 });
const here = /^host: (.*)$/m.exec(cargo('version', '--verbose'))[1];
const { packages, resolve } = JSON.parse(cargo('metadata', '--format-version=1', '--locked', '--filter-platform', here));

/** Everything that this package needs when it runs, and not only while it is being built or tested. */
function partsOf(id, found = new Set()) {
  if (found.has(id)) return found;
  found.add(id);
  const { deps } = resolve.nodes.find((node) => node.id === id);
  for (const { pkg, dep_kinds: kinds } of deps) if (kinds.some(({ kind }) => kind === null)) partsOf(pkg, found);
  return found;
}

function textsIn(folder) {
  const names = readdirSync(folder, { withFileTypes: true }).filter((file) => file.isFile() && LICENCE.test(file.name));
  return names.map((file) => readFileSync(join(folder, file.name), 'utf8').trim());
}

const missing = new Map(
  readdirSync(MISSING)
    .filter((file) => file.endsWith('.txt'))
    .map((file) => [file, readFileSync(join(MISSING, file), 'utf8').trim()]),
);

function describe({ name, version, license, repository, manifest_path: manifest }) {
  const ours = `${name}-${version}.txt`;
  const texts = [...textsIn(dirname(manifest)), ...(missing.has(ours) ? [missing.get(ours)] : [])];
  if (!texts.length) throw new Error(`${name} ${version} brings no licence. Put it into ${join(MISSING, ours)}`);
  return [LINE, `${name} ${version} (${license})\n${repository ?? ''}`, ...texts].join('\n\n');
}

const others = [...partsOf(resolve.root)].filter((id) => id !== resolve.root);
const parts = packages.filter(({ id }) => others.includes(id)).sort((one, other) => one.name.localeCompare(other.name));
const old = [...missing.keys()].filter((file) => !parts.some(({ name, version }) => file === `${name}-${version}.txt`));
if (old.length) throw new Error(`husub no longer contains these: ${old.join(', ')}. What does the new version need?`);
console.log(`husub contains these parts that others have made, and the standard library of Rust. Thank you!\n
${parts.map(describe).join('\n\n')}`);
