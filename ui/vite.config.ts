import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { svelteTesting } from '@testing-library/svelte/vite';
import { defineConfig } from 'vitest/config';

export default defineConfig({
	plugins: [
		sveltekit({
			compilerOptions: {
				// Force runes mode for the project, except for libraries. Can be removed in svelte 6.
				runes: ({ filename }) =>
					filename.split(/[/\\]/).includes('node_modules') ? undefined : true
			},

			adapter: adapter({ fallback: 'index.html' })
		}),
		// Browser resolve condition and automatic cleanup for component tests.
		svelteTesting()
	],
	// `pnpm tauri dev` loads this server; the port must match `devUrl` in
	// src-tauri/tauri.conf.json, so fail rather than move to another port.
	clearScreen: false,
	server: {
		host: 'localhost',
		port: 5173,
		strictPort: true
	},
	test: {
		environment: 'jsdom',
		include: ['src/**/*.test.ts'],
		// The token test reads the stylesheet as text.
		css: { include: [/tokens\.css/] },
		setupFiles: ['src/lib/components/test-setup.ts']
	}
});
