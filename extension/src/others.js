'use strict';

// The row of the popup for whether others may take over if the chosen translator cannot do it.

/** Whether they may now. */
let isAllowed = true;
/** Whether the helper says who they are. Version 1.2 of it does not. */
let isTold = false;
/** How often it was asked who they are. */
let looks = 0;

/** Shows what the helper says about them, unless nobody is chosen because the settings cannot be read. */
function showOthers(overview) {
  // An answer to an older question comes too late now.
  looks += 1;
  isTold = Boolean(overview.others);
  const isShown = isTold && Boolean(overview.chosen);
  part('take-over').hidden = part('others').hidden = !isShown;
  if (!isShown) return;
  isAllowed = !overview.only;
  part('take-over').setAttribute('aria-checked', isAllowed);
  part('others').textContent = takeOver(overview);
}

/** Every choice changes who they are. The menu may be open again by now, so only this row follows. */
async function lookAgain() {
  if (!isTold) return;
  part('others').textContent = '…';
  looks += 1;
  const mine = looks;
  const overview = await ask({ type: 'translators' });
  if (mine !== looks) return;
  if (overview.type === 'translators') showOthers(overview);
  else part('others').textContent = '';
}

async function switchOthers() {
  const row = part('take-over');
  const [by, model, account] = JSON.parse(chosen);
  setWaiting(true);
  const answer = await ask({ type: 'take-over', allowed: !isAllowed, by, model, account });
  if (answer.type === 'problem') {
    await goBack();
    tell(answer.message, answer.isMissing);
  } else {
    isAllowed = !isAllowed;
    row.setAttribute('aria-checked', isAllowed);
    lookAgain();
  }
  setWaiting(false);
  row.focus();
}

part('take-over').addEventListener('click', switchOthers);
