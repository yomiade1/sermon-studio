/**
 * The Phase 3 gate's fixture, shared by every timing test: a made-up
 * 90-minute service (`waveform/synthetic.ts`) whose sermon, 26:00 to 74:00,
 * has 1,500 lines with word times. The mock core gives it with
 * `?mockFixture=service90`: the Transcript page's lines (`transcript/mock.ts`),
 * and the same lines as the service's words in the sermon on the Boundaries
 * page. The Rust gate tests read the same lines from
 * `fixtures/synthetic/service-90/sermon.json`, which `service90.test.ts`
 * keeps equal to the mock's. No real recording or sermon is in it.
 */
import { SERVICE_MS } from '../waveform/synthetic';

/** The URL switch's value: `?mockFixture=service90`. */
export const FIXTURE = 'service90';

export const SERVICE90 = {
	serviceMs: SERVICE_MS,
	sermonStartMs: 26 * 60_000,
	sermonEndMs: 74 * 60_000,
	cues: 1500
} as const;

/** One line of the sermon, times from the sermon's start. */
export interface FixtureCue {
	startMs: number;
	endMs: number;
	text: string;
	words: { startMs: number; endMs: number; text: string; unsure: boolean }[];
}
