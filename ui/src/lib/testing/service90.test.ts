/**
 * The Phase 3 gate's fixture is one fixture: the lines the mock core gives
 * with `?mockFixture=service90` are the lines the Rust gate tests read from
 * `fixtures/synthetic/service-90/sermon.json`. Run with
 * `SS_UPDATE_FIXTURE=1 pnpm --dir ui test service90` to write the file again
 * after changing the mock's generator.
 */
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { fixtureCues } from '../transcript/mock';
import { SERVICE90 } from './service90';

// Vitest runs in `ui/` (`pnpm --dir ui test`).
const FILE = resolve(process.cwd(), '../fixtures/synthetic/service-90/sermon.json');

/**
 * One line per cue, so a change reads well in a diff. The words are the
 * text split at spaces: `at` holds each word's start from the line's start
 * (a word ends where the next starts, the last where the line ends), and
 * `unsure` the places of the unsure words.
 */
function render(): string {
	const cues = fixtureCues().map((c) =>
		JSON.stringify({
			startMs: c.startMs,
			endMs: c.endMs,
			text: c.text,
			at: c.words.map((w) => w.startMs - c.startMs),
			unsure: c.words.flatMap((w, i) => (w.unsure ? [i] : []))
		})
	);
	const head = {
		about:
			'Made-up sermon for the Phase 3 gate: 1,500 lines filling 26:00 to 74:00 of a 90-minute service. ' +
			'Times in ms from the sermon start. Written by ui/src/lib/testing/service90.test.ts from the mock core.',
		serviceMs: SERVICE90.serviceMs,
		sermonStartMs: SERVICE90.sermonStartMs,
		sermonEndMs: SERVICE90.sermonEndMs
	};
	const top = JSON.stringify(head, null, '\t').replace(/\n}$/, '');
	return `${top},\n\t"cues": [\n\t\t${cues.join(',\n\t\t')}\n\t]\n}\n`;
}

describe('the Phase 3 gate fixture', () => {
	it('has 1,500 lines inside the sermon of a 90-minute service', () => {
		const cues = fixtureCues();
		expect(cues).toHaveLength(1500);
		expect(SERVICE90.serviceMs).toBe(90 * 60_000);
		const span = SERVICE90.sermonEndMs - SERVICE90.sermonStartMs;
		let last = 0;
		for (const c of cues) {
			expect(c.startMs).toBeGreaterThanOrEqual(last);
			expect(c.endMs).toBeGreaterThan(c.startMs);
			expect(c.endMs).toBeLessThanOrEqual(span);
			expect(c.words.map((w) => w.text).join(' ')).toBe(c.text);
			expect(c.words[0].startMs).toBe(c.startMs);
			c.words.forEach((w, i) => expect(w.endMs).toBe(c.words[i + 1]?.startMs ?? c.endMs));
			last = c.endMs;
		}
	});

	it('is the file the Rust gate tests read', () => {
		const want = render();
		if (process.env.SS_UPDATE_FIXTURE === '1' || !existsSync(FILE)) {
			if (process.env.CI) throw new Error(`${FILE} is missing; write it with SS_UPDATE_FIXTURE=1`);
			mkdirSync(dirname(FILE), { recursive: true });
			writeFileSync(FILE, want);
		}
		expect(readFileSync(FILE, 'utf8')).toBe(want);
	});
});
