// The row of the popup that shows who translates. Only the helper program knows who can, and it remembers the choice.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { openPopup } from './pretend.mjs';

const CLAUDE = { by: 'claude', model: '' };
const maker = (by, problem = '') => ({ by, models: [], problem });
const MAKERS = [maker('claude'), maker('codex', 'not installed'), maker('antigravity')];
const OLLAMA = { by: 'ollama', models: ['gemma4:12b', 'qwen3.8:27b'], problem: '' };
const PLACE = 'http://localhost:1234/v1';
const COUNTS = 'Counts from the next part on. Finished subtitles stay as they are.';

const overview = ({ chosen = CLAUDE, offers = [...MAKERS, OLLAMA], server = null, problem = '' } = {}) =>
  ({ type: 'translators', chosen, offers, server, problem });

/** Opens the popup with a helper program that gives these answers, one for each question. */
const open = (...answers) => openPopup({ helper: () => answers.shift() });

test('offers everybody who can translate', async () => {
  const popup = await open(overview());
  assert.deepEqual(popup.asked, [{ to: 'local.husub', type: 'translators' }]);
  assert.deepEqual(popup.menu(), [
    'Claude', 'Codex (not installed), off', 'Antigravity', 'Ollama: gemma4:12b', 'Ollama: qwen3.8:27b', 'Another server…',
  ]);
  assert.deepEqual([popup.chosen(), popup.part('translator').disabled], ['Claude', false]);
  assert.deepEqual([popup.part('server').hidden, popup.part('help').hidden], [true, true]);
  await popup.wait(60_000);
  assert.deepEqual(popup.part('news').history.filter(Boolean), [], 'there is nothing to tell');
});

test('waits for the helper before anything can be chosen, and says so if that takes a while', async () => {
  const popup = await openPopup();
  assert.equal(popup.part('translator').disabled, true);
  await popup.wait(299);
  assert.equal(popup.part('news').textContent, '');
  await popup.wait(1);
  assert.equal(popup.part('news').textContent, 'Looking for translators…');
});

test('tells the helper at once who should translate', async () => {
  const popup = await open(overview(), { type: 'chosen' }, { type: 'chosen' });
  await popup.choose('Ollama: gemma4:12b');
  assert.deepEqual(popup.asked.at(-1), { to: 'local.husub', type: 'translate-with', by: 'ollama', model: 'gemma4:12b' });
  assert.equal(popup.part('news').textContent, COUNTS);
  await popup.choose('Antigravity');
  assert.deepEqual(popup.asked.at(-1), { to: 'local.husub', type: 'translate-with', by: 'antigravity', model: '' });
});

test('goes back to the last choice if a new one could not be saved', async () => {
  const problem = { type: 'problem', message: 'The disk is full.', wants_key: false };
  for (const answer of [problem, { ...problem, message: 'It is still full.' }]) {
    const popup = await open(overview(), { type: 'chosen' }, problem, answer);
    await popup.choose('Antigravity');
    await popup.choose('Ollama: gemma4:12b');
    assert.deepEqual([popup.chosen(), popup.part('news').textContent], ['Antigravity', 'The disk is full.']);
  }
});

test('nobody else can be chosen until a choice is saved', async () => {
  const answers = [overview()];
  const popup = await openPopup({ helper: () => answers.shift() });
  const menu = popup.part('translator');
  for (const answer of [{ type: 'chosen' }, { type: 'problem', message: 'No.', wants_key: false }]) {
    let give;
    answers.push(new Promise((resolve) => { give = resolve; }), overview());
    popup.focus = 'nothing, because it is switched off';
    await popup.choose('Antigravity');
    assert.equal(menu.disabled, true);
    give(answer);
    await popup.settle();
    assert.deepEqual([menu.disabled, popup.focus], [false, 'translator'], 'the keyboard can go on from there');
    answers.length = 0;
  }
});

