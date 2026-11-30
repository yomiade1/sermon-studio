/**
 * Times the Boundaries page shows and reads, in milliseconds from the start
 * of the recording.
 *
 * A time field shows `HH:MM:SS`, with `.mmm` only when there are
 * milliseconds (1.1.1 `CutReview._format_time`), and reads that back
 * exactly. It also takes `MM:SS`, plain seconds and a fraction of a second
 * with a point or a comma, as 1.1.1's `parse_time` does.
 */

/** `00:25:12`, or `00:25:12.500`. */
export function fieldTime(ms: number): string {
	const whole = Math.max(0, Math.round(ms));
	const secs = Math.floor(whole / 1000);
	const rest = whole % 1000;
	const two = (n: number) => String(n).padStart(2, '0');
	const text = `${two(Math.floor(secs / 3600))}:${two(Math.floor(secs / 60) % 60)}:${two(secs % 60)}`;
	return rest ? `${text}.${String(rest).padStart(3, '0')}` : text;
}

/** What is wrong with a typed time. */
export const TIME_WORDS = 'Use numbers only, like 00:32:10.';

/**
 * The milliseconds in a typed time, or the reason it cannot be read.
 * Parts after the first must be under 60.
 */
export function readTime(text: string): { ms: number } | { problem: string } {
	const typed = text.trim().replace(',', '.');
	if (!typed) return { problem: 'Type a time, like 00:32:10.' };
	const match = /^(\d+)(?::(\d{1,2}))?(?::(\d{1,2}))?(?:\.(\d{1,3}))?$/.exec(typed);
	if (!match) return { problem: TIME_WORDS };
	const [, a, b, c, fraction] = match;
	const parts = [a, b, c].filter((p): p is string => p !== undefined).map(Number);
	if (parts.slice(1).some((p) => p >= 60))
		return { problem: 'Minutes and seconds must be under 60.' };
	const seconds = parts.reduce((total, p) => total * 60 + p, 0);
	const ms = seconds * 1000 + (fraction ? Number(fraction.padEnd(3, '0')) : 0);
	if (!Number.isSafeInteger(ms) || ms > 0xffff_ffff) return { problem: 'That time is too long.' };
	return { ms };
}

/** `48 minutes`, `1 hour 2 minutes`: a length to read, to the minute or second. */
export function lengthWords(ms: number): string {
	const secs = Math.round(Math.max(0, ms) / 1000);
	const h = Math.floor(secs / 3600);
	const m = Math.floor(secs / 60) % 60;
	const s = secs % 60;
	const unit = (n: number, one: string) => (n === 1 ? `1 ${one}` : `${n} ${one}s`);
	const out: string[] = [];
	if (h) out.push(unit(h, 'hour'));
	if (m) out.push(unit(m, 'minute'));
	if (s || !out.length) out.push(unit(s, 'second'));
	return out.join(' ');
}
