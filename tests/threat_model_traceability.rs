//! threat-model の受入試験（TM-AT）とテストの対応表。
//!
//! [`docs/threat-model.md`] 第 11 節「Phase別受入試験」の TM-AT ごとに、それを確かめている
//! 既存のテストを並べる。多くのテストは capability-model の CAP-AT や embedding-api の EMB-AT など
//! 別の受入 ID で書かれているため、TM-AT からはテストを辿れなかった。この表がその橋渡しになる。
//!
//! この表は状態の正本ではない。どの TM-AT が満たされたかは各 spec の逸脱一覧とロードマップが持つ。
//! ここに書くのは「どのテストがその TM-AT の観点を確かめているか」と、テストが無い・一部しか
//! 無い観点のメモだけである。
//!
//! 次の 2 つを機械的に確かめ、表が腐らないようにする。
//!
//! 1. 第 11 節に出てくる TM-AT の ID と、この表の ID が過不足なく一致する
//! 2. 表に書いたテスト関数が、書いたファイルに実在する
//!
//! 第 11 節に TM-AT を足したら、ここにも 1 行足す（テストが無ければ `Gap` で理由を書く）。

use std::path::Path;

/// TM-AT ごとの対応の程度。
enum Coverage {
    /// 受入試験の観点をひととおり確かめるテストがある。
    Covered,
    /// 一部の観点だけテストがある。足りない観点を書く。
    Partial(&'static str),
    /// 確かめるテストが無い。理由（未実装の Phase、文書だけの項目など）を書く。
    Gap(&'static str),
}

/// `(TM-AT の ID, 対応の程度, 確かめているテスト "ファイル::関数名")`。
type Row = (&'static str, Coverage, &'static [&'static str]);

const TABLE: &[Row] = &[
    // ---- Phase 0 ----
    (
        "TM-AT-07",
        Coverage::Covered,
        &[
            "tests/depth_boundary.rs::dbt_at_01_expression_nesting_boundary_tree_and_vm",
            "tests/depth_boundary.rs::dbt_at_01_block_nesting_boundary_tree_and_vm",
            "tests/depth_boundary.rs::dbt_at_02_import_depth_boundary_tree_and_vm",
            "tests/integration.rs::user_call_depth_boundary_is_identical_across_engines",
            "tests/integration.rs::user_call_depth_limit_applies_to_all_call_forms",
            "tests/value_nesting_depth_limit.rs::vnd_at_01_boundary_and_catch_in_both_engines",
            "tests/value_nesting_depth_limit.rs::vnd_at_01_literal_checks_each_element_in_both_engines",
            "tests/value_nesting_depth_limit.rs::vnd_at_02_repro_does_not_abort",
        ],
    ),
    (
        "TM-AT-12",
        Coverage::Partial(
            "host 部分（Phase 0）は tm_at_12_host_part_is_stated_as_host_responsibility が文書の記述を確かめる。engine 部分（Phase 1）を原文の要素ごとに突き合わせたかは本表の範囲外",
        ),
        &[
            "tests/threat_model_traceability.rs::tm_at_12_host_part_is_stated_as_host_responsibility",
            "src/embedding.rs::compile_produces_source_hash_over_raw_bytes",
            "src/embedding.rs::source_hash_changes_with_one_byte_diff",
            "src/embedding.rs::import_graph_is_populated_and_hash_deterministic",
            "src/embedding.rs::golden_hashes_are_stable",
        ],
    ),
    // ---- Phase 1 ----
    (
        "TM-AT-15",
        Coverage::Covered,
        &[
            "src/embedding.rs::e6_run_panic_maps_to_internal_failure_and_poisons",
            "src/embedding.rs::e6_catch_host_unwind_captures_panic_as_fault_id",
            "src/embedding.rs::c7_exit_boundary_codes_are_exited",
            "src/embedding.rs::c7_exit_granted_maps_to_exited",
            "src/embedding.rs::c7_exit_out_of_range_is_runtime_error",
        ],
    ),
    (
        "TM-AT-17",
        Coverage::Partial(
            "security 関連の golden を tree / VM で比べるテストは個別にあるが、「security 関連」の一覧を決めて全部を比べる仕組みは無い",
        ),
        &[
            "tests/integration.rs::import_outside_sandbox_is_blocked_in_both_engines",
            "tests/canonical_error_inventory.rs::tree_and_vm_produce_identical_canonical_errors",
            "tests/differential.rs::cap_at_17_source_count_charge_parity",
        ],
    ),
    (
        "TM-AT-20",
        Coverage::Partial(
            "context 部分（前回の args が次へ現れず、global へ明示保存した値だけが残る）は確かめている。capability 部分（前回の実行の capability・env・input が次の実行へ現れないこと）を確かめるテストは無い",
        ),
        &[
            "tests/engine_api.rs::context_reuse_preserves_bindings_without_leaking_between_contexts",
            "tests/engine_api.rs::args_is_empty_without_injection",
            "tests/engine_api.rs::args_returns_injected_snapshot",
            "src/embedding.rs::c3_env_snapshot_is_fixed_and_isolated_from_process_env",
            "src/embedding.rs::e11_reset_budget_isolates_fuel_between_runs",
        ],
    ),
    (
        "TM-AT-23",
        Coverage::Partial(
            "error 部分（public error の Debug / Display に fake secret が無い）は確かめている。denial 部分のうち、Denied の存在 path / 不存在 path の表現に host path が無いことを確かめるテストは無い（存在 path と不存在 path が同じ message になることだけ）",
        ),
        &[
            "src/embedding.rs::debug_output_does_not_leak_injected_secret",
            "src/embedding.rs::compile_diagnostic_debug_is_secret_free",
            "src/embedding.rs::e6_internal_fault_message_is_secret_free",
            "src/embedding.rs::e11_execution_request_debug_is_secret_free",
            "src/capability.rs::debug_is_secret_free",
            "src/vm.rs::existence_oracle_denied_and_missing_are_indistinguishable",
        ],
    ),
    (
        "TM-AT-24",
        Coverage::Covered,
        &[
            "src/embedding.rs::cap_at_16_import_with_resolver_resolves_at_link",
            "src/embedding.rs::emb_at_05_run_does_not_call_resolver",
            "src/embedding.rs::ilg_at_02a_run_uses_in_memory_module_without_resolver_calls",
            "src/embedding.rs::rig_at_04_run_for_repl_reads_only_the_link_graph",
            "tests/integration.rs::rig_at_01_repl_import_without_grant_is_denied_in_both_engines",
            "tests/scheduler_api.rs::hil_at_02_resolver_called_only_in_link_phase",
        ],
    ),
    // ---- Phase 2 ----
    (
        "TM-AT-01",
        Coverage::Partial(
            "env / clock / stdin / stdout / exit / host function / import の拒否は確かめている。empty capability での filesystem の拒否と、対象の OS / callback の呼び出しが 0 回であることを数えるテストは、host function（callback 0 回）と import（resolver 0 回）にしか無い",
        ),
        &[
            "src/capability.rs::empty_denies_all_authorities",
            "src/embedding.rs::c3_env_ungranted_is_runtime_error",
            "src/embedding.rs::c3_env_ungranted_is_catchable",
            "src/embedding.rs::c3_now_ungranted_is_runtime_error",
            "src/embedding.rs::c4_input_ungranted_is_runtime_error",
            "src/embedding.rs::c4_print_ungranted_is_runtime_error",
            "src/embedding.rs::c7_exit_ungranted_is_runtime_error",
            "src/eval.rs::registered_but_ungranted_is_capability_error_callback_zero",
            "src/embedding.rs::cap_at_16_import_without_resolver_is_denied_call_0",
        ],
    ),
    (
        "TM-AT-02",
        Coverage::Partial(
            "absolute・`..` などの lexical な path の拒否は確かめている。mount prefix 衝突の拒否を確かめるテストは無い（`duplicate_mount_rejected` は同名 mount の重複の拒否）",
        ),
        &[
            "src/capability.rs::fs_target_parse_rejects_lexical_errors",
            "src/capability.rs::fs_target_parse_rejects_colon_component_ads",
            "src/capability.rs::duplicate_mount_rejected",
            "src/vm.rs::lexical_path_error_is_argument",
        ],
    ),
    // TM-AT-03 の Partial の理由と挙げた試験は DSW-AT-04（fix-dangling-final-symlink-write）に対応する。
    (
        "TM-AT-03",
        Coverage::Partial(
            "root 外を指す dangling final symlink と write / append は、Unix の OS adapter と builtin（safe・legacy、tree・VM）で拒否と root 外の target 無しを確かめた（DSW-AT-01〜03）。Unix の DenyAll の差し替え race は FHB-AT-01・03 で検査した。ほかの policy と Windows の race、deterministic fake adapter（TM-AT-03 の基準）と Windows での試験は未実施",
        ),
        &[
            "src/capability.rs::fhb_at_01_root",
            "src/capability.rs::fhb_at_01_components",
            "tests/cli_safe_profile.rs::fhb_at_03_safe_read",
            "src/capability.rs::intermediate_symlink_escaping_root_denied",
            "src/capability.rs::intermediate_symlink_denied_under_deny_all",
            "src/capability.rs::deny_all_rejects_final_symlink_open",
            "src/capability.rs::dangling_final_symlink_upsert_denied_for_all_policies",
            "tests/cli_safe_profile.rs::dangling_final_symlink_write_and_append_are_denied",
            "tests/cli_legacy_profile.rs::legacy_dangling_final_symlink_write_and_append_are_denied",
            "src/capability.rs::symlink_escaping_root_is_denied_under_deny_all",
            "src/capability.rs::rename_src_symlink_is_rejected",
            "src/capability.rs::remove_final_symlink_does_not_touch_target",
        ],
    ),
    (
        "TM-AT-04",
        Coverage::Partial(
            "許可外の存在 path と不存在 path が同じ denial code / public message になることは確かめている。そのとき resolver / OS の呼び出しが 0 回であることを数えるテストは無い",
        ),
        &["src/vm.rs::existence_oracle_denied_and_missing_are_indistinguishable"],
    ),
    (
        "TM-AT-09",
        Coverage::Gap(
            "secret snapshot を読める実行で、grant されていない stdout / file / host function へ流せないことを 1 本で確かめるテストが無い（個々の capability の拒否と Debug の secret 無しは TM-AT-01・TM-AT-23 の側にある）",
        ),
        &[],
    ),
    (
        "TM-AT-10",
        Coverage::Partial(
            "metadata 部分（Phase 2）は確かめている。Phase 6 の sink event 側は audit_redaction.rs にあるが、host function の値の redaction は fs builtin の範囲だけ",
        ),
        &[
            "src/host_function.rs::redact_produces_no_value_body",
            "tests/audit_redaction.rs::r_at_03_body_is_omitted_with_original_bytes",
            "tests/audit_redaction.rs::r_at_09_terminal_error_has_no_script_visible_message",
        ],
    ),
    (
        "TM-AT-13",
        Coverage::Partial(
            "grant / arity 部分（Phase 2）だけ。host call の cost N-1 / N / N+1（Phase 3）は未実装",
        ),
        &[
            "src/eval.rs::granted_call_invokes_callback",
            "src/eval.rs::registered_but_ungranted_is_capability_error_callback_zero",
            "src/eval.rs::arity_mismatch_is_argument_error_callback_zero",
            "src/eval.rs::unknown_name_is_normal_name_error",
        ],
    ),
    (
        "TM-AT-14",
        Coverage::Partial(
            "unwind する host function の panic は確かめている。`panic=abort` の非保証は文書の項目",
        ),
        &["src/embedding.rs::e6_catch_host_unwind_captures_panic_as_fault_id"],
    ),
    (
        "TM-AT-16",
        Coverage::Partial(
            "script 操作中の capability denial・host failure が catch でき、valid `exit`・budget・deadline・cancel が catch できないことは確かめている。link / control-plane の `Denied` / `HostError` と panic が catch body へ入らずに terminal になることを確かめるテストは無い",
        ),
        &[
            "src/embedding.rs::c3_env_ungranted_is_catchable",
            "src/embedding.rs::c4_print_ungranted_is_catchable",
            "src/eval.rs::host_failure_is_catchable_host_error",
            "src/embedding.rs::c7_granted_exit_is_uncatchable",
            "src/embedding.rs::e11_budget_exceeded_is_uncatchable",
            "src/embedding.rs::e11_deadline_is_uncatchable",
            "src/embedding.rs::e11_runtime_cancel_is_uncatchable",
            "tests/integration.rs::f1_fuel_limit_is_not_catchable_in_both_engines",
        ],
    ),
    (
        "TM-AT-21",
        Coverage::Partial(
            "clone の同一性は確かめている。start 後に元の builder を変えても set が変わらないことを直接確かめるテストは無い（revoke API が無いことは型で保証）",
        ),
        &["src/capability.rs::clone_has_equal_id_and_permissions"],
    ),
    (
        "TM-AT-22",
        Coverage::Covered,
        &[
            "tests/builtin_registry_contract.rs::vm_compiler_accepts_every_public_builtin",
            "tests/builtin_registry_contract.rs::tree_engine_resolves_every_public_builtin",
            "tests/builtin_registry_contract.rs::generated_docs_match_registry",
            "tests/builtin_registry_contract.rs::public_names_have_no_duplicates",
        ],
    ),
    // ---- Phase 3・6・7 ----
    (
        "TM-AT-05",
        Coverage::Partial(
            "fuel の境界は代表的な経路だけ。全 loop / function / callback / collection builtin / host call を N-1 / N / N+1 で回す網羅は無い",
        ),
        &[
            "tests/differential.rs::budget_boundary_fuel_exact_limit_in_process",
            "tests/integration.rs::f1_fuel_limit_is_not_catchable_in_both_engines",
        ],
    ),
    (
        "TM-AT-06",
        Coverage::Partial(
            "heap の境界は確かめている。OS の memory 上限の下での隔離 process の試験は無い",
        ),
        &[
            "src/budget.rs::heap_charge_at_limit_succeeds_and_plus_one_exceeds",
            "tests/integration.rs::heap_accumulation_trips_limit_in_both_engines",
            "tests/differential.rs::budget_boundary_heap_subprocess",
        ],
    ),
    (
        "TM-AT-08",
        Coverage::Partial(
            "deadline は確かめている。blocking する native callback を隔離 process の timeout で止める試験は無い",
        ),
        &[
            "src/eval.rs::deadline_stops_at_exact_deadline",
            "src/eval.rs::deadline_allows_execution_just_before_deadline",
            "src/embedding.rs::e11_deadline_exceeded_is_terminal",
        ],
    ),
    (
        "TM-AT-11",
        Coverage::Covered,
        &[
            "tests/audit_core.rs::with_sink_emits_started_then_terminal_in_order",
            "tests/audit_core.rs::failing_sink_is_fail_closed_and_not_success",
            "tests/audit_core.rs::started_wrong_sequence_ack_is_fail_closed_before_script_work",
        ],
    ),
    (
        "TM-AT-18",
        Coverage::Partial(
            "stdout の境界は確かめている。file と host result の N-1 / N / N+1 は未実装（capability-model の逸脱一覧）",
        ),
        &[
            "tests/print_newline_charge.rs::pnc_at_01_output_limit_boundary_includes_newline",
            "tests/integration.rs::output_bytes_limit_gates_print_in_both_engines",
            "tests/differential.rs::budget_boundary_output_calls_subprocess",
        ],
    ),
    (
        "TM-AT-19",
        Coverage::Partial(
            "module の本数と import source の byte の上限（N で Ok・N+1 で BudgetExceeded）は確かめている。N+1 byte を溜める前の停止は未実装（threat-model・capability-model の逸脱一覧）",
        ),
        &[
            "src/embedding.rs::lrb_at_01_each_limit_boundary",
            "tests/integration.rs::cap_at_17_source_count_boundary_tree",
            "tests/integration.rs::cap_at_17_import_count_boundary_tree",
            "tests/differential.rs::cap_at_17_source_count_charge_parity",
        ],
    ),
];

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// threat-model 第 11 節に出てくる TM-AT の ID を、重複を除いて出現順に返す。
fn ids_in_section_11() -> Vec<String> {
    let text = std::fs::read_to_string(root().join("docs/threat-model.md"))
        .expect("docs/threat-model.md を読めません");
    let start = text
        .find("## 11. Phase別受入試験")
        .expect("第 11 節の見出しが見つかりません");
    let rest = &text[start..];
    let end = rest[3..].find("\n## ").map_or(rest.len(), |i| i + 3);
    let section = &rest[..end];
    let mut ids = Vec::new();
    let mut search = section;
    while let Some(at) = search.find("TM-AT-") {
        let digits: String = search[at + 6..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if !digits.is_empty() {
            let id = format!("TM-AT-{digits}");
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        search = &search[at + 6..];
    }
    ids
}

#[test]
fn table_lists_every_acceptance_id_in_section_11_exactly_once() {
    let documented = ids_in_section_11();
    assert!(
        documented.len() >= 20,
        "第 11 節から TM-AT を読めていません: {documented:?}"
    );
    let mut listed: Vec<&str> = TABLE.iter().map(|(id, _, _)| *id).collect();
    for id in &documented {
        assert!(
            listed.contains(&id.as_str()),
            "{id} が対応表にありません。テストが無ければ Coverage::Gap で理由を書いてください"
        );
    }
    for id in &listed {
        assert!(
            documented.iter().any(|d| d == id),
            "{id} は threat-model 第 11 節にありません"
        );
    }
    listed.sort_unstable();
    let before = listed.len();
    listed.dedup();
    assert_eq!(before, listed.len(), "対応表に同じ ID が 2 回あります");
}

#[test]
fn every_listed_test_exists() {
    for (id, coverage, tests) in TABLE {
        match coverage {
            Coverage::Covered => {
                assert!(!tests.is_empty(), "{id}: Covered なのにテストがありません")
            }
            Coverage::Partial(note) => {
                assert!(!tests.is_empty(), "{id}: Partial なのにテストがありません");
                assert!(!note.is_empty(), "{id}: 足りない観点を書いてください");
            }
            Coverage::Gap(reason) => {
                assert!(tests.is_empty(), "{id}: Gap なのにテストがあります");
                assert!(!reason.is_empty(), "{id}: 理由を書いてください");
            }
        }
        for entry in *tests {
            let (file, name) = entry
                .split_once("::")
                .unwrap_or_else(|| panic!("{id}: `ファイル::関数名` の形ではありません: {entry}"));
            let source = std::fs::read_to_string(root().join(file))
                .unwrap_or_else(|error| panic!("{id}: {file} を読めません: {error}"));
            assert!(
                source.contains(&format!("fn {name}(")),
                "{id}: {file} にテスト関数 {name} がありません（名前が変わったら表も直してください）"
            );
        }
    }
}

/// `## <heading>` で始まる節の本文を返す（次の `\n## ` の手前まで）。
fn section<'a>(text: &'a str, heading: &str) -> Option<&'a str> {
    let start = text.find(&format!("\n## {heading}"))? + 1;
    let rest = &text[start..];
    let end = rest[3..].find("\n## ").map_or(rest.len(), |i| i + 3);
    Some(&rest[..end])
}

/// 表の行のセルを返す。先頭のセルが `first` と一致する行を探す。
fn table_cells(section: &str, first: &str) -> Option<Vec<String>> {
    section.lines().find_map(|line| {
        let cells = split_row(line)?;
        (cells.first().map(String::as_str) == Some(first)).then_some(cells)
    })
}

fn split_row(line: &str) -> Option<Vec<String>> {
    let line = line.trim();
    let inner = line.strip_prefix('|')?.strip_suffix('|')?;
    Some(inner.split('|').map(|c| c.trim().to_string()).collect())
}

/// 表のヘッダの列名から、`first` の行の、その列のセルを返す。
fn table_cell(section: &str, first: &str, column: &str) -> Option<String> {
    let header = section.lines().find_map(|line| {
        let cells = split_row(line)?;
        cells.iter().any(|c| c == column).then_some(cells)
    })?;
    let index = header.iter().position(|c| c == column)?;
    table_cells(section, first)?.get(index).cloned()
}

/// TM-AT-12（host 部分）の要素 (a)〜(d) の記述を `docs/threat-model.md` の本文から探し、
/// 見つからなかった要素を「要素の名前: 見る節と語」の形で返す。
fn tm_at_12_host_part_missing(text: &str) -> Vec<String> {
    let mut missing = Vec::new();
    let s6 = section(text, "6. Trust boundary").unwrap_or("");
    let s8 = section(text, "8. 保証しない性質").unwrap_or("");
    let s9 = section(text, "9. 責任分界").unwrap_or("");
    let s10 = section(text, "10. 脅威一覧").unwrap_or("");
    let mut need = |ok: bool, what: &str| {
        if !ok {
            missing.push(what.to_string());
        }
    };
    // (a) dependency lock・(b) review
    let supply = table_cell(s9, "supply chain", "host").unwrap_or_default();
    need(
        supply.contains("lockfile"),
        "(a) dependency lock が host 責任: §9 の表の supply chain の行の host の列に `lockfile` がありません",
    );
    need(
        supply.contains("review"),
        "(b) review が host 責任: §9 の表の supply chain の行の host の列に `review` がありません",
    );
    let mitigation = table_cell(s10, "TM-012", "Mitigation").unwrap_or_default();
    need(
        mitigation.contains("lockfile/署名/reviewはhost責任"),
        "(a)(b) lock と review が host 責任: §10 の TM-012 の行の Mitigation に `lockfile/署名/reviewはhost責任` がありません",
    );
    // (c) OS 隔離
    let os_host = table_cell(s9, "OS隔離", "host");
    need(
        os_host
            .as_deref()
            .is_some_and(|c| c.contains("別process") && c.contains("cgroup")),
        "(c) OS 隔離が host 責任: §9 の表の OS隔離 の行の host の列に `別process` と `cgroup` がありません",
    );
    // (d) Tsumugi の保証外
    need(
        s8.lines().any(|l| {
            l.starts_with(|c: char| c.is_ascii_digit())
                && l.contains("Tsumugiだけで敵対的codeを完全隔離すること")
        }),
        "(d) 保証外: §8 の番号付きの項目に `Tsumugiだけで敵対的codeを完全隔離すること` がありません",
    );
    need(
        s8.lines()
            .any(|l| l.starts_with(|c: char| c.is_ascii_digit()) && l.contains("dependency")),
        "(d) 保証外: §8 の番号付きの項目に `dependency` を含むものがありません",
    );
    need(
        s6.contains("Tsumugi単体はsecurity boundaryではない"),
        "(d) 保証外: §6 の本文に `Tsumugi単体はsecurity boundaryではない` がありません",
    );
    need(
        table_cell(s9, "OS隔離", "Tsumugi")
            .is_some_and(|c| c.contains("security boundaryではない")),
        "(d) 保証外: §9 の表の OS隔離 の行の Tsumugi の列に `security boundaryではない` がありません",
    );
    missing
}

fn threat_model_text() -> String {
    std::fs::read_to_string(root().join("docs/threat-model.md"))
        .expect("docs/threat-model.md を読めません")
}

/// TM-AT-12（host 部分）: dependency lock・review・OS 隔離が Tsumugi 保証外の host 責任として明記される。
#[test]
fn tm_at_12_host_part_is_stated_as_host_responsibility() {
    let missing = tm_at_12_host_part_missing(&threat_model_text());
    assert!(
        missing.is_empty(),
        "TM-AT-12（host 部分）の記述が threat-model.md にありません:\n{}",
        missing.join("\n")
    );
}

/// 見る箇所の語を 1 つずつ消すと、その要素の名前を出して失敗する（TMG-AT-01 の確かめ方を常設したもの）。
#[test]
fn tm_at_12_host_part_check_reports_each_removed_word() {
    let text = threat_model_text();
    let cases: &[(&str, &str, &str)] = &[
        // (消す語を含む行の目印, 消す語, 失敗に出る要素)
        ("| supply chain |", "lockfile", "(a)"),
        ("| supply chain |", "review", "(b)"),
        ("| TM-012 |", "lockfile/署名/reviewはhost責任", "(a)(b)"),
        ("| OS隔離 |", "cgroup", "(c)"),
        ("| OS隔離 |", "別process", "(c)"),
        (
            "1. Tsumugiだけで",
            "Tsumugiだけで敵対的codeを完全隔離すること",
            "(d)",
        ),
        ("7. host、audit", "dependency", "(d)"),
        (
            "**Tsumugi単体は",
            "Tsumugi単体はsecurity boundaryではない",
            "(d)",
        ),
    ];
    for (marker, word, element) in cases {
        let mutated: String = text
            .lines()
            .map(|l| {
                if l.contains(marker) {
                    l.replacen(word, "", 1)
                } else {
                    l.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert_ne!(
            mutated,
            text.replace("\r", "").trim_end(),
            "{marker}: 行が見つかりません"
        );
        let missing = tm_at_12_host_part_missing(&mutated);
        assert!(
            missing.iter().any(|m| m.starts_with(element)),
            "{marker} から `{word}` を消しても {element} が失敗しません: {missing:?}"
        );
    }
    // OS隔離 の行の Tsumugi の列
    let mutated = text.replace("security boundaryではない（§6・§8の1）", "（§6・§8の1）");
    assert!(
        tm_at_12_host_part_missing(&mutated)
            .iter()
            .any(|m| m.starts_with("(d)")),
        "OS隔離 の行の Tsumugi の列の語を消しても (d) が失敗しません"
    );
}