test('words only go to the server that the menu shows', async () => {
  const server = { by: 'server', models: ['big', 'small'], problem: '' };
  const chosen = { by: 'server', model: 'big' };
  const refused = { type: 'problem', message: 'The server was changed meanwhile.', wants_key: false };
  const moved = overview({ chosen, offers: [...MAKERS, { ...server, models: ['other'] }], server: 'https://elsewhere/v1' });
  const popup = await open(overview({ chosen, offers: [...MAKERS, server], server: PLACE }), refused, moved);
  await popup.choose('http://localhost:1234: small');
  const [question, look] = popup.asked.slice(-2);
  assert.deepEqual(question, { to: 'local.husub', type: 'translate-with', by: 'server', model: 'small', server: PLACE });
  assert.deepEqual(look, { to: 'local.husub', type: 'translators' }, 'the menu is out of date');
  assert.ok(popup.menu().includes('elsewhere: other'), popup.menu().join());
  assert.equal(popup.part('news').textContent, refused.message);
});

test('the keyboard opens the menu instead of choosing everybody it passes', async () => {
  const popup = await open(overview());
  const menu = popup.part('translator');
  const opens = (key, held) => {
    menu.isOpen = false;
    const { defaultPrevented } = menu.emit('keydown', { key, ...held });
    assert.equal(menu.isOpen, defaultPrevented, key);
    return defaultPrevented;
  };
  for (const key of ['ArrowDown', 'ArrowUp', 'ArrowLeft', 'ArrowRight', 'PageDown', 'PageUp', 'Home', 'End', 'c', 'Á']) {
    assert.ok(opens(key), key);
  }
  for (const key of ['Tab', 'Enter', ' ', 'Escape', 'Shift', 'F5']) assert.ok(!opens(key), key);
  for (const held of [{ ctrlKey: true }, { metaKey: true }, { altKey: true }]) assert.ok(!opens('w', held));
});

test('a name that is too long for the closed menu is in its tooltip', async () => {
  const popup = await open(overview(), { type: 'chosen' });
  const menu = popup.part('translator');
  menu.emit('mouseenter');
  assert.equal(menu.title, 'Claude');
  await popup.choose('Ollama: qwen3.8:27b');
  menu.emit('mouseenter');
  assert.equal(menu.title, 'qwen3.8:27b');
});

test('says at once why the one that is chosen cannot translate', async () => {
  const chose = (by, model = '') => ({ by, model });
  for (const [chosen, offer, news] of [
    [chose('claude'), maker('claude', 'not installed'), 'Claude cannot translate: not installed.'],
    [chose('claude', 'sonnet'), maker('claude'), ''],
    [chose('ollama', 'gemma4:12b'), OLLAMA, ''],
    [chose('ollama', 'gone:7b'), OLLAMA, 'Ollama cannot translate: gone:7b is gone.'],
    [chose('ollama', 'gone:7b'), maker('ollama', 'no models'), 'Ollama cannot translate: no models.'],
    [chose('server', 'big'), maker('server', 'not available'), 'http://localhost:1234 cannot translate: not available.'],
  ]) {
    const popup = await open(overview({ chosen, offers: [maker('codex', 'not installed'), offer], server: PLACE }));
    assert.equal(popup.part('news').textContent, news);
  }
});

test('shows the one that is chosen even if nobody offers it', async () => {
  for (const [chosen, offer, label] of [
    [{ by: 'claude', model: 'sonnet' }, maker('claude'), 'Claude (sonnet)'],
    [{ by: 'codex', model: '' }, maker('codex', 'not installed'), 'Codex (not installed), off'],
    [{ by: 'ollama', model: 'gone:7b' }, OLLAMA, 'Ollama: gone:7b'],
    [{ by: 'ollama', model: 'gone:7b' }, { by: 'ollama', models: [], problem: 'no models' }, 'Ollama (gone:7b)'],
    [{ by: 'server', model: 'big' }, { by: 'server', models: [], problem: 'not available' }, 'http://localhost:1234 (big)'],
  ]) {
    const popup = await open(overview({ chosen, offers: [offer], server: PLACE }));
    assert.equal(popup.chosen(), label);
  }
});

test('shows when others could read along on the way to a server', async () => {
  for (const [server, label] of [
    ['https://openrouter.ai/api/v1', 'openrouter.ai/api: big'],
    ['http://openrouter.ai/api/v1', 'http://openrouter.ai/api: big'],
  ]) {
    const popup = await open(overview({ offers: [{ by: 'server', models: ['big'], problem: '' }], server }));
    assert.equal(popup.menu()[0], label);
  }
});

