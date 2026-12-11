//! 単一 BuiltinSpec registry のクロスエンジン契約テスト（AUD-049）
//!
//! registry に載る全 public builtin について、VM の Compiler が呼び出しを compile
//! でき（未登録なら compile error になる）、tree の実行系が builtin として名前解決する
//! （`未定義の関数` にならない）ことを自動検査する。手書きの名前一覧が
//! compiler/tree/VM から消え、正本が registry 1 か所であることを固定する。
//!
//! 実行を伴う builtin（filesystem・exit・input など）で外部副作用を起こさないよう、
//! 各呼び出しは arity 検査で先に失敗する引数個数を渡す。arity を強制できない
//! 可変長の builtin（`print`・`path_join`）は `Execution` の区分で分ける。`Context` の
//! 可変長（`print`）は grant の無い `ExecutionContext::new()` で error を求め（`Ok` を通さない。
//! grant が無いので今は `capability` になる）、`PureCore` の可変長（`path_join`）は成功を許す。
//! 言語仕様の「組み込み関数」の表と registry の arity の一致も固定する（PRA-AT-02）。
//! PRA-AT-04（挙動を変えない）は、既存の `tests/integration.rs`・`tests/vm_parity.rs`・
//! `tests/differential.rs` が期待値を変えずに通ること（`cargo test`）で確かめる。

use tsumugi::builtin_registry::{self, Arity, BuiltinId, Execution};
use tsumugi::compiler::Compiler;
use tsumugi::error::ErrorKind;
use tsumugi::lexer::Lexer;
use tsumugi::parser::Parser;
use tsumugi::{Engine, ExecutionContext};

/// arity 検査で必ず失敗する引数個数を返す（副作用を起こさせないため）。
/// path_join のように強制できない場合は None。
fn rejecting_arg_count(arity: Arity) -> Option<usize> {
    match arity {
        Arity::Exact(n) => Some(n + 1),
        Arity::OneOf(a, b) => Some(a.max(b) + 1),
        Arity::Variadic { .. } => None,
    }
}

fn call_source(name: &str, arg_count: usize) -> String {
    let args = vec!["1"; arg_count].join(", ");
    format!("{}({})\n", name, args)
}

/// VM の Compiler が全 public builtin の呼び出しを compile できる。
#[test]
fn vm_compiler_accepts_every_public_builtin() {
    for spec in builtin_registry::PUBLIC_BUILTINS {
        // 正しい arity で呼ぶ（compile は arity に依存しないが、実装意図に沿わせる）。
        let arg_count = match spec.arity {
            Arity::Exact(n) => n,
            Arity::OneOf(a, _) => a,
            Arity::Variadic { min } => min,
        };
        let source = call_source(spec.name, arg_count);

        let tokens = Lexer::new(&source).tokenize();
        let program = Parser::new(tokens)
            .parse()
            .unwrap_or_else(|e| panic!("{} のパースに失敗: {:?}", spec.name, e));

        Compiler::new()
            .compile(&program)
            .unwrap_or_else(|e| panic!("{} の compile に失敗: {:?}", spec.name, e));
    }
}

