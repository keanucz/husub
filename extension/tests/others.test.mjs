// The switch in the popup for who may take over if the chosen translator cannot do it.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { account, maker, openPopup, overview } from './pretend.mjs';

const chose = (by, model = '', folder = undefined) => ({ by, model, account: folder });
const CODEX = chose('codex');
const AGY = chose('antigravity');
const CHOSEN = { type: 'chosen' };

/** Opens the popup with a helper program that gives these answers, one for each question. */
const open = (...answers) => openPopup({ helper: () => answers.shift() });
const isOn = (popup) => popup.part('take-over').attributes['aria-checked'] === 'true';
const text = (popup) => popup.part('others').textContent;

test('says who takes over, and in which order', async () => {
  const claude = maker('claude', '', [account('', 'me@example.org'), account('/work', 'me@work.example')]);
  const offers = [claude, maker('codex'), maker('antigravity'), { by: 'ollama', models: ['gemma4:12b'], problem: '' }];
  for (const [chosen, others, expected] of [
    [chose('claude'), [CODEX], 'If Claude cannot: Codex.'],
    [CODEX, [chose('claude', '', '/work'), AGY], 'If Codex cannot: Claude (me@work.example), then Antigravity.'],
    [AGY, [chose('claude', 'sonnet'), CODEX, chose('ollama', 'gemma4:12b')],
      'If Antigravity cannot: Claude (me@example.org, sonnet), then Codex, then gemma4:12b.'],
    [chose('ollama', 'gemma4:12b'), [chose('server', 'big')], 'If gemma4:12b cannot: big.'],
    [chose('ollama', 'gemma4:12b'), [], 'With a model of your own, no company takes over.'],
    [CODEX, [], 'Nobody else can translate here.'],
  ]) {
    const popup = await open(overview({ chosen, others, offers }));
    assert.deepEqual([text(popup), isOn(popup), popup.part('take-over').hidden], [expected, true, false]);
  }
});

test('others can be switched off and on again', async () => {
  const on = overview({ others: [CODEX] });
  const popup = await open(on, CHOSEN, overview({ only: true }), CHOSEN, on);
  await popup.click('take-over');
  assert.deepEqual(popup.asked.slice(1), [
    { to: 'local.husub', type: 'take-over', allowed: false, by: 'claude', model: '', account: '' },
    { to: 'local.husub', type: 'translators' },
  ]);
  assert.deepEqual([isOn(popup), text(popup)], [false, 'If Claude cannot, the lines stay in the original language.']);
  assert.equal(popup.focus, 'take-over', 'the keyboard can go on from there');
  await popup.click('take-over');
  assert.equal(popup.asked.at(-2).allowed, true);
  assert.deepEqual([isOn(popup), text(popup)], [true, 'If Claude cannot: Codex.']);
});

test('stays as it was if that could not be saved', async () => {
  const problem = { type: 'problem', message: 'The disk is full.', wants_key: false };
  const popup = await open(overview({ others: [CODEX] }), problem, overview({ others: [CODEX] }));
  await popup.click('take-over');
  assert.deepEqual([isOn(popup), text(popup)], [true, 'If Claude cannot: Codex.']);
  assert.deepEqual([popup.part('news').textContent, popup.part('take-over').disabled], ['The disk is full.', false]);
});

test('shows who translates now if that is somebody else', async () => {
  const message = 'Somebody else was chosen meanwhile. Please try again.';
  const problem = { type: 'problem', message, wants_key: false };
  const now = overview({ chosen: CODEX, others: [chose('claude')] });
  const popup = await open(overview({ others: [CODEX] }), problem, now);
  await popup.click('take-over');
  assert.deepEqual([popup.chosen(), text(popup), isOn(popup)], ['Codex', 'If Codex cannot: Claude.', true]);
  assert.equal(popup.part('news').textContent, message);
});

