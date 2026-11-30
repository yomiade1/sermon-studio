/**
 * Drawing the waveform on a canvas.
 *
 * The bars are drawn twice into layers kept off screen, once in the quiet
 * colour (outside the section) and once in the ink colour (inside it), and
 * only when the view, the size, the peaks or the colours change. A frame then
 * costs two image copies and a few rectangles, whatever the handles and the
 * playhead are doing, so dragging stays at the screen's frame rate.
 *
 * Every colour comes from a CSS token (`readColours`), so the canvas follows
 * light, dark, higher contrast and Windows contrast themes like the rest of
 * the page.
 */

/** The canvas colours, read from the waveform's CSS custom properties. */
export interface WaveColours {
	/** Behind everything. */
	bg: string;
	/** Bars outside the section. */
	bar: string;
	/** Bars inside the section. */
	barIn: string;
	/** Behind the section. */
	inBg: string;
	/** The playhead: amber, "you are here". */
	playhead: string;
	/** The playhead's edge, so a thin amber line still stands out. */
	playheadEdge: string;
	/** A range being chosen with Shift and drag. */
	selection: string;
}

const PROPS: Record<keyof WaveColours, string> = {
	bg: '--wf-bg',
	bar: '--wf-bar',
	barIn: '--wf-bar-in',
	inBg: '--wf-in-bg',
	playhead: '--wf-playhead',
	playheadEdge: '--wf-playhead-edge',
	selection: '--wf-selection'
};

/**
 * Resolves each colour token to a colour the canvas can use, through `probe`
 * (an element inside the waveform with `forced-color-adjust: none`, so a
 * system colour resolves to the person's contrast theme).
 */
export function readColours(probe: HTMLElement): WaveColours {
	const out = {} as WaveColours;
	for (const [key, prop] of Object.entries(PROPS) as [keyof WaveColours, string][]) {
		probe.style.color = `var(${prop})`;
		out[key] = getComputedStyle(probe).color;
	}
	probe.style.color = '';
	return out;
}

/** Bars are 2 px wide, one every 3 px. */
export const BAR_PITCH = 3;
const BAR_WIDTH = 2;

/** What one frame shows, in CSS pixels. */
export interface Frame {
	/** The section's edges. */
	xStart: number;
	xEnd: number;
	/** The playhead, or null when it is out of view. */
	xPlay: number | null;
	/** A range being chosen, if any. */
	selection: [number, number] | null;
}

type Ctx = CanvasRenderingContext2D;

function context(canvas: HTMLCanvasElement): Ctx | null {
	try {
		return canvas.getContext('2d');
	} catch {
		return null;
	}
}

export class WaveRenderer {
	readonly canvas: HTMLCanvasElement;
	#ctx: Ctx | null;
	#outside = document.createElement('canvas');
	#inside = document.createElement('canvas');
	#width = 0;
	#height = 0;
	#dpr = 1;
	colours: WaveColours | null = null;
	/** Frames drawn, for the browser tests. */
	frames = 0;

	constructor(canvas: HTMLCanvasElement) {
		this.canvas = canvas;
		this.#ctx = context(canvas);
	}

	get ready(): boolean {
		return this.#ctx !== null && this.colours !== null && this.#width > 0;
	}

	/** How many bars fit. */
	get bars(): number {
		return Math.max(1, Math.floor(this.#width / BAR_PITCH));
	}

	get width(): number {
		return this.#width;
	}

	/** Size in CSS pixels; returns whether it changed. */
	resize(width: number, height: number, dpr: number): boolean {
		const w = Math.max(0, Math.floor(width));
		const h = Math.max(0, Math.floor(height));
		const d = Math.max(1, Math.min(3, dpr || 1));
		if (w === this.#width && h === this.#height && d === this.#dpr) return false;
		this.#width = w;
		this.#height = h;
		this.#dpr = d;
		for (const c of [this.canvas, this.#outside, this.#inside]) {
			c.width = Math.round(w * d);
			c.height = Math.round(h * d);
		}
		return true;
	}

	/** Draws the bar layers from loudness values (0 to 1), one per bar. */
	drawBars(values: Float32Array): void {
		if (!this.colours) return;
		const h = this.#height;
		const mid = h / 2;
		const room = h * 0.84;
		for (const [layer, colour] of [
			[this.#outside, this.colours.bar],
			[this.#inside, this.colours.barIn]
		] as const) {
			const g = context(layer);
			if (!g) continue;
			g.setTransform(this.#dpr, 0, 0, this.#dpr, 0, 0);
			g.clearRect(0, 0, this.#width, h);
			g.fillStyle = colour;
			for (let i = 0; i < values.length; i++) {
				const bar = Math.max(2, values[i] * room);
				g.fillRect(i * BAR_PITCH, mid - bar / 2, BAR_WIDTH, bar);
			}
		}
	}

	/** One frame: background, section, bars, selection and playhead. */
	compose(frame: Frame): void {
		const g = this.#ctx;
		const c = this.colours;
		if (!g || !c) return;
		const w = this.#width;
		const h = this.#height;
		this.frames++;
		g.setTransform(1, 0, 0, 1, 0, 0);
		g.clearRect(0, 0, this.canvas.width, this.canvas.height);
		g.setTransform(this.#dpr, 0, 0, this.#dpr, 0, 0);
		g.fillStyle = c.bg;
		g.fillRect(0, 0, w, h);

		const a = Math.max(0, Math.min(w, frame.xStart));
		const b = Math.max(0, Math.min(w, frame.xEnd));

		// Device pixels from here to the end of the section.
		g.setTransform(1, 0, 0, 1, 0, 0);
		g.drawImage(this.#outside, 0, 0);
		if (b > a) {
			const d = this.#dpr;
			const sx = Math.floor(a * d);
			const sw = Math.ceil(b * d) - sx;
			g.fillStyle = c.inBg;
			g.fillRect(sx, 0, sw, this.canvas.height);
			g.drawImage(this.#inside, sx, 0, sw, this.canvas.height, sx, 0, sw, this.canvas.height);
		}
		g.setTransform(this.#dpr, 0, 0, this.#dpr, 0, 0);

		if (frame.selection) {
			const [s0, s1] = frame.selection;
			g.globalAlpha = 0.35;
			g.fillStyle = c.selection;
			g.fillRect(Math.min(s0, s1), 0, Math.abs(s1 - s0), h);
			g.globalAlpha = 1;
		}

		if (frame.xPlay !== null) {
			const x = Math.round(frame.xPlay);
			// A dark edge either side of the amber line, and a head at the top.
			g.fillStyle = c.playheadEdge;
			g.fillRect(x - 2, 0, 5, h);
			g.beginPath();
			g.moveTo(x - 7, 0);
			g.lineTo(x + 8, 0);
			g.lineTo(x + 0.5, 9);
			g.closePath();
			g.fill();
			g.fillStyle = c.playhead;
			g.fillRect(x - 1, 0, 3, h);
			g.beginPath();
			g.moveTo(x - 5, 0);
			g.lineTo(x + 6, 0);
			g.lineTo(x + 0.5, 7);
			g.closePath();
			g.fill();
		}
	}
}
