// The user's Claude accounts in the popup. Only one of them ever translates, and that is the one they have chosen.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { account, maker, openPopup, overview } from './pretend.mjs';

const WORK = '/Users/me/.claude-work';
const SIGN_IN = 'CLAUDE_CONFIG_DIR=~/.claude-2 claude auth login';
const MINE = account('', 'me@example.org');
const TWO = [MINE, account(WORK, 'me@work.example')];
const at = (folder, model = '') => ({ by: 'claude', model, account: folder });

/** Opens the popup with these accounts, and gives these answers to whatever is asked after that. */
const open = (accounts, said = {}, ...answers) => {
  const problem = accounts?.every((one) => one.problem) ? 'not signed in' : '';
  const offers = [maker('claude', problem, accounts), maker('codex')];
  const all = [overview({ offers, sign_in: SIGN_IN, ...said }), ...answers];
  return openPopup({ helper: () => all.shift() ?? overview({ offers, ...said }) });
};

test('every Claude account has a line of its own', async () => {
  const popup = await open(TWO);
  assert.deepEqual(popup.menu(), [
    'Claude (me@example.org)', 'Claude (me@work.example)', 'Codex', 'Another Claude account…', 'Another server…',
  ]);
  assert.equal(popup.chosen(), 'Claude (me@example.org)', 'nobody has said which one, so it is the usual one');
  assert.equal((await open(TWO, { chosen: at(WORK) })).chosen(), 'Claude (me@work.example)');
});

test('one account needs no name in the menu, but the tooltip has it', async () => {
  const popup = await open([MINE]);
  assert.deepEqual(popup.menu(), ['Claude', 'Codex', 'Another Claude account…', 'Another server…']);
  popup.part('translator').emit('mouseenter');
  assert.equal(popup.part('translator').title, 'Claude (me@example.org)');
});

test('tells the helper which account should translate', async () => {
  const chosen = { type: 'chosen' };
  const popup = await open(TWO, {}, chosen, overview(), chosen, overview(), chosen);
  const asked = () => popup.asked.findLast(({ type }) => type === 'translate-with');
  await popup.choose('Claude (me@work.example)');
  assert.deepEqual(asked(), { to: 'local.husub', type: 'translate-with', by: 'claude', model: '', account: WORK });
  await popup.choose('Claude (me@example.org)');
  assert.equal(asked().account, '', 'the usual one has to be said too, or the one from before would stay');
  await popup.choose('Codex');
  assert.deepEqual(asked(), { to: 'local.husub', type: 'translate-with', by: 'codex', model: '' });
});

test('a model that was chosen in a terminal belongs to its account', async () => {
  const popup = await open(TWO, { chosen: at(WORK, 'sonnet') });
  assert.deepEqual(popup.menu().slice(0, 3), [
    'Claude (me@example.org)', 'Claude (me@work.example)', 'Claude (me@work.example, sonnet)',
  ]);
  assert.equal(popup.chosen(), 'Claude (me@work.example, sonnet)');
});

test('says how to add an account, because only a terminal can do that', async () => {
  const popup = await open(TWO, {}, { type: 'chosen' });
  assert.equal(popup.part('account').hidden, true);
  await popup.choose('Another Claude account…');
  assert.equal(popup.asked.length, 1, 'there is nothing to tell the helper');
  assert.deepEqual([popup.part('account').hidden, popup.part('server').hidden, popup.focus], [false, true, 'copy']);
  assert.equal(popup.part('command').textContent, SIGN_IN);
  assert.match(popup.part('news').textContent, /in a terminal/);

  await popup.click('copy');
  assert.deepEqual([popup.copied, popup.part('copy').textContent], [SIGN_IN, 'Copied']);
  assert.equal(popup.selected, SIGN_IN, 'the keyboard can copy it as well');
  await popup.choose('Another server…');
  assert.deepEqual([popup.part('account').hidden, popup.part('server').hidden], [true, false]);
  await popup.choose('Codex');
  assert.deepEqual([popup.part('account').hidden, popup.part('server').hidden], [true, true]);
});

test('says at once how to sign in again if nobody is signed in to the one that was chosen', async () => {
  const gone = account(WORK, '~/.claude-work', 'not signed in');
  const popup = await open([MINE, gone], { chosen: at(WORK) });
  assert.equal(popup.chosen(), 'Claude (~/.claude-work, not signed in), off');
  assert.match(popup.part('news').textContent, /^Claude \(~\/.claude-work\) cannot translate: not signed in\. .*terminal/);
  assert.deepEqual([popup.part('account').hidden, popup.part('command').textContent], [false, SIGN_IN]);
  await popup.choose('Claude (me@example.org)');
  assert.equal(popup.part('account').hidden, true);
});

test('offers to sign in if nobody is signed in to Claude at all', async () => {
  const nobody = account('', '', 'not signed in');
  const popup = await open([nobody], { chosen: { by: 'codex', model: '' } });
  assert.deepEqual(popup.menu(), ['Claude (not signed in), off', 'Codex', 'Sign in to Claude…', 'Another server…']);
  assert.deepEqual([popup.part('account').hidden, popup.part('news').textContent], [true, ''], 'Codex translates');
});

test('there is nothing to sign in to without Claude Code', async () => {
  const offers = [maker('claude', 'not installed'), maker('codex')];
  for (const chosen of [at(''), at(WORK)]) {
    const popup = await open(undefined, { offers, sign_in: '', chosen });
    assert.deepEqual(popup.menu(), ['Claude (not installed), off', 'Codex', 'Another server…']);
    assert.equal(popup.chosen(), 'Claude (not installed), off');
    assert.equal(popup.part('news').textContent, 'Claude cannot translate: not installed.');
  }
});
