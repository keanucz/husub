// A pretend YouTube page, browser and clock, so that timing can be checked to the millisecond without a real browser.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const SOURCE = new URL('../src/', import.meta.url);
const read = (name) => readFileSync(new URL(name, SOURCE), 'utf8');
/** Runs one of our scripts under its real name, which then shows up in error messages and in the coverage figures. */
const run = (name, context) => vm.runInContext(read(name), context, { filename: new URL(name, SOURCE).href });

export const VIDEO = 'abcDEF12_-x';
export const link = (video) => `https://www.youtube.com/watch?v=${video}`;

/** Lets promises and messages that are on their way arrive. */
export const settle = () => new Promise((resolve) => setImmediate(resolve));

class Listeners {
  #all = [];
  addListener(listener) { this.#all.push(listener); }
  emit(...values) { for (const listener of this.#all) listener(...values); }
}

/** Two ends of a browser connection. What goes in at one end comes out at the other. */
export function connection(name = '') {
  const end = () => ({ name, onMessage: new Listeners(), onDisconnect: new Listeners(), isOpen: true, sent: [] });
  const [here, there] = [end(), end()];
  // Browsers can also cut a connection without telling anybody.
  here.cut = there.cut = () => { here.isOpen = there.isOpen = false; };
  for (const [from, to] of [[here, there], [there, here]]) {
    from.postMessage = (message) => {
      if (!from.isOpen) throw new Error('Attempt to postMessage on disconnected port');
      const copy = JSON.parse(JSON.stringify(message));
      from.sent.push(copy);
      to.onMessage.emit(copy);
    };
    // As in a real browser, only the other end is told.
    from.disconnect = () => {
      if (!from.isOpen) return;
      from.isOpen = to.isOpen = false;
      to.onDisconnect.emit(to);
    };
  }
  return [here, there];
}

class Element {
  constructor(tag) {
    Object.assign(this, { tag, children: [], parent: null, dataset: {}, style: {}, attributes: {}, listeners: {} });
    Object.assign(this, { className: '', hidden: false, history: [], text: '', offsetWidth: 0 });
    this.style.setProperty = (name, value) => { this.style[name] = value; };
    this.classes = new Set();
    this.classList = { contains: (name) => this.classes.has(name) };
  }
  set textContent(value) { this.text = value; this.history.push(value); }
  get textContent() { return this.text; }
  setAttribute(name, value) { this.attributes[name] = String(value); }
  addEventListener(name, listener) { (this.listeners[name] ||= new Set()).add(listener); }
  append(...items) { for (const item of items) { item.parent = this; this.children.push(item); } }
  replaceChildren(...items) { this.children = []; this.append(...items); }
  prepend(item) { item.parent = this; this.children.unshift(item); }
  after(item) { item.parent = this.parent; this.parent.children.splice(this.parent.children.indexOf(this) + 1, 0, item); }
  remove() { if (this.parent) this.parent.children = this.parent.children.filter((child) => child !== this); this.parent = null; }
  getBoundingClientRect() { return { left: 0, top: 0, width: 0, height: 0 }; }
  /** Gives the event back. If nobody prevented it, a browser goes on with what it does by itself. */
  emit(name, details) {
    const event = { type: name, target: this, defaultPrevented: false, ...details };
    event.preventDefault = () => { event.defaultPrevented = true; };
    for (const listener of this.listeners[name] || []) listener(event);
    return event;
  }
  get selectedOptions() {
    const lines = this.children.flatMap((child) => (child.tag === 'optgroup' ? child.children : [child]));
    return lines.filter((line) => line.value === this.value).slice(0, 1);
  }
  showPicker() { this.isOpen = true; }
  /** Understands ".name" and "#name video", which is all the page asks for. */
  find(wanted) {
    for (const child of this.children) {
      if (child.className.split(' ').includes(wanted)) return child;
      const found = child.find(wanted);
      if (found) return found;
    }
    return null;
  }
  querySelector(selector) { return this.find(selector.replace('.', '')); }
  get isConnected() { return Boolean(this.parent) || this.tag === 'player'; }
}

function named(className) {
  return Object.assign(new Element('div'), { className });
}

/** The lines of a video, without a page around them. */
export function newLines() {
  const context = vm.createContext({});
  run('lines.js', context);
  return vm.runInContext('new Lines()', context);
}

/** The page's own scripts, run in the order the manifest gives, on a page with a video that is playing. */
export function openPage({ settings = {}, video: id = VIDEO, isLate = false } = {}) {
  const page = { now: 0, wakes: 0, timers: new Map(), nextId: 1, connections: [], refuse: null };
  const player = new Element('player');
  let isThere = !isLate;
  const controls = named('ytp-right-controls');
  controls.append(named('ytp-subtitles-button'), named('ytp-settings-button'));
  player.append(controls);

  const video = { rate: 1, from: 0, since: 0, paused: false, ended: false };
  Object.defineProperty(video, 'currentTime', {
    get: () => (video.paused ? video.from : video.from + ((page.now - video.since) / 1000) * video.rate),
  });
  Object.defineProperty(video, 'playbackRate', { get: () => video.rate });

  const later = (run, delay) => {
    const timer = page.nextId++;
    page.timers.set(timer, { at: page.now + Math.max(delay || 0, 0), run });
    return timer;
  };
  const cancel = (timer) => page.timers.delete(timer);
  const changes = new Listeners();
  const popups = new Listeners();
  const events = {};
  const location = { href: link(id) };

  const context = vm.createContext({
    URL, console, location,
    addEventListener: (name, listener) => { events[name] = listener; },
    document: {
      createElement: (tag) => new Element(tag),
      createElementNS: (_space, tag) => new Element(tag),
      querySelector: (selector) => (!isThere ? null : selector.endsWith('video') ? video : player),
      querySelectorAll: () => [],
    },
    setTimeout: later, clearTimeout: cancel, setInterval: (run, delay) => later(run, delay), clearInterval: cancel,
    browser: {
      runtime: {
        connect({ name }) {
          if (page.refuse) throw new Error(page.refuse);
          const [here, there] = connection(name);
          page.connections.push(there);
          // What the page says while it is opening the connection only arrives afterwards.
          there.heard = here.sent;
          return here;
        },
        onConnect: popups,
      },
      storage: { local: { get: async (defaults) => ({ ...defaults, ...settings }) }, onChanged: changes },
    },
  });
  for (const file of JSON.parse(read('manifest.json')).content_scripts[0].js) run(file, context);

  const drawn = (name) => player.find(name);
  // Unlike Object.assign, this keeps the getters alive.
  return Object.defineProperties(page, Object.getOwnPropertyDescriptors({
    player, video, location,
    get button() { return drawn('hsb-button'); },
    get caption() { return drawn('hsb-caption'); },
    get message() { return drawn('hsb-message'); },
    get layer() { return drawn('hsb-layer'); },
    get label() { return drawn('hsb-label'); },
    /** The background script's end of the latest connection. */
    get helper() { return page.connections.at(-1); },
    /** How many connections are open right now. */
    get open() { return page.connections.filter((end) => end.isOpen).length; },
    positions: () => page.connections.flatMap((end) => end.heard).map((message) => message.position),
    press: () => page.button.emit('click'),
    /** For a page that was opened with `isLate`. */
    showPlayer() { isThere = true; },
    async play(ms) {
      const end = page.now + ms;
      await settle();
      for (;;) {
        const due = [...page.timers].filter(([, timer]) => timer.at <= end).sort((a, b) => a[1].at - b[1].at)[0];
        if (!due) break;
        page.timers.delete(due[0]);
        page.now = Math.max(page.now, due[1].at);
        page.wakes += 1;
        due[1].run();
        await settle();
      }
      page.now = end;
    },
    /** Jumps, and unless told otherwise the video has already loaded at the new place. */
    seek(seconds, { isLoaded = true } = {}) {
      Object.assign(video, { from: seconds, since: page.now });
      player.emit('seeking');
      if (isLoaded) player.emit('seeked');
    },
    pause() { Object.assign(video, { from: video.currentTime, paused: true }); player.emit('pause'); },
    resume() { Object.assign(video, { since: page.now, paused: false }); player.emit('play'); },
    speed(rate) { Object.assign(video, { from: video.currentTime, since: page.now, rate }); player.emit('ratechange'); },
    /** An advert plays in the same video element, with its own clock. The class can change after the last event. */
    startAdvert(mark) {
      page.leftAt = video.currentTime;
      Object.assign(video, { from: 0, since: page.now });
      player.emit('seeking');
      player.emit('playing');
      player.emit('seeked');
      player.classes.add(mark);
    },
    endAdvert() {
      Object.assign(video, { from: page.leftAt, since: page.now });
      player.emit('playing');
      player.classes.clear();
    },
    /** YouTube changes the address first. The new page follows up to a second later. */
    leaveFor(next) {
      location.href = next;
      events['yt-navigate-start']?.();
    },
    goTo(next) {
      page.leaveFor(next);
      events['yt-navigate-finish']();
    },
    /** The page was put away when the viewer left the site, and is taken out again with the Back button. */
    comeBack() {
      for (const end of page.connections) end.cut();
      events.pageshow?.({ persisted: true });
    },
    openPopup() {
      const [popup, there] = connection('popup');
      const seen = [];
      popup.onMessage.addListener((message) => seen.push(message));
      popups.emit(there);
      return { seen, say: (message) => popup.postMessage(message), close: () => popup.disconnect() };
    },
    setSize: (size) => changes.emit({ size: { newValue: size } }, 'local'),
  }));
}

/** What the parts of the popup look like before any script has run. */
const POPUP = read('popup.html');

/** The popup, opened over a tab that may or may not be on YouTube. `helper` gives the helper program's answers. */
export async function openPopup({ settings = {}, isYouTube = true, helper = () => new Promise(() => {}) } = {}) {
  const parts = new Map();
  const timers = new Set();
  let now = 0;
  const options = () => popup.part('translator').children.flatMap((line) => (line.tag === 'optgroup'
    ? line.children.map((option) => [option, `${line.label}: ${option.textContent}`])
    : [[line, `${line.textContent}${line.disabled ? ', off' : ''}`]]));
  const popup = {
    isYouTube, page: null, heard: [], saved: {}, asked: [], copied: null, selected: null, settle,
    part(id) {
      if (!parts.has(id)) {
        const [tag] = POPUP.match(new RegExp(`<[^>]* id="${id}"[^>]*>`)) ?? assert.fail(`popup.html has no "${id}"`);
        const element = Object.assign(new Element(id), { hidden: / hidden\b/.test(tag), disabled: / disabled\b/.test(tag), value: '' });
        for (const [, name, value] of tag.matchAll(/([\w-]+)="([^"]*)"/g)) element.setAttribute(name, value);
        element.focus = () => { popup.focus = id; };
        parts.set(id, element);
      }
      return parts.get(id);
    },
    /** Lets so many milliseconds pass. */
    async wait(ms) {
      now += ms;
      await settle();
      for (;;) {
        const [due] = [...timers].filter((timer) => timer.at <= now).sort((a, b) => a.at - b.at);
        if (!due) return;
        timers.delete(due);
        due.run();
        await settle();
      }
    },
    /** What the menu of translators shows. */
    menu: () => options().map(([, label]) => label),
    chosen: () => options().find(([option]) => option.value === popup.part('translator').value)?.[1],
    async choose(label) {
      popup.part('translator').value = options().find(([, other]) => other === label)[0].value;
      popup.part('translator').emit('change');
      await settle();
    },
    async click(id) {
      if (!popup.part(id).disabled) popup.part(id).emit('click');
      await settle();
    },
    async submit() {
      const { defaultPrevented } = popup.part('server').emit('submit');
      assert.ok(defaultPrevented, 'the browser would load the popup again, and nobody would hear the answer');
      await settle();
    },
  };
  const connect = () => {
    const [here, there] = connection('popup');
    there.onMessage.addListener((message) => popup.heard.push(message));
    popup.page = there;
    // This is how a browser says that nobody is listening in that tab.
    if (!popup.isYouTube) queueMicrotask(() => there.disconnect());
    return here;
  };
  const context = vm.createContext({
    console, URL,
    navigator: { clipboard: { writeText: async (text) => { popup.copied = text; } } },
    getSelection: () => ({ selectAllChildren: (element) => { popup.selected = element.textContent; } }),
    document: { getElementById: popup.part, createElement: (tag) => new Element(tag) },
    setTimeout: (run, delay) => { const timer = { run, at: now + delay }; timers.add(timer); return timer; },
    clearTimeout: (timer) => timers.delete(timer),
    browser: {
      runtime: {
        async sendNativeMessage(to, message) {
          popup.asked.push({ to, ...JSON.parse(JSON.stringify(message)) });
          return helper(message);
        },
        getManifest: () => JSON.parse(read('manifest.json')),
      },
      tabs: { query: async () => [{ id: 7 }], connect },
      storage: {
        local: {
          get: async (defaults) => ({ ...defaults, ...settings }),
          set: async (values) => Object.assign(popup.saved, values),
        },
      },
    },
  });
  for (const [, file] of POPUP.matchAll(/<script src="([^"]+)"/g)) run(file, context);
  await settle();
  return popup;
}

/** One of the makers' own programs, as the helper describes it. */
export const maker = (by, problem = '', accounts = undefined) => ({ by, models: [], accounts, problem });
/** One of the user's Claude accounts. */
export const account = (folder, name, problem = '') => ({ folder, name, problem });

/** What the helper answers when it is asked who can translate. */
export const overview = (said = {}) => ({
  type: 'translators', chosen: { by: 'claude', model: '' }, server: null,
  offers: [maker('claude'), maker('codex'), maker('antigravity')], others: [], only: false, sign_in: 'claude auth login', problem: '', ...said,
});

/** The background script with pretend tabs and a pretend helper program. */
export function openBackground({ lastError } = {}) {
  const pages = new Listeners();
  const helpers = [];
  const runtime = {
    onConnect: pages,
    connectNative(name) {
      const [here, there] = connection(name);
      helpers.push({ name, end: there, port: here });
      return here;
    },
  };
  // Chrome has no `browser`, and leaves the reason of a lost connection in `lastError`.
  const context = lastError === undefined ? { browser: { runtime } } : { chrome: { runtime: { ...runtime, lastError: { message: lastError } } } };
  run('background.js', vm.createContext({ ...context, console }));
  return {
    helpers,
    openTab() {
      const [tab, there] = connection('page');
      const seen = [];
      tab.onMessage.addListener((message) => seen.push(message));
      pages.emit(there);
      return { seen, say: (message) => tab.postMessage(message), close: () => tab.disconnect() };
    },
  };
}
