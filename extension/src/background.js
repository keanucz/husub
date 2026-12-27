'use strict';

// Stands between the tabs and the helper program on this computer. The browser starts the program when the first tab asks
// for subtitles, and ends it when no tab wants any more.

/** Firefox calls it `browser`. Chrome only has `chrome`. */
const extension = globalThis.browser ?? globalThis.chrome;
const HELPER = 'local.husub';
/** All that a page may ask for. Who translates is only up to the popup. */
const ALLOWED = ['watch', 'position'];
/** How Chrome and Firefox say that the helper is not installed. */
const MISSING = /not found|forbidden|no such native application/i;

/** Connections from tabs, each with the video it wants. */
const tabs = new Map();
let helper = null;

function startHelper() {
  const port = extension.runtime.connectNative(HELPER);
  port.onMessage.addListener((message) => {
    for (const [tab, video] of tabs) if (video === message.video) tab.postMessage(message);
  });
  port.onDisconnect.addListener(() => {
    const reason = port.error?.message ?? extension.runtime.lastError?.message ?? '';
    if (helper === port) helper = null;
    const problem = MISSING.test(reason) ? 'missing' : 'stopped';
    for (const tab of tabs.keys()) tab.postMessage({ type: 'helper-gone', problem });
  });
  return port;
}

function forget(tab) {
  const video = tabs.get(tab);
  tabs.delete(tab);
  if (!video || !helper) return;
  if (tabs.size === 0) {
    helper.disconnect();
    helper = null;
  } else if (![...tabs.values()].includes(video)) {
    helper.postMessage({ type: 'stop', video });
  }
}

extension.runtime.onConnect.addListener((tab) => {
  tab.onMessage.addListener((message) => {
    if (!ALLOWED.includes(message.type)) return;
    tabs.set(tab, message.video);
    helper ??= startHelper();
    helper.postMessage(message);
  });
  tab.onDisconnect.addListener(() => forget(tab));
});
