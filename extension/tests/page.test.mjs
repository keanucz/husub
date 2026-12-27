// What the viewer sees. Run with: node --test 'extension/tests/*.test.mjs'
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { VIDEO, link, openPage } from './pretend.mjs';

// A line every 3 seconds, on screen for 2.8 of them, in pieces of 60 seconds.
const line = (number) => ({ s: number * 3 + 1, e: number * 3 + 3.8, t: `line ${number}`, o: '' });
const piece = (from) => ({
  type: 'lines', video: VIDEO, from, to: from + 60, lines: Array.from({ length: 20 }, (_, index) => line(from / 3 + index)),
});
const progress = (status, done = 0, total = 2, message = '') => ({ type: 'progress', video: VIDEO, status, done, total, message });

/** A page with subtitles switched on and everything finished. */
function finishedPage() {
  const page = openPage();
  page.press();
  for (const update of [piece(0), piece(60), progress('done', 2)]) page.helper.postMessage(update);
  return page;
}

test('the button sits next to YouTube\'s own subtitles button', () => {
  const page = openPage();
  const names = page.player.children[0].children.map((child) => child.className);
  assert.deepEqual(names, ['ytp-subtitles-button', 'ytp-button hsb-button', 'ytp-settings-button']);
  assert.equal(page.button.attributes['aria-pressed'], 'false');
});

test('the button is added once the player turns up, even if YouTube has no subtitles button there', async () => {
  const page = openPage({ isLate: true });
  await page.play(3000);
  assert.equal(page.button, null);
  const [controls] = page.player.children;
  controls.children[0].remove();
  page.showPlayer();
  await page.play(600);
  assert.deepEqual(controls.children.map((child) => child.className), ['ytp-button hsb-button', 'ytp-settings-button']);
});

test('the page is left alone between lines instead of being woken for every frame', async () => {
  const page = finishedPage();
  await page.play(5000);
  page.wakes = 0;
  await page.play(60000);
  assert.ok(page.wakes <= 90, `woke the page ${page.wakes} times in a minute`);
});

for (const rate of [1, 2]) {
  test(`every line starts and ends on time at ${rate}x speed`, async () => {
    const page = finishedPage();
    page.speed(rate);
    const times = Array.from({ length: 40 }, (_, number) => line(number)).flatMap(({ s, e }) => [s, e]);
    let shown = '';
    const off = [];
    for (let step = 0; step < 4000; step++) {
      await page.play(10);
      if (page.caption.textContent === shown) continue;
      shown = page.caption.textContent;
      off.push(Math.min(...times.map((time) => Math.abs(time - page.video.currentTime))) / rate);
    }
    assert.ok(off.length > 20, `only ${off.length} changes seen`);
    assert.ok(Math.max(...off) <= 0.06, `a line was ${Math.max(...off).toFixed(3)} s off`);
  });
}

test('jumping, pausing and carrying on show the right line at once', async () => {
  const page = finishedPage();
  await page.play(2700);
  assert.equal(page.caption.textContent, 'line 0');
  page.seek(31.5);
  assert.equal(page.caption.textContent, 'line 10');
  page.pause();
  page.seek(61.5);
  assert.equal(page.caption.textContent, 'line 20');
  page.wakes = 0;
  await page.play(30000);
  assert.equal(page.wakes, 0, 'a paused video needs no work');
  page.resume();
  await page.play(3000);
  assert.equal(page.caption.textContent, 'line 21');
});

for (const mark of ['ad-showing', 'ad-interrupting']) {
  test(`an advert (${mark}) gets no subtitles and does not change what is made next`, async () => {
    const page = openPage();
    page.pause();
    page.seek(61.5);
    page.press();
    for (const update of [piece(60), progress('working', 1)]) page.helper.postMessage(update);
    page.resume();
    await page.play(1000);
    assert.equal(page.caption.textContent, 'line 20');

    const before = page.caption.history.length;
    page.startAdvert(mark);
    await page.play(8000);
    page.helper.postMessage(progress('working', 1));
    assert.deepEqual(page.caption.history.slice(before), [''], 'no lines from the start of the video over the advert');
    assert.equal(page.message.textContent, '', 'nor a message');
    assert.ok(page.positions().every((position) => position >= 61.5), JSON.stringify(page.positions()));

    page.endAdvert();
    await page.play(1000);
    assert.equal(page.caption.textContent, 'line 20');
  });
}

