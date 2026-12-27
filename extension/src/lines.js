'use strict';

/** The finished subtitles of one video. */
class Lines {
  /** Start of a finished part → where it ends and the lines in it. */
  #parts = new Map();
  #all = [];

  /** Adds a finished part. Getting the same one again replaces it. */
  add({ from, to, lines }) {
    this.#parts.set(from, { to, lines });
    this.#all = [...this.#parts.values()].flatMap((part) => part.lines).sort((a, b) => a.s - b.s);
  }

  get isEmpty() {
    return this.#all.length === 0;
  }

  /** Whether the subtitles for this moment are ready, even if nothing is said. */
  covers(time) {
    return [...this.#parts].some(([from, { to }]) => time >= from && time < to);
  }

  /** The line for this moment, if there is one, and until when that is the right answer. */
  at(time) {
    let low = 0;
    let high = this.#all.length - 1;
    while (low <= high) {
      const middle = (low + high) >> 1;
      const line = this.#all[middle];
      if (time < line.s) high = middle - 1;
      else if (time >= line.e) low = middle + 1;
      else return { text: line.t, until: line.e };
    }
    return { text: '', until: this.#all[low]?.s ?? Infinity };
  }
}
