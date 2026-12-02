//! The `shuharimedia:` URI scheme: serves the latest import's media files by name to the card frame (images, fonts) and to the page (sounds, which it fetches and plays itself).
//!
//! A request is answered only for a URL the renderer could have produced under the media base for stored content, `<base><sha256>/<name>` (`MediaBase::media_from_url` refuses anything else, so a path like `..%2Fshuhari.db` never reaches the filesystem), whose name the latest import holds that very content for, and whose file is on disk (a device that took the import in by sync fetches the files after it); everything else is a 404. The content goes by its SHA-256 and the name only gives the media type, so a webview that keeps what it fetched under a URL never shows a name's old file after an import changed it: the new file has another URL. Every response allows any origin: the page (`tauri://localhost`, on Android and Windows `http://tauri.localhost`) fetches sounds, and nothing served is secret from the app's own pages.
//!
//! **The URL's form.** WebKit (Linux, macOS) serves the scheme as `shuharimedia://localhost/`. On Android's WebView and on WebView2 (Windows) wry serves it as `http://shuharimedia.localhost/` instead, and hands each request to the handler turned back into `shuharimedia://localhost/…` (on Windows, wry 0.57's `custom_protocol_workaround::revert_uri_work_around`, called from `webview2/mod.rs`): `media_request_url` reads that one form on every platform.

use shuhari_core::media::MediaResolver;
use shuhari_core::template::MediaBase;
use tauri::http::{Method, Request, Response, StatusCode, header};

pub const MEDIA_SCHEME: &str = "shuharimedia";

/// The form WebKit gives a custom scheme on Linux and macOS, which is also the form wry hands every request to the handler in.
pub const MEDIA_BASE_WEBKIT: &str = "shuharimedia://localhost/";

/// The form wry serves a custom scheme under on Android and Windows. The card frame's CSP allows only this origin (`MediaBase::csp_source`), and so must the page's (`tauri.android.conf.json`, `tauri.windows.conf.json`), as a `srcdoc` frame is under the page's CSP too.
pub const MEDIA_BASE_HTTP: &str = "http://shuharimedia.localhost/";

/// Where media references in rendered cards point.
pub const MEDIA_BASE_URL: &str = if cfg!(any(target_os = "android", target_os = "windows")) {
    MEDIA_BASE_HTTP
} else {
    MEDIA_BASE_WEBKIT
};

/// The URL a request names, in the form of `base`: wry hands the handler every request as `shuharimedia://localhost/<path>`, whatever the form the page used (on Android and Windows it turns `http://shuharimedia.localhost/<path>` back into this). None for a request of any other form.
pub fn media_request_url(uri: &str, base: &str) -> Option<String> {
    uri.strip_prefix(MEDIA_BASE_WEBKIT)
        .map(|path| format!("{base}{path}"))
}

/// The response to one request of the scheme. The file is read whole and each request gets a thread of its own (in `lib.rs`): card media are small and few per card, so neither streaming nor a pool has paid for itself yet.
pub fn media_respond(
    resolver: &MediaResolver,
    base: &MediaBase,
    request: &Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    if request.method() != Method::GET {
        return media_status(StatusCode::METHOD_NOT_ALLOWED);
    }
    let Some(url) = media_request_url(&request.uri().to_string(), base.as_str()) else {
        return media_status(StatusCode::NOT_FOUND);
    };
    let Ok(media) = base.media_from_url(&url) else {
        return media_status(StatusCode::NOT_FOUND);
    };
    let Some(path) = resolver.resolve_version(&media) else {
        return media_status(StatusCode::NOT_FOUND);
    };
    let name = media.name;
    match std::fs::read(&path) {
        Ok(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, media_content_type(&name))
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .body(bytes)
            .unwrap_or_else(|error| media_build_failed(&error)),
        // Expected on a device that took the import in by sync and has not fetched this file yet: the card shows without it until it arrives.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            media_status(StatusCode::NOT_FOUND)
        }
        Err(error) => {
            eprintln!(
                "shuhari: media {name:?} ({}) cannot be read: {error}",
                path.display()
            );
            media_status(StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}

fn media_status(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(Vec::new())
        .unwrap_or_else(|error| media_build_failed(&error))
}

/// Building a response from a valid status and static header names cannot fail; if it ever does, that is a bug, reported and answered with an empty 500.
fn media_build_failed(error: &tauri::http::Error) -> Response<Vec<u8>> {
    eprintln!("shuhari: bug: building a media response failed: {error}");
    let mut response = Response::new(Vec::new());
    *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
    response
}

/// The media type browsers need to use a file, by its name's extension; anything else is served as bytes, which an `<img>` still sniffs.
fn media_content_type(name: &str) -> &'static str {
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "tif" | "tiff" => "image/tiff",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}
