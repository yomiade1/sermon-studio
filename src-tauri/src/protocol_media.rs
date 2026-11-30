//! The player's audio, served by the `ss-media` URI scheme with HTTP range
//! requests (`docs/PLAN.md`, section 3.5: audio goes through a protocol, not
//! through commands).
//!
//! The interface asks for audio by project id and kind, never by path:
//!
//! - `/<project>/service`: the working audio, `full_service.mp3`.
//! - `/<project>/sermon/<cut>`: a sermon's audio, `sermon.mp3` (`cut_1`'s
//!   is in the project folder, later cuts' in a folder named after the cut,
//!   as `docs/reference/COMPATIBILITY.md` lays them out).
//!
//! Each segment is percent-encoded. In the web view the address is
//! `ss-media://localhost/…` on Linux and `http://ss-media.localhost/…` on
//! Windows.
//!
//! The core looks the project up in the library and builds the file's path
//! itself from the project's folder (its work folder when it has one). A
//! request for a project or cut the library does not have, an address in
//! another shape, a cut id that is not a plain name, or a file that turns out
//! to be outside the project folder (through a link) is refused. Nothing is
//! ever written. A refusal's body never names a path.
//!
//! Only the main window may ask, only with `GET`, `HEAD` or a CORS
//! `OPTIONS`. A range answer is at most [`MAX_CHUNK`] bytes; the media
//! element asks again for the rest. Answers are made on a blocking thread,
//! never on the thread that called.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, PathBuf};

use ss_store::Reader;
use tauri::http::{HeaderMap, HeaderValue, Method, Request, Response, StatusCode, header};
use tauri::{Manager, Runtime, UriSchemeContext, UriSchemeResponder};

use crate::library::Library;
use crate::startup::MAIN_WINDOW;

/// The URI scheme's name.
pub const SCHEME: &str = "ss-media";

/// The most one range answer holds. The media element asks for the next
/// part as it plays, so memory stays small however long the service is.
pub const MAX_CHUNK: u64 = 1024 * 1024;

/// The working audio's file name.
const SERVICE_FILE: &str = ss_media::decode::SERVICE_AUDIO_FILE;
/// A sermon's audio file name.
const SERMON_FILE: &str = "sermon.mp3";
/// The cut whose files live in the project folder itself.
const FIRST_CUT: &str = "cut_1";

/// The longest project or cut id accepted in an address.
const MAX_ID: usize = 200;

/// Which audio of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaKind {
    /// The working audio of the whole service.
    Service,
    /// A sermon's own audio, by cut id.
    Sermon { cut: String },
}

/// What an address asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaRequest {
    pub project: String,
    pub kind: MediaKind,
}

/// Why a request was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The address is not one this protocol makes.
    #[error("This audio address is not one Sermon Studio uses.")]
    BadAddress,
    /// The library has no such project or cut, or the file is not there.
    #[error("This audio could not be found.")]
    NotFound,
    /// The file is outside the project folder, or the window may not ask.
    #[error("This audio cannot be played here.")]
    Forbidden,
    /// Only `GET`, `HEAD` and `OPTIONS` are answered.
    #[error("This audio can only be read.")]
    Method,
    /// The library could not be read.
    #[error("The library could not be read.")]
    Unavailable,
}

impl Refusal {
    fn status(self) -> StatusCode {
        match self {
            Self::BadAddress => StatusCode::BAD_REQUEST,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::Method => StatusCode::METHOD_NOT_ALLOWED,
            Self::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        }
    }
}

/// A file found for a request: the project folder and the file in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    pub folder: PathBuf,
    pub file: PathBuf,
}

/// Decodes `%XX` escapes. `None` for a broken escape or text that is not
/// UTF-8.
fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            let hex = std::str::from_utf8(hex).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A project id as the library keeps it: not empty, no control characters.
fn valid_project(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID && !id.chars().any(char::is_control)
}

