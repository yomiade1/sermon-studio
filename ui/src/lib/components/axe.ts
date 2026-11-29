import axe from 'axe-core';
import { expect } from 'vitest';

/**
 * Run axe-core on a rendered component and fail with a readable list of problems.
 * Colour contrast is left to the token test and the browser test: jsdom has no layout.
 */
export async function expectNoAxeViolations(node: Element = document.body): Promise<void> {
	const result = await axe.run(node, {
		rules: {
			'color-contrast': { enabled: false },
			// Page-level rules: a lone component is not a page. The gallery browser test runs them.
			region: { enabled: false },
			'landmark-one-main': { enabled: false },
			'page-has-heading-one': { enabled: false }
		}
	});
	const problems = result.violations.map(
		(v) => `${v.id}: ${v.help}\n  ${v.nodes.map((n) => n.html).join('\n  ')}`
	);
	expect(problems, problems.join('\n')).toEqual([]);
}
