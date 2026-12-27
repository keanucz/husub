// The two folders that the browsers load.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdtempSync, readFileSync, rmSync, symlinkSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';

import { CHROME_ID, build } from '../build.mjs';

const folder = mkdtempSync(join(tmpdir(), 'husub-build-'));
after(() => rmSync(folder, { recursive: true }));
build(folder);
const manifest = (browser) => JSON.parse(readFileSync(join(folder, browser, 'manifest.json'), 'utf8'));

for (const browser of ['firefox', 'chrome']) {
  test(`every file the ${browser} manifest names is there`, () => {
    const { action, background, content_scripts: [page], icons } = manifest(browser);
    const scripts = background.scripts ?? [background.service_worker];
    for (const file of [action.default_popup, ...scripts, ...page.js, ...page.css, ...Object.values(icons)]) {
      assert.ok(existsSync(join(folder, browser, file)), file);
    }
  });
}

test('each browser only gets the settings it knows', () => {
  const [firefox, chrome] = [manifest('firefox'), manifest('chrome')];
  assert.equal(firefox.browser_specific_settings.gecko.id, 'husub@local');
  assert.deepEqual([firefox.key, firefox.background.service_worker], [undefined, undefined]);
  assert.deepEqual([chrome.browser_specific_settings, chrome.background.scripts], [undefined, undefined]);
});

test('Chrome always gives the extension the same id, which the helper needs to know', () => {
  // Chrome's own recipe: the first half of the key's SHA-256, written with the letters a to p.
  const hash = createHash('sha256').update(Buffer.from(manifest('chrome').key, 'base64')).digest('hex');
  const id = [...hash.slice(0, 32)].map((digit) => String.fromCharCode(97 + parseInt(digit, 16))).join('');
  assert.equal(id, CHROME_ID);
});

test('the helper lets these two extensions talk to it, and nobody else', () => {
  const helper = readFileSync(new URL('../../helper/src/install/browsers.rs', import.meta.url), 'utf8');
  const [code] = helper.split('#[cfg(test)]');
  const { id } = manifest('firefox').browser_specific_settings.gecko;
  assert.deepEqual(code.match(/"[^"]*@[^"]*"|"chrome-extension:[^"]*"/g), [`"${id}"`, `"chrome-extension://${CHROME_ID}/"`]);
});

test('from the command line it builds in the given folder and says so', () => {
  const target = join(folder, 'elsewhere');
  const said = execFileSync('node', [fileURLToPath(new URL('../build.mjs', import.meta.url)), target], { encoding: 'utf8' });
  assert.equal(said, `The extension for each browser is in ${target}\n`);
  assert.ok(existsSync(join(target, 'firefox/manifest.json')));
});

test('builds as well if there is a link on the way to it', () => {
  const [link, target] = ['link', 'through the link'].map((name) => join(folder, name));
  // Windows lets everybody make this kind of link.
  symlinkSync(fileURLToPath(new URL('..', import.meta.url)), link, 'junction');
  execFileSync('node', [join(link, 'build.mjs'), target]);
  assert.ok(existsSync(join(target, 'firefox/manifest.json')));
});

test('knows where to read more about it', () => {
  assert.match(manifest('firefox').homepage_url, /^https:\/\/github\.com\//);
});

test('asks for no more access than it needs', () => {
  for (const browser of ['firefox', 'chrome']) {
    const { permissions, host_permissions: hosts, content_scripts: pages } = manifest(browser);
    assert.deepEqual([permissions, hosts], [['nativeMessaging', 'storage'], undefined]);
    assert.deepEqual(pages.flatMap((page) => page.matches), ['https://www.youtube.com/*']);
  }
});
