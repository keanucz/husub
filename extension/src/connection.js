'use strict';

/** Firefox calls it `browser`. Chrome only has `chrome`. */
const extension = globalThis.browser ?? globalThis.chrome;

/** Asks for the subtitles of one video, by way of the background script, until they are finished or failed. */
class Connection {
  static #RETRY_MS = 2000;
  static #RETRIES = 3;
  static #MISSING = 'The helper program is not installed on this computer. husub’s button in the toolbar has more.';
  static #BROKEN = 'The helper program keeps stopping. husub’s README says how to find out why.';
  static #UPDATED = 'husub was updated. Reload this page to use it.';

  #video;
  #position;
  #tell;
  #port = null;
  #retry = null;
  #retries = 0;
  /** Where the parts start that have arrived. */
  #parts = new Set();

  /**
   * @param {string} video
   * @param {() => number} position where the viewer is now, in seconds
   * @param {(message: object) => void} tell gets every message about the video
   */
  constructor(video, position, tell) {
    this.#video = video;
    this.#position = position;
    this.#tell = tell;
  }

  open() {
    try {
      this.#port = extension.runtime.connect({ name: 'page' });
    } catch {
      // The browser cuts off pages that were opened before an update.
      this.#fail(Connection.#UPDATED);
      return;
    }
    this.#port.onMessage.addListener((message) => this.#hear(message));
    this.#port.onDisconnect.addListener(() => this.#lost('stopped'));
    this.#say('watch');
  }

  /** Passes on where the viewer is, so that part is made first. */
  update() {
    if (this.#port) this.#say('position');
  }

  /** For when the browser may have cut the connection without telling us. */
  reopen() {
    this.close();
    this.open();
  }

  close() {
    clearTimeout(this.#retry);
    this.#port?.disconnect();
    this.#port = null;
  }

  #say(type) {
    this.#port.postMessage({ type, video: this.#video, position: this.#position() });
  }

  #hear(message) {
    if (message.type === 'helper-gone') {
      this.#lost(message.problem);
      return;
    }
    // Every start brings the finished parts again. Only a new one shows that the helper gets further.
    if (message.type === 'lines' && !this.#parts.has(message.from)) {
      this.#parts.add(message.from);
      this.#retries = 0;
    }
    if (message.status === 'done' || message.status === 'failed') this.close();
    this.#tell(message);
    if (message.status === 'working') this.update();
  }

  #lost(problem) {
    this.close();
    if (problem === 'missing') this.#fail(Connection.#MISSING);
    else if (this.#retries === Connection.#RETRIES) this.#fail(Connection.#BROKEN);
    else {
      this.#retries += 1;
      this.#retry = setTimeout(() => this.open(), Connection.#RETRY_MS);
    }
  }

  #fail(message) {
    this.#tell({ type: 'progress', status: 'failed', done: 0, total: 0, message });
  }
}
