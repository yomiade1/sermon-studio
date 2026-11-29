import { defineConfig, devices } from '@playwright/test';

// Browser tests: the component gallery, the editor spike and the app shell. Run with
// `pnpm test:e2e`; the web server below builds first when nothing is running on the port.
// The build includes the mock core (VITE_SS_MOCK=1) so the shell runs without the app;
// it is a test build only and is never shipped. Set PW_PORT to use another port.
const port = Number(process.env.PW_PORT ?? 4173);

export default defineConfig({
	testDir: 'src',
	testMatch: '**/*.e2e.ts',
	fullyParallel: true,
	reporter: process.env.CI ? 'github' : 'list',
	use: {
		baseURL: `http://localhost:${port}`,
		...devices['Desktop Chrome']
	},
	projects: [
		{ name: 'browser', grepInvert: /@timing/ },
		// Timings run last, on their own, so other tests do not compete for the CPU.
		// At 4× slower CPU a shared runner sometimes shows one unattributed task just
		// over 50 ms even on a page doing nothing (seen on the gallery), so a timing
		// may run again; a real stall fails every time. Retries show as "flaky".
		{ name: 'timing', grep: /@timing/, dependencies: ['browser'], retries: 2 }
	],
	webServer: {
		command: `pnpm build && pnpm preview --port ${port} --strictPort`,
		env: { VITE_SS_MOCK: '1' },
		port,
		reuseExistingServer: !process.env.CI
	}
});
