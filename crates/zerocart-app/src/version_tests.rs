//! The version is written in three places: they are released together.

#[test]
fn the_store_manifest_and_the_changelog_have_the_version_of_the_crates() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    assert!(read("app-builder.json").contains(&format!("\"version\": \"{version}\"")), "app-builder.json is not at {version}");
    let changelog = read("CHANGELOG.md");
    let latest = changelog.lines().find(|l| l.starts_with("## ")).unwrap_or_default();
    assert_eq!(latest, format!("## {version}"), "the first entry of CHANGELOG.md");
}
