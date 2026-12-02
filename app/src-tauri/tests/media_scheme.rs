//! The media scheme handler against a real import: a URL naming a name's stored content maps to that file, everything else is refused, and every response carries the CORS header the page's sound fetches need.

use shuhari_app::media_scheme::{
    MEDIA_BASE_HTTP, MEDIA_BASE_URL, MEDIA_BASE_WEBKIT, media_request_url, media_respond,
};
use shuhari_core::media::MediaResolver;
use shuhari_core::template::MediaBase;
use shuhari_core::test_support::SessionScene;
use tauri::http::{Method, Request, Response, StatusCode, header};

fn resolver(scene: &SessionScene) -> MediaResolver {
    let mut session = scene.session();
    session.media_resolver().unwrap()
}

/// The response to a request for `url`, a URL in the page's form, handed over as wry hands it to the handler.
fn get(resolver: &MediaResolver, method: Method, url: &str) -> Response<Vec<u8>> {
    let base = MediaBase::new(MEDIA_BASE_URL).unwrap();
    let request = Request::builder()
        .method(method)
        .uri(handed_over(url))
        .body(Vec::new())
        .unwrap();
    media_respond(resolver, &base, &request)
}

/// `url` as wry hands it to the handler: on Android and Windows it turns the page's `http://shuharimedia.localhost/` back into the scheme's form.
fn handed_over(url: &str) -> String {
    url.replacen(MEDIA_BASE_URL, MEDIA_BASE_WEBKIT, 1)
}

/// The URL rendering gives `name` with `resolver`'s content.
fn url(resolver: &MediaResolver, name: &str) -> String {
    MediaBase::new(MEDIA_BASE_URL)
        .unwrap()
        .with_versions(resolver.versions())
        .url(name)
}

/// The content `resolver` holds for `name`, as the URL names it.
fn sha(resolver: &MediaResolver, name: &str) -> String {
    resolver.versions().get(name).unwrap().to_string()
}

fn cors(response: &Response<Vec<u8>>) -> Option<&str> {
    response
        .headers()
        .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        .and_then(|value| value.to_str().ok())
}

fn scene_with_media() -> SessionScene {
    let scene = SessionScene::new();
    scene.scene.media_put("house.jpg", b"jpeg bytes");
    scene.scene.media_put("ses ü.mp3", b"mp3 bytes");
    scene.scene.media_put("font.woff2", b"font bytes");
    scene
}

#[test]
fn a_stored_name_is_served_with_its_type_and_the_cors_header() {
    let scene = scene_with_media();
    let resolver = resolver(&scene);
    for (url, bytes, content_type) in [
        (
            url(&resolver, "house.jpg"),
            &b"jpeg bytes"[..],
            "image/jpeg",
        ),
        (url(&resolver, "ses ü.mp3"), &b"mp3 bytes"[..], "audio/mpeg"),
        (
            url(&resolver, "font.woff2"),
            &b"font bytes"[..],
            "font/woff2",
        ),
    ] {
        assert!(
            url.starts_with(MEDIA_BASE_URL) && url.contains('/'),
            "{url}"
        );
        let response = get(&resolver, Method::GET, &url);
        assert_eq!(response.status(), StatusCode::OK, "{url}");
        assert_eq!(response.body().as_slice(), bytes, "{url}");
        assert_eq!(
            response.headers().get(header::CONTENT_TYPE).unwrap(),
            content_type,
            "{url}"
        );
        assert_eq!(cors(&response), Some("*"), "{url}");
        assert_eq!(
            response
                .headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .unwrap(),
            "nosniff"
        );
    }
}

