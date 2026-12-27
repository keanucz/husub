'use strict';

const NAME = 'English subtitles';
const OFF = { status: 'off', done: 0, total: 0, message: '' };
const BUSY = ['starting', 'downloading', 'working'];
/** As soon as the button is pressed, this much of the icon is solid, in percent. */
const FIRST_BIT = 12;

/** How the button and the popup show what is going on. */
function describe({ status, done, total, message }) {
  if (status === 'off') return { state: 'off', made: 0, detail: '' };
  if (status === 'failed') return { state: 'failed', made: 0, detail: message };
  if (status === 'done') return { state: 'on', made: 100, detail: message || 'finished' };
  const made = FIRST_BIT + Math.round(((100 - FIRST_BIT) * done) / (total || 1));
  const detail = status === 'working' ? `${done} of ${total} parts ready` : 'getting the sound';
  return { state: 'busy', made, detail };
}

/** Everything husub does on a YouTube page. */
class Page {
  static #PLAYER_EVENTS = ['play', 'playing', 'pause', 'seeking', 'seeked', 'ratechange', 'loadeddata'];
  static #ADVERTS = ['ad-showing', 'ad-interrupting'];
  static #REMARK_MS = 10000;
  // The next line is waited for with a timer instead of looking at every frame, so that the page can rest.
  static #SHORTEST_WAIT_MS = 40;
  static #LONGEST_WAIT_MS = 1000;
  // An advert is only marked as one just after it has started. This is also enough to skip most of a drag.
  static #SETTLE_MS = 200;
  static #LOOK_AGAIN_MS = 500;
  static #LOOKS = 40;

  #button = new SubtitleButton();
  #layer = new Layer();
  #popups = new Set();
  #video = null;
  /** The video that the viewer switched subtitles on for. */
  #wanted = null;
  #state = OFF;
  #lines = new Lines();
  #connection = null;
  #position = 0;
  #remark = '';
  #timers = {};