/// tree の実行系が全 public builtin を builtin として名前解決する
/// （`未定義の関数` エラーにならない）。
///
/// PRA-AT-03: `print` を飛ばさずに通り、`Context` の可変長は `Ok` を通さず `Name` でない
/// error になる（`cargo test --test builtin_registry_contract`）。
#[test]
fn tree_engine_resolves_every_public_builtin() {
    for spec in builtin_registry::PUBLIC_BUILTINS {
        let Some(arg_count) = rejecting_arg_count(spec.arity) else {
            // 可変長の builtin（print・path_join）は arity で弾けないので、registry の
            // 実行分類で分ける。Context の可変長は grant の無い ExecutionContext::new() で
            // error になることを求める（Ok を通さない。grant が無いので今は capability になる）。PureCore の可変長は
            // 成功か Name でない error を許す（PureCore は副作用が無いという意味ではない）。
            let source = format!("{}(\"a\", \"b\")\n", spec.name);
            let engine = Engine::new();
            let script = engine
                .compile(&source)
                .unwrap_or_else(|e| panic!("{} のコンパイルに失敗: {:?}", spec.name, e));
            let mut ctx = ExecutionContext::new();
            let result = engine.execute(&script, &mut ctx);
            if spec.execution == Execution::Context {
                result.as_ref().expect_err(&format!(
                    "{} は grant の無い context で成功してはならない",
                    spec.name
                ));
            }
            // 成功 or 何らかのエラーでもよい（Context は上で error を確認済み）が、undefined ではないこと。
            if let Err(err) = result {
                assert_ne!(
                    err.kind(),
                    Some(ErrorKind::Name),
                    "{} が builtin として解決されず name エラー: {}",
                    spec.name,
                    err
                );
            }
            continue;
        };

        let source = call_source(spec.name, arg_count);
        let engine = Engine::new();
        let script = engine
            .compile(&source)
            .unwrap_or_else(|e| panic!("{} のコンパイルに失敗: {:?}", spec.name, e));
        let mut ctx = ExecutionContext::new();
        let result = engine.execute(&script, &mut ctx);

        // arity 過多で必ずエラーになる。ただし「未定義の関数」ではなく、
        // builtin として認識された上での引数エラーであること。
        let err = result.expect_err(&format!(
            "{} が arity 過多でもエラーにならなかった",
            spec.name
        ));
        assert_ne!(
            err.kind(),
            Some(ErrorKind::Name),
            "{} が builtin として解決されず name エラー: {}",
            spec.name,
            err
        );
        assert!(
            !err.to_string().contains("未定義の変数または関数"),
            "{} が未定義として扱われた: {}",
            spec.name,
            err
        );
    }
}

/// 内部命令 `__pop_update` は source から到達できない（両engineで undefined）。
#[test]
fn pop_update_is_unreachable_from_source() {
    let source = "__pop_update([1, 2])\n";
    let engine = Engine::new();
    let script = engine.compile(source).expect("パースは通る");
    let mut ctx = ExecutionContext::new();
    let err = engine
        .execute(&script, &mut ctx)
        .expect_err("__pop_update は undefined のはず");
    assert!(
        err.to_string().contains("未定義の変数または関数"),
        "tree: __pop_update が呼べてしまった: {}",
        err
    );
}

/// 生成 docs（`docs/generated/builtins.md`）が registry の描画結果と byte 一致する
/// こと（CAP-AT-20 の「generated docs 完全一致」）。
///
/// registry を変更して生成物を更新し忘れると失敗する。修正手順は
/// `cargo run --bin gen_builtins_doc` で再生成してコミットする。
#[test]
fn generated_docs_match_registry() {
    let expected = builtin_registry::render_reference();
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/generated/builtins.md");
    let actual = std::fs::read_to_string(path).expect(
        "docs/generated/builtins.md が存在しない。`cargo run --bin gen_builtins_doc` で生成する",
    );
    // 改行コードは checkout 設定（Windows の autocrlf 等）で変わり得るため、内容比較の
    // 前に CRLF を LF へ正規化する。生成物自体は .gitattributes で LF 固定にしている。
    assert_eq!(
        actual.replace("\r\n", "\n"),
        expected.replace("\r\n", "\n"),
        "生成 docs が registry とドリフトしている。`cargo run --bin gen_builtins_doc` で再生成すること"
    );
}

/// registry に公開名の重複がないこと（重複は build/test error とする契約、AUD-049 §13.5）。
#[test]
fn public_names_have_no_duplicates() {
    use std::collections::HashSet;
    let mut seen = HashSet::new();
    for spec in builtin_registry::PUBLIC_BUILTINS {
        assert!(
            seen.insert(spec.name),
            "公開名が重複している: {}",
            spec.name
        );
    }
}

/// registry に BuiltinId の重複がないこと（entry と ID が 1 対 1、AUD-049 §13.5）。
#[test]
fn builtin_ids_have_no_duplicates() {
    use std::collections::HashSet;
    let mut seen = HashSet::new();
    for spec in builtin_registry::PUBLIC_BUILTINS {
        assert!(
            seen.insert(spec.id),
            "BuiltinId が重複している: {:?}",
            spec.id
        );
    }
}

