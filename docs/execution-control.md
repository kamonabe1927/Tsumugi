# Tsumugi 実行予算・協調実行仕様

最終更新: 2026-12-18

設計ステータス: **到達目標の確定仕様（§1〜§13）＋ 実装の現在地（下記の逸脱一覧）**

本文書の §1〜§13 は **到達目標の確定仕様**であり、現在の実装状態ではない。現在の実装が目標仕様からどう
逸脱しているか・何が未実装かは、下の **逸脱一覧** と **未実装範囲** の 2 表が唯一の正本である（状態の正本は
この 2 表に置き、§14 のスライス小節は再掲しない）。実装スライスの進捗の正本は [`slices.toml`](slices.toml)。

2 表は現在の逸脱と未実装範囲だけを持つ。done にする実装 PR は、この 2 表に新しい逸脱・未実装範囲を追加し、
解消した行を削除する（どのスライスで解消したかはスライス小節と git 履歴に任せる。[ドキュメント運用ガイド](documentation-guide.md)
「逸脱一覧の持ち方」）。2 表は tree-expr-continuation-e1 の実装 PR で新設した。それ以前に完了したスライスの
逸脱・未実装範囲は、事実を確かめられたものから順に載せる。

逸脱一覧の `ExecutionRequest`（§3）の行は loop:drift #288 の D-15、handle API（§9.1）の 4 行は D-16 を受けて載せた。
どちらも本文（目標の §3・§9.1）を実装に合わせて後退させず、実装との差を逸脱として載せる案を選んだ（D-15 は #288 の
Q1=A、D-16 は Q2=A。いずれも返信なしのため推奨案で確定した、[開発ループ手順書](loop-runbook.md) §7.5）。理由: spec が
実装の正本であり、現在の逸脱は事実を確かめて逸脱一覧に置く（ドキュメント運用ガイド「逸脱一覧の持ち方」。#263 の D-8、
#282 の D-12・D-13 と同じ扱い）。§3 の `execution_id` を必須にする目標は、host 供給の実行 ID を全 execution の監査
envelope に置く [決定性・実行時監査仕様](determinism-and-audit.md) §7.1 が前提にしており、§3 を実装の `new(budget, clock)`
に合わせると弱まる。deadline を効かせる clock の持ち方は §3 が「注入した `MonotonicClock`」として別に定めており、目標側を
変えずに残せる。§9.1 の handle API と facade（`src/embedding.rs`）の統合は [組み込みAPI仕様](embedding-api.md) の E10
の範囲で、目標を先に後退させると統合の受け皿が消え、budget・capability を持たない handle が §3・§4.2・§12 と矛盾する。
handle 経路を §3 の `ExecutionRequest` と組み込みAPI仕様 §8 の `ExecutionOutcome` へ寄せる `fix` スライスは、この判断では
足していない（#288 の Q2 の選択肢 C を選ばなかった。公開 API の breaking 変更で、E10 との順序を決める必要があるため）。

## 逸脱一覧（目標仕様 §1〜§13 に対する現在の逸脱）

| 逸脱内容 | 対象の節(§) | 発生スライス |
|---|---|---|
| `range` の要素数が `i64` に収まらないときは、`BudgetExceeded` ではなく捕捉可能な `int_overflow` になる。List の確保前に停止する。 | §7.1 | 既存（placeholder-rev-010 で記載） |
| script が作った参照の循環（`push(l, fn() len(l) end)` の `cell → List → closure → cell`）が、`ExecutionContext` の破棄と `clear_user_state` のあとも process の memory に残る。台帳は破棄・作り直しで無くなるので、残った分はどの予算にも数えられず、実行の回数に比例して増える（tree・VM とも。main `0699d77` で計測） | §5.2 | REV-016（解消は placeholder-rev-016） |
| tree evaluator の `sort` の比較の段（revision 0.21 以降は自前の安定マージソート `stable_merge_sort_by` と比較ごとの `compare_budgeted`、revision 0.20 以下は同じ `stable_merge_sort_by` で描画キーを比べ、比較ごとに描画キーの `ceil(min(左, 右の byte 長) / 64)` を払う。`src/builtin_core.rs` の `bulk_step`。fuel-bulk-charge-b3）は 1 段で実行し、途中で yield しない。slice の使用量は台帳の commit 済み fuel の差分で数える（fuel-bulk-chunk-yield の Q1 = A）ので builtin の per-element fuel も slice に入るが、比較の段 1 回分だけは slice を超えうる（§4.2 の超過例外。`max_collection_elements` で有界）。中断可能なソートへの書き換えは比較回数・比較順と fuel 値が変わるため行っていない（fuel-bulk-chunk-yield の Q3 = A） | §4.2 | Slice 3 PR-d |
| `ExecutionRequest`（`src/embedding.rs` の `ExecutionRequest`、crate root では `EmbeddingRequest`）の field は private で、目標に無い `clock: Arc<dyn MonotonicClock>`（`budget.deadline` を効かせる clock）を持つ。`execution_id` は `Option<ExecutionId>` で、`with_execution_id` で設定し、公開の入口（`Engine::run`・`run_audited`。audit-sink-required で常に監査付き）で実行するときは必須（未設定なら script work 前に fail-closed の `InternalFailure`）で、監査を通さない CLI の shim（`run_for_cli`・`run_for_repl`）では使わない。`arguments` は `Arc<[String]>` でなく `Vec<String>`。constructor は目標の `new(execution_id, capabilities, budget)` でなく `new(budget, clock) -> Result<Self, ConfigError>` で、capability は `with_capabilities`（既定は `CapabilitySet::empty`）、引数は `with_arguments(Vec<String>)`（目標は `arguments(impl Into<Arc<[String]>>)`）で設定する。`cancellation` builder は目標どおり | §3 | REV-015 最終形移行 Slice 1・Slice 2、Phase 6 A-1（`execution_id`） |
| scheduler（`src/engine.rs`、crate root の `Engine`）の handle 経路の `ExecutionRequest`（`src/engine.rs` の `ExecutionRequest`、crate root では `ExecutionRequest`）は実行 ID（`with_execution_id`。`Engine::with_audit_sink` の Engine では必須で、無ければ `StartError::InvalidRequest`。sink の無い Engine では使わない）だけを持ち、§3 の `ExecutionRequest` と別型である。budget は context 内の評価器が持つ `BudgetConfig` を使い、capability・cancellation token を request で渡せない | §3/§9.1 | Slice 3 PR-a（`execution_id` は audit-handle-path-sink） |
| `Engine::create_execution`（`src/engine.rs`）に `link_options: LinkOptions` 引数が無い（`LinkOptions` 型も無い）。`Engine::start` は `&LinkedScript` でなく `&CompiledScript`（`src/engine.rs` の `CompiledScript`）を取り、Link を初回 poll で行う。`create_execution` との違いは開始 phase（Created / Linked）だけである | §9.1 | Slice 3 PR-a |
| `PollSlice.max_fuel`（`src/engine.rs`）は `NonZeroU64`（16 以上）でなく `u64` で、0 や 16 未満を型で排除しない（field は `pub` で、構築時の検査を通らない）。既定 10,000 は目標どおり | §9.1 | Slice 3 PR-a |
| `PollResult::Terminal` の `outcome` は [組み込みAPI仕様](embedding-api.md) §8 の `ExecutionOutcome` でなく、`src/engine.rs` の別の `ExecutionOutcome`（crate root では `ExecutionOutcome`）で、variant は `Completed` / `RuntimeError` / `LinkError` / `Cancelled` / `DeadlineExceeded` / `AuditFailure` の 6 つだけである（予算超過は `RuntimeError` に含まれ、`Denied` / `Exited` / `HostError` / `BudgetExceeded` などが無い。variant は `usage` を持たず、最終 usage は `PollResult::Terminal.usage` で観測する。`AuditFailure { error }` も、目標の `AuditFailure { error, usage }` と違って `usage` を持たない）。`InternalFailure` の variant も無く、scheduler の `ExecutionContext`（`src/engine.rs:323-325`。field は `evaluator` だけ）は context の poison の状態（facade の `ExecutionContext`〔crate root の `EmbeddingContext`〕の `is_poisoned`〔`src/embedding.rs:2658`、main fbe2733〕に当たるもの）を持たない（判断役が選択（issue #743）、Q2=A。組み込みAPI仕様 §10 規則 4・§15 EMB-AT-07 の (c) との差）。scheduler の `Engine` に sink の無い構築が残る点は [決定性・実行時監査仕様](determinism-and-audit.md) の逸脱一覧に B-1 としてある。`PollResult::Terminal`（`src/engine.rs:556-559`）は `outcome` と `usage` だけを持ち、組み込みAPI仕様 §10 規則 6 の最終 `Terminal` の `context_committed`・`host_effects_may_remain` に当たるものが無い。scheduler の `Engine` は tree の評価器だけを持ち、VM の backend を選べない（組み込みAPI仕様 §15 EMB-AT-08 の tree/VM 一致を scheduler の経路で確かめられない）。この 2 つは placeholder-e10-scheduler-facade-unify（E10 の placeholder、todo）が受ける（phase1-emb-gate-rollback-scheduler の目覚めの設計の要素の表） | §9.1 | Slice 3 PR-a |
| scheduler の handle 経路の link 失敗は、alpha の `ExecutionOutcome` に `Denied`・`HostError` などの変種が無いため、cancel は `Cancelled`、deadline は `DeadlineExceeded`、それ以外は `LinkError { error }`（REPL の入力は `RuntimeError`）の `TsumugiError` に写る。resolver 未 grant の import は error_type `capability`、import 先のparse失敗は §3.4 のテンプレートに parse の cause を保持した `import`、link 時の予算超過は budget 系の error（判断役が選択（PR #480、Q1=A）。semantic-decisions §3.4）。解決の失敗は `モジュールを読み込めません: {code}`、循環は `import.cycle`（`{chain}`）、深度は `import のネストが深すぎます (上限: {limit})`（判断役が選択（PR #480、Q2=A））。構造化した `LinkError` を返す形は E10 で解消する | §1.1・§9.1 | fix-handle-import-from-link |
| admission queue から active へ昇格した handle の waker を鳴らさない。§9.1 は admission 取得で状態を ready にした後で waker を呼ぶとするが、active slot を解放する `release_active`（`src/scheduler.rs`）は queue 先頭の entry を active へ付け替えたあと、その entry の waker を placeholder（`QueuedEntry::waker: Option<()>`。登録する経路が無く常に `None`）として退避するだけで鳴らさない（コメント「placeholder: FEAT-002 が waker.wake() を行う」）。昇格は host が次に poll したとき（`poll` の step 3）に観測する。loop:drift #429 D-115。fix スライスは無い（未設計） | §9.1 | — |
| `CancellationToken::register_waker`（`src/budget.rs`）は waker を保存するだけで、保存の後に `is_cancelled()` を確かめ直さない。`ExecutionHandle::set_waker`（`src/engine.rs`）はこれを呼ぶだけなので、`set_waker` より先に cancel された handle には wake が来ない。§9.1 は登録を「waker保存→ready flag再確認→readyなら即wake」の順とする（ticket 側の `HostCallTicket::register_waker`、`src/host_pending.rs` は確かめ直している）。コードを読んで確かめた（実行での再現はしていない。再現の確認は fix の設計で行う）。fix スライス fix-cancel-token-waker-recheck（todo、未設計）で直す（判断役が選択、PR #451 の Q1=A）。loop:drift #429 D-139 | §8/§9.1 | Slice 5 |
| 同期の `Engine::execute`・`execute_repl_submission`（`src/engine.rs`、crate root の `Engine`）は、同じ `Engine` に他の nonterminal な handle があっても `StartError::ConcurrentRunRequiresPolling` を返さずに開始する。terminal まで poll する `drive_to_outcome` は `Yielded` で `continue` するだけなので、run-turn queue の先頭でない handle は `SchedulerPreempted` の `Yielded` を受け続け、呼び出しが戻らない（例: 同じ `Engine` で handle h1 を `max_fuel: 100` で 1 回 poll して `Yielded` にしたあと、別の context で `execute` を呼ぶ）。variant は `src/scheduler.rs` に定義済みだが検出は配線しておらず、その doc の「同期入口は構造的にこの状況を起こさない」は事実と異なる。fix スライス fix-sync-run-concurrent-handle で直す（`src/scheduler.rs` の variant の doc の誤りも同じスライスで直す。loop:drift #373 D-69） | §9.2 | Slice 3 PR-a（Slice 5 の run-turn FIFO で顕在化） |
| scheduler（`src/engine.rs`、crate root の `Engine`）の handle 経路の cancellation token は execution ごとに作られず、`ExecutionContext` の評価器が持つ 1 つの token（`BudgetLedger` の `cancellation`。`ExecutionContext::new` で作り、`create_execution`・`start`・`execute`・`execute_repl_submission` は据え直さない）を context の寿命の間使い回す。`ExecutionHandle::cancellation_token` はこの token の clone を返し、非 terminal の handle の `Drop` はこれを `cancel()` するので、poll していない `Created` の handle を drop しただけで、その context の以後の execution はすべて最初の checkpoint で `Cancelled` になる（同期の `execute` は `Err(実行がキャンセルされました)`）。前の execution の token の clone を host が保持していて後から `cancel()` した場合も、同じ context の次の execution が止まる。token に登録した waker も次の execution へ持ち越す。fix スライス fix-handle-execution-cancel-token で直す（issue #363） | §8/§9.1/§9.2/§10 | Slice 4 |
| scheduler（`src/engine.rs`、crate root の `ExecutionContext`）の `ExecutionContext` は、§13 の目標に無い公開メソッド `reset_step_budget()` を持つ。中身は `Evaluator::reset_step_budget` → `budget.reset_fuel()` で、同じ ledger の fuel だけを戻す（heap・I/O などの使用量は戻さない）。src・tests に呼び出し元は無い。facade の `embedding::ExecutionContext` には無い。fix スライス fix-scheduler-context-reset-step-budget で直す（loop:drift #373 D-71） | §13 | Slice 1（legacy adapter） |
| budget の使用量を execution ごとに新しく数えない経路がある。§13 は使用量を execution ごとに新しい `BudgetUsage` で数えるとし、§2 の total budget は execution 全体の上限だが、scheduler（`src/engine.rs` の `drive_one_slice` → `Evaluator::begin_execution`、`src/eval.rs`）は context の台帳を execution ごとに作り直さず、`ExecutionHandle::usage`・`PollResult` の usage（`finish_terminal`）と上限の判定が同じ context の前の execution の使用量を含む（同じ context で同じ script を 3 回走らせると fuel が 100・200・300 になる）。facade の `Engine::run`・`run_audited` は台帳を作り直さず、使用量を 0 から数え直して live heap を持ち越す（`rearm_budget_for_repl` → `BudgetLedger::begin_repl_submission`、`src/budget.rs`）。scheduler の差は fix スライス fix-execution-budget-usage-fresh（todo、未設計）で直す。挙動の直し方（execution ごとの台帳の作り直し）はその設計で決める（判断役が選択、PR #451 の Q1=A）。loop:drift #429 D-136 | §2/§9.1/§13 | Slice 3 PR-a（scheduler） |
| scheduler（`src/engine.rs`、crate root の `Engine`）の handle 経路は deadline を execution ごとに据え直さない。deadline は context の評価器が持つ `BudgetConfig.deadline`（絶対の `MonotonicInstant`、`src/budget.rs`）で、`create_execution`・`start`・`execute`・`execute_repl_submission` はこれを新しくしないので、ある execution が `DeadlineExceeded` になったあと、同じ context の次の execution も clock が deadline より前に戻らないかぎり `DeadlineExceeded` になる（main da3b2bf と 852ab6f で一時的な単体テストを回して確かめた: `BudgetConfig::standard`＋`FakeClock` の context で `DeadlineExceeded` のあと、`let ok = 1` の `create_execution`＋`poll` は `DeadlineExceeded`、`Engine::execute` は `Err`〔`kind` が `DeadlineExceeded`〕）。§3・§9.1 は deadline を execution の request の側の budget として扱い、[組み込みAPI仕様](embedding-api.md) §15 EMB-AT-07 は `InternalFailure` 以外の terminal のあと同じ context を再利用できるとする。fix スライス fix-scheduler-deadline-per-execution（todo、未設計）で直す（直し方はその設計で決める）。上の scheduler の `ExecutionRequest` の行は、budget を context 内の評価器が持つ `BudgetConfig` から使うことを書くが、deadline を据え直さないことは名指ししていなかった。fuel の同じ差は D-136 の行（fix-execution-budget-usage-fresh）。判断役が選択（issue #752）、Q1=A | §3/§9.1 | Slice 3 PR-a（scheduler） |
| `for` の Dict・Str の反復列を作る `Value::new_iter_str_list`（`src/value.rs`）は List body の backing（`Vec::with_capacity(要素数)`）を、要素数の検査（`check_collection_elements`）のあと List body（24 + 32 × 要素数）の課金より前に確保する（List body は要素をすべて作ったあとで課金する）。確保は `max_collection_elements` で抑えられる | §5.2 | fix-for-iter-snapshot-charge |
| `builtin_core::dispatch` の builtin のうち新しい String body を作るもの（`upper` / `lower` / `trim` / `split` / `slice`（Str）/ `reverse`（Str）/ `format_time` / `keys` / `type`）と文字列の連結 `+` は、結果を作ってから長さを検査する（§5.3 の「確保の前に確かめる」に対する逸脱）。builtin は `dispatch` が結果を返したあと tree（`src/builtin.rs` の `apply_pure_core_builtin`）・VM（`src/vm.rs` の `exec_builtin`）の `track_result` → `charge_string` で、`+` は tree（`src/eval.rs` の `eval_binop` の結果）・VM（`src/vm.rs` の `binary_add` の結果）の `track_result` で検査する。ただし結果の長さは引数の数に依らず入力の定数倍で抑えられ、上限ちょうどの入力でも結果は `max_single_string_bytes` の約 6.5 倍（`format_time`）までにしかならない。コードで確かめた抑え: `trim`・`slice`（Str）は入力以下（`slice` は途中で文字数 × 4 byte の `Vec<char>` を作る）、`reverse`（Str）は入力と同じ、`split` の各要素は入力以下で要素数は先に `max_collection_elements` で検査する、`upper` / `lower` は Unicode の大小文字の対応で 1 文字が多くとも 3 文字に広がる入力の定数倍、`format_time` は書式の指定子ごとに固定長（`%Y` は多くとも 13 文字）の値へ置き換える書式の定数倍、`keys` の各要素は既存の key と同じ長さ（要素数は先に検査する）、`type` は固定の型名、`+` は両辺の合計で上限の 2 倍以下。再現（main 397a23f の debug ビルド、既定の budget、`ulimit -v 4000000`、tree-walk 版・VM 版とも同じ）: 上限ちょうど（8 MiB）の入力で、`upper`（2 byte の `ΐ`）は 25165824 バイト、`lower`（2 byte の `İ`）は 12582912 バイト、`format_time(-9000000000000000000, "%Y" の繰り返し)` は 54525952 バイト、`s + s` は 16777216 バイトで「文字列の長さが上限を超えました」（exit 1）、`split(s, "")` は要素数の上限で exit 1、`trim` / `slice` / `reverse` は成功し、どれも abort しない。`keys`（4 MiB の key 2 つ）と `type` も成功する。fix スライスは無い（PR #386 の Q2=A。issue #399 で `path_join` を外した） | §5.2/§5.3/§7 | REV-015 Slice 2（string accounting） |
| cooperative host function が返す `HostCallTicket<Value>` は `Send + Sync` でない。`HostCallTicket<T>`（`src/host_pending.rs`）は `Arc<TicketShared<T>>` を持ち `T: Send` のときだけ `Send + Sync` で、`Value`（`src/value.rs`）は `Rc` を含み `!Send` なので、別 thread からの complete はできない。同じ thread（adapter・clock・waker の callback など）か ticket を作った側が complete した結果だけを待てる。loop:drift #420 D-114 | §6.2 | Slice 5 |
| 登録 host function（同期・cooperative）の引数・結果の課金つきの走査（`src/host_function.rs` の `measure_value_charged`）は、node ごとに fuel（1 / node）と cancel・deadline を確かめるが、256 node の chunk 境界を slice yield の可能点にしない。大きな値を渡す・返す 1 回の呼び出しの走査は、slice fuel の 1 回分を §4.2 の有界な超過（値の大きさは collection・string・heap の上限で有界）として扱う（issue #773 の Q12=A。fix-host-function-call-charge の範囲外） | §4.2 | fix-host-function-call-charge |
| `env` の返り値（host の snapshot の値）と `now` の返り値（`Int`）の byte を response bytes に数えない。§6.1 は serialize 形式を [Capability仕様](capability-model.md) が操作ごとに固定するとし、Capability 仕様は environment・clock の形式を定めていないので、今の規則（request 0・response は `input` の成功だけ）のままにしている（fix-context-host-call-charge の範囲外。`env`・`now`・`exit` と未 grant・host error の `input` の host call の回数は、同スライスで capability 判定の前に `max_host_calls` へ数えるようにした） | §2/§6.1 | REV-015 Slice 2（I-O accounting）・C3・C7 |
| transaction の journal が「その入力・execution で作った cell」を見分ける集合 `created_cells`（tree は `SubmissionJournal`（`src/env.rs`）、挿入は `Env::set`。VM は `ReplStackCheckpoint`（`src/vm.rs`）、挿入は `ensure_local_cell`。fix-cow-copy-parity-journal で足した）は heap budget へ課金されない。§10 は「journal自身と旧valueの保持はheap budgetへ課金する」とし、同じ journal の undo entry（tree の `undo_log`、VM の `originals`・`cell_originals`）は `entry_tokens` で 1 件ごとに §5.1 の rollback journal entry（48 byte）を先に課金して commit / rollback でまとめて release するが、`created_cells` の挿入にはトークンが無い。要素は journal を張っている間に作った cell の数だけ増え（tree は `let`・引数などすべての binding、VM は closure に捕捉して昇格した binding）、cell が解放されても commit / rollback まで消えないので、上限は fuel の間接の上限だけになり、heap budget の外のホストのメモリになる（allocator が番地を使い回せば集合は小さく保たれうるが、保証ではない）。main 92f1c47 のコードで確かめた（実行での再現はしていない）。fix スライス fix-journal-created-cells-heap-charge（todo、未設計）で、集合の保持を既存の journal entry と同じ形（先に課金し、超過なら journal を汚さず返す。commit / rollback でまとめて release）で heap budget へ課金する。tree と VM を同じスライスで直す（判断役が選択、loop:drift #529 の D-154 の Q1=A）。課金の単位（§5.1 は allocator に依存しない論理サイズを求めるので、番地の使い回しで課金量が変わらない数え方にする）、課金値と `peak_heap_bytes` の変化の扱い（版・受入基準）、tree はすべての binding・VM は捕捉した binding だけがcell になることによる課金の差の書き方は、そのスライスの設計で spec に書く。loop:drift #529 D-154 | §5.1/§10 | fix-cow-copy-parity-journal |
| Dict リテラルの key が Str でないときの型検査の位置が tree と VM で違う。目標（`## 14` 実装 slice の評価順の項「dict: key → key の型検査 → value → `check_collection`」、§4.1 の lowering 差を fuel 差にしない）は key を評価した直後に型を検査して value を評価しないが、tree はそのとおり（`src/eval.rs` の `Expr::Dict`・index 代入の key 検査）、VM は value を評価してから `OpCode::DictInsert`（`src/vm.rs`）で検査する。このため、エラーで止まったときの committed fuel が 1 違い（`let d = {"a": 1, 2: 3}` は tree 6 / VM 7）、`{2: print("side")}` は tree も VM も同じ `type` エラーだが、tree は value を評価せず、VM は先に `print` の副作用（`side` の出力）を起こす（副作用だけが変わる）。value の評価がエラーになるときはエラーの種別も変わる（`{2: 1 / 0}` は tree が `type`、VM がゼロ除算）。`try` で捕まえたあとも fuel の差が残る。fix-vm-dict-literal-depth-settle（PR #671）の base `69d4d0f` からある取り残しで、PR が作っても広げてもいない。`tests/vm_dict_literal_depth_settle.rs` はこの差のためエラー時の fuel を比較から外し、`tests/vm_parity.rs` の `KNOWN_DIFFS` には載せていない（該当するケースを足していない）。後続スライス fix-vm-dict-key-check-order で直す（PR #671 の審査の引き継ぎ） | §4.1/§14 | fix-vm-dict-literal-depth-settle（取り残し） |
| `input` の結果（`builtin_core::resolve_input`、`src/builtin_core.rs:1962`）・`args()` の各要素（tree `src/builtin.rs:579`、VM `src/vm.rs:4296`）・Str の index 式 `s[i]` の結果の 1 文字（tree `src/eval.rs:4159`、VM `src/vm.rs:3819`）の String body は `Value::str_constant`（`Tracked::constant`。`bytes` 0・台帳への参照なし）で作られ、`track_result` → `charge_string` を通らない。§5.1・§5.2 は新しい String body を live heap へ課金し、§5.3 は長さを確保の前に確かめるとするが、これらの body は live heap・`peak_heap_bytes` と `StringAllocations`・`StringBytes` の counter に数えられず、`max_single_string_bytes` の検査も通らない（`input` の 1 行の長さは adapter の側の上限だけで抑えられ、`args()` は host が渡す引数の長さ、Str の index 式は 1 文字で 4 byte 以下）。`input` の payload は `charge_input_bytes` で I/O として、`args()` の要素数は `check_collection` と `Value::new_list` の List body で数える。main `e6e6b32` のコードで確かめた（実行での再現はしていない）。fuel-bulk-charge-b2（版 `6`）は同じ 3 つの copy の fuel だけを払い（判断 #692-Q2 = A）、heap と counter は変えなかった（実装 PR で `let s = "abc"` に `let c = s[0]` を足した script を実行して確かめた: `StringAllocations`・`StringBytes` は増えない）。後続スライス fix-str-result-heap-track（todo）で直す（fuel-bulk-charge-b2 の設計 PR #692 の審査の引き継ぎ） | §5.1/§5.2/§5.3 | REV-015 Slice 2（string accounting）（取り残し） |
| `catch` で束縛する error 値（`Value::Error`）の `type`・`message` の String body の copy（tree `src/eval.rs:3344`、VM `src/vm.rs:1709` の `error_type().to_string()`・`message().to_string()`）と、index 式 `e["type"]`・`e["message"]` の結果（tree `src/eval.rs:4176`・`:4177`、VM `src/vm.rs:3837`・`:3838` の `Value::str_constant(….clone())`）は、`track_result` → `charge_string` を通らない。§4.1 は新しい String body の copy に `ceil(bytes / 64)` の fuel を課金し、§5.1・§5.2 は live heap へ課金し、§5.3 は長さを確保の前に確かめるとするが、これらの body は fuel を払わず、live heap・`peak_heap_bytes` と `StringAllocations`・`StringBytes` の counter に数えられず、`max_single_string_bytes` の検査も通らない。index 式は Str の index 式と同じ `eval_index` の中の枝だが、VM の `str_index_scan_bytes`（`src/vm.rs:4569`）は Str と Int の組だけを払う。message は識別子の名前などを含み、長さが source に 比例しうる。main `e6e6b32` に前からある穴で、fuel-bulk-charge-b2 は作っても広げてもいない（fuel-bulk-charge-b2 の設計 PR #692 の再審査（head `70e4bf2`）の引き継ぎ。コードで確かめた。実行での再現はしていない）。fuel-bulk-charge-b2 の範囲外で、後続スライス fix-str-result-heap-track（todo）の範囲に足した | §4.1/§5.1/§5.2/§5.3 | REV-015 Slice 2（string accounting）（取り残し） |
| `Value` は `#[derive(Clone)]`（`src/value.rs:771`）で、`Value::Error` の `error_type`・`message`（`:841-845`）と `Value::VmFn` の `name`・`params`（`:818`・`:820`）は `Rc` で共有しない素の `String`・`Vec<String>` なので、これらの値を複製するたび（変数・local・upvalue の読み出し、List・Dict への格納、引数渡し、COW の複製 `detach_list`（`:1164` の `(**list).clone()`）・`detach_dict` の要素の複製など、`Value::clone` を通るすべての経路）に String body が copy される。VM の `MakeClosure` も closure を作るたびに prototype の `name`・`params` を copy する（`src/vm.rs:3211-3216`）。§4.1 は新しい String body の copy に `ceil(bytes / 64)` の fuel を課金し、§5.1・§5.2 は live heap へ課金するが、この copy は fuel の `ceil(bytes / 64)` も `charge_string` も通らず、List の body は要素 1 つを 32 byte としか数えない（`src/budget.rs:873` の `list_body`）。String body として数えるのは `charge_context_baseline`（`src/budget.rs:2804`）の Error の `message` 1 回だけで、VmFn の `name`・`params` はどこにも数えない。そのため error 値・VM の関数値を集めた collection の body は live heap・`peak_heap_bytes`・`max_single_string_bytes` の外に溜まる。message は長さが source や script の値に比例しうる。VmFn の `name`・`params` は識別子で source の長さで有界だが、複製の回数には比例する。tree の `Value::Fn` の名前・引数は `Rc<FnDef>` で共有するので複製では copy しないが、`Stmt::FnDef`・`Lambda` の評価は作るたびに `FnDef` の `name`・`params` を copy し（`src/eval.rs:3602-3603`・`:4068-4069`）、`tree_function`（`src/budget.rs:886`）は header（64 + 16 × captured）だけでこれを数えない。同じく tree の closure の生成は `Env::capture_referenced`（`src/env.rs:355-363`）で捕捉する名前の `String` を instance ごとの `captured` の `HashMap` の key へ copy して保持し（`:359` の `name.clone()`）、`tree_function` は 1 entry を 16 byte と数えるだけで key の body を数えず、copy の fuel も払わない（VM は捕捉を添字の列 `Rc<[u32]>` で持つので該当しない）。VM の `MakeClosure` は prototype（`FunctionPrototype`。`name`・`params`・`captures` を `Rc` の外に持つ）を作るたびに `.cloned()` で丸ごと copy し（`src/vm.rs:3166-3170`。その命令の終わりに捨てる）、そこからさらに `name`・`params` を copy する。String でない body も同じで、tree の `Value::Fn` の `retain_tokens`（`Vec<Rc<HeapToken>>`、`src/value.rs:811`）と VM の `Value::VmFn` の `upvalues`（`Vec<SharedValue>`、`:823`）・`retain_tokens`（`:837`）は `Rc` の外の `Vec` なので `Value::clone` のたびに copy され、§5.1 の `tree_function`・`vm_function`（`src/budget.rs:886`・`:891`）は `Rc` で共有する header に 1 回数えるだけなので、複製した `Vec` は live heap・`peak_heap_bytes` に現れず、copy の仕事も fuel に現れない。`retain_tokens` の長さは自分と transitive な内側の関数・prototype の数、`upvalues` は捕捉の数で、source で有界だが複製の回数に比例する。main `e6e6b32` に前からある穴で、fuel-bulk-charge-b2 は作っても広げてもいない（fuel-bulk-charge-b2 の設計 PR #692 の再審査（head `b31c899`）の引き継ぎで Error の分が挙がり、同じ種類の箇所を洗い直して VmFn の分を見つけた。再審査（head `74341f4`）の引き継ぎで `retain_tokens`・`upvalues` の分が挙がり、`Value` の全 variant を型の形で洗い直して tree の `FnDef` の作るたびの copy を見つけた。再審査（head `55bd23f`）の引き継ぎで tree の `capture_referenced` の key の copy が挙がり、closure を作る経路を呼び出し先の葉までたどり直して VM の prototype の丸ごとの copy を見つけた。洗い直しの探し方は fuel-bulk-charge-b2 の小節の「探し方」。コードで確かめた。実行での再現はしていない）。fuel-bulk-charge-b2 の範囲外で、後続スライス fix-value-owned-string-clone（todo）で直す | §4.1/§5.1/§5.2/§5.3 | REV-015 Slice 2（string accounting）（取り残し） |
| closure を作るたびに、その closure が retain する code object の subtree を全部たどる。VM の `MakeClosure` は `retain_tokens_for_chunk`・`collect_retain_tokens`（`src/vm.rs:812-837`）で自分と transitive な子孫 prototype をたどり、tree の `Stmt::FnDef`・`Lambda` の評価は `referenced_names`（`src/ast.rs:438`。本体で言及される名前の `String` を `HashSet` へ copy する）と `closure_body_subtree_ptrs`（`src/ast.rs:995`）で本体の AST の subtree をたどる。tree の `Env::capture_referenced`（`src/env.rs:355-363`）は捕捉する名前ごとに `get_cell`（`:341-348`）で見えている scope を内側から順にたどり（名前の数 × scope の深さ。`visible_scopes`、`:252-256`）、scope ごとの `HashMap` の検索で名前の UTF-8 を hash する。VM の `MakeClosure` は REPL の journal を張っている間、`select_captured_names`（`src/vm.rs:2396-2418`）が本体の捕捉の名前の表の要素ごとに `globals` の hash の表を名前で引く。どの走査の関数も budget を持たず、走査の長さに比例する fuel は払わない。source で有界だが作る回数に比例する。main `e6e6b32` に前からある穴で、fuel-bulk-charge-b2 は作っても広げてもいない（fuel-bulk-charge-b2 の設計 PR #692 の再審査（head `74341f4`）の引き継ぎで VM の分が挙がり、tree の分は同じ引き継ぎの洗い直しで見つけた。捕捉の名前ごとの検索（tree の `get_cell`、VM の `select_captured_names`）は再審査（head `55bd23f`）の引き継ぎで closure を作る経路を葉までたどり直して見つけた。コードで確かめた。実行での再現はしていない）。fuel-bulk-charge-b2 の範囲外で、後続スライス fix-closure-creation-walk（todo）で直す | §4.1/§5.1 | REV-015 Slice 6（retained code）（取り残し） |
| tree の `Env::journal_scope_entry`（`src/env.rs:190-217`。journal を張っている間に `Env::set`（`:294`）・`set_shared`（`:307`）が binding を足す・置き換えるたびに呼ぶ）は binding の名前の `String` を copy する。呼ばれるたびに `:194` の `name.to_string()` で検索用の key を作り（すでに記録した（scope, 名前）の組でも copy してから捨てる）、新しい組では `seen_scope_entries` の key（`:209`）と `UndoEntry::ScopeEntry` の `name`（`:212`）として commit / rollback まで保持する。§10 は journal 自身の保持を heap budget へ課金するとし、§5.1 の rollback journal entry は「48 + 保持する旧 value の到達 payload」だが、heap に数えるのは entry の 48 byte（`new_journal_entry_token`）だけで、名前の body は live heap・`peak_heap_bytes` に現れず、copy の仕事も §4.1 の `ceil(bytes / 64)` の fuel を払わない。名前は識別子で source の長さで有界だが、journal の entry の数（binding を足す・置き換える回数）に比例して保持する。同じ `Env::set`・`set_shared` が名前を scope の `HashMap` の key へ copy して保持する分（`:297`・`:308`。cell の 32 byte だけを数える）は冒頭の未実装範囲の §4.1 の行の既知の例にある。main `e6e6b32` に前からある穴で、fuel-bulk-charge-b2 は作っても広げてもいない（fuel-bulk-charge-b2 の設計 PR #692 の再審査（head `1623b13`）の引き継ぎ。コードで確かめた。実行での再現はしていない）。VM にも同じ形の穴がある: `charge_scope_entry`（`src/vm.rs:2305-2323`。journal（`repl_stack_checkpoint`）を張っている間に `charge_heap_binding`（`:2355`）・`register_global`（`:2848`）などが binding のたびに呼ぶ）は、呼ばれるたびに `:2309` の `name.to_string()` で検索用の key を作り（記録済みの組でも copy してから捨てる）、新しい（scope, 名前）の組では `scope_entry_keys` の key（`:2319`）として commit / rollback まで保持するが、heap に数えるのは `rollback_journal_entry(0)` の 48 byte だけである。同じ `register_global` が名前の `String` を `globals` の key として保持する分（`:2859`。課金は `CAPTURED_CELL` の 32 byte だけ）も名前の body を数えない。VM の分も main `e6e6b32` に前からあり、fuel-bulk-charge-b2 は作っても広げてもいない（PR #692 の審査（head `5e1970e`）の引き継ぎ。コードで確かめた。実行での再現はしていない）。fuel-bulk-charge-b2 の範囲外で、後続スライス fix-env-binding-name-copy（todo。scope の key の copy と VM の `scope_entry_keys`・`globals` の key も同じスライスで直す）で直す | §4.1/§5.1/§10 | REV-015 Slice 2（string accounting）（取り残し） |
| CLI の REPL（tree の `run_repl`・VM の `run_repl_vm`、`src/main.rs`）は、`Engine::compile` に渡す前の継続入力の buffer を予算・source の上限なしで lex・parse する。行を読むたびに `is_incomplete`（`Lexer::new(input).tokenize()`）が buffer 全体を lex し直し、EOF では `finish_repl_at_eof` が buffer を lex・parse する。どちらも CLI の budget（`budget_env`、`TSUMUGI_MAX_*` を含む）を見ず、`end` で閉じない入力は compile にも link・run の台帳にも届かないまま buffer が伸びる（1 行の長さも `read_stdin_line` が限らない）。§4.1 は root source の compile を含む実行の仕事を予算で止め、§13 は CLI の上書きを REPL を含む全経路へ当てるとする。compile-parse-budget（範囲 5.）は compile に渡したあとの経路だけを扱い、この経路は範囲外。[組み込みAPI仕様](embedding-api.md) の逸脱一覧の `is_incomplete`・`finish_repl_at_eof` の行は §12 の Lexer・Parser の直接呼び出しの差で、予算の外にあることはこの行が持つ。compile-parse-budget の設計 PR #760 の審査の引き継ぎで、main `5d5830e` のコードを読んで確かめた（実行での再現はしていない）。同じ性質（CLI の入力を compile の台帳より前に予算の外で読む）の経路として、file と stdin（`-`）の SCRIPT も root source を上限なしで全部読み切ってから `Engine::compile` に渡す: `read_source_file`（`src/main.rs:249-257`、`fs::read_to_string`）と `read_stdin_source`（`:260-267`、`read_to_string`）は `budget_env` を見ず、`TSUMUGI_MAX_SINGLE_SOURCE_BYTES`・`TSUMUGI_MAX_SOURCE_BYTES` を超える入力（終わらない stdin を含む）も memory に溜める（上限は読み切ったあとの link で初めて当たる（compile-parse-budget の実装後は compile））。§5.3 は長さを確保の前に確かめるとする。PR #760 の再審査の 2 件目の引き継ぎで、main `5d5830e` のコードを読んで確かめた（実行での再現はしていない）。どちらも fix-cli-input-budget で直す | §4.1/§5.3/§13 | 既存の挙動（REPL の継続入力と file・stdin の読み込み。E7 より前から） |

## 未実装範囲（目標仕様 §1〜§13 のうち未着手・延期中）

| 未実装範囲 | 対象の節(§) | 備考 |
|---|---|---|
| closure の capture の連鎖（`f = fn() g() end` で前の関数値を capture し続ける）の破棄による host stack 枯渇の防止。関数値の深度は 0 と数える（[次期意味論・実装決定](semantic-decisions.md) §21.3）ため、値のネスト深度上限では防げず、20 万段の連鎖の破棄で tree-walk 版・VM 版とも abort する（exit 134） | [次期意味論・実装決定](semantic-decisions.md) §21 | fix-closure-capture-chain-stack |
| 関数本体・callback 本体の中での cooperative host-call の Pending yield と audit drain queue 上限の yield。どちらもトップレベル（driver 上の呼び出しの外）の文/反復境界だけで判定し、関数本体の中で Pending を返す adapter は `may_yield = false` の規約違反（catch 不能 `InternalControl`）になる | §4.2/§6.2 | §14「tree-expr-continuation 実装スライス」の逸脱（audit drain queue は [決定性・実行時監査仕様](determinism-and-audit.md) の逸脱一覧にも B-2 として記載） |
| callback なし bulk builtin の chunk 境界での slice yield の残り（fuel-bulk-chunk-yield で `join` / `contains`（List）/ `sort` の走査・描画キーは tree の poll 経路で 256 要素・16 KiB の chunk 境界を yield 可能点にした）。(1) 結果の要素数 n を 1 回で払う bulk builtin（`range` / `keys` / `values` / List の `reverse` / List の `slice` / `split`・COW の複製、fuel-bulk-charge-a の版 `3`）は slice fuel の 1 回分が n になり、区切りが生じない。UTF-8 payload を払う操作（Str の `slice` / `reverse`・`upper` / `lower` / `trim` / `replace` / `split` の走査・連結 `+`・f-string・文字列 literal など、fuel-bulk-charge-b の版 `4`）も、走査する Str と結果の body の `ceil(bytes / 64)` をそれぞれ 1 回で払うので同じ。(2) スカラー要素（`Str` / `Int` / `Float` / `Bool` / `Null`）の List への `join` と revision 0.20 以下の `sort` の描画キーの生成、`Int` / `Float` / `Bool` / `Null` の要素の List への `contains`（と、要素か探す値の一方が空の `Str` の組）は、要素の描画・等価判定が fuel を課金しないので chunk 境界があっても slice fuel では yield せず、1 回分を §4.2 の超過（collection / string 上限で有界）として扱う（Q4 = A）。`Str`（両方が空でない組）・error 値の要素の `contains` は、版 `7`（fuel-bulk-charge-b3）から等価判定が要素ごとに比較の fuel（`ceil(min(左, 右の byte 長) / 64)`）を払うので、slice fuel の消費が chunk 境界で見え、その境界で yield しうる（List・Dict の要素は前から複合 node ごとに 1 を払う）。版 `4` の `join` は区切りの走査を呼び出しの最初に 1 回、結果の body の copy を結果の確定後に 1 回払い、chunk の途中では払わないので、(2) は版 `4` でも変わらない。(3) 1 つの値の描画（`to_str`、`join` の 1 要素）と `replace` / `path_join` は段階実行にしていない。chunk 前の確認は従来どおり各 charge の前の deadline / cancel だけ | §4.1/§4.2 | (1) の 1 回で払う部分は、chunk 境界の yield が要り、fuel-bulk-chunk-yield の延期のまま（未設計）。(2) は要素の描画の fuel（下の §4.1 の行の `join` の要素の描画）が入った後（比較・等価判定の fuel は fuel-bulk-charge-b3 で入った）。(3) は未設計 |
| VM の式レベル continuation（VM の slice yield と continuation parity） | §9.3 | Slice 6（VM が experimental の間） |
| script / host の明示 yield（`YieldReason::ExplicitYield`）。型はあるが trigger を配線していない | §9 | — |
| §4.1 課金表のうち、入っていない fuel の課金点。fuel が入っているのは次の正の一覧だけである: 主要 charge point（F-2c、版 `2`）、collection element の走査・copy・生成（`map` / `filter` / `each`・`range` / `keys` / `values` / List の `slice` / List の `reverse` / `split`・COW の複製・`for` の Dict・Str の反復列。fuel-bulk-charge-a、版 `3`）、UTF-8 payload の `ceil(bytes / 64)`（fuel-bulk-charge-b、版 `4`）: `BudgetLedger::charge_string` を通る新しい String body の copy（`track_result`・`Value::new_iter_str_list`）、Str の走査の共有 helper（`builtin_core::charge_str_scan` / `BudgetLedger::charge_utf8_scan`）を通る builtin（`len`（Str。`len(識別子)` の fast path を含む）・Str の `contains`・`starts_with` / `ends_with`・`to_int` / `to_float`・`upper` / `lower` / `trim`・Str の `slice` / `reverse`・`replace`・`split`・`path_join`・`format_time` の書式・`join` の区切り）と Str の index 式 `s[i]`、I/O の 5 関数（`charge_input_call`・`charge_input_bytes`・`charge_output`・`charge_host_call_request`（filesystem builtin の書き込む内容と path）・`charge_host_response_bytes`）、source（root・import）の `ceil(bytes / 64)`（`BudgetLedger::charge_source`。link の台帳と execution の台帳の両方）、AST node の 1 / node（run の `Link` フェーズの `charge_link_graph` で root と新しく展開した各 module の parse 済みの program（import 文を含む）の node 数の和を 1 回で、`Engine::link` で root と import の module の node 数を。fuel-bulk-charge-c、版 `5`）、Dict の key の copy（共有 Dict の最初の書き込みの複製 `Value::detach_dict` の各 key の `ceil(bytes / 64)` の和、index 代入 `assign_index` の key と Dict literal の key の copy。tree の式 frame の経路・再帰の経路と VM の `DictInsert`）と Dict の key の検索（Dict の index `d[k]`・`has_key`・Dict の `contains`・index 代入と Dict literal の key の検索。検索の前に key の byte 長の `ceil(bytes / 64)`）、`env(k)` の key（`HostCallAttempt` の後・Environment の authority の検査の前）、`track_result` を通らない結果の String body の copy の fuel だけ（`input` の結果は byte の側の課金（`charge_input_bytes`）の直後、`args()` の各要素、Str の index 式 `s[i]` の結果の 1 文字。`StringAllocations`・`StringBytes`・heap は数えない）（fuel-bulk-charge-b2、版 `6`）、値どうしの比較・等価判定の中の Str の走査（`BudgetLedger::values_equal` の Str の組・error 値の `type` と `message` の組・Dict の key の組、`TotalOrder::compare_budgeted` の Str の組・Dict の key の組、revision 0.20 以下の `sort` の描画キーの比較。比較 1 回ごとに、比べる前に `ceil(min(左, 右の byte 長) / 64)`（`BudgetLedger::charge_str_compare`）。共有 backing（同じ `Rc`）の Str も同じ値）、`list_dir` の整列の価格（整列後の並び `s_1, …, s_n` の `(Σ ceil(min(len(s_i), len(s_{i+1})) / 64)) × ceil(log2 n)`（`builtin_core::list_dir_sort_fuel`）を両 engine が `charge_host_response_bytes` の直後に 1 回で払う。**整列後の並びで決まる価格であって比較の実回数の上限ではない**。adapter の返す順にも std の整列の比較回数にも依らず、実際の比較との差は名前の数の上限で抑えられた §4.2 の有界な超過）、`sort` の整列の比較の回数と組（自前の安定マージソート `builtin_core::stable_merge_sort_by` の手順で決まり、std の実装に依らない）（fuel-bulk-charge-b3、版 `7`）、登録 host function（同期・cooperative）の引数・結果の課金つきの走査の 1 / node（Value node と Dict の key）と request / response の byte の UTF-8 payload の `ceil(bytes / 64)`（`charge_host_call_request`・`charge_host_response_bytes`）と descriptor の `HostCost` の fuel（fix-host-function-call-charge、版 `8`）。**それ以外で UTF-8 を走査・copy する操作は課金していない。** 既知の例（網羅ではない）: `input` の結果・`args()` の各要素・Str の index 式の結果の heap・`StringAllocations`・`StringBytes` の追跡（fuel は版 `6` で払う。冒頭の逸脱一覧の行）、`catch` で束縛する error 値の `type`・`message` の String body の copy とその index 式 `e["type"]`・`e["message"]` の結果（冒頭の逸脱一覧の行）、error 値（`type`・`message`）と VM の関数値（`name`・`params`）を複製するたびの String body の copy、関数値を作るたびの `name`・`params`・捕捉する名前（tree の `captured` の key）・VM の prototype の copy（冒頭の逸脱一覧の行）。closure を作るたびの code object の subtree の走査（tree の `referenced_names` の名前の copy と、捕捉の名前ごとの scope・`globals` の検索を含む。冒頭の逸脱一覧の行）。binding の名前の `String` を scope の `HashMap` の key へ copy して保持する分（tree の `Env::set`・`set_shared`、`src/env.rs:297`・`:308`。cell の 32 byte だけを数え、key の body は heap にも fuel にも数えない。closure に限らずすべての binding に当たる）と、journal を張っている間の `Env::journal_scope_entry` と VM の `charge_scope_entry`（`src/vm.rs:2305-2323`）の名前の copy と保持、VM の `register_global` が名前を `globals` の key として保持する分（`src/vm.rs:2859`）（冒頭の逸脱一覧の行）。ほかに、監査の値の serialize、`join` の要素の描画の per-element の fuel も課金していない。run のたびに graph の全 module を parse し直す仕事のうち、context の展開済みの表にあって展開しない module（cache hit）の分も課金していない（網羅ではない）。root source の `ceil(bytes / 64)` と AST node の 1 / node は compile の台帳（facade の `CompileOptions.budget`、scheduler は §3.1 の既定の上限）で払う（compile-parse-budget、版 `7` のまま）。lex・parse の途中では止まらない（lex の前の上限で仕事を抑え、AST node の fuel は parse の後。網羅ではない） | §4.1 | `catch` で束縛する error 値の `type`・`message` の copy とその index 式の結果は fix-str-result-heap-track（todo、PR #692 の再審査の引き継ぎ）、error 値と関数値の複製ごと・関数値の生成ごとの owned body の copy は fix-value-owned-string-clone（todo、PR #692 の再審査（`b31c899`・`74341f4`・`55bd23f`）の引き継ぎ）、closure を作るたびの走査は fix-closure-creation-walk（todo、PR #692 の再審査（`74341f4`・`55bd23f`）の引き継ぎ）、binding の名前の scope の key の copy と journal の名前の copy・保持（tree と VM）・VM の `globals` の key の保持は fix-env-binding-name-copy（todo、PR #692 の再審査（`1623b13`）と審査（`5e1970e`）の引き継ぎ）、監査の serialize（登録 host function の監査の値を含む。audit-host-function-scope の Q19=A）と `join` の要素の描画・cache hit の module の parse し直しは未設計 |
| scheduler の `Engine::compile`（`src/engine.rs`）が budget を受け取らず、root source の lex・parse を止める上限が host の選べない §3.1 の既定の上限に固定されている。context の budget が既定より厳しくても、compile は既定の上限まで lex・parse する（仕事は既定の上限で有界）。host が値を選べる入口は facade の `CompileOptions.budget` だけである（compile-parse-budget の判断 Q4 = A。判断役が選択（PR #760）） | §4.1・§5.3 | [組み込みAPI仕様](embedding-api.md) の E10（facade と scheduler の統合）で直す（発生スライスは compile-parse-budget） |
| §7 規則5 の「response が不明なまま adapter を detach した場合は response 予約を全額 commit する」。response の byte は受け取った後に `charge_host_response_bytes` で払い、`start` の前に予約しない（guard は台帳を `&mut` で借りるので yield をまたげず、予約を持ったまま外部効果を始める経路も無い）。必要になったスライスが形を決める | §7 規則5 | —（未実装範囲。budget-reservation-settle の範囲外） |
| deadline の timer による waker の通知。§9.1 は deadline timer が状態を ready にした後で waker を呼び、host の busy-poll を不要とするが、deadline は poll の checkpoint（`src/engine.rs` の `checkpoint_terminal`）でしか観測せず、deadline に waker を結ぶ timer が無い（`src/engine.rs`・`src/scheduler.rs`・`src/host_pending.rs`・`src/budget.rs`）。`HostCallPending`・`AdmissionQueued` で待つ handle と、監査の ack を待つ handle（`AuditBackpressure`）は、host が poll しない限り deadline の到達に気づけない。admission の昇格の wake（逸脱一覧の D-115 の行）とは別。loop:drift #429 D-138 | §9.1 | 未設計 |

## 1. 位置づけ

本文書は、[Tsumugi Manifesto](manifesto.md)と[ロードマップ](roadmap.md)のうち、マニフェスト実現ロードマップ Phase 3「包括的な実行予算」とPhase 4「協調実行と負荷制御」の実装仕様を定める。既存のstep上限、collection上限、call・AST・import深度上限を土台として再利用する。各スライスの状態は[`slices.toml`](slices.toml)、目標に対する現在の逸脱と未実装範囲は冒頭の逸脱一覧と未実装範囲の 2 表を見る。

本文書は次の既存仕様と一体で実装する。

- [組み込みAPI仕様](embedding-api.md): Phase 1/2のEngine、compile/link、source identity、terminal channelの先行契約
- [Capability Model仕様](capability-model.md): Phase 2のfilesystem、env、clock、stdio、process、host functionのdeny-by-default権限境界
- [決定性・実行時監査仕様](determinism-and-audit.md): Phase 5/6の規範backend、注入host、audit event、record/replay
- [次期意味論・実装決定](semantic-decisions.md): 次期言語挙動、CLI、canonical error、catch可否

本文書のbudgetはsecurity sandboxではない。敵対的scriptを扱う場合は、別process、container、cgroup、OSのCPU・memory・time制限を併用する。

### 1.1 Phase 1/2先行実装との統合規則

Phase 1/2は本書の最終公開型の内部subsetとして実装する。先行実装専用の公開budget/state/poll型を作らず、本文書がPhase 3/4の最終契約である。

- `ExecutionRequest.budget`は最初から本書の有限`BudgetConfig`とし、独立したoptional deadline fieldや無制限sentinelを設けない。Phase 1/2でmeter未接続部分を内部bootstrapとして段階実装しても、その型をpublic stable APIにしない。
- `ExecutionState`は本書の`Created` / `Linked` / `Ready` / `Running` / `Yielded(YieldReason)` / `Paused(PausedState)` / `Terminal`だけを公開する。`Suspended`等の先行enumを作らない。
- `ExecutionOutcome`はterminal payloadの正本として維持し、`ExecutionState::Terminal`から同じoutcomeを参照する。stateとoutcomeでterminal理由を二重定義しない。poll中のlink失敗を表す`ExecutionOutcome::LinkError { error: LinkError, usage: BudgetUsage }`を使う。resolver denial/host error、link中budget/deadline/cancelはそれぞれ`Denied` / `HostError` / `BudgetExceeded` / `DeadlineExceeded` / `Cancelled`へmapし、module parse/compile、cycle、depth、symbol/arity mismatchだけを`LinkError`にする。
- Phase 1の`Engine::start(&LinkedScript, ...)`はLinkedから開始する互換入口として残せる。source/import予算を含む入口は`Engine::create_execution(&CompiledScript, ...)`でCreatedから開始し、linkを同じhandleで進める。
- Phase 1のcontext/handleに対する`!Send + !Sync`保証を維持する。engine内部scheduler stateとwake handleだけを`Send + Sync`にし、公開`ExecutionHandle`を別threadへ移動しない。
- AUD-024は本文書第10節の全language-state transactionを最初から最終契約とする。prefix commitや「terminal failureでもrollbackしない」という先行公開契約を設けない。

これらは同一実装系列で切り替え、同じbuildへ旧型と最終型、旧状態機械と最終状態機械を併存させない。

## 2. 用語と不変条件

| 用語 | 定義 |
|---|---|
| execution | 1個のroot scriptを、1個の`ExecutionContext`と不変の設定でterminalまで進める単位 |
| total budget | execution全体で消費できる資源上限。yield・pause・host call待ちを跨いで補充しない |
| slice | 1回の`poll`で実行を許可する量。公平性のための量子であり、total budgetではない |
| fuel | backend非依存の論理実行量。実時間やVM opcode数そのものではない |
| heap | executionから到達可能な論理allocationのlive byte数。OS allocatorの実測値ではない |
| reservation | 副作用・allocation前に上限内の枠を確保した状態 |
| terminal | `Completed`、`Exited`、`Denied`、`LinkError`、`RuntimeError`、`HostError`、`BudgetExceeded`、`DeadlineExceeded`、`Cancelled`、`AuditFailure`、`InternalFailure`、`RecordFailure`、`ReplayMismatch`のいずれか。terminal後は再開できない |
| yield | 非terminalの協調停止。continuationを保持し、再度`poll`できる |
| pause | hostの明示要求による非terminal停止。`resume`までschedulerへ戻さない |
| host call | capability境界を越えるclock、env、stdio、filesystem、process、登録host function等の呼出し |

次を全実装の不変条件とする。

1. すべてのexecutionは有限の`BudgetConfig`を持つ。無制限値を表すsentinelは提供しない。
2. total budgetのusageはyield・pause・resumeを跨いで単調に維持する。live heapだけは解放により減少できる。
3. budget超過、deadline、cancel、audit失敗はscriptの`try` / `catch`から捕捉できない。
4. terminal遷移は1回だけであり、terminal後の`poll`、`resume`、context変更は`HandleError::Terminal`を返す。
5. backend内部の実装量ではなく、本文書の論理charge pointを課金する。treeとVMで同じscript・同じ入力・同じbudgetなら同じcharge列になる。
6. capability、budget上限、deadline、注入host、redaction policy、backend、root source、linked importはexecution作成後に変更しない。

## 3. 公開データ型

以下は実装時にそのままRustの公開型へ落とす擬似定義である。field名と単位は公開契約とする。

```rust
pub struct BudgetConfig {
    // 論理accounting契約（§5.1の論理サイズ表の版）。§3.1のとおり3だけを受理する。
    pub heap_accounting_revision: u32,
    // §4.1課金表の版（§3.1）。
    pub fuel_accounting_revision: u32,

    // 論理fuel unit
    pub total_fuel: u64,

    // logical byte / count
    pub max_live_heap_bytes: u64,
    pub max_string_allocations: u64,
    pub max_string_bytes: u64,
    pub max_single_string_bytes: u64,
    pub max_source_count: u32,
    pub max_source_bytes: u64,
    pub max_single_source_bytes: u64,
    pub max_import_count: u32,
    pub max_import_bytes: u64,
    pub max_collection_elements: u64,

    // call count / payload byte
    pub max_input_calls: u64,
    pub max_input_bytes: u64,
    pub max_output_calls: u64,
    pub max_output_bytes: u64,
    pub max_host_calls: u64,
    pub max_host_request_bytes: u64,
    pub max_host_response_bytes: u64,
    pub max_host_call_bytes: u64,

    // 注入MonotonicClockと同じclock domainの絶対時刻。単位はns。
    pub deadline: MonotonicInstant,
}

pub struct BudgetCounters {
    pub fuel: u64,
    pub string_allocations: u64,
    pub string_bytes: u64,
    pub source_count: u32,
    pub source_bytes: u64,
    pub import_count: u32,
    pub import_bytes: u64,
    pub input_calls: u64,
    pub input_bytes: u64,
    pub output_calls: u64,
    pub output_bytes: u64,
    pub host_calls: u64,
    pub host_request_bytes: u64,
    pub host_response_bytes: u64,
    pub host_call_bytes: u64,
}

pub struct BudgetPeaks {
    pub single_string_bytes: u64,
    pub single_source_bytes: u64,
    pub collection_elements: u64,
}

pub struct BudgetUsage {
    pub committed: BudgetCounters,
    pub reserved: BudgetCounters,
    pub live_heap_bytes: u64,
    pub reserved_heap_bytes: u64,
    pub peak_heap_bytes: u64,
    pub peaks: BudgetPeaks,
}

pub struct BudgetExceeded {
    pub resource: BudgetResource,
    pub limit: u64,
    pub used: u64,
    pub reserved: u64,
    pub requested: u64,
    pub unit: BudgetUnit,
    pub phase: ExecutionPhase,
}

pub enum BudgetUnit {
    Fuel,
    Bytes,
    Count,
    Elements,
}

pub enum BudgetResource {
    Fuel,
    HeapBytes,
    SingleStringBytes,
    StringAllocations,
    StringBytes,
    SingleSourceBytes,
    SourceCount,
    SourceBytes,
    ImportCount,
    ImportBytes,
    CollectionElements,
    InputCalls,
    InputBytes,
    OutputCalls,
    OutputBytes,
    HostCalls,
    HostRequestBytes,
    HostResponseBytes,
    HostCallBytes,
}

pub enum ExecutionPhase {
    Compile,
    Link,
    Run,
    HostCall,
    Commit,
}

#[derive(Clone)]
pub struct ExecutionRequest {
    pub execution_id: ExecutionId,
    pub capabilities: CapabilitySet,
    pub arguments: Arc<[String]>,
    pub budget: BudgetConfig,
    pub cancellation: CancellationToken,
}

impl ExecutionRequest {
    pub fn new(
        execution_id: ExecutionId,
        capabilities: CapabilitySet,
        budget: BudgetConfig,
    ) -> Result<Self, ConfigError>;
    pub fn arguments(self, values: impl Into<Arc<[String]>>) -> Self;
    pub fn cancellation(self, value: CancellationToken) -> Self;
}
```

`ExecutionRequest`は必ず有限の`BudgetConfig`を所有する。deadlineは`BudgetConfig.deadline`だけに存在し、requestに独立したoptional fieldを持たせない。constructorはclock domain、accounting revision、deadlineが作成時点より後であることを検証する。

resourceを3種類に分類する。

- **cumulative**: Fuel、StringAllocations/Bytes、SourceCount/Bytes、ImportCount/Bytes、Input/Output/Host各count/bytes。成功時に`committed`へ加算し、通常は減らさない。
- **live**: HeapBytes。reserve/commit/releaseと`live_heap_bytes` / `peak_heap_bytes`で管理する。
- **per-item**: SingleStringBytes、SingleSourceBytes、CollectionElements。各1 objectのcandidate size/cardinalityだけを上限と比較し、成功時は累積加算せず`BudgetPeaks`を`max(old, candidate)`で更新する。文字列・sourceは同時に対応するcumulative bytesへ、collection backingはheapへ課金する。

`max_collection_elements`は**1個のListまたはDictの要素数**上限であり、execution内で生成した全要素数の累積ではない。List/Dict literal、push、新規Dict key、map/filter等の結果を変更前のcandidate cardinalityで検査する。Stringはcollection扱いせずsingle/string bytesで制御する。

per-item超過時の`BudgetExceeded`は`used = 0`、`reserved = 0`、`requested = candidate size/cardinality`、`limit = per-item limit`とする。成功したper-item検査は`BudgetCharged`を発行せず、Terminal/Yieldedの`BudgetUsage.peaks`で観測する。したがって監査delta総和との一致要件はcumulativeとlive resourceに適用し、per-itemはpeak一致を検査する。

`MonotonicInstant`は注入した`MonotonicClock`だけが生成するopaqueな`u64` nanosecond tickである。異なるclock instanceから作られたdeadlineを渡した場合、execution作成を`ConfigError::ForeignClock`で拒否する。`now >= deadline`をdeadline到達とする。pause、admission queue、host call待ちの時間もdeadlineに含める。

### 3.1 既定値

`BudgetConfig::standard(clock)`は`clock.now() + 30 s`をdeadlineとし、次を設定する。addition overflowまたはclock errorならconfig生成を失敗させる。

| field | 既定値 |
|---|---:|
| `heap_accounting_revision` | 3 |
| `fuel_accounting_revision` | 8 |
| `total_fuel` | 20,000,000 fuel |
| `max_live_heap_bytes` | 64 MiB |
| `max_string_allocations` | 1,000,000 |
| `max_string_bytes` | 64 MiB |
| `max_single_string_bytes` | 8 MiB |
| `max_source_count` | 1,025（root 1 + import 1,024） |
| `max_source_bytes` | 16 MiB |
| `max_single_source_bytes` | 2 MiB |
| `max_import_count` | 1,024 |
| `max_import_bytes` | 16 MiB |
| `max_collection_elements` | 1,000,000 |
| `max_input_calls` | 10,000 |
| `max_input_bytes` | 8 MiB |
| `max_output_calls` | 10,000 |
| `max_output_bytes` | 8 MiB |
| `max_host_calls` | 10,000 |
| `max_host_request_bytes` | 8 MiB |
| `max_host_response_bytes` | 16 MiB |
| `max_host_call_bytes` | 24 MiB |

`MiB`は1,048,576 byteである。`heap_accounting_revision != 3`は`ConfigError::UnsupportedHeapAccountingRevision(u32)`でexecution作成前に拒否する（版`1`は§5.1の bytecode chunk の行に side table の項が無い表。版`2`で足した。[決定性・実行時監査仕様](determinism-and-audit.md)「audit-vm-slice-fuel-a 実装スライス」の「chunk の heap の課金の再設計」の決定記録 Q3=A。判断役が選択（PR #576）。版`3`で bytecode chunk の行に定義の時点の捕捉の名前の列の項を、VM function instance の行に定義の時点の捕捉の名前の項を足した。同「vm-parity-binding-journal-heap 実装スライス」の「名前の列と closure ごとの集合の課金の再設計」、needs-design issue #633 の判断 Q1=A・Q2=A）。すべての上限は0を許し、該当操作を最初から禁止できる。deadlineだけは作成時点より後でなければならない。

`fuel_accounting_revision`は§4.1の課金表（charge pointと課金値）の版である。`heap_accounting_revision`が§5.1の論理サイズ表の版であるのと対称で、`BudgetConfig`が`u32`で保持し、`BudgetConfig::standard`は既定を現行版にする。課金表を変える変更（charge pointの追加・課金値の変更）はこの値を1つ上げ、同時に受理する版を新版だけへ更新する（`heap_accounting_revision`と同じく、受理しない版はexecution作成前に`ConfigError`で拒否する）。会計版の不正は、どのfield（heapかfuelか）が不正かを呼び出し側が区別できる形のconfig errorで返す。heapは`ConfigError::UnsupportedHeapAccountingRevision(u32)`、fuelは`ConfigError::UnsupportedFuelAccountingRevision(u32)`で、値は指定された版である（§14「F-2 の sub-slice 分割」の判断Q3=A。判断役が選択（PR #470））。現在の差は冒頭の未実装範囲を見る。旧版の課金を再現する互換経路は持たない（alphaにつき後方互換無保証、旧版指定は拒否されるのであって旧課金で動くのではない）。fuelの会計版をこの専用fieldに分離するのは、`language_revision`（§17.8の全順序化などscriptから観測できる言語挙動の版）と会計の版を混ぜないためである。したがってfuel課金の変更で`language_revision`はbumpしない。初期版は`1`（F-1までの課金）。現在版は`8`で、§4.1の主要charge point（statement・expression・operation・invocation・loop iteration・host call attempt、版`2`）に、collection elementの走査・copy・生成（`map` / `filter` / `each`、`range` / `keys` / `values` / Listの`slice` / Listの`reverse` / `split`、COWの複製、`for`のDict・Strの反復列、版`3`）の課金と、UTF-8 payloadの`ceil(bytes / 64)`（新しいString bodyのcopy、Strの引数を走査するbuiltinとStrのindex式の走査、stdio・filesystem builtinのrequest / response payload、版`4`）の課金と、source（root・import）のUTF-8 payloadの`ceil(bytes / 64)`とcompile・import link中のAST node（1 / node）の課金（版`5`）と、Dictのkeyのcopy・検索、`env`のkey、`input`・`args()`・Strのindex式の結果のString bodyのcopyのUTF-8 payload（`ceil(bytes / 64)`）の課金（版`6`）と、値どうしの比較・等価判定の中のStr・Dictのkey・error値の文字列の走査（比較1回ごとに`ceil(min(左, 右のbyte長) / 64)`）と`list_dir`の整列の価格の課金、`sort`の整列を自前の安定マージソート（比較の回数と組がその手順で決まる）にしたこと（版`7`）と、登録host function（同期・cooperative）の引数・結果の課金つきの走査（1 / node）とrequest / responseのbyteのUTF-8 payload（`ceil(bytes / 64)`）とdescriptorの`HostCost`のfuel（版`8`）を足したものである（§14「F-2c 実装スライス」「fuel-bulk-charge-a 実装スライス」「fuel-bulk-charge-b 実装スライス」「fuel-bulk-charge-c 実装スライス」「fuel-bulk-charge-b2 実装スライス」「fuel-bulk-charge-b3 実装スライス」「fix-host-function-call-charge 実装スライス」。入った課金点の正の一覧と、課金していない範囲は冒頭の未実装範囲の§4.1の行）。既定`total_fuel`は版`8`の課金で代表script集合を測り、それが通る最小の切りの良い値にした（20,000,000のまま通る）。§4.1の「List / Dictの深度の読み直し」は版`1`に含める（そう決めた理由は§14「fix-value-depth-settle-quadratic 実装スライス」の決定記録を見る）。

## 4. Fuel課金

### 4.1 課金表

| charge point | charge | 備考 |
|---|---:|---|
| statementへ入る | 1 | 到達しないstatementは課金しない |
| expressionへ入る | 1 | literal、変数参照、call式を含む |
| unary / binary / compare / index / assignmentの論理operation | 1 | operandのexpression chargeとは別 |
| language-level function invocation | 5 | user function、lambda、core builtin、callbackで共通 |
| loop iteration開始 | 2 | condition・iterable・bodyのchargeとは別 |
| host call attempt | 10 | 許可・拒否・host errorのいずれでも課金する |
| collection elementを走査・copy・生成 | 1 / element | `map`、`filter`、`sort`、比較、serialize、登録host functionの引数・resultの走査等 |
| List / Dictの深度の読み直し | 1 / 読み直した子 | index代入・`pop`で最大深度の子がいなくなり、残った子（Listの要素・Dictの値）の保存済み深度を全部読み直すときだけ（[次期意味論・実装決定](semantic-decisions.md) §21.3）。値を変える前（COWの複製の前）に課金する。同じ深度の子が残る取り除きと、値を作るときの深度の要約・検査は0 |
| UTF-8 payloadをscan・copy・encode/decode | `ceil(bytes / 64)` | 0 byteは0。string、source、I/O、host payloadに適用 |
| AST node生成またはlinked node複製 | 1 / node | compile・import link中 |
| VM `Charge` opcode dispatch | 0 | opcode payloadに上記論理chargeをencodeする |
| その他のVM内部opcode dispatch | 0 | lowering差をscriptのfuel差にしない |

VM compilerはstatement、expression、operation、function、loop、bulk workの境界へ`Charge` opcodeを挿入する。tree evaluatorは同じ共有`FuelSchedule` APIを呼ぶ。compiler optimizationでcharge pointを削除・併合してはならない。VM固有のstack操作やjump数は課金しない。

`ceil(bytes / 64)`は`bytes == 0 ? 0 : 1 + (bytes - 1) / 64`でoverflowなしに計算する。collection/string builtinは長い処理を最大256 elementsまたは16 KiBごとの小chunkへ分け、chunk前にfuelとcancel/deadlineを確認する。

### 4.2 total fuelとslice fuel

`total_fuel`はterminalまでの上限であり、`poll`ごとの`PollSlice::max_fuel`は公平性の量子である。

- 次の論理chargeがtotal残量を超える場合は`BudgetExceeded(Fuel)`へterminal遷移する。
- total残量はあるがslice残量を超える場合はchargeせず`Yielded(SliceFuelExhausted)`を返す。
- 1個の固定chargeを分割しない。`PollSlice::max_fuel`は16以上とし、bulk workは前述のchunkへ分割する。
- slice終了でtotal fuelは補充しない。slice内で実際にcommitしたfuelだけをtotal usageへ加える。

#### yield 可能点に挟まれた区間の slice 超過（§14 Slice 3 PR-e）

tree evaluator は yield 可能点でだけ slice 境界を確認する。関数呼び出しと反復は明示 frame 上で
段階実行し、その文/反復境界は必ず yield 可能点にする（§14 Slice 3 PR-e）。したがって yield 可能点に
挟まれて途切れずに実行される区間は、**呼び出しも反復も含まない区間**に限られる。この区間の中で
slice 残量を使い切った場合は、区間の途中では yield せず、**区間を抜けた最初の yield 可能点で
`Yielded(SliceFuelExhausted)` を返す**（それまでは slice を超過して実行してよい）。これは
「charge せずに yield する」原則の、呼び出しも反復も含まない有界区間に限った例外である。

- **超過量の上限**: この区間 1 つで超過しうる fuel は、次の 2 つの和で上限が決まる。
  1. **区間が含む AST node 数**（呼び出しも反復も含まない部分式の大きさ。`MAX_AST_DEPTH` と
     source/collection 上限で有界）。
  2. **区間内の callback を持たない bulk builtin 1 回分**（`sort` / `join` / 文字列の繰り返し /
     大きな collection のコピー等）の fuel。入力サイズが `max_collection_elements`（既定 1,000,000）・
     `max_single_string_bytes` 等の **collection / string 上限で有界**なので、1 回分の fuel も有限値に
     なる。ただし **fuel 量そのものは入力要素数 n を超えうる**（`sort` は要素数ぶんの走査課金 n に
     加えて比較ごとの per-element 課金で O(n log n)、`join` 等の表示系も per-node 課金）。既定 slice
     （例 10,000）の数十〜数百倍になりうるが、config の collection / string 上限が入力サイズを抑える
     ことで最悪の fuel 量が有限に決まる。
  呼び出し・反復はこの区間に入らないため、再帰やループで超過量が無制限に積み上がることはない。
- **bulk builtin の chunk 境界での yield**: §4.1 は bulk work を 256 element / 16 KiB の chunk に分けると
  定める。chunk 境界で slice yield しない bulk builtin は、1 回分を上記 2 の有界な超過として扱う。
  chunk 境界での slice yield の実装状態は冒頭の未実装範囲（fuel-bulk-chunk-yield の行）を見る。
- **根拠（manifesto 原則 1・4）**: slice yield の目的は「ホストへ制御が戻るまでの最悪時間を有界に
  保つ」ことである。呼び出し・反復を必ず yield 可能点にすれば、最悪時間は「1 区間の有界な超過
  （AST 分 + bulk builtin 1 回分）+ slice」で抑えられる。区間の内部まで細かく中断できることは要件
  ではないため、Rust 再帰を一部残すハイブリッド実装（§14 Slice 3 PR-e の 1b）を許す。

## 5. Heap accounting

### 5.1 論理サイズ

heap quotaはallocator、platform、Rust compilerに依存しない論理サイズを使う。以下の定数を`HEAP_ACCOUNTING_REVISION = 3`として固定する（版`1`からの違いは bytecode chunk の行の side table の項（版`2`）と、bytecode chunk の行の定義の時点の捕捉の名前の列の項・VM function instance の行の定義の時点の捕捉の名前の項（版`3`）だけ）。

| allocation | logical bytes |
|---|---:|
| `Value` slot / captured cell | 32 |
| UTF-8 `String` body | 24 + byte length |
| `List` body | 24 + 32 × element count |
| `Dict` body | 24 + 64 × entry count + 各keyのUTF-8 byte length |
| tree function instance | 64 + 16 × captured cell reference count |
| VM function instance | 48 + 16 × upvalue reference count + 16 × 定義の時点の捕捉の名前の数（REPL・`ExecutionContext` の rollback journal を張っている間に作った closure だけ。それ以外は 0） |
| AST program root | 64 |
| AST node | 64 + nodeが所有するidentifier/string literalのbyte length |
| bytecode chunk | 64 + 16 × opcode count + 32 × constant slot count + 16 × yield 可能点の side table の判定点の要素数 + 16 × side table に記録した飛び元の数 + 16 × 定義の時点の捕捉の名前の列の要素数 |
| imported module record | 96 + normalized module IDのUTF-8 byte length |
| continuation frame | 96 + frameが所有するlocal slot 32 × count |
| exception handler / loop handler | 32 |
| rollback journal entry | 48 + 保持する旧valueの到達payload |

bytecode chunkの side table は、VM の compiler が chunk ごとに作る slice fuel の yield 可能点の表（ip ごとの判定点の列と、block の末尾の要素が持つ飛び元の ip の列）で、chunk と同じ token で課金し同じ寿命で release する。監査の設定にかかわらずすべての chunk に作る。compiler は積むたびに 1 回の compile の全 chunk の合計の数を数え、呼び出し側が渡した上限（`HeapBytes`の残り ÷ 16）を超えたら積まずに止め、`BudgetExceeded(HeapBytes)`（Compile フェーズ）とする（[決定性・実行時監査仕様](determinism-and-audit.md)「audit-vm-slice-fuel-a 実装スライス」の決定記録 Q1=A・Q2=A。判断役が選択（PR #576））。

定義の時点の捕捉の名前の列は、VM の compiler が関数の本体の chunk ごとに作る表で、tree が関数の値を作るときに捕捉の候補にする名前（本体が参照する名前。入れ子の本体を含む）を、1 回の compile で共有する名前表の番号と固定長の印・添字で持つ。列の要素の総数は名前の数 × 入れ子の深さになりうる。side table と同じく、journal の有無にかかわらずすべての関数の本体の chunk に作り、chunk と同じ token で課金し同じ寿命で release する。compiler は要素を積むたびに side table と同じ合計に数え、同じ上限で止める。名前表の文字列は課金しない（[決定性・実行時監査仕様](determinism-and-audit.md)「vm-parity-binding-journal-heap 実装スライス」の決定記録 Q2=A。判断役が選択（PR #634））。表の文字列は 1 回の compile の source に現れる名前ごとに 1 つ（合計は source の byte 長以下）で、その compile の chunk が 1 つでも残っている間持つ。長い名前 1 つは、列の要素 1 つ（16）につき名前の byte 長を課金の外に持つ（文字列の定数の byte 長を数えないのと同じ性質）。VM function instance の定義の時点の捕捉の名前は、REPL・`ExecutionContext` の journal を張っている間に `MakeClosure` が closure ごとに選ぶ名前の集合（列の添字の列）で、header と同じ token で課金する。tree function instance の captured cell reference と同じ名前の集合である（needs-design issue #633 の判断 Q1=A・Q2=A）。

continuation frameの課金対象は、スコープを作るframe（96 + local slot 32 × count）だけである。Call frame・ループ制御frame・式frameは、同期経路のRust再帰が持つ状態をheapへ移したものなので課金しない（0）。

`Value::Str`はValue slotとString body、`Value::List`はValue slotとList body、そこから初めて到達する子payloadを課金する。Dict keyはentryの64 bytesにString header 24 bytesを含むため、追加するのはkey payload byteだけである。

### 5.2 `Rc`共有と二重計上回避

すべてのheap-owned objectへ単調増加する`AllocationId(u64)`を付け、executionごとに`AllocationLedger`を持つ。同じ`ExecutionContext`の次のexecutionは、前のexecutionの台帳を据え直して使ってよい（使用量と上限は新しいexecutionのものにし、contextに残る値のlive heapだけを引き継ぐ。下の末尾の段落）。

- 同一execution内で同じ`AllocationId`へ複数の`Rc`参照があっても1回だけ課金する。
- `Rc::clone`、closure capture、変数代入で既存objectを共有するだけなら追加課金しない。
- copy-on-write、string連結、collection拡張で新objectを作る場合は新しい`AllocationId`を発行し、allocation前に全logical bytesをreserveする。
- objectへの最後のexecution内参照が消えた時点でlive heapをreleaseする。cycle等により到達可能性が残るobjectはreleaseしない。
- 物理artifactを複数executionが共有しても、各executionは自分のquotaへ1回ずつ論理サイズを課金する。一方のexecutionのbudgetを他方が肩代わりしない。
- `AllocationId`の発行overflowは`InternalFailure(AllocationIdExhausted)`であり、0へwrapしない。
- `for`の反復列もこの規則に従う。Listの反復は開始時のbackingを`Rc`で共有して保持し（[次期意味論・実装決定](semantic-decisions.md) §11.2）、要素を複製せず追加課金しない。Dictのkey・Strの文字から反復列を作る場合は新objectなので、作るList bodyと各要素のString body（§5.1）をallocation前に課金し、各要素を§5.3の`string_allocations`・`string_bytes`にも数える（builtinの結果の`String`と同じ）。反復列はloopの終わり（`break`・`return`・errorによる脱出を含む）で最後の参照が消えてreleaseする。tree-walk版とVM版で課金の有無・量・順序とrelease寿命を揃える（issue #358）。

`ExecutionContext`に以前から残る変数・closure・collectionは、新executionを`Linked`へ進めるときにbaseline live heapとして課金する。baselineとLinkのheap課金の合計が上限を超える場合はscriptを1文も実行せず`BudgetExceeded(HeapBytes)`となる。同じobjectを二重に数えない。baselineの求め方は次のどちらかとする。

- 台帳をexecution間で持ち越す経路: 台帳を作り直さず、前のexecutionの使用量（committed・reserved・peaks）を0に戻し、live上限を新しいexecutionの`max_live_heap_bytes`に据え直し、peakをその時点のliveに戻す。前のexecutionのartifact（AST・chunk）の分は先にreleaseする。contextに残る値は同じ台帳に1回だけ課金されたまま残り、そのliveがbaselineになる。値を手放せば、最後の参照が消えた時点で同じ台帳からreleaseされる（§10のjournalが旧valueを保持する間はcommit / rollbackまでliveに残る）。
- 台帳を作り直す経路: 到達graphを反復worklistで走査し、baseline live heapとして新しい台帳へ課金する。再帰走査は使わず、同じ`AllocationId`をvisited setで除外する。残った値が手放されたときに新しい台帳からreleaseされるよう、値の台帳の参照も新しい台帳へ付け替える。

`ExecutionContext`の破棄と`clear_user_state`は、scriptが作った参照のcycleも含めて、そのcontextのscript値のmemoryを解放する。使い続けるcontextの中に残るcycleは解放せず、live heapに数え続ける（判断役が選択（PR #892）、Q1=A。§14「placeholder-rev-016 実装スライス」の決定記録）。

facadeの`Engine::run`とREPLは持ち越しの経路を使う（判断役が選択（PR #496 の Q1=A・PR #499 の Q1=A・Q2=A）。§14「fix-link-context-baseline-charge 実装スライス」の決定記録）。

### 5.3 string、source、import

- `string_allocations`と`string_bytes`は成功した新規String bodyの累積値で、解放しても減らさない。substringが既存bodyを共有する実装なら新規allocationとして数えず、新bodyをcopyすれば数える。
- `max_single_string_bytes`はUTF-8 payload 1個の長さに適用する。headerは含めない。
- builtinが新しいString bodyを作るとき（`join`・`replace`・`path_join`、値の描画など）は、bodyを確保する前に結果の長さが`max_single_string_bytes`を超えないことを確かめる。長さを先に求めるか、上限付きで逐次に書き出して超えた時点で止める。上限を超える結果を作り切ってから検査してはならない（§5.2、§7）。逐次に組み立てるbuiltinは途中の長さで判定し、後の入力で結果が縮む場合（`path_join`の後ろの引数がabsolute componentでpathを置き換える場合など）でも、途中の長さが上限を超えた時点で止める。
- `source_count`はrootを1として、読み込んだimport sourceごとに1増やす。同一normalized module IDのcache hitは増やさない。
- `source_bytes`はrootとimportの生UTF-8 byte長の合計である。BOM・改行を正規化せず、hash対象と同じbyte列を数える。
- `import_count`はrootを含まず、初めて解決したnormalized module IDごとに1増やす。
- `import_bytes`はimport sourceの生byte長である。したがってimport sourceは`source_bytes`と`import_bytes`の両方へ意図的に課金する。
- imported module record、ASTまたはbytecode、module IDはheapにも課金する。
- 既存の`MAX_AST_DEPTH`、`MAX_IMPORT_DEPTH`、`MAX_USER_CALL_DEPTH`は構造的上限として残し、byte/count budgetとは独立に先に検査する。

#### closure が retain する code の課金（A-1、REV-015 Slice 6）

`charge_link` が課金する artifact token（AST / bytecode chunk）は **REPL 入力（artifact）の
寿命**に結びつく。しかし closure を定義した入力が終わっても、その closure が生き残る限り、
closure が握る code（tree=`FnDef.body` の `Rc<[Stmt]>`、VM=`VmFn.chunk` の prototype
`Rc<Chunk>`）はメモリ上に残る。**A-1 モデル**では、両 engine とも「reachable な code は課金し
続ける」: retained closure の code を、artifact の release 後も reachable な限り課金し続ける。**課金の有無と
release 寿命は両 engine で一致する**が、課金額は engine ごとの artifact 単位（tree=`ast_node`、
VM=`bytecode_chunk`）のままで、§5.3 の「AST または bytecode」どおり数値は engine 固有であって
よい（engine 共通の単一基準へ寄せる＝ byte 単位で `live_heap` / `peak_heap` を
一致させることは**しない**）。これにより resource 消費の backend 差（＝「片方だけ落ちる」
非対称）を解消し、[決定性・監査仕様](determinism-and-audit.md) §3 の決定性要件（terminal 時
`BudgetUsage` の backend 一致＝課金の有無・寿命が揃うこと）および manifesto 原則 5 を満たす。

A-1 の設計原則は 1 つに尽きる: **retained-code token は closure instance ではなく、課金対象の
distinct code object（`Rc` の backing 同一性）に紐づける**。関数 header の token は function
instance 固有（instance ごとに別物で、複数 instance 間で共有されない）だが、retained code
は複数の closure instance が同一 `Rc` を共有しうる（下記の生成経路を参照）ため、header と同じ
instance 単位では N 個の instance が同一 code を N 回課金してしまう。したがって retained-code
token は **code object 単位で 1 つ**とし、instance はそれを `Rc::clone`（無課金）で共有する。
この一点で、以下に挙げる instance 間共有・ネスト closure・dead branch のいずれの穴も塞がる。

- **課金単位は distinct code object（§5.2「共有は 1 回課金」の token 層での具体化）**: closure が
  retain する code の §5.1 論理サイズは、その code object（tree=`FnDef.body` の `Rc<[Stmt]>`、
  VM=prototype `Rc<Chunk>`）に対して **Link/adopt 時（tree=`charge_link` の Link、
  VM=`charge_chunk_tree` の adopt＝`ExecutionPhase::Compile`）に 1 本の token で 1 回だけ**
  課金する（課金の timing と token 保持者の移譲は下記「ownership transfer」で定義）。
  同じ `Rc` を共有する
  2 個目以降の closure instance は、既存トークンへの `Rc::clone` だけを持ち、追加課金しない。
  - **実現機構**: retained-code token を
    **code object（distinct `Rc<[Stmt]>` / `Rc<Chunk>`）ごとに 1 本の `Rc<HeapToken>`
    （`HeapToken = Tracked<()>`）として立て、closure instance はそれを `Rc::clone` で共有する**
    方式を採る。この `Rc<HeapToken>` は Link/adopt 時に課金して立て（下記「ownership transfer」）、
    生成前は artifact 側が code object との対応で保持し、生成時に closure instance
    （tree=`Value::Fn`、VM=`Value::VmFn`）へ `Rc::clone` 共有する。同じ code object を共有する
    2 個目以降の instance も同じ `Rc<HeapToken>` を `Rc::clone` するだけで追加課金しない。
    - **token と code object の対応付け（正準方式・tree / VM 対称の side-table）**:
      生成時に「いま instantiate しようとしている body / prototype」から「その事前課金済み
      token」を引くために、**両 engine とも `Rc::as_ptr` を key にした side-table で引く**。
      - **VM**: `Vm` が `HashMap<*const Chunk, Weak<HeapToken>>` を 1 本持つ。key は
        `Rc::as_ptr(&prototype.chunk)`（`FunctionPrototype.chunk` は `Rc<Chunk>`）。adopt 時の `charge_chunk_tree_into` 走査で各 distinct prototype
        chunk を課金し、立てた strong `Rc<HeapToken>` は `chunk_tokens` へ（artifact 保持）、
        同じ token の `Weak` を side-table へ登録する。`MakeClosure` は
        手元の `prototype.chunk`（および下記の transitive な子孫 prototype chunk）を
        `Rc::as_ptr` で side-table から引き、`Weak::upgrade` して得た strong を `Rc::clone` で
        `VmFn` の retain-token 集合へ載せる。`FunctionPrototype` / `Chunk` へのフィールド追加は
        不要（`Chunk` を可変にせず、`PartialEq`/`Clone` 派生も変えない）。
      - **tree**: `Evaluator` が `HashMap<*const [Stmt], Weak<HeapToken>>` を 1 本持つ。key は
        `Rc::as_ptr(&body)`（`FnDef.body` / `Lambda.body` は `Block = Rc<[Stmt]>`）。Link 時の per-body 課金で立てた strong `Rc<HeapToken>` は
        `ast_token` 相当の artifact 保持側へ、`Weak` を side-table へ登録する。closure 生成点
        （`Stmt::FnDef` / `Expr::Lambda` の評価）は、生成する closure の body
        （および下記 transitive な内側 body）を `Rc::as_ptr` で引き、`Weak::upgrade` して得た
        strong を `Rc::clone` で `Value::Fn` の retain-token 集合へ載せる。
    - **side-table は `Weak` の index であり token 寿命を一切縛らない（跨入力の鍵）**:
      side-table が持つのは `Weak<HeapToken>` だけなので、side-table 自身は token を生かさない。
      token の寿命は常に strong 参照（artifact 保持側の `chunk_tokens`/`ast_token` 相当、または
      生成済み closure instance が握る `Rc::clone`）の参照カウントだけが決める。これにより
      side-table は **`Vm` / `Evaluator` の寿命を通じて持ち続けてよい**（入力ごとに破棄しない）。
      REPL 入力をまたいで生成される closure（下記不変量）でも `Weak::upgrade` が成立する限り
      token を引けるためである。upgrade が失敗する `Weak`（token が既に release 済み）は
      dead entry であり、次回同 key 挿入時に上書きするか、入力入れ替え時に掃除してよい
      （掃除は性能最適化であって budget 不変量には影響しない）。
    - **跨入力生成の不変量（両 engine 共通）**: closure 生成（tree=`FnDef`/`Lambda`
      評価、VM=`MakeClosure`）は、その code object を adopt/Link した入力と**必ずしも同一
      入力ではない**。top-level closure は定義入力内で生成されるが、ネストした内側 closure は
      外側 closure が後続入力で call されて初めて生成されうる（例: 入力 N で `fn outer() { fn
      inner()... }` を定義し、入力 N+1 で `outer()` を呼ぶと `inner` の生成は入力 N+1）。
      この跨ぎを安全にするため、本設計は **(1) side-table を `Weak` の長命 index にする**（直前
      項）ことと、**(2) closure 生成時にその closure が reachable に握る code object subtree
      全体（自分の code object + transitive な子孫 code object）の token を一括で `Rc::clone`
      して instance へ移譲する**こと（下記「生成時はトークンを移譲する」で定義）で担保する。
      (2) により、外側 closure が生き残れば内側 prototype/body の token も外側 instance の
      strong 参照で生き続け、後続入力の内側生成時に `Weak::upgrade` が成立する。raw-pointer
      key の跨入力 ABA（drop 済みアドレスの再利用）は、upgrade 可否が token の生死で判定される
      ため実害を生まない（dead な `Weak` は upgrade 失敗で弾かれ、生きている token だけが引ける）。
    - **token 保持構造自体は無課金**: 両 engine の side-table（`HashMap<_, Weak<HeapToken>>`）・
      artifact 保持側の token 集合・closure instance 側の retain-token 集合は、いずれも
      **budget の内部簿記であってそれ自体は課金しない**（artifact 保持側の
      `chunk_tokens: Vec<Rc<HeapToken>>` / `ast_token` を課金対象にしないのと同じ扱い）。
      これらは課金対象の code object 本体ではなく token への参照を保持するだけの bookkeeping で
      あるため、`live_heap` の「課金の有無と寿命が backend 間で一致」不変量には影響しない。
  - **tree**: `FnDef.body`（`ast_heap_size` と同じ `ast_node` 単位＝64 + 所有 identifier /
    string literal の byte 長）を本体 AST の論理サイズとして、その body `Rc<[Stmt]>` に紐づく
    token で 1 回だけ課金する。
  - **VM**: closure が握る prototype chunk を `charge_chunk_tree` と同じ `bytecode_chunk`
    （64 + 16×opcode + 32×constant）で課金する。**その prototype が transitive に抱える
    子・孫 prototype も含めて**、各 distinct chunk に紐づく token で 1 回ずつ課金する
    （§5.2 の共有は 1 回課金）。
- **ネスト closure の transitive 規則（tree / VM 対称）**: `FnDef.body` / `Lambda.body` には
  さらにネストした `FnDef` / `Lambda` を書け、`ast_heap_size` は body へ再帰展開する。したがって
  tree 側も VM の prototype 走査と対称に、**各 distinct body AST slice はちょうど 1 つの token が
  課金する**ものとして扱う。
  - **tree**: 外側 closure の token が `FnDef.body` を課金する際、body 内にネストした
    `FnDef` / `Lambda` の body（＝内側の distinct `Rc<[Stmt]>`）は、**その内側 closure の token
    が課金する責務**とし、外側 token の走査対象から除外する。どの body がどの token に属するかは
    code object（`Rc<[Stmt]>` の backing 同一性）で判定する。これにより外側と内側が同じ内側
    body を二重課金しない。tree の各 `FnDef` / `Lambda` ノードの body は原則 distinct な `Rc`
    だが、仮にパーサ/linker が同一 `Rc<[Stmt]>` を複数ノードへ共有させても、backing 同一性
    （`Rc::as_ptr`）で 1 token に畳まれるため §5.2「共有は 1 回課金」と整合する。
  - **VM**: 同様に、prototype が抱える子孫 prototype は、それ自体が別の `MakeClosure` の対象なら
    その内側 closure の token が課金する責務とし、外側の走査対象から除外する。
- **二重課金回避境界（最重要）と ownership transfer の発火条件**: artifact token（入力単位）と
  retained-code token（code object 寿命）が **同じ code object を同時に課金してはならない**。
  ただし責務移譲の発火点は「linked program の走査（closure 生成**前**）」ではなく
  「**closure が実際に生成された時点**」である。この時間差を取り違えると、評価されない
  `FnDef` / `Lambda`（dead branch の定義、束縛も返却もされず捨てられる lambda）で body が
  どちらの token にも載らない uncharged 状態になり、§5.2「reachable な code は課金」と矛盾する。
  token は 1 個の `Tracked<()>` が生成時 `bytes` を課金し `Drop` でちょうどその `bytes`
  を release する（partial release / 途中での再配賦 API は持たない）。この性質を前提に、
  lump token からの差し引きではなく **Link 時の per-code-object 分割 + 生成時のトークン移譲**で
  境界を実現する。
  - **Link/adopt 時に artifact 課金を「非 closure 部」と「code object ごと」に分割して積む**:
    Link/adopt（tree=`charge_link` の Link、VM=`charge_chunk_tree` の adopt）で artifact を課金
    する際、(a) closure body / prototype に該当しない top-level code は artifact token
    で課金し、(b) 各 closure body / prototype（distinct `Rc<[Stmt]>` / `Rc<Chunk>`）は **それぞれ
    独立した `Rc<HeapToken>` を 1 本ずつ立てて課金する**。この per-code-object token の strong
    参照は生成前は **artifact 保持側（tree=`ast_token` 相当、VM=`chunk_tokens`）が保持し**、
    その `Weak` を side-table（上記「token と code object の対応付け」）へ index として登録して、
    closure が生成されるまでは artifact の寿命で生かす。
    - **全ネスト深度を eager に列挙すること（tree / VM 対称・最重要）**: この分割走査は
      **linked program 全体をネスト深度に関わらず走り、どんな深さにある distinct body / prototype
      に対しても 1 本ずつ token を立てなければならない**。top-level の `FnDef` / `Lambda` だけを
      列挙して body 内にネストした closure を取りこぼすと、その内側 body が uncharged になり本
      設計が塞ごうとしている穴が再発する。
      - **VM**: adopt 時の走査（`charge_chunk_tree_into`）は `chunk.prototypes` を **transitive に
        再帰**し、到達されない深いネスト prototype も含め全 distinct chunk を 1 回ずつ課金する。各 prototype を課金した
        strong token を `chunk_tokens` へ積み、その `Weak` を side-table
        （key=`Rc::as_ptr(&prototype.chunk)`）へ登録するだけで、列挙漏れは起きない。prototype は
        compile 時に distinct に作られるため backing 同一性での重複判定が素直に成立する。
      - **tree**: 走査は **body（`Rc<[Stmt]>`）を単位に小計を区切る**: `FnDef` / `Lambda` に
        当たったら body を worklist へ平坦展開せず、その body を 1 つの課金単位として小計を
        計算し、body 内にさらにネストした `FnDef` / `Lambda` の body は再帰的に別単位へ切り出す。
        外側 token が内側 body を二重課金しないよう、外側小計からは内側 body slice ぶんを除外
        する（上記「ネスト closure の transitive 規則」の tree 項と同じ境界）。任意のネスト深度の
        distinct body を列挙し、各 slice に 1 本ずつ token を立てて side-table
        （key=`Rc::as_ptr(&body)`）へ `Weak` を登録する。top-level だけを列挙する実装は禁止。
    これにより dead branch の body やネストした未到達 lambda も Link/adopt 時点で必ずどこかの
    token に載り、uncharged 状態を作らない（§5.2「reachable な code は課金」を満たす）。
  - **生成時はトークンを「移譲」する（再課金も差し引きもしない・subtree 一括）**: closure が
    実際に生成された瞬間（tree=`FnDef` / `Lambda` 評価、VM=`MakeClosure`）に、その closure が
    reachable に握る code object subtree 全体 — **自分の code object（tree=`FnDef.body`、
    VM=`VmFn.chunk`）に加えて、そこから transitive に辿れる子孫 code object（内側 body /
    子孫 prototype chunk）すべて** — の per-code-object token を、side-table から `Rc::as_ptr`
    で引き `Weak::upgrade` して得た strong を `Rc::clone` し、closure instance（tree=`Value::Fn`、
    VM=`Value::VmFn`）の retain-token 集合へ載せる。追加課金は発生しない（既に Link/adopt 時に
    1 回課金済み）。同じ code object を共有する 2 個目以降の instance も同じ `Rc<HeapToken>` を
    `Rc::clone` するだけ。subtree 一括で移譲するのは、内側 closure が後続入力で初めて生成される
    場合でも（上記「跨入力生成の不変量」）、外側 instance が内側 token の strong を握り続けて
    side-table の `Weak::upgrade` を成立させ続けるためである。こうして「生成時に責務が
    artifact 保持から closure instance 保持へ移る」。lump token からの byte 差し引きは行わない
    ため、`Tracked` の partial release 不在と矛盾しない。
  - **移譲は `Rc::clone`（共有）であり token の move-out ではない（課金 phase と生成 phase の
    時間差を跨ぐ鍵）**: per-code-object token は Link/adopt 時（VM は `ExecutionPhase::Compile`）に立って artifact 保持側（VM=`chunk_tokens`、tree=`ast_token` 相当）へ
    strong が入り、side-table には `Weak` だけが入る。生成（VM=`MakeClosure`、tree=`FnDef` /
    `Lambda` 評価）はずっと後に、場合によっては**複数入力をまたいで**走る。この時間差を安全に
    跨ぐため、移譲は **保持側から token を取り出して move するのではなく、side-table 経由で
    `Weak::upgrade` した strong を `Rc::clone` して共有を増やす**操作と定義する。生成時点で
    closure instance が独立した強参照（`Rc` clone）を握る。
  - **artifact release との接続（両 engine とも自分の clone を無条件 release、生存は instance の
    独立 `Rc` が担保）**: REPL が次入力で artifact を入れ替えるとき、VM は
    **`chunk_tokens.clear()` で自分が持つ strong を無条件に（移譲済みの prototype 分も含めて）
    drop する**。tree も対称に、`ast_token = None` と artifact 保持側の
    per-body token 集合を無条件に drop する。「移譲されたものだけ残す」フィルタリングは両 engine
    とも不要かつ行わない。移譲済み code object の課金が生き残るのは、生きている closure instance
    が握る**独立した `Rc` clone** が last-ref ではないため `Tracked::Drop`
    （last-ref でのみ release）が発火しないから、という一点のみで担保
    される。side-table はこの release に関与しない（`Weak` のみ保持し token 寿命を縛らない。
    上記「side-table は `Weak` の index」）。生成済み closure 側に `Rc::clone` の強参照が残る
    ため、その token は last-ref になるまで release されず、closure が生きている限り課金が残る。
    これが A-1 の核心である。
    - **帰結（取り違え防止）**: 移譲を「保持側コレクションからの move-out」とモデル化しては
      ならない。move-out にすると、入力 N で生成した closure がまだ生きているのに入力 N+1 の
      無条件 clear が「残った未移譲分だけ」を落とそうとして実装が複雑化し、かつ clone 共有の
      意味論から外れる。正準モデルは「side-table 経由の `Weak::upgrade` → `Rc::clone` 共有 +
      保持側の無条件 clear + last-ref release」であり、未移譲 only のフィルタは不要。dead branch
      等「一度も移譲されなかった」token も、この無条件 clear で artifact 保持側の strong が落ち、
      他に強参照がないので last-ref として正しく release される（side-table の `Weak` は
      dangling になるだけで token を生かさない）。
  - 要約すると、各 distinct code object は常に **ちょうど 1 つの `Rc<HeapToken>`** に課金され、
    その token の保持者が「artifact 側（生成前・未生成）」から「closure instance 側（生成後）」へ
    移るだけで、課金額は Link 時の 1 回から変化しない。§5.2 の `AllocationId` visited-set と同じ
    「同じ object は 1 回だけ課金」の不変量を token 層でも守る。
- **release 寿命（retained-code token を retain する最後の `Rc` が drop された時点で落とす）**:
  retained-code token は、その code object を retain する **最後の `Rc<HeapToken>` が drop された
  時点**で `Tracked` の `Drop`（last strong ref の drop 時に発火）が
  live heap を release する。生成後は token の保持者が closure instance（および
  同じ code object を共有する他 instance）だけになるため、これは「その code object を retain
  する最後の closure instance が drop した瞬間」と一致する。closure instance が複数共有されて
  いても 1 個の drop では release せず、最後の 1 個まで retained code を live heap に残す
  （§5.2「到達可能性が残る object は release しない」）。生成されずに artifact 側へ残った token は
  artifact release 時（REPL 入れ替え）に drop されて release される。これは関数 header の
  per-drop 追跡（`Value::Fn` / `Value::VmFn` の `header: Rc<Tracked<()>>` を生成時課金・
  drop で release）と**同じ per-drop パターン**だが、header が instance 固有トークン
  なのに対し retained-code は **code object 単位の共有トークン**である点が異なる。header token
  （instance の固定 overhead）と retained-code token（本体 AST / prototype chunk の論理サイズ）
  は別トークンとして並置する。
- **§5.3「AST または bytecode」原則との整合**: tree は AST を、VM は bytecode chunk を課金する
  という engine ごとの別 artifact の建付けは A-1 でも維持する（engine 共通の
  単一基準へ寄せない）。したがって retained closure の課金額も engine ごとに（tree=`ast_node` /
  VM=`bytecode_chunk`）異なる数値になってよく、A-1 が backend 間で揃えるのは **課金の有無と
  release 寿命**であって `live_heap` / `peak_heap` の byte 単位の数値一致ではない。
  [決定性・監査仕様](determinism-and-audit.md) §15.5 differential は retained closure を含めて
  charge trace を突合するが、その突合対象は
  「reachable な限り課金され続けること・release 寿命が一致すること」および code artifact に
  既に認められている engine 固有サイズ差であり、code artifact の byte 単位数値一致ではない。

## 6. Input、output、host callの課金

### 6.1 共通規則

byte数はhost境界で実際に受け渡すUTF-8またはbinary payloadの長さであり、Rust objectのcapacityやtransport headerは含めない。serialize形式は[Capability仕様](capability-model.md)で操作ごとに固定する。

| 操作 | count | bytes |
|---|---|---|
| `input` request | dispatch開始時に`input_calls += 1` | 受け取ったpayloadを`input_bytes`へcommit |
| output request | dispatch開始時に`output_calls += 1` | hostへ渡すpayloadを`output_bytes`へcommit |
| 任意host call | capability判定前に`host_calls += 1` | requestを`host_request_bytes`、responseを`host_response_bytes`、双方を`host_call_bytes`へcommit |

stdioもhost callであるため、input/output固有counterに加えてhost call counterとrequest/response byteへ課金する。capability拒否でもcountとrequest bytesは課金し、response bytesは0とする。

request payloadを作るためにscriptの値を文字列へ描画する場合（`write_file` / `append_file`の第2引数が`Str`でないときなど）、その描画は`print`・`to_str`と同じ予算付きの描画（複合ノードごとのfuelと`max_single_string_bytes`の確認、§4.1・§5.3）で行い、request bytesはその描画結果の長さとする。描画はrequest bytesの課金の前、つまりcapability判定の前に行うので、描画がfuelまたはper-item byte上限を超えた場合は、countとrequest bytesを課金せず（requestを外部へ渡しておらず、§7の規則4の「operation未開始」にあたる）、capability判定・adapter呼び出し・外部効果のどれも起こさずに`ControlStop`で止まる（§7の「外部効果またはallocationの前」）。描画は1回だけ行い、同じ文字列をrequest bytesの算出・adapterへ渡すpayload・監査のrequest bodyで共有する。予算を見ない描画（`Value`の`Display`）でrequest payloadを作ってはならない。

単一callのrequest/response最大値は、host function descriptorの上限とexecution残量の最小値で決まる。providerへ`max_response_bytes`を渡し、providerは超過payloadを作成・読み込み切る前に内部signal `HostAdapterLimit::ResponseBytes`で停止する。dispatcherはこれをpublic `HostError`へ変換せず、`BudgetExceeded { resource: HostResponseBytes, ... }`へ変換する。descriptor上限とexecution累積上限を同時に超える場合は小さい上限を`limit`とし、同値ならexecution累積上限をprimaryとする。先に全bodyを無制限に読み込んでから拒否してはならない。

### 6.2 blocking host call契約

[Capability仕様](capability-model.md)のPhase 2同期adapterは、descriptorが`may_block = false`であり、その場で有限時間に完了する場合だけ`Ready`へwrapする。Phase 4では、同期traitの意味を変えず、blocking可能なadapter向けに次のcooperative extension traitを追加する。Phase 2の「v1にasync callbackを入れない」という制約はPhase 4まで維持され、`Pending`対応後も既存同期callbackを暗黙に別threadへ移さない。

`poll`を呼ぶthreadで、時間上限が証明できないI/O、lock待ち、DNS、network、process待ちを行ってはならない。cooperative host adapterは次のいずれかを返す。

```rust
pub enum HostCallPoll<T> {
    Ready(Result<T, AdapterError>),
    Pending(HostCallTicket<T>),
}

pub trait CooperativeAdapter<Request, Response>: Send + Sync + 'static {
    fn start(
        &self,
        context: &mut CapabilityCallContext<'_>,
        request: Request,
    ) -> HostCallPoll<Response>;
}

pub trait Wake: Send + Sync { fn wake(&self); }
#[derive(Clone)]
pub struct ExecutionWaker(Arc<dyn Wake>);
impl ExecutionWaker {
    pub fn new(wake: Arc<dyn Wake>) -> Self;
    pub fn wake(&self);
}

pub struct HostCallTicket<T> { /* private, Send + Sync */ }

impl<T> HostCallTicket<T> {
    pub fn id(&self) -> u64;
    pub fn register_waker(&self, waker: &ExecutionWaker);
    pub fn try_take(&self) -> Option<Result<T, AdapterError>>;
    pub fn cancel(&self);
}
```

`HostCallTicket<T>`が`T`を問わず`Send + Sync`であることを目標として変えない（判断役が選択（issue #420）、D-114 Q1=A）。理由: 本節は時間上限が証明できないI/Oを`poll`のthreadで行わず、adapter executorがresultをticketへ格納してwakeし、作成thread上の次回`poll`が`try_take`すると定める。結果を別threadからticketへ返せることがこの形の前提で、`Send + Sync`はその受け皿である。`T: Send`のときだけに緩めると、blockingな処理をpollのthreadの外へ出してhostへ制御を返す目標（[マニフェスト](manifesto.md)原則4・原則1）が本文から消える（本書冒頭の#288 Q1=A・Q2=A、[Capability Model仕様](capability-model.md)冒頭のissue #263 Q2=Aと同じく、本文を実装に合わせて後退させない）。この決定は、目標をどう実装するか（`Value`をthread間で渡す形、completerの型）を決めない。

各Phase 2同期traitのrequest/response型に対して、Phase 4でだけ対応する`CooperativeAdapter<Request, Response>`実装を登録できる。同期実装は常に`Ready`相当で完了し`Pending`を返すAPIを持たない。cooperative実装は同じcapability判定、budget reservation、deadline、cancellation、audit correlationを使用し、Phase 2 traitを別threadへ暗黙offloadして擬似的に`Pending`へ変換してはならない。

`Pending`ではexecutionを`Yielded(HostCallPending { call_id })`にし、ticketへexecutionの`ExecutionWaker`を1個登録する。adapter executorはresultをticketへ一度だけ格納してwakeし、作成thread上の次回`poll`が`try_take`する。wakeはcontinuationを別threadで実行しない。ticket dropまたはcancelはadapterへ取消要求を送り、遅着resultは破棄する。executorはEngine本体と別の有限thread/concurrency/queue上限を持ち、deadline、`CancellationToken`、request/response残量を受け取る。Engineのscheduler lock、context lock、audit sink lockを保持したままadapterを呼ばない。

providerはcancelを協調的に処理する。基盤APIがcancel不能なら、adapterはexecution deadline以下の有限timeoutを必ず設定し、cancel後の結果と副作用をscriptへ返さない。cancel時は監査上のhost callを`Cancelled`または`Detached`で閉じてからexecutionをterminalにし、遅着callbackは破棄する。

## 7. reserve / commit / refund

複数resourceを使う操作は、外部効果またはallocationの前に1個のatomic reservationとして処理する。

```rust
pub enum ControlStop {
    Cancelled,
    DeadlineExceeded { deadline: MonotonicInstant, observed: MonotonicInstant },
    BudgetExceeded(BudgetExceeded),
}

let reservation = budget.reserve(BudgetRequest { ... })?; // Result<_, ControlStop>
let actual = perform_bounded_operation(reservation.limits())?;
reservation.commit(actual)?; // actual <= reserved
// operation未開始なら reservation.refund()
```

1. `reserve`はcancelとdeadlineを先に確認し（未settleの予約があったbudgetでは、それより先に規則7の停止を返す）、該当時は独立した`ControlStop`を返す。その後`used + reserved + requested`を全resourceでchecked additionする。
2. 1つでも超える場合は何もreserveせず、固定優先順位の`BudgetExceeded`を返す。
3. `commit(actual)`は`actual <= reserved`だけを許し、reservedからactualを引いてcommittedへ足し、差分をrefundする。
4. operation未開始、allocation失敗、capability判定前の内部失敗では全額refundする。
5. 外部へrequestを渡した後、count、request bytes、fuelはrefundしない。responseが不明なままadapterをdetachした場合はresponse予約を全額commitする。
6. heap objectのdropによるlive byte減少は`release`であり、累積string/source/I/O counterのrefundではない。
7. reservation objectを未settleでdropした場合、debug buildだけでpanicするのではなく、productionでも`InternalFailure(UnsettledReservation)`へ遷移する。外部効果開始前なら自動refund、開始後なら全額commitする。予約を超える`commit`も同じ扱いにする（規則3で拒み、何もcommitしないまま未settleになる）。この規則はrun・link・compileのどのbudgetにも当てはめ、scriptからcatchできない（判断役が選択（PR #822）、Q2=A・Q3=A・Q4=A）。

### 7.1 overflow

全加算・乗算・byte長変換は`checked_*`を使う。演算overflowは「実質無制限」とせず、そのresourceの`BudgetExceeded`として扱い、`requested = u64::MAX`を記録する。`usize`から`u64`へ変換できないplatformでは同様に超過とする。usage、sequence、AllocationIdをsaturating/wrapping更新してはならない。

### 7.2 複数超過の優先順位

同一atomic reservationで複数上限を超える場合は、次の先頭1件をprimary `BudgetExceeded`とする。deadlineはbudget resourceではなく独立した`ExecutionOutcome::DeadlineExceeded`であり、この一覧へ含めない。監査には同時に超えたresource一覧を補助fieldとして記録できるが、outcomeは1件だけである。

1. `Fuel`
2. `HeapBytes`
3. `SingleStringBytes`
4. `StringAllocations`
5. `StringBytes`
6. `SingleSourceBytes`
7. `SourceCount`
8. `SourceBytes`
9. `ImportCount`
10. `ImportBytes`
11. `CollectionElements`
12. `InputCalls`
13. `InputBytes`
14. `OutputCalls`
15. `OutputBytes`
16. `HostCalls`
17. `HostRequestBytes`
18. `HostResponseBytes`
19. `HostCallBytes`

`InternalFailure(UnsettledReservation)`（規則7）は、cancel、deadline、budget超過のどれよりも優先する（判断役が選択（PR #822）、Q2=A）。同じcheckpointでcancel、deadline、budget超過が同時に観測された場合は`ExecutionOutcome::Cancelled`、`ExecutionOutcome::DeadlineExceeded`、`ExecutionOutcome::BudgetExceeded`の順にする。既にterminal遷移が完了していれば、そのterminal結果を変更しない。

## 8. CancellationToken

```rust
#[derive(Clone)]
pub struct CancellationToken { /* Arc<AtomicBool> + wake registration */ }

impl CancellationToken {
    pub fn cancel(&self) -> bool;      // falseなら既にcancel済み
    pub fn is_cancelled(&self) -> bool;
}
```

cancelはidempotentかつthread-safeで、最初の`false -> true`をlinearization pointとする。tokenはReady/Yielded/Paused/host call待ちのhandleをwakeする。

確認点は、各fuel charge前、bulk chunk間、host call開始前後、yield/resume、queue admission、commit直前である。Running中にcancelされた場合は次の確認点まで現在のbounded atomic operationを終えられる。host callの外部効果が既に始まっている場合、その効果のrollbackは保証しない。

cancelと正常完了が競合した場合、terminal stateのcompare-and-setに先に成功した側を採用する。正常結果がterminalへcommitした後のcancelは結果を変えない。cancelが先に観測され`Cancelled`へ遷移した後の値・host responseは破棄する。

## 9. ExecutionHandleと状態機械

### 9.1 公開型

```rust
pub struct ExecutionHandle<'engine, 'script, 'context> {
    /* Engine/Script共有借用、ExecutionContext排他借用、!Send + !Sync */
}

pub enum ExecutionState {
    Created,
    Linked,
    Ready,
    Running,
    Yielded(YieldReason),
    Paused(PausedState),
    Terminal,
}

pub struct PausedState {
    pub reason: PauseReason,
    pub resume_to: ResumeState,
}

pub enum ResumeState {
    Created,
    Linked,
    Ready,
    Yielded(YieldReason),
}

pub enum AdmissionPhase { Created, Linked }

pub enum YieldReason {
    AdmissionQueued { resume_to: AdmissionPhase },
    SliceFuelExhausted,
    ExplicitYield,
    HostCallPending { call_id: u64 },
    AuditBackpressure,
    SchedulerPreempted,
}

pub enum PauseReason {
    HostRequested,
}

pub struct PollSlice {
    pub max_fuel: NonZeroU64, // 16以上。既定10,000
}

pub enum PollResult {
    Yielded { reason: YieldReason, usage: BudgetUsage },
    Paused { state: PausedState, usage: BudgetUsage },
    Terminal { outcome: ExecutionOutcome, usage: BudgetUsage },
}

pub enum HandleError {
    WrongThread,
    InvalidState { operation: &'static str, state: ExecutionState },
    Terminal,
}

impl Engine {
    pub fn create_execution<'e, 's, 'c>(
        &'e self,
        script: &'s CompiledScript,
        context: &'c mut ExecutionContext,
        request: ExecutionRequest,
        link_options: LinkOptions,
    ) -> Result<ExecutionHandle<'e, 's, 'c>, StartError>;

    pub fn start<'e, 's, 'c>(
        &'e self,
        script: &'s LinkedScript,
        context: &'c mut ExecutionContext,
        request: ExecutionRequest,
    ) -> Result<ExecutionHandle<'e, 's, 'c>, StartError>;
}

impl ExecutionHandle<'_, '_, '_> {
    pub fn state(&self) -> ExecutionState;
    pub fn usage(&self) -> BudgetUsage;
    pub fn poll(&mut self, slice: PollSlice) -> Result<PollResult, HandleError>;
    pub fn pause(&mut self) -> Result<(), HandleError>;
    pub fn resume(&mut self) -> Result<(), HandleError>;
    pub fn set_waker(&mut self, waker: Option<ExecutionWaker>) -> Result<(), HandleError>;
    pub fn cancellation_token(&self) -> CancellationToken;
    pub fn outcome(&self) -> Option<&ExecutionOutcome>;
}
```

`create_execution`と`start`はhandle作成前に、active slotが空いていればactiveを、なければadmission queue slotを1個だけatomicに予約する。両方が満杯なら`StartError::Backpressure`を返し、handleを作らずcontextを変更しない。`create_execution`はphase Created、`start`はphase Linkedから始まる。queue slotを得たhandleの公開stateは`Yielded(AdmissionQueued { resume_to: Created | Linked })`で、linkを含むworkを一切行わない。FIFO先頭でactiveが空くとqueue slotをactive slotへatomic変換し、`resume_to`のCreated/Linkedへ戻してwakerで通知する。link/terminal/drop時は所有するslotを必ず1個だけ解放する。

public `ExecutionHandle`は`!Send + !Sync`で、作成したthread上からだけ操作する。`poll`だけがReady/YieldedをRunningへ進め、1 slice以内に戻る。`pause`はCreated/Linked/Ready/Yieldedでだけ成功し、`resume`はPausedでだけ成功する。Running中はmutable borrow中なので別操作できず、terminalでは`HandleError::Terminal`を返す。

`set_waker(Some(w))`は作成threadから呼び、以前のwakerを置換する。admission取得、host/audit ticket完了、cancel、deadline timerは状態をreadyにした後でwakerを呼ぶ。wakeはedge-triggered hintで複数通知を1回へcoalesceでき、waker callbackはhandleへ再入せずhost event loopへ通知するだけとする。lost wakeを避けるため、登録は「waker保存→ready flag再確認→readyなら即wake」の順に行う。`set_waker(None)`で解除でき、waker自体は`Send + Sync`で別threadから呼べる。hostはwake後に作成threadで`poll`する。busy-pollは不要である。

別threadから許可する操作は`CancellationToken::cancel()`とwaker invocationだけであり、continuationやcontextへのmutable referenceをhostへ公開しない。

Engineはworker threadを生成しない。`Engine`内の`AdmissionController`とrun-turn queueだけを`Send + Sync`とし、continuationは各handleの作成threadに留める。Ready execution IDをengine-wide FIFOへ置き、queue先頭のhandleだけがsemantic workを1 slice進められる。先頭でないhandleの`poll`はworkを行わず`Yielded(SchedulerPreempted)`を返す。hostはwakeされたhandleをpollする責任を持ち、先頭handleをpollしなければ全体の進行は停止するが、上限超過や順序飛越は起きない。

非terminal handleのdropはcancelをlinearizeし、pending host callを`Detached`で閉じ、language-stateをrollbackし、logical `Terminal(Cancelled)`をappendする。sinkがPendingならjournalをEngineのbounded orphan-audit queueへmoveしてからcontext borrowを解放する。orphan queue満杯時はdrop前に予約済みTerminal slotを使い、以降の新規executionを`AuditUnavailable`でfail-closedにする。Dropはblocking I/Oやpanicを行わない。

### 9.2 状態遷移

```text
create_execution --active slot予約---------------------------> Created
start --active slot予約--------------------------------------> Linked
create_execution/start --queue slot予約----------------------> Yielded(AdmissionQueued { resume_to })
Yielded(AdmissionQueued { resume_to }) --slot変換-------------> resume_to
Created --pollでlink成功--> Linked --pollでrun-turn登録-------> Ready --poll--> Running
Created/Linked --失敗----------------------------------------> Terminal
Running --slice/host/audit待ち--> Yielded --再queue----------> Ready
Created/Linked/Ready/Yielded --pause-------------------------> Paused
Paused --resume----------------------------------------------> resume_to
Created/Linked/Ready/Running/Yielded/Paused --cancel等-------> Terminal
```

- `Created`: rootの`CompiledScript`、context、config、tokenを所有し、active slotを取得済み。script文は未実行。
- `Linked`: import graphを実行前解決し、source/import/compiled heapとcontext baselineを課金済みで、active slotを取得済み。
- `Ready`: link済みでrun-turn queueにいる。
- `Running`: 作成threadで`poll`しているcallerだけがcontinuationを進めている。
- `Yielded`: continuationを保持し、理由の解消後にrun-turn queue末尾へ戻る。`AdmissionQueued`だけはactiveではなくqueue slotを所有し、link workをまだ始めない。
- `Paused`: hostが明示resumeするまでrun-turn queueへ戻らない。`PausedState.resume_to`に直前のCreated/Linked/Ready/Yieldedを保持し、その状態へだけ戻る。pause前にactive slotを取得済みならactiveを、未取得ならqueue slotを消費し続け、deadlineも進む。
- `Terminal`: active/queue slot、pending reservation、continuationを解放する。context commit/rollback後の状態と`ExecutionOutcome`だけをcallerへ公開する。

`poll`はrun-turn queue先頭のReadyまたは再開可能なYieldedだけをRunningへ遷移させる。同期`Engine::run`はEngineに他のnonterminal handleがない場合だけ同じhandleをterminalまでpollし、存在する場合はscriptを開始せず`StartError::ConcurrentRunRequiresPolling`を返す。複数executionは各作成threadが公開`poll`をdriveする。

### 9.3 continuationへ保存するもの

再帰するRust call stackをcontinuationとして使ってはならない。少なくとも次をheap上の明示状態として保存する。

- AST cursorまたはprogram counter、value stack、保留中operand
- call frame、lexical scope、local/global slot、captured cell/upvalue
- loop frame、`return` / `break` / `continue`の保留control flow
- `try` handler stack、unwind位置、catch対象
- linked module table、import実行位置、loaded/loading marker
- `ExecutionContext`へのtransaction journalとbaseline generation
- `BudgetUsage`、reservation、AllocationLedger、slice残量
- cancellation/pause要求、poll index
- pending host callのcall ID、ticket、予約量、結果受渡し位置
- audit sequence、未flush event、redaction context

Paused/Yielded中にこれらを外部serializeしない。process終了を跨ぐ永続化、別Engineへの移送、version間resumeは非対応である。

## 10. Contextのcommit / rollback（AUD-024）

AUD-024の方針を次で確定する。

- `Completed`とscript要求の`Exited`だけが、execution中のscript-visible stateを`ExecutionContext`へcommitする。最終`AuditEvent::Terminal`は`context_committed = true`とする。
- catch済みruntime error（script操作中のcanonical `capability` / `host` errorを含む）は通常の制御フローであり、その後executionがCompleted/Exitedならcatchより前後の変更をcommit対象として維持する。
- `Denied`、未捕捉`RuntimeError`、`HostError`、`LinkError`、budget/deadline、cancel、audit/record/replay失敗、internal failureは、execution開始時点まで**全language-stateをrollback**し、最終`AuditEvent::Terminal`を`context_committed = false`とする。`Denied` / `HostError` terminalはscript handlerがまだ存在しないlink/control-plane失敗に使い、script実行中のcatch可能errorと混同しない。
- rollback対象はbindingの追加・削除・代入、List/Dict mutation、captured cell/upvalue、function定義、loaded module markerである。
- root parse/link失敗はscriptを実行していないためcontextを変更しない。失敗moduleはloaded扱いにしない。
- stdout、filesystem、network、database、process、host function等、既に境界外でcommitした効果はrollbackしない。監査のterminal eventへ`host_effects_may_remain = true`を記録する。
- yieldとpauseはtransaction境界ではなく、journalを保持する。resume後も同じexecution transactionを続ける。

実装はmutation journalまたはcopy-on-write generationを使い、context全体のdeep cloneを禁止する。journal自身と旧valueの保持はheap budgetへ課金する。rollback処理用に追加fuelを要求せず、terminal処理のhost control-plane workとして扱うが、work量はjournal entry数で有限でなければならない。

## 11. pause中の不変性

Paused中に許可する操作は`state`、`usage`のread、`resume`、`cancel`、handle dropだけである。次は変更不可とする。

- `BudgetConfig`とdeadline
- capability grant/policy
- host provider、clock、input、output、module resolver
- root source、linked import、language revision、backend
- `ExecutionContext`内の値
- audit sink、redaction、record/replay mode

budget追加、deadline延長、capability追加を行うAPIは提供しない。別設定で続けるにはterminal後に新executionを作る必要があり、terminal continuationは再利用できない。

## 12. Engine-wide負荷制御

```rust
pub struct EngineLimits {
    pub max_active_executions: NonZeroUsize, // 既定: available_parallelism、上限64
    pub max_queued_executions: usize,        // 既定: 256
    pub default_slice_fuel: NonZeroU64,      // 既定: 10,000
}
```

`available_parallelism`取得失敗時は1とし、`max_active_executions`の既定値は`min(available_parallelism, 64)`である。activeにはactive slotを予約したCreated、Linked、Ready、Running、通常Yielded、Paused、host call/audit待ちを含む。`Yielded(AdmissionQueued { resume_to })`だけはqueue slotへ数える。Pausedや外部I/O待ちをslot外へ出して無制限handleを抱えない。

handle作成時にactive slotが空いていればCreated/Linkedへ進め、空いていなければFIFO admission queueへ入れる。active slot解放時は最古のAdmissionQueued handleのqueue slotをactiveへatomic変換する。queue満杯なら待たずに次を返し、handleを作らない。

```rust
StartError::Backpressure {
    active: usize,
    queued: usize,
    limit: usize,
}
```

queue中もdeadlineとcancelを監視する。slot解放時は最古の`Yielded(AdmissionQueued { resume_to })`だけを対応するCreated/Linkedへ進める。link失敗、cancel、drop時もqueue/active slotを1回だけ解放する。priority APIは提供しない（判断役が選択（PR #379）、Q1=A。理由: priorityは§12.1の規則3と、本節の最古から進めるadmissionの順序を崩す入口で、提供しないと言い切るほうが[マニフェスト](manifesto.md)原則1・8に沿う。priorityが無くてもhostは`PollSlice.max_fuel`（§9.1）・`EngineLimits`・budgetで待ち時間と資源使用量の釣り合いを選べるので、原則4を塞がない。採らなかった案B〔未実装範囲へ移す〕は、priorityの型・順序の規則が目標に無いまま公開APIの追加を先取りする。priorityが要るときは要望のissueから設計PRで本節に目標を書く）。

### 12.1 fairness

run-turn queueはEngine全体でFIFO round-robinとし、continuation自体ではなくexecution IDとwakerだけを保持する。

1. Readyになったexecution IDをqueue末尾へ置く。
2. queue先頭のhandleによる1回の`poll`で最大1 sliceだけ実行する。
3. sliceでyieldしたexecutionを、同時点でReadyなexecutionより前へ挿入しない。
4. host call/audit完了でwakeしたexecutionも末尾へ置く。
5. 同じexecutionが連続してsemantic workを行えるのは、turn取得時点で他にReadyがない場合だけとする。

公平性は実行回数ではなくslice機会に対して保証する。Engineはhost threadをspawnせず、hostがqueue先頭handleをpollしない場合の進捗は保証しない。host adapterとaudit sinkは別のbounded queueを持ち、その詰まりをcaller threadへblocking伝播させずyield/backpressureへ変換する。

## 13. 既存環境変数からの移行

現行の`TSUMUGI_MAX_STEPS`と`TSUMUGI_MAX_COLLECTION_SIZE`はprocess-globalな互換入口として1 release cycleだけ残し、その後削除する。

| 旧設定 | 新設定 | 移行規則 |
|---|---|---|
| `TSUMUGI_MAX_STEPS` | `BudgetConfig.total_fuel` | embedding側の明示値が最優先。CLIで明示値がない場合だけ起動時に1回読み、同値へ設定してdeprecation warningを出す |
| `TSUMUGI_MAX_COLLECTION_SIZE` | `BudgetConfig.max_collection_elements` | 同上。`OnceLock`を使わず、executionごとのconfigへcopyする |

Slice 2で追加した上限のlegacy key（`TSUMUGI_MAX_SINGLE_STRING_BYTES` / `TSUMUGI_MAX_STRING_ALLOCATIONS` / `TSUMUGI_MAX_STRING_BYTES` / `TSUMUGI_MAX_SINGLE_SOURCE_BYTES` / `TSUMUGI_MAX_SOURCE_COUNT` / `TSUMUGI_MAX_SOURCE_BYTES` / `TSUMUGI_MAX_IMPORT_COUNT` / `TSUMUGI_MAX_IMPORT_BYTES` / `TSUMUGI_MAX_LIVE_HEAP_BYTES` / `TSUMUGI_MAX_INPUT_CALLS` / `TSUMUGI_MAX_INPUT_BYTES` / `TSUMUGI_MAX_OUTPUT_CALLS` / `TSUMUGI_MAX_OUTPUT_BYTES` / `TSUMUGI_MAX_HOST_CALLS` / `TSUMUGI_MAX_HOST_REQUEST_BYTES` / `TSUMUGI_MAX_HOST_RESPONSE_BYTES` / `TSUMUGI_MAX_HOST_CALL_BYTES`）も、上表と同じ移行規則で扱う（2026-10-20決定）。各keyは同名の`BudgetConfig`上限fieldへ写し、数値として解釈できない値は無視して既定を残す。

新fuelはstatement・expression等も課金するため、同じ数値でも旧step limitより早く到達し得る。互換mappingは安全側であり、旧実行量の完全再現を保証しない。

legacy envを読むのはCLI adapterだけで、libraryはprocess envを読まない（上書きはenv非依存の入口でCLI adapterから渡す）。CLI adapterは起動時に1回だけenvを読み、tree/VMのfile・stdin・REPLの全経路へ同じ上書きを適用する。budgetの使用量はexecutionごとに新しい`BudgetUsage`で数え、同じcontextの使用量を手で戻す公開APIは持たない。REPLの各入力は1 executionとし、execution間ではcontextだけを引き継ぐ。

`MAX_AST_DEPTH`、`MAX_IMPORT_DEPTH`、`MAX_USER_CALL_DEPTH`は環境変数化せず、language revisionに紐づく構造上限として維持する。将来configurableにする場合もbudgetと同じ不変configへ置き、paused中変更は許さない。

## 14. 実装slice

各スライス小節はそのスライスを実装した時点の記録であり、書き換えない。現在の逸脱・未実装範囲は冒頭の逸脱一覧を見ること。

各sliceは独立PRとし、前sliceの受入基準を満たしてから次へ進む。

### Slice 1: budget型とlegacy adapter

実装状況: ✅ 実装済み（`src/budget.rs`）。詳細は末尾の注記を参照。

- `BudgetConfig`、`BudgetUsage`、`BudgetExceeded`、checked arithmetic、固定優先順位を実装
- CLIだけに旧環境変数adapterを置き、libraryは明示configを要求
- fake monotonic clockを導入
- まだ同期実行だが、既存step/collection検査を共有BudgetLedger経由へ移す

> **Slice 1 実装注記（2026-09-11）**
>
> `src/budget.rs` に第3節の公開型（`BudgetConfig` / `BudgetCounters` / `BudgetPeaks` /
> `BudgetUsage` / `BudgetExceeded` / `BudgetUnit` / `BudgetResource` / `ExecutionPhase`）、
> `ControlStop`、`MonotonicClock` / `MonotonicInstant` / `FakeClock`、`CancellationToken`、
> `BudgetLedger` を実装した。`reserve_all` / `commit` / `refund` は第7節の checked
> arithmetic と第7.2節の固定優先順位（`BudgetResource::priority`）に従う。overflow は
> `requested = u64::MAX` の `BudgetExceeded` へ写像し wrap しない。`BudgetConfig::standard`
> は第3.1節の既定値を、`from_legacy_env` / `for_legacy` は `TSUMUGI_MAX_STEPS` /
> `TSUMUGI_MAX_COLLECTION_SIZE` を fuel / collection 上限へ写す legacy 入口を提供する
> （2026-10-20: `from_legacy_env` は削除し、env の読み込みは CLI adapter へ移した。§13 実装注記）。
>
> tree evaluator（`src/eval.rs`）と VM（`src/vm.rs`）の step 検査を `charge_fuel(1, Run)`
> へ、collection 検査を `check_collection_elements` / 共有 handler へ渡す
> `max_collection_elements` へ一本化した。`builtin_core` の process-global な `OnceLock`
> collection 上限は廃止し、上限値は各 execution の ledger config を単一の正本とする。
> `ControlStop` は Slice 1 では既存の `step_limit` / `collection_limit` エラーへ写像し、
> 観測挙動を変えない（既存 golden・回帰テストは不変で通過）。
>
> Slice 1 の範囲外（後続 slice）: fuel 全 charge point の展開・heap/string/source/I-O
> accounting は Slice 2。ledger charge 経路での deadline / cancel checkpoint は Slice 4
> （現状 `check_deadline` は no-op、cancel は `charge` 前確認のみ）。共有 builtin の
> per-item collection peak 反映（`note_collection_elements`）は未接続。library の
> 明示 config 要求は `Evaluator::with_budget` を用意済みだが、公開 `Engine` API への
> `ExecutionRequest` 配線は Slice 3。

### Slice 2: source・string・heap・I/O accounting

- string accounting（✅ 実装済み）: per-item `SingleStringBytes` と cumulative
  `StringAllocations`/`StringBytes` を `BudgetLedger::charge_string` /
  `charge_result_strings` で課金する。§7.2 の固定優先順位（`SingleStringBytes` <
  `StringAllocations` < `StringBytes`）に従い、cancel を charge 前に確認する。共有
  builtin handler（`builtin_core::dispatch`）が新規生成する String body（scalar /
  List / Dict key を含む）へ、tree（`builtin.rs`）と VM（`vm.rs`）の dispatch 呼び
  出し側から共通で配線する。`control_stop_to_error` を `budget` へ集約し両 engine の
  error 写像を一本化。legacy env `TSUMUGI_MAX_SINGLE_STRING_BYTES` /
  `TSUMUGI_MAX_STRING_ALLOCATIONS` / `TSUMUGI_MAX_STRING_BYTES` を追加。既定上限では
  観測挙動を変えない。この cumulative 会計は §5.3 のとおり解放しても減らさず、String body の
  live heap（`HeapBytes`）per-drop 追跡（PR-b、下記）とは独立した別会計である。string
  リテラル・`+` 連結・f-string 経路の課金（✅ 実装済み）: これらは tree/VM で dispatch を
  経由しないため、生成点で同じ `track_result`（cumulative `charge_string` ＋ live heap
  `new_str`）を通す。tree は `Evaluator::eval_expr` の `Expr::Str`・`BinOp`（`eval_binop`
  結果）・`Expr::FStr` で、VM は `OpCode::LoadConst`（String 定数のみ）・`OpCode::Add`
  （結果が String のとき）・`OpCode::FStrConcat` で課金する。既定上限では観測挙動を
  変えない。tree/VM の f-string リテラル部分の課金差は第14節 Slice 6 で解消済み: VM は
  f-string のリテラル部分を課金しない `LoadConstRaw`（定数表からの非課金 load）で積み、
  tree と同じく結合後の最終 body だけを `FStrConcat` が課金する。これにより tree は
  リテラルを `push_str` で結合し個別課金しない会計と一致し、リテラル部分を含む f-string の
  cumulative `StringAllocations`/`StringBytes` が両 engine で等しくなる。
- source / import accounting（✅ 実装済み）: per-item `SingleSourceBytes` と cumulative
  `SourceCount`/`SourceBytes`、`ImportCount`/`ImportBytes` を
  `BudgetLedger::charge_source` / `charge_import` で課金する。§5.3 のとおり root を
  `source_count` の 1 本目として数え、初めて解決した各 import module を `charge_source`
  （`source_bytes`）と `charge_import`（`import_bytes`）の両方へ課金する。§7.2 の固定
  優先順位（`SingleSourceBytes` < `SourceCount` < `SourceBytes`、`ImportCount` <
  `ImportBytes`）に従い、cancel を charge 前に確認する。課金は `Link` フェーズで最初の
  文を実行する前に行い、超過なら 1 文も実行しない。`ModuleLoader::link` が初めて解決した
  import の生 byte 長（`LoadedModule`）を返し、tree（`Evaluator::charge_link`）と
  VM（`Vm::charge_link`）が共通規則で課金する。root source byte 長は `CompiledScript`
  （tree）と CLI 入口（VM）から渡す。cache hit（解決済み module ID）は数えない。
  legacy env `TSUMUGI_MAX_SINGLE_SOURCE_BYTES` / `TSUMUGI_MAX_SOURCE_COUNT` /
  `TSUMUGI_MAX_SOURCE_BYTES` / `TSUMUGI_MAX_IMPORT_COUNT` / `TSUMUGI_MAX_IMPORT_BYTES`
  を追加。既定上限では観測挙動を変えない。
- I-O accounting（✅ 実装済み）: input / output / host call の count + bytes を
  reserve/commit/refund（§7）で課金する。`BudgetLedger::charge_input`（`InputCalls` +1・
  `InputBytes`）・`charge_output`（`OutputCalls` +1・`OutputBytes`）・`charge_host_call_request`
  （`HostCalls` +1・`HostRequestBytes`）・`charge_host_response_bytes`（`HostResponseBytes`）
  を追加した。§6.1 のとおり stdio（`print` / `input`）は host call でもあるため、input /
  output 固有 counter に加えて `HostCalls` / `HostRequestBytes` / `HostResponseBytes` /
  `HostCallBytes` へも co-charge する（input は request 0・response = payload、output は
  request = payload・response 0）。host call は request 側（count 含む）を境界へ入る前に、
  response 側を結果確定後に課金する 2 phase で、`HostCalls` は request 側で 1 回だけ数える。
  §7.2 の固定優先順位（`InputCalls` < `InputBytes` < `OutputCalls` < `OutputBytes` <
  `HostCalls` < `HostRequestBytes` < `HostResponseBytes` < `HostCallBytes`）に従い、cancel を
  charge 前に確認する。tree（`builtin.rs` の `print` / `input` と PureCore dispatch wrapper）と
  VM（`vm.rs` の `OpCode::Print`・`input` arm・`exec_builtin` dispatch wrapper）が同じ論理
  位置で共通に課金する。byte 数は host 境界で実際に受け渡す UTF-8 payload の長さ（`print` は
  join 後の出力・`input` は受け取った行・`write_file`/`append_file` は書き込み内容・
  `read_file`/`read_lines` は読み込み内容）で、Rust object の capacity や transport header は
  含めない（§6.1）。本 Slice の host call 対象は payload byte が明確な filesystem read/write
  builtin（`read_file`/`read_lines`/`write_file`/`append_file`、`builtin_core::is_host_call_builtin`）
  と stdio に限る。path 判定・env・clock 等その他の host 境界 builtin の課金は Phase 2 の
  capability / host function 配線で扱う（本 Slice では未対象）。エラー写像は
  `control_stop_to_error` に I-O resource の arm を追加し、`error.rs` の
  `input_calls_limit` / `input_bytes_limit` / `output_calls_limit` / `output_bytes_limit` /
  `host_calls_limit` / `host_request_bytes_limit` / `host_response_bytes_limit` /
  `host_call_bytes_limit`（`ErrorKind::IoLimit` = `io_limit`）へ tree/VM 共通で写す。legacy env
  `TSUMUGI_MAX_INPUT_CALLS` / `TSUMUGI_MAX_INPUT_BYTES` / `TSUMUGI_MAX_OUTPUT_CALLS` /
  `TSUMUGI_MAX_OUTPUT_BYTES` / `TSUMUGI_MAX_HOST_CALLS` / `TSUMUGI_MAX_HOST_REQUEST_BYTES` /
  `TSUMUGI_MAX_HOST_RESPONSE_BYTES` / `TSUMUGI_MAX_HOST_CALL_BYTES` を追加。既定上限では観測
  挙動を変えない。descriptor 上限・stream 途中停止・capability 拒否時の課金差
  （§6.1 後半・§6.2）は host function / capability 面が入る Phase 2/4 で扱う。
- heap accounting 基盤（✅ 実装済み）: `AllocationId(u64)` と per-execution
  `AllocationLedger` を `src/budget.rs` に導入した。§5.1 の論理サイズ表を `heap_size`
  純関数群として固定し（Value slot / String body / List・Dict body / tree・VM function
  instance / AST root・node / bytecode chunk / import record / continuation frame /
  handler / rollback journal entry）、`BudgetLedger::charge_heap` / `release_heap` が
  live heap を checked add / saturating sub で管理する。上限超過・overflow は §7.2 の
  固定優先順位（`HeapBytes` は Fuel の次）で `BudgetExceeded(HeapBytes)`、`AllocationId`
  の発行 overflow は 0 へ wrap せず `ControlStop::InternalFailure(AllocationIdExhausted)`
  にする。`usage()` が `live_heap_bytes` / `peak_heap_bytes` を反映する。legacy env
  `TSUMUGI_MAX_LIVE_HEAP_BYTES` を追加。§5.2 の context baseline 走査
  （`charge_context_baseline`、反復 worklist + `Rc` pointer visited set）は純関数として
  実装・単体テスト済みだが、collection の per-drop release 導入（下記）に伴い engine の
  `charge_link` からは呼ばない（tracked collection を二重計上するため）。非 collection の
  pre-existing context 状態（String / 関数 instance / cell）を baseline 課金する配線は、
  それらを per-drop 化する後続 PR で再導入する。
- collection（`List`/`Dict`）の per-drop release（✅ 実装済み、REV-015 案A PR-a）:
  `Value::List`/`Dict` の backing を `Rc<Tracked<T>>` にした。`Tracked<T>` は
  `AllocationId`・論理サイズ・heap 台帳への `Weak` を持ち、生成（`Value::new_list` /
  `new_dict`、`Tracked::new`）で §5.1 の body サイズを課金し、この backing を指す最後の
  `Rc` が drop した瞬間に `Drop` で release する（§5.2）。`Rc::clone`（共有）は無課金。
  COW mutation（index 代入・push/pop）は `detach`＋`retrack` で、単独所有なら in-place・
  共有なら新 `AllocationId` を発番して複製し、要素数変化ぶんの delta だけ課金/release する。
  compile 時の空リテラル定数は untracked（`Tracked::constant`）で、最初の mutation か
  dispatch 境界の `track_result` で tracked へ昇格する。builtin_core が返す collection は
  untracked で作られ、engine（tree=`builtin.rs`, VM=`vm.rs`）の dispatch 境界 `track_result`
  が tracked へ変換して課金する。tree/VM 両対応。未捕捉エラーの AUD-024 rollback では、
  巻き戻しで drop される tracked collection が `Drop` で自動 release される。既定上限では
  観測挙動を変えない。
  - push/pop の full-clone 差（✅ Slice 6 で解消済み）: 以前は VM の `push`/`pop` が
    `CallBuiltin` + 書き戻しで backing を full-clone してから `track_result` で丸ごと課金
    したため、tree の in-place delta 課金と異なり操作のたびに新旧 backing が一瞬同時に
    live になり peak_heap がスパイクしていた。`pop` は `OpCode::PopUpdate`（→
    `list_pop_tracked`）、`push` は `OpCode::ListPushBinding`（→ `list_push_tracked`）で、
    どちらも対象 binding storage を直接書き換える in-place 経路へ切り替え、tree engine と
    同じ primitive を通すようにして解消した。`ListPushBinding` は `SetIndex` と同じ binding
    storage 経路で、backing の `Rc` を operand stack へ複製しないため、一意所有では COW
    複製なしの delta（+32 byte）だけを課金する（共有 backing は tree と同じく `detach_list`
    が COW 複製する）。`builtin_push` / `builtin_pop` は builtin registry 契約・エラー
    メッセージ parity のため残置する。paired test は `tests/scaling.rs` の
    `push_peak_heap_has_no_full_clone_spike_across_engines`（push 後に
    `peak_heap == live_heap` となり full-clone スパイクが消えたことを両 engine で固定）・
    `push_to_shared_backing_has_no_spike_across_engines`（共有 backing への push も
    スパイクしないことを固定）・`push_live_heap_is_linear_not_quadratic_across_engines`
    （live heap が O(N) に収まる回帰ゲート）。
  - 空リテラル差（✅ Slice 6 で解消済み）: 以前は VM の空リテラル `x=[]` / `x={}` が
    untracked 定数のまま変数へ渡り、最初の mutation まで body 24 byte を課金しなかった。
    `OpCode::LoadConst` が String だけでなく List / Dict も `track_result` に通すように
    して、空 collection も materialize 時に body を課金し、tree engine（`eval.rs` の
    `Expr::List`/`Expr::Dict` が `new_list`/`new_dict` で生成時課金）と揃えた。非空リテラル
    は `track_result` が空 body を 1 度課金したあと `ListPush`/`DictInsert` が tracked
    backing へ delta 課金するため合計は tree と同じで二重課金しない。paired test は
    `tests/scaling.rs` の `empty_collection_literal_live_heap_matches_across_engines`
    （スカラー変数の増分を基準に、空 List/Dict の増分がちょうど body ぶん多いことを両
    engine で固定）。
- 未実装（後続 PR）: AST / bytecode chunk / imported module record / rollback journal の
  per-drop 追跡（PR-d）。cell・tree/VM 関数 instance・String body は PR-b/PR-c で実装済み。
  - サブスライス分割（実装順）: collection per-drop（案A PR-a、✅ 済み）に続けて、
    依存の少ない順に切り出す。
    - **PR-b: String body の per-drop 追跡（✅ 実装済み）** — `Value::Str` の backing を
      `String` から `Rc<Tracked<String>>` へ変更し、§5.1 の String body（24 + byte 長）を
      生成時に live heap（`HeapBytes`）へ課金し、最後の参照 drop で release する。
      collection と同じ `Tracked<T>` + dispatch 境界 `track_result` パターンを横展開する。
      cumulative `StringAllocations`/`StringBytes`（§5.3、解放で減らさない累積値）は
      **据え置き**、live heap 課金を**追加**する。両会計は独立で、既定上限では観測挙動を
      変えない。`Value::Str` は他の per-drop 対象（cell / 関数 instance）と backing を
      共有しないため、単独で切り出せる。§5.3 の「substring が既存 body を共有する実装なら
      新規 allocation として数えない」共有最適化は本 PR の範囲外（`Rc<Tracked<String>>`
      は共有可能な backing だが、現行の連結・substring は依然 copy を作る）。
    - **PR-c: cell（`SharedValue`）＋ tree/VM 関数 instance の per-drop 追跡（✅ 実装済み）**
      — `SharedValue` の backing を `RefCell<Value>` から `Rc<Tracked<RefCell<Value>>>`
      へ変更し、cell 生成点（tree=`Env::set`、VM=`ensure_local_cell`）で §5.1 captured
      cell（32 byte）を live heap へ課金し、最後の参照 drop で release する。`Env` に heap
      台帳への `Weak` を持たせ `Env::set` を fallible 化した（呼び出し元へ `?` 伝播）。
      関数 instance は `Value::Fn` / `Value::VmFn` へ `header: Rc<Tracked<()>>` を持たせ、
      生成時（FnDef/Lambda 評価・`MakeClosure`）に §5.1 の header（tree: 64 + 16×captured
      / VM: 48 + 16×upvalue）を課金し drop で release する。captured / upvalue cell 実体は
      cell 側で別途課金するため header ぶんだけ計上し、二重計上しない。`Rc::clone`（共有・
      capture）は無課金。cell は関数 instance（captured / upvalue）の前提となるため一体で
      扱った。collection・String・cell・関数 header がすべて per-drop 追跡されたことで、
      同じ台帳を跨ぐ REPL/実行では pre-existing な live heap が自動的に持ち越され、Link
      境界での baseline 再走査は不要になった（`charge_link` は baseline 課金を行わない。
      `charge_context_baseline` は fresh ledger モデルの埋め込み API 用に温存）。既定上限
      では観測挙動を変えない。
    - **PR-d: AST / bytecode chunk / imported module record / rollback journal の per-drop
      追跡（✅ 実装済み）** — `Value` ツリーに現れず所有構造側が保持する heap object を、
      関数 header（PR-c）と同じ課金トークン（`HeapToken = Tracked<()>`、`Value::new_heap_token`
      で §5.1 論理サイズを課金し drop で release）で追跡する。§5.3「AST または bytecode」に
      従い、tree engine は AST を、VM は bytecode chunk を課金する（両者は同じ source の
      別 artifact で、engine ごとに一方だけを持つ）。
      - **imported module record**（両 engine）: `ModuleLoader` が canonical path をキーに
        record token（`imported_module_record` = 96 + module ID の UTF-8 byte 長）を保持し、
        `loaded` set と寿命を揃える。`charge_link` が Link フェーズで課金し、`forget`
        （未捕捉エラー rollback）または loader drop で release する。VM は loader を所有
        しないため、`Vm::charge_link` が token を返し、loader 所有者（CLI 入口）が登録する。
      - **AST**（tree のみ）: linked program（root + 全 Stmt / Expr node）の §5.1 論理サイズ
        （`AST program root` 64 + 各 node の `ast_node` = 64 + 所有 identifier / string literal
        の byte 長）を `Evaluator::charge_link` が Link フェーズで一括課金し、execution の
        寿命で token を保持する。REPL は入力ごとに前 AST token を release してから課金する。
      - **bytecode chunk**（VM のみ）: root chunk と全 prototype chunk（`MakeClosure` が
        `VmFn` へ clone 共有する `Rc<Chunk>`）を transitive に走査し、各 distinct chunk を
        1 回ずつ `bytecode_chunk`（64 + 16×opcode + 32×constant）で課金する（§5.2 の共有は
        1 回課金）。`Vm::run` は execution 寿命で保持し、`run_repl_chunk` は入力単位で
        入れ替えて release する。持続 closure が prototype chunk を retain する REPL ケースの
        parity 差は第14節 Slice 6 で closure-retain 課金（下記「closure が retain する code の
        課金（A-1）」）として扱う（VM が experimental の間）。
      - **rollback journal entry**（両 engine、AUD-024）: undo journal（tree=`SubmissionJournal`、
        VM=`ReplStackCheckpoint`）が entry ごとに `rollback_journal_entry` の固定 overhead
        （48 byte）を課金するトークンを積み、submission の commit / rollback で journal ごと
        drop して release する（§10「work 量は journal entry 数で有限」）。保持する旧 value の
        到達 payload（List / Dict / String body）は、entry の握る `Rc` が対象 backing の
        `Tracked` を生かし続けるため既に live heap に計上されており、ここで再課金しない
        （§5.2 の共有は 1 回課金）。tree は journal 記録経路を fallible 化して超過を伝播し、
        VM は infallible な checkpoint 経路の超過を保留して次の命令の dispatch 前に
        surface する（F-1 以降は fuel 課金と切り離した全命令の `surface_pending_heap_stop`）。既定上限では観測挙動を変えない。
  - `charge_context_baseline`（全 heap object を 1 回ずつ論理課金する純関数）は、collection・
    String・cell・関数 header・AST・chunk・import record・journal がすべて per-drop 追跡された
    ことで engine の `charge_link` からは呼ばない（tracked 分を二重計上するため）。execution
    ごとに台帳を作り直す埋め込み API（fresh ledger モデル、後続 Phase）用に温存し、単体
    テストで固定する。

### Slice 3: explicit continuation

- tree evaluatorの再帰的な実行状態を明示frame/cursorへ変換
- `ExecutionHandle`と全`ExecutionState`、`poll`、slice fuel、yieldを実装
- 同期`Engine::execute`はhandleをterminalまでpollする互換wrapperにする

Slice 3 は実行の「形」を変える最初の slice であり blast radius が大きいため、Slice 2 と
同様に依存の少ない順で 4 つの sub-PR へ分割する。各 PR は独立して緑（`cargo fmt --check`
/ `cargo clippy --all-targets -- -D warnings` / `cargo test`）にし、前 PR の受入基準を満たして
から次へ進む。VM の continuation / charge parity は第14節 Slice 6（VM が experimental の間）
で扱い、Slice 3 は tree evaluator を対象とする。cancel / pause / transaction（AUD-024 の
journal は既に一部実装済み）と admission / scheduler / host pending は Slice 4/5 の範囲で、
Slice 3 には含めない。

- **PR-a: 公開 state-machine surface + poll-to-terminal core（✅ 実装済み、最初の一手）** —
  §9 の公開型（`ExecutionHandle` / `ExecutionState`（`Created` / `Linked` / `Ready` /
  `Running` / `Yielded(YieldReason)` / `Paused(PausedState)` / `Terminal`）/ `PollSlice` /
  `PollResult` / `HandleError` / `ExecutionRequest`）と、拡張版 `ExecutionOutcome`（§9 の
  terminal payload）を `engine.rs` / `lib.rs` へ追加する。`Engine::create_execution`（Created
  から）/ `Engine::start`（Linked から）と `poll` を実装するが、**この PR の `poll` は初回に
  既存の再帰 `Evaluator::run` を一気に terminal まで回して `PollResult::Terminal` を返す**
  （continuation の書き換えはまだ行わない）。同期 `Engine::execute` は handle を terminal まで
  poll する互換 wrapper にする。§1.1 の統合規則（`ExecutionRequest.budget` は有限
  `BudgetConfig`、公開 `ExecutionHandle` は `!Send + !Sync`、state は §9 の enum だけ）を満たす。
  状態遷移（`Created→Linked→Ready→Running→Terminal`）・`HandleError::Terminal` /
  `InvalidState` の合法/不合法 matrix・terminal 後の再 poll 拒否をテストで固定する。
  allocation 形状を変えないため scaling / golden スイートに影響しない。後続 PR は、この
  安定した handle の裏側を差し替える形で進める。
  - 実装（`src/engine.rs` / `src/lib.rs`）: `ExecutionState`（`Created` / `Linked` /
    `Ready` / `Running` / `Yielded(YieldReason)` / `Paused(PausedState)` / `Terminal`）・
    `YieldReason`・`PauseReason`・`PausedState`・`ResumeState`・`PollSlice`・`PollResult`・
    `HandleError`・`ExecutionRequest`・`ExecutionHandle`・拡張 `ExecutionOutcome`
    （`Completed` / `RuntimeError { error }` / `LinkError { error }`）を追加。`Engine::create_execution`
    （Created から）/ `Engine::start`（Linked から）/ `ExecutionHandle::poll` を実装し、`poll` は
    `Created`/`Linked`/`Ready`/`Yielded` から `Running` を経て `run_phased`（Link/Run を区別する
    `Evaluator` の新 API）を terminal まで回し `PollResult::Terminal { outcome, usage }` を返す。
    Link 失敗を `LinkError`、実行中失敗（予算 limit 系を含む）を `RuntimeError`、正常完了を
    `Completed` へ写す。terminal 後の `poll`/`pause`/`resume` は `HandleError::Terminal`。
    `ExecutionHandle` は `PhantomData<*const ()>` で `!Send + !Sync`。`Engine::execute` /
    `execute_repl_submission` は handle を terminal まで poll する互換 wrapper で、戻り値契約
    （`Ok(Completed)` / `Err(TsumugiError)`）を維持する。最終 `BudgetUsage` は `PollResult::Terminal`
    の `usage` で観測し、outcome には二重に持たせない（§1.1）。
  - 本 PR で意図的に未実装（型を骨格に留めるか公開しない）: slice fuel での `Yielded`（PR-d）、
    `pause`/`resume` の実効化（Slice 4。terminal 以外では `InvalidState` を返す骨格）、`Exited`
    （REV-023）、`Denied`/`HostError`/`BudgetExceeded`/`DeadlineExceeded`/`Cancelled` などの構造化
    terminal（Slice 4/5・Phase 2。現状予算超過は `RuntimeError` 内）、scheduler / admission /
    backpressure（Slice 5）、`CapabilitySet` / `ExecutionId` / `LinkOptions`（Phase 2）。
    `ExecutionRequest` は budget/capability/cancellation を持たない最小骨格で、入口
    `ExecutionRequest::new()` を維持したまま後続で field を足す。
- **PR-b: statement / block / loop の明示 frame stack（✅ 実装済み）** —
  `exec_program` / `exec_block` / `exec_stmt` の Rust 再帰を、ヒープ上の frame stack + cursor
  と driver ループへ置き換える。`EvalResult`（`Return` / `Break` / `Continue`）で Rust
  スタックを巻き戻していた制御フローを、loop / block frame 上の保留 control-flow 状態へ移す
  （§9.3）。`eval_expr` は当面再帰のまま（式は浅く bounded）。§5.1 の `continuation_frame`
  （96 + local slot 32×count）heap 課金をここで配線する。
  - 実装（`src/eval.rs` / `src/env.rs` / `src/builtin.rs`）: `exec_stmt` の戻り値を
    `StmtStep`（`Val` / `Flow(FlowSignal)` / `Enter(Frame)`）化し、複合文（`if` / `while` /
    `for` / `try`）は子 `Frame` を組み立てて `Enter` を返す。`drive_body(root: &[Stmt])` が
    ヒープ上の `Vec<Frame>` + cursor を回す driver ループで、`exec_program` / 関数本体
    （`eval_call`）/ callback 本体（`builtin.rs`）/ `if`・`try`・ループ本体がすべてこれを通る。
    `Frame` は実行中の文列・cursor・`FrameKind`（`Block` / `Scoped` / `While` / `For` / `Try`）・
    `scope_base`（pop 時に `env.truncate_scopes` で巻き戻すスコープ深さ）・`heap_charge`
    （pop 時に release する continuation heap）を持つ。制御フローは Rust スタックの巻き戻し
    ではなく `unwind_flow` が frame stack を明示 unwind する（`Return` は関数活性境界まで、
    `Break` は最も近いループ controller frame ごと畳み、`Continue` は本体 Block frame だけ
    畳んで controller を残し次反復へ）。ループ本体は反復ごとに `push_scope` / continuation
    heap 課金 / `pop_frame` で release し、`for` は開始時に materialize した items と反復元
    collection を frame が保持して従来の live-heap 寿命を保つ。`while` / `for` の末尾
    `count_step`（fuel）は controller frame の `pending_step` で「本体 1 反復完了後・次反復
    判定前」に課金する（従来順序を保つ）。`try` 本体は `Try` frame で実行し、捕捉エラーは
    `handle_error` が内側 frame を畳んで try スコープを解放し、独立スコープの catch 本体を
    実行する `Scoped` frame へ差し替える（fuel/collection/heap を含む全 `Err` を捕捉する
    現行挙動を保つ）。continuation_frame heap は各 frame の push で課金し pop / unwind /
    catch 切替で release する。`env` に `scope_depth()` / `truncate_scopes(len)` を追加。
    関数呼び出し（`eval_call`）と式（`eval_expr`）は当面 Rust 再帰のまま（PR-c / 式は bounded）。
  - 観測挙動はほぼ不変で、次の 2 点だけ意図的に変える。(1) ループ外 break/continue の
    エラー行を offending 文の行へ揃える。従来の tree は関数呼び出し位置やトップレベル
    複合文の行を使い VM（compile 時に break/continue 文の行で検出）と食い違っていたが、
    frame stack 化に伴い `EvalResult::Break`/`Continue` に文の行を持たせ、両 engine を
    文の行へ収束させた（tree/VM parity の改善、roadmap の差異縮小方針に沿う）。既存の
    canonical error inventory はトップレベル bare break のみで両 engine 一致は保たれる。
    (2) `if` ブロックが continuation_frame（96 byte）を新たに課金するため、これに依存する
    heap rollback テストの上限を 7400→9600 へ調整した（release 性質は不変）。ループの反復
    進行中（2 回目以降の condition 再評価・末尾 count_step・反復スコープ束縛）に起きる
    エラーも、従来どおり囲む try/catch が捕捉する（advance 経路のエラーも `handle_error`
    を通す）。`tests/fixtures/try_catch` に 2 回目 condition 評価での除算エラーを catch する
    ケースを追加して両 engine で固定した。
- **PR-c: 関数呼び出し・try handler の明示 frame（✅ 実装済み）** —
  `eval_call`（`src/eval.rs`）と callback の `call_fn_value`（`src/builtin.rs`）を、Tsumugi の
  関数呼び出しがヒープ上の明示 call frame を積む形へ変換した。VM の `CallFrame` をミラーする
  `FrameKind::Call { saved_scopes }` を追加し、PR-b の driver ループを共通 `run_driver(frames)`
  へ抽出したうえで、関数本体を実行する `drive_call_body(def, saved_scopes)` を新設した。
  - 実装（`src/eval.rs` / `src/builtin.rs`）: `drive_call_body` は呼び出す関数の
    `Rc<FnDef>` をローカルに保持し、その `&def.body` を root frame（`FrameKind::Call`）の
    `stmts` として渡す。これにより関数本体とそこから派生する `if`/ループ/`try` の子 frame は、
    呼び出しの実行全体を通じて生きるこの本体 AST を借用でき、frame が自分の所有物を借用する
    自己参照を避ける（VM の `CallFrame` が `Rc<Chunk>` を保持し `ip` で index するのに対応する
    tree 側の等価な寿命管理）。呼び出し元（`eval_call` / `call_fn_value`）は従来どおり
    `env.push_call_frame()` でスコープを退避し、captured cell / self-binding / 引数を束縛し、
    call trace を積んでから、退避情報 `saved_scopes` を Call frame へ預けて `drive_call_body`
    を呼ぶ。Call frame の `pop_frame` が全終了経路（正常完了・`return` unwind・エラー unwind）で
    `env.pop_call_frame` と call trace の巻き戻しを一元的に行うため、呼び出し元側の終了経路ごとの
    手動 `pop_call_frame` を廃止した。`return` は `unwind_flow` が最も近い Call frame まで畳んで
    値を produce し、`break` / `continue` は Call 境界を越えられずそのまま surface して
    呼び出し側が「ループ外」エラーへ写す。エラー時の call trace は、frame を畳む前・発生時点の
    `call_stack` を snapshot する `attach_trace`（VM の `attach_trace` と同じ意味論。`with_trace`
    は既存トレースを上書きしないため最深トレースが保たれる）で付加する。
  - `try` handler は PR-b 時点で既に明示 frame stack 上の `FrameKind::Try`（driver の
    `handle_error` が最も近い Try frame へ unwind）として実装済みであり、これが VM の
    `TryHandler` stack をミラーする。PR-c の Call frame 化により、呼び出し境界を越えた
    try/catch の伝播は各呼び出しが独立した frame stack を持つ再入で自然に分離される
    （callee 内の未捕捉エラーは Call frame まで畳んで `Err` を返し、caller の driver が
    自分の Try frame で捕捉する）。
  - 観測挙動は不変（既存の全テストが緑、tree/VM の trace・catch・parity テストを含む）。
    再入モデルのため呼び出しごとに 1 段の Rust フレームは残り、`main.rs` の 8 MiB 実行
    スレッドと呼び出し深度上限 128 はそのまま維持する（式評価が Rust 再帰である以上、
    呼び出しごとの Rust フレーム除去には明示式評価スタックが必要で、それは範囲外。
    スレッド縮小は必須ではない）。
- **PR-d: slice fuel + yield（✅ 実装済み）** —
  slice-fuel accounting 層を足し、driver ループの文/反復境界で `PollSlice::max_fuel` を確認する。
  total 残量はあるが slice 残量を超える場合は、その境界で `Yielded(SliceFuelExhausted)` を返し、
  `poll` が評価器の永続 frame stack（PR-d-1）から再開できるようにする（§4.2）。PR-d-1 で
  continuation を Evaluator 所有の `'static` frame stack へ移したことが前提になる。
  - 実装（`src/eval.rs`）: `Evaluator` に `slice_fuel_used` / `slice_fuel_limit` と実行
    セッション `session: Option<RunSession>` を追加。`count_step` は total fuel を課金しつつ
    `slice_fuel_used` を加算する（accounting のみ。yield 判定はしない）。`run_driver` は
    `(stop_depth, can_yield)` を取り、ループ先頭（= 文/反復ディスパッチ前の安全な境界）で
    `can_yield && slice_exhausted()` なら `DriveOutcome::Yielded` を返す。`slice fuel` は total を
    補充せず、実際に commit した fuel だけが total usage へ乗る（§4.2）。
  - **yield は文/反復境界だけ**（式評価は当面 Rust 再帰のままで、途中では resume 不能）。
    そのため関数呼び出し（`drive_call_body`）と callback、および同期実行
    （`run` / `run_phased` / `run_repl_submission` → `exec_program`）は `can_yield = false` で
    活性を完了まで回す。yield できるのは poll 経路のトップレベル driver だけ。呼び出し中に
    消費した slice fuel は、呼び出しから戻った後トップレベル境界で yield 判定される。
  - resume 契約: `Engine::create_execution` / `start` の初回 `poll` が `Evaluator::begin_execution`
    （link + Link フェーズ課金 + 深度検証 + REPL transaction 開始 + root frame push。実行しない）
    を呼び、以降の `poll` が `Evaluator::run_slice(max_fuel)` で永続 frame stack を 1 slice ぶん
    進める。`run_slice` は `None`（yield）/ `Some(Ok/Err)`（terminal）を返し、terminal で
    transaction を commit/rollback し未完了 module の解決マーカーを巻き戻す（AUD-024 / AUD-030）。
    `ExecutionHandle::poll` は `None` を `PollResult::Yielded { SliceFuelExhausted }` ＋
    `ExecutionState::Yielded(..)` へ、`Some` を `PollResult::Terminal` へ写す。`Engine::execute`
    は引き続き handle を terminal まで poll する互換 wrapper（`drive_to_outcome` が `Yielded` を
    ループで回して terminal まで駆動）。
  - `ExplicitYield`（`YieldReason`）は enum として定義済みだが、script / host の明示 yield surface が
    まだ無いため trigger は未配線（host 要求 pause と同じく Slice 4 で実効化する）。
  - 受入: `tests/engine_api.rs` に、小さな `max_fuel` で複数 slice に分かれて yield しても、大きな
    slice 1 回と同じ terminal かつ同じ total committed fuel へ到達すること、yield 後の resume と
    terminal 後 poll 拒否、slice 分割を跨いだ runtime error terminal を固定した。観測挙動は
    既定 slice（同期経路）では不変（597 tests green）。

#### tree-expr-continuation 実装スライス（Slice 3 PR-e：式の途中での slice yield）

> 状態: **未実装**（設計のみ）。本小節は Slice 3 PR-a〜d が文・反復・関数呼び出し・try を明示
> frame 化し slice fuel/yield を入れた後に残る最後のピース——**式評価（`eval_expr`）を Rust 再帰から
> 明示 continuation へ移し、式の途中でも slice yield/resume できるようにする**——の slice 定義で
> ある。§9.3「continuation へ保存するもの」と §4.2 の slice yield が正本であり、以下は本スライスで
> 実装する範囲・観測挙動・意図的に延期する逸脱の記録である。進捗の唯一の正本は
> [`slices.toml`](slices.toml) と [ロードマップ](roadmap.md)。
>
> **sub-slice への分割（issue #248）**: 本スライスは 1 晩・1 PR に収まらないため、下記
> 「tree-expr-continuation の sub-slice 分割」で **e1〜e4 の 4 つの実装スライス**
> （`tree-expr-continuation-e1` 〜 `-e4`）へ割った。本小節の本文（yield 要件・境界規則・保存する状態・
> heap 課金・観測挙動・逸脱・受入基準 TEC-AT-01〜07）は 4 つに共通の設計であり、各 sub-slice の範囲・
> 担当する受入基準の部分・完了条件はそれぞれの小節に書く。他の小節・スライスが
> 「`tree-expr-continuation` が done」と書くときは **e1〜e4 がすべて done** を意味する。
>
> **後続スライスとの関係**: 本スライスは F-2（§4.1 課金表の主要 charge point への移行）の前段依存
> である。F-2 で charge point が statement / expression / operation 単位になると式評価中に slice
> fuel を使い切りうるが、現状 tree は文/反復境界でしか yield できない（PR-d「yield は文/反復境界
> だけ（式評価は当面 Rust 再帰のままで、途中では resume 不能）」）。本スライスはこの制約を外す。
> **本スライスは課金値を変えない**（課金点・課金値の移行は F-2）。現状の fuel 課金のまま「式の途中で
> yield できる」ようにするだけである。

PR-c の実装注記が明言するとおり、現状は「式評価が Rust 再帰である以上、呼び出しごとの Rust フレーム
除去には明示式評価スタックが必要で、それは範囲外」として式を Rust 再帰（`eval_expr`）のまま残した。
また PR-d では関数本体（`drive_call_body`）と callback（`call_fn_value`）を `can_yield = false` で
完了まで回しており、**yield できるのは poll 経路のトップレベル driver だけ**である。本スライスは
(1) 式評価に明示式評価スタックを導入して式の途中でも yield でき、(2) 関数本体・callback 本体の
文/反復境界も yield できるようにする。

- **yield 要件（manifesto 原則 1・4、§4.2「yield 可能点に挟まれた区間の slice 超過」）**: slice yield の
  目的は「ホストへ制御が戻るまでの最悪時間を有界に保つ」ことである。これを満たすため、**呼び出しと
  反復は必ず yield 可能点にする**。具体的には次を満たす。
  - **関数本体・callback 本体の文/反復境界を必ず yield 可能にする**。現状 `drive_call_body` /
    `call_fn_value` は `can_yield = false` なので、本スライスで yield 可能化する（下記「can_yield の
    伝播」）。再帰やループが何段あっても、各段の文/反復境界で yield できる。
  - **callback を呼ぶ builtin（`map` / `filter` / `each` の 3 つ）も、callback 本体の途中で
    中断・再開できる**ようにする（これらは要素ごとにユーザー関数を呼ぶ。`sort` は callback を取らない
    bulk work なので対象外＝下記「逸脱」と §4.2）。
  - **yield できなくてよいのは「呼び出しも反復も含まない区間」だけ**。その区間は §4.2 の例外（slice を
    超過して実行し、区間を抜けた最初の yield 可能点で yield。超過量は区間の AST 分 + callback なし
    bulk builtin 1 回分で有界）に従う。この区間に限り Rust 再帰を残すハイブリッド（下記 1b）を許す。

- **方針＝ハイブリッド（1b）＋明示側に置く境界規則**: `eval_expr` の全式種を一括で明示スタック化する
  （Rust 再帰を式から完全排除する）案（1a）は blast radius が過大なため採らない。代わりに **yield 要件を
  満たすのに必要な部分を明示側に置き、残りは Rust 再帰を許す**。境界規則は上の yield 要件から次のように
  固定する（実装者が線引きを独自判断しない）。
  - **呼び出し（call 式）と反復を含む部分式は、必ず明示 frame 側に置く**（operand stack 上で段階評価し、
    各境界で yield 可能）。これにより「呼び出し・反復を必ず yield 可能点にする」要件を式レベルでも守る。
  - **呼び出しも反復も含まない部分式（純粋な算術・比較・index・リテラル等）は Rust 再帰を残してよい**。
    その区間は §4.2 の超過例外で有界。
  - **維持する防御**: 深度上限 `MAX_USER_CALL_DEPTH = 128`（`src/limits.rs`）と `main.rs` の 8 MiB
    実行スレッドは**変えない**。呼び出しごとの Rust フレームは残り、停止性・stack overflow 防御として
    引き続き機能する。
  - **過大なら分割してよい**: Slice 3 が PR-a〜d に割れたのと同様、sub-PR へ割ってよい。特に
    **`map` / `filter` / `each` の callback 段階実行化は sub-PR に分けてよいが、本スライスの完了条件に
    含める**（yield 要件の一部であり、別スライスへ外さない）。分割する場合は `slices.toml` を更新し
    本小節を割る。→ 4 つの sub-slice へ分割した（下記「tree-expr-continuation の sub-slice 分割」）。

- **continuation へ保存する式の評価状態（§9.3 の具体化）**: §9.3 は「AST cursor・value stack・
  保留中 operand」を heap 上の明示状態として保存することを要求する。本スライスが式について保存する
  のは次である（PR-b/c が導入した `Frame` / `FrameKind` と同じ continuation heap に載せる）。
  - **operand stack**: 評価済みだがまだ親式に消費されていない中間値（例: 二項演算 `a + b` で `a` を
    評価し終え `b` を評価する間の `a` の値）。
  - **評価中の式 cursor**: 親式のどの operand まで評価したか（二項/単項の左右、index の `obj[idx]` の
    どちら、call の callee と各引数のどこまで）。
  - **callee 引数の部分評価結果**: call 式 `f(e0, e1, …)` で、評価済みの引数値と次に評価する引数の
    index。関数へ入る前（引数評価の途中）で yield できるようにする。
  - **callback builtin の反復状態**: `map` / `filter` / `each`（callback を取る 3 builtin）で、
    処理済み要素・次の要素 index・部分結果。段階実行化（下記）でこれを frame に載せる。
  - **保留中の二項/単項/index 演算**: operand を揃えた後に適用する演算の種別（左右の値が揃うまで
    frame に保持し、揃ったら適用）。

- **式 frame の heap 課金（確定。e2a 判断 Q1 = A で改訂）**: 式評価用の frame は**課金しない**
  （`heap_charge` は 0。Call frame・`while` / `for` の制御 frame と同じ）。式 frame は同期経路の Rust 再帰（未課金）が
  持つ評価状態を heap へ移しただけで、新しい値は作らない。operand stack に積む中間値は **既に別所で課金済みの
  `Value`（§5.1 の Value slot ほか）を参照保持するだけ**とし、operand を二重課金しない（§5.2「共有は 1 回課金」に従う）。
  当初は式 frame を 96 byte 固定で課金すると確定していたが、e1 判断 Q1 = A（terminal まで poll する入口は観測値を
  変えない）と両立しないため改めた（理由は e2a 小節の判断の記録）。
  - **同期経路でも式 frame を積むか**: **積まない**。同期経路（`can_yield = false`）は従来どおり
    `eval_expr` の Rust 再帰で評価し、式 frame を作らない。式 frame を作る（明示段階評価に入る）のは
    **poll 経路（`can_yield = true`）で、かつ呼び出し・反復を含む部分式**に限る。これにより同期経路の
    `live_heap` / `peak_heap` は現状と 1 byte も変わらず、TEC-AT-03（観測不変）と衝突しない。VM との
    heap 差も広げない。
  - **poll 経路の heap 観測**: 式 frame は課金しないので、poll 経路で式 frame を積んでも `live_heap` /
    `peak_heap` は同期経路と一致する。

- **yield 可能点（どの境界で slice 残量を確認するか）**: §4.2「次の論理 charge が slice 残量を
  超える場合は charge せず `Yielded(SliceFuelExhausted)` を返す」を次の境界に適用する。
  - **関数本体・callback 本体の文/反復境界**（新規。PR-d のトップレベル driver と同じ判定を、
    `can_yield = true` を伝えた `drive_call_body` / callback 本体でも行う）。
  - call 式の各引数評価の境界（引数 i を評価後・引数 i+1 を評価前、全引数評価後・本体へ入る前）。
  - 呼び出し・反復を含む部分式の operand 境界（二項/単項/index で、その operand が呼び出し・反復を
    含む場合）。
  - callback builtin の各要素処理の境界（`map`/`filter`/`each` の 1 要素ごと。`sort` は callback を
    取らないため対象外＝下記「`sort` は対象外」）。
  - **呼び出しも反復も含まない区間は yield 可能点を置かない**（§4.2 の超過例外で有界）。
  - **現状課金では一部境界が 0 fuel になりうる**（課金値の付与は F-2）。本スライスは「境界で slice
    残量を確認し超過なら yield する機構」を置き、F-2 がそこへ課金値を載せる。課金 0 の間でも機構が
    resume 可能であることは、下記の強制 yield フックを使った受入基準で固定する。

- **can_yield の伝播（関数本体・callback を yield 可能にする）**: 現状 `drive_call_body` /
  `call_fn_value` は `run_driver(base, false)` で回す。本スライスはトップレベル driver から再入した
  活性にも `can_yield = true` を伝える。Call frame（`FrameKind::Call`）に「この活性が yield 可能か」を
  持たせ、resume 時にトップレベル driver が永続 frame stack を根から回し直す形にする（Rust 再帰で
  再入した活性の途中状態を Call frame 経由で復元する）。
  - **新しい can_yield が効くのは slice fuel の yield（と下記の強制 yield フック）だけ**とする
    （issue #248 の分割設計で確定。設計 PR で kamonabe の判断を仰いだ点）。次の 2 つは本スライスでは
    従来どおり **トップレベル driver の文/反復境界だけ**で判定し、関数本体・callback 本体の中では
    判定しない。
    - cooperative host-call の `may_yield`（`can_yield_ctx`）。関数本体内で Pending を返す adapter は
      従来どおり `may_yield = false` の規約違反（catch 不能 `InternalControl`）になる
      （`tests/scheduler_api.rs` の `may_yield_false_requires_ready_else_internal_terminal` を無改変で
      緑に保つ。関数本体内の host-call Pending yield は resume 時の「同じ文の再評価」規約〔§4.7〕を
      関数本体の文へ広げる別設計が要るため、本スライスの範囲外＝下記「逸脱」）。
    - audit drain queue 上限の yield（[決定性・実行時監査仕様](determinism-and-audit.md) §10.2・B-2 の
      「トップレベル境界で判定する soft limit」。B2-AT-09 を無改変で緑に保つ）。
    - 実装上は「slice fuel を確認してよいか」と「トップレベル（関数本体・callback 本体の外）か」を
      別の可否として持つ。前者は本スライスで関数本体・callback 本体へ伝え、後者は伝えない。

- **callback builtin の段階実行化（`map` / `filter` / `each`）**: callback を取る 3 builtin は
  要素ループを明示 frame の反復に載せ、1 要素ごと（callback 呼び出しの前後）に yield 可能点を置く。
  callback 本体は呼び出しなので、本体の文/反復境界でも yield できる（上記 can_yield 伝播）。
  per-element 課金・エラー伝播・結果の順序は現状維持。この段階実行化は sub-PR に割ってよいが本スライスの
  完了条件に含む（上記）。
  - **`sort` は対象外**: `sort` は callback（ユーザー関数）を取らない bulk work で、`sort_by` の
    comparator は値比較と per-element 課金（`compare_budgeted`）だけを行う。これを中断可能ソートへ
    書き換えると比較回数・比較順・同期経路の fuel（比較ごとの per-element 課金）が変わり TEC-AT-03
    （fuel 値不変）を破るため、**書き換えない**。`sort` を含む callback なし bulk builtin は §4.2 の
    超過例外（1 回分を collection / string 上限で有界な超過として扱う）に従い、chunk 境界 yield は
    後続スライス `fuel-bulk-chunk-yield` へ延期する。

- **変更箇所**（Slice 3 PR-b/c と同じ粒度で列挙）:
  - `src/eval.rs`: `eval_expr` のうち呼び出し・反復を含む部分を、yield 可能点を持つ段階評価
    （operand stack と式 cursor を `Frame` に載せる）へ分解する。`FrameKind` に式評価用 variant
    （仮称 `Expr { … }`：評価中の式・operand stack・cursor・保留演算）を追加。`drive_call_body` /
    callback 本体を `can_yield = true` で回せるようにし（Call frame に yield 可否を持たせ、resume を
    トップレベル driver から駆動）、`run_driver` のループで新境界の slice 確認を行う。呼び出しも反復も
    含まない部分式は Rust 再帰を残す。
  - `src/builtin.rs` / `src/builtin_core.rs`: `map` / `filter` / `each` の callback 呼び出しを
    段階実行へ書き換える（要素ループを明示反復に載せ要素境界で yield 可能に）。per-element 課金・
    エラー伝播・結果順序は現状維持。`sort` は書き換えない（上記）。
  - `src/env.rs`: 式 frame の一時値スコープ管理が要る場合は PR-b の `scope_depth()` /
    `truncate_scopes(len)` 規律に合わせる（新 API は増やさない想定）。
  - continuation heap 課金: 式 frame は課金しない（`heap_charge` 0、上記）。poll 経路でだけ積む。
  - docs: 本小節、§4.2（超過例外・追記済み）、§14 冒頭・第1節の「Slice 3 完了」記述（PR-e 追加に更新
    済み）、roadmap。VM は対象外（下記逸脱）。

- **観測挙動（原則不変・やむを得ない差は明記）**: 既定 slice（同期経路）では観測挙動を不変に保つ
  （fuel 値・成否・エラー行・trace・stdout・exit code・heap が現状と一致。同期経路は式 frame を積まない）。
  原則として明示化は evaluation 順・課金順・エラー発生点を変えない。ただし Slice 3 PR-b が「ループ外
  break/continue のエラー行」を tree/VM parity のため意図的に変えた前例があるとおり、避けられない差が
  出る場合は F-1/PR-b と同じく**意図的な差として本小節と実装 PR 本文に明記し、tree/VM parity を壊さ
  ない方向でのみ許容する**。既存テスト群（597 tests green を含む）は無改変で緑を回帰条件とする。
  期待値が説明できない形で変わる場合は実装を止めて報告する。

- **逸脱（本スライス時点で残るもの、後続スライスへ延期）**:
  - **式の charge point と課金値**（statement/expression/operation への移行）は **F-2**。本スライスは
    yield 機構だけを置き、課金は現状のまま。
  - **VM の式レベル continuation**は Slice 6（VM が experimental の間）。本スライスは tree evaluator
    だけを対象とする。VM の continuation/charge parity は Slice 6 で扱う。
  - **Rust 再帰の完全排除・深度上限や 8 MiB スレッドの見直し**（1a）は本スライスの範囲外。呼び出しも
    反復も含まない部分式は Rust 再帰を残し、既存の防御（128 / 8 MiB）を維持する。
  - **callback なし bulk builtin（`sort` / `join` / 文字列繰り返し / 大 collection コピー等）の
    chunk 境界 slice yield** は本スライスの範囲外。§4.2 の超過例外で 1 回分を有界な超過として扱い、
    chunk（256 element / 16 KiB）単位での中断・再開は後続スライス `fuel-bulk-chunk-yield`
    （[`slices.toml`](slices.toml) に `todo` 登録）へ延期する。本スライス時点では bulk の chunk 前
    確認は deadline / cancel のみ（slice yield はしない）。
  - **cancel / deadline / pause の新境界 checkpoint**: Slice 4 の cancel/deadline checkpoint は現状
    文/反復境界にある。本スライスで増えた callback 本体の文/反復境界には同じ checkpoint が自然に乗る
    （同じ driver ループ境界のため）。式の operand 境界にまで cancel/deadline checkpoint を広げるかは
    本スライスでは行わず、必要になれば Slice 4 側の課題として扱う（yield 要件は呼び出し・反復境界で
    満たされるため、最悪時間の有界性には影響しない）。
  - **関数本体・callback 本体の中での cooperative host-call Pending yield と audit drain queue 上限
    yield** は本スライスの範囲外（上記「can_yield の伝播」）。どちらも従来どおりトップレベル境界だけ。

- **受入基準（tree-expr-continuation）**:
  - **TEC-AT-01（yield 可能点を跨ぐ実行が同期経路 `run` と一致）**: 下記の強制 yield フックを有効に
    して、全 yield 可能点（関数本体・callback 本体の文/反復境界・call 引数境界・呼び出し/反復を含む
    operand 境界）を跨ぐ script を実行したとき、複数 slice に分かれて yield/resume した結果が、
    **同期経路（`can_yield = false` の `Evaluator::run` 系。式 frame を積まない Rust 再帰経路）の結果と一致する**。一致を検査するのは
    **stdout・`committed.fuel`・terminal 種別、および非 `Yielded`/`Resumed` の audit event 列**
    （`Yielded`/`Resumed` は同期経路には現れないため列全体の一致は求めない。対・順序は TEC-AT-06 で
    別途検査する）。`map` / `filter` / `each` の段階実行版についても、同期経路 `run` と同じ結果・同じ
    副作用順序・同じ `committed.fuel` になることを含める（manifesto 原則 5：2 経路が同じ結果を出す）。
  - **TEC-AT-02（resume の忠実性）**: operand stack・式 cursor・callee 引数の部分評価結果・callback
    反復状態が yield を跨いで保存され、resume 後に続きから評価される。深い式・入れ子 call・引数途中・
    callback 途中での yield を強制 yield フックで起こし、resume 後の最終値と副作用列が **同期経路
    （`Evaluator::run` 系）と一致**することを固定する。
  - **TEC-AT-03（観測不変・既定 slice）**: 既定 slice（同期経路と、terminal まで poll する入口）で、既存の全テスト（`tests/`・
    unit test、PR-d の 597 tests green を含む）が無改変で緑。fuel 値・エラー行・trace・stdout・
    exit code・`live_heap`/`peak_heap` が現状と一致する（式 frame は課金しないため heap 不変）。
    terminal まで poll する入口（`Engine::run`〔CLI を含む〕・alpha `execute` / `execute_repl_submission`・
    `run_for_repl`）は driver 経路を通ってよいが、観測値は現状と一致させる（e1 判断 Q1 = A）。
    意図的に変えた差があれば本基準の例外として明記し、tree/VM parity を壊さないことを別途固定する。
  - **TEC-AT-04（深度・停止性の維持）**: `MAX_USER_CALL_DEPTH = 128` と stack overflow 防御（8 MiB
    スレッド）が従来どおり機能する。深い再帰・深い式が従来と同じ `call_depth_limit` / 有限停止で止まる。
  - **TEC-AT-05（transaction / 境界の不変）**: yield は transaction 境界ではない（§10 規則7）。
    関数本体・callback 途中・式途中の yield を跨いでも submission journal が保持され、terminal でだけ
    commit/rollback される（PR-d の transaction 不変条件を新境界 yield でも維持）。
  - **TEC-AT-06（超過量の上限）**: 関数本体のループや callback 本体のループを持つ script を最小 slice
    （`PollSlice::max_fuel = 16`）で実行したとき、1 回の poll で実際に実行される fuel が
    **slice + 規定の超過上限以内**に収まる。超過上限はテストで計算できる形で次と定める（§4.2）。
    - **現行課金（`fuel_accounting_revision = 1`、F-1）下では式に fuel がかからない**ため、呼び出しも
      反復も含まない区間の AST 分の超過は **0**。したがって本スライス時点のテストは実質「超過 ≒
      bulk builtin 1 回分」を見る（式起因の超過が乗るのは F-2 で式を課金してから＝そのとき上限に
      「1 区間の node 数」が加わる）。
    - **callback なし bulk builtin 1 回分**の超過は、その builtin を**同じ入力で単独実行したときの
      fuel**（テストで事前に測る実測値）を上限とする。`sort` は要素数ぶんの走査課金（n）に加えて
      比較ごとの `compare_budgeted` per-element 課金（比較回数 O(n log n)）が乗るため、1 回分の fuel は
      n を超えうる（「collection 上限以内」ではない）。`join` など表示系も per-node 課金で同様。入力
      サイズ自体は `max_collection_elements`・`max_single_string_bytes` 等の config 上限で有界なので、
      1 回分の fuel はそれらから決まる有限値になる。テストは「bulk builtin を単独実行した fuel」を測り、
      その bulk を含む区間を最小 slice で回したときの 1 poll 実行量が「slice + 測った単独 fuel + 区間の
      AST 分」以内であることを exact に確認する。
    - 再帰・ループが何段あっても 1 poll の実行量がこの上限を超えない（呼び出し・反復が必ず yield
      可能点だから）。audit の `Yielded`/`Resumed` が対になり順序が単調であることも併せて検査する。
  - **TEC-AT-07（callback 中断の resume 一致）**: `map` / `filter` / `each`（callback を取る 3
    builtin）の callback の途中で yield/resume しても、同期経路 `run` と結果・副作用順序・
    `committed.fuel` が一致する。要素途中・callback 本体途中の両方で強制 yield を起こして固定する。
    （`sort` は callback を取らないため本基準の対象外。§4.2 の超過例外で扱う。）

- **テスト専用の強制 yield フック**: 現状課金では新 yield 可能点の多くが 0 fuel になり、最小 slice
  fuel でも yield しない。そこで **`unstable-bytecode`（または `cfg(test)`）限定で「全 yield 可能点で
  必ず yield する」モード**を追加し、TEC-AT-01/02/06/07 はこのフックで全境界を通す。production 既定
  経路には影響しない（PR-d の `EngineBuilder::audit_slice_fuel` と同じ、テスト専用の内部 surface）。

- **テスト配置**: yield 可能点を跨ぐ一致・resume 忠実性・超過上限・callback 中断（TEC-AT-01/02/06/07）
  と transaction 不変（TEC-AT-05）は `tests/engine_api.rs`（PR-d の slice 分割テストと同じ場所。
  強制 yield フック使用）、観測不変（TEC-AT-03）は既存 `tests/` の無改変緑、深度・停止性（TEC-AT-04）は
  `tests/defensive*.rs`、式 frame の push/pop・operand stack・callback 反復状態の不変条件は
  `src/eval.rs` / `src/builtin*.rs` の unit test。

#### tree-expr-continuation の sub-slice 分割

> 状態: **未実装**（設計のみ。issue #248 で分割を決定）。各 sub-slice の進捗は [`slices.toml`](slices.toml)
> の `tree-expr-continuation-e1` 〜 `-e4` を正とする。共通の設計（yield 要件・境界規則・保存する状態・
> heap 課金・観測挙動・逸脱・受入基準 TEC-AT-01〜07 の本文）は上の「tree-expr-continuation 実装スライス」
> 小節にあり、ここでは割り方と各 sub-slice の範囲・完了条件だけを書く。

**割り方の考え方**: yield を Rust 再帰の内側から外へ出すには、yield する活性とトップレベル driver の間に
Rust 再帰（`eval_expr` / `eval_call` / builtin の要素ループ）が 1 段も挟まっていてはならない。そこで
「どの呼び出し位置を driver の frame 上で実行するか」を段階的に広げる。

- **e1** は、式の途中を保存しなくてよい唯一の位置＝**文の値そのものがユーザー関数呼び出し**である場合だけを
  driver 上で実行し、関数本体の文/反復境界を yield 可能にする（式 frame は作らない）。
- **e2** は式 frame（`FrameKind::Expr`）を入れ、**ユーザー関数呼び出しを含む任意の部分式**へ広げる。
- **e3** は **builtin / host function / cooperative host function の呼び出しで、引数が呼び出しを含む場合**の
  引数境界へ広げる。
- **e4** は **`map` / `filter` / `each` の要素ループ**を明示反復にし、callback 本体の文/反復境界と要素境界を
  yield 可能にする。

各 sub-slice の完了時点で、まだ driver 上へ移していない呼び出し位置は**従来どおりの Rust 再帰（その内側は
`can_yield = false` で完了まで実行）**のまま残す。これは sub-slice 間の過渡状態で、その位置の yield は
§4.2 の超過として後続 sub-slice が done になるまで残る（各 sub-slice の「範囲外」に列挙する）。
過渡状態でも観測挙動は壊れない。同期経路は全 sub-slice を通じて一切変えず、poll 経路は「yield できる位置が
増える」以外の観測（結果・副作用順序・`committed.fuel`・エラー行・trace・catch 先）を同期経路と一致させる。

**依存順**: e1 → e2 → e3 → e4 の直列とする（e2 は e2a → e2b の 2 つに割った。下の「e2 実装スライス」の注記）。e2・e3・e4 はいずれも e1 の「呼び出しを driver 上の Call frame で
実行し、終了時に値を受け渡し先へ届ける」機構の上に載る。e3 は e2 の式 frame（引数の operand stack）を使う。
e4 の要素ループ自体は e1 だけに依存するが、`map` が式の中や他の呼び出しの引数に現れる組み合わせ
（例: `len(map(xs, f))`、`map(xs, f) + ys`）は e2・e3 の上でしか yield 可能にならず、TEC-AT-01 の全境界を
跨ぐ組み合わせテストを置く場所を 1 つに決めるため、e4 を最後に置く。ループは実装 PR を同時に 1 本しか
開かないため、直列化による待ちは生じない。

**呼び出しを含む式（全 sub-slice 共通の定義）**: 部分式のどこかに `Expr::Call` を含む式をいう（静的に判定する）。
`Expr::Lambda` の本体は定義時に評価されないので数えない。式の中で反復を起こすのは呼び出し（`map` / `filter` /
`each` を含む）だけなので、「呼び出し・反復を含む部分式」はこの定義と一致する。callee が実行時にユーザー関数・
builtin・host のどれに解決されるかは静的には決まらない（user binding が builtin より優先する）ため、判定は
「`Expr::Call` を含むか」で保守的に行い、実行時に callee を解決してから各 sub-slice の経路へ振り分ける。

**全 sub-slice 共通の完了条件**:

- `cargo fmt --check` / `cargo clippy --all-targets --all-features -- -D warnings` / `cargo test --all-features`
  が緑。既存テストは無改変（TEC-AT-03 のその sub-slice 分）。
- 同期経路（`can_yield = false` の `Evaluator::run` / `run_phased` / `run_repl_submission`）のコードパスを変えない。
  式 frame を積まず、fuel・heap（`live_heap` / `peak_heap`）・エラー行・trace・stdout・exit code が現状と一致する。
  terminal まで poll する入口（`Engine::run`〔CLI を含む〕・alpha `execute` / `execute_repl_submission`・`run_for_repl`）は
  コードパスではなく観測値を変えない（e1 判断 Q1 = A。e1 小節「判断の記録」）。
- その sub-slice で driver 上へ移した呼び出し位置について、強制 yield フックで全境界を yield させた poll 経路の
  結果が同期経路と一致することを `tests/engine_api.rs` で固定する（TEC-AT-01 のその sub-slice 分）。
- documentation-guide の Definition of Done に従い、done にする実装 PR で本 spec の逸脱一覧を更新する
  （`execution-control.md` は逸脱一覧をまだ持たないため、最初に done を出す sub-slice（e1）の実装 PR で
  逸脱一覧を新設する＝documentation-guide「逸脱一覧の持ち方」の移行注記）。各 sub-slice の「範囲外」に
  書いた過渡的な未実装範囲は、その sub-slice が done になった時点の逸脱一覧に行として載せ、後続 sub-slice
  が解消したときに削除する。

##### tree-expr-continuation-e1 実装スライス（文レベルの関数呼び出しを driver 上で実行・関数本体の yield・強制 yield フック）

- **範囲**:
  - **文レベルのユーザー関数呼び出しを driver 上で実行する（poll 経路だけ）**。対象は、`can_yield = true` の
    driver が実行する文のうち、次の 4 つの値の位置にある式が **それ自体 `Expr::Call` で、callee と全引数が
    呼び出しを含まない**ものに限る。
    - 式文（`Stmt::ExprStmt`）、`let`（`Stmt::Let`）の右辺、再代入（`Stmt::Assign`）の右辺、`return` の値
  - その呼び出しの callee が実行時にユーザー関数（`Value::Fn`）へ解決されたときだけ、`eval_call` と
    **同じ順序**（builtin / cooperative / host の fallback 判定 → `count_step` → 深度検査 → callee 評価 →
    callable 検査 → arity 検査 → 引数評価 → `push_call_frame` → captured / self-binding / 引数の束縛 →
    call trace の push）で前処理を行い、`drive_call_body` の Rust 再帰に入る代わりに Call frame を
    `StmtStep::Enter` で driver へ渡す。builtin / cooperative / host に解決された場合や、callee・引数が
    呼び出しを含む場合は従来の `eval_expr` 経路（その内側は `can_yield = false`）のまま。
  - Call frame（`FrameKind::Call`）に **「この活性が driver 上で実行されている（yield 可能）か」** と
    **戻り値の受け渡し先**（捨てる / `let` で束縛する名前 / 再代入する名前 / 呼び出し元の `return`）を持たせる。
    Call frame が pop するとき（本体完了・`return`）に値を受け渡し先へ届け、`let` / 再代入は同期経路と同じ
    `env_set` / `env.update` とエラー写像を使う。`return` の受け渡し先は呼び出し元の活性で
    `FlowSignal::Return` として unwind する。
  - 終了経路を同期経路（`eval_call` → `drive_call_body` の再入）と一致させる。callee 内で未捕捉のエラーは
    呼び出し元側の最も近い `try` が捕捉し、`break` / `continue` が Call 境界に達したら同期経路と同じ行・同じ
    trace で「ループ外」エラーになる。エラー時の call trace も同期経路と同じ内容にする（Call frame を畳む
    前後のどちらで snapshot するかを含めて揃える）。
  - **関数本体の文/反復境界での slice yield**: driver 上で実行される関数本体（入れ子の文レベル呼び出しを
    含む）の文/反復境界で、トップレベルと同じ slice fuel 判定を行う。resume は `run_slice` がトップレベル
    driver から永続 frame stack を回し直すだけで、関数本体の途中から続く。
  - cooperative host-call の `may_yield` と audit drain queue 上限の判定は、トップレベル（Call frame の外）
    だけのまま（上の「can_yield の伝播」）。`can_yield_ctx` を「slice fuel を確認してよいか」と
    「トップレベルか」に分けて持つ。
  - **テスト専用の強制 yield フック**（上の小節の定義どおり、`unstable-bytecode` または `cfg(test)` 限定）を
    追加し、e1 時点の全 yield 可能点（トップレベルと driver 上の関数本体の文/反復境界）で必ず yield させる。
    e2〜e4 は同じフックを自分の新境界へ広げる。
  - 深度上限 `MAX_USER_CALL_DEPTH = 128` の検査は driver 上の呼び出しでも同期経路と同じ位置・同じエラーにする。
- **範囲外（後続 sub-slice）**: 式の途中にある呼び出し・callee や引数が呼び出しを含む呼び出し・`if` / `while`
  の条件・`for` の反復元・index 代入の index と値に現れる呼び出し（e2）。builtin / host / cooperative の
  引数に現れる呼び出し（e3）。`map` / `filter` / `each` の callback 本体と要素境界（e4）。これらの内側は
  e1 時点では従来どおり `can_yield = false` で完了まで実行し、§4.2 の超過として扱う。
- **heap**: Call frame の `heap_charge` は従来どおり 0。e1 は式 frame を作らないため、poll 経路の
  continuation heap も増えない。
- **受入基準（e1 が満たす部分）**:
  - **TEC-AT-01（e1 分）**: 強制 yield フックで全境界を yield させ、関数本体の文/反復境界を跨ぐ script
    （4 つの値の位置それぞれ・入れ子の文レベル呼び出し・関数本体のループ・再帰）が、同期経路
    `Engine::run` と stdout・`committed.fuel`・terminal 種別・非 `Yielded`/`Resumed` の audit event 列で
    一致する。終了経路（callee 内エラーを呼び出し元の `try` が捕捉する・callee 内エラーが未捕捉で terminal に
    なる・関数内の `break`/`continue` がループ外エラーになる）についても、エラー種別・行・trace が一致する。
  - **TEC-AT-03（e1 分）**: 既存テスト無改変で緑（`may_yield_false_requires_ready_else_internal_terminal` と
    B2-AT-09 を含む）。同期経路の観測値不変。
  - **TEC-AT-04（e1 分）**: poll 経路で `return f(n - 1)` 形の深い再帰が、同期経路と同じ
    `call_depth_limit`（同じ行）で止まる。既存 `tests/defensive*.rs` は無改変で緑。
  - **TEC-AT-05（e1 分）**: 関数本体の途中での yield を跨いでも submission journal が保持され、terminal で
    だけ commit / rollback される（REPL transaction の成功・失敗の両方）。
  - **TEC-AT-06（e1 分）**: 文レベルで呼んだ関数の本体にループを持つ script を `PollSlice::max_fuel = 16`
    で実行したとき、1 回の poll で実行される fuel が「slice + 区間内の callback なし bulk builtin 1 回分の
    単独実測 fuel」以内（式起因の超過は現行課金で 0）。`Yielded`/`Resumed` が対で順序が単調。
- **検証**: 全 sub-slice 共通の完了条件。テストは `tests/engine_api.rs`（TEC-AT-01/05/06）、
  `tests/defensive*.rs` への追加または既存の無改変緑（TEC-AT-04）、Call frame の受け渡し先と終了経路の
  unit test は `src/eval.rs`。
- **実装（e1 実装 PR の時点の記録）**: `src/eval.rs` の `exec_stmt` が、yield 可能な driver
  （`can_yield_ctx`）で 4 つの値の位置の式が上記の文レベル呼び出しのときだけ `exec_driver_call_stmt` を通す。
  前処理は `eval_call` から分離した `prepare_call` を同期経路と共有し（同じ順序）、ユーザー関数なら
  `FrameKind::Call { driver: Some(DriverCall { dest, .. }) }` を `StmtStep::Enter` で積む。`DriverCall` は
  受け渡し先（`CallDest`：捨てる / `let` / 再代入 / `return`）と関数値（同期経路のローカル `func_value` と
  同じ寿命で live heap を揃える）を持つ。本体完了・`return` は `finish_driver_call` が Call frame を畳んでから
  受け渡し先へ届け、`break` / `continue` は Call frame を畳んでから「ループ外」エラーを呼び出し元の文のエラー
  として捕捉処理する（`drive_flow` / `recover_error`）。callee 内のエラーは `handle_error` が driver 上の
  Call frame を越えて呼び出し元の `try` を探す。`may_yield` と audit drain queue 上限は `in_driver_call()`
  が偽のときだけ判定する。強制 yield フックは `Evaluator::force_yield_every_boundary`（テスト専用 surface は
  `EmbeddingContext::force_yield_at_every_boundary_for_test`、`unstable-bytecode` 限定・`#[doc(hidden)]`）で、
  slice で 1 文・1 反復以上進めた後の全境界で yield する。`abort_session` は yield 中の driver 上の呼び出しの
  呼び出し元スコープと call trace を rollback より前に戻す。同期経路（`Evaluator::run` / `run_phased` /
  `run_repl_submission`、`can_yield = false`）は従来の分岐だけを通り、再帰 1 段あたりの Rust stack 使用量も
  増やさない（新しい処理は `#[inline(never)]` の別関数に置く）。
  - 注記: 本小節と共通の完了条件は「同期経路」を `Engine::run` / `execute` / REPL と書くが、実装では
    埋め込み `Engine::run`（CLI を含む）と alpha `Engine::execute` / `execute_repl_submission` は
    `begin_execution` / `run_slice`（`can_yield = true`）を通る。したがって e1 の driver 上の呼び出しはこれらの
    入口でも有効になる（slice 上限が大きいので通常は yield しない）。観測値は既存テストの無改変緑に加え、
    TEC-AT-01 のテストで stdout・fuel・エラー行・trace を `can_yield = false` の `Evaluator::run` と、
    audit event 列と terminal（usage を含む）を強制 yield なしの実行と、`src/eval.rs` の unit test で
    `live_heap` / `peak_heap` を `Evaluator::run` と比べて一致を確かめた。
- **判断の記録（e1 実装 PR #254 のレビューで判断待ちにしたもの。kamonabe が 2026-10-24 に選択）**:
  - **「同期経路」の扱い（Q1 = A）**: 実装はこのまま受け入れる。tree-expr-continuation の各小節と
    sub-slice 共通の完了条件でいう「同期経路」は、`can_yield = false` の `Evaluator::run` 系
    （`Evaluator::run` / `run_phased` / `run_repl_submission`）と読み替える。`Engine::run`（CLI を含む）・
    alpha `execute` / `execute_repl_submission`・`run_for_repl` のように terminal まで poll する入口は、
    コードパスを変えないことではなく**観測値を変えないこと**を条件にする。
    理由: §9.2 で `Engine::run` は同じ handle を terminal まで poll する入口と定めており、入口ごとに
    実行経路を分けると production に同じ文を実行する経路が 2 つでき（`audit_slice_fuel` を使う
    `Engine::run` は結局 driver 経路を通るため、分けても文言どおりにはならない）、e2〜e4 でさらに広がる。
    観測値の一致は比較テストで固定しており、マニフェストの予測可能性を保てる。
    共通の完了条件と TEC-AT-01/03 の文言（「同期経路 `Engine::run`」など）は、e2 の前の PR で直す。
  - **slice fuel の既存逸脱と TEC-AT-06（Q2 = A）**: e1 はこのまま受け入れる。slice の使用量が
    `count_step` だけを数え、builtin の per-element fuel を数えない挙動（Slice 3 PR-d から）は冒頭の
    逸脱一覧の行で記録し、解消は後続に回す（`fuel-bulk-chunk-yield` の設計範囲に含めるか、
    `needs-design` issue を立てる）。TEC-AT-06（e1 分）は bulk builtin を 1 回だけ呼ぶ script で確かめる。
    理由: 直すと yield の位置（poll の粒度）が変わり既存の slice 系テストに響きうるため、e1 の範囲
    （課金と観測を変えない）とスライスの大きさの目安（仕組みは 1 つまで、[開発ループ手順書](loop-runbook.md)
    「1 回分の上限」）を越える。現状は逸脱一覧で正しく記録する（[ドキュメント運用ガイド](documentation-guide.md)
    「逸脱一覧の持ち方」）。

##### tree-expr-continuation-e2 実装スライス（式 frame：ユーザー関数呼び出しを含む部分式・call 引数境界）

> **e2a / e2b への分割（e2 の設計 PR）**: e2 は 1 PR に収まらない（e1 の実装 PR #254 で `src/` の差分がテストを除いて
> +478 / -76 行だった〔`src/eval.rs` 434・`src/ast.rs` 29・`src/embedding.rs` 15。`mod tests` は数えない〕。e2 はその機構の上に式 frame・7 つの式種・4 つの文の式スロットを足すため、
> [開発ループ手順書](loop-runbook.md)「スライスの大きさの目安」の 400 行を大きく超える。受入基準も 7 項目あり、5 を超える）。そこで下の
> **e2a（式 frame の導入と、e1 の 4 位置での call・二項・単項）** と **e2b（index・list / dict リテラル・
> f-string と、文の式スロット）** の 2 つの実装スライスへ割った。本小節は e2 全体の設計の記録であり、
> 実装範囲・受入基準・完了条件は e2a / e2b の小節を正とする。「e2 が done」は e2a と e2b がともに done を
> 意味する。式 frame の heap は、e2a の判断 Q1 = A で課金なし（0）に確定した（本小節の元の記述は 96 byte 固定だった）。

- **範囲**:
  - `FrameKind::Expr` を追加する。保存するのは上の小節「continuation へ保存する式の評価状態」のうち
    operand stack・式 cursor・callee 引数の部分評価結果・保留中の演算（callback 反復状態は e4）。
  - poll 経路で、呼び出しを含む式を式 frame で段階評価する。対象の式種は二項演算（`and` / `or` の短絡を含む）・
    単項演算・index・list / dict リテラル・f-string・call（callee と引数）。呼び出しを含まない operand は
    従来どおり `eval_expr` の Rust 再帰で 1 つの値として評価してよい（境界規則）。
  - 式 frame の operand として現れた call の callee がユーザー関数に解決されたら、e1 と同じ前処理順序で
    Call frame を driver 上に積み、戻り値の受け渡し先を「親の式 frame の operand stack」とする。builtin /
    host / cooperative に解決され、かつ引数が呼び出しを含む場合は、e2 時点ではその call 全体を従来の
    `eval_expr` 経路で評価する（e3 の範囲）。
  - 文の式スロットを式 frame の対象に広げる: e1 の 4 位置（値が呼び出しを含む任意の式になる）に加え、
    `if` / `while` の条件（`while` は反復ごとの再評価を含む）、`for` の反復元、index 代入の index と値。
    評価順序（index 代入は binding 解決 → index → value の規範順序）とエラー行は同期経路と一致させる。
  - yield 可能点: call の各引数評価の境界（引数 i の評価後・引数 i+1 の評価前、全引数評価後・本体へ入る前）と、
    呼び出しを含む operand の境界。強制 yield フックをこれらへ広げる。
  - heap: 式 frame は課金しない（`heap_charge` 0。operand は二重課金しない。e2a の判断 Q1 = A）。
  - 式 frame の途中で起きたエラーの捕捉（最も近い `try`）、`break` / `continue` / `return` による unwind で
    式 frame を正しく畳み、heap を release する。
- **範囲外（後続 sub-slice）**: builtin / host / cooperative の呼び出しで引数が呼び出しを含む場合（e3）。
  `map` / `filter` / `each` の callback 本体と要素境界（e4）。
- **受入基準（e2 が満たす部分）**:
  - **TEC-AT-01（e2 分）**: 強制 yield フックで、call 引数境界・呼び出しを含む operand 境界・文の式スロット
    （条件・反復元・index 代入）を跨ぐ script が同期経路と一致する（検査項目は TEC-AT-01 本文どおり）。
  - **TEC-AT-02（e2 分）**: 深い式・入れ子 call・引数評価の途中・短絡評価の途中で yield させ、resume 後の
    最終値と副作用列が同期経路と一致する。operand stack・式 cursor・部分評価済み引数が保存されることを
    unit test で固定する。
  - **TEC-AT-03（e2 分）**: 既存テスト無改変で緑。同期経路の `live_heap` / `peak_heap` が不変
    （同期経路は式 frame を積まず、poll 経路の式 frame も課金しない）。
  - **TEC-AT-04（e2 分）**: poll 経路で `f(n - 1) + 1` 形（式の途中の再帰）が同期経路と同じ
    `call_depth_limit` で止まり、深い呼び出しを含まない式は従来どおり有限停止する。
  - **TEC-AT-05（e2 分）**: 式の途中の yield を跨いでも submission journal が保持され、terminal でだけ
    commit / rollback される。
  - **TEC-AT-06（e2 分）**: 式の中で呼んだ関数の本体にループを持つ script を最小 slice で実行し、1 poll の
    実行量が e1 と同じ上限以内。
  - 式 frame の heap: 式 frame は課金されず、push・pop・unwind・エラー捕捉のどこでも `live_heap` が動かない。
    poll 経路の `live_heap` / `peak_heap` が同じ script の同期経路と一致する（unit test）。
- **検証**: 全 sub-slice 共通の完了条件。テストは `tests/engine_api.rs`（TEC-AT-01/02/05/06）、
  `tests/defensive*.rs`（TEC-AT-04）、式 frame の不変条件と heap は `src/eval.rs` の unit test。

###### tree-expr-continuation-e2a 実装スライス（式 frame の導入：e1 の 4 位置での call・二項・単項）

- **範囲**:
  - **式 frame（`FrameKind::Expr`）を追加する**。段階評価中の式ノード 1 つにつき式 frame を 1 個積む。保存するのは
    上の小節「continuation へ保存する式の評価状態」のうち、評価中のノード・式 cursor（次に評価する operand）・
    評価済みの operand（operand stack）・callee 引数の部分評価結果・保留中の演算（callback 反復状態は e4）。
    - Frame は AST を借用しない（PR-d の `'static` 規律）。式ノードは `LoopSite` と同じく **所有する Block と文の
      index**、文の中の式スロット、そこから評価中のノードまでの **子の位置の経路** で辿る。AST の clone・unsafe な
      参照は使わない。
  - **対象の位置**: poll 経路（`can_yield_ctx`）で、e1 の 4 位置（式文・`let` の右辺・再代入の右辺・`return` の値）の
    式が呼び出しを含むとき。ただし e1 の形（式がそれ自体 `Expr::Call` で、callee と全引数が呼び出しを含まない）は
    e1 の経路のままにし、式 frame を作らない。
  - **段階評価する式種（e2a）**: call・二項演算（`and` / `or` の短絡を含む）・単項演算。式 frame の operand のうち
    次のものは従来どおり `eval_expr`（Rust 再帰、その内側は `can_yield = false`）で 1 つの値として評価する。
    - 呼び出しを含まない operand（境界規則）。
    - e2a で段階評価しない式種（index・list / dict リテラル・f-string。e2b）のノード。呼び出しを含んでいても
      まるごと 1 つの operand として評価する。
    - callee が識別子で、その時点で user binding を持たない call（builtin / cooperative host / 登録 host function、
      または未定義名）。call 全体を従来の `eval_call` 経路で評価する（builtin / host / cooperative は `CallPrep::Done`、
      未定義名は `count_step` → callee の評価で未定義名エラー。引数の段階評価は e3）。
  - **call の段階評価**: 同期経路の `prepare_call` と同じ順序で進める。`count_step` → 深度検査 → callee 評価
    （呼び出しを含むなら段階評価）→ callable 検査 → arity 検査（AST の引数の個数で行い、引数評価より前）→ 引数を
    左から 1 つずつ評価（呼び出しを含むものは段階評価）→ `push_call_frame` → captured / self-binding / 引数の束縛 →
    call trace の push → e1 と同じく `FrameKind::Call { driver: Some(DriverCall { .. }) }` を積む。前処理の各段は
    同期経路と共有する関数に分け、同期経路の順序とエラーを変えない。戻り値の受け渡し先 `CallDest` に「親の式 frame の
    operand stack」を加える。
  - **二項・単項の段階評価**: operand を左から評価し、揃ったら同期経路と同じ関数（`eval_binop` + `track_result`、
    `eval_unary`）で適用する。`and` / `or` は左辺の真偽で右辺を評価しない（同期経路と同じ値を返す）。
  - **式 frame の完了**: 根の式 frame が値を出したら、e1 の `deliver_call_result` と同じ処理で文の受け渡し先
    （捨てる / `let` / 再代入 / `return`）へ届ける。エラー写像と行は同期経路と同じ。
  - **yield 可能点**: 式 frame が最上位にある driver ループの境界（operand i の評価後・operand i+1 の評価前、call の
    全引数評価後・本体へ入る前）。ここでは **slice fuel の判定と強制 yield フックだけ** を行い、次の 2 つは従来どおり
    文/反復境界だけで行う（式の operand 境界へは広げない。上の小節「逸脱」の cancel / deadline と同じ扱い）。
    - audit drain queue 上限の yield（B-2。`audit_queue_progress` の意味も変えない）。
    - cancel / deadline の checkpoint。
  - **強制 yield フック**: e1 のフックを上の境界へ広げる。resume 直後に何も進めず再 yield しないよう、前進の条件に
    「この slice で operand を 1 つ以上評価した」を加える。前進は audit drain queue の前進フラグとは別に持つ。
  - **終了経路**: 式 frame の途中のエラーは、`attach_trace` の後に `handle_error` が式 frame を畳んで（heap があれば
    release して）最も近い `try` へ渡す。`return` / `break` / `continue` による unwind、`abort_session` でも式 frame を
    畳む。エラー行・trace は同期経路と同じにする。
  - **cooperative host-call の Pending**: トップレベルの文の式 frame の中で cooperative host function が Pending を
    返した場合（`may_yield` は e1 と同じく driver 上の Call frame の外で真）、その文の式 frame をすべて畳み、文の
    cursor を戻して yield する。resume では文全体を最初から評価し直す（現行 §4.7「同じ文の再評価」と同じ観測。
    式の途中状態からは再開しない）。関数本体の中は e1 と同じく `may_yield = false`。
  - **heap**: 式 frame の `heap_charge` は Call frame・`while` / `for` の制御 frame と同じく **0** とする（下記の判断 Q1 = A）。
    operand は課金済みの `Value` を参照するだけで二重課金しない。
- **範囲外（後続）**: index・list / dict リテラル・f-string の段階評価と、`if` / `while` の条件・`for` の反復元・index
  代入の index と値（e2b）。builtin / host / cooperative の引数に現れる呼び出し（e3）。`map` / `filter` / `each`（e4）。
  これらの内側は e2a 時点では `can_yield = false` で完了まで実行し、§4.2 の超過として扱う。
- **想定の変更規模**: `src/eval.rs` がおおむね 400 行（式 frame の型と経路の辿り方 50、call の段階評価と
  `prepare_call` の段分け 110、二項・単項 50、4 位置からの入口と受け渡し先 80、終了経路・Pending・`abort_session`
  70、境界の判定と強制 yield フック 40）。`src/ast.rs` は経路で子を辿る補助が要れば 30 行以内。触る仕組みは tree
  evaluator の driver 1 つ。受入基準は下の 5 項目。実装中に 400 行を大きく超えそうなら、短絡（`and` / `or`）と単項の
  段階評価を e2b へ回してよい（そのときは実装 PR を止めて、本小節と e2b 小節を直す設計 PR を先に出す）。
- **受入基準（e2a が満たす部分）**:
  - **TEC-AT-01（e2a 分）**: 強制 yield フックで全境界を yield させ、4 位置それぞれで call の引数・callee・二項・単項・
    短絡に呼び出しを含む script（例: `let y = f(x) + g(x)`、`return h(f(x), 1)`、`f(x)(y)`、`not f(x)`、
    `f(x) and g(x)`、e2a の式種の中に index などの e2b の式種が入る組み合わせ）が、同期経路（`Evaluator::run`）と
    stdout・`committed.fuel`・terminal 種別・非 `Yielded`/`Resumed` の audit event 列で一致する。callee 内エラーの
    `try` 捕捉・未捕捉 terminal・callable / arity エラー・未定義名についても、エラー種別・行・trace が一致する。
  - **TEC-AT-02（e2a 分）**: 深い式・入れ子 call・引数評価の途中・短絡評価の途中で yield させ、resume 後の最終値と
    副作用列が同期経路と一致する。operand stack・式 cursor・部分評価済み引数が yield を跨いで保存されることを
    unit test で固定する。
  - **TEC-AT-03（e2a 分）**: 既存テスト無改変で緑（`may_yield_false_requires_ready_else_internal_terminal` と B2-AT-09、
    cooperative host-call の Pending を含む既存テストを含む）。同期経路と、terminal まで poll する入口の観測値が不変。
    poll 経路の `live_heap` / `peak_heap` が同じ script の `Evaluator::run` と一致する（unit test）。
  - **TEC-AT-04（e2a 分）**: poll 経路で `f(n - 1) + 1` 形（式の途中の再帰）が同期経路と同じ `call_depth_limit`
    （同じ行）で止まる。既存 `tests/defensive*.rs` は無改変で緑。
  - **TEC-AT-05（e2a 分）**: 式の途中の yield を跨いでも submission journal が保持され、terminal でだけ commit /
    rollback される（REPL transaction の成功・失敗の両方）。
- **検証**: 全 sub-slice 共通の完了条件。テストは `tests/engine_api.rs`（TEC-AT-01/02/05）、`tests/defensive*.rs` への
  追加または既存の無改変緑（TEC-AT-04）、式 frame の保存状態・終了経路・heap の unit test は `src/eval.rs`。
- **判断の記録（返信なしのため推奨案で確定）**:
  - **Q1. 式 frame の heap 課金: A（式 frame の `heap_charge` を 0 にする）で確定。** kamonabe の返信が 2 時間無かったため、
    [開発ループ手順書](loop-runbook.md) §7.5 により推奨案で確定した（[Slack スレッド](https://kamo-dev.slack.com/archives/C0CB1H2HHJB/p1792869955313449)）。
    上の小節「式 frame の heap 課金」は「同期経路は式 frame を積まないので `live_heap` / `peak_heap` は変わらない」を前提に
    96 byte 固定を課金すると決めていた。ところが e1 判断 Q1 = A により `Engine::run`（CLI を含む）と alpha `execute` は
    driver 経路を通り、それらは観測値を変えないことが条件になった。96 byte を課金すると、これらの入口の `peak_heap` と
    heap 上限で止まる位置が変わる。そこで式 frame を課金しないことにした（Call frame・`while` / `for` の制御 frame と同じ）。
    - **理由**: (i) e1 判断 Q1 = A（terminal まで poll する入口は観測値を変えない）。(ii) manifesto 原則 5「同じ言語
      version、スクリプト、入力…から、同じ結果…が得られる」: 課金すると同じ script が `Evaluator::run` と `Engine::run` で
      heap 上限に達して止まる位置が変わる。(iii) 原則 5「意味論、評価順、エラー、資源消費が実行backendごとに変わる
      ことを許容しない」と上の小節「VM との heap 差も広げない」: 課金すると tree だけが式 frame を課金し、VM（value stack は
      未課金）との heap 差が広がる。(iv) §5.2（共有は 1 回課金）。式 frame は同期経路では Rust 再帰（未課金）が持つ評価状態を
      heap へ移しただけで、新しい値は作らない。operand は課金済みの `Value` を参照するだけ。
    - **原則 3（すべての実行に予算を設ける）との比較**: 式 frame の個数は `MAX_AST_DEPTH`（256）× 呼び出し深度 128 で
      有界（最大で約 3.3 万個）。同期経路では同じ深さの評価状態を Rust stack が持ち、これも課金していない。式 frame は
      その状態を heap へ移しただけなので、課金しなくても「予算の外で増えるメモリ」は同期経路から増えない
      （Rust stack 側の上限は 8 MiB スレッドと深度上限が引き続き抑える）。
    - **§5.1 との関係**: §5.1 の表は continuation frame を種類で区別せず「96 + local slot 32 × count」としていたが、
      実装はすでにスコープを作る frame だけに「96 + local slot 32 × count」を課金し（`while` の反復・`if` の分岐・`try`
      本体は 96、`for` の反復・`catch` 本体は 128）、program 直下の Block・Call・`while` / `for` の制御 frame は 0 である。
      §5.1 の表に「課金するのはスコープを作る frame（96 + local slot 32 × count）。Call・ループ制御・式 frame は課金しない」と
      注記して目標仕様を実装に合わせた（逸脱一覧には足さない）。
    - **反映した箇所**: §5.1 の表の注記、上の小節（式 frame の heap 課金・poll 経路の heap 観測・continuation heap 課金・
      TEC-AT-03）、e2 小節の範囲と受入基準、e2a の heap、e4 の反復 frame の heap。
    - **採らなかった案 B**（確定どおり 96 byte を課金する）: 根拠は §5.1 の課金表を文字どおり適用することと manifesto 原則 3。
      ただし e1 判断 Q1 = A と食い違い、TEC-AT-03 と共通の完了条件に例外を足して既存の heap 系テストの期待値を変える
      必要があり、VM との heap 差も広がるため採らなかった。

- **実装（e2a 実装 PR の時点の記録）**: `src/eval.rs` に `FrameKind::Expr(Box<ExprFrame>)` を足した。`ExprFrame` は
  所有する Block・文の index・式スロットから評価中のノードまでの子の位置の経路（`ast::expr_child` の index 列）・文の行・
  operand stack・call の前処理の段（`started` / `checked`）・受け渡し先（`CallDest`）を持ち、AST を借用しない。
  `exec_driver_call_stmt` は 4 位置の式が e1 の形でなく `needs_expr_frame`（呼び出しを含む call〔callee が user binding を
  持たない識別子のものを除く〕・二項・単項）なら根の式 frame を `StmtStep::Enter` で積む。driver ループは最上位が式 frame の
  とき、slice fuel と強制 yield フックの判定だけをしてから `drive_expr_step` → `step_expr` で 1 段（operand を 1 つ評価する
  か、子の式 frame を積むか、演算を適用して値を届ける）進め、audit drain queue 上限と cancel / deadline の checkpoint は
  文/反復境界だけで行う。call の前処理は `prepare_call` を `begin_user_call`（`count_step` → 深度検査）・
  `check_user_callee`（callable → arity）・`bind_user_call`（`push_call_frame` → 束縛 → call trace）に分けて同期経路と
  共有し、本体は `CallDest::ExprResult` を受け渡し先にした driver 上の Call frame で実行する。子の式 frame の値は
  `CallDest::Operand` で親の operand stack へ積む。強制 yield フックの前進条件に `expr_progress`（この slice で式 frame を
  1 段以上進めた）を足した。cooperative host-call の Pending は、その文の式 frame をすべて畳んで文の cursor を戻して
  yield する。式 frame は Call frame と同じく `abort_session` の巻き戻しで畳まれる（特別な処理は要らない）。

###### tree-expr-continuation-e2b 実装スライス（index・list / dict・f-string と、文の式スロット）

> **設計の更新（e2b を `ready` にした設計 PR）**: 範囲・範囲外・受入基準 ID は e2 分割の設計 PR #262 のまま変えていない。
> e2a の実装 PR #268 で式 frame の形（`ExprFrame` が文の式スロットから子の位置の経路でノードを辿る・1 段ずつ進める・
> `CallDest::Operand` / `ExprResult`）が決まったので、それに合わせて「保存する状態」「式スロットの指し方と入口」
> 「受け渡し先」「受入基準の確かめ方」を書き足し、「想定の変更規模」を e2a の実績で見直した。

- **範囲**:
  - **段階評価する式種を広げる**: e2a の式 frame に index・list リテラル・dict リテラル・f-string を加える（e2a の 4 位置を
    含む、式 frame で評価するすべての位置に効く）。対象は呼び出しを含むノードだけで、呼び出しを含まない子は従来どおり
    `eval_expr` で 1 つの値にする（境界規則）。評価順・課金・エラーの位置は同期経路の `eval_expr` と同じにする。
    - index: object → index の順に評価し、同期経路と同じ `eval_index` で適用する。AUD-041 の参照読み
      （`識別子[副作用のない式]`）は呼び出しを含まないので式 frame を作らない（従来どおり）。
    - list: 要素を左から評価し、要素ごとに `check_collection` を行ってから `Value::new_list` で作る。
    - dict: key → key の型検査 → value → `check_collection`（新しい key のとき）の順を entry ごとに行い、
      `Value::new_dict` で作る。重複 key は同期経路と同じく後の値で上書きする。
    - f-string: 式の部分を評価するたびに `render_display` で描画して結果へ足し（fuel と per-item byte 上限の課金は
      その時点）、リテラル部分はそのまま足し、最後に `track_result` する。
  - **式 frame に保存する状態の追加**（上の小節「continuation へ保存する式の評価状態」の具体化）: e2a の operand stack・
    式 cursor に加え、次を式 frame に持たせる。どれも同期経路では `eval_expr` / `exec_stmt` のローカル変数が持っていたもので、
    新しい値は作らない（heap は e2a と同じく課金しない）。
    - dict: 作りかけの map（key の型検査と `check_collection` を済ませた entry）と、評価済みで value を待つ key。
    - f-string: 描画済みの部分を連結した作りかけの文字列。
    - index 代入: 先に解決した代入先 binding の cell（同期経路の `exec_stmt` がローカルに持つ `cell` と同じもの）と、
      評価済みの index の値。
  - **文の式スロットを式 frame の対象に広げる**: e2a の 4 位置に加え、`if` の条件、`while` の条件（反復ごとの再評価を
    含む。反復完了後の `count_step` は従来どおり条件の評価より前）、`for` の反復元、index 代入の index と値。
    - **式スロットの指し方**: 式 frame の根は「所有する Block・文の index・その文のどの式スロットか」で指す（e2a の
      `stmt_value_expr` が返す値の位置に、条件・反復元・index 代入の index / value を加える）。経路で子を辿る規則は e2a と同じ。
    - **入口**: 新しい式スロットは、式が `needs_expr_frame`（e2b の式種を加えたもの）に当たるとき根の式 frame で評価する。
      e1 の形（それ自体 `Expr::Call` で callee と全引数が呼び出しを含まない）の式も、新しい式スロットでは e1 の直接の経路
      （`exec_driver_call_stmt` から Call frame へ入る経路）を使わず、`needs_expr_frame` に従う。すなわち callee が user binding を
      持つときは根の式 frame で評価し、持たないとき（builtin / 登録 host function / cooperative host function / 未定義名）は
      従来どおり `eval_expr` で評価する（e1 の直接の経路は e1 の 4 位置だけに残す。式 frame の call も同じ前処理順序を通るので
      観測は変わらない）。
    - **受け渡し先**: 根の式 frame の値は、同期経路の `exec_stmt` / `advance_frame` がその値に対して行っていた処理へ届ける。
      `if`: 真偽で分岐を選び `enter_scoped_block` の frame を積む。`while`（最初の評価）: 偽なら完了、真なら `enter_while` の
      frame を積む。`while`（反復ごとの再評価）: `advance_frame` と同じく真なら `pending_step` を立てて次反復の本体を積み、
      偽なら While frame を畳む。`for`: 同期経路と同じ materialize（list / dict / 文字列ごとの `check_collection`、
      反復できない値のエラー）をして `enter_for` の frame を積む。同期経路と共有できる処理は関数に分けて共有し、
      同期経路の順序・エラーを変えない。
    - **index 代入**: binding の解決（未定義名のエラーは index / value の副作用より前）→ index → value の規範順序で評価し、
      `journal_cell` → `assign_index` は同期経路と同じ関数で行う。index と value の一方だけが呼び出しを含む場合も、
      もう一方は同じ順序の位置で `eval_expr` で評価する。
  - `while` の条件と `for` の反復元の評価のエラーは、反復境界（`advance_frame`）でのエラーと同じく最も近い `try` へ渡す。
    エラー行は同期経路と同じく文の行。
  - **cooperative host-call の Pending**: 文の式スロットの式 frame の中で Pending を返した場合は e2a と同じく式 frame を
    畳んで文の評価を最初からやり直す（index 代入は binding の解決からやり直す。cooperative host-call の Pending で文の cursor を戻し、resume でその文を
    最初から評価し直す現行の「同じ文の再評価」と同じ観測）。
    `while` の条件の再評価（反復境界）での Pending は現行の反復境界の扱い（`advance_frame` の Pending をそのまま yield し、
    resume で While frame から条件を再評価する。反復完了後の `count_step` は再評価の前に済んでいるので二重に課金しない）と
    同じ観測にする。
  - yield 可能点・強制 yield フック・heap・終了経路は e2a と同じ規則を新しい式種と式スロットへ当てる（式 frame の 1 段の
    間が yield 可能点。slice fuel の判定と強制 yield フックだけを行い、audit drain queue 上限と cancel / deadline の
    checkpoint は文/反復境界だけ）。
- **範囲外（後続）**: builtin / host / cooperative の引数に現れる呼び出し（e3）。`map` / `filter` / `each`（e4）。
- **想定の変更規模**: `src/eval.rs` がおおむね 360 行（式スロットの指し方と根の入口 40、index・list・dict・f-string の
  段階評価と保存する状態 130、`if` / `for` の受け渡し先と materialize の共有 70、`while` の最初の評価と反復ごとの再評価 70、
  index 代入 50）。`src/ast.rs` は `expr_child` を 4 つの式種へ広げる 25 行。合わせて約 385 行で、[開発ループ手順書](loop-runbook.md)
  「スライスの大きさの目安」の 800 行に収まる（e2a は見積もり 約 430 行に対し実績 458 行。同じ比率で上振れしても 420 行前後）。
  触る仕組みは tree evaluator の driver 1 つ。受入基準は下の 4 項目。
- **TEC-AT-04 / 05 を持たない理由**: 深度検査と journal の扱いは、e2a が段階評価に入れた call の前処理（`prepare_call` と
  共有する段）と driver 上の Call frame の中にあり、e2b は呼び出しの経路を新しく足さない（足すのは式種と、式 frame へ
  入る文の位置だけ）。式 frame の途中の yield が transaction 境界でないことも e2a の TEC-AT-05 で固定済みで、e2b の
  式 frame は同じ frame 種別である。したがって e2a の TEC-AT-04 / 05 がそのまま e2b の位置にも効く。
- **受入基準（e2b が満たす部分）**:
  - **TEC-AT-01（e2b 分）**: 強制 yield フックで、index・list / dict リテラル・f-string の中の呼び出しと、`if` / `while` の
    条件・`for` の反復元・index 代入の index と値に呼び出しを含む script が、同期経路と一致する（検査項目は
    TEC-AT-01 本文どおり）。dict key の型エラー・collection 上限・index エラーの行と trace も一致する。
    - 確かめ方: `tests/engine_api.rs` に、式種・式スロットごとの script（例: `let y = xs[f(i)]`、`let a = [f(1), g(2)]`、
      `let d = {k(): f(x)}`、`let s = f"{f(x)}-{g(x)}"`、`if f(x) > 0`、`while step() < 3`、`for v in f(x)`、`xs[f(i)] = g(i)`。
      呼び出しを builtin の引数に置く形は e3 なので使わない）と
      エラー経路（dict key が文字列でない・`max_collection_elements` 超過・範囲外 index）の script を置き、強制 yield フックありの
      poll 経路と `can_yield = false` の `Evaluator::run` で stdout・`committed.fuel`・terminal 種別・エラー種別・行・trace・
      非 `Yielded`/`Resumed` の audit event 列を比べる。
  - **TEC-AT-02（e2b 分）**: list / dict の要素の途中・f-string の部分の途中・`while` の条件の途中で yield させ、resume 後の
    最終値と副作用列が同期経路と一致する。
    - 確かめ方: `tests/engine_api.rs` で、要素・部分・条件の各評価が副作用（`print`）を持つ script を強制 yield フックで
      1 境界ずつ yield させ、resume 後の値と出力順が同期経路と一致することを見る。`src/eval.rs` の unit test で、dict の
      作りかけの map・f-string の作りかけの文字列・index 代入の解決済み cell と index が yield を跨いで保存されることを固定する。
  - **TEC-AT-03（e2b 分）**: 既存テスト無改変で緑。同期経路と、terminal まで poll する入口の観測値が不変。
    - 確かめ方: 既存の `tests/`・unit test を無改変で通す（`cargo test --all-features`）。加えて `src/eval.rs` の unit test で、
      e2b の式種・式スロットを含む script の poll 経路の `live_heap` / `peak_heap` が `Evaluator::run` と一致することを見る。
  - **TEC-AT-06（e2a・e2b 分）**: e2a / e2b の式種と式スロットの中で呼んだ関数の本体にループを持つ script（例:
    `let y = f(x) + 1`、`return h(f(x), 1)`、`[f(x)]`、`while f(x) > 0`、`for v in f(x)`）を
    `PollSlice::max_fuel = 16` で実行し、1 回の poll の実行量が e1 と同じ上限以内。`Yielded`/`Resumed` が対で順序が単調。
    - 確かめ方: `tests/engine_api.rs` で上の各 script を最小 slice で poll し、poll ごとの fuel 増分が「slice + 区間内の
      callback なし bulk builtin 1 回分の単独実測 fuel」以内であることと、audit の `Yielded`/`Resumed` の対と順序を見る
      （e1 の TEC-AT-06 のテストと同じ測り方）。
- **検証**: 全 sub-slice 共通の完了条件。テストは `tests/engine_api.rs`（TEC-AT-01/02/06）、式種ごとの保存状態と heap の
  unit test は `src/eval.rs`。

##### tree-expr-continuation-e3 実装スライス（builtin・host function の呼び出し引数境界）

> **設計の更新（e3 を `ready` にした設計 PR）**: 範囲と範囲外は分割の設計 PR #250 のまま変えていない。
> e2a / e2b の実装 PR #268・#280 で式 frame の形が決まった（`ExprFrame` が文の式スロットから子の位置の経路でノードを辿る、
> 1 段ずつ進める、`CallDest::Operand` / `ExprResult`）。それに合わせて次を書き足した: 対象の呼び出しの決め方、callee の解決、
> builtin ごとの引数の扱い、保存する状態、cooperative host-call の Pending と resume、受入基準の確かめ方、「想定の変更規模」。
> 受入基準に TEC-AT-06（e3 分）を加えた（下記「TEC-AT-06 を加えた理由」）。

- **範囲**:
  - **対象の呼び出し**: poll 経路（`can_yield_ctx`）で式 frame を使う位置（e2a の 4 位置・e2b の式スロットと、それらの部分式）に
    現れる call のうち、次をすべて満たすもの。e2a の `needs_expr_frame` はこれらの call を「callee が user binding を持たない
    識別子」として式 frame の対象から外していた。e3 はこれらを対象に加える。
    - callee が識別子で、その時点で user binding を持たない。
    - その名前が、同期経路の `prepare_call` と同じ優先順（builtin → cooperative host function → 登録 host function）で、
      **引数を評価する builtin**（`map` / `filter` / `each` を除く。下記「builtin ごとの引数の扱い」）・cooperative host function・
      登録 host function のどれかに解決される。
    - 引数のどれかが呼び出しを含む（「呼び出しを含む式」の定義どおり、静的に判定する）。
  - **引数を評価しない呼び出しは対象にしない**: `input` / `args` / `now`（引数 0 個）と `pop`（第 1 引数が識別子）は、引数が
    呼び出しを含むと、同期経路では引数を評価する前に arity / 代入先のエラーになる。callee が未定義名の call も、引数を評価する
    前に未定義名のエラーになる。これらは引数の境界を持たないので、式 frame を作らず従来どおり `eval_expr` で評価する
    （観測は変わらない）。`map` / `filter` / `each` も従来どおり `eval_expr` で call 全体を評価する（e4）。
  - **callee の解決は 1 回だけ**: call の式 frame の最初の段で、同期経路の `prepare_call` と同じ判定（`env.get_cell(name)` が
    無いこと、builtin 名・cooperative 登録名・host 登録名の順）で解決先を決め、式 frame に保存する。以降の段は保存した解決先に
    従い、判定し直さない（同期経路も call の開始時に 1 回だけ判定する）。callee の識別子（子 0）は値として評価しない。
  - **builtin ごとの引数の扱い**: 同期経路の `eval_builtin` / `builtin_io` / `builtin_collection` と同じ順序・同じ検査・同じ
    課金にする。評価済みの引数から結果を作る部分は、同期経路と共有する関数に分ける（同期経路の順序・エラーを変えない）。
    - **共通**: 最初の段で `validate_context_builtin_call`（arity と、`push` / `pop` の第 1 引数が識別子か）を行う。引数の評価より前。
      builtin は同期経路と同じく `count_step` を行わず、call trace も積まない。
    - **PureCore builtin**（`builtin_registry::is_pure_core_builtin`）: 引数を左から 1 つずつ評価する。揃ったら同期経路と同じく、
      filesystem host-call の request 課金（`charge_host_call_request`）→ dispatch（`to_str` / `join` / `sort` の budgeted 版、
      `dispatch_fs` と host-call triple の push、それ以外は `builtin_core::dispatch`）→ response 課金 → `track_result` を行う。
      `len(識別子)` の最適化（AUD-041）は引数が呼び出しを含まないので対象にならない（従来どおり）。
    - **`print`**: 引数を 1 つ評価するたびに `render_display` で描画し、描画済みの部分に足す（fuel と per-item byte 上限の課金は
      その時点。描画が失敗したら後の引数は評価しない。同期経路と同じ）。揃ったら `charge_output` → `resolve_print`。
    - **`env` / `exit`**: arity 検査（`env` は `check_arity_count`、`exit` は `validate_context_builtin_call`）の後に引数を評価し、
      `env` は型検査 → `resolve_env` → `track_result`、`exit` は型検査 → `resolve_exit` → `record_exit` を行う。
    - **`push`**: `validate_context_builtin_call` の後、第 2 引数の評価より前に代入先 binding の cell を解決する（未定義名のエラーは
      第 2 引数の副作用より前）。第 2 引数を評価したら、型検査 → `check_collection` → `journal_cell` → `budget_list_push` を行う。
  - **登録 host function**: 最初の段で `count_step` を行い、引数を左から評価する。揃ったら `resolve_host_call`（grant・arity 検査・
    host error の写像）→ `track_result` を行う（同期経路の `prepare_call` の host 分岐と共有する関数に分ける）。
  - **cooperative host function**: 最初の段で、resume 中の格納結果（`resumed_host_call`）があれば、`count_step` と引数の評価より前に
    それを取り出して式結果へ写す（同期経路の `eval_cooperative_call` と同じ。この call 自身の引数は評価し直さない）。無ければ
    `count_step` → 引数を左から評価 → `resolve_cooperative_call` → call_id の採番 → `start` を行う（評価済みの引数から `start` 以降を
    行う部分は同期経路と共有する関数に分ける）。`may_yield` は e1 と同じく `can_yield_ctx && !in_driver_call()`。
    - Ready はそのまま式結果へ写す（`finish_cooperative_result`）。
    - Pending は e2a と同じく、トップレベル（driver 上の Call frame の外）なら文の式 frame をすべて畳んで文の cursor を戻して yield する。
      resume では文全体を最初から評価し直す。文の他の部分の呼び出しは再び実行され、この call には上の格納結果が届く（現行の
      「同じ文の再評価」と同じ観測）。関数本体の中なら `may_yield = false` の規約違反（catch 不能 `InternalControl`）のまま。
  - **式 frame に保存する状態の追加**（上の小節「continuation へ保存する式の評価状態」の具体化）: e2a の operand stack（評価済みの
    引数）・式 cursor に加え、次を式 frame に持たせる。どれも同期経路では `prepare_call` / `eval_builtin` 系のローカル変数が持って
    いたもので、新しい値は作らない（heap は e2a と同じく課金しない）。
    - callee の解決先（builtin 名・cooperative host function・登録 host function のどれか）。
    - `print`: 描画済みの部分（同期経路のローカル `parts`）。
    - `push`: 解決済みの代入先 cell。
  - **yield 可能点**: これらの call の引数の境界（引数 i の評価後・引数 i+1 の評価前、全引数の評価後・dispatch の前）。e2a と同じく
    式 frame の 1 段の間であり、slice fuel の判定と強制 yield フックだけを行う。audit drain queue 上限と cancel / deadline の
    checkpoint は文/反復境界だけ。強制 yield フックは式 frame の段の間でそのまま効く（前進の条件も e2a の `expr_progress`）。
  - **builtin・host function の本体は 1 段で完了まで実行し、yield しない**（bulk work を含む。§4.2 の超過で、chunk 境界 yield は
    `fuel-bulk-chunk-yield`）。
  - **終了経路**: 引数の評価の途中や dispatch で起きたエラーは、e2a と同じく `handle_error` が式 frame を畳んで最も近い `try` へ渡す。
    エラー行・trace は同期経路と同じ。`exit` の `ProcessExit` と予算超過は従来どおり catch 不能 terminal として伝播する。
- **範囲外（後続 sub-slice）**: `map` / `filter` / `each`（e4）。その引数や callback の中の呼び出しは、e3 の時点では従来どおり
  `eval_expr` の中で `can_yield = false` のまま完了まで実行し、§4.2 の超過として扱う。
- **逸脱一覧の更新（e3 の実装 PR で行う）**: 「未実装範囲」の e3 の行を削除する。`map` / `filter` / `each` の引数に現れる呼び出しが
  まだ yield できないことを、e4 の行に書き足す。
- **想定の変更規模**: おおむね 650 行（[開発ループ手順書](loop-runbook.md)「スライスの大きさの目安」の 1000 行に収まる）。
  関数へ移して字下げが変わる行は、§14.5 の数え方で追加と削除の両方に数えた。
  - `src/eval.rs` 約 290 行: `needs_expr_frame` と解決先の判定 30、`ExprFrame` の追加の状態 15、`step_expr` の call の段の
    builtin / host / cooperative 分岐（最初の段の検査、引数の段階評価、`print` の描画、適用）150、cooperative の resume 格納結果と
    `start` 以降の共有 45、登録 host function の適用の共有 50。
  - `src/builtin.rs` 約 350 行: PureCore の適用（約 120 行）を共有する関数へ移す 250、`print` / `env` / `exit` / `push` の適用を
    共有する関数に分ける 100。
  - e2b は見積もり約 385 行に対し、実績は `#[cfg(test)]` を除いて 491 行だった（PR #280）。同じ比率で上振れしても約 830 行で
    1000 行に収まる。実装中に 1000 行を超えそうなら、cooperative host function を後続の sub-slice へ回してよい（そのときは実装 PR を止めて、
    本小節を割る設計 PR を先に出す）。
  - 触る仕組みは tree evaluator の call の評価 1 つ。`src/builtin.rs` は `impl Evaluator` の builtin dispatch で、builtin の挙動は
    変えず、引数の評価と適用の境目を分けるだけである。受入基準は下の 4 項目。
- **TEC-AT-04 / 05 を持たない理由**: 深度検査と journal の扱いは、e2a が段階評価に入れたユーザー関数の call の前処理と driver 上の
  Call frame の中にある。e3 は builtin・host function の call の引数を段階評価するだけで、ユーザー関数を呼ぶ経路を新しく足さない
  （引数の中のユーザー関数呼び出しは e2a の経路を通る）。builtin・host function は同期経路でも深度を数えない。`push` の
  `journal_cell` は同期経路と同じ関数で行い、式 frame の途中の yield が transaction 境界でないことは e2a の TEC-AT-05 で固定済み。
- **TEC-AT-06 を加えた理由**: e3 で引数の境界を yield 可能にする目的は、builtin・host function の引数の中で呼んだ関数の本体が
  ループを持っても 1 回の poll の実行量を有界にすること（§4.2、上の小節「yield 要件」）である。e2 で TEC-AT-06（e2a・e2b 分）を
  置いたのと同じく、e3 の位置でもこれを e3 の done の時点で固定する。
- **受入基準（e3 が満たす部分）**:
  - **TEC-AT-01（e3 分）**: 強制 yield フックで、builtin・登録 host function・cooperative host function の引数に呼び出しを含む
    script を跨いで yield/resume した結果が、同期経路と一致する（検査項目は TEC-AT-01 本文どおり。host-call triple を含む
    非 `Yielded`/`Resumed` の audit event 列を含む）。引数の検査・型・arity・未定義名・描画上限のエラーの種別・行・trace も一致する。
    - 確かめ方: `tests/engine_api.rs` に、builtin ごとの script（例: `print(f(1), g(2))`、`let n = len(f(x))`、`push(xs, f(x))`、
      `let s = to_str(f(x)) + join(g(), ",")`、`let v = env(k())`、`if len(f(x)) > 0`、`print(len(f(x)) + 1)`、filesystem builtin の
      引数に呼び出し〔未 grant でも deny の host-call triple が積まれる〕）とエラー経路（`push` の代入先が未定義名〔第 2 引数の
      副作用が出ない〕・`push` の代入先が list でない・PureCore builtin の arity 違反〔`len(f(), g())`〕・`env` の型違反）の script を
      置き、e1 以来の比べ方（強制 yield ありの poll 経路と `can_yield = false` の `Evaluator::run`、監査付きと sink 無しの
      `Engine::run`）で stdout・`committed.fuel`・terminal 種別・エラー種別・行・trace・非 `Yielded`/`Resumed` の audit event 列を
      比べる。登録 host function と cooperative host function（Ready を返す adapter）の引数に呼び出しを置く script は、同じ registry と
      grant を `Evaluator::set_host_registry` で渡した `Evaluator::run` と比べる（既存の `host_fn_id` / `coop_ctx` の helper を使う）。
  - **TEC-AT-02（e3 分）**: builtin・host function の引数の評価の途中で yield させ、評価済みの引数・`print` の描画済みの部分・`push` の
    解決済みの cell・callee の解決先が保存され、resume 後に同期経路と同じ値・副作用列になる。cooperative host function が Pending を
    返した場合は、resume で文を評価し直しても、この call の引数の呼び出しは 1 回だけ実行される。
    - 確かめ方: `tests/engine_api.rs` で、各引数の評価が副作用（`print`）を持つ script（例: `print(a(), b(), c())`、
      `push(xs, f(x))`、登録 host function の 3 引数）を強制 yield フックで 1 境界ずつ yield させ、resume 後の値と出力順が同期経路と
      一致することを見る。cooperative の Pending は `tests/scheduler_api.rs` に、`let x = fetch(one())` と `print(g(), fetch(one()))` の
      Pending → complete → resume を置き、`one()` の副作用が 1 回・`g()` の副作用が文の評価し直しの分だけ出ること（現行の観測。
      e2a の `cooperative_pending_inside_expression_frame_yields_and_resumes` と同じ規則）と、関数本体の中で同じ形が `InternalControl`
      になることを見る。`src/eval.rs` の unit test で、評価済みの引数・描画済みの部分・cell・解決先が yield を跨いで保存されることを固定する。
  - **TEC-AT-03（e3 分）**: 既存テスト無改変で緑（host function・cooperative・audit・filesystem 系のテストと
    `may_yield_false_requires_ready_else_internal_terminal`・B2-AT-09 を含む）。同期経路と、terminal まで poll する入口の観測値が不変。
    - 確かめ方: 既存の `tests/`・unit test を無改変で通す（`cargo test --all-features`）。加えて `src/eval.rs` の unit test で、e3 の
      call を含む script の poll 経路の `live_heap` / `peak_heap` が `Evaluator::run` と一致することを見る。
  - **TEC-AT-06（e3 分）**: builtin・登録 host function の引数の中で呼んだ関数の本体にループを持つ script（例: `print(f(x))`、
    `let n = len(f(x))`、`h(f(x))`）を `PollSlice::max_fuel = 16` で実行し、1 回の poll の実行量が e1 と同じ上限以内。
    `Yielded`/`Resumed` が対で順序が単調。
    - 確かめ方: `tests/engine_api.rs` で上の各 script を最小 slice で poll し、poll ごとの fuel 増分が「slice + 区間内の callback なし
      bulk builtin 1 回分の単独実測 fuel」以内であることと、audit の `Yielded`/`Resumed` の対と順序を見る（e1 の TEC-AT-06 と同じ測り方）。
- **検証**: 全 sub-slice 共通の完了条件。テストは `tests/engine_api.rs`（TEC-AT-01/02/06）、`tests/scheduler_api.rs`（cooperative の
  Pending と resume）、式 frame の保存状態と heap の unit test は `src/eval.rs`。

##### tree-expr-continuation-e4 実装スライス（`map` / `filter` / `each` の段階実行）

> **設計の更新（e4 を `ready` にした設計 PR）**: 下の「範囲」と、範囲外（`sort`・VM・callback 本体の中の host-call Pending）は
> 分割の設計 PR #250 のまま変えていない。e2a〜e3 の実装 PR #268・#280・#296 で式 frame の形が決まった（`ExprFrame` が文の
> 式スロットから子の位置の経路でノードを辿る、1 段ずつ進める、`CallDest::Operand` / `ExprResult`、callee の解決先
> `CallTarget` を最初の段で 1 回だけ決める）。それに合わせて、下の「具体化（e4 を ready にした設計 PR）」に、対象の呼び出しの
> 決め方、同期経路と同じ順序、保存する状態、yield 可能点、終了経路、受入基準の確かめ方、「想定の変更規模」を書き足した。
> e3 の設計 PR #287 が残した「`map` / `filter` / `each` 自身の引数の段階評価」もここで決めた。受入基準の ID の数は、
> 判断役が Q1=A を選んだ（PR #464）。内容と理由は下の「受入基準の ID の数」。

- **範囲**:
  - poll 経路で、`map` / `filter` / `each` の要素ループを明示 frame の反復に載せる（上の小節
    「callback builtin の段階実行化」）。frame には callback 反復状態（処理済み要素・次の要素 index・部分結果）を
    保存する。callback 本体は Call frame として driver 上で実行し（e1 の機構）、戻り値の受け渡し先を
    「この反復 frame」とする。
  - これらの呼び出しが文レベル（e1 の 4 位置）・式の operand（e2）・他の builtin / host の引数（e3）の
    どこに現れても、driver 上の段階実行にする。
  - per-element 課金・callback の arity / 非 callable エラー・エラー伝播・結果の順序は同期経路
    （`call_fn_value` の現行実装）と一致させる。`sort` は書き換えない。
  - yield 可能点: 各要素の処理の境界（callback 呼び出しの前後）と callback 本体の文/反復境界。強制 yield
    フックをここへ広げる。
  - heap: 反復 frame は式 frame と同じく課金しない（`heap_charge` 0。e2a の判断 Q1 = A）。部分結果の
    collection は同期経路と同じ課金規律で作る（同期経路と terminal 時点の `live_heap` が一致する）。
- **受入基準（e4 が満たす部分。e4 の done で TEC-AT-01〜07 がすべて満たされる）**:
  - **TEC-AT-07**: 本文どおり。要素の途中・callback 本体の途中の両方で強制 yield を起こし、`map` / `filter` /
    `each` の結果・副作用順序・`committed.fuel` が同期経路と一致する。
  - **TEC-AT-01（全体）**: 強制 yield フックで、e1〜e4 の全 yield 可能点を 1 つの script の中で跨ぐ組み合わせ
    （例: 式の operand や builtin の引数に置いた `map`、`map` の callback の中の入れ子呼び出しとループ）を
    含めて、同期経路と一致する。
  - **TEC-AT-02（e4 分）**: callback 反復状態が yield を跨いで保存されることを unit test と resume 一致で固定する。
  - **TEC-AT-05（e4 分）**: callback 途中の yield を跨いでも submission journal が保持される。
  - **TEC-AT-06（全体）**: callback 本体にループを持つ script を最小 slice で実行し、1 poll の実行量が上限
    以内（e1 と同じ上限式）。再帰・ループ・callback が何段入れ子でも上限を超えない。
  - **TEC-AT-03（e4 分）**: 既存テスト無改変で緑。
- **検証**: 全 sub-slice 共通の完了条件。テストは `tests/engine_api.rs`（TEC-AT-01/02/05/06/07）、callback
  反復状態の不変条件は `src/builtin*.rs` の unit test。

**具体化（e4 を ready にした設計 PR）**:

- **対象の呼び出し**: poll 経路（`can_yield_ctx`）で式 frame を使う位置（e2a の 4 位置・e2b の式スロット・それらの部分式・
  e3 の builtin / host function の引数）と、e1 の形の文（文の値の位置の式がそれ自体 call で、callee と全引数が呼び出しを
  含まないもの）に現れる call のうち、callee が識別子で、その時点で user binding を持たず、名前が `map` / `filter` / `each` の
  もの。e3 までは `resolve_call_target` がこの 3 つを `None` にし、`needs_expr_frame` も e1 の文の経路（`prepare_call` →
  `CallPrep::Done`）も call 全体を従来の `eval_expr` で評価していた。e4 はこの 3 つに新しい解決先（仮称 `CallTarget::Callback`）を
  与え、**引数が呼び出しを含むかに依らず**式 frame で段階評価する（call 自身が要素ごとに callback を呼ぶので、引数に呼び出しが
  無くても反復を含む）。e1 の形の文に現れた場合も、`prepare_call` へ渡さずに根の式 frame を積む。
  - `map` / `filter` / `each` に user binding があれば従来どおりユーザー関数の call（e2a の経路）で、e4 の対象ではない。
- **同期経路と同じ順序**（`builtin_collection` と `call_fn_value`、`src/builtin.rs`）。式 frame の段は次の順に進める。
  1. 最初の段: `validate_context_builtin_call`（3 つとも arity 2 の `check_arity_count`）。引数の評価より前。builtin なので
     `count_step` はせず、call trace も積まない（同期経路と同じ）。同じ段の中で第 1 引数の評価に進む（e3 と同じ。前処理と
     第 1 引数の間に yield 可能点を置かない）。
  2. 第 1 引数（List）→ 第 2 引数（callback）を左から評価する。呼び出しを含む引数は子の式 frame（`begin_expr_child`）、
     含まない引数は `eval_expr`。
  3. 第 1 引数の型検査（List でなければ `builtin_arg_type(line, <名前>, 1, "List", …)`）。callback の検査はここでは行わない
     （同期経路と同じく、空の List なら callback が呼べない値でもエラーにならない）。
  4. 要素 i ごとに: `count_step` → 深度検査（`MAX_USER_CALL_DEPTH`、`call_depth_limit`）→ callable 検査
     （`callback_not_callable`）→ arity 検査（`callback_arity`。callback は常に 1 引数）→ `push_call_frame` → captured /
     self-binding / 引数の束縛 → call trace の push → callback 本体を driver 上の Call frame（e1 の機構）で実行する。束縛までは
     e2a の `begin_user_call` / `bind_user_call` と同じ段だが、callable / arity のエラーは callback 専用の message なので、
     `call_fn_value` と共有する検査の関数に分ける（同期経路の順序とエラーを変えない）。
  5. callback の戻り値の受け渡し先は新しい `CallDest`（仮称 `CallDest::Callback`）で、最上位の式 frame（この call）へ値を届ける。
     本体が `break` / `continue` で抜けたら、同期経路と同じくその文の行で「ループ外」のエラーにする。届いた値で、
     `map` は `check_collection(len + 1)` → 部分結果へ push、`filter` は truthy なら `check_collection(len + 1)` → 要素を
     部分結果へ push、`each` は値を捨てる。
  6. 全要素の後: `map` は `check_elements_depth` → `Value::new_list`、`filter` は `Value::new_list`、`each` は `Null` で
     式 frame を完了する（`finish_expr_frame`）。結果の組み立ては `builtin_collection` と共有する関数に分ける。
- **式 frame に保存する状態の追加**（上の小節「callback builtin の反復状態」の具体化）。どれも同期経路では
  `builtin_collection` のローカル変数（`list`・`func`・ループの位置・`result`）が持っていたもので、新しい値は作らない。
  heap は e2a と同じく課金しない（`heap_charge` 0）。部分結果の `Vec<Value>` は同期経路と同じく `new_list` まで課金せず、
  反復元の List は `Rc` 共有の backing を保持するだけで複製しない（同期経路と同じ寿命・同じ `live_heap`）。
  - 反復元の List（評価済みの第 1 引数）と callback（評価済みの第 2 引数）。
  - 次に処理する要素の index。
  - 部分結果（`map` は callback の戻り値、`filter` は残す要素）。
  - `filter`: callback へ渡した要素（戻り値を受け取ってから部分結果へ push するため）。
- **yield 可能点**: e2a と同じく式 frame の段の間で、slice fuel の判定と強制 yield フックだけを行う。具体的には、引数の
  評価の境界（第 1 引数の評価後・第 2 引数の評価前、両方の評価後・型検査の前）、各要素の callback 呼び出しの前（要素 i の
  `count_step` の前）と戻り値を受け取った後（要素 i+1 の前・全要素の後の結果の組み立ての前）、callback 本体の文/反復境界
  （driver 上の Call frame。e1 と同じ）。強制 yield フックの前進の条件は e2a の `expr_progress` のまま。audit drain queue 上限と
  cancel / deadline の checkpoint は従来どおり文/反復境界だけ（callback 本体の文/反復境界を含む）。
- **cooperative host-call**: callback 本体の中は driver 上の Call frame の中なので `may_yield = false` のまま（Pending は
  catch 不能 `InternalControl`。範囲外のまま）。`map` / `filter` / `each` の引数の中の cooperative host function がトップレベルで
  Pending を返した場合は e3 と同じく文の式 frame をすべて畳んで文を評価し直す。同じ文の他の位置の `map` の callback が先に
  実行されていれば、評価し直しで再び実行される（同期経路の poll で文を `eval_expr` で評価し直す現行の観測と同じ）。
- **終了経路**: 引数の評価・型検査・callback の検査・callback 本体・部分結果の検査で起きたエラーは、e2a と同じく
  `handle_error` が Call frame と式 frame を畳んで最も近い `try` へ渡す（callback 本体の中の `try` も含む）。エラー行・trace は
  同期経路と同じ。予算超過は従来どおり catch 不能 terminal として伝播する。
- **TEC-AT-04 を持たない理由**: callback の深度検査は上の 4 の段で `call_fn_value` と同じ関数・同じ順序で行い、callback 本体は
  e1 が TEC-AT-04 を固定した driver 上の Call frame で実行する。深度の上限を超える入れ子の callback は、下の TEC-AT-01（全体）の
  エラー経路の script（callback の中から同じ `map` を呼んで `call_depth_limit` に達する）で同期経路との一致として確かめる。
- **受入基準の ID の数（判断役が選択（PR #464）、Q1=A）**: #250 の割り当て（TEC-AT-01〜03・05〜07 の 6 項目）は
  [開発ループ手順書](loop-runbook.md) §14.1 の「受入基準は 5 項目以内」を超える。e4 は 1 スライスのまま、TEC-AT-03（e4 分。
  既存テスト無改変で緑）を `acceptance` の ID から外し、全 sub-slice 共通の完了条件で満たす。
  - **e4 の done の条件として効き続けること**: TEC-AT-03 の ID を外しても、全 sub-slice 共通の完了条件（`cargo fmt --check`・
    `cargo clippy --all-targets --all-features -- -D warnings`・`cargo test --all-features` が緑で既存テストは無改変、同期経路の
    コードパスを変えず、同期経路と terminal まで poll する入口の fuel・heap・エラー行・trace・stdout・exit code が現状と一致）は
    e4 の done の条件のままである。e4 の実装 PR は、既存の `tests/`・unit test を 1 つも変えずに緑であることを確かめて PR 本文に
    書く。上の「受入基準（e4 が満たす部分）」の TEC-AT-03（e4 分）は、この共通の完了条件として満たす。観測値の一致は、加えて
    下の TEC-AT-01（全体）の `live_heap` / `peak_heap` の比較でも確かめる。
  - **理由**: TEC-AT-03 の本文は共通の完了条件の第 1・第 2 項（「TEC-AT-03 のその sub-slice 分」と明記）と同じ内容で、ID を
    外しても確かめる内容は減らず、CI と TEC-AT-01（全体）の比較で再現可能に裏付けられる（マニフェスト原則 9）。e4 に固有の
    検証（TEC-AT-01・02・05・06・07）はすべて残り、callback 途中の yield を跨ぐ transaction 不変（TEC-AT-05、原則 6）も e4 で
    確かめる。約 400 行・仕組み 1 つの変更を 1 スライスに保ち、機構と組み合わせテストが同じ PR で入る（原則 8、手順書 §14.1）。
  - **採らなかった案**: e4a / e4b への分割（B）は、e4b がテストだけのスライスになり、e4a の done の時点で e1〜e4 を跨ぐ組み合わせが
    未検証のまま機構だけが入るうえ、設計・実装の往復が 2 組かかる。TEC-AT-05 を外す案（C）は、TEC-AT-05 本文が明示する「callback
    途中」の yield を確かめるスライスが無いまま tree-expr-continuation が done になりうるため、マニフェスト（原則 6・9）に反しうる
    （e3 が TEC-AT-05 を外せたのは式 frame が e2a と同じ frame 種別だったからで、e4 は新しい反復の状態と受け渡し先を足す）。
- **受入基準の確かめ方（e4 が満たす部分）**:
  - **TEC-AT-07**: `tests/engine_api.rs` に `map` / `filter` / `each` それぞれの script（callback 本体が `print` と `while` を持つ、
    callback が lambda・名前付き関数・captured を使う closure のもの）を置き、強制 yield フックで要素の境界と callback 本体の
    文/反復境界の両方で yield させ、e1 以来の比べ方（強制 yield ありの poll 経路と `can_yield = false` の `Evaluator::run`、
    監査付きと sink 無しの `Engine::run`）で stdout・`committed.fuel`・terminal 種別・非 `Yielded`/`Resumed` の audit event 列を
    比べる。エラー経路（第 1 引数が List でない、callback が呼べない値〔空の List ではエラーにならないことを含む〕、callback の
    arity 違反、callback 本体の実行時エラーを callback の中と外の `try` で捕まえる、callback 本体の `break`、`map` の結果の要素数が
    `max_collection_elements` を超える）の種別・行・trace も一致させる。
  - **TEC-AT-01（全体）**: 同じ比べ方で、e1〜e4 の yield 可能点を 1 つの script の中で跨ぐ組み合わせを置く。例: `print(len(map(xs, f)))`、
    `let ys = map(xs, f) + filter(xs, g)`、`map(map(xs, f), g)`、`map(f(), g)`（引数に呼び出し）、callback の中の入れ子の
    ユーザー関数呼び出し・`while`・`each`、`if len(filter(xs, g)) > 0`、`for y in map(xs, f)`、index 代入の値の `map`、e1 の形の文
    （`each(xs, f)`・`let ys = map(xs, f)`・`return filter(xs, g)`）。上の「TEC-AT-04 を持たない理由」の深度上限の script も置く。
    `src/eval.rs` の unit test で、これらの poll 経路の `live_heap` / `peak_heap` が `Evaluator::run` と一致することを見る。
  - **TEC-AT-02（e4 分）**: `src/eval.rs` の unit test で、反復元の List・callback・次の要素の index・部分結果・`filter` の渡した
    要素が yield を跨いで保存されることを固定する。`tests/engine_api.rs` で、各要素の callback が副作用（`print`）を持つ script を
    強制 yield フックで 1 境界ずつ yield させ、resume 後の値と出力順が同期経路と一致することを見る（各 callback が 1 回だけ
    実行されることを含む）。
  - **TEC-AT-05（e4 分）**: `tests/engine_api.rs` の PR-d・e1 の transaction のテストと同じ形で、callback 本体が context の変数へ
    書き込み・`push` する script を callback の途中で yield させ、yield を跨いでも submission journal が保持され、成功の terminal で
    commit・失敗の terminal で rollback されることを見る。
  - **TEC-AT-06（全体）**: callback 本体にループを持つ `map` / `filter` / `each` と、それを関数本体・builtin の引数・別の callback の
    中に入れ子にした script を `PollSlice::max_fuel = 16` で poll し、poll ごとの fuel 増分が「slice + 区間内の callback なし bulk
    builtin 1 回分の単独実測 fuel」以内であることと、audit の `Yielded`/`Resumed` の対と順序を見る（e1 の TEC-AT-06 と同じ測り方）。
- **逸脱一覧の更新（e4 の実装 PR で行う）**: 「未実装範囲」の e4 の行（`map` / `filter` / `each` の要素境界と callback 本体の
  yield、引数の呼び出し）を削除する。「関数本体・callback 本体の中での cooperative host-call の Pending yield と audit drain queue
  上限の yield」の行は範囲外なので残す。
- **想定の変更規模**: おおむね 400 行（[開発ループ手順書](loop-runbook.md) §14.1 の 1000 行に収まる）。関数へ移して字下げが
  変わる行は追加と削除の両方に数えた。
  - `src/eval.rs` 約 280 行: `resolve_call_target`・`needs_expr_frame`・e1 の形の文の振り分け 25、`CallTarget` と `ExprFrame` の
    追加の状態 20、`step_target_call` の callback builtin の段（最初の段、引数、型検査、要素ごとの前処理と Call frame の push、
    結果の組み立て）140、`CallDest` の追加と戻り値の受け渡し（`break` / `continue` のエラー化を含む）60、強制 yield・前進の条件の
    配線 35。
  - `src/builtin.rs` 約 120 行: callback の callable / arity 検査を `call_fn_value` と共有する関数に分ける 40、`map` / `filter` /
    `each` の部分結果の push と結果の組み立てを `builtin_collection` と共有する関数に分ける 80。
  - e2b は見積もり約 385 行に対し実績 491 行（PR #280）、e3 は約 650 行に対し 691 行（PR #296）だった。e2b の比率で上振れしても
    約 510 行で 1000 行に収まる。
  - 触る仕組みは tree evaluator の call の評価 1 つ（e3 と同じく、`src/builtin.rs` は builtin の挙動を変えず、検査と結果の組み立ての
    境目を分けるだけ）。受入基準は 5 項目（PR #464 の Q1=A）。

#### fuel-bulk-chunk-yield 実装スライス（callback なし bulk builtin の chunk 境界 slice yield）

> 状態: **未実装**（設計のみ）。本小節は設計 PR を書いた時点の記録で、現在の状態は冒頭の逸脱一覧・未実装範囲を見る。
> 判断の候補（Q1〜Q4）は設計 PR #468 に出し、判断役が Q1=A, Q2=A, Q3=A, Q4=A を選択した（下の「決定記録」）。下の記述はこの選択どおりである。

tree-expr-continuation（e1〜e4）で呼び出しと反復は yield 可能点になったが、callback を取らない bulk builtin は
1 段で完了まで実行する（e3 小節「builtin・host function の本体は 1 段で完了まで実行し、yield しない」）。加えて slice の
使用量は `count_step` だけを数え、builtin が台帳へ直接課金する per-element fuel を数えない（冒頭の逸脱一覧の Slice 3 PR-d の行）。
本スライスは §4.1 の「collection/string builtin は長い処理を最大 256 elements または 16 KiB ごとの小 chunk へ分け、chunk 前に fuel と
cancel/deadline を確認する」と §4.2 の「bulk work は chunk へ分割する」を、tree evaluator の poll 経路で実効化する。

- **実装範囲**:
  1. **slice の使用量を台帳の commit 量で数える（Q1 = A）**: `run_slice` の開始時に台帳の commit 済み fuel（`BudgetLedger::committed_fuel`）を
     控え、`slice_exhausted` は「現在の commit 済み fuel − 控えた値」を slice 上限と比べる。`count_step` の `slice_fuel_used` 加算は
     この差分に置き換える（二重に数えない）。これで builtin の per-element 課金（`sort` の走査・比較、`join` の描画、`contains` の
     等価判定、index 代入・`pop` の深度の読み直し）も slice の使用量に入る。yield するのは従来どおり yield 可能点だけで、charge
     そのものは分割しない（§4.2「1 個の固定 charge を分割しない」）。
  2. **chunk 境界を yield 可能点にする builtin（Q2 = A・Q4 = A）**: 要素ループの中で台帳へ fuel を課金しうる次の 3 つ。chunk 境界は
     要素の種類によらず yield 可能点にするが、slice fuel で yield が起きるのは区間で fuel が積もるときだけである（Q4 = A）。現状の
     課金で fuel が積もるのは、revision 0.21 以降の `sort` の走査（1 / element）と、List / Dict の要素の描画（`render_into`）・等価判定
     （`values_equal`）の複合ノードごとの 1 である。スカラー要素（`Str` / `Int` / `Float` / `Bool` / `Null`）の描画・等価判定は fuel を
     課金しないので、スカラー要素の List への `join` / `contains` と revision 0.20 以下の `sort` の描画キーは、chunk 境界があっても
     slice fuel では区切れない（下の「範囲外」）。課金はこのスライスで変えない。
     - `join`: 要素ごとに区切りの追記と `render_display_append`。256 要素ごと、または chunk 内で buffer に追記した byte が 16 KiB
       （16,384 byte）に達したら chunk を区切る（要素の途中では区切らない）。
     - `contains`（第 1 引数が List のとき）: 要素ごとの `values_equal`。256 要素ごとに区切る。見つかった時点で終わる。
     - `sort`: 要素数ぶんの走査課金（revision 0.21 以降）と、描画キーの生成（revision 0.20 以下の `render_display`）を 256 要素
       ごとに区切る。比較の段（`sort_by`）は 1 段のまま（Q3 = A、下の「範囲外」）。
  3. **段階実行の形**: 上の 3 つを `src/builtin_core.rs` で「状態 + 1 chunk 進める関数」の形に分ける（例: `BulkState` と
     `bulk_step(state, budget) -> Result<BulkStep, TsumugiError>`、`BulkStep` は `Continue` / `Done(Value)`）。既存の
     `builtin_join_budgeted` / `builtin_contains_budgeted` / `builtin_sort_budgeted` は、この関数を完了まで回す薄い wrapper にして
     名前・引数・戻り値を変えない。VM と同期経路（`can_yield = false`）はこの wrapper を呼ぶので、課金の順序・量・エラー点は現状と同じ。
  4. **tree の poll 経路**: e3 の式 frame の call の段（`step_target_call`）で、対象の 3 builtin は dispatch の段で `BulkState` を作って
     式 frame に保存し、1 段ごとに `bulk_step` を 1 回呼ぶ。`Continue` のあとの段の間が yield 可能点で、slice fuel の判定と強制 yield
     フックだけを行う（e3 の引数境界と同じ。audit drain queue 上限と cancel / deadline の checkpoint は文/反復境界のまま）。
     cancel / deadline は従来どおり各 charge の前（`reserve_all`）で確かめるので、chunk 境界に新しい checkpoint は足さない。
- **yield を跨いで保存する状態**: 第 1 引数の List（`Rc` を共有。複製しない）、区切り文字列（`join`）、探す値（`contains`）、次の要素の
  index、追記途中の buffer（`join`）、走査課金・描画キーの途中結果（`sort`）、revision。部分結果は同期経路と同じく完了まで
  heap に課金しない（e4 の部分結果と同じ規律）。式 frame 自身の `heap_charge` は 0（e2a の Q1 = A の既定のまま）。
- **範囲外（逸脱として残すもの）**:
  - `sort` の比較の段（Q3 = A）: `sort_by` と比較ごとの `compare_budgeted` は 1 段で実行し、§4.2 の超過（1 回分を collection 上限で
    有界な超過）として扱う。比較の段を中断可能なソートへ書き換えると比較回数・比較順が変わり fuel 値が変わるため、このスライスでは
    書き換えない（e1〜e4 と同じく同期経路の観測を変えない）。逸脱一覧の Slice 3 PR-d の行は、この残りに絞って書き直す。
  - per-element の fuel を課金しない bulk builtin（`range` / `keys` / `values` / `reverse` / `slice` / `split` / 文字列の繰り返し・連結 /
    大きな collection のコピー等）: 課金しないので fuel の slice では区切りが生じない。これらへの per-element 課金は F-2 と
    `fuel-bulk-charge` の範囲で、chunk 境界 yield はその課金が入った後に別スライスで扱う。
  - 1 つの値の描画（`to_str`、`join` の 1 要素）と `replace` / `path_join`: chunk の単位が要素でなく描画の node / byte になり、
    `render_display` の再帰を段階実行にする別の仕組みが要る。
  - VM（slice yield を持たない。Slice 6）。VM は wrapper を呼ぶので fuel・結果は変わらない。
  - スカラー要素の `join` / `contains` と revision 0.20 以下の `sort` の描画キー（Q4 = A）: 要素の描画・等価判定が fuel を課金しない
    ので、slice fuel で yield が起きず、1 回分を §4.2 の超過（collection / string 上限で有界）として扱う（現状から悪化しない）。
    §4.1 の per-element（1 / element）・UTF-8 の copy（`ceil(bytes/64)`）の課金は F-2・`fuel-bulk-charge` の範囲で、その課金が入れば
    本スライスの chunk 境界が追加の仕組みなしで slice yield に効く。
- **観測挙動**: 同期経路（`Evaluator::run`・VM・terminal まで poll する `Engine::run`）の fuel 値・成否・エラー行・trace・stdout・
  exit code・heap は現状と一致させる。poll 経路で変わるのは yield の位置（poll の粒度）だけで、Q1 により builtin の fuel を含む
  slice は従来より早く yield する。既存のテストで poll の回数や yield の位置を固定しているものがこの変更で変わる場合は、実装 PR
  本文に一覧と理由（Q1 による意図的な差）を書く。それ以外の期待値の変更は止めて報告する。
- **受入基準**（`tests/engine_api.rs` と `src/eval.rs`・`src/builtin_core.rs` の unit test）:
  - **BCY-AT-01（slice の使用量）**: 2,000 要素の List を `sort` する文と、2,000 個の List を要素に持つ List を `join` する文を並べた script を `PollSlice::max_fuel = 16` で
    poll し、poll ごとの commit 済み fuel の増分が「max_fuel + chunk 1 つ分の fuel + `sort` の比較の段 1 回分」以内であることと、
    `sort` の文の直後の yield 可能点で `Yielded(SliceFuelExhausted)` になる（slice の使用量が builtin の fuel を数える）ことを見る。
    index 代入・`pop` の深度の読み直しを含む script でも同じ上限を見る。
  - **BCY-AT-02（chunk 境界での yield）**: スカラー 10,000 要素の List への `sort`（revision 0.21 以降の走査）と、複合要素（各要素が
    小さな List）10,000 個の List への `join`・`contains`（最後の要素と等しい List を探す）を `max_fuel = 16` で poll し、builtin の途中で
    `ceil(10000 / 256) − 1` 回以上 yield すること、poll ごとの fuel の増分の上限（BCY-AT-01 と同じ）、audit の `Yielded`/`Resumed` の
    対と順序を見る（Q4 = A）。byte の 16 KiB 境界（1 要素が 16 KiB 近い文字列の List への `join`）は fuel が積もらないので、強制 yield
    フックで chunk 境界として区切られること（要素の途中では区切らないこと）を BCY-AT-03・04 で見る。スカラー要素の `join` /
    `contains` では slice fuel による yield が builtin の途中で起きないこと（範囲外の記録どおり）も 1 件固定する。
  - **BCY-AT-03（同期経路・VM との一致）**: BCY-AT-01・02 の script と、エラー経路（`join` の途中で total fuel が尽きる、
    `max_single_string_bytes` を超える、第 1 引数・区切りの型違い、`contains` が途中で見つかる、revision 0.20 の `sort`）を、強制
    yield フックで全 chunk 境界で yield させた poll 経路・`Evaluator::run`・監査付きと sink 無しの `Engine::run`・VM で走らせ、
    stdout・`committed.fuel`・terminal 種別・エラー行・trace・非 `Yielded`/`Resumed` の audit event 列・`live_heap` / `peak_heap`
    （tree の経路どうし）を比べる。
  - **BCY-AT-04（resume の忠実性と transaction）**: `src/builtin_core.rs` の unit test で、`bulk_step` を 1 回ずつ回した結果が
    wrapper と同じ値・同じ fuel になること（chunk の大きさ 256 要素・16 KiB の境目を含む）を見る。`tests/engine_api.rs` で、
    context の変数へ書き込んだあと bulk builtin の途中で yield させ、yield を跨いで submission journal が保たれ、成功で commit・
    失敗（chunk の途中の予算超過・cancel）で rollback されることを見る。
  - **BCY-AT-05（既定 slice の観測不変）**: 既存の `tests/`・unit test が、上の「観測挙動」に書いた poll の粒度の差を除いて
    無改変で緑。`sort` / `join` / `contains` の fuel 値を固定している既存テスト（tree と VM）が変わらないことを含む。
- **逸脱一覧の更新（実装 PR で行う）**: 未実装範囲の fuel-bulk-chunk-yield の行を、上の「範囲外」の残り（per-element 課金の無い
  bulk builtin、スカラー要素の `join` / `contains` と revision 0.20 以下の `sort` の描画キー〔Q4 = A。備考は F-2・`fuel-bulk-charge`〕、
  1 つの値の描画）に書き直す。逸脱一覧の Slice 3 PR-d の行は、`sort` の比較の段だけが slice を超えうることに
  書き直す。
- **決定記録（判断役が選択（PR #468）、Q1=A, Q2=A, Q3=A, Q4=A）**:
  - **Q1 = A（slice の使用量を台帳の commit 済み fuel の差分で数える）**: 理由: §4.2 の「slice 内で実際に commit した fuel」と
    同じ定義になり、数え方が 1 系統で済む（[マニフェスト](manifesto.md)原則 8）。builtin の fuel を数えない限り chunk 境界を足しても
    yield が起きず、原則 4（ホストへ定期的に制御を返す）と優先順位の表「制御可能な最悪時負荷」を満たせない。変わるのは poll 経路の
    yield の位置だけで、同期経路・VM の fuel 値と結果は変わらない（原則 5）。逸脱一覧の Slice 3 PR-d の行（index 代入・`pop` の
    深度の読み直しを含む）も解け、e1 の Q2 = A の先送り（本スライスの設計範囲に含めるか needs-design issue）とも合う。
    採らなかった案: B（chunk ループの中だけで数える）は chunk の外の builtin fuel を数えず逸脱が残り、数え方が 2 系統になって
    検証しにくい（原則 8・9）。C（数え方を変えず別 issue に分ける）は chunk 境界の仕組みだけが入りホストへ制御が戻るまでの時間が
    変わらないため原則 4 に反しうるうえ、受入基準を書けない。
  - **Q2 = A（対象は `join` / `contains` / `sort` の走査・描画キーの 3 つ）**: 理由: fuel の slice で区切りが生じるのは今 per-element
    fuel を台帳へ課金している builtin だけで（§4.1・§4.2）、仕組み 1 つ・約 450 行で [開発ループ手順書](loop-runbook.md) §14.1 に
    収まる（原則 8）。残りは上の「範囲外」と未実装範囲の行に記録が残る（原則 9）。採らなかった案: B（`range` / `keys` 等も chunk 化）は
    今 per-element fuel を課金しないので、同期経路・VM の fuel 値が変わる課金（F-2・`fuel-bulk-charge` の範囲）を先に入れる必要があり、
    仕組みが 2 つになって規模も超えうる。C（`to_str` と `join` の 1 要素の描画も段階実行）は `render_display` の再帰を明示スタックに
    する別の仕組みが要る。どちらもマニフェストには反しないが、後続スライスで扱える。
  - **Q3 = A（`sort` の比較の段は 1 段のまま §4.2 の有界な超過として残す）**: 理由: 走査・描画キーは chunk 化するので現状より超過は
    減り、残る超過は `max_collection_elements` で有界である（§4.2 の超過例外、原則 1 の最悪値は有限のまま）。同期経路・VM の `sort` の
    fuel 値を変えないので e4 小節「`sort` は対象外」の決定と一貫し、BCY-AT-03・05 で検証できる（原則 5・9）。逸脱一覧の Slice 3 PR-d
    の行はこの残りに絞る。採らなかった案: B（中断可能な安定マージソートへ置き換え）は比較回数が std の実装に依らなくなる利点
    （原則 5）はあるが、既存の `sort` の fuel 値という言語の観測値が変わり、fuel 会計の revision と合わせて扱う別の設計が要る。
    本スライスの「同期経路の観測を変えない」前提と規模を超える。C（`sort` を対象から外す）は前段の要素数ぶんの課金でも yield できず、
    A より原則 4 から遠い。
  - **Q4 = A（課金は変えず、範囲と受入基準を実態に合わせて絞る）**: 設計レビューの指摘（PR #468）で、`values_equal` と
    `render_into` は List / Dict のノードにだけ fuel を課金し、スカラー要素は無課金であることが分かった（`src/builtin_core.rs` の明示の
    per-element 課金は revision 0.21 以降の `sort` の走査だけ）。理由: 同期経路・VM の fuel 値という言語の観測値を変えないので、
    Q2 = A・Q3 = A と本小節の「観測挙動」の前提、F-2 小節・fix-contains-budgeted-equality 小節が per-element / `ceil(bytes/64)` の課金を
    F-2・`fuel-bulk-charge` へ回した既存の決定と一貫する（原則 5、優先順位の表「一貫した意味論」）。触る仕組みは段階実行 1 つのままで
    （原則 8）、BCY-AT-02 の入力を実際に満たせる形に直すので受入基準が再現可能な検証になる（原則 9）。スカラー要素が slice で区切れない
    点は現状から悪化せず §4.2 の超過例外の範囲に残り、「範囲外」と未実装範囲の行に記録される（原則 1 の最悪値は有限のまま。原則 4 への
    到達は §4.1 の課金が入る `fuel-bulk-charge` の後で、chunk 境界の仕組みはそのとき追加の機構なしで効く）。採らなかった案: B
    （スカラー要素にも §4.1 の課金を入れる）は同期経路・VM の fuel 値と既存テストの期待値が変わり、fuel 会計の revision と既定
    total_fuel の再測定（F-2・`fuel-bulk-charge` の範囲）を伴い、仕組みが 2 つになる。C（chunk 数・byte 数でも yield する）は目標の章
    §4.2 の slice の定義と §9.1 の `YieldReason`・`PollSlice::max_fuel` の意味を変える設計が要り、fuel を使っていないのに
    `SliceFuelExhausted` で止まると yield の理由と資源消費の対応が説明できなくなる（原則 5・7）。D（0.21 の `sort` の走査だけに絞る）は
    複合要素の `join` / `contains` も区切れなくなり、Q2 = A を理由なく狭める。
- **想定の変更規模**: おおむね 450 行（[開発ループ手順書](loop-runbook.md) §14.1 の 1000 行に収まる）。
  - `src/builtin_core.rs` 約 230 行: `BulkState` / `BulkStep` と `bulk_step` 30、`join` の chunk 化 60、`contains` の chunk 化 40、
    `sort` の走査・描画キーの chunk 化と比較の段の分離 70、wrapper 化 30。
  - `src/eval.rs` 約 170 行: slice の使用量を commit 量の差分にする 30、式 frame の bulk の状態と `step_target_call` の bulk の段 100、
    強制 yield・前進の条件の配線 40。
  - `src/builtin.rs` 約 50 行: 3 builtin の dispatch を wrapper と段階実行で共有する形に分ける。
  - e2b は見積もりに対し約 1.3 倍の実績（PR #280）だった。同じ比率で上振れしても約 590 行で収まる。
  - 触る仕組みは callback なし bulk builtin の段階実行 1 つ（slice の使用量の数え方はその判定の入力で、`run_slice` と
    `slice_exhausted` だけを変える）。受入基準は 5 項目。

### Slice 4: cancellation・pause・transaction

- `CancellationToken`、pause/resume、checkpointを実装
- mutation journalでAUD-024のrollback規則を実装
- terminal後resume不可とraceのlinearizationを固定

### Slice 5: scheduler・host pending

- bounded active/queue、FIFO round-robin、backpressureを実装済み（`SchedulerShared` + `AdmissionController` が単一 Mutex 下で active/queue slot を atomic 会計し、`create_execution`/`start` が handle 生成前に slot を予約・両満杯は即時 `StartError::Backpressure { active, queued, limit }` で handle を作らず context も変えない。queue slot を得た handle は `Yielded(AdmissionQueued { resume_to })` で semantic work を一切行わず、active が空くと FIFO 先頭を active へ atomic 変換し waker で通知する。Engine 全体の run-turn FIFO queue が先頭 handle の poll だけを 1 slice 進め、非先頭の Ready handle は semantic work なしで `Yielded(SchedulerPreempted)`（reason のみ、`self.state` 不変）を返す。Engine は worker thread を spawn しない）
- nonblocking host call ticket、wake、deadline/cancel伝播を実装済み（host adapter が `HostCallPoll<T> { Ready(Result<T, AdapterError>), Pending(HostCallTicket<T>) }` を返し、`Pending` は execution を `Yielded(HostCallPending { call_id })` にして ticket へ 1 個の `ExecutionWaker` を登録する。登録は「waker 保存 → ready flag 再確認 → ready なら即 wake」の lost-wake-safe 順序で、`ExecutionHandle::set_waker(Some(w))`/`set_waker(None)` が作成 thread から waker を置換・解除する。adapter executor が結果を ticket へ一度だけ格納して wake し、作成 thread の次回 poll が `try_take` する（wake は continuation を別 thread で実行しない）。`CancellationToken::register_waker` が cancel 時に登録 waker を wake し、queue 待ち・pause・host 待ちのいずれでも cancel/deadline の checkpoint が発火する。cancel/deadline terminal は `budget::control_stop_to_error` 経由で catch 不能化し、`CooperativeAdapterYieldInSyncContext` 違反は `ErrorKind::InternalControl`（`is_uncatchable`）の catch 不能 terminal になる。ticket drop/cancel は遅着 result を破棄する）
- adapter executorにも独立したconcurrency/queue上限を設定済み（`CooperativeAdapter<Request, Response>` を Phase-4 でだけ登録でき、`CapabilityCallContext`（`may_yield`・deadline・cancellation・残 request/response bytes・call_id）を介して同期 adapter と同じ capability/budget/deadline/cancellation を使う。Engine 本体と別の有限 thread pool `AdapterExecutor`（`AdapterExecutorLimits { max_threads, max_queued, max_concurrency }`）が結果を駆動し、queue 満杯は caller を block せず `SubmitError::QueueFull`＝cooperative start は `Ready(Err(..))` へ落として backpressure へ変換する。scheduler/context/audit lock を保持したまま adapter を呼ばない）

VM charge parity（Slice 6）はこの slice の対象外で VM は cooperative にせず Ready にフォールバックする（`vm.rs` 不変）。cancel で host call を `Cancelled`/`Detached` に閉じる構造は用意する。audit event の実発行と `AuditBackpressure` yield は本 Slice 5（engine-poll 経路）では据え置いたが、Phase 6 B-1 で **facade（`embedding.rs`）の監査付き poll driver** 側に配線した（sink の `AuditSubmit::Pending` を観測して `Yielded(AuditBackpressure)` へ遷移・ack で resume、永続 Pending→`AuditFailure::BackpressureDeadline`）。scheduler engine の poll が `YieldReason::AuditBackpressure` を返すのは E10 統合後のままで、sink を持たない engine-poll 経路は本 slice どおり変えない。詳細は [決定性・実行時監査仕様](determinism-and-audit.md) §10/§10.2/§14。`ExecutionHandle` は `!Send + !Sync` のままで、`Send + Sync` にするのは `SchedulerShared`/`AdmissionController`/run-turn queue/`ExecutionWaker`/`HostCallTicket`/`CancellationToken` だけ。既定/legacy config の同期経路（CLI/REPL/alpha facade・`embedding::Engine::run`）は観測挙動不変で、scheduler/admission/host-pending surface は新 API で opt-in。

### Slice 6: VM charge parity

- VMへ`Charge` opcodeと同じcontinuation/outcome契約を実装
- treeとのcharge trace、terminal boundaryをpaired testで一致させる
- 一致するまでVMはexperimentalであり、production schedulerへadmitしない

既知差の解消状況（順次 paired test で固定していく）:

- **f-string のリテラル部分の課金差（✅ 解消済み）**: VM は f-string のリテラル部分を
  課金しない `LoadConstRaw`（定数表からの非課金 load）で積み、tree と同じく結合後の最終
  body だけを `FStrConcat` が課金する。これで tree の「リテラルを `push_str` で結合し
  個別課金しない」会計と一致し、cumulative `StringAllocations`/`StringBytes` と live heap が
  両 engine で等しくなる。paired test は `tests/integration.rs` の
  `fstring_literal_parts_not_charged_in_both_engines`（リテラルの余分課金がないこと）と
  `fstring_final_body_is_charged_in_both_engines`（最終 body は両 engine で課金すること）。

- **空 collection リテラルの課金差（✅ 解消済み）**: VM の `x=[]` / `x={}` を materialize 時に
  body 課金し、tree と揃えた（詳細は第5節 collection per-drop の既知差リストを参照）。paired
  test は `tests/scaling.rs` の `empty_collection_literal_live_heap_matches_across_engines`。

- **`pop` の full-clone 差（✅ 解消済み）**: VM の `pop` を `OpCode::PopUpdate`（→
  `list_pop_tracked`）で in-place delta release 化し、tree の `budget_list_pop` と揃えた。

- **`push` の full-clone 差（✅ 解消済み）**: 以前は VM の `push` だけが
  `CallBuiltin(builtin_push)` 経路で、builtin が backing を full-clone した untracked List を
  返し、dispatch 境界の `track_result` が list_body(N+1) を丸ごと課金していた。push 済みの旧
  backing もまだ live なので、push のたびに新旧が一瞬同時に live になり `peak_heap` が
  `live_heap` を上回ってスパイクしていた（tree は `list_push_tracked` の in-place delta 課金で
  スパイクしない）。`pop` の `PopUpdate` と対称に、VM の `push` を対象 binding storage を直接
  書き換える in-place 命令 `OpCode::ListPushBinding`（`SetIndex` と同じ binding storage 経路で
  `list_push_tracked` を呼ぶ）へ切り替えて解消した。backing の `Rc` を operand stack へ複製
  しないため、一意所有では COW 複製なしの delta（+32 byte）だけを課金し、tree と `peak_heap`
  が一致する（共有 backing は tree と同じく `detach_list` が COW 複製する）。`builtin_push` は
  builtin registry 契約・エラーメッセージ parity のため残置する。paired test は
  `tests/scaling.rs` の `push_peak_heap_has_no_full_clone_spike_across_engines`（push 後に
  `peak_heap == live_heap` となりスパイクが消えたことを両 engine で固定）・
  `push_to_shared_backing_has_no_spike_across_engines`（共有 backing への push もスパイク
  しないこと）・`push_live_heap_is_linear_not_quadratic_across_engines`（live heap が O(N) に
  収まる回帰ゲート）。

- **REPL 持続 closure が retain する code の課金差（設計確定 A-1・実装は後続）**: closure を
  定義した入力の次の REPL 入力で、両 engine とも前入力の artifact 課金を丸ごと release する
  （tree=`ast_token = None`、VM=`chunk_tokens.clear()`）。しかし生き残った closure が握る code
  （tree=`FnDef.body` の `Rc<[Stmt]>`、VM=`VmFn.chunk` の prototype `Rc<Chunk>`）はメモリ上に
  残るのに**どちらの engine でも再課金されず**、両 engine が対称に under-charge する。release
  で落ちる論理サイズが engine ごとに違う（tree=AST body / VM=prototype chunk）ため、入力を
  またいだ `live_heap_bytes` / `peak_heap_bytes` が backend 間でズレる。この差は push/pop と
  違い「VM だけが誤り」ではなく「両 engine が retain を取りこぼす」非対称であり、§5.3 の
  **A-1「reachable な code は課金し続ける」モデル**（closure 寿命トークンで課金）で両 engine
  を揃えて閉じる。これにより reachable code の**課金の有無と release 寿命が backend 間で一致**
  する（従来の「次入力で落ちる」under-charge が両 engine から消える）。ただし課金額は engine
  ごとの artifact 単位（tree=`ast_node` / VM=`bytecode_chunk`）のままで、§5.3 の「AST または
  bytecode」どおり `live_heap` / `peak_heap` の数値そのものは engine 固有であってよい（byte
  単位の数値一致まで求める A-2 は採らない）。これにより [決定性・監査仕様](determinism-and-audit.md)
  §3 の「terminal 時 `BudgetUsage` の backend 一致」要件（課金の有無・寿命が揃うこと）および
  manifesto 原則 5（resource 消費の backend 差＝「片方だけ落ちる」非対称を許容しない）を満たす。
  差を仕様として受容する案（A-3）は採らない。**実装済み（PR-6b, commit `5be0ea2`）**で
  tree / VM 双方へ closure 寿命トークンを配線し、`tests/closure_retain.rs` の paired test で
  固定した（PR-6c で differential matrix `tests/differential.rs` へ集約し `closure_retain.rs` は
  harness へ載せ替えた）。実装詳細の課金規則・二重課金回避境界・release 寿命は §5.3
  「AST または bytecode」で定義する。
  closure retain 課金は PR-6b で実装済みであり、**Slice 6 の残作業は §15.5 charge/budget
  parity matrix の自動化のみ**である（下記 §15.5 の PR-6c 線引きを参照）。

- **fuel 課金差（✅ 解消済み：下記「F-1 実装スライス」）**: Slice 6 で揃えたのは heap・string・
  I-O の会計で、fuel は揃っていない（2026-10-20 判明）。tree はループ反復・user function
  呼び出し・callback 呼び出しごとに 1、VM は REV-006（[次期意味論・実装決定](semantic-decisions.md)
  §17.7）以降、全命令ごとに 1 を課金しており、同じ script が tree では成功して VM では step
  上限に達する（既定 1,000,000 で、2 文ループの最大反復数は tree 1,000,000 / VM 66,665、
  再帰 fib が通る最大 n は tree 27 / VM 22）。§15.5 の PR-6c 線引きは「fuel parity は StepLimit
  terminal の observable 一致で担保する」としていたが、differential が両 engine とも上限に
  達する script だけを比べていたため、この差を検出できなかった。§4.1 の課金表は tree・VM の
  どちらにもまだ実装されていない（Slice 1 注記の「fuel 全 charge point の展開は Slice 2」は、
  Slice 2 の項目に含まれないまま Slice 2 完了とされた）。

#### F-1 実装スライス（fuel parity：VM を tree の現行課金点へ、2 メーター化）

> 状態: **実装済み**（2026-10-20）。実装上の注記は本小節末尾を参照。§4.1 の課金表そのものの実装は後続の F-2（未定義）で扱う。

fuel を「論理量」と「停止性の安全網」の 2 つのメーターに分ける（[次期意味論・実装決定](semantic-decisions.md)
§17.7 の 2026-10-20 改訂）。F-1 は、VM の fuel を tree の**現行の**課金点に合わせて tree/VM の
fuel parity を回復し、停止性を fuel から独立した instruction watchdog へ移す。§4.1 の課金表
（statement / expression / operation 単位の課金）への移行は、両 engine の fuel が一致した状態から
F-2 で行う（F-2 は既定 `total_fuel` の見直しと `language_revision` の扱いを含むため別 slice とする）。

- **fuel の課金点（tree は変更しない）**: VM は次の 3 点でだけ fuel を 1 課金し、全命令での課金を
  やめる。いずれも tree の課金点と同じ順序・同じ line で課金する。
  1. **(F1) ループの back-edge**: `OpCode::Loop`。line は loop 文の line（compiler が `Loop` に
     付ける line）。tree の「本体 1 反復の完了後・次反復の判定前」に対応する。
  2. **(F2) user function 呼び出し**: `OpCode::PrepareCall`。line は呼び出し位置。深度検査より前に
     課金する（tree の `count_step` → 深度検査の順と同じ）。
  3. **(F3) builtin の callback 呼び出し**: `Vm::call_fn_value`。line は builtin 呼び出しの line。
     深度検査より前に課金する。

  VM は host function に対応しないため、tree の host / cooperative host 呼び出しの課金点に当たる
  ものはない。sort・比較・表示の per-element 課金は共有コードのため変更しない。
- **`Loop` を back-edge 専用にする**: 現在の compiler は `for` の `continue` を `Loop` で
  increment 位置（前方）へ飛ばしている。このままだと `for` で `continue` した反復が VM だけ 2 回
  課金されるため、`for` の `continue` は前方 `Jump`（`break` と同じ patch 方式）へ変える。`while` の
  `continue` は loop 先頭への後方 `Loop` のままでよい（1 反復につき back-edge は 1 回だけ実行される）。
- **instruction watchdog**: [§17.7](semantic-decisions.md) の (W1)(W2) で tick する VM 内部カウンタ。
  - fuel・`BudgetUsage`・audit・slice yield のどれにも現れない。
  - 上限は `total_fuel × 2 + 16`（saturating）。tick のたびに現在の `total_fuel` から計算する
    （`set_max_steps` や REPL の再設定に追従する）。
  - REPL では fuel と同じく submission ごとに 0 へ戻す。callback の入れ子 `run_frames` を含め、
    1 execution（REPL では 1 submission）で 1 本のカウンタを共有する。
  - 上限に達したら、fuel の上限到達と同じ terminal（kind `limit`、`ステップ上限に達しました
    (上限: {total_fuel})`、catch 不可）へ写す。
- **観測される変化（VM のみ）**: fuel の消費量が tree と同じになり、VM で step 上限に達していた
  script の一部が成功するようになる（制限の緩和）。step 上限エラーの line と trace が tree と
  一致する（例: 呼び出しで上限に達したとき、VM も呼び出し位置の line で止まり、callee の trace は
  付かない）。tree・既定経路の観測挙動は変えない。`language_revision` は bump しない
  （language-spec は既に「tree と `--vm` は同じ観測挙動」と定めており、F-1 はその非適合の修正）。
- **変更箇所**:
  - `src/vm.rs`: メインループの全命令 `count_step` を削除し、(F1)〜(F3) で `count_step` する。
    watchdog（counter・上限計算・(W1) の ip 比較・(W2) を数える frame push の一本化）を追加し、
    REPL submission の境界で fuel と一緒に reset する。
  - `src/compiler.rs`: `for` の `continue` を前方 `Jump` に変える。
  - `src/verifier.rs`: 変更なし（`Loop` の target 範囲検査は従来どおり）。
  - tests: 下記。
  - docs: §17.7（改訂済み）、本小節、§15.5 の PR-6c 注記、[決定性・監査仕様](determinism-and-audit.md)
    §15.5 の同注記、roadmap。
- **受入基準（F-1）**:
  - **F1-AT-01**（fuel 一致・ループ）: `while`・`for`・入れ子ループ・`while`+`continue`・
    `for`+`continue`・`break` で、両 engine の `committed.fuel` が完全一致する（differential の
    in-process 層で exact 比較）。
  - **F1-AT-02**（fuel 一致・呼び出し）: 再帰・相互再帰・closure 呼び出し・`map`/`filter`/`sort`
    の callback で、`committed.fuel` が完全一致する。
  - **F1-AT-03**（上限の境界）: F1-AT-01/02 の各 script について、上限 N = 必要 fuel では両 engine
    とも成功し、N − 1 では両 engine とも step 上限で失敗する。stdout・stderr（line・trace を含む）・
    exit code が一致する。
  - **F1-AT-04**（既定上限での一致）: 既定 1,000,000 で、2 文ループ 1,000,000 反復が両 engine で
    成功し、1,000,001 反復が両 engine で失敗する。fib(27) が両 engine で成功する。
  - **F1-AT-05**（呼び出しの 1 課金）: 上限 1 で `once()` を 1 回呼ぶ script が両 engine で成功し、
    本体がちょうど 1 回実行される（REV-006 で弱めた `call_budget_is_checked_before_callee_in_both_engines`
    の「call = ちょうど 1 step」検査を復元する）。
  - **F1-AT-06**（watchdog による停止性）: `tests/defensive_vm.rs` の `Jump(0)` 自己ループ・後方 `Loop`
    迂回・`PrepareCall` なし raw `Call` 再帰が、従来どおり `limit` で有限停止する。
  - **F1-AT-07**（watchdog の非干渉）: F1-AT-01〜04 の全 script と既存の全 fixture で、watchdog の
    上限に達する前に必ず fuel の上限に達する（テスト用に watchdog の tick 数を観測する内部 API で、
    「tick 数 ≤ fuel 課金数 + root frame 数」を確認する）。
  - **F1-AT-08**（REPL）: VM REPL で submission ごとに fuel と watchdog が reset され、
    tree REPL と同じ入力列で同じ出力になる。
  - **F1-AT-09**（catch 不可）: fuel・watchdog のどちらの上限到達も try/catch で捕捉できない
    （両 engine）。
  - 既存テストのうち、VM の per-instruction 課金を前提にした期待値（例: `call_budget_is_checked_before_callee_in_both_engines`
    の弱めた検査、differential の「向き・符号」比較）は、F-1 の exact parity へ置き換える。
- **テスト配置**: 境界・CLI は `tests/integration.rs`、exact fuel 比較は `tests/differential.rs`、
  停止性は `tests/defensive_vm.rs`、watchdog の内部不変条件は `src/vm.rs` の unit test。
- **F-1 の範囲外**: §4.1 の課金表（F-2）、VM の deadline clock 注入、VM の audit、VM の
  cooperative 実行（いずれも既存の後続項目）。
- **実装上の注記（2026-10-20）**:
  - **消費 fuel の突合方法**: tree は成功 path で `committed.fuel` を 0 として snapshot する
    （入力ごとに reset）ため、F1-AT-01/02 は usage の直接比較ではなく「成功する最小の fuel 上限 N」
    を二分探索で求めて exact 突合する（`tests/differential.rs` の `assert_fuel_parity`）。同じ関数で
    N−1 の terminal 全 field（F1-AT-03）と watchdog の tick 数 ≤ N + 1（F1-AT-07）も検査する。
  - **`while` の `continue` の line**: `continue` が出す back-edge `Loop` には、`continue` 文ではなく
    ループ文の line を付ける（`LoopState.line`）。tree はループ文の line で課金するため、付けないと
    `continue` 直後に上限へ達したときの line が tree/VM で食い違う（F1-AT-03 で検出）。
  - **保留中の heap 超過**: 改訂前の全命令 `count_step` は、rollback journal の heap 超過
    （`pending_heap_stop`）を次の命令で表に出す役目も兼ねていた。fuel の課金点を減らしてもこの
    検査は全命令で残す（`surface_pending_heap_stop`）。
  - **watchdog**: `Vm::watchdog_ticks()` を診断・テスト用に公開した（`unstable-bytecode` の `vm`
    module の一部）。frame を積む経路は `push_call_frame` に一本化した（`Call` と callback。REPL の
    root frame は submission 開始時に watchdog と一緒に reset するため数えない）。
  - **テスト配置**: F1-AT-01/02/03/07 は `tests/differential.rs`、F1-AT-04/05/08/09 は
    `tests/integration.rs`（F1-AT-05 は `call_budget_is_checked_before_callee_in_both_engines` を
    「呼び出し 1 回＝ちょうど 1 fuel」へ復元）、F1-AT-06/09（watchdog 側）は `tests/defensive_vm.rs`。

#### F-2 実装スライス（§4.1 課金表への移行：主要 charge point・既定 total_fuel 見直し・fuel 会計 revision）

> 状態: **未実装**（設計のみ）。本小節は §4.1 の課金表（既に規範として定義済み）の主要 charge point
> へ fuel 課金を揃える縦切り（F-2）の slice 定義である。§4.1〜4.2 の課金表・fuel 意味論が正本で
> あり、以下は F-2 で実装する範囲・観測挙動の変化・意図的に延期する逸脱の記録である。進捗の唯一の
> 正本は [`slices.toml`](slices.toml) と [ロードマップ](roadmap.md)。
>
> **依存（前段スライス）**: F-2 は、slice の yield を式の途中でも行える tree evaluator の continuation
> 拡張（実装スライス `tree-expr-continuation`）が **done** であることを前提にする。理由は本小節
> 「式の途中での slice yield は前段スライスで解決済みとする」を参照。`tree-expr-continuation` は
> F-2 とは独立に先行できるため、別スライスへ切り出して `depends_on` にした。

F-1 は VM の fuel を tree の**現行の**課金点（ループ back-edge 1・user function 呼び出し 1・builtin
callback 1）へ揃えて fuel parity を回復し、停止性を instruction watchdog（§17.7）へ分離した。ただし
F-1 の課金点と課金値は §4.1 の課金表そのものとは一致していない（F-1 小節「F-1 の範囲外」に明記）。
F-2 は、両 engine の fuel が一致した F-1 の状態を起点に、§4.1 の表のうち**主要 charge point**
（statement / expression / operation / function / loop / host）の課金点と課金値を §4.1 どおりへ移行する。

§4.1 の主要 charge point は F-1 の課金粒度より細かく、同じ script の消費 fuel が増える。したがって
F-2 は既定 `total_fuel` の見直しと、課金表の版である `fuel_accounting_revision`（§3.1）の bump を
含む（観測挙動が変わる）。これらは設計判断を要するため F-1 とは別 slice とする（F-1 小節で予告済み）。

- **課金点を §4.1 の主要 charge point どおりへ張り直す（tree/VM 両方）**: 下記の charge point を
  両 engine で同一の順序・同一の line で課金する。VM は §4.1 の要求どおり compiler が statement /
  expression / operation / function / loop の境界へ `Charge` opcode を挿入し、tree evaluator は
  同じ共有 `FuelSchedule` API を呼ぶ。対応は次のとおり。
  - **statement へ入る = 1**: 到達した statement の実行開始時。到達しない statement は課金しない。
  - **expression へ入る = 1**: literal・変数参照・call 式を含む各 expression の評価開始時。
  - **unary / binary / compare / index / assignment の論理 operation = 1**: operand の expression
    charge とは別に、その operation 1 個につき 1。
  - **language-level function invocation = 5**: user function・lambda・core builtin・callback で
    共通。F-1 の「呼び出し 1 課金」を 5 へ置き換える。line は呼び出し位置（F-1 と同じ）。
  - **loop iteration 開始 = 2**: condition・iterable・body の charge とは別に、1 反復につき 2。
    F-1 の back-edge 1 課金を、§4.1 の「iteration 開始 2」へ置き換える（課金のタイミングと値の
    両方が変わる。line はループ文の line で F-1 と同じ）。
  - **host call attempt = 10**: 許可・拒否・host error のいずれでも課金。tree の host-call 境界
    （filesystem builtin）にだけ現れる。VM は host function に対応しないため該当なし（F-1 と同じ）。
  - **VM `Charge` dispatch = 0 / その他 VM 内部 opcode = 0**: lowering 差を script の fuel 差に
    しないため、§4.1 どおり課金しない。compiler optimization で charge point を削除・併合しない。

- **既に §4.1 どおりで F-2 が変えない per-element 課金（再掲のみ）**: collection element の
  per-element fuel 課金（1 / element）が現状あるのは **比較・表示・`sort`** の経路だけである
  （`src/builtin_core.rs` の sort 走査課金＝`render_display` の per-node fuel 代替、`src/value.rs`
  の比較走査、`src/budget.rs` の表示課金）。これらは F-1 以前から fuel メーターへ課金しており §4.1
  と一致するため、F-2 は値も課金点も変えない。**`map` / `filter` / serialize の per-element 課金は
  §4.1 の規範だが未実装**（現状は callback 呼び出しごとの課金しかない）であり、UTF-8 payload・AST
  node と同じく後続スライス `fuel-bulk-charge` へ延期する（下記「逸脱」）。bulk work の 256 element
  / 16 KiB chunk 分割（§4.1）は既存経路でそのまま維持する。

- **変更箇所**（F-1 小節と同じ粒度で列挙）:
  - `src/budget.rs`: `BudgetConfig` に `fuel_accounting_revision: u32` を追加（既定 `1` → F-2 で
    `2`）。受理版の検査を `heap_accounting_revision` と同じ入口（`BudgetConfig::validate` ／
    execution 作成前）へ足す。現行の `ConfigError::UnsupportedAccountingRevision(u32)` は
    `heap_accounting_revision` 専用で、fuel と共用すると**どちらの版が不正か区別できない**。F-2 は
    **どの会計 field が不正かを区別できる形**にする（`UnsupportedHeapAccountingRevision(u32)` /
    `UnsupportedFuelAccountingRevision(u32)` へ分ける、または種別 enum を持たせる）。既存の
    `UnsupportedAccountingRevision` を参照する箇所（`src/embedding.rs` の doc・`src/budget.rs`
    `validate`・両者の unit test）を新形へ更新する。課金表の charge point / 課金値を一元提供する
    共有 API（仮称 `FuelSchedule`：statement=1 / expression=1 / operation=1 / invocation=5 /
    loop iteration=2 / host call=10 の定数と課金ヘルパ）を新設する。
  - `src/audit.rs` と [決定性・監査仕様](determinism-and-audit.md): `AuditEvent::ExecutionStarted`
    は `heap_accounting_revision: u32` と `budget: BudgetConfig` を持つ。`BudgetConfig` に
    `fuel_accounting_revision` を足すと監査 event の内容が変わるため、`ExecutionStarted` の field
    定義を更新する。**`heap_accounting_revision` と対称に、`ExecutionStarted` へ独立 field
    `fuel_accounting_revision: u32` を追加する**（`budget` の中だけで持たせる案は採らない。会計版は
    監査の第一級の属性で、heap と対称に top-level で引ける方が replay/検証時に扱いやすいため）。
    R-1a/B-2 と同じく opt-in・tree-only の監査経路のみに影響し、CBOR tag 表・charge table は変えない。
    determinism-and-audit.md の §7.2 `ExecutionStarted` の記述も `heap_accounting_revision` の隣へ
    `fuel_accounting_revision` を並べて更新する。
  - `src/compiler.rs`: statement / expression / operation / function / loop の各境界へ fuel 課金を
    encode する `Charge` opcode を挿入する。既存の最適化で charge point を削除・併合しない。
  - `src/opcode.rs` / `src/chunk.rs`: `Charge` opcode（§4.1 の「`Charge` opcode dispatch = 0、payload に
    論理 charge を encode」）を追加する。
  - `src/verifier.rs`: `Charge` payload（非負・既知の charge 種別）の検証を追加する。
  - `src/vm.rs`: F-1 で `OpCode::Loop`（back-edge）・`PrepareCall`・`call_fn_value` に置いた現行の
    `count_step` を外し、`Charge` opcode の dispatch で `FuelSchedule` を呼ぶ。instruction watchdog
    （§17.7、停止性）は fuel とは独立なので tick 機構はそのまま残す。
  - `src/eval.rs`（tree）: 各境界で `FuelSchedule` の課金ヘルパを呼ぶ。F-1 の `count_step` 呼び出し
    （5 か所）を新 API へ置き換える。式途中の yield は前段スライス `tree-expr-continuation` で
    入った continuation 機構に乗せる（F-2 は課金点を足すだけで continuation 自体は作らない）。
  - `unstable-bytecode` feature の公開面: `Charge` opcode を公開列挙へ追加するなど、既存の封印
    方針（REV-006）に沿って更新する。
  - docs: 本小節、§3.1（`fuel_accounting_revision` 追記済み）、roadmap。

- **既定 `total_fuel` の見直し（測定して決める）**: 課金が細かくなり、同じ script の消費 fuel が
  F-1 比で数倍〜十数倍に増える。現在の既定 1,000,000 fuel（§3.1）のままでは、F-1 まで通っていた
  代表 script の多くが上限に達する。F-2 は既定値を、代表 script 群が F-1 までと同程度に通る水準へ
  引き上げる。**具体値は実装時にベンチ（`benches/interpreter.rs` の workload と下記「代表 script
  集合」）で新課金の消費量を測って確定する**。設計では「旧挙動の代表 script が通る最小の切りの良い
  値を測定で決める」ことと測定対象（下記の固定集合）だけを固定し、本小節に数値を書かない（数値を
  先に決め打ちすると、実測とずれたとき spec/実装が drift する）。
  - **代表 script 集合（設計時点で固定・測定対象）**: `examples/*.tsg`（`hello` / `math` /
    `import_demo`）・`benches/interpreter.rs` の各 workload・F1-AT-04 相当の「2 文ループを既定上限
    近くまで回す script」と `fib(27)`。この集合が新課金・新既定 `total_fuel` で両 engine とも成功
    することを確認し、既定値決定の根拠（各 script の新消費 fuel）を実装 PR 本文へ記録する。
  - **根拠**: §4.2 は `total_fuel` を「terminal までの上限」と定め、具体値は config 事項として
    §3.1 の既定表に置く設計になっている。F-2 は課金粒度の変更に合わせて既定表の 1 値を更新する
    変更であり、新しい意味論を導入しない。

- **`fuel_accounting_revision` を 1 → 2 へ bump する（`language_revision` は触らない）**: F-2 は
  §4.1 の課金値へ移行する会計の変更であり、§3.1 で新設した `fuel_accounting_revision` を `1` から
  `2` へ上げ、受理版を `2` だけへ更新する。**旧版（`1`）の旧課金を再現する互換経路は持たない**
  （`fuel_accounting_revision = 1` は `ConfigError::UnsupportedAccountingRevision` で拒否されるので
  あって、旧課金で動くのではない）。`heap_accounting_revision` が §5.1 の論理サイズ表の版である
  のと完全に対称で、課金表を変えるたびにこの値だけを上げる。
  - **`language_revision` を使わない理由**: `language_revision`（REV-017 §17.8）は sort / `list_dir`
    の全順序化のように **script から観測できる言語挙動**の版であり、その doc は「0.20 以下は従来
    整列順を温存」と revision ごとの挙動温存を約束している。fuel 課金は言語挙動ではなく**資源会計**
    であり、§3.1 で既に `heap_accounting_revision` が会計版を言語 revision と分離する前例を確立して
    いる。fuel 課金の変更を `language_revision` bump に乗せると、(a) revision ごとに挙動を温存する
    約束と「旧 fuel 課金は温存しない」方針が食い違い、(b) 言語挙動と会計という別種の変更が 1 つの
    版番号に混ざる。そこで F-2 は `language_revision` を **bump しない**。この方針（fuel は会計
    revision で管理し言語 revision で分岐しない）は §3.1 の `fuel_accounting_revision` 定義にも
    明記した。
  - **根拠**: §3.1 の `heap_accounting_revision` が「会計表の版を専用 field で持ち、受理しない版を
    execution 作成前に拒否する」型を確立済み。F-2 はその型に fuel 用の版 field を 1 つ対称に足す
    だけで、新しい revision 機構を導入しない。旧版を温存しない判断は alpha の後方互換無保証
    （[ロードマップ](roadmap.md)・README の alpha 注記）に基づく。

- **式の途中での slice yield は前段スライスで解決済みとする**: 課金点が expression / operation 単位
  になると、式の評価の途中で slice fuel を使い切りうる。§4.2 は「次の論理 charge が slice 残量を
  超える場合は charge せず `Yielded(SliceFuelExhausted)` を返す」と定めるため、式の途中でも yield /
  resume できる必要がある。現行 tree evaluator は文・反復の粒度でしか continuation を持たず（式は
  `eval_expr` の Rust 再帰）、§9.3 が求める「保留中 operand を保存し Rust call stack を continuation
  にしない」を式へ適用できていない。この拡張は F-2 の課金点張り直しとは独立に先行でき、かつ重いので、
  **前段スライス `tree-expr-continuation` として切り出し、F-2 の `depends_on` に置く**（本小節冒頭の
  依存注記）。F-2 は `tree-expr-continuation` が done である前提で、新しい charge point を既存の
  continuation 機構に乗せるだけとし、continuation 自体は設計・実装しない。

- **観測される変化**: 同じ script の `committed.fuel` が §4.1 の主要 charge point どおりに増える。
  F-1 まで既定上限で通っていた script の一部が、既定 `total_fuel` を引き上げてもなお新課金で上限に
  達しうる（上限到達 script の集合と、上限到達時の line が変わる）。tree・VM の両方で同じ値・同じ
  成否・同じ line になる（F-1 の exact parity を維持する）。watchdog（停止性の安全網、§17.7）は
  fuel とは独立なので F-2 で意味論を変えない。ただし watchdog の上限 `total_fuel × 2 + 16` は既定
  `total_fuel` に追従するため、既定値を大きく上げると VM が暴走を止めるまでに許す instruction 数も
  同じ倍率で増える（停止はするが到達までが延びる）。これは資源会計の精度を上げるための許容範囲と
  する（停止性自体は保たれる）。

- **逸脱（F-2 時点で残るもの、後続スライスへ延期）**:
  - **UTF-8 payload（`ceil(bytes/64)`）と AST node（1 / node、compile・import link 中）の fuel
    課金**は F-2 の範囲外とし、後続スライス（`fuel-bulk-charge` 仮称）へ延期する。現状これらは
    fuel メーターへ課金されておらず（`src/budget.rs` 冒頭の注記「fuel の全 charge point 展開…は
    Slice 2 の残りサブスライス」）、新規に課金点を足す作業になるため、主要 charge point の移行とは
    別スライスに分ける。延期中も §4.1 の表はこれらを規範として残す（実装が表に追いつく形）。
  - **VM の deadline clock 注入・VM audit・VM cooperative 実行**は F-1 と同じく範囲外（既存の後続
    項目）。
  - **heap / string / count の課金**（§5）は F-2 の対象外。F-2 は fuel メーターだけを扱う。
  - **`PollSlice::max_fuel`（slice fuel）の既定値**（§4.2 の公平性の量子）は F-2 で変えない。
    F-2 が見直すのは `total_fuel`（terminal までの上限）だけ。

- **受入基準（F-2）**:
  - **F2-AT-01（主要 charge point が §4.1 どおり・tree/VM 一致）**: statement・expression・各論理
    operation・function invocation（5）・loop iteration（2）を含む代表 script 群で、両 engine の
    必要 fuel が §4.1 の表から手計算した期待値と一致する。tree は成功時に `committed.fuel` を 0 で
    snapshot する（入力ごとに reset）ため、usage の直接比較ではなく **F-1 と同じく「成功する最小の
    fuel 上限 N を二分探索で求めて exact 突合」**する（`tests/differential.rs` の `assert_fuel_parity`
    を新課金値へ更新）。**host call（10）は VM が host function に対応しないため tree/VM 一致検査に
    含めない**（下記 F2-AT-01b で tree 単独で検査する）。
  - **F2-AT-01b（host call = 10・tree 単独）**: filesystem builtin（`read_file` / `read_lines` /
    `write_file` / `append_file`）の host call 1 回につき 10 fuel 課金される。**builtin を呼ぶ文を
    1 つだけ増やした** 2 script（例: 同じ `read_file(path)` 文が 1 行 vs 2 行。path 引数は同一リテラル）
    の必要 fuel N の差を取る。増やした 1 文の内訳は host call 10 + builtin invocation 5 + その文の
    statement 1 + call 式の expression 1 + 引数リテラルの expression 1 = **18**（path 引数が変数参照
    1 つの単純形の場合。実際の期待値は選んだ script の式構造から §4.1 の表で手計算し、テストに定数で
    埋める）。この差のうち host call 由来が 10 であることを、invocation のみの差分（F2-AT-02）と
    突き合わせて確認する（差 − invocation 5 − statement/expression 分 = 10）。許可（Allow）・
    拒否（Denied）・host error の **3 経路それぞれ**で host call 10 が課金されることを別々に検査する
    （§4.1「許可・拒否・host error のいずれでも課金」。Denied は capability 未付与、host error は
    存在しないパス等で起こす）。tree 単独で、VM は対象外。
  - **F2-AT-02（function invocation = 5 の差分検査）**: 本体が同一で**呼び出し回数だけが 1 回と 2 回で
    異なる 2 本の script**について、成功する最小の fuel 上限 N の差がちょうど 5 になる（§4.1 の
    invocation = 5）。両 engine で一致する。1 回呼ぶ script の絶対 N を上限に使う検査（旧 F2-AT-02 の
    「上限 5 で成功」）は、statement / 変数参照 / 本体の課金が別途乗り成立しないため採らない。
  - **F2-AT-03（loop iteration = 2 の差分検査）**: body が同一で**反復回数だけが異なる**2 本の script
    について、成功する最小の fuel 上限 N の差が「反復回数差 × (2 + 1 反復分の condition / iterable
    評価の charge + body 1 反復分の charge)」になり、うち iteration 開始分が反復ごとに 2 である
    （`while` は condition の expression / operation charge、`for` は iterable 要素取り出しの charge が
    反復ごとに別途乗る）。`while` / `for` / 入れ子 / `continue` / `break` で両 engine の必要 fuel が
    一致する（F-1 の `continue` 二重課金回避を維持）。
  - **F2-AT-04（境界）**: F2-AT-01〜03 の各 script で、上限 N = 必要 fuel では両 engine とも成功、
    N − 1 では両 engine とも上限で失敗し、stdout・stderr（line・trace を含む）・exit code が一致する。
  - **F2-AT-05（新既定 total_fuel）**: 更新後の既定 `total_fuel` で、上記「代表 script 集合」が
    両 engine で成功する。既定値の決定根拠（各 script の新消費 fuel）が実装 PR 本文に記録される。
  - **F2-AT-06（fuel 会計 revision = 2）**: `BudgetConfig::standard` の `fuel_accounting_revision`
    が `2`。`2` を指定した実行と既定の実行が同じ fuel・同じ成否になる。`fuel_accounting_revision = 1`
    （旧版）を指定すると execution 作成前に `ConfigError::UnsupportedAccountingRevision` で拒否される
    （旧課金で動くのではない）。`language_revision` は F-2 前後で変わらない。
  - **F2-AT-07（watchdog 非干渉）**: 課金粒度を細かくしても、`tests/defensive_vm.rs` の停止性ケース
    （`Jump(0)` 自己ループ・後方 `Loop` 迂回・raw `Call` 再帰）が従来どおり `limit` で有限停止する。
    新課金でも watchdog 上限に達する前に fuel 上限へ達する（F1-AT-07 の不変条件を新課金で再確認）。
  - **F2-AT-08（既存テストの更新）**: VM/tree の fuel 期待値を持つ既存テスト（**F1-AT-04/05 を含む**
    F1-AT-* の N 値・differential の fuel 比較・integration の境界）を §4.1 の新課金値へ F-2 で
    再定義し、両 engine で緑。特に F1-AT-04（既定上限での 2 文ループ境界・fib(27)）と F1-AT-05
    （呼び出し = ちょうど 1 fuel）は新既定 `total_fuel`・invocation = 5 に合わせて数値を更新する。
    期待値が説明できない形で変わる場合は実装を止めて報告する。

- **テスト配置**: exact fuel 比較（F2-AT-01/02/03）は `tests/differential.rs`、host call tree 単独
  （F2-AT-01b）と境界・既定上限・revision（F2-AT-04/05/06）は `tests/integration.rs`、watchdog 非干渉
  （F2-AT-07）は `tests/defensive_vm.rs`、課金点挿入・`Charge` payload・`FuelSchedule` 定数・
  `ConfigError` の会計 field 区別の単体不変条件は `src/vm.rs` / `src/compiler.rs` / `src/budget.rs`
  の unit test。（F2-AT-01b は F2-AT-01 の host call 部分を tree 単独へ切り出した補助基準で、
  `slices.toml` の `acceptance` に明示する。）

- **スライス分割の指針**: F-2 は「主要 charge point の張り直し（実装が重い）」と「既定 `total_fuel`
  見直し ＋ `fuel_accounting_revision` bump」を 1 PR に載せる前提で設計した。`tree-expr-continuation`
  （式途中 yield）と `fuel-bulk-charge`（UTF-8・AST node 課金）は既に別スライスへ切り出してあるため、
  F-2 本体は主要 charge point の移行に絞られている。それでも実装着手時に 1 PR が過大と判断した場合は
  更に分割してよいが、`fuel_accounting_revision` の bump と既定 `total_fuel` の更新は**同一 PR で
  行う**（会計版と既定値を別 PR に割ると、中間状態で「新課金なのに旧既定上限」で代表 script が落ちる
  不整合が main に出るため）。分割する場合は `slices.toml` を更新し、本小節を割る。

#### F-2 の sub-slice 分割（F-2a / F-2b / F-2c）

> 状態: **未実装**（設計のみ。2026-11-21 の設計 PR #470 で割り方を決めた。判断の記録は本小節の末尾）。
> 各 sub-slice の進捗は [`slices.toml`](slices.toml) の `F-2a` / `F-2b` / `F-2c` を正とする。
> 上の「F-2 実装スライス」小節（PR #241 の時点の記録）は、そのままでは [開発ループ手順書](loop-runbook.md)
> §14.1 のスライスの大きさに収まらないため、`ready` にせず sub-slice に割る（documentation-guide「ready の
> 条件」の 4）。課金点・課金値・観測挙動・延期する逸脱の内容は上の小節のとおりで、ここでは割り方・各
> sub-slice の範囲・受入基準・想定の変更規模と、上の小節の記述を現状に合わせて読むための注記だけを書く。
> `slices.toml` の F-2 は sub-slice のエントリに置き換えた（元の id は残さない。「F-2 が done」は F-2a・F-2b・F-2c が
> ともに done を意味する）。

**§14.1 に収まらない理由**（main 7d46a4f で確かめた）:

- 受入基準が 9 個（F2-AT-01..08 と F2-AT-01b）で、上限の 5 個を超える。
- 触る仕組みが 2 つある。(1) budget の config と監査の event（`fuel_accounting_revision` の field・config error・
  `AuditEvent::ExecutionStarted` と strict CBOR の `BudgetConfig` の encode、`src/budget.rs`・`src/embedding.rs`・
  `src/audit.rs`）、(2) fuel の課金点（両 engine）。(2) は VM の bytecode（`Charge` opcode・compiler の挿入・verifier・
  `unstable-bytecode` の公開面、`src/opcode.rs`・`src/chunk.rs`・`src/compiler.rs`・`src/verifier.rs`・`src/vm.rs`）と
  tree evaluator（`src/eval.rs` の `eval_expr` の再帰と式 frame（`FrameKind::Expr`）の段階評価の両方、`src/builtin.rs`）に
  またがるが、F-1 と同じく 1 つの仕組みと数える（片方の engine だけを変えると F-1 の exact parity が main で崩れるため、
  engine ごとには分けられない）。
- 規模: 全体で `src/` 約 1050〜1250 行（下の F-2a・F-2b・F-2c の見積もりの和）の見込みで、§14.1 の 1000 行を超える。
- 現状の課金点は tree の `count_step`（`src/eval.rs` に 7 か所、`src/builtin.rs` に 1 か所）と VM の `count_step`
  （`src/vm.rs` に 3 か所）だけで、statement / expression / operation の課金点は両 engine に無い。式 frame
  （tree-expr-continuation e2a〜e4 で入った）の上で expression / operation の課金順を `eval_expr` の再帰と VM の
  両方に一致させる作業が加わるため、上の小節が想定した 1 PR の大きさを超える見込みである。

**上の小節を現状に合わせて読むための注記**（上の小節は書き換えない）:

- 依存の `tree-expr-continuation` は e1〜e4 に割られ、すべて done である（`slices.toml` の F-2 の `depends_on` は
  e4）。callback なし bulk builtin の chunk 境界の yield は fuel-bulk-chunk-yield（done）で入った。
- 式の途中の課金で slice 残量を使い切った場合の扱いは、§4.2「yield 可能点に挟まれた区間の slice 超過」に
  従う。呼び出しも反復も含まない部分式は式 frame を積まないので、その区間の expression / operation の課金は
  区間を抜けた最初の yield 可能点まで slice を超えてよい（区間の AST node 数で有界）。新しい yield 可能点は作らない。
- 「List / Dict の深度の読み直し」（§4.1）は版 `1` に含まれる（§3.1）。F-2 はこの課金を変えない。
- 上の小節の変更箇所の `src/vm.rs` の箇条（`call_fn_value` の `count_step` を外して `Charge` opcode の dispatch で
  課金する）は、builtin callback については Q5 = A で読み替える。callback の課金は `Charge` にせず、`Vm::call_fn_value`
  から `FuelSchedule` を直接呼ぶ（F-2b・F-2c とも。下の判断の記録）。
- 上の小節の F2-AT-06 は旧版の拒否を `ConfigError::UnsupportedAccountingRevision` と書くが、同じ小節の変更箇所と
  §3.1 は heap と fuel のどちらの版が不正かを区別できる形にするとする。区別の形は Q3 = A（variant を 2 つに
  分ける。下の判断の記録）で、受入基準はその形で書く。
- `BudgetConfig` と `AuditEvent::ExecutionStarted` に field を足すと、strict CBOR（[決定性・監査仕様](determinism-and-audit.md)
  §9.2、audit-strict-cbor-c1 で encoder 本体が done・未配線）の payload が変わる。同仕様は「unknown schema
  field を末尾へ追加せず、schema version を上げる」とする。扱いは Q4 = A（schema version を 2 へ上げる。下の判断の記録）。
- 上の小節の F2-AT-01b の例（増やした 1 文の内訳 18）は、path 引数を「同一リテラル」と「変数参照」の両方で
  書いている。どちらでも引数 1 つは expression 1 なので値は変わらないが、受入基準は選んだ script から §4.1 の
  表で手計算した値をテストに定数で書く（上の小節の指示どおり）。

**割り方（判断 Q1 = A）**: 観測挙動を変えない土台を先に入れ、課金表の移行（版の bump と既定
`total_fuel` の更新を含む）を最後の 1 本にまとめる。版の bump と既定 `total_fuel` の更新を同じ PR で行う
上の小節の制約（「スライス分割の指針」）は F-2c で守る。依存は F-2a → F-2b → F-2c の直列。
`fuel-bulk-charge` の `depends_on` は F-2c に付け替える。

##### F-2a 実装スライス（会計版の field と config error の区別、版は `1` のまま）

- **範囲**: `BudgetConfig` に `fuel_accounting_revision: u32`（§3 の宣言順。`BudgetConfig::standard` は `1`）を
  足し、`BudgetConfig::validate`（execution 作成前）で `1` 以外を拒否する。会計版の不正を heap と fuel で
  区別できる config error にする（Q3 = A）: `ConfigError::UnsupportedAccountingRevision(u32)` を消し、
  `UnsupportedHeapAccountingRevision(u32)` と `UnsupportedFuelAccountingRevision(u32)` に分ける（値は指定された版）。
  検査は `heap_accounting_revision` を先に行う。`AuditEvent::ExecutionStarted` に `heap_accounting_revision` の
  隣で `fuel_accounting_revision: u32` を足し（上の小節の決定どおり top-level の独立 field）、strict CBOR の
  `BudgetConfig`・`ExecutionStarted` の encode と size pass を更新する。field はどちらも `heap_accounting_revision`
  の直後に置き、audit の `schema_version` を `1` から `2` に上げる（Q4 = A。`AuditEnvelope` を作る `src/embedding.rs`
  と strict CBOR の size pass の定数を含む）。
  [決定性・監査仕様](determinism-and-audit.md) §7.2 と §9.2 の該当の記述、`src/embedding.rs` の doc を合わせる。
- **範囲外**: 課金点・課金値の変更（F-2c）、`FuelSchedule`・`Charge` opcode（F-2b）、既定 `total_fuel`。
  fuel の値はどの script でも変わらない。
- **受入基準**:
  - **F2a-AT-01**: `BudgetConfig::standard` の `fuel_accounting_revision` は `1`。`1` を明示した実行と既定の実行が
    同じ fuel・同じ成否になる。`language_revision` は変わらない（`src/budget.rs` の unit test と `tests/integration.rs`）。
  - **F2a-AT-02**: `fuel_accounting_revision = 2`（未受理の版）と `heap_accounting_revision = 2` をそれぞれ
    指定すると、execution 作成前にそれぞれ `UnsupportedFuelAccountingRevision(2)` / `UnsupportedHeapAccountingRevision(2)`
    で拒否される。両方が不正なときは `UnsupportedHeapAccountingRevision` を返す（`src/budget.rs`・`src/embedding.rs` の unit test）。
  - **F2a-AT-03**: 監査を有効にした実行の `AuditEnvelope` が `schema_version = 2`、`ExecutionStarted` が
    `fuel_accounting_revision = 1` を持ち、strict CBOR の golden（SC-AT-02 の該当分）が `heap_accounting_revision`
    の直後に `fuel_accounting_revision` を置いた field 順で一致する（`src/audit.rs` の unit test）。
- **想定の変更規模**: `src/` 約 150 行（`#[cfg(test)]` を除く）、触る仕組みは budget の config と監査の event の
  field 1 つ（同じ値を config と監査へ流す 1 つの経路として数える）、受入基準 3。

##### F-2b 実装スライス（`FuelSchedule` と `Charge` opcode の土台、課金点・課金値は版 `1` のまま）

- **範囲**: §4.1 の charge point の種別と課金値を一元に持つ共有 API `FuelSchedule`（`src/budget.rs`）を新設する。
  版 `1` の課金（ループ反復 1・呼び出し 1・builtin callback 1）を `FuelSchedule` の種別で表し、tree の
  `count_step`（`src/eval.rs`・`src/builtin.rs`）をこの API の呼び出しへ置き換える。VM は `Charge` opcode
  （payload は charge 種別。`src/opcode.rs`・`src/chunk.rs`）を足し、F-1 で `OpCode::Loop`・`PrepareCall` に置いた
  `count_step` を外して、compiler が同じ位置に `Charge` を挿入する。builtin callback の課金（`Vm::call_fn_value`）は
  `Charge` にせず、`call_fn_value` から `FuelSchedule` の callback 種別を直接呼ぶ。位置と、深度検査・callable 検査・
  arity 検査より前に課金する順序は今と同じにする（Q5 = A。下の判断の記録）。verifier は payload
  が既知の種別であることを検査する。`unstable-bytecode` の公開列挙を REV-006 の封印方針に沿って更新する。
  instruction watchdog（§17.7）の tick は変えない。
- **範囲外**: 課金点の追加・課金値の変更と版の bump（F-2c）。`Charge` の dispatch 自体は課金しない（§4.1）。
- **受入基準**:
  - **F2b-AT-01**: 既存の fuel の期待値（F1-AT-*・`tests/differential.rs` の `assert_fuel_parity`・integration の
    境界）が無改変で緑。両 engine の必要 fuel・上限到達の line が F-2b の前後で変わらない。
  - **F2b-AT-02**: compiler がループ反復・呼び出しの位置に `Charge` を出し、最適化で削除・併合しない。verifier は
    bytecode に出てはならない種別（builtin callback・host function 呼び出し）の `Charge` を拒否する（Q2 = A。
    F-2b の設計 PR #474 で「未知の種別」から書き直した）（`src/compiler.rs`・`src/verifier.rs` の unit test）。
  - **F2b-AT-03**: `tests/defensive_vm.rs` の停止性ケース（`Jump(0)` 自己ループ・後方 `Loop` 迂回・raw `Call`
    再帰）が従来どおり有限停止する。
- **想定の変更規模**: `src/` 約 350 行、触る仕組みは fuel の課金点 1 つ（両 engine の課金を同じ API へ寄せる）、
  受入基準 3。

**ready にする時点の注記**（F-2b の設計 PR #474。main d1c7d02 で確かめた。上の範囲は変えず、受入基準は F2b-AT-02
だけを Q2 = A に合わせて書き直した。ほかは実装で読み違えやすい点だけを補う）:

- 置き換える課金点は、tree が `src/eval.rs` の `count_step` 呼び出し 7 か所（`while` / `for` の反復 2・user function
  呼び出し 1（同期経路と式 frame が共有する `begin_user_call`）・host function 呼び出し 4（`prepare_call` の
  host 経路、式 frame の `CallTarget::Host`・`CallTarget::Cooperative`、`eval_cooperative_call`））と `src/builtin.rs` の callback 前処理 1 か所、VM が `OpCode::Loop`・`OpCode::PrepareCall`・
  `Vm::call_fn_value` の 3 か所である。tree の host function 呼び出し（embedder が登録した関数）は版 `1` では
  user function 呼び出しと同じ 1 を課金する。`FuelSchedule` では別の種別にする（Q1 = A。下の判断の記録）。
- compiler は `Loop` を出すすべての位置（ループ末尾の back-edge と、`while` の `continue` が出す `Loop`）の直前に、
  その `Loop` と同じ line（ループ文の行）で `Charge` を出す。`PrepareCall` についても直前に同じ line で出す。どの
  jump も `Charge` と `Loop` / `PrepareCall` の間へ飛び込まない（`Charge` を飛ばすと F2b-AT-01 の観測が変わる）。
- `Loop`・`PrepareCall` は課金しなくなる。`PrepareCall` の深度検査はそのまま残す。手組みの bytecode で `Charge` を
  省いた `Loop` は fuel を課金せず、instruction watchdog の (W1) で止まる（`Jump(0)` と同じ扱い。停止性は watchdog が
  担う、[次期意味論・実装決定](semantic-decisions.md) §17.7）。`tests/defensive_vm.rs` の `backward_loop_halts_with_limit`
  は `limit` での停止を確かめるだけなので assert は変わらないが、「`Loop` は fuel を課金する」という doc comment は
  直す。正規 compiler 出力の「watchdog の tick 数は fuel 課金数 + root frame 数を超えない」不変条件は、各 `Loop` の
  直前に `Charge` があることで保たれる。
- 文書: [次期意味論・実装決定](semantic-decisions.md) §17.7.3 の fuel の論理課金点 (F1)・(F2) の記述（`Loop` 命令・
  `PrepareCall` で課金）を「直前の `Charge`」に合わせ、本仕様 §4.1 の後の段落・`src/vm.rs` の `count_step` の doc を
  合わせる。逸脱一覧の §4.1 の行は F-2c まで残す（F-2b の後も課金は版 `1` のまま）。
- `Charge` の payload は `FuelSchedule` と共有する Rust の enum にする（Q2 = A。下の判断の記録）。上の範囲の
  「verifier は payload が既知の種別であることを検査する」は、Q2 = A の enum では既知であることが型で決まるため、
  F2b-AT-02 と同じく「bytecode に出てよい種別（ループ反復・user function 呼び出し）以外の `Charge`（builtin
  callback・host function 呼び出し）を拒否する」と読む。

**判断の記録**（F-2b の設計 PR #474 の判断の候補。判断役が選択（PR #474）、Q1・Q2=A）:

- **Q1 = A（`FuelSchedule` の種別を今の課金点の種類ごとに 4 つにする）**: ループ反復・user function 呼び出し・
  host function 呼び出し・builtin callback の 4 種別で、版 `1` ではどれも 1。tree の host function の課金 4 か所は
  user function の課金（`begin_user_call`）と別の位置にある。§4.1 は invocation 5 と host call attempt 10 を別の
  charge point とし、embedder が登録した host function をどちらに数えるかは spec に無い。A は種別を今の課金点に
  1 対 1 で付けるだけなので、F-2b がその未決の対応を先に決めず、F-2c は値を変えるだけで済む。版 `1` の値は
  どれも 1 なので、F2b-AT-01 の観測不変は既存のテストが無改変で緑であることで確かめられる（[マニフェスト](manifesto.md)
  原則 5・9）。host function を invocation と host call のどちらに数えるかはこの判断では決めず、F-2c で決める。
  採らなかった案: B（user function と host function を 1 つの「呼び出し」種別にまとめる）は、「host function は
  invocation と同じ」という対応を F-2b が暗に先取りし、F-2c で分けるときに課金点を探し直して種別を付け直す変更が
  増える（原則 8・9）。
- **Q2 = A（`Charge` の payload は `FuelSchedule` と共有する Rust の enum、verifier は bytecode に出てはならない
  種別を拒否する）**: 既存の opcode の payload は型付き（`CallBuiltin(BuiltinId, usize)`・`SetIndex(MutationTarget)`
  など）で、bytecode の直列化は無いので、整数コードにする理由になる読み込み経路が無い。enum なら存在しない種別を
  作れず、VM の dispatch に整数からの変換と再検査の分岐が要らない（原則 8）。verifier が builtin callback・host
  function 呼び出しの種別の `Charge` を拒否するので、手組み bytecode での二重課金や、Q5 = A（callback は
  `call_fn_value` から直接課金）と食い違う課金経路が gate で止まる（原則 5、[次期意味論・実装決定](semantic-decisions.md)
  §17.7 層2）。bytecode に出てよいのはループ反復と user function 呼び出しの 2 種別である。F2b-AT-02 の「未知の種別」は
  この意味に書き直した。確かめる中身（verifier が不正な `Charge` を拒否する unit test）は減らない（原則 9）。
  採らなかった案: B（整数の種別コードにし、verifier が既知のコードかを検査する）は、受入基準の文面を変えないことだけが
  利点で、dispatch 側に変換と防御的な再検査を足し、既存の opcode の形ともそろわない（原則 8）。

##### F-2c 実装スライス（§4.1 の主要 charge point への移行・`fuel_accounting_revision` 1 → 2・既定 `total_fuel`）

- **範囲**: 上の小節の「課金点を §4.1 の主要 charge point どおりへ張り直す」「既定 `total_fuel` の見直し」
  「`fuel_accounting_revision` を 1 → 2 へ bump する」のとおり。F-2b の `FuelSchedule` に statement 1・
  expression 1・operation 1・invocation 5・loop iteration 2・host call 10 を載せ、tree（`eval_expr` の再帰と
  式 frame の段階評価の両方）と VM（compiler の `Charge` 挿入）で同じ順序・同じ line で課金する。ただし builtin
  callback の invocation（5）は、F-2b と同じく `Vm::call_fn_value` から `FuelSchedule` を直接呼ぶ（Q5 = A）。受理する版を
  `2` だけにし、`BudgetConfig::standard` を `2` にする。既定 `total_fuel` は上の小節の代表 script 集合で測って
  決め、§3.1 の表を更新する。
- **範囲外**: 上の小節の「逸脱」のとおり（UTF-8 payload・AST node・`map` / `filter` / serialize の per-element は
  `fuel-bulk-charge`、heap / string / count、`PollSlice::max_fuel`、VM の deadline・audit・cooperative）。
- **受入基準**（上の小節の 9 個を 5 個にまとめる。Q2 = A）:
  - **F2c-AT-01**（旧 F2-AT-01・02・03）: §4.1 の表から手計算した必要 fuel と、両 engine の「成功する最小の
    上限 N」（二分探索）が一致する。invocation は呼び出し回数だけが違う 2 本の N の差が 5、loop iteration は
    反復回数だけが違う 2 本の差が反復数差 ×（2 + 1 反復分の condition / iterable と body の課金）になる。
    `while` / `for` / 入れ子 / `continue` / `break` を含む（`tests/differential.rs`）。
  - **F2c-AT-02**（旧 F2-AT-01b）: filesystem builtin の host call 1 回につき 10。許可・拒否・host error の 3 経路
    それぞれで、呼ぶ文を 1 つ増やした 2 本の N の差から確かめる（tree 単独、`tests/integration.rs`）。
  - **F2c-AT-03**（旧 F2-AT-04）: F2c-AT-01・02 の各 script で N は両 engine とも成功、N − 1 は両 engine とも上限で
    失敗し、stdout・stderr（line・trace を含む）・exit code が一致する。
  - **F2c-AT-04**（旧 F2-AT-05・06）: `BudgetConfig::standard` の `fuel_accounting_revision` は `2` で、`1` は
    execution 作成前に `UnsupportedFuelAccountingRevision(1)` で拒否される。新しい既定 `total_fuel` で代表 script 集合が両
    engine で成功し、各 script の新しい消費 fuel を実装 PR 本文に記録する。`language_revision` は変わらない。
  - **F2c-AT-05**（旧 F2-AT-07・08）: watchdog の停止性ケースが有限停止し、fuel 上限が watchdog 上限より先に
    来る。fuel の期待値を持つ既存テスト（F1-AT-04/05 を含む）を新しい課金値へ更新し、両 engine で緑。期待値が
    §4.1 の表で説明できない形で変わるなら実装を止めて報告する。
- **想定の変更規模**: `src/` 約 550〜750 行（compiler の挿入 約 150、VM 約 50、tree の再帰と式 frame の両方の
  課金点 約 300〜450、budget の既定値・版 約 50）、触る仕組みは fuel の課金点 1 つ、受入基準 5。
  1000 行を超える見込みになったら、実装に入る前に止めて報告する（§14.1）。

**ready にする時点の注記**（F-2c の設計 PR #483。main 722bec0 で確かめた。上の範囲・範囲外・受入基準は変えず、
実装で読み違えやすい点と、spec に無いため判断の候補にした点（PR #483 の Q1〜Q3）を書く）:

- 依存の F-2b は done（実装 PR #477）。今の課金は `charge(ChargeKind)`（tree は `src/eval.rs` の `Evaluator::charge`、
  VM は `src/vm.rs` の `Vm::charge`）が `FuelSchedule::cost` を引く形で、種別は `LoopIteration`・`UserCall`・`HostCall`・
  `BuiltinCallback` の 4 つ（版 `1` ではどれも 1）。課金点は、tree が `src/eval.rs` の 7 か所（`while` / `for` の反復 2・
  `begin_user_call` 1・登録 host function 4）と `src/builtin.rs` の `callback_precheck` 1 か所、VM が compiler の
  `Charge`（`LoopIteration` を `while` の back-edge・`for` の back-edge・`while` の `continue` の 3 か所、`UserCall` を 2 か所）と
  `Vm::call_fn_value` の `BuiltinCallback` である。上の小節の「`count_step`」はこれらの `charge` の呼び出しと読む。
  F-2c は種別を §4.1 の charge point（statement・expression・operation・invocation・loop iteration・host call attempt）に
  合わせて付け直し、`ChargeKind::allowed_in_bytecode` も合わせる（callback の invocation は今と同じく
  `Vm::call_fn_value` から直接課金する。Q5 = A）。
- core builtin の呼び出しには版 `1` の課金点が無く、invocation（5）は F-2c で新しく足す。VM の compiler は呼び出しを
  user 経路と builtin 経路に実行時に分ける（`src/compiler.rs` の `user_jump`）ので、builtin 経路にも課金を出す。
- 上の小節は host call attempt（10）を「tree の host-call 境界（filesystem builtin）にだけ現れる。VM は host function に
  対応しないため該当なし」とするが、今は VM も filesystem builtin 14 個を tree と同じ論理位置で host call として数える
  （fix-fs-builtin-host-call-charge。`src/vm.rs` の `exec_builtin`）。filesystem builtin の host call attempt は両 engine で
  同じ位置・同じ値で課金し（上の小節の「両 engine で同一の順序・同一の line で課金する」）、F2c-AT-02 の 3 経路は
  filesystem builtin について両 engine で確かめ、F2c-AT-03 の境界にも含める。VM に無いのは embedder が登録した host
  function だけで、その課金は tree 単独で確かめる。
- host call attempt（10）を課金する呼び出しの範囲（上の小節は filesystem builtin だけを挙げるが、§2 は clock・env・process
  の呼び出しを、§6.1 は stdio と任意の host call を host call とする）と、登録 host function を invocation と host call の
  どちらに数えるか（F-2b の判断 Q1 で F-2c に回した）は spec に無い。判断の候補 Q1・Q2 にした（Q1・Q2 = A。下の判断の記録）。
- §4.1 は charge point の表だけを持ち、AST のどのノードを expression・operation に数えるか、operation と loop iteration を
  いつ課金するかを決めていない。成功する最小の上限 N は課金の順序に依らないが、`and` / `or` の短絡の数え方は N を変え、
  上限 N − 1 で止まる位置（それより前に出た stdout）は順序で変わる。F2c-AT-03 は両 engine の stdout の一致を求めるので、
  両 engine が従う規則を spec に置く。判断の候補 Q3 にした（Q3 = A。下の判断の記録）。
- 式は AST に line を持たない（`src/ast.rs` の `Expr`）。expression・operation・invocation・host call attempt の課金の line は
  その式を含む文の line（関数本体・lambda 本体の中では、その中の文の line）で、両 engine で同じにする。今の課金と同じ扱いである。
- 既存の per-element 課金（比較・表示・`sort`）、List / Dict の深度の読み直し（§4.1）、`for` の反復列の heap 課金
  （fix-for-iter-snapshot-charge）は変えない。
- watchdog（[次期意味論・実装決定](semantic-decisions.md) §17.7）の上限 `total_fuel × 2 + 16` は既定 `total_fuel` に追従する。
  課金点が増えても正規 compiler 出力ではループの各周回と各呼び出しに fuel の課金が 1 以上あるので、fuel 上限が watchdog
  上限より先に来ることは F2c-AT-05 で確かめる。
- 文書: 実装 PR で、§3.1 の表（`fuel_accounting_revision` を `2`、`total_fuel` を測った値）、§3.1 の本文の「初期版は `1`」の
  後の現在版の記述、[次期意味論・実装決定](semantic-decisions.md) §17.7.3 の fuel の論理課金点 (F1)・(F2)、`src/budget.rs` の
  `ChargeKind`・`FuelSchedule` の doc を合わせ、冒頭の未実装範囲の §4.1 の行を消す（UTF-8 payload・AST node・`map` /
  `filter` / serialize の per-element は `fuel-bulk-charge` の行として残す）。登録 host function と `env`・`now`・`exit` が
  host-call の回数・byte を数えない逸脱一覧の 2 行は fuel ではない（§6.1 の counter）ので F-2c では消さない。
- 想定の変更規模（見直し）: Q1 で host call attempt の課金点が増える分（stdio・`env` / `now` / `exit`・登録 host function、
  両 engine で 約 50 行）を足し、`src/` 約 600〜800 行。§14.1 の 1000 行に収まる。触る仕組みは fuel の課金点 1 つ、受入基準 5。

**判断の記録**（F-2c の設計 PR #483 の判断の候補。判断役が選択（PR #483）、Q1〜Q3=A）:

- **Q1 = A（host call attempt 10 は目標の章が host call とする呼び出しすべてに課金する）**: 対象は filesystem builtin
  14 個、stdio（`print`・`input`）、`env`・`now`・`exit`、登録 host function（同期・cooperative）。§2 の用語は host call を
  「capability 境界を越える clock、env、stdio、filesystem、process、登録 host function 等の呼出し」とし、§6.1 は stdio も
  任意の host call も host call とし、§4.1 は host call attempt を種類で分けていない。版 `2` の課金表を目標の章の定義どおりに
  固定でき、host へ出る呼び出しの費用が経路で変わらない（[マニフェスト](manifesto.md) 原則 3・5）。課金の位置は次のとおり。
  - filesystem builtin と `print`: 今の回数の課金（`charge_host_call_request`・`charge_output`）の直前で、
    内容の描画の後（§6.1 の「描画が上限を超えたら operation 未開始」と合う）。
  - `input`: 今の `charge_input` は `resolve_input`（capability 判定と host からの読み取り）の後にあるので、その直前では
    拒否と host error の経路で課金されない。host call attempt は `resolve_input` より前に置く（tree は `src/builtin.rs`、
    VM は `src/vm.rs` の `input` の分岐。下の `env`・`now`・`exit` と同じ扱い。レビューの指摘で直した）。
  - `env`・`now`・`exit`・登録 host function（回数の counter を今は数えていないもの）: capability 判定より前
    （§4.1「許可・拒否・host error のいずれでも課金」と §6.1「capability 判定前に `host_calls += 1`」による）。
    登録 host function では、引数を評価した後、`resolve_host_call` などの grant 検査より前に置く。
  host-call の回数・byte を数えない逸脱一覧の 2 行は fuel とは別の counter の逸脱なので、F-2c では残す。規模は約 50 行
  増えて §14.1 に収まる。採らなかった案: B（filesystem builtin と登録 host function だけ）は stdio と clock・env・process を
  数えないまま版 `2` を固定して §2・§6.1 と食い違い、直すには版をもう一度上げることになる（原則 3・9）。C（filesystem
  builtin だけ）は登録 host function の host 呼び出しが fuel に現れず資源会計が過小になり、マニフェストに反しうる（原則 3）。
- **Q2 = A（登録 host function の呼び出しは invocation 5 と host call attempt 10 の両方、計 15 を課金する）**: 上の
  「F-2 実装スライス」小節の F2-AT-01b は filesystem builtin の 1 文の内訳を「host call 10 + builtin invocation 5 + …」と
  しており、host へ出る builtin は既に両方を払う。登録 host function も同じ形にすると、同じ形の呼び出し式の費用が callee の
  種類で変わらない（原則 5）。§4.1 の invocation の行の備考（user function、lambda、core builtin、callback）は登録 host
  function を挙げていないが、**script の呼び出し式として呼ぶものは invocation に数える**と読み、登録 host function を含める。
  invocation の位置は今の `ChargeKind::HostCall` の位置（`src/eval.rs`、callee・引数の評価より前）のままで、host call attempt
  は Q1 の位置に置く（原則 8）。[Capability仕様](capability-model.md) §11.2 の `HostCost`（grant 後・callback 前の fuel）は
  この 15 とは別のもので、同仕様の逸脱一覧のとおり F-2c では扱わない。採らなかった案: B（host call attempt 10 だけ）は
  同じ呼び出し式でも callee が filesystem builtin なら 15、登録 host function なら 10 になって規則が 2 つになり、引数評価前の
  今の課金点も消える（原則 5）。C（invocation 5 だけ）は §4.1 の host call attempt を登録 host function に課金せず、Q1 の C と
  同じくマニフェストに反しうる（原則 3）。
- **Q3 = A（実行した分だけを前順で数える）**: 両 engine が次の規則に従う。
  1. statement: `Stmt` ノード 1 つを実行し始めるとき 1（`FnDef`・`Import`・`Break`・`Continue`・`TryCatch` を含む。
     ブロックは数えない）。
  2. expression: `Expr` ノード 1 つを評価し始めるとき 1（前順）。呼び出し式の callee が名前（`Expr::Ident`）のときは callee を
     別の式に数えない（F2-AT-01b の内訳「call 式の expression 1 + 引数の expression 1」）。f-string は `FStr` 1 と式のパートごとに
     1（リテラルのパートは数えない）。lambda は `Lambda` 1 で、本体は呼ばれたときに数える。
  3. operation: `BinOp`（算術・比較・`and` / `or`）・`UnaryOp`・`Index` は operand を評価した後、演算の直前に 1。`and` / `or` は
     左を評価した後、右を評価するかを決める前に 1（右を評価しなくても 1）。assignment は `Let`・`Assign`・`IndexAssign` で値
     （と index）を評価した後、格納の直前に 1。`IndexAssign` に index operation を別に数えない。`for` の変数と `catch` の変数への
     束縛は数えない。operand の評価で失敗した演算には operation を課金しない。
  4. invocation 5: 今の `UserCall`・`HostCall` の課金と同じ位置（callee と引数の評価より前）。core builtin も同じ位置。callback は
     今の `BuiltinCallback` の位置（`Vm::call_fn_value`・`callback_precheck`、Q5 = A）。
  5. loop iteration 2: body に入る直前（`while` は condition が真と決まった後、`for` は次の要素があると決まった後）。最後の
     condition 偽・要素なしでは課金しない。`break` で抜ける反復も 2 を払う。`continue` 文は規則 1 の statement 1 だけを払い、loop iteration は
     課金せず、次の反復の開始で課金する（F-1 の二重課金回避を保つ）。VM は `Charge(LoopIteration)` を back-edge の `Loop` の直前から body の先頭へ移す。`for` の
     反復ごとの iterable の課金は無い（iterable 式はループの前に 1 回）。
  §4.1 の「statement へ入る」「expression へ入る」「loop iteration 開始」と、上の小節の「F-1 の back-edge 1 課金を iteration
  開始 2 へ置き換える（課金のタイミングと値の両方が変わる）」「1 反復につき 2」に合う。上限 N − 1 で止まる位置が AST の評価順
  から一意に決まるので、F2c-AT-03 の両 engine の stdout の一致を規則から説明でき、各反復に 2 以上の課金が残るので F2c-AT-05
  とも食い違わない（原則 5・6・9）。採らなかった案: B（operation を expression の入口でまとめて課金し、loop iteration は F-2b と
  同じ back-edge に置く）は VM の `Charge` を動かさずに済む（原則 8）が、`break` で抜けた反復に 2 が課金されず「1 反復につき 2」と
  食い違い、F2c-AT-01 の反復数差の手計算が `break` の有無で変わる。operand の評価で失敗した演算にも operation を課金して
  「実行した分だけ」にならない（原則 5）。

**判断の記録**（F-2c の実装 PR #485 のレビュー 80844b3 の S1。判断役が選択（PR #485）、Q1=A）:

- **Q1 = A（実装と食い違う他の文書の記述を、この実装 PR で事実に合わせる）**: 対象はレビューが挙げた箇所だけで、
  [言語仕様](language-spec.md)「実行安全性」の段落と「ステップ予算」の数え方・既定値、`README.ja.md` の既定値、
  [Capability仕様](capability-model.md) の逸脱一覧の `HostCost` の行（「`HostCost` が課金に使われない」という逸脱の
  中身は変えず、今の課金（invocation 5 と host call attempt 10）の記述だけを合わせる）。言語仕様は現行実装から
  観測できる規範仕様で、実装との差は逸脱一覧にだけ書く。直さずにマージすると、版 2・20,000,000 の実装に対して
  既定 1,000,000・「ループ反復 + 関数呼び出しの合計回数」の記述が逸脱一覧にも無いまま main に入る（[マニフェスト](manifesto.md)
  原則 5・9）。正しい値と数え方は §3.1・§4.1 と上の Q1〜Q3 で決まっており新しい判断は要らず、文書 3 ファイルの
  数行で済む（原則 8）。言語仕様の既定値は §3.1 を指し、現在の値を括弧で添える形にした。採らなかった案: B（この PR は
  変えず、ずれの修正に回す）は、ずれと分かっているものをマージし、次の整合点検と別の PR まで文書が実装と違うままになる。

**判断の記録**（設計 PR #470 の判断の候補。判断役が選択（PR #470）、Q1〜Q5=A）:

- **Q1 = A（3 つに割る。F-2a → F-2b → F-2c）**: 観測を変えない土台（F-2a・F-2b）を先に入れ、課金表の移行・版 1→2・
  既定 `total_fuel` を F-2c の 1 本にまとめる。F-2b は既存の fuel 期待値が無改変で緑であることで確かめられ、tree と VM の
  課金が食い違う中間状態を main に出さない（[マニフェスト](manifesto.md) 原則 9・5）。版の bump と既定 `total_fuel` を同一
  PR で行う「F-2 実装スライス」の制約を F-2c で守れ、3 本とも §14.1 に収まる。採らなかった案: B（2 つ）は F-2bc が
  `src/` 900〜1100 行の見込みで §14.1 を超えうるうえ、観測不変の置き換えと観測を変える移行が混ざる。C（4 つ）は版の
  bump と既定値の測定が 2 回になり、課金表が半分だけ移行した版 2 が main に残る（原則 8）。
- **Q2 = A（F-2c の受入基準を 5 個にまとめる）**: 旧 F2-AT-01..08・01b はすべて F2c-AT-01..05 のどれかに対応し
  （上の F-2c の各項目に旧 ID を書いた）、確かめる中身を減らさずに §14.1 の 5 項目に収まる（原則 9）。採らなかった案:
  B（9 個のまま）は §14.1 と documentation-guide「ready の条件」4 を満たさない。
- **Q3 = A（config error の variant を 2 つに分ける）**: `UnsupportedHeapAccountingRevision(u32)` /
  `UnsupportedFuelAccountingRevision(u32)`。公開型を増やさず `match` だけで区別でき、既存の利用箇所が少ない（原則 8）。
  既存 variant を消すのは alpha の後方互換無保証の範囲。採らなかった案: B（`{ kind: AccountingKind, revision }`）は
  公開 enum を 1 つ足し既存 variant の形も変える分、公開面が広がる。§3.1 に反映した。
- **Q4 = A（audit の `schema_version` を 1 → 2 に上げる）**: [決定性・監査仕様](determinism-and-audit.md) §7.1 は field 名・型・
  意味を schema version として固定し、§9.2 は「unknown schema field を末尾へ追加せず、schema version を上げる」とする。
  `ExecutionStarted` に top-level の field を足すのは固定の変更なので、版で区別できるようにする（原則 7・5。PR #415 の
  Q2 の決定記録と同じ向き）。`AuditEnvelope` は `schema_version: 1` で既に出ている（`src/embedding.rs`）。採らなかった案:
  B（v1 をその場で改める）は同じ版で field の並びが違う記録が出て読み手が区別できず、マニフェストに反しうる（原則 7・5）。
  決定性・監査仕様 §7.1・§7.2・§9.2 に反映した。
- **Q5 = A（VM の builtin callback の課金は `Charge` にせず `FuelSchedule` を直接呼ぶ）**: 判断役が選択（PR #470）。
  レビュー（dfe9e7e）で、F-2b の範囲の「`call_fn_value` に置いた `count_step` を外して、compiler が同じ位置に `Charge` を
  挿入する」は実装できないと分かった。callback は builtin（Rust 側）から呼ばれるので、compiler が `Charge` を置ける
  bytecode 上の点が無い。`Vm::call_fn_value` は `count_step` → 深度検査 → callable 検査 → arity 検査の順で進み、tree の
  `src/builtin.rs` の callback 前処理も同じ順である。A は課金の位置・値・line と深度検査との順序を今のまま保つので、
  F2b-AT-01 の観測不変を既存のテストが無改変で緑であることで確かめられる（原則 5・9）。課金値は tree と同じ共有
  `FuelSchedule` から取るので、§4.1 の「tree evaluator は同じ共有 `FuelSchedule` API を呼ぶ」「VM `Charge` dispatch = 0」
  と食い違わない。F-1 小節の (F3)（`Vm::call_fn_value` で深度検査より前に課金）もそのまま残る。F2b-AT-02（ループ反復・
  呼び出しの位置の `Charge`）は変えない。文言はこの PR で F-2b の範囲を直した。採らなかった案: B（呼ばれる関数の入口に
  callback 用の `Charge` を出す）は、課金が深度検査・callable 検査・arity 検査の後に移る。深度超過や callable でない値を
  渡したときの fuel と、fuel 上限と深度上限が同時に効くときにどちらの error になるかが tree と食い違いうるので、
  マニフェストに反しうる（原則 5）。`PrepareCall` 経由の呼び出しと区別する仕組みも増える（原則 8）。C（文言を F-2b を
  ready にする回に回す）は、実装できない文言を正本に残し、その回で同じ判断をやり直すことになる（原則 9）。

#### fuel-bulk-charge の sub-slice 分割（fuel-bulk-charge-a / -b / -c）

> 状態: **未実装**（設計のみ。2026-11-23 の設計 PR #501 で割り方を書いた。割り方と
> fuel-bulk-charge-a の課金の規則は判断役が選択（PR #501、Q1・Q2=A）。判断の記録は fuel-bulk-charge-a 小節の後ろ）。
> 各 sub-slice の進捗は [`slices.toml`](slices.toml) の `fuel-bulk-charge-a` / `-b` / `-c` を正とする。
> `slices.toml` の `fuel-bulk-charge` は sub-slice のエントリに置き換えた（元の id は残さない。「fuel-bulk-charge が
> done」は a・b・c がともに done を意味する）。上の小節で `fuel-bulk-charge` と書いた延期先は a〜c 全体を指す。

`fuel-bulk-charge` の範囲は、冒頭の未実装範囲の §4.1 の行のとおり、§4.1 の課金表のうち版 `2`（F-2c）で課金して
いない 3 つの行である。(1) collection element を走査・copy・生成する 1 / element のうち、比較・表示・`sort`・
`join` / `contains`・深度の読み直し以外（`map` / `filter` と、要素を作る・複製する builtin と COW の複製）、
(2) UTF-8 payload の scan・copy・encode/decode の `ceil(bytes / 64)`（string・source・I/O・host payload）、
(3) compile・import link 中の AST node 生成の 1 / node。

**§14.1 に収まらない理由**（main 87166f4 で確かめた）:

- 触る仕組みが 3 つある。(1) は builtin の境界と値の COW（`src/builtin.rs` の `builtin_collection` と式 frame の
  段階実行、`src/vm.rs` の `exec_builtin` の `map` / `filter` / `each`、`src/builtin_core.rs` の `dispatch` が呼ぶ
  `range` / `keys` / `values` / `slice` / `reverse` / `split`、`src/value.rs` の `detach_list` / `detach_dict`）。
  (2) は budget の byte の課金（`src/budget.rs` の `charge_string` / `charge_source` / `charge_input` /
  `charge_output` / `charge_host_call_request` / `charge_host_response_bytes` と、それを呼ばない scan だけの
  string builtin、host function の引数・結果の変換）。(3) は compile と link（`src/parser.rs`・`src/module.rs`・
  `src/embedding.rs` の `Engine::link`。今の fuel は execution の台帳だけにあり、compile・link の fuel の払い手が
  決まっていない）。
- 受入基準は、仕組みごとに課金点・値・tree/VM の一致・境界・版と既定 `total_fuel` を確かめると 10 個を超える。
- 規模: (1) 約 300〜450 行、(2) 約 400〜600 行、(3) 約 200〜350 行の見込みで、合わせて §14.1 の 1000 行を超える。

**割り方（判断 Q1 = A）**: 仕組みごとに 3 本へ割り、a（per-element）→ b（UTF-8 payload）→
c（AST node）の直列にする。各 sub-slice は課金点を足す同じ PR で `fuel_accounting_revision` を 1 つ上げ、既定
`total_fuel` を代表 script 集合（上の「F-2 実装スライス」小節）で測り直す（a で 2 → 3、b で 3 → 4、c で 4 → 5）。
版の bump と既定 `total_fuel` の更新を同じ PR で行う「F-2 実装スライス」の「スライス分割の指針」の制約は各 sub-slice で
守る。順は §4.1 の表と本スライスの元の title の並びに合わせ、すでに builtin の per-element 課金と chunk の仕組み
（fuel-bulk-chunk-yield）がある (1) を先にする。b・c の範囲の細部（scan だけの builtin の扱い、compile・link の fuel の
払い手と上限）は、それぞれを ready にする設計 PR で決める。

##### fuel-bulk-charge-a 実装スライス（`map` / `filter` / `each` と要素を作る・複製する操作の per-element fuel、版 2 → 3）

- **範囲**: §4.1 の「collection element を走査・copy・生成 1 / element」を、次の操作に両 engine の同じ論理位置・同じ値・
  同じ line で課金する（規則は判断 Q2 = A）。課金は `ChargeKind` に per-element の種別
  （例: `Element`、`FuelSchedule::cost` は 1）を足して `FuelSchedule` から取る。bytecode には出さず、builtin・値の
  操作（Rust 側）が直接課金する（`ChargeKind::allowed_in_bytecode` は偽。host call attempt と同じ扱い）。
  - `map` / `filter` / `each`: 第 1 引数の List の要素 1 つを callback へ渡す直前に 1（走査）。callback の invocation 5
    （F-2c）とは別に払う。`map` の結果の要素と `filter` が残す要素の追加は数えない（同じ要素の走査と生成を 2 回数えない）。
    tree は同期経路（`src/builtin.rs` の `builtin_collection`）と式 frame の段階実行（tree-expr-continuation-e4）の両方、
    VM は `src/vm.rs` の `exec_builtin` で、同じ順に課金する。
  - 要素を作る・複製する builtin（`range` / `keys` / `values` / List の `slice` / List の `reverse` / `split`）: 結果の要素数 n を
    1 回の課金で払う。順は arity・型の検査 → `max_collection_elements` の検査 → fuel n → 結果の確保。n が引数から
    決まるもの（`range` / `keys` / `values` / `slice` / `reverse`）は `dispatch` の前に、`split` は区切りの走査
    （UTF-8 の scan で b の範囲）の後・結果の List を作る前に払う。Str の `slice` / `reverse` は要素でなく UTF-8 の
    copy なので b の範囲。
  - COW の複製: `Value::detach_list` / `detach_dict`（`src/value.rs`）が backing を複製するときは常に、複製する
    要素（entry）数を複製の前に 1 回で払う（`push`・`pop`・index 代入が値を書き換えるとき。共有中の backing と、
    一意所有でも untracked（`id == 0`）の backing の両方。判断 Q3 = A）。複製しない値（一意所有かつ tracked で、
    in place で書き換える）は 0。List / Dict の深度の読み直し（§4.1、版 `1` から）は今の位置と値のまま、その後に複製を払う。
  - `for` の Dict・Str の反復列の生成（`Value::new_iter_str_list`）: 作る要素数を、要素数の検査の後・backing の確保の前に
    1 回で払う。List の反復列は共有するので 0（fix-for-iter-snapshot-charge）。
  - 版: `fuel_accounting_revision` を 2 → 3 にし（受理する版を `3` だけにする）、`BudgetConfig::standard` を `3` に
    する。既定 `total_fuel` は代表 script 集合を版 `3` で測り、通る最小の切りの良い値にする（今の 20,000,000 で
    通るなら変えない）。
- **範囲外**:
  - 既に per-element を課金している比較・表示・`sort`・`join` / `contains`・深度の読み直し（値も位置も変えない）。
  - UTF-8 payload（string builtin・文字列の連結・f-string・source・I/O・host payload）と serialize（host function の
    引数・結果の変換、監査の値）は fuel-bulk-charge-b。AST node は fuel-bulk-charge-c。
  - List / Dict リテラルの構築（要素は式として F-2c で課金済み）、`len` / `has_key` など要素を走査しない builtin。
  - 1 回の課金 n が slice の残量を超える場合の yield。tree の poll 経路は yield 可能点でだけ slice を確かめるので、
    1 回分は §4.2 の超過（`max_collection_elements` で有界）として扱う。chunk 境界の yield の追加は
    fuel-bulk-chunk-yield の延期（冒頭の未実装範囲）のまま。VM の slice yield（Slice 6）。
- **受入基準**:
  - **FBCa-AT-01**: `map` / `filter` / `each` で、要素数だけが 1 違う 2 本の script の「成功する最小の上限 N」の差が
    1 + callback 1 回分（invocation 5 と本体の課金）で、両 engine で一致する。tree は同期経路と poll 経路（式 frame）の
    両方で同じ N になる（`tests/differential.rs`）。
  - **FBCa-AT-02**: `range` / `keys` / `values` / List の `slice` / List の `reverse` / `split` で、結果の要素数だけが k 違う
    2 本の N の差が k で、両 engine で一致する（`tests/differential.rs`）。
  - **FBCa-AT-03**: 共有中の List / Dict への `push`・`pop`・index 代入と、Dict・Str の `for` で、複製・生成する要素数
    だけが k 違う 2 本の N の差が k で、複製しない値（一意所有かつ tracked）では差が 0 になり、両 engine で一致する。
    `range` の結果・List / Dict リテラルなどへの最初の `push` も両 engine の N で比べ、tree と VM で複製の有無
    （`id == 0` かどうか）が揃っていることを確かめる。揃わなければ実装を止めて報告する（判断 Q3 = A）。
  - **FBCa-AT-04**: FBCa-AT-01〜03 の各 script で N は両 engine とも成功、N − 1 は両 engine とも fuel の上限で失敗し、
    stdout・stderr（line・trace を含む）・exit code が一致する。`max_collection_elements` と fuel の両方を超える
    `range` は collection の上限の error になる（検査の順）。
  - **FBCa-AT-05**: `BudgetConfig::standard` の `fuel_accounting_revision` は `3` で、`2` は execution 作成前に
    `UnsupportedFuelAccountingRevision(2)` で拒否される。既定 `total_fuel` で代表 script 集合が両 engine で成功し、
    各 script の消費 fuel を実装 PR 本文に記録する。fuel の期待値を持つ既存テストを新しい課金へ更新して両 engine で緑で、
    watchdog の停止性ケースは fuel 上限が先に来る。`language_revision` は変わらない。
- **文書**（実装 PR）: §3.1 の表と本文の現在版（`3` と per-element の課金）、[次期意味論・実装決定](semantic-decisions.md)
  §17.7.3 の fuel の論理課金点、[言語仕様](language-spec.md) の「ステップ予算」の数え方、`src/budget.rs` の `ChargeKind`・
  `FuelSchedule` の doc を合わせる。冒頭の未実装範囲の §4.1 の行は、per-element の部分を消して b・c の範囲に絞る。
  未実装範囲の bulk builtin の行の (1) から、本スライスで per-element を課金した builtin を外す。
- **想定の変更規模**: `src/` 約 300〜450 行（`ChargeKind`・`FuelSchedule`・版と既定値 約 40、`map` / `filter` / `each` の
  tree 2 経路と VM 約 80、要素数の課金の共有 helper と tree・VM の `dispatch` 境界 約 120、COW の複製と反復列 約 40、
  doc 約 30）、触る仕組みは fuel の課金点 1 つ（F-2c と同じ数え方）、受入基準 5。1000 行を超える見込みになったら、
  実装に入る前に止めて報告する（§14.1）。

**設計時の注記**（main 87166f4 で確かめた。実装で読み違えやすい点）:

- 今の per-element の課金は `budget.charge_fuel(1, phase)` などの直接呼び（`src/builtin_core.rs` の `bulk_step` の
  `SortScan`、`src/value.rs` の比較・深度の読み直し）で、`FuelSchedule` を通らない。本スライスは足す課金だけを
  `FuelSchedule` から取り、既存の直接呼びは変えない（値も位置も同じ）。
- `dispatch`（`src/builtin_core.rs`）は budget を受け取らない。要素数の課金は tree（`src/builtin.rs` の
  `apply_pure_core_builtin`）と VM（`src/vm.rs` の `exec_builtin`）の境界で、同じ共有 helper が引数から数えた n を払う。
- `detach_*` は `id.0 != 0 && strong == 1 && weak == 0` のときだけ in place で書き換え、それ以外（共有中、または
  untracked の `id == 0`）は複製する。builtin の結果は tree（`src/builtin.rs`）・VM（`src/vm.rs` の `exec_builtin`）とも
  `BudgetLedger::track_result`（`src/budget.rs`）で tracked に包み直され、VM の List / Dict リテラルの定数
  （`src/compiler.rs` の `Tracked::constant`）も `LoadConst` で `track_result` を通り、tree のリテラルは `new_list` で
  初めから tracked である。したがって読んだ範囲では、`range` / `keys` / `split` の結果やリテラルを一意所有のまま
  書き換えても `id == 0` のまま `detach_*` に届かず、複製は 0 になる見込みである（判断 Q3 の判断役のコメントで確かめ、
  設計役も main 87166f4 で読んで確かめた事実）。`id == 0` の backing が書き換えに届く経路が残っていれば、そこでも
  複製の要素数を払う。課金点は `detach_*` の複製の枝 1 か所で、同じ枝の §5.2 COW の heap（`Tracked::new`）と揃える。
- 式 frame の段階実行（e4）の `map` / `filter` / `each` は yield を跨ぐので、要素の課金は「次の要素を callback へ渡す」
  位置で 1 回だけ行い、resume で同じ要素を 2 回課金しない。

**判断の記録**（設計 PR #501 の判断の候補。判断役が選択（PR #501）、Q1〜Q3=A）:

- **Q1 = A（仕組みごとに a → b → c の直列に割り、各 sub-slice が課金点を足す同じ PR で版を 1 つ上げ、既定 `total_fuel` を
  測り直す）**: §3.1 は「課金表を変える変更（charge point の追加・課金値の変更）はこの値を 1 つ上げ」とし、各 PR がそのとおりに
  なる。「F-2 実装スライス」の「スライス分割の指針」（版の bump と既定 `total_fuel` の更新は同一 PR）も a・b・c のそれぞれで
  守れる。どの版でも課金点と値が揃うので、各 PR が「成功する最小の上限 N」の差を両 engine で確かめられる（[マニフェスト](manifesto.md)
  原則 5・9、優先順位の表「再現可能な検証」）。版 `2` 自体が §4.1 の一部だけを課金する版として未実装範囲に記録されており、
  版 `3`・`4` も同じ扱いで説明できる。旧版の拒否が 3 回起きるのは alpha の後方互換無保証（マニフェスト「目指さないもの」）の範囲。
  採らなかった案: B（a〜c は値 0 の課金点を足し、4 本目の d で値を入れて版を 1 回だけ上げる）は、値 0 の課金点が fuel に現れず、
  a〜c の PR では数えた量を test 用の hook でしか確かめられない（原則 9）。charge point を足しながら版を上げないのは §3.1 の
  文言とも合いにくい。PR #470 の Q1 = A は観測を変えない置き換え（既存の期待値が無改変で緑）を先に入れる形で、課金点そのものを
  足す今回とは事情が違い、3 つの仕組みの値を d の 1 本で一度に有効にすると期待値の変化の原因を切り分けにくい。C（割らない）は
  loop-runbook §14.1 に収まらず、documentation-guide「ready の条件」4 を満たさない。
- **Q2 = A（`map` / `filter` / `each` は要素を callback へ渡す直前に 1、要素を作る・複製する builtin と COW の複製・`for` の
  Dict・Str の反復列は要素数 n を確保の前に 1 回で払う）**: §4.1 の「collection element を走査・copy・生成 1 / element」を、
  同じ要素を 2 回数えずに全部の経路へ同じ規則で当てられ、要素数に比例する仕事が版 `3` で fuel に現れる（原則 3）。確保・複製の
  前に払うので、上限を超える仕事を始めてから止まることがない（原則 1。§4.1 の深度の読み直しの行「値を変える前（COW の複製の前）に
  課金する」・§5.3「確保する前に確かめる」と同じ向き）。両 engine の共有 helper で同じ位置・値になる（原則 5）。
  - **前提の読み**: `max_collection_elements` の検査 → fuel n の順は、別々の検査を順に行うもので、§7.2 の「同一 atomic
    reservation」の複数超過の優先順位（Fuel が先頭）の対象ではない。したがって `max_collection_elements` と fuel の両方を
    超える `range` などは collection の上限の error になり（FBCa-AT-04）、§7.2 と食い違わない。この読みで選んだ。
  - n を 1 回で払う間に chunk ごとの cancel / deadline の確認（§4.1）が入らない点は、既存の未実装範囲（fuel-bulk-chunk-yield の
    残り、`max_collection_elements` で有界）のままで、この選択で新しく増える逸脱ではない。
  採らなかった案: B（`map` / `filter` / `each` だけに課金）は、`range` / `keys` / `values` / COW の複製が fuel に現れないまま
  版 `3` を固定することになり、マニフェストに反しうる（原則 3）。C（走査と生成を別に数える）は、同じ要素の課金が経路で 1〜2 と
  変わり、`range`（生成だけ）との釣り合いの説明が増える（原則 5・8）。callback の invocation 5 が要素ごとに既にかかるので、
  結果への追加を別に数えなくても仕事は fuel に現れる。

- **Q3 = A（COW の複製は、複製が起きるときは常に複製する要素（entry）数を複製の前に払う。`id == 0` の backing も含む）**:
  判断役が選択（PR #501）。レビュー（982adf5）の指摘 1 で、`detach_*` が共有中だけでなく一意所有の untracked（`id == 0`）の
  backing も最初の書き換えで複製するのに、小節が「共有していない値は複製しないので 0」としていた食い違いから作った候補。
  §4.1 の「collection element を走査・copy・生成 1 / element」は copy を誰の backing かで分けておらず、起きた複製を例外なく
  fuel に出せる（原則 3）。課金点は `detach_list` / `detach_dict` の複製の枝 1 か所で済み、同じ枝が §5.2 COW の heap
  （`Tracked::new`）を既に課金しているので、fuel と heap が「複製した」という同じ事実に揃う（原則 8）。tree と VM で
  `id == 0` かどうかが食い違う場合は FBCa-AT-03 の N の比較で見つかり、揃わなければ実装を止める条件を付けたので、engine 差を
  版 `3` に固定しない（原則 5・9、優先順位の表「一貫した意味論」「再現可能な検証」）。builtin の結果とリテラルは
  `track_result` を通るため、読んだ範囲では一意所有の書き換えで `id == 0` の複製は起きない見込みで（上の設計時の注記）、
  A の規則と FBCa-AT-03 の確かめはこの事実でもそのまま成り立つ。採らなかった案: B（共有中の複製だけを払い、一意所有の
  untracked の複製は 0）は、複製という同じ仕事を所有の状態で課金したりしなかったりする分岐が `detach_*` に増え、heap は課金
  するのに fuel は 0 という食い違いが残る（原則 8）。`id == 0` で要素を持つ backing が書き換えに届く経路があれば、要素数に
  比例する複製が fuel に現れない（原則 3 に反しうる）。

**実装で止まった後の判断の記録**（[issue #502](https://github.com/kamonabe1927/Tsumugi/issues/502)、判断役が選択（issue #502、Q1=A）。2026-11-24 の設計 PR で反映）:

- 実装役が FBCa-AT-03 の確かめで、VM の `pop(<識別子>)` が pop のたびに backing を複製すること（tree は複製しない）と、`for` の中の Dict への
  index 代入で Dict の複製の回数が tree と VM で違うことを見つけ、上の FBCa-AT-03 の条件（判断 Q3 = A）に従って PR を出さずに止めた。
- **Q1 = A（先に複製の有無を tree と VM で揃える修正スライスを足し、本スライスはその後に実装する）**: 食い違いの元は課金の規則ではなく
  engine 差そのもので、課金を入れる前の main でも `pop` の fuel が tree 28・VM 38 と食い違っている。直さずに版 `3` を固定すると、資源消費が
  backend ごとに変わる状態を版に焼き込む（[マニフェスト](manifesto.md) 原則 5、優先順位の表「一貫した意味論 > backend 固有の最適化」）。
  原因の側を直すので、判断 Q3 = A の規則（複製するときは常に払う）と §4.1 の「copy 1 / element」を変えずに FBCa-AT-03 を満たせる（原則 3）。
  VM の `pop` の毎回 O(n) の複製は最悪時の負荷の問題でもあり、揃えると同時に直る（原則 1）。上の Q3 = A の「揃わなければ実装を止める」とも
  一貫する。修正を別スライスにするので、複製の有無の一致だけを先に両 engine で確かめられる（原則 8・9）。採らなかった案: B（COW の複製を
  本スライスでは課金しない）は、要素数に比例する複製が版 `3` でも fuel に現れず原則 3 に反しうる。PR #501 の Q2・Q3 の決定とも食い違う。
  C（tree の `pop` も複製する側へ寄せる）は仕事と heap の最悪値を増やす向きに揃えることになり原則 1 に反しうる。tree の挙動を変える範囲も広い（原則 8）。
- 反映: 修正スライス `fix-cow-copy-parity`（§14 の小節）を足し、本スライスの `depends_on` に加えた。`depends_on` が done でなくなったので、
  `slices.toml` の本スライスは `ready` から `todo` に戻した（documentation-guide「ready の条件」3）。範囲・範囲外・受入基準・想定の変更規模は
  変えない。`fix-cow-copy-parity` が done になった後、本スライスを `ready` に戻す設計 PR を出す。実装役のブランチ `feat/fuel-bulk-charge-a` の
  ローカルの作業（push していない）は、再開するときの土台にしてよい。

**`ready` に戻す設計 PR の確かめ**（2026-11-24。`fix-cow-copy-parity` が done（実装 PR #508）になった後の main 6f9e556 で確かめた。範囲・範囲外・受入基準・
想定の変更規模は変えない。判断の候補は無い）:

- `fix-cow-copy-parity` で、VM の `pop(<識別子>)` は `PopUpdate` の代わりに `OpCode::PopBinding(MutationTarget)`（`src/vm.rs` の `pop_binding`）で
  binding の格納先の上で `Value::list_pop_tracked` を呼ぶようになり、tree の `budget_list_pop` と同じく一意所有で tracked の backing を複製しない。
  tree の For frame は Dict・Str の反復元（`_collection`）を持たなくなり、VM の `ToIterList` と同じく反復列を作った時点で反復元を手放す。
  issue #502 で見つかった 2 つの食い違い（FBCa-AT-03 の「揃わなければ止める」条件に当たったもの）は、`tests/differential.rs` の CCP-AT-01・03 で
  `committed.fuel` の一致を確かめ済みである。したがって FBCa-AT-03 の条件は、この 2 経路について満たされる前提で実装に入れる。ほかの経路で
  tree と VM の複製の有無が食い違えば、従来どおり FBCa-AT-03 の条件で止める。
- 上の「設計時の注記」（main 87166f4）は main 6f9e556 でも成り立つ。`fix-cow-copy-parity` の `src/` の差分は `pop` の lowering・VM の命令・
  tree の For frame だけで、次は変わっていない: `ChargeKind`（`Statement`〜`HostCallAttempt` の 6 種）と `FuelSchedule`・`FUEL_ACCOUNTING_REVISION`
  （`2`）（`src/budget.rs`）、`Value::detach_list` / `detach_dict` の in place の条件（`id.0 != 0 && strong == 1 && weak == 0`）と複製の枝
  （`src/value.rs`）、`Value::new_iter_str_list`（要素数の検査 → 各要素 → backing の確保。tree の `materialize_for_items` と VM の `ToIterList` の
  両方が呼ぶ）、`dispatch`（budget を受け取らない）と `apply_pure_core_builtin`・`builtin_collection`（`src/builtin.rs`）、VM の `exec_builtin` の
  `map` / `filter` / `each`、`BudgetLedger::track_result`。
- COW の複製の課金点は、範囲に書いたとおり `detach_list` / `detach_dict` の複製の枝 1 か所である。`src/builtin_core.rs` の
  `builtin_pop_update`（backing を複製して末尾を除く）は `fix-cow-copy-parity` 以降どこからも呼ばれていない（`PopUpdate` が無くなったため）ので、
  そこには課金しない。

**2 回目に実装で止まった後の判断の記録**（[issue #510](https://github.com/kamonabe1927/Tsumugi/issues/510)、判断役が選択（issue #510、Q1=A）。2026-11-24 の設計 PR で反映）:

- 実装役が FBCa-AT-03 の確かめで、VM の upvalue（`BindingStorage::Cell`）経由の `push`・`pop`・index 代入が一意所有のはずの List を複製すること
  （tree は複製しない）を見つけ、上の FBCa-AT-03 の条件（判断 Q3 = A）と「`ready` に戻す設計 PR の確かめ」の「ほかの経路で食い違えば止める」に
  従って PR を出さずに止めた（`tests/differential.rs` の `ccp_at_01_pop_fuel_parity` の `pop upvalue n=10 x1` が tree 60・VM 70）。
- **Q1 = A（`fix-cow-copy-parity` と同じ形の修正スライスを足し、VM の upvalue・捕捉 local の書き換えが一意所有の backing を複製しないように
  直してから、本スライスを実装する）**: 食い違いの元は課金の規則ではなく、VM が cell 経由の書き換えで一意所有の backing を複製するという
  engine 差そのものである。直さずに版 `3` を固定すると、資源消費が backend ごとに変わる状態を課金表の版に焼き込む（[マニフェスト](manifesto.md)
  原則 5、優先順位の表「一貫した意味論 > backend 固有の最適化」、§2 の不変条件 5）。原因の側を直すので、判断 Q3 = A（複製が起きるときは常に払う）と
  §4.1 の「copy 1 / element」を変えずに FBCa-AT-03 を満たせる（原則 3）。VM の O(n) の複製は最悪時の負荷でもあり、揃えると同時に減る（原則 1、
  表「制御可能な最悪時負荷」）。修正を別スライスにすれば、複製の有無の一致だけを先に両 engine で確かめられる（原則 8・9）。前提として、issue の
  「原因の読み」は未確認だったので、修正スライスの設計で main で確かめる（確かめた結果 A の形で直せないと分かれば、新しい判断の候補として出し直す）。
  採らなかった案: B（COW の複製を本スライスでは課金しない）は、要素数に比例する複製が版 `3` でも fuel に現れず原則 3 に反しうる。PR #501 の
  Q2・Q3 = A とも食い違い、engine 差も残る。C（tree も upvalue の書き換えで複製する側へ寄せる）は、意味論上の必要が無い O(n) の仕事と heap を
  両 engine に足す向きに揃えることになり原則 1 に反しうる。`fix-cow-copy-parity` が揃えた向き（複製しない）とも逆で、tree を変える範囲も広い（原則 8）。
- 反映: 修正スライス `fix-cow-copy-parity-upvalue`（§14 の小節。原因は main 2b8e7fa で確かめ、A の形で直せることも確かめた）を足し、本スライスの
  `depends_on` に加えた。`depends_on` が done でなくなったので、`slices.toml` の本スライスは `ready` から `todo` に戻した（documentation-guide
  「ready の条件」3）。範囲・範囲外・受入基準・想定の変更規模は変えない。`fix-cow-copy-parity-upvalue` が done になった後、本スライスを `ready` に
  戻す設計 PR を出す。実装役のブランチ `feat/fuel-bulk-charge-a`（main 2b8e7fa から 1 commit、WIP）は、再開するときの土台にしてよい。

**2 回目の `ready` に戻す設計 PR の確かめ**（2026-11-24。`fix-cow-copy-parity-upvalue` が done（実装 PR #512）になった後の main 65437cd で確かめた。
範囲・範囲外・受入基準・想定の変更規模は変えない。判断の候補は無い）:

- `fix-cow-copy-parity-upvalue` で、VM の `ensure_local_cell`（`src/vm.rs`）は stack slot の値を複製せずに cell へ移し（slot には `Value::Null` を置き、
  移す前に `checkpoint_stack_slot(at)` で REPL の journal に元の値を記録する）、cell 経由の `push`・`pop`・index 代入が一意所有の backing を複製しなくなった。
  issue #510 で見つかった食い違い（`ccp_at_01_pop_fuel_parity` の `pop upvalue n=10 x1` が tree 60・VM 70）と、upvalue・捕捉 local・top-level の 3 つの形の
  `push`・`pop`・List / Dict の index 代入は、`tests/scaling.rs` の CCU-AT-01（複製の有無）と `tests/differential.rs` の CCU-AT-02（`committed.fuel` と
  N / N − 1 の境界・stdout・stderr・exit code の一致）で確かめ済みである。したがって FBCa-AT-03 の条件は、issue #502・#510 で見つかった経路について
  満たされる前提で実装に入れる。ほかの経路で tree と VM の複製の有無が食い違えば、従来どおり FBCa-AT-03 の条件（判断 Q3 = A）で止める。
- REPL・埋め込み API の transaction の journal が元の値の参照を握ることで起きる最初の書き換えの複製は、`fix-cow-copy-parity-upvalue` の範囲外で、
  両 engine で揃っているかを本スライスの FBCa-AT-03 の確かめで見ることになっている（同小節の範囲外）。同小節の CCU-AT-03 は「REPL の入力の中では
  journal が元の値の参照を持つので、一意所有でも最初の書き換えは両 engine とも 1 回複製する」とするが、テスト（`ccu_at_03_vm_repl_rollback_after_promotion`）は
  VM の rollback だけを見ており、tree との fuel の一致は確かめていない。実装役は FBCa-AT-03 の確かめに REPL の入力の中の最初の書き換えの形を含め、
  食い違えば同じ条件で止める（受入基準の文言は変えない。FBCa-AT-03 の「揃っていることを確かめる」の対象の経路の 1 つとして扱う）。
- 上の「設計時の注記」（main 87166f4）と 1 回目の確かめ（main 6f9e556）は main 65437cd でも成り立つ。6f9e556 からの `src/` の差分は `src/vm.rs` の
  `ensure_local_cell` の 9 行だけで、次は変わっていない: `ChargeKind` と `FuelSchedule`・`FUEL_ACCOUNTING_REVISION`（`2`）（`src/budget.rs`）、
  `Value::detach_list` / `detach_dict` の in place の条件と複製の枝（`src/value.rs`）、`Value::new_iter_str_list`、`dispatch` と
  `apply_pure_core_builtin`・`builtin_collection`（`src/builtin.rs`）、VM の `exec_builtin` の `map` / `filter` / `each`、`BudgetLedger::track_result`。
  `builtin_pop_update`（`src/builtin_core.rs`）は引き続きどこからも呼ばれていないので課金しない。
- 実装役のブランチ `feat/fuel-bulk-charge-a`（origin の cf30a53。main 2b8e7fa から 1 commit、WIP）は、main 65437cd へ載せ直して再開の土台にしてよい。

**3 回目に実装で止まった後の判断の記録**（[issue #517](https://github.com/kamonabe1927/Tsumugi/issues/517)、判断役が選択（issue #517、Q1=A）。2026-11-25 の設計 PR で反映）:

- 実装 PR #516（f4f77df）のレビューで、REPL の同じ入力の中で作った値への最初の `push`・index 代入で tree だけが複製すること（1 入力目 `let z = 1`、
  2 入力目 `let xs = range(0, 400)` + `push(xs, 1)` の最小の成功する上限 N が tree 819・VM 419）が見つかり、上の FBCa-AT-03 の条件（判断 Q3 = A）と
  「2 回目の `ready` に戻す設計 PR の確かめ」の注記（REPL の入力の中の最初の書き換えの形で食い違えば止める）に当たった。前の入力で作った値は両 engine とも
  複製するので、`fbca_at_03_repl_first_write_in_input_parity` はこの形を見ていなかった。同じ原因で、tree の `Engine::run`（どの execution も journal を張る）でも
  その execution で作った値の最初の書き換えが複製になり、CLI の `Evaluator::run` と変わる。PR #516 は `tests/engine_api.rs` の `run_recursive` を journal 付きの
  `run_repl_submission` に変えてこの差を揃えていたが、spec にも PR の「仕様外で判断した点」にも記録していなかった。
- **Q1 = A（journal が元の値を握る対象を両 engine で揃える修正スライスを先に足し、PR #516 は止めて、修正スライスが done になってから本スライスを出し直す）**:
  食い違いの元は課金の規則ではなく、journal がその入力・execution で作った cell の元の値も握るという engine 差である。直さずに版 `3` を固定すると、
  同じ入力の fuel が backend で変わる状態を課金表の版に焼き込む（[マニフェスト](manifesto.md) 原則 5、優先順位の表「一貫した意味論 > backend 固有の最適化」
  「再現可能な検証」、判断 Q3 = A の決定記録「engine 差を版 3 に固定しない」）。§10 の rollback は execution 開始時点まで戻すもので、その入力・execution で
  作った値の旧 value を握る必要は規範に無いので、複製しない側へ揃えても §10・判断 Q3 = A・§4.1 の「copy 1 / element」を変えずに済み、起きた複製だけが
  fuel に出る（原則 3）。issue #502・#510 の判断（Q1 = A）と同じ進め方である。握らない対象の決め方・直し方・`run_recursive` を元の `run` に戻せるかは、
  修正スライスの設計で確かめる事項とされた。採らなかった案: B（journal による最初の複製を版 3 の課金に含め、engine 差を逸脱一覧に載せて PR #516 のまま進める）は、
  同じ入力の fuel が backend で変わる状態を版 3 に固定するので原則 5 に反しうる。FBCa-AT-03 の止める条件とも食い違う。C（VM の journal もその入力で作った値の
  元の値を握るように寄せる）は、rollback に要らない旧 value を VM にも握らせ、一意所有の値の最初の書き換えを O(n) の複製にするので原則 1 に反しうる
  （優先順位の表「制御可能な最悪時負荷」。issue #510 で複製する側へ寄せる案を採らなかったのと同じ理由）。
- 反映: 修正スライス `fix-cow-copy-parity-journal`（§14 の小節。原因は main 2d412aa で確かめた。VM の `checkpoint_cell` もその入力で作った captured cell の元の値を
  握っていたので、両 engine の journal を範囲にした）を足し、本スライスの `depends_on` に加えた。`depends_on` が done でなくなったので、`slices.toml` の本スライスは
  `ready` から `todo` に戻した（documentation-guide「ready の条件」3）。範囲・範囲外・受入基準・想定の変更規模は変えない。`fix-cow-copy-parity-journal` が
  done になった後、本スライスを `ready` に戻す設計 PR を出す。その設計 PR で、`tests/engine_api.rs` の `run_recursive` を main と同じ `Evaluator::run` のまま
  使えるか（修正後は `Engine::run` もその execution で作った値を複製しないので、`run_repl_submission` に変える理由が無くなる見込み）を確かめる。
  実装 PR #516（ブランチ `feat/fuel-bulk-charge-a-2`）は、再開するときの土台にしてよい。

**3 回目の `ready` に戻す設計 PR の確かめ**（2026-11-25。`fix-cow-copy-parity-journal` が done（実装 PR #521）になった後の main 384cc6e で確かめた。
範囲・範囲外・受入基準・想定の変更規模は変えない。判断の候補は無い）:

- `fix-cow-copy-parity-journal` で、tree の submission journal（`SubmissionJournal`、`src/env.rs`）は journal を張っている間に `Env::set` が作った cell を
  `created_cells` に記録し、`Env::journal_cell` はその cell の元の値を握らなくなった。VM の REPL journal（`ReplStackCheckpoint`、`src/vm.rs`）も
  `ensure_local_cell` が作った cell を `created_cells` に記録し、`checkpoint_cell` はその cell の元の値を握らない（開始時点にあった stack slot を昇格するときの
  `checkpoint_stack_slot(at)` は残る）。issue #517 で見つかった食い違い（REPL の同じ入力で作った値への最初の `push`・index 代入で tree だけが複製する）と、
  その入力で作った captured cell で両 engine が複製していた形、tree の `Engine::run` が `Evaluator::run` と変わる形は、`tests/cow_copy_journal.rs` の
  CCJ-AT-01（top-level・関数の local・同じ入力で捕捉した binding の 3 つの形の `push`・`pop`・List / Dict の index 代入で、両 engine と `Engine::run` が複製しない
  こと。`let ys = xs` の共有と前の入力からある値は両 engine とも 1 回だけ複製すること）と CCJ-AT-02（issue #517 の表の形と深度の読み直しの形を含めた REPL の
  入力ごとの最小の上限 N と N − 1 の失敗の一致、`Engine::execute` と `Evaluator::run` の `committed.fuel` の一致）で確かめ済みである（main 384cc6e で
  `cargo test --test cow_copy_journal` が 7 件とも緑）。したがって FBCa-AT-03 の条件は、issue #502・#510・#517 で見つかった経路について満たされる前提で
  実装に入れる。ほかの経路で tree と VM の複製の有無が食い違えば、従来どおり FBCa-AT-03 の条件（判断 Q3 = A）で止める。
- 実装役は FBCa-AT-03 の確かめに、REPL の入力の中の最初の書き換えとして「前の入力で作った値」（両 engine とも 1 回複製する）と「その入力で作った値」
  （両 engine とも複製しない）の両方の形を含める。PR #516 の `fbca_at_03_repl_first_write_in_input_parity` は前者しか見ていなかった（issue #517）。
  食い違えば同じ条件で止める（受入基準の文言は変えない）。
- 判断の記録（issue #517）の「`run_recursive` を `Evaluator::run` のまま使えるか」: 使える。main の `tests/engine_api.rs` の `run_recursive` は
  `Evaluator::run` のままで、修正後は `Engine::run` もその execution で作った値を複製しない（CCJ-AT-01 の `Engine::run`、CCJ-AT-02 の `committed.fuel` の
  一致）。したがって PR #516 が `run_recursive` を journal 付きの `run_repl_submission` に変えた差分は要らない。再開するときは元の `Evaluator::run` に戻し、
  それでも期待値が両 engine・両経路で揃うことを確かめる（変える必要が残れば、PR 本文の「仕様外で判断した点」に理由を書く）。
- 上の「設計時の注記」（main 87166f4）と 1・2 回目の確かめ（main 6f9e556・65437cd）は main 384cc6e でも成り立つ。65437cd からの `src/` の差分は、
  `fix-cow-copy-parity-journal` の `src/env.rs`・`src/vm.rs` の journal の記録対象と、audit-strict-cbor-c2 の監査の byte 計測（`src/audit.rs`・
  `src/eval.rs`・`src/embedding.rs`）、`src/builtin_core.rs` のコメントだけで、次は変わっていない: `ChargeKind` と `FuelSchedule`・`FUEL_ACCOUNTING_REVISION`
  （`2`）・`DEFAULT_TOTAL_FUEL`（`src/budget.rs`）、`Value::detach_list` / `detach_dict` の in place の条件と複製の枝（`src/value.rs`）、
  `Value::new_iter_str_list`、`dispatch` と `apply_pure_core_builtin`・`builtin_collection`（`src/builtin.rs`）、VM の `exec_builtin` の `map` / `filter` / `each`、
  `BudgetLedger::track_result`。`builtin_pop_update`（`src/builtin_core.rs`）は引き続きどこからも呼ばれていないので課金しない。
- 実装 PR #516（ブランチ `feat/fuel-bulk-charge-a-2`、head f4f77df。main 2d412aa の上）は一時停止（`loop:paused`）のままで、本 PR のマージ後に loop-runbook §6.6 の
  再開で main 384cc6e 以降へ取り込んで進める。取り込むときは上の 2 点（REPL の入力の中で作った値の形を FBCa-AT-03 に足すこと、`run_recursive` を戻すこと）を
  直す。`fix-cow-copy-parity-journal` は既存テストの期待値を変えていない（実装 PR #521 の CCJ-AT-04）ので、取り込みで期待値の食い違いは出ない見込みである。
  PR #516 の期待値のうち、REPL・`Engine::run` の中で作った値の最初の書き換えの複製を含めて測ったものがあれば、取り込み後に測り直す。

##### fuel-bulk-charge-b 実装スライス（UTF-8 payload の copy・scan と I/O・host payload の fuel、版 3 → 4）

> 状態: **未実装**（設計のみ）。進捗は [`slices.toml`](slices.toml) の `fuel-bulk-charge-b` を正とする。
> 判断の候補 Q1〜Q5 は設計 PR #641 に書き（Q4・Q5 はレビューの指摘から）、判断役が選択（PR #641、Q1〜Q5=A）した。
> PR #641 は審査（manifesto-gate）の疑いで閉じ、needs-design issue #643 の判断（issue #643 の Q1=A。下の記録では「#643-Q1」と書く）を
> 反映して設計 PR #644 で設計し直した（新しい String body を作る builtin も Str の引数の走査を払う）。PR #644 も審査の疑いで閉じ、
> needs-design issue #645 の判断（issue #645 の Q1=A。下の記録では「#645-Q1」と書く）を反映して設計 PR #646 で設計し直した（builtin でない
> Str の index 式も走査を払い、main 2301c50 で Str を走査する箇所の全数を範囲に書いた）。PR #646 も審査の疑い（issue #647。3 件目）で閉じ、
> スライスを `blocked` にした（PR #648）。PR #641〜#646 の小節は main に入っていない。
>
> **目覚めの再設計（2026-12-04、main `77fee0c`、設計 PR #661。loop-guard §4.5、手順書 §6.2 の 6）**: 小節の末尾の「目覚めの前提の見直し」で、3 件の
> 疑いに共通する原因（課金点を「箇所の列挙」で決め、列挙を全数と書いた）を消す形に設計し直した。この小節は PR #646 の小節を土台にし、
> 「課金点の一覧（正の一覧）」の項・範囲外の「一覧の外の UTF-8 の走査・copy」の項・「文書」の項を書き換えた。課金点・受入基準・
> 想定の変更規模は PR #646 のままである。判断の記録（Q1〜Q5・#643-Q1・#645-Q1）は各判断の時点の記録として残し、その中の「全数」
> 「残らない」の主張は「目覚めの前提の見直し」で取り下げた。main 2301c50 からの差分は `src/eval.rs`・`src/vm.rs`・`src/builtin.rs`・
> `src/value.rs`・`src/budget.rs`・`src/compiler.rs` に無く、`src/builtin_core.rs` は host call の監査の部分（`host_call_triple` まわり）
> だけが変わった（`git diff 2301c50 77fee0c -- src` で確かめた）ので、下の行番号は main 2301c50 のもので main `77fee0c` でも
> 同じ関数を指す（`src/builtin_core.rs` の 1338 行より後ろは行番号がずれている）。

§6.7 の VM parity フェーズの後の最初の課金のスライスなので、loop-runbook §14.1 の「tree と VM を同じスライスで」の規則で設計する
（tree と VM の課金を同じ PR で入れ、同じ変更を両 engine に当てるものを触る仕組み 1 つと数え、受入基準に §6.7 の差分テスト
`tests/vm_parity.rs` への追加を含める）。

- **範囲**: §4.1 の「UTF-8 payload を scan・copy・encode/decode `ceil(bytes / 64)`」を、次の点に両 engine の同じ論理位置・同じ値で
  課金する。課金は `ChargeKind` に UTF-8 payload の種別（例: `Utf8Payload`。`FuelSchedule` は byte 長から `ceil(bytes / 64)` を
  返す）を足して `FuelSchedule` から取る。bytecode には出さず、budget の byte の課金（Rust 側）が直接課金する
  （`ChargeKind::allowed_in_bytecode` は偽。`HostCallAttempt`・`Element` と同じ扱い）。`ceil` は §4.1 の
  `bytes == 0 ? 0 : 1 + (bytes - 1) / 64` で計算し、0 byte は 0。
  - **新しい String body の copy**: `BudgetLedger::charge_string`（`src/budget.rs`）が数える新しい String body 1 個ごとに、その
    byte 長の `ceil(bytes / 64)`。`charge_string` を呼ぶのは main 3a8d698 で `track_result`（builtin の結果・文字列の連結 `+`・
    f-string の最終 body・`to_str`・文字列 literal の評価（tree の `Expr::Str`、VM の `OpCode::LoadConst` の Str。List・Dict の
    collection literal の要素・key の Str も、要素ごとに `Expr::Str`・`LoadConst` で評価されて同じく払う（collection literal の定数は空））など、untracked の String を tracked に包み直すとき）と `Value::new_iter_str_list`（`for` の Str・Dict
    の反復列の要素）の 2 経路で、tree と VM が同じ関数を通る。fuel は `StringAllocations`・`StringBytes` と同じ 1 個の atomic
    reservation に入れ（§7 の「複数 resource を使う操作は 1 個の atomic reservation」）、複数超過の primary は §7.2 の順（`Fuel` が
    `SingleStringBytes` より先）にする。今の `charge_string` は per-item の `SingleStringBytes` を reservation の前に別に検査しているので、
    fuel も超える場合は `Fuel` を primary にするよう順を合わせる。f-string の途中の断片のように新しい String body にしない値は数えない
    （`charge_string` を通らないものは課金しない。同じ byte を 2 回数えない）。
    文字列 literal は評価のたびに定数から untracked の String を作り、`track_result` が `clone_data` → `charge_string` →
    `Value::new_str` で新しい tracked body にする copy なので、その byte 長の `ceil(bytes / 64)` を評価のたびに払う（判断 Q5 = A）。
    f-string の literal 部分は今のとおり `charge_string` を通らず（VM は `LoadConstRaw`、tree は断片の `push_str` の結合）、
    最終 body の分だけを払う。
    結果を作る前に長さを検査する経路は、その検査が `charge_string` の reservation とは別の検査として先に走る（その前に、下の
    「Str 引数の走査」の fuel をさらに別の検査として払う。順は「arity・型 → 走査の fuel → 長さの検査 → copy の reservation」）。上限を超えればそこで
    `SingleStringBytes` で止まり（fuel も超える場合でも `SingleStringBytes` のまま。fuel-bulk-charge-a の「前提の読み」と同じく、
    別々の検査を順に行うもので §7.2 の対象ではない。判断 Q4 = A）、通った結果は `track_result` → `charge_string` で同じ
    `ceil(bytes / 64)` を払う。main 3a8d698 で確かめた経路は次のとおり。
    - `BudgetLedger::check_single_string_len`（`src/budget.rs`）を呼ぶ `replace`（結果の長さを計算して置換の前）・`join`（要素を書き
      足すたび。要素の描画は `render_display_append` で、書き足した後の長さを `check_single_string_len` で見る）・`path_join`
      （`src/builtin_core.rs`）。
    - 予算付きの描画 `render_display`（`to_str`・`print`・f-string の各断片・`write_file` / `append_file` の第 2 引数）は
      `check_single_string_len` を呼ばず、`render_into` の各ノードの入口でだけ、それまでに書いた長さを見る。描画の途中（あるノードの
      入口）で上限を超えていればそこで `SingleStringBytes` で止まるが、最後の葉や閉じ括弧を書いた後の長さは見ないので、描画し終えた
      結果で初めて上限を超える場合は描画の中では止まらない。そのとき `to_str` の結果と f-string の最終 body は `track_result` →
      `charge_string` で初めて長さを見る（fuel も超えれば §7.2 の順で `Fuel`）。`print` と `write_file` / `append_file` の第 2 引数の
      描画結果は新しい String body として `charge_string` を通らず、payload として I/O の課金（上の I/O の項）で払う。
    §7.2 の順で `Fuel` が primary になるのは、`charge_string` で初めて長さを見る経路（連結 `+`・`upper` / `lower` / `trim`・f-string の
    連結後の最終 body・描画し終えた結果で初めて上限を超える `to_str` など、事前の長さの検査が無いか、そこで止まらなかった経路）だけである。
  - **scan だけの string builtin**（判断 Q1 = A）: 新しい String body を作らずに文字列を走査する builtin は、走査の前に、走査しうる
    byte 長の `ceil(bytes / 64)` を払う。対象と数える byte 長は、`len`（Str。文字数を数える）・`contains`（第 1 引数が Str の部分
    文字列の検索）・`to_int` / `to_float`（Str の parse）が第 1 引数の byte 長、`starts_with` / `ends_with` が第 1 引数と第 2 引数の
    byte 長の小さい方。課金は arity・型の検査の後、走査の前で、tree（`src/builtin.rs` の `apply_pure_core_builtin` と `contains` の
    intercept）と VM（`src/vm.rs` の `exec_builtin`）の境界で同じ共有 helper が引数から数えて払う（`dispatch` は budget を受け取らない。
    fuel-bulk-charge-a の要素数の課金と同じ置き方）。`len(識別子)` は両 engine ともこの境界を通らない fast path（tree の
    `src/builtin.rs` の `eval_builtin` の `"len"` の枝（191〜205 行）、VM の `OpCode::LenLocal`（`src/vm.rs:3341-3347`。
    `src/compiler.rs:1450-1457` が出す））で `builtin_len` を直接呼ぶので、そこでも同じ helper で、今の expression 1 の後・
    `builtin_len` の前に第 1 引数（Str のとき）の byte 長を払う。`for` の条件の `LenLocal`（`src/compiler.rs:888`）は `ToIterList` の
    結果の List に当たるので、Str の走査の課金は起きない。
  - **新しい String body を作る string builtin の Str 引数の走査**（判断 #643-Q1 = A）: Str の引数を走査する builtin は、新しい
    String body を作るものも、上の scan と同じ共有 helper・同じ境界・同じ位置（arity・型の検査の後、走査の前）で、走査しうる Str
    引数の byte 長の合計の `ceil(bytes / 64)` を払い、作った body は別に上の `charge_string` で払う（§4.1 の「scan・copy」を
    それぞれ数える）。規則は「Str の引数を走査したら払う」の 1 つで、結果が入力より短くなりうるかで builtin を分けない。対象と
    数える byte 長は次のとおり（List を受け取る `slice` / `reverse` の List 版は対象でない。要素数の課金のまま）。
    - `upper` / `lower` / `trim` / Str の `slice` / Str の `reverse`: 第 1 引数の byte 長。
    - `replace`: 第 1〜第 3 引数の byte 長の合計。実装は入力を 2 回走査する（一致の数を数える `matches` と置換の `replace`）が、
      走査 1 回分として数える（課金は走査の量に比例すればよく、走査の回数を数えない）。
    - `split`: 第 1・第 2 引数の byte 長の合計。要素数の課金（fuel-bulk-charge-a の `result_element_count`）はそれ自体が第 1 引数を
      走査して要素数を数えるので、走査の課金はその前に払う（順は「arity・型の検査 → 走査の fuel → `max_collection_elements` の
      検査 → 要素数の fuel n → 結果の確保」）。各要素の body は上の `charge_string` で要素ごとに払う。
    - `path_join`: すべての引数（Str）の byte 長の合計。
    - `format_time`: 第 2 引数（書式の Str）の byte 長。
    - `join`: 第 2 引数（区切り）の byte 長。区切りは呼び出しの最初に 1 回だけ払い、chunk ごと・書き足すたびには払わない（書き足した
      byte は結果の body の copy として `charge_string` で払う）。要素の描画は今の課金（描画の複合ノードごとの fuel）のままで、
      冒頭の未実装範囲の chunk 境界の行の (2)・§4.1 の行の serialize に残す（下の「範囲外」）。
    結果が 0 byte でも（`slice(s, 0, 0)`・空白だけの `trim`・`replace(s, s, "")`・`split(s, s)`）、走査した Str 引数の byte 長に
    比例する fuel を払う。
  - **Str の index 式 `s[i]`**（判断 #645-Q1 = A）: builtin でない Str の index も、上の Str 引数の走査と同じ規則（Str を走査する
    操作は、走査の前に走査しうる byte 長の `ceil(bytes / 64)` を払う）で、同じ共有 helper の関数で払う。位置は両 engine の
    `eval_index` の `Value::Str` の枝（tree `src/eval.rs:4119-4131`、VM `src/vm.rs:3747-3761`）で、今の operation 1（tree
    `src/eval.rs:4106`、VM は `src/compiler.rs:1383-1389` が `Index` / `IndexLocal` の直前に出す `Charge(Operation)`）と index の型の
    検査（`str_index_type`）の後、走査（文字数の数え上げと範囲の検査）の前。数える byte 長は `s` の byte 長全体（今の実装は index の
    値に関係なく全体を走査する。tree は `s.chars().count()`、VM は `s.chars().collect::<Vec<char>>()`）。範囲外の index で error に
    なる場合も走査は済んでいるので、払ってから `str_index_out_of_range` を返す。index の結果と error は変えない。List・Dict の index は
    対象でない（List は走査しない。Dict の key の検索は下の「範囲外」）。
  - **課金点の一覧（正の一覧。網羅を主張しない）**（目覚めの前提の見直し。判断 #645-Q1 = A の表を土台にした）: 本スライスが
    UTF-8 payload の fuel を払うのは、次の表の「払い方」の共有の課金関数を通る箇所だけである。表は「本スライスで払う箇所」の一覧で、
    script の操作が UTF-8 を走査・copy する箇所の全数ではない。表の外で UTF-8 を走査・copy する箇所は課金せず、下の「範囲外」の
    「一覧の外の UTF-8 の走査・copy」に入る（既知のものは名前を挙げるが、それも網羅ではない）。表の箇所は main 2301c50 で
    `chars()`・`char_indices`・`matches`・`split`・`trim`・`to_uppercase`・`contains`・`parse` などの走査の形で探して作った
    （PR #646）。copy の形（`to_string`・`clone` など）では探していない。

    | 箇所（main 2301c50） | 払い方 |
    |---|---|
    | scan だけの builtin: `len`（`src/builtin_core.rs:169`、fast path は上記）・Str の `contains`（`:410`、bulk の `bulk_start_contains` `:640` から）・`starts_with`（`:872`）・`ends_with`（`:879`）・`to_int`（`:1015`）・`to_float`（`:1040`） | 上の「scan だけの string builtin」 |
    | 新しい String body を作る builtin: Str の `slice`（`:386`）・Str の `reverse`（`:478`）・`split`（`:534`、要素数の数え上げ `result_element_count` の `:2565`）・`join` の区切り（`builtin_join_budgeted` `:544`・`bulk_start_join` `:616`）・`trim`（`:853`）・`upper`（`:859`）・`lower`（`:865`）・`replace`（`:910`・`:915`）・`format_time` の書式（`:1214`、`format_unix_timestamp` の `:2681-2690`）・`path_join`（`:2508`） | 上の「Str 引数の走査」と、結果の body の copy |
    | Str の index 式（tree `src/eval.rs:4123`・`:4129`、VM `src/vm.rs:3751`） | 上の「Str の index 式」 |
    | `for` の Str の反復列（tree `src/eval.rs:2535-2537`、VM `src/vm.rs:3482-3484`） | `new_iter_str_list` の要素ごとの `charge_string`（1 文字ごとに 1 以上なので走査に比例する。fuel-bulk-charge-a の要素ごとの課金も別にある） |
    | 文字列の連結 `+`（tree `src/eval.rs:4255-4262`、VM `src/vm.rs:4322-4329`）・予算付きの描画 `render_display` / `render_into`（`src/budget.rs:2141`・`:2192`。`to_str`・f-string・`print`・`write_file` / `append_file` の第 2 引数・`join` の要素） | 結果の body の copy（`charge_string`）か I/O の payload。結果が入力の Str をすべて含むので copy の課金が走査に比例する。`join` の要素の描画は下の「範囲外」 |
    | `print`・`input`・filesystem builtin の path と内容（capability の path の検査・`list_dir` の entry 名の検査 `is_valid_entry_name` を含む） | 上の「I/O と host payload」（request は capability 判定の前、response は受け取った後） |

    error の文言は値の型名だけを書き（`src/error.rs` の `str_index_type` など）、Str の body を走査しない。

  - **I/O と host payload**: stdio と filesystem builtin が host 境界で受け渡す payload の byte 長の `ceil(bytes / 64)` を、それぞれの
    byte counter と同じ 1 個の atomic reservation で課金する。`charge_output`（`print` の payload）・`charge_input`（`input` で
    受け取った payload）・`charge_host_call_request`（filesystem builtin の request。`write_file` / `append_file` の内容、path）・
    `charge_host_response_bytes`（`read_file` / `read_lines` / `list_dir` などの response）。request 側は §6.1 のとおり capability
    判定の前で、拒否でも払う（§7 の規則 5、外部へ渡した後は refund しない）。response 側は受け取った後に払う（§6.1。response の
    byte 長は受け取るまで決まらない）。
  - **serialize**（判断 Q2 = A）: 本スライスの serialize は、上の stdio・filesystem builtin の payload に script の値を描画する部分
    （`print`・`write_file` / `append_file` の第 2 引数の予算付きの描画。描画の複合ノードごとの fuel は今のまま）で、描画結果の
    payload は上の I/O の行で払う。登録 host function（同期・cooperative）の引数・結果の変換と監査の値の serialize は範囲外（下記）。
  - **版**: `fuel_accounting_revision` を 3 → 4 にし（受理する版を `4` だけにする）、`BudgetConfig::standard` を `4` にする。
    既定 `total_fuel` は代表 script 集合（「F-2 実装スライス」小節）を版 `4` で測り、通る最小の切りの良い値にする（今の
    20,000,000 で通るなら変えない）。`language_revision` は変えない。
- **範囲外**:
  - source（root・import の UTF-8 payload）の `ceil(bytes / 64)`（判断 Q3 = A）。`charge_source` は link の phase で、facade の
    `Engine::link` では `LinkRequest` の budget の台帳（run に渡さない）、engine の link（`src/eval.rs`・`src/vm.rs` の
    `charge_link_graph`）では execution の台帳で呼ばれ、fuel の払い手が経路で違う。compile・link の fuel の払い手を決める
    fuel-bulk-charge-c で AST node と一緒に扱う。
  - 登録 host function の引数・結果の変換（serialize）の fuel。登録 host function の呼び出しは今 host call の回数と
    request/response の byte を課金していない（冒頭の逸脱一覧の行、fix-host-function-call-charge（todo））ので、payload の byte 長の
    課金点が無い。その課金が入るスライスで、同じ payload の `ceil(bytes / 64)` を一緒に入れる（判断 Q2 = A）。
  - 監査の値の serialize（audit event の CBOR・JSON の encode）。sink の有無と redaction の設定で量が変わるので、script の fuel に
    入れると同じ script・入力・budget で fuel が変わる（[マニフェスト](manifesto.md) 原則 5）。§4.1 の serialize のうち監査の分を
    script の fuel に入れるかは、本スライスでは決めない（判断 Q2 = A。未実装範囲の §4.1 の行に残す）。
  - **一覧の外の UTF-8 の走査・copy**（目覚めの前提の見直し）: 上の「課金点の一覧」の表に無い箇所で UTF-8 を走査・copy する操作は、
    本スライスでは課金しない。後続の `fuel-bulk-charge-b2`（`slices.toml`、`lineage = "fuel-bulk-charge-b"`）が、走査の形と copy の形の
    両方で探し直し、見つけた箇所を本スライスの共有の課金関数（`charge_string` の `ceil` と Str の走査の helper）へ寄せる。いま分かって
    いるもの（網羅ではない）:
    - 値どうしの比較・等価判定（`==` / `<`・`sort` の比較・`contains`（List）の等価判定）、Dict の key の検索（Dict の index・`has_key`・
      Dict の `contains`・Dict literal の key の挿入）、`env` の key の lookup（`resolve_env`。snapshot の key の検索）の中の Str の走査。
      比較・等価判定は今の operation 1・per-element の課金のまま変えない（判断 Q1 = A）。
    - Dict の key の String body の copy（issue #647）。共有された Dict への最初の書き込みの複製 `Value::detach_dict`（`src/value.rs`）は
      map を clone して key の body を全部 copy するが、払うのは entry 数の `charge_elements` だけ。index 代入 `d[k] = v` の key
      （`src/builtin_core.rs` の `Value::Str(s) => s.to_string()`）と Dict literal の key（tree の `Expr::Dict`、VM の `OpCode::DictInsert` の
      `to_string`）も `charge_string` を通らない。heap は key の byte 長で払う（`heap_size::dict_body`・`Value::new_dict`）。
  - `join` の要素の描画（要素を区切りの間に書き出す serialize）の per-element の fuel。区切りの走査は上の範囲で払い、書き出した
    byte は結果の body の copy として払うが、要素の描画そのものは今の課金（描画の複合ノードごとの fuel）のまま変えない（判断
    #643-Q1 = A。冒頭の未実装範囲の chunk 境界の行の (2) と §4.1 の行の serialize に残す）。
  - chunk 境界（16 KiB）での slice yield。1 回の課金が slice の残量を超える場合は §4.2 の超過（`max_single_string_bytes`・I/O の
    上限で有界）として扱う。冒頭の未実装範囲の chunk 境界の行の (1)・(2) のうち、UTF-8 の copy を課金しない部分は本スライスの後で
    chunk 境界の仕組みが効くかを実装 PR で確かめ、行を直す（下の「文書」）。
  - 結果を作ってから長さを検査する builtin（冒頭の逸脱一覧の行）の順。copy の fuel は `charge_string` と同じ位置で払うので、その行の
    「作ってから検査する」の順のまま（結果の長さは入力の定数倍で有界）。
- **受入基準**:
  - **FBCb-AT-01**: 新しい String body を作る操作（Str の `slice`・`replace`・`join`・`to_str`・文字列の連結 `+`・f-string・
    `split` の各要素・`for` の Str の反復列・文字列 literal の評価（loop の中で評価する 64 byte と 65 byte の literal、List の
    collection literal の中の Str を含む。f-string の literal 部分は最終 body の分だけ））で、結果の byte 長だけが違い（走査する
    Str 引数の byte 長と要素数の課金は 2 本で同じ。例: 同じ `s` への `slice(s, 0, m)` の `m` だけを変える。`upper` の copy は
    入力と結果の長さが一緒に変わるので FBCb-AT-02 で確かめる）`ceil(bytes / 64)` の和が k 違う 2 本の
    script の「成功する最小の上限 N」の差が k で、両 engine で一致する。0 byte の結果は 0、64 byte と 65 byte の境界で 1 と 2 になる
    （`tests/differential.rs`）。
  - **FBCb-AT-02**: Str の引数を走査する builtin（scan だけの `len`・Str の `contains`・`starts_with` / `ends_with`・`to_int` /
    `to_float` と、新しい String body を作る `upper` / `lower` / `trim` / `replace` / `split` / Str の `slice` / Str の `reverse` /
    `path_join` / `format_time` / `join`）で、走査する Str 引数の byte 長だけが違い走査の `ceil(bytes / 64)` が k 違う 2 本の N の差が
    k で、両 engine で一致する。結果が 0 byte の `slice(s, 0, 0)`・空白だけの `s` への `trim(s)`・`replace(s, s, "")`・`split(s, s)`
    でも、`s` の byte 長を 64・65・`64 × j` と変えると N が走査の `ceil` の分だけ増える（入力に比例する走査が fuel に現れる。判断
    #643-Q1 = A）。builtin でない Str の index 式 `s[0]` も、`s` の byte 長を 64・65・`64 × j` と変えると N が 1・2・j 増え、範囲外の
    `s[len(s)]` も同じ分を払ってから `str_index_out_of_range` になる（判断 #645-Q1 = A）。`len` は引数が識別子の fast path
    （`len(s)`）と式の引数（例: `xs = [s]` の `len(xs[0])`）の両方で同じ増分になる。増分は走査する Str 引数の byte 長の合計に 1 回の `ceil` を取る規則（下の注記）に従い、builtin ごとに次のとおり:
    `slice(s, 0, 0)`・`trim(s)` は走査の byte が `s` の byte 長（第 1 引数だけ）なので 1・2・j、`replace(s, s, "")`・`split(s, s)` は
    走査の byte が `s` の byte 長の 2 倍（第 1・第 2 引数の合計。`replace` の第 3 引数は 0 byte）の 128・130・`128 × j` なので 2・3・2j。新しい String body を作る builtin は走査と copy を別に払う（ASCII の入力への `upper` で、入力（=
    結果）の byte 長だけが違い `ceil(bytes / 64)` が k 違う 2 本は、N の差が走査と copy の 2 回分の 2k）（`tests/differential.rs`）。
  - **FBCb-AT-03**: `print`・`input`・`write_file`（Str と非 Str の第 2 引数）・`read_file` で、payload の byte 長だけが違い
    `ceil(bytes / 64)` が k 違う 2 本の N の差が k で、両 engine で一致する。capability を拒否した `write_file` も request の分を払い、
    response の分は 0 になる（`tests/differential.rs` と `tests/vm_parity.rs`）。
  - **FBCb-AT-04**: FBCb-AT-01〜03 の各 script で N は両 engine とも成功、N − 1 は両 engine とも fuel の上限で失敗し、stdout・stderr
    （line・trace を含む）・exit code が一致する。`max_single_string_bytes` と fuel の両方を超える新しい String body は、`charge_string`
    で初めて長さを見る経路（連結 `+`・`upper`・f-string の連結後の最終 body・描画し終えた結果で初めて上限を超える `to_str` など）では
    §7.2 の順で fuel の error になり、結果を作る前に長さを検査する経路（例: `replace`）と描画の途中のノードの入口で上限を超える描画では
    両 engine とも `SingleStringBytes` の error のまま（判断 Q4 = A。Str 引数の走査の fuel は長さの検査より前の別の検査なので、
    この確認は走査の fuel が足りる上限で行い、走査の fuel も足りなければ両 engine とも走査の位置の fuel の error になる）。§6.7 の差分テスト `tests/vm_parity.rs` に、新しい String body の copy・scan（Str の index 式 `s[i]` と `len(識別子)` の fast path を含む）・
    I/O の課金を通るケースを足し、`KNOWN_DIFFS` は 0 件のままである。
  - **FBCb-AT-05**: `BudgetConfig::standard` の `fuel_accounting_revision` は `4` で、`3` は execution 作成前に
    `UnsupportedFuelAccountingRevision(3)` で拒否される。既定 `total_fuel` で代表 script 集合が両 engine で成功し、各 script の消費
    fuel を実装 PR 本文に記録する。fuel の期待値を持つ既存テストを新しい課金へ更新して両 engine で緑で、watchdog の停止性ケースは
    fuel 上限が先に来る。`language_revision` は変わらない。
- **文書**（実装 PR）: §3.1 の本文の現在版（`4` と UTF-8 payload の課金）、[次期意味論・実装決定](semantic-decisions.md)
  §17.7.3 の fuel の論理課金点、[言語仕様](language-spec.md) の「ステップ予算」の数え方、`src/budget.rs` の `ChargeKind`・
  `FuelSchedule`・`charge_string`・I/O の課金の doc を合わせる。冒頭の未実装範囲の §4.1 の行は、**入った課金点を正の一覧で書き、
  それ以外は課金していないと書く**形に直す（目覚めの前提の見直し）。行には、UTF-8 payload の fuel が入った箇所（上の「課金点の一覧」の
  表の払い方: `charge_string` を通る新しい String body の copy、Str の走査の helper を通る builtin と Str の index 式、I/O の 4 関数）と、
  「それ以外で UTF-8 を走査・copy する操作は課金していない」の 1 文を書き、既知の例（上の「一覧の外の UTF-8 の走査・copy」）を
  「網羅ではない」と添えて挙げる。後続の列は source・AST node（fuel-bulk-charge-c）、一覧の外の走査・copy（fuel-bulk-charge-b2）、
  登録 host function と監査の serialize・`join` の要素の描画（今の行のとおり）にする。「残りは〜だけ」「全数」のような、表の外に
  未課金が無いと読める文は書かない。chunk 境界の行は、UTF-8 の copy を課金するようになった操作を事実に合わせて直す。
  [脅威モデル](threat-model.md) の逸脱一覧の TM-005 の行を、残りの範囲に合わせて直す。
- **想定の変更規模**: `src/` 約 270〜380 行（`ChargeKind`・`FuelSchedule`・`ceil` の helper・版と既定値 約 40、`charge_string` の
  reservation と §7.2 の順 約 30、I/O の 4 関数の reservation 約 40、Str 引数の走査の共有 helper（scan だけの builtin と新しい String body を作る
  builtin の対象と byte 長の表）と tree・VM の境界（同期の intercept・`dispatch` の前・bulk の開始の段） 約 100〜160、`len(識別子)` の
  fast path と Str の index 式（両 engine の `eval_index` の `Value::Str` の枝、VM の `IndexLocal` の借用の分け方を含む） 約 30〜50、
  doc 約 30〜60）。合計は約 270〜380 行（判断 #645-Q1 = A の候補の見積もり 20〜40 行に、`len(識別子)` の fast path の分を足した）。tree と VM の課金を同じスライスで入れ（§14.1）、触る仕組みは budget の byte の課金 1 つ（`charge_string` と I/O の
  課金は両 engine が同じ関数を通り、走査の helper も両 engine の境界で同じものを呼ぶ。判断 #643-Q1 = A で対象の builtin が増えても、
  判断 #645-Q1 = A で Str の index 式を足しても helper は 1 つのまま。index の評価そのもの（走査の仕方・結果・error）は変えない）、受入基準 5。§14.1 の tree と VM の両方に
  当てる変更の上限（2000 行）に十分収まる。1000 行を超える見込みになったら、実装に入る前に止めて報告する。
- **触る trust boundary と脅威**: B2（capability dispatcher。stdio・filesystem builtin の request / response の payload の課金を
  capability 判定の前後の今の位置で足す）と B4（host adapter と OS の間。payload の byte 長の課金）。脅威は TM-005（loop・host call の
  連打で CPU を占有する）で、長い文字列の copy・scan と大きな payload の受け渡しが fuel に現れ、TM-AT-05 の「fuel N−1/N は完了、
  N+1 は `BudgetExceeded`」が本スライスの範囲で成り立つことを FBCb-AT-01〜04 で確かめる。B1（parser・linker）は source の課金を
  範囲外にしたので触らない（fuel-bulk-charge-c）。B3（host function registry）は登録 host function の serialize を範囲外にしたので
  触らない。B5（audit sink）は監査の値の serialize を範囲外にしたので触らない。

**設計時の注記**（main 3a8d698 で確かめた。実装で読み違えやすい点）:

- `charge_result_strings`（`src/budget.rs`）はどこからも呼ばれていない。新しい String body の課金点は `track_result` と
  `new_iter_str_list` の `charge_string` だけで、tree の `Value::new_str` を直接呼ぶ経路が `charge_string` を通らずに新しい body を
  作っていれば、その経路も `charge_string` へ寄せるか、同じ値を払う（FBCb-AT-01 で両 engine の N が揃うことで確かめる）。
- `charge_input` は受け取った payload の byte 長が決まってから 1 回呼ぶ形なので、input の fuel も受け取った後に払う
  （response と同じ）。
- fuel を byte の counter と同じ reservation に入れると、§7.2 の順で fuel が先に primary になる。I/O の上限ちょうどの既存テストで
  fuel が同時に超える場合は、期待する resource が変わりうるので、実装 PR で事実を確かめて更新する。
- 1 回の `ceil` の課金は byte 長ごとに 1 回で、要素ごと（`split` の各要素、反復列の各要素）は要素ごとに `ceil` を取る
  （64 byte 未満の要素も 1 ずつ払う）。合計の byte 長で 1 回の `ceil` を取らない。Str 引数の走査は逆に、1 回の呼び出しで走査しうる
  Str 引数の byte 長の合計に 1 回の `ceil` を取る（`replace` の 3 引数、`split` の 2 引数、`path_join` の全引数。引数ごとに `ceil` を
  取らない。判断 #643-Q1 = A の「byte 長の合計の `ceil(bytes / 64)`」）。
- `join` と Str の `contains` は bulk builtin で、同期の intercept（tree の `apply_pure_core_builtin`、VM の `exec_builtin`）のほかに、
  bulk の開始の段（tree の式 frame の dispatch の段の `bulk_start`、VM の `begin_bulk_call` の `bulk_start`）を通る経路がある。走査の
  fuel は呼び出しの最初の段で 1 回だけ、どちらの経路でも同じ helper で払う（chunk ごと・resume のたびに払わない）。
- `split` は fuel-bulk-charge-a の `result_element_count`（`src/builtin_core.rs`）が `dispatch` の前に第 1 引数を走査して要素数を数える。
  走査の fuel をその前に払うので、走査の fuel も `max_collection_elements` も超える `split` は、これまでの
  `CollectionElements` でなく走査の位置の fuel の error になる（別々の検査を順に行うもので §7.2 の対象ではない。判断 Q4 = A と同じ
  読み）。fuel-bulk-charge-a の要素数の上限の既存テストが既定より小さい fuel で組まれていれば、実装 PR で事実を確かめて更新する。
- VM の `eval_index`（`src/vm.rs:3727`）は `&self` で、`OpCode::IndexLocal` は `with_local_ref` の closure の中でそれを呼ぶ
  （`src/vm.rs:3355-3360`）。budget を払うには `&mut self` が要るので、型の検査と byte 長の読み取り → 走査の課金 → 走査（範囲の検査と
  文字の取り出し）の順を保つように分ける（例: 先に closure で型と byte 長だけを読んで払い、もう一度 closure で取り出す）。走査の後に
  払うと、fuel が足りず index も範囲外のとき VM だけが `str_index_out_of_range` になり tree と食い違う（FBCb-AT-04 で確かめる）。
- tree の `len(識別子)` の fast path（`src/builtin.rs:191-205`）は `cell.borrow()` で借りたまま `builtin_len` を呼ぶ。払うときは
  借用の中で byte 長を読み、払ってから `builtin_len` を呼ぶ（VM の `LenLocal` も `with_local_ref` の中で同じ順にする）。

**判断の記録**（設計 PR #641 の判断の候補と、レビューの指摘から作った Q4・Q5。判断役が選択（PR #641）、Q1〜Q5=A。続けて、PR #641 の
審査の疑いから立てた needs-design issue #643 の判断。判断役が選択（issue #643）、Q1=A。この記録では「#643-Q1」と書く。さらに、設計 PR
#644 の審査の疑いから立てた needs-design issue #645 の判断。判断役が選択（issue #645）、Q1=A。この記録では「#645-Q1」と書く）:

- **Q1 = A（scan だけの string builtin（`len`（Str）・Str の `contains`・`starts_with` / `ends_with`・`to_int` / `to_float`）に、
  走査の前に走査しうる byte 長の `ceil(bytes / 64)` を払う。比較・等価判定と Dict の key の検索は今の課金のまま）**: 文字列の長さに
  比例する builtin の仕事が fuel に現れ（[マニフェスト](manifesto.md) 原則 3、優先順位の表「制御可能な最悪時負荷」）、tree と VM が
  境界で同じ helper を呼ぶので値が揃う（原則 5、§4.1 の「同じ共有 `FuelSchedule` API」）。比較・等価判定と Dict の key の検索は今の
  課金（operation 1・per-element、`max_single_string_bytes` で有界）のまま冒頭の未実装範囲の §4.1 の行に残るので、未課金の範囲は
  記録として消えない（原則 9）。採らなかった案: B（比較・等価判定と key の検索にも払う）は、`src/value.rs` の比較（`TotalOrder`）・
  `sort`・List の `contains` の課金点という別の仕組みを同じスライスで触り、loop-runbook §14.1「触る仕組みは 1 つまで」を超える
  （原則 8・9）。C（scan には払わない）は、入力の長さに比例する走査が fuel に現れないまま版 `4` を固定し、原則 3 に反しうる。
- **Q2 = A（本スライスの serialize は stdio・filesystem builtin の payload への描画だけにし、描画結果の payload を I/O の課金で払う。
  登録 host function の引数・結果の変換は fix-host-function-call-charge の側、監査の値の serialize は未実装範囲に残す）**: 描画結果の
  payload は §6.1 の「request bytes はその描画結果の長さ」と同じものを数える。登録 host function は今 host call の回数・byte の課金点
  そのものが無い（冒頭の逸脱一覧の §6.1 の行。`src/eval.rs` の同期・cooperative の経路は `charge_host_call_request` を呼ばない）ので、
  その課金が入るスライスで同じ payload に一緒に入れるのが §7 の「1 個の atomic reservation」と揃う。監査の値の serialize は決めずに
  未実装範囲に残す（原則 5・8・9）。採らなかった案: B（登録 host function も本スライスで課金し、fix-host-function-call-charge を
  吸収する）は、host function registry（B3）と cooperative 経路という別の仕組みを足し、§14.1 の「触る仕組みは 1 つまで」を超える。
  C（監査の serialize も execution の fuel に入れる）は、audit sink の有無・redaction の設定で同じ script・入力・budget の fuel と
  budget 超過の有無が変わり、原則 5 に反しうる。判断役は、A が残す未課金（登録 host function と監査の serialize）は今ある逸脱・
  未実装範囲の行を広げず範囲外として行に残ること、A が新しく入れる課金は両 engine が同じ関数を通り監査の設定に依存しないことを
  確かめ、原則 3 は残りを記録して後続のスライスで入れる形で満たせるとした。
- **Q3 = A（source の `ceil(bytes / 64)` は本スライスから外し、compile・link の fuel の払い手を決める fuel-bulk-charge-c で AST node と
  一緒に扱う）**: `charge_source` は facade の `Engine::link`（`src/embedding.rs`）では `LinkRequest` の budget から作る link 専用の
  台帳（run に渡さない）、engine の link（`src/eval.rs`・`src/vm.rs` の `charge_link_graph`）では execution の台帳で呼ばれる
  （判断役が main で確かめた）。払い手を決めずに課金点を足すと入口で観測が食い違うので、払い手の判断と同じスライスで決める
  （原則 5、§5.3、`slices.toml` の fuel-bulk-charge-c のコメント）。採らなかった案: B（本スライスでそれぞれの台帳で払う）は、
  同じ script・入力・budget で入口（facade / engine）によって execution の fuel が変わり、原則 5 に反しうる。C（本スライスで払い手を
  execution の台帳に決める）は、c の設計 PR で決めると `slices.toml` に書いてある払い手の判断を先取りし、AST node と source で
  決め方が分かれうる（既存の決定との一貫性）。
- **Q4 = A（結果を作る前の長さの検査 `check_single_string_len` は `charge_string` の reservation とは別の検査を順に行うものと読み、
  上限と fuel を同時に超えても `SingleStringBytes` のままにする。§7.2 の順で fuel の error になるのは `charge_string` で初めて長さを
  見る経路に限る）**: §7.2 が決めるのは「同一 atomic reservation で複数上限を超える場合」の primary だけで、reservation の外で先に行う
  検査との順は対象にしていない。fuel-bulk-charge-a の「前提の読み」（`max_collection_elements` の検査 → fuel n は別々の検査を順に行う
  もので §7.2 の対象ではない、FBCa-AT-04）と同じ読みになる（既存の決定との一貫性）。`check_single_string_len` は reservation を作らず、
  cancel の確認のあと `used = reserved = 0` の `SingleStringBytes` を返すだけで、`replace`・`join`・`path_join` は上限を超える body を
  作る前に止まる（[マニフェスト](manifesto.md) 原則 1、§5.3「確保する前に確かめる」）。予算付きの描画（`render_display`）は途中の
  ノードの入口で上限を超えればそこで止まり、描画し終えた結果で初めて超える場合は `charge_string`（`to_str`・f-string）か I/O の課金
  （`print`・`write_file` / `append_file`）の側で扱う（範囲の「新しい String body の copy」の項）。両 engine が同じ関数を通るので、
  どちらの error になるかは経路ごとに決まり tree と VM で揃う（原則 5）。事前検査を通った結果は `charge_string` で同じ `ceil(bytes / 64)`
  を払うので課金は減らず（原則 3）、小節の範囲・想定の変更規模・触る仕組み 1 つを変えずに FBCb-AT-04 が検証できる文になる（原則 8・9、
  loop-runbook §14.1）。採らなかった案: B（事前検査の位置にも fuel の課金点を足し、全経路で fuel を primary にする）は、同じ body を
  `charge_string` でもう一度数えないための付け替えという新しい設計が要り、`join`・描画は結果の長さが作りながらでないと決まらないので
  「同じ 1 個の reservation」に入れる形が無い。得られるのは上限も fuel も超えるときの error の種類が揃うことだけで、どちらでも
  構造化された失敗で止まり、ホストの負荷も課金の総量も変わらない（原則 8、§14.1）。全経路で順を揃えるなら、逸脱一覧の
  「結果を作ってから長さを検査する builtin」の行と合わせて別のスライスで扱える。
- **Q5 = A（文字列 literal の評価（tree の `Expr::Str`・VM の `OpCode::LoadConst` の Str、collection literal の中の Str を含む）は
  評価のたびに新しい String body を作る copy として `charge_string` の `ceil(bytes / 64)` に含める。f-string の literal 部分は
  今のとおり最終 body だけを払う）**: 判断役が選択（PR #641）、Q5=A。literal の評価は両 engine とも評価のたびに定数から untracked の
  String を作り、`track_result` が `clone_data` → `charge_string` → `Value::new_str` で新しい tracked body にする（`src/eval.rs`
  の `Expr::Str`・`src/vm.rs` の `LoadConst`・`src/budget.rs` の `track_result`。判断役が main で確かめた）。設計の当初は範囲外に
  「source の一部として parse 済みで、新しい String body を実行中に作らない」と書いていたが、これは事実と違い、§4.1 の「UTF-8
  payload を scan・copy `ceil(bytes / 64)`」の対象そのものである。払わなければ loop の中で評価する最大 `max_single_string_bytes` の
  copy が expression・loop の fuel にしか現れず、時間と fuel の比が literal の長さで開く（[マニフェスト](manifesto.md) 原則 1・3、
  優先順位の表「制御可能な最悪時負荷」）。`charge_string` 1 か所で払うので tree と VM が同じ関数・同じ値を通り、fuel が
  `StringAllocations`・`StringBytes` と同じ 1 個の atomic reservation に入る（原則 5、§7・§7.2）。課金点を増やさず（原則 8、
  loop-runbook §14.1）、FBCb-AT-01 に literal を足して両 engine で確かめられる（原則 9）。f-string の literal 部分は
  `charge_string` を通らないので、最終 body の分だけを払う（同じ byte を 2 回数えない、という範囲の規則と揃う）。採らなかった案:
  B（払わない。範囲外の行を残し、fuel を `charge_string` の外へ出して literal 以外の呼び出し側でそれぞれ払う、または literal 用に
  fuel を払わない別の入口を作る）は、実際に起きる copy が fuel に現れないまま版 `4` を固定し（原則 1・3）、fuel を呼び出し側ごとに
  払うと §7 の 1 個の atomic reservation と §7.2 の primary の順が経路ごとに分かれて tree と VM の食い違いの元になり（原則 5）、
  課金点も増える（原則 8）。根拠も事実と違う記述に実装を合わせることだけだった。C（literal の body を定数表と共有して評価時に copy
  しない tracked の共有 body にし、copy が無いので払わない）は、マニフェストには反しないが、String body の live heap と
  `StringAllocations` の数え方（REV-015 の literal の課金）というデータ構造・別の仕組みを変え、本スライス（UTF-8 payload の fuel）の
  範囲と §14.1「触る仕組みは 1 つまで」を超える（原則 8）。要るなら別スライスで設計する。
- **#643-Q1 = A（新しい String body を作る string builtin も、Q1 の scan と同じ共有 helper・同じ境界で、走査の前に走査しうる Str 引数の
  byte 長の合計の `ceil(bytes / 64)` を払い、作った body は別に `charge_string` で払う。`join` の要素の描画は今の未実装範囲のまま）**:
  判断役が選択（issue #643）、Q1=A。経緯: PR #641 の小節は「新しい String body を作る builtin は入力の走査を別に数えず、作った body の
  copy だけを払う」としていたが、審査（manifesto-gate、PR #641 の e5d51dc）が、結果が入力より短い場合に入力の長さに比例する走査が
  fuel に現れない（原則 3、優先順位の表「制御可能な最悪時負荷」）ことと、その未課金が実装 PR で絞る未実装範囲の §4.1 の行の一覧にも
  範囲外にも無く記録から消える（原則 9）ことを疑いとした。main 3a8d698 で、Str の `slice` は `s.chars().collect()` で入力全体を走査し
  （`src/builtin_core.rs` の `builtin_slice`）、`trim`・`split` も入力全体を走査し、`replace` は `matches` と `replace` で 2 回走査する
  （`builtin_replace_budgeted`）が、どれも課金は結果の body の長さだけである（判断役が確かめた）。理由: Str の引数を走査する builtin が
  走査の前に払えば、結果が 0 byte の `slice(s, 0, 0)`・空白だけの `trim`・空文字列への `replace`・`split(s, s)` でも入力に比例する仕事が
  fuel に現れる（[マニフェスト](manifesto.md) 原則 3、優先順位の表「制御可能な最悪時負荷」）。§4.1 の表は「UTF-8 payload を scan・
  copy・encode/decode `ceil(bytes / 64)`」で、scan と copy をそれぞれ数える読みは目標仕様のとおりである。未課金の走査が残らないので、
  未実装範囲の §4.1 の行を絞っても記録から消えるものが無い（原則 9）。Q1 と同じ helper・同じ境界を使うので両 engine の値が揃い
  （原則 5）、触る仕組みは budget の byte の課金 1 つのまま（原則 8、loop-runbook §14.1）。Q1 が案 C を退けた理由（入力に比例する走査を
  fuel に現さないまま版 `4` を固定しない）とも一貫する。受入基準は 5 項目の上限のまま、FBCb-AT-02 を書き換えて「結果が 0 byte で N が
  入力に比例する」確認を含めた。採らなかった案: B（結果が入力より短くなりうる builtin だけに走査を払う）は、builtin ごとに「結果が入力
  より短くなりうるか」の分類を spec に持ち、builtin を足すたびに分類が要る。漏れれば未課金の走査が再び入り（原則 3）、規則が A より
  複雑で検証する対象も増える（原則 8・9）。`upper` / `lower` も Unicode の変換で byte 長が変わりうるので、分類の境界そのものが確かで
  ない。C（走査は本スライスで払わず、範囲外と未実装範囲の一覧に明記して別スライスへ送る）は、記録は残るが入力に比例する走査を fuel に
  現さないまま版 `4` を固定し（原則 3）、`len` と `slice` で同じ走査の扱いが分かれて Q1 の決定と食い違う。D（小節を今のまま進める）は
  審査の疑い 2 つをそのまま残す。
- **#645-Q1 = A（builtin でない Str の index 式 `s[i]` も本スライスの範囲に入れ、#643-Q1 の規則を「Str を走査する操作は、走査の前に
  走査しうる byte 長の `ceil(bytes / 64)` を払う」に広げる。課金は同じ共有 helper の関数で、両 engine の `eval_index` の `Value::Str` の
  枝で operation 1 と index の型の検査の後・走査の前に Str の byte 長全体を払う。小節に Str を走査する箇所の全数を書く）**:
  判断役が選択（issue #645）、Q1=A。経緯（失敗事例として残す）: 設計 PR #644 の小節は走査の課金を「Str の引数を走査する builtin」に
  限り、#643-Q1 の記録に「未課金の走査が残らない」と書いたが、builtin でない Str の index 式は範囲にも範囲外にも無かった。審査
  （manifesto-gate、PR #644 の 45ac289）が、`s[0]` を loop で回すと入力の byte 長に比例する走査が fuel に現れない（原則 3、優先順位の表
  「制御可能な最悪時負荷」）ことと、その未課金が実装 PR で絞る §4.1 の行の一覧から消え、「残らない」が main のコードで裏付けられて
  いない（原則 9）ことを疑いとした。#643-Q1 の記録は書き換えず、この記録で「builtin の外の Str の index が漏れていた」と補う。
  main 2301c50 で確かめた事実: tree の `eval_index` は `src/eval.rs:4106` で operation を 1 回払い、`Value::Str` の枝で
  `s.chars().count()`（`:4123`）と `s.chars().nth(..)`（`:4129`）を呼ぶ。VM は `src/compiler.rs:1383-1389` で `Charge(Operation)` を 1 つ
  出し、`src/vm.rs:3751` で `s.chars().collect::<Vec<char>>()` を呼ぶ。どちらも index の値に関係なく Str 全体を走査し、byte の課金は
  無い（判断役が確かめた）。理由: index が走査の前に Str の byte 長の `ceil` を払えば、`max_single_string_bytes` までの Str への `s[0]` を
  loop で回しても入力に比例する走査が fuel に現れる（[マニフェスト](manifesto.md) 原則 3、優先順位の表「制御可能な最悪時負荷」）。
  §4.1 の表は「UTF-8 payload を scan・copy・encode/decode `ceil(bytes / 64)`」で builtin に限っていないので、目標仕様の中にある。
  #643-Q1 と同じ helper・同じ数え方で規則が 1 つにまとまり、両 engine の値が揃う（原則 5）。触る仕組みは budget の byte の課金 1 つ
  のまま（原則 8、loop-runbook §14.1）。全数を表にして「一覧に残す未課金の走査」をその表に照らした文にするので、記録から消えるものが
  無くなり、あとで検証できる（原則 9）。今の実装は全体を走査するので、全体の byte 長を払う数え方は実際の仕事と合う。受入基準は 5 項目の
  上限のまま、FBCb-AT-02 と FBCb-AT-04 に含めた。設計し直す際に全数を main 2301c50 のコードと突き合わせ、`len(識別子)` の fast path
  （tree の `eval_builtin` の `"len"` の枝、VM の `LenLocal`）が Q1 の境界（`apply_pure_core_builtin`・`exec_builtin`）を通らないことも
  見つけたので、Q1 の `len`（Str）の課金をその経路にも当てると範囲に書いた（Q1 の規則の当て先で、新しい判断ではない）。`env` の key の
  lookup は snapshot の key の検索なので、Q1 が範囲外にした Dict の key の検索と同じ分類にした。採らなかった案: B（非負の index では先頭
  から `i` 文字目までだけ走査する実装に変え、実際に走査した byte 長を払う）は、マニフェストに反するとまでは言えないが、fuel が index の
  値と文字の幅で変わって規則が A より複雑になり（原則 8）、両 engine の index の評価そのものを書き換えるので budget の課金とは別の
  仕組み（評価器）に触れて §14.1 の「触る仕組みは 1 つまで」を超えうる。走査を減らす最適化は課金の規則と分けて、あとから計測つきで
  入れられる（原則 9）。C（index の走査は本スライスで払わず、範囲外と未実装範囲の一覧に明記して別スライスへ送る）は、記録は残るが
  入力に比例する走査を fuel に現さないまま版 `4` を固定し（原則 3）、`len(s)` は払い `s[i]` は払わない形になって #643-Q1 と食い違う。
  D（小節を今のまま進める）は審査の疑い 2 つをそのまま残す。

**目覚めの前提の見直し**（2026-12-04、main `77fee0c`。loop-guard §4.3 の前提の見直し・§4.5 の目覚め、手順書 §6.2 の 6）:

止まった原因: 審査の疑いの issue が 3 件（#643・#645・#647）に達し、`blocked` にした（PR #648。`blocked_at` の無い `blocked` なので
`sleep_round` 1 の寝かせが終わったものとして目覚めの対象にした）。3 件の疑いはどれも原則 3 と原則 9 の 2 つの組だった。

- 原則 3 の側（#643: 結果が入力より短い builtin の走査、#645: builtin でない Str の index の走査、#647: `charge_string` を通らない Dict の
  key の copy）は、どれも main に前からある未課金で、設計 PR が作っても広げてもいない。
- 原則 9 の側は、小節が課金点を「箇所の列挙」で決め、その列挙を「全数」「未課金の走査が残らない」「一覧に残すのは表の最後の行だけ」と
  書き、実装 PR で冒頭の未実装範囲の §4.1 の行（今は「残りは課金していない」）をその列挙に合わせて絞るとしていたことから来ている。
  列挙の探し方は毎回 1 種類の形（builtin の一覧 → builtin の中の走査の形 → `src/` の走査の形）に限られていたので、列挙の外に未課金が
  残り、それが行を絞ると記録から消える。設計役が探し方を広げるたびに、次の形の漏れが見つかった。

**共通する原因**: 列挙を全数と書き、記録を「残る未課金の一覧」（負の一覧）の形にしたこと。負の一覧は、列挙が網羅でないかぎり
未課金を記録から消す。

いまの main での確認:

- 2026-12-04 に loop-guard §4.3 が改訂され、審査は「悪化」（PR が main を悪くするもの。既存の記録を消す・誤らせるものを含む）と
  「取り残し」（main に前からある穴で、PR が作っても広げてもいないもの。疑いにせず `引き継ぎ:` に挙げる）を分けるようになった。
  上の原則 3 の側は取り残しに、原則 9 の側（記録を消す・「残らない」と誤らせる）は悪化に当たる読みになる。
- #647 の Dict の key の copy は main `77fee0c` でも残っている（`Value::detach_dict` は `charge_elements(dict.data.len())` の後に
  `(**dict).clone()` で key の body を copy し、key の byte 長は heap の `dict_body` にだけ使う。index 代入の key は
  `src/builtin_core.rs:214`、VM の Dict literal の key は `src/vm.rs:3402`、tree は `src/eval.rs` の `Expr::Dict` の評価で `to_string`）。
- PR #646 の課金点（新しい String body の copy・Str の走査の helper・I/O の 4 関数）と受入基準は、レビュー 2 周目で指摘なしになり、
  審査も課金点そのものには疑いを出していない（疑いは表の外の copy と、全数の主張）。課金点が通る src の箇所は main 2301c50 から
  変わっていない（状態の注記の `git diff` の確かめ）。
- `loop:stuck` の PR は無い。開いている `needs-design` issue は #643・#645（判断済み。その内容は小節に入っている）。

置き換えた項目（この再設計の中身。判断の候補 Q1・Q2 は設計 PR #661 に書き、判断役が選択（PR #661、Q1・Q2=A）した。判断の記録は下）:

- 課金点は PR #646 のまま（Q1〜Q5・#643-Q1・#645-Q1 の決定を保つ）。範囲の表を「課金点の一覧（正の一覧）」と読み替え、全数を
  主張しない。表の外で UTF-8 を走査・copy する箇所は課金せず、範囲外の「一覧の外の UTF-8 の走査・copy」に入れる。
- 冒頭の未実装範囲の §4.1 の行は、実装 PR で「入った課金点を正の一覧で書き、それ以外は課金していない」の形に直す（「文書」の項）。
  負の一覧に絞らないので、列挙の漏れがあっても未課金は「それ以外」に残り、記録から消えない。この設計 PR でも、行の後続の列に
  `fuel-bulk-charge-b2` と既知の例（Dict の key の copy）を足した。
- 一覧の外の走査・copy を探し直して払うのは、後続のスライス `fuel-bulk-charge-b2`（`todo`、`lineage = "fuel-bulk-charge-b"`、
  `depends_on = ["fuel-bulk-charge-b"]`）とする。b2 は探し方を少なくとも走査の形（`chars()` など）と copy の形（`to_string`・
  `to_owned`・`String::from`・`clone`（`String` を持つ値・map の複製）・`format!`・`collect::<String>`）の 2 種類で行い、探し方を
  小節に書き、見つけた箇所を本スライスの共有の課金関数へ寄せる。それでも全数とは書かず、§4.1 の行は正の一覧の形のまま保つ。
  b2 の範囲・受入基準・版の扱いは b2 を `ready` にする設計 PR で決める。
- 探し方（この再設計で書いたことの根拠）: 3 件の issue と PR #646 の小節・審査、main `77fee0c` の `src/value.rs` の `detach_dict`・
  `src/builtin_core.rs`・`src/vm.rs` の Dict の key の `to_string` を読んだ。新しく全数を突き合わせてはいない（全数の主張をやめるのが
  この再設計である）。

**目覚めの判断の記録**（設計 PR #661 の判断の候補。判断役が選択（PR #661）、Q1=A・Q2=A。この記録では「#661-Q1」「#661-Q2」と書く）:

- **#661-Q1 = A（課金点は PR #646 のまま保ち、範囲の表を「課金点の一覧（正の一覧。網羅を主張しない）」と読み替える。実装 PR で冒頭の
  未実装範囲の §4.1 の行を「入った課金点と、それ以外は課金していない」の形にし、一覧の外の UTF-8 の走査・copy は後続
  `fuel-bulk-charge-b2`（`lineage`）で、走査の形と copy の形の 2 種類以上で探し直して共有の課金関数へ寄せる）**: 判断役が選択（PR #661）、
  Q1=A。理由: 3 件の疑い（#643・#645・#647）はどれも、原則 3（main に前からある未課金の走査・copy が版 `4` のあとも残る）と原則 9（§4.1 の
  行を「残りは〜だけ」に絞るとその未課金が記録から消え、「残らない」が main のコードで裏付けられていない）の組で、箇所は毎回違った。
  共通する原因は「列挙を全数と書き、記録を負の一覧にした」ことである。記録を正の一覧に変えれば、列挙に漏れがあっても未課金は記録から
  消えず、根拠のない「全数」「残らない」の主張も無くなる（[マニフェスト](manifesto.md) 原則 9、優先順位の表「再現可能な検証 ＞ 根拠の
  ない性能・安全性の主張」）。原則 3 の側の残りは本スライスが作っても広げてもいない取り残しで、冒頭の §4.1 の行と後続 b2 に記録される
  （loop-guard §4.3 の取り残しの扱いと、前提の見直しの「通る部分に範囲を絞り残りを後続のスライスへ回す」）。課金点・受入基準・規模は
  PR #646 のままで、触る仕組みは 1 つ（原則 8）。言語の挙動・公開 API・スライスの目標は変えない（§4.1 の目標は b と b2 で満たす）。
  本スライスは `lineage` を持たないので、後続へ回す形を選べる。採らなかった案: B（copy の課金を String body を heap に数える点へ寄せ、
  b を分ける）は、copy の側は heap の計上点に集められるが、走査の側の列挙は残るので記録は結局 A と同じ正の一覧が要り、共通の原因を消す
  働きは A を超えない。そのうえ判断 Q4・Q5（`charge_string` の位置と §7 の atomic reservation）を書き換え、heap に数えない一時的な
  String と「heap に数えるが copy でない」場合の区別という新しい設計が要り、tree と VM の課金の一致（原則 5）を確かめる対象が広がる
  （原則 8・9）。C（分けずに全数の表を作り直す）は負の一覧の構造が残り、同じ原因の穴埋めを続ける形で（loop-guard §4.3 で選ばない側）、
  原則 9 に反しうる。D（もう一度寝かせる）は、A で進められる形があるので §4.5 の「進められる形が無ければ」に当たらない。
- **#661-Q2 = A（すでに分かっている Dict の key の String body の copy（`Value::detach_dict` の全 key、index 代入と Dict literal の key の
  `to_string`。issue #647）は本スライスで払わず、b2 へ送る。冒頭の §4.1 の行に既知の例として書く）**: 判断役が選択（PR #661）、Q2=A。
  理由: この copy は main に前からある未課金で、冒頭の §4.1 の行に既知の例として書き、b2 の範囲にも挙げたので記録は残る（原則 9、
  loop-guard §4.3 の取り残し）。b で払うと、copy の形で探し直す前に「分かっている箇所だけ」を足すことになり、#661-Q1 で消した「箇所の
  列挙で課金点を決める」形を b の中に 1 つ戻す。b2 が copy の形で探し直した結果として同じ共有の課金関数へ寄せるほうが、#661-Q1 の構造と
  一貫する。また目覚めたスライスの挑戦は 1 回（loop-guard §4.5）で、COW の複製と Dict の key の評価（両 engine の一致。原則 5）を b に
  足すと検証の対象が広がり、疑い 1 件で b 全体（copy・走査・I/O の課金）が寝かせに戻る。入る課金を早く確実に main へ入れるほうが、
  未課金の総量を早く減らす（原則 3、原則 8・9）。採らなかった案: B（b で払い、FBCb-AT-01 に確かめを足す）は、既知の未課金を版 `4` で
  払える利点はある（原則 3）が、b2 でも探し直しの結果で版が動きうるので bump が 1 回減る見込みは確かでなく、上の検証の対象の広がりと
  列挙の形の戻りのほうが重い。マニフェストに反するとは見ていない。
- **#667-Q1 = A（実装のまま、`read_file` など filesystem builtin の結果は response の `ceil(bytes / 64)` と結果の body の copy の
  `ceil(bytes / 64)` を別に払い、`input` は受け取った payload の分だけを払う。FBCb-AT-03 の `read_file` は payload の `ceil` が k 違う 2 本の
  N の差を 2k と読み、`input` の結果の String body の copy は冒頭の §4.1 の行の既知の例に足す）**: 判断役が選択（PR #667）、Q1=A。
  理由: 本小節の「新しい String body の copy」は課金点を `charge_string` を通るものとし、通らないものは課金しない。`read_file` の結果は
  builtin の結果として `track_result` → `charge_string` を通り、`input` の結果は `builtin_core::resolve_input` の `Value::str_constant`
  （untracked）のまま両 engine とも通らないので、規則をそのまま当てると `read_file` は 2k、`input` は k になる（FBCb-AT-03 の「k」の文言は
  `read_file` の copy を数え落としている。FBCb-AT-02 の `upper` が走査と copy を別に払う 2k と同じ形）。`input` の結果の copy は main に前から
  ある未課金で、#661-Q1 のとおり一覧の外の copy は本スライスで足さず、冒頭の §4.1 の行の既知の例に名前で残して fuel-bulk-charge-b2 が共有の
  課金関数へ寄せる（原則 9、loop-guard §4.3 の取り残し）。両 engine の N は一致し（原則 5）、課金は減らさず（原則 3）、変更は文書だけで
  最も小さい（原則 8）。採らなかった案: B（`input` の結果も `track_result` に通して 2k にそろえる）は、fuel だけでなく heap の追跡と
  `StringAllocations`・`StringBytes` の counter も変え、小節に無い観測値の変更を足し、箇所の追加で課金点を広げる形（#661-Q1 で消した形）に
  戻る。C（filesystem の結果の body の copy を払わず k にする）は、`track_result` に例外を足して `charge_string` の規則を崩し、実際に起きる
  copy の課金を外す（原則 3 の方向に逆）。マニフェストに反するとは見ていない。

##### fuel-bulk-charge-c 実装スライス（source の UTF-8 payload と AST node の fuel、compile・link の払い手、版 4 → 5）

> 状態: **未実装**（設計のみ。2026-12-05 の設計 PR #672、main `d6ea33f` で確かめた）。進捗は [`slices.toml`](slices.toml) の
> `fuel-bulk-charge-c` を正とする。払い手（判断の候補 Q1）と `Engine::compile` の扱い（Q2）は設計 PR #672 の判断の候補に書き、
> 判断役が選択（PR #672）: Q1 = A・Q2 = C。レビュー R1 の指摘 1 に対する Q3 も判断役が選択（PR #672）: Q3 = A。レビュー R2 の
> 指摘 1 に対する Q4 も判断役が選択（PR #672）: Q4 = A。本小節は選ばれた案で書いた（下の「判断の記録」）。

§6.7 の VM parity フェーズの後のスライスなので、loop-runbook §14.1 の「tree と VM を同じスライスで」の規則で設計する
（tree と VM の課金を同じ PR で入れ、同じ変更を両 engine に当てるものを触る仕組み 1 つと数え、受入基準に §6.7 の差分テスト
`tests/vm_parity.rs` への追加を含める）。範囲は §4.1 の課金表の 2 つの行の残りである。(1) 「UTF-8 payload を scan・copy・
encode/decode `ceil(bytes / 64)`」のうち source（root・import）の分（fuel-bulk-charge-b の判断 Q3 = A でこのスライスへ回した）、
(2) 「AST node 生成または linked node 複製 1 / node（compile・import link 中）」。

**前提の読み**（main `d6ea33f` で確かめた。行番号はこの commit のもの）:

- source の count・bytes の課金 `BudgetLedger::charge_source`（`src/budget.rs:1838`）を呼ぶのは次の 2 種類の台帳である。
  - **link の台帳**: facade の `Engine::link`（`src/embedding.rs` の `link_inner`）が `LinkRequest` の budget から作る link 専用の
    台帳（run に渡さない）。root を resolver を呼ぶ前に（`:1311`）、初めて解決した import を読み終えて hash 照合したあと・UTF-8 検証と
    module 単体 parse の前に（`:1535`）払う。import の module はこのあと `Parser::new(..).parse()`（`:1562`）で parse する。
  - **execution の台帳**: run の `Link` フェーズの `charge_link_graph`。tree は `Evaluator::charge_link_graph`（`src/eval.rs:1122`。
    呼び出しは `link_import_free` `:1262` と graph の展開 `:1498`。scheduler の handle 経路の初回 poll の `begin_execution_from_graph`
    もここを通る）、VM は `Vm::charge_link_graph`（`src/vm.rs:686`。呼び出しは facade の `run_vm_transactional`
    `src/embedding.rs:3100`、CLI の VM REPL `src/main.rs:919`、CLI の VM の file/stdin `src/main.rs:1044`）。どちらも root と、この
    execution で新しく展開した module（context の展開済みの表にある module は cache hit で払わない）を払う。
  - 2 つの台帳で同じ source を数えるのは判断済み（[組み込みAPI仕様](embedding-api.md) §14「fix-link-request-budget-charge」の
    決定記録 Q1 = A（PR #494）: link は link の台帳で上限を判定し、run の `Link` フェーズの execution の台帳への課金は残す。台帳は別々なので
    1 つの台帳が同じ source を 2 度数えることは無い）。
- AST を作る・複製する箇所は次のとおり。
  - `Engine::compile`（`src/embedding.rs` の `compile_inner`）が root を lex・parse する。`compile` は budget を受け取らない
    （[組み込みAPI仕様](embedding-api.md) §4 の目標の `CompileOptions` も `retain_source` だけを持つ）。
  - `Engine::link` が import の module を 1 本ずつ parse する（上記 `:1562`）。
  - run は `LinkedScript` の保持 source から root を parse し直し（`src/embedding.rs:3213`。REPL は `expand_for_repl` の `:993`）、
    `GraphModules::prepare`（`src/module.rs`）が graph の全 module を parse し直し、`expand_from_graph` が新しく展開する module の
    文を root の linked program へ複製する（linked node 複製）。tree は linked program を `charge_linked_ast`（`src/eval.rs`）で heap へ
    払い、VM は bytecode へ compile して chunk を heap へ払う（§5.3「AST または bytecode」）。
- いまの fuel は、上のどの台帳でも source・AST node の分を払っていない（版 `4`）。

- **範囲**（判断役が選択（PR #672）: Q1 = A・Q2 = C・Q3 = A・Q4 = A）:
  - **source の UTF-8 payload**: `BudgetLedger::charge_source` が受理する source 1 本ごとに、その byte 長の `ceil(bytes / 64)`
    （`FuelSchedule::utf8_payload`）を、`SourceCount`・`SourceBytes` と同じ 1 個の atomic reservation に入れて払う（§7 の「複数
    resource を使う操作は 1 個の atomic reservation」）。`charge_source` は link の台帳と execution の台帳の両方が同じ関数を通るので、
    両方の台帳が同じ値を払う（Q1 = A）。複数超過の primary は §7.2 の順で `Fuel` を `SingleSourceBytes`・`SourceCount`・`SourceBytes`
    より先にする。今の `charge_source` は per-item の `SingleSourceBytes` を reservation の前に別に検査しているので、fuel も超える場合は
    `Fuel` を primary にするよう順を合わせる（fuel-bulk-charge-b の `charge_string` と同じ形）。0 byte の source は 0。cache hit の
    module は今のとおり `charge_source` を呼ばないので払わない（§5.3）。`charge_import`（`ImportCount`・`ImportBytes`）には fuel を
    入れない（同じ byte を 2 回数えない。§5.3 が source と import の両方へ意図的に数えるのは byte counter で、§4.1 の fuel は UTF-8
    payload の scan・copy 1 回につき 1 回である）。
  - **AST node**: 1 つの program の AST node の数 n を、`ChargeKind` に足す AST node の種別（例: `AstNode`。`FuelSchedule` は 1 /
    node）で n を 1 回で払う。bytecode には出さず、Rust 側が直接課金する（`ChargeKind::allowed_in_bytecode` は偽。`Element`・
    `Utf8Payload` と同じ扱い）。数える node は §5.1 の「AST node」として heap に数える Stmt / Expr の node と同じ集合（tree の
    `ast_closure_body_sizes`・テストの `ast_heap_size` が `heap_size::ast_node` を足す node。program root（§5.1 の「AST program root」）は
    数えない）で、`src/ast.rs` に足す 1 つの共有の数え上げ（worklist で走査し、host stack を使わない）で数える。closure の body
    （`Block = Rc<[Stmt]>`）が複製で共有されていても、program を走査して出会う node を論理的に数える（物理的な共有の有無で値を変えない。
    §4.1 の「lowering 差を fuel 差にしない」）。払う位置は次の 2 つ（Q1 = A）。
    - **execution の台帳**: run の `Link` フェーズの `charge_link_graph` で、root と新しく展開した module の `charge_source`・
      `charge_import`・imported module record の heap の後、tree の `charge_linked_ast`（AST の heap）の前に、root の parse 済みの
      program と、この execution で新しく展開した各 module の parse 済みの program（`GraphModules` の `GraphModule.program`。どちらも
      import 文を含む）の node 数の和を払う（Q3 = A）。linked program（`expand_from_graph` が import 文を module の文で置き換えた、
      実行する program。import 文を含まない）は数えない。入力は tree・VM とも同じ形にする（main `d6ea33f` で確かめた呼び出し元の事実）:
      - 新しく展開した module の node 数は、`expand_from_graph`（`src/module.rs`。`GraphModules` を読める唯一の場所）が module を新しく
        展開するときに、その `GraphModule.program` を共有の数え上げで数え、`ExpandedModule` に持たせる（例: `ast_nodes`）。同じ run の
        2 回目の import は `known_hash` で展開しないので、module の program を 2 度数えない。
      - VM の `Vm::charge_link_graph`（`src/vm.rs:686`、`pub mod vm` の low-level の関数）は、root の node 数ではなく root の parse 済みの
        `&Program`（import 文を含む。linked program ではない）と `ExpandedModule` の一覧（各 module の node 数を持つ）を受け取り、root の
        node 数を VM の中で共有の数え上げ（`src/ast.rs`。`pub(crate)` のまま）で数えて、module の node 数との和を 1 回で払う（Q4 = A）。
        呼び出し元が数を数えて渡す形にしないので、数え上げを crate の外へ公開する必要が無く、呼び出し元が別の program の数や 0 を渡す
        余地も無い。引数の名前と doc は「root の parse 済みの program（import 文を含む）」とし（例: `root_program`）、tree の
        `Evaluator::charge_link_graph` の `linked_program`（heap の `charge_linked_ast` の入力）と取り違えないように分ける。linked program
        を渡すと、import のある script で fuel が root の top-level の import 文の数だけ少なくなる（FBCc-AT-02・04 で落とす）。
      - VM の呼び出し元は root の program を次のように渡す（main `d6ea33f` で確かめた）。facade の `run_vm_transactional`
        （`src/embedding.rs:3071`）は引数の `program` が root で、`expand_from_graph` の後に `program` を linked program で覆う
        （`:3099` の `let program = expanded_program.as_ref().unwrap_or(program)`）ので、覆う前の root を渡す。CLI の VM REPL
        （`src/main.rs:906` の `expand_for_repl`）と CLI の VM の file/stdin（`src/main.rs:1020` の `expand_for_cli`）は、root を shim の中で
        parse し（`src/embedding.rs:993`）linked program と `ExpandedModule` の一覧だけを受け取るので、今は root の program を持たない。
        この 2 つの shim（`#[doc(hidden)]` の CLI 内部専用で、公開契約ではない。capability-model の fix-import-run-from-link-graph 実装範囲 4）
        の戻り値を、root の parse 済みの program・linked program・`ExpandedModule` の一覧を返す形に直し（今は import の無い root で
        `linked.unwrap_or(program)` として root を linked program に流用している。import の無い root で linked program を root の複製で返すか
        `Option` で返すかは実装で決めてよい。どちらも shim の中のことで観測は変わらない）、CLI は root の program を `charge_link_graph` に、
        linked program を compile に渡す。shim が root の node 数だけを返す形にはしない（VM に渡すために数え上げを crate の外へ公開する
        ことになり、Q4 = A の利点が消える）。
      - tree の `Evaluator::charge_link_graph`（private）も root の program の node 数と `ExpandedModule` の一覧の node 数の和を払う。
        root の node 数を引数で受け取るか root の program を受け取るかは Q4 の外で、実装で決めてよい（tree の 2 か所
        `link_import_free`・`begin_execution_from_graph` は root の `program` を持っている）。tree が今受け取る linked program は heap の
        `charge_linked_ast` にだけ使い、fuel の数え上げには使わない。
      fuel は生成した program（root と各 module を parse した program。import 文を含む）を数え、heap の `charge_linked_ast` は保持する
      linked program（import 文を含まない）を数える。入力が別なのは意図したもので、実装で同じ入力に揃えない。heap の課金は本スライス
      で変えない。import の無い root は linked program と root の program が同じなので、どちらの数え方でも値は同じである。
      context の展開済みの表にある module は展開されないので数えない（source の cache hit と同じ）。同じ `LinkedScript` を同じ context
      で 2 回 run すれば、root の分は run ごとに払う（root を run ごとに parse し直すので。source の課金と同じ）。
    - **link の台帳**: `Engine::link` で、root の `charge_source` の直後（resolver を呼ぶ前、import 0 件の経路でも）に root の
      node 数を払い、import の module は module 単体 parse が成功した直後（子の import を解決する前）にその module の node 数を払う。
      root の node 数は `Engine::compile` が parse したときに数えて `CompiledScript` に持たせる（compile 自体は払わない。下の
      「範囲外」と Q2 = C）。これで、同じ budget を `LinkRequest` と `ExecutionRequest` に渡した最初の run で、link の台帳と run の
      `Link` フェーズの execution の台帳が source と AST node に同じ fuel を払う（PR #494 の Q2 = A「同じ budget に対する判定が link と
      run で同じ数え方になる」と同じ形）。理由は、link と run の `Link` フェーズが同じ入力、つまり root の parse 済みの program と各
      module の単体 parse の program（どちらも import 文を含む）を数えることである（Q3 = A）。fresh な context の最初の run では新しく
      展開する module は graph の到達可能な全 module で、link が parse する module と一致する。同じ module への 2 回目の import 文は、
      両方の台帳で、それを含む program（root または親の module）の 1 node として数える（module の program は 1 回だけ数える）。
    `charge_link_graph` の AST node の fuel は 1 回の課金で、slice の残量を超える場合は §4.2 の超過（source・import の byte・count の
    上限と `MAX_AST_DEPTH` で有界）として扱う（fuel-bulk-charge-a・b の n を 1 回で払う課金と同じ。slice の使用量は台帳の commit 済み
    fuel の差分で数えるので、最初の slice に入る）。
  - **課金点の一覧（正の一覧。網羅を主張しない）**: 本スライスが source と AST node の fuel を払うのは、`charge_source`（両台帳）と、
    上の 2 つの位置の AST node の課金だけである。探し方: main `d6ea33f` で、parse の形（`Parser::new`・`.parse()`）と複製の形
    （`expand_from_graph`・`GraphModules::prepare`）と source の課金の形（`charge_source`・`charge_link_graph`）の 3 つで `src/` を
    探した（テストの中の parse を除く）。この一覧の外で AST を作る・複製する箇所は課金しない（既知のもの、網羅ではない: 下の
    「範囲外」の `Engine::compile`・`GraphModules::prepare` の cache hit の module の parse し直し・scheduler の `src/engine.rs:76` の
    compile の parse）。
  - **版**: `fuel_accounting_revision` を 4 → 5 にし（受理する版を `5` だけにする）、`BudgetConfig::standard` を `5` にする。既定
    `total_fuel` は代表 script 集合（「F-2 実装スライス」小節）を版 `5` で測り、通る最小の切りの良い値にする（今の 20,000,000 で
    通るなら変えない）。`language_revision` は変えない。
- **範囲外**:
  - `Engine::compile` の lex・parse の仕事を予算で止めること（Q2 = C）。facade の `compile`（`src/embedding.rs` の `compile_inner`）は
    budget も source の長さの上限も持たずに lex・parse し、scheduler の `Engine::compile`（`src/engine.rs:76`）も同じである。この穴は
    main に前からあり、本スライスは作りも広げもしない。root の AST node は上のとおり link と run の台帳で払うので node 数は fuel に
    現れるが、払うのは compile の仕事が済んだあとで、compile の仕事そのものは止まらない。[脅威モデル](threat-model.md) の用語の節は
    「実行」に root source の compile を含めるので、これは原則 3 の範囲に入る未実装である。本スライスでは `compile` の公開 API（目標の
    [組み込みAPI仕様](embedding-api.md) §4 の `CompileOptions` は `retain_source` だけ）を変えず、冒頭の未実装範囲の §4.1 の行に名前で
    残し、それを扱う後続のスライス `compile-parse-budget`（`slices.toml` に `todo`）へ回す。facade と scheduler の 2 つの `compile` は
    同じ原因（台帳を持たない lex・parse）なので、どちらも後続のスライスの範囲に入れる。どの手段（`CompileOptions` の budget・engine
    側の上限・目標の文の見直しなど）を採るかは、後続のスライスの設計 PR の判断の候補で決める（この決定は手段を決めていない）。
  - `GraphModules::prepare` が run のたびに graph の全 module を parse し直す仕事のうち、context の展開済みの表にあって展開しない
    module の分（source の cache hit と同じ扱い。module の source は link の台帳の上限で有界）。冒頭の未実装範囲の §4.1 の行の既知の
    例に挙げる（後続は未設計。`compile-parse-budget` の範囲には入れない。compile ではなく run の parse し直しで、払い手と cache の扱いが
    別の問題である）。
  - VM の bytecode compile の fuel。§4.1 の「その他のVM内部opcode dispatch 0」「lowering差をscriptのfuel差にしない」のとおり、
    bytecode の生成は fuel に入れない（tree に対応する仕事が無いので、入れると両 engine の fuel が食い違う）。
  - 一覧の外の UTF-8 の走査・copy（fuel-bulk-charge-b2）、登録 host function の serialize（fix-host-function-call-charge）、監査の
    serialize と `join` の要素の描画（未設計）は今の行のまま。
  - chunk 境界での slice yield（上の §4.2 の超過のとおり）。
- **受入基準**:
  - **FBCc-AT-01**（source の `ceil`）: AST node の数が同じで（行末のコメント `#` の長さだけが違う）root source の byte 長の
    `ceil(bytes / 64)` が k 違う 2 本の script の「成功する最小の上限 N」の差が k で、両 engine で一致する。import の module の source を
    同じように変えた 2 本も差が k で、同じ context で 2 回目の run（module は cache hit）では module の分を払わない。0 byte と、64 byte と
    65 byte の境界で 0・1・2 になる（`tests/differential.rs`）。
  - **FBCc-AT-02**（AST node）: 実行しない部分（呼ばない関数の body・`if false` の枝）の node の数だけが k 違い、source の byte 長の
    `ceil` が同じ（コメントで揃える）2 本の N の差が k で、両 engine で一致する。import の module の中の node も同じく数え、cache hit の
    module は 2 回目の run で数えない。import を含む script の期待値は、import 文の node を含む数え方（root と新しく展開した各 module
    の parse 済みの program の node 数の和。Q3 = A）で求め、linked program の node 数とは import 文の数だけ違うことを 1 ケースで確かめる
    （`tests/differential.rs`）。このケースは tree の経路と VM の経路（`Vm::charge_link_graph` に root の program を渡す facade の
    `run_vm_transactional` と、CLI の shim を通る経路）の両方で流し、どちらかが linked program を数えると N が import 文の数だけ小さく
    なって落ちることで、tree の `linked_program` と VM の root の program の取り違えを落とす（Q4 = A）。ここでの「CLI の shim を通る
    経路」は `tests/` の中で `src/main.rs` の組み立てを写したハーネス（`tests/vm_parity.rs:2285-2301`、`tests/differential.rs:1087`・
    `:1461`）で、`src/main.rs` の配線そのもの（`:906`・`:1020` で shim の戻り値の root の program を `charge_link_graph` に、linked
    program を compile に渡す）は通らない。そこで同じ import を含む script を CLI の binary にも流す（`tests/differential.rs`）:
    - file 実行: script と module を一時 directory に置き、binary を subprocess で tree と `--vm` の両方に流す。上限は legacy の
      環境変数 `TSUMUGI_MAX_STEPS`（`BudgetConfig::LEGACY_OVERRIDE_KEYS` の 1 つで `total_fuel` へ写る。`src/main.rs` の
      `LegacyBudgetEnv` が起動時に 1 回読み、file・stdin・REPL の全経路に適用する）で渡す。既存の `fbcb_min_fuel_cli`（FBCb-AT-04）と
      同じ形で、N で両 engine とも成功し、N − 1 で両 engine とも fuel の超過になり、stdout・stderr・exit code が一致することを
      確かめる。`src/main.rs:1020` の後で root の program と linked program を取り違えると、`--vm` だけ N が小さくなって落ちる。
      binary は run の前に `Engine::link` を同じ budget で通し、link の台帳は取り違えに関係なく正しく数えるので、script は run の `Run`
      フェーズで fuel を 1 以上払う形にする（root の import の後の文か、import する module の top-level の文。module の top-level の文は
      linked program の import の位置に入り、run の `Run` フェーズで払う）。link の台帳の fuel を L、run の `Run` フェーズの fuel を E、
      取り違えで減る分を d（import 文の数、1 以上）とすると、正しい N は max(L, L + E)、取り違えの N は max(L, L + E − d) で、E ≥ 1 なら
      N = L + E が取り違えの N を上回り、取り違えが N に出る（N を run の側で決めるため。E = 0 なら N が link の台帳の L で決まり、取り違えが
      N に出ない）。
    - REPL: 同じ形にできる。CLI は引数が無いと REPL になり（`src/cli_capability.rs` の `Source::Repl`）、tree・VM とも submission
      ごとに同じ `LegacyBudgetEnv` の budget を 0 から数える（`src/main.rs` の `execute_repl_submission`・`begin_repl_submission`）。
      stdin に import を含む 1 submission を流し（`--allow-import-root default=.` を付け、cwd を一時 directory にする。
      `tests/differential.rs` の `run_repl_process` に CLI 引数と cwd を渡せるようにする）、N では両 engine とも fuel の超過の診断を
      出さず、N − 1 では両 engine とも `  エラー:` の fuel の超過の診断を stderr に出して、プロンプトを除いた可視の出力
      （`repl_visible_lines`）・stderr・exit code が一致することを確かめる。REPL は超過でも session を続けるので、失敗は exit code では
      なく診断で見る。import を含む submission は `import "…"` の 1 行だけになり（import は top-level だけで後に改行か EOF を要する）、
      root の文を import の後に置けないので、import する module が top-level に 1 文以上を持つ形にする（run の `Run` フェーズで fuel を
      1 以上払う、つまり E ≥ 1 にするため。理屈は file 実行と同じで、REPL も submission ごとに `Engine::link` を同じ budget で通す）。
      `src/main.rs:906` の取り違えは `--vm` の REPL だけ N が小さくなって落ちる。
  - **FBCc-AT-03**（link の台帳）: `Engine::link` に `LinkRequest` の budget の `total_fuel` を N（root と import の source の `ceil` と
    AST node の和）で渡すと成功し、N − 1 は `LinkError::BudgetExceeded`（resource `Fuel`、phase `Link`）になる。N は同じ script の run の
    `Link` フェーズの execution の台帳の source と AST node の fuel（最初の run）と等しい。この等しさは、root に import 文が 1 文以上あり、
    module が子の import を持ち、同じ module への 2 回目の import 文がある script で確かめる（import 文の node を両方の台帳が数えること。
    Q3 = A）。module の source の fuel で超える場合は、その module の parse と子の import の resolver を呼ばない（`tests/` の link の受入試験）。
  - **FBCc-AT-04**: FBCc-AT-01・02 の各 script で N は両 engine とも成功、N − 1 は両 engine とも fuel の上限（resource `Fuel`。
    phase は最後に払う課金のもので、run が文を実行する script では `Run`）で失敗し、stdout・stderr・exit code が一致する。
    `max_single_source_bytes` と fuel の両方を超える source は、両 engine と link の台帳で §7.2 の順の `Fuel` の error になる。
    import を含む script の N は FBCc-AT-02 と同じく import 文の node を含む数え方で求める。§6.7 の差分テスト
    `tests/vm_parity.rs` に、source と AST node の課金を通るケース（import を含み、期待する fuel は import 文の node を含む数え方。
    このケースの VM の経路は `src/main.rs` の `execute_vm_with_path` を写したハーネス（`tests/vm_parity.rs:2285-2301`）で、
    `expand_for_cli` が返す root の program を `Vm::charge_link_graph` に渡す。ハーネスの写しの取り違えはここで落ち、`src/main.rs` の
    配線そのものの取り違えは FBCc-AT-02 の binary のケース（file 実行と REPL）で落ちる）を足し、`KNOWN_DIFFS` は 0 件のままである。
  - **FBCc-AT-05**: `BudgetConfig::standard` の `fuel_accounting_revision` は `5` で、`4` は execution 作成前に
    `UnsupportedFuelAccountingRevision(4)` で拒否される。既定 `total_fuel` で代表 script 集合が両 engine で成功し、各 script の消費
    fuel を実装 PR 本文に記録する。fuel の期待値を持つ既存テストを新しい課金へ更新して両 engine で緑で、watchdog の停止性ケースは
    fuel 上限が先に来る。`language_revision` は変わらない。
- **文書**（実装 PR）: §3.1 の本文の現在版（`5` と source・AST node の課金）、[次期意味論・実装決定](semantic-decisions.md)
  §17.7.3 の fuel の論理課金点、[言語仕様](language-spec.md) の「ステップ予算」の数え方、`src/budget.rs` の `ChargeKind`・
  `FuelSchedule`・`charge_source` の doc を合わせる。冒頭の未実装範囲の §4.1 の行は、正の一覧に「source（root・import）の
  `ceil(bytes / 64)`（`charge_source`、link と execution の台帳）と AST node の 1 / node（run の `Link` フェーズの root と新しく展開した
  各 module の parse 済みの program（import 文を含む）と、`Engine::link` の root・import の module。fuel-bulk-charge-c、版 `5`）」を足し、既知の例に上の「範囲外」の cache hit の module の
  parse し直しを「網羅ではない」と添えて足す（facade と scheduler の `Engine::compile` の文と、後続の列の compile-parse-budget は設計
  PR #672 で足したものを残す）。後続の列から「source・AST node は fuel-bulk-charge-c」を外し、「cache hit の module の parse し直しは
  未設計」を足す。「全数」「残りは〜だけ」のような、一覧の外に未課金が無いと読める文は書かない。[脅威モデル](threat-model.md)
  の逸脱一覧の TM-005 の行を、残りの範囲に合わせて直す。
- **想定の変更規模**: `src/` 約 250〜360 行（§14.1 の数え方で `#[cfg(test)]` とテスト・文書を除く。`ChargeKind`・`FuelSchedule`・版と
  既定値 約 30、`charge_source` の reservation と §7.2 の順 約 30、AST node の共有の数え上げ（`src/ast.rs`、worklist、`pub(crate)`）
  約 50〜70、tree と VM の `charge_link_graph` の AST node の課金（VM は root の `&Program` を受け取って中で数える。Q4 = A）と呼び出し元
  5 か所（tree 2・facade の VM 1・CLI の VM 2）の変更 約 35〜55、`expand_from_graph` で新しく展開した module の node 数を
  `ExpandedModule` に持たせる変更 約 10〜15、CLI 内部の shim 2 つ（`expand_for_cli`・`expand_for_repl`）の戻り値を root の program・
  linked program・`ExpandedModule` の一覧に直す変更と `src/main.rs` の 2 か所の受け取り 約 30〜45、`Engine::link` の root と module の
  AST node の課金と `CompiledScript` の node 数 約 30〜50、doc 約 30〜60）。tree と VM の課金を同じスライスで入れ（§14.1）、触る仕組みは
  compile・link の fuel の課金 1 つ（`charge_source` と AST node の数え上げは両 engine と link の台帳が同じ関数を通る）、受入基準 5。
  §14.1 の単独の上限（1000 行）にも、tree と VM の両方に当てる変更の上限（2000 行）にも収まる。1000 行を超える見込みになったら、
  実装に入る前に止めて報告する。
  - テストの追従（§14.1 の行数の外。head `6eaa51f`（main `d6ea33f` と同じ `tests/`・`src/vm.rs`）で `charge_link_graph(` の呼び出しを
    `grep` で数え直した。doc・コメントの言及は除く）: `Vm::charge_link_graph` の呼び出しは `tests/` に 14 ファイル 26 か所で、うち直接の
    呼び出しが 23 か所（どれも root の source の byte 長と `&[]` を渡す。`tests/differential.rs` 7・`tests/vm_parity.rs` 4・
    ほか 12 ファイル各 1）、shim 経由が 3 か所（`tests/differential.rs:1094`・`:1467`、`tests/vm_parity.rs:2301`。`expand_for_cli` の
    受け取りは `:1087`・`:1461`、`tests/vm_parity.rs:2292`）。`src/vm.rs` の `#[cfg(test)]` に 4 か所（`:5451`・`:5774`・`:6604`・
    `:6952`）。どの呼び出しも、第 1 引数の前に root の program（`&program`）を足す機械的な変更で、1 か所 1〜3 行（約 40〜60 行）。
    触るテストのファイル: `tests/cow_copy_journal.rs`・`tests/differential.rs`・`tests/for_iter_charge.rs`・`tests/for_iter_copy_order.rs`・
    `tests/fs_builtin_host_call_charge.rs`・`tests/fs_write_content_budgeted_render.rs`・`tests/join_replace_path_join_limit.rs`・
    `tests/list_dir_metadata_grant.rs`・`tests/print_newline_charge.rs`・`tests/random_input_robustness.rs`・
    `tests/rename_destination_delete.rs`・`tests/vm_builtin_call_lowering.rs`・`tests/vm_parity.rs`・`tests/while_condition_once.rs`、
    と `src/vm.rs` のテスト。ほかに fuel の期待値を持つテストの更新（FBCc-AT-05）がある。
  - 新しいテスト（§14.1 の行数の外）: FBCc-AT-02 の CLI の binary のケースは、file 実行が既存の `fbcb_min_fuel_cli` を使って
    約 30〜50 行、REPL が `run_repl_process` に CLI 引数と cwd を渡す変更と N・N − 1 の比較で約 40〜70 行（`tests/differential.rs`）。
  - root の program が手元にあるか（同じ head で各箇所を読んだ）: `tests/` の直接の呼び出し 23 か所は、どれも同じ関数（closure を含む）
    の中で呼び出しより前に root を parse して `program` を持つ（例 `tests/for_iter_charge.rs:30-33`、`tests/differential.rs:355-359`・
    `:1619-1621`、`tests/vm_parity.rs:2941-2944`）。`src/vm.rs` の `:5451`・`:6952` も前に持つ。`src/vm.rs` の `:5774` は呼び出しの後
    （`:5776`）で、`:6604` は呼び出しの後の `compile_repl_line(&parse(input))` の中で parse しているので、どちらも parse を呼び出しの前へ
    移してその program を渡す。shim 経由の 3 か所は shim の新しい戻り値の root の program を渡す。ただし `tests/vm_parity.rs:2292` の
    `expand_for_cli` が error を返す枝は root の program を受け取れないので、その枝ではその場で `source` を parse して渡す（link が成功した
    root なので parse は通る）。この枝では VM のハーネスが root を課金してから error を返し、tree の `link_import_free`
    （`src/eval.rs:1252-1262`）は課金の前に返るという main にある使用量の非対称に root の AST node が加わるが、既知の差として残し
    本スライスでは直さない（比較が使用量を見ないので観測されない）。
- **触る trust boundary と脅威**: B1（lexer・parser・linker。非信頼の source と import graph）。脅威は TM-005（CPU の占有）と TM-019
  （import graph を大きくして実行前に資源を使わせる）。本スライスで fuel に「現れる」（usage に数えられ上限の判定に入る）ことと、
  その仕事を fuel で「止める」（仕事の前に払い、超えればその仕事をしない）ことは分けて読む（main `d6ea33f` で確かめた順）:
  - link の台帳: source の fuel は module の UTF-8 検証と parse の前に払う（`charge_source`）ので、超えればその module の parse を
    止める。AST node の fuel は module 単体 parse の後に払うので、その module の parse の仕事は fuel に現れるが止まらず、超えれば子の
    import の resolver とそれより後の module の parse を止める。root の source と node は compile の後・resolver の前に払う。
  - run の `Link` フェーズ: root の parse し直し（`src/embedding.rs:3213`、REPL は `:993`）と `GraphModules::prepare` の全 module の
    parse は `charge_link_graph` より前にあるので、source と AST node の fuel はその仕事のあとに払う（現れるが、その parse は止めない）。
    超えれば start 以降の実行と、tree の `charge_linked_ast`・VM の bytecode compile を止める。run の parse し直しの仕事の大きさは、
    link の台帳の source・module の上限と `MAX_AST_DEPTH` で有界である。
  - `Engine::compile` の lex・parse は、どちらの台帳でも止まらない（上の「範囲外」、後続の `compile-parse-budget`）。
  実装 PR で TM-005・TM-019 の行を直すときも、この区別で書く（「parse が fuel で止まる」と一括りに書かない）。TM-AT-05 の「fuel N−1/N は完了、N+1 は
  `BudgetExceeded`」と TM-AT-19 の「import source byte、module 数、graph 総量の N−1/N/N+1」を、本スライスの範囲で FBCc-AT-01〜04 で
  確かめる。B2〜B6 は触らない（capability 判定・host function・audit sink の経路を変えない。resolver の呼び出しの順も変えず、fuel で
  超えた module の後の resolver を呼ばないことだけを FBCc-AT-03 で確かめる）。

**判断の記録**（設計 PR #672 の判断の候補 Q1・Q2、レビュー R1 の指摘 1 の Q3、レビュー R2 の指摘 1 の Q4。判断役が選択（PR #672）、Q1 = A・Q2 = C・Q3 = A・Q4 = A）:

- **Q1 = A（source の fuel と AST node の fuel を、link の台帳と execution の台帳の両方が同じ数え方で払う。source の fuel は共有の
  `charge_source` に入れ、AST node は run の `Link` フェーズの root と新しく展開した各 module の parse 済みの program（Q3 = A で
  linked program から改めた）と `Engine::link` の root・import の module で払う）**:
  `LinkRequest` と `ExecutionRequest` はそれぞれ有限の budget を持つ別の request で、どちらの `total_fuel` も、その台帳が上限を判定する
  仕事（link は import の module の読み込みと parse、run は root と graph の parse し直しと展開）に効く必要がある（[マニフェスト](manifesto.md)
  原則 3）。`charge_source` は link の台帳と tree・VM の `charge_link_graph` が同じ関数を通る（判断役が main `d6ea33f` で確かめた）
  ので、AST node を両台帳で同じ集合・同じ数え方で払えば、同じ script・同じ budget に対する判定が link と run、tree と VM で揃う
  （原則 5）。source の count・bytes を両台帳で数える既存の決定（[組み込みAPI仕様](embedding-api.md) §14 fix-link-request-budget-charge の
  Q1 = A・Q2 = A、PR #494）と同じ形で、台帳は別々なので 1 つの台帳が同じ分を 2 度数えることは無い。§4.1・§7・§7.2 とも合う。
  採らなかった案: D（link の台帳だけ）は、run が `LinkedScript` を別の budget で何度でも実行し、そのたびに root を parse し直す仕事が
  execution の fuel と usage から消える（原則 3・7。PR #494 の Q1 で B を外したのと同じ理由）。C（execution の台帳だけ）は、
  `LinkRequest` の budget の `total_fuel` が link の仕事に効かず、共有の `charge_source` に台帳ごとの例外が要る（原則 3・8）。
  B（それぞれが自分で行う parse の分だけ）は、同じ budget で link が通って run の `Link` フェーズで超えうる（root の node 数の分の
  ずれ。PR #494 の Q2 = A が source で避けた形）ので、原則 5 と既存の決定との一貫性で A に劣る。
- **Q2 = C（`Engine::compile` を本スライスでは変えず、未課金の範囲を冒頭の未実装範囲の §4.1 の行に名前で残し、それを扱う後続の
  スライス `compile-parse-budget` を `slices.toml` に `todo` で足す）**: `compile_inner` は source の長さの上限も台帳も持たずに lex・parse
  する。この穴は main に前からあり本スライスは広げないが、Q1 = A で root の node 数を link・run で払っても、払うのは仕事が済んだあと
  なので「compile の仕事を予算で止める」ことは直らない。[脅威モデル](threat-model.md) の用語の節は「実行」に root source の compile を
  含めるので、compile は原則 3 の外とは読めない（候補に書いた「root source は host の明示供給なので原則 3 の弱めには当たらない」は、
  TM-024 の文からは導けない）。main に前からある直し切らない穴は、逸脱一覧への記録と後続のスライスを `todo` で足す扱いが loop-guard
  §4.3 の形で、fuel-bulk-charge-b の一覧の外を fuel-bulk-charge-b2 へ回した扱いとも揃う。記録が spec の行だけだとループが拾う入口が
  無い（原則 9）。後続のスライスは未設計で、目標の API を変えるかどうかはその設計 PR の判断の候補で決める（この決定は `CompileOptions`
  に budget を足すことを決めていない）。採らなかった案: A（範囲外にして spec の行にだけ残す）は、原則 3 の範囲に入る穴を直す入口が
  `slices.toml` に無い。B（本スライスで `CompileOptions` に budget を足す）は、目標の章（公開 API）の変更を本スライスに入れ、触る
  仕組みが増えて loop-runbook §14.1 を超えうる（原則 8・9）。
- **Q3 = A（レビュー R1 の指摘 1。判断役が選択（PR #672）。run の `Link` フェーズの AST node の fuel は、linked program ではなく、root
  の parse 済みの program と、その execution で新しく展開した各 module の parse 済みの program（`GraphModule.program`。import 文を含む）
  を数える）**: `src/module.rs` の `expand_into` は import 文を linked program に入れず module の文で置き換え、`src/ast.rs` の AST の heap
  の走査（`ast_heap_size`・`ast_closure_body_sizes`）は `Stmt::Import` を 1 node として数える。import は top-level だけなので、linked
  program を数えると link の台帳との差は root と各 module の top-level の import 文の数ちょうどになり、FBCc-AT-03 の等しさと Q1 = A の
  理由が成り立たない。A は数える集合（§5.1 の AST node）を変えずに、link と run を同じ入力（root と各 module の parse した program）に
  する唯一の案である（原則 5）。run は root と module を実際に parse し直しているので、import 文の node も run が生成した node で、§4.1 の
  「AST node 生成 1 / node」の生成の側で数える形になる（原則 3）。変わるのは run 側の数える入力だけで、共有の数え上げ・`ChargeKind`・
  公開 API は変えない（原則 8）。採らなかった案: B（数え上げから `Stmt::Import` を外す）は、parse が生成する node を fuel から外し、
  §4.1 と §5.1 の集合に例外（heap は数えて fuel は数えない node）を作るので、原則 3 と既存の決定との一貫性・変更の小ささで A に劣る。
  C（数え方を変えず FBCc-AT-03 を「差は import 文の数」に書き換える）は、同じ budget で link が超えて run が通る形を残し、Q1 = A で B を
  外した理由（原則 5）と食い違う。
- **Q4 = A（レビュー R2 の指摘 1。判断役が選択（PR #672）。`Vm::charge_link_graph` は root の node 数ではなく root の parse 済みの
  `&Program` を受け取り、VM の中で共有の数え上げ（`src/ast.rs`、`pub(crate)` のまま）で数える）**: `tests/` の `Vm::charge_link_graph`
  の直接の呼び出しは tree（`Evaluator::run` → `link_import_free`）と VM の使用量を並べるハーネスで（`tests/differential.rs:183-186` の
  注記「tree と対称に root source を課金して比較を apples-to-apples にする」）、tree が root の node を払うなら VM 側も同じ数を払わないと
  比較が成り立たない。`tests/` は別 crate なので、呼び出し元が数を数えて渡す形では `pub(crate)` の数え上げを呼べない。A は数を VM の
  中で数えるので、呼び出し元が数を間違える・0 を渡す余地が無く、本番とテストが同じ数え上げを通る（原則 5、優先順位の表「一貫した
  意味論」「再現可能な検証」）。新しい pub の item は要らない（原則 8）。`Vm::charge_link_graph` は `pub mod vm` の low-level の関数で
  crate root の `pub use` に無く、引数の形の変更は [組み込みAPI仕様](embedding-api.md) §13.1 の記録の対象（crate root の公開型の形）に
  当たらない（前例は `root_source_bytes` を足した変更）。直接の呼び出しはどれも root の `program` を持つか、その場で parse できるので
  機械的に直せる（上の「想定の変更規模」）。採らなかった案: B（共有の数え上げを low-level module の `pub` にし、テストで数えて渡す）は、
  テストのためだけに公開面が 1 つ増え（原則 8）、呼び出し元が数を渡す形が残るので違う program の数や 0 を渡せる余地も残る。
  マニフェストには反しないが A に劣る。C（引数は数のままにし、テストは 0 を渡して期待値を直す）は、tree と VM の使用量の比較のずれを
  テストの側で吸収することになり、root の AST node の fuel について parity の確かめが効かなくなる（原則 5・原則 9、優先順位の表
  「再現可能な検証」）。
- **後続のスライス `compile-parse-budget` の決め方**（設計役が決めた。判断役の決定が設計役に任せた点）:
  - 題は手段を先取りしない（「`Engine::compile`（facade・scheduler）の root source の lex・parse の仕事を予算で止める」）。手段は
    その設計 PR の判断の候補に残す。
  - scheduler の `Engine::compile`（`src/engine.rs:76`）を範囲に含める。facade の `compile` と同じ原因（台帳を持たない lex・parse）で、
    分けると片方の入口だけが直り TM-024（load 経路の差で policy を迂回させない）の形の差が残りうる。cache hit の module の parse し
    直しは含めない（上の「範囲外」）。
  - `lineage` は付けない。`slices.toml` の定義の `lineage` は「前提の見直しや審査の引き継ぎで生まれたスライス」に付けるもので、この
    スライスは設計の判断（Q2 = C）から生まれ、どちらにも当たらない。付けると loop-guard §4.5 の「`lineage` のあるスライスは前提の
    見直しをせず 3 件目で `blocked`」が掛かるが、公開 API の判断を含みうるこのスライスで前提の見直しの機会を外す理由が無い。由来は
    `slices.toml` のエントリの直前のコメントに書く。
  - `order` は 63（fuel-bulk-charge-c の 56 の次で空いている番号のうち最小。57〜62 は他のスライスが使っている）。`depends_on` は
    fuel-bulk-charge-c（版 `5` の AST node の数え上げと `CompiledScript` の node 数の上に設計する）。

**設計時の注記**（main `d6ea33f` で確かめた。実装で読み違えやすい点）:

- CLI の VM の file/stdin（`src/main.rs:1030-1046`）は bytecode へ compile してから `charge_link_graph` を呼び、facade の
  `run_vm_transactional` と CLI の VM REPL は `charge_link_graph` の後に compile する。AST node の fuel は `charge_link_graph` の中で
  払うので、どの経路でも source の課金と同じ位置になる。compile の失敗（side table の上限など）と link の fuel の超過が同時に起きる
  script での error の順は、今の source の課金と同じく経路で違いうる。受入基準の script は compile が通るものにする。
- tree は `charge_link_graph` の後に `validate_program_depth`（`src/eval.rs:1505`）を、VM は compile の中（`src/compiler.rs:471`・`:487`）で
  同じ検査をする。AST node の fuel は両 engine とも深度の検査より前に払う形になる。深度の上限と fuel を同時に超える script は受入基準に
  含めない（root の深度は `Engine::compile` の `AstDepth` で先に止まる）。
- `charge_source` の fuel を `SourceCount`・`SourceBytes` と同じ reservation に入れると、§7.2 の順で fuel が先に primary になる。source・
  import の上限ちょうどの既存テスト（`tests/` の CAP-AT-17・LRB-AT-01 など）が小さい fuel で組まれていれば、期待する resource が変わり
  うるので、実装 PR で事実を確かめて更新する。
- link の台帳の `BudgetLedger::new(request.budget, ..)` は clock を持たず deadline を判定しない（PR #494 のとおり）。link の fuel の超過は
  `control_stop_to_link_error` で `LinkError::BudgetExceeded` に写る（今の source の超過と同じ写し方）。
- scheduler の handle 経路（`src/engine.rs` の `link_graph`）は、import があるときだけ facade の `Engine::compile`・`Engine::link` を
  evaluator の budget（`budget_config()`）の `LinkRequest` で呼び、import が無ければ link の台帳を作らずに空の graph を返す。したがって
  handle 経路の link の台帳の fuel は import のある script だけに掛かる（今の source の count・bytes の課金と同じ）。どちらでも
  execution の台帳は初回 poll の `begin_execution_from_graph` → `charge_link_graph` で払う。
- CLI は link と run に同じ budget を渡す（`src/main.rs` の 4 か所）ので、版 `5` では同じ source と AST node の fuel を link の台帳と
  execution の台帳でそれぞれ払う。台帳は別々なので、1 つの台帳が同じ分を 2 度数えることは無い。

##### fuel-bulk-charge-b2 実装スライス（fuel-bulk-charge-b の課金点の一覧の外の UTF-8 の copy と Dict・env の key の検索の fuel、版 5 → 6）

> 状態: **未実装**（設計のみ。2026-12-05 の設計 PR #692、main `e6e6b32` で確かめた）。進捗は
> [`slices.toml`](slices.toml) の `fuel-bulk-charge-b2` を正とする。fuel-bulk-charge-b の目覚めの前提の見直し（判断 #661-Q1 = A・
> #661-Q2 = A）で切り出した後続（`lineage = "fuel-bulk-charge-b"`）で、#667-Q1 = A で `input` の結果の copy もここへ回した。
> 範囲の分け方（判断の候補 Q1）、`track_result` を通らない結果の copy の払い方（Q2）、Dict literal の key の課金の位置（Q3）は
> 設計 PR の判断の候補に書き、判断役が選択（PR #692）、Q1〜Q3 = A。`input` の結果の copy の fuel を host-call triple の結果の内に置くか
> 外に置くか（Q4。設計 PR の審査の後に足した候補）も判断役が選択（PR #692）、Q4 = A。本小節はその選択（推奨案）のとおりに書いてある
> （小節末尾の「判断の記録」）。

§6.7 の VM parity フェーズの後の課金のスライスなので、loop-runbook §14.1 の「tree と VM を同じスライスで」の規則で設計する
（tree と VM の課金を同じ PR で入れ、同じ変更を両 engine に当てるものを触る仕組み 1 つと数え、受入基準に §6.7 の差分テスト
`tests/vm_parity.rs` への追加を含める）。fuel-bulk-charge-b の規則（Str を走査する操作は走査の前に走査しうる byte 長の
`ceil(bytes / 64)` を払う。新しい body の copy は body ごとに `ceil(bytes / 64)` を払う。scan と copy はそれぞれ数える。1 つの操作の中の
走査の回数は数えない）をそのまま当て、課金関数は b の共有のもの（`FuelSchedule::utf8_payload`・`BudgetLedger::charge_utf8_scan`・
`builtin_core::str_scan_bytes`）を使う。新しい課金の規則は作らない。

- **探し方**（#661-Q1 の「走査の形と copy の形の 2 種類以上」）: main `e6e6b32` の `src/value.rs`・`src/builtin_core.rs`・`src/builtin.rs`・
  `src/eval.rs`・`src/vm.rs`・`src/env.rs`・`src/budget.rs` の、`#[cfg(test)]` のテストモジュールより前の行を、次の 2 つの形で grep した。
  - 走査の形: `.chars()`・`char_indices`・`.matches(`・`.split(`・`.trim`・`to_uppercase`・`to_lowercase`・`.contains(`・`.parse`・
    `starts_with`・`ends_with`・`.find(`・`.cmp(`・`partial_cmp`・`==`（`Value` の `PartialEq`）・`.bytes()`、それに Dict（`BTreeMap<String, _>`）の
    key の検索（`.get(`・`contains_key`・`.insert(`）。
  - copy の形: `.to_string()`・`to_owned()`・`String::from`・`.clone()`（`String` を持つ値・map の複製）・`format!`・`collect::<String>`・
    `.into_owned`・`Value::str_constant(`・`Value::str_from(`。
  当たった行から、エラーの文言・監査の値・識別子（変数名・global 名。source の一部で fuel-bulk-charge-c の source の課金に入る）・
  数値の描画を除き、script の値の UTF-8 を走査・copy する行を残した。ただし「エラーの文言」として除いた行のうち、`catch` で束縛する error 値の
  `type`・`message` の copy とその index 式の結果は script の値になるので、除いてはいけなかった（設計 PR #692 の再審査（head `70e4bf2`）の
  引き継ぎで見つかった。下の表の最後の行）。探していないファイル: `src/lexer.rs`・`src/parser.rs`・
  `src/compiler.rs`・`src/module.rs`（source。fuel-bulk-charge-c）、`src/audit.rs`・`src/determinism.rs`（監査の serialize。範囲外）、
  `src/capability.rs`・`src/cli_capability.rs`（filesystem の path の検査。b の I/O の課金）、`src/embedding.rs`・`src/host_function.rs`・
  `src/engine.rs`・`src/scheduler.rs`（登録 host function の変換と handle 経路。範囲外）。grep の 2 つの形に当たらない書き方
  （例: trait の既定の実装の中の走査、`std` の関数の内部の copy）は探していないので、**この一覧も全数ではない**。冒頭の未実装範囲の
  §4.1 の行は正の一覧の形のまま保つ（#661-Q1）。
  - **洗い直し**（設計 PR #692 の再審査（head `b31c899`）の引き継ぎ。引き継ぎが 1 件ずつ挙がって往復が続いたので、同じ種類 ——
    String body を持つ値の、fuel・`charge_string`・heap の追跡を通らない copy —— を main `e6e6b32` で次の 2 つの形でまとめて探し直した）:
    - 型の形: `src/value.rs` の `Value` の各 variant と、その variant が直接持つ型（`TrackedStr`・`TrackedList`・`TrackedDict`・`FnDef`・
      `FnHeader`・`VmFnHeader`・`SharedValue`）の field のうち、`Rc` の外に `String`・`Vec<String>` を持つもの。`Value` は `#[derive(Clone)]`
      なので、そうした field は `Value::clone` のたびに copy される。当たったのは `Value::Error` の `error_type`・`message` と
      `Value::VmFn` の `name`・`params` の 2 つ（`Str`・`List`・`Dict` は `Rc<Tracked…>`、`Fn` の名前・引数は `Rc<FnDef>`、captured は
      `Rc<HashMap>` で、複製は handle の共有になる）。
    - 作る所の形: 上の 2 つの variant を作る行（`Value::Error {`・`Value::VmFn {` の grep。`src/` のテストモジュールより前）で、作るときに
      String body を copy して課金を通らないもの。当たったのは、表にすでにある `catch` の束縛（`src/eval.rs:3344`、`src/vm.rs:1709`）と、
      VM の `MakeClosure` が prototype の `name`・`params` を copy する所（`src/vm.rs:3211-3216`）。
    `Value::clone` を呼ぶ個々の行（変数の読み出し・stack の操作・collection への格納・COW の複製など）は数が多く、一覧にしていない。
    直し方は複製する行ではなく値の持ち方の側になる見込みなので、後続のスライスの設計で決める。探していないもの: `Value` の外の型
    （`RuntimeError`・監査の event・登録 host function の値・scheduler の型）、String でない body の複製（VmFn の `upvalues`・
    `retain_tokens` の `Vec` の複製など）、上の 2 つの形に当たらない書き方。**この洗い直しも全数ではない**。String でない body の
    複製は、ここで「種類が違う」として探さなかったが、設計 PR #692 の再審査（head `74341f4`）の引き継ぎで tree の `Fn` の `retain_tokens` と
    VmFn の `upvalues`・`retain_tokens` が挙がった。直し方が同じ値の持ち方なので、下の「洗い直し（2 回目）」で body の型を問わず探し直した。
  - **洗い直し（2 回目）**（設計 PR #692 の再審査（head `74341f4`）の引き継ぎ。引き継ぎが 1 件ずつ続いたので、「`Value::clone` で `Rc` の外の
    owned body（`String`・`Vec`・その他）が copy される箇所」と「closure を作るときの走査」を、`Value` の全 variant について型の形で一度に
    洗い直した。main `e6e6b32`（`src/` は本 PR の差分に無く head `74341f4` と同じ）の `src/value.rs:771-846` の `Value` の定義を読み、
    各 field の型が `Rc` の handle か、`Copy` の scalar か、`Rc` の外の owned body かで分けた。closure を作る所は `Value::Fn {`・`Value::VmFn {` の
    grep（`src/` のテストモジュールより前）で当たった行（`src/eval.rs:3599`・`:4065`、`src/vm.rs:3211`）から、作るときに呼ぶ関数を 1 段たどった）:

    | variant | field の型 | 複製（`Value::clone`）で copy する owned body | 作るときの copy・走査 | 判定 |
    |---|---|---|---|---|
    | `Int`・`Float`・`Bool` | `i64`・`f64`・`bool` | 無い（`Copy` の scalar） | 無い | 非該当 |
    | `Null` | なし | 無い | 無い | 非該当 |
    | `Str` | `Rc<TrackedStr>` | 無い（handle の共有） | `charge_string`・`track_result` の側（上の表と fix-str-result-heap-track） | 非該当（この洗い直しでは） |
    | `List`・`Dict` | `Rc<TrackedList>`・`Rc<TrackedDict>` | 無い（handle の共有。COW の複製 `detach_list`・`detach_dict` は要素の `Value::clone` を通り、要素側の行に入る） | 無い（課金は既存の `list_body`・`dict_body`） | 非該当 |
    | `Fn`（tree） | `id: FunctionId(u64)`・`def: Rc<FnDef>`・`captured: Rc<HashMap<…>>`・`header: Rc<FnHeader>`・**`retain_tokens: Vec<Rc<HeapToken>>`**（`:811`） | `retain_tokens` の `Vec`（長さは自分と transitive な内側の関数の数） | `FnDef` の `name`・`params` の copy（`src/eval.rs:3602-3603`・`:4068-4069`）と、`referenced_names`（`src/ast.rs:438`）・`closure_body_subtree_ptrs`（`src/ast.rs:995`）の本体の subtree の走査 | 該当（`retain_tokens`・`name`・`params` は fix-value-owned-string-clone、走査は fix-closure-creation-walk） |
    | `VmFn` | `id`・`arity: usize`・`chunk: Rc<Chunk>`・`header: Rc<VmFnHeader>`・**`name: String`**・**`params: Vec<String>`**・**`upvalues: Vec<SharedValue>`**・**`retain_tokens: Vec<Rc<HeapToken>>`**（`:818`・`:820`・`:823`・`:837`） | `name`・`params`・`upvalues`（長さは捕捉の数）・`retain_tokens`（長さは自分と transitive な子孫 prototype の数） | `MakeClosure` の `name`・`params` の copy（`src/vm.rs:3213`・`:3215`）と、`collect_retain_tokens`（`src/vm.rs:812-837`）の子孫 prototype の走査 | 該当（owned body は fix-value-owned-string-clone、走査は fix-closure-creation-walk） |
    | `Error` | **`error_type: String`**・**`message: String`**・`line: usize`（`:841-845`） | `error_type`・`message` | `catch` の束縛の copy（上の表と fix-str-result-heap-track） | 該当（複製は fix-value-owned-string-clone） |

    `Rc` の外の owned body を持つ variant は `Fn`・`VmFn`・`Error` の 3 つで、表の太字の field がすべてである（`Value` の定義の field の型の
    読みとして）。`upvalues` の各要素と `retain_tokens` の各要素は `Rc` の handle で、copy されるのは `Vec` の body（要素 1 つ 8 byte）である。
    VM の `MakeClosure` の upvalue の捕捉の loop は捕捉の数に比例するが、§5.1 の `vm_function` の 16 × upvalue と同じ数で、走査には数えなかった。
    探していないもの: `Rc` の中の型（`TrackedStr`・`TrackedList`・`TrackedDict`・`FnDef`・`FnHeader`・`VmFnHeader`・`Chunk`・`TrackedCell`）の
    中の field（handle の共有なので `Value::clone` では copy されない）、作るときに呼ぶ関数の 2 段目より先（closure を作る経路は、下の「洗い直し（3 回目）」で葉までたどった）、`Value` の外の型（`RuntimeError`・監査の event・登録 host function の値・scheduler の型）、`Value::clone` を呼ぶ
    個々の行の一覧（数が多い。直すのは値の持ち方の側）。**この洗い直しも全数ではない**。
  - **洗い直し（3 回目）**（設計 PR #692 の再審査（head `55bd23f`）の引き継ぎ。tree の `capture_referenced` の key の copy が挙がった。2 回目は
    作るときに呼ぶ関数を 1 段しかたどらなかったので、closure を作る経路（tree の `src/eval.rs:3590` の `Stmt::FnDef`・`:4059` の `Lambda`・
    `:1207` の `retain_tokens_for_body`、VM の `MakeClosure`（`src/vm.rs:3162-3225`））から呼ぶ関数を、`std`・`Rc`・`HashMap` の操作に着くまで
    （葉まで）たどり、copy・走査・保持で heap・fuel に数えないものを集めた。行番号は main `e6e6b32`（`src/` は本 PR の差分に無い））:

    | 経路 | 呼ぶ関数（葉まで） | 数えないもの | 判定 |
    |---|---|---|---|
    | tree | `allocate_function_id`（`src/eval.rs:1011`） | 無い（整数の加算） | 非該当 |
    | tree | `referenced_names` → `collect_referenced_names`（`src/ast.rs:438-460`。worklist で本体の AST を全部たどり、名前の `String` を `HashSet` へ copy） | 走査と名前の copy（その回の終わりに捨てる） | 既知（fix-closure-creation-walk） |
    | tree | `Env::capture_referenced`（`src/env.rs:355-363`）→ `get_cell`（`:341-348`）→ `visible_scopes`（`:252-256`）・scope の `HashMap::get` | **捕捉する名前の `String` を `captured` の key へ copy して instance ごとに保持**（heap の key の body と copy の fuel）。**名前ごとの scope の検索**（名前の数 × scope の深さ、名前の hash） | 該当（key の copy は fix-value-owned-string-clone、検索は fix-closure-creation-walk） |
    | tree | `new_fn_header` → `Value::new_tree_fn_header`（`src/value.rs:1065`）→ `Tracked::new_via_handle` | 無い（`tree_function` を live heap へ課金） | 非該当（ただし key の body は数えない。上の行） |
    | tree | `retain_tokens_for_body`（`src/eval.rs:1207`）→ `closure_body_subtree_ptrs`（`src/ast.rs:995`）・`retain_token_table` の `HashMap::get`・`Weak::upgrade` | 走査（body の数に比例）と `retain_tokens` の `Vec` | 既知（走査は fix-closure-creation-walk、`Vec` は fix-value-owned-string-clone） |
    | tree | `FnDef` の `name.clone()`・`params.clone()`（`body` は `Rc<[Stmt]>` の共有） | `name`・`params` の copy | 既知（fix-value-owned-string-clone） |
    | tree | `env_set` → `Env::set`（`src/env.rs:288-300`）→ `Value::new_cell`・`journal_scope_entry`・`created_cells.insert`・scope の `HashMap::insert(name.to_string(), …)` | **binding の名前の `String` を scope の key へ copy して保持**（cell の 32 byte だけを数える。closure に限らずすべての binding）。`created_cells` は既知（fix-journal-created-cells-heap-charge） | 該当（key の copy は未設計。下の「範囲外」）。再審査（`1623b13`）の引き継ぎで、`journal_scope_entry` の名前の copy・保持（下の「見つけたもの」の表）とともに fix-env-binding-name-copy へ回した |
    | VM | `frame.chunk.prototypes.get(i).cloned()`（`src/vm.rs:3166-3170`） | **`FunctionPrototype` の丸ごとの copy**（`name`・`params`・`captures` の `Vec`。その命令の終わりに捨てる） | 該当（fix-value-owned-string-clone） |
    | VM | `ensure_local_cell`（`src/vm.rs:2602`）→ `locals_cells` の伸長・`checkpoint_stack_slot`・`take_heap_binding`・`Value::new_cell`・`created_cells.insert`、`upvalue_cell`（`:2461`。`Rc::clone`） | `locals_cells` の `Vec` は frame ごとに slot 数まで伸びるだけで、作る回数には比例しない（数えないが本件の外）。`created_cells` は既知 | 非該当（この洗い直しでは） |
    | VM | `select_captured_names`（`src/vm.rs:2396-2418`）→ 二分探索・`Chunk::capture_name`（`src/chunk.rs:176`）・`globals` の `HashMap::contains_key` | **REPL の journal を張っている間、捕捉の名前の表の要素ごとの `globals` の検索**（名前の hash）。結果の `Rc<[u32]>` は `new_vm_fn_header` が 16 byte / 要素で数える | 該当（fix-closure-creation-walk） |
    | VM | `allocate_function_id`・`Value::new_vm_fn_header`（`src/value.rs:1077`） | 無い | 非該当 |
    | VM | `retain_tokens_for_chunk` → `collect_retain_tokens`（`src/vm.rs:812-837`） | 走査と `retain_tokens` の `Vec` | 既知（fix-closure-creation-walk・fix-value-owned-string-clone） |
    | VM | `prototype.name.clone()`・`params.clone()`・`chunk.clone()`（`Rc`） | `name`・`params` の copy | 既知（fix-value-owned-string-clone） |

    探していないもの: closure を作る経路の外の関数（呼び出し・`Value::clone` を呼ぶ個々の行・`return` での捕捉の解放など）、`Env::set` が
    closure の経路の外で呼ばれる場合の違い（本体の `let` など。key の copy は同じ形）、VM の `globals` の key・local の名前の持ち方（closure の
    経路の外）、`std` の関数の内部。**この洗い直しも全数ではない**。
- **見つけたもの**（`charge_string` も Str の走査の helper も通らないもの。行番号は main `e6e6b32`）:

  | 形 | 箇所 | 扱い |
  |---|---|---|
  | copy | Dict の COW の複製 `Value::detach_dict`（`src/value.rs:1185` の `(**dict).clone()`。key の body を全部 copy する。issue #647） | 範囲（Dict の key の copy） |
  | copy | index 代入 `d[k] = v` の key（`builtin_core::assign_index`、`src/builtin_core.rs:214` の `s.to_string()`。両 engine が通る） | 範囲（Dict の key の copy） |
  | copy | Dict literal の key（tree `src/eval.rs:2878`（式 frame の経路）・`:3998`（再帰の経路）、VM `OpCode::DictInsert` の `src/vm.rs:3445`） | 範囲（Dict の key の copy） |
  | copy | `input` の結果（`builtin_core::resolve_input`、`src/builtin_core.rs:1962` の `Value::str_constant(text)`。`track_result` を通らない。#667-Q1） | 範囲（結果の copy。Q2） |
  | copy | `args()` の各要素（tree `src/builtin.rs:579`、VM `src/vm.rs:4296` の `Value::str_constant(arg.clone())`。`Value::new_list` へ直接渡し `track_result` を通らない） | 範囲（結果の copy。Q2） |
  | copy | Str の index 式 `s[i]` の結果の 1 文字（tree `src/eval.rs:4159`、VM `src/vm.rs:3819` の `Value::str_constant(c.to_string())`。`track_result` を通らない） | 範囲（結果の copy。Q2） |
  | 走査 | Dict の key の検索: Dict の index `d[k]`（tree `src/eval.rs:4165`、VM `src/vm.rs:3826`）・`has_key`（`src/builtin_core.rs:328`）・Dict の `contains`（`:417`）・index 代入の key（`:219` の `contains_key`、`src/value.rs:1416` の `get`・`:1426` の `insert`）・Dict literal の key の挿入（tree `src/eval.rs:2895`・`:4004`、VM `src/vm.rs:3451`） | 範囲（key の検索。Q1） |
  | 走査・copy | `env(k)` の key（`builtin_core::resolve_env` の `normalize_ambient_env_key`（`src/builtin_core.rs:1882-1890`。Windows は `to_uppercase`、他は `to_string`）と snapshot の `get`、VM の `src/vm.rs:4236` の `to_string`） | 範囲（key の検索。Q1） |
  | 走査 | 値どうしの比較・等価判定: `TotalOrder::compare` の Str（`src/value.rs:571`）・`compare_budgeted` の Dict の key（`:641`・`:739`）・`Value` の `PartialEq` の Str（`:865`）・`BudgetLedger::values_equal` の Dict の key（`src/budget.rs` の `ka != kb`）。`==` / `<`・`sort` の比較・List の `contains`・Dict どうしの等価判定が通る | 範囲外（Q1） |
  | copy | `list_dir` の revision 0.20 以下の整列キー（`src/builtin_core.rs:2409` の `names.sort_by_key(\|v\| v.to_string())`。比較 1 回ごとに `Display` で描画する） | 範囲外（比較の一部。Q1） |
  | copy | `catch` で束縛する error 値の `type`・`message`（tree `src/eval.rs:3344`、VM `src/vm.rs:1709` の `to_string()`）と、index 式 `e["type"]`・`e["message"]` の結果（tree `src/eval.rs:4176`・`:4177`、VM `src/vm.rs:3837`・`:3838` の `Value::str_constant(….clone())`）。探し方で「エラーの文言」として除いていた（設計 PR #692 の再審査の引き継ぎ） | 範囲外（fix-str-result-heap-track。下の「範囲外」） |
  | copy | error 値の複製: `Value::Error` の `error_type`・`message`（`src/value.rs:841-845`）は `Rc` の外の `String` で、`Value::clone`（変数の読み出し・List や Dict への格納・引数渡し・`detach_list`（`:1164`）・`detach_dict` の要素の複製など）のたびに copy される（設計 PR #692 の再審査（`b31c899`）の引き継ぎ） | 範囲外（fix-value-owned-string-clone。下の「範囲外」） |
  | copy | VM の関数値の複製: `Value::VmFn` の `name`・`params`（`src/value.rs:818`・`:820`）も同じく `Value::clone` のたびに copy され、`MakeClosure`（`src/vm.rs:3211-3216`）も作るたびに prototype から copy する。§5.1 の `vm_function` は header（48 + 16 × upvalue）だけで、`name`・`params` はどこにも数えない（上の「洗い直し」で見つけた） | 範囲外（fix-value-owned-string-clone。下の「範囲外」） |
  | copy | 関数値の `Vec` の body の複製: tree の `Value::Fn` の `retain_tokens`（`src/value.rs:811`）と `Value::VmFn` の `upvalues`・`retain_tokens`（`:823`・`:837`）は `Rc` の外の `Vec` で、`Value::clone` のたびに copy される。§5.1 の `tree_function`・`vm_function`（`src/budget.rs:886`・`:891`）は `Rc` で共有する header に 1 回数えるだけ（設計 PR #692 の再審査（`74341f4`）の引き継ぎ） | 範囲外（fix-value-owned-string-clone。下の「範囲外」） |
  | copy | tree の関数値を作るたびの `FnDef` の `name`・`params` の copy（`src/eval.rs:3602-3603`・`:4068-4069`。`tree_function` に数えない。上の「洗い直し（2 回目）」で見つけた） | 範囲外（fix-value-owned-string-clone。下の「範囲外」） |
  | 走査 | closure を作るたびの code object の subtree の走査: VM の `MakeClosure` の `collect_retain_tokens`（`src/vm.rs:812-837`。設計 PR #692 の再審査（`74341f4`）の引き継ぎ）と、tree の `referenced_names`（`src/ast.rs:438`。名前の `String` を copy する）・`closure_body_subtree_ptrs`（`src/ast.rs:995`）（上の「洗い直し（2 回目）」で見つけた） | 範囲外（fix-closure-creation-walk。下の「範囲外」） |
  | copy | tree の closure を作るたびの捕捉する名前の copy: `Env::capture_referenced`（`src/env.rs:355-363`）が名前の `String` を instance ごとの `captured` の `HashMap` の key へ copy して保持する。`tree_function` は 1 entry 16 byte だけで key の body を数えず、copy の fuel も払わない。VM は捕捉を添字で持つので該当しない（設計 PR #692 の再審査（`55bd23f`）の引き継ぎ） | 範囲外（fix-value-owned-string-clone。下の「範囲外」） |
  | copy | VM の `MakeClosure` の prototype の丸ごとの copy（`src/vm.rs:3166-3170` の `.cloned()`。`FunctionPrototype` の `name`・`params`・`captures`。上の「洗い直し（3 回目）」で見つけた） | 範囲外（fix-value-owned-string-clone。下の「範囲外」） |
  | 走査 | closure を作るたびの捕捉の名前ごとの検索: tree の `get_cell`（`src/env.rs:341-348`。名前の数 × scope の深さ）と、VM の REPL の journal を張っている間の `select_captured_names`（`src/vm.rs:2396-2418`）の `globals` の検索（上の「洗い直し（3 回目）」で見つけた） | 範囲外（fix-closure-creation-walk。下の「範囲外」） |
  | copy | binding の名前の `String` を scope の `HashMap` の key へ copy して保持する分（tree の `Env::set`・`set_shared`、`src/env.rs:297`・`:308`。cell の 32 byte だけを数える。closure に限らない。上の「洗い直し（3 回目）」で見つけた） | 範囲外（fix-env-binding-name-copy。下の「範囲外」） |
  | copy | journal を張っている間の binding の名前の copy と保持: tree の `Env::journal_scope_entry`（`src/env.rs:190-217`）が呼ばれるたびに検索用の key を `name.to_string()` で作り（`:194`）、新しい（scope, 名前）の組では `seen_scope_entries` の key（`:209`）と `UndoEntry::ScopeEntry` の `name`（`:212`）として commit / rollback まで保持する。heap に数えるのは entry の 48 byte だけで、名前の body と copy の fuel は数えない（設計 PR #692 の再審査（`1623b13`）の引き継ぎ。上の「洗い直し（3 回目）」の表の `Env::set` の行で呼ぶ関数に挙げていたが、数えないものに入れていなかった） | 範囲外（fix-env-binding-name-copy。下の「範囲外」） |
  | copy | VM の journal を張っている間の binding の名前の copy と保持: `charge_scope_entry`（`src/vm.rs:2305-2323`）が呼ばれるたびに検索用の key を `name.to_string()` で作り（`:2309`）、新しい（scope, 名前）の組では `scope_entry_keys` の key（`:2319`）として commit / rollback まで保持する（heap は `rollback_journal_entry(0)` の 48 byte だけ）。同じ `register_global` が名前を `globals` の key として保持する分（`:2859`。`CAPTURED_CELL` の 32 byte だけ）も名前の body を数えない（設計 PR #692 の審査（`5e1970e`）の引き継ぎ） | 範囲外（fix-env-binding-name-copy。下の「範囲外」） |

  `charge_string` を通るので b で払っているもの（当たったが一覧に入れなかったもの）: `keys` の各 key（`src/builtin_core.rs:299`、結果の
  List が `track_result` で要素ごとに `charge_string` を通る）、`env` の結果の値（`resolve_env` の結果を両 engine が `track_result` に通す）、
  filesystem builtin の結果（`read_file`・`read_lines`・`list_dir`）、`split` の各要素など builtin の結果、文字列の連結 `+` の結果
  （tree `src/eval.rs:4284`・`:4288`・`:4291`、VM `src/vm.rs:4394`・`:4397`・`:4400` の `Value::str_constant(format!(…))`。呼び出し元が
  `eval_binop`・`binary_add` の結果を `track_result` に通す: tree は式 frame の経路 `src/eval.rs:2819`・再帰の経路 `:4039`、VM は
  `src/vm.rs:2935`）。`list_dir` の entry 名の検査（`is_valid_entry_name`）は b の I/O の response の課金に入る。**この列挙は例で、網羅ではない**
  （`track_result` か `charge_string` を通ると確かめた当たりの一部だけを挙げる）。

- **範囲**（判断役が選択（PR #692）、Q1〜Q4 = A）: 上の表の「範囲」の行を、b の共有の課金関数で、両 engine の同じ論理位置・同じ値で払う。
  - **Dict の key の copy**: key の String body を新しく作る copy 1 つごとに、その byte 長の `ceil(bytes / 64)` を払う（b の「body ごとに
    `ceil`」。key をまとめた byte 長に 1 回の `ceil` を取らない）。
    - `Value::detach_dict`: 共有 Dict の複製で、各 key の `ceil(bytes / 64)` の和を、今の `charge_elements(entry 数)` の後・`clone` の前に
      1 回で払う。`detach_dict` を通るすべての経路（index 代入の最初の書き込みなど）で同じ。一意所有で複製しないときは払わない。
    - `assign_index` の key（Dict のとき）: key の型の検査の後・`contains_key` の前に、key の検索（下）と key の copy の 2 つを払う
      （`ceil(key の byte 長 / 64)` を 2 回。b の `upper` の「走査と copy を別に払う」と同じ）。key がすでにあって上書きになる場合も、
      今の実装は key を copy するので払う。順は「key の型の検査 → 検索と copy の fuel → `max_collection_elements` の検査 → 複製
      （`detach_dict` の fuel を含む）→ 挿入」。
    - Dict literal の key: 1 組の key と value を挿入するたびに、key の検索と copy の 2 つを払う。位置は両 engine とも **value の評価の後、
      挿入の直前**（tree は式 frame の経路の挿入（`src/eval.rs:2895` の前）と再帰の経路の挿入（`:4004` の前）、VM は `DictInsert` の key の
      型の検査（`:3445`）の後・`contains_key`（`:3451`）の前）にする（判断 Q3 = A。下の「範囲外」の key の型検査の位置の行）。
  - **Dict・env の key の検索**（判断 Q1 = A）: Dict の key を検索する操作は、検索の前に key の byte 長の `ceil(bytes / 64)` を 1 回払う
    （`BTreeMap` の比較の回数（entry 数の対数）は数えない。b の「走査の回数は数えない」と同じで、課金は key の長さに比例する）。
    - Dict の index `d[k]`: b の Str の index 式と同じ位置（operation 1 と index の型の検査の後、検索の前）。VM は `str_index_scan_bytes`
      （`src/vm.rs:4569`）に Dict と Str の key の組を足し、`Index`・`IndexLocal` の今の `charge_str_index_scan` で払う。tree は
      `eval_index` の `Value::Dict` の枝で同じ値を払う。key が無く `null` を返す場合も払う。key が Str でなければ払わずに今の error。
    - `has_key(d, k)`・Dict の `contains(d, k)`: `builtin_core::str_scan_bytes` の表に `("has_key", [Value::Dict(_), Value::Str(k)])` と
      `("contains", [Value::Dict(_), Value::Str(k)])` を足す（key の byte 長）。b の Str の `contains` と同じ境界・同じ helper で払う。
    - index 代入と Dict literal の挿入の検索は、上の「Dict の key の copy」の 2 つのうちの 1 つとして払う。
    - `env(k)`: key は host へ渡す request の payload なので、b の filesystem builtin の path（`host_call_path_bytes`。`host_request_bytes` の
      counter には数えず、request の fuel には数える）と同じ扱いで、`HostCallAttempt` の後・Environment の authority の検査の前に、key の
      byte 長の `ceil(bytes / 64)` を 1 回払う（`charge_utf8_scan`）。拒否・key が無い場合も払う。正規化の copy（`normalize_ambient_env_key`）と
      VM の `to_string` は同じ 1 回に含める（1 つの操作の中の走査・copy の回数は数えない。b の `replace` と同じ読み）。`env` を host call の
      回数・byte の counter に数えない差（冒頭の逸脱一覧の `env`・`now`・`exit` の行）は変えない。
  - **`track_result` を通らない結果の String body の copy**（判断 Q2 = A）: `input` の結果・`args()` の各要素・Str の index 式の結果の 1 文字は、
    body ごとの `ceil(bytes / 64)` の fuel だけを払う（`charge_utf8_scan` と同じ `FuelSchedule::utf8_payload` の値。`StringAllocations`・
    `StringBytes` と heap は変えない）。位置は、`input` は今の `charge_input` の直後（受け取った後。`read_file` が response と結果の copy を
    別に払う #667-Q1 の 2k と同じ形になる）で、copy の fuel は `input` の結果の内に置く（判断 Q4 = A。判断役が選択（PR #692））。
    main の今の形（`resolve_input` → `charge_input` を `?` で順に呼ぶ）では `charge_input` の次の `?` の課金として足し、
    audit-host-boundary-scope（[決定性・監査仕様](determinism-and-audit.md)の同名の小節）が `input` の triple の結果を「入力の byte の
    課金までを含めた結果」とする形（課金を `and_then` でつないだ 1 つの `Result`）が先に入っていれば、その中の `charge_input` の直後に
    足す。どちらの形でも、copy の fuel は `charge_input` と同じ「`input` の受け取りに伴う課金」の側に入り、triple を出す実装では
    triple の結果に含まれる（copy の fuel で尽きた呼び出しは `charge_input` で尽きた呼び出しと同じく `HostError`・`error_code` は budget
    の kind。triple の外で払って `Success` の後に terminal にする形は採らない）。triple が未実装のあいだの止まり方は今の `charge_input`
    の超過と同じである。`args()` は `check_collection` の後・`Value::new_list` の前に要素ごとの和を 1 回、Str の index
    式は範囲の検査の後・結果の `str_constant` の前（範囲外の error では払わない）。EOF の `input`（`null`）は 0。
  - **版**: `fuel_accounting_revision` を 5 → 6 にし（受理する版を `6` だけにする。§3.1 の「課金表を変える変更は 1 つ上げる」）、
    `BudgetConfig::standard` を `6` にする。既定 `total_fuel` は代表 script 集合（「F-2 実装スライス」小節）を版 `6` で測り、通る最小の
    切りの良い値にする（今の 20,000,000 で通るなら変えない）。`language_revision` は変えない。
- **範囲外**:
  - **値どうしの比較・等価判定の走査**（判断 Q1 = A）: `==` / `<`・`sort` の比較・List の `contains`・Dict どうしの等価判定の中の Str・
    Dict の key の比較（上の表の「範囲外」の行）。fuel-bulk-charge-b の判断 Q1 = A と同じく、`src/value.rs` の比較（`TotalOrder`・
    `compare_budgeted`）・`BudgetLedger::values_equal`・`sort` という別の仕組みを触り、loop-runbook §14.1「触る仕組みは 1 つまで」を超える。
    今の課金（operation 1・per-element、`max_single_string_bytes` で有界）のまま、冒頭の未実装範囲の §4.1 の行に既知の例として残す。
    `list_dir` の revision 0.20 以下の整列キーの描画も同じ行に残す。設計のはじめは後続のスライスを足さず未設計としたが、設計 PR #692 の
    審査の引き継ぎ（loop-guard §4.3）で、この 2 つを直す後続のスライス fuel-bulk-charge-b3（`todo`、`lineage = "fuel-bulk-charge-b2"`）を
    足した。冒頭の §4.1 の行と chunk 境界の行の後続の列は、この 2 つについて b3 を指す。
  - **結果の String body の heap の追跡**: `input` の結果・`args()` の各要素・Str の index 式の結果は `track_result` を通らないので、
    `StringAllocations`・`StringBytes` と live heap に数えられていない読みになる（コードの読みだけで、実行では確かめていない）。本スライスは
    fuel だけを払い（判断 Q2 = A）、heap と counter は変えない（§5 の heap accounting の仕組みで、本スライスの仕組みと別）。設計 PR #692 の
    審査の引き継ぎ（loop-guard §4.3）で、冒頭の逸脱一覧にこの行（コードで確かめた）を足し、直す後続のスライス fix-str-result-heap-track
    （`todo`、`lineage = "fuel-bulk-charge-b2"`）を足した。実装 PR は実行で事実を確かめ、事実と違えば行を直す。本スライスは heap と counter を
    変えないので、done にする実装 PR でもこの行は消さない。
  - **`catch` で束縛する error 値の String body**: error 値を作る `type`・`message` の copy と、index 式 `e["type"]`・`e["message"]` の結果は
    `track_result` を通らず、fuel・heap・`StringAllocations`・`StringBytes`・`max_single_string_bytes` のどれにも現れない（上の表の最後の行。
    main に前からある穴で、本スライスは作っても広げてもいない。コードの読みだけで、実行では確かめていない）。本スライスの Str の index 式の
    結果の copy の fuel（判断 Q2 = A）は Str と Int の組だけで、error 値の index 式には払わない。設計 PR #692 の再審査（head `70e4bf2`）の
    引き継ぎ（loop-guard §4.3）で、冒頭の逸脱一覧に行を足し、冒頭の未実装範囲の §4.1 の行の既知の例に名前を足し、後続の
    fix-str-result-heap-track（`todo`）の範囲に足した（同じ `track_result` を通らない結果の String body の穴で、Str の index 式と同じ
    `eval_index` を触るため）。本スライスはこの行を消さない。
  - **error 値と VM の関数値の複製ごとの String body の copy**: 上の表の「error 値の複製」「VM の関数値の複製」の行。`Value::clone` のたびに
    `Rc` の外の `String`・`Vec<String>` が copy され、fuel の `ceil(bytes / 64)`・`charge_string`・live heap・`peak_heap_bytes`・
    `max_single_string_bytes` のどれにも現れない（List の body は要素 1 つを 32 byte と数えるだけ）。main に前からある穴で、本スライスは
    作っても広げてもいない（コードの読みだけで、実行では確かめていない）。直すには値の持ち方（body を共有するか、複製を課金・追跡するか）を
    変えることになり、`track_result` へ通す fix-str-result-heap-track とは仕組みが違うので、設計 PR #692 の再審査（head `b31c899`）の引き継ぎ
    （loop-guard §4.3）で、冒頭の逸脱一覧に行を足し、冒頭の未実装範囲の §4.1 の行の既知の例に名前を足し、後続のスライス
    fix-value-owned-string-clone（`todo`、`lineage = "fuel-bulk-charge-b2"`）を足した。本スライスはこの行を消さない。
    再審査（head `74341f4`）の引き継ぎで、String でない body（tree の `Fn` の `retain_tokens`、VmFn の `upvalues`・`retain_tokens`）の複製と、
    上の「洗い直し（2 回目）」で見つけた tree の関数値を作るたびの `name`・`params` の copy も、同じ値の持ち方の穴として同じ逸脱一覧の行と
    fix-value-owned-string-clone の範囲（title も合わせた）に足した。
    再審査（head `55bd23f`）の引き継ぎで挙がった tree の `capture_referenced` の key の copy と、上の「洗い直し（3 回目）」で見つけた VM の
    prototype の丸ごとの copy も、作るたびに owned body を copy して数えない同じ値の持ち方の穴（名前を共有するか、copy を課金・追跡するか）
    なので、同じ逸脱一覧の行と fix-value-owned-string-clone の範囲（title も合わせた）に足した。走査（fix-closure-creation-walk）に足さなかった
    のは、問題が走査の長さではなく instance ごとに保持する key の body で、tree の `FnDef` の `name`・`params` と同じ形だから。
  - **closure を作るたびの走査**: 上の表の「closure を作るたびの code object の subtree の走査」の行。VM の `collect_retain_tokens` と tree の
    `referenced_names`・`closure_body_subtree_ptrs` は budget を持たず、作る回数に比例する走査が fuel に現れない。main に前からある穴で、
    本スライスは作っても広げてもいない（コードの読みだけで、実行では確かめていない）。直すのは値の持ち方ではなく生成時の走査（link・compile の
    時点で code object ごとに 1 回求めて共有するか、走査を課金するか）で仕組みが違うので、設計 PR #692 の再審査（head `74341f4`）の引き継ぎ
    （loop-guard §4.3）で、冒頭の逸脱一覧に行を足し、冒頭の未実装範囲の §4.1 の行の既知の例に名前を足し、後続のスライス
    fix-closure-creation-walk（`todo`、`lineage = "fuel-bulk-charge-b2"`）を足した。本スライスはこの行を消さない。
    再審査（head `55bd23f`）の引き継ぎの「洗い直し（3 回目）」で見つけた捕捉の名前ごとの検索（tree の `get_cell`、VM の
    `select_captured_names`）も、作る回数に比例して budget を持たない生成時の走査なので、同じ逸脱一覧の行と fix-closure-creation-walk の
    範囲（title も合わせた）に足した。
  - **binding の名前の key の copy**: 上の表の「binding の名前の `String` を scope の `HashMap` の key へ copy して保持する分」の行。closure に
    限らずすべての binding に当たり、値の持ち方ではなく環境の持ち方の穴なので、closure の後続 2 本には足さず、冒頭の未実装範囲の §4.1 の行の
    既知の例に名前を足して未設計として残す。main に前からある穴で、本スライスは作っても広げてもいない（コードの読みだけで、実行では
    確かめていない）。
    再審査（head `1623b13`）の引き継ぎ（loop-guard §4.3）で、同じ `Env::set`・`set_shared` から呼ぶ `journal_scope_entry` が journal を
    張っている間に名前の `String` を copy し、`seen_scope_entries` の key と `UndoEntry::ScopeEntry` の `name` として保持する分が挙がった
    （heap は entry の 48 byte だけで名前の body を数えず、copy の fuel も払わない。§10・§5.1 の rollback journal entry）。scope の key の copy と
    同じ「環境が binding の名前を copy して保持する」穴なので、冒頭の逸脱一覧に行を足し、§4.1 の行の既知の例に名前を足し、scope の key の
    copy と合わせて後続のスライス fix-env-binding-name-copy（`todo`、`lineage = "fuel-bulk-charge-b2"`）を足した。journal の `created_cells` の
    heap の課金（fix-journal-created-cells-heap-charge）に足さなかったのは、そちらは cell の番地の集合の保持で、名前の body の copy・保持と
    数え方（名前の長さ）も直す所（名前を共有するか、copy を課金・追跡するか）も違うため。
    審査（head `5e1970e`）の引き継ぎ（loop-guard §4.3）で、VM の `charge_scope_entry`（`src/vm.rs:2305-2323`）が同じ形で名前を copy し
    `scope_entry_keys` の key として保持する分と、`register_global` が名前を `globals` の key として保持する分（`:2859`）が挙がった。tree と
    同じ穴なので、冒頭の逸脱一覧の journal の名前の行と §4.1 の行の既知の例に VM の分を足し、fix-env-binding-name-copy の範囲に VM を足した
    （tree と VM を同じスライスで扱う。loop-runbook §14.1）。本スライスは逸脱一覧の行を消さない。
  - **Dict literal の key の型検査の位置**: VM は key の型を value の評価の後に検査する（冒頭の逸脱一覧の行、fix-vm-dict-key-check-order
    （todo））。本スライスは key の検索と copy の fuel を両 engine とも挿入の直前に置くので、その差を広げない（判断 Q3 = A）。型検査の
    位置は fix-vm-dict-key-check-order で直す。
  - 探し方の 2 つの形に当たらない箇所、探していないファイル（上の「探し方」）。登録 host function の引数・結果の変換と監査の値の
    serialize、`join` の要素の描画、`Engine::compile` の lex・parse（今の §4.1 の行のとおり、それぞれの後続）。
  - chunk 境界（16 KiB）での slice yield。1 回の課金が slice の残量を超える場合は §4.2 の超過として扱う（`max_single_string_bytes`・
    `max_collection_elements` で有界）。`detach_dict` の key の和は entry 数と key の長さで決まる 1 回の課金で、冒頭の未実装範囲の chunk 境界の
    行の (1) と同じ扱いになる。
- **受入基準**:
  - **FBCb2-AT-01**: Dict の key の copy。key の byte 長だけが違う 2 本の script（key は変数から渡し、literal の評価の `charge_string` を
    混ぜない）の「成功する最小の上限 N」の差が、index 代入 `d[k] = v`（key が新しいときと既にあるときの両方）と Dict literal `{k: 1}` では
    key の byte 長 64・65・`64 × j` で 2・4・2j（検索と copy）、共有した Dict への最初の書き込み（`e = d` の後の `e["x"] = 1`）の
    `detach_dict` では `d` の key の `ceil(bytes / 64)` の和の差（例: 64 byte と 65 byte の key を 1 つずつ持つ Dict と、64 byte の key を
    2 つ持つ Dict で 1）で、両 engine で一致する（`tests/differential.rs`）。
  - **FBCb2-AT-02**: Dict・env の key の検索。Dict の index `d[k]`（key があるときと無いとき）・`has_key(d, k)`・Dict の `contains(d, k)`・
    `env(k)`（Environment を grant したとき・拒否したとき・key が無いとき）で、`k` の byte 長を 64・65・`64 × j` と変えると N が 1・2・j 増え、
    両 engine で一致する。key が Str でない Dict の index・`has_key` は検索の fuel を払わずに今の error になる（`tests/differential.rs`）。
  - **FBCb2-AT-03**: `track_result` を通らない結果の copy。`input` で受け取る行の byte 長だけが違い `ceil(bytes / 64)` が k 違う 2 本の N の差が
    2k（受け取った payload と結果の copy）、`args()` は各引数の byte 長 64・65・`64 × j` で要素ごとに 1・2・j 増える。Str の index 式 `s[0]` の N は、FBCb-AT-02 の既存テストの
    期待値より `s` の byte 長によらず 1 大きく（結果の 1 文字の copy）、範囲外の `s[len(s)]` は既存の期待値のまま
    `str_index_out_of_range` になる。両 engine で一致し、これらの script の `StringAllocations`・`StringBytes` と `peak_heap_bytes` は既存の
    期待値（版 `5` の main の値）から変わらない（`tests/differential.rs`）。
  - **FBCb2-AT-04**: FBCb2-AT-01〜03 の各 script で N は両 engine とも成功、N − 1 は両 engine とも fuel の上限で失敗し、stdout・stderr
    （line・trace を含む）・exit code が一致する。value が副作用を持つ Dict literal（`{k: print("side")}`）で key の fuel が最後の課金になる
    上限では、両 engine とも `side` を出力してから fuel の error になる（判断 Q3 = A）。`input` の N − 1 では copy の fuel で尽き、
    stdout・stderr・exit code が `charge_input` で尽きる上限（payload の byte 長の課金が最後になる上限）と同じ形になる。
    audit-host-boundary-scope の triple が main に入っていれば、copy の fuel で尽きるケースと `charge_input` で尽きるケースの
    `HostCallFinished` が両 engine とも同じ形（outcome `HostError`、`error_code` は budget の kind）で、terminal も同じになることを
    監査の event 列で確かめる（判断 Q4 = A）。triple が main に入っていなければ（audit-host-boundary-scope は issue #694 で設計し直しを待つ）、この確かめは audit-host-boundary-scope の側へ送る: 設計し直すときに、`input` の triple の結果に copy の fuel を含め、AHB 側の受入基準で copy の fuel で尽きた `input` の `HostError`（`error_code` は budget の kind）を確かめる。送り先は `docs/slices.toml` の audit-host-boundary-scope のエントリ直前のコメントに書いた（そのスライスの設計し直しで読まれる場所。`docs/determinism-and-audit.md` の小節はこの PR では変えない）。§6.7 の差分テスト `tests/vm_parity.rs` に Dict の key の
    copy・検索、`env`・`input`・`args()`・Str の index の結果のケースを足し、`KNOWN_DIFFS` は 0 件のままである。
  - **FBCb2-AT-05**: `BudgetConfig::standard` の `fuel_accounting_revision` は `6` で、`5` は execution 作成前に
    `UnsupportedFuelAccountingRevision(5)` で拒否される。既定 `total_fuel` で代表 script 集合が両 engine で成功し、各 script の消費 fuel を
    実装 PR 本文に記録する。fuel の期待値を持つ既存テスト（fuel-bulk-charge-b の FBCb-AT-02 の Str の index 式を含む）を新しい課金へ更新して
    両 engine で緑で、watchdog の停止性ケースは fuel 上限が先に来る。`language_revision` は変わらない。
- **文書**（実装 PR）: §3.1 の本文の現在版（`6` と本スライスの課金）と §3.1 の表の値、[次期意味論・実装決定](semantic-decisions.md)
  §17.7.3 の fuel の論理課金点、[言語仕様](language-spec.md) の「ステップ予算」の数え方、`src/budget.rs` の `FuelSchedule`・
  `fuel_accounting_revision` の doc を合わせる。冒頭の未実装範囲の §4.1 の行は正の一覧の形のまま、入った課金点に本スライスの分
  （Dict の key の copy と検索、`env` の key、`input`・`args()`・Str の index 式の結果の copy、版 `6`）を足し、既知の例から入ったもの
  （Dict の key の検索・`env` の key の lookup・`input` の結果の copy・Dict の key の copy）を消し、残る既知の例（比較・等価判定、`list_dir` の
  revision 0.20 以下の整列キー）は「網羅ではない」と添えて残す。後続の列の「一覧の外の UTF-8 の走査・copy は fuel-bulk-charge-b2」は、
  本スライスの分を消し、比較・等価判定と `list_dir` の revision 0.20 以下の整列キーの描画は fuel-bulk-charge-b3（`todo`）を指すまま
  残す（判断 Q1 = A で本スライスの範囲外。設計 PR #692 の審査の引き継ぎで b3 を足し、設計 PR の時点で後続の列を b3 へ書き直した）。
  冒頭の未実装範囲の chunk 境界の slice yield の行の後続の列の「fuel-bulk-charge-b3 の比較・等価判定」も、そのまま残す。冒頭の逸脱一覧の
  `input`・`args()`・Str の index 式の結果の heap の追跡の行と、`catch` で束縛する error 値の String body の行（どちらも fix-str-result-heap-track）と、error 値・VM の関数値の
  複製ごと・生成ごとの owned body の copy の行（fix-value-owned-string-clone）と closure を作るたびの走査の行（fix-closure-creation-walk）と journal の名前の copy・保持の行（fix-env-binding-name-copy）は消さず、§4.1 の行の既知の例の error 値の copy・関数値の copy・closure の走査・binding の名前の key の copy・journal の名前の copy も残す。「全数」「残りは〜だけ」のような、表の外に未課金が無いと読める文は書かない。
  [脅威モデル](threat-model.md) の逸脱一覧の TM-005 の行を、残りの範囲に合わせて直す。
- **想定の変更規模**: `src/` 約 170〜270 行（`detach_dict` の key の和 約 15、`assign_index` の検索と copy 約 15〜25、Dict literal の挿入の
  2 か所（tree の式 frame・再帰の経路、VM の `DictInsert`） 約 25〜40、Dict の index（tree の `eval_index`、VM の `str_index_scan_bytes`）
  約 15〜25、`has_key`・Dict の `contains` の表 約 5、`env` の key（両 engine） 約 15〜20、`input`・`args()`・Str の index の結果の copy
  （両 engine） 約 30〜45、版と既定値 約 10、doc 約 40〜70）。tree と VM の課金を同じスライスで入れ（§14.1）、触る仕組みは budget の
  byte の課金 1 つ（b の共有の課金関数を両 engine の境界・共有の関数から呼ぶ。比較・等価判定と heap の追跡は触らない）、受入基準 5。
  §14.1 の tree と VM の両方に当てる変更の上限（2000 行）に十分収まる。1000 行を超える見込みになったら、実装に入る前に止めて報告する。
- **触る trust boundary と脅威**: B2（capability dispatcher。`env` の key の fuel を Environment の authority の検査の前に、`input` の結果の
  copy の fuel を受け取った後に足す。authority の判定そのものと拒否の error は変えない）と B4（host adapter と OS の間。stdin から受け取った
  payload の copy の課金）。脅威は TM-005（loop・host call の連打で CPU を占有する）で、Dict の key の copy・検索と host から受け取った文字列の
  copy が fuel に現れ、TM-AT-05 の「fuel N−1/N は完了、N+1 は `BudgetExceeded`」が本スライスの範囲で成り立つことを FBCb2-AT-01〜04 で
  確かめる。B1（parser・linker）は source の課金を触らない。B3（host function registry）は登録 host function の変換を範囲外にしたので
  触らない。B5（audit sink）は監査の serialize を範囲外にしたので触らない。

**設計時の注記**（main `e6e6b32` で確かめた。実装で読み違えやすい点）:

- `assign_index`（`src/builtin_core.rs:186`）は tree（`src/eval.rs:2520`）と VM（`src/vm.rs:3864`・`:3881`）の両方が通り、`budget` を受け取る。
  key の検索と copy の fuel はこの関数の中で払えば両 engine が同じ位置になる。
- Dict literal は tree に 2 つの経路（式 frame の `pending_key`（`src/eval.rs:2878`）と再帰の `Expr::Dict`（`:3998`））がある。どちらも
  挿入の直前で払う（片方だけに入れると、式 frame で評価する場合と再帰で評価する場合で fuel が変わる）。
- VM の `IndexLocal` は `with_local_ref` の中で `eval_index`（`&self`）を呼ぶ。Dict の key の検索の fuel は b の Str の index 式と同じく、
  先に `str_index_scan_bytes` で byte 長を読んで払い、もう一度借りて検索する。Str の index 式の結果の copy の fuel は範囲の検査の後に
  払うので、`eval_index` の中で払えない VM では、範囲の検査と結果の作成を分けるか、結果が Str の 1 文字であることを返り値で知って
  払う（範囲外の error で払わない順を tree と揃える。FBCb2-AT-04 で確かめる）。
- `detach_dict` の key の和は、複製の前の map（`dict.data`）の key を数える。`Tracked::new` の heap の課金（`dict_body` の key の byte 長）とは
  別で、fuel だけを足す。
- `env` は tree（`src/builtin.rs:452` の前）と VM（`src/vm.rs:4244` の前）で `HostCallAttempt` の後に `resolve_env` を呼ぶ。key の fuel は
  その間に払う（`resolve_env` は budget を受け取らない）。

**判断の記録**（設計 PR #692 の判断の候補。判断役が選択（PR #692）、Q1〜Q4 = A）:

- **Q1 = A（Dict の key の検索と `env` の key は本スライスで払い、値どうしの比較・等価判定と `list_dir` の旧整列キーは今の課金のまま
  §4.1 の行の既知の例に残す）**: key の長さに比例する走査が fuel に現れ（[マニフェスト](manifesto.md)原則 3、優先順位の表「制御可能な
  最悪時負荷」）、fuel-bulk-charge-b の Str の index 式・Str の `contains` と同じ境界・同じ共有 helper（`str_index_scan_bytes`・
  `str_scan_bytes`）を両 engine が通るので値が揃う（原則 5、§4.1「同じ共有 `FuelSchedule` API」）。触る仕組みは budget の byte の課金
  1 つのまま（原則 8、loop-runbook §14.1）。比較・等価判定の未課金は main に前からある取り残しで、本スライスが作りも広げもせず、
  operation 1・per-element と `max_single_string_bytes` で有界で、§4.1 の行（正の一覧。#661-Q1）に名前で残るので記録から消えない
  （原則 9。fuel-bulk-charge-b の判断 Q1 = A と同じ線引き）。残す比較・等価判定に後続のスライスを置くかどうかは候補に無く、この判断では
  決めていない（審査で引き継ぎになれば loop-guard §4.3 の扱いになる）。設計 PR #692 の審査で引き継ぎになり、後続の fuel-bulk-charge-b3（`todo`）を足した。採らなかった案: B（比較・等価判定も本スライスで払う）は、
  `TotalOrder`・`compare_budgeted`・`values_equal`・`sort` という別の仕組みを足して §14.1 を超え、`lineage` を持つ本スライスをさらに
  分ける必要がある（原則 8・9）。C（key の検索も払わず版 6 を固定する）は、入力に比例する key の走査を fuel に現さないまま残し、
  fuel-bulk-charge-b の Str の index 式（#645-Q1）と扱いが分かれる。原則 3 に反しうるので選ばない。
- **Q2 = A（`input` の結果・`args()` の各要素・Str の index 式の結果の 1 文字は、body ごとの `ceil(bytes / 64)` の fuel だけを払い、
  `StringAllocations`・`StringBytes` と heap は変えない）**: 実際に起きる copy が fuel-bulk-charge-b の規則（body ごとに `ceil`、scan と
  copy は別）のまま fuel に現れ（原則 3）、`input` は `read_file` の 2k（#667-Q1 = A）と同じ増分になり、両 engine が同じ
  `FuelSchedule::utf8_payload` の値を払う（原則 5）。観測値の変更は fuel だけで、触る仕組みは 1 つのまま（原則 8）。heap に数えられて
  いない読みは、実装 PR で確かめて逸脱一覧に行を足すと範囲外に書いてあり、記録として残る（原則 9）。設計 PR #692 の審査で引き継ぎになり、逸脱一覧に行を足し、後続の fix-str-result-heap-track（`todo`）を足した。採らなかった案: B（heap と
  counter も同時に数える）は、heap の追跡の穴も同時にふさがる利点はあるが、§5 の heap accounting という別の仕組みと
  `StringAllocations`・`StringBytes`・`peak_heap_bytes` の観測値を同じスライスで変え、§14.1 を超える。#667-Q1 が B を退けた理由（小節に
  無い観測値の変更、箇所の追加で課金点を広げる形）と同じ広がりになる（原則 8・9）。マニフェストに反するとは見ていない。C（払わない）は、
  実際に起きる copy（`input`・`args()` の payload）を fuel に現さないまま残す。原則 3 に反しうるので選ばない。
- **Q3 = A（Dict literal の key の検索と copy の fuel は、両 engine とも value の評価の後・挿入の直前で払う）**: 両 engine の挿入の位置は
  同じなので、N − 1 の失敗（value の副作用の有無を含む）まで tree と VM が一致し（原則 5、§4.1「lowering 差を fuel 差にしない」）、冒頭の
  逸脱一覧の「key の型検査の位置」の差を広げない。検索の fuel は検索の前に払う fuel-bulk-charge-b の規則も保つ。
  fix-vm-dict-key-check-order（`todo`、order 116）を待たず、触る仕組みは 1 つのまま（原則 8、§14.1）で、FBCb2-AT-04 の
  `{k: print("side")}` で直接確かめられる（原則 9）。採らなかった案: B（VM の型検査の位置も本スライスで揃える）は、評価順という別の
  仕組みを取り込んで §14.1 を超え、PM が切ったスライスの境界（fix-vm-dict-key-check-order）を変える。C（fix-vm-dict-key-check-order の
  後に回す）は、order 116 の `todo` を待つあいだ本スライスが入れる key の copy・検索の課金が main に入らず、未課金の期間が延びる
  （原則 3 の方向に逆。原則 8）。B・C ともマニフェストに反するとは見ていない。
- **Q4 = A（`input` の結果の copy の fuel は `charge_input` の直後で払い、host-call triple の結果の内に入れる）**: 判断役が選択（PR #692）。
  audit-host-boundary-scope の小節（[決定性・監査仕様](determinism-and-audit.md)）は triple の結果を「`input` は入力の byte の課金まで、
  `env` は `track_result` までを含めた結果」と決めており、`env` の `track_result` は結果の String body の copy の課金なので、`input` に
  足す copy の fuel はその同じ種類の課金にあたる。同じ `input` の受け取りに伴う 2 つの課金（`charge_input` と copy）が同じ側に入り、
  止まり方はその小節の決め方（`Err` なら kind によらず `HostError`、`error_code` は budget の kind）にそのまま当たるので、監査の側に
  新しい規則を足さずに済む（spec の既存の決定との一貫性、原則 8）。fuel がちょうど尽きる呼び出しで、どの課金で止まっても同じ triple
  と terminal になり、両 engine が同じ論理位置で払う（原則 5）。止まった呼び出しが triple の上でも止まったと読める（原則 7）。
  audit-host-boundary-scope の実装（PR #693）は main に入っていない（issue #694）ので、位置は main の今の形を基準に書き、どちらが先に
  入っても同じ側に置かれる書き方にした（範囲の小見出し「`track_result` を通らない結果の String body の copy」）。採らなかった案: B
  （copy の fuel を triple の後で払う）は、同じ `input` の中で `charge_input` は triple の内、copy は外と分かれ、fuel の残りが 1 違う
  だけで同じ呼び出しの `HostCallFinished` が `HostError` になったり `Success`（＋ terminal の `BudgetExceeded`）になったりし、`env`
  とも食い違う。B が揃えようとする fs builtin の形（triple の後で response と `track_result` を払う）は fs の triple の決め方で、context
  builtin 5 つには audit-host-boundary-scope の小節が別の形を決めている。#667-Q1 の「2k と同じ形」は払う量の話で、triple の内か外かを
  決めていない。A・B ともマニフェストに反するとは見ていない。

##### fuel-bulk-charge-b3 実装スライス（値どうしの比較・等価判定の中の Str・Dict の key の走査と `list_dir` の整列の fuel、版 6 → 7）

> 状態: **未実装**（設計のみ。2026-12-06 の設計 PR #701 を、審査の疑いの needs-design issue #703 の判断 Q1 = A で設計し直した
> 設計 PR #704 を、さらに審査の疑いの needs-design issue #705 の判断 Q1 = A で設計し直した設計 PR #706。main `31a9124` で確かめた）。進捗は [`slices.toml`](slices.toml) の
> `fuel-bulk-charge-b3` を正とする。fuel-bulk-charge-b2 の設計 PR #692 の審査（manifesto-gate、head `188fb61`）の引き継ぎ (1)
> （loop-guard §4.3）で足した後続（`lineage = "fuel-bulk-charge-b2"`）。b2 の判断 #692-Q1 = A で b2 の範囲外にした、値どうしの比較・
> 等価判定の中の Str・Dict の key の走査と、`list_dir` の revision 0.20 以下の整列キーの描画を扱う。Str の比較 1 回の払い方（判断の候補 Q1）、
> 探し直しで見つけた箇所を範囲に入れるか（Q2）、`list_dir` の整列の比較の払い方（Q3）、共有 backing（同じ `Rc`）の Str の扱い（Q4）は
> 設計 PR の判断の候補に書いた。判断役が Q1〜Q4 = A を選んだ（判断役が選択（PR #701）。本小節末の「判断の記録」）。
> #701 は審査で原則 5 の疑い（`list_dir` の整列の fuel が adapter の列挙順に依る）になり、loop-guard §4.3 により閉じた。
> needs-design issue #703 で判断役が Q1 = A（`list_dir` の整列の fuel を、返った名前の列の整列後の並びだけで決まる価格にする）を選び、
> 「範囲」の `list_dir` の整列の項と FBCb3-AT-03 をその形にした（本小節末の「審査の疑いによる設計し直し（issue #703）」）。
> #704 は審査で原則 6・5 の疑い（`sort` の比較の途中で fuel が尽きたときに std の整列が panic しうる）になり、loop-guard §4.3 により閉じた。
> needs-design issue #705 で判断役が Q1 = A（失敗を返せる自前の安定マージソートで `SortCompare` と `SortKeys` の両方を整列する）を選び、
> 「範囲」に `sort` の整列の項を足し、FBCb3-AT-04 と冒頭の逸脱一覧の行をその形にした（本小節末の「審査の疑いによる設計し直し（issue #705）」）。
>
> **範囲は slices.toml の title より広い**（Q2 = A）: title は「Str・Dict の key と `list_dir` の旧整列キー」だが、本スライスの範囲は
> 下の「見つけたもの」の表と「範囲」に書いたもの（error 値どうしの等価判定、`sort`（revision 0.20 以下）の描画キーの比較、`list_dir`
> （revision 0.21 以降）の予算を持たない整列を含む）を正とする。スライスの目標（比較・等価判定の中の Str の走査の fuel）は変えない。

§6.7 の VM parity フェーズの後の課金のスライスなので、loop-runbook §14.1 の「tree と VM を同じスライスで」の規則で設計する（tree と VM の
課金を同じ PR で入れ、同じ変更を両 engine に当てるものを触る仕組み 1 つと数え、受入基準に §6.7 の差分テスト `tests/vm_parity.rs` への
追加を含める）。比較・等価判定の関数（`BudgetLedger::values_equal`・`TotalOrder::compare_budgeted`）と `sort`・`contains` の段階実行
（`builtin_core::bulk_step`）、`list_dir` の `dispatch_fs` は両 engine が同じものを通るので、課金をその中に置けば両 engine で同じ論理位置・
同じ値になる。fuel-bulk-charge-b の規則（Str を走査する操作は走査の前に走査しうる byte 長の `ceil(bytes / 64)` を払う。1 つの操作の中の
走査の回数は数えない）を比較 1 回に当て、課金関数は b の共有のもの（`FuelSchedule::utf8_payload`・`BudgetLedger::charge_utf8_scan`）を使う。
新しい課金の規則は作らない。例外は `list_dir` の整列で、比較 1 回ごとではなく、Q1 の値を使った整列後の並びだけで決まる価格を払う
（#703-Q1 = A。下の「範囲」の `list_dir` の整列の項。価格であって比較の実回数の上限ではない）。
`sort` の整列は、std の `sort_by` をやめて失敗を返せる自前の安定マージソートの共有の helper で行う（#705-Q1 = A。下の「範囲」の
`sort` の整列の項）。比較 1 回ごとに払う規則は変えず、比較の回数と組が std の実装ではなくこの helper の手順で決まるようにする。

- **探し方**（#661-Q1 の「走査の形と copy の形の 2 種類以上」に合わせ、比較の形と呼び出し口の形の 2 種類）: main `7319c16`（#701）の
  `src/value.rs`・`src/budget.rs`・`src/builtin_core.rs`・`src/builtin.rs`・`src/eval.rs`・`src/vm.rs`・`src/env.rs` の、最後の
  `#[cfg(test)]` より前の行を、次の 2 つの形で grep した。
  - 比較の形: `.cmp(`・`partial_cmp`・`sort_by`・`sort_by_key`・`sort_unstable`・`.dedup`・`binary_search`・`max_by`・`min_by`・`.eq(`、
    それに `==`・`!=` のうち `Value`・`String`・`&str` を比べる行（`len()`・数値・enum の比較を除く）。
  - 呼び出し口の形: 比較の入口 `BudgetLedger::values_equal`・`TotalOrder::compare_budgeted`・`TotalOrder::compare`・
    `NumericOrder::compare_relational`・`Value` の `PartialEq` を呼ぶ行と、それを呼ぶ builtin・演算子（tree の `eval_binop`、VM の
    `OpCode::Eq`・`NotEq` と `compare_lt` ほか）。
  探していないもの: `src/capability.rs`・`src/embedding.rs`・`src/audit.rs` の整列（mount・module id・監査の group など、script の値でない
  host 側のデータ）、Dict の key の検索（`BTreeMap` の `get`・`insert` の中の比較。fuel-bulk-charge-b2 で key の byte 長を払う）、`std` の
  関数の内部、2 つの形に当たらない書き方。**この一覧も全数ではない**。
  設計し直し（#703）の時点の main `31a9124` との差（#701 の後に入った audit-host-boundary-scope、PR #702）は、`git diff 7319c16 31a9124 -- src/`
  の足された行を同じ 2 つの形で grep し、script の値を比べる新しい箇所が無いこと（当たったのは builtin 名など host 側の文字列の比較だけ）を
  確かめた。下の表の行番号は main `31a9124` で確かめ直した。
- **見つけたもの**（Str・Dict の key・error 値の文字列を走査し、fuel の `ceil(bytes / 64)` を払わないもの。行番号は main `31a9124`）:

  | 箇所 | 通る操作 | 扱い |
  |---|---|---|
  | `BudgetLedger::values_equal` のスカラーの枝（`src/budget.rs:2336` の `a != b` → `Value` の `PartialEq` の Str（`src/value.rs:865`）） | `==` / `!=`（tree `src/eval.rs:4371`・`:4378`、VM `src/vm.rs:3032`・`:3048`）、List の `contains`（`src/builtin_core.rs:748`）、List・Dict の中の要素 | 範囲 |
  | `values_equal` の Dict の key の比較（`src/budget.rs:2327` の `ka != kb`） | Dict どうしの `==` / `!=`・`contains` | 範囲 |
  | `values_equal` のスカラーの枝の error 値（`PartialEq` の `Value::Error`、`src/value.rs:878-890` の `error_type`・`message` の比較） | error 値どうしの `==` / `!=`・`contains` | 範囲（Q2。探し直しで見つけた） |
  | `TotalOrder::compare_budgeted` の Str（`src/value.rs:657` の `_ => Ok(Self::compare(a, b))` → `:571`）と Dict の key（`:641`） | `sort`（revision 0.21 以降）の比較の段（`src/builtin_core.rs:784`） | 範囲 |
  | `sort`（revision 0.20 以下）の描画キーの比較（`src/builtin_core.rs:812` の `keyed.sort_by(\|a, b\| a.0.cmp(&b.0))`） | `sort`（revision 0.20 以下） | 範囲（Q2。探し直しで見つけた。描画そのものは範囲外） |
  | `list_dir` の整列（`src/builtin_core.rs:2640` の `names.sort_by(TotalOrder::compare)`、revision 0.21 以降。予算を持たない比較） | `list_dir`（revision 0.21 以降） | 範囲（Q2・Q3。探し直しで見つけた） |
  | `list_dir` の整列（`src/builtin_core.rs:2642` の `names.sort_by_key(\|v\| v.to_string())`、revision 0.20 以下。比較 1 回ごとに 2 つの名前を描画する） | `list_dir`（revision 0.20 以下） | 範囲（Q3） |

  `<` / `>` / `<=` / `>=` は数値（Int・Float）だけを比べ、Str を含む組は比べずに `comparison_type` の error になる（tree `src/eval.rs:4344-4389`、
  VM `src/vm.rs:4711` の `compare_lt` ほか。`NumericOrder::compare_relational` は数値でない組に `None` を返す）。Str を走査しないので範囲に
  入らない（冒頭の未実装範囲の §4.1 の行の既知の例の「`==` / `<`」の `<` は、実装 PR の文書の更新で外す）。`TotalOrder::compare` の
  List・Dict の再帰（`compare_seq`・`compare_dict`、`:707`・`:729`）は、予算を持たない呼び出し口が `list_dir` の整列（要素は常に Str）だけ
  なので、`list_dir` の行に含めた。`TotalOrder::compare` の Fn・Error の帯は内容を見ずに `Equal` を返すので走査しない。
- **範囲**（Q1〜Q4 = A、推奨案）:
  - **Str の比較 1 回の払い方**（Q1 = A）: 2 つの Str（Dict の key、error 値の `error_type`・`message` を含む）を比べる 1 回ごとに、比べる前に
    `ceil(min(左の byte 長, 右の byte 長) / 64)` を払う（`charge_utf8_scan(min)`）。走査しうる byte 長は短い方で決まる（辞書式の比較も等価判定も
    短い方の終わりまでで決着する）。等価判定で長さが違って実際には走査しない場合も、順序の比較と同じ値を払う（値は中身によらず 2 つの
    長さだけで決まる）。
  - **共有 backing**（Q4 = A）: 同じ `Rc` を指す 2 つの Str（`PartialEq` の `Rc::ptr_eq` の近道）も、長さで同じ値を払う（近道で走査を省くのは
    今のまま）。fuel が値の共有の有無（engine の lowering・COW の経路で変わりうる）に依らないようにする。List・Dict の backing の共有を
    `values_equal` が枝刈りして払わない今の規則（REV-001）は変えない。
  - **`values_equal`**（`==` / `!=`・List の `contains`・要素の再帰）: スカラーの枝で、両方が Str なら Q1 の値を、両方が error 値なら
    `error_type` の組と `message` の組のそれぞれの Q1 の値の和を、`a != b` の前に払う。Dict の枝では key の組ごとに、今の node の
    `charge_fuel(1)` の後・`ka != kb` の前に key の組の Q1 の値を払う。型が違う組・数値・Bool・Null・関数値は払わない（走査しない）。
    List の `contains` は `bulk_step` の `Contains` が要素ごとに `values_equal` を呼ぶので、同じ値が要素ごとに入る。
  - **`compare_budgeted`**（`sort` の revision 0.21 以降の比較の段）: Str の帯の組（今は `_ => Ok(Self::compare(a, b))` に落ちる）で Q1 の値を
    払ってから比べる。Dict の枝では key の組ごとに、今の `charge_fuel(1)` の後・`kx.cmp(ky)` の前に払う。
  - **`sort`（revision 0.20 以下）の描画キーの比較**: `SortKeys` の整列の比較 1 回ごとに、比べる前に 2 つの描画キー（`String`）の Q1 の値を
    払う。整列は下の「`sort` の整列」の helper で行う（std の `sort_by` に失敗しうる comparator を渡さない。#705-Q1 = A）。描画キーを作る
    `render_display` の課金は変えない。
  - **`sort` の整列**（#705-Q1 = A）: 失敗を返せる自前の安定マージソートを `builtin_core` の共有の helper にする。比較関数は
    `Result<Ordering, ControlStop>` を返し、helper は最初の `Err` でその場で整列をやめてその `ControlStop` を返す（以降の比較をしない）。
    `BulkPhase::SortCompare`（revision 0.21 以降、比較は `compare_budgeted`、今は `src/builtin_core.rs:780` の `sorted.sort_by`）と
    `BulkPhase::SortKeys`（revision 0.20 以下、比較は描画キーの Q1 の値を払ってから `String::cmp`、今は `:812` の `keyed.sort_by`）の両方を
    この helper で整列し、`SortCompare` の「最初の `ControlStop` の後は `Equal` を返す」comparator（`:778-792`）は消す。
    - 安定性: merge で左右の先頭が `Equal` なら左（元の並びで前）を先に取る。同じ全順序による安定整列の結果は一意なので、`sort` の結果の
      並び（言語の挙動）は今と同じである（revision 0.20 以下は今の `sort_by_key(to_string)` 相当と同じ並び）。
    - 比較の回数と組: helper の手順（分割の仕方と merge の順）と入力の並び（script の値）と比較の結果だけで決まり、std の実装（toolchain の
      版。MSRV 1.97 と CI の stable）に依らない。要素 n の比較の回数は `n × ceil(log2 n)` 以下である。手順は実装 PR で決めて helper の doc に
      書き、fuel の値の一部になるので、後で手順を変えるときは `fuel_accounting_revision` を上げる（§3.1）。要素 3 つ以上の `sort` の比較の回数・
      組は今（std）と変わりうるので、fuel の値が変わる。本スライスが上げる版（6 → 7）の中で扱う（FBCb3-AT-05）。
    - 中断可能にはしない。比較の段は今と同じ 1 段で、途中で yield しない（冒頭の逸脱一覧の `sort` の行、fuel-bulk-chunk-yield の Q3 = A の
      §4.2 の有界な超過のまま）。
    - helper は要素を clone せず move する（要素の型 `T` に `Clone` を求めない。作業用の Vec との間で要素を動かす、または添字の列を
      整列して最後に要素を並べ替える。どちらにするかは実装 PR で決めて helper の doc に書く）。`SortKeys` の要素は `(String, Value)` で
      （`src/builtin_core.rs:803` の `keyed.push`）、clone する helper だと描画キーの body を merge の段ごとに複製し、fuel・heap を払わない
      仕事になるからである。merge の作業領域は要素 n 個（`max_collection_elements` で有界）分の move で（`SortKeys` の描画キーの body を
      複製しない）、std の `sort_by` が内部で確保する作業領域と同じ程度である。fuel・並び・比較の回数はこの書き方に依らない。
      再帰で書くなら深さは `ceil(log2 n)` 以下で、要素の値の入れ子の深さには依らない（入れ子は
      比較関数の側の `compare_budgeted` が今のとおり扱う）。heap の課金は今と同じく増やさない（`SortCompare` の整列の前の clone と結果の `Tracked::constant` も
      今のまま）。
    - fuel が尽きると helper は止まり、`bulk_step` は今の `SortCompare` の整列の後と同じく `to_error` で error に写す。整列は script の
      List の copy の上で行うので、途中で止まった並びは script から見えない。panic・内部障害にはならず、両 engine とも `BudgetExceeded` に
      なる（main `31a9124` の `SortCompare` は、21 要素以上の List で比較の途中に尽きると std の整列が panic しうる。冒頭の逸脱一覧の行）。
    - `list_dir` の整列（`TotalOrder::compare`、失敗しない全順序）は std の `sort_by` のままでよい（払う量は整列の後に価格として数える。
      下の `list_dir` の項）。
  - **`list_dir` の整列**（Q3 = A）: revision 0.20 以下の `sort_by_key(|v| v.to_string())` をやめ、revision 0.21 以降と同じ比較（Str の
    コードポイント順）で整列する。要素は常に Str で、Str の `Display` は中身そのもの（`src/value.rs:1479`）なので、並びは今と同じである
    （コードのコメント「実効順序はコードポイント順で両 revision 同一」）。
    **払う量は、比較を実際に行った回数と組ではなく、返った名前の列の整列後の並びだけで決まる式にする**（#703-Q1 = A）。整列の後の
    並びを `s_1, …, s_n`（n は返った名前の数）として、
    `list_dir の整列の fuel = (Σ_{i=1}^{n-1} ceil(min(len(s_i), len(s_{i+1})) / 64)) × ceil(log2 n)`（n ≤ 1 なら 0。len は byte 長）
    を払う。隣り合う組ごとの値は Q1 の値と同じ式である。整列の後の並びは、返った名前の列（多重集合）をコードポイント順に並べたもので、
    adapter が返した順に依らずに決まる。公開 trait `DirectoryHandle` の adapter は同じ名前を 2 回返しうる（`is_valid_entry_name`、
    `src/builtin_core.rs:2694`、は重複を見ない）が、同じ名前が並んでも整列後の並びは一意なので、順に依らないことは変わらない（根拠を
    OS の directory の名前の一意性には置かない）。std の整列の比較回数（toolchain の版）にも依らない。整列は今のまま行い、終わってから
    この式で量を数えて `FsDispatch` に持たせ（`dispatch_fs` は予算を持たない）、両 engine が `charge_host_response_bytes` の直後・
    `track_result` の前に 1 回で払う（tree `src/builtin.rs:375-379`、VM `src/vm.rs:4262-4275`）。和と積は飽和演算にする（`u64`。既存の
    `host_call_response_bytes` の和と同じ）。
    **この値は価格であって、比較の実回数の厳密な上限ではない**。Q1 の値（隣り合う組の `ceil(min / 64)`）を使うが「比較 1 回ごと」に
    払う規則ではなく、`list_dir` の整列だけの価格である（上の「新しい課金の規則は作らない」は、Q1 の値と払う位置を新しく作らないという
    意味で、この価格の式は本項だけの決まりである）。実際の比較の数・組が式より多い分の CPU は、名前の数の上限で抑えられた §4.2 の有界な
    超過になる。main（`31a9124`）は `list_dir` の整列に 1 も払っていない（課金は host call 1 回と response bytes だけ、
    `src/builtin_core.rs:1324-1342`）ので、main より悪くはならない。整列は host call の結果を作る中にあるので、整列の仕事は払う前に
    行う（fuel-bulk-charge-c の source・AST node と同じ「仕事のあとに払う」形。超過は §4.2 の有界な超過）。整列の前に効いている抑えは
    名前の数の上限（`check_collection_size(…, max_collection_elements)`、`src/builtin_core.rs:2619-2634`）だけである。response bytes の
    課金は整列の後にあるので、名前の合計の byte 長が response bytes の上限で抑えられるのは整列の後（事後）で、整列の時点の抑えではない。
    列挙・整列の前で止める点は fix-list-dir-bounded-entries（todo）の範囲として残る。監査の host-call triple（`fs_host_call_triple`）と整列の位置は変えない。
  - **版**: `fuel_accounting_revision` を 1 つ上げ（設計時点の main では 6 → 7。先に版を上げるスライスが入っていれば、その次の値）、受理する
    版を新しい版だけにする（§3.1）。`BudgetConfig::standard` を新しい版にする。既定 `total_fuel` は代表 script 集合（「F-2 実装スライス」
    小節）を新しい版で測り、通る最小の切りの良い値にする（今の 20,000,000 で通るなら変えない）。`language_revision` は変えない。
- **範囲外**:
  - `sort`（revision 0.20 以下）の描画キーと `join` の要素の描画（`render_display`）の UTF-8 の copy の fuel。冒頭の未実装範囲の §4.1 の行の
    「`join` の要素の描画の per-element の fuel」と同じ描画の穴で、比較とは別の仕組み（描画）なので本スライスでは扱わない。
  - chunk 境界での slice yield。`sort` の比較の段は 1 段で実行し（冒頭の逸脱一覧の `sort` の行）、本スライスの比較の fuel もその 1 段の
    有界な超過（§4.2）に入る。List の `contains` は 256 要素の chunk ごとに yield 可能点があり、本スライスで Str・Dict・error 値の要素の
    等価判定が fuel を払うようになるので、それらの要素では slice fuel の消費が chunk 境界で見えるようになる（数値・Bool・Null の要素は
    今のまま払わない）。冒頭の未実装範囲の chunk 境界の行の (2) は、実装 PR で事実を確かめて書き直す。
  - `list_dir` の列挙の上限（fix-list-dir-bounded-entries（todo））。本スライスは整列だけを触り、列挙・`max_entries` は変えない。
  - 探し方の 2 つの形に当たらない箇所と、探していないもの（上の「探し方」）。
- **受入基準**:
  - **FBCb3-AT-01**: `==` / `!=` の Str。同じ byte 長の 2 つの Str（変数から渡し、literal の評価の `charge_string` を混ぜない）の byte 長を
    64・65・`64 × j` と変えると、「成功する最小の上限 N」が 1・2・j 増える。長さの違う 2 つの Str（例: 64 byte と 200 byte）では短い方で
    決まる（1）。同じ値を代入した 2 つの変数（`let b = a` の後の `a == b`）と別々に作った同じ中身の Str で N の差が同じ（Q4 = A）。両 engine
    で一致する（`tests/differential.rs`）。
  - **FBCb3-AT-02**: collection の中の比較。Dict どうしの `==` で key の byte 長 64・65 の差が 1、Str の要素を持つ List の `contains`（見つから
    ない場合）で要素ごとの Q1 の値の和、error 値どうしの `==`（`catch` で束縛した 2 つ）で `type`・`message` の組の Q1 の値の和が N に現れる。
    `sort` は要素 2 つの List（比較 1 回）で、Str の要素（revision 0.21 以降と 0.20 以下の両方）と、key の byte 長だけが違う Dict の要素
    （revision 0.21 以降）の N の差が Q1 の値になる。両 engine で一致する（`tests/differential.rs`）。
  - **FBCb3-AT-03**: `list_dir`。決まった名前の entry を持つ directory で、revision 0.21 以降と 0.20 以下の結果の並びが今と同じ（コードポイント順）
    で互いに一致し、消費 fuel も 2 つの revision で一致する。名前の byte 長だけが違う 2 つの directory（entry 2 つ、比較 1 回）の N の差が、
    response bytes に払う fuel（`charge_host_response_bytes` の `ceil(合計 byte 長 / 64)`）の差に、比較の Q1 の値の差を足したものになる。両 engine で一致する。
    列挙順に依らないこと（#703-Q1 = A）: 同じ名前の集合を違う順で返す test 用の `DirectoryHandle`（`tests/list_dir_metadata_grant.rs` の
    `Fake`・`Shared` と同じ形）で、entry 3 つ以上（例: 3 つと 5 つ）の directory を整列済みの順・逆順・それ以外の順で返させると、消費 fuel
    が順に依らず一致し、2 つの revision と両 engine でも一致する。名前の byte 長だけが違う 2 つの directory（entry 3 つ）の N の差が、
    response bytes に払う fuel（同上）の差に、式の値（隣り合う 2 組の Q1 の値の和 × 2）の差を足したものになる。同じ名前を 2 回返す adapter でも、返す順に依らず消費 fuel が一致する（整列後の並びが同じ）。
  - **FBCb3-AT-04**: FBCb3-AT-01〜03 の各 script で N は両 engine とも成功、N − 1 は両 engine とも fuel の上限で失敗し、stdout・stderr
    （line・trace を含む）・exit code が一致する。`sort` の比較の途中で尽きる場合も両 engine で同じ error になる。§6.7 の差分テスト
    `tests/vm_parity.rs` に Str・Dict・error 値の `==` / `!=`、`contains`、`sort`（2 つの revision）のケースを足し、`KNOWN_DIFFS` は 0 件の
    ままである。
    `sort` の比較の途中で尽きる場合（#705-Q1 = A）: 要素 21 個以上の List（例: 41 要素の List を 64 個並べた List（revision 0.21 以降）と、
    Str の要素 64 個の List（revision 0.21 以降と 0.20 以下の両方））の `sort` で、上限を「整列の前の段は終わり、比較の途中で尽きる」複数の値
    （例: 成功する最小の上限 N から比較の段の消費の範囲で等間隔に 16 通り以上）に振っても、両 engine とも panic・内部障害にならず、
    stdout・stderr（line・trace を含む）・exit code が一致する `BudgetExceeded` で止まる。要素 20 以下では std の整列でもこの経路は出ないので、
    要素 2 つの固定だけでは捕まえない。CLI（tree と `--vm`）で exit code と stderr の一致も確かめる。
  - **FBCb3-AT-05**: `BudgetConfig::standard` の `fuel_accounting_revision` は新しい版で、1 つ前の版は execution 作成前に
    `UnsupportedFuelAccountingRevision` で拒否される。既定 `total_fuel` で代表 script 集合が両 engine で成功し、各 script の消費 fuel を
    実装 PR 本文に記録する。fuel の期待値を持つ既存テスト（Str の `==`・`contains`・`sort` を含むもの）を新しい課金へ更新して両 engine で
    緑で、watchdog の停止性ケースは fuel 上限が先に来る。`language_revision` は変わらない。
- **文書**（実装 PR）: §3.1 の本文の現在版と表の値、[次期意味論・実装決定](semantic-decisions.md) §17.7.3 の fuel の論理課金点と §17.8.5 の
  比較の課金、[言語仕様](language-spec.md) の `## 実行安全性` の段落のステップ予算（fuel）の列挙、`src/budget.rs` の `FuelSchedule`・`fuel_accounting_revision` の doc を
  合わせる。冒頭の未実装範囲の §4.1 の行は正の一覧の形のまま、入った課金点に本スライスの分（比較・等価判定の Str・Dict の key・error 値の
  文字列、`list_dir` の整列の価格、新しい版）を足し、既知の例から入ったもの（値どうしの比較・等価判定、`list_dir` の revision 0.20 以下の
  整列キーの描画）を消し、後続の列の fuel-bulk-charge-b3 を消す。残る既知の例は「網羅ではない」と添えて残し、「全数」「残りは〜だけ」の
  ような、表の外に未課金が無いと読める文は書かない。`list_dir` の整列の課金点には、整列後の並びで決まる価格であって比較の実回数の
  上限ではないこと（実回数との差は §4.2 の有界な超過）を書く（#703 の申し送り (2)）。chunk 境界の行の (2) を上の「範囲外」のとおり事実を確かめて直す。
  [脅威モデル](threat-model.md) の逸脱一覧の TM-005 の行を、残りの範囲に合わせて直す。
  冒頭の逸脱一覧の「`sort` の比較の途中で fuel が尽きると std の整列が panic しうる」の行（#705 の設計し直しで足した）を消し、`sort` の
  比較の段の行（§4.2、Slice 3 PR-d）の「`sort_by`」を自前の helper の名前に直し、行の対象を revision 0.20 以下の `SortKeys` の整列
  （比較ごとに描画キーの Q1 の値を払い、同じ helper で途中 yield せず 1 段で整列する。上の「`sort` の整列」）まで広げる（1 段で yield
  しないという中身は変えない）。
  `src/builtin_core.rs` の `SortCompare`・`SortKeys` のコメント（「`sort_by` は stable」「以降は `Equal` を返し」）を helper に合わせて直す。
- **想定の変更規模**: `src/` 約 145〜245 行（自前の安定マージソートの helper と `SortCompare`・`SortKeys` の 2 か所の置き換え 約 40〜70、
  `values_equal` の Str・error 値・Dict の key 約 20〜30、`compare_budgeted` の Str・Dict の key 約 10〜15、`SortKeys` の描画キーの比較の
  課金 約 5〜10、`list_dir` の整列の一本化と価格の式・払う量の受け渡し（`FsDispatch` の field、両 engine の
  支払い） 約 30〜50、版と既定値 約 10、doc 約 30〜60）。tree と VM の課金を同じスライスで入れ（§14.1）、触る仕組みは比較・等価判定の
  fuel の課金 1 つ（共有の比較関数と `bulk_step`・`dispatch_fs` の中に置き、両 engine は `list_dir` の支払いだけを足す。`sort` の整列の
  helper は、比較の課金で `sort` が比較の途中に止まるときの止まり方で、同じ仕組みに含める。#705-Q1 = A）、受入基準 5。
  §14.1 の tree と VM の両方に当てる変更の上限（2000 行）に十分収まる。1000 行を超える見込みになったら、実装に入る前に止めて報告する。
- **触る trust boundary と脅威**: B4（host adapter と OS の間）。`list_dir` の adapter が返した名前の整列を、整列後の並びで決まる価格として fuel に
  数える（adapter の返す順は fuel に影響させない。adapter の
  呼び出し・entry の検査・response bytes の課金・監査の triple は変えない）。B2（capability dispatcher）の認可の判定と拒否の error は変えない。
  脅威は TM-005（loop・callback・host call の連打で CPU を占有する）で、script が長い Str・Dict の key・error 値を比べる回数を増やして
  fuel に現れない CPU を使う経路を閉じ、TM-AT-05 の「fuel N−1/N は完了、N+1 は `BudgetExceeded`」が本スライスの範囲で成り立つことを
  FBCb3-AT-01〜04 で確かめる。あわせて TM-015（runtime bug・panic が host process を終了する）に関わる: `sort` の比較の途中で fuel が
  尽きたときの std の整列の panic の経路（main `31a9124` の `SortCompare` に前からある。冒頭の逸脱一覧の行）を、失敗を返せる helper で
  消し、`BudgetExceeded` で止まることを FBCb3-AT-04 で両 engine について確かめる（TM-AT-15 の「runtime panic は `InternalFailure`」に
  頼らず、panic そのものを起こさない）。B1（parser・linker）・B3（host function registry）・B5（audit sink）は触らない（source・登録 host function・
  監査の serialize を範囲に入れていない）。

**設計時の注記**（main `7319c16` で確かめ、設計し直しで main `31a9124` で確かめ直した。実装で読み違えやすい点）:

- `values_equal` は worklist で走査し、List・Dict の node のペアを visited で枝刈りする。Str の課金はスカラーの枝で払うので、枝刈りされた
  共有 backing の List・Dict の中の Str は払わない（REV-001 の今の規則。Q4 の「共有 backing」は Str どうしの `Rc::ptr_eq` の近道だけを指す）。
- `compare_budgeted` の Str は今 `_ =>` の枝（`Self::compare`）で決まるので、Str の組を `_ =>` の前に取り出す。Error・Fn の帯は内容を見ない
  ので払わない（`values_equal` の error 値の等価判定は内容を見るので払う。2 つの関数の違いはそのまま）。
- `list_dir` の整列は `dispatch_filesystem_capability`（`src/builtin_core.rs:2402`、本体は `dispatch_filesystem_capability_labeled` `:2427`）の中で行われ、`dispatch_fs`（`:2274`）は `FsDispatch`
  （`:2362`）を返す。払う量は整列の中で数えて `FsDispatch` に持たせ、`fs_result` が `Ok` のときだけ両 engine が払う（error・拒否では
  整列しないので 0）。
- `sort`（revision 0.21 以降の `compare_budgeted` と 0.20 以下の描画キーの比較）は比較ごとに払う。比較の回数と組は自前の helper の手順と
  入力の並び（script の値）で決まり、std の実装（toolchain の版）に依らない（#705-Q1 = A。#704 までの「std の比較の回数は入力と標準
  ライブラリの版で決まる」という前提は要らなくなった）。同じ script・入力なら同じ fuel になる。テストは要素 2 つ（比較 1 回）で値を固定し、
  それより多い要素では両 engine と 2 つの revision の一致と、比較の途中で尽きたときの止まり方（FBCb3-AT-04）を確かめる。
  std の `sort_by` は全順序でない comparator で panic しうる（std の doc の「May panic if `compare` does not implement a total order」。
  #704 の審査で rustc 1.97 で 21 要素以上の List で確かめられた）ので、失敗しうる比較を std の整列の comparator に渡さない。
  `list_dir` の整列はこの前提に立たない（整列の前の並びは adapter の返す順で script の値ではないので、比較ごとに
  払わず、整列後の並びで決まる価格を払う。「範囲」の `list_dir` の項）。
- `list_dir` の価格は、整列の後の `names`（`Vec<Value>`、要素は Str）を先頭から隣り合う組で見て数える。比較の comparator の中で数えない
  （数えると比較の実回数に戻る）。

**判断の記録**（設計 PR #701 の判断の候補。判断役が選択（PR #701、2026-12-06）: Q1〜Q4 = A）:

- **Q1 = A**（Str の比較 1 回の払い方）: 比べる前に `ceil(min(左, 右の byte 長) / 64)` を払う。理由: 値が 2 つの長さだけで決まるので走査の前に
  払え、fuel の上限で比較の前に止まれる（原則 1・3）。中身・比較の結果に依らないので両 engine で同じ値になる（原則 5）。辞書式の比較も等価判定も
  短い方の終わりまでで決着するので「走査しうる byte 長」の上限として過不足が無く、fuel-bulk-charge-b の規則をそのまま当てる形で新しい課金の
  規則を作らない（原則 8）。採らなかったもの: B（走査しない分まで払い、b の Str の index 式・`contains` の数え方とずれる）、C（比べ終わるまで
  量が決まらず、払う前に仕事をし値が中身に依る。原則 1・3 に反しうる）。
- **Q2 = A**（探し直しで見つけた 3 か所を範囲に入れる）: error 値の比較（`src/value.rs:878-890`）、`sort`（revision 0.20 以下）の描画キーの
  比較、`list_dir`（revision 0.21 以降）の整列は、同じ共有の比較関数・`bulk_step`・`dispatch_fs` に同じ Q1 の規則で置け、触る仕組みは 1 つの
  まま、規模は §14.1 の上限に収まる。同じ原因の未課金を箇所ごとに後続へ回すと、fuel-bulk-charge-b（#643・#645・#647）の「箇所は毎回違うが
  原因は同じ」を繰り返す（原則 3・9）。範囲が slices.toml の title より広がるので、範囲は本小節（冒頭の注記・「見つけたもの」・「範囲」）と
  slices.toml のコメントを正とする。スライスの目標は変えない。採らなかったもの: B（同じ関数の隣の枝を既知の穴として残し、後続が 1 本増える）。
- **Q3 = A**（`list_dir` の整列）: 両 revision で同じ比較にし、比較ごとの Q1 の値を `FsDispatch` に持たせて `charge_host_response_bytes` の直後に
  1 回で払う。0.20 以下の `sort_by_key(|v| v.to_string())` は比較ごとに 2 つの名前を copy するだけで並びは変わらないので、やめても言語の挙動は
  変わらず、fuel に現れない仕事が減る（原則 1・5）。仕事のあとに払う形は残るが、今は払っていない整列を fuel に現すので main を悪くせず、超過は
  名前の数の上限で有界（§4.2）。dispatcher の signature・host-call triple・整列の位置を変えないので触る仕組みは 1 つのまま（原則 8、§14.1）。
  申し送り: 判断の候補にあった「名前の合計の byte 長は response bytes の上限で抑えられる」は、response bytes の課金が整列の後にあるので整列の
  時点では事後の抑えである。「範囲」の `list_dir` の項はこの順序どおりに書き直した。採らなかったもの: B（host call の中で fuel が尽きる新しい
  止まり方という候補に無い決定が要り、B2 の signature と監査の経路に触れて仕組みが 2 つになる）、C（title にある `list_dir` を落とし、main に
  前からある穴を範囲から黙って外す。原則 9）。
  このうち「比較ごとの Q1 の値を（整列の中で足して）払う」点は、下の #703-Q1 = A で「整列後の並びで決まる価格を払う」に置き換えた。
  両 revision で同じ比較にすること・払う位置・dispatcher の signature と triple を変えないことは、この Q3 = A のまま使う。
- **Q4 = A**（共有 backing の Str）: 同じ `Rc` の Str も長さで同じ値を払う。fuel が値の共有の有無に依らず script と入力だけで決まる（原則 5、
  §4.1「lowering 差を script の fuel 差にしない」）。`Rc::ptr_eq` の近道は走査を省くだけで、払う量は実際の仕事の上限のまま（原則 3）。
  `values_equal` の List・Dict の共有の枝刈り（REV-001）は変えない。採らなかったもの: B（Str の共有の有無が tree と VM で揃う保証が spec に
  無く、同じ入力で fuel が engine ごとに変わりうる。原則 5 に反しうる）。

**審査の疑いによる設計し直し（needs-design issue #703、判断 Q1 = A）**（2026-12-06、main `31a9124`。設計 PR #704）:

- **経緯**: 設計 PR #701（head `15c00f4`）は審査（https://github.com/kamonabe1927/Tsumugi/pull/701#issuecomment-7454047480 ）で原則 5 の疑い
  （悪化）になり、loop-guard §4.3 により閉じた。疑いは、Q3 = A の「`list_dir` の整列の比較 1 回ごとに Q1 の値を払う」が、安定整列の比較の
  回数と組を決める整列の前の並び（adapter の返す順。OS adapter は `fs::read_dir` の順のまま返す、`src/capability.rs:2107-2130`）に依り、
  同じ script・同じ directory の中身でも消費 fuel が変わる（entry 3 つ以上）こと。main の `list_dir` の課金は並びに依らない。
  #701 の FBCb3-AT-03 は entry 2 つ（比較 1 回）だけで値を固定していたので、受入基準に現れなかった。
- **決定記録（判断役が選択（issue #703）。Q1 = A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/issues/703#issuecomment-7454076006 、
  決定 https://github.com/kamonabe1927/Tsumugi/issues/703#issuecomment-7454091377 。Q1（`list_dir` の整列の fuel を adapter の返す順に依らない形にするには）= A:
  払う量を、比較の回数ではなく返った名前の列の整列後の並びだけで決まる式（隣り合う組ごとの Q1 の値の和 × `ceil(log2 n)`、n ≤ 1 なら 0）
  にし、整列の後に数えて `FsDispatch` に持たせ、`charge_host_response_bytes` の直後に 1 回で払う。理由: 払う量が整列の後の並び（script に
  返る値そのもの）と名前の数だけで決まるので、adapter の列挙順にも std の整列の実装にも依らず、同じ script・同じ directory の中身なら
  両 engine・両 revision で同じ fuel になる（原則 5、[決定性・実行時監査仕様](determinism-and-audit.md) §3 の budget charge 列）。量は監査の
  `host_responses` に残る整列の後の値から計算し直せる（原則 7）。main は `list_dir` の整列に何も払っていないので、価格であって厳密な上限
  でなくても main を悪くせず、超過は名前の数の上限で有界（原則 3、§4.2）。Q1 の値と既存の払う位置を使うので仕組みは増えない（原則 8）。
  受入基準に順に依らないことのテストが入る（原則 9）。言語の挙動・公開 API・スライスの目標は変えない（大きな変更が要る疑いには当たらない）。
  n = 2 では比較 1 回分の値と同じなので、FBCb3-AT-03 の entry 2 つの値はそのまま使える。採らなかったもの: B（`list_dir` の整列を範囲から
  外し後続へ回す。title にある `list_dir` を外してスライスの目標の範囲を狭め、払い方を後続でもう一度決めることになる）。C（adapter・公開
  trait に列挙の順を約束させる）・D（列挙順を決定性の入力に数える）・E（依存を記録するだけ）は疑いを残したまま進める形（原則 5。D は原則 7
  にも反しうる）なので選ばない。
- **申し送りの反映**: (1) 式は「名前の集合で一意」ではなく「返った名前の列（多重集合）の整列後の並びで決まる」と書き、根拠を OS の
  名前の一意性に置かない（公開 trait の adapter は同じ名前を 2 回返しうる。`is_valid_entry_name` は重複を見ない）。「範囲」の `list_dir` の
  項と FBCb3-AT-03 の重複の場合に書いた。(2) 式は Q1 の値を使うが比較 1 回ごとではない `list_dir` だけの価格なので、価格であること・比較の
  実回数の上限ではないことを、小節の冒頭の「新しい課金の規則は作らない」の例外として、「範囲」の `list_dir` の項と、実装 PR が直す §4.1 の
  行（「文書」の項）に書くようにした。
- **変えたもの**: 「範囲」の `list_dir` の整列の項（払う量の式）、FBCb3-AT-03（entry 3 つ以上・順の違う adapter・重複）、「文書」の項
  （§4.1 の行の価格の記述）、「想定の変更規模」（`src/` 約 115〜195 行）、「触る trust boundary と脅威」の B4 の文、「設計時の注記」の
  整列の前提、見出し（「整列の比較の fuel」→「整列の fuel」）。#701 の Q1・Q2・Q4 と Q3 の残りの点（両 revision で同じ比較、払う位置、
  dispatcher の signature・triple は変えない）はそのまま使う。行番号は main `31a9124` で確かめ直した。

**審査の疑いによる設計し直し（needs-design issue #705、判断 Q1 = A）**（2026-12-06、main `31a9124`。設計 PR #706）:

- **経緯**: 設計 PR #704（head `9d587c3`。#703 の判断を反映して #701 を出し直したもの）は審査
  （https://github.com/kamonabe1927/Tsumugi/pull/704#issuecomment-7455222987 ）で原則 6・5 の疑い（悪化）と引き継ぎ 1 件になり、loop-guard §4.3
  により閉じた。疑いは、#704 の「範囲」の「`sort`（revision 0.20 以下）の描画キーの比較」が、`SortKeys` の `keyed.sort_by` に「最初の
  `ControlStop` の後は `Equal` を返す」comparator を入れると決めていたこと。この comparator は全順序でなく、std の `sort_by` は panic しうる
  ので、revision 0.20 以下の `sort` に panic の経路を新しく作り、Str の組に課金することで Str の要素の `sort`（revision 0.21 以降）でも
  既存の経路に届くようになる。引き継ぎは、main `31a9124` の `BulkPhase::SortCompare`（`src/builtin_core.rs:775-792`）に前からある同じ形の
  経路（21 要素以上の List・Dict の要素の `sort` で比較の途中に尽きると、tree は内部障害 exit 70、`--vm` は panic で exit 1）が逸脱一覧に
  記録されていないこと。#704 の FBCb3-AT-04 は要素 2 つで固定していたので、受入基準に現れなかった。#701 の疑い（`list_dir` の整列の
  fuel が列挙順に依る）は #704 の式で消えていると判定された。
- **決定記録（判断役が選択（issue #705）。Q1 = A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/issues/705#issuecomment-7455259777 、
  決定 https://github.com/kamonabe1927/Tsumugi/issues/705#issuecomment-7455273548 。Q1（`sort` の比較の途中で fuel が尽きたときに std の整列の
  panic にならない形を、どこまでどう作るか）= A: 失敗を返せる自前の安定マージソートを `builtin_core` の共有の helper にし（比較関数は
  `Result<Ordering, ControlStop>` を返し、最初の `ControlStop` でその場で整列をやめて返す）、`SortCompare`（revision 0.21 以降）と
  `SortKeys`（revision 0.20 以下）の両方をこれで整列する。std の `sort_by` に失敗しうる comparator を渡す箇所を無くし、引き継ぎの経路も
  本スライスで直す（逸脱一覧の行は本 PR で足し、実装 PR で消す）。比較の回数が変わることによる要素 3 つ以上の `sort` の fuel の値の変化は、
  本スライスの `fuel_accounting_revision` 6 → 7 の中で扱う。helper は中断可能にしない。
  理由: 失敗しうる比較を失敗を返せない std の comparator に入れる形そのものを無くすので、#704 が作る経路（悪化）と main に前からある経路
  （取り残し）が同じ変更で消え、fuel が尽きたら panic・内部障害ではなく `BudgetExceeded` で止まる（原則 6、優先順位の表の「構造化された
  停止・失敗」）。最初の `ControlStop` でその場で整列をやめるので、尽きた後の仕事は今の形より増えない（原則 1・3）。比較の回数と組が std の
  実装（toolchain の版）に依らなくなる（原則 5）。同じ全順序の安定整列なので `sort` の結果は変わらない。fuel-bulk-chunk-yield の Q3 = A
  （本 spec の fuel-bulk-chunk-yield 実装スライスの小節）が自前のマージソートを採らなかった理由は「既存の `sort` の fuel 値が変わり、fuel 会計の
  revision と合わせて扱う別の設計が要る」で、revision を上げる本スライスではその理由が当たらない。helper は中断可能にしないので、逸脱一覧の
  `sort` の比較の段の行（§4.2）の中身とも食い違わない。std に失敗しうる comparator を渡す箇所が無くなる分、説明は単純になる（原則 8）。
  受入基準に要素 21 個以上・上限を比較の途中の複数の値で振る場合を足す（原則 9）。言語の挙動・公開 API・スライスの目標は変えない
  （大きな変更が要る疑いには当たらない）。採らなかったもの: B（std の `sort_by` のまま、最初の `ControlStop` の後は予算を持たない同じ順序で
  返す。尽きた後も整列を最後まで続け、`compare_budgeted` が止めるために課金している深い走査を予算なしで続けるので、原則 1・3 と
  「構造化された停止・失敗 ＞ best-effort での実行継続」に反しうる。比較の回数が std の版に依る前提も残る）。C（`sort` の比較の課金を
  範囲から外して後続へ回す。スライスの目標を狭め、同じ原因の判断を先送りし、main の panic の経路は記録だけで残る）。D（#704 の形のまま
  記録だけ）・E（`catch_unwind` で包む。panic そのものは起き、`panic = "abort"` の埋め込み側ではホストが落ちる）・F（要素 20 以下だけを
  受入基準にし、std の実装の詳細に頼る）は疑いを残したまま進める形（原則 5・6）なので選ばない。
- **探し方**（「std の整列に失敗しうる comparator を渡す箇所を無くす」の確かめ方）: main `31a9124` の `src/` の各ファイルの最後の
  `#[cfg(test)]` より前の行を、整列・探索の形（`sort_by`・`sort_by_key`・`sort_unstable_by`・`binary_search_by`・`max_by`・`min_by`・`dedup_by`・
  `select_nth`）と、失敗の型の形（`ControlStop`・`compare_budgeted` を呼ぶ行）の 2 種類で grep した。script の値を予算付きで比べて std の
  整列に渡すのは `SortCompare`（`src/builtin_core.rs:780`）だけで、#704 の設計がこれに `SortKeys`（`:812`）を足すところだった。`list_dir` の
  整列（`:2640`・`:2642`）は失敗しない比較で、ほかは host 側のデータ（`src/audit.rs`・`src/capability.rs`・`src/embedding.rs`・`src/compiler.rs`
  ほか）の整列である。2 つの形に当たらない書き方（例: 自前の comparator 型を経由するもの）は探していないので、この一覧も全数ではない。
- **変えたもの**: 冒頭の状態の注記、小節の前文（`sort` の整列の helper）、「範囲」の `sort`（revision 0.20 以下）の描画キーの比較の項と
  「`sort` の整列」の項（新設）、FBCb3-AT-04（要素 21 個以上・上限を振る場合）、「文書」の項（逸脱一覧の行の消し方、`sort` の行と
  コメントの直し）、「想定の変更規模」（`src/` 約 145〜245 行）、「触る trust boundary と脅威」（TM-015）、「設計時の注記」の整列の前提、
  冒頭の逸脱一覧の行（`sort` の比較の途中で尽きたときの panic の経路。直すスライスは逸脱内容の欄に本スライスと書いた）。#701 の Q1〜Q4 と #703 の Q1 の決定はそのまま
  使う（`list_dir` の整列は失敗しない比較なので std の `sort_by` のままで、価格の式も変えない）。

#### compile-parse-budget 実装スライス（`Engine::compile` の root source の lex・parse を compile の台帳で止める）

> 状態: **未実装**（設計のみ。2026-12-14 の設計 PR #760、main `5d5830e` で確かめた）。進捗は [`slices.toml`](slices.toml) の
> `compile-parse-budget` を正とする。手段（Q1）・`CompileOptions` の budget の既定（Q2）・超過の返し方（Q3）・scheduler の
> `compile` の扱い（Q4）・会計版（Q5）は、この設計 PR の判断の候補に書き、判断役が選択（PR #760）した（Q1〜Q5 = A。下の
> 「判断の記録」）。Q1 = A・Q3 = A による [組み込みAPI仕様](embedding-api.md) §4 の目標の変更は、判断の反映の commit で直した。
> レビューで出た compile の超過と link の `Denied` の順（Q6）も、判断役が選択（PR #760、Q6 = A）した。

fuel-bulk-charge-c の設計の判断 Q2 = C（判断役が選択（PR #672））で足した後続である。由来・範囲の決め方（facade と scheduler の
2 つの `compile` を含め、run の cache hit の module の parse し直しは含めない。`lineage` は付けない）は「fuel-bulk-charge-c
実装スライス」の「後続のスライス `compile-parse-budget` の決め方」による。目標は §4.1 の課金表の「AST node生成または
linked node複製 1 / node（compile・import link 中）」と「UTF-8 payload を scan … source」の行、§5.3 の source の上限、§7 の
1 個の atomic reservation、§7.2 の順、§3 の `ExecutionPhase::Compile`、[脅威モデル](threat-model.md) §1 の用語（「実行」は root
source の compile を含む）である。compile は tree・VM のどちらの backend にも依らない共有の入口（facade の `compile_inner` は
`EngineConfig` の `Backend` を見ない。[組み込みAPI仕様](embedding-api.md) の逸脱一覧の D-65・D-132 の行）なので、同じ変更が
両 engine に当たり、loop-runbook §14.1 の「tree と VM を同じスライスで」を満たす。

**設計時点の事実**（main `5d5830e` で確かめた。行番号はこの commit のもの）:

- facade の `Engine::compile`（`src/embedding.rs:1175`）は再入の拒否と `catch_host_unwind` のあと `compile_inner`（`:1212`）を呼ぶ。
  `compile_inner` は `Lexer::new(source.text).tokenize()`（`:1217`）・`Parser::new(tokens).parse()`（`:1218`）で root を lex・parse し、
  `crate::ast::count_ast_nodes(&program)`（`:1224`）で AST node を数えて `CompiledScript` の `ast_nodes`（`:1246`）に持たせる。台帳を
  作らず、source の長さを lex の前に検査しない。
- `CompileOptions`（`src/embedding.rs:735-739`）は `#[derive(Clone, Debug, Default)]` で field は `retain_source` だけ（設計時点の
  目標の [組み込みAPI仕様](embedding-api.md) §4 も同じだった。§4 は本 PR の判断の反映の commit で直した）。`CompileDiagnosticCode`（`:747-759`）は `Lex`・`Parse`・`AstDepth`・`Backend`・
  `InternalFault` の 5 つで `#[non_exhaustive]` が無い。`CompileDiagnostic` は `code`・`line`・`column`・`safe_message` を持つ。
- `CompileOptions { … }` の struct literal は `src/` に 22 か所（`src/embedding.rs` 16（すべて `#[cfg(test)]` の `mod tests`（`:4295`）の
  中。`:736` は型定義 `pub struct CompileOptions {` で数えない）・`src/engine.rs` 1（`:1092`）・`src/main.rs` 5（`:359`・`:618`・`:884`・`:998`
  と、`#[cfg(test)]` の `cli_tests` の中の `:1279`））で、production は `src/main.rs` 4 か所と `src/engine.rs` 1 か所の 5 か所。`tests/` に 17 ファイル 28 か所ある。`CompileOptions::default()` は `src/`・`tests/` に 21 か所。
  （`grep -rn 'CompileOptions {'`・`grep -rn 'CompileOptions::default()'` で数えた。）
- link の台帳: `Engine::link` の `link_inner` は `BudgetLedger::new(request.budget, request.cancellation.clone())`（`src/embedding.rs:1323`。
  clock を持たず deadline を判定しない。`BudgetConfig::validate` も呼ばない）で台帳を作り、root の `charge_source`（`:1327`、phase
  `Link`）と `charge_ast_nodes(script.ast_nodes(), Link)`（`:1331`）を resolver の前に払う。超過は `control_stop_to_link_error`（`:1760`）で
  `LinkError::BudgetExceeded` になる。
- `BudgetLedger::charge_source`（`src/budget.rs:1886`）は fuel の `ceil(bytes / 64)` と `SingleSourceBytes`（per-item、先に検査し、fuel も
  超えるなら `Fuel` を primary にする）・`SourceCount`・`SourceBytes` を 1 個の reservation で払う。`charge_ast_nodes`（`:1940`）は 1 / node
  の fuel を払う。どちらも phase を引数で受け取る。`BudgetConfig::for_legacy`（`:447`）は clock なしで §3.1 の既定の上限
  （`max_single_source_bytes` 2 MiB ほか。fuel は引数）を作る。
- scheduler の `Engine::compile`（`src/engine.rs:73-86`）は `&str` だけを受け取り、lex・parse して `CompiledScript { program,
  source_bytes, source }` を返す。budget を持たない（scheduler の budget は `ExecutionContext` の評価器が持ち、compile の時点では
  context が無い）。返り値は `Result<_, Vec<TsumugiError>>`。scheduler の handle 経路の `link_graph`（`src/engine.rs:1060`）は import が
  あるときだけ facade の `Engine::compile` を `CompileOptions { retain_source: true }`（`:1092`）で呼び直し、evaluator の budget で
  `Engine::link` を呼ぶ。scheduler の `compile` の呼び出しは `src/engine.rs` の `#[cfg(test)]`・doctest と `tests/` に多数ある。
- CLI（`src/main.rs`）は 4 つの経路（tree の file/stdin `execute_tree_source` `:347`、tree の REPL `execute_repl_submission` `:608`、VM の
  REPL `execute_repl_submission_vm` `:873`、VM の file/stdin `execute_vm_with_path` `:984`）で `Engine::compile` を呼び（`:362`・`:621`・
  `:887`・`:1001`）、その後で `budget_env.budget(clock)` を作る（`:367`・`:632`・`:897`・`:1009`）。compile の失敗の表示は、
  file/stdin（`:315`・`:1004`）が `print_compile_errors`（`:476`。各 diagnostic を `format_line_message` で出す。`line` が `None` なら
  `safe_message` だけ）で exit 1、REPL（`:624`・`:890`）が `report_repl_compile_errors`（`:691`。同じ形の前に `  エラー: ` を付ける）で
  次の入力へ進む。link の失敗の表示は、file/stdin（`:319`・`:1019`）が `print_link_error`（`:489`）で、その `BudgetExceeded` は
  `link_budget_message`（`:530`。`control_stop_to_error` の文言で run の超過と同じ）、REPL（`:643`・`:904`）が `report_repl_link_error`
  （`:704`）で、その `BudgetExceeded` は `  エラー: ` と `link_budget_message`（`:711`）、それ以外は `print_link_error` に渡す。
  `print_link_error` は `LinkError::Denied` を `--allow-import-root NAME=PATH` を促す診断（`:491-496`）で出す。compile が失敗した経路は
  link を呼ばない（file/stdin の tree は `execute_tree_source` が compile の `Err` を `CompileFailed` で返し、その後で budget と link）。
- 既存の CLI のテスト `single_source_limit_gates_root_source_in_both_engines`（`tests/integration.rs:2658`）は REPL に
  `TSUMUGI_MAX_SINGLE_SOURCE_BYTES=5` を渡して stderr に「ソースの長さが上限を超えました」が含まれること、
  `source_bytes_cumulative_limit_gates_across_inputs_in_both_engines`（`:2683`）は `TSUMUGI_MAX_SOURCE_BYTES=10` で
  「ソースの総バイト数が上限を超えました」がちょうど 1 回出ることを、tree と VM で確かめる。今はどちらも link の台帳の超過である。
- lex・parse の仕事は root の byte 長と `MAX_AST_DEPTH` で抑えられる（parser の深度の検査 `src/parser.rs:39`、lexer の f-string の子
  lexer の深度の検査 `src/lexer.rs:376`）。lex・parse が byte 長に線形かは確かめていない（下の「範囲外」）。

**範囲**（判断役が選択（PR #760）、Q1〜Q6 = A）:

1. **compile の台帳（facade）**: `CompileOptions` に `budget: BudgetConfig` を足す（Q1 = A。[組み込みAPI仕様](embedding-api.md) §4 の
   目標の変更。§4 の目標の章は判断の反映の commit で直した）。`compile_inner` は、lex の前に `BudgetLedger::new(options.budget,
   CancellationToken::new())` で compile 専用の台帳を作り（link の台帳と同じく clock を持たず deadline を判定しない。run には渡さない）、
   root の `charge_source(byte 長, ExecutionPhase::Compile)` を払う。超えたら lex・parse をせずに返す。parse が成功したら、`count_ast_nodes`
   の結果を `charge_ast_nodes(n, ExecutionPhase::Compile)` で払い、超えたら `CompiledScript` を作らずに返す。払う値・順・数える集合は
   link の台帳の root の分（`src/embedding.rs:1327`・`:1331`）と同じで、関数も同じものを通る（原則 5）。parse の失敗（`Parse`・`AstDepth`）は
   今のとおり AST node を払わずに返す。
   compile は link より前の段階なので、compile の台帳の超過は link のどの失敗よりも先に出る（Q6 = A）。import があり `module_resolver` が
   未 grant で、root が compile に渡した budget の上限を超える入力は、facade・CLI とも、今の link の `LinkError::Denied`（resolver call 0）
   から compile の `CompileDiagnosticCode::BudgetExceeded`（phase `Compile`）に結果が移る（CLI の表示は範囲 5.）。どちらも resolver call は
   0 で、何も読まず何も実行しない。[組み込みAPI仕様](embedding-api.md) §14 fix-link-request-budget-charge の Q5 = B（resolver 未 grant +
   import は root の予算超過より先に `Denied`。LRB-AT-02）は `Engine::link` の中の順としてそのまま保つ（`link_inner` の step 1 の
   `Denied` と root の `charge_source` の順は変えない）。compile を通った script を、より厳しい budget で link すれば今どおり `Denied` に
   なる。今も parse error の script は resolver 未 grant でも link の `Denied` より前に compile の `Parse` で止まり、compile の段階の失敗が
   先に出る形は同じである。
2. **`CompileOptions` の既定**（Q2 = A）: `Default` を残し、`budget` の既定は §3.1 の既定の上限（`BudgetConfig::for_legacy(DEFAULT_TOTAL_FUEL,
   1_000_000)` と同じ値。deadline は compile が判定しないので値に意味を持たない）にする。`#[derive(Default)]` は手書きの `impl Default` に
   置き換える。CLI と scheduler の外の host は、link・run に渡すのと同じ budget を渡せば、compile・link・run が同じ budget に対して同じ
   数え方で判定する（[組み込みAPI仕様](embedding-api.md) §14 fix-link-request-budget-charge の Q2 = A（PR #494）と同じ形）。
3. **超過の返し方**（Q3 = A。variant を足すのは [組み込みAPI仕様](embedding-api.md) §4 の目標の変更で、判断の反映の commit で直した）:
   `CompileDiagnosticCode` に `BudgetExceeded(BudgetExceeded)` を足し、超過したら `CompileErrors` の
   diagnostics を 1 件（`line`・`column` は `None`、`safe_message` は `control_stop_to_error(ControlStop::BudgetExceeded(…), 0, 0).message()`。
   link の超過と run の超過と同じ文言）で返す。`BudgetExceeded` の `phase` は `Compile`。cancel は compile の台帳の token が外から
   cancel されないので起きない（下の「範囲外」）。
4. **scheduler の `compile`**（Q4 = A）: 引数の形（`&str`）を変えず、compile の台帳を 2. の既定の上限で作って 1. と同じ 2 か所で払う。超過は
   `control_stop_to_error(…, 0, 0)` の `TsumugiError` 1 件の `Vec` で返す。`link_graph` の facade の `compile`（`src/engine.rs:1092`）は
   既定の budget のままにする（同じ root を scheduler の `compile` が同じ既定の上限で受理しているので、ここでは超えない。context の
   budget はその直後の link の台帳と execution の台帳が今のとおり判定する）。scheduler の `compile` の上限は **host が選べない固定の
   既定**である。context の budget が既定より厳しくても、compile は既定の上限まで lex・parse する（仕事は既定の上限で有界。上限なしの
   今より悪くしない）。host が値を選ぶ入口は facade の `CompileOptions.budget`（1.）だけである。この差は本スライスが残す取り残しで、
   実装 PR が本仕様の冒頭の逸脱一覧に、直す先を [組み込みAPI仕様](embedding-api.md) の E10（facade と scheduler の統合）とする行として
   書く（下の「文書」。§4.1 の行の正の一覧に入れるだけにしない）。
5. **CLI**: 4 つの経路で `budget_env.budget(clock)` を compile の前に作り、同じ値を `CompileOptions.budget` に渡す（link・run と同じ
   budget）。表示は今の `print_compile_errors`（file/stdin）・`report_repl_compile_errors`（REPL）のまま（`line` が `None` なので、
   それぞれ link の超過の表示（file/stdin は `print_link_error` → `link_budget_message`、REPL は `report_repl_link_error` の
   `  エラー: ` 付き）と同じ文字列が出る）。import があり `--allow-import-root` を渡さず、root が `TSUMUGI_MAX_*` の上限を超える
   実行は、`--allow-import-root` を促す `Denied` の診断から予算超過の文言に移る（範囲 1. の Q6 = A。tree・VM、file/stdin・REPL とも）。
6. **会計版**（Q5 = A）: `fuel_accounting_revision` は `7` のまま。§4.1 の行・課金値は変わらず、execution の台帳と link の台帳の値も
   変わらない（compile の台帳は新しい台帳で、そこで払う行は版 `5` で入った source と AST node の行）。

**範囲外**:

- compile の deadline の判定と `BudgetConfig::validate`（会計版・deadline の検査）。link の台帳と同じく compile の台帳は clock を
  持たない（link の deadline は [組み込みAPI仕様](embedding-api.md) の逸脱一覧の fix-link-deadline-check の行）。compile の仕事は
  `max_single_source_bytes` と `total_fuel` の `ceil(bytes / 64)` で lex の前に抑えられる。`CompileOptions` に clock・cancellation を
  持たせることはしない。
- lex・parse の途中での fuel の確認（chunk ごとの確認）と、lex・parse が byte 長に線形かどうかの確かめ。本スライスは lex の前の
  上限で仕事を抑え、AST node の fuel は parse の後に払う（`Engine::link` の module の AST node と同じ。仕事は source の上限で有界）。
- run の cache hit の module の parse し直し（fuel-bulk-charge-c の「範囲外」のまま、未設計）。
- compile の監査 event。compile は execution の前で、今も event を出さない。
- `CompileDiagnosticCode::Backend` と VM の backend compile（E9 の残り、[組み込みAPI仕様](embedding-api.md) の逸脱一覧）。
- scheduler の `compile` に budget を渡す形（Q4 の B）。E10 の facade との統合で決める。それまで scheduler の `compile` の上限を
  host が選べないことは、取り残しとして冒頭の逸脱一覧に行を置く（範囲 4.・「文書」）。
- CLI の REPL が `Engine::compile` に渡す前に継続判定（`is_incomplete`）と EOF の診断（`finish_repl_at_eof`）で溜めた入力を
  予算なしで lex・parse する経路と、file・stdin（`-`）の SCRIPT を `read_source_file`（`fs::read_to_string`）・`read_stdin_source`
  （`read_to_string`）で上限なしに読み切ってから `Engine::compile` に渡す経路（`TSUMUGI_MAX_SINGLE_SOURCE_BYTES`・`TSUMUGI_MAX_SOURCE_BYTES`
  を読み込みに当てない。終わらない stdin も memory に溜める）。範囲 5. は compile に渡したあとだけ。設計 PR #760 の審査と再審査の
  引き継ぎで、冒頭の逸脱一覧の 1 行にまとめ、後続の fix-cli-input-budget（`slices.toml` に `todo`）へ回した。

**受入基準**:

- **CPB-AT-01**（source の上限は lex の前）: facade の `compile` に `max_single_source_bytes` = 長さ − 1 の budget を渡すと
  `CompileErrors` の diagnostics がちょうど 1 件で、code が `BudgetExceeded`（resource `SingleSourceBytes`、phase `Compile`）。長さちょうどは
  成功する。parse error になる source（例: `"let = = ="` を上限の長さを超えるように伸ばしたもの）でも diagnostics は budget の 1 件だけで
  `Parse` を含まない（lex・parse の前に止まったこと）。`max_source_count` 0・`max_source_bytes` 長さ − 1 もそれぞれ `SourceCount`・
  `SourceBytes` になる。`max_single_source_bytes` と fuel の両方を超える source は §7.2 の順で `Fuel` が primary になる
  （`tests/` の新しいファイル、例: `tests/compile_parse_budget.rs`）。
  compile の超過と link の `Denied` の順（Q6 = A）: import を含む root（例: `import "a"` を含む script）を、root の byte 長 − 1 の
  `max_single_source_bytes` の budget で facade の `compile` に渡すと、diagnostics がちょうど 1 件で code が `BudgetExceeded`（resource
  `SingleSourceBytes`、phase `Compile`）になる（compile は resolver を持たず、呼ばない）。同じ root を `CompileOptions::default()` で compile
  したあと、`module_resolver` を grant しない `CapabilitySet::empty()` と同じ厳しい budget の `LinkRequest` で `Engine::link` に渡すと
  `LinkError::Denied` になる（fix-link-request-budget-charge の Q5 = B・LRB-AT-02 の順が `Engine::link` の中で保たれること）。
- **CPB-AT-02**（fuel）: AST node 数 n・byte 長 b の source を `total_fuel` = `ceil(b / 64)` + n で compile すると成功し、− 1 で
  `BudgetExceeded`（resource `Fuel`、phase `Compile`）になる。`total_fuel` < `ceil(b / 64)` なら parse error の source でも diagnostics は
  budget の 1 件だけ。同じ script・同じ budget で `Engine::link` の台帳が import の無い script に払う fuel（FBCc-AT-03 の N）と、
  compile の最小の `total_fuel` が等しい（同じ関数・同じ値）。
- **CPB-AT-03**（既定）: `CompileOptions::default()` の budget は §3.1 の既定の上限で、2 MiB（2,097,152 byte）の source は compile でき、
  1 byte 多い source は `SingleSourceBytes` で止まる。scheduler の `Engine::compile` も同じ 2 つの source で同じ境界になり、超過は
  budget の `TsumugiError`（文言は run の超過と同じ）1 件で、parse error を含まない。
- **CPB-AT-04**（CLI、tree と VM）: CLI の binary に、file 実行で `TSUMUGI_MAX_SINGLE_SOURCE_BYTES`（長さ − 1）と `TSUMUGI_MAX_STEPS`
  （compile の最小の fuel − 1。import の無い script）をそれぞれ渡すと、tree と `--vm` の両方で exit code 1、stdout が空、stderr が一致し、
  stderr は link の超過の文言（`control_stop_to_error`）と同じである（`tests/differential.rs`）。既存の
  `single_source_limit_gates_root_source_in_both_engines`・`source_bytes_cumulative_limit_gates_across_inputs_in_both_engines` は期待値を
  変えずに通る。既存の CLI の最小 fuel のテスト（`fbcb_min_fuel_cli`・FBCc-AT-02 の binary のケース）も変えずに通る。
  これは Q5 = A（版 `7` のまま）の前提の確かめでもある: 既存の最小 fuel のテスト（`fbcb_min_fuel_cli` を使う CLI のケース、FBCc-AT-02 の
  `fbcc_at_02_cli_file_import`・`fbcc_at_02_cli_repl_import`、link の台帳の N を execution の台帳の `Link` フェーズの fuel と突き合わせる
  FBCc-AT-03 の `fbcc_at_03_link_ledger`、`fuel_accounting_revision` が `7` であることを確かめる `tests/audit_core.rs` の F2a-AT-03 と
  `tests/differential.rs` の FBCb3-AT-05 ほか）が期待値を変えずに通ることで、execution の台帳と link の台帳が同じ script・同じ budget で
  使う fuel が変わらないことを確かめる。期待値を変えないと通らないなら課金表が変わったことになり、Q5 = A の前提が崩れるので、実装役は
  期待値を直さずに止まる（`needs-design`）。
- **CPB-AT-05**（§6.7 の差分テスト）: `tests/vm_parity.rs` に、`TreeWalk` と `VmExperimental` の engine で同じ source・同じ budget を
  compile し、成功する上限と超える上限（`SingleSourceBytes` と `Fuel`）で `CompileErrors`（code と `safe_message`）が一致するケースを
  足す。`KNOWN_DIFFS` は 0 件のまま。

既存テストとの両立（main `5d5830e` で確かめた）: compile の台帳の fuel は link の台帳の root の分と同じ値（範囲 1.）なので、同じ budget を
compile と link に渡す経路で、compile が超える script は link の台帳でも超える。ただし import があり `module_resolver` が未 grant の
script は、今は link の step 1 の `Denied`（`src/embedding.rs:1314-1316`）が root の `charge_source`（`:1327`）より先に返るので、root が
上限を超えていても `Denied` だった。変更の後は compile の `BudgetExceeded`（phase `Compile`）に移る（範囲 1. の Q6 = A。CLI では
`--allow-import-root` を促す診断から予算超過の文言に移る。範囲 5.）。この組み合わせを固定する既存テストは、facade の
`lrb_at_02_root_charge_and_denied_order`（`src/embedding.rs:8404`）だけで、root を `compile_root`（`:7479`。`CompileOptions::default()`）で
compile し、厳しい budget は `LinkRequest` にだけ渡すので、変更の後も `Denied` のまま通る（CPB-AT-01 の Q6 = A のケースの後半と同じ形）。CLI の `Denied`
のテスト（`tests/cli_safe_profile.rs` の `relative_import_tree_requires_import_root` ほか、`tests/differential.rs:1184` の (a)）は
`TSUMUGI_MAX_*` を渡さず root が既定の上限の中なので変わらない。`TSUMUGI_MAX_*` を渡し import を含む CLI のテスト（`tests/integration.rs` の
`import_outside_sandbox_is_blocked_in_both_engines`・`import_count_limit_gates_file_execution`・
`import_source_bytes_charged_allows_execution_within_limit`・`eca_at_03_cli_exit_codes_match_outcome_mapping`・
`lrb_at_04_link_budget_exceeded_uses_run_wording_in_both_engines`、`tests/differential.rs` の `fbcc_at_02_cli_file_import`・
`fbcc_at_02_cli_repl_import`）はどれも `--allow-import-root` を渡すので、この組み合わせに当たらない（`TSUMUGI_MAX` と `import \"` の
両方を含む `tests/` のファイル（`tests/integration.rs`・`tests/differential.rs`）を grep し、両方を含むテスト関数を読んで確かめた。
文字列の組み立て方が違う形（`import` を別の変数や format で作るもの）はこの探し方で漏れうる。CLI の外の
形（`Engine::link` を直接呼ぶテストで resolver 未 grant と厳しい budget を compile にも渡すもの）は、compile に budget を渡す入口が
今は無いので存在しない）。import の無い script では compile の最小の fuel C と link
の最小の fuel L が等しく、import のある script では C ≤ L である。CLI の最小 fuel のテストの N は max(L, L + E)（fuel-bulk-charge-c の
FBCc-AT-02 の式）で、C ≤ L なので変わらない。`TSUMUGI_MAX_SINGLE_SOURCE_BYTES`・`TSUMUGI_MAX_SOURCE_BYTES` の 2 つの integration
テストは、止まる台帳が link から compile に移るが、文言が同じ（範囲 3.・5.）で、REPL の submission ごとに 1 回だけ出る（compile が
止まると link を呼ばない）ので期待値は変わらない。`CompileOptions::default()` を使う既存テストの source は 2 MiB 未満で（`tests/`・`src/`
に 2 MiB を超える source を compile するテストは無い。`repeat(` の大きな回数と `MIB` で grep した）、AST node も 20,000,000 未満なので
通る。`CompileOptions { retain_source: … }` の struct literal は field が増えるので、`..CompileOptions::default()` を足す形の機械的な
追従が要る（§14.1 の行数の外のテストを含む。`src/` の production は `src/main.rs` 4 か所（`:359`・`:618`・`:884`・`:998`。`:1279` は `#[cfg(test)]` の `cli_tests` の中）と `src/engine.rs` 1 か所）。`CompileDiagnosticCode`
を網羅的に `match` する箇所は `src/`・`tests/` に無い（`grep -rn 'CompileDiagnosticCode::'` で確かめた。どれも等号か `matches!`）。

**文書**（実装 PR）: [組み込みAPI仕様](embedding-api.md) の逸脱一覧の「`Engine::compile` … が予算を持たない」の行（§4 の目標を
判断の反映で直したときに設計 PR #760 が足した）を外し、ほかに差があれば足す。本仕様の
冒頭の未実装範囲の §4.1 の行から「`Engine::compile` … どの台帳でも止まらない」の文と後続の列の「`Engine::compile` の lex・parse の
仕事は compile-parse-budget」を外し、正の一覧に「root source の `ceil(bytes / 64)` と AST node の 1 / node を compile の台帳（facade の
`CompileOptions.budget`、scheduler は §3.1 の既定の上限）で。compile-parse-budget、版 `7` のまま」を足す。あわせて冒頭の逸脱一覧に、
scheduler の `Engine::compile`（`src/engine.rs`）が budget を受け取らず、上限が host の選べない §3.1 の既定に固定されている（context の
budget が既定より厳しくても既定の上限まで lex・parse する）ことを、直す先を [組み込みAPI仕様](embedding-api.md) の E10 の統合とする行
（発生スライスは compile-parse-budget）として足す（Q4 = A の取り残し。正の一覧の「scheduler は §3.1 の既定の上限」だけで済ませない）。lex・parse の途中で止まらないこと
（範囲外の 2 つ目）は既知の例に「網羅ではない」と添えて残す。[脅威モデル](threat-model.md) の逸脱一覧の TM-005 の行の
「`Engine::compile` の lex・parse はどの台帳でも止まらない」を、残りの範囲（lex の前の上限で抑え、途中では止まらない）に合わせて直す。
[Capability Model仕様](capability-model.md) の逸脱一覧の「import があり `--allow-import-root` を渡さず、root が compile の予算を超える実行が … `Denied` になる」の行（§14.1 の目標を判断 Q6 = A の反映で直したときに設計 PR #760 が足した）を外す。
`src/embedding.rs` の `CompileOptions`・`compile` の doc と、`src/engine.rs` の `compile` の doc を合わせる。

**想定の変更規模**: `src/` 約 110〜200 行（§14.1 の数え方で `#[cfg(test)]` とテスト・文書を除く。`CompileOptions` の field と手書きの
`Default` 約 15〜20、`CompileDiagnosticCode::BudgetExceeded` 約 5、`compile_inner` の台帳と 2 か所の課金と超過の写し 約 30〜45、scheduler の
`compile` 約 20〜30、CLI の 4 経路で budget を compile の前に作って渡す変更 約 20〜35、doc 約 20〜60）。触る仕組みは compile の
budget の課金 1 つ（facade と scheduler の compile が同じ `charge_source`・`charge_ast_nodes` を通り、両 backend に共通）、受入基準 5。
§14.1 の単独の上限（1000 行）に収まる。テストの追従（行数の外）: `CompileOptions { … }` の struct literal 28 か所（`tests/`）と
`src/` の `#[cfg(test)]` の中の分に `..CompileOptions::default()` を足す。

**触る trust boundary と脅威**: B1（lexer / parser。非信頼の source の入力検証境界）。TM-005（CPU の占有。compile の lex・parse を
`total_fuel` の `ceil(bytes / 64)` で lex の前に止める。受入基準は CPB-AT-02・04、既存の §11 の TM-AT-05）、TM-006（巨大な source での
OOM。`max_single_source_bytes`・`max_source_bytes` を lex の前に判定する。CPB-AT-01・03、既存の TM-AT-06 の source の N-1/N/N+1）、
TM-024（load 経路の差で policy を迂回させない。root も import と同じ `charge_source` の上限で止まり、facade と scheduler の 2 つの入口が
同じ既定の上限で止まる。CPB-AT-03）。B2〜B6 には触れない（capability・host function・adapter・監査・OS の境界の経路を変えない）。

**判断の候補**（設計 PR に書いた）:

- Q1: compile の lex・parse を何で止めるか（A: `CompileOptions` の budget と compile の台帳。B: engine 全体の compile の上限。C: 目標の
  文を見直し compile を予算の外に置く）。
- Q2: `CompileOptions.budget` の既定（A: `Default` を残し §3.1 の既定の上限。B: `Default` を外し必須にする。C: `Option` で `None` は
  上限なし）。
- Q3: 超過の返し方（A: `CompileDiagnosticCode::BudgetExceeded(BudgetExceeded)`。B: 構造を持たない variant と文言だけ。C: compile の
  戻り値の型を変える）。
- Q4: scheduler の `compile`（A: 形を変えず §3.1 の既定の上限で止める。B: budget の引数を足す。C: 範囲から外す）。
- Q5: 会計版（A: `7` のまま。B: `8` に上げる）。
- Q6（Gemini のレビューの G3 をレビュー役が 659fff4 で再現して足した。
  https://github.com/kamonabe1927/Tsumugi/pull/760#issuecomment-7711186508 ）: import あり・resolver 未 grant・root が上限超えの入力で、
  facade・CLI の結果が link の `Denied` から compile の `BudgetExceeded` に移ることをどう扱うか（A: compile が link より前の段階として
  受け入れ、範囲と既存テストとの両立に書き、受入基準を 1 ケース足す。B: import を含む script の root の超過の判定を link まで遅らせる。
  C: CLI は compile に既定の budget を渡し、`TSUMUGI_MAX_*` は link と run にだけ使う）。

**判断の記録**（設計 PR #760 の判断の候補。判断役が選択（PR #760、2026-12-14）: Q1〜Q5 = A。
https://github.com/kamonabe1927/Tsumugi/pull/760#issuecomment-7704382987 ）:

- **Q1 = A（`CompileOptions` の budget と compile の台帳で止める）**: [マニフェスト](manifesto.md)原則 3 と [脅威モデル](threat-model.md)
  §1 の用語（「実行」は root source の compile を含む）に合い、§3 の `ExecutionPhase::Compile`・§4.1 の「compile・import link 中」・§5.3・
  §7.2 がそのまま当たる。link の台帳の root の分（main `5d5830e` の `src/embedding.rs:1327`・`:1331`）と同じ関数・同じ値を lex の前と
  parse の後に払うので、同じ budget を compile・link に渡せば同じ数え方で判定される（原則 5、優先順位の表「制御可能な最悪時負荷」
  「一貫した意味論」。[組み込みAPI仕様](embedding-api.md) §14 の PR #494 の Q2 = A と同じ形）。§4 の `CompileOptions` の変更は alpha の
  公開 API の変更で、「目指さないもの」（alpha の完全な後方互換）の範囲。採らなかった案: B（engine 全体の compile の上限）は反しは
  しないが、compile の上限が engine 全体の 1 つになり、execution ごとの budget と別の値で判定され、compile と link・run が同じ budget に
  対して判定する形が崩れる（原則 5）。C（compile を予算の外に置く）は、非信頼の source の lex・parse がどの上限でも止まらないまま残り、
  threat-model の「実行」から compile を外す（fuel-bulk-charge-c の Q2 = C（PR #672）の理由とも食い違う）。原則 3 に反しうるので選ばない。
- **Q2 = A（`Default` を残し、budget の既定は §3.1 の既定の上限）**: 既定でも有限の上限（`BudgetConfig::for_legacy`、main の
  `src/budget.rs:447`。clock を取らない）で止まるので原則 3 を満たし、目標 §4 の `impl Default for CompileOptions` を保てる。host が厳しい
  値を選びたければ budget を渡せる。変更が小さい（原則 8）。採らなかった案: B（`Default` を外し必須にする）は反しないが、既定が有限なら
  渡し忘れでも上限なしにはならず利得が小さいうえ、目標 §4 の `Default` を消し `default()` の 21 か所と struct literal を書き換える。
  C（`Option` で `None` は上限なし）は既定の入口が予算を持たない。原則 3 に反しうるので選ばない。
- **Q3 = A（`CompileDiagnosticCode::BudgetExceeded(BudgetExceeded)`）**: 予算超過を構造化した正式な結果として返す（原則 6・原則 7、
  優先順位の表「構造化された停止・失敗」）。§3 の `BudgetExceeded`（main の `src/budget.rs:723-724` で `Debug, Clone, Copy, PartialEq, Eq`。
  `CompileDiagnosticCode` の derive と両立する）をそのまま持たせ、resource・limit・phase `Compile` を host が取れる。足す公開 item は
  variant 1 つ（原則 8）で、文言は link・run の超過と同じ（原則 5）。採らなかった案: B（構造を持たない variant と文言だけ）は、どの
  resource で止まったかが文言でしか分からず、host が構造化して記録できない（原則 7）。C（compile の戻り値の型を変える）は反しないが、
  `compile` のすべての呼び出しと目標 §4 の signature が変わり、A で足りる区別に対して変更が大きい（原則 8）。
- **Q4 = A（scheduler の `compile` は形を変えず §3.1 の既定の上限で止める）**: facade と同じ関数・同じ 2 か所で有限の上限で止まり、
  scheduler の入口だけが止まらない差（TM-024 の形。fuel-bulk-charge-c の「後続のスライス `compile-parse-budget` の決め方」）が残らない
  （原則 3）。context の budget は、handle 経路の `Link` フェーズで今も root の `charge_source`・`charge_ast_nodes` を判定している（main の
  `src/eval.rs:1152`・`:1175`、`src/vm.rs:711`・`:757`）。scheduler の公開面の breaking 変更は E10 との順序で決めるという既存の扱い
  （本仕様冒頭の逸脱一覧の前文、#288 の Q2 で C を採らなかった理由）と一貫する。A が原則 3 に触れるのは「scheduler の compile の上限を
  host が選べない」点で、上限そのものは有限になり main を今より悪くしない（今は上限なし）。host が値を選ぶ入口は facade（Q1 = A）にあり、
  scheduler は E10 で facade と統合する。判断役が設計で守ることとした点として、この残り（context の budget が既定より厳しくても compile は
  既定の上限まで lex・parse する）を取り残しとして、直す先（E10）と一緒に冒頭の逸脱一覧に書く（範囲 4.・範囲外・「文書」。正の一覧に
  入れるだけにしない）。採らなかった案: B（budget の引数を足す）は反しない。host が値を選べる点は A より原則 3 に近いが、統合（E10）の前の
  alpha の面の signature を変え、`compile(&str)` の呼び出し（`src/engine.rs` と `tests/` に 200 か所前後）を書き換える（原則 8）。
  C（範囲から外す）は入口による差が残る。原則 3 に反しうるので選ばない。
- **Q5 = A（`fuel_accounting_revision` は `7` のまま）**: §3.1 は版を上げるのを「課金表を変える変更（charge point の追加・課金値の変更）」と
  する。§4.1 の行と値は変わらず、execution の台帳と link の台帳が同じ script・同じ budget で使う fuel も変わらない（compile の台帳は別の
  新しい台帳で、払うのは版 `5` で入った source と AST node の行）。版が識別するもの（execution の課金。監査の `ExecutionStarted` に載る値）は
  変わらないので、版を上げると課金が同じなのに `7` を指定する host が拒否される（原則 5・原則 8）。前例は、課金表を変えない課金の変化で
  版を上げなかった fix-contains-budgeted-equality・fix-cow-copy-parity。判断役が設計で守ることとした点として、既存の最小 fuel のテストで
  execution と link の台帳の値が変わらないことを確かめる（CPB-AT-04）。採らなかった案: B（`8` に上げる）は反しないが、課金表が変わらない
  のに版だけが上がり、版の意味（§4.1 の課金表の版）がぼやける。
- **Q6 = A（compile の超過が link の `Denied` より先に出ることを受け入れる）**（判断役が選択（PR #760、Q6 = A）。
  https://github.com/kamonabe1927/Tsumugi/pull/760#issuecomment-7711208616 ）: compile は link より前の別の段階で、root の lex・parse を
  host の上限で lex の前に止めることがこのスライスの目的そのものである（原則 3・原則 1、優先順位の表「制御可能な最悪時負荷」）。A はその
  順を入力の中身で分けずに保ち（原則 5）、[組み込みAPI仕様](embedding-api.md) §14 fix-link-request-budget-charge の Q5 = B（LRB-AT-02）は
  `Engine::link` の中の順としてそのまま残る。同 §5 の「resolver capabilityなしでimportがあれば resolver call 0で terminal `Denied`」は link の
  規則で、compile が失敗した入力は link に届かない。この入力で compile の `BudgetExceeded` になっても resolver call は 0 で、何も読まず何も
  実行せず、権限は 1 つも増えない（原則 2 に反しない）。失敗は構造化された結果のまま（原則 6）で、CPB-AT-01 に足したケースが結果の移りを固定する
  （原則 9）。CLI・facade で観測される結果が変わる（`Denied` → compile の `BudgetExceeded`、CLI は `--allow-import-root` を促す診断 →
  予算超過の文言）ことは、alpha の CLI・API の後方互換を目指さない（「目指さないもの」）範囲である。判断役が main `5d5830e` で確かめた
  こと: `link_inner` は resolver 未 grant + import の `Denied` を root の `charge_source` より前に返し、CLI は compile の失敗で link を呼ばずに
  返す。採らなかった案: B（root の超過の判定を link まで遅らせる）は、import を含むかどうかは parse しないと分からないので、import を含む
  root は host の上限を超えていても compile が lex・parse してしまい、範囲 1. と CPB-AT-01 の「lex の前に止める」が import 1 文で外れる
  （原則 3・1 に反しうる）。予算の判定が入力の中身で分かれる（原則 5）。C（CLI の compile に既定の budget を渡す）は、CLI の compile が host
  の `TSUMUGI_MAX_*` で止まらず、範囲 5. と CPB-AT-04 の目的が崩れる。原則 3 に反しうるので選ばない。
  反映: 範囲 1.・5.、既存テストとの両立、CPB-AT-01 のケース（手順書 §14.1 の受入基準 5 項目以内に収めるため、新しい ID にせず
  source の上限の CPB-AT-01 に足した）に書き、[Capability Model仕様](capability-model.md) §14.1 の CLI の文（`--allow-import-root`
  を渡さない import は `Denied`）に、root が compile の予算を超える実行は compile の予算超過で止まることを判断の反映の commit で添えた
  （現状との差は [組み込みAPI仕様](embedding-api.md) の逸脱一覧の「`Engine::compile` … が予算を持たない」の行が持ち、実装 PR がその行を外す）。

### fix-contains-budgeted-equality 実装スライス（`contains` の等価判定を予算付き比較へ）

issue #290 から作ったスライス（不具合の修正、`slices.toml` の `fix-contains-budgeted-equality`）。issue の仕分けで「受け入れ」とし、判断は要らないとした部分である（[言語仕様](language-spec.md)「等価比較」の「この規則は`contains`のように等価判定を使う組み込み関数でも共有する」で直し方が決まる）。

- **現状の不具合:** `contains(list, x)` は `src/builtin_core.rs` の `builtin_contains` で `Vec::contains`（`Value` の `PartialEq`）を使う。`PartialEq` は List / Dict を Rust の再帰でたどり、fuel を課金せず、共有された入れ子（DAG）を枝刈りしない。このため `a = [a, a]` を 60 回繰り返した値どうしの比較が指数時間になり、fuel・deadline・cancel のどれでも止まらない（issue #290 の再現 2。CLI の 30 秒の deadline も効かない）。`==` / `!=` は REV-001 で予算付きの `BudgetLedger::values_equal`（`src/budget.rs`、worklist で走査し List / Dict のペアごとに fuel 1 を課金、比較済みペアを枝刈り）へ移っており、`contains` だけが取り残されている。
- **実装範囲:**
  - `contains` の第 1 引数が List のとき、各要素と第 2 引数の等価判定を `values_equal` で行う。`sort` / `join` / `to_str` と同じく、budget を持たない `builtin_core::dispatch` へ入れず、tree（`src/builtin.rs`）と VM（`src/vm.rs`）の dispatch 境界で先に intercept する budget 付きの関数（例: `builtin_contains_budgeted`）にする。tree の式 frame 経路（tree-expr-continuation-e3）を含め、PureCore builtin を呼ぶすべての経路が同じ関数を通る。
  - 要素を先頭から順に比較し、等しい要素が見つかった時点で `true` を返す（残りの要素は比較しない）。
  - fuel 超過は `==` と同じく catch できない terminal（`BudgetExceeded(Fuel)`）になる。
  - `builtin_core::dispatch` の `"contains"` の List 分岐は使われなくなるので、`sort` などと同じく到達しない旨のコメントにするか、List 分岐を budget 付きの関数へ寄せる（Str・Dict 分岐の挙動は変えない）。
- **範囲外:**
  - 第 1 引数が Str（部分文字列）・Dict（key の有無）のときの挙動と課金。値の比較を含まないので変えない。
  - 要素を走査する per-element 課金（§4.1 の「collection elementを走査」）。F-2・`fuel-bulk-charge` の範囲で、本スライスは `==` と同じ `values_equal` の課金だけを加える。
  - 値のネスト深度の上限（同じ issue の別スライス `fix-value-nesting-depth-limit`）。
- **課金の変化:** List / Dict を要素に持つ List への `contains` は、`==` と同じく比較した List / Dict のペアごとに fuel を使うようになる。スカラーだけの List への `contains` の fuel は変わらない（`values_equal` はスカラーの比較に課金しない）。これは §4.1 の課金表に charge point を足す変更ではなく、`==` / `!=` がすでに使う比較の課金を、[言語仕様](language-spec.md)が等価判定を共有すると定める `contains` にも適用する修正なので、`fuel_accounting_revision`（§3.1。実装は F-2 で入る）の版は変えない。
- **想定の変更規模:** `src/` は 40〜80 行程度（`src/builtin_core.rs` に budget 付きの関数 20〜40 行、`src/builtin.rs` と `src/vm.rs` の intercept に各 5〜10 行、dispatch の List 分岐の整理）。テストは `tests/` に 100〜200 行。触る仕組みは「builtin の dispatch 境界での budget 付き intercept」1 つ。受入基準は 4 項目。§11.1（[開発ループ手順書](loop-runbook.md)）に収まる。
- **受入基準:**
  - **CBE-AT-01（`==` と同じ結果）:** `contains([a], b)` が、Int と Float の跨ぎ（`1` と `1.0`）、NaN、入れ子の List / Dict（`[1]` と `[1.0]`）、関数値の同一性、エラー値、型違いの組で `a == b` と同じ真偽を返す。tree-walk 版と VM 版で同じ。確かめ方: 組の表を回し、`contains([a], b)` と `a == b` の出力を比べる統合テスト（両 backend）。
  - **CBE-AT-02（共有 DAG で有限時間）:** issue #290 の再現 2（`a = [a, a]`・`b = [b, b]` を 60 回）の `contains([a], b)` が既定の budget で有限時間に `true` を返す。確かめ方: CLI を subprocess で起動し、壁時計の上限（例: 10 秒）以内に `true` を出して exit 0 で終わることを確かめるテスト（両 backend）。
  - **CBE-AT-03（fuel 超過は terminal）:** 比較が fuel を使い切る `contains`（共有しない大きな入れ子どうしの比較）が、`==` と同じ catch できない `BudgetExceeded(Fuel)` で止まり、`try` / `catch` で捕捉されない。確かめ方: 小さい `total_fuel` を設定した実行で、`try` の内側の `contains` が terminal で終わり catch 節が走らないことを確かめるテスト。
  - **CBE-AT-04（課金が `==` と一致）:** List / Dict を要素に持つ `contains([x], y)` の fuel 消費の増分が、同じ `x` と `y` の `x == y` の比較の増分と一致し、スカラーだけの List への `contains` の fuel 消費は変更前と同じである。確かめ方: 同じ入力で `contains` と `==` の usage の fuel を比べるテストと、スカラーの List で変更前の値を固定するテスト。

### fix-value-nesting-depth-limit 実装スライス（値のネスト深度上限）

issue #290 から作ったスライス（不具合の修正、`slices.toml` の `fix-value-nesting-depth-limit`）。目標の規範は[次期意味論・実装決定](semantic-decisions.md) §21（値のネスト深度上限）で、issue #290 の判断待ち Q1 で返信なしのため推奨案（A: 値を作る時点で深度を検査し、超過は catch できるエラーにする）で確定した（[開発ループ手順書](loop-runbook.md) §7.5）。

- **現状の不具合:** List / Dict の入れ子の深さに上限がなく、`x = [x]` を 20 万回繰り返した値の破棄（`src/value.rs` の `Tracked` の Drop）で host stack があふれ、プロセスが abort する（issue #290 の再現 1。tree-walk 版・VM 版とも exit 134。Dict の `d = {"a": d}` でも同じ）。比較の `TotalOrder::compare_budgeted`・`Display`・`render_into` も値を Rust の再帰でたどる。
- **実装範囲:**
  - [次期意味論・実装決定](semantic-decisions.md) §21.3 の規範のとおり、List / Dict の深度を持ち、深度が 257 以上になる値を作る操作を、値を作る前に `overflow`（`値のネストが深すぎます (上限: 256)`）で拒否する。対象の経路は §21.3 の「対象」のとおり（List / Dict リテラル、`push`、index 代入、`map` の結果）。tree-walk 版（`src/eval.rs`・`src/builtin.rs`）と VM 版（`src/vm.rs` の `ListPush` / `DictInsert` / `ListPushBinding` など）の両方。
  - 深度は値を再帰でたどらずに求める。List / Dict の backing（`src/value.rs` の `Tracked`）に深度を持たせ、作るときは要素の保存済み深度の最大 + 1 を求める（要素ごとに O(1)）。`push` は「既存の深度」と「入れる値の深度 + 1」の大きい方にする。index 代入・`pop` で深度が下がりうる場合も、§21.3 のとおり正確な深度を保つ（要素の保存済み深度を読み直す。値を再帰でたどらない）。index 代入を繰り返すループが要素数の 2 乗の時間にならないよう、読み直しは必要なときに限る（例: 最大深度の要素の数を持ち、0 になったときだけ読み直す）。具体的な持ち方は実装に任せる。
  - 上限はコンパイル時定数 `MAX_VALUE_DEPTH = 256`（`src/limits.rs`。`MAX_AST_DEPTH`・`MAX_USER_CALL_DEPTH` と同じ置き場所）。
  - 拒否したときは対象の List / Dict を変更しない（COW の detach・課金の前に検査する）。
  - 言語仕様への統合: [言語仕様](language-spec.md)の「実行安全性」に「値のネスト深度制限」の小節を足し（「コールフレーム深度制限」と同じ形: 上限・超過時・対象・設定変更）、ランタイムエラーの表に `overflow` の行を足し、章冒頭の要約文に値の深度を足す。[次期意味論・実装決定](semantic-decisions.md) §21 は統合済みと記す（§21.7）。`language_revision` で分岐せず、言語仕様のバージョン（0.21）と `LanguageRevision` は変えない（§21.6。設計 PR #297 の判断待ち Q1=A、返信なしのため推奨案で確定、[開発ループ手順書](loop-runbook.md) §7.5）。
  - [脅威モデル](threat-model.md) TM-007 の緩和策に値のネスト深度の検査を足し、TM-AT-07 に値の深度 256 / 257 の試験を足す。closure の capture の連鎖（下記の範囲外）を TM-007 の残存リスクに書く。
- **範囲外:**
  - closure の capture の連鎖（`f = fn() g() end` で前の関数値を capture し続ける）による stack 枯渇。関数値の深度は 0 と数える（§21.3）ため本スライスでは防げない。issue #290 の設計の際に確かめた事実として、20 万段の連鎖の破棄で tree-walk 版・VM 版とも abort する（exit 134）。直し方は `fix-closure-capture-chain-stack`（`todo`）の設計で決める。
  - host function の戻り値や host から渡された値そのものの深度の検査（§21.3。スクリプトが List / Dict に入れるときは検査する）。
  - 深度の計算への fuel・heap の課金（§21.3。課金しない）。
  - `contains` の予算漏れ（同じ issue の別スライス `fix-contains-budgeted-equality`）。
- **想定の変更規模:** `src/` は 300〜450 行程度（`src/value.rs` の backing の深度と生成・`push`・index 代入・`pop` の更新 150〜200 行、エラーの生成 10〜20 行、`src/eval.rs`・`src/builtin.rs` の検査の配線 50〜80 行、`src/vm.rs` の opcode の配線 50〜80 行、上限定数 5 行）。テストは `tests/` に 200〜350 行。docs は言語仕様・脅威モデル・本書の逸脱一覧。触る仕組みは「値の表現（List / Dict の backing）」1 つ。受入基準は 5 項目。§11.1（[開発ループ手順書](loop-runbook.md)）に収まる。
- **受入基準:**
  - **VND-AT-01（境界と catch）:** 深度 256 の List / Dict を List / Dict リテラル・`push`・index 代入・`map` の結果のそれぞれで作れ、深度 257 になる同じ操作が `overflow`・`値のネストが深すぎます (上限: 256)` で拒否される。`try` / `catch` で捕捉でき、`push` / index 代入の対象は変わらない。tree-walk 版と VM 版で kind・message・line が一致する。確かめ方: 経路ごとに 256 / 257 を作る script を両 backend で実行し、結果・catch した error の type / message / line・対象の `len` を比べる統合テスト。
  - **VND-AT-02（abort しない）:** issue #290 の再現 1（List を 20 万回入れ子にする）と Dict 版が、abort せず `overflow` の診断を出して exit 1 で終わる。確かめ方: debug ビルドの CLI を subprocess で起動し、exit code が 1 で stderr にメッセージがあることを確かめるテスト（両 backend）。
  - **VND-AT-03（深度は正確）:** 深度 256 の要素を index 代入・`pop` で取り除いた List / Dict は、再び入れ子にでき（深度 257 にならない）、深度の読み直しを要する index 代入を要素数ぶん繰り返しても完了する。確かめ方: 取り除いた後に `[x]` を作れることを確かめるテストと、深い要素を並べた List（例: 要素数 10 万）の全要素をスカラーへ index 代入するループが、壁時計の上限（例: 10 秒）以内に終わることを確かめるテスト（両 backend）。深度の読み直しは課金しない（§21.3）ため、fuel では要素数の 2 乗の実装を検出できず、壁時計で確かめる。
  - **VND-AT-04（上限の値で stack が足りる）:** 深度 256 の値を、call depth 128 の再帰の内側で表示（`print`・`to_str`）・比較（`==`）・`sort`・破棄しても abort しない（CLI の 8 MiB の実行スレッド、debug ビルド）。確かめ方: CLI を subprocess で起動して exit 0 で終わることを確かめるテスト（両 backend）。
  - **VND-AT-05（上限内の観測は不変）:** 深度 256 以下の値だけを使う既存のテスト（`tests/`・unit test）が期待値の変更なしで通り、fuel・`live_heap` / `peak_heap` の値が変わらない（深度の計算は課金しない）。確かめ方: 既存のテスト一式と、代表 script の usage を変更前の値で固定するテスト。
- **実装での判断（実装 PR #301 のレビュー C1、判断待ち Q1）:** 深度超過のエラーは公開型 `ControlStop` に variant を足して運ばない。`ControlStop` は変えず（§7 の「どの variant も script から捕捉できない terminal」を保つ）、tree-walk 版・VM 版の呼び出し側が値の生成・変更の primitive（`Value::new_list` / `new_dict` / `list_push_tracked` / `index_set_tracked`）を呼ぶ前に crate 内部の検査（`Value::check_element_depth`）で深度を確かめ、超過なら catch できる `overflow` を直接返す。深度の要約と検査の関数（`ChildDepth`・`depth` など）は `pub(crate)` にし、公開の生成関数（`Tracked::new` / `constant` / `new_via_handle`）に trait 境界を足さない。理由: 公開 API を増やさず（[マニフェスト](manifesto.md)原則 8、§21.6 が公開 API を増やさない理由と同じ）、停止理由の型の意味を一つに保つ（原則 5）。返信なしのため推奨案で確定（Q1=B、[開発ループ手順書](loop-runbook.md) §7.5）。
- **実装での判断（実装 PR #301 の再レビュー 43e885d の C1、判断待ち Q1）:** List / Dict リテラルの深度は、要素・値を 1 つ評価して入れるたびに検査する（VM の `ListPush` / `DictInsert` と同じ位置）。tree-walk 版も同じ位置で検査し（`src/eval.rs` の List / Dict リテラルの 2 経路 × 2 か所。`check_collection` の後、要素を入れる前）、リテラルを作り終えてからまとめて検査しない。`[e, print("side")]`（`e` は深度 256）は両 backend で `side` を出す前に `overflow`、`{"a": e, "a": 1}` も両 backend で `overflow` になる。VM・バイトコードは変えない。VND-AT-01 に両入力の paired test を足した。理由: 「List / Dict に値を入れるたびにその値の深度を見る」という 1 つの規則が §21.3 の「List / Dict に値を入れるすべての経路」と同じ読み方になり、collection の上限の検査順とも揃う（[マニフェスト](manifesto.md)原則 5・8）。返信なしのため推奨案で確定（Q1=A、[開発ループ手順書](loop-runbook.md) §7.5）。
- **実装での判断（実装 PR #301 の再レビュー 4b95225 の C1、判断待ち Q1）:** List の最も深い要素の差し替えや `push` / `pop` の往復で `settle_child_depth` が全要素を読み直し、時間が要素数の 2 乗になる件は、実装を変えずに未実装範囲として記録する（上の「未実装範囲」の表の 1 行）。受入基準 VND-AT-03 は満たしており、1 回の読み直しは `max_collection_elements`、回数は fuel で上限があるので止まらなくはならない。直し方（backing に深度ごとの子の数の histogram を持たせる、または読み直しへ fuel を課金する）は、前者が論理サイズに入らないメモリを足し、後者が §21.3「課金しない」と VND-AT-05 を変えるため、どちらも spec の判断を要するので `needs-design` の [issue #304](https://github.com/kamonabe/Tsumugi/issues/304) に回す。spec の目標の章は変えない。返信なしのため推奨案で確定（Q1=B、[開発ループ手順書](loop-runbook.md) §7.5）。

### fix-limits-call-order-doc 実装スライス（`MAX_USER_CALL_DEPTH` の doc を current と target に分ける）

loop:drift #302 の D-21 から作ったスライス（文書と実装のずれの修正、`slices.toml` の `fix-limits-call-order-doc`）。目標の規範は[次期意味論・実装決定](semantic-decisions.md) §17.5.2（REV-012）の「`src/limits.rs` の doc comment は current と target を混在させず、どちらの revision の契約かを明記する。実装が現行のうちは current を書く」で、#302 の Q3=A（返信なしのため推奨案で確定、当時の[開発ループ手順書](loop-runbook.md) §7.5）でこのスライスを足すことにした。

- **現状のずれ:** `src/limits.rs` の `MAX_USER_CALL_DEPTH` の doc comment（「いつ拒否するか」）は「動的 callee は先に一度だけ評価・分類し、user callable の場合だけ引数評価より前に深度を検査する」と、target（callee 先行、[次期意味論・実装決定](semantic-decisions.md) §5.1）の順を current の区別なしに書く。実装は [言語仕様](language-spec.md)「ユーザー定義関数の呼び出し順序」のとおり「step と深度を検査してから callee を評価する」（tree は `src/eval.rs` の user call の準備で `begin_user_call` が callee の評価より前。VM も観測上同じ）。この差は[次期意味論・実装決定](semantic-decisions.md)の逸脱一覧（§5.1・§17.5）にある。
- **実装範囲:**
  - `MAX_USER_CALL_DEPTH` の doc comment の「いつ拒否するか」を、current と target に分けて書く。current: 128 個目の user frame は実行でき、129 個目を作る直前に拒否する。user call では step と深度の検査が callee の評価より前にあり、検査に失敗すると callee 式と引数を評価しない（言語仕様「ユーザー定義関数の呼び出し順序」へのリンクか節名を書く）。target: 次の `LanguageRevision` で callee 先行へ切り替える予定であること（[次期意味論・実装決定](semantic-decisions.md) §5.1・§17.5.2）と、切り替えの commit でこの doc を target へ書き換えること。
  - 「何を数えるか」と、tree と VM が同じ境界を判定する段落は、current と target で変わらないので残す。
- **範囲外:**
  - 評価順の切り替え（callee 先行への変更）。`LanguageRevision` を上げる破壊的変更で、tree / compiler / VM / callback を同じ commit で変える（§17.5.2）。まだスライスは無い。
  - `src/limits.rs` 以外のコメント・コード、[言語仕様](language-spec.md)・[次期意味論・実装決定](semantic-decisions.md) の本文。逸脱一覧の行（§5.1・§17.5）は評価順のずれそのものを記録しているので、このスライスでは消さない。
- **想定の変更規模:** `src/` はコメントだけで 10〜20 行程度（`src/limits.rs` の doc comment）。コードとテストの変更は無い。触る仕組みは「`src/limits.rs` の doc comment」1 つ。受入基準は 2 項目。§14.1（[開発ループ手順書](loop-runbook.md)）に収まる。
- **受入基準:**
  - **LCD-AT-01（current と target を分ける）:** `MAX_USER_CALL_DEPTH` の doc comment が、current（step と深度の検査が callee の評価より前。言語仕様「ユーザー定義関数の呼び出し順序」）と target（callee 先行。次の `LanguageRevision` で切り替え、[次期意味論・実装決定](semantic-decisions.md) §5.1・§17.5.2）を見出しか前置きで区別して書き、current の記述が tree（`src/eval.rs` の `begin_user_call` の位置）と VM の実装に合う。確かめ方: レビューで doc comment と実装・言語仕様を照合する。`cargo doc --no-deps --document-private-items` で `src/limits.rs` を指す警告が出ない（ほかの警告の件数は main から増えない。`MAX_USER_CALL_DEPTH` は `pub(crate)` なので `--document-private-items` が要る）。
  - **LCD-AT-02（挙動は変えない）:** `src/` の差分がコメント行だけで、既存のテストが期待値の変更なしで通る。確かめ方: 差分の確認と `cargo test`。

### fix-push-snapshot-writeback 実装スライス（`push` を第 1 引数の snapshot へ追加して書き戻す）

issue #293 から作ったスライス（不具合の修正、`slices.toml` の `fix-push-snapshot-writeback`）。issue の仕分けで「受け入れ」とし、実装を仕様に合わせて直すことにした部分である。直し方は[言語仕様](language-spec.md)「コンテキスト依存組み込み関数の呼び出し順序」の「`push`は第1引数の値を読み取ってから第2引数を評価し、そのsnapshotへ値を追加して同じbindingへ書き戻し、`null`を返す。第2引数の評価中に同じbindingが再代入・変更されても、最終的には先に読み取ったsnapshotを基にしたListを書き戻す」（AUD-012 で規範化、[設計メモ](design.md)「context依存builtin契約の統一（AUD-012）」）で決まり、仕様の側は変えない。本節の「Slice 6: VM charge parity」の in-place 化（push/pop の full-clone 差の解消）は peak_heap の parity のための実装の選択で、この意味論を変える決定は記録されていない。

- **現状の不具合:** `push` は第 2 引数を評価した後の binding の現在値へ追加する。tree-walk 版は代入先の cell だけを第 2 引数の評価より前に解決し（`src/builtin.rs` の `push_target_cell`）、値は読まずに、評価後に `apply_push` で cell の現在値へ in-place で追加する（同期経路 `builtin_collection` と、tree-expr-continuation-e3 の式 frame 経路 `src/eval.rs` の両方）。VM 版は第 2 引数だけを compile してから `ListPushBinding`（`src/compiler.rs`、`src/vm.rs` の `list_push_binding`）で binding storage の現在値へ in-place で追加する。このため issue #293 の再現（`let xs = [1]`、`g` の中で `xs = [7, 8]` として `2` を返し、`push(xs, g())`）は両 backend とも `[7, 8, 2]` を出す。仕様どおりなら `[1, 2]` である。第 2 引数の評価中の in-place の変更（`push(xs, 9)`・`xs[0] = 5` など）も、仕様では捨てられるべきところが残る。言語仕様の「現在の既知非適合」はこのスライスの設計 PR で載せた。
- **実装範囲:**
  - `push(識別子, 式)` の 3 経路（tree の同期経路、tree の式 frame 経路、VM）で、第 2 引数を評価する前に第 1 引数の binding の値を snapshot として読む。snapshot は値の clone（List なら backing の `Rc` を 1 本増やすだけで、要素は複製しない）で、heap の課金は増やさない。未定義の binding は今と同じく第 2 引数の評価より前に報告する（tree は `get_cell` の失敗、VM は global なら `RequireGlobal` に相当する検査）。VM は、第 2 引数の bytecode の前に snapshot を operand stack へ積む命令を出し、`ListPushBinding` は snapshot と値の 2 つを pop する形にする（命令を足すか `ListPushBinding` の stack 効果を変えるかは実装で選んでよい。`src/verifier.rs` の stack 効果の検査も合わせて直す）。
  - 第 2 引数を評価した後、言語仕様の手順 4 のとおり、評価済みの値（snapshot と第 2 引数の値）について型と上限を検査する。snapshot が List でなければ `builtin_type`（`builtin_arg_type(line, "push", 1, "List", snapshot)`）、snapshot の長さ + 1 が collection の上限を超えれば今と同じ上限のエラー、値のネスト深度は今と同じく第 2 引数の値で検査する。第 2 引数の評価中に binding が List 以外へ再代入されても、snapshot が List ならエラーにしない。
  - 書き戻しは、snapshot を基にした List を同じ binding へ書く。binding の現在値の backing が snapshot と同じ（`Rc::ptr_eq`。第 2 引数の評価中に再代入も変更も無かった）なら、snapshot を drop して backing を一意所有へ戻してから、今と同じ in-place の delta 課金（`list_push_tracked` / `budget_list_push`）で追加する。違えば（再代入された、または snapshot を共有していたため第 2 引数の評価中の変更が COW で別の backing になった）、snapshot へ追加した List を binding へ書き戻す（snapshot の backing が一意所有なら in-place、共有されていれば今の `push` と同じく `detach_list` の COW 複製）。どちらの場合も、書き戻しの前に今と同じく binding を AUD-024 の rollback journal に記録する（tree は `journal_cell`、VM は `checkpoint_cell` / `checkpoint_stack_slot`）。
  - 第 2 引数の評価がエラーで終わったときは書き戻さない（binding は第 2 引数の評価が残した状態のまま）。snapshot は drop する。
- **範囲外:**
  - `pop`（第 2 引数が無く、評価中に binding が変わる経路が無い）と index 代入（`xs[i] = v`。[設計メモ](design.md)のとおり target 解決後に index・value の評価中の変更を保持する別の契約）。
  - 言語仕様の本文と `LanguageRevision`。本スライスは既にある規範への非適合の修正で、仕様 revision は 0.21 のまま変えない。
  - `builtin_core` の `builtin_push`（registry 契約とエラーメッセージ parity のため残置されているもの）の挙動。
  - VM の builtin 名の呼び出しの lowering の共有（`fix-vm-builtin-call-lowering`）。本スライスの後に実装される（`order` が後）ので、そのスライスでは snapshot を積む命令を builtin 経路の「引数より前」の部分として扱うことになる。
- **課金の変化:** 第 2 引数の評価中に binding が再代入も変更もされない `push`（既存の script のほぼすべて）は、heap・peak_heap・fuel・step が変更前と同じである（snapshot は `Rc` の複製で課金せず、追加の前に drop するので in-place の delta 課金のまま）。第 2 引数の評価中に同じ binding を変更・再代入する script だけは heap の課金が変わる。in-place で変更する script では、snapshot が backing を共有しているため、その変更が COW 複製になり heap の課金が増える。別の値へ再代入する script では、snapshot が古い backing を書き戻しまで保持するため、変更前は再代入の時点で release されていた古い backing が書き戻しまで live のまま残り、その間の live heap と peak_heap が増える（例: issue #293 の再現では、変更前は `xs = [7, 8]` の時点で `[1]` の backing が release されるが、変更後は `[1]` と `[7, 8]` が同時に live になる）。どちらも仕様が snapshot を残すと定めているための複製・保持で、§4.1 の課金表に charge point を足す変更ではないので、`heap_accounting_revision`・`fuel_accounting_revision` の版は変えない。
- **想定の変更規模:** `src/` は 80〜180 行程度（tree の 2 経路で snapshot を読み比べて書き戻す共通の関数 30〜60 行と各経路の呼び出し、式 frame への snapshot の保持 10〜20 行、`src/compiler.rs` の push の lowering 10〜20 行、`src/vm.rs` の `list_push_binding` 30〜60 行、`src/opcode.rs`・`src/verifier.rs` 10〜20 行）。テストは golden fixture と統合テストで 150〜300 行。触る仕組みは「`push` の書き戻し」1 つ（3 経路が同じ規則を通る）。受入基準は 5 項目。§14.1（[開発ループ手順書](loop-runbook.md)）に収まる。
- **受入基準:**
  - **PSW-AT-01（再代入しても snapshot を書き戻す）:** issue #293 の再現が両 backend で `[1, 2]` を出す。同じ形を、global・関数の local・closure が capture した binding・`for` の本体の中のそれぞれで、第 2 引数の関数の中で同じ binding を別の List へ再代入する場合について確かめ、どれも snapshot に値を足した List になる。確かめ方: tree / VM の両方で走る golden fixture（`tests/fixtures/` と `tests/integration.rs` の `fixture_tests!`）。
  - **PSW-AT-02（第 2 引数の評価中の変更も捨てる）:** 第 2 引数の関数の中で同じ binding へ `push(xs, 9)`・`xs[0] = 5`・`pop(xs)` をしてから値を返す場合、結果は snapshot に値を足した List で、その変更は残らない。別名（`let ys = xs` を先に取った binding）から見た値は、COW の規則（[次期意味論・実装決定](semantic-decisions.md) §11）どおり影響を受けない。確かめ方: PSW-AT-01 と同じ golden fixture。
  - **PSW-AT-03（検査は評価済みの snapshot で）:** snapshot が List でない binding への `push` は、第 2 引数で List へ再代入しても、第 2 引数を評価した後に `builtin_type` の catch できるエラーになる（第 2 引数の副作用は起きる）。snapshot が List なら、第 2 引数で `5` へ再代入してもエラーにならず snapshot に足した List を書き戻す。未定義の binding は第 2 引数の副作用より前に catch できる name エラーになる（変更前と同じ）。第 2 引数の評価がエラーで終わったときは binding へ書き戻さない。いずれもエラーの kind・message・行が両 backend で一致する。確かめ方: golden fixture（`try` / `catch` で catch して出力を比べる）。
  - **PSW-AT-04（tree の式 frame 経路と REPL）:** 第 2 引数の関数の本体で slice yield が起きる実行（tree-expr-continuation-e3 の強制 yield フックを使う既存のテストの形）でも PSW-AT-01 と同じ結果になる。REPL で同じ入力の中の再代入を伴う `push` の結果が両 backend で一致し、エラーで終わった入力の後の rollback（AUD-024）で binding が入力の前の値に戻る。確かめ方: 既存の式 frame の yield テストと REPL テストへのケースの追加。
  - **PSW-AT-05（変更しない push の課金は不変）:** REV-015 Slice 6 の paired test（`tests/scaling.rs` の `push_peak_heap_has_no_full_clone_spike_across_engines`・`push_to_shared_backing_has_no_spike_across_engines`・`push_live_heap_is_linear_not_quadratic_across_engines`・`push_delta_charging_live_heap_is_linear_not_quadratic`）と、既存の `tests/differential.rs`・golden fixture・`tests/defensive_vm.rs` が期待値の変更なしで通る。push を含む differential test で fuel・step・heap / peak_heap が tree と VM で一致する。`src/verifier.rs` が変えた push の lowering を受け入れ、snapshot の無い手組みの不正な Chunk を VM が panic せず `internal` error にする。確かめ方: 既存テストと、verifier の unit test・`tests/defensive_vm.rs` への追加。

### fix-value-depth-settle-quadratic 実装スライス（深度の読み直しへの fuel 課金）

判断済みの `needs-design` [issue #304](https://github.com/kamonabe/Tsumugi/issues/304) から作ったスライス（`slices.toml` の `fix-value-depth-settle-quadratic`）。issue #304 は fix-value-nesting-depth-limit の実装 PR #301 の再レビューで見つかった件で、kamonabe の `判断:` で「読み直しへの fuel 課金」に決まった。目標の規範は[次期意味論・実装決定](semantic-decisions.md) §21.3 の「課金」と本書 §4.1 の「List / Dict の深度の読み直し」の行で、どちらもこのスライスの設計 PR で改訂した（決定記録と採らなかった histogram の理由は §21.3）。

- **現状の不具合:** List / Dict の backing（`src/value.rs` の `Tracked`）は「子の深度の最大 `child_max`」と「その深度を持つ子の数 `child_max_count`」を持ち、index 代入・`pop` で `child_max_count` が 0 になると `settle_child_depth` が全要素の保存済み深度を読み直す。この読み直しは fuel に課金しない。最も深い子がただ 1 つの List で `xs[0] = 0` と `xs[0] = e`（`e` は深い値）を往復する、または最も深い子を `pop` して `push` し直す往復では、1 往復ごとに要素数ぶんを読み直すので、時間が要素数の 2 乗になり、fuel に比例しない（issue #304 の計測で N = 50,000 のとき約 24 秒）。Dict でも、最も深い値がただ 1 つの key を浅い値で上書きすると同じく読み直す。
- **実装範囲:**
  - 読み直しが起きる 3 か所（`Value::index_set_tracked` の List と Dict、`Value::list_pop_tracked`）で、読み直す子の数ぶんの fuel を `BudgetLedger::charge_fuel` で課金する。量は、List の index 代入では要素数、Dict の index 代入では entry 数、`pop` では取り除いた後の要素数（0 なら課金しない）。§4.1 の課金表の「1 / 読み直した子」のとおり。
  - 課金は値を変える前に行う。読み直しが起きるかは、値を変える前に backing の要約と入れる値・取り除く値の深度から決まる（List の index 代入: 取り除く子の深度が `child_max` に等しく、`child_max_count` が 1 で、入れる値の深度が `child_max` より小さい。Dict の index 代入: 既存の key の上書きで同じ条件。新しい key は読み直さない。`pop`: 取り除く末尾の子の深度が `child_max` に等しく、`child_max_count` が 1）。これを `Value::detach_list` / `detach_dict`（COW の複製と heap の課金）の前に求めて fuel を課金し、超過なら対象を変えずに `ControlStop`（`BudgetExceeded(Fuel)`）を返す。fuel を heap より先に見るのは §7.2 の優先順位（`Fuel` が `HeapBytes` より先）と同じ向きにするためである。判定を読み直しの実行（`settle_child_depth`）と食い違わせないよう、判定の関数を 1 つにして両方から使う（例: 判定の結果を `settle_child_depth` に渡す）。
  - tree-walk 版（`src/eval.rs` の `budget_list_pop`・`src/builtin_core.rs` の index 代入）と VM 版（`src/vm.rs` の `OpCode::SetIndex`・`OpCode::PopUpdate`）は、どちらも上の `src/value.rs` の primitive を通るので、課金の位置と量は両 backend で同じになる。呼び出し側は primitive の `ControlStop` を既に `control_stop_to_error` で運んでいるので、変えない見込みである。
  - VM の Dict リテラルの構築（`OpCode::DictInsert`）も `index_set_tracked` を通るため、重複した key で最も深い値を浅い値で上書きすると読み直しが起きる。tree の Dict リテラル（`src/eval.rs` の `Expr::Dict`）は `BTreeMap` に入れてから最後に 1 回だけ要約するので読み直さない。§4.1 の「lowering差をscriptのfuel差にしない」のとおり、リテラルの構築では課金しない（`DictInsert` は課金しない経路で primitive を呼ぶ）。課金の対象はスクリプトの index 代入・`pop` だけである。
    - **決定記録（判断役が選択（PR #349）、Q2=A）:** 理由: VM の `DictInsert` の読み直しは lowering の差で、§4.1 の「lowering差をscriptのfuel差にしない」が script の fuel に出さないと定めている。tree と VM の fuel の一致を保ち（[マニフェスト](manifesto.md)原則 5）、変更は値の表現 1 つに収まる（原則 8）。VM に残る課金しない読み直しは、回数も 1 回の量もリテラルの entry 数で決まり、host が `max_single_source_bytes` と `max_collection_elements` で上限を制御できる（原則 1・3）。採らなかった案: B（tree の Dict リテラルでも同じ条件で課金する）は tree が読み直さないのに課金し、VM の lowering の都合を script の fuel に出す。C（VM の `DictInsert` も読み直さないようにする）は VM のリテラルの lowering と primitive の両方を変え、触る仕組みが 2 つになる（[開発ループ手順書](loop-runbook.md) §14.1）。必要になれば別のスライスで扱える。
  - [言語仕様](language-spec.md)「値のネスト深度制限」の「課金」の行を §21.3 に合わせる（読み直しのときだけ、読み直した子の数ぶん fuel を課金する。heap には課金しない）。`fuel_accounting_revision` と `language_revision` の扱いは下の「課金の変化」。
  - done にする実装 PR で、本書の未実装範囲の表から「§4.1 の『List / Dict の深度の読み直し』の課金」の行を削除する。tree の slice fuel が数えないもの（逸脱一覧の 1 行目。builtin が台帳へ直接課金する per-element fuel）に読み直しの課金も入るので、その行に index 代入・`pop` の読み直しを足す。
- **範囲外:**
  - 深度ごとの子の数の histogram（§21.3 の決定記録で採らなかった案）。
  - VM の Dict リテラルの重複 key での読み直しそのもの（課金しないまま残る）。回数と 1 回の量はリテラルの entry 数、つまり source の大きさ（`max_single_source_bytes`）で上限がある（判断役が選択（PR #349）、Q2=A）。
  - COW の複製（`detach_list` / `detach_dict` が共有中の backing を要素ごとに複製する）への per-element fuel 課金。§4.1 の「collection elementを走査・copy・生成」の一部で、`fuel-bulk-charge` の範囲。
  - tree の slice fuel に読み直しの課金を数えること（逸脱一覧 1 行目の直し方と同じ。§4.2）。
  - `BudgetCharged` 監査 event の reason の細分。読み直しの課金は他の `charge_fuel` と同じく `Operation` に集計される（`src/budget.rs` の `charge_reason_for`）。
  - `fuel_accounting_revision` の field の実装（F-2 の範囲）。
- **課金の変化:** 深度の読み直しが起きる index 代入・`pop` だけ、読み直した子の数ぶん fuel が増える。step・heap・peak_heap と、読み直しの起きない操作の fuel は変わらない。fix-value-nesting-depth-limit の VND-AT-05（「fuel・`live_heap` / `peak_heap` の値が変わらない（深度の計算は課金しない）」）は、その小節を書いた時点の記録として残し、このスライスの後は fuel について「読み直しの起きない script では変わらない」と読む（下の VDS-AT-04。`tests/value_nesting_depth_limit.rs` の代表 script は読み直しを起こさないので期待値は変わらない見込み。VND-AT-03 の時間のテストは最後に 1 回だけ 10 万要素を読み直し、設計の際の計測で tree の fuel は変更前 200,254 なので、課金後も既定の `total_fuel`（1,000,000）に収まる）。fuel の会計の変更なので `language_revision` は変えない（§3.1）。`fuel_accounting_revision` は 1 のままにし、§3.1 の「初期版は `1`」の説明に、field を実装する F-2 より前に足した課金点（このスライスの読み直し）は版 1 に含めると書き足した（F-2 は予定どおり 1 → 2）。
  - **決定記録（判断役が選択（PR #349）、Q1=A）:** 理由: `fuel_accounting_revision` は `BudgetConfig` にも監査の `ExecutionStarted` にもまだ無く、版を上げても host が選べる課金・拒否すべき旧版の指定・監査で区別される記録のどれも無い。§3.1 に版の説明を書けば spec の一貫性は保てる（[マニフェスト](manifesto.md)原則 9）。触る仕組みを値の表現 1 つに保ち（原則 8、[開発ループ手順書](loop-runbook.md) §14.1）、F-2 の設計（PR #241）とスライスの境界を変えない。採らなかった案: B（このスライスで field を実装して 1 → 2、F-2 は 2 → 3）は F-2 の範囲（field・config error の区別・監査 event の field）を持ち込み、触る仕組みが 3 つに増える。C（文書の上だけで版を 2 にする）は指定も観測もできないまま番号だけが進み、版と実装の対応が崩れる（原則 7・9）。
- **想定の変更規模:** `src/` は 30〜80 行程度（`src/value.rs` の読み直しの判定の関数 15〜30 行、3 か所の課金 10〜25 行、`settle_child_depth` の判定の共有 5〜15 行、呼び出し側でエラーを運ぶ変更があれば 0〜10 行）。テストは `tests/` と `src/value.rs` の unit test で 150〜250 行。docs は言語仕様の 1 行、本書の逸脱一覧・未実装範囲。触る仕組みは「値の表現（List / Dict の backing の深度の更新）」1 つ。受入基準は 4 項目。§14.1（[開発ループ手順書](loop-runbook.md)）に収まる。
- **受入基準:**
  - **VDS-AT-01（読み直した子の数ぶんを課金）:** 読み直しが起きる操作（最も深い子がただ 1 つの List の index 代入・Dict の既存 key の上書き・`pop`）の fuel の増分が、課金の無い同じ形の操作との差で、読み直した子の数（List の要素数・Dict の entry 数・`pop` の後の要素数）に一致する。読み直しの起きない操作（同じ深度の子が残る取り除き、より深い値・同じ深度の値を入れる index 代入、Dict の新しい key、`push`）と、最も深い値を重複した key で浅い値に上書きする Dict リテラル（`{"a": e, "b": 1, "a": 1}`。VM だけが内部で読み直す）の fuel は変更前と同じである。tree-walk 版と VM 版で fuel が一致する。確かめ方: 同じ script を両 backend で実行して `committed.fuel` を比べる統合テストと、`src/value.rs` の判定の unit test。
  - **VDS-AT-02（往復は fuel で止まる）:** issue #304 の敵対的入力（要素数 50,000 の List の最も深い要素の `xs[0] = 0` / `xs[0] = e` の往復と、最も深い末尾の要素の `pop` / `push` の往復を、`while true` で繰り返す）と、Dict の同じ形が、既定の budget で `BudgetExceeded(Fuel)` の terminal で止まり、壁時計の上限（例: 10 秒）以内に終わる。`try` / `catch` の内側でも catch されない。確かめ方: CLI を subprocess で起動して、exit code・stderr の fuel 超過の診断・経過時間を確かめるテスト（両 backend）。
  - **VDS-AT-03（値を変える前に課金する）:** 残りの fuel が読み直す子の数より少ないときの index 代入・`pop` が `BudgetExceeded(Fuel)` で止まり、超過の記録（`resource`・`requested`）が読み直す子の数を示し、対象の backing を共有する別名があっても COW の複製の heap を課金しない（`live_heap` / `peak_heap` が操作の前と同じ）。tree-walk 版と VM 版で同じ resource・同じ committed fuel になる。確かめ方: 小さい `total_fuel` を設定した実行で usage と超過の記録を比べるテスト（両 backend）。
  - **VDS-AT-04（ほかの観測は不変）:** 既存のテスト（`tests/value_nesting_depth_limit.rs` の VND-AT-01..05 と `tests/` 一式、unit test）が期待値の変更なしで通る。読み直しの起きない script で fuel・step・`live_heap` / `peak_heap` が変更前と同じで、tree と VM の differential test が一致する。確かめ方: 既存のテスト一式。期待値を変えたテストがあれば、読み直しが起きることを PR 本文に示す。

### fix-vm-dict-literal-depth-settle 実装スライス（VM の Dict リテラルの構築で深度を読み直さない）

[issue #374](https://github.com/kamonabe1927/Tsumugi/issues/374)（kamonabe が PR #349 の判断 Q2 を A から C へ変えた `判断:` の反映）から作ったスライス（`slices.toml` の `fix-vm-dict-literal-depth-settle`）。目標の規範は[次期意味論・実装決定](semantic-decisions.md) §21.3 の「リテラル」で、このスライスの設計 PR で足した。現在の差は同書の逸脱一覧の行にある。上の fix-value-depth-settle-quadratic 小節の Q2=A（VM の読み直しを課金しないまま残す）は、その時点の記録として残す。

> **目覚めの再設計（2026-12-04、loop-guard §4.5）**: 実装 PR #448 を朝の点検 11/21 の事後点検で取り消し（PR #465、原則 1）、`blocked` にしたスライスを、main `a1d14ec` で前提を見直して設計し直した。小節の末尾の「目覚めの再設計」が、上の実装範囲・範囲外・受入基準・想定の変更規模のうち、そこに書いた項目を置き換える。上の文と決定記録（PR #447）は設計時点の記録として残す。

- **現状の不具合:** VM の Dict リテラルは、空の Dict の定数を積んだあと、key と値の組ごとに `OpCode::DictInsert` で 1 つずつ入れる（`src/compiler.rs` の `Expr::Dict`）。`DictInsert` は `Value::index_set_tracked_uncharged_settle`（`src/value.rs`）を通り、値を入れるたびに backing の深度の要約（`child_max`・`child_max_count`）を更新するので、重複した key で最も深い値を浅い値で上書きすると、その場で全 entry の保存済み深度を読み直す（課金しない。PR #349 の Q2=A）。tree の Dict リテラル（`src/eval.rs` の `Expr::Dict` の 2 経路）は `BTreeMap` に入れてから `Value::new_dict` で最後に 1 回だけ要約するので読み直さない。リテラルはループで何度も評価できるので、`{"a": e, "a": 1, "a": e, "a": 1, …}` のように上書きを繰り返すリテラルを評価するたびに「entry 数 × 上書きの回数」の読み直しが起き、合計の時間と fuel の比が source の大きさに比例して開く（issue #374）。
- **実装範囲:**
  - VM の Dict リテラルの構築を tree と同じ形にする。key と値の組を入れるあいだは backing の深度の要約を更新せず（読み直しもしない）、リテラルを作り終えたときに 1 回だけ全 entry から要約する（`Tracked::summarized` と同じ要約。tree の `Value::new_dict` と同じ量の仕事）。要約は、リテラルの値がスタックから使われる前（外側のリテラルの `ListPush` / `DictInsert` の深度の検査、代入、引数など）に済ませる。作り終えたことを VM が知るための命令（例: 空でない Dict リテラルの最後に 1 回だけ出す命令、または最後の `DictInsert` の operand）は実装 PR で決めてよい（`OpCode` は `unstable-bytecode` feature の下でだけ公開され、安定した公開 API ではない）。空の Dict リテラル `{}` は今と同じ（定数の要約は 0 で正しい）。verifier（`src/verifier.rs`）が新しい命令・operand を受け付けるようにする。
  - List / Dict の backing（`Tracked`）に field を足さない（「要約が古い」の印などを持たない。[次期意味論・実装決定](semantic-decisions.md) §21.3 の決定記録で histogram を採らなかったのと同じく、§5.1 の論理サイズに入らないメモリを backing ごとに足さない）。構築中の Dict はスクリプトから見えず（スタックの上にだけあり、key・値の式からは参照できない）、エラーで構築を抜けるときは捨てられるので、要約の無い backing は外へ出ない。
  - 値を入れるたびの検査は今と同じ位置・同じ順に残す: key の型、新しい key のときの `check_collection`、入れる値の深度の検査（`Value::check_element_depth`。PR #301 の判断 Q1=A）、heap の delta 課金（`retrack_dict`）。`{"a": e, "a": 1}`（`e` は深度 256）は今と同じく `overflow` になる。
  - 課金は足さない。リテラルの構築は今も読み直しに課金していないので、fuel は変わらず、tree と VM の fuel の一致を保つ（§4.1「その他のVM内部opcode dispatch 0」。新しい命令を足す場合もその dispatch は 0）。スクリプトの index 代入・`pop` の読み直しの課金（fix-value-depth-settle-quadratic、PR #371）はそのまま残す。
  - 使われなくなる `Value::index_set_tracked_uncharged_settle` と `index_set_impl` の `charge_settle` 引数は削除してよい（`index_set_tracked` の挙動は変えない）。
  - done にする実装 PR で、[次期意味論・実装決定](semantic-decisions.md) の逸脱一覧から「VM の Dict リテラルの構築で深度を読み直す」行を削除する。
- **範囲外:**
  - `retrack_dict`（Dict の heap の delta 課金が、挿入のたびに全 key の byte 長を数え直す）による、Dict の構築が entry 数の 2 乗の時間になる件。仕組みが別なので、`slices.toml` の `fix-dict-retrack-key-bytes`（`todo`）で扱う（issue #374）。このスライスの後も、重複した key を上書きするたびに `retrack_dict` が全 key を数え直すので、VM の Dict リテラルの構築の時間は「entry 数 × 挿入の回数」のままである（読み直しと同じ形）。そのため、issue #374 の「重複した key を含むリテラルをループで評価したとき、時間が fuel に比例する」ことの壁時計での確かめは、このスライスでは読み直しの回数で確かめ（VDL-AT-01）、時間は `fix-dict-retrack-key-bytes` の受入基準に置く。issue #374 の目標（時間と fuel の比を source の大きさに依らず保つ。[マニフェスト](manifesto.md)原則 1・3）は 2 本がそろって満たされ、`fix-dict-retrack-key-bytes` が done になるまでは未達である（冒頭の逸脱一覧の `retrack_dict` の行）。
    - **決定記録（判断役が選択（PR #447）、Q1=A）:** 理由: issue #374 は「時間が fuel に比例することを受入基準で確かめる」と「`retrack_dict` はこのスライスに含めず別の fix にする」の両方を指示している。`retrack_dict` は挿入のたびに全 key の byte 長を合計し直し、`DictInsert` は上書きのときもこれを通るので、このスライス単独では時間が fuel に比例せず、壁時計では確かめられない。このスライスで直す性質（構築の途中で読み直さない）は読み直しの回数という決定的な量で確かめ（原則 9「再現可能なテストと計測」）、時間の確かめはそれが実際に成り立つ `fix-dict-retrack-key-bytes`（depends_on このスライス）に置く。2 つの指示をどちらも落とさず、スライスごとに触る仕組みを 1 つに保てる（原則 8、[開発ループ手順書](loop-runbook.md) §14.1）。採らなかった案: B（`retrack_dict` の直しをこのスライスに含める）は issue #374 の明示の指示に反し、触る仕組みが VM の lowering と heap の delta 課金の 2 つになる。C（時間の受入基準をこのスライスに置き、「変更前の半分以下」のような相対の壁時計の上限で確かめる）は `retrack_dict` の 2 乗が残るので比例を確かめたことにならず、計測も環境に左右されて再現しにくい（優先順位の表「再現可能な検証」、原則 9）。
  - List リテラル（`ListPush` は子を足すだけで読み直さない）。
  - tree のリテラルの構築（変えない）。
  - F-2 の式・操作の課金点（リテラルの entry ごとの fuel）。現状の fuel は文・反復・呼び出しだけを数える（冒頭の未実装範囲）。
- **課金の変化:** なし。fuel・step・`live_heap` / `peak_heap` は変わらない。`fuel_accounting_revision` と `language_revision` は変えない。
- **想定の変更規模:** `src/` は 40〜100 行程度（`src/compiler.rs` の `Expr::Dict` の lowering 2〜6 行、`src/opcode.rs` 0〜5 行、`src/verifier.rs` 0〜10 行、`src/vm.rs` の `DictInsert` と終わりの処理 10〜30 行、`src/value.rs` の要約を更新しない挿入と最後の要約 15〜35 行、`index_set_tracked_uncharged_settle` の削除 −10〜−20 行）。テストは `tests/` と unit test で 100〜200 行。docs は semantic-decisions の逸脱一覧の 1 行の削除。触る仕組みは「VM の Dict リテラルの lowering（compiler の出す命令・VM の dispatch・それが呼ぶ value の primitive）」1 つ。受入基準は 4 項目。§14.1（[開発ループ手順書](loop-runbook.md)）に収まる。
- **受入基準:**
  - **VDL-AT-01（構築の途中で読み直さない）:** VM で、重複した key で最も深い値を浅い値に上書きすることを繰り返す Dict リテラル（例: 1,000 個の key と、`"a": e` / `"a": 1` の組を 1,000 回）を評価したとき、全 entry の深度の読み直しがリテラル 1 つにつき作り終えたときの 1 回だけで、tree と同じ回数である。ループでそのリテラルを L 回評価したとき、読み直しの回数は L に比例し、entry 数 × 上書きの回数に比例しない。確かめ方: 全 entry から深度を要約する処理の呼び出し回数を数える unit test（例: `cfg(test)` の counter）を、両 backend で同じ script について比べる。
  - **VDL-AT-02（深度は正確）:** 重複した key で最も深い値を浅い値に上書きした Dict リテラルの深度は、作り終えた内容で決まる（`{"a": e, "b": 1, "a": 1}` は値が `1` と `1` だけになるので、深度は `e` の深度に依らず 1。スカラーの深度は 0、Dict の深度は「1 + 値の深度の最大」、[次期意味論・実装決定](semantic-decisions.md) §21.3）。その値をさらに入れ子にした値が 256 段まで作れ 257 段で `overflow` になり、tree と VM で同じ kind・message・line になる。入れ子のリテラル（`{"x": {"a": e, "a": 1}}`、`[{"a": e, "a": 1}]`）でも同じ。確かめ方: 両 backend の paired test。
  - **VDL-AT-03（検査の位置と課金は不変）:** 構築の途中のエラー（key の型、`max_collection_elements` の超過、値の深度の `overflow`、heap の超過）が今と同じ位置・同じ順で起き、`[e, print("side")]` と `{"a": e, "a": 1}`（`e` は深度 256）は両 backend で今と同じく `overflow` になる。重複した key を含む Dict リテラルの fuel・step・`live_heap` / `peak_heap` が変更前と同じで、tree と VM で fuel が一致する（VDS-AT-01 のリテラルの場合を含む）。確かめ方: 両 backend の paired test と既存の VND-AT-01・VDS-AT-01 のテスト。
  - **VDL-AT-04（ほかの観測は不変）:** 既存のテスト一式が期待値の変更なしで通る。ただし `src/compiler.rs` の bytecode の期待文字列は、Dict リテラルの終わりの命令・operand の変化に限って更新してよい（変えた行を PR 本文に示す）。確かめ方: 既存のテスト一式。

**目覚めの再設計（2026-12-04、main `a1d14ec`。loop-guard §4.5、手順書 §6.2 の 6）**

止まった原因（取り消しの PR #465、朝の点検 11/21 の事後点検。実装 PR #448 のマージ commit `1f031d053`）: #448 は、リテラルの途中の挿入（`DictInsert(false)`、`src/value.rs` の `dict_literal_insert`）で backing の深度の要約（`child_max`・`child_max_count`）を**まったく更新せず**、最後の挿入（`DictInsert(true)`）でだけ全 entry から要約した。compiler の出力では最後の組が必ず `true` なので script からは届かないが、`unstable-bytecode` のホストが組んで `VerifiedChunk::from_trusted` で渡した chunk では、`false` の挿入だけを繰り返すと各段の要約が実際より浅いまま `check_element_depth` を通り続け、`MAX_VALUE_DEPTH`（256）を超えた入れ子が作れる。Value の Drop・比較・表示は再帰なので、ホストが stack を使い尽くして落ちうる（[設計書](design.md)の AUD-023 の保証「不正な Chunk を `from_trusted` で渡してもホストプロセスが落ちない」、原則 1）。審査の疑いの issue・`loop:stuck` の PR・開いている `needs-design` issue は無い（探し方: `fix-vm-dict-literal-depth-settle` を含む issue・PR の検索）。

共通する原因の名指し: 「深度の要約が、ある命令のあとで**実際より浅い**（過小な）状態に置かれ、それを正しく戻すのが**後に来るはずの別の命令**だけである」こと。正しさが命令の並びに依り、並びを強制するもの（verifier のスタックと制御の流れの検査）が無いので、ホストの chunk で並びを崩せば過小な要約が外へ出る。#465 のレビューが挙げた直し方（verifier で `DictInsert(false)` のあとに `DictInsert(true)` が必ず来ることを検査する）は、この並びの依存を残したまま、並びの検査を足して塞ぐ形である。

いまの main での前提の見直し:

- **止まった原因は main には無いが、直す形を変えないと戻る。** 取り消しで main の `OpCode::DictInsert` は `Value::index_set_tracked_uncharged_settle`（`src/value.rs`）で挿入のたびに要約を正確に保つ形に戻り、原則 1 の穴は無い。一方、上の実装範囲の「key と値の組を入れるあいだは backing の深度の要約を更新せず」をそのまま実装すれば、#448 と同じ過小な途中状態が生まれる。この項を置き換える（下の実装範囲）。
- **深度の要約は「上界」であれば安全側である。** 深度の検査（`Value::check_element_depth`、値を作る前の `overflow`）は、入れる値の保存済みの深度（`1 + child_max`）を上限と比べる。保存済みの深度が実際の深度**以上**なら、上限を超える入れ子は作れない（検査が早めに `overflow` を返すだけで、構造化されたエラーで止まる。原則 1・6）。過小になったときだけ上限を超えられる。`child_max` を書く箇所は、`src/value.rs` の `Tracked::summarized`・`note_child_added`・`note_child_removed`・`settle_child_depth` と、生成関数（`new`・`new_with`・`constant`・`new_via_handle`）の 0 の初期化だけである（探し方: `src/` 全体での `child_max` の grep。`src/value.rs` の外に書く箇所は無い）。このうち過小になりうるのは「最も深い子を取り除いたのに読み直さない」場合と「中身のある backing を要約せずに 0 のまま使う」場合で、前者を起こさずに読み直しを省くには、**取り除いた子を要約から引かない**（`child_max` を下げない）ことにすればよい。
- **読み直しを消すのに、要約を更新しない必要は無い。** 読み直し（`settle_child_depth`）が起きるのは「最も深い子がただ 1 つで、それを浅い値で上書きする」ときで、`child_max` を下げるために全 entry を読む。リテラルの途中で `child_max` を下げなければ読み直しは起きず、入れる値の深度で `child_max` を上げることは O(1) でできる。リテラルを作り終えたときに 1 回だけ全 entry から要約し直せば、tree（`Value::new_dict` で 1 回だけ要約）と同じ深度になる。途中の要約は常に上界なので、最後の要約し直しが無い chunk（ホストが並びを崩したもの）でも過小にはならない。
- **`retrack_dict` の全 key の読み直しは直った。** fix-dict-retrack-key-bytes（実装 PR #588、done）で、`DictInsert` の heap の delta は新しい key の分だけになった（DRK-AT-02・03）。上の範囲外の「このスライスの後も…時間は entry 数 × 挿入の回数のまま」「時間は `fix-dict-retrack-key-bytes` の受入基準に置く」は成り立たなくなり、深度の読み直しを無くせば VM の Dict リテラルの構築の時間は entry 数に比例する。判断役が選択（PR #582）の Q1=A で、最も深い値を浅い値で上書きする形のリテラルの時間の受入基準は、この再設計に必ず入れることになっている（下の VDL-AT-05）。
- **tree と VM の両方に当てる変更か。** 変えるのは VM のリテラルの lowering だけで、tree の構築は変えない（tree はすでに目標の形）。言語の挙動・課金・監査は変えないので、手順書 §14.1 の「tree だけ・VM だけのスライスは作らない」には当たらないが、§6.7 の差分テストへの追加は受入基準に入れる（下の VDL-AT-02）。

置き換える項目:

- **実装範囲**（上の項の 1 つ目と 2 つ目を置き換える。3 つ目以降はそのまま）:
  - VM の Dict リテラルの途中の挿入は、backing の深度の要約を**上界のまま**更新する。入れる値の深度 `d` で `note_child_added(d)` と同じく `child_max` を上げ（`child_max_count` も同じ規則で数える）、上書きで取り除いた古い値は要約から**引かず**、読み直し（`settle_child_depth`）もしない。この間の `child_max` は「いま入っている子の深度の最大」以上で、`child_max_count` は正確でなくてよい（多めに数える）。
  - リテラルを作り終えたときに 1 回だけ、全 entry から要約し直す（`Tracked::summarized` と同じ要約。tree の `Value::new_dict` と同じ量の仕事）。要約し直しは、リテラルの値がスタックから使われる前（外側のリテラルの `ListPush` / `DictInsert` の深度の検査、代入、引数など）に済ませる。作り終えたことを VM が知る形（空でない Dict リテラルの最後に 1 回だけ出す命令、または最後の `DictInsert` の operand）は実装 PR で決めてよい。要約し直す backing が一意所有でない（ホストの chunk で複製されたなど）ときは、`Tracked::summarized` と同じく要約し直さず上界のまま残してよい（過小にはならない）。
  - どの命令の並びでも（途中の挿入だけを繰り返す、最後の要約し直しを省く・繰り返す、構築中の Dict をスタックの外へ出す、ほかの Dict に当てる）、深度の要約は実際の深度より浅くならない。これを verifier の検査に頼らず、命令ごとに成り立たせる。verifier（`src/verifier.rs`）は新しい命令・operand を受け付けるだけで、並びの検査は足さない。
  - 上界のまま残った要約（最後の要約し直しが無かった Dict）をスクリプトが index 代入・`pop` で変えるときは、今の `index_set_tracked` の規則のまま（`child_max_count` が多めなので読み直しが起きにくく、`child_max` は上界のまま残る）。過小にはならないので、深度の上限は保たれる。compiler の出力ではこの状態は起きない。
  - List / Dict の backing（`Tracked`）に field を足さない（上の項のとおり）。
  - **決定記録（判断役が選択（PR #668）、Q1=A）:** 途中の挿入で要約を上界のまま更新し、作り終えたときに 1 回だけ要約し直す形にする。理由: 深度の検査（`Value::check_element_depth`）は入れる値の保存済みの深度（`1 + child_max`）を上限と比べるので、要約が上界であれば、どの命令の並びでも `MAX_VALUE_DEPTH` を超える入れ子は作れず、早めの `overflow`（構造化エラー）で止まるだけである（[マニフェスト](manifesto.md)原則 1・6、[設計書](design.md)の AUD-023）。PR #465 が取り消した原因（途中の要約が過小で、正すのが後に来る命令だけ）を、並びの検査で塞ぐのでなく原因ごと消す形で、loop-guard §4.3 の前提の見直しに合う。作り終えたときの要約し直しで compiler の出力の深度は tree と同じになり、値ごとの検査の位置（PR #301 の Q1=A）と課金は変えない（原則 5、[次期意味論・実装決定](semantic-decisions.md) §21.3「リテラル」）。issue #374 の「最後に 1 回だけ要約し、途中で読み直さない。課金は足さない」も満たす。触る仕組みは VM の Dict リテラルの lowering 1 つで verifier に解析を足さず（原則 8）、上界であることは VDL-AT-04 と unit test で直接確かめられる（原則 9）。採らなかった案: B（#448 の形に verifier の並びの検査を足す）は過小な途中状態と並びへの依存が残り、守りが verifier のスタックと制御の流れの解析の網羅に依る（同じ原因の穴埋めを続ける形）。C（`BuildDict(n)` でまとめて入れる）は構築の途中のエラーの位置と副作用の順が tree と変わる（原則 5 に反しうる、VND-AT-01）。D（直さない）はリテラルをループで評価したときの時間が fuel に比例しないまま残り（原則 1・3 に反しうる）、issue #374 の kamonabe の判断に反する。
- **範囲外**（上の項の 1 つ目を置き換える。2 つ目以降はそのまま）:
  - `retrack_dict` の全 key の読み直し（fix-dict-retrack-key-bytes で直した。done）。
  - ホストが `Tracked::constant`・`Tracked::new`（`pub mod value` で公開）で中身のある List / Dict を作り、要約が 0 のままの backing を VM へ渡す経路。builtin とホスト関数の戻り値、`LoadConst` の定数は `BudgetLedger::track_result`（`src/budget.rs`）を通る。そこで untracked（`Tracked::constant`、`AllocationId(0)`）の List / Dict は `Value::new_list` / `new_dict` で包み直されて要約し直されるが、tracked（`Tracked::new`、id が 1 以上）の backing は中身を見ずにそのまま返される。そのため、ホストが自前の台帳で `Tracked::new` を使って作った中身のある List / Dict をホスト関数の戻り値として返せば、要約が 0 のまま VM へ入りうる（TM-007 の残余「host functionの戻り値の値の深度は検査しない」と同じ種類）。`track_result` を通らない経路（たとえば `LoadConstRaw` に List / Dict の定数を置いた `from_trusted` の chunk）で要約が 0 のままの backing が外へ出るかは調べていない。これらは、このスライスの変更とは別の経路で main に前からあるもの（[脅威モデル](threat-model.md) §10 の TM-007 の残余と同じ種類）で、このスライスでは作りも広げもしない。探し方は `child_max` の grep と `Tracked::constant(` の呼び出し元の grep（`src/builtin_core.rs`・`src/compiler.rs`・`src/host_function.rs`・`src/value.rs`・`src/budget.rs` と `tests/` の一部）、`track_result` の List / Dict の分岐の読みだけで、`track_result` を通らない経路と tracked の backing をそのまま受け入れる経路の全数は調べていない。見つかれば整合点検のずれとして扱う。
  - 上界のまま残った要約を後から正確にする仕組み（compiler の出力では起きないため）。
- **受入基準**（上の VDL-AT-01..04 を置き換える。VDL-AT-01..05 の 5 項目）:
  - **VDL-AT-01（構築の途中で読み直さない）**: 上の VDL-AT-01 のとおり（読み直しの回数がリテラル 1 つにつき作り終えたときの 1 回だけで tree と同じ。ループで L 回評価したとき L に比例し、entry 数 × 上書きの回数に比例しない。`cfg(test)` の counter で両 backend を比べる）。
  - **VDL-AT-02（深度は正確、tree と一致）**: 上の VDL-AT-02 のとおり（`{"a": e, "b": 1, "a": 1}` の深度は 1、その値を入れ子にして 256 段まで作れ 257 段で `overflow`、tree と VM で同じ kind・message・line。入れ子のリテラル `{"x": {"a": e, "a": 1}}`・`[{"a": e, "a": 1}]` でも同じ）。あわせて、この形のリテラル（最も深い値を浅い値で上書きするもの、入れ子のもの）を `tests/vm_parity.rs` のケースとして足し、tree と VM で一致し `KNOWN_DIFFS` が増えない（手順書 §14.1・§6.7）。
  - **VDL-AT-03（検査の位置・課金・ほかの観測は不変）**: 上の VDL-AT-03 と VDL-AT-04 を合わせたもの。構築の途中のエラー（key の型、`max_collection_elements` の超過、値の深度の `overflow`、heap の超過）が今と同じ位置・同じ順で起き、`[e, print("side")]` と `{"a": e, "a": 1}`（`e` は深度 256）は両 backend で今と同じく `overflow`。重複した key を含む Dict リテラルの fuel・step・`live_heap` / `peak_heap` が変更前と同じで、tree と VM で fuel が一致する。既存のテスト一式が期待値の変更なしで通る（`src/compiler.rs` の bytecode の期待文字列は、Dict リテラルの終わりの命令・operand の変化に限って更新してよく、変えた行を PR 本文に示す）。
  - **VDL-AT-04（ホストの chunk で深度の上限を超えられない）**: 取り消しの PR #465 の再現の形（`LoadConst(Dict{}) / LoadConst("a") / GetLocal(d) / <途中の挿入> / SetLocal(d)` をループさせ、最後の要約し直しを出さない chunk）を `VerifiedChunk::from_trusted` で VM に渡すと、入れ子が 256 段を超える前に `overflow` の構造化エラーで止まり、ホストは落ちない。最後の要約し直しを重ねて出す・構築中の Dict を `Dup` してから要約し直す・途中の挿入で最も深い値を浅い値に上書きしてから入れ子にする、の各並びでも、作られた値の保存済みの深度が実際の深度以上で、256 段を超える入れ子が作れない。確かめ方: `tests/defensive_vm.rs`（公開 API と `unstable-bytecode` だけを使う AUD-023 のテスト）に足すテストと、要約が上界であること（保存済みの深度 ≥ 値を再帰でたどった深度）を確かめる `src/value.rs` の unit test。
  - **VDL-AT-05（issue #374 の、最も深い値を浅い値で上書きするリテラルをループで評価したときの時間）**: 深度 255 の値 `e` と、1,000 個の key と `"a": e` / `"a": 1` の組を 1,000 回含む Dict リテラルを `while true` で評価し続ける script が、両 backend で確かめ用の budget（fix-dict-retrack-key-bytes 小節の「壁時計の確かめの budget」と同じ。fuel の総量だけを 2,000,000 に下げ、`Evaluator::with_budget` / `Vm::with_budget` で in-process に与える）の `BudgetExceeded(Fuel)` で止まり、壁時計の上限（10 秒）以内に終わる。判断役が選択（PR #582）の Q1=A でこの再設計に置くと決めた受入基準である。確かめ方: in-process の壁時計のテスト（tree と VM）。
- **done PR で行う逸脱一覧の更新**（上の項をそのまま、足す）: [次期意味論・実装決定](semantic-decisions.md)の逸脱一覧の「VM の Dict リテラルの構築が途中で深度を読み直す」行を削除する。あわせて、この文書の冒頭の逸脱一覧の「VM の Dict リテラルの構築（`OpCode::DictInsert` → `Value::index_set_impl`）で…`settle_child_depth` が全 entry の深度を読み直す」行を削除する（issue #374 の目標は、fix-dict-retrack-key-bytes とこのスライスの 2 本がそろって満たされる）。
- **課金の変化**: なし（上の項のとおり）。
- **想定の変更規模**（上の項を置き換える）: `src/` は 50〜110 行程度（`src/value.rs` の上界のまま入れる挿入と最後の要約し直し 20〜40 行、`index_set_tracked_uncharged_settle` と `charge_settle` 引数の削除 −10〜−20 行、`src/vm.rs` の `DictInsert` と終わりの処理 10〜30 行、`src/compiler.rs` の lowering 2〜6 行、`src/opcode.rs` 0〜5 行、`src/verifier.rs` 0〜5 行）。テストは `tests/`（`defensive_vm.rs`・`vm_parity.rs`・paired test・壁時計のテスト）と unit test で 180〜300 行。docs は逸脱一覧の 2 行の削除。触る仕組みは「VM の Dict リテラルの lowering（compiler の出す命令・VM の dispatch・それが呼ぶ value の primitive）」1 つ。受入基準は 5 項目。手順書 §14.1 に収まる。
- **触る trust boundary と脅威**（ドキュメント運用ガイド「ready の条件」の 5）: [脅威モデル](threat-model.md) §6 の B1（不正入力。ここではホストが組んで `from_trusted` で渡す bytecode も含む AUD-023 の面）と B6（stack の枯渇は process の終了になりうる）。TM-007（深い値で stack を枯渇させる）に対しては、深度の要約をどの命令の並びでも上界に保ち、256 段を超える入れ子を作らせないことを VDL-AT-04 と既存の TM-AT-07（`tests/value_nesting_depth_limit.rs` の VND-AT-01・02）で確かめる。TM-005（CPU の占有）に対しては、読み直しを無くして時間を fuel に比例させることを VDL-AT-01・05 で確かめる。TM-017（backend 差）は VDL-AT-02・03 の paired test と `tests/vm_parity.rs` のケースで確かめる。B2（capability）・B3（host function）・B5（audit）は触らない。

### fix-fs-write-content-budgeted-render 実装スライス（`write_file` / `append_file` の内容の予算付き描画）

[issue #356](https://github.com/kamonabe1927/Tsumugi/issues/356) から作ったスライス（不具合の修正、`slices.toml` の `fix-fs-write-content-budgeted-render`）。issue の仕分けで「受け入れ」とした。直し方は §6.1（capability 判定前の count と request bytes の課金）・§7（外部効果・allocation の前の reserve）と、この設計 PR で §6.1 に書き足した「request payload の描画は予算付き」の段落で決まる。

- **現状の不具合:** `write_file` / `append_file` の第 2 引数が `Str` でないとき、`src/builtin_core.rs` の `host_call_request_bytes` は request bytes を求めるために `other.to_string()`（`Value` の `Display`）で値全体を描画する。`Display` は fuel も `max_single_string_bytes` も見ずに再帰し、共有された入れ子（DAG）を枝刈りしない。この描画は tree（`src/builtin.rs` の `apply_pure_core_builtin`）でも VM（`src/vm.rs` の `exec_builtin`）でも capability 判定（`dispatch_fs`）より前に走るので、`a = [a, a]` を 64 回繰り返した値を渡すと、fs の grant が無い既定の safe profile でも 60 秒の timeout まで止まらない（両 backend。issue #356 の再現）。24 回なら約 16 秒かけて描画し切ってから `HostRequestBytes` の超過になる。本体の書き込み（`fs_content_arg`）と監査の request body（`host_call_body_values`）も同じ `Display` を使う。`print(a)` は REV-001 で予算付きの `render_display` に移っており、同じ値で fuel の超過で即座に止まる。
- **実装範囲:**
  - tree（`apply_pure_core_builtin`）と VM（`exec_builtin`）の request 課金の位置で、`write_file` / `append_file` の第 2 引数を `BudgetLedger::render_display` で 1 回だけ描画する（`Str` はこれまでどおり描画せずにそのまま使う）。描画が `ControlStop` を返したら、`print` と同じく `control_stop_to_error` で terminal にし、request の課金・capability 判定・adapter 呼び出しを行わない。tree の式 frame 経路（tree-expr-continuation-e3）も `apply_pure_core_builtin` を通るので同じになる。
  - 順序は、host call 開始前の flush（tree の `flush_charges_into_audit_events`、[決定性・実行時監査仕様](determinism-and-audit.md) §7.3）→ 描画 → request の課金（`charge_host_call_request`）→ dispatch（`dispatch_fs`）とする。flush の位置は今と同じで、第 2 引数が `Str` かどうかで変わらない。描画の fuel は request bytes と同じく host call 自身の課金として扱い、監査付き実行では次の flush 点、つまり `HostCallStarted` の後の `BudgetCharged` に出る。VM は監査の flush を持たないので、描画 → request の課金 → dispatch の順だけを守る。
    - **決定記録（判断役が選択（PR #381）、Q2=A）:** 理由: マニフェストに反しうる選択肢は無く、A でも B でも描画は予算付きで capability 判定の前に止まり（原則 1・3）、event 列は決定的で（原則 5）、描画の fuel は `BudgetCharged` に出て Terminal の usage と突合できる（原則 7）。そこで既存の決定との一貫性・変更の小ささ（原則 8）・検証のしやすさ（原則 9）で比べた。[決定性・実行時監査仕様](determinism-and-audit.md) の fix-audit-flush-before-host-call 小節（D-50 の Q1=A）は、flush の位置を fs host call の処理の先頭（request 側の課金より前）とし、その後に積まれるものを host call 自身の課金として次の flush 点で出すと決めている。A はこの位置を保ったまま、今 `host_call_request_bytes` が描画している場所を予算付きの描画に置き換えるだけで済む。描画は request payload を作る作業で、request bytes はその長さなので、request bytes と同じ群に入れるのは §6.1（描画結果を request bytes・payload・監査の body で共有する）とも合う。flush の位置が第 2 引数の型で変わらないので、「host call より前の消費」の範囲を 1 つの規則で説明できる。採らなかった案: B（flush の前に描画し、描画の fuel を `HostCallStarted` より前の `BudgetCharged` に出す）は、fix-audit-flush-before-host-call 小節が決めた flush の位置づけを request payload を作る作業についてだけ変える。host call 前の消費に含まれるものが第 2 引数の型で変わり、説明する規則が 1 つ増える。マニフェストには反しないが、既存の決定との一貫性と変更の小ささ（原則 8）で A に劣る。
  - 描画した文字列を、request bytes の算出・`dispatch_fs` の書き込み内容・tree の監査の request body（`host_call_body_values`）で共有する。`host_call_request_bytes`・`fs_content_arg`・`host_call_body_values` から `Value` の `Display` による描画を無くす（描画済みの内容を受け取る形にするなど。関数の形は実装に任せる）。
  - 引数が 2 つ未満のときは、これまでどおり描画せず request bytes を 0 とし、arity のエラーは `dispatch_fs` が返す。
  - done にする実装 PR で、本書の逸脱一覧から `write_file` / `append_file` の描画の行を削除する。
- **範囲外:**
  - 第 2 引数が `Str` のときの挙動と課金（変えない）。
  - 描画した payload の文字列への heap・string allocation の課金。`print` の描画と同じく、script から見える値を作らないので課金しない（`to_str` は結果の `Str` を `track_result` で課金するが、ここでは値を返さない）。
  - capability 判定・path の形式の検査と、request の課金・描画との順序（§6.1 のとおり request の課金を先にする現行の順序を変えない）。このため、fs の grant が無い場合も描画が予算を超えれば `sandbox` エラーでなく予算超過の terminal になる（issue #356 の「期待する挙動」のうち「grant が無いので `sandbox` エラーで即座に止まる」は、§6.1 の「capability 拒否でも count と request bytes は課金」と合わないので採らない。描画が予算内で終われば従来どおり `sandbox` エラーになる）。
  - 描画の途中での deadline の確認。`render_display` は複合ノードごとに fuel と cancel を確認し、描画は fuel と `max_single_string_bytes` で有限に上限されるので、deadline は従来どおり次の確認点で効く。
  - VM の監査（VM は host-call triple を組まない。[決定性・実行時監査仕様](determinism-and-audit.md) の逸脱一覧）。
- **課金の変化:** 第 2 引数が List / Dict（またはそれを含む値）の `write_file` / `append_file` は、`print` と同じく描画した複合ノードごとに fuel 1 を使うようになる。`Str`・スカラーの第 2 引数の fuel は変わらない。request bytes の値は描画結果の長さで、変更前の `Display` の長さと同じ（`render_display` は `Display` と同じ文字列を作る。`src/budget.rs` の unit test `render_display_matches_existing_display`）。これは §4.1 の課金表に charge point を足す変更ではなく、`print` / `to_str` がすでに使う描画の課金を host request の描画にも適用する修正なので、`fuel_accounting_revision`（§3.1）の版は変えない（fix-contains-budgeted-equality と同じ扱い）。`language_revision` も変えない。
- **着手順（`order`）:** [開発ループ手順書](loop-runbook.md) §8 の「不具合の報告」の既定は「今ある `ready` より前」だが、この設計の時点で `ready` の最小は 32（fix-heap-charge-audit-notify）で、0〜31 は done を含めてすべて使われていた。そのため設計 PR では仮にすべてのスライスより後（97）に置き、マージ後に PM が `order` の付け直しだけの状態整理 PR を遅らせずに出して、今ある `ready` より前へ移す。§8 は付け直しの PR を「先に出す」と定めており、この扱いは順序が逆（設計 PR のマージ後）になる。この外れをここに記録として残す。付け直しの PR が出るまで、このスライスは §8 の既定を満たしていない。
  - **決定記録（判断役が選択（PR #381）、Q1=A）:** 理由: A でも B でも、fix は今ある `ready` より前に置かれる。`order` は着手順だけを決め、言語挙動・権限・予算には触れないので、どちらも[マニフェスト](manifesto.md)に反しない。そのうえで A は、§8 が定める「付け直しだけの状態整理 PR」への分け方を保つ。設計 PR の差分は fix の設計だけになり、既存スライスの着手順の変更は単独で検証できる（原則 8・9）。同じ状況の先例（PR #368 の Q1=A と、それを反映した PR #370）とも一致する。採らなかった案: B（この PR の中で既存スライスの `order` を付け直す）は、設計 PR に付け直しが混ざって §8 に沿わず、差分とレビュー・審査の範囲が広がる（原則 8・9）。C（97 のまま付け直さない）は、fs の grant が無くても止まらない経路の fix を理由なく §8 の既定から外し、最後尾に固定する。原則 1・3 に反しうるので選ばない。
- **想定の変更規模:** `src/` は 50〜120 行程度（描画の共有の関数 15〜30 行、`host_call_request_bytes`・`fs_content_arg`・`host_call_body_values` と `dispatch_fs` の引数の変更 20〜50 行、`src/builtin.rs` と `src/vm.rs` の呼び出し側 各 10〜20 行）。テストは `tests/` に 150〜250 行。触る仕組みは「filesystem host call の request payload の作り方」1 つ。受入基準は 4 項目。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **受入基準:**
  - **FWR-AT-01（grant 無しで有限時間に止まる）:** issue #356 の再現（`a = [a, a]` を 64 回繰り返した値の `write_file("x.txt", a)`、`append_file` も同じ）を既定の safe profile（fs の grant 無し）の CLI で実行すると、壁時計の上限（例: 10 秒）以内に予算超過（`print(a)` と同じ fuel の超過の診断）の terminal で終わり、`x.txt` が作られない。tree-walk 版と VM 版で同じ。確かめ方: CLI を subprocess で起動し、exit code・stderr・経過時間・ファイルの有無を確かめるテスト（両 backend）。
  - **FWR-AT-02（grant 有りでも外部効果の前に止まる）:** fs の write を grant した実行で、描画が fuel または `max_single_string_bytes` を超える第 2 引数の `write_file` / `append_file` が、adapter を呼ばずに `BudgetExceeded` の terminal で止まり、`try` / `catch` で捕捉されない。committed の `host_request_bytes` と `host_calls` は増えない。これを、描画が fuel を超える場合（`BudgetExceeded(Fuel)`）と描画が `max_single_string_bytes` を超える場合（`BudgetExceeded(SingleStringBytes)`）のそれぞれで確かめる。確かめ方: 呼び出しを記録する fake の filesystem adapter（または一時 directory の root）を使い、2 つの資源の超過それぞれについて、超過の resource・adapter 呼び出し 0・ファイル無し・usage を確かめるテスト（両 backend）。
  - **FWR-AT-03（書き込み内容と request bytes は変わらない）:** 予算内の List / Dict / 入れ子 / スカラー（Int・Float・Bool・Null）を第 2 引数にした `write_file` / `append_file` の書き込まれた内容と committed の `host_request_bytes` が変更前と同じ（`Display` の描画と同じ文字列・同じ長さ）で、`Str` の第 2 引数の fuel・`host_request_bytes` も変更前と同じである。tree-walk 版と VM 版で同じ。確かめ方: 一時 directory に書いた内容と usage を比べる統合テスト（両 backend）。
  - **FWR-AT-04（描画の fuel は `print` と同じ・監査の body も同じ）:** 同じ値を `print` したときと `write_file` したときの描画による fuel の増分が一致する。body の Reveal を許す redaction policy の監査付き実行（tree）で、`HostCallStarted` の request body が書き込まれた内容と同じ文字列になる。監査付き実行（tree）で、描画の fuel を含む `BudgetCharged` は、その host call の `HostCallStarted` の後に出る（host call より前の消費の `BudgetCharged` は従来どおり `HostCallStarted` の前で、描画の fuel を含まない）。確かめ方: usage の fuel を比べるテスト（両 backend）と、`tests/audit_redaction.rs` か `tests/audit_hostcall.rs` の形の監査のテスト（request body と、`BudgetCharged` と `HostCallStarted` の相対順と、それぞれの fuel の `committed_delta`）。

### fix-for-iter-snapshot-charge 実装スライス（`for` の反復列を共有・課金する）

[issue #358](https://github.com/kamonabe1927/Tsumugi/issues/358) から作ったスライス（不具合の修正、`slices.toml` の `fix-for-iter-snapshot-charge`）。issue の仕分けで「受け入れ」とした。直し方は §5.2（`Rc` 共有は追加課金しない・新 object は allocation 前に課金する）・§5.3（新規 String body を累積に数える）と [次期意味論・実装決定](semantic-decisions.md) §11.2 の「for は開始時の Rc snapshot を保持する」で決まる。この設計 PR で §5.2 に `for` の反復列の項を書き足した（新しい規則ではなく、§5.1〜§5.3 と §11.2 を `for` に当てはめたもの）。

- **現状の不具合:** 冒頭の逸脱一覧の `for` の反復列の行のとおり。tree の `materialize_for_items`（`src/eval.rs`）は List を `(**list).clone()` で全要素複製し（要素は `Rc` の複製だが、要素数ぶんの `Vec<Value>` を未課金で確保する）、Dict の key・Str の文字は `Value::str_constant` の未課金の `Str` で作る。結果の `Vec<Value>` は `FrameKind::For` の `items` に入り、frame は `heap_charge: 0` である。同期の `exec_stmt` 経路と、式 frame から反復元を受け取る `CallDest::ForIter` 経路の両方が同じ関数を通る。issue #358 の再現（`xs = range(0, 1000000)` を深さ 120 の再帰の各段で `for`）は、tree では深さの数だけ未課金の複製が積み上がって Rust の allocation 失敗で abort（exit 134）し、`--vm` は `done` を出して完了する。VM の `ToIterList`（`src/vm.rs`）は List をそのまま積む（共有）が、Dict・Str は `str_constant` の要素で `Value::new_list` を作るので、List body（24 + 32 × 要素数）だけが課金され、要素の String body と §5.3 の累積は数えない。VM は要素を作ってから `check_collection` を呼ぶ。
- **実装範囲:**
  - **List:** tree の反復列は反復元の List の backing を `Rc` で共有して持ち（`Value::List` の clone）、要素を複製しない。For frame は共有した List と次の index を持ち、反復ごとに要素を 1 つ取り出す（要素の `Value` の clone）。`heap_charge` は 0 のまま（共有は追加課金しない、§5.2）。反復中に元の binding を変更・再代入しても、変更側が COW で detach するので反復列は開始時の要素のまま（§11.2。今の観測挙動を変えない）。VM の List の扱いは今のまま。
  - **Dict・Str:** 反復列を作る処理を tree と VM で 1 つの関数にまとめ（例: `src/value.rs` か `src/budget.rs` に `BudgetLedger` を受け取る関数を置く。形は実装に任せる）、両 backend がそれを通る。手順は次の順とする。
    1. `check_collection(要素数)`（今と同じ上限・同じエラー。VM も要素を作る前に検査する）。
    2. 反復の順（Dict は key のコードポイント順、Str は文字の順）に要素ごとに、§5.3 の累積（`charge_string`：`string_allocations` +1・`string_bytes` + byte 長・`max_single_string_bytes`）を課金してから文字列を複製し、§5.1 の String body（24 + byte 長）を live heap に課金した tracked な `Str` にする。
    3. 最後に List body（24 + 32 × 要素数）を課金した tracked な List にする。
    量と順序は builtin の List 結果に `track_result`（`src/budget.rs`）がかけるもの（子の `Str` を累積 → String body の順に課金し、最後に List body）と同じである。どこかで上限を超えたら、その時点の `ControlStop` を `control_stop_to_error` で terminal にし（catch できない予算超過）、作りかけの要素は drop で release する。1 要素を複製する前に累積の課金（`max_single_string_bytes` の検査を含む）を済ませるので、未課金の確保は高々 1 要素ぶんで、その大きさは単一文字列の上限で抑えられる。
  - tree の For frame は、Dict・Str でもこの tracked な List を共有した List と同じ形で持つ（List / Dict / Str で frame の形を分けない）。反復列はループの終わり（最後の要素を処理した後・`break`・`return`・error による frame の巻き戻し）で frame とともに drop され release される。反復元の値（今の `_collection`）を frame が保持し続けるかは今のままでよい（live heap の寿命を変えない）。
  - done にする実装 PR で、本書の逸脱一覧の `for` の反復列の行と、[言語仕様](language-spec.md) の逸脱一覧の同じ行を削除する。
- **範囲外:**
  - Dict・Str の反復列を、開始時に全部作らず反復ごとに 1 要素ずつ作る形（遅延）への変更。今の両 backend の形（開始時にまとめて作る。VM の `ToIterList` の「Dict → keys のリスト、Str → 1 文字ずつのリスト」）を保ち、課金だけを §5.1〜§5.3 に合わせる。遅延にすると live heap・peak・`string_allocations` の数え方と超過の位置が変わり、VM の命令も変わるので、ここでは扱わない。
  - `for` の fuel（反復ごとの `count_step`）。変えない。
  - `map` / `filter` / `each` など、`for` 以外で collection を反復する builtin の課金。
  - [次期意味論・実装決定](semantic-decisions.md) §11.10（実装状況）の「for は `(**list).clone()` で開始時点の要素を snapshot する」は当時の記録なので書き換えない（規範は §11.2 で、本スライスはそれに合わせる）。
- **課金の変化:**
  - List の `for`: heap・peak_heap・fuel・string の累積は変わらない（今も複製は未課金で、共有にしても課金は増減しない）。物理的な確保だけが要素数ぶん減る。
  - Dict・Str の `for`: tree は反復列の List body と各要素の String body が live heap・peak_heap に載り、要素数と byte 長の合計が `string_allocations`・`string_bytes` に加わる。VM は各要素の String body と同じ累積が加わる（List body は今も課金している）。どちらもループの終わりで live heap は元に戻る（累積は減らない）。この結果、たとえば 100 万文字の文字列の `for` は既定の `max_string_allocations`（1,000,000）に当たりうる。§5.1 の論理サイズ表と §4.1 の課金表は変えず、既存の表の対象（新規の List body・String body と §5.3 の累積）への課金の漏れを埋める修正なので、`heap_accounting_revision`・`fuel_accounting_revision`・`language_revision` は変えない（fix-push-snapshot-writeback と同じ扱い）。
- **着手順（`order`）:** [開発ループ手順書](loop-runbook.md) §8 の「不具合の報告」の既定は「今ある `ready` より前」だが、この設計の時点で `ready` の最小は 35（fix-heap-charge-audit-notify）で、0〜34 は done を含めてすべて使われていた。そのため設計 PR では仮にすべてのスライスより後（97）に置き、マージ後に PM が `order` の付け直しだけの状態整理 PR を遅らせずに出して、今ある `ready` より前へ移す。97 は仮の値である。§8 は付け直しの PR を「先に出す」と定めており、この扱いは順序が逆（設計 PR のマージ後）になる。この外れをここに記録として残す。付け直しの PR が出るまで、このスライスは §8 の既定を満たしていない。
  - **決定記録（判断役が選択（PR #388）、Q1=A）:** 理由: issue #358 の不具合は heap 上限に当たらないままプロセスが abort する経路で（原則 1・3・6 に反する現状）、その fix を理由なく最後尾に固定する C は原則 1・3 に反しうるので外した。A でも B でも fix は今ある `ready`（35）より前に置かれ、`order` は着手順だけを決めて言語挙動・権限・予算に触れないので、どちらも[マニフェスト](manifesto.md)に反しない。そのうえで、0〜34 が done を含めてすべて使用済みで `tests/slices_contract.rs` が `order` の重複を弾くため、この PR の中では既存の `order` を変えずに既定の位置に置けない。A は §8 が定める「付け直しだけの状態整理 PR」への分け方を保ち、設計 PR の差分は fix の設計だけになり、既存スライスの着手順の変更は単独で検証できる（原則 8・9）。同じ状況の先例（PR #368・#381 の Q1=A）とも一致する。採らなかった案: B（この PR の中で既存の `ready`・`todo` の `order` を付け直す）は、設計 PR に多数の付け直しが混ざって §8 に沿わず、差分とレビュー・審査の範囲が広がる（原則 8・9）。C（97 のまま付け直さない）は上のとおり原則 1・3 に反しうるので選ばない。
- **想定の変更規模:** `src/` は 60〜140 行程度（Dict・Str の反復列を作る共通の関数 30〜60 行、tree の `materialize_for_items`・`FrameKind::For`・`enter_for`・反復の取り出しの書き換え 20〜50 行、VM の `ToIterList` を共通の関数へ寄せる 10〜30 行）。テストは `tests/` に 150〜300 行。触る仕組みは「`for` の反復列の作り方」1 つ（tree の 2 経路と VM が同じ規則を通る）。受入基準は 4 項目。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **受入基準:**
  - **FIS-AT-01（List の反復で複製しない）:** 関数の再帰の各段で同じ List を `for` する script（issue #358 の再現を、CI で走る大きさに縮めたもの。例: 要素 10 万・深さ 120）が、tree-walk 版でも VM 版と同じ stdout（`done`）・exit 0 で終わる。tree で、深さを固定して要素数を 10 倍にしたときの確保バイト数の増分が、反復元の List を 1 回作る量の定数倍に収まり、深さに比例しない。確かめ方: CLI を subprocess で起動して stdout・exit code を比べるテスト（両 backend）と、`tests/scaling.rs` のカウントアロケータで確保量を測るテスト（両 backend）。
  - **FIS-AT-02（反復の意味は変わらない）:** ループ中に元の binding へ `push`・`pop`・index 代入・再代入をしても反復列が開始時の要素のままであること（List・Dict）、Dict の key のコードポイント順、Str の文字の順、`break`・`continue`・`return`・`try` の中での脱出が、変更前と同じ出力になる。tree-walk 版と VM 版で同じ。既存の golden fixture（`for_iteration_snapshot`・`collection_cow_alias` など）・`tests/differential.rs`・`tests/scaling.rs` が、Dict・Str の `for` の heap・string の累積の期待値（上の「課金の変化」のとおり）を除いて変更なしで通る。確かめ方: 既存のテストと、足りない形を足した golden fixture（両 backend）。期待値を変えたテストは PR 本文に列挙する。
  - **FIS-AT-03（Dict・Str の反復列の課金）:** Dict（長さの違う key を含む）と Str（ASCII と複数 byte の文字を含む）の `for` で、ループの前後の `string_allocations`・`string_bytes` の増分が要素数・byte 長の合計と一致し、tree と VM で完全一致する（`tests/differential.rs` の軸 (A)）。live heap は各 engine の中で比べる。比べる 2 つの script は、どちらも同じ Dict・Str と、同じ要素数の List（整数の要素。反復列を作らず共有される）を同じ順で作り、`for` の対象の識別子だけを同じ長さの別名で変える（Dict・Str を `for` する script と、List を `for` する対照の script。source・AST・bytecode を同じ大きさにし、source の byte 長の差が `peak_heap_bytes` に入らないようにする）。この 2 つの `peak_heap_bytes` の差が、List body（24 + 32 × 要素数）と各要素の String body（24 + byte 長）の合計に等しい（反復ごとの continuation frame・ループ変数のセルの課金は両方の script で同じなので打ち消される）。最後まで回した場合と `break` で抜けた場合のどちらも、ループの後の `live_heap_bytes` は、上の List を `for` する対照の script（同じ値を作り、`for` の対象だけが違うもの）と同じになる（反復列が release される）。tree と VM の間は §5.3 の A-1 どおり、課金の有無と release の寿命の一致にとどめ、byte 単位の一致は求めない。確かめ方: in-process で両 engine を実行して usage（`peak_heap_bytes`・`live_heap_bytes`・string の累積）を読む統合テスト（`tests/scaling.rs` の `peak_heap_after` / `live_heap_after` の形。両 backend）と、`tests/differential.rs` の軸 (A) の exact 突合。
  - **FIS-AT-04（上限で止まる）:** 関数の再帰の各段で同じ Dict（長い key を含む）・同じ Str を `for` する script が、`max_live_heap_bytes` を小さくした実行で `BudgetExceeded(HeapBytes)`（`heap_limit`）の terminal で止まり、`try` / `catch` で捕捉されず、プロセスは abort しない。これは各 engine で確かめ、止まる深さ・行・trace とその時点までの string の累積は engine 間で比べない（live heap は engine 間で byte 単位が一致しないため。§5.3 の A-1、`tests/differential.rs` の軸 (B)）。`max_string_allocations` を小さくした実行での `BudgetExceeded(StringAllocations)` の terminal と、文字数が `max_collection_elements` を超える Str が要素を作る前に今と同じ collection の上限のエラーになること（Dict は script の中で `max_collection_elements` を超えて作れないので、この確かめは Str に限る。Dict の `check_collection` の位置は実装範囲の手順 1 のとおり Str と同じ）は、terminal の `TsumugiError` 全 field と string の累積が tree と VM で完全一致することまで確かめる（軸 (A)）。確かめ方: 上限を設定した in-process の実行で terminal と usage を確かめるテスト（両 backend。HeapBytes は engine ごとの確認、StringAllocations と collection の上限は `tests/differential.rs` の形の exact 突合）。

### fix-join-replace-path-join-limit 実装スライス（`join` / `replace` / `path_join` の結果の長さを確保前に検査）

[issue #399](https://github.com/kamonabe1927/Tsumugi/issues/399) から作ったスライス（不具合の修正、`slices.toml` の `fix-join-replace-path-join-limit`）。issue の仕分けで「受け入れ」とした。[issue #357](https://github.com/kamonabe1927/Tsumugi/issues/357)（`join` / `replace` の abort）の範囲に `path_join` を加え、閉じた設計 PR #386 の `fix-join-replace-string-limit`（main の `slices.toml` には入っていない）を 1 スライスで設計し直したもので、[issue #387](https://github.com/kamonabe1927/Tsumugi/issues/387)（needs-design）を解く。PR #386 の小節・受入基準・判断 Q1=A を引き継ぐ。直し方は §5.2（新 object は allocation の前に reserve）・§5.3（`max_single_string_bytes`）・§7（外部効果・allocation の前の reserve、§7.1 の overflow）と、この設計 PR で §5.3 に書き足した「builtin が新しい String body を作るときは確保の前に長さを確かめる」の項で決まる。逸脱一覧の「callback なし bulk builtin の chunk 境界での slice yield」（fuel-bulk-chunk-yield、yield の話）とは別の不具合として切る。

- **現状の不具合:** `join`（`src/builtin_core.rs` の `builtin_join_budgeted`）は要素ごとに `BudgetLedger::render_display` で描画し、要素 1 つの長さだけを per-item の上限で見る。描画した要素を `Vec<String>` にすべて持ってから `parts.join(sep)` で連結し、全体の長さは見ない。`replace`（同 `builtin_replace`、`builtin_core::dispatch` から呼ばれ budget を持たない）は `s.replace(old, new)` で結果を作り切る。空パターンでは `new` を文字の境界ごと（文字数 + 1 箇所）に挿すので、出力は約「文字数 × `new` の長さ」になる。`path_join`（同 `builtin_path_join`、`dispatch` から呼ばれる）は全引数の型を検査したあと、すべてを `PathBuf::push` で連結してから `Value::str_constant` にする。可変長引数なので、結果は「引数の個数 × 引数の長さ」まで伸びる。3 つとも長さの検査は、結果を返したあとの `track_result` → `charge_string`（tree は `src/builtin.rs` の `apply_pure_core_builtin`、VM は `src/vm.rs` の `exec_builtin`）が初めて行う。そのため上限を大きく超える入力では `BudgetExceeded(SingleStringBytes)` にならず、Rust の allocation 失敗でプロセスが abort する（exit 134）。main 397a23f の debug ビルドを `ulimit -v 4000000` で実行して、issue #357 の再現（4 MiB の文字列 2000 個の `join(xs, "")`、1 MiB の文字列の `replace(s, "", s)`）と issue #399 の再現（4 MiB の文字列 2000 個の `path_join(s, s, …)`、`memory allocation of 4294967296 bytes failed`）が tree-walk 版・VM 版とも abort することを確かめた。引数・要素が少なければ「文字列の長さが上限を超えました」で止まるが（`path_join(s, s, s)` は 12582914 バイト）、それは結果を確保したあとの検査である。
- **実装範囲:**
  - `join`: 要素と区切りを 1 つの出力 buffer へ順に書き出し、要素の描画（`render_display` と同じ描画と fuel 課金）と区切りの書き足しのたびに、buffer の累積 byte 長が `max_single_string_bytes` を超えていないかを確かめる。超えた時点で `ControlStop::BudgetExceeded(SingleStringBytes)`（`used = reserved = 0`、`requested` は超えた時点の累積 byte 長。下の「`join` の超過の `requested`」）を返し、それ以上の要素を描画しない。要素ごとの `Vec<String>` は作らない。これで `join` が確保する文字列は、上限に要素 1 つ（または区切り 1 つ）の長さを足した程度（多くとも上限の約 2 倍）に収まる。buffer へ書き出す関数の形（`BudgetLedger` のメソッドにするか、`render_into` を crate 内に公開するか）は実装に任せる。
  - `replace`: 結果を作る前に、`old` の一致の数 m を数え（`str::replace` と同じ、左から重ならずに取る一致の数。`s.matches(old).count()` と同じ数え方で、`old` が空なら文字数 + 1）、結果の長さ `len(s) + m × (len(new) − len(old))` を checked な演算で求める。長さが `max_single_string_bytes` を超えれば、結果を作らずに `BudgetExceeded(SingleStringBytes)`（`used = reserved = 0`、`requested` = 求めた結果の長さ）を返す。演算が overflow したら §7.1 のとおり `requested = u64::MAX` の同じ超過とする。超えなければ従来どおり `s.replace(old, new)` で作る。
  - `path_join`: 全引数の型の検査（[次期意味論・実装決定](semantic-decisions.md) §9。非 Str があれば結合を始めずに `builtin_type`）は今の順のまま先に行う。そのあと、引数を左から 1 つずつ `PathBuf::push` し、push のたびに path の長さが `max_single_string_bytes` を超えていないかを確かめる。超えた時点で、残りの引数を push せずに止める（後ろの引数が absolute component で path を置き換え、最終結果が上限以内に収まる場合でも止める。`requested` は超えた時点の path の長さ。下の「`path_join` の超過の判定」）。確保する path の長さは上限に引数 1 つと区切り 1 つを足した程度（多くとも上限の約 2 倍）に収まり、超過は `BudgetExceeded(SingleStringBytes)`（`used = reserved = 0`）とし、長さを足し合わせる計算は checked で、overflow したら §7.1 のとおり `requested = u64::MAX` の同じ超過とする。予算内の結果は今と同じ `PathBuf::push` の規則（[言語仕様](language-spec.md) の `path_join` の行：separator・absolute component・prefix の扱いは実行 OS の Rust `PathBuf` と同じ）で作る。
  - `replace` と `path_join` を `join` と同じく budget（または `max_single_string_bytes`）を受け取る版（例: `builtin_replace_budgeted`・`builtin_path_join_budgeted`）にし、tree（`apply_pure_core_builtin`）と VM（`exec_builtin`）の dispatch 境界で `join` と同じ位置で intercept する。両 backend が同じ共有関数を呼ぶ（`builtin_core::dispatch` の `"replace"`・`"path_join"` の腕は消し、`sort` / `join` / `to_str` / `contains` と同じ注記を足す）。tree の式 frame 経路（tree-expr-continuation-e3）も `apply_pure_core_builtin` を通るので同じになる。
  - 超過は `control_stop_to_error(stop, 0, line)` で terminal にし（既存の `join` と同じ）、`try` / `catch` で捕捉されない。
  - done にする実装 PR で、本書の逸脱一覧から `join` / `replace` / `path_join` の行を、[言語仕様](language-spec.md) の逸脱一覧から `path_join` の行を削除する（本書のその下の、その他の builtin と `+` の行は残す）。
- **範囲外:**
  - 予算内の `join` / `replace` / `path_join` の結果・fuel・string の累積会計（`string_allocations` / `string_bytes`）・live heap の課金（変えない。結果は従来どおり `track_result` で課金する）。ただし `path_join` で途中の長さが上限を超え、後ろの absolute component で置き換わる呼び出しは、成功から超過に変わる（下の「`path_join` の超過の判定」）。
  - `replace` の一致を数える走査と書き出しへの fuel 課金、`join` の Str 要素の byte 長への fuel 課金、`path_join` の引数の byte 長への fuel 課金（§4.1 の UTF-8 payload の課金は fuel-bulk-charge、走査の途中の slice yield は fuel-bulk-chunk-yield の範囲）。数える走査は入力の長さに比例し、入力は `max_single_string_bytes` 以下なので有限である。
  - 文字列の連結 `+` と、`builtin_core::dispatch` のその他の新しい String body を作る builtin（`upper` / `lower` / `trim` / `split` / `slice`（Str）/ `reverse`（Str）/ `format_time` / `keys` / `type`）。これらも結果を作ってから `charge_string` で検査するが、結果の長さは引数の数に依らず入力の定数倍で抑えられる（上限ちょうどの入力で多くとも上限の約 6.5 倍、`format_time`）。§5.2 の「allocation 前に reserve」と §5.3 の項との差は、このスライスでは直さず、逸脱一覧に行として載せた。行には、コードで抑えを確かめ、main 397a23f の debug ビルドで上限ちょうどの入力を `ulimit -v 4000000` の下で実行して tree-walk 版・VM 版とも abort しないことを確かめたものだけを挙げた（issue #399 の「裏付けの無い『abort しない』という主張は書かない」）。
    - **決定記録（判断役が選択（PR #386）、Q2=A。issue #399 で `path_join` を外した）:** この設計 PR で §5.3 に足した項（builtin が新しい String body を作るときは確保の前に長さを確かめる）に対し、確保後に検査する他の builtin と `+` を逸脱一覧に 1 行で載せる（fix スライスは足さない）。理由: §5.3 の項は builtin 全般にかかる目標で、§5.2 の「string連結…で新objectを作る場合は…allocation前に全logical bytesをreserveする」とも揃う。[ドキュメント運用ガイド](documentation-guide.md)「逸脱一覧の持ち方」は目標は本文・現状は逸脱一覧だけが正本と定めるので、目標を書き足した PR で既知の逸脱を同じ表に載せるのが正本の持ち方に合い、マニフェストの「現在地の扱い」・原則 9・「再現可能な検証 ＞ 根拠のない安全性の主張」にも沿う。採らなかった案: B（§5.3 の項を入力の定数倍で抑えられない結果を作る builtin に絞る）は目標を弱め、§5.2 とのずれも残る。C（整合点検に送る）は状態の正本が現状と食い違うことを承知でマージすることになる。PR #386 ではこの行に `path_join` を「引数の合計と区切りで抑えられるので abort には至らない」として入れたが、`path_join` は可変長引数で引数の数だけ伸び、審査（manifesto-gate、PR #386 の 8195b19）の再現で abort した。issue #399（kamonabe）に従い、`path_join` はこのスライスの実装範囲に入れ、行には入れない。
  - `max_single_string_bytes` の既定値と、§7.2 の優先順位（`SingleStringBytes` だけを返す。cumulative の `StringAllocations` / `StringBytes` の検査は従来どおり `track_result` の `charge_string` で行う）。
  - `path_join` の型の検査の順・エラー文言（semantic-decisions §9）と、`PathBuf::push` の platform ごとの規則そのもの。
- **課金の変化:** 予算内の呼び出しでは fuel・string の累積会計・heap は変わらない（`join` の要素の描画は今と同じ `render_display` の規則で、複合ノードごとに fuel 1）。上限を超える呼び出しは、確保の前に同じ resource（`SingleStringBytes`）の terminal で止まる。`join` で超える場合は、超えた時点より後の要素を描画しないので、変更前より fuel が少なくなることがある。§4.1 に charge point を足す変更ではないので `fuel_accounting_revision`（§3.1）は変えない。`path_join` の途中の長さで止める変更は、今も上限を超える body を一度確保している縁の呼び出しだけを超過にするもので、§5.3 の目標と[言語仕様](language-spec.md)の `path_join` の行に合わせる不具合の修正として扱い、`language_revision` は変えない。
- **`join` の超過の `requested`:** 上限を超えたことが分かった時点の buffer の累積 byte 長とする（結果全体の長さではなく、その下限）。§3 の「`requested = candidate size/cardinality`」（per-item 超過の規則）は結果の大きさを先に求められる経路の読み方で、逐次に書き出して打ち切る経路では、打ち切った時点の長さを candidate size として扱う（`render_display` が per-item の上限で打ち切るときの `requested`、`src/budget.rs` の `render_into` の `out.len()` と同じ規則）。`replace` は結果の長さを先に求めるので、結果全体の長さを報告する。
  - **決定記録（判断役が選択（PR #386）、Q1=A）:** 理由: A・B ともマニフェストに反しうる点は無い（どちらも確保前に `SingleStringBytes` の terminal で止まり、fuel で有限）。優先順位の表の「制御可能な最悪時負荷」で A が上回る。A は要素を 1 回だけ描画して超えた時点で止まり、確保は上限の約 2 倍に収まり、予算内の fuel が変わらない（原則 1・3・6、§5.2・§5.3・§7）。値は両 backend が同じ共有関数を通るので決定的で（原則 5）、`render_display` の打ち切りと同じ規則になり `print` / `to_str` と一貫する。範囲外（予算内の fuel・会計と `fuel_accounting_revision` を変えない）とも矛盾せず変更が小さく（原則 8）、受入基準で両 backend の値を確かめられる（原則 9）。採らなかった案: B（書き出す前に長さを数える pass を通し、結果全体の長さを報告する）は、Str 以外の要素を 2 回辿るので予算内の呼び出しでも複合ノードの fuel が 2 倍になり、不具合の修正で fuel の観測値を変える（原則 5・8）。
- **`path_join` の超過の判定:** 引数を左から 1 つずつ push し、push のたびに長さを見て、上限を超えた時点で止める。途中の長さが上限を超えたあと、後ろの引数が `PathBuf::push` の規則で path 全体を置き換えて最終結果が上限以内に収まる呼び出し（例: 8 MiB の `s` で `path_join(s, s, "/x")`。変更前は途中で 16 MiB を確保して `"/x"` で成功する）も超過にする。`requested` は超えた時点の path の長さ（結果の長さではない）とし、上の「`join` の超過の `requested`」と同じ読み方をする。途中で一度も上限を超えない呼び出し（例: `path_join(s, "/x", "y")`）は変わらない。[言語仕様](language-spec.md) の `path_join` の行と §5.3 に同じ規則を書き足した。
  - **決定記録（判断役が選択（PR #403）、Q1=A）:** 理由: 3 案ともマニフェストに反しうる点は無い（どれも確保が上限の定数倍に収まり、超過は捕捉できない `BudgetExceeded(SingleStringBytes)` の terminal で止まる。原則 1・3・6）。優先順位の表で A が上回る。「制御可能な最悪時負荷」「構造化された停止・失敗 ＞ best-effort での実行継続」: A は途中の長さが上限を超えた時点で止まり、後ろの引数で置き換わることを期待して先へ進まない。§5.3 の「上限付きで逐次に書き出して超えた時点で止める」の形そのものである。「一貫した意味論」: 判定は std の `PathBuf::push` の結果の長さを見るだけで置き換えの規則を実装で再現しないので、言語仕様の `path_join` の行（扱いは実行 OS の `PathBuf` と同じ）と食い違う余地が無く、両 backend が同じ共有関数を通るので値は決定的（原則 5）。`requested` の読み方は `join` の決定記録（PR #386 Q1=A）と揃う。「小さく監査可能な中核」: 変更が小さく（原則 8）、JRP-AT-03 で途中超過の例と `requested` を両 backend で確かめられる（原則 9）。予算内の結果が変わるのは途中の長さが上限を超えて後ろの引数で置き換わる縁の呼び出しだけで、その呼び出しは今も上限を超える body を一度確保しているので、§5.2・§5.3 の目標から見れば超過として止めるのが筋である（alpha 段階の完全な後方互換は「目指さないもの」）。採らなかった案: B（最終結果の長さで判定し、後ろに置き換える引数があればやり直す）は `PathBuf::push` の OS ごとの置き換え規則（Windows の root だけ・prefix だけの引数など）を実装で再現する必要があり、std と食い違えば OS ごとに結果・超過がずれる（原則 5・8）。C（引数の長さの和を上界として先に判定する）は途中で一度も上限を超えない予算内の呼び出し（例: `path_join(s, "/x", "y")`）まで超過にして A より広く言語挙動を変え、`requested` も実際の長さより大きくなる（原則 5・7）。
- **着手順（`order`）:** [開発ループ手順書](loop-runbook.md) §8 の「不具合の報告」の既定は「今ある `ready` より前」だが、この設計の時点で `ready` の最小は 35（fix-heap-charge-audit-notify）で、0〜40 は done を含めてすべて使われていた。先例（PR #368・PR #381・PR #388 の Q1=A。いずれも判断役が選択）と同じく、設計 PR では仮にすべてのスライスより後（98）に置き、マージ後に PM が `order` の付け直しだけの状態整理 PR を遅らせずに出して、今ある `ready` より前へ移す。issue #400 から作るスライスはこのスライスより後に置く（issue #400 の仕分け）。§8 は付け直しの PR を「先に出す」と定めており、この扱いは順序が逆（設計 PR のマージ後）になる。この外れをここに記録として残す。
- **想定の変更規模:** `src/` は 80〜200 行程度（`join` の 1 buffer への書き出しと累積長の検査 25〜50 行、`replace` の長さの事前計算と budget 版 25〜50 行、`path_join` の長さを見ながらの組み立て 20〜50 行、`src/builtin.rs` と `src/vm.rs` の intercept 各 5〜20 行、`builtin_core::dispatch` の腕と注記の整理 数行）。テストは unit と `tests/` で 200〜320 行。触る仕組みは「文字列 builtin（`join` / `replace` / `path_join`）の結果の長さの確保前の検査」1 つ。受入基準は 5 項目。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **受入基準:**
  - **JRP-AT-01（issue の再現が abort しない）:** issue #357 の 2 つの再現（4 MiB の文字列 2000 個の `join(xs, "")`、1 MiB の文字列の `replace(s, "", s)`）と issue #399 の再現（4 MiB の文字列 2000 個を引数に並べた `path_join(s, s, …)`）を既定の budget の CLI で実行すると、プロセスが abort せず（exit 134 でなく）、単一文字列上限の超過の診断（`文字列の長さが上限を超えました`）で exit 1 になる。tree-walk 版と VM 版で同じ。確かめ方: CLI を subprocess で起動して exit code と stderr を確かめるテスト（両 backend）。Linux では、確保の前に止まることを確かめるため、address space を制限した子プロセス（`sh -c 'ulimit -v 4000000; …'` など、issue の再現と同じ条件）から起動する。
  - **JRP-AT-02（`join` / `replace` の上限ちょうどは成功し、+1 で確保前に止まる）:** 小さい `max_single_string_bytes`（例: 64）を設定した実行で、結果がちょうど上限の長さになる `join` / `replace` は成功し、1 byte 長くなる入力は `BudgetExceeded(SingleStringBytes)` の terminal になり、`try` / `catch` で捕捉されない（§15.1）。`replace` は空パターン・`new` が `old` より短い（結果が縮む）場合・一致なし・重なりうるパターン（例: `"aaa"` に `"aa"` は 1 箇所として数える）を含め、超過の `requested` が結果の長さと一致する。`join` は List / Dict を含む要素と区切りの書き足しで超える場合を含め、`requested` が超えた時点の累積 byte 長（結果全体の長さ以下）になる。tree-walk 版と VM 版で同じ。確かめ方: `BudgetConfig` を設定した embedding API の統合テスト（両 backend）。
  - **JRP-AT-03（`path_join` の上限）:** 小さい `max_single_string_bytes`（例: 64）を設定した実行で、結果がちょうど上限の長さになる `path_join`（引数 2 個と多数の両方）は成功し、1 byte 長くなる入力は `BudgetExceeded(SingleStringBytes)` の terminal になり、`try` / `catch` で捕捉されない。途中の長さが上限を超え、後ろの absolute component で置き換わる呼び出し（例: 上限 64 で 40 byte の `s` の `path_join(s, s, "/x")`）も超過になり、`requested` は超えた時点の path の長さ（例では 81）になる。途中で一度も上限を超えない呼び出し（例: `path_join(s, "/x", "y")`）は従来どおり成功する。非 Str の引数を含む呼び出しは、長さに関わらず今と同じ `builtin_type` になる。tree-walk 版と VM 版で同じ。確かめ方: `BudgetConfig` を設定した embedding API の統合テスト（両 backend。absolute component の例は Unix と Windows で分ける）。
  - **JRP-AT-04（予算内の結果と課金は変わらない）:** 予算内の `join`（空 List・空の区切り・Str 以外の要素・入れ子の List / Dict・多バイト文字）、`replace`（空パターン・一致なし・多バイト文字・結果が縮む場合）、`path_join`（引数 0 個・1 個・多数・空文字列の引数・absolute component を含む場合）の結果の文字列と、usage の fuel・`string_allocations`・`string_bytes` が変更前と同じである。tree-walk 版と VM 版で同じ。確かめ方: 結果と usage を比べる統合テスト（両 backend。既存の `join` / `replace` / `path_join` のテストもそのまま通る）。
  - **JRP-AT-05（長さの計算の overflow）:** `replace` の結果の長さを求める計算（と、実装が `path_join` の長さを足し合わせて求める場合はその計算）が u64（または usize）で overflow する入力の組み合わせでは、wrap せず `requested = u64::MAX` の `SingleStringBytes` 超過になる（§7.1）。確かめ方: 長さを求める関数に大きな長さと一致の数・引数の長さを直接渡す unit test（実際の巨大な文字列は作らない）。

### fix-host-call-resume-requeue 実装スライス（host call の完了を受け取った handle を Ready にして run-turn へ戻す）

[issue #359](https://github.com/kamonabe1927/Tsumugi/issues/359) から作ったスライス（不具合の修正、`slices.toml` の `fix-host-call-resume-requeue`）。issue の仕分けで「受け入れ」とした。直し方は §9.2 の状態遷移（`Running --slice/host/audit待ち--> Yielded --再queue--> Ready`、`Ready` は「link済みでrun-turn queueにいる」、`Yielded` は「理由の解消後にrun-turn queue末尾へ戻る」、`poll` は「run-turn queue先頭のReadyまたは再開可能なYieldedだけをRunningへ遷移させる」）と §12.1 の規則 2・4・5 で決まり、目標の章は変えない。

- **現状の不具合:** 冒頭の逸脱一覧の `ExecutionHandle::poll` の host call 完了の行のとおり。`poll`（`src/engine.rs`）の step 4 は `Yielded(HostCallPending { call_id })` の handle で ticket の完了を受け取ると、`resume_host_call` で結果を注入して `pending_ticket = None` にし、step 5 へ落ちる。step 5 は run-turn queue の末尾へ登録し、先頭でなければ「state は遷移させない」で `SchedulerPreempted` を返す。state は `Yielded(HostCallPending)` のまま残り、次の poll は再び step 4 に入って ticket が無いので `HostCallPending` を返す。step 5・6 へ二度と届かないまま run-turn queue に残るので、先頭に来ると他の handle も `SchedulerPreempted` を返し続ける。完了を受け取った poll でたまたま先頭だった場合（execution 1 本の `tests/scheduler_api.rs` の `host_pending_waker_roundtrip` など）は step 6 で `Running` になるので、この経路を通らない。
- **実装範囲:**
  - step 4 で ticket の完了を受け取り `resume_host_call` が成功したら、`pending_ticket = None` に加えて state を `ExecutionState::Ready` へ遷移させてから step 5 へ落とす（§9.2 の「Yielded --再queue--> Ready」。step 5 が同じ poll で run-turn queue の末尾へ登録するので、`Ready` の「run-turn queueにいる」と一致する）。先頭でなければ step 5 は今のとおり state を変えずに `SchedulerPreempted` を返し、state は `Ready` のまま残る。以後の poll は step 3・4 に入らず step 5 の先頭判定へ進み、先頭になった poll で step 6 が `Running` にして、注入済みの結果から続きを 1 slice 進める。
  - 完了を受け取った poll で先頭だった場合は、`Ready` を経て同じ poll の step 6 で `Running` になる。観測できる挙動（戻り値・slice の進み方）は今と同じである。
  - `resume_host_call` が失敗した場合（call_id の不整合など）と、step 4 の先頭の cancel/deadline の checkpoint の扱いは変えない。
  - step 5 の `SchedulerPreempted` の doc（「self.state は遷移させない」）と、step 4 の完了の分岐のコメントを、完了を受け取った handle が `Ready` で残ることが分かる記述に直す。
  - done にする実装 PR で、本書の逸脱一覧の該当行を削除する。
- **範囲外:**
  - run-turn queue へ戻す時点。今は ticket の完了を受け取った poll（step 4 → 5）で末尾へ登録し、完了の wake の時点では登録しない。§12.1 規則 4 の「host call/audit完了でwakeしたexecutionも末尾へ置く」の位置づけ（wake の時点か、完了を観測した poll の時点か）はこのスライスで変えない。
  - slice fuel で yield した handle（`Yielded(SliceFuelExhausted)` のまま run-turn queue にいる）など、他の理由の `Yielded` の公開 state。止まる不具合ではなく、このスライスでは触らない。
  - run-turn queue の先頭の handle を pause したとき（[issue #361](https://github.com/kamonabe1927/Tsumugi/issues/361)）・terminal の handle の active slot の解放（[issue #362](https://github.com/kamonabe1927/Tsumugi/issues/362)）・非 terminal の handle の drop と cancel token（[issue #363](https://github.com/kamonabe1927/Tsumugi/issues/363)）。どれも同じ scheduler/handle に触れるが、それぞれ pause・admission slot・drop の別の仕組みで、[開発ループ手順書](loop-runbook.md) §14.1 の「触る仕組みは 1 つまで」に合わせて別のスライスにする（このスライスは host call の完了を受け取ったあとの state 遷移 1 つ）。`Ready` にした handle を pause したときに run-turn queue に残る扱いは #361 の範囲である。
  - VM。scheduler の handle 経路は tree evaluator（`ExecutionContext` の評価器）だけで実行し、VM はこの経路に無い（逸脱一覧・未実装範囲の「VM の式レベル continuation」）。言語の挙動は変わらない。
- **課金の変化:** なし。注入する結果・fuel・heap・I/O の課金は今のままで、state の遷移だけを直す。`fuel_accounting_revision`・`heap_accounting_revision`・`language_revision` は変えない。
- **着手順（`order`）:** [開発ループ手順書](loop-runbook.md) §8 の「不具合の報告」の既定は「今ある `ready` より前」だが、この設計の時点で `ready` の最小は 35（fix-heap-charge-audit-notify）で、0〜34 は done を含めてすべて使われていた。`tests/slices_contract.rs` が `order` の重複を弾くので、先例（PR #368・#381・#388 の Q1=A、PR #403）と同じく、設計 PR では仮にすべてのスライスより後（99）に置き、マージ後に PM が `order` の付け直しだけの状態整理 PR で 35 より前へ移す。99 は仮の値である。
- **想定の変更規模:** `src/` は 5〜20 行程度（`src/engine.rs` の `poll` の step 4 の完了の分岐で state を `Ready` にする数行と、step 4・5 のコメントと doc の修正）。テストは `tests/scheduler_api.rs` に 120〜250 行（issue #359 の再現を含む 2 handle の往復）。触る仕組みは「host call の完了を受け取った handle の state 遷移」1 つ。受入基準は 4 項目。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **受入基準:**
  - **HRQ-AT-01（issue #359 の再現が完走する）:** `limits(2, 0)` の `Engine` で、常に Pending を返す cooperative 関数 `fetch`（`tests/scheduler_api.rs` の `FakeCooperativeAdapter` の形）を使う h1（`let x = fetch()` のあとに出力か context の値で完了が分かる文）と、`while` で長く回る h2 を作る。h1 を `HostCallPending`、h2 を小さい `PollSlice`（例: `max_fuel: 64`）で `SliceFuelExhausted` にしてから complete し、h1・h2 を交互に小さい slice で poll すると、上限の往復回数（例: 2000）の中で h1 が `Completed` の terminal に達し、h2 も terminal（`Completed`）に達する。h1 の完了後の文が実行され、注入した値が `x` に入っていることを確かめる。確かめ方: `tests/scheduler_api.rs` の統合テスト。
  - **HRQ-AT-02（完了を受け取った非先頭の handle は Ready で残り、先頭で続きを進める）:** HRQ-AT-01 の形で、complete のあと h1 を run-turn queue の先頭でない時点で poll すると `Yielded(SchedulerPreempted)` を返し、`h1.state()` が `ExecutionState::Ready` になる。そのあと h1 が先頭になった poll は `HostCallPending` を返さず、注入済みの結果から続きを実行する（adapter の `start` は 1 回だけ呼ばれ、結果は 1 回だけ注入される）。確かめ方: 同じ統合テストで `state()` と adapter の呼び出し回数を確かめる。
  - **HRQ-AT-03（末尾へ戻り、round-robin で進む）:** complete のあと、h1 は完了を受け取った poll の時点で run-turn queue の末尾に置かれ、その時点で queue にいる h2 より前へ挿入されない（§12.1 規則 3・4）。以後 h1・h2 は先頭の handle の 1 回の poll で 1 slice ずつ交互に進み、どちらかだけが連続して semantic work をすることはない（規則 2・5。他方が terminal に達したあとを除く）。確かめ方: 同じ統合テストで、各 poll の戻り値（`SliceFuelExhausted` / `SchedulerPreempted` / terminal）の並びと `usage()` の fuel の増え方を確かめる。
  - **HRQ-AT-04（ほかの host call の経路は変わらない）:** 完了を受け取った poll で先頭だった場合（execution 1 本）はその poll で続きを進め、complete 前の cancel・deadline は今と同じ terminal（`Cancelled` / `DeadlineExceeded`、ticket の cancel と rollback）になる。`tests/scheduler_api.rs` の既存のテスト（`host_pending_waker_roundtrip`・`lost_wake_avoided_both_interleavings`・`host_waiting_consumes_active_slot`・`cancel_works_while_host_waiting_and_foreign_clock_rejected` ほか）が変更なしで通る。確かめ方: 既存のテストと `cargo test`。期待値を変えたテストがあれば PR 本文に列挙する。

### fix-sync-run-host-call-resume 実装スライス（同期 `Engine::run` が cooperative host call の ticket を待って結果を注入する）

[issue #360](https://github.com/kamonabe1927/Tsumugi/issues/360) から作ったスライス（不具合の修正、`slices.toml` の `fix-sync-run-host-call-resume`）。issue の仕分けで「受け入れ」とした。直し方は §9.2 の「同期`Engine::run`は…同じhandleをterminalまでpoll」する規則（host call 待ちの `Yielded(HostCallPending)` は ticket の完了で解消し、同じ continuation から続ける。新しい外部呼び出しを始めない）と、§6.2 の「作成thread上の次回`poll`が`try_take`する」・§8 の「adapter待機…でも確認」で決まり、目標の章は変えない。仕分けのとおり、同期 run の cooperative の Pending をエラーにする読み方は §9.2 と合わないため採らない。待ち方（下の実装範囲の 3 つめ）は判断役が選択した（PR #410、Q1=A）。

- **現状の不具合:** 冒頭の逸脱一覧の埋め込みの同期 `Engine::run` の行のとおり。`run_transactional` と `run_audited_inner` の poll ステップ loop は `SliceOutcome::YieldedHostCall { .. }` を `YieldedSliceFuel` などと同じ `continue` で扱う。評価器の `pending_host_call` には ticket と `call_id` が残ったまま、`resumed_host_call` は `None` なので、次の `run_slice` で同じ文の呼び出しがもう一度 `start()` を呼び、`pending_host_call` を新しい ticket で上書きする。scheduler の handle 経路（`src/engine.rs` の `ExecutionHandle::poll`）は step 6 で `take_pending_ticket` し、step 4 で cancel→deadline の checkpoint と `try_take_value` → `resume_host_call` をしているので、この不具合は無い。
- **実装範囲:**
  - `run_transactional` と `run_audited_inner` の両方で、`SliceOutcome::YieldedHostCall { call_id }` を他の yield と分け、`context.evaluator.take_pending_ticket()` で ticket を引き取ってから、完了を待つ。待ちの手順は 2 つの driver で共通の関数にまとめる。
  - 待ちの各ステップは、先に `checkpoint_cancel` → `checkpoint_deadline` を評価し（§4.6 の linearization。scheduler の poll の step 4 と同じ順）、そのあと `try_take_value` する。完了していれば `resume_host_call(call_id, result)` で結果を注入し、次の `run_slice` へ戻る（評価器は注入済みの結果を式の結果へ写し、`start()` を呼ばない）。
  - 完了を待つ間は、ticket と request の `CancellationToken` に呼び出し thread を unpark する `ExecutionWaker` を登録し、完了していなければ短い上限（実装の定数。例: 1〜10 ms）つきの `park_timeout` で待ってから checkpoint に戻る。上限は deadline を request の clock で確かめ直すための間隔で、公開 API・言語挙動には出ない。
    - **決定記録（判断役が選択（PR #410）、Q1=A）:** 理由: CPU を使い尽くすまで走り続けず最悪時の負荷を制御でき（マニフェスト原則 1）、deadline を request の clock で上限の間隔ごとに確かめて実行時間を host が制御し（原則 3）、cancel・deadline を構造化された terminal にする（原則 6）。§8（token は host call 待ちを wake する）、§9.1 の waker 契約（「busy-poll は不要である」）、§6.2（ticket に `ExecutionWaker` を登録し作成 thread が `try_take`）、§9.2（同期 run は同じ handle を terminal まで poll）と揃う。待つのは同期 run の呼び出し thread だけで、上限つきの park と必須の deadline で有界なので、§6.2 の「時間上限が証明できない待ち」には当たらない。言語の結果・副作用の順序・fuel は変わらない（原則 5）。追加は park 用の `Wake` 実装 1 つで小さく（原則 8）、SHR-AT-03・05 で cancel の即時性と確認の回数を再現可能に確かめられる（原則 9）。採らなかった案: B（間隔なしの繰り返し。監査の backpressure の待ちと同じ形）は、complete されない ticket で deadline（既定 30 秒）まで 1 コアを使い続けて原則 1 に反しうるうえ、§9.1 の「busy-poll は不要」とも合わない（determinism-and-audit §10.2 は backpressure 中の deadline・cancel の監視を定めるだけで、間隔なしの待ちを定めておらず、先例としての根拠は実装にとどまる）。C（`yield_now` を挟む繰り返し）は、他に runnable な thread が無ければ B と同じく CPU を使い続け、原則 1 に反しうる。
  - cancel・deadline で待ちを終えるときは、ticket を `cancel()` して遅着の結果を破棄し、`abort_session` で language-state を rollback してから、今の mid-run の cancel・deadline と同じ terminal（`ExecutionOutcome::Cancelled` / `DeadlineExceeded`）を返す。`resume_host_call` が失敗した場合（call_id の不整合）は、scheduler の poll と同じく catch 不能の内部エラーの terminal にする。
  - 監査付き driver では、待ちに入る前に今のとおり `flush_events` で slice 境界の event（`Yielded(HostCallPending)` まで）を deliver し、注入後の `run_slice` が積む `Resumed` を次の flush で deliver する。待ちの間に event の順序を変えない。
  - `run_transactional` の loop のコメント（「全 yield 変種を continue で回し切る」）と、監査付き driver の該当分岐のコメントを、host call の yield だけは ticket を待つことが分かる記述に直す。
  - done にする実装 PR で、本書の逸脱一覧の該当行を削除する。
- **範囲外:**
  - 関数本体・callback 本体の中での cooperative host-call の Pending yield（未実装範囲の行のまま。関数本体の中の Pending は今のとおり `may_yield = false` の規約違反の `InternalControl`）。このスライスはトップレベルの文/反復境界の yield だけを扱う。
  - 待ちを cancel・deadline で終えたときの、監査上の host call を `Cancelled` / `Detached` の `HostCallFinished` で閉じること（[決定性・実行時監査仕様](determinism-and-audit.md) の pending host call の close）。scheduler の handle の cancel・drop の経路にも配線が無く、別の仕組み（監査の close）なのでこのスライスでは触らない。
  - scheduler の同期入口 `Engine::execute`・`execute_repl_submission`（`src/engine.rs`）の `drive_to_outcome`。handle の poll が ticket を扱うので `start()` の重複は起きない。`HostCallPending` の `Yielded` を `continue` で poll し続ける待ち方と、他の handle との関係（fix-sync-run-concurrent-handle）はこのスライスで変えない。
  - cooperative host function が返す `HostCallTicket<Value>` の completer を別 thread から complete できるか（`Value` は `!Send`）。今の型のまま、同じ thread（adapter・clock・waker の callback など）か ticket を作った側が complete した結果を待つ。complete されない ticket は deadline か cancel で終わる。
  - VM。cooperative host call は VM では Ready にフォールバックする（§14 の Slice 5）。言語の挙動（結果の値・副作用の順序）は tree-walk 版と VM 版で変わらない。
- **課金の変化:** 不具合の経路では `start()` の重複のぶんだけ fuel・host call の課金が積み上がっていたが、直したあとは host call 1 回ぶんだけになる。`start()` が完了済みの ticket を返す場合（`Pending` で返すので、今は完了を見ずに yield して不具合の経路に入る）も、直したあとは host call 1 回ぶんだけになる。`Ready` を返す host call の結果と課金は変わらない。待ちの間は semantic work をせず、fuel を使わない。`fuel_accounting_revision`・`heap_accounting_revision`・`language_revision` は変えない。
- **着手順（`order`）:** [開発ループ手順書](loop-runbook.md) §8 の「不具合の報告」の既定は「今ある `ready` より前」だが、この設計の時点で `ready` の最小は 35（fix-heap-charge-audit-notify）で、0〜34 に空きが無い。`tests/slices_contract.rs` が `order` の重複を弾くので、先例（PR #368・#381・#388 の Q1=A、PR #403・#408）と同じく、設計 PR では仮にすべてのスライスより後（100）に置き、マージ後に PM が `order` の付け直しだけの状態整理 PR で 35 より前へ移す。100 は仮の値である。
- **想定の変更規模:** `src/` は 60〜150 行程度（`src/embedding.rs` の 2 つの driver の分岐と、共通の待ちの関数、park 用の `Wake` 実装、コメントの修正）。テストは新しい統合テスト（例: `tests/sync_run_host_call.rs`）に 200〜350 行。触る仕組みは「埋め込みの同期 driver の host call 待ち」1 つ。受入基準は 5 項目。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **受入基準:**
  - **SHR-AT-01（issue #360 の再現で `start()` が 1 回）:** `start()` のたびにカウンタを増やし、complete しない ticket で `Pending` を返す cooperative 関数 `fetch`（arity 0）を `EngineBuilder::host_functions` で登録し、grant 付きで `let r = fetch()` を run する。deadline は進む test clock（`tests/audit_backpressure.rs` の `AutoAdvanceClock` の形）か短い deadline にする。outcome は `DeadlineExceeded` で、`StepLimit` にならず、`start()` は 1 回だけ呼ばれ、ticket は cancel されている（completer の `is_cancelled()` が `true`）。監査 sink なしの経路と監査付きの経路（`audit_slice_fuel` を設定したものを含む）の両方。確かめ方: 統合テスト。
  - **SHR-AT-02（完了した結果が注入され、続きを実行する）:** 同じ形で、ticket を complete する（`start()` が complete 済みの ticket を返す場合と、待ちの途中で同じ thread の callback（test clock の `now()` など）が complete する場合）と、outcome は `Completed` で、`r` に complete した値が入り、`fetch()` のあとの文が 1 回だけ実行され、`start()` は 1 回だけ呼ばれる。`AdapterError` で complete した場合は今の host error の扱いと同じ結果になる。監査付きの経路では host call の event が 1 組だけで、`Yielded(HostCallPending)` と `Resumed` が 1 組ずつ順に並ぶ。確かめ方: 統合テスト（両方の経路）。
  - **SHR-AT-03（待ちの間の cancel）:** 待ちの間に別の thread が request の `CancellationToken` を cancel すると、deadline（例: 30 秒）を待たずに `Cancelled` で終わり、ticket は cancel され、language-state は rollback され（実行前の context の値が残る）、`start()` は 1 回だけ呼ばれる。確かめ方: 統合テスト（cancel から戻るまでの時間が deadline より十分短いことを確かめる）。
  - **SHR-AT-04（待ちの間は fuel を使わず、`Ready` の経路は変わらない）:** SHR-AT-02 の complete までの待ちの前後で `usage` の fuel が増えない（待ちの間に semantic work をしない）。`Ready` を返す cooperative 関数と同期 host function の run は、結果・usage・監査の event 列が変更前と同じである。確かめ方: 統合テストと、既存の `tests/engine_api.rs`・`tests/audit_hostcall.rs`・`tests/audit_yield_resume.rs`・`tests/audit_backpressure.rs` が変更なしで通ること。期待値を変えたテストがあれば PR 本文に列挙する。
  - **SHR-AT-05（待ちは上限つきの park で、間隔なしに繰り返さない）:** 完了していない ticket を待つ間、checkpoint と `try_take_value` を間隔なしに繰り返さず、park の上限の間隔ごとか wake のたびにだけ確かめる（Q1=A、判断役が選択（PR #410））。確かめ方: 実装のレビューと、SHR-AT-03 の形（時刻の進まない clock と遠い deadline、別の thread が一定時間（例: 200 ms）のあとに cancel）で、待ちの間の clock の `now()` の呼び出し回数が、待った時間を park の上限の間隔で割った回数の定数倍（wake のぶんを足す）を超えないことを確かめる統合テスト。

### fix-for-iter-charge-before-copy 実装スライス（`for` の反復列の要素を課金してから複製する）

[loop:drift #395](https://github.com/kamonabe1927/Tsumugi/issues/395) の D-98 から作ったスライス（不具合の修正、`slices.toml` の `fix-for-iter-charge-before-copy`）。直し方は §5.2（新 object は allocation 前に全 logical bytes を reserve する。`for` の反復列の項の「各要素の String body（§5.1）を allocation 前に課金し」）・§5.3 と、fix-for-iter-snapshot-charge 小節の実装範囲の手順 2（「§5.3 の累積を課金してから文字列を複製し」）で決まり、目標の章は変えない。

- **決定記録（判断役が選択（issue #395）、D-98 の Q1=A）:** 実装を §5.2 に合わせる fix スライスを足す（key・文字を借用で受け取り、課金のあとで複製する）。理由: §5.2 は新 object を「allocation前に全logical bytesをreserveする」と定め、`for` の反復列の項も「各要素のString bodyをallocation前に課金」とする。fix-for-iter-snapshot-charge 小節の手順 2 も「1 要素を複製する前に累積の課金を済ませる」と書いており、今の実装は目標の文とも小節の手順とも合っていない。[マニフェスト](manifesto.md)原則 3（すべての実行に予算）と優先順位の表「制御可能な最悪時負荷」「再現可能な検証」に照らし、検査を確保の前に置く形を `for` だけ例外にする理由が無い。直しは借用で受け取って課金のあとで複製するだけで小さく（原則 8）、tree・VM 共通の 1 関数なので backend 間の差も生じない（原則 5）。採らなかった案: B（§5.2 に「未課金の確保は高々 1 要素ぶんまで許す」と書き、実装は変えない）は、マニフェストには反しない（未課金の確保は単一文字列の上限で抑えられる）が、目標の文を実装に合わせて緩め、§5.2 の一般則に `for` だけの例外を作る。fix-for-iter-snapshot-charge 小節の「高々 1 要素ぶん」は「複製の前に課金する」前提で書かれた文で、B の根拠にはならない。
- **現状の不具合:** 冒頭の逸脱一覧の `for` の反復列の要素の複製の行のとおり。`Value::new_iter_str_list`（`src/value.rs`）は `parts: impl Iterator<Item = String>` を受け取り、呼び出し側（tree の `materialize_for_items`（`src/eval.rs`）、VM の `ToIterList`（`src/vm.rs`））は `map.keys().cloned()`・`s.chars().map(|c| c.to_string())` を渡す。反復子が次の要素を返す時点で key・文字はすでに複製されており、そのあとで `charge_string`（§5.3 の累積と `max_single_string_bytes`）、`Value::new_str` → `Tracked::new` の String body の課金（§5.1）が走る。課金で止まる要素も、止まる前に 1 つ複製される。複製の大きさは課金済みの Dict の key と同じか Str の 1 文字なので、上限を回避する経路にはならない（D-98 の点検で確かめた）。
- **実装範囲:**
  - `new_iter_str_list` が要素を借用（例: `impl Iterator<Item = &str>`。形は実装に任せる）で受け取り、要素ごとに次の順で処理する。(1) `charge_string`（§5.3 の累積。`max_single_string_bytes` の検査を含む）、(2) String body（24 + byte 長、§5.1）の live heap への課金、(3) (1)・(2) が成功したあとで文字列を複製して tracked な `Str` にする。(2) と (3) の順にするため、課金してから値を包む `Tracked` の作り方（例: 値を作る closure を受け取る版）を足してよい。課金の順序と量（累積 → String body → 最後に List body）は今と同じにし、上限を超えたときの resource・`used`・`requested` と、それまでの usage は変えない。
  - tree の `materialize_for_items` と VM の `ToIterList` の呼び出しを、借用の要素を渡す形に直す（Dict は `map.keys()` の `&str`、Str は各文字の `&str`。例: `char_indices` で切り出す）。両 backend が同じ関数を通ることは変えない。
  - `new_iter_str_list` の doc の手順の記述を、課金のあとで複製することが分かる記述に直す。
  - done にする実装 PR で、本書の逸脱一覧の該当行（要素の複製の行）を削除する。
  - **決定記録（判断役が選択（PR #414）、Q1=A）:** FCB-AT-03 の `SingleStringBytes` は、tree では embedding の `ExecutionContext` を 2 回の実行で使い回す統合テスト（1 回目は既定の budget で長い key の Dict を作り、2 回目は `max_single_string_bytes` を key より小さくして `for` する）で Dict の `for` の経路から確かめ、VM は context を 2 回の実行で引き継ぐ経路が無い（CLI・REPL は 1 つの budget を共有し、key を作る時点で同じ上限に掛かる）ので、tree・VM 共通の `new_iter_str_list` を直接呼ぶテストで代える。理由: spec の確かめ方に最も近い形で、確かめられる backend では確かめる（[マニフェスト](manifesto.md)原則 5・9）。足すのはテスト 1 本で、課金・上限・terminal の挙動は変えない（原則 8）。採らなかった案: B（テストは関数の直接呼び出しのままにし、理由だけを直す）は、Dict の `for` の経路（`materialize_for_items` → `new_iter_str_list`）で上限に掛かる場合を、確かめられる backend があるのに確かめないまま残す。
- **範囲外:**
  - List body の backing（`Vec::with_capacity(要素数)`）を List body の課金より前に確保している点。逸脱一覧の別の行のとおりで、このスライスでは扱わず、逸脱一覧の行を残す。
    - **決定記録（判断役が選択（PR #412）、Q1=A）:** 理由: 先に確保する量は、要素数の検査（`check_collection_elements`）のあとの `Vec::with_capacity(要素数)` で、要素数は課金済みの反復元の Dict の key 数・Str の文字数なので、`max_collection_elements` と反復元の大きさの両方で抑えられる。作っている間は script が走らず、途中で上限を超えれば drop されるので、上限を回避して実行を続ける経路ではない（[マニフェスト](manifesto.md)原則 3・6）。§5.2 の `for` の項は課金の有無・量・順序を tree と VM で揃えるとし、fix-for-iter-snapshot-charge 小節の手順 3 は「最後に List body」を builtin の `track_result` と同じ順と定めている。範囲外にすれば、この既存の決定と上限での terminal の resource・`used`・`requested` を変えずに済む（原則 5）。また、このスライスの「課金の変化: なし」と、既存のテストを変えずに通して確かめる受入基準の小ささを保てる（原則 8・9）。ずれは逸脱一覧の行として残り、§5.2 の目標の文は緩めないので、後から別のスライスで直す道を閉じない（原則 9）。残る未課金の確保は 32 byte × 要素数（既定の上限で約 32 MB）の一時的なもので、`max_live_heap_bytes` を小さくした実行では論理上限より大きくなりうる。これは許容の決定ではなく、このスライスで扱わないという範囲の決定である。採らなかった案: B（このスライスで List body を要素より先に課金する）は §5.2 の文にそのまま合うが、課金の順序と上限での terminal の値が変わる観測できる挙動の変更で、builtin の `track_result` の順と `for` だけがずれ、FIS-AT-04 の期待値の見直しも要る（原則 5・8・9）。直すなら builtin 側と揃えて順序を決める別のスライスがふさわしい。C（課金しない事前検査を足す）は、検査と課金が 2 箇所に分かれ、事前検査で止まるときの `used`・`requested` に spec の定めが無く、§7 の「1 個の atomic reservation」とも形が違うので、新しい決定が要る（原則 8）。
  - 反復列を遅延で作る形、`for` の fuel、`map` / `filter` / `each` の課金（fix-for-iter-snapshot-charge 小節の範囲外のまま）。
  - builtin が `track_result` で結果を課金する経路（`Value::new_str` に複製済みの `String` を渡す一般の形）。逸脱一覧の `builtin_core::dispatch` の行の範囲である。
- **課金の変化:** なし。fuel・heap・peak heap・string の累積とその順序は変わらず、上限で止まる位置と terminal の値も変わらない。物理的な確保だけが課金のあとへ移る。`heap_accounting_revision`・`fuel_accounting_revision`・`language_revision` は変えない。
- **着手順（`order`）:** [開発ループ手順書](loop-runbook.md) §12.3・§8 の「不具合の報告」の既定は「今ある `ready` より前」だが、この設計の時点で `ready` の最小は 35（fix-heap-charge-audit-notify）で、0〜34 は done を含めてすべて使われていた。`tests/slices_contract.rs` が `order` の重複を弾くので、先例（PR #368・#381・#388 の Q1=A、PR #403・#408・#410）と同じく、設計 PR では仮にすべてのスライスより後（101）に置き、マージ後に PM が `order` の付け直しだけの状態整理 PR で 35 より前へ移す。101 は仮の値である。
- **想定の変更規模:** `src/` は 20〜60 行程度（`new_iter_str_list` の受け取りと順序 10〜25 行、課金してから包む `Tracked` の作り方 5〜20 行、tree・VM の呼び出し 各 3〜10 行）。テストは `tests/` に 60〜150 行。触る仕組みは「`for` の反復列の要素の作り方」1 つ（tree・VM 共通の 1 関数）。受入基準は 3 項目。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **受入基準:**
  - **FCB-AT-01（課金で止まる要素を複製しない）:** 長い key（例: 1 MiB）を 1 つ持つ Dict の `for` で、その key の §5.3 の累積の課金が上限を超える実行（例: key を作る分だけ `max_string_bytes` を残す `BudgetConfig`）が `BudgetExceeded`（`string_limit`）の terminal で止まり、その実行の確保バイト数が、同じ Dict を作って `for` しない対照の script との差で key の長さより小さい（止まる要素が複製されない）。String body の live heap の課金で止まる実行（`max_live_heap_bytes` を小さくしたもの）でも同じ。tree-walk 版と VM 版で確かめる。確かめ方: `tests/scaling.rs` のカウントアロケータ（`allocated_bytes`）で確保量を測る統合テスト（両 backend）。
  - **FCB-AT-02（成功時の要素は変わらない）:** Dict（長さの違う key・複数 byte の文字を含む key）と Str（ASCII と複数 byte の文字）の `for` の反復の値と順序、ループの前後の `string_allocations`・`string_bytes`・`peak_heap_bytes`・`live_heap_bytes` が変更前と同じで、tree と VM で string の累積が完全一致する。確かめ方: 既存の `tests/for_iter_charge.rs`（FIS-AT-01..04）・`tests/differential.rs` の `for` の反復列の突合・golden fixture `for_iter_shared` が変更なしで通ること。期待値を変えたテストがあれば PR 本文に列挙する。
  - **FCB-AT-03（上限の terminal の値は変わらない）:** FIS-AT-04 の上限の実行（`StringAllocations`・collection の上限・`HeapBytes`）の terminal の resource・`used`・`requested` と、その時点の usage が変更前と同じである（`StringAllocations` と collection の上限は tree と VM で完全一致）。確かめ方: 既存の FIS-AT-04 のテストが変更なしで通ることと、`max_single_string_bytes` を key より小さくした Dict の `for` が `SingleStringBytes` の terminal（`requested` = key の byte 長）になることを確かめる統合テスト（両 backend）。

### fix-pause-run-turn-remove 実装スライス（pause した handle を run-turn から外し、resume で末尾へ戻す）

[issue #361](https://github.com/kamonabe1927/Tsumugi/issues/361) から作ったスライス（不具合の修正、`slices.toml` の `fix-pause-run-turn-remove`）。issue の仕分けで「受け入れ」とした。直し方は §9.2 の `Paused`（「hostが明示resumeするまでrun-turn queueへ戻らない」）と `Paused --resume--> resume_to`、§11（Paused 中に許可する操作）、§12.1 の規則 1・3（Ready になった execution ID を queue 末尾へ置き、同時点で Ready な execution より前へ挿入しない）で決まり、目標の章は変えない。resume で run-turn へ戻す時点は判断役が選択した（PR #416、Q1=A）。

- **現状の不具合:** 冒頭の逸脱一覧の `ExecutionHandle::pause` の行のとおり。`pause`（`src/engine.rs`）は state を `Paused(PausedState { resume_to, .. })` にするだけで、`run_turn_remove` を呼ばず `run_turn_registered` も `true` のまま残す。`poll` は step 2 で `Paused` を `InvalidState` にして返すので、paused の handle は step 5・6 に届かない。それが run-turn queue の先頭にいると、ほかの handle の poll はすべて step 5 で非先頭になって `SchedulerPreempted` を返し、resume されるまで Engine 全体が進まない（issue #361 の再現: `limits(2, 0)` で h1 を `SliceFuelExhausted`、h2 を `SchedulerPreempted` にしてから h1 を pause すると、h2 を 1000 回 poll しても fuel が 0 のまま）。`pause` の doc の「resume まで run-turn へ戻らない」は、queue から外していないので事実と異なる。
- **実装範囲:**
  - `pause` が成功するとき、handle が run-turn queue に登録されていれば（`run_turn_registered`）`run_turn_remove` で外し、`run_turn_registered = false` にする。外したかどうかを handle に覚えておく（例: `bool` の field 1 つ。形は実装に任せる）。登録されていなかった handle（まだ poll していない `Created`・`Linked`、`Yielded(AdmissionQueued)`、`Yielded(HostCallPending)`）では run-turn に触らない。
  - `resume` が成功するとき、pause で run-turn から外した handle なら、`run_turn_push_back` で run-turn queue の末尾へ登録して `run_turn_registered = true` に戻す（Q1=A、判断役が選択（PR #416）。§9.2 の `Ready` は「link済みでrun-turn queueにいる」、§12.1 の規則 1 は「Readyになったexecution IDをqueue末尾へ置く」）。外していなかった handle は今と同じく run-turn に触らず、次の poll の step 3〜5 で扱う。どちらの場合も state は今と同じく `resume_to` へ戻す。
    - **決定記録（判断役が選択（PR #416）、Q1=A）:** resume の時点で、pause で外した handle だけを run-turn queue の末尾へ登録する。理由: §9.2 は `Ready` を「link済みでrun-turn queueにいる」、`Paused` を「hostが明示resumeするまでrun-turn queueへ戻らない」（明示の resume が戻る契機）と定め、§12.1 規則 1 は「Readyになったexecution IDをqueue末尾へ置く」とする。A は resume で `resume_to` に戻った時点で公開 state と queue の登録が一致し、目標の章に新しい逸脱を作らない。queue の順序が host の明示の操作（resume）の順で決まり、あとの poll の順に左右されないので、[マニフェスト](manifesto.md)の優先順位の表「一貫した意味論」と原則 5・7 に合う。fix-host-call-resume-requeue が poll の時点の登録にしたのは、完了の wake が別 thread から来て handle に触れないためで、resume は handle の作成 thread で host 自身が呼ぶので同じ制約が無い。追加は field 1 つと数行で原則 8 の範囲に収まり、PRT-AT-02 の h3 の検査で resume の時点の登録を再現可能に確かめられる（原則 9）。resume 済みの handle が先頭になって poll されなければ進行が止まる点は、§9.1 が Ready の handle 一般について host の責任として定めている範囲で、A に固有ではない。採らなかった案: B（resume は state を戻すだけにし、次の poll の step 5 で末尾へ登録する）は実装が数行小さいが、resume から次の poll までの間、公開 state が `Ready`（または slice yield の `Yielded`）なのに run-turn queue にいない状態ができ、§9.2 の `Ready` の定義に対する新しい逸脱になる。その間に初めて poll された別の handle が先に登録され、resume した順ではなく poll の順で位置が決まる。
  - pause 中は run-turn にいないので、pause 中の drop・cancel の経路（`release_active` の run-turn の除去、resume 後の poll の checkpoint）は今のままで、run-turn に古い登録が残らない。
  - `pause`・`resume` の doc と、`run_turn_registered` の field の doc を、pause で run-turn から外し resume で末尾へ戻すことが分かる記述に直す。
  - done にする実装 PR で、本書の逸脱一覧の該当行を削除する。
- **範囲外:**
  - terminal の handle の active slot の解放（[issue #362](https://github.com/kamonabe1927/Tsumugi/issues/362)）・非 terminal の handle の drop と cancel token（[issue #363](https://github.com/kamonabe1927/Tsumugi/issues/363)）。同じ scheduler/handle に触れるが、admission slot・drop の別の仕組みで、[開発ループ手順書](loop-runbook.md) §14.1 の「触る仕組みは 1 つまで」に合わせて別のスライスにする（このスライスは pause・resume と run-turn queue の登録 1 つ）。
  - pause 中の active slot・deadline の扱い（§9.2・§12 のとおり pause 中も active slot を消費し deadline も進む。今の実装のまま変えない）。pause 中の `poll` が `InvalidState` を返すことも変えない。
  - resume で waker を鳴らすこと。§9.1 の waker を鳴らす契機（admission 取得、host/audit ticket 完了、cancel、deadline timer）に resume は無く、resume は host 自身が呼ぶので変えない。
  - 同期入口 `Engine::execute`・`execute_repl_submission` の `ConcurrentRunRequiresPolling`（fix-sync-run-concurrent-handle の範囲）。
  - VM。scheduler の handle 経路は tree evaluator（`ExecutionContext` の評価器）だけで実行し、VM はこの経路に無い（逸脱一覧・未実装範囲の「VM の式レベル continuation」）。言語の挙動は変わらない。
- **課金の変化:** なし。pause・resume は semantic work をせず、fuel・heap・I/O の課金は変わらない。run-turn queue の登録だけを直す。`fuel_accounting_revision`・`heap_accounting_revision`・`language_revision` は変えない。
- **着手順（`order`）:** [開発ループ手順書](loop-runbook.md) §8 の「不具合の報告」の既定は「今ある `ready` より前」だが、この設計の時点で `ready` の最小は 35（fix-heap-charge-audit-notify）で、0〜34 は done を含めてすべて使われていた。`tests/slices_contract.rs` が `order` の重複を弾くので、先例（PR #368・#381・#388 の Q1=A、PR #403・#408・#410・#412）と同じく、設計 PR では仮にすべてのスライスより後（102）に置き、マージ後に PM が `order` の付け直しだけの状態整理 PR で 35 より前へ移す。102 は仮の値である。
- **想定の変更規模:** `src/` は 10〜40 行程度（`src/engine.rs` の `pause`・`resume` の run-turn の除去と再登録、覚えておく field 1 つ、doc の修正）。テストは `tests/scheduler_api.rs` に 150〜300 行（issue #359 の再現の形にならった 2〜3 handle の往復）。触る仕組みは「pause・resume と run-turn queue の登録」1 つ。受入基準は 4 項目。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **受入基準:**
  - **PRT-AT-01（issue #361 の再現で他の handle が進む）:** `limits(2, 0)` の `Engine` で、`while` で長く回る script の h1・h2（別の context）を作る。h1 を `PollSlice { max_fuel: 64 }` で poll して `SliceFuelExhausted`、h2 を同じ slice で poll して `SchedulerPreempted` にしてから h1 を pause する。そのあと h2 を同じ slice で poll すると、最初の poll から `SchedulerPreempted` を返さず slice を進め（`usage()` の fuel が増える）、上限の往復回数（例: 5000）の中で `Completed` の terminal に達する。その間 h1 の `state()` は `Paused` のままで、`usage()` は pause の時点から変わらない。確かめ方: `tests/scheduler_api.rs` の統合テスト。
  - **PRT-AT-02（resume で末尾へ戻り、round-robin で進む）:** PRT-AT-01 の形で h2 が terminal に達する前に h1 を resume すると、h1 は resume の時点で run-turn queue の末尾に置かれ、その時点で queue にいる h2 より前へ挿入されない（§12.1 規則 1・3）。以後 h1・h2 は先頭の handle の 1 回の poll で 1 slice ずつ交互に進み（規則 2・5。他方が terminal に達したあとを除く）、どちらも `Completed` に達する。h1 の結果は pause しなかった場合と同じである（continuation を保ったまま続ける）。resume のあと h1 を poll する前に、まだ poll していない 3 つめの handle h3（`limits(3, 0)` にした場合）を初めて poll すると、h3 は h1 より後ろに登録される（Q1=A の resume の時点の登録）。確かめ方: 同じ統合テストで、各 poll の戻り値（`SliceFuelExhausted` / `SchedulerPreempted` / terminal）の並びと `usage()` の fuel の増え方を確かめる。
  - **PRT-AT-03（run-turn にいた handle も、いなかった handle も、pause の前後で整合する）:** 非先頭の poll を受けて run-turn にいる `Created` の handle（`create_execution` のあと非先頭で `SchedulerPreempted` を受けたもの）を pause しても、先頭の handle が今と同じく進み、pause した handle が先頭になって他を止めることがない。run-turn にいなかった handle（まだ poll していない `Created`、`Yielded(HostCallPending)`）を pause して resume すると、resume では run-turn に入らず（ほかの handle の poll が `SchedulerPreempted` にならない）、次の poll から今と同じに進む（`HostCallPending` は ticket の完了を確かめる step 4 に入る）。確かめ方: 同じファイルの統合テスト。
  - **PRT-AT-04（ほかの pause・scheduler の経路は変わらない）:** pause 中も active slot を消費し、pause 中の cancel は resume 後の poll で `Cancelled` になり、paused の handle を drop すると slot が解放されて run-turn に古い登録が残らない（drop のあと他の handle が先頭で進む）。`tests/engine_api.rs` の pause のテスト（`pause_from_created_resumes_to_created_and_completes`・`pause_from_yielded_preserves_reason_and_completes`・`cancel_during_pause_then_resume_reaches_cancelled`・`pause_resume_returns_to_resume_to`・`yield_pause_resume_preserve_continuation_host_pending` ほか）と `tests/scheduler_api.rs` の既存のテスト（`paused_consumes_active_slot`・`host_resume_non_head_becomes_ready_and_round_robin_completes` ほか）が変更なしで通る。確かめ方: 統合テストと `cargo test`。期待値を変えたテストがあれば PR 本文に列挙する。

### fix-terminal-release-slot 実装スライス（Terminal に達した時点で admission slot を 1 回だけ解放する）

[issue #362](https://github.com/kamonabe1927/Tsumugi/issues/362) から作ったスライス（不具合の修正、`slices.toml` の `fix-terminal-release-slot`）。issue の仕分けで「受け入れ」とした。直し方は §9.2 の `Terminal`（「active/queue slot、pending reservation、continuationを解放する。context commit/rollback後の状態と`ExecutionOutcome`だけをcallerへ公開する」）と §12（「active slot解放時は最古のAdmissionQueued handleのqueue slotをactiveへatomic変換する」「link失敗、cancel、drop時もqueue/active slotを1回だけ解放する」）で決まり、目標の章は変えない。

- **現状の不具合:** 冒頭の逸脱一覧の Terminal の handle の slot の行のとおり。`ExecutionHandle::finish_terminal`（`src/engine.rs`）は state を `Terminal` にして outcome を保存するだけで、末尾 field の `slot: AdmissionSlot` には触れない。slot を解放するのは `AdmissionSlot` の `Drop`（`src/scheduler.rs`。`release_active` / `release_queued`）だけで、`ExecutionHandle` の `Drop` も Terminal なら何もせず field drop に任せる。Terminal の handle を `outcome()`・`usage()` を読むために保持していると active slot が使われたままになり、後続の `create_execution` / `start` が `Backpressure` になる（issue #362 の再現: `limits(1, 0)` で h1 を `Completed` まで poll して保持したまま、別の context で `create_execution` すると `Err(Backpressure { active: 1, queued: 0, limit: 1 })`）。queue がある場合は後続の handle が `AdmissionQueued` のまま昇格しない。`Yielded(AdmissionQueued)` の handle が step 3 の cancel・deadline で Terminal になった場合も queue slot が drop まで残る。
- **実装範囲:**
  - `finish_terminal` で、state を `Terminal` にするのと同じ呼び出しの中で、handle が持つ admission slot を解放する。解放の中身は今の `AdmissionSlot` の `Drop` と同じ（`SlotState` が Active なら `release_active`、Queued なら `release_queued`）で、active を解放したときは今と同じく同じ lock の下で admission queue の最古の entry を active へ昇格させる（§12）。`finish_terminal` を通る Terminal の経路（step 3 の AdmissionQueued 中の cancel・deadline、step 4 の HostCallPending 中の cancel・deadline と `resume_host_call` の失敗、step 6 の `SlicePoll::Terminal`。link 失敗を含む）はすべてこれで解放される。
  - 解放は 1 回だけにする。Terminal で解放したあとの handle の drop では、`AdmissionSlot` の `Drop` が `SlotState` の Released の判定（`release_active` / `release_queued` の先頭の no-op）で二重解放しない。`active` の数がずれない（減りすぎない）ことと、昇格が 2 回起きないことを受入基準で確かめる。`AdmissionSlot` に解放の入口（例: `Drop` と共有する `release(&self)` のような関数）を足すか、`finish_terminal` から `SchedulerShared` の解放を直接呼ぶかは実装に任せる。どちらでも RAII（drop での解放）は非 terminal の handle のために残す。
  - 解放は run-turn queue からの除去を含む（`release_active` が今と同じく run-turn から外す）。今 `finish_terminal` の前に呼んでいる `run_turn_remove` は残してよい（重ねて呼んでも no-op）。
  - Terminal のあとの `state()`・`outcome()`・`usage()` は今と同じ値を返す（context と outcome は handle が持ち続ける。§9.2 の「`ExecutionOutcome`だけをcallerへ公開する」）。
  - `finish_terminal` の doc、`ExecutionHandle` の `Drop` のコメント（「slot は field drop で解放される」）、`slot` field の doc を、Terminal に達した時点で解放し drop では二重解放しないことが分かる記述に直す。
  - done にする実装 PR で、本書の逸脱一覧の該当行を削除する。
- **範囲外:**
  - active slot の解放で昇格した handle の waker を鳴らすこと。`release_active` は昇格した entry の waker を placeholder（`Option<()>`）として退避するだけで鳴らさない。§9.1 の「admission取得 … は状態をreadyにした後でwakerを呼ぶ」に対する別の差で、waker の配線の仕組みなのでこのスライスでは触らない（昇格は今と同じく次の poll の step 3 で観測する）。
  - pause した handle の run-turn の登録（fix-pause-run-turn-remove、[issue #361](https://github.com/kamonabe1927/Tsumugi/issues/361)）・非 terminal の handle の drop と cancel token（[issue #363](https://github.com/kamonabe1927/Tsumugi/issues/363)）・同期入口の `ConcurrentRunRequiresPolling`（fix-sync-run-concurrent-handle）。同じ scheduler/handle に触れるが、それぞれ pause・drop・同期入口の別の仕組みで、[開発ループ手順書](loop-runbook.md) §14.1 の「触る仕組みは 1 つまで」に合わせて別のスライスにする（このスライスは Terminal での admission slot の解放 1 つ）。非 terminal の handle の drop で slot を解放する経路は今のまま変えない。
  - pending reservation・continuation の解放（§9.2 の `Terminal` の残り）。continuation と transaction は Terminal の前に `run_slice`・`abort_session` が始末しており、このスライスでは触らない。
  - 同期の `Engine::execute`・`execute_repl_submission`。handle を内部で作って terminal まで poll し、戻る前に drop するので、今も解放の遅れは外から観測できない（このスライスの変更で挙動は変わらない）。
  - VM。scheduler の handle 経路は tree evaluator（`ExecutionContext` の評価器）だけで実行し、VM はこの経路に無い（逸脱一覧・未実装範囲の「VM の式レベル continuation」）。言語の挙動は変わらない。
- **課金の変化:** なし。slot の解放は semantic work をせず、fuel・heap・I/O の課金は変わらない。admission の会計（`active`・admission queue）の解放の時点だけを直す。`fuel_accounting_revision`・`heap_accounting_revision`・`language_revision` は変えない。
- **着手順（`order`）:** [開発ループ手順書](loop-runbook.md) §8 の「不具合の報告」の既定は「今ある `ready` より前」だが、この設計の時点で `ready` の最小は 35（fix-heap-charge-audit-notify）で、0〜34 は done を含めてすべて使われていた。`tests/slices_contract.rs` が `order` の重複を弾くので、先例（PR #368・#381・#388 の Q1=A、PR #403・#408・#410・#412・#416）と同じく、設計 PR では仮にすべてのスライスより後（103）に置き、マージ後に PM が `order` の付け直しだけの状態整理 PR で 35 より前へ移す。103 は仮の値である。
- **想定の変更規模:** `src/` は 15〜50 行程度（`src/engine.rs` の `finish_terminal` の解放の呼び出しと doc・`Drop` のコメント、`src/scheduler.rs` の `AdmissionSlot` の解放の入口と doc）。テストは `tests/scheduler_api.rs` に 150〜300 行（issue #362 の再現と、queue・cancel・drop の往復）。触る仕組みは「Terminal での admission slot の解放」1 つ。受入基準は 4 項目。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **受入基準:**
  - **TRS-AT-01（issue #362 の再現で後続が active を取れる）:** `limits(1, 0)` の `Engine` で、`let a = 1` の h1 を `create_execution` して `Completed` の terminal まで poll し、h1 を保持したまま（drop せず）別の context で `create_execution` すると `Backpressure` を返さず handle h2 を作れる。h2 は poll で `Completed` に達する。その間 h1 の `state()` は `Terminal`、`outcome()` は `Some(Completed)` のままである。`RuntimeError`（`tests/engine_api.rs` の実行時エラーのテストの形）と `LinkError`（同じファイルの存在しない import のテストの形）の terminal でも同じく後続が active を取れる。確かめ方: `tests/scheduler_api.rs` の統合テスト。
  - **TRS-AT-02（queue の最古が Terminal の時点で昇格する）:** `limits(1, 1)` で h1 を active、h2 を `Yielded(AdmissionQueued)` にし、h1 を terminal まで poll する（h1 は保持したまま）。h1 が terminal を返した直後の h2 の poll は `AdmissionQueued` を返さず、`resume_to` から進んで terminal に達する。h1 が terminal を返す前の h2 の poll は今と同じく `AdmissionQueued` を返す。h1 を terminal にしたあと、別の context で 3 つめを `create_execution` すると、active は h2、queue は空なので queue に入る（`Yielded(AdmissionQueued)`）。確かめ方: 同じファイルの統合テスト。
  - **TRS-AT-03（解放は 1 回だけで、drop で二重解放しない）:** TRS-AT-01・02 の形で Terminal の handle を drop しても、active の数は減りすぎず、昇格は二度起きない。`limits(1, 1)` で h1 を terminal にして h2 が昇格したあと h1 を drop すると、h2 が active を持ったまま、別の context の `create_execution` は queue に入り（active を取らない）、さらにもう 1 つは `Backpressure { active: 1, queued: 1, limit: 1 }` を返す。`Yielded(AdmissionQueued)` の handle を cancel して poll で `Cancelled` の terminal にすると、その時点で queue slot が空き（別の `create_execution` が queue に入れる）、そのあとの drop でも queue の数がずれない。昇格済みでまだ poll で観測していない `Yielded(AdmissionQueued)` の handle（`AdmissionSlot` の kind は Queued のまま `SlotState` が Active）を poll の前に cancel して `Cancelled` の terminal にすると、step 3 の checkpoint の経路でも active が解放されて queue の次が昇格し、そのあとの drop でも active の数がずれない（例: `limits(1, 2)` で h1 を active、h2・h3 を queue に入れ、h1 を terminal にして h2 を昇格させる。h2 は poll しないまま cancel して poll すると `Cancelled` を返し、そのあとの h3 の poll は `AdmissionQueued` を返さずに `resume_to` から進む）。確かめ方: 同じファイルの統合テスト。
  - **TRS-AT-04（ほかの slot・scheduler の経路は変わらない）:** 非 terminal の handle の drop は今と同じく slot を解放する（`tests/scheduler_api.rs` の `paused_consumes_active_slot` の drop 後の admission など）。Paused と host 待ちの handle は今と同じく active slot を消費し続ける（`paused_consumes_active_slot`・`host_waiting_consumes_active_slot`）。`active_and_queue_limits_exact_then_backpressure`・`n_ready_executions_advance_fifo_one_slice_each`、`tests/engine_api.rs` の `admission_full_create_returns_no_handle_no_context_change`、`src/scheduler.rs` の単体テスト（`release_active_promotes_fifo_head_and_keeps_active_single_sourced` ほか）が変更なしで通る。確かめ方: 既存のテストと `cargo test`。期待値を変えたテストがあれば PR 本文に列挙する。

### fix-handle-execution-cancel-token 実装スライス（scheduler の handle ごとに cancellation token を作り、drop・cancel がその execution だけを止める）

[issue #363](https://github.com/kamonabe1927/Tsumugi/issues/363) から作ったスライス（不具合の修正、`slices.toml` の `fix-handle-execution-cancel-token`）。issue の仕分けで「受け入れ」とした。直し方は §8（cancel は token の `false -> true` を linearization point とし、「正常結果がterminalへcommitした後のcancelは結果を変えない」）、§9.1（`ExecutionHandle::cancellation_token` は handle の token を返し、「非terminal handleのdropはcancelをlinearizeし … language-stateをrollbackし、logical `Terminal(Cancelled)`をappendする」）、§9.2（`Created` は「root の`CompiledScript`、context、config、tokenを所有」する。token は execution が所有する）、§10（cancel の terminal は language-state を rollback するだけで、context を以後使えなくしない）と、[脅威モデル](threat-model.md) TM-020（context の再利用）で決まり、目標の章は変えない。逸脱一覧の「scheduler の handle 経路の `ExecutionRequest` は field を持たない骨格」の行（request で token を渡せない）とは別の、帰結の不具合として切る。

- **現状の不具合:** 冒頭の逸脱一覧の handle 経路の cancellation token の行のとおり。`ExecutionHandle::cancellation_token`（`src/engine.rs`）は `self.context.evaluator.cancellation_token()`、つまり `ExecutionContext` の評価器の `BudgetLedger` が持つ 1 つの token の clone を返す。この token は `ExecutionContext::new` で作られ、`Engine::create_execution`・`start`（`new_handle`）も初回 poll の `begin_execution` も据え直さない。非 terminal の handle の `Drop` は `self.cancellation_token().cancel()` を呼ぶので、その context の token が cancel 済みのまま残り、以後の `create_execution`・`start`・`execute`・`execute_repl_submission` はすべて最初の checkpoint で `Cancelled` になる（issue #363 の再現: `limits(2, 0)` で `let a = 1` を `create_execution` し、poll せずに drop すると、同じ context の `execute` は 2 回とも `Err(実行がキャンセルされました)`、新しい context では `Ok(Completed)`）。`Drop` のコメントの「context は poison しない」は事実と異なる。前の execution の token の clone を host が保持していて、その execution の terminal のあとに `cancel()` した場合も、同じ context の次の execution が止まる（§8 の「commit 後の cancel は結果を変えない」に反し、後続の execution まで変える）。token に登録した waker（`set_waker`）も次の execution へ持ち越される。
- **実装範囲:**
  - `Engine::create_execution`・`start` が admission に成功して handle を組み立てるとき（`new_handle`）、新しい `CancellationToken` を作って context の評価器の `BudgetLedger` へ据える。これで token は execution ごとになり、handle の `cancellation_token()` は作成時点から terminal・drop まで同じ token（その execution の token）の clone を返す。同期の `execute`・`execute_repl_submission` は `create_execution` を通るので同じく execution ごとの token になる。
  - 据えるのは token だけにする。`BudgetLedger` の config・counters・heap ledger・clock は今のまま変えない（`reset_config_with_token` は ledger 全体を作り直すので、この用途には使わない）。token だけを差し替える入口（例: `BudgetLedger` と `Evaluator` に token を置き換える関数を 1 つずつ）を足すかどうか、その名前と形は実装に任せる。
  - 据えるのは admission が成功したあとだけにする。`StartError::Backpressure` のときは今と同じく handle を作らず、context（token を含む）を変えない（§9.1）。
  - 非 terminal の handle の `Drop` は今と同じく `cancellation_token().cancel()` で cancel を linearize し、pending host call を cancel し、`abort_session` で language-state を rollback する（§9.1）。cancel するのはその execution の token だけなので、同じ context の次の execution は新しい token で始まる。
  - `cancellation_token`・`set_waker`・`Drop` の doc とコメント（「context は poison しない」を含む）、`new_handle` の doc を、token が execution ごとに作られ、drop・cancel がその execution だけを止めることが分かる記述に直す。
  - done にする実装 PR で、本書の逸脱一覧の該当行を削除する。
- **範囲外:**
  - `ExecutionRequest`（scheduler の handle 経路）で host が token を渡せるようにすること（§3 の `ExecutionRequest.cancellation`）。逸脱一覧の「field を持たない骨格」の行の範囲で、公開 API の変更なのでこのスライスでは触らない。このスライスは request に field を足さず、handle ごとに `CancellationToken::new()` を作る。
  - facade（`src/embedding.rs` の `Engine::run`・`run_audited`）の経路。実行の前に request が所有する token を `reset_budget` で据えており、この不具合は無い。今のまま変えない。
  - terminal の handle の active slot の解放（fix-terminal-release-slot、[issue #362](https://github.com/kamonabe1927/Tsumugi/issues/362)）・pause した handle の run-turn の登録（fix-pause-run-turn-remove、[issue #361](https://github.com/kamonabe1927/Tsumugi/issues/361)）・同期入口の `ConcurrentRunRequiresPolling`（fix-sync-run-concurrent-handle）。同じ scheduler/handle の `Drop` の近くに触れるが、admission slot・run-turn・同期入口の別の仕組みで、[開発ループ手順書](loop-runbook.md) §14.1 の「触る仕組みは 1 つまで」に合わせて別のスライスにする（このスライスは handle の cancellation token の持ち方 1 つ）。
  - scheduler の handle 経路で budget の counters・config を execution ごとに据え直すこと。token 以外の ledger の持ち方はこのスライスでは変えない。
  - drop の監査（orphan-audit queue・`AuditUnavailable`。§9.1）。今の `Drop` のコメントのとおり Phase 6 の範囲で、このスライスでは触らない。
  - VM。scheduler の handle 経路は tree evaluator（`ExecutionContext` の評価器）だけで実行し、VM はこの経路に無い（逸脱一覧・未実装範囲の「VM の式レベル continuation」）。言語の挙動は変わらない。
- **課金の変化:** なし。token の差し替えは semantic work をせず、fuel・heap・I/O の課金は変わらない。`fuel_accounting_revision`・`heap_accounting_revision`・`language_revision` は変えない。
- **着手順（`order`）:** [開発ループ手順書](loop-runbook.md) §8 の「不具合の報告」の既定は「今ある `ready` より前」だが、この設計の時点で `ready` の最小は 35（fix-heap-charge-audit-notify）で、0〜34 は done を含めてすべて使われていた。`tests/slices_contract.rs` が `order` の重複を弾くので、先例（PR #368・#381・#388 の Q1=A、PR #403・#408・#410・#412・#416・#419）と同じく、設計 PR では仮にすべてのスライスより後（105）に置き、マージ後に PM が `order` の付け直しだけの状態整理 PR で 35 より前へ移す。105 は仮の値である。
- **想定の変更規模:** `src/` は 15〜50 行程度（`src/engine.rs` の `new_handle` での token の据え付けと doc・`Drop` のコメント、`src/eval.rs`・`src/budget.rs` の token だけを差し替える入口と doc）。テストは `tests/scheduler_api.rs`（または `tests/engine_api.rs`）に 150〜300 行（issue #363 の再現と、drop・cancel・waker の往復）。触る仕組みは「handle の cancellation token の持ち方」1 つ。受入基準は 4 項目。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **受入基準:**
  - **HCT-AT-01（issue #363 の再現で同じ context の次の execution が完了する）:** `limits(2, 0)` の `Engine` で `let a = 1` を compile し、context `ctx` で `create_execution` した handle を poll せずに drop したあと、同じ `ctx` の `engine.execute` は 2 回とも `Ok(Completed)` を返し、同じ `ctx` で `create_execution` した handle は poll で `Completed` の terminal に達する。`Linked`（`start` のあと poll せず）・`Yielded(SliceFuelExhausted)`（`while` の script を `PollSlice { max_fuel: 16 }` で 1 回 poll）・`Paused` の handle を drop した場合も同じく、同じ context の次の execution が `Completed` に達する。確かめ方: 統合テスト。
  - **HCT-AT-02（前の execution の token は次の execution を止めない）:** 同じ context で h1 の `cancellation_token()` の clone t1 を取り、h1 を `Completed` まで poll して drop したあとに `t1.cancel()` を呼んでも、同じ context の次の execution h2 は `Completed` に達する。h1 を t1 の cancel で `Cancelled` にしたあと（t1 は cancel 済み）も、同じ context の h2 は `Completed` に達し、h2 の `cancellation_token()` の t2 は `is_cancelled() == false` で始まり、`t2.cancel()` は `true` を返す。h2 の作成のあとに t1 を cancel しても h2 は止まらず、t2 を cancel すると h2 は次の poll で `Cancelled` になる。確かめ方: 統合テスト。
  - **HCT-AT-03（token は作成時点から execution に固定される）:** `create_execution` 直後（`Created`）に取った token の clone を最初の poll の前に cancel すると、最初の poll で `Cancelled` の terminal になる（`cancel_before_poll_reaches_cancelled_terminal` と同じ）。同じ handle から `Created`・poll 後の `Yielded`・terminal で取った clone はどれも同じ token で、どれを cancel しても他の clone の `is_cancelled()` が `true` になる。h1 で `set_waker` した waker は、h1 の drop のあと同じ context で作った h2 の token の cancel では鳴らない（h2 で `set_waker` した waker だけが鳴る）。確かめ方: 統合テスト（waker は呼び出し回数を数える fake）。
  - **HCT-AT-04（ほかの cancel・drop の経路は変わらない）:** 非 terminal の drop は今と同じくその execution の token を cancel し（drop 前に取った clone の `is_cancelled()` が `true`）、pending host call の ticket を cancel し、language-state を execution 開始時点へ rollback する。terminal 後の cancel は outcome を変えない。`Backpressure` のときは handle を作らず context を変えない。`tests/engine_api.rs` の `cancel_before_poll_reaches_cancelled_terminal`・`cancel_across_yield_reaches_cancelled_terminal`・`cancel_after_completion_does_not_change_outcome`・`cancel_during_pause_then_resume_reaches_cancelled`・`cancel_token_is_idempotent_across_clones`・`set_waker_registers_on_cancellation_token`・`nonterminal_drop_cancels_and_rolls_back_without_blocking`・`cancel_from_each_nonterminal_state_single_terminal`・`host_response_vs_cancel_linearization`・`admission_full_create_returns_no_handle_no_context_change`、`tests/scheduler_api.rs` の `cancel_from_another_thread_smoke`・`cancel_works_while_host_waiting_and_foreign_clock_rejected`・`prt_at_04_cancel_and_drop_while_paused_leave_no_stale_run_turn_entry`、facade の request token の cancel のテスト（`tests/sync_run_host_call.rs` の `cancel_during_wait_ends_before_deadline_and_rolls_back`、`tests/audit_core.rs` の `with_sink_pre_cancel_has_started_and_cancelled_terminal`）が変更なしで通る。確かめ方: 既存のテストと `cargo test`。期待値を変えたテストがあれば PR 本文に列挙する。

### fix-fs-builtin-host-call-charge 実装スライス（filesystem builtin のすべてを host call として回数・byte を課金する）

[issue #364](https://github.com/kamonabe1927/Tsumugi/issues/364) から作ったスライス（不具合の修正、`slices.toml` の `fix-fs-builtin-host-call-charge`）。issue の仕分けで「受け入れ」とした。直し方は §2 の用語（host call は「capability境界を越える … filesystem … 等の呼出し」）と §6.1（任意 host call は capability 判定の前に `host_calls += 1`、request を `host_request_bytes`、response を `host_response_bytes`、双方を `host_call_bytes` へ commit。capability 拒否でも count と request bytes を課金し、response bytes は 0）で決まり、目標の章は変えない。filesystem builtin ごとの request/response の byte の数え方（下の「byte の数え方」）は、§6.1 が「serialize形式は[Capability仕様](capability-model.md)で操作ごとに固定する」とするのに対して Capability 仕様が filesystem の操作ごとの形式を定めていないため、設計 PR の判断の候補 Q1 に出し、判断役が A を選択した（PR #425、Q1=A）。

- **現状の不具合:** 冒頭の逸脱一覧の filesystem builtin の host call の行のとおり。tree（`src/builtin.rs` の `apply_pure_core_builtin`）と VM（`src/vm.rs` の `exec_builtin`）は、`builtin_core::is_host_call_builtin`（`src/builtin_core.rs`）が真のときだけ `charge_host_call_request`・`charge_host_response_bytes` を呼ぶ。この述語は `read_file` / `read_lines` / `write_file` / `append_file` の 4 つだけを真にするので、`is_filesystem_builtin` に含まれる残りの 10 個（`path_exists` / `is_file` / `is_dir` / `file_size` / `list_dir` / `mkdir` / `remove` / `remove_dir` / `remove_tree` / `rename`）は capability 判定と adapter の呼び出しを通るのに `host_calls` を数えず、`max_host_calls`（既定 10,000）を素通りする。issue #364 の再現: `--fs-root d=./d --fs-op d=metadata,read` で `path_exists("@d/x")` を 20,000 回呼ぶ loop は `done 20000` まで進み、同じ loop で `read_file` を `try` で呼ぶと 10,001 回目で「host call の呼び出し回数が上限を超えました」で止まる。述語の doc の「path 判定・env・clock 等その他の host 境界 builtin の課金は Phase 2 の capability / host function 配線で扱う」は、filesystem builtin の C10 の capability 配線のあとも課金に引き継がれていない。
- **実装範囲:**
  - 課金の対象を `is_filesystem_builtin` の 14 個すべてにする。tree の `apply_pure_core_builtin` と VM の `exec_builtin` で、14 個のどれでも `dispatch_fs` の前（capability 判定・パスの形式検査・adapter の呼び出しより前）に `charge_host_call_request` で count と request bytes を課金し、結果が `Ok` のときだけ `charge_host_response_bytes` で response bytes を課金する。課金の位置と順序は今の 4 つと同じにする（tree と VM で同じ論理位置）。
  - **byte の数え方（判断役が選択（PR #425）、Q1=A）:** 今の 4 つの規則（path 引数の byte は request に含めない。返り値の `Bool` は payload ではない）をそのまま 10 個へ当てはめる。request bytes は 10 個とも 0（`write_file` / `append_file` の書き込み内容に当たる payload が無い）。response bytes は `list_dir` だけが返した名前の UTF-8 byte 長の合計（`read_lines` の各行の合計と同じ形）で、`path_exists` / `is_file` / `is_dir` / `mkdir` / `remove` / `remove_dir` / `remove_tree` / `rename` の `Bool` と `file_size` の `Int` は 0。`host_call_request_bytes`・`host_call_response_bytes` をこの規則に合わせる。理由: 10 個すべての回数が `max_host_calls` に入り、host から受け取る量が呼び出しごとに変わる唯一の操作である `list_dir` の名前が `host_response_bytes`・`host_call_bytes` の予算に入る（[マニフェスト](manifesto.md)原則 3、§6.1 の「response を `host_response_bytes` へ」）。path 引数は script 側の文字列で、fuel・heap・`max_single_string_bytes` と呼び出し回数で既に有限なので、request に数えなくても予算の外へ出る量は生じない。現行の決定（REV-015 Slice 2 の「path は request に含めない」「`Bool` は payload ではない」）をそのまま延ばし、14 個が 1 つの規則で揃い、既存の 4 つの観測値と境界を変えない（原則 5・原則 8）。採らなかった案: B（14 個すべてで path の byte を request に数える）は、既存の 4 つの request bytes と `TSUMUGI_MAX_HOST_REQUEST_BYTES`・`TSUMUGI_MAX_HOST_CALL_BYTES` の境界、監査の `BudgetCharged` の量まで変え、issue #364 の範囲と「触る仕組みは 1 つ」を超える。path を request payload とするかは、Capability 仕様で filesystem の操作ごとの形式を定めるときに 14 個まとめて決める。C（回数だけを数え byte は 0）は、`list_dir` が host から受け取る名前の量が予算に入らず原則 3 と §6.1 に反しうるので選ばない。
  - 監査の host-call triple（`HostCallStarted` → `CapabilityDecision` → `HostCallFinished`）と、その前の `BudgetCharged` の flush（`flush_charges_into_audit_events`）は、今の 4 つだけに出す形を変えない。tree の `apply_pure_core_builtin` で「課金するか」と「triple を出すか」を別の述語に分ける（名前と形は実装に任せる）。triple を 10 個へ広げるのは [決定性・実行時監査仕様](determinism-and-audit.md) の逸脱一覧の行（fs builtin のうち 4 つだけが triple を出す）の延期先 `audit-fs-builtin-scope` の範囲である。
  - `is_host_call_builtin` の doc（課金対象を 4 つに限る理由の記述）と、課金の位置のコメント（`src/builtin.rs`・`src/vm.rs` の「read 系は request 0 byte」など）を、14 個すべてを host call として課金し、triple は 4 つだけに出すことが分かる記述に直す。述語を改名・分割したら、[決定性・実行時監査仕様](determinism-and-audit.md) の逸脱一覧の該当行（`src/builtin_core.rs::is_host_call_builtin` を triple の述語として挙げる）と [設計](design.md) の構成図の関数名を、実装の名前に合わせる（行の内容は変えない）。
  - done にする実装 PR で、本書の逸脱一覧の filesystem builtin の行を削除する。
- **範囲外:**
  - 登録 host function（同期・cooperative）の呼び出しの host-call 回数と byte の課金（本書の逸脱一覧の登録 host function の行、loop:drift #420 D-108。issue #364 の本文の補足）。課金の位置が `src/eval.rs` の `apply_host_call`・`start_cooperative_call` で、filesystem builtin の課金とは別の仕組みなので、[開発ループ手順書](loop-runbook.md) §14.1 の「触る仕組みは 1 つまで」に合わせて別のスライス `fix-host-function-call-charge`（todo）にする。
  - `env`・`now`・`exit` の host call の課金（本書の逸脱一覧の Context builtin の行）。tree の `eval_builtin` の Context の arm と VM の Context builtin の arm で、filesystem builtin の PureCore の課金とは別の位置なので、このスライスでは触らない。
  - path 引数の byte を request bytes に数えるかどうか（Q1 の B。判断役が選ばなかった）。今の 4 つと揃えて数えない。
  - `list_dir` の結果を作り切ってから response bytes を課金する順序（有限の上限 N で N+1 byte を溜める前に止める規定。[Capability Model仕様](capability-model.md) の逸脱一覧の byte 上限 N の行と同じ種類）。今の `read_file` / `read_lines` と同じ順のまま変えない。
  - fuel・heap の課金、capability 判定・パスの形式検査の順序、filesystem builtin の結果の値とエラー。
- **課金の変化:** 10 個の filesystem builtin の 1 回の呼び出しごとに `host_calls` が 1 増え、`list_dir` の成功では `host_response_bytes`・`host_call_bytes` が名前の byte 長の合計だけ増える。`TSUMUGI_MAX_HOST_CALLS`（`max_host_calls`）・`TSUMUGI_MAX_HOST_RESPONSE_BYTES`・`TSUMUGI_MAX_HOST_CALL_BYTES` の境界がこの 10 個の呼び出しを含めて数えられ、上限を超えると今の 4 つと同じ catch 不能の予算超過（「host call の呼び出し回数が上限を超えました」など）で止まる。tree の `BudgetCharged` 監査 event にこれらの課金が現れる（triple は出ない）。fuel・heap は変わらない。I/O の会計は `fuel_accounting_revision`・`heap_accounting_revision` の対象でないので、どちらの版も変えない。`language_revision` も変えない。
- **着手順（`order`）:** [開発ループ手順書](loop-runbook.md) §8 の「不具合の報告」の既定は「今ある `ready` より前」だが、この設計の時点で `ready` の最小は 35（fix-heap-charge-audit-notify）で、0〜34 は done を含めてすべて使われていた。`tests/slices_contract.rs` が `order` の重複を弾くので、先例（PR #368・#381・#388 の Q1=A、PR #403・#408・#410・#412・#416・#419・#423）と同じく、設計 PR では仮にすべてのスライスより後（106）に置き、マージ後に PM が `order` の付け直しだけの状態整理 PR で 35 より前へ移す。106 は仮の値である。範囲外にした `fix-host-function-call-charge`（todo）は 107 に置いた。
- **想定の変更規模:** `src/` は 20〜60 行程度（`src/builtin_core.rs` の課金の述語と `host_call_response_bytes` の `list_dir`、`src/builtin.rs` の課金と triple の述語の分離、`src/vm.rs` の課金の述語、doc とコメント）。テストは `tests/integration.rs`（または新しい `tests/fs_builtin_host_call_charge.rs`）に 150〜300 行。触る仕組みは「filesystem builtin の host-call 課金」1 つ。受入基準は 5 項目。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **受入基準:**
  - **FHC-AT-01（issue #364 の再現が上限で止まる）:** `--fs-root d=./d --fs-op d=metadata,read` で `path_exists("@d/x")` を 20,000 回呼ぶ loop（issue #364 の script）は、tree・VM とも 10,001 回目の呼び出しで「host call の呼び出し回数が上限を超えました」で止まり、`done` を出力しない。同じ呼び出しを `try` / `catch` で囲んでも catch されない（今の `read_file` と同じ）。確かめ方: subprocess の統合テスト（`host_calls_limit_gates_filesystem_calls_in_both_engines` と同じ形）。上限は `TSUMUGI_MAX_HOST_CALLS` で小さくしてよい（N 回目は成功し N+1 回目で止まることを確かめる）。
  - **FHC-AT-02（10 個すべてが 1 回ずつ数えられる）:** `path_exists` / `is_file` / `is_dir` / `file_size` / `list_dir` / `mkdir` / `remove` / `remove_dir` / `remove_tree` / `rename` のそれぞれ 1 回の呼び出しで、実行後の `BudgetUsage` の `host_calls` が 1 増える。成功・capability 拒否（grant 無し・操作の許可無し）・host error（存在しない path の `file_size` など）・パスの形式エラーのどれでも 1 増える。tree と VM で一致する。確かめ方: 埋め込み API の usage（`committed.host_calls`）を照合する統合テスト。
  - **FHC-AT-03（byte の数え方）:** Q1=A（判断役が選択（PR #425））のとおりに request/response bytes が課金される。`list_dir` の成功で `host_response_bytes` と `host_call_bytes` が返した名前の UTF-8 byte 長の合計だけ増え、拒否・error では 0 で、`list_dir` の request bytes は 0。他の 9 個は request・response とも 0（`host_request_bytes`・`host_response_bytes`・`host_call_bytes` が増えない）。`TSUMUGI_MAX_HOST_RESPONSE_BYTES` を名前の合計 − 1 にすると `list_dir` が「host call response の総バイト数が上限を超えました」で止まる（ちょうどなら成功する）。tree と VM で一致する。確かめ方: 統合テスト（usage の照合と subprocess の境界）。
  - **FHC-AT-04（課金は外部効果の前）:** `TSUMUGI_MAX_HOST_CALLS=N` で、N 回の host call のあとの `mkdir` / `rename` / `remove` は directory の作成・名前の変更・削除をせずに止まる（呼び出しの後で filesystem を確かめる）。tree と VM で一致する。確かめ方: subprocess の統合テスト。
  - **FHC-AT-05（監査と既存の 4 つは変わらない）:** 監査付きの実行で、10 個の filesystem builtin は host-call triple（`HostCallStarted`・`CapabilityDecision`・`HostCallFinished`）を出さず、`read_file` / `read_lines` / `write_file` / `append_file` の triple・request/response bytes・`BudgetCharged` の順序は変わらない。既存の `tests/integration.rs` の `host_calls_limit_gates_filesystem_calls_in_both_engines`、`tests/audit_hostcall.rs`、`tests/fs_write_content_budgeted_render.rs`、`tests/differential.rs` の host call の照合が変更なしで通る（10 個を含む script の usage の期待値を持つテストがあれば、上の課金の変化の分だけ直し、PR 本文に挙げる）。確かめ方: 既存のテストと、10 個を監査付きで呼んで triple が 0 件であることを確かめる統合テスト。

### fix-context-host-call-charge 実装スライス（`env` / `now` / `exit` と `input` を capability 判定の前に host call として数える）

> 状態: **実装済み**（設計は 2026-12-05、main `10c606b` で確かめた。以降の記述は設計時点の記録）。進捗は [`slices.toml`](slices.toml) の `fix-context-host-call-charge` を正とする。[needs-design issue #694](https://github.com/kamonabe1927/Tsumugi/issues/694)（audit-host-boundary-scope の実装 PR #693 の審査の疑い、2 件目）の判断 Q1=A・Q2=A で切り出した fix スライス。直し方は §2（clock・env・process の呼び出しは host call）と §6.1（任意の host call は capability 判定の前に `host_calls += 1`、`input` は dispatch 開始時に `input_calls += 1`、capability 拒否でも count と request bytes を課金し response bytes は 0）で決まり、目標の章は変えない。決定記録は小節の末尾。

設計時点（main `10c606b`）の事実（`charge_input`・`charge_output`・`charge_host_call_request` の呼び出しと `ChargeKind::HostCallAttempt` の箇所を `src/builtin.rs`・`src/vm.rs` で grep して突き合わせた）:

- `print`: tree（`src/builtin.rs` の `apply_print`）・VM（`src/vm.rs` の `OpCode::Print`）とも、host call attempt の直後、`resolve_print`（Stdout の authority の検査）の前に `charge_output` を払う。grant の有無によらず `output_calls`・`host_calls` を数える。§6.1 どおりで、このスライスでは変えない。
- `input`: tree（`src/builtin.rs` の `builtin_io` の `"input"` の腕）・VM（`src/vm.rs` の `exec_builtin` の `"input"` の腕）とも、`resolve_input`（Stdin の authority の検査と読み取り）が `Ok` を返した後にだけ `charge_input`（`InputCalls`・`HostCalls` の +1 と、受け取った payload の byte を 1 個の atomic reservation で払う。`src/budget.rs`）を払う。未 grant（`capability` error）と host error では `input_calls`・`host_calls` を数えない。
- `env`・`now`・`exit`: tree（`apply_env`・`builtin_io` の `"now"` の腕・`apply_exit`）・VM（`exec_builtin` の `"env"`・`"now"`・`"exit"` の腕）とも、host call attempt（fuel）だけを払い、grant の有無によらず `host_calls` を数えない（冒頭の逸脱一覧の `env`・`now`・`exit` の行）。
- 5 つの位置は tree と VM の各 5 箇所で、[決定性・実行時監査仕様](determinism-and-audit.md) の audit-host-boundary-scope の分割の小節が数えた `resolve_*` の呼び出し元と同じである。

- **実装範囲**（tree と VM の同じ論理位置に同じ変更を当てる）:
  - `env` / `now` / `exit`: host call attempt の課金（`ChargeKind::HostCallAttempt`）の直後（`env` は host call attempt と key の fuel（fuel-bulk-charge-b2 の `ceil(bytes / 64)`）の後）、`resolve_env` / `resolve_now` / `resolve_exit` の前（capability 判定の前）に、request bytes 0 の host call の request 側の課金（`charge_host_call_request(0, …)` と同じ量: `HostCalls` +1、`HostRequestBytes`・`HostCallBytes` +0、fuel +0）を払う。response bytes は払わない（判断 Q1=A の「byte は今の規則で request 0・response は `input` の成功だけ」）。`exit` は範囲外の code（`resolve_exit` が authority の検査より前に返す `argument` error）でも数える（課金は `resolve_exit` の前）。
  - `input`: 今の `charge_input` を 2 つに分ける。host call attempt の直後、`resolve_input` の前（capability 判定・stdin の読み取りの前）に count の側（`InputCalls` +1・`HostCalls` +1 を 1 個の atomic reservation）を払い、`resolve_input` が `Ok` を返した後に byte の側（fuel `ceil(payload_bytes / 64)`・`InputBytes`・`HostResponseBytes`・`HostCallBytes` +`payload_bytes`。EOF は 0）を払う。§6.1 の表（`input_calls` は dispatch 開始時、`input_bytes` は受け取った payload）と、filesystem builtin の request / response の分け方（fix-fs-builtin-host-call-charge）と同じ形になる。関数の名前と形（`BudgetLedger` に 2 つの関数を足すか、引数で分けるか）は実装に任せる。今の `charge_input` を呼ぶ箇所がほかにあれば同じ規則に合わせる。
  - 課金の順序は 5 つとも「host call attempt → count（`print` は `charge_output`）→ capability 判定と host 境界 → response の byte（`input` だけ）」にそろえる。`env` だけは「host call attempt → key の fuel → count → capability 判定」とする（key の fuel は fuel-bulk-charge-b2 が main に入れた位置「`HostCallAttempt` の後・authority の検査の前」のまま動かさず、count をその後に足す。判断 PR #695 の Q1=B）。引数の型・arity の検査（`env` の key が `Str` でない、`exit` の code が `Int` でない、arity の誤り）で止まる呼び出しは、今と同じく host call attempt の前に止まり、数えない。
  - 課金の位置のコメントと `charge_input` の doc（「count と bytes を同じ atomic reservation でまとめて課金する」）を、上の形が分かる記述に直す。
  - done にする実装 PR で、本書の逸脱一覧の `env`・`now`・`exit` の行を、下の範囲外の byte の行だけに直す。
- **範囲外**:
  - 監査の host-call triple（audit-host-boundary-scope。このスライスの後に入る。`depends_on`）。このスライスは監査の event の種類・順序を変えない（tree と VM の `BudgetCharged` に `HostCalls` などの課金が増えるのは、下の「課金の変化」）。
  - 登録 host function（同期・cooperative）の回数・byte の課金（本書の逸脱一覧の行。fix-host-function-call-charge、判断 Q3=A）。
  - `env` の返り値（host の snapshot の値）と `now` の返り値（`Int`）の byte を response bytes に数えるかどうか。判断 Q1=A のとおり今の規則（数えない）のままにする。§6.1 は serialize 形式を [Capability仕様](capability-model.md) が操作ごとに固定するとし、Capability 仕様は environment・clock の形式を定めていないので、逸脱一覧の行に残す（filesystem builtin の `Bool`・`Int` を payload としない規則と同じ扱い）。
  - fuel-bulk-charge-b2（done、PR #696）が足した `input` の結果の copy の fuel（その小節の判断 Q4 = A の「`charge_input` の直後」）。このスライスで `charge_input` を分けた後は、その位置を「`input` の byte の側の課金の直後」と読む（払う量・triple の内に置くことは変わらない）。
  - fuel-bulk-charge-b2（done、PR #696）が足した `env` の key の fuel（`ceil(bytes / 64)`）。払う量・位置（host call attempt の後・authority の検査の前）は変えず、count をその後に置く（判断 PR #695 の Q1=B）。
  - fuel・heap の課金、capability 判定の順序、5 つの結果の値とエラーの kind・message。
- **課金の変化**（tree と VM で同じ）: `env`・`now`（grant の有無によらず）と、`exit`（未 grant と範囲外の code。grant した `exit` は 1 回で終わる）、`input`（未 grant と host error）の呼び出しが `host_calls` に 1 ずつ数えられ、`max_host_calls`（既定 10,000、`TSUMUGI_MAX_HOST_CALLS`）を超えると catch 不能の `BudgetExceeded(HostCalls)`（「host call の呼び出し回数が上限を超えました」）で止まる。`input` は未 grant・host error でも `input_calls` を数え、同時に超えるときは §7.2 の優先順位で `InputCalls` が primary になる。grant した `input` で byte の側が上限を超えたときは、count の側を払った後に止まる（今は count も払わずに止まる）。`env` は key の fuel を count の前に払うので、key の fuel で `total_fuel` が尽きるときは `host_calls` を数えずに `BudgetExceeded(Fuel)` で止まり、key の fuel と `max_host_calls` が同時に尽きる呼び出しも `BudgetExceeded(Fuel)` になる（§7.2 の優先順位と、filesystem builtin の request の側の path の fuel と同じ結果）。tree と VM の `BudgetCharged` 監査 event にこれらの課金が現れる。fuel・heap は変わらない。I/O の会計は `fuel_accounting_revision`・`heap_accounting_revision` の対象でないので、どちらの版も変えない。`language_revision` も変えない（fix-fs-builtin-host-call-charge と同じ）。
- **着手順（`order`）**: 判断 Q2=A のとおり audit-host-boundary-scope より前の 66 に置き、audit-host-boundary-scope の `depends_on` に足した。66 より前に空きが無いので、`order` が 66 以上の `todo` / `ready` を相対順を保って、done の番号を避けて後ろへ付け直した（done の `order` は変えない。[開発ループ手順書](loop-runbook.md) §8 の付け直しの規則。対応は `slices.toml` のコメントと設計 PR の本文）。
- **想定の変更規模**: `src/` 約 30〜80 行（`src/budget.rs` の `charge_input` の分割 約 20〜40 行、`src/builtin.rs` と `src/vm.rs` の 4 箇所（`input`・`env`・`now`・`exit`）の課金 各 約 5〜10 行、doc とコメント）。テストは新しい `tests/context_host_call_charge.rs`（または `tests/integration.rs`）に 150〜300 行と `tests/vm_parity.rs` のケース。tree と VM に同じ変更を当てるので触る仕組みは「context builtin の host-call 回数の課金」1 つと数え、上限は [開発ループ手順書](loop-runbook.md) §14.1 の 2 倍（2000 行）。受入基準 5。
- **触る trust boundary と脅威**: B2（capability dispatcher）。課金は capability 判定の前に足すだけで、認可の判定と順序は変えない（既存の CAP-AT-05〜08）。[脅威モデル](threat-model.md) TM-005（host call の連打）と TM-016（`try` / `catch` で拒否を捕捉して繰り返す）に当たる形（未 grant の `env`・`now`・`exit`・`input` を `try` / `catch` で囲んで fuel だけを上限に繰り返す）を、`max_host_calls` が 5 つの呼び出しすべてを含めて数えることで止める。受入は CHC-AT-01・02・04（予算超過は catch 不能）。
- **受入基準**:
  - **CHC-AT-01（未 grant の呼び出しが上限で止まる）**: どの authority も grant しない実行で、関数本体の中とトップレベルのそれぞれで、`try` / `catch` で囲んだ `now()`・`env("K")`・`input()`・`exit(0)` を `max_host_calls` を超える回数まわす script は、上限を N にしたとき N 回目までは catch でき、N+1 回目の呼び出しで catch 不能の予算超過で止まる（`max_host_calls` だけを N にすれば 4 つとも `HostCalls`。`input` は `max_input_calls` も N にすると §7.2 の優先順位で `InputCalls`）。範囲外の code の `exit(256)` も 1 回ずつ数えられる。tree と VM で一致する。確かめ方: 埋め込み API（`BudgetConfig` の `max_host_calls` を小さくする）の統合テスト。
  - **CHC-AT-02（grant した呼び出しも数えられる）**: Environment・Clock を grant した実行で `env("K")`・`now()` を 1 回呼ぶごとに `BudgetUsage` の `host_calls` が 1 増え、`host_request_bytes`・`host_response_bytes`・`host_call_bytes` は増えない。上限 N を超える回数をまわすと N+1 回目で `BudgetExceeded(HostCalls)` で止まる。tree と VM で一致する。確かめ方: 埋め込み API の usage（`committed.host_calls` など）を照合する統合テスト。
  - **CHC-AT-03（`input` の count と byte）**: Stdin を grant した実行で、`input` 1 回ごとに `input_calls`・`host_calls` が 1 増え、`input_bytes`・`host_response_bytes`・`host_call_bytes` が読んだ行の byte 長だけ増える（EOF は 0）。未 grant と失敗を返す Input adapter では `input_calls`・`host_calls` が 1 増え、byte は増えない。`max_input_bytes` を読む行の長さ − 1 にした実行は、count を払った後に `BudgetExceeded(InputBytes)` で止まる（`input_calls` が 1 増えている）。tree と VM で一致する。確かめ方: 埋め込み API の統合テスト。
  - **CHC-AT-04（課金は host 境界の前）**: `max_host_calls` を使い切った後の `input()` は stdin から読まず（Input adapter の呼び出しが 0 回）、`exit(3)` は `Exited` にならずに予算超過で止まる。tree と VM で一致する。確かめ方: 呼び出し回数を数えるテスト用 adapter を使う統合テスト。
  - **CHC-AT-05（差分テストと既存の挙動）**: `tests/vm_parity.rs` に、5 つを grant あり・なしで繰り返して `max_host_calls` に届くケースを足し、tree と VM の結果・usage が一致して既知の差分一覧（`KNOWN_DIFFS`）が増えない。`print` の課金、filesystem builtin の課金（`tests/fs_builtin_host_call_charge.rs`）、既存の `tests/integration.rs` の `host_calls_limit_gates_filesystem_calls_in_both_engines` は変更なしで通る。`env`・`now`・`input` を含む script の usage や `BudgetCharged` の期待を持つ既存のテストは、上の課金の変化の分だけ直し、PR 本文に挙げる。確かめ方: `tests/vm_parity.rs` と既存のテスト。
- **決定記録（判断役が選択（issue #694）。Q1=A・Q2=A・Q3=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/issues/694#issuecomment-7444293317 、決定 https://github.com/kamonabe1927/Tsumugi/issues/694#issuecomment-7444317611 。3 つの Q の全文は [決定性・実行時監査仕様](determinism-and-audit.md) の audit-host-boundary-scope の小節の「審査の疑いによる設計し直し（needs-design issue #694）」に置き、ここには本スライスに関わる部分だけを書く。
  - **Q1 = A**: `print` / `input` / `env` / `now` / `exit` の 5 つすべてを capability 判定の前に `max_host_calls` へ数える（`print` は今のまま。`env`・`now`・`exit` と、未 grant・host error の `input` を足す）。byte は今の規則で request 0、response は `input` の成功だけ。理由: 審査の疑いの根は、監査の buffer の伸びを抑える host が決めた予算が 5 つの呼び出しに無いことで、fs の Deny と同じ形（`max_host_calls` で `BudgetExceeded(HostCalls)`）にそろえる（[マニフェスト](manifesto.md)原則 1・3・9）。§6.1 の目標のとおりで、目標の章は変えない。採らなかった案（B: 監査の予算で buffer を有界にする、C: triple を数えられる呼び出しだけに絞る、D: 関数本体の中でも soft limit を効かせる、E・F）は issue #694 の決定のとおり。
  - **Q2 = A**: 数える変更を audit-host-boundary-scope から切り出し、先に入れる本スライス（spec は本書、`order` は audit-host-boundary-scope より前）にする。理由: 課金の変更（script から見える。止まる実行が増える）と監査の event の追加は別の仕組みで、別の PR・別の審査にすれば単独で検証・取り消しできる（原則 8・9、[開発ループ手順書](loop-runbook.md) §14.1）。先に入れるので、triple が入る時点で「triple を出す host call は、その前に `max_host_calls` に数えられている」がすでに main で成り立つ。採らなかった案: B（audit-host-boundary-scope の範囲に足す）は、課金と監査を 1 つの審査に載せ、その小節の範囲外「課金…は変えない」を書き換える。
  - **Q3 = A**: 登録 host function は本スライスに入れない（fix-host-function-call-charge。上の範囲外）。
- **決定記録（判断役が選択（PR #695）。Q1=B）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/695#issuecomment-7447941972 （レビューの「選択肢あり 2」）、決定 https://github.com/kamonabe1927/Tsumugi/pull/695#issuecomment-7447958561 。
  - **Q1 = B**: `env` の課金は「host call attempt → key の fuel（`ceil(bytes / 64)`）→ count（`HostCalls` +1）→ capability 判定」の順にする（上の実装範囲・順序の行・範囲外・課金の変化に反映）。理由: §7.2 は同時に超えるとき `Fuel` を `HostCalls` より先に primary にし、filesystem builtin の request の側は path の fuel と `HostCalls` +1 を 1 個の atomic reservation で払う（両方尽きれば `Fuel`、fuel だけ足りなければ `host_calls` を数えない）。`env` の key は fs の path と同じ host へ渡す payload の fuel で、B はこの観測結果を fs とそろえる。§6.1 の「request payload を作る fuel は count の前、fuel で止まれば count を課金しない」とも同じ向きで、#696 が入れた key の fuel の位置を動かさず count を足すだけで済む（[マニフェスト](manifesto.md)原則 5・8・9）。採らなかった案: A（attempt → count → key の fuel → capability）は「直後」の文言と 5 つの並びはそろうが、fs・§7.2 と観測結果（error の resource、止まったときの `host_calls`）が逆になり、#696 で入った位置を動かす変更も増える。

### fix-handle-execution-rollback 実装スライス（scheduler の handle 経路の失敗の terminal で language-state を execution 開始時点へ rollback する）

[issue #431](https://github.com/kamonabe1927/Tsumugi/issues/431) から作ったスライス（不具合の修正、`slices.toml` の `fix-handle-execution-rollback`）。issue の仕分けで「受け入れ」とした。issue #431 は [issue #427](https://github.com/kamonabe1927/Tsumugi/issues/427)（実装 PR #426 の審査の疑いで fix-handle-execution-cancel-token を `blocked` にした）の進め方を A（先に handle の rollback を直す fix スライスを設計し、その done を fix-handle-execution-cancel-token の `depends_on` にしてから `blocked` を解く）に決めたものである。直し方は §9.1（「非terminal handleのdropは … language-stateをrollbackし」）、§9.2（`Terminal` は「context commit/rollback後の状態」だけを公開する）、§10（AUD-024。未捕捉`RuntimeError`・budget/deadline・cancel・internal failure は execution 開始時点まで全 language-state を rollback し、`Completed` と `Exited` だけが commit する。yield と pause は transaction 境界ではない）で決まり、目標の章は変えない。

- **現状の不具合:** 冒頭の逸脱一覧の「handle 経路の失敗の terminal が language-state を rollback しない」行のとおり。`Engine::new_handle`（`src/engine.rs`）は handle を `transactional: false` で作り、`true` にするのは `execute_repl_submission` だけである。`begin_execution`（`src/eval.rs`）は `transactional` のときだけ submission journal（`Env::begin_submission`）を張り、`finalize_session` は `session.transactional` のときだけ `rollback_submission` を呼ぶ。そのため `create_execution`・`start`・同期の `execute` の handle が未捕捉の RuntimeError（予算超過を含む）・`Cancelled`・`DeadlineExceeded` の terminal に達したときも、非 terminal の handle を drop したとき（`Drop` → `abort_session` → `finalize_session(false)`）も、途中まで実行した binding の追加・代入・List/Dict の mutation・captured cell の書き換えが context に残る（import の解決マーカーは今も `forget` で巻き戻す）。例: 同じ context で `let a = 1` を `execute` したあと、`a = 10\nlet b = 2\nnope` を `execute` すると `Err`（未定義の `nope`）が返るが、context の `a` は 10、`b` は 2 のまま残る。cancel・drop のあとは context の token が cancel 済みのまま残る（逸脱一覧の cancellation token の行）ので今は次の execution から途中の状態は読めないが、fix-handle-execution-cancel-token が token を execution ごとにすると読めるようになる（#426 の審査の疑い 1）。`tests/engine_api.rs` の `nonterminal_drop_cancels_and_rolls_back_without_blocking` は名前に反して token の cancel しか確かめていない。
- **実装範囲:**
  - `create_execution`・`start`（`new_handle`）が作るすべての handle で、初回 poll の `begin_execution` に `transactional = true` を渡し、execution 開始時点で submission journal を張る。これで §10 の commit / rollback が handle 経路のすべての terminal に効く: `Completed` と `exit` の `ProcessExit`（今の `run_slice` の `is_exit`）は commit、それ以外の terminal（未捕捉の RuntimeError・予算超過・`Cancelled`・`DeadlineExceeded`・poll index の枯渇など）と非 terminal の drop は、今ある `finalize_session(false)`・`abort_session` の経路で rollback する。journal は yield・pause・host 待ちを跨いで保持する（今の `run_slice` の yield 分岐のとおり。§10 規則 7）。
  - terminal の outcome の分類は変えない。今の `transactional` は「rollback する」と「Link の失敗を `RuntimeError` にする（REPL の約束）」の 2 つを兼ねているので、後者を `execute_repl_submission` だけに残す（例: handle の field を 2 つに分ける。形と名前は実装に任せる）。`create_execution`・`start`・`execute` の Link の失敗は今と同じく `LinkError`（`begin_execution` が `RunPhase::Run` で返す深度の失敗は `RuntimeError`）、`execute_repl_submission` は今と同じく `RuntimeError` にする。Link の失敗では今と同じく journal を破棄または rollback し、language-state を変えない（§10 規則 5）。
  - 同期の `execute` の戻り値の約束（`Ok(Completed)` / `Err(TsumugiError)`）と `drive_to_outcome` の写し方は変えない。`Err` を返した execution の language-state が execution 開始時点へ戻ることだけが変わる。`execute` の doc に、失敗したときは context の language-state を開始時点へ戻す（§10）ことを書く。
  - `new_handle`・`ExecutionHandle` の `transactional` field・`Drop`・`execute`・`execute_repl_submission` の doc とコメント、`RunSession.transactional` の doc（「REPL transaction 経路か」）を、handle 経路のすべての execution が transaction であることが分かる記述に直す。
  - done にする実装 PR で、本書の逸脱一覧の「handle 経路の失敗の terminal が language-state を rollback しない」行を削除する。
- **範囲外:**
  - cancellation token を execution ごとに作ること（fix-handle-execution-cancel-token、issue #363）。このスライスのあとに入れ、その `depends_on` にこのスライスを置く（issue #431）。このスライスの間は、cancel・drop のあと同じ context の次の execution が今と同じく `Cancelled` で止まる（途中の状態は rollback 済みで、漏れない）。
  - facade（`src/embedding.rs` の `Engine::run`・`run_audited`）の経路。`begin_execution_for` が `transactional = true` で始めており、この不具合は無い。今のまま変えない。
  - REPL（`execute_repl_submission`、`src/main.rs` の REPL）。今も transaction で、outcome の分類も変えない。`execute` と `execute_repl_submission` の観測できる違い（`drive_to_outcome` はどちらの失敗も `Err` へ写す）を整理して入口を 1 つにすることは公開 API の変更なので、このスライスでは触らない。
  - drop の監査（orphan-audit queue・`AuditUnavailable`・`context_committed`。§9.1・[決定性・実行時監査仕様](determinism-and-audit.md)）。scheduler の `Engine` は監査 sink を持たない（同書の逸脱一覧の B-1）。
  - admission slot・run-turn・同期入口の `ConcurrentRunRequiresPolling`（fix-terminal-release-slot・fix-pause-run-turn-remove・fix-sync-run-concurrent-handle）。同じ handle に触れるが別の仕組みで、[開発ループ手順書](loop-runbook.md) §14.1 に合わせて別のスライスにする（このスライスは handle 経路の transaction の張り方 1 つ）。
  - context 全体の deep clone や journal の形の変更。今の submission journal（`src/env.rs` の `SubmissionJournal`）をそのまま使う（§10「context全体のdeep cloneを禁止する」）。
  - VM。scheduler の handle 経路は tree evaluator だけで実行し、VM はこの経路に無い（未実装範囲の「VM の式レベル continuation」）。VM の file/stdin・REPL の経路は変えない。
- **課金の変化:** handle 経路の execution で、§5.1 の rollback journal entry（1 件 48 byte。同じ binding・cell の 2 回目以降の変更は積まない）が live heap へ課金され、terminal（commit・rollback）で journal とともに解放される。§10 の「journal自身と旧valueの保持はheap budgetへ課金する」を、facade・REPL で今も課金している同じ規則のまま handle 経路にも当てはめるもので、規則は変えないので `heap_accounting_revision` は変えない。`max_live_heap_bytes` の境界に近い script は、handle 経路でも facade・REPL と同じく journal の分だけ早く heap の予算超過になりうる（`PollResult` の `usage` の live heap が journal の分だけ増える）。fuel・I/O は変わらない。`fuel_accounting_revision`・`language_revision` は変えない。
- **着手順（`order`）:** [開発ループ手順書](loop-runbook.md) §8 の「不具合の報告」の既定は「今ある `ready` より前」だが、この設計の時点で `ready` の最小は 35（fix-heap-charge-audit-notify）で、0〜34 は done を含めてすべて使われていた。`tests/slices_contract.rs` が `order` の重複を弾くので、先例（PR #368・#381・#388 の Q1=A、PR #403・#408・#410・#412・#416・#419・#423・#425）と同じく、設計 PR では仮にすべてのスライスより後（108）に置き、マージ後に PM が `order` の付け直しだけの状態整理 PR で 35 より前へ移す。108 は仮の値である。fix-handle-execution-cancel-token（`order` 105、`todo`）は `depends_on` でこのスライスの後に固定される。
- **想定の変更規模:** `src/` は 15〜50 行程度（`src/engine.rs` の `new_handle`・`drive_one_slice` の flag の分離と doc・`Drop` のコメント、`src/eval.rs` の `RunSession` の doc）。テストは `tests/engine_api.rs` と、cancel・drop のあとの binding を直接読む crate 内の単体テスト（`src/engine.rs` の `#[cfg(test)]`。`ExecutionContext` の評価器の `env` は crate 内から読める）に合わせて 200〜350 行。触る仕組みは「scheduler の handle 経路の transaction の張り方」1 つ。受入基準は 5 項目。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **受入基準:**
  - **HER-AT-01（同期 `execute` の未捕捉 error は rollback する）:** 同じ context で `let a = 1\nlet xs = [1]` を `engine.execute` で `Ok(Completed)` にしたあと、`a = 10\nlet b = 2\npush(xs, 2)\nnope` の `execute` は今と同じく `Err`（未定義の `nope`）を返し、その後の同じ context の `execute` で `a == 1`・`len(xs) == 1` が成り立ち、`b` の参照は未定義の `Err` になる。予算超過（fuel など。単体テストで context の budget を小さくする）で止まった execution も同じく rollback する。確かめ方: 統合テスト（`tests/engine_api.rs`）。値は後続の `execute` で確かめる（例: 条件が偽なら未定義の名前を参照して `Err` にする script）か、単体テストで評価器の binding を読む。
  - **HER-AT-02（yield を跨いだ handle の失敗の terminal は rollback する）:** `create_execution` と `start` の handle で、`let a = 1` を commit 済みの context に対し、`a = 10\nlet b = 2\nlet i = 0\nwhile i < 100\n  i = i + 1\nend\nnope` を `PollSlice { max_fuel: 16 }` で 2 回以上 `Yielded(SliceFuelExhausted)` を挟んで poll すると、`RuntimeError` の terminal のあと同じ context で `a == 1` が成り立ち `b`・`i` は未定義になる。同じ script の途中で token を cancel して `Cancelled` の terminal にした場合、注入 clock の deadline で `DeadlineExceeded` の terminal にした場合も、context の `a` は 1、`b`・`i` は未定義である。確かめ方: 統合テスト（`RuntimeError`）と、cancel・deadline のあとの binding を読む単体テスト（このスライスの間は token が cancel 済みのまま残るため）。
  - **HER-AT-03（非 terminal の drop は rollback する）:** HER-AT-02 と同じ script の handle を `Yielded(SliceFuelExhausted)`・`Paused`・`Yielded(HostCallPending)`（cooperative host function を呼ぶ script）のそれぞれで drop すると、drop 前に取った token の `is_cancelled()` が `true` になり（今と同じ）、context の `a` は 1、`b`・`i` は未定義である。`Created`・`Linked`・`Yielded(AdmissionQueued)` で drop した場合は context の language-state（binding）を変えない（token は今と同じく cancel される）。確かめ方: 単体テスト（評価器の binding を読む）。`nonterminal_drop_cancels_and_rolls_back_without_blocking` は名前どおり rollback も確かめる形にしてよい（単体テストへの参照をコメントに書くだけでもよい）。
  - **HER-AT-04（成功の terminal は commit し、outcome の分類は変わらない）:** handle 経路の `Completed`、`try` で catch したあとの `Completed`、`exit` の `ProcessExit` は、途中の binding・mutation を context に残す（§10 規則 1・2・5）。`create_execution` の handle で存在しない module を import する script は今と同じく `LinkError` の terminal になり、context を変えず、同じ module の解決マーカーを残さない。同じ script の `execute_repl_submission` は今と同じく `Err` を返す（内部の outcome は `RuntimeError`）。確かめ方: 統合テスト。
  - **HER-AT-05（既存の経路は変わらない）:** `tests/engine_api.rs`・`tests/scheduler_api.rs`・`tests/sync_run_host_call.rs`・`tests/audit_core.rs`・`tests/integration.rs`・`tests/differential.rs` の既存テストと REPL のテスト（`tests/cli_*`）が変更なしで通る。handle 経路の usage の live heap を完全一致で見るテストがあれば、上の課金の変化（journal entry）の分だけ期待値を直し、PR 本文に列挙する。確かめ方: 既存のテストと `cargo test`。

### legacy env の入口の実装記録（旧「§13 実装注記（2026-10-20）」）

この小節は、§13（目標の章）にあった実装注記を loop:drift #373 の D-73 (5) で移したものである（目標の章に実装状態・経緯を置かない。[ドキュメント運用ガイド](documentation-guide.md)「逸脱一覧の持ち方」）。2026-10-20 時点の記録で、現在の状態は冒頭の逸脱一覧を見る。

> legacy envの入口はCLI adapter（`src/main.rs`の`LegacyBudgetEnv`）だけに置いた。起動時に1回だけ
> process envを読み、tree/VMのfile・stdin・REPLの全経路で同じ上書きを適用する（tree/VMは
> `BudgetConfig::standard`、clockを持たないVM実行は`for_legacy(1_000_000, 1_000_000)`を土台にする）。
> 上書きが1つでも効くと、stderrへ1回
> 「警告: 環境変数 KEY[, KEY...] による実行予算の上書きは非推奨であり、将来のバージョンで削除されます」を出す。
> libraryは env を読まない: `BudgetConfig::from_legacy_env`を削除し、env非依存の
> `BudgetConfig::apply_legacy_overrides(lookup)`と`LEGACY_OVERRIDE_KEYS`へ置き換えた。
> `Evaluator::new` / `Vm::new` / `Vm::new_repl`（alpha facadeの`ExecutionContext::new`を含む）は
> §3.1既定の上限を使う。VMへ明示configを渡す`Vm::with_budget` / `Vm::new_repl_with_budget`を追加した。
> これにより、option B（最終形移行Slice 1）以降に残っていた「tree file/stdinだけがenvを無視する」
> tree/VM差を解消した。削除予定versionは、最初のreleaseを切る時点で決める（未決）。executionごとに新しい`BudgetUsage`を作る。REPLの各入力は1 executionとし、contextだけを引き継ぐ。

移すときに、旧注記の「`ExecutionContext::reset_step_budget()`は削除し」を事実に合わせて外した（loop:drift #373 の D-71）。2026-10-20 に削除されていたのは facade の `embedding::ExecutionContext` の側だけで、scheduler 側の `ExecutionContext`（`src/engine.rs`、crate root から公開）には fuel だけを戻す `reset_step_budget()` が残っている。§13 の目標（execution ごとに新しい `BudgetUsage`）に合わせ、残っているメソッドを削除する fix スライス fix-scheduler-context-reset-step-budget を足し、それまでの差は逸脱一覧に載せた。判断役が選択（issue #373 の D-71、Q1=A）。理由: 呼び出し元が無く、同じ ledger の fuel だけを手で戻す公開 API が残ると「どの予算で実行したか」の説明が 2 通りになる。alpha では組み込み API の後方互換を目標にしない（マニフェスト「目指さないもの」）ので、削除で守る相手もいない。採らなかった案 B（メソッドを残し逸脱として載せるだけ）は、§13 の目標を変えない限り解消のスライスがいずれ要り、目標と食い違う公開 API を残す期間が延びるだけになる。

### §1 にあった実装状況の記録（2026-11-01 時点）

この小節は、§1（目標の章）の段落にあった各スライスの実装状況を loop:drift #373 の D-73 (1) で移したものである（目標の章に実装状態を置かない。[ドキュメント運用ガイド](documentation-guide.md)「逸脱一覧の持ち方」）。2026-11-01 時点の記録で、現在の状態は冒頭の逸脱一覧と [`slices.toml`](slices.toml) を見る。

> 第14節 Slice 1（budget型・legacy adapter・共有BudgetLedger）は `src/budget.rs` に実装済みで、Slice 2 のうち string accounting サブスライス（per-item `SingleStringBytes`・cumulative `StringAllocations`/`StringBytes` の課金を共有 builtin handler へ tree/VM 共通で配線し、さらに string リテラル・`+` 連結・f-string の生成点でも `track_result` で課金）と source / import accounting サブスライス（per-item `SingleSourceBytes`・cumulative `SourceCount`/`SourceBytes`・`ImportCount`/`ImportBytes` を Link フェーズで root と import へ tree/VM 共通で課金）、heap accounting 基盤サブスライス（`AllocationId`・`AllocationLedger`・§5.1 論理サイズ関数・`HeapBytes` reserve/超過写像）、collection（`List`/`Dict`）の per-drop release サブスライス（`Rc<Tracked<T>>` で生成時に課金し最後の参照 drop で release、COW は delta 課金、tree/VM 両対応）、および String body の per-drop release サブスライス（PR-b、`Value::Str` を `Rc<Tracked<String>>` 化し、builtin 結果を dispatch 境界の `track_result` で live heap 課金・最後の参照 drop で release）、cell と tree/VM 関数 instance の per-drop release サブスライス（PR-c、cell 生成点で captured cell を課金し `Value::Fn`/`VmFn` の header token で function instance header を課金、drop で release）、および AST / bytecode chunk / imported module record / rollback journal の per-drop 追跡サブスライス（PR-d、所有構造側が `HeapToken = Tracked<()>` トークンで §5.1 論理サイズを課金し drop で release。§5.3「AST または bytecode」に従い tree は AST・VM は bytecode chunk を課金、import record は両 engine、rollback journal entry は両 engine で entry の固定 overhead を課金）、および string リテラル/連結/f-string 経路の課金サブスライス（生成点で `track_result` を通し cumulative + live heap を課金、tree/VM 両対応）、および I-O accounting サブスライス（input / output / host call の count + bytes を reserve/commit/refund（§7）で課金し、stdio を host call として co-charge。tree/VM の `print` / `input` / filesystem dispatch 境界へ共通配線）も実装済みで、Slice 2 は完了した。Slice 3 は PR-a（公開 state-machine surface + poll-to-terminal core）と PR-b（tree evaluator の statement / block / loop を明示 frame stack + driver ループへ変換し continuation_frame heap を配線）、PR-c（関数呼び出し・try handler の明示 frame。`eval_call` / `call_fn_value` を `FrameKind::Call` 化し、共通 `run_driver` + `drive_call_body` で本体を駆動。VM の `CallFrame` / `TryHandler` をミラー）、PR-d（slice fuel + yield。PR-d-1 で continuation を Evaluator 所有の `'static` 永続 frame stack へ移し、PR-d-2 で slice-fuel accounting と文/反復境界での `Yielded(SliceFuelExhausted)`・`begin_execution` / `run_slice` resume を実装）まで実装済み。PR-e（式の途中での slice yield。§14「tree-expr-continuation 実装スライス」）の現在の実装範囲は冒頭の逸脱一覧を見ること。cancel/pause（Slice 4）と scheduler・host pending（Slice 5）は実装済みである（Slice 5 は `SchedulerShared`/`AdmissionController` の bounded admission・run-turn FIFO backpressure、nonblocking host-call ticket〔`HostCallTicket`/`ExecutionWaker`/`HostCallPoll`〕と wake・queue 待ち/pause/host 待ち中の deadline/cancel 伝播、独立上限の `AdapterExecutor` + `CooperativeAdapter`/`CapabilityCallContext.may_yield`。`AuditBackpressure`-yield（sink-Pending 由来）は Phase 6 B-1 で facade の監査付き poll driver に配線済み〔§10.2、[決定性・実行時監査仕様](determinism-and-audit.md) §14〕。audit drain queue byte 会計〔§10.2〕は B-2 で per-execution 上限を同 driver に配線済み、engine 全体の上限は E10 統合後）。VM charge parity（Slice 6）も heap・string・I-O の会計について完了済み（fuel の課金差は第14節「F-1 実装スライス」で扱う）で、最終形移行のうち `BudgetConfig` 必須所有（Slice 1: `ExecutionRequest::new(budget, clock)`・deadline を `BudgetConfig.deadline` へ統合・`EngineConfig.budget` collapse・CLI 既定の有限化＝option B）は実装済みである。最終形の `CancellationToken` 必須所有（Slice 2: `ExecutionRequest` が `cancellation: CancellationToken` を必須所有し `.cancellation(value)` builder で設定、`Engine::run` が実行直前に request-owned token を評価器へ install）も実装済みで、REV-015 最終形移行（budget + cancellation 必須所有）は完了した。残りは Phase 6（audit）である。

### §5.3 にあった設計レビュー対応メモ（REV-015 Slice 6 PR-6b）

この小節は、§5.3（目標の章）の「closure が retain する code の課金」の末尾にあった設計レビュー対応メモを loop:drift #373 の D-73 (4) で移したものである（目標の章に経緯を置かない。[ドキュメント運用ガイド](documentation-guide.md)「逸脱一覧の持ち方」）。PR-6b の設計レビュー 2 巡目の時点の記録で、src の行番号はその時点のものである。メモの中の「上記」と「」で挙げた項目名は §5.3「closure が retain する code の課金」の各項を指す。現在の状態は冒頭の逸脱一覧を見る。

> **設計レビュー対応メモ（REV-015 Slice 6 PR-6b, 2 巡目）**: 本 A-1 設計はレビュー指摘を次の
> とおり反映した。
> - *[HIGH] VM の `FunctionPrototype.retain_token` slot 方式が実装不能*: `Chunk` は `Rc<Chunk>`
>   共有・`charge_chunk_tree_into` は `&Chunk` 走査で interior mutability なしに slot へ書けない
>   （`src/vm.rs:299-317`, `:363-388`, `src/chunk.rs:53`）。→ **slot 方式を却下し、VM も tree と
>   対称な `Rc::as_ptr` key の side-table 方式へ統一**した（上記「token と code object の対応付け」）。
> - *[MEDIUM] side-table 寿命と跨入力 ABA*: closure 生成は adopt/Link 入力と別入力になりうる
>   （VM の `MakeClosure` は複数 `run_repl_chunk` を跨ぐ、tree の内側 closure も外側 call 入力で
>   初生成）。→ **side-table を `Weak` の長命 index にし、生成時に subtree 全体の token を一括
>   `Rc::clone` 移譲**する不変量を明記（「side-table は `Weak` の index」「跨入力生成の不変量」
>   「生成時はトークンを移譲する（subtree 一括）」）。ABA は upgrade 可否が token の生死で判定
>   されるため実害なしと固定。
> - *[MEDIUM] tree の per-body 分割が `ast_heap_size` の flat worklist では成立しない*: 現行走査は
>   body を個々の `Stmt` へ平坦展開し per-body 小計を保持しない（`src/ast.rs:548-549`, `:585-586`）。
>   → **「走査を body 単位の小計へ再構成する必須作業」である旨を明記**し「再利用」表現を撤回
>   （「全ネスト深度を eager に列挙」tree 項）。
> - *[NIT] body の `Rc` 共有有無*: → tree の body は原則 distinct `Rc`、共有されても backing
>   同一性で 1 token に畳まれ §5.2 と整合、の一文を追加（「ネスト closure の transitive 規則」tree 項）。

### §5.3 にあった closure の retained code の課金の経緯（REV-015 Slice 6）

この小節は、§5.3（目標の章）の「closure が retain する code の課金」の本文にあった経緯（従来の under-charge、却下した案、当時の実装の説明と src の行番号の参照）を loop:drift #373 の D-73 (4) で移したものである（目標の章に経緯を置かない。[ドキュメント運用ガイド](documentation-guide.md)「逸脱一覧の持ち方」）。§5.3 には目標の規則だけを残した。REV-015 Slice 6 PR-6b の設計の時点の記録で、src の行番号はその時点のものである。現在の状態は冒頭の逸脱一覧を見る。移す前の本文は main ff630a0 の §5.3 にある。

- **閉じた under-charge**: A-1 の前は、closure が retain する code が次入力の artifact release で課金から外れていた（両 engine 対称の under-charge）。A-1 モデルはこれを閉じるために入れた。
- **却下した案（VM の `retain_token` slot 方式）**:

  > 当初案（VM だけ `FunctionPrototype` に `retain_token` slot を足す）は却下する。理由は
  > 次のとおり現行コードでは実装不能だからである: `FunctionPrototype` は `Rc<Chunk>` の
  > 中に共有保持され（`src/chunk.rs:53`、`CallFrame.chunk: Rc<Chunk>` `src/vm.rs:28`）、
  > `charge_chunk_tree_into` は `&Chunk` 共有参照で走査する（`src/vm.rs:299-317`）。
  > interior mutability なしに prototype 内の slot へは書き込めず、REPL 経路では adopt 前に
  > 既に `Rc` の strong ref が複数本あり `Rc::get_mut` も不可（`src/vm.rs:363-388`）。
  > したがって slot 書き込み方式は成立しない。両 engine を次の side-table 方式に統一する。

- **tree の走査を改造する必要があった理由**:

  > tree は VM と違い **既存の `ast_heap_size`（`src/ast.rs:489`）の走査を
  > そのまま再利用できない**。現行 `ast_heap_size` は 1 本の flat worklist で、`FnDef` /
  > `Lambda` に当たると body を個々の `Stmt` へ平坦展開して push し
  > （`src/ast.rs:548-549`, `:585-586` 近傍）、どの `Stmt` がどの body slice に属するか・
  > その body の論理サイズ小計を保持しない。（中略）「`ast_heap_size` をそのまま再利用」は
  > per-body 小計を保持しない以上成立しないため、この走査構造の改造は本設計の必須作業である
  > （「再利用」という語で過小評価しない）。

- **当時の token の持ち方**: tree の `ast_token` は `ast_heap_size(linked_program)` を 1 本の lump token で課金していた。§5.3 の per-code-object 分割はこの lump token からの差し引きではなく、Link 時の分割で境界を作る。
- **外した src の参照**: `FunctionPrototype.chunk`（`src/chunk.rs:22`）、`Chunk` の `PartialEq`/`Clone` 派生（`src/chunk.rs:11,41`）、`Block = Rc<[Stmt]>`（`src/ast.rs:14`）、closure 生成点（`src/eval.rs` の `Stmt::FnDef` / `Expr::Lambda` 評価）、`MakeClosure`（`src/vm.rs:1273` 近傍）、`ExecutionPhase::Compile`（`src/vm.rs:310` 近傍）、`chunk_tokens.clear()`（`src/vm.rs:383` 近傍）、`Tracked::Drop`（`src/value.rs:180-186`）。
- **外した語**: 跨入力生成の不変量の見出しの「finding 2」（PR-6b の設計レビューの指摘番号）、実現機構の見出しの「設計として確定・実装者が選ぶ余地を残さない」、関数 header の token を指す「PR-c の」、engine 共通の単一基準へ寄せる却下案の名前「A-2」（2 か所。「A-2 のような」「A-2 のように」。A-2 の定義は §14 Slice 6 にある）。
- **直前の小節のメモとの対応**: 直前の小節「§5.3 にあった設計レビュー対応メモ」の [MEDIUM] の 3 項目めが撤回したと書く「再利用」の表現と、「走査を body 単位の小計へ再構成する必須作業」の文は、§5.3 から外し、この小節の「tree の走査を改造する必要があった理由」の引用へ移した（§5.3 には走査の規則だけが残る）。

### fix-tree-while-condition-once 実装スライス（tree の `while` が初回の条件を 2 回評価しない）

[issue #400](https://github.com/kamonabe1927/Tsumugi/issues/400)（kamonabe、[issue #393](https://github.com/kamonabe1927/Tsumugi/issues/393) の不具合の取り込み。issue の仕分けで「受け入れ」）から作ったスライス（`slices.toml` の `fix-tree-while-condition-once`）。issue は原因の調査を設計に含めるとしたので、この設計 PR で調べた。目標の規範は[言語仕様](language-spec.md)「while」（この設計 PR で条件の評価回数を書き足した。判断役が選択（PR #449）、Q1=A）と「エラーの kind とメッセージ（正本）」で、現在の差は同書の逸脱一覧の行にある。

- **決定記録（判断役が選択（PR #449）、Q1=A）:** `while` の条件は各イテレーションの前に 1 回だけ評価する（初回も同じ）と決め、tree を VM に揃える（[言語仕様](language-spec.md)「while」に書き足した）。理由: A・B ともマニフェストに反しないが、A は条件の副作用と課金の回数が反復の回数だけで決まり（n 回実行なら n + 1 回、`break` なら n 回）、利用者が予測できる（原則 5 の説明可能性）。[決定性・実行時監査仕様](determinism-and-audit.md) §2.1 は tree を規範 backend としつつ tree の bug を無条件に仕様へ昇格しないと定めており、初回だけの 2 回評価は driver の作りから生じたもので意図した意味ではない。`if`（条件 1 回）・`for`（反復元 1 回）とも揃い、§14 F-1 の (F2)「呼び出し 1 回につき 1」の定義を変えずに二重課金が消える。変更は tree の `while` の driver の初回 1 か所で、VM・課金点・`fuel_accounting_revision` は変えない（原則 8）。「反復ごとに 1 回」は TWC-AT-01..04 の paired test でそのまま確かめられる（原則 9）。採らなかった案: B（tree の初回 2 回評価を規範にして VM を合わせる）は、条件の副作用と課金が初回だけ重複する説明しにくい意味を言語仕様に固定し、§2.1 の「tree の bug を仕様へ昇格しない」とも合わず、正しく動いている VM の lowering に重複した評価を足すことになる。issue #400 は「tree が規範なので VM 側を tree に揃える」と書くが、同じ issue が原因の調査を設計に含めるとしており、調べた結果、原因は tree 側だった。issue の期待する挙動（終了理由の kind・message・line が tree と VM で完全に一致する）は A で満たす。
- **原因（main e9e7aa8 で確かめた）:** issue #393 の行番号の差は、fuel の課金点と行の対応のずれではなく、tree の `while` が、初回の条件が真のとき条件を 2 回評価することによる。`Stmt::While`（`src/eval.rs` の `exec_stmt`）と、条件が式 frame を要するときの `CallDest::WhileFirst`（同 `exec_driver_slot_stmt` から積む根の式 frame の受け渡し先）は、どちらも条件を 1 回評価して真なら `enter_while` で While controller frame（空の stmts、`pending_step: false`）を積むだけで、本体は積まない。driver はその frame をすぐ `advance_frame` の `LoopAction::While` へ渡し、そこで条件をもう一度評価してから最初の反復の本体を積む。そのため条件の副作用が初回だけ 2 回起きる。
  - 出力: `fn t(x)` が `print("c")` して `x` を返すとき、`while t(n < 1)` で本体が `n = n + 1` のプログラムは、tree が `c` を 3 回、`--vm` 版が 2 回出す。`while t(true)` の本体が `break` だけなら tree 2 回・VM 1 回。builtin の副作用（`while print("c") == null and n < 1`）でも同じ（tree 3 回・VM 2 回）。どれも CLI（既定の safe profile）で確かめた。
  - fuel: 条件にユーザー関数の呼び出しがあると (F2) `PrepareCall` の課金が初回だけ 1 つ多い。`fn f(p) return p end` のもとで `while f(n < 1)` が 1 回回るのに要る最小の fuel は tree 4・VM 3、2 回なら tree 6・VM 5（条件に呼び出しの無い `while n < 1` は両方 1、`while f(false)` は両方 1）。課金の順序が 1 つずれるので、ステップ上限で止まったときの行が fuel によって入れ替わる（issue #393 のプログラムでは、課金の 1 周期が「6 行目の `f(f)`・9 行目の `f(g)`・6 行目の back-edge」の 3 つで、fuel 3 の倍数のときだけ一致する）。外側の `try` と内側の `while` は関係せず、`while f(f)` を `while true` にすると条件の呼び出しが無くなるので一致する。
  - VM（`src/compiler.rs` の `Stmt::While` の lowering）は反復ごとに条件を 1 回だけ評価しており、変えない。
- **実装範囲:**
  - tree の `while` で、条件が真になった評価 1 回につき本体を 1 回積む。`Stmt::While` の直接の経路と `CallDest::WhileFirst` の経路の両方で、初回の条件が真なら While controller frame を積んだうえで、条件を評価し直さずに最初の反復の本体を積む（`pending_step` を立てて `begin_loop_iteration` を呼ぶのと同じ状態にする）。2 回目以降の反復（`LoopAction::While` と `CallDest::WhileIter`）は変えない。形（`enter_while` に最初の反復を積ませるか、controller に「初回の条件は評価済み」の印を持たせるか）は実装 PR で決めてよい。
  - fuel の課金点（(F1) back-edge・(F2) `PrepareCall`・(F3) callback、§14「F-1 実装スライス」）とその行は変えない。条件の評価が 1 回減ることで、条件の中の呼び出しの課金が初回だけ 1 つ減り、VM と一致する。
  - slice yield と resume（tree-expr-continuation-e2b の式 frame の経路）でも、条件の評価回数と fuel が同期の実行と同じになる。
  - done にする実装 PR で、`tests/random_input_robustness.rs` の `known_divergence_step_limit_line_after_caught_error` の `#[ignore]` を外し、`KNOWN_STEP_LIMIT_LINE_DIVERGENCES` から `program#143` を消す（中身が空になる定数と `without_step_limit_line` を残すか消すかは実装 PR で決めてよい）。[言語仕様](language-spec.md)の逸脱一覧から issue #393 の行を削除する。
- **範囲外:**
  - VM の `while`、`for`（反復元は 1 回だけ評価し、items を controller が持つ）、`if`（条件は 1 回）。どれもこの不具合を持たない。
  - F-2 の課金表への移行（式・操作の課金点）。現状の fuel は文・反復・呼び出しだけを数える（冒頭の未実装範囲）。
- **課金の変化:** 条件にユーザー関数の呼び出しがあり初回の条件が真になる `while` で、tree の fuel が初回の条件の呼び出しの課金ぶん（呼び出し 1 つにつき 1）減り、VM と同じになる。VM は変わらない。tree の fuel が変わるが、変更前の値は §14「F-1 実装スライス」の (F2) の課金点の定義（呼び出し 1 回につき 1。条件の評価 1 回につき呼び出しを 1 回課金）に反した二重課金なので、`fuel_accounting_revision` は変えない（実装 PR の「仕様外で判断した点」で扱う。課金点の定義は変わらない）。`language_revision` も変えない（目標の挙動は VM と同じで、tree の挙動を目標へ戻す修正）。
- **想定の変更規模:** `src/` は 15〜60 行程度（`src/eval.rs` の `Stmt::While`・`CallDest::WhileFirst`・`enter_while` まわり）。テストは `tests/` と unit test で 80〜200 行。docs は言語仕様の逸脱一覧の 1 行の削除。触る仕組みは「tree の `while` の driver（controller frame の初回）」1 つ。受入基準は 4 項目。§14.1（[開発ループ手順書](loop-runbook.md)）に収まる。
- **受入基準:**
  - **TWC-AT-01（条件は反復ごとに 1 回）:** 条件に副作用（`print` するユーザー関数、`print` の builtin）がある `while` で、本体が n 回実行されるとき条件の副作用がちょうど n + 1 回（`break` で抜けるときは n 回）起き、tree と VM で stdout が一致する。n = 0・1・2 と、初回の反復で `break`・`continue` する場合を含む。確かめ方: 両 backend の paired test（CLI と `Evaluator` / `Vm` の両方）。
  - **TWC-AT-02（fuel の一致）:** 条件にユーザー関数の呼び出しがある `while`（`while f(n < k)`、k = 1・2・3、入れ子の `while` と `try` の中を含む）で、tree と VM の `committed.fuel` が一致し、上限 N に対する成功・失敗の境界が一致する（`while f(n < 1)` は fuel 3 で成功、2 で `limit`）。確かめ方: 両 backend の paired test（semantic-decisions の「fuel parity」と同じ形）。
  - **TWC-AT-03（issue #393 の再現）:** issue #393 のプログラムを fuel 1〜30 と 20,000 で実行したとき、終了理由の kind・message・行が tree と VM で完全に一致する。`known_divergence_step_limit_line_after_caught_error` が `#[ignore]` なしで通り、`KNOWN_STEP_LIMIT_LINE_DIVERGENCES` に `program#143` が無い状態で `random_valid_programs_never_panic_and_engines_agree` が通る。確かめ方: `tests/random_input_robustness.rs` と、fuel を振る paired test。
  - **TWC-AT-04（yield をまたいでも同じ）:** 条件の呼び出しの途中・本体の途中で slice yield する実行（scheduler の handle 経路で小さい `max_fuel` の slice に分ける）で、条件の副作用の回数・stdout・`committed.fuel` が同期の実行と同じになる。確かめ方: 既存の tree-expr-continuation-e2b のテストと同じ形の test。

### fix-link-context-baseline-charge 実装スライス（facade の `Engine::run` で context に残る値を新 execution の baseline として課金する）

loop:drift #429 の D-137 を直す（親 REV-015、`slices.toml` の `fix-link-context-baseline-charge`）。§5.2 末尾は、`ExecutionContext` に以前から残る変数・closure・collection を
新 execution を `Linked` へ進めるときに baseline live heap として課金し、上限を超えれば 1 文も実行せず `BudgetExceeded(HeapBytes)` とする。§9.2 の `Linked` は
context baseline を課金済みの状態である。facade の `Engine::run` はこれを満たさない（逸脱一覧の D-137 の行）。挙動の直し方（baseline の課金の置き場所と
二重計上の回避）は、PR #451 の Q1=A で本スライスの設計に回され、判断役が選択（PR #499）の Q1=A・Q2=A で決めた（下の「決定記録」）。

- **前提（設計時点の main feca544 で確かめたこと）**:
  - facade の `Engine::run`・`run_audited`（`src/embedding.rs`）は `install_execution_state` で、REPL の 2 回目以降の submission を除き
    `Evaluator::reset_budget`（`src/eval.rs`）→ `BudgetLedger::reset_config_with_token`（`src/budget.rs`、`*self = Self::new(..)`）を呼び、heap 台帳
    （`Rc<RefCell<AllocationLedger>>`）ごと作り直す。そのあと `Env::set_heap_ledger` で新しい台帳の handle を配り直す。
  - tracked な値（`Tracked<T>` の List・Dict・String・cell、artifact の `HeapToken`）は台帳を `HeapLedgerWeak` で参照し、`Drop` でその台帳へ release する。
    台帳を作り直すと、context に残る値の `Weak` は古い台帳（drop 済み）を指し、新しい台帳には課金されず、drop しても新しい台帳から release されない。
  - `BudgetLedger::charge_context_baseline`（`src/budget.rs`）は root の `Value` から反復 worklist で走査して新しい台帳へ課金する部品だが、本番の経路から
    呼ぶ箇所は無い（unit test だけ）。これで新しい台帳へ課金しても、残った値の `Tracked` は古い台帳の `Weak` を持つので、execution の途中でその値を手放しても
    新しい台帳から release されず、live が過大のまま残る。走査は Value slot・body・function instance だけを数え、closure が retain する code の token（§5.3 A-1）・
    展開済み module の record（`graph_record_tokens`）・captured cell の課金とは一致しない。
  - 逸脱一覧の D-137 の行が挙げる `Evaluator::charge_link`・`Vm::charge_link` は、いまは `charge_link_graph`（`src/eval.rs`・`src/vm.rs`）で、どちらも
    source・import・module record（tree は続けて AST）を課金するだけで baseline は課金しない。facade の run は tree だけを使い（`Backend::VmExperimental` でも
    facade の run は tree の評価器を通る）、VM には facade の context を持ち越す経路が無い。VM REPL の持ち越しは fix-repl-submission-budget で済んでいる。
  - REPL の 2 回目以降の submission（`Evaluator::rearm_budget_for_repl` → `BudgetLedger::begin_repl_submission`）は、前の submission の artifact token
    （`ast_token`・`body_tokens`）を先に release し、heap 台帳を作り直さずに使用量（committed・reserved の全 counter と peaks）を 0 から数え直し、
    live を持ち越して peak を live に戻し、live 上限を据え直す（fix-repl-submission-budget、判断役が選択（PR #496）の Q1=A）。context に残る live が上限を
    超えていれば、Link の最初の heap 課金で `BudgetExceeded(HeapBytes)` になり 1 文も実行しない（RSB-AT-03）。
  - 再現: 1 回目の `Engine::run` で `let big = range(0, 20000)` を context に残し（live 640,448）、2 回目を `max_live_heap_bytes = 4096` で `print(len(big))` に
    すると `Completed`（`20000` を出力、live_heap_bytes 459）になる（`src/embedding.rs` の test module に一時的に置いた test で確かめた）。
- **実装範囲**（Q1=A）:
  1. facade の `Engine::run`・`run_audited` の `install_execution_state` は、REPL かどうか・初回かどうかに依らず、heap 台帳を作り直さない据え直しを使う。
     中身は REPL の 2 回目以降の submission と同じで、前の execution の artifact token（`ast_token`・`body_tokens`）を先に release してから、
     `BudgetLedger::begin_repl_submission` と同じ台帳の操作（request の `BudgetConfig`・clock・cancellation token を据え、使用量と peaks を 0 に戻し、
     live を持ち越して peak を live に戻し、live 上限を据え直し、監査の集約器を空にする）を呼ぶ。監査・host-call・yield の buffer の据え直しは
     `reset_budget` と同じに保つ。REPL と共通の操作にするため、操作と `Evaluator` 側の入口の名前（`begin_repl_submission`・`rearm_budget_for_repl`）を
     execution 一般の名前へ変えてよい。`ExecutionContext.repl_budget_installed` の分岐を残すか消すかは実装で決めてよい（観測できる挙動は同じ）。
  2. context に残る live heap は持ち越しによってそのまま新 execution の baseline になる（tracked 値は同じ台帳に 1 回だけ課金されたままで、§5.2 の visited の
     dedup と同じく二重に数えない）。baseline が新しい request の `max_live_heap_bytes` を超えるときは、Link の最初の heap 課金（import があれば module record、
     無ければ AST の token）で `BudgetExceeded(HeapBytes)` になり、1 文も実行しない。context は変更せず poison しない（§10 の root link 失敗と同じく
     script を実行していない）。別の走査は足さない。
  3. context に残っていた値を execution の途中で手放したとき（再代入・`pop` など）は、§10 の journal が元の値を保持するので、その execution の間は live に
     残る。commit で journal が破棄されたときに同じ台帳から release され、次の execution の baseline から外れる（rollback なら元の値が context に戻り、
     baseline に残る）（判断役が選択（PR #499 のレビュー指摘、Q1=A））。
  4. `reset_budget`・`reset_config_with_token` の doc comment と、`install_execution_state`・`run_for_repl` のコメントにある「run ごとに台帳を作り直す」
     「REPL だけ台帳を持ち越す」の記述を直す。facade の経路で使わなくなった `reset_budget` を消すか残すかは実装で決めてよい（scheduler の handle 経路は
     使っていない。`src/engine.rs` の経路は D-136 の範囲）。
  5. done にする実装 PR で逸脱一覧の D-137 の行を削除する。§5.2 は Q2=A の反映で台帳の持ち越しを baseline の求め方の 1 つとしたので、facade で
     `charge_context_baseline` を本番で呼ばないことは逸脱ではない。
- **範囲外**:
  - scheduler の handle 経路（`src/engine.rs` の `ExecutionContext`・`create_execution`・`start`・`execute`）。台帳を execution ごとに作り直さない差は
    D-136 の行で fix-execution-budget-usage-fresh（todo）が直す。その設計で台帳を作り直すかどうかを決めるときに、本スライスと同じ baseline の扱いに揃える。
  - VM（facade に VM の context を持ち越す経路が無い。VM REPL は fix-repl-submission-budget で済み）。
  - `charge_context_baseline` の削除（§5.2 の台帳を作り直す経路の部品として残す。Q2=A）。
  - 前の execution が展開した module の record（`graph_record_tokens`）の扱い。loaded module marker と同じ context の状態として live に残り、本スライスでは
    持ち越しの baseline に含まれるだけで、課金・release の規則は変えない。
- **観測される変化**: 同じ `ExecutionContext` で 2 回目以降の `Engine::run`・`run_audited` の `BudgetUsage.live_heap_bytes` と `peak_heap_bytes` が、context に
  残る値の分を含む（今は含まない）。pre-cancel（命令 0 の `Cancelled`）の usage の live も、context に値が残っていればその分を含む（新しい context なら 0 のまま）。
  committed・reserved の counter と peaks は今と同じく execution ごとに 0 から数える。fuel と `fuel_accounting_revision`・`HEAP_ACCOUNTING_REVISION` は変えない
  （§5.1 の論理サイズも課金点も変えず、context に残る値を判定に含めるだけ）。
- **受入基準（fix-link-context-baseline-charge）**:
  - **LCB-AT-01**（baseline が上限を超えると 1 文も実行しない）: 1 回目の `Engine::run` で `let big = range(0, 20000)` を context に残し、2 回目を
    `max_live_heap_bytes = 4096` で `print(len(big))` にすると `BudgetExceeded`（`HeapBytes`）になり、何も出力せず、context は poison されない。3 回目を
    緩い budget にすると `Completed` で `20000` を出力する。`run_audited`（監査 sink あり）でも 2 回目が同じ terminal になり、Terminal event の
    `context_committed` が `false` になる。2 回目の上限を、同じ source を同じ context で緩い budget で実行したときの Link 直後の live heap（baseline と
    AST の分の合計）ちょうどにすると 1 文目を実行し、その値 − 1 にすると 1 文も実行せず `BudgetExceeded`（`HeapBytes`）になる（§15.2 の境界）。確かめ方: `src/embedding.rs` の unit test。
  - **LCB-AT-02**（baseline を usage に含める）: 上の 1 回目のあと緩い budget で `let n = len(big)` を実行すると、`live_heap_bytes` が
    `heap_size::list_body(20000)` 以上で、`peak_heap_bytes` は 1 回目の途中の一時的な最大値（1 回目で作って捨てた大きな List）と 1 回目の AST の分を含まない。
    committed の counter は同じ source を新しい context で実行したときと一致する。`live_heap_bytes` は `2 × heap_size::list_body(20000)`（1,280,048）未満で、
    持ち越した `big` を二重に数えない。確かめ方: unit test。
  - **LCB-AT-03**（commit の境界で同じ台帳から release する）: 1 回目で `let big = range(0, 20000)` を残し、2 回目を緩い budget で `big = null` にすると
    `Completed` になる。3 回目を緩い budget で `let k = 1` にすると、その `live_heap_bytes` は、`big = null` の代わりに `big = big`（binding を足さず、`big` を残す）を
    2 回目で実行した対照の context の 3 回目より `heap_size::list_body(20000)`（24 + 32 × 20,000 = 640,024）ちょうど小さい（2 回目の AST は 3 回目の開始で
    release されるので差に入らず、3 回目は同じ source にそろえる）。続けて
    4 回目を `max_live_heap_bytes = list_body(20000) + 4096`（644,120）で `let other = range(0, 20000)` にすると `Completed` になり、対照の context で
    同じ 4 回目を実行すると `BudgetExceeded`（`HeapBytes`）になる。上限の根拠: `big` が release されていれば必要な live は新しい List の 640,024 と、
    小さな script の AST・cell などの数百 byte（PR #499 のレビューの計測で、`big` を残した context の `let k = 1` の live が list_body(20000) より 257 大きく、`big = null` と新しい List を同じ execution で作ったときの peak が 2 × list_body(20000) より 717 大きい）で、
    4096 に収まる。`big` が残っていれば baseline の 640,024 以上に新しい List の 640,024 が加わって 1,280,048 以上になり、上限を超える。
    execution の途中で手放した値は §10 の journal が保持するので、2 回目と 4 回目を 1 つの execution にまとめた形では確かめない（実装範囲 3）。確かめ方: unit test。
  - **LCB-AT-04**（失敗した execution のあとの baseline）: 2 回目を未捕捉の runtime error で終わらせ（途中で大きな List を作る）、3 回目の開始時の live が
    2 回目の開始時の live と同じになる（rollback した値と 2 回目の AST が残らない）。context に closure を残した場合、3 回目の live がその closure の
    retained code（§5.3 A-1）の分を含む。確かめ方: unit test。
- **想定の変更規模**: 本体（`#[cfg(test)]` を除く `src/`）は `src/embedding.rs` が ±15〜40 行（`install_execution_state` の分岐とコメント）、`src/eval.rs` が
  ±10〜30 行（据え直しの入口の共通化と doc comment）、`src/budget.rs` が ±5〜20 行（操作の名前と doc comment）で、合計 30〜90 行。テストは unit test で
  +120〜220 行（同じ context で usage の live を前提にした既存 test があれば期待値の直しを含む）。受入基準は 4 項目、触る仕組みは「facade の execution の開始での
  budget 台帳の据え直し」1 つで、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **依存**: なし（fix-repl-submission-budget は done で、その台帳の操作を使う）。
- **決定記録**（判断役が選択（PR #499））:
  - **Q1=A**（facade の `Engine::run`・`run_audited` でも heap 台帳を作り直さず、REPL の 2 回目以降の submission と同じ据え直し〔artifact token を先に release →
    使用量と peaks を 0 に → live を持ち越して peak を live に → live 上限を据え直す〕をすべての run で使う）。理由: context に残る値が新 execution の live 上限の
    判定に入り、D-137 の「20,000 要素を残しても 4096 の上限で `Completed`」が塞がる（[マニフェスト](manifesto.md) 原則 3）。live が §2 の heap の定義（execution から
    到達可能な論理 allocation の live byte 数）と一致し、手放した値は同じ台帳から release され、closure の retained code・module record・cell も既存の課金のまま
    含まれる（原則 5）。据え直しの仕組みが REPL と facade で 1 つになり、走査も `Tracked` の構造変更も足さない（原則 8）。§9.2 の `Linked`（context baseline を
    課金済み）と §5.2 の規範を満たし、§13 の「使用量は execution ごとに新しく数える」は committed・reserved・peaks を 0 から数えることで保つ。
    fix-repl-submission-budget の Q1=A（PR #496）と同じ扱いである。採らなかった案 B（台帳を作り直し、走査で新しい台帳へ課金して tracked 値の台帳の参照を
    付け替える）は、`Tracked` の構造変更と cell・retained code・module record まで付け替える走査が要り、据え直しと付け替えの 2 つの仕組みを持つことになる
    （原則 8 に不利。走査と既存の課金が一致しなければ live がずれる危険も増える、原則 5）。採らなかった案 C（作り直した台帳へ `charge_context_baseline` を
    呼ぶだけ）は、release が新しい台帳に届かず live が過大に残り、走査が retained code・module record・cell を数えず過小にもなるので、上限の判定が到達可能な量で
    説明できず、原則 3・5 に反しうる。
  - **Q2=A**（§5.2 末尾の規範〔baseline live heap として課金し、上限を超えれば 1 文も実行せず `BudgetExceeded(HeapBytes)`、同じ object を二重に数えない〕は変えず、
    求め方を「台帳の持ち越し」と「台帳を作り直す経路での反復 worklist の走査 + visited set」の両方として書き直す。この PR で直した）。理由: Q1=A の挙動は規範を
    満たすので、目標の文を判断の反映として直すのが置き場所として正しく（原則 9、documentation-guide の目標と逸脱一覧の区別）、scheduler の経路
    （fix-execution-budget-usage-fresh、D-136）の設計もどちらの求め方も選べる。採らなかった案 B（目標の文を変えず逸脱一覧に行を足す）は、規範を満たす挙動を
    解消する予定の無い逸脱として残し、後の設計が同じ問いに戻る（原則 9 に不利）。
  - 反映で合わせて直したこと（判断コメントの申し送り）: §5.2 冒頭の「execution ごとに `AllocationLedger` を持つ」に、同じ context の次の execution が前の台帳を
    据え直して使ってよいこと（使用量と上限は新しい execution のもの、引き継ぐのは context に残る値の live だけ）を書き足した。§15.2 の「context baseline が limit
    ちょうどなら Linked、`+1` なら失敗」は、持ち越しの経路では Link の heap 課金（AST・module record）が baseline に足されてから判定されるので、判定の対象を
    「context baseline と Link の heap 課金の合計（`Linked` 時点の live heap）」と書き直し、§5.2 末尾の「baseline と Link の heap 課金の合計が上限を超える場合」と
    揃えた。この境界は LCB-AT-01 で確かめる。
  - **レビュー指摘への判断 Q1=A**（判断役が選択（PR #499 のレビュー指摘への判断））: 実装範囲 3 と LCB-AT-03 は、execution の途中で手放した値がその execution の
    live から外れる前提で書いていたが、facade の run は transactional で、§10 の journal（`Env::journal_cell` の `UndoEntry::CellValue`）が元の値を commit /
    rollback まで保持するので、そのままでは満たせなかった。release を確かめる時点を commit の境界に移し、実装範囲 3 を「commit で journal が破棄されたときに
    同じ台帳から release され、次の execution の baseline から外れる」に直し、LCB-AT-03 を書き直して上限の数値の根拠を書き、二重に数えないことは LCB-AT-02 の
    「live が list_body(20000) の 2 倍未満」で確かめる。§5.2 末尾の持ち越しの項の release の時点（最後の参照が消えた時点。journal が保持する間は commit /
    rollback まで残る）も揃えた。理由: §10 は「journal自身と旧valueの保持はheap budgetへ課金する」と定めており、途中で手放した値が live に残るのは規範どおりで、
    直すのは小節と受入基準の側である。journal が実際に保持している量を live に数え続けるので上限の判定が保持量と一致し（原則 1・3）、rollback の仕組みに
    触れない（原則 6）。触る仕組みと見積もりは変わらない（原則 8）。採らなかった案 B（execution の途中での release を目標にして journal の持ち方を変える）は、
    保持したまま live から外す（原則 1・3）か保持をやめる（全 language-state の rollback が成り立たない、原則 6）かのどちらかになり、§10 とも食い違い、
    本スライスの範囲を超えるため採らない。同じ execution の中で大きな値を手放して作り直すと journal のために peak が 2 倍になる点は §10 の規範どおりで、
    本スライスでは扱わない。

### fix-cow-copy-parity 実装スライス（`pop` と `for` の中の Dict 代入で、COW の複製の有無を tree と VM で揃える）

[issue #502](https://github.com/kamonabe1927/Tsumugi/issues/502)（`needs-design`。fuel-bulk-charge-a の実装役が FBCa-AT-03 の確かめで止めた）から作ったスライス（親 REV-015、`slices.toml` の `fix-cow-copy-parity`）。issue #502 の判断（Q1 = A）は、COW の複製の課金（fuel-bulk-charge-a の判断 Q3 = A）を入れる前に、複製の有無が tree と VM で食い違う経路を直す修正スライスを先に足し、fuel-bulk-charge-a をその後に実装するというもの（判断の記録は fuel-bulk-charge-a 小節の後ろ）。目標の規範は §2 の不変条件 5（tree と VM で同じ charge 列）と §5.2（COW で新 object を作るときの課金）で、現在の差は冒頭の逸脱一覧の行にある。

- **現状の差**（issue #502 の表は main 87166f4 に fuel-bulk-charge-a の課金を入れた状態で測ったもの。原因の読みは main 745baf5 で確かめた）:
  - `pop`: tree（`src/eval.rs` の `budget_list_pop`）は binding の cell を直接 `borrow_mut` して `Value::list_pop_tracked` を呼ぶので、一意所有で tracked の backing は複製しない。VM は `pop(<識別子>)` を `CallBuiltin(pop)` → `emit_get_mutation_target`（`GetLocal` / `GetUpvalue` / `GetGlobal`）→ `PopUpdate` → `emit_set_mutation_target` に lowering する（`src/compiler.rs`）。`GetLocal` などが binding の値を `Rc` の複製としてスタックへ積むため、`PopUpdate`（`src/vm.rs`）が `list_pop_tracked` を呼ぶ時点で backing は共有中（strong 2）になり、`Value::detach_list` が pop のたびに backing 全体を複製する（要素数 n に比例する仕事と、§5.2 の COW の heap 課金）。issue #502 の表では、課金を入れる前の main でも `let xs = range(0, 10)` → `pop(xs)` の committed fuel が tree 28・VM 38、関数内で 2 回の `pop` が tree 44・VM 63 で食い違っている。
  - `for` の中の Dict への index 代入（`let d = {"a": 1}` → `for k in d` の中で `d[k] = 2`）: tree の For frame（`src/eval.rs` の `FrameKind::For`）は、Dict・Str の反復列（key・文字の tracked な List）とは別に、反復元の値そのもの（`_collection`）をループの終わりまで保持する。そのため反復中の最初の `d[k] = …` は backing が共有中で、`detach_dict` が Dict を 1 回複製する（以降は一意所有なので in place）。VM の `ToIterList`（`src/vm.rs`）は Dict・Str を反復列に置き換えて反復元の値を手放すので、同じ代入は複製しない。issue #502 の表では課金を入れた状態で tree 15・VM 14。
  - List の `for`（反復列が反復元の backing を共有する。両 engine とも反復中の書き換えで 1 回複製する）、`push`・List の index 代入・`for` の外の Dict の index 代入・`range` の結果やリテラルへの最初の `push` は、issue #502 で tree と VM が一致することを確かめ済み。
- **実装範囲:**
  1. VM の `pop(<識別子>)` を、binding の値をスタックへ複製せずに binding の上で `list_pop_tracked` を呼ぶ形にする。`ListPushBinding` / `SetIndex` と同じく binding の格納先（`resolve_binding_storage` の `Cell` / `Stack`）を直接書き換える命令（例: `PopBinding(MutationTarget)`。`PopUpdate` を置き換えてよい）にし、REPL の journal（`checkpoint_cell` / `checkpoint_stack_slot`）は今と同じ位置で取る。`pop` の戻り値（取り出した要素）・型と空 List の扱い・深度の読み直しの課金（`list_pop_tracked` の中）と順序は変えない。local・upvalue・global の 3 つの binding で同じにする。
  2. `for` の Dict・Str の反復元の保持を tree と VM で揃える。tree の For frame は Dict・Str の反復元の値を保持せず、反復列を作った時点で手放す（VM と同じ。下の決定記録、判断 Q1 = A）。List の反復は今のまま（反復列が反復元の backing を共有し、[次期意味論・実装決定](semantic-decisions.md) §11.2 の「開始時の Rc snapshot」を保つ）。
  3. 課金点・課金値・`fuel_accounting_revision`・`language_revision` は変えない。複製が無くなる経路では、複製に伴っていた heap の課金（`Tracked::new`）と、複製した backing の上で起きていた深度の読み直しの fuel が tree と同じになる。これは §2 の不変条件 5 から外れた engine 差を直すもので課金表の変更ではないので、版は上げない（fix-tree-while-condition-once と同じ扱い）。
  4. 冒頭の逸脱一覧の COW の複製の行を、done にする実装 PR で削除する。
- **範囲外:**
  - COW の複製・反復列の fuel の課金（fuel-bulk-charge-a）。本スライスは複製の有無を揃えるだけで、fuel の課金点は足さない。
  - `pop(<識別子>)` 以外の形の `pop`（引数が式。書き戻さない汎用の builtin 経路）と、`push`・index 代入の lowering（issue #502 で一致を確かめ済み）。
  - List の `for` の反復中の書き換えで起きる 1 回の複製（§11.2 の snapshot の規範どおりで、両 engine で一致している）。
- **受入基準:**
  - **CCP-AT-01（pop の一致）:** `pop(<識別子>)` を local・upvalue・global の List に 1 回と、関数の中で 2 回以上（要素数 10 と 1000）行う script で、tree と VM の `committed.fuel` が完全に一致し（issue #502 の表の 2 本を含む）、上限 N と N − 1 の成功・失敗の境界と stdout・stderr・exit code が一致する。確かめ方: `tests/differential.rs` の paired test。
  - **CCP-AT-02（pop は一意所有の backing を複製しない）:** 一意所有の List（`range` の結果、要素数 1000）に `pop` を k 回行う script の `peak_heap_bytes` が、各 engine の中で、`pop` の前の時点の peak を List body（`24 + 32 × 要素数`）の複製ぶん超えない（複製していれば k に関係なく 1 回目で超える）。共有中の List（`let ys = xs` の後の `pop(xs)`）では両 engine とも 1 回だけ複製し、`ys` は変わらない。確かめ方: in-process で両 engine の usage を読む統合テスト（`tests/scaling.rs` の `peak_heap_after` の形）。tree と VM の間は §5.3 の A-1 どおり複製の有無の一致にとどめ、byte 単位の一致は求めない。
  - **CCP-AT-03（`for` の中の Dict 代入の一致）:** `for k in d` の中で `d[k] = …` する script（entry 数 1 と 1000、`break` で抜ける場合を含む）で、tree と VM の `committed.fuel` が完全に一致し、Dict の複製の回数が両 engine で 0 回になる（判断 Q1 = A。`peak_heap_bytes` が Dict body の複製ぶん増えない）。反復の意味（開始時の key の列で回る、key のコードポイント順）・stdout は変わらない。確かめ方: `tests/differential.rs` の paired test と、`tests/scaling.rs` の形の統合テスト。
  - **CCP-AT-04（既存の挙動の維持）:** 既存の golden fixture（`for_iteration_snapshot`・`collection_cow_alias` など）・`tests/differential.rs`・`tests/scaling.rs`・REPL の rollback のテストが、heap の期待値の変化（VM の `pop` と tree の Dict の `for` で複製が消えたぶんと、tree の Dict・Str の `for` で反復元を反復列の作成時に手放したぶん（反復元の live heap の寿命。`for` の対象が一時値のときの `peak_heap_bytes`・`live_heap_bytes` を含む））を除いて変更なしで通る。期待値を変えたテストは PR 本文に列挙する。`vds_at_01_settle_charges_children_read_again` は変えずに通る。
- **想定の変更規模:** `src/` 約 60〜150 行（`src/compiler.rs` の `pop` の lowering 約 15、`src/opcode.rs` と VM の命令 約 40〜70、tree の For frame の反復元の保持 約 10〜30、doc 約 10）。テストは 150〜300 行。触る仕組みは「COW の書き換え対象の受け渡し（binding の上で書き換える経路）」1 つ。受入基準 4。§14.1（[開発ループ手順書](loop-runbook.md)）に収まる。
- **決定記録（判断役が選択（PR #507）、Q1=A）:** issue #502 の判断で「`for` の中の Dict 代入はどちらの複製の回数を正とするかを修正スライスの設計で決める」とされた点を、設計 PR #507 の判断の候補 Q1（`for` の Dict・Str の反復中の書き換えで、反復元の値を保持するか）にした。選んだもの: tree の For frame は Dict・Str の反復元の値を保持せず、反復列を作った時点で手放す（VM に揃える。List は今のまま反復元の backing を共有する）。理由: (1) Dict・Str の反復は §5.2 の反復列の項で新 object の反復列（key・文字の tracked な List）と決まっており、反復の意味（開始時の要素で回る。[次期意味論・実装決定](semantic-decisions.md) §11.2）は反復列だけで保たれる。反復元を持ち続けても stdout・結果は変わらず、変わるのは反復中の最初の書き換えで起きる Dict 全体の複製（O(n) の仕事と heap）と、反復元の live heap の寿命だけである。(2) どちらに揃えても §2 の不変条件 5 と[マニフェスト](manifesto.md)原則 5 は満たせるので、優先順位の表の「制御可能な最悪時負荷」で比べ、要らない複製と保持が無い向きを採る（原則 1）。(3) 変更は tree の For frame だけで小さく（原則 8）、VM の命令列と List の反復の規範（§11.2 の Rc snapshot）には触れない。`src/eval.rs` の `FrameKind::For` の `_collection` は従来の寿命を保つためだけに持っていて反復には使っておらず、`src/vm.rs` の `ToIterList` は Dict・Str を反復列に置き換えて反復元を手放している（判断役がコードで確かめた）。採らなかった案: B（VM も反復元をループの終わりまで保持して tree に揃える）は、反復中の最初の書き換えに Dict 全体の複製と、ループの終わりまでの反復元の live heap が両 engine に残り、意味論上の必要が無い負荷を増やす向きに揃えるので原則 1 に反しうる。tree の今の寿命を変えないという利点は、fix-for-iter-snapshot-charge 小節の「今のままでよい（live heap の寿命を変えない）」がそのスライスでは寿命に触れないとした経緯の記録で、目標の規範（§1〜§13）ではないので決め手にならない。

### fix-cow-copy-parity-upvalue 実装スライス（VM の captured cell への昇格で、COW の複製の有無を tree と揃える）

[issue #510](https://github.com/kamonabe1927/Tsumugi/issues/510)（`needs-design`。fuel-bulk-charge-a の実装役が FBCa-AT-03 の確かめで 2 回目に止めた）から作ったスライス（親 REV-015、`slices.toml` の `fix-cow-copy-parity-upvalue`）。issue #510 の判断（Q1 = A）は、`fix-cow-copy-parity` と同じ形の修正スライスを先に足し、VM の upvalue・捕捉 local の書き換えが一意所有の backing を複製しないように直してから fuel-bulk-charge-a を実装するというもの（判断の記録は fuel-bulk-charge-a 小節の後ろ）。目標の規範は §2 の不変条件 5（tree と VM で同じ charge 列）と §5.2（COW で新 object を作るときの課金）で、現在の差は冒頭の逸脱一覧の行にある。

- **原因の確かめ**（判断 Q1 = A の前提。main 2b8e7fa で確かめた。issue #510 の「原因の読み」は未確認だった）:
  - VM の `MakeClosure` は `CaptureDesc::Local(slot)` を `ensure_local_cell`（`src/vm.rs`）で cell に昇格する。`ensure_local_cell` は
    `self.stack[at].clone()` を `Value::new_cell` に入れて `locals_cells[slot]` に登録し、stack slot の値はそのまま残す。昇格の後の読み書きは
    `get_local` / `with_local_ref` / `set_local` / `get_global` / `resolve_binding_storage` がどれも cell を先に見るので stack slot は読まれないが、
    stack slot が同じ List / Dict の backing の `Rc` を握り続けるので strong が 2 になり、cell 経由の書き換え（`ListPushBinding`・`PopBinding`・
    `SetIndex` の `BindingStorage::Cell`）で `Value::detach_list` / `detach_dict` が backing を複製する。複製した後の cell は新しい backing を
    一意に持つので、2 回目以降は in place で書き換える。issue #510 の「毎回複製する」は、関数を何度呼んでも同じ cell なので 1 回だけ、が事実で、
    表の差（10）も複製 1 回分の要素数に一致する。古い backing は stack slot に残って scope の終わり（`Pop` / `PopN`）まで live heap に数えられる。
  - 確かめた形（要素数 1000 の `range` の結果と Dict リテラル。`peak_heap_bytes` が List / Dict body の複製ぶん増えるかを両 engine で測った）:
    top-level の `xs` を関数の中で書き換える形、外側の関数の local を内側の関数で書き換える形、内側の関数に捕捉された local を外側の関数で書き換える形の
    3 つで、`push`・`pop`・List の index 代入・Dict の index 代入のいずれも、VM だけが最初の 1 回で複製し、tree は複製しない。cell に昇格していない
    binding（top-level・local を直接書き換える形）は両 engine とも複製しない。
  - tree は binding を初めから cell で持ち、捕捉は同じ cell を共有するだけなので、値の `Rc` が 2 つにならない。
  - A の形で直せることの確かめ: `ensure_local_cell` で stack slot の値を cell へ移し（slot には `Value::Null` を置き、移す前に `checkpoint_stack_slot(at)` で
    REPL の journal に元の値を記録する）とした試作では、上の全部の形で VM も複製しなくなり、既存の `cargo test` は全部緑だった（試作は本 PR に含めない）。
- **実装範囲:**
  1. VM の `ensure_local_cell`（`src/vm.rs`）で、cell を作るときに stack slot の値を複製せずに cell へ移し、stack slot には同じ backing を残さない
     （例: `std::mem::replace` で `Value::Null` を置く）。昇格の後の stack slot は読まれないこと（上の確かめ）を doc に書く。local・関数の引数・
     top-level の binding のどれも同じ経路で昇格するので、3 つとも同じになる。
  2. REPL の transaction: top-level の slot を入力の中で昇格して値を移す前に、`checkpoint_stack_slot(at)` で元の値を journal に記録する。失敗した入力の
     rollback は今と同じく frames の checkpoint（昇格前の `locals_cells`）と journal の元の値で、昇格前の状態（stack slot に値がある）へ戻る。
     try の巻き戻し（`locals_cells.truncate(handler.locals_count)`）と scope の終わり（`Pop` / `PopN` で cell を外してから stack を削る）は今のままでよい。
  3. 課金点・課金値・`fuel_accounting_revision`・`language_revision` は変えない。複製が無くなる経路では、複製に伴っていた heap の課金（`Tracked::new`）と、
     複製した backing の上で起きていた深度の読み直しの fuel が tree と同じになり、古い backing が scope の終わりまで live に残らなくなる。これは
     §2 の不変条件 5 から外れた engine 差を直すもので課金表の変更ではないので、版は上げない（`fix-cow-copy-parity` と同じ扱い）。
     VM の REPL では、前の入力からある top-level の slot を入力の中で昇格すると、移す前の `checkpoint_stack_slot`（実装範囲 2）で journal entry
     （`rollback_journal_entry(0)` = 48 byte）の heap がその入力の終わりまで 1 件増える（その入力で同じ slot をまだ記録していないとき）。rollback に要る記録で、
     tree との byte 単位の一致は §5.3 の A-1 どおり求めない。
  4. 冒頭の逸脱一覧の、captured cell への昇格の行を、done にする実装 PR で削除する。
- **範囲外:**
  - COW の複製・反復列の fuel の課金（fuel-bulk-charge-a）。本スライスは複製の有無を揃えるだけで、fuel の課金点は足さない。
  - 埋め込み API・REPL の transaction（VM の `checkpoint_stack_slot` / `checkpoint_cell`、tree の submission journal）が元の値の参照を握ることで起きる、最初の書き換えの複製（issue #510 の「別の気づき」）。journal の
    有無による差で、本スライスの engine 差とは別である。両 engine で揃っているかは fuel-bulk-charge-a の FBCa-AT-03 の確かめで見る。
  - tree の挙動。本スライスは VM の昇格だけを変える。
  - 共有中の backing（`let ys = xs` の後の書き換えなど）の 1 回の複製。§5.2 どおりで、両 engine で一致している。
- **受入基準:**
  - **CCU-AT-01（cell 経由の書き換えは一意所有の backing を複製しない）:** top-level の `xs` を関数の中で書き換える形、外側の関数の local を内側の関数で
    書き換える形、内側の関数に捕捉された local を外側の関数で書き換える形のそれぞれで、一意所有の List（`range` の結果、要素数 1000）への `push`・`pop`・
    index 代入と、Dict（entry 数 1000）への index 代入を k 回（1・5）行う script の `peak_heap_bytes` が、各 engine の中で、書き換えない script の peak を
    List / Dict body の複製ぶん超えない。捕捉の前に `let ys = xs` で共有した場合は両 engine とも 1 回だけ複製し、`ys` は変わらない。確かめ方: in-process で
    両 engine の usage を読む統合テスト（`tests/scaling.rs` の `peak_heap_after` の形）。tree と VM の間は §5.3 の A-1 どおり複製の有無の一致にとどめ、
    byte 単位の一致は求めない。
  - **CCU-AT-02（fuel・出力の一致）:** CCU-AT-01 の各形と issue #510 の表の 4 本（要素数 10 と 1000、書き換え 1〜3 回、関数を複数回呼ぶ形を含む）で、
    tree と VM の `committed.fuel` が完全に一致し、上限 N と N − 1 の成功・失敗の境界と stdout・stderr・exit code が一致する。深度の読み直しが起きる形
    （最も深い要素を `pop` で取り除く）を cell 経由でも含める。確かめ方: `tests/differential.rs` の paired test（`ccp_at_01_pop_fuel_parity` の形）。
  - **CCU-AT-03（REPL の rollback）:** VM の REPL で、top-level の binding（List）を入力の中で closure に捕捉して昇格させ、cell 経由で書き換えた後に失敗する
    入力が、昇格前の値と binding へ戻り、次の入力でその binding を読める・書き換えられる（元の値で、複製の有無は両 engine で一致する。REPL の入力の中では journal が元の値の参照を持つので、一意所有でも最初の書き換えは両 engine とも 1 回複製する。範囲外の journal の項と同じ理由で、CCU-AT-01 の「複製しない」は REPL の入力には当てない）。前の入力で昇格済みの
    binding を書き換えて失敗する入力も元の値へ戻る。確かめ方: 既存の REPL の rollback のテストの形（`tests/` の REPL transaction のテスト）。
  - **CCU-AT-04（既存の挙動の維持）:** 既存の golden fixture（`collection_cow_alias`・closure の fixture など）・`tests/differential.rs`・`tests/scaling.rs`・
    REPL の rollback のテストが、heap の期待値の変化（VM の cell 経由の書き換えで複製が消えたぶんと、昇格した slot に古い値が残らなくなったぶんと、VM の REPL で前の入力からある top-level の slot を昇格した入力の journal entry 1 件ぶんの増加（実装範囲 3））を除いて
    変更なしで通る。期待値を変えたテストは PR 本文に列挙する。
- **想定の変更規模:** `src/` 約 10〜40 行（`src/vm.rs` の `ensure_local_cell` と doc）。テストは 150〜300 行。触る仕組みは「VM の captured cell への昇格」1 つ。
  受入基準 4。§14.1（[開発ループ手順書](loop-runbook.md)）に収まる。

### fix-cow-copy-parity-journal 実装スライス（transaction の journal が作った cell の元の値を握らず、COW の複製の有無を tree と VM で揃える）

[issue #517](https://github.com/kamonabe1927/Tsumugi/issues/517)（`needs-design`。fuel-bulk-charge-a の実装 PR #516 のレビューで FBCa-AT-03 の確かめに当たった）から作ったスライス（親 REV-015、`slices.toml` の `fix-cow-copy-parity-journal`）。issue #517 の判断（Q1 = A）は、journal が元の値を握る対象を両 engine で揃える修正スライスを先に足し、PR #516 は止めて、このスライスが done になってから fuel-bulk-charge-a を出し直すというもの（判断の記録は fuel-bulk-charge-a 小節の後ろ）。目標の規範は §2 の不変条件 5（tree と VM で同じ charge 列）、§5.2（COW で新 object を作るときの課金）、§10（rollback は execution 開始時点まで）で、現在の差は冒頭の逸脱一覧の行にある。

- **原因の確かめ**（判断 Q1 = A の「修正スライスの設計で確かめる事項」。main 2d412aa で確かめた。issue #517 の「原因の見立て」は未確認だった）:
  - tree: binding はすべて cell で、cell を作るのは `Env::set`（`src/env.rs` の `Value::new_cell`）だけである。cell を書き換える経路（`Env::update`、
    `src/builtin.rs` の `push`・`pop`、`src/eval.rs` の index 代入）は書き換えの前に `Env::journal_cell` を呼び、`journal_cell` は cell の出どころを見ずに
    元の値を clone して undo log に積む。その入力で作った cell でも元の値の `Rc` を journal が握るので strong が 2 になり、最初の書き換えで
    `Value::detach_list` / `detach_dict` が backing を複製する。journal は REPL の入力（`Evaluator::run_repl_submission`）と、埋め込み API の
    `Engine::run`（`run_transactional`）と handle 経路（どちらも `begin_execution_from_graph(.., true, ..)`）で張られ、CLI の `Evaluator::run` では張られない。
  - VM: その入力で作った top-level・local の binding は stack slot で、`checkpoint_stack_slot` は `index < checkpoint.stack_len`（入力の開始時点にあった slot）
    だけを記録するので握らない。一方で cell を作るのは `ensure_local_cell`（`src/vm.rs`）だけで、cell を書き換える経路は書き換えの前に `checkpoint_cell` を呼び、
    `checkpoint_cell` も cell の出どころを見ずに元の値を記録する。したがって、その入力で作って closure に捕捉した binding（cell に昇格したもの）の最初の
    書き換えは VM でも複製する。tree だけを直すと、この形で新しい engine 差が生まれる（issue #517 の見立ては tree の側だけだった）。
  - 測ったもの（`peak_heap_bytes`。要素数 1000 の `range` の結果。REPL の各入力を `BudgetConfig::for_legacy(1_000_000, 10_000_000)` で実行。1 入力目は
    `let z = 1`。差は List body（24 + 32 × 1000）の複製 1 回分）:

    | 2 入力目 | tree | VM |
    |---|---:|---:|
    | `let xs = range(0, 1000)`（書き換えない） | 32527 | 32520 |
    | 同 + `push(xs, 1)` | 64957 | 32968 |
    | 同 + `xs[0] = 5` | 64793 | 32696 |
    | 関数の中で `let ys = range(0, 1000)` + `push(ys, 1)` | 65567 | 33400 |
    | 同（書き換えない） | 33137 | 32952 |
    | `let xs = range(0, 1000)` + `xs` を捕捉した関数の中で `push(xs, 1)` | 65631 | 65536 |
    | 同（書き換えない） | 33137 | 32968 |
    | 1 入力目で `let xs = range(0, 1000)`、2 入力目で `push(xs, 1)`（前の入力の値） | 64550 | 64624 |
    | 同（2 入力目は `let q = 1`） | 32495 | 32216 |

    その入力で作った binding では tree だけが、その入力で作った captured cell では両 engine が複製し、前の入力からある値では両 engine が複製する。
  - rollback に要る値が journal の開始時点にあった cell だけで足りることの確かめ: §10 の rollback は execution 開始時点の language-state へ戻す。
    その入力・execution の中で作った cell に、開始時点の language-state から届くのは、開始時点にあった場所（tree の scope の binding と cell、VM の
    開始時点の stack slot・`locals_cells`・cell）へ書き込んだときだけで、その書き込みはどれも journal（tree の `journal_scope_entry`・`journal_cell`、VM の
    `checkpoint_stack_slot`・`checkpoint_cell`・frames の checkpoint）が元の値を記録している。rollback でそれらを戻すと作った cell には届かなくなるので、
    作った cell の中身を戻す必要は無い。作った cell を外から握るのは、その execution の中で作った closure と scope だけである。
- **実装範囲:**
  1. tree の submission journal（`SubmissionJournal`、`src/env.rs`）に、journal を張っている間に作った cell を記録し（作る場所は `Env::set` の 1 か所）、
     `Env::journal_cell` はその cell の元の値を記録せずに返す（entry も journal entry の heap token も作らない）。cell の見分け方は実装に任せる
     （例: 既存の `seen_cells` と同じ `Rc::as_ptr` の集合）。ポインタの集合で見分けるときは、開始時点にあった cell が journal の間に解放されて番地を
     作った cell に使い回されても誤らないこと（開始時点にあった cell を「作った cell」と見なさないこと）を doc に根拠つきで書く。
  2. VM の REPL journal（`ReplStackCheckpoint`、`src/vm.rs`）でも同じにする。`ensure_local_cell` が journal の間に作った cell を記録し、`checkpoint_cell` は
     その cell の元の値を記録しない。`ensure_local_cell` が開始時点にあった stack slot を昇格するときの `checkpoint_stack_slot(at)` は今のまま残す
     （その slot の元の値は rollback に要る。前の入力からある値の最初の書き換えは、今と同じく両 engine とも 1 回複製する）。
  3. 課金点・課金値・`fuel_accounting_revision`・`language_revision` は変えない。複製が無くなる経路では、複製に伴っていた heap の課金（`Tracked::new`）と、
     複製した backing の上で起きていた深度の読み直しの fuel が無くなり、記録しなくなった cell の journal entry（`rollback_journal_entry(0)` = 48 byte）の heap も
     その入力・execution の終わりまで残らなくなる。§2 の不変条件 5 から外れた engine 差と、`Engine::run` が `Evaluator::run` と変わる差を直すもので、
     課金表の変更ではないので版は上げない（`fix-cow-copy-parity`・`fix-cow-copy-parity-upvalue` と同じ扱い）。
  4. 冒頭の逸脱一覧の、journal が作った cell の元の値を握る行を、done にする実装 PR で削除する。
- **範囲外:**
  - COW の複製・反復列の fuel の課金（fuel-bulk-charge-a）。本スライスは複製の有無を揃えるだけで、fuel の課金点は足さない。
  - 前の入力・execution の開始時点からある値の最初の書き換えの複製。journal が元の値を握るのは §10 の rollback に要るためで（§10「旧 value の保持は heap budget へ
    課金する」）、両 engine で揃っている。
  - 共有中の backing（`let ys = xs` の後の書き換えなど）の 1 回の複製。§5.2 どおりで、両 engine で一致している。
  - journal の binding の記録（tree の `journal_scope_entry`、VM の frames の checkpoint）。値の `Rc` を握らず、複製の有無に関わらない。
- **受入基準:**
  - **CCJ-AT-01（その入力・execution で作った cell の最初の書き換えは一意所有の backing を複製しない）:** REPL の入力の中で作った一意所有の List（`range` の結果、
    要素数 1000）への `push`・`pop`・index 代入と、Dict（entry 数 1000）への index 代入を k 回（1・5）行う入力を、top-level の binding・関数の local・
    同じ入力で closure に捕捉した binding の 3 つの形で実行し、その入力の後の `peak_heap_bytes` が、各 engine の中で、書き換えない入力の peak を List / Dict body の
    複製ぶん超えない。同じ script を tree の `Engine::run` で実行した `peak_heap_bytes` も、同じ形で複製ぶん超えない。`let ys = xs` で共有した場合と
    前の入力で作った値は、両 engine とも 1 回だけ複製する（`ys` と rollback 後の値は変わらない）。確かめ方: in-process で両 engine の usage を読む統合テスト
    （`tests/scaling.rs` の `peak_heap_after` の形に REPL の入力を足す。`Engine::run` は `tests/engine_api.rs`）。tree と VM の間は §5.3 の A-1 どおり
    複製の有無の一致にとどめ、byte 単位の一致は求めない。
  - **CCJ-AT-02（fuel・出力の一致）:** CCJ-AT-01 の各形と issue #517 の表の 4 本（`xs[0] = 1`、関数の local、要素数 40 を含む）で、REPL の入力ごとに tree と VM の
    `committed.fuel` が完全に一致し、上限 N と N − 1 の成功・失敗の境界と stdout・stderr・exit code が一致する。深度の読み直しが起きる形（最も深い要素を
    `pop` で取り除く）を含める。同じ script の tree の `Engine::run` と `Evaluator::run` の `committed.fuel` も一致する。確かめ方: `tests/differential.rs` の
    paired test（`tree_usage_per_input` と `ccu_at_03_vm_repl_rollback_after_promotion` の REPL の入力の形）と `tests/engine_api.rs`。
  - **CCJ-AT-03（rollback）:** 両 engine の REPL で、その入力で作った binding・captured cell を書き換えた後に失敗する入力が、入力開始時点へ戻る（作った binding は
    残らず、次の入力で同じ名前を定義し直せる）。その入力で作った closure・値を、前の入力からある binding（List への `push`・代入）へ書き込んでから失敗する入力も、
    前の入力からある binding が元の値へ戻る。前の入力からある binding を書き換えて失敗する入力と、VM で前の入力からある top-level の slot を入力の中で
    昇格して書き換えて失敗する入力（CCU-AT-03 の形）も元の値へ戻る。`Engine::run` で同じ context を再利用し、失敗する execution の後に context が
    execution 開始時点のままであることも確かめる。確かめ方: 既存の REPL の rollback のテストの形（`tests/integration.rs` の `heap_released_after_repl_rollback_in_both_engines`・
    `tests/differential.rs` の `ccu_at_03_vm_repl_rollback_after_promotion`）と `tests/engine_api.rs` の rollback のテスト。
  - **CCJ-AT-04（既存の挙動の維持）:** 既存の golden fixture・`tests/differential.rs`・`tests/scaling.rs`・`tests/engine_api.rs`・REPL の rollback のテストが、
    heap の期待値の変化（その入力・execution で作った cell の最初の書き換えで複製が消えたぶんと、記録しなくなった journal entry のぶん（実装範囲 3））を除いて
    変更なしで通る。期待値を変えたテストは PR 本文に列挙する。
- **想定の変更規模:** `src/` 約 30〜80 行（`src/env.rs` の `SubmissionJournal`・`Env::set`・`journal_cell` 約 15〜40、`src/vm.rs` の `ReplStackCheckpoint`・
  `ensure_local_cell`・`checkpoint_cell` 約 15〜40、doc）。テストは 250〜400 行。触る仕組みは「transaction の journal の記録対象」1 つ（tree と VM の journal が
  同じ規則を持つ）。受入基準 4。§14.1（[開発ループ手順書](loop-runbook.md)）に収まる。

### fix-dict-retrack-key-bytes 実装スライス（Dict の heap の delta 課金を新しい key の分だけにする）

回答箱 [issue #492](https://github.com/kamonabe1927/Tsumugi/issues/492) への kamonabe の回答（2026-11-29、https://github.com/kamonabe1927/Tsumugi/issues/492#issuecomment-7254728210 「#577 について 判断: A。fix-dict-retrack-key-bytes の depends_on を外し、VM parity のフェーズで先に設計・実装する。受入基準に既存 key の上書きの時間が key の数によらないことを入れる」）の反映として設計したスライス（親 REV-015、`slices.toml` の `fix-dict-retrack-key-bytes`）。もとは PR #371 のレビューで出た件で、[issue #374](https://github.com/kamonabe1927/Tsumugi/issues/374) が「仕組みが別なので別の fix」としたもの。実装 PR #577（audit-vm-slice-fuel-a）の `Test (macos-latest)` が VDS-AT-02 の Dict の往復で落ち、判断（https://github.com/kamonabe1927/Tsumugi/pull/577#issuecomment-7253876753 の Q1=A）でこのスライスを先に入れることになった（PR #577 は一時停止。再開の条件はこのスライスが done）。目標の規範は §5.1 の Dict body の行（24 + 64 × entry 数 + 各 key の UTF-8 byte 長）で、値は変えない。現在の差は冒頭の逸脱一覧の `retrack_dict` の行にある。

- **依存を外したこと:** 以前の `depends_on = ["fix-vm-dict-literal-depth-settle"]` は、PR #447 の決定記録 Q1=A（issue #374 の「重複した key を含むリテラルをループで評価したとき時間が fuel に比例する」受入基準をこのスライスに置く）から来ていた。kamonabe の回答でこれを外した。`fix-vm-dict-literal-depth-settle` は `blocked`（原則 1）のままである。依存を外した後の issue #374 のリテラルの受入基準の置き場所は、次の決定記録のとおり。
  - **決定記録（判断役が選択（PR #582）、Q1=A）:** このスライスでは、スカラーの上書きのリテラルと index 代入の時間を確かめる（DRK-AT-02・DRK-AT-03）。VM だけが深度を読み直す形（最も深い値を浅い値で上書きするリテラル）の時間の受入基準は、`fix-vm-dict-literal-depth-settle` の `blocked` を解く再設計の受入基準に置く。それまでは冒頭の逸脱一覧の `retrack_dict` の行で追う。このスライスが done になっても、issue #374 の目標（時間と fuel の比を source の大きさに依らず保つ）は満たされない。満たされるのは、`fix-vm-dict-literal-depth-settle` も done になったときである。
    - 理由: kamonabe の回答は「depends_on を外し、先に設計・実装する」なので、このスライスは blocked のスライスを待たずに実装できる形でなければならない。`retrack_dict` の全 key の読み直しを直せば、スカラーの上書きのリテラルと index 代入では「読む key の数が 0」がこのスライスだけで成り立つ。深度を読み直す形の時間の原因は、VM の `DictInsert` → `index_set_impl` の `settle_child_depth` で、別の仕組みである。A は、このスライスで実際に成り立つ性質だけを決定的な counter と壁時計で確かめ（[マニフェスト](manifesto.md)原則 9）、触る仕組みを heap の delta 課金 1 つに保ち（原則 8、[開発ループ手順書](loop-runbook.md) §14.1）、issue #374 の 2 つの指示をどちらも落とさない。PR #447 の Q1=A の根拠（時間の確かめを、それが実際に成り立つスライスに置く）とも一貫する。原則 1・3 の未達はこのスライスが新しく作るものではなく、今ある逸脱として逸脱一覧で追う。
    - 採らなかった案: B（深度を読み直す形も含めて issue #374 の受入基準をすべてこのスライスに残す）は、VM の lowering を直さない限り満たせない。依存を外しても実装できない `ready` になり、kamonabe の回答と両立しない。満たすために lowering の直しを混ぜると、原則 1 で取り消した変更（PR #448）と同じ場所を再設計なしで触ることになり、原則 1 に反しうる。触る仕組みも 2 つになる。C（リテラルの時間の受入基準をこのスライスから外す）は、いま確かめられるスカラーの重複 key のリテラルの時間まで blocked のスライスへ送る。blocked のあいだ、issue #374 のリテラルの指示に対する確かめが 1 つも無くなる（原則 9）。
- **現状の不具合:** Dict の index 代入（tree の `src/builtin_core.rs` の index 代入、VM の `OpCode::SetIndex`）と VM の Dict リテラルの構築（`OpCode::DictInsert`）は、どれも `Value::index_set_impl`（`src/value.rs`）を通り、最後に `Value::retrack_dict` を呼ぶ。`retrack_dict` は heap の delta を求めるために全 key の byte 長を合計し直すので、1 回の挿入・上書きの時間が entry 数に比例する。index 代入で n 個の key を入れる構築は n² / 2 回の key の読みになり、既存の key を上書きするループは 1 反復ごとに n 個の key を読む（fuel は文・反復ぶんだけ）。設計の際の計測（main b8d22c8、debug build、既定の budget の CLI）では、2,000 個の key の Dict の 1 つの key を `while true` で上書きし続ける script は、tree で fuel の上限に届く前に 30 秒の実行 deadline で止まった。
- **実装範囲:**
  1. `retrack_dict` を、全 key を読まずに delta を求める形にする。§5.1 の式は entry 数と key の byte 長の合計の和なので、挿入の前後の差は次のとおり決まる: 新しい key の挿入は `+ 64 + key の UTF-8 byte 長`、既存の key の上書きは 0。`index_set_impl` の Dict の腕は `BTreeMap::insert` の戻り値（旧い値の有無）と挿入した key の byte 長を `retrack_dict` に渡し、`retrack_dict` は `old_bytes`（detach 後の `Tracked.bytes`）にその差を足した値を新しいサイズとする。和は今の `heap_size::dict_body` と同じく飽和加算にする（`u64::MAX` の境界で今の値と一致させる）。
  2. backing（`Tracked`）に field を足さない（key の byte 長の合計を別に持たない）。`Tracked.bytes` が今も §5.1 の式どおりの値を持つことを使う。`Tracked.bytes` を作る経路（`Tracked::new` を呼ぶ `new_dict`・`detach_dict`・heap の再計上の経路）は変えない。
  3. 課金の位置・順・値は変えない。新しい key の `+ 64 + byte 長` を `charge_heap` する位置（挿入の後）と、超過のときの `ControlStop`・`live_heap` / `peak_heap` は今と同じになる。`HEAP_ACCOUNTING_REVISION`・`fuel_accounting_revision`・`language_revision` は変えない。
  4. tree と VM は同じ `src/value.rs` の primitive を通るので、変更は両 backend に同時に効く（[開発ループ手順書](loop-runbook.md) §14.1 の「tree と VM を同じスライスに」）。呼び出し側（`src/builtin_core.rs`・`src/vm.rs`）は変えない見込みである。
  5. done にする実装 PR で、冒頭の逸脱一覧の `retrack_dict` の行を、このスライスで直した部分を除いて書き直す（VM の Dict リテラルの重複 key で起きる、課金しない深度の読み直しの時間が残ることと、その時間の受入基準の置き場所。下の DRK-AT-03 と Q1 の決定による）。
- **範囲外:**
  - VM の Dict リテラルの構築で、重複した key で最も深い値を浅い値に上書きしたときの深度の読み直し（`fix-vm-dict-literal-depth-settle`、`blocked`）。このスライスの後も、VM でその形のリテラルを評価するたびに「entry 数 × 上書きの回数」の読み直しが残る（課金しない。PR #349 の Q2=A の経緯と issue #374）。
  - スクリプトの index 代入・`pop` の深度の読み直し（課金済み。fix-value-depth-settle-quadratic）。時間は fuel に比例している。
  - COW の複製（`detach_dict` が共有中の backing を複製するときの key の byte 長の合計の読み直し）。複製は entry 数ぶんの fuel を先に払っている（fuel-bulk-charge-a）ので、時間は fuel に比例する。
  - List の delta 課金（`retrack_list` は要素数だけで決まり、もとから読み直さない）。
  - Dict の key の削除。今の言語に Dict の key を取り除く操作は無い。
- **想定の変更規模:** `src/` は 15〜40 行程度（`src/value.rs` の `retrack_dict` の signature と本体 10〜25 行、`index_set_impl` の Dict の腕の呼び出し 3〜10 行、doc）。テストは `src/value.rs` の unit test・`tests/` の統合テスト・`tests/vm_parity.rs` のケースで 150〜300 行。docs は本書の逸脱一覧の 1 行。触る仕組みは「値の表現の heap の delta 課金（Dict）」1 つ（tree と VM が同じ primitive を通る）。受入基準 5。§14.1（[開発ループ手順書](loop-runbook.md)）に収まる。
- **触る trust boundary と脅威:** [脅威モデル](threat-model.md) §6 の B1〜B6 の境界の検査は変えない。関わる脅威は、非信頼 script の負荷の制御（defense-in-depth）の側の TM-005（loop で CPU を占有する。fuel に比例しない時間）と TM-006（総 heap の上限。課金の値を変えずに保つ）である。TM-005 には DRK-AT-02・DRK-AT-03、TM-006 には DRK-AT-01・DRK-AT-05 と既存の TM-AT-06 が当たる。
- **受入基準:**
  - **DRK-AT-01（heap の課金の値は変わらない）:** 新しい key の挿入・既存の key の上書き（同じ key の繰り返し、空文字列の key、多 byte の UTF-8 の key を含む）の任意の列の後で、Dict の backing の `Tracked.bytes` が全 key から数え直した `heap_size::dict_body(entry 数, key の byte 長の合計)` と一致し、`live_heap` / `peak_heap` が変更前と同じである。共有中の backing への挿入（COW の複製の後）でも一致する。heap の上限ちょうど・1 byte 少ない上限で、新しい key の挿入が今と同じ位置で `BudgetExceeded(HeapBytes)` になる。tree と VM で同じ。確かめ方: `src/value.rs` の unit test（列を作って数え直しと比べる）と、両 backend の usage を比べる統合テスト。
  - **DRK-AT-02（既存の key の上書きの時間が key の数によらない）:** 既存の key の上書きと新しい key の挿入で、heap の delta を求めるために読む key の数が、Dict の entry 数に依らず 0 である（挿入した key 自身の byte 長だけを使う）。entry 数 10 と 10,000 の Dict で、1 回の上書き・挿入の読む数が同じになる。tree の index 代入、VM の `SetIndex`、VM の `DictInsert` の 3 経路で確かめる。あわせて、entry 数 50,000 の Dict の 1 つの key をスカラーで上書きし続ける `while true` の script が、確かめ用の budget（下の「壁時計の確かめの budget」）で `BudgetExceeded(Fuel)` の terminal で止まり、壁時計の上限（10 秒）以内に終わる（両 backend）。確かめ方: delta の計算が読む key の数を数える `cfg(test)` の counter を使う unit test と、in-process（`Evaluator::with_budget` / `Vm::with_budget`）で確かめ用の budget を与える壁時計のテスト。
  - **DRK-AT-03（issue #374 の、重複した key を含むリテラルをループで評価したときの時間）:** 重複した key を含む Dict リテラル（例: 1,000 個の key と、同じ key をスカラーで 1,000 回上書きする組）を `while true` で評価し続ける script が、両 backend で確かめ用の budget（下の「壁時計の確かめの budget」）の `BudgetExceeded(Fuel)` で止まり、壁時計の上限（10 秒）以内に終わる。VM でそのリテラル 1 つの評価で delta の計算が読む key の数が 0 である。確かめ方: DRK-AT-02 と同じ counter の unit test と、DRK-AT-02 と同じ in-process の壁時計のテスト。最も深い値を浅い値に上書きする形のリテラル（VM だけが深度を読み直す）の時間は、このスライスでは確かめない（範囲外。`fix-vm-dict-literal-depth-settle` の再設計の受入基準に置く。判断役が選択（PR #582）、Q1=A）。
  - **壁時計の確かめの budget（DRK-AT-02・DRK-AT-03）:** §3.1 の既定の予算（`BudgetConfig::standard`）から fuel の総量（`total_fuel`）だけを 2,000,000（既定の `DEFAULT_TOTAL_FUEL` 20,000,000 の 10 分の 1）に下げ、他の上限（heap・文字列の生成数・集合の要素数・deadline の 30 秒など）は既定のままにした budget を、`Evaluator::with_budget` / `Vm::with_budget` で与える。terminal が `BudgetExceeded(Fuel)` であることと、壁時計の上限（10 秒）以内に終わることを、tree と VM の両方で確かめる。CLI の subprocess の形（VDS-AT-02）にはしない。
    - **決定記録（判断役が選択（issue #584）、Q1=A）:** 初版の設計（PR #582）は「既定の budget で、VDS-AT-02 と同じ CLI の subprocess の形」としていた。実装役の計測（issue #584、debug build の CLI、既定の budget）では、entry 数 1 の Dict の上書きでも 10.4 秒（tree）・12.7 秒（VM）、DRK-AT-02 の形で修正後 19.5 秒・19.2 秒、DRK-AT-03 の形で修正後 11.1 秒・18.6 秒となり、修正の有無によらず 10 秒に届かなかった（既定の fuel は 20,000,000 で、スカラーの上書きの `while true` は 1 反復あたりの fuel が小さく反復の数が多い。VDS-AT-02 は 1 回の操作で読み直した子の数ぶんの fuel を払うので当たらない）。そこで fuel だけを 2,000,000 に下げ、in-process で両 backend を確かめる形に直した。課金の値・言語挙動・公開 API は変えない（確かめ方だけの変更）。
    - 理由: 確かめたい性質は「既存 key の上書きの時間が key の数によらない／時間が fuel に比例する」（kamonabe の回答 https://github.com/kamonabe1927/Tsumugi/issues/492#issuecomment-7254728210 、issue #374、冒頭の逸脱一覧の `retrack_dict` の行）で、「既定の fuel」と「CLI の subprocess」は確かめ方の形であって性質そのものではない。今の形は entry 数 1 でも 10 秒を超え、修正の良し悪しを区別できない。fuel を下げれば、修正後（2 秒前後）と修正前（1 反復で 50,000 個の key を読み、10 秒を大きく超えるか deadline の terminal になる）を余裕をもって区別でき、時間の確かめを残せる。fuel はホストが `with_budget` で与える予算で既定値に限らない（[マニフェスト](manifesto.md)原則 3、§4.1）。両 backend で同じ確かめをする（原則 5）。再現可能なテストで裏付ける（原則 9）。DRK-AT-02・03 の counter の unit test（決定的な量）と組になる点は、PR #447 の決定（環境に左右される壁時計だけに頼らない）とも一貫する。
    - 採らなかった案: B（CLI の subprocess と既定の budget のまま、壁時計の上限を 60 秒に上げる）は、修正後でも 1 ケース 20 秒前後で上限に対する余裕が 3 倍しかない。PR #577 の `Test (macos-latest)` が同じ形（VDS-AT-02 の Dict の往復）の壁時計で落ちた経緯があり、遅いランナーで不安定になりうる（原則 9）。テスト全体の時間も延びる。C（壁時計の確かめをやめ、counter だけで確かめる）は、kamonabe の回答の「上書きの時間が key の数によらないこと」と issue #374 の「時間が fuel に比例する」を時間で裏付けるものが残らない。counter は読む key の数しか見ないので、別の経路で時間が延びても気づけない（原則 1・3 の負荷の最悪値の制御を計測で裏付ける原則 9 に反しうる）。
  - **DRK-AT-04（tree と VM の差分テスト）:** [開発ループ手順書](loop-runbook.md) §6.7 の差分テスト（`tests/vm_parity.rs`）に、index 代入で Dict を作って既存の key を上書きするケースと、重複した key を含む Dict リテラルのケースを足し、値・出力・fuel・budget の各カウンタ・heap の軸で tree と VM が一致する（`KNOWN_DIFFS` は増えない）。確かめ方: `tests/vm_parity.rs`。
  - **DRK-AT-05（ほかの観測は不変）:** 既存のテスト一式（VDS-AT-01..04、VND-AT-01..05、`tests/scaling.rs`、golden fixture を含む）が期待値の変更なしで通る。確かめ方: 既存のテスト一式。

### fix-host-function-call-charge 実装スライス（登録 host function の呼び出しを host call として回数・byte と HostCost で課金し、引数・結果の value unit 数を課金つきの走査で求める）

> 状態: **未実装**（設計のみ。本小節は設計時点の記録）。進捗は [`slices.toml`](slices.toml) の `fix-host-function-call-charge` を正とする。loop:drift #420 の D-108（issue #364 の補足）で冒頭の逸脱一覧に載せた「登録 host function（同期・cooperative）の呼び出しは host-call 回数と request/response の byte を課金しない」行を解消する。[Capability Model仕様](capability-model.md) の逸脱一覧の `HostCost` の行（§11.2）も、判断の候補 Q2 の推奨案（A）なら同じスライスで解消する。後続の audit-host-function-scope（[決定性・実行時監査仕様](determinism-and-audit.md) の小節）の前提 2 つ（PR #764 の Q1=A: triple を出す呼び出しがその前に `max_host_calls` に数えられていること、issue #773 の Q12=A: sink の有無と `AuditValuePolicy` によらず引数ごと・結果の value unit 数を課金つきの走査で 1 回だけ求めて evaluator に残すこと）をこのスライスで満たす。判断の候補 Q1〜Q3 を設計 PR #785 に出し、判断役が Q1〜Q3 = A を選択した（PR #785）。PR #785 は審査で `判定: 疑いあり`（原則 3・5。小節が登録 host function を呼ぶ既存の実行の fuel を増やすのに `fuel_accounting_revision` の扱いを書かず、HFC-AT-05 が版 7 の期待値を変えずに通るとしていた）となって閉じ、needs-design issue #786 で判断役が Q1 = A（このスライスで版を 7 → 8 に上げる）を選択した。本小節は PR #785 の小節に issue #786 の判断を反映して設計し直したもの（設計し直しの PR #789）である。下の実装範囲・受入基準はその形で書いた。選んだ内容と理由は下の「決定記録」に書く。

設計時点（main `a898587`。設計し直しの時点の main `682ec6a` でも `git diff a898587 682ec6a -- src tests` は空で、下の行番号はそのまま当たる）の事実（`src/eval.rs` の `apply_host_call`・`start_cooperative_call`・`finish_cooperative_result` の呼び出し元を grep し、`charge_host_call_request` の呼び出し元を `src/` 全体で grep して突き合わせた）:

- 同期の登録 host function: `prepare_call`（`src/eval.rs:4471-`）の登録名の分岐（`:4503-4517`）が invocation の fuel（5）→ 引数を左から右に評価 → `apply_host_call`（`:4550-4575`）の順に進む。`apply_host_call` は host call attempt の fuel（10、`:4559`）→ `resolve_host_call`（`src/host_function.rs:554-`。capability → arity の順に検査し callback を呼ぶ）→ 結果の `track_result`（heap 課金）だけを行い、`charge_host_call_request`・`charge_host_response_bytes` を呼ばない。
- cooperative の登録 host function: `eval_cooperative_call`（`src/eval.rs:4670-4689`）が invocation の fuel → 引数の評価 → `start_cooperative_call`（`:4693-`）で、host call attempt の fuel（`:4702`）→ `resolve_cooperative_call`（capability / arity）→ `start`。`Ready` と resume（`:4677-4680`、式 frame の `:3044`）の結果は `finish_cooperative_result`（`track_result` だけ）を通る。`CapabilityCallContext` には `remaining_request_bytes`・`remaining_response_bytes` を渡す（`CapabilityCallContext::new(` の `:4724-4732`。2 つの残量は `:4728-4729`）が、どちらの byte も台帳に commit しない。
- 式 frame（tree-expr-continuation-e3）の経路は `src/eval.rs:3105-3106` で同じ `apply_host_call`・`start_cooperative_call` を呼ぶ。登録 host function の課金点はこの 2 関数と `finish_cooperative_result` の 3 か所に集まっている。
- `charge_host_call_request`（`src/budget.rs:2146`）の呼び出し元は filesystem builtin・`env`・`now`・`exit`・`input`（`src/builtin.rs:262`・`:497`・`:532`・`:699`、`src/vm.rs:4131`・`:4383`・`:4416`・`:4460`）だけで、`src/eval.rs` には無い。`charge_host_response_bytes` は `src/budget.rs:2206`。
- `HostCost`（`src/host_function.rs:79-100`）の 4 つの field は既定値（すべて 0・`None`）と validation の外で参照されない（[Capability Model仕様](capability-model.md) の逸脱一覧の行どおり）。
- `value_units`（`src/host_function.rs:169-193`）は fuel も chunk ごとの確認も無い再帰で、overflow は飽和する。呼び出し元は `redact`（`:138-152`）だけで、`redact` の呼び出し元はテストだけである（実行の経路に無い）。
- VM は登録 host function を持つ engine を build で拒否する（`src/embedding.rs:263`・`:476-`）。登録 host function の経路は tree だけにある。
- 既存テストの fuel の期待値: 登録 host function を使うテスト（`tests/sync_run_host_call.rs`・`tests/resumed_host_call_leak.rs`・`tests/scheduler_api.rs`・`tests/engine_api.rs`・`tests/host_function_arity_error.rs`、`src/eval.rs` の `#[cfg(test)]` の host function のテスト）を `committed.fuel`・`host_calls` で grep した。`tests/sync_run_host_call.rs` の `completed_value_is_injected_and_following_statement_runs_once`（`:339-381`）は経路（`paths()`、`:284-286`: sink なし・あり・あり + 小さい slice）ごとのループの中で `fuels` を作り直し（`:341-342`）、同じ経路の中で待ちの長さ（after = 0, 1, 40）どうしの fuel の一致を比べる（`:377-380`。経路どうしの fuel を比べるテストはこのファイルに無く、`fuel(` の呼び出しは `:361` だけ。PR #789 のレビューの指摘 1 で直した）。`src/eval.rs` の `e3_host_function_*`（`:6907`・`:7103`）は強制 yield と同期経路の一致を比べるだけで、登録 host function を呼ぶ実行の fuel・`host_calls` の絶対値を固定するテストは無かった。このスライスで fuel と `host_calls` が増えても、これらの期待値は変わらない（比べる両側が同じだけ増える）。`src/host_function.rs` の `value_units`・`redact` のテスト（`:910-`）は関数を残すので変わらない。
- 会計の版（issue #786 の Q1=A のために main `682ec6a` で確かめた。探し方: `src/`・`tests/` 全体を `fuel_accounting_revision`・`FUEL_ACCOUNTING_REVISION`・`UnsupportedFuelAccountingRevision` で grep し、当たった箇所のうち版の値を書いているものを読んだ。版を `7`・`8` の数値だけで書き、これらの語を含まない箇所は拾えないので、実装 PR で `cargo test` が赤になったものも同じ扱いにする）: 版の定数は `src/budget.rs:50` の `FUEL_ACCOUNTING_REVISION`（7）で、`BudgetConfig::validate`（`:585-588`）がそれ以外を `ConfigError::UnsupportedFuelAccountingRevision` で拒否する。`BudgetConfig::standard`（`:417`）と `for_legacy`（`:455`）は定数を使う。版 7 を値として書いている既存テストは `tests/audit_core.rs:218-219`（`ExecutionStarted` と `BudgetConfig` の版）、`tests/differential.rs` の `fbcb_at_05_revision_current`（`:3039`。旧版の列 `[3, 4, 5, 6]`）・`fbcb2_at_05_revision_and_default_total_fuel`（`:3419`）・`fbcb3_at_05_revision_7_and_default_total_fuel`（`:4259`）、`tests/integration.rs` の `f2c_at_04_explicit_fuel_revision_7_matches_default`（`:4358-`。版 7 を明示して受理、旧版の列 `[1, …, 6]`）、`src/budget.rs` の単体テスト（`:3076` の既定 7、`:3137` は 8 を未受理の版として使う）である。版の値を書いた doc とコメントは `src/budget.rs:42-50`・`:311`・`:352`・`:371`・`:576`、`src/embedding.rs:2415`。`src/audit.rs` の encode のテスト（`:3391`・`:5650`・`:5734`・`:5785`）は版の値を field の中身として使うだけで、受理の検査を通らないので変わらない。既定 `total_fuel` は 20,000,000（`src/budget.rs:58`）で、代表 script 集合（「F-2 実装スライス」小節）は登録 host function を使わないので、版 8 の課金でも各 script の消費 fuel は変わらない見込みである（実装 PR で測って確かめる）。

- **実装範囲**（tree だけ。上の 3 か所に当て、同期と cooperative で同じ順序にする）:
  - **引数の走査**: 引数の評価の後・host call attempt の fuel の後に、引数ごとの value unit 数（[Capability Model仕様](capability-model.md) §11.2 規則3）を、§4.1 の「collection element を走査」の 1 / node の fuel を払いながら 1 回だけ求める。256 node ごとの chunk の前に fuel と cancel / deadline を確認し、合計は checked で足して overflow は `BudgetExceeded(Fuel)` にする。同じ走査で request の byte（Q1=A: 引数の値に含まれる Str の UTF-8 byte 長の合計。Dict の key を含む。[Capability Model仕様](capability-model.md) §11.2 規則6）を求める。求めた引数ごとの value unit 数と合計は evaluator の呼び出しごとの状態に残し（形と名前は実装に任せる。audit-host-function-scope が読む）、`value_units`・`redact` は実行の経路から呼ばない。
  - **回数と request の byte**（Q3=A）: 引数の走査の直後、capability 判定（`resolve_host_call`・`resolve_cooperative_call`）の前に `charge_host_call_request(request_bytes, ExecutionPhase::Run)` を払う（§6.1。未 grant・arity の誤りでも count と request の byte を払う。filesystem builtin・`env` などと同じ位置関係）。
  - **HostCost の fuel**（Q2=A）: capability と arity の検査を通った後・callback / `start` の前に、`base_fuel + per_argument_fuel × 引数の数 + per_value_unit_fuel × value unit の合計` を checked で求めて 1 回で払う（overflow は `BudgetExceeded(Fuel)`。§11.2 規則2）。
  - **結果の走査と response の byte**（Q1=A・Q2=A）: 結果（同期の戻り値、cooperative の `Ready(Ok)` と resume の結果）を `track_result` より前に引数と同じ課金つきの走査でたどり、value unit 数と response の byte（結果の値に含まれる Str の UTF-8 byte 長の合計。Dict の key を含む）を求めて evaluator に残す。response の byte が descriptor の `max_result_bytes` と execution の残量の小さい方を超えたら、§6.1 のとおり `BudgetExceeded { resource: HostResponseBytes }`（catch 不能）にし、値を script へ渡さない。超えなければ `charge_host_response_bytes` を払い、そのあと今と同じ `track_result` を通す。cooperative の resume では回数・request の byte・HostCost の fuel を払い直さない（`start` の時に払い済み）。
  - 課金の順序は「invocation → 引数の評価 → host call attempt → 引数の走査 → count・request の byte → capability → arity → HostCost の fuel → callback / `start` → 結果の走査 → response の byte → `track_result`」にそろえる。回数を capability 判定の前に払うのは §6.1 に従う。[次期意味論・実装決定](semantic-decisions.md) §3.7 の host function の行（symbol/arity → capability → host-call 回数 budget → 引数）との差（回数と capability の順、arity と引数の評価の順）と、[Capability Model仕様](capability-model.md) §11.2 規則2 の「grant後・callback前にfuel/host-callを課金する」との差（回数は grant の前に払う。fuel の `HostCost` は規則2 どおり grant の後）は、同書の逸脱一覧の D-107 の行と同じ原因として残し、その行を解消するときに扱う（PR #785 の判断の「設計で守ること」、PR #785 のレビューの指摘 2）。
  - `HostCost`・`apply_host_call`・`start_cooperative_call`・`finish_cooperative_result` の doc とコメント（「Phase 2 では課金に使われない」など）を、上の形が分かる記述に直す。
  - **版**（issue #786 の Q1=A）: `fuel_accounting_revision` を 7 → 8 にし（`src/budget.rs:50` の `FUEL_ACCOUNTING_REVISION`）、受理する版を `8` だけにする（`7` 以下は execution 作成前に `ConfigError::UnsupportedFuelAccountingRevision` で拒否する。§3.1 の「課金表を変える変更は 1 つ上げ、同時に受理する版を新版だけへ更新する」）。`BudgetConfig::standard` は `8` になる。上の引数・結果の走査の 1 / node（§4.1 の「collection element を走査」）と request / response の byte の UTF-8 payload の `ceil(bytes / 64)`（§4.1 の「UTF-8 payload を scan・copy・encode/decode … host payload に適用」）は、§4.1 の表の課金をこれまで課金していなかった箇所に当てる charge point の追加で、`HostCost` の fuel も含めて、登録 host function を呼ぶ同じ script・入力の fuel が変わるからである（既にある種類の課金を一覧の外の箇所に足した fuel-bulk-charge-b2 も版を 5 → 6 にした）。既定 `total_fuel` は先例（fuel-bulk-charge-b2・b3 の「版」の項）と同じく、代表 script 集合（「F-2 実装スライス」小節）を版 `8` で測り、通る最小の切りの良い値にする（今の 20,000,000 で通るなら変えない。上の事実のとおり、代表 script 集合は登録 host function を使わないので通る見込み）。各 script の消費 fuel を実装 PR 本文に記録する。`language_revision`・`heap_accounting_revision` は変えない。版の値を書いた doc とコメント（上の事実の `src/budget.rs`・`src/embedding.rs` の箇所）を `8` に直し、`FUEL_ACCOUNTING_REVISION` の doc の経緯に「fix-host-function-call-charge で登録 host function の引数・結果の走査と request / response の payload と `HostCost` の fuel を足して 8 にした」を書き足す。
  - **文書**（done にする実装 PR）: 本書 §3.1 の表の `fuel_accounting_revision` の値と本文の現在版（版 `8` で足したものを、版 `7` までの列挙の後に書き足す）、§4.1 の表の「collection element を走査・copy・生成」の備考の例に登録 host function の引数・result の走査を足す（表の行と課金値は変えない。host payload は「UTF-8 payload」の行の備考にすでにある）、[次期意味論・実装決定](semantic-decisions.md) の fuel の論理課金点（「値は … §4.1 の版 7 の表」の行）の版を合わせる。
  - done にする実装 PR で、本書の逸脱一覧の登録 host function の行を削除し、走査の chunk 境界で yield しない分を §4.2 の有界な超過の行として足す（issue #773 の Q12=A）。[Capability Model仕様](capability-model.md) の逸脱一覧の `HostCost` の行を削除する。byte の数え方は、この設計 PR で同書 §11.2 に規則6 として書き足した（Q1=A）。
  - 同じ done の実装 PR で、本書の逸脱一覧の §4.1 の行（「登録 host function の引数・結果の変換と監査の値の serialize … も課金していない」の行）から「登録 host function の引数・結果の変換」を課金していない側から外し、課金済みの正の一覧に引数・結果の走査の 1 / node と request / response の byte の UTF-8 payload の fuel（`ceil(bytes / 64)`）と `HostCost` の fuel を（fix-host-function-call-charge、版 `8`）として足し、備考の延期先の「登録 host function の serialize は fix-host-function-call-charge」を直す（監査の値の serialize は audit-host-function-scope・未設計のまま残す。PR #785 のレビューの 2 周目の指摘 1）。
  - 同じ done の実装 PR で、[Capability Model仕様](capability-model.md) の逸脱一覧の D-107 の行に「登録 host function の host-call 回数と request の byte は [実行予算・協調実行仕様](execution-control.md) §6.1 に従い capability 判定の前に払い、§11.2 規則2・[次期意味論・実装決定](semantic-decisions.md) §3.7 の位置（grant の後）と違う」旨を書き足す（Q3=A。実装の前に書くと現在の状態とずれるので done PR で行う。PR #785 のレビューの 2 周目の指摘 2）。
- **範囲外**:
  - 監査の host-call triple と、descriptor の `AuditValuePolicy` の適用（audit-host-function-scope。このスライスを `depends_on` に持つ）。このスライスは監査の event の種類・順序を変えない（`BudgetCharged` に課金が増えるのは下の「課金の変化」）。
  - arity の検査を引数の評価の前に移すことと、capability と arity の順の入れ替え（[Capability Model仕様](capability-model.md) の逸脱一覧の §11.2 の行、loop:drift #420 D-107）。その差は今のまま残り（Q3=A）、arity の誤りの呼び出しも count と request の byte を払う。
  - 走査の chunk 境界での slice yield。chunk の前に fuel・cancel・deadline を確認するだけで、yield 可能点にはしない（issue #773 の Q12=A。上の逸脱一覧の行）。
  - callback が返した値の深度の検査（[脅威モデル](threat-model.md) TM-007 の残余）、callback 内部の資源消費（TM-005 の残余）、cooperative の `HostCallTicket` の `Send + Sync`（逸脱一覧の D-114 の行）。
  - VM。登録 host function を持つ engine は VM で build できない（上の事実）ので、[開発ループ手順書](loop-runbook.md) §14.1 の tree と VM の同時の変更と差分テストは当たらない。VM に host function を入れるとき（[Capability Model仕様](capability-model.md) の逸脱一覧の §17 の行）に同じ課金を当てる。
- **課金の変化**: 登録 host function の呼び出し（grant の有無・arity の誤りによらず）が `host_calls` に 1 ずつ数えられ、`max_host_calls`（既定 10,000）を超えると catch 不能の `BudgetExceeded(HostCalls)` で止まる。引数と結果の走査の 1 / node の fuel、request / response の byte（Q1=A）と、その byte に応じて `charge_host_call_request`・`charge_host_response_bytes`（`src/budget.rs:2142`・`:2201`）が払う UTF-8 payload の fuel（`ceil(bytes / 64)`、§4.1）、descriptor の `HostCost` の fuel（Q2=A。既定値 0 の descriptor では 0）が増える。cancel・deadline は走査の chunk の前でも観測される。この fuel の変化は `fuel_accounting_revision` を 8 に上げて示す（issue #786 の Q1=A。上の「版」の項）。版 8 の execution は `ExecutionStarted` と `BudgetConfig` の `fuel_accounting_revision` が 8 で、版 7 を指定した config は execution 作成前に拒否されるので、同じ script・入力で fuel が変わったことは版の値で観測でき、版 7 のまま fuel が変わることは無い。登録 host function を呼ばない実行の fuel・usage は版 8 でも変わらない。
- **着手順（`order`）**: 123 のまま（audit-host-function-scope の `order` 126 より前。PR #764 の Q1=A）。
- **想定の変更規模**: `src/` 約 210〜470 行（`src/eval.rs` の 3 か所の課金と呼び出しごとの状態 約 80〜180 行、課金つきの走査（`src/host_function.rs` または `src/budget.rs`）約 80〜180 行、`HostCost`・doc とコメント 約 20〜60 行、版の定数と版の値を書いた doc 約 10〜20 行）。触る仕組みは登録 host function の呼び出しの課金 1 つ（tree だけ。版の bump はその課金の変更に伴うもので、先例の fuel-bulk-charge-a〜b3 と同じく別の仕組みに数えない）。テストは新しい `tests/host_function_call_charge.rs` に 300〜600 行と、evaluator に残した数を読む `src/eval.rs` の `#[cfg(test)]`、版の期待値の更新（上の事実の 4 ファイル）。受入基準 5。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **触る trust boundary と脅威**: B3（host function registry / callback）と B2（capability dispatcher）。課金は callback・`start` の前に足し、認可の判定そのものは変えない（既存の CAP-AT-19〜21）。[脅威モデル](threat-model.md) TM-005（host call の連打。未 grant の呼び出しを `try` / `catch` で回す形を含む、TM-016）→ HFC-AT-01、TM-013（cost の迂回。Phase 3 で cost を callback 前に課金）→ HFC-AT-03、TM-006・TM-018（host result の大量生成）→ HFC-AT-02、TM-008（大きな値の走査中の cancel・deadline）→ HFC-AT-04。
- **受入基準**:
  - **HFC-AT-01（回数は capability 判定の前）**: 同期と cooperative の登録 host function のそれぞれで、grant した呼び出し・未 grant の呼び出し・arity の誤りの呼び出しが 1 回ごとに `BudgetUsage` の `host_calls` を 1 増やす。未 grant の呼び出しを `try` / `catch` で囲んでトップレベルと関数本体の中で回す script は、`max_host_calls` を N にしたとき N 回目まで catch でき、N+1 回目で catch 不能の `BudgetExceeded(HostCalls)` で止まり、上限に達した後の呼び出しで callback / `start` が呼ばれない（呼び出し回数を数えるテスト用 host function）。確かめ方: `tests/host_function_call_charge.rs` の統合テスト。
  - **HFC-AT-02（request / response の byte と結果の上限）**: 引数・結果の値に含まれる Str の UTF-8 byte 長の合計（Dict の key を含む。Int だけの List は 0）だけ、呼び出しごとに `host_request_bytes`・`host_response_bytes`・`host_call_bytes` が増える（未 grant は response 0）。`max_host_request_bytes` を超える引数の呼び出しは callback 0 回で止まる。結果の byte が `max_result_bytes` または execution の残量を超える呼び出しは callback 1 回のあと `BudgetExceeded { resource: HostResponseBytes }` で止まり、値は script に渡らない（同値なら execution の上限を primary、§6.1）。cooperative の `Pending` → resume は response の byte を 1 回だけ払い、`host_calls` を 1 回だけ数える。確かめ方: 同じファイルの統合テスト。
  - **HFC-AT-03（HostCost の fuel）**: `base_fuel`・`per_argument_fuel`・`per_value_unit_fuel` を 0 でない値にした descriptor で、grant した呼び出しの committed fuel が既定値の descriptor の同じ呼び出しより `base + per_arg × 引数の数 + per_unit × value unit の合計` だけ多い。未 grant と arity の誤りの呼び出しはこの fuel を払わない。この fuel で total fuel を超える呼び出しは callback 0 回で `BudgetExceeded(Fuel)` になる。確かめ方: 同じファイルの統合テスト。
  - **HFC-AT-04（課金つきの走査と残す数）**: 引数と結果の走査が 1 / node の fuel を払う（要素 n 個の List の引数で fuel が n に比例して増える）。走査の途中で cancel・deadline が来ると callback 前に `Cancelled`・`DeadlineExceeded` で止まる（256 node を超える引数）。evaluator に残した引数ごと・結果の value unit 数が §11.2 規則3 の値（`value_units` と同じ値）で、監査 sink の有無と `AuditValuePolicy`（`Omit`・`TypeOnly`・`LengthOnly`）によって fuel と数が変わらない。確かめ方: `src/eval.rs` の `#[cfg(test)]` の単体テストと、3 経路（`Engine::run`・`run_audited`・`run_audited` + 小さい slice。`tests/sync_run_host_call.rs` の `paths()` と同じ組）で同じ script の committed fuel と `BudgetUsage` の host の値（`host_calls`・`host_request_bytes`・`host_response_bytes`）が一致することを新しく比べる統合テスト（`tests/host_function_call_charge.rs` または `tests/sync_run_host_call.rs` に足す。今ある比較は同じ経路の中の待ちの長さどうしだけなので、経路どうしの比較はこのスライスで足す）。evaluator に残した value unit 数は `ExecutionContext` の private な field（`src/embedding.rs:2513` の `evaluator`）の中にあり、本スライスは読む公開 API を足さないので、残した数が §11.2 規則3 の値であることと、3 経路・監査 sink の有無・`AuditValuePolicy` で変わらないことは、evaluator を読める `src/embedding.rs` または `src/eval.rs` の `#[cfg(test)]` の単体テストで確かめる（PR #789 の再レビューの指摘 1）。
  - **HFC-AT-05（版 8 と既存の挙動）**: `BudgetConfig::standard` の `fuel_accounting_revision` は `8` で、`7` は execution 作成前に `UnsupportedFuelAccountingRevision(7)` で拒否され、登録 host function を呼ぶ execution の `ExecutionStarted` と `BudgetConfig` の版が `8` である。既定 `total_fuel` で代表 script 集合が両 engine で成功し、各 script の消費 fuel を実装 PR 本文に記録する。既存テストのうち変えてよい期待値は、版の値を書いたものだけである: 上の「設計時点の事実」の会計の版の項に挙げたテスト（`tests/audit_core.rs`・`tests/differential.rs`・`tests/integration.rs`・`src/budget.rs` の単体テスト。この 4 ファイルに限らず、版の値を書いたテスト全体）の版 7 → 8、旧版の列への `7` の追加、未受理の版の例の `8` → `9`（`src/budget.rs:3137`）。テスト名に版を含むもの（`fbcb3_at_05_revision_7_and_default_total_fuel`・`f2c_at_04_explicit_fuel_revision_7_matches_default`）は名前を変えてもよい。それ以外の期待値は変えない: 上の事実に挙げた既存テスト（`tests/sync_run_host_call.rs`・`tests/resumed_host_call_leak.rs`・`tests/scheduler_api.rs`・`tests/engine_api.rs`・`tests/host_function_arity_error.rs`、`src/eval.rs` と `src/host_function.rs` の host function のテスト）と、filesystem builtin・context builtin の課金のテスト（`tests/fs_builtin_host_call_charge.rs` ほか）、fuel の値を持つ既存テストは、版以外の期待値の変更なしで通る（上の事実のとおり登録 host function を呼ぶ実行の fuel の絶対値を固定するテストは無く、host function を登録しない実行の fuel・usage は変わらない）。確かめ方: 版の検査は `tests/host_function_call_charge.rs` の統合テストと、更新した既存の版のテスト。ほかは既存のテスト一式。
- **決定記録（判断役が選択（PR #785）。Q1=A・Q2=A・Q3=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/785#issuecomment-7794009677 、決定 https://github.com/kamonabe1927/Tsumugi/pull/785#issuecomment-7794035640 。
  - **Q1 = A**（request / response の byte の数え方）: 引数・結果の値に含まれる Str の UTF-8 byte 長の合計（Dict の key を含む）を、value unit と同じ 1 回の走査で求め、[Capability Model仕様](capability-model.md) §11.2 に規則6 として書き足した。理由: §6.1 は byte を「host 境界で実際に受け渡す UTF-8 または binary payload の長さ」と定め、登録 host function は serialize せず Value を渡すので、この合計が定義に最も近い。§11.2 規則4 の `max_result_bytes` と §6.1 の「descriptor 上限と execution 残量の小さい方」に比べる量ができ、TM-006・TM-018 の host result の byte 上限が登録 host function にも効く（原則 3）。Str を含まない値の byte は 0 になるが、走査の 1 / node の fuel と `track_result` の heap 課金で有界のままである。採らなかった案: B（byte を 0 にして回数だけ数える）は `host_response_bytes` と `max_result_bytes` が効かないまま残り原則 3 に反しうる（`env`・`now` の先例は payload の無い呼び出しの話）、Q2=A とも組めない。C（value unit 数を byte とする）は node の数を byte の counter に入れ、filesystem builtin などの byte と単位が混ざる（原則 7）。
  - **Q2 = A**（`HostCost` を含める）: `base_fuel`・`per_argument_fuel`・`per_value_unit_fuel` の fuel と `max_result_bytes` の検査を本スライスに含めた。理由: 同じ 3 か所と同じ走査の結果（value unit 数・response の byte）を使い、分けると同じ関数を 2 回直す。想定の規模は [開発ループ手順書](loop-runbook.md) §14.1 に収まり、TM-013（cost の迂回）を残さない（原則 3）。既定値の descriptor では fuel 0・上限なしで、既存の実行の課金は Q2 では変わらない。採らなかった案: B（別スライスに分ける）は 1 PR が小さくなるが、A でも §14.1 に収まり、TM-013 と `max_result_bytes` の逸脱が別スライスの順番まで残る。
  - **Q3 = A**（回数・request の byte の位置）: 今の順序のまま、host call attempt の fuel と引数の走査の後・capability 判定の前に払い、未 grant・arity の誤りの呼び出しも数える。D-107 は範囲外のまま残す。理由: §6.1（capability 判定の前に `host_calls += 1`、拒否でも count と request bytes を課金）に従い、filesystem builtin と `env` の位置関係と同じになる。未 grant の呼び出しを `try` / `catch` で回す形（TM-005・TM-016）が `max_host_calls` で止まる（原則 3・6）。採らなかった案: B（D-107 も直す）は引数の評価順という言語の挙動の変更を課金の fix に混ぜ、触る仕組みが 2 つになり、§3.7 と §6.1 のどちらを直すかの判断が別に要る。
  - **設計で守ること**: §6.1 と [次期意味論・実装決定](semantic-decisions.md) §3.7 の回数と capability の順の食い違いは本スライスでは解消しない。本スライスは §6.1 に従い、§3.7 との差は D-107 の行と同じ原因として残し、その行の解消のときに扱う（上の実装範囲の順序の項）。[Capability Model仕様](capability-model.md) §11.2 規則2 の「grant後・callback前に…host-callを課金する」と回数の位置の差も同じ扱いにする（PR #785 のレビューの指摘 2 で足した）。
- **決定記録（判断役が選択（needs-design issue #786）。Q1=A）**: 審査の疑い https://github.com/kamonabe1927/Tsumugi/pull/785#issuecomment-7794198769 、判断の候補 https://github.com/kamonabe1927/Tsumugi/issues/786#issuecomment-7794208355 、決定 https://github.com/kamonabe1927/Tsumugi/issues/786#issuecomment-7794233456 。
  - **Q1 = A**（`fuel_accounting_revision` の扱い）: このスライスで版を 7 → 8 に上げ、受理する版を 8 だけにする（上の実装範囲の「版」の項、HFC-AT-05）。理由: §3.1 は「課金表を変える変更（charge point の追加・課金値の変更）はこの値を 1 つ上げ、同時に受理する版を新版だけへ更新する」と定め、このスライスが足す引数・結果の走査の 1 / node と request / response の byte の `ceil(bytes / 64)` は §4.1 の表の行そのものを新しい箇所に当てる charge point の追加である（既にある種類の課金を一覧の外の箇所に足した fuel-bulk-charge-b2 も版を 5 → 6 にした）。版を上げれば、同じ script・入力で fuel が変わったことを `ExecutionStarted` と `BudgetConfig` の版で観測でき（原則 7）、版 7 のまま資源消費が黙って変わること（原則 3・5）が無くなる。版の値は既存の config field で、旧版の拒否は §3.1 が定める挙動（alpha は後方互換を保証しない）なので、スライスの目標・課金の内容・言語の挙動・公開 API は変えない。採らなかった案: B（版を上げず、登録 host function の課金は課金表の外だとする）は、走査と payload の fuel が §4.1 の表の行で、`charge_host_call_request`・`charge_host_response_bytes` が払う `ceil(bytes / 64)` も `HostCost` ではなく課金表の課金なので（`src/budget.rs:2142-2143`・`:2201-2202` の doc「UTF-8 payload、版 `4` から」）「課金表の外」とは言えず、版 7 のまま fuel が変わる疑いが残る（原則 3・5 に反しうる）。C（走査と byte の課金を外し、版の変更を後続に回す）は、§6.1 の byte と `max_result_bytes` が登録 host function に効かないまま残り（原則 3）、PR #785 の Q1=A・Q2=A と issue #773 の Q12=A（value unit 数を課金つきの走査で求める）を戻すことになり、残す `HostCost` の fuel の版の問いも残る。
  - **設計で守ること**（issue #786 の決定に書かれたもの）: 版 7 を書いた期待値は `tests/audit_core.rs`・`tests/differential.rs` だけでなく `tests/integration.rs` と `src/budget.rs` の単体テストにもあるので、HFC-AT-05 の「版の期待値だけを変える」の対象を版を書いたテスト全体として書いた（上の事実の会計の版の項）。既定 `total_fuel` は fuel-bulk-charge-b2 の「版」の項と同じく版 8 で代表 script 集合を測り、通るなら変えないと書いた（上の「版」の項）。
- **決定記録（判断役が選択（PR #791）。Q1=A）**: レビューの指摘 https://github.com/kamonabe1927/Tsumugi/pull/791#issuecomment-7825118654 、決定 https://github.com/kamonabe1927/Tsumugi/pull/791#issuecomment-7825143363 。
  - **Q1 = A**（HFC-AT-05 の「変えてよい期待値」の例外）: `tests/embed_host_example.rs` の EHX-AT-01 が固定する監査の `BudgetCharged` の件数を 10 → 11 にすること（登録 host function `double` の呼び出しが `HostCalls` を払い、その `BudgetCharged` が 1 件増える）を、HFC-AT-05 の「変えてよい期待値」に含める。理由: 上の範囲外の項は「`BudgetCharged` に課金が増えるのは下の『課金の変化』」とし、課金の変化の項は登録 host function の呼び出しを `host_calls` に 1 ずつ数えるとしているので、件数の増加はこの小節が予告した結果そのものであり、HFC-AT-05 の「版以外は変えない」は設計時点の事実の列挙（`committed.fuel`・`host_calls` で grep した 5 ファイル）に EHX-AT-01 が入っていなかったための書き漏れである。[決定性・実行時監査仕様](determinism-and-audit.md) §7.3 は Terminal の usage と全 `BudgetCharged` の delta の突合を求めるので、数えた host call の課金は `BudgetCharged` に出る（原則 7・3）。filesystem builtin の `HostCalls` も既に `BudgetCharged` に出ており、登録 host function も同じ見え方になる（原則 5）。同じ期待値は fix-heap-charge-audit-notify（8 → 9）・audit-host-boundary-scope（9 → 10）でも課金の通知が増えるたびに上げてきた。採らなかった案: B（`HostCalls` の課金を `BudgetCharged` に通知しない）は §7.3 の突合を崩し、数えた host call が監査に出なくなり（原則 7 に反しうる）、filesystem builtin と見え方が分かれる（原則 5）。
  - **設計で守ること**: 例外は EHX-AT-01 の `BudgetCharged` の件数（10 → 11）だけである。HFC-AT-05 の「それ以外の期待値は変えない」はそのまま残し、ほかの既存テストの期待値・event の種類と順序・EHX-AT-01 の filter には広げない。小節の本文（設計時点の記録）は書き換えない。

### budget-reservation-settle 実装スライス（`reserve` が reservation を返し、`commit` / `refund` で settle し、未 settle の drop を `InternalFailure(UnsettledReservation)` にする）

> 状態: **実装済み**（本小節は設計時点の記録）。進捗は [`slices.toml`](slices.toml) の `budget-reservation-settle` を正とする。loop:drift #373 の D-70 で未実装範囲に載せた §7 の reservation の行を解消する。判断の候補 Q1〜Q4 を設計 PR #822 に出し、判断役が Q1〜Q4 = A を選択した（PR #822）。下の実装範囲・受入基準はその形で書いてある。選んだ内容と理由は下の「決定記録」に書く。実装 PR #826 は審査の疑い（原則 7。link の置き換えが `LinkError::AuditFailed` まで `InternalFailure` にした）で閉じ、needs-design issue #827 で判断役が Q1=A を選択した。設計し直しの PR #828 で、BRS-AT-04 に link の監査の失敗の組み合わせを読み足し、経緯と事実を下の「審査の疑いによる設計し直し（issue #827、判断 Q1=A）」に書いた。実装範囲・範囲外・受入基準の ID は変えていない。

設計時点（main `010a51c`）の事実（探し方: `src/`・`tests/`・`benches/` を `reserve_all`・`.commit(`・`.refund(`・`reserve_one`・`InternalFailure::`・`control_stop_to_error` で grep し、当たった箇所を読んだ。別名の wrapper を通る呼び出しがあれば拾えないが、`BudgetLedger` の `reserved` は private で、書き換えるのは `src/budget.rs` の中だけである）:

- `BudgetLedger::reserve_all`（`src/budget.rs:1632`）は `Result<(), ControlStop>` を返す。`commit(resource, reserved_amount, actual)`（`:1668`）は `actual > reserved_amount` を `debug_assert!` と `min` で扱い、release では黙って丸める。`refund(resource, reserved_amount)`（`:1685`）は量を渡す。3 つとも `pub`（`pub mod budget` 経由。crate root の `pub use` には無い）。
- 実行の経路で `reserve_all` を呼ぶのは同じファイルの 9 つの関数だけである: `charge_fuel`（`:1698`）・`charge_string`（`:1824`）・`charge_source`（`:1903`）・`charge_import`（`:1978`）・`charge_input_call`（`:2011`）・`charge_input_bytes`（`:2044`）・`charge_output`（`:2100`）・`charge_host_call_request_with_path`（`:2175`）・`charge_host_response_bytes`（`:2223`）。どれも予約の直後に、間に何も挟まず、要求の並びの順に全額を `commit` する。予約を持ったまま外部効果や allocation をする箇所、`refund` を呼ぶ箇所、`actual` が予約より小さい `commit` は、実行の経路に無い（単体テストだけ）。
- `BudgetCharged` の通知は `commit` の中（`src/budget.rs:1668-1682`）で resource ごとに 1 件、`committed > 0` のときだけ出る。
- `InternalFailure`（`src/budget.rs:766`）の variant は `AllocationIdExhausted` と `CooperativeAdapterYieldInSyncContext` の 2 つ。`control_stop_to_error`（`:3026-3034`）は前者を `ErrorKind::Internal`（script から catch できる）、後者を `ErrorKind::InternalControl`（catch できない。`src/error.rs:154-169`）へ写す（単体テスト `cooperative_yield_in_sync_context_maps_to_internal_control`）。
- facade の `terminal_outcome`（`src/embedding.rs:4377`。tree と VM で共有）は `InternalControl` も `Internal` も `ExecutionOutcome::RuntimeError` へ写す。`ExecutionOutcome::InternalFailure` になるのは今は panic と precondition 違反だけで、`run` 系の入口は outcome が `InternalFailure` なら context を poison する（`:3042`・`:3135`・`:3190`・`:3226`）。
- scheduler の `ExecutionOutcome`（`src/engine.rs`）には `InternalFailure` の variant が無く、`Cancelled`・`DeadlineExceeded` 以外は `RuntimeError { error }` になる（`src/engine.rs:1058-1066`）。逸脱一覧の §9.1 の variant の行にある。
- 成功の commit を決める場所は、tree の poll の経路が `Evaluator::run_slice`（`src/eval.rs:1733-1752`）、VM が `drive_repl_chunk`（`src/vm.rs:1425`）で、`exit` もそこで commit する。ほかに評価器を直接使う同期の `Evaluator::run_phased`・`run_repl_submission`（`src/eval.rs:2014`・`:1320`）と `Vm::run`（`src/vm.rs:852`。CLI の `--vm` の file 実行、`src/main.rs:1091`）がある。
- `checkpoint_cancel`・`checkpoint_deadline`（`src/budget.rs:2959`・`:2949`）の呼び出し元には、`Err` の中身を見ずに `Cancelled`・`DeadlineExceeded` と決めるものがある（`src/embedding.rs:2908-2912`・`:4313-4327`、`src/engine.rs:893-898`）。この 2 つから別の停止を返すと、種類を取り違える。3 か所とも原文を読み、`is_err()` だけを見ていることを確かめた（中身をそのまま伝えるのは `src/eval.rs:2205-2207` だけ）。
- 使用量を数え直す操作の呼び出し元: `reset_config_with_token` を呼ぶのは `Evaluator::reset_budget`（`src/eval.rs:870`）だけで、それを呼ぶのは `#[cfg(test)]` のコードだけである（`src/engine.rs:2002`・`:2294`、`src/eval.rs:5520`。`pub` なので外部コードからは呼べる）。production で数え直すのは `BudgetLedger::begin_repl_submission` で、入口は facade の tree（`src/embedding.rs:4140`）・facade の VM（`:3891`）・CLI の VM REPL（`src/main.rs:962`）の 3 つ。facade は poison 済みの context をその前に拒む（`src/embedding.rs:3015`・`:3126`・`:3168`）。
- scheduler の handle は execution の開始で台帳を数え直さない（`src/engine.rs` の production コードに上の操作の呼び出しは無い。逸脱一覧の §13 の行）。次の execution は `drive_one_slice` が import を link した後、`begin_execution_from_graph` → `charge_link_graph` の最初の `charge_source`（`src/eval.rs:1215`）で台帳に課金し、その失敗は 1 文も実行せずに `LinkError { error }`（REPL の入力は `RuntimeError`）になる（`src/engine.rs:1010-1045`）。`reset_step_budget` は fuel を 0 に戻すだけである（`src/budget.rs:2635`）。
- link の監査は `LinkAudit::finish` が結果を写し、`LinkError::InternalFailure` は `Terminal(InternalFailure)`（error payload なし）になる（`src/embedding.rs:2312-2350`）。`fault_id` は `next_fault_id()` で発番する（`:4812`）。
- 予約を通らずに停止を返す課金がある: `charge_source`・`charge_string` は 1 本の上限を超えると `reserve` の前に `Cancelled`・`BudgetExceeded` などを返し（`src/budget.rs:1918-1934`・`:1837-1852`）、AST・chunk・module record の token は `Value::new_heap_token`（`src/value.rs:1117`）が台帳の弱参照から heap を直接課金する（`charge_linked_ast`、`src/eval.rs:1245`）。課金の入口だけで印を見ると、これらの error が印より先に出る。
- 実行の終わりを決める箇所の全数（探し方: `src/eval.rs`・`src/vm.rs`・`src/engine.rs`・`src/embedding.rs` の production コードを、`commit_submission`・`rollback_submission`・`finalize_session`・`abort_session`・`SliceOutcome::Terminal`・`VmRunStep::Done`・`commit_repl_stack_checkpoint`・`rollback_repl_chunk`・`SlicePoll::Terminal`・`finish_terminal`・`terminal_from_run_error`・`terminal_outcome(`・`ExecutionOutcome::` の各 variant の構築・`AuditDrive::` で grep し、当たった関数を早期 return まで読んだ。これらの名前を通らない終わり方があれば拾えない）:
  - 評価器: `run_slice`（完了・error・`poll_index` 枯渇の早期 return `src/eval.rs:1727`）、`begin_execution_from_graph`（`:1588-1648`。展開・課金・深度の 3 つの失敗と成功）、`run_phased`・`run_repl_submission` とその Link の早期 return（`:2014`・`:1320-1333`）。
  - VM: `drive_repl_chunk`、`run_repl_chunk_resumable` の chunk の課金の早期 return（`src/vm.rs:1290-1302`）、`Vm::run`（同じ課金の早期 return を含む）。
  - facade: tree と VM の error はすべて `terminal_outcome` を通る（VM の展開・`charge_link_graph`・compile の失敗も `src/embedding.rs:3920-3966`）。通らずに outcome を作るのは、`Completed`（上の評価器・VM の成功の後だけ）、待ちの打ち切り（`:4313-4327`）、据え直しの直後の pre-cancel（`:3894`・`:4155`。印は消えた後）、panic と precondition 違反（もともと `InternalFailure`）、監査の失敗（次の項）。
  - scheduler: terminal になる 4 か所（`src/engine.rs:717` の `AdmissionQueued`、`:751` の `HostCallPending`、`:775` の resume の不整合、`:857` の `drive_one_slice`）は、すべて `finish_terminal`（`:908`）を通る。`drive_one_slice` の中の `link_graph` の失敗（`:1011-1014`）は、context の台帳に触れる前に返る。
- 監査が失敗した実行は poison されない: `Terminal` の配送などが失敗すると結果は `AuditedOutcome::AuditFailed` になり、`outcome_for_poison`（`src/embedding.rs:4457-4466`）が poison の対象から外す。panic で `Terminal(InternalFailure)` になった実行も同じである。
- main `af31045`（audit-handle-path-sink の後。PR #822 に main を取り込んだ時点で足した事実）で、sink を持つ scheduler の handle は監査付きで動く。`finish_terminal`（`src/engine.rs:999`）は 2 度通る: `poll_step` の terminal（`:784`・`:818`・`:842`・`:933`）で 1 度通り、その結果の outcome を `hold_terminal`（`src/engine/audit_drive.rs:250`）が `Terminal` の event として保留し、配送の後の `settle_audited`（`:711-715`）でもう 1 度通る。監査の失敗は `fail_audit`（`:697-708`）が `ExecutionOutcome::AuditFailure` を作って `settle_audited` → `finish_terminal` へ渡す。
- scheduler の handle の import の link（`link_graph`、`src/engine.rs:1079-1131`）は、facade の compile の失敗を種類を見ずに `TsumugiError::internal`（固定文言）にし（`:1115-1117`）、`link_failure_outcome`（`:1137`）は `LinkError::InternalFailure` を `other` の枝（`:1200`）で `TsumugiError::internal` にして message に `{other:?}` を入れる。この link の台帳は context の台帳とは別である。
- 台帳は run のほかに link（`src/embedding.rs:1340`）・facade の compile（`:1253`）・scheduler の compile（`src/engine.rs:79`）でも作る。link の `ControlStop::InternalFailure(_)` は `LinkError::Resolve(internal_resolver_fault)` へ（`src/embedding.rs:2508`）、compile のそれは `CompileDiagnosticCode::InternalFault` へ写る（`:2475-2484`）。
- §7 規則5 の「response が不明なまま adapter を detach した場合は response 予約を全額 commit する」は実装に無い。response の byte は受け取った後に `charge_host_response_bytes` で払い（`src/eval.rs:4913`・`src/builtin.rs:381`・`src/vm.rs:4270`）、start の前に予約しない。逸脱一覧・未実装範囲に行が無い。

- **実装範囲**:
  1. **reservation の型**（Q1=A。`src/budget.rs`）: `reserve_all` を `reserve(&mut self, requests: &[CumulativeRequest], phase) -> Result<Reservation<'_, '_>, ControlStop>` に置き換える。`Reservation` は台帳への `&mut` と要求の列への参照を持つ `#[must_use]` の guard で、heap の確保をしない。予約の判定（cancel → deadline → 全 resource の checked 加算 → §7.2 の優先順位、部分予約なし）は変えない。操作は次のとおり。
     - `limits()`: 予約した要求の列（§7 の `reservation.limits()`）。
     - `mark_started()`: 外部効果を始めたことを記録する。規則 7 の「開始前 / 開始後」の区別に使う。
     - `commit_all(self)`: 予約の全額を要求の順に commit する。失敗しない。
     - `commit(self, actual: &[u64]) -> Result<(), ControlStop>`: 要求と同じ並びの実量を commit し、差分を refund する。
     - `refund(self)`: 全額を戻す。
  2. **予約を超える `commit`**（Q3=A）: `actual` のどれかが予約を超えるか、長さが要求と違えば、何も commit せずに拒む。reservation は settle されないまま落ちるので、下の 3 と同じ扱いになり、`Err(InternalFailure(UnsettledReservation))` を返す。`debug_assert!` と `min` の丸めは消す。
  3. **未 settle の drop**（§7 規則 7）: `Drop` は、`mark_started()` の前なら全額 refund、後なら全額 commit（`BudgetCharged` の通知を含む）し、台帳に `InternalFailure(UnsettledReservation)` の印を付ける。build の種類で挙動を変えず、panic しない（unwind の途中の drop で二重の panic を作らない）。印は使用量を数え直す操作（`BudgetLedger::new`・`reset_config_with_token`・`begin_repl_submission`）でだけ消える（`reset_fuel`・`restore_fuel` では消えない）。
  4. **停止**（Q2=A）: 印のある台帳は、`reserve`・`charge_heap`・`charge_context_baseline` で cancel・deadline より先に `ControlStop::InternalFailure(UnsettledReservation)` を返す。`control_stop_to_error` はこれを catch できない `ErrorKind::InternalControl` へ写す。`checkpoint_cancel`・`checkpoint_deadline` の意味は変えない（上の事実）。印の後に課金が無いまま終わる実行を成功にせず、予約を通らない課金の error が印より先に出ないよう、評価器と VM は、結果（成功・`exit`・ほかの error のどれでも）を確定して commit / rollback を決める前に印を確かめ、あればその error に置き換えて rollback の側へ進む。当てるのは、上の「実行の終わりを決める箇所」の評価器と VM の全部で、早期 return と、`begin_execution_from_graph` の失敗と成功の両方の出口（成功の出口では session を作らずに `RunPhase::Link` の失敗にする）を含む。
  5. **公開の結果**（Q2=A）: facade は `terminal_outcome` と、host call の待ちの打ち切り（`src/embedding.rs:4313-4327`）で実行に使った台帳の印を見て、印があれば `ExecutionOutcome::InternalFailure`（発番した `fault_id`、`internal_fault_message`、その時点の usage）にする。context の poison と監査の `Terminal(InternalFailure)` は今の `InternalFailure` の経路をそのまま使う。`CooperativeAdapterYieldInSyncContext` などほかの `InternalControl` の写り方は変えない。scheduler の handle は variant が無いので、`finish_terminal` の 1 か所で context の台帳の印を見て、印があればどの outcome（待ちの cancel・deadline を含む）も `internal_control` の error に置き換える。variant は今の Link の失敗と同じ規則で、Link フェーズを終える前（`started` が偽）なら `LinkError`（REPL の入力は `RuntimeError`）、後なら `RuntimeError` とする。印は context の台帳に残るので、同じ context の次の execution は、`AdmissionQueued` の待ちで cancel された場合も、source が 1 本の上限を超える場合も同じ error で終わり、script の文を 1 つも実行しない（import があれば、その前に resolver は呼ばれうる）。
     - 監査の失敗: 印のある実行でも、監査が失敗したら結果は `AuditFailed` のままで、context は poison しない（上の事実。panic の場合と同じ今の規則）。language-state は rollback 済みで、次の `run` は据え直しで印が消えて通常どおり走る。
     - scheduler の handle の監査（上の main `af31045` の事実）: 置き換えは `poll_step` から通る 1 度目の `finish_terminal` で効くので、保留する `Terminal` の event は置き換えた後の outcome（`RuntimeError` / `LinkError`）を載せる。`ExecutionOutcome::AuditFailure` は置き換えず、facade の `AuditFailed` と同じく監査の失敗のままにする（上の「監査の失敗」と同じ規則を handle に当てる）。2 度目の `finish_terminal` は印が残っているので同じ置き換えになり、結果は変わらない。
  6. **link・compile の台帳**（Q4=A）: 課金の途中で返る停止と、終わりに印が残っていた場合の両方を、link は `LinkError::InternalFailure`、facade の compile は `CompileDiagnosticCode::InternalFault`、scheduler の compile は `control_stop_to_error` の error にする。link は `link_inner` の結果を受けた 1 か所で、`LinkAudit::finish` より前に置き換え、`fault_id`・固定文言・監査の `Terminal(InternalFailure)` を panic の場合と同じにする。`LinkError::AuditFailed` と、panic による `InternalFailure` は置き換えない。facade と scheduler の compile も、parse error の早期 return を含む結果を受けた 1 か所で印を見て置き換え、facade の診断は panic の場合と同じ文言（`internal_fault_message`）にする。scheduler の handle が import を link するとき（`link_graph`）は、`LinkError::InternalFailure` と、compile の診断が `InternalFault` の失敗を、`internal_control`・その `safe_message`（固定文言）の error にし、`{other:?}` の Debug 表記を出さない。この 2 つは panic と区別が付かないので、panic の場合の error も `internal` から `internal_control` に変わる（この写像を固定した既存テストは無い。`src/engine.rs`・`tests/` を `link に失敗`・`link 用の compile`・`link_failure_outcome` で grep して確かめた）。`AllocationIdExhausted` などほかの `InternalFailure` の写り方は変えない。
  7. 上の 9 つの関数を `reserve` → `commit_all` に置き換える。課金の量・順序・`BudgetCharged` の順序は変えない（`fuel_accounting_revision` は上げない）。`commit` / `refund` / `reserve_all` を名指しする doc も直す。
  8. **文書**（done にする実装 PR）: 未実装範囲の §7 の reservation の行を削除し、代わりに §7 規則5 の response の予約（detach 時の全額 commit）が無いことを 1 行足す（上の最後の事実。このスライスでは直さない）。[組み込みAPI仕様](embedding-api.md) §13.1 の表に、`BudgetLedger::reserve_all`・`commit`・`refund` の置き換えと、`InternalFailure` の variant の追加を 1 行で記録する（必須。Q1 の「設計で守ること」）。同書の逸脱一覧の §11 規則2 の行（未 settle の予約。この設計 PR で足した）を削除し、「CLI の VM 経路」の行に、Engine API を通らない結果として次の差が残ることを書き足す: 未 settle の予約が同書 §12 の結果表の `InternalFailure`（file/stdin は終了コード 70、REPL は session 終了・context 破棄）にならず、未捕捉 error と同じ表示になること（file/stdin は終了コード 1、REPL は次の入力へ続く）と、Link フェーズの課金・compile の失敗では §7.2 の優先順位にならず、別の error が表示されうること。延期先は file/stdin が cli-vm-engine-route、VM REPL は直すスライスが無いことも書く。`commit` と `mark_started` の doc には、開始後に予約を超えた `commit` は予約の全額だけを記録し、実量は記録に入らないこと、つまりこのときの terminal の usage は実際の消費の下限であることを書く（Q3 の「設計で守ること」）。
- **範囲外**:
  - response の予約と、yield をまたいで予約を持つこと（§7 規則5 の後半）。guard は台帳を `&mut` で借りるので yield をまたげない。必要になったスライスが形を決める。
  - 課金の後に行う処理（描画・copy・adapter の呼び出し）を予約の中へ移すこと。今の「払ってから行う」順のままなので、`mark_started()`・`commit(actual)`・`refund()` を使う実行の経路はこのスライスでは増えない。
  - CLI の `--vm`（`Vm::run`・`run_repl_chunk` を直接呼び、facade の写像を通らない。`src/main.rs:989`・`:1091`）の終了コードを 70 にすること。止まって rollback するのは同じだが、表示と終了コードは今の未捕捉 error のままになる。VM REPL は session を終えず、次の入力の開始で印が消えて続く。file・stdin は facade へ寄せる cli-vm-engine-route で揃い、REPL（`run_repl_vm`）は今の形のまま残る（直すスライスは無い）。`src/main.rs` が直接呼ぶ Link フェーズの早期 return（`Vm::charge_link_graph` の失敗の `:964-976`・`:1088-1090` と、REPL のその後の compile の失敗の `:981-1003`）も同じ扱いで、上の「実行の終わりを決める箇所の全数」には含めず、印を見ない。課金で漏れた直後に、予約を通らない module record の token の heap 課金（`src/vm.rs:736`）や REPL の compile が失敗すると、`internal_control` でなくその error が表示されるが、script は実行されず、成功にもならない。どちらの差も done の実装 PR で [組み込みAPI仕様](embedding-api.md) の逸脱一覧に書く（実装範囲 8）。
  - `std::mem::forget` で guard を捨てた場合の検出（`Drop` が走らず、予約が `reserved` に残る）。`src/` の中の呼び出しは 9 つだけで、どれも `commit_all` で終わる。
  - live heap（`charge_heap`・`release_heap`）と per-item の検査。予約を持たない別の会計で、§7 規則6 の `release` のままにする。
  - scheduler の `ExecutionOutcome` への `InternalFailure` の追加（逸脱一覧の §9.1 の行。facade との統合で扱う）と、`AllocationIdExhausted` が catch できる `Internal` へ写ること（既存テストが固定している）。
- **着手順（`order`）**: 138 のまま。`depends_on` は無い。
- **想定の変更規模**: `src/` 約 280〜500 行（追加と削除の合計。`src/budget.rs` の型と 9 関数の置き換え 約 170〜280、`src/eval.rs`・`src/vm.rs` の確定前の確認 約 40〜90、`src/embedding.rs`・`src/engine.rs` の写像 約 70〜130）。触る仕組みは budget の reserve / commit / refund 1 つで、tree と VM には同じ確認を当てる。テストは 350〜550 行。受入基準 5。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。`charge_fuel` は最も多く通る経路なので、実装 PR の本文に `cargo bench` の前後の値を書く（閾値は設けない）。
- **触る trust boundary と脅威**: B1〜B6 のどれも形を変えない（台帳の内部の扱いだけ）。関わる脅威は、課金が黙って漏れたまま進む TM-005・TM-018 → BRS-AT-01〜03、内部の失敗を script が `try` / `catch` で捕まえて続ける TM-016 → BRS-AT-04、内部の不整合を panic にせず `InternalFailure` で返す TM-015 → BRS-AT-03・BRS-AT-04。
- **受入基準**（未 settle は正しいコードからは起きないので、AT-04・AT-05 は台帳に `#[cfg(test)]` の故障注入〔指定した回数目の課金の reservation を settle せずに落とす〕を置いて起こす。前例は `panic_in_run_for_test`、`src/embedding.rs:2702`。このため `src/` の単体テストに置き、公開 API だけを使う `tests/differential.rs` には足さず、AT-04 が同じ script を tree と VM に流して比べる）:
  - **BRS-AT-01（settle と既存の課金）**: 複合の予約が、`commit_all` で全額、`commit(actual)` で実量だけを committed へ移して差分を戻し、`refund` で全額を戻す。どの後も `reserved` は 0 になる。1 つでも超える予約は何も残さない。既存テストの期待値は変えない: `src/budget.rs` の単体テスト 5 本（`composite_reservation_returns_highest_priority_resource`・`composite_reservation_does_not_partially_reserve_on_success_mix`・`reserve_all_reserves_every_resource_when_all_fit`・`refund_returns_reserved_amount_fully`・`commit_moves_actual_and_refunds_the_difference`）は新しい API の呼び方に直すだけで、確かめる値は同じ。予約中の `reserved` を読む 2 本（`reserve_all_reserves_every_resource_when_all_fit`・`refund_returns_reserved_amount_fully`。`src/budget.rs:4389-4391`・`:4405`）は、guard が台帳を借りていて `l.usage()` を呼べないので、同じファイルの `mod tests` から guard の private な台帳の参照（`reservation.ledger.usage()`）で読み、読んだ後に settle する。このための公開メソッドは足さない。`tests/` は 3 つの関数を呼ばないので、`tests/differential.rs`・`tests/audit_core.rs` を含めて変更なしで通る。
  - **BRS-AT-02（予約を超える commit）**: `actual` が予約より 1 多い `commit` と、長さが違う `commit` が `InternalFailure(UnsettledReservation)` を返し、committed に `actual` が入らない（開始前なら 0、`mark_started()` の後なら予約の全額。後者の usage は実際の消費の下限）。
  - **BRS-AT-03（未 settle の drop）**: 開始前の drop は全額 refund、開始後の drop は全額 commit して `BudgetCharged` に出る。どちらの後も `reserved` は 0 で、次の `reserve` と `charge_heap` は、token が cancel 済み・deadline が過ぎた台帳でも `InternalFailure(UnsettledReservation)` を返す。`catch_unwind` の中で panic の unwind によって落ちた guard は二重の panic を起こさない。数え直す操作の後は印が消える。BRS-AT-02・03 は `cargo test --release` でも通ることを確かめ、結果を実装 PR の本文に書く（CI は debug だけ）。
  - **BRS-AT-04（tree と VM の terminal）**: `Engine::run` で、(a) `try` の中の課金、(b) 最後の課金（その後に課金が無い）、(c) `exit` の直前の最後の課金、で注入した実行が、tree と VM の両方で `ExecutionOutcome::InternalFailure`（非ゼロの `fault_id`、固定文言）になる。`catch` の本体は実行されず、language-state は開始時点へ戻り、context は poison され、監査の最後の event は `Terminal(InternalFailure)` 1 件である。scheduler の handle では `RuntimeError`（`internal_control`）で終わって rollback され、同じ context の次の execution は `LinkError`（`internal_control`）で終わり、script の文を 1 つも実行しない（次の source が `max_single_source_bytes` を超える場合と、`AdmissionQueued` の待ちで cancel した場合を含む）。Link フェーズの最後の課金（`charge_ast_nodes`）への注入は、facade では tree と VM とも `InternalFailure`、scheduler では `LinkError`（`internal_control`）になり、その後の AST の token の課金が heap の上限を超える設定でも変わらない。cooperative の host call を始める直前の課金に注入し、待ちの間に cancel した実行は、facade では `InternalFailure`、scheduler では `RuntimeError`（`internal_control`）になる。結果が `InternalFailure` として返った facade の context への次の `run` は、数え直しに届く前に poison で拒まれる。`Terminal` の配送を失敗させた場合は `AuditFailed` で、poison されず、language-state は開始時点のまま、次の `run` は通常どおり完了する。link でも同じく監査の失敗を置き換えない（issue #827 の Q1=A。下の「審査の疑いによる設計し直し」）: sink を持つ link で印を付け、その後の次の課金より前に `link_inner` の中の監査の submit を失敗させた組み合わせ（`ExecutionStarted` の submit の失敗と、host-call triple の submit の失敗の 2 つ）で、戻り値は `LinkError::AuditFailed`、journal の Terminal は `AuditFailure` 1 件のままで、`InternalFailure` にならない。tree と VM の backend の Engine の両方で確かめる。印だけ（監査は成功）の link が `LinkError::InternalFailure` と `Terminal(InternalFailure)` になる BRS-AT-05 は変えない。新しい context と、`reset_budget` で据え直した評価器は通常どおり動く。注入しない同じ script は今と同じ結果になる。
  - **BRS-AT-05（link・compile）**: link の台帳の途中と最後の課金に注入すると `LinkError::InternalFailure`（非ゼロの `fault_id`、固定文言）になり、sink を持つ link の監査の最後の event は panic の場合と同じ `Terminal(InternalFailure)`（error payload なし、usage は link の台帳の値）1 件である。facade の compile では `CompileDiagnosticCode::InternalFault` の 1 件、scheduler の compile では `internal_control` の error 1 件になり、`LinkedScript`・`CompiledScript` を返さない。構文 error のある source の compile で `charge_source` に注入しても、parse の診断ではなくこの結果になる。scheduler の handle の import の link に注入すると、`LinkError` の error が `internal_control`・固定文言になり、message に Debug 表記（`InternalFailure {`）が出ない。
  - 受入基準どうしの両立: 注入しない経路の課金・順序・写像は変えない（AT-01）。AT-02〜05 が見るのは、今の実行の経路からは起きない状態だけなので、既存テストの期待値と重ならない。`InternalFailure::CooperativeAdapterYieldInSyncContext` が `RuntimeError` になる既存テスト（`tests/scheduler_api.rs:829-976`）も、印を付けないので変わらない。
- **決定記録（判断役が選択（PR #822）。Q1=A・Q2=A・Q3=A・Q4=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/822#issuecomment-7917384187 、決定 https://github.com/kamonabe1927/Tsumugi/pull/822#issuecomment-7917469132 。
  - **Q1 = A**（台帳を `&mut` で借りる guard にし、`reserve_all`・`commit`・`refund` を消す）: 理由: 予約中に別の課金が割り込むことを型で排除でき、settle を検出しない口が公開面に残らない（原則 3・6、§7 規則 7）。台帳の持ち方を変えないので最も小さい（原則 8）。採らなかった案: B（共有の台帳と所有型の reservation）は、使う経路の無い yield またぎのために、最も多く通る `charge_fuel` へ共有と実行時の借用検査を入れ、借用違反が panic の元になりうる。C（古い 3 メソッドも残す）は未 settle を検出しない口が残り、規則 7 が成り立たない。
  - **Q2 = A**（印を次の課金と commit / rollback の直前の両方で確かめ、facade は `InternalFailure` で poison）: 理由: §7 規則 7、§10（internal failure は rollback）、[組み込みAPI仕様](embedding-api.md) §10 規則4（`InternalFailure` だけが poison）の 3 つに合うのは A だけで、最後の課金で漏れた実行も `Completed` にならない（原則 6・7）。scheduler が `RuntimeError` に留まるのは逸脱一覧の §9.1 の行の範囲である。採らなかった案: B（facade も `RuntimeError`）は、台帳の不整合が script の error に見え、context を使い続けられる。C（次の課金でだけ止める）は、最後の課金の漏れが `Completed` で commit される。
  - **Q3 = A**（予約を超える `commit` を拒み、未 settle と同じ扱いにする）: 理由: 規則 3 の「`actual <= reserved` だけを許す」を満たし、release の黙った丸めが消えて build の種類で挙動が変わらない（原則 5・6）。今の実行の経路からは起きないので、失敗の種類を増やさない（原則 8）。採らなかった案: B（専用の variant）は、起きない経路のために公開 enum を増やす。区別が要るときに足せる。C（丸めを続ける）は、使った量より少なく記録して進む（原則 3・7）。
  - **Q4 = A**（link・compile の台帳も確かめる）: 理由: §7 規則 7 は run の台帳に限っておらず、同じ `BudgetLedger` の同じ不整合を経路によって成功にしない（原則 3・6）。resolver の失敗ではないので、`LinkError::Resolve` より `LinkError::InternalFailure` が原因に合う（原則 7）。[組み込みAPI仕様](embedding-api.md) §11 規則2 が挙げていた `LinkError::InternalFailure`・`CompileDiagnosticCode::InternalFault` の用途は panic と再入の拒否だけだったので、未 settle の予約をその用途に足した。採らなかった案: B（run だけにして逸脱を残す）は、link・compile の最後の課金の漏れが成功になり、同じ仕組みに後続スライスが要る。
  - **設計で守ること**: 公開 API の変更の [組み込みAPI仕様](embedding-api.md) §13.1 への記録と、response の予約が無いことの未実装範囲への追加を done の実装 PR に必ず含める（Q1）。`checkpoint_cancel`・`checkpoint_deadline` から `InternalFailure` を返さない。印を消す操作と production の経路が両立することを BRS-AT-04 で確かめる（Q2）。開始後の超過では usage が下限になることを doc に書く（Q3）。link の監査の Terminal と `fault_id` が panic の経路と同じになることを BRS-AT-05 で確かめ、link・compile の分の `src/` の行数は見込みなので、実数を実装 PR の本文に書く（Q4）。

**審査の疑いによる設計し直し（issue #827、判断 Q1=A）**（2026-12-22、main `ea72000`。上の実装範囲・範囲外・受入基準の ID は変えず、BRS-AT-04 に link の監査の失敗の組み合わせを読み足した。上の実装範囲と決定記録は書き換えない）:

- 経緯: 実装 PR #826（head `bfd79f9`）はレビュー 4 周で指摘なしになったが、審査が原則 7（観測・監査、悪化）で疑いとした（https://github.com/kamonabe1927/Tsumugi/pull/826#issuecomment-7936998659 ）。#826 の link の置き換え（`bfd79f9` の `src/embedding.rs:1375-1379`）は `LinkError::InternalFailure` だけを除外するので、印のある台帳では `link_inner` が監査の submit の失敗で返した `LinkError::AuditFailed` も `InternalFailure` に置き換わり、API の結果（`InternalFailure`）と journal の Terminal（`AuditFailure`）が食い違う。上の実装範囲 6 は「`LinkError::AuditFailed` と、panic による `InternalFailure` は置き換えない」と書いており、これは spec からの実装のずれである。run の側は実装範囲 5 の「監査の失敗」のとおりで、#826 の `brs_at_04_audit_failure_stays_audit_failed_and_does_not_poison` が確かめていたが、link のこの組み合わせを確かめる受入基準とテストが無かった。loop-guard §4.3 により #826 は閉じ、判断の候補を issue #827 に出した。PR #826 のブランチ `feat/budget-reservation-settle` は origin から消えているが、head は `refs/pull/826/head`（`bfd79f9`）で取れる。
- 設計時点（main `ea72000`）の事実（探し方: `src/embedding.rs` を `LinkError::AuditFailed`・`AuditFailure)`・`close_unterminated`・`ensure_started`・`emit_triple`・`charge_` で grep し、`Engine::link` から `link_inner` の早期 return までを読んだ）:
  - `link_inner` が `LinkError::AuditFailed` を返すのは 4 か所で、どれも監査の submit の失敗である: `ensure_started`（`src/embedding.rs:1646`・`:1946`）と `emit_triple`（`:1678`・`:1951`）。`ensure_started` の submit が失敗すると journal の emergency slot に `Terminal(AuditFailure)` を置き（`:2250-2253`）、`emit_triple` の失敗（容量の不足 `:2289-2291` と `append_and_submit` の失敗 `:2196-2216`）は stream を `broken` にする。
  - `Engine::link` は `link_inner` の結果を受けた後、`broken` の stream では `finish` を呼ばず、`close_unterminated`（`:2384-2395`）が journal の Terminal の無い stream を `Terminal(AuditFailure)` で閉じる（`:1352-1365`）。そのあと sink の panic があれば `InternalFailure`（`:1369-1375`）、`finish`・閉じる処理の失敗があれば `AuditFailed`（`:1376-1378`）を返し、どちらも無ければ `link_inner` の結果を返す。main では link の監査の失敗の結果は `AuditFailed`、journal の Terminal は `AuditFailure` で一致している。
  - 上の実装範囲 6 の置き換え（`link_inner` の結果を受けた 1 か所、`LinkAudit::finish` より前）は `catch_host_unwind` の結果（`:1341-1349`）と `:1352` の監査の閉じ処理の間に入るので、`finish`・閉じる処理の失敗の `AuditFailed`（`:1376-1378`）と sink の panic の `InternalFailure` は置き換えの後で決まり、置き換えの影響を受けない。影響を受けるのは `link_inner` の 4 か所の `AuditFailed` だけである。
  - link の台帳の課金と submit の順: root の `charge_source`・`charge_ast_nodes`（`:1433-1439`）の後に `resolve_import_graph` で `ensure_started`（`:1645`）、module ごとに `emit_triple`（`:1677`）の後で `charge_source`・`charge_import`・`charge_ast_nodes`（`:1697`・`:1700`・`:1737`）、子の import の `emit_triple` はその後である。したがって、root の最後の課金に注入して `ExecutionStarted` の submit を失敗させる組み合わせと、1 つ目の module の最後の課金に注入して 2 つ目の import の triple の submit を失敗させる組み合わせ（`lft_tests` の `TWO_IMPORTS` の形）は、印が付いた後、次の課金より前に `link_inner` が `AuditFailed` を返す。
  - 既存の link の監査のテスト（`src/embedding.rs` の `mod lft_tests`。`lft_at_02_non_ack_stream_terminal_only_in_journal`・`lpt_at_03_panic_with_audit_failure`・`lft_at_05_tree_vm_differential` など）は印を付けないので、この読み足しで期待値は変わらない。BRS-AT-05 の「印だけの link は `InternalFailure` と `Terminal(InternalFailure)`」とも、監査の submit が成功する組み合わせだけを見るので両立する。
- **Q1（審査の疑い〔link の置き換えが `LinkError::AuditFailed` まで `InternalFailure` にする〕をどう消すか）= A**: 判断役が選択（issue #827。判断の候補 https://github.com/kamonabe1927/Tsumugi/issues/827#issuecomment-7937011432 、決定 https://github.com/kamonabe1927/Tsumugi/issues/827#issuecomment-7937037560 ）。実装範囲 6 のとおり link の置き換えで `LinkError::AuditFailed` も除外する実装に直し、BRS-AT-04 に link の組み合わせを読み足して tree と VM の backend で確かめる。spec の目標は変えない。理由: link の結果と監査の Terminal を一致させる形で、どのように終了したかをホストが構造化して記録できる（[マニフェスト](manifesto.md) 原則 7）。実装範囲 5 の run の側の「監査の失敗は `AuditFailed` のまま・poison しない」と揃い、優先順位の表の「構造化された停止・失敗」「再現可能な検証」にも合う。言語の挙動・公開 API・スライスの目標は変えない。採らなかった案: B（印のある link では `AuditFailed` より `InternalFailure` を優先する形に spec を改め、Terminal も揃える）は、監査の submit が失敗した後に Terminal を `InternalFailure` に揃えて記録する手段が無く、食い違いが残るか監査の失敗が link の結果から読めなくなる（原則 7 に反しうる）。確定済みの Q4=A と `LinkError` の写り方も変える大きな変更になる（原則 8）。
  - 判断役の「設計で守ること」: 足すテストは sink を持つ link で印を付け、かつ監査の submit を失敗させた組み合わせで、戻り値が `LinkError::AuditFailed`、journal の Terminal が `AuditFailure` であることを確かめる。印だけ（監査は成功）の link が `InternalFailure` と `Terminal(InternalFailure)` になる今の受入基準（BRS-AT-05）は変えない。
- 実装の進め方: `refs/pull/826/head`（`bfd79f9`）の上に直しを積んで出し直してよい。`src/` の増分は置き換えの除外の 1 行程度、テストは約 40〜80 行で、上の「想定の変更規模」に収まる。受入基準の数は 5 のまま（[開発ループ手順書](loop-runbook.md) §14.1）。

### fix-f1-at-09-cli-timeout 実装スライス（F1-AT-09 の CLI のテストを、runner の速さで結果が変わらない形に作り直す）

> 状態: **blocked**（設計 PR #835 の判断の候補 Q1 を判断役が `Q1=blocked（決めない 2）` とした。下の「決定記録」）。下の設計時点の事実・実装範囲・受入基準は判断の前の設計の記録で、実装の範囲として読まない（着手の対象ではない）。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。needs-design issue #834 の判断（Q1=A・Q2=A）で足した修正スライス。F-1 の F1-AT-09（fuel・watchdog のどちらの上限到達も try/catch で捕捉できない、両 engine）のうち fuel の側を確かめる `tests/integration.rs` の `f1_fuel_limit_is_not_catchable_in_both_engines` が、計装ビルド（`Coverage`）の `--vm` で CLI の 30 秒の上限に届いて落ちることがある。F1-AT-09 が本来確かめること（下）を、壁時計に依らない観測に作り直す。言語の挙動・課金・公開 API・出荷するバイナリの口と振る舞いは変えない。判断の候補 Q1 は推奨案 A で書いた（PR 本文と下の「判断の候補」）。

設計時点（main `bf4846e`）の事実:

- 失敗: PR #831（docs だけ）の b64ed0b の CI（run 51148905329）と main の ae72743 の CI（run 51095577608）で、どちらも `Coverage` だけが `uncatchable [vm=true]: 30秒以内に完了しませんでした` で落ちた。直後の main bf4846e（run 51095691436）は成功している（issue #834 の本文と判断のコメント）。
- テスト（`tests/integration.rs:4322-4346`）は `try / while true / end / catch e / print("caught") / end / print("after")` を `run_script_process`（`tests/integration.rs:258`）で CLI のバイナリの tree と `--vm` に legacy の上書き無しで流し、`tests/support/cli_fixture.rs:8` の `DEFAULT_TIMEOUT`（30 秒）で待つ。assert は 3 つ: 終了が非 0、stdout が空、VM の experimental の警告を除いた stderr が `2行目: ステップ上限に達しました (上限: 20000000)` の 1 行に一致。
- 既定の上限は CLI の 2 つの経路で別の作り方をする: tree は `LegacyBudgetEnv::budget`（`src/main.rs:206-211`、`BudgetConfig::standard`。`src/budget.rs:421` で `total_fuel: DEFAULT_TOTAL_FUEL`）、`--vm` の script の実行は `LegacyBudgetEnv::vm_budget`（`src/main.rs:213-218`、`BudgetConfig::for_legacy(DEFAULT_TOTAL_FUEL, 1_000_000)`。使う箇所は `src/main.rs:1073`）。`DEFAULT_TOTAL_FUEL` は `src/budget.rs:61` で 20,000,000。CLI の tree の `BudgetConfig::standard` は 30 秒の実時間の deadline を持つ（`src/main.rs:204` の doc）。
- 出荷の経路と同じ関数を bin の `#[cfg(test)]` から呼ぶ継ぎ目がすでにある: `execute_tree_source`（`src/main.rs:377`）と `execute_vm_with_path`（`src/main.rs:1027`）はどちらも engine・`LegacyBudgetEnv`・clock を引数に取り、`run_source`・`run_source_vm` がそれを `cli_engine()` と `SystemMonotonicClock` で呼ぶ（fix-asr-at-03-cli-timeout で入れたもの）。print を集める `capturing_frozen`・`take_stdout`（`src/main.rs:1226`・`:1233`）と、`FakeClock` で呼ぶ前例 `asr_at_03_cli_paths_emit_no_audit_events_while_public_entry_reaches_max_events` がある。bin の `#[cfg(test)]` の test には子プロセスの 30 秒の上限が掛からない。
- 設計役の手元（4 コア、debug、`bf4846e`）で同じ script を CLI のバイナリで流した時間: 既定の上限で tree 4.16 秒・`--vm` 6.00 秒。`TSUMUGI_MAX_STEPS=100000` では tree・`--vm` とも 0.03 秒で、stderr は deprecation warning 1 行と `2行目: ステップ上限に達しました (上限: 100000)`、終了コード 1、stdout 空（`--vm` は experimental の警告がその前に 1 行）。100・1000 でも同じ形（`上限:` の値だけが変わる）。issue #615 の計測では計装ビルドの `--vm` は 1 本 13〜19 秒、4 本同時で 20 秒前後で、30 秒との余裕が runner の速さと並列の負荷で消える。
- このテストは `tests/threat_model_traceability.rs:229`（TM-AT-16）・`:257`（TM-AT-05）がテスト名で指している。issue #615 の kamonabe の書き込み（「テストを緩めない（30 秒の上限を延ばさない、ignore にしない、スクリプトを軽くしない）」）はこのテストと `cli_default_budget_is_finite_in_both_engines` を名指ししていた（fix-vm-heap-scope-charge-cost の HSC-AT-03 は、そのスライスの PR の差分でこの 2 つのテストを変えないことを基準にした）。この読みは下の判断の候補 Q1 にした。
- 既定の上限 20,000,000 で CLI のバイナリが止まることは、`cli_default_budget_is_finite_in_both_engines`（`tests/integration.rs:684-712`。`while i < 100000000` を tree と `--vm` で流し、stderr の末尾が `ステップ上限に達しました (上限: 20000000)`）も確かめている。このテストもこのスライスでは変えない。

- **F1-AT-09（fuel の側）が確かめること**（issue #834 の判断 Q1=A の「設計で守ること」から。壁時計の時間は測る対象ではない）:
  1. fuel の上限到達は `try` の中で起きても `catch` の本体に入らない（`caught` が出ない）。
  2. 上限到達で実行が終わり、後続の文が実行されない（`after` が出ない）。
  3. 診断が上限の値を示す（`2行目: ステップ上限に達しました (上限: N)`）。CLI のバイナリでは終了コードが非 0 になる。
  4. 1〜3 が tree と `--vm` の両方で成り立ち、CLI の既定の上限（20,000,000）でも成り立つ。
- **実装範囲**（推奨案 A。3 つの観測は同じ script を使う）:
  - **(a) CLI のバイナリ**（`tests/integration.rs` の `f1_fuel_limit_is_not_catchable_in_both_engines`。テスト名は変えない）: 同じ script を `TSUMUGI_MAX_STEPS=100000` の legacy の上書きで CLI のバイナリの tree と `--vm` に流し、終了が非 0、stdout が空、VM の experimental の警告を除いた stderr が deprecation warning 1 行と `2行目: ステップ上限に達しました (上限: 100000)` の 2 行に一致することを確かめる。`run_script_process` と `DEFAULT_TIMEOUT` はそのまま使う。
  - **(b) 既定の上限での出荷の経路**（bin の `#[cfg(test)]` に 1 本足す）: 同じ script を、legacy の上書きの無い `LegacyBudgetEnv`（`values` が空）・`cli_engine()`・`FakeClock`・`capturing_frozen` で、`execute_tree_source` と `execute_vm_with_path` に流す。tree は fuel の上限到達の terminal（`Completed` ではない）で、`--vm` は `Err` で、どちらも stdout が空、CLI が表示する診断の文言が `2行目: ステップ上限に達しました (上限: 20000000)` になることを確かめる（文言は `run_source`・`run_source_vm` が表示に使うのと同じ error の値から作る）。`FakeClock` なので `BudgetConfig::standard` の 30 秒の deadline は踏まず、子プロセスの時間の上限も掛からない。
  - (b) は既定の 20,000,000 fuel を tree と `--vm` で使い切るので、実行時間は今の CLI のテストと同じ程度かかる（debug の手元で約 10 秒、計装ビルドではその数倍）が、結果は時間に依らない。
  - テストの doc コメントを、ここに書いた「確かめること」と (a)(b) の分担に合わせて直す。
  - 作り直したテストで落ちるなら、テストを緩めず、実装を直す。直す範囲が spec に書かれていない判断（実装範囲・公開 API・データ構造・言語挙動）に当たれば、推測で埋めずに止まり、判断の候補を出す。
- **範囲外**（変えないもの）:
  - `src/` の `#[cfg(test)]` を除くコード（継ぎ目はすでにある）。出荷する CLI の振る舞い（stdout・stderr・終了コード）と口（flag・環境変数）、課金の点と量、`DEFAULT_TOTAL_FUEL` と `BudgetConfig::standard` の値。
  - `tests/support/cli_fixture.rs` の `DEFAULT_TIMEOUT`（30 秒）。延ばさない。`#[ignore]`・`cfg_attr(..., ignore)` を付けず、CI の一部（`Coverage` など）でだけ外す形にもしない（issue #834 の判断 Q1 の「採らない形」）。
  - `cli_default_budget_is_finite_in_both_engines`・`f1_default_fuel_limit_matches_in_both_engines` ほか、既定の上限で CLI のバイナリを流すほかのテスト。同じ時間切れが出れば、手順書 §6.1 の 6 のとおり別の issue で扱う（ここで先回りして変えない）。
  - F1-AT-09 の watchdog の側（`tests/defensive_vm.rs:223`）。CLI の子プロセスを使わないので対象にしない。
  - `tests/threat_model_traceability.rs` の TM-AT-05・TM-AT-16 の行（テスト名を変えないので変わらない）。
- **受入基準**:
  - **FCT-AT-01（CLI のバイナリで捕捉されない）**: F1-AT-09 の script を `TSUMUGI_MAX_STEPS=100000` で CLI のバイナリの tree と `--vm` に流すと、両方で終了が非 0、stdout が空、VM の警告を除いた stderr が deprecation warning 1 行と `2行目: ステップ上限に達しました (上限: 100000)` の 2 行になる。確かめ方: `tests/integration.rs` の `f1_fuel_limit_is_not_catchable_in_both_engines`。
  - **FCT-AT-02（既定の上限の出荷の経路で捕捉されない）**: 同じ script を legacy の上書き無し・`FakeClock` で `execute_tree_source`・`execute_vm_with_path` に流すと、tree は上限到達の terminal、`--vm` は `Err` で、両方で stdout が空、診断の文言が `2行目: ステップ上限に達しました (上限: 20000000)` になる。確かめ方: `src/main.rs` の `#[cfg(test)]` に足すテスト（名前は実装役が決め、実装 PR の本文に書く。`tests/threat_model_traceability.rs` は変えない（FCT-AT-03））。
  - **FCT-AT-03（変えないもの）**: PR の差分で、`src/` の `#[cfg(test)]` を除くコード、`tests/support/cli_fixture.rs`、`cli_default_budget_is_finite_in_both_engines` の本体と属性、テストの `#[ignore]`・`cfg_attr(..., ignore)` の有無、`f1_fuel_limit_is_not_catchable_in_both_engines` のテスト名、`tests/threat_model_traceability.rs` が変わっていない。確かめ方: レビュー役が diff で確かめる。(a)(b) の debug の実行時間（変更の前後）は PR 本文に参考として書く（基準にはしない）。
  - 受入基準どうしと既存テストの両立: FCT-AT-01 は同じテストの期待値を上書きの値に合わせて書き換えるもので、ほかの既存テストの期待値は変えない。FCT-AT-02 は新しいテストで、既存の bin のテスト（`FakeClock` と空の `LegacyBudgetEnv` を使う `eca_at_02_*` など）とは engine・stdout を共有しない。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B1〜B6 の境界は動かさない（テストだけの変更）。関わる脅威は TM-005（CPU の枯渇。fuel の上限で止まる）と TM-016（予算超過を script が `try` / `catch` で捕まえて続ける）で、§11 の TM-AT-05・TM-AT-16 が指すこのテストの観測を、FCT-AT-01（CLI のバイナリ）と FCT-AT-02（既定の上限）に分けて保つ。
- **想定の変更規模**: `src/` の `#[cfg(test)]` を除く差分は 0 行。test は `tests/integration.rs` で差し引き 0〜10 行、`src/main.rs` の `#[cfg(test)]` に約 40〜70 行。触る仕組みは F1-AT-09 のテストの形 1 つ。受入基準 3。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **done PR で行う逸脱一覧の更新**: この spec の逸脱一覧は変えない（言語・課金の挙動を変えない）。
- **ほかのスライスとの関係**: PR #831 は、このテストの赤で CI が通らず、一時停止中（`loop:paused`、再開の条件はこのスライスが `done`。issue #834 の判断 Q2=A、手順書 §6.6）。そのため `order` を今ある `ready` より前に置いた。この設計 PR 自身の CI が同じテストで赤になったときは、手順書 §6.1 の 6 の「fix スライスの設計 PR 自身の CI が、直す対象のテストで赤になるとき」の形（設計と実装を 1 本の実装 PR にする）で進める。

判断の候補（PR 本文にも同じものを書く）:

- **Q1**: F1-AT-09 の CLI のテストをどの形に作り直すか（issue #615 の kamonabe の「スクリプトを軽くしない」がこのテストを名指ししていたことの扱いを含む）。A（推奨）: 上の (a)(b) の 2 つに分ける。CLI のバイナリは上限を下げて捕捉されないこと・診断・終了コードを、既定の上限は出荷の経路と同じ関数を `FakeClock` で呼んで確かめる。既定の 20,000,000 fuel を tree と `--vm` で使い切る実行は (b) に残るので、script も実行する量も軽くならない。B: (a) だけにし、既定の上限の値は `LegacyBudgetEnv` の空の `budget`・`vm_budget` の `total_fuel` が 20,000,000 であることの単体の確かめと、変えない `cli_default_budget_is_finite_in_both_engines` に任せる。C: (b) だけにし、CLI のバイナリでの確かめをやめる。根拠: A は issue #834 の判断の「捕捉されない・後続が実行されない・診断が上限を示す、を両 engine で測る中身を減らさない」「既定の上限の値の確かめを落とさない」を満たし、壁時計に依らない（原則 9）。#615 の「スクリプトを軽くしない」は、字義どおりには #615 のスライス（fix-vm-heap-scope-charge-cost、done）の望むことで、守っていたのは VM の 1 反復の固定費の退行を CI で見逃さないことだった。その固定費は HSC-AT-04・05 の手順で測るもので、30 秒の上限の壁時計で測るものではない。A は既定の上限で使い切る実行を残すので、#615 の字義にも反しない。B は F1-AT-09 の script を既定の上限で流す観測が無くなり（既定の上限で止まることは別の script の `cli_default_budget_is_finite_in_both_engines` が見る）、#615 の「スクリプトを軽くしない」と同じ向きに見えうる。C は出荷するバイナリの終了コードと診断の表示を F1-AT-09 で測らなくなり、CI で測る範囲が狭まる。マニフェストに反しうる選択肢: C（原則 9。CI で測る範囲を狭める）。時間の上限の延長・`#[ignore]`・`Coverage` でだけ外す・assert を弱める形は、issue #834 の判断と手順書 §6.1 の 6 のとおり原則 9 に反しうるので選択肢に挙げない。

- **決定記録（判断役が選択（PR #835）。Q1=blocked（決めない 2））**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/835#issuecomment-7971932388 、決定 https://github.com/kamonabe1927/Tsumugi/pull/835#issuecomment-7972011273 。
  - **Q1 = blocked（決めない 2）**: 争点は kamonabe の書き込み（issue #615）の読み方で、判断役は字義どおりで最も厳しい読み方を採った（[開発ループの守り](loop-guard.md) §4.3）。#615 の「望むこと」は `f1_fuel_limit_is_not_catchable_in_both_engines` と `cli_default_budget_is_finite_in_both_engines` を名指しし、期限やスライスの限定を書いていない。最も厳しい読み方は「この 2 つのテストは、既定の上限まで回す重い実行を、CLI の 30 秒の上限の下に置いたまま保つ」で、A・B・C のどれもこれを満たさない。A の (a) は本体が空の無限ループの上限を下げるので、この script では「軽くする」と中身が同じで、(b) は重い実行を子プロセスの 30 秒の上限の外に移すので、上限を延ばすより強い緩め方になる。HSC-AT-04・05 は実装 PR の本文に 1 回貼った計測で、CI で続けて測るものではなく、HSC-AT-03 は 2 つのテストの本体と属性を変えないことを #615 の「緩めない」として記録している。issue #663 の資料（GitHub の外の kamonabe の説明）は、#615 の方針がすべてのテストには当てはまらないと言うまでで、名指しされたこの 2 つに当てはまらないとは言っていない。採らなかったもの: A（原則 9 に照らした比較では 3 つの中で最もよく、測る中身は減らないが、#615 の最も厳しい読み方を満たさない）、B（既定の上限で F1-AT-09 の script を流す観測が無くなり、#615 の字義にも反する。原則 9）、C（出荷するバイナリの終了コードと診断を F1-AT-09 で測らなくなる。原則 9）。
  - 反映: スライスを `blocked`（`blocked_reason` の末尾に `決めない 2`、`blocked_at = "2026-12-22T23:37:00Z"`、`sleep_round = 1`）にし、設計 PR #835 をその状態整理の PR に直した（`Closes #834`。[開発ループの守り](loop-guard.md) §4.3・§4.5、[開発ループ手順書](loop-runbook.md) §7.3 の 3）。寝かせたあとの再挑戦（目覚め）では、#615 の「テストを緩めない」がこの 2 つのテストに今も掛かるか（kamonabe の書き込みがあればそれに従う）と、重い実行を 30 秒の上限の下に残したまま直す形（#615 のときのような実装の側の直し）を見直す。判断役の材料: 設計役の手元の計測（debug、`bf4846e`、既定の上限の `--vm` 6.00 秒）は #615 の時点（debug 8.3〜11.1 秒）より速く、実装の退行は今回は示されていない（判断役は測り直していない）。

### fix-f1-at-09-cli-timeout の目覚めの設計（テストを変えず、VM の 1 命令の固定費を下げて計装ビルドの時間に余裕を戻す）

> 状態: **ready**（目覚め。[開発ループの守り](loop-guard.md) §4.5、[開発ループ手順書](loop-runbook.md) §6.2 の 6）。上の「fix-f1-at-09-cli-timeout 実装スライス」小節（PR #835）の実装範囲・受入基準 FCT-AT-01..03 は blocked の前の記録で、着手の対象ではない。着手の対象はこの小節の実装範囲と受入基準 FCW-AT-01..05 である。判断の候補 Q1・Q2 は判断役が選択（PR #856。Q1=A・Q2=A、末尾の決定記録）。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。

**止まった原因と前提の見直し。** PR #835 の判断（Q1=blocked（決めない 2））は、issue #615 の kamonabe の「テストを緩めない（30 秒の上限を延ばさない、ignore にしない、スクリプトを軽くしない）」を字義どおりで最も厳しく読み、「名指しされた 2 つのテスト（`f1_fuel_limit_is_not_catchable_in_both_engines`・`cli_default_budget_is_finite_in_both_engines`）は、既定の上限まで回す重い実行を、CLI の 30 秒の上限の下に置いたまま保つ」とした。PR #835 の候補 A・B・C はどれもテストの形を変えるもので、これを満たさなかった。決定記録は、目覚めで「重い実行を 30 秒の上限の下に残したまま直す形（#615 のときのような実装の側の直し）」を見直すよう書いている。

- いまの main（`1449143`）で確かめたこと: #615 のあと、この 2 つのテストについての kamonabe（user id 19951033）の GitHub 上の書き込みは無い（2026-12-20 以降の issue のコメント・issue を REST で読んだ）。止まった原因（#615 の書き込み）は残っている。
- 前提の見直し: 共通する原因は「直す対象をテストの形に置いたこと」である。#615 と同じく直す対象を実装の側（計装ビルドの `--vm` の 1 命令あたりの固定費）に置けば、テスト・`cli_fixture.rs`・スクリプト・上限の値に触れずに済み、最も厳しい読み方を満たす。スライスの ID・`order` は変えず、目標を「テストを作り直す」から「テストを変えずに、テストが 30 秒の上限の下で余裕を持って通るように VM の固定費を下げる」に置き換える。テストの形を変える案（PR #835 の A・B・C）はこの小節では採らない。

設計時点（main `1449143`）の事実:

- 時間切れは続いている: PR の CI の run 51537178740（`docs/placeholder-rev-007`、763b157、2026-12-24、docs だけの PR）で、`Coverage` だけが `tests/support/cli_fixture.rs:33` の `uncatchable [vm=true]: 30秒以内に完了しませんでした` で落ちた（`f1_fuel_limit_is_not_catchable_in_both_engines`。ほかのジョブは成功）。main の push の CI は 2026-12-22 の ae72743（run 51095577608）のあと、`Coverage` の失敗は無い（2026-12-26 までの 17 回。失敗した run は `Test (macos-latest)` の runner 起因の取り消しだけ）。通ったり落ちたりで、壁時計が余裕の際にある。
- テストは変わっていない: `tests/integration.rs:4322-4346`（`f1_fuel_limit_is_not_catchable_in_both_engines`。`while true` を legacy の上書き無しで CLI の tree と `--vm` に流し、期待する診断は `上限: 20000000`）、`tests/integration.rs:684`（`cli_default_budget_is_finite_in_both_engines`）、`tests/support/cli_fixture.rs:8` の `DEFAULT_TIMEOUT` 30 秒。
- 手元の時間（4 コアの macOS、debug、`1449143`、F1-AT-09 の script を CLI のバイナリで 1 本）: tree 4.56 秒、`--vm` 5.97 秒。落ちるのは `--vm` の側だけである（issue #834・PR #835・run 51537178740 とも `[vm=true]`）。
- `--vm` の実行の内訳（同じ機械、debug、macOS の `sample` で 4 秒、実行中のスレッドの top of stack の上位）: `_platform_memmove` 354、`Vm::dispatch` 352、`Vm::run_frames_loop` 273、`OpCode::clone` 229、`Vm::finish_instruction` 92、`CumulativeRequest` の iter の `next` 92、`memcpy` の stub 81、`BudgetChargeAccumulator::note`・`position`・`group_key` の合計 約 120、`BudgetLedger::reserve`・`Reservation::commit_all`・`committed_of`・`move_to_committed` の合計 約 100。`memmove`・`memcpy`・`OpCode::clone` の合計（約 660）は、`run_frames_loop` が `HeapFrameEnter`・`HeapFrameExit` 以外の命令を 1 つ実行するたびに `OpCode` を複製する箇所（`src/vm.rs:1621-1627` の `FastOp::Other(other.clone())`）から来る。`OpCode` は `String` を持つ腕（`GetGlobal(String)` など。`src/opcode.rs:32` 以下）を含む enum で、`Charge(ChargeKind)`・`Loop(usize)` のような小さい命令でも enum 全体を写す。
- fuel の課金は `Vm::charge`（`src/vm.rs:2153-2160`）が `BudgetLedger::charge_fuel`（`src/budget.rs:1885`）を呼び、その中で予約（`src/budget.rs:1772` の `reserve`）と確定（`src/budget.rs:1234` の `commit_all`）と accumulator への通知（`src/audit.rs:1198` の `note`）を通る。`Charge(LoopIteration)` は反復ごとに 1 回（`src/compiler.rs:800`・`:893`）。この経路は tree と共有である。
- fix-vm-heap-scope-charge-cost（done、issue #615）は `HeapFrameEnter`・`HeapFrameExit` を複製せずに実行する形にした（`src/vm.rs:1617-1647` のコメント）。ほかの命令の複製はそのまま残っている。

- **実装範囲**:
  1. `run_frames_loop` の命令の取り出しで、命令ごとの `OpCode` の複製をやめる（参照で実行する、または `Rc` で共有した chunk の位置で引くなど。形は実装役が選び、実装 PR 本文に書く）。`dispatch` の腕の処理の中身と順序は変えない。
  2. 1 で FCW-AT-04 に届かなければ、fuel の課金の経路（`BudgetLedger::charge_fuel` の予約・確定と accumulator の通知）の内部の固定費を下げる。課金の点・量・順序、`BudgetCharged` の 256 charge の切り出し、`flush` の時点は変えない。
  3. opcode の集合・compiler の出力・verifier・yield 可能点の side table・`DEFAULT_TOTAL_FUEL`・`BudgetConfig::standard` は変えない。
  4. 届かなければ、テストを緩めず、数値（下の「時間の測り方」の値）を添えて止まり、判断の候補を出す。
- **範囲外**（変えないもの）:
  - `tests/support/cli_fixture.rs`、`f1_fuel_limit_is_not_catchable_in_both_engines`・`cli_default_budget_is_finite_in_both_engines` の本体と属性、テストの `#[ignore]`・`cfg_attr(..., ignore)` の有無、`.github/` の CI の設定（凍結）。
  - 言語の挙動、出荷する CLI の口と振る舞い（stdout・stderr・終了コード）、課金の点と量、監査の event の件数・中身・順、tree と VM の一致。
  - tree の実行の速さ（落ちているのは `--vm` だけ。2 で共有の課金の経路が軽くなるのは副作用として許す）。
  - 同じ時間切れがほかのテストで出れば、手順書 §6.1 の 6 のとおり別の issue で扱う。
- **受入基準**:
  - **FCW-AT-01（観測値が変わらない）**: `cargo test` が既存の期待値を変えずに通り、`tests/vm_parity.rs` の既知の差分一覧が 0 件のまま gate が通る。fix-vm-heap-scope-charge-cost の HSC-AT-01・HSC-AT-02 のテスト（`tests/vm_parity.rs` の `hsc_at_01_heap_scope_cost_cases_match`、`src/vm.rs` の `heap_scope_charge_cost_tests::hsc_at_02_scope_charge_points_unchanged`）も無改変で通る。確かめ方: CI。
  - **FCW-AT-02（課金の通知が変わらない）**: 2 に手を入れたときは、crate 内の `#[cfg(test)]` の test で、fuel と `HeapBytes` のグループを交互に通知したときの 256 charge の切り出しと `flush` の後の `BudgetCharged` の列が、実装の前の main と同じになることを確かめる（期待値は数値で持つ。実装の前の main で同じ test を流した値）。1 だけのときは該当なし（実装 PR 本文にそう書く）。
  - **FCW-AT-03（テストを緩めていない）**: `git diff origin/main...HEAD -- tests/support/cli_fixture.rs` が空で、`tests/integration.rs` の 2 つのテストの本体と属性に差分が無く、`.github/` に差分が無い。確かめ方: 実装 PR 本文に diff の結果を貼り、レビュー役が確かめる。
  - **FCW-AT-04（計装ビルドの時間）**: 下の「時間の測り方」で、同じ機械で測った F1-AT-09 の script の `--vm` の 4 本同時の最も遅い 1 本が、main（実装の前）の同じ値の 0.70 倍以下で、1 本ずつ 5 回の中央値も 0.70 倍以下（判断役が選択（PR #856）、Q2=A）。確かめ方: 実装 PR 本文に測った機械（コア数）・各回の値・中央値・比を貼る。
  - **FCW-AT-05（CI）**: 実装 PR の CI の `Coverage` が成功する（再実行で通したものは数えない）。
- **時間の測り方**（FCW-AT-04。CI の workflow は凍結されていて測る job を足せず、壁時計を `cargo test` の assertion にすると揺れるので、手順を固定して実装 PR 本文に結果を貼る。fix-vm-heap-scope-charge-cost の HSC-AT-05 の手順と同じ形）: 比べる commit（main と PR の head）ごとに `RUSTFLAGS="-C instrument-coverage" cargo build --target-dir target/cov` を作り（`LLVM_PROFILE_FILE=/dev/null`）、F1-AT-09 の script（`try\n  while true\n  end\ncatch e\n  print("caught")\nend\nprint("after")\n`）を `--vm` で 1 本ずつ 5 回流して経過時間の中央値を取り、続けて 4 本を同時に流して最も遅い 1 本の時間を取る。ほかの重い処理を止め、2 つの commit を同じ機械で続けて測る。参考に debug の `sample`（macOS）か `callgrind`（Linux）の上位も貼ってよい（基準にはしない）。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B1〜B6 のどの境界も動かさない（VM の内部の命令の取り出しと課金の経路の内部の速さだけで、capability・host function・audit sink の口と OS の境界は変えない）。触る脅威は TM-005（CPU の枯渇。fuel・watchdog の判定の点を変えずに 1 命令の重さを下げる向きで、§11 の TM-AT-05 の既存の受入試験（このテストを含む）と FCW-AT-01 で確かめる）と TM-016（予算超過を script が捕まえて続ける。F1-AT-09 のテストを変えずに通すことで TM-AT-16 の観測を保つ）。
- **想定の変更規模**: `src/` 約 40〜200 行（`src/vm.rs` の `run_frames_loop` の命令の取り出しと `dispatch` の引数 30〜120、2 に手を入れたときの `src/budget.rs`・`src/audit.rs` 20〜80）。test は 0〜120 行（FCW-AT-02 の crate 内の test）。触る仕組みは VM の 1 命令の固定費 1 つ。受入基準 5（FCW-AT-01..05）。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。計測（2 つの commit の計装ビルドと実行）に 20〜30 分かかるので、実装役は先に main の値を取ってから手を入れる。
- **done PR で行う逸脱一覧の更新**: この spec の逸脱一覧は変えない（観測値の逸脱ではない）。FCW-AT-04 の値は実装 PR 本文に残す。
- **ほかのスライスとの関係**: この小節の設計 PR は #856（`design_pr` を #835 から #856 にした）。PR #831 は一時停止のあと `loop:stuck` で閉じ、出し直し（PR #842）で進んだので、このスライスを待つ PR は今は無い。fix-vm-heap-scope-charge-cost（done）の HSC-AT-01・02 のテストを FCW-AT-01 の確かめに使う。

判断の候補（PR 本文にも同じものを書く）:

- **Q1**: 目覚めで直す対象をどこに置くか。A（推奨）: 上のとおり、テストを変えずに VM の 1 命令の固定費（命令の複製、届かなければ fuel の課金の経路の内部）を下げる。B: PR #835 の候補 A（CLI は上限を下げ、既定の上限は `FakeClock` で bin の test に移す）に戻す。C: 進められる形が無いとして寝かせ直す（`sleep_round` を 2 にする）。根拠: A は #615 の「テストを緩めない（30 秒の上限を延ばさない、ignore にしない、スクリプトを軽くしない）」を字義どおりで最も厳しく読んでも満たし（テスト・`cli_fixture.rs`・script・上限の値に差分が無い）、#615 と同じく実装の側を直す（原則 9、loop-guard §4.3 の kamonabe の書き込みの読み方）。観測値を変えないので原則 5 にも沿う。B は PR #835 で最も厳しい読み方を満たさないとされた形で、kamonabe の新しい書き込みが無い今、同じ理由で blocked になる。C は A という進められる形があるのに寝かせることになり、時間切れが PR の CI を偶然で止め続ける（run 51537178740）。マニフェストに反しうる選択肢: B（#615 の最も厳しい読み方に反し、原則 9 の「テストを緩めない」を弱める読み替えになりうる）。時間の上限の延長・`#[ignore]`・`Coverage` でだけ外す・assert を弱める形は選択肢に挙げない。
- **Q2**: 余裕の基準をどう置くか。A（推奨）: 同じ機械で main と比べた比で、4 本同時の最も遅い 1 本と 1 本の中央値がどちらも 0.70 倍以下。B: fix-vm-heap-scope-charge-cost と同じく #607 の前（`a206844`）との比（1.10 倍以内）にする。C: 絶対値（4 本同時の最も遅い 1 本が 20 秒未満など）。根拠: A は機械に依らず再現できる比で（原則 9）、issue #615 の計測（計装ビルドの 4 本同時 19.9 秒、8 本 37.8 秒）では 30 秒の上限との差が並列の負荷で消えるので、0.70 倍で 4 本同時の値が 30 秒の半分前後になり、8 本同時程度の負荷にも余裕が残る。B は #615 のスライスがすでに満たした基準で、それでも時間切れが続いているので余裕の基準にならない。C は機械と負荷で値が変わり、実装役・レビュー役の手元で同じ判定にならない。マニフェストに反しうる選択肢: なし。

- **決定記録（判断役が選択（PR #856）。Q1=A・Q2=A）**: 判断 https://github.com/kamonabe1927/Tsumugi/pull/856#issuecomment-8087832847 。
  - **Q1 = A**（直す対象を実装の側に置き、テストは変えない）: kamonabe の書き込み（issue #615）の読み方が争点のときは、字義どおりで最も厳しい読み方を採る（[開発ループの守り](loop-guard.md) §4.3）。PR #835 の決定記録では、最も厳しい読み方を「名指しされた 2 つのテストは、既定の上限まで回す重い実行を、CLI の 30 秒の上限の下に置いたまま保つ」とした。A は `tests/support/cli_fixture.rs`・2 つのテストの本体と属性・script・上限の値・`.github/` に差分を作らない（FCW-AT-03）ので、この読み方を満たす。opcode の集合、課金の点と量と順、監査の event、tree と VM の一致を変えないので原則 5 に沿う。FCW-AT-01・02 と計測（FCW-AT-04）で裏付けるので、原則 9 と優先順位の表の「再現可能な検証」にも沿う。速さを競う最適化ではない。原則 6 を裏付ける F1-AT-09 の観測を runner の偶然から外すためのものなので、「目指さないもの」（最大の実行速度）にも当たらない。スライスの目標は「テストを作り直す」から「テストを変えずに VM の固定費を下げる」に変わるが、言語の挙動・公開 API は変えない。複製をやめるだけで FCW-AT-04 に届くかは、実装してみないと分からない。届かなければ、実装範囲 4 のとおりテストを緩めずに、数値を添えて止まる。採らなかったもの:
    - B: PR #835 の判断で、#615 の最も厳しい読み方を満たさないとされた形である。kamonabe の新しい書き込みが無く、読み方は変わらないので、選べば弱い読み替えになる（原則 9）。
    - C: A という進め方があり、それは最も厳しい読み方を満たし、マニフェストにも反しない。したがって「進められる形が無い」（loop-guard §4.5）に当たらない。寝かせると、原則 6 を裏付けるテストが通ったり落ちたりする状態が続く（原則 9）。
  - **Q2 = A**（余裕の基準は、同じ機械で実装の前の main と比べた比で置く。計装ビルドの 4 本同時の最も遅い 1 本と、1 本ずつ 5 回の中央値が、どちらも 0.70 倍以下）: 比は機械の速さに依らないので、実装役とレビュー役が別の機械で測っても同じ判定になる（原則 9）。手順は fix-vm-heap-scope-charge-cost の HSC-AT-04・05 と同じ形である。この基準はテストを緩めるものではなく、実装の側に課す条件で、テストの 30 秒の上限はそのまま残る。CI の `Coverage` が再実行なしで通ることは、FCW-AT-05 が別に確かめる。0.70 という値は、設計役が #615 の計測から置いた目安で、判断役が選んだのは「比で置く」ことである。値に届かないときは、値を下げて通さない。実装範囲 4 のとおり止まって、判断の候補にする。採らなかったもの:
    - B（a206844 との比で 1.10 倍以内）: #615 のスライスがすでに満たした基準で、そのあとも時間切れが出ている（run 51095577608・51148905329・51537178740）。
    - C（絶対値）: 値が機械と負荷で変わり、測る人によって判定が変わる（原則 9）。

### placeholder-rev-007 の棚卸しと分割案（REV-007 の残り：context の state と execution ごとの state・meter の分離）

ロードマップの REV-007（`ExecutionContext` の session state と run meter を request ごとに分離）の残りを棚卸しし、分割案を示す。
このスライスは placeholder で、分割前の 1 本のままでは「触る仕組みは 1 つまで」「受入基準は 5 項目以内」（[開発ループ手順書](loop-runbook.md) §14.1）に収まらないので、
この小節では実装範囲を決めず、選択肢のある点を下の「判断の候補」にした。判断（末尾の決定記録）を受けて、`slices.toml` の placeholder-rev-007 を `rev-007-exec-state-tree`・`rev-007-exec-state-vm` の 2 本（どちらも `todo`）に置き換えた。2 本の小節（実装範囲・受入基準）は、`depends_on` の 4 本が done になってからの設計 PR で書き、そこで `ready` にする。

**目標（どの節が求めているか）**

- §13: budget の使用量は execution ごとに新しい `BudgetUsage` で数え、同じ context の使用量を手で戻す公開 API は持たない。execution 間では context だけを引き継ぐ。
- §3・§9.1: budget・deadline・capability・cancellation token は execution の request（`ExecutionRequest`）が所有する。
- [組み込みAPI仕様](embedding-api.md) §10 規則 7: capability・arguments・environment・stdio・token は context へ保存せず、terminal 後に破棄する。

**設計時点の事実**（main `f68e5684beb9f059a7c6cef6953d3afad3866720` のコードを読んで確かめた。実行での再現はしていない）

1. tree の評価器 `Evaluator`（`src/eval.rs:554`）は、context に残すべき state（`env`、展開済み module の `graph_expanded`・`graph_record_tokens`、`next_function_id`、closure の retain の表など）と、execution ごとの state・meter（`budget: BudgetLedger` のうち使用量の counters・config〔deadline を含む〕・clock・cancellation token、`slice_fuel`、`session`、`capabilities`、`script_args`、`pending_exit`、`pending_host_call`・`open_host_call`、`next_host_operation_id`、`audited_host_elements_left`、`yield_pairs`、`audit_events`、`host_effects_may_remain`、`last_budget_resource` など）を同じ struct の field として持つ。ただし `BudgetLedger` は context に残る heap 台帳も持つ（live heap を execution をまたいで baseline として持ち越し、`Env` と `heap_handle()` で handle を共有する）ので、`budget` をまるごと execution ごとの state には数えられない（`BudgetLedger::begin_repl_submission`〔`src/budget.rs:2789-2809`〕は heap の limit と peak だけを据え直し、live は残して counters を 0 にする）。scheduler の `ExecutionContext`（`src/engine.rs:385`）も facade の `ExecutionContext`（`src/embedding.rs:2725`）も、この `Evaluator` を 1 つ所有する。
2. execution ごとの state を execution の開始で戻す処理は、入口ごとに手で並べた 3 つの列にある: `Evaluator::reset_budget`（`src/eval.rs:869`。heap 台帳を含めて台帳を作り直し、`Env` に heap handle を配り直す〔`:893`〕）、`rearm_budget_for_repl`（`:907`。facade の `Engine::run`・`run_audited`・REPL。台帳を作り直さず使用量を 0 から数え直し、heap 台帳の live は baseline として持ち越す〔`:898` の doc、`:925`〕）、`begin_handle_audit`（`:1503`。scheduler の監査付きの handle。監査の field だけを戻し、使用量・deadline・token は戻さない）。3 つの列の違いには、揃っていないだけのもの（監査の field）と、わざと違うもの（heap 台帳を作り直すか持ち越すか。fix-link-context-baseline-charge）がある。3 つの列は戻す field が揃っておらず、`begin_handle_audit` が台帳に触れないことが、下の表の scheduler の 3 つの逸脱（使用量・deadline・token の持ち越し）の共通の原因である。terminal で捨てる側は `finalize_session`（`:1930-1954`）が pending host call などを捨てる（fix-resumed-host-call-leak）。
3. VM（`src/vm.rs`）も同じ形で、`begin_repl_submission`（`:905`）・`begin_execution`（`:914`）が共通の `begin_submission_with` で台帳と監査の field を戻す。
4. facade の tree の経路は、`install_execution_state`（`src/embedding.rs:4177`）で request の arguments と capability を評価器へ入れ、terminal のあと capability と host function registry は戻す（`:4166-4167`）が、`script_args` は戻さない。VM の経路（`install_vm_execution_state`、`:3939`。terminal のあとの `:3927-3932`）も capability だけを空に戻し、`script_args` は残す。次の `run` は arguments を入れ直すが、pre-cancel の経路では入れ直さない（tree の `install_execution_state` は `set_script_args`〔`:4217`〕より前の `:4209` で `Cancelled` を返し、VM も `:3950` で返して `:3955` に届かない。判断役が main で確かめた（PR #848））。pre-cancel は命令を 1 つも実行しないので、どちらの場合も script から前の arguments は読めないが、§10 規則 7 の「terminal 後に破棄する」とは食い違う。この差は embedding-api の逸脱一覧に行が無いので、この PR で行を足した。
5. scheduler の `ExecutionContext` は、request でなく context の公開メソッドで execution の入力を受け取る: `set_script_args`（`src/engine.rs:427`）、`set_capabilities`（`:453`）、`set_host_registry`（`:461`）、使用量を手で戻す `reset_step_budget`（`:440`）。

**すでにあるスライスとの重なり**

REV-007 の残りのうち、観測できる挙動の差はすでに別のスライスにしてある（todo の 5 本は `parent` が REV-007 でない）。

| 残り | スライス | 状態・order |
|---|---|---|
| scheduler の deadline を execution ごとに据え直さない | fix-scheduler-deadline-per-execution | todo・65 |
| scheduler の `ExecutionContext::reset_step_budget` | fix-scheduler-context-reset-step-budget | todo・88 |
| scheduler の使用量を execution ごとに新しく数えない（D-136） | fix-execution-budget-usage-fresh | todo・90 |
| scheduler の cancellation token を execution ごとに作らない（issue #363） | fix-handle-execution-cancel-token | todo・143（設計 PR #423 で小節あり） |
| scheduler の request が budget・capability・token を持てない（§3・§9.1 の逸脱一覧の行） | placeholder-e10-scheduler-facade-unify（embedding-api E10） | todo・181 |
| REPL の submission の budget | fix-repl-submission-budget | done |
| terminal で未消費の host call を捨てる | fix-resumed-host-call-leak | done |

これらに入っていない REV-007 の残りは次の 2 つである。

- **R1（構造）**: 事実 1〜3 の、execution ごとの state・meter を context と同じ struct に置き、入口ごとの手の列で戻す形。tree と VM の両方にある。列が揃わないこと自体が、上の scheduler の 3 つの逸脱を生んだ原因で、直さなければ field を足すたびに同じずれが起きうる。
- **R2（§10 規則 7 の arguments）**: 事実 4 の、facade の tree・VM の経路が terminal のあと `script_args` を context に残すこと。公開 API からは観測できない。

**分割案**（Q1・Q2 が A のとき）

- `rev-007-exec-state-tree`: tree の `Evaluator` の execution ごとの field を 1 つの内部 struct に集め、3 つの入口（`reset_budget`・`rearm_budget_for_repl`・scheduler の execution の開始）がその struct を同じ constructor で作り直す形にする。terminal で struct ごと捨て、arguments も捨てる（R2）。観測できる挙動は変えない（既存テストの期待値を変えない）。公開 API は変えない。
- `rev-007-exec-state-vm`: VM の同じ field を同じ形にする。tree と分けるのは、挙動・課金・監査を変えない内部の組み替えで、§14.1 の「tree と VM を同じスライスに入れる」の対象（言語の挙動・課金・監査を変える変更）に当たらないからである（Q2）。
- どちらも `depends_on` に、上の表の todo の 4 本（fix-scheduler-deadline-per-execution・fix-scheduler-context-reset-step-budget・fix-execution-budget-usage-fresh・fix-handle-execution-cancel-token）を置く。観測できる差を先にそれぞれの受入基準で直し、組み替えはそのあと既存テストを変えずに行う。E10（placeholder-e10-scheduler-facade-unify）は公開 API の breaking 変更で順序が決まっていないので、`depends_on` に置かない。
- 見積もり（粗い）: tree は `src/` 300〜600 行（field の移動と 3 入口の置き換え）、VM は 200〜400 行（execution ごとの field への参照が `src/vm.rs` に約 240 か所〔`self.budget` 153、ほか 87〕、`src/eval.rs` に約 140 か所〔`self.budget` 84、ほか 59〕あり、VM は上に外れうる。§14.1 の 1000 行には収まる見込み。判断役の数え（PR #848））。受入基準は各 3〜4 項目の見込み（既存テストが変わらないこと、入口ごとに前の execution の field が残らないことの単体テスト、arguments が terminal 後に残らないこと）。

**触る trust boundary と脅威**（分割したスライスの小節で詰める）: [脅威モデル](threat-model.md) §6 の B2（認可境界。前の execution の capability が次の execution の判定に使われないこと）。§10 の TM-020（context の再利用で前の実行の capability・args などが次の実行へ漏れる）の持ち越しを、入口ごとの手の列でなく構造で防ぐ。受入試験は §11 の TM-AT-20（context 部分・capability 部分）を指す。

判断の候補（PR 本文にも同じものを書く）:

- **Q1**: すでにあるスライスと重なる REV-007 の残りをどう扱うか。A（推奨）: 表の 4 本の fix はそのまま先に進め、このスライスは構造の組み替え（R1・R2）だけにして、分割案の 2 本に置き換える（`lineage = "placeholder-rev-007"`、4 本に `depends_on`）。B: 4 本を取り下げてこのスライスに吸収し、組み替えと挙動の直しを一緒に設計する。C: このスライスを取り下げ、REV-007 の残りは 4 本の fix と E10 で足りるとする。根拠: A は観測できる差を小さなスライスの受入基準で 1 つずつ直し、組み替えは挙動を変えない形で既存テストに守らせるので、どの段階でも同じ入力で結果が変わらない（原則 5）。手の列が揃わないという原因も残さない。B は 4 本の受入基準と組み替えが 1 本に入り、§14.1 の受入基準 5 項目・触る仕組み 1 つに収まらず、すでに小節のある fix-handle-execution-cancel-token の設計もやり直しになる。C は事実 2 の原因（入口ごとの手の列）が残り、field を足すたびに同じ持ち越しが起きうる。R2（§10 規則 7）も直すスライスが無いまま残る。マニフェストに反しうる選択肢: なし。
- **Q2**: 組み替えを tree と VM で分けてよいか。A（推奨）: 分ける（`rev-007-exec-state-tree`・`rev-007-exec-state-vm`）。挙動・課金・監査を変えない内部の組み替えなので §14.1 の同じスライスに入れる規則に当たらず、片方だけが入った間も同じ入力で結果は変わらない。B: 1 本にまとめる（§14.1 の tree・VM の行数の上限 2 倍を使う）。根拠: §14.1 の規則の理由は「片方だけが入った間に、同じ入力で結果が変わる」ことで、組み替えだけならそれが起きない。B は 1 本の差分が大きくなり、レビューで挙動不変を確かめる範囲が広がる。ただし組み替えの途中で挙動の差が見つかったときは、そのスライスで直さず止まり（documentation-guide「実装中に止まる場合」）、tree と VM の両方に当てる fix にする。マニフェストに反しうる選択肢: なし（B も反しない）。
- **Q3**: execution ごとの state の内部の形をどうするか（公開 API には現れない内部のデータ構造）。A（推奨）: `Evaluator`・`Vm` の中に execution ごとの field を集めた 1 つの struct を field として持ち、execution の開始で新しい値に置き換え、terminal で既定の値に戻す。評価器の関数の引数は変えない。B: execution ごとの struct を `Evaluator` の外に出し、`run_slice` などに `&mut` で渡す。根拠: A は今の関数の形と呼び出し元を変えずに「開始で作り直す」を 1 か所にでき、差分が §14.1 に収まる見込み。B は context と execution の分離が型の上でも明確になるが、評価器の内部の関数のほとんどの引数が変わり、tree だけで 1000 行を超えうる。B の形は E10（facade と scheduler の統合）で request と handle の型を決めるときに改めて選べる。マニフェストに反しうる選択肢: なし。

- **決定記録（判断役が選択（PR #848）。Q1=A・Q2=A・Q3=A）**: 決定 https://github.com/kamonabe1927/Tsumugi/pull/848#issuecomment-8025226821 。
  - **Q1 = A**: 観測できる差（scheduler の deadline・使用量・token・`reset_step_budget`）は、すでにある 4 本の fix（fix-scheduler-deadline-per-execution・fix-scheduler-context-reset-step-budget・fix-execution-budget-usage-fresh・fix-handle-execution-cancel-token）がそれぞれの受入基準で直す。このスライスは挙動を変えない組み替え（R1・R2）だけにし、`rev-007-exec-state-tree`・`rev-007-exec-state-vm`（`lineage = "placeholder-rev-007"`、4 本を `depends_on`）に置き換える。理由: どの段階でも同じ入力で結果が変わらない（原則 5）。1 本ごとの範囲が小さく、確かめやすい（原則 8・9）。採らなかったもの: B（4 本の受入基準と組み替えが 1 本に入り、§14.1 に収まらない。挙動の直しと組み替えが同じ差分に混ざり、挙動不変を既存テストで守らせる形が取れない。設計 PR #423 の小節もやり直しになる）、C（R2 と入口ごとの手の列という原因が、直すスライスの無いまま残る。TM-020 の持ち越しを構造で防ぐ機会を捨てる。原則 6・9）。
  - **Q2 = A**: tree と VM を分ける。§14.1 が同じスライスに入れさせるのは言語の挙動・課金・監査を変える変更で、Q1=A の組み替えは既存テストの期待値を変えない内部の変更なので対象でない。分けたほうが 1 本の差分が小さく、挙動不変を確かめる範囲が狭い。**条件**: 組み替えの途中で挙動・課金・監査の差が見つかったら、そのスライスで直さずに止まり（documentation-guide「実装中に止まる場合」）、tree と VM の両方に当てる fix にする。R2 の arguments を捨てる変更も、公開 API から観測できないことを受入基準で確かめる。採らなかったもの: B（2 つの struct の組み替えが 1 本の差分に入り、レビューの範囲が広がる。2 倍の行数の上限は挙動を変える変更を一緒に入れるための枠で、ここで使う理由が無い）。
  - **Q3 = A**: `Evaluator`・`Vm` の中に execution ごとの field を集めた 1 つの struct を field として持ち、execution の開始で新しい値に置き換える。関数の引数は変えない。理由: §13 の「execution ごとに新しく数える」と §10 規則 7 の「terminal 後に破棄する」を満たせる。A は参照の書き換えで済むが、B はそれに加えて関数の引数と呼び出し元が変わるので、必ず A より大きい。参照の数は上の見積もりのとおり（原則 8・9）。採らなかったもの: B（型の上の分離は明確になるが、挙動を変えない組み替えとしては差分が大きく、1000 行に収まるか分からない。E10〔placeholder-e10-scheduler-facade-unify〕で request と handle の型を決めるときに改めて選べる）。
  - **設計で守ること**（判断役が main で確かめた材料）: terminal のあとも読まれる値がある。使用量（公開の `ExecutionContext::budget_usage`、`src/embedding.rs:2895`。scheduler の `src/engine.rs:806`・`:845`・`:880`・`:890` など）、監査の drain、`pending_exit`、`last_budget_resource` である。そのため Q3=A の「terminal で既定の値に戻す」は、これらの値が terminal のあとに読めることを変えない範囲で決める（戻すのは次の execution の開始、または読まれ終わったあと）。変わるなら Q2 の条件のとおり止まる。2 本の小節では、どの field を terminal で捨て、どれを次の開始まで残すかを field ごとに書く。
  - **設計で守ること**（PR #848 のレビューの機械的 1 で足した）: execution ごとの struct を作り直しても、`BudgetLedger` の heap 台帳の live と `Env` の heap handle は持ち越す（fix-link-context-baseline-charge のテストの期待値を変えない）。`reset_budget` と `rearm_budget_for_repl` の台帳の扱いの違い（作り直すか持ち越すか）は残す。台帳を struct の外に残すか、counters だけを struct に入れるかは、2 本の小節で決める。
- **決定記録（判断役が選択（PR #848）。Q4=A）**: 決定 https://github.com/kamonabe1927/Tsumugi/pull/848#issuecomment-8031681125 。Q4 は PR #848 のレビュー（選択肢あり 1）から出た判断の候補で、分割した 2 本に `lineage = "placeholder-rev-007"` を付けるかを問うた。
  - **Q4 = A**: `rev-007-exec-state-tree`・`rev-007-exec-state-vm` に `lineage` は付けない。2 本は placeholder を大きさ（[開発ループ手順書](loop-runbook.md) §14.1）で分けたスライスで、`slices.toml` の `lineage` の定義（「前提の見直しや審査の引き継ぎで生まれたスライスに、元のスライスの id を書く」）のどちらにも当たらない。理由: (1) [開発ループの守り](loop-guard.md) §4.3 が `lineage` のあるスライスを 3 件目で `blocked` にするのは、分けて数え直すことで止まらなくなるのを防ぐためで、placeholder-rev-007 には審査の疑いの issue が 1 件も無く（判断役が `needs-design` の issue を全件見て、rev-007 を含む題は 0 件）、数え直しで逃げる件数が無い。外しても守りは弱まらない。(2) 手順書が `lineage` を付けさせるのは §6.1 の前提の見直しと審査の引き継ぎの 2 つだけで、大きさでの分割には書いていない。(3) main の `slices.toml` の先例 4 か所（compile-parse-budget、audit-handle-path-sink で分けた 2 本など）は、どれも「`lineage` は付けない」と理由付きで書いている。(4) 付けると、小節もまだ無い 2 本が最初から前提の見直しを受けられず（loop-guard §4.3）、判断役の「`lineage` を持つスライスをさらに分ける選択肢は選ばない」も掛かる。2 本の見積もりは上に外れうる（上の見積もり）ので、後続の設計で §14.1 に収まらないと分かったときに分け直す余地を残す（原則 8・9）。採らなかったもの: B（`lineage` を付けたまま例外の理由を書く。マニフェストには反しないが、定義と 4 つの先例から外れる例外を作り、loop-guard §4.3 の止まり方を本来の対象でないスライスに広げる。系統を追う利点〔loop-guard §4.5 の「同じ系統」〕も、元の placeholder が分割で `slices.toml` から消え、審査の疑いも持たないので、結び付けて数える相手が無い）。
  - 反映: `slices.toml` の 2 本から `lineage` を外し、エントリ直前のコメントに「`lineage` は付けない」と理由と先例を書いた。上の Q1 = A の文言（`lineage = "placeholder-rev-007"`）は判断の時点の記録として書き換えず、`lineage` については本 Q4 = A が優先する。

### placeholder-rev-010 実装スライス（script の Int から `usize` への変換を checked にし、List の要素数の検査を確保の前に正しく行う）

> 状態: **ready**（本小節は設計時点の記録）。進捗は [`slices.toml`](slices.toml) の `placeholder-rev-010` を正とする。[詳細レビュー報告書](../semantic-review/Tsumugi-detailed-review-20260907.md) の REV-010 を直す。§7.1 の「byte 長変換は `checked_*` を使う」「wrapping 更新してはならない」と §15.1 の「`usize` 変換で wrap しない」を、List・Str の index・`slice`・`range` に当てる。判断の候補 Q1〜Q3 を設計 PR #886 に出し、判断役が Q1〜Q3 = A を選択した（PR #886）。下の実装範囲・受入基準はその形で書いてある。選んだ内容と理由は下の「決定記録」に書く。

- **設計時点の事実**（main `0d5988a`。探し方は 2 種類: (1) `src/` を `as usize`・`as isize`・`try_from(`・`try_into(` で grep し、当たった箇所の型を読んだ。(2) `cargo clippy --all-features --lib --bins` に `clippy::cast_possible_truncation`・`clippy::cast_sign_loss` を足して走らせ、「32-bit wide pointers」の警告を拾った。(2) は型で見つけるが macOS で有効な cfg だけを見る。(1) は cfg によらない。2 つの結果は一致した）:
  1. 32-bit target で値が切り詰められる変換は、次の 7 関数の 13 か所だけである。残りの `as usize` は `u8`・`u16`・`u32`・enum・ポインタからの変換で、32-bit でも値を失わない。

     | 場所 | 変換 | 32-bit での結果 |
     |---|---|---|
     | `builtin_slice`（`src/builtin_core.rs:383-384`） | start・end の `i64` → `usize` | `slice(xs, 0, 4294967296)` が空になる |
     | `builtin_range`（同 `:522`） | 要素数の `i64` → `usize` | `range(0, 4294967296)` の要素数が 0 になって上限の検査を通り、その後の `collect` が約 43 億要素を作ろうとする |
     | VM の `eval_index`（`src/vm.rs:3979`・`:3981`・`:3993`・`:3995`） | 範囲の検査の**前**に `i64` → `usize` | `xs[4294967296]` が `xs[0]` を返す。tree は範囲外の error なので tree と VM も食い違う |
     | tree の `eval_index`（`src/eval.rs:4556`・`:4573`）・共有の `assign_index`（`src/builtin_core.rs:211`） | 範囲の検査の**後**に `i64` → `usize` | 値は正しい（`0 <= actual < len`）。検査が離れると壊れる形なので同じ helper に寄せる |
     | `check_collection_size`（同 `:50`）・`control_stop_to_error`（`src/budget.rs:3182`） | error 文言に載せる `u64` → `usize` | 判定は `u64` で正しいが、文言の数が切り詰められる |
  2. `result_element_count`（`src/builtin_core.rs:3334`。tree は `src/builtin.rs:365`、VM は `src/vm.rs:4336` から呼ぶ、確保の前の fuel の課金の数え上げ）は、`slice` の start・end を `usize::try_from(..).unwrap_or(0)` で変換する。32-bit では `4294967296` が 0 に落ちて課金が 0 要素になる。今は `builtin_slice` も空を返すので釣り合うが、**`builtin_slice` だけを直すと、List 全体を複製しながら fuel を払わない抜け道になる**。両方を同じ helper にする必要がある。`range` の側は `u64` で数えていて正しい。
  3. `range` の要素数が `i64` に収まらないとき（`range(-9223372036854775807, 9223372036854775807)` など）は、catch できる `int_overflow` になる（`src/builtin_core.rs:519-521`。tree・`--vm` の release binary で確かめた）。§7.1 は resource の演算の overflow を `BudgetExceeded` とするので目標と食い違うが、冒頭の逸脱一覧に行が無い。何も確保せずに止まる。扱いは Q3。
  4. **64-bit でも**、host が `max_collection_elements` を `Vec` が持てる要素数より大きくすると、`range` は `capacity overflow` で panic する。`TSUMUGI_MAX_COLLECTION_SIZE`・`TSUMUGI_MAX_STEPS` を `u64::MAX` にした `range(0, 4611686018427387904)` で確かめた（tree は内部障害の exit 70、`--vm` は exit 1）。既定の上限 1,000,000 では起きない。扱いは Q2。
  5. 数だけから大きさの決まる List を作る builtin は `range` だけである（`src/builtin_registry.rs` の一覧を読んだ）。ほかは、すでにある値・読んだ byte の長さから作る。
  6. 64-bit での今の結果は tree・`--vm` で同じで、`slice` の範囲外は長さへクランプ、index の範囲外（`4294967296`・`-4294967297`・`i64::MIN`）は `index` の error、`range(0, 4294967296)` は catch できない collection の上限の error になる（release binary で確かめた）。
  7. `TsumugiError::collection_limit(line, requested: usize, limit: usize)`（`src/error.rs:677`）の呼び出しは表の 2 か所だけで、`tests/`・`benches/` には無い。隣の `single_string_limit` は `u64` を受ける。`pub mod error` の関数だが、`src/lib.rs` の冒頭は、個別モジュールを埋め込み API として安定させないと書いている。
- **実装範囲（tree と VM を同じスライスで直す）:**
  - `src/builtin_core.rs` に、変換の helper を 3 つ置く。どれも確保も課金もしない純粋な関数とする。
    - **クランプ**: `i64` の位置と長さから、0 以上・長さ以下の位置を返す。負は 0、長さを超える値は長さにする。比較は `u64` で行い、変換は長さ以下と決まった後に行う。`builtin_slice`（List・Str）と `result_element_count` の `slice` の両方がこれを使う。
    - **index**: `i64` の index（負は末尾から）と長さから、範囲内なら位置を、範囲外なら「無い」を返す。検査は `i64` のまま変換の前に行う。`assign_index`・tree の `eval_index`・VM の `eval_index` の 3 つがこれを使う。error の種類・文言・課金の位置は変えない。
    - **range の要素数**: `u64` で数え、`max_collection_elements` と「`Vec<Value>` が持てる要素数の上限」（`isize::MAX / size_of::<Value>()`。Q2=A）の両方を確保の前に確かめる。持てる上限は引数で受け取り、テストが 32-bit の値を渡せるようにする。`builtin_range` と `result_element_count` の `range` の両方がこれを使う。
  - `range` の検査の順は「`int_overflow` → `max_collection_elements` → 持てる要素数の上限 → fuel → 確保」とする。`max_collection_elements` の超過は今と同じ error（要素数と上限を載せる）、持てる上限だけの超過は同じ `CollectionElements` の超過で `requested = u64::MAX`（§7.1）とする。どちらも fuel を払わない。
  - `check_collection_size` の要素数と `TsumugiError::collection_limit` の `requested`・`limit` を `u64` にする（Q1=A）。64-bit の文言は変わらない。
  - 戻りを防ぐため、表の 7 関数・`result_element_count`・新しい helper に `#[deny(clippy::cast_possible_truncation, clippy::cast_sign_loss)]` を付ける。この lint は 64-bit の host でも 32-bit での切り詰めを警告する（上の探し方の (2)）ので、CI の clippy が `as usize` への戻りを止める。lint は `usize::try_from(..).unwrap_or(0)` には反応しないので、`result_element_count` が共有の helper を使い続けることは CUC-AT-05 のテストで固定する。
- **範囲外（逸脱）:**
  - 32-bit target の正式対応。release の対象は 64-bit の 6 つだけで（[検証・リリース・運用設計](verification-release-operations.md) §7.2）、CI にも 32-bit の job は無い。本スライスは 32-bit で build・test が通ることを確かめず、対応を宣言しない。
  - `range` の要素数が `i64` に収まらないときの `int_overflow`（事実の 3）。挙動は変えず、done にする実装 PR で冒頭の逸脱一覧に行を足す（Q3=A）。
  - 持てる要素数の上限より小さいが、実際のメモリには足りない確保の失敗。host が上限を大きくしたときだけ起き、[脅威モデル](threat-model.md) TM-006 の残余リスク（allocation failure）に当たる。
  - 幅が target で変わらない変換。`src/budget.rs` の `amount as u32`（source・import の数）は、`reserve_one` が `u32` の上限以下と確かめた量だけが届く。`now()` の `u64 as i64` は placeholder-rev-019 の範囲。
  - `usize` どうしの加算・乗算の 32-bit での overflow。上の探し方は型変換だけを見るので、数えていない。
- **既存テストと観測値:**
  - 期待値の変わる既存テストは無い見込み。関係するのは `tests/integration.rs` の `shared_builtin_range_gates_via_ledger_collection_limit_in_both_engines`、`tests/differential.rs` の `budget_boundary_collection_subprocess` と FBCa の `range`・`slice` の fuel の差（`:2243-2289`）・collection の上限が fuel より先に出る検査（`:2478-2491`）、`tests/canonical_error_inventory.rs` の index の文言で、どれも小さい値か既定の上限を使う。
  - 境界値を固定する fixture が 2 つあり、`tests/integration.rs` の fixture の一覧（`:376`・`:381`）から tree と VM の両方で走る。`tests/fixtures/overflow_edge.tsg:17-23` は `range(-4611686018427387904, 4611686018427387904)` の `int_overflow` を `try` / `catch` で捕捉し、`overflow_edge.expected:5` がその文言を期待する。Q3=A で挙動を変えないので、期待値は変わらない。`tests/fixtures/slice_edge.tsg` は `slice` の負数・逆転・長さ超えのクランプを固定し、クランプの helper も同じ結果を返すので、期待値は変わらない。
  - `capacity overflow` を期待するテストは無い（`tests/`・`examples/`・`benches/` を文言で grep）。
  - 64-bit で変わるのは、`max_collection_elements` と `range` の要素数の両方が持てる上限を超えるときだけである。今は fuel が足りなければ fuel の超過、足りれば panic になる。直した後はどちらも collection の上限の error になる。
  - 課金表は変えないので、`fuel_accounting_revision` と language revision は上げない。
- **想定の変更規模:** `src/` は 80〜160 行（helper 40〜70 行、呼び出し側の置き換え 40〜90 行）。テストは 150〜250 行。触る仕組みは「script の Int から位置・要素数への変換」1 つ（tree と VM の両方に当てる）。受入基準は 5 項目。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **触る trust boundary と脅威:** [脅威モデル](threat-model.md) §6 の B1〜B6 の受け渡しは変えない（core の中の値の変換だけ）。関係する脅威は、TM-006（上限の検査をすり抜けた巨大な List。CUC-AT-02・04）、TM-005（課金されない複製。CUC-AT-01）、TM-015（script 起因の panic。CUC-AT-04）、TM-017（tree と VM の差。CUC-AT-03・04）。
- **受入基準:**
  - **CUC-AT-01（`slice` のクランプと課金の一致）:** クランプの helper が、`i64::MIN`・`-1`・`0`・長さ・長さ + 1・`u32::MAX`・`u32::MAX + 1`・`i64::MAX` に対して 0 以上・長さ以下の正しい位置を返す。同じ値の組で、`result_element_count` の `slice` の数が、`builtin_slice` の返す List の長さと一致する。確かめ方: `src/builtin_core.rs` の unit test。
  - **CUC-AT-02（`range` の要素数を 32-bit の上限で確かめる）:** 持てる上限に 32-bit 相当の値を渡した helper が、上限ちょうどを通し、+1・`u32::MAX + 1`・`i64::MAX` を collection の上限の超過にする。`max_collection_elements` を先に超えるときの `requested` は要素数、持てる上限だけを超えるときは `u64::MAX` になる。start ≥ end は 0 要素になる。確かめ方: 同じ unit test（List は作らない）。
  - **CUC-AT-03（index の helper）:** 長さ 0 と 3 に対し、`-長さ`・`-1`・`0`・`長さ - 1` は（範囲内なら）正しい位置、`-長さ - 1`・`長さ`・`u32::MAX + 1`・`-(u32::MAX + 1) - 1`・`i64::MIN`・`i64::MAX` は範囲外になる。確かめ方: 同じ unit test。
  - **CUC-AT-04（tree と VM の一致）:** 同じ script を tree と VM に流し、結果・error の種類と文言が一致する。対象は、事実の 6 の `slice`・index の読み出し（List・Str）・index 代入・`range(0, 4294967296)`、事実の 3 の `int_overflow`（`try` で捕捉できる）、事実の 4 の上限を `u64::MAX` にした `range`（panic せず、`try` で捕捉できない collection の上限の error になる）。確かめ方: `tests/differential.rs`。
  - **CUC-AT-05（既存の値を変えず、戻りを止める）:** 既存テストの期待値を変えずに `cargo test` が通り、`fuel_accounting_revision` が変わらない。表の 7 関数・`result_element_count`・helper に上の `#[deny(..)]` が付いた状態で `cargo clippy --all-targets --all-features -- -D warnings` が通る。確かめ方: 差分と CI。次の 2 つは、`src/` を読むテストで固定する。(1) 上の関数ごとに attribute が付いている。(2) `result_element_count` が `slice` と `range` の数え上げで `builtin_slice`・`builtin_range` と同じ helper を呼び、本体に自前の `usize` への変換（`as usize`・`usize::try_from`・`try_into`）を持たない。(2) は事実の 2 の抜け道を止める。64-bit では今の `unwrap_or(0)` でも CUC-AT-01 の値がすべて一致し、値のテストでは見つからない。
- **決定記録（判断役が選択（PR #886）。Q1=A・Q2=A・Q3=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/886#issuecomment-8225830636 、決定 https://github.com/kamonabe1927/Tsumugi/pull/886#issuecomment-8225885628 。
  - **Q1 = A**（error の引数の型）: `TsumugiError::collection_limit` の `requested`・`limit` を `u64` にする。理由: `usize` のままでは 32-bit で §7.1 の `requested = u64::MAX` を載せられず、文言の数が実際と違う数になる（原則 6・7）。`pub` の関数の引数の型は変わるが、個別モジュールは埋め込み API として安定させておらず（`src/lib.rs` の冒頭）、64-bit の文言は変わらない。採らなかった案: B（型を変えず `usize::MAX` に丸める）は、直す対象の切り詰めを文言に残す。
  - **Q2 = A**（`range` を止める要素数）: `Vec<Value>` が持てる要素数（`isize::MAX / size_of::<Value>()`）でも確保の前に止める。超過は `CollectionElements` の `requested = u64::MAX`（§7.1）とし、fuel は払わない。理由: script の入力で host を panic させず、構造化した超過で終える（原則 1・6、優先順位の表の「構造化された停止・失敗」）。採らなかった案: B（`usize::MAX` で止める）は、起きると分かっている panic を残し、原則 6 に反しうる。
  - **Q3 = A**（要素数が `i64` に収まらないときの `int_overflow`）: catch できる `int_overflow` のまま変えず、done にする実装 PR で冒頭の逸脱一覧に §7.1 との差として行を足す。§7.1 の目標は書き換えない。理由: 確保も複製もせずに止まるので、捕捉しても上限を超える資源は得られず、原則 6 が禁じる「予算超過を捕捉して制限を回避する経路」に当たらない。tree と VM の結果も同じ（原則 5）。本スライスを 64-bit の言語の挙動を変えない修正に保てる（原則 8・9）。採らなかった案: B（collection の上限の超過に変える）は、catch できる error を catch できない error に変えるので language revision の扱いという別の判断が要り、REV-010 の範囲を超える。

### fix-heavy-cli-tree-timeout 実装スライス（既定の fuel の上限の近くまで流す CLI のテスト 4 件の子プロセスを、1 本ずつ起動する）

> 状態: **ready**。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。needs-design issue #890 の判断（Q1=A）で足した修正スライス（[開発ループ手順書](loop-runbook.md) §6.1 の 6）。変えるのは `tests/integration.rs` の子プロセスの起動の順番だけで、言語の挙動・課金・公開 API・出荷するバイナリは変えない。

PR #888（docs だけ）の CI の `Test (ubuntu-latest)`（run 52863875655）で、下の 4 件がどれも tree（`[vm=false]`）で 30 秒に届いて落ちた。4 件は同じ test binary の中で並列に走り、重い子プロセスどうしが CPU を取り合う。確かめる中身は変えずに、この 4 件の重い子を同時に 1 本にして、並列の負荷で結果が変わることを減らす。同じ binary には 4 件のほかにも CPU を長く使うテストがあり（事実の 8）、それは直列にしない。

設計時点（main `c5fc16e`）の事実:

1. 対象の 4 件は `tests/integration.rs` にあり、子は合わせて 12 本である。どれも `run_script_process` で、1 件の中では 1 本ずつ流す。

   | テスト | 場所 | 子の本数 |
   |---|---|---|
   | `cli_default_budget_is_finite_in_both_engines` | `:684` | 2 |
   | `unparsable_legacy_budget_env_is_ignored_without_warning` | `:844` | 2 |
   | `f1_default_fuel_limit_matches_in_both_engines` | `:4237` | 6 |
   | `f1_fuel_limit_is_not_catchable_in_both_engines` | `:4324` | 2 |

2. 時間の上限は 2 つある。親は `wait_with_timeout`（`tests/support/cli_fixture.rs:17`）が呼ばれてから `DEFAULT_TIMEOUT`（同 `:8`、30 秒）を数え、`run_script_process_with_args`（`tests/integration.rs:270`）はこれを子の spawn の直後に呼ぶ。tree の CLI 自身は、子の中で `BudgetConfig::standard`（`src/budget.rs:411`）を作った時点から 30 秒の deadline を持つ（`LegacyBudgetEnv::budget`、`src/main.rs`）。どちらも spawn の前の待ち時間を含まない。
3. 子どうしを直列にする仕組みは無い。`run_script_process`（`tests/integration.rs:258`）は `run_script_process_with_args` に空の追加引数を渡すだけである。
4. `run_script_process` を呼ぶのは、4 件のほかに 6 箇所ある（`grep -n run_script_process tests/integration.rs` で探した）: `:538`（`stack_overflow_reports_depth_limit_with_trace`）、`:595`（`user_call_depth_boundary_is_identical_across_engines`）、`:656`（`user_call_depth_limit_applies_to_all_call_forms`）、`:771`（`assert_cli_completes_with_legacy_override`）、`:870`（`cli_default_budget_allows_light_import_less_script_tree`）、`:4575`（`f2c_at_04_representative_scripts_succeed_with_default_fuel`）。
5. CI は `cargo test --all-features --locked` と `cargo llvm-cov` で流す（`.github/workflows/ci.yml`）。test binary は 1 つずつ走るので、競合するのは同じ binary の中のテストと、runner のほかの負荷である。
6. 手元の時間（10 コアの macOS、debug、各 1 回。ほかの作業も動いていた参考値）: 子 1 本は 2.7〜4.6 秒（`f1_default_fuel_limit_matches_in_both_engines` の 1,111,109 反復の 2 本は測っていない）。4 件だけを `--test-threads=4` で流すと 25.74 秒、`--test-threads=1` で 50.09 秒。
7. `tests/threat_model_traceability.rs` の TM-AT-05・TM-AT-16 は `f1_fuel_limit_is_not_catchable_in_both_engines` をテスト名で指す。名前は変えないので、この表は変わらない。
8. 同じ binary で CPU を長く使うテストは、4 件のほかに 2 件ある。
   - `eca_at_04_tree_cli_deadline_exceeded_exits_one`（`tests/integration.rs:3926`）: `run_cli` で tree の無限ループを fuel の上書き付きで流し、CLI の 30 秒の deadline で止まることを確かめる。待つ上限は 90 秒で、`#[ignore]` は無く CI でも走る。CPU 30.02 秒・実時間 30.02 秒で、約 30 秒のあいだ 1 コアをほぼ使い切る。
   - `shared_dag_sort_is_bounded_in_both_engines`（同 `:2411`）: `run_repl_process` で REPL を tree と `--vm` の順に流し、どちらも既定の fuel の上限で止まる。2 本で CPU 3.27 秒。
   - 探し方: 事実の 6 と同じ機械で、`--list` の 264 件を 1 件ずつ `--exact` で流し、子を含む CPU 時間を各 1 回測って大きい順に並べた。4 件は 7.6〜25.2 秒、上の 2 件の次は 1.03 秒だった。
   - この探し方で見ていない範囲: ignore のテスト（測ったときは走らない）、`integration` のほかの test binary、計装ビルド・Linux・release での時間、並列に流したときの時間。

- **実装範囲**（`tests/integration.rs` だけ）:
  1. `run_script_process` を「重い 4 件の専用の入口」にする。binary に 1 つの排他（`static` の `Mutex<()>`）を取ってから `run_script_process_with_args` を呼び、子の終了を待ち終えるまで持つ。4 件の本体は今も `run_script_process` を呼んでいるので、1 文字も変えずに直列になる。
  2. 排他を取って処理を走らせる部分は、`Mutex` と処理を引数で受ける小さな helper に分ける（HCS-AT-01 を重い子を流さずに確かめるため）。先に走ったテストが panic して `Mutex` が poison しても、排他を保ったまま続ける（守るデータは無く、1 件の失敗をほかの 3 件に広げない）。
  3. 待ちの上限は置かない。排他を持つ側は子 1 本ごとに 30 秒で必ず終わるので、待ちはほかの子 11 本分で有限である。
  4. 事実の 4 の 6 箇所は、`run_script_process_with_args` に空の追加引数を渡す直接の呼び出しに変える。子に渡る引数・環境変数・上限は今と同じで、排他は取らない。
  5. `run_script_process` の doc コメントに、使ってよいのは既定の fuel の上限の近くまで流すテストだけであることと、理由（issue #890）を書く。
- **範囲外**（変えないもの）:
  - 4 件の本体・属性・script・期待値、`tests/support/cli_fixture.rs`、CLI の deadline、`DEFAULT_TOTAL_FUEL`、`src/`、`.github/`。issue #615 の「テストを緩めない」を字義どおりで最も厳しく読んだ範囲である（下の決定記録）。
  - 4 件のほかのテストの並列。事実の 8 の 2 件も直列にしない（issue #890 の判断は、直列にする対象を 4 件に限っている）。release ビルドでだけ走る `asr_at_03_reviewer_reproduction_script_release` も直列にしない（debug では ignore で、CI の `cargo test` では走らない）。
  - tree の実行と課金の固定費（issue #890 の候補 B）。
- **このスライスで直らないもの（取り残し）**:
  - 1 本だけでも 30 秒を超えるほど遅い runner では、4 件は今と同じく落ちる。#888 の run は lib のテストがふだんの約 8 倍かかっており、原因は分かっていない。同じ遅さなら、1 本でも 30 秒に届くことがありうる。
  - `eca_at_04_tree_cli_deadline_exceeded_exits_one` は直列にしないので、4 件の子は最大で約 30 秒のあいだ、この子と CPU を分け合う。`shared_dag_sort_is_bounded_in_both_engines` の子とも同じく競合する。4 件だけを流す HCS-AT-04 の比較には、この競合は現れない。
  - 同じ binary のそれより軽いテスト、別の process、OS のほかの負荷との競合も防げない。
  - テスト全体の時間は延びる（事実の 6 では、4 件だけで約 26 秒が約 50 秒になる）。
  - 直列化のあとも同じ 4 件が時間切れで落ちるなら、テストをこれ以上変えず、実装の側（候補 B の向き）を直す。このスライスの実装 PR の CI で起きたときは、数値を添えて止まり、判断の候補を出す。マージのあとに起きたときは、手順書 §6.1 の 6 のとおり別の issue で扱う。
- **受入基準**:
  - **HCS-AT-01（4 件の重い子は同時に 1 本）**: helper に局所の `Mutex` を渡し、複数のスレッドから同時に呼ぶと、処理の中にいるスレッドは常に 1 つだけである。排他を持ったまま panic したスレッドのあとも、残りは排他を保って最後まで走る。確かめ方: `tests/integration.rs` に足す軽いテスト（子プロセスを使わず、経過時間を assert しない）。`run_script_process` が spawn の前に binary に 1 つの排他を取り、待ち終えるまで持つことは、レビュー役が diff で確かめる。
  - **HCS-AT-02（テストを緩めていない）**: 実装 PR の差分で、4 件の本体と属性、`tests/support/cli_fixture.rs`、`src/`、`.github/` に変更が無く、`#[ignore]`・`cfg_attr(..., ignore)` が増えていない。排他の待ちは子の spawn の前だけにあり、子 1 本ごとの 30 秒に入らず、30 秒を延ばしもしない。確かめ方: 実装 PR 本文に diff の結果を貼り、レビュー役が確かめる。
  - **HCS-AT-03（ほかのテストの並列を変えない）**: `run_script_process` を呼ぶのは 4 件だけで、事実の 4 の 6 箇所は排他を取らずに同じ引数・環境変数で子を起動する。`--list` のテストは、HCS-AT-01 で足したもののほかは main と同じである。確かめ方: 実装 PR 本文に `grep` と `--list` の比較を貼る。
  - **HCS-AT-04（負荷の下での比較）**: 同じ機械で、比べる元の commit と PR の head の `integration` の test binary を、4 件だけ `--test-threads=4` で 2 回ずつ流す。比べる元は、直列化が入る前の commit である（ふつうは実装 PR の基点の main。PR #889 が先に main に入っていれば、そのマージの直前の main）。CPU の割当の制限（container など）か、並行して走らせる busy loop で、比べる元の 4 件のうち 1 件以上が 30 秒の上限で落ちる負荷を作り、同じ負荷で head は 2 回とも 4 件が通る。確かめ方: 実装 PR 本文に、比べた 2 つの commit・機械・負荷の作り方・各回の結果と時間を貼る。試した負荷は、head が落ちたものも含めてすべて書く。CI の壁時計の assert にはしない。
  - 受入基準どうしと既存テストの両立: 期待値を変える既存テストは無い。6 箇所は呼ぶ関数が変わるだけで、assert は変わらない。4 件の本体を変えないこと（HCS-AT-02）と直列にすること（HCS-AT-01）は、4 件が今も `run_script_process` を呼んでいる（事実の 1）ので両立する。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B1〜B6 の境界は動かさない（テストの起動の順番だけ）。関わる脅威は TM-005（CPU の枯渇）と TM-016（予算超過を script が捕まえて続ける）で、§11 の TM-AT-05・TM-AT-16 が指すテストの観測を変えずに保つ（HCS-AT-02）。
- **想定の変更規模**: `src/` 0 行、`tests/integration.rs` 約 60〜120 行（helper と排他 20〜40、6 箇所の置き換え 約 12、HCS-AT-01 のテスト 30〜60）。触る仕組みは 4 件の子の起動の順番 1 つ。受入基準 4。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **done PR で行う逸脱一覧の更新**: この spec の逸脱一覧は変えない（目標仕様 §1〜§13 と実装の差ではない）。
- **ほかのスライス・PR との関係**:
  - PR #888 は一時停止中で、再開の条件はこのスライスが `done`（issue #890 の判断 Q2=A、手順書 §6.6）。
  - PR #889（ループの PR ではなく、設計時点で開いている）は、`run_script_process` に排他を入れ、6 箇所を直接の呼び出しに変える同じ考え方の変更である。先に main に入っていれば、実装役はその時点の main を受入基準と照らし、足りない分だけを実装する。そのときも HCS-AT-04 の比べる元は #889 のマージの直前の main なので、head との差を測れる。#889 は待ちに 360 秒の上限を置いている。子の 30 秒を延ばす形ではなく、ほかの 11 本の上限の合計より長いので、入っていればそのままでよい。#889 の本文の計測は、この設計では測り直していない。
  - この設計 PR 自身の CI が同じ 4 件で赤になったときは、手順書 §6.1 の 6 のとおり、設計と実装を 1 本の実装 PR にする。
- **決定記録（判断役が選択（issue #890）。Q1=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/issues/890#issuecomment-8242999311 、決定 https://github.com/kamonabe1927/Tsumugi/issues/890#issuecomment-8243040118 。
  - **Q1 = A**（4 件の子プロセスだけを 1 本ずつ起動する）: issue #615 の「テストを緩めない」は、PR #835 の判断と同じく「既定の上限まで回す重い実行を、CLI の 30 秒の上限の下に置いたまま保つ」と最も厳しく読む。A はこれを満たし、変わるのは同じ binary の中で 4 件の重い子が同時に走る本数だけである。これは 4 件のどれも確かめる対象にしていない。測る中身を減らさず、測る対象でないものに結果が左右されにくくなる（原則 9、優先順位の表の「再現可能な検証」）。`src/` に触れないので、予算と backend の一致（原則 3・5）の観測値に影響しない。採らなかったもの:
    - B（tree の実行と課金の固定費を下げる）: どれだけ下げれば足りるかが分かっておらず、受入基準を測れる形に置けない。課金の経路に触れて変更が大きく、並列の競合も残る。A のあとも落ちるときの次の手として残す。
    - C（スライスを足さずに待つ）: PR #889 がいつ入るか決まっておらず、人が来ることを前提に待つ形になる（loop-guard §1）。不安定なテストを分かったまま置くことにもなる（原則 9）。

### placeholder-rev-016 実装スライス（script が作った参照の循環を、context の破棄と `clear_user_state` で解放する）

> 状態の正本は `slices.toml`、現在の逸脱・未実装範囲の正本は冒頭の逸脱一覧である。本小節は設計時点（main `0699d77`）の記録。

REV-016（`semantic-review/Tsumugi-detailed-review-20260907.md`）のうち、今も残る穴を直す。script は `let l = []` のあと `push(l, fn() len(l) end)` で `cell → List → closure → cell` の循環を作れる。循環の中の `Rc` は 0 にならないので、context を捨てても memory が process に残る。判断の候補 Q1〜Q3 は、判断役が選択（PR #892）Q1=A・Q2=A・Q3=A で確定した（下の決定記録）。

- **REV-016 の改善案のうち済んでいるもの**:
  - context に残る値の baseline の課金: fix-link-context-baseline-charge で済み（§5.2 末尾）。
  - `clear_user_state()`: facade の `ExecutionContext` にある（`src/embedding.rs:2907`）。binding が消えることは `e4_clear_user_state_discards_bindings` が確かめている。memory が戻ることは確かめていない。
  - tenant をまたいで context を再利用しない契約: [Capability Model仕様](capability-model.md) §15 の 6（別 tenant の前に `clear_user_state` か新しい context を使う）。
- **設計時点の事実**（main `0699d77`）:
  1. **破棄しても `clear_user_state` でも漏れる。** 確保と解放の差を数える allocator を置いた一時的なテストで、facade の `Engine::run` を debug build で測った（テストは commit していない）。どの script も `range(0, 2000)` の List を 1 つ作る。

     | script | tree: context を 20 個作って破棄 | tree: 1 つの context で run と clear を 20 回 | VM: 破棄 20 個 | VM: clear 20 回 |
     |---|---:|---:|---:|---:|
     | 循環なし | 0 | 616 | 0 | 36,286 |
     | トップレベルの循環 | 10,261,460 | 10,262,076 | 10,308,680 | 10,344,966 |
     | 関数の局所の List の循環 | 10,261,460 | 10,262,076 | 10,309,820 | 10,346,106 |
     | 循環を作ったあと未捕捉 error で終わる | 10,261,460 | 10,262,076 | 10,308,680 | 10,344,966 |

     単位は byte。循環なしの clear の列の値は、測り終えた時点で生きている context 自身の分である。残る量は回数に比例し、1 回の量の上限は `max_live_heap_bytes` だが、回数には上限が無い。request ごとに新しい context を使う host でも、非信頼の script が process の memory を使い尽くせる。
  2. **破棄のあとは、どの台帳にも数えられない。** `clear_user_state` は `Evaluator::new()`・`VmContextState::new()` で台帳ごと作り直す（`src/embedding.rs:2915-2918`）。`Tracked` の `Drop`（`src/value.rs`）は台帳を `Weak` で持つので、台帳が無くなったあとに残った値は会計から外れる。
  3. **同じ context を使い続ける間は数えられている。** 1 回目の実行で、局所の List（`range(0, 2000)`）に自分を捕捉する closure を push する関数 `mk` を定義し、続けて `mk()` だけの script を clear せずに 4 回流すと、`live_heap_bytes` は tree で 65,561 → 129,729 → 193,897 → 258,065、VM で 66,136 → 130,304 → 194,472 → 258,640 と増えた。push するのが closure でなく整数なら、tree は 1,133、VM は 1,488 のまま増えない。トップレベルで `let l` を繰り返す形は、VM では循環が無くても増える（範囲外の項）ので、この確かめには使えない。`max_live_heap_bytes = 300000` では、tree・VM とも 5 回目の `mk()` が `BudgetExceeded` になり、clear のあとは完了した。上限に届けば実行が `BudgetExceeded(HeapBytes)` になる形で、§5.2 の「cycle等により到達可能性が残るobjectはreleaseしない」のとおりである。
  4. **循環は必ず、closure が捕捉した cell を 1 つ以上通る。** 作ったあとに中身を差し替えられる `Rc` は変数の cell（`TrackedCell` = `Tracked<RefCell<Value>>`）だけである。List・Dict の backing は、共有されていれば書き込みの前に複製し（`src/value.rs` の `detach_list`・`detach_dict`）、関数値の捕捉の表は作ったあと変えない。cell を値の側から指すのは、関数値の `captured`（tree）と `upvalues`（VM）だけである。だから捕捉された cell の中身をすべて空にすれば、循環はすべて切れる。
  5. **捕捉する箇所は 3 つ。** tree は `Env::capture_referenced` を呼ぶ `src/eval.rs:4004`・`:4474`、VM は `OpCode::MakeClosure`（`src/vm.rs:3306`）である。探し方: `capture_referenced(`・`captured:`・`upvalues:`・`MakeClosure` の文字列検索。ほかの形があれば RCR-AT-01 の形の表で漏れとして出うるが、表に無い形までは保証しない。
  6. **実行の結果は script の値を host へ返さない。** `ExecutionOutcome::Completed`・`Exited` が持つのは usage（と終了コード）だけである（`src/embedding.rs:635-`）。登録 host function は引数を `&[Value]` で受け取る（`src/host_function.rs:384`）ので、thread local に関数値を複製して残すことはできる。
  7. 名前付きの関数が自分を呼ぶだけでは循環にならない（[設計](design.md) の self-bind。計測でも破棄のあとの残りは 0）。
  8. **試作で確かめたこと**（commit していない）: 実装範囲 1〜5 を約 30 行で試すと、トップレベル・関数の局所・Dict 経由・2 つの closure・入れ子の closure・未捕捉 error・fuel の `BudgetExceeded` のどれでも、破棄のあとの残りが tree・VM とも 0 になった。clear の列は回数に依らず、生きている context 自身の分（tree 616、VM 36,342）だけになった。既存テストは lib（997 件）と `vm_parity`・`differential`・`engine_api`・`scheduler_api`・`audit_core`・`for_iter_copy_order` が、期待値を変えずに通った。残りの統合テストは試作では流していない。実装範囲 3 の件数の上限、scheduler の経路の memory、速さも測っていない。
- **実装範囲**:
  1. 捕捉された cell の登録簿を crate 内の型として足す。`Rc` のアドレスを鍵、`Weak<TrackedCell>` を値とする表で、同じ cell は 1 回だけ載せる。`Weak` が確保領域を保つので、載っている間にアドレスが使い回されることは無い。cell に `Weak` が付いても COW の判定（`Rc::weak_count` を見るのは List・Dict の backing だけ）は変わらない。
  2. 事実 5 の 3 か所で、closure を作り終えたときに捕捉した cell を載せる。
  3. 登録簿は有界にする。件数が「前回の整理で残った件数の 2 倍」と 64 の大きいほうに届いたら、死んだ `Weak` を除く。仕事は捕捉 1 回あたり償却 O(1) で、件数は、死んだ `Weak` も含めて、前回の整理の時点で生きていた捕捉された cell の数の 2 倍と 64 の大きいほうを超えない。その cell は 1 つ 32 byte で課金済みだったので、登録簿の大きさは、それまでの実行の `max_live_heap_bytes` に比例した範囲に収まる。死んだ `Weak` が整理まで保つのは cell 1 つ分の固定長の確保領域だけで（中身の値は最後の強参照が消えたときに破棄される）、これも件数の上限の内側である。登録簿そのものは課金しない（Q2=A）。
  4. 登録簿の `Drop` で循環を切る。生きている cell をすべて強参照にしてから、中身を 1 つずつ `Value::Null` に替える。先に全部を強参照で持つので、値の破棄が cell から cell へ再帰しない。`try_borrow_mut` が失敗した cell は飛ばす（panic の巻き戻しの途中で二重に panic しないため）。
  5. 登録簿は `Evaluator` と `Vm` が 1 つずつ持ち、`env`・stack・frame より先に drop される位置の field に置く。`Evaluator`・`Vm` 自体には `Drop` を実装しない。こうすると context の破棄、`clear_user_state`（作り直しで古い評価器が drop される）、poison された context の破棄、scheduler の `ExecutionContext`（`src/engine.rs:385`。`Evaluator` を持つ）の破棄が、同じ 1 つの仕組みで済む。
  6. `clear_user_state` と 2 つの `ExecutionContext` の doc comment に次を書く。破棄と clear は循環も含めて解放する。使い続ける間の循環は live heap に残り、上限に届いたら clear するか新しい context を使う。host function が関数値を複製して context の寿命の外へ持ち出した場合、捕捉した変数は `Null` になる。
- **範囲外**:
  - 使い続ける context の中で、届かなくなった循環を実行の途中や execution の間に解放すること（Q1 の B）。live heap に数え続け、上限で止まる（事実 3）。後続のスライスも足さない（Q3=A）。
  - closure の capture の連鎖の破棄による stack 枯渇。`fix-closure-capture-chain-stack` が扱う。実装範囲 4 の順序は context の破棄のときの連鎖を浅くするが、実行の途中の破棄には効かないので、このスライスでは直ったと数えない。
  - VM で、トップレベルの名前を次の実行で `let` し直すと前の値が残ること。循環なしの script を 4 回流すと、VM の `live_heap_bytes` は 64,584 → 128,608 → 192,632 → 256,656 と増えた（tree は 64,446 のまま）。1 回の実行の中で同じ `let` を 1 回から 4 回に増やしても、tree は 64,446 → 65,424、VM は 64,584 → 257,952 になる。§5.2 の「最後のexecution内参照が消えた時点でlive heapをreleaseする」と、tree と VM の release 寿命の一致（§15.5）に対する食い違いで、逸脱一覧に行が無い。done PR で行を足す（下の「done PR で行う更新」）。循環とは別の原因で、[決定性・実行時監査仕様](determinism-and-audit.md) の vm-parity-binding-slot-heap の小節が「main で確かめてから別に扱う」とした件に当たる。
  - fuel・heap の課金の値、`HEAP_ACCOUNTING_REVISION`、公開 API の形の変更。
- **受入基準**（どれも tree と VM の両方。RCR-AT-04 だけは、scheduler が VM を持たないので tree だけ）:
  - **RCR-AT-01（破棄で戻る）**: context を作る → 実行する → 破棄する、を繰り返しても、確保と解放の差が回数に比例して増えない。形は、トップレベル、関数の局所、Dict 経由、2 つの closure が互いの cell を捕捉する形、入れ子の closure。終わり方は、完了、未捕捉 error、`BudgetExceeded`。`BudgetExceeded` は小さい fuel の上限を渡して起こす（既定の上限まで回すと debug build で 1 本が分単位になり、CI の時間を食う）。確かめ方: 確保と解放の差を数える allocator を持つ新しい統合テスト（先例 `tests/for_iter_copy_order.rs`）で、1 回分の List の大きさより十分小さい差を上限にする。
  - **RCR-AT-02（clear で戻る）**: 1 つの context で実行と `clear_user_state` を繰り返しても同じく増えない。clear のあとの実行の `live_heap_bytes` は、新しい context での同じ実行と等しい。
  - **RCR-AT-03（使い続ける context は上限で止まり、clear で戻る）**: 事実 3 の形（関数の局所の List の循環）を使う。`mk` を定義した context で `mk()` だけの script を流し続けると `BudgetExceeded(HeapBytes)` で終わり、`clear_user_state` のあとに `mk` を定義し直すと `mk()` が完了する。対照として、closure を push しない同じ形の関数は、同じ上限・同じ回数で最後まで完了し、`live_heap_bytes` が増えない。トップレベルの `let` を繰り返す script は使わない（VM では循環が無くても上限に届く）。
  - **RCR-AT-04（scheduler の経路）**: `src/engine.rs` の `ExecutionContext` でも、循環を作る実行のあとの破棄と、途中まで進めた handle を drop したあとの context の破棄で、差が回数に比例して増えない。
  - **RCR-AT-05（登録簿が有界で、観測が変わらない）**: crate 内のテストで、closure を多数作っては捨てる loop と、同じ cell を多数回捕捉する loop のあと、登録簿の件数（死んだ `Weak` を含む）が実装範囲 3 の上限以下である。既存テストの期待値（fuel・`live_heap_bytes`・`peak_heap_bytes`・監査の event）は 1 つも変えない。`tests/vm_parity.rs` の `KNOWN_DIFFS` は 0 件のまま。
  - **既存テストとの両立**: 変わるのは評価器・VM が drop されるときの挙動だけで、実行中の課金の点と値は変わらない（実装範囲 3）。RCR-AT-03 は事実 3 の今の挙動を固定するもので、RCR-AT-01・02 の「戻る」は破棄と clear のときだけなので、互いに食い違わない。評価器を破棄したあとに関数値の捕捉した変数を読む既存テストがあれば影響を受ける。試作で流した範囲（事実 8）には無かったが、残りの統合テストは確かめていないので、実装で落ちたら期待値を変えずに止まり、判断の候補を出す。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B1〜B6 の境界は動かさない。TM-006（memory の枯渇）について、1 回の上限の内側の実行を繰り返して process の memory を積み上げる経路を塞ぐ（RCR-AT-01・02・04）。TM-020（context の再利用で値が次へ漏れる）について、clear のあとに前の値が memory に残り続けることも無くなる（RCR-AT-02。script から読めないことは既存の `e4_clear_user_state_discards_bindings`）。
- **想定の変更規模**: `src/` 約 80〜180 行（登録簿の型と `Drop` 50〜100、3 か所の登録と field 15〜40、doc comment 15〜40）、テスト約 200〜350 行。触る仕組みは捕捉された cell の寿命 1 つ。受入基準 5。[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **done PR で行う更新**: 冒頭の逸脱一覧の、循環が破棄と clear のあとも残る行を消す。同じ逸脱一覧に、VM で名前を `let` し直すと置き換えた前の値が stack slot に残り、live heap から release されない（tree は release する）行を足す（対象の節は §5.2・§15.5。範囲外の項の計測。直すスライスはまだ無い）。[設計](design.md) の「既知のトレードオフ」の循環参照の項を、破棄と clear では解放され、使い続ける間は live heap に残る、に直す。ロードマップの REV-016 の行を更新する。
- **決定記録（判断役が選択（PR #892）。Q1=A・Q2=A・Q3=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/892#issuecomment-8247732855 、決定 https://github.com/kamonabe1927/Tsumugi/pull/892#issuecomment-8247766053 。
  - **Q1 = A**（context の破棄と `clear_user_state` のときだけ解放する）: 残っている穴は、破棄と clear のあとに循環の memory がどの台帳にも数えられないまま process に残り、回数に比例して増えること（原則 1・3）で、A はそこを塞ぐ。使い続ける context の中の循環は live heap に数えられたままで、上限に届けば `BudgetExceeded(HeapBytes)` という構造化された失敗になり（原則 6）、§5.2 の「cycle等により到達可能性が残るobjectはreleaseしない」とも合う。実行中の課金の点と値、tree と VM の一致は動かない（原則 5・8）。変わる挙動は、host function が関数値を複製して context の寿命の外へ持ち出した場合に、捕捉した変数が `Null` になること（実装範囲 6 で doc comment に書く）。採らなかった案:
    - B（A に加えて execution の終わりごとに届かない循環を解放する）: 毎回の走査とその課金、2 回目以降の `live_heap_bytes`、§5.2 の目標を新しく決めることになり、中核に collector を足す（原則 8）。長寿命の session を求める要件は今の spec に無い。
    - C（解放せず文書に書く）: 上限の内側の実行を繰り返すだけで process の memory が増え続け、host に予算で止める手段が無い（原則 1・3 に反しうる）。
  - **Q2 = A**（登録簿を課金せず、件数を有界にする）: 登録簿の大きさは `max_live_heap_bytes` に比例した範囲に収まり、上限を制御できること（原則 3）は保たれる。課金した項目に比例して有界な付随の memory を課金の外に置く先例がある（PR #634 の Q2=A）。課金の値と `HEAP_ACCOUNTING_REVISION`（3）が変わらないので、tree・VM の既存の期待値を動かさずに確かめられる（原則 5・9）。前提は、上限を件数として RCR-AT-05 で確かめることと、死んだ `Weak` が保つ確保領域もその上限の内側にあること（実装範囲 3）。採らなかった案 B（cell ごとに固定の量を課金する）は、§5.1 の表と版（3 → 4）が変わり、穴を塞ぐスライスに広い期待値の書き換えが混ざる（原則 8）。
  - **Q3 = A**（使い続ける context の中での解放のスライスを足さない）: Q1=A のあと、使い続ける context の中の循環は §5.2 の目標どおりで、逸脱も予算に数えられない memory も残らない。要件が無いまま collector の設計を列に入れない（原則 8）。事実は範囲外の項と、done PR で直す [設計](design.md) の「既知のトレードオフ」に残る（原則 9）。採らなかった案 B（`todo` を 1 本足す）は、目標も受入基準も置けない `todo` が残る。

## 15. 境界受入テスト

実装完了には、通常unit testに加えて次をすべて自動化する。

### 15.1 budget

- 全fieldについてlimitちょうどが成功し、同一操作の`+1`が対応する`BudgetExceeded`になる
- 0上限、`u64::MAX`近傍、`usize`変換、加算・乗算overflowでwrapしない
- 複合reservationが部分的に成功せず、固定優先順位のresourceを返す
- operation開始前の失敗は全額refundし、開始後は規則どおりcommitする
- deadline直前は実行でき、fake clockがdeadlineと等しい時点で停止する
- budget超過を`try` / `catch`で囲んでもcatch bodyを実行しない
- host responseのdescriptor上限・execution累積上限のN/N+1と同時超過を試し、いずれもHostErrorではなく`BudgetExceeded(HostResponseBytes)`になる

### 15.2 heap

- 同じ`Rc`を複数変数・List・closureから参照しても1回だけ課金する
- copy-on-writeで新AllocationId分を課金し、最後の参照dropでlive heapをreleaseする
- root AST、VM chunk、function、import record、rollback journalが表の論理サイズと一致する
- context baselineとLinkのheap課金の合計（`Linked`時点のlive heap）がlimitちょうどならLinkedになり、`+1`ならscriptを実行せず失敗する
- 大量のallocate/freeはlive heapを回復してもstring allocation/countの累積上限を迂回できない

### 15.3 state・race

- 各非terminal stateからcancelでき、terminal eventは1回だけになる
- completion対cancel、deadline対cancel、host response対cancelをbarrierで同時発生させ、規定linearizationになる
- terminal後のpoll/resume/config変更をすべて拒否する
- yield/pause/resume後もstack、frame、handler、import、context、budget usageが失われない
- `Denied`、未捕捉error、HostError、budget/deadline、cancel、audit/record/replay/internal failureでbinding/List/upvalue/import markerがrollbackし、最終outcomeがCompleted/Exitedのときだけcatch済みerrorを含む変更をcommitする
- 全state×`poll`/`pause`/`resume`の合法・不合法matrixが`HandleError`表どおりで、terminal後はoutcome参照以外を拒否する
- active/queue満杯時のcreate/startがhandleを返さずcontextを変更しない。非terminal dropがrollback、Detached close、Terminal appendをblockingなしで完了する
- pause/resumeがCreated/Linked/Ready/Yieldedの元`resume_to`へ戻る
- rollback不能なfake host effectは残り、その事実がterminal監査へ反映される

### 15.4 fairness・backpressure・host

- 常にReadyなN executionが各1 sliceずつFIFOで進み、1 executionが連続独占しない
- active上限とqueue上限ちょうどを受理し、`+1`を即時Backpressureにする
- Pausedとhost待ちもactive slotを消費し、無制限admissionにならない
- queue待ち・pause・host待ち中にもdeadline/cancelが機能する
- blocking fake hostを使ってもcaller threadが無期限blockせず、run-turn queue上の別executionが進む
- response byte上限より大きいstreamを全量bufferせず途中で停止する

### 15.5 differential

- 同一fixtureのtree/VMで、charge trace、usage、yield位置、terminal reason、context commit結果、host effect順序が完全一致する
- AUD-022の網羅matrixへ各budget境界、REPL継続、pause/resume、cancel、host pendingを追加する
- subprocess timeout付きstress/fuzzでpanic、abort、OOM前の無制限allocation、terminal後実行がない

> **PR-6c 線引き（REV-015 Slice 6）**: PR-6c-min の射程は、同一 fixture を tree/VM で走らせて
> **budget usage（engine 間不変な軸）+ terminal reason（`TsumugiError` 全 field）+ stdout/stderr の
> tree/VM parity** を突合する differential matrix（`tests/differential.rs`）までとする。以下は defer:
> - **(1) execution-trace determinism**（yield 位置 / host-effect 順序ログ / audit payload /
>   charge 系列 trace の完全一致）→ Phase 5/6 の differential gate。基盤（`DeterminismInput` /
>   `normalize_for_conformance` / effect log 比較 / charge trace 記録 API）が未実装のため Slice 6
>   単独では成立しない。
> - **(2) pause/resume・cancel・host pending**（上記 2 番目の箇条書き）→ **VM 対象外**。VM は
>   scheduler 非経由（Ready フォールバック・`vm.rs` 不変、本節 Slice 5 本文）で該当実行経路を
>   持たず differential が原理的に成立しない。tree 側は `tests/scheduler_api.rs` で担保済み。
> - **(3) fuzz/stress/生成 matrix**（上記 3 番目の箇条書き）→ AUD-022 / REV-024 / Phase 7
>   （[検証・リリース・運用設計](verification-release-operations.md) Slice 3）。
>
> **比較は軸別ポリシーを用いる**: engine 間不変な軸（I/O counter・string/source/import counts・
> per-item peak・terminal reason の kind/message）は exact 一致を要求し、**fuel count と absolute
> heap（`live_heap`/`peak_heap`）は向き・符号・release 寿命の一致**で突合する（byte-exact 一致は
> §5.3 の A-1 どおり backend 間で成立しないため要求しない。fuel 枯渇の terminal `line` も step
> 粒度差で engine 間に差があり、fuel parity は StepLimit terminal の observable 一致で担保する）。
> **（2026-10-20 注記）** この線引きは不十分だった: differential が両 engine とも上限に達する
> script だけを比べていたため、「tree では成功し VM では step 上限」という observable 差を検出
> できなかった。fuel は §14「F-1 実装スライス」で tree の課金点に揃え、`committed.fuel` の
> exact 一致と上限 N−1/N の境界一致で突合する。
>
> **PR-6c-min 完了 = Slice 6 charge-parity-matrix 自動化の完了であって、VM の experimental 卒業
> ではない。** 卒業 gate は determinism/audit conformance（§16・[決定性・監査仕様](determinism-and-audit.md)
> Slice 6）であり後続フェーズの管轄である。

## 16. 完了条件

Phase 3は、全`BudgetConfig` fieldが全生成・I/O・host経路へ適用され、超過がcatch不能terminalとなり、logical heapとdeadline/cancelを含む境界テストが通った時点で完了とする。

Phase 4は、treeの全制御状態がcontinuationへ保存され、slice実行、yield、pause/resume、bounded admission、FIFO fairness、nonblocking host call、backpressure、race testが通った時点で完了とする。VMは[決定性・監査仕様](determinism-and-audit.md)の適合gateを通るまでexperimentalのままとする。