#[test]
fn unknown_names_and_urls_the_renderer_never_makes_are_not_found() {
    let scene = scene_with_media();
    let resolver = resolver(&scene);
    let data = scene.scene.data.to_str().unwrap().to_string();
    let house = sha(&resolver, "house.jpg");
    let font = sha(&resolver, "font.woff2");
    let unknown = "0".repeat(64);
    for url in [
        // The name alone, as for a name without stored content, is never served.
        format!("{MEDIA_BASE_URL}house.jpg"),
        format!("{MEDIA_BASE_URL}nothing.png"),
        // A content the import does not hold, or holds for another name.
        format!("{MEDIA_BASE_URL}{unknown}/house.jpg"),
        format!("{MEDIA_BASE_URL}{font}/house.jpg"),
        format!("{MEDIA_BASE_URL}{house}/font.woff2"),
        format!("{MEDIA_BASE_URL}{house}/nothing.png"),
        // Paths out of the media folder, and forms the renderer never writes.
        format!("{MEDIA_BASE_URL}{house}/..%2Fshuhari.db"),
        format!("{MEDIA_BASE_URL}{house}/..%2F..%2Fshuhari.db"),
        format!("{MEDIA_BASE_URL}{house}/../house.jpg"),
        format!("{MEDIA_BASE_URL}{house}/%2E%2E"),
        format!("{MEDIA_BASE_URL}..%2F{house}/house.jpg"),
        format!("{MEDIA_BASE_URL}{house}/media/house.jpg"),
        format!("{MEDIA_BASE_URL}{house}/house%2Ejpg"),
        format!("{MEDIA_BASE_URL}{house}/house.jpg?x=1"),
        format!("{MEDIA_BASE_URL}{}/house.jpg", house.to_ascii_uppercase()),
        format!("{MEDIA_BASE_URL}{}/house.jpg", &house[1..]),
        format!("{MEDIA_BASE_URL}{house}"),
        format!("{MEDIA_BASE_URL}{house}/"),
        format!(
            "{MEDIA_BASE_URL}{}/ses%20u%CC%88.mp3",
            sha(&resolver, "ses ü.mp3")
        ),
        format!("shuharimedia://other/{house}/house.jpg"),
        format!(
            "{MEDIA_BASE_URL}{house}/{}",
            data.replace('/', "%2F").replace(' ', "%20")
        ),
    ] {
        let response = get(&resolver, Method::GET, &url);
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{url}");
        assert!(
            response.body().is_empty() || !response.body().starts_with(b"jpeg"),
            "{url}"
        );
        assert_eq!(cors(&response), Some("*"), "{url}");
    }
}

#[test]
fn a_stored_name_whose_file_has_not_arrived_is_not_found() {
    // A device that took the import in by sync holds the media names before it has fetched their files.
    let scene = scene_with_media();
    let resolver = resolver(&scene);
    let url = url(&resolver, "house.jpg");
    let base = MediaBase::new(MEDIA_BASE_URL).unwrap();
    let path = resolver
        .resolve_version(&base.media_from_url(&url).unwrap())
        .unwrap();
    std::fs::remove_file(&path).unwrap();
    let response = get(&resolver, Method::GET, &url);
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(cors(&response), Some("*"));
}

#[test]
fn only_get_is_answered() {
    let scene = scene_with_media();
    let resolver = resolver(&scene);
    let response = get(&resolver, Method::POST, &url(&resolver, "house.jpg"));
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(cors(&response), Some("*"));
}

#[test]
fn a_request_is_read_in_the_form_of_either_base_as_wry_hands_it_over() {
    for base in [MEDIA_BASE_WEBKIT, MEDIA_BASE_HTTP] {
        assert_eq!(
            media_request_url("shuharimedia://localhost/0a1b/house.jpg", base).as_deref(),
            Some(format!("{base}0a1b/house.jpg").as_str()),
            "{base}"
        );
        // No other form reaches the handler; one that did would name nothing.
        for other in [
            "http://shuharimedia.localhost/0a1b/house.jpg",
            "shuharimedia://other/0a1b/house.jpg",
            "shuharimedia:house.jpg",
        ] {
            assert_eq!(media_request_url(other, base), None, "{base} {other}");
        }
    }
}

