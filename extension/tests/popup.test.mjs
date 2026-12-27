// The small window behind the toolbar button.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { openPage, openPopup } from './pretend.mjs';

const working = { state: 'busy', done: 1, total: 4, detail: '1 of 4 parts ready' };

test('shows how far the subtitles are, and keeps up', async () => {
  const popup = await openPopup();
  popup.page.postMessage(working);
  assert.equal(popup.part('switch').attributes['aria-checked'], 'true');
  assert.equal(popup.part('text').textContent, '1 of 4 parts ready');
  assert.deepEqual([popup.part('bar').hidden, popup.part('bar').value, popup.part('bar').max], [false, 1, 4]);
  popup.page.postMessage({ state: 'on', done: 4, total: 4, detail: 'finished' });
  assert.deepEqual([popup.part('text').textContent, popup.part('bar').hidden], ['finished', true]);
  popup.page.postMessage({ state: 'off', done: 0, total: 0, detail: '' });
  assert.equal(popup.part('switch').attributes['aria-checked'], 'false');
  assert.equal(popup.part('text').textContent, 'Made on this computer when switched on');
});

test('shows what went wrong', async () => {
  const popup = await openPopup();
  popup.page.postMessage({ state: 'failed', done: 0, total: 0, detail: 'It broke.' });
  assert.equal(popup.part('text').textContent, 'It broke.');
  assert.equal(popup.part('switch').attributes['aria-checked'], 'false');
});

test('the switch does the same as the button in the player', async () => {
  const popup = await openPopup();
  popup.page.postMessage(working);
  popup.part('switch').emit('click');
  assert.deepEqual(popup.heard, [{ type: 'switch' }]);
});

test('without a video there is nothing to switch on', async () => {
  const elsewhere = await openPopup();
  elsewhere.page.postMessage({ state: 'none' });
  assert.deepEqual([elsewhere.part('switch').disabled, elsewhere.part('text').textContent], [true, 'Open a video first']);
  const page = openPage();
  page.goTo('https://www.youtube.com/');
  assert.equal(page.openPopup().seen.at(-1).state, 'none');
});

test('a tab that does not answer is not on YouTube, or was open before husub was installed', async () => {
  const popup = await openPopup({ isYouTube: false });
  assert.equal(popup.part('switch').disabled, true);
  assert.equal(popup.part('text').textContent, 'Open a video on YouTube. If one is open, reload the page.');
});

test('a page that is still loading is there as soon as it answers', async () => {
  const popup = await openPopup({ isYouTube: false });
  await popup.wait(500);
  popup.isYouTube = true;
  await popup.wait(500);
  popup.page.postMessage(working);
  assert.equal(popup.part('text').textContent, '1 of 4 parts ready');
  assert.equal(popup.part('switch').disabled, false);
  popup.part('switch').emit('click');
  assert.deepEqual(popup.heard, [{ type: 'switch' }]);
});

test('a screen reader hears only once that there is no answer', async () => {
  const popup = await openPopup({ isYouTube: false });
  for (let again = 0; again < 3; again += 1) await popup.wait(500);
  assert.equal(popup.part('text').history.length, 1);
});

test('remembers the text size', async () => {
  const popup = await openPopup({ settings: { size: 'large' } });
  assert.deepEqual(['small', 'medium', 'large'].map((size) => popup.part(size).checked), [false, false, true]);
  popup.part('small').emit('change');
  assert.deepEqual(popup.saved, { size: 'small' });
});