/// A cut id that can only ever be one folder name: letters, digits, `_`
/// and `-`, and not only dots.
fn valid_cut(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Reads an address's path: `/<project>/service` or
/// `/<project>/sermon/<cut>`.
///
/// # Errors
///
/// [`Refusal::BadAddress`] for anything else.
pub fn parse(path: &str) -> Result<MediaRequest, Refusal> {
    let rest = path.strip_prefix('/').ok_or(Refusal::BadAddress)?;
    let parts = rest
        .split('/')
        .map(percent_decode)
        .collect::<Option<Vec<_>>>()
        .ok_or(Refusal::BadAddress)?;
    let (project, kind) = match parts.as_slice() {
        [project, kind] if kind == "service" => (project, MediaKind::Service),
        [project, kind, cut] if kind == "sermon" && valid_cut(cut) => {
            (project, MediaKind::Sermon { cut: cut.clone() })
        }
        _ => return Err(Refusal::BadAddress),
    };
    if !valid_project(project) {
        return Err(Refusal::BadAddress);
    }
    Ok(MediaRequest {
        project: project.clone(),
        kind,
    })
}

/// Finds the file a request names, from what the library records. The path
/// is built here from the project folder and fixed file names; nothing from
/// the address becomes part of it except a cut id the library has.
///
/// # Errors
///
/// [`Refusal::NotFound`] for a project or cut the library does not have;
/// [`Refusal::Unavailable`] if the library could not be read.
pub fn locate(reader: &Reader, request: &MediaRequest) -> Result<Located, Refusal> {
    let unavailable = |error: ss_store::StoreError| {
        tracing::warn!(%error, "the library could not be read for audio");
        Refusal::Unavailable
    };
    let record = reader
        .project_record(&request.project)
        .map_err(unavailable)?
        .ok_or(Refusal::NotFound)?;
    let folder = PathBuf::from(record.work_folder.unwrap_or(record.folder));
    let file = match &request.kind {
        MediaKind::Service => folder.join(SERVICE_FILE),
        MediaKind::Sermon { cut } => {
            let cuts = reader.cuts(&request.project).map_err(unavailable)?;
            if !cuts.iter().any(|c| &c.id == cut) {
                return Err(Refusal::NotFound);
            }
            if cut == FIRST_CUT {
                folder.join(SERMON_FILE)
            } else {
                folder.join(cut).join(SERMON_FILE)
            }
        }
    };
    Ok(Located { folder, file })
}

/// Opens the located file for reading, after checking that it really is a
/// file inside the project folder once links are followed.
fn open_inside(located: &Located) -> Result<(File, u64), Refusal> {
    let plain = located
        .file
        .strip_prefix(&located.folder)
        .is_ok_and(|rest| rest.components().all(|c| matches!(c, Component::Normal(_))));
    if !plain {
        return Err(Refusal::Forbidden);
    }
    let folder = located
        .folder
        .canonicalize()
        .map_err(|_| Refusal::NotFound)?;
    let file = located.file.canonicalize().map_err(|_| Refusal::NotFound)?;
    if !file.starts_with(&folder) || file == folder {
        return Err(Refusal::Forbidden);
    }
    let opened = File::open(&file).map_err(|_| Refusal::NotFound)?;
    let meta = opened.metadata().map_err(|_| Refusal::NotFound)?;
    if !meta.is_file() {
        return Err(Refusal::NotFound);
    }
    Ok((opened, meta.len()))
}

/// What a `Range` header asks for, against a file of `len` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    /// No usable range: the whole file.
    Whole,
    /// Bytes `start..=end`, already clamped to the file.
    Part { start: u64, end: u64 },
    /// A range wholly past the end of the file.
    Unsatisfiable,
}