#[test]
fn under_the_http_base_a_request_as_wry_hands_it_over_is_served() {
    let scene = scene_with_media();
    let resolver = resolver(&scene);
    let base = MediaBase::new(MEDIA_BASE_HTTP).unwrap();
    let page_url = base.with_versions(resolver.versions()).url("house.jpg");
    assert!(page_url.starts_with(MEDIA_BASE_HTTP), "{page_url}");
    let handed_over = page_url.replacen(MEDIA_BASE_HTTP, MEDIA_BASE_WEBKIT, 1);
    let respond = |uri: &str| {
        let request = Request::builder().uri(uri).body(Vec::new()).unwrap();
        media_respond(&resolver, &base, &request)
    };
    let response = respond(&handed_over);
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.body().as_slice(), b"jpeg bytes");
    assert_eq!(respond(&page_url).status(), StatusCode::NOT_FOUND);
}

fn config(name: &str) -> serde_json::Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
}

/// The card frame is a `srcdoc` frame, under the page's CSP as well as its own: the page's must allow images and fonts from wherever the frame's does, and the page's sound fetches from there too.
#[test]
fn each_page_csp_allows_the_media_its_platform_s_card_frame_loads() {
    let desktop = config("tauri.conf.json");
    let android = config("tauri.android.conf.json");
    let windows = config("tauri.windows.conf.json");
    for (csp, base) in [
        (&desktop["app"]["security"]["csp"], MEDIA_BASE_WEBKIT),
        (&desktop["app"]["security"]["devCsp"], MEDIA_BASE_WEBKIT),
        (&android["app"]["security"]["csp"], MEDIA_BASE_HTTP),
        (&android["app"]["security"]["devCsp"], MEDIA_BASE_HTTP),
        (&windows["app"]["security"]["csp"], MEDIA_BASE_HTTP),
        (&windows["app"]["security"]["devCsp"], MEDIA_BASE_HTTP),
    ] {
        let csp = csp.as_str().unwrap();
        let source = MediaBase::new(base).unwrap().csp_source();
        let sources = |directive: &str| -> Vec<&str> {
            csp.split(';')
                .map(str::trim)
                .find_map(|part| part.strip_prefix(directive))
                .unwrap_or_else(|| panic!("{directive} missing from {csp}"))
                .split_whitespace()
                .collect()
        };
        for directive in ["img-src", "font-src", "connect-src"] {
            let sources = sources(directive);
            assert!(
                sources.contains(&source.as_str()),
                "{directive} lacks {source} in {csp}"
            );
            assert!(
                !sources.contains(&"http:"),
                "{directive} allows all of http: in {csp}"
            );
        }
        // Where the page cannot use the `ipc:` scheme (Android, Windows), Tauri's IPC goes to this origin instead.
        assert!(
            sources("connect-src").contains(&"http://ipc.localhost"),
            "connect-src lacks the IPC origin in {csp}"
        );
    }
}

/// Android's and Windows' CSPs (release and development) are the desktop's with the media origin their webview serves the scheme under, and differ in nothing else, so that a change to one reaches all three.
#[test]
fn each_platform_s_csp_is_the_desktop_s_with_its_media_origin() {
    let desktop = config("tauri.conf.json");
    let webkit = MediaBase::new(MEDIA_BASE_WEBKIT).unwrap().csp_source();
    let http = MediaBase::new(MEDIA_BASE_HTTP).unwrap().csp_source();
    for name in ["tauri.android.conf.json", "tauri.windows.conf.json"] {
        let platform = config(name);
        for key in ["csp", "devCsp"] {
            let csp = |config: &serde_json::Value| {
                config["app"]["security"][key].as_str().unwrap().to_string()
            };
            assert_eq!(
                csp(&platform),
                csp(&desktop).replace(&webkit, &http),
                "{name} {key}"
            );
        }
    }
}