test('says what is going on until the part being watched is ready', async () => {
  const page = openPage();
  page.press();
  await page.play(10);
  assert.equal(page.message.textContent, 'Getting the sound…');
  page.helper.postMessage(progress('working'));
  assert.equal(page.message.textContent, 'Making subtitles…');
  await page.play(2000);
  page.helper.postMessage(piece(0));
  assert.deepEqual([page.message.textContent, page.caption.textContent], ['', 'line 0']);

  page.seek(90);
  assert.equal(page.message.textContent, 'Making subtitles…');
  page.helper.postMessage(piece(60));
  assert.equal(page.message.textContent, '');
});

test('the icon is an outline, fills up while subtitles are made, and is solid when they are finished', () => {
  const page = openPage();
  const icon = () => [page.button.dataset.state, page.button.style['--made']];
  assert.deepEqual(icon(), ['off', '0%']);
  page.press();
  assert.deepEqual(icon(), ['busy', '12%'], 'pressing it shows at once');
  page.helper.postMessage(progress('working', 1, 4));
  assert.deepEqual(icon(), ['busy', '34%']);
  page.helper.postMessage(progress('done', 4, 4));
  assert.deepEqual(icon(), ['on', '100%']);
  page.press();
  assert.deepEqual(icon(), ['off', '0%']);
});

test('the label of the button says how far it is', () => {
  const page = openPage();
  const label = () => page.button.attributes['aria-label'];
  assert.equal(label(), 'English subtitles');
  page.press();
  assert.equal(label(), 'English subtitles: getting the sound');
  page.helper.postMessage(progress('working', 1, 4));
  assert.equal(label(), 'English subtitles: 1 of 4 parts ready');
  page.helper.postMessage(progress('done', 4, 4));
  assert.equal(label(), 'English subtitles: finished');
});

test('a jump is passed on, so that part is made first, even before the video has loaded there', async () => {
  const page = openPage();
  page.press();
  page.helper.postMessage(progress('working'));
  page.pause();
  page.seek(100, { isLoaded: false });
  await page.play(300);
  assert.deepEqual(page.helper.heard.at(-1), { type: 'position', video: VIDEO, position: 100 });
});

test('dragging the progress bar only passes on where it ends', async () => {
  const page = openPage();
  page.press();
  page.pause();
  const before = page.positions().length;
  for (const place of [50, 60, 70, 80, 90]) {
    page.seek(place, { isLoaded: false });
    await page.play(100);
  }
  await page.play(300);
  assert.deepEqual(page.positions().slice(before), [90]);
});

test('when the subtitles are finished the helper is let go, and they stay', async () => {
  const page = finishedPage();
  assert.equal(page.open, 0);
  await page.play(4500);
  assert.equal(page.caption.textContent, 'line 1');
});

test('switching off stops everything', async () => {
  const page = openPage();
  page.press();
  for (const update of [piece(0), progress('working', 1)]) page.helper.postMessage(update);
  await page.play(2000);
  page.press();
  assert.deepEqual([page.open, page.caption.textContent, page.message.textContent], [0, '', '']);
  page.wakes = 0;
  await page.play(20000);
  assert.equal(page.wakes, 0);
});

test('switching off and on again quickly leaves one connection open', async () => {
  const page = openPage();
  for (let press = 0; press < 5; press++) page.press();
  await page.play(10000);
  assert.deepEqual([page.open, page.connections.length], [1, 3]);
});

test('another video starts with subtitles off', async () => {
  const page = openPage();
  page.press();
  page.goTo(`${link(VIDEO)}&t=30`);
  assert.equal(page.open, 1, 'the same video at another time is still the same video');
  page.goTo(link('xyzXYZ98_-a'));
  assert.deepEqual([page.open, page.button.dataset.state], [0, 'off']);
  page.press();
  assert.equal(page.helper.heard[0].video, 'xyzXYZ98_-a');
});

test('the lines of a video are gone as soon as the next one is on its way', async () => {
  const page = finishedPage();
  await page.play(2000);
  assert.equal(page.caption.textContent, 'line 0');
  page.leaveFor(link('xyzXYZ98_-a'));
  assert.equal(page.caption.textContent, '');
});

test('after a detour, in the miniplayer for instance, the subtitles are on again', () => {
  const page = openPage();
  const detour = (...stops) => { for (const stop of [...stops, link(VIDEO)]) page.goTo(stop); };
  page.press();
  detour('https://www.youtube.com/');
  assert.deepEqual([page.open, page.button.dataset.state], [1, 'busy']);
  detour('https://www.youtube.com/', link('xyzXYZ98_-a'));
  assert.deepEqual([page.open, page.button.dataset.state], [0, 'off'], 'but not after another video');
  page.press();
  page.press();
  detour('https://www.youtube.com/');
  assert.deepEqual([page.open, page.button.dataset.state], [0, 'off'], 'and not after they were switched off');
});

