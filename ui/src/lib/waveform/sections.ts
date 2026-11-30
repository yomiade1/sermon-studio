/**
 * Parts of the service on the waveform: music, Scripture, prayer, preaching
 * and other parts, as 1.1.1 groups them (`ui/waveform.py` `SECTION_KINDS`).
 * Each has its own colour token and is always shown with its name, so colour
 * is never the only sign.
 */

export type SectionKind = 'music' | 'scripture' | 'prayer' | 'preaching' | 'other';

export interface Section {
	startMs: number;
	endMs: number;
	kind: SectionKind;
	/** What the part is called, such as "Bible reading". The kind's name when empty. */
	name?: string;
}

/** 1.1.1's names for each kind. */
export const KIND_NAMES: Record<SectionKind, string> = {
	music: 'Music',
	scripture: 'Scripture',
	prayer: 'Prayer',
	preaching: 'Preaching',
	other: 'Other'
};

/** The colour token for each kind. */
export const KIND_TOKENS: Record<SectionKind, string> = {
	music: '--s-music',
	scripture: '--s-scripture',
	prayer: '--s-prayer',
	preaching: '--s-preach',
	other: '--s-other'
};

export const KINDS = Object.keys(KIND_NAMES) as SectionKind[];

export function sectionName(section: Section): string {
	return section.name?.trim() || KIND_NAMES[section.kind];
}