/// Reads a `Range` header. A header that cannot be read, or that asks for
/// several ranges, is ignored and the whole file is sent, as RFC 9110
/// allows.
#[must_use]
pub fn wanted(range: Option<&HeaderValue>, len: u64) -> Wanted {
    let Some(spec) = range
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().strip_prefix("bytes="))
    else {
        return Wanted::Whole;
    };
    if spec.contains(',') {
        return Wanted::Whole;
    }
    let Some((first, last)) = spec.trim().split_once('-') else {
        return Wanted::Whole;
    };
    let number = |s: &str| -> Option<u64> {
        let s = s.trim();
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse().ok()
    };
    match (first.trim().is_empty(), number(first), number(last)) {
        // `bytes=-n`: the last n bytes.
        (true, _, Some(n)) => {
            if n == 0 || len == 0 {
                Wanted::Unsatisfiable
            } else {
                Wanted::Part {
                    start: len - n.min(len),
                    end: len - 1,
                }
            }
        }
        (false, Some(start), end) => {
            if !last.trim().is_empty() && end.is_none() {
                return Wanted::Whole;
            }
            if end.is_some_and(|end| end < start) {
                return Wanted::Whole;
            }
            if start >= len {
                return Wanted::Unsatisfiable;
            }
            Wanted::Part {
                start,
                end: end.map_or(len - 1, |end| end.min(len - 1)),
            }
        }
        _ => Wanted::Whole,
    }
}

/// The origins the app's pages load from: Windows, Linux, and the
/// development server in a debug build.
fn allowed_origin(origin: &str) -> bool {
    matches!(
        origin,
        "http://tauri.localhost" | "https://tauri.localhost" | "tauri://localhost"
    ) || (cfg!(debug_assertions) && origin == "http://localhost:5173")
}

/// Starts an answer with the headers every answer has: CORS for the app's
/// own origin (the player routes the audio through Web Audio, which needs
/// it), no sniffing, and no caching between sessions.
fn base(headers: &HeaderMap, status: StatusCode) -> tauri::http::response::Builder {
    let mut builder = Response::builder()
        .status(status)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::VARY, "Origin");
    if let Some(origin) = headers
        .get(header::ORIGIN)
        .and_then(|o| o.to_str().ok())
        .filter(|o| allowed_origin(o))
    {
        builder = builder
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin)
            .header(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                "Content-Range, Content-Length, Accept-Ranges",
            );
    }
    builder
}

