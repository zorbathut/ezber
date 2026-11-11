//! The media scheme handler against a real import: names map to the stored files, everything else is refused, and every response carries the CORS header the page's sound fetches need.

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
            format!("{MEDIA_BASE_URL}house.jpg"),
            &b"jpeg bytes"[..],
            "image/jpeg",
        ),
        (
            format!("{MEDIA_BASE_URL}ses%20%C3%BC.mp3"),
            &b"mp3 bytes"[..],
            "audio/mpeg",
        ),
        (
            format!("{MEDIA_BASE_URL}font.woff2"),
            &b"font bytes"[..],
            "font/woff2",
        ),
    ] {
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
    for url in [
        format!("{MEDIA_BASE_URL}nothing.png"),
        format!("{MEDIA_BASE_URL}..%2Fezber.db"),
        format!("{MEDIA_BASE_URL}..%2F..%2Fezber.db"),
        format!("{MEDIA_BASE_URL}%2E%2E"),
        format!("{MEDIA_BASE_URL}media/house.jpg"),
        format!("{MEDIA_BASE_URL}ses%20u%CC%88.mp3"),
        format!("{MEDIA_BASE_URL}house.jpg?x=1"),
        format!("{MEDIA_BASE_URL}house%2Ejpg"),
        "ezbermedia://other/house.jpg".to_string(),
        format!(
            "{MEDIA_BASE_URL}{}",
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
    let response = get(
        &resolver,
        Method::POST,
        &format!("{MEDIA_BASE_URL}house.jpg"),
    );
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(cors(&response), Some("*"));
}
