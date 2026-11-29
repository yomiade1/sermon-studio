import { defineConfig, devices } from '@playwright/test';

// Browser tests for the component gallery. Run with `pnpm test:e2e` after `pnpm build`
// (the web server below builds first when nothing is running on the port).
export default defineConfig({
	testDir: 'src',
	testMatch: '**/*.e2e.ts',
	fullyParallel: true,
	reporter: process.env.CI ? 'github' : 'list',
	use: {
		baseURL: 'http://localhost:4173',
		...devices['Desktop Chrome']
	},
	webServer: {
		command: 'pnpm build && pnpm preview --port 4173 --strictPort',
		port: 4173,
		reuseExistingServer: !process.env.CI
	}
});
