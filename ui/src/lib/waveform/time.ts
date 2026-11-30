/**
 * Times for the waveform, from milliseconds since the start of the recording.
 *
 * `clock` is what the screen shows (1.1.1's `clock`: `M:SS` or `H:MM:SS`),
 * with tenths when asked. `spoken` is what a screen reader says, with tenths
 * when there are any, so a 0.1-second step is always heard.
 */

function parts(ms: number) {
	const tenths = Math.floor(Math.max(0, ms) / 100);
	const secs = Math.floor(tenths / 10);
	return {
		h: Math.floor(secs / 3600),
		m: Math.floor(secs / 60) % 60,
		s: secs % 60,
		t: tenths % 10
	};
}

/** `38:40`, `1:14:05`; with `tenths`, `38:40.5`. */
export function clock(ms: number, tenths = false): string {
	const { h, m, s, t } = parts(ms);
	const ss = String(s).padStart(2, '0') + (tenths ? `.${t}` : '');
	return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

function unit(n: number | string, one: string): string {
	return n === 1 ? `1 ${one}` : `${n} ${one}s`;
}

/** `38 minutes 40 seconds`, `1 hour 0 minutes 5.5 seconds`. */
export function spoken(ms: number): string {
	const { h, m, s, t } = parts(ms);
	const out: string[] = [];
	if (h > 0) out.push(unit(h, 'hour'));
	if (h > 0 || m > 0) out.push(unit(m, 'minute'));
	out.push(unit(t ? `${s}.${t}` : s, 'second'));
	return out.join(' ');
}
