//! Keeps the web view on the app's own pages (`docs/PLAN.md` section 5,
//! item 7). A link or script that tries to load anything else is refused.

use tauri::plugin::TauriPlugin;
use tauri::{Runtime, Url};

/// Whether the web view may go to `url`: the app's bundled pages, or the
/// local development server in a debug build.
#[must_use]
pub fn allowed(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    match url.scheme() {
        "tauri" => host == "localhost",
        "http" | "https" if host == "tauri.localhost" => true,
        "http" if cfg!(debug_assertions) => host == "localhost" && url.port() == Some(5173),
        _ => false,
    }
}

/// A plugin that refuses every navigation [`allowed`] does not accept.
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("ss-navigation")
        .on_navigation(|_webview, url| {
            let ok = allowed(url);
            if !ok {
                // The scheme only: the address itself may be personal.
                tracing::warn!(scheme = url.scheme(), "a page tried to leave the app");
            }
            ok
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(url: &str) -> bool {
        allowed(&url.parse().unwrap())
    }

    #[test]
    fn only_the_app_pages_are_allowed() {
        assert!(ok("tauri://localhost/"));
        assert!(ok("http://tauri.localhost/settings"));
        assert!(!ok("https://example.org/"));
        assert!(!ok("file:///C:/Windows/"));
        assert!(!ok("http://localhost:8080/"));
        assert!(!ok("tauri://elsewhere/"));
        assert_eq!(ok("http://localhost:5173/"), cfg!(debug_assertions));
    }
}
