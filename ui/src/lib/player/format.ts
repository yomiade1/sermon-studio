/**
 * Times for the player, in seconds as the media element counts them: on a
 * clock ("1:02:03", "4:05") and in words for screen readers ("1 hour,
 * 2 minutes, 3 seconds").
 */

function parts(seconds: number): [number, number, number] {
	const whole = Math.max(0, Math.floor(Number.isFinite(seconds) ? seconds : 0));
	return [Math.floor(whole / 3600), Math.floor((whole % 3600) / 60), whole % 60];
}

/** "4:05", or "1:02:03" from an hour. */
export function clock(seconds: number): string {
	const [h, m, s] = parts(seconds);
	const ss = String(s).padStart(2, '0');
	return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

function unit(n: number, one: string): string {
	return `${n} ${one}${n === 1 ? '' : 's'}`;
}

/** "1 hour, 2 minutes, 3 seconds"; "0 seconds" at the start. */
export function spoken(seconds: number): string {
	const [h, m, s] = parts(seconds);
	const words: string[] = [];
	if (h) words.push(unit(h, 'hour'));
	if (m) words.push(unit(m, 'minute'));
	if (s || words.length === 0) words.push(unit(s, 'second'));
	return words.join(', ');
}

/** "1.25×" for a speed. */
export function speed(rate: number): string {
	return `${rate}×`;
}
