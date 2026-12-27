'use strict';

/**
 * The button in YouTube's player. It works like YouTube's own subtitles button: an outline while off, solid while on.
 * While subtitles are being made, the solid icon fills up from the left.
 */
class SubtitleButton {
  // Drawn on the same 24 by 24 grid as YouTube's icons, with the same frame as its subtitles icon.
  static #FRAME = 'M3 3H21a2 2 0 0 1 2 2V19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z';
  static #HOLLOW = 'M3 5V19H21V5Z';
  static #EN = 'M6 8H9a1 1 0 0 1 0 2H7v1h1.5a1 1 0 0 1 0 2H7v1h2a1 1 0 0 1 0 2H6a1 1 0 0 1-1-1V9a1 1 0 0 1 1-1Z'
    + 'M12 9A1 1 0 0 1 13.77 8.36L17 12.24V9a1 1 0 0 1 2 0v6a1 1 0 0 1-1.77.64L14 11.76V15a1 1 0 0 1-2 0Z';

  constructor() {
    this.element = document.createElement('button');
    this.element.className = 'ytp-button hsb-button';
    this.element.type = 'button';
    const { svg, path, circle } = SubtitleButton.#shapes();
    svg.append(
      path('hsb-outline', SubtitleButton.#FRAME + SubtitleButton.#HOLLOW + SubtitleButton.#EN),
      path('hsb-solid', SubtitleButton.#FRAME + SubtitleButton.#EN),
      circle,
    );
    this.element.append(svg);
  }

  static #shapes() {
    const shape = (tag, attributes) => {
      const element = document.createElementNS('http://www.w3.org/2000/svg', tag);
      for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, value);
      return element;
    };
    return {
      svg: shape('svg', { class: 'hsb-icon', viewBox: '0 0 24 24', 'aria-hidden': 'true' }),
      path: (name, d) => shape('path', { class: name, d, 'fill-rule': 'evenodd' }),
      circle: shape('circle', { class: 'hsb-alarm', cx: 20.5, cy: 4.5, r: 3.5 }),
    };
  }

  /**
   * @param {object} view
   * @param {'off'|'busy'|'on'|'failed'} view.state
   * @param {number} view.made how much of the icon is solid, in percent
   * @param {string} view.text
   */
  show({ state, made, text }) {
    this.element.dataset.state = state;
    this.element.style.setProperty('--made', `${made}%`);
    this.element.setAttribute('aria-pressed', state === 'busy' || state === 'on');
    this.element.setAttribute('aria-label', text);
  }
}