/// 生成 docs に registry の全 public 名と arity 記述が現れること（metadata 一致の
/// 冗長確認。`generated_docs_match_registry` の byte 一致を補強する）。
#[test]
fn generated_docs_contain_every_builtin() {
    let doc = builtin_registry::render_reference();
    for spec in builtin_registry::PUBLIC_BUILTINS {
        let row = format!(
            "| `{}` | {} | {} |",
            spec.name,
            spec.arity.describe(),
            spec.execution.label()
        );
        assert!(doc.contains(&row), "生成 docs に行が無い: {row}");
    }
}

/// 言語仕様「## 組み込み関数」の表の行 `` | `name(引数)` | 説明 | `` を読み、
/// (名前, 引数の書き方, 説明) の一覧にする。
fn language_spec_builtin_rows() -> Vec<(String, String, String)> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/language-spec.md");
    let text = std::fs::read_to_string(path)
        .expect("docs/language-spec.md を読めない")
        .replace("\r\n", "\n");
    let mut in_section = false;
    let mut rows = Vec::new();
    for line in text.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            in_section = title.trim() == "組み込み関数";
            continue;
        }
        if !in_section {
            continue;
        }
        let Some(rest) = line.strip_prefix("| `") else {
            continue;
        };
        let (call, desc) = rest
            .split_once("` | ")
            .unwrap_or_else(|| panic!("表の行を読めない: {line}"));
        let (name, args) = call
            .split_once('(')
            .unwrap_or_else(|| panic!("`name(引数)` の形でない行: {line}"));
        let args = args
            .strip_suffix(')')
            .unwrap_or_else(|| panic!("`name(引数)` の形でない行: {line}"));
        rows.push((name.to_string(), args.to_string(), desc.to_string()));
    }
    rows
}

/// 表の引数の書き方から arity を読む。当てはまらない書き方は行を示して失敗する。
fn arity_from_spec_row(name: &str, args: &str, desc: &str) -> Arity {
    let parts: Vec<&str> = args
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return Arity::Exact(0);
    }
    let variadic = parts.iter().any(|p| p.ends_with("..."));
    let optional = parts.iter().filter(|p| p.ends_with('?')).count();
    if variadic {
        assert_eq!(optional, 0, "`...` と `?` の混在は読めない: {name}({args})");
        let min = if desc.contains("引数0個") {
            0
        } else {
            parts.iter().filter(|p| !p.contains("...")).count()
        };
        return Arity::Variadic { min };
    }
    match optional {
        0 => Arity::Exact(parts.len()),
        1 => Arity::OneOf(parts.len() - 1, parts.len()),
        _ => panic!("省略できる引数が 2 つ以上の行は読めない: {name}({args})"),
    }
}

/// 言語仕様の表と registry が、名前の集合・全 entry の arity で一致する（PRA-AT-02、CAP-AT-20）。
#[test]
fn language_spec_table_matches_registry_arity() {
    use std::collections::BTreeSet;
    let rows = language_spec_builtin_rows();
    let table_names: BTreeSet<&str> = rows.iter().map(|(n, _, _)| n.as_str()).collect();
    assert_eq!(
        table_names.len(),
        rows.len(),
        "言語仕様の表に名前の重複がある"
    );
    let registry_names: BTreeSet<&str> = builtin_registry::PUBLIC_BUILTINS
        .iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(
        table_names, registry_names,
        "言語仕様の表と registry で名前の集合が違う"
    );
    for (name, args, desc) in &rows {
        let expected = arity_from_spec_row(name, args, desc);
        let spec = builtin_registry::PUBLIC_BUILTINS
            .iter()
            .find(|s| s.name == name)
            .expect("名前の集合は一致済み");
        assert_eq!(
            spec.arity, expected,
            "{name}({args}) の arity が言語仕様の表と registry で食い違う"
        );
    }
}

/// `print` は可変長（`Variadic { min: 0 }`）で、生成リファレンスの行が `>=0`（PRA-AT-01）。
#[test]
fn print_arity_is_variadic_from_zero() {
    let spec = builtin_registry::PUBLIC_BUILTINS
        .iter()
        .find(|s| s.id == BuiltinId::Print)
        .expect("print が registry に無い");
    assert_eq!(spec.arity, Arity::Variadic { min: 0 });
    assert!(
        builtin_registry::render_reference().contains("| `print` | >=0 | context |"),
        "生成リファレンスの print の行が >=0 でない"
    );
}
