import { describe, expect, it } from 'vitest';
import { contrastRatio, luminance } from './contrast';
import { nonTextPairs, textPairs } from './contrast-pairs';
import { themes } from './tokens';

describe('contrast maths', () => {
	it('matches the WCAG reference values', () => {
		expect(contrastRatio('#000000', '#FFFFFF')).toBeCloseTo(21, 5);
		expect(contrastRatio('#FFFFFF', '#FFFFFF')).toBeCloseTo(1, 5);
		// #767676 on white is the well-known 4.54:1 grey.
		expect(contrastRatio('#767676', '#FFFFFF')).toBeCloseTo(4.54, 2);
		expect(luminance('#FFFFFF')).toBeCloseTo(1, 5);
	});

	it('rejects colours it cannot read', () => {
		expect(() => luminance('red')).toThrow();
	});
});

describe.each(Object.entries(themes))('token contrast in %s', (_name, palette) => {
	it.each(textPairs.map((p) => [`${p.fg} on ${p.bg} (${p.use})`, p] as const))(
		'text %s is at least 4.5:1',
		(_label, p) => {
			expect(contrastRatio(palette[p.fg], palette[p.bg])).toBeGreaterThanOrEqual(4.5);
		}
	);

	it.each(nonTextPairs.map((p) => [`${p.fg} on ${p.bg} (${p.use})`, p] as const))(
		'border or ring %s is at least 3:1',
		(_label, p) => {
			expect(contrastRatio(palette[p.fg], palette[p.bg])).toBeGreaterThanOrEqual(3);
		}
	);
});
