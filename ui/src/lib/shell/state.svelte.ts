/** State shared by the shell and its pages. */
import { LibraryView } from './library.svelte';

/** The Library list the sidebar and the Library page show. */
export const library = new LibraryView();

/** Which sheets are open. */
export const sheets = $state({ settings: false, help: false, palette: false, sidebar: false });
