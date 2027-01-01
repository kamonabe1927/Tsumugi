# Tsumugi — 組み込みAPI仕様

最終更新: 2026-12-30
設計ステータス: **実装仕様確定・実装進行中**（E1〜E6・E7〔tree REPL の Engine API 統合を含む〕・E8a・E11 実装済み。E9〔VM 経路統合、Phase 5〕のうち **VM file/stdin の import・resolver 統合（link 層 capability gate）は実装済み**で、残りの adapter/conformance（VM の charge parity・StableError・FunctionId・transaction 等）と experimental flag 除去は未実装＝**E9 は未完了**。E8b の capability profile/options 配線（`--profile safe|legacy` と全 capability option、safe/legacy の frozen `CapabilitySet` 構築・注入）は C9/C10/E7/E11 で統合済み、migration warning は §14.4 の N-1 スキップ採択により正式に descope 済み（不実装）、EMB-AT-10/11 は profile 経由 subprocess test で固定済み（下記実装 slice 表・第16節 Phase 2 の受入 ID ↔ test 対応を参照）＝**E8b 完了**。E10 は未実装。詳細は [ロードマップ](roadmap.md) Phase 1/2 を参照）

本文書の §1〜§13・§15 は **到達目標の確定仕様**であり、現在の実装状態ではない。現在の実装が目標仕様からどう
逸脱しているかは、下の **逸脱一覧** が唯一の正本である（[ドキュメント運用ガイド](documentation-guide.md)
「逸脱一覧の持ち方」）。表は現在の逸脱だけを持ち、解消した行は削除する。実装スライスの進捗の正本は
[`slices.toml`](slices.toml)。

逸脱一覧は loop:drift #282 の D-11〜D-13 を受けて新設した。本文（目標）を実装に合わせて後退させず、実装との差を
逸脱として載せる案を選んだ。`ExecutionOutcome` の variant の数（D-11）は loop:drift #263 の D-8 の Q1=A と D-2 の Q1=A の
適用、`StartError` の variant の数（D-12）は #282 の Q1=A、`ExecutionOutcome` の field の形（D-13）は #282 の Q2=A で、
いずれも返信なしのため推奨案で確定した（[開発ループ手順書](loop-runbook.md) §7.5）。理由: spec が実装の正本であり、
現在の逸脱は事実を確かめて逸脱一覧に置く（ドキュメント運用ガイド「逸脱一覧の持ち方」）。§8 の `ExecutionOutcome` は
`#[non_exhaustive]` で後続 Phase に variant を足す前提であり、`Completed.value` は top-level 返値を足しても variant を
変えないための受け皿である。§9 の `StartError` の開始前の mismatch・poison・内部失敗の channel は §10 規則1・§11 規則2 が
前提にしている。本文を実装に合わせると、これらの受け皿が spec から消える。載せたのは 2026-10-28 の整合点検で
§3〜§12 の公開型を実装と照合して確かめた差のうち、上の 3 項目だけである。照合していない節（§13 以降）の逸脱と、
上の設計ステータス段落・§14「実装slice」表にある現在の状態（E9・E10 の残りなど）は、まだ表へ移していない。
監査 builder の差は [決定性・実行時監査仕様](determinism-and-audit.md) の逸脱一覧にある。
loop:drift #352 の D-62〜D-65・D-67・D-68 で、§5 の link 時の課金、§9 の foreign engine の拒否と `ExecutionRequest` の Send/Sync、§12 の VM 経路（E9 の残り）、REPL の budget、§3・§8 の `HostErrorCode` の 7 行を足し、§12 と §15 EMB-AT-05 に残っていた実装状態の注記を表へ移した（2026-11-10 の整合点検で事実を確かめた差）。
loop:drift #429 の D-129〜D-135 で、REPL の budget の行（D-129）と Backend の行（D-132）を書き直し、`Engine::run` の監査失敗の写像（D-130）・§3 の `EngineConfig` の field（D-133）・CLI の REPL の Lexer/Parser の直接呼び出し（D-134）の 3 行を足し、§16 に残っていた REPL の現在状態（D-131）を逸脱一覧への参照にした（2026-11-19 の整合点検で事実を確かめた差）。
REPL の budget の行は fix-repl-submission-budget（PR #497）で削除した。ずれの修正 PR #718（loop:drift #711）の審査の引き継ぎで、§5 の link の途中の deadline の行を足した。§12「REPLのbudget」と §16 に残っていたその行への参照は loop:drift #503 の D-149 で消した。
loop:drift #755 の D-194〜D-196 で、目標の節に無い公開 method（D-194）・`src/embedding.rs` のコードコメントの食い違い（D-195）・CLI の `Denied` の文言（D-196）の 3 行を足した（2026-12-22 の整合点検で事実を確かめた差。main `9a75d0f` で行番号と CLI の再現を確かめ直した）。D-194 は Q1=A（判断役が選択、issue #755 https://github.com/kamonabe1927/Tsumugi/issues/755#issuecomment-7930232653 ）による。§6 の目標（`ExecutionContext` の公開 method は 4 つ）と §3・§4 の型の目標は変えず、差を逸脱一覧に載せ、隠すか・消すか・目標に足すかは後続で決める。理由: [マニフェスト](manifesto.md) 原則8（小さく理解可能な中核）・原則9、§1「先行実装専用型をpublic stable surfaceへ出さない」、上の loop:drift #263・#282 の決定（目標を実装に合わせて後退させない）。採らなかった案B（§6 に `set_script_path`・`budget_usage` を書き足す）は、何もしない `set_script_path` を安定の公開 API の目標に固定し原則8と§1に反しうるため、案C（ずれとしない）は公開 API の範囲が公開 API の正本（§13.1）から読めないままになるため採らない。D-196 は Q2=A（判断役が選択、同コメント）による。§12 に CLI の文言の目標（link の `Denied` の CLI 診断は resolver 未 grant と mount 未登録を見分ける）を足し、§5 と exit code（`Denied` は 1）は変えず、CLI の文言が 2 つを見分けない差を §12 の行として載せ、見分け方は後続の設計で決める（§12 の目標の文を本文に置くのは PR #825 のレビューの指摘 1 の Q1=A、判断役が選択（PR #825））。理由: 原則6（失敗を観測可能な形で扱う）・原則9、優先順位の表「構造化された停止・失敗」。採らなかった案B（ずれとしない）は、resolver を許可した利用者に当たらない直し方を案内する挙動がどの正本にも記録されずに残るため採らない。D-195 は挙動が目標どおりでコメントだけが古い差で、`すり抜け` の印が無く、ずれの修正の PR は `src/` を変えない（[開発ループ手順書](loop-runbook.md) §12.3）ので、行として載せた。
§6 が正本を [実行予算・協調実行仕様](execution-control.md) §3 に置く `ExecutionRequest` の差（loop:drift #288 の D-15）と、
同仕様 §9.1 の handle API の差（D-16）は、同仕様の逸脱一覧にある。

## 逸脱一覧（目標仕様に対する現在の逸脱）

| 逸脱内容 | 対象の節(§) | 発生スライス |
|---|---|---|
| 公開 `ExecutionOutcome`（`src/embedding.rs` の `ExecutionOutcome`、crate root では `EmbeddingOutcome`）は `Completed` / `Exited` / `RuntimeError` / `BudgetExceeded` / `DeadlineExceeded` / `Cancelled` / `InternalFailure` の 7 variant だけで、目標の 13 variant のうち `Denied` / `LinkError` / `HostError` / `AuditFailure` / `RecordFailure` / `ReplayMismatch` が無い。link 時の拒否と resolver の host 失敗は `Engine::link` の `Result<_, LinkError>`（`LinkError::Denied` / `LinkError::Resolve(HostError)` ほか）で返し、監査失敗は監査付き経路だけの別型 `AuditedOutcome::AuditFailed` で返す。`RecordFailure` / `ReplayMismatch` は record/replay が未実装のため無い（同じ差を [決定性・実行時監査仕様](determinism-and-audit.md) の逸脱一覧が §7.2 の `TerminalOutcome` との対応として持つ） | §8 | E1・E5・E7・E11 |
| `ExecutionOutcome` の field の形が目標と違う。目標の `Completed { value: Value, usage }` に対し、実装（`src/embedding.rs` の `ExecutionOutcome::Completed`）は `Completed { usage }` で `value` が無い。目標の `BudgetExceeded { failure: BudgetExceeded, usage }` に対し、実装は `BudgetExceeded { error: ExecutionError, usage }` で、超過した resource は `ExecutionError::code` の `ErrorKind` で表す（構造化の `BudgetExceeded` 型は `src/budget.rs` にあるが outcome には載せない）。目標の `DeadlineExceeded { deadline: MonotonicInstant, usage }` に対し、実装は `DeadlineExceeded { usage }` で `deadline` が無い | §8 | E5（`Completed`）、E11（`BudgetExceeded`・`DeadlineExceeded`） |
| `StartError`（`src/scheduler.rs` の `StartError`、`src/lib.rs` で crate root に公開）は `Backpressure { active, queued, limit }` / `Config(ConfigError)` / `ConcurrentRunRequiresPolling` / `InvalidRequest { field, code }` / `AuditUnavailable` / `InternalFailure { fault_id, safe_message }` の 6 variant だけで、目標の `EngineMismatch` / `RevisionMismatch` / `ContextBusy` / `ContextPoisoned` が無く、目標に無い `Config(ConfigError)` を持つ。`ConcurrentRunRequiresPolling` は variant だけで、検出は配線していない。`InvalidRequest`・`AuditUnavailable`・`InternalFailure` を返すのは監査 sink を持つ scheduler の `Engine`（`Engine::with_audit_sink`）だけである | §9 | exec-control Slice 5・audit-handle-path-sink |
| `Engine::run` に別 engine の `ExecutionContext` か `LinkedScript` を渡すと、開始前の mismatch として拒否せず `ExecutionOutcome::InternalFailure` を返し、context を poison する（`src/embedding.rs` の `run` の engine 照合。unit test `run_rejects_foreign_context` はこの挙動を固定している）。目標は §9・§10 規則1・EMB-AT-03 の開始前の `EngineMismatch` による拒否で、§9 のとおり context を変えず poison しない。同期 `run` の戻り値の形は fix の設計で決める。fix スライス fix-run-foreign-engine-mismatch で直す。loop:drift #352 D-63 | §9・§10・§15 | 既存の挙動（loop:drift #352 D-63 で確認） |
| `ExecutionRequest` が `Send`・`Sync` でない。field の `clock: Arc<dyn MonotonicClock>` の `MonotonicClock`（`src/budget.rs`）に `Send + Sync` の bound が無い（facade の `Engine`・`CompiledScript`・`LinkedScript` は満たす）。EMB-AT-02 の compile-time assertion は `ExecutionRequest` を見ていない。fix スライス fix-execution-request-send-sync で直す。loop:drift #352 D-64 | §9・§15 | 既存の挙動（loop:drift #352 D-64 で確認） |
| scheduler の `CompiledScript`（`src/engine.rs` の `CompiledScript`、crate root の `CompiledScript`）が `Send`・`Sync` でない。field の `program: Program` が `ast::Block = Rc<[Stmt]>`（`src/ast.rs`）を含むため（一時的な結合テストで crate root の型の `Send`・`Sync` がどちらも false と確かめた）。目標は §9 の表の `CompiledScript`（Send・Sync とも yes）。facade の `CompiledScript`（crate root では `EmbeddingCompiledScript`）は満たし、`src/embedding.rs` の `config_and_outcome_types_are_send_sync` が確かめる。EMB-AT-02 の行の `open` に `placeholder-e10-scheduler-facade-unify` を置いた。延期先は E10（`placeholder-e10-scheduler-facade-unify`） | §9・§15 | phase1-emb-gate-context-handle-not-send（設計時点の事実を確認） |
| `Engine::compile`（`compile_inner`、`src/embedding.rs`）は `EngineConfig` の `Backend` を見ず root source の lex/parse だけを行い、§4・§10 の backend compile をしないため、`CompileDiagnosticCode::Backend` を返さない（`VmExperimental` の engine の VM の compile error は run の中で起き、tree と同じ写像で `RuntimeError` になる）。`Engine::run`・`run_audited`（監査付き）と CLI の shim（`run_for_cli`・`run_for_repl`）は、`VmExperimental` の engine の `ExecutionContext` を VM で実行する（vm-engine-run-route）。VM backend adapter の compile 側と EMB-AT-17 の VM 側（CLI）は未実装で、延期先は E9 の残り。loop:drift #352 D-65、compile 側は loop:drift #429 D-132 | §4・§10・§12・§15 | E9（未実装範囲） |
| `EngineBuilder::build` は、空でない host function registry（`EngineBuilder::host_functions`）を `VmExperimental` の backend と同時に設定した build を `ConfigError::HostFunctionsWithExperimentalBackend` で拒否する（`src/embedding.rs`）。VM には登録 host function を呼ぶ経路が無く、登録した host function が VM で黙って消えないようにするため（determinism-and-audit の vm-engine-run-route 小節の決定記録 Q2=A）。§3・§11 の目標は backend を問わず host function を使える。延期先は E9 の残り（VM に host function が入るときに拒否を外す） | §3・§11 | vm-engine-run-route（E9 の残りへ延期） |
| CLI の VM 経路（file/stdin・REPL。`src/main.rs`）は Engine API を通らず `Compiler` と `Vm` を直接呼び、capability を `Vm::set_capabilities` で注入する。VM file/stdin は import の gate だけのために `Backend::TreeWalk` の engine を build して `compile`→`link` を通し、import 展開は link 済み graph から `expand_for_cli` で行う。VM REPL の import は tree REPL と同じく submission ごとに `link` を通し、`expand_for_repl` で link の graph から展開する（fix-repl-import-gate）。Engine API を通らない結果として、CLI の VM 経路の budget は `BudgetConfig::for_legacy`（deadline が `u64::MAX` の番兵で clock を注入しない）になり、tree と違って deadline で止まらない（§6、phase1-emb-gate-cli-args-exit の小節で観測）。さらに、未 settle の予約（[実行予算・協調実行仕様](execution-control.md) §7 規則 7、budget-reservation-settle）が、同書 §12 の結果表の `InternalFailure`（file/stdin は終了コード 70、REPL は session 終了・context 破棄）にならず、未捕捉 error と同じ表示になる（file/stdin は終了コード 1、REPL は次の入力へ続く。VM REPL は次の入力の開始で印が消える）。Link フェーズの課金（`Vm::charge_link_graph`）と REPL の compile の失敗では §7.2 の優先順位にならず、別の error が表示されうる（script は実行されず、成功にもならない）。延期先は file/stdin が E9 の残り（`cli-vm-engine-route`）で、VM REPL は直すスライスが無い。loop:drift #352 D-65 | §12・§15 | E9（VM file/stdin の import gate だけを統合した最小統合） |
| audit sink を設定した engine の `Engine::run` は、監査に失敗すると `AuditFailure` でなく `ExecutionOutcome::Cancelled { usage }`（空の usage）を返す（`src/embedding.rs` の `run` の監査付き経路と `AuditedOutcome::into_execution_outcome`）。目標は §8 の `AuditFailure` で、§12 の表の exit code は `AuditFailure` が 70・`Cancelled` が 130 である。最終 `Terminal` の配送失敗では context は commit 済みなのに `Cancelled` になり、§10 規則5（`Completed` / `Exited` 以外は rollback）とも合わない。監査付き経路の `Engine::run_audited` は `AuditedOutcome::AuditFailed` を返す（この表の 1 行目）。fix スライス fix-run-audit-failure-outcome で直す（挙動の直し方はその設計で決める）。loop:drift #429 D-130 | §8・§10・§12 | A-1 |
| `EngineConfig`（`src/embedding.rs`）が目標の `backend`・`language_revision` に加えて pub field の `audit_sink`・`audit_slice_fuel` を持ち、`EngineBuilder::audit_slice_fuel` が `#[doc(hidden)]` なしで公開されている。目標は §3 のとおり `EngineConfig` は 2 field だけで、`audit_sink` は builder に置き、`audit_slice_fuel` は embedder 向けの契約にしない（[実行予算・協調実行仕様](execution-control.md) のテスト専用フックの項は「テスト専用の内部 surface」とする）。fix スライス fix-engine-config-audit-fields で直す。loop:drift #429 D-133 | §3 | A-1（`audit_sink`）、D3（`audit_slice_fuel`） |
| CLI の REPL（`src/main.rs`、tree・VM の両 REPL loop が使う）は、継続入力の判定（`is_incomplete`）で `Lexer` を、EOF の診断（`finish_repl_at_eof`）で `Lexer`・`Parser` を直接呼ぶ。目標は §12 の「parser/compiler/evaluator/VMを直接呼ばない」。fix スライス fix-cli-repl-compile-diagnostics で、EOF の診断を `Engine::compile` の `CompileErrors` から出すようにする（継続判定のトークン走査を許すかはその設計で決める）。loop:drift #429 D-134 | §12 | E7（tree REPL の Engine API 統合） |
| `HostErrorCode::new`（`src/embedding.rs`）は NUL を含まない文字種の違反（`"A"`・`"1a"`）にも `ConfigError::IdentifierContainsNul` を返す。目標は §8 のとおり `ConfigError::InvalidDescriptor { field: "host_error_code", code: "invalid_identifier" }`。fix スライス fix-host-error-code-invalid-descriptor で直す。loop:drift #352 D-68 | §3・§8 | 既存の挙動（loop:drift #352 D-68 で確認） |
| `Engine::link`（`src/embedding.rs`）が link の途中で deadline を判定しない。§5 は `LinkRequest` の deadline に `BudgetConfig.deadline` を使うとし、[実行予算・協調実行仕様](execution-control.md) §9.1 も link 中の deadline を terminal にするが、`LinkRequest` は clock を持たず、import の解決のループ（`src/embedding.rs` の link の import の走査）と module source を chunk で読む `read_module_source` のループが見るのは cancellation だけである。`LinkError::DeadlineExceeded` になるのは、resolver・source（adapter）が `CapabilityCallContext` の `deadline` を見て `ControlStop::DeadlineExceeded` を返したときだけ（`adapter_error_to_link_error`）で、deadline を見ない resolver が相手だと deadline を過ぎても link が続く（コードを読んで確かめた。実行での再現はしていない）。[Capability Model仕様](capability-model.md) の逸脱一覧の長さ 0 の `ModuleChunk::Bytes` の行（loop:drift #711 D-178）が範囲の外に置いた差で、ずれの修正 PR #718 の審査の引き継ぎで足した。fix スライス fix-link-deadline-check で直す（clock の持たせ方と判定の地点はその設計で決める） | §5 | 既存の挙動（PR #718 の審査で確認） |
| audit sink を設定した engine で、sink の `submit` が unwind panic すると、panic が `Engine::run`・`run_audited`（REPL 用の内部入口も同じ `run_audited_inner` を通る）を貫通して呼び出し側へ伝わる場合がある。run: `run_audited_inner` の `catch_host_unwind` が囲むのは `prepare_program` と実行本体（driver）だけで、Started の submit、Started が ack されなかったときの emergency slot の Terminal の submit、Terminal の配送（`AuditDelivery::deliver`。backpressure の再送を含む）は外にある。貫通した場合、`run`・`run_audited` は `context.running` を戻さない。`tests/audit_reentrancy.rs` の `rg_at_04_guard_is_released_after_reentry_failed_sink_and_panic` は Started の submit の panic が `run_audited` を貫通することを固定している。fix スライス fix-run-audit-sink-panic で直す。目標は §11 規則 1・2（issue #787 の設計で main `616b881` のコードを読んで確かめた） | §11 | E6（A-1 の監査付き経路、audit-import-resolver-scope） |
| host boundary の `catch_host_unwind`（`src/embedding.rs:4639-4644`、main `616b881`）は `std::panic::catch_unwind(f).map_err(|_payload| next_fault_id())` で panic の payload をその場で drop する。payload の `Drop` が panic する場合（`std::panic::panic_any` で渡した値など）、その 2 つ目の panic は `catch_unwind` の外で起きて host boundary を貫通し、`compile`・`link`・`run`・host function の呼び出しと監査 sink の呼び出しの入口から呼び出し側へ unwind が伝わる。目標は §11 規則 1（各 host boundary で捕捉）で、規則 4 の捕捉不能の一覧にも入っていない。PR #790 の審査の引き継ぎ（https://github.com/kamonabe1927/Tsumugi/pull/790#issuecomment-7825092178 。審査が Rust 1.99.1 の小さな program で外側へ unwind することを確かめた。Tsumugi の入口を通しての確認はしていない）。fix スライス fix-host-unwind-payload-drop で直す。link の resolver（`resolve`）・`ModuleSource` の panic は捕捉が二重なので（audit-link-panic-triple）、payload の `Drop` の panic は外側の捕捉が受けて `LinkError::InternalFailure` と `Terminal(InternalFailure)` になり、`link` の入口を貫通しない。ただしその `resolve` の host-call triple は出ない（[決定性・実行時監査仕様](determinism-and-audit.md) §8 規則3 との差）。2 つ目の panic の payload の `Drop` も panic する場合と、`knows_mount` など内側の捕捉の外の panic では、今も貫通する | §11 | E6 |
| `Engine::compile`・`Engine::link`・`Engine::run` の host boundary の unwind panic で、process の panic hook が payload と位置を stderr へ書き、環境変数 `RUST_BACKTRACE` を読む。host boundary（`src/embedding.rs` の `catch_host_unwind`。`compile`・`link`・`run_guarded` と監査付き経路の `prepare_program`・実行本体を包む）は `std::panic::catch_unwind` で panic を fault ID に写し、公開の error には payload を入れない（§11 規則 2・3）が、lib の production は panic hook を設定しない（`std::panic::set_hook` は `#[cfg(test)]` の `with_silent_panic_hook` だけ。CLI の `src/main.rs` も設定しない）。unwind は `catch_unwind` に届く前に process の panic hook を通るので、host が hook を差し替えていなければ std の既定の hook が thread 名・panic の位置・payload を process の stderr へ書き、`RUST_BACKTRACE` を読む（設定されていれば backtrace も書く）。capability を通らない stdio・environment の利用で、payload は redaction なしで出る。目標は §4（`compile` は stdio・environment を呼ばない）、§10 の表（link は stdio を呼ばない）、§11 規則 3（payload・native backtrace は host-only diagnostic hook がある場合だけ渡す。その hook は main に無い）。std の既定の hook のこの挙動は Rust 1.97 の小さな program（`catch_unwind` の中で panic）で確かめた。Tsumugi の compile・link・run を実際に panic させての確認はしていない（panic させる production の入口が無い）。呼びではなく panic の経路なので、名前を照合する ambient の静的検査（[Capability Model仕様](capability-model.md) の逸脱一覧の CAP-AT-27 の行）では拾えない。scheduler の `Engine`（`src/engine.rs`）の経路は `catch_unwind` を持たず panic を host へそのまま伝えるので、本行の範囲は facade の host boundary である。phase1-emb-gate-engine-lifecycle の審査の引き継ぎ（PR #724、https://github.com/kamonabe1927/Tsumugi/pull/724#issuecomment-7564462914 。原則 2・7）。fix スライス fix-host-unwind-panic-stderr で直す（host-only diagnostic hook を足すか、process 全体の hook を host の責任として本文に書くか、lib が hook を差し替えるか〔`set_hook` は process 全体の設定〕は、その設計で決める） | §4・§10・§11 | E6（host boundary の panic 隔離） |
| 目標の節に無い公開 method が、`#[doc(hidden)]` なしで `pub` になっている（main `9a75d0f` の `src/embedding.rs`）。`ExecutionContext::set_script_path`（2834 行。`let _ = path;` だけで何も保持しない。[Capability Model仕様](capability-model.md) 982-983 行の判断で公開 API の互換のために残した。`src/main.rs` 416 行が呼ぶ）と `ExecutionContext::budget_usage`（2839 行）は §6 の `impl ExecutionContext`（`new`・`engine_id`・`clear_user_state`・`is_poisoned` の 4 つ）に無い。同じ種類の accessor として `CompiledScript::retained_source`（870 行。§4 の `impl CompiledScript` に無い）・`EngineId::get`（91 行。§3 の `EngineId` は method を持たない）・`SourceHash::from_bytes`（138 行。§3 の `impl SourceHash` は `as_bytes` だけ）がある（CLI 用の shim の `run_for_cli` などは `#[doc(hidden)]`）。隠すか・消すか・目標に足すかは後続で決める（loop:drift #755 D-194 の Q1=A）。逸脱一覧に載せたのは上の 5 つで、`src/embedding.rs` のほかの `pub` 項目を目標の節と全数で突き合わせてはいない | §3・§4・§6 | 既存の挙動（loop:drift #755 D-194 で確認） |
| `src/embedding.rs` のコードコメント 3 か所が目標の節と食い違う（挙動は目標どおりで、コメントだけが古い。main `9a75d0f`）。(1) 51-53 行の `LanguageRevision` の doc コメントは「仕様文書の擬似コードは執筆時点の `V0_11` を例示する」と書くが、§3 は `V0_19`〜`V0_21`（`CURRENT` = `V0_21`）を示す。(2) 804-805 行の `CompiledScript` の doc コメントは `retain_source=false` のとき「AST と source hash のみ持つ」と書くが、§4.1（案 A: runnable AST を handle に保持しない）と同じ struct の `has_imports` の field のコメント（817-822 行）に反する。(3) 838-839 行の `ast_nodes` の field のコメントは「compile 自体は払わない」と書くが、§4 は compile が parse の後に AST node の fuel を `ExecutionPhase::Compile` で払うとし、`compile_inner` もそう払う（1271-1273 行の `charge_ast_nodes(ast_nodes, ExecutionPhase::Compile)`）。コメントの直しは後続の実装の PR で行う（loop:drift #755 D-195） | §3・§4・§4.1 | 既存のコメント（loop:drift #755 D-195 で確認） |
| CLI（`src/main.rs` の `print_link_error`）は `LinkError::Denied(_)` をすべて「import がありますが module resolver が許可されていません。`--allow-import-root NAME=PATH` で import root を指定してください。」と出し、§5 が分けて書く 2 つの原因（resolver 未 grant と mount 未登録）を見分けない。`--allow-import-root lib=<dir>` で resolver を許可し、script が登録していない `default` の mount を指す `import "m.tsg"` を含むと、tree・`--vm` とも exit 1 でこの文言を出す（resolver は許可されている。`default=<dir>` なら exit 0。main `9a75d0f` で確かめた）。lib の側は 2 つの拒否とも同じ `resolver_absent_denial()` を返す（`src/embedding.rs` の `link_inner` と `normalize_specifier` の `knows_mount` の分岐）ので、今の `Denial` の値だけでは CLI は 2 つを見分けられない。目標は §12 の「linkの`Denied`のCLI診断」の文（exit 1 のまま、文言で 2 つの原因を見分ける）。見分け方（CLI が自分の grant の有無で分けるか、`Denial` に原因を持たせるか）は後続の設計で決め、`print_link_error` の doc コメントの制約（存在 oracle を避けるため、絶対 path と specifier の原文を診断に出さない）は保つ（loop:drift #755 D-196 の Q2=A）。戻り値の種別・exit code は目標どおり | §5・§12 | 既存の挙動（loop:drift #755 D-196 で確認） |
| facade の `Engine::run`・`run_audited` は、terminal のあと request の arguments（評価器・VM の `script_args`）を context に残す。§10 規則 7 は arguments を context へ保存せず terminal 後に破棄するとするが、tree の経路（`src/embedding.rs` の `install_execution_state` で入れ、terminal のあとの `:4166-4167` は capability と host function registry だけを戻す）も VM の経路（`install_vm_execution_state` で入れ、`:3927-3932` は capability だけを空に戻す）も `script_args` を戻さない。次の `run` は arguments を入れ直す。pre-cancel の経路（tree は `:4209`、VM は `:3950` で `Cancelled` を返す）では入れ直さないが、命令を 1 つも実行しないので、どちらの場合も script からは前の arguments を読めない（main `f68e568` のコードを読んで確かめた）。直すスライスは rev-007-exec-state-tree・rev-007-exec-state-vm（[実行予算・協調実行仕様](execution-control.md) §14「placeholder-rev-007 の棚卸しと分割案」の R2。判断役が選択（PR #848）） | §10 | 既存の挙動（placeholder-rev-007 の設計で確認） |
| 1 回の parse が返す構文エラーの件数と、1 件の文言の長さに上限が無い。`Parser::parse`（`src/parser.rs`）は EOF まで error を積み、token を文言へそのまま埋め込む。`CompileDiagnosticCode::TooManyDiagnostics` も無い。既定の上限の 2 MiB の source で、診断が 1,048,576 件、または 1 件の文言が約 71 MB になる（main `a17681d` で計測） | §4 | —（未実装範囲。placeholder-rev-025 で実装する） |

## 1. 目的と規範範囲

本文書は、[ロードマップ](roadmap.md) Phase 1/2のembedding API先行実装を、Rust実装者が追加判断せず最終契約へ接続できる型、所有権、error、CLI mappingまで固定する規範仕様である。次期言語挙動とCLIは[次期意味論・実装決定](semantic-decisions.md)、Phase 3/4の公開budget・state・handle・poll・transactionは[実行予算・協調実行仕様](execution-control.md)、Phase 5/6のaudit schemaとfail-closedは[決定性・実行時監査仕様](determinism-and-audit.md)、security前提は[脅威モデル](threat-model.md)、外部効果の認可は[Capability Model仕様](capability-model.md)に従う。

以下のRustは、compile/link/source identity等のPhase 1/2公開APIと、後続正本から参照するterminal型の擬似コードである。Phase 3/4型を本書で再定義せず、先行実装専用型をpublic stable surfaceへ出さない。同じbuildへ旧型と最終型を併存させない。

## 2. Phase境界

| Phase | 本書と後続正本の境界 |
|---|---|
| 1 | tree規範backend、importなしrootのcompile/link、source identity、構造化terminal channel、runtime/internal error、CLI一本化。execution-controlの最終型を使う内部縦切り |
| 2 | `CapabilitySet`接続、import resolver、`Denied`、`Exited`、host function、safe/legacy profile。capabilityの最終catch規則を使う内部縦切り |
| 3 | [実行予算・協調実行仕様](execution-control.md)の有限`BudgetConfig` / `BudgetUsage`、deadline、実行中cancellation、`create_execution`を完全実装 |
| 4 | 同文書の`ExecutionState`、`ExecutionHandle`、`PollSlice` / `PollResult`、yield/pause、cooperative adapterを完全実装 |
| 5/7 | VM conformance完了後のstable化 |
| 6 | [決定性・実行時監査仕様](determinism-and-audit.md)のaudit sink、canonical event列、fail-closed、usage監査を実装 |

Phase 1/2の内部縦切りでも`ExecutionRequest`は有限`BudgetConfig`を必須とする。meter未接続部分を内部bootstrapとして段階実装できるが、無制限budget、optional usage、`Suspended`、旧poll/resume等を公開契約にしない。Phase 3/4でbreakingな二重APIを追加せず、最終型を完成させる。

同期`run`はcaller threadをterminal outcomeまで占有するconvenience methodである。Tsumugi coreはworker threadを暗黙生成しない。

## 3. 識別子、設定、構築

```rust
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Backend {
    TreeWalk,
    VmExperimental,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum LanguageRevision {
    V0_19,
    V0_20,
    V0_21,
}

impl LanguageRevision {
    pub const CURRENT: Self = Self::V0_21;
    pub const fn as_str(self) -> &'static str; // 例: V0_21 => "0.21"
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct EngineId(u128); // Engineだけが生成

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct SourceId(String);

impl SourceId {
    pub fn new(value: impl Into<String>) -> Result<Self, ConfigError>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct SourceHash([u8; 32]);

impl SourceHash {
    pub const fn as_bytes(&self) -> &[u8; 32];
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ExecutionId(NonZeroU128);

impl ExecutionId {
    pub const fn new(value: NonZeroU128) -> Self;
    pub const fn get(self) -> NonZeroU128;
}

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub backend: Backend,
    pub language_revision: LanguageRevision,
}

impl Default for EngineConfig {
    fn default() -> Self; // TreeWalk + CURRENT
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConfigError {
    EmptyIdentifier { field: &'static str },
    IdentifierTooLong { field: &'static str, max_bytes: u16 },
    IdentifierContainsNul { field: &'static str },
    ExperimentalBackendNotEnabled,
    DuplicateCapability { kind: CapabilityKind },
    DuplicateCallableName { name: String },
    InvalidDescriptor { field: &'static str, code: &'static str },
    InvalidFilesystemPolicy { code: &'static str },
}

pub struct EngineBuilder { /* private */ }

impl EngineBuilder {
    pub fn new() -> Self;
    pub fn config(self, config: EngineConfig) -> Self;
    pub fn allow_experimental_backend(self, allow: bool) -> Self;
    pub fn host_functions(self, registry: HostFunctionRegistry) -> Self;
    pub fn build(self) -> Result<Engine, ConfigError>;
}

pub struct Engine { /* immutable after build */ }

impl Engine {
    pub fn builder() -> EngineBuilder;
    pub fn id(&self) -> EngineId;
    pub fn config(&self) -> &EngineConfig;
}
```

`SourceId::new`は1..=256 UTF-8 bytes、NULなしを受理する。表示用IDであり、hostはsecret pathやcredentialを入れてはならない。`EngineId`はprocess内で一意な非ゼロのu128とし（乱数源を使わない）、永続identityには使わない。この形は loop:drift #352 D-66 の Q1=A（判断役が選択、issue #352）による。理由: engineはambient random sourceへ直接アクセスしない（[決定性・実行時監査仕様](determinism-and-audit.md) §7.1）。本節が求める性質は「process内で衝突しない」「永続identityに使わない」で、乱数でなくても満たせる（[マニフェスト](manifesto.md) 原則5・原則8）。§11 規則2のfault IDも同じである。採らなかった案B（hostが注入する乱数源から生成する）は、本節が求めていない衝突回避のために公開APIとfixスライスを増やし、fault IDが実行ごとに変わって再現性も下がるため採らない。

`VmExperimental`は`allow_experimental_backend(true)`がなければbuild errorである。Phase 1/2内部縦切りではaudit sinkをまだ接続しない。Phase 6統合buildではbuilderへ`audit_sink`を追加し、[決定性・実行時監査仕様](determinism-and-audit.md)どおりsink未指定を`ConfigError::AuditSinkRequired`で拒否し、`AuditFailurePolicy::FailClosed`だけを受理する。同じbuildにsinkなしfallbackやbest-effort policyを併存させない。

`EngineConfig`は上の`backend`・`language_revision`の2 fieldだけを持つ。audit sinkは`EngineConfig`のfieldにせずbuilderだけに置き、監査付き経路の1 sliceあたりのfuel上限（`audit_slice_fuel`）はembedder向けの契約にしない。後者はtestから監査下の実yieldを観測するための内部surfaceで、`audit_budget_for_test`と同じく`#[doc(hidden)]`のtest用の扱いとし、`EngineConfig`の外に置く（`tests/`の統合testが使うので外から呼べる形は保つ。形の細部はfixスライス fix-engine-config-audit-fields の設計で決める）。現在の実装との差は上の逸脱一覧にある。この形は loop:drift #429 D-133 の Q1=A（判断役が選択、issue #429）による。理由: [マニフェスト](manifesto.md) 原則8と優先順位の表「小さく監査可能な中核 ＞ 広範な組み込み機能」に照らし、test用のknobを公開契約に入れない。[実行予算・協調実行仕様](execution-control.md)のテスト専用フックの項は`EngineBuilder::audit_slice_fuel`を「テスト専用の内部 surface」とし、embedder向けの契約として決めた記録は無い。sliceの刻みは原則4の平準化に関わる量で、公開するならexecution-controlのscheduler側の設計として決めるものである。採らなかった案B（§3の目標に2つのfieldを足す）は、test専用のknobを理由なく公開契約に足すので原則8に反しうるうえ、`audit_sink`の置き場所が本節の「builderへ`audit_sink`を追加」と二重になるため採らない。

## 4. Compileとsource identity

```rust
pub struct Source<'a> {
    pub id: SourceId,
    pub text: &'a str,
}

impl<'a> Source<'a> {
    pub fn new(id: SourceId, text: &'a str) -> Self;
}

#[derive(Clone, Debug)]
pub struct CompileOptions {
    pub retain_source: bool,
    pub budget: BudgetConfig,
}

impl Default for CompileOptions {
    fn default() -> Self; // retain_source=false、budget=実行予算・協調実行仕様 §3.1 の既定の上限
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CompileDiagnosticCode {
    Lex,
    Parse,
    AstDepth,
    Backend,
    InternalFault,
    BudgetExceeded(BudgetExceeded),
    TooManyDiagnostics,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompileDiagnostic {
    pub code: CompileDiagnosticCode,
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub safe_message: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompileErrors {
    pub diagnostics: Vec<CompileDiagnostic>, // 常に1件以上、source位置順
}

#[derive(Clone)]
pub struct CompiledScript(Arc<CompiledScriptInner>);

impl CompiledScript {
    pub fn engine_id(&self) -> EngineId;
    pub fn source_id(&self) -> &SourceId;
    pub fn source_hash(&self) -> SourceHash;
    pub fn language_revision(&self) -> LanguageRevision;
    pub fn backend(&self) -> Backend;
}

impl Engine {
    pub fn compile(
        &self,
        source: Source<'_>,
        options: &CompileOptions,
    ) -> Result<CompiledScript, CompileErrors>;
}
```

`compile`はroot sourceだけをlex/parse/backend compileする。import先、filesystem、environment、clock、stdio、host functionを呼ばない。`retain_source=false`ではline mapとdiagnosticに必要なtoken位置以外のsource本文を保持しない。

`compile`はlexの前に`options.budget`でcompile専用の台帳を作り、root sourceの`ceil(bytes / 64)`のfuelと`SingleSourceBytes`・`SourceCount`・`SourceBytes`（[実行予算・協調実行仕様](execution-control.md) §4.1・§5.3）を払い、parseが成功したらAST nodeの1 / nodeのfuelを払う。phaseはどちらも`ExecutionPhase::Compile`（同 §3）で、払う関数・値・順は`link`の台帳がrootに払う分と同じである。sourceの課金で超えたらlex・parseをしない。超過は`CompileDiagnosticCode::BudgetExceeded`の診断1件（`line`・`column`は`None`、`safe_message`はlink・runの超過と同じ文言）の`CompileErrors`で返す。compileの台帳はclockを持たずdeadlineを判定せず、外から取り消されないので、`DeadlineExceeded`・`Cancelled`は返さない。同じbudgetを`compile`・`link`・`run`に渡せば、3つが同じbudgetに対して同じ数え方で判定する。`CompileOptions::default()`のbudgetは実行予算・協調実行仕様 §3.1の既定の上限で、既定でも有限である。

1回のparseが返す構文エラーは、先頭から100件までとする。101件目が起きたらparseをやめ、その行に`CompileDiagnosticCode::TooManyDiagnostics`の診断1件（`safe_message`は`構文エラーが多すぎます (上限: 100)`）を最後に足す。`diagnostics`は最大101件で、ちょうど100件ならこの診断は付かない。構文エラー1件の`safe_message`は1,024 byteまでとし、超える分は文字境界で切る。f-stringの中のerrorは、包む前置きを付けると超えるなら前置きを省き、原因の文言を残す。import先のmoduleの`LinkError::InvalidModule`の`diagnostics`も同じである。2つの値はコンパイル時定数で、設定の入口は設けない（判断役が選択（PR #895）。理由は§14のplaceholder-rev-025実装スライスの決定記録）。

compileの予算は、設計 PR #760 の判断の候補 Q1〜Q3 で判断役が選択（PR #760）した。Q1=A（`CompileOptions`のbudgetとcompileの台帳で止める）: [マニフェスト](manifesto.md) 原則3と[脅威モデル](threat-model.md) §1の用語（「実行」はroot sourceのcompileを含む）に合い、linkの台帳のrootの分と同じ関数・同じ値を払うので、同じbudgetを渡せば同じ数え方で判定される（原則5。§14 fix-link-request-budget-charge の Q2=A（PR #494）と同じ形）。alphaの公開APIの変更で、「目指さないもの」（alphaの完全な後方互換）の範囲である。採らなかった案: B（engine全体のcompileの上限）はexecutionごとのbudgetと別の値で判定し、compileとlink・runが同じbudgetに対して判定する形が崩れる（原則5）。C（compileを予算の外に置く）は非信頼のsourceのlex・parseがどの上限でも止まらないまま残り、原則3に反しうるので選ばない。Q2=A（`Default`を残し§3.1の既定の上限）: 渡し忘れでも有限の上限で止まり（原則3）、変更が小さい（原則8）。採らなかった案: B（`Default`を外し必須にする）は既定が有限なら利得が小さく、`default()`の呼び出しをすべて書き換える。C（`None`は上限なし）は既定の入口が予算を持たず原則3に反しうるので選ばない。Q3=A（`BudgetExceeded(BudgetExceeded)`）: 予算超過を構造化した正式な結果として返し、resource・limit・phase `Compile`をhostが取れる（原則6・原則7）。足す公開itemはvariant 1つ（原則8）。採らなかった案: B（構造を持たないvariant）はどのresourceで止まったかが文言でしか分からない（原則7）。C（`compile`の戻り値の型を変える）は呼び出しとsignatureがすべて変わり、Aで足りる区別に対して変更が大きい（原則8）。scheduler（`src/engine.rs`）の`compile`の扱い（Q4）と会計版（Q5）は[実行予算・協調実行仕様](execution-control.md)のcompile-parse-budget実装スライスの小節に記録した。

`SourceHash`はsourceのUTF-8 bytesそのものに対するSHA-256で、BOM除去、改行変換、Unicode正規化をしない。

### 4.1 実行用 AST の入手方針（案 A採用、案 B却下の記録）

`CompiledScript` と `LinkedScript` は `Send + Sync` 契約（EMB-AT-02）を持つ一方、実行入口（E3 tree backend adapter）は実行スレッド上で runnable な `Program`（AST）を必要とする。現行 AST は `ast::Block = Rc<[Stmt]>`（REV-015 Slice 3 PR-d の永続 continuation）で `!Send`/`!Sync` のため、この 2 つを両立する方針を確定する必要があった。以下は 2026-09-21 の設計判断の記録である。

**採用（案 A）: 実行時に保持 source を再 parse して `Program` を再構築する。**

- `CompiledScript` は identity・`source_hash`・`has_imports`・任意の保持 source だけを持ち、runnable AST を保持しない。実行入口は保持 source を実行スレッド上で `Lexer`→`Parser` で再 parse して `Program` を得る。parse は決定的なので再構築した AST は `source_hash` と必ず一致し、`Evaluator::begin_execution` が root を `Rc<[Stmt]>` フレームへ写した後は `Program` を drop できる。
- 実行するには `retain_source = true` で compile しておく必要がある（保持していない場合は `InternalFailure`）。これは欠点ではなく、原則2「権限・前提はホストが明示的に付与する（ambient を既定にしない）」に沿う明示契約である。
- 評価器・AST の中核に一切触れないため、変更が実行入口スライスに閉じる（原則8「小さく理解可能な中核」）。tree 評価器のホットパスの性能特性（AUD-038/040 でチューニング済み）も不変。

**却下（案 B）: `ast::Block` を `Rc<[Stmt]>` から `Arc<[Stmt]>` へ変え、AST を `Send + Sync` 化して handle に保持する。**

- 変更点自体は小さい（型 alias 1 + `Rc::from` 呼び出し 5 箇所）。AST は `String`/`Expr`/`Block`/`Vec` だけで `Value`/`Rc` を含まないため、`Arc` 化で `Program`/`CompiledScript` は真に `Send + Sync` になり、再 parse も source 保持も不要になる。
- しかし却下した。理由:
  - 実行そのものは `ExecutionContext` が `!Send + !Sync`（第9.1節の stable 契約）で単一スレッドに固定される。`Send + Sync` が必要なのは handle だけで、**AST を跨スレッド共有する能力は思想（単一スレッド実行）が要求していない**。案 B はその不要な能力を中核へ足す（原則8 に反する方向）。
  - tree 評価器はフレームごとに `Block` を clone するホットパスで、`Rc`（非アトミック）→`Arc`（アトミック参照カウント）はわずかに実行コストを増やす。速度は非目標だが「わざわざ遅くする」のは別で、根拠のない性能変更を避ける原則9・計測負債の観点で不利。
  - 「Send な AST が存在する」こと自体が、将来「実行を複数スレッドへ分ければ速い」という原則1（最悪時負荷の制御）・原則5（backend 差を作らない）に反する最適化への誘因・説明負債として中核に residue を残す。
- 将来性の評価: Phase 5（決定性・record/replay）は source を再現の第一級入力として扱うため、案 A の「実行時に source から再構築」は将来像と同じ方向を向く。逆に案 B の「Send な AST」は、`!Send` 実行という確定契約の下では将来も使い道がない。案 B が正当化されるのは Tsumugi が単一スレッド実行の stable 契約を撤回して真の並行 AST 共有へ舵を切る場合だけで、それはマニフェスト原則1・5・「目指さないもの（最大スループット競争）」に照らして現時点では起きない前提の変更であり、実行入口スライスで先取りする話ではない。

したがって、現状でも将来でも案 A を採る。案 B の再検討は、単一スレッド実行契約そのものを見直す意思決定とセットでのみ行う。

## 5. Link、Module graph、link request

```rust
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct ModuleId(String);

impl ModuleId {
    pub fn new(value: impl Into<String>) -> Result<Self, ConfigError>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Debug)]
pub struct ImportNode {
    pub module_id: ModuleId,
    pub source_hash: SourceHash,
    pub imports: Vec<ModuleId>, // source内の出現順
}

#[derive(Clone, Debug)]
pub struct ImportGraph {
    pub root: SourceHash,
    pub root_imports: Vec<ModuleId>, // root source内の出現順
    pub nodes: Vec<ImportNode>, // ModuleId UTF-8 byte列の昇順
    pub graph_hash: SourceHash,
}

#[derive(Clone)]
pub struct LinkedScript(Arc<LinkedScriptInner>);

impl LinkedScript {
    pub fn root(&self) -> &CompiledScript;
    pub fn import_graph(&self) -> &ImportGraph;
    pub fn script_hash(&self) -> SourceHash;
}

#[derive(Clone)]
pub struct LinkRequest {
    // sinkを持つEngineのlinkは、resolverを呼ぶとき、またはimportを拒否するとき（resolver未grant・mount未登録の`Denied`）、
    // この値を`execution_id`にした監査streamを出す。
    // hostが一意に生成し、runの`execution_id`・ほかのlinkの`operation_id`と同じ値にしない（engineは検査しない）。
    pub operation_id: ExecutionId,
    pub capabilities: CapabilitySet,
    pub budget: BudgetConfig,
    pub cancellation: CancellationToken,
}

impl LinkRequest {
    pub fn new(
        operation_id: ExecutionId,
        capabilities: CapabilitySet,
        budget: BudgetConfig,
    ) -> Self;

    // cancellation注入の補助builder（additive）。既定は never-cancel token。
    pub fn with_cancellation(self, token: CancellationToken) -> Self;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LinkError {
    EngineMismatch,
    RevisionMismatch,
    BackendMismatch,
    FeatureUnavailable { feature: &'static str },
    Denied(Denial),
    Resolve(HostError),
    InvalidModule { module: ModuleId, diagnostics: CompileErrors },
    Cycle { chain: Vec<ModuleId> },
    DepthExceeded { limit: u32 },
    BudgetExceeded(BudgetExceeded),
    DeadlineExceeded,
    Cancelled,
    Backend(ExecutionError),
    InternalFailure { fault_id: u128, safe_message: String },
    // sinkを持つEngineのlinkの監査streamが失敗した（journalの拒否・sinkの`Failed`・不正なack・`Pending`）。
    AuditFailed { failure: AuditFailure },
}

impl Engine {
    pub fn link(
        &self,
        script: &CompiledScript,
        request: LinkRequest,
    ) -> Result<LinkedScript, LinkError>;
}
```

`ModuleId::new`は1..=1024 UTF-8 bytes、NULなしを受理する。resolverはcredential、query secret、絶対local pathをIDへ含めてはならない。

`link`はEngine ID、language revision、backendの順に検証し、不一致なら対応する`LinkError`を返してresolverを呼ばない。Phase 2では全importを実行前にresolver capabilityで解決し、**循環・深度・module単体compile・hash**を検証する。static cross-module callable symbol/arityの検証はPhase 2のlink検証に含めず、export/symbolモデルが入る後続Phase（exportモデル導入スライス）へ移す。未解決のcross-module symbolはlinkで静的に落とさず、run時に`RuntimeError`（name error等）へ落ちる。resolver capabilityなしでimportがあればresolver call 0で terminal `Denied`とする（sinkを持つEngineでは、その前に下の拒否のstreamを出し、streamの失敗では`Denied`ではなく`LinkError::AuditFailed`を返す）。`cancellation`は`with_cancellation`で注入し、link開始前のcancelはresolver call 0で`Cancelled`。run中のdynamic importは禁止する。`LinkedScript`はlinkがresolverから読んだmodule sourceを内部に保持し、runはそのsourceからimportを展開する。runはresolver・filesystemからmoduleを読み直さない（[Capability Model仕様](capability-model.md) §10。保持は内部であり、本節の公開型のfieldは増やさない）。同じ`ExecutionContext`で、すでに展開したmoduleと同じ`ModuleId`・違う`source_hash`のmoduleを含む`LinkedScript`をrunすると、runの`Link`フェーズで1文も実行せずに失敗する（後勝ちにしない。同§10）。import 0件でも空graphを持つ。sinkを持つEngineのlinkはresolverを呼ぶとき、またはimportを拒否するとき（resolver未grant・mount未登録の`Denied`）、`LinkRequest.operation_id`を`execution_id`にした独立の監査stream（Started・resolveごとのhost-call triple・拒否したimportのhost-call triple・Terminal）をsinkへ出す（[決定性・実行時監査仕様](determinism-and-audit.md)第8節）。そのstreamの失敗（sinkの`Failed`・`Pending`、journalの拒否）では以降resolverを呼ばず`LinkError::AuditFailed { failure }`を返す。linkのstreamは`Pending`を待たない。`FeatureUnavailable`はPhase 2最終形でも列挙に残すが、import解決がEngine APIへ配線された後はimportを理由に返されない（到達しない保持variant）。

`LinkRequest`はresolverへ渡すoperation ID、capability、[実行予算・協調実行仕様](execution-control.md)の有限`BudgetConfig`、cancellationを所有する。deadlineは`BudgetConfig.deadline`を使い、source/module/import count・bytesを同文書の`BudgetUsage`へ課金する。Phase 1/2のmeter実装を内部縦切りにしても、無制限limitや独立optional deadlineをpublic APIへ置かない。`create_execution`からlinkする場合も同じrequest budget/controlを共有し、別の計数系を作らない。

### 5.1 Hashのbyte-level仕様

全整数はunsigned 64-bit big-endian、文字列は`length || UTF-8 bytes`、hashは生32 bytesでencodeする。domain separatorは末尾NULを含むASCII bytesである。

```text
graph = "TSUMUGI-IMPORT-GRAPH-V1\0"
      || str(language_revision.as_str())
      || root_hash
      || u64(root_imports.len)
      || each root import in source order: str(import_module_id)
      || u64(nodes.len)
      || each node sorted by module_id UTF-8 bytes:
           str(module_id) || source_hash || u64(imports.len)
           || each import in source order: str(import_module_id)

graph_hash = SHA-256(graph)

script = "TSUMUGI-LINKED-SCRIPT-V1\0"
       || str(language_revision.as_str())
       || root_hash || graph_hash
script_hash = SHA-256(script)
```

同一`ModuleId`が異なるsource hashで2回解決された場合は`LinkError::Resolve`で拒否し、後勝ちにしない。

## 6. Execution request、budget、context

`BudgetConfig`、`BudgetUsage`、`BudgetExceeded`、`BudgetResource`、`ExecutionRequest`のfieldとconstructorは[実行予算・協調実行仕様](execution-control.md)第3節を唯一の正本とする。`ExecutionRequest`は`execution_id`、frozen `CapabilitySet`、script引数snapshot、有限`BudgetConfig`、`CancellationToken`を所有する。独立したoptional deadline、無制限sentinel、未計測fieldを`Option`で表すusage型を定義しない。

```rust
pub struct ExecutionContext { /* private, !Send, !Sync */ }

impl ExecutionContext {
    pub fn new(engine: &Engine) -> Self;
    pub fn engine_id(&self) -> EngineId;
    pub fn clear_user_state(&mut self) -> Result<(), ContextError>;
    pub fn is_poisoned(&self) -> bool;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ContextError {
    Busy,
    Poisoned,
}
```

`ExecutionRequest.arguments`はbinary名、script path、CLI flagを含まないscript引数のUTF-8 snapshotである。run中にprocess argvを再読しない。全executionは作成時から有限budgetを持ち、使用量は全fieldが明示値を持つ`BudgetUsage`で返す。Phase 1/2の内部縦切りで未接続meterがあっても、optional usageや無制限APIを公開せず、Phase 3完了までproduction保証を主張しない。

## 7. Cancellation

```rust
#[derive(Clone, Debug)]
pub struct CancellationToken(Arc<CancellationState>); // Send + Sync

impl CancellationToken {
    pub fn new() -> Self;
    pub fn cancel(&self) -> bool; // 最初のfalse→trueだけtrue
    pub fn is_cancelled(&self) -> bool;
}

impl Default for CancellationToken {
    fn default() -> Self; // new()
}
```

`cancel()`はrequestでありthreadをkillしない。link開始前のcancelはresolver call 0で`LinkError::Cancelled`。execution作成後の確認点とraceは[実行予算・協調実行仕様](execution-control.md)第8節に従い、最初の`poll`でscript命令、callback、OS操作より前に確認する。loop中、bulk chunk間、adapter待機、host call前後、commit前でも確認し、terminal `Cancelled`はscript catch不可で全language-stateをrollbackする。同tokenを複数requestへ渡した場合、一度のcancelで全該当requestがcancel対象になる。

## 8. Runtime errorとterminal outcome

runtime errorのkind、canonical message、line、trace、評価順、catch可否は[次期意味論・実装決定](semantic-decisions.md)第3節の`ErrorKind` inventoryを唯一の正本とする。backendごとの縮小enumやmessage推測を作らない。

```rust
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TraceFrame {
    pub function: String,
    pub line: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExecutionError {
    pub code: ErrorKind,
    pub safe_message: String,
    pub line: Option<u32>,
    pub trace: Vec<TraceFrame>,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct HostErrorCode(String);

impl HostErrorCode {
    pub fn new(value: impl Into<String>) -> Result<Self, ConfigError>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostError {
    pub code: HostErrorCode,
    pub safe_message: String,
    pub retryable: bool,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum ExecutionOutcome {
    Completed { value: Value, usage: BudgetUsage },
    Exited { code: u8, usage: BudgetUsage },
    Denied { denial: Denial, usage: BudgetUsage },
    LinkError { error: LinkError, usage: BudgetUsage },
    RuntimeError { error: ExecutionError, usage: BudgetUsage },
    HostError { error: HostError, usage: BudgetUsage },
    BudgetExceeded { failure: BudgetExceeded, usage: BudgetUsage },
    DeadlineExceeded { deadline: MonotonicInstant, usage: BudgetUsage },
    Cancelled { usage: BudgetUsage },
    AuditFailure { error: AuditFailure, usage: BudgetUsage },
    InternalFailure { fault_id: u128, safe_message: String, usage: BudgetUsage },
    RecordFailure { error: RecordFailure, usage: BudgetUsage },
    ReplayMismatch { error: ReplayMismatch, usage: BudgetUsage },
}
```

`HostErrorCode::new`はASCII lowercase `[a-z][a-z0-9_.-]{0,63}`だけを受理する。空文字列は`ConfigError::EmptyIdentifier`、64 bytesを超えるものは`ConfigError::IdentifierTooLong`、NULを含まない文字種の違反（例: `"A"`・`"1a"`）は`ConfigError::InvalidDescriptor { field: "host_error_code", code: "invalid_identifier" }`を返す（§3）。文字種の違反に`InvalidDescriptor`を返すことは loop:drift #352 D-68 の Q1=A（判断役が選択、issue #352）による。理由: NULを含まない入力に`IdentifierContainsNul`を返すと失敗の理由が観測した事実と合わない（[マニフェスト](manifesto.md) 原則5・原則6）。`InvalidDescriptor`はhost function名の文字種の違反（`code: "invalid_identifier"`）にすでに使われ、`field`・`code`で機械可読に区別でき、公開enumにvariantを足さずに済む（原則8）。採らなかった案B（新しいvariantを足す）は、公開APIを広げ、同じ種類の誤りの返し方が2通りになるため採らない。`safe_message`、`Debug`、`Display`へsecret、absolute path、native backtrace、panic payloadを入れない。

v1の`Completed.value`は`Value::Null`。top-level返値を将来追加してもvariantは変えない。

### 8.1 script catch可否

| 事象 | script内catch | terminal outcome / Phase |
|---|---|---|
| 型、index、name、argument等の通常runtime error | 可 | 未捕捉時`RuntimeError` / Phase 1 |
| script操作中のcapability denial | 可 | canonical `capability` / `sandbox` error。未捕捉時`RuntimeError` / Phase 2 |
| script操作中のsanitized adapter/host function failure | 可 | canonical `host` error。未捕捉時`RuntimeError` / Phase 2 |
| link/import等、script handler開始前のcapability denial | 不可 | `Denied` / Phase 2 |
| link/import等、script handler開始前のhost failure | 不可 | `HostError` / Phase 2 |
| fuel/heap/I/O/source budget | 不可 | `BudgetExceeded` / Phase 3 |
| deadline | 不可 | `DeadlineExceeded` / Phase 3 |
| cancellation | 不可 | `Cancelled` / Phase 3 |
| `exit(code)` | 不可 | grantあり`Exited` / Phase 2。grantなしはcatch可能capability error |
| engine/host callback panic | 不可 | `InternalFailure` / Phase 1/2 |
| audit/record/replay control failure | 不可 | 対応するterminal outcome / Phase 6 |

capability/host errorをcatch可能にしても、denyは対象adapter/OS/callbackより前に成立し、catchによる権限取得はできない。budget、deadline、cancel、audit/internal/record/replay failure、valid `exit`をcatch可能なscript errorへ変換してはならない。`exit`は整数1個または省略時0、0..=255だけを受理する。範囲外・型不一致はcatch可能な`RuntimeError`で、libraryは`std::process::exit`を呼ばない。`Denied` / `HostError` terminalはscript handlerが存在しないlink/control-plane channelに限定する。

## 9. Handle、lifetime、Send/Sync、再利用

`ExecutionState`、`ExecutionHandle`、`PollSlice`、`PollResult`、`HandleError`、`Engine::create_execution` / `start`、`poll` / `pause` / `resume` / `set_waker` / `usage` / `outcome`の最終公開定義は[実行予算・協調実行仕様](execution-control.md)第9節を唯一の正本とする。本書では`Ready/Running/Suspended`等の別stateや`run()`をhandle固有の唯一drive APIとして再定義しない。同期`Engine::run`は、同文書のstate machineをterminalまでpollする制約付きconvenience methodである。

```rust
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StartError {
    EngineMismatch,
    RevisionMismatch,
    ContextBusy,
    ContextPoisoned,
    InvalidRequest { field: &'static str, code: &'static str },
    Backpressure { active: usize, queued: usize, limit: usize },
    ConcurrentRunRequiresPolling,
    AuditUnavailable,
    InternalFailure { fault_id: u128, safe_message: String },
}
```

開始前のAPI/config mismatchだけが`StartError`、handle作成後は全て`PollResult`と保存済み`ExecutionOutcome`である。`start(&LinkedScript, ...)`はLinkedから、`create_execution(&CompiledScript, ...)`はCreatedから開始する。

| 型 | Clone | Send | Sync | 契約 |
|---|---:|---:|---:|---|
| `Engine` | `Arc`で共有 | yes | yes | build後immutable |
| `CompiledScript` | shallow | yes | yes | 同engine/revision/backendで再利用可 |
| `LinkedScript` | shallow | yes | yes | immutable graphを再利用可 |
| `ExecutionContext` | no | **no** | **no** | 作成threadのみ、同時実行不可 |
| `ExecutionRequest` | yes | yes | yes | create/startでhandleへmove、finite budgetを所有 |
| `ExecutionHandle` | no | no | no | 作成threadでpoll |
| `CancellationToken` | yes | yes | yes | 任意threadからcancel可 |
| `ExecutionWaker` | yes | yes | yes | 別threadはwakeだけ可能 |

`ExecutionContext`の`!Send + !Sync`はstable契約である。Phase 2同期adapterはcaller thread上で有限時間に`Ready`相当の結果を返す。Phase 4 cooperative adapterだけが`Pending` ticketを返し、別threadはresult格納とwakeだけを行う。同期callbackを暗黙worker threadへ移さない。同じcontext/handleへの再入は許さず`InternalFailure`とする。audit sink callbackの中から同じ`Engine`の入口を呼ぶ再入も許さない。`run`は`ExecutionOutcome::InternalFailure`、`compile`は`CompileDiagnosticCode::InternalFault`の診断1件の`CompileErrors`、`link`は`LinkError::InternalFailure`で、何も実行せずに拒否する。この拒否は実行を始める前に返すもので、渡されたcontextを変えずpoisonもしない（第10節規則4のpoisonは実行したexecutionのterminalに対するもので、この拒否には適用しない）。対象の入口の全体（REPL用の内部入口と監査付き入口を含む）、外側のexecutionの扱い、入れ子のcallbackは[決定性・実行時監査仕様](determinism-and-audit.md)第10節を正本とする。

## 10. 境界、状態遷移、transaction

| 段階 | 許可 | 禁止 | 失敗channel |
|---|---|---|---|
| compile | root lex/parse/backend compile/hash | import、OS、host callback | `CompileErrors` |
| Created/link | resolver import、module単体compile、cycle/depth/hash、source budget（static cross-module symbol/arityはPhase 2外・後続Phase） | script命令、runtime FS、stdio、clock | `ExecutionOutcome`またはpre-handle `LinkError`（sinkを持つEngineのlinkの監査失敗は`LinkError::AuditFailed`） |
| start/create | engine/context/request整合、finite budget検証、capability freeze、admission | script命令、host callback | `StartError` |
| poll/run | control確認後にscript、capability、host callback、audit | process exit、ambient access、runtime import | `PollResult` / `ExecutionOutcome` |

状態遷移は[実行予算・協調実行仕様](execution-control.md)第9節の`Created → Linked → Ready → Running → Yielded/Paused/Terminal`だけを使う。`poll`だけがsemantic workを進め、`resume()`はPausedを保存済みstateへ戻すだけで、実作業は次の`poll(PollSlice)`が行う。terminal outcomeは1回だけ保存し、terminal後にscriptを再実行しない。

規則:

1. handle作成前のmismatch/backpressureだけを`StartError`にし、作成後のlink/control/runtime結果はterminal `ExecutionOutcome`にする。
2. nonterminal handleのdropはcancelをlinearizeし、pending host callを`Detached`で閉じ、全language-stateをrollbackし、fail-closed audit journalへ最後の`Terminal(Cancelled)`をappendする。dropはblocking I/Oやpanicを行わない。
3. unwind中も内部frame/handlerをtop-levelへ復元し、再unwindしない。
4. `InternalFailure`だけcontextをpoisonする。他terminal後はrollback/commit完了後に再利用できる。
5. AUD-024は全executionに適用する。`Completed` / `Exited`だけが全language-stateをcommitし、catch済みerror後に最終`Completed` / `Exited`ならcatch前後をcommitする。それ以外のterminalはexecution開始時点までbinding、cell、List/Dict、function、module marker等をrollbackする。
6. stdout、filesystem、network、database、process、host function等の完了済み外部効果はrollbackしない。最終`AuditEvent::Terminal`は`context_committed`と`host_effects_may_remain`で結果を表す。
7. capability、arguments、environment、stdio、tokenはcontextへ保存せずterminal後に破棄する。scriptがglobalへ保存した通常Valueが次executionへ残るのは、保存したexecutionが`Completed` / `Exited`でcommitした場合だけである。

## 11. Host panic、abort、exit

1. lexer/parser/linker/backend/host function、audit sink callback（`AuditSink::submit`）のunwind panicを各host boundaryで`catch_unwind(AssertUnwindSafe(...))`する。audit sink callbackのpanicは、そのcallbackを呼んだ入口（linkの監査stream、run系の監査付き経路）の中で捕捉し、入口の外へunwindさせない。規則2の写像では監査の失敗（`LinkError::AuditFailed` / `AuditFailure`）ではなく各入口の`InternalFailure`に写す（[決定性・実行時監査仕様](determinism-and-audit.md) §10。issue #787）。現在の実装との差は上の逸脱一覧にある。
2. compile panicは`CompileDiagnosticCode::InternalFault`、link/start panicはそれぞれ`LinkError::InternalFailure` / `StartError::InternalFailure`、handle作成後のrun/poll panicはterminal `ExecutionOutcome::InternalFailure`とし、process内で一意な非ゼロのfault ID（乱数源を使わない。§3の`EngineId`と同じ、loop:drift #352 D-66 Q1=A）を付ける。panic以外では、audit sink callbackからの同じEngineへの再入の拒否（第9節）にも`CompileDiagnosticCode::InternalFault` / `LinkError::InternalFailure` / `ExecutionOutcome::InternalFailure`を使う。budgetの予約がsettleされずに落ちた場合（[実行予算・協調実行仕様](execution-control.md) §7 規則7）も、compile・link・runのそれぞれで同じ3つを使い、fault IDを付ける（判断役が選択（PR #822）、Q2=A・Q4=A）。
3. panic payload/native backtraceはpublic errorへ含めず、host-only diagnostic hookがある場合だけ渡す。
4. `panic=abort`、OOM、stack overflow abort、FFI UB、callback内process exit/abortは捕捉不能。[脅威モデル](threat-model.md)どおり別process隔離が最終防御である。
5. 公式host function/adapterはpanic、abort、process exitを行ってはならない。
6. Tsumugi 自身の crate（lib、CLI adapter の `src/main.rs`、開発用ツールの `src/bin/`）の production コード（`#[cfg(test)]` の付いたコードを除く）は `unsafe` を使わない。各 crate root に `#![cfg_attr(not(test), forbid(unsafe_code))]` を置き、`unsafe` が入れば `cargo build`・`cargo test` が失敗するようにする。規則 4 の「FFI UB」のうち Tsumugi 自身が持ち込む分をこの規則で閉じる。依存 crate の中の `unsafe` は [脅威モデル](threat-model.md) TM-012 のとおり host 責任で、この規則の対象外である（issue #543）。

## 12. CLI adapter

CLIはroot file/stdin読込み、UTF-8検証、profile/capability構築、legacy budget環境変数（`TSUMUGI_MAX_*`）のadapter（[実行予算・協調実行仕様](execution-control.md) §13）、Engine API、outcome→OS code変換だけを行う。parser/compiler/evaluator/VMを直接呼ばない。REPLのparse診断（EOFで入力が完結しないときを含む）も`Engine::compile`の`CompileErrors`から出す。入力の継続判定のトークン走査を例外として許すかは fixスライス fix-cli-repl-compile-diagnostics の設計で決める。現在の実装との差は上の逸脱一覧にある。この扱いは loop:drift #429 D-134 の Q1=A（判断役が選択、issue #429）による。理由: 本節の境界（CLIはEngine APIのadapterに徹する）は診断・source identity・課金の経路を1本に保つためのもので（[マニフェスト](manifesto.md) 原則5・原則8）、`Engine::compile`が同じlex/parseを既に行うのでそこへ寄せればparse診断の経路が1本になる。本書冒頭の loop:drift #263・#282 の決定どおり、目標を実装に合わせて後退させず差を逸脱一覧に載せる。採らなかった案B（実行を伴わない入力の完結判定に限ってlexerを使ってよいと本節に書く）は、目標の境界へ例外を足して実装に合わせる形で#263・#282の決定と逆向きになり、EOFの診断の`Parser`直接呼び出しはBでも逸脱として残るため採らない。唯一の文法は[次期意味論・実装決定](semantic-decisions.md)第6節である。

```text
tsumugi [OPTIONS] [SCRIPT [ARGS...]]
```

- OPTIONSには`--vm`、`--profile safe|legacy`、capability option、`--help`、`--version`、`--`だけを置く。`--backend`は定義しない。
- option解析中の最初のpositionalをSCRIPTとし、それ以後は`--vm`、`--help`、`--`、未知option風tokenを含め一切再解釈せず、`ExecutionRequest.arguments`へ順序どおり渡す。
- `-`はstdin script、scriptなしと`tsumugi --`はREPLである。
- `args()`はbinary名、script path、CLI flagを含めない。
- 非UTF-8、unknown option、option値欠落、profile/capability usage errorはscript開始前にstderrへ診断しexit 1とする。help/versionだけstdout・0である。
- profile/capability optionの値検証とgrant構築は[Capability Model仕様](capability-model.md)第14節に従う。safe profileのstdout既定はbuilderによる明示`Stdout` grantでありambient accessではない。
- **capability注入経路**: CLIはprofileから組んだfrozen `CapabilitySet`を、tree・VMのfile/stdinとREPLのすべてでEngine API（`ExecutionRequest::with_capabilities`、link時は`LinkRequest.capabilities`）へ注入する。`--allow-import-root`が`module_resolver`をgrantする。REPLはsessionで1つの`ExecutionContext`を再利用し、各submissionの`ExecutionRequest`へ同じfrozen setを載せ、`clear_user_state`やcapability clearを呼ばずに持ち越す。現在の実装との差は上の逸脱一覧にある。
  - **REPLのimport解決**: REPL（tree・VM）もfile/stdinと同じく、各submissionをlink時のEngine resolver gateに通し、runはそのlinkが確かめたgraphから展開する。`module_resolver`が未grantでimportを含むsubmissionはterminal `Denied`とし、下の結果表のとおり表示して次の入力へ進む（[Capability Model仕様](capability-model.md) §10、issue #327 Q1=A）。現在の迂回の正本は同仕様の逸脱一覧のREPLのimportの行である。この箇条を目標の文だけにし、現状を逸脱一覧への参照にすることは loop:drift #352 D-60 の Q1=A（判断役が選択、issue #352）による。理由: [マニフェスト](manifesto.md) 原則2と優先順位の表「明示的なcapability ＞ ambient authorityによる利便性」、[ドキュメント運用ガイド](documentation-guide.md)「逸脱一覧の持ち方」（本文は目標、現状は逸脱一覧だけ）。採らなかった案B（現状の記述と目標の追記を残し、本書の逸脱一覧にもREPLの行を足す）は、目標の章に迂回を規範の形で書いた記述が残り、同じ状態を2つの逸脱一覧に持つことになるため採らない。
  - **REPLのbudget**: REPLの各submissionは1 executionであり、そのsubmissionの`ExecutionRequest`が所有する有限budgetで実行する（§6、[実行予算・協調実行仕様](execution-control.md) §3・§13）。submissionをまたいで引き継ぐのはcontextだけである。この規則は loop:drift #352 D-67 の Q1=A（判断役が選択、issue #352）による。理由: §6は全executionが作成時から有限budgetを持ち`ExecutionRequest`がそれを所有すると定め、REPLを例外とする規定は目標に無い。[マニフェスト](manifesto.md) 原則3（スクリプトが消費できる資源をホストが制御できる）に照らし、目標を実装に合わせて後退させない。累積の扱いは fix スライス fix-repl-submission-budget の設計で決める。採らなかった案B（session累積を目標の規則として書く）は、2回目以降のsubmissionでhostが渡したbudgetを使わない挙動を目標にし、原則3に反しうるため採らない。

| 結果 | file/stdin mode | REPL |
|---|---:|---|
| `Completed` | 0 | 次入力へ |
| `Exited { code, .. }` | code | session終了、codeを返す |
| `RuntimeError` / `Denied` / `LinkError` / `HostError` / `BudgetExceeded` / `DeadlineExceeded` | 1 | 表示し次入力へ |
| `Cancelled` | 130 | 現在入力だけcancelしpromptへ戻る |
| `AuditFailure` / `InternalFailure` / `RecordFailure` / `ReplayMismatch` | 70 | session終了、context破棄 |
| CLI usage / UTF-8 / file / stdin read error | 1 | 該当なし |
| compile error | 1 | REPL chunkなら表示し次入力へ |

**linkの`Denied`のCLI診断**: CLIはlinkの`Denied`（§5）を表示するとき、resolver未grant（`--allow-import-root`を与えていない）とmount未登録（resolverはgrantしたが、importが登録していないmountを指す）を見分ける文言にし、それぞれに当たる直し方を案内する。exit codeは上の表のとおり1、REPLでは表示して次入力へ進む。診断には絶対pathとimport specifierの原文を出さない（存在oracleを避ける。[脅威モデル](threat-model.md) TM-004・TM-023）。見分け方（CLIが自分の組んだgrantの有無で分けるか、ほかの方法か）は後続の設計で決め、本節は決めない。現在の実装との差は上の逸脱一覧にある。この目標は loop:drift #755 D-196 の Q2=A（判断役が選択、issue #755）と、それを本節に置くことにした Q1=A（判断役が選択（PR #825））による。理由: [マニフェスト](manifesto.md) 原則6（失敗を観測可能な形で扱う）・原則9と優先順位の表「構造化された停止・失敗」。今の文言はresolverをgrantした利用者にも`--allow-import-root`を足すよう案内し、当たらない直し方を示す。Q2=Aは文言を見分ける形にする変更を選んでおり、その目標を本文に置けば、逸脱一覧は目標との差だけを持つ（[ドキュメント運用ガイド](documentation-guide.md)「逸脱一覧の持ち方」）。採らなかった案B（本文に目標を置かず、逸脱一覧の行を「目標は後続の設計で足す」の形にする）は、Q2=Aがすでに選んだ「見分ける」という内容が本文のどこにも無いまま、目標との差でない行が逸脱一覧に残るため採らない（後続で決めるのは見分け方であって、見分けること自体ではない）。

`tree`が既定・規範backend。`--vm`はexperimental VMを選択しwarningを要求する。VMも`Engine::compile`と同じexecution-control APIを通り、conformance完了まで別のstable backend名や`--backend` optionを公開しない。

## 13. 既存API移行

現行`Engine::new()`、`compile(&str)`、`execute(...)`、引数なし`ExecutionContext::new()`はalpha APIである。

### Release N-1

1. 最終型を追加する。名前衝突methodは一時的に`compile_v1`、`link_v1`、`run_v1`で提供する。
2. 旧APIへ`#[deprecated]`。
3. 旧wrapperはambient権限を付与しない。外部効果は`Denied`とし新APIへの移行を示す。
4. crate rootから新型をre-export。low-level moduleはstable surface外と明記する。

### Release N

1. breaking alpha releaseとして旧methodを削除し、本書の`compile/link/start/run`へ改名する。
2. `ExecutionContext::new(&Engine)`だけを残す。
3. CLI tree/VM両経路を新APIへ統一する。
4. 旧`TsumugiError`は内部型として残せるがterminal APIから返さない。

compatibility shimもprocess exitやambient accessを復活させず、script操作中のcapability/host errorをcatch可能とするcanonical契約と、link/control-planeのterminal契約を変更してはならない。

### 13.1 alpha 期間に受容した公開 API の破壊的変更

alpha（後方互換無保証）の間に、crate root（`src/lib.rs`）の公開型の形、または公開 API の受理条件・振る舞いを変える破壊的変更を受容したときは、この表に 1 行で記録する。
受容の条件は「この表に記録すること」であり、ロードマップには書かない（ロードマップは今後の予定だけを持ち、完了の履歴を持たない。
[ドキュメント運用ガイド](documentation-guide.md)「ロードマップと spec の責務分離」）。設計の理由は各行の「設計の記録」の節が持つ。
CHANGELOG は置いていないので、公開 API の変更の記録は公開 API の正本であるこの仕様にまとめる。

| 変更 | 壊れるもの | `language_revision` | 設計の記録 |
|---|---|---|---|
| `YieldReason::AuditBackpressure` と `AuditFailure::BackpressureDeadline` の追加（B-1） | 公開 enum を網羅的に `match` する外部コード | bump なし（既存 tag 5/6・既存 `AuditYieldReason::AuditBackpressure`） | [決定性・実行時監査仕様](determinism-and-audit.md) の A-1 実装スライスの「`AuditBackpressure`-yield 配線（§10/§10.2、B-1、実装済み）」の項 |
| 簡略 `AuditPayloadField` の撤去と `AuditPayload.fields` の §9.1 の `BTreeMap<String, AuditField>` への差し替え（R-1a） | `AuditPayload`・`AuditPayloadField` に依存する外部コード | bump なし（CBOR tag 表・charge table・script 観測値は不変） | [決定性・実行時監査仕様](determinism-and-audit.md) の R-1 実装スライス |
| 公開関数 `tsumugi::audit::estimate_encoded_bytes`（`pub mod audit` 経由で crate root の `pub use` には無い）の削除（audit-strict-cbor-c2）。journal・audit drain queue の byte 計測は §9.2 の encoder の実 encode 長に差し替え、naive 推定の関数は残さない | `tsumugi::audit::estimate_encoded_bytes` を呼ぶ外部コード | bump なし（CBOR tag 表・charge table・script 観測値は不変） | [決定性・実行時監査仕様](determinism-and-audit.md) の audit-strict-cbor-c2 実装スライス（判断 Q5=A） |
| 公開関数 `tsumugi::builtin_core::host_call_triple`（`pub mod builtin_core` 経由で crate root の `pub use` には無い）の削除（audit-strict-cbor-c3）。`original_bytes` と Path の HMAC 入力を借用した値で測るため、requested path・本文を引数から受け取る `pub(crate)` の `host_call_triple_with_bodies` / `fs_host_call_triple` に一本化し、payload の組み立てを公開面に残さない | `tsumugi::builtin_core::host_call_triple` を呼ぶ外部コード | bump なし（CBOR tag 表・charge table・script 観測値は不変） | [決定性・実行時監査仕様](determinism-and-audit.md) の audit-strict-cbor-c3 実装スライス（判断 Q8=A） |
| `ConfigError::AuditSinkRequired` の追加と、sink 無しの `EngineBuilder::build` の拒否（audit-sink-required） | `audit_sink` を設定せずに build する外部コード（実行時に `Err`）と、`with_execution_id` を設定しない request で `Engine::run`・`run_audited` を呼ぶ外部コード（`InternalFailure`、context は poison） | bump なし | [決定性・実行時監査仕様](determinism-and-audit.md) の audit-sink-required 実装スライス |
| `LinkError::AuditFailed { failure }` の追加と、sink を持つ Engine の `link` が sink の失敗（`Failed`・`Pending`・不正な ack・journal の拒否）で `Err` を返すこと、`LinkRequest.operation_id` の一意性の約束（run の `execution_id`・ほかの link の `operation_id` と同じ値にしない。audit-import-resolver-scope） | `LinkError` を表示や分岐に使う外部コードと、link と run に同じ id を渡す外部の host（同じ `execution_id` の stream が 2 本 sink に届く） | bump なし | [決定性・実行時監査仕様](determinism-and-audit.md) の audit-import-resolver-scope 実装スライス |
| sink を持つ Engine の `link` が import の拒否（resolver 未 grant・mount 未登録の `Denied`）でも stream を出し、sink の失敗（`Failed`・`Pending`・journal の拒否）で `Denied` ではなく `LinkError::AuditFailed` を返すこと（audit-import-resolver-deny） | 拒否された link の `LinkError::Denied` を分岐に使い、`Ack` 以外を返しうる sink を設定した外部の host | bump なし | [決定性・実行時監査仕様](determinism-and-audit.md) の audit-import-resolver-deny 実装スライス |
| sink を持つ Engine の `link` で resolver・`ModuleSource` が panic したとき、`Terminal` の前に triple 1 組を sink へ送り、その triple の監査の失敗（`max_events` などの予算の超過を含む）では `InternalFailure` ではなく `LinkError::AuditFailed` を返すこと（audit-link-panic-triple） | resolver の panic を `LinkError::InternalFailure` で見分け、監査の予算を小さくした、または `Ack` 以外を返しうる sink を設定した外部の host | bump なし | [決定性・実行時監査仕様](determinism-and-audit.md) の audit-link-panic-triple 実装スライス |
| scheduler の `ExecutionOutcome` への `AuditFailure { error }` の追加と、`StartError` への `InvalidRequest { field, code }`・`AuditUnavailable`・`InternalFailure { fault_id, safe_message }` の追加（audit-handle-path-sink）。返すのは `Engine::with_audit_sink` で作った Engine だけで、sink の無い Engine の挙動は変わらない | 公開 enum（crate root の `ExecutionOutcome`・`StartError`）を網羅的に `match` する外部コード | bump なし | [決定性・実行時監査仕様](determinism-and-audit.md) の audit-handle-path-sink 実装スライス |
| `BudgetLedger` の公開メソッド `reserve_all`・`commit(resource, reserved, actual)`・`refund(resource, reserved)`（`pub mod budget` 経由で crate root の `pub use` には無い）を、台帳を `&mut` で借りる guard `budget::Reservation` を返す `reserve` と、その `commit_all`・`commit(&[u64])`・`refund`・`mark_started`・`limits` に置き換え、`budget::InternalFailure` に variant `UnsettledReservation` を足す（budget-reservation-settle）。未 settle の drop と予約を超える `commit` は台帳に印を付け、`ControlStop::InternalFailure(UnsettledReservation)` は `ErrorKind::InternalControl` へ写り、facade の run は `ExecutionOutcome::InternalFailure`、link は `LinkError::InternalFailure`、compile は `CompileDiagnosticCode::InternalFault` になる | `BudgetLedger::reserve_all`・`commit`・`refund` を呼ぶ外部コードと、`InternalFailure` を網羅的に `match` する外部コード | bump なし（課金の量・順序・script 観測値は不変。`fuel_accounting_revision` も上げない） | [実行予算・協調実行仕様](execution-control.md) の budget-reservation-settle 実装スライス（判断 Q1=A〜Q4=A） |
| `Engine::run`・`run_audited` が、`ExecutionStarted` に `Pending` を返す sink で、すぐ `AuditFailed`（`AuditFailure::Sink`）で戻る代わりに、ack・cancel・deadline・再送の上限のどれかまで呼び出しの中で待つこと（ack を得れば実行を続け、cancel・deadline・再送の上限で終われば `failure` は `BackpressureDeadline`）。`Pending` の `Yielded`/`Resumed(AuditBackpressure)` の組が 1 回の配送につき高々 1 組になること。cancel・deadline が立っていても、届いている ack があれば `AuditFailed` でなく本来の結果を返すこと（audit-facade-backpressure-pair。公開型は変わらない） | `Pending` を返しうる sink を設定し、Started の `Pending` ですぐ戻ることや `failure` の値、組の数、cancel・deadline のときの `AuditFailed` を前提にした外部の host | bump なし | [決定性・実行時監査仕様](determinism-and-audit.md) の audit-facade-backpressure-pair 実装スライス |

この節は loop:drift #318 の D-22 で足した。受容の記録を roadmap でなく spec に置くこと（Q1=A）は判断役が選択（issue #318）した。
理由: ロードマップは「完了の履歴」を持たないと運用ガイドが定めており、破壊的変更を受容した設計判断はマニフェスト原則 9（動機・保証・
トレードオフの文書化）のとおり spec が持つ。置き場所に CHANGELOG でなくこの節を選んだのは設計役で、CHANGELOG が無く、
公開 API の移行（本章）と同じ文書にあれば利用者が 1 か所で読めるためである。

## 14. 実装slice

各スライス小節はそのスライスを実装した時点の記録であり、書き換えない。現在の逸脱・未実装範囲は冒頭の逸脱一覧を見ること。

| Slice | Phase | 内容 | 完了条件 |
|---|---:|---|---|
| E1 | 1 | ID/config/error/outcome/EngineBuilder | constructor、default、secret-free Debug |
| E2 | 1 | CompiledScript、importなしLinkedScript、source/root hash | byte-level hash、source非保持default |
| E3 | 1 | tree backend adapter | 既存tree意味論、CLI同一入口 |
| E4 | 1/3 | Context/Handle cleanupとtransaction journalの縦切り | 再利用、poison、drop、全language-state rollback |
| E5 | 1 | Completed/Runtime/Internal/Cancelled(pre-run) channel | process継続、catch規則 |
| E6 | 1 | compile/link/run panic隔離 | unwind test、fault ID |
| E7 | 2 | capability/import graph/Denied/Exited/HostError/host function接続 | capability Phase 2基準 |
| E8a | 1 | CLIがEngine APIだけを通る入口統合、基本引数転送（🟡 tree file/stdinはimportの有無を問わずEngine API経由で完了〔importはC6/E7〕。tree REPLもE7でEngine API統合済み〔`compile`→`link`→`run_for_repl`。importはsubmissionごとのlinkのgraphから展開〕。VM file/stdinのimport gateは統合済み〔E9の一片。link層resolver gate経由〕、VM backend adapter本体はE9残） | EMB-AT-15/16/17のPhase 1範囲、AUD-018 |
| E8b | 2 | capability profile/options、safe/legacy移行（✅ 完了。profile/options 配線は C9/C10/E7/E11 で統合済み。migration warning は[capability model](capability-model.md) §14.4 の N-1 スキップ・safe 既定採択により正式に descope（不実装）。EMB-AT-10/11 は profile 経由 subprocess test で固定済み——第16節 Phase 2 参照） | EMB-AT-10/11/16、CAP-AT-23〜26（migration warning は descope——§14.4 参照） |
| E9 | 5/7 | VM experimental adapter/conformance（🟡 VM file/stdinのimport・resolver gateはEngine resolver〔`compile`→`link`、`module_resolver` capability〕経由へ統合済み。残りはadapter/conformance〔charge parity・StableError・FunctionId・transaction 他〕とstable化） | 同API、差分0でstable化 |
| E10 | N-1/N | deprecation/migration | compile test |
| E11 | 3 | budget/deadline/runtime cancel（🟡 tree範囲で実装。`EngineConfig.budget`で有限`BudgetConfig`、`ExecutionRequest::with_deadline_clock`でdeadline clock、`ExecutionContext::cancellation_token()`で実行中cancel。`ExecutionOutcome`に`BudgetExceeded`/`DeadlineExceeded`追加、budget/deadline/cancelをcatch不能terminal化（`ErrorKind::is_uncatchable`をtree/VM共有）。実system monotonic clock（`SystemMonotonicClock`）と全terminal variantへの`usage: BudgetUsage`同梱まで実装済み。さらに最終形移行Slice 1として`ExecutionRequest`を`new(budget, clock) -> Result<_, ConfigError>`へ移し有限`BudgetConfig`とdeadline clockを必須所有（`with_deadline_clock`独立経路と`EngineConfig.budget`二重管理を解消、deadlineは`budget.deadline`のみ、domain/revision/deadline検証を構築時へ前倒し）、CLI既定をoption B＝import なし経路でstandard有限budgetへ変更。`CancellationToken`必須所有も実装済み（`ExecutionRequest`が`cancellation`を所有し`.cancellation(value)`で設定、`Engine::run`が実行直前にinstall）。REV-015最終形移行は完了） | terminal variant境界test |
| E12 | 4 | final state machineとpoll/pause/resume | `PollSlice` / `PollResult`、yield/pause/state test |
| E13 | 6 | canonical audit sink/event/usage完全性 | 8 event、fail-closed、`BudgetUsage` test |

E1→E2→E3→E4→E5→E6→E8a、次にE7→E8b。E11以降をPhase 1/2完了条件へ前倒ししない。

### fix-cli-vm-experimental-warning 実装スライス（CLI の `--vm` の warning と `--help` の文言を spec に合わせる）

loop:drift #318 の D-29 と D-31 を直す。2 件とも CLI の利用者に見える文言（stderr と `--help`）が spec と食い違う件で、
触るのは `src/cli_capability.rs` と CLI の入口だけなので 1 本にした。

- D-29: §12 と [脅威モデル](threat-model.md) §7 の保証 6（VM は conformance 完了まで experimental として明示される）に対し、
  `--vm` は warning を出さない（逸脱一覧の該当行）。warning を出す fix を足すこと（Q1=A）は判断役が選択（issue #318）した。
  理由: 本文（§12・threat-model §7 の保証 6・TM-017）が目標で、library 側はすでに `Backend::VmExperimental` で明示している。
  CLI では warning を要求しないと spec を改める案（B）は、規範でない backend を選んだことを CLI 利用者に知らせない状態を目標に
  することになり、マニフェスト原則 9（根拠のない主張をしない）に反しうるので選ばなかった。
- D-31: `--allow-import-root` の `--help`「（値検証のみ）」、`build_safe_capabilities` の doc comment（「値検証のみで set には寄与しない」）、
  `src/capability.rs` のテストのコメント（「module_resolver を grant しない」）が、[Capability Model仕様](capability-model.md) §14
  （C6-c で filesystem `ModuleResolver` を safe profile へ grant する）と実際の挙動に合わない（capability-model の逸脱一覧の該当行）。

- **実装範囲**:
  1. CLI が `--vm` を受けて VM で実行するとき（file・stdin・REPL のどれでも）、script の開始前に stderr へ次の warning を 1 行だけ出す。
     文言は定数 `WARN_VM_EXPERIMENTAL` として `src/cli_capability.rs` に置く。
     `警告: --vm は experimental な VM backend を選びます。規範の backend は tree-walk です`
     usage error・`--help`・`--version` で終わるときは出さない。exit code・stdout は変えない。
  2. `USAGE` の `--vm` の行を `--vm                        experimental なバイトコード VM で実行する` にする。
  3. `USAGE` の `--allow-import-root` の行を `--allow-import-root NAME=PATH  import root を mount し module_resolver を許可する` にする
     （列の揃えは既存の行に合わせる）。
  4. `build_safe_capabilities` の doc comment と `src/capability.rs` のテストのコメントを、C6-c の挙動（`--allow-import-root` が
     `module_resolver` を grant する）に合わせて書き直す。コードの挙動は変えない。
- **範囲外**:
  - library の `Backend::VmExperimental`・`allow_experimental_backend` の挙動。
  - VM の conformance そのもの（E9 の残り）。
- **観測される変化**: `--vm` を付けた実行で stderr の先頭に 1 の warning が 1 行増える。`--help` の 2 行が変わる。
  warning の 1 行を除いた stdout・stderr と exit code は変えない（`--vm` の stderr を空や固定文字列で照合する既存の test は、
  CVW-AT-03 のとおり warning の 1 行を除いて同じ確認を保つように直す）。
- **受入基準（fix-cli-vm-experimental-warning）**:
  - **CVW-AT-01**（warning）: `tsumugi --vm <file>`・`tsumugi --vm -`（stdin）・`tsumugi --vm`（REPL、入力は空）のそれぞれで、
    stderr に `WARN_VM_EXPERIMENTAL` がちょうど 1 行出て、stdout と exit code は warning の無い場合と同じ。`--vm` を付けない
    実行では出ない。`tsumugi --vm --help`・`tsumugi --vm --unknown` では出ない。
    確かめ方: subprocess test（`tests/` の CLI の test）で stdout・stderr・exit code を照合する。
  - **CVW-AT-02**（help の文言）: `USAGE` の `--vm` と `--allow-import-root` の行が実装範囲 2・3 の文言になり、その
    文言で `--help` の stdout に出る。`USAGE` に「値検証のみ」が残らない。
    確かめ方: `USAGE` の文言を照合する既存の test は無いので、`--help` の stdout を照合する test を足す（`tests/` の CLI の
    subprocess test、または `src/cli_capability.rs` の unit test で `USAGE` の 2 行を照合する）。
  - **CVW-AT-03**（既存の stderr の確認）: `--vm` を付けた実行の stderr を照合する既存の test 全般（tree と `--vm` の stderr の比較、
    stderr が空であることの確認、固定文字列との完全一致を含む。例: `tests/integration.rs` の `for use_vm` の REPL の
    `stderr.is_empty()`（:1500-1516 付近）、VM REPL の `stderr.is_empty()`（:1622 付近）、`use_vm` での stderr の完全一致
    （:3580-3594 付近））は、どれも `WARN_VM_EXPERIMENTAL` の 1 行を除いた残りに対して、今と同じ確認（空・完全一致・比較）を保つように
    直す。確認を緩めたり対象から外したりしない。
    確かめ方: `cargo test` 全体。直した test の一覧を実装 PR の本文に書く。
- **想定の変更規模**: 本体（`#[cfg(test)]` を除く `src/`）は `src/cli_capability.rs` と CLI の入口（`src/main.rs`）で +10〜25 行・
  −3〜5 行程度。テストは、新しい test（CVW-AT-01・02）が +50〜100 行、`--vm` の stderr を照合する既存の test の書き換え
  （CVW-AT-03。`tests/integration.rs` の数か所〜十数か所。warning の行を除く共通の helper を 1 つ置いて各所から使う）が +20〜40 行・
  −10〜30 行程度。受入基準は 3 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
  done にする実装 PR で、本書の逸脱一覧の「CLI の `--vm` は experimental VM を選んだことを知らせない」行と、
  [Capability Model仕様](capability-model.md) の逸脱一覧の `--allow-import-root` の文言の行と、[脅威モデル](threat-model.md) の逸脱一覧の
  「CLI の `--vm` は experimental VM を選んだことを stderr にも `--help` にも示さない」行を削除する。

### manifesto-check-no-host-abort 実装スライス（lib の production コードに process::exit・abort・無条件の panic が許可リスト外に無いことを固定する）

loop-guard §4.1 の 1 段目（機械チェック）のうち、[マニフェスト](manifesto.md) 原則 6（スクリプトの失敗によってホストプロセスが panic、abort、
または意図せず exit しない）を、`cargo test` で走る静的検査として固定する（週次計画 #355・#417 の P-1、親 AUD-022）。本書 §11 規則 5
（公式 host function/adapter は panic、abort、process exit を行ってはならない）と規則 1（unwind panic は各 host boundary で
`catch_unwind` する）を、`catch_unwind` に頼る前の段で裏付けるスライスで、§11 の目標の文は変えない。同じ P-1 の先行スライス
manifesto-check-ambient-surface（[Capability Model仕様](capability-model.md) §18 の同名小節）の静的検査の作りを参考にする。

検査の置き場所・`unreachable!` の扱い・`process::exit`／`abort` の扱い・`.unwrap()`／`.expect()` の扱い・許可リストの単位は、判断役が選択（PR #462）の Q1=A・Q2=A・Q3=A・Q4=A・Q5=A・Q6=A による（下の「決定記録」）。

- **前提（設計時点の main c5e5e84 で確かめたこと）**:
  - `std::process::exit`・`abort` は `tests/ambient_access_audit.rs` の `process` の key が `src/` 全体で検出し、許可は `main.rs`×`process` の 1 組だけである（原則 2・8 の検査）。
    原則 6 の側の検査は無く、`panic!` などのマクロを検出する検査も無い。
  - lib の production コード（`src/main.rs` と `src/bin/` を除く `src/` の `*.rs` から、`#[cfg(test)] mod` を除いた部分。`tests/ambient_access_audit.rs` の `production_lines` と同じ切り出し）に、
    `todo!`・`unimplemented!`・`process::exit`・`process::abort` は無い。
  - 同じ範囲の `panic!` は 4 か所: `src/embedding.rs` 403 行（`#[doc(hidden)] pub fn audit_budget_for_test`。ホストが不正な `AuditBudget` を渡したとき。`tests/audit_queue_bytes.rs` が使う）、
    2405・2637 行（`#[cfg(test)]` の付いた `if` 文の中で、production の build には入らない）、`src/stable_error.rs` 125 行（`message_ids!` マクロの `const` の初期化式の中で、build 時に評価される）。
  - 同じ範囲の `unreachable!` は 29 か所: `src/eval.rs` 18・`src/parser.rs` 8・`src/builtin.rs` 2・`src/compiler.rs` 1。どれも直前の match・検査で除いた分岐に置かれた内部不変条件で、
    script の入力から届くかは各箇所で確かめていない。
  - `.unwrap()` は 7 か所（`src/compiler.rs` 6・`src/eval.rs` 1）、`.expect(` は lib で 120 か所余り（`src/parser.rs` の `self.expect(...)` のような自前のメソッドを含む粗い数え）ある。
  - `Cargo.toml` に `panic = "abort"` の profile 設定は無い（unwind panic は §11 規則 1 の `catch_host_unwind` で捕まえられる）。
- **実装範囲**:
  1. 検査は新しい `tests/no_host_abort_audit.rs` に置く。行の切り出し（文字列・コメントの除去、`#[cfg(test)] mod` の除外）と `use` の展開は、`tests/ambient_access_audit.rs` から
     共通の helper module（例: `tests/support/source_scan.rs`。両方のテストが `#[path]` か `mod` で取り込む）へ移して共有する（Q1）。共有する切り出しは実装範囲 3 の規則とし、`tests/ambient_access_audit.rs` もこの規則で production コードを切り出す（Q6）。
     `tests/ambient_access_audit.rs` の main での検出結果は変えない（除くのは production の build に入らないコードだけである）。同ファイル冒頭の doc コメントの範囲の説明は、この規則に合わせて直す。
  2. 走査対象は `src/` 配下の全 `*.rs` から `src/main.rs`（CLI adapter）と `src/bin/`（開発用ツール）を除いたもの。lib の中で script から届く経路は静的に絞れないので、lib の production コード全体を
     上位集合として検査する。
  3. test コードの除外は、`#[cfg(test)]` の直後の item が `mod` のもの（その module の終わりまで）に加え、`#[cfg(test)]` の直後の文・式・関数・impl（その item の終わり。brace のある item は brace が閉じるまで、
     無いものは `;` まで）とする。production の build に入らないコードだからである。ただし、`#[cfg(test)]` の直後の行が `,` で終わるもの（構造体のフィールド・struct literal のフィールド・関数呼びの引数。例: `src/embedding.rs` 1842・2026・2133・2391 行）は、その 1 行だけを除く（次の `;` まで除かない）。`#[cfg(test)]` と item が同じ行にあるもの（例: `src/embedding.rs` 2229 行の `#[cfg(test)] poll_trace: …,`）は、attribute の後ろをその item の頭として読み、上の規則（`,` で終わればその 1 行だけ、`mod` や brace のある item は brace が閉じるまで）を当てる。次の行を item の頭として読まない。
     この規則は共有 helper の切り出しとして 2 つの検査に共通に使う（Q6）。
  4. 検出パターン: `panic!`・`todo!`・`unimplemented!`・`unreachable!`（Q2）、`std::panic::panic_any`・`resume_unwind`、`process::exit`・`process::abort`（Q3。修飾無しの `process::` を含む）と、
     `use` 文でこれらを取り込む行（`use std::process;` の module の取り込みを含む）。`std::panic!` のような修飾つきの呼びも照合する。`assert!` 系・`debug_assert!` 系・`.unwrap()`・`.expect(` は検出しない（Q4）。
  5. 許可リストは「ファイル・パターン・件数」の組の単位にし、各組に理由と原則を書く（Q5）。組の件数と実際の一致数が違えば検査を失敗させる（増えたら新しい箇所に、減ったら古い許可に気付ける）。
  6. 前提の `panic!` の該当のうち、`stable_error.rs`×`panic`（const の初期化式で build 時に評価され、実行時には起きない）と `embedding.rs`×`panic`（ホスト専用の `#[doc(hidden)]` builder で、script から届かない）を
     理由付きで載せる。`unreachable!` の 29 か所は、実装役が各箇所の到達条件を読み、script の入力から届かない内部不変条件であることを確かめてからファイルごとの組（件数つき）で載せる。
     script の入力（source・host から渡る値）から届く箇所が見つかったら、本スライスで `src/` を直さず、`fix-` スライスとして PM に返す（その箇所は組の件数に含めず、テストを `#[ignore]` にせず、
     実装 PR を止めて返す）。
  7. ファイル冒頭に、検査項目・守る原則・本書 §11 の規則の対応表を置く。
- **検査の限界**: 行単位の文字列照合なので、許可した組のファイルの中で箇所が入れ替わっても件数が同じなら区別しない。`assert!`・`debug_assert!` の条件つき panic、`.unwrap()`・`.expect()`、
  slice の添字・`RefCell::borrow_mut` の panic、整数の overflow、OOM・stack overflow の abort、依存 crate の中の panic、`macro_rules!` の展開先・別名を通した呼びは検出しない。
  unwind panic は §11 規則 1 の `catch_host_unwind` が最後の受け皿で、本検査はその前の段である。これらはレビューで見る。
- **範囲外**: `.unwrap()`・`.expect()` の検査（Q4。sub-slice の manifesto-check-no-host-unwrap〔`slices.toml`、todo〕へ分けた）。`src/` の panic 箇所の書き換え（見つかれば fix スライスへ）。構文木による解析。CLI adapter（`src/main.rs`）の `process::exit`
  （§12 の exit code の写像で、`tests/ambient_access_audit.rs` が `main.rs`×`process` として扱う）。`.github/`（凍結）の変更。§11 の目標の文の変更。
- **受入基準**:
  - **NHA-AT-01**（走査の範囲）: `src/main.rs` と `src/bin/` を除く `src/` 配下（サブディレクトリを含む）の `*.rs` が走査され、`#[cfg(test)] mod` と `#[cfg(test)]` の付いた文・関数の中は除かれ、
    それ以外は除かれない。確かめ方: 検査関数を文字列の入力で呼ぶ unit を同じテストファイルに置き、`#[cfg(test)]` の付いた `if` 文の中の `panic!` が検出されず、その直後の文の `panic!` が検出されることと、`#[cfg(test)]` の付いた構造体フィールドと関数呼びの引数（行が `,` で終わるもの）の直後の行の `panic!` が検出されることと、`#[cfg(test)] x: T,` のように attribute と item が同じ行にある引数の直後の行（`) -> T {` と関数本体）の `panic!` が検出されることと、
    除外するパスの判定を確かめる。
  - **NHA-AT-02**（検出パターン）: 実装範囲 4 のパターンと `use` 経由の取り込みが、それぞれ違反として検出され、`assert!`・`debug_assert!`・`.unwrap()`・`.expect(` と文字列・コメントの中の `panic!` は検出されない。
    確かめ方: パターンごとの文字列入力の unit（`use std::process;` のあとの `process::exit(1)`、`std::panic!(...)` を含む）。
  - **NHA-AT-03**（許可リスト）: 許可リストの各組に理由と原則があり、組の件数と一致数が違うと検査が失敗する。確かめ方: 件数の多い・少ない入力の unit と、`cargo test --test no_host_abort_audit` が main で通ること。
  - **NHA-AT-04**（対応表と共有）: テストファイル冒頭に検査項目・守る原則・§11 の規則の対応表があり、`tests/ambient_access_audit.rs` が共有の helper に移したあとも同じ違反を検出する。
    確かめ方: 対応表はレビューで読む。`cargo test --test ambient_access_audit` が通り（実装範囲 3 の規則の共有で ambient の検出結果が main で変わらない。Q6）、同テストの既存の unit（MAS-AT-01〜03）が変更なしか、helper の呼び先の書き換えだけで通ること。
- **想定の変更規模**: `tests/no_host_abort_audit.rs` が +150〜250 行（許可リストと unit を含む）、共有の helper が +200〜250 行で、その分 `tests/ambient_access_audit.rs` が −200〜250 行。
  `src/` は 0 行の見込み（実装範囲 6 のとおり、直す必要が出たら fix スライスへ）。[開発ループ手順書](loop-runbook.md) §14.1 の行数と受入基準（5 項目以内）に収まり、
  触る仕組みは「lib の production コードの静的検査（tests/）」1 つ。逸脱一覧の変更は見込まない。
- **依存**: なし（manifesto-check-ambient-surface は done）。
- **決定記録**（判断役が選択（PR #462））:
  - **Q1=A**（検査は新しい `tests/no_host_abort_audit.rs` に置き、行の切り出しと `use` の展開は `tests/ambient_access_audit.rs` から共有の helper へ移して 1 つだけ持つ）。理由: 守る性質が違う（原則 6 と原則 2・8）ので検査と対応表は分け、
    production コードの範囲を決める切り出しは 1 つにして、2 つの検査が違う範囲を見ないようにする（原則 8・9、優先順位の表「再現可能な検証」）。[Capability Model仕様](capability-model.md) §18 の manifesto-check-ambient-surface の Q1=A
    （同じものを 2 つ持つと、食い違ったときにどちらが正しいか説明できない）と同じ考え方で、性質が別なので検査は 2 本・作りは 1 つになる。`ambient_access_audit.rs` の検出結果を変えないことは NHA-AT-04 で確かめる。
    採らなかった案 B（helper を複製する）は、片方だけ直ったときに 2 つの検査の「production コード」の範囲が食い違い、どちらの裏付けが正しいか説明できなくなる（原則 9）ため採らない。
    案 C（`ambient_access_audit.rs` に足す）は、原則 2・8 の許可リスト・対応表に原則 6 の検査が混ざって許可の理由がどの原則のものか読みにくくなり、対応表を 2 本それぞれのテストの冒頭に持つという `slices.toml` の P-1 のメモとも合わないため採らない。
  - **Q2=A**（`unreachable!` を検出に含め、到達条件を確かめたうえで件数つきの組で許可する）。理由: `unreachable!` は届けば無条件に panic するので、原則 6 と本書 §11 規則 5 の対象である。§11 規則 1 の `catch_unwind` は最後の受け皿で、
    その前の段で新しい箇所に機械で気付けるようにする（優先順位の表「構造化された停止・失敗」「再現可能な検証 ＞ 根拠のない安全性の主張」）。29 か所の確認は `src/` を変えず、届く箇所は fix スライスへ返すので [開発ループ手順書](loop-runbook.md) §14.1 に収まる。
    採らなかった案 B（含めない）は、無条件の panic の大半（設計時点で 33 か所中 29）が検査の外に残り、script の入力から届く `unreachable!` が新しく入っても 1 段目で弾けず、検査が通ることを「無条件の panic が許可リスト外に無い」の裏付けとして扱えなくなるため、原則 6 に反しうるとして採らない。
  - **Q3=A**（`process::exit`・`abort` をこの検査でも検出し、lib の許可は 0 組にする）。理由: `ambient_access_audit.rs` の `process` の key は原則 2・8 の検査で、`Command` なども同じ key に入る。あちらで lib のファイル×`process` の組が理由付きで許可されると、
    そのファイルの exit・abort も通るので、原則 6 の裏付けが別の原則の許可リストの運用に依ってしまう。こちらで独立に弾けば原則 6 の 1 段目がそれだけで閉じる（原則 6、§11 規則 5、優先順位の表「再現可能な検証」）。
    こちらの許可は空で、走査から `main.rs` を除くので、許可リストの二重持ち（manifesto-check-ambient-surface の Q1=A が避けたもの）にはならない。
    採らなかった案 B（検出せず対応表で参照する）は、パターンを 1 か所にできるが、原則 6 の側の検査が「別の検査の許可リストが広がらないこと」を前提にし、広がったときに気付く仕組みが無いため採らない。
  - **Q4=A**（`.unwrap()`・`.expect()` は本スライスに含めず、検査の限界に書き、sub-slice manifesto-check-no-host-unwrap〔todo、order 116〕を `slices.toml` に残す）。理由: `slices.toml` の P-1 のメモ（含めると変更が増えうるので sub-slice に分ける）のとおりで、
    未解決事項を次の作業の正本に記録して追えるようにする（原則 9）。限界を小節に明記するので、検査が通ることを unwrap・expect まで含めた保証として扱う余地は無い（[マニフェスト](manifesto.md)「現在地の扱い」）。order 116 は手順書 §8 の「それ以外」の既定に合う。
    採らなかった案 B（sub-slice を足さない）は、残りが検査の限界の一文だけになり `slices.toml` から追えない（原則 9）ため採らない。案 C（本スライスで含める）は、130 か所近くの到達条件を `unreachable!` 29 か所と合わせて 1 回で確かめることになって確認が粗くなりやすく、
    根拠の弱い許可が「確かめた」ものとして残る（優先順位の表「再現可能な検証 ＞ 根拠のない安全性の主張」、手順書 §14.1）ため採らない。
  - **Q5=A**（許可リストは「ファイル・パターン・件数」の組、各組に理由と原則、件数と一致数が違えば失敗）。理由: `eval.rs`×`unreachable!` のように 1 つの組に 18 か所が入るので、ファイル・パターンの組だけでは新しい箇所が素通りする。
    件数があれば増えたときに新しい箇所に、減ったときに古い許可に気付ける（原則 6・9）。manifesto-check-ambient-surface の Q2=A（許可したファイルの中の新しい呼びを弾けない単位は採らない、一致しない組で失敗させる）と同じ理由を、1 組に多数の箇所が入るこちらの事情に当てたもの。
    件数が同じまま箇所が入れ替わる場合を区別しないことは上の「検査の限界」に書いた。
    採らなかった案 B（ファイル・パターンの組）は、許可したファイルの中に新しい無条件の panic が入っても機械チェックで弾けないため、原則 6 に反しうるとして採らない。案 C（箇所ごと）は、`unreachable!()` のように同じ文字列の行が多く箇所を区別できず、
    行番号に頼ると無関係な編集のたびに検査が壊れて許可リストの直しが形だけになる（原則 8・9）ため採らない。
  - **Q6=A**（共有 helper の切り出しを実装範囲 3 の規則にし、`tests/ambient_access_audit.rs` と `tests/no_host_abort_audit.rs` が同じ範囲を見る。設計 PR のレビュー指摘から出た候補）。理由: `#[cfg(test)]` の付いた文・関数は production の build に入らないので、
    ambient の検査の対象（原則 2・8 の production コードの ambient な直接呼び）が production コードから外れることはない。「production コード」の定義が 1 つなら、2 つの検査が通ることを同じ範囲についての裏付けとして読める
    （原則 9、優先順位の表「再現可能な検証 ＞ 根拠のない安全性の主張」）。上の Q1=A（切り出しは 1 つにして、2 つの検査が違う範囲を見ない）と [Capability Model仕様](capability-model.md) §18 manifesto-check-ambient-surface の Q1=A にそのまま合う。
    NHA-AT-04 で ambient の検出結果が main で変わらないことを確かめるので、共有した切り出しが production コードを誤って除けば、ambient の既存の許可リスト（一致しない組で失敗）と unit が回帰の検査として働く。
    MAS-AT-01 の「フィールド等の `#[cfg(test)]` で打ち切られない」も、除くのがその item だけで走査は続くので成り立つ。同 §18 の実装範囲 3（除外を mod に限る）は、その時点の経緯の記録として残す。
    採らなかった案 B（共有は mod の除外までとし、広い除外は新しいテストだけに置く）は、ambient の検査の挙動に触れずに済む（原則 8）が、切り出しが 2 通りになって 2 つの検査の範囲が違う理由を持ち続けることになり、
    Q1=A で採らなかった案 B と同じ弱点を範囲の定義の側に残す（原則 9）。除かれるのは build に入らないコードだけなので、ambient の側を広いまま残しても原則 2 の裏付けは強まらないため採らない。
    判断の外の気付き（判断役のコメント）を受け、`#[cfg(test)]` と item が同じ行にある場合（`src/embedding.rs` 2229 行）の扱いを実装範囲 3 と NHA-AT-01 に明記した。2 つの検査に同時に効く切り出しの誤りで `run_audited_inner` の本体を丸ごと除かないためである。

### manifesto-check-no-host-unwrap 実装スライス（lib の production コードの `.unwrap()`・`.expect()` が許可リスト外に無いことを固定する）

loop-guard §4.1 の 1 段目（機械チェック）のうち、[マニフェスト](manifesto.md) 原則 6（スクリプトの失敗によってホストプロセスが panic、abort、
または意図せず exit しない）の残りを、`cargo test` で走る静的検査として固定する（issue #544、親 AUD-022）。先行の manifesto-check-no-host-abort
（上の同名小節）が判断役が選択（PR #462）の Q4=A で分けた sub-slice で、`.unwrap()`・`.expect()` は値が `None`・`Err` なら無条件に panic するので、
本書 §11 規則 5 の対象である。§11 の目標の文は変えない。検査の作りは manifesto-check-no-host-abort と同じ許可リスト方式（ファイル・パターン・件数）で、
production コードの切り出しは `tests/support/source_scan.rs` を共有する（issue #544 の「決めたこと」）。

1 本で入れるか・parser の自前の `expect` メソッドの扱い・`Mutex::lock` の `.expect` の扱いは、判断役が選択（PR #553）の Q1=A・Q2=A・Q3=A による。順番は同じ PR のレビュー指摘から出た Q4=A による（下の「決定記録」）。

- **前提（設計時点の main 1a9fc11 で確かめたこと）**:
  走査の範囲（`src/main.rs` と `src/bin/` を除く `src/` の `*.rs` を、`tests/support/source_scan.rs` の `production_lines` で切り出したもの。manifesto-check-no-host-abort の
  実装範囲 2・3 と同じ）で、行の数（1 行に 2 つあっても 1 と数える。既存の `scan_source` と同じ数え方）は次のとおりである。
  - `.unwrap()` は 7 行: `compiler.rs` 6（`self.loops` の pop・last_mut。605・648 行付近の `last_mut().unwrap()` は、同じ関数（`compile_break`・`compile_continue`）の冒頭の
    let-else で loop の外の `break`・`continue` を受け〔実行時エラーの op を出して戻る〕たあと、551・553 行付近の `last_mut().unwrap()` は、`compile_for` の中で
    513 行付近で push した分を、本体の compile のあと（本体の中の入れ子の loop は各自の push と pop が対になる）に読むもの、474・572 行付近の `pop().unwrap()` は、同じ関数で直前に push した分の pop）、`eval.rs` 1（4255 行。直前の範囲検査で
    添字が文字数の内側であることを確かめたあとの `chars().nth(..)`）。
  - `Option`・`Result` の `.expect(` は 102 行: `audit.rs` 19・`budget.rs` 1・`builtin.rs` 1・`capability.rs` 7・`cli_capability.rs` 13・`embedding.rs` 3・`env.rs` 2・
    `eval.rs` 31・`host_pending.rs` 7・`scheduler.rs` 10・`value.rs` 8。種類は、`Mutex::lock()` の poison（`audit.rs`・`host_pending.rs`・`scheduler.rs` に 30 行余り）、
    tree の frame・operand の stack の不変条件（`eval.rs`）、`Rc::get_mut` の一意性（`value.rs`。直前の複製で一意にした前提）、定数の `NonZero*::new`、
    builder の検査済みの `Option`（`capability.rs`・`cli_capability.rs`）である。
  - `src/parser.rs` の 27 行の `self.expect(` は parser の自前のメソッド（`fn expect(` が 1 行。token が合わなければ `Err` を返す）で、panic しない。
  - `.unwrap_err()`・`.expect_err(`・`Option::unwrap` のような path 形の呼びは、production の範囲に 0 行（`#[cfg(test)]` の中にだけある）。
  - `tests/no_host_abort_audit.rs` は `.unwrap()`・`.expect(` を検出しない（同ファイル冒頭の「限界」に「manifesto-check-no-host-unwrap で扱う」とある）。
  - 既存の `source_scan::line_has` は照合の左右に識別子の境界を求めるので、`x.unwrap()` の `.unwrap()` には一致しない（`.` の左が識別子のため）。
- **実装範囲**:
  1. 検査は新しい `tests/no_host_unwrap_audit.rs` に置く。走査の範囲と production コードの切り出しは `tests/support/source_scan.rs` の `collect_rs`・`production_lines` を使い、
     manifesto-check-no-host-abort と同じにする（`src/main.rs` と `src/bin/` を除く）。`tests/no_host_abort_audit.rs` のパターン・許可リストは変えない（issue #544 の「変えないこと」）。
     同ファイル冒頭の「限界」の `.unwrap()`・`.expect()` の行は、新しい検査を指す文に直してよい（doc コメントだけ）。
  2. 検出パターン: key `unwrap` は `.unwrap()`・`.unwrap_err()` と path 形の `::unwrap`・`::unwrap_err`（`Option::unwrap` を関数値として渡すもの）、key `expect` は `.expect(`・`.expect_err(` と
     path 形の `::expect`・`::expect_err`。前の行から続く `.expect("")` のように行頭にある呼びも照合する。`unwrap_or`・`unwrap_or_else`・`unwrap_or_default` は検出しない
     （panic しない）。`unwrap_unchecked` は §11 規則 6 の `forbid(unsafe_code)` が止めるので扱わない。照合には、`.` の左が識別子でも一致する関数を `source_scan.rs` に足し、
     既存の `line_has` の挙動は変えない（2 つの既存の検査の結果を変えないため）。
  3. parser の自前のメソッド（Q2）: `src/parser.rs` の `self.expect(` と `fn expect(` は照合から外す。外すのはこのファイルのこの 2 つの形だけで、ほかのファイルの `self.expect(`、
     `parser.rs` の `Option`・`Result` の `.expect(` は検出する。外す形と理由はテストの定数に書く。
  4. 許可リストは「ファイル・パターン・件数」の組にし、各組に理由と原則を書く。組の件数と実際の一致数が違えば検査を失敗させる（manifesto-check-no-host-abort の Q5=A と同じ）。
     各組は、実装役が各箇所の到達条件を読み、script の入力（source・host から渡る値）から `None`・`Err` に届かないことを確かめてから載せる。理由は種類ごと
     （stack の不変条件・直前の検査・定数・poison など）に書いてよい。
  5. `Mutex::lock()` の `.expect`（Q3）: lock を持っている間に host callback（audit sink・host function・resolver）を呼ばないこと、またはその間の panic が
     script の入力から届かないことを確かめて許可する。lock を持ったまま host callback を呼ぶ箇所、script の入力から届く `None`・`Err` が見つかったら、本スライスで `src/` を直さず、
     `fix-` スライスとして PM に返す（その箇所は組の件数に含めず、テストを `#[ignore]` にせず、実装 PR を止めて返す。manifesto-check-no-host-abort の実装範囲 6 と同じ）。
  6. ファイル冒頭に、検査項目・守る原則・本書 §11 の規則の対応表と、検査の限界を置く。
- **検査の限界**: 行単位の文字列照合なので、許可した組のファイルの中で箇所が入れ替わっても件数が同じなら区別しない。`assert!` 系、slice の添字・`RefCell::borrow_mut` の panic、
  整数の overflow、OOM・stack overflow の abort、依存 crate の中の panic、`macro_rules!` の展開先・別名・trait を通した呼び（`Option::unwrap` を別名で取り込む `use` など）は検出しない
  （manifesto-check-no-host-abort の「限界」のまま。issue #544 の「変えないこと」）。unwind panic は §11 規則 1 の `catch_host_unwind` が最後の受け皿で、本検査はその前の段である。
- **範囲外**: `src/` の `.unwrap()`・`.expect()` の書き換え（届く箇所が見つかれば fix スライスへ）。`tests/no_host_abort_audit.rs` のパターン・許可リストの変更。
  `tests/ambient_access_audit.rs` の変更。CLI adapter（`src/main.rs`）と `src/bin/`。構文木による解析。`.github/`（凍結）の変更。§11 の目標の文の変更。
- **受入基準**:
  - **NHU-AT-01**（検出パターン）: 実装範囲 2 のパターン（`x.unwrap()`、行頭の `.expect("")`、`.unwrap_err()`、`.expect_err(`、`Option::unwrap` の path 形）がそれぞれ違反として検出され、
    `unwrap_or`・`unwrap_or_else`・`unwrap_or_default`、文字列・コメントの中、`#[cfg(test)]` の付いた item の中は検出されない。確かめ方: 検査関数を文字列の入力で呼ぶ unit を同じテストファイルに置く。
  - **NHU-AT-02**（parser の自前のメソッド）: `parser.rs` の `self.expect(`・`fn expect(` は検出されず、`parser.rs` の `Option` の `.expect(` と、ほかのファイルの `self.expect(` は検出される。
    確かめ方: ファイル名と文字列の入力を渡す unit。
  - **NHU-AT-03**（許可リスト）: 許可リストの各組に理由と原則があり、組の件数と一致数が違うと検査が失敗する。確かめ方: 件数の多い・少ない入力の unit と、
    `cargo test --test no_host_unwrap_audit` が main で通ること。
  - **NHU-AT-04**（対応表と既存の検査）: テストファイル冒頭に検査項目・守る原則・§11 の規則の対応表と限界があり、`tests/no_host_abort_audit.rs`・`tests/ambient_access_audit.rs` の
    パターン・許可リスト・unit が変わらずに通る。確かめ方: 対応表はレビューで読む。`cargo test --test no_host_abort_audit` と `cargo test --test ambient_access_audit` が通り、
    2 ファイルの差分が doc コメントだけであること（`git diff`）。
- **想定の変更規模**: `tests/no_host_unwrap_audit.rs` が +250〜400 行（許可リスト 20〜30 組と unit を含む）、`tests/support/source_scan.rs` が +20〜40 行。`src/` は 0 行の見込み
  （実装範囲 5 のとおり、直す必要が出たら fix スライスへ）。[開発ループ手順書](loop-runbook.md) §14.1 の行数と受入基準（5 項目以内）に収まり、触る仕組みは
  「lib の production コードの静的検査（tests/）」1 つ。確かめる箇所は 109 行で、manifesto-check-no-host-abort の Q4=A が分けた理由（`unreachable!` 29 か所と合わせて
  130 か所近くを 1 回で確かめる）より少ない。1 本で入れるか割るかは Q1。言語の挙動・課金・監査は変えないので、§14.1 の「tree と VM を同じスライスで」と §6.7 の差分テストへの追加は当たらない。
  逸脱一覧の変更は見込まない（届く箇所が見つかって fix スライスに回すときは、実装 PR で本書の逸脱一覧に行を足す）。
- **触る trust boundary と脅威**: 実行時の経路は変えない。守るのは [脅威モデル](threat-model.md) §6 の B1（lexer/parser/linker。`compiler.rs`・`parser.rs` の `None`・`Err` が source から届くか）、
  B3（host callback。callback の panic のあとの `Mutex` の poison が次の host API の呼びで panic にならないか）、B5（audit sink。`audit.rs` の lock）の内側の Tsumugi 自身のコードで、
  §10 の TM-015（runtime bug・panic が host process を終了する）と TM-014（host function の panic）の緩和を、`catch_unwind` の前の段で裏付ける。受入基準は NHU-AT-01〜03 と、
  §11 の既存の受入試験 TM-AT-14・TM-AT-15（`catch_unwind` が最後の受け皿であること）。
- **依存**: manifesto-check-no-host-abort（done。`tests/support/source_scan.rs` を使う）。
- **順番**: `order` は issue #544 のとおり 73（tree と VM の差分をなくすフェーズ〔手順書 §6.7〕の最後のスライス `audit-vm-triple-c`（72）の直後、`audit-record-replay`（80）より前）。
  手順書 §6.2 の 4 は `ready` の中で順を決めるので、`audit-vm-triple-c` が `todo` のあいだは本スライスが先に実装される。本スライスは言語の挙動・課金・監査を変えず、
  tree と VM の差を増やさないので、§6.7 のフェーズの目的と衝突しない（判断役が選択（PR #553）の Q4=A）。
- **決定記録**（判断役が選択（PR #553））:
  - **Q1=A**（1 本で入れる。`src/` は 0 行で、届く箇所は fix スライスに返す）。理由: `src/` 0 行・触る仕組みは tests/ の静的検査 1 つ・受入基準 4 項目で手順書 §14.1 に収まり、
    issue #544 の「1 本で §14.1 に収まらなければ割る」の条件に当たらない。検査が通った時点で走査の範囲すべて（lib 全体）の裏付けになり、原則 6・9 と優先順位の表
    「再現可能な検証 ＞ 根拠のない安全性の主張」に合う。確かめる 109 行は、PR #462 の Q4=A が分けたときの規模（130 か所近く）より少ない。
    採らなかった案 B（host 側 7 ファイルと評価器側 5 ファイルに割る）は、マニフェストには反しないが、前半だけが入っている間は評価器側（49 行）が走査の外に残り、
    検査が通っても原則 6 の裏付けが半分になる期間ができる。割る理由は 1 回で読む箇所の数だけで、それは届く箇所を fix スライスに返す作り（実装範囲 5）で吸収できるため採らない。
  - **Q2=A**（`src/parser.rs` の `self.expect(` と `fn expect(` の 2 つの形だけを、そのファイルに限って照合から外す）。理由: parser の `fn expect` は `Result<(), TsumugiError>` を返し
    panic しない（`impl Parser` の 1 つだけで、`self.expect(` は 27 行）。外す形と理由がテストの定数に残り、`parser.rs` の `Option`・`Result` の `.expect(` とほかのファイルの
    `self.expect(` を検出し続けることを NHU-AT-02 で固定するので、原則 6 の 1 段目は弱まらない。`src/` を変えない作りは manifesto-check-no-host-abort と一貫する（原則 8・9）。
    採らなかった案 B（parser のメソッドを改名する）は、マニフェストには反しないが、静的検査のスライスが `src/parser.rs` を約 30 行変えることになり、範囲外の「`src/` の書き換え」と
    先行スライスの作りから外れる。特例は 1 ファイル・2 形に限られ unit で固定できるので、`src/` を触ってまで消す必要は無いため採らない。
    案 C（`parser.rs`×`expect` を件数 27 の許可の組にする）は、`parser.rs` に panic する `.expect(` が入っても同じ組の件数に紛れ、件数を直すだけで通りうるので、
    原則 6 の機械チェックが新しい箇所に気付けなくなる（マニフェストに反しうる）ため採らない。
  - **Q3=A**（`Mutex::lock()` の `.expect` は、lock を持つ間に host callback を呼ばないこと、またはその間の panic が script の入力から届かないことを箇所ごとに確かめてから許可し、
    lock を持ったまま callback を呼ぶ箇所は fix スライスとして返す）。理由: poison は lock の中の panic のあとにしか起きないので、この確かめが §11 規則 5 の裏付けになる。
    検査のスライスで失敗の扱い（挙動）を変えず、届く箇所を隠さずに返す作りは、原則 6・9 と manifesto-check-no-host-abort の実装範囲 6 に合う。
    採らなかった案 B（`lock().unwrap_or_else(PoisonError::into_inner)` に書き換える）は、panic のあとの壊れているかもしれない状態（audit・budget・scheduler）のまま続けることになり、
    優先順位の表「構造化された停止・失敗 ＞ best-effort での実行継続」と原則 6・7 に反しうるため採らない。採るなら、状態の整合を設計した別の fix スライスで扱う。
  - **Q4=A**（状態と `order` は `ready`・73 のままにし、「順番」の文を実際の進み方に合わせる。設計 PR のレビュー指摘から出た候補）。理由: どの選択肢も実行時の経路・言語の挙動・課金・監査を変えず、
    マニフェストに反しうるものは無い。原則 6 の機械検査が早く入り、文書が実際の進み方（§6.2 の 4 は `ready` の中だけで `order` を比べ、設計時点で `audit-vm-triple-c` は `todo`）を偽らない
    （原則 6・9、優先順位の表「再現可能な検証 ＞ 根拠のない安全性の主張」）。issue #544 の具体的な指示（`ready` にする・order 73〜79・「ready になれば §6.2 の 4 のとおり回る」）にそのまま従い、
    変更がいちばん小さい（原則 8）。本スライスは `src/` 0 行の tests/ の静的検査なので tree と VM の差を増やさず、フェーズへの影響は `audit-vm-triple-c` の設計が進行の回 1 つ分あとになることに限られる。
    issue #544 の一文「フェーズより先には実装しない」とは合わず、#544 の中で両立しない 2 つの指示を、具体的な側（状態・order・回し方）で読んだ（kamonabe の `判断:` で上書きできる）。
    採らなかった案 B（`audit-vm-triple-c` の done まで実装を待たせる規則を足す）は、小節に書くだけでは PM が止まらず手順書 §6.2 か §6.7 の変更が要り、設計 PR の範囲を超えて
    スライス 1 つのために運用の規則を増やす（原則 8）ため採らない。案 C（`todo` に戻す）は、issue #544 の「設計 PR で todo → ready にし」に反し、フェーズのあいだ §6.2 の 6 は `todo` を
    フェーズのスライスに絞るので、順位を上げるという issue の目的が消えるため採らない。

### manifesto-check-no-unsafe 実装スライス（Tsumugi 自身の crate の production コードへの `unsafe` の追加を `forbid(unsafe_code)` で止める）

issue #543（kamonabe、手順書 §8 で受け入れ）を受けて、本書 §11 規則 6 を足し、その規則を機械で守る。loop-guard §4.1 の 1 段目（機械チェック）のうち、
[マニフェスト](manifesto.md) 原則 1（ホストの安定性）と 6（ホストプロセスを abort させない）に当たる。`unsafe` の中の未定義動作は §11 規則 1 の
`catch_unwind` でも捕まらず（規則 4 の「FFI UB」）、manifesto-check-no-host-abort（`tests/no_host_abort_audit.rs`）と
manifesto-check-ambient-surface（`tests/ambient_access_audit.rs`）の検出パターンにも入らないので、入る前に止める。
先行の 2 本と同じく親は AUD-022 で、置き場所も同じ並び（本書 §14 の manifesto-check 系の小節）にした。

- **前提（設計時点の main 1a9463e で確かめたこと）**:
  - `src/` 配下で `unsafe` のキーワードは 2 か所だけで、どちらも `src/embedding.rs` の `#[cfg(test)] mod` の中のテスト
    `c3_env_snapshot_is_fixed_and_isolated_from_process_env` が、edition 2024 で `unsafe` になった `std::env::set_var`・`remove_var` を呼ぶもの。
    ほかに `unsafe` を含む字句は `src/capability.rs` の関数名 `reject_if_unsafe_reparse` とそのコメントだけで、キーワードではない。
  - `#[no_mangle]`・`#[export_name]`・`#[link_section]`・`extern` ブロック（`unsafe_code` の lint が対象にするもの）は `src/` に無い。
  - `src/lib.rs` の crate attribute は `#![allow(clippy::…)]` の 3 行だけで、`src/main.rs`（`src/cli_capability.rs` はこの crate の module）と
    `src/bin/gen_builtins_doc.rs` には crate attribute が無い。`Cargo.toml` に `[lints]` は無い。
  - 3 つの crate root に下の attribute を置いた手元の確かめで、`cargo build --all-targets --all-features` と `cargo test --lib --all-features c3_env`
    （上のテストを含む）は通り、`src/value.rs`（lib）と `src/cli_capability.rs`（bin）に `unsafe {}` を足すとそれぞれ `cargo build` が
    `error: usage of an unsafe block` で失敗した。
- **やり方の選択**（issue #543 が設計役に任せた点。下の「設計役の選択」に理由）: A の `#![cfg_attr(not(test), forbid(unsafe_code))]` を採る。
  対象には `src/main.rs` と `src/bin/` を含める。
- **実装範囲**:
  1. `src/lib.rs`・`src/main.rs`・`src/bin/` の各 crate root（今は `gen_builtins_doc.rs` の 1 本）の先頭の inner attribute の並び（`//!` の doc コメントの後、最初の
     `mod`・`use`・item の前）に、`#![cfg_attr(not(test), forbid(unsafe_code))]` を 1 行置く。理由を 1 行の通常のコメントで添え、本書 §11 規則 6 を指す。
     `forbid` なので、下位の module や item で `#[allow(unsafe_code)]` に戻せない（E0453）。例外を作るにはこの attribute 自体を変える PR が要る。
  2. 新しい `tests/no_unsafe_audit.rs` を置き、次を確かめる。ファイル冒頭に、検査項目・守る原則・本書 §11 の規則・脅威モデルの TM-ID の対応表を置く。
     - crate root の列挙: `src/lib.rs`・`src/main.rs` と、`src/bin/` 直下の `*.rs` と `src/bin/*/main.rs`（Cargo の bin の自動検出の規則）。
       `src/bin/` に bin を足せば自動で対象に入る。
     - 各 crate root に、実装範囲 1 の attribute と完全に一致する行（前後の空白を除く）が、最初の `mod`・`use`・`fn`・`pub` などの item より前にある。
       コメントや文字列の中の一致は数えない（`tests/support/source_scan.rs` の `strip_literals_and_comment` を使ってよい）。
     - attribute の意味の確かめ: 実装範囲 1 の attribute（テストの定数で持ち、上の照合と同じ文字列）を先頭に置いた小さな fixture を、一時ディレクトリで
       `rustc --edition 2024 --crate-type lib --emit metadata` に通す（`rustc` は環境変数 `RUSTC` があればそれ、無ければ `PATH` の `rustc`）。
       `unsafe {}` を含む fixture と、その関数に `#[allow(unsafe_code)]` を付けた fixture は失敗し、`--test` を付けて `#[cfg(test)]` の中だけに
       `unsafe` を置いた fixture は成功する。
  3. `Cargo.toml` は変えない（`[lints.rust] unsafe_code = "forbid"` は `#[cfg(test)]` の中の `unsafe` も止めるので採らない。issue #543）。
- **観測される変化**: 無い。言語の挙動・公開 API・CLI の出力・fuel・heap・監査の値は変えない。`unsafe` を足した build が失敗するようになるだけである。
- **検査の限界**: `#[cfg(test)]` の付いたコードの `unsafe` は対象外（issue #543 のとおり）。`cargo test` の lib の unit test の build（`cfg(test)`）では
  attribute が外れるが、同じ `cargo test` が integration test と doctest のために lib と bin を `cfg(test)` 無しで build するので、production コードの `unsafe` は
  そこで失敗する（`--no-default-features` では bin `tsumugi` を作らないので、その構成では lib と `gen_builtins_doc` だけを見る）。依存 crate の中の `unsafe`（TM-012）、`benches/`・`examples/`・`tests/` の crate、build script は対象外。crate root の attribute を消す・
  弱める変更は、実装範囲 2 の照合で `cargo test` が失敗する（そのテストまで消す変更はレビューで見る）。
- **範囲外**: `src/` の production コードの書き換え（`unsafe` は今 0 か所）。`benches/`・`examples/` の crate への attribute。`Cargo.toml` の `[lints]`。
  `src/embedding.rs` のテストの `unsafe`。依存 crate の監査。`.github/`（凍結）と CI の job（今ある `cargo build`・`cargo test`・`cargo clippy` の中で止める）。
- **触る trust boundary と脅威**: 実行時の経路は変えない。守るのは [脅威モデル](threat-model.md) §6 の B3（native code 境界）の内側の Tsumugi 自身のコードで、
  §10 の TM-014 の残余リスク「FFI UB」のうち Tsumugi が自分で持ち込む分を 1 段目で閉じる。受入基準は NUS-AT-01〜03。TM-012（依存 crate）は host 責任のまま扱わない。
- **受入基準**:
  - **NUS-AT-01**（attribute の位置）: `src/lib.rs`・`src/main.rs`・`src/bin/` の全 crate root に、実装範囲 1 の attribute が最初の item より前にあり、
    1 つでも欠ける・文字列が違う・item の後ろにある・コメントの中にあるだけなら検査が失敗する。確かめ方: `tests/no_unsafe_audit.rs` で main の 3 本を照合する test と、
    文字列の入力（欠ける・`warn` に弱めた・item の後ろ・コメントの中）で判定関数を呼ぶ unit。crate root の列挙が `src/bin/` の `*.rs` と `*/main.rs` を拾う unit。
  - **NUS-AT-02**（production の `unsafe` を止める）: 実装範囲 1 の attribute の下で、`unsafe` ブロックを含む lib は `rustc` が失敗し、`#[allow(unsafe_code)]` で
    戻そうとしても失敗し、`--test` の build の `#[cfg(test)]` の中の `unsafe` は通る。確かめ方: 実装範囲 2 の fixture の test。加えて実装 PR の本文に、lib の 1 ファイルと
    `src/cli_capability.rs` に `unsafe {}` を足したときの `cargo build` の失敗を貼る（commit しない）。
  - **NUS-AT-03**（今の main で通る）: `cargo build --all-targets --all-features`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo test`
    （`src/embedding.rs` の `c3_env_snapshot_is_fixed_and_isolated_from_process_env` を含む）が通る。確かめ方: 手順書 §14.2 の機械チェックと CI。
- **想定の変更規模**: `src/` は 3 ファイルに attribute 1 行とコメント 1 行ずつで +6 行程度（`#[cfg(test)]` を除く）。テストは `tests/no_unsafe_audit.rs` が
  +100〜180 行（fixture と unit を含む）。触る仕組みは「Tsumugi 自身の crate の静的検査（crate attribute と tests/ の 1 本）」1 つで、受入基準は 3 項目。
  [開発ループ手順書](loop-runbook.md) §14.1 に収まる。done にする実装 PR で、本書の逸脱一覧の「crate root に `#![cfg_attr(not(test), forbid(unsafe_code))]` が無い」行（§11 規則 6 の未実装範囲）を削除する。
- **依存**: なし。
- **設計役の選択**（issue #543 が設計役に任せた点。spec に無い判断で公開 API・データ構造・言語挙動に影響するものは無い）:
  - **A を採る**（`#![cfg_attr(not(test), forbid(unsafe_code))]`）。理由: 検出をコンパイラの lint に任せるので、`unsafe` ブロックだけでなく `unsafe fn`・
    `unsafe impl`・`unsafe extern`・`#[no_mangle]` のような unsafe な attribute まで、文字列照合の取りこぼし（`macro_rules!` の展開先、`reject_if_unsafe_reparse`
    のような識別子との区別）無しに止められる。`forbid` は下で `allow` に戻せないので、例外は crate root の attribute を変える差分としてレビューと
    審査に必ず見える（原則 1・9、優先順位の表「再現可能な検証 ＞ 根拠のない安全性の主張」）。採らなかった B（`tests/support/source_scan.rs` を使う許可リスト方式）は、
    行単位の字句照合なので上の取りこぼしがあり、許可 0 組の検査を保つために `cfg(test)` の切り出しと識別子の境界の判定を正しく持ち続ける必要がある。
    それでも A と同じ範囲を止められないため採らない。A の弱点（attribute を消せば止まらない）は、実装範囲 2 の照合（NUS-AT-01）で `cargo test` を失敗させて補う。
  - **`src/main.rs` と `src/bin/` を含める**。理由: CLI adapter はホストの process そのもので、`unsafe` の未定義動作は lib と同じく捕まえられない（§11 規則 4）。
    今 0 か所で、足すのは 1 行ずつなので、「Tsumugi 自身の crate の production コード」を 1 つの規則で言える（原則 9）。`#[cfg(test)]` を外す形は lib と揃え、
    CLI のテストが環境変数を書き換える場合に lib と同じ扱いにする。`benches/`・`examples/` は host に配る production コードではないので含めない。
  - **置き場所は本書 §14 の manifesto-check 系の小節の並び、親は AUD-022**。理由: 規則の目標（§11）が本書にあり、先行の manifesto-check-no-host-abort（§11 規則 5 を
    裏付ける）と同じ形で §11 規則 6 を裏付けるスライスだからである。`slices.toml` の親も先行の 3 本（ambient-surface・no-host-abort・no-host-unwrap）に揃える。
  - **`order` は 120**。手順書 §8 の「それ以外」の既定（すべてのスライスより後。設計時点の最大は 119）で、issue #543 の「順番」のとおり。

### fix-link-request-budget-charge 実装スライス（`Engine::link` で `LinkRequest` の budget に source/import の count・bytes を課金し上限を判定する）

loop:drift #352 の D-62 を直す（親 REV-015）。§5 は `LinkRequest` が [実行予算・協調実行仕様](execution-control.md) の有限 `BudgetConfig` を所有し、
source/module/import の count・bytes を同文書の `BudgetUsage` へ課金すると定めるが、`Engine::link` は課金も上限判定もしない（本書の逸脱一覧の §5 の行）。
本スライスは §5 の目標の文を変えず、`Engine::link` の側を目標に合わせる。

run の課金を残すか・root を課金するか・CLI の表示・import を課金する時点は、判断役が選択（PR #494）の Q1=A・Q2=A・Q3=A・Q4=A による（下の「決定記録」）。

- **前提（設計時点の main 3b1fc4c で確かめたこと）**:
  - `Engine::link`（`src/embedding.rs` の `link_inner`・`resolve_module_imports`・`read_module_source`）は、`request.budget` を
    `link_call_context` で resolver の `CapabilityCallContext` へ deadline と `max_import_bytes`（remaining-bytes の器）として渡すだけで、
    `BudgetLedger` を作らず `charge_source`・`charge_import` を呼ばない。`LinkError::BudgetExceeded` は resolver が
    `AdapterError::Control(ControlStop::BudgetExceeded)` を返したとき（`adapter_error_to_link_error`）にしか出ない。
  - source/import の課金は run の `Link` フェーズで `ExecutionRequest` の budget に行う（tree は `src/eval.rs` の `charge_link_graph`、
    VM は `src/vm.rs` の `charge_link_graph`。root を `charge_source`、初めて展開した module ごとに `charge_source` と `charge_import`）。
    [Capability Model仕様](capability-model.md) §10 の目標の文も「課金はこれまでどおりrunの`Link`フェーズ」とする。
  - `LinkRequest::new` を呼ぶのは、CLI の 4 か所（`src/main.rs` の tree file/stdin・tree REPL・VM REPL・VM file/stdin。どれも
    `LegacyBudgetEnv` から作った同じ `BudgetConfig` を link と run の両方へ渡す）、scheduler の handle 経路（`src/engine.rs` の
    初回 poll の `Link` フェーズ。`evaluator.budget_config()` を渡す）、テストである。
  - CLI の `print_link_error` は `LinkError::BudgetExceeded` を `リンクエラー: {:?}` の Debug 表示で出す。scheduler の handle 経路の
    `link_failure_outcome` は `control_stop_to_error` で budget 系の error に写す（PR #480 の Q1=A）。
  - `BudgetLedger::new(config, cancellation)` は clock を持たず、`set_clock` しなければ deadline を判定しない。`LinkRequest` は clock を持たない。
- **実装範囲**:
  1. `Engine::link` は、engine・revision・backend の検証と step 0 の cancel の確認のあと、resolver の取得より前に、`request.budget` と
     `request.cancellation` から link 専用の `BudgetLedger` を 1 つ作る（clock は据えない）。この台帳は link の間だけ使い、`LinkedScript` にも
     run にも渡さない。
  2. root source を [実行予算・協調実行仕様](execution-control.md) §5.3 のとおり `source_count` の 1 本目として、`CompiledScript` の
     root source の生 UTF-8 byte 長で `charge_source(_, ExecutionPhase::Link)` する。import 0 件の script（resolver の有無を問わず、空 graph を返す経路）でも
     課金し、超えたら空 graph を返さず失敗する（Q2）。課金の位置は、step 1 で resolver 未 grant + import の `LinkError::Denied` を返したあと、
     import 0 件の空 graph を返す前・resolver を呼ぶ前の 1 か所とする（Q5）。したがって import があって resolver が未 grant の script は、
     root が上限を超えていても今どおり `Denied`（resolver call 0）を返す。root で超えたときも resolver call は 0 である。
  3. 各 import は、`read_module_source` で読み終えて同じ `ModuleId` の hash の照合（既解決なら `continue`）を通ったあと、UTF-8 の検証と
     module 単体の parse より前に、その module の生 byte 長で `charge_source` と `charge_import` をこの順に行う（Q4）。既解決の `ModuleId`
     （同じ module の 2 回目の import、diamond）は §5.3 の cache hit なので課金しない。
  4. 課金の `ControlStop` は既存の `adapter_error_to_link_error` と同じ写像で `LinkError` にする（`BudgetExceeded` → `LinkError::BudgetExceeded`、
     `Cancelled` → `LinkError::Cancelled`）。`BudgetExceeded.phase` は `Link` である。複数の resource が同時に超えたときの primary は
     `charge_source`・`charge_import` の既存の §7.2 の優先順位のままにする。
  5. run の `Link` フェーズの `ExecutionRequest` への課金（tree・VM の `charge_link_graph`）は変えない（Q1）。`Engine::run` が返す
     `BudgetUsage` の source/import の値も変わらない。
  6. CLI（`src/main.rs`）は `LinkError::BudgetExceeded(exceeded)` を、run の `BudgetExceeded` と同じ文言で出す（Q3）。
     `tsumugi::budget::control_stop_to_error(ControlStop::BudgetExceeded(exceeded), 0, 0)` の `TsumugiError` の message を、file/stdin は
     `exit_code_for_outcome` の `BudgetExceeded` と同じ形で stderr に出して exit 1、REPL（tree・VM）は `report_repl_error` と同じ
     `  エラー: …` の形で出して次の入力へ進む。`LinkError` は行番号を持たないので行番号は付けない。それ以外の `LinkError` の表示は変えない。
  7. `link_call_context` と `Engine::link` の doc comment の「課金しない」「器のみ」の記述を、本スライスの挙動に合わせて直す。
- **範囲外**:
  - module source を chunk で読む途中で N+1 byte を溜める前に止めること（[Capability Model仕様](capability-model.md) §10 の「Phase 3の
    module/total limit NならN+1を蓄積する前に停止する」と CAP-AT-17 の byte の境界。同仕様の逸脱一覧の C11 の行）。本スライスは読み終えた
    module の byte 長で課金する。resolver へ渡す remaining-bytes の値も変えない。
  - link 中の deadline の判定（`LinkRequest` は clock を持たず、link の台帳は deadline を見ない。resolver の `CapabilityCallContext` が
    `request.budget.deadline` を運ぶ今の形は変えない）。
  - imported module record・AST の heap の課金（execution-control §5.3 の heap は run の `Link` フェーズの課金のまま）。
  - link の課金の監査 event（[決定性・実行時監査仕様](determinism-and-audit.md)。`Engine::link` は監査 event を出さない今の形のまま）。
  - REPL の session 累積の budget（逸脱一覧の REPL の budget の行。fix-repl-submission-budget）。link の台帳は submission ごとに作るので、
    REPL で前の submission が展開した module を再び import すると、link では課金し run では cache hit として課金しない。
  - `ExecutionOutcome` に `LinkError` を足すこと（逸脱一覧の 1 行目）。
  - §5 末尾の「`create_execution`からlinkする場合も同じrequest budget/controlを共有し、別の計数系を作らない」。scheduler の handle 経路
    （`src/engine.rs` の初回 poll）は `evaluator.budget_config()` から `LinkRequest` を作るので、本スライスの後も link の台帳は handle の
    台帳と別に作られる。同じ `BudgetConfig` で判定するので上限は緩まないが、同じ handle の台帳で link を進める形は、
    [実行予算・協調実行仕様](execution-control.md) の逸脱一覧の `create_execution` の行（`LinkOptions` が無く、Link を初回 poll で行う）の
    直し方で扱う。本スライスの done で削除するのは本書の逸脱一覧の §5 の行（`Engine::link` が課金も上限判定もしない）だけである。
  - 既解決の `ModuleId` を 2 回目に import するとき、resolver を呼んで source を読み終えてから hash 照合で skip する今の読み込み
    （`resolve_module_imports`）。この読み込みは課金しない（§5.3 の cache hit）。読み込みの量を上限で抑えることは、上の chunk の途中で
    止める規定（C11）と同じ扱いで範囲外に残す。
- **観測される変化**:
  - `LinkRequest` の budget の source/import の上限を超える script は、`Engine::link` が `Err(LinkError::BudgetExceeded(_))` を返す
    （D-62 の再現: import_count=0 で 1 module を import すると、今は `Ok`、変更後は `ImportCount` の `BudgetExceeded`）。
  - CLI は link と run に同じ budget を渡すので、`TSUMUGI_MAX_*` の source/import の上限を超える実行は run の `Link` フェーズでなく link で止まる。
    stderr の文言（`import の本数が上限を超えました` など）と exit code は変わらず、行番号の接頭辞（`N行目: `）が付かなくなる。
    ただし REPL（tree・VM）の session 累積の `TSUMUGI_MAX_SOURCE_BYTES`・`TSUMUGI_MAX_SOURCE_COUNT` の超過（各 submission は上限内で、
    累積で超えるもの）は、link の台帳が submission ごとなので link では止まらず、今どおり run で止まる（範囲外の REPL の項）。
    submission 単体で上限を超えるとき、VM REPL は link で止まるので、その submission で `charge_link_graph` まで進まない。
  - scheduler の handle 経路は、初回 poll の link で超えたとき、既存の `link_failure_outcome` の budget 系の error になる（今は run 側の課金で同じ種類の error）。
  - 上記以外の既存テストの期待値は変えない。変える必要が出たら実装を止めて判断待ちにする。
- **受入基準（fix-link-request-budget-charge）**:
  - **LRB-AT-01**（import の課金と境界）: `LinkRequest` の budget の `max_import_count`・`max_import_bytes`・`max_source_count`・
    `max_source_bytes`・`max_single_source_bytes` のそれぞれで、N（ちょうど）なら `Engine::link` が `Ok`、N+1 相当なら
    `Err(LinkError::BudgetExceeded(e))` で `e.resource` がその resource、`e.phase` が `Link` になる。D-62 の再現（import_count=0・import_bytes=1 で
    1 module を import）は `Err` になる。確かめ方: `src/embedding.rs` の link の unit test（既存の in-memory resolver の helper を使う）。
  - **LRB-AT-02**（root の課金と `Denied` との順序）: root source が `max_single_source_bytes` を超える script と `max_source_count = 0` の budget は、import 0 件でも
    `Engine::link` が `BudgetExceeded`（`SingleSourceBytes`・`SourceCount`）を返し、import を含む script（resolver は grant）では resolver の呼び出しが 0 回である。
    resolver が未 grant のときは、「import 0 件 + root が上限を超える」が `BudgetExceeded`、「import あり + root が上限を超える」が `LinkError::Denied`（resolver call 0）になる（Q5）。
    確かめ方: 呼び出しを数える resolver を使う unit test と、`CapabilitySet::empty()` で link する unit test。
  - **LRB-AT-03**（数え方と順序）: 同じ module を 2 回 import する script と diamond の graph で、import 1 本ぶんの上限（`max_import_count` = 異なる module の数）なら
    `Ok` になる（cache hit を数えない）。UTF-8 でない module と構文の不正な module は、`max_import_bytes` がその module の byte 長より小さければ
    `InvalidModule` でなく `BudgetExceeded` になる（parse の前に課金する）。上限内で link と run を通した `Engine::run` の `BudgetUsage` の
    source/import の値は今と同じである（`tests/differential.rs` の source/import の一致の test が変更なしで通る）。確かめ方: unit test と `cargo test`。
  - **LRB-AT-04**（CLI、tree・VM の両方）: `tests/integration.rs` の `import_count_limit_gates_file_execution`（`for use_vm`）と REPL の
    `TSUMUGI_MAX_SINGLE_SOURCE_BYTES`・`TSUMUGI_MAX_SOURCE_BYTES` の test が期待値を変えずに通る。加えて、tree・`--vm` の file/stdin と REPL で
    link で止まる上限超過（例: `TSUMUGI_MAX_IMPORT_BYTES=1`）の stderr に budget の文言が出て `リンクエラー:` が出ず、file/stdin は exit 1、
    REPL は次の入力へ進むことを subprocess test で確かめる。
  - **LRB-AT-05**（handle 経路）: scheduler の handle 経路で `max_import_count = 0` の budget の import が、初回 poll の link で budget 系の error
    （kind `source_limit`）になり 1 文も実行しない。確かめ方: `tests/scheduler_api.rs` に、実際の resolver（`BudgetStopResolver` のような
    resolver 側の停止でなく link 側の課金）で確かめる test を足す。
- **想定の変更規模**: 本体（`#[cfg(test)]` を除く `src/`）は `src/embedding.rs` が +30〜60 行（台帳の作成、root と各 module の課金、
  doc comment）、`src/main.rs` が +15〜30 行（`LinkError::BudgetExceeded` の表示を file/stdin と REPL で分ける）。テストは unit test と
  subprocess test で +150〜250 行。受入基準は 5 項目、触る仕組みは「link 層の budget 課金」1 つ（CLI の変更はその結果の表示だけ）で、
  [開発ループ手順書](loop-runbook.md) §14.1 に収まる。done にする実装 PR で、本書の逸脱一覧の §5 の `LinkRequest` の budget の行を削除する。
  範囲外に残すもの（link 中の deadline、chunk の途中の N+1）はそれぞれ既存の行・延期先（C11）で追えるので、新しい行は足さない見込み。
- **依存**: なし。
- **決定記録**（判断役が選択（PR #494））:
  - **Q1=A**（run の `Link` フェーズでの `ExecutionRequest` の budget への課金を残し、link は link 専用の台帳で上限を判定する）。
    理由: `LinkRequest` と `ExecutionRequest` はそれぞれ有限 `BudgetConfig` を所有する別の request である（§5・§6）。link が link の台帳で上限を判定し、
    run が自分の budget に課金し続ければ、§5 の目標（link での課金と判定）を満たしつつ、[Capability Model仕様](capability-model.md) §10 の目標の文
    「課金はこれまでどおりrunの`Link`フェーズ」と [実行予算・協調実行仕様](execution-control.md) §5.3 の run の usage、tree・VM の `charge_link_graph` の一致
    （[マニフェスト](manifesto.md) 原則 5）を変えずに済む。目標の章を動かさない最小の変更でもある（原則 8）。台帳は別々なので、1 つの台帳が同じ source を
    2 度数えることは無い。採らなかった案 B（run 側の課金をやめ link だけで課金する）は、`LinkedScript` を link とは別の budget を持つ `ExecutionRequest` で
    何度でも run でき、run は保持した source を毎回再 parse・展開する（capability-model §10）ので、ホストがその execution に付けた source/import の上限が
    判定されず `BudgetUsage` からもその消費が消えるため、原則 3・7 に反しうるとして採らない（目標の章 2 か所の書き換えも要る）。
  - **Q2=A**（root を `source_count` の 1 本目として、resolver を呼ぶ前に link で課金する。import 0 件でも課金する）。理由: execution-control §5.3 は
    「`source_count`はrootを1として」数え、§5 は `LinkRequest` の budget に source の count・bytes を課金するとする。root を 1 本目に数えれば、同じ budget に
    対する判定が link と run で同じ数え方になる（原則 5）。root の課金は resolver を呼ぶ前なので、超えたら resolver call 0 で止まる（原則 1・3）。
    採らなかった案 B（import だけ課金する）は、link の `source_count`・`source_bytes`・`max_single_source_bytes` が root を欠いて §5 の逸脱が一部残り、
    同じ上限でも link と run で判定が 1 本ずれるため採らない。
  - **Q3=A**（CLI は `LinkError::BudgetExceeded` を run の `BudgetExceeded` と同じ文言で出し、行番号は付けない）。理由: §12 の結果表は `LinkError` も
    `BudgetExceeded` も file/stdin は 1、REPL は「表示し次入力へ」である。CLI は link と run に同じ budget を渡す（`src/main.rs` の 4 か所）ので、同じ超過が
    止まる場所だけが run から link へ移る。同じ文言なら利用者に見える失敗の種類が変わらず（原則 5・6）、`import_count_limit_gates_file_execution` の期待値
    （行番号は見ていない）も変わらない。handle 経路の `link_failure_outcome`（`control_stop_to_error` で budget 系の error、PR #480 の Q1=A）とも揃う。
    採らなかった案 B（今の `リンクエラー: {:?}` のまま）は、内部の型の Debug 表示が利用者に出て、同じ予算超過が入口（handle 経路と CLI）で違う形になり、
    既存テストの期待値も変えることになるため採らない。
  - **Q4=A**（各 import は、読み終えて同じ `ModuleId` の hash 照合を通ったあと、UTF-8 検証と module 単体 parse の前に `charge_source`→`charge_import` で課金する）。
    理由: 上限を超えた module に UTF-8 検証と parse の仕事をさせない（原則 1・3、優先順位の表「制御可能な最悪時負荷」）。順序は run の `charge_link_graph` と
    同じ source → import で、同時超過の primary は execution-control §7.2 の順のまま。hash 照合のあとなので、既解決の `ModuleId` は §5.3 の cache hit として
    数えない。採らなかった案 B（parse が通ったあとに課金する）は、反しはしないが、上限を超えた大きな module でも parse まで進み、予算で止めるべき入力に
    余分な仕事をする。不正な module を先に `InvalidModule` で返せる利点は、予算内に直せば同じ診断が得られるので小さく、採らない。
  - 判断の外の気付き（判断役のコメント）を受け、handle 経路の link の台帳と §5 末尾の「別の計数系を作らない」の関係、既解決の `ModuleId` の再読み込みの扱いを
    範囲外に明記した。
  - **Q5=B**（import があって resolver が未 grant の script は、root の予算超過より先に今どおり `Denied` を返し、root の課金はそのあとの 1 か所で行う。
    設計 PR のレビュー指摘から出た候補）。理由: A・B ともマニフェストに反しうる点は無い（どちらも resolver call 0 で、`Denied` の経路は何も読まず何も実行しない。原則 2・3）ので、
    spec の既存の決定との一貫性と変更の小ささで比べた。目標の章は resolver 未 grant + import を条件なしの terminal `Denied` と定めている（§5「resolver capabilityなしでimportがあれば
    resolver call 0で terminal `Denied`とする」、[Capability Model仕様](capability-model.md) §19 の CAP-AT-16、同 §14 の CLI の文、同 §18 の fix-handle-import-from-link の実装範囲 1 が書く
    `Engine::link` の規則の順）。B はこれらをそのまま保ち、本小節の「§5 の目標の文を変えず」とも合う。粗い capability の確認を budget の判定より先に置く順は、
    [次期意味論・実装決定](semantic-decisions.md) §3.7 の host function の行（symbol/arity → capability → host-call 回数 budget）と同じ向きである（原則 5）。今の main ではこの入力は
    link の `Denied` で止まるので、B は観測される結果を変えない（原則 8）。権限の欠如の診断が上限の設定に左右されない（原則 2・6）。
    課金の位置は、`Denied` を返したあと・import 0 件の空 graph を返す前の 1 か所に置けるので B でも経路ごとに分かれず、実装範囲 1 の「台帳は resolver の取得より前に作る」と
    Q2=A の「root の課金は resolver を呼ぶ前」とも両立する。採らなかった案 A（root の課金を step 1 より前に行い、`BudgetExceeded` を `Denied` より先に返す）は、反しはしないが、
    残る利点（root の超過が capability によらず同じ結果になる）が、目標の章の上の文に「予算内の script では」という条件を足す重さを上回らないため採らない。
    判断の外の気付き（判断役のコメント）を受け、課金の位置を 1 か所として実装範囲 2 に書き、LRB-AT-02 に resolver 未 grant の 2 つの場合を分けて足した。

### fix-repl-submission-budget 実装スライス（REPL の各 submission を、その submission の budget で数え直して実行する）

loop:drift #352 の D-67 を直す（親 REV-007）。§12 の「REPLのbudget」は、REPL の各 submission を 1 execution とし、その submission の
`ExecutionRequest` が所有する有限 budget で実行すると定める（§6、[実行予算・協調実行仕様](execution-control.md) §3・§13）。tree REPL
（`run_for_repl`）は 2 回目以降の submission で fuel だけを戻し、ほかの使用量を session の累積のまま持ち越す（本書の逸脱一覧の REPL の budget の行）。
本スライスは §6・§12 の目標の文を変えず、REPL の budget の扱いを目標に合わせる。累積の扱い（§12 が「fix スライスの設計で決める」とした点）と
VM REPL を含めるかは、判断役が選択（PR #496）の Q1=A・Q2=A による（下の「決定記録」）。

- **前提（設計時点の main ba9e88a で確かめたこと）**:
  - `Engine::run_for_repl`（`src/embedding.rs`）は `run_guarded(.., repl = true)` を通り、`install_execution_state` は同じ context の 2 回目以降の
    submission（`ExecutionContext.repl_budget_installed`）で `Evaluator::rearm_budget_for_repl`（`src/eval.rs`）→ `BudgetLedger::rearm_for_repl_submission`
    （`src/budget.rs`）を呼ぶ。これは request の `BudgetConfig`・clock・cancellation token を据え直し、`reset_fuel` で fuel の committed・reserved
    だけを 0 に戻す。committed・reserved のほかの counter（string・source・import・input・output・host）と `peaks`、heap 台帳（live と peak）は持ち越す。
    1 回目の submission は facade の `Engine::run` と同じ `reset_budget`（台帳を作り直す）を通る。
  - VM REPL（`src/main.rs` の `run_repl_vm`）は Engine API の run を通らず、session の `Vm`（`Vm::new_repl_with_budget(budget_env.vm_budget())`）が
    1 本の `BudgetLedger` を持つ。`Vm::run_repl_chunk`（`src/vm.rs`）は submission ごとに `reset_fuel` だけを呼ぶ。この差は
    [実行予算・協調実行仕様](execution-control.md) の逸脱一覧の D-136 の行が持つ。VM REPL の source/import は、CLI の `execute_repl_submission_vm` が
    `run_repl_chunk` の**前**に `Vm::charge_link_graph`（root と import の `charge_source`・`charge_import`、module record の heap 課金）で同じ台帳へ課金する
    （tree は link が別の台帳を使い、run の `install_execution_state` で据え直してから `charge_link_graph` するので、この順の問題は無い）。
  - heap 台帳の live 上限は `BudgetConfig` と別に `AllocationLedger` の `limit` が持ち、`set_max_live_heap_bytes` → `set_limit` だけが変える。
    今の `rearm_for_repl_submission` は `self.config` を差し替えるだけで heap 台帳の limit を据え直さない（1 回目の submission の値のまま）。
    VM の `Vm::new_repl_with_budget` の台帳も同じである。
  - heap 台帳は tracked な値（collection・cell・token）が `HeapLedgerWeak` で参照し、値の drop で release する。tree・VM とも、前の submission の
    artifact token（tree は `charge_linked_ast` の `ast_token`・`body_tokens`、VM は `chunk_tokens`）を release してから今回ぶんを Link で課金する。
    この release は、tree は `charge_link_graph` の最後の `charge_linked_ast` の中、VM は `run_repl_chunk` の中で行い、どちらも source・import・
    module record の課金より後である。
    REPL の context に残る変数・closure・collection と、展開済み module の record（`graph_record_tokens`）は live のまま残る。
  - CLI の 4 本の subprocess test（`tests/integration.rs` の `source_bytes_cumulative_limit_gates_across_inputs_in_both_engines`・
    `output_calls_limit_gates_print_in_both_engines`・`output_bytes_limit_gates_print_in_both_engines`・
    `string_bytes_cumulative_limit_gates_shared_builtin_in_both_engines`）は、tree・VM とも 1 行ずつの submission の
    累積で上限を超えることを期待値として固定している。
  - `tests/differential.rs` の REPL 継続の harness（`tree_usage_per_input` は `Evaluator::run_repl_submission` で台帳を一度も据え直さず、
    `vm_usage_per_input` は `charge_link` → `run_repl_chunk`）は、I/O・string・source の counter を入力ごとに tree・VM で突き合わせる。
  - [実行予算・協調実行仕様](execution-control.md) §5.2 は、context に以前から残る値を新 execution の baseline live heap とし、上限を超えれば
    1 文も実行せず `BudgetExceeded(HeapBytes)` とする。
- **実装範囲**:
  1. `BudgetLedger` に、REPL の submission の開始で使う操作を 1 つ置く（`rearm_for_repl_submission` を置き換える）。request の `BudgetConfig`・clock・
     cancellation token を据え、`committed`・`reserved` の全 counter（fuel を含む）と `peaks` を 0 に戻し、heap 台帳は作り直さずに peak だけを
     その時点の live に戻し、heap 台帳の live 上限を据えた `BudgetConfig` の `max_live_heap_bytes` に据え直す（`AllocationLedger::set_limit`）（Q1=A）。
     live heap はその submission から到達できる値の量なので持ち越し、§5.2 の baseline として扱う。
     監査の集約器（`BudgetChargeAccumulator`）も submission の境界で空にする。台帳の操作は artifact token を持たないので、呼ぶ側（2・3）が
     前の submission の artifact token を**先に** release してから 1 の操作を呼ぶ（peak を live に戻す時点の live に前の artifact を含めない）。
  2. tree REPL（`install_execution_state` の `repl && repl_budget_installed` の経路と `Evaluator::rearm_budget_for_repl`）は 1 の操作を使う。
     `Evaluator` 側の rearm で前の submission の `ast_token`・`body_tokens` を先に release してから 1 の操作を呼ぶ。
     返す `ExecutionOutcome` の `BudgetUsage` は、その submission だけの使用量と、その時点の live heap になる。
  3. VM REPL は、submission ごとに 1 の操作を `Vm::charge_link_graph` より**前**に呼ぶ（CLI が submission ごとに呼ぶ `Vm` の入口に置く。
     `run_repl_chunk` の中に置くと、その submission の source/import の使用量が消え、source の上限が前の submission の使用量を残したまま判定される）。
     この入口で前の submission の `chunk_tokens` を先に release してから 1 の操作を呼ぶ。
     `run_repl_chunk` の `reset_fuel` は 1 の操作に含まれるので外してよい。config は CLI が submission ごとに `budget_env.vm_budget()` から作って渡す
     （VM REPL は clock を持たないので、clock・deadline の扱いは今と同じ）（Q2=A）。受け取る入口の形は実装で決めてよい。
  4. context に残る live heap が submission の `max_live_heap_bytes` を超えるときは、Link の最初の heap 課金（import があれば module record、無ければ artifact token）で
     `BudgetExceeded(HeapBytes)` になり、1 文も実行しない（§5.2）。前の submission の artifact token は 2・3 のとおり先に release する。
     別の走査は足さない（live の持ち越しが baseline を兼ねる）。context は poison せず、REPL は §12 の結果表のとおり表示して次の入力へ進む。
  5. `run_for_repl`・`rearm_budget_for_repl`・`run_repl_chunk`・CLI の `execute_repl_submission` の doc comment とコメントにある
     「session 累積」「fuel のみ reset」の記述を、submission ごとの budget の記述に直す。
  6. CLI の 4 本の subprocess test の期待値を、submission ごとの判定に合わせて書き直す（RSB-AT-04）。`tests/differential.rs` の REPL 継続の harness
     （`tree_usage_per_input`・`vm_usage_per_input`）を、tree・VM とも CLI の流れのとおり submission ごとに台帳を据え直す形に直し、入力ごとの
     counter の突き合わせが通るようにする。
- **範囲外**:
  - scheduler の handle 経路と alpha の `Engine::execute`・`execute_repl_submission`（`src/engine.rs`）が execution ごとに使用量を数えない件
    （execution-control の逸脱一覧の D-136 の行のうち scheduler の部分。fix-execution-budget-usage-fresh）。
  - facade の `Engine::run` が context に残る値を baseline として課金しない件（D-137。fix-link-context-baseline-charge）。facade は run ごとに台帳を
    作り直すので、本スライスの live の持ち越しとは仕組みが違う。
  - REPL で前の submission が展開した module を再び import したとき、link では課金し run では cache hit として課金しない差
    （fix-link-request-budget-charge 小節の範囲外の項）。
  - session 全体の使用量の上限（submission をまたぐ合計の上限）。目標の章に無く、本スライスでは足さない（Q1 の案 C）。
  - VM REPL の Engine API への統合（E9 の残り）と、scheduler 側の `ExecutionContext::reset_step_budget` の削除（fix-scheduler-context-reset-step-budget）。
- **受入基準（fix-repl-submission-budget）**:
  - **RSB-AT-01**（使用量を submission ごとに数える、tree）: 同じ `ExecutionContext` で `run_for_repl` を 2 回呼ぶと、2 回目の outcome の
    `BudgetUsage` の `committed`・`reserved`・`peaks` が、同じ source を新しい context で 1 回目として実行したときと一致する（live heap と
    peak heap は除く）。確かめ方: `src/embedding.rs` の unit test（print・文字列の連結・source を含む submission）。
  - **RSB-AT-02**（その submission の上限で判定する、tree）: submission 1 を緩い budget で `print` 3 回、submission 2 を `max_output_calls = 2` で
    `print` 2 回にすると submission 2 は `Completed` になる。submission 3 を `max_output_calls = 1` で `print` 2 回にすると
    `BudgetExceeded`（`OutputCalls`）になり、submission 4 を緩い budget にすると `Completed` に戻る。確かめ方: unit test。
  - **RSB-AT-03**（live heap の持ち越しと baseline）: submission 1 で大きな List を変数に残すと、submission 2 の `BudgetUsage.live_heap_bytes` は
    その List の分を含み、`peak_heap_bytes` は submission 1 の途中の一時的な最大値を含まない。submission 2 の `max_live_heap_bytes` を残した live より
    小さくすると、1 文も実行せず（`print` が出ない）`BudgetExceeded`（`HeapBytes`）になり、context は poison されず、submission 3（緩い budget）で
    その変数を読める。submission 1 の AST（VM は chunk）が大きいとき、submission 2 の `peak_heap_bytes` はその artifact の分を含まない。確かめ方: tree は unit test、VM は `src/vm.rs` の unit test（submission ごとに実装範囲 3 の `Vm` の入口 → `charge_link_graph` → `run_repl_chunk` を回す）。
  - **RSB-AT-04**（CLI、tree・VM の両方）: 上の 4 本の subprocess test を、1 行ずつの submission がそれぞれ上限内なら累積で上限を超えてもエラーに
    ならず、1 つの submission（ブロックで複数行をまとめた入力）が上限を超えると今と同じ文言のエラーを出して次の入力へ進む、という期待値に書き直す
    （`TSUMUGI_MAX_SOURCE_BYTES`・`TSUMUGI_MAX_OUTPUT_CALLS`・`TSUMUGI_MAX_OUTPUT_BYTES`・`TSUMUGI_MAX_STRING_BYTES`）。`for use_vm in [false, true]` で両方とも同じ期待値で通る。
  - **RSB-AT-05**（VM REPL の使用量、Q2=A）: 実装範囲 3 の流れ（submission ごとに、開始の操作〔実装範囲 3 の `Vm` の入口〕→ `charge_link_graph` →
    `run_repl_chunk`）を 2 回回したあとの台帳の `committed`・`peaks` が 2 回目の submission の分〔source/import を含む〕だけになり、
    tree の RSB-AT-01 と同じ source で fuel 以外の counter が一致する。確かめ方: `src/vm.rs` の unit test か `tests/differential.rs`。
- **想定の変更規模**: 本体（`#[cfg(test)]` を除く `src/`）は `src/budget.rs` が +20〜40 行（submission の開始の操作、heap 台帳の peak を live に戻す操作、
  `rearm_for_repl_submission` の置き換え）、`src/eval.rs` が ±10〜20 行、`src/embedding.rs` が ±20〜40 行（主に doc comment）、`src/vm.rs` が +5〜15 行、
  `src/main.rs` が ±10〜20 行（VM REPL の submission ごとの config とコメント）で、合計 60〜140 行。テストは unit test と subprocess test で +150〜250 行
  （既存 4 本の書き直しと differential の harness の直しを含む）。受入基準は 5 項目、触る仕組みは「REPL の submission の開始での budget 台帳の据え直し」1 つ（tree・VM は同じ台帳の操作を
  呼ぶだけ）で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。done にする実装 PR で、本書の逸脱一覧の REPL の budget の行を削除し、
  [実行予算・協調実行仕様](execution-control.md) の逸脱一覧の D-136 の行から VM REPL の文を削る（延期先を本スライスに付け替える書き換えは設計 PR #496 で済ませた）。
- **依存**: なし。
- **決定記録**（判断役が選択（PR #496））:
  - **Q1=A**（使用量〔committed・reserved の全 counter と peaks〕は submission ごとに 0 から数え、heap 台帳は作り直さず live heap を持ち越して baseline とし、
    peak だけを live に戻す）。理由: [実行予算・協調実行仕様](execution-control.md) §13「budgetの使用量はexecutionごとに新しい`BudgetUsage`で数え」
    「REPLの各入力は1 executionとし、execution間ではcontextだけを引き継ぐ」と、本書 §6・§12（各 submission の `ExecutionRequest` が有限 budget を所有する）に合う。
    同 §2 の heap の定義（execution から到達可能な live byte 数）と §5.2（context に残る値は新 execution の baseline live heap で、超えたら 1 文も実行せず
    `BudgetExceeded(HeapBytes)`）を、context に残る値を上限で判定し続ける形で満たす（[マニフェスト](manifesto.md) 原則 3、優先順位の表「制御可能な最悪時負荷」）。
    台帳の操作 1 つで済み、別の走査や新しい設定を足さない（原則 8）。採らなかった案 B（facade の `Engine::run` と同じく submission ごとに台帳を作り直す）は、
    `reset_config_with_token` が台帳ごと作り直すので context に残る tracked 値が新しい台帳に課金されず、execution-control の逸脱一覧の D-137 の行と同じ穴
    （残した heap が以後の submission の `max_live_heap_bytes` で判定されない）が REPL にも開き、原則 3 に反しうるため採らない。採らなかった案 C
    （submission ごとの上限に加えて session 累積の上限も持つ）は、原則には反しないが、目標の章（§6・§12・execution-control §13）に無い session budget の設定と
    API を足すことになり、host は submission ごとに budget を渡し live heap は A でも持ち越して判定されるので、足す重さが上回らない（原則 8）。
  - **Q2=A**（VM REPL〔`Vm::run_repl_chunk`〕の同じ差も本スライスで直し、tree・VM が同じ `BudgetLedger` の操作を呼ぶ。fix-execution-budget-usage-fresh の
    範囲は scheduler の handle 経路だけにする）。理由: 原則 5（意味論・エラー・資源消費が backend ごとに変わることを許容しない）と優先順位の表「一貫した意味論」、
    execution-control §2 不変条件 5（tree と VM で同じ script・入力・budget なら同じ charge 列）、§13（legacy env の上書きを tree/VM の file・stdin・REPL の
    全経路へ同じく適用）に照らし、同じ入力・同じ上限で tree と VM の REPL の結果が違う期間を作らない。VM の分は小さく（`src/vm.rs` +5〜15 行、受入基準・仕組みの
    数は変わらない）、CLI の 3 本の test を `for use_vm` の同じ期待値で確かめられる（原則 9）。採らなかった案 B（tree REPL だけを直し、VM REPL は
    fix-execution-budget-usage-fresh に残す）は、スライスの境界を変えずに済むが、そのスライスが済むまで CLI の REPL の予算超過の観測が engine ごとに分かれ
    test の期待値も engine 別になる。差は逸脱一覧で追えるのでマニフェストに反するとまでは見ないが、いま揃っている tree・VM の REPL の観測を新たにずらすことになり、
    原則 5 に照らして A に劣る。

### embed-host-example 実装スライス（Rust の host から組み込む例を `examples/` に置き、`cargo test` で動かす）

issue #548 を受け入れて足した（依頼の 3）。依頼の 1・2 は[検証・リリース・運用設計](verification-release-operations.md)の robustness-seed-a に置く。
EMB-AT-01 は「importなしpublic exampleがlow-level moduleなしでcompile→link→runできる」で、本スライスの例がその public example になる。

- **実装範囲**:
  1. `examples/embed_host.rs` を足す。crate root で公開された型だけ（`tsumugi::EngineBuilder`・`EmbeddingEngine`・`EmbeddingRequest`・`EmbeddingContext`・`CapabilitySet`・`Output`・
     `HostFunctionRegistry`・`BudgetConfig`・`InMemoryAuditSink` など。`tsumugi::eval`・`tsumugi::vm`・`tsumugi::compiler` などの low-level module と `unstable-bytecode` の feature に頼らない）で、次を順に行う。
     - `EngineBuilder` で `Backend::TreeWalk` の engine を作る（VM は host function を受け付けない。本書の逸脱一覧の `HostFunctionsWithExperimentalBackend` の行）
     - host function を 1 つ登録する（引数の数・cost・audit の値の扱いを descriptor に書く。外部に作用しない純粋な関数にする）
     - audit sink（`InMemoryAuditSink`）を付ける
     - capability は stdout（メモリへ書き込む `Output` の実装）だけを grant する。`import` は使わない
     - 有限の `BudgetConfig` と deadline clock で `ExecutionRequest` を作り、`compile`→`link`→`run_audited`（または `run`）で実行する
     - script は host function を呼んで結果を `print` する。もう 1 本、fuel が足りずに `BudgetExceeded` で止まる script を同じ engine で流す
     - `main` は stdout・outcome・監査 event の種類の列を表示する。この処理は `pub fn run_example() -> <結果の型>` の形で `main` から切り分ける
  2. `cargo test --all-features --locked`（CI と同じ）でこの例を動かし、結果を確かめるテストを足す（`tests/embed_host_example.rs` から例のファイルを取り込む形か、`Cargo.toml` の `[[example]]` の `test = true` の形かは実装で選び、PR 本文の「仕様外で判断した点」に書く）。
  3. `--no-default-features` で例が build できることを確かめる（low-level module に頼らないことの確かめ。既存の `tests/no_default_features_build.rs` の検査に例を足すか、実装 PR で手元で確かめて本文に書く）。
  4. Phase の完了 gate との結びつき: 例のテストを EMB-AT-01 を満たすテストにする。`docs/phase-gates.toml`（[検証・リリース・運用設計](verification-release-operations.md) §19）が main にあり、EMB-AT-01 の行があれば、
     その行の `tests` に足し、`open` に本スライスの id があれば外す（[ドキュメント運用ガイド](documentation-guide.md)「実装スライスの運用」の ready → done の行）。
     一覧がまだ無ければ（phase-gates-a は issue #560 で `blocked`）、一覧は作らず、phase-gates-a が EMB-AT-01 の行を作るときにこのテストを紐づける材料として PR 本文にテスト名を書く。
  5. done にする PR で本書の逸脱一覧の EMB-AT-01 の public example の行を消す。
- **範囲外**: VM backend での例（host function を受け付けない）。import・resolver・filesystem・環境変数など stdout 以外の capability。協調実行（`ExecutionHandle` の poll・pause・resume）。
  README・`docs/` への使い方の文章（例のファイルの冒頭のコメントに手順を書くだけにする）。`docs/phase-gates.toml` を新しく作ること（phase-gates-a の範囲）。
- **受入基準（embed-host-example）**:
  - **EHX-AT-01**（例が動く）: `cargo test` が例を動かし、host function の結果を含む stdout・`Completed` の outcome・監査 event の種類の列（`ExecutionStarted` で始まり `Terminal` で終わる）が、
    固定の期待と一致する。登録した host function の呼び出しの event が出るかは今の実装のまま固定し、出ないことは期待に書かない（host boundary の監査は audit-host-boundary-scope の範囲）。確かめ方: 足すテスト。
  - **EHX-AT-02**（budget）: 同じ engine で流す fuel の足りない script が `BudgetExceeded` で止まり、host process は続き、その後の run も動く。確かめ方: 足すテスト。
  - **EHX-AT-03**（low-level module なし）: 例が crate root の公開型だけを使い、`--no-default-features` で build できる。確かめ方: 実装範囲の 3。
  - **EHX-AT-04**（EMB-AT-01）: 例のテストが EMB-AT-01 を満たすテストとして、`docs/phase-gates.toml` の行か（一覧があるとき）、実装 PR の本文（一覧がまだ無いとき）に挙がる。確かめ方: レビュー役が見る。
- **想定の変更規模**: `src/` の差分は 0 行。`examples/embed_host.rs` +120〜200 行、テスト +60〜120 行。触る仕組みは埋め込み API の利用例 1 つ、受入基準は 4 項目で、
  [開発ループ手順書](loop-runbook.md) §14.1 に収まる。言語の挙動・課金・監査を変えないので、§14.1 の tree と VM の規則は当たらない（VM は host function を受け付けず、例は tree の engine だけを使う）。
- **触る trust boundary と脅威**: B2（認可境界）・B3（native code 境界）・B5（情報流出境界）を、公開 API の正しい使い方の例として通る。実行時の挙動は変えない。
  例は stdout だけを明示に grant し（TM-001 の ambient 権限を持たない。CAP-AT の既存の受入試験のまま）、host function は外部に作用しない純粋な関数にする。
  監査 event に載せる値は descriptor の audit の値の扱いに従う（R-1 の既存の redaction の受入試験のまま）。この例のために受入基準を増やさない。
- **後のスライスによる固定値の更新（経緯の記録。小節の上の本文はこのスライスの時点の記録のまま）**: [決定性と監査](determinism-and-audit.md) の fix-heap-charge-audit-notify（heap の確保・解放を全経路で `BudgetCharged` の accumulator へ通知する）で、EHX-AT-01 の `tests/embed_host_example.rs` が固定する監査 event の種類の列の `BudgetCharged` の件数を、heap の確保の通知で HeapBytes の行が増える分だけ直す（ほかの種類・順と、stdout・outcome の期待は変えない）。判断役が選択（issue #662、Q1=A）。更新前後の値は、そのスライスの実装 PR 本文とテストのコメントに残る。

### phase1-emb-gate-cli-args-exit 実装スライス（Phase 1 の gate の EMB-AT-15・EMB-AT-16 の行に、CLI の引数の転送と exit code の写像を subprocess で確かめるテストを置く）

週次計画 #707 の P-5（「まだ無いスライス」のうち EMB-AT-15・EMB-AT-16 の行を満たすテストを足すスライス。PM が分割で `todo` に切った）から設計した。
目標は §12（CLI grammar・script 引数・結果表の exit code）と §15 の EMB-AT-15「CLI引数0/1/複数/`--`/非UTF-8がAUD-018契約どおりで、Engine APIの`ExecutionRequest.arguments`へ転送される」・
EMB-AT-16「実装済みoutcomeのCLI exit mappingをsubprocess完全一致検証」、§16 の Phase 1「E8aでCLIのtree/VM両経路をEngine APIだけへ統合し、基本引数転送を行う」である。
`docs/phase-gates.toml` の Phase 1 の 2 行はどちらも `tests = []` で、`note` が足りない部分（EMB-AT-15 は引数 1 個のテストが無いこと、EMB-AT-16 は `Exited` 以外の outcome の subprocess の
完全一致検証が無いこと。PR #559 の Q1=A）を書いている。

本スライスは、原文の要素のうち今の CLI で確かめられるものをすべて subprocess（と、Engine API を通ることについては bin の単体テスト）で確かめ、行の `tests` に置く。
今の CLI で確かめられない要素（下の判断の候補 Q1・Q3）は、推奨案の形で後続の `todo` スライスに分け、行の `open` に置く。推奨案のとおりなら、本スライスのあとも 2 行は「満たした」に数えない
（残りの要素が `open` で見える）。小節は推奨案（Q1=A・Q2=A・Q3=A）の形で書いた。判断役は推奨案どおり Q1=A・Q2=A・Q3=A を選んだ（判断役が選択（PR #723）。小節末尾の決定記録）。
レビューで出た Q4（後続 `cli-vm-engine-route` の `depends_on`）も、判断役が推奨案どおり Q4=A を選んだ（判断役が選択（PR #723）。小節末尾の決定記録）。

- **受入 ID の原文の要素**（phase-gates-a の実装範囲 2 と同じく、原文を要素ごとに分ける。EMB-AT-15 の Phase は 1 だけ、EMB-AT-16 は「1〜3」で原文は Phase で分けて書いていないので、
  Phase で範囲を絞らない〔PR #573・#580 の Q1=A〕）:
  - EMB-AT-15: (a) 引数 0 個、(b) 1 個、(c) 複数、(d) `--`（SCRIPT の前の `--` が option 解析を終え次の token を SCRIPT にすること、SCRIPT の後ろの `--` が再解釈されず引数になること）、
    (e) 非 UTF-8（script 開始前に stderr へ診断し exit 1。§12）、(f) (a)〜(d) の引数が Engine API の `ExecutionRequest.arguments` を通って `args()` に届くこと。CLI は tree と VM の両方（§16 の Phase 1 の E8a）。
  - EMB-AT-16: 今の実装にある outcome ごとの exit code（§12 の結果表の file/stdin mode の列）を subprocess で完全一致に確かめる。outcome は `src/main.rs` の `exit_code_for_outcome` が扱う
    `Completed`（0）・`Exited`（code）・`RuntimeError`（1）・`BudgetExceeded`（1）・`DeadlineExceeded`（1）・`Cancelled`（130）・`InternalFailure`（70）と、CLI が `Engine::link` の `LinkError` で受ける
    `Denied`・`LinkError`（1）、結果表の下 2 行（CLI usage / UTF-8 / file / stdin read error・compile error。1）。UTF-8 は argv の非 UTF-8 を EMB-AT-15 の (e) と同じテスト（実装範囲 1）で
    `Some(1)` の完全一致で確かめ、stdin read error は stdin の非 UTF-8 入力で確かめる（実装範囲 3）。`AuditFailure`・`HostError`（terminal）・`RecordFailure`・`ReplayMismatch` は
    `ExecutionOutcome` に variant が無い（本書の逸脱一覧の 1 行目）ので「実装済み」に入らない。
- **実装範囲**:
  1. `tests/integration.rs` に subprocess のテスト `eca_at_01_cli_arguments_reach_args_in_both_engines` を足す（EMB-AT-15 の (a)〜(e)）。tree と `--vm` の両方で、`print(args())` の script を次の形で起動し、
     exit code・stdout・stderr（`stderr_without_vm_warning` で `--vm` の warning を除く）を完全一致で確かめる:
     - (a) `tsumugi s.tsg` → `[]`、(b) `tsumugi s.tsg one` → `["one"]`、(c) `tsumugi s.tsg alpha beta gamma` → 3 要素、(d) `tsumugi -- s.tsg --help` → `["--help"]` と
       `tsumugi s.tsg -- --vm -` → `["--", "--vm", "-"]`、stdin の `tsumugi - one two` → `["one", "two"]`。どれも exit 0・stderr 空。
     - (e)（`#[cfg(unix)]`）: 非 UTF-8 の token（`[0xff, 0xfe]`）を SCRIPT の位置に置いたときと、SCRIPT の後ろ（script 引数の位置）に置いたときの 2 通りで、exit code が `Some(1)`、
       stderr が `エラー: コマンドライン引数はUTF-8で指定してください` だけ、stdout が空（script が始まっていない）。
     既存の `args_*`・`tokens_after_script_are_passed_verbatim`・`dash_reads_source_from_stdin_with_args`・`rejects_non_utf8_argument_without_host_panic` は変えない（重なる部分があってよい）。
  2. `src/main.rs` の `#[cfg(test)] mod cli_tests` に単体テスト `eca_at_02_tree_cli_forwards_arguments_through_execution_request` を足す（EMB-AT-15 の (f) の tree 側）。出荷する CLI の tree が呼ぶ
     `execute_tree_source` に、既存の `capturing_frozen`（stdout を集める）・`FakeClock`・`cli_engine()` を渡し、引数 0 個・1 個・複数・`["--", "--vm", "-"]` で `print(args())` を流して、
     集めた stdout が渡した引数と一致し、outcome が `Completed` であることを確かめる。`execute_tree_source` が `args()` へ値を渡す道は `EmbeddingRequest::with_arguments` だけで、テストの
     process の argv（cargo test の引数）は `args()` に現れないので、CLI の tree が process argv でなく Engine API の `ExecutionRequest.arguments` を通すことの裏付けになる。
  3. `tests/integration.rs` に subprocess のテスト `eca_at_03_cli_exit_codes_match_outcome_mapping` を足す（EMB-AT-16 の、今の CLI で起こせる outcome）。tree と `--vm` の両方で、次の入力ごとに
     exit code を `Some(N)` で、stdout と stderr を完全一致で確かめる（OS が決める文言を含む行だけは既存の `matches_expected` の `{*}` で逃がす）:
     `Completed`（`print(1)` → 0）、`Exited`（`--allow-exit` と `exit(7)` → 7）、`RuntimeError`（`print(1 / 0)` → 1）、`BudgetExceeded`（`TSUMUGI_MAX_STEPS=1000` と無限 `while` → 1。
     stderr は非推奨の警告と `2行目: ステップ上限に達しました (上限: 1000)`）、`Denied`（`--allow-import-root` なしの `import` → 1）、`LinkError`（`--allow-import-root` ありで解決できない
     import → 1）、compile error（`let =` → 1）、CLI usage error（未知の option → 1）、file read error（無い file → 1）、stdin read error（`tsumugi -` の stdin に非 UTF-8 の bytes `[0xff, 0xfe]` を渡す → 1。stdout は空、
     stderr は `エラー: 標準入力から読み取れません: {*}`〔`:` の後ろは OS・std が決める文言なので `{*}` で逃がす〕）。期待の文言は設計時点の観測（下の「設計時点の事実」）で、実装で変わっていたら
     変えたことにせず止まる。
  4. `tests/integration.rs` に subprocess のテスト `eca_at_04_tree_cli_deadline_exceeded_exits_one` を足す（Q2=A）。tree だけで、`TSUMUGI_MAX_STEPS=18000000000000000000` と無限 `while` の
     script を起動し、CLI の既定の deadline（`BudgetConfig::standard` の 30 秒）で止まって exit code が `Some(1)`、stderr が非推奨の警告と `実行 deadline を超過しました` だけ、経過時間が
     30 秒以上であることを確かめる。待つ上限は `DEFAULT_TIMEOUT`（30 秒）でなく 90 秒にし、90 秒を超えても子 process が終わらなければ、テストがその子 process を止め（kill して wait する）て失敗する
     （止まらない子 process を残さず、CI を待たせ続けない。Q2=A の決定記録）。`--vm` は deadline を持たない（下の「設計時点の事実」）ので、このテストは tree だけにする。
  5. `docs/phase-gates.toml` の Phase 1 の 2 行を直す:
     - EMB-AT-15: `tests` に 1・2 のテストを置き、`open` に `cli-vm-engine-route`（Q3=A で足す後続）を置く。`note` を「(a)〜(e) は tree と VM の subprocess、(f) は tree の bin の単体テストで確かめる。
       VM の CLI は Engine API を通らず `Vm::set_script_args` で引数を渡す（本書の逸脱一覧の CLI の VM 経路の行）ので、(f) の VM 側は open のスライスで満たす」の趣旨にする。
     - EMB-AT-16: `tests` に 3・4 のテストと、結果表の UTF-8 の行を確かめる 1 のテスト（(e)）と、既存の `tests/cli_safe_profile.rs::allow_exit_propagates_exit_code_via_profile`・`src/main.rs::cancelled_outcome_maps_to_exit_130`・
       `src/main.rs::internal_failure_outcome_maps_to_exit_70` を置き、`open` に `phase1-emb-gate-cli-exit-unreachable`（Q1=A で足す後続）と `cli-vm-engine-route` を置く。`note` を
       「`Cancelled`（130）・`InternalFailure`（70）は今の CLI に subprocess で起こす入力が無く、写像は bin の単体テストだけが確かめる（open の 1 つめ）。`--vm` の CLI は deadline を持たず
       `DeadlineExceeded` を出さない（open の 2 つめ）」の趣旨にする。
- **範囲外**:
  - `Cancelled`・`InternalFailure` を subprocess で起こす方法（CLI への故障注入の入口、写像の lib への移動など）と、その範囲の読み方。後続 `phase1-emb-gate-cli-exit-unreachable` の設計で決める（Q1=A）。
  - CLI の VM file/stdin を Engine API へ載せること（E9 の残り。本書の逸脱一覧の CLI の VM 経路の行）。後続 `cli-vm-engine-route` で行う（Q3=A）。VM の CLI の deadline もそこに入る。
  - REPL（§12 の結果表の REPL の列。EMB-AT-16 の原文は exit mapping で、REPL の「次入力へ」の写像は exit code に現れない。REPL の `Exited`・`InternalFailure` の session 終了は既存テストのまま）。
  - EMB-AT-17 の行（`open` は fix-cli-repl-compile-diagnostics）。本スライスで足す後続を EMB-AT-17 の `open` に足すかは、後続の設計か整合点検で決める。
  - `src/main.rs` の `exit_code_for_outcome` の `DeadlineExceeded` の腕のコメント（「CLI は deadline clock を注入しないため通常この経路には到達しない」）は今の実装と合わない
    （下の「設計時点の事実」）。挙動は変えないので、直すかは実装役の判断に任せる（直すならコメントだけ）。
  - 探し方の限界: EMB-AT-15・16 を確かめる既存テストは、`tests/` と `src/` を `args()`・`status.code()`・`exit_code_for_outcome` の語で grep して探した（下の「設計時点の事実」）。
    別の語で同じことを確かめるテストがあっても見落としうるが、本スライスは新しいテストを置くので、行の `tests` の正しさには効かない。
- **受入基準（phase1-emb-gate-cli-args-exit）**:
  - **ECA-AT-01**（引数の subprocess）: 実装範囲 1 のテストが tree と VM で通る。確かめ方: `cargo test --test integration eca_at_01`。
  - **ECA-AT-02**（Engine API を通る転送、tree）: 実装範囲 2 のテストが通る。確かめ方: `cargo test --bin tsumugi eca_at_02`。実装 PR で `execute_tree_source` の `.with_arguments(script_args)` を
    一時的に外すと失敗することを確かめ、結果を PR 本文に書く。
  - **ECA-AT-03**（exit code の subprocess）: 実装範囲 3 のテストが tree と VM で通り、入力ごとの exit code が §12 の結果表の file/stdin mode の列と一致する。確かめ方: `cargo test --test integration eca_at_03`。
    PR 本文に、outcome ごとの入力・期待の exit code・§12 の表の行の対応表を書き、レビュー役が §12 の原文と突き合わせる。
  - **ECA-AT-04**（DeadlineExceeded、tree）: 実装範囲 4 のテストが通り、待つ上限 90 秒を超えたら子 process を止めて失敗する形になっている。確かめ方: `cargo test --test integration eca_at_04`（約 30 秒）と、
    レビュー役がテストの待ち方（上限を超えたときに子 process を kill して失敗すること）を差分で確かめる。
  - **ECA-AT-05**（gate の行）: `docs/phase-gates.toml` の 2 行が実装範囲 5 のとおりで、`cargo test --test phase_gates_contract -- --nocapture` が通り、Phase 1 の行が設計時点
    （`満たした 2 / 全 13`）と同じである（2 行とも `open` があるので「満たした」は増えない）。確かめ方: 実装前後の出力を PR 本文に貼り、要素 (a)〜(f)・EMB-AT-16 の outcome と結果表の下 2 行の要素（CLI usage・UTF-8・file read error・stdin read error・compile error）ごとに
    確かめるテストを並べた対応表を書く（phase-gates-a の PGT-AT-04 と同じ形）。UTF-8 の行は ECA-AT-01 の (e)（実装範囲 1 のテスト）を指す。
- **想定の変更規模**: `src/` の差分は 0 行（`#[cfg(test)]` を除く。2 の単体テストは `src/main.rs` の `#[cfg(test)]` に +30〜60 行）。`tests/integration.rs` +150〜260 行、`docs/phase-gates.toml` 2 行の書き換え。
  触る仕組みは CLI の subprocess テスト 1 つ、受入基準は 5 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。言語の挙動・課金・監査を変えないので、§14.1 の tree と VM の規則
  （同じスライスに両方を入れる）は当たらない。テストは今の CLI で起こせるものを tree と VM の両方で確かめる。
- **触る trust boundary と脅威**: 実行時の境界の挙動はどれも変えない（`src/` の production の差分 0）。テストで確かめるのは、process argv を script が ambient に読まず、CLI が組んだ
  `ExecutionRequest` の引数だけが `args()` に届くこと（TM-001 の argv、TM-AT-01 の既存の受入試験に加える裏付け）と、script の終わり方が CLI の exit code に写り host の process が panic しないこと
  （TM-015。受入 TM-AT-15 の既存の試験のまま）。B1（非 UTF-8 の入力を script 開始前に拒む）を ECA-AT-01 の (e) で確かめる。VM の CLI が Engine API を通らないこと（TM-017 の backend 差の
  受け皿）は今の逸脱のままで、後続 `cli-vm-engine-route` に分ける。このために受入基準を増やさない。
- **設計時点の事実**（main 674a080。`cargo build` した `target/debug/tsumugi` を実際に起動して確かめたものは「観測」と書く）:
  - 非 UTF-8 の argv: `src/main.rs:82-92` が `args_os` の全 token を UTF-8 に直し、1 つでも直せなければ `エラー: コマンドライン引数はUTF-8で指定してください` を出して exit 1 にする。SCRIPT の後ろに置いても同じ
    （観測: `tsumugi a.tsg $'\xff'` と `--vm` 付きで exit 1、stdout 空）。既存の `tests/integration.rs::rejects_non_utf8_argument_without_host_panic`（2952 行）は SCRIPT の位置だけで、exit code を
    `!success()` で見る（`Some(1)` の完全一致でない）。
  - tree の引数の道: `src/main.rs:347` の `execute_tree_source` が `EmbeddingRequest::new(..).with_arguments(script_args)`（388 行）で request に載せ、`engine.run_for_cli` に渡す。
    `src/embedding.rs:3418` が `request.arguments` を evaluator の `set_script_args` に渡す。VM の CLI は `src/main.rs:1039` の `vm.set_script_args(script_args)` で `Vm` へ直接渡し、Engine API の
    request を通らない（本書の逸脱一覧の CLI の VM 経路の行と同じ事実）。
  - 既存の引数のテスト（`tests/integration.rs`）: `args_returns_script_arguments_in_both_engines`（3527 行、3 個）・`args_is_empty_without_script_arguments`（3538 行、0 個）・
    `tokens_after_script_are_passed_verbatim`（3549 行、SCRIPT の後ろの `--vm`・`--`・`-`）・`dash_reads_source_from_stdin_with_args`（3564 行、stdin と 2 個）。引数 1 個と、SCRIPT の前の `--` を
    subprocess で確かめるテストは無い（SCRIPT の前の `--` は `src/cli_capability.rs:1016` の `double_dash_ends_option_parsing` が `parse_cli` の単体で見るだけ）。観測: `tsumugi a.tsg one` は `["one"]`、
    `tsumugi -- a.tsg --help` は `["--help"]`、どちらも tree・VM で exit 0。
  - exit code の写像: `src/main.rs:409-441` の `exit_code_for_outcome` が `Completed` 0・`Exited` code・`RuntimeError`/`BudgetExceeded`/`DeadlineExceeded` 1・`Cancelled` 130・`InternalFailure` 70・
    それ以外 70。compile error と link error（`Denied` を含む）は `run_source`（313〜321 行）が exit 1。VM の CLI（`run_source_vm`、770〜797 行）は `exit()` を code、それ以外の error を 1 にし、
    `exit_code_for_outcome` を通らない。bin の単体テスト `completed_outcome_maps_to_exit_zero`（1119 行）・`runtime_error_outcome_maps_to_exit_one`（1129 行）・`cancelled_outcome_maps_to_exit_130`（1138 行）・
    `internal_failure_outcome_maps_to_exit_70`（1149 行）は関数を直接呼ぶだけで subprocess ではない。subprocess で exit code を見る既存テストは `tests/cli_safe_profile.rs::allow_exit_propagates_exit_code_via_profile`
    （519 行、`Exited` の 0・42・255）と、fixture・個別のテストの `Some(1)` の確かめ（`tests/integration.rs:642` ほか。どれも特定の言語挙動のためのもので、outcome ごとの写像としてまとめたものは無い）。
  - 観測（tree・VM とも同じ）: `print(1 / 0)` は stderr `1行目: ゼロ除算`・exit 1。`TSUMUGI_MAX_STEPS=1000` と無限 `while` は stderr が非推奨の警告と `2行目: ステップ上限に達しました (上限: 1000)`・exit 1。
    `--allow-import-root` なしの `import "./nope.tsg"` は `エラー: import がありますが module resolver が許可されていません。…`・exit 1。`--allow-import-root m=<dir>` ありの同じ import は
    `import 解決エラー: invalid_import_specifier`・exit 1。`let = ` は `1行目: let の後に識別子が必要です。got: Assign`・exit 1。無い file は `エラー: ファイルを開けません: missing.tsg (<OS の文言>)`・exit 1。
    stdin の非 UTF-8（`printf '\xff\xfe' | tsumugi -`）は `src/main.rs:259` の `read_stdin_source` が `エラー: 標準入力から読み取れません: stream did not contain valid UTF-8`（263 行）を出して exit 1、stdout 空
    （`--vm` は warning 1 行のあとに同じ行）。
  - `DeadlineExceeded`: tree の CLI は `BudgetConfig::standard`（`src/budget.rs:408`、30 秒の deadline）を `LegacyBudgetEnv::budget`（`src/main.rs:206-212`）で使い、`TSUMUGI_MAX_*` は deadline を変えない。
    観測: `TSUMUGI_MAX_STEPS=18000000000000000000` と無限 `while` で、tree は 30 秒で stderr `実行 deadline を超過しました`・exit 1。`--vm` は `vm_budget`（214〜220 行、`for_legacy` で clock なし）を使い、
    40 秒の時点でまだ走っていた（`timeout` で止めた）。`exit_code_for_outcome` の `DeadlineExceeded` の腕のコメント（424 行）「CLI は deadline clock を注入しないため通常この経路には到達しない」はこの観測と合わない。
    VM の CLI が deadline を持たないことは、本書の逸脱一覧の CLI の VM 経路の行（Engine API を通らない）の結果で、別の行は足さない。
  - `Cancelled`・`InternalFailure`: CLI は `CancellationToken` を作るが cancel する道（signal の処理など）を持たない（`src/main.rs` に signal の処理は無い。`grep -n "signal\|ctrlc" src/main.rs` で 0 件）。
    `InternalFailure` は `run_for_cli` の中の panic の捕捉で出るが、CLI に panic を起こす入力は知られていない（起こす入力があれば不具合として直すもの）。§12 は CLI の cancel の起こし方を定めない。
  - gate の行: `docs/phase-gates.toml:156-168` の EMB-AT-15・EMB-AT-16 は `tests = []`・`open` 無し。`cargo test --test phase_gates_contract -- --nocapture` は `Phase 1: 満たした 2 / 全 13（残り 11。ID 未採番 6）`。
    `tests/phase_gates_contract.rs` の `check_test` は `tests/` か `src/` の `.rs` に `fn <関数名>` があることだけを見るので、`src/main.rs` の単体テストを `tests` に置ける。`open` の id は `slices.toml` にあり
    `done` でないことを見るので、後続の 2 本はこの設計 PR で `todo` として足す。
  - 実装で期待値が変わりうる既存テスト: 無い。本スライスはテストと `docs/phase-gates.toml` だけを足し、`src/` の production を変えない。`phase_gates_follow_field_definitions` は数で失敗しない。

- **判断の候補**（設計 PR で判断役にかける。選ばれた内容はここへ決定記録として書く）:
  - Q1. EMB-AT-16 のうち、今の CLI に subprocess で起こす入力が無い `Cancelled`（130）・`InternalFailure`（70）をどう扱うか。推奨 A: 起こせる outcome をすべて subprocess で確かめ、
    130・70 は後続 `phase1-emb-gate-cli-exit-unreachable` に分けて `open` に置く（行は満たしたに数えない）。
  - Q2. tree の `DeadlineExceeded`（30 秒の既定の deadline でしか起こせない）を本スライスで確かめるか。推奨 A: 約 30 秒のテスト 1 本で確かめる。
  - Q3. EMB-AT-15 の「Engine API の `ExecutionRequest.arguments` へ転送される」を VM の CLI にも求めるか。推奨 A: 求める（§16 の Phase 1 が tree/VM 両経路を挙げる）。tree は本スライスで確かめ、VM は
    後続 `cli-vm-engine-route` に分けて `open` に置く。
  - Q4（設計 PR のレビュー〔Gemini G1〕で出た候補）. 後続 `cli-vm-engine-route` に本スライスへの `depends_on` を付けるか。推奨 A: `depends_on = ["phase1-emb-gate-cli-args-exit"]` を足し、
    兄弟の `phase1-emb-gate-cli-exit-unreachable` と形をそろえる。

- **決定記録（判断役が選択（PR #723）、Q1=A・Q2=A・Q3=A。判断 https://github.com/kamonabe1927/Tsumugi/pull/723#issuecomment-7549657690 ）:**
  - Q1=A（CLI に起こす入力が無い `Cancelled`・`InternalFailure`）: 今の CLI で起こせる outcome をすべて subprocess で確かめ、`Cancelled`（130）・`InternalFailure`（70）は後続
    `phase1-emb-gate-cli-exit-unreachable` に分けて EMB-AT-16 の行の `open` に置く。本スライスのあとも EMB-AT-16 は残りに数える（スライスの title の「満たす」より範囲が狭くなることを承知で選んだ）。
    理由: `exit_code_for_outcome`（main の `src/main.rs:409-442`）は `Cancelled`→130・`InternalFailure`→70 を扱い、PR #559 の Q1=A の理由も EMB-AT-16 の「実装済み outcome」にこの 2 つを挙げる。
    A は subprocess で確かめていない写像を「満たした」に数えない（[マニフェスト](manifesto.md) 原則 9、優先順位の表「再現可能な検証」、「現在地の扱い」）。
    [検証・リリース・運用設計](verification-release-operations.md) §19.2 は `tests` があっても `open` があるものを残りに数えるので、bin の単体テスト（`cancelled_outcome_maps_to_exit_130`・
    `internal_failure_outcome_maps_to_exit_70`）を `tests` に並べても数は増えない。起こし方（故障注入の入口など）は原則 2・8 に触れうるので、本スライスで急がず後続の設計で選択肢を出す形が小さい（原則 8）。
    採らなかった案: B（130・70 を bin の単体テストで足りるとして行を満たしたに数える）は、`InternalFailure` は写像のコードがあるのに subprocess で確かめないまま満たしたに数え、PR #559 の Q1=A とも合わない
    （原則 9・「現在地の扱い」に反しうる）。C（出荷する CLI に test 用の入口〔環境変数など〕を足して subprocess で起こす）は、process env の ambient な読み取りを足し、production 0 行の見積もりと
    [開発ループ手順書](loop-runbook.md) §14.1 も超えうる（原則 2・8 に反しうる）。D（後続を足さずテストだけ置く）は、マニフェストには反しないが、足したテストが gate の行から辿れず、残りの担い手が
    `slices.toml` に現れない。設計 PR で後続の `todo` を足すのは設計役の範囲内で、A のほうが未解決事項を追える（原則 9）。
  - Q2=A（tree の `DeadlineExceeded`）: 本スライスで約 30 秒のテスト 1 本（実装範囲 4、ECA-AT-04）で確かめる。設計で守ること: 待つ上限は 90 秒で、超えたらテストが子 process を止めて失敗する
    （実装範囲 4 に書いた）。理由: tree の CLI は `BudgetConfig::standard` の 30 秒の deadline を持ち（設計時点の観測）、`DeadlineExceeded`→exit 1 は EMB-AT-16 の「実装済み outcome」の 1 つである。
    今確かめられる要素を確かめずに残す理由がマニフェストにも spec にも無い（原則 9）。約 30 秒の CI 時間はホストの安定性（原則 1）に関わらないテスト側のコストである。
    採らなかった案: B（後続へ回す）は、マニフェストには反しないが、今確かめられる要素を後続へ回し、行の `open` の理由が増える。
  - Q3=A（EMB-AT-15 の Engine API 経由の転送を VM の CLI にも求めるか）: 求める。tree は本スライスで確かめ（実装範囲 2、ECA-AT-02）、VM は後続 `cli-vm-engine-route` に分けて EMB-AT-15 の行の `open` に置く。
    本スライスのあとも EMB-AT-15 は残りに数える。`cli-vm-engine-route` の範囲と大きさ（§14.1 を超えるなら分ける）はその設計で決める。
    理由: §16 の Phase 1 は「E8aでCLIのtree/VM両経路をEngine APIだけへ統合し、基本引数転送を行う」と書き、§15 の EMB-AT-15 の Phase は 1 だけで、tree だけと読める分け方が原文に無い。
    今の CLI の VM 経路は `Vm::set_script_args`（`src/main.rs:1039`）で引数を渡し Engine API を通らない（本書の逸脱一覧の CLI の VM 経路の行）。A は確かめていない要素を満たしたに数えず
    （原則 9・「現在地の扱い」）、backend ごとに入口が違う状態を直す担い手が `slices.toml` に現れる（原則 5、優先順位の表「一貫した意味論」）。本スライスは `lineage` を持たないので、
    後続を分けることは [ループの守り](loop-guard.md) §4.3 の制限に当たらない。
    採らなかった案: B（§2 の「tree規範backend」を根拠に tree だけで満たしたに数える）は、§2 の語は §16 が両経路を挙げることを打ち消さず、VM の CLI が Engine API を通らないまま満たしたに数える
    （原則 9・「現在地の扱い」に反しうる）。C（VM 側を求めるが後続を足さない）は、マニフェストには反しないが、VM の CLI を Engine API へ載せる担い手が現れず、tree の (a)〜(f) を確かめたテストも行から辿れない。

- **決定記録（判断役が選択（PR #723）、Q4=A。判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/723#issuecomment-7556077102 〔Gemini G1 由来〕、判断 https://github.com/kamonabe1927/Tsumugi/pull/723#issuecomment-7556107068 ）:**
  - Q4=A（後続 `cli-vm-engine-route` の `depends_on`）: `docs/slices.toml` の `cli-vm-engine-route` に `depends_on = ["phase1-emb-gate-cli-args-exit"]` を足す。設計で守ること: 足すのは
    `cli-vm-engine-route` の `depends_on` とこの決定記録だけで、本スライスの実装範囲・受入基準は変えない。
    理由: 実装範囲 5 と ECA-AT-05 は EMB-AT-15・16 の両方の行の `open` に `cli-vm-engine-route` を置くと定め、`tests/phase_gates_contract.rs:206-211` は `open` に `done` のスライスがあると失敗する。
    後続が先に `done` になると ECA-AT-05 のとおりに書いた `docs/phase-gates.toml` が契約テストで落ちるので、「本スライスが行の `open` に載せてから後続が `done` になる」順の依存は実在する。
    A はそれを `slices.toml` に 1 行で書き、`slices_contract` の依存の検査（`ready`・`done` で効く。`tests/slices_contract.rs:246-254`）で順を機械に守らせる。兄弟の
    `phase1-emb-gate-cli-exit-unreachable`（同じ `lineage`、`depends_on` あり）と形がそろい、依存を付けない意図が読めない状態を消す（[マニフェスト](manifesto.md) 原則 9、優先順位の表「再現可能な検証」）。
    変更は最小（原則 8）。後続が本スライスを待つことになるが、本スライスが `blocked` で止まっても [開発ループ手順書](loop-runbook.md) §6.2「絞り込みを外すとき」で全体は止まらず、
    長く寝る場合は [ループの守り](loop-guard.md) §4.5 の依存の組み直しで見直せる。
    採らなかった案: B（依存は付けず、後続が先に `done` になったら `open` に載せない但し書きを spec の 3 か所と受入基準に足す）は、マニフェストには反しないが、完了の順で gate の行の形が変わる
    条件分岐が増え、A より大きく確かめにくい（原則 8・9）。C（変えない）は、ECA-AT-05 と後続の順の食い違いの芽を記録なしで残す（原則 9 に反しうる）。

### phase1-emb-gate-engine-lifecycle 実装スライス（Phase 1 の gate の EMB-AT-04・05・06・13 の行に、同じ context の同時 start の拒否・段階ごとの呼び出し 0・handle の drop・root hash の golden を確かめるテストを置く）

週次計画 #707 の P-5（「まだ無いスライス」のうち EMB-AT-04・EMB-AT-05・EMB-AT-06・EMB-AT-13 の行を満たすテストを足すスライス。PM が分割で `todo` に切った）から設計した。
目標は §15 の EMB-AT-04「同contextの同時startをborrowまたはContextBusyで拒否」・EMB-AT-05「compile時resolver/OS/callback 0、link時script/stdio 0、run時resolver 0。Phase 2でimportはlink時にresolver capabilityで解決（resolver未grantは terminal `Denied`）」・
EMB-AT-06「Ready dropは命令0、context再利用可」・EMB-AT-13「Phase 1でroot hash、Phase 2でimport graph hashのgolden bytes/SHA-256を固定し1 byte変更で差が出る」と、§4（`compile` は import 先・filesystem・environment・clock・stdio・host function を呼ばない。
`SourceHash` は UTF-8 bytes そのものの SHA-256）・§9（`ExecutionContext` は同時実行不可）・§10（段階ごとの許可と禁止、規則 2 の nonterminal の drop）である。
`docs/phase-gates.toml` の Phase 1 の 4 行はどれも `tests = []` で、`note` が足りない部分を書いている。

本スライスは、原文の要素をすべて確かめるテストを置き、今の実装で満たせない要素（EMB-AT-06 の「context再利用可」）は既存の `todo` を行の `open` に置く。
小節は判断の候補（下の Q1〜Q3）の推奨案（Q1=A・Q2=A・Q3=A）の形で書いた。判断役は推奨案どおり Q1=A・Q2=A・Q3=A を選んだ（判断役が選択（PR #724）。小節末尾の決定記録）。審査の引き継ぎのあとに出した 2 回目の判断の候補（Q1。EMB-AT-05 の静的検査の根拠の強さ）も、判断役は推奨案どおり Q1=A を選んだ（判断役が選択（PR #724）。小節末尾の 2 つ目の決定記録）。本スライスのあと EMB-AT-04・13 の 2 行は「満たした」に数え、EMB-AT-05・06 は `open` が残るので残りに数える（EMB-AT-05 の `open` は `fix-ambient-audit-pattern-gaps` と `fix-host-unwind-panic-stderr`。下の「審査の引き継ぎ」）。

- **受入 ID の原文の要素**（phase-gates-a の実装範囲 2 と同じく、原文を要素ごとに分ける。EMB-AT-05・13 は原文が「Phase 2で」と分けて書く部分を Phase 2 の要素として範囲外にし、EMB-AT-09・13 の行の `note` と同じ読み方をする）:
  - EMB-AT-04: (a) 同じ context で 2 つ目の start（`start`・`create_execution`）を、1 つ目の handle が生きている間に呼べないこと（borrow による拒否）。(b) (a) の拒否が型の不一致などの別の理由でないこと（1 つ目の handle を drop したあとの 2 つ目は通る）。
  - EMB-AT-05（Phase 1 の部分）: (a) compile の間に resolver・OS（filesystem・environment・clock・stdio）・host callback の呼び出しが 0、(b) link の間に script の命令（root と import 先の top-level の文）・stdio の呼び出しが 0、(c) run の間に resolver の呼び出しが 0（import なしの root と、import を含む root の両方）。
  - EMB-AT-06: (a) Ready に当たる、まだ poll していない handle を drop したとき script の命令が 0、(b) その context を次の execution で再利用できる（次の execution が `Completed` に達する）。
  - EMB-AT-13（Phase 1 の部分）: (a) root の `SourceHash` が固定の 32 bytes（golden の SHA-256）と一致する、(b) 1 byte の変更で値が変わり、変わった先も golden と一致する。
- **どの Engine で確かめるか**（Q1=A）: E10 の前なので Engine は 2 つある（`src/engine.rs` の scheduler の `Engine`〔crate root の `Engine`。`create_execution`・`start`・`ExecutionHandle`〕と、`src/embedding.rs` の facade の `Engine`〔crate root の `EmbeddingEngine`。`compile`・`link`・`run`〕）。
  原文の操作を持つほうで確かめる: EMB-AT-04・06（start・handle・drop）は scheduler の `Engine`、EMB-AT-05・13（compile・link・run の段階と `SourceHash`）は facade の `Engine`。facade の `run` は同期で、`&mut ExecutionContext` を terminal まで借りるので start に当たる入口が無い。
  E10 で 2 つが統合されたときのテストの付け替えは E10 の設計で行う（範囲外）。
- **実装範囲**:
  1. EMB-AT-04: `src/engine.rs` に、doctest だけを持つ関数 `emb_at_04_same_context_start_is_rejected_by_borrow`（`#[cfg(doctest)]`、本体は空）を置き、その doc comment に doctest を 2 つ書く（Q2=A）。
     - `compile_fail` の doctest: crate root の `Engine`・`ExecutionContext`・`ExecutionRequest` で、同じ `context` から `create_execution` で handle h1 を作り、h1 を生かしたまま同じ `context` で `start`（もう 1 つは `create_execution`。doctest を分けてよい）を呼び、そのあと h1 を使う。
       E0499（`&mut` の二重の借用）で compile できない。
     - 通常の doctest（対）: 同じ形で、h1 を drop してから 2 つ目を作る。compile できて実行できる。`compile_fail` が「型が見えない」「名前が違う」などで落ちたのではなく、借用で落ちたことをこの対で示す（`src/audit.rs` の R-AT-07 の doctest と同じ形）。
       h1 は poll しない（下の 3 の issue #363 の挙動に当たらないため。2 つ目は作るだけで poll しなくてよい）。
  2. EMB-AT-05: `src/embedding.rs` の `#[cfg(test)]` に単体テスト `emb_at_05_compile_and_link_call_no_resolver_stdio_or_callback` を足す。
     - 準備: 呼び出し回数を数える host function を 1 つ登録した registry を `EngineBuilder::host_functions` で engine に渡す（backend は既定の tree）。呼び出し回数を数える `CountingResolver`（既存）、書き込みを集める `Output` の fake を用意する。
       import 先の module は top-level に `print` を持つ。root は `import`・`print`・host function の呼び出し・`read_file`・`env`・`now` を含み、`retain_source = true` で compile する。
     - compile のあと: resolver・host function・`Output` の呼び出しがどれも 0。`compile` は `CapabilitySet` を受け取らないので、OS に届く道は capability を通らない直接の呼びだけである。既存の `tests/ambient_access_audit.rs::core_has_no_direct_ambient_os_access` が固定するのは、production の全コードで許可リスト外の直接の呼びが 0 であることだけである（このテストも行の `tests` に置く）。
       同テストの `audit`（`tests/ambient_access_audit.rs:252-268`）は、見つけた呼びが `ALLOWLIST`（150-244 行）の「ファイル×key」の組に一致すれば通すので、`CapabilitySet` を通らない許可リストの 3 組（`src/budget.rs:192` の `Instant::now`〔`SystemMonotonicClock::new`〕・`src/embedding.rs:3597` の `thread::park_timeout`〔host call の待機〕・`src/host_pending.rs:424` の `thread::spawn`）に compile が届かないことは固定しない。
       それは設計時点のコード読みで確かめた: `compile`／`compile_inner`（`src/embedding.rs:1175-1248`）が呼ぶのは `reject_sink_callback_reentry`・`catch_host_unwind`・`Lexer::tokenize`・`Parser::parse`・`ast::count_ast_nodes`・`hash::sha256`・`self.id()`・`self.config()` で、`src/lexer.rs`・`src/parser.rs` の `use` は `limits`・`token`・`ast`・`error` だけであり、3 組にも `capability.rs` の adapter にも届かない（main 27e9d03。2 回目の判断の候補の Q1=A の決定記録）。テストでは固定しないので、後続（`fix-ambient-audit-pattern-gaps` など）の設計で行を「満たした」に数える前に読み直す。
       ただし同テストの `PATTERNS` は照合の文字列を列挙しているので、`stdio` の key は `println!`・`eprintln!`・`print!`・`eprint!`・`dbg!` のマクロを、`fs` の key は `std::path::Path`／`PathBuf` のメソッド（`exists`・`metadata`・`read_dir` など）と `std::os::<platform>::fs` を、`net` の key は `std::os::unix::net` を、`env` の key は `std::path::absolute`（current directory を読む）と `std::backtrace::Backtrace::capture`・`force_capture`（環境変数を読む）を検出しない（下の「審査の引き継ぎ」）。名前を列挙する照合なので、列挙の外の std の入口も残りうる。この取りこぼしが残るあいだ、compile 時の stdio・filesystem・network・environment 0 は検査で固定されていないので、EMB-AT-05 の行は `open` に `fix-ambient-audit-pattern-gaps` を置いて満たしたに数えない（実装範囲 5）。
       また、compile・link の中で unwind panic が起きると、std の既定の panic hook が payload を process の stderr へ書き `RUST_BACKTRACE` を読む（本書の逸脱一覧の panic hook の行。下の「審査の引き継ぎ」の 4 件目）。この経路が残るあいだ、compile 時の stdio・environment 0 と link 時の stdio 0 は panic のときに満たされないので、EMB-AT-05 の行の `open` には `fix-host-unwind-panic-stderr` も置く（実装範囲 5）。本スライスのテストが確かめるのは panic しない経路の呼び出し 0 である。
     - link（resolver・stdout の `Output`・host function を grant した `CapabilitySet` の `LinkRequest`）のあと: resolver の呼び出しは 1 以上（counter が効いていることの確認）で、host function・`Output` の呼び出しは 0（import 先と root の `print` も host function も link では走らない）。
     - run（同じ grant の `ExecutionRequest`）のあと: `Output` に import 先と root の `print` の出力があり、host function の呼び出しが 1。resolver の呼び出しは link のあとから増えない。
       `read_file`・`env`・`now` は grant しないので run で catch 可能な capability error になる。root はそれらを `try`/`catch` で囲み、run は `Completed` で終わる形にする（実装役は「compile・link の間に呼ばれない」ことが観測できれば script の形を変えてよい。変えたら PR 本文に書く）。
  3. EMB-AT-06: `tests/engine_api.rs` に統合テスト `emb_at_06_unpolled_handle_drop_runs_no_instruction` を足す（Q3=A）。
     scheduler の `Engine` で、呼び出し回数を数える同期の host function を登録・grant した新しい `ExecutionContext`（`set_host_registry`・`set_capabilities`）に、host function を呼ぶ script（`h()` と `let a = 1`）の handle を
     (i) `create_execution` で作り（`Created`）、(ii) `start` で作り（`Linked`）、それぞれ poll せずに drop する。どちらも host function の呼び出しが 0 で、drop の前の `handle.usage()` の fuel が 0 である。
     binding が増えないことは `src/engine.rs` の `#[cfg(test)]` に同じ形の単体テスト `emb_at_06_unpolled_handle_drop_leaves_no_binding`（evaluator の binding を直接読む。`her_at_03_*` と同じ読み方）で確かめる。
     次の execution の再利用（要素 (b)）は確かめない。今の main では drop が context で共有する cancel token を cancel し、次の execution が `Cancelled` になる（下の「設計時点の事実」）。この挙動を期待値に固定するテストも書かない。
  4. EMB-AT-13: `src/embedding.rs` の `#[cfg(test)]` に単体テスト `emb_at_13_root_hash_matches_golden_sha256` を足す。`"let x = 1\n"` の `source_hash()` が golden の
     `a6d869f64914396740b41915370a7accd650a69d77fc76f82e37f415531fe3a8`、1 byte 変えた `"let x = 2\n"` が `4e0db713e0698c61d60f10736132d2e12aea89addb42bbea132c9d35c1bc4d93` と一致し、2 つが違うことを確かめる。
     golden は実装の `hash::sha256` で作らず、hex の文字列の定数で書く（設計時点に `sha256sum` で求めた値。実装で一致しなければ hash の実装を疑い、期待値を書き換えずに止まる）。
  5. `docs/phase-gates.toml` の Phase 1 の 4 行を直す:
     - EMB-AT-04: `tests` に `src/engine.rs::emb_at_04_same_context_start_is_rejected_by_borrow`。`note` を「scheduler の `Engine`（start と handle を持つ方）で、同じ context の 2 つ目の start・create_execution が borrow で compile できないことを compile_fail の doctest と対の通常の doctest で確かめる（`cargo test --doc emb_at_04`）。facade の `run` は同期で start に当たる入口が無い。`ContextBusy` は `StartError` に無い（本書の逸脱一覧）が、原文は borrow による拒否で足りる。E10 の統合後の付け替えは E10 の設計で行う」の趣旨にする。
     - EMB-AT-05: `tests` に 2 のテスト・既存の `src/embedding.rs::emb_at_05_run_does_not_call_resolver`（import なしの root の run）・`src/embedding.rs::ilg_at_02a_run_uses_in_memory_module_without_resolver_calls`（import を含む root の run）・`tests/ambient_access_audit.rs::core_has_no_direct_ambient_os_access`、`open` に `fix-ambient-audit-pattern-gaps` と `fix-host-unwind-panic-stderr`。`note` を要素ごとの対応と「Phase 2 の部分（link 時の resolver capability での解決・未 grant の `Denied`）は範囲外」「compile 時の OS 0 が拠る ambient の静的検査は照合の文字列にない形（stdio のマクロ、`Path` のメソッドと `std::os` の filesystem・network、`std::path::absolute`・`Backtrace::capture` による environment など。名前の列挙なので列挙の外も残りうる）を検出しない（capability-model の逸脱一覧）ので、それを直す open のスライスで満たす」「compile・link の中の unwind panic では std の既定の panic hook が payload を stderr へ書き `RUST_BACKTRACE` を読む（本書の逸脱一覧）ので、それを直す open のスライスで満たす」「`core_has_no_direct_ambient_os_access` が固定するのは許可リスト外 0 だけで、`CapabilitySet` を通らない許可リストの 3 組（`budget.rs`×`Instant::now`・`embedding.rs`×`thread::park`・`host_pending.rs`×`thread::spawn`）に compile が届かないことは設計時点のコード読み（`src/embedding.rs:1175-1248`）で確かめたもので、テストでは固定していない」の趣旨にする（2 回目の判断の候補の Q1=A）。
       実装の時点で `fix-ambient-audit-pattern-gaps`・`fix-host-unwind-panic-stderr` のうち `done` のものは `open` に置かない（EMB-AT-06 の `open` と同じ扱い）。
     - EMB-AT-06: `tests` に 3 の 2 つのテスト、`open` に `fix-handle-execution-cancel-token`。`note` を「poll していない `Created`・`Linked` の handle の drop が命令 0 であることを確かめる。drop のあとの同じ context の次の execution は、context で共有する cancel token が cancel されて `Cancelled` になる（execution-control の逸脱一覧、issue #363）ので、再利用は open のスライス（HCT-AT-01 が同じ形を確かめる）で満たす」の趣旨にする。
       `note` には、execution-control §9.2 の目標の `Ready`（link 済みで run-turn queue にいる状態）と、本スライスがテストで当てる poll 前の `Created`・`Linked` は同じ状態ではなく、
       原文の「Ready drop」を「まだ命令を走らせていない handle の drop」と読み替えて poll 前の `Created`・`Linked` で確かめていること（今の main で公開 state の `Ready` になるのは host call の完了を受け取ったときだけで、命令 0 と両立しないため）も書く（Q3=A の決定記録）。
       実装の時点で `fix-handle-execution-cancel-token` が `done` なら `open` に置かず（`tests/phase_gates_contract.rs` は `open` に `done` のスライスがあると失敗する）、その HCT-AT-01 のテストを `tests` に足し、PR 本文に書く。
     - EMB-AT-13: `tests` に 4 のテストと既存の `src/embedding.rs::source_hash_changes_with_one_byte_diff`。`note` を「Phase 1 の root hash の部分。import graph hash（Phase 2 の部分）は範囲外」の趣旨にする。
- **範囲外**:
  - EMB-AT-06 の再利用を可能にする直し（execution ごとの cancel token）。`fix-handle-execution-cancel-token`（HCT-AT-01..04）で行う（Q3=A）。本スライスの `depends_on`・`order` は変えない（PR #715 の Q1=C）。
  - `StartError::ContextBusy` を足すこと（本書の逸脱一覧の `StartError` の行。原文は borrow による拒否で足りる）。facade と scheduler の Engine の統合（E10）と、統合後のテストの付け替え。
  - EMB-AT-05・13 の Phase 2 の部分（link 時の resolver capability での解決、未 grant の `Denied`、import graph hash の golden）。Phase 2 の gate の行はまだ `docs/phase-gates.toml` に無い（phase-gates-b・c）。既存の `cap_at_16_*`・`import_graph_is_populated_and_hash_deterministic` は変えない。
  - VM（tree と VM の規則）: 本スライスは言語の挙動・課金・監査を変えず、確かめる操作（start・handle・compile・link・`SourceHash`）に backend の差は無い（facade の `compile` は backend を見ない。本書の逸脱一覧の Backend の行）。
  - 探し方の限界: 4 行を確かめる既存テストは、`tests/` と `src/` を `emb_at_0`・`emb_at_13`・`source_hash`・`calls.load`・`drop(` の語で grep し、`src/engine.rs` と `tests/engine_api.rs` の drop のテストを読んで探した。別の語で同じことを確かめるテストがあっても見落としうるが、本スライスは新しいテストを置くので、行の `tests` の正しさには効かない。
- **受入基準（phase1-emb-gate-engine-lifecycle）**:
  - **EGL-AT-01**（同時 start の borrow）: 実装範囲 1 の 2 つの doctest が通る（`compile_fail` は compile できず、対の doctest は compile・実行できる）。確かめ方: `cargo test --doc emb_at_04`。実装 PR で、`compile_fail` の doctest の h1 の drop を 2 つ目の前へ動かすと「compile できてしまう」で失敗することを確かめ、結果を PR 本文に書く。
    `#[cfg(doctest)]` の空関数の doctest がこのリポジトリの `cargo test --doc` で走ることは設計時点では別の小さな crate でしか確かめていない（下の「設計時点の事実」）ので、この確かめ方の出力（2 つの doctest が名前つきで走り `ok` になること）を実装 PR 本文に貼ってその前提を裏付ける。走らなければ（0 件で通るなど）実装役は止まり、`tests` の形の判断の候補を返す（Q2=A の決定記録）。
  - **EGL-AT-02**（段階ごとの呼び出し 0）: 実装範囲 2 のテストが通る。確かめ方: `cargo test --lib emb_at_05`。PR 本文に要素 (a)〜(c) と確かめるテスト（既存を含む）の対応表を書く。
  - **EGL-AT-03**（unpolled の handle の drop）: 実装範囲 3 の 2 つのテストが通る。確かめ方: `cargo test --test engine_api emb_at_06` と `cargo test --lib emb_at_06`。
  - **EGL-AT-04**（root hash の golden）: 実装範囲 4 のテストが通り、golden が hex の定数で書かれている。確かめ方: `cargo test --lib emb_at_13` と、レビュー役が `printf 'let x = 1\n' | sha256sum` などで値を突き合わせる。
  - **EGL-AT-05**（gate の行）: `docs/phase-gates.toml` の 4 行が実装範囲 5 のとおりで、`cargo test --test phase_gates_contract -- --nocapture` が通り、Phase 1 の行が `満たした 4 / 全 13`（設計時点は `満たした 2 / 全 13`。EMB-AT-04・13 が増え、EMB-AT-05・06 は `open` があるので増えない。`open` のスライスが実装の時点で `done` なら、その行の分だけ増える）になる。確かめ方: 実装前後の出力を PR 本文に貼り、4 行の要素ごとに確かめるテストを並べた対応表を書く（phase-gates-a の PGT-AT-04 と同じ形）。
- **想定の変更規模**: `src/` の差分は 0 行（`#[cfg(test)]` と `#[cfg(doctest)]` の item を除く。`src/engine.rs` に doctest の item +25〜40 行と単体テスト +20〜40 行、`src/embedding.rs` の単体テスト +80〜150 行）。`tests/engine_api.rs` +50〜90 行、`docs/phase-gates.toml` 4 行の書き換え。
  触る仕組みは Engine API の単体・結合テスト 1 つ、受入基準は 5 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。言語の挙動・課金・監査を変えないので、§14.1 の tree と VM の規則は当たらない。
- **触る trust boundary と脅威**: 実行時の境界の挙動はどれも変えない（`src/` の production の差分 0）。テストで確かめるのは、B1（lexer/parser/linker）の compile・link の段階で script・stdio・host callback が走らず、resolver が link の中だけで呼ばれること
  （TM-024「全importはlink時にresolver capabilityだけを使う。runtime import禁止」、TM-013 の未 grant の host function を呼ばせないことの段階側。既存の受入試験 TM-AT-24・TM-AT-13 に加える裏付け）、
  B3 の host callback が compile・link・poll していない handle の drop で呼ばれないこと、同じ context の同時実行が型で拒否されること（TM-014「同一contextへの再入禁止」。TM-AT-14 の既存の試験のまま）、root の source hash が固定されること
  （TM-012「source/import hashとrevision固定」。TM-AT-12 の engine 部分の裏付け）である。context の再利用で前の execution の cancel が次へ漏れる差（TM-020）は既存の逸脱のままで、`fix-handle-execution-cancel-token` で扱う。このために受入基準を増やさない。
- **設計時点の事実**（main 9e945cd）:
  - scheduler の start: `src/engine.rs:104-122` の `create_execution` と `128-146` の `start` は `context: &'c mut ExecutionContext` を取り、`ExecutionHandle<'e, 's, 'c>` が保持する（`new_handle`、`src/engine.rs:148-191`）。
    同じ context の 2 つ目は h1 が生きている間 E0499 になる。`compile_fail` の doctest は `src/audit.rs:306`・`344` に先例があり、`cargo test` が走らせる。`#[cfg(doctest)]` の非公開の空関数の doc comment の doctest が `cargo test --doc` で走り（`compile_fail` を含む）、
    名前で絞れること（`src/lib.rs - emb_at_04_marker (line 5) - compile fail ... ok`）を、同じ形の小さな crate（`cargo new --lib`、Rust 1.97 の toolchain）で確かめた。`tests/phase_gates_contract.rs:249-264` の `check_test` は `<path>` に `fn <name>(` の文字列があることだけを見るので、この関数名を `tests` に置ける。
  - facade の run: `src/embedding.rs:2272-2311` の `run` は `context: &mut ExecutionContext` を取り、`context.running`（1970 行）で再入を `InternalFailure` にする。同期で戻るので start に当たる入口は無い。
  - `StartError`（`src/scheduler.rs`）に `ContextBusy` は無い（本書の逸脱一覧の `StartError` の行と同じ事実）。
  - facade の compile: `src/embedding.rs:1175-1251` の `compile`・`compile_inner` は `Source` と `CompileOptions` だけを取り、lex・parse・hash だけを行う（`CapabilitySet`・resolver・host registry を使わない）。
    `tests/ambient_access_audit.rs::core_has_no_direct_ambient_os_access`（271 行）が production の ambient な OS 呼び出しを許可リスト外 0 に固定している。ただし `PATTERNS`（51-140 行）は照合の文字列を列挙しており、`stdio` の key（64-69 行）は stdio のマクロを、`fs` の key（58-63 行）は `Path`／`PathBuf` のメソッドと `std::os::<platform>::fs` を、`net` の key（86-91 行）は `std::os::unix::net` を、`env` の key（52-57 行）は `std::path::absolute` と `std::backtrace::Backtrace::capture`・`force_capture` を検出しない（下の「審査の引き継ぎ」）。compile の間の resolver・host function・stdio の呼び出しが 0 であることを数えて確かめるテストは無い。
    同テストの `audit`（252-268 行）は見つけた呼びが `ALLOWLIST`（150-244 行）の「ファイル×key」に一致すれば通すので、許可リストの組（`src/budget.rs:192` の `Instant::now`・`src/embedding.rs:3597` の `thread::park_timeout`・`src/host_pending.rs:424` の `thread::spawn`。production の出現はこの 3 か所だけ）へ compile が届かないことは固定しない。`compile`／`compile_inner`（`src/embedding.rs:1175-1248`）の呼び先と `src/lexer.rs`・`src/parser.rs` の `use`（`limits`・`token`・`ast`・`error`）を読み、3 組にも `capability.rs` の adapter にも届かないことを確かめた（main 27e9d03。2 回目の判断の候補の Q1=A）。
    compile・link・run の host boundary の `catch_host_unwind`（`src/embedding.rs:4087-4092`。呼び出しは `compile` 1198 行・`link` 1276 行・`run_guarded` 2516 行・監査経路の 2574 行と 2725 行）は `catch_unwind` で panic を fault ID に写すが、`src/` で `set_hook`・`take_hook` は `#[cfg(test)]` の `with_silent_panic_hook`（`src/embedding.rs:5212-5217`）だけで、`src/main.rs` も hook を設定しない（下の「審査の引き継ぎ」の 4 件目）。
  - facade の link: `src/embedding.rs:1262` の `link` は `LinkRequest`（`CapabilitySet` を持つ）を取り、`ExecutionContext` を取らない。import があれば resolver を呼ぶ（`cap_at_16_import_with_resolver_resolves_at_link`、`src/embedding.rs:7492`、resolver 1 回）。
    link の間に stdout・host function が呼ばれないことを数えて確かめるテストは無い。
  - facade の run の resolver 0: `emb_at_05_run_does_not_call_resolver`（`src/embedding.rs:7764`）は import なしの root だけで、link の resolver も 0。import を含む root の run の resolver 0 は `ilg_at_02a_run_uses_in_memory_module_without_resolver_calls`（7855 行。link で 1、run のあとも 1）が確かめる。
  - scheduler の drop: `src/engine.rs:1197-1222` の `Drop` は非 terminal なら `self.cancellation_token().cancel()`（context の評価器の token。execution-control の逸脱一覧の cancel token の行）、ticket の cancel、`abort_session` を行う。
    `Created`・`Linked` の handle は poll するまで link も script の命令も行わない（`poll` の step 6 の `drive_one_slice` だけが進める。`src/engine.rs:680-790`、786 行）。公開 state の `Ready` になるのは host call の完了を受け取ったときだけ（763 行）で、それは命令を走らせたあとなので、要素 (a) の「Ready」には poll 前の `Created`・`Linked` を当てる（Q3=A）。
    既存の drop のテスト（`tests/engine_api.rs::nonterminal_drop_cancels_and_rolls_back_without_blocking`〔1223 行、poll 後の Yielded〕、`her_at_03_nonterminal_drop_cancels_token`〔4095 行〕、`src/engine.rs` の `her_at_03_nonterminal_drop_rolls_back`〔1458 行〕・`her_at_03_admission_queued_drop_keeps_bindings`〔1531 行〕）は、cancel・rollback を見るもので、poll していない `Created`・`Linked` の handle の drop の命令 0 は見ていない。
    drop のあとの同じ context の次の execution は `Cancelled` になる（execution-control の逸脱一覧の行、issue #363）。`fix-handle-execution-cancel-token` は `todo`（order 111、`depends_on` の `fix-handle-execution-rollback` は `done`）で、HCT-AT-01（execution-control の同名の小節）が `Created`・`Linked` の handle の drop のあとの同じ context の `Completed` を確かめる。
  - root hash: `SourceHash::from_bytes(hash::sha256(source.text.as_bytes()))`（`compile_inner`）。既存の `golden_hashes_are_stable`（`src/embedding.rs:4931`）は `source_hash` を同じ実装の `hash::sha256` の結果と比べるだけで、`source_hash_changes_with_one_byte_diff`（4653 行）は 1 byte の差で値が変わることだけを見る。
    `printf 'let x = 1\n' | sha256sum` は `a6d869f6…e3a8`、`printf 'let x = 2\n' | sha256sum` は `4e0db713…4d93`（実装範囲 4 の全桁）。
  - gate の行: `docs/phase-gates.toml:105-124・147-152` の 4 行は `tests = []`・`open` 無し。`cargo test --test phase_gates_contract -- --nocapture` は `Phase 1: 満たした 2 / 全 13（残り 11。ID 未採番 6）`。
  - 実装で期待値が変わりうる既存テスト: 無い。本スライスはテスト・doctest と `docs/phase-gates.toml` だけを足し、`src/` の production を変えない。上に挙げた既存テストはどれも変えない。受入基準どうしは、どれも新しいテストを足すだけで既存の期待値に触れないので両立する。

- **審査の引き継ぎ**（PR #724 の審査。loop-guard §4.3、原則 2・7・9。1〜3 件目は同じ原因〔`tests/ambient_access_audit.rs` の `PATTERNS`（51-140 行）が key ごとの照合の文字列を列挙で決めている〕、4 件目は別の原因〔host boundary の panic が process の panic hook を通る〕）:
  - 1 件目（https://github.com/kamonabe1927/Tsumugi/pull/724#issuecomment-7563721057 ）: `stdio` の key（64-69 行）は `io::stdin`・`io::stdout`・`io::stderr` の文字列だけを照合し、`println!`・`eprintln!`・`print!`・`eprint!`・`dbg!` のマクロによる stdio の直接利用を検出しない。
  - 2 件目（https://github.com/kamonabe1927/Tsumugi/pull/724#issuecomment-7564023492 ）: `fs` の key（58-63 行）は `std::fs` だけを照合し、`std::path::Path`／`PathBuf` のメソッド（`exists`・`try_exists`・`is_file`・`is_dir`・`is_symlink`・`metadata`・`symlink_metadata`・`read_dir`・`read_link`・`canonicalize`）による filesystem の利用と `std::os::unix::fs` を検出しない。`net` の key（86-91 行）は `std::net` だけを照合し、`std::os::unix::net` を検出しない。
  - 2 件目を受けて、同じ原因の取りこぼしがほかの key に無いかを設計役が grep で探し（`std::os::`・`thread::(scope|yield_now|available_parallelism|current)`・`from_raw_fd` など。探し方は capability-model の逸脱一覧の行に書いた）、`std::os::windows::fs` などほかの platform の `fs`、`process` の key が見ない `std::os::unix::process::parent_id`、`thread` の系の key が見ない `std::thread::scope` を同じ記録に含めた。`std::thread::current`・`available_parallelism` は manifesto-check-ambient-surface の実装範囲 4 で検出しないと決めたもので含めない。照合の文字列を列挙する作りなので、ほかの形（別名・再 export・外部 crate を通した呼び）が残りうることは同ファイル冒頭の「限界」のとおりである。
  - 3 件目（https://github.com/kamonabe1927/Tsumugi/pull/724#issuecomment-7564263387 ）: `env` の key（52-57 行）は `std::env::` と `use std::env` だけを照合し、`std::env` の名前を書かずに process の環境を読む `std::path::absolute`（相対 path のとき current directory を読む。`Path`／`PathBuf` のメソッドではない自由関数）と `std::backtrace::Backtrace::capture`・`force_capture`（`RUST_BACKTRACE`・`RUST_LIB_BACKTRACE` を読み、解決のとき実行ファイルの debug 情報を filesystem から読む）を検出しない。main 9e945cd の `src/` で該当は 0 件。
  - 3 件目を受けて、設計役が std の入口をもう一度探し、clock の系と `thread::sleep`・`park*` の key が見ない、時間を区切って待つ `std::sync::Condvar::wait_timeout`・`wait_timeout_while` と `std::sync::mpsc::Receiver::recv_timeout`（std の中で monotonic clock を読み、時間だけ thread を止める。原則 1・3 の側。main 9e945cd の `src/` で 0 件）を同じ記録に含めた。`std::thread::sleep_until`・`mpsc::Receiver::recv_deadline` は Rust 1.97 で unstable なので含めない。`Instant`・`SystemTime` の `.elapsed()` は同ファイル冒頭の「限界」に書かれているので含めない。
  - 検査の一般的な限界: 1〜3 件目はどれも、照合の文字列を key ごとの名前の列挙で決めていることから来ている。名前を列挙する照合では、std の間接的な入口（別名・再 export・外部 crate を通した呼び、ここに挙げていない std の関数で OS 資源〔env・clock・fs・net・process・stdio〕を読むもの）をすべて拾えるとは言えず、列挙を足しても列挙の外は残りうる。検査で固定できるのは「列挙した入口が許可の外で 0」までである。後続のスライスの設計で、列挙を広げるか、許可する入口の側を列挙する形（例: OS に届く std の module・型の取り込みを許可リストのファイルの外では一律に違反とする）に変えるかを決める。EMB-AT-05 の行は今の扱い（`open` に `fix-ambient-audit-pattern-gaps` を置き、満たしたに数えない。4 件目の `fix-host-unwind-panic-stderr` も `open` に置く）のままで足りる（列挙の外が残りうることは、後続が直すまで検査が compile 時の OS 0 を固定しないことの一部である）。後続が `done` のときに実装範囲 5 のとおり `open` から外すなら、行の `note` に後続の設計で決めた検査の形と残る限界を書く。
  - 1〜3 件目はいずれも同ファイル冒頭の「限界」にも capability-model の manifesto-check-ambient-surface 小節の「検査の限界」にも書かれていなかった。EMB-AT-05 の compile 時の OS 0 はこの検査に拠るので、取りこぼしは EMB-AT-05 の行に残る。
  - 事実は [Capability Model仕様](capability-model.md) の逸脱一覧の CAP-AT-27 の静的検査の行に 1 行で書いた（main 9e945cd の時点で lib の production コードに許可の外の該当は無く、差は今後の呼びを検査が止めないこと）。直すのは後続のスライス `fix-ambient-audit-pattern-gaps`（`todo`、`lineage = "phase1-emb-gate-engine-lifecycle"`。1 件目で足した `fix-ambient-audit-stdio-macros` を、同じ検査・同じ原因なので範囲を広げて改名した）。本スライスは `tests/ambient_access_audit.rs` を変えず、EMB-AT-05 の行の `open` にそのスライスを置く（実装範囲 5）。
  - 4 件目（https://github.com/kamonabe1927/Tsumugi/pull/724#issuecomment-7564462914 。原則 2・7）: compile・link・run の host boundary の `catch_host_unwind`（`src/embedding.rs:4087-4092`）は `catch_unwind` で panic を fault ID に写すが、lib の production は panic hook を設定しない（`set_hook` は `src/embedding.rs:5212-5217` の `#[cfg(test)]` の `with_silent_panic_hook` だけ。`src/main.rs` も設定しない。main 9e945cd）。unwind は `catch_unwind` に届く前に process の panic hook を通るので、std の既定の hook が panic の payload と位置を process の stderr へ書き、`RUST_BACKTRACE` を読む。capability を通らない stdio・environment の利用で、payload は redaction なしで出る（§4・§10 の表・§11 規則 3、EMB-AT-05 の compile 時 OS 0・link 時 stdio 0 との差）。std の既定の hook の挙動は Rust 1.97 の小さな program で確かめた（`catch_unwind` で捕まえても stderr に payload と位置が出て、`RUST_BACKTRACE=1` で backtrace も出る）。Tsumugi の compile・link・run を実際に panic させての確認はしていない。呼びではなく panic の経路で、名前の照合の形を変えても拾えないので 1〜3 件目とは原因が別である。事実は本書の逸脱一覧の panic hook の行に書き、直すのは別の後続のスライス `fix-host-unwind-panic-stderr`（`todo`、`lineage = "phase1-emb-gate-engine-lifecycle"`）とした。本スライスは `src/` の production を変えず、EMB-AT-05 の行の `open` にそのスライスも置く（実装範囲 2・5）。host-only diagnostic hook を足すか、process 全体の hook を host の責任として本文に書くか、lib が hook を差し替えるかは、そのスライスの設計で決める。

- **判断の候補**（設計 PR で判断役にかける。選ばれた内容はここへ決定記録として書く）:
  - Q1. E10 の前で Engine が 2 つあるとき、4 行をどちらで確かめるか。推奨 A: 原文の操作を持つほうで確かめる（EMB-AT-04・06 は scheduler、EMB-AT-05・13 は facade）。
  - Q2. EMB-AT-04 の borrow による拒否を、`tests` の `<path>::<関数名>` の形でどう確かめるか。推奨 A: `#[cfg(doctest)]` の空関数に `compile_fail` と対の通常の doctest を書き、その関数名を `tests` に置く。
  - Q3. EMB-AT-06 の「Ready drop」をどの状態の drop で確かめ、今の main で満たせない「context再利用可」をどう扱うか。推奨 A: poll していない `Created`・`Linked` の drop で命令 0 を確かめ、再利用は `fix-handle-execution-cancel-token` を行の `open` に置く（行は満たしたに数えない）。

- **決定記録（判断役が選択（PR #724）、Q1=A・Q2=A・Q3=A。判断 https://github.com/kamonabe1927/Tsumugi/pull/724#issuecomment-7563352978 ）:**
  - Q1=A（E10 の前で Engine が 2 つあるとき、4 行をどちらで確かめるか）: 原文の操作を持つほうで確かめる。EMB-AT-04・06 は scheduler の `Engine`、EMB-AT-05・13 は facade の `Engine`。
    理由: main 9e945cd で `create_execution`・`start`・`ExecutionHandle` を持つのは scheduler の `Engine` だけ（`src/engine.rs:104-146`）で、facade の公開入口は `compile`・`link`・`run` で start・handle が無く、
    `SourceHash` と link の段階は facade にしか無い。原文の操作を持つほうで確かめる A だけが 4 行の要素を今の公開 API で確かめられる（[マニフェスト](manifesto.md) 原則 9）。E10 の統合後の付け替えは行の `note` に残り、E10 の設計で扱う。
    採らなかった案: B（facade だけで確かめる）は、同期の `run` の `&mut` 借用は start の拒否を確かめたことにならず、EMB-AT-06 の担い手が無いまま残る（原則 9 に反しうる）。C（両方で確かめる）は、確かめられる要素が A と同じでテストだけが倍になる（原則 8）。
  - Q2=A（EMB-AT-04 の borrow による拒否を `tests` の `<path>::<関数名>` の形でどう確かめるか）: `#[cfg(doctest)]` の空関数に `compile_fail` と対の通常の doctest を書き、その関数名を `tests` に置く。
    理由: `src/audit.rs` の R-AT-07 に `compile_fail` と対の doctest の先例があり、`tests/phase_gates_contract.rs` の `check_test` は `fn <name>(` の文字列を見るだけなので、
    [検証・リリース運用](verification-release-operations.md) §19 の形も検査も変えずに行からテストを辿れ、対の doctest で借用以外の理由の失敗を除ける（原則 8・9）。
    前提: `#[cfg(doctest)]` の空関数の doctest が `cargo test --doc` で走ることは、設計役が別の小さな crate で確かめただけで、このリポジトリではまだ確かめていない。実装 PR の EGL-AT-01（`cargo test --doc emb_at_04` の出力と、h1 の drop を前へ動かすと失敗することの確認）で裏付ける（受入基準 EGL-AT-01 に書いた）。
    採らなかった案: B（§19 の `tests` の形と `check_test` を doctest 向けに変える）は、phase-gates-a で決めた別の仕組みの変更で、テストを足すスライスの範囲を超える（原則 8、[開発ループ手順書](loop-runbook.md) §14.1）。
    C（rustc を子 process で呼んで compile の失敗を確かめる）は、toolchain の場所と依存の解決に依り、再現可能な検証として A より弱い（原則 9）。
  - Q3=A（EMB-AT-06 の「Ready drop」をどの状態の drop で確かめ、「context再利用可」をどう扱うか）: poll していない `Created`・`Linked` の handle の drop で命令 0・host callback 0・binding 不変を確かめ、
    再利用は `fix-handle-execution-cancel-token` を行の `open` に置く（行は満たしたに数えない）。
    設計で守ること: [実行制御](execution-control.md) §9.2 の目標の `Ready`（link 済みで run-turn queue にいる）と、テストで当てる poll 前の `Created`・`Linked` は同じ状態ではないので、その読み替えを EMB-AT-06 の行の `note` に書く（実装範囲 5 に書いた）。
    理由: 非 terminal の handle の `Drop` は context で 1 つの cancel token を cancel し（`src/engine.rs:1197-1208`、execution-control の逸脱一覧、issue #363）、今の main では次の execution が `Cancelled` になる。
    公開 state の `Ready` は host call の完了を受け取ったときだけ設定され（`src/engine.rs:763`）、命令 0 とは両立しない。`tests/phase_gates_contract.rs` は `open` が空でない行を満たしたに数えないので、
    A は確かめられる要素を今確かめ、確かめられない要素を担い手のあるスライス（`fix-handle-execution-cancel-token`、HCT-AT-01）として行の `open` に見える形で残す（原則 9、「現在地の扱い」）。
    採らなかった案: B（再利用を確かめないまま行を満たしたに数える）は、原則 9 と「現在地の扱い」に反しうる。C（本スライスに cancel token の直しを入れて行を閉じる）は、既にある
    `fix-handle-execution-cancel-token`（HCT-AT-01..04）と重なり、PR #715 の Q1=C（`depends_on`・範囲・`order` は変えず、切り分けは設計で行う）と食い違う（原則 8、手順書 §14.1）。

- **2 回目の判断の候補**（審査の引き継ぎのあと。https://github.com/kamonabe1927/Tsumugi/pull/724#issuecomment-7569264638 。上の Q1〜Q3 とは別の候補）:
  - Q1. EMB-AT-05 の「compile 時の OS 0」を、静的検査（許可リスト外 0 だけを固定し、許可リストの 3 組は通す）と「compile は `CapabilitySet` を受け取らない」の 2 つで確かめたことにしている点をどう扱うか。推奨 A: 実装範囲 2 と gate の `note` に、静的検査が固定するのは許可リスト外 0 だけで、3 組に compile が届かないことは設計時点のコード読みで確かめたことを書き足す。B: compile の経路が許可リストの関数を呼ばないことを確かめる仕組みを本スライスに足す。C: 静的検査を EMB-AT-05 の行の `tests` から外す。

- **決定記録（判断役が選択（PR #724）、2 回目の判断の候補の Q1=A。判断 https://github.com/kamonabe1927/Tsumugi/pull/724#issuecomment-7569308760 ）:**
  - Q1=A（EMB-AT-05 の compile 時の OS 0 の根拠の強さ）: 実装範囲 2 の「compile のあと」と実装範囲 5 の EMB-AT-05 の `note` に、`tests/ambient_access_audit.rs::core_has_no_direct_ambient_os_access` が固定するのは許可リスト外 0 だけであることと、`CapabilitySet` を通らない許可リストの 3 組（`budget.rs`×`Instant::now`・`embedding.rs`×`thread::park`・`host_pending.rs`×`thread::spawn`）に compile が届かないことは設計時点のコード読み（`src/embedding.rs:1175-1248`）で確かめたことを書く。範囲・受入基準・行の `tests`・`open` は変えない。
    理由: main 27e9d03 で、`audit`（`tests/ambient_access_audit.rs:252-268`）は許可リストの「ファイル×key」に一致する呼びを通すので、固定しているのは許可リスト外 0 だけである。production の 3 組の出現は `src/budget.rs:192`・`src/embedding.rs:3597`・`src/host_pending.rs:424` だけで、`compile`／`compile_inner` の呼び先と lexer・parser の `use` はそれらにも `capability.rs` の adapter にも届かない。
    したがって以前の「OS に届く道は ambient なものだけで、それは静的検査が固定している」は根拠を実際より強く書いており、A は範囲を変えずにその強さを正しく書き直す。EMB-AT-05 の行は `open` が残り「満たした」に数えないので、根拠のない主張が gate に入らない（[マニフェスト](manifesto.md) の優先順位の「再現可能な検証 ＞ 根拠のない性能・安全性の主張」、原則 9）。
    採らなかった案: B（compile の呼び出し経路の静的検査を足す）は検証として A より強いが、新しい検査の仕組み（呼び出しグラフの照合）を足すと [開発ループ手順書](loop-runbook.md) §14.1 の「触る仕組み 1 つ」を超え、名前の照合と同じ種類の取りこぼしを設計なしで持ち込みうる（原則 8）。今のコードに挙動の穴は無く、行は `open` のままなので本スライスで固定を急ぐ理由が無い。
    C（静的検査を行の `tests` から外す）は、検査が現に固定している許可リスト外 0 の裏付けまで捨て、再現可能な検証を減らす（原則 9 に反しうる）。
    A で残るもの: 3 組に compile が届かないことは、A のあともテストでは固定されない。小節と `note` にコード読みであることを書き、後続（`fix-ambient-audit-pattern-gaps` など）の設計で行を「満たした」に数える前に読み直す。

### phase1-emb-gate-rollback 実装スライス（facade の `Engine` の監査が成功する経路で、EMB-AT-07・EMB-AT-08 の frame clean・再利用と全 language-state の commit/rollback を tree と VM で確かめるテストを置く）

週次計画 #707 の P-5（「まだ無いスライス」のうち EMB-AT-07・EMB-AT-08 の行のテストを足すスライス。PM が分割で `todo` に切った）から設計した。
目標は §15 の EMB-AT-07「InternalFailure以外のterminal後はframe cleanでcommit/rollback規則どおり再利用可、InternalFailureだけpoison」・EMB-AT-08「Completed/Exitedだけ全language-state commit、caught error後のCompleted/Exitedもcommit、その他terminalは開始時点へrollback。完了済み外部I/Oは戻さずauditへ記録しtree/VM一致」と、§10 の規則 3（unwind 中も内部 frame/handler を top-level へ復元する）・規則 4（`InternalFailure` だけ poison）・規則 5（binding、cell、List/Dict、function、module marker 等の commit/rollback）・規則 6（完了済み外部効果は戻さず、最終 `Terminal` の `context_committed`・`host_effects_may_remain` で表す）である。
`docs/phase-gates.toml` の Phase 1 の 2 行はどちらも `tests = []` である（main 33bd804）。

経緯: 設計 PR #726・#742・#744 は審査の疑い（issue #729・#743・#745）で閉じた。判断役は 3 件目の issue #745 で前提の見直しの Q1=A（本スライスを facade の `Engine` の監査が成功する経路の tree と VM のテストに絞り、scheduler の `Engine` の case と、写像を通って到達する terminal の case を `lineage = "phase1-emb-gate-rollback"` の後続の 2 本へ回す）と Q2=A（2 行の `open` に `fix-run-audit-failure-outcome` を置く）を選んだ（判断役が選択（issue #745）。下の決定記録）。本小節は PR #744 の小節（50e71ff）の実装範囲 1・2 を出発点にした。#729・#743 の判断で本スライスに置いた scheduler の側の内容（設計で守ることを含む）は、後続 `phase1-emb-gate-rollback-scheduler` のエントリの直前のコメントから参照する。本小節の範囲として読まない。

本スライスは `src/` の production を変えない。テストが落ちたら実装を直さずに止まり、落ちた case と再現を `needs-design` issue に書いて返す。

- **確かめる経路**: facade の `Engine`（`src/embedding.rs`、crate root の `EmbeddingEngine`）の `run_audited` が `AuditedOutcome::Outcome(<terminal>)` を返す経路（監査が成功する経路）で、`Backend::TreeWalk` と `Backend::VmExperimental` に同じ入力を流す。各 case で tree と VM の両方の結果が `AuditedOutcome::Outcome` であることを assert する。`Engine::run` も同じ `run_audited_inner` を通り、`AuditedOutcome::Outcome` のときはその中の outcome を返す（`src/embedding.rs:2302-2318`・3729-3736）。
- **確かめる terminal と要素**:
  - EMB-AT-07: (a) `Completed`・`Exited`・`RuntimeError`・`BudgetExceeded`・`DeadlineExceeded`・開始前の `Cancelled`・実行中の `Cancelled` のあと、context は poison されず（`is_poisoned()` が false）、同じ context の次の execution が `Completed` に達する。(b) frame clean: 関数の呼び出し・`try` の handler・ループの内側で terminal になったあと、次の execution で前の execution の関数の local が見えず、前の execution の `try` の handler が次の execution の未捕捉 error を捕まえず、次の execution の error の trace に前の execution の frame が現れない。(c) `InternalFailure` は context を poison し、以後の run と状態操作を拒否する（`TreeWalk` の engine で、既存の `e4_internal_failure_poisons_and_blocks_reuse`・`e6_run_panic_maps_to_internal_failure_and_poisons` が確かめる）。
  - EMB-AT-08: (a) `Completed` は binding（新規の `let`・代入）・captured cell・List/Dict（index 代入・`push`・`pop`・入れ子の index 代入・Dict の key の追加）・function（再定義）・module marker（import した module の展開済みの印）をすべて commit する。(b) `Exited` も実行済みの文まで commit する。(c) `try` で catch した error のあとに `Completed`・`Exited` で終われば、catch の前と後の変更をどちらも commit する。(d) `RuntimeError`・`BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled` は 5 種をすべて execution 開始時点へ戻す。(e) 完了済みの外部 I/O（filesystem の書き込みと stdout）は rollback のあとも残り、最終 `Terminal` が commit の case で `context_committed = true`、rollback の case で `context_committed = false`、どの case も `host_effects_may_remain = true` を持つ。(f) (a)〜(e) が tree と VM で一致する（outcome・次の execution から見える状態・監査の列）。
  - scheduler の `Engine`（`src/engine.rs`）の case は後続のスライス `phase1-emb-gate-rollback-scheduler` の範囲。`Engine::run` が監査失敗を返す経路、`run_audited` の `AuditedOutcome::AuditFailed`、未捕捉の capability 拒否が `RuntimeError` に写る経路、`VmExperimental` の engine での (c) の case は後続のスライス `phase1-emb-gate-rollback-mapped-terminals` の範囲。登録 host function の外部効果は `phase1-emb-gate-rollback-mapped-terminals` の範囲（判断役が選択（PR #746）、Q1=A）。
- **実装範囲**:
  1. EMB-AT-08（facade、tree と VM）: `src/embedding.rs` の `audit_vm_triple_b_tests`（tree と VM に同じ入力を流し、監査の列と outcome を比べる `assert_parity_on`・`Input`・`side_full`）に、単体テスト `emb_at_08_terminals_commit_or_roll_back_all_language_state_in_both_backends` を足す（case を別のテスト関数に分けてよい。名前は `emb_at_08_` で始め、分けたら PR 本文に一覧を書く）。
     - 1 回目の run: binding（`x`）・captured cell を持つ closure（`get`）・List（`xs`）・Dict（`d`）・入れ子の List（`nested`）・function（`f`）を作り、resolver で module（top-level に `print` を持つもの）を import して `Completed` にする（`Input.modules`）。
     - 2 回目の run（case ごと）: 5 種をすべて書き換える（`x` の代入と新規の `let`、captured cell の代入、index 代入・`push`・`pop`・入れ子の index 代入、Dict の key の追加、`f` の再定義、まだ import していない 2 つ目の module の import）。そのあと `print` を 1 回と write_file で `@data` への書き込みを置き、終わり方を case ごとに変える: `Completed`、`Exited`（`exit` を grant し `exit(3)` のあとに文を置く）、catch のあとの `Completed`・`Exited`（`try` の中で書き換えて error を起こし、`catch` の中でも書き換える）、`RuntimeError`（未定義の名前）、`BudgetExceeded`（`Input.tweak` で fuel を絞る）、`DeadlineExceeded`、実行中の `Cancelled`。
     - `DeadlineExceeded`・実行中の `Cancelled` は、書き換えのあとで止める。監査の queue の上限（`max_pending_bytes`）で yield させ、yield の配送を受けた sink が `FakeClock` を進める・request の token を cancel する形（`PendingThenCancelSink` に近いもの。Ack を返す）で作る。止まる位置は、書き換えと write_file のあとで yield→resume のあとの境界の検査（tree は `src/eval.rs:1997-2001`、VM は次の境界）まで進む文の並びにする。この形で止まる位置を書き換えのあとにできなければ、実装役は止まって返す。
     - テスト用ヘルパ: `audit_vm_triple_b_tests` の `#[cfg(test)]` に、自前の `AuditSink` を受け取る `side_full` の変種と、clock と token を外から渡せる `assert_parity_on`・`request_for` の変種を足してよい。比較は `assert_parity_on` と同じ `comparable`・`comparable_outcome` を使い、比較から除くものを増やさない。clock と token は tree と VM で別にする（または tree の run と VM の run の間で clock を戻す。`assert_parity_on` の `deadline_passed` の `clock.set(0)` と同じ考え方）。
     - stdout の grant: テスト用の `Input`・`capabilities` に、中身を取り出せる `Output`（`src/embedding.rs:6119` の `CapturingOutput` と同じ形のもの）を `CapabilitySet::builder().stdout(...)` で渡す grant を足す（tree と VM で別の `Output` にして中身を比べる）。module の top-level の `print` と probe の `print` もこの grant で動く。
     - 3 回目の run（probe）: 5 種の値を `print` し、2 回目の前の値か後の値かを stdout の `Output` で比べる。2 つ目の module の module marker は、probe でもう一度 import して top-level の `print` が走るか（rollback なら走る、commit なら走らない）で観測する。
     - 期待: commit の case は 5 種すべてが 2 回目の後の値、rollback の case は 5 種すべてが 2 回目の前の値。どの case も write_file のファイルと 2 回目の `print` の出力が残り、最終 `Terminal` の `context_committed`・`host_effects_may_remain` が上の (e) のとおりで、tree と VM で `assert_parity_on`（またはその変種）が通る。
  2. EMB-AT-07（facade、tree と VM）: 同じ module に単体テスト `emb_at_07_frame_clean_and_reuse_after_each_terminal_in_both_backends` を足す（分けるなら名前は `emb_at_07_` で始める）。
     - 2 回目の run を、関数の呼び出しの中の `try` の本体の中のループの中で terminal にする（`RuntimeError` は catch されるので、`try` の外側の関数で起こすか `catch` の中で起こす。`BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled` は `try` の中でよい）。関数の local に `let secret_local = ...` を置く。`Exited` も同じ位置で起こす。開始前の `Cancelled` は `Input.pre_cancel` で作る。
     - `DeadlineExceeded`・実行中の `Cancelled` は、1 の部品（`max_pending_bytes` の監査 queue の上限の yield）では作らず、slice fuel の yield を契機にする（判断役が選択（PR #746）、Q2=A）。queue の上限の yield は関数の中では両 backend とも起きない（tree `src/eval.rs:1986` の `!self.in_driver_call()`、VM `src/vm.rs:1042` の `queue_top_level = depth == 1`、既存テスト `avt_at_13_function_and_callback_bodies_do_not_yield`）ためである。テストの side に `audit_slice_fuel`（`src/embedding.rs:394` の `EngineBuilder::audit_slice_fuel`、または `slice_side`（`src/embedding.rs:10529`）と同じく build の後に `config.audit_slice_fuel` へ入れる形）を足し、yield の配送を受けた sink が `FakeClock` を進める・request の token を cancel する（Ack を返す）。関数は文レベルで呼ぶ（`f()` を 1 文に置き、式の中で呼ばない。文レベルのユーザー関数呼び出しは driver 上の Call frame で実行され、本体の文・反復の境界は `src/eval.rs:1965` の slice の判定を通る（1962-1964 行のコメント、3786-3812 行）。安全側の指定で、`eval_call` → `drive_call_body`（`can_yield = false`）の再入を通らないことを形で保つ）。監査の列には slice yield の Yielded/Resumed（`SliceFuelExhausted`）が入るが、比較は `comparable`・`comparable_outcome` のままで、除くものを増やさない。止まる位置が関数の中の `try` の本体のループの中にならない、または tree と VM で outcome・監査の列が一致しないなら、実装役は止まって返す（1 の止まる位置と同じ逃げ道）。
     - 3 回目の run（probe）: `secret_local` の参照が `Name` の `RuntimeError` になる。別の probe で、`try` の外の未捕捉 error が `RuntimeError` で返り、その `trace` に 2 回目の関数の frame が現れない。4 回目の run が `Completed` になり、`is_poisoned()` が false。
     - case は `Completed`・`Exited`・`RuntimeError`・`BudgetExceeded`・`DeadlineExceeded`・開始前の `Cancelled`・実行中の `Cancelled`。tree と VM で `assert_parity_on`（またはその変種）が通る。
  3. `docs/phase-gates.toml` の 2 行（実装 PR で書く。判断役が選択（issue #745）の設計で守ること (1)・(2)）:
     - EMB-AT-07: `tests` に 2 のテストと、既存の `src/embedding.rs::e4_internal_failure_poisons_and_blocks_reuse`・`src/embedding.rs::e6_run_panic_maps_to_internal_failure_and_poisons` を並べる。
     - EMB-AT-08: `tests` に 1 のテストと、既存の `src/embedding.rs::e4_runtime_error_rolls_back_language_state`・`e4_completed_commits_language_state`・`e4_caught_error_then_completed_commits`・`c7_exit_commits_language_state`、`tests/audit_hostcall.rs::hem_at_01_rollback_terminal_keeps_host_effects_may_remain` を並べる。
     - 2 行とも `open` に `phase1-emb-gate-rollback-scheduler`・`phase1-emb-gate-rollback-mapped-terminals`・`fix-run-audit-failure-outcome`・`fix-handle-execution-cancel-token` を置く。`fix-handle-execution-cancel-token` は 50e71ff の設計が置いていたもので、そのまま残す。
     - `note` には、どの API の・どの terminal を・どのテストで確かめたかを書く: 「facade の `Engine` の `run_audited` が `AuditedOutcome::Outcome` を返す経路で、`TreeWalk` と `VmExperimental` に同じ入力を流し、<terminal の並び> を <テスト名> で確かめた。(c) は `TreeWalk` の engine で `e4_internal_failure_poisons_and_blocks_reuse`（開始前の前提条件の違反）・`e6_run_panic_maps_to_internal_failure_and_poisons`（実行中の panic）が確かめた。(e) は filesystem の書き込みと stdout で確かめた」。open の各スライスについては、「scheduler の `Engine` の case は `phase1-emb-gate-rollback-scheduler` の範囲。写像を通って到達する terminal の case と、登録 host function の外部効果は `phase1-emb-gate-rollback-mapped-terminals` の範囲。`Engine::run` の監査失敗の写像（embedding-api の逸脱一覧の `Engine::run` の監査失敗の行）が §10 規則 5 と合わないあいだは数えない。`fix-run-audit-failure-outcome` が `done` になったら、監査失敗の case を `tests` に足してから数える。`fix-handle-execution-cancel-token` は scheduler の `Cancelled` のあとの再利用（execution-control の逸脱一覧の cancel token の行）の範囲」と書く。CLI の VM 経路は EMB-AT-17 の行（`cli-vm-engine-route`）の範囲と書く。
- **範囲外**:
  - テストが落ちたときの実装の直し（落ちたら止まって返す）。本スライスの `depends_on` は変えない。
  - 上の「確かめる terminal と要素」の最後の項目に挙げた後続の 2 本の範囲。
  - nonterminal の handle の drop（§10 規則 2。EMB-AT-06 の行）。
  - CLI の VM 経路（REPL・file/stdin）の transaction（EMB-AT-17 の行、`cli-vm-engine-route`）。
  - 冒頭の設計ステータス段落と §14 の E9 の行の文言の直し。
- **受入基準（phase1-emb-gate-rollback）**:
  - **EGR-AT-01**（全 language-state の commit/rollback、tree と VM）: 実装範囲 1 のテストが通る。確かめ方: `cargo test --lib emb_at_08`。PR 本文に case（terminal）× 5 種の表と、各 case の `context_committed`・`host_effects_may_remain` を書く。実装 PR で、tree の `finalize_session` の rollback（`src/eval.rs` の `rollback_submission` の呼び出し）を一時的に外すと rollback の case が落ちることを確かめ、結果を PR 本文に書く（外した変更は commit しない）。
  - **EGR-AT-02**（frame clean と再利用、tree と VM）: 実装範囲 2 のテストが通る。確かめ方: `cargo test --lib emb_at_07`。PR 本文に case × 観測（local が見えない・前の handler が捕まえない・trace に前の frame が現れない・次が `Completed`・poison されない）の表を書く。
  - **EGR-AT-03**（tree と VM の差分）: EGR-AT-01・02 の各 case が `assert_parity_on`（またはその変種。比較は `assert_parity_on` と同じ `comparable`・`comparable_outcome` で、除く・揃えるものを増やさない）を通り、各 case の結果が tree と VM の両方で `AuditedOutcome::Outcome` である（[開発ループ手順書](loop-runbook.md) §14.1 の差分テストへの追加）。確かめ方: EGR-AT-01・02 と同じ。
  - **EGR-AT-04**（gate の行）: `docs/phase-gates.toml` の 2 行が実装範囲 3 のとおりで、`cargo test --test phase_gates_contract -- --nocapture` が通り、Phase 1 の「満たした」の数が変わらない（設計時点は `満たした 4 / 全 13`）。確かめ方: 実装前後の出力を PR 本文に貼り、2 行の要素ごとに確かめたテストを並べた対応表を書く。
- **想定の変更規模**: `src/` の production の差分は 0 行。`src/embedding.rs` の `#[cfg(test)]` +250〜500 行（sink の部品と、自前の sink・clock・token を受け取るテスト用ヘルパ、stdout の grant を含む）、`docs/phase-gates.toml` 2 行の書き換え。触る仕組みは facade の Engine API の transaction のテスト 1 つ、受入基準は 4 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。言語の挙動・課金・監査を変えないが、確かめる対象が tree と VM の両方にあるので、§14.1 の差分テストへの追加（EGR-AT-03）を受入基準に入れた。
- **触る trust boundary と脅威**: 実行時の境界の挙動は変えない（production の差分 0）。テストで確かめるのは、TM-020（context の再利用で前の execution の状態が次へ漏れる。rollback と frame clean のテストを TM-AT-20 の context 部分に加える）、TM-017（backend の差で副作用の順・状態が変わる。EGR-AT-03 が tree と VM の監査の列と状態の一致を確かめ、TM-AT-17 に加える）、B5（監査 sink）へ完了済み外部効果が `host_effects_may_remain` で記録されること（§10 規則 6）である。受入基準は増やさない。
- **設計時点の事実**（main 33bd804。`src/` は 7e315d2 から `src/capability.rs` だけが変わっていて、下の行番号は 33bd804 で読み直した）:
  - facade の run と poison: `src/embedding.rs:2272-2318` の `run` は poison 済みの context と `running` 中の再入を `InternalFailure` で拒否し、`run_audited_inner`（2542 行）の結果が `InternalFailure` のときだけ `context.poisoned = true` にする。`AuditedOutcome::Outcome` のときは `into_execution_outcome`（3729-3736 行）が中の outcome を返す。`Engine::builder()` の既定の backend は `TreeWalk`（199 行）で、`e4_internal_failure_poisons_and_blocks_reuse`（5094 行）・`e6_run_panic_maps_to_internal_failure_and_poisons`（5268 行）はこの既定の engine で `Engine::run` を回す。
  - parity の部品: `assert_parity_on`（9488-9518 行）は中で `FakeClock::new()` を作り、helper の `run`（9395 行）が `run_audited` を呼ぶ。`side_full`（9308 行）は `InMemoryAuditSink`・`ScriptedAuditSink` を作る。`request_for`（9368 行）は `input.pre_cancel` で token を作る。`Input`（9128 行）は `modules`・`tweak`・`pre_cancel`・`deadline_passed`・`exit` を持つ。`capabilities`（9220 行）は filesystem・`ProcessExit`・module resolver を grant する。`PendingThenCancelSink`（9882 行）は受け取った envelope の累計が 2 件以上になった submit で token を cancel し `Pending` を返す（9901 行の `if submits.len() >= 2`。1 回目の submit の batch が 2 件以上ならそこで cancel する）。`CapturingOutput` は 6119 行。
  - tree の transaction: `src/eval.rs:1524` の `begin_execution_from_graph` は transactional なら journal を張り、graph から展開した module を `RunSession.newly_expanded` に持つ。`finalize_session`（1776 行）は失敗なら `rollback_submission` と `forget_graph_modules`（1794 行）を行う。`abort_session`（1737 行）は `frames` を `base_depth` まで畳む。
  - VM の transaction: `src/embedding.rs:3169` の `run_vm_transactional` は失敗なら compiler の状態を checkpoint へ戻し、module marker は commit のときだけ足す。`Exited` は実行済みの文まで commit する（3253-3265 行）。VM の rollback は `src/vm.rs:1346` の `rollback_repl_chunk`。
  - 既存テストが見る範囲: `e4_runtime_error_rolls_back_language_state`（4998 行）・`e4_completed_commits_language_state`（5022 行）・`e4_caught_error_then_completed_commits`（5044 行）は `TreeWalk` の engine で top-level の `let` を見る。`c7_exit_commits_language_state`（5665 行）は `Exited` の commit を `TreeWalk` で見る。`avt_at_13_commit_and_rollback_across_yields`（10180 行）・`avt_at_13_mid_run_failure_rolls_back_like_tree`（10232 行）は tree と VM の top-level の `let` の commit/rollback を `assert_parity_on` で比べる。`tests/audit_hostcall.rs::hem_at_01_rollback_terminal_keeps_host_effects_may_remain`（594 行）は `TreeWalk` の `run_audited` で rollback の `Terminal` の `context_committed = false`・`host_effects_may_remain = true` を見る。本スライスの新しいテストは既存テストの期待値を変えない（既存のテスト関数を書き換えず、ヘルパは変種を足す）。
  - `docs/phase-gates.toml:130-140` の EMB-AT-07・08 の 2 行は `tests = []`。「満たした」は `tests` が空でなく `open` が空（同 18 行）。`open` に置く 4 本は `docs/slices.toml` にあり、`done` でない（`fix-run-audit-failure-outcome` と `fix-handle-execution-cancel-token` は `todo`）。
- **決定記録**:
  - 判断役が選択（issue #745）、Q1=A（前提の見直し）: 3 件の疑い（#729・#743・#745）に共通する原因は、行を「満たした」と数えるために要素の全数を本スライスの設計で決め、それを enum の variant の列挙だけで決めた結果、漏れた経路に裏付けの無い記録を書いたことである。本スライスを facade の `Engine` の監査が成功する経路の tree と VM のテストに絞り、確かめた経路を肯定の形でだけ記録する。scheduler の `Engine` の case は `phase1-emb-gate-rollback-scheduler`、写像を通って到達する terminal の case は `phase1-emb-gate-rollback-mapped-terminals`（`depends_on = ["fix-run-audit-failure-outcome"]`。到達する terminal の全数を 2 種類の探し方で突き合わせてから数える）へ回す。採らなかったもの: B（facade と scheduler のテストを置き、全数の突き合わせだけを後続へ移す）は scheduler の側を本スライスに残し、探し方の条件が A より弱い。
  - 判断役が選択（issue #745）、Q2=A: 2 行の `open` に `fix-run-audit-failure-outcome` を直接置き、`note` に「監査失敗の写像が §10 規則 5 と合わないあいだは数えない。そのスライスが `done` になったら監査失敗の case を `tests` に足してから数える」を書く。採らなかったもの: B（後続の `depends_on` にだけ入れる）は、行から既知の差が間接にしか見えない。
  - 判断役が選択（PR #746）、Q1=A: EMB-AT-08 の要素 (e)・(f) のうち登録 host function の外部効果は `phase1-emb-gate-rollback-mapped-terminals` の範囲とし、本小節（「確かめる terminal と要素」の最後の項目）と実装範囲 3 の 2 行の `note` にそう書く。そのスライスのエントリの直前のコメント（`docs/slices.toml`）に、要素 (e) の外部効果の種類についての条件と、そのとき設計役が取る扱いを足した（文言はそのコメントが正本）。理由: 2 行の `open` にすでに置かれるスライスの設計の条件に足すので、行が数えられる前にこの経路が読み直される。#745 の Q1=A で terminal に付けた条件と同じ形で既存の決定と一貫し、足すのはコメントと `note` の文言だけで、スライスも production も増やさない（[マニフェスト](manifesto.md) 原則 8・原則 9）。本スライスの `open` の 4 本・受入基準 EGR-AT-01〜04・実装範囲 1・2 は変えない。採らなかったもの: B（E9 の残りの host function の VM 対応を表す `todo` のスライスを足して 2 行の `open` に置く）は、逸脱一覧の行をスライスにする経路（[開発ループ手順書](loop-runbook.md) §10 の分割、§12.3 の流入の弁）の外でロードマップの項目を切ることになり、本スライスの範囲を超える。
  - 判断役が選択（PR #746）、Q2=A（判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/746#issuecomment-7650722146 〔Gemini G1 由来〕、判断 https://github.com/kamonabe1927/Tsumugi/pull/746#issuecomment-7650740756 ）: 実装範囲 2 の `DeadlineExceeded`・実行中の `Cancelled` だけ、契機を slice fuel の yield（`audit_slice_fuel`）に替え、関数は文レベルで呼ぶ。止まる位置が関数の中の `try` の本体のループの中にならない、または tree と VM で outcome・監査の列が一致しないなら、実装役は止まって返す。実装範囲 1、受入基準 EGR-AT-01〜04、production 0 行は変えない。理由: 小節の目標（§15 EMB-AT-07、「確かめる terminal と要素」の (b) の 3 つの観測を 7 種の terminal で確かめる）をそのまま保てるのは A だけで、検証を狭めず（[マニフェスト](manifesto.md) 原則 9、優先順位の表の「再現可能な検証」）、production も増やさない（原則 8、本小節の「本スライスは `src/` の production を変えない」）。確かめた事実（main 33bd804）: tree の `run_driver_inner`（`src/eval.rs:1965`）は slice の判定（`can_yield && (slice_exhausted() || forced_yield_due())`）を `in_driver_call()` によらず行い、queue の上限だけが `!self.in_driver_call()`（1986 行）で関数の中を除く。cancel・deadline の検査（1997-2001 行）は文・反復の境界で `in_driver_call()` を見ない。VM の `yield_point_boundary`（`src/vm.rs:1036-1081`）は `slice_active` の判定を先に行い、`queue_top_level = depth == 1` は queue の上限にだけ掛かる。sink への配送は tree が slice ごとの `flush_events`（`src/embedding.rs:2935-2937`）、VM が `on_yield`（3042 行）で、yield の理由を問わない。slice yield の位置と terminal の tree・VM 一致は `avsf_at_01_forced_yield_matches_tree_on_all_yield_points`・`avsf_at_02_real_slice_fuel_matches_tree`（`STATEMENT_SOURCES`、10612 行〜。文レベルの関数呼び出しの本体を含む）・`avsf_at_04_terminal_paths_match_tree_across_slice_yields`（10863 行）が固定している。確かめていないこと: 関数の中の `try` の本体のループの中で、slice yield のあとに cancel・deadline が両 backend で同じ境界・同じ監査の列で効くこと（VM 側の検査の位置は読んでいない。既存テストも無い）。ここは上の「止まって返す」で受ける。「文レベルで呼ぶ」は安全側の指定である: tree の `drive_call_body`（`src/eval.rs:1886-1917`、`run_driver(base, false)`）は yield しないが、yield できる driver の中では文レベルの呼び出しは driver 上の Call frame（3786-3812 行）で、式の中のユーザー関数呼び出しも式 frame から積む Call frame（`needs_expr_frame`、2608-2642 行、2815-2830 行、`CallDest::ExprResult`）で実行され、どちらも本体の境界が 1965 行の slice の判定を通る。`drive_call_body` の再入が残るのは式 frame にしない式（`eval_expr` の経路）だけである。大きな変更が要る疑い（loop-guard §4.3）には当たらない（言語の挙動・公開 API・スライスの目標を変えず、変わるのはテストの契機の指定だけ）。契機は `audit_slice_fuel`（`src/embedding.rs:394`、feature 条件なし）に限る。強制 yield のフック `set_force_yield_every_boundary`（`src/embedding.rs:2032-2033`）は `#[cfg(feature = "unstable-bytecode")]` 限定で、追加先の `audit_vm_triple_b_tests`（9102-9103 行）は `#[cfg(test)]` だけなので、使うと `--no-default-features` でコンパイルできないか gate のテストがその構成から外れる（Gemini https://github.com/kamonabe1927/Tsumugi/pull/746#issuecomment-7651663773 の G1。判断の候補の 2 つの契機の片方に絞る文言の直しで、新しい判断ではない）。採らなかったもの: B（2 種の terminal だけ止める位置を top-level の `try` の本体のループの中に下げる）は、この 2 種で (b) の「関数の呼び出しの内側」を確かめず、どのスライスにも渡らない穴を残す。C（文言はそのままにし、止まって返すの逃げ道だけを足す）は、main で成り立たないと分かっている形を `ready` として実装役に渡すことになり、[ドキュメント運用ガイド](documentation-guide.md)「ready の条件」に合わず往復を 1 回増やす。D（production を変えて queue の上限の yield を関数の中でも起こす）は、監査の yield 点の挙動を目標の章の変更なしにテストの都合で変え、`avt_at_13_function_and_callback_bodies_do_not_yield` が固定する契約と「production 0 行」を崩すので、マニフェストに反しうる（原則 4・原則 5）。

### fix-resumed-host-call-leak 実装スライス（execution が terminal で session を畳むときに、未消費の host call の結果と pending を捨てる）

PR #764（`audit-host-function-scope` の設計）の判断の候補で見つかった、未消費の `resumed_host_call` の持ち越しを直す（親 REV-007。本書の逸脱一覧の §10 の行）。
§10 規則5・7 と [脅威モデル](threat-model.md) TM-020 の目標の文は変えず、評価器の側を目標に合わせる。
置き場所・捨てる位置・受入基準の置き方は、判断役が選択（PR #764）の Q9=B・Q10=A・Q11=A と、RHL-AT-03 の確かめ方は判断役が選択（PR #768）の Q1=A による（下の「決定記録」）。

- **設計時点の事実（main 72e835c で設計役がコードを読んで確かめた。判断の候補は main 42f476a で確かめたもので、下の行番号は 72e835c でも同じだった）**:
  - `resumed_host_call` に値を入れるのは `resume_host_call`（`src/eval.rs:1709-1725`、`pending_host_call` の `call_id` が一致したときだけ `:1719`）だけである。`None` にするのは `take()` の 2 か所（式 frame の `step_target_call` の `CallTarget::Cooperative` の `:3034`、`eval_cooperative_call` の `:4669`）と `abort_session`（`:1767`）と初期化（`:765`）だけである（`resumed_host_call` を grep して確かめた）。
  - 2 つの `take()` は `call_id` を照らさず（`_call_id`）、`charge(ChargeKind::Invocation)`・引数の評価・`start_cooperative_call` の `resolve_cooperative_call`（grant と arity の判定、`src/eval.rs:4695`。grant が無ければ `src/host_function.rs:602-604` の `capability_denied`）より前で結果を消費する。
  - `finalize_session`（`src/eval.rs:1776-1790`）は session が無ければ先頭で return し（`:1777-1779`）、あれば transaction の commit / rollback と module の解決マーカーの巻き戻しだけを行う。`resumed_host_call`・`pending_host_call`・`yield_for_host_call`・`yield_for_audit_queue` に触れない。
  - `finalize_session` の呼び出し元は、`run_slice` の Terminal の 3 つの道（poll_index の枯渇 `:1663`、`Done` `:1677`、`Err` `:1686`）と `abort_session`（`:1760`）の 4 か所だけである。`abort_session` は `finalize_session(false)` のあとで上の 4 つを session の有無によらず捨てる（`:1766-1769`）。
  - `abort_session` を呼ぶのは、監査付きの driver の flush 失敗で yield 中だった場合（`src/embedding.rs:3024`）、`wait_for_host_call` の 3 つの道（ticket が無い `:3626`、cancel・deadline `:3650`、`resume_host_call` の失敗 `:3663`）、scheduler の handle の poll の step 4（HostCallPending 中の cancel・deadline `src/engine.rs:748`、`resume_host_call` の失敗 `:772`）、handle の非 terminal の Drop（`:1308`）である。監査付きの driver（`src/embedding.rs` の `run_audited_driver` の poll の loop、`:3005-3056`）も handle の経路（`src/engine.rs:1046-1068` の `drive_one_slice` の写し、`:849-858` の `SlicePoll::Terminal`）も `run_slice` の Terminal を outcome へ写すだけで `abort_session` を通らない。Terminal の handle は Drop でも `abort_session` に来ない（`:1295-1297` の先頭の return）。
  - 次の execution の据え直し（`install_execution_state`、`rearm_budget_for_repl`、`begin_execution_from_graph`）も上の 4 つを消さない（`resumed_host_call` への代入が上の場所だけであることから）。
  - 漏れに届く道: 監査付きの driver は `wait_for_host_call`（`src/embedding.rs:3620-3670`）で、cancel → deadline の checkpoint のあとに `try_take_value` → `resume_host_call` し、`continue` で次の `run_slice` に入る。その `run_slice` の `run_driver_inner` は、再評価する文の前の境界で cancel → deadline の checkpoint（`src/eval.rs:1997-2005`）を行い、`Err` なら `run_slice` の `Err` の道（`:1679-1687`）で `finalize_session` して Terminal を返す。checkpoint が通ってから再評価の文に届く前の間に cancel・deadline が立つと、結果は消費されずに残る。scheduler の handle の経路は poll の step 4 で checkpoint（`src/engine.rs:743`）→ `try_take_value` → `resume_host_call`（`:769`）→ state を `Ready`（`:782`）とし、同じ poll の step 6（先頭のとき）か、先頭でなく `SchedulerPreempted` を返した後の poll の step 6 で `run_slice` に入る（`:803-805`）。この `run_slice` の先頭の checkpoint で止まれば同じく残る。どちらの道も、clock の `now()`（step 4 と `wait_for_host_call` の deadline の checkpoint が呼ぶ）の中で ticket を complete し、同じ呼び出しの中で cancel token を cancel すれば、thread を使わずに決定的に届く（`tests/sync_run_host_call.rs` の `TestClock` は `now()` の中で complete する。cancel を足した変種にする）。
  - scheduler の handle の経路の次の execution（PR #768 のレビュー https://github.com/kamonabe1927/Tsumugi/pull/768#issuecomment-7740436580 の反例と判断 Q1=A。main 72e835c で設計役が読んで確かめた）: `ExecutionHandle::cancellation_token` は `self.context.evaluator.cancellation_token()` を返し（`src/engine.rs:688-690`）、`ExecutionRequest` は field を持たず（`:417-421`）、`src/engine.rs` に `reset_config_with_token`・`rearm_budget_for_repl` の呼び出しは無い（grep。据え直すのは facade の `src/embedding.rs:3458-3468` だけ）。cancel token は context の寿命で、[実行予算・協調実行仕様](execution-control.md) の逸脱一覧の issue #363 の行（`fix-handle-execution-cancel-token`）が現在状態として記録している。deadline も context の `BudgetConfig` の絶対値と単調な clock で判定する（`src/budget.rs:1572-1583`）。したがって、この経路で 1 回目を cancel・deadline で terminal にすると、同じ context の 2 回目の handle も最初の checkpoint で同じ terminal になり、漏れた値に届かない（レビュー役が main 72e835c の一時テストで、cancel の後の 2 回目の handle が `Cancelled` になることを確かめた）。この経路で「2 回目の execution に前の値が渡らない」を端から端まで確かめられるのは `fix-handle-execution-cancel-token` が入った後である。cancel・deadline 以外の terminal が注入の後・消費の前に起きる道は、本設計では探していない。
  - 評価器の 4 つの field を外から見る口は無い。`ExecutionContext` の `evaluator` は private（`src/engine.rs:323-325`）で、`Evaluator` の `pending_host_call`（`src/eval.rs:610`）・`yield_for_host_call`（`:653`）・`resumed_host_call`（`:659`）・`yield_for_audit_queue`（`:673`）も private で、読む関数は無い（grep）。scheduler の handle を poll して Terminal に届かせた後の評価器の状態は、`src/engine.rs` の test からも `tests/` からも読めない。評価器の公開の入口 `run_slice`（`:1602`）・`take_pending_ticket`（`:1697`）・`resume_host_call`（`:1709`）・`cancellation_token`（`:899`）は `src/eval.rs` の unit test から呼べ、handle の poll の step 4・6 と同じ順（`take_pending_ticket` → ticket の完了 → `resume_host_call` → `run_slice`）を通せる。
  - 判断の候補の再現（前の設計役の一時テスト。PR には入っていない）: 1 回目の実行で `Pending` → 完了 + cancel → 次の slice 先頭の checkpoint で `Cancelled`。同じ context の 2 回目の実行で fetch を grant しないのに `let r = fetch(); mark(r)` が `Completed`、`start` は 1 回のまま、`mark` は 1 回目の結果 42 を受け取った。本設計役は再現を流していない（受入基準 RHL-AT-01・02 が固定する。評価器の 4 つが Terminal の後に残らないことは RHL-AT-03・04 が確かめる）。
  - session の無い所でこの 4 つが立つ道は無い。`pending_host_call` を `Some` にするのは `start_cooperative_call` の `Pending` の分岐（`src/eval.rs:4743`）だけで、そこへ届くのは `may_yield = can_yield_ctx && !in_driver_call()` が真のとき（`:4712`。偽なら ticket を cancel して `InternalControl`）である。`can_yield_ctx` を真にするのは `run_driver`（`:1939`）が `can_yield = true` で呼ばれたときで、`can_yield = true` で呼ぶのは `run_slice`（`:1625`）だけ（`drive_body` は `:1826` の `false`、`drive_call_body` は `:1911` の `false`）。`run_slice` は session が無ければ `expect` で止まる（`:1603-1606`）。`yield_for_host_call` を真にするのは同じ分岐（`:4747`）だけ、`yield_for_audit_queue` を真にするのは `run_driver_inner` の `can_yield` の境界（`:1986-1987`）だけ、`resumed_host_call` は `pending_host_call` が `Some` のときしか入らない。したがって、捨てる処理を `finalize_session` の session の有無の return より後に置いても、session の無い呼び出し（AdmissionQueued 中の中断の `abort_session` など）で捨て損ねる値は無い。
  - VM は host function を build で拒否する（`src/embedding.rs:484`、`ConfigError::HostFunctionsWithExperimentalBackend`）。`src/vm.rs` に `resumed_host_call`・`pending_host_call` は無い（grep）。VM に同じ経路は無い。
  - 漏れを固定する既存テストは無い。cooperative host function の `Pending` を使うテスト（`tests/sync_run_host_call.rs`、`tests/scheduler_api.rs`、`tests/engine_api.rs`）は、結果を注入した execution が `Completed` まで進むか、cancel・deadline を注入の前に受けて `abort_session` を通る（例: `cancel_during_wait_ends_before_deadline_and_rolls_back`、`host_resume_head_continues_in_same_poll_and_cancel_before_complete_is_unchanged`）。`src/eval.rs` の `abort_session` の unit test（`:5335` ほか）は `abort_session` の後片付けを見る。どれも本スライスで期待値は変わらない見込みである（Completed の道では注入した結果はすでに消費されていて、捨てる値が無い）。
- **実装範囲**:
  1. `finalize_session`（`src/eval.rs`）で、session を取り出して transaction と module を畳んだあと（session が無いときの先頭の return より後）に、`resumed_host_call` と `pending_host_call` を `None` に、`yield_for_host_call` と `yield_for_audit_queue` を `false` にする。commit / rollback のどちらの道でも捨てる。`pending_host_call` が ticket を持っていれば、ticket の drop が cancel に当たる（`src/host_pending.rs` の `HostCallTicket` の `Drop`）ので、遅着の結果は破棄される。
  2. `abort_session` の今の後片付けの行（`:1766-1769`）は残す（session が無い AdmissionQueued 中の中断の no-op を変えない）。
  3. 監査の event は足さない。開いた host call を `HostCallFinished` で閉じる処理は `audit-host-function-scope`（PR #764、判断 Q7=A）が同じ所の「捨てる前」に置く。
  4. `finalize_session`・`resumed_host_call` の doc comment に、Terminal で捨てること（§10 規則7、TM-020）を書く。
  5. done にする実装 PR で、本書の逸脱一覧の §10 の行（未消費の host call の結果の持ち越し）を削除する。
- **範囲外**:
  - 監査の triple と、Terminal の前に開いた host call を閉じること（`audit-host-function-scope`。PR #764 は §6.6 の一時停止で、本スライスの done の後に事実を書き直す）。
  - 登録 host function を `max_host_calls` に数えること（`fix-host-function-call-charge`）。
  - `take()` で `call_id` を照らすこと（判断 Q10 の C。採らない）。
  - 関数本体・callback 本体の中の cooperative の Pending yield（今のとおり `may_yield = false` の規約違反の `InternalControl`）。
  - scheduler の handle の経路の監査（`audit-handle-path-sink`）。handle の経路の `abort_session` は監査を通さない。
  - VM（同じ経路が無い。上の「設計時点の事実」）。
  - scheduler の handle の経路で「2 回目の execution に前の値が渡らない」を端から端まで確かめること。今の main ではこの経路の cancel token が context の寿命で、1 回目を cancel・deadline で terminal にした後の 2 回目は最初の checkpoint で止まる（上の「設計時点の事実」）。確かめられるのは `fix-handle-execution-cancel-token`（`todo`、HCT-AT-01..04）が入った後で、そのスライスの受入基準・`depends_on`・`order` は本 PR で変えない（PR #768 の判断 Q1=A）。
  - scheduler の handle ごとに cancel token を張り直すこと（`fix-handle-execution-cancel-token`。PR #768 の判断 Q1 の C。採らない）。
- **観測される変化**: facade（`Engine::run`・`Engine::run_audited` の監査付きの driver）の経路で、cooperative host function の結果を注入したあと、消費される前に terminal になった execution の後、同じ context の次の execution で、その結果が最初の cooperative の呼び出しに渡らなくなる。grant があれば `start` が改めて呼ばれ、無ければ catch 可能な capability error になる（今は grant の有無によらず前の execution の値を受け取り、`start` は呼ばれない）。1 回目の execution の outcome・rollback・usage は変わらない。scheduler の handle の経路では、評価器の 4 つが Terminal の後に捨てられるようになるが、cancel・deadline の後の次の execution は今も最初の checkpoint で止まるので、host から見える変化は無い（上の「設計時点の事実」）。上記以外の既存テストの期待値は変えない。変える必要が出たら実装を止めて判断待ちにする。
- **受入基準（fix-resumed-host-call-leak）**: どれも「1 回目の実行」は、cooperative の `fetch`（arity 0）が `Pending` を返し、clock の `now()` の中で ticket を値 42 で complete し、同じ呼び出しの中で cancel token を cancel する形で、注入の後・消費の前に `Cancelled` で終わる execution とする（thread を使わない。上の「設計時点の事実」の「漏れに届く道」）。script は `let r = fetch()\nmark(r)\n`（`mark` は引数を記録する同期 host function）。
  - **RHL-AT-01**（監査付きの driver、grant あり）: `Engine::run_audited` と `Engine::run` の両方で、1 回目の実行が `Cancelled` になり `mark` が呼ばれない。同じ context の 2 回目の実行（fetch を grant し、2 回目の `start` は `Ready(Ok(Int(7)))` を返す）で `start` がもう一度呼ばれ（計 2 回）、`mark` は 7 だけを受け取り（42 を受け取らない）、outcome は `Completed` である。確かめ方: `tests/` の結合テスト（`tests/sync_run_host_call.rs` の fixture を使うか同じ形の fixture を置く）。
  - **RHL-AT-02**（監査付きの driver、grant なし）: RHL-AT-01 と同じ 1 回目の後、同じ context の 2 回目の実行で fetch を grant しない（`mark` は grant する）と、`start` は 1 回のまま、`mark` は呼ばれず、outcome は未 grant の host function を新しい context で呼んだときと同じ capability error の `RuntimeError` になる（error の code を新しい context での実行の結果と比べる）。`try`/`catch` で包んだ 2 回目（`try\n  let r = fetch()\n  mark(r)\ncatch e\n  mark(0)\nend\n` の形）では catch の本体へ入り、`mark` は 0 だけを受け取る。確かめ方: RHL-AT-01 と同じ結合テスト。
  - **RHL-AT-03**（scheduler の handle の経路の Terminal の後の評価器）: scheduler の handle の poll と同じ道（step 4 の注入の後、step 6 の `run_slice` の先頭の checkpoint で Terminal）で `Cancelled` になったあと、評価器の `resumed_host_call`・`pending_host_call` が `None`、`yield_for_host_call`・`yield_for_audit_queue` が `false` である。確かめ方: scheduler の `Engine` の handle を poll した後の評価器の field を読む口が無い（上の「設計時点の事実」）ので、RHL-AT-04 と同じ `src/eval.rs` の unit test で、cooperative の `fetch` を登録した評価器に session を開き、`run_slice` が `Pending` で yield した後に `take_pending_ticket` → ticket を値 42 で complete → `resume_host_call` → cancel token を cancel → `run_slice` の順に呼び、`run_slice` が先頭の checkpoint の `Err`（`Cancelled`）の道で Terminal を返すことと、その後の 4 つを確かめる（RHL-AT-04 と違い、`resumed_host_call` を test 用に作らず、handle の経路と同じ公開の入口だけで注入する）。そのためだけに評価器・`ExecutionContext` に field を読む口を足さない（PR #768 の判断 Q1=A の「設計で守ること」）。
  - **RHL-AT-04**（評価器の後片付け）: `src/eval.rs` の unit test で、`resume_host_call` の後に `run_slice` が Terminal を返す 3 つの道（先頭の checkpoint の cancel による `Err`、未捕捉の runtime error の `Err`、`Done`。`Done` と `Err` は `resumed_host_call` が残る形を test 用に作ってよい）のそれぞれの後で、`resumed_host_call`・`pending_host_call` が `None`、`yield_for_host_call`・`yield_for_audit_queue` が `false` である。`Pending` のまま（ticket を引き取らずに）Terminal になる道では ticket が cancel されている（completer の `is_cancelled`）。session の無い評価器で `abort_session` を呼んでも今どおり no-op で panic しない。
  - **RHL-AT-05**（既存の挙動）: `tests/sync_run_host_call.rs`・`tests/scheduler_api.rs`・`tests/engine_api.rs` の既存テストと `src/eval.rs` の `abort_session` の unit test が期待値を変えずに通る（`cargo test`）。
- **tree と VM**: VM は host function を build で拒否し、同じ経路を持たない（上の「設計時点の事実」）ので、[開発ループ手順書](loop-runbook.md) §6.7 の差分テストには足さない（判断 Q11=A の候補の文のとおり）。言語の挙動の変更は tree の評価器の中だけで、VM の挙動は変わらない。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B2（capability dispatcher。grant の判定より前に前の execution の結果を返す迂回）と B3（host function registry/callback。`start` を呼ばずに結果が script に渡る）。§10 の TM-020（context の再利用で前の実行の入力が次の実行へ漏れる）と TM-013（host function が未 grant でも結果が script に届く）。対する受入基準は RHL-AT-01・02（facade の経路で、2 回目の実行で前の値が現れず、未 grant なら callback 呼び出し 0 の capability error。§11 の TM-AT-20 の capability・context の部分と TM-AT-13 の grant の部分の形）と、scheduler の handle の経路で Terminal の後に評価器が値を持たないことを確かめる RHL-AT-03・04。
- **想定の変更規模**: `#[cfg(test)]` を除く `src/` は `src/eval.rs` の `finalize_session` に約 5〜20 行（4 つの field を捨てる行と doc comment）。テストは結合テスト約 100〜220 行、unit test 約 90〜180 行（RHL-AT-03 を unit test の側に置いたため。PR #768 の判断 Q1=A）。受入基準 5、触る仕組みは「評価器の session の畳み方」1 つで、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **依存**: なし。
- **決定記録**（判断役が選択（PR #764）。判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/764#issuecomment-7733464146 、判断 https://github.com/kamonabe1927/Tsumugi/pull/764#issuecomment-7733523641 ）:
  - **Q9=B**（持ち越しを、`audit-host-function-scope` の範囲に入れず、先に入れる fix のスライスで直す。`order` は [開発ループ手順書](loop-runbook.md) §8 の「不具合の報告」の既定どおり今ある `ready` より前）。理由: 持ち越しは監査の triple と関係なく、いまの main にある capability 判定の迂回である（[マニフェスト](manifesto.md) 原則 2、優先順位の表「明示的なcapability > ambient authority」、§10 規則7、TM-020）。範囲に入れる案（A）は、迂回の修正を設計前の依存 2 本（`audit-host-function-scope` と `fix-host-function-call-charge`）の後ろに置き、script の値・error・出力を変えないと書いた監査のスライスに言語の挙動の変更を混ぜる。B なら fix が「session を畳むときに resume の状態を捨てる」1 つ、監査のスライスが「監査の積み込み」1 つのままで、どちらも小さく検証できる（原則 8・9、手順書 §14.1）。採らなかったもの: A（上のとおり）、C・D（後に入れる・別の issue に分ける）は、分かっている迂回と前の execution の値の漏れを残したまま進め、C は監査の triple が漏れた値に当たって Started の無い Finished を積む（原則 2・7、TM-020）。
  - **Q10=A**（`finalize_session` の中で捨てる）。理由: §10 規則7 と TM-020 の対策は「terminal 後に破棄」「terminal 時破棄」で、`finalize_session` はその時点そのものである。呼び出し元は `run_slice` の 3 つの道と `abort_session` の 4 か所だけなので、監査付きの driver・handle の経路・CLI のどの入口でも 1 か所で覆え、入口を数え上げずに済む（原則 8）。`audit-host-function-scope` の Q7=A の「session を畳む所で閉じる」と同じ点になり、後からそのスライスが閉じる処理を同じ所の「捨てる前」に置ける。採らなかったもの: B（次の execution の据え直しで捨てる）は terminal から次の execution の開始まで値が context に残り（規則7 より遅い）、開始の入口ごとに置く必要がある。C（`take()` で `call_id` を照らす）は、`call_id` が execution ごとに 0 から振られる経路（`audit-host-function-scope` の Q6=A）では 1 回目と 2 回目の `call_id` が一致しうるので、単独では漏れを止められない（原則 2・TM-020 に反しうる）。D（A と B・C の組み合わせ）は A だけで Terminal の全道を覆えるのに同じ不変条件を 2 か所に持つ（原則 8）。
  - **Q11=A**（見つかった迂回の修正を、再現できる受入基準で固定する。置き場所は本スライスの受入基準）。理由: 原則 9、優先順位の表「再現可能な検証 > 根拠のない主張」。候補の (i)（grant ありで `start` が改めて呼ばれ 2 回目の結果を受け取る）を RHL-AT-01・03 に、(ii)（grant なしで catch 可能な capability error、`start` は 1 回のまま、`mark` は呼ばれない）を RHL-AT-02・03 に置いた。候補の (ii) の「Deny の triple」は監査の triple が入るまで出ないので、判断の「設計で守ること」のとおり capability error・`start` の回数・`mark` の呼び出しで書いた。監査付きの driver と scheduler の handle の経路の両方で確かめる（このうち scheduler の handle の経路で 2 回目の execution を流す部分は、下の Q1=A〔PR #768〕で置き換えた）。`audit-host-function-scope` の AHF-AT-04 には足さない。採らなかったもの: B（独立の受入基準として 6 項目にする）は §14.1 を超える。C（受入基準に足さない）は迂回が直ったことをレビュー・審査が拠る検証なしで done にする（原則 9）。
- **決定記録**（判断役が選択（PR #768）。レビューの「選択肢あり 1」 https://github.com/kamonabe1927/Tsumugi/pull/768#issuecomment-7740436580 、判断 https://github.com/kamonabe1927/Tsumugi/pull/768#issuecomment-7740504247 ）:
  - **Q1=A**（RHL-AT-03 を外さずに替える。受入基準は 5 のまま）。RHL-AT-03 は、scheduler の handle の経路で注入の後・消費の前に Terminal（`Cancelled`）になったあと、評価器の `resumed_host_call`・`pending_host_call` が `None`、`yield_for_host_call`・`yield_for_audit_queue` が `false` であることの確かめにした。設計時点の事実に scheduler の handle の cancel token が context の寿命で、この経路の次の execution は漏れた値に届く前に最初の checkpoint で止まることを書き、「観測される変化」と逸脱一覧の §10 の行を facade（監査付きの driver）の経路に絞った。設計で守ること（判断のとおり）: 替えた RHL-AT-03 は、scheduler の `Engine` の handle を実際に poll して Terminal に届かせた後の評価器の状態を見る形を先に検討した。評価器の field を見る口が無い（`ExecutionContext` の `evaluator` も `Evaluator` の 4 つも private で、読む関数が無い。上の「設計時点の事実」）のでその形はとれず、RHL-AT-04 と同じ `src/eval.rs` の unit test の側で handle の経路と同じ道（`resume_host_call` の後の `run_slice` の先頭の checkpoint の `Err`）を通す。そのためだけに公開の口を足さない。PR #764 の判断の「設計で守ること」にあった「監査付きの driver と scheduler の handle の経路の両方で流す」は、handle の経路の 2 回目の execution が通ることを main で確かめずに書いたもので（issue #673 と同じ形）、この判断で上の形に置き換えた。Q11=A（迂回の修正を再現できる受入基準で固定する）は RHL-AT-01・02 で保たれ、変えない。scheduler の経路で「2 回目の execution に前の値が渡らない」を端から端まで確かめられるのは `fix-handle-execution-cancel-token`（`todo`、HCT-AT-01..04）が入った後なので、その旨を範囲外に書いた（そのスライスの受入基準・`depends_on`・`order` は本 PR で変えない）。理由: (1) 元の RHL-AT-03 は main で満たせない（`src/engine.rs:688-690`・`:417-421`、`src/engine.rs` に据え直しの呼び出しが無い。[実行予算・協調実行仕様](execution-control.md) の逸脱一覧の issue #363 の行）。満たせない受入基準を `ready` で実装役に渡さない（[ドキュメント運用ガイド](documentation-guide.md)「ready の条件」）。(2) 修正の位置は `finalize_session` の 1 か所で経路によらず（Q10=A）、capability 判定の迂回が直ったことは facade の RHL-AT-01・02 が再現できる形で固定する（[マニフェスト](manifesto.md) 原則 2・原則 9、優先順位の表「再現可能な検証 > 根拠のない主張」）。scheduler の経路は今の main で観測できる範囲を確かめ、観測できないことを観測できると書かない（原則 9）。外す形にしないのは、handle の経路の Terminal を確かめる受入基準が無くなるからである。(3) spec と受入基準の文言だけの直しで、production・公開 API・スライスの目標（Terminal で 4 つを捨てる）は変えない（原則 8）。採らなかったもの: B（時刻を戻せるテスト用の clock で deadline の経路の 2 回目を通す）は単調な clock の契約に反する入力を前提にした検証で、cancel の経路を覆えない（原則 9）。C（scheduler の handle ごとに cancel token を張り直す）は公開の挙動の変更で、`todo` の `fix-handle-execution-cancel-token`（設計 PR #423）と重なり、「評価器の session の畳み方」1 つのこの fix に 2 つ目の仕組みを混ぜて迂回の修正を遅らせる（原則 8、[開発ループ手順書](loop-runbook.md) §14.1、Q9=B の理由）。

### phase1-emb-gate-rollback-scheduler 実装スライス（scheduler の `Engine` の `create_execution`＋`poll` の経路で、EMB-AT-07・EMB-AT-08 の要素の表のすべてを、本スライスのテストか `open` に残るスライスと数える条件に割り当てる）

`phase1-emb-gate-rollback` の前提の見直し（判断役が選択（issue #745）、Q1=A）で分けた後続の (i)。目標は §15 の EMB-AT-07・EMB-AT-08 と、§10 の規則 3〜5 である（原文と要素の分け方は `phase1-emb-gate-rollback` の小節の「確かめる terminal と要素」と同じ）。
目覚め（[開発ループの守り](loop-guard.md) §4.5、main 852ab6f）: 設計 PR #749・#751・#756 は審査の疑い（issue #750・#752・#757）で閉じ、3 件目の #757 で `blocked`（`sleep_round` 1、`blocked_at` 2026-12-14T03:38:48Z）になった。3 件の疑いはどれも「scheduler の経路の EMB-AT-07・08 の要素の一部（#750 は実行中の `Cancelled` の module marker、#752 は fuel・clock を戻さないままの再利用、#757 は完了済み外部 I/O）が、テストにも条件付きの `open` にも結ばれないまま、本スライスが `open` から外れる」形で、毎回違う要素で出た。要素を 1 つずつ足す穴埋めを続けると、まだ挙げていない要素（例: EMB-AT-08 の tree/VM 一致は、PR #756 の小節では「scheduler に VM が無い」と書くだけで、どのスライスにも結ばれていなかった）で同じ疑いが繰り返す。前提を見直し、EMB-AT-07・08 の原文と §10 規則 3〜6 の要素を表にし（下の「要素の表」）、scheduler の経路の各要素を「本スライスのテスト」か「`open` に残るスライスと数える条件」のどちらかに必ず割り当てる形にした。表の形（要素の割り当てと、仕組みの無い要素を受ける `placeholder-e10-scheduler-facade-unify` を足すこと）は判断の候補の Q1 で、判断役が A を選んだ（判断役が選択（PR #793）、Q1=A。下の決定記録）。
出発点は閉じた設計 PR #744 の小節（50e71ff）の実装範囲 3・5 で、そこに反映した判断（PR #726 の Q2=B・Gemini G1 からの Q1=A・レビュー 02a02bc の指摘 1 からの Q1=A、issue #729 の Q1=A と設計で守ること (1)〜(8)、PR #742 の Q1=A、issue #743 の Q1=A・Q2=A と設計で守ること (1)〜(6)）をそのまま移した。ただし PR #742 の Q1=A（実行中の `Cancelled` のあとの module marker を確かめず `fix-handle-execution-cancel-token` に置く）は、閉じた設計 PR #749 の審査の疑い（issue #750）の判断 Q1=A で置き換えた（下の判断の 4 つ目の項目）。
issue #745 の判断の設計で守ること (1) のとおり、本小節は「どの API の・どの terminal を・どのテストで確かめるか」を肯定の形で書き、本スライスが確かめない経路は後続のスライスの ID だけを書く。terminal の並びは enum の variant の列挙だけで決めず、`src/engine.rs` の中で terminal を作る地点を読んで突き合わせた（「設計時点の事実」の最後の項目）。
本小節の判断（判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/749 の本文、判断 https://github.com/kamonabe1927/Tsumugi/pull/749#issuecomment-7665233633 。PR #751 の判断は判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/751#issuecomment-7671351916 、判断 https://github.com/kamonabe1927/Tsumugi/pull/751#issuecomment-7671371888 ）:

- 判断役が選択（PR #749）、Q1=A: 50e71ff の範囲の外にある scheduler の terminal の地点（`poll` の AdmissionQueued の cancel/deadline〔`src/engine.rs:717`〕、HostCallPending の cancel/deadline〔743-751 行〕、host call の結果の注入の失敗の `RuntimeError`〔772-775 行〕、`execute_repl_submission` の Link 失敗の `RuntimeError` への写像〔1034 行〕、同期 wrapper の `Result` への写像〔`drive_to_outcome`、262-295 行〕。main 852ab6f）は `phase1-emb-gate-rollback-mapped-terminals` の範囲とし、本小節には後続のスライスの ID だけを書く。そのスライスのエントリの直前のコメント（`docs/slices.toml`）に足し、2 種類の探し方の対象に含めた（文言はそのコメントが正本）。理由: そのスライスは EMB-AT-07・08 の 2 行の `open` にあり（`docs/phase-gates.toml`）、全数を 2 種類の探し方で突き合わせる条件が付いているので、行が数えられる前にこれらの地点が必ず読み直され、確かめていない地点がどのスライスにも属さない状態にならない（[マニフェスト](manifesto.md) 原則 9、優先順位の表「再現可能な検証 > 根拠のない主張」）。本スライスは触る仕組み 1 つ・production 0 行のままで（原則 8）、issue #745 の判断の設計で守ること (1)・(3) と一貫する。採らなかったもの: B（本スライスの範囲に足して各地点のテストを置く）は、admission の queue・cooperative host function の ticket・REPL の入力という別の仕組みが加わり手順書 §14.1 の「触る仕組み 1 つ」を超えうるうえ、issue #745 で名指しした原因（1 本のスライスの設計で全数を決める）を `lineage` を持つ本スライスでもう一度取ることになる。C（どのスライスの範囲にも書かない）は原則 9・優先順位の表に反しうる。
- 判断役が選択（PR #749）、Q2=A: scheduler の EMB-AT-07 の (c)（scheduler の `ExecutionOutcome` に `InternalFailure` の variant が無く、`ExecutionContext` が poison の状態を持たない）は `phase1-emb-gate-rollback-mapped-terminals` の範囲とする。そのスライスの設計の時点で直すスライスが `slices.toml` に無ければ、設計役は自分でスライスを切らず、行を数えない形のまま判断の候補を出す（PR #746 の判断の設計で守ること (3) と同じ扱い。そのスライスのエントリの直前のコメントに書いた）。事実は [実行制御](execution-control.md) の逸脱一覧の行と、実装 PR が書く EMB-AT-07 の `note` に残す。理由: 2 行の `open` にすでにあるスライスに結ぶので、そのスライスが done になるまで行は数えられず、スライスも production も増やさない（原則 8・原則 9）。採らなかったもの: B（scheduler に `InternalFailure` と poison を入れる `todo` のスライスを今切って `open` に置く）は、公開の enum を変える fix を E10 との順序を決めないまま切ることになり、execution-control の冒頭の判断と食い違う。行は A でも数えられないので、いま切る必要が無い。C（`note` と逸脱一覧に書くだけで `open` に結ばない）は原則 9・優先順位の表に反しうる。
- 判断の設計で守ること（判断役が選択（PR #749））: (1) `phase1-emb-gate-rollback-mapped-terminals` のコメントに書く scheduler の地点の並びは「例で全数ではない」と読める形のままにする（全数はそのスライスの設計役が 2 種類の探し方で数え直す）。(2) 実装 PR が書く EMB-AT-07 の `note` は「(c) を確かめたテストは facade の `TreeWalk` の engine のもので、scheduler の裏付けとして読まない」の一文を落とさない（実装範囲 3）。(3) 実装 PR は 2 行の `open` から本スライスの ID だけを外し、ほかの 3 本は残す（実装範囲 3）。
- 判断役が選択（issue #750）、Q1=A（判断の候補 https://github.com/kamonabe1927/Tsumugi/issues/750#issuecomment-7665335329 、判断 https://github.com/kamonabe1927/Tsumugi/issues/750#issuecomment-7665347640 。閉じた設計 PR #749〔1904f52〕の審査の疑い https://github.com/kamonabe1927/Tsumugi/pull/749#issuecomment-7665306077 の反映）: scheduler の実行中の `Cancelled` のあとの module marker の rollback と frame clean を、本スライスのテストで確かめる。terminal のあと、テストの中で `context.evaluator.reset_budget(<context の config>, <clock>, CancellationToken::new())`（`src/eval.rs:839-862`、`pub`）で context の cancel token を新しいものに置き換え、そのあとで次の execution を回す。module marker は 2 つ目の module をもう一度 import して top-level が走ることで、frame clean は `secret_local` の参照が `Name` の `RuntimeError` になることで観測する（実装範囲 2・4）。`reset_budget` は `BudgetLedger::reset_config_with_token`（`src/budget.rs:1309-1315`。`*self = Self::new(config, cancellation)`）を呼ぶので、token だけでなく fuel・heap の台帳と counters も作り直す（あわせて clock を据え直し、監査用の退避と host-call・yield の監査の counter・buffer も戻す。`src/eval.rs:845-861`）。この置き換えはテストの都合で、小節・`note` にそう書く。同じ token のままの再利用（EMB-AT-07 の (a) の `Cancelled`）は `fix-handle-execution-cancel-token` の範囲に残し、2 行の `note` に 50e71ff の小節（1574 行）と同じ「そのスライスの `done` のあと、`Cancelled` のあとの再利用を確かめるテスト（HCT-AT-02 のテスト、または本スライスのテストに足す case）を `tests` に足してから数える」条件を戻す（実装範囲 5）。設計役は bdd2063 で一時的な単体テスト（commit していない）を回し、置き換えのあと次の execution が `Completed` に達し、再 import で top-level が走り、`secret_local` の参照が `Name` の `RuntimeError` になることを確かめた（「設計時点の事実」）。このため候補の A の形で書き、B の形（テストを足してから数える条件だけを書く）には切り替えていない。理由: 審査の疑いは、実行中の `Cancelled` の module marker（と frame clean）を確かめるテストも、テストを足してから数える条件も無いまま EMB-AT-08 の行が数えられうる経路を PR #749 が作ることだった。A はその要素を本スライスのテストで確かめるので、裏付けの無い経路そのものが消える（[マニフェスト](manifesto.md) 原則 9、優先順位の表「再現可能な検証 > 根拠のない主張」）。production は 0 行のままで、ほかのスライスの受入基準も変えない（原則 8）。採らなかったもの: B（本スライスでは確かめず、条件だけを `note` に戻す）は裏付けのテストが無いまま後のスライスの `note` を読む側に任せる。C（`fix-handle-execution-cancel-token` に HCT-AT-05 を足す）は設計済み（design_pr 423）の別スライスの受入基準と範囲を広げ、裏付けも後のスライスの実装まで先送りになる。X（1904f52 のまま進める）・Y（module marker を要素から外す、または「確かめなくてよい」と書く）は原則 9 に反しうる。
- 判断の設計で守ること（判断役が選択（issue #750））: (1) 事実の節には `reset_config_with_token` を `src/budget.rs:1306-1312`（main bdd2063 の行。852ab6f では 1309-1315）として書き、token だけでなく fuel・heap の台帳と counters も作り直されることを小節と `note` に「テストの都合」として書く（下の実装範囲 2・4・5 と「設計時点の事実」）。(2) 置き換えのあと次の execution が `Completed` に達し再 import で top-level が走ることは、設計の時点で一時的な単体テストで確かめてから書いた（A の形になった）。(3) token を置き換えたテストを、同じ token のままの再利用（EMB-AT-07 の (a) の `Cancelled`）の裏付けとして小節・`note`・PR 本文に書かない。(4) 実行中の `Cancelled` の module marker・frame clean・再利用のどれについても、確かめたテストか、テストを `tests` に足してから数える条件のどちらかを小節・`note` に書き、「範囲である」とだけ書いて終える形にしない（module marker と frame clean は本スライスのテスト、同じ token のままの再利用は実装範囲 5 の条件）。
- 判断役が選択（PR #751）、Q1=A（Gemini のレビューの G1 https://github.com/kamonabe1927/Tsumugi/pull/751#issuecomment-7668297035 から）: scheduler の `drive_one_slice` の Link フェーズの 2 地点（`link_graph` の失敗の写し〔`link_failure_outcome` の `LinkError::Cancelled`／`DeadlineExceeded`、`src/engine.rs:1147-1148`〕と、`begin_execution_from_graph` の Link フェーズの課金の `Err` の腕〔1024-1041 行、`error.kind()` の写しは 1028-1031 行〕）で観測される開始前の `Cancelled`・`DeadlineExceeded` は `phase1-emb-gate-rollback-mapped-terminals` の範囲とする。この 2 地点で本スライスが確かめるのは `LinkError` だけである。本小節の「確かめる経路」「確かめる terminal と観測」の最後の項目、実装範囲 5 の `note` にそう書き、そのスライスのエントリの直前のコメント（`docs/slices.toml`）の (1) の並びに 2 地点と 2 種を名指しで足した（並びは例で全数ではない。文言はそのコメントが正本）。理由: そのスライスは EMB-AT-07・08 の 2 行の `open` にあり（`docs/phase-gates.toml:133`・`141`、main bdd2063）、到達する terminal の全数を「enum の variant」と「outcome への写像関数・error kind の写像の読み」の 2 種類で突き合わせる条件が付いている。開始前の 2 種はどちらも写像を通って terminal になるので、そのスライスの題と探し方にそのまま入り、行が数えられる前に必ず読み直される。確かめていない terminal がどのスライスにも属さない状態にならない（[マニフェスト](manifesto.md) 原則 9、優先順位の表「再現可能な検証 > 根拠のない主張」）。PR #749 の審査の疑い（issue #750）の形（受入基準が確かめない別スライスへ、テストを足す条件なしに結ぶ）とは違い、結ぶ先は gate の行にテストを置くためのスライスで、コメントに名指しで足す。本スライスの範囲・受入基準 ERS-AT-01..05・production 0 行・見積もりは変えない（原則 8）。issue #745 の判断の設計で守ること (1)・(3)、PR #749 の Q1=A（同じ `poll` の AdmissionQueued の開始前の cancel/deadline をすでに同じスライスに結んでいる）と一貫する。採らなかったもの: B（本スライスの単体テストに 2 地点 × 2 種の case を足す）はマニフェストには反しないが、`link_graph` の経路で deadline が観測されるかを確かめておらず（`LinkRequest::new` に渡るのは capabilities と `budget_config` と cancel token。`src/engine.rs:1119-1125`）、確かめていない挙動を前提に case を足すことになる。`lineage` を持つ本スライスで「1 本の設計で全数に寄せる」方向（issue #745 で名指しした原因）へ戻り、見積もりも広がる（原則 8）。C（どのスライスにも結ばない）は原則 9・優先順位の表に反しうる。
- 判断の設計で守ること（判断役が選択（PR #751））: (1) `phase1-emb-gate-rollback-mapped-terminals` のコメントの (1) には 2 地点（`link_graph` の失敗の写し・Link フェーズの課金の `Err` の腕）と 2 種（`Cancelled`・`DeadlineExceeded`）を名指しで足し、並びは「例で全数ではない」のままにする。(2) 小節・`note` に、開始前の 2 種について「到達できない」「確かめなくてよい」や、確かめていない挙動（rollback される、deadline が `link_graph` で観測される・されない）を事実として書かない。書くのは「本スライスが 2 地点で確かめるのは `LinkError` だけ」と後続の ID だけにする。(3) 本スライスの `LinkError` の case と、token を置き換えた実行中の `Cancelled` の case を、開始前の `Cancelled`・`DeadlineExceeded` の裏付けとして小節・`note`・PR 本文に書かない。(4) 実装 PR は 2 行の `open` から本スライスの ID だけを外し、`phase1-emb-gate-rollback-mapped-terminals` と `fix-handle-execution-cancel-token` は残す（PR #749 の設計で守ること (3) のまま）。
- 判断役が選択（issue #752）、Q1=A（判断の候補 https://github.com/kamonabe1927/Tsumugi/issues/752#issuecomment-7671490744 、判断 https://github.com/kamonabe1927/Tsumugi/issues/752#issuecomment-7671509139 。閉じた設計 PR #751〔75bb41e〕の審査の疑い https://github.com/kamonabe1927/Tsumugi/pull/751#issuecomment-7671447031 の反映）: scheduler の `BudgetExceeded`・`DeadlineExceeded` と Link フェーズの課金の失敗の `LinkError` のあと、fuel・clock を戻さないままの同じ context の再利用を、実行中の `Cancelled` と同じ 3 点に揃える。(1) この 3 つを EMB-AT-07 の (a) の要素に数えず、fuel・clock を戻したあとの次の execution の `Completed` は (b) frame clean と EMB-AT-08 の module marker を観測する手段とだけ書く。(2) 戻さない再利用を、それを直すスライスに結んで EMB-AT-07 の行の `open` に置く。fuel は D-136 の `fix-execution-budget-usage-fresh`、deadline は受け皿が無いので [実行制御](execution-control.md) の逸脱一覧に scheduler が deadline を execution ごとに据え直さない行を足し、それを直す `fix-scheduler-deadline-per-execution` を `todo`（`lineage = "phase1-emb-gate-rollback-scheduler"`）で足す。2 本とも `note` に「`done` になっても、戻さない再利用を確かめるテストが `tests` に無いまま数えない。`done` のあと、そのテストを `tests` に足してから数える」と書く。(3) 戻さないまま次の execution を回したときの outcome を設計の時点で実行して確かめ、「設計時点の事実」に書く。理由: 審査の疑い（原則 9・優先順位の表「再現可能な検証 > 根拠のない主張」）は、戻したあとの観測が (a) に数えられ、本スライスを `open` から外したあと戻さない再利用のテストが無いまま行が「満たした」になりうる経路にあった。A はこの経路を 3 点で消す。「満たした」は `tests` が空でなく `open` が空のときなので、`note` の文言だけでなく機械の数え方でも行は数えられない（[マニフェスト](manifesto.md) 原則 9）。deadline の差を逸脱一覧に名指しで書き、`lineage` 付きの `todo` の fix スライスを足す形は、loop-guard §4.3 の取り残しの扱いと同じである。実行中の `Cancelled` に付けた既存の 3 点（issue #750 の Q1=A）と同じ形で、production は 0 行のまま（原則 8）。採らなかったもの: B（deadline を `fix-execution-budget-usage-fresh` のコメントに足す）は、D-136 とそのスライスの題が §13 の使用量の数え方で、deadline は絶対時刻を誰がいつ渡すか（§3・§9.1 の request の持ち方）という別の仕組みなので、未設計の別スライスの境界を広げて [開発ループ手順書](loop-runbook.md) §14.1 の「触る仕組み 1 つ」を超えうるうえ、deadline の差が逸脱一覧に名指しされないまま残る。C（`phase1-emb-gate-rollback-mapped-terminals` のコメントに足すだけ）は、そのスライスが写像を通る terminal のテストのスライスで据え直しの差を直せず、`open` が空になれば止めるのが `note` の文言だけになる。X（75bb41e のまま）・Y（公開の `ExecutionContext::reset_step_budget` を使うテストで (a) を数える）・Z（scheduler の `BudgetExceeded`・`DeadlineExceeded` を (a) の対象から外す）は原則 9 に反しうる（Z はスライスの目標も狭める）。
- 判断の設計で守ること（判断役が選択（issue #752））: (1) fuel・clock・token を戻したテストを、戻さないままの同じ context の再利用（EMB-AT-07 の (a)）の裏付けとして、小節・`note`・PR 本文・テストのコメントに書かない。(2) 「戻さないと `Completed` に達しない」は、設計の時点で実行して確かめてから事実として書く（「設計時点の事実」の最後から 2 つ目の項目。main da3b2bf と 852ab6f で確かめた）。(3) テストの都合で台帳・clock・token を戻し、その観測を要素に数える箇所が小節に残っていないかを小節全体で探し直し、探し方を「範囲外」の探し方の限界に書く。(4) 足す fix スライスのエントリと逸脱一覧の行には「scheduler が deadline を execution ごとに据え直さない」ことと、(2) で実行して確かめた outcome だけを書き、直し方（公開 API の形）は書かない。(5) (2) で確かめた outcome が審査の読み（`Completed` に達しない）と違えば、推測で埋めずに判断の候補を出し直す（違わなかった）。
- 判断役が選択（PR #793）、Q1=A（目覚めの前提の見直し。判断の候補は PR #793 の本文、判断 https://github.com/kamonabe1927/Tsumugi/pull/793#issuecomment-7833726098 ）: 上の「目覚め」の段落のとおり、EMB-AT-07・08 の要素を表にし、scheduler の経路の各要素を本スライスのテストか `open` に残るスライスと数える条件に割り当てる。scheduler の経路に仕組みが無く今は確かめられない要素（EMB-AT-08 の (e) のうち最終 `Terminal` の `context_committed`・`host_effects_may_remain`、(f) の tree と VM の一致）は、E10（facade と scheduler の `Engine` の統合）の placeholder `placeholder-e10-scheduler-facade-unify`（`todo`、`lineage = "phase1-emb-gate-rollback-scheduler"`）を足して 2 行の `open` に置き、`note` に「`done` のあと、表のその要素を scheduler の経路で確かめるテストを `tests` に足してから数える」と書く。EMB-AT-08 の (e) のうち完了済みの外部 I/O の audit の記録は、scheduler の監査 sink を配線する既存の `audit-handle-path-sink` を EMB-AT-08 の行の `open` に足し、同じ形の条件を書く。完了済みの外部 I/O が rollback のあとも残ることは本スライスのテストで確かめる（実装範囲 3）。issue #757 の判断の候補（https://github.com/kamonabe1927/Tsumugi/issues/757#issuecomment-7686754622 。目覚めの資料で、判断役にはかけていない）の Q1 の A（(e) を足し `audit-handle-path-sink` を `open` に足す）と Q2 の A（#752 Q1=A の決定記録を小節に書く。上の 2 項目）を含む。理由: 3 件の疑い（#750・#752・#757）の原文に共通する原因は「scheduler の経路の EMB-AT-07・08 の要素の一部が、テストにも条件付きの `open` にも結ばれないまま本スライスが `open` から外れる」ことである。A は §15 EMB-AT-07・08 と §10 規則 3〜6 の要素を表にし、各要素を本スライスのテストか `open` に残るスライスと数える条件のどちらかに必ず割り当てるので、要素を 1 つずつ足す穴埋めでなく、原因そのもの（割り当ての無い要素が残る形）を消す。何を確かめ何がまだかが要素ごとに小節に残り、行は裏付けのテストが `tests` に入るまで数えられない（[マニフェスト](manifesto.md) 原則 9、優先順位の表「再現可能な検証 > 根拠のない性能・安全性の主張」）。issue #750・#752 の Q1=A で選んだ要素ごとの条件（`fix-handle-execution-cancel-token`・`fix-execution-budget-usage-fresh`・`fix-scheduler-deadline-per-execution`）とも同じ形で一貫する。判断役は今の実装についての主張を main 852ab6f で確かめた（scheduler の `PollResult::Terminal` の field は `outcome` と `usage` だけで、`src/engine.rs` に `context_committed`・`host_effects_may_remain` は無い。scheduler の `Engine` は監査 sink を持たない。E10 は §14 の表にあり、これまで `slices.toml` に E10 のスライスは無かった）。`lineage` について: A は本スライスを分けない。`placeholder-e10-scheduler-facade-unify` が受けるのは、production を変えない本スライスでは確かめようがない、main に前からある差（最終 `Terminal` の 2 つの field と、scheduler に VM の backend が無いこと）で、loop-guard §4.3 の引き継ぎ（取り残しを逸脱一覧に書き、`lineage` 付きの後続を `todo` で足す）と同じ形と読んだ。言語の挙動・公開 API・スライスの目標は変えない（大きな変更が要る疑いに当たらない）。採らなかったもの: B は錨が 1 本で行が数えられない点は同じだが、どの要素を確かめたか・まだかが小節に残らず、placeholder が `done` になったときに何のテストが要るかが要素ごとに決まらない（同じ形の穴が E10 の時点へ移るだけで、#750・#752 で選んだ要素ごとの条件とも重なって読めなくなる）。C は仕組みの無い要素が `open` に結ばれず、本スライスと残りの `open` が `done` になればテストの無いまま行が数えられうる（3 件の疑いと同じ形で、原則 9 に反しうる）。D は §15 の主張を裏付けなしに狭め、PR #726 の Q2=B を覆す（原則 9 に反しうる）。
- 判断の設計で守ること（判断役が選択（PR #793））: (1) §10 規則 6 は外部効果に stdout・filesystem のほか network・database・process・host function 等を挙げる。要素の表に、scheduler の経路の stdout・filesystem 以外の種類の行を足し、`phase1-emb-gate-rollback-mapped-terminals`（2 行の `open`）と数える条件に割り当てた。2 行の `note` の「登録 host function の外部効果は `phase1-emb-gate-rollback-mapped-terminals` の範囲」（判断役が選択（PR #746）、Q1=A）と同じ割り当てで、そのスライスのエントリの直前のコメントと EMB-AT-08 の行の `note` に、scheduler の経路のそれらの種類を含むことを足した。(2) 「表から漏れた要素があっても placeholder が `open` に残るあいだは数えられない」は、placeholder（分割したらその後続）が `done` になるまでの守りである。E10 の設計（分割を含む）で要素の表を 2 種類の探し方で数え直し、漏れた要素を行の `tests` か `open` に割り当ててから placeholder を `open` から外すことを、`placeholder-e10-scheduler-facade-unify` のエントリの直前のコメントと 2 行の `note` に書いた（下の「探し方の限界」と要素の表の見出しにも書いた）。(3) 実装 PR が `open` から外すのは本スライスだけで、要素の表の「数える条件」のある行のスライスは外さない（実装範囲 5 に書いた）。
- 判断役が選択（PR #793）、Q1=A（レビュー ed32b4f https://github.com/kamonabe1927/Tsumugi/pull/793#issuecomment-7833841522 の「選択肢あり」の指摘 4 の A・B・C。上の目覚めの Q1 とは別の問い。判断 https://github.com/kamonabe1927/Tsumugi/pull/793#issuecomment-7833896295 ）: 要素の表の EMB-AT-07 (b) frame clean の行の `LinkError` を「`LinkError`（`link_graph` の失敗）」に限定し、Link フェーズの課金の失敗の `LinkError` の (b) の行を足して、本スライスの単体テスト（実装範囲 4 の `emb_at_08_scheduler_link_charge_failure_*`）に割り当てる。2 回目の script に関数の local（`secret_local`）を置き、terminal のあと `binding` で無いことを読む観測を足し、ERS-AT-04 の表にも足す。理由: 小節の「確かめる terminal と観測」は `LinkError` を 2 地点で書き、表の (a) は 2 地点を別の行に分けているが、(b) の行は限定が無く、実装範囲 1・ERS-AT-01 の `LinkError` の case は `link_graph` の失敗だけで、実装範囲 2 にも課金の失敗は無かった。課金の失敗の (b) はテストにも条件付きの `open` にも結ばれておらず、上の目覚めの Q1=A で消すと決めた原因（割り当ての無い要素が残る形）そのものである。A は表の原則のとおり、いま確かめられる要素を本スライスのテストで裏付ける（[マニフェスト](manifesto.md) 原則 9、優先順位の表「再現可能な検証 > 根拠のない性能・安全性の主張」）。production は 0 行のまま、足すのは既存の case への観測 1 つで、ほかのスライスの範囲・受入基準を変えない（原則 8）。issue #750 の Q1=A（確かめられる要素は後のスライスの条件に回さず本スライスのテストで確かめる）と一貫する。本スライスを分けない。判断役は main 852ab6f で、`drive_one_slice` の初回 poll が `link_graph` のあと `begin_execution_from_graph` を呼び、課金（`charge_link_graph`）が `Err` なら `rollback_submission` と `forget_graph_modules` をして root frame を積む前に `Err((RunPhase::Link, e))` を返すこと（`src/eval.rs:1581-1587`）、`src/engine.rs` がそれを `ExecutionOutcome::LinkError` に写して terminal にすること（1024-1041 行）、`binding` が `context.evaluator.env.get`（`src/engine.rs:1331-1333`）であることを読んで確かめた。観測そのもの（課金の失敗のあと `secret_local` が `binding` で無いこと）は、設計役も判断役も実行しては確かめていない。採らなかったもの: B（課金の失敗の (b) を `fix-execution-budget-usage-fresh` の数える条件に含める）は、production を変えずにいま確かめられる要素を `todo` のスライスの `done` のあとまで先送りにし、そのスライスの条件（fuel を戻さないままの再利用）に別の要素（frame clean）を混ぜる（issue #750 で B を採らなかった理由と同じ）。C（課金の失敗では文が 1 つも走らないので (b) を要素に数えない）は、`link_graph` の失敗の `LinkError`（同じく文が 1 つも走らない）の (b) を要素に数えていることと扱いが分かれ、§15 EMB-AT-07 の「InternalFailure以外のterminal後はframe clean」の主張を裏付けなしに狭める（原則 9 に反しうる）。
- 判断の設計で守ること（判断役が選択（PR #793）、レビュー ed32b4f の指摘 4 の Q1=A）: (1) 足す観測は、この execution の script の関数の local が terminal のあとに現れないことの観測で、実行中の frame の巻き戻しの裏付けとして小節・`note`・PR 本文・テストのコメントに書かない（`link_graph` の失敗の case と同じ読み方。issue #743 の設計で守ること (4)）。`binding` の直接読みは fuel を戻す前に行い、fuel を戻したあとの次の execution を (b) や EMB-AT-07 の (a) の裏付けに数えない（issue #752 の Q1=A）。(2) 足す行は EMB-AT-07 の要素なので、実装範囲 5 で EMB-AT-07 の行の `tests` にもそのテストを足す（実装範囲 5 に書いた）。ERS-AT-04 の表と想定の変更規模も合わせた。(3) 観測は実行して確かめていないので、作れない・観測できないときは実装役が止まって返す（実装範囲 4 の最後の項目のまま。足した項目にも書いた）。(4) Link フェーズの 2 地点の開始前の `Cancelled`・`DeadlineExceeded` は `phase1-emb-gate-rollback-mapped-terminals` の範囲のままで、足す case をその裏付けに書かない（PR #751 の設計で守ること (3)。実装範囲 4 の足した項目に書いた）。
- 審査 a5a9d76 の引き継ぎの判断（判断役が選択（PR #793）、https://github.com/kamonabe1927/Tsumugi/pull/793#issuecomment-7834295851 。判断の候補は https://github.com/kamonabe1927/Tsumugi/pull/793#issuecomment-7834249208 。目覚めの Q1・レビュー ed32b4f の指摘 4 の Q1 とは別の問い）: Q1=A — 後続のスライス `phase1-emb-gate-rollback-scheduler-trace` を `docs/phase-gates.toml` の EMB-AT-07 の行の `open` に置き、`note` に数える条件（`done` になっても、scheduler の経路の `BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled` のあとの `trace` を確かめるテストが行の `tests` に無いまま「満たした」に数えない。`done` のあとテストを `tests` に足してから数える）を足し、要素の表のその行の数える条件をその文に直した。理由: 確かめていない要素を名指しの `open` と数える条件に結び、本スライスとほかの `open` のスライスが外れたあとに `trace` を確かめないまま行が数えられる経路を残さない（マニフェスト原則 9、優先順位の表「再現可能な検証 > 根拠のない性能・安全性の主張」）。目覚めの Q1=A で消すと決めた原因（割り当ての無い要素が残る形）と要素の表の原則とも一貫し、差分は `open` に 1 本・`note` の追記・表の 1 行だけで、production・本スライスの実装範囲と受入基準・ほかのスライスの範囲を変えない（原則 8）。Q2=A — 後続のスライスの `order` は 67 のまま（先にある同じ lineage の引き継ぎ `fix-scheduler-deadline-per-execution`〔65〕の次、`phase1-emb-gate-rollback-mapped-terminals`〔68〕の前）。理由: 先に見つかった引き継ぎ（scheduler が deadline を execution ごとに据え直さない実装の逸脱の直し。原則 3）をテストだけの後続より後ろへ回さず、付け直しのやり直しが要らない（原則 8）。
- 同じ判断の設計で守ること: (1) 足した条件は `trace` の要素のもので、本スライスの単体テスト（実装範囲 2）の `secret_local` の観測を `trace` の裏付けとして小節・`note`・PR 本文に書かない。(2) この判断は `trace` の条件を置くことだけを選んだもので、3 つの terminal の handler の要素（前の `try` の handler が次の未捕捉 error を捕まえない）が確かめ済みだとは選んでいない。要素の表・`note` に handler を確かめ済みと読める文を書かない（表のその行に、handler はこのテストの観測に無いことを書いた）。この (2) のうち 3 つの terminal の handler の部分は、下のレビュー 8ef843d の指摘 1 の Q1=B で置き換えた（handler を本スライスのテストの観測として実装範囲 2 と ERS-AT-02 に明記し、表をその割り当てに直した）。`trace` の部分と (1) は変えていない。(3) PR 本文の `order` の付け直しの本数と新旧の対応（手順書 §8）は機械で数え直して合わせる。
- 判断役が選択（PR #793）、レビュー 8ef843d の指摘 1 の Q1=B（レビュー 8ef843d https://github.com/kamonabe1927/Tsumugi/pull/793#issuecomment-7834396297 の「選択肢あり」の指摘 1〔要素の表の割り当ての漏れ〕の A・B・C。目覚めの Q1・レビュー ed32b4f の指摘 4 の Q1・審査 a5a9d76 の引き継ぎの Q1・Q2 とは別の問い。判断 https://github.com/kamonabe1927/Tsumugi/pull/793#issuecomment-7834458662 ）: scheduler の `BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled` のあとの frame clean の handler の要素（前の `try` の handler が次の未捕捉 error を捕まえない）を、本スライスの単体テスト（実装範囲 2）に割り当てる。実装範囲 2 の (ii) の `secret_local` の参照を、`try` の外に置いた別の execution が `Name` の `RuntimeError` で返る probe として書き、それを handler の観測として明記し、要素の表の割り当てと ERS-AT-02 の PR 本文の表に足した。実装範囲 2 の「次の execution を回し、`Completed` に達することと、その中の `secret_local` の参照が `Name` の `RuntimeError` になる」は、別の execution と読める文に直した。理由: 確かめられる要素を後へ送らず、このスライスの再現可能なテストで裏付ける（[マニフェスト](manifesto.md) 原則 9、優先順位の表「再現可能な検証 > 根拠のない性能・安全性の主張」）。目覚めの Q1=A の表の原則（各要素を「本スライスのテスト」か「`open` に残るスライスと数える条件」に必ず割り当てる）の 1 つ目の枝で漏れを消す。production 0 行・テストの本数・受入基準の数（5 項目）は変わらず、未設計の後続のスライスの範囲も広げない（原則 8）。判断役は、この観測が handler の観測になることを次で確かめた: (1) 要素の原文（`phase1-emb-gate-rollback` の小節の (b)）は「前の execution の `try` の handler が次の execution の未捕捉 error を捕まえず」で、`try` の外の `Name` の error が outcome の `RuntimeError`（`Name`）で返れば、その error は前の handler に捕まっていない。(2) facade のテスト `emb_at_07_frame_clean_and_reuse_after_each_terminal_in_both_backends`（`src/embedding.rs:13318-13357`）も、handler を「別の execution の `try` の外の未捕捉 error が、期待した kind の `RuntimeError` で返る」ことで観測している。(3) テストの都合で呼ぶ `reset_step_budget`（`src/eval.rs:1161` → `reset_fuel`、`src/budget.rs:2635`）・`reset_budget`（`src/eval.rs:839-862`）・`FakeClock::set` は `self.frames`（`src/eval.rs:591`）に触れない（`frames` を縮めるのは 1775-1792 行の driver の巻き戻しだけ）ので、戻したあとの probe でも handler の観測は戻す操作で作られたものにならない。(4) 実行中の `Cancelled` は「852ab6f での回し直し」で `print(secret_local)` が別の execution で `RuntimeError`（`Name`）、その次の `let ok = 1` が `Completed` だった。直す前の実装範囲 2 の文は 1 つの execution が `Completed` に達しつつその中で `RuntimeError` になると読め、この事実と合わなかった。この判断は、審査 a5a9d76 の引き継ぎの判断の設計で守ること (2) のうち、3 つの terminal の handler の部分を置き換える（あの (2) は handler を確かめ済みとも、確かめないとも選んでいない）。`trace` の要素の条件（Q1=A の `open`・`note`・表・逸脱一覧）と同じ判断の (1) は変えない。言語の挙動・公開 API・課金・監査・スライスの目標は変えない。採らなかったもの: A（trace スライスの数える条件・`note`・表・逸脱一覧の行・slices.toml のコメントを「`trace` と handler」に広げる）はマニフェストには反しないが、今このスライスのテストで観測できる要素を未設計の `todo` のスライスへ送り、5 箇所を広げて未検証の期間を延ばす。本スライスの (ii) の probe は実装されるのに、それが何の裏付けかを書かないまま残る（原則 9 に B が近く、原則 8 でも後続のスライスを広げない B が小さい）。C（今のまま、`placeholder-e10-scheduler-facade-unify` の数え直しに任せる）は、表に名指しで残した要素がテストにも `open` の数える条件にも結ばれず、`trace` のテストが `tests` に入ってほかの `open` が外れると handler を確かめないまま EMB-AT-07 が数えられうる（原則 9、「根拠のない性能・安全性の主張」に反しうる）。placeholder の数え直しは `phase-gates.toml` の EMB-AT-07 の `note` で「表から漏れた要素」のための守りで、名指しで残した未割り当ての要素の受け皿ではない。
- 同じ判断の設計で守ること（判断役が選択（PR #793）、レビュー 8ef843d の指摘 1 の Q1=B）: (1) 3 つの case それぞれで、probe は `try` の外に置いた別の execution にし、outcome が `RuntimeError` で `kind` が `Name` であることを assert する（`Completed` に達する execution は、その次の別の execution にする）。2 回目の script の `catch` の本体に、未定義の名前の参照など `Name` の error を起こす文を置かない（実装範囲 2 の「handler の probe」の項目に書いた）。(2) この probe が裏付けるのは local と handler の 2 つの要素だけで、`trace` の裏付けとして小節・`note`・PR 本文・テストのコメントに書かない。`phase1-emb-gate-rollback-scheduler-trace` と EMB-AT-07 の `open`・数える条件はそのまま残す。(3) fuel・clock・token を戻したあとの probe なので、この観測を EMB-AT-07 の (a)（戻さないまま・同じ token のままの再利用）の裏付けに書かない（issue #752 の Q1=A、issue #750 の設計で守ること (3) のまま）。(4) `BudgetExceeded`・`DeadlineExceeded` のあとの `print(secret_local)` 相当の別の execution が `RuntimeError`（`Name`）で返ることは、設計の時点で回していない（「設計時点の事実」に記録があるのは実行中の `Cancelled` と、2 つの case の `let ok = 1` の `Completed` だけ）。作れない・観測できなければ実装役は止まって返す（実装範囲 2 と「設計時点の事実」の最後の項目に書いた）。(5) 要素の表のその行・逸脱一覧の scheduler の `trace` の行・`docs/slices.toml` の `phase1-emb-gate-rollback-scheduler-trace` のエントリの直前のコメント・実装範囲 5 の EMB-AT-07 の `note` の書き換えの文を、同じ割り当てで揃えた。
- 審査 004f6de の引き継ぎの判断（判断役が選択（PR #793）、https://github.com/kamonabe1927/Tsumugi/pull/793#issuecomment-7834754533 。判断の候補は設計役の返信 https://github.com/kamonabe1927/Tsumugi/pull/793#issuecomment-7834687591 、引き継ぎは https://github.com/kamonabe1927/Tsumugi/pull/793#issuecomment-7834652317 。目覚めの Q1・レビュー ed32b4f の指摘 4 の Q1・審査 a5a9d76 の引き継ぎの Q1・Q2・レビュー 8ef843d の指摘 1 の Q1 とは別の問い）: Q1=A: scheduler の Link フェーズの課金の失敗の `LinkError` のあとの frame clean の handler の要素（前の `try` の handler が次の未捕捉 error を捕まえない）を、本スライスの単体テスト（実装範囲 4 の `emb_at_08_scheduler_link_charge_failure_*`）に割り当てる。3 つの terminal の handler の probe（レビュー 8ef843d の指摘 1 の Q1=B）と同じ形で、fuel を戻したあと `try` の外に `secret_local` の参照だけを置いた別の execution が `RuntimeError`（`Name`）で返ることを assert する。Q2=A: 同じ case の `trace` の要素を後続の `phase1-emb-gate-rollback-scheduler-trace` の範囲に入れ、範囲を 4 つの case（`BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled`・Link フェーズの課金の失敗の `LinkError`）にする。`docs/phase-gates.toml` の EMB-AT-07 の `note` のそのスライスの文と数える条件に、この case を名指しで足した（base の文は残した）。そのスライスの `order`（67）・`status`（todo）・`lineage` は変えない。理由: Q1 は、今このスライスのテストで観測できる要素を後へ送らず再現可能なテストで裏付け（[マニフェスト](manifesto.md) 原則 9、優先順位の表「再現可能な検証 > 根拠のない性能・安全性の主張」）、要素の表の原則の 1 つ目の枝で未割り当ての行を消す。handler は本スライス・`trace` は後続、という分け方が 4 つの case で揃い、production 0 行のまま後続のスライスの範囲を handler まで広げない（原則 8）。`reset_step_budget`（`src/eval.rs:1161`）は `reset_fuel`（`src/budget.rs:2635`）で fuel の台帳を 0 にするだけで `frames` に触れないので、戻したあとの probe でも handler の観測は戻す操作で作られない。Q2 は、未検証の要素を行の `open` に既にある名指しのスライスと数える条件に結び（原則 9）、同じ `lineage`・同じ経路・同じ `trace` の probe の未設計の `todo` に 1 case 足すだけで、スライスの本数と `order` を変えない（原則 8）。採らなかったもの: Q1 の B（handler も後続へ送る）は、今観測できる要素の未検証の期間を延ばし、後続の範囲を handler まで広げ、課金の失敗の handler だけ後続という不揃いな割り当てになる。Q2 の B（`trace` 用に別のスライスを足す）は、同じ probe の 1 case のためにスライスを 1 本増やし `order` の付け直しをもう一度行うことになる。どちらもマニフェストには反しない。
- 同じ判断の設計で守ること（判断役が選択（PR #793）、審査 004f6de の引き継ぎの Q1=A・Q2=A）: (1) probe は `try` の外に `secret_local` の参照だけを置いた別の execution にし、2 回目の script の `catch` の本体に `Name` の error を起こす文を置かない。(2) この probe は handler の要素だけの裏付けで、`trace` の裏付けとして小節・`note`・PR 本文・テストのコメントに書かない。課金の失敗では文が走らず `try` に入らないので「frame に入る前の terminal での観測で、実行中の frame の巻き戻しの裏付けではない」と書く。(3) 実装範囲 4 の「fuel を戻したあとの次の execution を (b) の裏付けに数えない」は、local は戻す前の `binding` の読み・handler は戻したあとの別の execution の probe、と読める形に直した（EMB-AT-07 の (a) の裏付けに数えないことは変えない）。(4) fuel を戻したあとの probe が上限 20 の context で `RuntimeError`（`Name`）で返ることは、設計の時点で回していない（実装範囲 4 にそう書き、作れない・観測できなければ実装役は止まって返す）。module marker の観測（再 import）を先に、probe をあとに置き、その間でもう一度 fuel を戻す順にした。(5) 要素の表・逸脱一覧の 2 行・`slices.toml` の後続のスライスの title とコメント・ERS-AT-04 の PR 本文の表・EMB-AT-07 の `note` を、この割り当てで揃えた。後続のスライスの `trace` の観測も、課金の失敗の case は frame に入る前の terminal での観測である。
- loop-guard §4.3 の分け方: PR #749 の Q1・Q2 とも大きな変更が要る疑い（言語の挙動・公開 API・スライスの目標の変更）に当たらない。変わるのは後続のスライスのコメントと本小節・`note` の文言だけである。issue #750 の Q1=A も当たらない（言語の挙動・公開 API・スライスの目標を変えず、目標の「全 language-state の commit/rollback」を満たす方向に確かめる範囲を寄せる。production は 0 行）。PR #751 の Q1=A も当たらない（変わるのは本小節・後続のスライスのコメント・`note` の文言だけ。production は 0 行）。 issue #752 の Q1=A も当たらない（変わるのは小節・`note`・`open`・逸脱一覧の文言と `todo` のスライス 1 本の追加だけ）。目覚めの Q1 の推奨 A も、言語の挙動・公開 API・スライスの目標を変えない（変わるのは小節・`note`・`open`・逸脱一覧の文言と `todo` の placeholder 1 本の追加だけで、production は 0 行）。レビュー ed32b4f の指摘 4 の Q1=A も当たらない（変わるのは要素の表・実装範囲 4・5・ERS-AT-04 の文言と、本スライスのテストに足す観測 1 つだけで、production は 0 行）。 審査 a5a9d76 の引き継ぎの Q1=A・Q2=A も当たらない（変わるのは EMB-AT-07 の `open` に 1 本・`note` の追記・要素の表の 1 行と、`todo` の後続のスライスのコメントだけで、言語の挙動・公開 API・スライスの目標は変えない。production は 0 行）。レビュー 8ef843d の指摘 1 の Q1=B も当たらない（変わるのは要素の表の 1 行・実装範囲 2・5・ERS-AT-02 の文言と、逸脱一覧の行・後続のスライスのコメントだけで、テストの本数・受入基準の数・production 0 行は変わらない）。

本スライスは `src/` の production を変えない。テストが落ちたら実装を直さずに止まり、落ちた case と再現を `needs-design` issue に書いて返す。scheduler の `Engine` は tree だけを持つ（backend が無い）ので、tree と VM の差分テストは本スライスに無い。

- **要素の表**（目覚めの前提の見直し。判断役が選択（PR #793）、Q1=A。探し方は 2 種類: (i) §15 の EMB-AT-07・08 の原文と §10 の規則 3〜6 を句ごとに分け、(ii) `phase1-emb-gate-rollback` の小節の「確かめる terminal と要素」の (a)〜(f) の分け方と突き合わせた。どちらにも無い要素は見つからなかった。原文の句の分け方は読み手によって変わりうるので、2 種類で拾えない要素は残りうる。その場合も、下の `open` の各スライスが残っているあいだは行は数えられない。この守りは `placeholder-e10-scheduler-facade-unify`（分割したらその後続）が `done` になるまでのもので、E10 の設計で表を 2 種類の探し方で数え直し、漏れた要素を割り当ててから placeholder を `open` から外す。判断役が選択（PR #793）の設計で守ること (2)）:

  | 要素（原文） | scheduler の経路での割り当て | 数える条件 |
  |---|---|---|
  | EMB-AT-07 (a) `Completed`・`Exited`・`RuntimeError`・`LinkError`（`link_graph` の失敗）のあとの同じ context の再利用 | 本スライスの統合テスト（実装範囲 1） | — |
  | EMB-AT-07 (a) `BudgetExceeded`・Link フェーズの課金の失敗の `LinkError` のあと、fuel を戻さないままの再利用 | `fix-execution-budget-usage-fresh`（EMB-AT-07 の `open`） | `done` のあとテストを `tests` に足してから数える（issue #752 の Q1=A） |
  | EMB-AT-07 (a) `DeadlineExceeded` のあと、clock を戻さないままの再利用 | `fix-scheduler-deadline-per-execution`（EMB-AT-07 の `open`） | 同上（issue #752 の Q1=A） |
  | EMB-AT-07 (a) `Cancelled`（開始前・実行中）のあと、同じ token のままの再利用 | `fix-handle-execution-cancel-token`（2 行の `open`） | `done` のあと HCT-AT-02 のテストか本スライスのテストに足す case を `tests` に足してから数える（issue #750 の Q1=A） |
  | EMB-AT-07 (a)・(b) と EMB-AT-08 (a)〜(d)（5 種の commit/rollback）の、Link フェーズの 2 地点の開始前の `Cancelled`・`DeadlineExceeded`、`poll` の AdmissionQueued・HostCallPending の地点、host call の結果の注入の失敗、`execute_repl_submission`、同期 wrapper の `Result` への写像 | `phase1-emb-gate-rollback-mapped-terminals`（2 行の `open`） | そのスライスの設計が 2 種類の探し方で全数を数え直してから置く（PR #749 の Q1=A、PR #751 の Q1=A） |
  | EMB-AT-07 (b) frame clean（§10 規則 3）: `Completed`・`Exited`・`RuntimeError`・`LinkError`（`link_graph` の失敗） | 本スライスの統合テスト（実装範囲 1） | — |
  | EMB-AT-07 (b) frame clean: `LinkError`（Link フェーズの課金の失敗）。その execution の script の関数の local が terminal のあとに現れないこと（local の要素だけ） | 本スライスの単体テスト（実装範囲 4 の `emb_at_08_scheduler_link_charge_failure_*`。fuel を戻す前の `binding` の直接読み） | —（判断役が選択（PR #793）、レビュー ed32b4f の指摘 4 の Q1=A） |
  | EMB-AT-07 (b) frame clean: `LinkError`（Link フェーズの課金の失敗）の handler（前の `try` の handler が次の未捕捉 error を捕まえない） | 本スライスの単体テスト（実装範囲 4 の `emb_at_08_scheduler_link_charge_failure_*`。fuel を戻したあと、`try` の外に `secret_local` の参照だけを置いた別の execution が `RuntimeError`〔`Name`〕で返る probe）。frame に入る前の terminal での観測で、実行中の frame の巻き戻しの裏付けではない | —（判断役が選択（PR #793）、審査 004f6de の引き継ぎの Q1=A） |
  | EMB-AT-07 (b) frame clean: `LinkError`（Link フェーズの課金の失敗）の `trace`（次の error の trace に前の frame が現れない） | `phase1-emb-gate-rollback-scheduler-trace`（EMB-AT-07 の `open`。範囲は `BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled`・この case の 4 つ）。本スライスの local の観測と handler の probe を `trace` の裏付けに数えない | `note`: そのスライスが `done` になっても、この case を含む 4 つの case の `trace` を確かめるテストが行の `tests` に無いまま数えない（判断役が選択（PR #793）、審査 004f6de の引き継ぎの Q2=A） |
  | EMB-AT-07 (b) frame clean: `BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled` | 本スライスの単体テスト（実装範囲 2。fuel・clock・token を戻すのは観測の手段）。観測は前の execution の関数の local（`secret_local`）と、前の `try` の handler が次の未捕捉 error を捕まえないこと（handler の要素）の 2 つ。handler は、(ii) の `try` の外に置いた別の execution（probe）の `secret_local` の参照が outcome の `RuntimeError`（`kind` が `Name`）で返ることで観測する（判断役が選択（PR #793）、レビュー 8ef843d の指摘 1 の Q1=B）。別の probe の未捕捉 error の `trace` に前の frame が現れないことはこのテストで確かめない。`trace` の要素は後続の `phase1-emb-gate-rollback-scheduler-trace`（todo。EMB-AT-07 の `open`。PR #793 の審査の引き継ぎ、逸脱一覧の同じ行）。`secret_local` の観測（local と handler の probe）を `trace` の裏付けに数えない | local と handler は —（本スライスのテスト）。`trace` は: `phase1-emb-gate-rollback-scheduler-trace` が `done` になっても、scheduler の経路の `BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled` のあとの `trace` を確かめるテストが行の `tests` に無いまま「満たした」に数えない。`done` のあと、そのテストを `tests` に足してから数える（判断役が選択（PR #793）、審査 a5a9d76 の引き継ぎの Q1=A） |
  | EMB-AT-07 (c) `InternalFailure` だけ poison（§10 規則 4） | `phase1-emb-gate-rollback-mapped-terminals`（2 行の `open`） | そのスライスの設計の時点で直すスライスが無ければ判断の候補を出す（PR #749 の Q2=A）。直す先の候補には `placeholder-e10-scheduler-facade-unify` がある |
  | EMB-AT-08 (a)〜(d) 5 種の commit/rollback（§10 規則 5）: `Completed`・`Exited`・catch のあとの `Completed`・`Exited`・`RuntimeError`・`LinkError`（`link_graph` の失敗） | 本スライスの統合テスト（実装範囲 3） | — |
  | EMB-AT-08 (d) 5 種の rollback: `BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled`・`LinkError`（Link フェーズの課金の失敗） | 本スライスの単体テスト（実装範囲 4） | — |
  | EMB-AT-08 (e) 完了済みの外部 I/O（stdout と filesystem の書き込み）は rollback のあとも残る（§10 規則 6 の前半）: `RuntimeError`・`Completed` の 2 case だけ | 本スライスの統合テスト（実装範囲 3 の (e) の case） | — |
  | EMB-AT-08 (e) 完了済みの外部 I/O（stdout と filesystem の書き込み）が残ること: `BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled`・`Exited`・catch のあとの `Completed`・`Exited`（と、`LinkError` の 2 case で terminal の前に外部 I/O が起きうるかの確認） | `phase1-emb-gate-rollback-scheduler-io`（todo、未設計。EMB-AT-08 の `open`。PR #793 の審査 05cc890 の引き継ぎ、逸脱一覧の同じ行）。本スライスのテストはこの case を確かめない。本スライスの `RuntimeError`・`Completed` の (e) の観測をこの case の裏付けに数えない。`LinkError` の 2 case で terminal の前に外部 I/O が起きうるかは確かめていない（そのスライスの設計で確かめる） | `note`: そのスライスが `done` になっても、scheduler の経路の `BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled`・`Exited`・catch のあとの `Completed`／`Exited` のあと stdout・filesystem の書き込みが残ることを確かめるテストが行の `tests` に無いまま「満たした」に数えない。`done` のあと、そのテストを `tests` に足してから数える（判断役が選択（PR #793）、審査 05cc890 の引き継ぎの Q1=A） |
  | EMB-AT-08 (e) 完了済みの外部 I/O を audit へ記録する | `audit-handle-path-sink`（EMB-AT-08 の `open`。scheduler の `Engine` は監査 sink を持たない。determinism-and-audit の逸脱一覧の B-1 の行） | `done` のあと、scheduler の経路の rollback のあとの記録を確かめるテストを `tests` に足してから数える |
  | EMB-AT-08 (e) 完了済みの外部効果のうち stdout・filesystem 以外の種類（§10 規則 6 の network・database・process・host function 等。登録 host function の外部効果を含む）が rollback のあとも残ること・audit へ記録されること | `phase1-emb-gate-rollback-mapped-terminals`（2 行の `open`。2 行の `note` の「登録 host function の外部効果は `phase1-emb-gate-rollback-mapped-terminals` の範囲」〔判断役が選択（PR #746）、Q1=A〕を scheduler の経路にも読む） | そのスライスの設計が外部効果の種類の全数を 2 種類の探し方で数え直し、tree/VM で比べられない種類があればそれを直すスライスを行の `open` に置いてから数える（PR #746 の Q1=A。そのスライスのエントリの直前のコメント。判断役が選択（PR #793）の設計で守ること (1)） |
  | EMB-AT-08 (e) 最終 `Terminal` の `context_committed`・`host_effects_may_remain`（§10 規則 6 の後半） | `placeholder-e10-scheduler-facade-unify`（2 行の `open`。scheduler の `PollResult::Terminal` は `outcome` と `usage` だけ。[実行制御](execution-control.md) の逸脱一覧の `PollResult::Terminal` の行） | `done` のあと（分割したらその後続）テストを `tests` に足してから数える |
  | EMB-AT-08 (f) (a)〜(e) が tree と VM で一致する | `placeholder-e10-scheduler-facade-unify`（2 行の `open`。scheduler の `Engine` は tree の評価器だけを持つ。同じ行） | 同上 |

- **確かめる経路**: scheduler の `Engine`（`src/engine.rs`、crate root の `Engine`）で、`create_execution`（単体テストの一部は `start`）で handle を作り、`poll` を terminal まで回す経路。terminal は `drive_one_slice`（`src/engine.rs:1000-1070`）が作るもので、`link_graph` の失敗（1013 行）、`begin_execution_from_graph` の Link フェーズの失敗（1024-1041 行の `Err` の腕）、`run_slice` の terminal（1054-1068 行）の 3 地点を通る。Link フェーズの 2 地点（`link_graph` の失敗・`begin_execution_from_graph` の `Err` の腕）で本スライスが確かめるのは `LinkError` だけで、同じ 2 地点の開始前の `Cancelled`・`DeadlineExceeded` は後続のスライス `phase1-emb-gate-rollback-mapped-terminals` の範囲（判断役が選択（PR #751）、Q1=A）。同期 wrapper の `execute` は、前の状態を作る execution と probe にだけ使い、terminal の裏付けには数えない。
- **確かめる terminal と観測**（scheduler の `ExecutionOutcome` の variant と、variant の無い終わり方の観測の写し方。`src/engine.rs:591-604`）:
  - `Completed`: outcome の `Completed`。
  - `Exited`: `exit(code)` のあと `ExecutionContext::take_pending_exit`（373 行）が終了コードを返すこと（`tests/engine_api.rs::her_at_04_success_terminals_commit_and_outcome_classes_are_unchanged` と同じ）。
  - `RuntimeError`: 未捕捉の error（未定義の名前）の outcome の `RuntimeError`。
  - `BudgetExceeded`: fuel の超過の outcome の `RuntimeError`（error の `kind` が `StepLimit`）。
  - `DeadlineExceeded`・実行中の `Cancelled`: outcome の `DeadlineExceeded`・`Cancelled`。
  - `LinkError`: `link_graph` の失敗（解決できない import）と、`begin_execution_from_graph` の Link フェーズの課金の失敗（小さい fuel）の、2 地点それぞれの outcome の `LinkError`。
  - 本スライスが確かめない scheduler の経路（`poll` の AdmissionQueued・HostCallPending の地点の terminal、host call の結果の注入の失敗、`execute_repl_submission`、同期 wrapper の `Result` への写像）と、scheduler の EMB-AT-07 の (c) は、後続のスライス `phase1-emb-gate-rollback-mapped-terminals` の範囲（判断役が選択（PR #749）、Q1=A・Q2=A。そのスライスのエントリの直前のコメントに書き足した）。Link フェーズの 2 地点（`link_graph` の失敗の写し・`begin_execution_from_graph` の課金の `Err` の腕）で本スライスが確かめるのは `LinkError` だけで、同じ 2 地点の開始前の `Cancelled`・`DeadlineExceeded` も同じ後続のスライスの範囲（判断役が選択（PR #751）、Q1=A。同じコメントの (1) に名指しで足した）。実行中の `Cancelled` のあとの frame clean と module marker は、本スライスの単体テストで、terminal のあと context の cancel token を新しいものに置き換えてから次の execution を回して観測する（判断役が選択（issue #750）、Q1=A。置き換えはテストの都合）。同じ token のままの `Cancelled` のあとの同じ context の再利用は `fix-handle-execution-cancel-token` の範囲で、そのスライスの `done` のあとテストを `tests` に足してから数える条件を実装範囲 5 の `note` に書く（判断役が選択（PR #726）の Q2 の設計で守ること、issue #750 の Q1=A）。`BudgetExceeded`・`DeadlineExceeded`・Link フェーズの課金の失敗の `LinkError` のあと、fuel・clock を戻さないままの同じ context の再利用も同じ形にする: 本スライスのテストは戻してから観測し、戻さないままの再利用は `fix-execution-budget-usage-fresh`（fuel）と `fix-scheduler-deadline-per-execution`（deadline。本 PR で `todo` で足した）の範囲で、EMB-AT-07 の行の `note` の条件で数える（判断役が選択（issue #752）、Q1=A）。
- **確かめる要素**:
  - EMB-AT-07: (a) `Completed`・`Exited`・`RuntimeError`・`LinkError`（`link_graph` の失敗）のあと、同じ context の次の execution が `Completed` に達する。scheduler の `BudgetExceeded`・`DeadlineExceeded` と Link フェーズの課金の失敗の `LinkError` は (a) の要素に数えない（判断役が選択（issue #752）、Q1=A）。この 3 つの case で fuel・clock を戻したあとの次の execution の `Completed` は、(b) frame clean と EMB-AT-08 の module marker を観測するための手段で、戻さないままの同じ context の再利用の裏付けとは読まない。戻さないままの再利用は、fuel（`BudgetExceeded`・課金の失敗の `LinkError`）は `fix-execution-budget-usage-fresh`、deadline（`DeadlineExceeded`）は `fix-scheduler-deadline-per-execution` の範囲で、2 本とも EMB-AT-07 の行の `open` に置き、`note` の条件で数える。設計の時点で戻さないまま次の execution を回すと `Completed` に達しなかった（「設計時点の事実」）。(b) frame clean: 関数の呼び出し・`try` の handler・ループの内側で terminal になったあと、`try` の外に置いた別の execution（probe）で前の execution の関数の local（`secret_local`）の参照が `Name` の `RuntimeError` になり（outcome の `RuntimeError` で返ることは、前の `try` の handler がその未捕捉 error を捕まえないことの観測でもある。単体テストの `BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled` の handler はこれで観測する。判断役が選択（PR #793）、レビュー 8ef843d の指摘 1 の Q1=B）、統合テストの case ではさらに、別の probe の `try` の外の未捕捉 error が `RuntimeError` で返り、その error の `trace` に前の execution の関数の frame が現れない。`LinkError` は Link フェーズで返り、2 回目の execution の文は 1 つも走らない。この case の (b) で観測するのは、`LinkError` になった execution の script の関数の local・`try` の handler が次の execution に現れないことで、実行中の frame の巻き戻しの裏付けとは読まない（実行中の frame の巻き戻しは `RuntimeError`・`BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled` の case が裏付ける。判断役が選択（issue #743）の設計で守ること (4)）。`LinkError` の 2 地点のうち、`link_graph` の失敗の (b) は実装範囲 1 の統合テストで、Link フェーズの課金の失敗の (b) は実装範囲 4 の単体テストで、terminal のあと fuel を戻す前に `binding` で `secret_local` が無いことを読んで観測する（判断役が選択（PR #793）、レビュー ed32b4f の指摘 4 の Q1=A。読み方は `link_graph` の失敗の case と同じ）。実行中の `Cancelled` の (b) は、terminal のあとの binding の直接読みと、cancel token を置き換えたあとの `try` の外に置いた別の execution での `secret_local` の参照で観測する（判断役が選択（issue #750）、Q1=A）。この case の次の execution が `Completed` に達することは token を置き換えたうえでのもので、(a) の `Cancelled` のあとの同じ context の再利用（同じ token のまま）の裏付けとは読まない（同じ判断の設計で守ること (3)。(a) の `Cancelled` は `fix-handle-execution-cancel-token` の範囲で、実装範囲 5 の条件で数える）。
  - EMB-AT-08: 5 種（binding〔新規の `let`・代入〕・captured cell・List/Dict〔index 代入・`push`・`pop`・入れ子の index 代入・Dict の key の追加〕・function の再定義・import 済み module marker）について、(a) `Completed`、(b) `Exited`（実行済みの文まで）、(c) `try` で catch したあとの `Completed`・`Exited` は 5 種をすべて commit する。(d) `RuntimeError`・`BudgetExceeded`・`DeadlineExceeded`・`LinkError`（2 地点）は 5 種をすべて execution 開始時点へ戻し、実行中の `Cancelled` も 5 種をすべて戻す（module marker は cancel token を置き換えたあとの次の execution の再 import で観測する。判断役が選択（issue #750）、Q1=A）。`LinkError` で戻す対象は、2 回目の execution の書き換えの文（走らない）と、その execution の Link で展開しかけた module marker である（§10 規則 5 の「root の link が失敗したら context を変えない」）。
- **実装範囲**:
  1. EMB-AT-07（統合テスト）: `tests/engine_api.rs` に `emb_at_07_scheduler_frame_clean_and_reuse_after_terminal` を足す（case を分けるなら名前は `emb_at_07_scheduler_` で始める）。
     - 2 回目の execution の script: 関数の中の `try` の本体の中のループの中で terminal にする。関数の local に `let secret_local = ...` を置く。`RuntimeError` は catch されるので、`try` の外側の関数で起こすか `catch` の中で起こす。`Exited` も同じ位置で `exit(3)` を起こす（`ProcessExit` の grant は `set_capabilities`。`her_at_04_*` と同じ形）。
     - `LinkError` の case: 同じ script の先頭に、解決できる module と解決できない module（`tests/support/counting_resolver.rs` の `CountingResolver` に無い specifier）の 2 つの import を置く（resolver の grant は `set_capabilities`。`link_error_surfaces_as_link_error_outcome` と同じ形）。
     - 3 回目以降の execution（probe）: `secret_local` の参照が `Name` の `RuntimeError` になる。別の probe で `try` の外の未捕捉 error が `RuntimeError` で返り、その `trace` に 2 回目の関数の frame が現れない。最後の execution が `Completed` になる。
     - scheduler の fuel は execution ごとに据え直されず同じ context で累積する（「設計時点の事実」）ので、同じ context で回す execution を合わせて 1,000,000 に収める（ループは回数を絞り、`while true` のように fuel を使い切る形を置かない。case ごとに新しい context を作ってよい）。
  2. EMB-AT-07（単体テスト）: `src/engine.rs` の `#[cfg(test)]` に `emb_at_07_scheduler_deadline_frame_clean_and_reuse`・`emb_at_07_scheduler_budget_frame_clean_and_reuse`・`emb_at_07_scheduler_running_cancel_frame_clean_after_token_replacement` を足す。1 と同じ形の script で、`ExecutionContext { evaluator }` を直接組む。
     - `DeadlineExceeded`: `her_at_02_cancel_and_deadline_roll_back`（`src/engine.rs:1420`）と同じ注入（`BudgetConfig::standard(clock)`・`Evaluator::with_budget`・`set_deadline_clock`）で、関数・`try`・ループの内側で yield させてから `FakeClock::advance` で deadline を越える。観測: (i) terminal のあと `secret_local` が無いことを `binding(context, name)`（1331 行）で読む。(ii) `FakeClock::set` で clock を deadline より前へ戻してから、`try` の外に `secret_local` の参照を置いた別の execution（probe）が outcome の `RuntimeError`（`kind` が `Name`）で返ること（local と handler の観測）と、その次の別の execution が `Completed` に達することを確かめる（下の「handler の probe」の項目）。clock を戻すのはテストの都合で、deadline を execution ごとに据え直さないのは [実行制御](execution-control.md) の逸脱一覧の scheduler の deadline の行（本 PR で足した。直すのは `fix-scheduler-deadline-per-execution`）による。clock を戻したあとの次の execution の `Completed` は (b) を観測する手段で、EMB-AT-07 の (a) の裏付けとしてテストのコメント・PR 本文・`note` に書かない（判断役が選択（issue #752）、Q1=A と設計で守ること (1)）。
     - `BudgetExceeded`: `her_at_01_execute_rolls_back_on_runtime_error_and_budget_exceeded`（1375 行）と同じ `Evaluator::with_budget(BudgetConfig::for_legacy(小さい fuel, …))` で、関数・`try`・ループの内側で fuel を使い切らせ、`RuntimeError`（`kind` が `StepLimit`）にする。観測: (i) fuel を戻す前に `secret_local` が無いことを `binding(context, name)` で読む。(ii) 内部の `context.evaluator.reset_step_budget()`（`src/eval.rs:1161`）で fuel を戻し、`try` の外に `secret_local` の参照を置いた別の execution（probe）が outcome の `RuntimeError`（`kind` が `Name`）で返ること（local と handler の観測）と、その次の別の execution が `Completed` に達することを確かめる（下の「handler の probe」の項目）。公開の `ExecutionContext::reset_step_budget`（`src/engine.rs:378`）は使わない（`fix-scheduler-context-reset-step-budget` が外す公開メソッドなので、gate のテストをそれに依らせない）。fuel を戻すのはテストの都合で、戻したあとの次の execution の `Completed` は (b) を観測する手段で、EMB-AT-07 の (a) の裏付けとしてテストのコメント・PR 本文・`note` に書かない（判断役が選択（issue #752）、Q1=A と設計で守ること (1)）。
     - 実行中の `Cancelled`（判断役が選択（issue #750）、Q1=A）: `ExecutionContext::new()` の context で、`create_execution`＋`poll`（`PollSlice { max_fuel: 16 }`）を回し、関数・`try`・ループの内側に入ったあと（ループの途中。設計役は 2 回目の execution の fuel が 122 に達した時点で cancel した。ループを最後まで回すと 2,456）で `handle.cancellation_token().cancel()` を呼び、outcome の `Cancelled` にする（`her_at_02_cancel_and_deadline_roll_back` の前半・`bcy_at_04_cancel_inside_bulk_builtin_rolls_back` と同じ形）。観測: (i) terminal のあと `secret_local` が無いことを `binding(context, name)` で読む。(ii) `context.evaluator.reset_budget(context.evaluator.budget_config(), Arc::new(FakeClock::new()), CancellationToken::new())`（`reset_budget` は `src/eval.rs:839-862`、`budget_config` は `pub(crate)` で 963 行、`CancellationToken::new` は `src/budget.rs:799`） で context の cancel token を新しいものに置き換え、`try` の外に `secret_local` の参照を置いた別の execution（probe）が outcome の `RuntimeError`（`kind` が `Name`）で返ること（local と handler の観測）と、その次の別の execution が `Completed` に達することを確かめる（下の「handler の probe」の項目。設計時点の事実の「852ab6f での回し直し」と同じ順）。置き換えの前に回す execution は `Cancelled` になる（「設計時点の事実」）ので、置き換えより前に次の execution を回さない。token の置き換えはテストの都合で、`reset_budget` は token だけでなく fuel・heap の台帳と counters も作り直す（`BudgetLedger::reset_config_with_token`、`src/budget.rs:1309-1315`）ことをテストのコメントに書く。このテストを (a) の `Cancelled` のあとの同じ context の再利用（同じ token のまま）の裏付けとしてテストのコメント・PR 本文・`note` に書かない（判断役が選択（issue #750）の設計で守ること (3)）。
     - handler の probe（判断役が選択（PR #793）、レビュー 8ef843d の指摘 1 の Q1=Bと設計で守ること (1)〜(4)）: 3 つの case とも、(ii) の probe は `try` の外に `secret_local` の参照（`print(secret_local)` など）だけを置いた別の execution にし、outcome が `RuntimeError` で error の `kind` が `Name` であることを assert する。`Completed` に達する execution は、その次の別の execution にする。2 回目の script の `catch` の本体には、未定義の名前の参照など `Name` の error を起こす文を置かない（前の handler に捕まったあとの error を `Name` の `RuntimeError` と見分けられる形にする）。probe の error が outcome の `RuntimeError`（`Name`）で返ることは、前の execution の `try` の handler がその error を捕まえていないことの観測で、この probe は (b) frame clean の local と handler の 2 つの要素の裏付けとする（要素の表）。`trace` の裏付けとしてテストのコメント・PR 本文・`note` に書かない（`trace` は `phase1-emb-gate-rollback-scheduler-trace`）。fuel・clock・token を戻したあとの probe なので、EMB-AT-07 の (a)（戻さないまま・同じ token のままの再利用）の裏付けとして書かない（判断役が選択（issue #752）、Q1=A。判断役が選択（issue #750）の設計で守ること (3)）。設計の時点で実行して確かめたのは実行中の `Cancelled` の probe だけで、`BudgetExceeded`・`DeadlineExceeded` のあとの probe が `RuntimeError`（`Name`）で返ることは設計の時点で回していない（「設計時点の事実」の最後の項目）。作れない・観測できなければ、推測で埋めず実装役は止まって返す。
     - 上の形で作れない・観測できない case があれば、推測で埋めず、実装役は止まって返す。
  3. EMB-AT-08（統合テスト）: `tests/engine_api.rs` に `emb_at_08_scheduler_terminals_commit_or_roll_back_all_language_state` を足す（case を分けるなら名前は `emb_at_08_scheduler_` で始める）。
     - 1 回目の execution: 5 種を作り（captured cell は関数の中の `let` を捕まえて書き換える closure〔`get`・`inc` など〕を top-level に置いて作る）、`CountingResolver` の module を 1 つ import して `Completed` にする。context の capability は、resolver の grant・`ProcessExit` の grant（と、module の top-level の観測に stdout を使うならその grant。`tests/engine_api.rs` の `stdout_caps` の `Capture` と同じ形）を 1 つの `CapabilitySet` にまとめて `set_capabilities` で渡す。
     - 2 回目の execution（case ごと）: 5 種をすべて書き換え（まだ import していない 2 つ目の module の import を含む）、終わり方を `Completed`・`Exited`・`try` で catch したあとの `Completed`・`Exited`（`try` の中で書き換えて error を起こし、`catch` の中でも書き換える）・`RuntimeError` に変える。`LinkError` の case は、書き換えの文の前に「2 つ目の module と、解決できない module の両方を import する」文を置く。
     - 3 回目の execution（probe）: 5 種を読み、2 回目の前の値か後の値かで分岐して、違えば未定義の名前で `RuntimeError` にする（`her_assert_rolled_back` と同じ形）。captured cell は closure の `get()` の値、function は `f()` の返り値、module marker は 2 つ目の module をもう一度 import し、その top-level が走ったか（rollback なら走る、commit なら走らない）を root の値か stdout で観測する。
     - (e) の case（目覚めの要素の表）: `RuntimeError` の case と `Completed` の case の 2 回目の script で、5 種の書き換えの前に `print("side")` と filesystem の書き込み（`write_file`。context の capability に stdout の `Capture` と書き込みを許す filesystem の grant を足す）を置く。rollback の case でも commit の case でも、terminal のあと stdout の buffer に `side` が残り、書いた file が残る（内容が書いたとおり）ことを確かめる。stdout は設計役が main 852ab6f で一時的な統合テスト（commit していない）を回し、`RuntimeError` の rollback のあとも `side` が残り binding が戻ることを確かめた（「設計時点の事実」）。filesystem の書き込みは設計の時点で回していないので、上の形で書き込めない・観測できなければ推測で埋めず、実装役は止まって返す。audit への記録と最終 `Terminal` の `context_committed`・`host_effects_may_remain` は本スライスで確かめない（要素の表の `audit-handle-path-sink`・`placeholder-e10-scheduler-facade-unify` の行）。
     - 期待: commit の case は 5 種すべてが 2 回目の後の値、rollback の case は 5 種すべてが 2 回目の前の値。fuel は 1 と同じく 1,000,000 に収める。
  4. EMB-AT-08（単体テスト）: `src/engine.rs` の `#[cfg(test)]` に、名前が `emb_at_08_scheduler_` で始まるテストを足す。module は `src/engine.rs` の `#[cfg(test)]` に置く in-memory の resolver（`tests/support/counting_resolver.rs` と同じ形）で import する。
     - case: `BudgetExceeded`（`her_at_01_*` と同じ小さい fuel の注入）、`DeadlineExceeded`（`her_at_02_cancel_and_deadline_roll_back` と同じ `FakeClock` の注入）、実行中の `Cancelled`（同じテストの前半と同じく yield のあと `handle.cancellation_token().cancel()`）、Link フェーズの課金の失敗の `LinkError`（名前は `emb_at_08_scheduler_link_charge_failure_` で始める）。
     - Link フェーズの課金の失敗の作り方: `BudgetConfig::for_legacy(20, …)` の context で、1 回目の execution（`let mark = 0` と module `a` の import）を `Completed` にし、2 回目の execution（`mark = 100` と、まだ import していない module `b` の import）を `create_execution`＋`poll` で回す。設計役が一時的な単体テスト（commit していない）で確かめた形で、`link_graph` は通り、`begin_execution_from_graph` の課金で `LinkError`（`kind` が `StepLimit`）になる（「設計時点の事実」）。実装役は 5 種を書き換える文を 2 回目の script に足し、fuel の値を合わせ直してよい。合わせ直した値で `link_graph` が通り課金で落ちることは、2 回目の terminal の前に `link_graph` を同じ context で直接呼んで `Ok` になることで確かめる。
     - Link フェーズの課金の失敗の case の EMB-AT-07 (b)（判断役が選択（PR #793）、レビュー ed32b4f の指摘 4 の Q1=A）: 2 回目の script に、関数の local に `let secret_local = ...` を置く関数（実装範囲 1 と同じ形の関数・`try`・ループ）とその呼び出しを置く（課金の失敗では文が 1 つも走らないので、関数は呼ばれない）。2 回目の script の `try` の `catch` の本体には、未定義の名前の参照など `Name` の error を起こす文を置かない（判断役が選択（PR #793）、審査 004f6de の引き継ぎの Q1=A の設計で守ること (1)）。観測: terminal のあと、fuel を戻す前に `secret_local` が無いことを `binding(context, name)` で読む。この観測は、この execution の script の関数の local が terminal のあとに現れないことの観測で、実行中の frame の巻き戻しの裏付けとしてテストのコメント・PR 本文・`note` に書かない（`link_graph` の失敗の case と同じ読み方。判断役が選択（issue #743）の設計で守ること (4)）。local の要素は、この fuel を戻す前の `binding` の読みで観測し、fuel を戻したあとの次の execution を local の裏付けに数えない。handler の要素は、fuel を戻したあとの別の execution の probe で観測する（次の項目。判断役が選択（PR #793）、審査 004f6de の引き継ぎの Q1=A。この probe に限って、レビュー ed32b4f の指摘 4 の Q1=A の設計で守ること (1) の「fuel を戻したあとの次の execution を (b) の裏付けに数えない」を置き換える）。fuel を戻したあとの次の execution を EMB-AT-07 の (a)（戻さないままの再利用）の裏付けには数えない（判断役が選択（issue #752）、Q1=A）。この case を、Link フェーズの 2 地点の開始前の `Cancelled`・`DeadlineExceeded`（`phase1-emb-gate-rollback-mapped-terminals` の範囲）の裏付けとして書かない（判断役が選択（PR #751）の設計で守ること (3)）。この観測は設計の時点で実行して確かめていないので、上の形で作れない・観測できなければ推測で埋めず、実装役は止まって返す（下の最後の項目）。
     - Link フェーズの課金の失敗の case の handler の probe（判断役が選択（PR #793）、審査 004f6de の引き継ぎの Q1=A と設計で守ること (1)〜(4)）: 実装範囲 2 の handler の probe と同じ形で、`try` の外に `secret_local` の参照（`print(secret_local)` など）だけを置いた別の execution を `create_execution`＋`poll` で回し、outcome が `RuntimeError` で error の `kind` が `Name` であることを assert する。この probe が裏付けるのは handler の要素だけで（local は上の fuel を戻す前の `binding` の読みのまま）、`trace` の裏付けとしてテストのコメント・PR 本文・`note` に書かない（`trace` は `phase1-emb-gate-rollback-scheduler-trace`）。課金の失敗では文が 1 つも走らず `try` に入らないので、テストのコメント・PR 本文には「frame に入る前の terminal での観測で、実行中の frame の巻き戻しの裏付けではない」と書く（`link_graph` の失敗の case と同じ読み方。判断役が選択（issue #743）の設計で守ること (4)）。順: 4 種の観測（context の直接読み）と `secret_local` の `binding` の読み → 内部の `reset_step_budget()` で fuel を戻す → module marker の観測（`b` の再 import の execution） → もう一度 `reset_step_budget()` で fuel を戻す → handler の probe。probe は `RuntimeError` で終わり module の状態を変えないが、module marker の観測を先に置くことで、probe が再 import の観測を壊さない順にする。fuel を probe の前にもう一度戻すのは、上限 20 の fuel が再 import の execution で累積して probe の Link の課金で落ちないようにするためで、テストの都合であることをテストのコメントに書く。`reset_step_budget` は fuel の台帳だけを 0 にし（`src/eval.rs:1161` → `src/budget.rs:2635`）`frames` に触れないので、戻す操作が handler の観測を作らない。**設計の時点で回していない**: 上限 20 の context で fuel を戻したあとの `print(secret_local)` 相当の execution が `RuntimeError`（`Name`）で返ることと、その execution が Link の課金を通ることは、設計の時点で実行して確かめていない（「設計時点の事実」にあるのは `reset_step_budget()` のあとの `import "b.tsg"` の `Completed` だけ）。作れない・観測できなければ、推測で埋めず実装役は止まって返す（fuel の上限を合わせ直すのは上の作り方の項目の範囲でよい）。
     - 観測（4 種）: 次の execution を回さず context を直接読む。binding・List/Dict（入れ子を含む）は `context.evaluator.env.get` の値、captured cell は closure の `Value::Fn` の `captured` の cell の値（`src/value.rs:803-808`）、function の再定義は `f` の `Value::Fn` の `id`（`FunctionId`、生成のたびに新規発番。`src/value.rs:804`）が 1 回目の値か。
     - 観測（module marker）: `BudgetExceeded`・Link フェーズの課金の失敗は内部の `context.evaluator.reset_step_budget()` で fuel を戻し、`DeadlineExceeded` は `FakeClock::set` で clock を戻し、実行中の `Cancelled` は実装範囲 2 の実行中の `Cancelled` と同じ `reset_budget` の呼び出しで context の cancel token を新しいものに置き換えてから、次の execution で 2 つ目の module をもう一度 import し、その top-level が走ることで観測する（実行中の `Cancelled` は判断役が選択（issue #750）、Q1=A。設計役が一時的な単体テストで回した形で、「設計時点の事実」）。実行中の `Cancelled` の case の 2 回目の script は、5 種の書き換えと 2 つ目の module の import のあとに、実装範囲 2 と同じ関数・`try`・ループを置き、ループの途中で cancel する。token の置き換えはテストの都合で、fuel・heap の台帳と counters も作り直すことをテストのコメントに書く。4 種の観測（context の直接読み）は置き換えの前に行う。fuel・clock を戻したあとの次の execution（`BudgetExceeded`・`DeadlineExceeded`・Link フェーズの課金の失敗）も module marker を観測する手段で、EMB-AT-07 の (a) の裏付けとしてテストのコメント・PR 本文・`note` に書かない（判断役が選択（issue #752）、Q1=A）。このテストを同じ token のままの再利用の裏付けとして PR 本文の表・テストのコメント・`note` に書かない（判断役が選択（issue #750）の設計で守ること (3)）。
     - 上の形で作れない・観測できない case があれば、推測で埋めず、実装役は止まって返す（判断役が選択（issue #729）の設計で守ること (7)）。
  5. `docs/phase-gates.toml` の 2 行（実装 PR で書く）:
     - EMB-AT-07: `tests` に 1・2 のテストと、4 の Link フェーズの課金の失敗の case のテスト（`emb_at_08_scheduler_link_charge_failure_*`。要素の表の課金の失敗の `LinkError` の (b) の行の裏付け。判断役が選択（PR #793）、レビュー ed32b4f の指摘 4 の Q1=A の設計で守ること (2)）を足す。EMB-AT-08: `tests` に 3・4 のテストを足す。
     - 2 行とも `open` から `phase1-emb-gate-rollback-scheduler` を外す。ほかの 3 本（`phase1-emb-gate-rollback-mapped-terminals`・`fix-run-audit-failure-outcome`・`fix-handle-execution-cancel-token`）と、本 PR で足した `placeholder-e10-scheduler-facade-unify`（2 行）は残す。EMB-AT-07 の行には、本 PR で `open` に足した `fix-execution-budget-usage-fresh`・`fix-scheduler-deadline-per-execution` も残す（判断役が選択（issue #752）、Q1=A）。EMB-AT-08 の行には、本 PR で `open` に足した `audit-handle-path-sink` も残す（要素の表）。要素の表の「数える条件」のある行のスライス（`open` に置いたもの）はどれも外さない。外すのは本スライスだけである（判断役が選択（PR #793）の設計で守ること (3)）。
     - `note` の「scheduler の `Engine` の case は `phase1-emb-gate-rollback-scheduler` の範囲」を、確かめた内容に書き換える: 「scheduler の `Engine` の `create_execution`＋`poll` の経路で、<terminal の並び> を <テスト名> で確かめた（scheduler の `Exited` は `take_pending_exit`、`BudgetExceeded` は `RuntimeError` の `StepLimit` で観測した。`DeadlineExceeded`・`BudgetExceeded`・Link フェーズの課金の失敗は `src/engine.rs` の単体テストで、clock・fuel を戻すのはテストの都合。戻したあとの次の execution の `Completed` は frame clean と module marker を観測する手段で、戻さないままの同じ context の再利用の裏付けとは読まない）。EMB-AT-07 の (c) を確かめたテストは facade の `TreeWalk` の engine のもので、scheduler の裏付けとして読まない。scheduler のほかの経路（Link フェーズの 2 地点〔`link_graph` の失敗の写し・Link フェーズの課金の `Err` の腕〕の開始前の `Cancelled`・`DeadlineExceeded` を含む。この 2 地点で本スライスが確かめたのは `LinkError` だけ）と scheduler の (c) は `phase1-emb-gate-rollback-mapped-terminals` の範囲」（Link フェーズの 2 地点の括弧は判断役が選択（PR #751）、Q1=A）。2 行とも、次を足す（判断役が選択（issue #750）、Q1=A と設計で守ること (1)・(3)・(4)）: 「scheduler の実行中の `Cancelled` のあとの frame clean（EMB-AT-07）と、module marker を含む 5 種の rollback（EMB-AT-08）は、`src/engine.rs` の単体テスト <テスト名> で、terminal のあと `Evaluator::reset_budget` で context の cancel token を新しいものに置き換えてから次の execution を回して確かめた。token の置き換えはテストの都合で、fuel・heap の台帳と counters も作り直す。同じ token のままの再利用の裏付けとしては読まない」。EMB-AT-07 の行には、次も足す（判断役が選択（PR #793）、レビュー 8ef843d の指摘 1 の Q1=B）: 「scheduler の `BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled` のあとの frame clean の local と handler（前の `try` の handler が次の未捕捉 error を捕まえない）は、`src/engine.rs` の単体テスト <テスト名> で、fuel・clock・token を戻したあと `try` の外に置いた別の execution の `secret_local` の参照が `RuntimeError`（`Name`）で返ることで確かめた。この probe は `trace` の裏付けとも、戻さないまま・同じ token のままの再利用（(a)）の裏付けとも読まない」。EMB-AT-07 の行には、次も足す（判断役が選択（PR #793）、審査 004f6de の引き継ぎの Q1=A）: 「scheduler の Link フェーズの課金の失敗の `LinkError` のあとの frame clean の local は fuel を戻す前の `binding` の読みで、handler は fuel を戻したあと `try` の外に置いた別の execution の `secret_local` の参照が `RuntimeError`（`Name`）で返ることで、`src/engine.rs` の単体テスト <テスト名> で確かめた。課金の失敗では文が走らないので、frame に入る前の terminal での観測で、実行中の frame の巻き戻しの裏付けではない。この probe は `trace` の裏付けとも (a) の裏付けとも読まない」。あわせて、main の `note` の「`fix-handle-execution-cancel-token` は scheduler の `Cancelled` のあとの再利用（execution-control の逸脱一覧の cancel token の行）の範囲」を次に書き換える: 「`fix-handle-execution-cancel-token` は scheduler の `Cancelled`（開始前と実行中）のあと、同じ token のままの同じ context の再利用（execution-control の逸脱一覧の cancel token の行）の範囲。そのスライスがあとから `done` になっても、同じ token のままの再利用を確かめるテストが行の `tests` に無いまま「満たした」に数えない。そのスライスの `done` のあと、そのテスト（HCT-AT-02 のテスト、または本スライスのテストに足す case）を `tests` に足してから数える」（50e71ff の小節 1574 行の条件。判断役が選択（PR #726）の Q2 の設計で守ること）。EMB-AT-07 の行の `note` の、本 PR で足した `fix-execution-budget-usage-fresh`・`fix-scheduler-deadline-per-execution` の文と、2 行の `note` の `placeholder-e10-scheduler-facade-unify`・`audit-handle-path-sink` の文（下の「本 PR で直す文書」）はそのまま残す。EMB-AT-08 の行の `note` には「scheduler の経路で完了済みの外部 I/O（stdout と filesystem の書き込み）が rollback のあとも残ることを <テスト名> で確かめた。audit への記録と最終 `Terminal` の 2 つの field は open のスライスの範囲」を足す。
- **本 PR で直す文書**（判断役が選択（issue #743）、Q2=A の反映）: [実行制御](execution-control.md) の逸脱一覧の scheduler の `ExecutionOutcome` の行に、`InternalFailure` の variant が無いことと、scheduler の `ExecutionContext`（`src/engine.rs:323-325`）が poison の状態を持たないことを名指しで足した。
- **本 PR で直す文書**（判断役が選択（issue #752）、Q1=A の反映）:
  - [実行制御](execution-control.md) の逸脱一覧に、scheduler が deadline を execution ごとに据え直さないことを名指しした行を足し、それを直す `fix-scheduler-deadline-per-execution` を `docs/slices.toml` に `todo`（`lineage = "phase1-emb-gate-rollback-scheduler"`）で足した。行とスライスのエントリには、据え直さないことと設計の時点で実行して確かめた outcome だけを書き、直し方（公開 API の形）は書かない（同じ判断の設計で守ること (4)）。
  - `docs/phase-gates.toml` の EMB-AT-07 の行の `open` に `fix-execution-budget-usage-fresh`・`fix-scheduler-deadline-per-execution` を足し、`note` に次を足した: 「`fix-execution-budget-usage-fresh` は scheduler の `BudgetExceeded`（と Link フェーズの課金の失敗の `LinkError`）のあと、`fix-scheduler-deadline-per-execution` は scheduler の `DeadlineExceeded` のあと、fuel・clock を戻さないままの同じ context の再利用の範囲。そのスライスが `done` になっても、戻さない再利用を確かめるテストが行の `tests` に無いまま「満たした」に数えない。`done` のあと、そのテストを `tests` に足してから数える」。EMB-AT-08 の行は変えない（戻したあとの観測は rollback の観測で、疑いの対象ではない）。
- **本 PR で直す文書**（判断役が選択（PR #793）、Q1=A の反映）:
  - `docs/slices.toml` に `placeholder-e10-scheduler-facade-unify`（`todo`、`lineage = "phase1-emb-gate-rollback-scheduler"`、order は placeholder の既定のすべてのスライスより後）を足した。
  - `docs/phase-gates.toml` の 2 行の `open` に `placeholder-e10-scheduler-facade-unify` を、EMB-AT-08 の行の `open` に `audit-handle-path-sink` を足し、`note` に「`done` のあと、表のその要素を scheduler の経路で確かめるテストを `tests` に足してから数える」条件を足した。足しても `open` が空でない行が増えるだけなので、「満たした」の数は変わらない（`満たした 4 / 全 13`）。
  - [実行制御](execution-control.md) の逸脱一覧の `PollResult::Terminal` の行に、最終 `Terminal` の `context_committed`・`host_effects_may_remain` に当たるものが無いことと、scheduler の `Engine` が VM の backend を選べないことを名指しで足した。
  - 判断役が選択（PR #793）の設計で守ること (1)・(2) の反映: 要素の表に stdout・filesystem 以外の外部効果の行を足し、`phase1-emb-gate-rollback-mapped-terminals` のエントリの直前のコメントと EMB-AT-08 の行の `note` に scheduler の経路のその種類を含むことを足した。`placeholder-e10-scheduler-facade-unify` のエントリの直前のコメントと 2 行の `note` に、E10 の設計で要素の表を 2 種類の探し方で数え直してから placeholder を `open` から外すことを足した。足しても `open` は変わらないので「満たした」の数は変わらない。
- **範囲外**:
  - テストが落ちたときの実装の直し。scheduler の cancel token の直し（`fix-handle-execution-cancel-token`）と、同じ token のままの `Cancelled` のあとの同じ context の再利用を確かめること（そのスライスの範囲。行の数え方の条件は実装範囲 5 の `note`）。scheduler に `InternalFailure` の variant と poison を足すこと（issue #743 の判断で採らなかった B）。
  - facade の `Engine` の case（`phase1-emb-gate-rollback`、done）。上の「確かめる terminal と観測」の最後の項目に挙げた後続のスライスの範囲。
  - nonterminal の handle の drop（§10 規則 2。EMB-AT-06 の行）。
  - scheduler の経路で、完了済みの外部 I/O の audit への記録（`audit-handle-path-sink`）、最終 `Terminal` の `context_committed`・`host_effects_may_remain` と tree/VM の一致（`placeholder-e10-scheduler-facade-unify`）を確かめること（要素の表。行の数え方の条件は 2 行の `note`）。
  - scheduler の `BudgetExceeded`・`DeadlineExceeded`・Link フェーズの課金の失敗の `LinkError` のあと、fuel・clock を戻さないままの同じ context の再利用を確かめること（`fix-execution-budget-usage-fresh`・`fix-scheduler-deadline-per-execution` の範囲。行の数え方の条件は EMB-AT-07 の `note`。判断役が選択（issue #752）、Q1=A）。
  - テストの都合で台帳・clock・token を戻し、その観測を要素に数える箇所の探し方（判断役が選択（issue #752）の設計で守ること (3)）: 本小節を `reset_step_budget`・`reset_budget`・`FakeClock::set`・「戻し」・「置き換え」・「テストの都合」の語で検索し、当たった箇所（実装範囲 2 の deadline・budget・実行中の `Cancelled`、実装範囲 4 の module marker の観測の 4 case、実装範囲 5 の `note`、ERS-AT-02・04）をすべて、(a) の裏付けと読まない文か、(b)・EMB-AT-08 の観測の手段とする文に揃えた。あわせて EMB-AT-07 の (a)・(b) と EMB-AT-08 の (a)〜(d) の各要素について、裏付けのテストが戻す操作を含むかを突き合わせた（(a) の裏付けは統合テストの `Completed`・`Exited`・`RuntimeError`・`link_graph` の失敗の `LinkError` だけで、どれも戻す操作を含まない）。探し方は本小節の文言の検索と要素ごとの突き合わせの 2 種類で、ほかの spec・`note`・テストのコメントに同じ形が残りうる。
  - 探し方の限界: terminal を作る地点は `src/engine.rs` を `ExecutionOutcome::`・`finish_terminal`・`SlicePoll::Terminal` で grep して読んだ。`src/engine.rs` の外（`src/eval.rs` の `run_slice` の中など）で error の kind が決まる経路は、`run_slice` の terminal の写し方（1059-1066 行）を通るものとして読んだだけで、kind ごとには探していない。既存テストは `tests/` と `src/engine.rs` を `her_at_`・`rolled_back`・`commit` の語で grep して探した。要素の表は 2 種類の探し方（§15・§10 の句の分け方と、`phase1-emb-gate-rollback` の小節の (a)〜(f)）で作ったが、句の分け方で拾えない要素は残りうる。E10 の設計で表を 2 種類の探し方で数え直す（判断役が選択（PR #793）の設計で守ること (2)。`placeholder-e10-scheduler-facade-unify` のエントリの直前のコメント）。
- **受入基準（phase1-emb-gate-rollback-scheduler）**:
  - **ERS-AT-01**（EMB-AT-07、統合テスト）: 実装範囲 1 のテストが通る。確かめ方: `cargo test --test engine_api emb_at_07_scheduler`。PR 本文に case（`Completed`・`Exited`・`RuntimeError`・`LinkError`）× 観測（`secret_local` が見えない・前の handler が捕まえない・trace に前の frame が現れない・次が `Completed`）の表を書き、`LinkError` の case は frame に入る前の terminal での観測であることを書く。
  - **ERS-AT-02**（EMB-AT-07、単体テスト）: 実装範囲 2 のテストが通る。確かめ方: `cargo test --lib engine::tests::emb_at_07_scheduler`。PR 本文に、deadline の case で clock を戻したこと、budget の case で fuel を戻す前に `secret_local` を読み、そのあと内部の `reset_step_budget` で fuel を戻したこと、実行中の `Cancelled` の case で cancel token を置き換える前に `secret_local` を読み、そのあと `reset_budget` で token を置き換えた（fuel・heap の台帳と counters も作り直した）ことと、cancel した時点の fuel（ループの途中であること）を書く。あわせて case（`BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled`）× 観測（terminal のあと `secret_local` が `binding` で無い・`try` の外の別の execution の probe が `RuntimeError`〔`Name`〕で返る〔local と handler：前の handler が捕まえない〕・その次の別の execution が `Completed`）の表を書き、probe が `trace` の裏付けではないことを表の下に書く（判断役が選択（PR #793）、レビュー 8ef843d の指摘 1 の Q1=B）。実行中の `Cancelled` の case を同じ token のままの再利用の裏付けとして書かない。deadline・budget の case の次の execution の `Completed` を、fuel・clock を戻さないままの再利用（EMB-AT-07 の (a)）の裏付けとして書かない（判断役が選択（issue #752）、Q1=A）。
  - **ERS-AT-03**（EMB-AT-08、統合テスト）: 実装範囲 3 のテストが通る。確かめ方: `cargo test --test engine_api emb_at_08_scheduler`。PR 本文に case（`Completed`・`Exited`・catch のあとの `Completed`・`Exited`・`RuntimeError`・`LinkError`〔`link_graph` の失敗〕）× 5 種の表と、(e) の case（`RuntimeError`・`Completed`）× 外部 I/O（stdout・filesystem の書き込み）が残ることの表を書く。
  - **ERS-AT-04**（EMB-AT-08、単体テスト）: 実装範囲 4 のテストが通る。確かめ方: `cargo test --lib engine::tests::emb_at_08_scheduler`。PR 本文に case（`BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled`・`LinkError`〔Link フェーズの課金の失敗〕）× 5 種の表を書く（実行中の `Cancelled` の module marker の欄は「token を置き換えたあとの再 import で観測」と書き、置き換えがテストの都合であることを表の下に書く）。実装 PR で、`src/eval.rs` の `finalize_session` の `rollback_submission` の呼び出しを一時的に外すと `BudgetExceeded`・`DeadlineExceeded` の case が落ちることを確かめ、結果を PR 本文に書く（外した変更は commit しない）。表の `LinkError`〔Link フェーズの課金の失敗〕の行には、5 種の欄とは別に、fuel を戻す前に `secret_local` が `binding` で無いことを読んだ EMB-AT-07 (b) の観測の欄（local）と、fuel を戻したあと `try` の外の別の execution の probe が `RuntimeError`〔`Name`〕で返った観測の欄（handler）を書き、それがこの execution の script の関数の local・前の handler が現れないことの、frame に入る前の terminal での観測で、実行中の frame の巻き戻しの裏付けでも `trace` の裏付けでもないことを表の下に書く（判断役が選択（PR #793）、レビュー ed32b4f の指摘 4 の Q1=A、審査 004f6de の引き継ぎの Q1=A）。
  - **ERS-AT-05**（gate の行）: `docs/phase-gates.toml` の 2 行が実装範囲 5 のとおりで、`cargo test --test phase_gates_contract -- --nocapture` が通り、Phase 1 の「満たした」の数が変わらない（設計時点は `満たした 4 / 全 13`）。確かめ方: 実装前後の出力を PR 本文に貼る。
- **想定の変更規模**: `src/` の production の差分は 0 行。`src/engine.rs` の `#[cfg(test)]` +250〜460 行（EMB-AT-07 の deadline・budget・実行中の `Cancelled` と、EMB-AT-08 の 4 case の単体テスト〔Link フェーズの課金の失敗の case の EMB-AT-07 (b) の観測を含む〕、in-memory の resolver）、`tests/engine_api.rs` +180〜340 行（EMB-AT-07 の 4 case と EMB-AT-08 の 6 case と (e) の 2 case）、`docs/phase-gates.toml` 2 行の書き換え。触る仕組みは scheduler の Engine API の transaction のテスト 1 つ、受入基準は 5 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。言語の挙動・課金・監査を変えない。
- **触る trust boundary と脅威**: 実行時の境界の挙動は変えない（production の差分 0）。テストで確かめるのは TM-020（context の再利用で前の execution の状態が次へ漏れる。scheduler の rollback と frame clean のテストを TM-AT-20 の context 部分に加える）である。scheduler の `LinkError` のあと 5 種と展開しかけた module marker が変わらないことも TM-020 の裏付けに加える。受入基準は増やさない。
- **設計時点の事実**（main 852ab6f。目覚めで読み直した。PR #756 の小節〔aa140cc〕の事実は main bdd2063・da3b2bf のもので、その後 `src/engine.rs` は `Engine::compile` の compile 専用の台帳〔compile-parse-budget〕と `link_graph` の `CompileOptions` の 1 行で 19〜20 行ずれ、`src/eval.rs`・`src/budget.rs` も変わった。下の行番号は 852ab6f のもの。一時的な単体テストで確かめた項目は 852ab6f で回し直した）:
  - scheduler の `ExecutionOutcome`（`src/engine.rs:591-604`）は `Completed`・`RuntimeError`・`LinkError`・`Cancelled`・`DeadlineExceeded` の 5 variant。`ExecutionContext`（323-325 行）の field は `evaluator` だけ。
  - terminal を作る地点（`src/engine.rs` を `ExecutionOutcome::`・`finish_terminal`・`SlicePoll::Terminal` で grep して読んだ）: `poll` の AdmissionQueued の cancel/deadline（717 行。`checkpoint_terminal` 892-899 行）、HostCallPending の cancel/deadline（748-751 行。`abort_session` のあと）、host call の結果の注入の失敗（772-775 行、`RuntimeError`）、`drive_one_slice` の terminal（849-857 行）。`drive_one_slice` の中は `link_graph` の失敗（1013 行。写し方は 1088-1095 行の `fail` と 1137 行以降の `link_failure_outcome` で、cancel・deadline は専用の outcome、それ以外は `LinkError`、REPL の入力は `RuntimeError`）、`begin_execution_from_graph` の失敗（1024-1041 行の `Err` の腕。cancel・deadline は専用の outcome、REPL の入力は `RuntimeError`、それ以外は phase で `LinkError`・`RuntimeError`）、`run_slice` の terminal（1054 行の `Completed`、1059-1066 行で cancel・deadline は専用の outcome、それ以外は `RuntimeError`）。同期 wrapper の `drive_to_outcome`（262-295 行）は outcome を `Result` へ写す。本スライスの「確かめる経路」はこのうち `drive_one_slice` の 3 地点（REPL の入力を除く）である。
  - 既存テストが見る範囲: `tests/engine_api.rs` の `her_prepared_context`・`her_assert_rolled_back`（4032-4053 行）と `src/engine.rs` の `FAILING`・`assert_rolled_back`（1328-1343 行）が見るのは binding の代入（`a`）・新規の `let`（`b`・`i`）・List の `push`（`xs`）だけで、`her_at_04_*`（4117 行〜）は `a`・`b`・`len(xs)` の commit と、`__no_such_module__` の Link 失敗のあとの `her_assert_rolled_back` の範囲を見る。本スライスの新しいテストは既存のテスト関数とヘルパを書き換えないので、既存テストの期待値は変わらない。
  - 直接読み: `binding`（`src/engine.rs:1331-1333`）は `context.evaluator.env.get` で、`env` は `pub(crate)`（`src/eval.rs:531`）。`Value::Fn` の `captured`・`id` は `src/value.rs:803-808`。module marker の `graph_expanded` は `Evaluator` の private field（`src/eval.rs:540`）で、`src/engine.rs` のテストから読む method は無い（`grep -n graph_expanded src/eval.rs`）。
  - fuel と deadline: `ExecutionContext::new()` は `Evaluator::new()`（`src/eval.rs:738`）の fuel 1,000,000。`create_execution`・`start` と `begin_execution_from_graph` は fuel も deadline も execution ごとに据え直さない（50e71ff の小節の「scheduler の terminal の写し方と fuel」「scheduler の deadline と `Exited`」の項目。読んだファイルは変わっていない）。`Evaluator::reset_step_budget`（`src/eval.rs:1161`）の呼び出し元は公開の `ExecutionContext::reset_step_budget`（`src/engine.rs:378-380`）だけ。
  - Link フェーズの課金の失敗（設計役が bdd2063 で一時的な単体テストを `src/engine.rs` に置いて回した。commit していない）: `BudgetConfig::for_legacy(20, 1_000_000)` の context で、1 回目の `let mark = 0` と `import "a.tsg"`（top-level が `mark = mark + 1`）は `Completed`（committed fuel 18）。2 回目の `mark = 100` と `import "b.tsg"`（top-level が `mark = mark + 10`）は、同じ context で `link_graph` を直接呼ぶと `Ok` で、`create_execution`＋`poll` は `LinkError`（`kind` が `StepLimit`、「ステップ上限に達しました (上限: 20)」）になった。そのあと `mark` は 1 のままで、`graph_expanded` は `a` だけだった（一時的に足した `#[cfg(test)]` の読み出しで見た。足したものは消した）。内部の `reset_step_budget()` のあと `import "b.tsg"` の execution は `Completed` で、`mark` が 11 になった（b の top-level が走った）。fuel を 40 以上にすると 2 回目は `Completed` だった。`BudgetConfig.max_import_count = 1` でも課金の失敗（`SourceLimit`）を作れたが、import の本数の累積は fuel と違い戻せないので、module marker を再 import で観測できる fuel の形を実装範囲 4 に選んだ。
  - `link_graph` の失敗の観測（50e71ff の小節の設計役が 7e315d2 で一時的な統合テストを回して確かめたもの。読んだファイルは変わっていない）: `let mark = 0` のあと、`mark = 100` と `import "ok.tsg"`・`import "missing.tsg"` の script は `LinkError`（error_type `import`）になり、`mark` は 0 のまま、次の execution の `import "ok.tsg"` で top-level が走った。
  - 実行中の `Cancelled` のあとの cancel token の置き換え（判断役が選択（issue #750）、Q1=A。設計役が bdd2063 で一時的な単体テストを `src/engine.rs` に置いて回した。commit していない）: `ExecutionContext::new()` に in-memory の resolver（`tests/support/counting_resolver.rs` と同じ形）を `set_capabilities` で grant し、1 回目の `let mark = 0` と `import "a.tsg"`（top-level が `mark = mark + 1`）を `Completed` にした（`mark` は 1）。2 回目の `mark = 100`、`import "b.tsg"`（top-level が `mark = mark + 10`）、関数 `work` の中の `let secret_local = n + 1` と `try` の本体の `while i < 200` のループ、`work(1)` の script を `create_execution`＋`poll`（`PollSlice { max_fuel: 16 }`）で回し、fuel が 122 に達した時点（yield 5 回。同じ script から import を除いてループを最後まで回すと 2,456）で `handle.cancellation_token().cancel()` を呼ぶと、outcome は `Cancelled` だった。そのあと `mark` は 1、`secret_local`・`i` は context の binding に無かった。token を置き換えないまま次の execution を回すと、`Engine::execute` は `Err`（`kind` が `Cancelled`）、`create_execution`＋`poll` は `Cancelled` だった（`src/engine.rs:1315-1318` のコメントのとおり）。`context.evaluator.reset_budget(context.evaluator.budget_config(), Arc::new(FakeClock::new()), CancellationToken::new())` のあと、`import "b.tsg"` の execution（`create_execution`＋`poll`）は `Completed` で、`mark` が 11 になった（b の top-level が走った。module marker は戻っていた）。続く `print(secret_local)` の execution は `RuntimeError`（`kind` が `Name`、「未定義の変数または関数: secret_local」）、その次の `let ok = 1` は `Completed` だった。`Evaluator::reset_budget`（`src/eval.rs:839-862`、`pub`）は `BudgetLedger::reset_config_with_token`（`src/budget.rs:1309-1315`。`*self = Self::new(config, cancellation)` で、token・config・fuel・heap の台帳と counters を作り直す）と `set_clock` を呼び、監査用の退避・host-call と yield の監査の counter と buffer・`host_effects_may_remain`・audit drain queue の計器を戻し、heap 台帳のハンドルを `Env` へ配り直す（845-861 行）。`graph_expanded`（`src/eval.rs:536-541`）と binding には触れない。`ExecutionContext::new()` の config は `BudgetConfig::for_legacy(1_000_000, 1_000_000)`（`src/eval.rs:738-740`）で、deadline は `ns: u64::MAX`（`src/budget.rs:451-456`）なので、渡した `FakeClock`（`now` は 0）は deadline の判定（`check_deadline`、1575 行〜）に掛からない。
  - fuel・clock を戻さないままの次の execution（判断役が選択（issue #752）、Q1=A の (3)。設計役が main da3b2bf で一時的な単体テストを `src/engine.rs` の `#[cfg(test)]` に置いて回した。commit していない。da3b2bf の `src/`・`tests/` は bdd2063 から変わっていない〔`git diff --stat bdd2063 da3b2bf -- src tests` が空〕）: `BudgetExceeded` は `her_at_01_*` と同じ `BudgetConfig::for_legacy(400, 1_000)` の context で、`while true` のループの script を `create_execution`＋`poll` で回すと `RuntimeError`（`kind` が `StepLimit`、committed fuel 400）だった。fuel を戻さないまま `let ok = 1` を `create_execution`＋`poll` で回すと `LinkError`（`kind` が `StepLimit`、「ステップ上限に達しました (上限: 400)」。Link フェーズの課金で落ちる）、`Engine::execute` は `Err`（同じ error）で、内部の `reset_step_budget()` のあとは `Completed` だった。`DeadlineExceeded` は `her_at_02_cancel_and_deadline_roll_back` と同じ `BudgetConfig::standard`＋`FakeClock` の context で、yield 2 回のあと `FakeClock::advance(31 秒)` で `DeadlineExceeded` にした。clock を戻さないまま `let ok = 1` を `create_execution`＋`poll` で回すと `DeadlineExceeded`、`Engine::execute` は `Err`（`kind` が `DeadlineExceeded`、「実行 deadline を超過しました」）で、`FakeClock::set(0)` のあとは `Completed` だった。どちらも審査の読み（戻さないと `Completed` に達しない）と同じだった。Link フェーズの課金の失敗のあとの戻さない再利用は回していない（fuel を使い切った台帳のまま次の Link の課金に入る点は `BudgetExceeded` と同じ仕組みだが、実行しては確かめていない）。
  - 852ab6f での回し直し（設計役が一時的な単体テストを `src/engine.rs` の `#[cfg(test)]` に置いて回した。commit していない）: 上の 3 項目（Link フェーズの課金の失敗・実行中の `Cancelled` のあとの token の置き換え・fuel と clock を戻さないままの次の execution）は同じ結果だった。Link フェーズの課金の失敗は 2 回目が `LinkError`（`StepLimit`、上限 20）で `mark` は 1、`reset_step_budget()` のあと `import "b.tsg"` は `Completed` で `mark` は 11。実行中の `Cancelled` は yield 5 回のあとの cancel で `Cancelled`（cancel の時点の committed fuel は 142。bdd2063 の 122 から変わったのは import の課金の差と読んだが、内訳は確かめていない）、`mark` は 1・`secret_local` は無く、token を置き換えないままの次は `Cancelled`、`reset_budget` で置き換えたあとの `import "b.tsg"` は `Completed` で `mark` は 11、`print(secret_local)` は `RuntimeError`（`Name`）、`let ok = 1` は `Completed`。戻さないままの次の execution は、`BudgetExceeded` のあとが `LinkError`（`StepLimit`、上限 400）、`DeadlineExceeded` のあとが `DeadlineExceeded`、`FakeClock::set(0)` のあとが `Completed` だった。
  - 完了済みの外部 I/O（目覚めの要素の表。設計役が 852ab6f で一時的な統合テストを `tests/` に置いて回した。commit していない）: crate root の `Engine` と `ExecutionContext::new()` に stdout の `Capture`（`tests/engine_api.rs` の `stdout_caps` と同じ形）を `set_capabilities` で grant し、`let a = 1` を `Completed` にしたあと、`a = 2`・`print("side")`・`nope` の script を `create_execution`＋`poll` で回すと `RuntimeError`（`Name`）で、stdout の buffer は `side\n` だった。続く probe（`a` が 1 でなければ未定義の名前で失敗する）は `Completed` で、binding は戻っていた。filesystem の書き込みは回していない（実装範囲 3 の「止まって返す」で受ける）。scheduler の `PollResult::Terminal`（`src/engine.rs:556-559`）は `outcome` と `usage` だけを持つ。`ExecutionOutcome` と `PollResult` に `context_committed`・`host_effects_may_remain` は無い（`grep -n "host_effects_may_remain\|context_committed" src/engine.rs` が空）。
  - gate の行: `docs/phase-gates.toml` の EMB-AT-07・08 の `open` は `phase1-emb-gate-rollback-scheduler`・`phase1-emb-gate-rollback-mapped-terminals`・`fix-run-audit-failure-outcome`・`fix-handle-execution-cancel-token`。`cargo test --test phase_gates_contract -- --nocapture` は `Phase 1: 満たした 4 / 全 13（残り 9。ID 未採番 6）`。本 PR で `open` に足したスライスを含め、本スライスが `open` から外れてもほかのスライスが残るので「満たした」の数は変わらない（本 PR の変更後も `満たした 4 / 全 13`）。
  - handler の probe（判断役が選択（PR #793）、レビュー 8ef843d の指摘 1 の Q1=Bの設計で守ること (4)）: `BudgetExceeded`・`DeadlineExceeded` のあと、fuel・clock を戻してから `try` の外に置いた別の execution の `secret_local` の参照（`print(secret_local)` 相当）が `RuntimeError`（`Name`）で返ることは、設計の時点で回していない（回したのは上の「fuel・clock を戻さないままの次の execution」と「852ab6f での回し直し」の `let ok = 1` の `Completed` だけ）。実行中の `Cancelled` は「852ab6f での回し直し」で回した（token の置き換えのあと `print(secret_local)` が `RuntimeError`〔`Name`〕、その次の `let ok = 1` が `Completed`）。作れない・観測できなければ実装役は止まって返す（実装範囲 2）。

### phase1-emb-gate-context-handle-not-send 実装スライス（Phase 1 の gate の EMB-AT-02 の行に、Context/Handle の `!Send`・`!Sync` を compile 時に確かめるテストを置く）

週次計画 #753 の P-3（「まだ無いスライス」のうち EMB-AT-02 の Context/Handle の `!Send`・`!Sync` の assertion。PM が分割で `todo` に切った）から設計した。
目標は §15 の EMB-AT-02「Compiled/Linkedは`Send+Sync`、Context/Handleは`!Send+!Sync`のcompile-time assertion」と、§9 の表（`ExecutionContext`・`ExecutionHandle` は Send・Sync とも no。`ExecutionContext` の `!Send + !Sync` は stable 契約）である。
`docs/phase-gates.toml` の EMB-AT-02 の行は `tests = []` で、`open` に本スライスと `fix-execution-request-send-sync` がある。
小節は判断の候補（下の Q1〜Q3）の推奨案（Q1=A・Q2=A・Q3=A）の形で書いた。判断役は推奨案どおり Q1=A・Q2=A・Q3=A を選んだ（判断役が選択（PR #794）。小節末尾の決定記録）。

- **受入 ID の原文の要素**（phase-gates-a の実装範囲 2 と同じく、原文を要素ごとに分ける）: (a) Compiled が `Send + Sync`、(b) Linked が `Send + Sync`、(c) Context が `!Send + !Sync`、(d) Handle が `!Send + !Sync`、(e) (a)〜(d) がどれも compile 時の assertion であること。§9 の表の `ExecutionRequest` の `Send + Sync` は原文に無いが、行の `open` の `fix-execution-request-send-sync` が受け持つ（本スライスの範囲外）。
- **どの型を Context/Handle とみなすか**（Q1=A の推奨の形）: E10 の前なので、crate root に公開された context は 2 つ、handle は 1 つある。scheduler の `tsumugi::ExecutionContext`（`src/engine.rs` の `ExecutionContext`）、facade の `tsumugi::EmbeddingContext`（`src/embedding.rs` の `ExecutionContext` の別名）、scheduler の `tsumugi::ExecutionHandle`（`src/engine.rs`。facade に handle は無い）。3 つともを (c)・(d) の対象にする。
- **実装範囲**:
  1. `tests/engine_api.rs` に結合テスト `emb_at_02_context_and_handle_are_not_send_nor_sync` を足す（Q2=A の推奨の形）。依存 crate を足さず、auto trait の曖昧さを使う static assertion（`T` が trait を実装すると `<T as AmbiguousIfImpl<_>>::some_item` の型推論が E0283 で曖昧になる形。`static_assertions` の `assert_not_impl_any!` と同じ仕組み）を、テスト関数の中の `macro_rules!` か補助の item で書き、上の 3 つの型それぞれについて `Send` と `Sync` の 6 つを確かめる。型は crate root の名前（`tsumugi::ExecutionContext`・`tsumugi::EmbeddingContext`・`tsumugi::ExecutionHandle<'static, 'static, 'static>`）で書き、内部の module の path を使わない。どれかの型が `Send` か `Sync` になると、テストの target が compile できず `cargo test` が落ちる。
  2. (a)・(b) は既存の単体テスト `src/embedding.rs::config_and_outcome_types_are_send_sync`（facade の `CompiledScript`〔crate root の `EmbeddingCompiledScript`〕と `LinkedScript` の `Send + Sync`）を使う。このテストは変えない。
  3. `docs/phase-gates.toml` の EMB-AT-02 の行: `tests` に `src/embedding.rs::config_and_outcome_types_are_send_sync` と `tests/engine_api.rs::emb_at_02_context_and_handle_are_not_send_nor_sync` を置く。`open` から本スライスを外し、`fix-execution-request-send-sync` は残す。Q3=A の推奨の形では `placeholder-e10-scheduler-facade-unify` を `open` に足す。`note` を「(a)・(b) は facade の `CompiledScript`（`EmbeddingCompiledScript`）・`LinkedScript` を config_and_outcome_types_are_send_sync が、(c)・(d) は crate root の `ExecutionContext`・`EmbeddingContext`・`ExecutionHandle` を emb_at_02_context_and_handle_are_not_send_nor_sync が、どちらも compile 時に確かめる。`ExecutionRequest` は Send・Sync でない（embedding-api の逸脱一覧の行、fix-execution-request-send-sync）。scheduler の `CompiledScript`（crate root の `CompiledScript`）は `!Send + !Sync` で（同じ逸脱一覧の行）、`placeholder-e10-scheduler-facade-unify`（分割したらその後続）が `done` になっても、統合後の Compiled の `Send + Sync` を確かめるテストが行の `tests` に無いまま「満たした」に数えない」の趣旨にする。
  4. 本書の逸脱一覧に、scheduler の `CompiledScript`（`src/engine.rs` の `CompiledScript`、crate root の `CompiledScript`）が `Send`・`Sync` でない行を足す（field の `program: Program` の `ast::Block = Rc<[Stmt]>`。§9 の表の `CompiledScript` は Send・Sync とも yes。facade の `CompiledScript` は満たす。延期先は E10〔`placeholder-e10-scheduler-facade-unify`〕。対象の節は §9・§15）。今の逸脱一覧の `ExecutionRequest` の行の「（`Engine`・`CompiledScript`・`LinkedScript` は満たす）」は facade の型のことなので、その括弧に「facade の」を足す（同じ行の他の文は変えない）。行の「今そうなっている」の根拠（field の型か、一時的なテストの結果）を PR 本文に残す（判断役が選択（PR #794）の設計で守ること (2)）。
- **範囲外**:
  - `ExecutionRequest` の `Send + Sync`（`fix-execution-request-send-sync`）。
  - scheduler の `CompiledScript` を `Send + Sync` にすること（AST の `Rc` を変える。E10 の統合で扱う。下の Q3）。
  - 既存のテスト `tests/engine_api.rs` の `handle_type_exists_and_is_usable` と `src/embedding.rs` の `execution_context_is_usable_single_threaded` の doc comment は `!Send`・`!Sync` を「示す」と書くが、assertion を持たない（下の「設計時点の事実」）。この 2 つは変えない（期待値も doc comment も）。
  - §9 の表の `CancellationToken`・`ExecutionWaker` の `Send + Sync`、`Clone` の列。原文の要素に無い。
  - E10 の統合後のテストの付け替え（E10 の設計で行う）。
- **受入基準（phase1-emb-gate-context-handle-not-send）**:
  - **ECH-AT-01**（Context/Handle の `!Send`・`!Sync`）: 実装範囲 1 のテストが通り、3 つの型 × `Send`・`Sync` の 6 つの assertion がある。確かめ方: `cargo test --test engine_api emb_at_02`。実装 PR で、同じ assertion を一時的に `Send + Sync` の型（`tsumugi::LinkedScript` など）に当てると E0283 で compile できないことを確かめ、結果を PR 本文に書く（当てた変更は commit しない）。
  - **ECH-AT-02**（gate の行）: `docs/phase-gates.toml` の EMB-AT-02 の行が実装範囲 3 のとおりで、`cargo test --test phase_gates_contract -- --nocapture` が通り、Phase 1 の「満たした」の数が変わらない（設計時点は `満たした 4 / 全 13`。`open` が残るため）。確かめ方: 実装前後の出力を PR 本文に貼り、要素 (a)〜(e) と確かめるテストの対応表を書く。
  - **ECH-AT-03**（逸脱一覧と既存テスト）: 実装範囲 4 の行が本書の逸脱一覧にあり、`src/` の production の差分が 0 行で、既存テストが期待値を変えずに通る（`cargo test`）。確かめ方: `git diff --numstat origin/main...HEAD -- src/` と `cargo test` の結果を PR 本文に貼る。
- **想定の変更規模**: `src/` の差分は 0 行。`tests/engine_api.rs` +20〜40 行、`docs/phase-gates.toml` 1 行の書き換え、本書の逸脱一覧 +1 行と 1 行の括弧の直し。触る仕組みは公開の型の auto trait の固定 1 つ、受入基準は 3 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **tree と VM**: 言語の挙動・課金・監査を変えず、確かめるのは型の性質で backend に依らない（facade の `EmbeddingContext` は `Backend` によらず同じ型）。§6.7 の差分テストには足さない。
- **触る trust boundary と脅威**: 該当なし。`src/` の production の差分が 0 で、実行時の境界（[脅威モデル](threat-model.md) §6 の B1〜B6）の挙動を変えない。確かめる性質（context と handle を作成 thread に留める）は、§9 の「同期 callback を暗黙 worker thread へ移さない」と、TM-007 の対策の「tree 実行 thread 要件」を型で支えるもので、ECH-AT-01 がそれを固定する。受入基準は増やさない。
- **設計時点の事実**（main 3d0ec4c で設計役がコードを読み、一時的な結合テストを回して確かめた。一時的なテストは commit していない）:
  - 公開の名前: `src/lib.rs:71-75` が `engine::{CompiledScript, Engine, ExecutionContext, ExecutionHandle, ExecutionRequest, …}` を crate root に出し、`src/lib.rs:133`・`141`・`142` が facade の `CompiledScript`・`ExecutionContext`・`ExecutionRequest` を `EmbeddingCompiledScript`・`EmbeddingContext`・`EmbeddingRequest` の別名で出す。facade（`src/embedding.rs`）に handle の型は無い（`pub struct ExecutionHandle` は `src/engine.rs:611` だけ）。
  - facade の `ExecutionContext`（`src/embedding.rs:2542`）は `_not_send: PhantomData<*const ()>`（2562 行）を持つ。scheduler の `ExecutionHandle`（`src/engine.rs:611`）も同じ marker（652-653 行）を持つ。scheduler の `ExecutionContext`（`src/engine.rs:323`）は marker を持たず、field の `evaluator: Evaluator` で `!Send`・`!Sync` になっている。
  - 一時的な結合テストで、crate root の型の `Send`・`Sync` を確かめた（固有 method と trait method の解決の差で bool を出す形）: `ExecutionContext`・`EmbeddingContext`・`ExecutionHandle<'static, 'static, 'static>`・`CompiledScript`（scheduler）・`EmbeddingRequest` は Send・Sync とも false。`EmbeddingCompiledScript`・`LinkedScript`・`ExecutionRequest`（scheduler）・`Engine`・`EmbeddingEngine` は Send・Sync とも true。
  - scheduler の `CompiledScript`（`src/engine.rs:305-312`）は `program: Program` を持ち、`src/ast.rs:16` の `pub type Block = std::rc::Rc<[Stmt]>` で `!Send`・`!Sync` になる。§9 の表の `CompiledScript`（Send・Sync とも yes）と食い違い、本書の逸脱一覧にこの行は無い（`ExecutionRequest` の行の括弧の「`CompiledScript` は満たす」は facade の型のこと。`src/embedding.rs:5124` の assertion が見るのは facade の `CompiledScript`）。この差を実装範囲 4 で逸脱一覧に足す。
  - 実装範囲 1 の形の assertion（`macro_rules!` で `AmbiguousIfImpl<()>` の blanket impl と `AmbiguousIfImpl<Invalid>` の `T: Send`〔`Sync`〕の impl を置く）を一時的な結合テストに置き、上の 3 つの型の 6 つが compile・通過し、同じ assertion を `tsumugi::LinkedScript` の `Send` に当てると `error[E0283]: type annotations needed` で compile できないことを確かめた。
  - 既存の assertion: `src/embedding.rs:5112-5126` の `config_and_outcome_types_are_send_sync` は `assert_send_sync::<T: Send + Sync>` で `Engine`・`EngineConfig`・`ExecutionOutcome`・`ExecutionError`・`HostError`・`SourceId`・`SourceHash`・`ExecutionId`・`EngineId`・`CompiledScript`・`LinkedScript`（どれも facade の module の型）を確かめ、`!Send`・`!Sync` の assertion は持たない。`tests/engine_api.rs:375-391` の `handle_type_exists_and_is_usable` は handle の method を呼ぶ関数を定義するだけで、`Send`・`Sync` を確かめない（doc comment は補助 trait の assertion を書くが、本体に無い）。`src/embedding.rs:5507-5517` の `execution_context_is_usable_single_threaded` は `engine_id` を比べるだけである。`!Send`・`!Sync` を確かめる既存のテストは、`tests/`・`src/` を `compile_fail`・`static_assertions`・`!Send`・`not_send` で grep して見つからなかった（`compile_fail` は `src/audit.rs` の Secret と `src/engine.rs` の EMB-AT-04 の borrow だけ）。探し方は文字列の grep 1 種類なので、別の書き方の assertion が残りうるが、あっても本スライスのテストと重なるだけで期待値は変わらない。
  - 期待値が変わりうる既存テスト: 無い。実装範囲 1 はテストを足すだけで、production の型を変えない。`tests/phase_gates_contract.rs` は EMB-AT-02 の行の `tests` の関数が実在することを確かめる（verification-release-operations §19.3 の 3）ので、実装範囲 3 の 2 つの関数名がファイルにあれば通る。Phase 1 の数は main 3d0ec4c で `満たした 4 / 全 13`（`cargo test --test phase_gates_contract -- --nocapture`）。
- **判断の候補**（設計 PR で判断役にかける。選ばれた内容はここへ決定記録として書く）:
  - Q1. E10 の前で context が 2 つあるとき、EMB-AT-02 の「Context/Handle」をどの公開の型とみなすか。推奨 A: crate root の 3 つ（`ExecutionContext`・`EmbeddingContext`・`ExecutionHandle`）すべて。
  - Q2. `!Send`・`!Sync` を compile 時にどう確かめるか。推奨 A: 依存を足さない auto trait の曖昧さの static assertion を `tests/engine_api.rs` の通常のテスト関数に置く。
  - Q3. §9 の表と食い違う scheduler の `CompiledScript` の `!Send`・`!Sync` を、EMB-AT-02 の行でどう扱うか。推奨 A: 逸脱一覧に行を足し、`placeholder-e10-scheduler-facade-unify` を行の `open` に置く。

- **決定記録（判断役が選択（PR #794）、Q1=A・Q2=A・Q3=A。判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/794#issuecomment-7851163080 、判断 https://github.com/kamonabe1927/Tsumugi/pull/794#issuecomment-7851208905 ）:**
  - **Q1=A**（crate root の `ExecutionContext`・`EmbeddingContext`・`ExecutionHandle` の 3 つすべてを確かめる）。理由: E10 の前は 2 つの context のどちらも §9 の表の `ExecutionContext` に当たる公開の型で、facade の context と scheduler の handle は `_not_send` marker を持つが、scheduler の context（`src/engine.rs:323-325`）は marker を持たず `!Send`・`!Sync` が `Evaluator` の中身しだいである。3 つとも固定する A だけが (c)・(d) を今の公開 API の全体で確かめ、production の差分は 0 のままで足すのは assertion の行だけである（[マニフェスト](manifesto.md) 原則 9・8、優先順位の表「再現可能な検証 ＞ 根拠のない性能・安全性の主張」）。採らなかったもの: B（facade の context と scheduler の handle だけ）は marker を持たず回帰しやすい scheduler の context を gate が拾わない（原則 9）。C（scheduler の 2 つだけ）は stable 契約の marker を持つ facade の context を固定しないまま行に書く（原則 9）。
  - **Q2=A**（依存 crate を足さない auto trait の曖昧さの static assertion を、`tests/engine_api.rs` の通常のテスト関数に置く）。理由: EMB-AT-02 の原文は compile-time assertion で、auto trait の有無は通常の compile で判定できる。型が `Send`／`Sync` になるとテストの target が compile できず `cargo test` が落ちるので失敗が直接に観測でき、gate の `tests` の `<path>::<関数名>` の形（[検証・リリース運用](verification-release-operations.md) §19.2）にそのまま載る。`src/embedding.rs:5112-5126` の `config_and_outcome_types_are_send_sync` と同じ置き方になる。E0283 で落ちることは設計役の一時的なテストの結果で、ECH-AT-01 が実装 PR で確かめ直す（原則 8・9）。採らなかったもの: B（`compile_fail` の doctest）は、PR #724 の Q2=A が borrow の拒否〔compile できないことそのものが要素〕で doctest しか手段が無かったのと事情が違い、6 つと対の doctest で量が増え、別の理由で compile できなくなっても通りうる逆向きの検査になる（原則 8・9）。C（`static_assertions` を足す）は assertion 1 つのために依存を足す（原則 8。`tests/engine_api.rs:377` のコメントの方針とも合わない）。
  - **Q3=A**（実装 PR で逸脱一覧に scheduler の `CompiledScript` の行を足し、`placeholder-e10-scheduler-facade-unify` を EMB-AT-02 の行の `open` に置き、`note` に数えない条件を書く）。理由: scheduler の `CompiledScript`（`src/engine.rs:305-312`）は `program: Program` を持ち、`src/ast.rs:16` の `Block = Rc<[Stmt]>` で §9 の表と食い違うが、`src/embedding.rs:5124` の assertion が見るのは facade の型だけで、逸脱一覧の `ExecutionRequest` の行の括弧もこの差を書いていない。A は差を逸脱一覧に記録し（[ドキュメント運用ガイド](documentation-guide.md)「ready の条件」6）、行を `open` と `note` の条件で数えられないままにする。PR #793 の Q1=A（今は確かめられない要素を E10 の placeholder に割り当て、`done` のあとテストを `tests` に足してから数える）と同じ形で、本スライスは `src/` の差分 0 のまま収まる（原則 8・9、[開発ループ手順書](loop-runbook.md) §14.1）。採らなかったもの: B（行の対象外と `note` に書くだけ）は、`fix-execution-request-send-sync` が `done` になった時点で (a) が「満たした」に数えられうる（原則 9）。C（scheduler の `CompiledScript` を `Send + Sync` にする fix を足す）は、§4.1 が AST を `Arc` にする案 B を却下した決定に触れるか、E10 の統合と同じ作業を先取りするかのどちらかで、重なる（原則 8、§4.1）。
  - **設計で守ること**（判断のとおり）: (1) Q3=A の `note` の条件（統合後の Compiled の `Send + Sync` を確かめるテストが行の `tests` に無いまま数えない）は、`placeholder-e10-scheduler-facade-unify` を分割したときの後続にも引き継ぐ形で書く（実装範囲 3 の「（分割したらその後続）」のまま）。(2) 実装 PR で scheduler の `CompiledScript` の `!Send`・`!Sync` を逸脱一覧に書くときは、「今そうなっている」の根拠（field の型か、一時的なテストの結果）を PR 本文に残す（実装範囲 4）。(3) 小節は Q1=A・Q2=A・Q3=A の形で書いてあるので、直したのはこの決定記録の追記と、冒頭の文と実装範囲 4 の (2) の追記だけである。

### phase1-emb-gate-rollback-scheduler-trace 実装スライス（scheduler の `Engine` の `BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled`・Link フェーズの課金の失敗の `LinkError` のあと、別の probe の未捕捉 error の `trace` に前の execution の frame が現れないことを確かめる）

`phase1-emb-gate-rollback-scheduler` の PR #793 の審査の引き継ぎ（https://github.com/kamonabe1927/Tsumugi/pull/793#issuecomment-7834174928 と https://github.com/kamonabe1927/Tsumugi/pull/793#issuecomment-7834652317 ）で足した後続のスライスである。範囲は判断役が選択（PR #793）、審査 a5a9d76 の引き継ぎの Q1=A と審査 004f6de の引き継ぎの Q2=A で決まった 4 つの case の `trace` の要素だけである（`phase1-emb-gate-rollback-scheduler` の小節の要素の表の、`trace` の 2 行）。
目標は §10 規則 3（terminal のあと frame を clean にする）と §15 EMB-AT-07 (b) の frame clean のうち、「次の error の trace に前の frame が現れない」である。local と handler の要素は `phase1-emb-gate-rollback-scheduler` の単体テストで確かめ済みで、本スライスは触らない。
本逸脱一覧の scheduler の `trace` の 2 行（`BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled` の行と、Link フェーズの課金の失敗の `LinkError` の行）を消すのが目的で、`docs/phase-gates.toml` の EMB-AT-07 の行の `open` から本スライスを外す。
小節は判断の候補（下の Q1）の推奨案（Q1=A）の形で書いた。判断役は推奨案どおり Q1=A を選んだ（判断役が選択（PR #797）。小節末尾の決定記録）。

- **確かめる case と観測**（どの API の・どの terminal を・どのテストで確かめるか）: scheduler の `Engine`（`src/engine.rs`、crate root の `Engine`）の `create_execution`＋`poll` の経路で、次の 4 つの case のあとに別の execution（`trace` の probe）を回す。
  1. `BudgetExceeded`（`RuntimeError` の `StepLimit` で観測。`src/engine.rs` の単体テスト `emb_at_07_scheduler_budget_frame_clean_and_reuse`）
  2. `DeadlineExceeded`（同 `emb_at_07_scheduler_deadline_frame_clean_and_reuse`）
  3. 実行中の `Cancelled`（同 `emb_at_07_scheduler_running_cancel_frame_clean_after_token_replacement`）
  4. Link フェーズの課金の失敗の `LinkError`（同 `emb_at_08_scheduler_link_charge_failure_rolls_back_all_language_state`）
  - `trace` の probe の形は、統合テスト `tests/engine_api.rs` の `emb_at_07_scheduler_frame_clean_and_reuse_after_terminal` の 4 回目の execution と同じにする: `try` の外で関数 `g` の中に `ZeroDivision` を起こす script（`fn g()\n  let z = 1 / 0\nend\ng()\n`）を `create_execution`＋`poll` で回し、outcome が `RuntimeError` で `kind` が `ZeroDivision` であること、error の `TsumugiError::Runtime` の `trace` の frame の名前に `g` が含まれ、前の execution の関数 `work` が含まれないことを assert する。続く別の execution が `Completed` に達することも assert する。
  - case 1〜3 では、前の execution が `work` の frame の中で terminal になったことを、次で裏付ける（probe が空の call trace で通るだけの観測にならないように）。case 1: terminal の `StepLimit` の error の `trace` に `work` が含まれることを、新しく assert する。case 2・3: 既存の `before_loop < at && at < full` の assert（`work` の中の `try` の本体のループの途中で止めたこと）。
  - case 4 では Link フェーズの課金で落ちて文が 1 つも走らず、`work` は呼ばれない。この case の `trace` の観測は frame に入る前の terminal での観測で、実行中の frame の巻き戻しの裏付けではない。テストのコメントと PR 本文にそう書く（判断役が選択（PR #793）、審査 004f6de の引き継ぎの判断の文と同じ読み方）。
- **実装範囲**:
  1. `src/engine.rs` の `#[cfg(test)] mod tests` に補助の関数（名前は `emb_assert_trace_probe` など、`emb_` で始める）を足し、上の `trace` の probe と、続く `Completed` の execution を置く。この補助の関数は `emb_assert_probe_then_completed` とは別の関数にし、既存の `emb_assert_probe_then_completed` の doc comment（handler の probe）と assert は変えない（判断役が選択（PR #797）の設計で守ること (1)。`trace` の裏付けは新しい補助の関数の `g` の probe だけで、`secret_local` の probe を `trace` の裏付けとして書かない PR #793 の判断はそのまま）。doc comment に「`trace` の要素の観測（probe の `trace` に `g` があり `work` が無い）で、fuel・clock・token を戻したあとの probe なので EMB-AT-07 の (a)（戻さないまま・同じ token のままの再利用）の裏付けではない」と書き、どの 4 つのテストから呼ぶかも名指しする（関数名に `trace` の語が無いぶん、doc comment から対応を読める形にする。同じ判断の設計で守ること (2)）。
  2. 上の 4 つの既存の単体テストそれぞれで、既存の `emb_assert_probe_then_completed` の呼び出しのあとにこの補助の関数を呼ぶ（Q1=A の推奨の形。テストの関数名と既存の assert は変えない）。case 1 では terminal の `StepLimit` の error の `trace` に `work` が含まれる assert を、既存の `kind` の assert の隣に足す。case 4 では、probe の前にもう一度 fuel を戻す必要があれば内部の `reset_step_budget()` を使い、テストの都合であることをテストのコメントに書く（設計の時点では戻さずに通った。「設計時点の事実」）。
  3. `docs/phase-gates.toml` の EMB-AT-07 の行: `open` から `phase1-emb-gate-rollback-scheduler-trace` を外す。`tests` は変えない（4 つのテストはすでに行の `tests` にある。Q1=A）。`note` の「`phase1-emb-gate-rollback-scheduler-trace` は、…」から「…その probe を `trace` の裏付けとして読まない。」までの文を、「scheduler の `BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled`・Link フェーズの課金の失敗の `LinkError` のあとの frame clean の `trace`（別の probe の未捕捉 error の trace に前の execution の関数の frame が現れない）は、`src/engine.rs` の単体テスト emb_at_07_scheduler_budget_frame_clean_and_reuse・emb_at_07_scheduler_deadline_frame_clean_and_reuse・emb_at_07_scheduler_running_cancel_frame_clean_after_token_replacement・emb_at_08_scheduler_link_charge_failure_rolls_back_all_language_state で、fuel・clock・token を戻したあとの別の execution の `g` の `ZeroDivision` の `trace` に `g` があり `work` が無いことを assert して確かめた。Link フェーズの課金の失敗では文が走らないので、frame に入る前の terminal での観測である。この probe は (a) の裏付けとは読まない」の趣旨の文に置き換える（4 つの関数名と assert した中身を名指しする。判断役が選択（PR #797）の設計で守ること (2)・(3)）。ほかの文（local と handler の文、ほかの `open` のスライスの文）は変えない。
  4. 本書の逸脱一覧の scheduler の `trace` の 2 行（「…あとの frame clean（§10 規則 3、§15 EMB-AT-07 (b)）のうち、別の probe の `try` の外の未捕捉 error の `trace` に…」の行と、「…Link フェーズの課金の失敗の `LinkError`…のうち、`trace`…を確かめるテストが無い」の行）を消す。2 つ目の行にある local と handler の記述は、`phase1-emb-gate-rollback-scheduler` で確かめ済みの記録で、逸脱ではないので行ごと消してよい。
  5. `docs/slices.toml` の本スライスを `done` にし、`impl_pr` を書く。
- **範囲外**:
  - テストが落ちたときの production の直し。probe の `trace` に `work` が現れたら、推測で直さず実装役は止まって返す（設計の時点では 4 case とも現れなかった。「設計時点の事実」）。
  - local と handler の要素（`phase1-emb-gate-rollback-scheduler`、done）。facade の `Engine` の case（`phase1-emb-gate-rollback`、done）。統合テストの 4 case（`Completed`・`Exited`・`RuntimeError`・`link_graph` の失敗の `LinkError`）の `trace`（既存の統合テストで確かめ済み）。
  - fuel・clock・token を戻さないままの同じ context の再利用（`fix-execution-budget-usage-fresh`・`fix-scheduler-deadline-per-execution`・`fix-handle-execution-cancel-token`。EMB-AT-07 の `note` の条件はそのまま）。
  - 写像を通って到達する terminal（Link フェーズの 2 地点の開始前の `Cancelled`・`DeadlineExceeded` を含む）の `trace`（`phase1-emb-gate-rollback-mapped-terminals`）。開始前の `Cancelled` も同じ。
  - VM の経路。scheduler の `Engine` は tree だけで、VM の backend を選べない（`placeholder-e10-scheduler-facade-unify`）。
  - 探し方の限界: scheduler の経路の `trace` を見るテストは、`src/engine.rs` と `tests/engine_api.rs` を `trace` の語で grep して探した（1 種類）。`trace` を別の名前（`TraceFrame` を直接読むなど）で見るテストがほかにあっても、この探し方では拾えない。
- **受入基準（phase1-emb-gate-rollback-scheduler-trace）**:
  - **ERT-AT-01**（case 1〜3）: 実装範囲 1・2 のとおり、`BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled` の 3 つの単体テストに `trace` の probe があり、通る。case 1 は terminal の `StepLimit` の error の `trace` に `work` が含まれることも assert する。確かめ方: `cargo test --lib engine::tests::emb_at_07_scheduler`。PR 本文に case × 観測（probe の `kind`・`trace` に `g` がある・`work` が無い・続く `Completed`、case 1 の terminal の `trace` に `work` がある）の表を書く。
  - **ERT-AT-02**（case 4）: Link フェーズの課金の失敗の単体テストに `trace` の probe があり、通る。テストのコメントと PR 本文に、frame に入る前の terminal での観測で実行中の frame の巻き戻しの裏付けではないことが書かれている。確かめ方: `cargo test --lib engine::tests::emb_at_08_scheduler_link_charge_failure`。
  - **ERT-AT-03**（gate の行・逸脱一覧・既存テスト）: 実装範囲 3・4・5 のとおりで、`src/` の production の差分が 0 行、既存テストが期待値を変えずに通り（`cargo test`）、`cargo test --test phase_gates_contract -- --nocapture` が通って Phase 1 の数が変わらない（設計時点は `満たした 4 / 全 13`。EMB-AT-07 の `open` にほかのスライスが残るため）。確かめ方: `git diff --numstat origin/main...HEAD -- src/` と、実装前後の `phase_gates_contract` の出力を PR 本文に貼る。
- **想定の変更規模**: `src/` の production の差分は 0 行。`src/engine.rs` の `#[cfg(test)]` +30〜60 行（補助の関数 1 つと、4 つのテストの呼び出しと case 1 の assert）、`docs/phase-gates.toml` 2 行の書き換え、本書の逸脱一覧 −2 行、`docs/slices.toml` 数行。触る仕組みは scheduler の経路の EMB-AT-07 のテスト 1 つ、受入基準は 3 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **tree と VM**: 言語の挙動・課金・監査を変えない。scheduler の `Engine` は tree だけなので、§6.7 の差分テストには足さない（VM の経路は `placeholder-e10-scheduler-facade-unify`）。
- **触る trust boundary と脅威**: 該当なし。`src/` の production の差分が 0 で、[脅威モデル](threat-model.md) §6 の B1〜B6 の挙動を変えない。確かめる性質（前の execution の call trace が次の execution の error に漏れない）は、error の文言に前の execution の関数名が現れないことで、B6（エラー文言）の情報の漏れに近いが、本スライスは既存の挙動をテストで固定するだけで受入基準は増やさない（ERT-AT-01・02 がその固定）。
- **設計時点の事実**（main f87f88d で設計役がコードを読み、`emb_assert_probe_then_completed` に一時的に `trace` の probe と続く `Completed` を足して 4 つのテストを回して確かめた。一時的な変更は commit していない）:
  - call trace は binding と別の状態で、`src/eval.rs:533` の `call_stack: Vec<TraceFrame>`。関数の呼び出しで `src/eval.rs:4799` が push し、runtime error には `attach_trace`（`src/eval.rs:3541-3545`）と、budget の停止の error の `control_stop_to_error` のあと（`src/eval.rs:1152-1156`）で `call_stack` の写しが付く。`abort_session`（`src/eval.rs:1766-1801`）は、`driver: Some(_)` の `FrameKind::Call` の frame を `base_depth` まで pop するときに `call_stack` を pop する。
  - main の `src/engine.rs` に `trace` の語は無い（`grep -n trace src/engine.rs` が 0 件）。`tests/engine_api.rs` で scheduler の経路の `trace` を見るのは `emb_at_07_scheduler_frame_clean_and_reuse_after_terminal`（`tests/engine_api.rs:4583`。4 回目の execution の probe が `g` を含み `work` を含まないことを assert する）だけで、case は `Completed`・`Exited`・`RuntimeError`・`link_graph` の失敗の `LinkError` の 4 つ。
  - 4 つの単体テストは `src/engine.rs:1894-1915`（deadline）・`1918-1943`（budget）・`1946-1970`（実行中の `Cancelled`）・`2151-2200`（Link フェーズの課金の失敗）にあり、どれも最後に `emb_assert_probe_then_completed`（`src/engine.rs:1791-1806`。`let probe = secret_local` が `Name` の `RuntimeError`、`let ok = 1` が `Completed`）を呼ぶ。`emb_work`（`src/engine.rs:1763-1767`）の関数の名前は `work` で、`try` の本体のループは `work` の中にある。
  - 一時的な変更で 4 つのテストを回した結果（`cargo test --lib emb_at_0 -- --nocapture`）: 4 case とも probe の outcome は `RuntimeError { kind: ZeroDivision, trace: [TraceFrame { name: "g", line: 4 }] }` で、`work` は含まれず、続く `let ok2 = 1` は `Completed` だった。committed の fuel は case 1〜3 で probe の前 11・後 33、case 4 で前 196・後 218 で、case 4 の上限（`EMB08_SETUP` を回し終えた fuel）の中で `reset_step_budget()` をもう一度呼ばずに通った。同じ run で、既存の 12 のテスト（`emb_at_0` で絞ったもの）はすべて通った。
  - case 1 の terminal の error は `Runtime { line: 5, message: "ステップ上限に達しました (上限: 400)", kind: StepLimit, trace: [TraceFrame { name: "work", line: 13 }] }` だった（同じ一時的な変更で `eprintln!` して確かめた）。terminal の時点で `work` の frame が call trace にあり、そのあとの probe の `trace` に `work` が無いことが巻き戻しの観測になる。
  - Link フェーズの課金の失敗は `src/engine.rs:1024-1041` の `Err` の腕で `LinkError` に写され、文は走らない（`emb_at_08_scheduler_link_charge_failure_rolls_back_all_language_state` は `link_graph` が `Ok` で落ちるのが課金であることを assert する）。
  - 期待値が変わりうる既存テスト: 無い。実装範囲 2 は既存の 4 つのテストの末尾に execution と assert を足すだけで、既存の assert と、`emb_assert_probe_then_completed` を使うほかのテスト（この 4 つだけ。`grep -n emb_assert_probe_then_completed src/engine.rs`）の期待値を変えない。`tests/phase_gates_contract.rs` は EMB-AT-07 の行の `tests` の関数の実在を確かめるだけで、関数名は変わらない。Phase 1 の数は main f87f88d で `満たした 4 / 全 13`（`cargo test --test phase_gates_contract -- --nocapture`）。
- **判断の候補**（設計 PR で判断役にかける。選ばれた内容はここへ決定記録として書く）:
  - Q1. `trace` の probe を既存の 4 つの単体テストに足すか、新しいテスト関数にするか（EMB-AT-07 の `note` の「`done` のあと、そのテストを `tests` に足してから数える」の読み方を含む）。推奨 A: 既存の 4 つのテストに足し、行の `tests` は変えず、`note` の文を「確かめた」の文に置き換える。

- **決定記録（判断役が選択（PR #797）、Q1=A。判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/797#issuecomment-7856435627 、判断 https://github.com/kamonabe1927/Tsumugi/pull/797#issuecomment-7856486679 ）:**
  - **Q1=A**（`trace` の probe を既存の 4 つの単体テストの末尾に補助の関数で足し、行の `tests` は変えず、`note` の本スライスの文を「この 4 つのテストで `trace` を確かめた」の文に置き換え、`open` から本スライスを外す）。理由: A・B ともマニフェストの原則と「目指さないもの」に反せず、優先順位の表でも差が付かないので、spec の既存の決定との一貫性・変更の小ささ（原則 8）・検証のしやすさ（原則 9）で比べた。`note` の条件（`trace` を確かめるテストが `tests` に無いまま数えない）は判断役の決定（PR #793）を写した文で、守っているのは「`trace` を確かめるテストが `tests` に無いまま数える」ことである。4 つの関数はすでに行の `tests` にあり、それが `trace` を assert するようになれば条件は成り立つ（`tests/phase_gates_contract.rs` が見るのは `tests` の関数の実在と `open` の空だけで、A でも B でも機械の数え方は同じ）。観測の強さも変わらない: `src/eval.rs` の `call_stack` は evaluator の生成時（753 行）に空で作られ、呼び出しの push（4799 行）と unwind・`abort_session` の pop（3517・1782 行）でしか変わらず、execution の開始で空にする箇所は無いので、前の execution の `work` の frame が残っていれば、あいだに関数を呼ばない `emb_assert_probe_then_completed` の 2 つの execution を挟んでも `g` の `trace` に現れる。既存の統合テスト `emb_at_07_scheduler_frame_clean_and_reuse_after_terminal` も `secret_local` の probe のあとに `g` の `trace` の probe を置く同じ形である。terminal を作る段取り（fuel の上限合わせ・FakeClock・token の差し替え・`before_loop < at && at < full` の assert）は 4 つのテストにすでにあり、A はそれを複製せず、同じ terminal の local・handler・`trace` の 3 要素を 1 つのテストで読める。採らなかった B（case ごとに新しいテスト関数を足し `tests` に足す）は、`note` を字どおりに満たし対応が関数名で読める利点はあるが、段取りを 4 つ複製し（+120〜200 行の見込み）、複製した段取りが元とずれると同じ位置で止まった terminal かを別に確かめることになり、検証の強さは増えない。
  - **設計で守ること**（判断のとおり）: (1) `trace` の probe は `emb_assert_probe_then_completed` とは別の補助の関数にし、既存の関数の doc comment（handler の probe）と assert は変えない。`secret_local` の probe を `trace` の裏付けとして書かない PR #793 の判断はそのまま残り、`trace` の裏付けは新しい補助の関数の `g` の probe だけである（実装範囲 1）。(2) `note` の置き換えの文は、4 つのテストの関数名を名指しし、何を assert したか（probe の `trace` に `g` があり `work` が無い）を書く。関数名に `trace` の語が無いぶん、`note` と補助の関数の doc comment から対応を読める形にする（実装範囲 1・3）。(3) case 4 は frame に入る前の terminal での観測で実行中の frame の巻き戻しの裏付けではないこと、fuel・clock・token を戻したあとの probe で EMB-AT-07 の (a) の裏付けではないことを、`note`・テストのコメント・PR 本文に書く（確かめる case と観測、実装範囲 1〜3）。(4) 「設計時点の事実」の一時的な変更の結果（4 case とも `trace` が `g` だけ）は設計役の記録で、判断役は回していない。実装で `work` が現れたら、範囲外のとおり推測で直さず止まって返す。
  - 小節は Q1=A の形で書いてあるので、直したのは冒頭の文・実装範囲 1・3 の追記とこの決定記録だけである。

### phase1-emb-gate-rollback-scheduler-io 実装スライス（scheduler の `Engine` の `BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled`・`Exited`・catch のあとの `Completed`・`Exited` のあと、完了済みの外部 I/O〔stdout・filesystem の書き込み〕が残ることを確かめる）

`phase1-emb-gate-rollback-scheduler` の PR #793 の審査 05cc890 の引き継ぎ（https://github.com/kamonabe1927/Tsumugi/pull/793#issuecomment-7834911617 ）で足した後続のスライスである。範囲は判断役が選択（PR #793、審査 05cc890 の引き継ぎの Q1=A・Q2=A、https://github.com/kamonabe1927/Tsumugi/pull/793#issuecomment-7844992973 ）で決まった、`phase1-emb-gate-rollback-scheduler` の小節の要素の表の「EMB-AT-08 (e) 完了済みの外部 I/O（stdout と filesystem の書き込み）が残ること: `BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled`・`Exited`・catch のあとの `Completed`・`Exited`（と、`LinkError` の 2 case で terminal の前に外部 I/O が起きうるかの確認）」の 1 行だけである。
目標は §10 規則 6 の前半（完了済みの外部 I/O は rollback で戻さない）と §15 EMB-AT-08 の「完了済み外部I/Oは戻さず」のうち、stdout と filesystem の書き込みの部分である。audit への記録（`audit-handle-path-sink`）、最終 `Terminal` の `context_committed`・`host_effects_may_remain` と tree/VM の一致（`placeholder-e10-scheduler-facade-unify`）、stdout・filesystem 以外の外部効果（`phase1-emb-gate-rollback-mapped-terminals`）は本スライスで触らない（同じ要素の表のほかの行）。
本書の逸脱一覧の「EMB-AT-08 (e) の完了済みの外部 I/O」の行を消すのが目的で、`docs/phase-gates.toml` の EMB-AT-08 の行の `open` から本スライスを外す。
小節は判断の候補（下の Q1・Q2）の推奨案（Q1=A・Q2=A）の形で書いた。判断役は推奨案どおり Q1=A・Q2=A を選んだ（判断役が選択（PR #798）。小節末尾の決定記録）。

- **確かめる case と観測**（どの API の・どの terminal を・どのテストで確かめるか）: scheduler の `Engine`（`src/engine.rs`、crate root の `Engine`）の `create_execution`＋`poll` の経路で、5 種の書き換えの前に `print("side")` と `write_file("@data/w.txt", "w")` を置いた 2 回目の execution を回し、terminal のあと stdout の buffer に `side` が残り、書いた file が残る（内容が `w`）ことを assert する。
  1. `Exited`・catch のあとの `Completed`・catch のあとの `Exited`（commit）: 統合テスト `tests/engine_api.rs` の `emb_at_08_scheduler_terminals_commit_or_roll_back_all_language_state`。今の `RuntimeError`・`Completed` の 2 case と同じ assert を、この 3 case にも広げる。
  2. `BudgetExceeded`（`RuntimeError` の `StepLimit` で観測）・`DeadlineExceeded`・実行中の `Cancelled`（rollback）: `src/engine.rs` の単体テスト `emb_at_08_scheduler_budget_rolls_back_all_language_state`・`emb_at_08_scheduler_deadline_rolls_back_all_language_state`・`emb_at_08_scheduler_running_cancel_rolls_back_all_language_state`。`DeadlineExceeded`・実行中の `Cancelled` は、関数・`try`・ループの内側（ループの途中）で止めたこと（既存の `before_loop < at && at < full` の assert）で、`print`・`write_file` が terminal より前に完了したことを裏付ける。`BudgetExceeded` は 2 回目の文の先頭の `print`・`write_file` が終わったあとのループで fuel を使い切る。この case で `print`・`write_file` が terminal の前に完了したことの裏付けは stdout と file の観測そのものだけで、止めた位置の assert は無い。`note`・テストのコメントにそのとおり書き、`DeadlineExceeded`・実行中の `Cancelled`（ループの途中の assert がある）と同じ強さとして書かない（判断役が選択（PR #798）の設計で守ること Q1 (3)）。
  3. `LinkError` の 2 case（`link_graph` の失敗と、Link フェーズの課金の失敗）: terminal の前に外部 I/O は起きない（文が 1 つも走らない。「設計時点の事実」）。同じ `print`・`write_file` を置いた 2 回目のあと、stdout の buffer が空で file が無いことを assert する（Q2=A）。`link_graph` の失敗は統合テストの `LinkError` の case、Link フェーズの課金の失敗は単体テスト `emb_at_08_scheduler_link_charge_failure_rolls_back_all_language_state`。この 2 case は「完了済みの外部 I/O が残る」の裏付けではなく、「terminal の前に完了した外部 I/O が無い」ことの観測である（テストのコメントと `note` にそう書く）。`note`・テストのコメントの文はこの 2 つの落とし方での観測（script の文が走らず、stdout の buffer が空で `w.txt` が無い）に限り、「`LinkError` の前に外部効果は起きない」と一般化しない。`link_graph` の失敗では `missing.tsg` が無いと分かるまでに host の module resolver が呼ばれており（Link の中の host 呼び出し）、それは本スライスの範囲（stdout・filesystem の書き込み）の外で、stdout・filesystem 以外の外部効果は `phase1-emb-gate-rollback-mapped-terminals` の範囲のまま（判断役が選択（PR #798）の設計で守ること Q2 (1)・(3)）。
  - 4 種・module marker の rollback/commit の既存の assert はそのままにする。外部 I/O の観測は、それらの assert と同じ execution の上で行う（同じ terminal の (d) と (e) を 1 つのテストで読める形）。
- **実装範囲**:
  1. `tests/engine_api.rs` の `emb_at_08_scheduler_terminals_commit_or_roll_back_all_language_state`（`EmbGateRig` はすでに stdout の `Capture` と `@data` の filesystem の grant を持つ）: `effects` の `match` をやめ、6 つの case すべての 2 回目に `print("side")` と `write_file` を置く。`LinkError` 以外の 5 case では今の assert（stdout が `b\nside\n`、`w.txt` が `w`）を行い、`LinkError` の case では stdout が空で `w.txt` が無いことを assert する。doc comment の「(e) `RuntimeError`・`Completed` の 2 case では」を、6 つの case の観測に合わせて書き換える。テストの関数名は変えない。
  2. `src/engine.rs` の `#[cfg(test)] mod tests` に補助の関数（名前は `emb08_grant_effects` など、`emb` で始める）を足す: `grant_modules` と同じ module `a`・`b` の resolver に、stdout の `Capture`（`crate::capability::Output` を実装する test 用の型。`tests/engine_api.rs` の `EmbGateCapture` と同じ形）と、一時 dir を `@data` に Read + Write + Create で grant した filesystem（`EmbGateRig::new` と同じ形。dir 名は test ごとに別にする）を 1 つの `CapabilitySet` にまとめて `set_capabilities` で渡し、stdout の buffer と dir を返す。既存の `grant_modules` と、それを使うほかのテストは変えない。
  3. 上の 4 つの単体テストで、2 回目の context の grant を `emb08_grant_effects` にし、2 回目の text の先頭（`EMB08_MUTATE` の前）に `print("side")\nwrite_file("@data/w.txt", "w")\n` を置き、既存の 4 種の直接読みの assert の隣で外部 I/O を assert する（case 2 は残る、case 4 は空で無い）。`emb08_stop_fuel`（`DeadlineExceeded`・実行中の `Cancelled` の止める位置）は、同じ text（`print`・`write_file` を含む）で測るように直し、そのために中の context の grant も `emb08_grant_effects` にする（止める位置が `print`・`write_file` のぶんずれないように）。`BudgetExceeded`・Link フェーズの課金の失敗の上限（`setup_fuel + 400`・`setup_fuel`）は 1 回目の fuel で決まるので変えない（設計の時点ではそのままで terminal が変わらなかった。「設計時点の事実」）。terminal が変わる・観測できなければ、推測で直さず実装役は止まって返す。
  4. `docs/phase-gates.toml` の EMB-AT-08 の行: `open` から `phase1-emb-gate-rollback-scheduler-io` を外す。`tests` は変えない（統合テストと 4 つの単体テストはすでに行の `tests` にある。Q1=A）。`note` の「scheduler の経路で完了済みの外部 I/O（stdout と filesystem の書き込み）が rollback のあとも残ることを emb_at_08_scheduler_terminals_commit_or_roll_back_all_language_state（`RuntimeError`・`Completed` の 2 case）で確かめた。」を、「scheduler の経路で完了済みの外部 I/O（stdout と filesystem の書き込み）が terminal のあとも残ることを、`Completed`・`Exited`・catch のあとの `Completed`・`Exited`・`RuntimeError` は emb_at_08_scheduler_terminals_commit_or_roll_back_all_language_state で、`BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled` は emb_at_08_scheduler_budget_rolls_back_all_language_state・emb_at_08_scheduler_deadline_rolls_back_all_language_state・emb_at_08_scheduler_running_cancel_rolls_back_all_language_state で、stdout の buffer の `side` と `@data` の file の中身を assert して確かめた。`BudgetExceeded` の terminal の前に完了したことの裏付けは stdout と file の観測だけで、止めた位置の assert は無い。`LinkError` の 2 case（`link_graph` の失敗・Link フェーズの課金の失敗）では文が走らず、terminal の前に完了した外部 I/O（stdout・filesystem の書き込み）が無い（stdout が空で file が無い）ことを emb_at_08_scheduler_terminals_commit_or_roll_back_all_language_state・emb_at_08_scheduler_link_charge_failure_rolls_back_all_language_state で観測した。この 2 case は「残る」の裏付けではなく、この 2 つの落とし方での観測に限る。」の趣旨の文に置き換える（5 つのテストの関数名と assert の中身〔stdout の `side`、`@data` の file の中身〕を名指しする。関数名に外部 I/O の語が無いぶん、`note` とテストの doc comment から対応を読める形にする。判断役が選択（PR #798）の設計で守ること Q1 (4)）。続けて、`phase1-emb-gate-rollback-scheduler-io` の数える条件の文（「`phase1-emb-gate-rollback-scheduler-io` は、…そのスライスの設計で確かめる。」）を消す（条件の「テストを `tests` に足してから数える」は、上の関数がすでに `tests` にあり外部 I/O を assert するようになったことで満たされる。Q1=A）。ほかの文（audit・最終 `Terminal` の 2 つの field・stdout・filesystem 以外の外部効果・ほかの `open` のスライスの文）は変えない。
  5. 本書の逸脱一覧の「EMB-AT-08 (e) の完了済みの外部 I/O」の行（「…§15 EMB-AT-08 (e) の「完了済みの外部 I/O（stdout・filesystem の書き込み）は rollback のあとも残る」…を、rollback の terminal のうち `BudgetExceeded`・…で確かめるテストが無い」の行）を消す。
  6. `docs/slices.toml` の本スライスを `done` にし、`impl_pr` を書く。
- **範囲外**:
  - テストが落ちたときの production の直し。外部 I/O が残らない・`LinkError` の case で外部 I/O が起きたら、推測で直さず実装役は止まって返す（設計の時点ではどの case も期待どおりだった。「設計時点の事実」）。
  - 完了済みの外部 I/O の audit への記録（`audit-handle-path-sink`）、最終 `Terminal` の `context_committed`・`host_effects_may_remain` と tree/VM の一致（`placeholder-e10-scheduler-facade-unify`）、stdout・filesystem 以外の外部効果と写像を通って到達する terminal（Link フェーズの 2 地点の開始前の `Cancelled`・`DeadlineExceeded`、開始前の `Cancelled` を含む。`phase1-emb-gate-rollback-mapped-terminals`）。EMB-AT-08 の `note` のそれらの条件はそのまま。
  - fuel・clock・token を戻さないままの同じ context の再利用（`fix-execution-budget-usage-fresh`・`fix-scheduler-deadline-per-execution`・`fix-handle-execution-cancel-token`）。本スライスの観測は terminal の直後の stdout の buffer と file の読みで、次の execution を回さない。
  - facade の `Engine` の case（`phase1-emb-gate-rollback`、done）。VM の経路（scheduler の `Engine` は tree だけ。`placeholder-e10-scheduler-facade-unify`）。
  - `write_file` 以外の filesystem の書き込み（`append_file` など）。§10 規則 6 の「filesystem の書き込み」は `write_file` 1 つで代表させる（facade の `phase1-emb-gate-rollback` と同じ）。
  - 探し方の限界: scheduler の経路で外部 I/O を見るテストは、`src/engine.rs` と `tests/engine_api.rs` を `side`・`write_file`・`take_stdout` の語で grep して探した（1 種類）。別の形（別の文言の `print`、別の adapter）で外部 I/O を見るテストがほかにあっても、この探し方では拾えない。
- **受入基準（phase1-emb-gate-rollback-scheduler-io）**:
  - **ERI-AT-01**（統合テスト、commit の 3 case と `link_graph` の失敗）: 実装範囲 1 のとおり、`emb_at_08_scheduler_terminals_commit_or_roll_back_all_language_state` の 6 つの case すべての 2 回目に `print`・`write_file` があり、`LinkError` 以外の 5 case で stdout の `side` と file の `w` が残り、`LinkError` で stdout が空・file が無いことを assert して通る。確かめ方: `cargo test --test engine_api emb_at_08_scheduler`。PR 本文に case × 観測（stdout・file）の表を書く。
  - **ERI-AT-02**（単体テスト、rollback の 3 case と Link フェーズの課金の失敗）: 実装範囲 2・3 のとおり、4 つの単体テストに外部 I/O の assert があり、`BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled` で stdout の `side` と file の `w` が残り、Link フェーズの課金の失敗で stdout が空・file が無いことを assert して通る。`DeadlineExceeded`・実行中の `Cancelled` の `before_loop < at && at < full` の assert が、`print`・`write_file` を含む text で測った位置で通る。確かめ方: `cargo test --lib engine::tests::emb_at_08_scheduler`。PR 本文に case × 観測の表を書く。
  - **ERI-AT-03**（gate の行・逸脱一覧・既存テスト）: 実装範囲 4・5・6 のとおりで、`src/` の production の差分が 0 行、既存テストが期待値を変えずに通り（`cargo test`）、`cargo test --test phase_gates_contract -- --nocapture` が通って Phase 1 の数が変わらない（設計時点は `満たした 4 / 全 13`。EMB-AT-08 の `open` にほかのスライスが残るため）。確かめ方: `git diff --numstat origin/main...HEAD -- src/` と、実装前後の `phase_gates_contract` の出力を PR 本文に貼る。
- **想定の変更規模**: `src/` の production の差分は 0 行。`src/engine.rs` の `#[cfg(test)]` +40〜80 行（補助の関数と test 用の stdout の型、4 つのテストと `emb08_stop_fuel` の text と assert）、`tests/engine_api.rs` +5〜15 行（`effects` と `LinkError` の case の assert、doc comment）、`docs/phase-gates.toml` 2 行の書き換え、本書の逸脱一覧 −1 行、`docs/slices.toml` 数行。触る仕組みは scheduler の経路の EMB-AT-08 (e) のテスト 1 つ、受入基準は 3 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **tree と VM**: 言語の挙動・課金・監査を変えない。scheduler の `Engine` は tree だけなので、§6.7 の差分テストには足さない（VM の経路は `placeholder-e10-scheduler-facade-unify`）。
- **触る trust boundary と脅威**: 該当なし。`src/` の production の差分が 0 で、[脅威モデル](threat-model.md) §6 の B1〜B6 の挙動を変えない。テストは B2（capability dispatcher）を通る stdout と filesystem の grant を使うが、grant を作るのはテストの中だけで、認可の判定は変えない。
- **設計時点の事実**（main 565c6c4 で設計役がコードを読み、一時的な変更でテストを回して確かめた。一時的な変更は commit していない）:
  - 統合テスト `emb_at_08_scheduler_terminals_commit_or_roll_back_all_language_state`（`tests/engine_api.rs:4759`）は、`effects`（`tests/engine_api.rs:4786-4791`）を `Completed`・`RuntimeError` の 2 case だけに置き、`second_stdout`（4818 行）のあと、その 2 case で stdout が `b\nside\n`、`w.txt` が `w` であることを assert する。`EmbGateRig::new`（`tests/engine_api.rs:4480-4537`）は module resolver・`ProcessExit`・stdout の `EmbGateCapture`・一時 dir を `@data` に Read + Write + Create で grant した filesystem を 1 つの `CapabilitySet` で渡す。
  - 4 つの単体テストは `src/engine.rs:2046`（budget）・`2083`（deadline）・`2123`（実行中の `Cancelled`）・`2152`（Link フェーズの課金の失敗）にあり、どれも `grant_modules`（`src/engine.rs:1745-1759`。module resolver だけの grant）を使い、2 回目の text は `format!("{EMB08_MUTATE}{}", emb_work(EMB_LOOPS))` である。`src/engine.rs` の `#[cfg(test)]` に `Output` を実装する型は無い（`grep -n "impl .*Output for" src/engine.rs` が 0 件）。止める位置は `emb08_stop_fuel`（`src/engine.rs:2104`）が、`grant_modules` の context で `emb_work(loops)` を使った text で測る。
  - 一時的な変更 1（統合テスト）: `effects` を 6 つの case すべてに置き、`LinkError` 以外で今の assert を行って回した（`cargo test --test engine_api emb_at_08_scheduler -- --nocapture`）。結果: `Completed`・`Exited`・`CaughtCompleted`・`CaughtExited`・`RuntimeError` の 5 case とも stdout が `"b\nside\n"`、`w.txt` が `"w"` だった。`LinkError`（`link_graph` の失敗）は stdout が `""` で、`w.txt` は無かった（`NotFound`）。テストは通り、既存の module marker・4 種の probe・`y` の assert の期待値は変わらなかった。
  - 一時的な変更 2（単体テスト）: 4 つの単体テストの 2 回目の context に、module resolver・stdout の capture・一時 dir の `@data` の filesystem を grant し、2 回目の text の先頭に `print("side")\nwrite_file("@data/w.txt", "w")\n` を置いて回した（`cargo test --lib emb_at_08_scheduler -- --nocapture`。`emb08_stop_fuel` の text は変えなかった）。結果: budget・deadline・実行中の `Cancelled` は stdout が `"side\n"`、`w.txt` が `"w"`、Link フェーズの課金の失敗は stdout が `""`、`w.txt` は無かった。4 つとも terminal の kind（`StepLimit` の `RuntimeError`・`DeadlineExceeded`・`Cancelled`・`StepLimit` の `LinkError`）と 4 種・module marker の既存の assert は変わらず通った。`emb08_stop_fuel` を `print`・`write_file` のぶん直していない状態でも `before_loop < at && at < full` は通ったが、実装範囲 3 では同じ text で測るように直す（ずれに頼らない）。
  - Link フェーズの課金の失敗は `src/engine.rs:1024-1041` の `Err` の腕で `LinkError` に写され、文は走らない（`phase1-emb-gate-rollback-scheduler-trace` の小節の「設計時点の事実」）。`link_graph` の失敗も Link で落ちて文と module の top-level が走らない（上の一時的な変更 1 で、module `b` の top-level の `print("b")` も stdout に出なかった）。
  - 期待値が変わりうる既存テスト: 無い。実装範囲 1・3 は既存の 5 つのテストに外部 I/O の文と assert を足すだけで、既存の assert の期待値を変えない（上の 2 つの一時的な変更で確かめた）。`grant_modules` を使うほかのテストは変えない。`tests/phase_gates_contract.rs` は EMB-AT-08 の行の `tests` の関数の実在と `open` の空を確かめるだけで、関数名は変わらない。Phase 1 の数は main 565c6c4 で `満たした 4 / 全 13`（`cargo test --test phase_gates_contract -- --nocapture`）。
- **判断の候補**（設計 PR で判断役にかける。選ばれた内容はここへ決定記録として書く）:
  - Q1. 外部 I/O の観測を既存の 5 つのテスト（統合テスト 1・単体テスト 4）に足すか、case ごとの新しいテスト関数にするか（EMB-AT-08 の `note` の「`done` のあと、そのテストを `tests` に足してから数える」の読み方を含む）。推奨 A: 既存のテストに足し、行の `tests` は変えず、`note` の本スライスの文を「確かめた」の文に置き換える（`phase1-emb-gate-rollback-scheduler-trace` の判断 PR #797 の Q1=A と同じ形）。
  - Q2. `LinkError` の 2 case（terminal の前に外部 I/O が起きうるかの確認）をどう記録するか。推奨 A: 同じ `print`・`write_file` を置き、stdout が空で file が無いことをテストで assert し、`note` に「完了した外部 I/O が無いことの観測」と書く。

- **決定記録（判断役が選択（PR #798）、Q1=A・Q2=A。判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/798#issuecomment-7860146482 、判断 https://github.com/kamonabe1927/Tsumugi/pull/798#issuecomment-7860171697 ）:**
  - **Q1=A**（外部 I/O の観測を既存の 5 つのテストの 2 回目に `print`・`write_file` を置いて足し、行の `tests` は変えず、`note` の本スライスの文を関数名と assert の中身を名指しした「確かめた」の文に置き換え、`open` から本スライスを外す）。理由: A・B ともマニフェストの原則と「目指さないもの」に反せず、優先順位の表でも差が付かないので、spec の既存の決定との一貫性・変更の小ささ（原則 8）・検証のしやすさ（原則 9）で比べた。EMB-AT-08 の `note` の条件は判断役の決定（PR #793、審査 05cc890 の引き継ぎの Q1=A）を写した文で、守っているのは「外部 I/O を確かめるテストが `tests` に無いまま数える」ことである。5 つの関数はすでに行の `tests` にあり、その関数が外部 I/O を assert するようになれば条件は成り立つ。`phase1-emb-gate-rollback-scheduler-trace` の判断（PR #797 の Q1=A）と同じ読み方で、同じ行の同じ形の条件を 2 通りに読まない。統合テストは `effects` の `match` を全 case に広げるだけで確かめ済みの 2 case と同じ形になり（`EmbGateRig::new` はすでに stdout と `@data` の filesystem を grant する）、単体テスト 4 つは terminal を作る段取りをすでに持つ。A はそれを複製せず、同じ terminal の上で 4 種・module marker の rollback（(d)）と外部 I/O（(e)）を対比として読める。採らなかった B（case ごとに新しいテスト関数を足し `tests` に足す）は、`note` を字どおりに満たし対応が関数名で読める利点はあるが、段取りを複製し（+150〜250 行の見込み）、複製が元とずれると (d) と (e) を確かめた terminal が同じ位置で止まったものかを別に確かめることになり、検証の強さは増えない。PR #797 の Q1=A と逆の読み方になり、同じ行の `note` の読み方が割れる。
  - **Q2=A**（`LinkError` の 2 case にも同じ `print`・`write_file` を置き、stdout が空で file が無いことをテストで assert し、`note` に「文が走らず、terminal の前に完了した外部 I/O〔stdout・filesystem の書き込み〕が無いことの観測」で「残る」の裏付けではないと書く）。理由: 原則 9（再現可能なテストで裏付ける）と優先順位の表の「再現可能な検証 > 根拠のない性能・安全性の主張」。判断役は main の `src/engine.rs` の Link の失敗の `Err` の腕（1024〜1041 行）が 1 slice ぶんの実行に入る前に `SlicePoll::Terminal` を返すことを読んで確かめた。今の main の統合テストは `LinkError` の case に `effects` を置かず 2 回目の stdout も assert していないので、A ではじめてこの確認がテストに残る。採らなかった B（テストを足さず設計時点の事実として書くだけ）は、確認を commit していない一時的な変更の結果（設計役の記録）だけで閉じて `note` の未検証の印を消すことになり、原則 9 と優先順位の表に反しうる（判断役はマニフェストに反しうる選択肢として外した）。将来 Link の前に文が走る形に変わっても検出されない。
  - **設計で守ること**（判断のとおり）:
    - Q1 (1): 単体テストの grant は新しい補助の関数（`emb08_grant_effects` など）にし、既存の `grant_modules` とそれを使うほかのテストは変えない（実装範囲 2）。
    - Q1 (2): `emb08_stop_fuel` は `print`・`write_file` を含む同じ text・同じ grant で測る（ずれに頼らない。実装範囲 3）。
    - Q1 (3): `BudgetExceeded` の case で `print`・`write_file` が terminal の前に完了したことの裏付けは stdout と file の観測そのものだけで、止めた位置の assert は無い。`note`・テストのコメントにそのとおり書き、`DeadlineExceeded`・実行中の `Cancelled` と同じ強さとして書かない（確かめる case と観測 2、実装範囲 4）。
    - Q1 (4): `note` の置き換えの文は 5 つの関数名と assert の中身（stdout の `side`、`@data` の file の中身）を名指しし、`note` とテストの doc comment から対応を読める形にする（実装範囲 4）。
    - Q1 (5)・Q2 (2): 「設計時点の事実」の一時的な変更の結果（統合テストの `LinkError` の case で module `b` の top-level の `print("b")` も出ないことを含む）は設計役の記録で、判断役は回していない。実装で terminal が変わる・外部 I/O が残らない・`LinkError` の case で stdout に何か出る・file ができるときは、範囲外のとおり推測で直さず止まって返す。
    - Q2 (1): `note`・テストのコメントの文はこの 2 つの落とし方での観測（script の文が走らず、stdout の buffer が空で `w.txt` が無い）に限り、「`LinkError` の前に外部効果は起きない」と一般化しない。`link_graph` の失敗では Link の中で host の module resolver が呼ばれており、それは本スライスの範囲の外で、stdout・filesystem 以外の外部効果は `phase1-emb-gate-rollback-mapped-terminals` の範囲のまま（確かめる case と観測 3）。
    - Q2 (3): この 2 case を「完了済みの外部 I/O が残る」の裏付けに数えない（確かめる case と観測 3）。
  - 小節は Q1=A・Q2=A の形で書いてあるので、直したのは冒頭の文・確かめる case と観測 2・3・実装範囲 4 の追記とこの決定記録だけである。

### placeholder-rev-025 実装スライス（1 つの source が返す構文エラーの件数と、1 件の文言の長さに上限を置く）

> 状態: **ready**（本小節は設計時点の記録）。進捗は [`slices.toml`](slices.toml) の `placeholder-rev-025` を正とする。[詳細レビュー報告書](../semantic-review/Tsumugi-detailed-review-20260907.md) の REV-025（parse diagnostic件数の無上限）から設計した。判断の候補 Q1〜Q3 を設計 PR #895 に出し、判断役が Q1〜Q3 = A を選択した（PR #895）。下の実装範囲・受入基準はその形で書いてある。理由は下の「決定記録」に書く。

- **設計時点の事実**（main `a17681d`。計測は `src/` が同じ release ビルドの CLI で行い、入力は commit していない）:
  1. `Parser::parse`（`src/parser.rs:91-111`）は、文の error を `errors` に積み（99 行）、`synchronize`（116 行）で次の文へ進んで EOF まで続ける。`parse_block` も、block の中の `import` と関数の外の `return` を 1 件ずつ積んで続ける（587・595 行）。積む場所はこの 3 か所だけで、件数の上限は無い（`errors.push` を `src/parser.rs` で探した）。
  2. source の長さは lex の前に確かめる（compile-parse-budget。既定の `max_single_source_bytes` は 2 MiB、`src/budget.rs:428`）。parse が失敗すると AST node の課金には進まない（`src/embedding.rs` の `compile_with_ledger`、1273 行から）。つまり、報告書が挙げた `max_source_bytes` は済んでいて、token の数は source の長さで、AST node の数は fuel で抑えられている。件数と文言の長さだけが残っている。
  3. 2 MiB の source を CLI に渡した結果:

     | source | 診断 | stderr |
     |---|---|---|
     | `)` と改行の繰り返し | 1,048,576 件 | 約 52 MB（最大 RSS 約 369 MB） |
     | `break ` の繰り返し（1 行） | 349,524 件 | 約 20 MB |
     | `if` の中の `return` の繰り返し | 299,590 件 | 約 19 MB |
     | `let` のあとに、`+` を並べた式を持つ f-string 1 個 | 1 件 | 約 71 MB |
     | `let` のあとに、U+200B を並べた文字列 1 個 | 1 件 | 約 5.6 MB |
     | 9 を並べた整数リテラル | 1 件 | 約 2.1 MB |

     `--vm` でも 1 行目は同じ件数、同じ source を import した module でも同じ件数が `LinkError::InvalidModule` の診断として出る。
  4. 件数が増えると時間も source の長さに比例しなくなる。`a[` と改行の繰り返しでは、文ごとに対応する `]` を EOF まで探すので（`is_index_assign_stmt`、`src/parser.rs`）、10,000・20,000・40,000 行で 0.06・0.25・0.96 秒と、行数が 2 倍で約 4 倍になった。この探索が EOF まで届く文は `]` が無いので必ず構文エラーになる。
  5. 文言が長くなるのは、token を `{:?}` で埋め込む箇所、f-string の中の error を包む箇所、lexer の `Token::Error` の文言（`src/lexer.rs:153・158`。数字の並びをそのまま含む）をそのまま使う箇所である（`src/parser.rs` の `format!` と `Token::Error` を読んで確かめた）。
  6. production で `Parser` を使うのは、facade の compile（`src/embedding.rs:1286`）、import した module の parse（同 1758）、scheduler の compile（`src/engine.rs:143`）、REPL の EOF の診断（`src/main.rs:792`）と、compile・link で一度成功した source の再 parse（run の `src/embedding.rs:4164`、CLI の VM 経路が使う `expand_for_repl` の同 1021、保持した module の `src/module.rs:98`）である（`Parser::new` を `src/` で探し、`#[cfg(test)]` の中を除いた）。ほかに、f-string の中の式を読む子の `Parser` がある（`src/parser.rs:1037`）。上限を `Parser` に置けば全部に当たる。
  7. 同じ位置で止まり続ける回復は無い。文の先頭のキーワードで始まる文は必ずそのキーワードを消費し、それ以外の token は `synchronize` が消費する（`parse_stmt_inner` の各分岐を読んで確かめた。block の深い所は既存の `parse_import_at_max_block_depth_makes_progress` が見ている）。
  8. facade は、文言に「ネストが深すぎます」を含む error を `AstDepth` に分類する（`compile_diagnostic_from`、`src/embedding.rs:5059`）。文言には source の文字列が入るので、`let x "ネストが深すぎます"` の error も `AstDepth` になる。逸脱一覧に行は無い。
  9. 既存テストで、構文エラーが 100 件を超えるか、文言が 1,024 byte を超えるものは 2 種類ある（`Parser::parse` が記録を残すようにした一時的な変更で `cargo test --all-features` を流して探した。この変更は commit していない。落ちたのは、一時的な変更のコードそのものを検出した `core_has_no_direct_ambient_os_access` と `lib_has_no_unwrap_or_expect_outside_allowlist` の 2 件だけ）。
     - `tests/depth_boundary.rs` の `dbt_at_01_block_nesting_boundary_tree_and_vm`: 深さ 257 の `if` で 255 件（深さの error が 1 件目、残りは余った `end`）。見るのは exit 1 と、深さの文言が stderr に含まれることなので、先頭の 100 件を残せば期待値は変わらない。
     - `tests/numeric_mix_and_fstring_coverage.rs` の入れ子の f-string: 1 件で最大 12,542 byte。段ごとに `f-string内の式のパースに失敗: N行目: ` が前に付き、原因の「ネストが深すぎます」は末尾にある。`nested_fstring_beyond_limit_is_rejected` は stderr にこの原因が含まれることを見るので、末尾を切るだけの形では落ち、`AstDepth` の分類（事実 8）も失われる。実装範囲 4 の f-string の扱いはこのためである。
- **実装範囲**（`src/parser.rs`・`src/limits.rs`・`src/embedding.rs`。`Parser::parse` の型は変えない）:
  1. **件数**: 1 回の parse が返す構文エラーは先頭から 100 件までとする。101 件目が起きたらそれは積まず、代わりに打ち切りの印を 1 件足して、残りの source を読まずに終わる。返るのは最大 101 件である。ちょうど 100 件なら印は付かない。印は通常の `TsumugiError::Parse` で、行は 101 件目の error の行、文言は `構文エラーが多すぎます (上限: 100)` とする。
  2. **積む場所**: 事実 1 の 3 か所を 1 つの関数に集める。`parse_block` は打ち切りになったら `Err` で抜け、`parse` のループは打ち切りの印があれば終わる。
  3. **分類**: `CompileDiagnosticCode` に `TooManyDiagnostics`（field なし）を足す。facade は、文言が印の文言と完全に一致する error をこれに写す。ほかの構文エラーの文言は固定の前置きを持つので、source の中身で印を騙ることはできない。
  4. **文言の長さ**: 構文エラー 1 件の文言は 1,024 byte までとする。超えるときは、末尾の `…` を含めて 1,024 byte 以下になる最も長い文字境界で切る。事実 5 の箇所はどれも、上限に届いたら書くのをやめる 1 つの整形の関数を通す（71 MB の文字列を作ってから切る形にしない）。f-string の中の error を包むときは、前置きを付けると 1,024 byte を超えるなら前置きを付けず、内側の文言をそのまま使う（原因が切れて消えないようにする。事実 9）。1,024 byte 以下の文言は 1 byte も変えない。
  5. **置き場所**: 2 つの上限は `src/limits.rs` の定数とし、host・CLI・環境変数の設定の入口は作らない。
- **範囲外（逸脱）:**
  - lexer が作る token の列のメモリ（事実 3 の f-string の例では、文言のほかに token の列も大きい）。source の長さの上限で抑えられている。
  - REPL の継続判定が溜める入力の長さと lex（`fix-cli-input-budget`）、REPL の EOF の診断を Engine API に移すこと（`fix-cli-repl-compile-diagnostics`）。
  - 診断の文言に入る source の断片の redaction。長さは抑えるが、中身は隠さない。
  - 事実 8 の分類の誤り。文言でなく構造で分類する形にするには error の型を変える必要があるので、本スライスでは直さず、done にする実装 PR で逸脱一覧に行を足す。
  - 事実 4 の探索そのもの。打ち切りで 101 回までになるが、1 回の探索の長さは変わらない。
- **目標の章:** §4 の `CompileDiagnosticCode` と、構文エラーの件数・文言の長さの段落、[言語仕様](language-spec.md)「エラーメッセージ」は、判断の反映の commit で直した。実装されるまでの差は、両方の文書の逸脱一覧に行を足した。
- **done にする実装 PR で直す文書:** 本書と言語仕様の逸脱一覧から、本スライスの行を消す。本書の逸脱一覧に事実 8 の行を足す。ロードマップの REV-025 を ✅ にし、owning spec を本書にする。
- **想定の変更規模:** `src/` 80〜150 行、テスト 150〜250 行。触る仕組みは parser の error の記録 1 つ、受入基準は 5 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。parser は tree と VM が共有するので、1 つの変更が両方に当たる。課金・会計版・監査の event は変えない。
- **触る trust boundary と脅威:** B1（lexer/parser/linker）。[脅威モデル](threat-model.md) §10 の TM-006（巨大な入力によるメモリの枯渇）と TM-018（大量の出力）に、構文エラーの経路の上限を足す。確かめるのは PDL-AT-01〜03。
- **受入基準:**
  - **PDL-AT-01（件数の境界）:** 構文エラーが 99・100 件の source はその件数がそのまま返り、101 件の source と 2 MiB の `)` と改行の繰り返しは、100 件と印の計 101 件になる。印の行は 101 件目の error の行である。facade の compile（code は `TooManyDiagnostics`）、scheduler の compile、import した module の `LinkError::InvalidModule` で確かめる。
  - **PDL-AT-02（block の中と 1 行の繰り返し）:** `if` の中の `return` と `import` の繰り返し、`break ` を 1 行に並べた source、`a[` と改行の繰り返しも、同じ 101 件で終わる。印のあとの source を読まないことは、101 件目のあとに別の種類の構文エラーを置いても結果が変わらないことで確かめる。
  - **PDL-AT-03（文言の長さ）:** 事実 3 の下の 3 つの source と、入れ子の f-string の中の error で、どの文言も 1,024 byte 以下の正しい UTF-8 で、token の埋め込みで切ったものは `…` で終わる。ちょうど 1,024 byte の文言は切らず、1,025 byte の文言は切る。300 段の入れ子の f-string の error は、原因の「ネストが深すぎます」を含み、code は `AstDepth` のままである。印と同じ文言を文字列リテラルに書いた source の error は `TooManyDiagnostics` にならない。
  - **PDL-AT-04（CLI と両 engine）:** 101 件の source を file と stdin で渡すと、tree の stderr は 101 行になり、`--vm` の stderr は先頭の experimental の警告 1 行（`WARN_VM_EXPERIMENTAL`、`src/cli_capability.rs`。既存の CVW-AT-01 が固定）を除いて tree と一致し、どちらも exit 1 で終わる。REPL では、1 つの入力の compile の失敗と EOF の診断が同じ上限に従う。`TreeWalk` と `VmExperimental` の engine で `CompileErrors` が一致する（`tests/vm_parity.rs`）。
  - **PDL-AT-05（変えない範囲）:** 既存テストの期待値を変えずに `cargo test` が通る（事実 9 の 2 種類を含む）。100 件以下で、文言が 1,024 byte 以下の構文エラーは、件数・順・行・文言・code が変わらない。
- **受入基準どうしの両立:** PDL-AT-01〜04 が変えるのは、101 件以上か 1,024 byte を超える場合だけで、PDL-AT-05 の範囲と重ならない。
- **決定記録（判断役が選択（PR #895）。Q1=A・Q2=A・Q3=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/895#issuecomment-8267785056 、決定 https://github.com/kamonabe1927/Tsumugi/pull/895#issuecomment-8267828321 。
  - **Q1 = A**（101 件目で parse をやめ、100 件と `TooManyDiagnostics` 1 件を返す）: 理由: 件数・出力に加えて parse の仕事そのものが止まるのはこの案だけで、事実 4 の 2 乗の探索も 101 回までになる（[マニフェスト](manifesto.md) 原則 1、優先順位の表「制御可能な最悪時負荷」）。打ち切りは code で見分けられ、ちょうど 100 件なら印が付かない（原則 6・7）。採らなかった案: B（EOF まで parse を続けて省いた件数を返す）は、2 乗の時間が残る（原則 1 に反しうる）。C（黙って 100 件で切る）は、ちょうど 100 件なのか打ち切ったのかを見分けられない（原則 6・7 に反しうる）。
  - **Q2 = A**（1 件の文言を 1,024 byte までにする）: 理由: 件数だけでは、診断 1 件で約 71 MB になる場合（事実 3）が残る。両方を合わせて、1 回の compile の文言を約 100 KiB までと言える（原則 1・3）。error の記録 1 か所の変更に収まり（原則 8）、境界は PDL-AT-03 で確かめられる（原則 9）。採らなかった案: B（後続のスライスに分ける）は、約 71 MB の文言がそれまで残り、同じ `src/parser.rs` をもう一度直す。
  - **Q3 = A**（`src/limits.rs` の定数。設定の入口なし）: 理由: `MAX_AST_DEPTH`・`MAX_VALUE_DEPTH` と同じ扱いで、[実行予算・協調実行仕様](execution-control.md) の構造上限の方針（環境変数にしない。将来設定にするなら budget と同じ不変の config に置く）とも合う。どの入口でも同じ source が同じ診断になる（原則 5）。上限が無かった所に有限の上限を置くので原則 3 の後退ではなく、公開 API に設定を増やさない（原則 8）。採らなかった案: B（`BudgetConfig` の項目）は公開 API が増え、budget を受け取らない `Parser` の呼び出し（`src/main.rs:792`・`src/module.rs:98`）へ渡す口が要り、入口ごとに診断が変わりうる。
  - **候補の記述の誤り**: Q3 の B は、scheduler の compile も budget を持たないと書いたが、`src/engine.rs` の `compile_with_ledger` は台帳を持っている（`Parser::new` が budget を受け取らないだけ）。判断役が指摘したもので、選択には影響しない。

### placeholder-rev-014 実装スライス（同一 process の tenant ごとに capability・引数・budget・clock が分かれることをテストで固定する）

> 状態: **ready**（本小節は設計時点の記録）。進捗は [`slices.toml`](slices.toml) の `placeholder-rev-014` を正とする。[詳細レビュー報告書](../semantic-review/Tsumugi-detailed-review-20260907.md) の REV-014（sandbox・env・limits・stdio・clock が process-global か first-use global）を扱う。目標は §3・§6・§10 規則 7、[Capability Model仕様](capability-model.md) §15、[次期意味論・実装決定](semantic-decisions.md) §14.3 の「同一processの2 executionが異なるpolicyを持てる」。判断の候補 Q1〜Q3 を設計 PR #888 に出し、判断役が Q1〜Q3 = A を選択した（PR #888）。下の実装範囲・受入基準はその形で書いてある。選んだ内容と理由は下の「決定記録」に書く。

- **設計時点の事実**（main `c5fc16e`。一時停止のあと main `3b21467` を取り込んだときに見直した。このあいだに `src/`・`tests/support/`・`tests/ambient_access_audit.rs` の変更は無く、下の行番号と挙動はそのまま成り立つ。変わったテストは `tests/audit_redaction.rs` と `tests/integration.rs` だけで、足されたテストは事実 5 の 4 項目を確かめるものではない）:
  1. 報告書が挙げた現行箇所は、facade の `Engine`（`src/embedding.rs`）の経路では、見つけた範囲で、事実 8 の CWD に依る経路を除いて残っていない。

     | 報告書の指摘 | 今の実装 |
     |---|---|
     | sandbox・env allow-list・collection limit の `OnceLock` | `src/sandbox.rs` は無い。env・filesystem は `CapabilitySet`、collection の上限は `BudgetConfig.max_collection_elements`（`src/budget.rs:390`）で、どちらも `ExecutionRequest` が持つ（`src/embedding.rs:2608`） |
     | max steps を評価器の構築時に env から読む | env を読むのは CLI の `LegacyBudgetEnv::read`（`src/main.rs`）だけで、`BudgetConfig` へ写す |
     | argv・stdin・stdout・clock・exit が ambient | 引数は `with_arguments`、ほかは capability の adapter。deadline の clock は `ExecutionRequest::new(budget, clock)` で受け取る |
     | module の基準 directory が process の CWD | import は `LinkRequest` の capability の resolver だけで解決する。`FilesystemModuleResolver` は `current_dir` を呼ばないが、root を `OsDirectoryHandle` で開くので、相対の `base` を渡すと事実 8 の (c) に当たる |
  2. `Engine::run` は実行のたびに request の budget・clock・token・引数・capability を入れ直す（tree は `install_execution_state`、`src/embedding.rs:4224-4265`。VM は `install_vm_execution_state`、`:3983-4005`）。
  3. production コードに残る process 全体・thread 全体の状態は 5 つで、どれも policy を持たない: clock の ID（`src/budget.rs:113`）、`EngineId`（`src/embedding.rs:100`）、fault ID（`:5001`）、CLI の link の operation ID（`src/main.rs:286`）、監査 callback の再入の検出（`src/audit.rs:2410` の `thread_local!`。`EngineId` ごとの要素）。`src/chunk.rs:151` の `OnceCell` は値ごとの field で、共有の状態ではない。探し方: `tests/support/source_scan.rs` の `production_lines` で `#[cfg(test)]` を除いた行から、`static` の宣言と `OnceLock`・`LazyLock`・`LazyCell`・`OnceCell`・`thread_local` を探した。
  4. ambient な直接利用は `tests/ambient_access_audit.rs` の `core_has_no_direct_ambient_os_access` が止めている（検出しない形は Capability Model仕様の逸脱一覧の CAP-AT-27 の行）。この検査は `static`・`OnceLock` を見ない。
  5. 報告書の受入テスト 4 項目を直接確かめるテストは無い。近いものは、grant 1 つずつの単体テスト（`src/embedding.rs` の `c3_*`・`c4_*`・`c7_*`）、fuel の据え直し（`e11_reset_budget_isolates_fuel_between_runs`）、binding が別の context に漏れないこと（`tests/engine_api.rs` の `context_reuse_preserves_bindings_without_leaking_between_contexts`）で、異なる policy の実行を並べて比べるものではない。探し方: `tests/`・`src/` のテスト関数名を `tenant`・`isolat`・`leak`・`differ`・`snapshot` などで、`docs/`・`tests/`・`src/` を「同一 process」「別 engine」などの語で探した。別の名前のものは見落としうる。
  6. 下の EIS-AT-01〜03 と同じ形の一時的なテスト（commit していない）を tree と VM で回し、今の実装で成り立つことを確かめた。Engine も context も分けると、outcome・stdout・`BudgetUsage` の全体が単独の実行と一致した（1 つの Engine を 8 thread で使っても同じ）。1 つの context を交互に使うと、outcome の種類・stdout・`usage.committed` は一致し、`live_heap_bytes` と `peak_heap_bytes` を含む usage 全体は一致しないことがある（context に残る値が baseline になるため。[実行予算・協調実行仕様](execution-control.md) §5.2）。EIS-AT-04・05 は回していない（05 の対象は事実 3 で数えた）。
  7. scheduler の `Engine`（`src/engine.rs`）は、引数・capability を request でなく `ExecutionContext` に設定し（`set_script_args`・`set_capabilities`）、budget は context の評価器の既定を使う。process-global ではないが、「`ExecutionRequest` へ移す」は満たさない。差は実行予算・協調実行仕様の逸脱一覧の scheduler の `ExecutionRequest` の行にある。
  8. library に、実行中の process の CWD に依る経路を 3 つ見つけた。結果が CWD で変わりうるのは (a) と (c) である。
     - (a) `FilesystemCapability::new_legacy` で作った capability で script が相対 path を使うと、操作のたびに `LegacyFsTranslator::translate`（`src/builtin_core.rs:3168` から呼ぶ）→ `legacy_lexical_check` → `absolutize_lexical`（`src/capability.rs:1072` の `std::env::current_dir`）で絶対化する。Capability Model仕様 §14.3 の目標は start 時の CWD の snapshot なので、host が途中で CWD を変えると route 先が変わりうる（コードを読んで確かめた。実行での再現はしていない）。逸脱一覧に行が無かったので、同仕様に足した。
     - (b) `CapabilitySetBuilder::legacy_fs_syntax`（`src/capability.rs:1517`。`#[doc(hidden)]`）を付け、filesystem を grant しない set で fs builtin に相対 path を渡すと、`fs_syntax_before_grant`（`src/builtin_core.rs:2760`）が形式の検査に (a) と同じ `legacy_lexical_check` を使う。使うのは `is_ok()` だけで、形式の誤りは絶対化より前に決まり、絶対化した path は捨てるので、結果は CWD で変わらない（コードを読んで確かめた。PR #888 のレビューの指摘で足した）。
     - (c) 公開の `OsDirectoryHandle::new`（`src/capability.rs:1763`）は、相対の `base` を絶対化も拒否もせずに持つ。Unix の `DenyAll` は構築時に root を fd で開き、以後はその fd からの相対で操作する（`src/capability/unix_fd.rs:31`）。Unix の `FollowWithinRoot`・`OperateOnFinalEntry` は、操作のたびに `os_secure` が `base` から path を組み立てて OS の file API に渡す（`resolve`、`src/capability.rs:1933`）ので、相対の `base` は OS がその時の CWD で解決する。一時的なテスト（commit していない。macOS、tree と VM）で、構築のあとに CWD を変えると、この 2 つの policy では `read_file` も `FilesystemModuleResolver` の import も別の directory の file を読み、`DenyAll` では変わらないことを確かめた。Windows は全 policy が `os_secure` を通る（コードを読んだだけで、実行していない）。操作のたびに path を解決し直すことは Capability Model仕様の逸脱一覧の AUD-020 の行にあり、`fix-fs-handle-bind-follow-policy`・`fix-fs-handle-bind-windows`（どちらも `todo`）が扱う（PR #888 の再レビューの指摘で足した）。
     - CLI の `src/cli_capability.rs:590`・`:896` は起動時の profile の構築で CWD を読むもので、目標どおりである。CLI が `OsDirectoryHandle::new` に渡す path は、どれも先に絶対化してある（`:570`・`:815`・`:876`・`:959`）。
     - 探し方は 2 種類: (1) `current_dir` と、`:1072` へ届く呼び出し元（`absolutize_lexical`・`legacy_lexical_check`・`translate`）を `src/` 全体で名前でたどった。(2) `src/` の production コードから、path を受ける file API（`fs::` の関数、`File::`・`OpenOptions`・`canonicalize`・`read_dir`・`symlink_metadata`・`rustix` の `open`・`openat` など）の呼び出しを文字列で探し、渡す path がどこから来るかを読んだ。lib で当たったのは `os_secure` と `src/capability/unix_fd.rs` だけで、bin は CLI が起動時に root source を読む `src/main.rs:250` と、文書を生成する `src/bin/gen_builtins_doc.rs` である。どちらの語にも当たらない形、依存 crate と std の中、host が自分で実装した adapter・resolver は見ていないので、これ以外に無いとは言わない。
- **実装範囲:**
  1. `tests/engine_isolation.rs` を足す。tenant A・B の設定の組を 2 つ持ち、同じ script を facade の `Engine` で流す。違えるのは env の値と key の有無、引数、`FixedClock` の時刻、stdin の行、stdout の書き込み先、filesystem の grant の有無、`ProcessExit` の grant の有無、`max_collection_elements`、`total_fuel` とする。
  2. script は各値を `print` し、grant が無い操作は `try/catch` で canonical 種別を `print` する。期待は、tenant ごとの固定の期待値（stdout の全文と outcome の種類）と、単独で実行した結果との一致の 2 つで確かめる。前者が無いと、両方に同じ漏れがあるとき見逃す。
  3. tree（`Backend::TreeWalk`）と VM（`Backend::VmExperimental`）の両方で流し、stdout・outcome・`usage.committed` が tenant ごとに一致することも確かめる。
  4. 同じテストファイルか `tests/ambient_access_audit.rs` に、production コードの共有の状態を許可リストで固定する静的検査を足す（Q2=A）。切り出しと `use` の照合は `tests/support/source_scan.rs` を共有し、許可リストは理由付きにする。事実 3 の 5 つは main `c5fc16e` の値なので、実装時点の main で事実 3 と同じ探し方で探し直し、その結果と突き合わせてから書く。5 つと違えば、増減と理由を実装 PR の本文に書く。policy を持つものが増えていたら許可せず、止まって PM に返す。`&'static` の型と `chunk.rs` の `OnceCell` を違反に数えない。
  5. `src/` は変えない。テストが落ちたら、推測で直さず止まって PM に返す。
- **範囲外（逸脱）:**
  - scheduler の `Engine` の request に capability・引数・budget を持たせること（事実 7）。後続は `placeholder-e10-scheduler-facade-unify`（`todo`）。
  - 事実 8 の CWD。(a) は後続の `rev-014-legacy-cwd-snapshot`（`todo`）で直す（Q3=A）。本スライスのテストは `FilesystemCapability::new`（mount 相対の path）だけを使い、`new_legacy` は使わない。`OsDirectoryHandle` を使うときは `base` を絶対 path にし、CWD を変えない。CWD の差を期待値に入れない。(c) は `fix-fs-handle-bind-follow-policy`・`fix-fs-handle-bind-windows` の範囲で、本スライスでは直さない。
  - terminal のあと arguments が context に残ること（本書の逸脱一覧の行。`rev-007-exec-state-tree`・`rev-007-exec-state-vm`）。次の `run` が入れ直すので、本スライスの期待とは食い違わない。
  - 報告書の改善設計の `host_services`・`admission` を `EngineConfig` に置く形。§3 は `EngineConfig` を 2 field と決めている。
  - `EngineLimits` の既定が `available_parallelism` を読むこと（`src/scheduler.rs:142`。実行予算・協調実行仕様 §12 が決めた既定で、host が値を渡せば使わない）。
  - semantic-decisions §14.3 のテスト行列の残り（symlink の policy・rename・mount の全組合せ）。本スライスは `Read` の許可と拒否だけを使う。
  - 静的検査が見ない形の共有の状態（依存 crate の中、macro が作る `static`、OS の資源）。
- **既存テスト:** 期待値の変わるものは無い（`src/` を変えず、テストを足すだけ）。受入基準どうしは、事実 6 のとおり EIS-AT-02 だけ比べる範囲を `usage.committed` に絞ることで両立する。
- **done にする実装 PR で直す文書:** ロードマップの REV-014 を 🟡 にし、残りが scheduler の request（E10）と legacy の CWD（`rev-014-legacy-cwd-snapshot`）だと書く（Q1=A）。本書の逸脱一覧に足す行・消す行は無い。
- **想定の変更規模:** `src/` 0 行、テスト 250〜400 行、文書 1〜3 行。触る仕組みは埋め込み API の分離のテスト 1 つ、受入基準は 5 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。言語の挙動・課金・監査を変えない。
- **触る trust boundary と脅威:** B2（認可境界）と B5（情報流出境界）。実行時の挙動は変えない。[脅威モデル](threat-model.md) の TM-020（context の再利用で前の実行の capability・引数・env が漏れる）を EIS-AT-02、TM-001（ambient な利用）の process 全体の設定の面を EIS-AT-01・05 で確かめる。
- **受入基準:**
  - **EIS-AT-01（2 つの Engine と順序）:** A 用と B 用の 2 つの Engine を同じ process に作り、A→B→A と B→A→B の順（Engine の構築の順も入れ替える）で流す。どの回も、tenant ごとの固定の期待値と、単独の実行の outcome・stdout・`BudgetUsage` に一致する。tree と VM。
  - **EIS-AT-02（1 つの context の再利用）:** 1 つの Engine と 1 つの context で A・B を交互に流しても、outcome の種類・stdout・`usage.committed` が tenant ごとの期待に一致する。B の実行から A の env の key・引数・時刻・file の中身が読めない。A の実行のあとに空の `CapabilitySet` で env・clock・stdin・stdout・filesystem・exit を 1 操作ずつ別の script で流すと、どれも未捕捉の `RuntimeError`（filesystem は `sandbox`、ほかは `capability`）になる。tree と VM。
  - **EIS-AT-03（並列）:** 1 つの Engine を複数の thread で共有し、thread ごとの context と request で A・B を同時に繰り返し流しても、結果が単独の実行と一致する。tree と VM。
  - **EIS-AT-04（import の resolver）:** 同じ specifier に別の source を返す 2 つの resolver と、resolver の無い request で link する。どの順でも、それぞれの source で実行され、resolver の無い link は `LinkError::Denied` になる。tree と VM。
  - **EIS-AT-05（共有の状態の静的検査）:** production コードの `static`・`thread_local!`・`OnceLock`・`LazyLock` が、実装時点の main で探し直した結果と突き合わせた、理由付きの許可リストのものだけである。許可リストに無い `static` と `OnceLock` を入れた文字列で落ち、使われない許可でも落ちることを同じテストで確かめる。
- **決定記録（判断役が選択（PR #888）。Q1=A・Q2=A・Q3=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/888#issuecomment-8238066434 、決定 https://github.com/kamonabe1927/Tsumugi/pull/888#issuecomment-8238108180 。
  - **Q1 = A**（範囲）: facade の `Engine` の分離をテストで固定する 1 本にし、done のとき REV-014 は 🟡 にする。理由: facade の移設は済んでいて、残るのは「分かれていること」の裏付けである（[マニフェスト](manifesto.md) 原則 9、優先順位の表「再現可能な検証」）。scheduler の統合は `placeholder-e10-scheduler-facade-unify` の範囲なので、✅ でなく 🟡 が事実に合う。採らなかった案: B（scheduler の request への移設も含める）は、公開 API を変えて E10 の設計を先取りし、[開発ループ手順書](loop-runbook.md) §14.1 の「触る仕組みは 1 つ」と原則 8 に合わない。C（テスト無しで ✅）は、裏付けの無いまま完了とするので原則 9 に反しうる。
  - **Q2 = A**（静的検査）: 共有の状態を理由付きの許可リストで固定する。理由: 動的なテストは script が触った設定しか見ないので、新しい process 全体の設定が足されても落ちない。静的検査で入口を固定するほうが、原則 2 を保つ検証として原則 9 に合う。`production_lines` を使えるので足すものは小さい。採らなかった案: B（動的なテストだけ）は、REV-014 の指摘そのもの（process-global な設定）の再発を見逃す。
  - **Q3 = A**（legacy の CWD）: 逸脱一覧に行を足し、後続の `rev-014-legacy-cwd-snapshot`（`todo`）で直す。理由: 公開の `new_legacy` が CWD を引数で受けるか構築時に読むかを先に決める必要があり、挙動も変わるので、`src/` 0 行のスライスと分ける（§14.1、原則 8）。行とスライスの両方を残し、直す道筋を記録する（原則 9）。ずれの流入（手順書 §12.3）ではなく、ロードマップの項目の残りとして扱う（先例 `rev-011-backend-deviations`、PR #887）。採らなかった案: B（このスライスで直す）は、公開 API の判断と挙動の変更がテストの追加と同じ PR に入る。C（行だけにする）は、ambient な状態で route 先が変わる差（原則 2・5）に直す予定が残らない。
  - **設計で守ること**（判断のとおり）: (1) EIS-AT-05 の許可リストは、実装時点の main で探し直した結果と突き合わせる（実装範囲 4）。(2) 本スライスのテストは `new_legacy` を使わず、CWD の差を期待値に入れない（範囲外の CWD の項）。

## 15. 受入基準

| ID | Phase | 基準 |
|---|---:|---|
| EMB-AT-01 | 1 | importなしpublic exampleがlow-level moduleなしでcompile→link→runできる |
| EMB-AT-02 | 1 | Compiled/Linkedは`Send+Sync`、Context/Handleは`!Send+!Sync`のcompile-time assertion |
| EMB-AT-03 | 1 | foreign CompiledScriptをlink時、foreign LinkedScript/contextをstart時に対応するmismatchで拒否しresolver/命令0 |
| EMB-AT-04 | 1 | 同contextの同時startをborrowまたはContextBusyで拒否 |
| EMB-AT-05 | 1/2 | compile時resolver/OS/callback 0、link時script/stdio 0、run時resolver 0。Phase 2でimportはlink時にresolver capabilityで解決（resolver未grantは terminal `Denied`） |
| EMB-AT-06 | 1 | Ready dropは命令0、context再利用可 |
| EMB-AT-07 | 1〜4 | InternalFailure以外のterminal後はframe cleanでcommit/rollback規則どおり再利用可、InternalFailureだけpoison |
| EMB-AT-08 | 1〜4 | Completed/Exitedだけ全language-state commit、caught error後のCompleted/Exitedもcommit、その他terminalは開始時点へrollback。完了済み外部I/Oは戻さずauditへ記録しtree/VM一致 |
| EMB-AT-09 | 1/2 | Phase 1でCompleted/Runtime/InternalFailure/pre-run Cancelled、Phase 2でExitedとlink/control-plane Denied/HostErrorを構造化terminal channelだけで返す |
| EMB-AT-10 | 2〜6 | 通常runtimeとscript操作中のcapability/host errorはcatch可。link/control-plane deny/host、budget/deadline/cancel/exit/panic/audit/record/replayはcatch不可 |
| EMB-AT-11 | 2 | exit(-1/256)はRuntimeError、0/255はExited、capabilityなしはcatch可能capability error、library process継続 |
| EMB-AT-12 | 1/3 | pre-cancelは命令0。Phase 3でloop/host call境界cancelを各1 terminalにする |
| EMB-AT-13 | 1/2 | Phase 1でroot hash、Phase 2でimport graph hashのgolden bytes/SHA-256を固定し1 byte変更で差が出る |
| EMB-AT-14 | 1/2 | fake secretがpublic error/Debugへ現れない |
| EMB-AT-15 | 1 | CLI引数0/1/複数/`--`/非UTF-8がAUD-018契約どおりで、Engine APIの`ExecutionRequest.arguments`へ転送される |
| EMB-AT-16 | 1〜3 | 実装済みoutcomeのCLI exit mappingをsubprocess完全一致検証 |
| EMB-AT-17 | 1/5 | tree/VM CLIがEngine APIだけを通る |
| EMB-AT-18 | N-1 | 旧sampleはdeprecation warning、新sampleはwarningなし |
| EMB-AT-19 | N | 旧sampleはcompile失敗、migration後成功 |
| EMB-AT-20 | N-1/N | compatibility wrapperでambient権限が復活しない |
| EMB-AT-21 | 3 | budget N-1/N成功、N+1 BudgetExceeded。deadline/cancelもterminal channelのみ |
| EMB-AT-22 | 4 | final `ExecutionState`全状態のpoll/pause/resume合法・不正matrix、slice N-1/N/N+1を検証 |
| EMB-AT-23 | 6 | `ExecutionStarted`から`Terminal`までのcanonical sequence、fail-closed、`BudgetUsage`完全性を検証 |

## 16. ロードマップ・監査項目との関係

- **Phase 0:** fault非保証、panic/abort責任分界は[脅威モデル](threat-model.md)。
- **Phase 1:** E1〜E6・E8a、EMB-AT-01〜09・13・15〜17を完了条件とする。E8aでCLIのtree/VM両経路をEngine APIだけへ統合し、基本引数転送を行う。現行tree-only facadeだけでは不足する。E8aの実装は、CLIのtree file/stdin実行のうちimportなしrootをEngine API（`compile`→`link`→`run_for_cli`）だけへ統合し、`ExecutionRequest.arguments`で引数転送・`ExecutionOutcome`→exit code変換を第12節どおりに行うところまで。importを含むtree file/stdin rootはC6/E7でEngine API（`compile`→`link`→`run_for_cli`）へ統合済み（`link`がresolver capabilityでimportを解決し、resolver未grant + importは terminal `Denied`）。tree REPL（入力間の状態継続とimport解決が必要）もE7でEngine API（`compile`→`link`→`run_for_repl`、`EmbeddingContext`再利用）へ統合済み。REPLのbudgetの差（loop:drift #429 D-131）はfix-repl-submission-budgetで、REPLのimportの差はfix-repl-import-gateで解消した。VM file/stdinのimport gateはE9でlink層のEngine resolver gate経由へ統合済み（未grant + importはtreeと同じくterminal `Denied`）だが、VM backend adapter本体（run経路のEngine統合）はE9残。EMB-AT-17を満たしたかの現在の状態はこの段落でなく逸脱一覧（CLI の REPL が `Lexer`・`Parser` を直接呼ぶ D-134 の行、CLI の VM 経路の行）と[`phase-gates.toml`](phase-gates.toml)の EMB-AT-17 の行が持つ。VM backend adapter本体の統合とconformanceはE9で満たす。
- **Phase 2:** E7・E8b、EMB-AT-10/11/16、CAP-AT-23〜26と[capability model](capability-model.md)のPhase 2基準を完了する。E8bでcapability profile/optionsとsafe/legacy移行を接続する。この profile/options 配線（`--profile safe|legacy`・全 capability option・safe/legacy の frozen `CapabilitySet` 構築と tree/VM 両経路への注入）はC9/C10/E7/E11で統合済みで、CAP-AT-23〜26・exit mapping（EMB-AT-16）・catch 規則（EMB-AT-10/11）に相当する実装・テストが存在する。E8b 受入条件のうち **migration warning は正式に descope する（不実装）**: deprecation / migration warning は本来 N-1 段階（legacy 既定・移行促進）のためのもので、[capability model](capability-model.md) §14.4 の「N-1 を飛ばし safe 既定（N 相当）を採る」採択により本 revision では役割がない。legacy 選択時の既存 security warning（全アクセス許可の警告、§14.3）で十分とする。したがって E8b の Phase 2 受入は EMB-AT-10/11/16・CAP-AT-23〜26 とし、migration warning は受入条件から外す。EMB-AT-10/11 は下記の受入 ID ↔ test 対応どおり profile 経由 subprocess test で固定済みで、**E8b は完了**（profile/options 配線は統合済み、migration warning は descope 済み、EMB-AT-10/11 を profile 経由で固定済み）。ただし Phase 2 全体の完了は[capability model](capability-model.md)側の Phase 2 基準（CAP-AT 等）にも依存するため、本行は embedding 側 E8b の完了を述べるにとどめる。

  - **EMB-AT-10/11 の受入 ID ↔ test 対応（トレーサビリティ）**: catch 規則・exit 写像・range 写像は outcome 種別レベルを tree 生 `CapabilitySet` 経由の embedding 層 unit test で、CLI safe profile が組む frozen set 経由の挙動を tree/VM 両 engine の subprocess test で、それぞれ固定する。両者は補完関係にある（unit test は outcome 種別の正本、subprocess test は profile 配線を通した観測挙動の正本）。
    - **EMB-AT-10a**（通常 runtime の capability-deny が script の try/catch で catch 可能）: unit = `src/embedding.rs` の `c7_exit_ungranted_is_catchable` / `c3_env_ungranted_is_catchable` / `c3_now_ungranted_is_catchable`（tree 生 set、catch して Completed）。profile 経由 = `tests/cli_safe_profile.rs::safe_capability_deny_is_catchable_via_profile`（tree/VM、exit/env/now を try/catch で囲み `e["type"]` が `capability` で正常終了）。
    - **EMB-AT-10b**（未捕捉の capability-deny が RuntimeError outcome）: unit = `c7_exit_ungranted_is_runtime_error` / `c3_env_ungranted_is_runtime_error` / `c3_now_ungranted_is_runtime_error`（`ErrorKind::Capability`）。profile 経由 = `tests/cli_safe_profile.rs::safe_default_grants_only_stdout`・`tests/ambient_access_audit.rs::safe_default_denies_all_ambient_operations`（tree/VM、未捕捉 deny → 非ゼロ exit）。
    - **EMB-AT-10c**（link/control-plane deny は catch 不可）: `tests/engine_api.rs::link_error_surfaces_as_link_error_outcome`、`tests/cli_safe_profile.rs::relative_import_tree_requires_import_root` / `relative_import_vm_requires_import_root`（terminal Denied、exit 1、tree/VM）。
    - **EMB-AT-11a**（exit(0/255) が Exited、granted exit code が実 process exit code へ伝播）: unit = `c7_exit_boundary_codes_are_exited` / `c7_exit_granted_maps_to_exited`（Exited outcome）。profile 経由 = `tests/cli_safe_profile.rs::allow_exit_propagates_exit_code_via_profile`（tree/VM、`--allow-exit` + exit(0/42/255) → 実 process exit code 0/42/255）。exit mapping は `main.rs::exit_code_for_outcome` の `Exited { code } => code as i32`。
    - **EMB-AT-11b**（exit(-1/256) が RuntimeError 写像）: unit = `c7_exit_out_of_range_is_runtime_error`（`ErrorKind::Argument`）。profile 経由 = `tests/cli_safe_profile.rs::allow_exit_out_of_range_maps_to_runtime_error_via_profile`（tree/VM、`--allow-exit` + exit(256)/exit(0 - 1) → exit 1、process は panic せず終了）。
    - **EMB-AT-11c**（exit capability なしは catch 可能な capability error）: unit = `c7_exit_ungranted_is_runtime_error` + `c7_exit_ungranted_is_catchable`。profile 経由 = `tests/cli_safe_profile.rs::safe_capability_deny_is_catchable_via_profile`（exit(0) を含む）。
    - **EMB-AT-11d**（library process 継続）: unit = `c7_exit_does_not_poison_context`。profile 経由 = `tests/cli_safe_profile.rs::safe_capability_deny_is_catchable_via_profile`（catch 後に `print("alive")` が走る）、REPL = `tests/integration.rs::repl_continues_session_after_uncaught_error_in_both_engines`。
- **AUD-018:** process argvをExecutionRequest snapshotへ置換し、複数script引数とCLI syntaxを固定した。E8a/C6-cでtree file/stdin経路（importの有無を問わず）の引数転送を`EmbeddingRequest::with_arguments`→`Engine::run`経由へ載せ替えた。tree REPLはE7でEngine API（`compile`→`link`→`run_for_repl`、`EmbeddingContext`再利用）へ統合済み（REPLはscript引数を持たないため`with_arguments`は使わない）。
- **AUD-020:** Engineでpath文字列checkをせず、path-handle adapterへ委譲する。
- **AUD-049:** compile/link callable解決は単一catalogを使い、host registryを第4のbuiltin名一覧にしない。
