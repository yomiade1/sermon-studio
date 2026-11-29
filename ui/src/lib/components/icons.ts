/** Line icons from the prototype, drawn on a 24 by 24 grid with a 1.75 stroke. */
export const icons = {
	menu: 'M4 7h16M4 12h16M4 17h16',
	wave: 'M4 11v2M8 8v8M12 4v16M16 9v6M20 11v2',
	search: 'M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14zM20 20l-3.5-3.5',
	activity: 'M12 3a9 9 0 1 0 9 9M12 7v5l3 2',
	help: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM9.6 9.4a2.5 2.5 0 1 1 3.6 2.3c-.8.4-1.2 1-1.2 1.8M12 17h.01',
	settings: 'M4 7h9M17 7h3M4 17h3M11 17h9M15 5v4M9 15v4',
	library: 'M4 5h16v14H4zM4 9.5h16',
	todo: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 7.5v5M12 16h.01',
	done: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM8.2 12.4l2.6 2.6 5-5.4',
	check: 'M5 12.5l4.5 4.5L19 7.5',
	plus: 'M12 5v14M5 12h14',
	play: 'M8 5.5v13l11-6.5z',
	pause: 'M7 5h3.5v14H7zM13.5 5H17v14h-3.5z',
	left: 'M15 5l-7 7 7 7',
	right: 'M9 5l7 7-7 7',
	down: 'M5 9l7 7 7-7',
	more: 'M5.5 12h.01M12 12h.01M18.5 12h.01',
	import: 'M12 4v11M7.5 10.5L12 15l4.5-4.5M4 16v4h16v-4',
	warn: 'M12 4l9 16H3zM12 10v4.5M12 17.5h.01',
	lock: 'M7.5 11V8a4.5 4.5 0 0 1 9 0v3M5.5 11h13v9.5h-13z',
	folder: 'M3 7a1 1 0 0 1 1-1h5l2 2h9a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z',
	file: 'M6 3h8l4 4v14H6zM14 3v4h4',
	x: 'M6 6l12 12M18 6L6 18',
	undo: 'M8 8l-4 4 4 4M4 12h11a5 5 0 0 1 0 10h-3',
	copy: 'M9 9h11v11H9zM5 15V4h11',
	book: 'M12 6.5C10 5 7 4.5 4 5v13c3-.5 6 0 8 1.5 2-1.5 5-2 8-1.5V5c-3-.5-6 0-8 1.5zM12 6.5v13',
	send: 'M4 12l16-8-6 16-3-7z',
	list: 'M5 6h14M5 10h14M5 14h10M5 18h7',
	info: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 11v5M12 8h.01'
} as const;

export type IconName = keyof typeof icons;