test('a page that the Back button takes out of the browser\'s memory carries on', async () => {
  const page = openPage();
  page.press();
  page.helper.postMessage(progress('working'));
  page.comeBack();
  assert.deepEqual([page.open, page.connections.length, page.helper.heard[0].type], [1, 2, 'watch']);
  page.press();
  page.comeBack();
  assert.equal(page.open, 0);
});

test('subtitles that are switched on before the player is there turn up in it', async () => {
  const page = openPage({ isLate: true });
  page.openPopup().say({ type: 'switch' });
  page.showPlayer();
  await page.play(600);
  assert.equal(page.button?.dataset.state, 'busy');

  const slow = openPage({ isLate: true });
  await slow.play(60000);
  slow.showPlayer();
  slow.openPopup().say({ type: 'switch' });
  assert.equal(slow.button?.dataset.state, 'busy', 'even if the player took very long');
});

test('pages without a video are left alone', () => {
  const page = openPage();
  page.press();
  page.goTo('https://www.youtube.com/');
  assert.equal(page.open, 0);
  page.press();
  assert.equal(page.connections.length, 1);
});

test('a helper that stops is started again and carries on', async () => {
  const page = openPage();
  page.press();
  for (const update of [piece(0), progress('working', 1)]) page.helper.postMessage(update);
  page.helper.postMessage({ type: 'helper-gone', problem: 'stopped' });
  assert.equal(page.open, 0);
  await page.play(2500);
  assert.deepEqual([page.open, page.connections.length], [1, 2]);
  for (const update of [piece(0), piece(60), progress('done', 2)]) page.helper.postMessage(update);
  assert.equal(page.button.dataset.state, 'on');
});

test('a helper that stops at the same part every time is given up on', async () => {
  const page = openPage();
  page.press();
  for (let time = 0; time < 10 && page.helper.isOpen; time++) {
    // What was finished before is sent again after every start.
    for (const update of [piece(0), progress('working', 1)]) page.helper.postMessage(update);
    page.helper.postMessage({ type: 'helper-gone', problem: 'stopped' });
    await page.play(2500);
  }
  assert.deepEqual([page.connections.length, page.button.dataset.state], [4, 'failed']);
});

test('a helper that gets further every time may stop as often as it likes', async () => {
  const page = openPage();
  page.press();
  for (let part = 0; part < 6; part++) {
    page.helper.postMessage(piece(part * 60));
    page.helper.postMessage({ type: 'helper-gone', problem: 'stopped' });
    await page.play(2500);
  }
  assert.deepEqual([page.connections.length, page.button.dataset.state], [7, 'busy']);
});

test('trouble halfway leaves the lines that are finished', async () => {
  const page = openPage();
  page.press();
  const { helper } = page;
  for (const update of [piece(0), progress('working', 1), progress('failed', 1, 2, 'It broke.')]) helper.postMessage(update);
  assert.equal(page.player.dataset.husub, 'on', 'YouTube\'s own subtitles stay away');
  await page.play(2000);
  assert.deepEqual([page.button.dataset.state, page.caption.textContent], ['failed', 'line 0']);
  await page.play(3000);
  assert.equal(page.caption.textContent, 'line 1');
  page.goTo(link('xyzXYZ98_-a'));
  assert.deepEqual([page.caption.textContent, page.player.dataset.husub], ['', undefined]);
});

test('without any finished line, trouble leaves YouTube\'s own subtitles alone', () => {
  const page = openPage();
  page.press();
  page.helper.postMessage(progress('failed', 0, 0, 'It broke.'));
  assert.equal(page.player.dataset.husub, undefined);
});

test('a helper that keeps stopping is given up on', async () => {
  const page = openPage();
  page.press();
  for (let time = 0; time < 10; time++) {
    if (page.helper.isOpen) page.helper.postMessage({ type: 'helper-gone', problem: 'stopped' });
    await page.play(2500);
  }
  assert.equal(page.connections.length, 4);
  assert.equal(page.button.dataset.state, 'failed');
});

test('a missing helper is not asked for again, and the viewer learns what to do', async () => {
  const page = openPage();
  page.press();
  page.helper.postMessage({ type: 'helper-gone', problem: 'missing' });
  assert.match(page.message.textContent, /not installed on this computer/);
  await page.play(30000);
  assert.equal(page.connections.length, 1);
});

