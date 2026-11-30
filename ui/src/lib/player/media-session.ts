/**
 * The keyboard's media keys and Windows' media overlay, through the Media
 * Session API: play, pause, stop, back and forward 10 seconds (also on the
 * previous and next track keys, which many keyboards have instead), and
 * moving to a time from the overlay.
 */
import { SKIP_SECONDS, type Player } from './player.svelte';

type Session = Pick<MediaSession, 'setActionHandler' | 'setPositionState'> & {
	metadata: MediaMetadata | null;
	playbackState: MediaSessionPlaybackState;
};

/** The browser's media session, if it has one. */
export function browserSession(): Session | null {
	return typeof navigator !== 'undefined' && 'mediaSession' in navigator
		? navigator.mediaSession
		: null;
}

const ACTIONS: MediaSessionAction[] = [
	'play',
	'pause',
	'stop',
	'seekbackward',
	'seekforward',
	'previoustrack',
	'nexttrack',
	'seekto'
];

/** Hands the media keys to `player`. Returns the way to take them back. */
export function connectMediaKeys(
	player: Player,
	session: Session | null = browserSession()
): () => void {
	if (!session) return () => {};
	const back = (d?: MediaSessionActionDetails) => player.skip(-(d?.seekOffset ?? SKIP_SECONDS));
	const forward = (d?: MediaSessionActionDetails) => player.skip(d?.seekOffset ?? SKIP_SECONDS);
	const handlers: Record<string, MediaSessionActionHandler> = {
		play: () => void player.play(),
		pause: () => player.pause(),
		stop: () => player.pause(),
		seekbackward: back,
		seekforward: forward,
		previoustrack: () => back(),
		nexttrack: () => forward(),
		seekto: (d) => {
			if (typeof d.seekTime === 'number') player.seek(d.seekTime);
		}
	};
	for (const action of ACTIONS) {
		try {
			session.setActionHandler(action, handlers[action]);
		} catch {
			// This browser does not know the action.
		}
	}
	return () => {
		for (const action of ACTIONS) {
			try {
				session.setActionHandler(action, null);
			} catch {
				// As above.
			}
		}
		session.playbackState = 'none';
		session.metadata = null;
	};
}

/** Tells the overlay what is playing and where. Safe to call often. */
export function describeToSession(
	player: Player,
	session: Session | null = browserSession()
): void {
	if (!session) return;
	session.playbackState =
		player.status === 'empty' ? 'none' : player.playing ? 'playing' : 'paused';
	if (player.status === 'empty') {
		session.metadata = null;
		return;
	}
	const title = player.title || 'Sermon Studio';
	if (typeof MediaMetadata !== 'undefined' && session.metadata?.title !== title) {
		session.metadata = new MediaMetadata({ title, artist: 'Sermon Studio' });
	}
	if (player.duration > 0) {
		try {
			session.setPositionState({
				duration: player.duration,
				playbackRate: player.rate,
				position: Math.min(player.position, player.duration)
			});
		} catch {
			// A position the browser will not take; the overlay keeps the last one.
		}
	}
}
