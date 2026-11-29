/**
 * Service dates for the import sheet, as `YYYY-MM-DD`. Plain functions, kept
 * apart from the sheet's state so they are easy to test.
 */
import type { ImportItem_Serialize as Item } from '../shell/bridge';

/** Where the date in a recording's field came from. */
export type DateFrom = 'name' | 'changed' | 'today';

/** A date as `YYYY-MM-DD` in the computer's own time zone. */
export function localDate(at: Date): string {
	const pad = (n: number) => String(n).padStart(2, '0');
	return `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())}`;
}

/**
 * The date to start with: the one in the file name, else the day the file
 * was last changed (in this computer's time zone), else today.
 */
export function startingDate(item: Item, today: Date = new Date()): [string, DateFrom] {
	if (item.date) return [item.date, 'name'];
	if (item.modifiedMs !== null) return [localDate(new Date(item.modifiedMs)), 'changed'];
	return [localDate(today), 'today'];
}

/** Whether `text` is a real day written `YYYY-MM-DD`. */
export function isDate(text: string): boolean {
	const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text);
	if (!m) return false;
	const [y, mo, d] = [Number(m[1]), Number(m[2]), Number(m[3])];
	// setUTCFullYear, unlike Date.UTC, takes years before 100 as they are.
	const at = new Date(0);
	at.setUTCFullYear(y, mo - 1, d);
	return (
		y >= 1 && at.getUTCFullYear() === y && at.getUTCMonth() === mo - 1 && at.getUTCDate() === d
	);
}
