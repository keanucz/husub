'use strict';

// What the popup calls everybody who could translate, from what the helper program tells about them.

const NAMES = { claude: 'Claude', codex: 'Codex', antigravity: 'Antigravity', ollama: 'Ollama' };

/** Without encryption others could read the words on the way, so only that is shown. */
const nameOf = (by, server) => NAMES[by] ?? server.replace(/^https:\/\/|\/v1$/g, '');
/** The value of a line in the menu. Only Claude can have several accounts, and '' is the usual one. */
const valueOf = (by, model, account = '') => JSON.stringify([by, model, account]);
/** Whether a model was chosen that is not among the ones on offer. */
const isLost = ({ by, models }, choice) => choice?.by === by && choice.model !== '' && !models.includes(choice.model);

/** A name, and in brackets what else there is to know. */
function withDetails(name, ...details) {
  const known = details.filter(Boolean).join(', ');
  return known ? `${name} (${known})` : name;
}

/** The account in this folder, if the helper knows about accounts. */
const accountIn = ({ accounts = [] }, folder = '') => accounts.find((account) => account.folder === folder);
/** What tells an account apart from the others, or '' if there are no others. */
const accountName = (offer, folder) => (offer.accounts?.length > 1 && accountIn(offer, folder)?.name) || '';

function newLine(value, textContent, { title = '', disabled = false } = {}) {
  return Object.assign(document.createElement('option'), { value, textContent, title, disabled });
}

/** The lines in the menu for somebody who could translate. */
function linesFor(offer, choice, server) {
  const { by, models, problem } = offer;
  // Without Claude Code nobody knows any accounts, but the one that was chosen stays in the menu.
  const { accounts = [{ folder: (choice?.by === by && choice.account) || '', name: '', problem }] } = offer;
  const name = nameOf(by, server);
  if (models.length > 0) {
    const all = isLost(offer, choice) ? [...models, choice.model] : models;
    const group = Object.assign(document.createElement('optgroup'), { label: name });
    group.append(...all.map((model) => newLine(valueOf(by, model), model)));
    return [group];
  }
  return accounts.flatMap(({ folder, name: who, problem: reason }) => {
    const known = accountName(offer, folder);
    const details = { title: withDetails(name, who, reason), disabled: reason !== '' };
    const usual = newLine(valueOf(by, '', folder), withDetails(name, known, reason), details);
    const hasModel = isLost(offer, choice) && (choice.account ?? '') === folder;
    return hasModel ? [usual, newLine(valueOf(by, choice.model, folder), withDetails(name, known, choice.model))] : [usual];
  });
}

/** Why the one that is chosen cannot translate, or '' if nothing is known against it. */
function trouble({ chosen, offers, server }) {
  const offer = offers.find(({ by }) => by === chosen?.by);
  if (!offer) return '';
  // The makers' own programs do not say which models they have.
  const lost = offer.models.length > 0 && isLost(offer, chosen) ? `${chosen.model} is gone` : '';
  const reason = offer.problem || accountIn(offer, chosen.account)?.problem || lost;
  return reason && `${withDetails(nameOf(offer.by, server), accountName(offer, chosen.account))} cannot translate: ${reason}.`;
}

/** Whether nobody is signed in to the Claude account that is chosen. */
const isSignedOut = ({ chosen, offers }) =>
  offers.some((offer) => offer.by === chosen?.by && Boolean(accountIn(offer, chosen.account)?.problem));

/** Who takes over if the chosen one cannot translate. */
function takeOver({ chosen, others, only, offers }) {
  const isOwn = !(chosen.by in NAMES) || chosen.by === 'ollama';
  const name = isOwn ? chosen.model : NAMES[chosen.by];
  if (only) return `If ${name} cannot, the lines stay in the original language.`;
  if (others.length === 0) return isOwn ? 'With a model of your own, no company takes over.' : 'Nobody else can translate here.';
  const queue = others.map(({ by, model, account }) => {
    const offer = offers.find((one) => one.by === by);
    return offer?.accounts || !model ? withDetails(NAMES[by], accountName(offer, account), model) : model;
  });
  return `If ${name} cannot: ${queue.join(', then ')}.`;
}
