/**
 * A part's times as the Speakers table shows and reads them, in
 * milliseconds from the start of the service.
 *
 * Shown as `M:SS.s` (`H:MM:SS.s` past an hour), to the tenth of a second.
 * Read back from that, or from `MM:SS`, `H:MM:SS` or plain seconds, with up
 * to three decimals after a point or a comma.
 */

/** `6:11.4`, `1:02:03.0`. */
export function partTime(ms: number): string {
	const tenths = Math.round(Math.max(0, ms) / 100);
	const secs = Math.floor(tenths / 10);
	const two = (n: number) => String(n).padStart(2, '0');
	const h = Math.floor(secs / 3600);
	const m = Math.floor(secs / 60) % 60;
	const s = `${two(secs % 60)}.${tenths % 10}`;
	return h ? `${h}:${two(m)}:${s}` : `${m}:${s}`;
}

/** The milliseconds in a typed time, or why it cannot be read. */
export function readPartTime(text: string): { ms: number } | { problem: string } {
	const typed = text.trim().replace(',', '.');
	if (!typed) return { problem: 'Type a time, like 6:11.4.' };
	const match = /^(\d+)(?::(\d{1,2}))?(?::(\d{1,2}))?(?:\.(\d{1,3}))?$/.exec(typed);
	if (!match) return { problem: 'Use numbers only, like 6:11.4.' };
	const [, a, b, c, fraction] = match;
	const parts = [a, b, c].filter((p): p is string => p !== undefined).map(Number);
	if (parts.slice(1).some((p) => p >= 60))
		return { problem: 'Minutes and seconds must be under 60.' };
	const seconds = parts.reduce((total, p) => total * 60 + p, 0);
	const ms = seconds * 1000 + (fraction ? Number(fraction.padEnd(3, '0')) : 0);
	if (!Number.isSafeInteger(ms) || ms > 0xffff_ffff) return { problem: 'That time is too long.' };
	return { ms };
}