test('a choice that cannot be read has to be made again', async () => {
  const popup = await open(overview({ chosen: null, problem: 'settings.json makes no sense.' }), { type: 'chosen' });
  assert.deepEqual([popup.chosen(), popup.part('translator').disabled], [undefined, false]);
  assert.equal(popup.part('news').textContent, 'settings.json makes no sense.');
  await popup.choose('Claude');
  assert.equal(popup.part('news').textContent, COUNTS);
});

test('any other server can be used by its address', async () => {
  const server = { by: 'server', models: ['big', 'small'], problem: '' };
  const after = overview({ chosen: { by: 'server', model: 'big' }, offers: [...MAKERS, server], server: PLACE });
  const popup = await open(overview(), after, { type: 'chosen' });
  await popup.choose('Another server…');
  assert.equal(popup.asked.length, 1, 'there is nothing to tell the helper yet');
  assert.deepEqual([popup.part('server').hidden, popup.focus], [false, 'address']);
  assert.match(popup.part('news').textContent, /address/);

  popup.part('address').value = 'localhost:1234';
  await popup.submit();
  assert.deepEqual(popup.asked.at(-1), { to: 'local.husub', type: 'use-server', address: 'localhost:1234' });
  assert.deepEqual([popup.chosen(), popup.part('server').hidden, popup.focus], ['http://localhost:1234: big', true, 'translator']);
  assert.equal(popup.part('news').textContent, 'big translates from the next part on. The menu has its other models.');
  await popup.choose('http://localhost:1234: small');
  assert.deepEqual(popup.asked.at(-1).model, 'small');
  assert.equal(popup.part('news').textContent, COUNTS);
});

test('names the model that the helper has chosen, whatever the order of the list is', async () => {
  const server = { by: 'server', models: ['big', 'small'], problem: '' };
  const after = overview({ chosen: { by: 'server', model: 'small' }, offers: [server], server: PLACE });
  const popup = await open(overview(), after);
  await popup.choose('Another server…');
  await popup.submit();
  assert.match(popup.part('news').textContent, /^small translates/);
});

test('the server from last time can be changed', async () => {
  const server = { by: 'server', models: ['big'], problem: '' };
  const after = overview({ chosen: { by: 'server', model: 'big' }, offers: [...MAKERS, server], server: PLACE });
  const popup = await open(overview({ server: PLACE }), after);
  await popup.choose('Another server…');
  assert.equal(popup.part('address').value, PLACE);
  await popup.submit();
  assert.equal(popup.part('news').textContent, COUNTS);
});

test('somebody else can still be chosen instead of another server', async () => {
  const popup = await open(overview(), { type: 'chosen' });
  await popup.choose('Another server…');
  await popup.choose('Antigravity');
  assert.deepEqual([popup.chosen(), popup.part('server').hidden], ['Antigravity', true]);
});

test('a key goes along if there is one, and is never kept here', async () => {
  const wants = { type: 'problem', message: 'This server wants a key.', wants_key: true };
  const wrong = { type: 'problem', message: 'Nothing answers at x.', wants_key: false };
  const server = { by: 'server', models: ['big'], problem: '' };
  const popup = await open(overview(), wants, wrong, overview({ offers: [server], server: PLACE }));
  const key = popup.part('key');
  assert.equal(key.attributes.type, 'password');
  await popup.choose('Another server…');
  assert.equal(key.hidden, false, 'some servers say without a key which models they have, but do not translate');
  popup.part('address').value = 'localhost:1234';
  await popup.submit();
  assert.deepEqual([popup.part('news').textContent, popup.focus], ['This server wants a key.', 'key']);

  key.value = 'secret';
  popup.focus = 'use';
  await popup.submit();
  assert.deepEqual([popup.asked.at(-1).key, key.value], ['secret', 'secret'], 'only the address may be wrong');
  assert.deepEqual([popup.part('news').textContent, popup.focus], ['Nothing answers at x.', 'address']);
  await popup.submit();
  assert.deepEqual([key.value, popup.saved], ['', {}]);
});

