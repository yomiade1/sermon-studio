/** Going to a sermon's page, from the Library, Activity or a search. */
import { goto } from '$app/navigation';
import { resolve } from '$app/paths';

/** The page address for sermon `id`, opened at transcript time `at` if given. */
export function sermonHref(id: string, at?: string | null): string {
	const query = new URLSearchParams({ id });
	if (at) query.set('at', at);
	return `${resolve('/(app)/sermon')}?${query.toString()}`;
}

/** Opens sermon `id`'s page. */
export function openSermon(id: string, at?: string | null): Promise<void> {
	// eslint-disable-next-line svelte/no-navigation-without-resolve -- resolved in sermonHref
	return goto(sermonHref(id, at));
}
