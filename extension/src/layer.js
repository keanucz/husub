'use strict';

/** What is drawn over the video: the line being spoken, a short message, and the label of the button. */
class Layer {
  // YouTube keeps the labels of its buttons this far above them, clear of the progress bar.
  static #LABEL_GAP = 22;
  static #EDGE = 12;

  constructor() {
    const add = (parent, tag, name) => {
      const element = document.createElement(tag);
      element.className = name;
      parent?.append(element);
      return element;
    };
    this.element = add(null, 'div', 'hsb-layer');
    const place = add(this.element, 'div', 'hsb-place');
    this.message = add(place, 'span', 'hsb-message');
    this.message.setAttribute('role', 'status');
    this.caption = add(place, 'span', 'hsb-caption');
    this.label = add(this.element, 'span', 'hsb-label');
    this.label.hidden = true;
  }

  show({ caption, message }) {
    Layer.#write(this.caption, caption);
    Layer.#write(this.message, message);
  }

  /** The browser redraws even when the same text is set again, so only real changes are passed on. */
  static #write(element, text) {
    if (element.textContent !== text) element.textContent = text;
  }

  resize(size) {
    this.element.dataset.size = size;
  }

  /** Shows a label above the button, where YouTube shows the names of its own buttons. */
  showLabel(text, button) {
    Layer.#write(this.label, text);
    this.label.hidden = false;
    const [all, one] = [this.element.getBoundingClientRect(), button.getBoundingClientRect()];
    const half = this.label.offsetWidth / 2;
    const middle = one.left + one.width / 2 - all.left;
    const inside = Math.max(half + Layer.#EDGE, Math.min(middle, all.width - half - Layer.#EDGE));
    this.label.style.left = `${inside}px`;
    this.label.style.bottom = `${all.top + all.height - one.top + Layer.#LABEL_GAP}px`;
  }

  hideLabel() {
    this.label.hidden = true;
  }
}