  start() {
    // An update of the extension leaves the old button behind.
    for (const old of document.querySelectorAll('.hsb-button, .hsb-layer')) old.remove();
    const button = this.#button.element;
    button.addEventListener('click', () => this.#switch());
    for (const name of ['mouseenter', 'focus']) button.addEventListener(name, () => this.#label(true));
    for (const name of ['mouseleave', 'blur']) button.addEventListener(name, () => this.#label(false));
    // The address changes at the start. The player can still be busy with the last video then, or turn up at the end.
    for (const name of ['yt-navigate-start', 'yt-navigate-finish']) addEventListener(name, () => this.#arrive());
    addEventListener('pageshow', ({ persisted }) => { if (persisted) this.#wakeUp(); });
    extension.runtime.onConnect.addListener((popup) => this.#follow(popup));
    this.#change(OFF);
    this.#arrive();
    this.#followSize();
  }

  // ---- the page ------------------------------------------------------------------------------------------------

  static #player() {
    return document.querySelector('#movie_player');
  }

  static #media() {
    return document.querySelector('#movie_player video');
  }

  /** Adverts play in the same video element with a clock of their own, so its time says nothing about the video. */
  static #isAdvert() {
    const player = Page.#player();
    return Page.#ADVERTS.some((name) => player?.classList.contains(name));
  }

  static #videoHere() {
    const { pathname, searchParams } = new URL(location.href);
    const id = pathname === '/watch' ? searchParams.get('v') : pathname.match(/^\/live\/([^/]+)/)?.[1];
    return /^[\w-]{11}$/.test(id ?? '') ? id : null;
  }

  /** A new video always starts with subtitles off, so that autoplay never makes any that nobody asked for. */
  #arrive() {
    const video = Page.#videoHere();
    if (video !== this.#video) {
      this.#video = video;
      this.#turnOff();
      // With the miniplayer the address is that of another page. When the video gets its page back, it gets them back.
      if (video && video === this.#wanted) this.#turnOn();
      else if (video) this.#wanted = null;
    }
    this.#attach(Page.#LOOKS);
  }

  /** The Back button can bring a page back just as it was left, but without its connections. */
  #wakeUp() {
    this.#popups.clear();
    this.#connection?.reopen();
  }

  /** Puts everything in the player, which can turn up a little later than the page. */
  #attach(looks) {
    clearTimeout(this.#timers.attach);
    const player = Page.#player();
    const controls = player?.querySelector('.ytp-right-controls');
    if (!controls) {
      if (this.#video && looks > 0) {
        this.#timers.attach = setTimeout(() => this.#attach(looks - 1), Page.#LOOK_AGAIN_MS);
      }
      return;
    }
    if (!this.#button.element.isConnected) {
      const neighbour = controls.querySelector('.ytp-subtitles-button');
      if (neighbour) neighbour.after(this.#button.element);
      else controls.prepend(this.#button.element);
    }
    if (!this.#layer.element.isConnected) {
      player.append(this.#layer.element);
      // These events do not bubble, so they are caught on the way down.
      for (const name of Page.#PLAYER_EVENTS) player.addEventListener(name, this.#onPlayer, true);
    }
  }

  #onPlayer = ({ type }) => {
    this.#refresh();
    if (type !== 'seeking' || !this.#connection) return;
    clearTimeout(this.#timers.jump);
    this.#timers.jump = setTimeout(() => this.#connection?.update(), Page.#SETTLE_MS);
  };

  // ---- on and off ----------------------------------------------------------------------------------------------

  #isOn() {
    return this.#state.status === 'done' || BUSY.includes(this.#state.status);
  }

  /** After trouble halfway, the lines that are finished stay. */
  #isShown() {
    return this.#isOn() || !this.#lines.isEmpty;
  }

  #switch() {
    this.#wanted = this.#isOn() ? null : this.#video;
    if (this.#wanted) this.#turnOn();
    else this.#turnOff();
  }

  #turnOn() {
    this.#turnOff();
    if (!this.#video) return;
    this.#change({ ...OFF, status: 'starting' });
    this.#connection = new Connection(this.#video, () => this.#whereabouts(), (message) => this.#hear(message));
    this.#connection.open();
    // The popup can switch them on before the player is there.
    this.#attach(Page.#LOOKS);
  }

  #turnOff() {
    this.#connection?.close();
    this.#connection = null;
    this.#lines = new Lines();
    this.#position = 0;
    this.#remark = '';
    for (const name of ['line', 'jump', 'remark']) clearTimeout(this.#timers[name]);
    this.#change(OFF);
  }

  #whereabouts() {
    const media = Page.#media();
    if (media && !Page.#isAdvert()) this.#position = media.currentTime;
    return this.#position;
  }

  #hear(message) {
    if (message.type === 'lines') {
      this.#lines.add(message);
      this.#refresh();
      return;
    }
    const { status, done, total, message: remark } = message;
    if (remark && remark !== this.#state.message) this.#say(remark);
    if (status === 'done' || status === 'failed') this.#connection = null;
    this.#change({ status, done, total, message: remark });
  }

  /** Shows a remark over the video for a while. The label of the button would only repeat it. */
  #say(remark) {
    this.#remark = remark;
    this.#layer.hideLabel();
    clearTimeout(this.#timers.remark);
    this.#timers.remark = setTimeout(() => {
      this.#remark = '';
      this.#refresh();
    }, Page.#REMARK_MS);
  }

  // ---- what can be seen ----------------------------------------------------------------------------------------

  #change(state) {
    this.#state = state;
    this.#button.show({ ...describe(state), text: this.#name() });
    if (!this.#layer.label.hidden) this.#label(true);
    const player = Page.#player();
    // Hides YouTube's own subtitles, see page.css.
    if (player && this.#isShown()) player.dataset.husub = 'on';
    else if (player) delete player.dataset.husub;
    for (const popup of this.#popups) popup.postMessage(this.#news());
    this.#refresh();
  }

  /** Shows what belongs to this moment, and comes back when the next line is due to start or end. */
  #refresh() {
    clearTimeout(this.#timers.line);
    const media = Page.#media();
    const time = media?.currentTime ?? 0;
    const isAdvert = Page.#isAdvert();
    const { text, until } = this.#isShown() && !isAdvert ? this.#lines.at(time) : { text: '', until: Infinity };
    this.#layer.show({ caption: text, message: isAdvert ? '' : this.#message(time) });
    if (!this.#isShown() || !media || media.paused || media.ended) return;
    const wait = ((until - time) * 1000) / (media.playbackRate || 1);
    const rest = Math.max(Page.#SHORTEST_WAIT_MS, Math.min(wait, Page.#LONGEST_WAIT_MS));
    this.#timers.line = setTimeout(() => this.#refresh(), rest);
  }

  #message(time) {
    if (this.#remark) return this.#remark;
    const { status } = this.#state;
    if (!BUSY.includes(status) || this.#lines.covers(time)) return '';
    return status === 'working' ? 'Making subtitles…' : 'Getting the sound…';
  }

  #label(isShown) {
    if (isShown && !this.#remark) this.#layer.showLabel(this.#name(), this.#button.element);
    else this.#layer.hideLabel();
  }

  #name() {
    const { detail } = describe(this.#state);
    return detail ? `${NAME}: ${detail}` : NAME;
  }

  // ---- the popup -----------------------------------------------------------------------------------------------

  #news() {
    const { done, total } = this.#state;
    const { state, detail } = describe(this.#state);
    return { state: this.#video ? state : 'none', done, total, detail };
  }

  #follow(popup) {
    this.#popups.add(popup);
    popup.onDisconnect.addListener(() => this.#popups.delete(popup));
    popup.onMessage.addListener(({ type }) => {
      if (type === 'switch') this.#switch();
    });
    popup.postMessage(this.#news());
  }

  async #followSize() {
    extension.storage.onChanged.addListener(({ size }) => {
      if (size) this.#layer.resize(size.newValue);
    });
    const { size } = await extension.storage.local.get({ size: 'medium' });
    this.#layer.resize(size);
  }
}

new Page().start();