/// An answer with only a status and a short plain message.
fn plain(headers: &HeaderMap, status: StatusCode, message: &str) -> Response<Vec<u8>> {
    base(headers, status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(message.as_bytes().to_vec())
        .unwrap_or_else(|_| fallback(status))
}

/// The refusal for `why`. Its body is one of the fixed messages, never a
/// path.
#[must_use]
pub fn refused(headers: &HeaderMap, why: Refusal) -> Response<Vec<u8>> {
    plain(headers, why.status(), &why.to_string())
}

/// An answer with no headers, should a builder ever refuse the headers.
fn fallback(status: StatusCode) -> Response<Vec<u8>> {
    let mut response = Response::new(Vec::new());
    *response.status_mut() = status;
    response
}

/// Reads `start..=end` of `file`.
fn read_part(file: &mut File, start: u64, end: u64) -> std::io::Result<Vec<u8>> {
    let count = end - start + 1;
    file.seek(SeekFrom::Start(start))?;
    let mut body = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
    file.take(count).read_to_end(&mut body)?;
    Ok(body)
}

/// Answers `request` for the file `located` found (or the refusal). Blocks
/// on the file: call it off the async threads.
#[must_use]
pub fn serve(
    method: &Method,
    headers: &HeaderMap,
    located: Result<Located, Refusal>,
) -> Response<Vec<u8>> {
    if method == Method::OPTIONS {
        return base(headers, StatusCode::NO_CONTENT)
            .header(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, HEAD, OPTIONS")
            .header(header::ACCESS_CONTROL_ALLOW_HEADERS, "Range")
            .header(header::ALLOW, "GET, HEAD, OPTIONS")
            .body(Vec::new())
            .unwrap_or_else(|_| fallback(StatusCode::NO_CONTENT));
    }
    if method != Method::GET && method != Method::HEAD {
        return refused(headers, Refusal::Method);
    }
    let (mut file, len) = match located.and_then(|l| open_inside(&l)) {
        Ok(found) => found,
        Err(why) => return refused(headers, why),
    };
    let head = method == Method::HEAD;
    let mut answer = |status: StatusCode, start: u64, end: Option<u64>| {
        let count = end.map_or(0, |end| end - start + 1);
        let body = match (head, end) {
            (false, Some(end)) => match read_part(&mut file, start, end) {
                Ok(body) => body,
                Err(error) => {
                    tracing::warn!(%error, "audio could not be read");
                    return refused(headers, Refusal::NotFound);
                }
            },
            _ => Vec::new(),
        };
        let mut builder = base(headers, status)
            .header(header::CONTENT_TYPE, "audio/mpeg")
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, count);
        if status == StatusCode::PARTIAL_CONTENT
            && let Some(end) = end
        {
            builder = builder.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
        }
        builder.body(body).unwrap_or_else(|_| fallback(status))
    };
    match wanted(headers.get(header::RANGE), len) {
        Wanted::Whole => answer(StatusCode::OK, 0, len.checked_sub(1)),
        Wanted::Part { start, end } => {
            let end = end.min(start + MAX_CHUNK - 1);
            answer(StatusCode::PARTIAL_CONTENT, start, Some(end))
        }
        Wanted::Unsatisfiable => base(headers, StatusCode::RANGE_NOT_SATISFIABLE)
            .header(header::CONTENT_RANGE, format!("bytes */{len}"))
            .header(header::ACCEPT_RANGES, "bytes")
            .body(Vec::new())
            .unwrap_or_else(|_| fallback(StatusCode::RANGE_NOT_SATISFIABLE)),
    }
}

/// Answers `request` with the library's record of the project.
pub async fn answer(library: &Library, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    let (parts, _body) = request.into_parts();
    let located = match parse(parts.uri.path()) {
        Ok(wanted) => library
            .read(move |reader| Ok(locate(reader, &wanted)))
            .await
            .unwrap_or(Err(Refusal::Unavailable)),
        Err(why) => Err(why),
    };
    let headers = parts.headers.clone();
    tauri::async_runtime::spawn_blocking(move || serve(&parts.method, &parts.headers, located))
        .await
        .unwrap_or_else(|error| {
            tracing::error!(%error, "an audio answer stopped");
            refused(&headers, Refusal::Unavailable)
        })
}

/// The protocol handler: refuses every window but the main one, then answers
/// on the async runtime so the web view is never held up.
pub fn handle<R: Runtime>(
    context: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    if context.webview_label() != MAIN_WINDOW {
        responder.respond(refused(request.headers(), Refusal::Forbidden));
        return;
    }
    let app = context.app_handle().clone();
    tauri::async_runtime::spawn(async move {
        let response = answer(&app.state::<Library>(), request).await;
        responder.respond(response);
    });
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use ss_core::{ProjectId, SermonMetadata};
    use ss_pipeline::queue::recording::StoreSource;
    use ss_store::{Change, Durability, NewCut, NewProject, SourceFile, Store};
    use tauri::http::header::{CONTENT_RANGE, ORIGIN, RANGE};

    use super::*;

    /// 3 MiB and a bit of known bytes: byte `i` is `i % 251`.
    const LEN: usize = 3 * 1024 * 1024 + 123;

    fn bytes() -> Vec<u8> {
        (0..LEN).map(|i| (i % 251) as u8).collect()
    }

    fn headers(pairs: &[(header::HeaderName, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(name.clone(), HeaderValue::from_str(value).unwrap());
        }
        map
    }

    fn range(value: &str) -> HeaderMap {
        headers(&[(RANGE, value)])
    }

    fn add_project(store: &Store, folder: &Path, cut: Option<&str>) -> String {
        let id = ProjectId::generate().as_str().to_owned();
        let mut changes = vec![Change::AddProject {
            project: NewProject {
                id: id.clone(),
                folder: folder.to_string_lossy().into_owned(),
                source: SourceFile {
                    path: folder
                        .with_file_name("service.mp4")
                        .to_string_lossy()
                        .into_owned(),
                    size: 11,
                    mtime_ns: 1,
                    sha256: None,
                },
                duration_ms: Some(60_000),
                metadata: SermonMetadata {
                    title: "A synthetic service".into(),
                    service_date: "2026-11-29".into(),
                    ..SermonMetadata::default()
                },
            },
        }];
        if let Some(cut) = cut {
            changes.push(Change::SetProposals {
                project: id.clone(),
                proposals: ss_core::json::Value::Array(vec![]),
                first_cut: Some(NewCut {
                    id: cut.into(),
                    name: "Sermon".into(),
                    start_ms: 1_000,
                    end_ms: 50_000,
                }),
            });
        }
        store.apply(changes, Durability::Full).unwrap();
        id
    }

    /// A library with one project whose folder holds the working audio.
    struct Fixture {
        dir: tempfile::TempDir,
        store: Store,
        id: String,
        folder: PathBuf,
    }

    fn fixture(cut: Option<&str>) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("output").join("service_mp4");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(SERVICE_FILE), bytes()).unwrap();
        let store = Store::open(&dir.path().join("library.sqlite3")).unwrap();
        let id = add_project(&store, &folder, cut);
        Fixture {
            dir,
            store,
            id,
            folder,
        }
    }

    fn get(fixture: &Fixture, path: &str, headers: &HeaderMap) -> Response<Vec<u8>> {
        let reader = fixture.store.reader().unwrap();
        let located = parse(path).and_then(|wanted| locate(&reader, &wanted));
        serve(&Method::GET, headers, located)
    }

    fn content_range(response: &Response<Vec<u8>>) -> &str {
        response.headers()[CONTENT_RANGE].to_str().unwrap()
    }

    #[test]
    fn addresses_name_a_project_and_a_kind() {
        assert_eq!(
            parse("/job_abc/service"),
            Ok(MediaRequest {
                project: "job_abc".into(),
                kind: MediaKind::Service
            })
        );
        assert_eq!(
            parse("/job%20a%2Fb/sermon/cut_2"),
            Ok(MediaRequest {
                project: "job a/b".into(),
                kind: MediaKind::Sermon {
                    cut: "cut_2".into()
                }
            })
        );
        for bad in [
            "",
            "/",
            "job/service",
            "/job",
            "/job/service/",
            "/job/sermon",
            "/job/sermon/",
            "/job/sermon/..",
            "/job/sermon/%2E%2E",
            "/job/sermon/a%2Fb",
            "/job/sermon/a%5Cb",
            "/job/sermon/c:",
            "/job/waveform",
            "/job/../service",
            "/../../etc/passwd",
            "/%2E%2E%2F%2E%2E/service/x",
            "/job%00/service",
            "/job%zz/service",
            "/job%ff/service",
            "//service",
        ] {
            assert_eq!(parse(bad), Err(Refusal::BadAddress), "{bad}");
        }
    }

    #[test]
    fn a_range_is_served_exactly() {
        let f = fixture(None);
        let path = format!("/{}/service", f.id);
        let all = bytes();

        let response = get(&f, &path, &range("bytes=100-199"));
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.body(), &all[100..200]);
        assert_eq!(content_range(&response), format!("bytes 100-199/{LEN}"));
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "100");
        assert_eq!(response.headers()[header::CONTENT_TYPE], "audio/mpeg");
        assert_eq!(response.headers()[header::ACCEPT_RANGES], "bytes");

        // Open ended: one chunk at most; the element asks again.
        let response = get(&f, &path, &range("bytes=0-"));
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.body().len() as u64, MAX_CHUNK);
        assert_eq!(
            content_range(&response),
            format!("bytes 0-{}/{LEN}", MAX_CHUNK - 1)
        );

        // The last bytes, and an end past the file.
        let response = get(&f, &path, &range("bytes=-10"));
        assert_eq!(response.body(), &all[LEN - 10..]);
        assert_eq!(
            content_range(&response),
            format!("bytes {}-{}/{LEN}", LEN - 10, LEN - 1)
        );
        let response = get(
            &f,
            &path,
            &range(&format!("bytes={}-{}", LEN - 5, LEN + 500)),
        );
        assert_eq!(response.body(), &all[LEN - 5..]);

        // Reading the whole file in ranges gives the file.
        let mut joined = Vec::new();
        while joined.len() < LEN {
            let response = get(&f, &path, &range(&format!("bytes={}-", joined.len())));
            assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
            joined.extend_from_slice(response.body());
        }
        assert_eq!(joined, all);
    }

    #[test]
    fn odd_ranges_get_the_whole_file_or_416() {
        let f = fixture(None);
        let path = format!("/{}/service", f.id);
        for whole in [
            "",
            "bytes=0-1,5-6",
            "bytes=5-3",
            "bytes=x-",
            "items=0-1",
            "bytes=-",
            "bytes=1-x",
        ] {
            let h = if whole.is_empty() {
                HeaderMap::new()
            } else {
                range(whole)
            };
            let response = get(&f, &path, &h);
            assert_eq!(response.status(), StatusCode::OK, "{whole}");
            assert_eq!(response.body().len(), LEN, "{whole}");
        }
        for unsatisfiable in [format!("bytes={LEN}-"), "bytes=-0".to_owned()] {
            let response = get(&f, &path, &range(&unsatisfiable));
            assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
            assert_eq!(content_range(&response), format!("bytes */{LEN}"));
            assert!(response.body().is_empty());
        }
    }

    #[test]
    fn head_and_options_send_no_audio_and_writes_are_refused() {
        let f = fixture(None);
        let reader = f.store.reader().unwrap();
        let wanted = parse(&format!("/{}/service", f.id)).unwrap();
        let located = locate(&reader, &wanted);
        let response = serve(&Method::HEAD, &range("bytes=0-9"), located.clone());
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert!(response.body().is_empty());
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "10");
        let response = serve(&Method::OPTIONS, &HeaderMap::new(), located.clone());
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        for method in [Method::PUT, Method::POST, Method::DELETE, Method::PATCH] {
            let response = serve(&method, &HeaderMap::new(), located.clone());
            assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        }
        // Nothing was written.
        assert_eq!(std::fs::read(f.folder.join(SERVICE_FILE)).unwrap(), bytes());
    }

    #[test]
    fn only_the_apps_origin_may_read_it_through_web_audio() {
        let f = fixture(None);
        let path = format!("/{}/service", f.id);
        for origin in ["http://tauri.localhost", "tauri://localhost"] {
            let response = get(
                &f,
                &path,
                &headers(&[(RANGE, "bytes=0-1"), (ORIGIN, origin)]),
            );
            assert_eq!(
                response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
                origin
            );
        }
        for origin in ["http://evil.localhost", "null", "https://example.com"] {
            let response = get(
                &f,
                &path,
                &headers(&[(RANGE, "bytes=0-1"), (ORIGIN, origin)]),
            );
            assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
            assert!(
                !response
                    .headers()
                    .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN),
                "{origin}"
            );
        }
    }

    #[test]
    fn unknown_projects_cuts_and_files_are_refused_without_a_path() {
        let f = fixture(Some("cut_2"));
        let folder = f.folder.to_string_lossy().into_owned();
        let check = |path: &str, status: StatusCode| {
            let response = get(&f, path, &range("bytes=0-9"));
            assert_eq!(response.status(), status, "{path}");
            let body = String::from_utf8(response.body().clone()).unwrap();
            assert!(!body.contains(&folder), "{body}");
            assert!(!body.contains('/') && !body.contains('\\'), "{body}");
        };
        check("/job_nobody/service", StatusCode::NOT_FOUND);
        check(&format!("/{}/sermon/cut_1", f.id), StatusCode::NOT_FOUND);
        check(&format!("/{}/sermon/cut_9", f.id), StatusCode::NOT_FOUND);
        // The cut is known, but its audio is not made yet.
        check(&format!("/{}/sermon/cut_2", f.id), StatusCode::NOT_FOUND);
        check(&format!("/{}/sermon/..", f.id), StatusCode::BAD_REQUEST);
        check(&format!("/{}/../service", f.id), StatusCode::BAD_REQUEST);

        std::fs::create_dir_all(f.folder.join("cut_2")).unwrap();
        std::fs::write(f.folder.join("cut_2").join(SERMON_FILE), b"sermon").unwrap();
        let response = get(&f, &format!("/{}/sermon/cut_2", f.id), &range("bytes=0-"));
        assert_eq!(response.body(), b"sermon");
    }

    #[test]
    fn the_first_cut_lives_in_the_project_folder() {
        let f = fixture(Some("cut_1"));
        std::fs::write(f.folder.join(SERMON_FILE), b"first").unwrap();
        let response = get(&f, &format!("/{}/sermon/cut_1", f.id), &range("bytes=0-"));
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.body(), b"first");
    }

    #[test]
    fn a_work_folder_is_used_when_the_project_has_one() {
        let f = fixture(None);
        let work = f.dir.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join(SERVICE_FILE), b"work audio").unwrap();
        f.store
            .apply(
                vec![Change::SetWorkFolder {
                    project: f.id.clone(),
                    folder: work.to_string_lossy().into_owned(),
                }],
                Durability::Full,
            )
            .unwrap();
        let response = get(&f, &format!("/{}/service", f.id), &range("bytes=0-"));
        assert_eq!(response.body(), b"work audio");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_project_folder_is_refused() {
        let f = fixture(Some("cut_2"));
        let secret = f.dir.path().join("secret.mp3");
        std::fs::write(&secret, b"not this").unwrap();
        // The working audio is a link to a file elsewhere.
        std::fs::remove_file(f.folder.join(SERVICE_FILE)).unwrap();
        std::os::unix::fs::symlink(&secret, f.folder.join(SERVICE_FILE)).unwrap();
        let response = get(&f, &format!("/{}/service", f.id), &range("bytes=0-"));
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        // The cut's folder is a link to somewhere else.
        let elsewhere = f.dir.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join(SERMON_FILE), b"not this").unwrap();
        std::os::unix::fs::symlink(&elsewhere, f.folder.join("cut_2")).unwrap();
        let response = get(&f, &format!("/{}/sermon/cut_2", f.id), &range("bytes=0-"));
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn a_folder_is_not_a_file() {
        let f = fixture(None);
        std::fs::remove_file(f.folder.join(SERVICE_FILE)).unwrap();
        std::fs::create_dir_all(f.folder.join(SERVICE_FILE)).unwrap();
        let response = get(&f, &format!("/{}/service", f.id), &range("bytes=0-"));
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn a_located_path_outside_its_folder_is_refused() {
        let f = fixture(None);
        let located = Located {
            folder: f.folder.clone(),
            file: f.folder.join("..").join("..").join("library.sqlite3"),
        };
        let response = serve(&Method::GET, &HeaderMap::new(), Ok(located));
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn the_csp_lets_only_media_come_from_the_scheme() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        for which in ["csp", "devCsp"] {
            let csp = &config["app"]["security"][which];
            let sources = |directive: &str| csp[directive].as_str().unwrap().to_owned();
            assert_eq!(
                sources("media-src"),
                "'self' ss-media://localhost http://ss-media.localhost"
            );
            for directive in [
                "default-src",
                "connect-src",
                "img-src",
                "script-src",
                "worker-src",
            ] {
                assert!(!sources(directive).contains(SCHEME), "{which} {directive}");
            }
        }
    }

    #[test]
    fn answers_come_from_the_library() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::new(dir.path().join("library.sqlite3"));
        tauri::async_runtime::block_on(async {
            assert!(library.warm().await);
            let folder = dir.path().join("p");
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(SERVICE_FILE), bytes()).unwrap();
            let store = library.handle().open().unwrap();
            let id = add_project(store.store(), &folder, None);
            let request = Request::builder()
                .uri(format!("ss-media://localhost/{id}/service"))
                .header(RANGE, "bytes=10-19")
                .body(Vec::new())
                .unwrap();
            let response = answer(&library, request).await;
            assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
            assert_eq!(response.body(), &bytes()[10..20]);
            // Windows spells the address as http://ss-media.localhost/.
            let request = Request::builder()
                .uri(format!("http://ss-media.localhost/{id}/service"))
                .body(Vec::new())
                .unwrap();
            let response = answer(&library, request).await;
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.body().len(), LEN);
            let request = Request::builder()
                .uri("http://ss-media.localhost/..%2F..%2Fetc%2Fpasswd/service")
                .body(Vec::new())
                .unwrap();
            let response = answer(&library, request).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND);
            drop(store);
        });
        library.close();
    }
}
