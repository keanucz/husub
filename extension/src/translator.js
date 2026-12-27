'use strict';

// The row of the popup that shows who translates. Only the helper program knows who can, and it remembers the choice.

const HELPER = 'local.husub';
/** The values of the last lines in the menu. */
const ANOTHER_ACCOUNT = 'another account';
const ANOTHER_SERVER = 'another server';
/** The keys that go on to another line while the menu is closed, in most browsers. */
const MOVES = /^(Arrow(Up|Down|Left|Right)|Page(Up|Down)|Home|End|\S)$/;
/** A server that is switched off can keep the helper waiting. This is when the popup says what it is waiting for. */
const GLANCE_MS = 300;
/** Version 1.0 of the helper says nothing at all when it is asked who can translate. */
const PATIENCE_MS = 5000;

const NEWS = {
  looking: 'Looking for translators…',
  chosen: 'Counts from the next part on. Finished subtitles stay as they are.',
  account: 'Type this in a terminal to sign in, and then open this menu again.',
  server: 'The address of a server, such as LM Studio, llama.cpp, or Ollama on another computer.',
  asking: 'Asking which models it has…',
  missing: 'The helper program is not installed on this computer, or it does not work.',
  old: 'Update the helper program to choose somebody else.',
};

/** The value of the line that was chosen last. */
let chosen = '';
/** The server whose models are in the menu. */
let shown = null;
/** The computer that the key in the form was sent to, or null as long as nobody has got it. */
let keyWentTo = null;

/** The browser starts the helper only for this one question, and ends it again. */
async function ask(question) {
  try {
    return await extension.runtime.sendNativeMessage(HELPER, question);
  } catch {
    return { type: 'problem', message: NEWS.missing, isMissing: true };
  }
}

function tell(news, needsHelp = false) {
  part('news').textContent = news;
  part('help').hidden = !needsHelp;
}

/** Shows one of the two forms, or none. */
function showForm(id) {
  for (const form of ['account', 'server']) part(form).hidden = form !== id;
}

/** Two changes at once could be saved in the wrong order, and an old answer could be shown after a newer one. */
function setWaiting(isWaiting) {
  for (const id of ['translator', 'use', 'take-over']) part(id).disabled = isWaiting;
}

/** Fills the menu with what the helper says. */
function fill(overview) {
  const { chosen: choice, offers, server, sign_in: signIn, problem } = overview;
  const lines = offers.flatMap((offer) => linesFor(offer, choice, server));
  if (signIn) {
    const hasClaude = offers.some(({ by, problem: reason }) => by === 'claude' && !reason);
    lines.push(newLine(ANOTHER_ACCOUNT, hasClaude ? 'Another Claude account…' : 'Sign in to Claude…'));
  }
  const menu = part('translator');
  menu.replaceChildren(...lines, newLine(ANOTHER_SERVER, 'Another server…'));
  chosen = choice ? valueOf(choice.by, choice.model, choice.account) : '';
  menu.value = chosen;
  menu.disabled = false;
  shown = server;
  part('address').value = server ?? '';
  part('command').textContent = signIn ?? '';
  const needsSignIn = isSignedOut(overview);
  showForm(needsSignIn ? 'account' : null);
  tell(problem || [trouble(overview), needsSignIn && NEWS.account].filter(Boolean).join(' '));
  showOthers(overview);
}

function forgetKey() {
  part('key').value = '';
  keyWentTo = null;
}

/** The computer that an address leads to, or '' if that cannot be told. */
function computerIn(address) {
  const pasted = address.trim();
  try {
    return new URL(pasted.includes('://') ? pasted : `http://${pasted}`).hostname;
  } catch {
    return '';
  }
}

/** A key that was refused stays for another try, but nobody else may get it. */
function guardKey({ target }) {
  if (keyWentTo === null) return;
  const computer = computerIn(target.value);
  if (computer === '' || computer !== keyWentTo) forgetKey();
}

/**
 * A choice counts at once, but the keyboard would go through everybody on the way to the one that is meant. So it opens
 * the menu instead, where nothing is chosen before Enter.
 */
function openMenu(event) {
  if (!MOVES.test(event.key) || event.ctrlKey || event.metaKey || event.altKey) return;
  event.preventDefault();
  event.target.showPicker();
}

/** The menu as it was, or as it has to be now if somebody changed something elsewhere. */
async function goBack() {
  const overview = await ask({ type: 'translators' });
  if (overview.type === 'translators') fill(overview);
  else part('translator').value = chosen;
}

async function choose() {
  const menu = part('translator');
  if (menu.value === ANOTHER_SERVER) {
    showForm('server');
    tell(NEWS.server);
    part('address').focus();
    return;
  }
  forgetKey();
  if (menu.value === ANOTHER_ACCOUNT) {
    showForm('account');
    tell(NEWS.account);
    part('copy').textContent = 'Copy';
    part('copy').focus();
    return;
  }
  showForm(null);
  const [by, model, account] = JSON.parse(menu.value);
  setWaiting(true);
  const details = { claude: { account }, server: { server: shown } }[by];
  const answer = await ask({ type: 'translate-with', by, model, ...details });
  if (answer.type === 'problem') {
    await goBack();
    tell(answer.message, answer.isMissing);
  } else {
    chosen = valueOf(by, model, account);
    tell(NEWS.chosen);
    lookAgain();
  }
  setWaiting(false);
  menu.focus();
}

async function copyCommand() {
  const command = part('command');
  // If the browser does not allow it, the keyboard still can.
  getSelection().selectAllChildren(command);
  await navigator.clipboard.writeText(command.textContent);
  part('copy').textContent = 'Copied';
}

async function useServer(event) {
  event.preventDefault();
  const address = part('address').value;
  tell(NEWS.asking);
  setWaiting(true);
  keyWentTo = computerIn(address);
  const answer = await ask({ type: 'use-server', address, key: part('key').value || undefined });
  setWaiting(false);
  if (answer.type === 'problem') {
    tell(answer.message, answer.isMissing);
    part(answer.wants_key ? 'key' : 'address').focus();
    return;
  }
  forgetKey();
  part('translator').focus();
  fill(answer);
  const { models } = answer.offers.find(({ by }) => by === 'server');
  const which = `${answer.chosen.model} translates from the next part on. The menu has its other models.`;
  tell(models.length > 1 ? which : NEWS.chosen);
}

async function offerTranslators() {
  part('help').href = extension.runtime.getManifest().homepage_url;
  const looking = setTimeout(() => tell(NEWS.looking), GLANCE_MS);
  const patience = setTimeout(() => tell(NEWS.old, true), PATIENCE_MS);
  const answer = await ask({ type: 'translators' });
  clearTimeout(looking);
  clearTimeout(patience);
  if (answer.type === 'problem') tell(answer.message, true);
  else fill(answer);
}

part('translator').addEventListener('change', choose);
part('translator').addEventListener('keydown', openMenu);
// The closed menu cuts long names off.
part('translator').addEventListener('mouseenter', ({ target }) => {
  const [line] = target.selectedOptions;
  target.title = line?.title || line?.textContent || '';
});
part('address').addEventListener('input', guardKey);
part('server').addEventListener('submit', useServer);
part('copy').addEventListener('click', copyCommand);
offerTranslators();