test('trouble is explained for a while, stays on the button, and pressing it tries again', async () => {
  const page = openPage();
  page.press();
  page.helper.postMessage(progress('failed', 0, 0, 'Live streams are not supported.'));
  assert.deepEqual([page.message.textContent, page.button.dataset.state], ['Live streams are not supported.', 'failed']);
  assert.equal(page.button.attributes['aria-pressed'], 'false');
  await page.play(12000);
  assert.equal(page.message.textContent, '');
  assert.equal(page.button.attributes['aria-label'], 'English subtitles: Live streams are not supported.');
  page.press();
  assert.deepEqual([page.open, page.button.dataset.state], [1, 'busy']);
});

test('the label of the button shows where YouTube shows its own', () => {
  const page = openPage();
  page.layer.getBoundingClientRect = () => ({ left: 100, top: 50, width: 1337, height: 752 });
  page.button.getBoundingClientRect = () => ({ left: 1229, top: 754, width: 48, height: 40 });
  const label = () => [page.label.hidden, page.label.textContent, page.label.style.left, page.label.style.bottom];
  assert.equal(page.label.hidden, true);
  page.label.offsetWidth = 100;
  page.button.emit('mouseenter');
  assert.deepEqual(label(), [false, 'English subtitles', '1153px', '70px']);
  page.label.offsetWidth = 500;
  page.press();
  assert.deepEqual(label(), [false, 'English subtitles: getting the sound', '1075px', '70px'], 'it stays inside the player');
  page.button.emit('mouseleave');
  assert.equal(page.label.hidden, true);
});

test('the label does not repeat what is said over the video', async () => {
  const page = openPage();
  page.button.emit('mouseenter');
  page.press();
  page.helper.postMessage(progress('failed', 0, 0, 'It broke.'));
  assert.deepEqual([page.message.textContent, page.label.hidden], ['It broke.', true]);
  page.button.emit('mouseenter');
  assert.equal(page.label.hidden, true);
  await page.play(12000);
  page.button.emit('mouseenter');
  assert.equal(page.message.textContent, '');
  assert.deepEqual([page.label.textContent, page.label.hidden], ['English subtitles: It broke.', false]);
});

test('a remark about the result is shown for a while', async () => {
  const page = openPage();
  page.press();
  const remark = 'Some lines are still in the original language.';
  for (const update of [piece(0), progress('working', 1, 2, remark)]) page.helper.postMessage(update);
  assert.equal(page.message.textContent, remark);
  await page.play(8000);
  page.helper.postMessage(progress('working', 1, 2, remark));
  await page.play(4000);
  assert.equal(page.message.textContent, '', 'the same remark is not repeated');
});

test('an extension that was updated asks for a fresh page', () => {
  const page = openPage();
  page.refuse = 'Extension context invalidated.';
  page.press();
  assert.equal(page.message.textContent, 'husub was updated. Reload this page to use it.');
});

test('the popup follows along and can switch subtitles on and off', () => {
  const page = openPage();
  const popup = page.openPopup();
  assert.deepEqual(popup.seen.at(-1), { state: 'off', done: 0, total: 0, detail: '' });
  popup.say({ type: 'switch' });
  page.helper.postMessage(progress('working', 1, 4));
  assert.deepEqual(popup.seen.at(-1), { state: 'busy', done: 1, total: 4, detail: '1 of 4 parts ready' });
  popup.close();
  page.press();
  assert.equal(popup.seen.at(-1).state, 'busy', 'a closed popup is not told any more');
});

test('an open popup hears about the video that is on now', () => {
  const page = openPage();
  const popup = page.openPopup();
  page.press();
  page.goTo('https://www.youtube.com/');
  assert.equal(popup.seen.at(-1).state, 'none');
  page.goTo(link('other123456'));
  assert.equal(popup.seen.at(-1).state, 'off');
});

test('the text size is remembered and can change while watching', async () => {
  const page = openPage({ settings: { size: 'large' } });
  await page.play(1);
  assert.equal(page.layer.dataset.size, 'large');
  page.setSize('small');
  assert.equal(page.layer.dataset.size, 'small');
});

test('YouTube\'s own subtitles make room while ours are on', () => {
  const page = openPage();
  assert.equal(page.player.dataset.husub, undefined);
  page.press();
  assert.equal(page.player.dataset.husub, 'on');
  page.press();
  assert.equal(page.player.dataset.husub, undefined);
});
