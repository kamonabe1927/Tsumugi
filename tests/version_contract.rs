//! verification-release-operations §3.1・§3.2・§4.2。版を上げたら正本を先に直す。
use std::{collections::BTreeMap, fs, path::Path};
use tsumugi::LanguageRevision;

const SPEC: &str = "docs/language-spec.md";
const API: &str = "docs/embedding-api.md";
const SOURCE: &str = "src/embedding.rs";
const CI: &str = ".github/workflows/ci.yml";
const DESIGN: &str = "docs/design.md";
const README: &str = "README.ja.md";
type Files = BTreeMap<&'static str, String>;

#[derive(Clone, Copy)]
enum Version {
    Revision,
    Variant,
    Package,
    Msrv,
}
use Version::*;

const COPIES: &[(&str, Version, &str)] = &[
    (API, Variant, "pub const CURRENT: Self = Self::{};"),
    (README, Revision, "(docs/language-spec.md)の`{}`"),
    (DESIGN, Revision, "(language-spec.md)（version {}）"),
    (README, Package, "Cargo package / REPLの`{}`"),
    (DESIGN, Package, "実装packageは{}である"),
    (SPEC, Package, "REPLの実装バージョン `{}`"),
    (
        "docs/verification-release-operations.md",
        Msrv,
        "MSRVは**Rust {}**とする。",
    ),
    (DESIGN, Msrv, "MSRV（Rust {}.0）"),
    (DESIGN, Msrv, "`rust-version = \"{}\"`"),
    (DESIGN, Msrv, "に対応するRust {}.0を"),
    ("CONTRIBUTING.ja.md", Msrv, "現状 Rust {}）"),
    ("CONTRIBUTING.md", Msrv, "currently Rust {})"),
    ("docs/roadmap.md", Msrv, "| AUD-045 | MSRV {}・"),
    (CI, Msrv, "    name: MSRV ({}.0)"),
    (CI, Msrv, "      - name: Install Rust {}.0"),
    (CI, Msrv, "          toolchain: {}.0"),
];

fn files() -> Files {
    let mut files = Files::new();
    for path in COPIES.iter().map(|row| row.0).chain([SOURCE]) {
        files.entry(path).or_insert_with(|| {
            fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path))
                .unwrap_or_else(|e| panic!("{path}: {e}"))
                .replace("\r\n", "\n")
        });
    }
    files
}

fn variants(text: &str) -> Option<Vec<&str>> {
    let body = text
        .split_once("pub enum LanguageRevision {")?
        .1
        .split_once('}')?
        .0;
    let names: Vec<_> = body
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("//"))
        .map(|line| line.trim_end_matches(','))
        .collect();
    (!names.is_empty()).then_some(names)
}

fn problems(files: &Files) -> Vec<String> {
    let mut errors = Vec::new();
    let revisions: Vec<_> = files[SPEC]
        .lines()
        .filter_map(|line| line.strip_prefix("バージョン: "))
        .collect();
    let revision = match revisions.as_slice() {
        [rev] if !rev.is_empty() => Some(*rev),
        _ => {
            errors.push(format!("{SPEC}: 「バージョン: 」の行がちょうど 1 行必要"));
            None
        }
    };
    if let Some(rev) = revision
        && rev != LanguageRevision::CURRENT.as_str()
    {
        errors.push(format!(
            "{SOURCE}: LanguageRevision::CURRENT.as_str() は {rev} のはず"
        ));
    }
    let expected = variants(&files[SOURCE]);
    if expected.is_none() || expected != variants(&files[API]) {
        errors.push(format!(
            "{API}: {SOURCE} と同じ LanguageRevision が必要: {expected:?}"
        ));
    }
    // 他の job に同じ toolchain があっても代用させない。
    let msrv_job: Vec<_> = files[CI]
        .lines()
        .skip_while(|line| *line != "  msrv:")
        .skip(1)
        .take_while(|line| line.is_empty() || line.starts_with("    "))
        .collect();
    for &(path, kind, template) in COPIES {
        let value = match kind {
            Revision | Variant if revision.is_none() => continue,
            Revision => revision.unwrap().to_owned(),
            Variant => format!("V{}", revision.unwrap().replace('.', "_")),
            Package => env!("CARGO_PKG_VERSION").to_owned(),
            Msrv => env!("CARGO_PKG_RUST_VERSION").to_owned(),
        };
        let sentence = template.replace("{}", &value);
        let found = if path == CI {
            msrv_job.contains(&sentence.as_str())
        } else {
            files[path].contains(&sentence)
        };
        if !found {
            errors.push(format!("{path}: {sentence}"));
        }
    }
    errors
}

// VDC-AT-01 言語 revision と variant 順、VDC-AT-02 package version、VDC-AT-03 MSRV。
// VDC-AT-05 はコメントだけの差分と既存テスト全体の通過で確認する。
#[test]
fn versions_match_sources() {
    let errors = problems(&files());
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

// VDC-AT-04
#[test]
fn each_stale_copy_reports_its_file_once() {
    let original = files();
    for &(path, kind, template) in COPIES {
        let (current, old) = match kind {
            Revision => (LanguageRevision::CURRENT.as_str().to_owned(), "0.14"),
            Variant => (
                format!("V{}", LanguageRevision::CURRENT.as_str().replace('.', "_")),
                "V0_11",
            ),
            Package => (env!("CARGO_PKG_VERSION").to_owned(), "0.0.1"),
            Msrv => (env!("CARGO_PKG_RUST_VERSION").to_owned(), "1.80"),
        };
        let sentence = template.replace("{}", &current);
        let mut changed = original.clone();
        changed.insert(
            path,
            original[path].replacen(&sentence, &template.replace("{}", old), 1),
        );
        assert_eq!(problems(&changed), [format!("{path}: {sentence}")]);
    }
}

// VDC-AT-04
#[test]
fn missing_variant_and_invalid_revision_count_are_detected() {
    let mut files = files();
    let first = variants(&files[API]).unwrap()[0];
    let api = files[API].replacen(&format!("    {first},"), "", 1);
    let original = files.insert(API, api).unwrap();
    assert!(matches!(problems(&files).as_slice(), [e] if e.starts_with(API)));
    files.insert(API, original);
    let spec = files[SPEC].clone();
    for invalid in [
        spec.replace("バージョン: ", ""),
        format!("{spec}\nバージョン: 0.14"),
    ] {
        files.insert(SPEC, invalid);
        assert!(matches!(problems(&files).as_slice(), [e] if e.starts_with(SPEC)));
    }
}
