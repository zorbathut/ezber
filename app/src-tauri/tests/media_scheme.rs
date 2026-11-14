//! The media scheme handler against a real import: a URL naming a name's stored content maps to that file, everything else is refused, and every response carries the CORS header the page's sound fetches need.

use ezber_app::media_scheme::{MEDIA_BASE_URL, media_respond};
use ezber_core::media::MediaResolver;
use ezber_core::template::MediaBase;
use ezber_core::test_support::SessionScene;
use tauri::http::{Method, Request, Response, StatusCode, header};

fn resolver(scene: &SessionScene) -> MediaResolver {
    let mut session = scene.session();
    session.media_resolver().unwrap()
}

fn get(resolver: &MediaResolver, method: Method, url: &str) -> Response<Vec<u8>> {
    let base = MediaBase::new(MEDIA_BASE_URL).unwrap();
    let request = Request::builder()
        .method(method)
        .uri(url)
        .body(Vec::new())
        .unwrap();
    media_respond(resolver, &base, &request)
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
        format!("{MEDIA_BASE_URL}{house}/..%2Fezber.db"),
        format!("{MEDIA_BASE_URL}{house}/..%2F..%2Fezber.db"),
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
        format!("ezbermedia://other/{house}/house.jpg"),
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
fn only_get_is_answered() {
    let scene = scene_with_media();
    let resolver = resolver(&scene);
    let response = get(&resolver, Method::POST, &url(&resolver, "house.jpg"));
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(cors(&response), Some("*"));
}
