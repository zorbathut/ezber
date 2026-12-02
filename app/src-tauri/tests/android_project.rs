//! The checked-in Android project (`gen/android`) is edited by hand and partly rewritten by the Tauri CLI at each build, so what it must keep is checked here: no backup and no device transfer of the app's data (a copy would write as this device, with its sync credentials and the account's key), and one application id everywhere it is written.

use std::path::{Path, PathBuf};

fn android(path: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("gen/android")
        .join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[test]
fn the_manifest_refuses_backup_and_device_transfer() {
    let manifest = android("app/src/main/AndroidManifest.xml");
    assert!(
        manifest.contains(r#"android:allowBackup="false""#),
        "{manifest}"
    );
    assert!(
        manifest.contains(r#"android:dataExtractionRules="@xml/data_extraction_rules""#),
        "{manifest}"
    );
    let rules = android("app/src/main/res/xml/data_extraction_rules.xml");
    for section in ["cloud-backup", "device-transfer"] {
        let body = rules
            .split_once(&format!("<{section}>"))
            .and_then(|(_, rest)| rest.split_once(&format!("</{section}>")))
            .unwrap_or_else(|| panic!("no <{section}>: {rules}"))
            .0;
        for domain in [
            "root",
            "file",
            "database",
            "sharedpref",
            "external",
            "device_root",
            "device_file",
            "device_database",
            "device_sharedpref",
        ] {
            assert!(
                body.contains(&format!(r#"<exclude domain="{domain}" path="." />"#)),
                "{section} keeps {domain}"
            );
        }
        assert!(!body.contains("<include"), "{section} includes something");
    }
}

#[test]
fn the_application_id_is_tauri_s_everywhere() {
    let conf: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tauri.android.conf.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let id = conf["identifier"].as_str().unwrap();
    let gradle = android("app/build.gradle.kts");
    assert!(
        gradle.contains(&format!(r#"namespace = "{id}""#)),
        "{gradle}"
    );
    assert!(
        gradle.contains(&format!(r#"applicationId = "{id}""#)),
        "{gradle}"
    );
    let suffix = conf["bundle"]["android"]["debugApplicationIdSuffix"]
        .as_str()
        .unwrap();
    assert!(
        suffix.len() > 1 && suffix.starts_with('.'),
        "a debug build is an app of its own: {suffix:?}"
    );
    assert!(
        gradle.contains(&format!(r#"applicationIdSuffix = "{suffix}""#)),
        "{gradle}"
    );
    let package_dir: PathBuf = id.split('.').collect();
    let activity = android(
        &Path::new("app/src/main/java")
            .join(&package_dir)
            .join("MainActivity.kt")
            .to_string_lossy(),
    );
    assert!(
        activity.starts_with(&format!("package {id}\n")),
        "{activity}"
    );
}

/// The debug build is named apart from the release app on the phone, in its own source set.
#[test]
fn the_debug_build_is_labelled_as_such() {
    let main = android("app/src/main/res/values/strings.xml");
    let debug = android("app/src/debug/res/values/strings.xml");
    for name in ["app_name", "main_activity_title"] {
        let value = |strings: &str| {
            let open = format!(r#"<string name="{name}">"#);
            let rest = strings
                .split_once(&open)
                .unwrap_or_else(|| panic!("no {name}: {strings}"))
                .1;
            rest.split_once("</string>")
                .unwrap()
                .0
                .trim_matches('"')
                .to_string()
        };
        let (release, labelled) = (value(&main), value(&debug));
        assert!(!release.is_empty());
        assert_ne!(labelled, release, "{name}");
        assert!(
            labelled.contains(&release) && labelled.contains("debug"),
            "{name}: {labelled}"
        );
    }
}