test('a key that was typed for one server never goes to another', async () => {
  const wants = { type: 'problem', message: 'No.', wants_key: true };
  const popup = await open(overview(), wants, wants, { type: 'chosen' }, wants);
  const [address, key] = [popup.part('address'), popup.part('key')];
  const type = (text) => { address.value = text; address.emit('input'); };
  await popup.choose('Another server…');
  key.value = 'secret';
  type('models.example.org');
  assert.equal(key.value, 'secret', 'some type the key first');
  await popup.submit();
  for (const same of ['https://models.example.org/v1', 'Models.Example.org:8443/v1/']) {
    type(same);
    assert.equal(key.value, 'secret', `${same} is the same computer`);
  }
  await popup.submit();
  assert.equal(popup.asked.at(-1).key, 'secret');
  type('models.example.com');
  assert.equal(key.value, '');

  key.value = 'another one';
  type('models.example.net');
  assert.equal(key.value, 'another one', 'nobody has got this one yet');
  await popup.choose('Antigravity');
  await popup.choose('Another server…');
  assert.equal(key.value, '', 'the form was left');
});

test('that also counts for addresses that were pasted with a space or make no sense here', async () => {
  const wants = { type: 'problem', message: 'No.', wants_key: true };
  for (const [first, same, other] of [
    [' models.example.org', 'models.example.org', 'models.example.com'],
    ['models.example.org\t', ' models.example.org:8443', ' models.example.com'],
    [' https://models.example.org/v1 ', 'models.example.org', 'models.example.org.com'],
    ['models.example.org:99999', null, 'models.example.com:99999'],
  ]) {
    const popup = await open(overview(), wants);
    const [address, key] = [popup.part('address'), popup.part('key')];
    const type = (text) => { address.value = text; address.emit('input'); };
    await popup.choose('Another server…');
    type(first);
    key.value = 'secret';
    await popup.submit();
    assert.equal(popup.asked.at(-1).key, 'secret');
    if (same) type(same);
    assert.equal(key.value, 'secret', `${same} is the same computer`);
    type(other);
    assert.equal(key.value, '', `${first} is another computer than ${other}`);
  }
});

test('nothing can be sent twice while the server is being asked', async () => {
  let answer;
  const answers = [overview(), new Promise((resolve) => { answer = resolve; })];
  const popup = await openPopup({ helper: () => answers.shift() });
  await popup.choose('Another server…');
  await popup.submit();
  assert.deepEqual([popup.part('use').disabled, popup.part('translator').disabled], [true, true]);
  assert.match(popup.part('news').textContent, /^Asking/);
  answer({ type: 'problem', message: 'It said no.', wants_key: false });
  await popup.settle();
  assert.deepEqual([popup.part('use').disabled, popup.part('translator').disabled], [false, false]);
});

test('says how to install the helper if it is missing', async () => {
  const popup = await openPopup({ helper: () => { throw new Error('No such native application local.husub'); } });
  assert.match(popup.part('news').textContent, /not installed on this computer/);
  assert.equal(popup.part('help').hidden, false);
  assert.match(popup.part('help').href, /^https:\/\/github\.com\//);
  assert.equal(popup.part('translator').disabled, true);
});

test('says so too if the helper goes missing while the popup is open', async () => {
  for (const act of [(popup) => popup.choose('Antigravity'), (popup) => popup.submit()]) {
    const answers = [overview()];
    const popup = await openPopup({ helper: () => answers.pop() ?? Promise.reject(new Error('It has gone.')) });
    await act(popup);
    assert.match(popup.part('news').textContent, /not installed on this computer/);
    assert.deepEqual([popup.part('help').hidden, popup.chosen()], [false, 'Claude']);
  }
});

test('a helper from before this version does not answer, and has to be updated', async () => {
  const popup = await openPopup();
  await popup.wait(4999);
  assert.match(popup.part('news').textContent, /^Looking/);
  await popup.wait(1);
  assert.match(popup.part('news').textContent, /^Update the helper/);
  assert.deepEqual([popup.part('translator').disabled, popup.part('help').hidden], [true, false]);
});

test('a helper that answers late is still listened to', async () => {
  let answer;
  const popup = await openPopup({ helper: () => new Promise((resolve) => { answer = resolve; }) });
  await popup.wait(5000);
  answer(overview());
  await popup.settle();
  assert.deepEqual([popup.chosen(), popup.part('news').textContent, popup.part('help').hidden], ['Claude', '', true]);
});
