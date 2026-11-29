import { createRawSnippet, type Snippet } from 'svelte';

/** A snippet that renders fixed HTML, for passing `children` in tests. */
export function html(markup: string): Snippet {
	return createRawSnippet(() => ({ render: () => markup }));
}

/** A snippet that receives one string argument, such as a tab panel's id. */
export function htmlWith(render: (arg: string) => string): Snippet<[string]> {
	return createRawSnippet((arg: () => string) => ({ render: () => render(arg()) }));
}
