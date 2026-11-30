/**
 * Line times as a volunteer types and reads them: "1:02.35" is one minute,
 * 2.35 seconds. Hours are allowed ("1:02:03.5"), and so are plain seconds
 * ("75.5"). Times are kept to the millisecond, as the core keeps them.
 */

/** Milliseconds as "m:ss" or "h:mm:ss", with any part of a second after a point. */
export function timeText(ms: number): string {
	const total = Math.max(0, Math.round(ms));
	const whole = Math.floor(total / 1000);
	const part = total % 1000;
	const h = Math.floor(whole / 3600);
	const m = Math.floor((whole % 3600) / 60);
	const s = whole % 60;
	const ss = String(s).padStart(2, '0');
	const frac = part ? `.${String(part).padStart(3, '0').replace(/0+$/, '')}` : '';
	return h ? `${h}:${String(m).padStart(2, '0')}:${ss}${frac}` : `${m}:${ss}${frac}`;
}

/**
 * A typed time as milliseconds, or null when it cannot be read. Seconds
 * and minutes after the first part must be below 60.
 */
export function parseTime(text: string): number | null {
	const t = text.trim();
	if (!/^\d+(:\d{1,2}){0,2}(\.\d{1,3})?$/.test(t)) return null;
	const [main, frac = ''] = t.split('.');
	const parts = main.split(':').map(Number);
	if (parts.slice(1).some((p) => p >= 60)) return null;
	const seconds = parts.reduce((sum, p) => sum * 60 + p, 0);
	return seconds * 1000 + Number(frac.padEnd(3, '0'));
}
