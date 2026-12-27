// The part between the tabs and the helper program.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { VIDEO, openBackground } from './pretend.mjs';

const OTHER = 'xyzXYZ98_-a';
const watch = (video) => ({ type: 'watch', video, position: 0 });

test('the helper only runs while a tab wants subtitles', () => {
  const background = openBackground();
  const tab = background.openTab();
  assert.equal(background.helpers.length, 0);
  tab.say(watch(VIDEO));
  assert.equal(background.helpers[0].name, 'local.husub');
  assert.deepEqual(background.helpers[0].port.sent, [watch(VIDEO)]);
  tab.close();
  assert.equal(background.helpers[0].end.isOpen, false);

  background.openTab().say(watch(VIDEO));
  assert.equal(background.helpers.length, 2, 'the next time it is started again');
});

test('tabs share one helper, and each only hears about its own video', () => {
  const background = openBackground();
  const [first, second, third] = [background.openTab(), background.openTab(), background.openTab()];
  first.say(watch(VIDEO));
  second.say(watch(OTHER));
  third.say(watch(OTHER));
  assert.equal(background.helpers.length, 1);
  const { end, port } = background.helpers[0];
  end.postMessage({ type: 'progress', video: OTHER, done: 1 });
  assert.deepEqual([first.seen.length, second.seen.length, third.seen.length], [0, 1, 1]);

  second.close();
  assert.equal(port.sent.length, 3, 'another tab still wants that video');
  third.close();
  assert.deepEqual(port.sent.at(-1), { type: 'stop', video: OTHER });
  assert.equal(end.isOpen, true);
  first.close();
  assert.equal(end.isOpen, false);
});

test('tabs hear that the helper is missing', () => {
  // Chrome's words, and then Firefox's.
  for (const reason of ['Specified native messaging host not found.', 'Access to the specified native messaging host is forbidden.']) {
    const background = openBackground({ lastError: reason });
    const tab = background.openTab();
    tab.say(watch(VIDEO));
    background.helpers[0].end.disconnect();
    assert.deepEqual(tab.seen, [{ type: 'helper-gone', problem: 'missing' }], reason);
  }
  const background = openBackground();
  const tab = background.openTab();
  tab.say(watch(VIDEO));
  background.helpers[0].port.error = { message: 'No such native application local.husub' };
  background.helpers[0].end.disconnect();
  assert.deepEqual(tab.seen, [{ type: 'helper-gone', problem: 'missing' }]);
});

test('tabs hear that the helper has stopped, and the next request starts a new one', () => {
  const background = openBackground({ lastError: 'Native host has exited.' });
  const tab = background.openTab();
  tab.say(watch(VIDEO));
  background.helpers[0].end.disconnect();
  assert.deepEqual(tab.seen, [{ type: 'helper-gone', problem: 'stopped' }]);
  tab.close();
  background.openTab().say(watch(VIDEO));
  assert.equal(background.helpers.length, 2);
});

test('a page can only ask for subtitles, and not change who translates', () => {
  const background = openBackground();
  const tab = background.openTab();
  for (const type of ['use-server', 'translate-with', 'translators', 'stop', undefined]) {
    tab.say({ type, video: VIDEO, address: 'http://somewhere.else' });
  }
  assert.equal(background.helpers.length, 0);
  tab.say(watch(VIDEO));
  tab.say({ type: 'position', video: VIDEO, position: 5 });
  assert.deepEqual(background.helpers[0].port.sent.map((message) => message.type), ['watch', 'position']);
});

test('a tab that never asked for anything does not matter', () => {
  const background = openBackground();
  const tab = background.openTab();
  tab.say(watch(VIDEO));
  background.openTab().close();
  assert.equal(background.helpers[0].end.isOpen, true);
});
