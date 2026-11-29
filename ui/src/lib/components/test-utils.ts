import { createRawSnippet, type Snippet } from 'svelte';

/**
 * A snippet that renders fixed HTML, for passing `children` in tests. A raw
 * snippet must render one element, so plain text is wrapped in a span.
 */
export function html(markup: string): Snippet {
	const one = markup.trimStart().startsWith('<') ? markup : `<span>${markup}</span>`;
	return createRawSnippet(() => ({ render: () => one }));
}

/** A snippet that receives one string argument, such as a tab panel's id. */
export function htmlWith(render: (arg: string) => string): Snippet<[string]> {
	return createRawSnippet((arg: () => string) => ({ render: () => render(arg()) }));
}
