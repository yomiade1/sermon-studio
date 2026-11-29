//! The typed bridge between the interface and the core.
//!
//! Commands are requests from the interface; events are pushed by the core
//! (`docs/PLAN.md`, section 3.5). Every command and event is listed once, in
//! `bridge_builder!`, which drives both the Tauri invoke handler and the generated
//! TypeScript bindings. A new command must also be listed in `build.rs` and granted
//! in a capability file, or the interface is refused when it calls it.

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use serde::{Deserialize, Serialize};
use specta_typescript::Typescript;
use tauri::{AppHandle, Runtime, State};
use tauri_specta::{ErrorHandlingMode, Event};

/// Header written at the top of the generated bindings.
const BINDINGS_HEADER: &str = "// Generated from src-tauri/src/bridge.rs. Regenerate with:\n// cargo test -p ss-app bindings_are_generated";

/// Lists every command and event once. `collect_commands!` needs the runtime type
/// spelled out, so this is a macro used by each [`Bridged`] runtime.
macro_rules! bridge_builder {
    ($runtime:ty) => {
        tauri_specta::Builder::<$runtime>::new()
            .error_handling(ErrorHandlingMode::Result)
            .commands(tauri_specta::collect_commands![ping::<$runtime>])
            .events(tauri_specta::collect_events![PingReceived])
    };
}

/// A Tauri runtime the app's commands and events are registered for: the real
/// web view, and the mock runtime in tests.
pub trait Bridged: Runtime {
    /// The app's commands and events for this runtime.
    fn bridge() -> tauri_specta::Builder<Self>;
}

impl Bridged for tauri::Wry {
    fn bridge() -> tauri_specta::Builder<Self> {
        bridge_builder!(tauri::Wry)
    }
}

#[cfg(test)]
impl Bridged for tauri::test::MockRuntime {
    fn bridge() -> tauri_specta::Builder<Self> {
        bridge_builder!(tauri::test::MockRuntime)
    }
}

/// Writes the TypeScript bindings for every command and event to `path`.
///
/// # Errors
///
/// Returns an error if a type cannot be expressed in TypeScript or the file cannot
/// be written.
pub fn export_bindings(path: &Path) -> Result<(), specta_typescript::Error> {
    tauri::Wry::bridge().export(Typescript::default().header(BINDINGS_HEADER), path)
}

/// Counts pings so each reply and event carries a rising sequence number.
#[derive(Debug, Default)]
pub struct PingCounter(AtomicU32);

impl PingCounter {
    fn next(&self) -> u32 {
        self.0.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
    }
}

/// The reply to [`ping`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Pong {
    /// Rises by one with every ping.
    pub sequence: u32,
    /// The message, sent back.
    pub reply: String,
}

/// Sent to the interface each time [`ping`] runs.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, tauri_specta::Event,
)]
#[serde(rename_all = "camelCase")]
pub struct PingReceived {
    /// The same number as the [`Pong`] for this ping.
    pub sequence: u32,
    /// The message that was sent.
    pub message: String,
}

/// Why a ping failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PingError {
    /// The message was blank.
    #[error("Type a message first.")]
    EmptyMessage,
    /// The event could not be sent to the interface.
    #[error("The app could not send the reply. {detail}")]
    NotSent {
        /// What went wrong, for the log.
        detail: String,
    },
}

/// A sample command that proves the bridge works both ways: it answers the call and
/// emits a [`PingReceived`] event.
///
/// # Errors
///
/// [`PingError::EmptyMessage`] if `message` is blank; [`PingError::NotSent`] if the
/// event cannot be emitted.
#[tauri::command]
#[specta::specta]
pub async fn ping<R: Runtime>(
    app: AppHandle<R>,
    counter: State<'_, PingCounter>,
    message: String,
) -> Result<Pong, PingError> {
    if message.trim().is_empty() {
        return Err(PingError::EmptyMessage);
    }
    let sequence = counter.next();
    tracing::debug!(sequence, "ping");
    PingReceived {
        sequence,
        message: message.clone(),
    }
    .emit(&app)
    .map_err(|error| PingError::NotSent {
        detail: error.to_string(),
    })?;
    Ok(Pong {
        sequence,
        reply: message,
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::Duration;

    use tauri::ipc::{CallbackFn, InvokeBody};
    use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
    use tauri::webview::InvokeRequest;
    use tauri::{App, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

    use super::*;

    fn bindings_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/src/lib/bindings.ts")
    }

    fn app() -> App<MockRuntime> {
        crate::build(mock_builder(), tauri::generate_context!()).unwrap()
    }

    fn window(app: &App<MockRuntime>, label: &str) -> WebviewWindow<MockRuntime> {
        WebviewWindowBuilder::new(app, label, WebviewUrl::default())
            .build()
            .unwrap()
    }

    fn invoke(
        window: &WebviewWindow<MockRuntime>,
        cmd: &str,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, serde_json::Value> {
        let url = if cfg!(windows) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        };
        get_ipc_response(
            window,
            InvokeRequest {
                cmd: cmd.into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: url.parse().unwrap(),
                body: InvokeBody::Json(body),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .map(|body| body.deserialize::<serde_json::Value>().unwrap())
    }

    #[test]
    fn ping_replies_and_emits_an_event() {
        let app = app();
        let main = window(&app, "main");
        let (sender, events) = mpsc::channel();
        PingReceived::listen(&app, move |event| {
            sender.send(event.payload).unwrap();
        });

        for expected in 1..=2 {
            let reply = invoke(&main, "ping", serde_json::json!({ "message": "hello" }));
            let pong: Pong = serde_json::from_value(reply.unwrap()).unwrap();
            assert_eq!(
                pong,
                Pong {
                    sequence: expected,
                    reply: "hello".into()
                }
            );
            let event = events.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(
                event,
                PingReceived {
                    sequence: expected,
                    message: "hello".into()
                }
            );
        }
    }

    #[test]
    fn ping_refuses_a_blank_message() {
        let app = app();
        let main = window(&app, "main");
        let error = invoke(&main, "ping", serde_json::json!({ "message": "  " })).unwrap_err();
        let error: PingError = serde_json::from_value(error).unwrap();
        assert_eq!(error, PingError::EmptyMessage);
    }

    #[test]
    fn ping_is_refused_outside_the_main_window() {
        let app = app();
        let other = window(&app, "other");
        let error = invoke(&other, "ping", serde_json::json!({ "message": "hello" })).unwrap_err();
        assert!(
            error
                .as_str()
                .is_some_and(|text| text.contains("not allowed")),
            "expected an access refusal, got {error}"
        );
    }

    /// Regenerates `ui/src/lib/bindings.ts`. CI runs this and then fails if the
    /// committed file differs, so the bindings never fall behind the Rust types.
    #[test]
    fn bindings_are_generated() {
        let path = bindings_path();
        export_bindings(&path).unwrap();
        let bindings = std::fs::read_to_string(&path).unwrap();
        assert!(
            bindings.contains("ping: ("),
            "ping command missing:\n{bindings}"
        );
        assert!(
            bindings.contains("pingReceived"),
            "event missing:\n{bindings}"
        );
        assert!(bindings.contains("export type Pong"), "Pong type missing");
    }
}
