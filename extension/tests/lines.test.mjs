// The finished subtitles of one video.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { newLines } from './pretend.mjs';

const line = (s, e, t) => ({ s, e, t, o: '' });

test('getting a part again replaces it', () => {
  const lines = newLines();
  lines.add({ from: 0, to: 60, lines: [line(1, 3, 'Old'), line(4, 5, 'Gone')] });
  lines.add({ from: 0, to: 60, lines: [line(1, 2, 'New')] });
  assert.deepEqual([lines.at(1.5).text, lines.at(2.5).text, lines.at(4.5).text], ['New', '', '']);
});

test('parts can arrive in any order', () => {
  const lines = newLines();
  lines.add({ from: 60, to: 120, lines: [line(61, 63, 'Later')] });
  lines.add({ from: 0, to: 60, lines: [line(1, 3, 'Sooner')] });
  assert.deepEqual({ ...lines.at(2) }, { text: 'Sooner', until: 3 });
  assert.deepEqual({ ...lines.at(3) }, { text: '', until: 61 }, 'a line has ended at its end');
  assert.deepEqual({ ...lines.at(61) }, { text: 'Later', until: 63 }, 'and is there from its start');
  assert.deepEqual({ ...lines.at(90) }, { text: '', until: Infinity });
});

test('a part without speech is finished too', () => {
  const lines = newLines();
  lines.add({ from: 60, to: 120, lines: [] });
  assert.deepEqual([59.9, 60, 119.9, 120].map((time) => lines.covers(time)), [false, true, true, false]);
});
