import type { IconName } from './icons';

export interface SelectOption {
	value: string;
	label: string;
	disabled?: boolean;
}

export interface SegmentOption {
	value: string;
	label: string;
	icon?: IconName;
}

export interface TabItem {
	id: string;
	label: string;
	/** Step number shown in the tick, as on the sermon workspace. */
	step?: number;
	/** The step is finished: the tick turns green and reads "done". */
	done?: boolean;
	/** The step cannot be opened yet. Still reachable by keyboard so people find it. */
	disabled?: boolean;
}

export interface MenuItem {
	id: string;
	label: string;
	icon?: IconName;
	/** Removes or discards something. Shown in the problem colour. */
	danger?: boolean;
	disabled?: boolean;
	/** Draw a line above this item. */
	separator?: boolean;
}

export interface Command {
	id: string;
	label: string;
	icon?: IconName;
	/** Short text on the right: a shortcut or where the command leads. */
	hint?: string;
	/** Extra words that should find this command. */
	keywords?: readonly string[];
}

export type Tone = 'info' | 'caution' | 'done' | 'problem';