test('one change waits for the other', async () => {
  const home = { offers: [{ by: 'server', models: ['big'], problem: '' }], server: 'http://attic:1/v1' };
  for (const [change, said] of [
    [(popup) => popup.click('take-over'), CHOSEN],
    [(popup) => popup.choose('Codex'), CHOSEN],
    [(popup) => popup.submit(), overview({ chosen: chose('server', 'big'), ...home })],
  ]) {
    let answer;
    const answers = [overview({ others: [CODEX] }), new Promise((resolve) => { answer = resolve; })];
    const popup = await openPopup({ helper: () => answers.shift() ?? overview({ others: [CODEX] }) });
    const waiting = () => ['take-over', 'translator', 'use'].map((id) => popup.part(id).disabled);
    await change(popup);
    assert.deepEqual(waiting(), [true, true, true]);
    answer(said);
    await popup.settle();
    assert.deepEqual(waiting(), [false, false, false]);
  }
});

test('cannot be pressed twice at the same time', async () => {
  let save;
  const answers = [overview({ others: [CODEX] }), new Promise((resolve) => { save = resolve; }), overview({ only: true })];
  const popup = await openPopup({ helper: () => answers.shift() });
  await popup.click('take-over');
  await popup.click('take-over');
  assert.deepEqual([popup.asked.length, popup.part('take-over').disabled], [2, true]);
  save(CHOSEN);
  await popup.settle();
  assert.deepEqual([isOn(popup), popup.part('take-over').disabled], [false, false]);
});

test('knows who takes over after another choice', async () => {
  const popup = await open(overview({ others: [CODEX] }), CHOSEN, overview({ chosen: CODEX, others: [chose('claude')] }));
  await popup.choose('Codex');
  assert.equal(popup.asked.at(-1).type, 'translators');
  assert.equal(text(popup), 'If Codex cannot: Claude.');
});

test('only the newest answer counts', async () => {
  const looks = [];
  const answers = [overview({ others: [CODEX] })];
  const helper = ({ type }) => answers.shift() ?? (type === 'translators' ? new Promise((give) => looks.push(give)) : CHOSEN);
  const popup = await openPopup({ helper });
  await popup.choose('Codex');
  assert.equal(text(popup), '…', 'what it said before is wrong now');
  await popup.choose('Claude');
  const [first, second] = looks;
  second(overview({ others: [CODEX, AGY] }));
  await popup.settle();
  first(overview({ chosen: CODEX, others: [chose('claude')] }));
  await popup.settle();
  assert.equal(text(popup), 'If Claude cannot: Codex, then Antigravity.');
});

test('says nothing wrong if the helper does not answer any more', async () => {
  const problem = { type: 'problem', message: 'It broke.', wants_key: false };
  const popup = await open(overview({ others: [CODEX] }), CHOSEN, problem);
  await popup.choose('Codex');
  assert.equal(text(popup), '');
});

test('a new server at home changes who may take over', async () => {
  const chosen = chose('server', 'big');
  const offers = [maker('claude'), { by: 'server', models: ['big'], problem: '' }];
  const popup = await open(overview({ others: [CODEX] }), overview({ chosen, offers, server: 'http://attic:1/v1' }));
  await popup.choose('Another server…');
  await popup.submit();
  assert.equal(text(popup), 'With a model of your own, no company takes over.');
});

test('is not there if the helper is older', async () => {
  const { others, only, sign_in, ...older } = overview();
  const popup = await open(older, CHOSEN);
  const isHidden = () => [popup.part('take-over').hidden, popup.part('others').hidden];
  assert.deepEqual(isHidden(), [true, true]);
  assert.ok(!popup.menu().some((line) => /account|Sign in/.test(line)), popup.menu().join());
  await popup.choose('Codex');
  assert.deepEqual(isHidden(), [true, true]);
});

test('comes back as soon as a choice has mended the settings', async () => {
  const broken = overview({ chosen: null, problem: 'settings.json makes no sense.' });
  const popup = await open(broken, CHOSEN, overview({ chosen: CODEX, others: [chose('claude')] }));
  assert.deepEqual([popup.part('take-over').hidden, popup.part('others').hidden], [true, true]);
  await popup.choose('Codex');
  assert.deepEqual([popup.part('take-over').hidden, text(popup)], [false, 'If Codex cannot: Claude.']);
});
