'use strict';

/** Firefox calls it `browser`. Chrome only has `chrome`. */
const extension = globalThis.browser ?? globalThis.chrome;
const part = (id) => document.getElementById(id);

/** A page that is still loading does not answer. This is how long to wait before asking again. */
const ASK_AGAIN_MS = 500;

/** What to say when there is no other news. */
const HINTS = {
  off: 'Made on this computer when switched on',
  none: 'Open a video first',
  silent: 'Open a video on YouTube. If one is open, reload the page.',
};

/** The connection to the page in the current tab. */
let page = null;

/** Shows what that page says. `state` is 'none' without a video and 'silent' without an answer. */
function show({ state, done, total, detail }) {
  part('switch').disabled = state === 'none' || state === 'silent';
  part('switch').setAttribute('aria-checked', state === 'busy' || state === 'on');
  const text = detail || HINTS[state] || '';
  // Screen readers read it out every time it is set, also when it stays the same.
  if (part('text').textContent !== text) part('text').textContent = text;
  part('bar').hidden = state !== 'busy' || !total;
  part('bar').max = total || 1;
  part('bar').value = done || 0;
}

async function followPage() {
  const [tab] = await extension.tabs.query({ active: true, currentWindow: true });
  page = extension.tabs.connect(tab.id, { name: 'popup' });
  page.onMessage.addListener(show);
  page.onDisconnect.addListener(() => {
    // Chrome logs an error unless somebody looks at the reason. It means that this is not a YouTube page, or one from
    // before husub was installed.
    void extension.runtime.lastError;
    show({ state: 'silent' });
    setTimeout(followPage, ASK_AGAIN_MS);
  });
}

async function offerSizes() {
  const { size: chosen } = await extension.storage.local.get({ size: 'medium' });
  for (const size of ['small', 'medium', 'large']) {
    part(size).checked = size === chosen;
    part(size).addEventListener('change', () => extension.storage.local.set({ size }));
  }
}

part('switch').addEventListener('click', () => page.postMessage({ type: 'switch' }));
followPage();
offerSizes();
