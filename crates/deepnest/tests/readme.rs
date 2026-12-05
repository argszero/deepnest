//! The front page's claims about the release, checked against the version this binary was built
//! with.
//!
//! The README is the only place a person learns what to download and what that file is called, and
//! nothing in the repository read it: `v0.1.5` shipped, the assets on the releases page were
//! `Deepnest-0.1.5-…`, and both READMEs still said `v0.1.4` — a name that matches no asset on that
//! page, so a reader who typed or copied it got a 404 and no way to tell whether the project, the
//! link or their copy was wrong.
//!
//! A number written in prose is a number nothing keeps true, so this file is the thing that keeps
//! it: the version it compares against is `CARGO_PKG_VERSION`, the same value `--version` prints and
//! the packaging code stamps on the payload, and the README is read from the tree this test was
//! compiled in.
//!
//! Two halves, because the page states the release twice and each has its own way of going stale:
//! the sentence that says which version is published, and the three asset names in the download
//! table. Historical mentions — `v0.1.1`, `v0.1.3` — are deliberately left alone: they describe
//! builds the project no longer publishes, and they are not claims about the current release.

/// The version every asset on the releases page carries, as the packaging code spells it.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The three files a release attaches, by the platform token in their name.
///
/// `.github/workflows/{bundle,linux,windows}.yml` build these names out of the same version, so a
/// disagreement here is a broken download link rather than a wording preference.
const ASSETS: [&str; 3] = ["arm64-mac.dmg", "x64-windows.exe", "x64-linux.tar.gz"];

/// Every `Deepnest-<version>…` name in a README, as the version it carries.
///
/// The scan is on the literal prefix rather than on a word boundary, because that prefix is what
/// makes the name an asset name: `v0.1.3` in a sentence about an old build is not one, and it stays
/// out of this list without a rule written for it.
fn asset_versions(text: &str) -> Vec<String> {
    let prefix = "Deepnest-";
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(prefix) {
        let after = &rest[at + prefix.len()..];
        let version: String = after
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        found.push(version);
        rest = after;
    }
    found
}

/// One README, checked against the release it describes.
///
/// `published` is the phrase that sentence carries in this language, and `ships` the one the
/// download table opens with; they are passed in rather than guessed, because the two READMEs are
/// two translations of one page and a rule that only knew English would check half of it.
fn check_release(text: &str, label: &str, published: &str, ships: &str) {
    // 1. The sentence that says which version is out there.
    let line = text
        .lines()
        .find(|line| line.contains(published))
        .unwrap_or_else(|| panic!("{label}: no sentence says which version is published"));
    assert!(
        line.contains(&format!("`v{VERSION}`")),
        "{label}: the published version is not `v{VERSION}`, so a reader downloads a build this \
         binary is not: {line}"
    );

    // 2. The sentence the download table opens with, which states it a second time.
    let line = text
        .lines()
        .find(|line| line.contains(ships))
        .unwrap_or_else(|| panic!("{label}: no sentence opens the download table"));
    assert!(
        line.contains(&format!("`v{VERSION}`")),
        "{label}: the download table names a version other than `v{VERSION}`: {line}"
    );

    // 3. The asset names, which are what a broken link is made of. All three, each once, each
    //    carrying the version this build has — a count as well as a value, because a row deleted
    //    from the table is the same defect as a row renamed.
    let versions = asset_versions(text);
    assert_eq!(
        versions.len(),
        ASSETS.len(),
        "{label}: the table lists {} download(s), not {}: {versions:?}",
        versions.len(),
        ASSETS.len()
    );
    for version in &versions {
        assert_eq!(
            version, VERSION,
            "{label}: an asset name carries {version}, and this build is {VERSION}"
        );
    }
    for asset in ASSETS {
        let name = format!("Deepnest-{VERSION}-{asset}");
        assert_eq!(
            text.matches(&name).count(),
            1,
            "{label}: `{name}` is not on the page exactly once"
        );
    }
}

#[test]
fn both_readmes_name_the_release_this_binary_is() {
    check_release(
        include_str!("../../../README.md"),
        "README.md",
        "is published for",
        "ships one file per platform",
    );
    check_release(
        include_str!("../../../README.zh.md"),
        "README.zh.md",
        "已发布",
        "每个平台一个文件",
    );
}

/// The scan above is only worth its lines if it can read a name it should reject, and can leave
/// alone the historical versions the page is right to mention.
#[test]
fn the_scan_reads_asset_names_and_ignores_old_builds() {
    let text =
        "`v0.1.1` was attached late. Download `Deepnest-9.9.9-arm64-mac.dmg`, and note that \
                `v0.1.3` was ad-hoc signed.";
    assert_eq!(asset_versions(text), vec!["9.9.9".to_string()]);
}
