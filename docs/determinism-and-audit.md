# Tsumugi 決定性・実行時監査仕様

最終更新: 2026-12-21

設計ステータス: **到達目標の確定仕様（§1〜§13）＋ 実装の現在地（下記の逸脱一覧）**

本文書の §1〜§13 は **到達目標の確定仕様**であり、現在の実装状態ではない。現在の実装が目標仕様からどう
逸脱しているか・何が未実装かは、下の **逸脱一覧** と **未実装範囲** の 2 表が唯一の正本である（状態の正本は
この 2 表に置き、§14 のスライス小節は再掲しない）。進捗の唯一の正本は [ロードマップ](roadmap.md)。

2 表は現在の逸脱と未実装範囲だけを持つ。done にする実装 PR は、この 2 表に新しい逸脱・未実装範囲を追加し、
解消した行を削除する（どのスライスで解消したかはスライス小節と git 履歴に任せる。[ドキュメント運用ガイド](documentation-guide.md)
「逸脱一覧の持ち方」）。

## 逸脱一覧（目標仕様 §1〜§13 に対する現在の逸脱）

| 逸脱内容 | 対象の節(§) | 発生スライス |
|---|---|---|
| CLI（tree の file/stdin・tree の REPL・VM の file/stdin・VM の REPL）は sink を設定して build するが、実行は監査を通さない（tree は CLI 専用の `#[doc(hidden)]` の shim `run_for_cli`・`run_for_repl` で `run_guarded` を通し、VM は `Compiler`・`Vm` を直接呼ぶ。§1.1・[組み込みAPI仕様](embedding-api.md) §3 の sinkなしfallbackを併存させない、に反する。VM については [組み込みAPI仕様](embedding-api.md) の逸脱一覧の「CLI の VM 経路」の行を参照）。監査を通さない実行は監査の buffer と accumulator の確定済みに event を積まない（明示の flag。audit-host-boundary-scope） 。import を含む link の stream は sink に届く（`Engine::link` の監査 stream。audit-import-resolver-scope。CLI の sink は `SyncAuditSink` で envelope を捨てる。link の `operation_id` は process ごとに 1 から増やす） | §1.1 | audit-sink-required |
| Terminal 配送失敗後に完了済み script の language-state を rollback しない（commit が Terminal 配送より前に確定するため）。host は `AuditFailed` を受けた context を再利用してはならない。scheduler の `Engine::with_audit_sink` の handle の経路でも起きる（audit-handle-path-sink）。この経路では Terminal だけでなく、script が完了した slice で積んだ、Terminal より前の event（`BudgetCharged` など）の配送の失敗でも、commit が先に確定しているので戻らない。このとき結果は `ExecutionOutcome::AuditFailure` で、journal の `Terminal(AuditFailure)` は `context_committed = true` を持つ（[実行予算・協調実行仕様](execution-control.md) §10 の「audit失敗は rollback し `context_committed = false`」との差） | §10.1 | A-1・audit-handle-path-sink |
| Started の ack の後に監査が失敗して `AuditedOutcome::AuditFailed` を返すとき、Terminal を journal に append せず、sink へも配送しない。`src/embedding.rs` の driver（tree の `run_audited_driver` と VM の `run_audited_driver_vm`）は、`flush_events` が失敗すると `AuditDrive::Failed` を返し、`run_audited_inner` はその場で Terminal を組まずに `AuditFailed` を返す（コメント「Terminal は出さない」）。この経路を通るのは、実行の途中と終了時の flush の失敗のすべてで、sink の `Pending` の待ちの cancel・deadline・再送上限（`AuditDelivery::deliver` の `AUDIT_BACKPRESSURE_MAX_RESENDS`）による `BackpressureDeadline`、sink の `Failed`・不正 ack、§11 の監査の予算の超過を含む。§10.1 の「Terminal が journal へ append された後でのみ `AuditFailed` を返す」と §10.2 の「deadline/cancel 時は予約済み Terminal を append する」を満たさない（どの経路も `AuditFailed` で fail-closed に終わり、success な outcome は返さない）。B2-AT-05（`tests/audit_queue_bytes.rs`）と AVT-AT-08 の `host-call-fail`（`src/embedding.rs` の `avt_at_08_fail_closed_matches_tree`）は今の挙動（Terminal は配送されない）を固定している。Started の失敗は別の経路で、emergency slot へ `Terminal(AuditFailure)` を append する（A-1 小節）。backpressure の待ちについては needs-design issue #673 の Q1=A が逸脱一覧へ記録すると決めたが、その反映の PR #674 は審査の疑いで閉じた（needs-design #676）。直すスライスは `audit-failed-terminal`（`todo`、未設計。audit-queue-engine-limit の目覚め（2026-12-12）の設計 PR #747 で、その前提として足した）。link の stream（`Engine::link`）は Started の ack の後の監査の失敗でも emergency slot の `Terminal(AuditFailure)` を journal に append してから返す（audit-link-failed-terminal）。sink が `Ack` 以外を返した stream ではその Terminal を sink へ送らず、journal は envelope を持たないので sink が回復しても再送できない（§10.1 の「sinkが回復すればjournalを再送できる」との差）。loop:drift #697 D-170 | §10.1/§10.2 | A-1・B-1 |
| link の stream（`Engine::link`）で、host-call triple の途中（`HostCallStarted` か `CapabilityDecision` まで append した後）に監査が失敗した link は、その triple を `HostCallFinished` で閉じずに emergency slot の `Terminal(AuditFailure)` を置いて返す。§8 規則3（host request は lifecycle 3 event）と §10.1 の「pending host call を…`HostCallFinished` で論理的に閉じる」を満たさない。audit-link-failed-terminal の範囲外（その小節の「範囲外」）で、直すスライスは未定。 | §8/§10.1 | audit-link-failed-terminal |
| envelope の `timestamp.unix_nanoseconds` に wall/unix `AuditClock` でなく request の monotonic tick を流用（順序の正本は `sequence` なので影響限定）。link の stream（audit-import-resolver-scope）の envelope の `timestamp` は時刻を持たない固定値 0 で、時刻なしを表し unix epoch の時刻を表さない。scheduler の handle の経路（audit-handle-path-sink）は、handle を作った時点の context の deadline clock の tick を全 envelope に載せ、clock の無い context では同じ意味の 0 を載せる。解消先は `AuditClock` の注入、または link が clock を持つこと（fix-link-deadline-check で `LinkRequest` に clock を持たせる設計と合わせて決める） | §7.1 | A-1 |
| host-call triple の §8 規則5/6 の timing（allow ack 前に外部効果を止める／`HostCallFinished` ack 前に response を露出させない）を満たさない。外部効果は `dispatch_fs` 内で同期完結し、triple は評価器 buffer から後で drain する。満たすのは triple の論理順序（規則3/4） | §8/§11 | A-1 |
| §11 の host call 開始前 atomic reserve を pre-effect reservation でなく drain 時の容量チェックで代用。外部効果自体を reserve 失敗で止める faithful 実装は未了 | §11 | A-1 |
| `AdmissionQueued` / `SchedulerPreempted` / `HostPaused` の yield は、写像は定義するが emission しない。この 3 つは scheduler の handle の経路（`engine.rs::poll`）でのみ生じ、sink を持つ Engine（`Engine::with_audit_sink`）の handle も `Yielded`/`Resumed` を積まない（`SliceFuelExhausted`・`HostCallPending`・`AuditBackpressure` は積む）。解消先は audit-yield-emission-engine-poll | §7.2/§8 | A-1 |
| （audit-yield-emission-engine-poll の設計の取り残し。実装後に生じる）Terminal そのものの submit が `Pending` で ack 待ちの handle（journal は Terminal を append 済み）に `pause`・`resume` の中の記録の失敗の印が立つと、`pump` は journal が終わっているので止まり（`src/engine/audit_drive.rs:323-325`）、`close_failed` も何も置かない（`:495-497`）ので、journal と sink に残る Terminal は先に決まった outcome（例: `Completed`）のままで、`poll` の結果だけが `AuditFailure` になる。監査の記録と handle の結果が食い違い、§10.1 の「Terminal が journal へ append された後でのみ `AuditFailed` を返す」の読み方と合わない。記録の失敗は `#[cfg(test)]` か通常到達不能な枯渇でしか起きない。audit-yield-emission-engine-poll の設計 PR #845 の審査の引き継ぎ。解消先は `audit-yield-deferred-failure-acked-terminal`（`todo`） | §10.1 | audit-yield-emission-engine-poll |
| VM の監査付き実行は、`HeapBytes` の `BudgetCharged` が tree と一致しない（§15.5）。同じ理由で Terminal・`Yielded`・`Resumed` の `usage` の heap の数値（`live_heap_bytes`・`peak_heap_bytes`）も一致しない。 | §2.1/§7.1/§10.2 | A-1（audit-vm-triple-a・b・c で更新） |
| VM の compiler は、式 frame にするかどうか（tree の `needs_expr_frame`）を識別子 callee の静的な束縛（local・upvalue）と、静的な束縛を持たない builtin 名の呼び出しでは実行時の大域の束縛の有無（経路の条件。audit-vm-slice-fuel-b2b）で決める。tree は host function の登録でも決めるので、host function の呼び出しでは、式の入口と operand の境界の yield 可能点が tree とずれうる（host function が `ConfigError::HostFunctionsWithExperimentalBackend` で VM に届かない間は観測できないので、VM に host function を入れるスライス（[組み込みAPI仕様](embedding-api.md) の E9 の残り）で扱う。audit-vm-slice-fuel-b2a の小節の決定記録 Q3=A（PR #602）） | §2.1/§8 | audit-vm-slice-fuel-a |
| scheduler の `Engine`（`src/engine.rs`、crate root の `Engine`）に sink の無い構築（`Engine::new`・`with_limits`）が残り、その handle の経路は監査 event を出さず、`YieldReason::AuditBackpressure` も返さない（§1.1 の sink の必須との差）。sink を持つ構築（`with_audit_sink`）の `ExecutionHandle::poll` は、§10 のとおり `try_take` して再開する（audit-handle-path-sink）。facade は単一 execution の poll driver（`run_audited_driver`）が呼び出しの中で sink の round-trip を担う形のままである。解消先は E10 統合 | §1.1/§10/§10.2 | B-1 |
| facade の監査付きの実行（`src/embedding.rs` の `AuditDelivery::deliver`）は、event 1 件の配送が `Pending` になるたびに `Yielded`/`Resumed(AuditBackpressure)` を 1 組積み、その組も同じ経路で配送する。§10 の「1 回の配送につき高々 1 組」を満たさない。Started 以外のどの event にも最初の submit で `Pending` を返し、再送で ack する sink では、event が増え続けて監査の予算の超過で `AuditFailed` になる（main `15eb880` で一時的なテストを回し、`let a = 1` の実行が 99,999 件の配送の後に `AuditFailed { withheld: Completed, failure: BudgetExceeded }` になることを確かめた。テストは commit していない）。また、`Pending` の間は呼び出しの中で待ち、同じ batch を ack まで再送する（handle の `poll` は ticket だけを待つと §10 で定めたので、2 つの経路で扱いが違う）。待ちの間は cancel → deadline を `try_take` より先に見るので、cancel・deadline で終わる実行の配送が `Pending` になると、ack が届いていても `AuditFailed`（`BackpressureDeadline`）で終わる（§10 の `poll` は `try_take` を先に見る。この順の違いも残る）。queue 上限の yield の区切りで `Pending` になったときも、その yield の組とは別に組を積む。Started の配送が `Pending` のときは待たず、組も積まずに `AuditFailed`（`AuditFailure::Sink`）で終わる（`run_audited_inner`）。直すスライスは未定 | §10 | B-1 |
| 値の残った `ExecutionContext` の 2 回目以降の実行では、`BudgetCharged`（`HeapBytes`）の committed − released の合計が Terminal の `live_heap_bytes` と一致しない。`BudgetLedger::begin_repl_submission` が live heap を baseline として持ち越したまま accumulator を空にし、baseline は `ExecutionStarted` にも `BudgetCharged` にも出ないため（1 回目は一致。審査の引き継ぎ、PR #669）。解消は `fix-heap-charge-baseline-notify` | §7.3/§15.3 | fix-heap-charge-audit-notify |
| audit drain queue byte 上限の判定がトップレベル境界だけの soft limit。関数・callback 本体の中では効かず、queue は上限を超えて溜まり得る（超過量は host-call 回数 budget で有界）。有界であることは「host-call triple を出す host call は、その前に `max_host_calls` に数えられている」という不変条件に拠る（今 triple を出す filesystem builtin の 14 個と、`print` / `input` / `now` / `exit` の 4 つ（fix-context-host-call-charge の後の audit-host-boundary-scope）と、登録 host function（fix-host-function-call-charge の後の audit-host-function-scope）は満たす）。不変条件の対象は evaluator の buffer に triple を積む host call で、そこへ triple を足すスライス（fix-env-key-audit-bytes）はこの不変条件を前提にする（needs-design issue #694 の判断 Q1=A）。import resolver の triple（audit-import-resolver-scope）は link の stream に積み、evaluator の buffer を通らないので対象外で、件数は link の source の予算（`max_source_bytes`）・journal の予算（`max_events`）・triple ごとの submit で有界にする（判断役が選択（PR #770）Q4=A）。この不変条件が有界にするのは triple の件数で、1 件あたりの byte ではない（`env` の key の行） | §10.2 | B-2 |
| **（セキュリティ）** 既定 `hmac_key` が crate 内の固定値（`src/audit.rs` の `DEFAULT_HMAC_KEY`）で秘匿性がない。raw path を直接載せないことだけを担保し、key が公開されているため digest から候補 path を総当たりで推測・復元できる（§9.1 の辞書攻撃耐性は得られない）。秘匿性のある key を host から渡す経路は 監査設定の後続スライス（PR #652 の Q4=A）へ延期 | §9.1 | R-1a |
| `AuditFrame.module_id` / `AuditError.module_id` が §7.2 の `AuditField`（Identifier/Path policy 適用済み）ではなく plain `String`（`Option<String>`）。現在は常に空文字列 / `None` で埋めており（`src/embedding.rs` の Terminal error 構築）module 情報を記録しない。§9.2 の encoding も `AuditField` ではなく text / `Option` になる | §7.2/§9.1 | A-1 |
| `AuditError.message_id` が §4.6 の `ErrorMessageId`（canonical message の template ごとの安定 ID）ではなく error code の文字列の流用（`src/embedding.rs` の `audit_error_payload_from` が `code` と同じ `error.code.as_str()` を入れる）。同じ関数は `AuditError.column` も常に `None` で埋め、source 位置の列を記録しない。§9.1 の「安定 `ErrorCode`、`message_id`、source 位置」のうち `message_id` と列が目標と異なる。loop:drift #429 D-126 | §7.2/§9.1 | A-1 |
| `AuditError` の組み立て（`src/embedding.rs` の `audit_error_payload_from`）が `AuditFrame.function`（§7.2 で最大 256 UTF-8 bytes）と `AuditError.code`・`message_id`（最大 128 UTF-8 bytes）を切り詰めない（trace の 32 frame の上限だけを守る）。関数名の長さは source の大きさでだけ有界で、長い関数名の 32 frame の trace では `Full` が 60 KiB を超えうる。超える `Full` は audit-strict-cbor-c4 で `Emergency` に置き換わり、Terminal は §11 の reserve に収まる（切り詰めていないので `Emergency` の `full_error_bytes` が大きくなるだけである）。audit-strict-cbor-c4 の審査の引き継ぎ（PR #678、c4 小節の Q11=A）。解消は `fix-audit-error-field-truncate` | §7.2 | A-1 |
| Identifier class の mode を `HmacSha256` にしたとき digest を出さず `Omitted` に畳む（`src/audit.rs` の `fold_audit_field`）。§9.1 の表は Identifier を host が hash/omit へ変更可とするが、hash は実現しない（omit は実現する）。mode を変える公開 setter は無く（未実装範囲の監査設定の公開 setter の行）、今はテスト用 shim からだけ届く。loop:drift #429 D-127 | §9.1 | R-1a |
| 公開 `ExecutionOutcome`（`src/embedding.rs`、crate root では `EmbeddingOutcome`）は `Completed` / `Exited` / `RuntimeError` / `BudgetExceeded` / `DeadlineExceeded` / `Cancelled` / `InternalFailure` の 7 variant だけで、§7.2 の `TerminalOutcome` と 1 対 1 に対応しない。link 時の拒否と resolver の host 失敗は `Engine::link` の `Result<_, LinkError>`（`LinkError::Denied` / `LinkError::Resolve(HostError)` ほか）で返し、run 中の capability 拒否と host function の失敗は `RuntimeError`（`ErrorKind::Capability` / `ErrorKind::Host`）に含める。監査失敗は監査付き経路だけの別型 `AuditedOutcome::AuditFailed` で返す。`RecordFailure` / `ReplayMismatch` は record/replay が未実装のため無い | §7.2 | A-1（7 variant の構成は [組み込みAPI仕様](embedding-api.md) の E 系スライス由来） |
| `env` の host call は host-call triple を出さない。§5 の `HostBoundary` の各 request と §8 規則3 に対し、triple を出すのは filesystem builtin の 14 個と `print` / `input` / `now` / `exit` の 4 つ（4 つは audit-host-boundary-scope で入れた）と、登録 host function（同期と cooperative。audit-host-function-scope）と、`Engine::link` が呼ぶ import resolver（audit-import-resolver-scope。link の独立の stream に出す）だけ。`env` は fix-env-key-audit-bytes（判断役が選択（PR #700）Q1=A で audit-host-boundary-scope から移した。key の byte の扱いと一緒に入れる）へ延期。§14「audit-host-boundary-scope のスライス分割」と audit-host-boundary-scope の小節の「判断の候補の決定記録（PR #700）」。`env` の呼び出しが監査に残らない期間は fix-env-key-audit-bytes の done まで続く | §5/§8 | A-1 |
| scheduler の handle の経路の Link フェーズの import resolver の呼び出しは監査 event を出さない。sink を付けた handle の経路（`Engine::with_audit_sink`）でも、`link_graph` は sink を持たない `build_for_link` の Engine で link するので、resolver の呼び出しは記録されない（link の失敗の Terminal は出る）。解消先は `audit-handle-link-resolver`（todo） | §8 | audit-import-resolver-scope |
| `env` の host-call triple の設計（§14 の audit-host-boundary-scope の小節の payload の規則。判断役が選択（PR #700）Q1=A で `env` の triple は fix-env-key-audit-bytes に移した）は `env` の key を Identifier として `CapabilityDecision` の resource と `HostCallStarted` の `arguments` に載せるが、key の byte は request bytes・heap に数えられず、fuel は fuel-bulk-charge-b2（PR #696、版 6）の `ceil(bytes / 64)` だけで、監査の event の byte を抑えない（60 KiB の key は約 960 fuel なので、既定の `max_host_calls` 回でも既定の `total_fuel` に届かない）。Identifier は既定で `Revealed`、key は script が決める `Str` で、1 event は 60 KiB までしか縮まない（§7.2 の縮退）。B-2 の行の不変条件（triple の件数 ≤ `max_host_calls`）の後も、関数本体の中で長い key の `env` を `max_host_calls` 回呼ぶと、監査の buffer は 1 呼び出しあたり 2 event 分伸びうる（審査の見積もりで約 118 KiB、既定の `max_host_calls` で合計約 1.1 GB。計測はしていない）。今の main は `env` の triple を出さないので未発生で、audit-host-boundary-scope の done（`print` / `input` / `now` / `exit` の 4 つだけで triple を出す。PR #700 の Q1=A）の後も生じていない。`env` の triple は fix-env-key-audit-bytes が key の byte の扱いと同じ PR で入れるので、この伸びが main に入る期間は無い（審査の引き継ぎ、PR #695。決定、PR #700）。解消は `fix-env-key-audit-bytes`（`env` の triple を出す実装の中で、この伸びを host の予算で有界にする） | §7.2/§8/§9.1 | audit-host-boundary-scope |
| 監査付きの facade の driver（`Engine::run`・`run_audited` が通る `run_audited_driver`）で、監査の flush 自体が失敗する道（§10.1 の fail-closed）では、待ちを終えた pending host call を閉じる `HostCallFinished` が sink に届かない。§10.1 は監査失敗のとき pending host call を `Cancelled` または `Detached` の `HostCallFinished` で論理的に閉じると定める。scheduler の handle の経路の cancel・drop・監査失敗では、audit-handle-path-sink で閉じるようにした（sink の無い Engine は event を出さない。上の B-1 の行）。loop:drift #420 D-113 | §7.2・§10.1 | — |
| scheduler の handle の経路の監査の失敗で、監査の予算（`max_events` など）が足りず、開いた host call を `HostCallFinished` で閉じないまま `Terminal(AuditFailure)` を journal に置く場合がある（`src/engine/audit_drive.rs` の `HandleAudit::close_failed`）。閉じる event のための `active_close_reserve` を持たないため（§8 規則3・§10.1・§11 との差）。解消先は §11 の `active_close_reserve` を入れるスライス（未定） | §8/§10.1/§11 | audit-handle-path-sink |
| scheduler の非 terminal の handle の drop で配送し切れなかった event は sink に届かない（§10 の「未ack eventを捨てず…deliveryを引き継ぐ」との差。bounded orphan-audit queue が無い）。代わりに、その Engine（clone を含む）は以後の `create_execution`・`start` を `StartError::AuditUnavailable` で拒否する。後から ack する sink では、配送が残った drop が 1 回あるとその Engine は新しい execution を始められない。deadline の無い context で ack しない sink だと、cancel した後の出口はこの drop だけである。解消先は `audit-handle-orphan-queue`（todo） | §10 | audit-handle-path-sink |
| host call の途中の panic（登録 host function の callback・cooperative の `start`、fs・context builtin の adapter）では、panic した呼び出しの triple を出さず（開いた host call を `Detached/Unknown` で閉じない）、その slice で積んだ未配送の event も sink に届かない。panic は `run_audited_inner` の `catch_host_unwind` で `InternalFailure` の Terminal になり context を poison するが、driver が unwind の経路で buffer を配送しない（`flush_events` を通らない）。§8 規則3 に対する差。後続のスライスで扱う（ID・order は未定。audit-host-function-scope の範囲外の (3)、レビューの指摘 2 = A（PR #764）） | §8 | audit-host-function-scope |
| 登録 host function の host-call triple の request の `arguments` は、§9.1 の「host call 引数は `fields["arguments"] = Sequence(...)`」に対し、引数の数が `MAX_AUDITED_HOST_ARGUMENTS`（256）を超える呼び出しと、execution ごとの要素（引数の数 + 結果の 1）の総数の上限 `MAX_AUDITED_HOST_VALUE_ELEMENTS_PER_EXECUTION`（4096）の残りを超える呼び出しでは、引数ごとの `Sequence` でなく 1 つの `Omitted { class: Body, original_bytes: 0 }` で、response の `body` も同じ `Omitted` になる（needs-design issue #806 の Q23=A、audit-host-function-metadata の Q25=A・Q30=A。宣言より狭い側）。それ以外の呼び出しは引数ごとの要素の列だが、値の本文を allow-list によらず出さず、`original_bytes` は、§9.1 の「redaction 前の canonical subtree payload 長で omit 後も保持する」に対し、descriptor が開示を許した subtree（`{type}` か `{type, length}`）の長さで、`Omit` の要素・request の `body`・`Ok` でない response の `body` は 0 である（audit-host-function-metadata の Q27=A）。上限の分の延期先は未定（上限を外せる形を決めるスライス） | §9.1 | audit-host-function-metadata |
| 同じ source が tree では通り、VM では chunk の課金か compile の途中の上限で `BudgetExceeded(HeapBytes)`（`ExecutionPhase::Compile`）になりうる。VM の chunk は関数の本体ごとに定義の時点の捕捉の名前の列（tree が捕捉の候補にする `ast::referenced_names(body)`。入れ子の本体の名前を含む）を持ち、列の要素（1 つ 16）を [実行予算・協調実行仕様](execution-control.md) §5.1 の bytecode chunk の行で課金し、上限つきの compile では side table と同じ単位で数える。列の要素の総数は「名前の数 × 入れ子の深さ」で、tree の AST の課金（source に比例）より大きくなりうる（例: 200 段の入れ子の最も内側が 20,000 個の名前を参照する 151,588 byte の source は、列の要素 4,019,900 で VM の chunk の課金が約 65.3 MB になり、既定の `max_live_heap_bytes` 64 MiB では通るが 32 MiB では compile の途中で止まる）。code artifact の大きさは engine 固有（§15.5）で、yield 点の side table と同じ性質である（audit-vm-slice-fuel-a） | §2.1・§15.5、execution-control §5.1 | `vm-parity-binding-journal-heap`（needs-design issue #633 の Q1=A。原則 5・9 の未解決事項として記録） |

上の表の `ExecutionOutcome` が 7 variant だけである行（D-8）は、loop:drift #263 を受けて載せた。本文（§7.2 の 1 対 1 対応）を実装に合わせて後退させず、逸脱として記録する案を選んだ（issue #263 Q1=A。返信なしのため推奨案で確定、[開発ループ手順書](loop-runbook.md) §7.5）。理由: spec が実装の正本であり、現在の逸脱は事実を確かめて逸脱一覧に置く（[ドキュメント運用ガイド](documentation-guide.md)「逸脱一覧の持ち方」）。D-8 の `ExecutionOutcome` は `#[non_exhaustive]` で、後続 Phase で variant を足す前提になっている。[組み込みAPI仕様](embedding-api.md) の `ExecutionOutcome`（13 variant）との差は、同 spec の逸脱一覧に載っている（loop:drift #429 D-128）。

host call 開始前に `BudgetCharged` を flush しない行（loop:drift #342 の D-50）は、§7.3 を正とし、本文を実装に合わせて後退させず逸脱として載せ、fix スライスで HostCallStarted の前に flush する案を選んだ（issue #342 の D-50 Q1=A。判断役が選択（issue #342））。理由: host call の前の資源消費を Started と対応づけられ、監査で説明できる（[マニフェスト](manifesto.md) 原則 5・原則 7）。A-1 小節の deferred drain モデルは buffer 内の順序を決めていないため、buffer 内の flush は A-1 の逸脱を増やさない。採らなかった案 B（§7.3 から「host call開始前」を外す）は、目標を実装へ後退させ、host call 前の消費を監査上 Started と対応づけられなくなる（原則 7 に反しうる）。

`host_effects_may_remain` が常に `false` の行（D-51）は、逸脱として載せ、fix スライスで §13 AUD-024 に書いた規則（`effect_status` が `Committed` または `Unknown` の host call が 1 件でもあれば outcome にかかわらず `true`）を実装する案を選んだ（issue #342 の D-51 Q1=A。判断役が選択（issue #342））。理由は AUD-024 の該当段落に書く。

## 未実装範囲（目標仕様 §1〜§13 のうち未着手・延期中）

| 未実装範囲 | 対象の節(§) | 備考 |
|---|---|---|
| 監査設定の公開 setter（`EngineBuilder::audit_redaction_policy` / `EngineBuilder::audit_budget`）と `ConfigError` への `AuditConfigError` 接続。現状は `#[doc(hidden)]` のテスト用 shim（`audit_redaction_policy_for_test` / `audit_budget_for_test`、不正 budget は panic）だけ。`max_events` を host が変えられないため、fuel を大きく取る長い実行は公開の入口で監査の予算に届いて `AuditFailed`（`Engine::run` では `Cancelled`）になりうる（tree・VM で同じ） | §1.1/§9.1/§10.2 | 監査設定の後続スライス（PR #652 の Q4=A）へ延期 |
| record/replay | §6 | crate 内部の土台（§6 の型・§9.2 の `request_fingerprint`・§6.2 の strict replay matcher の一部）が `src/record.rs` にあり、どの実行経路にもつながない（record も replay も起きない）。確かめている範囲は RRC-AT-01〜05 に限る。未実装のまま残るものは、少なくとも次: §6.2 の byte 数不一致の照合（`RecordCompletion` に byte 数の field が無い）と §6 の `prepare` だけが残る entry（crash recovery。`ReplayEntry` は completion を必ず持つ）は record-replay-io-replay へ、§9.2 の Value の tag 7（Error）の `RecordedValue` は record-replay-io-record へ、実行経路への配線は 2〜6 本目のスライスへ延期。未実装の範囲の正本はこの行の §6 全体で、この備考の列挙はその内訳の手がかりである |
| record/replay での redaction 再適用（record 済み redacted payload を盲目コピーせず現行 policy を適用） | §12 | record/replay スライスへ延期 |
| VM の `experimental` を外す条件（§2.1）のうち満たしていないもの。外さない（vm-experimental-exit-decision の決定記録、Q1=A）。満たした部分は、差分テストの土台と既知の差分一覧の CI gate（`tests/vm_parity.rs`。matrix・REPL 継続・capability の要る fixture・CLI の byte 比較・`Engine::run` の context の流し方を比べ、一覧は 0 件）で、フェーズのスライス（手順書 §6.7）はすべて done である。満たしていない要素は次のとおりで、中身は正本の行を読む（再掲しない）。(1) 全規範 fixture の audit semantic event: `normalize_for_conformance` が未実装（下の行）で、VM の `HeapBytes` の `BudgetCharged` と heap の `usage` が tree と一致しない（逸脱一覧の VM の監査付き実行の行）。fuel・audit の一致を確かめる頑健性テストの軸が欠ける（[検証・リリース・運用仕様](verification-release-operations.md) の逸脱一覧 48 行、robustness-seed-b）。(1)・(2) の Dict リテラルの key の型検査の位置（committed fuel・副作用・エラーの種別が tree と違う。[実行予算・協調実行仕様](execution-control.md) の逸脱一覧 51 行、fix-vm-dict-key-check-order）。(2) の AUD-016・AUD-017・AUD-019・AUD-024・AUD-048 を tree と VM の対で数えて既知非適合 0 件を確かめる gate は、あるかを確かめていない（満たしたとは書かない）。(3) の limit 境界（各上限の N と N−1）の網羅、pause/resume（scheduler の engine は VM を持たず、VM の式レベル continuation も無い。[実行予算・協調実行仕様](execution-control.md) の未実装範囲）、fuzz gate（`fuzz/` と `vm` target と `fuzz-smoke` job が無い。[検証・リリース・運用仕様](verification-release-operations.md) の逸脱一覧 49 行）、record/replay（上の行）は未実装である。公開の経路の差として、host function を VM に渡せず build が拒否する（[組み込みAPI仕様](embedding-api.md)・[Capability Model仕様](capability-model.md) の逸脱一覧）、CLI の VM の経路は Engine API を通らない、`Engine::compile` が `Backend` を見ず EMB-AT-17 の VM 側が未実装（[組み込みAPI仕様](embedding-api.md) の逸脱一覧 37・38・39 行）、host function の呼び出しの yield 可能点のずれと compile の heap の差（本書の逸脱一覧）がある | §2.1 | Slice 6（VM conformance）。experimental は外さない（vm-experimental-exit-decision の決定記録）。フェーズのスライス（手順書 §6.7）の外で減らす |
| `normalize_for_conformance`（backend 間比較の前の envelope 正規化） | §3 | Slice 6（VM conformance）へ延期 |
| `DeterminismInput` tuple と `ContextSnapshot` | §3.1 | record/replay スライスへ延期 |
| `HostBoundary` dispatcher と `FakeHost` | §5 | Slice 2（HostBoundaryとFakeHost）へ延期 |
| engine 全体の audit drain queue byte 上限（16 MiB）。per-execution 上限（`max_pending_bytes`）は B-2 で実装済み | §10.2 | `audit-queue-engine-limit`（todo、前提 `audit-failed-terminal`）で facade の監査付き経路に入れる。scheduler の経路の wake（E10 統合）はそのスライスの範囲外（§14 の小節） |

## 1. 位置づけ

本文書は、[Tsumugi Manifesto](manifesto.md)と[ロードマップ](roadmap.md)のうち、マニフェスト実現ロードマップ Phase 5「規範意味論と決定的境界」とPhase 6「実行時監査」の実装仕様を定める。

本文書は次の文書と一体で実装する。

- [組み込みAPI仕様](embedding-api.md): Phase 1/2の`Engine`、compile済みscript、実行context、構造化outcomeの先行契約
- [Capability Model仕様](capability-model.md): Phase 2のdeny-by-default policy、host function registry、各外部効果の境界
- [実行予算・協調実行仕様](execution-control.md): Phase 3/4の最終budget、continuation、yield、pause、cancel、scheduler、transaction
- [次期意味論・実装決定](semantic-decisions.md): 次期言語挙動、CLI、canonical error、catch可否
- [言語仕様](language-spec.md): 現行実装から観測できる意味論

監査は秘密情報の保存機能ではなく、hostが実行の事実・許可・外部操作・資源消費・終了理由を検証するためのcontrol-plane機能である。audit sinkはscriptから直接参照できず、host capabilityにも公開しない。

### 1.1 Phase 1/2文書との統合規則

Phase 5/6実装では、[組み込みAPI仕様](embedding-api.md)と[Capability Model仕様](capability-model.md)の先行契約を次の最終契約へ統合する。本文書がaudit eventとfailure policyの正本である。

- `EngineConfig`の暫定`BestEffortWithCounter`既定は廃止し、10節の`FailClosed`だけを既定かつ初期実装で唯一のpolicyとする。sink未指定はin-memory fallbackへ暗黙変更せず`ConfigError::AuditSinkRequired`とする。
- capability文書の`CapabilityAllowed` / `CapabilityDenied`暫定eventは、`AuditEvent::CapabilityDecision { decision: Allow | Deny }`へ統合する。別event名を残さない。
- Phase 2の同期adapterはPhase 4以前の契約である。Phase 4のcooperative extensionだけが`Pending`を返せ、Phase 5/6は両者を同じhost call correlationへ記録する。
- budget、deadline、yield/pause、terminal stateは[実行予算・協調実行仕様](execution-control.md)の最終型を使う。
- context commit/rollbackとfunction identityは次期意味論の`FunctionId`および全language-state transactionへ統一する。Phase 1のprefix commit記述を残さない。

これらは同じbreaking alpha releaseで更新し、同じbuildにbest-effort/fail-closedや旧/新event enumを併存させない。

## 2. 規範backendと適合方針

### 2.1 treeを規範backendとする

Phase 5のproduction backendはtree-walk evaluator（以下`tree`）だけとする。`tree`は[言語仕様](language-spec.md)を実行する規範backendであり、VMは全適合gateを通るまで`experimental`である。

新規6設計文書の規範優先順位は領域別に次のとおりとする。

1. 次期言語挙動、CLI、canonical error、catch可否は[次期意味論・実装決定](semantic-decisions.md)
2. Phase 3/4の公開API、状態機械、budget、AUD-024 transactionは[実行予算・協調実行仕様](execution-control.md)
3. Phase 5/6のaudit schema、record/replay、redaction、fail-closedは本文書
4. Phase 0の保証境界とhost/Tsumugi/OS責任は[脅威モデル](threat-model.md)
5. Phase 1/2の組み込み・capability契約は上記最終契約の内部subset
6. 規範fixtureとtreeの観測結果、実装内部の都合

現行releaseで利用者が依存できる挙動は[言語仕様](language-spec.md)に従うが、次期revisionの設計・実装ではsemantic-decisionsを先に満たし、完了後にlanguage-specへ統合する。仕様とtreeが矛盾する場合は該当revisionの仕様を正としてtreeを修正し、treeのbugを無条件に仕様へ昇格しない。

VMは次を満たすまで、embedding APIのproduction選択肢、record作成backend、監査保証対象にしない。

- 全規範fixtureでvalue、error、context commit、side effect、fuel、`normalize_for_conformance`後のaudit semantic eventがtreeと一致する
- AUD-016、AUD-017、AUD-019、AUD-024、AUD-048を含む既知非適合が0件である
- differential matrix、limit境界、REPL継続、pause/resume、record/replay、fuzz gateを通る

backend名は監査metadataには記録するが、backendは結果差を許すdeterminism inputではない。

## 3. 決定性の定義

同一のdeterminism input tupleから、次が同一になることを決定性と呼ぶ。

- scriptの最終valueまたは構造化terminal outcome
- catch可能errorの安定code、script-visible type/message/line
- `ExecutionContext`へcommitされるbinding、collection、function identity、module状態
- host call requestの順序、operation、引数、許可・拒否、外部効果の論理順序
- output byte列とinput消費順序
- budget charge列とterminal時`BudgetUsage`。同じpoll scheduleを与えるexecution-trace比較ではyield reasonも含む
- timestamp等の運用fieldを除いたaudit semantic event列

engine全体で同時に走る別execution間の外部効果順序は決定性の対象外である。1 execution内の順序だけを保証する。複数executionを跨ぐ順序が必要なhost functionは、host側でtransaction keyやserialize policyを提供する。

### 3.1 DeterminismInput tuple

```rust
pub struct DeterminismInput {
    pub language_revision: LanguageRevision,
    pub root_source: SourceBlob,
    pub modules: BTreeMap<ModuleId, SourceBlob>,
    pub initial_context: ContextSnapshot,
    pub input_events: Vec<InputEvent>,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub semantic_clock: Vec<WallClockValue>,
    pub monotonic_clock: Vec<MonotonicTick>,
    pub capability_policy: FrozenCapabilityPolicy,
    pub budget: BudgetConfig,
    pub host_responses: Vec<RecordedHostResponse>,
    pub poll_schedule: Vec<PollSlice>,
    pub control_events: Vec<ControlEvent>,
    pub rules_revision: DeterminismRulesRevision,
}

pub struct ContextSnapshot {
    pub generation: u64,
    pub bindings: BTreeMap<String, RecordedValue>,
    pub loaded_modules: BTreeSet<ModuleId>,
    pub next_function_id: u64,
    pub next_class_id: u64,
}
```

各fieldの意味を次で固定する。

| field | 内容 |
|---|---|
| `language_revision` | 文法、Unicode data、float・error・path規則を含む言語仕様revision |
| `root_source` | 正規化前の有効UTF-8 source byte列とroot `ModuleId` |
| `modules` | import実行前解決に使うimmutableなmodule snapshot。key順は`BTreeMap` |
| `initial_context` | 実行開始前のbinding/cell/value、loaded module、rollbackで再利用しない単調identity counterのsnapshot。fresh contextは全map空・counter 0 |
| `input_events` | input payload、EOF、I/O errorの順序付き列 |
| `args` | hostが明示注入する引数。process argvを直接読まない |
| `env` | 許可済み環境snapshot。process environmentを直接読まない |
| `semantic_clock` | `now()`等、scriptから観測できるwall-clock response列 |
| `monotonic_clock` | deadline、host latency、scheduler control用の単調tick列 |
| `capability_policy` | execution作成時にfreezeしたgrant、deny rule、provider version |
| `budget` | 全上限、deadline、heap accounting revision |
| `host_responses` | host callごとのvalue/error/effect status/byte数/完了tick |
| `poll_schedule` | 呼出し順の`PollSlice.max_fuel`列。yield回数・位置を比較する場合は同一列を使う |
| `control_events` | pause、resume、cancelをどのcheckpointで観測させるかを示す列 |
| `rules_revision` | 本文書のbackend非依存規則revision。初期値1 |

`ContextSnapshot.bindings`の`RecordedValue`はtype tag付きDAG encodingを使い、List/Dict backing、cell、function code/captureをlocal object IDで1回だけ表現する。Dict/bindingはkey byte順、Listはindex順、functionは`FunctionId`・source hash・source node ID・capture cell IDを保存する。snapshot採取中はcontextを排他borrowし、秘密値を含み得るsnapshot/record storeはaudit redactionとは別に暗号化・access controlする。snapshotを復元できない型をhost valueとしてcontextへ保存してはならない。

`execution_id`、worker thread、OS process ID、実時間scheduler順はsemantic tupleへ含めない。audit byte列まで再現する場合は、注入`execution_id`、`AuditClock`、redaction keyもreplay metadataとして同じ値を渡す。

決定性を2層に分ける。どちらも同じ完全な`DeterminismInput`、したがって同じ`poll_schedule`と`control_events`を前提とする。**semantic determinism**はvalue/outcome/context/host effect/budget totalを比較し、yield eventを出力比較から除く。**execution-trace determinism**はyield/resume/poll index/audit sequenceまで比較し、tree/VM differential gateはこちらを使う。

slice量だけを変えるmetamorphic testは別入力間の強い追加性質であり、fake monotonic clockが全scheduler-only checkpointで同じtickを返し、terminalまでdeadline未到達、pauseなし、host response completion checkpoint固定の場合だけterminal/context/effect/budget totalの一致を要求する。production clockやdeadline到達可能な実行ではpoll scheduleが待ち時間とdeadline outcomeを変え得るため、異なるslice間の一致を保証しない。deadline check自体は各scheduleで[実行予算・協調実行仕様](execution-control.md)どおりqueue/yieldを含めて行う。

監査eventをbackend間比較する前に`normalize_for_conformance`を適用し、envelopeの`execution_id` / `timestamp`、ExecutionStartedの`engine_version` / `backend` / `mode`だけを除外する。`source_hash`、language revision、sequence、resource、decision、call ID、usage、error code等は除外しない。同じbackend・modeのrecord/replay byte一致試験では正規化せず比較する。

## 4. Backend非依存の規則

### 4.1 評価順とside effect順

1. statementはsource順に実行する。
2. unary operand、binaryのleft/right、callのcallee/arguments、list要素、dict key/valueは左から右へ評価する。
3. `and` / `or`は左を先に評価し、短絡した右辺は評価・課金・監査しない。
4. index assignmentはtarget解決、index、value、mutationの順とする。
5. call先の存在・arity・破壊対象妥当性を、現在の言語仕様で定めた位置に検査し、検査前に評価してはならないargumentを揃える。
6. 1 executionが同時に未完了にできるscript host callは1個だけとする。responseを受け取るまで次のscript statementへ進まない。
7. host call開始、capability decision、外部効果、結果公開の順序は監査順序と一致させる。
8. 最初の未捕捉error、budget、cancel、audit failureより後のscript side effectを実行しない。

### 4.2 importとsource

importは[言語仕様](language-spec.md)どおり、最初のscript statementより前に全件解決する。module resolverは[Capability仕様](capability-model.md)の注入adapterだけを使い、次を固定する。

- source内のimport specifierは正規化せずresolverへ渡す。filesystem resolverの相対path検査はCapability仕様の`RelativePath`規則に従う。
- resolverが返す`ModuleId`はopaqueで安定なUTF-8 identifierであり、同じlogical moduleには同じIDを返す。engineはpathとして再解釈・case fold・Unicode normalizeしない。このno-normalization契約（§4.4のlocale/Unicode非正規化と一致）は`ModuleId`の型のdoc commentにも書く。
- `ModuleId`にabsolute local path、credential、query secretを含めない。
- 同一execution中のmodule graphはimmutable snapshotであり、host filesystemやresolver登録の後続変更を観測しない。
- 解決・parse・capability・budget失敗時は1文も実行しない。
- 正常時のmodule top-level statementはimport文の位置へ展開した順で実行する。

`source_hash`はroot sourceの正規化前byte列に対するSHA-256である。BOM除去、改行変換、Unicode normalizationを行わない。`import_graph_hash`は[組み込みAPI仕様](embedding-api.md)の`LinkedScript.import_graph().graph_hash()`を正本とし、同文書のbyte-level仕様をそのまま共有helperで呼ぶ。domain separatorは末尾NULを含むASCII `TSUMUGI-IMPORT-GRAPH-V1\0`、integerはu64 big-endian、stringは`length || UTF-8 bytes`であり、language revision、root hash、root import ID列、`ModuleId` byte順のnode列、各nodeのsource hashとsource順import ID列をencodeする。本文書側に別algorithmを実装しない。

### 4.3 path

scriptが扱うfilesystem pathは[Capability仕様](capability-model.md)の`RelativePath`とpath-handle adapter契約に従う。deterministic modeではOS固有separator、current directory、drive letter、case folding、symlink解決結果をscript意味論へ直接混入させない。filesystem providerのresponse、canonical resource label、errorはhost responseとしてrecordする。

pathの表示順・比較はproviderが返すpublic UTF-8 labelのbyte順とする。host pathをscriptへ公開しないproviderではopaque labelだけを使う。auditへraw pathを既定で記録しない。

### 4.4 localeとUnicode

- sourceとStringは有効UTF-8であり、内部の順序はUnicode scalar value順とする。
- 暗黙のNFC/NFD normalizationを行わない。見た目が同じでも異なるscalar列は異なる文字列である。
- Dictは`BTreeMap<String, Value>`を使い、key iteration、`keys`、`values`、Dict表示、deterministic serializationを同じ順序にする。
- process localeを参照しない。数値parse/formatの小数点は`.`、時刻formatはUTC、error codeはlocale非依存とする。
- 大文字・小文字変換等がUnicode tableへ依存する場合、`language_revision`へUnicode data revisionを固定する。Rust標準libraryのversion追従で無言に意味を変えない。

### 4.5 FloatとNaN

- FloatはIEEE 754 binary64で、fast-math、暗黙fused operation、backend別拡張精度を使わない。
- operationで生じたNaNはquiet NaN bit pattern `0x7ff8_0000_0000_0000`へcanonicalizeする。
- `NaN == NaN`は`false`、`NaN != NaN`は`true`とする。大小比較はすべて`false`とする。
- `-0.0 == 0.0`は`true`。deterministic binary encodingではsign bitを保持し、表示規則は言語仕様に従う。
- host responseからFloatを受け取る時もNaNをcanonicalizeし、Infinity・NaNをIntへ変換する規則は安定error codeで固定する。
- Floatのparse、format、serializeはlocale非依存の同一algorithmをtree/VM/record-replayで共有する。
- 上記のNaN canonicalization・parse・format・deterministic bit化はbackend間で1つのshared helperを共有し、backendごとに別実装を持たない。

### 4.6 error

内部Rust型名やdebug表示を規範errorへ埋め込まない。構造化errorは少なくとも次を持つ。

```rust
pub struct StableError {
    pub code: ErrorCode,
    pub script_type: String,
    pub message_id: ErrorMessageId,
    pub script_message: String,
    pub module_id: ModuleId,
    pub line: u32,
    pub column: Option<u32>,
    pub trace: Vec<StableFrame>,
}
```

`code`、`script_type`、`message_id`、source位置、trace frame順をbackend間で一致させる。`script_message`も`try` / `catch`から観測可能なため同じ日本語templateと値serializationを共有する。host向けlocalized displayは別層とし、determinism比較とaudit schemaへ使わない。

budget、deadline、cancel、audit failure、internal invariant、replay mismatchはhost control-plane terminalであり、script-visible `Value::Error`へ変換しない。

`ErrorCode`は独立enumを作らず`ErrorKind`の別名とする（`ExecutionError.code`と同じ型）。`ErrorMessageId`はcanonical messageのtemplate 1個に1 IDを採番する（per-template）。内部errorからの射影は1つの関数で行い、安定型文字列・canonical message・traceを二重管理しない。uncatchable terminal（`ErrorKind::is_uncatchable`が判定の正本）は`StableError`へ射影しない。

### 4.7 function identity

AUD-048は、規範言語仕様どおり「同じ動的function instanceだけが等しい」で解消する。

- function/lambda式を評価するたびに新しい`FunctionId`を発行する。
- 値clone、変数代入、collection格納、captureは同じIDを保持する。
- 同じsource位置・同じchunk・upvalueなしでも、別評価なら別IDとする。
- treeは現在のobject identityをこのIDへ明示化し、VMはclosure生成opcodeごとに新IDを付与する。
- IDはexecution内の比較専用で、scriptとaudit eventへ生値を公開しない。`ContextSnapshot`および暗号化・access controlされたrecord storeでは、同一executionのDAG identityを再現するlocal IDとして保存できるが、execution外の永続identityや認可tokenとして扱わない。

### 4.8 compileの資源と失敗

VMのcompileも、script由来の入力に対してhostを止めない処理として扱う（issue #292 の受け入れで追加）。

- compileはどのASTに対してもpanicしない。引数の個数や形が誤った呼び出しでも、compileは失敗せず、[言語仕様](language-spec.md)「コンテキスト依存組み込み関数の呼び出し順序」「ユーザー定義関数の呼び出し順序」のとおり、到達したときにtreeと同じruntime errorを出すbytecodeを生成する。
- compileが生成するbytecodeの量（命令数と定数の数）は、ASTのnode数に対して線形に抑える。1つのsource式のbytecodeを、入れ子の深さに応じて何倍にも複製しない。
- VMは、treeが受け付けて実行するプログラムを、compile時の資源の都合（bytecodeの大きさなど）を理由に拒否しない。compile前に拒否してよいのは、両backendに共通の上限（[言語仕様](language-spec.md)「構文・AST深度制限」、source budget）だけである。backend固有のcompile上限を置くと、同じscriptの成否がbackendで変わり、§2.1の適合方針に反する。

## 5. 注入hostとfake host

ambientなOS clock、process env/argv、stdin/stdout、filesystem、process exitへbackendから直接接続しない。[Capability仕様](capability-model.md)の個別adapterとcall contextを唯一の外部入口とする。以下の`HostBoundary`はそれらを束ねるengine内部dispatcherの擬似型であり、Capability仕様の公開trait群を置換したり第2のregistryを作ったりしない。Phase 2同期adapterは`Ready`へwrapし、Phase 4のcooperative extensionだけが`Pending`を返せる。

```rust
pub trait HostBoundary {
    fn resolve_module(&self, request: ModuleRequest, cx: HostCallContext)
        -> HostCallPoll<SourceBlob>;
    fn read_input(&self, request: InputRequest, cx: HostCallContext)
        -> HostCallPoll<InputEvent>;
    fn write_output(&self, request: OutputRequest, cx: HostCallContext)
        -> HostCallPoll<()>;
    fn wall_clock(&self, request: ClockRequest, cx: HostCallContext)
        -> HostCallPoll<WallClockValue>;
    fn call(&self, request: HostFunctionRequest, cx: HostCallContext)
        -> HostCallPoll<HostValue>;
}
```

`HostCallContext`はexecution ID、call ID、frozen capability、deadline、cancellation token、request/response残量、audit correlationを含む。providerはprocess-global stateを裏で参照してよいが、その観測結果をresponseとして明示し、record可能にする。

`FakeHost`は全providerをmemory上のqueue/mapで実装し、次を提供する。

- immutable module map、env、args
- scripted input/clock/host response/error列
- output、filesystem相当操作、業務operationのeffect log
- responseを返すmonotonic tickとcancel barrier
- requestの完全一致検査と未消費response検査

unit testとdifferential testは原則`FakeHost`を使い、実OS providerはadapter integration testだけで扱う。

## 6. Record / replay

record/replay logはaudit logと別物である。auditはredactedな説明記録であり、replayに必要なsecret/bodyを欠くため、audit streamからreplayしてはならない。

```rust
pub struct RecordIntent {
    pub index: u64,
    pub call_id: u64,
    pub operation: HostOperation,
    pub request_fingerprint: [u8; 32],
    pub prepared_at: MonotonicTick,
}

pub struct RecordCompletion {
    pub response: Option<RecordedHostResponse>,
    pub effect_status: EffectStatus,
    pub wall_timestamp: HostTimestamp,
    pub completed_at: MonotonicTick,
    pub disposition: RecordDisposition, // Finished | Cancelled | Detached
}

pub struct RecordToken { pub index: u64, pub nonce: u128 }

pub trait RecordStore: Send + Sync {
    fn prepare(&self, intent: &RecordIntent) -> Result<RecordToken, RecordStoreError>;
    fn finish(
        &self,
        token: &RecordToken,
        completion: &RecordCompletion,
    ) -> Result<(), RecordStoreError>;
}

pub struct ReplayEntry {
    pub intent: RecordIntent,
    pub completion: RecordCompletion,
}
```

`prepare`と`finish`はreturn前にdurableでなければならない。storeはindexを一意にし、同じtokenへの同一内容のretryをidempotent成功、異なる内容をprotocol errorとする。crash recoveryで`prepare`だけが残るentryは`effect_status = Unknown`相当であり、自動replayせずhost operatorの解決を要求する。

### 6.1 record

- host境界へ渡す直前のcanonical requestからfingerprintと`RecordIntent`を作り、`prepare`成功後だけ外部callを開始する。
- capability decision、raw response/error、effect status、byte数、clockを`RecordCompletion`へ保存し、`finish`成功後だけresponseをscriptへ公開する。
- cancelが外部効果開始前なら`Cancelled/None`、開始後に完了不明なら`Detached/Unknown`でfinishする。
- `prepare`失敗は外部call回数0の`RecordFailure`、外部call後の`finish`失敗は`RecordFailure { host_effects_may_remain: true }`でfail-closedにする。
- replayに必要なcredential/bodyを含み得るため、record storeはhostが暗号化・access control・retentionを実装する。

### 6.2 replay

- 実host effectを実行せず、次entryの`intent.operation` / `call_id` / `request_fingerprint`が一致した場合だけcompletionを返す。
- `Finished`以外、`effect_status = Unknown`、response必須operationのresponse欠落、不一致、entry不足、余剰entry、byte数不一致はcatch不能`ReplayMismatch` terminalとする。
- outputも実streamへ書かず、recordされたrequestと比較してeffect logへ追加する。
- wall/monotonic clockはentryから返す。scheduler sliceの違いでresponse順を変えない。
- replay中もcapabilityとbudgetを再評価し、record時より厳しいpolicy/budgetならその時点でdeny/terminalにする。recordを権限bypassに使わない。

同じexecution ID、AuditClock、redaction keyを注入すればaudit envelopeもbyte単位で再現できる。通常はそれらを変え、semantic event種別・payload・sequenceだけを比較する。

## 7. Audit schema

### 7.1 envelope

field名、型、意味をschema version 2として固定する。version 1との違いは、`ExecutionStarted`と`BudgetConfig`が`heap_accounting_revision`の直後に`fuel_accounting_revision: u32`を持つことだけである（[実行予算・協調実行仕様](execution-control.md) §14「F-2 の sub-slice 分割」の判断Q4=A。判断役が選択（PR #470））。理由: field の追加は§9.2のとおりschema versionを上げ、同じ版で field の並びが違う記録を出さない（[マニフェスト](manifesto.md) 原則 7・5）。

```rust
pub struct AuditEnvelope {
    pub schema_version: u16,          // 常に2
    pub execution_id: ExecutionId,   // host供給128-bit ID
    pub source_hash: [u8; 32],        // root source SHA-256
    pub language_revision: String,
    pub sequence: u64,                // 0始まり、gapなし
    pub timestamp: HostTimestamp,     // 注入AuditClockのunix ns
    pub event: AuditEvent,
}

pub struct HostTimestamp {
    pub unix_nanoseconds: i128,
}
```

`timestamp`は注入host clockの値であり、順序の正本ではない。wall clockが後退しても書き換えず、`sequence`で順序を決める。replay時はrecord値を使う。`execution_id`はhostが一意に生成して渡し、engineがambient random sourceへ直接アクセスしない。sink を持つEngineの`LinkRequest.operation_id`も同じくhostが一意に生成し、runの`execution_id`・ほかのlinkの`operation_id`と同じ値にしない。

sequenceはStartedが0で、eventをlogical audit journalへappendする時にchecked incrementする。overflowは`AuditFailure::SequenceExhausted`でfail-closedとし、wrapしない。

### 7.2 event enum

```rust
pub enum AuditYieldReason {
    AdmissionQueued { resume_to: AdmissionPhase },
    SliceFuelExhausted,
    ExplicitYield,
    HostCallPending { call_id: u64 },
    AuditBackpressure,
    SchedulerPreempted,
    HostPaused,
}

pub enum AuditEvent {
    ExecutionStarted {
        engine_version: String,
        backend: Backend,                 // productionはTree
        rules_revision: u32,
        heap_accounting_revision: u32,
        fuel_accounting_revision: u32,
        budget: BudgetConfig,
        capability_policy_hash: [u8; 32],
        redaction_policy_id: String,
        mode: ExecutionMode,                // Live | Record | Replay
    },
    CapabilityDecision {
        operation_id: u64,
        call_id: Option<u64>,
        capability: String,
        action: String,
        resource: AuditPayload,
        decision: CapabilityDecisionKind,   // Allow | Deny
        rule_id: String,
    },
    HostCallStarted {
        operation_id: u64,
        call_id: u64,
        function: String,
        request: AuditPayload,
        request_bytes: u64,
    },
    HostCallFinished {
        operation_id: u64,
        call_id: u64,
        outcome: HostCallOutcome,
        response: AuditPayload,
        response_bytes: u64,
        error_code: Option<String>,
        effect_status: EffectStatus,        // None | Committed | Unknown
    },
    BudgetCharged {
        resource: BudgetResource,
        committed_delta: u64,
        released_delta: u64,
        usage_after: u64,
        peak_after: Option<u64>,
        charge_count: u64,
        reason: BudgetChargeReason,
    },
    Yielded {
        reason: AuditYieldReason,
        poll_index: u64,
        usage: BudgetUsage,
    },
    Resumed {
        previous_reason: AuditYieldReason,
        poll_index: u64,
        usage: BudgetUsage,
    },
    Terminal {
        outcome: TerminalOutcome,
        error: Option<AuditErrorPayload>,
        usage: BudgetUsage,
        import_graph_hash: Option<[u8; 32]>,
        context_committed: bool,
        host_effects_may_remain: bool,
    },
}
```

```rust
pub enum ExecutionMode { Live, Record, Replay }
pub enum CapabilityDecisionKind { Allow, Deny }
pub enum HostCallOutcome { Success, Denied, HostError, Cancelled, Detached }
pub enum EffectStatus { None, Committed, Unknown }
pub enum BudgetChargeReason {
    Statement,
    Expression,
    Operation,
    Function,
    Loop,
    HostCall,
    BulkElements,
    BulkBytes,
    Allocation,
    Source,
    Input,
    Output,
}
pub enum TerminalOutcome {
    Completed,
    Exited(u8),
    Denied,
    LinkError,
    RuntimeError,
    HostError,
    BudgetExceeded(BudgetResource),
    DeadlineExceeded,
    Cancelled,
    AuditFailure,
    InternalFailure,
    RecordFailure,
    ReplayMismatch,
}
pub struct AuditFrame {
    pub function: String,             // 最大256 UTF-8 bytes
    pub module_id: AuditField,        // Identifier/Path policy適用済み
    pub line: u32,
}
pub struct AuditError {
    pub code: String,                 // 最大128 UTF-8 bytes
    pub message_id: String,           // 最大128 UTF-8 bytes
    pub module_id: Option<AuditField>,
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub trace: Vec<AuditFrame>,       // 最大32 frames
    pub omitted_trace_frames: u32,
}
pub enum AuditErrorPayload {
    Full(AuditError),
    Emergency {
        code: String,                 // 最大128 UTF-8 bytes
        message_id: String,           // 最大128 UTF-8 bytes
        full_error_bytes: u64,
        full_error_sha256: [u8; 32],
    },
}
```

各normal audit eventのencoded長は最大60 KiBとする。redaction後payloadが超える場合、Body/Path/Identifierの順に`Omitted`へ縮退し（classごとにまとめて行う。まずevent内のBodyをすべて`Omitted`にして測り直し、なお超えればPathをすべて、次にIdentifierをすべて`Omitted`にする。§14「audit-strict-cbor-c4 実装スライス」の判断Q4）、それでも超えるeventは`AuditFailure::EventTooLarge`とする。Terminalだけは失敗を再帰させず、`Full(AuditError)`を60 KiB以内にできない場合に`Emergency`へ置換する。Emergencyはredaction済みfull errorのbyte長とSHA-256だけを持ち、Terminal全体を4 KiB以下にする。したがって64 KiB Terminal reserveで必ずencodeできる。traceは先頭32 frameだけを保持し、残数を`omitted_trace_frames`へ記録する。

`ExecutionOutcome`と`TerminalOutcome`は上の全variantを1対1に対応させる。APIの`Exited { code, usage }`は`TerminalOutcome::Exited(code)`、`InternalFailure`は同名へ写像する。Phase 1/2内部bootstrapに別名の`InternalFault` terminal、Phase 3/4に別のusage型、Phase 6に別event enumを残さない。raw Rust error、backtrace、source本文をpayloadへ入れない。

operation IDとcall IDはexecution内で0から単調増加し、overflow時はfail-closedにする。1 host call requestは同じ`operation_id` / `call_id`を`HostCallStarted`、`CapabilityDecision`、`HostCallFinished`で使う。host call以外のmodule/path等のdecisionは`call_id = None`を許す。

### 7.3 BudgetChargedの集約

各statementごとのaudit eventで監査自体をDoSにしないよう、budget chargeはresourceごとに集約する。

- 同じpoll内の同resource・同reasonをaccumulatorへ足す。
- host call開始前、yield前、pause前、terminal前、または256 chargeごとにflushする。ただしlive heap（`HeapBytes`）のグループは、host call開始前と256 chargeごとにはflushせず、yield前・pause前・terminal前だけでflushする。heapの数値はbackendごとに違い（§15.5）、audit drain queue（§10.2）の判定に入るとyieldの位置がbackendで変わるためである。heapのグループは1件の集約なので、queueに入らない間もmemoryは一定である（fix-audit-vm-heap-queue-kd5 の決定記録 Q1=A、判断役が選択（PR #583））。
- `charge_count`は集約した論理charge回数、`committed_delta`は合計、`usage_after`はflush後の累積値である。
- heap releaseは`released_delta`へ記録し、`usage_after`をlive heap、`peak_after`をpeak heapとする。
- Terminalのusageと全BudgetChargedのdeltaをcumulative/live resourceで突合し、per-item resourceは`BudgetPeaks`を突合できなければならない。

## 8. event順序と完全性

1 executionのlogical streamは次を満たす。

1. `ExecutionStarted`は必ずsequence 0に1件だけある。
2. root scriptのsemantic statementより前にStartedをjournalへappendし、sinkがackする。
3. import resolverを含むhost requestはlifecycle 3 event分をatomic reserveし、`HostCallStarted`、`CapabilityDecision`、`HostCallFinished`の順にする。
4. denyでもStarted/Finishedを両方出し、Finished outcomeを`Denied`、effectを`None`にする。
5. allowのdecisionがsinkにackされる前に外部効果を開始しない。
6. HostCallFinishedがackされる前にresponseをscriptへ公開しない。
7. budget accumulatorをflushしてからYielded/Terminalを出す。
8. resume後の最初のsemantic workより前にResumedを出す。
9. `Terminal`は1件だけで最後のeventである。Terminal append後はいかなるeventも発行しない。
10. Startedのあるexecutionには、sink delivery成否にかかわらずlogical journal上のTerminalが必ず1件ある。

compile自体がrootのparse errorを返し、`ExecutionHandle`を作成できなかった場合はexecution auditの対象外とする。handle作成後のlink/import/capability/budget失敗はStartedとTerminalを持つ。

facadeの`Engine::link`がresolverを呼ぶlink、またはimportを拒否するlink（resolver未grant・mount未登録の`Denied`）は、`LinkRequest.operation_id`を`execution_id`にした独立のstream（Started・host-call triple・Terminal）として記録する。runのstreamにはresolverのeventを置かない。linkのstreamは時刻を持たず、envelopeの`timestamp`は0で、0は時刻なしを表しunix epochの時刻を表さない。

pauseは`Yielded { reason: AuditYieldReason::HostPaused }`として記録し、resume時に`Resumed { previous_reason: HostPaused }`を出す。script executionの公開`YieldReason`へ`HostPaused`は追加しない。

`Yielded`/`Resumed`の組は入れ子になりうる（slice の yield の組が開いている間の admission 待ち・非 head・pause・audit backpressure）。`Resumed`は一番内側の開いた組を閉じ、事由と`poll_index`はその組の`Yielded`と一致する。`Terminal`は開いた組を閉じずに置いてよい（cancel・drop・監査の失敗）。§15.3 の「交互に対応」はこの意味で読む（判断役が選択（PR #829）Q2=A。理由: B-1 の backpressure がすでに slice の yield の組の内側に入る形で、規則が 1 つになる。原則 7・8）。

## 9. Redaction policy

### 9.1 field class

```rust
pub enum AuditFieldClass {
    Public,
    Identifier,
    Path,
    Body,
    Secret,
}

pub enum RedactionMode {
    Reveal,
    HmacSha256,
    Omit,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub enum AuditDirection { Request, Response }

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
pub struct AuditFieldKey {
    pub operation: String,
    pub direction: AuditDirection,
    pub field: String,             // nameまたは0始まりargument index
}

pub enum AuditScalar {
    Null,
    Bool(bool),
    Int(i64),
    Float(u64),             // canonicalized binary64 bits
    Utf8(String),
    Bytes(Vec<u8>),
}

pub enum AuditValue {
    Scalar(AuditScalar),
    Sequence(Vec<AuditField>),
    Object(BTreeMap<String, AuditField>),
}

pub struct AuditPayload {
    pub fields: BTreeMap<String, AuditField>,
}

pub enum AuditField {
    Revealed {
        class: AuditFieldClass,
        value: AuditValue,
        original_bytes: u64,
    },
    HmacSha256 {
        class: AuditFieldClass,
        digest: [u8; 32],
        original_bytes: u64,
    },
    Omitted {
        class: AuditFieldClass,
        original_bytes: u64,
    },
}

pub struct RedactionPolicy {
    pub policy_id: String,
    pub identifier_mode: RedactionMode, // default Reveal
    pub path_mode: RedactionMode,       // default HmacSha256
    pub body_mode: RedactionMode,       // default Omit
    pub reveal_body_fields: BTreeSet<AuditFieldKey>,
    pub hmac_key: SecretBytes,
    pub max_revealed_body_bytes: u64,   // default 0
}
```

canonical CBORでは`AuditField`のvariantを`0=Revealed`、`1=HmacSha256`、`2=Omitted`、classは表の順を0始まりのtagとし、fieldを持たないenumとして9.2節の一般規則どおり`[tag]`でencodeする（bare integerにしない。`AuditField`のvariantはfieldを持つので常に`[tag, field...]`であり、ここで定めるのはtagの値だけ。§14「audit-strict-cbor-c1 実装スライス」の判断Q1）。`AuditPayload.fields`と`AuditValue::Object`はUTF-8 key byte順、Sequenceはargument/element順を維持する。host call引数は`fields["arguments"] = Sequence(...)`、operation固有metadataは別keyにする。各sequence element/object valueを独立した`AuditField`にするため、argument indexやnested fieldごとにredactionできる。nestingは64段までとし、それ以上のsubtreeはBody/Omittedへ縮退する。

`original_bytes`はredaction前のcanonical subtree payload長であり、omit/hash後も保持する。redaction前subtreeは、子fieldをすべて`Revealed`（各子のclassはそのまま）とし、子の`original_bytes`も同じ規則で下から再帰的に求めた値として9.2節のencodingで表し、その長さを測る。ただし`AuditValue`へ写せない子は`Omitted{class, original_bytes: 0}`のまま置く（要素は落とさず、Sequenceの長さとargument indexを保つ）。host call引数のうち`AuditValue`へ写せない値（型エラーで文字列でない引数など）は`original_bytes = 0`の`Omitted`とする（§14「audit-strict-cbor-c3 実装スライス」の判断Q2・Q3）。Secret classの親は子を走査・記録せず必ずsubtree全体を`Omitted`、Pathの既定は`HmacSha256`、Bodyは`body_mode == Reveal`かつkeyが`reveal_body_fields`にあり上限内の場合だけ`Revealed`となる。

| class | 例 | 既定 |
|---|---|---|
| Public | event種別、ID、hash、language revision、budget、count、error code | raw |
| Identifier | capability名、host function名、env key、rule ID、module logical name | raw。ただしhostがhash/omitへ変更可 |
| Path | filesystem path、module source location、URL resource identity | HMAC-SHA-256。rawを記録しない |
| Body | source、stdin/stdout、file/network body、host args/result、errorの自由文 | omitし、型・byte数・必要ならHMACだけ |
| Secret | credential、token、password、secret env value、redaction key | 常にomit。mode変更不可 |

`Secret<T>`を型で区別し、`Debug` / `Display` / generic serializerを実装しない。secretの存在とbyte数だけをPublic metadataとして記録できる。

BodyをRevealできるのは、policyのallow-listで特定host function fieldを`audit_safe`と明示し、`max_revealed_body_bytes > 0`の場合だけである。上限と比べる長さは`original_bytes`（CBOR header込みのencode長）とする。上限を超えたbodyはtruncationせず全体をomitし、`truncated = true`ではなく`omitted = true`とbyte数を記録する。prefixだけを残してsecretを漏らさない。

pathはproviderが認可に使ったcanonical resource labelのfield payload全体（labelを値とする`AuditValue::Scalar(AuditScalar::Utf8(label))`の9.2節のencoding）へHMAC-SHA-256を適用する。host absolute pathをlabelへ含めない。単純SHA-256は辞書攻撃に弱いため使わない。deny eventでもraw requested pathを出さない。

error messageはpath、argument、host responseを含み得るため、auditでは安定`ErrorCode`、`message_id`、source位置、redacted parameter summaryだけを保存する。script-visible messageをそのまま保存しない。

`HostCallFinished.error_code`は安定`ErrorCode`文字列（canonical errorのkind。例: `capability`、`host`）である。ただし、canonical messageが閉じた`{category}`の列挙を持つ`host` error（[意味論の決定](semantic-decisions.md) §16.12 のHTTP adapter）では`host.{category}`（例: `host.header_limit`）とし、停止理由のcategoryを残す。`{category}`はspecで列挙を閉じた値でOS/libraryの生messageを含まないので、安定codeだけを残す本節の規則のままである。`error_code`は`AuditPayload`ではない`Option<String>`でredactionにより縮退しないため、payloadが`Omitted`になっても停止理由が監査に残る。field・宣言順・encoding（§7.2・§9.2）は変えず、schema versionも上げない。§7.1がschema version 1として固定する`error_code`の意味は「script可視messageを含まない安定`ErrorCode`文字列」であり、`host.{category}`は未実装のHTTP adapterの`host` errorにだけその範囲で値を足すもので、既存の記録の値と意味は変わらないので、§7.1の固定と両立する。loop:drift #395 の D-97（issue #406）を反映するPR #415の判断の候補Q2=A（判断役が選択（PR #415））。理由: 停止理由が必ず監査に残り、先頭の`host`でkindも読める（[マニフェスト](manifesto.md) 原則 7）。既存のfieldのままで済む（原則 8、優先順位の表「小さく監査可能な中核」）。採らなかった案B（`HostCallFinished`にcategoryのfieldを足す）は、field名・型・意味をschema version 1として固定している（§7.1）ためschema versionを上げることになり（§9.2の「unknown schema fieldを末尾へ追加せず、schema versionを上げる」と同じ向き）、着手gateが閉じている未実装のHTTP adapterのためにaudit schemaを広げるため採らない。案C（`response`の`AuditPayload`へ入れる）は、payloadがredactionで`Omitted`へ縮退しうるので停止理由が読めないことがあり（原則 7 に反しうる）、採らない。

### 9.2 Canonical encodingとrequest fingerprint

schema version 2（§7.1）のbyte表現はRFC 8949 deterministic CBORの次のsubsetへ固定する。

- structはRust field宣言順のCBOR array、enumは`[u16 tag, field0, ...]`、`Option`は`[0]`または`[1, value]`でencodeする。mapとしてfield名をencodeしない。
- unsigned/signed integerは値を表せる最短幅、Stringは正規化しないUTF-8 text、byte列はCBOR byte string、bool/nullは標準primitiveとする。Rustの符号なし整数（u8〜u64）はmajor type 0、符号付き整数（i64）は0以上ならmajor type 0、負ならmajor type 1とし、宣言型の幅ではなく値で最短幅を選ぶ。array・text・byte stringは常に定長（definite length）で、indefinite-length encodingを使わない。CBOR tag（major type 6）は使わない。
- enumのvariantは、fieldなしなら`[tag]`、tuple variantなら`[tag, field0, ...]`、struct variantなら`[tag, field...]`（7.2節・9.1節の宣言順）とする。tagは各enumの宣言順を0始まりで振る。
- `HostTimestamp.unix_nanoseconds`は16 byte two's-complement big-endian byte string、Floatはcanonicalized binary64 bitsの8 byte big-endian byte stringとし、CBOR float型を使わない。
- `BTreeMap`は`[[key, value], ...]`としてUTF-8 key byte順、`BTreeSet`もsort済みarray、Vec/sequenceは元順でencodeする。
- `BudgetConfig`、`BudgetCounters`、`BudgetUsage`は[実行予算・協調実行仕様](execution-control.md)のfield宣言順を使う。unknown schema fieldを末尾へ追加せず、schema versionを上げる。
- `AuditEnvelope`は`[schema_version, execution_id(16 bytes), source_hash(32 bytes), language_revision, sequence, timestamp, event]`である。`execution_id`はu128を16 byte big-endianのbyte string、`[u8; 32]`のhash/digestは32 byteのbyte stringとする。
- `MonotonicInstant`（`BudgetConfig.deadline`）は[実行予算・協調実行仕様](execution-control.md)のとおりopaqueなu64 nanosecond tickとしてu64でencodeする。clock domainを区別するための実装内部の識別子（clock instanceごとに異なる値）はencodeしない。実行ごとに変わる値をencodeすると§15.1の決定性を壊すため。
- `AuditEvent` tagは`0=ExecutionStarted`、`1=CapabilityDecision`、`2=HostCallStarted`、`3=HostCallFinished`、`4=BudgetCharged`、`5=Yielded`、`6=Resumed`、`7=Terminal`とする。payload fieldは7.2節の宣言順である。
- `AuditField` / class / direction / nested valueのtagは9.1節の宣言順を0始まりで使う。HMAC対象と`original_bytes`はredaction前subtreeのこのencodingである。

record用`RecordedHostRequest`は、operationのstable ID、host function IDまたはcapability operation ID、language revision、capability set ID、型tag付きraw argument/resource payloadを持つ。ValueはNull/Bool/Int/Float/String/List/Dict/Errorの順を0始まりtagとし、Listは要素順、Dictはkey UTF-8 byte順、Floatは上記8 bytes、String/Bytesは長さ付きCBORでencodeする。execution ID、call ID、timestamp、worker、redaction結果は含めない。

```text
fingerprint_input = "TSUMUGI-HOST-REQUEST-V1\0"
                  || deterministic_cbor(RecordedHostRequest)
request_fingerprint = SHA-256(fingerprint_input)
```

domain separatorは末尾NULを含むASCII生byteである。record storeはraw canonical requestまたは再計算に必要な暗号化payloadを保持し、replayは同じ共有encoderでfingerprintを計算する。audit encoder、record encoder、予算byte counterが別実装のsize推定を持つことを禁止する。

## 10. Audit sink契約

```rust
pub trait AuditSink: Send + Sync {
    fn submit(
        &self,
        batch: Arc<[AuditEnvelope]>,
        waker: AuditWaker,
    ) -> AuditSubmit;
}

pub enum AuditSubmit {
    Ack(AuditAck),
    Pending(AuditTicket),
    Failed(AuditSinkError),
}

#[derive(Clone)]
pub struct AuditWaker { /* Arc<WakeState>, Send + Sync */ }
impl AuditWaker { pub fn wake(&self); }

pub struct AuditTicket { /* private, Send + Sync */ }

impl AuditTicket {
    pub fn register_waker(&self, waker: AuditWaker);
    pub fn try_take(&self) -> Option<Result<AuditAck, AuditSinkError>>;
    pub fn cancel(&self);
}

pub struct AuditAck {
    pub execution_id: ExecutionId,
    pub through_sequence: u64,
}
```

- `Pending(ticket)`ならexecutionを`Yielded(AuditBackpressure)`にする。sinkはack/errorをticketへ一度だけ格納して`AuditWaker`をwakeし、作成thread上の次回`ExecutionHandle::poll`が`try_take`して再開する。Pending batchの`Arc`はack/errorまで不変で、再送も同一byte列を使う。linkのstreamは例外で、`Pending`を受けたらticketを取り消し`AuditFailure::Sink`でfail-closedにし、§10.2のbackpressureを使わない（linkにはyieldするexecutionもclockも無い）。linkのstreamでsinkの`submit`がunwind panicしたときも、そのstreamは`Pending`と同じく以後sinkへsubmitせず（Terminalを再送・再生成しない）、linkは`AuditFailed`ではなく`LinkError::InternalFailure`を返す（[組み込みAPI仕様](embedding-api.md) §11、issue #787。判断役が選択（PR #790）Q2=A）。
- backpressureの`Yielded(AuditBackpressure)`/`Resumed(AuditBackpressure)`は、開始（Started）・slice・terminal・cancelの区切りで行う1回の配送につき高々1組とする。その組のevent自身の配送が`Pending`になっても、新しい組を積まない。Startedの配送が`Pending`になったときの組は、Startedのackの後、linkを始める前に置く。queue上限（§10.2）のyieldの区切りでは、そのyieldの組をこの1組とし、sinkの`Pending`でもう1組は積まない。`Terminal`の配送の`Pending`では積まない（§8 規則9）。eventごとに一度`Pending`を返すsinkでも、監査のeventが自分で増え続けないようにするためである（判断役が選択（PR #820）Q5=A・Q9=A・Q10=A）。
- `ExecutionHandle::poll`は、`Pending`の間はticketのack/errorだけを待ち、batchを再送しない。再送されるまでackしないsinkでは進まず、hostのcancelかexecutionのdeadlineで§10.2の`AuditFailure::BackpressureDeadline`になる（同Q5=A）。
- `ExecutionHandle::poll`は、どの区切りの待ちでも`try_take`を先に見て、ackがあれば配送だけを進める。cancelかdeadlineが立ったexecutionのscriptは進めない。ackが無いときだけcancelとdeadlineを見る。deadlineに達していれば`BackpressureDeadline`で待ちを終え、cancelは結果がまだ`Cancelled`に決まっていないときだけ待ちを終わらせる。ticketへ取消要求を送るのは、待ちを終えるときとdropのときである（同Q11=A・Q12=A）。この規則には弱い点が4つある。(1) deadlineの無いcontextでackしないsinkを使うと、結果が`Cancelled`に決まった後の出口はhandleのdropだけで、それまで`poll`は待たずに`Yielded(AuditBackpressure)`を返し、admission slotは空かない。(2) 結果が`DeadlineExceeded`に決まった後は、次の`poll`までにackが届くかどうかで`DeadlineExceeded`か`AuditFailure`かが変わる。(3) 次の項目の(b)のwakeを受けてすぐ`poll`するhostでは、次のackが間に合わず、cancelしたexecutionが`Cancelled`でなく`AuditFailure`になりやすい（ackと重ならないcancelも同じ扱い）。(4) ack待ちの間に過ぎたdeadlineではwakerを鳴らさず、ackのwakeかhostの`poll`で観測する（同Q19=A。deadlineに結ぶtimerは無い。[実行予算・協調実行仕様](execution-control.md)の逸脱一覧）。
- `ExecutionHandle::poll`は、wakerだけで動くhostが止まらないよう、次のとおり返す。(a) ack待ちから再開した`poll`（その`poll`ではまだsliceを進めていない）が配送を終えたときは、保留の`HostCallPending`を返す前に、同じ`poll`でcancel、deadline、host callのticketの順に確かめ、どれも無いときだけ返す（同Q16=A）。sliceを進めた`poll`の中で配送まで終わったときは、確かめずに`HostCallPending`をそのまま返す。どの場合も、1回の`poll`で進めるsliceは最大1つである。(b) `Yielded(AuditBackpressure)`を返すとき、queue上限のyieldで待つackが無い場合（同Q17=A）と、cancelが立っていて結果がまだ`Cancelled`に決まっていない場合（同Q18=A）は、handleのwakerを1回鳴らす。
- cancel/drop時はticketへ取消要求を送る。ただし未ack eventを捨てず、logical journalまたはbounded orphan-audit queueがdeliveryを引き継ぐ。
- sinkは`(execution_id, sequence)`をidempotency keyとして重複を除去する。
- ackは連続sequenceだけを認め、gap、別execution ID、未送信sequenceのackをsink protocol errorとする。
- deliveryはat-least-once、logical eventはexactly-onceである。ack喪失時は同じenvelopeを再送する。
- 1 execution内のbatchとevent順序を維持する。異なるexecution間の順序は保証しない。
- sink callback中に同じEngineのcompile/start/poll/pause/resume/cancel、host function、別audit emitを呼んではならない。thread-local reentrancy guardで検出し`AuditSinkError::Reentrant`にする。
  - 対象の入口: start/poll/pause/resume/cancelはschedulerの`ExecutionHandle`の操作を指す。sinkを持つfacadeの`Engine`では、`compile`・`link`・`run`・`run_for_repl`・`run_audited`の5入口を対象にする（startとpollはrun系3入口の中にあり、pause/resumeの入口は無い）。host functionと別audit emitはrun系の入口を通らなければ呼べないため、この5入口で覆う。`CancellationToken::cancel`は任意threadから呼べるflag（[組み込みAPI仕様](embedding-api.md)第7節・第9節）でEngineの入口ではないため、callbackから呼んでよい。schedulerの`Engine`では、`compile`・`create_execution`・`start`・`execute`系と`ExecutionHandle`の`poll`・`pause`・`resume`・`set_waker`を対象にする。
  - 再入した呼び出しへ返す値: 何も実行せず、既存のInternalFailure系で拒否する。公開型は増やさない。`run`・`run_for_repl`は`ExecutionOutcome::InternalFailure`、`run_audited`は`AuditedOutcome::Outcome(InternalFailure)`、`compile`は`CompileDiagnosticCode::InternalFault`の診断1件の`CompileErrors`、`link`は`LinkError::InternalFailure`を返す。schedulerの`Engine`では、`compile`は内部errorの診断1件、`create_execution`・`start`は`StartError::InternalFailure`、`execute`系は内部errorの`Err`、`ExecutionHandle`の操作は`HandleError::InvalidState`を返す（判断役が選択（PR #820）Q4=A）。渡されたcontextは変えず、poisonもしない。
  - 外側のexecution: guardは「このthreadで今sink callbackの中にいるEngineの列」を持ち、再入の印を列の要素ごとに持つ。再入を拒否したら、再入されたEngineの要素にだけ印を立てる。`submit`から戻ったとき自分の要素に印があれば、sinkが返した値（`Ack`を含む）を捨てて`Failed(AuditSinkError::Reentrant)`として扱い、§10.1のとおり`AuditFailure::Sink`でfail-closedにする（`AuditFailure`にvariantは足さない）。
  - 入れ子: Engine Aのcallbackの中で別のEngine Bを実行し、Bのcallbackから Engine Aへ再入した場合、fail-closedになるのはAのexecutionだけで、Bのexecutionは通常どおり進む。Aへの再入は、Aのcallbackを出るまで（Bのcallbackを出たあとも）拒否する。別のEngineをcallbackから呼ぶこと自体は許す。
  - 検出はthread-localであり、別threadからの呼び出しは対象外とする。engine lockを保持したままsinkへ入らない（次項）ため、別threadからの呼び出しでdeadlockしない。
- engine/scheduler/context lockを保持したままsinkへ入らない。

### 10.1 fail-closedを既定とする

安全性を優先し、初期実装のpolicyは`AuditFailurePolicy::FailClosed`だけとする。fail-open optionは提供しない。

engineはsinkの前にper-execution bounded logical journalへeventをappendする。Started時にTerminal 1件分のevent-count slotと64 KiB emergency byte slotを予約し、通常eventはこの領域を使えない。

- Startedがackされるまでscript/import host callを開始しない。
- permanent sink error、protocol error、audit budget超過では新しいscript workを停止する。
- pending host callを`Cancelled`または`Detached`のHostCallFinishedで論理的に閉じる。
- script内状態を[実行予算・協調実行仕様](execution-control.md)どおりrollbackする。
- emergency slotへ`Terminal(AuditFailure)`をappendし、その後のevent生成を禁止する。
- callerにはTerminalがjournalへappendされた後でのみ`AuditFailed`を返す。sinkが回復すればjournalを再送できる。

process OOM等で事前予約したTerminal領域すら使えない状況はhost process障害であり、言語level保証外である。通常のbudget/backpressure/sink error経路ではStart/Terminal各1件を必ず維持する。

### 10.2 backpressure

各executionのaudit drain queueは最大1 MiB、engine全体は最大16 MiBとする。上限へ達したらsemantic executionを進めずAuditBackpressureでyieldする。queueを捨てたり古いeventを上書きしない。

backpressure中もexecution deadlineとcancelを監視する。deadline/cancel時は通常event領域を使わず、未flush budgetを既存bufferへ可能な範囲で統合し、予約済みTerminalをappendする。sinkが永久に`Pending`のままdeadlineへ達した場合のoutcomeは`AuditFailure::BackpressureDeadline`とし、scriptのDeadlineより優先する。これにより「実行結果は成功だが監査が欠ける」状態を作らない。

## 11. 監査自体の予算

監査はscriptのfuel、output、host-call budgetへ課金しない。監査eventがさらにBudgetChargedを発生させる再帰を避ける。代わりに独立したcontrol-plane budgetを使う。

```rust
pub struct AuditBudget {
    pub max_events: u64,                    // default 100,000、2以上
    pub max_encoded_bytes: u64,             // default 16 MiB
    pub max_pending_bytes: u64,             // default 1 MiB / execution
    pub terminal_reserve_events: u64,       // fixed 1
    pub terminal_reserve_bytes: u64,        // fixed 64 KiB
    pub host_call_close_reserve_events: u64,// fixed 2
    pub host_call_close_reserve_bytes: u64, // fixed 128 KiB
}
```

encoded byte数は9.2節のdeterministic CBORでencodeした実byte長とする。encoding前に同じencoderのsize passで最大長をchecked arithmeticによりreserveし、write passの長さが一致しなければinternal audit failureとする。

- StartedとTerminalもevent count・encoded bytesへ含める。Started append時にevent 1件と64 KiBをTerminal専用にreserveし、通常eventは`committed_events + requested_events <= max_events - terminal_reserve_events - active_close_reserve_events`かつ通常byte残量内の場合だけappendできる。
- host call開始前に、`HostCallStarted`自身の通常1 event/最大60 KiBと、後続`CapabilityDecision` + `HostCallFinished`用の2 events/128 KiBをatomicにreserveする。予約できなければHostCallStartedも外部callも行わずAuditFailureにする。Decision/Finishedはclose reserveを消費し、pair完了時に未使用byteをrefundする。1 executionの未完了host callは1個だけなのでclose reserveも最大1組である。
- `max_events < 2`、`terminal_reserve_events != 1`、`terminal_reserve_bytes < 64 KiB`、`host_call_close_reserve_events != 2`、`host_call_close_reserve_bytes < 128 KiB`はconfig errorとする。Terminalは専用event/byte reserveだけを使い、通常上限を使い切っても必ずappendできる。低いmax_events/bytesによりhost lifecycle 3 eventsを予約できないconfigは構築可能だが、host callを効果開始前のAuditFailureにする。`max_events`の下限は、どのexecutionも必ず持つStartedとTerminalの2件である（上の`AuditBudget`定義のコメントが「4以上」としていたのを「2以上」へ直した。loop:drift #263 D-10。この節の`max_events < 2`と実装〔`AuditBudget::validate`〕を正にする案〔Q3=A〕は返信なしのため推奨案で確定、[開発ループ手順書](loop-runbook.md) §7.5）。理由: 3 events を予約できない低い`max_events`もhost callをAuditFailureにする形で扱いが決まっており、下限を4にする理由が無い。
- 上限超過は`AuditFailure::BudgetExceeded`でfail-closedにする。
- BudgetChargedを前節どおり集約し、監査event数をscript statement数へ単純比例させない。
- hashing、HMAC、encodingはhost control-plane workでfuelへ課金しないが、入力sizeはsource/I/O/host budgetで既に有限でなければならない。

## 12. Record/replayとauditの関係

| 項目 | audit | record/replay |
|---|---|---|
| 目的 | 誰が何を許可・実行し、どう終了したかの説明 | 外部responseを再現して同じ実行を得る |
| body | 既定omit/redacted | replayに必要なら暗号化して保存 |
| sink失敗 | fail-closed | record時fail-closed、replay時は事前読込失敗 |
| 順序key | execution ID + sequence | entry index + call ID |
| host effect | 要約とeffect status | request fingerprintとraw response |

record entryとaudit host callは同じcall IDを使う。`RecordStore::prepare`をdurableにし、auditのCapabilityDecision ackも完了してから外部効果を開始する。外部call終了後は`RecordStore::finish`をdurableにし、HostCallFinishedをackしてからscriptへ値を返す。

replayでは実外部効果を起こさず、監査に`mode = Replay`を記録する。auditはreplay entryから再生成し、record済みのredacted audit payloadを盲目的にコピーしない。現在のredaction policyを適用する。

## 13. 指定AUD項目との関係

### AUD-019: engine固有error kind/message

Phase 5のproduction gateで解消する。StableErrorのcode、script type、message ID、script-visible message、source位置、traceをtree/VMで完全一致させる。auditはraw messageではなくcode/message IDを使うためschemaは表示文変更から分離されるが、VMのexperimental解除にはmessageを含むscript観測も一致が必要である。

### AUD-022: differential・limit境界・fuzz

既存harnessのtimeout、完全一致golden、一時directory分離を維持し、determinism tuple、host effect log、budget charge、audit streamを比較対象へ追加する。型の組合せだけでなく、同一source位置から複数instanceを作る生成履歴、pause/resume、cancel race、record/replay、sink failureをmatrix/fuzzへ含める。

### AUD-024: import・REPLの状態commit

[実行予算・協調実行仕様](execution-control.md)で方針を確定した。Completed/Exitedで終了したexecutionだけscript stateをcommitし、`Denied`、未捕捉runtime error、`HostError`、budget、deadline、cancel、audit/record/replay/internal failureはexecution開始時点へrollbackする。execution中にcatchされ最終的にCompleted/Exitedへ到達した通常errorはcommit側である。既にcommitした外部host effectはrollbackせず、Terminalへ`host_effects_may_remain`を記録する。tree/VMは同じmutation journal契約を使う。

`host_effects_may_remain`は、そのexecutionに`HostCallFinished.effect_status`が`Committed`または`Unknown`のhost callが1件でもあれば、outcomeにかかわらず（Completed/Exitedでもrollbackする終了でも）`true`とし、無ければ`false`とする。`context_committed`とは独立のflagであり（[組み込みAPI仕様](embedding-api.md) §10の6）、Startedのack失敗などscript workを行わずに終わるTerminalは`false`である。loop:drift #342 の D-51 Q1=A（判断役が選択（issue #342））。理由: 規則が1つでjournal（`HostCallFinished.effect_status`）だけから決まり（[マニフェスト](manifesto.md) 原則 8）、Completed・runtime error・host callなしの3系でテストでき（原則 9）、どの外部操作を行いどう終わったかをTerminal単体で読める（原則 7）。`Unknown`を含めるのは、§6.1が外部call後の`finish`失敗を`host_effects_may_remain: true`とするfail-closedの向きに合わせるためである。採らなかった案B（`context_committed = false`のときだけ`true`）は、Completedのときの意味を別に決める判断が残り、CompletedのTerminalから外部効果の有無が読めなくなる。

### AUD-048: function identity

本文書4.7の`FunctionId`で解消する。同じsource/chunkでも動的評価ごとに別instanceとし、VMへclosure生成単位のidentity tokenを追加する。treeをcompile chunk共有単位へ寄せて別instanceを等しくする案は、現行言語仕様に反するため採用しない。

## 14. 実装slice

各スライス小節はそのスライスを実装した時点の記録であり、書き換えない。現在の逸脱・未実装範囲は冒頭の逸脱一覧を見ること。

各sliceは独立PRとし、前sliceの受入基準を満たしてから次へ進む。

### Slice 1: deterministic primitive

- `LanguageRevision`、`DeterminismRulesRevision`、StableError、ModuleId、source/import graph hashを実装
- locale/Unicode/Float/NaN/BTreeMap/path規則を共有helperへ集約
- AUD-048のFunctionIdをtreeへ導入

Float/NaNのcanonicalization・parse・formatとserialize用bit化は`src/determinism.rs`へ、`DeterminismRulesRevision`固定値と`ModuleId`のno-normalization契約は`src/embedding.rs`のshared primitiveへ集約済み。StableErrorは`src/stable_error.rs`へ実装済み（内部`TsumugiError`/`ErrorKind`からtree backendで決定的に射影する。VM parity・FakeHost gate・audit normalizeは後続slice）。これでSlice 1のdeterministic primitiveは一通り揃った。状態は[ロードマップ](roadmap.md)「ステータス一覧」を参照する。

### Slice 2: HostBoundaryとFakeHost

- clock、env、args、stdio、module resolver、exit、filesystemをambient APIから注入hostへ移す
- FakeHostのscripted response/effect logを実装
- CLIは必要capabilityと実OS adapterを明示構築する

### Slice 3: tree規範化

- 全言語fixtureをFakeHost経由にし、value/error/effect/budgetを規範化
- AUD-019とAUD-024をtreeのStableError・transactionへ反映
- import実行前解決とmodule snapshot/hashを固定

### Slice 4: record/replay

- canonical request fingerprint、encrypted store interface、strict replay matcherを実装
- clock、input、output、host error、effect statusをrecord/replayする
- mismatchをcatch不能terminalへ接続

#### audit-record-replay のスライス分割

> 状態: 設計のみ（本小節と次の小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧と未実装範囲が正本である。

`slices.toml` の `audit-record-replay`（未実装範囲の「record/replay」「record/replay での redaction 再適用」「`DeterminismInput` tuple と `ContextSnapshot`」の 3 行の延期先。エントリのタイトルに「大きいため設計時に複数スライスへ分割する想定」とある）を、[開発ループ手順書](loop-runbook.md) §14.1 の大きさに収まるように 6 つに割る。id `audit-record-replay` は最初のスライス（crate 内部の土台）に使い、範囲をそれに狭める。割り方は判断の候補 Q1 の A で、判断役が選択（PR #761）。

設計時点（main `763415a`）の事実:

- record/replay の型・trait は `src/` に無い（`RecordStore`・`RecordIntent`・`RecordCompletion`・`ReplayEntry`・`HostOperation`・`request_fingerprint`・`FakeHost`・`HostBoundary` の名前で `src/` を grep して 0 件。`src/host_pending.rs` の `FakeHostExecutor` は cooperative adapter の test 用 executor で、§5 の `FakeHost` ではない）。
- 監査の側には record/replay 用の値だけがある: `ExecutionMode::{Live, Record, Replay}`（`src/audit.rs` 163 行）は、本番の emission では `src/embedding.rs` 2637 行の `ExecutionMode::Live` だけが使われる。`TerminalOutcome::RecordFailure`・`ReplayMismatch`（`src/audit.rs` 880・882 行、CBOR の tag 11・12、2985・2986 行）は型と encode だけで、どの経路も作らない。公開 `ExecutionOutcome`（`src/embedding.rs` 635 行）に `RecordFailure`・`ReplayMismatch` は無い（逸脱一覧の `ExecutionOutcome` の行）。
- §9.2 の deterministic CBOR encoder は `src/audit.rs` の `pub(crate) mod cbor`（2666 行。`Encode` trait 2806 行、size pass の `encoded_len` と write pass の `encode_to_vec` が同じ走査を使う 3302〜3319 行）にある。SHA-256 は `src/embedding.rs` の `pub(crate) mod hash` の `sha256`（4154・4176 行）。NaN の canonical 値は `src/determinism.rs` の `canonical_nan`（44 行）。`CapabilitySetId([u8; 32])` は `src/capability.rs` 1349 行。
- 外部への呼び出しは、`print`・`input`・`now` が `src/builtin_core.rs` の共有関数 `resolve_print`（2212 行）・`resolve_input`（2179 行）・`resolve_now`（2154 行）で `Output`・`Input`・`Clock` の adapter（`src/capability.rs` 508・496・294 行）を呼び、filesystem builtin の 14 個が `dispatch_fs`（`src/builtin_core.rs` 2268 行）で `DirectoryHandle`・`FileHandle` を呼ぶ。tree と VM はどちらもこの共有関数を通る（audit-host-boundary-scope の小節の事実と同じ形。この設計では `resolve_` と `dispatch_fs` の定義の位置だけを確かめ直した）。登録 host function は `src/host_function.rs` の `resolve_host_call`（554 行）・`resolve_cooperative_call`（590 行）、import resolver は `src/embedding.rs` の `resolve_import_graph`（1413 行）で、link の中（execution の外）にある。`env` は start 前に固定した `EnvironmentSnapshot` を引くだけで adapter を呼ばない（`resolve_env`、2129 行）。`exit` は `ProcessExit` の grant を見て terminal にするだけで外部の応答を持たない。
- host-call triple（§8）を出すのは filesystem builtin の 14 個と `print` / `input` / `now` / `exit` で、`env`・登録 host function・import resolver は出さない（逸脱一覧の行）。§12 は record entry と audit の host call が同じ call ID を使うと定めるので、triple を出していない呼び出しの record は、その triple を入れるスライスの後にする。
- §2.1 は VM を「record作成backend」にしないと定める（VM は `experimental`）。

| スライス | 範囲 | 依存 | 状態 |
|---|---|---|---|
| audit-record-replay | crate 内部の土台。§6 の型（`RecordIntent`・`RecordCompletion`・`RecordToken`・`ReplayEntry`・`RecordStore`）と、それが参照する未定義の型（`HostOperation`・`RecordedHostRequest`・`RecordedHostResponse`・`RecordStoreError`・`ReplayMismatch`）、§9.2 の `request_fingerprint`、§6.2 の strict replay matcher。どの実行経路にもつながない | audit-strict-cbor-c1 | ready（下の小節） |
| record-replay-io-record | record mode を `print`・`input`・`now` に入れる。公開の入口（host が `RecordStore` を渡す場所）、`ExecutionStarted.mode = Record`、`RecordFailure` の outcome（§6.1 の外部効果の前後の 2 通り）、`Value` から `RecordedValue` への変換と課金、VM で record を求められたときの扱い（§2.1）を設計で決める | audit-record-replay | todo |
| record-replay-io-replay | replay mode を同じ 3 つに入れる。replay の entry を渡す入口、`ReplayMismatch` の outcome、output の effect log、replay 中の capability と budget の再評価（§6.2）、`mode = Replay` の監査を現在の redaction policy で作り直すこと（§12、未実装範囲の redaction 再適用の行）。tree と VM のどちらで受けるかを設計で決める（[開発ループ手順書](loop-runbook.md) §14.1 の tree と VM の規則） | record-replay-io-record | todo |
| record-replay-fs | filesystem builtin の 14 個を record と replay の両方に入れる（§4.3。response の型が多く、mutating な builtin の `effect_status` と §6.1 の cancel の `Cancelled`・`Detached` を扱う） | record-replay-io-replay | todo |
| record-replay-host-fn-import | 登録 host function（同期と cooperative）と import resolver を record と replay に入れる。どちらも先に host-call triple を入れるスライスが要る（§12 の同じ call ID） | record-replay-fs、audit-host-function-scope、audit-import-resolver-scope | todo |
| determinism-input-snapshot | `DeterminismInput` tuple と `ContextSnapshot`（§3.1、未実装範囲の行）。§15.2 の「recordした全fixtureをreplayして一致」の gate は、§5 の `FakeHost`（`placeholder-phase5-rest`）との関係とあわせてこのスライスの設計で決める | record-replay-host-fn-import | todo |

割り方の理由:

- 1 本にまとめると、(1) record の型と encoding、(2) record の配線と公開の入口、(3) replay の配線と outcome、(4) fs の 14 個の response、(5) host function と link の外の resolver、(6) 決定性の入力の snapshot の 6 つの仕組みに触れ、§14.1 の「触る仕組みは 1 つまで」を超える。
- (1) を先に切るのは、§6 と §9.2 が型と byte 列をほぼ決めていて、実行の経路にも公開 API にも触らずに確かめられるからである。残りの 5 本はどれも (1) の encoder と matcher を使う。
- (2)・(3) を `print`・`input`・`now` で先に入れるのは、§6 の Slice 4 の列挙（clock・input・output・host error・effect status）にそのまま当たり、response の型が `Str`・`Null`・`Int` だけで、record と replay の仕組みを小さい範囲で決められるからである。fs（4）はその仕組みに response の型を足すだけにする。
- `env` と `exit` は record しない。`env` は §3.1 の `DeterminismInput.env`（実行前に固定する入力）で、host の応答ではない。`exit` は §5 の `HostBoundary` に無く、外部の応答を持たない。
- `order` は、元の id を 112 のまま使い、足す 5 つは今の最後の `order`（157）の後の空き（158〜162）に置いた（付け直しをしない）。

#### audit-record-replay 実装スライス（record/replay の crate 内部の土台: record の型・request fingerprint・strict replay matcher）

> 状態: **未実装**（設計のみ）。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧と未実装範囲が正本である。

上の分割の 1 本目。§6・§9.2 が名前だけ挙げて中身を決めていない型（`HostOperation`・`RecordedHostRequest`・`RecordedHostResponse`・`RecordStoreError`・`ReplayMismatch`）の形と、この段階での公開範囲は spec に無い判断なので、判断の候補 Q2〜Q5 を設計 PR に出し、判断役が Q2〜Q5 = A を選択（PR #761）。レビューで挙がった tick の型と `IndexMismatch` の位置の 2 点は Q6・Q7 として判断にかけ、判断役が Q6・Q7 = A を選択（PR #761）。下の実装範囲・受入基準はその形で書いた。選んだ内容と理由は下の「判断の記録」に書く。実装 PR #765 は審査の疑い（原則 9・「現在地の扱い」。done PR での未実装範囲の「record/replay」の行の書き換え）で止まり、needs-design issue #766 の判断 Q1=B で「done PR で行う逸脱一覧・未実装範囲の更新」を設計し直した（実装範囲・受入基準は変えない）。

- **設計時点の事実**（main `763415a`）: 上の「audit-record-replay のスライス分割」の事実のとおり。加えて、record/replay を確かめる既存のテストは無い（`tests/*.rs` と `src/*.rs` を `replay`・`RecordFailure`・`ExecutionMode::Record` で grep して、当たるのは `src/audit.rs` の `TerminalOutcome` の CBOR の tag の test（5524・5525 行）、`ExecutionMode` の 3 値の encode の test（5430〜5432 行）と `ExecutionStarted` の encode の test で値として `Record` を使うもの（5720・5771 行）、`tests/vm_experimental_exit.rs` の §2.1 の文言の test（55・71 行）だけ）。このスライスは既存の型・関数・実行の経路を変えないので、期待値が変わる既存テストは無い（`TerminalOutcome`・`ExecutionMode` の tag と §2.1 の行は変えない）。
- **実装範囲**:
  1. 新しい module（`src/record.rs`。crate 内部、Q5=A）に §6 の型を置く。`RecordIntent`・`RecordCompletion`・`RecordToken`・`ReplayEntry`・`RecordDisposition`（`Finished` / `Cancelled` / `Detached`）と `RecordStore` trait（`Send + Sync`、`prepare`・`finish`）は §6 の field と宣言順のまま。`effect_status` は監査の `EffectStatus`（`src/audit.rs` 123 行）を使い、`wall_timestamp` は `HostTimestamp`。`prepared_at`・`completed_at` の型は §6 の名前どおり `MonotonicTick` で、`src/record.rs` に crate 内部の `type MonotonicTick = u64;` を置き、値には `budget::MonotonicInstant::as_nanos()`（`src/budget.rs` 85 行）の u64 を入れる。`MonotonicInstant` そのもの（clock instance の識別子 `clock_id` を含む）は持たない（§9.2 の「opaque な u64 nanosecond tick」、Q6=A）。
  2. `HostOperation`（Q2=A）: `ResolveModule`・`ReadInput`・`WriteOutput`・`WallClock`・`Filesystem`・`HostFunction` の 6 つ（tag はこの宣言順で 0〜5。§5 の `HostBoundary` の 5 つの入口と §4.3 の filesystem）。response を必ず持つのは `WriteOutput` 以外とする（§6.2 の「response必須operation」）。
  3. `RecordedHostRequest`（Q2=A）: field は §9.2 の列挙の順の `operation: HostOperation`、`target: RecordTarget`（`Operation(OperationId)`＝§9.2 の capability operation ID、または `HostFunction([u8; 16])`＝`HostFunctionId` の u128 big-endian。`OperationId` は既存の `capability::OperationId` をそのまま使い、別の命名の型を作らない。下の「`RecordTarget::Operation` と `OperationId`」）、`language_revision: String`、`capability_set_id: [u8; 32]`、`payload: Vec<RecordedValue>`。`RecordedValue` は §9.2 の Value の tag の順（`Null`=0・`Bool`=1・`Int`=2・`Float`=3・`String`=4・`List`=5・`Dict`=6）で、`Float` は `canonical_nan` で NaN を揃えた binary64 の 8 byte big-endian の byte string、`Dict` は `BTreeMap<String, RecordedValue>`（key の UTF-8 byte 順の `[[key, value], ...]`）。§9.2 の tag 7（Error）はこのスライスでは作らない（番号は空けておく）。script の `Value` には `Value::Error { error_type, message, line }`（`src/value.rs` 852 行。`try`/`catch` で捕まえた値で、`print` や host function の引数になりうる）があり対応する値はあるが、§9.2 は Error の field の形を決めておらず、`Value` から `RecordedValue` への変換は 2 本目（record-replay-io-record）の範囲なので、形はそこで決める（範囲外の行）。execution ID・call ID・timestamp・worker・redaction の結果は持たない（§9.2）。
  4. `RecordedHostResponse`（Q3=A）: `Unit`（tag 0）・`Value(RecordedValue)`（tag 1）・`HostError { code: String, message: String }`（tag 2。script に見える canonical な error の code と message。§6.1 の「raw response/error」のうち script に返すもの）。script に見える host error が code と message で尽きるか（`HostError` には `retryable` もある。`src/embedding.rs` 610 行）は確かめておらず、2 本目で確かめる（範囲外の行）。
  5. `request_fingerprint`: `SHA-256("TSUMUGI-HOST-REQUEST-V1\0" || deterministic_cbor(RecordedHostRequest))`（§9.2）。encode は `audit::cbor` の `Encode` を `RecordedHostRequest`・`RecordTarget`・`HostOperation`・`RecordedValue`・`RecordedHostResponse` に実装して行い、別の size 推定を持たない（§9.2 の末尾）。
  6. strict replay matcher（Q4=A）: `ReplayCursor`（`Vec<ReplayEntry>` を持ち、カーソル位置を数える。カーソル位置は 0 始まりで、それまでに `next` が消費した entry の数）の `next(&mut self, intent: &RecordIntent) -> Result<&RecordCompletion, ReplayMismatch>` と `finish(self) -> Result<(), ReplayMismatch>`。`next` は次の順で調べ、最初に食い違った点を返す: entry が残っていない（`EntryExhausted`）、`intent.index` がカーソル位置と違う、または次の entry の `entry.intent.index` と違う（どちらも `IndexMismatch`。Q7=A。store の出力の欠番・重複・並び替えも、その entry を使う時点でここで止まる）、`operation`（`OperationMismatch`）、`call_id`（`CallIdMismatch`）、`request_fingerprint`（`FingerprintMismatch`）、`disposition` が `Finished` でない（`NotFinished`）、`effect_status` が `Unknown`（`EffectUnknown`）、response 必須の operation で response が無い（`MissingResponse`）。`finish` は使われずに残った entry があれば `SurplusEntries` を返す。`ReplayMismatch` は `{ index: u64, kind: ReplayMismatchKind }` で、`index` にはどの kind でも食い違いを見つけたときのカーソル位置を入れる（`intent.index` や `entry.intent.index` の値ではない。`SurplusEntries` では使われずに残った最初の entry のカーソル位置）。`ReplayCursor` の構築（`new`）は entry 列を検証せず、失敗しない。
  7. `RecordStoreError`（Q4=A）: `Unavailable`（store に届かない・durable にできない）と `Protocol`（同じ token への異なる内容の `finish`、index の重複など §6 の store の約束に反する）の 2 つ。`#[non_exhaustive]`。
  8. 呼び出し元はまだ無いので、module に `#[allow(dead_code)]` を付け（clippy の `-D warnings` を通すため）、配線するスライス（record-replay-io-record）で外す。
- **範囲外（逸脱）**:
  - どの実行経路にもつながない（record も replay も起きない）。公開 API（`EngineBuilder`・`ExecutionRequest`・`ExecutionOutcome`）は変えない。未実装範囲の「record/replay」の行は残る。
  - `Value::Error` の `RecordedValue` への変換（§9.2 の tag 7 の field の形、または変換できない値として record を止めるなどの扱い）: 2 本目（record-replay-io-record）の設計で決める（Q2=A、判断役が選択（PR #761））。
  - script に見える host error が `code`・`message` で尽きるか（`HostError.retryable`、`src/embedding.rs` 610 行を script に見せるか、record に持つか）: 2 本目（record-replay-io-record）の設計で、`AdapterError::Host` と `HostError` を canonical な `host` error へ写す経路を読んで確かめ、要れば `RecordedHostResponse::HostError` に field を足す（crate 内部の型なので公開 API は変わらない。Q3=A、判断役が選択（PR #761））。
  - builtin ごとの `OperationId` の値（`"stdout.write"` のような capability と操作の形か、builtin 名か）: 2 本目以降の配線するスライスで決める（下の「`RecordTarget::Operation` と `OperationId`」）。
  - `Value` から `RecordedValue` への変換とその課金、`ExecutionStarted.mode` の切り替え、`RecordFailure`・`ReplayMismatch` の outcome、output の effect log、capability と budget の再評価、replay の監査の redaction の再適用は後続のスライス（上の表）。
  - §6.2 の「byte数不一致」: §6 の `RecordCompletion` に byte 数の field が無い（request の byte は fingerprint に入る）。response の byte 数をどこに持つかは replay を配線するスライス（record-replay-io-replay）の設計で決める。
  - §6 の「prepareだけが残るentry」（crash recovery）: `ReplayEntry` は completion を必ず持つので、この型では表せない。store から entry を読み込む入口を作るスライス（record-replay-io-replay）で、`Unknown` として扱う形を決める。
  - 暗号化・access control・retention は host の `RecordStore` の実装の責任（§6.1）で、engine は持たない。
- **受入基準**（crate 内の unit test。`src/record.rs` の `#[cfg(test)]`）:
  - RRC-AT-01: 固定の `RecordedHostRequest` 1 つ（`WriteOutput`・試験用の固定の `OperationId`（`OperationId::new("test.write")` など。製品の値ではない）の `Operation`・revision・32 byte の set ID・`String` 1 個）の `deterministic_cbor` の byte 列を手で組んだ期待値と完全一致で比べ、fingerprint が `sha256` に domain separator（末尾 NUL を含む 24 byte）と その byte 列を連結したものと一致する。`call_id`・`index`・`prepared_at` だけが違う 2 つの `RecordIntent` を同じ request から作ると、fingerprint が同じになる。確かめ方: `cargo test record::`。
  - RRC-AT-02: request の field を 1 つずつ変える（operation・target の variant と値・revision・set ID の 1 byte・payload の要素の順・要素の型だけ違う同じ見た目の値（`Int(1)` と `Float(1.0)`、`String("1")`）・`List` の入れ子）と fingerprint が必ず変わる。`Dict` を違う挿入順で作っても、NaN を違う payload の bit で入れても（canonical にしてから入れる）、fingerprint は変わらない。§9.2 の Value の tag（0〜6）を値ごとの期待 byte で確かめる。
  - RRC-AT-03: `ReplayCursor` は operation・call ID・fingerprint・index が一致する entry を順に返し、最後に `finish` が成功する。operation・call ID・fingerprint・index のどれか 1 つを変えた intent では、それぞれ `OperationMismatch`・`CallIdMismatch`・`FingerprintMismatch`・`IndexMismatch` を、食い違ったカーソル位置（0 始まりの消費した entry の数）を `index` に入れて返す。intent は正しく、entry 側の `entry.intent.index` だけを壊した entry 列（例: 2 つ目の entry の index を 0 にした重複）でも、`ReplayCursor` は構築でき、その entry を使う `next` が `IndexMismatch` をそのカーソル位置とともに返す（Q7=A）。
  - RRC-AT-04: `disposition` が `Cancelled`・`Detached` の entry は `NotFinished`、`effect_status` が `Unknown` の entry は `EffectUnknown`、response の無い `ReadInput`・`WallClock`・`Filesystem` の entry は `MissingResponse` になり、response の無い `WriteOutput` の entry は通る。entry を使い切ったあとの `next` は `EntryExhausted`、entry を残した `finish` は `SurplusEntries` になる。
  - RRC-AT-05: encoder を共有している。`RecordedHostRequest`・`RecordedHostResponse` の代表の値（入れ子の `List`・`Dict`、長い `String`、`HostError`）で `audit::cbor::encoded_len` が `encode_to_vec` の長さと一致し、`src/record.rs` に CBOR の header・長さを自前で書く関数が無い（record の encode は `audit::cbor` の `Encode` と、そこにある pub(crate) の helper（main 763415a の `src/audit.rs` 2756〜2793 行の `uint`・`int`・`bytes`・`text`・`array_header`・`boolean`・`null`）だけを使い、CBOR の header・長さを自前で書かない。レビューで差分を読んで確かめる）。`RecordStore` が `dyn RecordStore` として `Arc` に入り `Send + Sync` である（compile で確かめる）。
- **想定の変更規模**: `src/record.rs` 新規 約 300〜500 行（型 約 120、`Encode` の実装 約 120、matcher 約 100、fingerprint 約 20。Q6・Q7 の反映は型の別名 1 行と `next` の比較 1 つで、この幅に収まる）、`src/lib.rs` 1 行、`src/audit.rs` は `cbor` の helper の公開範囲を `pub(crate)` のまま使う（変更 0〜10 行）。テスト 約 250〜400 行。触る仕組みは record の型と encoding の 1 つ。tree と VM のどちらの実行経路にも触らないので、[開発ループ手順書](loop-runbook.md) §14.1 の tree と VM の規則（差分テストへの追加）は当たらない。受入基準 5。
- **触る trust boundary と脅威**: 該当なし。実行の経路にも公開 API にもつながず、B1〜B6（[脅威モデル](threat-model.md) §6）のどれも通らない。record の store が raw の response や secret を持ちうること（§6.1。TM-009・TM-010 の B4・B5 の側）と、replay が capability と budget を bypass しないこと（§6.2、TM-016 の control-plane failure の catch 不可）は、配線するスライス（record-replay-io-record・record-replay-io-replay）の受入基準で扱う。
- **done PR で行う逸脱一覧・未実装範囲の更新**（needs-design issue #766 の判断 Q1=B で設計し直した。下の「判断の記録」の「issue #766 Q1」）: 消す行は無い。未実装範囲の「record/replay」の行の 1 列目（`record/replay`）と 2 列目（§6）は main `42f476a` のまま変えず、§6 全体を未実装として残す（1 列目を「実行経路への配線」などに狭めない）。直すのは 3 列目（備考。main `42f476a` では `—`）だけで、次の内容にする。
  - crate 内部の土台（§6 の型・§9.2 の `request_fingerprint`・§6.2 の strict replay matcher の一部）が `src/record.rs` にあり、どの実行経路にもつながない（record も replay も起きない）。確かめている範囲は RRC-AT-01〜05 に限る。
  - 未実装のまま残るものとして、少なくとも次を名指しする: §6.2 の byte 数不一致の照合（`RecordCompletion` に byte 数の field が無い）と §6 の `prepare` だけが残る entry（crash recovery。`ReplayEntry` は completion を必ず持つ）は record-replay-io-replay へ、§9.2 の Value の tag 7（Error）の `RecordedValue` は record-replay-io-record へ、実行経路への配線は上の表の 2〜6 本目へ延期する（`slices.toml` の 2 本目・3 本目のエントリの直前のコメントと同じ割り当て）。
  - 「少なくとも」と書き、挙げ切ったとは書かない。未実装の範囲の正本は 1 列目の §6 全体で、備考の列挙はその内訳の手がかりである。
  - 備考でも「§6.2 の matcher は実装済み」「§6 の型は実装済み」のような、範囲を限らない書き方はしない（実装済みと書けるのは RRC-AT-01〜05 が確かめる範囲だけ。マニフェスト「現在地の扱い」）。
- **`RecordTarget::Operation` と `OperationId`**（判断役の決定記録の指示で確かめた。main `763415a`）: §9.2 の「capability operation ID」に当たる既存の型は `capability::OperationId`（`src/capability.rs` 92 行。[Capability Model仕様](capability-model.md) §13 の「crate-defined fixed ASCII identifier」、crate root から re-export、`new` は `pub(crate)`）で、今使われている値は `Denial` の `"module.resolve"`（`src/embedding.rs` 1744 行）だけである（`src/` を `OperationId` で grep して、定義・`Denial.operation`・re-export・この 1 箇所）。builtin（`print`・`input`・`now`・fs の 14 個）に当てた `OperationId` の値はまだ無い。別に、監査の `CapabilityDecision.action` は builtin 名である（audit-host-boundary-scope の小節、Q4=A（PR #686））。このスライスは `RecordTarget::Operation` に `OperationId` 型をそのまま入れ、文字列の命名の規則を新しく作らない。CBOR では `as_str()` の text string として encode する。builtin ごとの値を決めるのは配線するスライスで、そのとき `Denial.operation` に出る値と record に入る値を同じにする（同じ operation に 2 つの名前を作らない）。
- **判断の記録**（Q1〜Q7 は判断役が選択（PR #761）。決定記録は PR #761 のコメント。issue #766 Q1 は判断役が選択（issue #766）。決定記録は issue #766 のコメント）:
  - **Q1（分け方）= A**: 判断役が選択（PR #761）。1 本目を crate 内部の土台（型・fingerprint・matcher）にし、6 本に分ける（上の表）。理由: §6・§9.2 が型と byte 列をほぼ決めていて、実行経路にも公開 API にも触らずに golden の byte 列で確かめられ、どの後続の案でも要る部分である（優先順位の表の「再現可能な検証」、原則 8・9、手順書 §14.1）。採らなかった案: B（§5 の `HostBoundary`・`FakeHost` を先に入れる）は、Slice 2 がまだスライスになっておらず、§6・§9.2 だけで確かめられる部分まで止まる。C（2 本目に公開の入口・2 つの outcome・effect log・redaction の再適用をまとめる）は §14.1 の「触る仕組みは 1 つまで」と受入基準 5 以内に収まりにくい。
  - **Q2（`RecordedHostRequest` の形）= A**: 判断役が選択（PR #761）。§9.2 が別々に挙げる operation の stable ID と「host function ID または capability operation ID」を、`HostOperation` と `RecordTarget` の 2 つの field にする（§9.2 の列挙の順。原則 5・8）。tag 7（Error）は作らず番号を空けるが、その理由は `Value` に対応が無いことではない（`Value::Error` はある）。§9.2 が Error の field の形を決めておらず、変換は 2 本目の範囲だからである（実装範囲 3、範囲外）。`RecordTarget::Operation` は既存の `OperationId` を使う（上の項）。採らなかった案: B（2 つを 1 つの enum に畳む）は builtin を足すたびに tag が増え、fingerprint の byte 列の規則が広がる（原則 8）。
  - **Q3（`RecordedHostResponse` の error）= A**: 判断役が選択（PR #761）。script に返す canonical な error（写したあとの形）を持つ（原則 5「同じ外部応答から同じ結果」、§4.6）。main でも `AdapterError::Host` は sanitized な canonical `host` error へ写してから script に見せる（`src/capability.rs` 363〜366 行）ので、replay で写像をやり直さずに済む。`HostError.retryable` を持つかは 2 本目で確かめる（範囲外）。採らなかった案: B（host の内部の文言を持つ）は host の内部の文言が store に残り、replay の側にも写像が要る（優先順位の表の「一貫した意味論」「小さく監査可能な中核」）。
  - **Q4（`ReplayMismatch` と `RecordStoreError` の区別）= A**: 判断役が選択（PR #761）。§6.2 が挙げる食い違いを kind ごとに区別する（実装範囲 6・7）。§15.2 の「1 つ変えると必ず ReplayMismatch」を種類ごとに確かめられ、host が止まった理由を読める（原則 6・7・9）。どの kind も catch 不能の terminal に写すだけで script から見える挙動は増えない（§4.6）。採らなかった案: B（kind を持たない 1 つの値）は受入基準を種類ごとに確かめられない。
  - **Q5（公開範囲）= A**: 判断役が選択（PR #761）。crate 内部（`pub(crate)`）にとどめる。使い道の無い公開 API を先に出さず（原則 8）、公開の入口と outcome は 2 本目で決める。前例は audit-strict-cbor-c1 の encoder（`src/audit.rs` 2666 行の `pub(crate) mod cbor`）。§6 の `pub` は目標の形で、未実装範囲の「record/replay」の行が残るので後退ではない。採らなかった案: B（先に `pub` にする）は配線の前に公開の型が固まり、呼び出し元の無い公開面が増える。
  - **Q6（`prepared_at`・`completed_at` の型）= A**: 判断役が選択（PR #761）。crate 内部に `type MonotonicTick = u64` を置き、`MonotonicInstant::as_nanos()` の値を入れる（実装範囲 1）。理由: §6（`RecordIntent.prepared_at`・`RecordCompletion.completed_at`）と §3.1（`DeterminismInput.monotonic_clock`）は型名を `MonotonicTick` としており、§9.2 は `MonotonicInstant` を opaque な u64 nanosecond tick として encode し、clock instance ごとの識別子は実行ごとに変わる値なので encode しないと決めている（原則 5）。A はこの 2 つにそのまま合い、§6 の目標の章は変えない。main `97d2c01` で確かめたこと: `MonotonicInstant` は private の `clock_id: u64` と `ns: u64` を持ち、`as_nanos()` が u64 を返す（`src/budget.rs` 72〜87 行）。`MonotonicTick` という型は `src/` に無い（`MonotonicTick` で grep して 0 件）。どちらの案でも値は fingerprint にも matcher の比較にも入らない（§9.2、実装範囲 6 の調べる順）。採らなかった案: B（`budget::MonotonicInstant` をそのまま持つ）は record の時の clock instance の識別子を record の値に持ち込む。その値は replay の側の clock では意味を持たず、§9.2 が encode から外した値である。store から読み戻す側では clock 無しに `MonotonicInstant` を組み立てる入口を `budget` に足すことになり、`ConfigError::ForeignClock` で clock domain を型で縛る今の作り（`src/budget.rs` 68〜70 行のコメント）を緩める（原則 8）。
  - **Q7（`IndexMismatch` の「位置」と entry 側の index の欠番・重複）= A**: 判断役が選択（PR #761）。「位置」はカーソル位置（0 始まりで消費した entry の数）とし、`next` は `intent.index` をカーソル位置と `entry.intent.index` の両方と比べ、どちらが食い違っても `IndexMismatch` を返す。`ReplayMismatch.index` にはカーソル位置を入れる（実装範囲 6、RRC-AT-03）。理由: §6.2 は不一致を catch 不能の `ReplayMismatch` とし、§6 は index の一意性を store の約束としているが、store は host が実装するもの（§6.1）で、engine の側がその出力を確かめずに信じる理由は無い（優先順位の表の「構造化された停止・失敗」「再現可能な検証」）。消費する entry ごとに 3 つの値が揃うことを確かめるので、欠番・重複・並び替えはその entry を使う時点で必ず `IndexMismatch` になり、使われずに残った entry は `finish` の `SurplusEntries` が拾う。調べる順（Q4=A）も kind の数も `ReplayCursor` の入口の形も変わらず、受入基準は 5 のまま（手順書 §14.1）。`ReplayCursor` は main に無い（`src/` を grep して 0 件）ので、今の実装の挙動に触れる主張は無い。採らなかった案: B（構築時に 0..n-1 の連続を検証して `new` を `Result` にする）は、`new` が失敗する入口と、実行が始まる前の失敗を何に写すか（`ReplayMismatch` の terminal か設定の error か）という 3 本目（record-replay-io-replay）の「entry を渡す入口」「`ReplayMismatch` の outcome」の判断を 1 本目で先に縛る。検出できる壊れ方は A と同じである。C（カーソル位置との比較だけにし、entry の検証は 3 本目へ送る）は entry の index を確かめない matcher を「strict replay matcher」として ready にすることになり、壊れた store 出力を 1 本目の受入基準で確かめられない（A の追加は比較 1 つと test 1 つ）。
  - **issue #766 Q1（done PR での未実装範囲の「record/replay」の行の書き方）= B**: 判断役が選択（issue #766）。実装 PR #765（head `8e752f4`）は、未実装範囲の「record/replay」の行の 1 列目を base（`42f476a`）の §6 全体から「実行経路への配線」に狭め、crate 内部の型・fingerprint・matcher を実装済みと書いた。しかし (a) §6.2 の byte 数不一致を `ReplayCursor::next` が調べない、(b) §9.2 の Value の tag 7（Error）が `RecordedValue` に無い、(c) §6 の `prepare` だけが残る entry を `ReplayEntry` で表せない、の 3 点が未実装のまま正本のどの行にも残らず、審査役が原則 9・「現在地の扱い」の疑い（悪化）とした（PR #765 の審査コメント。loop-guard §4.3）。選んだ形: 1 列目は §6 全体のまま残し、備考だけを直す（上の「done PR で行う逸脱一覧・未実装範囲の更新」）。実装範囲・受入基準・公開範囲は変えない（`src/record.rs` の実装はそのまま使える）。理由: 正本に「満たしている」と書けるのは再現可能なテストで裏付けたものだけで（原則 9、「現在地の扱い」、優先順位の表の「再現可能な検証 ＞ 根拠のない主張」）、B は 1 列目に「実装済み」の主張を足さないので、裏付けの無い主張が入る余地が無い。控えめに書く側のずれは守りを弱めない。この小節がもとから書いていた「消す行は無い。備考を直す」の字義どおりでもある。documentation-guide の「表に行があることが『残っている』ことを表す」とも、record/replay がどの実行経路にもつながっていない今の状態とも食い違わない。採らなかった案: A（1 列目を配線と (a)(b)(c) の名指しに書き直し、「(a) を除く照合は実装済み」のように範囲を限る）は、正しさが「§6・§6.1・§6.2・§9.2 の条件を挙げ切れたか」に掛かり、挙げ漏れが 1 つあれば同じ疑いを繰り返す（§6.1 の byte 数を `RecordCompletion` へ保存する条件のように、§6 の型に無いものがほかにもありうる）。C（(a)(b)(c) をこのスライスで実装する）は §6 の目標の型の変更と §9.2 が決めていない Error の形という spec に無い判断を 1 本目で先に縛り、Q2=A と範囲外で 2・3 本目に回した判断と食い違う（原則 8、手順書 §14.1）。
    - 設計し直した時点の事実（main `42f476a`）: 未実装範囲の「record/replay」の行は `| record/replay | §6 | — |`（本書 53 行）。`slices.toml` の record-replay-io-record のエントリの直前のコメントは `Value::Error` の tag 7 の形を、record-replay-io-replay の直前のコメントは §6.2 の byte 数の比較と `prepare` だけが残る entry の扱いを、それぞれのスライスで決めると書いている。(a)(b)(c) が PR #765 の実装に当たること（`ReplayCursor::next` は byte 数を見ず `RecordCompletion` に byte 数の field が無い、`RecordedValue` は tag 0〜6 だけ、`ReplayEntry.completion` は `Option` でない）は、判断役が PR #765 head `8e752f4` の `src/record.rs` で確かめた（issue #766 の判断のコメント）。main には `src/record.rs` が無いので、この設計し直しは今の実装の挙動に触れる主張を足さない。

### Slice 5: audit core

- schema version 1、logical journal、sequence、BudgetCharged集約、redactionを実装
- nonblocking sink、ack/retry、reentrancy guard、fail-closed、emergency Terminal slotを実装
- execution-controlのyield/resume/terminalへeventを接続

#### A-1 実装スライス（tree engine、opt-in）

Slice 5 の最小縦切り（A-1）を tree engine にのみ実装した時点の、仕様に対する逸脱と
未実装範囲を記録する。これは一時的な実装状態であり、仕様（本章 §1〜§13）が正本である。

- **opt-in（§1.1 からの逸脱）**: A-1 では監査 sink を `EngineBuilder::audit_sink` で設定した
  ときだけ監査が有効になる。sink 未設定時は監査 event を一切 emission せず、既存挙動と
  bit-identical。§1.1 が規定する sink 必須ポリシー（`ConfigError::AuditSinkRequired`）は、
  CLI 側の sink 構築が整う後続スライスへ延期する。
- **emission する event**: `ExecutionStarted`（sequence 0、最初の semantic work の前に ack 待ち）、
  `Terminal`（各 terminal commit 点で 1 件、最後の event）、`BudgetCharged`（§7.3 の集約、
  Started と Terminal の間）、および host-call lifecycle の 3 event（`HostCallStarted` /
  `CapabilityDecision` / `HostCallFinished`、§7.2/§8）、および yield/resume lifecycle の 2 event
  （`Yielded` / `Resumed`、§7.2 tag 5/6）。host-call 3 event は filesystem builtin
  （`read_file` / `read_lines` / `write_file` / `append_file`、tree 唯一の host-call 境界）で
  emission する。`Yielded` / `Resumed` は tree evaluator の slice 境界で emission する（下記
  「yield/resume lifecycle 2 event を tree backend で emission」）。backpressure 由来の yield も
  B-1 で facade の poll driver に配線済み（下記「`AuditBackpressure`-yield 配線」）。これで §7.2 の
  8 event 型が tree backend で emission される。
- **`capability_policy_hash` を実配線（§7.1）**: `ExecutionStarted.capability_policy_hash` には、
  実行を認可した frozen `CapabilitySet` の決定的な相関 ID（`CapabilitySet::id()` の 32 byte）を
  載せる。これにより deny-by-default（空 set）と stdout/filesystem/exit 等を grant した実行を監査上
  区別できる。`redaction_policy_id` は redaction 本体が未実装のため A-1 では安定の既定値のまま。
- **tree-only backend 境界（§2.1/§7.1）**: A-1 の run 経路には backend dispatch が無く、常に tree
  evaluator で実行する。`ExecutionStarted.backend` が実行実体と食い違わないよう、監査 sink と
  `Backend::VmExperimental` を同時に設定した engine の build は `ConfigError::AuditSinkWithExperimentalBackend`
  で拒否する。VM の監査 wiring は Slice 6（VM conformance）へ延期する。
- **fail-closed（§10.1）**: Started が ack されるまで script/import work を開始しない。ack は
  §10 の規則どおり、submit した exact な `execution_id` と連続 `sequence`（Started なら 0）を指す
  ものだけを受理し、別 execution の ack / gap / 未送信 sequence の ack は protocol 違反として
  fail-closed にする。Started の ack 失敗（`Failed` / 不正 ack / A-1 では起きない `Pending`）では
  emergency slot へ `Terminal(AuditFailure)` を append し、script work を一切行わない。実行後の
  `Terminal` の配送失敗（`Failed` / 不正 ack）も fail-closed にし、journal 上の Terminal は確定
  済み（§8 規則10）でも監査は成立していないため success な outcome を返さない。いずれの場合も
  監査付き入口 `Engine::run_audited` は success ではない `AuditedOutcome::AuditFailed` を返す。
  既存の `ExecutionOutcome` enum は変更せず、`AuditFailure` を `InternalFailure` へ畳まない
  （監査失敗は追加型 `AuditedOutcome` でのみ surface する）。
- **Terminal 配送失敗後の language-state は rollback しない（§10.1 からの逸脱、A-1）**:
  tree engine では Completed/Exited の language-state commit が評価器内（`run_slice` →
  `finalize_session(true)` → `commit_submission`）で、Terminal を sink へ配送する前に確定する。
  このため実行後の `Terminal` 配送が失敗して `AuditedOutcome::AuditFailed` を返したときでも、
  **完了済み script の context 変更（binding 等）は commit されたまま残り、roll back されない**。
  journal 上の唯一の Terminal も `AuditFailure`/`context_committed: false` へは書き換えず、確定済みの
  `Completed`/`context_committed: true` のまま（§8 規則10: started execution は配送結果に関わらず
  確定した Terminal を 1 件だけ持ち、§10 のモデルはその実 Terminal の再配送であって `AuditFailure`
  への書き換えではない）。fail-closed の要件（success を返さない）は満たすが、host は
  `AuditFailed` を受け取った context を**再利用してはならない**（完了 script の変更が観測され得る）。
  監査確定を跨いで言語トランザクションを rollback 可能に保つ §10.1 本来の挙動は、retry/backpressure
  基盤が入る後続スライスへ延期する。
- **timestamp は monotonic tick（§7.1 の簡略）**: A-1 では envelope の `timestamp.unix_nanoseconds`
  に、注入された wall/unix `AuditClock` ではなく request の monotonic clock（`request.clock.now()`）の
  ns を流用する。順序の正本は `sequence` であり `timestamp` は非正本（§7.1）なので影響は限定的だが、
  値は unix 時刻ではなく monotonic tick である。専用 `AuditClock` の注入は後続スライスへ延期する。
- **BudgetExceeded resource は原本を保持（§7.2）**: `control_stop_to_error` が細粒度の
  `BudgetResource` を粗い `ErrorKind` へ縮約するため、監査付き経路では評価器が縮約前に退避した
  原本 resource を `Terminal(BudgetExceeded(resource))` に載せる（原本が無い場合のみ `ErrorKind`
  から粗く復元する）。これにより String/Source/I-O 系の細分 resource も §7.2 どおり記録される。
- **host-call lifecycle 3 event を tree backend で emission（§7.2/§8/§11、A-1 の逸脱を明記）**:
  filesystem host-call 境界（tree 唯一の host-call）で `HostCallStarted` → `CapabilityDecision`
  → `HostCallFinished` の triple を emission する。実装上の逸脱は次のとおり。
  - **deferred post-run drain**: triple は `BudgetCharged` と同じく実行中に評価器へバッファし、
    監査付き facade（`run_audited_inner`）が Started と Terminal の間で drain して emission する。
    A-1 facade は 1 回の `execute_program` 内で script 全体を同期実行し、mid-execution の sink
    round-trip 配線を持たないため、`BudgetCharged` が確立した deferred モデルに合わせる。
  - **§8 規則5/6 の timing を延期**: 外部 filesystem 効果は `dispatch_fs` 内で同期完結し、drain
    時点では効果も response も既に確定している。したがって allow decision ack 前に外部効果を
    止める（規則5）・`HostCallFinished` ack 前に response を script へ露出させない（規則6）という
    timing は A-1 では満たせず、retry/backpressure スライスへ延期する。A-1 が満たすのは triple の
    論理順序（規則3）、deny-path の pair/triple（規則4、Deny/Denied/`effect_status=None`）、
    operation_id/call_id の 0 始まり単調・triple 内再利用、journal/sink の fail-closed である。
  - **§11 reserve は drain 時の容量チェック**: host call 開始前の atomic reserve（規則8 相当）は
    A-1 では pre-effect reservation ではなく、drain 時に `AuditJournal::can_reserve_host_call()`
    で「`HostCallStarted`（1 event / ≤60 KiB）＋ close reserve（2 events / 128 KiB）」が通常枠へ
    収まるかを triple ごとに確認し、収まらなければ triple を 1 件も出さず
    `AuditFailure::BudgetExceeded` にする。外部効果自体を reserve 失敗で拒否する faithful 実装は
    規則5/6 と同じ後続スライスへ延期する。1 execution の未完了 host call は tree の同期実行で
    最大 1 個なので close reserve も最大 1 組（§11）。
  - **tree-only / payload は leak-free プレースホルダ**: VM への配線は Slice 6 へ延期し、
    tree/VM 差は既知の受容済み差分とする。payload（`request` / `resource` / `response`）は
    redaction 本体未実装のため原本 byte 長だけを `Omitted` で載せ、生 path/body は漏らさない
    （§9 既定）。`error_code` は安定 `ErrorCode` 文字列であり script 可視 message は載せない。
- **yield/resume lifecycle 2 event を tree backend で emission（§7.2/§8 規則7/8/9、A-1 の逸脱を明記）**:
  tree evaluator の slice 境界（`run_slice`）で `Yielded { reason, poll_index, usage }`（tag 5）と
  `Resumed { previous_reason, poll_index, usage }`（tag 6）を emission する。実装上の決定・逸脱は
  次のとおり。
  - **per-step drain（B-1 で poll driver 化、旧 deferred post-run drain から移行）**: `Yielded`/
    `Resumed` は `BudgetCharged`・host-call triple と同じく実行中に評価器へ buffer する。B-1 で
    監査付き driver を同期 loop（`run_transactional`）から **facade 内の単一 execution poll driver**
    （`run_audited_driver`）へ移行し、1 poll ステップ（`run_slice` 1 回）ごとに評価器 buffer を
    従来 drain 順で `AuditDelivery` 経由で submit する（§10.2 の sink round-trip を実行中に行うため）。
    drain 順は「host-call triple・`Yielded`/`Resumed`・slice 境界で flush した `BudgetCharged` を
    発生した temporal 順に並べた 1 本の列」→ accumulator に残る `BudgetCharged`（per-slice flush）→
    `Terminal`。B-1 時点では host-call triple と `Yielded`/`Resumed` を別 buffer から「host-call 群 →
    yield/resume 群」の固定順で drain しており、resume 後の slice で起きた host call が対の `Resumed`
    より前に配送されて §8 規則8 に反していた（yield と host call が同じ実行で起きる場合だけ）。B-2 で
    評価器 buffer を 1 本にまとめて修正した（下記「B-2 実装スライス」）。backpressure が一度も起きない実行では、per-step drain の envelope
    列は旧 post-run 一括 drain と完全一致する（評価器 buffer を同じ順で引くため。既存
    `tests/audit_yield_resume.rs` / `tests/audit_core.rs` を無改変で緑に保つ回帰条件で固定）。
  - **実 yield を起こす slice fuel の橋渡し（D3）**: 監査付き run 経路（poll driver）は
    従来 `run_slice(u64::MAX)` で単一 slice だったため監査下で実 yield が起きなかった。
    `EngineBuilder::audit_slice_fuel` で小さい slice fuel を与えると監査付き実行が複数 slice へ
    分かれ、文/反復境界で実 `Yielded(SliceFuelExhausted)` が起きて 2 event が流れる。既定（未設定＝
    `u64::MAX`）は従来挙動そのもので、観測結果・出力 byte 列・課金は不変。sink 無し経路
    （`run_guarded`）は常に `u64::MAX` で、この knob の影響を受けない（§1.1 opt-in・非破壊）。
  - **§8 規則7/8/9 を満たす**: 規則7（flush-before-Yielded）は各 yield 境界で budget accumulator を
    flush し、その slice ぶんの `BudgetCharged` を同 slice の `Yielded` より前へ確定させる。規則8
    （Resumed-before-work）は次 slice 先頭で、`run_driver` を呼ぶ前（まだ 1 文も実行していない）に
    `Resumed` を buffer する。規則9（Terminal last）は従来どおり facade が全 deferred buffer を
    drain した後に `Terminal` を append する。`poll_index` は execution ごとに 0 始まり単調
    （`checked_add` で overflow fail-closed）で、1 回の yield/resume pair の `Yielded` と `Resumed`
    は同じ値を共有し、`Resumed.previous_reason` は対の `Yielded.reason` と一致する。
  - **yield-cause → `AuditYieldReason` 写像**: `SliceFuelExhausted`（主経路・テストで実際に起きる）/
    `HostCallPending { call_id }`（cooperative host-call、A-1 同期経路では Ready フォールバックのため
    実際には起きないが写像は定義）/ `ExplicitYield`（型として写像、未 trigger）を純粋関数で写す。
    `AdmissionQueued` / `SchedulerPreempted` / `HostPaused` は engine-poll 経路（sink を持たない）
    でのみ生じるため、写像は定義するが A-1 監査付き facade では emission しない（下記）。
    host pause は `Yielded { reason: HostPaused }`・resume は `Resumed { previous_reason: HostPaused }`
    へ写すが、`HostPaused` を script 可視の公開 `YieldReason` へは追加しない（§8）。
  - **tree-only / VM 未配線**: VM には scheduler/pause 経路が無く、yield/resume emission は tree-only。
    tree/VM 差は既知の受容済み差分（Slice 6 で解消予定）。
  - **mapped-but-not-emitted（engine-poll 経路）**: `AdmissionQueued` / `SchedulerPreempted`
    / `HostPaused` の yield は `engine.rs::poll`（sink を持たない alpha facade）でのみ生じる。
    監査付き driver（facade の poll driver）は slice-fuel yield と backpressure yield を起こすが、
    これら 3 reason は起こさないため emission されない。sink-bearing な scheduler/pause 経路の配線は
    後続スライスへ延期する。
- **`AuditBackpressure`-yield 配線（§10/§10.2、B-1、実装済み）**: audit sink が batch を
  `AuditSubmit::Pending` にしたとき、facade の poll driver（`AuditDelivery::deliver`）が execution を
  実際に `Yielded(AuditBackpressure)` へ遷移させ、ack（同一 `Arc` batch の再送で Ack される、または
  `AuditTicket::try_take`）で `Resumed{previous_reason: AuditBackpressure}` へ resume する。§10 の
  「次回 `ExecutionHandle::poll` が `try_take` して再開」は、A-1（tree-only・facade 内 driver）では
  **facade の poll driver が round-trip を担う**形で実現する（scheduler engine は sink を持たない。
  公開 `YieldReason::AuditBackpressure` は facade driver 経由で returnable な公開 variant になり、
  scheduler engine 側で返すのは E10 統合後）。backpressure は sink 応答由来で評価器の意味論
  （`SliceOutcome`）を跨がず、`Yielded`/`Resumed` の poll_index 発番・pair 共有は評価器の単一
  `poll_index` カウンタに乗る（driver 独自カウンタなし）。backpressure yield が SliceFuel yield の
  event 配送中に起きるとネスト（外側 SliceFuel の Resumed はまだ）するため、外側 yield の pair 情報を
  退避し backpressure Resumed 後に復元する。各 poll ステップ先頭で cancel→deadline を `try_take` より
  **先に** checkpoint し（§4.6 linearization）、永続 `Pending` のまま deadline へ達した場合は
  `AuditFailure::BackpressureDeadline` の terminal にして script の `Deadline` より優先する（§10.2、
  「実行結果は成功だが監査が欠ける」状態を作らない）。公開 API の破壊的変更は
  `YieldReason::AuditBackpressure` / `AuditFailure::BackpressureDeadline` の追加（additive）で、
  `language_revision` bump は無い（既存 tag 5/6 + 既存 `AuditYieldReason::AuditBackpressure`）。§10.2 の
  audit drain queue byte 会計（per-execution 1 MiB / engine 全体 16 MiB・`AuditBudget.max_pending_bytes`
  消費）は B-2 へ分離（sink-Pending 由来の backpressure だけ先行）。これにより §15.3 の受入基準
  「永続 Pending で script が成功扱いにならず AuditFailure terminal になる」が sink-Pending 経路で
  満たされ、§15.3「Yielded と Resumed が交互に対応し audit backpressure を区別できる」も
  `AuditYieldReason::AuditBackpressure` の Yielded/Resumed pair で満たされる（`tests/audit_backpressure.rs`）。
- **未実装（意図的に含めない）**: redaction policy 本体のうち body allow-list Reveal（§9、R-1b。既定 policy の
  redaction tree R-1a は下記「R-1 実装スライス」で実装済み）、
  strict deterministic CBOR（§9.2、A-1 の
  `encoded_bytes` は naive 推定で後で差し替え可能に隔離）、record/replay（§6）、VM の変更、§10.2 の
  audit drain queue byte 会計のうち engine 全体の上限（per-execution 上限は B-2 で実装済み。下記「B-2 実装スライス」）。`AdmissionQueued` / `SchedulerPreempted` / `HostPaused`
  の yield emission（engine-poll 経路に sink が無い、上記）も後続スライスへ延期する。

#### B-2 実装スライス（tree engine、opt-in、audit drain queue byte 会計）

> 状態: **実装済み**（2026-10-20、tree backend・opt-in）。実装上の注記は本小節末尾「実装上の注記」を参照。

B-1 は sink の `Pending` 応答に由来する backpressure だけを配線し、§10.2 の
「audit drain queue の byte 上限」は消費していない（`AuditBudget.max_pending_bytes` は未使用）。
B-2 はこの byte 会計を tree engine の監査付き poll driver へ入れる。仕様（§10.2・§11）が正本であり、
以下は B-2 時点の実装範囲と逸脱の記録である。

- **drain queue の定義**: execution の audit drain queue を「生成済みだが sink の ack を
  まだ得ていない通常 event の encoded byte 合計」と定義する。A-1/B-1 の実装では次の 2 つの和になる。
  1. 評価器 buffer（host-call triple・`Yielded`/`Resumed`・確定済み `BudgetCharged`）にあり、
     journal へまだ append していない event。
  2. journal へ append 済みで、sink の ack をまだ得ていない in-flight batch（現在は 1 envelope/batch
     の同期 deliver なので高々 1 batch）。

  既定 slice fuel（`u64::MAX`）では script 全体が 1 slice で走り、評価器 buffer は terminal まで
  flush されない。B-2 の主目的は、この buffer の無制限な成長を §10.2 の上限で抑えることである。
  `ExecutionStarted` と `Terminal` は queue 会計の対象外とする（Started は最初の work の前に ack 待ち、
  Terminal は §10.1 の専用 reserve を使うため）。`BudgetCharged` は accumulator 内の未確定集約
  （256-charge cut 前）を数えず、確定 event として buffer へ移った時点で数える（未確定集約は
  (resource, reason) ごとに 1 件で有界）。

- **上限判定の位置**: 評価器は event を buffer へ積むたびに queue byte を加算し、既存の slice fuel
  判定と同じ **トップレベル driver の文/反復境界**（`run_driver` の `can_yield && …` 判定と同じ位置）で
  `queue_bytes >= max_pending_bytes` を判定する。達していれば slice を終えて crate 内部の
  `SliceOutcome::YieldedAuditQueue` を返す。式の途中、および関数呼び出し・callback の本体
  （`drive_call_body`、`can_yield = false`）の中では yield しない（tree は Rust 再帰スタックを
  保存できないため。§4.2・[実行予算・協調実行仕様](execution-control.md) Slice 3 PR-d と同じ制約）。
  したがって上限は「トップレベル境界で判定する soft limit」である（下記「逸脱」）。

- **前進保証**: 判定は **その slice で 1 文以上実行した後** にだけ行う。resume 直後（`Resumed` を
  buffer した直後）の境界では判定しない。これにより `max_pending_bytes` がどんな値（0 や
  `Resumed` 1 件より小さい値を含む）でも、yield と resume だけを繰り返して 1 文も進まない livelock は
  起きない。`max_pending_bytes = 0` は「トップレベルの 1 文ごとに flush する」設定として有効であり、
  config error にはしない。

- **yield と event 順序**: queue 上限による yield は §10.2 どおり
  `Yielded { reason: AuditBackpressure }` として記録する（新しい `AuditYieldReason` や
  CBOR tag は追加しない）。sink が即 Ack する場合も必ず `Yielded`/`Resumed` の pair を出す
  （§8: yield は必ず監査される）。順序は SliceFuel yield と同じ規律に従う。
  1. §8 規則7: budget accumulator を flush し、その slice ぶんの `BudgetCharged` を `Yielded` より前に置く。
  2. `Yielded(AuditBackpressure)` を評価器の単一 `poll_index` カウンタで発番する（driver 独自カウンタなし）。
  3. driver は `flush_events` で buffer を全量 deliver する（sink が `Pending` なら B-1 の round-trip に入る）。
     flush 完了時に queue は 0 へ戻る。
  4. 次の `run_slice` 先頭で `Resumed { previous_reason: AuditBackpressure }` を buffer する（§8 規則8）。

  queue 由来か sink `Pending` 由来かは event 上は区別しない（どちらも `AuditBackpressure`）。

- **単一 event が上限を超える場合**: 特別扱いしない。flush 完了で queue は必ず 0 へ戻るため、
  `max_pending_bytes` を超える event が 1 件あっても、次のトップレベル境界で yield・flush して前進する
  （進行不能にはならない）。event 単体の size 検査は従来どおり journal 側（`EventTooLarge` /
  `BudgetExceeded`、§11）に任せ、`EventTooLarge` を queue 上限の意味では使わない。

- **byte の測り方**: queue byte は journal の会計と同じ推定関数で測る（§9.2「予算 byte counter が
  別実装の size 推定を持つことを禁止」）。評価器 buffer の event はまだ envelope ではない（sequence 未確定）
  ため、`audit::estimate_encoded_bytes` を「envelope 固定部（`language_revision` に依存、sequence に
  非依存）＋ `estimate_event_bytes(event)`」の 2 部品へ分解し、journal と queue の双方がこの同じ部品を
  使う。現行 naive 推定は sequence に依存しないので、push 時の計上値は append 時の journal 計上値と
  一致する。

- **engine 全体 16 MiB の延期**: B-2 は **per-execution の上限（`max_pending_bytes`）だけ**を
  実装する。engine 全体の 16 MiB 上限は、複数 execution で共有する queue 会計の持ち主と、上限で
  yield した execution を起こす wake 経路が scheduler（E10 統合）と不可分なため、後続スライスへ延期する。

- **設定経路**: facade は既定で `AuditBudget::default()`（`max_pending_bytes` = 1 MiB）を使う。
  公開 builder setter は追加しない。境界テストのため、`EngineBuilder` に `#[doc(hidden)] pub` の
  shim `audit_budget_for_test(AuditBudget)` を置く（`link_for_repl` / `run_for_repl` と同じ扱いで、
  公開契約は増やさない）。shim は内部で `AuditBudget::validate()` を呼び、不正値なら panic する
  （テスト専用のため）。注入された budget は facade の `AuditJournal::open` と queue 判定の双方に使う。

- **opt-in・非破壊**: sink なし経路（`run_guarded`）は queue 会計を一切行わず、観測結果・出力 byte・
  exit code は不変。sink あり経路では、queue が一度も上限に達しない実行の envelope 列は B-1 と
  完全一致する。新しい公開型・CBOR tag・`language_revision` の変更はない。
  **sink あり経路での挙動変化**: 既定 budget（1 MiB）でも、トップレベル境界までに 1 MiB 超の event を
  溜める script では、envelope 列の途中に `AuditBackpressure` の `Yielded`/`Resumed` pair が入る
  （queue 上限到達は backpressure の一種）。opt-in 経路内の変化であり alpha として受容する。

- **逸脱（B-2 時点で残るもの）**:
  - **関数呼び出し・callback の中では上限が効かない**。判定はトップレベル境界だけなので、例えば
    `main()` の 1 文の中で多数の host call を行うと、`main()` から戻るまで queue は上限を超えて
    溜まり続ける。超過量は host-call 回数 budget（`BudgetConfig::standard` で `max_host_calls`
    = 10,000、event 最大約 3 万件）で有界だが、1 MiB を大きく超え得る。根本対策（関数内 yield、
    または §11 の host call 開始前 reserve）は B-2 の範囲外。
  - engine 全体 16 MiB の未実装。同一 `Engine`（`Send + Sync`、`run_audited(&self, …)`）を複数 thread
    から同時に `run_audited` した場合の合計は束縛しない。
  - byte 数は naive 推定。§9.2 strict CBOR へ差し替えると sequence/timestamp の encode 長が値依存に
    なり、push 時点（sequence 未確定）では正確な長さが分からない。その時点では §11 の size pass と
    同じく「sequence を最大長とみなした上限値」で queue へ計上する。差し替えで yield が起きる位置が
    変わり得るため、回帰テストの期待値を更新する。
  - 公開 setter（`EngineBuilder::audit_budget`）と `ConfigError` への `AuditConfigError` 接続は、
    sink 必須化（§1.1）のスライスへ延期する。

- **変更箇所**:
  - `src/eval.rs`: audit drain queue 計器（`AuditQueueMeter`。buffer への push 時に加算、sink の ack 時に
    減算）、`max_pending_bytes` の保持（`set_audit_queue`、計器が無い経路では計上・判定なし）、
    トップレベル文/反復境界での判定（slice 内で 1 文以上実行済みの場合のみ）、
    `SliceOutcome::YieldedAuditQueue`、`audit_yield_reason_from` の写像追加
    （→ `AuditYieldReason::AuditBackpressure`）。host-call triple 用と yield/resume 用の 2 本の buffer を
    temporal 順の 1 本（`audit_events`）へ統合（下記「実装上の注記」）。
  - `src/builtin.rs`: 変更なし（`push_host_call_events` 経由で計上される）。
  - `src/budget.rs` / `src/audit.rs`: `BudgetChargeAccumulator` が確定済み（256-charge cut 済み）分の
    event byte 合計を保持し、`BudgetLedger::audit_finalized_charge_bytes` で queue 判定へ渡す。
  - `src/audit.rs`: `estimate_encoded_bytes` を envelope 固定部（`estimate_envelope_overhead_bytes`）＋
    event 本体（`estimate_event_bytes`、`pub(crate)`）へ分解。`max_pending_bytes` の doc コメントを更新。
  - `src/embedding.rs`: `run_audited_driver` で計器を張り、`YieldedAuditQueue` を `continue` 扱いにする。
    `flush_events` は temporal 順の 1 本の列を deliver し、各 event を ack 時に queue から外す（in-flight を
    含む）。flush 後に queue が 0 に戻ることを debug assert。`EngineBuilder::audit_budget_for_test` shim と、
    注入 budget の `AuditJournal::open` への受け渡し。
  - `src/engine.rs`: engine-poll 経路の `SliceOutcome` 写像に `YieldedAuditQueue` を追加（計器を張らない
    ので到達しないが、到達時は通常の slice 境界 yield と同じ扱い）。

- **受入基準（B-2）**:
  - **B2-AT-01**: `max_pending_bytes` を小さく注入し、**トップレベルのループから** host call を多数行う
    script を監査付きで実行すると、上限到達の境界で `Yielded{AuditBackpressure}` →
    `Resumed{AuditBackpressure}` の pair が出る。sink が即 Ack する場合も pair が出る。pair は
    poll_index を共有し、`Resumed.previous_reason` は対の `Yielded.reason` と一致する（§15.3）。
  - **B2-AT-02**: 上限到達時に queue の event が捨てられたり上書きされたりしない。sequence は 0 から
    gap・重複がなく、host-call の triple がすべて揃う（§10.2「queueを捨てない」・§15.3）。
  - **B2-AT-03**: §8 規則7（`BudgetCharged` が `Yielded` より前）・規則8（`Resumed` が次の work より前）・
    規則9（Terminal が最後）を満たす。
  - **B2-AT-04**: queue 上限 yield と sink `Pending` が重なる場合（queue 上限で flush 中に sink が
    `PendingThenAck` を返す場合）も、pair が交互に正しく対応し、最終的に Completed になる。
  - **B2-AT-05**: queue 上限 yield 中の flush で sink が `PendingForever` を返し deadline に達した場合は、
    `AuditFailure::BackpressureDeadline` になる（script の Deadline より優先、§10.2）。
  - **B2-AT-06**: 単一 envelope が `max_pending_bytes` を超える設定（`max_pending_bytes = 0` を含む）でも、
    進行不能にならず各トップレベル境界で yield・flush して Completed になる。yield/resume だけを
    繰り返す livelock が起きない（前進保証）。
  - **B2-AT-07（非破壊）**: 既定 budget（1 MiB）で既存の `tests/audit_core.rs` /
    `tests/audit_hostcall.rs` / `tests/audit_yield_resume.rs` / `tests/audit_backpressure.rs` が
    無改変で緑。sink なし経路の出力 byte・exit code が不変。既存テストが上限に到達して期待値が
    変わる場合は、実装を止めて報告する。
  - **B2-AT-08（決定性）**: 同じ script・同じ注入 budget・同じ sink 応答列では、yield が起きる位置と
    envelope 列が 100 回の実行で一致する（§15.1 の部分適用）。
  - **B2-AT-09（関数内 soft limit）**: 関数本体の中で多数の host call を行う script では、関数の中では
    yield せず、関数から戻った後のトップレベル境界で yield する。その間 event は欠落せず、
    sequence・triple の完全性（B2-AT-02 と同条件）を満たす。
  - **B2-AT-10（byte 計上の一致）**: push 時に queue へ計上した byte の総和が、同じ event を journal へ
    append したときの `committed_bytes` の増分と一致する（推定関数の共有）。
  - VM は対象外（監査 sink と `VmExperimental` の同時設定は従来どおり build 時に拒否）。

- **テスト配置**: `tests/audit_queue_bytes.rs`（B2-AT-01〜09、および §8 規則8 の回帰
  `slice_fuel_yield_with_host_calls_keeps_resumed_before_next_work`）。B2-AT-10 は `src/audit.rs`
  （`b2_at_10_queue_estimate_matches_journal_committed_bytes` ほか）/ `src/eval.rs`（`audit_queue_meter`）の
  unit test、B2-AT-07 は既存 `tests/audit_core.rs` / `tests/audit_hostcall.rs` /
  `tests/audit_yield_resume.rs` / `tests/audit_backpressure.rs` の無改変緑で担保する。

- **実装上の注記（B-2 実装時に判明・決定したもの）**:
  - **§8 規則8 違反の修正（B-1 からの既存不具合）**: B-1 までは host-call triple と `Yielded`/`Resumed` を
    評価器の別 buffer に積み、flush で「host-call 群 → yield/resume 群」の固定順に drain していた。この
    ため yield（SliceFuel を含む）と host call が同じ実行で起きると、resume 後の slice の host call が対の
    `Resumed` より前に配送されていた（既存テストは yield と host call を同時に起こさないため未検出）。
    B2-AT-03 で顕在化したため、buffer を temporal 順の 1 本に統合して修正した。yield と host call が
    同時に起きない実行の envelope 列は不変（既存テスト無改変で緑）。
  - **`SliceOutcome` への variant 追加**: `SliceOutcome` は `pub mod eval` の公開 enum だが、crate 文書
    （`src/lib.rs`）どおり個別モジュールはベンチ・テストツール互換のための公開で埋め込み API としての
    安定性を保証しない。埋め込み入口（crate root re-export）には現れないため、`YieldedAuditQueue` の
    追加は安定公開 API の破壊的変更として扱わない。
  - **test 用 budget の保持場所**: `EngineConfig` は全 field 公開の公開構造体で、field 追加は外部の
    literal 構築を壊すため、注入した `AuditBudget` は field 非公開の `EngineBuilder` / `Engine` に持たせる。
  - **accumulator から直接 drain する `BudgetCharged`**: flush 時に accumulator から drain した分は、
    drain で accumulator 側の合計から外れるため、その時点で queue へ計上し直し、ack 時に外す。queue の
    判定は評価器の境界（flush 中ではない）で行うので、判定時点の queue に in-flight 分は現れない。

#### R-1 実装スライス（tree engine、opt-in、redaction policy 本体）

> 状態: **実装済み（R-1a、tree backend・opt-in）**。本小節は A-1 が残した redaction プレースホルダ
> （payload は leak-free の `Omitted`、`redaction_policy_id` は固定値）を §9.1/§9.2 の redaction policy
> 本体へ差し替える最小縦切り（R-1a）の slice 定義である。仕様（本章 §9）が正本であり、以下は R-1 で
> 実装した範囲と意図的に延期する逸脱の記録である。実装は本定義とは別 PR（実装 PR #238）で行った。
> 公開型 `AuditPayload`/`AuditField` 差し替えは破壊的変更だが alpha として受容し、`language_revision`
> の bump は行わない（受容の記録は [組み込みAPI仕様](embedding-api.md) §13.1。当初は roadmap 明記を根拠にしていた。loop:drift #318 の D-22 で判断役が選択（issue #318））。残る strict CBOR・record/replay・VM
> audit triple 対応・sink 必須化・body allow-list Reveal（R-1b）は未実装。

A-1 が残していた redaction プレースホルダ（host-call lifecycle 3 event〔§7.2/§8〕の payload を
crate 内簡略型 `AuditPayloadField::Omitted` で leak-free に載せ、`redaction_policy_id` を固定値
`"default"` にしていた）は R-1a で §9.1 の `AuditField` ツリーへ差し替え済みである（構築は
`src/builtin_core.rs::host_call_triple`）。R-1a は既定 redaction policy を tree engine の監査付き
経路へ配線し、`request`/`response` の `body` は `Omitted{class:Body}`、`resource` の path は Allow で
canonical label の `HmacSha256`・Deny で `Omitted{class:Path}`（raw path/label は非露出）とし、
`arguments` は `Revealed{class:Public, Sequence}` で各要素を Path/Body へ畳む。`ExecutionStarted` の
`redaction_policy_id` は注入 policy の `policy_id`（既定 `"default-r1"`）を反映する。

> このスライス定義は semantic review（本小節末尾「R-1 レビュー反映の記録」）を複数周通し、初版から
> 次の点を改めた: (1) encoded 長の非破壊根拠が成り立たないため **byte 推定（`estimate_event_bytes`）を
> R-1 では据え置く**ことにした、(2) 現状 payload が「空」という事実誤認と `src/builtin.rs` の誤記を正した、
> (3) 既定 `hmac_key` のジレンマを設計判断として明記した、(4) 公開型 `AuditPayload`/`AuditPayloadField`
> 差し替えが破壊的変更であることを明記した。採用・不採用の理由は末尾の記録を参照。

- **粒度は R-1a（既定 policy のみ）**: 既定 policy（`identifier_mode = Reveal` / `path_mode =
  HmacSha256` / `body_mode = Omit`）だけを実装し、filesystem host-call（tree 唯一の host-call 境界）の
  実 payload を §9.1 の `AuditField` ツリーへ載せる。body の allow-list Reveal 経路
  （`reveal_body_fields` と `max_revealed_body_bytes > 0` による `audit_safe` field の明示開示）は
  型として用意するが R-1 では常に `Omitted` に畳み、R-1b（後続スライス）へ延期する。

- **型の差し替え（§9.1）**: crate 内簡略型 `AuditPayload`（`Vec<(String, AuditPayloadField)>`）と
  `AuditPayloadField`（`Public` / `Omitted`）を §9.1 の型へ差し替える。`AuditField`（`Revealed` /
  `HmacSha256` / `Omitted`、tag 0/1/2）・`AuditValue`（`Scalar` / `Sequence` / `Object`）・
  `AuditScalar`・`AuditFieldClass`（`Public` / `Identifier` / `Path` / `Body` / `Secret`）・
  `RedactionMode`（`Reveal` / `HmacSha256` / `Omit`）・`RedactionPolicy` を新設する。`AuditPayload.fields`
  は §9.1 どおり `BTreeMap<String, AuditField>`（UTF-8 key byte 順）とし、`Sequence` は argument/element
  順を維持する。host call 引数は `fields["arguments"] = Sequence(...)` へ、operation 固有 metadata は
  別 key へ入れる。nesting は 64 段までとし、それ以上の subtree は `Body`/`Omitted` へ縮退する。

- **field class 判定と既定モード（§9.1）**: filesystem host-call について次を適用する。
  - **Path**: provider が認可に使った canonical resource label に HMAC-SHA-256 を適用し、
    `HmacSha256 { digest, original_bytes }` で記録する。**canonical resource label の定義**: routing 後の
    `FilesystemTarget`（`src/capability.rs`）＝ **mount 名（`MountName`）＋ mount 相対 path
    （`RelativePath` の component 列）**を、`@<mount>/<component>/...` の正規形へ組んだ文字列とする
    （host absolute path・CWD・symlink 解決結果は含めない）。同じ mount・同じ mount 相対 path は同じ label
    ＝同じ digest になり（R-AT-01 の「同じ label」の意味）、別 mount または別相対 path は別 digest になる。
    host absolute path は label へ含めない。raw path は `Revealed` へ出さない。deny event でも raw
    requested path を出さない。単純 SHA-256 は使わない。この配線のため、評価器は現状 0 固定の
    `path.original_bytes` を実長へ改め、canonical resource label を `host_call_triple` へ渡す
    （下記「変更箇所」）。
    - **Path を HMAC するかは decision で決める（label の有無ではなく判定で分岐）**: HMAC 対象は「provider が
      認可に使った canonical resource label」で、これは `fs_route`（`src/builtin_core.rs`）が
      `FilesystemTarget` を返した**時点**（＝mount routing と operation 認可が通った時点）で確定する。
      `fs_open` 内の `adapter.open_file` 失敗はこの後に起きるので、その host error でも label は既にある。
      **R-1 の確定規則は「`host_call_triple` の `CapabilityDecisionKind` が `Allow` なら Path を
      `HmacSha256`、`Deny` なら label が手元にあっても `Omitted { class: Path }`」**とし、label の有無では
      なく decision で分岐させる（label 有無を基準にすると「label があるなら HMAC してよい」と読み違える
      恐れがあるため）。decision 別の内訳:
      - **Allow / `Success`**（正常完了）→ Path は `HmacSha256`。
      - **Allow / `HostError`**（route は成功して label 確定済み、その後 `adapter.open_file` /
        `read_to_end` / `write_all` / `create_dir` / `remove` 等が失敗。`fs_result` は
        `Err(ErrorKind::Host)`）→ label はあるので Path は `HmacSha256`。`fs_result` が `Err` でも label を
        落とさないことが要件（下記「変更箇所」の戻り値型）。
      - **Deny / `Denied`** → Path は `Omitted { class: Path }`。大半は label 確定前の拒否だが、
        **route 成功後に拒否される経路もある**: Upsert（`write_file`/`append_file`）が Write では通り
        Create 権限が無いとき、`fs_route`（Write 代表 op）成功で target＝label が決まった後に
        `filesystem_denied` になる。この経路でも decision は `Deny` なので label を HMAC せず `Omitted`。
        その他の Deny は label 確定前: (a) filesystem 未 grant（`filesystem()` が `None`）、
        (b) path lexical/argument エラー（`FilesystemTarget::parse` の `PathError`）、
        (c) mount 未登録・operation 未 grant・許可外（provider 問い合わせ前の `sandbox` denial）。

      Deny では HMAC せず raw requested path も `Revealed`/HMAC 入力に出さない（raw path を代用 HMAC する
      のは host absolute path を label へ含めない §9.1 方針に反し、3 OS の path 表現差が digest に漏れる
      ため採らない）。まとめると **Path は `Allow`（Success/HostError 両方）で `HmacSha256`、`Deny` で
      `Omitted`（label の有無を問わず）、raw は常に非露出**（R-AT-01/02 で明記）。
      - **`original_bytes` の取り方**: `Allow` は canonical label の UTF-8 byte 長。`Deny` で label が
        手元にある場合（Upsert の Create 不足）も、`Deny` は label を payload へ出さないため
        `original_bytes` は requested path 文字列の UTF-8 byte 長で統一する（label 由来の長さを漏らさない）。
        `Deny` の (a)/(c) も requested path の UTF-8 byte 長。(b) のうち **引数の型エラー（`require_str`
        失敗で path 文字列すら取れない）**は requested path が無いため `original_bytes = 0` とする。
  - **Body**: file 内容・stdin/stdout・host args/result の自由文は `body_mode = Omit` により
    `Omitted { class: Body, original_bytes }` にする。`original_bytes` は redaction 前の canonical
    subtree 長。R-1 では allow-list Reveal を行わない。
  - **Identifier**: host function 名・capability 名・rule ID・module logical name は既定 `Reveal`
    （`Revealed { class: Identifier, value, original_bytes }`）。
  - **Public**: event 種別・ID・hash・count・error code は `Revealed { class: Public, .. }`。
  - **Secret**: credential/token/password/secret env value/redaction key は常に subtree 全体を
    `Omitted`、mode 変更不可。`Secret<T>` を型で区別し `Debug` / `Display` / generic serializer を
    実装しない。存在と byte 数だけを Public metadata として記録する。R-1 の filesystem 境界には
    Secret field は現れないが、型と畳み規則は本スライスで入れる。

- **`original_bytes` の定義（§9.1）と R-1 での代用**: §9.1 では `original_bytes` は redaction 前の
  canonical subtree payload 長（§9.2 の canonical encoding で測る）と定義される。ただし R-1 は strict CBOR
  （§9.2）を実装せず byte 推定を据え置くため、**strict CBOR スライスまでは `original_bytes` を値の UTF-8
  byte 長で代用する**（scalar は UTF-8 文字列の byte 長、Path は canonical label または requested path の
  UTF-8 byte 長、body は原本文字列の byte 長）。canonical subtree 長との差は strict CBOR 導入時に揃える。
  この代用値は payload の**値**であって event の encode 推定長（128 固定）とは独立で、B-2 の queue 会計には
  影響しない（上記「byte 推定は据え置く」）。

- **`redaction_policy_id` の実配線（§7.1/§7.2）**: `ExecutionStarted.redaction_policy_id` に注入された
  `RedactionPolicy.policy_id` を**そのまま**載せる。`policy_id` は §9.1 の型どおり **host が付ける
  `String`**（内容ハッシュではない。host が policy を識別するための安定ラベル）。A-1 の固定値 `"default"`
  から、注入 policy の `policy_id` 値へ変える。既定 policy は `policy_id = "default-r1"` とし、A-1 の
  `"default"` と区別できる識別子にする（後続スライスで policy が増えたとき既定と区別するため）。

- **byte 推定は R-1 では据え置く（§9.2、非破壊の前提）**: R-1 は `estimate_event_bytes`
  （`src/audit.rs`）を**変更しない**。現状 host-call lifecycle event（`HostCallStarted` /
  `CapabilityDecision` / `HostCallFinished`）・`Yielded` / `Resumed` / `BudgetCharged` は naive 推定の
  **固定 128 byte**（`_ => 128` 分岐）で見積もられ、journal/queue の byte 会計はこの値で動く。R-1 は
  payload の**中身**を §9.1 の `AuditField` ツリーへ差し替える（leak-free を強化する）が、見積もり長は
  128 固定のまま据え置く。これにより host-call event の encoded 推定長・sequence・yield 位置・B-2 の
  queue byte 会計が A-1/B-2 と完全に不変になり、R-AT-05 の非破壊が実際に成立する。
  - **なぜ据え置くか**: payload を実サイズで見積もるように変えると、host-call event の見積もり長は
    128 から payload 依存の値へ動き、B-2 の `max_pending_bytes` queue 会計で yield が起きる位置が変わる。
    これは §9.2 strict CBOR スライス（naive 推定全体を正確な encode 長へ差し替える別スライス、既に延期中）が
    扱う範囲であり、そちらに寄せる方が B-2 の回帰を 1 回で済ませられる。R-1 で見積もりに手を入れると、
    初版定義が自己矛盾していた「`original_bytes`（field の値）を保てば encode 長も不変」という成り立たない
    根拠に逆戻りする（`original_bytes` は payload 中の値であって encode 後の長さそのものではない）。
  - **60 KiB 縮退規則も strict 推定に依存するため R-1 では範囲外**: §9 の「normal event は最大 60 KiB、
    超過時 Body → Path → Identifier の順で `Omitted` へ縮退、なお超過で `EventTooLarge`」は、event の
    実 encode 長に対する判定なので、正確な byte 推定が前提になる。128 固定見積もりのままでは faithful に
    実装できないため、縮退規則は strict CBOR スライスへ延期する（R-1 の受入基準から R-AT-09 を外す）。
    Terminal の `Emergency` 置換は A-1 で実装済みの範囲を踏襲し、R-1 では触らない。

- **policy 注入経路**: facade は既定で `RedactionPolicy::default()`（上記既定モード・空
  `reveal_body_fields`・`max_revealed_body_bytes = 0`・`policy_id = "default-r1"`・固定 `hmac_key`）を
  使う。公開 builder setter は追加しない（sink 必須化 §1.1 のスライスへ延期）。境界テスト用に
  `EngineBuilder` へ `#[doc(hidden)] pub` の shim（`audit_redaction_policy_for_test` 等、
  `audit_budget_for_test` と同じ扱い）を置き、注入 policy を journal と payload 構築の双方へ渡す。
  `hmac_key` は `SecretBytes` で保持し、`Debug` / `Display` を実装せず生 key を出さない。

- **既定 `hmac_key` の性質（設計判断・逸脱として明記）**: R-1 では公開 setter を作らないため、既定
  policy の利用者は既定 `hmac_key` しか使えない。この key の扱いには相反する制約がある。
  - 実行ごとに乱数で生成すると §7.1「engine は ambient な乱数源に触らない」に反し、R-AT-06（決定性・
    HMAC が key 固定で決定的）も壊れる。したがって **R-1 は key を乱数生成しない**。
  - 一方、コードに固定 key を埋め込むと key が公開されているのと同義で、§9.1 が「単純 SHA-256 は辞書攻撃に
    弱いので使わない」と定めた path hashing の秘匿性はほぼ得られない。
  - **採る方針**: R-1 の既定 `hmac_key` は **crate 内の固定値（alpha 用・秘匿性なし）**とし、「audit に
    **raw path をそのまま載せない**」ことだけを目的とする。固定 key では同一 label が同一 digest になるため
    label の相関は残り（これは R-AT-01 の決定性に必要）、かつ **key が公開されている以上、digest から
    候補 path を総当たりで推測・復元できる**（辞書攻撃耐性は得られない）。したがって R-1 が守るのは
    「平文 path の直接露出を防ぐ」ところまでで、推測復元に耐える秘匿性は守れないと明記する。推測復元にも
    耐える秘匿性のある key を host から渡させる公開経路（`EngineBuilder` の key 必須 setter、または sink が
    あるとき key 必須）は **sink 必須化（§1.1）スライス**へ延期する。R-1 の固定 key は §7.1（乱数源に
    触らない）と R-AT-06（決定性）を満たし、秘匿性だけを後続へ送る割り切りである。

- **opt-in・非破壊**: sink なし経路（`run_guarded`）は redaction を一切行わず、観測結果・出力 byte・
  exit code は不変。sink あり経路では、上記「byte 推定は据え置く」により host-call event の encoded
  推定長は 128 固定のまま変わらないため、sequence・yield 位置・B-2 の queue byte 会計が A-1/B-2 と一致する。
  新しい CBOR tag・`language_revision` の変更はない（`AuditField` の tag は §9.2 で既に予約済み）。
  変わるのは **payload の中身**だけである: `request`/`resource`/`response` の `fields` が A-1 の簡略型
  `AuditPayloadField::Omitted`（`body`/`path`）から §9.1 の `AuditField` ツリー（path は Allow 時
  `HmacSha256`・Deny 時 `Omitted{class:Path}`、body は `Omitted{class:Body}`、function 名等は
  `Revealed{class:Identifier}`）へ変わり、`redaction_policy_id` が `"default"` から `"default-r1"` へ
  変わり、`resource` の `path.original_bytes` が 0 固定から実長（Allow は canonical label の UTF-8 byte 長、
  Deny は requested path の UTF-8 byte 長〔Upsert の Create 不足で label があっても requested path 長で
  統一〕、引数型エラーは 0）へ変わる。したがって
  payload 構造・`redaction_policy_id`・`original_bytes` を検査する既存テストの期待値更新が要る
  （下記 R-AT-05）。

- **公開 API の破壊的変更（alpha・受容、`language_revision` bump なし）**: `AuditPayload` と
  `AuditPayloadField` は crate root（`src/lib.rs`）で `pub use` 公開されている。R-1 は簡略
  `AuditPayloadField` を撤去し `AuditPayload.fields` を §9.1 の `BTreeMap<String, AuditField>` へ
  差し替えるため、これらの型に依存する外部コードは壊れる。B-1（`YieldReason::AuditBackpressure` 追加）と
  同じく、alpha（後方互換無保証）につき [組み込みAPI仕様](embedding-api.md) §13.1 への記録を条件に**破壊的変更を受容**する（当初は roadmap 明記を条件にしていた。判断役が選択（issue #318）、D-22）。CBOR tag 表・
  charge table・script 観測値は不変なので `language_revision` bump は無い（既存 tag 1/2/3 の payload 中身が
  簡略型から §9.1 ツリーへ変わるだけ。`AuditField` の tag 0/1/2 は §9.2 で予約済み）。

- **逸脱（R-1 時点で残るもの、後続スライスへ延期）**:
  - **fs builtin 全体の監査範囲**は別 slice で決める（6 周目レビュー反映）。R-1 で host-call triple を
    emission するのは I/O byte 課金対象の 4 builtin（`read_file` / `read_lines` / `write_file` /
    `append_file`）のみで、`rename` / `mkdir` / `remove` 系 / `list_dir` / `file_size` / `is_file` /
    `is_dir` / `path_exists` など capability 判定を通る他の fs builtin は監査対象外のまま据え置く。これらを
    監査対象へ広げると emission 範囲（event 件数・sequence・queue byte 会計）が変わり §7.2/§8 の扱いを要する
    ため、「fs builtin 監査範囲」slice で一括して決める。その slice で `rename`（2 path 操作）を対象化する
    ときは、resource を `source_path` / `destination_path` の 2 field に分け、Allow は 2 つとも canonical
    label の `HmacSha256`、Deny は（移動元の route だけ通った場合も含め）2 つとも `Omitted { class: Path }`、
    `original_bytes` はそれぞれの requested path の UTF-8 byte 長とする（PR #238 でユーザー合意済みの設計を
    引き継ぐ）。
  - body の allow-list Reveal（`reveal_body_fields` / `max_revealed_body_bytes > 0` による
    `audit_safe` 開示）は型のみで常に Omit（R-1b）。
  - **byte 推定の正確化**（`estimate_event_bytes` を payload 依存の実 encode 長へ差し替え）は R-1 の
    範囲外。host-call event は 128 固定見積もりのまま据え置く（上記「byte 推定は据え置く」）。strict
    deterministic CBOR（§9.2）スライスで naive 推定全体をまとめて差し替える。
    - **128 固定は概算であり上限保証ではない**: 現状のコメントは 128 を保守的な上限扱いにしているが、
      R-1 で payload が HMAC digest（32 byte）や Identifier の実データを含むと、実 encode 長が 128 を
      超えうる。R-1 は見積もりを据え置くため、§11 の `max_encoded_bytes` / 60 KiB 判定は実長ではなく
      128 概算に対して行われ、**strict CBOR スライスまで不正確**（過小評価がありうる）。R-1 の host-call
      payload は path=digest・body=Omit・識別子のみで数百 byte 規模に収まり 60 KiB 判定に実害は無いが、
      判定が概算依存である事実を逸脱として残す。
  - **compile-fail に `trybuild` を使わない**: R-AT-07 の compile-fail は、dev-dependency を増やさず
    `compile_fail` doctest で固定する。現状 dev-deps は `criterion` のみで、`trybuild` の stderr
    snapshot は 3 OS（ubuntu/macos/windows）CI で壊れやすい。doctest は error 文言に依存せず「compile
    しない」ことだけを固定できるため、OS 差に強く依存も増えない。`trybuild` 導入は必要になった時点で
    別途判断する。
  - **60 KiB 縮退規則**（§9 の Body → Path → Identifier 縮退・`EventTooLarge`）は正確な byte 推定が
    前提のため strict CBOR スライスへ延期する。
  - 秘匿性のある `hmac_key` の host 注入経路（公開 key 必須 setter、sink 時 key 必須）は sink 必須化
    （§1.1）スライスへ延期する。R-1 の既定 key は固定値（alpha 用・秘匿性なし。raw path を直接載せない
    ことだけを担保し、key 公開ゆえ digest からの推測復元には耐えない）。
  - VM 対応（Slice 6）。監査 sink と `VmExperimental` の同時設定は従来どおり build 時に拒否する。
  - record/replay の redaction 再適用（§12「record 済み redacted payload を盲目コピーせず現行 policy を
    適用」）は record/replay スライス（§6）へ延期する。
  - 公開 setter（`EngineBuilder::audit_redaction_policy`）と `ConfigError` 接続は sink 必須化（§1.1）
    のスライスへ延期する。

- **変更箇所（見込み）**:
  - `src/audit.rs`: §9.1 の型（`AuditField` / `AuditValue` / `AuditScalar` / `AuditFieldClass` /
    `RedactionMode` / `RedactionPolicy` / `Secret` / `SecretBytes`）新設、簡略 `AuditPayloadField` 撤去、
    `AuditPayload.fields` を `BTreeMap<String, AuditField>` 化。**`estimate_event_bytes` は変更しない**
    （128 固定見積もりを据え置く。上記「byte 推定は据え置く」）。60 KiB 縮退規則は実装しない（延期）。
  - `src/builtin_core.rs`（**初版の `src/builtin.rs` は誤記**）: `host_call_triple` の payload 構築を、
    現状の `AuditPayloadField::Omitted`（`body`/`path`）から既定 policy 適用の `AuditField` ツリーへ
    置き換える。path は allow 時に canonical resource label を HMAC・deny 時は `Omitted{class:Path}`、
    body は `Omitted{class:Body}`、function 名は `Revealed{class:Identifier}`。現状 0 固定の
    `path.original_bytes` を実長（allow は label 長、deny は requested path 長）へ改める。
    - **canonical label を triple まで運ぶ配線が必要（host error でも label を落とさない）**: label は現在
      `dispatch_fs` → `dispatch_filesystem_capability` の**内側**、具体的には `fs_route` が
      `FilesystemTarget` を返した時点（`fs_open` 内の `adapter.open_file` 成否より前）で確定し、外へ返って
      いない。実装では label を `fs_route` の直後に受け取り、open/adapter 失敗（HostError）でも保持する。一方 triple は `src/builtin.rs` 側で `dispatch_fs` が返った **後**に
      `fs_result: Result<Value, TsumugiError>` から組み立てている（label は手元に無い）。label の有無は
      `host_call_triple` の分類どおり **decision で決まり outcome の成否と独立**なので、戻り値型は
      **`Ok` でも `Err` でも label を運べる形**にする。具体的には `dispatch_fs` の戻り値を
      `Result<Value, TsumugiError>` から「`{ outcome: Result<Value, TsumugiError>, label: Option<ResourceLabel> }`」
      相当（label は Allow＝`Success`/`HostError` 両方で `Some`、Deny で `None`）へ拡張する。
      **特に host error（route 成功後に `read_to_end`/`write_all` 等が失敗）では `outcome` が `Err` でも
      `label` は `Some`** にする（ここが「allow なら Some」だけでは取りこぼす経路）。`src/builtin.rs` の
      呼び出し側はこの `label` を `host_call_triple` へ渡す。`dispatch_fs` は非監査経路（sink なし）でも
      通るため、label 返却は監査の有無に関わらず常に行い、triple 構築側だけが使う（非監査経路は label を
      無視し観測挙動不変）。
  - `src/builtin.rs`: filesystem builtin dispatch で `dispatch_fs` が返した canonical label（または
    その不在）を `host_call_triple` へ渡す（上記配線の呼び出し側）。
  - `src/embedding.rs`: `EngineBuilder`/`Engine` に `RedactionPolicy` を保持（field 非公開）、
    journal と payload 構築へ受け渡し、`audit_redaction_policy_for_test` shim、`ExecutionStarted` の
    `redaction_policy_id` 実配線（既定 `"default-r1"`）。
    - **`#[derive(Debug)]` との整合**: `EngineBuilder` と `Engine` は現在 `#[derive(Debug)]`。
      `RedactionPolicy`（`hmac_key: SecretBytes` を含む）を field に持たせると、`SecretBytes` が `Debug` を
      実装しない方針（§9.1・R-AT-07）のため derive が壊れる。対応は `SecretBytes` 以外を自動 derive しつつ、
      `RedactionPolicy` に **key を伏せた手書き `Debug`**（`hmac_key` を `"<redacted>"` 等で出す）を実装し、
      `Engine`/`EngineBuilder` の derive はそのまま使えるようにする。`SecretBytes` 自体は `Debug`/`Display`/
      generic serialize を実装しない（R-AT-07 の compile-fail で固定）。
  - `src/eval.rs`: payload 構築 helper が policy と canonical label を参照できるよう受け渡し（host-call
    buffer へ積む前に redaction 適用、temporal 順 1 本 buffer の不変は B-2 のまま）。

- **受入基準（R-1）**:
  - **R-AT-01（Allow 時の Path、Success と HostError 両方）**: 認可が通った filesystem host-call の path が
    raw ではなく `HmacSha256`（32 byte digest）として記録され、同じ canonical label は同じ digest、異なる
    label は異なる digest になる（§9.1）。**正常完了（`Success`）だけでなく、route/open 成功後に adapter が
    失敗した host error（Allow/`HostError`、`fs_result` は `Err`）でも Path は `HmacSha256`**（label は失敗
    前に確定しているため）。host error ケースを明示的にテスト対象へ含める。（`rename` は R-1 の監査対象外
    ＝triple を emission するのは I/O byte 課金対象の 4 builtin〔`read_file`/`read_lines`/`write_file`/
    `append_file`〕のみ。2 path 操作の resource 分割は後続「fs builtin 監査範囲」slice へ延期。下記「逸脱」
    参照。）
  - **R-AT-02（Deny 時の Path と raw 非露出）**: decision が `Deny` の host-call は **label が手元にある
    場合でも** Path field が `Omitted { class: Path }` になる。対象経路——(a) filesystem 未 grant、
    (b) path lexical/argument エラー、(c) mount 未登録・operation 未 grant・許可外、(d) **Upsert の
    Create 権限不足**（`fs_route` 成功で label 確定済みだが `Deny`）——いずれでも Path は `Omitted`。
    そのうえで **全経路で raw requested path も canonical label も payload（`resource`/`request`/error）に
    1 byte も現れない**（`Revealed` にも HMAC 入力にも出ない。§9.1）。(d) を「label があるのに Omitted」の
    テストケースとして明示的に含める。R-1 の不変条件は「Path は `Allow`（Success/HostError）で
    `HmacSha256`・`Deny` で `Omitted`（label の有無を問わず）、raw/label は Deny で常に非露出」。
    （`rename` は R-1 の監査対象外のため R-AT-02 の対象にも含めない。下記「逸脱」参照。）
  - **R-AT-03**: body（file 内容・args の自由文）が `Omitted { class: Body }` で、`original_bytes` に
    redaction 前の canonical byte 長が入る（prefix も残さない。§9.1）。
  - **R-AT-04**: `ExecutionStarted.redaction_policy_id` が注入 policy の `policy_id`（§9.1 の host 指定
    `String`）を**そのまま**反映する。既定 policy では `"default-r1"`、別 `policy_id` を注入すると
    その値になる（§7.1。内容ハッシュではなく host ラベルの反映）。
  - **R-AT-05（非破壊）**: sink なし経路の出力 byte・exit code が不変。既定 policy で既存
    `tests/audit_core.rs` / `tests/audit_hostcall.rs` / `tests/audit_yield_resume.rs` /
    `tests/audit_backpressure.rs` / `tests/audit_queue_bytes.rs` の **sequence・yield 位置・encoded
    推定長（128 固定）**が不変。これは R-1 が `estimate_event_bytes` を据え置くことから機械的に従う
    （payload 中身の型だけが変わり、見積もり長は payload 非依存の 128 固定のまま）。payload 構造・
    `redaction_policy_id`・`path.original_bytes` を検査する assertion は §9.1 ツリーへ期待値を更新する。
    万一 yield 位置が動く差分が出たら、見積もり据え置きが崩れている兆候なので実装を止めて報告する。
  - **R-AT-06（決定性）**: 同じ script・同じ `hmac_key`・同じ注入 policy では、redaction 結果と envelope
    列が 100 回の実行で一致する（§15.1）。既定 key は固定値で乱数生成しない（§7.1）ため HMAC は決定的。
  - **R-AT-07（Secret・§15.4 の compile-fail を含む）**: Secret class の field は存在と byte 数だけが
    記録され、値が payload・`Debug`/`Display` 出力・error message のいずれにも漏れない。加えて §15.4 の
    要求どおり `Secret` / `SecretBytes` が `Debug` / `Display` / generic serialize を**実装しない**ことを
    compile-fail で固定する。**枠組みは `trybuild` を使わず `compile_fail` doctest にする**（下記「逸脱」）。
  - **R-AT-08（byte 計上の不変）**: R-1 は見積もりを据え置くため、host-call event の push 時計上 byte
    （128 固定 + envelope 固定部）が A-1/B-2 と変わらず、journal の `committed_bytes` 増分とも一致し続ける
    （B2-AT-10 の不変条件を維持）。redaction 後 field を実サイズで測る正確化は strict CBOR スライスへ延期。
  - **R-AT-09（error message）**: Terminal/error の payload に安定 `ErrorCode` / `message_id` / source
    位置 / redacted parameter summary だけが入り、script-visible message がそのまま入らない（§9.1）。
  - VM は対象外（監査 sink と `VmExperimental` の同時設定は build 時に拒否）。
  - **範囲外（初版 R-AT-09「60 KiB 縮退」を削除）**: 60 KiB 縮退・`EventTooLarge` は正確な byte 推定が
    前提のため strict CBOR スライスへ延期し、R-1 の受入基準から外した（上記「逸脱」）。

- **テスト配置**: `tests/audit_redaction.rs`（R-AT-01〜04・06・09）。R-AT-05 は既存
  `tests/audit_*.rs` の sequence/yield 位置/encoded 推定長の不変 ＋ payload 期待値更新で担保。R-AT-07 の
  compile-fail は `src/audit.rs`（または `src/lib.rs`）の `compile_fail` doctest。R-AT-08 は
  `src/audit.rs` の unit test（見積もり据え置きの確認）。
  - **compile-fail doctest の偽陽性対策**: `compile_fail` doctest は「どんな理由で compile が落ちても成功」
    になるため、型が参照できない（非公開・パス誤記）だけで通ってしまう。これを防ぐため doctest は次の 2 本を
    1 ペアにする: (1) `compile_fail` 版——**公開経路から `SecretBytes` を参照**し（例えば
    `tsumugi::RedactionPolicy` 経由、または `SecretBytes` を公開 export して参照）、その値に
    `format!("{:?}", ..)` 等 `Debug` を要求して**落ちる**ことを固定する。(2) 通常 doctest 版——**同じ参照
    経路で、通るべき操作**（`Clone` や byte 長取得など `Debug` 以外）を実際に compile・実行し、「型には
    手が届くが `Debug`/`Display`/serialize だけが無い」ことを担保する。(2) が通ることで (1) の失敗が
    「型が見えない」ではなく「`Debug` が無い」由来であることを保証する。

- **R-1 レビュー反映の記録（採用・不採用とその理由）**: 初版の R-1 定義に対する semantic review を
  1 周通し、現行コード（`src/audit.rs` / `src/builtin_core.rs` / `src/embedding.rs` / `src/eval.rs`）と
  仕様 §7・§9〜§11・§15 を突き合わせた指摘を次のとおり処理した。将来この slice を実装・改訂する際の
  判断履歴として残す。

  **採用した指摘（定義を改めた）**
  - **byte 推定の非破壊根拠が成り立たない（最重要）**: 初版は「`original_bytes` を保てば encoded 長も
    yield 位置も不変」としたが、`estimate_event_bytes` は host-call 系を payload 非依存の 128 固定で
    見積もっており（`src/audit.rs` の `_ => 128`）、`original_bytes` は payload 中の値であって encode 後の
    長さではない。見積もりを payload 依存に変えると B-2 の queue 会計で yield 位置が動く。**対応**: R-1 では
    見積もりを**据え置く**（payload の中身だけ §9.1 ツリーへ差し替え、見積もり長は 128 固定のまま）。
    **据え置きを選んだ理由**: レビューは「書き直す／範囲から外す」の 2 択を許したが、naive 推定全体の
    正確化は既に延期済みの strict CBOR スライスが扱う領域で、そこへ寄せれば B-2 の回帰更新を 1 回で済ませ、
    R-AT-05 の非破壊が本当に成立する。見積もりを R-1 で変えると初版の自己矛盾に逆戻りする。
  - **「現状 payload は空」という事実誤認**: 実際は `host_call_triple`（`src/builtin_core.rs`）が `body`/
    `path` を `Omitted` にした field を既に積んでおり、空 `fields` は `eval.rs` のユニットテストだけ。
    **対応**: 冒頭記述を実態（`Omitted` プレースホルダ・`path.original_bytes` は 0 固定）へ修正。
  - **変更箇所 `src/builtin.rs` は `src/builtin_core.rs` の誤記**: **対応**: 修正。あわせて canonical
    resource label を `host_call_triple` へ渡す新規配線と、`path.original_bytes` を実 label 長へ改める
    作業を変更箇所へ明記（初版は欠落）。
  - **既定 `hmac_key` のジレンマ（セキュリティ判断）**: 固定埋め込みは公開鍵同然で §9.1 の辞書攻撃耐性が
    消え、乱数生成は §7.1（ambient 乱数源に触らない）と R-AT-06（決定性）を壊す。**対応**: R-1 の既定 key は
    固定値（alpha 用・秘匿性なし。raw path を直接載せないことだけを担保し、key 公開ゆえ推測復元には
    耐えない）と割り切り、秘匿性のある host 注入経路を sink 必須化スライスへ延期、と逸脱に明記。
    **この割り切りを選んだ理由**: R-1 の主目的は raw path をそのまま載せないことであり、固定 key でもそれは
    達成できる。推測復元に耐える秘匿性は公開 API（key 注入経路）の設計を伴うため sink 必須化と同じスライスに
    まとめる方が設計が一貫する（「相関除去」という当初表現は 3 周目で不正確と認め、下記のとおり言い直した）。
  - **公開 API の破壊的変更に触れていない**: `AuditPayload`/`AuditPayloadField` は `src/lib.rs` で公開
    export 済み。**対応**: 差し替えが破壊的変更であること、B-1 と同じく alpha として記録の上（記録は [組み込みAPI仕様](embedding-api.md) §13.1。当初は roadmap 明記。判断役が選択（issue #318））
    受容し `language_revision` bump は無いことを明記。
  - **invalid-path 時の HMAC 対象が未定義**: **対応**: canonical label が無い場合は Path field を
    `Omitted{class:Path}` にし HMAC しない、を確定規則として追加（raw path は leak させない）。
  - **`policy_id` の決め方が曖昧**: **対応**: §9.1 の型どおり host 指定 `String`（内容ハッシュでない）と
    明記し、既定を `"default-r1"` に。R-AT-04 を「注入値をそのまま反映」に統一。
  - **R-AT-07 が §15.4 より弱い**: 初版は「値が漏れない」だけだった。**対応**: §15.4 の compile-fail
    （`Secret`/`SecretBytes` が `Debug`/`Display`/serialize 不可）を R-AT-07 に含め強度を揃えた。
  - **ロードマップの一貫性**: 初版は「直近完了」に未マージの slice 定義を入れ、「次のタスク」に既定モードの
    詳細を書いていた。**対応**: F-1 の docs PR に倣い「次のタスク」中心の更新へ寄せ、詳細は spec 参照に留める
    （本コミットで roadmap を再修正）。

  **不採用・範囲外にした指摘（理由つき）**
  - **60 KiB 縮退規則（初版 R-AT-09）を R-1 で実装する**: 縮退判定は event の実 encode 長に対する判定で、
    正確な byte 推定が前提。R-1 は見積もりを据え置くため faithful に実装できない。**不採用の理由**: 見積もり
    据え置きと両立しないため strict CBOR スライスへ延期し、受入基準から外した（レビューの指摘 1 対応の
    論理的帰結）。
  - **見積もり関数を「変わる前提に書き直す」案（指摘 1 の第一選択肢）**: レビューが許した 2 択のうち
    採らなかった方。**不採用の理由**: 上記「据え置きを選んだ理由」のとおり、strict CBOR スライスへ寄せる方が
    B-2 回帰を 1 回で済ませられ非破壊が成立するため。

  **2 周目レビューで採用した指摘（上記定義へ反映済み）**
  - **R-AT-02 と invalid-path ルールの矛盾**: 初版改訂で invalid-path を `Omitted` にしたのに R-AT-02 は
    「deny でも Path は HmacSha256」のままだった。コード（`dispatch_fs`/`dispatch_filesystem_capability`）を
    確認すると label が無い deny は invalid-path だけでなく「未 grant」「mount 未登録・未 grant・許可外」も
    該当。**対応**: canonical label が得られるのは allow 時だけと一般化し、R-AT-01（allow=HmacSha256）と
    R-AT-02（deny 3 経路=Omitted・raw 非露出）に書き分けた。
  - **label の渡し方がコード構造と不整合**: triple は `dispatch_fs` が返った後に `fs_result` から組み立てて
    おり、label は `dispatch_fs` 内に閉じている。**対応**: `dispatch_fs` の戻り値を label 同伴型へ拡張し
    呼び出し側が triple へ渡す配線を変更箇所に明記（非監査経路は label を無視し観測挙動不変）。
  - **trybuild ハーネスが存在しない**: dev-deps は criterion のみ。3 OS CI で trybuild の stderr snapshot は
    壊れやすい。**対応**: R-AT-07 の compile-fail を `trybuild` ではなく `compile_fail` doctest で固定する
    方針に変更（依存を増やさず OS 差に強い）。
  - **`SecretBytes` の Debug 未実装で `Engine`/`EngineBuilder` の `#[derive(Debug)]` が壊れる**: **対応**:
    `RedactionPolicy` に key を伏せた手書き `Debug` を実装し derive を保つ、と変更箇所に明記。`SecretBytes`
    自体は `Debug`/`Display`/serialize 非実装（R-AT-07 の compile-fail で固定）。
  - **128 固定見積もりは上限保証でない**: payload が HMAC digest/Identifier の実データを含むと 128 を
    超えうる。**対応**: `max_encoded_bytes`/60 KiB 判定が strict CBOR まで概算依存（過小評価あり）である旨を
    逸脱に明記（R-1 の payload 規模では実害なし）。
  - **「相関除去」は不正確**: 固定 key では同一 label→同一 digest で相関は残り、key 公開なので path は推測
    復元されうる。**対応**: 既定 key の目的を「raw path をそのまま載せない」に正し、推測復元に耐える秘匿性は
    得られないと明記。
  - **記録場所の表現ミス**: 導入文の「§14 末尾」を「本小節末尾」に修正。

  **3 周目レビューで採用した指摘（上記定義へ反映済み）**
  - **host error 経路で label を取りこぼす**: 「allow なら `Some`、deny なら `None`」では
    `HostCallOutcome::HostError`（route/open 成功後に adapter が失敗。`host_call_triple` の分類で
    Allow/`HostError`、`fs_result` は `Err`）が抜ける。コード（`builtin_core.rs` の fs operation は
    `fs_open`/`fs_route` 成功後に `read_to_end`/`write_all` 等が失敗し `fs_host_error`）で確認。
    **対応**: label の有無は decision で決まり outcome の成否と独立と整理し、`dispatch_fs` 戻り値を
    `Err` でも label を運ぶ型へ拡張、Path は Allow（Success/HostError 両方）で `HmacSha256`。R-AT-01 に
    host error ケースを明示的にテスト対象として追加。
  - **compile_fail doctest の偽陽性**: 型が参照できない（非公開・パス誤記）だけで compile が落ちても
    `compile_fail` は成功になる。**対応**: (1) 公開経路から `SecretBytes` を参照して `Debug` 要求で落ちる
    `compile_fail` 版と、(2) 同じ経路で `Debug` 以外（`Clone` 等）が通る通常 doctest 版を 1 ペアにし、
    失敗が「型が見えない」でなく「`Debug` が無い」由来であることを担保する、とテスト配置に明記。
  - **直し漏れ・不整合**: (a)「逸脱」節の `hmac_key` に「相関除去のみ」が残っていた → 「raw path を直接
    載せない／推測復元には耐えない」に統一。(b)「opt-in・非破壊」節の Path 記述が旧ルール（常に
    `HmacSha256`）のまま → Allow=`HmacSha256`/Deny=`Omitted` に、`path.original_bytes` も Allow/Deny/
    引数型エラー別の実長に修正。(c) `original_bytes` の定義ぶれ（§9.1 の canonical subtree 長 vs Path の
    label/path byte 長）→ strict CBOR までは UTF-8 byte 長で代用すると一文で固定。(d) 引数型エラー
    （`require_str` 失敗で path 文字列が無い）の `original_bytes` 未定義 → `0` と定義。
  - **canonical resource label の中身（好みの範囲・採用）**: R-AT-01 の「同じ label」を明確にするため、
    label を routing 後の `FilesystemTarget`（mount 名＋mount 相対 path を `@<mount>/...` 正規形へ）と
    一文で固定した。host absolute path・CWD・symlink 解決結果は含めない。

  **4 周目レビューで採用した指摘（上記定義へ反映済み、いずれも書き方の精密化）**
  - **label 確定は「route 成功時点」であって「open の後」ではない**: `fs_route` が `FilesystemTarget` を
    返した時点で label が決まり、`fs_open` 内の `adapter.open_file` 失敗はその後に起きる（`builtin_core.rs`）。
    **対応**: field class 判定と変更箇所を「route 成功時点で label 確定、open 失敗を含む host error でも
    label あり」に直し、実装は label を `fs_route` 直後に受け取ると明記。
  - **「Deny は label 確定前に拒否」は全経路には当てはまらない**: Upsert（`write_file`/`append_file`）の
    Create 権限不足は、`fs_route`（Write 代表 op）成功で label が決まった**後**に `filesystem_denied` に
    なる（`builtin_core.rs` の `fs_open`）。**対応**: Path のルールを「label の有無」ではなく
    「**decision が `Deny` なら label が手元にあっても `Omitted`**」という判定基準に書き直し（「label が
    あれば HMAC してよい」と読み違えるのを防ぐ）。R-AT-02 に Upsert 経路 (d) を「label があるのに Omitted」の
    テストケースとして追加し、`original_bytes` は Deny では requested path 長で統一（label 長を漏らさない）と
    定義。

  **5 周目レビューで採用した指摘（実装 PR #238 のレビュー反映、上記定義へ反映済み）**
  - **`arguments` field の形**: 初版実装は `arguments` を `Revealed { class: Body, value: Sequence([]) }`
    にしていたが、§9.1 で Body が `Revealed` になるのは allow-list に載り上限内のときだけであり、形の上で
    「Body を開示した」と読めてしまう（値は空なので leak はない）。**対応（R-1 の確定規則）**: host-call
    引数の `fields["arguments"]` は外側を `Revealed { class: Public, value: Sequence([...]) }`（開示するのは
    引数の個数と並びだけ）とし、各要素は引数の種類に応じて `Omitted { class: Path }`（path 引数）または
    `Omitted { class: Body }`（書き込み内容などの自由文）に畳む。path の HMAC は `resource` 側だけで持ち、
    `arguments` 側では HMAC しない。各要素の `original_bytes` はその引数の UTF-8 byte 長（R-1 の代用規則）。
    これにより R-1b の allow-list Reveal を要素単位で差し込める。
  - **`rename` の resource 2 field は R-1 から外し後続 slice へ延期**（6 周目で撤回・下記参照）: 5 周目で
    `rename` の resource を `source_path` / `destination_path` の 2 field にすると定義したが、これは
    「`rename` も監査 triple を出している」という誤前提に基づいていた。実際は triple を emission するのは
    I/O byte 課金対象の 4 builtin（`read_file` / `read_lines` / `write_file` / `append_file`）だけで、
    `rename` は初版（R-1 着手前）から監査対象外である。`rename` を監査対象へ追加すると emission 範囲
    （event 件数・sequence・queue byte 会計）が変わり、その変更が §7.2/§8/§14 に未記載になるうえ、
    capability で判定される他の fs builtin（`mkdir` / `remove` 系 / `list_dir` / `file_size` / `is_file` /
    `is_dir` / `path_exists`）が監査対象外のまま `rename` だけ対象になる非対称を生む。**対応**: `rename` の
    2 field 規則は R-1 の受入基準から外し、下記「逸脱」の「fs builtin 全体の監査範囲」slice へ延期する
    （その slice で `rename` を対象化するときの 2 field 設計は合意済みとして引き継ぐ）。
  - **Secret class の畳み規則を本スライスで入れる**: 初版実装は `AuditFieldClass::Secret` を扱う構築経路が
    無く、`AuditField::Revealed { class: Secret, .. }` を作れてしまった。R-AT-07 は「Secret class の field は
    存在と byte 数だけが記録される」を要求する。**対応**: class と mode から `AuditField` を組む小さな helper
    を `audit.rs` に置き、Secret は mode に関係なく常に `Omitted` にする。`host_call_triple` の body/path も
    この helper を経由させ、畳み規則を 1 か所へ集約する。unit test を添える。
  - **`identifier_mode` を payload へ反映する（ユーザー判断 A＝(イ)）**: slice 定義の「function 名・capability
    名・rule ID は既定 `Reveal`（`Revealed { class: Identifier, .. }`）」を実装にも反映する。初版は
    function/capability を event の素の String のままにしていた（payload の Identifier 二重化なし）。**対応**:
    host-call payload 側にも既定 policy の `identifier_mode` を適用した `Revealed { class: Identifier, value,
    original_bytes }` を載せ、slice 文面と実装を一致させる。
  - **test shim の `debug_assert!(reveal_body_fields.is_empty())` を撤去**: allow-list 非空 policy を注入
    すると debug build で panic し、ホスト安定性原則に反する。**対応**: assert を外し、「R-1 は allow-list を
    無視して常に Omit する」ことをコメントで明記する（R-1b で Reveal 経路を有効化する）。
  - **公開面の整理**: `RedactionPolicy::hmac_path` は spec に無い HMAC 計算の口なので `pub(crate)` にする。
    `path_mode` が HMAC 以外のとき `Omitted` へ畳む fail-safe 挙動を `RedactionPolicy` の doc に明記する。

  **6 周目レビューで採用した指摘（実装 PR #238 の 2 周目レビュー反映、上記定義へ反映済み）**
  - **`rename` の監査対象化を R-1 から外す（1 周目指摘 4 の誤前提の訂正）**: 1 周目レビューの指摘 4
    （`rename` の resource を 2 field に）は「`rename` も監査 triple を出している」という前提だったが、これは
    誤りだった。初版（R-1 着手前）から triple を emission するのは I/O byte 課金対象の 4 builtin
    （`read_file` / `read_lines` / `write_file` / `append_file`）のみで、`rename` は監査対象外である。
    2 周目修正で `is_audited_host_call` を新設して `rename` を監査対象へ追加したが、これは R-1 の範囲
    （既存 payload の中身を §9.1 ツリーへ差し替える最小縦切り）を超える emission 範囲の変更で、§7.2/§8/§14
    に未記載であり、他の capability 判定 fs builtin が対象外のまま `rename` だけ対象になる非対称も生む。
    **対応（ユーザー決定）**: `is_audited_host_call` を撤去し `is_host_call` の元判定へ戻す。`rename` 専用に
    入れた label 運搬（`AuditResourceLabels::Rename` など）と `rename` テストも R-1 から外す（未使用コードを
    残さない。単一 path 操作の label 運搬は R-1 に必要な形へ整理する）。5 周目で R-AT-01/02・本記録に書いた
    `rename` 2 field 規則は受入基準から外し、下記「逸脱」の「fs builtin 全体の監査範囲」slice へ移す。
  - **`arguments` と Identifier field のテスト追加**: `arguments` の構造（外側 `Revealed { class: Public }`・
    各要素の class・`original_bytes`）と payload に載った Identifier field（request の `function`、resource の
    `capability` / `rule_id` / `action`）を検査するテストが無かった。**対応**: `src/builtin_core.rs` の
    `host_call_triple_tests` に read 系（要素 1 つ）と write 系（Path + Body の 2 要素）のケースを
    追加し、raw path や書き込み内容が要素に出ないことも確認する。

#### R-1b 実装スライス（tree engine、opt-in、body allow-list Reveal）

> 状態: **未実装**（設計のみ）。本小節は R-1a が型だけ用意して常に `Omitted` に畳んでいる body
> allow-list Reveal 経路（`reveal_body_fields` と `max_revealed_body_bytes > 0` による `audit_safe`
> field の明示開示）を有効化する最小縦切り（R-1b）の slice 定義である。仕様（本章 §9/§9.1）が正本で
> あり、以下は R-1b で実装する範囲と意図的に延期する逸脱の記録である。R-1a 小節はその時点の記録として
> 触らない（過去のスライス小節を後から直さない）。現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本であり、
> R-1b の done 実装 PR で body allow-list Reveal を未実装範囲から外す。

R-1a は §9.1 の `AuditField` ツリーと `RedactionPolicy`（`reveal_body_fields` /
`max_revealed_body_bytes` を含む）を型として用意したが、body を扱う畳み規則
（`src/audit.rs::fold_audit_field` の `AuditFieldClass::Body` 分岐）は `body_mode` に関わらず
**常に `Omitted`** にしており、allow-list を無視している（R-1a の確定規則・コメントで明記済み）。
R-1b はこの 1 か所の畳み規則を §9.1 の Body Reveal 条件へ差し替え、allow-list に載った body field を
上限内でだけ `Revealed` にする。R-1a と同じ opt-in（sink あり経路）・tree backend だけを対象とし、
新しい公開型・CBOR tag・`language_revision` の変更は行わない。

- **粒度は R-1b（body Reveal 経路の有効化のみ）**: R-1a が常に `Omitted` に畳んでいた Body class を、
  §9.1 の条件——`body_mode == Reveal` **かつ** field の `AuditFieldKey` が `reveal_body_fields` に
  ある **かつ** `original_bytes <= max_revealed_body_bytes`（`max_revealed_body_bytes > 0`）——を
  すべて満たすときだけ `Revealed { class: Body, value, original_bytes }` にする。1 つでも満たさなければ
  R-1a と同じく `Omitted { class: Body, original_bytes }` のままとする。filesystem host-call
  （tree 唯一の監査対象境界、R-1a と同じ 4 builtin〔`read_file` / `read_lines` / `write_file` /
  `append_file`〕）の `request` body・`response` body・`arguments` 各要素（自由文の書き込み内容）を対象に
  する。path 引数（`AuditFieldClass::Path`）・Secret・Identifier・Public の畳み規則は R-1a のまま一切
  変えない。

- **allow-list のキー（§9.1 どおり、新設しない）**: Reveal 可否は §9.1 の `AuditFieldKey`
  （`{ operation: String, direction: AuditDirection, field: String }`）で引く。R-1b はこの型を
  そのまま使い、新しいキー型を作らない。各単位の割り当ては次のとおり固定する。
  - `operation` = host function 名（R-1a が `request.function` / `resource.action` に載せている
    Identifier と同じ文字列。`read_file` / `read_lines` / `write_file` / `append_file`）。
  - `direction` = その body がどちらの payload に現れるかで決める。`request` body と `request` の
    `arguments` 要素は `AuditDirection::Request`、`response` body は `AuditDirection::Response`。
  - `field` = payload の key。`request`/`response` の自由文 body は `"body"`、`arguments` の各要素は
    §9.1 の「name または 0 始まり argument index」どおり **0 始まりの index の 10 進文字列**
    （`"0"`、`"1"`、…）とする。R-1a の `arguments` は arg[0]=path・arg[1]=書き込み内容なので、Body の
    Reveal 対象になり得るのは write/append の `"1"` だけである（arg[0] は Path class で対象外）。
  - **根拠**: §9.1 は `AuditFieldKey` を allow-list の要素型として既に定め、`field` を「name または
    0 始まり argument index」と規定している。R-1b はこの規定を host-call payload の実際の key 名
    （`"body"`）と `arguments` の index 文字列へ機械的に対応づけるだけで、新たな識別子体系を導入しない。
    operation に host function 名を使うのは、R-1a が同じ名前を payload の Identifier として既に露出して
    いるため、host が allow-list を書くときに参照できる安定ラベルになるからである。

- **`max_revealed_body_bytes` の比較対象と上限超過時の表現（§9.1）**: 比較対象は当該 field の
  `original_bytes`、すなわち **redaction 前の canonical subtree 長**（R-1a の代用規則どおり、strict CBOR
  スライスまでは値の UTF-8 byte 長で代用する。body は原本文字列の byte 長）とする。`original_bytes >
  max_revealed_body_bytes` の body は §9.1 どおり **truncation せず subtree 全体を `Omitted { class:
  Body, original_bytes }`** にする。prefix も 1 byte も残さない（prefix を残すと secret が漏れうるため）。
  §9.1 の「`truncated = true` ではなく `omitted = true` と byte 数を記録する」は、R-1a の `AuditField`
  表現では「variant が `Omitted` であること（truncation variant を持たない）」と「`original_bytes` に
  原本 byte 長が入ること」で満たす。`max_revealed_body_bytes` の既定は 0 なので、既定 policy では
  `original_bytes <= 0` を満たす body が無く（空 body の `original_bytes` も 0 だが、空 body は
  allow-list に載っても Reveal する値が無い）、実質すべて `Omitted` のままになる。
  - **根拠**: §9.1 が「上限を超えた body は truncation せず全体を omit」「prefix だけを残して secret を
    漏らさない」と明記している。比較対象を `original_bytes`（redaction 前の subtree 長）にするのは、
    §9.1 が Body Reveal の条件を「上限内」と定め、`original_bytes` を「redaction 前の canonical subtree
    payload 長」と定義しているため、両者の突合が仕様の意図どおりになる。

- **class 間の優先順位（§9.1、allow-list より class 規則が優先）**: Reveal 条件を満たしても、次の
  class 規則が allow-list より優先し、body Reveal には **到達しない**。
  - **Secret は常に `Omitted`**（mode 変更不可・走査しない、§9.1）。allow-list に載っていても Secret
    class の field は `fold_audit_field` の Secret 分岐で先に `Omitted` になる（R-1a の畳み順を変えない）。
  - **Path は decision 由来の規則が優先**（Allow=`HmacSha256` / Deny=`Omitted`、R-1a の R-AT-01/02）。
    `arguments` の path 引数（arg[0]）は Path class なので、allow-list に `"0"` を載せても body Reveal の
    対象にならない（Path 分岐で処理され Body 分岐へ来ない）。
  - **64 段を超える nesting は `Body`/`Omitted` へ縮退**（§9.1）。縮退した subtree は Body class の
    `Omitted` になり、allow-list に載っていても Reveal しない（縮退先が `Omitted` 固定であることは §9.1 の
    既定であり、R-1b はこれを Reveal へ昇格させない）。R-1a の filesystem payload は `arguments` が 1 段
    （`Sequence` の要素はスカラ）なので 64 段には達しないが、縮退規則と allow-list の優先関係を本スライスで
    確定しておく。
  - 優先順位をまとめると **Secret > Path（decision 規則）> 64 段縮退 > body allow-list Reveal** であり、
    body Reveal は「Body class として `fold_audit_field` の Body 分岐に到達し、かつ §9.1 の 3 条件を満たす」
    ときだけ起きる。
  - **根拠**: §9.1 は「Secret の親は必ず subtree 全体を `Omitted`」「Body は `body_mode == Reveal` かつ
    key が allow-list にあり上限内の場合だけ `Revealed`」「64 段を超える subtree は Body/Omitted へ縮退」
    と、class 規則を Body Reveal 条件の前段として規定している。R-1b はこの順序をそのまま実装し、allow-list
    を class 規則の後ろに置く。

- **`redaction_policy_id` の扱い（R-1a の実配線を踏襲）**: `ExecutionStarted.redaction_policy_id` は
  R-1a どおり注入 policy の `policy_id`（§9.1 の host 指定 `String`）を**そのまま**反映する。allow-list が
  非空の policy でも R-1b は `policy_id` の決め方・既定値・format に手を入れない（既定 policy は allow-list
  が空のままなので `"default-r1"` を維持する）。allow-list 非空 policy に特定の `policy_id` を要求するか、
  allow-list の内容を `policy_id` へ反映するか（例: 内容ハッシュを含める）は §9.1 の「`policy_id` は host が
  付ける安定ラベル・内容ハッシュではない」に反し得る API/format の約束になるため、本スライスでは決めず
  PR 本文の「判断待ち」へ回す。
  - **根拠**: §9.1 が `policy_id` を「host が付ける安定ラベル（内容ハッシュではない）」と定義し、R-1a の
    R-AT-04 が「注入値をそのまま反映」を確定している。R-1b は Body の畳み規則だけを変え、この契約は維持する。

- **policy 注入経路は R-1a のまま（公開 setter を新設しない）**: R-1b は facade の既定 policy
  （`RedactionPolicy::default()`、allow-list 空・`max_revealed_body_bytes = 0`）を変えない。allow-list を
  非空にした policy を注入する経路は、R-1a が置いた `#[doc(hidden)] pub` の test shim
  （`EngineBuilder::audit_redaction_policy_for_test`）をそのまま使い、受入基準のテストもこの shim 経由で
  allow-list 入り policy を注入する。host が production で allow-list 付き policy を設定する**公開 API**
  （`EngineBuilder::audit_redaction_policy` などの安定 setter）は、選択肢があり公開契約を増やすため、
  R-1a と同じく sink 必須化（§1.1）スライスへ延期し、R-1b では決めない（詳細は PR 本文「判断待ち」）。
  - **根拠**: R-1a の slice 定義が「公開 setter は追加しない・sink 必須化スライスへ延期」「test shim で
    注入」を確定している。R-1b は Body Reveal の意味論を有効化する縦切りであり、公開 API の設計を伴わない。

- **opt-in・非破壊（既定 policy で R-1a と 1 byte も変わらない）**: sink なし経路（`run_guarded`）は
  redaction を一切行わず、観測結果・出力 byte・exit code は不変（R-1a のまま）。sink あり経路でも、既定
  policy（allow-list 空・`max_revealed_body_bytes = 0`）では §9.1 の Reveal 条件を満たす body が存在せず、
  `fold_audit_field` の Body 分岐は R-1a と同じ `Omitted` を返す。したがって既定 policy での payload・
  `redaction_policy_id`・`original_bytes`・envelope 列は R-1a と **byte 単位で完全一致**する（R1b-AT-06 で
  固定）。挙動が変わるのは allow-list を非空にした policy を test shim 経由で注入したときだけで、その場合も
  R-1a の byte 推定据え置き（host-call event は 128 固定見積もり）を維持するため、sequence・yield 位置・
  B-2 の queue byte 会計は不変である（payload の**中身**だけが `Omitted` から `Revealed` へ変わる）。

- **byte 推定は R-1b でも据え置く（§9.2、非破壊の前提）**: R-1b は `estimate_event_bytes`
  （`src/audit.rs`）を**変更しない**（R-1a と同じ理由。host-call lifecycle event は payload 非依存の
  128 固定見積もりのまま）。Body を Reveal しても見積もり長は 128 固定で動かないため、B-2 の queue byte
  会計・yield 位置は allow-list の有無に関わらず不変になる。payload を実サイズで見積もる正確化は strict
  deterministic CBOR（§9.2）スライスへ延期する（R-1a と同じ割り切り）。

- **逸脱（R-1b 時点で残るもの、後続スライスへ延期）**:
  - **公開 setter**（`EngineBuilder::audit_redaction_policy`）と `ConfigError` への接続は sink 必須化
    （§1.1）スライスへ延期する（R-1a と同じ）。R-1b の allow-list 注入は test shim 経由だけ。
  - **allow-list 非空 policy の `policy_id` 契約**（特定値の要求・内容反映の有無）は決めず、PR 本文の
    「判断待ち」へ回す。R-1b は R-1a の「注入値をそのまま反映」を維持する。
  - **byte 推定の正確化**（`estimate_event_bytes` を payload 依存の実 encode 長へ）は strict CBOR
    （§9.2）スライスへ延期する。Reveal された body が 128 を超える encode 長になっても、R-1b は見積もりを
    据え置くため §11 の `max_encoded_bytes` / 60 KiB 判定は 128 概算に対して行われ、strict CBOR まで
    不正確なまま（R-1a と同じ逸脱）。
  - **60 KiB 縮退規則**（§9 の Body → Path → Identifier 縮退・`EventTooLarge`）は正確な byte 推定が
    前提のため strict CBOR スライスへ延期する（R-1a と同じ）。Reveal した body が大きい場合でも R-1b は
    `max_revealed_body_bytes` 上限（超過時は全体 `Omitted`）で有界化し、縮退規則には依存しない。
  - **fs builtin 全体の監査範囲**（`rename` ほか非課金 fs builtin への監査 triple 拡張）は別 slice
    （R-1a の逸脱と同じ「fs builtin 監査範囲」slice）。R-1b は R-1a と同じ 4 builtin だけを対象とする。
  - **VM 対応**（Slice 6）。監査 sink と `VmExperimental` の同時設定は従来どおり build 時に拒否する。
  - **record/replay の redaction 再適用**（§12）は record/replay スライス（§6）へ延期する。

- **変更箇所（見込み）**:
  - `src/audit.rs`: `fold_audit_field` の `AuditFieldClass::Body` 分岐を、§9.1 の 3 条件
    （`body_mode == Reveal` ∧ key ∈ `reveal_body_fields` ∧ `original_bytes <= max_revealed_body_bytes`
    かつ `max_revealed_body_bytes > 0`）を満たすとき `Revealed { class: Body, value, original_bytes }`、
    満たさなければ `Omitted { class: Body, original_bytes }` にする。allow-list 判定に必要な
    `AuditFieldKey`（`operation` / `direction` / `field`）と Reveal する `value` を呼び出し側から
    受け取れるよう、Body 用の畳み口（`fold_audit_field` の引数追加または Body 専用 helper）を整える。
    Secret / Path / 縮退の畳み規則は変えない。`RedactionPolicy` の Body Reveal 条件を doc に明記する。
  - `src/builtin_core.rs`: `host_call_triple` の `body_field` helper が、`request`/`response`/`arguments`
    の各 body について `AuditFieldKey`（host function 名・direction・key 名または index 文字列）と
    原本の `AuditValue`（Reveal される場合に載せる自由文の `AuditScalar::Utf8` 等）を組んで Body の
    畳み口へ渡すようにする。allow-list に無い・上限超過・既定 policy のときは従来どおり `Omitted`。
    path 引数（Path class）・Identifier・Public の経路は変えない。
  - `src/embedding.rs` / `src/eval.rs`: 変更なし（policy は R-1a の受け渡し経路をそのまま使う。
    test shim・`redaction_policy_id` 配線は R-1a のまま）。

- **受入基準（R-1b）**:
  - **R1b-AT-01（allow-list + 上限内で Reveal）**: `body_mode = Reveal`・当該 body の `AuditFieldKey` を
    `reveal_body_fields` に含め・`max_revealed_body_bytes` を body 長以上にした policy を注入すると、その
    body field が `Revealed { class: Body, value, original_bytes }` になり、`value` に原本の自由文が、
    `original_bytes` に redaction 前の byte 長（R-1b の代用規則＝UTF-8 byte 長）が入る（§9.1）。
  - **R1b-AT-02（上限超過は全体 Omit・truncation しない）**: `original_bytes > max_revealed_body_bytes`
    の body は、allow-list に載り `body_mode = Reveal` でも `Omitted { class: Body, original_bytes }` に
    なる。prefix を含め原本の byte が payload に 1 byte も現れず、`original_bytes` に原本長が入る（§9.1
    「truncation せず全体 omit・prefix を残さない」）。
  - **R1b-AT-03（allow-list 外は Omit）**: `AuditFieldKey` が `reveal_body_fields` に無い body は、
    `body_mode = Reveal`・上限内でも `Omitted { class: Body }` のままになる。`direction` 違い・`field`
    違い・`operation`（host function 名）違いのいずれでもキーが一致しなければ Reveal しない（§9.1）。
  - **R1b-AT-04（class 優先順位）**: allow-list に載っていても (a) Secret class は常に `Omitted`、
    (b) `arguments` の path 引数（arg[0]＝Path class）は decision 規則（Allow=`HmacSha256`/Deny=`Omitted`）に
    従い body Reveal に到達しない、(c) 64 段を超える nesting で Body/Omitted へ縮退した subtree は Reveal
    しない。優先順位 Secret > Path > 64 段縮退 > body allow-list Reveal を満たす（§9.1）。
  - **R1b-AT-05（`body_mode != Reveal` では Reveal しない）**: allow-list に載り上限内でも、
    `body_mode = Omit`（既定）または `body_mode = HmacSha256` の policy では body が `Revealed` にならない
    （§9.1 の 3 条件は `body_mode == Reveal` を含む）。既定 policy（`body_mode = Omit`）がこのケースを兼ねる。
  - **R1b-AT-06（既定 policy で R-1a と byte 一致・非破壊）**: 既定 policy（allow-list 空・
    `max_revealed_body_bytes = 0`・`body_mode = Omit`）では、payload・`redaction_policy_id`・
    `original_bytes`・envelope 列・sequence・yield 位置が R-1a と **1 byte も変わらない**。既存
    `tests/audit_redaction.rs` / `tests/audit_core.rs` / `tests/audit_hostcall.rs` /
    `tests/audit_yield_resume.rs` / `tests/audit_backpressure.rs` / `tests/audit_queue_bytes.rs` が
    無改変で緑。sink なし経路の出力 byte・exit code が不変。既存テストの期待値が変わる場合は実装を止めて
    報告する。
  - **R1b-AT-07（決定性）**: 同じ script・同じ `hmac_key`・同じ allow-list 入り policy では、Reveal 結果と
    envelope 列が 100 回の実行で一致する（§15.1）。Reveal は原本値をそのまま載せるだけで乱数源に触れない。
  - **R1b-AT-08（byte 計上の不変）**: R-1b は `estimate_event_bytes` を据え置くため、allow-list の有無・
    Reveal の有無に関わらず host-call event の push 時計上 byte（128 固定 + envelope 固定部）が R-1a/B-2 と
    変わらず、journal の `committed_bytes` 増分とも一致し続ける（B2-AT-10 の不変条件を維持）。
  - VM は対象外（監査 sink と `VmExperimental` の同時設定は build 時に拒否）。

- **テスト配置**: `tests/audit_redaction.rs`（R1b-AT-01〜05・07 を allow-list 入り policy の test shim
  注入で追加）。R1b-AT-06 は既存 `tests/audit_*.rs` の無改変緑 ＋ 既定 policy payload の期待値不変で担保。
  R1b-AT-08 は `src/audit.rs` の unit test（見積もり据え置きと Body 畳み規則）で担保。allow-list 判定・
  class 優先順位の畳み規則は `src/audit.rs::fold_audit_field` と `src/builtin_core.rs::host_call_triple_tests`
  の unit test に Reveal/Omit の分岐ケースを追加する。

#### audit-strict-cbor の sub-slice 分割

> 状態: 設計のみ（本小節以下 4 小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。

`slices.toml` の `audit-strict-cbor`（strict deterministic CBOR、§9.2）は、次の 4 つを含む。

1. §9.2 の encoder 本体（schema v1 の全型の deterministic CBOR と、§11 の size pass / write pass）
2. journal・audit drain queue の byte 計測を naive 推定（`estimate_encoded_bytes` / `estimate_event_bytes`、host-call 系は 128 固定）から encoder の実長へ差し替えること
3. `original_bytes` と Path の HMAC 入力を §9.1/§9.2 の「redaction 前 subtree の canonical encoding」へ揃えること
4. §7.2 の 60 KiB 縮退規則（Body → Path → Identifier の `Omitted` 化、`EventTooLarge`、Terminal の `Emergency` 置換）

まとめると `src/` の差分は 700 行を超え、触る仕組みも encoder・journal/queue 会計・redaction・縮退の 4 つになる。[開発ループ手順書](loop-runbook.md)「スライスの大きさの目安」（400 行・仕組み 1 つ・受入基準 5 項目）に収まらないため、c1〜c4 の 4 スライスに分ける。元の id `audit-strict-cbor` は置き換えて残さない。「strict CBOR スライス」と書かれた既存の延期先（R-1a/R-1b/B-2 小節、逸脱一覧）は c1〜c4 全体を指す。

| スライス | 仕組み | 依存 | 受入基準 |
|---|---|---|---|
| audit-strict-cbor-c1 | encoder 本体（`src/audit.rs` 内、crate 内部） | A-1 | SC-AT-01..05 |
| audit-strict-cbor-c2 | journal・queue の byte 計測の差し替え | c1 | SC-AT-06..10 |
| audit-strict-cbor-c3 | `original_bytes`・HMAC 入力の canonical encoding 化（redaction） | c1 | SC-AT-11..15 |
| audit-strict-cbor-c4 | 60 KiB 縮退規則と Terminal `Emergency` | c2・c3 | SC-AT-16..20 |

c1 は byte 計測にも redaction にも配線しないため、c1 だけでは観測できる挙動は変わらない。挙動（`committed_bytes`・yield 位置・digest・`original_bytes`）が変わるのは c2 以降である。

#### audit-strict-cbor-c1 実装スライス（§9.2 encoder 本体と size pass）

> 状態: **未実装**（設計のみ）。仕様（§9.1・§9.2・§11）が正本であり、以下は c1 で実装する範囲と延期する範囲の記録である。

- **実装範囲**:
  - §9.2 の deterministic CBOR encoder を `src/audit.rs` の中に置く（新しい依存 crate は足さない。SHA-256/HMAC と同じく自前実装）。primitive（unsigned/negative integer の最短幅、定長 text/byte string、array header、bool/null）と、§9.2 の合成規則（struct = 宣言順 array、enum = `[tag, ...]`、`Option` = `[0]` / `[1, v]`、`BTreeMap` = `[[k, v], ...]`、Vec = 元順、`i128` = 16 byte BE byte string、Float = 8 byte BE byte string、u128 の `execution_id` = 16 byte BE byte string、`MonotonicInstant` = u64 tick のみ）を実装する。`HostTimestamp` は field 1 つの struct なので、§9.2 の一般規則どおり 1 要素の array `[bstr(16)]`（array header 1 + byte string header 1 + 16 = 18 byte 固定）として encode する。
  - schema v1 の全型に encode を与える: `AuditEnvelope`・`HostTimestamp`・`AuditEvent`（8 variant、tag 0〜7）・`AuditYieldReason`（`AdmissionPhase` を含む）・`Backend`・`ExecutionMode`・`CapabilityDecisionKind`・`HostCallOutcome`・`EffectStatus`・`BudgetChargeReason`・`BudgetResource`・`TerminalOutcome`・`BudgetConfig`・`BudgetUsage`・`BudgetCounters`・`BudgetPeaks`・`AuditErrorPayload`・`AuditError`・`AuditFrame`・`AuditPayload`・`AuditField`・`AuditFieldClass`・`AuditValue`・`AuditScalar`。tag は各 enum の Rust 宣言順（§7.2・§9.1 の宣言順と同じ）を 0 始まりで振る。fieldless enum（`AuditFieldClass` など。field を持つ variant は常に `[tag, field...]`）は §9.2 の一般規則どおり `[tag]` で encode する（下記の判断 Q1 = A）。`BudgetConfig` 系の field 順は [実行予算・協調実行仕様](execution-control.md) の宣言順（現行 `src/budget.rs` と一致）を使う。
  - §11 の 2 pass を 1 つの encoder で持つ。同じ走査を「長さだけ数える出力」（size pass）と「`Vec<u8>` へ書く出力」（write pass）に通す形にし、size pass は checked arithmetic で長さを返す（overflow は `None` / error）。別実装の size 推定を持たない（§9.2 末尾）。
  - 入口は crate 内部（`pub(crate)`）の 2 関数程度に絞る（例: envelope を encode して bytes を返す関数、event 本体と envelope 固定部の長さを返す関数）。c1 時点では本番経路から呼ばれないため、未使用警告を c1 の間だけ局所的に許す（`#[cfg_attr(not(test), expect(dead_code))]` など。c2 で使われた時点で外れる書き方にする）。
- **範囲外（逸脱・延期）**:
  - journal・queue の byte 計測の差し替えは c2。c1 の間は逸脱一覧の「128 固定見積もり」行と未実装範囲の「strict deterministic CBOR」行はそのまま残る（c1 の done PR では逸脱一覧を変えない）。
  - `original_bytes`・HMAC 入力は c3、60 KiB 縮退と `Emergency` は c4。
  - **encoder の公開**（host が envelope の canonical bytes を得る公開関数、sink へ bytes を渡す API）は行わない。`AuditSink` は従来どおり `Arc<[AuditEnvelope]>` を受け取る。公開面は sink 必須化（§1.1）または record/replay（§6）のスライスで、record store の fingerprint（§9.2 `RecordedHostRequest`）とあわせて決める。`RecordedHostRequest` の encode も c1 の範囲外（record/replay スライス）。
  - `AuditFrame.module_id` / `AuditError.module_id` は現行の型（`String` / `Option<String>`）のまま encode する（逸脱一覧の該当行）。`AuditField` への型変更は c1 の範囲外。
  - VM は対象外。
- **判断 Q1（kamonabe の選択: A）**: §9.1 の class（`AuditFieldClass` などの field を持たない enum。`AuditField` の variant は field を持つので常に `[tag, field...]` で、Q1 の対象外）を、§9.2 の一般規則どおり `[tag]`（array、例 `0x81 0x00`、2 byte）で encode するか、§9.1 の文言どおり bare u8（例 `0x00`、1 byte）で encode するか。変更前の spec は 2 通りに読め、どちらを採るかで全 `AuditField` の byte 列・`original_bytes`・digest・journal の byte 会計が変わる。
  - A（推奨）: 一般規則どおり `[tag]`。例外の無い 1 つの規則で済み、encoder も検証も単純になる。根拠: manifesto 原則 8（小さく理解可能な中核）・原則 5（予測可能性）、§9.2 の一般規則。
  - B: §9.1 の文言どおり bare u8。`AuditField` 1 つあたり 1 byte 小さいが、fieldless enum の中で class だけが例外になる。根拠: §9.1 の文言。
  - **選択: A**（kamonabe の選択、2026-10-24、PR #256）。§9.1 と本小節の実装範囲へ反映した。
- **受入基準（c1）**:
  - **SC-AT-01（primitive の golden）**: unsigned integer の幅の境界（0・23・24・255・256・65535・65536・2^32−1・2^32・u64::MAX）、負の i64（−1・−24・−25・i64::MIN）、空と非空の text / byte string、`Option` の `None` / `Some`、`i128`（0・−1・i128::MIN・i128::MAX）の 16 byte BE、Float bits の 8 byte BE が、手で組んだ期待 byte 列と一致する（RFC 8949 §4.2.1 の最短幅・定長）。
  - **SC-AT-02（schema v1 の全型の golden）**: `AuditEvent` の 8 variant と、上記の全 enum の全 variant について、§9.2 の tag と field 順で組んだ期待 byte 列と一致する。`AuditEnvelope` は `[schema_version, execution_id(16), source_hash(32), language_revision, sequence, timestamp, event]` の順になる。
  - **SC-AT-03（size pass と write pass の一致）**: SC-AT-01/02 の全ケースと、極値（全 u64 field が u64::MAX、長い text、64 段 nesting の `AuditValue`）で、size pass の長さが write pass の byte 長と一致する。size pass の加算は checked で、overflow を検出できる（unit test で overflow 経路を直接呼ぶ）。
  - **SC-AT-04（決定性）**: 同じ値は 100 回 encode しても同じ byte 列になる。`BTreeMap` / `AuditValue::Object` は挿入順に関係なく UTF-8 key byte 順で出る。clock instance だけが異なる（tick は同じ）`MonotonicInstant` を含む `BudgetConfig` は同じ byte 列になる（§9.2・§15.1）。
  - **SC-AT-05（非破壊）**: 既存の `tests/audit_*.rs` が無改変で緑。sink なし経路・sink あり経路とも観測結果（envelope 列・`committed_bytes`・yield 位置・出力 byte・exit code）が変わらない（c1 は計測にも redaction にも配線しない）。
- **想定の変更規模**: `src/audit.rs` に約 350〜400 行（primitive と 2 pass で約 100 行、残りは型ごとの定型の encode）。テストは `src/audit.rs` の unit test（golden の期待 byte 列）。他の `src/` ファイルは変えない。仕組みは encoder 1 つ、受入基準は 5 項目。
- **テスト配置**: SC-AT-01〜04 は `src/audit.rs` の unit test（`cbor_` 接頭辞）。SC-AT-05 は既存の `tests/audit_*.rs` の無改変緑。

#### audit-strict-cbor-c2 実装スライス（journal・audit drain queue の byte 計測を encoder の実長へ差し替え）

> 状態: **未実装**（設計のみ）。c1 が done になってから着手する。

- **実装範囲**:
  - journal（`AuditJournal::append_normal` / `append_terminal`）が計上する byte を、c1 の encoder で測った envelope の実 encode 長にする（§11「encoded byte数は9.2節のdeterministic CBORでencodeした実byte長」）。append の前に size pass で長さを求めて budget 判定に使い、write pass を行う場合はその長さと一致しなければ `AuditFailure::InvariantViolation`（internal audit failure、fail-closed）とする。
  - audit drain queue（B-2、`AuditQueueMeter`）は、sequence 確定前の event を「envelope 固定部の上限値（sequence を u64 の最大幅 9 byte とみなす。timestamp は `[bstr(16)]` の 18 byte 固定、`language_revision` は execution 内で不変）＋ event 本体の実 encode 長」で計上する（B-2 小節「逸脱」に書いた方針どおり）。ack 時は push 時に足した値と同じ値を引く。
  - `estimate_encoded_bytes` / `estimate_envelope_overhead_bytes` / `estimate_event_bytes` を encoder の size pass へ置き換える（関数名を残すかどうかは実装者に任せる。naive 推定の実装は削除する）。
  - `can_reserve_host_call` の 60 KiB / close reserve の判定は現行どおり（定数による上限値）とし、変えない。
- **範囲外（逸脱・延期）**: `original_bytes`・HMAC は c3、60 KiB 縮退は c4。§11 の pre-effect reservation（逸脱一覧の該当行）と関数内の queue soft limit（B-2 の逸脱）は変えない。VM は対象外。
- **c2 の done PR で行う逸脱一覧の更新**: 「128 固定見積もり」の行と未実装範囲の「strict deterministic CBOR」行を削除する。
- **受入基準（c2）**:
  - **SC-AT-06（journal の実長）**: Started・host-call triple・`BudgetCharged`・`Yielded`/`Resumed`・Terminal を含む実行で、journal の `committed_bytes`（Terminal は reserve 側）が各 envelope の c1 encoder による byte 長の和と一致する。Reveal された body を含む host-call event は payload に応じた長さで計上される（128 固定でない）。
  - **SC-AT-07（queue の上限値計上）**: B2-AT-10 を置き換える。各 event の push 時計上値は、同じ event を journal へ append したときの増分以上で、その差は sequence の encode 幅の差（0〜8 byte）に限られる。flush 後に queue は 0 へ戻る。
  - **SC-AT-08（実長での上限判定）**: `max_encoded_bytes` を小さく注入した実行で、実長の合計が通常枠を超えた時点で `AuditFailure::BudgetExceeded`、単一 event の実長が通常枠を超えると `EventTooLarge` になり、Terminal は予約枠で必ず append される（§10.1・§11）。
  - **SC-AT-09（回帰の更新範囲）**: 既存の `tests/audit_*.rs` は、byte 値に依存する期待値（`committed_bytes` の値、`tests/audit_queue_bytes.rs` の yield が起きる位置）だけを更新し、それ以外（event の中身・sequence・triple の完全性・§8 の順序）は無改変で緑。sink なし経路は不変。
  - **SC-AT-10（決定性）**: 同じ script・同じ注入 budget・同じ sink 応答列で、`committed_bytes` と yield 位置と envelope 列が 100 回一致する（§15.1）。
- **想定の変更規模**: `src/audit.rs`・`src/eval.rs`・`src/embedding.rs`・`src/budget.rs` で約 80〜150 行（推定関数の置き換えと呼び出し側）。仕組みは監査の byte 会計 1 つ。

**`ready` にする設計 PR の確かめ**（2026-11-25。c1 が done（実装 PR #261）になった後の main 4d12771 で確かめた。上の実装範囲・範囲外・受入基準・想定の変更規模は変えない。
判断の候補 Q5・Q6 を設計 PR #519 に出した。選ばれた内容はこの下に追記する）:

- c1 の encoder は `src/audit.rs` の `pub(crate) mod cbor` にあり、c2 が使う入口は `cbor::encoded_len`（size pass、checked）・`cbor::encode_to_vec`
  （size pass の長さと write pass の byte 長が違えば `CborError::LengthMismatch`）・`cbor::envelope_fixed_len_upper_bound(language_revision)`
  （sequence を `u64::MAX` の 9 byte とみなした envelope 固定部の上限値。上の queue の計上規則のための入口）の 3 つである。
  `cbor` モジュールの `#![cfg_attr(not(test), expect(dead_code))]` は c1 の間だけの許可なので、c2 で本番経路から使った時点で外す（残る未使用の項目があれば項目ごとに許す）。
- 置き換える呼び出し点は次のとおり（main 4d12771）。journal: `AuditJournal::append_normal` の `estimate_encoded_bytes(envelope)`。
  queue: `Evaluator::audit_queue_admit` / `audit_queue_release`（`src/eval.rs`。`estimate_event_bytes`）、`AuditQueueMeter.envelope_overhead` を張る
  `src/embedding.rs` の `set_audit_queue` の呼び出し（`estimate_envelope_overhead_bytes`）、`BudgetChargeAccumulator::push_finalized` /
  `finalized_queue_bytes`（`src/audit.rs`。確定済み `BudgetCharged` の queue 計上）。release は push と同じ規則で event から測り直すので、
  envelope 固定部の上限値が execution の中で不変である限り「push 時に足した値と同じ値を引く」を満たす。
- `append_terminal` は現在 byte を数えていない（event 数・byte の通常枠を検査せず、sequence だけを払い出す）。SC-AT-06 の「Terminal は reserve 側」の
  数え方は判断の候補 Q6 にした。
- size pass の長さが `u64` を超える（`CborError::LengthOverflow`）event は、その長さが通常枠（`u64` 以下）を必ず超えるので、journal では §11 と
  SC-AT-08 の「単一 event の実長が通常枠を超える」に当たり `AuditFailure::EventTooLarge` とする。queue の計上は現行の飽和加算と同じく `u64::MAX`
  に飽和させる（その event の push で queue は上限を超え、yield・backpressure の既存の経路に入る）。これは上の実装範囲から従うもので、判断ではない。
- naive 推定そのものを固定している `src/` の unit test（`src/audit.rs` の R-AT-08 `r_at_08_estimate_event_bytes_frozen_for_host_call_events` と
  host-call event の `estimate_event_bytes == 128` の検査、`src/audit.rs`・`src/eval.rs` の B2-AT-10 の検査）は、推定の実装を削除するのにあわせて
  SC-AT-06（journal の実長）・SC-AT-07（B2-AT-10 の置き換え）の unit test へ置き換える。SC-AT-09 の「無改変で緑」は `tests/audit_*.rs` についての条件で、
  これらの unit test は対象外である（R-AT-08 は「R-1 では 128 固定を据え置く」ことの確かめで、strict CBOR スライスで naive 推定全体を差し替えることは R-1 小節が予定している）。
- `estimate_encoded_bytes` は `pub fn` で、`pub mod audit` を通して `tsumugi::audit::estimate_encoded_bytes` として crate の外から呼べる（crate root の
  `pub use` には無い）。上の実装範囲は「関数名を残すかどうかは実装者に任せる」としているが、公開 API に当たるので判断の候補 Q5 にした。
  `estimate_envelope_overhead_bytes` / `estimate_event_bytes` は `pub(crate)` なので実装者に任せたままでよい。
- 規模は手順書 §14.1 の目安（`src/` 1000 行以内・仕組み 1 つ・受入基準 5 項目以内）に収まる。`src/budget.rs` は呼び出し点に無く、変えずに済む見込み
  （上の見積もりの範囲に含めたままでよい）。

**判断 Q5・Q6 の記録**（判断役が選択（PR #519、Q5=A、Q6=A）。2026-11-25 の設計 PR #519 の追加の commit で反映）:

- **Q5（公開関数 `tsumugi::audit::estimate_encoded_bytes` の扱い）= A**: 公開面から外す（削除するか `pub(crate)` にする。crate 内は `cbor::encoded_len` を使う）。
  外から呼べる関数を消す破壊的変更なので、c2 の実装 PR で [組み込みAPI仕様](embedding-api.md) §13.1 の表に 1 行記録する（表の文言は crate root の公開型についてだが、
  公開 API の変更の記録を 1 か所に置く原則 9 に沿って同じ表に書く）。上の実装範囲の「関数名を残すかどうかは実装者に任せる」は、この関数については
  この決定で置き換わる（`pub(crate)` の 2 関数は実装者に任せたまま）。理由: manifesto 原則 8（名前が「estimate」のまま実長を返す関数や、encoder の長さだけを
  先に見せる公開関数を増やさない）。c1 小節の範囲外「encoder の公開は行わない」（公開面は sink 必須化・record/replay のスライスで決める）と食い違わないのは A だけ。
  alpha の破壊的変更は §13.1 への記録を条件に受容される。採らなかったもの: B（名前と意味が食い違う関数を公開面に残し、encoder の公開を事実上先に行う）、
  C（公開関数を新しく足し、後続へ送った公開面の判断を c2 で先取りする）。
- **Q6（Terminal の byte の数え方）= A**: `append_terminal` で Terminal の実長を size pass で測り、journal の非公開 field（例 `terminal_bytes`）に記録する。
  上限とは比べず、c4 までは reserve（`terminal_reserve_bytes`）を超えても append する。SC-AT-06 の「Terminal は reserve 側」は、`committed_bytes + terminal_bytes` が
  全 envelope の実長の和と一致することで確かめる。公開 API は変わらない。理由: §11「Started と Terminal も encoded bytes へ含める」「Terminal は専用 reserve だけを使い、
  通常上限を使い切っても必ず append できる」と §10.1 を両方満たすのは A だけで、SC-AT-06 を c2 の中で検証でき受入基準を動かさずに済む（manifesto 原則 7・原則 8）。
  採らなかったもの: B（§11 の「Terminal も数える」が c4 まで満たされず、受入基準の範囲が変わる）、C（Terminal を欠いた監査列を作り、原則 6・7 と §10.1・§11 に反しうる）。
  - **残る逸脱**: c4 までの間は「Terminal の実長が `terminal_reserve_bytes` を超えても append する」ことが §11 の reserve に対する逸脱として残る
    （Terminal が reserve を超えうる状態は c2 の前から同じで、A が新しく上限を緩めるわけではない。60 KiB 縮退と Terminal の `Emergency` は c4、SC-AT-18）。
    c2 の done PR は、上の「c2 の done PR で行う逸脱一覧の更新」に加えて、逸脱一覧にこの行（§11、延期先 c4）を足す。c4 の done PR でその行を削除する。

#### audit-strict-cbor-c3 実装スライス（`original_bytes` と Path HMAC 入力を canonical encoding へ）

> 状態: **未実装**（設計のみ）。c1 が done になってから着手する。判断 Q2・Q3 は kamonabe の選択（Q2 = A、Q3 = 3a・3b・3c とも A）で決まり、以下の実装範囲はその選択で書いている（§9.1 にも反映済み）。

- **実装範囲**:
  - `AuditField` の `original_bytes` を、その field の redaction 前の値（`AuditValue`）の §9.2 encoding の byte 長にする（Q3a = A）。入れ子の値は（Q3b = A）、子 field をすべて `Revealed`（各子の class はそのまま、子自身の `original_bytes` も同じ規則で下から求めた値）とした redaction 前 subtree を encode して測る。`AuditValue` へ写せない子は `Omitted { class, original_bytes: 0 }` のまま置く（要素は落とさず、Sequence の長さと argument index を保つ）。対象は R-1a/R-1b の host-call payload（Path・Body・`arguments` の各要素と外側の `Sequence`）。
  - Path の HMAC-SHA-256 の入力を、canonical label の生 byte から「label を値とする `AuditValue::Scalar(AuditScalar::Utf8(label))` の §9.2 encoding」へ変える（§9.1「field payload全体」・§9.2 末尾。Q3a = A）。Deny で label を使わない規則（R-1a）は変えない。
  - R-1b の `max_revealed_body_bytes` との比較は新しい `original_bytes`（CBOR の header を含む長さ）で行う（Q3c = A）。
  - 引数の型エラーで `AuditValue` へ写せない引数（文字列でない引数など）は、現行どおり `original_bytes = 0` の `Omitted` とする（Q2 = A、§9.1）。
- **範囲外（逸脱・延期）**: 60 KiB 縮退は c4。`AuditFrame.module_id` の型は変えない。VM は対象外。
- **c3 の done PR で行う逸脱一覧の更新**: 「`original_bytes` を UTF-8 byte 長で代用」の行と「HMAC 入力が label の生 byte」の行を削除する。
- **判断 Q2（kamonabe の選択: A）**: 引数の型エラーで引数が文字列でないとき（現在は `original_bytes = 0`）、`original_bytes` をどうするか。script の値（Int・List・関数など）を `AuditValue` へ写す規則は spec に無い。
  - A（推奨）: 0 のままとし、§9.1 に「`AuditValue` へ写せない引数（型エラー）は `original_bytes = 0` の `Omitted`」と明記する。型エラーの引数は Path/Body として意味を持たず、写像の規則を足さずに済む。根拠: manifesto 原則 8・原則 5、§9.1。
  - B: script の値を `AuditValue` へ写す規則（Null/Bool/Int/Float/String → Scalar、List → Sequence、Dict → Object、関数などは型名）を §9.1 に足し、その encode 長を測る。§9.1 の定義を文字どおり満たすが、record 用の Value encoding（§9.2 `RecordedHostRequest`）と別の写像が増える。
- **判断 Q3（kamonabe の選択: 3a・3b・3c とも A）**: redaction 前 subtree の encoding の定義（§9.1「field payload全体」・§9.2「redaction前subtree」はどちらにも読める。`AuditField::Revealed` 全体は `original_bytes` を含み循環するので候補から外す）。
  - **3a. Path の HMAC 入力**: A（推奨）`AuditValue::Scalar(AuditScalar::Utf8(label))` の encoding（field の値として他の field と同じ規則で測れ、`original_bytes` と同じ入力になる。根拠: §9.1「field payload全体」、manifesto 原則 8）。B: label の CBOR text 単体（`AuditValue`/`AuditScalar` の tag を含まない。§9.1「canonical resource label」に近い）。どちらでも digest の値は現行から変わる。
  - **3b. 入れ子の `original_bytes`**: A（推奨）子 field をすべて `Revealed`（各子の class はそのまま）にし、子の `original_bytes` も同じ規則で下から求めた subtree の encode 長（子を単独で測った値と親の中の子の値が一致し、決定的。根拠: §9.1「redaction前のcanonical subtree payload長」、manifesto 原則 5）。B: 子の `original_bytes` を 0 とみなして測る（再帰が無く単純だが、親の中の子の表現が実際の Revealed 子と一致しない）。
  - **3c. R-1b の上限比較**: A（推奨）CBOR header を含む新しい `original_bytes` と比較する（§9.1 の「上限内」と `original_bytes` が同じ量を指し、比較対象が 1 つで済む。Reveal の境界が header 分ずれる。根拠: §9.1、R-1b 小節の「比較対象は `original_bytes`」）。B: 原本の UTF-8 byte 長と比較する（host が設定する上限の意味が R-1b のまま変わらない。比較用の長さを `original_bytes` と別に持つ）。
- **受入基準（c3）**:
  - **SC-AT-11**: Path（Allow / Deny）・Body（write/append の内容、read の response）・`arguments` の各要素の `original_bytes` が、redaction 前の値の §9.2 encoding の長さと一致する（例: 5 byte の ASCII 文字列は `Scalar(Utf8)` の encode 長）。
  - **SC-AT-12**: Path の digest が `HMAC-SHA-256(hmac_key, deterministic_cbor(Scalar(Utf8(label))))` と一致する（既知の key・label による test vector）。同じ key・label なら一致し、key か label が違えば変わる（§15.4）。
  - **SC-AT-13**: R-1b の上限判定が新しい `original_bytes` で行われる。上限と等しい body は Reveal され、1 byte 超えると全体 `Omitted` になる（境界が CBOR header 分ずれることを固定する）。
  - **SC-AT-14**: canary を入れた path・body が encode 後の byte 列に平文で現れない（§15.4）。同じ入力では 100 回一致する。
  - **SC-AT-15**: 外側の `arguments`（`Sequence`）の `original_bytes` が、子をすべて `Revealed` とした redaction 前 subtree の encode 長と一致する。型エラーの引数（`AuditValue` へ写せない引数）を含む `arguments` では、その子を `Omitted { class, original_bytes: 0 }` として測った長さと一致する。
- **想定の変更規模**: `src/audit.rs`・`src/builtin_core.rs` で約 100〜180 行（判断 #650 Q1 で約 60〜120 行から見直した。下の「判断 #650 Q1 の記録」）。既存の R-1a/R-1b のテストの `original_bytes` と digest の期待値を更新する。仕組みは redaction 1 つ。

**`ready` にする設計 PR の確かめ**（2026-12-03。c1 が done（実装 PR #261）、c2 が done（実装 PR #522）になった後の main 0849acc で確かめた。上の実装範囲・範囲外・受入基準・想定の変更規模は変えない（想定の変更規模は、その後の判断 #650 Q1 で約 100〜180 行に見直した）。
判断の候補 Q7〜Q9 を設計 PR #649 に出した。選ばれた内容はこの下に追記する）:

- c3 が使う c1 の入口は `src/audit.rs` の `cbor::encoded_len`（size pass、checked）と `cbor::Encode` の write pass（HMAC の入力の byte 列）である。`cbor::Encode` は
  `AuditValue`・`AuditScalar`・`AuditField` に実装済みで、`original_bytes` はこの trait の size pass で測る（§9.2 末尾の「別実装の size 推定を持たない」）。
  測るときと HMAC の入力を作るときに値を複製しないこと（借用した値で測る）は、下の「判断 #650 Q1 の記録」による。
  `encode_to_vec` には c1 の間だけの `#[cfg_attr(not(test), expect(dead_code))]` が残っているので、c3 で本番経路から使った時点で外す（使わなければ残す）。
- 置き換える計算点は次のとおり（main 0849acc）。どれも `src/builtin_core.rs` にある。
  - `fs_host_call_triple` の `requested_path_bytes`（先頭の Str 引数の UTF-8 byte 長、無ければ 0）。Deny の resource の Path と `arguments` の第 1 要素の
    `original_bytes` に使われる。
  - `host_call_triple_with_bodies` の `path_field`（Allow の Path は label の UTF-8 byte 長）、`body_field` に渡す `request_bytes` / `response_bytes`、
    `arguments` の外側の `arguments_original_bytes`（子の byte 長の和）。
  - `host_call_body_values` の `allows_body_reveal(.., request_bytes / response_bytes)` の比較と、`read_lines` の各行の `Revealed { original_bytes: s.len() }`。
  - `identifier_field` の `value.len()`（判断の候補 Q7）。
  - HMAC は `src/audit.rs` の `RedactionPolicy::hmac_path`（`label.as_bytes()` を入力にしている）。
- `HostCallStarted.request_bytes` / `HostCallFinished.response_bytes`（§7.2 の event の field）は I/O の原本の byte 長のままで、c3 は変えない。
  変わるのは `AuditField` の `original_bytes` と Path の digest だけである。そのため `tests/audit_redaction.rs` の R-AT-03 の `original_bytes == request_bytes` の
  検査は、上の想定の変更規模の「既存の R-1a/R-1b のテストの `original_bytes` の期待値を更新する」に当たる。
- 「文字列でない引数（型エラー）の `original_bytes = 0`」（Q2 = A）と「空文字列の path（`Scalar(Utf8(""))` の encode 長で 0 でない）」を区別するため、
  requested path は byte 長でなく `Option<&str>` 相当で受け渡す必要がある（実装範囲から従うもので、判断ではない。公開関数の引数に当たる部分は Q8）。
- c2 で journal と audit drain queue の byte 計測が実長になったので、`original_bytes` が増える（CBOR の header の分と、整数の encode 幅が変わる分）と
  host-call event の encode 長も変わり、`committed_bytes` と queue 上限による yield の位置が動きうる。main 0849acc の `tests/audit_*.rs` には `committed_bytes` の
  値や yield の位置を固定する期待値は無い（yield の回数は `>=` で見ている）ので、無改変で緑の見込みである。値を固定する検査が見つかったら、c2 の SC-AT-09 と
  同じく byte 値に依存する期待値だけを更新する（判断ではない）。
- 本文（`read_file` の response、`write_file`・`append_file` の内容、`read_lines` の各行）・path・`arguments` の `original_bytes` を測るために値を
  `AuditValue` へ複製しない。借用した値のまま同じ encoder の size pass を通す（下の「判断 #650 Q1 の記録」。設計 PR #649 の初めの記述「複製するかどうかは
  実装者に任せる」は、この規則に置き換わった）。
- `cbor::encoded_len` の `CborError::LengthOverflow` は、メモリ上の値の encode 長が `u64` を超えないので本番経路では起きない。起きた場合の扱いは、
  `original_bytes` は c2 の queue の計上と同じく `u64::MAX` に飽和させ、HMAC は入力を作れないので raw を出さない `Omitted { class: Path, .. }` に畳む
  （R-1a の fail-safe の畳みと同じ向き。実装範囲から従うもので、判断ではない）。
- **VM**: 上の範囲外の「VM は対象外」は、VM の監査が配線される前（初版の設計 PR #256）の記述である。今は tree（`src/builtin.rs` の `fs_host_call_triple` の
  呼び出し）と VM（`src/vm.rs` の `exec_builtin` の同じ呼び出し）が同じ `crate::builtin_core::fs_host_call_triple` で payload を組むので（audit-vm-triple-a。
  VM 専用の写しは無い）、c3 の変更はそのまま両方の backend に当たる。VM 専用の変更は要らない。tree と VM の差分テストへの追加をどの受入基準で行うかは
  判断の候補 Q9 にした（手順書 §14.1 の「tree と VM の両方に当てる変更」）。
- **触る trust boundary と脅威**（ドキュメント運用ガイド「ready の条件」の 5）: [脅威モデル](threat-model.md) §6 の B5（audit sink。redaction 済み event だけを
  出す情報流出の境界）。TM-010（audit event への path・body の漏えい）: 変わるのは `original_bytes` の値（長さ）と Path の digest の入力だけで、raw の path・body を
  出さない規則（Path は HMAC か `Omitted`、Body は allow-list の Reveal だけ、Deny は label を使わない）は変えない。SC-AT-14（canary が encode 後の byte 列に
  平文で現れない）と既存の TM-AT-10・R-AT-01〜03 で確かめる。`original_bytes` が表すのは、従来どおり redaction 前の値の長さ（Deny では requested path の長さで、
  label の長さではない）である。HMAC の鍵が固定値であること（冒頭の逸脱一覧の「既定 `hmac_key`」の行）は c3 で変わらず、辞書攻撃への耐性も変わらない。
  TM-017（backend 差）: tree と VM が同じ関数で payload を組むことを、Q9 の差分テストで gate する。TM-011（event の drop・reorder）: event の数・順序・sequence は
  変えず、既存の TM-AT-11 で確かめる。B2（capability dispatcher）・B3（host function）は変えない。
- 規模は手順書 §14.1 の目安（`src/` 1000 行以内・仕組み 1 つ・受入基準 5 項目以内）に収まる。Q7 を A にしても `identifier_field` の数行が増えるだけで、
  上の見積もり（`src/audit.rs`・`src/builtin_core.rs` で約 60〜120 行）の範囲に入る（見積もりはその後の判断 #650 Q1 で約 100〜180 行に見直した）。Q9 を A にした場合の差分テストの追加は `tests/vm_parity.rs` の
  テストで、`src/` の行数に数えない。

**判断 Q7〜Q9 の記録**（判断役が選択（PR #649、Q7=A、Q8=A、Q9=A）。2026-12-03 の設計 PR #649 の追加の commit で反映）:

- **Q7（Identifier の field の `original_bytes`）= A**: c3 に含める。`identifier_field`（host-call payload の `function`・`capability`・`rule_id`・`action`）も
  `Scalar(Utf8(value))` の §9.2 encode 長を `original_bytes` にする。上の実装範囲の「対象は … Path・Body・`arguments` の各要素と外側の `Sequence`」は、
  この決定で Identifier の field を加えた範囲に置き換わる。受入基準の ID は増やさず、SC-AT-11 の確かめに Identifier の field を加える
  （SC-AT-11 は「Path（Allow / Deny）・Body・`arguments` の各要素・Identifier の field（`function`・`capability`・`rule_id`・`action`）の `original_bytes` が、
  redaction 前の値の §9.2 encoding の長さと一致する」と読む）。理由: §9.1 は class を問わず `original_bytes` を redaction 前の canonical subtree 長と定めており、
  c3 の done PR が逸脱一覧の「`original_bytes` を UTF-8 byte 長で代用」の行を偽りなく削除できるのは A だけである。同じ payload の中で `original_bytes` の意味が
  1 つになり（manifesto 原則 5）、スライスを 1 本増やさず同じ encoder の size pass で測る（原則 8）。採らなかったもの: B（同じ event の中で field ごとに長さの
  意味が違う状態を逸脱として残し、上の「行を削除する」とも食い違う）。
- **Q8（公開関数 `tsumugi::builtin_core::host_call_triple`）= A**: 公開面から外す（`pub(crate)` にするか削除する）。crate 内の unit test は
  `host_call_triple_with_bodies` か `fs_host_call_triple` を使い、requested path は crate 内で `Option<&str>` 相当で受け渡す。外から呼べる関数を消す
  破壊的変更なので、**c3 の実装 PR で [組み込みAPI仕様](embedding-api.md) §13.1 の表に 1 行記録する**（c2 の Q5 = A と同じ扱い。記録はこの決定の条件である）。
  関数を削除する場合は、[設計](design.md) の `src/builtin_core.rs` の構成図（`is_host_call_builtin, emits_host_call_triple, host_call_triple, ...` の行）の
  名前も同じ実装 PR で実在する関数（`fs_host_call_triple` など）に直す（`pub(crate)` で残す場合は直さなくてよい。構成図は crate 内の関数を並べたもので、
  公開を表さない）。理由: 本番経路は tree・VM とも `pub(crate)` の `fs_host_call_triple` で、payload の組み立てという内部の形を公開面に固定し続ける理由が無い
  （優先順位の表「小さく監査可能な中核」、原則 8）。c1 小節の範囲外「encoder の公開は行わない」と c2 の Q5 = A の前例に揃う。採らなかったもの: B（同じく
  壊れるうえに内部の payload 組み立てを公開面に残す）、C（同じ名前・型の引数の意味が黙って変わり、外の呼び出し側は正しい値を渡せず誤りも検出されない。
  原則 5・原則 9 に反しうる）。
- **Q9（tree と VM の差分テスト）= A**: 受入基準の ID は増やさず、SC-AT-14 に次の確かめを加える。SC-AT-14 は「canary を入れた path・body が encode 後の
  byte 列に平文で現れない（§15.4）。同じ入力では 100 回一致する。**加えて、`tests/vm_parity.rs` の監査の軸に redaction policy を注入するケース（Path の
  Allow・Deny、型エラーの引数を含む `arguments`、`max_revealed_body_bytes` とちょうど等しい `original_bytes` の body の Reveal）を足し、tree と VM の
  envelope 列が一致することを既知の差分一覧の gate（`KNOWN_DIFFS`）に載せる**」と読む。監査の軸の `AuditCase` には policy の項目を足す（`None` は既定の
  policy で、既存のケースは変えない）。理由: 手順書 §14.1 の 2 つの条件（受入基準に §6.7 の差分テストへの追加を含める・受入基準は 5 項目以内）を両方満たすのは
  A だけで、追加はテストだけなので `src/` の規模に効かない（原則 5・原則 9）。採らなかったもの: B（§14.1 の 5 項目の上限を超え、c4 の SC-AT-16..20 との番号の
  並びも崩す）、C（§14.1 の条件を外し、tree と VM の差を検査にかけない。原則 5 に反しうる）。

**判断 #650 Q1 の記録**（判断役が選択（issue #650、Q1=A）。設計 PR #649 の審査（manifesto-gate、head `3ee885b`）の疑い（原則 3）を受けた needs-design issue #650 で選ばれ、
2026-12-03 の設計し直す PR で反映した。上の実装範囲・範囲外・受入基準の ID と目標は変えない）:

- **Q1（`original_bytes` と Path の HMAC 入力を測るときの本文の複製）= A**: 測るためだけの本文の複製を禁じる。
  - 長さは借用した値のまま、同じ `cbor::Encode` の size pass で測る。例: `&str` を持つ借用の scalar（と、それを子に持つ借用の `Revealed` の field・`Sequence`）に
    `cbor::Encode` を実装し、`cbor::encoded_len` に通す。owned の `AuditValue`・`AuditScalar`・`AuditField` の encode と借用の型の encode は同じ関数
    （`cbor::text`・`tagged` など）を通し、長さの式を別に書かない（§9.2 末尾）。借用の型と owned の型で encode の byte 列が一致することを unit test で確かめる。
  - この規則は、Body（`write_file`・`append_file` の内容、`read_file` の response、`read_lines` の各行と行の `Sequence`）、Path（Allow の label・Deny の
    requested path）、`arguments` の各要素と外側の `Sequence`（子をすべて `Revealed` とした redaction 前 subtree。Q3b = A）、Identifier の field（Q7 = A）の
    すべての `original_bytes` と、R-1b の `allows_body_reveal` の比較に渡す長さに当てる。どれも redaction 前の subtree を owned の値として組まずに測る。
  - 本文を `AuditValue` へ複製するのは、今と同じく `host_call_body_values` で `allows_body_reveal` を満たして Reveal する本文だけで、大きさはホストが設定する
    `max_revealed_body_bytes` 以下に限られる（R-1b の「条件をすべて満たすときだけ `Revealed`」）。既定の policy（`max_revealed_body_bytes = 0`）と、上限を
    超える本文では、本文の複製を作らない。
  - Path の HMAC の入力（`Scalar(Utf8(label))` の §9.2 encoding。Q3a = A）も、借用の label の write pass で作る。今の `hmac_sha256` は inner の入力
    （`ipad ‖ message`）を 1 つの `Vec` に組んでおり、c3 はこの 1 つの確保に encoding を直接書き込む（`CborOut` は `Vec<u8>` に実装済み）。label を owned の
    `AuditValue` に複製したり、`encode_to_vec` で別の `Vec` を作ってから inner の入力へ写したりしない。path の長さに比例する確保は今と同じ 1 つで、
    CBOR の header の分（最大 9 byte と `AuditValue`・`AuditScalar` の tag の分）だけ増える。
  - **SC-AT-13 の確かめに加えるもの**（受入基準の ID は増やさない）: Reveal しない本文（既定の policy、`max_revealed_body_bytes` を 1 byte 超える本文）では
    本文の複製が作られない。例: Reveal しない経路で `host_call_body_values` が `request`・`response` とも `None` を返し、同じ本文の `original_bytes` が借用の値の
    size pass で返る（上限とちょうど等しい本文の Reveal と並べる）ことを `src/builtin_core.rs` の unit test で確かめる。SC-AT-13 は「R-1b の上限判定が新しい
    `original_bytes` で行われる。上限と等しい body は Reveal され、1 byte 超えると全体 `Omitted` になる（境界が CBOR header 分ずれることを固定する）。
    **加えて、Reveal しない本文（既定の policy、上限を超える本文）では本文の複製が作られず、`original_bytes` は借用した値の size pass で測られる**」と読む。
  - 理由: [マニフェスト](manifesto.md) 原則 3（script が消費できる資源をホストが制御できる）に対して、script が大きさを決める本文（1 つあたり最大
    `max_single_string_bytes`、既定 8 MiB）の分だけ、heap に課金されずホストが上限を選べない確保を host call ごとに c3 で増やさない。今のコード（main 0849acc）は
    `host_call_body_values`（`src/builtin_core.rs:1419-1474`）で Reveal する本文だけを `to_string()` で複製し、`cbor::text`（`src/audit.rs:2537`）は `&str` を
    受け取るので、A は今の確保の範囲を保ったまま実現できる。優先順位の表の「制御可能な最悪時負荷」「小さく監査可能な中核」、原則 8（同じ encoder の size pass 1 つ）、
    §9.2 末尾、R-1b の「条件をすべて満たすときだけ `Revealed`」。SC-AT-13 に足すのは検査を足す向きである（原則 9）。
  - 採らなかったもの: B（測るための複製を許し、heap の課金（`max_live_heap_bytes`）に通す。監査 sink の有無で同じ script・同じ budget の結果（heap 上限による
    失敗の有無）が変わりうり、冒頭の逸脱一覧 A-1 の「sink 未設定時は既存挙動と bit-identical」と原則 5 に反しうる。観測できる挙動を変え、課金の点を tree と VM で
    揃える新しい設計も要る）、C（測るための複製を許し課金もしない。ホストが上限を選べない確保を host call ごとに許し、原則 3 に反しうる。「一時的に解放される」は
    最悪時の負荷の上限にならない（原則 1））。
  - 想定の変更規模: 借用の型（scalar・`Revealed` の field・`Sequence`）とその `cbor::Encode` の実装、`hmac_sha256` の入力の受け取り方の変更、unit test の分が増える。
    小節の見積もり（`src/audit.rs`・`src/builtin_core.rs` で約 60〜120 行）を約 100〜180 行に見直す。仕組みは redaction 1 つ、受入基準は 5 項目のままで、
    手順書 §14.1 の目安に収まる。

#### audit-strict-cbor-c4 実装スライス（60 KiB 縮退規則と Terminal `Emergency`）

> 状態: **未実装**（設計のみ）。c2・c3 が done になってから着手する。判断 Q4 は kamonabe の選択（A: class ごと）で決まり、以下の実装範囲はその選択で書いている（§7.2 にも反映済み）。

- **実装範囲**:
  - 通常 event の実 encode 長が 60 KiB を超える場合、§7.2 のとおり Body → Path → Identifier の順に、class ごとにまとめて（Q4 = A。その class の `AuditField` をすべて）`Omitted { class, original_bytes }` へ縮退して測り直し、それでも超える event は `AuditFailure::EventTooLarge`（fail-closed）とする。縮退は event を評価器 buffer へ積む前（queue 計上の前）に行い、queue と journal は縮退後の長さを使う。Secret と、`AuditField` でない field（関数名・capability 名・error code など）は縮退の対象にしない。
  - Terminal は、`Full(AuditError)` を含む Terminal 全体の実長が 60 KiB を超える場合に `Emergency { code, message_id, full_error_bytes, full_error_sha256 }` へ置き換える。`full_error_bytes` と `full_error_sha256` は redaction 済み `AuditError` の §9.2 encoding に対して求める。Emergency の Terminal 全体は 4 KiB 以下になる（code / message_id は各 128 byte まで）。
- **範囲外**: `max_revealed_body_bytes` の既定や allow-list の規則は変えない。VM は対象外。
- **c4 の done PR で行う逸脱一覧の更新**: 未実装範囲の「60 KiB 縮退規則」行を削除する。
- **判断 Q4（kamonabe の選択: A）**: §7.2「Body/Path/Identifierの順にOmittedへ縮退」をどの粒度で行うか。
  - A（推奨）: class ごと。event 内の Body をすべて `Omitted` にして測り直し、まだ超えれば Path をすべて、次に Identifier をすべて `Omitted` にする。段は最大 3 つで、結果が入力から一意に決まり、実装・検証が単純。根拠: manifesto 原則 5・原則 8、§7.2 の文言の素直な読み方。
  - B: field ごと。同じ class の中で大きい field から 1 つずつ `Omitted` にし、60 KiB 以下になったら止める。残る情報は多いが、同じ長さのときの順番などの規則を新しく決める必要があり、測り直しの回数も増える。
- **受入基準（c4）**:
  - **SC-AT-16**: Reveal で 60 KiB を超える Body を持つ event が、Body の `Omitted` 化で 60 KiB 以下に収まり、`original_bytes` は保持される。
  - **SC-AT-17**: Body を縮退しても超える場合は Path、次に Identifier を縮退する。全部縮退しても超える event は `EventTooLarge` で AuditFailure terminal になる（§10.1）。
  - **SC-AT-18**: Terminal の `Full` が 60 KiB を超える場合に `Emergency` になり、`full_error_bytes`・`full_error_sha256` が `AuditError` の encoding と一致し、Terminal 全体が 4 KiB 以下になる。
  - **SC-AT-19**: 60 KiB 以下の event は縮退されず、c3 時点と byte 単位で一致する（既存テストは無改変で緑）。
  - **SC-AT-20**: 同じ入力では縮退結果と envelope 列が 100 回一致する（§15.1）。
- **想定の変更規模**: `src/audit.rs`・`src/eval.rs`（または event を積む箇所）・`src/embedding.rs` で約 100〜180 行。仕組みは縮退 1 つ。

**`ready` にする設計 PR の確かめ**（2026-12-04。c2 が done（実装 PR #522）、c3 が done（実装 PR #653）になった後の main 09a71b4 で確かめた。上の実装範囲・範囲外・受入基準・想定の変更規模は変えない。
判断の候補 Q10〜Q12 を設計 PR #678 に出した。選ばれた内容はこの下に追記する）:

- 縮退の対象になる event と field: 通常 event のうち `AuditField` を持つのは host-call triple（`CapabilityDecision.resource`・`HostCallStarted.request`・
  `HostCallFinished.response` の `AuditPayload`）だけで、組み立ては tree・VM とも `src/builtin_core.rs` の `fs_host_call_triple` である。
  `request.fields["arguments"]` は class `Public` の `Revealed` で、値の `AuditValue::Sequence` の要素に Path・Body の `AuditField` を持つ。
  したがって「event 内の Body をすべて」は、payload の直下の field だけでなく、`Revealed` の値（`Sequence`・`Object`）の中に入れ子になった field も含む
  （外側が `Public` でも中の Body は縮退する）。縮退した field の子は `Omitted` に含まれて消えるので、それより下は見ない。縮退は `original_bytes`
  を変えず（入れ子の親の `original_bytes` も変えない）、`class` は元の field の class のままにする。`HmacSha256` の Path も `Omitted { class: Path, .. }` にする。
  これは上の実装範囲（Q4 = A）から従うもので、判断ではない。
- 既定の `RedactionPolicy` は `max_revealed_body_bytes = 0` で Body を Reveal しないので、既定の設定の host-call event は 60 KiB に届かない。
  SC-AT-16 の確かめは、c3 と同じくテスト用 shim `audit_redaction_policy_for_test` で `max_revealed_body_bytes` を 60 KiB より大きくし、
  60 KiB を超える file を `read_file` で読む実行で行う。Body・Path・Identifier をすべて縮退すると fs の host-call event は数百 byte に収まるので、
  SC-AT-17 の「全部縮退しても超える event」は公開の入口からは作れない。SC-AT-17 のその部分は、`Public` の大きな `Revealed` field を持つ event を組んで
  縮退の関数と journal に直接渡す unit test で確かめる（`EventTooLarge` から `AuditFailure` の Terminal に至る経路は c2 の SC-AT-08 で確かめ済みの既存の経路）。
- 縮退を入れる点: tree は `Evaluator::push_audit_event`（`src/eval.rs`）、VM は `Vm::push_audit_event`（`src/vm.rs`）で、どちらも
  `audit_queue_admit` の前に event を受け取る。縮退は `src/audit.rs` の 1 つの関数に置き、両方の `push_audit_event` から `audit_queue_admit` の前に呼ぶ
  （VM の写しを作らない）。上の範囲外の「VM は対象外」は、VM の監査が配線される前（初版の設計 PR #256）の記述で、c3 の確かめの「VM」の項と同じく、
  今は VM も同じ event を buffer へ積むので c4 の変更は両方の backend に当たる。差分テストの扱いは判断の候補 Q12 にした（手順書 §14.1）。
  監査 queue の計器が無い（sink を設定しても監査を通さない CLI の shim の）経路では event は drain されないので、測らず縮退もしない
  （観測できる挙動は変わらず、測る費用だけを省く。判断ではない）。
- 60 KiB を何の長さと比べるか（push の時点では sequence が決まっておらず envelope の実長が分からない）は判断の候補 Q10 にした。
  journal の `AuditJournal::append_normal`（`src/audit.rs`）は、今は単一 event を通常枠全体（`max_encoded_bytes − terminal_reserve_bytes`）とだけ比べるので、
  §7.2・§11 の「通常 event は最大 60 KiB、超えれば `EventTooLarge`」の検査を足す（縮退の後もなお超える event はここで `EventTooLarge` になる。
  B-2 小節の「event 単体の size 検査は journal 側に任せる」と同じ置き場所）。
- Terminal: `AuditEvent::Terminal` の組み立ては tree・VM 共通の `src/embedding.rs` の監査付き driver（`audit_error_payload_from` と
  `journal.append_terminal` の間）にあり、`Emergency` への置き換えはここに 1 か所入れる。sequence が決まった後なので、上の実装範囲どおり Terminal の envelope の
  実長で判定する。`full_error_bytes` は `AuditError` 単体（`Full` の tag を含まない）の §9.2 encode 長、`full_error_sha256` はその write pass の byte 列の SHA-256
  （既存の自前実装 `src/embedding.rs` の `sha256`）とする。`Emergency` の `code`・`message_id` は 128 byte 以下の最も長い UTF-8 の文字境界で切る
  （今の値は `ErrorCode` の ASCII の安定文字列で 128 byte に届かないので、実際には切られない）。どれも上の実装範囲と §7.2 から従うもので、判断ではない。
  なお `append_terminal` は今も上限と比べず append する（c2 の Q6 = A）。c4 で Terminal は 60 KiB 以下（`Emergency` なら 4 KiB 以下）になるので、
  §11 の 64 KiB の reserve に必ず収まる。
- 今の `AuditError` の組み立て（`audit_error_payload_from`）は、§7.2 の `AuditFrame.function` の「最大 256 UTF-8 bytes」と `AuditError.code`・`message_id` の
  「最大 128 UTF-8 bytes」を切り詰めない（trace の 32 frame の上限だけを守る）。関数名の長さは source の大きさでだけ有界なので、長い関数名の 32 frame の trace で
  `Full` が 60 KiB を超えうる。設計 PR #678 を出した時点では冒頭の逸脱一覧にこの行が無かった（下の Q11 の記録のとおり、同じ PR で足した）。c4 でこの切り詰めを入れるかどうかは判断の候補 Q11 にした。
- **c4 の done PR で行う逸脱一覧の更新**（上の項に加える）: c2 の判断 Q6 = A の「残る逸脱」のとおり、逸脱一覧の「Terminal の実 encode 長が
  `terminal_reserve_bytes` を超えても append する」行（§11、延期先 c4）も削除する。
- 既存のテストへの影響: main 09a71b4 の `tests/audit_*.rs` と `tests/vm_parity.rs` の監査の軸に、60 KiB を超える event や `Full` を作るケースは無い
  （c3 の SC-AT-13 の Reveal の境界のケースは数十 byte）。SC-AT-19（60 KiB 以下は縮退せず c3 と byte 単位で一致、既存テストは無改変で緑）はそのまま確かめられる見込みである。
- **触る trust boundary と脅威**（ドキュメント運用ガイド「ready の条件」の 5）: [脅威モデル](threat-model.md) §6 の B5（audit sink）。
  TM-010（audit event への path・body の漏えい）: 縮退は `Revealed`・`HmacSha256` を `Omitted` にする向きだけで、新しく値を出さない。`Emergency` は redaction 済みの
  `AuditError` の長さと SHA-256 だけを持つ（redaction 前の値を hash しない）。SC-AT-16・SC-AT-18 と既存の TM-AT-10・SC-AT-14 で確かめる。
  TM-011（event の drop・reorder で監査から隠す）: 収まらない event は捨てずに `EventTooLarge` の fail-closed にし（SC-AT-17）、Terminal は `Emergency` で必ず reserve に
  収める（SC-AT-18）。event の数・順序・sequence は変えない（既存の TM-AT-11）。TM-017（backend 差）: 縮退の関数を tree と VM で共有し、Q12 の差分テストで gate する。
  原則 1・3 の負荷: 縮退の測り直しは 1 event につき最大 3 回の size pass で、event の大きさに比例する（入力の大きさは I/O の budget で有界、§11 末尾）。B2・B3 は変えない。
- 規模は手順書 §14.1 の目安に収まる。縮退の関数（入れ子の field の走査と最大 3 段の測り直し）約 60〜90 行、journal の 60 KiB の検査約 10 行、`Emergency` の置き換え約 30〜50 行、
  tree・VM の呼び出し点で数行で、上の見積もり（約 100〜180 行）の範囲に入る。Q11 を B にすると切り詰めの約 15〜30 行が増える（それでも約 200 行以内）。
  仕組みは縮退 1 つ（tree と VM に同じ変更）、受入基準は 5 項目のまま。Q12 を A にした場合の差分テストの追加は `tests/vm_parity.rs` のテストで、`src/` の行数に数えない。

**判断 Q10〜Q12 の記録**（判断役が選択（PR #678、Q10=A、Q11=A、Q12=A）。2026-12-04 の設計 PR #678 の追加の commit で反映。
決定 https://github.com/kamonabe1927/Tsumugi/pull/678#issuecomment-7425028446 。上の実装範囲・範囲外・受入基準の ID・想定の変更規模は変えない）:

- **Q10（通常 event の 60 KiB を、縮退する点で何の長さと比べるか）= A**: 判断役が選択（PR #678、Q10=A）。縮退は、audit drain queue と同じ
  「envelope 固定部の上限値（sequence を 9 byte とみなす。`queue_envelope_overhead_bytes`）＋ event 本体の実長」を 60 KiB と比べて行う。journal の
  `append_normal` は envelope の実長が 60 KiB を超えれば `EventTooLarge` とする。上限値は実長以上なので、push で収めた event は journal の検査を必ず通る。
  実長が 60 KiB 以下でも上限値との差（0〜8 byte）の範囲で縮退する event がありうる。これは §7.2 の「最大 60 KiB」を保守の側に倒す読み方で、上限を外れる event は作らない。
  **SC-AT-19 の「60 KiB 以下」はこの上限値で読む**（「上限値で 60 KiB 以下の event は縮退されず、c3 時点と byte 単位で一致する」）。
  理由: push の時点で分かる量のうち envelope の実長以上になるのはこの上限値だけで、c2 の queue の計上規則（audit drain queue は同じ上限値で計上する）と数え方が 1 つになり、
  上の実装範囲の「縮退は buffer へ積む前に行い、queue と journal は縮退後の長さを使う」とも合う。上限値は execution の中で不変なので結果は入力から決まる（原則 5）。
  §11 の HostCallStarted の「最大 60 KiB」の reserve が envelope の byte に対して成り立つ（原則 3）。
  採らなかったもの: B（journal の append 時に envelope の実長で縮退する。上の実装範囲の「縮退は queue 計上の前」と食い違い、queue が縮退前の長さで計上して要らない
  backpressure を起こしうる（原則 1・4）。tree と VM の push の共有点でなく journal 側に縮退を置く形にもなる）、C（event 本体の encode 長だけを比べる。envelope が
  60 KiB を固定部の分だけ超え、§11 の reserve が守る上限を外れる。マニフェストに反しうる（原則 3・原則 6））。
- **Q11（`AuditError` の組み立てが §7.2 の 256・128 byte の上限で切り詰めない点）= A**: 判断役が選択（PR #678、Q11=A）。c4 では切り詰めを入れない。
  長い関数名の 32 frame の trace で `Full` が 60 KiB を超えても c4 の `Emergency` が受けるので、Terminal は §11 の 64 KiB の reserve に収まり、予算と fail-closed は
  崩れない（原則 3・6）。SC-AT-18 はこの公開の入口（長い関数名の 32 frame の trace）で確かめる。
  - **逸脱一覧の行**: 冒頭の逸脱一覧に「`audit_error_payload_from`（`src/embedding.rs`）が `AuditFrame.function`（§7.2 で最大 256 UTF-8 bytes）と
    `AuditError.code`・`message_id`（最大 128 UTF-8 bytes）を切り詰めない」行（§7.2、発生スライスは `message_id` の安定 ID の行（loop:drift #429 D-126）と同じ A-1）を、
    はじめ c4 の done PR で足すとしていたが、審査の引き継ぎ（PR #678 のコメント。loop-guard §4.3）を受けてこの設計 PR #678 の追加の commit で足した。
    切り詰める後続のスライスは `fix-audit-error-field-truncate`（`slices.toml` の `todo`、`lineage = "audit-strict-cbor-c4"`）で、切り詰めの規則（文字境界・切ったことの印の有無）は
    その設計 PR で決める。c4 の done PR はこの行を削除しない（c4 では切り詰めないため）。残すとき、行の「今は `Full` をそのまま append し…reserve を超えうる」と
    「audit-strict-cbor-c4 の後は…」の文を、c4 の後の形（超える `Full` は `Emergency` に置き換わり reserve に収まる）に直す。
  - 理由: c4 の境界（仕組みは縮退 1 つ）を変えない（原則 8）。§7.2 との差は逸脱一覧に見える形で残す（原則 9）。この状態は c4 の前から同じで、A が上限を緩めるものではない。
  - 採らなかったもの: B（c4 で UTF-8 の文字境界で切り詰める。マニフェストには反しないが、切り詰めの規則（文字境界・切ったことの印の有無）という新しい決定が要り、
    設計とレビューを経ずに範囲が広がる。`Full` が 60 KiB に届かなくなり `Emergency` を unit test でしか確かめられなくなる）。
- **Q12（tree と VM の差分テスト）= A**: 判断役が選択（PR #678、Q12=A）。受入基準の ID は増やさず、SC-AT-20 に次の確かめを加える。SC-AT-20 は「同じ入力では
  縮退結果と envelope 列が 100 回一致する（§15.1）。**加えて、`tests/vm_parity.rs` の監査の軸に、`max_revealed_body_bytes` を 60 KiB より大きくした redaction policy で
  60 KiB を超える file を `read_file` で読むケース（Body の縮退が起きる）を足し、tree と VM の envelope 列が一致することを既知の差分一覧の gate（`KNOWN_DIFFS`）に載せる**」と読む。
  理由: 手順書 §14.1 の 2 つの条件（受入基準に差分テストへの追加を含める・受入基準は 5 項目以内）を両方満たすのは A だけで、c3 の Q9 = A と同じ形である。
  追加はテストだけで `src/` の規模に効かない（原則 5・原則 9）。採らなかったもの: B（SC-AT-21 を足す。受入基準が 6 項目になり §14.1 の上限を超える）、
  C（差分テストを足さない。縮退の呼び出し点は tree と VM に 1 つずつあり、差が出ても検査にかからない。マニフェストに反しうる（原則 5））。
- 規模: Q11 = A なので切り詰めの行は増えず、`src/` は上の見積もり（約 100〜180 行）のまま。差分テストは `tests/vm_parity.rs` に足し、`src/` の行数に数えない。

**審査の疑いによる設計し直し（issue #682、判断 Q1=A）**（2026-12-05、main 161a5fd。上の実装範囲・範囲外・受入基準の ID は変えず、
Terminal の `Emergency` への置き換えで `AuditError` の encode が失敗した場合の扱いをここで決める。上の記述と決定記録は書き換えない）:

- 経緯: 実装 PR #681 の審査が原則 7・6 で疑いとした（https://github.com/kamonabe1927/Tsumugi/pull/681#issuecomment-7427657806 ）。
  #681 の `fit_terminal_envelope`（`src/audit.rs`）は、`AuditError` の write pass（`cbor::encode_to_vec`）が失敗したとき
  `full_error_bytes = u64::MAX`・`full_error_sha256` が全 0 の `Emergency` を作って Terminal として append し、配送が通れば監査成立として outcome を返していた。
  §11 は「write passの長さが一致しなければinternal audit failureとする」と定めており、この扱いはこの小節にも逸脱一覧にも無く、test も無かった。
  loop-guard §4.3 により #681 は閉じ、判断の候補を issue #682 に出した。
- **Q1（超える Terminal を `Emergency` に置き換えるとき、`AuditError` の encoding（write pass）が失敗した場合の扱い）= A**: 判断役が選択（issue #682、Q1=A）。
  決定 https://github.com/kamonabe1927/Tsumugi/issues/682#issuecomment-7427692330 。§11 のとおり internal audit failure にし、実体の無い長さ・SHA-256 を持つ
  `Emergency` は作らない。理由: §11 の字義どおりで、c2 の journal の扱い（不一致は `AuditFailure::InvariantViolation`、fail-closed）と同じ形になる。
  監査記録に実際の encoding に対応しない値を載せず（[マニフェスト](manifesto.md) 原則 7）、不変条件の破れを既存の `AuditFailed` の outcome として表に出す
  （原則 6、優先順位の表「構造化された停止・失敗 ＞ best-effort での実行継続」、§10.1 の fail-closed）。上の「`full_error_sha256` はその write pass の byte 列の SHA-256」
  という決定を変えず、足すのは失敗の伝え方と test の差し込み口・受入の確かめだけで変更が最も小さい（原則 8）。この経路の test が無い点も差し込み口での確かめで消える（原則 9）。
  採らなかったもの: B（`full_error_bytes` と SHA-256 を write pass でなく size pass の長さと hasher への streaming で求め、長さが一致しなければ A と同じく internal
  audit failure にする。マニフェストには反せず失敗の扱いは A と同じだが、疑いを消すのに要らない変更（encoder の書き込み先の追加）を足し、上の
  「write pass の byte 列の SHA-256」の決定も変える。一時 buffer は審査が原則 3 で適合とした範囲（保持済みの `AuditError` と同じ大きさ、入力は budget で有界）で利得が小さい）、
  C（今の形の番兵の `Emergency` を決定として書き、逸脱一覧に §11 との差を足す。審査が悪化とした形のままで疑いが消えず（loop-guard §4.3）、監査記録に実体の無い値を載せ
  §11 の internal audit failure を表に出さないので、マニフェストに反しうる（原則 7・6））。
- **実装範囲への具体化**（上の実装範囲の Terminal の項と §10.1・§8 から従うもので、新しい判断ではない）:
  - `Emergency` への置き換えの関数（#681 の `fit_terminal_envelope` に当たるもの。名前は問わない）は、`AuditError` の §9.2 encoding の size pass か write pass が
    失敗したら（`CborError::LengthOverflow`・`CborError::LengthMismatch`）、置き換えた envelope でなく失敗を返す。`full_error_bytes`・`full_error_sha256` に
    番兵の値（`u64::MAX`・全 0 の hash など）を入れた `Emergency` は、どの経路でも作らない。
  - 呼び出し側（`src/embedding.rs` の監査付き driver で、Terminal の組み立てと `journal.append_terminal` の間。tree・VM の共通の 1 か所）は、その失敗を受けたら、
    §10.1（「emergency slotへ`Terminal(AuditFailure)`をappend」「callerにはTerminalがjournalへappendされた後でのみ`AuditFailed`を返す」）と
    §8 規則 10（Started のある execution には journal 上の Terminal が必ず 1 件ある）のとおり、元の Terminal の代わりに
    `Terminal { outcome: TerminalOutcome::AuditFailure, error: None, .. }` を予約 slot へ append して配送し、
    `AuditedOutcome::AuditFailed { withheld: <元の Terminal の outcome>, failure: AuditFailure::InvariantViolation }` を返す。
    Started の ack 失敗の経路（`Terminal(AuditFailure)` を emergency slot へ append して `AuditFailed` を返す）と同じ形である。
    `error` を `None` にするのは、`Full` は 60 KiB を超え、`Emergency` は求められない値を要するためで、この Terminal は 4 KiB 以下になり §11 の reserve に収まる。
    `usage`・`import_graph_hash`・`context_committed`・`host_effects_may_remain` は、元の Terminal のために求めた値をそのまま使う（どう終わったかの事実で、
    encode の失敗で変わらない。§7.2）。`withheld` は既存の `append_terminal` の失敗の分岐と同じく元の Terminal の outcome にする。
    この Terminal の配送が失敗しても `failure` は原因の `InvariantViolation` のままにする（Started の ack 失敗の経路が原因の `Sink` を返すのと同じ）。
    `append_terminal` 自身が失敗したらその失敗を返す（既存の分岐のまま）。
  - この経路に入るのは `RuntimeError`・`BudgetExceeded` の Terminal だけである（`Full(AuditError)` を持つのはこの 2 つだけで、`audit_error_payload_from` は
    Completed・Exited などには `None` を返す）。この 2 つの language-state は Terminal の組み立ての前に rollback 済み（`context_committed = false`。tree の
    `terminal_from_run_error`・VM の commit の分岐）なので、この `AuditFailed` で language-state について新しく扱うことは無い。冒頭の逸脱一覧の
    「Terminal 配送失敗後に完了済み script の language-state を rollback しない」行は Completed・Exited の配送失敗の行で、この経路は当たらないため、c4 の done PR は
    その行を変えず、新しい逸脱の行も足さない。host は `AuditFailed` を受けた context を再利用してはならない（既存の制約のまま）。
  - **test の差し込み口**: encode の失敗は通常の入力からは起きない（size pass の `u64` 超えは入力が budget で有界なので起きず、write pass の長さの不一致は encoder の
    不変条件の破れ）。そこで `#[cfg(test)]` の差し込み口（既存の `ExecutionContext` の `panic_in_run_for_test` と同じ形の test 専用の flag など）で、
    `Emergency` への置き換えの中の `AuditError` の encode を `CborError::LengthMismatch` にできるようにする。差し込み口は crate の外（`tests/` と公開 API）から見えず、
    公開 API・言語の挙動は変えない。
- **SC-AT-18 の読み足し**（受入基準の ID は増やさない。手順書 §14.1 の 5 項目以内、判断 Q1=A の指示で Q12=A と同じ形）: SC-AT-18 は「Terminal の `Full` が 60 KiB を超える場合に
  `Emergency` になり、`full_error_bytes`・`full_error_sha256` が `AuditError` の encoding と一致し、Terminal 全体が 4 KiB 以下になる。**加えて、crate 内の `#[cfg(test)]` の
  test で、上の差し込み口で `AuditError` の write pass を失敗させ、`Full` が 60 KiB を超える実行（長い関数名の 32 frame の trace）を tree と VM の監査付き経路で流すと、
  `Emergency` は作られず、sink が受け取る最後の envelope が `Terminal { outcome: AuditFailure, error: None, .. }`（journal 上の唯一の Terminal、4 KiB 以下）で、
  `run_audited` は `AuditFailed { withheld: <元の outcome>, failure: InvariantViolation }` を返す。置き換えの関数の unit test で、encode の失敗が失敗として返り
  `Emergency` を作らないことも確かめる**」と読む。差し込み口を使わない実行では SC-AT-18 の本体（値が encoding と一致する `Emergency`）のとおりである。
- **触る trust boundary と脅威**（上の項に加える）: B5。TM-011: encode の失敗でも Terminal を捨てず `Terminal(AuditFailure)` で §8 規則 10 を保ち、失敗を `AuditFailed` で表に出す。
  TM-010: 足す Terminal は `error: None` で、新しく値を出さない。TM-017: 置き換えと失敗の分岐は tree・VM の共通の 1 か所で、SC-AT-18 の読み足しを両方の backend で確かめる。
- **想定の変更規模**: 上の見積もり（約 100〜180 行）に、失敗を返す形と呼び出し側の `Terminal(AuditFailure)` の分岐で約 15〜30 行、差し込み口（`#[cfg(test)]`、数えない）を足し、
  `src/` は約 115〜210 行とする。触る仕組みは縮退 1 つ（tree と VM に同じ変更）、受入基準は 5 項目のまま。

#### fix-audit-sink-reentrancy-guard 実装スライス（sink callback 中の同じ Engine への再入検出）

> 状態: **未実装**（設計のみ）。loop:drift #263 D-9（issue #263 の Q2=A、返信なしのため推奨案で確定）で足した `fix` スライス。§10 の「sink callback中に同じEngineの…を呼んではならない。thread-local reentrancy guardで検出し`AuditSinkError::Reentrant`にする」と §15.3 の「sink callbackのEngine再入を拒否し、deadlockしない」を満たす。この設計 PR（#281）の判断待ち 2 つ、PR #281 の Q1（再入した呼び出しへ何を返すか・どの入口を対象にするか）と PR #281 の Q2（入れ子の callback で再入の印をどの実行に付けるか。レビュー指摘 2）は、返信なしのため推奨案で確定した（[開発ループ手順書](loop-runbook.md) §7.5）: Q1=A・Q2=A。以下の実装範囲と受入基準はこの選択で書いており、選んだ内容は下の「本文への反映」のとおり目標の章へ書いた。

設計時点（main `b7ce903`）の事実:

- `AuditSinkError::Reentrant` は型だけで、生成する箇所が無い（`src/audit.rs` の `AuditSinkError`）。
- facade の `Engine`（`src/embedding.rs`）は `Send + Sync`（同ファイルのコンパイル時アサーション）で、`Send + Sync` の部品（`Arc<dyn AuditSink>`・`Arc<HostFunctionRegistry>`）だけを持ち、内部に lock を持たない。sink は `EngineBuilder::audit_sink` で渡すため、sink が `Arc<Engine>` を後から受け取れば、callback の中から同じ Engine の入口を呼べる。
- sink の `submit` を呼ぶのは次の 3 か所で、どれも run を呼んだ thread の上で同期に呼ぶ: `run_audited_inner` の Started の submit と、Started 失敗時の Terminal の submit、`AuditDelivery::deliver`（host-call triple・`Yielded`/`Resumed`・`BudgetCharged`・Terminal の配送と、backpressure 中の同じ batch の再送）。
- facade の公開入口は `compile`・`link`・`link_for_repl`・`run`・`run_for_repl`・`run_audited` の 6 つである。§10 が挙げる start/poll/pause/resume/cancel は scheduler の `ExecutionHandle`（`src/engine.rs`）の操作で、scheduler の `Engine` は sink を持たない（逸脱一覧の B-1 の行）。facade では start と poll は run 系 3 入口の中にあり、pause/resume の入口は無い。cancel は `CancellationToken`（`Send + Sync` の flag）で、Engine の入口ではない。host function と別の audit emit は、run 系の入口を通らなければ呼べない。

- **実装範囲**:
  - `src/audit.rs` に thread-local の guard を置く。中身は「この thread で今 sink callback の中にいる Engine の列」で、列の要素ごとに `EngineId` と「その Engine への再入が試みられたか」の印を持つ（PR #281 の Q2=A。印を thread で 1 つにはしない）。sink の `submit` を呼ぶ 3 か所を、guard に入って（自分の要素を積んで）`submit` を呼び、出るときに自分の要素の印を確かめる 1 つの helper に通す。guard から出る処理は RAII（`Drop`）で行い、sink が panic して unwind した場合も列から外れるようにする。別の Engine の sink callback が入れ子になった場合も、入った順に積み、出るときに自分の要素だけを外す。同じ Engine の要素は列に高々 1 つである（その Engine の callback の中では同じ Engine の実行が拒否され、2 つ目の要素を積む submit に届かないため）。
  - facade の 6 入口は、最初に「この thread で、この Engine（`self.id`）の要素が列にあるか」（列の先頭だけでなく、入れ子の下の要素も含む）を確かめる。あれば、何も実行せずに拒否し、その要素にだけ印を立てる。拒否の返し方（PR #281 の Q1=A）: `run`・`run_for_repl` は `ExecutionOutcome::InternalFailure`、`run_audited` は `AuditedOutcome::Outcome(InternalFailure)`、`compile` は `CompileDiagnosticCode::InternalFault` の診断 1 件の `CompileErrors`、`link`・`link_for_repl` は `LinkError::InternalFailure`。この検査は poison・running の検査より前に行い、渡された context の `running`・`poisoned`・binding を変えない（同じ context への再入を拒否する既存の検査と同じく、拒否で context を poison しない）。
  - `submit` から戻ったとき自分の要素に印が立っていれば、sink が返した値（`Ack` でも）を捨てて `AuditSubmit::Failed(AuditSinkError::Reentrant)` として扱う。以降は既存の `Failed` と同じ経路を通る: Started なら script work を行わず `Terminal(AuditFailure)` を emergency slot へ append して `AuditFailed { failure: AuditFailure::Sink }`、実行途中・Terminal の配送なら `AuditFailure::Sink` で fail-closed（§10.1）。`AuditFailure` に variant は足さない（`AuditSinkError` の他の variant と同じく `Sink` に畳む）。入れ子で、Engine A の callback の中で実行した別の Engine B の callback から A へ再入した場合、印が立つのは A の要素だけなので、B の `submit` は sink が返した値どおりに扱い（B の実行は通常どおり進む）、A の `submit` から戻ったときに A の実行だけが fail-closed になる。
  - `AuditSinkError::Reentrant` の doc comment から「A-1 では検出配線なし」を外す。
- **範囲外**:
  - 別の thread からの呼び出しは thread-local guard の対象外であり、検出しない（§10 の「thread-local reentrancy guard」どおり）。sink が別 thread で同じ Engine を使っても、facade の `Engine` は lock を持たないため deadlock はしない。
  - scheduler の `Engine`（`src/engine.rs`）と `ExecutionHandle` は sink を持たないため対象外。sink を持つ scheduler 経路は E10 統合のスライスで扱う。
  - `CancellationToken::cancel` は止めない（別 thread からの cancel を受けるための flag で、execution-control の契約どおり callback からも呼べる）。
  - `AuditWaker`・`AuditCompleter::complete` から呼ばれる waker の中の再入（[実行予算・協調実行仕様](execution-control.md) の waker 契約）は扱わない。
  - sink の panic の捕捉方法（Started の submit が `catch_host_unwind` の外にあること）は変えない。guard が unwind で外れることだけを保つ。
  - VM は対象外（監査 sink と VM の同時設定は build で拒否される）。
- **本文への反映（この設計 PR のマージ前に行う）**: 再入した呼び出しが何を返すか・どの入口を対象にするかは公開 API の挙動なので、スライス小節だけに置かず目標の章に書く。判断待ち（PR #281 の Q1 と Q2）が確定したら（[開発ループ手順書](loop-runbook.md) §7.3 の 4、返信が無い場合は §7.5）、同じ PR に追加の commit で次を書く。判断待ちの間は本文を変えない（未確定の選択を確定として書かないため）。Q1=A・Q2=A の確定（§7.5）を受けて、同じ PR の追加の commit で次を書いた。
  - (a) §10 の再入の規則: 対象の入口と、再入した呼び出しへ返す値。§10 の「start/poll/pause/resume/cancel」が scheduler の `ExecutionHandle` の操作を指すこと、facade の入口との対応、`CancellationToken::cancel` を callback から呼べるかどうか（小節の範囲外の扱いを本文に写す）。入れ子の callback でどの実行を fail-closed にするか（Q2=A: 再入された Engine の実行だけ）。`ExecutionHandle` の操作で拒否に返す値は、Q1 の選択肢が facade の 6 入口だけを扱ったため決めず、sink を scheduler 経路へ配線するとき（E10 統合）に決めると書いた。
  - (b) [組み込みAPI仕様](embedding-api.md) の再入の規則（§9 の「同じcontext/handleへの再入は許さず`InternalFailure`とする」の段落）と §11 の規則 2: `compile`・`link` の拒否に使う値（Q1=A なので `CompileDiagnosticCode::InternalFault`・`LinkError::InternalFailure`。§11 の規則 2 はこれらを panic の写像としてだけ定義していた）。拒否で context を poison しないことと、§10 の規則 4 との関係も書いた。
  - Q1・Q2 とも推奨案 A になったため、本小節の実装範囲と受入基準は Q1 の選択肢を変えずに保ち、Q2=A に合わせて guard の印の持ち方（実装範囲の 1 項目め・3 項目め）と RG-AT-04（入れ子の A・B それぞれの実行結果）を確定させた。
- **done PR で行う逸脱一覧の更新**: 逸脱一覧の「`AuditSinkError::Reentrant` は型だけで…」の行を削除し、表の下の段落から D-9 についての記述（「`AuditSinkError::Reentrant` が型だけである行（D-9）」と、D-9 の理由の文）を削除する。D-8 についての記述は残す。
- **判断 Q1（PR #281 の Q1。返信なしのため推奨案 A で確定、[開発ループ手順書](loop-runbook.md) §7.5）**: §10 は「呼んではならない」「guard で検出し `AuditSinkError::Reentrant` にする」とだけ書き、再入した呼び出しそのものに何を返すか、facade のどの入口を対象にするかを決めていない。どれを選ぶかで公開 API の挙動（と、B では公開型）が決まる。
  - A（推奨）: facade の 6 入口すべてを対象にし、既存の InternalFailure 系（上記）で拒否する。公開型を増やさない。根拠: [組み込みAPI仕様](embedding-api.md)「同じcontext/handleへの再入は許さず`InternalFailure`とする」、[Capability Model仕様](capability-model.md) §11.3 の host callback の再入禁止と同じ扱いになる。§10 の列挙に compile が含まれる。外側の execution は `Reentrant` で fail-closed になり、host は `AuditFailed` で契約違反を観測できる。manifesto 原則 7（監査可能）・原則 8（小さく理解可能な中核）。
  - B: A と同じ入口を対象にし、拒否を表す新しい公開 variant（`ContextError`／`LinkError`／`CompileDiagnosticCode` に `Reentrant` 相当）を足す。再入した呼び出しの側でも理由を区別できるが、公開 API が 3 つ増え、外側の `AuditFailed` と情報が重なる。
  - C: run 系の 3 入口だけを対象にし、`compile`・`link`・`link_for_repl` は許す（audit を emit せず、execution の状態を持たないため）。変更は小さいが、§10 の列挙（compile）を直す必要がある。
- **判断 Q2（PR #281 の Q2。設計レビューの選択肢ありの指摘 2。返信なしのため推奨案 A で確定、[開発ループ手順書](loop-runbook.md) §7.5。issue #263 の Q2 とは別）**: Engine A の callback の中で別の Engine B を実行し、B の callback が A へ再入したとき、どの実行を fail-closed にするか。印が thread で 1 つか、列の要素ごとかで決まり、公開の挙動（どちらの実行が `AuditFailed` を返すか）にかかわる。
  - A（推奨）: 印を「callback 中の Engine の列」の要素ごとに持ち、再入された Engine（A）の要素にだけ立てる。A の `submit` だけが `Reentrant` になり、B は通常どおり進む。根拠: RG-AT-03「別の Engine は許す」と同じ扱いになり、B は自分の sink 契約に違反していないため失敗させない。§10 の「同じEngine」への再入だけを禁じる文言どおり。manifesto 原則 6（失敗を制御可能な結果にする: 失敗するのは契約に違反した Engine の実行だけで、host がどの実行が失敗したかを特定できる）・原則 7（監査可能）。
  - B: 印を thread で 1 つ持つ。最初に戻る B の `submit` が `Reentrant` になり、A も失敗させるかを別に決める必要がある。
- **受入基準**:
  - **RG-AT-01（Started の submit 中の再入）**: sink の callback から同じ Engine の `run_audited` を新しい context で呼ぶと、その呼び出しは `AuditedOutcome::Outcome(InternalFailure)` を返し、script を 1 文も実行しない（stdout 出力・host call が 0 件、渡した context は poison されない）。外側の実行は `AuditFailed { failure: AuditFailure::Sink }` になり、sink が受け取る envelope 列は Started と `Terminal(AuditFailure)` だけである。確かめ方: `tests/audit_reentrancy.rs` で、`OnceLock<Arc<Engine>>` を持つ記録用 sink を使う。
  - **RG-AT-02（全入口と全配送点）**: callback の中から `compile`・`link`・`link_for_repl`・`run`・`run_for_repl`・`run_audited` を呼ぶと、それぞれ上記の型で拒否される。再入が host-call triple・`Yielded`/`Resumed`・`BudgetCharged`・Terminal の配送で起きた場合も、sink が `Ack` を返していても外側は `AuditFailure::Sink` で fail-closed になる。確かめ方: 入口ごと・「何回目の submit で再入するか」ごとの table-driven test。
  - **RG-AT-03（別の Engine は許す）**: callback の中から別の Engine（sink なし・sink あり）を呼ぶと通常どおり実行され、外側の実行も成功する（envelope 列は再入しない場合と一致する）。確かめ方: 2 つの Engine を作る統合テスト。
  - **RG-AT-04（guard の後始末）**: 再入で fail-closed になった実行・sink が `Failed` を返した実行・sink が panic した実行の後で、同じ thread から同じ Engine の `compile`・`run_audited` を（callback の外で）呼ぶと通常どおり成功する。2 つの Engine の callback が入れ子になった場合（PR #281 の Q2=A）: Engine A（sink あり）の callback の中で Engine B（sink あり）の `run_audited` を呼び、B の callback から A の `run_audited` を呼ぶと、A への呼び出しは `AuditedOutcome::Outcome(InternalFailure)` で拒否される。B の実行は通常どおり完了し（B の sink が受け取る envelope 列は、B の callback が A を呼ばない場合と一致する）、A の実行は `AuditFailed { failure: AuditFailure::Sink }` になる。B の callback を出たあとも A の callback の中では A への再入は引き続き拒否され、A の callback を出たあとは許される。確かめ方: 統合テストと `src/audit.rs` の guard の unit test（列の要素ごとの印、入れ子の下の要素への印、RAII での取り外し）。
  - **RG-AT-05（deadlock しない・非破壊）**: RG-AT-01〜04 の各テストを別 thread で回し、上限時間（例: 10 秒）以内に戻ることを `recv_timeout` で確かめる。既存の `tests/audit_*.rs` は無改変で緑。sink なしの経路と、再入しない sink ありの経路は観測結果（envelope 列・`committed_bytes`・yield 位置・出力 byte・exit code）が変わらない。
- **想定の変更規模**: `src/audit.rs` に約 50〜70 行（thread-local の guard・RAII・入口用の判定関数・doc comment）、`src/embedding.rs` に約 50〜80 行（submit 3 か所を helper へ通す・6 入口の先頭の検査と拒否の値）。合わせて約 100〜150 行。テストは新しい `tests/audit_reentrancy.rs`（約 250〜350 行）と `src/audit.rs` の unit test。触る仕組みは監査の sink 配送の境界 1 つ、受入基準は 5 項目。

#### fix-audit-flush-before-host-call 実装スライス（host call 開始前に `BudgetCharged` を flush する）

> 状態: **未実装**（設計のみ）。loop:drift #342 の D-50（Q1=A、判断役が選択（issue #342））で足した `fix` スライス。§7.3 の「host call開始前…にflushする」と §8 規則7 を、監査付き経路（tree）の fs host call で満たす。

設計時点（main `d665a98`）の事実:

- `src/builtin.rs` の fs host call は、request 側の課金（`charge_host_call_request`）→ `dispatch_fs` → triple の構築 → `src/eval.rs` の `push_host_call_events` の順に進む。`push_host_call_events` は `push_audit_event` へ積むだけで、`flush_charges_into_audit_events` を呼ばない。flush は yield 境界・backpressure・終了時だけである。
- このため、host call より前の文で生じた消費（fuel など）の `BudgetCharged` が、その host call の triple より後に出る。`tests/audit_hostcall.rs` の「host-call triple 群は BudgetCharged より前」の主張（`last_hostcall < first_charged`）はこの順序を固定している。

- **実装範囲**:
  - fs host call の処理の先頭（request 側の課金より前）で accumulator を flush し、確定した `BudgetCharged` を `audit_events` へ移す。これにより、host call より前の消費の `BudgetCharged` は同じ host call の `HostCallStarted` より前に出る。host call 自身の課金（request・response の byte、host call 回数）は flush の後に accumulator へ積まれ、次の flush 点（次の host call の開始前・yield 前・terminal 前）で出る。§7.3 の「host call開始前」を文字どおりに読んだ位置であり、`BudgetCharged` の集約の単位（同 resource・同 reason）は変えない。
  - flush は sink のある経路だけで観測される（sink 無しの経路は drain しないので、出力・課金・exit code は変わらない）。flush で積む event は既存の `push_audit_event` を通し、B-2 の audit drain queue の計上に乗せる。
  - `tests/audit_hostcall.rs` の順序の主張を、§7.3 の順序（host call より前の消費の `BudgetCharged` → triple）に直す。
- **範囲外**:
  - fs 以外の host call（逸脱一覧の audit-host-boundary-scope の行）。triple を出さない host call では flush 点も作らない。
  - 256 charge ごとの flush、pause 前の flush（このスライスでは確かめず、変えない）。
  - §8 規則5/6 の timing（逸脱一覧の A-1 の行）。flush は評価器 buffer の中の操作で、sink round-trip を足さない。
  - VM（監査 sink と VM の同時設定は build で拒否される）。
- **受入基準**:
  - **FBH-AT-01（host call 前の消費が Started より前）**: sink ありで、fuel を消費する文を 3 つ実行してから `write_file` を呼ぶ script の envelope 列で、`HostCallStarted` より前に fuel の `BudgetCharged` が 1 件以上あり、`HostCallStarted` から `HostCallFinished` までの間に `BudgetCharged` が無い。確かめ方: `tests/audit_hostcall.rs` に足すテスト。
  - **FBH-AT-02（2 回の host call）**: `write_file` と `read_file` を続けて呼ぶ script で、2 つ目の `HostCallStarted` より前に、1 つ目の host call 自身の課金を含む `BudgetCharged` が出る。全 `BudgetCharged` の delta の合計は Terminal の usage と一致する（cumulative resource）。確かめ方: 同ファイルのテスト。
  - **FBH-AT-03（既存の主張の更新と非破壊）**: `tests/audit_hostcall.rs` の「triple 群は BudgetCharged より前」の主張を §7.3 の順序に直し、他の `tests/audit_*.rs` は無改変で緑。sink 無しの経路の出力 byte・exit code・fuel は変わらない。
- **done PR で行う逸脱一覧の更新**: 逸脱一覧の「`BudgetCharged` の accumulator を host call 開始前に flush しない」の行を削除する。表の下の D-50 の段落は判断の記録なので残す。
- **想定の変更規模**: `src/builtin.rs` と `src/eval.rs` に約 10〜25 行（flush の呼び出しと、それを crate 内から呼べる入口）。テストは `tests/audit_hostcall.rs` に約 80〜150 行。触る仕組みは監査の host-call 経路 1 つ、受入基準は 3 項目。

#### fix-terminal-host-effects-may-remain 実装スライス（Terminal の `host_effects_may_remain` を host call の `effect_status` から決める）

> 状態: **未実装**（設計のみ）。loop:drift #342 の D-51（Q1=A、判断役が選択（issue #342））で足した `fix` スライス。§13 AUD-024 の `host_effects_may_remain` の規則を、監査付き経路（tree）で満たす。

設計時点（main `d665a98`）の事実:

- Terminal を作るのは `src/embedding.rs` の 2 か所で、どちらも `host_effects_may_remain: false` の literal である。1 つ目（Started の ack 失敗）は script work を行わない Terminal、2 つ目は run の終了の Terminal。
- `HostCallFinished.effect_status` は `src/builtin_core.rs` の triple の構築で `Committed` / `None` / `Unknown` を決めている。

- **実装範囲**:
  - 監査付き実行の中で、`effect_status` が `Committed` または `Unknown` の `HostCallFinished` を積んだかを 1 つの flag で持つ（triple を積む箇所で立てる）。
  - run の終了の Terminal は、その flag を `host_effects_may_remain` に使う。outcome（Completed / Exited / RuntimeError / BudgetExceeded / DeadlineExceeded / Cancelled / InternalFailure）と `context_committed` にかかわらず同じ規則である。
  - Started の ack 失敗の Terminal は `false` のまま（script work が無い）。
- **範囲外**:
  - fs 以外の host call（audit-host-boundary-scope の行）。triple を出さない host call は flag に数えない。その host call だけを行った execution の Terminal は `false` のままになる（D-52 の逸脱に含まれる）。
  - record/replay の `RecordFailure { host_effects_may_remain }`（§6.1、未実装）。
  - 公開 `ExecutionOutcome` へ同じ flag を出すこと（逸脱一覧の D-8 の行の範囲）。
  - VM。
- **受入基準**:
  - **HEM-AT-01（rollback する終了）**: `write_file` が成功（`Committed`）したあと `1 / 0` の未捕捉 runtime error で終わる script の Terminal が `context_committed = false`・`host_effects_may_remain = true`。確かめ方: `tests/audit_hostcall.rs` に足すテスト。
  - **HEM-AT-02（Completed）**: `write_file` が成功して Completed で終わる script の Terminal が `context_committed = true`・`host_effects_may_remain = true`。
  - **HEM-AT-03（外部効果なし）**: host call をしない script、`read_file` だけ（`effect_status = None`）の script、grant が無く `write_file` が拒否される script（`None`）の Terminal は `host_effects_may_remain = false`。Started の ack 失敗の Terminal も `false`。
  - **HEM-AT-04（非破壊）**: 既存の `tests/audit_*.rs` は無改変で緑（Terminal の `host_effects_may_remain` を `false` と主張している既存テストが HEM-AT-01..02 の条件に当たる場合だけ、その主張を規則に合わせて直し、PR 本文に挙げる）。sink 無しの経路は変わらない。
- **done PR で行う逸脱一覧の更新**: 逸脱一覧の「Terminal の `host_effects_may_remain` が常に `false`」の行を削除する。表の下の D-51 の段落は判断の記録なので残す。
- **想定の変更規模**: `src/eval.rs`（flag と立てる箇所）と `src/embedding.rs`（Terminal の構築）に約 15〜30 行。テストは約 80〜140 行。触る仕組みは監査の Terminal の構築 1 つ、受入基準は 4 項目。

#### fix-heap-charge-audit-notify 実装スライス（heap の課金を `BudgetCharged` の accumulator へ通知する）

> 状態: **未実装**（設計のみ）。loop:drift #342 の D-53（機械的）で足した `fix` スライス。§7.3 の「Terminalのusageと全BudgetChargedのdeltaをcumulative/live resourceで突合」と §15.3 を、heap（live resource）で満たす。
>
> **目覚めの再設計（2026-12-04、loop-guard §4.5）**: 実装 PR #457 の審査の疑い（原則 5。issue #458）で `blocked` にしたスライスを、main `3236529` で前提を見直して設計し直した。小節の末尾の「目覚めの再設計」が、上の実装範囲・範囲外・受入基準・想定の変更規模のうち、そこに書いた項目を置き換える。上の文と決定記録（issue #369、PR #456）は設計時点の記録として残す。
>
> **判断の反映（needs-design [issue #662](https://github.com/kamonabe1927/Tsumugi/issues/662)）**: 小節の末尾の「決定記録（issue #662）」が、目覚めの再設計の HCN-AT-05 の読み方（`tests/audit_*.rs` の外の既存テスト 3 本の HeapBytes の期待値の扱い）を足す。
>
> **改訂（needs-design [issue #369](https://github.com/kamonabe1927/Tsumugi/issues/369) の反映）**: 初版の設計（`charge_heap` だけに通知を足す、`src/budget.rs` 約 10〜20 行）では HCN-AT-01 の突合が成り立たないことを、実装役が main `92c338c` で試作して確かめた（`print(len([1, 2, 3] + [4]))` で committed − released = 176 に対し Terminal の live heap = 840）。判断役が Q1=A（heap の確保・解放を全経路（`charge_heap`、`Tracked` の `Drop` の release、`new_via_handle` の課金）で heap 台帳側に集め、flush の時点で accumulator へ移す）を選んだ（判断役が選択（issue #369））。このうち届け方の「flush の時点で移す」の部分は、設計 PR #456 の Q1=A（accumulator を共有し、通知のたびに直接書く）で置き換えた（実装範囲の「通知の届け先」の決定）。理由: §7.3 の「`committed_delta` は合計」「heap releaseは`released_delta`へ記録」「Terminalのusageと全BudgetChargedのdeltaを…live resourceで突合」と §15.3 の「BudgetChargedの合計とTerminal usageが…live resourceで一致」を文字どおり満たすのは A だけである（[マニフェスト](manifesto.md) 原則 7、優先順位の表「再現可能な検証」）。採らなかった案: B（突合を `charge_heap`・`release_heap` を通る分だけに弱める）は、Terminal の live heap と delta が一致しないまま §7.3・§15.3 の目標を受入基準の側で後退させ、原則 7 に反しうる。C（flush 時に live heap の差分から `committed_delta`/`released_delta` を合成する）は、突合が Terminal と同じ値から作った数どうしの比較になって通知漏れを検出できず（原則 9）、§7.3 の `committed_delta`・`charge_count`・`released_delta` の意味を変える。この改訂で、実装範囲・範囲外・受入基準・想定の変更規模を下のとおり書き直した（初版の受入基準 HCN-AT-01..03 を HCN-AT-01..05 に置き換えた）。

設計時点（初版 main `d665a98`、改訂 main `84643e2`）の事実:

- live heap の増減はすべて `AllocationLedger`（`src/budget.rs`、`HeapLedger = Rc<RefCell<AllocationLedger>>`）の `charge` / `release` を通る。accumulator（`BudgetChargeAccumulator`）は `BudgetLedger` が値で持ち、通知しているのは次の 2 つだけである。
  - `BudgetLedger::release_heap`（`note_release`）。呼び出し元は `Value::retrack_list` / `retrack_dict` の縮小（`src/value.rs`）と、評価器の frame・try の heap 課金の戻し（`src/eval.rs`）。
  - cumulative の `BudgetLedger::commit`（`note_charge`）。
- 通知しない heap の増減は次の 4 つである。
  1. `BudgetLedger::charge_heap`（`Tracked::new`・retrack の増加・frame の課金）。
  2. `Tracked<T>` の `Drop`（`src/value.rs`）。`HeapLedgerWeak` を `upgrade` して `AllocationLedger::release` を直接呼ぶ。collection・String・変数 cell・関数 header の寿命終了の release はこれで、`released_delta` に入らない。
  3. `Tracked::new_via_handle`（`src/value.rs`）。`HeapLedgerWeak` だけを持ち `AllocationLedger::charge` を直接呼ぶ。変数 cell（`Value::new_cell`）、関数 instance header（`new_tree_fn_header` / `new_vm_fn_header`）、heap token（`new_heap_token`、Link・Compile の確保を含む）がこれを通る。
  4. `BudgetLedger::heap_charge_raw`（`charge_context_baseline` が使う。実行経路では未使用）。
- `Tracked` の `Drop` と `new_via_handle` からは `&mut BudgetLedger` に届かないため、`BudgetLedger` の中だけで通知を足しても 2・3 は拾えない。
- `AllocationLedger::restore_live_bytes`（`BudgetLedger::restore_live_heap_bytes`）は crate 内に呼び出し元が無い。

- **実装範囲**:
  - heap の通知の口を `AllocationLedger` の側に置く。`AllocationLedger::charge` が成功したとき（`bytes > 0`）と `AllocationLedger::release` で live が減ったとき（`bytes > 0`）に、課金・解放後の live・peak を付けて HeapBytes・`Allocation` の charge / release として通知する。これで上の 1〜4 と既存の `release_heap` がすべて 1 か所を通る。
  - 通知の届け先: accumulator を `BudgetLedger` と `AllocationLedger` が共有する（`Rc<RefCell<BudgetChargeAccumulator>>` などの共有ハンドルにし、`AllocationLedger` が通知のたびに `note_charge` 相当・`note_release` を呼ぶ）。`charge_count`・256 charge ごとの確定・B-2 の確定済み byte 数（`audit_finalized_charge_bytes`）の意味は今と変わらない。
    - **決定（PR #456 の Q1=A。判断役が選択（PR #456））**: 理由: §7.3 の「256 chargeごとにflush」「`charge_count`は集約した論理charge回数」を、heap でも今の `note_charge` / `note_release`（`CHARGE_FLUSH_THRESHOLD = 256`、`src/audit.rs`）の意味のまま満たし、目標の章も逸脱一覧も足さずに済む。既定の slice fuel では script 全体が 1 slice で走り Terminal まで flush が来ないが（B-2 小節）、A なら 256 charge ごとに確定 event が切られ、heap の live・peak の途中経過が event 列に残る（[マニフェスト](manifesto.md) 原則 7）。通知漏れ・二重計上を 1 確保・1 解放の単位で数えられ、受入基準の突合がそのまま検証になる（原則 9）。共有ハンドルは既存の `HeapLedger = Rc<RefCell<AllocationLedger>>` と同じ形で、新しい仕組みを増やさない（原則 8）。採らなかった案 B（`AllocationLedger` に集計値だけを溜め、flush の時点でまとめて移す）は、マニフェストには反しないが、flush と flush の間は heap が何回動いても 256 charge の確定が起きず §7.3 の本文と食い違い（目標の章の変更か新しい逸脱の行が要る）、`charge_count` が 256 を超える 1 件になって heap の途中経過が event に残らない。
    - **B-2 の queue 会計への影響**: A では、heap の 256 charge ごとに確定した `BudgetCharged` が `audit_finalized_charge_bytes` を通って B-2 の audit drain queue の byte 数（`audit_queue_bytes`）に入る。このため、同じ `max_pending_bytes` でも、`AuditBackpressure` の yield の回数・位置が今と変わりうる（heap の確定済み event の分だけ早く上限に届く）。これは §10.2 の queue 会計を heap にも同じ規則で当てた結果で、目標仕様と食い違わない。
    - **A の条件**: `Tracked` の `Drop` は任意の時点で走るので、accumulator の `RefCell` の borrow は 1 回の通知・1 回の drain の中で閉じ、borrow を持ったまま `Value` を drop しない（二重 borrow の panic は原則 6 に触れる）。これを HCN-AT-02・03 のテストで裏付ける。
  - `BudgetLedger::release_heap` の `note_release` の直接の呼び出しは消す（`AllocationLedger::release` の通知と二重にしない）。
  - heap の確保の通知は、`committed_delta` に確保 byte を足し、`usage_after` を live heap、`peak_after` を peak heap にする（§7.3）。今の `note_charge` は `peak_after` を設定しないので、heap 用に live と peak を受け取る入口を accumulator に足す。
  - 上限超過・overflow で `charge` が失敗したときは通知しない（課金されていない）。
  - `restore_live_bytes` は通知しない（呼び出し元が無い。使う経路を作るスライスで扱う）。
- **範囲外**:
  - 256 charge ごとの flush の規則と、flush の時点（host call 開始前・Terminal 前など）の変更。
  - per-item resource の `BudgetPeaks` の突合。
  - heap 以外の resource の通知。
  - Link で context に残る値を新 execution の heap の baseline として課金すること（`fix-link-context-baseline-charge`）。その課金が `AllocationLedger::charge` を通れば、このスライスの口で通知される。
  - VM（監査 sink と VM の同時設定は build で拒否される）。
- **受入基準**:
  - **HCN-AT-01（突合）**: sink ありで、List・String・Dict を作り、`let` の変数と closure の capture を持つ script の envelope 列に HeapBytes・`Allocation` の `BudgetCharged` が 1 件以上あり、`committed_delta` の合計から `released_delta` の合計を引いた値が Terminal の `live_heap_bytes` と一致する。最後の HeapBytes の `BudgetCharged` の `peak_after` が Terminal の `peak_heap_bytes` と一致する。`print(len([1, 2, 3] + [4]))` 単体でも同じく一致する。確かめ方: `tests/audit_core.rs` に足すテスト。
  - **HCN-AT-02（寿命終了の解放）**: 関数の中で List と String を作り、関数から戻ると参照が消える script で、HeapBytes の `released_delta` の合計が 0 より大きく、HCN-AT-01 と同じ突合が成り立つ（`Tracked` の `Drop` の release が `released_delta` に入る）。
  - **HCN-AT-03（二重計上なし）**: List の `pop` など retrack の縮小（`release_heap`）を含む script と、frame・try の heap 課金を戻す script で、HCN-AT-01 の突合が成り立つ（同じ解放が 2 回数えられない）。
  - **HCN-AT-04（上限超過）**: heap 上限を超える確保（`Tracked::new` 経由と、変数 cell の `new_via_handle` 経由の 2 通り）で BudgetExceeded になる script で、超過した確保の分は `BudgetCharged` に含まれず、HCN-AT-01 と同じ突合が成り立つ。
  - **HCN-AT-05（非破壊）**: 既存の `tests/audit_*.rs` は、`BudgetCharged` の件数・中身を固定している主張が HeapBytes の行の追加・変化に当たる場合と、`tests/audit_queue_bytes.rs` の `AuditBackpressure` の yield の回数・位置の主張が heap の確定済み event の追加に当たる場合だけ直し（どちらも PR 本文に挙げる）、それ以外は無改変で緑。sink 無しの経路の出力 byte・exit code・fuel・heap の課金（live・peak・BudgetExceeded の値）は変わらない。`src/budget.rs` の `AllocationLedger` の単体テストは無改変で緑。
- **done PR で行う逸脱一覧の更新**: 逸脱一覧の「heap の増減の一部が `BudgetCharged` の accumulator へ通知されない」の行を削除する。B-2 の「audit drain queue byte 上限の判定がトップレベル境界だけの soft limit」の行の「超過量は host-call 回数 budget で有界」を、heap の通知分を含む書き方（host-call 回数 budget と、heap の確保・解放の回数（256 回ごとに確定 1 件）で有界）に直す。
- **想定の変更規模**: `src/budget.rs`（accumulator の共有、`AllocationLedger` の通知、`release_heap` の整理）と `src/audit.rs`（heap の確保を live・peak 付きで受ける入口）に約 60〜100 行。`src/value.rs` は `Drop`・`new_via_handle` が `AllocationLedger` の口を通るため変えないか数行。テストは約 120〜200 行。触る仕組みは budget の accumulator への通知 1 つ、受入基準は 5 項目。

**目覚めの再設計（2026-12-04、main `3236529`。loop-guard §4.5、手順書 §6.2 の 6）**

止まった原因（issue #458、実装 PR #457 の審査 239701b）: `Tracked` の `Drop` の release を accumulator へ通知すると、関数から戻るときの scope の drop が `HashMap<String, SharedValue>`（`src/env.rs`、既定の hasher）の順で走り、256 charge ごとの確定（`CHARGE_FLUSH_THRESHOLD`）がその途中に当たると、確定した HeapBytes の `BudgetCharged` の `released_delta`・`usage_after` が process ごとに変わった（原則 5）。原因は「heap の確定 event の区切りが、順序の決まらない drop の途中に置かれうる」ことで、通知の経路そのものではない（`committed_delta`・`charge_count`・合計の突合は同じだった）。

いまの main での前提の見直し:

- **区切りの点は drop の途中に来なくなった。** fix-audit-vm-heap-queue-kd5（判断役が選択（PR #583）の Q1=A、実装 PR #586）で §7.3 が改訂され、`HeapBytes` のグループは 256 charge ごとと host call の開始前には切り出さず、yield 前・pause 前・terminal 前だけで出す。コードでは `cuts_at_threshold`（`src/audit.rs`）が `HeapBytes` で偽になり、`note_charge`・`note_release` は heap のグループを 256 charge で確定 buffer へ移さない。`flush_before_host_call` も heap のグループを残す。残る区切り（`BudgetLedger::drain_budget_charges` の呼び出し元。`src/eval.rs` の `flush_charges_into_audit_events`、`src/vm.rs` の同名の入口、`src/embedding.rs` の監査の driver の drain）は、評価器・VM の yield 可能点と Terminal の前で、Rust の `Drop` の連鎖の中からは呼ばれない（script のコードは drop の中で走らない）。1 つの scope の drop はその間で完結するので、区切りの時点で済んでいる release の集合は program の順で決まり、heap のグループの `committed_delta`・`released_delta`・`charge_count`・`usage_after`（live）・`peak_after`（peak。release は peak を動かさない）は drop の順に依らない。確かめ方は呼び出し元の grep（`drain_budget_charges`・`flush_before_host_call`・`cuts_at_threshold`）とコードの読みで、試作の実行はしていない。実行での確かめは下の HCN-AT-02 で行う。
- このため #458 の進め方の案 B（確定を drop の途中に置かない）は、heap について #583 ですでに満たされている。案 A（`src/env.rs` の scope を挿入順にする）は要らず、案 C（非決定を許す）は採らない。
- **PR #456 の決定記録 Q1=A の前提を直す**（判断役が選択（PR #583）の「ほかのスライスとの関係」の条件）。Q1=A（accumulator を `BudgetLedger` と `AllocationLedger` で共有し、通知のたびに直接書く）は保つ。理由のうち「256 charge ごとに確定 event が切られ、heap の live・peak の途中経過が event 列に残る」と、「B-2 の queue 会計への影響」の項は、いまの §7.3 では成り立たない（heap のグループは 256 charge で切れず、audit drain queue の判定にも入らない）。残る理由は、1 確保・1 解放の単位で `charge_count`・delta を数えて通知漏れ・二重計上を突合で検出できること（原則 9）と、既存の `HeapLedger` と同じ形の共有ハンドルで新しい仕組みを増やさないこと（原則 8）である。採らなかった案 B（`AllocationLedger` に集計値を溜め、flush でまとめて移す）は、いまの §7.3 では event の出方が A と同じになるので、§7.3 との食い違いを理由に退ける根拠は無くなったが、決定を覆す理由も無いので A のままとする（この点は判断の候補にしない。出る event が同じで、実装範囲・公開 API・データ構造・言語挙動の差にならないため）。
- **VM も範囲に入る。** 上の範囲外の「VM（監査 sink と VM の同時設定は build で拒否される）」は、audit-vm-triple-c で VM の監査付き実行が公開 API から使えるようになったので成り立たない。VM の `BudgetLedger` も同じ `AllocationLedger` と accumulator を持ち、監査の driver が VM の accumulator を drain する（`src/embedding.rs` の `drain_budget_charges`）。通知の口を `AllocationLedger` に置けば VM の heap の増減も同じ口を通るので、tree だけに当てる形は作らない（手順書 §14.1 の「tree と VM の両方に当てる変更」）。heap の数値は backend ごとに違ってよい（§15.5）ので、突合は backend ごとに、その backend の Terminal の usage と比べる。
- **通知しない経路が 1 つ増えている。** `BudgetLedger::reattach_heap_in_rollback`（`src/budget.rs`。vm-parity-binding-slot-heap）は、VM の REPL・`ExecutionContext` の rollback で `AllocationLedger` の `live_bytes`・`peak_bytes` を直接書き換え、`charge` を通らない。逸脱一覧の該当の行もこの経路をこのスライスで解消するものに挙げている。issue #369 の Q1=A（heap の確保・解放を全経路で heap 台帳側に集める）に従い、この経路も通知の口を通す。
- 開いている `needs-design` issue は無い（#369・#458 は閉じている）。`loop:stuck` の PR は無い。

置き換える項目:

- **実装範囲**（上の項に足す・直す）:
  - `reattach_heap_in_rollback` の付け直しを `AllocationLedger` の側の入口（上限・cancel・deadline を確かめない、失敗しない charge）に移し、その入口でも確保として通知する。付け直した後の live が rollback の前の live を超えない条件（BSH-AT-06）は変えない。
  - 上の「通知の届け先」の「`charge_count`・256 charge ごとの確定・B-2 の確定済み byte 数の意味は今と変わらない」は、「heap のグループの切り出しは §7.3（yield 前・pause 前・terminal 前だけ。`cuts_at_threshold`）のまま変えず、`audit_finalized_charge_bytes` にも heap は入らない」と読み替える。「B-2 の queue 会計への影響」の項は削る（影響は無い）。
  - tree と VM の両方に当てる。VM 側のコードの変更は、通知の口が共有なので無いか数行（`src/vm.rs` が `release_heap` を呼ぶ箇所は `AllocationLedger::release` の通知に寄せ、二重にしない）。
- **範囲外**（上の項を置き換える）:
  - §7.3 の flush の時点と heap の切り出しの規則の変更。
  - per-item resource の `BudgetPeaks` の突合。heap 以外の resource の通知。
  - Link で context に残る値の baseline の課金（`fix-link-context-baseline-charge`。その課金が `AllocationLedger::charge` を通れば、このスライスの口で通知される）。
  - `restore_live_bytes` の通知（crate 内に呼び出し元が無い）。
  - tree と VM の heap の数値の一致（§15.5、KD-2・KD-3）。`tests/vm_parity.rs` の監査の軸は `HeapBytes` の `BudgetCharged` を除いて比べたまま（audit-vm-triple-a の決定記録 Q1=A、判断役が選択（PR #531））とする。
  - `HashMap` の順で回る処理のうち、drop 以外で heap を課金するもの（たとえば `Environment::capture_referenced` の名前の集合の順）が、途中で上限を超えたときに超えるまでの課金の量を順に依らせるかどうか。このスライスは drop の順だけを確かめ、ほかの `HashMap` の反復は調べていない（探し方は上の区切りの呼び出し元の grep だけ）。見つかれば整合点検のずれとして扱う。
- **受入基準**（上の HCN-AT-01..05 を置き換える。数は 5 のまま）:
  - **HCN-AT-01（突合）**: 上の HCN-AT-01 を、tree と VM（`VmExperimental` と監査 sink）の両方で確かめる。突合はそれぞれの backend の Terminal の `live_heap_bytes`・`peak_heap_bytes` と比べる。確かめ方: `tests/audit_core.rs` に足すテスト（backend を引数に取る 1 つの helper で両方を回す）。
  - **HCN-AT-02（寿命終了の解放と決定性）**: 上の HCN-AT-02 に加え、大きさの違う local を 8 個以上持つ関数を 60 回以上呼ぶ script（#458 の審査役の再現と同じ形）を、同じ process の中で 6 回以上、`audit_slice_fuel` の既定（1 slice）と、小さい値（関数の本体の途中で yield が来る値）の 2 通りで実行し、envelope 列（全 event・全 field。`timestamp` など実行ごとに変わる field は既存のテストと同じ正規化で除く）が回ごとに一致する。tree と VM の両方で確かめる。既定の hasher（`RandomState`）は `HashMap` ごとに鍵が変わるので、同じ process の中でも drop の順は回ごとに変わりうる。確かめ方: `tests/audit_core.rs` に足すテスト。
  - **HCN-AT-03（二重計上なし）**: 上の HCN-AT-03 を tree と VM の両方で確かめる。VM は block の scope の課金の戻し（`release_heap_scopes_to`）と、REPL・`ExecutionContext` の入力の rollback（`reattach_heap_in_rollback` の付け直しを含む）を、監査付きの経路で起きる範囲で含める。監査付きの経路で起きないなら、`AllocationLedger` の単体テストで、付け直しの入口が確保として通知することを確かめる。
  - **HCN-AT-04（上限超過）**: 上の HCN-AT-04 を tree と VM の両方で確かめる。
  - **HCN-AT-05（非破壊と差分テスト）**: 既存の `tests/audit_*.rs` は、`BudgetCharged` の件数・中身を固定している主張が HeapBytes の行の追加・変化に当たる場合だけ直し（PR 本文に挙げる）、それ以外は無改変で緑。`tests/audit_queue_bytes.rs` の `AuditBackpressure` の yield の回数・位置は変わらない（heap は queue の判定に入らない）。HCN-AT-01・02 の script を `tests/vm_parity.rs` の監査の軸（`Axis::Audit`）のケースとして足し（手順書 §14.1 の「§6.7 の差分テストへの追加」）、既存の除外（`HeapBytes` の `BudgetCharged` を除く。audit-vm-triple-a の決定記録 Q1=A、判断役が選択（PR #531））のまま tree と VM で一致し、`KNOWN_DIFFS` が増えない。`tests/vm_parity.rs` の既存のケースは無改変で緑。heap の数値の tree と VM の一致は求めない（範囲外の §15.5、KD-2・KD-3）。sink 無しの経路の出力 byte・exit code・fuel・heap の課金（live・peak・BudgetExceeded の値）は変わらない。`src/budget.rs` の `AllocationLedger` の単体テストは無改変で緑。
- **done PR で行う逸脱一覧の更新**（上の項を置き換える）: 逸脱一覧の「heap の増減の一部が `BudgetCharged` の accumulator へ通知されない」の行を削除する。B-2 の「audit drain queue byte 上限の判定がトップレベル境界だけの soft limit」の行は変えない（heap は queue の判定に入らない）。
- **想定の変更規模**（上の項を置き換える）: `src/budget.rs`・`src/audit.rs` に約 70〜120 行（上の見積もりに `reattach_heap_in_rollback` の付け替えを足す）。`src/value.rs`・`src/vm.rs` は変えないか数行。テストは約 180〜280 行（tree と VM の両方）。触る仕組みは budget の accumulator への通知 1 つ（tree と VM で共有の口なので 1 つと数える。手順書 §14.1）、受入基準は 5 項目。
- **触る trust boundary と脅威**（ドキュメント運用ガイド「ready の条件」の 5）: [脅威モデル](threat-model.md) §6 の B5（audit sink）。TM-011（event の drop・reorder）に対しては、heap の増減の通知漏れを無くし、Terminal の usage との突合で漏れを検出できるようにする変更で、HCN-AT-01・03・04 と既存の TM-AT-11 で確かめる。TM-017（backend 差・非決定）は、同じ入力で event 列が実行ごとに変わらないことを HCN-AT-02 で、HCN-AT-01・02 の script で tree と VM の heap 以外の event 列が一致することを HCN-AT-05 で `tests/vm_parity.rs` に足すケースで確かめる。TM-006・TM-018（memory の枯渇）は、heap のグループが 1 件の集約のまま（§7.3）で accumulator の大きさが変わらないので、既存の audit drain queue の上限の受入（AVT-AT-12・AVT-AT-13）のまま。TM-010（payload の漏えい）は payload に新しい field を足さないので既存の TM-AT-10 のまま。B2（capability dispatcher）・B3（host function）は変えない。

**決定記録（needs-design [issue #662](https://github.com/kamonabe1927/Tsumugi/issues/662) の反映。判断役が選択（issue #662）、Q1=A）**

止まった点（実装役、main `77fee0c`・ブランチ `fix/fix-heap-charge-audit-notify` の `f55d871`）: 通知の口を `AllocationLedger` に置くと（上の実装範囲どおり）、`HeapBytes` の `BudgetCharged` の `charge_count`（確保の通知の分）・`released_delta`（`Tracked` の `Drop` の解放の分）・`usage_after`（最後の通知の時点の live）・件数（確保だけの script で HeapBytes の行が新しく出る）が変わる。これを固定している既存のテストが、HCN-AT-05 が直してよいとする `tests/audit_*.rs` の外に 3 本あり、HCN-AT-01・02 を満たすと必ず変わるので、HCN-AT-05 と同時に無改変で緑にする実装は無かった（受入基準どうしの食い違い。設計時の数え漏れ）。

1. `src/vm.rs` の `heap_scope_charge_cost_tests::hsc_at_02_scope_charge_points_unchanged`（fix-vm-heap-scope-charge-cost の HSC-AT-02）: VM の `drain_budget_charges` の HeapBytes の `charge_count`・`released_delta` を固定している。
2. `tests/vm_parity.rs` の `hsc_at_01_heap_scope_cost_cases_match`（同 HSC-AT-01）: `HEAP_COST_VM_RAW` が VM の raw 列の HeapBytes の `charge_count`・`released_delta`・`usage_after` を固定している。
3. `tests/embed_host_example.rs` の `ehx_at_01_example_runs_and_reports_stdout_outcome_and_audit_events`（[組み込みAPI仕様](embedding-api.md) の embed-host-example の EHX-AT-01）: 監査 event の種類の列で `BudgetCharged` の件数を固定している（確保の通知で HeapBytes の行が 1 件増える）。

3 本の探し方は、実装役がブランチ `f55d871` で流した `cargo test` 全体（1773 passed / 0 failed。3 本を直した後）の失敗だけである。設計役は `tests/`・`src/` で `BudgetCharged`・`HeapBytes` を含むファイルを grep したが（`tests/audit_*.rs` の外に 7 ファイル、`src/` に 10 ファイル）、各テストの期待値が HeapBytes の値に当たるかは読み分けていない。`cargo test` に入らないもの（`#[ignore]` のテストや、feature で外れるテスト）に同じ形の固定が残りうる。実装の時点で同じ形のテストがほかに見つかれば、下の規則をそのまま当て、PR 本文に挙げる。

- **Q1（HCN-AT-05 が直してよいとする範囲の外にある、HeapBytes の `BudgetCharged` の件数・中身を固定した既存のテスト 3 本をどう扱うか）= A**: 3 本は、HeapBytes の `BudgetCharged` の件数・中身（`charge_count`・`released_delta`・`usage_after`・行数）に当たる期待値だけを新しい値に直し、exact な比較のまま残す。live・peak・fuel・event の位置・`peak_after` と、それ以外の主張は無改変とする。直したテストの doc に更新前の値と理由を残し、実装 PR 本文に 3 本と更新前後の値を挙げる。理由: (1) §7.3 の「heap releaseは`released_delta`へ記録」「Terminalのusageと全BudgetChargedのdeltaを…live resourceで突合」と §15.3、HCN-AT-01・02 を満たすと 3 本の値は必ず変わり、その変化はこのスライスの目標そのもので、issue #369 の Q1=A（PR #456）で決めたものである（[マニフェスト](manifesto.md) 原則 7）。(2) 固定した値を exact に比べ続けるので検査は弱まらず、更新前の値と理由がテストの doc と spec に残る（原則 9、優先順位の表「再現可能な検証」）。HSC-AT-01 の決定記録（判断役が選択（PR #616））の「`HeapBytes` の 4 つの field と位置を raw 列と exact に比べる」という検証の形も保つ。(3) HCN-AT-05 の趣旨（HeapBytes の行の追加・変化に当たる主張だけ直し、それ以外は無改変）を、数え漏れた 3 本へそのまま広げるだけで、言語の挙動・公開 API・スライスの目標は変えない（原則 8）。採らなかった案: B（3 本から HeapBytes の `charge_count`・`released_delta`・件数の固定を外し、live・peak・fuel・位置だけを比べる。既存の検査を緩める変更で原則 9 に反しうる。HSC-AT-01 の決定記録（PR #616）で採らなかった案 B と同じ向きで、通知漏れ・二重計上の回帰を検出できなくなる（原則 7））、C（通知を足さずに `blocked` に戻し、設計し直してから実装する。マニフェストには反しないが、直す対象と値は A と同じになる見込みで、1 回分遅れるだけである）。
- **HCN-AT-05 の読み替え**（上の「目覚めの再設計」の HCN-AT-05 を次のとおり読む）:
  - 「既存の `tests/audit_*.rs` は、`BudgetCharged` の件数・中身を固定している主張が HeapBytes の行の追加・変化に当たる場合だけ直し（PR 本文に挙げる）」の規則を、`tests/audit_*.rs` の外の既存テスト（上の 1〜3。`src/vm.rs` の HSC-AT-02、`tests/vm_parity.rs` の HSC-AT-01 の `HEAP_COST_VM_RAW`、`tests/embed_host_example.rs` の EHX-AT-01）にも当てる。直してよいのは HeapBytes の `BudgetCharged` の `charge_count`・`released_delta`・`usage_after`・行数に当たる期待値だけで、比較は exact のまま。
  - 「`tests/vm_parity.rs` の既存のケースは無改変で緑」は、「`tests/vm_parity.rs` の既存のケースは、HSC-AT-01 の `HEAP_COST_VM_RAW` の HeapBytes の値を除き無改変で緑」と読む。
- **ほかの小節からの辿り方**: fix-vm-heap-scope-charge-cost の小節の末尾と、[組み込みAPI仕様](embedding-api.md) の embed-host-example の小節の EHX-AT-01 の後に、固定値がこのスライスで更新されることを書き足した（経緯の記録。過去の小節の本文は書き換えていない）。

#### audit-sink-required 実装スライス（sink 必須化。sink 未設定の build を `ConfigError::AuditSinkRequired` で拒否する）

> 状態: **未実装**（設計のみ）。週次計画 #587 の P-4。§1.1 の「sink未指定はin-memory fallbackへ暗黙変更せず`ConfigError::AuditSinkRequired`とする」と、[組み込みAPI仕様](embedding-api.md) §3 の「sink未指定を`ConfigError::AuditSinkRequired`で拒否し…同じbuildにsinkなしfallback…を併存させない」を、embedding の `Engine` の公開の build と公開の実行の入口で満たす。CLI は sink を明示に設定して build し、実行は監査を通さない CLI 専用の shim で行う（逸脱として記録する）。判断の候補は、設計 PR #652 の Q1〜Q4 を判断役が選択（PR #652。Q1=A・Q2=A・Q3=A・Q4=A）し、PR #652 の審査の疑い（原則 5・原則 9）を受けた `needs-design` issue #654 の Q1 を判断役が選択（issue #654。Q1=A）した。以下はその選択で書いている（下の「決定記録」）。

設計時点（main `dc550f8`）の事実:

- `EngineBuilder::build`（`src/embedding.rs`）は `audit_sink` を見ない。sink が無ければ `Engine::run` と `Engine::run_audited` は監査の配線の無い `run_guarded` を通り（逸脱一覧の「監査は `EngineBuilder::audit_sink` 設定時だけ有効（opt-in）」の行）、sink があれば監査付きの経路（`run_audited_inner`）を通る。`audit_slice_fuel` の既定は sink の有無にかかわらず `u64::MAX`（1 slice）である。
- `Engine::run_for_repl`（`#[doc(hidden)] pub`、CLI の REPL 専用の shim）は sink の有無にかかわらず常に `run_guarded` を通る。
- 監査 sink と `VmExperimental` の同時設定は build できる（audit-vm-triple、`avt_at_14_public_build_accepts_audit_sink_with_vm`）。
- CLI（`src/main.rs`）は `run_source`・`run_repl`・`run_repl_vm`・`execute_vm_with_path` の 4 か所で sink 無しの `EmbeddingEngine::builder().build()` を使う。CLI の tree の file/stdin（`run_source`）は `Engine::run` で実行し、sink が無いので `run_guarded` を通る。CLI の tree の REPL（`run_repl`）は `run_for_repl` で実行する。CLI の VM（`execute_vm_with_path`・`run_repl_vm`）は engine を import の gate（compile→link）にだけ使い、実行は `expand_for_cli` / `expand_for_repl` → `Compiler` → `Vm::run` で `Engine::run` を通らない（[組み込みAPI仕様](embedding-api.md) の逸脱一覧の「CLI の VM 経路」の行）。`src/engine.rs` の scheduler の import の link（`EmbeddingEngine::builder().build()` で link だけを行い、run はしない）も sink を設定しない。`examples/embed_host.rs` はすでに `.audit_sink(...)` を設定している。テストでは `src/embedding.rs` の単体テスト、`src/audit.rs` の単体テスト（§10 の sink callback の再入 guard のテストが使う `test_engine_id`）と `tests/*.rs` に sink 無しの build が約 200 か所ある。
- CLI の tree の file/stdin の budget は `LegacyBudgetEnv::budget`（`src/main.rs`）で `BudgetConfig::standard` に `TSUMUGI_MAX_STEPS` ほかの legacy の上書き（`src/budget.rs` の `LEGACY_OVERRIDE_KEYS`）を当てたもので、fuel の上限は環境変数でいくらでも大きくできる（上書きが効くと deprecation warning を stderr へ 1 回出す）。
- 記録を残さず常に `Ack` を返す公開 sink `SyncAuditSink`（`src/audit.rs`、crate root から export）がすでにある。
- 監査の予算（§11）の既定は `max_events` 100,000（`AuditBudget::default()`）。`BudgetCharged` は同じ resource・reason を 256 charge ごとに flush する（§7.3）ので、監査付きの経路の envelope 数は消費した fuel にほぼ比例して増える。既定の `total_fuel`（2,000 万）では、空の無限ループで 52,105 件（PR #652 のレビューの実測）、審査役の試した 12 本の script で 40,390〜74,438 件で、`max_events` に届かなかった。届くと §10.1 の fail-closed で `AuditFailed` になり、`Engine::run` では `Cancelled` へ写る。`max_events` を変える公開の経路は無い（`audit_budget_for_test` は `#[doc(hidden)]` のテスト用 shim）。
- PR #652 の審査役の実測（`run_source` に `SyncAuditSink` を設定して監査付きの経路に入れた一時的な変更。戻した）: `TSUMUGI_MAX_STEPS=100000000` で 800 万回の `while` のあと `print("done")` する script は、tree が envelope 99,999 件で `Cancelled`（stdout 無し・exit 130）、`--vm` は `done`・exit 0。変更前の main は両方とも `done`・exit 0。

- **実装範囲**:
  - `EngineBuilder::build` は `audit_sink` が無いとき `ConfigError::AuditSinkRequired` を返す（新しい variant）。検査の順は既存の検査（`ExperimentalBackendNotEnabled`・`HostFunctionsWithExperimentalBackend`）の後にし、既存の error の返り方を変えない。backend（`TreeWalk`・`VmExperimental`）によらない。
  - `Engine::run`・`Engine::run_audited` から sink 無しの分岐（`run_guarded` を直接呼ぶ分岐）を外し、公開の入口は常に監査付きの経路を通る。`run_audited` の doc の「sink が未設定の engine で呼ぶと監査は起きず」を消す。
  - CLI の 4 か所は、`SyncAuditSink` を明示に設定して build する（PR #652 の Q1=A）。
  - CLI の実行はどれも監査を通さない（issue #654 の Q1=A）。tree の file/stdin（`run_source`）は `Engine::run` をやめ、CLI 専用の shim `Engine::run_for_cli`（`#[doc(hidden)] pub`。本体は `run_for_repl` と同じく再入・poison の検査の後に `run_guarded` を通し、共通の private 関数にまとめてよい）で実行する。tree の REPL は今のまま `run_for_repl`（PR #652 の Q2=A）、VM の file/stdin・REPL は今のまま `Compiler`・`Vm` を直接呼ぶ。`run_for_cli`・`run_for_repl` の doc に「CLI 専用で、監査を通さない。外部からは `Engine::run` を使う」ことを書く。fuel・時間などの実行の予算は今のまま掛かる。これで CLI の stdout・stderr・exit code は legacy の上書きを含めて変わらず、tree と VM が同じ扱いになる（ASR-AT-03 で測る）。
  - `src/engine.rs` の import の link 用の Engine は、crate 内からだけ呼べる（`pub(crate)`）link 専用の構築で作る。公開の build に sink 無しの抜け道を足さない。この Engine では run を呼ばない。
  - `run_guarded` の slice fuel の分岐のコメント（`src/embedding.rs` の「sink 無し経路（run_guarded）は常に u64::MAX」）は、sink 必須化の後は「監査を通さない CLI の shim の経路」の説明に直す。CLI は `audit_slice_fuel` を設定しないので、sink を設定しても slice fuel は u64::MAX のままで、fuel・heap・出力は変わらない。
  - sink 無しで build しているテストに sink を設定する（テスト側で共通の helper を使ってよい）。sink 無しの挙動そのものを固定していたテスト（opt-in の bit-identical など）は、sink 必須を確かめるテストへ置き換えるか消し、PR 本文に挙げる。
- **範囲外**:
  - 公開 setter（`EngineBuilder::audit_redaction_policy` / `EngineBuilder::audit_budget`）と `ConfigError` への `AuditConfigError` の接続、秘匿性のある `hmac_key` の host 注入経路（PR #652 の Q4=A。未実装範囲と逸脱一覧の各行が「sink 必須化スライスへ延期」としているもの。後続のスライスへ送る）。
  - 公開の入口で監査の予算に届く長い実行。sink 必須化の後は、fuel を大きく取る embedder の長い実行が `max_events` に届いて `AuditFailed`（`Engine::run` では `Cancelled`）になりうる。tree と VM のどちらでも `Engine::run`・`run_audited` を通るものは同じで、§10.1 の fail-closed の構造化された終了である。`max_events` を host が変えられないことは、上の公開 setter とともに後続のスライスで扱う（下の「done PR で行う逸脱一覧の更新」で、事実を逸脱一覧に書く）。
  - scheduler の `crate::engine::Engine`（`Engine::new` / `with_limits`）。sink を持たない（逸脱一覧の §10/§10.2 の B-1 の行と、未実装範囲の scheduler の再入検出の行）ので、sink 必須も E10 統合のスライスで扱う。
  - CLI に監査の出力先（ファイル・stderr）を足すこと（PR #652 の Q1 の B・C）と、CLI の実行を監査付きの経路に通すこと（REPL の各 submission を含む。PR #652 の Q2 の B、issue #654 の Q1 の B）。
  - 監査の挙動（event の種類・順序・flush の規則・redaction・byte 会計・監査の予算の既定・`audit_slice_fuel` の既定）。sink がある経路の挙動は変えない。
- **受入基準**:
  - **ASR-AT-01（sink 未設定の拒否）**: `audit_sink` を設定しない `EngineBuilder::build` が、`TreeWalk` と `VmExperimental`（`allow_experimental_backend(true)`）の両方で `Err(ConfigError::AuditSinkRequired)` になる。`VmExperimental` を許可していない・空でない host function registry と `VmExperimental` を同時に設定した場合は、従来どおりそれぞれの error になる。sink を設定すれば両 backend で build できる。確かめ方: `tests/engine_api.rs` に足すテスト。
  - **ASR-AT-02（公開の入口は常に監査付き）**: sink を設定した engine で `Engine::run` と `Engine::run_audited` を呼ぶと、tree と VM の両方で `InMemoryAuditSink` に `ExecutionStarted` で始まり Terminal で終わる envelope 列が届く（`Completed`・`RuntimeError`・`BudgetExceeded` の 3 つの script）。sink 無しで実行する公開の経路が無いことは、ASR-AT-01 と合わせて確かめる。確かめ方: `tests/audit_core.rs` に足すテスト。
  - **ASR-AT-03（CLI の非破壊。legacy の上書きを含む）**: CLI の既存の統合テストと `tests/vm_parity.rs` の CLI の stdout・stderr・exit code の byte 比較が無改変で緑。加えて、PR #652 の審査役の再現の script（800 万回の `while` のあと `print("done")`）を `TSUMUGI_MAX_STEPS=100000000` で CLI の tree と `--vm` で流し、両方で stdout が `done`、exit code が 0 になり、stdout・stderr・exit code が変更前（main `dc550f8`）と一致する。既定の `total_fuel` を使い切る無限ループの script も、tree と VM の両方で従来どおり fuel の `BudgetExceeded` の終了（stderr と exit code が変わらない）になる。CLI の実行が監査付きの経路に入っていれば前者は tree が `Cancelled`（exit 130）になるので、このテストで CLI が監査を通さないことも確かめられる。確かめ方: CLI の統合テストに足すテスト。
  - **ASR-AT-04（tree と VM の差分テスト）**: `tests/vm_parity.rs` の engine の組み立てを sink ありにして、既知の差分一覧（`KNOWN_DIFFS`）が増えない（値・error・出力・fuel・budget の各カウンタ・REPL 継続の比較が sink 必須化の前と同じく一致する）。sink 未設定の build が両 backend で同じ `ConfigError::AuditSinkRequired` になることを、差分テストの 1 件として足す。確かめ方: `tests/vm_parity.rs`。
  - **ASR-AT-05（REPL と link 専用の構築）**: CLI の REPL（tree・VM）の既存の統合テストが無改変で緑。`src/engine.rs` の import を含む script の scheduler の実行が従来どおり通る（既存のテストが無改変で緑）。確かめ方: 既存のテストの緑と、`run_for_cli`・`run_for_repl` の doc。
- **触る trust boundary と脅威**: B5（audit sink）。TM-011（event の drop で host call を監査から隠す。start/terminal 必須・sink failure policy）は、公開の入口を常に監査付きにして sink 無しの実行を公開の build・公開の入口から無くす変更で、受入は ASR-AT-01・ASR-AT-02 と既存の TM-AT-11（§11 の Phase 6）。TM-010（redaction）は redaction を変えないので既存の TM-AT-10 のまま。issue #654 の Q1=A・PR #652 の Q2=A で残る CLI の監査を通さない経路（`run_for_cli`・`run_for_repl`・CLI の VM）は、呼ぶのが信頼済みの host（CLI）のコードだけで、script から監査を外す経路にはならない。CLI は変更前も記録を残しておらず、PR #652 の Q1=A の `SyncAuditSink` でも記録を残さないので、監査で観測できるものは減らない。
- **done PR で行う逸脱一覧の更新**: 逸脱一覧の「監査は `EngineBuilder::audit_sink` 設定時だけ有効（opt-in）」の行と、未実装範囲の「sink 必須化」の行を削除する。「CLI（tree の file/stdin・tree の REPL・VM の file/stdin・VM の REPL）は sink を設定して build するが、実行は監査を通さない（tree は CLI 専用の `#[doc(hidden)]` の shim `run_for_cli`・`run_for_repl` で `run_guarded` を通し、VM は `Compiler`・`Vm` を直接呼ぶ。§1.1・[組み込みAPI仕様](embedding-api.md) §3 の sinkなしfallbackを併存させない、に反する。VM については [組み込みAPI仕様](embedding-api.md) の逸脱一覧の「CLI の VM 経路」の行を参照）」の行を 1 本、逸脱一覧に足す。未実装範囲の「監査設定の公開 setter」の行に、「`max_events` を host が変えられないため、fuel を大きく取る長い実行は公開の入口で監査の予算に届いて `AuditFailed`（`Engine::run` では `Cancelled`）になりうる（tree・VM で同じ）」ことを書き足す。未実装範囲の「監査設定の公開 setter」の行と、逸脱一覧の既定 `hmac_key` の行の延期先「sink 必須化スライス」を、PR #652 の Q4 で決めた後続のスライスへ書き換える。[組み込みAPI仕様](embedding-api.md) の逸脱一覧も事実に合わせる。前書きの「監査 builder の差（`audit_sink` が任意である点など）」から sink 任意の例を外し、loop:drift #352 D-65・#429 D-132 の行の「`Engine::run`・`run_for_repl`・`run_audited`（sink 無し）は … VM で実行する」の入口の列挙を、`Engine::run`・`run_audited`（監査付き）と CLI の shim（`run_for_cli`・`run_for_repl`）に直す。同仕様 §15 の Phase 1 の説明の「CLI の tree file/stdin 実行 … Engine API（`compile`→`link`→`run`）」（import なし root と import を含む root の 2 か所）は、tree file/stdin が `run_for_cli` で実行するようになるので `compile`→`link`→`run_for_cli` に直す。同仕様 §13.1 の表に 1 行（変更: `ConfigError::AuditSinkRequired` の追加と、sink 無しの `EngineBuilder::build` の拒否（audit-sink-required）／壊れるもの: `audit_sink` を設定せずに build する外部コード（実行時に `Err`）／`language_revision`: bump なし／設計の記録: この小節）を足し、§13.1 の対象の文「crate root（`src/lib.rs`）の公開型を変える破壊的変更」を「crate root の公開型の形、または公開 API の受理条件・振る舞いを変える破壊的変更」に直す（PR #655 の Q1=A）。
- **決定記録**（判断役が選択（PR #652）、判断役が選択（issue #654）、判断役が選択（PR #655））:
  - **PR #652 Q1=A（CLI の sink）**: CLI は既存の公開 sink `SyncAuditSink`（envelope を保持せず `Ack`）を明示に設定して build する。理由: §1.1 が禁じるのは sink 未指定を in-memory fallback へ暗黙に変えることで、host である CLI が sink を明示に選ぶのは §1.1・[組み込みAPI仕様](embedding-api.md) §3 の範囲内。library の build は sink 無しを拒否するので、[マニフェスト](manifesto.md) 原則 7（ホストが構造化して記録できる）は library の公開面で保たれる。新しい公開面も足さない（原則 8）。採らなかった案: B（`--audit-log <path>` を足す）は CLI の flag と envelope の直列化形式という別の公開面の決定が要り、仕組みが 2 つになる（[開発ループ手順書](loop-runbook.md) §14.1。sink 必須化とは別に設計できる）。C（envelope を stderr へ出す）は CLI の stderr の byte を変えて既存のテストと tree/VM の byte 比較を壊し、監査の記録を診断用の stream に混ぜる。D（library に「監査しない」既定の sink を足す）は §1.1 が外した sink 無し fallback を名前を変えて戻し、原則 7 を既定で弱めうるので選ばない。CLI の実行の経路は下の issue #654 Q1=A で決めた。
  - **PR #652 Q2=A（`run_for_repl`）**: 今のまま監査を通さず、doc に明記し、逸脱一覧に記録する（issue #654 Q1=A で CLI の行 1 本にまとめる）。理由: 今ある状態を広げず（`run`・`run_audited` が常に監査付きになる分、sink 無しで実行できる公開の入口は無くなる）、呼べるのは host のコードだけで script から監査を外す経路ではない。§1.1・embedding-api §3 からの逸脱は逸脱一覧に記録する（マニフェスト「現在地の扱い」・原則 9）。REPL の submission ごとの監査は transaction の journal と監査の配線の設計が要り、入れると仕組みが 2 つになる（§14.1・原則 8）。採らなかった案: B（REPL の各 submission を監査付きの経路に通す）は spec に最も忠実だが、REPL の journal・rollback と監査の配線を新しく設計する必要があり、CLI が記録を残さないのでこのスライスで入れても観測できる利得が無い（後続のスライスで扱う対象として逸脱一覧に残る）。C（sink が無い engine でだけ呼べるようにする）は sink 必須化の後に呼べる engine が無くなり、CLI の REPL が動かなくなる。
  - **PR #652 Q3=A（監査の予算）**: §11 の既定（`max_events` 100,000）を変えず、推測で広げない。理由: 監査の control-plane budget を有限のまま保ち（原則 3）、根拠のない値を置かない（優先順位の表「再現可能な検証」・原則 9）。届いた場合も `AuditFailed` → `Cancelled` の構造化された終了でホストは止まらない（原則 6）。採らなかった案: B（このスライスで公開 setter `EngineBuilder::audit_budget` を足し、CLI が大きい `max_events` を設定する）は Q4=A と食い違い、見積もった値も測る前の推測である。C（CLI だけ監査の予算を無制限にする）は原則 3 に反しうるうえ `#[doc(hidden)] pub` の抜け道を足すので選ばない。PR #652 の小節案は、CLI の tree を監査付きの経路に入れたうえで既定の予算に届くかを実装の時点で測るとしていたが、審査で legacy の上書きで fuel を増やすと届き、tree と VM の結果が分かれることが分かった（issue #654）。CLI の実行を監査付きの経路に入れない issue #654 Q1=A により、CLI について予算に届くかを測る必要は無くなった。
  - **PR #652 Q4=A（公開 setter・`AuditConfigError` の接続・`hmac_key` の注入経路）**: このスライスに含めず、後続のスライスへ送る（スライスの分割は PM が行う）。done PR で、未実装範囲・逸脱一覧の延期先「sink 必須化スライス」をそのスライスへ書き換える。理由: それぞれ公開 API の選択肢（key 必須にするか、`SecretBytes` の受け取り方、policy の検証）を持ち、含めると受入基準が 5 を超え、仕組みも 2 つになる（§14.1・原則 8）。秘匿性にかかわる key の注入は単独で設計・レビュー・審査を受けるほうが検証しやすい（原則 9）。既定 `hmac_key` に秘匿性が無いことは逸脱一覧の「（セキュリティ）」の行に残り、今より弱めない。採らなかった案: B（含める）は R-1a・R-1b の小節の延期の記録どおり 1 つで片付くが、§14.1 の上限を超え、公開 API の判断の候補がさらに増える。延期の記録はその時点の経緯で、延期先のスライスの大きさまでは定めていない。
  - **issue #654 Q1=A（CLI の tree の file/stdin の実行の経路）**: CLI の tree の file/stdin も、CLI の VM・REPL と同じく監査を通さない CLI 専用の `#[doc(hidden)]` の shim で実行する。公開の入口（`EngineBuilder::build` の sink 必須、`Engine::run`・`run_audited` は常に監査付き）は変えず、逸脱一覧に「CLI（tree・VM・REPL）は監査を通さない」行を 1 本にまとめて記録する。ASR-AT-03 を、`TSUMUGI_MAX_STEPS` で fuel を既定より大きくした審査役の再現の script でも CLI の tree と VM の stdout・stderr・exit code が変更前と一致することを測る形にする。理由: (1) 原則 5: 同じ CLI・script・環境変数で tree だけが監査の予算で `Cancelled` になり VM が完了する分かれ方が無くなる。(2) 原則 9・優先順位の表「再現可能な検証」: 「CLI の出力を変えない」を legacy の上書きを含めて測って裏付ける。(3) 原則 7: CLI は変更前も PR #652 の Q1=A の `SyncAuditSink` でも記録を残さないので、監査で観測できるものは減らず、ホストが記録できる面は library の公開面で保たれる。§1.1・embedding-api §3 からの逸脱は `run_for_repl`・CLI の VM と同じ種類で、逸脱一覧に記録する（マニフェスト「現在地の扱い」）。shim は呼べるのが host のコードだけで、script から監査を外す経路ではなく、fuel・時間などの実行の予算はそのまま掛かる（原則 3）。(4) 原則 8・§14.1: 公開 API も新しい仕組みも足さない。採らなかった案: B（公開 setter `EngineBuilder::audit_budget` を足し、CLI は fuel から求めた届かない `max_events` を設定し、CLI の VM を `Engine::run` へ移す）は原則 7 には最も忠実だが、公開 API の追加（PR #652 の Q4=A を覆す）と、fuel から event 数の上界を示す新しい根拠、VM の経路の移し替えが 1 スライスに重なる（原則 8・§14.1 を超える）。C（§7.3 の flush の規則を変え、event 数を fuel に比例させない）は目標の章の監査の観測される挙動を変える（人の領分 3）。D（今のままにし、分かれ方を逸脱として書くだけにする）は同じ入力で tree が `Cancelled`・VM が完了する分かれ方を受容し、原則 5 に反しうるので選ばない。A が触れない点: 公開の入口では、fuel を大きく取る embedder の長い実行が監査の予算で `Cancelled` になりうる（tree・VM で同じ・構造化された終了）。これは上の「範囲外」と「done PR で行う逸脱一覧の更新」に事実として書く。
  - **PR #655 Q1=A（[組み込みAPI仕様](embedding-api.md) §13.1 への記録）**: sink 必須化を §13.1 の表に 1 行で記録し、§13.1 の対象の文も「crate root の公開型の形、または公開 API の受理条件・振る舞いを変える破壊的変更」に直す（どちらも上の「done PR で行う逸脱一覧の更新」で行う）。理由: (1) `ConfigError` は `#[non_exhaustive]` で crate root から export されるので variant の追加は compile を壊さないが、sink 無しの `EngineBuilder::build` は実行時に `Err` になり、利用者のコードは壊れる。§13.1 は公開 API の変更の記録を公開 API の正本であるこの仕様にまとめるとしており、受容した破壊をそこに載せるのが原則 9（動機・保証・トレードオフの文書化）と原則 7（監査を前提にする変更を host が 1 か所で知れる）に合う。(2) 「公開型を変える」の読みはスライス小節（経緯の記録）でなく §13.1 の本文に置かないと、次の同種の変更（受理条件だけが変わる破壊）で同じ問いが出る（優先順位の表「再現可能な検証」）。(3) 表の既存の行（`tsumugi::audit::estimate_encoded_bytes` の削除）は crate root の `pub use` に無い関数で、今の対象の文はすでに表の実態より狭い。文を直すのは運用の明確化で、言語の挙動・公開 API・このスライスの目標・実装範囲・受入基準は変えない。採らなかった案: B（表に記録するが対象の文は直さず、読みを小節にだけ書く）は対象の文の 2 通りの読みが残り、読みの根拠が経緯の記録にしか無い。原則 8 の差は文 1 つ分で、A を外す理由にならない。C（`#[non_exhaustive]` で compile は壊れないので記録しない）は利用者のコードを実行時に壊す変更を公開 API の変更の記録に残さず、原則 9 に反しうるので選ばない（alpha の後方互換無保証は破壊を受容してよい根拠であって、記録を省く根拠ではない）。
- **想定の変更規模**: `src/embedding.rs`（build の検査・`ConfigError` の variant・run の分岐の削除・`run_for_cli` の shim・link 専用の構築・doc）に約 80〜150 行、`src/main.rs` に約 10〜20 行、`src/engine.rs` に数行。テストは sink 無しの build 約 200 か所の機械的な書き換えと新しいテストで約 300〜600 行（§14.1 の行数には数えない）。触る仕組みは engine の構築の検証（公開の入口を監査付きにする）1 つで、tree と VM に同じ変更を当てる（§14.1 の「同じ変更を tree と VM に当てるものは 1 つと数える」）。`run_for_cli` は `run_for_repl` と同じ本体の CLI 用の入口で、新しい仕組みではない。受入基準は 5 項目。

#### fix-asr-at-03-cli-timeout 実装スライス（ASR-AT-03 の CLI のテストの script を、runner の速さで結果が変わらない形に作り直す）

> 状態: 設計時点の記録。needs-design issue #663 の判断（Q1=A・Q2=A・Q3=A）で足した修正スライスで、設計 PR #664 のレビュー R1 で前提が反証されたため、PR #664 の判断（Q1=A・Q2=A）で設計を作り直した。PR #664 の Q2=A により、設計の反映と実装を 1 本の実装 PR（#665）で行う（#664 は閉じる）。audit-sink-required の ASR-AT-03 の debug のテスト `asr_at_03_cli_does_not_route_through_audit_with_legacy_override`（`tests/integration.rs`）が、遅い runner と計装のある `Coverage` で CLI の 30 秒の上限に届いて落ちることがある。ASR-AT-03 が本来確かめること（下）を、壁時計に依らない 3 つの観測に作り直す。言語の挙動・監査の挙動・公開 API・出荷するバイナリの口は変えない。

設計時点（main `77fee0c`、PR #664 の 5652288）の事実:

- 失敗: PR #658 の a63b19d の `Test (windows-latest)` で `ASR-AT-03 CLI [vm=false]: 30秒以内に完了しませんでした`（再実行の attempt 2 で成功）。docs だけの PR #661 の af11b7b の `Coverage`（job 144797434961）で同じ失敗が 1 件だけ出た。設計 PR #664 の 5652288 の `Coverage`（job 144843390390）でも `ASR-AT-03 CLI [vm=true]` の 1 件だけで赤になった（`--vm` 側。tree だけの問題でもない）。main `77fee0c` の CI はすべて成功している。原因は main のテストで、#661・#664 の差分とは関係がない。
- テストは debug ビルドで、反復ごとに文字列を作る `while` を 150 万回まわし（`asr_at_03_while_then_done`）、`ASR_AT_03_ENVS`（`TSUMUGI_MAX_STEPS=100000000`・`TSUMUGI_MAX_STRING_ALLOCATIONS=10000000`）の legacy の上書きで、(a) 同じ script・同じ budget を公開の入口（`Engine::run`、sink あり、`FakeClock`）で流して `Cancelled` になる前提を確かめ、(b) CLI の tree と `--vm` を `assert_cli_completes_with_legacy_override` で流す。CLI の子プロセスは `tests/support/cli_fixture.rs` の `DEFAULT_TIMEOUT`（30 秒）を越えると kill され、テストが落ちる。
- 150 万回は、既定の `max_events`（100,000、§11）に (a) が届くための値である。`BudgetCharged` は同じ resource・reason を 256 charge ごとに flush する（§7.3）ので、既定の `max_events` に届くには script の形に依らず約 2,560 万 charge が要り、debug の CLI の tree はその charge と同じだけ評価する（レビュー R1 の実測: CLI の tree は監査 event 1 件分の charge を約 1.5 万件/秒でこなし、届く script は最短でも 6.5〜7 秒）。「反復を減らし 1 反復あたりの charge を増やせば、既定の `max_events` に届いたまま大きく速くなる」という #663 の Q1=A の前提は成り立たない。
- `EngineBuilder::audit_budget_for_test`（`src/embedding.rs`）は `#[doc(hidden)]` の test 専用 shim で、`max_events` を下げられる。CLI（`src/main.rs`）は `SyncAuditSink`（envelope を持たない）を設定して build し、tree は `run_for_cli`（doc: sink が設定されていても監査 event を一切出さない）、`--vm` は engine を link の gate にだけ使い、実行は `Compiler`・`Vm` の直接呼び出しで行う。
- 800 万回の審査役の再現の script（audit-sink-required の小節）は、release ビルドでだけ走る `asr_at_03_reviewer_reproduction_script_release`（debug では `cfg_attr(debug_assertions, ignore)`）が測る。`.github/workflows/` に `--release` の test の実行は無く、このテストは CI のどこでも走っていない（下の「done PR で行う逸脱一覧の更新」）。

- **ASR-AT-03 が確かめること**（issue #663 の判断 Q1=A と kamonabe の方針の説明（issue #663 の資料のコメント）、PR #664 の判断 Q1=A から。壁時計の時間は測る対象ではない）:
  1. 公開の入口（`Engine::run`、sink あり）では、その script と budget で監査 event が出て、監査の予算（`max_events`）に届くと `Cancelled` になる。
  2. CLI の tree と `--vm` の実行の経路は監査を通らない。sink が envelope を保持する engine を渡しても、監査 event を 1 件も出さない。
  3. CLI のバイナリの tree と `--vm` は、同じ script・同じ legacy の上書きで従来どおり完了する（exit code 0、stdout `done`、stderr は legacy の上書きの deprecation warning 1 行だけ）。
- **実装範囲**（3 つの観測は同じ script・同じ legacy の上書きを使う）:
  - script・legacy の上書き・test 用の `max_events` を `tests/support/asr_at_03.rs` の 1 か所に置き、bin（`src/main.rs`）の `#[cfg(test)]` と `tests/integration.rs` が `#[path]` で同じファイルを読む。script の形は今のまま（反復ごとに `"ab" + "cd"`、そのあと `print("done")`）で、反復数は (1) が届く数（test 用の `max_events` 1,000 で約 1.1 万回）の数倍（4 万回）に留める。
  - **継ぎ目**（`src/main.rs`）: CLI の tree の file/stdin の実行本体を `execute_tree_source`（`compile`→`link`→`run_for_cli`。engine・clock を引数に取り、結果を返す）に切り出し、`run_source` は `cli_engine()`（`cli_audit_sink` を設定した build）と `SystemMonotonicClock` でそれを呼んで診断と exit code への写像を行う。`--vm` の `execute_vm_with_path` も engine・clock を引数に取り、`run_source_vm` が `cli_engine()` と `SystemMonotonicClock` で呼ぶ。test は出荷の経路と同じこの 2 つの関数を呼ぶ。`#[cfg(test)]` だけの別の実行経路は作らない（そこで 0 件を観測しても、出荷の配線を観測したことにならないため）。
  - **(1)(2) の観測**（bin の `#[cfg(test)]`）: `InMemoryAuditSink` と `audit_budget_for_test` で `max_events` を 1,000 に下げた 1 つの engine、`FakeClock`、CLI と同じ `LegacyBudgetEnv` で適用した legacy の上書き、print を集める stdout adapter だけを grant した frozen set で、(2) `execute_tree_source` が `Completed`・stdout `done`・envelope 0 件、`execute_vm_with_path` が `Ok(0)`・stdout `done`・envelope 0 件になり、そのあと (1) 同じ engine・script・budget を `Engine::run` に流すと `Cancelled` になり envelope が 1 件以上出る。
  - **(3) の観測**（`tests/integration.rs` の `asr_at_03_cli_does_not_route_through_audit_with_legacy_override`）: 同じ script と `ASR_AT_03_ENVS` を CLI のバイナリの tree・`--vm` で流し、`assert_cli_completes_with_legacy_override` の 3 つの assert（exit 0・stdout `done\n`・stderr の warning 1 行）を今のまま掛ける。以前この関数にあった既定の `max_events` での前提の検査は、(1)(2) の envelope 数の観測に置き換える。
  - テストの doc コメントを、3 つの観測とここに書いた「ASR-AT-03 が確かめること」に合わせて直す。
  - 作り直したテストで落ちるなら、テストを緩めず、実装を直す。直す範囲が spec に書かれていない判断（実装範囲・公開 API・データ構造・言語挙動）に当たれば、推測で埋めずに止まり、判断の候補を出す。
- **範囲外**（変えないもの）:
  - 公開 API（`EngineBuilder`・`Engine`・`run_for_cli` の形と doc）、出荷するバイナリの口（CLI の flag・環境変数。監査の予算を変える口を足さない。PR #664 の Q1 の D を採らない）、出荷する CLI の振る舞い（stdout・stderr・exit code）。
  - 監査の挙動（§7.3 の flush の規則・§11 の `max_events` の既定）と、CLI の実行の経路（audit-sink-required の issue #654 Q1=A）。
  - `tests/support/cli_fixture.rs` の `DEFAULT_TIMEOUT`（30 秒）。延ばさない（issue #663 の Q1 の B を採らない）。
  - `#[ignore]`・`cfg_attr(..., ignore)` の有無。debug のテストに `ignore` を付けず、release でだけ走らせる形にもしない（issue #663 の Q1 の C を採らない）。release の `asr_at_03_reviewer_reproduction_script_release`（800 万回・`TSUMUGI_MAX_STEPS=100000000`・release でだけ走らせる `cfg_attr`）も変えない。それを CI で走らせることは `.github/` の変更（凍結ファイル）で、このスライスでは扱わない。
  - `assert_cli_completes_with_legacy_override` の 3 つの assert。
  - CLI の REPL（tree・VM）の engine の build（このスライスの継ぎ目の対象ではない）。ASR-AT-03 のほかの CLI のテスト（`cli_default_budget_is_finite_in_both_engines` ほか）。
- **受入基準**:
  - **FAT-AT-01（公開の入口の前提）**: `max_events` を 1,000 に下げた engine（`InMemoryAuditSink`・`FakeClock`）で、ASR-AT-03 の script を CLI と同じ budget（`BudgetConfig::standard` に `LegacyBudgetEnv` で同じ legacy の上書き）で `Engine::run` に流すと `EmbeddingOutcome::Cancelled` になり、envelope が 1 件以上出る。確かめ方: `src/main.rs` の `asr_at_03_cli_paths_emit_no_audit_events_while_public_entry_reaches_max_events`。
  - **FAT-AT-02（CLI の経路は監査を通らない）**: 同じ engine・script・budget を、出荷する `run_source`・`run_source_vm` が呼ぶのと同じ関数 `execute_tree_source`・`execute_vm_with_path` に渡すと、tree は `Completed`、`--vm` は `Ok(0)` で、どちらも stdout `done\n`、envelope 0 件。確かめ方: 同じテスト。
  - **FAT-AT-03（CLI のバイナリの非破壊）**: 同じ script を CLI のバイナリの tree と `--vm` で同じ legacy の上書きで流すと、両方で exit code 0、stdout `done\n`、stderr は deprecation warning 1 行だけになる（3 つの assert を変えない）。確かめ方: `tests/integration.rs` の `asr_at_03_cli_does_not_route_through_audit_with_legacy_override`。
  - **FAT-AT-04（変えないもの）**: PR の差分で、公開 API、出荷するバイナリの口と振る舞い、§7.3・§11 の既定、`DEFAULT_TIMEOUT` の値、テストの `#[ignore]`・`cfg_attr(..., ignore)` の有無、`asr_at_03_reviewer_reproduction_script_release`、`assert_cli_completes_with_legacy_override` の 3 つの assert が変わっていない。確かめ方: レビュー役が diff で確かめる。debug の CLI の tree・`--vm` の実行時間の変更前後の実測は PR 本文に参考として書く（基準にはしない。届く・届かないは FAT-AT-01・02 の envelope 数で決まる）。
- **触る trust boundary と脅威**: B5（audit sink）に隣る CLI の配線（`src/main.rs` が engine を build して `run_for_cli`・`Compiler`/`Vm` を呼ぶ箇所）。TM-011（event の drop で host call を監査から隠す）について、出荷するバイナリは変更前と同じ `cli_audit_sink()`（`SyncAuditSink`）の engine で同じ関数を呼び、監査の予算を変える口も足さないので、守りの面は広がらない。`audit_budget_for_test` を呼ぶのは bin の `#[cfg(test)]` だけで、出荷するバイナリには入らない。B5 の守りの受入試験（ASR-AT-01・ASR-AT-02・TM-AT-11）は変えない。FAT-AT-02 は「CLI の経路は監査を通らない」（逸脱一覧の CLI の行）を、出荷の配線と同じ関数で直接観測するので、CLI が監査付きの経路に入る退行は envelope 数で見つかる。
- **想定の変更規模**: `src/main.rs` の `#[cfg(test)]` を除く変更が約 60〜100 行（`run_source` の本体を `execute_tree_source` へ移す行と、`execute_vm_with_path` の引数・doc）。test は bin の `#[cfg(test)]` に約 120 行、`tests/integration.rs` は差し引きで減り、`tests/support/asr_at_03.rs` は約 30 行（§14.1 の行数には数えない）。触る仕組みは ASR-AT-03 のテストの形 1 つ（継ぎ目はその観測のための切り出しで、新しい仕組みではない）。受入基準は 4 項目。
- **done PR で行う逸脱一覧の更新**: この spec の逸脱一覧は変えない（言語・監査の挙動を変えない）。[検証・リリース運用](verification-release-operations.md) の逸脱一覧に、「release ビルドでだけ走るテスト（`asr_at_03_reviewer_reproduction_script_release`）が CI のどこでも走っていない（`ci.yml` に `--release` の test の実行が無い）」行を 1 本足す（PR #664 の判断 Q1=A の「設計で守ること」）。
- **ほかのスライスとの関係**: 一時停止中の設計 PR #661（fuel-bulk-charge-b の目覚め）は、この赤で CI が通らず止まっている。再開の条件はこのスライスが `done`（issue #663 の判断 Q2=A、手順書 §6.6）。そのため `order` を今ある `ready` より前に置いた。
- **決定記録**（判断役が選択（issue #663）。Q1=A・Q2=A・Q3=A。判断役が選択（PR #664）。Q1=A・Q2=A）:
  - **issue #663 Q1=A（ASR-AT-03 の CLI が遅い runner で 30 秒の上限に届く件の直し方）**: このスライスでテストを作り直し、`DEFAULT_TIMEOUT` は延ばさない。理由: 原則 9・優先順位の表「再現可能な検証」。ASR-AT-03 が測るのは監査の予算と CLI の経路の関係で、壁時計の時間は測る対象ではない。反復を減らす点は issue #615 の「スクリプトを軽くしない」と同じ向きに見えうるが、#615 では script の重さそのもの（実装の固定費の退行）が測る対象だったのに対し、ここでは反復数は `max_events` に届くための手段である（#615 の方針は #615 のスライスと 2 つのテストについての書き込みで、すべてのテストに当てはまる方針ではない）。kamonabe の方針の説明（issue #663 の資料のコメント）のとおり、避けるのは「CI を通ればテストの中身はざるでよい」にすることで、あるべきテストの形を組んだうえで落ちるなら直すのは実装である。このうち「既定の `max_events` に届く script にする」「前提の assert を今の形のまま残す」は、前提が反証されたため下の PR #664 の Q1=A で置き換えた。採らなかった案: B（このテストだけ上限を延ばす）は、ハングを失敗として見つける上限を緩める方向で、runner がさらに遅ければまた落ちる（原則 9。マニフェストに反しうる）。C（CLI の部分を release ビルドでだけ走らせる）は、debug の CI（`Coverage` を含む）で CLI の非破壊を測らなくなり、CI で測る範囲が狭まる（原則 9。マニフェストに反しうる）。
  - **issue #663 Q2=A（止まった設計 PR #661 の扱い）**: #661 を手順書 §6.6 の一時停止（`loop:paused`）にし、再開の条件をこのスライスが `done` にする（反映済み）。
  - **issue #663 Q3=A（main の既存テストの赤の扱い）**: 手順書 §6.1 の 6 に、PR の差分と関係のない main の既存テストの赤の扱いを足す（設計 PR #664 の commit で反映した）。
  - **PR #664 Q1=A（ASR-AT-03 の作り直しの形）**: ASR-AT-03 を 3 つの観測（(1) `audit_budget_for_test` で `max_events` を下げた公開の入口で `Cancelled`、(2) 同じ engine・script・budget を CLI の tree の実行の経路に流して完了・`done`・envelope 0 件、`--vm` は engine を link の gate にだけ使う経路であることを同じ継ぎ目で確かめる、(3) CLI のバイナリの tree・`--vm` の 3 つの assert）に作り直し、#663 の FAT-AT-04 の「時間 1/3」をやめる。理由: 原則 9・優先順位の表「再現可能な検証」。#663 の Q1=A の前提（反復を減らせば既定の `max_events` に届いたまま大きく速くなる）はレビュー R1 の実測で崩れた（§7.3 の 256 charge ごとの flush と §11 の既定 100,000 から、届くまでの charge 数は script の形に依らない）。A は「届くまで回す」間接の裏付け（壁時計に依る）を、envelope 数という script と budget だけで決まる値の直接の観測に置き換える。envelope 0 件は「10 万件に届かない」より厳しい条件で、検査は弱まらず runner の速さに依らなくなる。設計で守ること: 継ぎ目は出荷の経路と同じ関数を test が呼ぶ形にし、`#[cfg(test)]` だけの別の実行経路で 0 件を観測しない。(1)(2)(3) は同じ script・同じ legacy の上書きを使う。`src/main.rs` を変えるので trust boundary の欄と規模を書き直す。release の 800 万回のテストが CI のどこでも走っていない事実は逸脱一覧に記録する。kamonabe の #615 の「スクリプトを軽くしない」は、字義どおりには #615 のスライスの「望むこと」で、ASR-AT-03 は対象に入らない。採らなかった案: B（(2) を `Engine::run_for_cli` を integration test から直接呼ぶ形にし、`src/` を変えない）は、`src/main.rs` が `run_for_cli` を呼んでいる配線をどのテストも観測しなくなり、CI で測る範囲が今より狭まる（原則 9 に反しうる）。C（既定の `max_events` のまま反復を届く数の 1.1 倍程度に削るだけ）は、最短でも 6.5〜7 秒（計装で数倍）で runner の速さに結果が左右される状態が残る（原則 9 に反しうる）。D（出荷するバイナリに監査の予算を下げる隠しの環境変数・feature を足す）は、CLI の利用者が予算を動かせる面が増え、test のためだけに B5 に隣る面と中核を広げる（原則 8・9、threat-model B5 に反しうる）。B・C・D は反しうるので選ばない。
  - **PR #664 Q2=A（設計 PR 自身の CI が直す対象のテストで赤になる行き詰まり）**: #664 のブランチから実装 PR（`fix/fix-asr-at-03-cli-timeout`、`loop:impl`）を切り、設計の commit の上に Q1 の反映と実装を積んで 1 本にし、#664 は理由と実装 PR の番号を書いて閉じる。`slices.toml` は main にエントリが無い状態から `done` へ同じ PR で行い、`design_pr`・`impl_pr` とも実装 PR の番号にする。[ドキュメント運用ガイド](documentation-guide.md) の遷移の表と手順書 §6.1 の 6 に、この形（対象は直す対象のテストで設計 PR 自身の CI が赤になる fix スライスに限る）を同じ PR で足す。理由: loop-guard §1（人を待たない）・§6 の 2（CI がすべて成功。変えない）、原則 9。loop-guard §6 のマージの条件は PR ごとに掛かり、設計 PR が先にマージされていることを条件にしていないので、守りは 1 つも緩まない。採らなかった案: B（#664 に実装の commit を足す）は、`loop:design` の PR が `src/`・`tests/` を変え、枠・1 日の上限・規模の数え方が実態と食い違う。C（赤の CI のまま kamonabe の明示の依頼で #664 をマージしてもらう）は赤の CI のまま入れる前例を作り、ループが人を待って止まる（原則 9 に反しうる）。D（loop-guard §6 の 2 に例外を足す）は凍結ファイルの変更でマージの条件そのものを緩める（原則 9 に反しうる）。C・D は選ばない。

#### audit-queue-engine-limit 実装スライス（engine 全体の audit drain queue の上限 16 MiB を facade の監査付き経路に入れる）

> 状態: **未実装**（設計のみ）。目覚め（[開発ループの守り](loop-guard.md) §4.5）の設計で、`blocked`（`blocked_reason` 「E10 統合後（roadmap.md「Phase 6 残」の記載どおり）」、`blocked_at` の無い `blocked` なので `sleep_round` 1 の寝かせが終わったものとして扱う）から戻した。判断の候補（Q1〜Q4）は判断役が選択（PR #670。Q1=A・Q2=A・Q3=A・Q4=A）。以下はその選択で書いている（下の「決定記録」）。
>
> 2026-12-12 の目覚め（`sleep_round` 2）で、`blocked`（issue #673 の Q1=A の反映 PR #674 が審査の疑いで閉じた。needs-design #676）から `todo` に戻し、前提のスライス `audit-failed-terminal` を `depends_on` に足した（小節末の「目覚め（2026-12-12）の前提の見直し」）。下の本文と受入基準は PR #670 の設計のままで、issue #673 の Q1=A の読み替えは入っていない。この目覚めの判断の候補（Q1・Q2）は判断役が選択（PR #747。Q1=A・Q2=A）。小節末の「目覚め（2026-12-12）の決定記録」に書いた。

設計時点（main `69d4d0f`）の事実:

- 止まった原因として書かれていたのは「E10 統合後」で、未実装範囲の行は「複数 execution 共有の queue 会計と wake 経路が scheduler（E10 統合）と不可分なため延期」としている。E10（[組み込みAPI仕様](embedding-api.md) の 2 つの `Engine` の統合）は main でも未実装で、`slices.toml` にスライスも無い。scheduler の `crate::engine::Engine` は sink を持たず、`YieldReason::AuditBackpressure` を返さない（逸脱一覧の B-1 の行）。この原因は main に残っている。
- 一方で、sink を持つのは embedding の `Engine`（facade）だけで、§10.2 の queue が存在するのもこの経路だけである。`Engine` は `Send + Sync`（`src/embedding.rs` の単体テストの `assert_send_sync::<Engine>()`）で、`run_audited`・`run` は `&self` を取る。そのため host は 1 つの `Engine` を `Arc` で共有し、別々の thread・別々の `ExecutionContext` で監査付きの実行を同時に走らせられる。今の facade には、その合計を数える場所が無い。
- per-execution の queue（B-2）は `AuditQueueMeter`（`src/audit.rs`）で、facade の driver（`run_audited_driver`・`run_audited_driver_vm`）が実行ごとに `set_audit_queue` で張る。event を buffer へ積むと `admit`、sink の ack で `release` し、判定（`exceeded`）は buffer 由来の `bytes` に accumulator 内の確定済み `BudgetCharged`（`queued_bytes`）を足して上限と比べる。判定点は tree がトップレベルの文・反復の境界、VM が side table の Statement・BackEdge・BlockEnd（audit-vm-block-end-boundary）で、前進（1 文・1 反復以上）が無ければ yield しない。
- facade の driver は `YieldedAuditQueue` を受けると `flush_events` で buffer を配送し（sink の `Pending` はこの中で再送して round-trip する。`AuditDelivery::deliver`）、自分の queue を 0 に戻してから次の `run_slice` で `Resumed(AuditBackpressure)` を積む。自分の queue を 0 に戻せば per-execution の上限は必ず解けるので、今の driver には「待つ」処理が無い。engine 全体の上限は、自分の queue を 0 に戻しても他の実行の分で解けないことがあり、ここで待ち方（wake 経路）が要る。
- `AuditBudget`（§11）に engine 全体の上限の field は無い。§10.2 は値（16 MiB）だけを定める。

前提の見直し: 原因（E10 が無い）は消えていないが、§10.2 の queue が今あるのは facade だけなので、facade の中の合計と facade の中の待ち方だけなら E10 を待たずに作れる。scheduler の経路は sink を持たないので、そこに queue は無く、合計に入るものも無い。sink を scheduler へ配線するとき（E10）に、そこで wake を `ExecutionWaker` に載せ替える（範囲外）。こう分けると、止まった原因（scheduler の wake 経路）をこのスライスの外に出せる。分けることは Q1=A で判断役が選択した（PR #670）。

- **実装範囲**:
  - **engine 全体の計器**: crate 内部の型（例: `EngineAuditQueue`。`src/audit.rs`）を足し、embedding の `Engine` が `Arc` で 1 つ持つ。中身は、実行ごとの登録（その実行が最後に公表した queue の byte 数）と合計、上限（既定 16 MiB = 16,777,216 byte の定数）、合計が減ったことを待ち手へ知らせる仕組み（`Mutex` と `Condvar` など）。合計は checked / saturating の算術で数え、overflow しない。
  - **公表**: `AuditQueueMeter` が engine 全体の計器への登録を持つ（監査付き facade が `set_audit_queue` と同じ位置で張る。tree と VM で同じ計器・同じ関数を使う）。各実行は、判定点で計算する `queued_bytes`（accumulator 内の分を含む、B-2 と同じ値）と、ack による `release` の後の値を自分の登録へ公表する。engine 全体の合計は各実行の最後に公表した値の和である。公表は判定点と ack の時だけなので、合計は判定点の粒度の値になる（per-execution と同じ soft limit。範囲外の項）。
  - **判定**: 判定点の条件を「前進があり、かつ（自分の `queued_bytes` ≥ `max_pending_bytes`、または engine 全体の合計 ≥ engine 全体の上限）」にする。判定点・前進の条件・yield の事由（`AuditBackpressure`）・`Yielded`/`Resumed` の積み方は B-2・audit-vm-triple-c・audit-vm-block-end-boundary のまま変えない。tree と VM で同じ条件を使う（計器の関数 1 つ）。
  - **待ち方**（Q2=A）: driver（tree・VM の両方）は、queue の上限による yield を受けて `flush_events` で自分の queue を 0 に戻した後、engine 全体の合計が上限以上なら、合計が上限未満になるまで計器の上で待つ（他の実行の ack・終了で起こされる）。cancel の token と deadline の clock は計器の `Condvar` を起こさないので、待ちは必ず有限の間隔で起き直す形（timeout 付きの wait。間隔は host call の待ちの `HOST_CALL_PARK_INTERVAL` と同じ 5 ms の実装の定数）にし、知らせが来なくても checkpoint を見る（host call の待ちの `park_timeout` と同じ考え方。PR #670 の Q2=A の「設計で守ること」）。起こされるのを待つだけの形では §10.2 の「backpressure中も…監視する」と EQL-AT-02 を満たせない。待つ間は起き直すたびに、sink の `Pending` の待ちと同じ cancel → deadline の checkpoint（`audit_backpressure_stop_requested`）を見て、立っていれば待ちをやめて `AuditFailure::BackpressureDeadline` で fail-closed にする（§10.2「backpressure中もexecution deadlineとcancelを監視する」「scriptのDeadlineより優先」。既存の sink `Pending` の待ちと同じ写像）。待ちの後は今の driver と同じく次の `run_slice` で `Resumed(AuditBackpressure)` を積んで続ける。待つ実行は自分の queue を 0 に戻してから待つので、この待ちに入った実行どうしが互いの byte を待つ循環は起きない。ただし host function の中から同じ `Engine` で別の `ExecutionContext` の監査付きの実行を走らせる形（再入の禁止は同じ context/handle と sink callback の中だけで、この形は禁じられていない）では、外側の実行は host call の中で止まったまま最後に公表した byte を持ち、内側の実行がその byte のために待つので、外側は内側を、内側は外側を待つ循環が起こりうる。外側は内側の戻りを待つ host call の中にいるので外側の cancel は見られず、deadline が効かない構成（clock が進まない・deadline が遠いなど）では内側の cancel しか出口が無い。この循環も、他の実行の sink が遅いだけの待ちも、次の backstop で有限に終わる（Q4=A）。
  - **待ちの backstop**（Q4=A）: 計器の上の待ちに、注入された clock・deadline に依らない上限として「起き直しの回数」の上限（実装の定数。例: `AUDIT_ENGINE_QUEUE_MAX_WAKEUPS = 12_000`）を置く。1 回の待ちの中で、起き直して（timeout でも知らせでも）checkpoint を見た後に合計がまだ上限以上なら 1 回と数え、この回数を超えたら待ちをやめて `AuditFailure::BackpressureDeadline` で fail-closed にする（sink `Pending` の待ちの `AUDIT_BACKPRESSURE_MAX_RESENDS` と同じ写像。新しい outcome・`AuditFailure` の variant・event の種類・公開 API を足さない）。回数は待ちごとに 0 から数え直す（前の待ちの回数を持ち越さない）。値と理由: 合計時間ではなく回数にするのは、既存の backstop（`AUDIT_BACKPRESSURE_MAX_RESENDS`）と同じ形にし、注入された clock とも OS の時計とも別の時間源を facade に足さないためである。12,000 回は、知らせが来ず timeout だけで起き直すとき 12,000 × 5 ms ≈ 60 秒で、deadline が効かない構成（clock が進まない・deadline が遠いなど）でも呼び出し thread が止まる時間を 1 分程度に抑える（原則 1 のホストの可用性）。他の実行が ack・終了で知らせるたびに起き直すので、合計が上限以上のまま知らせが続く混み合いでは 60 秒より早く届きうるが、その場合も合計が上限未満に下がらないまま 12,000 回起き直したことを意味し、待ち続けるより制御された失敗にする（原則 6）。deadline が効く構成（`FakeClock` が deadline まで進むなど）では通常 deadline の checkpoint が先に効き、backstop は deadline が効かない構成の最後の出口である。backstop は循環だけでなく「deadline が効かない構成で他の実行の sink が遅いだけ」の待ちも fail-closed にする。これは sink `Pending` の backstop と同じ性質で、done PR で逸脱一覧の B-2 の行に書き足す（原則 9）。backstop で終わるときも、cancel・deadline で終わるときと同じく Terminal を journal に append し（`AuditFailed` の通常の経路）、登録を外して公表値を合計から引き、待ち手へ知らせる（下の「登録の後始末」と EQL-AT-03 の guard の経路）。test で回数を下げる口は、Q3=A と同じ扱いの `#[doc(hidden)]` の test 専用 shim（例: `audit_engine_queue_max_wakeups_for_test(n: u64)`。0 は panic）とし、公開 API は足さない。
  - **登録の後始末**: 実行がどの形で終わっても（Terminal・`AuditFailed`（待ちの cancel・deadline・backstop を含む）・link の失敗・pre-cancel・panic を `InternalFailure` にする経路）、その実行の登録を外して公表した値を合計から引き、待ち手へ知らせる（`Drop` で外す guard にする）。前の実行の byte を持ち越さない（B-2 の「前実行の計上を持ち越さない」と同じ）。
  - **test 用の上限**（Q3=A）: `EngineBuilder` に `#[doc(hidden)]` の test 専用 shim（例: `audit_engine_queue_limit_for_test(limit: u64)`。`audit_budget_for_test` と同じ扱い。0 は panic）を足し、engine 全体の上限を下げられるようにする。公開の `AuditBudget` は変えない。待ちの backstop の回数を下げる shim（上の「待ちの backstop」）も同じ扱いにする。
- **範囲外**:
  - scheduler の `crate::engine::Engine` の経路（E10）。sink を持たないので queue も合計も無い。sink を scheduler へ配線するときに、待ちを `ExecutionWaker` の wake に載せ替え、`ExecutionHandle` の poll で返す形にする（逸脱一覧の B-1 の行と未実装範囲の scheduler の再入検出の行のまま）。
  - 判定を関数・callback 本体の中でも行うこと（逸脱一覧の B-2 の「トップレベル境界だけの soft limit」の行）。engine 全体の上限も同じ判定点だけで、同じ soft limit になる（done PR でその行に書き足す）。
  - engine 全体の上限を host が変える公開 setter と `AuditBudget` の field（未実装範囲の「監査設定の公開 setter」の行と同じ後続のスライスへ）。
  - 別々の `Engine` の間の合計（process 全体）。§10.2 の「engine全体」は 1 つの `Engine` の中の合計と読む。
  - 1 つの実行だけのときの監査の挙動。既定では engine 全体の上限（16 MiB）が per-execution の上限（1 MiB）より大きく、1 つの実行の公表値は判定点で per-execution の上限を先に超えるので、engine 全体の条件だけで yield することは無い（EQL-AT-04 で確かめる）。
- **受入基準**:
  - **EQL-AT-01・02・05 の筋書きの条件**（結果を thread の速さから切り離すため。以下の 3 つの受入基準のテストはすべてこの条件を満たす）: (i) B の sink は、B の `execution_id` の batch に対して、gate が開くまで submit の中で gate を待つ（または `Pending` の再送ごとに gate を待って間を置く）。sleep せずに `Pending` を返すだけの sink では、B が gate を開ける前に `AUDIT_BACKPRESSURE_MAX_RESENDS` か B 自身の deadline に届いて `BackpressureDeadline` で終わり、A が B と無関係に再開しうるので使わない。B は deadline に届かない構成にする（B の `FakeClock` をテストの間に進めない。公開の `ExecutionRequest::new(budget, clock)` は clock を必須で受け取り、`BudgetConfig.deadline` も省けないので、deadline を与えない構成は作れない）。(ii) gate を開けた後の B に、engine 全体の合計を上限以上に戻す判定点が無い（例: gate で止まる flush を起こす文を B の script の最後の文にし、その後の B の判定点で B の公表値が上限に届かない形）。この形を作れない筋書きでは、A の比較（event 列・`Yielded`/`Resumed` の位置と数）を A の最初の `Resumed(AuditBackpressure)` までに限る。(iii) A を始めるのは、B の登録の公表値が engine 全体の上限以上になったことを確かめた後（crate 内の確認用の関数か、B の sink の submit に入ったことの知らせで確かめる）。(iv) gate を開ける操作（EQL-AT-01・05）、A の `FakeClock` を進める操作と A を cancel する操作（EQL-AT-02）は、A の `Yielded(AuditBackpressure)` の batch が sink に届いた後に行う。A は yield を受けると自分の queue を flush し、その中で `Yielded` を配送してから計器の上の待ちに入るので、この時点より後なら A が待ちに入ったかどうかに依らず A の event 列は同じになり、EQL-AT-02 では待ちの checkpoint で `BackpressureDeadline` が確定する。この時点より前に行うと、EQL-AT-01 では A が engine 全体の条件で yield せずに完了し、EQL-AT-02 では A が判定点の前の通常の checkpoint で `DeadlineExceeded`・`Cancelled` になりうる。
  - **EQL-AT-01（engine 全体の上限での yield と再開）**: `audit_engine_queue_limit_for_test` で上限を小さくした 1 つの `Engine` を 2 つの thread で共有する。実行 B の sink は、上の条件 (i) の形で gate が開くまで B の batch を ack せず、B の queue（公表値）を engine 全体の上限以上に保つ。B がその状態に入った後に実行 A（別の `ExecutionContext`）を始めると、A は最初の判定点（前進の後）で `Yielded(AuditBackpressure)` を積んで待ち、その batch が sink に届いた後に（条件 (iv)）gate を開けて B が ack されると `Resumed(AuditBackpressure)` を積んで再開し、完了する。A の値・出力・fuel・budget の各カウンタは、B が無いときの A と一致し、A の event 列は捨てられた・上書きされた event が無い（sequence が 0 から連続し、Terminal で終わる）。tree と VM の両方で確かめる。確かめ方: `tests/audit_queue_bytes.rs` に足すテスト。
  - **EQL-AT-02（待ちの間の cancel と deadline）**: EQL-AT-01 の待ちの間（A の `Yielded(AuditBackpressure)` の batch が sink に届いた後。条件 (iv)）に A の deadline（`FakeClock` を進める）が来ると、A は `AuditFailed`（`AuditFailure::BackpressureDeadline`）になり、Terminal が journal に append されている。cancel でも同じ写像になる。A の `FakeClock` を進めない（deadline に届かない）構成で、test 専用 shim で待ちの backstop の回数を小さくすると、A は cancel も deadline も無いまま backstop に届いて `AuditFailed`（`AuditFailure::BackpressureDeadline`）になり、Terminal が journal に append され、A の登録が外れている（engine 全体の合計が B の公表値だけになる）（Q4=A）。どの場合も B は影響を受けず、gate を開けた後に完了する（上の条件 (i)）。tree と VM の両方。確かめ方: 同上。
  - **EQL-AT-03（登録の後始末）**: 実行が `Completed`・`RuntimeError`・sink の `Failed` による `AuditFailed`・host function の panic による `InternalFailure` のそれぞれで終わった後、engine 全体の合計が 0 に戻る（crate 内の確認用の関数か、続けて走らせた実行が engine 全体の条件で yield しないことで確かめる）。確かめ方: `src/embedding.rs` の単体テストまたは `tests/audit_queue_bytes.rs`。
  - **EQL-AT-04（1 つの実行は変わらない）**: 既定の上限で 1 つの実行だけを走らせたとき、B-2・audit-vm-triple-c・audit-vm-block-end-boundary の既存のテスト（B2-AT-01..10・VBE-AT-01..05 ほか `tests/audit_queue_bytes.rs`・`tests/audit_core.rs`）と `tests/vm_parity.rs` が無改変で緑で、既知の差分一覧（`KNOWN_DIFFS`）が増えない。確かめ方: 既存のテストの緑。
  - **EQL-AT-05（tree と VM の差分テスト）**: EQL-AT-01 の筋書き（B の gate を先に閉じた状態で A を始める）を `tests/vm_parity.rs` の `Axis::Audit` に入れ、A の `Yielded`/`Resumed(AuditBackpressure)` の位置と数を含む event 列と outcome が tree と VM で一致することを gate する。上の条件 (i)〜(iv) の下では、B の状態（公表値が上限以上で、gate が開くまで ack されない）を A の開始前に固定し、gate を開けた後の B が合計を上限以上に戻さない（または比較を A の最初の `Resumed(AuditBackpressure)` までに限る）ので、比較する範囲の A の yield の位置と数は thread の速さに依らない。確かめ方: `tests/vm_parity.rs`。
- **触る trust boundary と脅威**: B5（audit sink）。[脅威モデル](threat-model.md) TM-011（event の drop・reorder で host call を監査から隠す）について、engine 全体の上限でも event を捨てず上書きせず yield する（EQL-AT-01）。待ちの間の cancel・deadline でも Terminal を append して fail-closed にする（EQL-AT-02）。TM-006（巨大な値・入力で memory を使い尽くす）について、同時に走る監査付きの実行の queue の合計を engine 全体で有界にする（[マニフェスト](manifesto.md) 原則 3「エンジン全体の…総資源消費も制御対象とする」。EQL-AT-01）。登録の漏れで後の実行が待ち続ける形の可用性の低下（原則 1）は EQL-AT-03 で確かめる。host function の中の入れ子の実行による待ちの循環と、deadline が効かない構成（clock が進まない・deadline が遠いなど）で他の実行の sink が遅いだけの待ちは、待ちの backstop で有限に終わり `BackpressureDeadline` で fail-closed になる（原則 1・6。EQL-AT-02）。backstop は呼び出し thread が止まる時間を、deadline が効かない構成でも timeout だけの起き直しで約 60 秒までに抑える。既存の TM-AT-11 はそのまま。
- **想定の変更規模**: `src/audit.rs`（engine 全体の計器・登録の guard・`AuditQueueMeter` の公表と判定）に約 100〜180 行、`src/embedding.rs`（`Engine` の field・build・test 用 shim 2 つ・tree と VM の driver の待ちとその backstop）に約 80〜150 行、`src/eval.rs`・`src/vm.rs` の判定点に各数行。合計 約 190〜350 行。テストは約 350〜550 行（§14.1 の行数には数えない）。触る仕組みは監査の経路（audit drain queue の会計）1 つで、tree と VM に同じ変更を当てる（§14.1 の「同じ変更を tree と VM に当てるものは 1 つと数える」）。受入基準は 5 項目。
- **done PR で行う逸脱一覧の更新**: 未実装範囲の「engine 全体の audit drain queue byte 上限（16 MiB）」の行を消す。逸脱一覧の B-2 の「audit drain queue byte 上限の判定がトップレベル境界だけの soft limit」の行に、engine 全体の上限も同じ判定点だけで判定し、合計は判定点と ack の時の公表値の和であること、engine 全体の待ちは deadline が効かない構成（clock が進まない・deadline が遠いなど）でも起き直しの回数の backstop で `BackpressureDeadline` になること（sink `Pending` の backstop と同じ性質）を書き足す。scheduler の経路に engine 全体の会計が無いことは、B-1 の行（scheduler は sink を持たない）に含まれると書き足す。engine 全体の上限を host が変えられないことを、未実装範囲の「監査設定の公開 setter」の行に書き足す。ロードマップの「Phase 6 残」の行から「audit drain queue の engine 全体 16 MiB 上限（§10.2、E10 統合後…）」を、facade は実装済み・scheduler は E10 と読める形に直す。
- **決定記録**（判断役が選択（PR #670）。Q1=A・Q2=A・Q3=A・Q4=A）:
  - **Q1=A（E10 を待たずに facade の中だけで入れるか）**: facade（embedding の `Engine`）の中の合計（実行ごとの公表値の和）と facade の driver の待ちで入れ、scheduler の経路の wake は E10 に残す。理由: [マニフェスト](manifesto.md) 原則 3（「個々の実行が上限内でも、同時実行の合計によってホストが過負荷になる…エンジン全体の…総資源消費も制御対象とする」）・原則 1、優先順位の表「制御可能な最悪時負荷」、§10.2（engine 全体は最大 16 MiB）。`Engine` は `Send + Sync` で `run_audited` は `&self` なので、1 つの `Engine` を共有した監査付きの実行の合計は今は数える場所が無い。scheduler の `Engine` は sink を持たず（逸脱一覧の B-1 の行）§10.2 の queue はそこに無いので、facade の中だけの合計で 1 つの `Engine` の中の queue の合計を漏れなく数えられ、scheduler を範囲外にしても新しい穴を作らない。待ちは呼び出し thread を止めるが、facade は既に sink の `Pending` と host call の待ちで同じ形（cancel・deadline を見る同期の待ち）を持ち、Q2=A で cancel・deadline の監視と fail-closed を条件にしているので原則 1 に反しない。tree と VM は同じ計器・同じ条件で、EQL-AT-05 で gate する（原則 5）。loop-guard §4.5 の目覚めは「前提を見直しても進められる形が無ければ」寝かせ直すと定めており、進められる形（A）がある。採らなかった案: B（E10 まで寝かせ直す）は、E10 が未実装で `slices.toml` にスライスも無く、facade の同時実行の queue の合計が期限なく無制限のまま残る（原則 3・原則 1 に反しうる）。B の利点（facade の待ちを E10 で作り直さずに済む。原則 8）は、優先順位の表で「制御可能な最悪時負荷」より下に置く。
  - **Q2=A（自分の queue を 0 に戻しても合計が上限以上のときの待ち方）**: driver が engine 全体の計器の上で待ち、待つ間は cancel → deadline の checkpoint を見て、立てば `AuditFailure::BackpressureDeadline` で fail-closed にする（実装範囲の「待ち方」）。理由: §10.2（「上限へ達したらsemantic executionを進めずAuditBackpressureでyieldする。queueを捨てたり古いeventを上書きしない」「backpressure中もexecution deadlineとcancelを監視する」「scriptのDeadlineより優先」）をそのまま満たすのは A だけである。原則 1（待つ間 semantic work をしない）・原則 4（backpressure）・原則 6（構造化された停止）、優先順位の表「構造化された停止・失敗」。既存の sink `Pending` の待ち（`AuditDelivery::deliver` の loop。各回の先頭で `audit_backpressure_stop_requested` → `BackpressureDeadline`）と同じ写像で、新しい outcome・event の種類を足さない（原則 8）。待ち手は自分の queue を 0 に戻してから待つので、この待ちに入った実行どうしの循環は起きないが、host function の中から同じ `Engine` で別の実行を走らせる入れ子の形では循環が起こりうる（レビュー R1 の指摘 2）。これは cancel・deadline・待ちの backstop（Q4=A）で有限に終わる。設計で守ること: cancel の token と deadline の clock は計器の `Condvar` を起こさないので、待ちは任意ではなく必ず有限の間隔で起き直して checkpoint を見る形にする（host call の待ちの `park_timeout` と同じ考え方）。そうしないと §10.2 の「backpressure中も…監視する」と EQL-AT-02 を満たせない。採らなかった案: B（待たずに次の判定点でまた yield し、`Yielded`/`Resumed` を繰り返す）は、他の実行が ack されるまで空回りで CPU を使い（原則 1）、`Yielded`/`Resumed` の event が増えて §11 の `max_events` に届き、無関係な実行が `AuditFailed` になりうる（原則 3・原則 6 に反しうる）。C（合計が上限以上なら `AuditFailure` で fail-closed にする）は、§10.2 の「yield する」に反し、他の実行の sink の遅れで無関係な実行が失敗して、同じ script・入力から同じ結果という原則 5 と、優先順位の表の「構造化された停止」（止まれるのに失敗にする）に反しうる。
  - **Q3=A（test で上限を下げる口）**: `EngineBuilder` に `#[doc(hidden)]` の test 専用 shim を足し、公開の `AuditBudget` は変えない（実装範囲の「test 用の上限」）。理由: 原則 8、§11（`AuditBudget` の公開の定義に engine 全体の上限の field は無く、§10.2 は値 16 MiB だけを定める）、逸脱一覧の「監査設定の公開 setter」の行（後続のスライスへ延期。PR #652 の Q4=A）との一貫性。既存の `audit_budget_for_test` と同じ扱いで、公開 API を足さない。host が上限を変えられないことは done PR で未実装範囲の行に書き足すので記録が残る（原則 9）。既定の 16 MiB は常に効くので、原則 3 の制御は shim の有無に依らない。採らなかった案: B（`AuditBudget` に engine 全体の上限の field を足す）は、マニフェストには反しないが、§11 の公開の構造体を変え、監査設定の公開面をまとめて後続のスライスで決めるという PR #652 の Q4=A と食い違い、このスライスの範囲（queue の会計 1 つ）も広がる（原則 8）。
  - **Q4=A（engine 全体の待ちに上限が無い場合の扱い）**: 計器の上の待ちに、注入された clock・deadline に依らない backstop（起き直しの回数の上限）を置き、超えたら `AuditFailure::BackpressureDeadline` で fail-closed にする（実装範囲の「待ちの backstop」）。回数か合計時間かと値は A の中で設計役が決めた（回数、12,000 回。理由は実装範囲の同項）。理由: [マニフェスト](manifesto.md) 原則 1（「過負荷時には…走り続けるのではなく、実行を一時停止、延期、キャンセル、または制御されたエラーとして終了できるようにする」）・原則 6（「完了、停止、または失敗のいずれかを観測可能な形で扱える」）、優先順位の表「ホストの可用性」「構造化された停止・失敗」、§10.2（「sinkが永久に`Pending`のままdeadlineへ達した場合のoutcomeは`AuditFailure::BackpressureDeadline`」「実行結果は成功だが監査が欠ける状態を作らない」）。再入の禁止は同じ context/handle と sink callback の中だけ（[組み込みAPI仕様](embedding-api.md) の再入の項、`src/embedding.rs` の `reject_sink_callback_reentry` と `running`）で、host function の中から同じ `Engine` で別の `ExecutionContext` を走らせる形は禁じられていないので、外側の公表値のために内側が待つ循環が成り立つ。待ちの出口は cancel → deadline の checkpoint だけで、deadline が効かない構成（clock が進まない・deadline が遠いなど）では内側の cancel しか残らない。既存の sink `Pending` の待ちは同じ理由（deadline が効かない構成でも無限ループしない）で `AUDIT_BACKPRESSURE_MAX_RESENDS` を置き、超えたら `BackpressureDeadline` にしている。A はこれと同じ形・同じ写像で、新しい outcome・`AuditFailure` の variant・event の種類・公開 API を足さない（原則 8、既存の決定との一貫性）。Q2=A の「待つ間 semantic work をしない・捨てない・cancel/deadline を見る」は変えず、有限に終わることだけを足す。backstop で終わるのは「止まれないので制御された失敗にする」場合で、Q2 で C を採らなかった理由（止まれるのに失敗にする）には当たらない。設計で守ること: (i) backstop は deadline が効かない構成で効くことが目的なので、注入された clock・deadline に依らない数え方にする。(ii) backstop で終わるときも Terminal を journal に append し、登録を外して待ち手へ知らせる（EQL-AT-03 の後始末と同じ）。(iii) 循環だけでなく「deadline が効かない構成で他の実行の sink が遅いだけ」の待ちも同じ backstop で fail-closed になる。これは sink `Pending` の backstop と同じ性質で、小節と done PR の逸脱一覧の更新に書いて残す（原則 9）。採らなかった案: B（backstop を置かず、deadline が効かない構成で入れ子の実行が engine 全体の上限に届くと待ち続けうることを逸脱一覧に書く）は、呼び出し thread が cancel されるまで期限なく止まり、完了・停止・失敗のどれも観測できない状態を既知のまま残す（原則 1・原則 6 に反しうる）。同じ facade の sink `Pending` の待ちが backstop を持つのに新しく足す待ちだけ持たないことにもなり、逸脱一覧に書いてもこのスライスが新しく作る待ちの穴であることは変わらない。C（host call の中にいる実行の公表値を合計から外す）は、入れ子の実行が持つ queue の byte が engine 全体の合計に入らず、入れ子の深さの分だけ 16 MiB を超えうる（原則 3「エンジン全体の…総資源消費も制御対象とする」、§10.2 の「engine全体は最大16 MiB」に反しうる）。Q1=A の「facade の中の合計で漏れなく数える」とも食い違い、判定の意味が変わって設計のやり直しになる（原則 8）。
- **目覚め（2026-12-12）の前提の見直し**（[開発ループの守り](loop-guard.md) §4.5。`sleep_round` 2、`blocked_at` 2026-12-04T20:05:06Z）:
  - 経緯: 実装役は PR #670 の設計で実装したが、EQL-AT-02 の「Terminal が journal に append されている」を満たす経路が main に無いと分かって止めた（needs-design #673）。判断役は #673 で Q1=A（待ちの失敗も Terminal を append しない今の経路にし、EQL-AT-02 から外す）を選んだ。その反映の PR #674 は、審査で原則 7 の疑い（新しく作る待ちに、Terminal の記録されない終了を足して穴を広げる）を受けて閉じた。目覚めのあとの疑い 1 件目なので `blocked` に戻した（needs-design #676）。
  - 設計時点（main `355e18e`）の事実（`src/embedding.rs` を `AuditDrive::Failed` と `AuditedOutcome::AuditFailed {` の 2 つの語で grep し、当たった箇所を読んで確かめた）:
    - `run_audited_inner` の `AuditDrive::Failed` の腕（`src/embedding.rs:2760-2774`、コメント「Terminal は出さない」）は、Terminal を組まずに `AuditFailed` を返す。`AuditDrive::Failed` を作るのは、tree の driver の link 後の flush の失敗（`:2922`）、tree の slice ごとの flush の失敗（`:2959`）、VM の `run_vm_transactional` の失敗（`:3054`）、VM の終了時の flush の失敗（`:3061`）の 4 か所である。止まった原因はいまも残っている。
    - `AuditFailed` を返すほかの箇所のうち 2 つは、予約 slot へ `Terminal(AuditFailure)` を append してから配送を試み、その後で `AuditFailed` を返す。Started の ack の失敗（`:2667-2697`）と、Terminal の encode の失敗（`:2808-2838`）である。Started を journal に append できないとき（`:2639-2647`）は Terminal も出さない。§10.1 の「callerにはTerminalがjournalへappendされた後でのみ`AuditFailed`を返す」の形は、ほかの失敗の経路にはすでにある。
    - B2-AT-05（`tests/audit_queue_bytes.rs:426-463`）は、sink の `Pending` の待ちの `BackpressureDeadline` で「Terminal は配送されない」を確かめている。
    - `avt_at_08_fail_closed_matches_tree`（`src/embedding.rs:9743` の AVT-AT-08 の `host-call-fail` の場合、`:9780-9795`）も、HostCallStarted の submit で sink が `Failed` を返したとき（`assert_fail_parity`、`:9720-9737`）に sink へ配送された envelope に Terminal が無いこと（"host-call-fail: Terminal は出ない"）を assert している。この場合は D-170 の行の経路（sink の `Failed`）を通るので、前提のスライスで Terminal を append して配送を試みる形にすると、このテストの期待値と食い違う。Terminal が無いことを固定する既存テストは、`AuditEvent::Terminal` の否定と「Terminal は出」の 2 つの形で `src/`・`tests/` を grep して、この 2 つ（B2-AT-05 と AVT-AT-08 の `host-call-fail`）を確かめた。`tests/audit_core.rs:637-678` は Started の失敗の経路で D-170 の外である。ほかの書き方で固定しているテストが残りうる。（レビューの指摘で追記）
    - 逸脱一覧の D-170 の行（Started の ack の後の監査の失敗で Terminal を append しない）はあるが、`slices.toml` にそれを直すスライスは無かった。`status` が `done` でないスライスの title を `Terminal`・`AuditFailed`・`監査失敗` で探して確かめた。当たった `fix-run-audit-failure-outcome` は `Engine::run` の outcome の写像のスライスで、Terminal の append は範囲外である。
  - 共通する原因: このスライスが新しく作る待ちは、cancel・deadline・backstop で終わるとき、Terminal を append しない `AuditDrive::Failed` の経路しか出口に持たない。PR #670 の小節は「Terminal を journal に append し（`AuditFailed` の通常の経路）」と書いたが、その経路は main に無かった（#673）。それを無い前提に読み替えると、新しい待ちが穴を広げる（#674 の審査）。待ちを作らずにすぐ `AuditFailed` にする形（#676 の候補の B）も、同じ経路を出口にするので、この原因は消えない。
  - 見直した形: 前提のスライス `audit-failed-terminal`（`todo`、未設計、`lineage = "audit-queue-engine-limit"`）を `slices.toml` に足す。このスライスは `AuditDrive::Failed` の経路で予約済みの Terminal を journal に append してから `AuditFailed` を返す土台を作り、D-170 の行を直す。このスライスの `depends_on` にそれを足して `todo` に戻す。そうすれば、このスライスの待ちの失敗はその土台を出口にでき、新しい待ちが Terminal の記録されない終了を足すことはなくなる。受入基準は上の EQL-AT-01..05（PR #670）のままにし、EQL-AT-02 の「Terminal が journal に append されている」も外さない。issue #673 の Q1=A による読み替え（PR #674）は採らない。この形は #676 の判断の候補の A で、判断の候補 Q1 として設計 PR #747 に出し、判断役が選択した（PR #747、Q1=A）。前提のスライスの範囲は D-170 の行の経路全体にする（判断役が選択、PR #747、Q2=A）。下の「目覚め（2026-12-12）の決定記録」を参照。
  - 目覚め（2026-12-12）の決定記録（判断役が選択（PR #747）。Q1=A・Q2=A）:
    - **Q1=A（目覚めでこのスライスをどう組み直すか）**: 前提のスライス `audit-failed-terminal` を分け、このスライスは `depends_on` にそれを足して `todo` に戻す。受入基準は PR #670 の EQL-AT-01..05 のまま（EQL-AT-02 の「Terminal が journal に append されている」を残す）とし、issue #673 の Q1=A の読み替えは採らない。理由: #673・#674 の審査（#676 に転記）・#676 の 3 件は、どれも「新しく作る待ちの失敗の出口が、Terminal を append しない `AuditDrive::Failed` の経路しか無い」に行き着く（上の「共通する原因」）。A は依存の順を入れ替える構造の変更で、新しい待ちが土台を出口にするので原因そのものが消える（loop-guard §4.3 の前提の見直し・§4.5）。§10.1「callerにはTerminalがjournalへappendされた後でのみ`AuditFailed`を返す」「通常のbudget/backpressure/sink error経路ではStart/Terminal各1件を必ず維持する」と §10.2「予約済みTerminalをappendする」に向かう形で、[マニフェスト](manifesto.md) 原則 7・原則 9、優先順位の表「構造化された停止・失敗」に沿う。このスライスの目標（engine 全体の合計を有界にする。原則 3）・言語の挙動・公開 API は変えない。このスライスは `lineage` を持たないので、分けることは loop-guard §4.3 に反しない。採らなかった案: B（待ちを作らずすぐ `AuditFailed` にする）は、すぐ失敗させる経路も同じ `AuditDrive::Failed` を通るので共通の原因が消えず、Terminal の記録されない終了の入口を足す（原則 7）。§10.2 の「yieldする」からも外れ、他の実行の sink の遅れで無関係な実行が失敗する（原則 5、優先順位の表「構造化された停止・失敗」。PR #670 の Q2 で C を採らなかった理由と同じ）。C（#673 の Q1=A のまま進む）は #674 の審査が疑いとした形そのままで、同じ原因の穴埋めを続けることに当たる（原則 7、loop-guard §4.3）。D（寝かせ直す）は、進められる形（A）があるので §4.5 の寝かせ直しの条件に当たらず、engine 全体の合計が無制限のまま残る（原則 3・原則 1）。
    - **Q2=A（前提のスライス `audit-failed-terminal` の範囲）**: 逸脱一覧の D-170 の行の経路全体（`run_audited_inner` の `AuditDrive::Failed` の腕を通るすべての失敗。sink の `Pending` の待ちの cancel・deadline・再送上限、sink の `Failed`・不正 ack、§11 の監査の予算の超過）にする。経路ごとの扱い（Terminal の outcome、配送がまた `Pending`・`Failed` になったとき、外からの確かめ方、B2-AT-05 の期待値の変え方）は、そのスライスの設計で判断の候補にする。理由: §10.1 は permanent sink error・protocol error・audit budget 超過についても「emergency slotへ`Terminal(AuditFailure)`をappendし」「Terminalがjournalへappendされた後でのみ`AuditFailed`を返す」と定めていて、backpressure の待ちだけを特別に扱っていない。直す場所は main で 1 か所（`AuditDrive::Failed` の腕）で、4 つの作成箇所の失敗はすべてそこへ集まる。範囲を backpressure の待ちだけにすると（B）、同じ腕から出る `AuditFailed` に Terminal のあるものと無いものが混ざる状態を新しく作り、host が「`AuditFailed` なら Terminal が journal にある」と読めないまま残る（原則 7、優先順位の表「構造化された停止・失敗」）。分岐が増える分だけ確かめる組み合わせも増える（原則 9）。A は触る仕組みが監査の失敗の経路 1 つのまま（手順書 §14.1、原則 8）で、sink がすでに `Failed` のときに append してから配送を試みる形は Started の ack の失敗（`src/embedding.rs:2667-2697`、main `355e18e`）に先例がある。PR #674 の Q1 で C（範囲を経路全体に広げる）を採らなかった理由（spec に無い判断を設計の前に範囲として確定させる）には、経路ごとの扱いを設計の判断の候補に残すので当たらない。採らなかった案: B（backpressure の待ちだけ）は、マニフェストには反しないが、上のとおり同じ腕の中で経路によって Terminal の有無が分かれ、§10.1 の残りを直すスライスがもう 1 本要り、同じ箇所を 2 回触ることになる。
    - **`audit-failed-terminal` の設計で守ること**（判断役の Q2=A に付いた条件）: (i) 先例の 2 か所（`:2667-2697`・`:2808-2838`）で main で確かめたのは「`append_terminal` してから `AuditFailed` を返す」ことまでで、`AuditDrive::Failed` の腕で同じ予約 slot が使えるか（予約が残っているか、§11 の予算の超過のあとでも append できるか）は確かめていない。設計役がコードで確かめてから、「設計時点の事実」に場所と main の commit を書く。(ii) B2-AT-05（`tests/audit_queue_bytes.rs:426-463`）は sink に配送された envelope に Terminal が無いことを固定しているので、期待値を変えるかどうかを判断の候補に出す。(iii) `audit-failed-terminal` は `lineage` を持つので、前提の見直しでさらに分けることはできない（loop-guard §4.3）。設計で 1 スライスの大きさ（手順書 §14.1）を超えると分かったら、設計の段階で分割案を出す。
  - `ready` にするときに確かめ直すこと: 前提のスライスが `done` になってから、このスライスを `ready` にする設計 PR を出す。その PR では次の 3 つを main で確かめ直して、「設計時点の事実」（[ドキュメント運用ガイド](documentation-guide.md)「ready の条件」の 6）に書く。(1) 実装範囲の「待ちの backstop」にある「`AuditFailed` の通常の経路」が、前提のスライスの後の経路を指していること。(2) EQL-AT-02 の「Terminal が journal に append されている」を、前提のスライスが決めた外からの確かめ方で確かめられること。(3) EQL-AT-04 の「既存のテストが無改変で緑」が、前提のスライスで期待値が変わりうる B2-AT-05 と AVT-AT-08 の `host-call-fail`（`avt_at_08_fail_closed_matches_tree`）と両立すること。前提のスライスの後の main を基準にし、両立しなければどちらを変えるかを判断の候補にする。
  - 想定の変更規模・触る trust boundary と脅威: このスライスの分（上の項）は変えない。前提のスライスの見積もりは `slices.toml` のコメントに書いた。

#### audit-yield-emission-engine-poll の設計（sink を持つ handle の経路が無いため todo のまま）

> 状態: **未設計のまま `todo`**。設計の回（[開発ループ手順書](loop-runbook.md) §6.2 の 6、2026-12-05）で、このスライスの前提（sink を持つ scheduler の handle の経路）が main に無いことを確かめた。`ready` にせず、前提を作るスライス `audit-handle-path-sink`（`todo`、未設計）を足して `depends_on` に入れた（設計 PR #688 の判断の候補 Q1。判断役が選択（PR #688）Q1=A で確定した。下の決定記録）。この小節は設計の回の記録で、実装範囲・受入基準は前提のスライスが done になった後の設計で書く。

設計時点（main `a25847e`）の事実（`src/` を `AdmissionQueued`・`SchedulerPreempted`・`HostPaused`・`audit_yield_reason`・`admit`・`SchedulerShared`・`audit` の語で grep して確かめた）:

- 3 つの事由は scheduler の `crate::engine::ExecutionHandle`（`src/engine.rs`）だけで生じる。`AdmissionQueued` は `Engine::create_execution`・`start` が queue の slot を得たときの初期状態と、`poll` の step 3（昇格の待ち）。`SchedulerPreempted` は `poll` の step 5（run-turn の先頭でない handle）で、`ExecutionState` を変えずに `PollResult::Yielded` の reason としてだけ返す（同じ handle を何度 poll しても毎回返る）。`HostPaused` は `ExecutionHandle::pause`（`ExecutionState::Paused`）に当たり、公開 `YieldReason` には無い（§8）。
- scheduler の `Engine` は sink を持たない（逸脱一覧の B-1 の行、[実行予算・協調実行仕様](execution-control.md) の逸脱一覧の `PollResult::Terminal` の行）。`src/engine.rs` に journal も `AuditDelivery` も無く、handle の経路は `ExecutionStarted`・`Terminal`・host-call triple・`BudgetCharged`・slice fuel の `Yielded`/`Resumed` のどれも出さない。この経路に 3 つの事由の `Yielded`/`Resumed` だけを足しても、§8 規則1・9・10（Started が sequence 0、Terminal が 1 件で最後）を満たす event 列にならない。
- sink を持つのは embedding の `Engine`（facade、`src/embedding.rs`）だけで、その入口は run 系（`run`・`run_for_repl`・`run_audited`）である。facade には admission（`SchedulerShared`・`admit`）も run-turn も pause の入口も無い（fix-audit-sink-reentrancy-guard の小節の事実と同じ）。そのため 3 つの事由は監査付きの経路では起こりえず、`src/eval.rs` の `audit_yield_reason_from` は `run_slice` の outcome（slice fuel・host call の pending・明示 yield・queue 上限）だけを写し、`audit_yield_reason_for_pause` は `#[allow(dead_code)]` のままである。
- 逸脱一覧の A-1 の行（3 つの事由と `HostCallPending` の yield は engine-poll 経路でのみ生じる）のうち `HostCallPending` は、facade の `run_audited_driver` が cooperative host function の `YieldedHostCall` を受けたとき `run_slice` が `Yielded(HostCallPending)` を積む（`src/eval.rs` の `run_slice` → `audit_yield_reason_from`）ので、監査付きの経路でも出る。行のこの部分は handle の経路のことと読む（行は変えない。整合点検の材料として設計 PR の本文に書く）。

前提の確かめ: このスライスの実装範囲（3 つの事由の `Yielded`/`Resumed` を出す）は、handle の経路が監査付きになっていることを前提にする。その前提は E10 統合（[組み込みAPI仕様](embedding-api.md) の 2 つの `Engine` を 1 つにし、`ExecutionHandle` を sink を持つ engine から作る形。audit-queue-engine-limit の小節の事実と同じ）の監査の部分で、`slices.toml` にスライスが無い。前提を作る仕事は、sink の置き場所（公開 API）・handle の経路の Started と Terminal・既存の event（host-call triple・`BudgetCharged`・slice fuel と host call の pending の yield）の配送・drop と cancel の監査（逸脱一覧の D-113 の行、[実行予算・協調実行仕様](execution-control.md) §9.1 の orphan-audit queue）を含み、このスライスの「yield の emission 1 つ」より大きく、公開 API の判断を含む。そこで前提を別のスライス `audit-handle-path-sink` に分け、このスライスはその後に設計する（Q1=A の案）。前提を分けないと、`depends_on`（`B-1`、done）が満たされたままなので、次の設計の回もこのスライスが選ばれて同じ結論になる。

前提のスライスの後に、このスライスの設計で決めること（今は決めない。前提のスライスの形で答えが変わるため）:

- `AdmissionQueued` の `Yielded` と `ExecutionStarted` の順。§8 規則1・2 は Started を sequence 0 に置き、script の文より前に ack させる。queue の slot から始まる handle は、`begin_execution`（Link）の前に `Yielded(AdmissionQueued)` の状態にあるので、Started を handle を作った時点に置くか、昇格の後に置くか（後なら queue の待ちは監査に出ない）。
- `SchedulerPreempted` の数え方。非 head の poll は状態を変えずに毎回この reason を返すので、poll ごとに `Yielded`/`Resumed` の対を出すと event の数が host の poll の回数で決まり、§11 の `max_events` に届きうる。状態が変わったとき（head から外れたとき）の 1 回にするか。
- `HostPaused` の入れ子。pause は `Yielded`（slice fuel など）の状態から入るので、§8 の `Yielded { reason: HostPaused }` を既存の yield の中に入れ子にするか（B-1 の backpressure の入れ子と同じ形か）、置き換えるか。
- tree と VM。handle の経路の VM の扱いは前提のスライスで決まる（[開発ループ手順書](loop-runbook.md) §14.1 の「tree と VM を同じスライスに入れる」）。

- **範囲外（この設計の回）**: 逸脱一覧の A-1 の行・B-1 の行と、未実装範囲の scheduler の再入検出の行は変えない。前提のスライスの設計（sink の置き場所・event の配送・drop の監査）もこの PR では行わない。
- **触る trust boundary と脅威（見込み）**: B5（audit sink）。[脅威モデル](threat-model.md) TM-011（event の drop・reorder で host call を監査から隠す）に対し、既存の受入試験 TM-AT-11（sequence に欠番・重複が無く、Started・Terminal が各 1）を handle の経路にも当てることになる。受入基準は前提のスライスの後の設計で書く。
- **想定の変更規模（見込み）**: このスライスは、前提のスライスの後で `src/engine.rs` の poll の step 3・5 と pause・resume に event を積む点を足す形で、`src/` 約 80〜200 行、触る仕組みは yield の emission 1 つ、受入基準 5 以内の見込み。前提のスライス `audit-handle-path-sink` は sink の置き場所と handle の経路の監査の駆動 1 つで、公開 API を含むため、その設計で §14.1 に収まるかを見て分ける（見込みは `slices.toml` のエントリの直前のコメント）。
- **決定記録**（判断役が選択（PR #688）。Q1=A）:
  - **Q1=A（前提の handle の経路の監査が無いこのスライスをどう扱うか）**: このスライスは `todo` のままにし、前提のスライス `audit-handle-path-sink`（`todo`、未設計）を足して `depends_on` に入れる。`order` は 85 のまま（付け直しの指示は無し）。理由: 3 つの事由は `src/engine.rs` の `ExecutionHandle` の経路だけで生じ（poll の step 3・step 5、pause）、同ファイルは journal も配送も持たない。`src/embedding.rs` にはこれらの事由も admission・run-turn・pause の入口も無い（上の事実。逸脱一覧の A-1 の行・B-1 の行、未実装範囲の scheduler の再入検出の行も同じ内容）。この状態で `Yielded`/`Resumed` だけを handle の経路に足すと §8 の Started・Terminal を欠いた event 列になり、[マニフェスト](manifesto.md) 原則 7（どのように終了したかを構造化して記録する）を満たさないので、今 `ready` にしない。そのうえで A は、(1) 前提の仕事（sink の置き場所という公開 API の判断を含む、handle の経路の監査の駆動）に持ち主のあるスライスを作り、未解決事項を記録として残す（原則 9）、(2) yield の emission と handle の経路の監査の駆動を別の仕組みとして分け、[開発ループ手順書](loop-runbook.md) §14.1 の「触る仕組みは 1 つまで」と原則 8 に沿う、(3) `depends_on` が満たされたままで次の設計の回も同じスライスが選ばれて空振りする状態を消す（同 §6.2 の 6）。先例 audit-queue-engine-limit の PR #670 Q1=A（E10 にスライスが無いことを理由に含めて進められる形を選んだ）とも一貫し、今回は E10 の監査の部分に初めてスライスを置く。この選択は文書だけの変更で、言語の挙動・公開 API・既存のスライスの目標を変えず、sink の置き場所も決めない（公開 API の判断は前提のスライスの設計で判断の候補として出す）。採らなかった案: B（このスライスの範囲を handle の経路の監査全体に広げて設計する）は、範囲が sink の置き場所（公開 API）・Started/Terminal・既存の event の配送・drop と cancel の監査・3 つの事由に広がり、仕組みが複数で §14.1 に収まらない見込み（前提だけで `src/` 400〜900 行の見積もり）。マニフェストに反するとまでは言えないが、原則 8 と「小さく監査可能な中核」の側から A に劣り、結局設計で分けることになる。C（スライスを足さず記録だけする）は、変更は最小だが前提の仕事に持ち主が無いまま残り、`depends_on = ["B-1"]` が満たされたままなので設計の枠が同じ結論の空振りに使われ続ける。未実装の監査範囲（handle の経路の yield）が解消の道筋なしに残る点で原則 7・原則 9 の側から A に劣る。

#### audit-fs-builtin-scope 実装スライス（filesystem builtin の 14 個すべてで host-call triple を出す）

> 状態: **未実装**（設計のみ）。逸脱一覧の「host-call triple を emission するのは fs builtin のうち読み書きの payload byte が明確な 4 つ … だけ」（R-1a）の行を解消する。R-1 小節の「逸脱」の「fs builtin 全体の監査範囲」と、R-1b 小節の同じ延期の項の延期先である。§8 規則3（host request は lifecycle 3 event）・規則4（deny でも Started/Finished）と §7.2 の event schema を、filesystem builtin の残り 10 個（`path_exists` / `mkdir` / `remove` / `remove_dir` / `remove_tree` / `rename` / `list_dir` / `file_size` / `is_file` / `is_dir`）に当てる。判断の候補 Q1〜Q4 は判断役が選択（PR #684）Q1=A・Q2=A・Q3=A・Q4=A で確定した（下の決定記録）。

設計時点（main `015148a`）の事実:

- filesystem builtin は `is_filesystem_builtin`（`src/builtin_core.rs`）の 14 個で、tree（`src/builtin.rs` の `apply_pure_core_builtin`）と VM（`src/vm.rs` の `exec_builtin`）は同じ位置で次を行う。14 個すべてを capability 判定の前に host call として課金し（fix-fs-builtin-host-call-charge）、`dispatch_fs` → `dispatch_filesystem_capability` で実行する。そのうち `emits_host_call_triple` が真の 4 個（`read_file` / `read_lines` / `write_file` / `append_file`）だけ、§7.3 の host call 開始前の flush（`flush_charges_before_host_call`）と、共有関数 `fs_host_call_triple` → `host_call_triple_with_bodies` による triple の積み込みを行う。tree と VM の述語・関数は同じもので、VM 専用の写しは無い（audit-vm-triple-a）。
- `dispatch_fs` は `FsDispatch { outcome, label }` を返す。`label` は 1 つだけで、`fs_route` が通った時点で canonical resource label（`@<mount>/<component>/...`）を入れ、Upsert の Create 不足・`rename` の移動先の `Delete` 不足・`list_dir` の `Metadata` 不足の Deny では `None` に戻す。`rename` は移動元と移動先の 2 回 `fs_route` を呼ぶので、Allow のときの `label` は移動先の label で上書きされている（移動元の label は残らない）。
- triple の分類（`host_call_triple_with_bodies`）は `result` の error kind で決める: `Ok` は Allow / `Success`、`ErrorKind::Host` は Allow / `HostError`、`ErrorKind::Argument` は Deny / `Denied`（rule `invalid-path`）、それ以外の kind はすべて Deny / `Denied`（rule `deny-by-default`）。`effect_status` は `is_write`（`write_file` / `append_file`）なら `Success` で `Committed`・`HostError` で `Unknown`、それ以外は `None`。
- route と adapter の呼び出しが済んだ後で `Host` 以外の error になる経路がある: `read_lines` と `list_dir` の `check_collection_size`（`ErrorKind::CollectionLimit`）、`file_size` の `checked_file_size_to_i64`（`ErrorKind::IntOverflow`）。今の分類では、このうち triple を出す `read_lines` の collection limit は、adapter が読んだ後なのに Deny / `Denied` / rule `deny-by-default` として記録される。
- request の `arguments` は「第 1 引数は常に path」として 1 要素目を `Omitted { class: Path }`、`is_write` なら 2 要素目を Body にする。response body の `original_bytes` と allow-list Reveal の値（`response_original_bytes`・`host_call_body_values`）は `read_file`・`read_lines` だけを扱い、他は 0・Reveal なし。`host_call_response_bytes`（event の `response_bytes` と課金）は `list_dir` の成功で名前の byte 長の合計を返す。
- `tests/fs_builtin_host_call_charge.rs` の `fhc_at_05_no_triple_for_the_ten_and_read_file_unchanged` が「10 個は triple を出さない」ことを固定している（[実行予算・協調実行仕様](execution-control.md) の FHC-AT-05）。`tests/vm_parity.rs` の監査の軸（`audit_cases`）の fs のケースは `read_file` / `write_file` を使うものだけで、既知の差分一覧（`KNOWN_DIFFS`）は 0 件。
- 対象の 14 個は、`is_filesystem_builtin` の `matches!` の名前の列と、`dispatch_filesystem_capability` の `match name` の腕を突き合わせて数えた（両者は同じ 14 個で、残りの腕は到達しない `filesystem_denied`）。filesystem に触れる経路のうち builtin でないもの（import resolver によるモジュールの読み込み）は、この探し方では拾わない（範囲外に書く）。

- **実装範囲**（tree と VM は共有関数を通るので、同じ変更が両方に効く）:
  - triple を出す builtin を filesystem builtin の 14 個すべてにする（`emits_host_call_triple` を `is_filesystem_builtin` と同じ集合にする）。これに伴い、§7.3 の host call 開始前の flush も 14 個すべての前で行う。operation_id の発番（`alloc_host_call_operation_id`）・buffer への積み込み・drain 時の容量チェック（A-1 の §11 の代用）・`host_effects_may_remain` の flag は、今の 4 個と同じ経路をそのまま通す。
  - `effect_status` の向き（Q4=A。判断役が選択（PR #684））: 外部の状態を変える builtin（`write_file` / `append_file` / `mkdir` / `remove` / `remove_dir` / `remove_tree` / `rename`）は `Success` で `Committed`、`HostError` で `Unknown`。読むだけの builtin（`read_file` / `read_lines` / `list_dir` / `file_size` / `is_file` / `is_dir` / `path_exists`）は常に `None`。Deny は常に `None`（§8 規則4）。
  - decision の決め方（Q3=A。判断役が選択（PR #684））: decision を error kind でなく `FsDispatch` の label の有無で決める。label がある（`fs_route` が通り、追加の operation 検査でも Deny に戻していない）なら Allow、無ければ Deny。Allow のときの outcome は `Ok` なら `Success`、`Err` なら kind によらず `HostError` とし、`error_code` はその error の kind の文字列（例: `collection_limit`。`ErrorKind::as_str`）にする。Deny の rule は今のとおり（`Argument` は `invalid-path`、それ以外は `deny-by-default`）。これは 14 個すべてに効き、`read_lines` の collection limit も Allow / `HostError` になる。
  - `rename` の resource: R-1 小節の「逸脱」に書いた合意（PR #238）のとおり、resource の path を `source_path` / `destination_path` の 2 field にする（`path` field は置かない）。Allow では 2 つとも canonical label の `HmacSha256`、Deny では（移動元の route だけ通った場合も含め）2 つとも `Omitted { class: Path }`。そのために `FsDispatch` に移動先の label を運ぶ field を足し（`rename` の Allow でだけ `Some`。移動元は今の `label`）、`rename` の Deny では両方を `None` に戻す。`original_bytes` は Q1=A（判断役が選択（PR #684））のとおり、単一 path の規則を field ごとに当てる（Allow はそれぞれの label の §9.2 encoding の長さ、Deny はそれぞれの requested path の §9.2 encoding の長さ、path が文字列でなければ 0）。
  - request の payload: `arguments` は引数の並びどおり、path の引数を `Omitted { class: Path }`、`write_file` / `append_file` の第 2 引数を Body に畳む（`rename` は Path が 2 要素、他の 9 個は Path が 1 要素）。外側の `original_bytes` は今と同じく子をすべて `Revealed` とした subtree の encode 長。request の `body` は書き込み内容を持たない 12 個で今の `read_file` と同じ `Omitted { class: Body, original_bytes: 0 }`。`function`・resource の `capability`（`filesystem`）・`action`・`rule_id` は今と同じ Identifier。
  - response の payload（Q2=A。判断役が選択（PR #684））: `list_dir` の成功は `read_lines` と同じく、名前の並びを各要素 `Revealed { class: Body }` とした `Sequence` を response body の値とし、その encode 長を `original_bytes` にする。`file_size` / `is_file` / `is_dir` / `path_exists` の成功は、返す `Int` / `Bool` の `AuditScalar` を response body の値とし、その encode 長を `original_bytes` にする。どちらも既定 policy では `Omitted { class: Body }` で、allow-list（`AuditFieldKey { operation: <builtin 名>, direction: Response, field: "body" }`）と `max_revealed_body_bytes` を満たすときだけ `Revealed`（R-1b と同じ `fold_body_field`）。外部の状態を変える 5 個（`mkdir` / `remove` / `remove_dir` / `remove_tree` / `rename`）の戻り値 `true` は host の応答の内容ではないので、`write_file` と同じく `original_bytes` 0・Reveal なし。event の `response_bytes` は今の `host_call_response_bytes` のまま（`list_dir` は名前の byte 長の合計、他の 9 個は 0）。
  - テスト: `fhc_at_05_no_triple_for_the_ten_and_read_file_unchanged` の「triple は read_file の 1 組だけ」の期待を、11 組（10 個 + `read_file`）に直す（テスト名も合わせて直してよい。[実行予算・協調実行仕様](execution-control.md) の fix-fs-builtin-host-call-charge 小節は書き換えない。PR 本文に挙げる）。課金（`BudgetCharged` の `HostCalls` 11）の期待は変えない。
- **範囲外**:
  - fs 以外の host call（stdout・stdin・clock・env・exit・登録 host function・import resolver）の triple。逸脱一覧の「fs 以外の host call …」の行の `audit-host-boundary-scope`。import resolver による source の読み込みは filesystem を読むが builtin ではなく、上の探し方（`is_filesystem_builtin` と `dispatch_filesystem_capability` の突き合わせ）では拾わないので、そのスライスで扱う。
  - §8 規則5/6 の timing と §11 の host call 開始前の atomic reserve（逸脱一覧の A-1 の 2 行）。10 個も今の 4 個と同じ deferred drain で積み、外部効果は `dispatch_fs` の中で同期に完結する。
  - host call の課金（回数・request/response の byte・path の byte）。fix-fs-builtin-host-call-charge のまま変えない。
  - 認可そのもの（`fs_route`・operation の検査・error の種類と順序）。label を運ぶ field を足すだけで、script から見える結果は変えない。
  - redaction policy の規則（§9.1 の class・mode・`fold_audit_field`・`fold_body_field`）。新しい payload は今の畳み関数を通すだけにする。
  - `remove_tree` の削除対象数と partial effect の監査（[次期意味論・実装決定](semantic-decisions.md) §17.6.3・§17.6.7）。このスライスの triple は `remove_tree` の response を `original_bytes` 0・Reveal なしとするので、削除した entry の数は残らない。同仕様の逸脱一覧の「`remove_tree` の監査に削除対象数と partial effect が残らない」の行で、後続の `audit-remove-tree-count`（審査の引き継ぎ、PR #684）。
  - `remove_tree` の walk と予算・キャンセルの点（同 §17.6.1・§17.6.3。今は `fs::remove_dir_all` の 1 回の呼び出し）。同仕様の逸脱一覧の「`remove_tree` は walk せず …」の行で、後続の `fix-remove-tree-walk-budget`（審査の引き継ぎ、PR #684）。このスライスは削除の仕方を変えない。
  - `path_exists` / `is_file` / `is_dir` の adapter の失敗の写像（[Capability Model仕様](capability-model.md) §4・§8.3 契約3、[ロードマップ](roadmap.md) REV-022）。3 個が共有する `fs_metadata_kind`（`src/builtin_core.rs`）は route が通った後の adapter の `metadata` の失敗を、not-found 以外（`AdapterError::Host` の I/O 失敗・`SecureResolutionUnsupported`、のちの `Control`）も含めてすべて `Ok(None)`（戻り値 `false`）に畳む。このスライスは認可と script から見える結果を変えないので、この畳み込みも変えない。そのため実装後の監査では、この 3 個の adapter の失敗は上の「decision の決め方」の「`Ok` なら `Success`」のとおり **Allow / `Success` / `effect_status = None` / response body の値 `false`**（既定 policy では `Omitted { class: Body }`、`original_bytes` は `false` の scalar の encode 長）として残り、`HostError` にはならない（AFS-AT-03 の読むだけの builtin の host error は `file_size` だけを使う）。同仕様の逸脱一覧の「`path_exists` / `is_file` / `is_dir` が adapter の `metadata` の失敗をすべて `false` に畳む」の行で、後続の `fix-fs-metadata-host-error`（審査の引き継ぎ、PR #684）。そのスライスで失敗が `host` error になれば、上の「decision の決め方」により triple は Allow / `HostError` になる（このスライスの triple の組み立ては変えずに済む）。
  - `list_dir` が件数・byte の上限を見る前に全 entry を溜めること（[Capability Model仕様](capability-model.md) §4・§8.3 の `max_entries` と `check_control` / `reserve`）。`dispatch_filesystem_capability` の `"list_dir"`（`src/builtin_core.rs`）は adapter の `list` を `max_entries` 無しで呼び、OS の adapter（`os_secure::list`）は全 entry と entry ごとの `symlink_metadata` を溜めてから返し、`check_collection_size` と response bytes の課金はその後になる。このスライスが足す `list_dir` の response body の計測は件数の検査を通った後の名前の並びに対して行うので、溜める量も止まる位置も変えない。同仕様の逸脱一覧の「`list_dir` が件数・byte の上限を見る前に directory の全 entry を溜める」の行で、後続の `fix-list-dir-bounded-entries`（審査の引き継ぎ、PR #684）。
- **観測される変化**（tree と VM で同じ）:
  - 監査付きの実行で、10 個の呼び出し 1 回ごとに triple（3 event）が増え、その前に `BudgetCharged` の flush が入りうる。event 数・sequence・audit drain queue の byte・監査の予算（`max_events` など）の消費が増え、後続の host call の operation_id がずれる。
  - `mkdir` / `remove` / `remove_dir` / `remove_tree` / `rename` を Allow で呼んだ実行の Terminal の `host_effects_may_remain` が `true` になる。
  - `read_lines` が collection limit で止まったときの triple が Deny / `Denied` / `deny-by-default` から Allow / `HostError` / `error_code = collection_limit`（kind の文字列）に変わる（Q3=A）。
  - script の値・error・出力・fuel・heap・budget のカウンタは変わらない（監査の有無で fs の結果が変わらないことは `tests/audit_hostcall.rs` の `sink_presence_does_not_change_observable_fs_result` が固定している）。`language_revision`・`fuel_accounting_revision`・`heap_accounting_revision` は変えない。audit schema（§7.2 の型）は変えない。
- **受入基準**:
  - **AFS-AT-01（10 個の Allow の triple）**: 読み書きと `Metadata`・`List`・`Delete`・`RecursiveDelete`・`Create` を grant した root で 10 個をそれぞれ 1 回呼ぶ監査付きの実行で、呼び出しごとに `HostCallStarted` → `CapabilityDecision` → `HostCallFinished` が 1 組ずつ、同じ operation_id・call_id で並び、operation_id は 0 から単調に振られる。各 `HostCallStarted` の直前までに、それより前の消費の `BudgetCharged` が出ている（§7.3）。decision は Allow・rule `mount-granted`、resource の path は `HmacSha256`（`rename` は `source_path` と `destination_path` の 2 field で、異なる label なので異なる digest）、`effect_status` は上の向きのとおり、`response_bytes` は `list_dir` が名前の byte 長の合計・他は 0、`request_bytes` は 0。`fhc_at_05` を直したテストで、10 個 + `read_file` の 11 組と `HostCalls` 11 を確かめる。確かめ方: `tests/audit_hostcall.rs` に足すテスト（tree と VM の両方）と、直した `tests/fs_builtin_host_call_charge.rs`。
  - **AFS-AT-02（Deny と raw の非露出）**: 10 個について、filesystem 未 grant・operation 未 grant・path の lexical error のそれぞれで Deny / `Denied` / `effect_status = None`、Path の field が `Omitted { class: Path }` になる。`rename` で移動元の route だけ通り移動先が拒否される場合と、移動先の `Delete` が無い場合、`list_dir` で `Metadata` が無い場合も、resource の path の field（`rename` は 2 つとも）が `Omitted` になる。どの場合も、encode した envelope の byte 列に requested path も canonical label も現れない。存在する path と存在しない path の拒否で、triple の decision・rule・outcome・`error_code` が同じになる。確かめ方: `tests/audit_hostcall.rs` に足すテスト（tree と VM の両方）。
  - **AFS-AT-03（失敗の分類と外部効果の flag）**: adapter が失敗する `mkdir`（既にある path）・`remove_dir`（空でない directory）・`remove`（無い file）で Allow / `HostError` / `error_code = host` / `effect_status = Unknown` になり、その実行の Terminal の `host_effects_may_remain` が `true`。読むだけの builtin の host error（無い file の `file_size`）は `effect_status = None`。`max_collection_elements` を下げた実行で、`list_dir` と `read_lines` の collection limit が Allow / `HostError` / `error_code` が `ErrorKind::CollectionLimit` の文字列 / `effect_status = None` になる。Deny だけの実行の Terminal は `host_effects_may_remain = false` のまま。確かめ方: `tests/audit_hostcall.rs` に足すテスト（tree と VM の両方）。
  - **AFS-AT-04（payload の形と `original_bytes`）**: `arguments` が `Revealed { class: Public, Sequence }` で、`rename` は `Omitted { class: Path }` の 2 要素、他の 9 個は 1 要素、各要素の `original_bytes` がその引数の §9.2 encoding の長さ。`rename` の `source_path` / `destination_path` の `original_bytes` が Allow ではそれぞれの label、Deny ではそれぞれの requested path の encoding の長さ。response body の `original_bytes` が `list_dir` では名前の並びの `Sequence`、`file_size` / `is_file` / `is_dir` / `path_exists` では返した値の scalar の encode 長、外部の状態を変える 5 個では 0。既定 policy では response body は `Omitted`。テスト用 shim（`audit_redaction_policy_for_test`）で `list_dir` と `is_file` の response body を allow-list に入れ上限を十分にとると `Revealed` になり、上限を `original_bytes` より 1 小さくすると `Omitted` になる。確かめ方: `src/builtin_core.rs` の `host_call_triple_tests` に足す単体テストと、`tests/audit_redaction.rs` に足すテスト。
  - **AFS-AT-05（tree と VM の差分テスト）**: `tests/vm_parity.rs` の監査の軸（`audit_cases`）に、10 個を Allow で呼ぶケース、Deny（未 grant と operation 未 grant）のケース、host error のケース、`rename` / `list_dir` を含み sink が途中で `Pending` を返すケースを足し、tree と VM の envelope の列が一致して既知の差分一覧（`KNOWN_DIFFS`）が増えない。既存の監査の軸のケースと、`tests/audit_hostcall.rs`・`tests/audit_redaction.rs`・`tests/audit_queue_bytes.rs` の既存のテスト（`fhc_at_05` を除く）が変更なしで通る。確かめ方: `tests/vm_parity.rs`。
- **触る trust boundary と脅威**: B5（audit sink。情報流出境界）。TM-011（host call を監査から隠す）は、capability 判定を通る fs の操作が監査に 1 件も残らなかった 10 個を triple で残す変更で、受入は AFS-AT-01・AFS-AT-05 と既存の TM-AT-11（§11 の Phase 6）。TM-010（audit event への path・result の漏れ）は、新しい payload を既存の `fold_audit_field`・`fold_body_field` に通し、Deny では label を渡さないことで防ぎ、受入は AFS-AT-02・AFS-AT-04 と既存の TM-AT-10。TM-004（存在の oracle）は、拒否が adapter の呼び出しの前に同じ形で起き、監査でも存在する path と存在しない path で同じ triple になることを AFS-AT-02 で確かめる（`path_exists` などの結果は既定 policy で `Omitted`）。B2（capability dispatcher）は、認可の判定を変えず label を運ぶ field を足すだけなので、既存の CAP-AT・TM-AT-04 のまま。
- **done PR で行う逸脱一覧の更新**: 逸脱一覧の「host-call triple を emission するのは fs builtin のうち読み書きの payload byte が明確な 4 つ … だけ」（R-1a）の行を削除する。「fs 以外の host call（…）は host-call triple を出さない」の行の「triple を出すのは上の行の fs 4 builtin だけ」を「triple を出すのは filesystem builtin の 14 個だけ」に直す。R-1a の行を消しても、`remove_tree` の削除対象数・partial effect の監査と、walk・予算・キャンセルの点の取り残しは [次期意味論・実装決定](semantic-decisions.md) の逸脱一覧の 2 行（`audit-remove-tree-count`・`fix-remove-tree-walk-budget` が解消）に残るので、その 2 行は消さない。`path_exists` / `is_file` / `is_dir` の失敗の畳み込みの行は [Capability Model仕様](capability-model.md) の逸脱一覧にあり（`fix-fs-metadata-host-error` が解消）。`list_dir` が上限を見る前に全 entry を溜める行も同じ逸脱一覧にあり（`fix-list-dir-bounded-entries` が解消）、どちらもこのスライスの done では触らない。実装の中で、上の範囲外のほかに目標と食い違う点が見つかれば行を足す。
- **決定記録（判断役が選択（PR #684）。Q1=A・Q2=A・Q3=A・Q4=A）**: 設計役が設計 PR #684 に出した判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/684#issuecomment-7432699334 、決定 https://github.com/kamonabe1927/Tsumugi/pull/684#issuecomment-7432798785 。
  - **Q1（`rename` の `source_path` / `destination_path` の `original_bytes` を何の長さにするか）= A**: 判断役が選択（PR #684）。単一 path の今の規則を field ごとに当てる（Allow はそれぞれの label、Deny はそれぞれの requested path の §9.2 encoding の長さ、文字列でなければ 0。上の実装範囲の「`rename` の resource」）。理由: §9.1（`original_bytes` は「redaction前のcanonical subtree payload長」、path の HMAC の入力は label の §9.2 の encoding）と audit-strict-cbor-c3 小節の Q3a=A（kamonabe の選択。対象に Path を含む）。Allow の HMAC の入力と `original_bytes` が同じ量を指し、Path の field の規則が 1 つで済む（原則 5・原則 8）。PR #238 の記録の原文（1 周目のレビュー、2026-10-21）では「それぞれの requested path の UTF-8 byte 長」は「拒否のとき」の項にあり、Allow の量は定めていない。R-1 小節の「逸脱」の一文はそれを縮めた引き継ぎで、A は同じ小節の単一 path の規則とも合う。Deny で requested path の長さを使う点は合意のままで、変わるのは c3 による「UTF-8 byte 長 → §9.2 encoding の長さ」だけである。採らなかった案: B（Allow でも Deny でも requested path の UTF-8 byte 長）は、マニフェストには反しないが、同じ Path の field で `rename` だけ `original_bytes` が HMAC の入力の長さと食い違い、§9.1 の定義から外れる新しい逸脱になる。「UTF-8 byte 長」は c3 で改めた代用規則でもある。
  - **Q2（`list_dir` と `file_size` / `is_file` / `is_dir` / `path_exists` の成功の response body をどう組むか）= A**: 判断役が選択（PR #684）。`list_dir` は名前の並びの `Sequence`（各要素 Body）、metadata 系は返した `Int` / `Bool` の scalar を response body の値とし、`original_bytes` はその encode 長、既定 policy では `Omitted { class: Body }`、allow-list と上限を満たすときだけ `Revealed`。状態を変える 5 個は `write_file` と同じく 0・Reveal なし（上の実装範囲の「response の payload」）。理由: §9.1 の表（Body の例「host args/result」、既定は omit して型・byte 数だけ）と「Body を Reveal できるのは policy の allow-list で明示し `max_revealed_body_bytes > 0` の場合だけ」、原則 7（どの外部操作を行ったかを構造化して記録し、redaction と記録範囲をホストが制御する）。host が返した量が `original_bytes` に残り、既定では中身を出さず、開示は host の明示だけなので、監査性と redaction の両方を満たす。既存の `fold_body_field` を通すだけで畳み規則を足さない（原則 8）。拒否は adapter の呼び出しの前に起きるので、結果の長さが載るのは Allow のときだけである（TM-004 は AFS-AT-02 で確かめる）。採らなかった案: B（10 個すべて `original_bytes` 0・Reveal なし）は、host が返した量が監査に現れず、§9.1 の `original_bytes` の定義から外れる新しい逸脱を作るので、マニフェストに反しうる（原則 7）。C（`list_dir` の名前を Path class の要素にする）は、canonical label でない entry 名を HMAC することになり、§9.1 の「path は provider が認可に使った canonical resource label へ HMAC-SHA-256 を適用する」と合わず、Path class の HMAC の意味が 2 つになる。
  - **Q3（route と adapter の呼び出しの後で `Host` 以外の error になる経路の分類）= A**: 判断役が選択（PR #684）。decision を error kind でなく `FsDispatch` の label の有無で決め（label あり = Allow、なし = Deny）、Allow で `Err` なら kind によらず outcome `HostError`、`error_code` はその kind の文字列にする。14 個すべてに効き、`read_lines` の collection limit も Deny / `deny-by-default` から Allow / `HostError` / `collection_limit` に変わる（監査の記録の変更で、script から見える結果は変わらない。上の実装範囲の「decision の決め方」）。理由: §8 規則4（deny は effect `None`。認可が通り adapter を呼んだ呼び出しは deny ではない）、R-1 小節の Path の規則（Allow（Success/HostError 両方）で `HmacSha256`、Deny で `Omitted`）と `FsDispatch` の doc（label の有無は routing が通ったか、つまり decision で決まる）、§9.1（`error_code` は canonical error の kind の安定 `ErrorCode` 文字列）、原則 7・原則 5。`src/builtin_core.rs` の `read_lines` / `list_dir` は adapter が読んだ後に `check_collection_size` を、`file_size` は `metadata` の後に `checked_file_size_to_i64` を呼ぶので、今の分類はこれらを「実際には通った認可」を Deny と記録する。label を Deny で `None` に戻す箇所は Upsert の Create 不足・`rename` の移動先の `Delete` 不足・`list_dir` の `Metadata` 不足の 3 つで、`rename` の移動元だけ通って移動先の route が拒否される経路は今は label が残るが、この小節の実装範囲は `rename` の Deny で両方を `None` に戻し AFS-AT-02 で確かめるので、不変条件（label あり = Allow）は小節のとおり実装すれば成り立つ。`HostCallOutcome` に variant を足さず、`error_code` で host の失敗と区別できる（原則 8、audit schema は変えない）。採らなかった案: C（今の error kind の分類のまま 10 個へ広げる）は、認可が通り adapter を呼んだ操作を Deny と記録する誤りを `list_dir`・`file_size` へ広げるので、マニフェストに反しうる（原則 7）。B（10 個は A、`read_lines` だけ今のまま）は、同じ共有関数の中で `read_lines` だけ古い分類を残す分岐が要り、同じ種類の失敗が builtin によって Allow と Deny に分かれる（原則 5。逸脱の行と後続のスライスも増える）。
  - **Q4（状態を変える新しい 5 個の `effect_status`）= A**: 判断役が選択（PR #684）。`mkdir` / `remove` / `remove_dir` / `remove_tree` / `rename` も書く向きに入れ、`Success` で `Committed`、`HostError` で `Unknown`。読むだけの 7 個と Deny は `None`（上の実装範囲の「`effect_status` の向き」）。理由: §13 AUD-024（`effect_status` が `Committed` または `Unknown` の host call が 1 件でもあれば `host_effects_may_remain` は `true`。`Unknown` を含めるのは fail-closed の向きに合わせるため）、原則 7（どの外部操作を行いどう終わったかを Terminal から読める）、原則 6、優先順位の表「構造化された停止・失敗」。`remove_tree` や `rename` は途中で失敗しても外部の状態が変わりうるので、わからないものを `Unknown` と記録する。規則が「状態を変える builtin かどうか」の 1 つで済む（原則 8）。何も変わらない失敗（空でない `remove_dir` など）でも `Unknown` になり `host_effects_may_remain` が `true` になるが、`Unknown` の意味どおりで、安全な側の過大である。採らなかった案: B（`HostError` は `None`）は、部分的に残った外部効果を `None` と記録し `host_effects_may_remain` が `false` になりうるので、マニフェストに反しうる（原則 7・原則 6。AUD-024 の fail-closed の向きとも逆）。
- **想定の変更規模**: `src/builtin_core.rs`（`emits_host_call_triple` の集合・`FsDispatch` の移動先の label・`rename` の 2 つの label の運び方・`host_call_triple_with_bodies` の向き・decision の決め方・`arguments` と resource の組み立て・response body の値と `original_bytes`）に約 120〜220 行、`src/builtin.rs` と `src/vm.rs` は `FsDispatch` の新しい field を渡す数行ずつ。テストは約 300〜500 行（§14.1 の行数には数えない）。触る仕組みは fs の host-call triple の組み立て 1 つで、tree と VM が同じ共有関数を通る（§14.1 の「同じ変更を tree と VM に当てるものは 1 つと数える」）。受入基準は 5 項目。

#### audit-host-boundary-scope のスライス分割

> 状態: 設計のみ（本小節と次の小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。

`slices.toml` の `audit-host-boundary-scope`（冒頭の逸脱一覧の「fs 以外の host call（stdout の `print`、stdin の `input`、clock の `now`、`env`、`exit`、登録 host function、import resolver）は host-call triple を出さない」の行の延期先。loop:drift #342 の D-52 から）を、[開発ループ手順書](loop-runbook.md) §14.1 の大きさに収まるように 3 つに割る。割り方は判断役が選択（PR #686）Q1=A で確定した（下の「割り方の理由」と、次の小節の決定記録）。

設計時点（main `9e8e8da`）の事実:

- `print` / `input` / `env` / `now` / `exit` は、tree（`src/builtin.rs` の `apply_print`・`apply_env`・`apply_exit` と `builtin_io` の `"input"`・`"now"` の腕）と VM（`src/vm.rs` の `OpCode::Print` と `exec_builtin` の `"input"`・`"env"`・`"now"`・`"exit"` の腕）が、host call attempt の課金（`ChargeKind::HostCallAttempt`）の後で、共有関数 `resolve_print`・`resolve_input`・`resolve_env`・`resolve_now`・`resolve_exit`（`src/builtin_core.rs`）を呼ぶ。この 5 つの共有関数の呼び出し元は tree と VM の各 5 箇所だけである（`resolve_` の名前で `src/` を grep して数えた。`#[cfg(test)]` を除く）。tree の式 frame（tree-expr-continuation-e3）も `apply_print`・`apply_env`・`apply_exit` を通る。どれも §7.3 の host call 開始前の flush も triple の積み込みもしない。
- 登録 host function は tree の `Evaluator::apply_host_call`（同期、`host_function::resolve_host_call`）と cooperative の経路（`host_function::resolve_cooperative_call`、`HostCallPending`）で呼ばれる。VM は host function を build で拒否する（`ConfigError::HostFunctionsWithExperimentalBackend`。vm-engine-run-route の決定記録 Q2=A）。
- import resolver は `Engine::link`（`src/embedding.rs` の `resolve_import_graph` → `resolve_module_imports`）の中で呼ばれ、`LinkedScript` を返す。`Engine::run_audited` は link 済みの `LinkedScript` を受け取り、そこで初めて `ExecutionStarted` を出すので、resolver の呼び出しの時点には execution も journal も無い（§8 の末尾「handle作成後のlink/import/capability/budget失敗はStartedとTerminalを持つ」と §8 規則3 の「import resolverを含むhost request」に対し、今の link は execution の外にある）。
- `args` は process argv でなく実行 context の snapshot を返す（AUD-018）。host request ではなく、逸脱一覧の行にも挙がっていない。

| スライス | 範囲 | 依存 | 状態 |
|---|---|---|---|
| audit-host-boundary-scope | `print` / `input` / `now` / `exit` の 4 つで host-call triple を出す（tree と VM）。id は元のまま、範囲をこの 4 つに狭める（初めは `env` を含む 5 つ。判断役が選択（PR #700）Q1=A で `env` を fix-env-key-audit-bytes へ移した。下の小節の「判断の候補の決定記録（PR #700）」） | R-1a、fix-context-host-call-charge | ready（下の小節） |
| fix-env-key-audit-bytes | `env` で host-call triple を出し（tree と VM）、key の byte の扱い（1 呼び出しあたりの監査の buffer の伸びを host の予算で有界にする）を同じ PR で入れる。audit-host-boundary-scope の設計 PR #695 の審査の引き継ぎ（`lineage`）で、PR #700 の Q1=A で `env` の triple を受け持つ。これ以上分けない前提で、触る仕組みは 1 つ（[開発ループ手順書](loop-runbook.md) §14.1）に収まる直し方を設計 PR の判断の候補に出す | audit-host-boundary-scope | todo |
| audit-host-function-scope | 登録 host function（同期と cooperative）の呼び出しで host-call triple を出す。host function の redaction metadata（[脅威モデル](threat-model.md) TM-AT-10 の metadata 部分の `Omit` / `TypeOnly` / `LengthOnly`）と §9.1 の Body の畳み方の対応、cooperative の `HostCallPending` と triple の順序を決める。VM は host function を build で拒否するので tree だけ（VM が host function を持つスライスで VM に広げる）。前提（needs-design issue #694 の判断 Q3=A で追記）: triple を出す前に `max_host_calls` に数えること（[実行予算・協調実行仕様](execution-control.md) §6.1）。登録 host function は今 `HostCalls` を数えず（その逸脱一覧の行、解消先 fix-host-function-call-charge）、数えずに triple を足すと #694 と同じ疑いになる。今の `order` では fix-host-function-call-charge が後にあるので、設計でどちらを先に入れるかを決める | audit-host-boundary-scope | todo |
| audit-import-resolver-scope | import resolver の呼び出し（module ごと）で host-call triple を出す。link が execution の外にあるので、resolver の event をどの execution の journal に置くか（link を監査付きの execution の中へ移すか、link の結果に event を持たせて Started の後に出すか、など）を設計で決める | audit-host-boundary-scope | todo |

割り方の理由:

- 1 本にまとめると、(1) context builtin 5 つの triple（tree と VM の 10 箇所と共有の組み立て関数）、(2) host function の triple（host function の redaction metadata と cooperative の pending）、(3) link の監査（execution の外の resolver の event の置き場所）の 3 つの仕組みに触れ、§14.1 の「触る仕組みは 1 つまで」を超える。(3) は link と execution の関係という公開 API に関わる判断を含み、(1)・(2) と確かめ方も壊れ方も違う。
- (1) を先にするのは、tree と VM の両方に今ある経路で、triple の組み立て（`CapabilityDecision` の capability・action・rule、Body と Secret の畳み方、`effect_status`）の規則を fs 以外で最初に決めるためである。(2)・(3) はその規則を使う。
- `order` は、元の id を 66 のまま使い、足す 2 つは今の `todo` どうしの相対順を変えずに済む空き（83・84）に置いた（付け直しをしない）。

#### audit-host-boundary-scope 実装スライス（`print` / `input` / `env` / `now` / `exit` で host-call triple を出す）

> 状態: **未実装**（設計のみ）。逸脱一覧の「fs 以外の host call … は host-call triple を出さない」の行のうち、stdout の `print`・stdin の `input`・environment の `env`・clock の `now`・process exit の `exit` の 5 つを解消する。§8 規則3（host request は lifecycle 3 event）・規則4（deny でも Started/Finished）と §7.2 の event schema、§7.3 の host call 開始前の flush を、この 5 つに当てる。判断の候補 Q1〜Q5 は判断役が選択（PR #686）Q1=A・Q2=A・Q3=A・Q4=A・Q5=A で確定した（下の決定記録）。

- **実装範囲**（tree と VM は共有関数を通すので、同じ変更が両方に効く）:
  - 対象の位置: tree と VM の各 5 箇所（上の分割の小節の事実）。`ChargeKind::HostCallAttempt` の課金の直前で §7.3 の host call 開始前の flush（tree の `flush_charges_before_host_call`、VM の同名の関数。live heap のグループは残す）を行い、`resolve_*` の結果（`exit` は `resolve_exit` の結果、`input` は入力の byte の課金まで、`env` は `track_result` までを含めた結果）から triple を組み、operation_id を発番（`alloc_host_call_operation_id`）して buffer へ積む（tree は `push_host_call_events`、VM は同じ規則の関数）。drain 時の容量チェック（A-1 の §11 の代用）と `host_effects_may_remain` の flag は fs と同じ経路をそのまま通す。
  - triple を出さない場合: host call attempt・`print` の output の課金・`env` の引数の型検査・`exit` の引数の型検査（`Int` でない）のように、`resolve_*` を呼ぶ前に止まった呼び出しは host request に届いていないので triple を出さない（fs で `dispatch_fs` の前に止まった呼び出しと同じ）。
  - triple の組み立ては、5 つで共有する新しい関数（`src/builtin_core.rs`。fs の `host_call_triple_with_bodies` とは別にし、fs の分類には触らない）にする。tree と VM はこの関数を同じ位置で呼び、VM 専用の写しを作らない。
  - decision の決め方: authority の有無で決める。authority（`stdout()`・`stdin()`・`environment()`・`clock()`・`process_exit()`）がある呼び出しは Allow で、結果が `Ok`（`exit` は `resolve_exit` の `Ok`）なら outcome `Success`、`Err` なら kind によらず `HostError` とし、`error_code` はその error の kind の文字列（`ErrorKind::as_str`。例: `host`、`input` の入力の byte 上限なら budget の kind）。authority が無い呼び出しは Deny / `Denied` / `effect_status = None`、`error_code = capability`。`exit` の範囲外の code（`resolve_exit` が authority の検査より前に返す `argument` error）は fs の path の lexical error と同じく Deny / `Denied` / `error_code = argument` とする（authority の有無にかかわらず）。audit-fs-builtin-scope の決定記録 Q3=A（認可が通った呼び出しを Deny と記録しない）と同じ向きである。
  - `CapabilityDecision` と resource の payload: `capability` は `stdout` / `stdin` / `environment` / `clock` / `process_exit`（[Capability Model仕様](capability-model.md) の `CapabilityKind` の名前の snake_case）、`action` は builtin 名、`rule_id` は Q4=A（判断役が選択（PR #686））のとおり Allow で `capability-granted`、Deny で `deny-by-default`、`exit` の範囲外で `invalid-argument`。resource の payload は `capability`・`action`・`rule_id` の 3 つの Identifier に、`env` だけ `key`（env key。§9.1 の表の Identifier）を足す。`call_id` は `Some(operation_id)`（fs と同じ）。
  - request の payload: `function`（Identifier）と `arguments`（`Revealed { class: Public, Sequence }`）。`arguments` の要素は、`print` が書き込む payload（引数を描画して空白で結んだ 1 つの文字列）を Body 1 要素、`env` が key を Identifier 1 要素、`exit` が code（引数なしなら 0 とせず要素 0 個）を Body 1 要素、`input` と `now` は 0 要素。request の `body` は `print` が書き込む payload（Body。`AuditFieldKey { operation: "print", direction: Request, field: "body" }`）、他は `Omitted { class: Body, original_bytes: 0 }`。`original_bytes` は §9.1 のとおり redaction 前の §9.2 encoding の長さ。
  - response の payload（Q2=A。判断役が選択（PR #686））: response body の値は、`input` が読んだ行（`Utf8`、EOF は `Null`）、`now` が返す `Int`、`env` が返す値（`Utf8`、無い key は `Null`）とし、§9.1 の Body として既定 policy では `Omitted`、allow-list と `max_revealed_body_bytes` を満たすときだけ `Revealed`（R-1b と同じ `fold_body_field`）。ただし `env` の値の class は snapshot の値の `DataClassification` で決め、`Secret` の値は Secret class（policy にかかわらず常に `Omitted`、`original_bytes` だけ残す）、`Public` / `Sensitive` の値は Body とする。`print` と `exit` は host の応答の内容を持たないので `original_bytes` 0・Reveal なし。
  - `request_bytes` / `response_bytes`（event の field）: その呼び出しが request / response の I/O の課金に使った byte 長とする。`print` の `request_bytes` は `print_charge_bytes`（payload の byte 長 + 改行）、`input` の `response_bytes` は入力の課金の byte 長（EOF は 0）、他は 0。
  - `effect_status`（Q3=A。判断役が選択（PR #686））: `print` は外部の状態（stdout）を変えるので `Success` で `Committed`、`HostError` で `Unknown`。`input` / `env` / `now` / `exit` は常に `None`。Deny は常に `None`（§8 規則4）。
  - `exit` の順序: Allow の `exit` は triple を積んでから terminal 信号（`record_exit`）を返す。triple は Terminal（`Exited`）より前に drain される。
  - 1 呼び出し 1 組（Q5=A。判断役が選択（PR #686））: §8 規則3 のとおり、5 つとも呼び出しごとに triple を出し、集約しない。
- **範囲外**:
  - 登録 host function（`audit-host-function-scope`）と import resolver（`audit-import-resolver-scope`）の triple。上の分割の小節。
  - `args`（host request ではない。上の分割の小節の事実）。
  - fs builtin の triple（audit-fs-builtin-scope）。このスライスは fs の分類・payload・関数（`host_call_triple_with_bodies`・`fs_host_call_triple`・`emits_host_call_triple`）を変えない。
  - §8 規則5/6 の timing と §11 の host call 開始前の atomic reserve（逸脱一覧の A-1 の 2 行）。5 つも fs と同じ deferred drain で積み、外部効果（stdout への write・stdin の読み取り）は `resolve_*` の中で同期に完結する。
  - 課金（host call attempt・output・input・heap）と、その順序。script から見える値・error・出力・fuel・heap・budget のカウンタは変えない。
  - redaction policy の規則（§9.1 の class・mode・`fold_audit_field`・`fold_body_field`）。新しい payload は今の畳み関数を通すだけにする。
  - 監査設定の公開 setter（未実装範囲の行。`max_events` を host が変えられない）。下の「観測される変化」の `max_events` の消費の増加は、その行の「監査の予算に届いて `AuditFailed` になりうる」に含まれる。
  - CLI の経路（逸脱一覧の「CLI … は実行は監査を通さない」の行）。CLI の出力は変わらない。
- **観測される変化**（tree と VM で同じ）:
  - 監査付きの実行で、5 つの呼び出し 1 回ごとに triple（3 event）が増え、その前に `BudgetCharged` の flush が入りうる。event 数・sequence・audit drain queue の byte・監査の予算（`max_events` など）の消費が増え、後続の host call の operation_id がずれる。既定の `max_events`（100,000）では、`print` を約 3 万回呼ぶ実行が監査の予算に届き、§10.1 の fail-closed で `AuditFailed`（`Engine::run` では `Cancelled`）になりうる（Q5）。
  - `print` を Allow で呼んだ実行の Terminal の `host_effects_may_remain` が `true` になる（Q3）。
  - script の値・error・出力・fuel・heap・budget のカウンタは変わらない。`language_revision`・`fuel_accounting_revision`・`heap_accounting_revision` は変えない。audit schema（§7.2 の型）は変えない。
- **受入基準**:
  - **AHB-AT-01（Allow の triple）**: stdout・stdin・environment・clock・process exit を grant した root で 5 つをそれぞれ呼ぶ監査付きの実行で、呼び出しごとに `HostCallStarted` → `CapabilityDecision` → `HostCallFinished` が 1 組ずつ、同じ operation_id・call_id で並び、operation_id は 0 から単調に振られる。各 `HostCallStarted` の直前までに、それより前の消費の `BudgetCharged` が出ている（§7.3）。decision は Allow・rule `capability-granted`、capability・action は上のとおり、`effect_status` は `print` が `Committed`・他は `None`、`request_bytes` / `response_bytes` は上のとおり。`exit` の triple は Terminal（`Exited`）より前にある。`print` を含む実行の Terminal の `host_effects_may_remain` が `true`、`input` / `env` / `now` だけの実行では `false`。確かめ方: `tests/audit_hostcall.rs` に足すテスト（tree と VM の両方）。
  - **AHB-AT-02（Deny と、triple を出さない呼び出し）**: 5 つを未 grant で呼ぶと Deny / `Denied` / `effect_status = None` / `error_code = capability` / rule `deny-by-default`。範囲外の code の `exit` は Deny / `error_code = argument` / rule `invalid-argument`。`env` の引数が `Str` でない呼び出しと、host call attempt の課金で止まる呼び出しは triple を出さない。Deny だけの実行の Terminal は `host_effects_may_remain = false`。確かめ方: `tests/audit_hostcall.rs` に足すテスト（tree と VM の両方）。
  - **AHB-AT-03（host error と、Allow の後の失敗）**: 失敗を返す Output adapter で `print` が Allow / `HostError` / `error_code = host` / `effect_status = Unknown` になり、Terminal の `host_effects_may_remain` が `true`。失敗を返す Input adapter で `input` が Allow / `HostError` / `effect_status = None`。入力の byte の上限を下げた実行で、上限を超える行を読んだ `input` が Allow / `HostError` / `error_code` がその停止の kind の文字列になる。確かめ方: `tests/audit_hostcall.rs` に足すテスト（tree と VM の両方）。
  - **AHB-AT-04（payload の形と secret の非露出）**: `arguments` の要素数と class が上のとおりで、`original_bytes` がその値の §9.2 encoding の長さ。既定 policy では `print` の request body・`input` / `now` / `env` の response body が `Omitted { class: Body }`。テスト用 shim（`audit_redaction_policy_for_test`）で `now` の response body と `print` の request body を allow-list に入れ上限を十分にとると `Revealed`、上限を `original_bytes` より 1 小さくすると `Omitted`。`DataClassification::Secret` の env の値は allow-list に入れても `Omitted { class: Secret }` で、encode した envelope の byte 列にその値が現れない（`Public` の値は Body の規則のまま）。確かめ方: `src/builtin_core.rs` の単体テストと、`tests/audit_redaction.rs` に足すテスト。
  - **AHB-AT-05（tree と VM の差分テスト）**: `tests/vm_parity.rs` の監査の軸（`audit_cases`）に、5 つを Allow で呼ぶケース、未 grant のケース、`print` を繰り返して sink が途中で `Pending` を返すケース、`exit` で終わるケースを足し、tree と VM の envelope の列が一致して既知の差分一覧（`KNOWN_DIFFS`）が増えない。既存の監査の軸のケースと、`tests/audit_hostcall.rs`・`tests/audit_redaction.rs`・`tests/audit_queue_bytes.rs` の既存のテストは、`print` などで増える event に合わせて期待を直すもの（直したものを PR 本文に挙げる）を除き変更なしで通る。確かめ方: `tests/vm_parity.rs`。
- **触る trust boundary と脅威**: B5（audit sink。情報流出境界）。TM-011（host call を監査から隠す）は、capability 判定を通る stdio・env・clock・exit の操作が監査に 1 件も残らなかった 5 つを triple で残す変更で、受入は AHB-AT-01・AHB-AT-05 と既存の TM-AT-11（§11 の Phase 6）。TM-010（audit event への引数・result・secret の漏れ）は、新しい payload を既存の `fold_audit_field`・`fold_body_field` に通し、secret の env の値を Secret class で常に畳むことで防ぎ、受入は AHB-AT-04 と既存の TM-AT-10。B2（capability dispatcher）は、認可の判定と順序を変えないので既存の CAP-AT（CAP-AT-05〜08）のまま。
- **done PR で行う逸脱一覧の更新**: 逸脱一覧の「fs 以外の host call（…）は host-call triple を出さない」の行を、登録 host function と import resolver だけの行に直す（延期先は `audit-host-function-scope`・`audit-import-resolver-scope`）。実装の中で、上の範囲外のほかに目標と食い違う点が見つかれば行を足す。
- **想定の変更規模**: `src/` 約 250〜450 行（`src/builtin_core.rs` の共有の組み立て関数 約 150〜250 行、`src/builtin.rs` の 5 箇所と `src/vm.rs` の 5 箇所の flush・発番・積み込み 各 約 50〜100 行）。tree と VM に同じ変更を当てるので触る仕組みは「fs 以外の context builtin の host-call triple の組み立て」1 つと数え、上限は [開発ループ手順書](loop-runbook.md) §14.1 の 2 倍（2000 行）。受入基準 5。
- **決定記録（判断役が選択（PR #686）。Q1=A・Q2=A・Q3=A・Q4=A・Q5=A）**: 設計役が設計 PR #686 に出した判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/686#issuecomment-7435702345 、決定 https://github.com/kamonabe1927/Tsumugi/pull/686#issuecomment-7435783815 。
  - **Q1（PM が切った audit-host-boundary-scope をどう割るか）= A**: 判断役が選択（PR #686）。3 つに割る（audit-host-boundary-scope は `print` / `input` / `env` / `now` / `exit` の 5 つで ready、audit-host-function-scope と audit-import-resolver-scope は todo。上の「audit-host-boundary-scope のスライス分割」の表）。理由: 5 つの context builtin・登録 host function・link の中の import resolver は入口も確かめ方も別で、1 本では [開発ループ手順書](loop-runbook.md) §14.1 の「触る仕組みは 1 つまで」を超える。import resolver は link が execution の外にある（§8 規則3・§8 末尾の目標との関係）という公開 API に関わる判断を含むので、切り離すと 5 つの実装がそれに止められない。逸脱一覧の行は 3 つの延期先を持ち、どの host call も延期先を失わない（原則 7・8・9、優先順位の表「小さく監査可能な中核」）。採らなかった案: B（1 本のまま 7 種類を扱う）は、§14.1 の上限を超え、link の監査の判断が決まるまで stdio・env・clock・exit の triple も出せない。
  - **Q2（`input` / `now` / `env` の response body の class と畳み方）= A**: 判断役が選択（PR #686）。`input` の行・`now` の `Int`・`env` の値を Body（既定 `Omitted`。allow-list と `max_revealed_body_bytes` を満たすときだけ `Revealed`）とし、`env` の値は snapshot の `DataClassification` が `Secret` なら Secret class（常に `Omitted`、`original_bytes` だけ）にする（上の実装範囲の「response の payload」）。理由: §9.1 の表が Body に「stdin/stdout、host args/result」、Secret に「secret env value」を挙げ、Secret は「常に omit。mode 変更不可」としているのをそのまま当てる形で、host が明示した分類に従う（原則 7 の「redaction と記録範囲をホストが制御」、原則 2、[脅威モデル](threat-model.md) TM-010）。採らなかった案: B（`env` の値も分類によらず Body）は、host が `Secret` と明示した値を allow-list で Reveal できる経路になり、§9.1 の Secret の規則と食い違う（原則 7・TM-010 に反しうる）。C（`env` の値を分類によらずすべて Secret class にする）は、漏れは最も少ないが、host が `Public` と明示した値も開示できず、§9.1 の Body の allow-list の規則と host の分類を無視する。A でも既定は `Omitted` で、`Secret` は常に畳まれるので、C を採る理由が残らない。
    - 実装と PM への材料（新しい選択ではない）: `DataClassification::Sensitive` の env の値は、A では `Public` と同じく Body として扱う。既定 policy では `Omitted` で値は出ないが、host が allow-list（`AuditFieldKey { operation: "env", direction: Response, field: "body" }`）に入れて `max_revealed_body_bytes` を十分にとると `Revealed` になり、監査に値が現れる。`Sensitive` を Secret と同じに常に畳む規則は §9.1 に無く、この決定でも足していない。開示は host の明示の allow-list だけで起きる（AHB-AT-04 は `Secret` の非露出と `Public` が Body の規則のままであることを確かめる）。
  - **Q3（5 つの `effect_status`）= A**: 判断役が選択（PR #686）。`print` は `Success` で `Committed`、`HostError` で `Unknown`。`input` / `env` / `now` / `exit` と Deny は `None`（上の実装範囲の「`effect_status`」）。理由: §13 AUD-024（既に commit した外部 host effect は rollback せず `host_effects_may_remain` に記録。`Unknown` を含めるのは fail-closed の向き）と、[実行予算・協調実行仕様](execution-control.md) §10 の rollback しない効果の列挙・[組み込みAPI仕様](embedding-api.md) §10 の 6（どちらも stdout を挙げ、stdin は挙げていない）に合う。audit-fs-builtin-scope の決定記録 Q4=A（状態を変える builtin は `Committed` / `Unknown`、読むだけは `None`。PR #684）と同じ 1 つの規則になる（原則 7・6・8）。採らなかった案: B（`print` も常に `None`）は、stdout に残った出力を `None` と記録し、Terminal から残る外部効果を読めない（原則 7 に反しうる）。C（`input` の stdin の消費も `Committed`）は、spec が挙げる「境界外で commit した効果」の範囲を spec に無い向きへ広げ、fs の「読むだけは `None`」と規則が分かれる。`input` を呼んだこと自体は triple（`response_bytes` を含む）で監査に残るので、A で読んだ事実は隠れない。
  - **Q4（`rule_id` の名前）= A**: 判断役が選択（PR #686）。Allow は `capability-granted`、Deny は `deny-by-default`、`exit` の範囲外の code は `invalid-argument`（上の実装範囲の「`CapabilityDecision` と resource の payload」）。理由: `rule_id` は §9.1 の Identifier として監査で読まれる値なので、mount を持たない capability に `mount-granted` を記録しない（原則 7 の「どの権限で行ったか」を正しく読める、原則 5）。Deny は fs と同じ名前、引数の形式の誤りは fs の `invalid-path` と同じ扱い（Deny / `Denied` / `error_code = argument`）で、既存の決定（audit-fs-builtin-scope）と向きがそろう。採らなかった案: B（Allow も fs と同じ `mount-granted` にする）は、名前は増えないが、mount の無い capability に mount の rule を記録し、監査の記録の意味が実際の認可と食い違う。
  - **Q5（呼び出しごとに triple を出すか、集約するか）= A**: 判断役が選択（PR #686）。§8 規則3 のとおり呼び出しごとに 1 組を出し、集約しない（上の実装範囲の「1 呼び出し 1 組」）。理由: host request を監査から落とさず（原則 7、TM-011）、監査の予算に届く実行は §10.1 の fail-closed の構造化された停止になる（原則 6・3、優先順位の表「構造化された停止・失敗」を「best-effort での実行継続」より優先）。目標の章（§8・§7.2）を変えない。採らなかった案: B（`print` の triple を監査設定の公開 setter のスライスの後へ回し、このスライスは `input` / `env` / `now` / `exit` だけにする）は、stdout の host call が監査に残らない期間を続ける（原則 7・TM-011 に反しうる）。C（同じ種類の連続した呼び出しを 1 組に集約する）は、§8 規則3 と §7.2 の operation_id の意味を変える目標の変更で、1 host request と event の対応が崩れる（原則 7 に反しうる）。
    - 実装と PM への材料（新しい選択ではない）: 上の「観測される変化」のとおり、既定の `max_events`（100,000）では `print` を約 3 万回呼ぶ実行が、公開の入口（`Engine::run_audited`）で `AuditFailed`、`Engine::run` では `Cancelled` になりうる。今まで通っていた実行が止まりうる観測の変化で、host が `max_events` を変えられないのは未実装範囲の「監査設定の公開 setter」の行に含まれる既知の範囲である（この小節は setter を足さない）。
- **審査の疑いによる設計し直し（needs-design issue #690、判断 Q1=A・Q2=A・Q3=A）**: 設計 PR #691。実装 PR #689 は審査（https://github.com/kamonabe1927/Tsumugi/pull/689#issuecomment-7439231461 ）で原則 1・3・9 の疑いになり、loop-guard §4.3 により閉じた。この項は上の実装範囲・範囲外・受入基準に足すもので、上の記述と決定記録は書き換えていない。上の範囲外の「CLI の経路」の項は、この項の「監査を通さない実行では監査の buffer に積まない」を除く。
  - 疑いの根（1 つ）: 監査を通さない実行（CLI の shim `run_for_cli`・`run_for_repl`、VM の CLI 経路の `Compiler`・`Vm` の直呼び）でも、監査のためだけの buffer（tree の `Evaluator` と VM の `Vm` の `audit_events`）へ event を積み続け、drain も課金もしない。PR #689 はそこへ 5 つの builtin の triple と §7.3 の flush を呼び出しごとに足し、未 grant の `now()` を try/catch で 30 万回呼ぶ script の CLI の最大 RSS が 14.6 MB から 1,378 MB になった（審査の計測。tree・VM とも、debug build）。未 grant の呼び出しは `max_host_calls` に数えられず、増加を抑えるのは fuel だけだった。
  - 設計時点（main `c1024a9`）の事実: `audit_events` への push は tree・VM とも `push_audit_event` の 1 か所だけを通る（`audit_events` の名前で `src/eval.rs`・`src/vm.rs` を grep し、`push` は `push_audit_event` の中の 1 件ずつだった）。fs の triple（`push_host_call_events`）、host call 前の flush（`flush_charges_before_host_call`）、yield 前・backpressure の flush（`flush_charges_into_audit_events`）と `Yielded`・`Resumed` も、この関数を通る。`BudgetChargeAccumulator`（`src/audit.rs`）の `finalized` は 256 charge ごとに確定した `BudgetCharged` を flush まで持ち、flush 点（host call 前・yield 前）に来ない実行では溜まりうる（数は fuel で有界）。監査付きの facade が計器を張るのは tree・VM の各 1 か所（`src/embedding.rs` の `set_audit_queue` の呼び出し）で、`run_unaudited_for_cli` と scheduler の `crate::engine::Engine`（`src/engine.rs`。sink を持たず、`drain_audit_events` を呼ばない）は張らない。
  - **実装範囲に足すもの**:
    - 監査付きかどうかの明示の flag（Q3=A。名前は実装 PR で決めてよい。例: `audit_emission_enabled: bool`）を `Evaluator` と `Vm` に持たせる。既定は false（積まない）。監査付きの facade だけが、tree・VM の各 1 か所で `set_audit_queue` と同じ位置（install・据え直しの後）で立てる。据え直し（tree の `reset_budget` と REPL の据え直し、VM の `begin_execution`）で計器と同じく false に戻す。計器（`audit_queue`）の有無とは別の値にし、計器の有無で積む・積まないを決めない。
    - 積む口 1 か所（Q1=A）: tree・VM の `push_audit_event` で、flag が false なら event を `audit_events` へ積まず、queue の計上・縮退もしない。`host_effects_may_remain` の更新（`audit_event_marks_host_effect`）は flag にかかわらず今のまま行う。operation_id の発番（`alloc_host_call_operation_id`）も今のまま。PR #689 の 5 つの builtin の変更（triple の組み立て・flush・発番・積み込み）は上の実装範囲のとおりに載せ直す。
    - accumulator（Q2=A）: 監査を通さない実行では、`BudgetChargeAccumulator` が確定済みの `BudgetCharged`（`finalized`）を持たない。256 charge ごとの切り出しで確定させないか、切り出した event を捨てる（どちらにするか、flag を ledger の accumulator へ伝える形は実装 PR で決めてよい。内部の構造で、公開 API・課金・観測結果を変えない）。flush 点で捨てるだけでは flush 点に来ない実行で溜まるので、それだけにはしない。進行中のグループ（resource と reason の組ごとに 1 件で有界）は対象にしない。
    - 対象は 5 つの builtin に限らない。fs の triple、host call 前・yield 前の flush、`Yielded`・`Resumed` も同じ口で止まる（Q2=A。base からある引き継ぎを、このスライスで直す）。
  - **観測される変化に足すもの**: 監査を通さない実行（CLI と scheduler の `crate::engine::Engine`）で、監査の buffer と accumulator の確定済みが呼び出し回数・charge 数に比例して増えなくなる（base で既に積んでいた fs の triple・flush の分も）。CLI の stdout・stderr・終了コード、script の値・error、fuel・heap・budget のカウンタは変わらない。監査付きの実行の event 列は変わらない（上の観測される変化のまま）。
  - **受入基準に足すもの**（ID は増やさない）:
    - AHB-AT-02 に読み足す: 監査を通さない実行で、5 つの builtin（Allow と未 grant）・fs builtin・host call 前の flush を起こす呼び出しをそれぞれ 1,000 回以上行った後と、host call を含まず charge を 256 回より多く起こす script の後に、`audit_events` が空で accumulator の確定済みが 0 件である。CLI の shim（`run_for_cli`・`run_for_repl`）を通した tree と、VM の CLI 経路（`Compiler`・`Vm` の直呼び）の両方で確かめ、同じ script の stdout・終了コード・fuel・budget のカウンタが flag を足す前と同じ。確かめ方: `src/embedding.rs`・`src/vm.rs`・`src/audit.rs` の `#[cfg(test)]` の単体テスト（buffer の件数は crate 内部からだけ読める）。
    - AHB-AT-05 に読み足す: flag を立て忘れた監査付き経路は event を黙って落とす向きになる（原則 7）ので、既存の監査付きテスト（`tests/audit_hostcall.rs`・`tests/vm_parity.rs` の監査の軸ほか）が event の数を値で見たまま通ることで検出する。計器だけを張って event 列を読む crate 内部のテスト（`src/embedding.rs`・`src/eval.rs`・`src/vm.rs` の `set_audit_queue` を直接呼ぶもの、計器なしで `drain_audit_events` を読むもの）は flag も立てる形に直し、直したものを PR 本文に挙げる。
    - 計測（テストではなく PR 本文に記録）: 審査の script（未 grant の `now()` を try/catch で 30 万回）と、`print` 9,990 回・失敗する `read_file` を `max_host_calls` まで繰り返す script の CLI の最大 RSS を、base（main）と HEAD で tree・VM とも測って PR 本文に書く。HEAD が base 以下であること。
  - **done PR で行う逸脱一覧の更新に足すもの**: 逸脱一覧の CLI の行に足した「監査の buffer に積み続ける」の文（この設計 PR で足した）を、「監査を通さない実行は監査の buffer と accumulator の確定済みに event を積まない（明示の flag。audit-host-boundary-scope）」に直す。
  - **範囲外に足すもの**: 探し方は「監査を通さない経路で、監査のためだけに持ち、drain されない buffer の持ち主（`Evaluator`・`Vm`・`BudgetLedger` の accumulator）を読む」と「`audit_events` の名前で `src/` を grep する」の 2 種類である。ほかの形（journal 側、scheduler の engine-poll 経路の yield の記録、監査付きの実行の中で drain が追いつかない場合の伸び。最後のものは逸脱一覧の B-2 の soft limit の行）には残りうる。scheduler の handle の経路に sink を配線するスライス（`audit-handle-path-sink`・`audit-yield-emission-engine-poll`）は、その経路で flag を立てる必要がある。
  - **想定の変更規模に足すもの**: flag と口の条件（tree・VM 各 約 10〜20 行）、accumulator の扱い（約 10〜30 行）、テストの flag の立て直し。PR #689 の `src/` 約 570 行と合わせて約 600〜650 行。触る仕組みは「監査の buffer への積み込み」1 つ（tree と VM に同じ変更を当てるので 1 つと数え、上限 2000 行）。受入基準は 5 のまま。
  - **決定記録（判断役が選択（issue #690）。Q1=A・Q2=A・Q3=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/issues/690#issuecomment-7439271349 、決定 https://github.com/kamonabe1927/Tsumugi/issues/690#issuecomment-7439294244 。
    - **Q1（監査を通さない実行で buffer が伸びる疑いをどう消すか）= A**: 積む口 1 か所（tree・VM の `push_audit_event`）で、監査付きでなければ event を捨てる。理由: CLI は監査を通さないと決めてあり（逸脱一覧の CLI の行、audit-sink-required の issue #654 Q1=A）、積んだ event を読む者がいない。口で止めれば 5 つの builtin・fs・flush の別なく増加が消え（原則 1・3）、小節への記録とテストで原則 9 の疑いも消える。CLI の出力・課金・値と監査付き実行の event 列は変えない（原則 5・7）。採らなかった案: B（5 つの builtin の呼び出し側で見分ける）は止める点を箇所の列挙で決め、fs の triple・flush・今後の host call で同じ根が再発しうる。C（CLI を監査付きの経路に通す）は CLI の出力が監査の予算に左右され、issue #654 Q1=A を覆し、1 スライスを超える。D（buffer を課金して上限で止める）は監査を通さない実行に監査の課金を持ち込み、今まで完走した script が止まる。E（そのまま出し直して記録だけする）は原則 1・3 の悪化を main に入れる。
    - **Q2（引き継ぎと accumulator の `finalized` をどのスライスで直すか）= A**: このスライスで直す。理由: Q1=A の口は fs の triple と flush も通るので、5 つの builtin の分だけ止める形は Q1=A と両立しない。`finalized` も「監査を通さない経路で、監査のためだけに持ち、drain されない buffer」という同じ根で、同じ規則で直す（loop-guard §4.3、原則 1・3・9）。採らなかった案: B（後続のスライスへ回す）は同じ口を 2 回触り、`finalized` を記録だけで残す。
    - **Q3（監査付きかどうかを何で見分けるか）= A**: 明示の flag（既定は積まない）を `Evaluator` と `Vm` に持たせ、監査付きの facade だけが `set_audit_queue` と同じ位置で立てる。理由: 計器は据え直しで外れ、テストは計器だけを張り、計器なしで event 列を読むテストもあるので、計器の有無は「byte 会計をするか」で「監査付きか」と一致していない。値 1 つで読めるほうが理解・検証しやすく（原則 8・9）、既定が積まないので新しい sink 無しの経路ができても伸びない（原則 1）。採らなかった案: B（計器の有無で兼ねる）は 2 つの意味を 1 つの `Option` に重ね、どちらかを変えたときに積む・積まないが黙って変わりうる。
- **審査の疑いによる設計し直し（needs-design issue #694、判断 Q1=A・Q2=A・Q3=A）**: 設計 PR #695。実装 PR #693 は審査（https://github.com/kamonabe1927/Tsumugi/pull/693#issuecomment-7444240124 ）で原則 1・3・9 の疑いになり、loop-guard §4.3 により閉じた。この項は上の実装範囲・範囲外・受入基準と、上の issue #690 の項に足すもので、それらの記述と決定記録は書き換えていない。上の範囲外の「課金（host call attempt・output・input・heap）と、その順序。…budget のカウンタは変えない」は、このスライスについてはそのまま成り立つ（数える変更は先に入れる fix スライス fix-context-host-call-charge に分けた。Q2=A）。
  - 疑いの根（1 つ）: 監査付きの実行で、5 つの builtin の triple が積まれる監査の buffer の伸びを抑える、host が決めた予算が無い。fs の triple は呼び出しごとに `max_host_calls` に数えられる（[実行予算・協調実行仕様](execution-control.md) §6.1）ことで有界で、逸脱一覧の B-2 の行もそれを前提に「超過量は host-call 回数 budget で有界」と書いている。5 つのうち `env`・`now`・`exit` と、未 grant・host error の `input` はその前提を満たさず、PR #693 はそこへ triple を足した。audit drain queue の上限の判定は関数・callback の本体の中では行われない（B-2 の soft limit）ので、関数本体の中の繰り返しでは buffer が fuel だけを上限に伸びる。審査の計測（head 685d662、release、`run_audited`、`BudgetConfig::standard`、authority をどれも grant しない）: `fn work()` の中で `try now() catch` を 30 万回まわす script の最大 RSS が tree で 1,433 MB（トップレベルでは 261 MB）。同じ形の未 grant の `read_file` は 1 万回で `BudgetExceeded(HostCalls)` になり 143 MB で止まる。#690 の根（監査を通さない実行で buffer に積み続ける）とは別の経路だが、どちらも「5 つの builtin が呼び出しごとに足す event の量を、host が決めた予算で抑えていない」に帰る。
  - 設計時点（main `10c606b`）の事実: 課金の位置は [実行予算・協調実行仕様](execution-control.md) の fix-context-host-call-charge の小節の「設計時点の事実」のとおり（`print` は `charge_output` を capability 判定の前に払う、`input` は `charge_input` を `resolve_input` の成功の後だけ、`env`・`now`・`exit` は `HostCalls` を数えない）。探し方は「`ChargeKind::HostCallAttempt` を払う箇所と、`HostCalls` を数える関数（`charge_host_call_request*`・`charge_output`・`charge_input`。`src/budget.rs`）の呼び出しを `src/builtin.rs`・`src/vm.rs` で grep して突き合わせる」1 種類である。
  - **前提（`depends_on`）と不変条件**: fix-context-host-call-charge（[実行予算・協調実行仕様](execution-control.md)）を `depends_on` に足した。そのスライスの後では、5 つとも host call attempt の直後、`resolve_*` の前（capability 判定の前）に `max_host_calls` へ数えられる。このスライスの triple は `resolve_*` を呼んだ呼び出しにだけ出す（上の「triple を出さない場合」）ので、**triple を出す host call は、その前に `max_host_calls` に数えられている**。この不変条件を逸脱一覧の B-2 の行にも書いた。1 execution の中の triple の数は `max_host_calls` 以下になり、fs の Deny と同じく host-call 回数で有界になる（原則 1・3）。
  - **実装範囲に足すもの**:
    - 上の「triple を出さない場合」に、host-call 回数の課金（fix-context-host-call-charge が足す count。`print` は `charge_output`）で止まった呼び出しを足す。その呼び出しは `resolve_*` に届いておらず、triple を出さない。
    - PR #693 の差分（685d662）は、課金の位置が fix-context-host-call-charge の後の main の形になること以外はそのまま載せ直してよい。
    - fuel-bulk-charge-b2 は先に main に入った（done、PR #696）ので、`input` の triple の結果に b2 の結果の copy の fuel を含める（b2 の小節の判断 Q4 = A。`input` の byte の側の課金の次の課金で、どちらで尽きても outcome `HostError`、`error_code` は budget の kind）。
  - **受入基準に足すもの**（ID は変えない）:
    - AHB-AT-02 に読み足す: 監査付きの実行（`run_audited`）で、authority をどれも grant せず、関数本体の中で `try` / `catch` で囲んだ `now()` を `max_host_calls`（テストでは小さくしてよい）を超えてまわす script と、Clock を grant して関数本体の中で `now()` をまわす script が、tree と VM とも `BudgetExceeded(HostCalls)` で止まり、配送された envelope の `HostCallStarted` の件数が `max_host_calls` 以下である。host-call 回数の課金で止まった最後の呼び出しは triple を出さない。確かめ方: `tests/audit_hostcall.rs` に足すテスト（tree と VM の両方）。
    - AHB-AT-03 に読み足す（fuel-bulk-charge-b2 は PR #696 で先に main に入った）: `input` の結果の copy の fuel で尽きた呼び出しが Allow / `HostError` / `error_code` が fuel の kind の文字列になる。
    - 計測（受入基準ではなく PR 本文に書くもの）: 審査の script（`fn work()` の中で未 grant の `try now() catch` を 30 万回）の最大 RSS を、base と HEAD で tree・VM とも測る（release build、`run_audited`、`BudgetConfig::standard`）。
  - **done PR で行う逸脱一覧の更新に足すもの**: B-2 の行の不変条件の文（この設計 PR で足した）は、5 つの triple が入った後も成り立つので残す。
  - **範囲外に足すもの**:
    - §11 の host call 開始前の atomic reserve と、drain 前の buffer を監査の予算で数えること（Q1 の B。判断役が選ばなかった。逸脱一覧の A-1 の §11 の行に残る）と、B-2 の soft limit を関数・callback の本体の中でも効かせること（Q1 の D）。
    - 登録 host function（同期・cooperative）が `HostCalls` を数えない既存の行（[実行予算・協調実行仕様](execution-control.md) の逸脱一覧、解消先 fix-host-function-call-charge）。Q3=A のとおり、audit-host-function-scope の前提として記録した（上の分割の小節の表の行と `slices.toml` のエントリの直前のコメント）。
    - 探し方が上の 1 種類なので、`ChargeKind::HostCallAttempt` を払わない host 境界（import resolver など）には同じ形が残りうる。audit-import-resolver-scope が resolver に triple を足すときは、同じ不変条件（triple を出す前に `max_host_calls` に数えられていること）を設計で確かめる。
    - 1 件あたりの byte（審査の引き継ぎ、PR #695 のコメント。原則 1・3）: 上の不変条件が有界にするのは triple の件数で、`env` の key（script が決める `Str`。Identifier として resource と `arguments` に載る）の byte は request bytes・heap に数えられず、fuel は fuel-bulk-charge-b2（PR #696、版 6）の `ceil(bytes / 64)` だけで、監査の event の byte を抑えない（60 KiB の key は約 960 fuel、既定の `max_host_calls` 回で約 9.6M で、既定の `total_fuel` 20,000,000 に届かない。#696 の後も下の見積もりと結論は変わらない）。関数本体の中で長い key の `env` を繰り返すと、buffer は 1 呼び出しあたり 2 event 分（1 event は 60 KiB まで）伸びうる。逸脱一覧に行を足し、後続のスライス fix-env-key-audit-bytes で直す（直し方はその設計で決める）。
  - **想定の変更規模に足すもの**: なし（数える変更は fix-context-host-call-charge にあるので、`src/` は上の issue #690 の項の約 600〜650 行のまま。テストは AHB-AT-02 の読み足しの分が増える）。触る仕組みは「監査の buffer への積み込み」1 つ、受入基準は 5 のまま。
  - **決定記録（判断役が選択（issue #694）。Q1=A・Q2=A・Q3=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/issues/694#issuecomment-7444293317 、決定 https://github.com/kamonabe1927/Tsumugi/issues/694#issuecomment-7444317611 。
    - **Q1（監査付きの実行で、関数本体の中の 5 つの呼び出しの triple が fuel だけを上限に伸びる疑いをどう消すか）= A**: 5 つの呼び出しすべてを capability 判定の前に `max_host_calls` へ数え（`print` は今のまま。`env`・`now`・`exit` と、未 grant・host error の `input` を足す。byte は今の規則で request 0、response は `input` の成功だけ）、「triple を出す host call は、その前に `max_host_calls` に数えられている」を不変条件として spec に書き、関数本体の中の伸びを tree・VM のテストと計測で確かめる。理由: 審査が有界と認めた fs の Deny と同じ形（`max_host_calls` で `BudgetExceeded(HostCalls)`）に 5 つをそろえ、B-2 の行の「超過量は host-call 回数 budget で有界」を再び成り立たせる（原則 1「負荷の最悪値を制御できること」・原則 3、優先順位の表「制御可能な最悪時負荷」「構造化された停止・失敗」）。§6.1 の目標のとおりで目標の章を変えず、F-2c の判断 Q1=A（PR #483。host call attempt を同じ 5 つに capability 判定の前で課金）とも一貫し、変更が小さく（原則 8）、テストと計測で裏付けられる（原則 9）。大きな変更が要る疑いに当たる（script から見える実行結果が変わる。`env`・`now` と未 grant・host error の `input`、`exit` の呼び出しが `max_host_calls` に数えられ、超える実行は catch 不能の `BudgetExceeded(HostCalls)` で止まる）。採らなかった案: B（§11 の atomic reserve で buffer を監査の予算で有界にする）は、fs を含むすべての host call と flush の失敗の時点・条件を変える会計の作り直しで 1 スライスを超え、上限も 10 万 event で host が変えられない（原則 8・9）。C（triple を数えられる呼び出しだけに絞る）は、Deny を含む host call が監査に残らない期間を続け（原則 7）、スライスの目標を削る。D（関数本体の中でも soft limit を効かせる）は、関数本体の中の yield が大きな作り直しで、fail-closed の代用は §10.2 と食い違う。E（そのまま出し直して記録だけ直す）は原則 1・3 の悪化を main に入れる。F（Deny に triple を出さない）は grant した `now()`・`env()` の伸びが残り、§8 規則4 と原則 7 に反しうる。
    - **Q2（数える変更をどこに置くか）= A**: 先に入れる fix スライス fix-context-host-call-charge（spec は [実行予算・協調実行仕様](execution-control.md)、`order` は本スライスより前）に分け、本スライスの `depends_on` に足す。理由: 課金の変更（止まる実行が増える）と監査の event の追加は別の仕組みで、別の PR・別の審査にすれば、それぞれを単独で検証・取り消しできる（原則 8・9、[開発ループ手順書](loop-runbook.md) §14.1 の「触る仕組みは 1 つ」）。本小節の範囲外「課金…は変えない」とスライスの目標（5 つの triple）を崩さない。先に数えるので、数えない triple が main に入る期間が無い（原則 1・3）。先例 fix-fs-builtin-host-call-charge と同じ形。採らなかった案: B（本スライスの範囲に足す）は、課金と監査の 2 つの仕組みを 1 つの審査に載せ、範囲外を書き換える。#690・#694 の疑いはどちらも監査の差分の陰で予算の前提が確かめられなかったことから出ており、まとめる向きは同じ見落としを招きやすい。
    - **Q3（登録 host function が `HostCalls` を数えない既存の行をどう扱うか）= A**: fix-context-host-call-charge には入れず、audit-host-function-scope の前提（上の分割の小節の表の行と `slices.toml` のエントリの直前のコメント）に「triple を出す前に `max_host_calls` に数えること（[実行予算・協調実行仕様](execution-control.md) §6.1）。数えずに triple を足すと #694 と同じ疑いになる」と書く。理由: 登録 host function の未課金には解消先 fix-host-function-call-charge（todo）がすでにあり、回数だけ先に数える案は既存の分け方と重なる中間の状態（byte を数えない）を作り、fix スライスの入口を 2 つに広げる（原則 8、§14.1）。いま登録 host function は triple を出さないので main の悪化は無く、前提を記録すれば同じ根の再発を設計の時点で止められる（原則 9「未解決事項も記録」）。いまの `order` では audit-host-function-scope が fix-host-function-call-charge より前にあり、`depends_on` にも入っていないので、この順のままでは triple が課金より先に入りうる。それをコメントに書いた（どちらを先にするかは audit-host-function-scope の設計で決める）。採らなかった案: B（fix スライスで host function も回数だけ数える）は、host function の byte の定め方という別の判断を含んだまま回数だけを入れ、既存の fix-host-function-call-charge と範囲が重なる。
- **依存の done の後の確かめ直し（設計 PR #700、main `5958833`）**: fix-context-host-call-charge は実装 PR #699 で done になった（main `c82a9ab`）。この項は、上の issue #694 の項の前提が今の main で成り立つかを確かめ、実装範囲と受入基準を今の main に合わせて読み足すもので、上の記述と決定記録は書き換えていない。
  - 事実（main `5958833`）: tree（`src/builtin.rs`）と VM（`src/vm.rs`）の各 5 箇所とも、`resolve_*` の前に host call attempt と `HostCalls` の count を払う。`print` は `charge_output`（tree `apply_print`、VM の `print` の枝）、`input` は `charge_input_call`（`InputCalls`・`HostCalls`。byte の側の `charge_input_bytes` と結果の copy の fuel は `resolve_input` の後）、`now`・`exit` は `charge_host_call_request(0, …)`、`env` は fix-context-host-call-charge の小節の判断 Q1=B（判断役が選択（PR #695））のとおり host call attempt → key の fuel（`ceil(bytes / 64)`、fuel-bulk-charge-b2）→ count → `resolve_env` の順である。`exit` の count は範囲の検査（`resolve_exit` の中）より前なので、範囲外の code の `exit` も数えられる。探し方は「`resolve_print`・`resolve_input`・`resolve_env`・`resolve_now`・`resolve_exit` の呼び出しを `src/builtin.rs`・`src/vm.rs` で grep し（各 5 件、計 10 件）、それぞれの直前の課金を読む」1 種類である。受入テスト `tests/context_host_call_charge.rs`（CHC-AT-01〜05）は main で通る（CHC-AT-01 は未 grant の 4 つと範囲外の `exit(256)` を関数本体の中でも `try` / `catch` でまわし、tree と VM とも `BudgetExceeded(HostCalls)` で止まることを確かめている）。
  - 結論: 上の issue #694 の項の不変条件「triple を出す host call は、その前に `max_host_calls` に数えられている」は、このスライスが triple を出す位置（`resolve_*` の後）について今の main で成り立つ。実装 PR #693 の疑いの根（`env`・`now`・`exit` と未 grant・host error の `input` が数えられず、関数本体の中で triple が fuel だけを上限に積まれる）は、件数については解消している。1 件あたりの byte（`env` の key）は解消していない（上の issue #694 の項の範囲外の「1 件あたりの byte」と、逸脱一覧の `env` の key の行。後続 fix-env-key-audit-bytes）。
  - **実装範囲に足すもの**: 上の「triple を出さない場合」に、`env` の key の fuel で止まった呼び出しを足す（Q1=B により count より前で、`resolve_env` に届かない。`host_calls` も数えられていない）。PR #693 の差分（`685d662`）を載せ直すときは、課金の呼び出しを今の main の位置のまま動かさず、triple の組み立て・flush・発番・積み込みだけを足す（flush は host call attempt の課金の直前。上の実装範囲の「対象の位置」）。
  - **受入基準に足すもの**（ID は変えない）:
    - AHB-AT-02 に読み足す: 上の issue #694 の項の `now()` のテストを、`env`（未 grant と、Environment を grant して無い key）・`exit(256)`・未 grant の `input` にも広げる。どれも関数本体の中で `try` / `catch` でまわして tree と VM とも `BudgetExceeded(HostCalls)` で止まり、配送された envelope の `HostCallStarted` の件数が `max_host_calls` 以下で、最後の（count で止まった）呼び出しは triple を出さない。`env` の key の fuel で止まる呼び出し（`total_fuel` を小さくした実行で長い key を渡す）は triple を出さず、`host_calls` も増えない。確かめ方: `tests/audit_hostcall.rs` に足すテスト（tree と VM の両方）。
    - 計測（受入基準ではなく PR 本文に書くもの。上の issue #694 の項の計測と同じ形）: 審査の script（`fn work()` の中で未 grant の `try now() catch` を 30 万回）を、`now()` を `env("K")`・`input()` に替えたものとあわせて、base（main）と HEAD で tree・VM とも測る（release build、`run_audited`、`BudgetConfig::standard`）。HEAD は `BudgetExceeded(HostCalls)` で止まり、最大 RSS が PR #693 の審査の値（1,433 MB）より桁で小さいこと（同じ形の未 grant の `read_file` は審査で 143 MB）。
  - **触る trust boundary と脅威に足すもの**: なし（B5・TM-011・TM-010 と B2 は上のまま。課金は変えない）。
  - **想定の変更規模**: 変わらない（`src/` 約 600〜650 行、触る仕組みは監査の buffer への積み込み 1 つ、受入基準 5）。
- **判断の候補の決定記録（判断役が選択（PR #700）。Q1=A）**: 設計役が設計 PR #700 に出した判断の候補（PR 本文の「判断の候補」）、決定 https://github.com/kamonabe1927/Tsumugi/pull/700#issuecomment-7452362790 。上の記述と過去の決定記録は書き換えず、この項で読み足す。
  - **Q1（`env` の key の 1 件あたりの byte が予算で抑えられない穴を、このスライスの実装 PR が main に入れないようにどうするか）= A**: 判断役が選択（PR #700）。このスライスの範囲から `env` の triple を外し（`print` / `input` / `now` / `exit` の 4 つで ready）、`env` の triple は fix-env-key-audit-bytes で key の byte の扱いと一緒に入れる。理由: (1) 逸脱一覧の `env` の key の行は、この穴が今の main では未発生でこのスライスの done で生じると書いていた。`env` の triple を key の byte の扱いと同じ PR で入れれば、1 件あたりの byte が予算で抑えられない triple が main に入る期間が無い（原則 1「負荷の最悪値を制御できること」・原則 3、優先順位の表「制御可能な最悪時負荷」、loop-guard §4.3 の悪化を作らない）。(2) 残る 4 つは script が長さを決める Identifier を triple に載せず（`print` の payload・`exit` の code は Body で既定 `Omitted`、`input`・`now` は引数なし。上の実装範囲の request の payload）、件数は fix-context-host-call-charge（PR #699）の後の不変条件「triple を出す host call は、その前に `max_host_calls` に数えられている」で有界なので、4 つの監査は今の main の上で進められる（原則 7、TM-011 の 4 つ分）。`env` は今も triple を出さないので、外しても main は悪化しない。(3) 直し方を fix-env-key-audit-bytes の設計に開いたまま残せる。[実行予算・協調実行仕様](execution-control.md) の fuel-bulk-charge-b2 の小節は「`env(k)` の key は fs の path と同じ扱いで `host_request_bytes` の counter には数えず、fuel に数える」と決めており（判断 Q1=A、PR #692）、fs の path は監査で `HmacSha256` / `Omitted` の固定長に畳まれる（`src/audit.rs` の Path の枝）。key の byte を予算に数えるか、監査の field の大きさを抑えるかは、triple と一緒に設計するときに初めて両方を比べられる（原則 8・9）。大きな変更に当たる（スライスの目標を 5 つから 4 つに狭め、`env` の triple を fix-env-key-audit-bytes へ移す。言語の挙動・公開 API・課金は変えない。`env` の呼び出しが監査に残らない期間が fix-env-key-audit-bytes の done まで続くことは、逸脱一覧の「fs 以外の host call … は triple を出さない」の行に `env` を残して記録した）。採らなかった案: B（fix-env-key-audit-bytes を先に入れる fix に設計し直す）は、`env` の triple がまだ無いので監査の field の側の直し方を実装も検証もできず、直し方が課金の側に事実上限られ、上の「`host_request_bytes` には数えない」を比べる設計の前に覆す向きになり、5 つとも監査が遅れる。C（このスライスで key の扱いも直す）は、課金と監査の 2 つの仕組みを 1 つの PR・1 つの審査に載せ、issue #694 の Q2=A が避けた形になる。D（今の設計のまま進め、穴は後から直す）は、実装 PR が既定の `max_host_calls` で合計約 1.1 GB（審査の見積もり。計測はしていない）まで伸びうる監査の buffer を main に新たに作るので、マニフェストに反しうる（原則 1・3 の悪化）。
  - **実装範囲の読み足し**: triple を出すのは `print` / `input` / `now` / `exit` の 4 つで、上の実装範囲・観測される変化・受入基準の「5 つ」は、この 4 つと読む。`env`（tree の `apply_env`、VM の `exec_builtin` の `"env"` の腕）には flush・発番・triple の積み込みを足さず、今の main のまま（課金も変えない）にする。上の実装範囲の `env` に固有の規則（resource の `key`、`arguments` の key の Identifier 1 要素、response body の `env` の値と Secret class の畳み方、capability `environment`）は、fix-env-key-audit-bytes が key の byte の扱いと一緒に使う設計として残す（このスライスでは実装しない）。triple の共有の組み立て関数は `env` の分岐を持たずに作ってよい。PR #693 の差分（`685d662`）を載せ直すときは `env` の腕を除く。
  - **受入基準の読み足し**（ID は変えない）:
    - AHB-AT-01: environment の grant と `env` の呼び出しを除いた 4 つで確かめる。加えて、Environment を grant した `env("K")` の呼び出しは triple を出さない（`HostCallStarted` が増えない）ことを確かめる。
    - AHB-AT-02: 未 grant で呼ぶのは 4 つ。上の「依存の done の後の確かめ直し」の項の読み足しのうち `env`（未 grant・grant して無い key・key の fuel で止まる呼び出し）は、triple を出さないことと、関数本体の中の繰り返しで `BudgetExceeded(HostCalls)` で止まること（件数の上限は fix-context-host-call-charge の CHC-AT-01 のまま）を確かめる形に読む。`env` の引数が `Str` でない呼び出しが triple を出さないことはそのまま確かめる。
    - AHB-AT-04: `env` の response body と Secret class の env の値の非露出は fix-env-key-audit-bytes の受入基準へ移し、このスライスでは確かめない（`print`・`input`・`now` の形と既定の `Omitted`、allow-list の `Revealed` はそのまま）。
    - AHB-AT-05: `audit_cases` に足すケースは 4 つを Allow で呼ぶもの（`env` を Allow で呼ぶケースも足してよいが、tree と VM とも triple を出さないことの一致を見る）。
    - 計測（PR 本文に書くもの）: 上の「依存の done の後の確かめ直し」の項の計測から `env("K")` に替えたものを外し、`now()`・`input()` で測る。
  - **触る trust boundary と脅威の読み足し**: B5（TM-011・TM-010）と B2 のまま。TM-011 で triple を残すのは 4 つで、`env` は逸脱一覧の行に残る。TM-010 の secret の env の値の畳み方は fix-env-key-audit-bytes へ移る。
  - **done PR で行う逸脱一覧の更新の読み足し**: 「fs 以外の host call（…）は host-call triple を出さない」の行を、`env`（延期先 fix-env-key-audit-bytes）・登録 host function・import resolver の行に直す（上の「done PR で行う逸脱一覧の更新」の延期先に fix-env-key-audit-bytes を足す）。`env` の key の行は fix-env-key-audit-bytes の done まで残す。
  - **想定の変更規模**: `src/` 約 500〜600 行（上の約 600〜650 行から、tree と VM の `env` の 2 箇所と `env` の payload の組み立てが減る）、触る仕組みは監査の buffer への積み込み 1 つ、受入基準 5（AHB-AT-01〜05）。
  - **fix-env-key-audit-bytes の設計への申し送り**（選択 A の中身で、新しい選択肢ではない）: fix-env-key-audit-bytes は `lineage` のあるスライスなので、これ以上分けない前提で「触る仕組みは 1 つ」（[開発ループ手順書](loop-runbook.md) §14.1）に収まる直し方をその設計 PR の判断の候補に出す。課金の変更が要る直し方を出すなら、issue #694 の Q2=A（課金と監査を 1 つの審査に載せない）との関係をその候補に書く。

#### audit-import-resolver-scope 実装スライス（`Engine::link` の import resolver の呼び出しで host-call triple を出す）

> 状態: **未実装**（設計のみ。本小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。逸脱一覧の「`env`、登録 host function、import resolver の host call は host-call triple を出さない」の行のうち、import resolver の分を解消する。§8 規則3（「import resolverを含むhost request」は lifecycle 3 event）を、facade の `Engine::link` が呼ぶ resolver に当てる。最初の設計 PR #770 で判断役が Q1〜Q4 = A を選び、その審査で疑いが 3 件出て PR を閉じた（https://github.com/kamonabe1927/Tsumugi/pull/770#issuecomment-7748629380 ）。疑いを消す判断の候補 Q5〜Q7 を needs-design issue #772 に出し、判断役が Q5〜Q7 = A を選んだ（issue #772。下の「決定記録」）。Q5〜Q7 を反映した設計し直しの PR #774 は、その審査で疑いが 1 件（link の stream の envelope の `timestamp` の出どころが定まっていない）と引き継ぎが 1 件（拒否された import の triple が出ない記録の取り残し）出て閉じた（https://github.com/kamonabe1927/Tsumugi/pull/774#issuecomment-7758262266 ）。それを消す判断の候補 Q8・Q9 を needs-design issue #775 に出し、判断役が Q8・Q9 = A を選んだ（issue #775）。本小節は 2 回目の設計し直しの PR #777 で、#774 の小節に Q8・Q9 を反映して書き直したものである。下の前提・実装範囲・受入基準は Q1〜Q9 = A の形で書いている。PR #777 の小節どおりの実装 PR #779 は、その審査で疑いが 1 件（UTF-8 でない source の `original_bytes` を測るために、課金より前の source を未課金・上限の確認なしで複製する）出て閉じた（https://github.com/kamonabe1927/Tsumugi/pull/779#issuecomment-7777329434 ）。このスライスの審査の疑いの 3 件目なので、needs-design issue #780 に前提の見直しの判断の候補 Q19 を出し、判断役が Q19=A を選んだ（issue #780）。3 回目の設計し直しの PR #781 で Q19=A を反映し、下の「triple」の項に「link の監査は source の byte を保持・複製しない」の規則と要約の型を、受入基準 AIR-AT-02 にその確かめを足した。Q1〜Q16 と後続 3 本は変えていない。

設計時点の事実（#770 で main `33ef94d` に対して確かめ、設計し直しで main `d4bb860` に対して確かめ直した。`33ef94d..d4bb860` で変わった `src/` は `src/eval.rs` だけで、下に挙げる `src/embedding.rs`・`src/engine.rs`・`src/audit.rs`・`src/builtin_core.rs`・`src/main.rs` の行は同じ。2 回目の設計し直しは main `8612f3c` で、`d4bb860..8612f3c` で変わったのは `CONTRIBUTING.ja.md`・`CONTRIBUTING.md` だけなので、行は同じである。timestamp と拒否の経路の事実（下の最後の 2 項）は main `8612f3c` で確かめた。探し方: resolver の呼び出しは `src/` を `.resolve(`・`read_chunk(`・`fn link` で grep して数え、`#[cfg(test)]` を除いた。resolver を grant して link するテストは、`tests/` と `src/` の `#[cfg(test)]` を `.module_resolver(`・`caps_with(`・`.capabilities()` で grep し（`.module_resolver(` を包む helper（`src/embedding.rs` の `caps_with`・`ilg_link`・`lrb_link`、`tests/support/counting_resolver.rs` の `CountingResolver::capabilities()`）は、その helper を呼ぶテストまでたどった）、そのうち `module_resolver` を grant した `CapabilitySet` を `Engine::link` に渡し、かつ同じテストの関数で `.audit_sink(` を設定した Engine（sink の型は問わない。`SyncAuditSink` も含む）を使うものに絞った（main `8612f3c` で確かめ直した。#777 のレビュー（Gemini）の指摘を受けて、`InMemoryAuditSink`・`run_audited` の絞り込みで `SyncAuditSink` の経路を落としていたのを直した。#777 のレビュー（9b09b09 への指摘 1）を受けて、`tests/` だけを `.module_resolver(` で探して `src/` の `#[cfg(test)]` と helper 経由の grant を落としていたのを直した）。`Engine::link` を呼ぶ host は `src/` を `.link(`・`build_for_link`・`audit_sink(` で grep した。`execution_id` の重複の検査は `src/` を `execution_id` で grep した。探し方はどれも文字列の形の 1 種類なので、マクロや別名の経由で呼ぶ箇所や、上に挙げていない helper を経由して resolver を grant する箇所が残りうる）:

- production で `ModuleResolver::resolve` を呼ぶのは `Engine::resolve_module_imports`（`src/embedding.rs:1508-`、呼び出しは `:1556-1569`）だけで、`ModuleSource::read_chunk` を呼ぶのは `read_module_source`（`src/embedding.rs:1709-`）だけである（`src/capability.rs:3849`・`:4074` はテスト）。どちらも `Engine::link` → `link_inner`（`:1325-`）→ `resolve_import_graph`（`:1452-`）の中にある。scheduler の handle の経路（`src/engine.rs:1079` の `link_graph`）も、`build_for_link` で作った sink の無い facade の `Engine` の `link` を呼ぶので、同じ関数を通る。
- resolver の呼び出しは import 文 1 つごとに 1 回で、既解決の module（同じ `ModuleId`）でも `resolve` と `read_module_source` を呼んでから hash を照合し、既解決なら課金せず `continue` する（`:1556-1598`）。1 回の `resolve` の後、source を 64 KiB の chunk で `Eof` まで読む（`read_module_source`、chunk ごとに `read_chunk` 1 回）。`call_id` は link の中の局所の `u64`（`resolve_import_graph` の `let mut call_id: u64 = 0`）で、`resolve` と各 `read_chunk` の前に 1 ずつ増やし、`link_call_context` で adapter に渡す。監査とは結びついていない。
- `Engine::link` は監査の event を出さず、sink を参照しない（`link_inner` は `self.config.audit_sink` を読まない）。監査付きの実行（`run_audited_inner`、`src/embedding.rs:2613-`）は link 済みの `LinkedScript` を受け取り、`ExecutionStarted` を出すのはその中（`:2695-`）である。run は resolver を呼ばず、`LinkedScript` が持つ module source から展開する（`prepare_program`、`:3364-`）。よって今の resolver の呼び出しは、どの execution の journal の外にもある。同じ `LinkedScript` は何度でも run できる。
- link の台帳（`BudgetLedger::new(request.budget, …)`、`link_inner`）は source・import の count・bytes と AST node を課金するが、resolver の呼び出しを `HostCalls` に数えない。resolver の呼び出しの回数は import 文の数で決まり、import 文は課金済みの source（`max_source_bytes`）の中にしか書けないので、source の予算で有界である。
- `LinkError` は `#[non_exhaustive]`（`src/embedding.rs:1131`）。`LinkRequest` は公開の field `operation_id: ExecutionId` を持つ（[組み込みAPI仕様](embedding-api.md) §5。今は resolver にも監査にも使っていない）。
- `EffectStatus` は `None` / `Committed` / `Unknown`（`src/audit.rs:123-130`）で、fs の読み取りの成功は `None` を使う（`src/builtin_core.rs:1570-1583` 付近）。`host_effects_may_remain` は `effect_status` が `None` でない `HostCallFinished` だけで立つ（`src/builtin_core.rs:1824`）。
- resolver を grant して link し、sink を持つ Engine を使うテストは `tests/vm_parity.rs`・`tests/differential.rs` と `src/embedding.rs` の parity の部品（`side_full`、`:9405-`。`InMemoryAuditSink` と、n 回目の submit で失敗させる `ScriptedAuditSink` を link と run で同じ Engine に持たせる）と、`src/embedding.rs` の `#[cfg(test)]` の C6・ILG・LRB の link のテスト群の 4 か所である（main `8612f3c`）。`tests/vm_parity.rs` は `run_context`（resolver の grant `:503`、sink `:448`、link `:561`、run `:575`）・`link_linked` と `run_tree_linked`（grant `:2321`、sink `:2368`、link `:2382`、run `:2468`）・`run_audited_case`（grant `:4758`、sink `:4658`、link `:4776`、run は `policy(77)`）、`tests/differential.rs` は `link_import_graph` と `run_tree_import_graph`（grant `:1040`、sink `:1044`、link `:1062`、run `:1082`）・`ilg_at_05_graph_expansion_charge_parity`（grant `:1427`、sink `:1432`、link `:1450`、run `:1462`）・`fbcc_runs`（grant `:3461`、sink `:3472`、link `:3490`、run `:3504`）・`fbcc_link`（grant `:3755`、sink `:3759`、link だけ `:3781`）である。`src/embedding.rs` の C6・ILG・LRB の link のテスト群は、どれも `SyncAuditSink` の Engine で、`caps_with`（`:7551-7556`）で resolver を grant し、link の `operation_id` は `op_id()`（`:7547-7549`、値は 1）である。link だけのもの: `cap_at_16_import_with_resolver_resolves_at_link`（`:7594`）・`cycle_a_b_a_reports_chain`（`:7613`）・`self_cycle_a_a_reports_chain`（`:7636`）・`depth_exceeded_reports_limit`（`:7656`）・`unregistered_mount_is_denied`（`:7685`）・`malformed_specifier_is_resolve_error`（`:7705`）・`pre_link_cancel_is_cancelled_call_0`（`:7726`）・`same_id_different_hash_is_resolve_error`（`:7748`）・`non_utf8_module_is_invalid_module`（`:7790`）・`resolver_contract_violation_is_resolve_error`（`:7810`）・`import_graph_is_populated_and_hash_deterministic`（`:7830`）と、`lrb_link`（`:8394-`）を使う `lrb_at_01_each_limit_boundary`（`:8428`）・`lrb_at_02_root_charge_and_denied_order`（`:8487`、`:8517` でも直接 grant）・`lrb_at_03_cache_hit_and_charge_before_parse`（`:8546`）。link のあとに同じ Engine で run するもの: `emb_at_05_run_does_not_call_resolver`（`:7866`。link `:7884`、run `:7898` の execution_id は `NonZeroU128::MIN`。root は import 0 件）・`emb_at_05_compile_and_link_call_no_resolver_stdio_or_callback`（`:7954`。grant `:7982`、sink `:7972-7976`、link `:8023`、run `:8037` は `ilg_request()`）と、`ilg_link`（`:8056-8068`）・`ilg_link_mem`（`:8071-8074`）で link して `ilg_request()`（`:8076-8085`、execution_id は `NonZeroU128::MIN`）で run する `ilg_at_02a_run_uses_in_memory_module_without_resolver_calls`（`:8109`）・`ilg_at_02b_run_executes_link_time_content_after_rewrite_or_delete`（`:8135`）・`ilg_at_03d_reuse_skips_expanded_and_retries_after_runtime_error`（`:8173`）・`rig_at_04_run_for_repl_reads_only_the_link_graph`（`:8207`）・`ilg_at_03e_hash_mismatch_fails_in_link_phase_without_poison`（`:8295`）・`ilg_at_05_graph_expansion_charges_source_import_and_record`（`:8347`）。`SyncAuditSink` は空でない batch に常に `Ack` を返し envelope を捨てる（`src/audit.rs:2390-2401`）ので、これらのテストの期待値（`LinkError` の variant・resolver の呼び出し回数・出力・usage）は本スライスで変わらない。`tests/engine_api.rs:222`・`:302` と `tests/scheduler_api.rs:1810`・`:1877`・`:1906`・`:1944`・`:2101` は `CountingResolver::capabilities()`（`tests/support/counting_resolver.rs:63-67`）で resolver を grant するが、`ExecutionContext::set_capabilities` で scheduler の handle の経路（sink の無い Engine）に渡すので対象外である。`tests/differential.rs:2151`・`:2159`（`tree_poll_ok`）と `tests/vm_parity.rs:3908` は sink を持つが link に `CapabilitySet::empty()` を渡すので resolver を呼ばず、対象外である。`tests/scheduler_api.rs:2056` は resolver を grant するが scheduler の handle の経路（sink の無い Engine）である。
- sink を持たない `Engine` を作るのは crate 内の `EngineBuilder::build_for_link`（`src/embedding.rs:471-474`、`pub(crate)`）だけで、呼ぶのは scheduler の handle の経路（`src/engine.rs:1108`）だけである。CLI は `cli_engine()`（`src/main.rs:280-284`）と REPL の build（`:560`・`:829`）で `SyncAuditSink` を設定して build し、その Engine の `engine.link` を呼ぶ（tree の file/stdin `:378-380`、tree の REPL `:642-650`、VM の REPL `:905-911`、VM の file/stdin `:1019-1029`）。CLI の 4 経路はどれも `LinkRequest.operation_id` に固定の `NonZeroU128::new(1)` を渡す（`:375`・`:638`・`:904`・`:1018`。REPL は submission ごとに同じ 1）。`src/main.rs:270-274` の doc は「この sink に envelope は届かない」と書く。CLI の run は監査を通さない（冒頭の逸脱一覧の「CLI（tree の file/stdin・…）は sink を設定して build するが、実行は監査を通さない」の行）。
- `SyncAuditSink::submit`（`src/audit.rs:2390-2401`）は空でない batch に常に `Ack` を返し、`Pending` を返さない（空 batch は `Failed(Protocol)`）。よって CLI の link の stream が失敗しうるのは journal の拒否（`append_normal` の `max_events`・byte の上限。`src/audit.rs:1870-`）だけで、既定の `AuditBudget`（`:1362-1373`、`max_events` 100,000・`max_encoded_bytes` 16 MiB）では import 文が数万に届かないと起きない。
- CLI の link の失敗の表示: file/stdin は `print_link_error`（`src/main.rs:491-529`）で表示して終了コード 1（tree `:318-321`、VM `:1023-1029`）。`print_link_error` は知らない variant を `other =>` の `リンクエラー: {:?}` で表示する。REPL は `report_repl_link_error`（`:708-`）で、`InternalFailure` だけ診断を出して `exit(70)`、それ以外は表示して次の入力へ進む。[組み込みAPI仕様](embedding-api.md) §12 の表は `AuditFailure` / `InternalFailure` を file/stdin 70・REPL「session終了、context破棄」とする。
- `src/main.rs` の `asr_at_03_cli_paths_emit_no_audit_events_while_public_entry_reaches_max_events`（`:1218-`）は CLI の内部関数に `InMemoryAuditSink` を持つ Engine を渡して `sink.len() == 0` を確かめるが、script（`asr_at_03_script`）に import が無いので、本スライスの後も 0 件のまま変わらない。
- `LinkRequest.operation_id` の doc は「resolver へ渡す相関 ID」（`src/embedding.rs:1081`）で、[組み込みAPI仕様](embedding-api.md) §5 の型の定義も同じ field を持つ（一意性の約束は無い）。run の `execution_id` には §7.1「`execution_id`はhostが一意に生成して渡し」（本仕様 §7.1）がある。`src/` に `execution_id` の重複を検査するコードは無い（run どうしも host の約束に依る）。§10 は「sinkは`(execution_id, sequence)`をidempotency keyとして重複を除去する」と定める。
- run の監査付きの経路は sink の `Pending` を execution の `Yielded(AuditBackpressure)` にして resend で待ち、cancel・deadline と `AUDIT_BACKPRESSURE_MAX_RESENDS`（`src/embedding.rs:3842`、「deadline が効かない構成」の backstop）で終わらせる。`LinkRequest`（`:1079-1089`）は `operation_id`・`capabilities`・`budget`・`cancellation` だけを持ち、clock も execution も持たない（[組み込みAPI仕様](embedding-api.md) の逸脱一覧の「`Engine::link` が link の途中で deadline を判定しない」の行）。evaluator の無い経路で `Pending` を ticket の cancel と `AuditFailure::Sink` で fail-closed にした先例が audit-vm-triple-b の小節にある。テストの sink `ScriptedAuditSink` は `PendingThenAck` の応答を持つ。
- envelope の `timestamp`: run の監査付きの経路は `request.clock.now().as_nanos()` を 1 回だけ読み、その execution の全 envelope に同じ値を使う（`src/embedding.rs:2677-2681`、コメント「全 envelope で同一値を使う」）。この値は unix 時刻でなく request の monotonic tick で、冒頭の逸脱一覧の §7.1 の行（「envelope の `timestamp.unix_nanoseconds` に…request の monotonic tick を流用」）が記録している。`HostTimestamp` は `unix_nanoseconds: i128` だけを持ち、Option ではない（`src/audit.rs:61-66`）。`src/` に `AuditClock` という型・trait は無い（`git grep AuditClock -- src` は 0 件）。production で `HostTimestamp` を作るのは上の run の 1 か所だけで（`git grep "unix_nanoseconds:" -- src`。ほかは `src/audit.rs` のテストと `src/record.rs:432` の固定値）、`LinkRequest` は clock を持たない（上の項）。§7.1 は `timestamp` を順序の正本としない（順序の正本は `sequence`）。backend の比較の `normalize_for_conformance` は envelope の `timestamp` を除く（本仕様 §3、`docs/determinism-and-audit.md:185`）。
- 拒否の経路: resolver 未 grant は、script に import があれば resolver を呼ばずに `Err(LinkError::Denied(resolver_absent_denial()))` を返す（`src/embedding.rs:1350-1357`）。mount 未登録は、`resolver.knows_mount` が偽なら `resolve` の前に同じ `Denied` を返す（`:1695-1700`）。どちらも resolver を呼ばない。main の link は envelope を 1 件も出さない（上の項）ので、拒否された import の triple が無いのは main に前からある状態で、冒頭の逸脱一覧の「`env`、登録 host function、import resolver の host call は host-call triple を出さない」の行が覆っている。
- 課金より前の source と監査の値（3 回目の設計し直しで main `88b14c0` に対して確かめた。`8612f3c..88b14c0` で `src/`・`tests/` は変わっていないので、上の行番号は同じ。閉じた実装 PR #779 の head `b492e9a` は `git show b492e9a:<path>` で読んだ。探し方: `src/embedding.rs` の `link_inner` を `read_module_source`・`charge_source`・`from_utf8` で、`src/audit.rs` の `cbor` を `fn measure`・`fn utf8_len`・`fn encoded_len`・`struct SizeOut`・`struct Utf8Ref` で、`b492e9a` の triple の組み立てを `ImportResolveResult`・`to_vec` で grep した。文字列の形の 1 種類なので、別名の経由で source を写す箇所が `b492e9a` に残りうる）: main の `link_inner` は `read_module_source`（`src/embedding.rs:1577`）→ `sha256`（`:1580`）→ 既解決の `continue`（`:1583-1588`）→ `charge_source`・`charge_import`（`:1592-1598`）→ `std::str::from_utf8`（`:1601`）の順に進み、課金より前に未課金で持つ source は連結した `bytes` の 1 本だけである（「課金前に全部読む」こと自体は [Capability Model仕様](capability-model.md) の逸脱一覧の既存の穴）。`b492e9a` は `resolve_and_read` の直後・課金より前に `emit_triple` を呼び（`src/embedding.rs:1600-1614`）、`ImportResolveResult::Read(&'a [u8])`（`src/builtin_core.rs:2088-2096`）で source の byte を triple の組み立て（`import_resolver_host_call_triple`、`:2104-`）へ渡す。UTF-8 でないときは `measure(&AuditValue::Scalar(AuditScalar::Bytes(bytes.to_vec())))`（`:2167`）で source 全体を未課金・上限の確認なしで複製し（#779 の審査の疑い）、UTF-8 のときは借用の `crate::audit::cbor::utf8_len`（main の `src/audit.rs:3265`、`Utf8Ref`（`:3203-3211`）を `measure` する）で測り複製しない。`b492e9a` の `HostError` の code は `link_error_audit_code`（`src/embedding.rs:1848`、戻り値は `&'static str`）を `to_string()` した `String` である。`measure`（main の `src/audit.rs:3260`）は `encoded_len`（`:3303`）で `SizeOut`（`:2687-`、長さを数えるだけで byte を保持しない `CborOut`）に encode するので、借用の値を測る限り source の大きさに比例する確保をしない。`AuditScalar::Bytes` の encoding は `tagged(out, 5, 1)` と byte string（`bytes`、`:2770-2773`、header は長さで 1・2・3・5・9 byte）で（`:3073-3076`）、`AuditValue::Scalar` の `tagged(out, 0, 1)` が外に付く。main に `&[u8]` を借りて `AuditScalar::Bytes` として encode する型は無い（`Utf8Ref` の byte 版が無い）。

- **前提**: depends_on の audit-host-boundary-scope は done（triple の共有の組み立て・flush・発番の経路と、`CapabilityDecision` の rule の規則を使う）。B-2 の行の不変条件（triple を出す host call は、その前に `max_host_calls` に数えられている）は、evaluator の buffer（関数本体の中で soft limit が効かない）が対象である。本スライスの link の journal は evaluator の buffer を通らないので、Q4=A のとおり resolver の呼び出しを `max_host_calls` に数えず、journal の予算（§11 の `max_events`・byte）と、resolver 1 回ごとの submit で有界にする。link の stream は sink の `Pending` を待たない（Q5=A）ので、link の中に sink を待つ時間は無い。
- **実装範囲**（Q1〜Q7 = A。tree と VM は同じ `Engine::link` を通り、CLI は同じ `Engine::link` の呼び出し側なので、触る仕組みは link の監査 1 つ）:
  - **link の監査 stream（Q1=A）**: sink を持つ `Engine` の `Engine::link` は、import を解決するとき（resolver を 1 回以上呼ぶとき）、`LinkRequest.operation_id` を `execution_id` にした journal を開き、最初の `resolve` の前に `ExecutionStarted`（sequence 0、`mode: Live`、`budget` は `request.budget`、`capability_policy_hash` は `request.capabilities` の ID、`source_hash` は root、`backend` は run の監査付きの経路と同じく Engine の `config.backend`（Q10=A。`Engine::link` は backend の不一致を `LinkError::BackendMismatch` で拒否するので、link を行った Engine の backend である）。`engine_version` と `mode` も run と同じ組み立て）を append して submit し、`Ack` を受けてから resolver を呼ぶ。`Ack` でなければ resolver を呼ばない（下の「監査の失敗」）。resolver を呼ばない link（import 0 件、resolver 未 grant の `Denied`、engine・revision・backend の不一致、step 0 の cancel、root の課金の超過）は stream を開かず、今のまま event を出さない。sink の無い Engine（`build_for_link`。呼ぶのは scheduler の handle の経路だけ）は今のまま event を出さない。CLI の Engine は `SyncAuditSink` を持つので、import を含む CLI の link は stream を出す（下の「CLI」）。
  - **triple（Q2=A）**: `resolve` 1 回ごとに `HostCallStarted` → `CapabilityDecision` → `HostCallFinished` の 1 組を、operation_id・call_id を 0 から振り直した link の journal の中の番号で出す。同じ `resolve` に続く `read_chunk` の列はその 1 組に含め、`HostCallFinished` は `Eof` まで読み終えた時点（または読み取りの失敗の時点）で出す。`CapabilityDecision` は Allow で、resource は `capability` = `module_resolver`・`action` = `import`・`rule_id` = `capability-granted` の 3 つの Identifier に、認可した資源の identity として `specifier`（正規化済み specifier、Identifier）を足した 4 つにする（Q12=A。fs の `path`・`env` の `key` と同じく resource に資源を置く。正規化済み specifier は `@mount/component…` の論理名（`src/module.rs:42-52`、`ModuleId` と同じ文字列）で、§9.1 の表の module logical name = Identifier に当たり、Path ではない）。request は `function` = `resolve`、`arguments` は importer が root のとき `[specifier]` の 1 要素、それ以外は `[specifier, importer]` の 2 要素（specifier は正規化済み specifier、importer は importer の `ModuleId`、どちらも Identifier。root の importer を `Null` で埋めない。Q13=A。index 0 は常に specifier）、`body` は `Omitted`、`HostCallStarted.request_bytes` は 0（Q4=A で resolver の request の byte を課金しないので、先例の「課金に使った byte 以外は 0」。Q14=A）。response は成功なら `Success` / `effect_status = None`、`body` は `Omitted { class: Body, original_bytes }`、`response_bytes` は読んだ byte 長。`original_bytes` は §9.1 どおり redaction 前の値の §9.2 encoding の長さ（CBOR header 込み）で、読んだ source を、UTF-8 として正しいときは `AuditScalar::Utf8`、そうでないときは `AuditScalar::Bytes`（`src/audit.rs:226-238`）にした値の encoding の長さである。`response_bytes`（読んだ生の byte 長）とは別の量である（Q15=A。`src/builtin_core.rs` の先例と同じ定義）。`resolve`・`read_chunk` の adapter の失敗と chunk の契約違反は `HostError` / `effect_status = None` / `error_code` = `LinkError` に写した code。`HostError` のときの `response_bytes` は 0、`body` は `Omitted { class: Body, original_bytes: 0 }`（途中まで読んだ byte は script に渡らず、課金もしないので載せない。Q14=A）。**cancel・deadline・budget（Q16=A）**: adapter の `Control(Cancelled)`（`src/embedding.rs:1847`）と chunk の取得前の cancel（`read_module_source` の `:1721-1723`）で終わる `resolve` の triple は、`HostCallFinished` を `HostCallOutcome::Cancelled`（§7.2、`src/audit.rs:110-118`）/ `effect_status = None` / `error_code = None` で閉じる（resolver は読み取りだけで外部効果を持たないので、§6.1 の「cancel が外部効果開始前なら `Cancelled/None`」に当たる。main では `HostCallOutcome::Cancelled` を出す production の経路が無く、本スライスが最初の経路になる）。adapter の `Control(DeadlineExceeded)`（`:1848`）は `HostError` / `effect_status = None` / `error_code` = `ErrorKind::DeadlineExceeded.as_str()`（`deadline_exceeded`、`src/error.rs:180`）と直接書く（`link_failure_outcome`（`src/engine.rs:1137-1203`）は `LinkError::DeadlineExceeded` を `TsumugiError` に写さず `ExecutionOutcome::DeadlineExceeded` を直接返すので、この code は下の「終わり方」の Q11 の写像からは出てこない）。adapter の `Control(BudgetExceeded)`（`:1849`）は `HostError` / `effect_status = None` / `error_code` = Q11 の写像（`control_stop_to_error`）で得た `TsumugiError` の `ErrorKind::as_str`（budget の kind）。cancel の triple の `response_bytes`・`body` は、値の無い response として `HostError` と同じく 0 と `Omitted { class: Body, original_bytes: 0 }` にする（Q14=A の先例の適用）。Terminal は下の「終わり方」のとおり `Cancelled`・`DeadlineExceeded`・`BudgetExceeded(resource)`。`resolve` を呼んだのに `Eof` にも読み取りの失敗にも着かずに link が終わる場合も、その `resolve` の triple を必ず閉じてから Terminal を出す（ただし panic は除く。下の「終わり方」の「panic のとき」のとおり、panic した `resolve` の triple は本スライスでは出さない）。chunk の取得前の cancel は上の `Cancelled` で、`resolve` が返した id が正規化済みの id と違う `internal_resolver_fault`（`:1572-1574`）は `HostCallFinished` を `HostError` / `effect_status = None` / `error_code` = `LinkError` に写した code で閉じる。mount 未登録の `Denied`（`normalize_specifier`）・cycle・depth・cancel で resolver を呼ばない import には triple を出さない。各 triple は積んだらすぐに submit し、`Ack` を受けてから次へ進む（link は同期で、evaluator の buffer を使わない）。**link の監査は source の byte を保持・複製しない。値は要約からだけ作る（Q19=A）**: `resolve` 1 回（続く `read_chunk` の列を含む）の結果を triple の値へ写すのは、要約を作る関数 1 つ（link の監査に 1 つだけ。以下「要約の関数」）だけにする。要約の関数は、`resolve_and_read` の結果（読み終えた source の借用、または `LinkError`）を受け取り、source の byte も、source を借りる参照・lifetime も持たない要約の型（例えば `ImportResolveSummary`。`pub(crate)`）を返す。要約の型が持つのは outcome（`Success`・`HostError`・`Cancelled`）・`error_code`（`HostError` のときの安定 code。`link_error_audit_code` が返す `&'static str` のまま持つ）・`response_bytes`・UTF-8 かどうか・`original_bytes` の値だけで、`Copy` かつ `'static` の型にする（`Vec<u8>`・`String`・`Box` などの所有する buffer と、借用の field を持てないことを型で保つ）。triple の組み立ての関数（`src/builtin_core.rs` の共有関数の resolver の分岐）は、引数に要約を取り、source の `&[u8]`・`&str` を取らない（`b492e9a` の `ImportResolveResult::Read(&'a [u8])` の形を採らない）。要約の関数は source を借用で読むだけで、source の大きさに比例する確保（`to_vec`・`String`・`Vec` への写し）をしない。`original_bytes` は Q15 の定義（`AuditScalar::Utf8`・`AuditScalar::Bytes` にした値の §9.2 encoding の長さ、CBOR header 込み）の値のままにする。UTF-8 のときは `b492e9a` と同じ `crate::audit::cbor::utf8_len` の値、UTF-8 でないときは `AuditValue::Scalar(AuditScalar::Bytes(..))` を `measure` した値と同じ値を、source を写さずに求める（`Utf8Ref` と同じ形の借用の型（`&[u8]` を `AuditValue::Scalar(AuditScalar::Bytes)` として encode する型）を `SizeOut` で `measure` するか、長さから header を足して計算する。どちらでも値は同じで、AIR-AT-02 で確かめる）。要約の関数を呼ぶのは link の stream を開いた link だけで、sink の無い Engine・stream を開かない link では呼ばない（今の main の link の確保と走査を変えない）。要約は課金より前に作る（triple は `resolve` の直後に積む）ので、課金前の source を借用で 1 回走査すること（UTF-8 の判定）は残る。これは main の `sha256`（課金前の 1 回の走査）と同じ種類で、未課金で持つ source は main と同じ 1 本のまま増やさない。課金の順と値は main のまま変えない（既解決の `continue` は課金しない、初回は UTF-8 検証・parse より前に `charge_source`・`charge_import`）。本スライスは「課金前に全部読む」既存の穴（[Capability Model仕様](capability-model.md) の逸脱一覧）を直さず、その行は残す。
  - **終わり方**: link の結果が決まったら `Terminal` を 1 件 append して submit する。`Ok` は `TerminalOutcome::Completed`、`Err` は `LinkError` を §7.2 の `TerminalOutcome` へ写す（`Denied` → `Denied`、`Cancelled` → `Cancelled`、`DeadlineExceeded` → `DeadlineExceeded`、`BudgetExceeded` → `BudgetExceeded(resource)`、`InternalFailure` → `InternalFailure`、それ以外 → `LinkError`）。`import_graph_hash` は `Ok` なら graph hash、`Err` なら `None`。**`Terminal.error`（Q11=A）**: error terminal（`Denied`・`LinkError`・`BudgetExceeded`）だけ `Some(Full)` にし、`LinkError` を scheduler の handle の経路の `link_failure_outcome`（`src/engine.rs:1137-1203`）と同じ写像で `TsumugiError` にしてから、run の `audit_error_payload_from`（`src/embedding.rs:4086-4117`）と同じ field の規則で組む（`code` = `message_id` = `ErrorKind::as_str`、`module_id` None、trace は空。`Denied` → `capability`、`Resolve`・`InvalidModule`・`Cycle`・`DepthExceeded` → `import`、`BudgetExceeded` → budget の kind、それ以外の variant → `internal`）。`link_failure_outcome` が組む message の本文は載せず、kind だけを使う（§9.1 の「安定 `ErrorCode`・`message_id` だけ」）。`Completed`・`Cancelled`・`DeadlineExceeded`・`InternalFailure` の Terminal の `error` は None。Terminal は run と同じく `fit_terminal_envelope` を通す。`usage` は link の台帳の usage、`context_committed` は `false`、`host_effects_may_remain` は §13 AUD-024 の規則のまま（resolver の triple は `effect_status = None` なので `false`）。Terminal の submit が `Ack` でなければ、link の結果を捨てて `Err(LinkError::AuditFailed { failure })` を返す（下の「監査の失敗」）。**panic のとき**: Started の ack の後の本体（resolver・`ModuleSource` の呼び出し、hash の照合、parse、triple の組み立てと submit）で panic したときも Terminal を出す。`run_audited_inner`（`src/embedding.rs:2791-2830`。journal・delivery は外の `&mut` で、捕捉した panic は `ExecutionOutcome::InternalFailure` にしてから Terminal を組む）と同じく、journal を本体の外（`Engine::link` の側）に置いたまま、本体を `catch_host_unwind` で包む。panic を捕捉したら `Terminal(InternalFailure)`（`import_graph_hash = None`、`usage` は link の台帳の usage、`host_effects_may_remain` は上と同じ規則）を append して submit し、そのあと `Err(LinkError::InternalFailure { fault_id, safe_message })`（今の `Engine::link`、`:1315-1322` と同じ値）を返す。その Terminal の append・submit が失敗したときは下の「監査の失敗」に従い `Err(LinkError::AuditFailed { failure })` を返す。このとき、panic した `resolve`・`read_chunk` の呼び出しの triple は出さない（triple は adapter の呼び出しの後に積む（範囲外の A-1 の項）ので組まれず、本スライスは閉じない）。§8 規則3 の「import resolverを含むhost request」の lifecycle 3 event に対する取り残しで、done PR で逸脱一覧に残し（下の「done PR で行う逸脱一覧の更新」の (4)）、後続の audit-link-panic-triple で直す（PR #777 の審査の引き継ぎ）。Started の append・submit より前の panic（stream を開く前）は、今のまま Terminal を出さず、`Engine::link` の外側の `catch_host_unwind` で `LinkError::InternalFailure` を返す。
  - **envelope の `timestamp`（Q8=A）**: link の stream の全 envelope（Started・triple・Terminal、emergency slot の Terminal も）の `timestamp` は固定値 `HostTimestamp { unix_nanoseconds: 0 }` にする。link の stream は時刻を持たず（`LinkRequest` に clock が無い）、0 は「時刻なし」を表し、unix epoch の時刻を表さない。実装は link の中で `SystemTime`・`Instant`・CLI の clock（`src/main.rs` の `SystemMonotonicClock`）ほか、どの時刻も読まない。`timestamp` は順序の正本ではない（§7.1）ので、sequence と idempotency key `(execution_id, sequence)` には影響しない。run の stream の `timestamp` は今のまま変えない。
  - **監査の失敗（Q3=A・Q5=A）**: link の stream の append・submit が失敗したら、それ以降 resolver を呼ばず、submit もせず、`Err(LinkError::AuditFailed { failure })`（新しい variant。`failure` は `AuditFailure`）を返す。失敗には次の 2 つを含む。(1) journal の拒否と、sink の `Failed`（`failure` は run の監査付きの経路と同じ写像）。(2) sink の `AuditSubmit::Pending(ticket)`: link の stream は §10.2 の backpressure を使わず、`Pending` を受けたら `ticket.cancel()` して待たずに `failure = AuditFailure::Sink` で fail-closed にする（Q5=A。待ちを作らないので、待ちの上限も要らない）。Terminal の扱いは run の監査付きの経路と同じ（Started が `Ack` でなければ emergency slot の `Terminal(AuditFailure)` を journal に置き、それ以外は今の run と同じく Terminal を出さない。冒頭の逸脱一覧の A-1・B-1 の行と同じ差）。`Pending` の後は、emergency slot の Terminal も sink へ submit しない。
  - **id の約束（Q6=A）**: `LinkRequest.operation_id` と run の `execution_id` は別の stream で、本スライスは 2 つを結びつける field を足さない。host は run の Terminal の `import_graph_hash` と link の Terminal の `import_graph_hash` で突き合わせられる。link の stream を出す Engine（sink を持つ Engine）では、`LinkRequest.operation_id` を §7.1 の「`execution_id`はhostが一意に生成して渡し」の対象に入れる: run の `execution_id` とも、ほかの link の `operation_id` とも同じ値にしない。engine はこれを検査しない（run どうしの `execution_id` の重複も検査しない）。
  - **2 つの id が同じ値のとき**: 上の約束に反する。同じ値を渡す host では、同じ `execution_id` の stream が 2 本（どちらも sequence 0 の `ExecutionStarted` から）sink に届き、§10 の idempotency key `(execution_id, sequence)` のとおりに重複を除く sink は、後から届く stream の event を重複として落としうる（ack は返るので engine からは見えない）。本スライスの実装は、main で同じ値を渡すテストを違う値に直す（下の「既存テストへの影響」。`tests/vm_parity.rs:561`/`:575` と `:2382`/`:2468` は link に `policy(1)`、run に `NonZeroU128::MIN` でどちらも 1、`tests/differential.rs:1062`/`:1082`・`:1450`/`:1462`・`:3490`/`:3504` は link に `NonZeroU128::new(1)`、run に `NonZeroU128::MIN` でどちらも 1、`src/embedding.rs` の parity の部品 `side_full` の link は 1、`src/embedding.rs` の `emb_at_05_run_does_not_call_resolver`・`emb_at_05_compile_and_link_call_no_resolver_stdio_or_callback` と `ilg_link`／`ilg_link_mem` を使う ILG・RIG の 6 本（上の列挙）は link に `op_id()`、run に `NonZeroU128::MIN` でどちらも 1（`emb_at_05_run_does_not_call_resolver` は import 0 件で link の stream を開かないが、約束に揃えて直す）。探し方は上の「設計時点の事実」のテストの探し方（`module_resolver` を grant し、かつ sink 付きの Engine）で、そのうち link の `operation_id` と run の `execution_id` が同じ値のものを数えた）。
  - **CLI（Q6=A・Q7=A）**: (1) CLI の 4 経路の `operation_id` を、同じ Engine（= 同じ sink）に渡す link の中で違う値にする。process ごとに 1 から増やす値で振る（file/stdin は link 1 回なので 1、REPL は submission ごとに 1, 2, 3, …）。CLI の run は監査を通さないので、run の `execution_id` との衝突は無い。(2) `LinkError::AuditFailed` の表示と終了コードを embedding-api §12 の表の `AuditFailure` に合わせる: file/stdin は診断を出して終了コード 70、REPL は `InternalFailure` と同じく診断を出して session を終える（exit 70）。診断の文言は `AuditFailure` の原因の名前だけを出し、envelope の中身・path を出さない。(3) `src/main.rs:270-274` の doc を「link の stream は届き、run は届かない」に直す。(4) `SyncAuditSink` は `Pending` を返さず空でない batch に `Ack` を返すので、既定の `AuditBudget` の範囲では CLI の出力・終了コードは今と変わらない。
  - **目標の章の文の追加**（done PR で行う）: §8 の末尾の段落の後に「facade の `Engine::link` が resolver を呼ぶ link は、`LinkRequest.operation_id` を `execution_id` にした独立の stream（Started・host-call triple・Terminal）として記録する。run の stream には resolver の event を置かない」を足す。§7.1 の `execution_id` の文に「sink を持つ Engine の `LinkRequest.operation_id` も同じく host が一意に生成し、run の `execution_id`・ほかの link の `operation_id` と同じ値にしない」を足す。§10 の `Pending` の項に「link の stream は例外で、`Pending` を受けたら ticket を取り消し `AuditFailure::Sink` で fail-closed にし、§10.2 の backpressure を使わない（link には yield する execution も clock も無い）」を足す。[組み込みAPI仕様](embedding-api.md) §5 に `LinkError::AuditFailed { failure }`、「sink を持つ Engine の link は sink を呼ぶ」、`LinkRequest.operation_id` の一意性の約束を書き、同 §10 の表の Created/link の行の失敗 channel に監査の失敗を書き足し、同 §13.1 の表に 1 行（`LinkError::AuditFailed` の追加と、sink を持つ Engine の link が sink の失敗で `Err` を返すこと、`operation_id` の一意性の約束。壊れるもの: `LinkError` を表示や分岐に使う外部コードと、link と run に同じ id を渡す外部の host）を足す。`LinkRequest.operation_id` の doc（`src/embedding.rs:1081`）も同じ約束に直す。同じ §8 の文に「link の stream は時刻を持たず、envelope の `timestamp` は 0 で、0 は時刻なしを表し unix epoch の時刻を表さない」を足す（Q8=A）。
  - **done PR で行う逸脱一覧の更新**: (1) 「`env`、登録 host function、import resolver …」の行から import resolver を外し、代わりに拒否された import の行を残す（Q9=A。下の「拒否された import の行」）。import resolver の分は「すべて解消した」とは書かない。(2) 「CLI（tree の file/stdin・…）は sink を設定して build するが、実行は監査を通さない」の行に「import を含む link の stream は sink に届く」を書き足す。(3) §7.1 の「envelope の `timestamp.unix_nanoseconds` に…request の monotonic tick を流用」の行に、「link の stream（audit-import-resolver-scope）の envelope の `timestamp` は時刻を持たない固定値 0 で、時刻なしを表し unix epoch の時刻を表さない。解消先は `AuditClock` の注入、または link が clock を持つこと（fix-link-deadline-check で `LinkRequest` に clock を持たせる設計と合わせて決める）」を書き足す（Q8=A）。(4) (1) で import resolver を外すとき、panic した `resolve` の triple の分も残す: 「Started の ack の後に resolver・`ModuleSource` の呼び出しの中で panic した link は `Terminal(InternalFailure)` だけを出し、panic したその `resolve` の host-call triple を出さない（triple を adapter の呼び出しの後に積むため）。§8 規則3 に対する差。panic は `catch_host_unwind` で捕まえ `LinkError::InternalFailure` として host に返る。解消は audit-link-panic-triple」（PR #777 の審査の引き継ぎ）。実装の中で、ほかに目標と食い違う点が見つかれば行を足す。
  - **拒否された import の行**（Q9=A。done PR で逸脱一覧に残す文）: 「拒否された import は host-call triple を出さない。resolver 未 grant の `Denied`（`src/embedding.rs` の `link_inner`。resolver を呼ぶ前に返る）と、最初の `resolve` より前の mount 未登録の `Denied`（`resolve_module_imports` の `knows_mount`）の link は、link の stream を開かず envelope を 1 件も出さない（Started・Terminal も無い）。`resolve` の後の import で起きた mount 未登録の `Denied` の link は、Started・それまでの triple・`Terminal(Denied)` を出すが、拒否されたその import の triple（`CapabilityDecision` の Deny を含む）は出さない。§8 規則4「denyでもStarted/Finishedを両方出し」に対する差。どちらの拒否も resolver を呼ばず外部操作は起きない。拒否は `Err(LinkError::Denied)` として host に返る。解消は audit-import-resolver-deny」。行の内容は本スライスの実装後の挙動（AIR-AT-02 の場合分け）で、main の今の挙動（link は何も出さない）ではない。行番号は done PR の時点のものに直す。
- **範囲外**:
  - scheduler の handle の経路（`create_execution` の Link フェーズ）の resolver の監査。sink を持つ handle の経路が無いので、そのスライス（audit-yield-emission-engine-poll と同じ前提）で扱う。
  - resolver の呼び出しを `max_host_calls`・request/response の byte に課金すること（Q4=A。課金と監査を 1 つの審査に載せない、issue #694 の Q2=A）。
  - 既解決の module の再読み込み（import 文ごとに source を読み直す今の挙動）と、長さ 0 の chunk（[Capability Model仕様](capability-model.md) の逸脱一覧）・link の deadline（[組み込みAPI仕様](embedding-api.md) の逸脱一覧。fix-link-deadline-check）。本スライスは link の手順を変えない。link の stream で `Pending` を待つ形（backpressure と deadline）は、link が clock を持つまで入れない（Q5=A の採らなかった案 C）。
  - `operation_id`・`execution_id` の重複を engine で検査すること（Q6=A。採らなかった案 B）と、stream を見分ける鍵を envelope に足すこと（同 C）。
  - §8 規則5/6 の timing と §11 の atomic reserve（逸脱一覧の A-1 の行）。triple は adapter の呼び出しの後に積む。
  - record/replay（§6）での resolver の記録。
  - panic した `resolve` の host-call triple（PR #777 の審査の引き継ぎ https://github.com/kamonabe1927/Tsumugi/pull/777#issuecomment-7769562075 ）。Started の ack の後に resolver・`ModuleSource` の呼び出しの中で panic した link は、本スライスの後も `Terminal(InternalFailure)` だけを出し、その `resolve` の triple を出さない。AIR-AT-01..05 は panic の経路を含まない。§8 規則3 との差は、done PR で逸脱一覧に残し（上の「done PR で行う逸脱一覧の更新」の (4)）、後続のスライス audit-link-panic-triple（`slices.toml`、`todo`、`lineage = "audit-import-resolver-scope"`）で直す。panic した呼び出しの `HostCallFinished` の outcome・`error_code`（例えば `HostError` と `internal`）と、triple を adapter の呼び出しの前から積む形（A-1 の timing）との関係は、その設計 PR で決める。
  - 拒否された import の host-call triple（Q9=A）。resolver 未 grant の `Denied` と mount 未登録の `Denied` は、本スライスの後も triple を出さない（resolver 未 grant と、最初の `resolve` より前の mount 未登録では stream も開かない）。§8 規則4 の目標との差は、done PR で逸脱一覧に残し（上の「拒否された import の行」）、後続のスライス audit-import-resolver-deny（`slices.toml`、`todo`、`lineage = "audit-import-resolver-scope"`）で直す。resolver を呼んでいない Deny の request の形（specifier・importer の扱い）と、拒否で stream を開く条件は、その設計 PR で決める。
  - `AuditClock` の注入と、link に clock を持たせること（Q8=A の採らなかった案 B・C）。link の stream の `timestamp` は 0 のままにする。
  - 登録 host function（audit-host-function-scope）と `env`（fix-env-key-audit-bytes）。
- **観測される変化**: sink を持つ Engine で import を解決する `Engine::link` が sink を呼ぶようになり、`LinkRequest.operation_id` の stream が sink に届く。同じ sink で link と run を流す host・テストは、run の stream の前に link の stream を受け取る。sink の失敗・`Pending`・journal の拒否で link が `LinkError::AuditFailed` を返しうる。`LinkRequest.operation_id` に一意性の約束が付き、link と run（またはほかの link）に同じ値を渡す host は約束違反になる。CLI: import を含む link は `SyncAuditSink` に stream を送る（sink は envelope を捨てるので記録は増えない）。REPL の `operation_id` は submission ごとに変わる。CLI の出力・終了コードは、`AuditFailed` にならない限り今と同じで、`AuditFailed` になれば file/stdin は 70、REPL は session を終える。script の値・error・出力・fuel・heap・budget のカウンタと、run の stream の event は変わらない。link の stream の envelope の `timestamp` は 0 で、run の stream の `timestamp` は変わらない。版と audit schema（§7.2 の型）は変えない。
- **既存テストへの影響**: 上の事実の `tests/vm_parity.rs`・`tests/differential.rs`・`side_full` の 3 か所は link と run で同じ sink を使う（`src/embedding.rs` の C6・ILG・LRB の link のテスト群も同じ Engine の `SyncAuditSink` を使うが、envelope を捨てて `Ack` だけを返すので期待値は変わらない。そのうち link と run に同じ値を渡すものは下のとおり値だけを直す）。link の event が sink に入るので、sink の envelope を先頭から数える・`ScriptedAuditSink` の n 回目の submit で失敗させるテストのうち、import を含む fixture を使うものは期待値が変わりうる。実装 PR はこれらを `execution_id` で run の stream に絞る形に直し（期待する run の event は変えない）、直したテストを PR 本文に挙げる。そのうち link と run に同じ値を渡すテスト（上の「2 つの id が同じ値のとき」）は、先に link の `LinkRequest.operation_id` を run の `execution_id` と違う値に変えてから絞る（run の request と、期待する run の event は変えない）。import を含まない fixture のテストは変わらない（resolver を呼ばない link は stream を開かない）。CLI のテスト: `src/main.rs` の `asr_at_03_cli_paths_emit_no_audit_events_while_public_entry_reaches_max_events` は import の無い script なので変わらない。CLI のバイナリを import 付きで走らせる `tests/` のテスト（`--allow-import-root` を使う `tests/integration.rs`・`tests/cli_safe_profile.rs` ほか）は、`SyncAuditSink` が `Ack` を返すので出力・終了コードの期待値は変わらない。
- **受入基準**（#770 の AIR-AT-02・03 を 1 つにまとめ、Q6・Q7 の CLI の基準を AIR-AT-05 として足した。§14.1 の 5 項目以内に収めるためで、確かめる場合は減らしていない）:
  - **AIR-AT-01（成功の stream）**: resolver を grant し、root が 2 つの module を import し、そのうち 1 つがもう 1 つを import する（既解決の import を 1 つ含む）script を sink 付きの Engine で link すると、sink に `execution_id = LinkRequest.operation_id` の stream が届き、sequence 0 の `ExecutionStarted`、import 文ごとの triple（同じ operation_id・call_id、0 から単調、`CapabilityDecision` の resource は `capability` = `module_resolver`・`action` = `import`・`rule_id` = `capability-granted`・`specifier` = 正規化済み specifier の 4 つの Identifier で Allow、request の `arguments` は root が importer の triple で `[specifier]`、module が importer の triple で `[specifier, importer]`、`request_bytes` = 0、`Success`・`effect_status = None`、`response_bytes` = その module の byte 長、response の `body` = `Omitted { class: Body, original_bytes }` で `original_bytes` = その source の `AuditScalar::Utf8` の §9.2 encoding の長さ（CBOR header 込みで、`response_bytes` と違う値になる））、最後の `Terminal(Completed)`（`import_graph_hash` = `LinkedScript.import_graph().graph_hash`、`host_effects_may_remain = false`、`error` = None）の順である。stream の全 envelope の `timestamp` は `unix_nanoseconds = 0` である。tree と VM の Engine で、sequence 0 の `ExecutionStarted` の `backend` は期待値で確かめ（tree の Engine で `TreeWalk`、VM の Engine で `VmExperimental`。比べずに外すのではない）、`backend` を除く全 field（`engine_version`・`mode`・`timestamp` を含む）と triple・Terminal の全 envelope は、`timestamp` を含めて正規化せずに（`normalize_for_conformance` を通さずに）byte まで同じである（比較から外す field は Started の `backend` の 1 つだけ。Q10=A。[開発ループ手順書](loop-runbook.md) §6.7 の差分テストに足す）。確かめ方: `tests/audit_hostcall.rs` と `tests/vm_parity.rs` に足すテスト。
  - **AIR-AT-02（失敗の終わり方と stream を開かない link）**: resolver が host error を返す link は、その `resolve` の triple が `HostError`・`effect_status = None`・`response_bytes` = 0・`body` = `Omitted { class: Body, original_bytes: 0 }` で閉じ、`Terminal(LinkError)`（`error` = `Some(Full)`、`code` = `message_id` = `import`、`module_id` None、trace は空）で終わる。module の source が UTF-8 でない link は、その triple が `Success` で、response の `original_bytes` は source の `AuditScalar::Bytes` の §9.2 encoding の長さ、`Terminal(LinkError)`（`error` の `code` = `import`）。**要約（Q19=A）**: 要約の関数の `original_bytes` は、UTF-8 でない source（先頭が `0xFF` の byte 列）で長さ 1・23・24・255・256・65535・65536・65537（byte string の header が 1・2・3・5 byte に変わる境界と、64 KiB の chunk の境界）のそれぞれについて、同じ byte 列の `AuditValue::Scalar(AuditScalar::Bytes(..))` を `measure` した値と一致し、UTF-8 の source（ASCII）の長さ 0・23・24・255・256・65535・65536・65537 について `crate::audit::cbor::utf8_len` の値と一致する（長さ 0 の byte 列は空で UTF-8 として正しいので、長さ 0 は空の source として UTF-8 の側だけで確かめる）（比べる側の値はテストの中で `Vec` を作って求めてよい）。要約の型が `Copy` かつ `'static` であることを compile 時に確かめる（`#[cfg(test)]` の `fn assert_copy_static<T: Copy + 'static>()` を要約の型で呼ぶ）。triple の組み立ての関数が source の `&[u8]`・`&str` を引数に取らないことは、レビューでシグネチャを読んで確かめる。link の台帳の超過は `Terminal(BudgetExceeded(resource))`（`error` の `code` = budget の kind）。`resolve` の後、最初の chunk を読む前に cancel される link（`resolve` の中で cancel を立てる resolver）は、その triple が `HostCallOutcome::Cancelled`・`effect_status = None`・`error_code = None` で閉じ、`Terminal(Cancelled)`（`error` = None）。`read_chunk` で `AdapterError::Control(ControlStop::DeadlineExceeded { .. })` を返す `ModuleSource` の link は、その triple が `HostError`・`error_code` = `deadline_exceeded` で閉じ、`Terminal(DeadlineExceeded)`（`error` = None）。どれも `Err(LinkError)` の variant は今と同じ。import 0 件・resolver 未 grant の `Denied`・step 0 の cancel・mount 未登録の `Denied` の link と、sink の無い Engine（`build_for_link`）の link は、sink に envelope を 1 件も送らない（mount 未登録の `Denied` が 0 件になるのは最初の `resolve` より前に起きたときで、`resolve` の後の import で起きたときは、上の「終わり方」のとおり Started・それまでの triple・Terminal(Denied) を送り、その import には triple を出さない）。確かめ方: `tests/audit_hostcall.rs`。要約の値と型は、要約の関数を置くファイル（`src/embedding.rs` か `src/builtin_core.rs`）の `#[cfg(test)]`。
  - **AIR-AT-03（監査の失敗）**: 次の 4 つで、どれも `Err(LinkError::AuditFailed { .. })` を返す。(a) Started の submit が `Failed` の sink: resolver の呼び出しは 0 回。(b) 2 つ目の triple の submit で `Failed` を返す sink: 2 つ目の module の後の resolver を呼ばない。(c) Started の submit に `Pending` を返す sink（`ScriptedResponse::PendingThenAck`）: resolver の呼び出しは 0 回、`failure = AuditFailure::Sink`、sink への submit は `Pending` を返したその 1 回だけ（再送しない）で、`Engine::link` は待たずに返る。(d) 2 つ目の triple の submit に `Pending` を返す sink: 2 つ目の module の後の resolver を呼ばず、`failure = AuditFailure::Sink`、`Pending` の後の submit は 0 回。確かめ方: `tests/audit_hostcall.rs`（`ScriptedAuditSink`）。
  - **AIR-AT-04（run の stream が変わらない）**: 同じ sink で link と `run_audited` を続けて流したとき（link の `operation_id` と run の `execution_id` は違う値にする。上の「id の約束」）、run の `execution_id` の stream は、本スライスの前の main と同じ event 列である（resolver の event を含まない）。上の「既存テストへの影響」で直したテストが通る。確かめ方: `tests/engine_api.rs` に足すテストと既存の `tests/vm_parity.rs`・`tests/differential.rs`。
  - **AIR-AT-05（CLI）**: (a) id: `InMemoryAuditSink` を持つ Engine を CLI の内部関数（tree の `execute_tree_source`・`execute_repl_submission`、VM の `execute_vm_with_path`・`execute_repl_submission_vm`）に渡し、import を含む file を 1 回、REPL の import を含む submission を 2 回流すと、sink に届く link の stream の `execution_id` は同じ sink の中ですべて違う。(b) 出力・終了コード: 同じ流し方で、stdout と link の成否は本スライスの前と同じ（`SyncAuditSink` と同じく `Ack` を返す sink）。既存の CLI バイナリの import のテストが変わらず通る。(c) `AuditFailed`: `audit_budget_for_test` で `max_events` を小さくした Engine を渡すと、link が `LinkError::AuditFailed` を返し、file/stdin の経路の終了コードは 70、REPL の経路は session を終える（exit 70）。終了コードは、`std::process::exit` の前で終了コードを決める関数を分けて確かめてよい。確かめ方: `src/main.rs` の `#[cfg(test)]` と、既存の `tests/integration.rs`。
- **想定の変更規模**: `src/` 約 350〜650 行（`src/embedding.rs` の `Engine::link`（journal を外に置いた `catch_host_unwind` と panic の Terminal）・`link_inner`・`resolve_module_imports`・`read_module_source` に stream の append・submit を通す部分と `Pending` の取り消し、`LinkError::AuditFailed` と `TerminalOutcome` への写像、triple の組み立て（`src/builtin_core.rs` の共有関数の resolver 用の分岐）、`src/main.rs` の `operation_id` の振り方と `AuditFailed` の表示・終了コード（約 30〜60 行））、テスト +300〜550 行。Q19=A の要約の型と要約の関数は、`b492e9a` の `ImportResolveResult` と triple の組み立ての中の測り方を置き換える形で、約 20〜60 行の増減に収まり、範囲を変えない）。触る仕組みは link の監査 1 つ（tree と VM は同じ `Engine::link`、CLI はその呼び出し側）、受入基準 5。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B2（capability dispatcher → host adapter。`module_resolver` の grant と resolver・`ModuleSource` の呼び出し）と B5（audit sink。link の中での sink の呼び出しと ack、`Pending` の取り消し）。§10 の TM-011（host call を監査から隠す・sink failure policy）は AIR-AT-01〜03 で、TM-010（event への path・secret の漏れ）は §9.1 の Identifier・Body の規則のまま（specifier・`ModuleId` は §4.2 で credential・絶対 path を含めない契約。module の本文は `Omitted`）で AIR-AT-01 が payload を固定する。CLI の `AuditFailed` の診断は原因の名前だけを出す（AIR-AT-05）。§11 の TM-AT-11・TM-AT-10 の範囲を link に広げる形で、新しい TM-ID は足さない。
- **決定記録（判断役が選択（PR #770）Q1=A・Q2=A・Q3=A・Q4=A、判断役が選択（issue #772）Q5=A・Q6=A・Q7=A、判断役が選択（issue #775）Q8=A・Q9=A、判断役が選択（PR #777）Q10=A・Q11=A・Q12=A・Q13=A・Q14=A・Q15=A・Q16=A、判断役が選択（issue #780）Q19=A）**: Q1〜Q4 は、設計役が設計 PR #770 に出した判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/770#issuecomment-7747982229 、決定 https://github.com/kamonabe1927/Tsumugi/pull/770#issuecomment-7748195427 。Q5〜Q7 は、#770 の審査の疑い 3 件（https://github.com/kamonabe1927/Tsumugi/pull/770#issuecomment-7748629380 ）を消す判断の候補 https://github.com/kamonabe1927/Tsumugi/issues/772#issuecomment-7748715441 、決定 https://github.com/kamonabe1927/Tsumugi/issues/772#issuecomment-7748753118 。上の前提・実装範囲・受入基準は選んだ案の形で書いた。#770 の小節から変えたのは、Q5〜Q7 の反映（`Pending` の扱い、id の約束、CLI の事実と影響）と、受入基準の組み直し（#770 の AIR-AT-02・03 を新しい AIR-AT-02 にまとめ、#770 の AIR-AT-04・05 を AIR-AT-03・04 に繰り上げ、CLI の AIR-AT-05 を足した）である。done の audit-host-boundary-scope の小節は書き換えず、B-2 の行と本小節の前提に書いた。Q8・Q9 は、#774 の審査の疑い 1 件と引き継ぎ 1 件（https://github.com/kamonabe1927/Tsumugi/pull/774#issuecomment-7758262266 ）を受けた判断の候補 https://github.com/kamonabe1927/Tsumugi/issues/775#issuecomment-7758308898 、決定 https://github.com/kamonabe1927/Tsumugi/issues/775#issuecomment-7758339311 。#774 の小節から変えたのは、Q8・Q9 の反映（実装範囲の「envelope の `timestamp`」、AIR-AT-01 の `timestamp` の確かめ、done PR で行う逸脱一覧の更新を 1 つの項にまとめて §7.1 の行と拒否された import の行を足したこと、範囲外の 2 項）で、受入基準の数は 5 のままである。Q10 は、本 PR #777 のレビューの指摘 1（https://github.com/kamonabe1927/Tsumugi/pull/777#issuecomment-7762809664 ）を受けた判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/777#issuecomment-7762832676 、決定 https://github.com/kamonabe1927/Tsumugi/pull/777#issuecomment-7762847533 。変えたのは実装範囲の「link の監査 stream」の Started の組み立て（`backend` ほか）と AIR-AT-01 の比べ方だけで、受入基準の数は 5 のままである。Q11〜Q16 は、本 PR #777 の Gemini のレビュー（https://github.com/kamonabe1927/Tsumugi/pull/777#issuecomment-7763115454 ）の G2・G3 を受けた判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/777#issuecomment-7769067778 、決定 https://github.com/kamonabe1927/Tsumugi/pull/777#issuecomment-7769113799 。変えたのは実装範囲の「triple」（resource・`arguments`・byte の値・cancel/deadline/budget の閉じ方）と「終わり方」（`Terminal.error`）、AIR-AT-01・02 の期待値で、受入基準の数（5）と触る仕組み（link の監査 1 つ）は変わらない。
  - **Q1（facade の `Engine::link` が呼ぶ import resolver の event をどの stream に置くか）= A**: 判断役が選択（PR #770）。sink を持つ Engine の `Engine::link` が、resolver を呼ぶときだけ `LinkRequest.operation_id` を `execution_id` にした独立の stream（Started → resolve ごとの triple → Terminal）を出し、run の stream には resolver の event を置かない。理由: 原則 7（どの外部操作を行ったかを記録する）と原則 5（記録が事実と同じ順で 1 つに決まる）を同時に満たすのは A だけである。resolver の呼び出しは link の中で 1 回だけ起き、A はそれを起きた時点・起きた回数で記録する。§10.1「Startedがackされるまでscript/import host callを開始しない」と §8 規則3 の形（Started の ack → triple → Terminal）をそのまま link に当てられる。`LinkRequest.operation_id` は公開 field、`TerminalOutcome::LinkError` は既にあるので audit schema を変えない。§8 末尾の「handle 作成前は execution audit の対象外」は compile（resolver を呼べない段階）についての文で、A は目標の章に link の stream の文を足す形で書く。反映の注意（判断役）: 2 つの id はどちらも host が決める値で、同じ値なら同じ `execution_id` の stream が 2 本届く。#770 では `execution_id` で run の stream に絞れる条件（2 つが違う値のとき）を書いたが、その審査の疑い 2 を受けて、Q6=A で 2 つが違う値であることを host の約束にした（上の実装範囲の「id の約束」）。採らなかった案: B（run のたびに resolver の event を run の stream に置く）は、その execution で起きていない host call を記録し、同じ `LinkedScript` を n 回 run すると 1 回の resolver の呼び出しが n 回の外部操作として残る。監査が事実と食い違うので選ばない（原則 7・5）。C（facade の link の resolver を監査の対象外と目標に書く）は、sink がある唯一の経路で resolver の呼び出しが記録に残らないままになり、import 文は script が決める外部操作なので原則 7 に反しうる。
  - **Q2（triple の粒度）= A**: 判断役が選択（PR #770）。`resolve` 1 回ごとに 1 組で、続く `read_chunk` の列はその組に含め、`HostCallFinished` は Eof まで読み終えた時点（または失敗の時点）で出す。`response_bytes` は読んだ byte 長。理由: §14「audit-host-boundary-scope のスライス分割」の表の「import resolver の呼び出し（module ごと）」の単位に合う。event の件数が import 文の数だけで決まり、adapter の chunk の切り方に左右されないので、同じ source と同じ resolver の応答から同じ event 列になる（原則 5）。§11「監査event数を…単純比例させない」の向きとも合う。読み取りの失敗は同じ組の `HostCallFinished` の `HostError` に残るので記録の欠けは無い（原則 7）。件数を固定した小さなテストが書ける（原則 8・9）。採らなかった案: B（`read_chunk` ごとにも triple を出す）は、マニフェストには反しないが、event 数が source の大きさと adapter の chunk の切り方に比例し、同じ module でも adapter の実装で event 列が変わる。分割の表の単位とも合わない。
  - **Q3（link の stream の append・submit が失敗したときの返し方）= A**: 判断役が選択（PR #770）。以降 resolver を呼ばず、新しい variant `LinkError::AuditFailed { failure }` を返す。理由: §10.1 は caller に `AuditFailed` を返すと定め、run の監査付きの経路は `AuditedOutcome::AuditFailed { failure }` で原因を構造化して返している。link でも同じ情報を返すのが原則 6・7 に合う。`LinkError::InternalFailure` は link 中に host boundary で panic を捕捉した内部障害で、sink の失敗（sink が回復すれば再試行できる運用の事象）をそこに写すと engine の不具合と区別できなくなる。`LinkError` は `#[non_exhaustive]` なので追加は additive。**公開 API の変更**: `LinkError` に variant が 1 つ増え、sink を持つ Engine の `link` が sink の失敗で `Err` を返しうる。採らなかった案: B（`LinkError::InternalFailure` に写す）は、fail-closed ではあるが `AuditFailure` の原因を捨て、監査の失敗と内部の不整合が caller から区別できない（優先順位の表「構造化された停止・失敗」）。再入の拒否で公開型を増やさなかった先例（PR #281 Q1=A）は外側の `AuditFailed` と情報が重なるという理由で、今回は重なる外側の結果が無い。
  - **Q4（resolver の呼び出しを、triple を出す前に `max_host_calls` に数えるか）= A**: 判断役が選択（PR #770）。本スライスでは数えず、課金は範囲外にする。理由: 逸脱一覧 B-2 の行の不変条件（issue #694 の Q1=A）が守るのは、関数・callback 本体の中で soft limit が効かない evaluator の buffer が host の決めた予算なしに伸びることで、原文も「超過量は host-call 回数 budget で有界」の根拠として置いている。link の stream はその buffer を通らず、triple ごとに submit して ack を待つので溜まらない。件数は host が決める link の予算で有界である: triple は import 文 1 つに 1 組で、import 文は link の台帳が課金した source（`max_source_bytes`）の中にしか書けない。journal は `append_normal` が `max_events` を超える append を `AuditFailure` で拒む。よって原則 1・3 の悪化は無い。link の台帳は今 `HostCalls` を数えず、目標の章も link の課金を source/module/import の count・bytes と定める（[組み込みAPI仕様](embedding-api.md) §5）ので、B は目標に無い link の挙動の変更になる。課金と監査を 1 つの審査に載せない（issue #694 の Q2=A）とも合う。反映の注意（判断役）: 不変条件の対象を「evaluator の buffer に triple を積む host call」に限る読みを採るので、逸脱一覧 B-2 の行を、link の stream は対象外で source の予算・journal の予算・triple ごとの submit で有界にする、と読める文に直し。audit-host-boundary-scope の小節の範囲外の項（「audit-import-resolver-scope が resolver に triple を足すときは…設計で確かめる」）について、この決定で確かめたことは、done の小節は書き換えず、B-2 の行と本小節の前提に書いた。採らなかった案: B（resolver の呼び出しを `max_host_calls` に数える）は、不変条件の文言どおりにはなるが、目標の章に無い挙動（`max_host_calls` で link が止まる。script の import の数で link の成否が変わる）を足し、スライスを todo に戻す。守る対象（evaluator の buffer）が link に無いので、得るものが無い変更になる（原則 8）。
  - **Q5（link の stream で sink が `AuditSubmit::Pending(ticket)` を返したら、どう待ちを終わらせるか。審査の疑い 1・原則 1）= A**: 判断役が選択（issue #772）。link の stream は §10.2 の backpressure を使わず、`Pending` なら `ticket.cancel()` して resolver を呼ばず、以降 submit せずに `Err(LinkError::AuditFailed { failure: AuditFailure::Sink })` を返す。目標の章（§10 の `Pending` の項）に link の stream が例外であることを書き、AIR-AT-03 に「Started への `Pending`」「2 つ目の triple への `Pending`」の 2 件を足す。理由: link には `Yielded(AuditBackpressure)` を記録する execution も poll も無く、clock も無いので（`LinkRequest` は cancellation だけを持つ。embedding-api 逸脱一覧の link の deadline の行）、待ちを終わらせる道が無い。待たずに fail-closed にすれば待ちの上限の問題自体が無くなる（原則 1・6、優先順位の表「ホストの可用性」「構造化された停止・失敗」、§10.1 の fail-closed）。evaluator の無い経路で `Pending` を `AuditFailure::Sink` で fail-closed にした先例が audit-vm-triple-b の小節にある。base の link は sink を呼ばないので既存の挙動は変わらず、公開 API の追加は Q3=A の variant の範囲。採らなかった案: B（run と同じ resend を link に置き、cancellation と `AUDIT_BACKPRESSURE_MAX_RESENDS` で終わらせる）は有界だが、link では deadline が無いので backstop の 100 万回の再送が主の上限になり、同期の `Engine::link` がホストの thread をその間占める（原則 1 で A に劣る）。`Yielded`/`Resumed` を記録する先も無く run の §10.2 と別の列になる（原則 5）。C（先に fix-link-deadline-check で link に clock を持たせてから B）は、未設計のスライスに依存させて順を組み替える必要があり、A で疑いが消える以上その依存を足す理由が無い（原則 8）。D（`Pending` の扱いを書かずに ack を待つ）は疑い 1 を残すので選ばない。
  - **Q6（link の stream と run の stream（または 2 つの link の stream）が同じ `execution_id` になる場合をどう扱うか。審査の疑い 2・原則 7）= A**: 判断役が選択（issue #772）。`LinkRequest.operation_id` を §7.1「`execution_id`はhostが一意に生成して渡し」の対象に入れ（run の `execution_id`・ほかの link の `operation_id` と同じ値にしない）、field の doc を直し、main で同じ値を渡す host（CLI の固定 id 1 と該当テスト）を実装で違う値に直す。engine は検査しない。理由: 衝突の原因は、Q1=A で `operation_id` が監査の stream の id になったのに、id の約束が run の `execution_id` にしか無いこと。約束を §7.1 の 1 か所に揃えれば §10 の idempotency key `(execution_id, sequence)` をそのまま使え、audit schema も sink の契約も変えない（原則 7・5・8）。**大きな変更が要る疑いとして選んだ**（loop-guard §4.3）: 型は変えないが、公開 field `LinkRequest.operation_id` の約束を「resolver の相関 ID」から「run の `execution_id`・ほかの link の `operation_id` と重ならない、host が一意に生成する id」に強める。リポジトリの外で link と run に同じ値を渡していた host は約束違反になる。反映の注意（判断役）への対応: 受入基準は AIR-AT-05 の (a) に足した。「2 つの id が同じ値のとき」は約束違反として書き直した。embedding-api §5 の `LinkRequest` の記述と §13.1 の表には、どちらも載せる要がある（§13.1 は「公開 API の受理条件・振る舞いを変える破壊的変更」を記録する表で、`operation_id` の約束を強めることは振る舞いの約束の変更に当たる）ので、実装範囲の「目標の章の文の追加」に入れた（done PR で書く）。採らなかった案: B（engine が検出できる組を拒否する）は、同じ `LinkedScript` の link と run の衝突しか捕まえられず、部分的な検査のために「今通る request を拒否する」公開の挙動と返す値の新しい判断を足す。約束は A と同じなので、疑いを消す分は A で足りる（原則 8）。C（stream を見分ける鍵を envelope に足し、idempotency key を変える）は audit schema と sink の契約を変え、既存の sink 実装すべてに及び、スライスの目標を超える（原則 8）。D（同じ値を認め約束も検査も足さない）・E（Q1 を B に変える）・F（Q1 を C に変える）は原則 7（E は 5 も）に反しうるので選ばない。
  - **Q7（CLI の Engine の link が stream を送ることをどう扱うか。審査の疑い 3・原則 9）= A**: 判断役が選択（issue #772）。設計時点の事実を直し（sink の無い Engine は `build_for_link` だけで、呼ぶのは scheduler の handle の経路だけ。CLI は `SyncAuditSink` を設定して build するので、import を含む CLI の link は stream を送る）、CLI への影響を「観測される変化」「既存テストへの影響」・実装範囲・受入基準・逸脱一覧に載せる。`LinkError::AuditFailed` は file/stdin で終了コード 70、REPL は session を終える。理由: CLI は facade の `Engine::link` をそのまま呼ぶので、本スライスの変更は避けずに CLI に届く。影響を記録と受入基準に載せれば疑いの原因（記録の漏れ）が消える（原則 9・7・6）。終了コードは embedding-api §12 の表の `AuditFailure` = 70 に合わせるだけなので、§4.3 の大きな変更には当たらない。反映の注意（判断役）への対応: 「CLI の出力・終了コードは今と変わらない」は AIR-AT-05 の (b) で、tree の file/stdin・REPL と VM の file/stdin・REPL の内部関数で固定する。`SyncAuditSink` が常に `Ack` でも journal の `max_events` で `AuditFailed` になりうる経路は AIR-AT-05 の (c) に別に書いた。採らなかった案: B（`AuditFailed` を他の link の失敗と同じ終了コード 1・REPL は続行にする）は §12 の表と食い違い、監査の失敗が script の link の失敗と見分けられなくなる（原則 7、優先順位の表「構造化された停止・失敗」）。C（link の監査を切る設定を足し CLI はそれを使う）は監査を host が外せる入口を公開 API に足すので原則 7 に反しうる。D（CLI への影響の記録を後続のスライスに回す）は挙動だけ先に CLI に届き記録が後になるので原則 9 に反しうる。
  - **Q8（link の監査 stream の envelope の `timestamp`（§7.1「注入AuditClockのunix ns」）に何を入れるか。#774 の審査の疑い 1・原則 2・5）= A**: 判断役が選択（issue #775）。固定値 `unix_nanoseconds = 0` にし、「link の stream は時刻を持たず、0 は時刻を表さない」と定め、逸脱一覧の §7.1 の行に書き足す（done PR）。理由: 値の出どころを「読まない・固定値」と spec で決めれば疑いが消える。時刻を読む経路が無いので ambient な読み取りは起きず（原則 2。link には時刻の capability を渡していないので時刻を使わない）、同じ入力から同じ byte 列になる（原則 5）。`timestamp` は §7.1 で順序の正本ではないので、順序と idempotency key に影響しない。公開 API と audit schema を変えない（原則 8）。目標（§7.1 の unix ns）との差は逸脱一覧に残す（原則 7）。反映の注意（判断役）への対応: (1) 0 が時刻なしで unix epoch の時刻ではないことは、目標の章の link の文（実装範囲の「目標の章の文の追加」）と逸脱一覧の §7.1 の行（「done PR で行う逸脱一覧の更新」の (3)）の両方に書き、その行に解消先を示す。(2) AIR-AT-01 に「全 envelope の `timestamp` が 0 で、tree と VM で正規化せずに byte まで同じ」を足し、受入基準は 5 のまま。(3) 実装が link の中で `SystemTime`・`Instant`・CLI の clock を読まないことは実装範囲の「envelope の `timestamp`」に書いた。採らなかった案: B（`LinkRequest` に clock の field を足し、run と同じく最初に 1 回読む）は、公開 field の追加で外部の struct literal が壊れ（embedding-api §5・§13.1 が変わる）、`fix-link-deadline-check` に預けた「clock の持たせ方」を先取りしてスライスの境界を動かす。入る値も run と同じ monotonic tick で目標の unix ns にならない（原則 8）。C（`AuditClock` を Engine に注入する）は、目標の文言に最も近いが、新しい公開 trait と設定の入口を足し、触る仕組みが link の監査と clock の注入の 2 つになる（手順書 §14.1）。`fix-engine-config-audit-fields` と方向がぶつかる。D（link の中で ambient な時刻を読む）は原則 2・5 に、E（値の出どころを実装に任せる）は原則 5・9 に反しうるので選ばない。
  - **Q9（拒否された import の triple が出ない記録の取り残しをどう扱うか。#774 の審査の引き継ぎ・原則 7・§8 規則4）= A**: 判断役が選択（issue #775）。逸脱一覧に行を残し、後続のスライス audit-import-resolver-deny（`lineage = "audit-import-resolver-scope"`、`todo`）を `slices.toml` に足して回す。理由: loop-guard §4.3 が取り残しに定める扱いそのもので、done PR で逸脱一覧の行から import resolver を外すと記録が消える、という引き継ぎは行を残すことで消える。main の link は envelope を出さないので、拒否の triple が無いのは main に前からある状態で、本スライスが作る・広げるものではない。どちらの拒否も resolver を呼ばず外部操作は起きず、拒否は `LinkError::Denied` として host に返る（原則 7・9）。反映の注意（判断役）への対応: (1) 残す行は AIR-AT-02 の場合分けに合わせ、本スライスの実装後の挙動として書いた（実装範囲の「拒否された import の行」）。(2) 範囲外に挙げ、done PR の逸脱一覧の更新を、この行が残る文にした。(3) 後続のスライスの記録（`slices.toml` のエントリの直前のコメント）に、§8 規則4 の目標と、resolver を呼んでいない Deny の request の形（specifier・importer）・stream を開く条件はその設計 PR で決めることを書いた。今の逸脱一覧の行（「`env`、登録 host function、import resolver …」）にも、拒否された import の延期先を本 PR で書き足した（今の main の挙動のままで正しい文）。採らなかった案: B（本スライスで拒否の分も出す）は、AIR-AT-02 の「stream を開かない link」の期待が反対になり、Deny の request の形と stream を開く条件という候補に選択肢の出ていない設計判断が要り、受入基準が §14.1 の上限の 5 を超える（原則 8）。C（#774 のまま行を外し、拒否の分を記録に残さない）は原則 7・9 と loop-guard §4.3 に反しうるので選ばない。
  - **Q10（link の stream の `ExecutionStarted.backend` に何を入れ、AIR-AT-01 の tree と VM の byte 比較とどう両立させるか。#777 のレビューの指摘 1・原則 5・7）= A**: 判断役が選択（PR #777）。link の stream の `ExecutionStarted.backend` は run と同じく Engine の `config.backend` を入れ、AIR-AT-01 は「Started の `backend` が tree で `TreeWalk`・VM で `VmExperimental` であることを期待値で確かめ、`backend` を除く全 field と triple・Terminal の全 envelope は `timestamp` を含めて正規化せずに byte まで同じ」に直す。理由: どの backend で行ったかを事実どおりに記録する（原則 7）。同じ field の意味を stream によって変えない（原則 5。backend で違ってよいのは metadata の `backend` だけで、結果の差ではない）。§2「backend名は監査metadataには記録するが、backendは結果差を許すdeterminism inputではない」と、§3 の正規化が Started の `backend` を除外対象に挙げていることに合う。判断役が main で確かめた事実: `AuditEvent::ExecutionStarted` は `backend: Backend` を持つ（`src/audit.rs:735-754`）、run の監査付きの経路は `backend: self.config.backend` を入れる（`src/embedding.rs:2698`）、`Backend` は `TreeWalk` / `VmExperimental` の 2 値（`src/embedding.rs:42-47`）、`Engine::link` は backend の不一致を `LinkError::BackendMismatch` で拒否する（`src/embedding.rs:1331-1337`）。link の監査 stream はまだ実装が無いので、「run と同じ組み立て」は今の挙動ではなく本小節で定める内容である。変更は実装範囲の 1 文と受入基準の比べ方だけで、audit schema・公開 API・言語の挙動・スライスの目標を変えない（原則 8。loop-guard §4.3 の大きな変更には当たらない）。Q8=A の狙い（`timestamp` = 0 の byte 一致）は `backend` 以外の全 field で残る。設計で守ること（判断役）への対応: (1) AIR-AT-01 は `backend` を「比べない」のではなく、tree は `TreeWalk`・VM は `VmExperimental` という期待値で確かめる形に書いた。(2) 比較から外す field は Started の `backend` の 1 つだけにし、`engine_version`・`mode`・`timestamp` は byte 比較に残すと AIR-AT-01 に書いた。(3) Q8 の反映の注意 (2)（「全 envelope の `timestamp` が 0 で、tree と VM で正規化せずに byte まで同じ」）は、Started の `backend` の 1 field だけ期待値で比べ、それ以外を正規化せずに byte まで比べる形に読み替える（上の Q8 の記録は設計時点の記録として書き換えない）。採らなかった案: B（VM の Engine で行った link も `TreeWalk` などの固定値で記録する）は、記録が事実と食い違い（原則 7）、同じ field の意味が run の stream と link の stream で変わる（原則 5）ので、マニフェストに反しうるため選ばない。C（`normalize_for_conformance` を通して比べ、`timestamp` = 0 は別のアサーションで確かめる）は、反しはしないが、`normalize_for_conformance` は未実装（逸脱一覧、Slice 6 へ延期）で、本スライスで実装すれば触る仕組みが 2 つに広がり（原則 8、手順書 §14.1）、test 専用の比較を書けば正本でない正規化が増える。`engine_version`・`mode` の比較も外れ、A より確かめる範囲が狭い（原則 9）。
  - **Q11（link の stream の `Terminal.error` に何を入れるか。#777 の Gemini のレビュー G2・原則 5・7・8）= A**: 判断役が選択（PR #777）。error terminal（`Denied`・`LinkError`・`BudgetExceeded`）だけ `Some(Full)` にし、`LinkError` を `link_failure_outcome` と同じ写像で `TsumugiError` にしてから `audit_error_payload_from` と同じ field の規則で組む。`Completed`・`Cancelled`・`DeadlineExceeded`・`InternalFailure` は None。Terminal は `fit_terminal_envelope` を通す（上の実装範囲の「終わり方」）。理由: 原則 7（どのように終了したかを構造化して残す）・原則 5（同じ field は同じ意味）・原則 8（新しい語彙を足さない）。run の `audit_error_payload_from`（main `8612f3c` の `src/embedding.rs:4086-4117`）は `RuntimeError`・`BudgetExceeded` だけ `Some(Full)` で `code` = `message_id` = `ErrorKind::as_str`、`module_id` None。scheduler の handle の経路は `link_failure_outcome`（`src/engine.rs:1137-1203`）で link の失敗を `import`・`capability`・budget の kind の `TsumugiError` に写し、それが run の Terminal で同じ規則の payload になるので、A は link の失敗を「run の stream に出たときと同じ code」で残す。§9.1 の「安定 `ErrorCode`・`message_id` だけ、script 可視の message を保存しない」にも合う（`link_failure_outcome` が組む message の本文は載せず、kind だけを使う）。採らなかった案: B（常に None）は、反するとまでは言えないが、`Cycle`・`DepthExceeded`・`InvalidModule` の原因が `TerminalOutcome::LinkError` の 1 語に潰れ、優先順位の表の「構造化された停止・失敗」で A に劣る。C（link 専用の code を新しく定める）は、run と別の code の体系（新しい安定 ID）を足し、同じ `AuditError.code` の意味が stream によって変わる（原則 5・8 で A に劣る）。
  - **Q12（`CapabilityDecision.resource` の field 構成と、正規化済み specifier を載せるか。G3 (1)・原則 7）= A**: 判断役が選択（PR #777）。`capability` = `module_resolver`・`action` = `import`・`rule_id` = `capability-granted` の 3 つの Identifier に `specifier`（正規化済み specifier、Identifier）を足す。理由: どの資源を認可したかが decision に残る（原則 7）。fs は resource に `path` を置いたうえで `capability`・`rule_id`・`action` を足し（`src/builtin_core.rs:1730-1755`）、context は 3 つの Identifier（`:2023-2030`）、`env` は `key` を足す（小節 audit-host-boundary-scope）。正規化済み specifier は `@mount/component…` の論理名（`src/module.rs:42-52`、`ModuleId` と同じ文字列）で、§9.1 の表の「module logical name」= Identifier に当たり、Path（module source location）ではない。Identifier なので host は policy で hash/omit に変えられる。採らなかった案: B（3 つの Identifier だけ）は、payload は小さいが、`CapabilityDecision` だけを見る利用者に認可した資源が見えず、`env` の `key`・fs の `path` の先例と形が分かれる。
  - **Q13（importer が root のときの request の `arguments`。G3 (2)・原則 5・8）= A**: 判断役が選択（PR #777）。root のときは `[specifier]` の 1 要素、それ以外は `[specifier, importer]` の 2 要素。理由: `exit` の引数なしは「0 とせず要素 0 個」（小節 audit-host-boundary-scope）で、無い値を作って埋めない先例と同じ向き。§9.1 が要素数と argument index を保つよう求めるのは「`AuditValue` へ写せない値」で、root の importer は値そのものが無いので当たらない。index 0 は常に specifier で、index の意味は動かない。採らなかった案: B（常に 2 要素で root のとき `Null`）は、形は固定になるが、無い importer を `Null` という値として記録し、`exit` の先例と逆向きになる。
  - **Q14（`request_bytes` と、`HostError` のときの `response_bytes`・`original_bytes`。G3 (3) の前半・原則 5）= A**: 判断役が選択（PR #777）。`request_bytes` は 0、`HostError` のときは `response_bytes` = 0、`body` = `Omitted { class: Body, original_bytes: 0 }`。理由: fs の失敗時の `response_bytes` は 0（`src/builtin_core.rs:1845-1848`）、context は課金に使った byte 以外は 0（小節 audit-host-boundary-scope）、値の無い response の `original_bytes` は 0（`:2039`）。Q4=A で resolver の request の byte は課金しないので 0 が先例どおり。失敗までに読んだ量は adapter の chunk の切り方で変わり、script にも渡らない。採らなかった案: B（specifier の byte 長と、失敗までに読んだ byte 長）は、課金していない量を event に載せ、失敗時の値が adapter の実装に左右される（原則 5 で A に劣り、Q2=A の理由と食い違う）。
  - **Q15（成功時の `original_bytes` の定義と、UTF-8 でない source の扱い。G3 (3) の後半・§9.1・原則 5）= A**: 判断役が選択（PR #777）。`original_bytes` は §9.1 どおり、source を `AuditScalar::Utf8`（UTF-8 として正しいとき）または `AuditScalar::Bytes`（そうでないとき）にした値の §9.2 encoding の長さ（CBOR header 込み）にし、`response_bytes`（Q2=A の読んだ byte 長）はそのまま。#777 の前の版の「`original_bytes: 読んだ byte 長`」を直した。理由: 実装の先例 3 か所（`src/builtin_core.rs:1540`・`:1756`・`:2039` 付近）が同じ定義で、event の `response_bytes` とは別の量と書いている。`AuditScalar` に `Utf8` と `Bytes` がある（`src/audit.rs:226-238`）ので、UTF-8 でない source も `Bytes` として測れる。採らなかった案: B（読んだ生の byte 長）は、§9.1 の目標との差を新しく作り（逸脱一覧に行が増える）、同じ field の意味が host call によって変わる。
  - **Q16（`Eof` の前に cancel・deadline・budget で終わる `resolve` の `HostCallFinished`。G3 (4)・§6.1・§7.2・原則 6・7）= A**: 判断役が選択（PR #777）。cancel は `HostCallOutcome::Cancelled` / `effect_status = None` / `error_code = None`。`Control(DeadlineExceeded)`・`Control(BudgetExceeded)` は `HostError` / `effect_status = None` で、`error_code` は deadline が `deadline_exceeded`、budget が Q11 の写像の budget の kind。Terminal は「終わり方」のとおり。理由: §7.2 が `HostCallOutcome::Cancelled` を定め（`src/audit.rs:110-118`）、§6.1 が「cancel が外部効果開始前なら `Cancelled/None`」とする。resolver は読み取りだけで外部効果を持たないので `effect_status = None` が当たる。cancel を host の失敗と別の outcome で残せる（優先順位の表の「構造化された停止・失敗」）。判断役が確かめた事実: `ErrorKind::as_str` に `deadline_exceeded`・`cancelled` がある（`src/error.rs:180-181`）、`Control(Cancelled / DeadlineExceeded / BudgetExceeded)` の写像（`src/embedding.rs:1846-1849`）。production で `HostCallOutcome::Cancelled` を出す最初の経路になる（main では `src/audit.rs` のテストだけが使う）。設計で守ること（判断役）への対応: `link_failure_outcome` は `LinkError::DeadlineExceeded` を `TsumugiError` に写さず `ExecutionOutcome::DeadlineExceeded` を直接返す（`src/engine.rs:1148`）ので、deadline の `error_code` は Q11 の写像からは出てこない。実装範囲の「triple」には `ErrorKind::DeadlineExceeded.as_str()`（`deadline_exceeded`）と直接書いた。cancel の triple の `response_bytes`・`body` は、値の無い response として Q14=A の先例（0 と `Omitted { class: Body, original_bytes: 0 }`）を当てた。採らなかった案: B（どれも `HostError` で cancel は `error_code` = `cancelled`）は、原因は `error_code` に残るが、cancel を `HostError` として記録し、§7.2 が用意した `Cancelled` を使わない（context の「`Err` なら `HostError`」は host の error の話で、cancel の先例ではない）。
  - **Q19（3 件の審査の疑いに共通する原因（link の中で、run の土台を持たないまま監査の値をその場で組み立てていること）を、構造の変更でどう消すか。#779 の審査の疑い・loop-guard §4.3 の 3 件目の前提の見直し・原則 3・7・8）= A**: 判断役が選択（issue #780）。判断の候補 https://github.com/kamonabe1927/Tsumugi/issues/780#issuecomment-7777530495 、決定 https://github.com/kamonabe1927/Tsumugi/issues/780#issuecomment-7777574824 。監査が触る値を 1 か所に集め、範囲をそこに絞る: link の監査は、resolver の呼び出しの結果を source の byte を持たない要約（outcome・`error_code`・`response_bytes`・UTF-8 かどうか・`original_bytes`）に変える関数 1 つだけを通して組み、triple の組み立てには `&[u8]` を渡さない型にする。`original_bytes` は Q15 の定義のまま、借用で測るか長さから計算し、複製しない。理由: 3 件（#772・#775・#780）は、run が `AuditDelivery`・`request.clock`・id で満たしている約束を link の中で作り直すときの漏れで、stream の段（#772・#775）は Q5〜Q8 で埋め、`b492e9a` の審査で原則 1・2・5・7 が適合になっている。残る呼び出しの段（#780）は「監査の側が課金前の source の byte を受け取って値を作る」形で、これを byte を持たない要約を作る 1 か所に集めて型で閉じれば、#780 の行だけでなく同じ種類（監査の側での source の保持・複製）が繰り返さない。loop-guard §4.3 の「課金や検査の点を 1 か所に集める」に当たる。原則 3（未課金のメモリの最大値を base の 1 本より広げない）、原則 7（triple の値は Q15 のまま）、原則 5（script の課金値・event の値を変えない）、原則 8（触る仕組みは link の監査 1 つ、公開 API を足さない。`ImportResolveResult` と要約の型は `pub(crate)`）。大きな変更が要る疑いには当たらない（言語の挙動・公開 API・スライスの目標を変えない）。反映（判断役の「設計で守ること」1〜6 への対応）: (1)(2) 実装範囲の「triple」の項に、要約の型（`Copy` かつ `'static`、byte・参照・lifetime を持たない）、要約の関数は link の監査に 1 つ、triple の組み立ての関数は `&[u8]`・`&str` の source を取らない、source の大きさに比例する確保をしない、`original_bytes` の値（UTF-8 は `utf8_len`、UTF-8 でないときは `AuditScalar::Bytes` を `measure` した値と同じ）を書いた。(3) 規則「link の監査は source の byte を保持・複製しない。値は要約からだけ作る」を同じ項に書き、確かめ（header の長さが変わる境界の長さでの `original_bytes` の一致、要約の型の `Copy + 'static` の compile 時の確かめ、組み立ての関数のシグネチャ）を AIR-AT-02 に足した（受入基準は AIR-AT-01..05 の 5 のまま）。(4) 課金の順と値は main のまま変えないと書いた。(5) 課金前の借用の 1 回の走査（UTF-8 の判定）が残ること、`sha256` と同じ種類でメモリを増やさないこと、「課金前に全部読む」既存の穴を直さず逸脱一覧の行を残すことを書いた。設計時点の事実に main `88b14c0` と `b492e9a` の行を足した。(6) Q1〜Q16、範囲外、後続 3 本（audit-import-resolver-deny・audit-link-failed-terminal・audit-link-panic-triple）は変えず、新しいスライスは足していない。採らなかった案: B（stream の枠だけに範囲を絞り、triple を後続へ回す）は、原因（監査の値を課金前の byte から組む形）を後続へ移すだけで消さず、後続は `lineage` を持つので前提の見直しを受けられず 3 件目で止まり、§8 規則3 の triple が出ない期間も延びる（原則 7）。C（link の stream を出さず、要約を `LinkedScript` に持たせて run の stream で出す）は、1 つの `LinkedScript` を何度も run できる（main の `Engine::run`・`run_audited` は `&LinkedScript` を借りる）ので 1 回の resolve が run のたびに記録され、時刻も resolve の時刻でなくなり、原則 7（記録が事実と食い違う）に反しうるうえ、スライスの目標を変える。D（`:2167` の 1 行だけを長さの計算に置き換える）は同じ原因の穴埋めで前提の見直しでは選ばない。E（複製の分を課金する）は同じ source を 2 度数えて課金値を変え（原則 5）原因を残す。F（取り残しとして進める）は悪化を残したまま進める（原則 3）。

#### audit-host-function-scope 実装スライス（登録 host function の呼び出しで host-call triple を出す）

> 状態: **実装済み**（実装 PR は `docs/slices.toml` の `impl_pr`。本小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。逸脱一覧の「`env`、登録 host function の host call は host-call triple を出さない」の行のうち、登録 host function（同期と cooperative）の分を解消する。§8 規則3（host request は lifecycle 3 event）・規則4（deny でも Started/Finished）と §7.2 の event schema、§7.3 の host call 開始前の flush、[Capability Model仕様](capability-model.md) §11.3（Phase 6 の audit sink は descriptor の redaction metadata を使う）・§13（host call deny も同じ operation ID / call ID の 3 event）を、登録 host function に当てる。判断の候補 Q1〜Q6 を設計 PR に出し、判断役が Q1〜Q6 = A を選択（PR #764）。Gemini のレビューの G1 から出した Q7・Q8 は判断役が Q7・Q8 = A を、その反映の中で見つかった未消費の `resumed_host_call` の持ち越しについて出した Q9〜Q11 は Q9 = B・Q10 = A・Q11 = A を選択（PR #764）。Q9=B で持ち越しは先に fix-resumed-host-call-leak（[組み込みAPI仕様](embedding-api.md) の小節、実装 PR #771）で直し、本 PR はその done まで一時停止した。再開のとき main `d4bb860` を取り込み、下の「fix-resumed-host-call-leak の後（main `d4bb860`）の事実」を足した。下の前提・実装範囲・受入基準はその形で書いた。設計 PR #764 は審査で原則 3・4 の疑い（`LengthOnly` の value unit 数を出すために、値全体の再帰の走査（`value_units`）を課金も chunk ごとの確認も無いまま実行の経路に入れる）になり閉じた（loop-guard §4.3。このスライスの疑いは 1 件目）。needs-design issue #773 の判断 Q12 = A・Q13 = A を反映し、main `88b14c0` で設計し直した（設計 PR #778。下の「needs-design issue #773 の後（main `88b14c0`）の事実」と、実装範囲・受入基準の Q12・Q13 の項）。その設計 PR に出した判断の候補 Q17 は判断役が Q17 = B を、レビューの指摘から出した Q18 は Q18 = A を選択（PR #778）。選んだ内容と理由は下の「判断の記録」に書く。fix-host-function-call-charge が done（実装 PR #791）になった後、main `d279f20` で前提 2 つ（Q1=A・Q12=A）を確かめ直して満たされていることを確かめ、Q18=A の Deny の形を `{type, length}` に確定して `ready` にした（設計 PR #801。下の「fix-host-function-call-charge の done の後（main `d279f20`）の事実」）。その設計 PR に判断の候補 Q19（登録 host function の監査の値の serialize の延期先）・Q20（callback の後で response の検査で止まった呼び出しの `response_bytes`）を出し、判断役が Q19 = A・Q20 = A を選択（PR #801）。選んだ内容と理由は下の「判断の記録」に書く。設計 PR #801 は審査で原則 7・9 の疑い（「`host_call_units` の持ち方」の項が (a) の未消費の結果で slot の `result_units` は `None` のままとしていたが、resume の文の再評価で同期の呼び出しが slot を置き換えてから止まると、(a) の時点の slot は別の呼び出しのもので、`LengthOnly` の length と `response_bytes` に別の呼び出しの値が出うる。その経路の受入基準も無かった）になり閉じた（loop-guard §4.3。このスライスの疑いは 2 件目）。needs-design issue #802 の判断 Q21 = A・Q22 = A を反映し、main `d279f20` で設計し直した（設計 PR #803。「`host_call_units` の持ち方」・「cooperative の順序」の (a)・「`request_bytes` / `response_bytes`」・AHF-AT-04）。この小節どおりの実装 PR #805 は審査で原則 7・3・9 の疑い（request の `arguments` が引数の数だけ要素を持つ `Public` の `Sequence` で §7.2 の縮退で縮まず、未 grant の呼び出しは arity の検査より前に Deny の triple を積むので、引数の多い呼び出しで event が 60 KiB を超えて監査が `EventTooLarge` で落ちる。その受入基準も無い）になり閉じた（loop-guard §4.3。このスライスの疑いは 3 件目）。needs-design issue #806 で前提の見直し（3 件に共通する原因: 引数・結果ごとの descriptor の metadata を payload に入れるので、payload の量と出どころが script の決めるものに結びつき、それを縛る点が 1 か所に無い）の判断の候補 Q23・Q24 を出し、判断役が Q23 = A・Q24 = A を選択（issue #806）。Q23=A は「大きな変更が要る疑い」（スライスの目標の変更）として選ばれた: 本スライスの目標を「triple を固定の形で出すこと、順序と閉じ方、`request_bytes`・`response_bytes`」に絞り、descriptor の redaction metadata（`Omit` / `TypeOnly` / `LengthOnly`）と §9.1 の Body の畳み方の対応（Q2・Q3・Q17・Q18 と Q21 の `LengthOnly` の部分）は後続の audit-host-function-metadata（`lineage = "audit-host-function-scope"`、`todo`）へ移した。main `8d52e81` で反映した（設計 PR #807。下の「needs-design issue #806 の後（main `8d52e81`）の事実」、実装範囲の「request の payload」「response の payload」、範囲外の先頭の項、観測される変化、AHF-AT-02〜04、判断の記録の Q23・Q24）。Q23=A の前に書いた事実と判断の記録は、その時点の記録として残す。

設計時点（main `42f476a`）の事実（探し方: 登録 host function の入口は `src/eval.rs` を `apply_host_call(`・`start_cooperative_call(`・`finish_cooperative_result(` で grep して呼び出し元を数え、`src/host_function.rs` の `resolve_host_call`・`resolve_cooperative_call` の呼び出し元を `src/` 全体で grep した。どちらも `#[cfg(test)]` を除く）:

- 同期の登録 host function は、文の経路（`prepare_call`、`src/eval.rs:4494-4508`）と式 frame の経路（`src/eval.rs:3096`）の 2 か所から `Evaluator::apply_host_call`（`src/eval.rs:4541-4566`）を通る。`apply_host_call` は `ChargeKind::HostCallAttempt` の課金 → `resolve_host_call`（`src/host_function.rs:554-582`。grant → arity → `HostFunction::call` の順）→ `track_result` で、§7.3 の flush も triple の積み込みもしない。
- cooperative の登録 host function は、文の経路（`eval_cooperative_call`、`src/eval.rs:4661-4680`）と式 frame の経路（`src/eval.rs:3097`）の 2 か所から `start_cooperative_call`（`src/eval.rs:4684-4754`）を通る。`start_cooperative_call` は `HostCallAttempt` の課金 → `resolve_cooperative_call`（`src/host_function.rs:590-611`。grant → arity）→ `next_host_call_id` から call_id を採番（`src/eval.rs:4707-4708`）→ `CooperativeHostFunction::start` で、`Ready` は `finish_cooperative_result`（`src/eval.rs:4764-`）、`Pending` は may_yield なら `pending_host_call` を立てて yield、may_yield でなければ ticket を cancel して catch 不能の `InternalControl`。resume は `resume_host_call`（`src/eval.rs:1709-1727`）が `resumed_host_call` に結果を置き、文の再評価で `finish_cooperative_result` を通る（`src/eval.rs:4670` と式 frame の `:3035`）。どちらも flush も triple もしない。
- call_id の採番は 2 つある。cooperative の call_id は `next_host_call_id`（`src/eval.rs:619`。execution をまたいで 0 へ戻さない）で、`CapabilityCallContext::call_id()`（`src/capability.rs:466`、公開）として adapter に渡り、監査の `Yielded(HostCallPending { call_id })`（`audit_yield_reason_from`、`src/eval.rs:75-`）と、scheduler の handle の経路の公開の `YieldReason::HostCallPending { call_id }`（`src/engine.rs:493`。`ExecutionState::Yielded` と poll の戻り値、`src/engine.rs:738-835`）にも載る。triple の operation_id / call_id は `next_host_operation_id`（`src/eval.rs:625`）から `alloc_host_call_operation_id`（`src/eval.rs:1319-1324`）で採番し、fs と context builtin の triple は call_id = operation_id で出す。いまは両者が別の数で、`HostCallPending` の call_id を triple に結びつける手段が無い。
- `next_host_operation_id` を 0 へ戻す代入は tree に 2 か所ある: `reset_budget`（`src/eval.rs:829`）と `rearm_budget_for_repl`（`src/eval.rs:864`）。`reset_budget` を呼ぶのは `src/eval.rs:5085` のテストだけで、本番で戻すのは `rearm_budget_for_repl` だけである。その呼び出し元は `install_execution_state`（`src/embedding.rs:3468`。`Engine::run`・`run_audited` が通る）と `src/vm.rs` の 3 か所（`:5982`・`:6853`・`:7237`）で、`src/engine.rs` には無い。scheduler の handle の経路（`create_execution`・`start` → `new_handle`、`src/engine.rs:123-203`）は `&mut ExecutionContext` を借りるだけで evaluator の状態を据え直さず、初回 poll の `link_graph` → `begin_execution_from_graph`（`src/engine.rs:1015`、`src/eval.rs:1524-`）も、`reset_step_budget`（`src/eval.rs:1132`。`budget.reset_fuel()` だけ）も counter を戻さない。よって同じ `ExecutionContext` で handle の execution を続けて流すと、2 回目の execution の `next_host_operation_id` は前の execution の続きから始まる（main 42f476a で確かめた）。
- 監査を通さない実行では buffer に積まない: `audit_events` への push はすべて `push_audit_event`（`src/eval.rs:1342-1357`）を通り、`audit_emission_enabled` が偽なら積まない（audit-host-boundary-scope の issue #690 の項）。scheduler の handle の経路（engine-poll）は emission しない（冒頭の逸脱一覧の `HostCallPending` の行）。
- 同期の `Engine::run`・`run_audited` の待ちは `wait_for_host_call`（`src/embedding.rs:3620-`）で、cancel・deadline なら ticket を cancel して `abort_session` し、terminal outcome を返す（監査付きの driver は `src/embedding.rs:3043-3046` でそれを受けて Terminal へ進む）。この経路は pending host call を `Cancelled` / `Detached` の `HostCallFinished` で閉じない（冒頭の逸脱一覧の D-113 の行）。同じ関数には、ほかに terminal へ進む経路が 2 つある: pending に ticket が無い内部不整合（`take_pending_ticket` が `None`、`src/embedding.rs:3624-3632`）と、ticket の結果を `resume_host_call` に渡して call_id 不整合（`pending_host_call` が `None` か call_id が違う）で `Err` が返る場合（`src/embedding.rs:3658-3666`、`src/eval.rs:1709-1727`）。どちらも `abort_session` して `terminal_from_run_error` の outcome を返し、event を積まない。`resume_host_call` は一致したときだけ `pending_host_call` を `None` にするが、どちらの経路でもその後の `abort_session`（`src/embedding.rs:3626`・`:3663`）が `pending_host_call` を `None` にする（`src/eval.rs:1766`。cancel・deadline の経路の `abort_session`（`:3650`）も同じ）。（main `42f476a` の時点の旧案では、このため閉じる operation_id を driver の `call_id` から取るとしていた。Q7=A・Q10=A の反映後は、閉じる operation_id は evaluator が持つ開いた operation_id から取り、`abort_session` が `pending_host_call` を消すより前に `finalize_session` の中で閉じる。置き換え先は実装範囲の「cooperative の順序」。）driver は `wait_for_host_call` の `Err` を 1 か所（`src/embedding.rs:3043-3046`）で受けて Terminal へ進む。この `Err` の経路は Terminal の前に evaluator の buffer を flush しない: `run_audited_driver` が buffer を sink へ配送する（`delivery.flush_events`）のは loop の中の `run_slice` の直後（`src/embedding.rs:3009`）と Link 失敗の経路（`:2992`）だけで、`Err` は `break *outcome`（`:3045`）で loop を抜け、teardown（`:3059-3062`）から `run_audited_inner` の Terminal の組み立て（`:2847-`）まで flush を通らない。`host_effects_may_remain` は `push_audit_event`（`src/eval.rs:1342-1345`）が積む時点で立てるので、積んだだけで配送しない event があっても Terminal には反映される。Link 失敗の経路は、flush が失敗したら `AuditDrive::Failed { withheld: terminal_outcome_from(&outcome, None), failure }` を返す（`:2992-2996`。teardown はしない）。
- fix-resumed-host-call-leak の後（main `d4bb860`）の事実（探し方: `src/eval.rs` を `finalize_session(`・`abort_session(`・`resumed_host_call`・`pending_host_call` で、`src/embedding.rs`・`src/engine.rs` を `abort_session(` で grep した。`#[cfg(test)]` を除く）: `finalize_session`（`src/eval.rs:1778-1799`）は、session があれば commit / rollback のどちらでも、最後に `pending_host_call`・`resumed_host_call` を `None`、`yield_for_host_call`・`yield_for_audit_queue` を `false` にする（`:1795-1798`。session が無ければ先頭の `:1779-1781` で何もせず戻る）。`finalize_session` の呼び出し元は `run_slice` の Terminal の 3 つの道（`:1664`・`:1678`・`:1687`）と `abort_session`（`:1761`）の 4 か所だけである。`abort_session` は `finalize_session` の後にも同じ 4 つを消す（`:1767-1770`。session の無い呼び出しのため）。`abort_session` の呼び出し元は、監査付きの driver の `wait_for_host_call` の 3 経路（`src/embedding.rs:3626`・`:3650`・`:3663`）と flush 失敗で yield 中だった場合（`:3024`）、scheduler の handle の経路の `src/engine.rs:748`（HostCallPending 中の cancel・deadline）・`:772`（`resume_host_call` の不整合）・Drop（`:1308`）である。よって、resume で結果を受け取った後・`take()`（`src/eval.rs:3043`・`:4678`）で消費する前に Terminal になった実行（先頭の checkpoint、部分式の error・予算超過・cancel・deadline）でも、`wait_for_host_call` の打ち切りでも、未消費の結果と pending は `finalize_session` の中で捨てられ、次の execution に残らない（RHL-AT-01〜04、`tests/resumed_host_call_leak.rs` と `src/eval.rs` の `rhl_at_03_*`・`rhl_at_04_*`）。`wait_for_host_call` の 3 経路では、`finalize_session` は `abort_session` の中で、driver が `Err` を受ける（`src/embedding.rs:3043-3046`）より前に走る。監査の event はどの道でも積まない（`HostCallFinished` は登録 host function にまだ無い）。
- 登録 host function の callback（`HostFunction::call`）と cooperative の `start` の panic は、`run_audited_inner` の `catch_host_unwind`（`src/embedding.rs:2796-2830`）1 か所で捕まえて `InternalFailure` の Terminal にする（`src/host_function.rs:552-553` の doc comment）。unwind は driver の `flush_events` を通らないので、その slice で積んだ event は sink に届かない。fs・context builtin の adapter の panic も同じ経路を通る（triple は結果が決まってから積むので、panic した呼び出しの triple は積まれない）。
- descriptor の redaction metadata: `HostFunctionDescriptor` の `argument_audit`（引数 index ごと。空なら全 index `Omit`、`argument_policy`、`src/host_function.rs:256-261`）と `result_audit`（`src/host_function.rs:196-215`）。値の畳み方は `redact`（`src/host_function.rs:138-152`。`Omit` → 記録なし、`TypeOnly` → 型名、`LengthOnly` → 型名と value unit 数（`value_units`、`:169-`。値全体を再帰でたどる））で、どこからも監査の経路に使われていない（`redact` の呼び出し元は `src/host_function.rs` のテストだけ）。
- needs-design issue #773 の後（main `88b14c0`）の事実（探し方: `src/` 全体を `redact(`・`value_units(` で grep して呼び出し元を数え、`apply_host_call`・`start_cooperative_call` の本体を読んだ。`git diff d4bb860 88b14c0 -- src tests` は空で、上の main `d4bb860` の行番号はそのまま当たる）: `value_units`（`src/host_function.rs:169-190`）は budget を持たず、List の要素・Dict の key と value を再帰でたどる。呼ぶのは `redact`（`:138-148`。`LengthOnly` の枝の `:144-147`）だけで、`redact`・`value_units` の呼び出し元は `src/host_function.rs` のテスト（`:885-916`）だけである。同期の `apply_host_call`（`src/eval.rs:4550-4573`）と cooperative の `start_cooperative_call`（`:4693-`）は `HostCallAttempt` の課金と（同期は）結果の `track_result` だけで、引数・結果をたどらない。走査の課金の決まりは [実行予算・協調実行仕様](execution-control.md) §4.1（collection element の走査 1 / element、256 elements または 16 KiB ごとの chunk の前に fuel と cancel / deadline を確認）で、要素数の一括課金の口は `BudgetLedger::charge_elements`（`src/budget.rs:1707-1717`）、`FUEL_ACCOUNTING_REVISION` は 7（`src/budget.rs:50`）。[Capability Model仕様](capability-model.md) §11.2 規則2（grant 後・callback 前の fuel / host-call の課金）・規則3（value unit の定義。overflow は `BudgetExceeded`）・規則4（結果は script へ渡す前に `max_result_bytes` と heap を検査し、超過時は `host_effects_may_remain` へ反映）は、登録 host function の引数・結果をたどる処理をすでに目標にしている。ただし、それを入れるスライスは main ではまだ決まっていない: `docs/slices.toml` の fix-host-function-call-charge（todo、未設計）のコメントは「HostCost の fuel・max_result_bytes を同じスライスに含めるかも設計で決める」で、[Capability Model仕様](capability-model.md) の逸脱一覧の `HostCost` の行（`docs/capability-model.md:27`）の延期先は C8 である（issue #773 の決定の「設計で守ること」(1)）。
- 登録 host function は `HostCalls` と request / response の byte を数えない（[実行予算・協調実行仕様](execution-control.md) の逸脱一覧の行、解消先 fix-host-function-call-charge、todo、設計前）。数えずに triple を足すと issue #694 と同じ疑い（監査付きの実行で buffer が fuel だけを上限に伸びる）になる（上の分割の小節の表の行と、issue #694 の判断 Q3=A）。
- VM は host function を build で拒否する（`ConfigError::HostFunctionsWithExperimentalBackend`、`src/embedding.rs:484`）。VM に登録 host function を呼ぶ経路は無い（[Capability Model仕様](capability-model.md) の逸脱一覧の行）。
- 既存テストの期待値: 監査付きの経路で登録 host function を呼ぶテストは `tests/sync_run_host_call.rs`（SHR-AT。`host_call_yield_resume` で `Yielded(HostCallPending)` と `Resumed` だけを抜き出して比べる）と `tests/engine_api.rs` の e3 の TEC-AT（stdout と fuel を比べる）で、どちらも triple の有無を見ないので、本スライスの triple の追加で期待値は変わらない。`tests/host_function_arity_error.rs`（arity の error の文言）と `tests/scheduler_api.rs`（engine-poll、emission なし）も変わらない。`tests/audit_hostcall.rs`・`tests/audit_redaction.rs`・`tests/vm_parity.rs` の既存のテストは登録 host function を使わないので変わらない（`HostFunctionRegistry`・`register_cooperative` で `tests/` を grep して、登録 host function を使うテストファイルが上の 4 つだけであることを確かめた）。
- fix-host-function-call-charge の done の後（main `d279f20`）の事実（実装 PR #791 の後。ready にする設計 PR #801 で確かめ直した。探し方: `src/eval.rs` を `charge_host_call_arguments(`・`charge_host_call_result(`・`host_call_units`・`next_host_call_id` で、`src/` 全体を `redact(`・`value_units(`・`measure_value_charged(`・`resolve_host_call(` で grep して呼び出し元を数え、`apply_host_call`・`start_cooperative_call`・`finish_cooperative_result` の本体を読んだ。どちらも `#[cfg(test)]` を除く。`git diff 88b14c0 d279f20 --stat -- src` は 8 ファイルで、上の main `42f476a`・`d4bb860`・`88b14c0` の行番号は `src/eval.rs`・`src/host_function.rs`・`src/embedding.rs` でずれている。実装ではこの項の位置を使う）:
  - 経路: 同期の `apply_host_call`（`src/eval.rs:4582-4615`）は `HostCallAttempt` の課金 → `charge_host_call_arguments`（`:4592`、本体 `:4620-4651`）→ `authorize_host_call`（`:4594`。`src/host_function.rs:638-659`、grant → arity）→ `charge_host_cost`（`HostCost` の fuel）→ `invoke_host_function`（`:4608`。`src/host_function.rs:661-675`）→ `charge_host_call_result`（`:4609`、本体 `:4687-`）→ `track_result` の順。`resolve_host_call`（`src/host_function.rs:621-634`）は公開の関数として残るが、呼び出し元は `src/host_function.rs` のテストだけで evaluator からは呼ばれない。cooperative の `start_cooperative_call`（`src/eval.rs:4840-`）は `HostCallAttempt` → `charge_host_call_arguments`（`:4852`）→ `resolve_cooperative_call`（`:4854`。grant → arity）→ `charge_host_cost` → `next_host_call_id` の採番（`:4869-4870`）→ `start`（`:4886`）で、`finish_cooperative_result`（`:4927-`）の `Ok` は `charge_host_call_result`（`:4939`）→ `track_result`。どの経路も §7.3 の flush も triple の積み込みもしない（上の main `42f476a` の事実のまま）。
  - 前提（Q1=A）の確かめ直し: `charge_host_call_arguments` の最後の `charge_host_call_request`（`src/budget.rs:2163-2169` → `charge_host_call_request_with_path` `:2175-2210`）は `Fuel`・`HostCalls`（1）・`HostRequestBytes`・`HostCallBytes` を 1 個の `reserve_all` で予約して commit する。これは capability 判定（`authorize_host_call`・`resolve_cooperative_call`）より前にあり、同期と cooperative の両方で、Allow・Deny・arity の誤りのどの呼び出しも、本スライスが triple を出す位置（capability 判定の後）より前に `max_host_calls` に 1 回数えられている。resume（`finish_cooperative_result`）は数え直さない（`tests/host_function_call_charge.rs` の `hfc_at_02_pending_resume_charges_once`）。未 grant の呼び出しを `try` / `catch` でまわすと `BudgetExceeded(HostCalls)` で止まることは同じファイルの `hfc_at_01_max_host_calls_stops_caught_denied_loop` が確かめている。よって前提（Q1=A）は満たされている。
  - 前提（Q12=A）の確かめ直し: `charge_host_call_arguments` は引数ごとに `measure_value_charged`（`src/host_function.rs:214-259`。worklist で node（Value node と Dict の key）ごとに `charge_fuel(1)` を払い、`charge_fuel`（`src/budget.rs:1698-1706`）は `reserve_all`（`:1632-`）の先頭で cancel・deadline を確かめる。合計の overflow は `fuel_overflow` で `BudgetExceeded(Fuel)`）を呼び、引数ごとの value unit 数・その合計・request の byte を `HostCallUnits`（`src/eval.rs:108-119`）に入れて evaluator の `host_call_units`（`:680`）に置く（`:4647`）。結果は `charge_host_call_result` が同じ関数でたどり、`result_units`・`response_bytes` を同じ slot に書く（`:4699-4702`。`max_result_bytes` の検査と response の byte の課金の前）。どちらも sink の有無と descriptor の `AuditValuePolicy` を見ない。`src/embedding.rs` の単体テスト `hfc_at_04_retained_units_do_not_depend_on_path_sink_or_policy`（`:13531-`）が、`Engine::run`・`run_audited`・小さい slice の 3 経路と `Omit`・`TypeOnly`・`LengthOnly` の組で残る数が同じことを確かめている。value unit 数は `value_units` と同じ値になる（`src/host_function.rs` の単体テスト `hfc_at_04_measure_charges_per_node_and_matches_value_units`）。`redact`・`value_units` の呼び出し元は `src/host_function.rs` の中（`redact` の `LengthOnly` の枝と `value_units` の再帰）とテストだけで、実行の経路からは呼ばれない。256 node の chunk 境界で yield しない分は [実行予算・協調実行仕様](execution-control.md) の逸脱一覧の行（§4.2）にある。よって前提（Q12=A）は満たされている。
  - Deny の引数の数（Q18=A の確定）: `charge_host_call_arguments` は capability 判定の前にあるので、未 grant（Deny）の呼び出しも arity の誤りの呼び出しも、引数ごとの value unit 数が `host_call_units` に残る。よって Deny の監査付きの実行での `LengthOnly` の引数の要素は `{type, length}` になる（AHF-AT-03 に書いた）。引数の走査の途中で止まった呼び出しは数が揃わないが、callback・`start` の前の停止なので triple を出さない（実装範囲の「triple を出さない場合」）。
  - `host_call_units` の持ち方: slot は 1 つで、`charge_host_call_arguments` が呼び出しごとに丸ごと置き換える（`result_units`・`response_bytes` は `None` から始まる）。execution の境界（`finalize_session`・`abort_session`・`rearm_budget_for_repl`）では `None` に戻さない（代入は初期化の `:787` と `:4647` だけ）ので、引数の走査が途中で止まると前の呼び出しの値が残る。本スライスは、その呼び出しの `charge_host_call_arguments` が成功した後の slot だけを読み（`HostCallStarted`・`CapabilityDecision` の前）、結果は同じ呼び出しの `charge_host_call_result` が書いた `result_units` だけを読む。結果の数と byte の読み方（Q21=A。判断役が選択（issue #802））: 結果の `result_units`・`response_bytes` は、同じ呼び出しの `charge_host_call_result` が `Ok` を返した直後に、その呼び出しの中（同期は `apply_host_call`、cooperative は `finish_cooperative_result`）でだけ読み、後から slot を読まない。`track_result` の heap で止まった呼び出しの課金済みの `response_bytes`（Q20=A）も、その呼び出しの中で `charge_host_call_result` の直後に読んだ値を使う。slot が後から別の呼び出しのものになる経路が main `d279f20` にある（issue #802 で確かめ直した）。cooperative の `Pending` は cursor を 1 戻して yield し、resume で文全体を評価し直す（`src/eval.rs:2103-2114`・`:3340-3350`）。格納結果（`resumed_host_call`）を消費するのは cooperative の呼び出しに達した所（`:3071`・`:4825`）なので、`let x = g() + c()` では同期の `g` が先にもう一度 `apply_host_call` を通り、`charge_host_call_arguments` が slot を丸ごと置き換え（`:4647`）、`charge_host_call_result` が `max_result_bytes` の検査の前に `result_units`・`response_bytes` を `Some` にする（`:4699-4702`）。そこで実行が終わる（`max_result_bytes`・response の残量超過・`track_result` の heap・cancel・deadline・fuel）と、`finalize_session` の時点の slot は `g` のもので、`HostCallUnits`（`:108-119`）には呼び出しを見分ける値が無い。`finalize_session` は `resumed_host_call` を捨てるだけである（`:1824`）。よって、resume で受け取ったが script へ写す前に実行が終わった結果（Q7・Q8 の (a)）は slot を読まず、`finish_cooperative_result` の走査と課金を通っていない「数が無い値」として扱う（`LengthOnly` の body は Q17=B のとおり `{type}`、`response_bytes` は Q20=A のとおり 0）。`c` が結果を受け取る通常の経路では、`c` 自身の `charge_host_call_result` が slot を上書きし、その呼び出しの中で読むので `c` の値になる。`request_bytes` は `Pending` より前に積む `HostCallStarted` の field（`src/audit.rs:783`）なので、この経路の影響を受けない。`host_call_units` を読むのは今は `charge_host_cost`（`src/eval.rs:4662-4665`）とテスト用の `last_host_call_units`（`:1034`）だけで、監査は読んでいない。この経路はコードを読んで導いたもので、設計時点ではテストで再現していない（再現は AHF-AT-04 に足した。Q22=A）。探し方: `src/eval.rs` を `host_call_units`・`resumed_host_call`・`yield_for_host_call` で検索した。
  - 既存テストの期待値（追加分）: 登録 host function を使うテストファイルに `tests/host_function_call_charge.rs`（HFC-AT）と `tests/resumed_host_call_leak.rs`（RHL-AT）が増えた（`HostFunctionRegistry`・`register_cooperative` で `tests/` を grep して 6 ファイル）。どちらも sink の event からは Terminal の outcome と `ExecutionStarted` の版しか読まず、件数・順序・sequence を比べないので、triple の追加で期待値は変わらない。HFC-AT-04 の 3 経路の fuel と host の値の一致（`hfc_at_04_paths_agree_on_fuel_and_host_usage`）は、本スライスが fuel を変えない（AHF-AT-05）ので保たれる。`FUEL_ACCOUNTING_REVISION` は 8（HFC-AT-05）で、本スライスは版を変えない。
  - 監査の値の serialize の延期先: [実行予算・協調実行仕様](execution-control.md) の逸脱一覧の §4.1 の行（入っていない fuel の課金点の行）の延期先に「登録 host function の監査の値の serialize は audit-host-function-scope」がある（fix-host-function-call-charge の done PR #791 で書かれた。PR #785 のレビューの 2 周目の指摘 1）。本小節は fuel を変えず（観測される変化と AHF-AT-05）、その serialize を課金しない。この食い違いは判断の候補 Q19 にし、判断役が Q19 = A を選択（PR #801）。範囲外の項と、done PR で行う逸脱一覧の更新はその形で書いた。
  - `request_bytes` / `response_bytes` の値: `HostCallUnits` の `request_bytes` は `charge_host_call_request` で払った byte と同じ値である。`response_bytes` は結果の走査の後・検査と課金の前に slot へ書かれるので、callback の後で `max_result_bytes`（`HostResponseBytes`）の検査で止まった呼び出し（Q13=A）では、slot に値があっても response の byte は課金されていない。このときの event の `response_bytes` は判断の候補 Q20 にし、判断役が Q20 = A を選択（PR #801）。下の「`request_bytes` / `response_bytes`」の項はその形で書いた。
- needs-design issue #806 の後（main `8d52e81`）の事実（実装 PR #805 が審査の疑いで閉じた後。探し方: `src/audit.rs` を `shrink_event_to_fit`・`omit_class_in_field`・`NORMAL_EVENT_MAX_BYTES`・`HostCallStarted {` で、`src/host_function.rs` を `fn validate`・`validate_callable_name` で検索して読んだ。`git diff fdae203 8d52e81 -- src tests` は空で、上の main `d279f20` の項の `src/` の行番号は main `fdae203`・`8d52e81` でもそのまま当たる（`git diff d279f20 fdae203 -- src tests` は設計 PR #803 の時点で空））:
  - §7.2 の縮退: `shrink_event_to_fit`（`src/audit.rs:1532-1549`）は、envelope の overhead と event の encode 長の和が `NORMAL_EVENT_MAX_BYTES`（60 KiB、`:1470`）を超えるとき、Body・Path・Identifier の順に class ごとに `Omitted` へ縮める。`omit_class_in_field`（`:1479-1511`）は class が一致する field だけを縮め、`Public` の field は縮めない。全部縮めても超える event は、journal の `append_normal` が `EventTooLarge` にする（`:1526-1531` の doc comment）。
  - 閉じた実装 PR #805（head `ec61c9a`）は、この小節の Q2=A・Q3=A のとおり、request の `arguments` を引数ごとの要素の列を持つ `Revealed { class: Public, Sequence }` にした（PR のブランチの `src/builtin_core.rs` の `registered_host_call_head`・`fold_registered_value`。`Omit` の引数も要素は 1 つずつ残る）。未 grant の呼び出しは arity の検査より前に Deny の triple を積む（capability → arity の順。[Capability Model仕様](capability-model.md) の逸脱一覧の D-107 の行）ので、要素数は descriptor の arity の上限（1024。`src/host_function.rs:286`・`:301` の `validate`）で抑えられない。審査は、引数 20000 個の未 grant の呼び出しを含む監査付きの実行が `AuditFailed { withheld: Completed, failure: EventTooLarge }` になり、そのあとの grant 済みの呼び出しの callback が走ったことを確かめた（https://github.com/kamonabe1927/Tsumugi/pull/805#issuecomment-7870083683 ）。base（main）は登録 host function の triple を出さないので、悪化に当たる。
  - 固定の形の大きさの材料: `HostCallStarted` の field は `operation_id`・`call_id`・`function`（String）・`request`（`AuditPayload`）・`request_bytes` で（`src/audit.rs:773-784`）、`HostCallFinished` は `outcome`・`response`・`response_bytes`・`error_code`・`effect_status` を足す（`:786-801`）。登録名は `validate_callable_name` で 1..=64 byte に限られる（`src/host_function.rs:336-346`）。`error_code` は `ErrorKind::as_str` の固定の文字列、`rule_id` は `deny-by-default`・`capability-granted`、capability は `host_function` である（実装範囲の「decision・outcome・`effect_status`・`rule_id`」と「`CapabilityDecision` と resource の payload」）。
  - 上の事実の項のうち、value unit 数と `LengthOnly` の畳みに関わる記述（main `88b14c0`・`d279f20` の前提の確かめ直し、「Deny の引数の数」、「`host_call_units` の持ち方」の `{type}` の部分）は、設計時点の記録として残す。Q23=A で本スライスの payload は value unit 数を使わず、`host_call_units` から読むのは `request_bytes`・`response_bytes` だけになる（読み方は Q21=A の「その呼び出しの中でだけ読む」のまま）。
  - 既存テストの期待値: main には登録 host function の triple が無く、`tests/` に payload の形を比べるテストは無い（上の「既存テストの期待値」の 2 項から変わらない。`HostFunctionRegistry`・`register_cooperative` で `tests/` を grep して 6 ファイルのまま）。Q23=A で変わるのは本小節の受入基準の期待値（AHF-AT-03・AHF-AT-04 の response body）だけで、既存テストの期待値は変わらない。

- **前提（Q1=A。判断役が選択（PR #764））**: fix-host-function-call-charge（登録 host function を capability 判定の前に host call として回数・request/response の byte で課金する）を先に入れ、本スライスの `depends_on` に足す。本スライスは課金を変えない。fix-host-function-call-charge が done になるまで本スライスは `todo` のまま（documentation-guide「ready の条件」の 3）で、done の後の設計 PR で、本小節の前提（triple を出す呼び出しが、その前に `max_host_calls` に数えられていること）を今の main で確かめ直してから `ready` にする。main `d279f20` で確かめ直し、満たされている（上の「fix-host-function-call-charge の done の後」の事実の「前提（Q1=A）の確かめ直し」）。
- **前提（Q12=A。判断役が選択（issue #773））**: fix-host-function-call-charge（または main でその役目を持つスライス）が、sink の有無と descriptor の `AuditValuePolicy` によらず、登録 host function の引数ごとの value unit 数（callback・`start` の前）と結果の value unit 数（script へ渡す前）を、[実行予算・協調実行仕様](execution-control.md) §4.1 の課金つきの走査（1 / node、256 node ごとの chunk の前に fuel と cancel / deadline を確認、overflow は `BudgetExceeded`）で求め、evaluator に残していること。本スライスはその数を監査に使い、監査のために値をたどり直さない（`redact`・`value_units` を実行の経路から呼ばない）。これは事実ではなく前提で、main `88b14c0` では満たされていない（上の事実）。ready にする設計 PR で今の main のコードで確かめ直し、満たされていなければ `ready` にしない（そのときの戻り先は issue #773 の Q12 の C: `LengthOnly` を `{type}` だけで出し、length を後続のスライスへ送る）。同じ確かめ直しで、前提の走査が未 grant（Deny）の呼び出しの引数をたどって value unit 数を残すかどうかもコードで確かめ、Deny の監査付きの実行での `LengthOnly` の要素の形（数が残らなければ `{type}`、残れば `{type, length}`。下の「要素の畳み方」の規則のまま）をどちらか 1 つに確定して AHF-AT-03 に書く。確定するまで `ready` にしない（Q18=A。判断役が選択（PR #778））。この前提の文には、数を求めるのが capability 判定の前か後かの条件を足さない（fix-host-function-call-charge の設計は本小節に縛られない）。main `d279f20` で確かめ直し、満たされている（上の「fix-host-function-call-charge の done の後」の事実の「前提（Q12=A）の確かめ直し」）。前提の走査は capability 判定の前にあり、Deny の呼び出しの引数にも数が残るので、Deny の `LengthOnly` の要素は `{type, length}` に確定した（AHF-AT-03）。Q23=A（判断役が選択（issue #806））の後、本スライスの payload は value unit 数を使わない（実装範囲の「request の payload」）。この前提で残る数は、引数・結果ごとの畳みを受け持つ後続の audit-host-function-metadata が使う。本スライスが `host_call_units` から読むのは `request_bytes`・`response_bytes` だけである。
- **実装範囲**（tree だけ。VM は host function を build で拒否するので経路が無い）:
  - 対象の位置: `apply_host_call` と `start_cooperative_call`・`finish_cooperative_result`（上の事実の 2 関数とその呼び出し元 4 か所すべてを通る）。`ChargeKind::HostCallAttempt` の課金の直前で §7.3 の host call 開始前の flush（`flush_charges_before_host_call`）を行う。triple の積み込みは `push_host_call_events`、発番は `alloc_host_call_operation_id` で、drain 時の容量チェックと `host_effects_may_remain` の flag は fs・context builtin と同じ経路をそのまま通す。
  - triple を出さない場合: callback・`start` を呼ぶ前に止まった呼び出し（host call attempt の課金、fix-host-function-call-charge が入れる回数・request の byte・引数の走査の課金）と、arity の誤り（Q4=A）は triple を出さない（callback・`start` は 0 回）。
  - callback の後で止まった呼び出し（Q13=A。判断役が選択（issue #773））: callback・`start` を呼んだ後に止まったもの（fix-host-function-call-charge が入れる結果の走査・response の byte・`max_result_bytes` の課金や検査と、`track_result` の heap の停止）は、grant 済みの `Err` と同じく Allow / `HostError` / `Unknown` / `error_code` = その停止の kind の文字列（`ErrorKind::as_str`）/ rule `capability-granted` で閉じ、response の `body` は `Omitted { class: Body, original_bytes: 0 }`（走査を終えていない値の長さは出さない）にしてから Terminal へ進む。Terminal の `host_effects_may_remain` は `true` になる。前か後かの境は「callback・`start` を呼んだかどうか」で決め、課金の種類の名前では分けない。同期と cooperative の `Ready` は 3 event をまとめて積む。cooperative の `Pending` の後に resume の結果の検査で止まったときは、`HostCallStarted`・`CapabilityDecision` は積んだあとなので、同じ operation_id の `HostCallFinished` を 1 件だけ積む（Q5=A、AHF-AT-04 の「1 つの operation_id の `HostCallFinished` は 1 件以下」）。
  - 組み立ては、登録 host function 用の新しい共有関数（`src/builtin_core.rs` か `src/host_function.rs`。fs の `host_call_triple_with_bodies` と context builtin の `context_host_call_triple` とは別にし、それらの分類には触らない）にする。同期と cooperative はこの関数を使い、写しを作らない。
  - decision・outcome・`effect_status`・`rule_id`（Q4=A）: 未 grant（`resolve_*` の `capability` error）は Deny / `Denied` / `effect_status = None` / `error_code = capability` / rule `deny-by-default`。grant 済みで結果が `Ok` なら Allow / `Success` / `Committed` / rule `capability-granted`。grant 済みで `Err`（`HostCallError::Host` の `host`、`AdapterError` の写像、`track_result` の heap の停止、may_yield でない `Pending` の `InternalControl` を含む）は kind によらず Allow / `HostError` / `Unknown` / `error_code` = その error の kind の文字列（`ErrorKind::as_str`）/ rule `capability-granted`。登録 host function は不透明な host の処理で、[Capability Model仕様](capability-model.md) §11.2 規則4 と [実行予算・協調実行仕様](execution-control.md) §10 が callback の副作用を rollback しない効果に挙げるので、Allow は外部の状態を変えうるものとして扱う。
  - `CapabilityDecision` と resource の payload: `capability` は `host_function`（`CapabilityKind::HostFunction` の snake_case）、`action` は host function の公開名、`rule_id` は上のとおり。resource の payload は `capability`・`action`・`rule_id` の 3 つの Identifier。`call_id` は `Some(operation_id)`。
  - request の payload（Q23=A。判断役が選択（issue #806））: `function`（Identifier、公開名）と `arguments`（`Omitted { class: Body, original_bytes: 0 }` の 1 つ。引数の数・値・descriptor の `argument_audit` によらない）。request の `body` は `Omitted { class: Body, original_bytes: 0 }`。引数ごとの要素の列は作らず、値・型名・value unit 数を payload に入れない（triple の組み立てから `redact`・`value_units`・`value_type_name` を呼ばない）。descriptor の `argument_audit`・`result_audit` による引数・結果ごとの畳み（設計 PR #764 の Q2=A・Q3=A、PR #778 の Q17=B・Q18=A、issue #802 の Q21=A のうち `LengthOnly` の length の部分）は後続の audit-host-function-metadata へ移した（範囲外の先頭の項）。下の判断の記録の Q2・Q3・Q17・Q18 は、その時点の記録として残し、本スライスの実装範囲には当てない。
    - 開示の向き: 出すのは descriptor の宣言（`Omit` / `TypeOnly` / `LengthOnly`）より狭い側（どの宣言でも `Omit` と同じ）で、[Capability Model仕様](capability-model.md) §11.3 の「default は `Omit`」「secret を扱う function は `Omit` を必須」を弱めない。§9.1 の allow-list（`reveal_body_fields`・`max_revealed_body_bytes`）でも、`arguments`・request / response の `body` は `Revealed` にしない（Q2=A の読み方「§9.1 の allow-list の文は Reveal の必要条件で、十分条件ではない」はそのまま当たる）。
    - 大きさ: triple の 3 event の payload と field は、固定の field、64 byte までの登録名、固定の文字列（capability `host_function`、rule id、`ErrorKind::as_str`）、id と課金で決まる整数（`request_bytes`・`response_bytes`）だけでできていて、script の決める引数の数・値の大きさ・評価の順で変わらない（上の「needs-design issue #806 の後」の事実）。
  - response の payload（Q23=A。判断役が選択（issue #806））: `body` は結果・descriptor の `result_audit`・outcome によらず `Omitted { class: Body, original_bytes: 0 }`（`Ok` の値も畳まない。`Err` と、上の callback の後で止まった呼び出し（Q13=A）は今までどおり同じ形）。
  - `request_bytes` / `response_bytes`（event の field）: その呼び出しが fix-host-function-call-charge の課金に使った request / response の byte 長（その課金が 0 なら 0）。`request_bytes` は `HostCallUnits` の `request_bytes`。`response_bytes` は response の byte を課金した（commit した）呼び出しでは `HostCallUnits` の `response_bytes` で、課金の前に止まった呼び出し（callback の後で `max_result_bytes` の検査か `charge_host_response_bytes` の上限で止まったもの。Q13=A）と `Err`・Deny・`Pending` の打ち切り、`finalize_session` の (a) で閉じる未消費の resume の結果（Q21=A。判断役が選択（issue #802））では 0（Q20=A。判断役が選択（PR #801）。走査して slot に値があっても、課金していない byte は出さない）。callback の後で `track_result` の heap で止まった呼び出しは、response の byte を課金した後なので課金した値を出す。
  - cooperative の順序（Q5=A）: `Ready` は同期と同じく結果が決まってから 3 event を積む。`Pending`（may_yield）は `start` を呼ぶ前に発番し、`HostCallStarted` と `CapabilityDecision`（Allow）を `Yielded(HostCallPending)` より前に積み、`HostCallFinished` は resume の結果を `finish_cooperative_result` で式結果へ写すとき（値を script に公開する前）に積む。pending の operation_id は `PendingHostCall` に持たせる。may_yield でない文脈の `Pending` は、`Ready` と同じく ticket を cancel して `InternalControl` の error が決まった時点で 3 event（Allow / `HostError` / `Unknown` / `error_code = internal_control`）をまとめて積む（main `d4bb860` の `src/eval.rs:4739-4748`）。発番は Q6=A により、`Ready`・`Pending` のどちらになる呼び出しでも `start` を呼ぶ前である。監査付きの同期 driver（`run_audited_driver`）の `wait_for_host_call` が cancel・deadline で待ちを打ち切ったときは、Terminal より前にその operation_id の `HostCallFinished { outcome: Detached, effect_status: Unknown, error_code: None }` を積む（`start` は呼ばれていて外部効果が始まったか分からないので、§6.1 の「開始後に完了不明なら `Detached/Unknown`」）。上の事実の内部不整合の 2 経路（ticket が無い、`resume_host_call` の call_id 不整合）でも、同じく Terminal より前に `HostCallFinished { Detached, Unknown, error_code: None }` で閉じる（Q5=A の「開始した host call が監査に残り、閉じる」の範囲。どちらも `start` は `Pending` を返していて外部効果の完了は分からず、call_id 不整合で受け取った結果はその host call のものと確かめられないので script にも監査にも出さない）。閉じる処理（Q7=A・Q10=A。判断役が選択（PR #764））は `finalize_session` の中の 1 か所に置き、fix-resumed-host-call-leak が置いた「捨てる」処理（上の main `d4bb860` の事実）の前で行う。evaluator は、`Pending` で `HostCallStarted` を積み `HostCallFinished` をまだ積んでいない operation_id（開いた host call）を持つ（置き場所は実装で決めてよい。`PendingHostCall`・`resumed_host_call` の call_id は Q6=A で operation_id と同じ）。`finalize_session` は session があるとき、開いた operation_id が残っていれば、それを 1 回だけ取り出して `HostCallFinished` を積み、そのあと捨てる。値は次のとおり。(a) resume で受け取った結果が未消費で残っている（`resumed_host_call` の call_id がその operation_id）なら、Q8=A により `finish_cooperative_result` で閉じるときと同じ値（`Ok` は Allow 側の `Success` / `Committed`、`Err` は `HostError` / `Unknown` / `error_code` = その error の kind。値は script に出さない。(a) の結果は `finish_cooperative_result` の走査と課金を通っていないので、value unit 数も課金した response の byte も無い。`host_call_units` の slot は読まない（resume の文の再評価で別の呼び出しのものに置き換わっていることがある。上の「`host_call_units` の持ち方」。Q21=A。判断役が選択（issue #802））。response の `body` は上の「response の payload」のとおり policy によらず `Omitted { class: Body, original_bytes: 0 }`（Q23=A。判断役が選択（issue #806））。`response_bytes` は課金していないので 0（Q20=A）。`Err` の body は Q13=A・Q4=A のとおり `Omitted { class: Body, original_bytes: 0 }`）。(b) それ以外（結果を受け取っていない、または call_id 不整合で受け取った結果をその host call のものと確かめられない）は `HostCallFinished { outcome: Detached, effect_status: Unknown, error_code: None }`（`start` は呼ばれていて外部効果の完了は分からないので、§6.1 の「開始後に完了不明なら `Detached/Unknown`」）。これで、`wait_for_host_call` の 3 経路（cancel・deadline、ticket が無い、call_id 不整合。どれも `abort_session` → `finalize_session` を通る）と、resume の後の slice の Terminal（`run_slice` の Terminal の 3 つの道。`Ok` で結果が残る場合も含む）を、経路ごとの写しを作らずに閉じる。`finish_cooperative_result` で閉じたものは開いた operation_id から外れているので閉じ直さず、`abort_session` が `finalize_session` の後に消す行（`src/eval.rs:1767-1770`）も閉じる処理を持たないので、同じ operation_id の `HostCallFinished` を 2 度積まない。配送: `run_slice` の Terminal の道で積んだものは run_slice の直後の既存の `delivery.flush_events`（`src/embedding.rs:3009`）で Terminal より前に届く。`wait_for_host_call` の `Err` の経路は flush を通らずに Terminal へ進む（上の事実）ので、driver は `Err` を受ける 1 か所（`src/embedding.rs:3043-3046`）で、loop を抜ける前に `delivery.flush_events(context, journal)` を呼んで sink へ配送する。その flush が失敗したら、Link 失敗の経路（`src/embedding.rs:2992-2996`）と同じく `AuditDrive::Failed { withheld: terminal_outcome_from(&outcome, None), failure }` を返し、その前に loop の flush 失敗の経路（`:3009-3030`）と同じ teardown（`clear_capabilities`・`clear_host_registry`）をする（session は `wait_for_host_call` が `abort_session` 済み）。flush 自体が失敗する道（`:3009-3030` の `AuditDrive::Failed` と、この追加の flush の失敗）は sink に届けられないので閉じる event は届かず、今の Failed（§10.1 の fail-closed）のままとする（Q7=A）。scheduler の handle の経路の `abort_session`（`src/engine.rs:748`・`:772`・Drop の `:1308`）と Terminal も同じ `finalize_session` を通るが、監査を通さない（`audit_emission_enabled` が偽で `push_audit_event` が積まない）ので event は増えない（範囲外の engine-poll の行のまま）。
  - call_id の一本化（Q6=A）: cooperative の call_id を `alloc_host_call_operation_id` の値にし、`next_host_call_id` をやめる。`CapabilityCallContext::call_id()`・`PendingHostCall`・`resume_host_call`・監査の `Yielded(HostCallPending { call_id })`・公開の `YieldReason::HostCallPending { call_id }`（scheduler の handle の経路も含む）はその値を使い、triple の operation_id / call_id と同じになる。`alloc_host_call_operation_id` は `audit_emission_enabled` に依らずに数えるので、監査を通さない経路（scheduler の handle、CLI）でも同じ規則で採番する。
  - 1 呼び出し 1 組: §8 規則3 のとおり集約しない（audit-host-boundary-scope の Q5=A と同じ）。
- **範囲外**:
  - descriptor の `argument_audit`・`result_audit` による引数・結果ごとの畳み（`TypeOnly` の型名、`LengthOnly` の型名と value unit 数、要素ごとの `original_bytes`）を triple の payload に載せること（Q23=A。判断役が選択（issue #806））。後続の audit-host-function-metadata（`slices.toml` の `todo`、`lineage = "audit-host-function-scope"`、`depends_on` に本スライス）へ移した。後続の設計の最初の要件は、payload に入る引数・結果の metadata の量を 1 か所で縛ること（例: §7.2 の縮退が効く class に載せる、host が宣言した arity の上限に結びつける。D-107 の順との関係を含む）。[Capability Model仕様](capability-model.md) §11.3（Phase 6 の audit sink は descriptor の metadata を使う）との差は、その逸脱一覧の行（issue #806 の反映の設計 PR で足した）が持つ。本書 §9.1（「host call 引数は `fields["arguments"] = Sequence(...)`」で argument index ごとに redaction でき、`original_bytes` は redaction 前の canonical subtree payload 長で omit 後も保持する）とも食い違う: 本スライスの `arguments` は引数ごとの `Sequence` でなく 1 つの `Omitted { class: Body, original_bytes: 0 }` で、引数があっても `original_bytes` は 0 である（fs・context builtin・import resolver の triple は §9.1 のとおりで変えない）。この差は done PR で冒頭の逸脱一覧に行を足して記録し、延期先を audit-host-function-metadata にする（下の「done PR で行う逸脱一覧の更新」。PR #807 のレビューの指摘 1）。
  - 登録 host function の引数・結果の値の走査と、その課金・chunk ごとの確認・overflow の扱い（value unit 数を求めること。Q12=A で前提の fix-host-function-call-charge の 1 か所に集める）。本スライスは監査のために値をたどらない。
  - 登録 host function の課金（回数・request/response の byte・`HostCost` の fuel・`max_result_bytes`）。fix-host-function-call-charge と [Capability Model仕様](capability-model.md) の逸脱一覧（§11.2）の行。本スライスは課金を変えない。
  - arity の検査の位置（引数の評価より後で、capability → arity の順。[Capability Model仕様](capability-model.md) の逸脱一覧の D-107 の行）。本スライスは順を変えない。
  - VM（host function を build で拒否する間は経路が無い。VM に host function を入れるスライスで VM に広げる。そのスライスで本小節の共有関数を使い、[開発ループ手順書](loop-runbook.md) §6.7 の差分テストを足す）。
  - scheduler の handle の経路（engine-poll）の emission と、その cancel・drop で pending host call を `Cancelled` / `Detached` で閉じること（冒頭の逸脱一覧の D-113 の行のうち engine-poll の分）。本スライスが閉じるのは監査付きの同期 driver（`Engine::run` と `run_audited` が通る `run_audited_driver`。`Engine::run` も公開の入口として監査付きの経路を通る、`src/embedding.rs:2370-2387`）の待ちの打ち切りと、resume の後の slice の Terminal（Q7=A）だけで（閉じる処理を置く `finalize_session` は handle の経路も通るが、監査を通さないので event を積まない）、監査を通さない CLI の経路は event を積まないので変わらない。
  - §8 規則5/6 の timing と §11 の atomic reserve（逸脱一覧の A-1 の行）。fs・context builtin と同じ deferred drain で積む。
  - redaction policy の規則（§9.1 の class・mode・`fold_audit_field`・`fold_body_field`）と descriptor の型（`AuditValuePolicy`・`HostFunctionDescriptor`）。どちらも変えない。
  - import resolver（`audit-import-resolver-scope`）と `env`（fix-env-key-audit-bytes）の triple。
  - 登録 host function の callback（`HostFunction::call`）と cooperative の `start` の panic（レビューの指摘 2 = A。判断役が選択（PR #764））。(1) panic した呼び出しの triple は出さない。実行は今のまま `catch_host_unwind` で `InternalFailure` の Terminal になり、context を poison する。(2) そのとき Terminal の `host_effects_may_remain` は、その実行で panic より前に完了した Allow の host call（fs・context builtin と、本スライスの登録 host function で、`HostCallFinished` の `effect_status` が `Committed` / `Unknown` のもの）が無ければ `false` のままである。flag を立てるのは `push_audit_event`（`src/eval.rs:1342-1345`）が `effect_status` が `None` でない `HostCallFinished` を積むときだけで（`audit_event_marks_host_effect`、`src/builtin_core.rs:1820-1826`）、`HostCallStarted`・`CapabilityDecision` では立たない（main 42f476a）。cooperative の呼び出しが `Pending` を返した後の待ちの中には host のコードは無い（ticket の `HostCallTicket`・`TicketErased` は crate のコード、`src/host_pending.rs:108-165`・`:254-285`。host の `complete` は executor の thread で走る）。仮に crate の内部で panic しても、配送済みなのは `HostCallStarted`・`CapabilityDecision` だけで `HostCallFinished` は積まれないので、flag は同じく（先に完了した Allow の host call が無ければ）`false` のままである。(3) done PR で、冒頭の逸脱一覧に「host call の途中の panic では、panic した呼び出しの triple を出さず（開いた host call を `Detached/Unknown` で閉じない）、その slice で積んだ未配送の event も sink に届かない」の行を足し、後続のスライスで扱うと書く。登録 host function・fs・context builtin の adapter の panic と、panic 時に未配送の buffer が届かないことは、どれも driver が unwind の経路で buffer を配送しないことが原因なので、別の行に分けず同じ 1 行にする（後続のスライスの ID・order はこのスライスでは決めない）。
  - 登録 host function の監査の値（triple の payload）の serialize の fuel（Q19=A。判断役が選択（PR #801））。本スライスは script の fuel を変えない（観測される変化と AHF-AT-05。fuel が sink の有無と redaction の設定で変わらないこと、[実行予算・協調実行仕様](execution-control.md) の fuel-bulk-charge-b の判断 Q2=A の理由（原則 5）と同じ）。その逸脱一覧の §4.1 の行の延期先「登録 host function の監査の値の serialize は audit-host-function-scope」は、done PR で、ほかの監査の serialize と同じ「未設計」に直す（下の「done PR で行う逸脱一覧の更新」）。
- **観測される変化**:
  - 監査付きの実行（`Engine::run_audited` と、記録を残さない sink を通す `Engine::run` の監査の経路）で、登録 host function の呼び出し 1 回ごとに triple（3 event）が増え、その前に `BudgetCharged` の flush が入りうる。event 数・sequence・audit drain queue の byte・`max_events` の消費が増え、後続の host call の operation_id がずれる。
  - Allow の登録 host function を呼んだ実行の Terminal の `host_effects_may_remain` が `true` になる（Q4=A）。callback・`start` の後に結果の走査・検査で止まった実行も、その呼び出しの triple が残り `true` になる（Q13=A）。
  - cooperative の adapter が `CapabilityCallContext::call_id()` で受け取る値と、scheduler の handle の経路で host が受け取る公開の `YieldReason::HostCallPending { call_id }` の値が、host call 全体の operation_id（fs・context builtin の呼び出しも同じ列で数える）になる（Q6=A）。監査付きの経路（`Engine::run`・`run_audited`）では `rearm_budget_for_repl` で execution ごとに 0 始まりになる。scheduler の handle の経路では counter を戻さないので、`ExecutionContext` を使い回すと前の execution の続きから振られる（いまの `next_host_call_id` と同じく execution をまたいで増える。数える対象が cooperative の呼び出しだけから host call 全体に変わる）。execution の中での単調増加と、pending との一致（`resume_host_call`）はどちらの経路でも保たれる。いまは execution をまたいで増える cooperative の呼び出しだけの番号である。alpha 段階の組み込み API の値の意味の変更で、型と入口は変えない。
  - script の値・error・出力・fuel・heap・budget のカウンタは変わらない（Q12=A・Q23=A: 本スライスは値をたどらず、value unit 数も payload に使わないので、fuel は sink の有無と descriptor の `AuditValuePolicy` によらず同じ）。版（`language_revision`・`fuel_accounting_revision`・`heap_accounting_revision`）と audit schema（§7.2 の型）は変えない。
  - 1 呼び出しの event の byte は、引数の数・値によらない定数の上限で抑えられる（Q23=A・Q24=A。判断役が選択（issue #806））。上限を決めているのは payload の固定の形（実装範囲の「request の payload」の「大きさ」）で、§7.2 の縮退（`shrink_event_to_fit`）にも arity の上限にも頼らない。登録名は 1 event に高々 2 回（`HostCallStarted` の `function` と payload の `function`、`CapabilityDecision` の `action` と resource の `action`）で、ほかは固定の文字列と整数なので、§7.2 の通常 event の 60 KiB（`NORMAL_EVENT_MAX_BYTES`）より桁違いに小さく、本スライスの event は縮退にも `EventTooLarge` にも当たらない。引数の数は今も arity の上限（1024）で抑えられない（未 grant の呼び出しは arity の検査より前に Deny の triple を出す。D-107 の順。`parse_args` に個数の上限は無い）が、その数は event の大きさに入らない。件数は前提の fix-host-function-call-charge の `max_host_calls` で有界になる（PR #778 レビューの指摘 2）。審査が再現した経路（引数 20000 個の未 grant の呼び出し）は AHF-AT-02 で確かめる。
- **受入基準**:
  - **AHF-AT-01（同期の Allow と host error）**: host function を grant した root で同期の登録 host function を呼ぶ監査付きの実行で、呼び出しごとに `HostCallStarted` → `CapabilityDecision` → `HostCallFinished` が 1 組ずつ同じ operation_id・call_id で並び、operation_id は fs・context builtin と同じ列で単調に振られる。各 `HostCallStarted` の直前までに、それより前の消費の `BudgetCharged` が出ている（§7.3）。成功は Allow / `Success` / `Committed` / rule `capability-granted`、capability `host_function`・action は公開名。`HostCallError::Host` を返す callback は Allow / `HostError` / `error_code = host` / `Unknown`。どちらも Terminal の `host_effects_may_remain` が `true`。式 frame の経路（引数に呼び出しを含む call）でも同じ。登録 host function を 1 回だけ呼んで成功する実行で、`HostCallFinished` の `request_bytes` / `response_bytes` が、同じ実行の `BudgetCharged` の `HostRequestBytes` / `HostResponseBytes` の `committed_delta` の合計と等しい（Q20=A）。確かめ方: `tests/audit_hostcall.rs` に足すテスト。
  - **AHF-AT-02（Deny と、triple を出さない呼び出し）**: 未 grant の同期・cooperative の呼び出しは Deny / `Denied` / `effect_status = None` / `error_code = capability` / rule `deny-by-default` で、callback・`start` は 0 回。arity の誤りと、host call attempt・fix-host-function-call-charge の課金で止まる呼び出しは triple を出さない。Deny だけの実行の Terminal は `host_effects_may_remain = false`。callback を呼んだ後に結果の検査で止まる同期の呼び出し（fix-host-function-call-charge が入れる結果の上限か、`max_heap_bytes` を結果の `track_result` で超える大きさの結果）は、triple が 1 組出て Allow / `HostError` / `Unknown` / `error_code` = その停止の kind、response の `body` が `Omitted { class: Body, original_bytes: 0 }`、callback は 1 回、Terminal の `host_effects_may_remain` が `true`（Q13=A）。その `HostCallFinished` の `response_bytes` は、結果の上限で止まった呼び出しでは 0（走査で測った byte があっても課金していないので出さない）、`track_result` の heap で止まった呼び出しでは同じ実行の `BudgetCharged` の `HostResponseBytes` の `committed_delta` の合計と等しい（Q20=A）。関数本体の中で未 grant の呼び出しを `try` / `catch` でまわす実行は `BudgetExceeded(HostCalls)` で止まり、配送された `HostCallStarted` の件数が `max_host_calls` 以下。引数の多い Deny の呼び出し（Q24=A。判断役が選択（issue #806））: 登録済み・未 grant の同期の関数を `try` の中で引数 20000 個で呼び、続けて grant 済みの同期の関数を 1 回呼ぶ script を監査付きで流すと、実行は `Completed` で `AuditFailed` にならず、両方の呼び出しの triple が sink に届き、Deny の `HostCallStarted` の envelope の encode 長が 60 KiB（`NORMAL_EVENT_MAX_BYTES`）以下で、その `arguments` は `Omitted { class: Body, original_bytes: 0 }` である。確かめ方: `tests/audit_hostcall.rs` に足すテスト。
  - **AHF-AT-03（descriptor の redaction metadata によらない固定の形と secret の非露出）**: `argument_audit` に `Omit`・`TypeOnly`・`LengthOnly` を並べ `result_audit` を `LengthOnly` にした host function を grant して呼ぶ監査付きの実行で、request の `arguments`・`body` と response の `body` がどれも `Omitted { class: Body, original_bytes: 0 }` で、要素の列・型名・length を持たない（Q23=A。判断役が選択（issue #806））。同じ script・同じ引数・結果で、`argument_audit`・`result_audit` を全部 `Omit` にした登録と比べ、sink に届いた triple の 3 event（`AuditEvent`）が一致する。同じ descriptor の host function を grant せずに呼ぶ（Deny）監査付きの実行でも `arguments` は同じ `Omitted` で、消費 fuel は全部 `Omit` の登録で同じ呼び出しをした実行と一致する（Q12=A。走査は policy に依らない）。テスト用 shim（`audit_redaction_policy_for_test`）でその host function の request / response の field を allow-list に入れ `max_revealed_body_bytes` を十分にとっても、`Revealed` にならず、encode した envelope の byte 列に fake secret の本文が現れない（TM-AT-10・CAP-AT-22 の Phase 6 の分）。確かめ方: `tests/audit_redaction.rs` に足すテスト。
  - **AHF-AT-04（cooperative の順序と call_id）**: `Ready` を返す adapter は AHF-AT-01 と同じ triple。`Pending` を返してあとで完了する adapter で、`HostCallStarted` → `CapabilityDecision(Allow)` → `Yielded(HostCallPending { call_id })` → `Resumed` → `HostCallFinished` の順に並び、`call_id` と adapter が受け取った `CapabilityCallContext::call_id()` と triple の operation_id が同じ値。cancel と deadline で待ちを打ち切った監査付きの実行では、sink に届いた event 列で Terminal の前に同じ operation_id の `HostCallFinished { Detached, Unknown }` があり、Terminal の `host_effects_may_remain` が `true`。`Pending` の後に完了した結果を resume で受け取り、script に写す前の slice（先頭の checkpoint）で cancel した監査付きの実行（Q7=A・Q8=A）では、sink に届いた event 列で `Resumed` の後・Terminal の前に同じ operation_id の `HostCallFinished` が 1 件だけあり、その値は受け取った結果から出す（`Ok` なら `Success` / `Committed`）。Terminal の `host_effects_may_remain` が `true`。同じ (a) で、resume の文の再評価で同期の呼び出しが slot を置き換えてから止まる経路（Q21=A・Q22=A。判断役が選択（issue #802））: script `let x = g() + c()` で、同期の `g`（`result_audit = Omit`。状態を持つ callback で呼ぶたびに長さの違う Str を返し、2 回目の結果だけが `max_result_bytes` を超える。response の残量は `max_result_bytes` より大きくする。止まる順は callback の回数で決め、時刻やスレッドに頼らない）と cooperative の `c`（`result_audit = LengthOnly`。`Pending` を返したあと `Ok` で完了する）を grant して監査付きで流すと、sink に届いた event 列で、`c` の operation_id の `HostCallFinished` が `Resumed` の後・Terminal の前に 1 件だけあり、その response body は `Omitted { class: Body, original_bytes: 0 }`（Q23=A。判断役が選択（issue #806））で、`response_bytes` は 0 である。2 回目の `g` の `HostCallFinished` は Q13=A の形（response body は `Omitted`、`response_bytes` は 0。Q20=A）である。1 回目と 2 回目の `g` の結果と `c` の結果は byte を互いに違う値にし、どの呼び出しの `response_bytes` が漏れても期待値と食い違うようにする。どの実行でも、1 つの operation_id の `HostCallFinished` は 1 件以下である。scheduler の handle の経路（監査なし）で、grant した同期の登録 host function を 1 回呼んでから `Pending` を返す cooperative の adapter を呼ぶ script では、`YieldReason::HostCallPending { call_id }` と `CapabilityCallContext::call_id()` がどちらも 1（同期の呼び出しが 0 を使う。いまの `next_host_call_id` では 0）で同じ値（Q6=A）。確かめ方: `tests/sync_run_host_call.rs` に足すテスト（監査付きの 3 経路。cancel・deadline の打ち切り、先頭の checkpoint の cancel の (a)、再評価の後の (a)）と `tests/scheduler_api.rs` に足すテスト。scheduler の期待値（同期 1 回のあとの cooperative が 1）は、そのテストのために新しく作った `ExecutionContext` で 1 回だけ流す前提の値である（handle の経路は counter を 0 へ戻さないので、context を使い回すと続きから振られる。設計時点の事実を参照。PR #764 レビュー指摘 1 の決定 Q1=A）。内部不整合の 2 経路（ticket が無い、call_id 不整合）は公開の入口から起こせないので、閉じる処理が cancel・deadline と resume の後の slice の Terminal と同じ 1 か所（`finalize_session` の捨てる前）にあり、driver の追加の flush が `wait_for_host_call` の `Err` を受ける 1 か所にあることをレビューで差分から確かめる。resume の後の slice の cancel は `tests/resumed_host_call_leak.rs` の RHL-AT-01 と同じ組み立て（`Pending` → 完了 + cancel）で起こせる。
  - **AHF-AT-05（変えないもの）**: 監査を通さない実行（CLI の shim と、scheduler の handle の経路）では、登録 host function を呼んでも監査の buffer に積まれない（tree の `audit_buffered_counts` が 0 のまま）。`tests/sync_run_host_call.rs`（SHR-AT）・`tests/host_function_arity_error.rs`・`tests/engine_api.rs`・`tests/scheduler_api.rs`・`tests/audit_hostcall.rs`・`tests/audit_redaction.rs`・`tests/vm_parity.rs` の既存のテストは変更なしで通り、script の値・出力・fuel・heap・budget のカウンタが triple の有無で変わらない（同じ script を監査付きと監査なしで流して比べる）。同じ script と同じ引数・結果で、descriptor の `argument_audit`・`result_audit` を全部 `Omit` にした登録と全部 `LengthOnly` にした登録とで、消費 fuel が一致する（Q12=A。監査のための走査が実行の経路に無い）。実行の経路（`#[cfg(test)]` の外）から `redact`・`value_units` を呼ばないことは、レビューで差分を `redact(`・`value_units(` で grep して確かめる。確かめ方: `src/eval.rs` の単体テストと既存のテスト。
- **tree と VM**: [開発ループ手順書](loop-runbook.md) §14.1 の「tree と VM を同じスライスに入れる」に対し、VM には登録 host function の経路が無く（上の事実）、同じ入力が VM で走らないので、片方だけが入った間に結果が変わる組は無い。§6.7 の差分テストへの追加は、VM に host function を入れるスライスへ送る（範囲外）。
- **触る trust boundary と脅威**: B5（audit sink。情報流出境界）と B3（host function registry/callback）。TM-011（host call を監査から隠す）は、capability 判定を通る登録 host function の呼び出しが監査に 1 件も残らなかったものを triple で残す変更で、受入は AHF-AT-01・AHF-AT-02・AHF-AT-04 と既存の TM-AT-11。TM-010（audit event への引数・result・secret の漏れ）は、引数・結果を descriptor の宣言によらず常に `Omitted` にし（宣言より狭い側。Q23=A）、allow-list でも開示しないことで防ぎ、受入は AHF-AT-03 と既存の TM-AT-10（metadata 部分と Phase 6）・CAP-AT-22。script が引数の数で 1 event を 60 KiB より大きくし、監査を `EventTooLarge` で fail-closed に落として先の host call の event を届かなくする経路は、payload の固定の形で作らず、受入は AHF-AT-02 の引数の多い Deny の呼び出し（Q24=A）。B2（capability dispatcher）は認可の判定と順序を変えないので既存の CAP-AT-19・CAP-AT-21 のまま。TM-005（fuel の charge point）は、本スライスが実行の経路に課金の無い走査を足さない（value unit 数は前提の課金つきの走査から受け取る。Q12=A）ことで悪化させず、受入は AHF-AT-05。
- **done PR で行う逸脱一覧の更新**: 「`env`、登録 host function の host call は host-call triple を出さない」の行から登録 host function を外す（行は `env` の分だけになり、延期先は fix-env-key-audit-bytes だけが残る。import resolver の分は audit-import-resolver-scope の done で外れている）。D-113 の行（pending host call を閉じない）を、監査付きの同期 driver の待ちの打ち切りを除く形（engine-poll の cancel・drop の分が残る）に直す。上の範囲外の (3) の panic の行を冒頭の逸脱一覧に足す（後続のスライスで扱う）。[Capability Model仕様](capability-model.md) の逸脱一覧の、登録 host function の監査が descriptor の metadata を使わない行（§11.3。issue #806 の反映の設計 PR で足した。延期先は audit-host-function-metadata）は残し、行の文が done の後の挙動のとおりかを確かめる（違えば直す）。冒頭の逸脱一覧に、§9.1 に対して登録 host function の triple の request の `arguments` が引数ごとの `Sequence` でなく 1 つの `Omitted { class: Body, original_bytes: 0 }` で、`original_bytes` が redaction 前の canonical subtree payload 長でない（引数があっても 0）行を足す（対象の節 §9.1、延期先は audit-host-function-metadata。範囲外の先頭の項。PR #807 のレビューの指摘 1）。done の前は登録 host function が triple を出さない（冒頭の逸脱一覧の、登録 host function の host call が triple を出さない行）ので、この行は done PR で足す。[実行予算・協調実行仕様](execution-control.md) の逸脱一覧の §4.1 の行の延期先のうち「登録 host function の監査の値の serialize は audit-host-function-scope」を消し、監査の serialize をほかの監査の serialize と同じ「未設計」の側にまとめる（Q19=A。判断役が選択（PR #801）。課金の正の一覧と、課金していない側の列挙は変えない）。実装の中で目標と食い違う点が見つかれば行を足す。
- **想定の変更規模**: `src/` 約 150〜320 行（共有の組み立て関数 約 60〜120 行、`apply_host_call`・`start_cooperative_call`・`finish_cooperative_result` の flush・発番・積み込み 約 40〜80 行、call_id の一本化と `PendingHostCall` の operation_id 約 20〜40 行、開いた operation_id と `finalize_session` の閉じる処理・driver の追加の flush 約 30〜80 行（Q7=A・Q8=A の反映で 約 20〜60 行から直した））。触る仕組みは「登録 host function の host-call triple」1 つ。受入基準 5。issue #773 の設計し直し（Q12=A・Q13=A）で、value unit 数を自前で求めない分と、callback の後の停止で triple を閉じる分・数の無い `LengthOnly` を `{type}` に落とす分（Q17=B）が相殺し、規模は変えない。issue #806 の反映（Q23=A・Q24=A）で、共有の組み立て関数から引数・結果ごとの畳み（PR #805 の `fold_registered_value` と引数の列の組み立てに当たる分）を外し、規模を 約 210〜400 行から下げた。AHF-AT-02 への 1 文の追加で受入基準の数は変えない。
- **判断の記録**（設計 PR #764 に出した判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/764#issuecomment-7727302912 。決定 https://github.com/kamonabe1927/Tsumugi/pull/764#issuecomment-7727408346 ）:
  - **Q1（fix-host-function-call-charge とどちらを先に入れるか）= A**: 判断役が選択（PR #764）。fix-host-function-call-charge を本スライスの `depends_on` に足して先に入れ（`order` 127 → 116。設計時の main `42f476a` では 126 → 115 で、main `d4bb860` の取り込みで取り直した）、本スライスは課金を変えず、それが done になるまで `todo` のままにする（上の「前提」）。理由: 原則 3（すべての実行に予算）・原則 1。逸脱一覧の audit drain queue の行は「triple を出す host call は、その前に `max_host_calls` に数えられている」を不変条件にしており（issue #694 Q1=A）、上の分割の小節の表もこのスライスの前提にそれを書いている（#694 Q3=A）。main の `apply_host_call`・`start_cooperative_call` は `ChargeKind::HostCallAttempt` だけを課金し `charge_host_call_request` を呼ばない（上の事実、[実行予算・協調実行仕様](execution-control.md) の逸脱一覧の行）。課金と監査を別のスライス・別の審査に分けるのは #694 Q2=A と [開発ループ手順書](loop-runbook.md) §14.1（触る仕組みは 1 つ）と同じ向きで、検証もしやすい（原則 8・9）。採らなかった案: B（本スライスで回数・byte も数える）は課金と監査の 2 つの仕組みを 1 スライスに載せ、既にある fix-host-function-call-charge と範囲が重なり、#694 Q2=A と逆向きである。
  - **Q2（descriptor の redaction metadata と §9.1 の Body の allow-list）= A**: 判断役が選択（PR #764）。descriptor の `Omit` / `TypeOnly` / `LengthOnly` を上限にし、allow-list（`reveal_body_fields`・`max_revealed_body_bytes`）でも値の本文は `Revealed` にしない（実装範囲の「要素の畳み方」）。理由: 原則 7（秘密情報を無制限に記録しない）、[Capability Model仕様](capability-model.md) §11.3（「runtime value本文を記録するpolicyを設けない」「Phase 6のaudit sinkはこのmetadataを使う」「secretを扱うfunctionは`Omit`を必須」）、CAP-AT-22（Phase 6 で sink event も fake secret 本文 0）。descriptor に本文を出す variant が無いので、本文を出す宣言を host はしていない。§9.1 の allow-list の文は Reveal の必要条件の書き方なので、descriptor でさらに絞る A と両立する（読み方は実装範囲の「要素の畳み方」に書いた）。main の `redact`（`src/host_function.rs:138-152`）は 3 つの policy のどれでも本文を返さない。採らなかった案: B（§9.1 の Body として allow-list で `Revealed` にできる）・C（descriptor を下限にし allow-list で本文まで上げられる）は、host が `Omit` と宣言した値の本文が policy の設定で監査に出うる（原則 7・TM-010）ので、マニフェストに反しうる。
  - **Q3（引数・結果の `original_bytes`）= A**: 判断役が選択（PR #764）。descriptor が開示を許した subtree の §9.2 encoding の長さ（`Omit` は 0）とする（実装範囲の「`original_bytes`」）。理由: 原則 7、[Capability Model仕様](capability-model.md) §11.3（`TypeOnly` は型だけ、`LengthOnly` は型と長さだけ、`Omit` は記録なし）。descriptor の畳みを「`Value` を §9.1 の `AuditValue` へ写す段」と読めば、§9.1 の定義（redaction 前の canonical subtree の長さ）と「`AuditValue` へ写せない子は `original_bytes: 0` の `Omitted`」にそのまま当たり、§9.1 の規則は変えずに済む（原則 8）。値全体をたどる処理も増えない（原則 3）。採らなかった案: B（値の本文の §9.2 encoding の長さ）は `Omit`・`TypeOnly` と宣言した値の長さが監査に出て（原則 7 に反しうる）、関数値・error 値の写し方という新しい決め事も要る。
  - **Q4（Allow の `effect_status` と arity の誤り）= A**: 判断役が選択（PR #764）。Allow の `Success` は `Committed`、`HostError` は `Unknown`、arity の誤りは triple を出さない（実装範囲の「decision・outcome・`effect_status`・`rule_id`」と「triple を出さない場合」）。理由: 原則 7・6、§13 AUD-024（`Committed`・`Unknown` が 1 件でもあれば `host_effects_may_remain = true`）、audit-fs-builtin-scope Q4=A（状態を変えうる呼び出しは `Committed` / `Unknown`）と同じ向き。登録 host function は中身が見えない host の処理で、[Capability Model仕様](capability-model.md) §11.2 規則4・[実行予算・協調実行仕様](execution-control.md) §10 が rollback しない効果に挙げるので、分からないものは残りうる側に記録する（優先順位の表「構造化された停止・失敗」）。arity は [Capability Model仕様](capability-model.md) §11.2 規則1 で「argument式評価前に検証…通常argument error」で host request ではない。main の `resolve_host_call` は grant → arity → `call` の順で、arity の誤りでは callback は 0 回である。今の順（D-107 の逸脱）では、未 grant で arity も誤った呼び出しは capability error が先に出るので Deny の triple になる（「未 grant は Deny」のとおりで、順は本スライスで変えない）。採らなかった案: B（常に `None`）は残る外部効果を Terminal から読めない（原則 7 に反しうる）。C（arity の誤りを Deny / `invalid-argument` で出す）は grant 済みの呼び出しを Deny と記録し（audit-fs-builtin-scope Q3=A と逆向き）、目標の順序では host request でないものに triple を出す。
  - **Q5（cooperative の `Pending` の triple の位置と打ち切り）= A**: 判断役が選択（PR #764）。`HostCallStarted`・`CapabilityDecision` を `Yielded(HostCallPending)` の前、`HostCallFinished` を結果を script に公開する前に積み、監査付きの同期 driver が cancel・deadline で待ちを打ち切ったら Terminal の前に `HostCallFinished{Detached, Unknown}` で閉じる（実装範囲の「cooperative の順序」）。理由: 原則 7、§8 規則3・6・9、§6.1（開始後に完了不明なら `Detached/Unknown`）、[実行予算・協調実行仕様](execution-control.md) §6.2、TM-011。main の `wait_for_host_call` は cancel・deadline で `ticket.cancel()` → `abort_session` → terminal outcome を返すだけで、event を積まない（D-113 の行）。決定記録の指示で、同じ関数の内部不整合の 2 経路（ticket が無い、`resume_host_call` の call_id 不整合）も確かめ（上の事実）、どちらも Started を同じ `Detached/Unknown` で閉じると書いた（新しい選択肢ではなく、A の「開始した host call が監査に残り、閉じる」の範囲の確認）。閉じる処理は driver が `wait_for_host_call` の `Err` を受ける 1 か所に置くので、3 経路で写しを作らない。採らなかった案: B（結果が出たときに 3 つをまとめて出し、打ち切りでは出さない）は `HostCallPending` の call_id が Started より前に出て §8 規則3 の順にならず、打ち切られた host call が監査に残らない（原則 7・TM-011 に反しうる）。
  - **Q6（cooperative の call_id と operation_id）= A**: 判断役が選択（PR #764）。cooperative の call_id を `alloc_host_call_operation_id` の値に一本化し、`next_host_call_id` をやめる（実装範囲の「call_id の一本化」）。理由: 原則 7、§7.2（「operation IDとcall IDはexecution内で0から単調増加」「1 host call requestは同じ`operation_id` / `call_id`を…使う」）、[Capability Model仕様](capability-model.md) §13。main で確かめたこと: `next_host_call_id`（`src/eval.rs:619`）を 0 へ戻す箇所は無く execution をまたいで増える。`next_host_operation_id` を 0 へ戻す代入は `reset_budget`（`src/eval.rs:829`）と `rearm_budget_for_repl`（`src/eval.rs:864`）の 2 か所だが、`reset_budget` を呼ぶのはテスト（`src/eval.rs:5085`）だけで、本番で戻すのは `rearm_budget_for_repl`（`install_execution_state` を通る `Engine::run`・`run_audited` と REPL）だけである。scheduler の handle の経路は戻さない（設計時点の事実）。`alloc_host_call_operation_id`（`src/builtin_core.rs:1806-1815`）は counter だけを見て `audit_emission_enabled` に依らないので、監査を通さない経路でも採番できる。pending は evaluator に 1 件だけで、`resume_host_call` は `pending.call_id` との一致だけを見る。観測の変化は公開の値 2 つ: `CapabilityCallContext::call_id()`（`src/capability.rs:466`）と、scheduler の handle の経路の公開の `YieldReason::HostCallPending { call_id }`（`src/engine.rs:493`。決定記録の指示で「観測される変化」と AHF-AT-04 に足した）。どちらも host call 全体の番号になり、監査付きの経路では execution ごとに 0 始まり、scheduler の handle の経路では context の使い回しで続きから振られる（レビュー指摘 1 の決定 Q1=A、下記）。`tests/` で `call_id` の値を比べるテストは `tests/audit_*` の外に無い（`call_id` で grep した）。alpha 段階の組み込み API の値の意味の変更で、マニフェストの「目指さないもの」（完全な後方互換）に照らして許される。採らなかった案: B（2 つの数のまま、triple の `call_id` に cooperative の call_id を入れる）は、cooperative の call_id が execution をまたいで増える数なので、監査付きの経路（triple を出す経路）で §7.2 の「execution内で0から」に合わず、fs・context builtin の triple（call_id = operation_id）と番号空間が重なって call_id で host call を一意に引けない。
  - **レビューの指摘 2（登録 host function の callback・`start` の panic の扱い）= A**: 判断役が選択（PR #764。レビュー https://github.com/kamonabe1927/Tsumugi/pull/764#issuecomment-7727614752 の指摘 2、決定 https://github.com/kamonabe1927/Tsumugi/pull/764#issuecomment-7727656841 。決定では Q1 と呼んでいるが、上の設計時の Q1〜Q6 とは別）。範囲外に「callback・`start` の panic では triple を出さない（`InternalFailure` + poison）」と書き、done PR で逸脱一覧に行を足して後続のスライスへ送る（範囲外の panic の項の (1)〜(3)）。理由: main を悪化させない（main では登録 host function は triple を 1 件も出さず、panic は `catch_host_unwind` 1 か所で `InternalFailure` になる。原則 6、[Capability Model仕様](capability-model.md) §11.3、[組み込みAPI仕様](embedding-api.md) §11 規則 2・5）。穴は登録 host function に固有ではなく、driver が unwind の経路で buffer を配送しないことが原因なので、fs・context builtin の adapter の panic と合わせて 1 つのスライスで設計するほうが、既存の決定（triple は結果が決まってから積む）と一貫し、検証もしやすい（原則 8・9）。脅威モデル TM-011 の非保証の欄は crash/abort 直前の buffered event の消失を残余に挙げており、目標の章に panic 時の triple を定めた文は無い（§6.1 の `Detached/Unknown` は cancel の規定）ので、食い違いは範囲外と逸脱一覧に記録して残す（原則 9。PR #700 Q1=A の `env` と同じ扱い）。規模（src/ 約 200〜380 行・仕組み 1 つ・受入基準 5）は変えない。逸脱一覧の行を 1 行にするか分けるかは設計役が main を読んで決める、とされたので、原因が同じ 1 つ（unwind が `flush_events` を通らない、`src/embedding.rs:2795-2830`・`:3009`）であることから 1 行にした。採らなかった案: B（Started・Decision を callback の前に積み、panic の捕捉側で `Detached/Unknown` で閉じる）は、同期の経路の積む順が fs・context builtin と変わり、poison 済みの context から buffer を配送する新しい経路とその失敗の写像が要り、別の仕組みを同じ PR・同じ審査に載せる（手順書 §14.1、issue #694 Q2=A と逆向き）。マニフェストに反するから外したのではなく、一貫性・変更の小ささ・検証のしやすさで A を採った。
  - **レビューの指摘 1（一本化後の call_id の「execution ごとに 0 始まり」が scheduler の handle の経路で成り立たない件）= A**: 判断役が選択（PR #764。レビュー https://github.com/kamonabe1927/Tsumugi/pull/764#issuecomment-7727877748 の指摘 1、決定 https://github.com/kamonabe1927/Tsumugi/pull/764#issuecomment-7727910933 。決定では Q1 と呼んでいるが、上の設計時の Q1〜Q6 と指摘 2 の決定とは別）。記述を main に合わせ、設計時点の事実に `next_host_operation_id` を 0 へ戻す呼び出し元（本番は `rearm_budget_for_repl` だけ、`reset_budget` はテストだけ、handle の経路は戻さない）を書き、「観測される変化」と Q6 を経路ごとの書き分け（監査付きの経路は execution ごとに 0 始まり、handle の経路は context の使い回しで続きから）に直した。AHF-AT-04 の scheduler の期待値は新しい context で流す前提であることを確かめ方に書いた（期待値は変えない）。実装範囲・受入基準・規模は変えない。理由: handle の経路は main で execution の開始に evaluator の状態を据え直す処理そのものを持たず（`install_execution_state` を通らない。`yield_pairs`・`audit_events`・`host_effects_may_remain` も戻さない）、公開の call_id はいまも `next_host_call_id` で execution をまたいで増えるので、A は main を悪化させない（変わるのは数える対象だけで、execution の中での単調増加と `resume_host_call` の一致は保たれる）。§7.2 の「execution内で0から」は audit event の id の規定で、handle の経路は監査 sink を通さず event を出さないので、目標の章との食い違いは生まれない。handle の経路で id を execution ごとに戻すかどうかはこの判断では決めない（必要なら別の issue・スライスの候補にする）。採らなかった案: B（handle の経路の初回 poll でも 0 に戻し、AHF-AT-04 に「同じ context で 2 回流しても同じ値」を足す）は、その経路の execution 開始処理という別の仕組みに触って範囲と受入基準の上限（手順書 §14.1）を越えうり、ほかの per-execution 状態と扱いがそろわないまま id だけを先に決めることになり、監査を通さない経路なので §7.2 を満たすために要る変更でもない。マニフェストに反するからではなく、範囲と一貫性で A を採った。
  - **Q7（resume で結果を受け取った後、script に写す前に実行が終わった cooperative の呼び出しをどこで閉じるか）= A**: 判断役が選択（PR #764。Gemini のレビュー https://github.com/kamonabe1927/Tsumugi/pull/764#issuecomment-7729034916 の G1、判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/764#issuecomment-7733315816 、決定 https://github.com/kamonabe1927/Tsumugi/pull/764#issuecomment-7733346909 ）。閉じる条件を「開いた host call（`HostCallStarted` を積み `HostCallFinished` をまだ積んでいない operation_id）が残ったまま Terminal へ進む」へ広げ、`wait_for_host_call` の `Err` の 3 経路と resume の後の slice の Terminal を 1 か所の処理で閉じる（実装範囲の「cooperative の順序」）。flush 自体が失敗する道は今の Failed（§10.1 の fail-closed）のままとする。Q5=A の位置（`HostCallFinished` は結果を script に公開する前に積む）は変えない。理由: 原則 7、§8 規則3（host request は Started / Decision / Finished の 3 event）、TM-011。配送済みの `HostCallStarted`・`CapabilityDecision(Allow)` に対する `HostCallFinished` が無いまま Terminal が出る道を残さず、止まる道を数え上げずに状態で決められる（原則 8）。決定の「設計で守ること」に従い、閉じる位置は Terminal の道が実際に通る所（session を畳む所）とし、Q10=A により `finalize_session` の捨てる前にした。このため Q5 の記録の「閉じる処理は driver が `wait_for_host_call` の `Err` を受ける 1 か所」は、閉じる処理を `finalize_session` の 1 か所に、driver のその 1 か所は追加の flush だけに置き換えた（`wait_for_host_call` の 3 経路も `abort_session` → `finalize_session` を通るので、閉じる処理の写しは作らない）。未消費の `resumed_host_call` が次の execution に残らないことは、fix-resumed-host-call-leak の後の main `d4bb860` で確かめた（設計時点の事実）。採らなかった案: B（`HostCallFinished` を driver が `resume_host_call` に成功した時点で積む）は Q5=A を変え、`Ready`・同期は evaluator、`Pending` だけ driver が積む二本立てになる（原則 8）。C（閉じずに逸脱一覧へ送る）は開いた host call が監査に残ったまま Terminal になり、原則 7・§8 規則3・TM-011 に反しうる。
  - **Q8（Q7 で閉じるときの `HostCallFinished` の値）= A**: 判断役が選択（PR #764。決定は Q7 と同じコメント）。受け取った結果から、`finish_cooperative_result` で閉じるときと同じ値（Q4=A の規則。response body も `result_audit` の同じ畳み方）を出し、値は script に出さない。理由: resume で結果を受け取った時点で host の処理は完了し結果が分かっているので、§6.1 の「開始後に完了不明なら `Detached/Unknown`」に当たらない。原則 7、優先順位の表の「再現可能な検証 > 根拠のない主張」。script に届かなかったことは `Resumed` の後の Terminal の outcome から読める。採らなかった案: B（`Detached` / `Unknown` にそろえる）は確定した外部効果（`Committed`）を `Unknown` に落とし、同じ「結果が分かっている呼び出し」に 2 通りの値ができる。
  - **Q9（未消費の `resumed_host_call` の持ち越しをどこで直すか）= B、Q10（どこで捨てるか）= A、Q11（言語の挙動の受入基準を足すか）= A**: 判断役が選択（PR #764。判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/764#issuecomment-7733464146 、決定 https://github.com/kamonabe1927/Tsumugi/pull/764#issuecomment-7733523641 ）。持ち越し（前の execution の結果が grant の判定を通らずに次の execution の最初の cooperative の呼び出しに渡る）は本スライスの範囲に入れず、先に fix-resumed-host-call-leak で直し（Q9=B）、捨てる位置は `finalize_session` の中（Q10=A）、受入基準は fix のスライスの RHL-AT に置いて本スライスの AHF-AT-04 には足さない（Q11=A）。本 PR は [開発ループ手順書](loop-runbook.md) §6.6 の一時停止にし、fix の done（PR #771）の後に再開して、Q7=A の閉じる処理を `finalize_session` の捨てる前に置いた（上の Q7）。理由: 持ち越しは監査の triple と関係のない capability 判定の迂回で（原則 2、[組み込みAPI仕様](embedding-api.md) §10 規則7、TM-020）、B は今ある `ready` より前に置けて早く閉じられ、本スライスを「監査の積み込み」1 つに保てる（原則 8・9、手順書 §14.1）。`finalize_session` は §10 規則7・TM-020 の「terminal 時に破棄」の時点そのもので、Terminal の全道を 1 か所で覆える。詳細と採らなかった案は fix-resumed-host-call-leak の小節の決定記録（[組み込みAPI仕様](embedding-api.md)）にある。本スライスが入るまで登録 host function の triple は出ないので、fix の後・本スライスの前に `HostCallStarted` の無い `HostCallFinished` が積まれることは無い。
  - **Q12（`LengthOnly` の value unit 数を出すための走査を、原則 3・4 に沿う形にどう入れるか）= A**: 判断役が選択（issue #773。審査 https://github.com/kamonabe1927/Tsumugi/pull/764#issuecomment-7753520072 の疑い 1、判断の候補と決定は issue #773 のコメント）。走査を前提の fix-host-function-call-charge の課金つきの 1 か所に集め、本スライスはそこで求めた引数ごと・結果の value unit 数を使い、監査のために値をたどり直さない（上の「前提（Q12=A）」と「要素の畳み方」）。理由: 原則 3・4（script が大きさを決める値の走査に、課金と chunk ごとの fuel・cancel・deadline の確認が付く。未課金の走査は実行の経路に 1 つも足さない）、原則 8（走査と課金点が 1 つ）、原則 5（数は課金の経路で求めるので、fuel が sink の有無や descriptor の policy で変わらない）。[Capability Model仕様](capability-model.md) §11.2 規則2・3 が value unit を課金の単位に定め、§11.3 の `LengthOnly`（型と長さ）を逸脱なしで満たす。loop-guard §4.3 が構造を変える例に挙げる「課金や検査の点を 1 か所に集める」と同じ向き。本スライスは Q1=A で fix-host-function-call-charge の done まで `todo` に留まるので、前提を足しても待つ長さは変わらない。決定の「設計で守ること」に従い、(1) この前提は main `88b14c0` では決まっていない（fix-host-function-call-charge のコメントは HostCost を含めるかを設計で決めるとし、capability-model の `HostCost` の行の延期先は C8）ので、事実ではなく前提として書き、ready の前に main のコードで確かめ直す（満たされなければ ready にしない）、(2) `slices.toml` の `depends_on` に fix-host-function-call-charge を足す、(3) 受入基準 AHF-AT-05 に、実行の経路で `redact`・`value_units` を呼ばないこと（fuel が policy で変わらないこと）を置いた。上の Q3 の記録の「値全体をたどる処理も増えない（原則 3）」は `original_bytes` の定め方についての文で、`LengthOnly` の length が `value_units` の走査を要することはこの Q12 で扱った。採らなかった案: B（本スライスで `LengthOnly` だけを課金つきの走査にする）は、fix-host-function-call-charge が先に入るので同じ値を課金つきで 2 回たどり、課金点が 2 つになる（原則 8）。監査のための走査の fuel を policy や sink の有無によらず同じにする決まりも別に要る（原則 5）。C（`LengthOnly` を `{type}` だけで出し、length を後続へ送る）は反しないが、§11.3 に対する新しい逸脱と後続のスライスが増え、その後続も結局は fix-host-function-call-charge の走査に頼る。前提が ready の前の確かめ直しで満たされなかったときの戻り先にする。D（length を浅い長さにする）は公開の `redact` の length の意味か §11.2 規則3 の目標を変える。E（小節のまま進める）は審査の疑いを残す（原則 3・4）。
  - **Q13（結果の走査・課金が callback の後で止まったとき、triple をどうするか）= A**: 判断役が選択（issue #773）。callback・`start` の前で止まった呼び出しは triple を出さず、後で止まった呼び出しは Allow / `HostError` / `Unknown` / `error_code` = その停止の kind で閉じ、response の `body` は `Omitted { class: Body, original_bytes: 0 }`、Terminal の `host_effects_may_remain` は `true`（実装範囲の「triple を出さない場合」と「callback の後で止まった呼び出し」）。理由: 原則 7（走った callback＝起きたかもしれない外部操作を監査に残す）、[Capability Model仕様](capability-model.md) §11.2 規則4（callback の副作用は rollback しないが `host_effects_may_remain` へ反映する）、§13 AUD-024、優先順位の表「構造化された停止・失敗」。`track_result` の heap の停止に決めていた形（Q4=A: grant 済みの `Err` は kind によらず Allow / `HostError` / `Unknown`）と同じ規則で、規則が増えない（原則 8）。走査を終えていない値の長さを出さないのは、開示が狭い側で確かめられる値だけを記録する向き（原則 7・9）。決定の「設計で守ること」に従い、cooperative の `Pending` の後の停止では同じ operation_id の `HostCallFinished` を 1 件だけ積み、前か後かの境は課金の種類の名前でなく「callback・`start` を呼んだかどうか」で書いた。受入は AHF-AT-02 に足した。採らなかった案: B（前後を問わず triple を出さない）は、callback が走って host の効果が起きうる呼び出しが監査に 1 件も残らず、`host_effects_may_remain` も立たない（原則 7、規則4、TM-011）。
  - **Q17（value unit 数が残っていない値を `LengthOnly` で畳むときの形）= B**: 判断役が選択（PR #778。判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/778#issuecomment-7776253684 、決定 https://github.com/kamonabe1927/Tsumugi/pull/778#issuecomment-7776711042 。番号は、この spec の小節で使った Q1〜Q16〔本小節の Q1〜Q13 と、上の audit-import-resolver-scope の小節の Q1〜Q16〕と重ならないように 17 から）。Q12=A で数を前提の課金つきの走査から受け取ると、その走査が走っていない値（検査の前に実行が終わった resume の結果。Deny の引数は、前提の走査がそれをたどらない形で設計された場合。Q18=A）には数が無い。その値を `LengthOnly` で畳むときは `TypeOnly` と同じ `{type}` にし、length だけを出さない（実装範囲の「要素の畳み方」・`original_bytes`・「cooperative の順序」の (a)）。推奨案（A）とは別の案を選んだ。理由: (1) 原則 3・4 には A と同じく触れない。型名は `value_type_name`（`src/host_function.rs:151-163`、main `88b14c0`）の 1 段の `match` で値をたどらず、未課金の走査を実行の経路に足さない（Q12=A のまま）。(2) 原則 7。host が descriptor で宣言した記録範囲は「型と長さ」（[Capability Model仕様](capability-model.md) §11.3）で、型はその内側にある。B は宣言の上限を超えず、課金なしで分かる型を監査に残す。A だと `TypeOnly` の引数は Deny でも `{type}` が出るのに、より広い `LengthOnly` の引数は何も出ず、宣言が広いほど記録が減る逆転が起きる。B では「`LengthOnly` の記録 ⊇ `TypeOnly` の記録」が常に成り立ち、Deny の呼び出しの引数の型が残る。secret を扱う function は §11.3 で `Omit` が必須なので、新しく出る情報の種類は無い（`TypeOnly` が同じ道ですでに出している型名だけ）。(3) 原則 8。前提（Q12=A）が満たされなかったときの戻り先（`LengthOnly` を `{type}` だけで出す）と同じ規則で、数が無いときの形が 1 つになる。(4) Q13=A の response body の `Omitted` は、`Err` と同じく callback の後で止まった呼び出しを policy によらず `Omitted` にする規則で、`LengthOnly` の落とし方の規則ではない。B も長さを出さないので Q13=A の範囲は変えない。決定の「設計で守ること」に従い、(a) この形の要素・body の `original_bytes` は実際に出す `{type}` の Object の §9.2 encode 長にし（Q3=A の「開示を許した subtree」は、数が無いときは `{type}` と読む）、(b) 当てはまる範囲を policy どおりに畳む場所（request の `arguments` の要素と `Ok` の結果の response body。`finalize_session` の (a) で `Success` / `Committed` で閉じる未消費の結果を含む）に限り、`Err` と callback の後で止まった呼び出しの response body は Q13=A のまま `Omitted { class: Body, original_bytes: 0 }` とし、(c) AHF-AT-03 に、Deny の呼び出しの `LengthOnly` の引数が `{type}` だけで length を持たないことと、そのとき fuel が `Omit` の登録と変わらないことを足した（受入基準 ID は増やさない。前者は Q18=A で「前提の走査がその値に数を残していない場合」の条件つきに読み替え、Deny の形の期待値は ready にする設計 PR で確定する）。(d) 言語の挙動・公開 API・スライスの目標は変えない。「Deny の引数に数が無い」「検査の前に終わった resume の結果に数が無い」は、§11.2 規則2（grant 後・callback 前）と Q7・Q8=A の (a) から導いた設計上の帰結で、課金つきの走査がまだ main に無いので今の挙動として確かめたものではない（前者は Q18=A で、前提のスライスの設計しだいで崩れうるものとして条件つきに読み替えた）。採らなかった案: A（`Omitted { class: Body, original_bytes: 0 }`）は反しないが、(2) の逆転と (3) の形の分かれが残る。C（Deny の呼び出しと Terminal の後始末に課金つきの走査を足す）は §11.2 規則2 の「grant 後」とずれ、課金点が 2 つになり（原則 8）、`finalize_session` の中で fuel が尽きる道を新しく作る（原則 6 に触れうる）。D（未課金の値全体の走査をこの道に残す）は #773 の審査の疑いを残す（原則 3・4）。
  - **Q18（Deny の引数に value unit 数が残るかが前提のスライスの設計しだいで、AHF-AT-03 の Deny の項が規則と食い違いうる件）= A**: 判断役が選択（PR #778。レビュー https://github.com/kamonabe1927/Tsumugi/pull/778#issuecomment-7777097716 の指摘 1、決定 https://github.com/kamonabe1927/Tsumugi/pull/778#issuecomment-7777282740 。番号は Q1〜Q17 と重ならないように 18）。規則は Q17=B のまま（value unit 数が残っていない値を `LengthOnly` で畳むときは `{type}`、残っていれば `{type, length}`）にし、Deny 専用の規則を足さない。小節の中で「Deny の引数には数が無い」を決まったこととして書いていた箇所（要素の畳み方の例、AHF-AT-03 の Deny の項、Q17 の記録）を「前提の走査がその値に数を残していない場合」の条件つきに直した。AHF-AT-03 には、前提の形によらず成り立つもの（数が無い値の `LengthOnly` が `{type}` で `TypeOnly` と同じ形・同じ `original_bytes` になることを共有関数の単体テストで数の有無を入力にして確かめる、Deny の実行の fuel が全部 `Omit` の登録と一致する、fake secret の本文が出ない）を無条件で残し、Deny の監査付きの実行での `LengthOnly` の要素の形は、ready にする設計 PR で前提を今の main で確かめ直してからどちらか 1 つに確定して受入基準に書く（確定するまで `ready` にしない。「前提（Q12=A）」の確かめ直しの項目に足した）。前提の文には capability 判定の前か後かの条件を足さない。受入基準の ID・言語の挙動・公開 API・スライスの目標は変えない。理由: (1) A・B・C のどれもマニフェストに反しない（未課金の走査を足さず、出すのは descriptor が宣言した「型と長さ」の内側だけ。原則 3・4・7、[Capability Model仕様](capability-model.md) §11.3）。(2) Deny の引数に数が残るかは main の spec で決まっていない: [実行予算・協調実行仕様](execution-control.md) §6.1 は任意 host call で capability 判定の前に count と request bytes を課金し（「capability拒否でもcountとrequest bytesは課金」）、[Capability Model仕様](capability-model.md) §11.2 規則2 は grant 後・callback 前に fuel / host-call を課金するとし、登録 host function の request bytes の serialize は todo・未設計の fix-host-function-call-charge の担当である。引数の走査をどこに置くかはそのスライスの設計の判断で、監査のスライスが先に決めるものではなく、#773 の Q12=A の「前提として書き、ready の設計 PR で確かめ直す」と同じ扱いになる。(3) 原則 8: 規則は「数が無ければ `{type}`」の 1 つのままで、前提がどちらの形で設計されても規則は変わらない。(4) 原則 7: 前提の走査が Deny の引数の数を残すなら、それは host が `LengthOnly` で宣言した範囲の内側で払い済みの数で、監査に残る。どちらでも「`LengthOnly` の記録 ⊇ `TypeOnly` の記録」は保たれる。(5) 原則 9: スライスは Q1=A で前提の done まで `todo` に留まり ready の設計 PR を必ず通るので、期待値の確定をそこへ送っても待つ長さは変わらない。判断役が main `88b14c0` で確かめた事実: `resolve_host_call`（`src/host_function.rs:554-582`）は grant（`:566`）→ arity（`:570`）→ callback、`resolve_cooperative_call`（`:590-611`）も grant → arity で、未 grant の呼び出しは引数をたどらずに返る。課金つきの引数の走査と登録 host function の request bytes の課金は main にまだ無い。採らなかった案: B（Deny の引数は数の有無によらず `LengthOnly` でも `{type}` に固定）は反しないが、Deny 専用の規則が増えて条件が 2 つになり（原則 8）、前提の走査が数を残す設計になった場合に払い終えた length を Deny でだけ捨てる（原則 7）。期待値が今決まる利点は、ready の設計 PR を必ず通るので決め手にならない。C（Q12=A の前提に「value unit 数は grant 後に求め、request bytes とは別の量にする」を足す）は反しないが、同じ引数を capability 判定の前と grant 後の 2 回たどる形に寄りうり（原則 8。#773 の Q12 で B を採らなかった理由と同じ）、spec がまだ決めていないことを監査のスライスが他のスライスに先に決めることになる。
  - **Q19（[実行予算・協調実行仕様](execution-control.md) の逸脱一覧の §4.1 の行が延期先にしている「登録 host function の監査の値の serialize は audit-host-function-scope」を、このスライスでどう扱うか）= A**: 判断役が選択（PR #801。判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/801#issuecomment-7863179705 、決定 https://github.com/kamonabe1927/Tsumugi/pull/801#issuecomment-7863201914 。番号は Q1〜Q18 と重ならないように 19）。このスライスは監査の値の serialize を課金せず範囲外に書き、done PR でその延期先を消して、ほかの監査の serialize と同じ「未設計」の側にまとめる（範囲外の項と「done PR で行う逸脱一覧の更新」）。理由: (1) 原則 5（同じ script・入力・budget から同じ結果。sink の有無と redaction の設定で fuel と budget 超過の有無を変えない）と、優先順位の表の「一貫した意味論」。(2) [実行予算・協調実行仕様](execution-control.md) の fuel-bulk-charge-b の決定記録（「監査の serialize も execution の fuel に入れる」案を原則 5 に反しうるとして採らず、未実装範囲に残した）と、本小節の「script の fuel を変えない」・AHF-AT-05 との一貫性。(3) 原則 9: 未課金であること自体は §4.1 の行の「監査の値の serialize … も課金していない」に残るので、未解決事項の記録は欠けない。判断役が main `d279f20` で確かめた事実: §4.1 の行は監査の serialize を課金していない側に挙げている。`tests/host_function_call_charge.rs` に `hfc_at_04_paths_agree_on_fuel_and_host_usage` がある。この判断は言語の挙動・公開 API・スライスの目標を変えない。採らなかった案: B（このスライスで、登録 host function の triple の serialize の fuel を script の fuel に入れる）は原則 5 に反しうる（監査付きと監査なしで同じ script の fuel が変わり、AHF-AT-05 と HFC-AT-04 の一致を崩す）。C（延期先を今のまま残し、このスライスの done PR では触らない）は done の後に延期先が done のスライスを指し、逸脱の延期先を失う（原則 9「未解決事項も記録」、[ドキュメント運用ガイド](documentation-guide.md) の逸脱一覧の持ち方）。
  - **Q20（callback の後で response の検査で止まった呼び出しの `HostCallFinished` の `response_bytes`）= A**: 判断役が選択（PR #801。判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/801#issuecomment-7863179705 、決定 https://github.com/kamonabe1927/Tsumugi/pull/801#issuecomment-7863201914 ）。`response_bytes` は課金した（commit した）byte だけを出し、課金の前に止まった呼び出し（`max_result_bytes` の検査か `charge_host_response_bytes` の上限で止まったもの）は 0、`track_result` の heap で止まった呼び出しは課金済みの値を出す（実装範囲の「`request_bytes` / `response_bytes`（event の field）」）。理由: (1) 原則 7（監査の値を budget の台帳と突き合わせられる）。(2) 原則 8: 小節の既存の文「課金に使った byte 長（その課金が 0 なら 0）」の読み方を 1 つに決めるだけで、変更が小さい。(3) 原則 9: 「課金した値と等しい」で確かめられる。判断役が main `d279f20` で確かめた事実: `src/eval.rs` の `charge_host_call_result` は、走査の直後に `host_call_units` の `response_bytes` を書き、そのあとで `max_result_bytes` を検査し、`charge_host_response_bytes`（`src/budget.rs`。`reserve_all` が通ってから commit）で払う。同期（`apply_host_call`）と cooperative（`finish_cooperative_result`）のどちらも `track_result` はその後なので、heap で止まった呼び出しは response の byte を課金済みである。上限で止まったときの大きさは `BudgetExceeded` の `requested` に入っている。採らなかった案: B（走査で測った byte を、課金していなくてもそのまま出す）は課金していない byte を監査に出し、同じ呼び出しの台帳の `HostResponseBytes` と食い違う（原則 7 の突き合わせが崩れる）。C（Q13=A で閉じる呼び出しは常に 0 にし、fs builtin の「失敗時 0」と揃える）は、heap で止まった呼び出しで課金済みの byte が監査に出ず、台帳と食い違う。fs builtin の「失敗時 0」（`src/builtin_core.rs` の `fs_host_call_triple`）は課金が 0 の場合で、A とも食い違わない。
  - **Q21（(a) の `HostCallFinished` で、response body の `LengthOnly` の length と `response_bytes` を何から出すか）= A**: 判断役が選択（issue #802。判断の候補 https://github.com/kamonabe1927/Tsumugi/issues/802#issuecomment-7863390748 、決定 https://github.com/kamonabe1927/Tsumugi/issues/802#issuecomment-7863413901 。設計 PR #801 の審査の疑い（原則 7・9）を消すため）。(a)（Q7・Q8。resume で受け取った結果を script へ写す前に実行が終わった場合）の `HostCallFinished` は slot（`host_call_units`）の結果の field を読まない。(a) の結果は `finish_cooperative_result` の走査と課金を通っていないので「数が無い値」とし、`LengthOnly` の response body は Q17=B のとおり `{type}`、`response_bytes` は Q20=A のとおり 0 にする。読み方の規則は「結果の数と byte は、同じ呼び出しの `charge_host_call_result` が成功した直後に、その呼び出しの中（`apply_host_call`・`finish_cooperative_result`）でだけ読む。後から slot を読まない」とし、PR #801 の項にあった「単一 pending なので同じ呼び出しのもの」「(a) は `None` のまま」の 2 文を消して、再評価で slot が置き換わる経路を行番号つきで書いた（実装範囲の「`host_call_units` の持ち方」・「cooperative の順序」の (a)・「`request_bytes` / `response_bytes`」）。理由: 原則 7（別の呼び出しの結果の長さ・byte を出さない。`g` の `Omit` と descriptor の上限〔[Capability Model仕様](capability-model.md) §11.3〕を超えない）、原則 9（確かめていない事実を事実として残さない）、原則 8（field も照合も走査も足さず、数が無いときの形が Q17=B の 1 つのまま）、原則 3・4（Q12=A のとおり監査のために値をたどらない）。Q17=B の決定記録は当てはまる範囲に「`finalize_session` の (a) で `Success` / `Committed` で閉じる未消費の結果」を挙げ、Q20=A は課金していない byte を出さないと決めているので、新しい規則は作らず、誤っていた事実の文を直すだけである。決定の「設計で守ること」に従い、(1) 規則の「成功した直後」は `charge_host_call_result` が `Ok` を返した場合で、heap（`track_result`）で止まった呼び出しが課金済みの `response_bytes` を出すこと（Q20=A）はその呼び出しの中で読む値として保ち、(2) Q8=A の「受け取った結果から同じ値を出す」は outcome・effect_status と畳み方の規則のことで、(a) では数が無いので `LengthOnly` が `{type}` になる（Q17=B の (b)）と読む。Q8 の記録は書き換えない。言語の挙動・公開 API・スライスの目標・見積もりは変えない。採らなかった案: B（`HostCallUnits` に operation_id を持たせて照らす）は反しないが、(a) では照らしても常に「合わない／`None`」で出力が A と同じになり、field と照合の仕組みが 1 つ増えるだけ（原則 8）。C（slot から結果の 2 field を除き戻り値で返す）は反しないが、done の fix-host-function-call-charge の型と既存テスト `hfc_at_04_retained_units_do_not_depend_on_path_sink_or_policy`（`src/embedding.rs:13531-`）の期待値を変える必要があり、範囲が広がる。D（文の再評価をやめて continuation で再開する）は execution-control §4.7「同じ文の再評価」の観測（言語の挙動）とスライスの目標を変える。E（PR #801 の項のまま slot の有無で畳む）は疑いを残す（原則 7・9）。F（`finalize_session` で結果をたどり直す）は止まった後の経路に課金できない走査を足す（原則 3・4、Q12=A）。
  - **Q22（Q21 の経路をどの受入基準で確かめるか）= A**: 判断役が選択（issue #802。決定は Q21 と同じコメント）。AHF-AT-04 に 1 文を足す（受入基準の項目は 5 のまま）。`let x = g() + c()` で、同期の `g`（`result_audit = Omit`。呼ぶたびに長さの違う Str を返し、2 回目の結果だけが `max_result_bytes` を超える）と cooperative の `c`（`result_audit = LengthOnly`。`Pending` のあと `Ok` で完了）を監査付きで流し、`c` の operation_id の `HostCallFinished` が `Resumed` の後・Terminal の前に 1 件だけで、response body が `{type}`（`length` の field なし）、`response_bytes` が 0、2 回目の `g` が Q13=A の形（`Omitted` の body、`response_bytes` 0）であることを `tests/sync_run_host_call.rs` のテストで確かめる。理由: 原則 9、優先順位の表「再現可能な検証 > 根拠のない主張」。審査の疑いの半分は「この経路を確かめる受入基準が無い」ことで、A は審査が挙げた経路そのものを時刻やスレッドに頼らず再現する。Q21=A の「後から slot を読まない」は規律で守る規則なので、破ったときに落ちるテストが要る。判断役が main `d279f20` で確かめた事実: `charge_host_call_result` は `limit < 残量` かつ `response_bytes > limit` で `BudgetExceeded(HostResponseBytes)` にして止める（`src/eval.rs:4704-`）ので、2 回目の `g` で決まった位置で止められる。`tests/sync_run_host_call.rs` は cooperative の `Pending` → 完了を監査付きで流す組み立て（`setup`・`host_call_yield_resume`）をすでに持つ。決定の「設計で守ること」に従い、1 回目と 2 回目の `g` の結果、`c` の結果の value unit 数と byte を互いに違う値にし、既存の AHF-AT-04 の項（先頭の checkpoint の cancel の (a) など）は消さずに足した。採らなかった案: B（共有関数の単体テストとレビューの grep だけ）は、再評価で slot が置き換わる経路を走らせず、審査の疑い（原則 9）を消し切らない。
  - **Q23（審査の疑いの 3 件〔#773・#802・#806〕に共通する原因を、構造としてどう消すか）= A**: 判断役が選択（issue #806。審査 https://github.com/kamonabe1927/Tsumugi/pull/805#issuecomment-7870083683 、判断の候補 https://github.com/kamonabe1927/Tsumugi/issues/806#issuecomment-7870137363 、決定 https://github.com/kamonabe1927/Tsumugi/issues/806#issuecomment-7870159424 。loop-guard §4.3 の 3 件目の前提の見直し。番号は Q1〜Q22 と重ならないように 23）。共通する原因は、引数・結果ごとの descriptor の metadata の畳みを triple の payload に入れるので、payload の量と出どころが script の決めるもの（値の大きさ → #773、resume の文の再評価で入れ替わる slot の結果 → #802、引数の数 → #806）に結びつき、それを縛る点が 1 か所に無く、有界・対応を小節の文で主張しているだけだったこと。通る部分に範囲を絞り、残りを後続のスライスへ回す: 本スライスの triple の payload は script の決める量に結びつかない固定の形にし（request の `arguments` は 1 つの `Omitted { class: Body, original_bytes: 0 }`、request / response の `body` は policy によらず同じ `Omitted`）、残すのは `function`、decision・outcome・`effect_status`・`error_code`・`rule_id`、課金で決まる `request_bytes`・`response_bytes`（Q20=A、読み方は Q21=A）、順序と閉じ方（Q5・Q7・Q8・Q13）。descriptor の `argument_audit`・`result_audit` による畳み（Q2・Q3・Q17・Q18 と Q21 の `LengthOnly` の部分）は後続の audit-host-function-metadata（`todo`、`lineage = "audit-host-function-scope"`、`depends_on` に本スライス、`order` は本スライスの次）へ移し、その最初の要件を「payload に入る引数・結果の metadata の量を 1 か所で縛ること」とした。[Capability Model仕様](capability-model.md) の逸脱一覧に、§11.3 の「Phase 6 の audit sink はこの metadata を使う」に対して登録 host function の引数・結果を metadata より狭く（常に `Omitted`）出す行を足した（延期先は後続）。理由（決定から）: 1 event の大きさは固定の field と 64 byte までの名前だけで決まり、script の決める数・大きさ・評価の順によらないので、#806 の経路は無くなる。#773・#802 の経路も本スライスに残らない（値の走査も、slot の結果の field の読み出しも使わない）（原則 3・7）。開示は宣言より狭い側に倒れ、redaction を弱めない（原則 7、[Capability Model仕様](capability-model.md) §11.3 の「default は `Omit`」）。§11.3 に対する不足は逸脱一覧の行と `lineage` つきの後続スライスに残るので、未解決事項の記録は欠けない（原則 9）。範囲が減り、確かめる形が 1 つになる（原則 8、優先順位の表「制御可能な最悪時負荷」「再現可能な検証」）。判断役が main `fdae203` と PR #805 の head `ec61c9a` で確かめた事実は、上の「needs-design issue #806 の後」の事実の 2 つ目の項と同じ。**大きな変更が要る疑い**として選ばれた: スライスの目標のうち「host function の redaction metadata と §9.1 の Body の畳み方の対応」（`slices.toml` のエントリと本小節）を後続へ移し、本スライスの目標を「triple を固定の形で出すこと、順序と閉じ方、`request_bytes`・`response_bytes`」に絞る。言語の挙動と公開 API は変えない。マニフェスト・凍結ファイルの変更は要らない。本スライス自体に `lineage` は無いので、後続へ回す形を選べる。採らなかった案: B（`arguments` の列と結果の畳みを Body の class にして §7.2 の縮退に任せる）は、消えるのが #806 の大きさの経路だけで、引数・結果ごとの metadata（#773・#802 が出た土台）が本スライスに残り、縮退の前に引数の数だけの列を一度組み立てる量も script が決める（原則 3）。C（D-107 の順を直すスライスを先に入れ、引数の数を arity の上限で抑える）は、arity の誤りと未 grant が重なったときの error と引数の副作用の有無という言語の挙動を変えるのに、消えるのは大きさの経路だけで土台は残る。D（`arguments` の要素数だけを打ち切る）・E（実装を変えず `EventTooLarge` になりうると書いて進める）は、同じ原因の穴埋めと、疑いを残したまま進めるもので、マニフェストに反しうる（loop-guard §4.3、原則 3・7）。
  - **Q24（引数の多い呼び出しで event が 60 KiB に収まることをどう確かめるか）= A**: 判断役が選択（issue #806。判断の候補と決定は Q23 と同じコメント）。AHF-AT-02 に 1 文を足し（受入基準は 5 のまま）、登録済み・未 grant の同期の関数を `try` の中で引数 20000 個で呼び、続けて grant 済みの関数を 1 回呼ぶ script を監査付きで流して、実行が `Completed` で `AuditFailed` にならないこと、両方の呼び出しの triple が sink に届くこと、Deny の `HostCallStarted` の encode 長が 60 KiB 以下であることを確かめる。観測される変化の「1 呼び出しの event の byte は有界」は、上限を決めている点（Q23=A の固定の形）を名指しし、§7.2 の 60 KiB との関係を書く文に直した。理由: 審査の疑い 2（原則 9）は、引数の多い呼び出しの受入基準・テストが無いことと、その文が §7.2 の 60 KiB との関係を書いていないことの 2 つで、A は審査が再現した経路をテストにし、文を固定の形を名指しする形に直すので両方が消える（原則 9、優先順位の表「再現可能な検証」）。受入基準の数は 5 のままで見積もりは増えない。採らなかった案: B（受入基準を足さず、文の直しとレビューでの確かめだけ）は、テストを足さないので疑い 2 が消え切らない。

#### fix-link-audit-terminal-sink-panic 実装スライス（link の監査 stream の sink callback の panic を `LinkError::InternalFailure` にする）

> 状態: **実装済み**（本小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧と[組み込みAPI仕様](embedding-api.md)の逸脱一覧が正本である。issue #787（kamonabe、§8 の仕分けで「受け入れ」。不具合の報告）を受けた fix。sink を持つ Engine の `Engine::link` で、link の監査 stream の `Terminal` の submit の中で sink callback が unwind panic すると、panic が `Engine::link` を貫通して呼び出し側へ伝わる。これを[組み込みAPI仕様](embedding-api.md) §11 規則 1〜3 のとおり `LinkError::InternalFailure` にする。判断の候補 Q1〜Q3 を設計 PR #790 に出し、判断役が Q1=A・Q2=A・Q3=A を選択した（判断役が選択（PR #790）。下の「決定記録」）。

設計時点（main `616b881`）の事実（探し方: link の stream の sink 呼び出しは `src/embedding.rs` を `submit_guarded(` で探して `LinkAudit::submit` の 1 か所だけであることを確かめ、`LinkAudit::submit` の呼び出し元を `self.submit(` で探した。`catch_host_unwind(` の呼び出しを同じファイルで全件探して、囲む範囲を読んだ）:

- `Engine::link`（`src/embedding.rs:1311-1350`）の `catch_host_unwind` は `link_inner` だけを囲む（`:1331-1339`）。そのあとの `audit.finish(&result, ledger.usage())`（`:1341-1347`。`audit.started && !audit.broken` のときだけ呼ぶ）は囲みの外にある。
- link の stream が sink を呼ぶのは `LinkAudit::submit`（`:2039-2058`）だけで、`crate::audit::submit_guarded` を通す。呼び出し元は `append_and_submit`（`:2076`。triple の 3 event）、`ensure_started` の Started（`:2109`）と Started が ack されなかったときの emergency slot の Terminal（`:2133`。`pending_seen` なら呼ばない）、`finish` の Terminal（`:2242`）の 4 か所である。`ensure_started` と `emit_triple` は `resolve_module_imports` の中（`:1586`・`:1604`）、つまり `link_inner` の中で呼ばれ、`catch_host_unwind` の内側にある。`finish` だけが外側にある。
- したがって今の main の挙動は次のとおり（コードを読んで確かめた。sink の panic を確かめるテストは無い）。(a) Started の submit の panic: 外側の `catch_host_unwind` が捕まえて `LinkError::InternalFailure` を返す。`started` は false のままなので Terminal は journal にも sink にも出ない。(b) triple の submit の panic: 同じく `InternalFailure`。`started` は true・`broken` は false のままなので、`finish` が `Terminal(InternalFailure)` を、panic した同じ sink へ submit する（囲みの外。ここでもう一度 panic すると貫通する）。(c) `finish` の Terminal の submit の panic: 囲みの外なので、`Engine::link` を貫通して呼び出し側へ伝わる（issue #787 の再現。`Result` が返らない）。
- `submit_guarded`（`src/audit.rs:2361-2376`）は再入の guard（`SinkCallbackGuard`）の中で `sink.submit` を呼ぶ。guard は `Drop`（`:2331-2339`）で列から外れるので、sink が panic して unwind しても guard は残らない（`tests/audit_reentrancy.rs` の `rg_at_04_guard_is_released_after_reentry_failed_sink_and_panic` の 3 つ目の場合が run の経路で確かめている）。
- `catch_host_unwind`（`src/embedding.rs:4639-4644`）は payload を捨て、`next_fault_id()` の非ゼロの fault ID を返す。`internal_fault_message(fault_id)`（`:4630-4632`）は fault ID だけを含む。
- link の stream の既存テスト（`tests/audit_link_resolver.rs`）は、sink の応答に `Ack`・`Fail`・`Pending` だけを使い（`tests/support/audit_resolver.rs` の `Reply`）、sink の panic を使わない。`panic_after_started_closes_with_internal_failure_terminal` の panic は `ModuleSource` の `read_chunk` の中（`Behavior::PanicInRead`）で、sink は `InMemoryAuditSink`（panic しない）である。
- run の監査付きの経路にも同じ形がある: `run_audited_inner` の `catch_host_unwind`（`:3126` の `prepare_program`、`:3277-3315` の実行本体）の外に、Started の submit（`:3207-3218`）、Started 失敗時の emergency Terminal の submit（`:3238`）、Terminal の配送（`AuditDelivery::deliver`、`:3376`・`:3399`）がある。`tests/audit_reentrancy.rs:691` は Started の submit の panic が `run_audited` を貫通すること（`assert!(unwound.is_err(), "sink の panic は run_audited を貫通する")`）を固定している。この差は[組み込みAPI仕様](embedding-api.md)の逸脱一覧に行を足し、後続の fix スライス fix-run-audit-sink-panic（`todo`）にした（判断役が選択（PR #790）Q3=A）。

- **実装範囲**:
  - **捕捉の位置**: `LinkAudit::submit` の中で、`submit_guarded` の呼び出しを `catch_host_unwind(AssertUnwindSafe(..))` で囲む。link の stream の sink 呼び出しはこの 1 か所だけなので、Started・triple・emergency slot の Terminal・`finish` の Terminal のどの submit の panic も同じ扱いになり、`Engine::link` の外へ unwind が出ない（ただし payload の `Drop` が panic する場合は除く。範囲外の「payload の `Drop` の panic」の項）。`AssertUnwindSafe` は、panic のあとその stream で sink を二度と呼ばない（次項）ことと、sink の内部状態は host の責任であること（§10 の sink 契約）で正当化する。guard は `submit_guarded` の中で `Drop` により外れる（設計時点の事実）。
  - **panic のあとの stream（Q2=A）**: panic を捕まえたら、`LinkAudit` に捕まえた fault ID を記録し、`broken = true` と、`Pending` を受けたときと同じ「以降は sink へ submit しない」印（今の `pending_seen` と同じ効き方）を立て、`LinkAudit::submit` は `Err(AuditFailure::Sink)` を返す。以降の経路は今の失敗の経路をそのまま通る: Started の panic なら resolver を呼ばず、emergency slot の `Terminal(AuditFailure)` を journal に append する（sink へは submit しない）。triple の panic なら以降 resolver を呼ばず、Terminal を出さない（`Failed` と同じ。逸脱一覧 D-170 の link の文と audit-link-failed-terminal の範囲）。`finish` の Terminal の panic なら、journal に append 済みの Terminal をそのままにし、再送も、別の outcome の Terminal の再生成もしない（issue #787 の「Terminal を再送・再生成しない」）。
  - **link の戻り値**: `Engine::link` は、`LinkAudit` に sink の panic の fault ID が記録されていれば、`link_inner` の結果と `finish` の結果のどちらよりも優先して `Err(LinkError::InternalFailure { fault_id, safe_message: internal_fault_message(fault_id) })` を返す。`fault_id` は sink の panic を捕まえたときの ID である（本体が先に panic して `InternalFailure` になり、そのあと `finish` の Terminal の submit で sink が panic した場合も、sink の panic の ID を返す）。sink の panic は `LinkError::AuditFailed` に写さない（[組み込みAPI仕様](embedding-api.md) §11 規則 2、audit-import-resolver-scope の Q3=A の理由: `InternalFailure` は host boundary で捕捉した panic、`AuditFailed` は sink の失敗）。panic の payload・backtrace は `LinkError` に含めない（§11 規則 3）。sink が再入を試みたうえで panic した場合も、sink は値を返していないので panic として扱う（`Reentrant` にしない）。
  - **Engine の扱い（Q1=A）**: Engine を poison しない。sink の panic のあとも、同じ Engine の `compile`・`link`・`run` は今までどおり受け付け、次の link・run はまた sink を呼ぶ。link は context を持たないので、[組み込みAPI仕様](embedding-api.md) §10 規則 4 の poison の対象も無い。
  - **ふつうの経路は変えない**: sink が panic しない link（`Ack`・`Failed`・`Pending`）の戻り値・submit の回数・envelope 列は変えない。`ModuleSource`・resolver の panic（本体の panic）の扱い（`Terminal(InternalFailure)` を submit してから `InternalFailure`）も変えない。
- **範囲外**:
  - run の監査付きの経路（`Engine::run`・`run_audited` と REPL 用の内部入口）の sink の panic。上の設計時点の事実のとおり同じ形があり、後続の fix-run-audit-sink-panic で直す（判断役が選択（PR #790）Q3=A。run の Terminal・`context.running`・既存テストの期待値に、link に無い判断が要るため）。
  - `abort`・`panic=abort`・OOM・stack overflow（[組み込みAPI仕様](embedding-api.md) §11 規則 4。捕捉できない）。
  - payload の `Drop` の panic（PR #790 の審査の引き継ぎ https://github.com/kamonabe1927/Tsumugi/pull/790#issuecomment-7825092178 ）。`catch_host_unwind`（`src/embedding.rs:4639-4644`）は `catch_unwind(f).map_err(|_payload| next_fault_id())` で payload をその場で drop するので、payload の `Drop` が panic すると、その 2 つ目の panic は `catch_unwind` の外で起きて host boundary を貫通する。本スライスの捕捉もこの関数を通るので、sink が `Drop` で panic する payload を投げた場合は `Engine::link` の外へ unwind が出る道が残る（compile・link・run・host function の既存の境界も同じ）。[組み込みAPI仕様](embedding-api.md)の逸脱一覧に行を書き、後続の fix-host-unwind-payload-drop（`todo`、`lineage = "fix-link-audit-terminal-sink-panic"`）で直す。
  - panic hook が payload と位置を stderr に書くこと（fix-host-unwind-panic-stderr の範囲。sink の panic も同じ hook を通る）。
  - Started の ack の後の監査の失敗で Terminal を journal に append しないこと（audit-link-failed-terminal。sink の panic もこの経路を通る）と、panic した `resolve` の triple（audit-link-panic-triple）。
  - scheduler の handle の経路（`build_for_link` の Engine は sink を持たない）。
- **観測される変化**: (1) `finish` の Terminal の submit で sink が panic した link は、呼び出し側へ unwind せず `Err(LinkError::InternalFailure)` を返す（issue #787）。(2) triple の submit で sink が panic した link は、今は panic した sink へ `Terminal(InternalFailure)` をもう一度 submit するが、変更後は submit しない（Q2=A）。戻り値は今と同じ `InternalFailure`。今は `finish` がこの場合に journal へ `Terminal(InternalFailure)` を append しているので、変更後はこの場合の journal の Terminal が無くなり、sink が `Failed` を返したときと同じ形になる（D-170 の link の文の取り残しで、audit-link-failed-terminal が直す。下の「done PR で行う逸脱一覧の更新」）。(3) Started の submit で sink が panic した link は、戻り値（`InternalFailure`）と sink の submit の回数（1 回）が今と同じで、journal に emergency slot の `Terminal(AuditFailure)` が置かれる（journal は外から観測できない）。
- **受入基準**（どれも `tests/audit_link_resolver.rs` に足し、`Backend::TreeWalk` と `Backend::VmExperimental` の両方で回し、両者の戻り値の variant・submit の回数・sink が `Ack` した envelope 列が一致することも確かめる。sink は `tests/support/audit_resolver.rs` の `PlanSink` に「この submit で panic する」応答を足して作る。panic の前に lock を外し、`Mutex` を poison しない）:
  - **LSP-AT-01（Terminal の submit の panic）**: import 1 件の成功する link で、sequence 0〜3（Started・triple）を `Ack`、sequence 4 の `Terminal(Completed)` の submit で panic する sink を使う。`engine.link` を外側の `std::panic::catch_unwind` で包むと `Ok(Err(LinkError::InternalFailure { fault_id, safe_message }))` になり、`fault_id != 0`、`safe_message` と `format!("{:?}", error)` が panic の payload の文字列を含まない。sink の submit は 5 回（Terminal を再送・再生成しない）。同じ計画で sequence 4 を `Fail` にした link は今までどおり `LinkError::AuditFailed { failure: AuditFailure::Sink }` で、すべて `Ack` の link は `Ok` である（issue #787 の正常・panic・ふつうの失敗の 3 つ）。
  - **LSP-AT-02（Started と triple の submit の panic）**: `link_with_plan`（2 つの import）で、(a) 1 回目の submit（Started）で panic する link は `Err(LinkError::InternalFailure)`、resolver の呼び出し 0 回、sink の submit 1 回。(b) 7 回目の submit（2 組目の triple の `HostCallFinished`）で panic する link は `Err(LinkError::InternalFailure)`、resolver の呼び出し 2 回、sink の submit 7 回（panic のあと Terminal を submit しない。Q2=A）。どちらも外側の `catch_unwind` は `Ok` である。
  - **LSP-AT-03（Engine を poison しない・guard が残らない）**: LSP-AT-01 の panic の link のあと、同じ thread で同じ Engine に、`compile`・別の `operation_id` の `link`（sink は以降 `Ack`）・`run_audited` を呼ぶと、それぞれ成功し（`link` は `Ok`、`run_audited` は `AuditedOutcome::Outcome(Completed)`）、再入の拒否（`InternalFailure`）にならない（Q1=A）。
  - **LSP-AT-04（ふつうの経路を変えない）**: 既存の `tests/audit_link_resolver.rs`（AIR-AT-01〜04 と `panic_after_started_closes_with_internal_failure_terminal`）と `tests/audit_reentrancy.rs` が無改変で通る。
- **tree と VM**: tree と VM は同じ `Engine::link` を通る（`link_inner` は backend で分かれない）。言語の挙動・課金は変えず、変えるのは link の監査 stream の sink の panic のときの戻り値と submit の回数だけである。受入基準の各テストで両 backend の結果の一致を確かめる（[開発ループ手順書](loop-runbook.md) §14.1 の差分テストに当たる確かめ）。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B5（audit sink。host が渡す native の callback で、B3 の host callback と同じく panic しうる）。§10 の TM-015（runtime bug・panic が host process を終了させる・host へ伝わる。catch 可能な panic を `InternalFailure` へ変換）と TM-014（host の callback の panic を `catch_unwind` して `InternalFailure`）に対し、LSP-AT-01・02 が sink の panic を `InternalFailure` に変換して unwind が外へ出ないことを（payload の `Drop` が panic する場合を除く。範囲外の項）、LSP-AT-01 が payload を出さないこと（TM-023）を確かめる。TM-011（Started・Terminal 必須）は、sink の panic を sink の失敗と同じく fail-closed にして以後の event を作らないことで扱い、Terminal を journal に置かない取り残しは audit-link-failed-terminal の範囲のままである。
- **done PR で行う逸脱一覧の更新**: 冒頭の逸脱一覧の D-170 の行（Started の ack の後の監査の失敗で Terminal を append しない）の link の stream の文に、「link の stream の sink の submit が panic したときも同じ経路を通り、戻り値は `LinkError::InternalFailure`（Started の ack の後の triple の submit の panic では、Terminal を journal に append しない）」を書き足す（判断役が選択（PR #790）Q2=A の理由のとおり、この書き足しを落とさない）。冒頭の逸脱一覧の「link の stream で sink の `submit` が unwind panic したとき、§10 の…を満たさない」の行（設計 PR で足した）を削除する。[組み込みAPI仕様](embedding-api.md)の逸脱一覧の「audit sink を設定した engine で、sink の `submit` が unwind panic すると…」の行（設計 PR で足した）から link の文（「link: …fix スライス fix-link-audit-terminal-sink-panic で直す。」）を消し、run の文と fix-run-audit-sink-panic は残す（行の書き出しも run だけの形に直す）。実装の中で、ほかに目標と食い違う点が見つかれば行を足す。
- **想定の変更規模**: `src/` 約 30〜80 行（`src/embedding.rs` の `LinkAudit` に fault ID の field と submit の捕捉、`Engine::link` の戻り値の優先、doc comment）。テスト +150〜250 行（`tests/support/audit_resolver.rs` の `Reply` に panic を足す分と、`tests/audit_link_resolver.rs` の 4 つの受入基準）。触る仕組みは link の監査 stream の sink 呼び出しの境界 1 つ、受入基準 4。
- **決定記録（判断役が選択（PR #790）Q1=A・Q2=A・Q3=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/790#issuecomment-7824872208 、決定 https://github.com/kamonabe1927/Tsumugi/pull/790#issuecomment-7824909243 。上の実装範囲・受入基準は選んだ案の形で書いてある。
  - **Q1（sink の panic のあと Engine を poison するか）= A**: 判断役が選択（PR #790）。Engine を poison せず、その link だけを `LinkError::InternalFailure` にする（実装範囲の「Engine の扱い」、LSP-AT-03）。理由: [組み込みAPI仕様](embedding-api.md) §9 の表は `Engine` を build 後 immutable とし、§10 規則 4 の poison は context だけのもので、link は context を持たない。sink の panic をその link の 1 回分の構造化された失敗に閉じるのが原則 6、公開 API と可変の状態を足さないのが原則 8。`tests/audit_reentrancy.rs` の rg_at_04 の 3 つ目（sink が panic した `run_audited` のあと同じ Engine の入口が使える）とも合う。採らなかった案 B（Engine に印を持たせ以後の入口を拒否する）は、1 回の callback の panic で `Arc` で共有される Engine 全体を止め、優先順位の表の「ホストの可用性」と §9 の immutable の契約に逆らう。原則 1 の「壊れた callback を呼び続けない」は Q2=A と、呼ぶたびに捕まえることで足りる。
  - **Q2（panic のあと、その stream で sink を呼ぶか）= A**: 判断役が選択（PR #790）。呼ばない。`Pending` のときと同じく以後 submit せず、Terminal を再送・再生成しない（実装範囲の「panic のあとの stream」、LSP-AT-02 の (b)）。理由: §10.1 は permanent sink error で fail-closed にし、その後の event 生成を禁止する。panic した sink は `Failed(Permanent)` を返した sink より状態が分からないので、それより緩く扱う理由が無い。link の stream の今の規則（`Failed`・`Pending` のあとは `broken` で `finish` を呼ばない）と同じ経路に乗せるので失敗の形が 1 つになる（原則 6・8、優先順位の表の「構造化された停止・失敗」＞「best-effortでの実行継続」）。issue #787 の「Terminal を再送・再生成しない」にも厳しい側で合う。この選択で、triple の panic のあとの journal の `Terminal(InternalFailure)`（今は `finish` が append する）が無くなり、`Failed` と同じ形になる。これは D-170 の link の文と audit-link-failed-terminal が直す取り残しと同じもので、done PR で D-170 に sink の panic の経路を書き足す（上の「done PR で行う逸脱一覧の更新」）。採らなかった案 B（今の挙動を残し、triple の panic のあとも `finish` が同じ sink へ Terminal を submit する）は、panic した callback をもう一度呼ぶ best-effort の継続で、`Failed`・`Pending` と扱いが分かれる例外が増える。TM-011 の Terminal 必須は、sink の再呼び出しではなく journal への append（audit-link-failed-terminal）で満たすのが §10.1 の形である。
  - **Q3（run の監査付きの経路をこのスライスに含めるか）= A**: 判断役が選択（PR #790）。含めず、[組み込みAPI仕様](embedding-api.md)の逸脱一覧の行と後続の fix スライス fix-run-audit-sink-panic（`todo`。order は `slices.toml` が正本）で直す（範囲外の 1 項目め）。理由: run には link に無い未決の判断（Started・配送中の panic のあとの Terminal、`context.running` の戻し方と poison、`tests/audit_reentrancy.rs:691` の期待値の変え方）があり、判断の候補に出さないまま本設計に足せない。[開発ループ手順書](loop-runbook.md) §14.1 の「触る仕組みは 1 つまで」と原則 8・9 に合い、取り残しは逸脱一覧と後続スライスに記録されるので原則 1 の穴を隠さない（loop-guard §4.3 の取り残しの扱いと同じ形）。採らなかった案 B（捕捉を `submit_guarded` の 1 か所に寄せて link と run を本スライスで直す）は、run の判断が未決のまま範囲が監査の経路 2 つになり §14.1 を超え、issue #787 の受け入れた範囲（link）の直しも遅れる。

#### audit-import-resolver-deny 実装スライス（拒否された import（resolver 未 grant・mount 未登録の `Denied`）でも host-call triple を出す）

> 状態: **未実装**（設計のみ。本小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。逸脱一覧の「拒否された import は host-call triple を出さない」の行を解消する。§8 規則4（deny でも Started/Finished を両方出し、Finished の outcome を `Denied`、effect を `None` にする）を、facade の `Engine::link` の 2 つの拒否（resolver 未 grant・mount 未登録）に当てる。audit-import-resolver-scope の審査の引き継ぎ（設計 PR #774 の審査 https://github.com/kamonabe1927/Tsumugi/pull/774#issuecomment-7758262266 、needs-design issue #775 の判断 Q9=A）で足したスライスで、`lineage = "audit-import-resolver-scope"`。下の前提・実装範囲・受入基準は、この設計 PR の判断の候補 Q1〜Q5 を判断役が A に決めた形で書いている（判断役が選択（PR #804）。下の「決定記録」）。Q1=A の反映として、§8 の link の stream の段落に「または import を拒否する link」を書き足し、[組み込みAPI仕様](embedding-api.md) の目標の章の同じ内容の 2 か所（§5 の `LinkRequest.operation_id` のコメントと、`link` の説明の段落の「resolver capabilityなしで…terminal `Denied`」・link の stream の文）も同じ条件に直した（PR #804 のレビュー指摘 1）。

設計時点（main `fdae203`）の事実（探し方: 拒否の経路は `src/embedding.rs` を `resolver_absent_denial(`・`knows_mount(` で grep し、`#[cfg(test)]` を除いた。拒否された link を sink を持つ Engine で確かめるテストは、`tests/` と `src/` の `#[cfg(test)]` を `LinkError::Denied`・`CapabilitySet::empty`・`with_known_mounts` で grep し、同じテストの関数で `.audit_sink(` に渡す sink の型を読んだ。CLI の拒否のテストは `tests/` を「module resolver が許可されていません」で grep した。探し方はどれも文字列の形の 1 種類なので、helper・マクロを経由して拒否された link を sink で数える箇所が残りうる）:

- resolver 未 grant の拒否は `link_inner` の step 1（`src/embedding.rs:1390-1398`）で、script に import があれば `Err(LinkError::Denied(resolver_absent_denial()))` を返す。この点は engine・revision・backend の検証（`:1370-1378`）と step 0 の cancel（`:1382-1384`）の後、root source の課金（`:1402-1404`）の前である。`has_imports` は top-level の import specifier の列が空でないことと同じ（`src/embedding.rs:1276-1283`）なので、このとき `import_specifiers()` の先頭が必ずある。
- mount 未登録の拒否は `normalize_specifier`（`src/embedding.rs:1765-1786`）の中で、`crate::module::normalize_import_specifier`（`src/module.rs:42-53`。純粋な関数で、resolver を呼ばない）が通った後に `resolver.knows_mount(&mount)` が偽なら同じ `Denied` を返す（`:1778-1780`）。malformed な specifier は `knows_mount` より前に `LinkError::Resolve(invalid_import_specifier)` を返す（`:1773-1774`）。`normalize_specifier` を呼ぶのは `resolve_module_imports` の各 import の先頭（`:1571`。その前は cancel の確かめだけ）で、link の stream を開く `ensure_started`（`:1596-1600`）は cycle・depth の確かめの後、`resolve_and_read` の直前にある。
- link の stream は、sink を持つ Engine だけが `link_audit_for`（`src/embedding.rs:2011-2030`）で作り、最初の `ensure_started` で開く。`Engine::link` は `audit.started` のときだけ `finish` で Terminal を出す（`:1340-1350`）。`Denied` の Terminal は `TerminalOutcome::Denied` で、`error` の code は `link_error_audit_code` の `capability`（`:1857`。Terminal は `:2221`・`:2230-2248`）。
- triple の組み立ては `crate::builtin_core::import_resolver_host_call_triple`（`src/builtin_core.rs:2115-2225`）1 つで、`decision` は常に `Allow`、`rule_id` は `capability-granted`、`function` は `resolve`、`capability` は `module_resolver`、`action` は `import`。要約は `summarize_import_resolve`（`src/embedding.rs:1879-1914`）1 つが作り、今は `Err(LinkError::Denied(_))` を `HostError`・`error_code = "capability"` に写す（拒否は `resolve_and_read` の外で起きるので、今この分岐を通る経路は無い）。
- 他の host call の拒否の triple は、`decision = Deny`・`outcome = Denied`・`effect_status = None`・`rule_id = "deny-by-default"`・`error_code` はその error の `ErrorKind` の文字列（fs: `src/builtin_core.rs:1588-1612`、`print`/`input`/`now`/`exit`: `:1942-1948`）。
- 今のテストで拒否された link の envelope を数えるのは `tests/audit_link_resolver.rs` の `air_at_02_links_that_do_not_open_a_stream`（`:460-`）だけである。resolver 未 grant（id 3002、`:472-475`）と最初の resolve より前の mount 未登録（id 3004、`:488-495`）の後に `sink.len() == 0`（`:496-500`）、resolve の後の mount 未登録（id 3005、`:502-527`）で envelope 5 件（Started・triple 1 組・`Terminal(Denied)`）を期待する。ほかの拒否のテスト（`src/embedding.rs` の `link_denies_imports_without_resolver`（`:5284`）・`cap_at_16_import_without_resolver_is_denied_call_0`（`:8081`）・`unregistered_mount_is_denied`（`:8197`）、`tests/compile_parse_budget.rs:116-124`）は `SyncAuditSink` を使い、結果の `Denied` と resolver の呼び出し 0 回だけを見る。
- CLI は `SyncAuditSink`（`src/main.rs:276-278`）を設定し、これはどの batch にも `Ack` を返す（`src/audit.rs:2392-2402`）。`--allow-import-root` が無い CLI で import を含む script は resolver 未 grant の `Denied` になり、`print_link_error`（`src/main.rs:519-528`）の固定の診断と `link_error_exit_code`（`:293-`）の終了コードになる。これを確かめるテストは `tests/integration.rs:3106`・`:3233`・`:3847`。
- scheduler の handle の経路の link（`src/engine.rs:1079-` の `link_graph`）は `build_for_link`（`:1108`）の sink を持たない Engine を使うので、stream を開かない（`link_audit_for` が `None`）。

- **前提**: depends_on の audit-import-resolver-scope は done（link の stream・`ensure_started`・`emit_triple`・`finish`・要約の関数 1 つ・triple の組み立ての関数 1 つ）。Q1〜Q19 の決定（§14 の audit-import-resolver-scope の小節）は変えない。とくに Q5（`Pending` を待たず fail-closed）、Q8（envelope の `timestamp` は 0）、Q13（root の importer は `arguments` に置かない）、Q14（`request_bytes` は 0）、Q19（triple は byte を持たない要約だけから組む）は拒否の triple にもそのまま当てる。
- **実装範囲**（Q1〜Q4 = A。tree と VM は同じ `Engine::link` を通り、CLI はその呼び出し側なので、触る仕組みは link の監査 1 つ）:
  - **stream を開く条件（Q1=A）**: sink を持つ Engine の `Engine::link` は、resolver を呼ぶ link に加えて、import を拒否する link（resolver 未 grant の `Denied`、mount 未登録の `Denied`）でも stream を開く。拒否を返す前に `ensure_started` で Started を append・submit し、ack を受けてから拒否の triple を積み、`Err(LinkError::Denied)` を返す。Terminal は今の `finish` のまま `Terminal(Denied)`（code `capability`）。resolver 未 grant の拒否は root source の課金より前なので、その Terminal の `usage` は課金 0 の値になる（課金の順と値は変えない）。step 0 の cancel、engine・revision・backend の不一致、import 0 件、malformed な specifier の `Resolve`（拒否ではない）、sink を持たない Engine（scheduler の handle の経路）は今のまま stream を開かない。
  - **拒否の triple の形（Q2=A・Q3=A）**: 拒否された import 1 つにつき triple を 1 組出す（link は最初の拒否で止まるので、1 つの link で拒否の triple は高々 1 組）。`function`・`capability`・`action` は許可の triple と同じ `resolve`・`module_resolver`・`import`。`CapabilityDecision` は `decision = Deny`・`rule_id = "deny-by-default"`、`HostCallFinished` は `outcome = Denied`・`effect_status = None`・`error_code = Some("capability")`（Terminal の code と同じ `ErrorKind::Capability`）・`response_bytes = 0`・response の body は `Omitted`（0）。`request_bytes` は 0（Q14）。
    - specifier: mount 未登録の拒否は、許可の triple と同じく正規化済み specifier を `arguments` と resource の `specifier` に置く（`normalize_import_specifier` は通っている）。resolver 未 grant の拒否は、root の import の列の先頭の specifier を同じ `normalize_import_specifier` で正規化して置く。正規化に失敗する（malformed）ときは specifier を置かない（`arguments` は空の列、resource に `specifier` の key を置かない）。script に書かれた specifier の原文は置かない（絶対 path などの原文が Identifier として載らないように。§9.1、TM-010）。
    - importer: 許可の triple と同じ（Q13）。resolver 未 grant の拒否は root の import なので importer を置かない。mount 未登録の拒否は、その import を書いた module があれば `arguments` の 2 個目に置く。
  - **組み立ての関数**: 拒否の triple も `import_resolver_host_call_triple` 1 つで組む（別の写しを作らない）。要約の `outcome` が `Denied` のとき `decision = Deny`・`rule_id = "deny-by-default"` にする分岐と、specifier を `Option<&str>` で受ける形にする。拒否の要約も `summarize_import_resolve` 1 つで作る（`Err(LinkError::Denied(_))` を `outcome = Denied`・`error_code = Some("capability")`・byte 0 に写すよう直す）。要約の型（`Copy` かつ `'static`）と「triple の組み立てには `&[u8]` を渡さない」規則（Q19）は変えない。
  - **監査の失敗**: 拒否の link の Started・triple の submit の失敗と `Pending` は、許可の link と同じく `LinkError::AuditFailed` を返す（Q5）。このとき host には `Denied` ではなく `AuditFailed` が返る（監査の失敗が優先する。run・許可の link と同じ）。Terminal を append しない点は逸脱一覧の D-170 の link の文のまま（audit-link-failed-terminal で直す）。
  - **done PR で行う逸脱一覧の更新**: 「拒否された import は host-call triple を出さない」の行を消す。[組み込みAPI仕様](embedding-api.md) §13.1 の表に 1 行（変更: sink を持つ Engine の `link` が import の拒否（resolver 未 grant・mount 未登録の `Denied`）でも stream を出し、sink の失敗（`Failed`・`Pending`・journal の拒否）で `Denied` ではなく `LinkError::AuditFailed` を返すこと（audit-import-resolver-deny）／壊れるもの: 拒否された link の `LinkError::Denied` を分岐に使い、`Ack` 以外を返しうる sink を設定した外部の host／`language_revision`: bump なし／設計の記録: [決定性・実行時監査仕様](determinism-and-audit.md) の audit-import-resolver-deny 実装スライス）を足す（Q5=A）。実装の中で、ほかに目標と食い違う点が見つかれば行を足す。
- **範囲外**:
  - Started の ack の後の監査の失敗で Terminal を append しないこと（逸脱一覧の D-170 の link の文。audit-link-failed-terminal）。
  - resolver・`ModuleSource`・`knows_mount` の中の panic の triple（audit-link-panic-triple。`knows_mount` は resolver の method なので、Started の後の import でその中で panic すれば今と同じく `Terminal(InternalFailure)` だけになる）。
  - malformed な specifier（`Resolve(invalid_import_specifier)`）と、最初の resolve より前の cycle・depth の失敗で stream を開かないこと。拒否（deny）ではなく、resolver を呼ばない link の失敗である（§8 の link の stream の段落は resolver を呼ぶ link と import を拒否する link を対象にする）。
  - scheduler の handle の経路の link（sink を持たない。逸脱一覧の「scheduler の handle の経路…」の行のまま）。
  - `knows_mount` の呼び出しを host call として triple にすること（mount の判定は拒否の決め方で、resolver の呼び出しとして数えない。`max_host_calls` にも数えない）。
- **観測される変化**: sink を持つ Engine で import を拒否された `Engine::link` が、`LinkRequest.operation_id` の stream（Started・拒否の triple・それまでの許可の triple・`Terminal(Denied)`）を sink に送るようになる。sink が `Failed`・`Pending` を返す・journal が拒否する Engine では、拒否された link の結果が `Denied` から `AuditFailed` に変わる。CLI は `SyncAuditSink` が常に `Ack` を返すので、`--allow-import-root` の無い CLI の結果・stderr・終了コードは変わらない（envelope は捨てられる）。resolver の呼び出しの回数（拒否は 0 回のまま）・課金の値・`LinkError::Denied` の `Denial` は変わらない。
- **既存テストへの影響**: `tests/audit_link_resolver.rs` の `air_at_02_links_that_do_not_open_a_stream` の期待値が変わる（Q4=A）。id 3002 と 3004 は stream を開くので `sink.len() == 0` の確かめから外し、stream を開かない link（import 0 件の 3001、step 0 の cancel の 3003）だけで `sink.len() == 0` を確かめる形に直す。id 3005 は envelope 5 件から 8 件（Started・許可の triple・拒否の triple・`Terminal(Denied)`）に変わる。拒否された link の新しい期待は AID-AT-01・02 で確かめる。ほかの拒否のテスト（上の事実の `SyncAuditSink` の 4 つと CLI の 3 つ）、AIR-AT-01・03・04・05、LSP-AT-01〜04 は resolver を grant し mount を知っている link か `SyncAuditSink` の link なので変わらない。
- **受入基準**:
  - **AID-AT-01（resolver 未 grant の拒否、tree と VM）**: sink（`InMemoryAuditSink`）を持つ Engine で、import を含む script を resolver を grant しない `CapabilitySet` で link すると、結果は今と同じ `Err(LinkError::Denied)`（`Denial` は `ResourceNotGranted`・`ModuleResolver`）で、sink の `execution_id = operation_id` の stream は Started・`HostCallStarted`・`CapabilityDecision`・`HostCallFinished`・Terminal の 5 件である。`CapabilityDecision` は `Deny`・`deny-by-default`、`HostCallFinished` は `Denied`・`None`・`error_code = capability`・`response_bytes = 0`、Terminal は `Denied`・code `capability`・`import_graph_hash = None`・課金 0 の `usage`。`arguments` と resource の `specifier` は先頭の import の正規化済み specifier（`import "a.tsg"` なら `@default/a.tsg`）。先頭の specifier が malformed なら `arguments` は空で resource に `specifier` が無い。tree と VM の stream は Started の `backend` 以外 byte まで同じ（AIR-AT-01 と同じ比べ方。§6.7 の差分テストへの追加）。
  - **AID-AT-02（mount 未登録の拒否）**: resolver を grant し mount を知らない import を含む link で、(a) 最初の resolve より前の拒否は resolver の呼び出し 0 回で、stream は Started・拒否の triple・`Terminal(Denied)` の 5 件、(b) resolve の後の import の拒否は resolver の呼び出し 1 回で、Started・許可の triple・拒否の triple・`Terminal(Denied)` の 8 件で、拒否の triple の `operation_id`・`call_id` は許可の triple の次の番号。(b) の拒否の triple の `arguments` は importer が root なので要素 1 個。`air_at_02_links_that_do_not_open_a_stream` を上の「既存テストへの影響」のとおりに直したものを含む。
  - **AID-AT-03（stream を開かない link は変えない）**: import 0 件・step 0 の cancel・malformed な specifier の `Resolve`（resolver を grant したとき）の link は、今と同じく sink に envelope を 1 件も送らない。
  - **AID-AT-04（監査の失敗）**: resolver 未 grant の拒否の link で、Started の submit が `Failed`・`Pending` なら `Err(LinkError::AuditFailed)` を返し、拒否の triple を submit しない。拒否の triple の submit が `Failed`・`Pending` なら `Err(LinkError::AuditFailed)` を返し、以後 submit しない（Terminal の扱いは AIR-AT-03 の今の期待のまま。D-170）。どちらも resolver の呼び出しは 0 回。
  - **AID-AT-05（CLI）**: `--allow-import-root` の無い CLI（tree の file と VM の file）で import を含む script を流すと、stderr と終了コードは今と同じ（`tests/integration.rs:3847` の期待のまま）。`src/main.rs` の `#[cfg(test)]` で、CLI と同じ経路の link を `InMemoryAuditSink` の Engine で流すと、拒否の stream（5 件）が sink に届く。
- **想定の変更規模**: `src/` 約 60〜150 行（`src/embedding.rs` の `link_inner` の resolver 未 grant の分岐と `resolve_module_imports` の mount 未登録の分岐で stream を開いて拒否の triple を積む約 30〜60 行、`summarize_import_resolve` の `Denied` の分岐 約 5〜10 行、`src/builtin_core.rs` の `import_resolver_host_call_triple` の `Deny` の分岐と specifier の `Option` 約 20〜50 行、`normalize_specifier` が拒否のときに正規化済み specifier を返す形 約 10〜30 行）。テスト 約 200〜350 行（`tests/audit_link_resolver.rs`、`src/main.rs` の `#[cfg(test)]`）。触る仕組みは link の監査 1 つ。tree と VM は同じ `Engine::link` を通るので、[開発ループ手順書](loop-runbook.md) §14.1 の tree と VM の規則は AID-AT-01 の差分の確かめで満たす。受入基準 5。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B2（capability dispatcher → host adapter。`module_resolver` の grant の有無と `knows_mount` による拒否）と B5（audit sink。拒否の link の中での sink の呼び出しと ack）。§10 の TM-011（deny を監査から隠す）が直す対象で、AID-AT-01・02 で拒否が triple と Terminal に残ることを確かめる。TM-010（event への path の漏れ）は、specifier の原文を置かず正規化できた specifier だけを置く規則（実装範囲の「specifier」）と AID-AT-01 の malformed の確かめで扱う。sink の失敗の fail-closed（TM-011 の sink failure policy）は AID-AT-04。§11 の TM-AT-11・TM-AT-10 の範囲を link の拒否に広げる形で、新しい TM-ID は足さない。
- **決定記録（判断役が選択（PR #804）Q1=A・Q2=A・Q3=A・Q4=A・Q5=A）**: Q1〜Q4 の判断の候補は PR #804 の本文の「判断の候補」、決定 https://github.com/kamonabe1927/Tsumugi/pull/804#issuecomment-7869748346 。Q5 は下の項。
  - **Q1（拒否された import で link の stream を開く条件）= A**: 判断役が選択（PR #804）。sink を持つ Engine の link は、resolver 未 grant の `Denied` と mount 未登録の `Denied` のどちらでも stream を開き、Started → 拒否の triple → `Terminal(Denied)` を出す（実装範囲の「stream を開く条件」）。§8 の link の stream の段落に「または import を拒否する link（resolver 未 grant・mount 未登録の `Denied`）」を書き足した。理由: §8 規則4 と TM-011（deny を監査から隠さない）を 2 つの拒否の両方で満たすのは A だけ（原則 7。原則 2 の deny-by-default の拒否が監査で読める）。拒否の triple は 1 つの link で高々 1 組なので sink の呼び出しは有界（原則 1・3 に触れない）。sink が `Failed`・`Pending` のとき結果が `Denied` から `AuditFailed` に変わるのは、どちらも link を通さない fail-closed で Q5 と同じ向き。採らなかった案: B（mount 未登録だけ開く）は capability の欠如による拒否が監査に残らず、さらに取り残しと後続を作る（原則 7・TM-011 に反しうる）。C（triple を出さず Started と Terminal だけ）は規則4 を満たさず逸脱一覧の行を消せない（原則 7 に反しうる）。
  - **Q2（resolver を呼んでいない拒否の triple の specifier・importer）= A**: 判断役が選択（PR #804）。mount 未登録は許可の triple と同じく正規化済み specifier と（root でなければ）importer を置く。resolver 未 grant は root の import の列の先頭を `normalize_import_specifier` で正規化して置き、malformed なら specifier を置かない。原文は置かない（実装範囲の「specifier」「importer」）。理由: 許可の triple と同じ形（Q12・Q13）で「どの import が拒否されたか」を残し（原則 7）、原文を載せない（原則 7 の「秘密情報を無制限に記録しない」、TM-010）。`normalize_import_specifier` は resolver を呼ばない純粋な関数で、絶対 path・`..` などは `PathError` で落ちるので、原文が出る経路が無い。採らなかった案: B（原文を置く）は絶対 path などの原文が Identifier（既定 Reveal）で event に載りうる（原則 7・TM-010 に反しうる）。C（resolver 未 grant では specifier を置かない）は反しないが、どの import で拒否されたかが読めず許可の triple と形が分かれ、A で原文を出さずに同じ情報を残せるので選ばない。
  - **Q3（拒否の triple の rule_id・error_code）= A**: 判断役が選択（PR #804）。`decision = Deny`・`rule_id = "deny-by-default"`・`outcome = Denied`・`effect_status = None`・`error_code = "capability"`・byte は 0・body は `Omitted`（実装範囲の「拒否の triple の形」）。理由: fs と `print`/`input`/`now`/`exit` の拒否の triple と同じ規則にそろえる（原則 8、audit-host-boundary-scope の Q4=A（PR #686）との一貫性）。fs でも mount 未登録は `deny-by-default` で理由を分けていない。Terminal の code と triple の `error_code` が同じ `capability` になる。採らなかった案: B（理由ごとの `rule_id`）は反しないが、ほかの host call に無い語彙を足し、読む側が host call の種類で読み方を変えることになる（原則 8）。理由の区別は specifier（Q2=A）と resolver の呼び出しの有無から読める。
  - **Q4（`air_at_02_links_that_do_not_open_a_stream` の期待値との食い違い）= A**: 判断役が選択（PR #804）。既存テストの期待値を変える（「既存テストへの影響」のとおり、3002・3004 を `sink.len() == 0` の確かめから外し、3005 を 5 件から 8 件にする）。新しい期待は AID-AT-01・02 で確かめる。理由: このテストは今の逸脱を固定したもので、逸脱一覧の行が解消先をこのスライスと書いている。期待値を新しい挙動に合わせて確かめるのが再現可能な検証の形（原則 9）。3005 は Started 1 + 許可の triple 3 + 拒否の triple 3 + Terminal 1 = 8 件。採らなかった案: B（既存テストを変えない）は §8 規則4 との差を残したままスライスを閉じることになり（原則 7 に反しうる）、Q1=A とも両立しない。
  - **Q5（拒否された link の結果が sink の失敗で `Denied` から `AuditFailed` に変わることを [組み込みAPI仕様](embedding-api.md) §13.1 の表に記録するか。PR #804 のレビュー指摘 2）= A**: 判断役が選択（PR #804）。判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/804#issuecomment-7873366745 、決定 https://github.com/kamonabe1927/Tsumugi/pull/804#issuecomment-7873385043 。done PR で §13.1 の表に 1 行足し、小節の「done PR で行う逸脱一覧の更新」にその項目を入れた（言語の挙動・公開 API・実装範囲・受入基準 AID-AT-01〜05 は変えない）。理由: (1) §13.1 の対象の文は「crate root の公開型の形、または公開 API の受理条件・振る舞いを変える破壊的変更を受容したときは、この表に 1 行で記録する」で、受容の条件が記録である（main `fdae203` の `docs/embedding-api.md:606-611`。「振る舞い」まで広げたのは PR #655 Q1=A）。「観測される変化」のとおり、sink を持つ Engine で拒否された `Engine::link` の結果は sink の失敗で `Denied` から `AuditFailed` に変わり、`LinkError::Denied` を分岐に使い `Ack` 以外を返しうる sink を設定した host のコードは実行時に変わる。(2) 原則 9（動機・保証・トレードオフの文書化）と原則 7（監査を前提にする変更を host が公開 API の正本 1 か所で知れる）。(3) 同じ種類の変更（link が sink の失敗で `AuditFailed` を返す）は audit-import-resolver-scope の行（`docs/embedding-api.md:620`）で記録済みで、それにそろう。今の挙動（main `fdae203`）: resolver 未 grant の拒否（`src/embedding.rs:1390-1398`）と mount 未登録の拒否（`normalize_specifier`、`:1765-1786`）はどちらも stream を開く前に `Err(LinkError::Denied(..))` を返し、`Engine::link` が `AuditFailed` を返すのは `finish` の失敗（`:1340-1350`）と `resolve_and_read` の前後の submit の失敗（`:1599`・`:1617`）だけなので、今は最初の resolve より前に拒否された link は sink に触れず、sink の状態によらず `Denied` を返す。`language_revision` は bump なし（link の監査だけを変え、script の観測値・課金・`Denial` を変えない）。採らなかった案: B（記録せず、audit-import-resolver-scope の行に含まれるという理由を小節に書く）は原則 9 に反しうるので選ばない。その行を書いた時点の目標の章と設計の記録は「resolver を呼ぶとき」だけ stream を出すとしており、これまで必ず `Denied` だった入力の結果が変わることはその行から読めない。理由を小節（経緯の記録）に書くだけでは公開 API の正本に変化が残らない。alpha の後方互換無保証は破壊を受容する根拠であって、記録を省く根拠ではない（PR #655 Q1=A で C を退けた理由と同じ）。

#### audit-link-failed-terminal 実装スライス（link の stream が Started の ack の後の監査の失敗で返るとき、Terminal を journal に append してから返す）

> 状態: **実装済み**（実装 PR は `docs/slices.toml` の `impl_pr`。本小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。逸脱一覧の D-170 の行のうち link の stream の文（「link の stream（audit-import-resolver-scope の実装範囲）も同じ差を持つ」から「`audit-link-failed-terminal`（`todo`、未設計）で直す（PR #777 の審査の引き継ぎ）」まで）を解消する。§8 規則10（Started のある execution には sink の配送の成否にかかわらず journal 上の Terminal が必ず 1 件ある）と §10.1（emergency slot へ `Terminal(AuditFailure)` を append し、Terminal が journal へ append された後でのみ `AuditFailed` を返す）を、facade の `Engine::link` の stream に当てる。audit-import-resolver-scope の審査の引き継ぎ（設計 PR #777 の審査 https://github.com/kamonabe1927/Tsumugi/pull/777#issuecomment-7762944546 ）で足したスライスで、`lineage = "audit-import-resolver-scope"`。下の実装範囲・受入基準は、この設計 PR の判断の候補 Q1〜Q3 を判断役が A に決めた形で書いている（判断役が選択（PR #809）。下の「決定記録」）。

設計時点（main `be78f5e`）の事実（探し方: link の stream の失敗の経路は `src/embedding.rs` の `impl LinkAudit` を `broken = true`・`pending_seen`・`append_terminal(` で grep し、`Engine::link`（`:1311-1361`）から呼ばれる順に読んだ。link の stream の失敗を確かめる既存テストは `tests/` と `src/` の `#[cfg(test)]` を `LinkError::AuditFailed`・`audit_failed(`・`link_with_plan`・`deny_with_plan` で grep した。探し方は文字列の形の 1 種類なので、helper を経由して link の stream の submit の回数を数える箇所が残りうる）:

- `Engine::link` は `link_inner` を `catch_host_unwind` で包んで呼び（`src/embedding.rs:1331-1339`）、その後 `audit.started && !audit.broken` のときだけ `finish` で Terminal を append・submit する（`:1341-1350`）。sink の panic を捕まえていれば `InternalFailure` を返す（`:1354-1359`）。`broken` が立った stream には、`Engine::link` も `link_inner` も Terminal を append しない。
- `broken` を立てるのは次の 5 か所で、どれも Terminal を append せずに `Err` を返す。(1) `append_and_submit`（`:2149-2169`）: journal の `append_normal` の拒否（§11 の予算の超過 `BudgetExceeded`・`EventTooLarge` など）と、その後の `submit` の失敗（`:2166`）。(2) `emit_triple` の `can_reserve_host_call` が偽（`:2240-2243`、`AuditFailure::BudgetExceeded`）。(3) `finish` の `fit_terminal_envelope` の失敗（`:2318-2321`、`InvariantViolation`）。(4) `finish` の `append_terminal` の失敗（`:2322-2328`）。(5) `finish` の Terminal の `submit` の失敗（`:2330-2332`。このときは Terminal は journal に append 済み）。Started の失敗（`ensure_started`、`:2173-2231`）は別で、journal への Started の append が拒否されたら Terminal を置かずに返り（`:2189-2195`）、Started の submit が `Ack` でなければ emergency slot の `Terminal(AuditFailure)`（`error: None`、`usage` は `BudgetUsage::default()`、`import_graph_hash: None`）を journal に append し、`pending_seen` でなければ sink へ 1 回 submit する（`:2199-2229`）。
- `submit`（`:2110-2146`）は、sink の panic（`:2126-2131`）と `Pending`（`:2140-2144`）で `pending_seen` を立てる。`Failed` と不正 ack（`:2139`）では立てない。
- `AuditJournal`（`src/audit.rs:1801-1818`）は envelope を持たず、sequence・数・byte と `started`・`terminated` の印だけを持つ。`append_terminal`（`:1994-2021`）は、Started の後で Terminal がまだ無ければ、通常の event・byte の上限を見ずに予約 slot で append し、失敗するのは sequence の overflow（`SequenceExhausted`）と、呼び出し側の envelope の種別・sequence の不一致だけである。`append_normal` の拒否・`can_reserve_host_call` の偽（§11 の予算の超過）の後でも Terminal は append できる。`is_started`・`is_terminated`（`:1839-1847`）で外から読める。
- run の監査付きの経路の Started の ack の失敗（`src/embedding.rs:3306-3337`）も、emergency slot へ `Terminal(AuditFailure)`（`usage` は default）を append してから sink へ 1 回 submit し、その結果を見ずに `AuditFailed` を返す。
- 既存テストの今の期待（`tests/audit_link_resolver.rs`。sink は `tests/support/audit_resolver.rs:168-218` の `PlanSink` で、計画が尽きたら `Ack` を返し、`Ack` した envelope だけを `snapshot` に残す）: `air_at_03_audit_failures`（`:553-606`）の (b) は 7 回目（2 組目の `HostCallFinished`）が `Fail` の link で `snapshot().len() == 6`、(d) は 7 回目が `Pending` で `submits() == 7`。`aid_at_04_audit_failures_on_denial`（`:1135-`）は拒否の triple の submit が `Fail` の link で `snapshot().len() == 1`・`submits() == 2`（「Failed の後の submit は 0 回」）。`lsp_at_02_started_and_triple_submit_panic`（`:767-797`）の (b) は 7 回目が panic で `submits() == 7`。`lsp_at_01_terminal_submit_panic`（`:734-763`）は Terminal の submit が panic・`Fail` の link。`lsp_at_04_ordinary_paths_unchanged`（`:866-886`）は Started が `Fail` で `submits() == 2`（emergency slot の Terminal を submit する）。`panic_after_started_closes_with_internal_failure_terminal`（`:612-630`）は resolver の panic で Started と `Terminal(InternalFailure)` の 2 件。`src/main.rs` の `air_at_05_c_audit_failed_exits_70_and_ends_repl_session`（`:1531-1571`）は `max_events: 2` の Engine の link が `AuditFailed { failure: BudgetExceeded }` になることと終了コードだけを見て、sink の envelope は数えない。journal 上の Terminal の有無を確かめるテストは無い。

- **前提**: depends_on の audit-import-resolver-scope は done。fix-link-audit-terminal-sink-panic（PR #790 の Q1=A・Q2=A）と audit-import-resolver-deny（PR #804 の Q1〜Q5）も done で、その決定は変えない。とくに audit-import-resolver-scope の Q3（`LinkError::AuditFailed { failure }` を返す）・Q5（`Pending` を待たず ticket を取り消して fail-closed）、fix-link-audit-terminal-sink-panic の Q2（sink の panic のあとその stream で sink を呼ばない）。
- **実装範囲**（Q1〜Q3 = A。tree と VM は同じ `Engine::link` を通り、CLI はその呼び出し側なので、触る仕組みは link の監査の失敗の経路 1 つ）:
  - **閉じる点を 1 か所にする（Q2=A）**: `Engine::link` の `link_inner` の後（今の `finish` の呼び出しの直後、sink の panic を `InternalFailure` にする前）に、「journal が Started 済み（`journal.is_started()`）で、まだ Terminal が無い（`!journal.is_terminated()`）stream」を閉じる処理を 1 つ置く。今の `Engine::link` は、`finish` が `Err` を返し sink の panic が無いとき、その場で `return Err(LinkError::AuditFailed { failure })` する（main `be78f5e` の `src/embedding.rs:1344-1349`）ので、そのままでは (3)・(4) が閉じる処理に届かない。そこで `finish` の `Err` はその場で返さずに保持し、閉じる処理を通してから、今と同じ戻り値（sink の panic があれば `:1354-1359` の `InternalFailure`、無ければ保持した `AuditFailed { failure }`）で返す（下の「戻り値は変えない」）。`broken` を立てる上の (1)〜(4) と、拒否の link（`emit_denied_import`）の triple の失敗は、どれも `link_inner` から `Err` で戻るか `finish` の中で起きるので、この 1 か所で拾う。失敗の点ごとに Terminal を組む写しを作らない。Started の ack の失敗（journal は Started 済みで、emergency slot の Terminal は `ensure_started` が append 済み）と、journal への Started の append の拒否（journal は Started でない）は、この条件に当たらず今のまま。(5)（Terminal の submit の失敗）は journal に Terminal があるので当たらない。
  - **Terminal の形**: emergency slot（`append_terminal`）へ `Terminal { outcome: AuditFailure, error: None, usage, import_graph_hash: None, context_committed: false, host_effects_may_remain: false }` を 1 件 append する（§10.1 の「emergency slot へ `Terminal(AuditFailure)` を append」）。`usage` は link の台帳の `ledger.usage()`（Q3=A。`finish` と同じ）。sink の panic で止まった stream も同じく `Terminal(AuditFailure)` で、戻り値は今のまま `LinkError::InternalFailure`（Started の submit の panic のとき journal に置く emergency slot の Terminal と同じ形。fix-link-audit-terminal-sink-panic の小節の「観測される変化」(3)）。panic の stream の Terminal の outcome を `InternalFailure` にしないのは、Terminal が記録するのは「その stream の監査が壊れた」ことで、それを出す `finish` が呼べないからである（`finish` の `Terminal(InternalFailure)` は link の本体の panic のときだけ。`panic_after_started_closes_with_internal_failure_terminal` のまま）。
  - **sink へ送るか（Q1=A）**: append した Terminal は、その stream の sink がそれまでにすべて `Ack` を返していた（失敗の原因が journal の拒否・§11 の予算の超過・`fit_terminal_envelope` の失敗で、sink 側でない）ときだけ sink へ 1 回 submit する。sink が一度でも `Ack` 以外（`Failed`・不正 ack・`Pending`・panic）を返した stream では submit しない。この区別のため `LinkAudit` に「sink が `Ack` 以外を返した」印を 1 つ足し、`submit` の `Err` のすべての腕で立てる（`pending_seen` は Started の emergency slot の Terminal の既存の規則のために残し、その意味を変えない）。閉じる処理の submit が `Failed`・不正 ack・`Pending` になったら、戻り値は元の失敗のまま（`Pending` なら今の `submit` のとおり ticket を取り消す。待たない・再送しない）。閉じる処理の submit で sink が panic したら、既存の規則（[組み込みAPI仕様](embedding-api.md) §11 規則1、fix-link-audit-terminal-sink-panic の小節の「link の戻り値」。sink の panic の fault ID は `link_inner` と `finish` のどちらの結果よりも優先する）のとおり `InternalFailure` を返す（fault ID は閉じる submit の panic のもの。閉じる処理は今の `:1354-1359` の `InternalFailure` の写像より前に置くので、その写像がそのまま効く）。
  - **戻り値は変えない**: `Engine::link` の戻り値（`AuditFailed { failure }` の `failure` の値と、sink の panic の `InternalFailure`）は今と同じ。閉じる処理の submit で sink が初めて panic した link（それまで sink はすべて `Ack`）は、sink の panic の既存の規則のとおり `InternalFailure` になる（今はこの submit が無いので起きない。LFT-AT-01 の (b)）。閉じる処理の `append_terminal` が失敗したとき（sequence の overflow）は、その失敗を `failure` にして返す（`ensure_started` の `Err(journal_failure)` と同じ）。(4)（`finish` の `append_terminal` の失敗）の stream では、閉じる処理の `append_terminal` も失敗する。`finish` の `append_terminal` が失敗しうるのは Started の後・Terminal の前・sequence が `next_sequence()` と一致する envelope に対する sequence の overflow（`SequenceExhausted`）だけで、`take_sequence`（`src/audit.rs:1850-1857`）は失敗のとき journal の状態を変えないので、閉じる処理の `append_terminal` は同じ状態で同じ `SequenceExhausted` を返す。このときも上の規則のとおり閉じる処理の失敗を `failure` にして返し、その値は `finish` の失敗と同じ `SequenceExhausted` なので、戻り値は今と同じである（閉じる処理の submit は、Terminal を append していないので行わない）。
  - **テストで journal を読む口**: `AuditJournal` は envelope を持たないので、`LinkAudit` に、journal へ append した Terminal の outcome を 1 つ持つ field（`Option<TerminalOutcome>`、`#[cfg(test)]`）を足し、`finish`・`ensure_started`・閉じる処理の `append_terminal` が成功したところで書く。`Engine::link` の本体を、`(Result<LinkedScript, LinkError>, Option<LinkAudit>)` を返す crate 内の関数に分け、`link` はその結果だけを返す（`#[cfg(test)]` のテストはその関数を呼んで journal の `is_terminated()` と field を読む）。公開 API は足さない。
  - **done PR で行う逸脱一覧の更新**: D-170 の行から link の stream の文を消し、代わりに「link の stream（`Engine::link`）は Started の ack の後の監査の失敗でも emergency slot の `Terminal(AuditFailure)` を journal に append してから返す（audit-link-failed-terminal）。sink が `Ack` 以外を返した stream ではその Terminal を sink へ送らず、journal は envelope を持たないので sink が回復しても再送できない（§10.1 の「sinkが回復すればjournalを再送できる」との差）」を残す。triple の途中（`HostCallStarted` か `CapabilityDecision` まで append した後）で失敗した link は、その triple を `HostCallFinished` で閉じずに Terminal を置く（§8 規則3 と §10.1 の「pending host call を…`HostCallFinished` で論理的に閉じる」に対する差）ので、その行を足す。audit-failed-terminal の範囲（`run_audited_inner` の経路）は D-170 の残りの文のまま。実装の中で、ほかに目標と食い違う点が見つかれば行を足す。
- **範囲外**:
  - run の監査付きの経路（`run_audited_inner`・`run_audited_driver`・`run_audited_driver_vm`）の同じ差。audit-failed-terminal（D-170 の残り）で直す。本スライスは run の経路のコードとテスト（B2-AT-05・AVT-AT-08 の `host-call-fail`）に触れない。
  - 途中で止まった triple を `HostCallFinished` で閉じること（上の「done PR で行う逸脱一覧の更新」）。
  - journal から sink への再送（journal は envelope を持たない）。
  - Started の ack の失敗の emergency slot の Terminal の規則（`Failed`・不正 ack なら sink へ 1 回送り、`Pending`・panic なら送らない。`lsp_at_04_ordinary_paths_unchanged` のまま）と、journal への Started の append の拒否で Terminal を置かないこと。
  - resolver・`ModuleSource` の中の panic の triple（audit-link-panic-triple）。
  - scheduler の handle の経路の link（sink を持たない）。
- **観測される変化**: (1) 失敗の原因が sink 側でない link（§11 の予算の超過など。例: `max_events` の小さい Engine）は、今は Started（と ack 済みの event）だけが sink に届くが、変更後はその後に `Terminal(AuditFailure)` が 1 件届く。戻り値は同じ。CLI は `SyncAuditSink` が envelope を捨てるので、出力・終了コードは変わらない。(2) sink が `Ack` 以外を返した link・sink が panic した link は、sink の submit の回数・ack された envelope・戻り値が今と同じで、journal に `Terminal(AuditFailure)` が置かれる（journal は外から観測できない）。(3) 成功・失敗が監査の外で決まる link（`finish` が呼ばれる link）は変わらない。公開型・戻り値が変わらないので、[組み込みAPI仕様](embedding-api.md) §13.1 の行には当たらない（(1) は sink へ届く envelope が §8 規則10 の形に増えるだけで、受理条件・戻り値を変えない）。
- **既存テストへの影響**: 上の事実のテストはどれも期待値を変えない（Q1=A）。`air_at_03_audit_failures`・`aid_at_04_audit_failures_on_denial`・`lsp_at_02_started_and_triple_submit_panic` は sink が `Ack` 以外を返した stream なので submit の回数と `snapshot` が変わらず、`lsp_at_01_terminal_submit_panic`・`lsp_at_04_ordinary_paths_unchanged`・`panic_after_started_closes_with_internal_failure_terminal` は閉じる処理の条件に当たらない。`air_at_05_c_audit_failed_exits_70_and_ends_repl_session` は sink の envelope を数えない。Q1 で B を選ぶと `air_at_03_audit_failures` の (b)（`snapshot().len()` が 6 から 7）と `aid_at_04_audit_failures_on_denial`（`submits()` が 2 から 3、`snapshot().len()` が 1 から 2）の期待値が変わる。
- **受入基準**:
  - **LFT-AT-01（sink 側でない失敗は Terminal を送る、tree と VM）**: `max_events` を、Started は入るが triple の reserve（`can_reserve_host_call`）が通らない値にした `InMemoryAuditSink` の Engine で import を 1 つ含む script を link すると、`Err(LinkError::AuditFailed { failure: BudgetExceeded })` を返し、sink の `operation_id` の stream は Started（sequence 0）と `Terminal { outcome: AuditFailure, error: None, import_graph_hash: None, .. }`（sequence 1、`usage` は同じ link の台帳の値で、`link_inner` の root source と root の AST node の課金（`src/embedding.rs:1411-1419`）を含む）の 2 件で、Terminal は 1 件だけ。tree と VM で envelope の列（Started の `backend` を除く）が一致する。(b) 同じ link で、閉じる Terminal の submit（2 回目の submit）で panic する sink を使うと、`Engine::link` は外側の `std::panic::catch_unwind` の中で `Ok(Err(LinkError::InternalFailure { fault_id, .. }))`（`fault_id != 0`）を返し、`AuditFailed` にならない。sink の submit は Started と閉じる Terminal の 2 回で終わる（Terminal を再送・再生成しない）。確かめ方: `tests/audit_link_resolver.rs`（`PlanSink` の `Reply::Panic`）。
  - **LFT-AT-02（sink が `Ack` 以外を返した stream は journal に Terminal を置き、sink へ送らない）**: `src/embedding.rs` の `#[cfg(test)]` で、2 つの import の link の 7 回目の submit（2 組目の `HostCallFinished`）を (a) `Failed`、(b) 不正 ack（`through_sequence` がずれた `Ack`）、(c) `Pending`、(d) panic にする sink で link すると、戻り値は (a)〜(c) が `AuditFailed { failure: Sink }`、(d) が `InternalFailure` で、journal は `is_terminated()` が真、journal の Terminal の outcome は `AuditFailure`、sink の submit は 7 回（Terminal を送らない）。拒否の link（resolver 未 grant）の拒否の triple の 1 つ目の submit が `Failed` の場合も、journal に `Terminal(AuditFailure)` があり、submit は 2 回。tree と VM で一致する。
  - **LFT-AT-03（Terminal は 1 件だけ）**: `src/embedding.rs` の `#[cfg(test)]` で、(a) Terminal の submit が `Failed` の link（`finish` が append 済み）の journal の Terminal の outcome は `Completed` のままで、閉じる処理が 2 件目を append しない。(b) Started の submit が `Failed` の link の journal の Terminal は `ensure_started` の 1 件（`AuditFailure`）で、submit は 2 回のまま。(c) resolver が panic する link の journal の Terminal は `finish` の `InternalFailure` の 1 件。
  - **LFT-AT-04（既存の期待値を変えない）**: `tests/audit_link_resolver.rs` の AIR-AT-01〜04・AID-AT-01〜04・LSP-AT-01〜04・`panic_after_started_closes_with_internal_failure_terminal`、`src/main.rs` の AIR-AT-05・AID-AT-05、`tests/audit_reentrancy.rs` が無改変で通る。
  - **LFT-AT-05（tree と VM の差分）**: LFT-AT-01 の link と LFT-AT-02 の (a) の link を、同じ入力で tree と VM の Engine に流し、戻り値・sink の submit の回数・ack された envelope の列（Started の `backend` を除く）・journal の Terminal の outcome が一致することを 1 つのテストで確かめる（[開発ループ手順書](loop-runbook.md) §14.1 の差分テストへの追加）。確かめ方: `src/embedding.rs` の `#[cfg(test)]`（journal の Terminal の outcome は `#[cfg(test)]` の field と crate 内の関数からしか読めず、`tests/` の integration test からは読めないため）。比べ方は、`tests/audit_link_resolver.rs` の既存の tree と VM の比較（同じ入力を 2 つの backend に流し、Started の `backend` を揃えて列を比べる）と同じ形にする。link は `Engine::link` 1 つを通るので、`tests/vm_parity.rs` の matrix には置かない。
- **想定の変更規模**: `src/` 約 40〜90 行（`src/embedding.rs` の `Engine::link` の分割と閉じる処理 約 25〜50 行、`LinkAudit` の印と `submit` の腕 約 5〜15 行、`#[cfg(test)]` の field とその書き込み 約 10〜25 行）。テスト 約 200〜350 行（`tests/audit_link_resolver.rs`、`src/embedding.rs` の `#[cfg(test)]`）。触る仕組みは link の監査の失敗の経路 1 つ。tree と VM は同じ `Engine::link` を通るので、[開発ループ手順書](loop-runbook.md) §14.1 の tree と VM の規則は LFT-AT-05 で満たす。受入基準 5。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B5（audit sink。link の stream の失敗の後に sink を呼ぶかどうか）。§10 の TM-011（event を drop し host call を監査から隠す。対策は start/terminal 必須と sink failure policy）が直す対象で、LFT-AT-01〜03 で Started のある link の stream が journal 上に Terminal をちょうど 1 件持つことを確かめる。TM-014・TM-015（host の callback の panic）は fix-link-audit-terminal-sink-panic の LSP-AT-01〜03 のままで、本スライスは panic の後に sink を呼ばないこと（LFT-AT-02 (d)）だけを確かめる。新しい TM-ID は足さない。
- **決定記録（判断役が選択（PR #809）Q1=A・Q2=A・Q3=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/809#issuecomment-7882690520 、決定 https://github.com/kamonabe1927/Tsumugi/pull/809#issuecomment-7882709866 。
  - **Q1（Started の ack の後の失敗で journal に append した `Terminal(AuditFailure)` を sink へ送るか）= A**: 判断役が選択（PR #809）。失敗の原因が sink 側でない（journal の拒否・§11 の予算の超過・`fit_terminal_envelope` の失敗）ときだけ sink へ 1 回送り、sink が一度でも `Ack` 以外を返した stream では送らない（実装範囲の「sink へ送るか」）。理由: (1) 原則 7 と §8 規則10。どの失敗でも journal に Terminal が 1 件置かれ、健全な sink には終わり方が届く。§10.1 が求めるのは emergency slot へ append してから `AuditFailed` を返すことで、失敗した sink への配送までは求めていない（規則10 は「sink delivery 成否にかかわらず」）。(2) 原則 6・優先順位の表「構造化された停止・失敗 > best-effort での実行継続」。ack されなかった envelope の後ろの sequence を同じ sink へ送ると、sink から見て gap のある列になる（§10 の「ackは連続sequenceだけを認め」）。壊れた sink を呼ばずに fail-closed で止める方が、link の stream の今の規則（`Pending`・panic の後は submit しない〔PR #790 Q2=A〕、AID-AT-04 の「以後 submit しない」）と一貫する。(3) 原則 8・9。既存テストの期待値を変えずに済み、足すのは印 1 つ。設計で守ること: sink が `Ack` 以外を返した stream の Terminal は外から観測できず再送もできない（journal は envelope を持たない）ので、done PR で逸脱一覧にその差（§10.1 の「sinkが回復すればjournalを再送できる」との差）を残す（実装範囲の「done PR で行う逸脱一覧の更新」）。Started の ack の失敗の先例（`Failed`・不正 ack の後に 1 回送る）との違いも範囲外の項のとおり残す。採らなかった案: B（Started の先例と同じく `Failed`・不正 ack の後も 1 回送る）は形は揃うが、`Failed`・不正 ack を返した sink をもう一度呼ぶ best-effort の配送を link の stream に足し、PR #804 で固定した AID-AT-04 と AIR-AT-03 (b) の期待値を変える。届いたかどうかも戻り値に反映しない。C（どの場合も送らず journal にだけ置く）は、sink が健全でも終わり方が host の記録に残らず、原則 7 に反しうる。
  - **Q2（run の経路の audit-failed-terminal と土台を共有するか）= A**: 判断役が選択（PR #809）。link の stream だけを `LinkAudit` の 1 か所（`Engine::link` の `link_inner` の後）で直し、run の経路は audit-failed-terminal に残す（実装範囲の「閉じる点を 1 か所にする」、範囲外の 1 項目め）。理由: 原則 8、[開発ループ手順書](loop-runbook.md) §14.1（触る仕組みは 1 つ）。link は `LinkAudit` が独自の journal・submit を持ち（main `be78f5e` の `src/embedding.rs:2110-2332`）、run の Started の失敗は別のコード（`:3306-3337`）で、共有できるのは既にある `AuditJournal::append_terminal` だけである。run の経路の扱い（withheld・backpressure・B2-AT-05 と AVT-AT-08 の期待値）は PR #747 の Q2=A が audit-failed-terminal の設計で判断の候補にすると残したもので、ここで先に形を決めない。採らなかった案: B（共有の helper を `src/audit.rs` に置く）は、run の側の形が決まる前に helper の形を決め、使われない抽象を先に置く（原則 8）。C（audit-failed-terminal に統合）は、触る仕組みが 2 つになって §14.1 を超え、lineage を持つ 2 本をまとめ直すことになり、link の差も order 170 まで残る。
  - **Q3（閉じる `Terminal(AuditFailure)` の `usage`）= A**: 判断役が選択（PR #809）。link の台帳の `ledger.usage()`（実装範囲の「Terminal の形」、LFT-AT-01）。理由: 原則 7（資源消費を外から確かめられる）、§7.2 の Terminal の `usage`。Started の ack の後の失敗は root source・AST node の課金（`src/embedding.rs:1411-1419`）の後に起きるので、default を置くと「消費 0」と読める記録になる。`finish` の Terminal も同じ `ledger.usage()` を受け取り（`:1344`）、同じ stream の Terminal の形が揃う（原則 5・8）。採らなかった案: B（`BudgetUsage::default()`。Started の ack の失敗の先例 `:2199-2229` と同じ）は先例と揃うが、Started の後に課金した分が Terminal に出ず、A より記録が薄くなる理由が先例との一致だけである。

#### audit-host-function-metadata 実装スライス（登録 host function の host-call triple に descriptor の redaction metadata による引数・結果ごとの畳みを載せ、その量を 1 か所で縛る）

> 状態: **実装済み**（実装 PR は `docs/slices.toml` の `impl_pr`。本小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。[Capability Model仕様](capability-model.md) の逸脱一覧の §11.3 の行（登録 host function の監査が descriptor の redaction metadata を使わない）と、本書の逸脱一覧の §9.1 の行（登録 host function の triple の `arguments` が引数ごとの `Sequence` でなく 1 つの `Omitted`）を、下の「量の上限」で残る分を除いて解消する。audit-host-function-scope の前提の見直し（needs-design issue #806 の判断 Q23=A。判断役が選択）で後続へ移した範囲で、`lineage = "audit-host-function-scope"`。audit-host-function-scope の小節の判断 Q2・Q3・Q17・Q18・Q21 はこのスライスの設計の材料で、そのままは当てない（当てるかは下の Q27）。判断の候補 Q25〜Q28 を設計 PR に出し（番号は本書の小節で使った Q1〜Q24 と重ならないように 25 から）、判断役が Q25〜Q28 = A を選択（PR #812）。レビューの指摘 2 から出した Q29 は判断役が Q29 = A を選択（PR #812）。PR #812 は審査の疑い（原則 1・3・9。関数本体の中では audit drain queue の byte 上限が効かず、metadata の byte が `max_host_calls` に比例して伸びうること。「累計は `AuditBudget` で有界」の記述が逸脱一覧 B-2 の行と食い違うこと。https://github.com/kamonabe1927/Tsumugi/pull/812#issuecomment-7893337612 ）で閉じ、needs-design issue #814 で判断役が Q30 = A・Q31 = A を選択した。設計し直しの PR #815 でその形を足した。下の実装範囲・受入基準はその形で書いた。選んだ内容と理由は下の「判断の記録」に書く。

設計時点（main `0550025`）の事実（探し方: `src/builtin_core.rs` を `registered_host_call`・`RegisteredHostCall`・`registered_value_omitted` で、`src/eval.rs` を `registered_host_call`・`host_call_units`・`charge_host_call_arguments`・`charge_host_call_result`・`close_open_host_call`・`emit_registered_deny`・`resumed_host_call` で、`src/host_function.rs` を `fn redact`・`fn value_type_name`・`fn value_units`・`fn validate`・`fn argument_policy` で、`src/audit.rs` を `NORMAL_EVENT_MAX_BYTES`・`shrink_event_to_fit` と `cbor_audit_field_value_and_scalar_variants` で検索して読んだ。テストは `tests/` と `src/` を `ahf_at_0` で検索した）:

- 組み立て: 登録 host function の triple は `registered_host_call_head`（`src/builtin_core.rs:2130-2178`）・`registered_host_call_finished`（`:2184-2219`）・`registered_host_call_triple`（`:2222-2232`）の 3 つで組む。request の `arguments`・`body` と response の `body` は `registered_value_omitted`（`:2117-2122`）の `Omitted { class: Body, original_bytes: 0 }` で、入力の `RegisteredHostCall`（`:2090-2098`）は `name`・`granted`・`request_bytes` だけを持ち、引数の値・数・型名・value unit 数を持たない。`RegisteredHostCallEnd`（`:2101-2111`）も結果の値を持たない。
- 呼び出し元: 同期は `apply_host_call`（`src/eval.rs:4709-4766`）。順序は `HostCallAttempt` → `charge_host_call_arguments`（`:4768-4800`）→ `authorize_host_call`（capability → arity）→ `charge_host_cost` → `alloc_host_call_operation_id` → `registered_host_call`（`:1884-1894`。`request_bytes` だけを slot から読む）→ callback → `settle_registered_result`（`:1917-`）→ triple。cooperative は `start_cooperative_call`（`:4988-`。`Ready` は `start` の後に head を組み、`finish_cooperative_result`〔`:5121-`〕が `HostCallFinished` を積む。`Pending` は head を積んで yield し、resume の `finish_cooperative_result` が `HostCallFinished` を積む）。未 grant は `emit_registered_deny`（`:1897-1910`。名前と行だけを受け取る）が Deny の triple を積む。resume で受け取った結果を script へ写す前に終わった呼び出しは `close_open_host_call`（`:1864-1880`）が `resumed_host_call`（`:701`。`(call_id, Result<Value, AdapterError>)`）の結果から `Success` / `HostError` で閉じ、`response_bytes` は 0。
- value unit 数: `charge_host_call_arguments` は引数ごとに `measure_value_charged`（課金つきの走査）を呼び、`HostCallUnits`（`src/eval.rs:123-134`）の `argument_units`（引数ごと、左から右）・`argument_units_total`・`request_bytes` を slot `host_call_units`（`:704`）に丸ごと置き換えて入れる（`:4795`）。capability 判定より前なので、未 grant（Deny）の呼び出しも引数ごとの数が残る。結果は `charge_host_call_result`（`:4835-`）が同じ走査で `result_units`・`response_bytes` を slot に書く（`:4847-4850`。`max_result_bytes` の検査と課金の前）。`settle_registered_result` は `charge_host_call_result` が `Ok` を返した直後にその呼び出しの中で `response_bytes` を読む（audit-host-function-scope の Q21=A の読み方）。
- descriptor の metadata: `argument_audit` は空か、長さが arity の最大引数個数と等しく（`validate`、`src/host_function.rs:290-` の `:308`）、最大引数個数は 1024 以下（`:301`）。`argument_policy`（`:323-328`）は範囲外の index を `Omit` にする。`redact`（`:142-154`）・`value_type_name`（`:156-170`。1 段の `match` で値をたどらない。9 種の固定の名前で、最長は `"function"` の 8 byte）・`value_units`（`:173-`。値全体を再帰でたどる）は実行の経路から呼ばれない（呼び出し元は `src/host_function.rs` の中とテストだけ）。
- 引数の数: 未 grant の呼び出しは arity の検査より前に Deny の triple を積む（capability → arity の順。[Capability Model仕様](capability-model.md) の逸脱一覧の D-107 の行）ので、Deny の引数の数は descriptor の arity の上限で抑えられない。`tests/audit_hostcall.rs` の `ahf_at_02_many_arguments_deny_stays_small` が引数 20000 個の未 grant の呼び出しで `Completed` を確かめている。
- event の大きさ: §7.2 の通常 event の上限は `NORMAL_EVENT_MAX_BYTES`（60 KiB、`src/audit.rs:1470`）。`shrink_event_to_fit`（`:1532-`）は class ごとに縮めるが `Public` の field は縮めない（`omit_class_in_field`、`:1479-`）。§9.2 の encoding で、`AuditField::Revealed` は `[0, [class], value, original_bytes]`、`Omitted` は `[2, [class], original_bytes]`（`Omitted { Body, 0 }` は 5 byte）、`AuditValue::Object` は `[2, [[key, field]...]]`（`src/audit.rs` の単体テスト `cbor_audit_field_value_and_scalar_variants`）。これから、`{type, length}` の要素 1 つは、整数をすべて最大（9 byte）にしても 84 byte 以下である（型名 8 byte、`length` を `Int` で 9 byte、内外の `original_bytes` を 9 byte で数えた）。要素 1024 個では約 86 KB で 60 KiB を超えるので、descriptor の arity の上限（1024）だけでは 1 event を通常の上限に収められない。
- 既存テストの期待値: 登録 host function の triple の payload を比べるテストのうち、本スライスで期待値が変わるのは、`tests/audit_hostcall.rs` の `ahf_at_03_fixed_shape_regardless_of_descriptor_metadata`（`Omit`・`TypeOnly`・`LengthOnly` の登録でも固定の形を期待する）、`src/builtin_core.rs` の単体テスト `ahf_at_03_triple_payload_is_fixed_shape`（`:4858-`）と `ahf_at_02_registered_events_fit_normal_event_max_bytes`（`:4965-`。組み立ての入力に引数が無い前提で 1024 byte 以下を確かめる）、`tests/audit_redaction.rs` の `ahf_at_03_registered_values_never_revealed_by_allow_list`（`TypeOnly`・`LengthOnly` の引数と `LengthOnly` の結果でも `arguments`・response の `body` が `Omitted` であることを確かめる。fake secret の本文が出ないことの確かめは変わらない）、`tests/sync_run_host_call.rs` の `ahf_at_04_reevaluated_sync_call_does_not_leak_into_unconsumed_result`（`result_audit` が `LengthOnly` の `c` の未消費の結果の response `body` を `Omitted` と期待する。`response_bytes` 0 と、`g` の値が漏れないことの確かめは変わらない）の 5 つ（Q28）。`tests/audit_hostcall.rs` の `ahf_at_01_sync_allow_and_host_error_triples`・`ahf_at_02_deny_and_stops` は descriptor が全部 `Omit`（`argument_audit` 空・`result_audit` `Omit`）の登録か、`Err` と callback の後の停止の response だけを比べるので変わらない。`ahf_at_02_many_arguments_deny_stays_small` は引数 20000 個が下の上限を超えるので変わらない。`tests/sync_run_host_call.rs` の `ahf_at_05_fuel_independent_of_policy_and_sink` と `src/eval.rs` の `ahf_at_05_*` は値・fuel・budget を比べ、本スライスはそれらを変えないので変わらない。
- 関数本体の中の audit drain queue（Q30・Q31 の前提。設計し直しで `src/eval.rs` を `audit_queue_exceeded`・`push_audit_event` で検索して読んだ）: queue の byte 上限の判定は `run_driver` のトップレベル境界の `can_yield && self.audit_queue_exceeded() && !self.in_driver_call()`（`src/eval.rs:2149`。説明のコメントは `:2145-2148`）だけで、関数・callback の本体の中では判定しない。`push_audit_event`（`:1397-1413`）は 60 KiB への縮退（`shrink_to_fit`）と queue の計上（`audit_queue_admit`）だけで、byte では止めずに `self.audit_events` へ積む。本書の逸脱一覧の B-2 の行（`docs/determinism-and-audit.md:30`）は、関数本体の中で queue が上限を超えて溜まりうること、それを有界にするのは triple の件数（`max_host_calls`。既定 10,000、`src/budget.rs:436`）であることを書く。capability の error は script で catch できる。したがって 1 呼び出しの byte を増やすと、関数本体の中では「増分 × 件数」まで evaluator の buffer が伸びうる。
- execution の開始で evaluator の監査の状態を戻す点（Q30 の前提。`src/`・`tests/` を `next_host_operation_id`・`reset_budget(`・`rearm_budget_for_repl(` で検索した）: `next_host_operation_id` を 0 にするのは、構築（`Evaluator::with_budget` の中、`src/eval.rs:803`。`Evaluator::new` も `with_budget` を通る〔`:762-764`〕）、`reset_budget`（`:863-`。`:875`）、`rearm_budget_for_repl`（`:899-`。`:910`）の 3 か所だけである。facade の実行の開始は `install_execution_state`（`src/embedding.rs:4031-`。呼び出し元は `run_audited_driver` の `:3534` と `execute_program` の `:4011`）で、ここから `rearm_budget_for_repl`（`:4050`）を通る。`reset_budget` の呼び出し元は `src/engine.rs` の `mod tests`（`:2002`・`:2294`）、`src/eval.rs` のテスト（`:5461`）、`tests/` だけである。`src/vm.rs` の `next_host_operation_id` は VM の側の数で、VM は登録 host function の経路を持たない。
- 既存テストと execution ごとの上限（Q30）: 登録 host function の triple の payload を比べる既存テスト（`tests/` を `"arguments"`・`request_values(` で検索した。上の「既存テストの期待値」の 5 つと `ahf_at_01_*`・`ahf_at_02_*`）は、1 つの実行で登録 host function を数回（`ahf_at_02_deny_and_stops` の `max_host_calls = 5` の止まり方まで）しか呼ばず、引数も数個なので、下の上限（4096）に届かず期待値は Q30 で変わらない。`ahf_at_02_many_arguments_deny_stays_small` の引数 20000 個の呼び出しは `MAX_AUDITED_HOST_ARGUMENTS` を超える側で、残りを減らさない。
- VM は host function を build で拒否する（`ConfigError::HostFunctionsWithExperimentalBackend`）ので、登録 host function の triple の経路は tree だけにある（audit-host-function-scope の小節と同じ）。

- **実装範囲**（tree だけ。VM は経路が無い）:
  - 量の上限（Q25=A）: 引数ごとの要素の列を作るのは、呼び出しの引数の数が定数 `MAX_AUDITED_HOST_ARGUMENTS`（256。`src/builtin_core.rs` に 1 つ置く）以下のときだけにする。超えるときは request の `arguments` を今の 1 つの `Omitted { class: Body, original_bytes: 0 }` のままにする（要素の一部だけを出すことはしない。§9.1 の「Sequence の長さと argument index を保つ」を崩さないため）。判定は triple の組み立ての 1 か所（request 側の組み立て）で行い、Allow・Deny・cooperative の `Ready` / `Pending` のどの呼び出しも同じ関数を通す。最悪の大きさは、要素 256 個 × 84 byte と固定の field（64 byte までの登録名、固定の文字列、id と課金で決まる整数）で約 22 KiB になり、§7.2 の縮退に頼らずに 60 KiB に収まる。response の `body` は結果 1 つ分の要素だけなので上限は要らない。
  - execution ごとの要素の総数の上限（Q30=A。判断役が選択（issue #814））: 定数 `MAX_AUDITED_HOST_VALUE_ELEMENTS_PER_EXECUTION`（4096。`src/builtin_core.rs` に `MAX_AUDITED_HOST_ARGUMENTS` と並べて置く）を置き、evaluator に残りの数を 1 つ持つ。残りは、上の「execution の開始で evaluator の監査の状態を戻す点」の 3 か所（構築・`reset_budget`・`rearm_budget_for_repl`。今 `next_host_operation_id` を 0 にする点）で上限の値に戻す。呼び出しの要素の数は「引数の数 + 1（結果）」とし、Allow・Deny・cooperative の `Ready` / `Pending` のどれも同じに数える（Deny と、結果が `Err` などで `Omitted` になる呼び出しも結果の 1 を数える）。判定は上の「量の上限」と同じ request 側の組み立ての 1 か所で、次の順に行う。(1) 引数の数が `MAX_AUDITED_HOST_ARGUMENTS` を超えれば固定の形にし、残りは減らさない。(2) 呼び出しの要素の数が残りを超えれば、引数も結果も固定の形（request の `arguments` と response の `body` をそれぞれ 1 つの `Omitted { class: Body, original_bytes: 0 }`）にし、残りは減らさない。(3) どちらでもなければ残りから要素の数を引き、要素の列にする。(2) の呼び出しの結果を固定の形にすることは request 側の判定の結果で決め、response 側で数え直さず、response の `body` の畳みのために descriptor を名前で引き直さない。結果の消費経路ごとに次のとおり運ぶ（main `0550025` の `src/` を `finish_cooperative_result(`・`settle_registered_result(`・`close_open_host_call(`・`registered_host_call_triple(`・`registered_host_call_finished(` で検索して、結果の body を組む経路をすべて挙げた。PR #815 の 1 回目のレビューの指摘 1 と 2 回目のレビューの指摘 1）: 同期は `apply_host_call` の同じ呼び出しの中で、判定の結果（上限の後なら結果の policy「なし」）を `settle_registered_result`（`src/eval.rs:4753`）の後の triple の組み立て（`:4754`）に渡す。cooperative の `Ready` は同じ `start_cooperative_call` の中で、判定の結果を `finish_cooperative_result`（`:5056`）に渡す。`Pending` は判定の結果を `OpenHostCall` に持たせ、resume の後の通常の消費（`:3199`・`:4974`）と未消費の結果を閉じる点（`close_open_host_call`、`:1878`）の両方でそれを使う（下の「未消費の結果を閉じる点への policy の運び方」）。関数本体の中の `Pending`（`CooperativeAdapterYieldInSyncContext`、`:5059-5079`）と Deny（`emit_registered_deny`、`:1897-1910`）は response の `body` が今のとおり `Omitted` なので運ぶものが無い。残りの数は script の呼び出しの順と引数の数だけで決まり、値・error・出力・fuel・heap・budget のカウンタに触れず、課金もしない。sink の有無と監査を通すかどうか（`audit_emission_enabled`）で判定と数え方を変えない（判断役の注記 (3)）。
    - 最悪値: metadata が足す byte は、要素 4096 個 × 84 byte ≒ 336 KiB と、要素の列になる呼び出しごとの request の `arguments` の包み（`Revealed` の `Sequence` と固定の `Omitted` 5 byte の差。1 呼び出し約 20 byte 以下）で縛られる。包みを持つ呼び出しは 1 回で要素を 1 つ以上使うので 4096 回以下で、包みの分は約 80 KiB 以下になり、合わせて約 420 KiB 以下である（既定の `max_pending_bytes` 1 MiB より小さい）。response の `body` は要素そのもの（`{type}` か `{type, length}` の Object）なので要素の分に含めた。どれも `max_host_calls`・関数本体の中かどうか・grant の有無によらない定数である。84 byte・20 byte は encode して確かめた値ではなく、実際の大きさは AHM-AT-03 で確かめる（判断役の注記 (1)）。
    - 値 4096 の選び方（判断役の注記 (2)）: 1 呼び出しの最大の要素の数（256 + 1 = 257）より大きく、新しい execution の最初の呼び出しは引数の数が上限以下なら必ず要素の列になる。引数の少ない呼び出し（要素 2〜4 個）なら execution あたり 1000 回以上に metadata が載る。上の最悪値が既定の `max_pending_bytes` の半分より小さい。
  - Deny（Q26=A）: 未 grant の呼び出しも Allow と同じ規則で畳む。数は `charge_host_call_arguments` が capability 判定の前に残した、その呼び出しの `argument_units` を使う。引数の数が descriptor の arity と合わない Deny の呼び出し（上の「引数の数」の事実）も、上限以下なら要素の列にし、`argument_policy` の範囲外の index は `Omit` の要素にする。arity の誤りの呼び出し（grant 済み）は今のとおり triple を出さない。
  - 要素の畳み方（Q27=A。audit-host-function-scope の Q2=A・Q3=A・Q17=B・Q21=A の `LengthOnly` の部分を当てる）:
    - request の `arguments` は `Revealed { class: Public, value: Sequence(要素), original_bytes }`。要素は引数 index ごとに `argument_policy(index)` で決める: `Omit` → `Omitted { class: Body, original_bytes: 0 }`、`TypeOnly` → `Revealed { class: Public, value: Object { "type": 型名 }, original_bytes }`、`LengthOnly` → `Revealed { class: Public, value: Object { "type": 型名, "length": value unit 数 }, original_bytes }`。型名は `value_type_name` の文字列（`Utf8`）、value unit 数は `Int`（`argument_units` の値）。value unit 数は node ごとの 1 と Str・Dict の key の byte 長を u64 の checked で足した値（1 引数の中の合計は `measure_value_charged` の `src/host_function.rs:245-248`）で、同じ Str（`Rc<TrackedStr>`）を指す要素は指すたびに byte 長が足されるので、1 つの Str の長さが `isize::MAX` 以下でも合計は `i64::MAX` を超えうる。`i64::try_from` に失敗した数は「数が無い値」として扱い、`LengthOnly` でも `{type}`（`TypeOnly` と同じ形・同じ `original_bytes`）にする（Q29=A。判断役が選択（PR #812））。結果の length（`result_units`）にも同じ規則を当てる。内側の field は `Revealed { class: Public, .., original_bytes: その scalar の §9.2 encode 長 }`。
    - `original_bytes`（Q3=A）: 要素は descriptor が開示を許した subtree（`{type}` か `{type, length}` の Object）の §9.2 encode 長、`Omit` は 0。`arguments` 全体は要素をそのまま並べた `Sequence` の encode 長。
    - 本文は出さない（Q2=A）: §9.1 の allow-list（`reveal_body_fields`・`max_revealed_body_bytes`）でも値の本文は `Revealed` にしない。request の `body` は今のとおり `Omitted { class: Body, original_bytes: 0 }`。
    - response の `body`: 結果が `Ok` で `charge_host_call_result` が `Ok` を返した呼び出しは、`result_audit` で同じ形に畳む（`LengthOnly` の length は、その呼び出しの中で `charge_host_call_result` の直後に読んだ `result_units`。Q21=A の読み方）。`Err`・callback の後で止まった呼び出し（Q13=A）・Deny・`Detached` は今のとおり `Omitted { class: Body, original_bytes: 0 }`。
    - 数が無い値（Q17=B）: resume で受け取ったが script へ写す前に終わった結果（`close_open_host_call` の `Success`）は `finish_cooperative_result` の走査を通っていないので、`LengthOnly` でも `{type}`（`TypeOnly` と同じ形・同じ `original_bytes`）にする。型名は `resumed_host_call` の値から `value_type_name` で求め、slot は読まない。`track_result` の heap で止まった呼び出しなど、`charge_host_call_result` が `Ok` を返した後で止まった呼び出しは Q13=A のとおり `HostError` で `body` は `Omitted`。
  - 数の読み方: 引数の `argument_units` は、その呼び出しの `charge_host_call_arguments` が成功した直後（今 `request_bytes` を読む `registered_host_call` の点）に、request 側の要約へ写す（Vec の copy。要素の数は上限以下のときだけ写し、超えるときは写さない）。後から slot を読まない。型名は同じ点で引数の値から `value_type_name` で求める。値をたどる処理（`redact`・`value_units`）は呼ばない。
  - 組み立ての入力: `RegisteredHostCall` に、上限以下のときの引数ごとの (policy, 型名, value unit 数) の列を足す（上限を超えるときは「列なし」）。`RegisteredHostCallEnd::Success` に結果の畳みの入力（policy, 型名, value unit 数 または「数なし」）を足す。`emit_registered_deny` は引数の値を受け取る。組み立て関数は値（`Value`）を受け取らない。
  - 未消費の結果を閉じる点への policy の運び方（判断役の注記、PR #812）: `OpenHostCall`（`src/eval.rs`）が今持つのは `operation_id` だけなので、`close_open_host_call` で未消費の結果を `{type}` で閉じるには、その呼び出しの `result_audit` を、`Pending` で head を積む点（`start_cooperative_call`）から閉じる点まで運ぶ（`OpenHostCall` に持たせるなど）。閉じる点で slot（`host_call_units`）や値の走査から求めない。型名は `resumed_host_call` の値から `value_type_name` で求める。resume の後の通常の消費（`resumed_host_call.take()` から `finish_cooperative_result` へ入る点。main `0550025` の `src/eval.rs:3197-3199`・`:4973-4974`）も同じく、`OpenHostCall` に運んだ結果の policy（execution ごとの要素の総数の上限〔Q30=A〕の (2) に当たった呼び出しなら「なし」）を使い、response の `body` の畳みのために descriptor を名前で引き直さない（`finish_cooperative_result` は `max_result_bytes` のために descriptor を名前で引き〔`:5136-5139`〕、その前に `open_host_call` を外す〔`:5134`〕ので、運んだ policy は外す前に読む）。`Pending` は関数本体の中では内部失敗になる（`CooperativeAdapterYieldInSyncContext`）ので、この経路はトップレベルでだけ起きる（PR #815 のレビューの指摘 1）。
- **範囲外**:
  - 引数の数が `MAX_AUDITED_HOST_ARGUMENTS` を超える呼び出しの引数の metadata（今の 1 つの `Omitted` のまま。done PR で逸脱一覧の §11.3・§9.1 の行をこの分だけに狭めて残す）。
  - execution ごとの要素の総数の上限（Q30=A）を超えた後の呼び出しの引数・結果の metadata（今の 1 つの `Omitted` のまま。done PR で逸脱一覧の §11.3・§9.1 の行をこの分も含めて狭めて残す）。
  - 逸脱一覧の B-2 の行（関数・callback の本体の中で queue の byte 上限が効かないこと）そのもの。本スライスは直さず、metadata が足す byte を Q30=A の定数で縛るだけにする。B-2 の行の記述も変えない（固定の形の triple が件数で有界なのは今のまま）。
  - arity の検査の位置と capability との順（D-107。直すスライスの判断。本スライスは順を変えない）。
  - 監査の値の serialize の fuel（audit-host-function-scope の Q19=A の延期先のまま。本スライスで足す組み立ては要素が上限以下の定数の仕事で、値をたどらない）。
  - VM（host function を build で拒否する間は経路が無い）。scheduler の handle の経路（engine-poll）の emission。
  - fs・context builtin・import resolver の triple（§9.1 のとおりで変えない）。
  - redaction policy の規則（§9.1 の class・mode・`fold_audit_field`・`fold_body_field`）と descriptor の公開の型（`AuditValuePolicy`・`HostFunctionDescriptor`・`AuditValue`）。どちらも変えない。
- **観測される変化**:
  - 監査付きの実行で、登録 host function の triple の request の `arguments`（引数の数が上限以下のとき）と、`Ok` の結果の response の `body` が、descriptor の宣言どおりの型名・value unit 数を持つ。宣言が全部 `Omit` の登録では、`arguments` が `Omitted` 要素の `Sequence` になる（今は 1 つの `Omitted`）。
  - script の値・error・出力・fuel・heap・budget のカウンタは変わらない（数は前提の課金つきの走査の値を使い、監査のために値をたどらない）。
  - 公開 API は変えない。
  - 監査付きの実行で 1 呼び出しが journal と audit drain queue に使う byte が増える（PR #812 のレビューの指摘 1）。今の triple は 1 event 1 KiB 以下の固定の形（`src/builtin_core.rs` の単体テスト `ahf_at_02_registered_events_fit_normal_event_max_bytes`）だが、本スライスの後は引数が上限の 256 個の呼び出しの `HostCallStarted` が約 21 KiB になり、未 grant の呼び出しでも同じ大きさになる。実行ごとの累計の縛り方は、呼び出しの場所で分かれる（Q31=A。判断役が選択（issue #814））。トップレベルの境界では、実行ごとの journal の上限 `AuditBudget::default()` の `max_encoded_bytes` 16 MiB（`src/audit.rs:1366`）に届けば §11 の予算超過で `AuditFailed`（fail-closed。Terminal を append しないことは逸脱一覧の D-170 の行のまま）になり、queue の `max_pending_bytes` 1 MiB（`:1367`）を超えれば backpressure になる。関数・callback の本体の中では queue の byte 上限が効かず（逸脱一覧の B-2 の行、`src/eval.rs:2145-2152`）、`push_audit_event`（`:1397-1413`）は byte で止めずに積むので、triple は B-2 の行のとおり件数（`max_host_calls`）で有界で、本スライスで metadata が足す byte は execution ごとの要素の総数の上限（Q30=A）で約 420 KiB 以下の定数に縛られる。base より伸びる分は script の決める呼び出しの回数に比例しない。上限の定数（`AuditBudget`・`max_host_calls`）と閉じ方は変えない。
- **受入基準**:
  - **AHM-AT-01（Allow の引数と結果の畳み）**: grant 済みの同期と cooperative の `Ready` / `Pending` の呼び出しで、`argument_audit` が `[Omit, TypeOnly, LengthOnly]`・`result_audit` が `LengthOnly` の登録に、Str・Int・入れ子の List を渡す監査付きの実行の triple が、要素の形（`Omitted` / `{type}` / `{type, length}`）・`length` が value unit 数（`HostCallUnits` の値と同じ）・要素と `arguments` の `original_bytes` が開示した subtree の encode 長であること、response の `body` が `{type, length}` であることを確かめる。`Err` の結果と callback の後で `max_result_bytes` で止まった呼び出しの response の `body` は `Omitted { class: Body, original_bytes: 0 }` のままであること。
  - **AHM-AT-02（Deny と数が無い値）**: 未 grant の同期・cooperative の呼び出し（引数の数が arity と合う場合と合わない場合）で、Deny の triple の `arguments` が同じ規則の要素の列（範囲外の index は `Omitted`）で、`length` がその呼び出しの value unit 数であること。resume で受け取ったが script へ写す前に終わった `LengthOnly` の結果は `{type}`（`TypeOnly` の登録と同じ形・同じ `original_bytes`）で `response_bytes` 0 であり、`let x = g() + c()` の再評価で `g` の数・byte が `c` の `HostCallFinished` に出ないこと（`ahf_at_04_reevaluated_sync_call_does_not_leak_into_unconsumed_result` の期待値を `{type}` に変える）。
  - **AHM-AT-03（量の上限）**: 引数が `MAX_AUDITED_HOST_ARGUMENTS` 個の呼び出しは要素の列、1 個多い呼び出しは 1 つの `Omitted { class: Body, original_bytes: 0 }` になること（Allow と Deny の両方）。組み立て関数の単体テストで、`LengthOnly` の value unit 数が `i64::MAX` ちょうどなら `{type, length}`、`i64::MAX + 1` なら `{type}`（`TypeOnly` と同じ形・同じ `original_bytes`）になることを、引数と結果の両方で確かめる（Q29=A）。組み立て関数の単体テストで、上限個の `LengthOnly` 要素（型名 `"function"`、`length` は `i64::MAX`）、64 byte の登録名、id と `request_bytes`・`response_bytes` を最大にした 3 event が、envelope の overhead を足して `NORMAL_EVENT_MAX_BYTES` 以下であり、§7.2 の縮退で `function` が縮まないこと。引数 20000 個の未 grant の呼び出しを含む実行が `Completed` のまま（既存の `ahf_at_02_many_arguments_deny_stays_small`）であること。execution ごとの上限（Q30=A・Q31=A）: `argument_audit` が 256 個の `LengthOnly` の登録の、引数 256 個の未 grant の呼び出しを関数本体の中の `while` で `try` / `catch` に包んで 40 回くり返し、続けて同じ関数本体の中で引数 1 個の未 grant の呼び出しを 1 回する監査付きの実行で、最初の 15 回（要素 257 × 15 = 3855）が要素の列、16 回目以降が 1 つの `Omitted { class: Body, original_bytes: 0 }`、最後の引数 1 個の呼び出し（要素 2、残り 241）が要素の列になること、sink に届いた event から数えた要素の総数（request の `arguments` の `Sequence` の長さと、要素の形の response の `body` の数の和）が `MAX_AUDITED_HOST_VALUE_ELEMENTS_PER_EXECUTION` 以下であること、実行が `Completed` であることを確かめる（「有界」を文だけにしない）。grant 済みの同期の呼び出しで上限を超えた後の呼び出しは、request の `arguments` と response の `body` の両方が `Omitted` であること。上限を超えた後の cooperative の `Ready` の呼び出し（`result_audit` が `LengthOnly` の登録で。PR #815 の 2 回目のレビューの指摘 1）も同じく両方が `Omitted` であること。上限を超えた後のトップレベルの cooperative の `Pending` の呼び出しも、resume の後の通常の消費で、request の `arguments` と response の `body` の両方が `Omitted` であること（`result_audit` が `LengthOnly` の登録で。PR #815 のレビューの指摘 1）。同じ `ExecutionContext` の 2 回目の実行の最初の呼び出しが要素の列に戻ること。組み立て関数の単体テストで、残りちょうどの要素の数の呼び出しは要素の列、残りより 1 つ多い呼び出しは固定の形で残りが減らないこと。上の 40 回くり返す実行の要素の分の encode 長の合計（要素の列・Object の `arguments`・`body` と固定の `Omitted` の差）を測り、「実装範囲」の最悪値の見積もり（要素 4096 個で約 420 KiB 以下）を超えないことを確かめる。
  - **AHM-AT-04（走査を足さない・fuel が policy と sink で変わらない）**: 同じ script・同じ結果で、descriptor を全部 `Omit`・全部 `TypeOnly`・全部 `LengthOnly` にした登録と、`run_audited`・記録を残さない sink の `Engine::run` の組で、値・fuel・budget のカウンタが一致すること（既存の `ahf_at_05_fuel_independent_of_policy_and_sink` に `TypeOnly` を足す）。実行の経路から `redact`・`value_units` を呼ばないこと（呼び出し元が `src/host_function.rs` の中とテストだけのままであることを、`src/` を `redact(`・`value_units(` で検索して小節の「設計時点の事実」と同じ結果になることで確かめる。done PR の本文に検索の結果を書く）。
  - **AHM-AT-05（本文を出さない）**: request / response の field をすべて allow-list に入れ `max_revealed_body_bytes` を十分にとった監査で、fake secret を `Omit`・`TypeOnly`・`LengthOnly` の引数と `LengthOnly` の結果に渡しても、sink に届いた envelope に fake secret の本文が無く、出るのは型名と value unit 数だけであること（`ahf_at_03_registered_values_never_revealed_by_allow_list` の `arguments`・response の `body` の期待値を要素の列と `{type, length}` に変え、本文の非露出の確かめは残す）。
- **tree と VM**: [開発ループ手順書](loop-runbook.md) §14.1 の「tree と VM を同じスライスに入れる」に対し、VM には登録 host function の経路が無い（build で拒否する）ので、tree だけで閉じる。§6.7 の差分テストに足すケースも無い（VM で同じ入力を流せない）。VM に host function を入れるスライスで、本スライスの畳みを VM に広げる（audit-host-function-scope の小節の範囲外の項と同じ）。
- **触る trust boundary と脅威**: B5（audit sink。情報流出境界）と B3（host function registry/callback）。TM-010（audit event への引数・result・secret の漏れ）は、出すのを descriptor の宣言（型と長さまで）の内側に限り、allow-list でも本文を出さないことで防ぎ、受入は AHM-AT-05 と既存の TM-AT-10（metadata 部分と Phase 6）・CAP-AT-22。TM-011（host call を監査から隠す）は、script が引数の数で 1 event を 60 KiB より大きくして監査を `EventTooLarge` で落とす経路（issue #806）を、量の上限で作らないことで防ぎ、受入は AHM-AT-03。1 呼び出しの event は上限で縛られる。引数の多い呼び出しを繰り返したときの実行ごとの累計は、トップレベルの境界では `AuditBudget`（`max_encoded_bytes`・`max_pending_bytes`。host が決める）で有界で、超えたら §11 の予算超過で fail-closed（`AuditFailed`）か backpressure になる。関数・callback の本体の中では queue の byte 上限が効かない（逸脱一覧の B-2 の行）ので、triple は件数（`max_host_calls`）で有界で、metadata が足す byte は execution ごとの要素の総数の上限（Q30=A）で定数に縛られる（「観測される変化」の最後の項。PR #812 のレビューの指摘 1、Q31=A）。受入は AHM-AT-03。TM-005（fuel の charge point）は、監査のために値をたどる処理を足さず、走査は前提の課金つきの 1 か所のままにすることで悪化させず、受入は AHM-AT-04。B2（capability dispatcher）は認可の判定と順序を変えないので既存の CAP-AT-19・CAP-AT-21 のまま。
- **審査の疑いの経路を作らないこと**（audit-host-function-scope の 3 件）: #773（未課金の値の走査）は、`redact`・`value_units` を呼ばず、型名を 1 段の `match` で求めることで作らない（AHM-AT-04）。#802（再評価で入れ替わる slot の読み出し）は、引数の数をその呼び出しの `charge_host_call_arguments` の直後に写し、結果の数を `charge_host_call_result` の直後にその呼び出しの中で読み、未消費の結果は数が無い値にすることで作らない（AHM-AT-02）。#806（引数の数で 1 event が 60 KiB を超える）は、要素の列を上限以下の呼び出しに限ることで作らない（AHM-AT-03）。本スライスの設計 PR #812 の審査の疑い（#814。関数本体の中で metadata の byte が件数に比例して伸びる）は、execution ごとの要素の総数の上限で作らない（AHM-AT-03）。
- **done PR で行う逸脱一覧の更新**: [Capability Model仕様](capability-model.md) の逸脱一覧の §11.3 の行と本書の逸脱一覧の §9.1 の行を、「引数の数が `MAX_AUDITED_HOST_ARGUMENTS` を超える呼び出しの `arguments` と、execution ごとの要素の総数の上限（`MAX_AUDITED_HOST_VALUE_ELEMENTS_PER_EXECUTION`）を超えた後の呼び出しの `arguments`・response の `body` は 1 つの `Omitted`」の分だけに狭める（延期先は、上限を外せる形〔D-107 の順を直して arity の上限で縛れるようにするなど〕を決めるスライス。done PR の時点で `slices.toml` に該当が無ければ「未定」と書く）。
- **判断の記録**（設計 PR #812 に出した判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/812#issuecomment-7893119167 。決定 https://github.com/kamonabe1927/Tsumugi/pull/812#issuecomment-7893156770 ）:
  - **Q25（payload に入る引数の metadata の量を、どこで何によって縛るか）= A**: 判断役が選択（PR #812）。triple の request 側の組み立ての 1 か所で、引数の数が定数 `MAX_AUDITED_HOST_ARGUMENTS`（256）以下の呼び出しだけを引数ごとの要素の列にし、超えれば今の 1 つの `Omitted { class: Body, original_bytes: 0 }` のままにする（実装範囲の「量の上限」）。理由: 量を縛る点が 1 か所・定数 1 つ・判定 1 つで、Allow・Deny・cooperative のどれも同じ関数を通り、1 event の大きさが script の決める引数の数によらず有界になる。§7.2 の縮退（`Public` は縮まない）に頼らずに 60 KiB に収まるので、#806 の `EventTooLarge` の経路を作らない（原則 3・7、優先順位の表「制御可能な最悪時負荷」、issue #806 の Q23=A）。超える呼び出しは宣言より狭い側に倒れ、呼び出しそのもの（function・decision・outcome・byte）は残る。要素の一部だけを出さないので §9.1 の「Sequence の長さと argument index を保つ」も崩れない。超える分は逸脱一覧に狭めて残す（原則 9）。新しい class の読み方や 2 つ目の上限が要らない（原則 8）。判断役の注記: 要素 1 つ 84 byte という見積もり（「設計時点の事実」の「event の大きさ」）は encode して確かめたものではない（256 個なら 1 要素が 200 byte を超えない限り 60 KiB に収まる）。実際の最大は AHM-AT-03 の単体テストで確かめる。採らなかった案: B（arity の上限 1024 で縛る）は 60 KiB を超え、上限を足さない形は原則 7 に反しうる。収めるには要素の形を §9.1 から縮める決め事か 2 つ目の上限が要り、Deny は arity で抑えられないので Deny 専用の規則も増える（原則 8）。C（§7.2 の縮退に任せる）は Body class だと既定の policy（`body_mode = Omit`）で畳まれ metadata が出ず、§11.3 を既定で満たさない。Q2=A とも読み方がぶつかり、縮退の前に引数の数だけの列を組み立てる量を script が決める（原則 3）。D（先に D-107 を直す）は言語の挙動を変えるスライスが前に要り、それでも 1024 個の大きさの問題は残る。
  - **Q26（未 grant の呼び出しの引数を metadata で畳むか）= A**: 判断役が選択（PR #812）。Allow と同じ規則で畳む。数は capability 判定の前に `charge_host_call_arguments` がその呼び出しに残した `argument_units` を使い、arity と合わない Deny は `argument_policy` の範囲外の index を `Omit` の要素にする（実装範囲の「Deny」）。理由: §11.3 は decision で区別せず、Deny の呼び出しが渡そうとしたものの型・大きさが host の宣言の内側で残る（原則 7）。数は払い済みの課金の値で走査を足さない（原則 3）。規則が Allow と 1 つで、audit-host-function-scope の Q18=A と一貫する（原則 8）。範囲外の index は `Omit` なので宣言の無い位置の情報は出ず、量は Q25=A の上限で縛られる。採らなかった案: B（Deny は固定の `Omitted`）は反しないが、払い済みの数を Deny でだけ捨て、§11.3 の差が Deny の分だけ残り、Deny 専用の形が増える。
  - **Q27（要素の形と `original_bytes` に、audit-host-function-scope の Q2=A・Q3=A・Q17=B・Q21=A を当てるか）= A**: 判断役が選択（PR #812）。そのまま当てる（実装範囲の「要素の畳み方」）。理由: どれも §11.3 の宣言（`TypeOnly` は型だけ、`LengthOnly` は型と長さだけ、本文を記録する policy は無い）を上限にし、未課金の走査も、再評価で置き換わる slot の読み出しも足さない形で、#773・#802 の経路を作らない（原則 3・7）。「`LengthOnly` の記録 ⊇ `TypeOnly` の記録」が保たれ、数が無いときの形が 1 つのままで、新しい決め事を足さない（原則 8）。判断役の注記: `OpenHostCall` が今持つのは `operation_id` だけなので、未消費の結果を `{type}` で閉じるには結果の policy を閉じる点まで運ぶ必要があり、slot や値の走査から求めない（実装範囲の「未消費の結果を閉じる点への policy の運び方」に書いた）。採らなかった案: B（数が無い値の `LengthOnly` を `Omitted`）は、数の無い場合の形が 2 つになり、宣言が広い `LengthOnly` の方が `TypeOnly` より記録が減る逆転が起きる（原則 7・8）。
  - **Q28（固定の形を期待する既存テスト 5 つの期待値をどうするか）= A**: 判断役が選択（PR #812）。期待値を本スライスの形に変え、それぞれが確かめていた不変条件（固定の部分の field、60 KiB に収まること、本文の非露出、`g` の数・byte が `c` に漏れないこと、`response_bytes` 0）は残す。変更は AHM-AT-01..05 の確かめ方として実装 PR に含める（「設計時点の事実」の「既存テストの期待値」）。理由: 5 つは Q23=A で後続へ移した範囲を「まだ入れていない」形で固定したもので、本スライスがその範囲そのものである。変更が意図したものとして同じ PR に記録され、確かめる範囲は減らない（原則 9、優先順位の表「再現可能な検証」）。採らなかった案: B（全部 `Omit` の登録に書き換えて残す）は、全部 `Omit` でも `arguments` が `Omitted` 要素の `Sequence` になるので期待値は結局変わり、テストが増えるだけになる（原則 8）。
  - **Q29（`LengthOnly` の length〔value unit 数、u64〕が `AuditScalar::Int`〔i64〕に収まらないときの形）= A**: 判断役が選択（PR #812。PR #812 のレビュー https://github.com/kamonabe1927/Tsumugi/pull/812#issuecomment-7893235430 の指摘 2、判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/812#issuecomment-7893246118 、決定 https://github.com/kamonabe1927/Tsumugi/pull/812#issuecomment-7893265644 ）。`i64::try_from` に失敗した length は「数が無い値」として扱い、`LengthOnly` でも `{type}`（`TypeOnly` と同じ形・同じ `original_bytes`）にする（実装範囲の「要素の畳み方」、AHM-AT-03）。理由: (1) 監査に実際と違う値を残さない。出せない数は出さず型だけを残すので、記録は事実と食い違わず、開示は descriptor の宣言（[Capability Model仕様](capability-model.md) §11.3）より狭い側に倒れる（原則 7）。(2) 数が無いときの形は Q17=B・Q27=A の 1 つのままで、新しい形・決め事・公開の型の変更を足さない（原則 8）。(3) 境界（`i64::MAX` ちょうどと `i64::MAX + 1`）を組み立て関数の単体テストで再現して確かめられる（原則 9）。判断役の注記: 1 引数の中の合計は `src/host_function.rs:245-248`（`measure_value_charged`）で、`src/eval.rs:4785` は引数をまたぐ合計（`argument_units_total`）なので、理由の文は前者を指す。結果の length（`result_units`）にも同じ規則を当てる。採らなかった案: B（`i64::MAX` に飽和）は実際と違う長さが残り、飽和したかを読み手が見分けられない（原則 7 に反しうる）。C（`AuditScalar` に符号なしの variant を足す）は §9.1 の公開の型と §9.2 の encoding を変え、本スライスの範囲外に出る（原則 8）。
  - **Q30（関数本体の中で引数の多い呼び出しをくり返したときの、metadata による buffer の伸び〔PR #812 の審査の疑い 1〕をどう消すか）= A**: 判断役が選択（issue #814。判断の候補 https://github.com/kamonabe1927/Tsumugi/issues/814#issuecomment-7893364952 、決定 https://github.com/kamonabe1927/Tsumugi/issues/814#issuecomment-7893390946 ）。execution ごとの metadata の要素の総数に定数の上限を 1 つ置き、残りを超える呼び出しは引数も結果も固定の形にする（実装範囲の「execution ごとの要素の総数の上限」）。理由: 疑いは関数本体の中では queue の byte 上限が効かないので metadata の byte が `max_host_calls` に比例して伸びることで、A は metadata が足す byte を件数・関数本体の中かどうか・grant の有無によらない定数で縛るので、base より悪化する分が script の決める回数に結びつかなくなる（原則 1・3、優先順位の表「制御可能な最悪時負荷」）。超えた分は宣言より狭い側（今の main と同じ形）に倒れ、呼び出しそのもの（function・decision・outcome・byte）は残る（原則 7）。残りの数は script の呼び出しの順だけで決まり、値・error・fuel・budget のカウンタに触れないので AHM-AT-04 と両立する（原則 5）。判定は Q25=A と同じ request 側の組み立ての 1 か所に数を 1 つ足すだけで、issue #806 の Q23=A の「量を 1 か所で縛る」と同じ向き（原則 8）。判断役の注記: (1) 最悪値は要素の列の包みの分を含めて書き、実際の大きさは受入基準で確かめる（実装範囲の「最悪値」、AHM-AT-03）。(2) 4096 と、戻す点が構築・`reset_budget`・`rearm_budget_for_repl` の 3 か所だけで execution の開始の経路がほかに無いことは、設計し直しで main `0550025` を読み直して確かめた（「設計時点の事実」の「execution の開始で evaluator の監査の状態を戻す点」。判断の候補は 2 か所と書いていたが、構築の初期値を足して 3 か所とした）。(3) 残りの数は sink の有無で判定と数え方を変えない。採らなかった案: B（metadata の encode byte を既存のホストの予算に課金する）は予算の消費という観測できる挙動を変え、fuel・budget のカウンタが descriptor の policy で変わって AHM-AT-04 と食い違い、sink の有無で課金を変える形なら原則 5 に反しうる。C（先に B-2 を直すスライスを入れる）は関数本体の中で止まる点を増やす大きな前提のスライスが要り、実行の挙動が変わる。D（1 呼び出しの上限を小さくするだけ）と E（記述だけ直す）は `max_host_calls` に比例する悪化を残す（原則 1・3）。F（目標の取り下げ）はスライスの目標を変える大きな変更で、目標を保ったまま疑いを消す A がある。
  - **Q31（「累計は `AuditBudget` で有界」という記述〔PR #812 の審査の疑い 2〕をどう直し、どう確かめるか）= A**: 判断役が選択（issue #814。リンクは Q30 と同じ）。「観測される変化」の最後の項と TM-011 の欄を、トップレベル（`AuditBudget`）と関数・callback の本体の中（B-2 の行のとおり triple は件数で有界、metadata が足す byte は Q30=A の上限で有界）に書き分け、事実の項に `src/eval.rs:2145-2152`・`:1397-1413` と B-2 の行を引き、確かめを AHM-AT-03 に足す。理由: 疑い 2 は主張に事実と受入基準が無いことで、A は主張ごとに事実と、関数本体の中で引数 256 個の未 grant の呼び出しを `try` / `catch` でくり返す監査付きの実行の確かめを付ける（原則 9、優先順位の表「再現可能な検証」）。B-2 の行と違う保証を読み手に与えない。受入基準は 5 のまま手順書 §14.1 に収まる。判断役の注記: 要素の総数が上限以下であることを event から数えて確かめる（AHM-AT-03 に書いた）。AHM-AT-03 と、固定の形を期待する既存テスト（`ahf_at_02_many_arguments_deny_stays_small` など）の期待値が両立することは「設計時点の事実」の「既存テストと execution ごとの上限」で確かめた。採らなかった案: B（新しい受入基準 AHM-AT-06）は受入基準が 6 になり手順書 §14.1 の 5 以内を超える。確かめる中身は A と同じである。
- **想定の変更規模**: `src/` 約 140〜300 行（`src/builtin_core.rs` の組み立て関数と要素の畳み 約 70〜140 行、`src/eval.rs` の `registered_host_call`・`emit_registered_deny`・`settle_registered_result`・`close_open_host_call` と cooperative の 2 か所で数と型名を渡す 約 50〜120 行、execution ごとの要素の総数の残りの数と戻す 3 か所と判定 約 20〜40 行〔Q30=A〕）。テスト +200〜360 行（AHM-AT-01..05 と、期待値を変える既存テスト 5 つ）。触る仕組みは登録 host function の host-call triple の payload 1 つ（tree だけ）、受入基準 5。[開発ループ手順書](loop-runbook.md) §14.1 の目安に収まる。

#### audit-link-panic-triple 実装スライス（link の stream で resolver・`ModuleSource` の呼び出しが panic したとき、その `resolve` の host-call triple を閉じてから Terminal を出す）

> 状態: **未実装**（設計のみ。本小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。逸脱一覧の「Started の ack の後に resolver・`ModuleSource` の呼び出しの中で panic した link は `Terminal(InternalFailure)` だけを出し、panic したその `resolve` の host-call triple を出さない」の行を解消する。§8 規則3（import resolver を含む host request は lifecycle 3 event）を、facade の `Engine::link` の panic の経路に当てる。audit-import-resolver-scope の審査の引き継ぎ（設計 PR #777 の審査 https://github.com/kamonabe1927/Tsumugi/pull/777#issuecomment-7769562075 ）で足したスライスで、`lineage = "audit-import-resolver-scope"`。判断の候補 Q1〜Q4 を設計 PR #819 に出し、判断役が Q1=A・Q2=A・Q3=A・Q4=A を選択した（判断役が選択（PR #819）。下の「決定記録」）。下の実装範囲・受入基準はその形で書いてある。

設計時点（main `d6b9a29`）の事実（探し方: `src/embedding.rs` の `Engine::link` から `resolve_module_imports`・`impl LinkAudit` までを呼ばれる順に読んだ。link の中の panic を確かめる既存テストは `src/` と `tests/` を `panic!(`・`PanicInRead`・`panic: true` で grep した。加えて、下の「捕捉の位置」の変更だけを手元で当てて `cargo test --no-fail-fast` を全件流し、落ちるテストを数えた。変更は PR に含めない）:

- link の本体の panic を捕まえるのは `link_with_audit` の `catch_host_unwind`（`src/embedding.rs:1341-1349`）1 か所で、`link_inner` 全体を囲む。`resolve_module_imports` は、`ensure_started`（`:1643-1647`）→ `resolve_and_read`（`:1650-1658`）→ `summarize_import_resolve` と `emit_triple`（`:1660-1665`）→ `read?`（`:1666`）の順に進むので、`resolve_and_read` の中の panic は `emit_triple` を飛ばして外側の捕捉へ出る。そのあと `audit.started && !audit.broken` なので `finish`（`:1353-1359`）が `Terminal(InternalFailure)`（`error: None`、`import_graph_hash: None`）を出し、戻り値は `LinkError::InternalFailure` になる。
- `resolve_and_read`（`:1776-1808`）は、`resolver.resolve` 1 回と、`read_module_source`（`:1835-1870`）の `read_chunk` の列を含む。返された `Box<dyn ModuleSource>` の drop もこの中で起きる。台帳（`ledger`）・`resolved`・`node_map`・`module_sources`・`audit` には触れず、外の可変の状態は `call_id` だけである。課金はどれもこの関数が返った後（`:1682-1687`）にある。
- `resolve_and_read` は今 `LinkError::InternalFailure` を返さない。adapter の `ControlStop::InternalFailure` は `Resolve(internal_resolver_fault)` に写る（`adapter_error_to_link_error`、`:2480-2500`）。
- 要約の関数 `summarize_import_resolve`（`:1947-1993`）は、`Denied`・`Cancelled` 以外の `Err` を `outcome = HostError`・`error_code = Some(link_error_audit_code(error))`・byte 0 に写す。`link_error_audit_code`（`:1899-1918`）は `InternalFailure` を `internal`（`ErrorKind::Internal`）に写す。resolver のほかの失敗は `import`・`deadline_exceeded`・budget の kind になるので、`internal` の triple は今は出ない。
- triple の組み立て `import_resolver_host_call_triple`（`src/builtin_core.rs:2361-2482`）は、`Denied` 以外を `Allow`・`capability-granted` とし、`effect_status` は常に `None`（`:2479`）。fs の読むだけの builtin も、`HostError` のとき `effect_status` は `None`（`src/builtin_core.rs:1575-1588`）。
- 監査の失敗と panic の優先順位: 本体が panic した link で `finish` の Terminal の submit が失敗すると、今も戻り値は `InternalFailure` ではなく `AuditFailed` になる（`:1354-1359` と `:1376-1378`）。sink が panic していれば sink の fault ID の `InternalFailure` が優先する（`:1369-1375`）。`Started` の後の監査の失敗で Terminal の無い stream は、`close_unterminated`（`:2374-2400`）が emergency slot の `Terminal(AuditFailure)` で閉じる。
- payload の `Drop` が panic する場合の今の挙動: `catch_host_unwind`（`src/embedding.rs:4816-4821`）は payload を `catch_unwind` の外で drop するので、resolver・`ModuleSource` が `std::panic::panic_any` でそのような payload を投げると、2 つ目の panic は `Engine::link` を貫通して呼び出し側へ unwind する。`finish` に届かないので、sink には Started の 1 件だけが残り Terminal は出ない（[組み込みAPI仕様](embedding-api.md)の逸脱一覧の fix-host-unwind-payload-drop の行）。手元の一時的なテストで、今の main と「捕捉の位置」の変更を当てた後の両方を流して確かめた（PR #819 のレビューの指摘 1）。
- 既存テストの今の期待: link の resolver・source の panic を使うテストは 2 つある。`tests/audit_link_resolver.rs` の `panic_after_started_closes_with_internal_failure_terminal`（`:609-630`。`read_chunk` の panic、envelope 2 件）と、`src/embedding.rs` の `lft_at_03_single_terminal` の (c)（`:14068-14079`。`resolve` の panic、submit 2 回）。手元で当てた変更で落ちたのはこの 2 つだけで、どちらも 2 が 5 になる（Terminal の outcome と戻り値の variant は変わらない）。

- **前提**: depends_on の audit-import-resolver-scope は done。fix-link-audit-terminal-sink-panic・audit-import-resolver-deny・audit-link-failed-terminal も done で、その決定（とくに audit-import-resolver-scope の Q14・Q19、audit-link-failed-terminal の Q1〜Q3）は変えない。
- **実装範囲**（tree と VM は同じ `Engine::link` を通る。触る仕組みは link の監査の panic の経路 1 つ）:
  - **捕捉の位置（Q2=A）**: `resolve_module_imports` の `resolve_and_read` の呼び出し 1 か所を `catch_host_unwind(AssertUnwindSafe(..))` で囲み、panic を `Err(LinkError::InternalFailure { fault_id, safe_message: internal_fault_message(fault_id) })` にする。以降は、adapter が失敗を返したときの今の経路をそのまま通る: 要約 → `emit_triple` → `read?` で戻る → `finish` の `Terminal(InternalFailure)`。panic 専用の triple の組み立てや Terminal の写しは作らない。`AssertUnwindSafe` は、panic の後その link が resolver を二度と呼ばず必ず `Err` で終わること、囲む範囲が台帳・graph・監査の状態に触れないこと（設計時点の事実）で正当化する。外側の `catch_host_unwind` は、resolver の外の panic（`knows_mount`・parser など）のために残す。
  - **triple の形（Q1=A）**: `CapabilityDecision` は `Allow`・`capability-granted`、`HostCallFinished` は `outcome = HostError`・`error_code = Some("internal")`・`effect_status = None`・`response_bytes = 0`・body は `Omitted`（`original_bytes` 0）。途中まで読んだ chunk の byte は数えない（ほかの失敗と同じ。Q14）。`operation_id`・`call_id`・`arguments`・resource は、成功や失敗の triple と同じ規則。panic の payload・backtrace・fault ID は event に載せない。
  - **監査の失敗が重なったとき（Q3=A）**: panic した `resolve` の triple の reserve・append・submit が失敗したら、ほかの triple と同じく `LinkError::AuditFailed { failure }` を返し（sink の panic なら、その fault ID の `InternalFailure`）、`close_unterminated` が `Terminal(AuditFailure)` で閉じる。
  - **sink を持たない Engine**（scheduler の handle の経路の `build_for_link`）: 同じ捕捉を通り、戻り値は今と同じ `LinkError::InternalFailure`（payload の `Drop` が panic する場合は「観測される変化」）。event は出さない。
  - **done PR で行う逸脱一覧の更新**: 冒頭の逸脱一覧の「Started の ack の後に resolver・`ModuleSource` の呼び出しの中で panic した link は…」の行を消す。[組み込みAPI仕様](embedding-api.md)の逸脱一覧の payload の `Drop` の行（fix-host-unwind-payload-drop）に、「link の resolver（`resolve`）・`ModuleSource` の panic は捕捉が二重なので（audit-link-panic-triple）、payload の `Drop` の panic は外側の捕捉が受けて `LinkError::InternalFailure` と `Terminal(InternalFailure)` になり、`link` の入口を貫通しない。ただしその `resolve` の host-call triple は出ない（[決定性・実行時監査仕様](determinism-and-audit.md) §8 規則3 との差）。2 つ目の panic の payload の `Drop` も panic する場合と、`knows_mount` など内側の捕捉の外の panic では、今も貫通する」を書き足す（行の「`link`…の入口から呼び出し側へ unwind が伝わる」がこの場合に実装と食い違わないようにする。行は消さない）。同 §13.1 の表に 1 行足す（Q3=A。変更: sink を持つ Engine の `link` で resolver・`ModuleSource` が panic したとき、`Terminal` の前に triple 1 組を sink へ送り、その triple の監査の失敗〔`max_events` などの予算の超過を含む〕では `InternalFailure` ではなく `LinkError::AuditFailed` を返すこと／壊れるもの: resolver の panic を `LinkError::InternalFailure` で見分け、監査の予算を小さくした、または `Ack` 以外を返しうる sink を設定した外部の host／`language_revision`: bump なし／設計の記録: 本小節）。
- **範囲外**:
  - triple を adapter の呼び出しの前から積む形（§8 規則5/6 の timing と §11 の pre-effect reserve。逸脱一覧の A-1 の 2 行）。link の triple は、panic のときも呼び出しの後に積む。このため、捕捉できない停止（`panic=abort`・OOM・stack overflow など〔[組み込みAPI仕様](embedding-api.md) §11 規則 4〕と、unwind 中に `Drop` が起こした 2 つ目の panic による abort）で process が落ちたときは、その `resolve` の event は残らない。
  - payload の `Drop` の panic を `catch_host_unwind` で直すこと（fix-host-unwind-payload-drop、`todo`）。本スライスの後、resolver・`ModuleSource` が投げた payload の `Drop` が panic すると、2 つ目の panic は内側の捕捉を抜けて外側の捕捉に届き、triple の無い `Terminal(InternalFailure)` と `LinkError::InternalFailure` になる（今は貫通する。「観測される変化」）。2 つ目の panic の payload の `Drop` も panic すれば、外側の捕捉も抜けて今と同じく貫通する。fix-host-unwind-payload-drop が `catch_host_unwind` を直せば、内側の捕捉もそのまま直り、triple も出る。
  - `knows_mount` の中の panic。mount の判定は host call に数えない（audit-import-resolver-deny の範囲外の項）ので、triple を出さない。Started の前なら stream を開かず、後なら `Terminal(InternalFailure)` だけになる（今と同じ）。payload の `Drop` が panic すれば、今と同じく貫通する。
  - 途中で監査が失敗した triple を `HostCallFinished` で閉じること（逸脱一覧の audit-link-failed-terminal の行）。
  - run の経路の host call の panic の triple（逸脱一覧の「host call の途中の panic…」の行）と、scheduler の handle の経路の link の監査。
- **観測される変化**: sink を持つ Engine で resolver・`ModuleSource` が panic した link は、`Terminal(InternalFailure)` の前に panic した `resolve` の triple 3 件を sink へ送る（Started の直後の panic なら envelope は 2 件から 5 件）。戻り値は、監査が失敗しなければ今と同じ `LinkError::InternalFailure`。監査の予算が triple に足りない link（例: `max_events` が 2）と、sink がこの triple の submit で初めて `Ack` 以外を返す link は、`AuditFailed` を返す。panic しない link の戻り値・envelope・課金は変わらない。CLI は `SyncAuditSink` が常に `Ack` を返し envelope を捨てる。 別に、payload の `Drop` が panic する resolver・`ModuleSource` の link は、今は `Engine::link` の外へ unwind して Terminal も出ないが、変更後は `LinkError::InternalFailure` を返し、Started と `Terminal(InternalFailure)` の 2 件が sink に届く（triple は出ない。sink を持たない Engine も戻り値は同じ。例外は「範囲外」の payload の項）。
- **既存テストへの影響（Q4=A）**: `panic_after_started_closes_with_internal_failure_terminal` の envelope の数を 2 から 5 に、`lft_at_03_single_terminal` の (c) の submit の回数を 2 から 5 に変える。どちらも Terminal の outcome・件数と戻り値の期待は残す。ほかの既存テストは変えない。
- **受入基準**（LPT-AT-01〜04 は `Backend::TreeWalk` と `Backend::VmExperimental` の両方で回す）:
  - **LPT-AT-01（panic した `resolve` の triple）**: import 1 件の link で、(a) `resolve` の中、(b) 最初の `read_chunk` の中、(c) 1 つ目の chunk を返した後の `read_chunk` の中で panic させると、どれも `Err(LinkError::InternalFailure { fault_id, .. })`（`fault_id != 0`）で、stream は Started・`HostCallStarted`・`CapabilityDecision`・`HostCallFinished`・`Terminal(InternalFailure)` の 5 件（sequence 0〜4）。triple の各 field は「triple の形」のとおりで、(a)〜(c) で同じ。既存の `panic_after_started_closes_with_internal_failure_terminal` を直したものを含む。確かめ方: `tests/audit_link_resolver.rs`（`tests/support/audit_resolver.rs` の `Behavior` に (a)・(c) を足す）。
  - **LPT-AT-02（前の `resolve` の後の panic）**: root が `a`・`c` を、`a` が `b` を import し、`b` の `read_chunk` が panic する link の stream は、Started・`a` の成功の triple・`b` の panic の triple・`Terminal(InternalFailure)` の 8 件。`b` の triple の `operation_id`・`call_id` は 1、`arguments` は `b` の specifier と importer `a` の 2 要素。resolver の呼び出しは 2 回で、`c` は resolve されない。確かめ方: 同じファイル。
  - **LPT-AT-03（監査の失敗が重なる）**: `resolve` が panic する link で、(a) 2 回目の submit（panic した `resolve` の `HostCallStarted`）が `Failed`・`Pending` なら `AuditFailed { failure: Sink }`、(b) 同じ submit で sink が panic すれば `InternalFailure`、(c) `max_events` が 2 なら `AuditFailed { failure: BudgetExceeded }` を返す。(a)・(b) は submit 2 回で終わり、(c) は Started と `Terminal(AuditFailure)` の 2 件が sink に届く。どれも journal の Terminal は `AuditFailure` の 1 件。(d) `lft_at_03_single_terminal` の (c)（監査が失敗しない panic）は submit 5 回、journal の Terminal は `InternalFailure` の 1 件。確かめ方: `src/embedding.rs` の `#[cfg(test)]`（`link_with_audit` で journal を読む）。
  - **LPT-AT-04（漏れないこと・ほかへ影響しないこと）**: 目印の文字列を payload にした panic の link で、戻り値の `Debug` と全 envelope の `Debug` にその文字列が無い。続けて同じ Engine で panic しない link を呼ぶと `Ok`。`build_for_link` の（sink の無い）Engine の link は `InternalFailure` を返し、監査 stream を持たない。確かめ方: `tests/audit_link_resolver.rs` と `src/embedding.rs` の `#[cfg(test)]`。
  - **LPT-AT-05（tree と VM の差分・既存の期待）**: LPT-AT-01 と LPT-AT-02 の link を tree と VM に流し、戻り値の variant と envelope の列（Started の `backend` を除く）が一致する（[開発ループ手順書](loop-runbook.md) §14.1 の差分テストへの追加）。上の「既存テストへの影響」の 2 か所を除き、`tests/audit_link_resolver.rs`・`src/embedding.rs`・`src/main.rs` の AIR・AID・LSP・LFT の各テストが無改変で通る。
- **想定の変更規模**: `src/` 約 15〜50 行（`src/embedding.rs` の `resolve_and_read` の呼び出しの捕捉と doc comment、`ImportResolveSummary` の doc comment）。テスト 約 180〜320 行。触る仕組みは link の監査の panic の経路 1 つ、受入基準 5。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B2（capability dispatcher → host adapter。panic する resolver・`ModuleSource`）と B5（audit sink へ送る event が増える）。§10 の TM-011（host call を監査から隠す）が直す対象で、LPT-AT-01・02 が panic した呼び出しも triple に残ることを確かめる。TM-014・TM-015（host のコードの panic を `InternalFailure` に変換）は LPT-AT-01・04、TM-010・TM-023（event・error への漏れ）は payload を載せない規則と LPT-AT-04 で確かめる。新しい TM-ID は足さない。
- **決定記録（判断役が選択（PR #819）Q1=A・Q2=A・Q3=A・Q4=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/819#issuecomment-7905071367 、決定 https://github.com/kamonabe1927/Tsumugi/pull/819#issuecomment-7905105444 。
  - **Q1（panic した `resolve` の `HostCallFinished` の値）= A**: 判断役が選択（PR #819）。`outcome = HostError`・`error_code = internal`・`effect_status = None`（実装範囲の「triple の形」）。理由: 要約の関数が `InternalFailure` に返す今の値で、resolver のほかの失敗は `internal` を使わないので、panic を code で見分けられ、triple の組み立てに panic 専用の分岐を足さない（原則 7・8）。`None` は resolver のほかの triple と同じで、link の Terminal の `host_effects_may_remain: false` とも食い違わない。採らなかった案: B（`effect_status` を `Unknown`）は、失敗を返した resolver の `None` と扱いを分ける根拠が spec に無く、link の Terminal も変えることになって範囲を超える。C（`Detached`・`Unknown`）は、待ちを切り離した呼び出しの値で、panic して終わった事実とずれ、原因の code も残らない（原則 7）。
  - **Q2（triple をいつ組むか）= A**: 判断役が選択（PR #819）。今と同じく呼び出しの後に積み、`resolve_and_read` の呼び出し 1 か所を囲む（実装範囲の「捕捉の位置」）。理由: 失敗の経路をそのまま通り、panic 専用の写しを作らない（原則 8）。panic しない link の submit の順序と容量の確認を変えないので、既存の AIR・AID・LFT のテストが変えていない部分の確かめになる（原則 9）。§8 規則5 と §11 の差は逸脱一覧の A-1 の 2 行に残り、本スライスは広げない。採らなかった案: B（`HostCallStarted` と `CapabilityDecision` を呼び出しの前に submit する）は、panic しない link の順序と失敗時の閉じ方まで変え、本スライスの目標より広く、触る仕組みが 1 つに収まらない（[開発ループ手順書](loop-runbook.md) §14.1）。
  - **Q3（panic の triple の監査が失敗したときの戻り値）= A**: 判断役が選択（PR #819）。`LinkError::AuditFailed`（sink の panic は `InternalFailure` が優先。実装範囲の「監査の失敗が重なったとき」、LPT-AT-03）。理由: §10.1 は監査の予算の超過と sink の失敗を fail-closed とし、Terminal の append の後に `AuditFailed` を返すと定める。本体が panic した link の Terminal の submit の失敗も今 `AuditFailed` で、規則が 1 つになり、監査の欠けが戻り値で host に伝わる（原則 7、優先順位の表「構造化された停止・失敗」）。代わりに、このときの resolver の panic は戻り値から読めない。戻り値が変わる場合（予算が triple に足りない link など）は[組み込みAPI仕様](embedding-api.md) §13.1 に記録する（「done PR で行う逸脱一覧の更新」）。採らなかった案: B（`InternalFailure` のまま返す）は、監査が欠けたことが戻り値から分からず、§10.1 と食い違う（原則 7 に反しうる）。
  - **Q4（食い違う既存テスト 2 つの期待値）= A**: 判断役が選択（PR #819）。数を 2 から 5 に変え、Terminal の outcome・件数と戻り値の期待は残す（「既存テストへの影響」）。理由: どちらの 2 も、直す対象の「triple が出ない」挙動を固定した数で、残す期待が変えていない部分の確かめになる（原則 9）。採らなかった案: B（変えない）は、§8 規則3 との差が残り、スライスの目標と両立しない（原則 7 に反しうる）。

#### audit-handle-path-sink 実装スライス（scheduler の handle の経路に audit sink を配線し、Started・Terminal と既存の event を出す）

> 状態: **未実装**（設計のみ。本小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。§8・§10・§10.1 を、scheduler の `Engine`（`src/engine.rs`、crate root の `Engine`）の `create_execution`・`start`・`ExecutionHandle` の経路に当てる。audit-yield-emission-engine-poll の設計（PR #688 の判断 Q1=A）で前提として分けたスライスで、E10（2 つの `Engine` の統合）の監査の部分に当たる。統合そのものは行わない。判断の候補 Q1〜Q19 は判断役がすべて A を選んだ（判断役が選択（PR #820）。下の「決定記録」）。実装範囲・受入基準はその形で書いてある。

設計時点（main `15eb880`）の事実（探し方: `src/engine.rs` を `poll`・`drive_one_slice`・`link_graph`・`Drop` まで通して読み、監査の部品は `src/embedding.rs` の `run_audited_inner` から `AuditDelivery` まで、`src/eval.rs` を `audit`・`finalize_session` の語で grep して読んだ。探し方は 1 種類ずつなので、別の名前で監査の状態に触れる箇所は残りうる）:

- **sink が無い**: `Engine` は `shared: Arc<SchedulerShared>` だけを持つ（`src/engine.rs:47-49`）。`Engine::new`・`with_limits` のどちらも sink を受け取らない。`ExecutionRequest` は field の無い骨格で、実行 ID を渡せない（`:420-431`）。
- **poll の段**: `poll`（`:699-857`）は、AdmissionQueued の待ち（`:713-734`）→ host call の待ち（`:738-785`）→ run-turn の登録と先頭の判定（`:787-801`）→ 1 slice（`:803-855`）の順。Terminal は `finish_terminal`（`:908-914`）の 1 か所で確定し、admission slot もここで解放する。
- **Link フェーズ**: 初回の slice の `drive_one_slice`（`:1000-1071`）が `link_graph`（`:1079-1131`）を呼ぶ。`link_graph` は import があるときだけ、sink の無い facade の Engine（`build_for_link`、`:1108`）で link する。戻り値は `GraphModules` だけで、graph の hash は捨てる。
- **exit と予算超過**: この経路の `ExecutionOutcome`（`:591-606`）に `Exited`・`BudgetExceeded` は無く、どちらも `RuntimeError` になる。exit の code は host が後から `take_pending_exit` で読む（`tests/engine_api.rs` の `her_at_04_success_terminals_commit_and_outcome_classes_are_unchanged`）ので、監査が先に消費してはならない。
- **評価器の監査の部品はそのまま使える**: host-call triple・`BudgetCharged`・`Yielded`/`Resumed` は評価器の buffer に積まれ、`enable_audit_emission` と `set_audit_queue` を呼ばない実行では捨てられる（`src/eval.rs:1406-1433`・`:1459`）。`abort_session`（`:1801`）と `finalize_session`（`:1843`）は開いた登録 host function の call を `HostCallFinished` で閉じて積む（`close_open_host_call`、`:1876`）。handle の cancel・drop も `abort_session` を通るので、emission を立てれば閉じる event が buffer に出る。
- **execution ごとの据え直しが無い**: 監査の状態（operation ID・`poll_index` の pair・buffer・`host_effects_may_remain`・host 値の要素の残り・超過した資源の控え `last_budget_resource`）を戻すのは `reset_budget` と `rearm_budget_for_repl`（`src/eval.rs:880-928`）だけで、handle の経路はどちらも呼ばない。`BudgetCharged` の accumulator には、監査しない実行の集約の途中の分も残る。`last_budget_resource` は handle の経路では読まれも消されもしないので、前の execution が予算の超過で終わった context には、その資源が残っている。
- **使用量は context の通算**: handle の経路の usage は前の execution の分を含む（[実行予算・協調実行仕様](execution-control.md) の逸脱一覧、fix-execution-budget-usage-fresh）。
- **facade の配送は待つ**: `AuditDelivery::deliver`（`src/embedding.rs:4573`）は `Pending` の間、同じ batch の再送を繰り返して呼び出しの中で待つ。handle の poll は 1 slice 以内に host へ戻る契約（execution-control §9.1）なので、この関数は使えない。
- **facade の backpressure の event の増幅**: facade は event 1 件の `Pending` ごとに `Yielded`/`Resumed(AuditBackpressure)` を 1 組積み、その event も同じ経路で配送する。Started 以外のどの event にも最初の submit で必ず `Pending` を返し、再送で ack する sink を手元の一時的なテスト（commit していない）で `let a = 1` に当てると、event が自分で増え続け、sink に 99,999 件届いたところで `AuditFailed { withheld: Completed, failure: BudgetExceeded }` になった。設計の前は逸脱一覧に行が無く、§10 に組の数の規則を足したこの設計 PR で行を足した。handle の経路では同じ形を作らない（Q5）。facade の側は本スライスでは直さない。
- **公開 enum への variant の追加**: `ExecutionOutcome` に 1 つ、`StartError` に 3 つの variant を仮に足して `cargo check --all-targets --all-features` を回し、`drive_to_outcome`（`src/engine.rs:262`）の match の腕 1 つのほかに直す箇所が無いことを確かめた（変更は PR に含めない）。
- **VM は対象に無い**: scheduler の `ExecutionContext` は tree の評価器だけを持つ（`src/engine.rs:323-325`）。

- **前提**: depends_on の `B-1` は done。`audit-failed-terminal`（facade の `AuditDrive::Failed` の腕）は前提にしない。handle の経路は自前の失敗の経路を持ち、初めから Terminal を append する。
- **実装範囲**（触る仕組みは handle の経路の監査の駆動 1 つ）:
  1. **sink と実行 ID の入口（Q1=A）**: `Engine::with_audit_sink(limits: EngineLimits, sink: Arc<dyn AuditSink>) -> Engine` を足す。Engine は再入 guard 用の `EngineId`・sink・既定の `AuditBudget` と `RedactionPolicy` を持ち、clone はこれを共有する。`ExecutionRequest::with_execution_id(ExecutionId)` を足す。sink を持つ Engine の `create_execution`・`start` は、ID が無ければ admission より前に `StartError::InvalidRequest { field: "execution_id", code: "required" }` を返し、slot も context も変えない。`execute`・`execute_repl_submission` は ID を渡せないので、sink を持つ Engine では文を 1 つも実行せず `Err`（internal）を返す。sink の無い Engine の挙動は変えない（渡された ID は使わない）。
  2. **Started（Q2=A）**: handle を作るとき、評価器の監査の状態を execution の開始の値へ戻し（上の「据え直しが無い」の項目。`last_budget_resource` を含む。accumulator の残りは捨てる。使用量・heap の台帳・token は変えない）、emission と queue の計器を立て、journal に Started を sequence 0 で append する。sink への配送は最初の `poll` の先頭で、AdmissionQueued の待ちや cancel の確認より前に行う。Started が ack されるまで link も script も始めない。Started の配送が `Pending` になったときは、ack の後、admission の待ちや link へ進む前に `Yielded`/`Resumed(AuditBackpressure)` を 1 組 append して配送する（Q10=A。数え方は 4）。その配送も済んだら、同じ `poll` で通常の段（AdmissionQueued の確認 → run-turn → 1 slice）へ入る（Q14=A。開始の区切りの `poll` はまだ slice を進めていないので、1 slice 以内のまま。すぐ `Ack` されたときの最初の `poll` と同じ形）。`source_hash` は root source の SHA-256、`backend` は `TreeWalk`、`budget`・`capability_policy_hash` は context の評価器の値。`timestamp` は context の clock の値で、clock の無い context では 0（時刻なし。link の stream と同じ意味）。
  3. **配送の状態機械**: handle は未配送の event の列と、ack を待つ 1 件（batch・sequence・ticket）を持つ。開始・slice・terminal・cancel の区切りで評価器の buffer と accumulator を facade の `flush_events` と同じ順で列へ移し、1 件ずつ append して submit する。host-call triple の前の容量の確認・`shrink`・ack の検証・queue の計上の解放も facade と同じ規則にする。Terminal・`BudgetExceeded` の resource・error payload の写しは facade の既存の関数を共有し、写しを作らない。sink へは scheduler の lock を持たずに入る。
  4. **backpressure（Q5=A・Q9=A・Q10=A・Q11=A・Q12=A・Q14=A・Q16=A〜Q19=A）**: `Pending` を受けたら handle の waker を ticket に登録し（`set_waker` の差し替えも反映する）、run-turn から外れて、`poll` は `Yielded(AuditBackpressure)` を返す。次の `poll` は、どの区切りでも `try_take` を先に見る。ack があれば配送を進める。進むのは配送だけで、cancel・deadline が立った execution の script は進めない（次の slice は文の前の checkpoint で止まる）。ack が無いときだけ cancel → deadline を見る。deadline に達していれば `BackpressureDeadline`、cancel が立っていて結果がまだ `Cancelled` に決まっていなければ同じく `BackpressureDeadline` として 6 へ進む。どちらでもなければ仕事をせずに同じ値を返し、batch を再送しない。つまり `Cancelled` に決まった後は ack か deadline まで待ち、`DeadlineExceeded` に決まった後は次の `poll` に ack が無ければ終える（弱い点は Q18・Q19 の分と並べて §10 に書いた）。slice・terminal・cancel の区切りでは、列を配送し終えたら、保留していた本来の結果（yield か Terminal。ack 待ちから再開した `poll` の `HostCallPending` だけは、下の「host を起こす」のとおり確かめてから）をその `poll` で返し、続きの slice は次の `poll` で run-turn に登録し直してから進める。開始の区切りには保留した結果が無いので、2 のとおり同じ `poll` で通常の段へ入る。`Yielded`/`Resumed(AuditBackpressure)` は 1 回の区切り（開始を含む）の配送につき高々 1 組とし、その組の event の配送がまた `Pending` になっても新しい組を積まない。Terminal の配送の `Pending` では積まない（§8 規則9）。queue 上限の yield（`YieldedAuditQueue`）も、今の `SliceFuelExhausted` ではなく `AuditBackpressure` として返す。この区切りでは、評価器が積んだ queue 由来の組をその 1 組として扱い、sink が `Pending` を返しても組を足さない（区切りの種類は slice の結果で見分ける）。
     - **1 回の `poll` で進める slice は最大 1 つ**（execution-control §9.1・§12.1 規則 2）: 配送の後に同じ `poll` で通常の段へ入るのは、その `poll` でまだ slice を進めていないときだけで、開始の区切り（Q14）と、ack 待ちから再開した `poll` の保留の `HostCallPending`（Q16）の 2 つである。その先で slice を 1 つ進めたら、配送がその `poll` の中で終わっても、結果を返して戻る。
     - **host を起こす**: waker だけで動く host が止まらないようにする。waker は scheduler の lock を持たずに鳴らす。
       - 保留の `HostCallPending`（Q16=A）: host call の ticket の wake は完了のとき 1 回だけで、ack 待ちの間に使われうる。ack 待ちから再開し、まだ slice を進めていない `poll` が配送を終えたときは、返す前に同じ `poll` で今の step 4（cancel → deadline → host call の ticket）へ入る。未完了のときだけ `Yielded(HostCallPending)` を返し、完了していれば run-turn の段へ進む。slice を進めた `poll` の中で配送まで終わったとき（すぐ `Ack` する sink）は step 4 へ入らず、今の経路と同じく `Yielded(HostCallPending)` をそのまま返す。このときの host call の ticket の wake は、登録時（完了済みなら即 wake）か完了時に、その `poll` の間かその後に鳴り、配送に使われないので、host は止まらない。
       - queue 上限の yield（Q17=A）: 待つ ack が無い状態で `Yielded(AuditBackpressure)` を返すときは、返す前に handle の waker を 1 回鳴らす。すぐ `Ack` された場合も、ticket の ack の後に保留を返す場合も同じ。
       - cancel と ack の重なり（Q18=A）: `cancel()` の wake は最初の 1 回だけで、`try_take` を先に見る `poll` がその wake を配送に使いうる。`Pending` を受けて `Yielded(AuditBackpressure)` を返すとき、cancel が立っていて結果がまだ `Cancelled` に決まっていなければ、handle の waker を 1 回鳴らす（cancel 済みで始めた Started の配送も同じ）。次の `poll` の扱いは上のとおりで変わらない。
       - deadline（Q19=A）: 起こさない。ack の wake か host の `poll` で観測する。
  5. **Terminal**: `finish_terminal` は、残りの event と Terminal がすべて ack されてから state を `Terminal` にし、slot を解放する。写しは次の表のとおり。`context_committed` は `Completed`・`Exited` だけ真（`Terminal(AuditFailure)` の値は 6）、`host_effects_may_remain` は評価器の値、`import_graph_hash` は link が成功した execution だけ `Some`（import の無い script は空の graph の hash）。exit の code は消費せずに読む。

     | handle の結果 | `TerminalOutcome` |
     |---|---|
     | `Completed` / `Cancelled` / `DeadlineExceeded` | 同名 |
     | `RuntimeError`（kind が `ProcessExit`） | `Exited(code)` |
     | `RuntimeError`・`LinkError`（予算の kind） | `BudgetExceeded(resource)` |
     | link の失敗（kind が `Capability`） | `Denied` |
     | link の失敗（それ以外） | `LinkError` |
     | `RuntimeError`（それ以外） | `RuntimeError` |

     `BudgetExceeded` の resource は、実行中の超過では評価器の `last_budget_resource` を使う（facade と同じ）。`link_graph` の超過は sink の無い別の Engine の台帳で起き、評価器の `last_budget_resource` には書かれないので、`link_failure_outcome` が error へ畳む前の `LinkError::BudgetExceeded` が持つ resource を使う（使わないと、import の本数の超過が `ErrorKind::SourceLimit` の代表値の `SourceBytes` になる）。

     link の失敗かどうかは写す前の段で決めるので、`execute_repl_submission` 用の「link の失敗も `RuntimeError`」の写しには左右されない。
  6. **監査の失敗（Q4=A・Q7=A・Q8=A・Q13=A）**: sink の `Failed`・不正な ack・callback の panic、待ちの間の cancel・deadline（4 の条件で `BackpressureDeadline`）、journal の予算の超過のどれでも、新しい仕事を止め、ticket を取り消し、session を rollback し（すでに commit 済みなら戻せない。逸脱一覧の「Terminal 配送失敗後に…」の行と同じ原因）、開いた host call を閉じ、予約 slot に `Terminal(AuditFailure)` を append する。その後、結果は `ExecutionOutcome::AuditFailure { error: AuditFailure }` の Terminal になる。`Terminal(AuditFailure)` を sink へ 1 回だけ submit するのは、submit した batch がすべて ack 済み（submit の戻り値か ticket）のとき（予算の超過）だけにする。その submit が `Pending` を返したら、待たずに ticket を取り消して終える。link の stream の `close_unterminated` に当たる規則だが、link は `Pending` で終わるので ticket の ack の場合が無い。Terminal の append の後で配送が失敗したときは、journal の Terminal は 1 件のままにする。
     - **host call を閉じる（Q8=A）**: journal に `HostCallStarted` を append 済みで `HostCallFinished` がまだの call は、rollback の後、その call の残りの event（列に残った `CapabilityDecision`・`HostCallFinished` か、`abort_session` が積む `HostCallFinished`）だけを順に append してから Terminal を append する。ほかの未 append の event は捨てる。閉じる event を sink へ出す条件も Terminal と同じで、submit した batch がすべて ack 済みのときだけ、閉じる event、Terminal の順に 1 回ずつ submit し、`Ack` 以外が返ったらそこで止める。`append_normal`（`src/audit.rs:1870-1945`）は close reserve を見ないので、監査の予算の超過では閉じる event を append できないことがある。そのときは閉じないまま Terminal を append する（逸脱。done PR で行を足す）。閉じる event は §11 では close reserve から出すものなので、§10.2 の「通常event領域を使わず」とは食い違わない。`HostCallStarted` をまだ append していない call は event に残らず、外部効果が残りうることは `host_effects_may_remain` に出る。
     - **`Terminal(AuditFailure)` の値（Q7=A）**: 失敗した時点の事実を載せる。`context_committed` は実際に commit したか（`run_slice` は Terminal を返す前に commit するので、`Completed`・`Exited` になる slice の後の配送の失敗では `true`。それ以外は `false`）、`usage`・`host_effects_may_remain` は評価器の値、`import_graph_hash` は link が成功していれば `Some`、`error` は `None`。
  7. **drop（Q3=A・Q15=A）**: 非 terminal の handle の drop は、今の手順（cancel・ticket の取消・`abort_session`）の後に、残りの event と `Terminal(Cancelled)` を append し、待たずに順に submit する。一度も poll していない handle も Started と Terminal を出す。すでに結果が決まっていて配送だけが残っていた handle では、`Cancelled` ではなくその結果の Terminal を出す（append 済みなら足さない）。残りの event の append が監査の予算を超えたら、6 と同じに開いた host call を閉じて `Terminal(AuditFailure)` を置き、submit した batch がすべて ack 済みなら 1 回だけ submit する。`poll` の途中の unwind で drop された handle は `Terminal(InternalFailure)` とする。submit が 1 件でも `Ack` 以外になるか、待っていた ticket に ack が無ければ（取り消す前に `try_take` で見る）、そこで配送を止め、その Engine（clone を含む）を監査できない状態にし、以後の `create_execution`・`start` を `StartError::AuditUnavailable` で拒否する。すでにある handle は続けられる。Drop は待たず、sink の panic は捕まえて外へ出さない。
  8. **再入（Q4=A）**: sink の callback の中から同じ Engine を呼んだら、何も実行せずに拒否し、外側の execution は fail-closed になる（§10 の既存の guard を使う）。返す値は、`compile` が internal の診断 1 件、`create_execution`・`start` が `StartError::InternalFailure { fault_id, safe_message }`、`execute` 系が `Err`、`poll`・`pause`・`resume`・`set_waker` が `HandleError::InvalidState`。callback の中で handle が drop されたら submit せず、7 と同じく監査できない状態にする。
- **範囲外**:
  - bounded orphan-audit queue（§10 の「orphan-audit queueがdeliveryを引き継ぐ」、execution-control §9.1）。drop で配送し切れなかった event は sink に届かず、代わりに Engine が新しい execution を拒否する。後続の `audit-handle-orphan-queue`（`todo`）で入れる（Q3）。
  - handle の Link フェーズの import resolver の host-call triple。逸脱一覧の行はそのまま残し、`audit-handle-link-resolver`（`todo`）で入れる（Q6）。Link の失敗の Terminal は本スライスで出す。
  - `AdmissionQueued`・`SchedulerPreempted`・`HostPaused` の `Yielded`/`Resumed`（audit-yield-emission-engine-poll）。
  - 2 つの `Engine` の統合と sink の必須化（E10）。sink の無い scheduler の `Engine` は残り、§1.1 との差も残る。
  - 監査の失敗で配送できなかった event を、sink の回復後に再送すること（§10.1。journal は event の本体を保持しない）。
  - 同じ context の 2 回目以降の execution で、`BudgetCharged` の合計と Terminal の usage が合わないこと（fix-execution-budget-usage-fresh・fix-heap-charge-baseline-notify）。cancel・drop の後に同じ context が使えないこと（fix-handle-execution-cancel-token）。
  - engine 全体の queue 上限 16 MiB、監査設定の公開 setter、§8 規則5/6 と §11 の開始前の reserve・`active_close_reserve`（どれも逸脱一覧・未実装範囲の行）。
  - facade の backpressure の event の増幅（上の事実）を直すこと。
- **done PR で行う文書の更新**: 冒頭の 2 表では、B-1 の行（`poll` が `AuditBackpressure` を返さない）を「sink の無い scheduler の `Engine` が残る（§1.1）」に書き換え、A-1 の 3 つの事由の行・D-113 の行・再入検出の行から、本スライスで解消した部分を消す。`timestamp` の行に clock の無い context の 0 を足し、「Terminal 配送失敗後に…」の行に handle の経路を足し、handle の経路では Terminal より前の event の配送の失敗でも起きることと、そのとき `Terminal(AuditFailure)` が `context_committed = true` になりうること（execution-control §10 の「audit失敗は rollback し `context_committed = false`」との差）が読めるように書く（Q7）。新しい行として、監査の予算が足りず、開いた host call を `HostCallFinished` で閉じないまま `Terminal(AuditFailure)` を置く場合があること（§8 規則3・§10.1・§11 の `active_close_reserve` との差）を足す（Q8）。もう 1 行、handle の drop の行を足す（Q3）: 配送し切れなかった event は sink に届かず（§10 の「未ack eventを捨てず…deliveryを引き継ぐ」との差）、後から ack する sink では、配送が残った drop が 1 回あるとその Engine は新しい execution を始められない。deadline の無い context で ack しない sink だと、cancel した後の出口はこの drop だけである（Q12）。解消先は `audit-handle-orphan-queue`。Link フェーズの resolver の行は残し、sink を付けた handle の経路でも resolver の呼び出しが記録されないことと、解消先 `audit-handle-link-resolver` が読めるように書き直す（Q6）。facade の backpressure の行は残す。[実行予算・協調実行仕様](execution-control.md) の逸脱一覧の deadline の timer の行（D-138）に、監査の ack 待ちの handle も host が poll しない限り deadline の到達に気づけないことを足す（Q19）。同仕様と [組み込みAPI仕様](embedding-api.md) の逸脱一覧の `StartError`・`ExecutionOutcome`・`ExecutionRequest` の行を直す。`ExecutionOutcome` の行には、目標の `AuditFailure { error, usage }` と違って `usage` を variant に持たず、`PollResult::Terminal` の `usage` で観測することを書く（Q4）。組み込みAPI仕様の §13.1 の表に、公開 enum（`ExecutionOutcome`・`StartError`）への variant の追加を記録する。`docs/phase-gates.toml` の EMB-AT-08 の行は、`note` の条件どおり HPS-AT-02 のテストを `tests` に足し、`open` から本スライスを外す。
- **この設計 PR で直した目標の章**: §10 に、scheduler の `Engine` と `ExecutionHandle` の再入を拒否する値（Q4）、backpressure の組が 1 回の配送につき高々 1 組であること、`poll` が ticket だけを待つこと（Q5）、区切りに開始を含むこと（Q10）、queue 上限の yield の区切りではその yield の組を 1 組と数えること（Q9）、`poll` が `try_take` を先に見ること（Q11）、結果が決まった後の待ちの終わり方と弱い点（Q12・Q18・Q19）、waker だけで動く host を止めない返し方（Q16〜Q18）を書いた。
- **受入基準**:
  - **HPS-AT-01（stream の形）**: すぐ `Ack` する sink と新しい context で、`Completed`・`Exited`・`RuntimeError`・`BudgetExceeded`・`DeadlineExceeded`・`Cancelled`（admission 待ち・host call 待ち・slice の間の 3 通り）・link の `Denied` と `LinkError` のどれでも、Started が sequence 0 に 1 件、Terminal が最後に 1 件、sequence に欠番・重複が無く、outcome は実装範囲 5 の表のとおり。host call 待ちの cancel では Terminal の前に `HostCallFinished(Detached)` がある。link の import の本数の超過は `BudgetExceeded(ImportCount)` になり、同じ context の前の execution が別の資源の超過で終わっていても変わらない。`Exited` の後も `take_pending_exit` は code を返す。確かめ方: 新しい `tests/audit_handle_path.rs`。`DeadlineExceeded` と `BudgetExceeded(ImportCount)` の case は `src/engine.rs` の `#[cfg(test)]`。前者は、公開 API の `ExecutionContext::new_with_clock` が予算の deadline と別の clock domain の clock を拒否するので、公開 API からは deadline に届かない（HER-AT-02 と同じ）。後者は、公開の `ExecutionContext` に予算を渡す入口が無く、既定の上限（source 1,025 本・import 1,024 本。link は root を source の 1 本目に数え、module ごとに source を先に課金する）では `SourceCount` が先に超えるので、`Evaluator::with_budget` で import の本数の上限を下げて確かめる。
  - **HPS-AT-02（facade との一致と、残る外部効果）**: すぐ `Ack` する sink で、`print`・filesystem の書き込み・登録 host function・slice fuel の yield を含む script を、facade の `TreeWalk`（`audit_slice_fuel`）と handle の経路（同じ `max_fuel`）に流し、`BudgetCharged` と、Started の `budget`、各 `usage` を除いた event の列が一致する。書き込みの後に `RuntimeError` で終わる script では、binding が戻り、書き込みの triple（`effect_status = Committed`）が残り、Terminal が `context_committed = false`・`host_effects_may_remain = true` になる。同じ context の 2 回目の execution の `operation_id` と `poll_index` は 0 から始まる。確かめ方: 同じファイル。
  - **HPS-AT-03（backpressure）**: ticket で後から ack する sink で、ack の前の `poll` は何度呼んでも `Yielded(AuditBackpressure)` を返し、usage・submit の回数が変わらず、その間に別の handle は完了できる。ack で登録した waker が鳴り、次の `poll` で進む。Started の ack の前は resolver も host call も呼ばれず、Started が `Pending` だった execution では、sequence 1・2 が `Yielded`/`Resumed(AuditBackpressure)` になる。Started だけ `Pending` を返す sink では、ack の後の `poll` がそのまま最初の slice まで進み、余分な `Yielded(AuditBackpressure)` を返さない。すべての event に最初は `Pending` を返す sink でも execution は `Completed` で終わり、`Yielded(AuditBackpressure)` の event は配送の区切り（開始を含む）の数を超えない。再送されるまで ack しない sink では、submit が増えないまま待ち、結果が決まる前の cancel か、deadline で `AuditFailure`（`BackpressureDeadline`）になる。slice の区切りの待ちの間に cancel しても、次の `poll` より前に ack が届いていれば配送が進み、script は進まずに `Cancelled` になる。結果が `Cancelled` に決まった後は、ack の前の `poll` は何度呼んでも待たずに `Yielded(AuditBackpressure)` を返し、ack で `Cancelled` になって `Terminal(Cancelled)` が sink に届く。その待ちの間に deadline に達すると `AuditFailure`（`BackpressureDeadline`）になる。結果が `DeadlineExceeded` に決まった後は、次の `poll` までに ack が届けば `DeadlineExceeded`、届かなければ同じ `AuditFailure` になる。queue 上限の yield も `AuditBackpressure` で返り、その区切りで sink が `Pending` を返しても組は 1 つのままである。`HostCallPending`・`AuditBackpressure` を受けたら waker が鳴るまで `poll` しない host でも、次のどれも終わりまで進む: ack 待ちの間に host call が完了する、ack 待ちの間に cancel する（ack が先に届く場合と届かない場合）、queue 上限の yield（すぐ `Ack` する sink と後から ack する sink）、cancel の wake による `poll` が届いていた ack を取り、次の event が `Pending` のまま ack されない（`AuditFailure` で終わる）、`start()` が完了済みの ticket を `Pending` で返す host function を続けて呼ぶ script（すぐ `Ack` する sink と後から ack する sink）。最後の case では、ほかに待つ execution が無くても 1 回の `poll` は 1 slice で戻り、すぐ `Ack` する sink では host call ごとに `Yielded(HostCallPending)` を返す。確かめ方: 同じファイルと、queue の上限を下げる case・deadline の case は `src/engine.rs` の `#[cfg(test)]`。
  - **HPS-AT-04（失敗と drop）**: (a) Started・途中の event・Terminal のそれぞれで sink が `Failed`・不正な ack（どちらも submit の戻り値と ticket の両方）・panic、ack の無い待ちの間の deadline と、結果が `Cancelled` に決まる前の cancel、`max_events` の超過のどれでも、結果は `AuditFailure` で `Completed` にならず、journal の Terminal は 1 件、失敗した後と、ack の無いまま待ちを終えた後に submit は増えない。ticket の ack で進んできた execution が `max_events` を超えたときは、`Terminal(AuditFailure)` が 1 回だけ submit される。commit 前の失敗では binding が開始時点へ戻り、Terminal は `context_committed = false` になる。`let a = 1` の commit の後の `BudgetCharged` の配送が失敗すると、binding は残り、journal の `Terminal(AuditFailure)` は `context_committed = true` になる。`Yielded(HostCallPending)` の配送が `Pending` のまま cancel すると、journal は `HostCallFinished(Detached)`、`Terminal(AuditFailure)` の順で終わる。(b) すぐ `Ack` する sink では、未 poll・admission 待ち・yield 中・host call 待ち・pause 中の drop は `Terminal(Cancelled)` を届け、Engine は続けて使える。drop の中で `max_events` を超えると `Terminal(Cancelled)` ではなく `Terminal(AuditFailure)` を届け、Engine は続けて使える。(c) 待っている ticket に ack が無いとき、または drop の中の submit が `Pending`・`Failed`・panic になるときの drop は unwind も待ちもせず、その後の `create_execution` は `AuditUnavailable` で、admission slot は漏れない。確かめ方: 同じファイルと、journal と予算を見る case・待ちの間の deadline の case は `src/engine.rs` の `#[cfg(test)]`。
  - **HPS-AT-05（拒否と、sink の無い経路）**: ID の無い request は `InvalidRequest` で slot も context も変えず、`execute` 系は文を実行せずに `Err` を返す。callback からの再入は実装範囲 8 の値で拒否され、外側は `AuditFailure` になり、deadlock しない。sink の無い `Engine` は監査の buffer が 0 のままで、`tests/engine_api.rs`・`tests/scheduler_api.rs`・`tests/audit_*.rs` と `src/engine.rs` の既存テストが無改変で通る。確かめ方: 同じファイルと `cargo test`。
- **既存テストとの両立**: 新しい挙動は `with_audit_sink` で作った Engine だけで起きる。既存テストは sink の無い scheduler の Engine か facade を使うので、期待値が変わるものは無い（variant の追加だけは上の `cargo check` で確かめた。挙動の側は実装後の `cargo test` で確かめる）。
- **tree と VM**: 手順書 §14.1 は監査を変える変更を tree と VM の同じスライスに入れるとするが、scheduler の経路に VM は無く、VM に当てる差分テストが作れない。代わりに HPS-AT-02 で facade の tree と比べる。
- **想定の変更規模**: `src/` 約 650〜950 行（配送の状態機械・監査の失敗・drop で約 450〜650、公開の入口・拒否・写しで約 200〜300）、テスト 約 800〜1200 行（Q7〜Q19 の決定で足した場合分けと case を含む）。触る仕組みは handle の経路の監査の駆動 1 つ、受入基準 5。1000 行を超えると分かったら実装役は止めて返す。そのときの分け方は、7 の drop と `AuditUnavailable` を `audit-handle-orphan-queue` へ移すのではなく（drop で記録が黙って消える期間ができる）、8 の再入を別にする。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B5（audit sink）と B3（host の callback）。§10 の TM-011（event の drop・reorder で host call を隠す）は HPS-AT-01〜04 と既存の TM-AT-11、TM-010（event への漏れ）は評価器の既存の redaction をそのまま通す HPS-AT-02 と TM-AT-10、TM-008（sink が応答しない）は poll の中で待たない HPS-AT-03、TM-016（監査の失敗を成功として続ける）と TM-020（前の execution の監査の状態の持ち越し）は HPS-AT-04・02 で確かめる。新しい TM-ID は足さない。
- **決定記録（判断役が選択（PR #820）Q1=A・Q2=A・Q3=A・Q4=A・Q5=A・Q6=A・Q7=A・Q8=A・Q9=A・Q10=A・Q11=A・Q12=A・Q13=A・Q14=A・Q15=A・Q16=A・Q17=A・Q18=A・Q19=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/820#issuecomment-7910717193 、決定 https://github.com/kamonabe1927/Tsumugi/pull/820#issuecomment-7910766078 。Q7〜Q10（レビューの指摘 1・2・5）は、候補 https://github.com/kamonabe1927/Tsumugi/pull/820#issuecomment-7910946119 、決定 https://github.com/kamonabe1927/Tsumugi/pull/820#issuecomment-7910999678 。Q11〜Q15（2 周目のレビューの指摘 1・3 と、設計役が足した 2 件）は、候補 https://github.com/kamonabe1927/Tsumugi/pull/820#issuecomment-7911165565 、決定 https://github.com/kamonabe1927/Tsumugi/pull/820#issuecomment-7911217363 。Q16〜Q19（3 周目のレビューの指摘 1 と、設計役が足した 2 件）は、候補 https://github.com/kamonabe1927/Tsumugi/pull/820#issuecomment-7911356244 、決定 https://github.com/kamonabe1927/Tsumugi/pull/820#issuecomment-7911406346 。
  - **Q1（sink をどこから渡すか）= A**: scheduler の `Engine::with_audit_sink` と `ExecutionRequest::with_execution_id` を足す。理由: handle の状態機械を 1 か所に保ち、handle の経路を監査できる（原則 7・8）。sink の無い `Engine::new` が残る §1.1 との差は今の逸脱のままで、広げない。採らなかった案: B（facade の `Engine` に `create_execution`・`start` を足す）は、admission・run-turn・poll の統合まで要り、手順書 §14.1 に収まらない。C（scheduler の `Engine` でも sink を必須にする）は E10 の範囲で、既存のテストと利用者の全面の書き換えが同じスライスに入り、検証が難しくなる（原則 9）。
  - **Q2（Started をいつ置くか）= A**: handle を作るときに append し、最初の `poll` の先頭で配送する。理由: admission 待ちの cancel と未 poll の drop も、どう終わったかが残る（§8 規則10、execution-control §9.1、原則 7）。ack まで link も script も始めないので規則2・§10.1 とも両立する。採らなかった案: B（最初の slice で append する）は、その 2 つが監査に残らない（原則 7 に反しうる）。
  - **Q3（drop で配送し切れない event）= A**: orphan-audit queue は `audit-handle-orphan-queue` に分け、このスライスでは `AuditUnavailable` で拒否する。理由: execution-control §9.1 の queue 満杯の扱いを、容量 0 の queue として先に入れる形で、後続は容量を足すだけになる。欠けたことが host に必ず伝わり、Drop は待たない（原則 1・7）。設計で守ること: 上の「done PR で行う文書の更新」の drop の行を書くことと、1000 行を超えるときも drop と `AuditUnavailable` を後続へ移さないこと。採らなかった案: B（queue もこのスライスに入れる）は仕組みが 2 つになり §14.1 を超えうる。C（捨てて記録だけする）は、欠けたことを host が知る手段が無い（原則 7 に反しうる）。
  - **Q4（監査の失敗と拒否の型）= A**: `ExecutionOutcome::AuditFailure { error }` と、`StartError` の `InvalidRequest`・`AuditUnavailable`・`InternalFailure` を足し、再入した handle の操作は `HandleError::InvalidState` を返す。理由: どれも組み込みAPI仕様 §8・§9 の目標にある名前で、監査の失敗を script の失敗と見分けられる（原則 6）。`usage` を `PollResult` 側に置くのは今の型にそろえるためで、目標との差は done PR で逸脱一覧に書く。採らなかった案: B（型を増やさない）は 2 つの失敗を見分けられない（原則 6 に反しうる）。C（`HandleError::Reentrant` を足す）は execution-control §9.1 の公開型の目標を変え、外側の execution が `AuditFailure` になるので必要が薄い（原則 8）。
  - **Q5（sink が `Pending` の間）= A**: ticket の ack だけを待ち、組は 1 回の配送につき高々 1 組にする。理由: §10 の「次回 `ExecutionHandle::poll` が `try_take` して再開する」のとおりで、再送は ack 喪失時の規定である。`poll` はすぐ戻り、sink へ届く列が host の poll の回数に左右されない（原則 1・5）。設計で守ること: 再送されるまで ack しない sink の終わり方は §10 に、facade との違いは §10 と逸脱一覧に、この PR で書いた。採らなかった案: B（facade と同じ）は、sink の応答の仕方だけで event が増え続け、正常な実行が失敗する（原則 3・7 に反しうる）。C（`poll` のたびに再送する）は、重複の数が host の poll の頻度で変わる（原則 5）。
  - **Q6（Link フェーズの resolver の triple）= A**: `audit-handle-link-resolver` に分ける。理由: link の stream には別の ID の渡し方（公開 API）の判断が要り、同じスライスに入れると §14.1 を超える（原則 8・9）。欠けは今もあり、逸脱一覧に行がある。設計で守ること: その行を残し、上の「done PR で行う文書の更新」のとおり書き直す。採らなかった案: B（このスライスに入れる）は範囲と受入基準が増える。C（import のある script を拒否する）は、import を使う利用者が監査を使えなくなる。
  - **Q7（commit の後の監査の失敗の `context_committed`）= A**: 実際に commit したかを載せ、ほかの field も失敗した時点の事実にする。理由: 記録を context の実際の状態に合わせる（原則 7、encode の失敗の Terminal の先例）。execution-control §10 との差は、rollback できないという既存の逸脱と同じ原因なので、その行を広げて見せる（原則 9）。評価器の commit の時点は変えない（原則 8）。設計で守ること: 上の「done PR で行う文書の更新」の行と、HPS-AT-04 (a) の commit 後の case。採らなかった案: B（常に `false`）は、binding が残るのに「commit していない」と記録する（原則 7 に反しうる）。C（Terminal より前の event の ack まで commit を遅らせる）は、評価器の commit を分ける必要があって facade と順序が変わりえ、commit に伴う課金の event が後から出ないかも未確認で、Terminal 自体の配送の失敗では同じ差が残る（原則 8・9）。
  - **Q8（監査の失敗のとき開いた host call を閉じるか）= A**: append 済みの `HostCallStarted` を持つ call は、Terminal の前に閉じる。理由: §10.1 と §8 規則3 のとおりで、閉じない host call の記録（TM-011）を新しい経路に作らない（原則 7）。閉じる event は評価器がすでに積むので、足すのは append の順だけである。設計で守ること: 予算が足りず閉じられない場合の差を逸脱一覧に書くことと、HPS-AT-04 (a) の `Yielded(HostCallPending)` の case。採らなかった案: B（閉じずに逸脱に書く）は、新しい経路に既知の差を初めから入れる。C（§11 の `active_close_reserve` も実装する）は、facade・link と共有の journal の上限の境界が変わり、仕組みが 2 つになる（手順書 §14.1、原則 8）。
  - **Q9（queue 上限の yield と sink の `Pending` が重なるとき）= A**: queue 由来の組をその区切りの 1 組とし、足さない。理由: Q5 の規則と HPS-AT-03 をそのまま保て、event は 2 つの由来を区別しないので、ひと続きの待ちに 1 組が対応する（原則 5）。採らなかった案: B（queue 由来を数に入れず、もう 1 組積む）は、同じ理由の待ちを 2 組で記録し、決めた規則を直すことになる。
  - **Q10（Started の配送の `Pending`）= A**: Started の ack の後、link の前に 1 組を置く。理由: `poll` が host に返した待ちが stream に残る（原則 7、§10）。Started は sequence 0 のまま ack されてから置くので §8 規則1・2 に反せず、組を積めない例外は規則9 の Terminal だけになる。設計で守ること: §10 の区切りの列挙に「開始」を足し、その組の配送が `Pending` でも新しい組を積まないと書くこと（この PR で書いた）。採らなかった案: B（積まない）は、規則で強いられない例外が 1 つ増え、`poll` が返した yield が stream に出ない（原則 7 の側から A に劣る）。
  - **Q11（ack 待ちの `poll` が先に見るもの）= A**: どの区切りでも `try_take` を先に見る。理由: 届いた ack を捨てないので、後から ack する正常な sink にも cancel・deadline で終わった execution の Terminal が届く（原則 7）。規則が区切りによらず 1 つになる（原則 5・8）。host call の待ちが cancel を先に見るのは host の応答との線形化のためで、監査の ack では script を進めないので当てはめない。設計で守ること: script を進めないことを実装範囲 4 に、facade との順の違いを逸脱一覧に書くこと（この PR で書いた）。採らなかった案: B（結果が `Cancelled`・`DeadlineExceeded` に決まった後だけ先に見る）は、slice の区切りの待ちの間の cancel で Terminal が届かない場合が残り、場合分けも増える。C（今の順のまま §10 に書く）は、正常に ack する sink にも終わり方が届かない（原則 7 に反しうる）。
  - **Q12（結果が決まった後、ack が無いときどこまで待つか）= A**: deadline なら終え、cancel は結果がまだ `Cancelled` でないときだけ待ちを終わらせる。理由: §10.2 の deadline の規則を変えずに済み、cancel した execution の結果が host の `poll` の間隔で変わらない（原則 5・7）。slot の占有は、`poll` が待たずに戻り、host が drop で終えられるので原則 1 に反するとは見ない。設計で守ること: 2 つの弱い点を §10 に書くこと（この PR で書いた）、deadline の無い context の出口が drop だけで、その drop が Engine を `AuditUnavailable` にすることを done PR の逸脱の行に入れること、HPS-AT-03 の case。採らなかった案: B（次の `poll` に ack が無ければすぐ終える）は、Terminal が届くかが `poll` の間隔で変わる。C（まだ使っていない合図でだけ終える）は、deadline を過ぎても待つので §10.2 の文を直す必要があり、deadline で必ず終わるという決定を弱める（原則 1）。
  - **Q13（「すべて ack 済み」に ticket の ack を含めるか）= A**: 含める。理由: 後から ack する sink にも予算の超過の Terminal が届き（原則 7）、drop の数え方と揃う。採らなかった案: B（`submit` の戻り値の `Ack` だけを数える）は、一度でも `Pending` を返した正常な sink に届かない。
  - **Q14（Started が後から ack された `poll`）= A**: 同じ `poll`（まだ slice を進めていない）で通常の段へ入る。理由: 開始の区切りには保留した結果が無い。ack を取った後は ticket の waker が鳴らないので、もう一度 yield を返すと、waker で動く host が次の `poll` を呼ぶきっかけを失いうる（原則 1・4）。semantic work は 1 slice 以内のまま。採らなかった案: B（もう一度 `Yielded(AuditBackpressure)` を返す）は、待っていないのに待ちの理由を返す。
  - **Q15（drop の中の監査の予算の超過）= A**: 6 と同じに `Terminal(AuditFailure)` を置く。理由: event が欠けたことが Terminal から分かり（原則 7、TM-011・TM-016）、規則が `poll` と drop で 1 つになる（原則 8）。submit は待たない（原則 1）。採らなかった案: B（入らない event を捨てて `Terminal(Cancelled)` を置く）は、欠けた記録が正常な終わりに見える（原則 7 に反しうる）。
  - **Q16（保留の `HostCallPending` の返し方）= A**: ack 待ちから再開し、まだ slice を進めていない `poll` では、返す前に同じ `poll` で step 4 へ入る。slice を進めた `poll` はそのまま返す（決定の理由「その `poll` は配送しかしていない」の範囲。4 周目のレビュー https://github.com/kamonabe1927/Tsumugi/pull/820#issuecomment-7911475942 の指摘 1 で書き分けた）。理由: ack 待ちの間に使われた wake に頼らずに ticket と cancel を見るので、waker だけで動く host でも止まらない（原則 1・4、execution-control §9.1）。Q14 と同じ形になる。採らなかった案: B（返す前に waker を必ず鳴らす）は、未完了でも毎回余分な wake と `poll` が増える。C（host が 1 回 `poll` し直すと文書に書く）は、完了した host call や cancel が観測されないまま slot を持って止まりうる（原則 1・4 に反しうる）。
  - **Q17（待つ ack の無い queue 上限の yield）= A**: 返す前に waker を 1 回鳴らす。理由: 理由が `AuditBackpressure` だと host は待つものがあるかを見分けられない（原則 4、execution-control §9.1）。規則が 1 つで済む（原則 8）。wake の後の slice は B-2 の前進の保証で進む。採らなかった案: B（ticket の ack の後は同じ `poll` で run-turn の段へ入る）は、slice を進めた `poll` では結局 wake が要り、規則が 2 つになる。C（`SliceFuelExhausted` で返す）は、停止の理由が記録と食い違う（原則 7 に反しうる）。
  - **Q18（cancel の wake が配送に使われたとき）= A**: cancel が立っていて結果がまだ `Cancelled` でなければ waker を 1 回鳴らす。理由: Q11 の順が使ってしまう wake を補い、ack しない sink でも cancel が必ず効く（原則 1・6、execution-control §8）。設計で守ること: 弱い点を §10 に Q12 の弱い点と並べて書くこと（この PR で書いた）。採らなかった案: B（鳴らさない）は、waker だけで動く host が cancel の後の終わりを観測できず、slot を持ったまま止まりうる（原則 1 に反しうる）。
  - **Q19（ack 待ちの間に過ぎた deadline）= A**: 起こさない。理由: 差は既にある逸脱（D-138）と同じ原因で、timer を入れると仕組みが 2 つになる（手順書 §14.1、原則 8）。まだ `cancel()` していない host は cancel の wake から終えられる。設計で守ること: done PR で D-138 の行に監査の ack 待ちを足すこと。採らなかった案: B（返す時点で過ぎていれば鳴らす）は、待ちの途中で過ぎる deadline を起こせず、`DeadlineExceeded` に決まった execution が、後から ack する正常な sink でもほとんど `AuditFailure` になる（原則 7 の側から A に劣る）。

#### audit-yield-emission-engine-poll 実装スライス（scheduler の handle の経路で `AdmissionQueued`・`SchedulerPreempted`・`HostPaused` の `Yielded`/`Resumed` を出す）

> 状態: **未実装**（設計のみ。本小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。§7.2・§8 の 3 つの事由の yield を、sink を持つ scheduler の `Engine`（`Engine::with_audit_sink`、audit-handle-path-sink）の `ExecutionHandle` の経路に当てる。前の設計の回の記録は「audit-yield-emission-engine-poll の設計（sink を持つ handle の経路が無いため todo のまま）」小節で、そこで後に回した 4 点（Started との順・`SchedulerPreempted` の数え方・`HostPaused` の入れ子・tree と VM）を本小節で決める。判断の候補 Q1〜Q5 は判断役がすべて A を選んだ（判断役が選択（PR #829）。下の「決定記録」）。実装範囲・受入基準はその形で書いてある。実装 PR #832 の審査の疑い（needs-design issue #833。控えた記録の失敗を持つ handle を sink callback の中で drop すると、callback の中から sink を submit する）の判断 Q1=A を、実装範囲 3・YEP-AT-03・決定記録に反映した（判断役が選択（issue #833））。実装 PR #839 の審査の疑い（needs-design issue #840。一度も `poll` していない handle が控えた失敗を持つと、callback の外の drop と次の `poll` が `pump` を通らずに `close_failed` へ進み、`ExecutionStarted` を submit しないまま `Terminal(AuditFailure)` だけを submit する）の判断 Q1=A を、実装範囲 3・YEP-AT-03・決定記録に反映した（判断役が選択（issue #840））。実装 PR #843 の審査の疑い（needs-design issue #844。ack 待ちの handle が控えた失敗を持つと、次の `poll` が `take_ack` より前に `fail_audit` → `close_failed` へ進み、ack 済みの sink に `Terminal(AuditFailure)` が届かない）は、このスライスの審査の疑いの 3 件目で、前提の見直しとして判断 Q1=A（控えた失敗を閉じる専用の分岐を無くし、既存の配送の順に載せる）を、実装範囲 3・YEP-AT-03・決定記録に反映した（判断役が選択（issue #844））。issue #840 の反映で `close_failed` に足した「Started を先に配送する」は、この反映で置き換えた。反映で出た判断の候補 Q1・Q2 と、同じ PR の再レビューで出た Q3 は、判断役がどれも A を選んだ（判断役が選択（PR #845）。下の決定記録）。

設計時点（main `8f95dc0`）の事実（探し方: `src/engine.rs` の `poll_step`・`pause`・`resume` と `src/engine/audit_drive.rs` を通して読み、`src/` を `yield_pairs`・`AuditYieldPairs`・`audit_yield_reason`・`record_backpressure` の語で grep した。テストは `tests/audit_handle_path.rs` と `tests/support/handle_audit_sink.rs` を `AdmissionQueued`・`SchedulerPreempted`・`pause` と event の数の語で grep した。探し方は 1 種類ずつなので、別の名前で yield の状態に触れる箇所は残りうる）:

- **3 つの事由の地点**: `AdmissionQueued` は `poll_step` の step 3（`src/engine.rs:780-801`）で、未昇格なら状態を変えずに返し、昇格していれば `resume_to` の状態へ移って step 5 へ落ちる。`SchedulerPreempted` は step 5（`:855-868`）で、状態も run-turn の位置も変えずに返す（`:860-862`。コードの注釈は「FR-3」と呼ぶが docs にその名は無く、spec の根拠は [実行予算・協調実行仕様](execution-control.md) §9 の「先頭でないhandleの`poll`はworkを行わず`Yielded(SchedulerPreempted)`を返す」と §12.1 の fairness の規則 1・3・5）。`HostPaused` は `pause`（`:1024-1047`）・`resume`（`:1057-1080`）で、どちらも `poll` の外の操作で sink に触れない。
- **今は積まない**: sink を持つ handle の `poll_and_deliver`（`src/engine/audit_drive.rs:607-625`）は、slice を進めなかった `poll` の結果（admission 待ち・非 head・host call 待ち）を配送なしで返す（`:621-622`）。3 つの事由の event を積む呼び出しは無く、`audit_yield_reason_for_pause`（`src/eval.rs:99-101`）は `#[allow(dead_code)]` のままである。
- **積んだ event は次の区切りで出る**: 評価器の `push_audit_event`（`src/eval.rs:1416-1431`）は emission が立っているときだけ buffer に積み、queue に計上する。sink を持つ handle は handle を作るときに `begin_handle_audit`（`:1480-1496`）で emission を立て、`yield_pairs` を 0 へ戻す。buffer は配送の区切り（開始・slice・terminal・drop）で `next_event`（`audit_drive.rs:301-311`）が移す。drop は `finish_dropped`（`:519-548`）で残りを出す。
- **pair の持ち方は 1 段の退避だけ**: `AuditYieldPairs`（`src/audit.rs:1673-1764`）は直前の yield の事由と `poll_index` を 1 つ持ち、backpressure の yield のときだけ外側の 1 つを `saved_yield_before_backpressure` に退避する（`:1727-1763`）。slice の先頭の `take_resume`（`src/eval.rs:1723`）は直前の事由の `Resumed` を積む。同じ型を VM が持つ（`src/vm.rs:276`）。`AdmissionQueued` の yield は session の前（`begin_execution_from_graph` の前）に起き、`begin_execution_from_graph`（`src/eval.rs:1634`）は `yield_pairs` を戻さない（戻すのは `:886`・`:921`・`:1490` だけ）。
- **入れ子が起きる**: slice の yield（`SliceFuelExhausted`・`HostCallPending`・`ExplicitYield`・queue 上限）の `Yielded` の後、対の `Resumed` は次に slice を進めるときの `run_slice` の先頭で積まれる。その間に非 head の `poll`（host call の完了後の `Ready` も同じ）と `pause` が起きうるので、3 つの事由の組は slice の yield の組の内側に入る。§15.3 は「`Yielded` と `Resumed` が交互に対応」と書くが、B-1 の backpressure はすでに slice の yield の組の内側に入っている（`record_backpressure_yield` の退避）。
- **配送の `Pending` は run-turn から外す**: `deliver`（`audit_drive.rs:653-687`）は `Pending` を受けると run-turn から外し（`:658-659`）、`Yielded(AuditBackpressure)` を返す。非 head の `poll` で配送すると、semantic work をしない `poll` の結果と run-turn の順が sink の応答で変わり、execution-control §9・§12.1 と食い違う。
- **既存テスト**: `tests/audit_handle_path.rs` の `hps_at_01_cancel_while_queued_pending_and_between_slices`（`:440`）は admission 待ちの handle を cancel し、`hps_at_04_drop_delivers_cancelled_and_keeps_engine`（`:1044`）は pause 中に drop する。どちらも stream の形（`tests/support/handle_audit_sink.rs:127` の `assert_stream`: sequence に欠番が無く、Started が最初・Terminal が最後に各 1 件）と outcome だけを見るので、event が増えても期待値は変わらない。event の数を見る `backpressure_yields`（同 `:152`）の case と、`max_events` を下げる `src/engine.rs` の `hps_at_04_audit_budget_overflow_submits_failure_terminal_once`（`:2842`）は handle 1 つで pause もしないので、3 つの事由の event は出ない。HPS-AT-02 の facade との一致（`hps_at_02_stream_matches_facade`）も handle 1 つで、変わらない。
- **VM は scheduler に無い**: scheduler の `ExecutionContext` は tree の評価器だけを持つ（audit-handle-path-sink の事実と同じ）。
- **drop の再入の確認の順**（issue #833 の反映で確かめた。main `6184925`。`src/engine/audit_drive.rs` の `finish_dropped`・`close_failed`・`submit` を読み、`tests/` を `in_callback`・`dropped_in_callback` で grep した）: `finish_dropped`（`src/engine/audit_drive.rs:521-550`）は、最初に `in_sink_callback`（`:523-525`）で同じ Engine の sink callback の中かを見て `can_submit` を偽にし、次に待っていた ticket を `take_ack` で見て（`:526-531`）、その後で `pump` か `close_failed`（`:544-546`）に進み、最後に `!can_submit` なら Engine を監査できない状態にする（`:547-549`）。`close_failed`（`:489-517`）は `append_terminal`（`:367-375`）から `submit` を呼ぶが、`submit`（`:394-401`）は `can_submit` が偽なら sink を呼ばずに返す。callback の中の drop の既存テストは `tests/audit_handle_path.rs` の `hps_at_05_handle_dropped_in_callback_is_not_submitted`（`:1345`）で、控えた失敗の無い handle だけを見る（drop した handle の event は sink に届かず、以後の `create_execution` が `StartError::AuditUnavailable`）。実装 PR #832（head `81b670c`）は控えた失敗の分岐を `finish_dropped` の先頭、`in_sink_callback` の確認より前に置いたので、callback の中の drop でも `close_failed` → `append_terminal` → `submit` が sink を呼んだ（審査の疑い、issue #833）。
- **Started の配送と `close_failed` の順**（issue #840 の反映で確かめた。main `716da22`。`src/engine/audit_drive.rs` を `started`・`close_failed(`・`fail_audit(` の語で grep し、`create`・`pump`・`submit`・`close_failed`・`finish_dropped`・`resume_delivery`・`deliver`・`fail_audit` を読んだ）: Started は handle を作るときに journal に append し（`src/engine/audit_drive.rs:179-182`）、`self.started` に控える（`:184`）。それを取り出して submit するのは `pump` の先頭（`:319-321`）だけである。`close_failed`（`:489-517`）は `self.started` に触れず、開いた host call を閉じる event と `Terminal(AuditFailure)` だけを append・submit する。main で `close_failed` を呼ぶのは `finish_dropped` の `pump` 失敗の後（`:544-545`）と `fail_audit`（`:699-710`。呼び元は `resume_delivery` の ack 待ちの `:638`・`:643` と `deliver` の `pump` 失敗の `:658`）だけで、どれも `pump` が Started を取り出した後（ack 待ちは Started を含む submit の後）なので、main では `close_failed` の入口で `self.started` は常に `None` である。`close_failed` は先頭で `detached` を立て（`:490`）、`submit` は `detached` のとき `Pending`・失敗を受けると ticket を取り消して `can_submit` を偽にし `Ok` を返す（`:436-447`）。`can_submit` が偽なら以後の `submit` は sink を呼ばない（`:399-400`）。実装 PR #839（head `40d7442`）は控えた失敗を閉じる 2 つの経路（`finish_dropped` の `:554-558`、`poll_and_deliver` の `resume_delivery` より前の `:644-646`）を `pump` を通さずに `close_failed` へ進めたので、一度も `poll` していない handle では Started を submit しないまま Terminal だけを submit した（審査の疑い、issue #840。審査役が callback の外の drop で、sink の log が sequence 1 の Terminal 1 件だけになることを確かめた）。
- **ack 待ちの `poll` と drop の順、`fail_audit` の前半**（issue #844 の反映で確かめた。main `2e5d89e`。`src/engine/audit_drive.rs` の `pump`・`take_ack`・`close_failed`・`finish_dropped`・`poll_and_deliver`・`resume_delivery`・`deliver`・`fail_audit` と、`src/engine.rs` の `poll`・`pause`・`resume`・`Drop`、`src/scheduler.rs` の `run_turn_remove` を読んだ。`src/engine/audit_drive.rs` を `close_failed(`・`fail_audit(`・`take_ack(` の語で grep した。探し方は 1 種類なので、別の名前で ticket を取り消す箇所は残りうる）: `resume_delivery`（`:630-653`）は `held` が `Some` のときだけ働き（`:632`）、待つ ticket があれば `take_ack` を先に見る（`:636`）。ack が無ければ deadline・cancel に当たったときだけ `fail_audit(BackpressureDeadline)` に進み、それ以外は `Yielded(AuditBackpressure)` を返して待つ（`:639-646`。cancel は `cancel_decided` が偽のときだけ見る、`:641`）。ack の後は `deliver`（`:655-689`）→ `pump` に進み、`held` が `Terminal` なら `settle_audited` で結果を返す（`:686`）ので、`held` が `Terminal` の handle の `poll` は `poll_step` に進まない。`pump`（`:317-341`）は先頭で未配送の Started を取り出し（`:319-321`）、journal が終わっていれば止まり（`:323-325`）、評価器の buffer の event を append・submit してから、`held` が `Terminal` のときだけ末尾に Terminal を置く（`:326-337`）。`take_ack` は ack が backpressure の組を積んだ待ちのものなら `Resumed(AuditBackpressure)` を積む（`:466-487`）。`finish_dropped`（`:521-550`）は `in_sink_callback`（`:523-525`）→ `take_ack`（`:526-531`）→ `held` が `Terminal` でないとき（または unwind のとき）だけ `Cancelled`（`InternalFailure`）にする（`:532-543`）→ `pump`、失敗なら `close_failed`（`:544-546`）→ 末尾の `!can_submit` で監査できない状態（`:547-549`）の順である。`fail_audit`（`:699-711`）は host call の ticket の取り消し（`:700-702`）・`abort_session`（`:703`）・`run_turn_remove`（`:704`）の後に `close_failed` を呼ぶ。handle の `Drop`（`src/engine.rs:1456-1478`）は host call の ticket の取り消しと `abort_session` を済ませてから `finish_dropped` を呼ぶ（`:1475`）。`poll` は入口で sink callback の中の再入（`:776`）と `Paused`（`:780-785`）を拒む。`abort_session` は session の有無で自己判定し（`src/eval.rs:1888-`）、`run_turn_remove` は登録が無ければ何もしない（`src/scheduler.rs:403-408`）。実装 PR #843（head `a3f4054`）は `poll_and_deliver` の先頭、`resume_delivery` より前で控えた失敗を `fail_audit` に渡したので、ack 待ちの handle では `close_failed` が ack を見ずに ticket を取り消し（`:489-494`）、ack 済みの sink にも Terminal が届かなかった（審査の疑い、issue #844。審査役が head に一時的なテストを足して、sink の log に Terminal が 0 件で、その後の `create_execution` が成功することを確かめた）。

- **前提**: depends_on の `B-1`・`audit-handle-path-sink` は done。Started は handle を作るときに sequence 0 に置き、最初の `poll` の先頭で配送する（audit-handle-path-sink の Q2=A）ので、前の設計の回が挙げた「`AdmissionQueued` の `Yielded` と Started の順」は Started が先で決まっている。
- **実装範囲**（触る仕組みは handle の経路の yield の emission 1 つ）:
  1. **数え方（Q1=A）**: 3 つの事由は、ひと続きの待ちごとに `Yielded`/`Resumed` を 1 組積む。`AdmissionQueued` と `SchedulerPreempted` は、`poll` がその事由で `Yielded` を返すときに、その待ちの最初の 1 回だけ `Yielded` を積む（同じ待ちの 2 回目以降の `poll` は積まない）。handle を作ったときに queue にいても、最初の `poll` までに昇格していれば組は積まない。`Resumed` は待ちが終わった `poll` の、次の仕事より前に積む: `AdmissionQueued` は昇格を見た step 3 で（link より前）、`SchedulerPreempted` は head になった step 5 で（`run_slice` より前。slice の yield の `Resumed` より前）。`reason` は `AdmissionQueued { resume_to }`（公開の `AdmissionPhase` の値）と `SchedulerPreempted`。待ちの終わりはこの 2 か所だけで、間の `pause`・`resume`（run-turn からの外しと戻し）では待ちを切らない（切ると pause・resume・非 head の `poll` の繰り返しで組が増える。Q1 の設計で守ること）。
  2. **入れ子（Q2=A）**: `AuditYieldPairs` の 1 段の退避を、開いた組の stack（深さの上限 4: slice の yield・`AdmissionQueued` か `SchedulerPreempted`・`HostPaused`・`AuditBackpressure`）に替える。`Yielded` は push、`Resumed` は一番内側の組を閉じる（事由と `poll_index` を一番内側から取る）。上限を超える push は内部の不整合として fail-closed にする（`poll_index` の枯渇と同じ扱い）。facade と VM の今の使い方（深さ 2 まで）では event は変わらない。Terminal は開いた組を閉じずに置いてよい（cancel・drop・監査の失敗。今の host call 待ちの cancel と同じ。§8）。正常な操作の列で深さが 4 を超えず、閉じる順が必ず内側からになることを YEP-AT-04 で確かめる。そうならない列が実装中に見つかったら、fail-closed に流さずに止まって判断の候補を出す（Q2 の設計で守ること）。
  3. **`HostPaused`（Q3=A・Q5=A）**: `pause` は、sink を持つ handle で成功したとき、評価器の accumulator を flush してから（§7.3 の「pause 前」）`Yielded(HostPaused)` を buffer に積む。`resume` は成功したとき `Resumed(HostPaused)` を積む。どちらも sink を呼ばない。記録の失敗（`poll_index` の枯渇・stack の上限）で `pause`・`resume` を panic させず、戻り値の型も変えない。失敗は handle に控え、次の `poll`（または drop）で `AuditFailure` の Terminal にする（Q3 の設計で守ること、原則 6）。控えた失敗を閉じる専用の分岐は置かない（issue #844 の Q1=A。issue #833・#840・#844 の 3 件の審査の疑いは、どれもこの専用の分岐が既存の配送の順〔callback の中の確認・`pump` での Started の取り出し・`take_ack`〕を通らずに `close_failed` へ進んだことから起きた）。控えた失敗は「journal の末尾に `Terminal(AuditFailure)` を置く印」とし、記録に失敗した `pause`・`resume` の中で handle の `held` を `Held::Terminal { outcome: AuditFailure { error: InvariantViolation }, audit: TerminalOutcome::AuditFailure, error: None }` にするだけにする。それまでの `held`（一度も `poll` していない handle の `Start`、ack 待ちの `Yield`・決まった `Terminal`）は置き換える。ack 待ちの決まった Terminal を置き換えても `committed` は変えない（今の ack 待ちの deadline で `fail_audit` が決まった Terminal を `AuditFailure` にするのと同じ）。ただし Terminal そのものの submit が ack 待ちの handle（journal は Terminal を append 済み）では、`pump` が止まり journal・sink の Terminal は先に決まった outcome のまま残り、`poll` の結果だけが `AuditFailure` になる。この形は本スライスでは直さない（下の範囲外、逸脱一覧の行、後続の `audit-yield-deferred-failure-acked-terminal`。PR #845 の審査の引き継ぎ）。印を立てるとき sink・ticket・journal・session・run-turn には触れない。印は次の `poll`・drop のいつもの配送の順でそのまま閉じる。(i) 次の `poll`: 入口の再入の確認（`reject_sink_reentry`）を今のまま通り、`resume_delivery` が `held` を見る。配送の前に、`fail_audit` の前半（host call の ticket の取り消し・`abort_session`・`run_turn_remove`）を 1 つの関数に分けて `fail_audit` と共有し、印を見た `poll` でも呼ぶ（sink・ticket の ack・journal には触れない。ack がまだ無い `poll` でも前半を済ませたうえで ticket は取り消さずに待つ。どれも冪等なので 2 回目以降の `poll` では何も変えない。判断役が選択（PR #845）Q1=A）。待つ ticket があれば `take_ack` を先に見て、ack が届いていれば `deliver` → `pump` が、未配送の Started（一度も `poll` していない handle）→ 印より前に積まれた event → 末尾の `Terminal(AuditFailure)` の順で配送し、`settle_audited` で `AuditFailure { error: InvariantViolation }` を返す。ack がまだ無ければ audit-handle-path-sink の実装範囲 4 の規則のまま、ticket を取り消さずに `Yielded(AuditBackpressure)` を返して待ち、deadline・cancel に当たったときだけ今の `fail_audit(BackpressureDeadline)` に進む（その結果の error は今の規則のまま `BackpressureDeadline` で、印のための分岐を足さない。判断役が選択（PR #845）Q2=A）。印で `held` を置き換えても、それまでに cancel で結果が決まっていたこと（`held` が `Terminal { outcome: Cancelled }` だったこと）は保ち、`cancel_decided` は `held` の outcome ではなくその控えた値を読む（判断役が選択（PR #845）Q3=A）。したがって cancel で決まった Terminal が Terminal でない event の ack を待っている handle に印が立っても、ack の前の `poll` は cancel では止まらずに ticket を取り消さず待つ。保つのは「印より前に cancel で結果が決まっていたか」だけで、印より後に来た cancel は Q2=A のまま `fail_audit(BackpressureDeadline)` へ進む。deadline の規則は変えない（cancel で決まった Terminal の ack 待ちも deadline では今どおり止まる）。控える値の置き場所と名前は実装で決めてよいが、`resume_delivery`（`:641`）と `deliver`（`:664` の wake の判定）の両方が同じ `cancel_decided` を読む形を保つ。印を見た `poll` は `poll_step` に進まず、script を進めない。(ii) drop: `finish_dropped` の今の順（`in_sink_callback` → `take_ack` → `held` が `Terminal` でなければ `Cancelled` → `pump`、失敗なら `close_failed` → 末尾の `!can_submit`）をそのまま通る。印の `held` は `Terminal` なので `Cancelled` に置き換わらず（unwind の `InternalFailure` は今のまま優先する）、`pump` が Started → 印より前の event → `Terminal(AuditFailure)` を配送する。同じ Engine の sink callback の中の drop では `can_submit` が偽なので、journal に Terminal を置くだけで submit は 0 回になり、Engine は監査できない状態になる（issue #833 の Q1=A の結果を変えない）。callback の外の drop は、submit した batch がすべて ack 済みのとき `Terminal(AuditFailure)` を 1 回配送する（同 6）。(iii) `close_failed` は main の形のまま（`self.started` に触れない）。issue #840 の Q1=A で足した「`close_failed` の入口で未配送の Started を先に配送する」は、専用の分岐が `close_failed` を通る前提ごと置き換えた（issue #844 の判断の「設計で守ること」(b)）。`close_failed` へ進むのは既存の呼び元（`finish_dropped` の `pump` の失敗の後、`fail_audit`）だけで、`fail_audit` を呼ぶのは、待つ ticket が無いときか、`take_ack` で ack を見た後か、ack が無く deadline・cancel に当たったときだけにする。step 3・5 の待ちの記録の失敗（実装範囲 1・2）で `fail_audit` に進むのは `resume_delivery` の後なので、待つ ticket は無い。どの呼び元も `pump` が Started を取り出した後なので、`close_failed` の入口で `self.started` は `None` のままである。(iv) 印が立った後は script を進めず（§10.1「新しいscript workを停止する」）、`pause`・`resume` は今の検査で成功を返しても新しい event を積まない（`HostPaused` の組も、Q5 の取り消しもしない）。`pump` が配送するのは印より前に積まれた event と、`take_ack` が今どおり積む `Resumed(AuditBackpressure)`（ack 待ちの組を閉じるもの）と、(i) の前半の `abort_session` が開いた host call を閉じるために積む `HostCallFinished`（`Detached`。`src/eval.rs` の `finalize_session` → `close_open_host_call`、`:1963-1981`。§10.1 の「pending host call を閉じる」の分）と、印の後の `pump` の submit が `Pending` を受けたときに今どおり積む `Yielded(AuditBackpressure)`（`submit` の `paired` の分岐 → `record_backpressure_yield`、`src/engine/audit_drive.rs:417-425`・`src/eval.rs:1599-1607`。その前の accumulator の flush の分を含む。ack 待ちは audit-handle-path-sink の実装範囲 4 の規則のままで、印のための分岐を `submit` に足さない。Q2=A）だけで、Terminal を置いた後は `pump` が止まるので event を作らない（§10.1「その後のevent生成を禁止」）。開いた組は閉じずに Terminal を置いてよい（実装範囲 2）。開いた host call は、閉じる event が buffer にあれば `pump` が配送し、無ければ閉じないまま Terminal を置く（今の drop の `pump` の経路と同じ）。`pause` のとき buffer の末尾が直前の `Resumed(HostPaused)` なら、それを取り消して前の組とまとめる（Q5=A。条件は「`poll` を挟まない」ではなく buffer の末尾で決め、何も積まない待ちの `poll` を挟んだ繰り返しでも buffer が伸びないようにする）。取り消した `Resumed` の audit drain queue の計上は `audit_queue_release` で戻す。まとめた組の `Yielded` の usage は最初の pause の値で、まとめた後の `poll_index` と stack の状態は YEP-AT-04 の検査を通る（Q5 の設計で守ること）。pause 中の drop は `Yielded(HostPaused)` の後に Terminal を置く。
  4. **配送（Q4=A）**: 3 つの事由の event は buffer に積むだけで、積んだ `poll`・`pause`・`resume` では配送しない。次の配送の区切り（slice・terminal・drop）で、ほかの event と同じ順（積んだ順）に配送する。待ちの `poll` は今と同じく sink を呼ばず（`audit_drive.rs:621-622`）、run-turn の位置も変えない（execution-control §9・§12.1）。`Resumed(SliceFuelExhausted)` が `run_slice` の先頭で buffer に積まれ、slice の区切りで出る（`src/eval.rs:1723`）のと同じ届き方である。
  5. **sink の無い Engine**: 何も積まない（emission が立たないので `push_audit_event` が捨てる。今と同じ）。
- **範囲外**:
  - facade（`src/embedding.rs`）と VM の yield の emission の変更。`AuditYieldPairs` の型の変更は共有されるが、facade と VM の event の列は変えない（YEP-AT-04 で確かめる）。
  - handle の Link フェーズの resolver の host-call triple（`audit-handle-link-resolver`）、drop の orphan-audit queue（`audit-handle-orphan-queue`）、2 つの `Engine` の統合（E10）。
  - deadline の timer（execution-control の逸脱一覧の D-138 の行）。admission 待ち・非 head の handle が deadline に気づくのは今と同じく `poll` のときだけである。
  - 非 head の `poll` で cancel・deadline を見ること（今の step 5 は見ない。execution-control の挙動で、本スライスは変えない）。
  - journal が Terminal を append 済みで ack 待ちの handle に控えた失敗が立ったときの、監査の Terminal と handle の結果の食い違い（実装範囲 3。逸脱一覧の行、後続の `audit-yield-deferred-failure-acked-terminal`。PR #845 の審査の引き継ぎ）。YEP-AT-03 の ack 待ちの形は Terminal でない event（sequence 2）の ack 待ちだけを確かめる。
- **done PR で行う文書の更新**: 冒頭の逸脱一覧の A-1 の 3 つの事由の行を消す。facade（sink を持つ facade の `Engine`）にはこの 3 つの事由が無いことは、行を消すだけで足りる（facade の経路に admission・run-turn・pause が無いのは §1.1 の差の行と E10 の範囲）。§8 と §15.3 の入れ子の読み方は、この設計 PR の判断の反映の commit で目標の章に書いた（Q2=A）。`src/eval.rs` の `audit_yield_reason_for_pause` の `#[allow(dead_code)]` と、`audit_yield_reason_from` の doc の「engine-poll 経路でのみ生じる」を直す。
- **受入基準**:
  - **YEP-AT-01（`AdmissionQueued`）**: `limits(1, 1)` の sink を持つ Engine で、queue にいる handle を 3 回 `poll` してから先の handle を終え、昇格させて終わりまで進めると、その handle の stream は Started の直後に `Yielded(AdmissionQueued { resume_to })` が 1 件、`Resumed(AdmissionQueued)` が 1 件（同じ `poll_index`）で、`Resumed` は link・script のどの event よりも前にある。`create_execution`（`Created`）と `start`（`Linked`）の両方で確かめる。最初の `poll` の前に昇格した handle には組が無い。queue にいる間の cancel と drop は、`Yielded(AdmissionQueued)` の後に `Terminal(Cancelled)` が来て `Resumed` は無い。確かめ方: 新しい `tests/audit_handle_yield.rs`。
  - **YEP-AT-02（`SchedulerPreempted`）**: 同じ Engine の 2 つの handle を交互に `poll` し、非 head の handle を続けて 3 回 `poll` すると、その待ちの組は 1 つで、`Resumed(SchedulerPreempted)` は次の slice の `Resumed(SliceFuelExhausted)` より前にある。host call の完了の後に非 head だった handle では `Resumed(SchedulerPreempted)` が `Resumed(HostCallPending)` より前にある。非 head の `poll` の間は sink の submit の回数が増えず、run-turn の順（どちらの handle が先に終わるか）は sink の無い Engine と同じ。確かめ方: 同じファイル。
  - **YEP-AT-03（`HostPaused`）**: slice の yield の後・admission 待ち・ack 待ち（`Yielded(AuditBackpressure)`）のそれぞれで `pause`・`resume` すると、`Yielded(HostPaused)`・`Resumed(HostPaused)` の組が 1 つ、その時点で開いていた組の内側に入る。`pause` の直前の `BudgetCharged` は `Yielded(HostPaused)` より前にある。`pause` と `resume` は sink の submit の回数を変えない。`poll` を挟まずに `pause`・`resume` を 3 回繰り返すと組は 1 つで、admission 待ち・非 head で何も積まない `poll` を挟んで繰り返しても組は 1 つのまま buffer が伸びず、取り消した `Resumed` の queue の計上は戻る。`pause`・`resume` の中の記録の失敗は panic せず、`pause`・`resume` は成功を返し、次の `poll`（ack 待ちの handle では ack を取り出した `poll`）で `AuditFailure` になる。印の後の `pause`・`resume` は評価器の buffer の件数を変えない（`src/engine.rs` の `#[cfg(test)]`）。控えた失敗を持つ handle を drop すると（issue #833 の Q1=A。同じ `#[cfg(test)]` で失敗を起こす）、callback の外の drop では `Terminal(AuditFailure)` が sink に 1 回 submit され（`acking` の sink で）、Engine は監査できる状態のまま（以後の `create_execution` が成功する）。同じ Engine の sink callback の中で drop すると、その drop からの submit は 0 回（sink の log にその handle の `execution_id` の event が無い）で、Engine は監査できない状態になる（以後の `create_execution`・`start` が `StartError::AuditUnavailable`）。一度も `poll` していない handle に控えた失敗を立てると（issue #840 の Q1=A。同じ `#[cfg(test)]` で `pause` の中の記録の失敗を起こす）、callback の外で drop しても、drop せずに次に `poll` しても、その handle の sink の log は `ExecutionStarted`（sequence 0）→ … → `Terminal(AuditFailure)` の順で、Started が 1 回だけ届き、sequence に欠番が無い（`assert_stream` を通る）。一度 `poll` して Started を配送した後に控えた失敗を立てた handle の drop と `poll` でも、Started は 1 回だけ届く。ack 待ち（`Yielded(AuditBackpressure)`）の handle に控えた失敗を立てると（issue #844 の Q1=A。sequence 2 にだけ `Pend` を返す sink で、backpressure の後に同じ `#[cfg(test)]` で `pause` の中の記録の失敗を起こす）、sink が ack してから `resume` → `poll` すると、`poll` は `AuditFailure { error: InvariantViolation }` を返し、その handle の sink の log は `assert_stream` を通って `Terminal(AuditFailure)` で終わり（Terminal が 1 件届く）、Engine は監査できる状態のまま（以後の `create_execution` が成功する）。ack の前に `poll` すると `Yielded(AuditBackpressure)` が返って ticket は取り消されず、その後 ack してから `poll` すると同じ形で届く。ack の後に callback の外で drop しても同じ形で Terminal が 1 件届く。cancel で `Cancelled` に決まった Terminal が Terminal でない event の ack を待っている handle に印を立てると（PR #845 の Q3=A）、ack の前の `poll` は（cancel の token が立ったままでも）`Yielded(AuditBackpressure)` を返して ticket は取り消されず、ack の後の `poll` で `AuditFailure` になり、その handle の sink の log は `assert_stream` を通って `Terminal(AuditFailure)` で終わる。印の後に cancel した ack 待ちの handle は、ack の前の `poll` で `AuditFailure { error: BackpressureDeadline }` になる（Q2=A）。pause 中の drop は `Yielded(HostPaused)`、`Terminal(Cancelled)` の順で終わる。確かめ方: 同じファイル。
  - **YEP-AT-04（stream の形と、変えないもの）**: YEP-AT-01〜03 と HPS-AT-01〜04 の stream のすべてで、`Resumed` は一番内側の開いた `Yielded` と事由・`poll_index` が一致し、`poll_index` は組ごとに異なり、開いた組の深さは 4 を超えず、Started・Terminal は各 1 件で sequence に欠番が無い（`assert_stream` に入れ子の検査を足す）。`AuditYieldPairs` の stack の push が上限を超えると fail-closed になる（`src/audit.rs` の `#[cfg(test)]`）。facade の `tests/audit_yield_resume.rs`・`tests/audit_core.rs`・`tests/vm_parity.rs` と HPS-AT-02 の facade との一致は無改変で通る。確かめ方: 同じファイル、`tests/support/handle_audit_sink.rs`、`cargo test`。
  - **YEP-AT-05（sink の無い経路）**: sink の無い scheduler の `Engine` では、admission 待ち・非 head・pause・resume を含む実行でも評価器の監査の buffer が 0 のままで、`tests/engine_api.rs`・`tests/scheduler_api.rs` と `src/engine.rs` の既存テストが無改変で通る。確かめ方: `src/engine.rs` の `#[cfg(test)]`（buffer の件数のテスト用の口）と `cargo test`。
- **既存テストとの両立**: 新しい event は sink を持つ handle の、admission 待ち・非 head・pause のときだけ増える。上の事実のとおり、既存テストは stream の形と outcome だけを見るか、これらの待ちを含まないので、期待値は変わらない。`AuditYieldPairs` を stack に替えても、facade と VM は深さ 2 までしか使わず、push・pop の順は今の退避と同じ event を作る（YEP-AT-04 の無改変の条件）。
- **tree と VM**: 手順書 §14.1 は監査を変える変更を tree と VM の同じスライスに入れるとするが、3 つの事由は scheduler の handle の経路だけで生じ、その経路に VM は無い（audit-handle-path-sink と同じ）。issue #833 の判断の候補は「tree と VM で足す」と書いたが、控えた失敗と handle の drop も同じ経路だけにあるので、YEP-AT-03 の追加は tree の scheduler で確かめる。issue #840 の判断の候補も「tree と VM で足す」と書いたが、`close_failed` と一度も `poll` していない handle も同じ経路だけにあるので、同じく tree の scheduler で確かめる。issue #844 の判断の候補も「tree と VM で足す」と書いたが、ack 待ちの handle も同じ経路だけにあるので、同じく tree の scheduler で確かめる（判断の「設計で守ること」(d)）。VM に当たるのは `AuditYieldPairs` の型の共有だけで、YEP-AT-04 で VM の列が変わらないことを `tests/vm_parity.rs` で確かめる。
- **想定の変更規模**: `src/` 約 150〜300 行（`AuditYieldPairs` の stack で約 40〜80、step 3・5 と `pause`・`resume` の記録と待ちの状態で約 80〜160、doc と `allow` の整理で約 20〜60）、テスト 約 400〜700 行。触る仕組みは handle の経路の yield の emission 1 つ、受入基準 5。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B5（audit sink）と B3（host の操作の `pause`・`resume`）。§10 の TM-011（event の drop・reorder で実行の経過を隠す）は YEP-AT-01〜04 と既存の TM-AT-11、TM-008（sink が応答しない）は待ちの `poll` と `pause`・`resume` が sink を呼ばないこと（YEP-AT-02・03）で、待ちの間に sink の遅れが scheduler の順を変えないことを確かめる。host が `poll` せずに `pause`・`resume` を繰り返して buffer を伸ばす形は Q5=A でまとめて抑える（YEP-AT-03）。新しい TM-ID は足さない。
- **決定記録（判断役が選択（PR #829）Q1=A・Q2=A・Q3=A・Q4=A・Q5=A）**: 判断 https://github.com/kamonabe1927/Tsumugi/pull/829#issuecomment-7949309869 。
  - **Q1（いつ・何組積むか）= A**: ひと続きの待ちごとに 1 組。`poll` がその事由を最初に返すときに `Yielded`、待ちが終わった `poll` の次の仕事より前に `Resumed`。理由: 1 つの規則で 2 つの事由を扱え（原則 8）、host が `PollResult` で見た yield と記録が一致する（原則 7、§8 規則 8）。step 3・5 は状態を変えずに毎回同じ事由を返す（`src/engine.rs:780-801`・`:855-868`）。設計で守ること: 待ちの終わりを、`AdmissionQueued` は昇格を見た step 3、`SchedulerPreempted` は head になった step 5 だけにし、間の `pause`・`resume` で待ちを切らない（実装範囲 1）。採らなかった案: B（`poll` ごとに 1 組）は event の数が host の poll の回数で決まり、§11 の `max_events` に届いて正常な実行が `AuditFailure` になりうる（原則 3・5 に反しうる）。C（状態の変化で積む）は `SchedulerPreempted` が状態を変えないので規則が 2 つになり（原則 8）、host が見ていない待ちを足す理由が §8 に無い。
  - **Q2（入れ子）= A**: 組を入れ子にし、`Resumed` は一番内側の開いた組を閉じる。理由: B-1 の backpressure の退避（`src/audit.rs:1727-1763`）がすでに持つ形を一般化するだけで、規則が 1 つになる（原則 8）。§8・§15.3 の「交互に対応」の読み方をこの commit で目標の章に書いた。設計で守ること: (1) 正常な操作の列で深さが 4 を超えず閉じる順が内側からになることを YEP-AT-04 で確かめ、そうならない列が見つかったら fail-closed に流さず止まって判断の候補を出す。(2) facade と VM の event の列を変えない（`tests/vm_parity.rs` などを無改変で通す）。採らなかった案: B（内側の前に外側の `Resumed` を出す）は semantic work を再開していないのに `Resumed` を出し、§8 規則 8 と記録の意味が食い違う（原則 7）。C（外側が開いている間は記録しない）は待ち・pause の大半が記録に出ず、逸脱一覧の A-1 の行を消せない（原則 7 に反しうる）。
  - **Q3（`HostPaused` の記録点）= A**: `pause()`・`resume()` は buffer に積むだけで sink を呼ばない。理由: 操作の時点で積み、§7.3 の「pause 前」の flush と §8 の pause の記録をそのまま満たす。`pause`（`src/engine.rs:1024-1047`）・`resume`（`:1057-1080`）は今は sink・評価器に触れない。設計で守ること: `pause`・`resume` の中の記録の失敗は panic させず戻り値の型も変えず、次の `poll` で構造化された terminal（`AuditFailure`）にする（原則 6。実装範囲 3）。採らなかった案: B（中で submit する）は sink の遅れ・`Pending`・再入を `pause` に持ち込み、`Result<(), HandleError>` の公開 API を変える判断が要る（原則 1・8）。C（`Resumed` を次の `poll` で積む）は resume の後 `poll` せずに drop した handle で host の操作が記録に残らない（原則 7 の側から A に劣る）。
  - **Q4（配送の時点）= A**: 待ちの `poll` では配送せず、次の配送の区切り（slice・terminal・drop）で積んだ順に出す。理由: 待ちの `poll` が今と同じく sink を呼ばず（`src/engine/audit_drive.rs:621-622`）、`Resumed(SliceFuelExhausted)` と同じ届き方になる。根拠の節: 候補に書いた「execution-control §9.2 FR-3」の `FR-3` はコードの注釈（`src/engine.rs:860-862`）の名前で docs には無い。spec の根拠は [実行予算・協調実行仕様](execution-control.md) §9（「先頭でないhandleの`poll`はworkを行わず`Yielded(SchedulerPreempted)`を返す」）と §12.1 の fairness（規則 1・3・5）で、本小節の文言をこの節へ直した。採らなかった案: B（その `poll` で配送する）は非 head の `poll` が `Pending` で run-turn から外れ（`audit_drive.rs:653-659`）、semantic work をしない `poll` の結果と run-turn の順が sink の応答で変わる（原則 5 に反しうる、原則 1）。
  - **Q5（続けての pause・resume）= A**: 間に実行の進みも配送も無い pause・resume は 1 組にまとめる。理由: 失うのは host の操作の回数だけで、まとめる event は usage が同じ・envelope の時刻も handle で 1 つ（`src/engine/audit_drive.rs:203`）なので区別できる情報は落ちない（原則 7 と両立）。§8 の pause の記録は、まとめた組でも pause の区間として満たす。設計で守ること: (1) まとめる条件は「buffer の末尾が直前の `Resumed(HostPaused)` のとき」を正とする（何も積まない待ちの `poll` を挟んだ繰り返しでも buffer が伸びないように。YEP-AT-03 にこの形を足した）。(2) 取り消した `Resumed` の audit drain queue の計上を `audit_queue_release` で戻す。(3) まとめた後の `poll_index` と stack の状態が YEP-AT-04 の検査を通る。採らなかった案: B（毎回 1 組）は `poll` の無い間の buffer の伸びに上限が無く（queue の上限の判定は `src/eval.rs:2239` の run driver の中だけ）、次の配送で `max_events` を超えて正常な実行が `AuditFailure` になりうる（原則 3 に反しうる）。
- **決定記録（判断役が選択（issue #833）Q1=A）**: 実装 PR #832 の審査の疑い（https://github.com/kamonabe1927/Tsumugi/pull/832#issuecomment-7957909077 ）。判断の候補と判断は issue #833 のコメント。
  - **Q1（控えた記録の失敗を handle の drop で閉じるとき、同じ Engine の sink callback の中の drop をどう扱うか）= A**: 控えた失敗を閉じる分岐も、既存の `in_sink_callback` の確認を先に通す。callback の中の drop は submit せず Engine を監査できない状態にし、callback の外の drop だけが `Terminal(AuditFailure)` を配送する（実装範囲 3、YEP-AT-03）。loop-guard §4.3 の分け方は「直せる疑い」（言語の挙動・公開 API・スライスの目標は変えない。handle の drop の監査の内部の順だけ）。理由: (1) 原則 1 — callback の中から sink の `submit` を呼ぶ経路が消える。audit-handle-path-sink の実装範囲 8（Q4=A）は drop の理由で分けておらず、控えた失敗を持つ handle にもそのまま当たる。(2) 原則 7 — callback の外の通常の drop では、実装範囲 3 の「次の poll（または drop）で AuditFailure の Terminal にする」と audit-handle-path-sink の実装範囲 7 の「drop は Terminal を待たずに submit する」が保たれ、どう終了したかの記録が残る。(3) 原則 8・9 — 再入の扱いを既存の 1 か所の規則に揃え、受入基準で確かめられる。設計で守ること: 控えた失敗を閉じる分岐を `in_sink_callback` の確認より前に置いて return しない。受入基準に callback の中の drop（submit 0 回・`AuditUnavailable`）と外の drop（`Terminal(AuditFailure)` が 1 回）を足す。採らなかった案: B（控えた失敗を持つ handle の drop は callback の中か外かによらず submit せず、Engine を監査できない状態にする）は、再入の無い場面で終了の記録を減らし（原則 7）、以後の `start` を不要に拒否して host の可用性を下げ（原則 1）、実装範囲 3 の「または drop」と audit-handle-path-sink の実装範囲 7 とも食い違う。C（#832 の形のまま進める）は callback の中から sink の submit を呼び、host が止まりうる経路を残す（原則 1 に反しうる）。
- **決定記録（判断役が選択（issue #840）Q1=A）**: 実装 PR #839 の審査の疑い（https://github.com/kamonabe1927/Tsumugi/pull/839#issuecomment-7991162152 ）。判断の候補と判断は issue #840 のコメント。
  - **Q1（一度も `poll` していない handle が控えた失敗を持つとき、それを閉じる経路で未配送の `ExecutionStarted` をどう扱うか）= A**: `close_failed` の入口 1 か所で、journal に append 済みで未配送の Started を先に配送してから `Terminal(AuditFailure)` を置く（実装範囲 3、YEP-AT-03）。loop-guard §4.3 の分け方は「直せる疑い」（言語の挙動・公開 API・スライスの目標は変えない。監査の event の配送の内部の順だけ）。理由: (1) 原則 7 と §10.1「通常のbudget/backpressure/sink error経路ではStart/Terminal各1件を必ず維持する」— どう始まったかの記録が欠けた列を sink に渡す経路が消える。(2) 原則 8 と優先順位の表の「小さく監査可能な中核」— Started を先に出す不変条件を、呼ぶ側の数に依らず `close_failed` の 1 か所で持つ。#839 の head で `close_failed` を呼ぶのは `finish_dropped` の控えた失敗の分岐・`pump` 失敗の後・`fail_audit`（`poll_and_deliver` などの複数の箇所から）で、呼ぶ側ごとの確認は同じ穴を別の経路で再び作りうる（#833 に続く 2 件目と同じ形の原因）。(3) 原則 9 — YEP-AT-03 に、一度も `poll` していない handle の callback の外の drop と次の `poll` を足して確かめられる。設計で守ること: (a) 先に配送するのは journal に append 済みで未配送の Started だけとし、`close_failed` が今捨てている通常 event を新しく配送しない。(b) Started の submit が `Pending`・失敗なら `can_submit` を偽にして Terminal も submit しない。(c) Started を既に取り出した経路では二重に submit しない。(d) callback の中の drop は submit 0 回のまま（issue #833 の Q1=A）。採らなかった案: B（呼ぶ側の 2 か所で、それぞれ先に `pump` を通してから `close_failed` に進む）は疑いは消えるが、控えた失敗を閉じる経路が増えるたびに同じ確認が要る（原則 8）。また `pump` は Started だけでなく評価器の buffer の通常 event も append・submit し、`poll` の側では `Pending` を待ちとして受けるので、失敗の後始末の前に新しい event を出す形になり §10.1 と今の `close_failed` より広く動く。C（#839 の形のまま進める）は Started の欠けた監査の列を sink に渡す経路を残す（原則 7・§10.1 に反しうる）。
- **決定記録（判断役が選択（issue #844）Q1=A）**: 実装 PR #843 の審査の疑い（https://github.com/kamonabe1927/Tsumugi/pull/843#issuecomment-8006529005 ）。このスライスの審査の疑いの 3 件目で、判断の候補は前提の見直しの形（loop-guard §4.3）。判断の候補と判断は issue #844 のコメント。
  - **Q1（控えた失敗〔`pause`・`resume` の中の記録の失敗〕を、どの構造で閉じるか）= A**: 控えた失敗を閉じる専用の分岐を無くし、控えた失敗を「journal の末尾に `Terminal(AuditFailure)` を置く印」として、次の `poll`・drop の既存の配送の順（callback の中の確認 → `take_ack` → `pump`〔Started を含む未配送の event〕→ 末尾の Terminal）にそのまま載せる。`close_failed` へ進むのは既存の呼び元だけにする（実装範囲 3、YEP-AT-03）。loop-guard §4.3 の分け方は「直せる疑い」（言語の挙動・公開 API・スライスの目標は変えない。監査の event の配送の内部の構造だけ）。3 件に共通する原因: #833 は `finish_dropped` の `in_sink_callback` の確認より前の分岐、#840 は `finish_dropped`・`poll_and_deliver` が `pump` を通らない 2 つの分岐、#844 は `poll_and_deliver` の `resume_delivery`（`take_ack`）より前の分岐で、どれも控えた失敗のための分岐が既存の順を通らずに `close_failed` へ進んだ。理由: (1) 原則 7 と §10.1「Start/Terminal各1件を必ず維持する」、audit-handle-path-sink の実装範囲 6・Q13=A（ticket の ack も「すべて ack 済み」に含める）・Q11=A（どの区切りでも `try_take` を先に見る）— ack を見ずに ticket を取り消す入口そのものが無くなり、ack 済みの sink に Terminal が届く。(2) 原則 1 と同 実装範囲 8（Q4=A）— callback の中の確認は既存の 1 か所を必ず通る。(3) 原則 8・優先順位の表「小さく監査可能な中核」— 順を呼び元ごとに写さず、不変条件を既存の経路 1 つで持つので、4 件目が別の呼び元で出る形が残らない。(4) 原則 9 — 3 つの形を YEP-AT-03 で確かめられる。設計で守ること: (a) 印が立った後は script を進めず、`pause`・`resume` も新しい event を積まない。session の rollback と開いた host call の扱いは欠かさない（実装範囲 3 の (i)・(iv)）。(b) `pump` が配送するのは失敗より前に積まれた event だけ（但し、§10.1 の「pending host call を閉じる」の分として、PR #845 の Q1=A の前半の `abort_session` が積む `HostCallFinished`〔`Detached`〕と、`take_ack` が積む `Resumed(AuditBackpressure)` と、印の後の `pump` の submit が `Pending` を受けたときに今どおり積む `Yielded(AuditBackpressure)`〔`record_backpressure_yield`。その前の flush の分を含む。PR #845 の Q2=A のとおり印のための分岐を足さない〕は配送する。実装範囲 3 の (iv)）で、Terminal の append の後に event を作らない。issue #840 の判断の「設計で守ること」(a)（`close_failed` の入口で先に配送するのは Started だけ）は、専用の分岐が `close_failed` を通る前提ごと置き換えた。#840 が守りたかった「Started が 1 回だけ、Terminal より前に届く」と #833 の「callback の中の drop は submit 0 回で Engine は監査できない状態」は、YEP-AT-03 にそのまま残した。(c) ack 待ちの handle の次の `poll` で ack がまだ無いときは、audit-handle-path-sink の実装範囲 4 の規則のまま待ち、ack を見ずに ticket を取り消さない（実装範囲 3 の (i)、YEP-AT-03 の文言をこれに合わせた）。(d) この経路に VM は無いので、確かめるのは tree の scheduler（「tree と VM」）。採らなかった案: B（スライスを分け、控えた失敗の閉じ方を `lineage` の後続スライスへ回す）は共通の原因を消さずに送るだけで、後続は 3 件目で `blocked` になる。絞った側も `pause`・`resume` の中の記録の失敗を「控えずにその場で扱う」形が決まっておらず、Q3=A のもとでは、その場で sink を呼ぶ（原則 1）か Terminal を届けない（原則 7）形に寄りやすい（原則 8）。C（今回の箇所だけを直す）は同じ原因の穴埋めで、別の呼び元で残る。前提の見直しでは選ばない（loop-guard §4.3、原則 7）。
- **決定記録（判断役が選択（PR #845）Q1=A・Q2=A）**: issue #844 の反映の設計 PR #845 で出した判断の候補。判断 https://github.com/kamonabe1927/Tsumugi/pull/845#issuecomment-8013172184 。
  - **Q1（印を見た `poll` で、実行の停止〔host call の ticket の取り消し・`abort_session`・`run_turn_remove`〕をどこで行うか）= A**: 印を見た `poll` の `resume_delivery` で、配送の前に行う。`fail_audit` の前半を 1 つの関数に分けて共有する（実装範囲 3 の (i)）。理由: §10.1 の「新しい script work を停止 → pending host call を閉じる → rollback → `Terminal(AuditFailure)` を append」の順で、`fail_audit`（`src/engine/audit_drive.rs:699-711`）・`Drop`（`src/engine.rs:1456-1478`）と同じ「止めてから Terminal」の順になる（原則 6・7）。止め方を呼び元ごとに写さない（原則 8、issue #844 の Q1=A）。`pause`・`resume` は記録だけを足し sink を呼ばない形のまま（Q3=A）。`abort_session` は session が無ければ何もせず（`src/eval.rs:1888-`）、`run_turn_remove` は登録が無ければ何もしない（`src/scheduler.rs:403-408`）ので、ack 待ちで `poll` を繰り返しても 2 回目以降は何も変えない。`poll` は `Paused` を入口で拒む（`src/engine.rs:780-785`）ので、印を見る `poll` は `resume` の run-turn への戻しの後で、`run_turn_remove` がそれを外す。設計で守ること: 共有する前半は sink・ticket の ack・journal に触れない。ack がまだ無い `poll` では、前半を済ませたうえで ticket は取り消さずに待つ（issue #844 の (c)）。採らなかった案: B（`pause`・`resume` の中で止める）は `pause`・`resume` が成功を返しながら host call を取り消し session を戻すことになり、host から見える `pause` の意味と `resume` の run-turn への戻し（`src/engine.rs:1088-1104`）との整合を決め直す必要があり、Q3=A とも食い違う（原則 8）。C（`deliver` の `Held::Terminal` の分岐で止める）は Terminal を配送した後に rollback する順になり、§10.1 と `fail_audit`・drop の順に食い違い、ack 待ちの間も session と host call が残る（原則 6・7 に反しうる）。
  - **Q2（印の立った ack 待ちの handle が、ack の無いまま deadline・cancel に当たったときの `PollResult` の error）= A**: audit-handle-path-sink の実装範囲 4 の規則のまま `AuditFailure { error: BackpressureDeadline }` を返す（実装範囲 3 の (i)）。理由: §10.2「sink が永久に `Pending` のまま deadline へ達した場合の outcome は `AuditFailure::BackpressureDeadline`」をそのまま当てる。main でも ack 待ちで決まっていた Terminal は ack が無く deadline・cancel に当たれば同じ error に置き換わり（`src/engine/audit_drive.rs:636-646`。`cancel_decided` は `held` の outcome が `Cancelled` のときだけ真、`:291-299`）、印だけ別の扱いにしない形が既存の経路と一貫する（原則 5・8）。`resume_delivery` に印のための分岐を足さない（issue #844 の Q1=A）。journal と sink の `Terminal(AuditFailure)` は A・B で同じ（Terminal に error payload は無い）なので、監査の記録に差は出ない（原則 7）。採らなかった案: B（印の error `InvariantViolation` を返す）はマニフェストには反しないが、`resume_delivery` に印のための分岐が 1 つ増え、「ack 待ち + deadline・cancel → `BackpressureDeadline`」の規則に例外ができる（原則 8）。
  - **Q3（印で `held` を置き換えたとき、cancel でそれまでに結果が決まっていたことを `resume_delivery` の ack 待ちの判定にどう反映するか）= A**: PR #845 の再レビュー（8d12193）の選択肢あり 1。判断 https://github.com/kamonabe1927/Tsumugi/pull/845#issuecomment-8013795061 。印で `held` を置き換えても cancel で結果が決まっていたことを保ち、`cancel_decided` は `held` の outcome ではなくその値を読む（実装範囲 3 の (i)、YEP-AT-03）。理由: (1) 原則 7 と §10.1「Start/Terminal各1件を必ず維持する」— ack を見ずに ticket を取り消し、sink にその execution の Terminal が届かない列を印のある経路で新しく作らない。issue #844 の Q1=A・(c)、実装範囲 3 の (i)、YEP-AT-03 の「ack の前の `poll` は ticket を取り消さずに待つ」が例外なしに成り立つ。(2) 原則 8 — `resume_delivery`・`submit` に印のための分岐を足さず（Q2=A と同じ向き）、変えるのは `cancel_decided` が読む値の持ち方だけ。(3) 原則 5 — 印が無いときの main の動き（cancel で決まった Terminal の ack 待ちは cancel では止めずに ack を待つ）とそろう。(4) 原則 9 — YEP-AT-03 に足した形で確かめられる。main `2e5d89e` で確かめたこと: `cancel_decided` は `held` の outcome が `Cancelled` のときだけ真（`src/engine/audit_drive.rs:291-299`）、`resume_delivery` は ack が無いとき「deadline、または cancel かつ `!cancel_decided()`」で `fail_audit(BackpressureDeadline)` へ進む（`:636-646`）、`close_failed` は先頭で ack を見ずに ticket を取り消す（`:490-494`）、`unavailable` を立てるのは `finish_dropped` の `:548` だけ、`resume_target` は `Yielded(reason)` を受ける（`src/engine.rs:1117-1125`）、`checkpoint_cancel` は flag を読むだけ（`src/budget.rs:3100-3102`）。設計で守ること: (a) 保つのは「cancel で結果が決まっていたか」だけで、印より後に来た cancel は Q2=A のまま `BackpressureDeadline` へ進む。(b) deadline の規則は変えない（cancel で決まった Terminal の ack 待ちも deadline では今どおり止まるので、上限の無い待ちを足さない。原則 1）。(c) 控える値の置き場所と名前は実装で決めてよいが、`resume_delivery` と `deliver`（`:664` の wake の判定）の両方が同じ `cancel_decided` を読む形を保つ。loop-guard §4.3 の分け方では、言語の挙動・公開 API・スライスの目標は変えない（監査の配送の内部の判定だけ）。採らなかった案: B（今の文言のまま Q2=A の帰結として書く）は、印のある経路で ack を見ずに ticket を取り消して Terminal が sink に届かず、Engine も監査できる状態のまま残る形を新しく作り仕様として書くことになり、issue #844 の疑いと同じ原因を残す（原則 7・§10.1 に反しうる）。C（後続スライスへ送る）は、main に前からある取り残しではなくこのスライスが新しく作る経路の穴なので loop-guard §4.3 の引き継ぎに当たらず、穴を残したまま入れることになる（原則 7 に反しうる）。後続 `audit-yield-deferred-failure-acked-terminal` の原因（journal が Terminal を append 済み）とも別である。

### Slice 6: VM conformance

- Charge opcode、StableError、FunctionId、host boundary、transaction、audit semantic eventをtreeと一致させる
- differential matrix/fuzzを通し、既知非適合が0件になったcommitでのみexperimental flagを外す

#### fix-vm-builtin-call-lowering 実装スライス（builtin 名の呼び出しの lowering を panic せず線形にする）

> 状態: **未実装**（設計のみ）。issue #292（kamonabe、仕分け「受け入れ」）から作った `fix` スライス。§4.8（この設計 PR で追加）と §2.1 の適合方針、[言語仕様](language-spec.md)「コンテキスト依存組み込み関数の呼び出し順序」を VM で満たす。

設計時点（main `b1b72cc`）の事実:

- builtin 名（`builtin_registry` の public builtin。`print` を除く）の呼び出しで、名前が local・upvalue に解決できないとき、Compiler（`src/compiler.rs` の `Expr::Call`）は `JumpIfGlobalDefined(name)` で分岐し、builtin 経路（`compile_builtin_call`）と user 経路（`compile_user_call`）の両方を出す。どちらの経路も引数式をそれぞれ compile するため、引数の中に同じ形の呼び出しがあると、その引数の bytecode も 2 つずつ出る。入れ子 k 段で bytecode は 2^k に比例する（再現: `print(abs(abs(…abs(1)…)))` の 16 段で debug build 0.13 秒、20 段で bytecode の heap が 64 MiB を超えて heap 上限エラー。tree は 22 段で 5 ms）。AST 深度上限は 256 なので、上限内の source で compile が実質止まらなくなる。
- builtin 経路の順序: context builtin なら `ValidateBuiltinCall(name, 引数の数, 第1引数が識別子か)`（個数・識別子の検査。失敗すると引数を評価しない）→ 引数 → `CallBuiltin(id, n)`。user 経路の順序: `PrepareCall`（step/depth）→ callee（`GetGlobal`）→ `ValidateCall(n)`（callable/arity）→ 引数 → `Call(n)`。分岐を決めるのは引数を評価する前の 1 回だけである。
- `push` の lowering（`compile_builtin_call` の中）は、`!args.is_empty()` と第1引数が識別子であることだけを確かめて `args[1]` を読むため、`push(xs)` で index 範囲外の panic になる（`ValidateBuiltinCall` はその前に出しているが、panic は compile 時なので届かない）。`pop` の lowering は引数をすべて compile するので panic しないが、引数が 2 個以上でも特別な経路に入る。`len(識別子)`（`LenLocal`）は識別子 1 個だけの形にしか入らない。
- tree は `push(xs)` を「`push の引数個数が一致しません: 期待 2, 実際 1`」の `argument` error（catch できる）にする。

- **実装範囲**:
  - `push` の特別な lowering（`ListPushBinding`）に入る条件を「引数がちょうど 2 個で、第1引数が識別子」にする。`pop` の特別な lowering（`PopUpdate`）に入る条件を「引数がちょうど 1 個で、第1引数が識別子」にする。それ以外の形は汎用の builtin 経路（引数を compile して `CallBuiltin`）へ落とす。どの形でも、先に出す `ValidateBuiltinCall` が、引数を評価する前に tree と同じ `argument` / `builtin_type` error を出す。
  - builtin 名の呼び出しで、1 つの source の引数式の bytecode を 1 回だけ出すようにする。分岐（`JumpIfGlobalDefined`）は今と同じく引数の評価より前の 1 回で決め、経路ごとに違う部分（引数より前の検査と callee の準備、引数より後の呼び出し）だけを 2 つ出し、引数の bytecode は 2 経路で共有する。どちらの経路を通ったかは、引数の bytecode の後の呼び出しで分かるようにする（例: 経路ごとに operand stack の同じ位置へ callee または builtin 経路の印を置き、引数の後の 1 つの命令がそれを見て `CallBuiltin` と `Call` のどちらの処理をするか決める。命令の形は実装 PR で決めてよい。`OpCode` は `unstable-bytecode` feature の下でだけ公開され、安定した公開 API ではない）。`push` の特別な lowering でも、第2引数の bytecode を 2 経路で共有する（builtin 経路は今と同じく binding storage を in-place で書き換え、対象 List を operand stack へ複製しない）。
  - 命令を足す・意味を変える場合は、`src/verifier.rs` の検査（jump 先・stack の深さ）と、不正な bytecode を `internal` error にする VM の防御（[設計ドキュメント](design.md)「2026-08-28: VMの内部不変条件をinternal errorへ置換（AUD-023）」、`tests/defensive_vm.rs`）を同じ PR で対応させる。
- **変えないもの**: 観測結果。出力、error の kind・message・行、catch できるかどうか、評価順と side effect 順、fuel・step の消費、heap / peak_heap（REV-015 Slice 6 の `push` の in-place 課金を含む）、REPL・import・後から宣言した同名 global を user binding として優先する規則（`JumpIfGlobalDefined` の判定位置）。tree は変えない。
- **範囲外**:
  - ループの外の `break` / `continue` を VM が compile error にする件（issue #292 の補足）。設計時に再現を確かめた（`print(1)` の次の行に `break` を置くと、tree は `1` を出してから runtime error、VM は何も出さず error。`if false` の中に置くと tree は最後まで実行し、VM は script 全体を拒否する）。触る仕組みが別（ループ制御の lowering）で、`try` の中で catch できるかを言語仕様が決めていない（tree は catch しない）ため、別スライス `fix-vm-loop-control-outside-loop`（`todo`）にした。
  - `print` の lowering（予約 token で、経路は 1 つ）。
  - local・upvalue に同名の binding がある呼び出し（今も user 経路だけを出す）。
  - VM の命令数で止める watchdog の上限値。命令の並びが変わるため、watchdog が数える命令数は変わり得るが、watchdog は fuel から独立した停止性の backstop で、fuel・step の消費は変えない（[次期意味論・実装決定](semantic-decisions.md) §17.7）。
- **不採用案**:
  - compile 時に bytecode の大きさの上限を置き、超えたら制御された error で止める: §4.8 の 3 項目めに反する（tree が実行できる script を VM だけが拒否する）。manifesto 原則 5。
  - プログラム全体に同名の global 定義・import が無いときだけ builtin 経路だけを出す: 同名の global を書いた script では今と同じく 2^k に増える。REPL で後の入力が同名の関数を定義した場合、前の入力で定義した関数の中の呼び出しが user binding を優先しなくなり、意味論が変わる。
  - 引数を分岐より前に評価する: builtin 経路の「個数の検査に失敗したら引数を評価しない」と、user 経路の「callee の検査に失敗したら引数を評価しない」（[言語仕様](language-spec.md)「ユーザー定義関数の呼び出し順序」）に反する。
- **決定記録（判断役が選択（PR #317））**: 共有 lowering で命令数が減り、VM の `bytecode_chunk` の課金（64 + 16×命令数 + 32×定数数）が減るため、VM の live_heap / peak_heap の絶対値が減る。これを「変えないもの」の heap / peak_heap の例外として認める（Q1=A）。理由: (1) bytecode を入れ子の深さに線形にするのがこのスライスの目的（§4.8）で、命令数が減れば VM の absolute heap が減るのは必然である。(2) §15.5（PR-6c 線引き）と [実行予算・協調実行仕様](execution-control.md) §5.3 A-1 は、code artifact（VM は `bytecode_chunk`）の heap 数値を engine 固有とし、backend 間で突合するのは課金の有無・向き・release 寿命とする。(3) 「変えないもの」の heap / peak_heap は、`push` の対象 List を複製しないなど課金の向き・構造を変えないことを指す。tree・fuel・bytecode 以外の heap は変わらない。`tests/value_nesting_depth_limit.rs` の VND-AT-05 の VM 期待値は 24260 から 23620 に変えた。採らなかった案: B（`needs-design` で「変えないもの」を設計し直す）— 線形化と VM の heap を 1 byte も変えないことを両立する手が無い。
- **done PR で行う逸脱一覧の更新**: 逸脱一覧の「VM の compile が `push` の引数が 1 個の呼び出し…」の行を削除する。ループの外の `break` / `continue` の行は残す。
- **受入基準**:
  - **VBC-AT-01（引数の個数・形の誤りで panic しない）**: `push(xs)`・`push(xs, 1, 2)`・`push()`・`pop(xs, 1)`・`pop()` と、第1引数が識別子でない `push([1], 2)` を、`let xs = []` の後に置いた script で、VM は panic せず、tree と同じ kind・message・行の error になる。`try` / `catch` で catch でき、catch の後の文が両 backend で同じように実行される。引数に `print` を含む形（例: `push(xs, print("a"), print("b"))`）で、両 backend とも引数を評価しない（出力が無い）。library 経路（`Backend::VmExperimental` の `Engine::compile`）でも compile が panic しない。確かめ方: tree/VM の differential test（`tests/differential.rs` かこのスライスの新しい test file）。
  - **VBC-AT-02（bytecode の量が入れ子の深さに線形）**: `print(abs(abs(…abs(1)…)))` の入れ子 k 段の compile 結果の命令数を k = 1〜200 で測り、隣り合う k の差が k によらず一定である（線形）。`len(str(abs(…)))` のように違う builtin を混ぜた入れ子、`push(xs, push(ys, …))` の入れ子、user 関数の引数の中の builtin の入れ子でも同じく線形である。確かめ方: `src/compiler.rs` の `#[cfg(test)]` の unit test（Chunk の命令数と定数の数を数える）。
  - **VBC-AT-03（深い入れ子を実行できる）**: 入れ子 200 段の `abs`・`str` の混在、`push` の 50 段の入れ子を VM で実行すると、既定の上限の下で tree と同じ出力で完了し、compile と実行が合わせて `cargo test`（debug build）で 10 秒以内に終わる（既存の `tests/contains_budgeted_equality.rs`・`tests/value_nesting_depth_limit.rs` の時間の条件に合わせた。線形性は VBC-AT-02 の命令数で確かめる）。確かめ方: differential test。
  - **VBC-AT-04（user binding の優先と資源の一致）**: 同名の global を、呼び出しより前に宣言した場合・後で宣言した関数から呼ぶ場合・import した場合・REPL の後の入力で定義した場合のそれぞれで、入れ子の builtin 名の呼び出しが tree と同じく user binding を呼ぶ（入れ子の内側と外側で経路が違う混在も含む）。builtin の入れ子と `push` の入れ子で、fuel の消費・heap / peak_heap・出力 byte が tree と一致する。確かめ方: differential test と既存の REPL test の追加ケース。
  - **VBC-AT-05（非破壊と防御）**: 既存の `tests/differential.rs`・golden fixture・`tests/defensive_vm.rs`・REV-015 Slice 6 の `push` の peak_heap parity test（`tests/scaling.rs` の `push_peak_heap_has_no_full_clone_spike_across_engines`）が無改変で緑。足した・意味を変えた命令について、`src/verifier.rs` が compiler の出力を受け入れ、手組みの不正な Chunk（stack の不足・印の位置の誤り）を VM が panic せず `internal` error にする。確かめ方: `tests/defensive_vm.rs` と verifier の unit test への追加。
- **想定の変更規模**: `src/compiler.rs` 約 60〜120 行（`push` / `pop` の条件、builtin 名の呼び出しの共有 lowering）、`src/vm.rs` 約 40〜80 行（経路の印と引数の後の呼び出し）、`src/opcode.rs`・`src/verifier.rs`・`src/chunk.rs` 合わせて約 20〜40 行。合わせて約 120〜240 行。テストは unit test と differential test で約 250〜400 行。触る仕組みは VM の builtin 名の呼び出しの lowering 1 つ、受入基準は 5 項目。

#### fix-vm-loop-control-outside-loop 実装スライス（ループの外の `break` / `continue` を VM でも到達時の runtime error にする）

> 状態: **未実装**（設計のみ）。issue #292（kamonabe、仕分け「受け入れ」）の補足から作った `fix` スライス。[言語仕様](language-spec.md)「break / continue」の「ループの外で使うとランタイムエラー」と、§2.1 の適合方針（tree が規範）・§4.8 の 1 項目め（compile は失敗せず、到達したときに tree と同じ runtime error を出す bytecode を生成する）を、VM のループ制御の lowering で満たす。catch の扱い（下の Q1）は、この設計 PR の「判断の候補」で判断役が A を選んだ（PR #328）。下の実装範囲と受入基準はこの選択で書いており、選んだ規則は言語仕様「break / continue」にも書いた。

設計時点（main `882e093`、debug build の CLI）の事実:

- VM の Compiler（`src/compiler.rs` の `compile_break` / `compile_continue`）は、`self.loops` が空のとき `TsumugiError::break_outside_loop` / `continue_outside_loop` を compile error として返す。`self.loops` は関数・lambda の本体ごとに空から始まるので、ループの中で定義した関数の本体にある `break` もループの外として扱う（tree と同じ）。compile error なので、到達しない分岐にあっても script 全体を実行前に拒否し、それより前の文の出力も出ない。import した module のトップレベルにある場合も、import 元の script を 1 文も実行しない。
- tree（`src/eval.rs`）は `break` / `continue` を制御の信号（`EvalResult::Break` / `Continue`、driver の `FlowSignal`）として外へ伝える。同じ関数本体の中の `try` はこの信号を catch しない（`try` の handler を外して通り抜ける。`catch` ブロックの中にあっても同じ）。信号がループに会わずに関数本体・callback 本体・トップレベル（module のトップレベルを含む）の境界まで来たとき、その境界で `control_flow` の runtime error（message は [言語仕様](language-spec.md)「エラーの kind とメッセージ（正本）」の `control_flow` の行、行は `break` / `continue` の文の行）にする。関数の境界で作った error は、その関数の Call frame を畳んだ後に作るので、ふつうの runtime error として呼び出し元の `try` で catch できる。
- 再現（`--vm` と tree の比較）:

| script | tree | VM（今） |
|---|---|---|
| `print(1)` の次の行に `break` | `1` を出してから `2行目: break はループの中でのみ使用できます`、終了コード 1 | 何も出さず同じ message、終了コード 1 |
| `if false` の中に `break`、その後に `print("done")` | `done`、終了コード 0 | 実行せず error |
| トップレベルの `try` の中に `break`、`catch` で `print("caught")` | catch しない。同じ error で終了 | 同じ message（compile error） |
| `fn f()` の本体に `continue`、トップレベルで `try f() catch e print("caught: " + e) end` | `caught: continue はループの中でのみ使用できます` を出して続行 | 実行せず error |
| `fn f()` の本体の `try` の中に `break`、`for` の中で `f()` を呼ぶ | `f` の中の `catch` は動かず、`3行目: …` で終了（呼び出し元のループも抜けない） | 同じ message（compile error） |
| ループの中で定義した lambda の本体に `break`、ループの中の `try` で呼ぶ | 呼び出し元の `try` が catch して続行 | 実行せず error |
| `fn g()` に `break`、`fn f()` が `g()` を呼び、トップレベルで `f()` | `2行目: break…` の後の call trace は `in f() (7行目)` だけ（`g` の frame を畳んでから error を作るため、`g` の行が入らない） | 実行せず error |
| `map` の callback の lambda 本体に `break` | callback の境界で `3行目: …` | 同じ message（compile error） |
| import した module のトップレベルに `break` | import 元の `print` と module の `print` を出してから error | 何も出さず error |

- **決定記録（判断役が選択（PR #328））: ループの外の `break` / `continue` を `try` で catch できる範囲（Q1=A）。** 設計時点の [言語仕様](language-spec.md)は「ランタイムエラー」とだけ書き、`control_flow` を catch できる種別に挙げるが、同じ関数本体の `try` で catch できるかを決めていなかった（§2.1 の優先順位 1 の [次期意味論・実装決定](semantic-decisions.md) にも無い）。選んだ規則: tree の今の観測結果を規則にする。同じ関数本体（トップレベル・module のトップレベルを含む）の `try` は catch せず（handler を外して通り抜ける。`catch` ブロックの中でも同じ）、関数・callback 本体の境界で文の行の `control_flow` の runtime error になり、呼び出し元の `try` は catch できる。VM をこれに合わせ、言語仕様「break / continue」に書き足した。理由: (1) manifesto 原則 5（backend ごとに意味論・エラーを変えない）と「一貫した意味論 > backend 固有の最適化」、§2.1（tree が規範）・§4.8 の 1 項目め。(2) spec と tree が矛盾しているのではなく spec が決めていない範囲なので、§2.1 の「tree の bug を無条件に仕様へ昇格しない」には当たらない。(3) ループの中の `break` が `try` に catch されずに抜ける既存の決定（`try_break_continue` fixture）と同じ「制御の信号は `try` を素通りする」扱いで一貫する。(4) 変更は VM の lowering 1 つで tree と既存 fixture を変えず（原則 8）、tree との differential test で検証できる（原則 9）。採らなかった案: B（文の位置で error を出し、同じ関数本体の `try` でも catch できる）— tree と VM の両方を変える言語挙動の変更で `fix` スライスの範囲を超え、ループの中の `break` は catch せずループの外だけ catch する形になって既存の決定と一貫しない。`control_flow` が catch 可能種別であることは A でも呼び出し元の `try` で満たされる。C（関数の外の `return`（AUD-043）と同じく parse 時のエラー）— 言語仕様の目標（ランタイムエラー）を変え、到達しない `break` を含む script を両 backend で拒否するようになる。採るなら目標を変える別の issue で扱う。

- **実装範囲**:
  - `compile_break` / `compile_continue` は、囲むループが無いときも compile error を返さず、到達したときに次の順で動く bytecode を出す: (1) 同じ関数本体（トップレベルを含む）の中で、その文を囲んでいる `try` の handler をすべて外す（ループの中の `break` が `LoopState.try_depth` の数だけ `TeardownTry` を出すのと同じ考え方。ループの外では関数本体ごとの `try` の深さを Compiler が数える）。(2) `break_outside_loop` / `continue_outside_loop`（文の行）の runtime error を出し、ふつうの runtime error と同じく frame を巻き戻す。こうすると、同じ関数本体の `try` は catch せず、関数の境界の外（呼び出し元・callback を呼んだ builtin の呼び出し元）の `try` は catch でき、トップレベルでは未捕捉の error になる。
  - error の行と call trace を tree と揃える。tree は error を作る前に、`break` を含む関数の Call frame を畳むため、trace にその関数の行が入らない（上の表）。VM は、error を出す命令で今の frame を trace に積まない、または frame を 1 段畳んでから error を出す（どちらにするか・命令の形は実装 PR で決めてよい。`OpCode` は `unstable-bytecode` feature の下でだけ公開され、安定した公開 API ではない）。トップレベル（frame が 1 段）では trace を付けない。
  - 命令を足す・意味を変える場合は、`src/verifier.rs` の検査と、不正な bytecode を `internal` error にする VM の防御（`tests/defensive_vm.rs`）を同じ PR で対応させる。
- **変えないもの**: tree の挙動（このスライスは VM だけを tree に合わせる）。ループの中の `break` / `continue` の bytecode と、その fuel・step の課金（back-edge はループ文の行、`try_break_continue` fixture の TeardownTry）。error の kind・message（正本表の `control_flow` の 2 行）。到達しない `break` / `continue` が fuel・heap を消費しないこと（error を出す命令は到達したときだけ動く）。REPL で未捕捉の error になった入力は、その入力の language-state を rollback する（AUD-024。VM は今は compile error で 1 文も実行しないので、rollback の対象が新しく生まれる）。
- **範囲外**:
  - ループの外の `break` / `continue` を、関数の外の `return`（AUD-043）と同じく parse 時のエラーにする案。言語仕様「break / continue」の目標（ランタイムエラー）を変える言語挙動の変更で、tree も変わる。issue #292 の期待は「tree と同じ」で、このスライスでは扱わない（下の不採用案）。
  - tree の call trace の欠け（`break` を含む関数の行が trace に入らない）を直すこと。直すなら tree と VM の両方の変更になり、別の issue で扱う。このスライスでは VM を今の tree に合わせる。
  - ループの中の `break` / `continue` の lowering、`try` の lowering の他の部分。
- **不採用案**:
  - compile error のまま残し、tree を compile 時の拒否に合わせる: tree が実行できる script を拒否する方へ変えることになり、言語仕様「ループの外で使うとランタイムエラー」と §4.8 の 3 項目めに反する。
  - parse 時の静的エラーにする（AUD-043 の `return` と同じ）: 上の範囲外のとおり、言語仕様の目標を変える。判断にかけるなら manifesto の原則に照らして別の issue で扱う。
- **done PR で行う逸脱一覧の更新**: 逸脱一覧の「VM の compile が、ループの外の `break` / `continue` を compile error にする」の行を削除する。
- **受入基準**:
  - **VLC-AT-01（到達しなければ実行が続く）**: `if false` の中・呼ばない関数の本体・error が起きない `try` の `catch` ブロックの中にループの外の `break` / `continue` を置いた script を、VM が compile error にせず最後まで実行し、出力・終了コード・fuel・step が tree と一致する。library 経路（`Backend::VmExperimental` の `Engine::compile`）でも compile が成功する。確かめ方: tree/VM の differential test（`tests/differential.rs` かこのスライスの新しい test file）。
  - **VLC-AT-02（到達したら tree と同じ runtime error）**: トップレベル・`if` の中・関数本体・lambda 本体・`map` などの callback 本体・import した module のトップレベルで、ループの外の `break` / `continue` に到達したとき、VM はそれより前の文の出力を出してから、tree と同じ kind・message・行・call trace・終了コードの error になる。`fn g` に `break`・`fn f` が `g()` を呼ぶ形の call trace を含む。確かめ方: CLI の paired test（tree と `--vm` の stdout・stderr・終了コードの比較）と differential test。
  - **VLC-AT-03（catch できる範囲が tree と同じ）**: 同じ関数本体（トップレベルを含む）の `try` の中・`catch` ブロックの中・入れ子の `try` の中の `break` / `continue` を、その `try` が catch しない。関数の境界の外の `try`（呼び出し元・callback を呼んだ builtin の呼び出し元）が catch でき、`e["type"]` が `control_flow`、`e["line"]` が文の行で、catch の後の文が両 backend で同じように実行される。外した handler が残って後の error を誤って catch しない（`try` の中で `break` に到達して catch された後に、別の error を起こす）。確かめ方: differential test と golden fixture（tree・VM の両方で実行される fixture）。
  - **VLC-AT-04（REPL と既存挙動）**: REPL で、ループの外の `break` を含む入力が、それより前の出力を出してから error になり、その入力が加えた binding を rollback し、次の入力が両 backend で同じように続く。既存の `error_break_outside_loop`・`error_continue_outside_loop`・`try_break_continue`・`break_continue` fixture、`tests/differential.rs`・`tests/defensive_vm.rs` が無改変で緑。足した・意味を変えた命令について、`src/verifier.rs` が compiler の出力を受け入れ、手組みの不正な Chunk を VM が panic せず `internal` error にする。確かめ方: REPL の paired test、既存 test、verifier と `tests/defensive_vm.rs` への追加。
- **想定の変更規模**: `src/compiler.rs` 約 30〜60 行（ループの外の `break` / `continue` の lowering、関数本体ごとの `try` の深さ）、`src/vm.rs` 約 20〜50 行（error を出す命令と trace の扱い）、`src/opcode.rs`・`src/verifier.rs`・`src/chunk.rs` 合わせて約 10〜30 行。合わせて約 60〜140 行。テストは differential test・CLI の paired test・fixture・verifier で約 200〜350 行。触る仕組みは VM のループ制御の lowering 1 つ、受入基準は 4 項目。

#### fix-vm-for-hidden-locals 実装スライス（VM の `for` の隠しローカルをスクリプトの名前から見えなくする）

> 状態: **未実装**（設計のみ）。issue #365（kamonabe、仕分け「受け入れ」）から作った `fix` スライス。[言語仕様](language-spec.md)「名前の可視性と解決時期」（この設計 PR で、`for` が内部で持つ状態はスクリプトの名前から読み書きできないことを書き足した）と、§2.1 の適合方針（tree が規範）を、VM の `for` の lowering で満たす。

設計時点（main `69ab342`、debug build の CLI）の事実:

- VM の Compiler（`src/compiler.rs` の `compile_for`）は、反復列と位置を `add_local("__collection__")`・`add_local("__index__")` で名前付きの local slot に置く。名前の解決（`resolve_local`・`resolve_upvalue`、子の Compiler へ渡す `build_ancestor_vars`、子の祖先の upvalue を親が確保する `resolve_child_upvalues` の `ensure_upvalue_for_ancestor`）は local の名前を区別なく引くので、ループ本体と、本体の中で作った関数・lambda から、この 2 つの名前で slot を読み書きできる。`__index__` も `__collection__` も字句解析では通常の識別子である（`_` で始まる英数字の並び）。
- tree（`src/eval.rs`）は反復列と位置を frame（`FrameKind::For`）に持ち、名前の binding を作らない。
- 名前を引く compiler 内部の local は、ほかに lambda の slot 0 の `<lambda>` があるが、`<` を含むので識別子として書けず、スクリプトから引けない。非公開 builtin の `__pop_update` は、両 backend とも `未定義の変数または関数: __pop_update` になる（差は無い）。
- 再現（`--vm` と tree の比較。tree の error は終了コード 1）:

| script | tree | VM（今） |
|---|---|---|
| `for x in ["a", "b"]` の本体で `print(__index__)` | `2行目: 未定義の変数または関数: __index__` | `0`・`1` を出して終了コード 0 |
| 本体で `print(__collection__)` | 同じく `未定義の変数または関数: __collection__` | 反復列 `[1, 2]` を 2 回出す |
| 本体で `print(x)` の後に `__index__ = 3`（要素 4 個） | `a` を出してから `3行目: 未定義の変数に代入: __index__` | `a` だけ出して終了コード 0（反復を飛ばす） |
| 本体で `__collection__ = [9, 9, 9]` の後に `print(x)` | `2行目: 未定義の変数に代入: __collection__` | `1`・`9`・`9`（反復列を差し替える） |
| 本体で `__collection__ = 5` | 同じく代入の error | `1行目: len の第 1 引数は List/Str/Dict である必要があります: Int`（`for` の行の、script に無い操作の error） |
| 本体で `__index__ = -5` の後に `print(x)` | 代入の error | `1` を出してから `1行目: List のインデックスが範囲外です: -4 (長さ: 2)` |
| 本体で `try print(__index__) catch e print(e["type"]) end` | `name` を 2 回 | `0`・`1`（catch しない） |
| 本体の lambda が `__index__` を返し、本体で呼ぶ | `未定義の変数または関数: __index__` と `in <lambda>() (3行目)` | `0`・`1` |
| 関数の中の `for` の本体の lambda が `__collection__` を返す | 同じく未定義名の error と trace | `[1]` |
| `let __index__ = 10` の後の `for` の本体と `for` の後で `print(__index__)` | `10` を 3 回 | `0`・`1`・`10`（利用者の binding を隠す） |
| `fn g()` の中で `let __index__ = 10` の後の `for x in [1]` の本体で、lambda `m` の中の lambda `c`（`return __index__`）を `m` から呼んで出す（2 段の入れ子。PR #441 のレビューで追加） | `10` | `0`（`m` の `ensure_upvalue_for_ancestor` が隠しローカルを捕捉する） |
| ループ変数の名前が `__index__`（`for __index__ in [7, 8]`） | `7`・`8` | `7`・`8`（差なし。ループ変数の slot が後に積まれるため） |

- **実装範囲**:
  - `compile_for` が反復列と位置のために作る 2 つの local を、スクリプトの名前の解決（`resolve_local`・`resolve_upvalue`・`build_ancestor_vars`・`ensure_upvalue_for_ancestor`（`resolve_child_upvalues` から呼ばれ、`enclosing_locals` を名前で引く）を通る、読み・代入・upvalue の捕捉のすべて。2 段以上の入れ子の関数・lambda の捕捉を含む）から引けないようにする。slot の番号・`GetLocal` / `LenLocal` / `IndexLocal` / `SetLocal` で slot を直接指す今の lowering は変えない。引けなくする方法（識別子として字句解析できない名前にする、`Local` に「名前で引かない」印を持たせる、など）は実装 PR で決めてよい（compiler の内部で、公開 API・bytecode の形を変えない）。
  - 結果として、本体（入れ子の関数・lambda を含む）の `__index__` / `__collection__` は、ほかの名前と同じく、外側に利用者の binding があればそれに、無ければ global に解決され、どちらも無ければ tree と同じ `name` の runtime error（`未定義の変数または関数` / `未定義の変数に代入`）になる。
- **変えないもの**: tree の挙動（このスライスは VM だけを tree に合わせる）。この 2 つの名前を書かない script の bytecode（命令列・定数・local の数）と、その出力・fuel・step・heap / peak_heap。`for` の反復の課金（execution-control §5.2・§5.3、`tests/for_iter_charge.rs`・`tests/for_iter_copy_order.rs`）、反復ごとに新しいセルへ bind するループ変数の規則（言語仕様「ブロックスコープ」）。
- **範囲外**:
  - `_` で始まる名前を予約語にする・識別子として禁じること。言語仕様の字句の目標を変える言語挙動の変更で、tree も変わる。issue #365 の期待（tree と同じく未定義になる）はこのスライスで満たせる。
  - 非公開 builtin（`__pop_update` など）の名前。設計時点で両 backend とも未定義名になり、差が無い。
  - `while` の lowering、`for` の反復列の作り方（`ToIterList`）と課金。
- **不採用案**:
  - 隠しローカルを tree にも作り、両 backend で読めるようにする: 処理系の内部状態を言語の名前として公開することになり、スクリプトが反復の位置・反復列を書き換えて `for` の意味を変えられる（上の表の VM の動き）。言語仕様「ループ」の `for` の目標（各要素を順に bind する）に無い挙動で、manifesto 原則 8（小さく理解可能な中核）にも沿わない。
  - parser で `__` で始まる識別子を拒否する: 上の範囲外のとおり言語挙動の変更で、既存の script（`let __index__ = 10` など、tree で今動くもの）を両 backend で拒否するようになる。
- **done PR で行う逸脱一覧の更新**: [言語仕様](language-spec.md)の逸脱一覧の「`--vm` 版の `for` が、反復列と位置を `__collection__` / `__index__` という名前の…」の行を削除する（本書の逸脱一覧には行を置いていない）。
- **受入基準**:
  - **VFH-AT-01（読めない）**: トップレベル・関数本体・入れ子の `for`・本体の中の lambda と関数（upvalue の捕捉）・本体の lambda の中の lambda（2 段の入れ子。`ensure_upvalue_for_ancestor` を通る捕捉）・関数の中の `for` の本体の lambda で、`__index__` / `__collection__` を読むと、VM が tree と同じ kind・message・行・call trace・終了コードの `name` error になり、それより前の出力も一致する。本体の `try` で catch でき、`e["type"]` が `name` で、catch の後の文が両 backend で同じように実行される。確かめ方: tree/VM の differential test（`tests/differential.rs` かこのスライスの新しい test file）と CLI の paired test（tree と `--vm` の stdout・stderr・終了コードの比較）。
  - **VFH-AT-02（書けない）**: 本体（入れ子の lambda を含む）で `__index__` / `__collection__` へ代入すると、VM が tree と同じ `未定義の変数に代入` の error になり、反復の回数・順序が変わらない（上の表の `__index__ = 3`・`__collection__ = [9, 9, 9]`・`__collection__ = 5`・`__index__ = -5` の各形で、出力・error・終了コードが tree と一致する）。確かめ方: differential test と CLI の paired test。
  - **VFH-AT-03（利用者の同名 binding を隠さない）**: `__index__` / `__collection__` をトップレベルの `let`・関数の local・関数から読む global・ループ変数の名前（`for __index__ in …`）・入れ子の `for` の外側のループ変数として宣言した script で、`for` の本体・本体の lambda・本体の lambda の中の lambda（2 段の入れ子）・`for` の後の読み書きが tree と同じ値を返す（上の表の `let __index__ = 10` は `10` を 3 回、`fn g()` の 2 段の入れ子は `10`）。VM の REPL で、前の入力で宣言した `__index__` を後の入力の `for` の本体で読んでも tree と同じ値になる。確かめ方: differential test と REPL の paired test。
  - **VFH-AT-04（非破壊）**: この 2 つの名前を書かない `for`（List・Dict・Str、`break` / `continue`、入れ子、本体でのクロージャの作成）の compile 結果の命令列・定数・local の数が変わらない。既存の `tests/differential.rs`・golden fixture・`tests/for_iter_charge.rs`・`tests/for_iter_copy_order.rs`・`tests/defensive_vm.rs`・`tests/scaling.rs` が無改変で緑。確かめ方: `src/compiler.rs` の `#[cfg(test)]` の unit test（代表の `for` の Chunk を変更前の命令列と比べる）と既存 test。
- **想定の変更規模**: `src/compiler.rs` 約 5〜30 行（隠しローカルの作り方と名前の解決の 4 か所）。合わせて約 5〜30 行。テストは differential test・CLI と REPL の paired test・compiler の unit test で約 150〜250 行。触る仕組みは VM の `for` の隠しローカルの名前の解決 1 つ、受入基準は 4 項目。

#### VM parity フェーズのスライス分割

> 状態: 設計のみ（本小節と次の小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。

issue #525（kamonabe、仕分け「受け入れ」、「優先」）と[開発ループ手順書](loop-runbook.md) §6.7 の「tree と VM の差分をなくすフェーズ」を、本節 Slice 6（VM conformance）に置く。理由: 冒頭の未実装範囲の「VM 適合 gate のうち audit 以外（全規範 fixture の differential matrix、limit 境界・REPL 継続・pause/resume の差分 0 件の CI gate、fuzz gate）」と「VM の audit triple 対応」が、どちらも Slice 6 へ延期と記録されており、§2.1 の VM の適合条件（全規範 fixture で value・error・context commit・side effect・fuel が tree と一致、既知非適合 0 件）もここが正本だからである。execution-control・embedding-api の側にも VM の差（fuel・heap・`Engine::run` の backend）が書かれているが、フェーズの入口は 1 つにして、各スライスの小節から該当の spec を参照する。

- フェーズのスライスは、`slices.toml` で `parent = "VM parity"`（[ロードマップ](roadmap.md)「ステータス一覧」の `VM parity` の行）のものと、`audit-vm-triple`（VM の監査の配線、`parent = "Phase 6 残"` のまま）である。
- 最初は網羅的な差分テストで、`vm-parity-diff-a` と `vm-parity-diff-b` の 2 つに分ける（下の表）。以降のスライスは、差分テストの「既知の差分一覧」の項目を減らすもので、`vm-parity-diff-a` の done の後に一覧の中身を見て設計役が切る（項目ごと、または同じ原因の項目の組ごと）。
- フェーズのスライスには[開発ループ手順書](loop-runbook.md) §14.1 の行数・仕組みの数・受入基準の数の上限を当てず、1 回の実装（§14.3 の 90 分、実装役は Opus）で終わる量に割る（§6.7「大きさ」）。
- フェーズの終わり（フェーズのスライスがすべて done で既知の差分一覧が 0 件）の設計 PR で、§2.1 の VM の `experimental` を外すかを判断の候補にする（issue #525）。

| スライス | 範囲 | 依存 | 受入基準 |
|---|---|---|---|
| vm-parity-diff-a | 差分テストの土台（実行器・軸ごとの比較・既知の差分一覧と CI gate）、書き換えの種類 × 変数の置き場所の matrix、REPL 継続、print だけで動く fixture | — | VPD-AT-01..06 |
| vm-parity-diff-b | 残りの fixture（fs・env・stdin・clock・import の capability が要るもの）を同じ軸で比べる。全 fixture の stdout・stderr・終了コードの byte 比較（tree と `--vm` の CLI を直接比べる） | vm-parity-diff-a | b の設計 PR で採番 |

割り方の理由: 1 本にまとめると、94 本の fixture のうち capability の要る 26 本（`import`・fs builtin・`env`・`input`・`now` を使うもの、設計時点の main `a527274` で数えた）のために、in-process の tree と VM の両方へ fs の sandbox・env・stdin・import resolver を渡す実行器を作る作業が加わる。これは `tests/differential.rs` の `link_import_graph` と `tests/integration.rs` の CLI 実行器の両方を読み合わせる作業で、土台・matrix・一覧の初期化（差を 1 つずつ見て項目にする）と合わせると 90 分に収まらない見込みである。a は print だけの capability で閉じる範囲に絞り、一覧の形と gate を先に main へ入れる。b は a の実行器を使って fixture を足すだけになる。a の中で一覧の初期化に時間がかかりすぎる場合（差が多い）は、項目の説明を短くしてよいが、差を一覧に入れずに通すことはしない。

追記（kamonabe の決定、回答箱 #492 の要確認 3 への回答 A: https://github.com/kamonabe1927/Tsumugi/issues/492#issuecomment-7247382754 。要確認 3: https://github.com/kamonabe1927/Tsumugi/issues/492#issuecomment-7247070444 。loop:drift #570 の D-155）: 既知の差分一覧（`tests/vm_parity.rs` の `KNOWN_DIFFS`）は、フェーズの入口で測った「今ある差」を CI の gate に載せて減らしていくためのもので、build の拒否を外すなどして新しく公開する差を足すためのものではない（audit-vm-slice-fuel-a の小節の決定記録 Q1=A（PR #562）の記述を正とする）。新しく公開する経路で tree と違う観測が出るなら、その差を同じスライスで消すか、拒否を残して公開しない（[マニフェスト](manifesto.md) 原則 5。[開発ループ手順書](loop-runbook.md) §6.7 のフェーズの目的は差をなくすこと）。audit-vm-triple-c の決定記録 Q1=A（PR #556、実装 #557）が足した KD-5（中くらいの queue の上限で `Yielded`/`Resumed(AuditBackpressure)` の位置が tree と VM でずれる）はこの形に当たらないが、#556・#557 は取り消さずに残し、KD-5 を消す fix のスライス `fix-audit-vm-heap-queue-kd5`（todo、`parent = "VM parity"`）をフェーズの次の作業にする。理由（要確認 3 の A）: VM は experimental（§2.1）で差は CI の gate に載っており、約 1,700 行の実装と、それを前提にした後続の設計（#562 は #557 の共有型を使う）を戻すより、差をなくすほうが §6.7 のフェーズの目的に沿う。#556 だけの取り消しは #557 と衝突し、loop-guard §4.4 の 1 本の取り消しの形に入らない。採らなかった案: B（#556・#557 をまとめて取り消し audit-vm-triple-c を `blocked` に戻す）、C（KD-5 も残し、#556 の Q1=A を正にする。原則 5 の疑いが残る）。KD-5 の消し方（tree と VM で queue に入る event をどう揃えるか）は fix のスライスの設計 PR で決める。設計の順（判断役が選択（PR #571）。レビュー 4780246 の指摘 1 を Q1 とし Q1=A）: `fix-audit-vm-heap-queue-kd5` は、kamonabe の回答（要確認 3 の A: https://github.com/kamonabe1927/Tsumugi/issues/492#issuecomment-7247382754 ）により、[開発ループ手順書](loop-runbook.md) §6.2 の 6 の組の順によらず、フェーズの `todo` の中で先に設計する。理由: このスライスは `すり抜け` の印も §6.3 の表の「該当」も無いので、組の順では 3 の組になり、2 の組の `audit-vm-block-end-boundary`（order 75）が先に設計される。order 69 だけでは回答の「KD-5 を消す fix をフェーズの次の作業にする」が実現しないため、kamonabe の個別の指示を目印として残す（手順書 §6.2・§6.3 の規則は変えない。§6.3 の「すり抜け」の基準には当たらないので `すり抜け` の印とは別である）。採らなかった案: B（規則どおり audit-vm-block-end-boundary を先にする）は回答の「次の作業にする」から外れる。C（id から `fix-` を外して 2 の組に入れる）は §12.3 の「足す fix スライスの id は fix- で始める」と §6.3 の接頭辞による区別に反する。audit-vm-triple-c の決定記録 Q1 の採らなかった案 C（`HeapBytes` の `BudgetCharged` を両方の queue の計上から外す）は、同じ記録がマニフェストに反しうるとした（原則 1・原則 3）。

#### vm-parity-diff-a 実装スライス（tree と VM の網羅的な差分テストの土台と、既知の差分一覧の CI gate）

> 状態: **未実装**（設計のみ）。issue #525 から作ったフェーズの最初のスライス。§2.1 の適合方針（tree が規範）と §15.5 の tree/VM differential のうち、value・error・出力・fuel・budget の各カウンタ・REPL 継続を、今の VM が通らない差も含めて機械で数えられるようにする。差を直すのはこのスライスの範囲ではない。

設計時点（main `a527274`）の事実:

- `tests/differential.rs` は、宣言した fixture（source と上限の組）を in-process の tree（`Evaluator`）と VM（`Compiler` + `Vm`）で流し、`TsumugiError` の全 field と、`BudgetUsage` のうち engine 間で不変な軸（I/O の counter・string/source/import の count・per-item peak）を exact に、`committed.fuel` を F-1 以降 exact に、`live_heap_bytes` / `peak_heap_bytes` を向き・符号だけで比べる（§15.5 の PR-6c の注記）。比べるのは個別に書いた fixture だけで、`tests/fixtures/*.tsg` の全件ではない。
- `tests/integration.rs` は `tests/fixtures/*.tsg`（94 本）を CLI の tree と `--vm` の両方で流すが、比べる相手は期待ファイル（`.expected` など）で、fuel・budget・`TsumugiError` の field は見ない。VM だけの期待ファイル（`.vm`）は設計時点で 0 本である。
- heap は engine 間で数値を比べないため、COW の複製の回数の差（issue #502・#510・#517）は、どの検査にもかからずに残っていた。fix-cow-copy-parity 系の test（`tests/cow_copy_journal.rs` ほか）は、同じ engine の中で「操作をした script」と「しない script」の peak の差を取り、List body の大きさと比べて複製を見つけている。
- `Engine::run`（`src/embedding.rs`）と `Engine::execute`（`src/engine.rs`）は backend を見ず、`VmExperimental` の engine でも tree 評価器で実行する（[組み込みAPI仕様](embedding-api.md)の逸脱一覧の行、延期先は E9 の残り）。`ExecutionContext` を使う VM の経路は無い。

- **実装範囲**:
  - 新しい test file `tests/vm_parity.rs`（名前は実装 PR で変えてよい）に、1 つのケース（source、または REPL の入力の列）を tree と VM で流して、次の軸ごとに比べる実行器を置く。tree は `Evaluator`（単発は `run`、REPL は `run_repl_submission` と据え直し）、VM は `Compiler` + `Vm`（単発は `Vm::new(...).run()` と root source の `charge_link_graph`、REPL は `Vm::new_repl` と `compile_repl_line` / `run_repl_chunk`）で、`tests/differential.rs` の `run_tree_single` / `run_vm_single` / `tree_usage_per_input` / `vm_usage_per_input` と同じ入口を使う（共有したいなら `tests/support/` に移してよい。既存の test の期待は変えない）。capability は print だけ（`tests/differential.rs` の `print_capabilities` と同じ）。
    - **値**: 各ケースは観測したい値を `print` で出す。出力の比較で値を比べる。
    - **error**: terminal の `TsumugiError` の全 field（kind・message・line・call trace）を exact に比べる。compile error も含む。
    - **出力**: 出力の byte 列を比べる。in-process で byte 列を取れない engine があれば、I/O の counter（`output_calls`・`output_bytes`）の exact 一致で代え、byte 列の比較は vm-parity-diff-b の CLI 比較に任せる（どちらにしたかを test の冒頭に書く）。
    - **fuel**: `committed.fuel` を exact に比べる（F-1 以降の規則）。REPL は入力ごとの値を比べる。
    - **budget の各カウンタ**: `BudgetUsage` の `committed` と `reserved` の各 counter（fuel 以外）と `peaks` を exact に比べる。`live_heap_bytes` / `peak_heap_bytes` は、同じ engine の中で「操作をしたケース」と「操作をしない基準のケース」の peak・live の差を取り、その差を engine 間で exact に比べる（code artifact の分は差で打ち消す。`tests/cow_copy_journal.rs` と同じ方法）。基準のケースを持たない fixture は、今の `tests/differential.rs` と同じ向き・符号の比較にとどめる（下の Q3=A）。
    - **REPL 継続**: 入力の列を 1 つの session で流し、入力ごとに上の各軸を比べる。error になった入力の後の入力で、前の入力の binding の値と、error の入力の途中の書き換えが残らないこと（rollback）を、両方の engine で比べる。
  - **書き換えの種類 × 変数の置き場所の matrix** を、生成するケースとして持つ。
    - 書き換えの種類: `push`、`pop`、List の index 代入、Dict の index 代入（既存 key・新しい key）、`for` の反復（本体で反復中の List・Dict を書き換えるものと、書き換えないもの）。値の持ち方は、一意に持っている値と、別の変数と共有している値（`let b = a` の後に `a` を書き換える）の 2 つ。
    - 変数の置き場所: トップレベルの local、関数の local、upvalue（関数の中の lambda が外の変数を書き換える。1 段と 2 段の入れ子）、REPL の前の入力で宣言した変数、`Engine::run` / `Engine::execute` の `ExecutionContext` に前の実行で残った変数。
    - 各ケースは、書き換えた後の値（共有した側の値を含む）を出し、上の全軸を比べる。heap は上の「基準のケースとの差」の方法で比べ（各ケースに、書き換えをしない基準のケースを対で持つ）、COW の複製の回数の差を見つけられるようにする。
    - `Engine::run` の context の置き場所も matrix に入れる。tree は `Engine::run` / `Engine::execute` の `ExecutionContext` で流し、VM は経路が無いので「経路なし」として、置き場所ごと 1 項目（「VM に `Engine::run` の経路が無い」）を既知の差分一覧に入れる（下の Q1=A）。このスライスでは VM の経路を作らない。
  - **fixture**: `tests/fixtures/*.tsg` のうち、print だけの capability で動くものをすべて流す（ファイルの一覧を読んで回し、capability の要るものは名前の一覧で外す。外した名前の一覧は vm-parity-diff-b の対象として test に持つ）。`tests/integration.rs` の `fixture_timeout` のような停止性の fixture は、上限を付けて流してよい。
  - **既知の差分一覧**: 今ある差を、test の中の一覧（`const` の表、または `tests/vm_parity_known_diffs.toml` のような data file。形は実装 PR で決めてよい）に持つ。項目は「ケースの名前・軸・差の一行の説明・項目 ID（`KD-<番号>`）」で、同じ原因で多くのケースに出る差は、ケースの名前の pattern（接頭辞など）で 1 項目にまとめてよい。どの項目にも当たらない差が出たら test が落ちる。一覧の項目に当たる差が 1 件も出なくなった（直った）項目が一覧に残っていても test が落ちる（一覧と実際の差を完全一致させる。差を直すスライスは同じ PR で項目を消す。下の Q2=A）。
  - 一覧の初期の中身は、このスライスの実装 PR で test を流して作る。PR 本文に項目の一覧（ID・説明・件数）を書く。
  - CI: `cargo test` の一部として毎回流れる（新しい workflow は作らない。`.github/` は凍結）。
- **変えないもの**: `src/` の挙動（このスライスは test と spec だけを足す）。既存の test（`tests/differential.rs`・`tests/integration.rs`・golden fixture）の期待値。
- **範囲外**:
  - 差を直すこと。見つけた差は一覧に入れ、後続のフェーズのスライスで直す。
  - capability の要る fixture と、CLI の stdout・stderr・終了コードの byte 比較（vm-parity-diff-b）。
  - pause/resume・cancel・host pending（§15.5 の注記のとおり VM に scheduler の経路が無い）、`normalize_for_conformance` 後の audit payload（`audit-vm-triple` と後続）、record/replay、fuzz の生成 matrix（AUD-022）。ただし `Engine::run` の経路が無いことは、上のとおり一覧の 1 項目にする（Q1=A）。
  - limit 境界（各上限の N と N−1）の網羅。既存の `tests/differential.rs` の境界 test はそのまま残し、このスライスでは既定の上限で流す。
- **done PR で行う逸脱一覧の更新**: 冒頭の未実装範囲の「VM 適合 gate のうち audit 以外」の行を、差分テストの土台と既知の差分一覧の gate が入ったことに合わせて書き直す（全規範 fixture のうち capability の要るもの・limit 境界・pause/resume・fuzz と、差分 0 件の gate が残ることを書く）。
- **受入基準**:
  - **VPD-AT-01（軸）**: 実行器が、1 つのケースについて値（出力）・`TsumugiError` の全 field・出力・`committed.fuel`・`BudgetUsage` の fuel 以外の counter と peaks・heap（基準のケースとの差の方法）を tree と VM で比べ、差を「ケース・軸・tree の値・VM の値」の形で報告する。確かめ方: わざと差を作った組（tree と VM に違う source を渡す、など）で、各軸の差を報告することを確かめる test。
  - **VPD-AT-02（matrix）**: 書き換えの種類 × 値の持ち方 × 変数の置き場所の全組（`Engine::run` の context は、VM 側を一覧の 1 項目にする）のケースが生成され、全軸で比べられる。確かめ方: ケースの数を test で数えて組の数と一致させる。
  - **VPD-AT-03（REPL 継続）**: REPL の入力の列（error の入力を途中に含むもの、前の入力の変数を書き換えるもの、前の入力の closure を呼ぶもの）を両方の engine で流し、入力ごとに全軸で比べる。確かめ方: test。
  - **VPD-AT-04（fixture）**: print だけで動く `tests/fixtures/*.tsg` のすべてを全軸で比べる。外したものの名前の一覧が test にあり、外した理由（要る capability）が書いてある。確かめ方: test。fixture のファイルを増やしたとき、外す一覧に無ければ自動で比べる対象に入ることを、一覧の作り方で確かめる。
  - **VPD-AT-05（既知の差分一覧と gate）**: 一覧に無い差が 1 件でもあると test が落ちる。一覧の各項目は ID・軸・説明を持つ。差の出なくなった項目が一覧に残っていても test が落ちる（Q2=A）。確かめ方: 一覧から 1 項目を消すと test が落ちること、差の出ない項目を 1 つ足すと test が落ちることを、実装 PR の中で手で確かめて PR 本文に書く（一覧を引数に取る関数の unit test でもよい）。
  - **VPD-AT-06（非破壊）**: `src/` を変えない。既存の test が無改変で緑。確かめ方: `git diff --stat` と `cargo test`。
- **決定記録（判断役が選択（PR #526）。Q1=A・Q2=A・Q3=A）**:
  - **Q1（`Engine::run` の context の置き場所）= A**: matrix の置き場所に入れ、VM は「経路なし」を既知の差分一覧の 1 項目にする。理由: issue #525 が置き場所に `Engine::run` の context を挙げており、[組み込みAPI仕様](embedding-api.md)の逸脱一覧（`Engine::run` は `VmExperimental` でも tree で実行、延期先 E9）のとおり経路の欠けは今ある差である。一覧に載せれば [開発ループ手順書](loop-runbook.md) §6.7「終わり」（一覧 0 件）で数えられる（[マニフェスト](manifesto.md) 原則 7・原則 9）。§2.1 の「VM は全適合 gate を通るまで experimental」とも合う。このため、フェーズを終えるまでに VM の `Engine::run` の経路（E9 の残り）を扱うスライスが要る。採らなかった案: B（matrix から外して範囲外に書く）は経路の欠けが一覧に現れず、フェーズの終わりの判定から漏れる（原則 7 に反しうる）。C（このスライスで VM を配線する）は「差を直さない」「`src/` を変えない」（VPD-AT-06）と §6.7 の 90 分を破り、配線で入った差と元からの差を分けられない。
  - **Q2（差の出なくなった項目）= A**: 一覧に残っていたら test を落とす（一覧と実際の差を完全一致させる）。理由: 直った差が戻ったときに残った項目が隠してしまうのを防ぎ（原則 5）、実際より多い一覧は裏付けのない記録になる（原則 9）。§6.7「終わり」を一覧だけで判定できる。issue #525 の「一覧が増えたら CI が落ちる」も満たす。採らなかった案: B（増えたときだけ落とす）は消し忘れが通り、同じ差の戻りを検出できない。
  - **Q3（heap の比べ方）= A**: 同じ engine の中で操作をしたケースと基準のケースの peak・live の差を取り、その差を engine 間で exact に比べる。基準を持たない fixture は向き・符号の比較。理由: [実行予算・協調実行仕様](execution-control.md) §5.3 の A-1 と §15.5 は code artifact の heap 数値を engine 固有でよいとするが、差を取れば code artifact の分が打ち消せる。`tests/cow_copy_journal.rs` が同じ方法で複製を見つけた実績があり、原則 5 を `src/` を変えずに検査できる（原則 8）。採らなかった案: B（COW の複製の回数の内部 counter を足す）は `src/` を変え（VPD-AT-06）、検査のためだけのデータ構造を中核に足す。C（向き・符号だけ）は COW の複製の差（#502・#510・#517）を見逃したままになる（原則 5 に反しうる）。
- **想定の変更規模**: `src/` 0 行。test は `tests/vm_parity.rs` 約 600〜1000 行（実行器 200〜300、matrix の生成 150〜250、REPL と fixture 150〜250、一覧と gate 100〜200）。触る仕組みは tree/VM の差分テスト 1 つ、受入基準は 6 項目。§6.7 のとおり §14.1 の上限は当てない。

#### vm-parity-diff-b 実装スライス（capability の要る fixture と CLI の stdout・stderr・終了コードの byte 比較）

> 状態: **未実装**（設計のみ）。上の「VM parity フェーズのスライス分割」小節の表の 2 本目。vm-parity-diff-a（PR #528 で done）の実行器・軸・既知の差分一覧の gate を使い、比べる範囲を capability の要る fixture と CLI の観測（stdout・stderr・終了コード）へ広げる。差を直すのはこのスライスの範囲ではない。

設計時点（main `9b1c6d4`）の事実:

- `tests/vm_parity.rs`（1087 行）は、流し方 `Mode::Single`（tree は `Evaluator::run`、VM は `Compiler` + `Vm::with_budget` + `charge_link_graph(root, &[])` + `run`）・`Mode::Repl`・`Mode::Context`（VM は経路なし）を持ち、stdout だけを grant した capability（`capture_capabilities`）で流す。既知の差分一覧 `KNOWN_DIFFS` は KD-1（`Engine::execute` の VM の経路なし）・KD-2/KD-3（`for` の反復の peak heap）・KD-4（REPL の error の入力の fuel）の 4 項目で、gate は流したケースの名前の接頭辞（`scope`）の範囲で「差の出ない項目」を見る。
- `tests/fixtures/*.tsg` は 94 本で、print だけで流せない 25 本を `FIXTURES_FOR_DIFF_B` に理由付きで持つ。内訳は env 2（`env_allow`・`env_protected_windows`）、fs・env・clock 5（`error_sandbox`・`file_io`・`filesystem`・`local_utils`・`string_utils`）、import の root 9、import される側 9（`tests/integration.rs` の `HELPER_FIXTURES` と同じ）。stdin（`input`）を使う fixture は無い。
- `tests/integration.rs` は全 fixture を CLI の tree と `--vm` で流すが、比べる相手は期待ファイル（`.expected`・`.expected_err`・`.expected_out`。`.vm` は 0 本）で、tree と VM を直接は比べない。CLI の組み立ては fixture 名から決める: `fixture_needs_legacy`（`--profile legacy`）・`fixture_has_import`（`--allow-import-root default=<fixtures>`）・`fixture_envs`（`TSG_TEST_DIR`・`TSUMUGI_SANDBOX`・`TSUMUGI_ENV_ALLOW`・`TSUMUGI_MAX_STEPS`）・`fixture_timeout`。VM の stderr の先頭の experimental の警告（`WARN_VM_EXPERIMENTAL`）は `stderr_without_vm_warning` で 1 行だけ除いてから比べる（警告そのものは `tests/cli_vm_warning.rs`）。`CUSTOM_FIXTURES`（`env_allow`・`env_protected_windows`・`error_stack_overflow`）は専用の test で流し、`env_protected_windows` は Windows でだけ流れる。
- CLI の tree は `Engine::link` → `Engine::run`（`src/main.rs`）、CLI の VM は同じ `Engine::link`（capability の gate）→ `LinkedScript::expand_for_cli` → `Compiler` → `Vm::with_budget` → `set_capabilities` → `charge_link_graph(root, &expanded)` → `run`（`execute_vm_with_path`）である。`tests/differential.rs` の `link_import_graph` / `run_tree_import_graph` / `run_vm_import_graph` が in-process で同じ組み立てを持つ。`Evaluator` は単独では import を解決しない。
- CLI の legacy profile の capability set を組む `build_legacy_capabilities` は binary の中（`src/cli_capability.rs`、`mod cli_capability` は `src/main.rs`）にあり、integration test からは呼べない。公開 API には `CapabilitySet::builder().legacy_fs_syntax()`・`FilesystemCapability::new_legacy`・`EnvironmentSnapshot::from_entries`・`FixedClock`・`FilesystemModuleResolver` がある。

- **実装範囲**:
  - **capability の要る fixture の in-process 比較**: `FIXTURES_FOR_DIFF_B` の 25 本（env 2・fs/env/clock 5・import の root 9・import される側 9。import される側も単体の root として流す。下の Q3=A）を、新しい流し方（例 `Mode::Linked`。名前は実装 PR で決めてよい）で tree と VM に流し、vm-parity-diff-a と同じ軸（error・出力・fuel・budget の counter と peaks・heap）で比べる。heap は基準のケースを持たないので向きの比較にとどめる（vm-parity-diff-a の Q3=A）。
    - tree と VM の入口は CLI と同じ組み立てにする（下の Q1=A）。tree は `Engine::compile` → `Engine::link` → `Engine::run`、VM は同じ `LinkedScript` を `expand_for_cli` で展開して `Compiler` → `Vm::with_budget(config())` → `set_capabilities` → `charge_link_graph(root, &expanded)` → `run` とする（`tests/differential.rs` の `run_tree_import_graph` / `run_vm_import_graph` と同じ。共有したいなら `tests/support/` に移してよい）。link の error は両 engine に同じ観測（parse error と同じ扱い）として返す。上限は vm-parity-diff-a の `config()` を両方に渡す。
    - capability は、公開 API で両 engine に同じ set を組んで渡す: stdout は vm-parity-diff-a の capture、env は fixture ごとに `tests/integration.rs` と同じ key/value の `EnvironmentSnapshot`（`TSG_TEST_DIR` など。`env_protected_windows` は専用 test と同じ secret marker の key を入れ、`env()` が読めないことを両 engine で比べる）、clock は両方に同じ `FixedClock`、fs は legacy の host path 翻訳付き（`legacy_fs_syntax` と `FilesystemCapability::new_legacy`）で `TSUMUGI_SANDBOX` 相当の root を 1 つ、import は fixtures ディレクトリを `default` mount にした `FilesystemModuleResolver`。どの fixture に何を渡すかは fixture 名の表で持ち、表に理由を書く。
    - fs を書く fixture は、engine ごとに空のディレクトリで流す。出力に path が出ても一致するよう、tree と VM は同じ path のディレクトリを使い、tree の実行の後に消して作り直してから VM を流す。
  - **CLI の byte 比較**: すべての `tests/fixtures/*.tsg`（import される側の 9 本も単体の root として含む。下の Q3=A）を、`tsumugi` と `tsumugi --vm` で流し、stdout の byte 列・stderr の byte 列・終了コードを比べる。CLI の引数・環境変数・時間の上限は `tests/integration.rs` の `fixture_needs_legacy`・`fixture_has_import`・`fixture_envs`・`fixture_timeout` と同じにする（`tests/support/` に移して両方から使ってよい。`tests/integration.rs` の期待は変えない）。`CUSTOM_FIXTURES` の `env_allow`・`env_protected_windows` は、それぞれの専用 test と同じ環境変数で流す（`env_protected_windows` は `TSUMUGI_ENV_ALLOW` の有無の 2 通りを別のケースにし、OS を問わず流す。tree と VM の比較は OS に依らないため）。fs を書く fixture は in-process と同じく同じ path のディレクトリを作り直して流す。時間の上限を超えたら差ではなく test の失敗にする。
    - VM の stderr の先頭の experimental の警告は、`tests/integration.rs` の `stderr_without_vm_warning` と同じく、VM の stderr から `WARN_VM_EXPERIMENTAL` の 1 行だけを除いてから byte で比べる（下の Q2=A）。
    - 軸は CLI の stdout・stderr・終了コードの 3 つを足す（例 `Axis::CliStdout`・`Axis::CliStderr`・`Axis::CliExit`）。ケースの名前は `cli/<stem>`（`env_protected_windows` は `cli/env_protected_windows/<allow の有無>` のように分ける）、in-process の新しいケースは `linked/<stem>` とする。差は vm-parity-diff-a と同じ「ケース・軸・tree の値・VM の値」で報告し、byte 列は差の最初の位置と前後が読める形で出す。
  - **fixture の振り分け**: すべての `tests/fixtures/*.tsg` が、in-process では print だけの流し方（`fixture/<stem>`）・capability の流し方（`linked/<stem>`。import される側を含む）のどちらか 1 つに入り、CLI ではすべてが `cli/<stem>` に入ることを test で確かめる。`FIXTURES_FOR_DIFF_B` は役目に合わせて名前を変えてよい（例 `FIXTURES_WITH_CAPABILITY`）。fixture のファイルを足したとき、どの表にも無ければ print だけの流し方と CLI の比較に自動で入る（vm-parity-diff-a の VPD-AT-04 の作り方を保つ）。
  - **既知の差分一覧**: 新しく流すケースで出た差を `KNOWN_DIFFS` に `KD-5` 以降として足す（同じ原因の差は名前の pattern で 1 項目にまとめてよい。vm-parity-diff-a と同じ）。gate の「差の出ない項目」の検査は `linked/` と `cli/` の範囲にも当てる。今ある KD-1〜KD-4 は変えない。PR 本文に足した項目の一覧（ID・軸・説明・件数）を書く。
- **変えないもの**: `src/` の挙動（このスライスは test と spec だけを足す）。既存の test の期待値（`tests/integration.rs`・`tests/differential.rs`・golden fixture・vm-parity-diff-a の各ケースと KD-1〜KD-4）。fixture のファイル。
- **範囲外**:
  - 差を直すこと。見つけた差は一覧に入れ、後続のフェーズのスライスで直す。
  - 新しい fixture を足すこと（stdin の `input` を使う fixture は今 1 本も無く、このスライスでは作らない）。CLI の source を stdin から読む経路（`tsumugi -`）と、CLI の対話 REPL の byte 比較（REPL 継続は vm-parity-diff-a の in-process の比較で見ている）。
  - limit 境界（各上限の N と N−1）の網羅、pause/resume・cancel・host pending、監査の軸（audit-vm-triple-b、上の「audit-vm-triple のスライス分割」小節の Q2=A の条件）、fuzz。
  - CLI の legacy profile の capability set を組む関数（`build_legacy_capabilities`）を library へ出すこと。in-process の比較は公開 API で同じ内容の set を組み、CLI が実際に組む set は CLI の byte 比較で見る。
- **done PR で行う逸脱一覧の更新**: 冒頭の未実装範囲の「VM 適合 gate のうち audit 以外の残り」の行から「capability の要る fixture と CLI の stdout・stderr・終了コードの byte 比較（vm-parity-diff-b）」を消し、既知の差分一覧の項目の数と中身をこの PR で足した項目に合わせて書き直す。
- **受入基準**:
  - **VPD-AT-07（capability の要る fixture）**: capability の要る fixture（設計時点で 25 本。import される側の 9 本を単体の root として含む。Q3=A）のすべてを、CLI と同じ入口（Q1=A）で tree と VM に流し、vm-parity-diff-a と同じ軸で比べて gate にかける。確かめ方: test。
  - **VPD-AT-08（capability の渡し方）**: 両 engine に同じ内容の capability（env・clock・fs・import resolver・stdout）が渡り、fs を書く fixture は engine ごとに同じ path の空のディレクトリで流れる。確かめ方: 同じ流し方で、env の値・`now()`・ファイルの書き込みと `path_exists` を出す小さい source を両 engine で流し、出力が一致し、後に流した engine から前の engine の書いたファイルが見えないことを確かめる test。
  - **VPD-AT-09（CLI の byte 比較）**: `tests/fixtures/*.tsg` のすべて（import される側を含む。Q3=A）を `tsumugi` と `tsumugi --vm` で `tests/integration.rs` と同じ引数・環境変数で流し、stdout・stderr（`WARN_VM_EXPERIMENTAL` の 1 行を除いた後。Q2=A）・終了コードを byte で比べて gate にかける。差は「ケース・軸・tree の値・VM の値」で報告する。確かめ方: test と、わざと差を作った組（tree と VM に違う fixture を渡す、など）で 3 つの軸それぞれの差を報告することを確かめる test。
  - **VPD-AT-10（fixture の振り分け）**: すべての `tests/fixtures/*.tsg` が in-process の流し方のどちらか 1 つと CLI の比較に入り（import される側は `linked/` と `cli/`。Q3=A）、どの表にも無い新しい fixture は print だけの流し方と CLI の比較に自動で入る。確かめ方: 一覧の作り方を確かめる test（表の名前が実在のファイルに当たること、振り分けが重ならず漏れないこと）。
  - **VPD-AT-11（既知の差分一覧の更新）**: 新しく流したケースの差がすべて一覧の項目に当たり、`linked/`・`cli/` の範囲でも差の出ない項目が残っていれば落ちる。KD-1〜KD-4 は変わらない。確かめ方: test と、PR 本文の足した項目の一覧（ID・軸・説明・件数）。
  - **VPD-AT-12（非破壊）**: `src/` を変えない。既存の test が期待を変えずに緑（`tests/support/` へ移した関数を使う形にした test も、期待は同じ）。確かめ方: `git diff --stat` と `cargo test`。
- **決定記録（判断役が選択（PR #533）。Q1=A・Q2=A・Q3=A）**:
  - **Q1（capability の要る fixture の in-process の入口）= A**: CLI と同じ 1 つの組み立てで流す。tree は `Engine::compile` → `Engine::link` → `Engine::run`、VM は同じ `LinkedScript` を `expand_for_cli` → `Compiler` → `Vm::with_budget` → `charge_link_graph(root, &expanded)` → `run`。理由: `src/main.rs` の `execute_vm_with_path` と `tests/differential.rs` の `run_tree_import_graph` / `run_vm_import_graph` がこの組み立てで、利用者が実際に通る経路で tree と VM を比べるので、[マニフェスト](manifesto.md) 原則 5（backend ごとに結果・資源消費が変わらない）の検査として一番直接である。流し方が 1 つで済み、既存の組み立てを使う（原則 8）。採らなかった案: B（import の root だけ A にし、env・fs・clock の 7 本は `Evaluator::run` / `Vm::run` に capability を足す）は、流し方が 2 つに分かれて表と実行器が増え（原則 8）、7 本を CLI が通らない入口で比べることになり、`Engine::run` との違い（link の課金の位置など）が engine の差と混ざって読みにくくなる（原則 9）。
  - **Q2（CLI の VM の stderr の experimental の警告）= A**: VM の stderr から `WARN_VM_EXPERIMENTAL` の 1 行だけを除いて byte で比べる。理由: 警告は §2.1「VM は全適合 gate を通るまで experimental」を知らせる意図した出力で、`tests/cli_vm_warning.rs` が別に確かめており、tree と VM の意味論の差ではない。除くのは最初の 1 行だけなので、ほかの stderr の差は残る。[開発ループ手順書](loop-runbook.md) §6.7「終わり」（一覧 0 件の後に experimental を外すかを判断）とも合う（原則 5・原則 9）。採らなかった案: B（除かずに `cli/*` の stderr を既知の差分一覧の 1 項目にする）は原則 5 に反しうる。`KnownDiff::matches` は軸と名前の pattern だけで当てて値を見ないので、その範囲の stderr のほかの差がすべてその項目に当たって gate にかからなくなる。フェーズの終わりの条件（一覧 0 件）も experimental を外すまで満たせなくなる。
  - **Q3（import される側の 9 本）= A**: 単体の root としても in-process（`linked/`）と CLI（`cli/`）の両方で流す。理由: 上の「VM parity フェーズのスライス分割」小節の表は vm-parity-diff-b を「全 fixture の stdout・stderr・終了コードの byte 比較」としており、そのまま満たす。tree と VM の直接比較は期待ファイルが要らないので、単体での parse error・runtime error の経路も比べられる（原則 5）。振り分けの表から「外すもの」が無くなる（原則 8）。採らなかった案: B（外して、import する側を通してだけ比べる）は 9 本の単体の差を見ないままにし、「全 fixture」から外れる例外の一覧を test に持つことになる。`tests/integration.rs` の `HELPER_FIXTURES` が単体で流さないのは期待ファイルとの比較の都合で、tree と VM の比較には当てはまらない。
- **想定の変更規模**: `src/` 0 行。test は `tests/vm_parity.rs` に約 450〜750 行（capability の流し方と capability の表 150〜250、CLI の実行器と 3 軸の比較 150〜250、振り分けと gate の拡張 50〜100、VPD-AT-08・09 の確かめの test 100〜150）。`tests/integration.rs` の CLI の組み立てを `tests/support/` へ移すなら、その移動の分（約 100 行、期待は変えない）。触る仕組みは tree/VM の差分テスト 1 つ、受入基準は 6 項目。§6.7 のとおり §14.1 の上限は当てない。割り方の理由: 実行器・軸・gate は vm-parity-diff-a にあり、このスライスは流し方を 2 つ（capability の in-process・CLI）足すだけである。CLI の 94 本 × 2 の起動は `tests/integration.rs` が毎回流している量と同じで、一覧の初期化（差を見て項目にする）を含めても 1 回の実装（§14.3 の 90 分）に収まる見込みである。これ以上分けると、CLI の比較だけのスライスが in-process の比較と同じ fixture の表を別々に持つことになる。

#### audit-vm-triple のスライス分割

> 状態: 設計のみ（本小節と次の小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。

`slices.toml` の `audit-vm-triple`（VM の audit triple 対応。冒頭の逸脱一覧の「audit triple / yield/resume の emission が tree-only」の行と、未実装範囲の「VM の audit triple 対応（監査 wiring）」の行の延期先）を、[開発ループ手順書](loop-runbook.md) §6.7 のフェーズのスライスとして設計する。§6.7「大きさ」のとおり §14.1 の上限は当てず、1 回の実装（§14.3 の 90 分、実装役は Opus）で終わる量に割る。元の id `audit-vm-triple` は下の 3 つに置き換えて残さない（audit-strict-cbor の分割と同じ扱い）。上の「VM parity フェーズのスライス分割」小節がフェーズのスライスとして挙げた `audit-vm-triple` は、この 3 つを指す。

設計時点（main `a2f3106`）の事実:

- 監査 event を積むのは tree 評価器だけである。`src/eval.rs` の `Evaluator` が buffer（`audit_events`）・host call の `operation_id` の counter（`next_host_operation_id`）・`host_effects_may_remain` の flag・redaction policy を持ち、`src/builtin.rs` の fs host call が「accumulator の flush（`flush_charges_into_audit_events`）→ 内容の描画 → host call attempt と request の課金 → `dispatch_fs` → triple の構築（`builtin_core::host_call_triple_with_bodies`）→ `push_host_call_events`」の順に進む。triple を出すのは `builtin_core::emits_host_call_triple` の 4 builtin だけ。
- `src/vm.rs` の `Vm::exec_builtin` は、課金（描画・attempt・request）と `dispatch_fs` を tree と同じ共有関数で行うが、flush をせず、`dispatch_fs` が返す canonical label を捨て（コメント「VM は監査 triple を組まない」）、triple を作らない。`Vm` は `BudgetLedger`（`self.budget`）を持つので、`BudgetCharged` の accumulator（`drain_budget_charges`）はすでにある。
- `Engine::run` / `Engine::run_audited`（`src/embedding.rs`）は backend を見ず、`VmExperimental` の engine でも tree で実行する（[組み込みAPI仕様](embedding-api.md)の逸脱一覧、延期先 E9 の残り）。監査 sink と `VmExperimental` の同時設定は `EngineBuilder::build` が `ConfigError::AuditSinkWithExperimentalBackend` で拒否する。`Vm` は deadline clock・cancel token・登録 host function の注入も持たない。
- VM には slice の境界での yield が無い（`Vm::run` は最後まで回す）。audit backpressure の `Yielded`/`Resumed`（B-1・B-2）は、tree では `run_audited_driver` が `run_slice` を回して作っている。

| スライス | 範囲 | 依存 | 状態 |
|---|---|---|---|
| audit-vm-triple-a | VM の中で、tree と同じ event 列（fs 4 builtin の host-call triple と、host call 開始前の `BudgetCharged` の flush）を buffer へ積む。facade の配線はしない | — | ready（下の小節） |
| audit-vm-triple-b | `Engine::run_audited` の VM 経路: Started・a の buffer の drain・終了時の `BudgetCharged`・Terminal（`host_effects_may_remain` を含む）を tree と同じ journal・sink の規則で出す。redaction policy の注入 | audit-vm-triple-a と、VM の `Engine::run` の経路のスライス（下の小節の決定記録 Q1=A。vm-parity-diff-a の done の後に設計） | todo |
| audit-vm-triple-c | VM の audit backpressure（audit drain queue の byte 計上と、トップレベル境界での `Yielded`/`Resumed(AuditBackpressure)`）と、`ConfigError::AuditSinkWithExperimentalBackend` の撤去。逸脱一覧の「tree-only」の行を消す。`tests/vm_parity.rs` への監査の軸の追加を受入基準に入れる（audit-vm-triple-b の小節の決定記録 Q2=A の条件 1、PR #535） | audit-vm-triple-b | todo |

割り方の理由:

- 1 本にまとめると、(1) VM の builtin 経路に triple と flush 点を足す、(2) VM を `Engine::run_audited` に載せる（journal・sink・Started/Terminal・fail-closed）、(3) VM に yield の境界を作って backpressure を通す、の 3 つの仕組みに触れる。(2) は VM を `ExecutionContext` で回す経路そのもの（E9 の残り）を前提にし、その経路は今どのスライスにも無い（vm-parity-diff-a の決定記録 Q1 で「フェーズを終えるまでに要る」とされたもの）。前提ごと 1 回で入れると 90 分に収まらない。
- (1) は facade に触れずに、同じ source を `Evaluator` と `Vm` に流して buffer を比べるだけで確かめられる。先に入れれば、b と c は「drain して配送する」だけになり、event の中身の差（課金の順序・label・body）と配線の差を別の PR で切り分けられる。
- (3) を (2) から分けるのは、VM に yield の境界を足す変更が VM の実行ループ（`Vm::run`）に触れ、sink が常に `Ack` を返す経路（b）とは確かめ方も壊れ方も違うためである。`ConfigError::AuditSinkWithExperimentalBackend` は、backpressure まで揃って「監査付きの VM 実行が tree と同じ event 列を出す」と言える c で外す（b の間に外すと、backpressure の無い VM 監査が使えてしまう）。
- b・c は、VM の `Engine::run` の経路のスライスが決まるまで受入基準を採番しない（todo）。a が done になり、その経路のスライスが決まった後の設計 PR で採番して ready にする。その経路のスライスは、vm-parity-diff-a の done の後に既知の差分一覧の項目「VM に `Engine::run` の経路が無い」を減らすフェーズのスライスとして別に設計し、b はそれに依存させる（下の小節の決定記録 Q1=A）。b の設計 PR は、`tests/vm_parity.rs` への監査の軸の追加を受入基準に入れる（同 Q2=A の条件）。

追記（判断役が選択（PR #535）、audit-vm-triple-b の小節の決定記録 Q2=A の条件 1）: 上の「b の設計 PR は、`tests/vm_parity.rs` への監査の軸の追加を受入基準に入れる」（PR #527 の Q2=A の条件）は、移し先を audit-vm-triple-c に改める。c の設計 PR が `tests/vm_parity.rs` への監査の軸の追加を受入基準に入れる。b の間は build が監査 sink と `VmExperimental` の同時設定を拒否し、facade から観測できる監査の差がまだ生じないためである。

#### audit-vm-triple-a 実装スライス（VM の fs host call で host-call triple と flush 点を buffer へ積む）

> 状態: **未実装**（設計のみ）。VM が tree と同じ監査 event を、同じ順序・同じ中身で内部の buffer へ積むようにする。sink への配送（facade の配線）はこのスライスの範囲ではない。

- **実装範囲**:
  - `Vm` に、tree の `Evaluator` と同じ役割の状態を持たせる: 監査 event の buffer、host call の `operation_id` の counter（0 始まり・単調・`checked_add` で溢れたら internal error）、`host_effects_may_remain` の flag、redaction policy（既定は `RedactionPolicy::default()`、tree と同じ）。counter と flag と buffer を 0・空へ戻す時点は tree と同じにする（tree の `reset_budget` に当たる VM の入口: `Vm::with_budget` / `Vm::new` と、REPL の `begin_repl_submission`）。
  - `Vm::exec_builtin` の fs host call を、`src/builtin.rs` と同じ順序にする: `emits_host_call_triple` の builtin では、内容の描画より前に accumulator を flush して確定した `BudgetCharged` を buffer へ積む（§7.3、fix-audit-flush-before-host-call と同じ位置）。`dispatch_fs` が返す canonical label を捨てずに受け取り、`builtin_core::host_call_body_values` と `host_call_triple_with_bodies` で triple を作って buffer へ積む。deny・host error でも triple を積んでから error を伝播する（tree と同じ）。
  - triple の構築・flush・push は tree と同じ共有関数を呼ぶ。VM 専用の写しを作らない（片方だけ直る差を作らないため、原則 5・原則 8）。共有のために `src/eval.rs` 側の処理を `src/builtin_core.rs` か `src/audit.rs` の関数へ移してよい（tree の観測挙動は変えない）。
  - crate 内から buffer を取り出す `pub(crate)` の drain（tree の `drain_audit_events` と同じ意味）と、`host_effects_may_remain` の読み出しを `Vm` に置く。
  - sink 無しの経路の観測挙動（値・出力・error・fuel・`BudgetUsage`）は変えない。buffer へ積むことは tree と同じく常に行ってよい（tree が sink 無しでも積むのと揃える）。
- **範囲外**:
  - `Engine::run` / `Engine::run_audited` の VM 経路、Started・Terminal、journal・sink への配送（audit-vm-triple-b）。
  - audit drain queue の byte 計上（`set_audit_queue` / `audit_queue_admit` に当たるもの）と backpressure の `Yielded`/`Resumed`、`ConfigError::AuditSinkWithExperimentalBackend` の撤去（audit-vm-triple-c）。
  - fs 4 builtin 以外の host call の triple（audit-host-boundary-scope、fs builtin の監査範囲のスライス）。tree が出さないものは VM も出さない。
  - `normalize_for_conformance`（未実装範囲の行のまま）。このスライスの比較は event をそのまま比べる。
  - vm-parity-diff-a の差分テスト（`tests/vm_parity.rs`）への監査の軸の追加。audit-vm-triple-b で行い、b の設計 PR の受入基準に入れる（下の決定記録 Q2=A の条件）。
- **done PR で行う逸脱一覧の更新**: 冒頭の逸脱一覧の「audit triple / yield/resume の emission が tree-only」の行を、「VM は host-call triple と flush 点の event を内部 buffer へ積むが、監査付き実行（`run_audited`）の経路が無いため配送しない。yield/resume は tree-only」と書き直す（行は c で消す）。未実装範囲の「VM の audit triple 対応（監査 wiring）」の行は、延期先を audit-vm-triple-b・c に改める。
- **受入基準**:
  - **AVT-AT-01（event 列の一致）**: fs 4 builtin（`read_file`・`read_lines`・`write_file`・`append_file`）を、allow・deny（capability 未 grant と operation 不足）・host error（存在しないファイルの読み込み）の各経路で呼ぶ source を、同じ capability と budget で `Evaluator` と `Vm` に流し、drain した event 列（`HostCallStarted`・`CapabilityDecision`・`HostCallFinished`・`BudgetCharged` の全 field と順序）が完全に一致する。確かめ方: tree と VM に同じ source を流す table-driven の test（crate 内の `#[cfg(test)]`。下の決定記録 Q2=A）。
  - **AVT-AT-02（flush の位置）**: host call より前の文で fuel などを消費した source で、その消費の `BudgetCharged` が host call の `HostCallStarted` より前に、host call 自身の課金（描画・attempt・request・response）の `BudgetCharged` が次の flush 点以降に出ることを、VM で確かめ、tree と一致する。確かめ方: AVT-AT-01 と同じ test の 1 ケース。
  - **AVT-AT-03（operation_id と flag）**: 1 回の実行の中で `operation_id` が 0 から単調に振られ、triple の中で同じ値を使う。REPL では入力ごとに 0 へ戻る（tree と同じ）。`effect_status` が `Committed` か `Unknown` の host call を行った実行で `host_effects_may_remain` が `true`、deny だけの実行で `false` になる。確かめ方: tree と VM の比較 test（単発と REPL の入力の列）。
  - **AVT-AT-04（redaction と label）**: Path が canonical label の HMAC、Body が既定 policy で `Omitted` になり、label を取れない経路（route 前の拒否）でも tree と同じ `original_bytes` になる。確かめ方: AVT-AT-01 の event の比較に含む。
  - **AVT-AT-05（非破壊）**: sink 無しの経路の観測挙動を変えない。既存の test（`tests/audit_*.rs`・`tests/differential.rs`・`tests/integration.rs`・golden fixture）が無改変で緑。確かめ方: `cargo test`。
- **決定記録（判断役が選択（PR #527）。Q1=A・Q2=A）**:
  - **Q1（VM の `Engine::run` / `Engine::run_audited` の経路をどこで作るか）= A**: vm-parity-diff-a の done の後に、既知の差分一覧の項目「VM に `Engine::run` の経路が無い」を減らすフェーズのスライスとして別に設計し、audit-vm-triple-b はそれに依存させる。理由: vm-parity-diff-a の決定記録 Q1=A（PR #526）が経路の欠けを一覧の 1 項目として数え、「フェーズを終えるまでに VM の `Engine::run` の経路（E9 の残り）を扱うスライスが要る」と書いており、[開発ループ手順書](loop-runbook.md) §6.7「以降のスライスは一覧の項目を減らす」と同じ形で 1 項目を 1 スライスで消せる（既存の決定との一貫性、[マニフェスト](manifesto.md) 原則 9）。経路は[組み込みAPI仕様](embedding-api.md)の逸脱一覧のとおり監査より広く（deadline・cancel・host function・context の継続を含む）、監査の系列に入れずに分けたほうが 1 スライスの範囲が小さく、配線で入る差と監査 event の差を別の PR で切り分けられる（原則 8・原則 5）。採らなかった案: B（audit-vm-triple の分割に b の前の sub-slice として含める）は、E9 の残りを監査のスライス（parent「Phase 6 残」）が抱えて範囲が広がり、PR #526 の Q1=A で決めた「一覧の項目を減らすスライス」と消し方が二重になる。§6.7「大きさ」の 90 分にも収めにくい。
  - **Q2（a の tree/VM の一致をどこで確かめるか）= A**: crate 内の `#[cfg(test)]` の比較 test（同じ source を `Evaluator` と `Vm` に流し、drain した event の全 field と順序を exact に比べる）で確かめ、`tests/vm_parity.rs` への監査の軸の追加は、監査付き実行が VM で通る audit-vm-triple-b で行う。理由: a の範囲は VM の内部 buffer へ積むところまでで facade からは観測できず、buffer の drain は tree でも `pub(crate)`（`Evaluator::drain_audit_events`）なので、integration test から比べるには検査のためだけの公開（`#[doc(hidden)]` など）を足すことになる（原則 8、公開 API を広げない）。A でも同じ入力を tree と VM に流して一致を確かめるので、[開発ループ手順書](loop-runbook.md) §14.1 の趣旨と原則 5・原則 9 は a の時点で満たせる。a は vm-parity-diff-a（未 done）に依存せず、今 ready にできる。**条件**: audit-vm-triple-b の設計 PR は、`tests/vm_parity.rs` への監査の軸の追加を受入基準に入れる（この小節の「範囲外」に書いた先送りを落とさない。§14.1「受入基準に §6.7 の差分テストへの追加を含める」）。採らなかった案: B（`tests/vm_parity.rs` に監査の軸を足す）は、差分テストのために buffer を crate の外へ出す必要があり、a が todo に戻って vm-parity-diff-a 待ちになる。facade から観測できる監査の差は b で初めて生じるので、差分テストの軸は b で足せば足りる。
- **決定記録（判断役が選択（PR #531）。Q1=A）**:
  - **Q1（AVT-AT-01 の比較で、`BudgetCharged { resource: HeapBytes }` を除いた event 列での一致を受入基準の達成と認めるか）= A**: 認める。AVT-AT-01 の比較は `HeapBytes` の `BudgetCharged` を除いた event 列で行い（残りの順序は保つ）、triple と fuel・I/O・string・source の `BudgetCharged` は全 field と順序を exact に比べる。コードは変えない。audit-vm-triple-b の設計で `tests/vm_parity.rs` に監査の軸を足すときも、同じ除外を基準に書く。理由: (1) 既存の決定との一貫性。§15.5 の PR-6c 線引きは absolute heap（`live_heap`/`peak_heap`）を向き・符号・release 寿命で突合し、byte 単位の一致を求めない。§15.5 本文も audit payload の完全一致を `normalize_for_conformance` の後に求めており、生の event の一致は目標仕様の要求ではない。vm-parity-diff-a の決定記録 Q3=A（PR #526）も heap を engine 間で直接比べない。(2) 比べる相手の tree 側がまだ目標に達していない。冒頭の逸脱一覧の「heap の増減の一部が `BudgetCharged` の accumulator へ通知されない」の行のとおり、tree が heap で通知するのは `release_heap`（frame・try の戻しと retrack の縮小）だけで、fix-heap-charge-audit-notify は `blocked` である。今の tree の `HeapBytes` event は tree の frame 構造の写しで、VM をそれに揃えても §7.3 の目標に近づかない。(3) 差は隠れない。逸脱一覧の「VM は host-call triple と flush 点の event を内部 buffer へ積む」の行に「`HeapBytes` は tree と一致しない」と書き、この決定記録にも残す（[マニフェスト](manifesto.md) 原則 9）。heap 以外の検査は弱めない（原則 5）。(4) 変更が最小で、このスライスの範囲（buffer へ積むこと）を広げない（原則 8）。実測: 除外を外すと allow のケースで tree 42 件・VM 41 件になり、最初の差は tree だけにある `HeapBytes`（`committed_delta: 0`・`released_delta: 288`、96 byte の block scope frame 3 つ分）だった。§5.3 の A-1 は code artifact（`ast_node`/`bytecode_chunk`）の決定で block scope frame を直接は扱わないため、A を支える根拠は A-1 より PR-6c 線引きの absolute heap の扱いと上の逸脱一覧の行である。採らなかった案: B（VM の heap 課金を tree の frame・token に合わせてから HeapBytes も比べる）は、VM の `BudgetUsage`（live/peak heap）という観測値を変える別の変更で、§15.5「heap の数値は engine 固有でよい・A-2 は採らない」と食い違い、未完成の tree の通知に合わせる作業にもなる。このスライスの範囲と 90 分の枠を超える（原則 8）。C（HeapBytes の event は数値を比べず、出る位置と resource の並びだけを比べる）は、VM が該当の event を 1 件も出さないので一致せず、B と同じ変更が要るため独立した案にならない。
- **想定の変更規模**: `src/` 約 120〜250 行（`src/vm.rs` の状態・入口のリセット・`exec_builtin` の flush と triple 80〜150、tree と共有するための関数の移動 40〜100）。test は約 250〜400 行（比較の実行器 80〜120、経路ごとのケース 150〜250、REPL 50）。触る仕組みは VM の fs host call の監査 event 1 つ、受入基準は 5 項目。§6.7 のとおり §14.1 の上限は当てない。90 分に収まる根拠: tree 側の順序と共有関数がすでにあり、VM 側は同じ呼び出しを同じ位置に置く作業で、facade・journal・sink には触れない。

#### audit-vm-triple-b 実装スライス（`Engine::run_audited` の VM 経路）

> 状態: **未実装**（設計のみ）。下の「設計時点の事実」から決定記録（PR #535）までは最初の設計 PR（main `295ad0c`、todo のまま）の記録で、ready にする設計は後半の「再設計（main `122fdf6`、todo → ready。PR #539）」に書く。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。

設計時点の事実:

- 依存の audit-vm-triple-a は done（PR #531）。VM は fs 4 builtin の host-call triple と flush 点の `BudgetCharged` を内部 buffer へ積み、crate 内の drain と `host_effects_may_remain` の読み出しを持つ。
- 上の「audit-vm-triple のスライス分割」小節の決定記録 Q1=A（PR #527）は、b を「VM の `Engine::run` の経路のスライス」に依存させると決めた。その経路のスライスは、vm-parity-diff-a の done（PR #528）の後に既知の差分一覧の項目を減らすフェーズのスライスとして別に設計するとされたが、`slices.toml` にまだ無い。既知の差分一覧（`tests/vm_parity.rs` の `KNOWN_DIFFS`）の KD-1「Engine::execute / Engine::run の ExecutionContext に VM の経路が無い」は残っており、`Engine::run` / `Engine::run_audited`（`src/embedding.rs`）は今も backend を見ずに tree で実行する（[組み込みAPI仕様](embedding-api.md)の逸脱一覧、E9 の残り）。
- したがって [ドキュメントガイド](documentation-guide.md)「ready の条件」の 3（`depends_on` がすべて done）を満たせない。b の受入基準は、上の分割小節のとおり経路のスライスが決まるまで採番しない。
- `EngineBuilder::build` は監査 sink と `VmExperimental` の同時設定を `ConfigError::AuditSinkWithExperimentalBackend` で拒否し、その撤去は audit-vm-triple-c の範囲である。このため b の間は、公開 API（`tests/vm_parity.rs` のような integration test）から VM の監査付き実行に届かない。分割小節の決定記録 Q2=A の条件（b の設計 PR が `tests/vm_parity.rs` への監査の軸の追加を受入基準に入れる）と、c で拒否を外す割り方とが食い違う。

この設計 PR で行うこと:

- `slices.toml` に、経路のスライス `vm-engine-run-route`（VM parity フェーズ、`parent = "VM parity"`、todo）を登録し、b の `depends_on` に足す（決定記録 Q1=A の具体化。範囲は「`Engine::run` / `Engine::execute` が `VmExperimental` のとき `ExecutionContext` で VM を回し、KD-1 を消す」。設計は別の設計 PR で行う）。`order` は b より前の 65。
- b の範囲の見込み（経路のスライスの設計後に確定する。受入基準はそのときに採番する）:
  - 実装範囲の見込み: `run_audited` の VM 経路で、tree と同じ journal・sink の規則で `Started`・a の buffer の drain・終了時の `BudgetCharged`・`Terminal`（`host_effects_may_remain` を a の flag から決める）を出す。redaction policy を engine の設定から VM へ注入する。fail-closed（§10.1）と監査失敗の outcome の写像は tree と同じ関数を通す。
  - 範囲外の見込み: backpressure の `Yielded`/`Resumed` と audit drain queue の byte 計上、`ConfigError::AuditSinkWithExperimentalBackend` の撤去（audit-vm-triple-c）。`normalize_for_conformance`。
  - 受入基準の見込み: tree と VM に同じ source・capability・budget を流し、sink が受け取る event 列（`HeapBytes` の `BudgetCharged` を除く。a の決定記録 Q1=A（PR #531）と同じ除外）が一致すること、`Terminal` の `host_effects_may_remain`、監査失敗の fail-closed、非破壊。どこで確かめるか（`tests/vm_parity.rs` か crate 内の比較 test か）は下の判断の候補 Q2 で決める。
- 想定の変更規模（見込み）: `src/` 約 150〜300 行（`src/embedding.rs` の `run_audited_inner` の backend 分岐と VM の drain の配線）、tests 約 200〜400 行。§6.7「大きさ」のとおり §14.1 の上限は当てないが、経路のスライスが入った後に 90 分へ収まるかを b の設計 PR で確かめ直す。

判断の候補（この PR に書いたもの。下の決定記録で選ばれた）:

- **Q1**: 経路のスライスを、この PR で `vm-engine-run-route`（todo）として登録し b の前提にするか。A（推奨）: 登録して b の `depends_on` に足す。B: 登録せず、b を todo のまま PM の次の分割・設計に任せる。
- **Q2**: b の間は公開 API から VM の監査付き実行に届かないことと、決定記録 Q2=A の条件（`tests/vm_parity.rs` への監査の軸を b で足す）の食い違いをどう扱うか。A（推奨）: b は crate 内の比較 test（tree と VM の `run_audited` の内部入口に同じ入力を流し、sink の受け取る列を比べる）で確かめ、`tests/vm_parity.rs` への監査の軸は拒否を外す c の受入基準へ移す。B: b で `ConfigError::AuditSinkWithExperimentalBackend` を外し、backpressure は c まで VM で起きない（queue の上限を VM では見ない）ことを逸脱一覧に書く。C: 検査のための `#[doc(hidden)]` の builder の入口を足して b の integration test から届かせる。

- **決定記録（判断役が選択（PR #535）。Q1=A・Q2=A）**:
  - **Q1（経路のスライスをこの PR で登録するか）= A**: `vm-engine-run-route`（todo、`parent = "VM parity"`、order 65）を登録し、b の `depends_on` に足す。理由: 「audit-vm-triple のスライス分割」小節の決定記録 Q1=A（PR #527）が、b を VM の `Engine::run` の経路のスライスに依存させ、経路を既知の差分一覧の項目を減らすフェーズのスライスとして別に設計すると決めている。前提の vm-parity-diff-a は done で KD-1 も残っているのに、そのスライスが `slices.toml` に無かった。スライスの一覧と状態の正本は `slices.toml` なので、b の前提を正本に見える形にするのが既存の決定と一貫する（[マニフェスト](manifesto.md) 原則 9）。範囲は KD-1 を消す 1 項目に限り、設計は別の設計 PR に残す（[開発ループ手順書](loop-runbook.md) §6.7、原則 8）。採らなかった案: B（登録しない）は、PR #527 で要るとしたスライスが正本に無いまま残り、b が進めない理由が一覧から読めない。
  - **Q2（b の間に公開 API から VM の監査付き実行に届かないことと、PR #527 の Q2=A の条件の食い違い）= A**: b は crate 内の比較 test（tree と VM の `run_audited` の内部入口に同じ入力を流し、sink の受け取る event 列を `HeapBytes` の `BudgetCharged` を除いて比べる）で確かめる。`tests/vm_parity.rs` への監査の軸の追加は、`ConfigError::AuditSinkWithExperimentalBackend` を外す audit-vm-triple-c の受入基準へ移す。理由: 分割小節は拒否を c で外す理由を「b の間に外すと、backpressure の無い VM 監査が使えてしまう」としており、これは原則 5 に沿う。A はこの割り方を保ったまま同じ入力を tree と VM に流して一致を確かめるので、手順書 §14.1 の趣旨は b でも crate 内で満たせる（原則 5・原則 9）。PR #527 の条件の目的は監査の軸の先送りを落とさないことで、その理由は「facade から観測できる監査の差は b で初めて生じる」だった。b の間は build が拒否するので facade から観測できる差はまだ生じず、差が公開される c に軸を移しても目的は保たれる。公開 API も広げない（原則 8）。**条件**: (1) audit-vm-triple-c の設計 PR は `tests/vm_parity.rs` への監査の軸の追加を受入基準に入れる（PR #527 の Q2=A の条件の移し先。分割小節の追記・c の行・`slices.toml` のコメントにも書いた）。(2) b の設計 PR は crate 内の比較 test を受入基準に入れる。採らなかった案: B（b で拒否を外す）は原則 5 に反しうる。同じ設定・入力で tree は `Yielded`、VM は audit queue の上限を見ずに走り切るという差が公開 API に出て、host の制御が VM で効かない経路を公開することになる（原則 1・原則 3）。C（検査のための `#[doc(hidden)]` の builder の入口）は、検査のためだけに公開 API を足す点で原則 8 に反しうる。backpressure の無い VM 監査に届く点で B と同じ差も持ち込む。

##### 再設計（main `122fdf6`、todo → ready。PR #539）

前提の 2 本（audit-vm-triple-a・vm-engine-run-route）が done になったので、上の「b の範囲の見込み」を確定し、受入基準を採番して ready にする。上の見込みと決定記録（PR #535）は書き換えず、ここで具体化する。

設計時点（main `122fdf6`）の事実:

- `Engine::run_audited`（`src/embedding.rs`）は、sink 無しなら `run_guarded` → `run_inner` に入り、context が VM の状態（`ExecutionContext.vm`、`VmContextState`）を持てば `execute_program_vm` で VM を回す（vm-engine-run-route、PR #538）。sink 有りの `run_audited_inner` は、Started の append・ack までは backend を見ないが、その後の `run_audited_driver` は `context.evaluator` の `install_execution_state`・`set_audit_queue`・`set_redaction_policy`・`run_slice` だけを回し、VM の状態を見ない。Terminal の組み立ても `context.evaluator` の `take_pending_budget_resource` と `host_effects_may_remain` を読み、panic の捕捉と prepare の失敗の usage も `context.evaluator.budget_usage()` を読む。
- 配送の `AuditDelivery::flush_events` は `context.evaluator` の `drain_audit_events`・`drain_budget_charges`・`audit_queue_admit`・`audit_queue_release` を、`AuditDelivery::deliver` は sink の `Pending` のときに `context.evaluator` の `record_backpressure_yield`・`checkpoint_cancel`・`checkpoint_deadline`・`record_backpressure_resume` を呼ぶ。VM の context では、これらはどれも実行に使っていない bootstrap の `Evaluator` を指す。
- `Vm`（`src/vm.rs`）は audit-vm-triple-a で、監査 event の buffer・`operation_id` の counter・`host_effects_may_remain` の flag・redaction policy（既定 `RedactionPolicy::default()`）を持ち、`begin_execution`（clock と token を受け取る入口）で 3 つを 0・空へ戻す。`pub(crate)` の `drain_audit_events` と `host_effects_may_remain` はあるが、accumulator に残る `BudgetCharged` を取り出す入口（tree の `Evaluator::drain_budget_charges`）と redaction policy を差し替える入口（tree の `Evaluator::set_redaction_policy`）は無い。ledger（`self.budget`）は `drain_budget_charges` を持つ。
- `Vm::control_stop_to_error` は共有の `budget::control_stop_to_error` を呼ぶだけで、tree の `Evaluator::control_stop_to_error` のように畳む前の細粒度の `BudgetResource` を退避しない。そのため VM の `BudgetExceeded` の Terminal を今の写像で組むと、`terminal_outcome_from` が `ErrorKind` から代表値を復元し、例えば `OutputBytes` の超過が `IoLimit` から `InputCalls` に化ける（§7.2 と違い、tree とも違う）。
- Started の `backend` は `self.config.backend` を写すので、tree は `TreeWalk`、VM は `VmExperimental` になる（§7.1。backend の違いを記録する field で、一致させるものではない）。
- tree の監査付き経路は `audit_slice_fuel` が未設定なら slice fuel を `u64::MAX` にし、`YieldedHostCall`（VM は build で host function を拒否）と audit drain queue の上限の yield（既定の `max_pending_bytes` は 1 MiB）が起きない限り、`run_slice` は terminal まで 1 回で返り、buffer は terminal の後に 1 回だけ配送される。VM は slice の境界を持たない（`run_repl_chunk` は最後まで回す）。
- `EngineBuilder::build` は監査 sink と `VmExperimental` の同時設定を `ConfigError::AuditSinkWithExperimentalBackend` で拒否する（撤去は audit-vm-triple-c）。

割り方: 分けない（1 本）。触るのは `run_audited_inner` の VM 分岐と、それが読む VM の入口（buffer・accumulator・flag・redaction policy・細粒度 resource）で、監査の配線の 1 つの仕組みである。Started の前の処理と journal・ack の検証・Terminal の予約 slot は tree の関数をそのまま通し、VM 側は「実行してから buffer を 1 回で配送する」だけになる。backpressure と slice 境界の yield は c に残すので、90 分に収まる。

- **実装範囲**:
  - **VM 分岐**: `run_audited_inner` で、Started の ack の後、context が VM の状態を持つときは tree の driver の代わりに VM の driver を回す。VM の driver は、`execute_program_vm` と同じ手順（据え直し → pre-cancel → 注入 → 展開・課金 → compile・実行 → 写像 → capability の後始末）で実行し、terminal の後に VM の buffer（host-call triple と flush 点の `BudgetCharged`）→ accumulator に残る `BudgetCharged` の順で配送する（tree の `flush_events` の順。§8 規則3/7/9）。`execute_program_vm` の手順を写さず、同じ関数を分けて呼べる形にしてよい（据え直しと注入の後に redaction policy を差し込めるように）。sink 無しの経路の観測挙動は変えない。
  - **redaction policy の注入**: engine の `redaction_policy`（既定 `RedactionPolicy::default()`、`audit_redaction_policy_for_test` で差し替わる）を、据え直しの後・実行の前に VM へ渡す（tree の `run_audited_driver` と同じ位置）。このために `Vm` に crate 内の setter を足す。
  - **配送の共有**: journal への append、host-call triple の §11 容量の確認（`can_reserve_host_call`）、ack の検証（`ack_ok`）、envelope の組み立ては、tree と同じ `AuditDelivery` の関数を通す。`flush_events`・`deliver` が読む evaluator の部分（buffer・accumulator の drain、audit drain queue の計上、backpressure の記録と checkpoint）を、context の backend に応じて tree の `Evaluator` か `Vm` を読む形にする。VM には audit drain queue が無いので、VM の側の計上と解放は何もしない（queue は c）。VM 専用の journal・ack の写しを作らない（片方だけ直る差を作らないため。原則 5・原則 8）。
  - **sink の `Pending`**: VM の経路で sink が `Pending` を返したら、ticket を cancel し、`AuditFailure::Sink` で fail-closed にする（Started の `Pending` は今の tree と同じく未 ack の扱いで、`Terminal(AuditFailure)` を emergency slot へ append する。host-call event と終了時の `BudgetCharged` と Terminal の `Pending` は `AuditFailed { withheld, failure: Sink }` を返す）。VM は `Yielded`/`Resumed(AuditBackpressure)` を積まない（下の決定記録 Q1=A。c で置き換える）。
  - **Terminal**: `host_effects_may_remain` は VM の flag から、`BudgetExceeded` の resource は VM が退避した細粒度の `BudgetResource` から、`context_committed` と `usage` と error の payload は tree と同じ関数（`terminal_outcome_from`・`outcome_usage`・`audit_error_payload_from`）で決める。このために `Vm` が `BudgetExceeded` の `ControlStop` を error へ写すときに、畳む前の resource を退避し、crate 内で取り出せるようにする（tree の `last_budget_resource`・`take_pending_budget_resource` と同じ意味。読み取ると消費する）。
  - **mid-run の監査失敗**: 配送の途中で sink が `Failed`・不正 ack を返したら、`AuditFailed { withheld, failure }` を返す。`withheld` は tree の `run_audited_driver` が terminal の slice で使う規則と同じ（実行の outcome を `terminal_outcome_from(&outcome, None)` で写す）にする。VM は配送の前に実行を終えているので、language-state の commit / rollback は実行の結果のままである（tree の terminal の slice の後の失敗と同じ。冒頭の逸脱一覧の「Terminal 配送失敗後に rollback しない」の行の範囲）。
  - **usage の読み先**: `run_audited_inner` の panic の捕捉と prepare の失敗で返す `InternalFailure` の usage を、`context.evaluator.budget_usage()` から `context.budget_usage()`（VM の context では VM の usage）に直す。tree の値は変わらない。
  - **crate 内の検査の入口**: 比較 test のために、`#[cfg(test)]` の builder の入口で build の拒否（`AuditSinkWithExperimentalBackend`）を通らずに監査 sink 付きの `VmExperimental` の engine を組めるようにする。`#[cfg(test)]` なので crate の外（`tests/` と公開 API）からは見えない（PR #535 の Q2=A。案 C の `#[doc(hidden)]` の公開入口は採らない）。
- **範囲外**:
  - `ConfigError::AuditSinkWithExperimentalBackend` の撤去、`tests/vm_parity.rs` への監査の軸の追加（audit-vm-triple-c。PR #535 の Q2=A の条件 1）。
  - VM の audit drain queue の byte 計上と、その上限・sink の `Pending` による `Yielded`/`Resumed(AuditBackpressure)`（audit-vm-triple-c）。
  - `audit_slice_fuel` を設定したときの slice 境界の `Yielded`/`Resumed(SliceFuelExhausted)`。VM の経路は `audit_slice_fuel` を見ず、buffer を terminal の後に 1 回で配送する。tree はこの設定で slice ごとに yield するので、設定したときの event 列は tree と一致しない。b の間は build が拒否するので公開 API からは観測できない。c の設計 PR で、拒否を外す前に、VM のトップレベル境界の yield で揃えるか、VM と `audit_slice_fuel` の同時設定を拒否するかを扱う（c の範囲の「トップレベル境界の `Yielded`/`Resumed`」に含める）。
  - fs 4 builtin 以外の host call の triple（audit-host-boundary-scope）。`normalize_for_conformance`（未実装範囲の行のまま）。VM の host function（vm-engine-run-route の決定記録 Q2=A のとおり build で拒否）。
  - 実行の途中の cancel と deadline の位置を tree と揃えること（vm-engine-run-route の範囲外と同じ。受入基準は pre-cancel と、run の開始時点で過ぎている deadline だけを比べる）。
- **変えないもの**: tree の監査付き経路の event 列と outcome（既存の `tests/audit_*.rs` と crate 内の監査の test が期待値を変えずに緑）。sink 無しの `Engine::run`・`run_audited` の tree・VM の観測挙動。`EngineBuilder::build` の公開の挙動（監査 sink と `VmExperimental` の拒否を含む）。`tests/vm_parity.rs` と既知の差分一覧（KD-2〜KD-4）。CLI・alpha facade。
- **done PR で行う逸脱一覧の更新**: 冒頭の逸脱一覧の「VM は host-call triple と flush 点の event を内部 buffer へ積むが」の行を、「VM の監査付き実行（`run_audited`）は crate 内では Started・buffer の配送・Terminal を tree と同じ journal・sink の規則で出すが、build が監査 sink と `VmExperimental` の同時設定を `ConfigError::AuditSinkWithExperimentalBackend` で拒否するため公開 API からは使えない。VM の経路は audit drain queue を数えず、sink の `Pending` を `AuditFailure::Sink` の fail-closed にし、`audit_slice_fuel` を見ない（`Yielded`/`Resumed` は tree-only。audit-vm-triple-c で解消予定）。`HeapBytes` の `BudgetCharged` は tree と一致しない（§15.5）」と書き直す（行は c で消す）。未実装範囲の「VM の audit triple 対応（監査 wiring）」の行は、延期先を audit-vm-triple-c に改める。
- **受入基準**（確かめ方はどれも crate 内の `#[cfg(test)]` の比較 test。PR #535 の Q2=A の条件 2。同じ source・capability・budget・`execution_id`・`FakeClock` を、`TreeWalk` と `VmExperimental` の監査 sink 付きの engine の `run_audited` に流し、sink が受け取った envelope の列と `AuditedOutcome` を比べる。比較から除くのは、`BudgetCharged { resource: HeapBytes }`（残りの順序は保つ。a の決定記録 Q1=A（PR #531））と、Started の `backend`（tree は `TreeWalk`、VM は `VmExperimental` であることを別に assert する）だけである。source は既知の差分一覧の KD-2〜KD-4 の pattern（`for` の反復、REPL の error の入力）に当たらないものにする）:
  - **AVT-AT-06（event 列の一致）**: fs 4 builtin を allow・deny（capability 未 grant と operation 不足）・host error で呼ぶ source、host call の無い source、import する source（link の課金の `BudgetCharged`）で、sink が受け取る envelope（Started・host-call triple・`BudgetCharged`・Terminal の全 field と sequence と順序）が tree と一致する。同じ context で 2 回続けて `run_audited` した 2 回目も、sequence が 0 から、`operation_id` が 0 から振られて一致する。
  - **AVT-AT-07（Terminal）**: `Completed`・`RuntimeError`・`BudgetExceeded`（`ErrorKind` から復元する代表値と原本が違う resource。例: 出力 byte の超過で `OutputBytes`）・`Exited`（書き込みの host call の後の `exit`。`context_committed` と `host_effects_may_remain` が `true`）・pre-cancel の `Cancelled`（Started と Terminal だけ）・run の開始時点で過ぎた deadline の `DeadlineExceeded` で、Terminal の全 field（`outcome`・`error`・`usage`・`import_graph_hash`・`context_committed`・`host_effects_may_remain`）と `AuditedOutcome` が tree と一致する。
  - **AVT-AT-08（fail-closed）**: `ScriptedAuditSink` で、Started の `Failed`（emergency slot の `Terminal(AuditFailure)` と `AuditFailed`、VM は 1 文も実行せず出力も language-state の変化も無い）、host-call event の `Failed`、Terminal の `Failed` の各経路で、sink が受け取る列と `AuditFailed` の `withheld`・`failure` が tree と一致する。VM の経路で sink が `Pending` を返したときは、ticket を cancel して `AuditFailed { failure: AuditFailure::Sink }` を返し、`Yielded`/`Resumed` を出さない（tree とは比べない。下の決定記録 Q1=A）。
  - **AVT-AT-09（redaction policy の注入）**: `audit_redaction_policy_for_test` で既定と違う `policy_id` と policy を渡した engine で、Started の `redaction_policy_id` と host-call event の Path・Body の field が tree と一致する（VM に engine の policy が届く）。
  - **AVT-AT-10（非破壊）**: 公開の `EngineBuilder::build` は今までどおり監査 sink と `VmExperimental` の同時設定を `ConfigError::AuditSinkWithExperimentalBackend` で拒否する。tree の監査付き経路・sink 無しの tree・VM の経路の既存の test（`tests/audit_*.rs`・`tests/vm_parity.rs`・`tests/differential.rs`・`tests/integration.rs`・golden fixture・crate 内の test）が期待値を変えずに緑で、`KNOWN_DIFFS` は変わらない。確かめ方: `cargo test` と `git diff --stat`（`tests/` の既存ファイルを変えない）。
- **想定の変更規模**: `src/` 約 170〜320 行（`src/embedding.rs` の `run_audited_inner` の VM 分岐と VM の driver 60〜110、`flush_events`・`deliver` が読む evaluator の部分を backend で分ける 50〜90、usage の読み先 5〜10、`#[cfg(test)]` の builder の入口 10〜20、`src/vm.rs` の redaction policy の setter・accumulator の drain の入口・細粒度 resource の退避と取り出し 40〜90）。test は約 350〜550 行（比較の実行器と recording sink の組み立て 80〜130、AVT-AT-06 の経路 100〜160、AVT-AT-07 の outcome 80〜120、AVT-AT-08 の fail-closed 60〜100、AVT-AT-09 30〜40）。触る仕組みは監査付き実行の VM 経路 1 つ、受入基準は 5 項目。§6.7 のとおり §14.1 の上限は当てない。90 分に収まる根拠: Started の前の処理・journal・ack・Terminal の組み立ては tree の関数をそのまま使い、VM の実行は vm-engine-run-route の手順を呼ぶだけで、足すのは「VM の buffer を読む」分岐と、VM の入口 3 つ（setter・drain・resource）である。比較の実行器は a の `audit_triple_parity` の source と組み立てを流用できる。

判断の候補（PR #539 に書いたもの。下の決定記録で選ばれた）:

- **Q1**: b の間、VM の監査付き経路で sink が `Pending` を返したときの扱い。A（推奨）: ticket を cancel して `AuditFailure::Sink` で fail-closed にし、`Yielded`/`Resumed` を出さない。c で tree と同じ backpressure に置き換える。B: `Yielded`/`Resumed(AuditBackpressure)` を積まずに ticket の ack を待つ（tree と同じ resend と deadline の確認だけ行う）。C: このスライスで VM に poll_index の counter と `Yielded`/`Resumed(AuditBackpressure)` を足し、tree と同じ event 列にする。

- **決定記録（判断役が選択（PR #539）。Q1=A）**:
  - **Q1（b の間、VM の監査付き経路で sink が `Pending` を返したときの扱い）= A**: ticket を cancel して `AuditFailure::Sink` で fail-closed にし（`AuditFailed` を返す）、`Yielded`/`Resumed` を出さない。c で tree と同じ backpressure に置き換える（上の「実装範囲」の「sink の `Pending`」の箇条と AVT-AT-08 のとおり）。理由: `AuditDelivery::deliver` の `Pending` の分岐（`src/embedding.rs`）は `context.evaluator` の `record_backpressure_yield`・`checkpoint_cancel`・`checkpoint_deadline`・`record_backpressure_resume` を呼ぶので、VM の context では実行に使っていない `Evaluator` に記録することになり、そのままでは使えない。「audit-vm-triple のスライス分割」小節は backpressure（audit drain queue と `Yielded`/`Resumed(AuditBackpressure)`）を c の範囲とし、b を sink が常に `Ack` を返す経路として分けている。b の間は `ConfigError::AuditSinkWithExperimentalBackend` が残るので、この扱いは公開 API から届かない。§10 の目標（`Pending` なら `Yielded(AuditBackpressure)`）との差は成功を装わない失敗の側に倒れ（[マニフェスト](manifesto.md) 原則 6、優先順位の表「構造化された停止・失敗 ＞ best-effort での実行継続」、§10.1 の fail-closed）、done PR で逸脱一覧に書く（原則 9）。変更も 3 案で最も小さい（原則 8）。採らなかった案: B（`Yielded`/`Resumed` を積まずに ack を待つ）は、§10 が `Pending` なら `Yielded(AuditBackpressure)` と定め tree はそれを記録するのに、VM は記録しない列を成功として配送する。同じ sink の応答で backend ごとに event 列が変わり（原則 5）、監査の列が tree と違うまま成功になる（原則 7、§10.2「実行結果は成功だが監査が欠ける状態を作らない」）ので、マニフェストに反しうる。C（VM に poll_index の counter と `Yielded`/`Resumed(AuditBackpressure)` を足す）は、マニフェストには反しないが、分割小節が「VM に yield の境界を足す変更は確かめ方も壊れ方も違う」として c に分けた決定（PR #527）を b へ前倒しする。VM には poll_index の counter も audit drain queue も無く、その設計は c の設計 PR（`audit_slice_fuel` の扱いを含む）でまとめて行う。b の範囲と受入基準が広がり、1 回の実装に収める前提（[開発ループ手順書](loop-runbook.md) §6.7）が崩れる。

#### audit-vm-triple-c 実装スライス（VM の audit backpressure と `ConfigError::AuditSinkWithExperimentalBackend` の撤去）

> 状態: **未実装**（設計のみ）。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。上の「audit-vm-triple のスライス分割」小節の c の行と、audit-vm-triple-b の小節の決定記録 Q2=A（PR #535）の条件 1（`tests/vm_parity.rs` への監査の軸を c の受入基準に入れる）、同じ小節の「範囲外」の `audit_slice_fuel` の扱い（c の設計 PR で扱う）を具体化する。[開発ループ手順書](loop-runbook.md) §6.7 のフェーズのスライスで、§14.1 の上限は当てず 1 回の実装（§14.3 の 90 分、実装役は Opus）に収める。

設計時点（main `9941f25`）の事実:

- 依存の audit-vm-triple-b は done（PR #542）。`run_audited_inner`（`src/embedding.rs`）は、context が VM の状態を持てば `run_audited_driver_vm` を回す。VM の driver は `install_vm_execution_state` → redaction policy の注入 → `run_vm_transactional`（terminal まで一気に回す）→ capability の後始末 → `AuditDelivery::flush_events` の 1 回の配送、の順で、`audit_slice_fuel` を見ない。
- `AuditDelivery::flush_events` は、VM の context では VM の `drain_audit_events`・`drain_budget_charges` を読み、audit drain queue の計上（`audit_queue_admit`）も解放（`audit_queue_release`）もしない。末尾の `debug_assert!` は `context.evaluator.audit_queue_bytes()` を読む（VM の context では実行に使っていない bootstrap の `Evaluator`）。
- `AuditDelivery::deliver` は、VM の context で sink が `Pending` を返すと ticket を cancel して `AuditFailure::Sink` を返す（b の決定記録 Q1=A、PR #539）。tree の context では `context.evaluator` の `record_backpressure_yield` → waker 登録 → `checkpoint_cancel`・`checkpoint_deadline` → `try_take` → 同じ `Arc` batch の再送 → `record_backpressure_resume` の順に回り、上限 `AUDIT_BACKPRESSURE_MAX_RESENDS` で `BackpressureDeadline` にする。`record_backpressure_poll_yield`（`#[cfg(test)]` の poll trace）の usage は `context.evaluator.budget_usage()` を読む。
- tree の audit drain queue（B-2）は `src/eval.rs` の `AuditQueueMeter`（`limit`・`envelope_overhead`・`bytes`）と、`audit_queue_progress`（この slice で 1 文・1 反復以上進めたか）・`yield_for_audit_queue` を `Evaluator` が持つ。buffer へ積む時点で `queued_event_bytes` と envelope 固定部を足し、ack で引き、判定では accumulator の確定済み分（`BudgetLedger::audit_finalized_charge_bytes`、256 charge で切り出された分）を足す。判定は `run_driver` の文と反復の境界だけで行い（`can_yield && audit_queue_exceeded() && !in_driver_call()`。関数本体と callback の中では行わない）、yield は `SliceOutcome::YieldedAuditQueue`（監査上は `Yielded`/`Resumed(AuditBackpressure)`）になる。
- yield/resume の対（`poll_index`・`last_yield_reason`・`last_yield_poll_index`・`saved_yield_before_backpressure`）は `Evaluator` だけが持つ。`Vm` には poll_index の counter も queue の計器も無い。
- VM の実行ループ（`Vm::run_frames`）は、トップレベル（`stop_depth == 0`、frame 1 段）でも途中で返らない。compiler は文の先頭に `Charge(Statement)`、反復の先頭に `Charge(LoopIteration)`、while の back-edge に `Loop` を出す。`map`・`each` などの callback は `run_frames(stop_depth > 0)` の再入で回る。
- `EngineBuilder::build_checked` は、監査 sink と `VmExperimental` の同時設定を `ConfigError::AuditSinkWithExperimentalBackend` で拒否する（公開の `build` だけ。crate 内 test の `build_allowing_audit_sink_with_vm_for_test` は通す）。`ConfigError` は `#[non_exhaustive]`。`audit_slice_fuel` は公開の setter（`EngineBuilder::audit_slice_fuel`、`#[doc(hidden)]` ではない）、queue の上限は test 専用 shim（`audit_budget_for_test`、`#[doc(hidden)]`）で変える。
- [組み込みAPI仕様](embedding-api.md) §3 の目標では、`audit_slice_fuel` は embedder 向けの契約ではなく、test から監査下の実 yield を観測するための内部 surface（`audit_budget_for_test` と同じく `#[doc(hidden)]` の test 用の扱い）である。今の公開は同 spec の逸脱一覧の行（loop:drift #429 D-133）で、fix-engine-config-audit-fields（todo）が直す予定である。どちらの状態でも、設定した値が VM で効かないことに変わりはない（test 用の surface になっても `tests/` の統合 test が使う）。
- tree の監査付き経路は、tree だけが `HeapBytes` の `BudgetCharged` を出す（a の決定記録 Q1=A、PR #531）。この event も tree の queue に計上されるので、同じ上限でも queue の byte 数は tree の方が大きくなりうる。
- `tests/vm_parity.rs` は公開 API だけで tree と VM を比べ、軸（`Axis`）に監査は無い。`KNOWN_DIFFS` は KD-2〜KD-4。

割り方: 分けない（1 本。下の判断の候補 Q3）。触るのは監査付き実行の VM 経路の backpressure（queue の計上・トップレベル境界の yield・sink の `Pending`）で、b が作った VM の driver と配送の分岐の続きである。build の拒否は、backpressure が揃った同じ PR で外す（分割小節の「b の間に外すと、backpressure の無い VM 監査が使えてしまう」と同じ理由で、c の中でも backpressure より先に外さない）。`audit_slice_fuel` の slice 境界の yield は、tree の判定点が関数本体の中と式の operand 境界にも及び、VM の実行ループに別の停止点を足す変更になるので、このスライスに入れない（下の判断の候補 Q2。推奨案 A では build で拒否し、後続のスライスへ送る）。

- **実装範囲**（判断の候補 Q1〜Q3 は推奨案 A で書いた。判断役が Q1=A・Q2=A・Q3=A を選んだ（PR #556）。下の決定記録）:
  - **yield/resume の対の共有**: `poll_index` の発番（`checked_add`、溢れたら internal error）・`last_yield_reason`・`last_yield_poll_index`・`saved_yield_before_backpressure` と、`record_backpressure_yield` / `record_backpressure_resume` の pair の規則を、tree と VM が同じ型・同じ関数で持つ（例: `src/audit.rs` に状態の型を置き、`Evaluator` と `Vm` がそれを持つ）。VM 専用の写しを作らない（片方だけ直る差を作らないため。[マニフェスト](manifesto.md) 原則 5・原則 8。a の「triple の構築・flush・push は tree と同じ共有関数を呼ぶ」と同じ方針）。0 へ戻す時点は tree と同じく実行の入口（VM の `begin_execution`・`begin_repl_submission`）。tree の観測挙動は変えない。
  - **queue の計器の共有**: `AuditQueueMeter` と admit・release・判定（`audit_queue_bytes`・`audit_queue_exceeded` の意味）を tree と VM が同じ型・同じ関数で持つ。VM の判定に足す確定済み分は VM の ledger（`self.budget`）の `audit_finalized_charge_bytes` を使う。上限と envelope 固定部は tree と同じく据え直しの後に設定する（`set_audit_queue` に当たる VM の入口）。sink 無しの経路と REPL では計器を持たない（判定は常に偽）。
  - **配送の分岐**: `flush_events` は VM の context でも、accumulator から直接 drain した `BudgetCharged` を queue へ計上し、ack ごとに解放する（tree と同じ位置）。末尾の `debug_assert!` は context の backend に応じた計器を読む。`deliver` の `Pending` は、VM の context でも tree と同じ手順（yield の記録 → waker → cancel・deadline の checkpoint → `try_take` → 同じ batch の再送 → resume の記録、上限で `BackpressureDeadline`）を通す。読む先（yield/resume の記録・checkpoint）だけを backend で分け、手順そのものは 1 つにする。VM の checkpoint は VM の ledger の `checkpoint_cancel`・`checkpoint_deadline`（`begin_execution` で据えた token と clock）を使う。`record_backpressure_poll_yield` の usage は `context.budget_usage()` を読む。b の `Pending` の分岐（`context.vm.is_some()` で ticket を cancel する腕）は消す。
  - **VM のトップレベル境界の yield**: VM の実行ループが、トップレベル（frame 1 段で、callback の再入の中ではない）の文と反復の境界で、この区切りで 1 文・1 反復以上進めていて queue が上限以上なら、`Yielded(AuditBackpressure)` を buffer へ積んで実行を中断し、facade の VM の driver へ戻れるようにする。driver は `flush_events` で buffer を配送して queue を 0 へ戻し、`Resumed(AuditBackpressure)` を積んでから続きを回す（tree の `run_audited_driver` の `YieldedAuditQueue` と同じ順。§8 規則8）。判定点は tree の `run_driver` と同じ位置に置く: 文の境界は文の `Charge(Statement)` を実行する前、反復の境界は本体の末尾から次の反復の条件・次の要素の評価へ進む前（while の `Loop` の back-edge に当たる位置。for と `continue` の前方 jump の位置は実装時に tree と突き合わせて決め、受入基準 AVT-AT-13 のケースで一致を確かめる）。関数本体と callback の中では判定しない（tree の `!in_driver_call()` と `can_yield`）。中断と再開の方式（実行ループがトップレベルで返る形にして driver が回し直すか、など）は問わないが、REPL の commit・rollback の checkpoint（`run_repl_chunk` の `frames`・`globals`・`try_handlers`・fuel・stack の journal）と、`exit` の「実行済みの文まで」の commit（vm-engine-run-route の決定記録 Q3=A）は中断をまたいでも 1 回の実行として保つ。sink 無しの経路と CLI の VM は判定しない（計器が無い）ので、観測挙動は変わらない。
  - **mid-run の監査失敗**: トップレベル境界の yield の配送で sink が `Failed`・不正 ack・`BackpressureDeadline` になったら、tree の `run_audited_driver` の yield の途中の失敗と同じく、VM の実行を中断した位置で畳んで（実行の開始時点へ rollback）、`AuditFailed { withheld: Cancelled, failure }` を返す。
  - **build の拒否の撤去**: `ConfigError::AuditSinkWithExperimentalBackend` の variant と `build_checked` の判定を消す（`#[non_exhaustive]` の enum の variant の削除。alpha の公開 API の互換は求めない、[マニフェスト](manifesto.md)「目指さないもの」）。crate 内 test の入口 `build_allowing_audit_sink_with_vm_for_test` は不要になるので消し、使っている test は公開の `build` に置き換える。
  - **`audit_slice_fuel` と VM（判断の候補 Q2 の推奨案 A）**: 監査 sink・`audit_slice_fuel`・`VmExperimental` を同時に設定した build を、新しい `ConfigError::AuditSliceFuelWithExperimentalBackend` で拒否する（sink の無い build では `audit_slice_fuel` は効かないので拒否しない）。slice 境界の `Yielded`/`Resumed(SliceFuelExhausted)` を VM で tree と同じ位置に出すことは、後続のフェーズのスライス `audit-vm-slice-fuel`（`slices.toml` に todo で登録する）へ送る。
  - **`tests/vm_parity.rs` の監査の軸**（PR #535 の Q2=A の条件 1）: `Axis::Audit` を足し、監査 sink 付きの `TreeWalk` と `VmExperimental` の engine に同じ source・capability・budget・`execution_id`・`FakeClock` を流して、sink が受け取った envelope の列を比べる。比べる前に除くのは、`BudgetCharged { resource: HeapBytes }`（後ろの sequence を詰める）、`ExecutionStarted` の `backend`、usage（`Terminal`・`Yielded`・`Resumed`）の heap の数値（`live_heap_bytes`・`reserved_heap_bytes`・`peak_heap_bytes`）だけである（a の決定記録 Q1=A（PR #531）、b の比較 test の `comparable` と同じ）。ケースは次を含む（ケース名は `audit/<名前>`）: fs 4 builtin の allow・deny・host error、host call の無い source、import する source、sink の `Pending` が 1 回で Ack になる配送（host-call event と Terminal）、sink の `Failed`、queue の上限が小さい実行（下の AVT-AT-13）。VPD-AT-01 の自己検査に `Audit` の軸のケースを足す。
- **範囲外**:
  - `audit_slice_fuel` を設定したときの VM の slice 境界の yield（`audit-vm-slice-fuel`。判断の候補 Q2）。
  - engine 全体の audit drain queue の上限（16 MiB、`audit-queue-engine-limit`、blocked）と、queue の上限の判定を関数本体の中でも行うこと（冒頭の逸脱一覧の「トップレベル境界だけの soft limit」の行。tree と同じく VM も soft limit のまま）。
  - `HeapBytes` の `BudgetCharged` と absolute heap の tree との一致（§15.5、fix-heap-charge-audit-notify は blocked）。
  - fs 4 builtin 以外の host call の triple（audit-host-boundary-scope）、`normalize_for_conformance`、VM の host function（build で拒否のまま）、実行の途中の cancel・deadline の位置を tree と揃えること（b の範囲外と同じ）。
  - CLI の VM（監査 sink を持たない）、alpha facade、scheduler の engine（sink を持たない）。
- **変えないもの**: tree の監査付き経路の event 列と outcome（`tests/audit_*.rs` と crate 内の監査の test が期待値を変えずに緑）。sink 無しの `Engine::run`・`run_audited` の tree・VM の観測挙動。CLI。`KNOWN_DIFFS` の KD-2〜KD-4（判断の候補 Q1 の推奨案 A のとおり、AVT-AT-13 の中くらいの上限のケースで差が出たときだけ 1 項目足す）。
- **期待を変える既存の test**（撤去と置き換えの対象。PR 本文に一覧で書く）: `src/embedding.rs` の `audit_sink_with_experimental_backend_is_rejected`（拒否の確認。build が通ることの確認に置き換える）、`avt_at_10_public_build_still_rejects_audit_sink_with_vm`（同じ）、`avt_at_08_fail_closed_matches_tree` の VM の `Pending` のケース（ticket の cancel と `AuditFailure::Sink` の確認。tree と同じ backpressure の比較に置き換える）。これ以外の既存の test の期待は変えない。
- **done PR で行う逸脱一覧の更新**: 冒頭の逸脱一覧の「VM の監査付き実行（`run_audited`）は crate 内では Started・buffer の配送・Terminal を tree と同じ journal・sink の規則で出すが」の行を消し、残る差を「VM の監査付き実行は、`HeapBytes` の `BudgetCharged` が tree と一致しない（§15.5）。同じ理由で Terminal・`Yielded`・`Resumed` の `usage` の heap の数値も一致しない」（Q1 で差を既知の差分一覧に足したなら、queue の上限の yield の位置がその分ずれうることも）と、「監査 sink・`audit_slice_fuel`・`VmExperimental` の同時設定を build が `ConfigError::AuditSliceFuelWithExperimentalBackend` で拒否する（`audit-vm-slice-fuel` で解消予定）」の行に書き直す。未実装範囲の「VM の audit triple 対応（監査 wiring）」の行を消す。[組み込みAPI仕様](embedding-api.md)の逸脱一覧に、`audit_slice_fuel` の拒否の行（延期先 `audit-vm-slice-fuel`）を足す。その行には fix-engine-config-audit-fields との関係も書く: そのスライスで `audit_slice_fuel` が test 用の扱いになっても、`ConfigError::AuditSliceFuelWithExperimentalBackend` は公開の `ConfigError` に残る。variant を残すか消すかは、先に入る方のスライス（fix-engine-config-audit-fields か `audit-vm-slice-fuel`）で扱う。
- **受入基準**（AVT-AT-11〜14 の確かめ方は crate 内の `#[cfg(test)]` の比較 test と、`tests/vm_parity.rs` の監査の軸。比べ方は上の「`tests/vm_parity.rs` の監査の軸」の除外と同じ。source は既知の差分一覧の KD-2〜KD-4 の pattern に当たらないものにする）:
  - **AVT-AT-11（sink の `Pending` の backpressure）**: `ScriptedAuditSink` で host-call event・終了時の `BudgetCharged`・Terminal の配送に `PendingThenAck` を返すと、VM でも `Yielded(AuditBackpressure)` と同じ `poll_index` の `Resumed(AuditBackpressure)` が tree と同じ位置に入り、sink が受け取る列と `AuditedOutcome` が tree と一致する。永続 `Pending` のまま cancel された（または deadline を過ぎた）実行は、tree と同じく `AuditFailed { failure: BackpressureDeadline }` になり、ticket が cancel される。test の poll trace に `YieldReason::AuditBackpressure` が VM でも積まれる。
  - **AVT-AT-12（queue の計上）**: VM の監査付き実行で、buffer へ積んだ event と accumulator の確定済み分が tree と同じ関数で queue へ計上され、ack で解放され、各 flush の後に queue が 0 になる（`debug_assert!` が VM の計器を読む）。sink 無しの VM の実行と REPL では計器が無く、yield しない。確かめ方: crate 内の test（VM の計器の値を、同じ event 列を tree の計器に通した値と比べる）。
  - **AVT-AT-13（トップレベル境界の yield）**: `audit_budget_for_test` で `max_pending_bytes` を 1 回の host-call triple より小さくした実行で、トップレベルの while・for（`continue` を含む）・if と try の本体・条件の中の host call の各 source について、`Yielded`/`Resumed(AuditBackpressure)` の位置と数を含む列が tree と一致する（この上限では、host call の後の最初のトップレベル境界で必ず yield するので、tree だけの `HeapBytes` の byte 数は位置を変えない。ただしこれは、yield の flush から次の host call までのあいだのトップレベルで、tree の accumulator の `HeapBytes` のグループが `CHARGE_FLUSH_THRESHOLD`（256 charge、`src/audit.rs`）に届かない source に限る。届くと、切り出された確定済み分が `audit_finalized_charge_bytes` として判定に足され、tree だけがその境界で yield しうる。このケースの source はこの条件を満たすものにし、届く source（例: トップレベルで `push` を 300 回回す for）は下の中くらいの上限のケースと同じく判断の候補 Q1 の推奨案 A の既知の差分として扱う）。関数本体の中と `map`・`each` の callback の中の host call の連続では、関数・callback から戻るまで yield しない（B-2 の B2-AT-09 と同じ）。上限が 1 件の event より小さくても前進し、yield と resume だけを繰り返さない。`Resumed` の後の REPL の commit・rollback と `exit` の commit が中断しない実行と同じになる。中くらいの上限（数回の host call で上限に達する値）のケースも `tests/vm_parity.rs` に入れ、tree と一致すればそのまま、`HeapBytes` の計上の差で位置がずれれば既知の差分一覧に `Axis::Audit` の 1 項目を足す（判断の候補 Q1 の推奨案 A）。
  - **AVT-AT-14（build）**: 公開の `EngineBuilder::build` が、監査 sink と `VmExperimental` の同時設定を通し、`run_audited` が VM で回る（Started の `backend` が `VmExperimental`）。`ConfigError::AuditSinkWithExperimentalBackend` は無い。監査 sink・`audit_slice_fuel`・`VmExperimental` の同時設定は `ConfigError::AuditSliceFuelWithExperimentalBackend` で拒否し、sink の無い `audit_slice_fuel` と `VmExperimental`、監査 sink と `audit_slice_fuel` と `TreeWalk` は今までどおり通る。確かめ方: crate 内の test と `tests/vm_parity.rs` の監査の軸（公開 API から VM の監査付き実行に届く）。
  - **AVT-AT-15（差分テストの監査の軸と非破壊）**: `tests/vm_parity.rs` に `Axis::Audit` と上の監査のケースがあり、`KNOWN_DIFFS` と実際の差が完全一致する（増えるのは AVT-AT-13 の Q1 の 1 項目だけ）。VPD-AT-01 の自己検査が `Audit` の軸の差を報告する。上の「期待を変える既存の test」以外の既存の test（`tests/audit_*.rs`・`tests/vm_parity.rs` の既存の軸・`tests/differential.rs`・`tests/integration.rs`・golden fixture・crate 内の test）が期待値を変えずに緑。確かめ方: `cargo test` と `git diff`（`tests/` の既存ファイルの変更が `tests/vm_parity.rs` の追加だけであること）。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B5（audit sink）。VM の監査付き実行が公開 API から使えるようになる。TM-011（event の drop・reorder）は、sequence・Started/Terminal・fail-closed を tree と同じ関数で通し、backpressure の対と mid-run の失敗を tree と比べる AVT-AT-11・AVT-AT-13 と既存の TM-AT-11 で確かめる。TM-010（audit event への漏えい）は b の redaction policy の注入のまま（AVT-AT-09 と TM-AT-10）で、このスライスは payload を変えない。TM-017（backend 差）は、同じ入力で event 列が変わらないことを `tests/vm_parity.rs` の監査の軸（AVT-AT-15）で gate する。queue の上限は TM-006・TM-018 の memory の枯渇に対する監査側の上限で、VM でも同じ上限で止まることを AVT-AT-12・AVT-AT-13 で確かめる。B2（capability dispatcher）・B3（host function）は変えない。
- **想定の変更規模**: `src/` 約 220〜420 行（yield/resume の対と queue の計器を tree と VM で共有する型への移動 60〜120、VM のトップレベル境界の判定と中断・再開 60〜120、VM の driver の yield の loop と mid-run の失敗 30〜60、`flush_events`・`deliver` の backend の分岐 30〜60、build の撤去と新しい拒否 15〜30、VM の入口（計器の設定・checkpoint の読み出し）20〜30）。test は約 450〜700 行（`tests/vm_parity.rs` の監査の実行器と `Axis::Audit` 150〜250、ケース 100〜150、crate 内の AVT-AT-11〜14 の比較 test 150〜250、置き換える既存の test 30〜50）。触る仕組みは監査付き実行の VM 経路の backpressure 1 つ、受入基準は 5 項目。§6.7 のとおり §14.1 の上限は当てない。90 分に収まる根拠: 配送の手順・journal・ack・pair の規則は tree の関数を共有して呼ぶだけで、VM に足すのは判定点と中断・再開である。比較の実行器は b の `audit_vm_triple_b_tests` の組み立てと `comparable` を、ケースは `tests/audit_queue_bytes.rs` の source を流用できる。b（PR #542）は `src/`・`tests/` で約 1400 行の差分を 1 回で入れている。

判断の候補（この PR に書いたもの）:

- **Q1**: queue の計上に tree だけの `HeapBytes` の `BudgetCharged` が入るため、中くらいの上限で yield の位置が tree と VM でずれうる。その扱い。A（推奨）: VM は自分が積んだ event を tree と同じ関数で数える。小さい上限のケースで位置の完全一致を確かめ、中くらいの上限のケースも `tests/vm_parity.rs` に入れて、ずれれば既知の差分一覧に 1 項目足す。B: 同じ数え方で、中くらいの上限のケースは差分テストに入れず、逸脱一覧の行だけで記録する。C: `HeapBytes` の `BudgetCharged` を tree と VM の両方で queue の計上から外す。
- **Q2**: `audit_slice_fuel` を設定した監査付きの VM 実行の扱い。A（推奨）: 監査 sink・`audit_slice_fuel`・`VmExperimental` の同時設定を新しい `ConfigError::AuditSliceFuelWithExperimentalBackend` で拒否し、VM の slice 境界の yield は後続のフェーズのスライス `audit-vm-slice-fuel`（todo）へ送る。B: このスライスで VM に slice fuel の yield を tree と同じ位置（関数本体の中と式の operand 境界を含む）で入れる。C: VM は `audit_slice_fuel` を見ずに 1 slice で回し、逸脱一覧に書く。D: VM はトップレベル境界だけで slice fuel の yield を入れ、関数本体の中の位置の差を既知の差分一覧に載せる。
- **Q3**: このスライスを分けるか。A（推奨）: 分けない（1 本）。B: c1（VM の queue・トップレベル境界の yield・sink の `Pending` の backpressure。build の拒否は残し、crate 内の比較 test で確かめる）と c2（build の拒否の撤去・`audit_slice_fuel` の扱い・`tests/vm_parity.rs` の監査の軸）に分ける。

- **決定記録（判断役が選択（PR #556）。Q1=A・Q2=A・Q3=A）**:
  - **Q1（queue の計上に tree だけの `HeapBytes` の `BudgetCharged` が入り、中くらいの上限で yield の位置がずれうることの扱い）= A**: VM は自分が積んだ event を tree と同じ関数で数える。小さい上限のケースで位置の完全一致を確かめ、中くらいの上限のケースも `tests/vm_parity.rs` に入れて、ずれれば既知の差分一覧に `Axis::Audit` の 1 項目を足す（上の「実装範囲」と AVT-AT-13・AVT-AT-15 のとおり）。理由: 各 backend は自分が実際に溜めている event をすべて数えるので、ホストが設定した上限（§10.2・§11 の `max_pending_bytes`）はどちらの backend でも守られる（[マニフェスト](manifesto.md) 原則 1・原則 3）。残る差は yield の位置だけで、根は既に記録済みの heap の通知の差にある（a の決定記録 Q1=A（PR #531）、§15.5 は absolute heap の byte 単位の一致を求めない）。A はその差を CI の gate に載せ、heap が揃ったときに項目を消せる（原則 5・原則 9、優先順位の表「再現可能な検証」、[開発ループ手順書](loop-runbook.md) §6.7「今ある差を既知の差分一覧としてテストに持つ」）。採らなかった案: B（中くらいの上限のケースを差分テストに入れず逸脱一覧だけに書く）は、build の拒否を外して公開 API から観測できるようになる差が差分テストに載らず、PR #535 の Q2=A の条件 1（公開される差を gate で見る）の趣旨に沿わない。C（`HeapBytes` を両方の queue の計上から外す）はマニフェストに反しうる（原則 1・原則 3。queue に実際に溜まっている event を数えないと、ホストが設定した上限を超えて memory が溜まりうる。tree の B-2 の挙動も変わる）。
  - **Q2（`audit_slice_fuel` を設定した監査付きの VM 実行の扱い）= A**: 監査 sink・`audit_slice_fuel`・`VmExperimental` の同時設定を `ConfigError::AuditSliceFuelWithExperimentalBackend` で拒否し、VM の slice 境界の yield は `audit-vm-slice-fuel`（todo、`slices.toml` に登録済み）へ送る。理由: 効かない設定を黙って受け付けず、backend ごとに違う event 列を公開 API に出さない（原則 6、優先順位の表「構造化された停止・失敗 ＞ best-effort での実行継続」「一貫した意味論」）。PR #535 の Q2=A（backpressure の無い VM 監査を公開しないために拒否を残した）と vm-engine-run-route の決定記録 Q2=A（host function の拒否）と同じ形で、§2.1 の VM は experimental である。原則 4（負荷の平準化）が VM で使えない間は、拒否という明示の結果と `slices.toml` の延期先で見える。`audit_slice_fuel` は公開の setter で、tree の slice fuel の yield は `run_driver` の文・反復の境界に限られない（上の設計時点の事実）。採らなかった案: B（c の中で tree と同じ位置に slice fuel の yield を入れる）は、マニフェストには反しないが、VM の実行ループに queue とは別の停止点（関数本体の中・式の operand 境界）を足す変更で、分割小節が c の範囲とした「トップレベル境界の backpressure」を越え、§6.7 の 1 回の実装に収まる根拠が無い（原則 8・原則 9）。C（VM が `audit_slice_fuel` を無視する）はマニフェストに反しうる（原則 4・原則 5。ホストが選んだ slice の分割が VM で黙って効かず、同じ設定・入力で event 列が backend ごとに変わる）。D（トップレベル境界だけで yield する）はマニフェストに反しうる（原則 5。tree と違う位置の yield を公開する）。
  - **Q3（このスライスを分けるか）= A**: 分けない（1 本）。理由: Q2=A で slice fuel を外したので、VM に足すのは queue の計上・トップレベル境界の判定と中断・再開・`Pending` の手順の共有に限られ、想定規模は b（PR #542、約 1400 行を 1 回）より小さい。1 本なら、backpressure と build の拒否の撤去と `tests/vm_parity.rs` の監査の軸が同じ PR で揃い、公開 API からの差分テストで確かめた状態で入る（§6.7「大きさ」、分割小節の「拒否は backpressure が揃った時点で外す」、原則 9）。実装役が 90 分に収まらないと分かったら、止まって分割の候補を出す。採らなかった案: B（c1・c2 に分ける）は、マニフェストには反しないが、c1 の間は公開 API から届かない変更が crate 内の test だけで積まれ、設計・レビュー・審査の往復が 1 回増える。分ける理由になる「90 分に収まらない」根拠が今は無い。
- **決定記録（実装 PR #557 で出した判断の候補。判断役が選択（PR #557）。Q1=A）**:
  - **Q1（VM の queue の上限の判定点に、tree の `run_driver` と同じ block（if・else・try・catch の本体）の末尾を足し、上限が `Resumed` 1 件の計上 byte 数より小さいときも yield の数を tree と一致させるか）= A**: 今のまま（冒頭の逸脱一覧の VM の監査付き実行の行に記録）にし、VM に block の末尾の判定点を足す後続のフェーズのスライス `audit-vm-block-end-boundary`（todo、`parent = "VM parity"`、`slices.toml` に登録）へ送る。実装の事実: VM の判定点は文の境界（`Charge(Statement)` の前）・反復の境界（back-edge の `Loop` の前）・トップレベルの末尾だけで、上限が `Resumed` 以上なら列は tree と一致する（AVT-AT-13 は 400 byte で確かめた）。上限が 0・1・64 では resume の直後の queue だけで次の境界が yield するため、tree の方が block の末尾の分だけ多く yield する（3 反復の while で tree 15 回・VM 12 回）。理由: (1) 差が出る上限は `#[doc(hidden)]` の `audit_budget_for_test` でしか届かず（公開 setter は無く既定は 1 MiB）、公開 API から届く上限では event 列は tree と一致する。(2) どちらの backend もトップレベルの文・反復の境界で上限を判定するので、ホストの上限は守られる（[マニフェスト](manifesto.md) 原則 1・原則 3）。残る差は逸脱一覧に書き、後続のスライスで消す（原則 5・原則 9）。(3) block の末尾の印を足すと compiler の出力と本小節の判定点の記述が変わり、設計 PR で決める範囲で §6.7 の 1 回の実装の割り方を越える（原則 8・原則 9。本小節の Q2=A・KD-5 の Q1=A と同じ「差を記録して後続へ送る」形）。採らなかった案: B（このスライスの中で compiler の side table に block の末尾を持たせる）は、マニフェストには反しないが、compiler と spec の判定点の記述に及ぶ変更を設計・レビューなしに実装 PR へ足すことになる。C（tree の判定から block の末尾を外す）はマニフェストに反しうる（原則 5）うえ、本小節の「変えないもの: tree の監査付き経路の event 列と outcome」と B-2 の B2-AT-06 の挙動を後退させる。後続のスライスの受入基準の候補: `Resumed` より小さい上限のケースを `tests/vm_parity.rs` の `Axis::Audit` に入れて一致を gate する（この差は今 `KNOWN_DIFFS` に載っておらず逸脱一覧だけで見えるため）。

追記（D-155、kamonabe の決定（回答箱 #492 の要確認 3 への回答 A））: 上の決定記録 Q1=A が KD-5 を既知の差分一覧に足した形は、「VM parity フェーズのスライス分割」小節の追記のとおり一覧の使い方に当たらないとし、KD-5 を `fix-audit-vm-heap-queue-kd5` で消す。本小節と #556・#557 の実装はそのまま残す。

#### vm-engine-run-route 実装スライス（`Engine::run` が `VmExperimental` のとき `ExecutionContext` で VM を回す経路）

> 状態: **未実装**（設計のみ）。上の「audit-vm-triple のスライス分割」小節の決定記録 Q1=A（PR #527）と、audit-vm-triple-b の小節の決定記録 Q1=A（PR #535）の具体化。[開発ループ手順書](loop-runbook.md) §6.7 のフェーズのスライスで、既知の差分一覧（`tests/vm_parity.rs` の `KNOWN_DIFFS`）の KD-1 を消す。[組み込みAPI仕様](embedding-api.md)の E9 の残りのうち、run 経路の Engine 統合を行う。本小節は設計時点の記録で、現在の逸脱・未実装範囲は各 spec の逸脱一覧が正本である。

設計時点（main `82ebf03`）の事実:

- 埋め込み API の `ExecutionContext`（`src/embedding.rs`、crate root では `EmbeddingContext`）は評価状態として `Evaluator` だけを持つ。`Engine::run` / `run_for_repl` / `run_audited`（sink 無し）は `run_guarded`（`catch_host_unwind`）→ `run_inner` → `prepare_program`（engine の照合・保持 source の再 parse・`GraphModules::prepare`）→ `execute_program`（`install_execution_state` で budget・clock・token の据え直し、pre-cancel の判定、引数・capability・言語 revision・host function registry の注入）→ `run_transactional`（`begin_execution_from_graph` と `run_slice` の loop、`terminal_from_run_error` で outcome へ写す）の順に進み、`EngineConfig` の `backend` を見ない。`src/embedding.rs` は `Compiler`・`Vm` を参照しない（[組み込みAPI仕様](embedding-api.md)の逸脱一覧の行、loop:drift #352 D-65）。
- crate root の `Engine`（`src/engine.rs`、alpha facade）は `Engine::new()` / `with_limits` で作り、`Backend` の設定を持たない。§13（[組み込みAPI仕様](embedding-api.md)）は `Engine::new()`・`execute(...)`・引数なしの `ExecutionContext::new()` を alpha API とし、Release N で削除するとしている。
- `tests/vm_parity.rs` の `Mode::Context` は、tree をこの alpha facade の `Engine::execute` で流し、VM は `Run::NoRoute` を返す。KD-1 は `axis: Route`・`pattern: "matrix/context_prev/*"` の 1 項目である。VPD-AT-01 の自己検査（`vpd_at_01_compare_reports_each_axis` の `route` のケース）も `run_vm(Mode::Context, …)` の `NoRoute` で Route の軸の差を作っている。VPD-AT-02 の `vpd_at_02_matrix_covers_every_combination` は、`KNOWN_DIFFS` に `Axis::Route`・`matrix/context_prev/*` の項目があることを assert している。
- VM 側に要る部品はある。CLI の VM REPL（`src/main.rs`）は `Compiler` と `Vm::new_repl_with_budget` を 1 つの session で持ち、submission ごとに `begin_repl_submission(config)`・`LinkedScript::expand_for_repl`（展開済み module の表に対する展開）・`charge_link_graph`・`compile_repl_line`・`run_repl_chunk` を呼ぶ。`Vm` は `set_capabilities`・`set_script_args`・`set_language_revision`・`take_pending_exit`・`budget_usage` を持つ。
- `Vm::begin_repl_submission(config)` は `BudgetLedger::begin_repl_submission(config, None, <ledger が持っていた token>)` を呼び、clock を渡さず token も据え直さない。ledger は reserve のたびに `check_cancel`・`check_deadline`（clock があるときだけ）を見るので、clock と token を渡せば VM でも cancel と deadline が効く。
- `Vm::run_repl_chunk` は `run_frames` が `Err` を返すと、kind を問わず frame・global・stack・fuel を入力の開始時点へ戻す。`exit()`（`ErrorKind::ProcessExit`）でも戻す。§10 規則5（[組み込みAPI仕様](embedding-api.md)）は `Exited` を commit とし、tree はそうしている。CLI の VM REPL は `exit` で session を終えるので、今は観測できない。
- `Vm` は host function registry を持たず、登録 host function を呼ぶ経路が無い。`HostFunctionRegistry::is_empty` はある。
- `EngineBuilder::build` は監査 sink と `VmExperimental` の同時設定を `ConfigError::AuditSinkWithExperimentalBackend` で拒否する（撤去は audit-vm-triple-c）。

割り方の理由: 1 本のスライスにする（分けない）。KD-1 は「前の実行で context に残った変数を次の実行で使う」ケースの経路の欠けで、消すには context の継続（VM の状態の持ち越し）・transaction（commit / rollback）・outcome の写像が揃っている必要がある。「単発の run」と「継続」に分けると、前半の後も `matrix/context_prev/*` は経路を持たず KD-1 は消えないので、前半だけでは差分テストで確かめられない。そのかわり、90 分に収めるため次を範囲外へ出す: CLI の VM 経路を Engine API に載せること、`Engine::compile` の backend compile（`CompileDiagnosticCode::Backend`）、VM の host function、監査（audit-vm-triple-b・c）、alpha facade と scheduler の handle 経路。手順は CLI の VM REPL がすでに持つ並び（展開 → 課金 → compile → 実行）を、tree の `install_execution_state` と同じ据え直しの順で `src/embedding.rs` に置く作業で、新しい仕組みを作らない。

- **実装範囲**:
  - **context の状態**: `ExecutionContext::new(engine)` が `engine.config().backend` を見て、tree なら今の `Evaluator`、`VmExperimental` なら VM の状態（`Compiler`（REPL の compile 状態）・REPL 形の `Vm`・展開済み module の表（`ModuleId` → `SourceHash`））を持つ。field は private のままで、公開 API の形は変えない。`clear_user_state` は VM の状態も作り直す。`budget_usage` は VM の usage を返す。`force_yield_at_every_boundary_for_test` は VM の context では何もしない（doc に書く）。
  - **run の VM 経路**: `Engine::run`・`run_for_repl`・`run_audited`（sink 無し）は、context が VM の状態を持つとき、`run_guarded` の中（panic の捕捉・poison・`running` の扱い・engine の照合・保持 source の再 parse は tree と共有）で次を順に行う。順序は tree の `install_execution_state` → `run_transactional` に合わせる。
    1. request の budget・clock・cancellation token を VM の ledger へ据え直す（使用量と peaks を 0 から数え直し、live heap は持ち越す。tree の `rearm_budget_for_repl` と同じ意味）。このために clock と token を受け取る crate 内の `Vm` の入口を足す。CLI が使う `begin_repl_submission(config)` の挙動は変えない。
    2. pre-cancel: token が cancel 済みなら、命令 0 で `Cancelled { usage }` を返す（tree と同じ。language-state を変えない）。
    3. 引数・capability・言語 revision を `Vm` へ注入する。
    4. link が確かめた graph から、context の展開済みの表に対して import を展開し（`expand_from_graph`、CLI の `expand_for_repl` と同じ規則）、root source と新しく展開した module を `charge_link_graph` で課金する。
    5. `compile_repl_line` で compile し、`run_repl_chunk` で実行する。失敗した実行は compiler の状態も実行の開始時点へ戻す（CLI の VM REPL と同じ）。
    6. outcome は tree と同じ写像（`terminal_from_run_error` の kind ごとの分け方）で作る。写像を tree と VM で 1 つの関数にする（usage と pending exit を引数に取る形へ直してよい。tree の観測挙動は変えない）。
    7. 後始末: capability を context に持ち越さない（[組み込みAPI仕様](embedding-api.md) §10 規則7。tree の `clear_capabilities` と同じ）。
  - **transaction**: `Completed`・`Exited` は commit、それ以外の terminal は実行の開始時点へ rollback する（[組み込みAPI仕様](embedding-api.md) §10 規則5）。VM の `run_repl_chunk` を、`ErrorKind::ProcessExit` では rollback せずに「実行済みの文まで」を commit するよう直す（下の決定記録 Q3=A）。VM は top-level の scope で初期化済みの local の数を数えておき、`Exited` のときは frame を top-level の 1 つへ、stack をその数の slot へ、try handler を空へ切り詰め、compiler の top-level locals もその数へ戻す。block の中の local と、`exit` の呼び出し途中の一時値・callee frame は残さない。`exit` までに実行した global・cell の書き換えは残す。これで `exit` の後の `let` は次の実行で未定義の名前になり、関数・block の中の `exit` でも `exit` までに実行した top-level の binding だけが残る（tree と同じ）。CLI の VM REPL は `exit` で session を終えるので、CLI の観測挙動は変わらない。展開済み module の表へ新しい module を足すのも commit したときだけにする（tree の module marker と同じ）。
  - **host function**: `VmExperimental` で、空でない host function registry を設定した build を、`EngineBuilder::build` が新しい `ConfigError::HostFunctionsWithExperimentalBackend` で拒否する（下の決定記録 Q2=A。`AuditSinkWithExperimentalBackend` と同じ形）。
  - **差分テスト**: `tests/vm_parity.rs` の `Mode::Context` を、tree・VM とも埋め込み API（`Engine::builder()` で `TreeWalk` と `VmExperimental`（`allow_experimental_backend(true)`）の engine を作り、`retain_source` 付きの `compile` → `link` → `EmbeddingContext` で `run`）で流すように変える（下の決定記録 Q1=A）。budget と capability は他の流し方と同じ（`config()` と `capture_capabilities`）。outcome は、`Completed` を `Ok` として、それ以外は variant と `ExecutionError` の field を比べる（`Step` の形は実装 PR で決めてよい）。KD-1 を `KNOWN_DIFFS` から消す。VPD-AT-01 の自己検査は、Route の軸の差を合成した `Run::NoRoute` で作る形に直し、Route の軸と `NoRoute` は残す（後のスライスで経路の欠けを一覧へ載せられるようにするため）。`vpd_at_02_matrix_covers_every_combination` の KD-1 の存在の assert は外す（`matrix/context_prev/*` の Route の項目が一覧に無いことの検査へ直してよい）。
  - **context のケース**: 名前 `context/<名前>` のケースを足し、tree と VM で全軸を比べる: 2 回目の実行の `RuntimeError` の後に 3 回目で値が戻っていること、2 回目の `exit(3)` が `Exited { code: 3 }` で、3 回目でその実行の binding が残っていること、fuel の上限を小さくした実行の `BudgetExceeded` と rollback、pre-cancel の `Cancelled`（usage を含む）、`FakeClock` を request の作成後に deadline へ進めてから run した `DeadlineExceeded`、1 回目に stdout を grant して 2 回目に empty の capability で run した実行の `print` の拒否（capability を持ち越さない）、`ExecutionRequest::with_arguments` の引数を `args()` で読む実行、同じ module を import する実行を 2 回続けたときの 2 回目の import の課金と値（resolver は vm-parity-diff-b の `linked/` と同じ組み立て）。
- **既知の差分一覧**: KD-1 を消す。新しい経路で出た差は、原因がこのスライスの配線（据え直し・展開・写像・commit / rollback）にあれば、このスライスで直す。原因が VM の中の既存の差で、今ある項目と同じ原因なら、その項目の pattern で受ける（KD-2・KD-3 の `matrix/*/for_*` は `context_prev` にも当たる）。それ以外は `KD-5` 以降として足し、PR 本文に一覧（ID・軸・説明・件数）を書く（vm-parity-diff-b と同じ）。KD-2〜KD-4 の中身は変えない。
- **変えないもの**: alpha facade（`src/engine.rs` の `Engine` / `ExecutionContext`、scheduler の handle 経路）。CLI（`src/main.rs`）の tree・VM の経路と観測挙動。tree の観測挙動。既存の test の期待値（`tests/integration.rs`・`tests/differential.rs`・golden fixture・`tests/vm_parity.rs` の他のケースと KD-2〜KD-4）。
- **範囲外**:
  - CLI の VM 経路（file/stdin・REPL）を Engine API に載せること（[組み込みAPI仕様](embedding-api.md)の逸脱一覧の CLI の VM 経路の行。E9 の残り）。
  - `Engine::compile` の backend compile と `CompileDiagnosticCode::Backend`（同じ逸脱一覧の行の compile 側、loop:drift #429 D-132）。このスライスでは VM の compile error は run の中で起き、tree と同じ写像で `RuntimeError` になる。
  - VM で host function を呼ぶこと（決定記録 Q2=A のとおり build で拒否する）。cooperative host function の `YieldedHostCall` の待ちも VM には無い。
  - `Engine::run_audited` の VM 経路と監査 sink（audit-vm-triple-b・c。build の拒否はそのまま）。
  - alpha facade の `Engine::execute` / `create_execution` の VM 経路（決定記録 Q1=A）。VM の slice yield・pause/resume（冒頭の未実装範囲の行のまま）。
  - 実行の途中の cancel の位置と、ledger の reserve 以外の確認点での deadline の位置を tree と揃えること。このスライスの受入基準は pre-cancel と、run の開始時点で過ぎている deadline だけを比べる。
- **done PR で行う逸脱一覧の更新**:
  - 本書冒頭の未実装範囲の「VM 適合 gate のうち audit 以外の残り」の行: 既知の差分一覧の項目から KD-1 を消し、残りの項目（KD-2〜KD-4 と、このスライスで足した項目）に書き直す。
  - [組み込みAPI仕様](embedding-api.md)の逸脱一覧の「`Engine::run` は `EngineConfig` の `Backend` を見ず」の行: run 側の記述を消し、compile 側（`Engine::compile` が backend compile をせず `CompileDiagnosticCode::Backend` を返さない、D-132）と EMB-AT-17 の VM 側（CLI）だけを残す。`VmExperimental` で空でない host function registry を build で `ConfigError::HostFunctionsWithExperimentalBackend` により拒否する行を、延期先（E9 の残り。VM に host function が入るときに拒否を外す）つきで足す（決定記録 Q2=A の条件）。
- **受入基準**:
  - **VRR-AT-01（経路）**: `VmExperimental` の engine の `ExecutionContext` は VM の状態を持ち、`Engine::run`・`run_for_repl`・`run_audited`（sink 無し）は VM で実行する。`TreeWalk` の engine は今までどおり tree で実行する。確かめ方: crate 内の `#[cfg(test)]` の test（context の状態の種類と、run の後の VM の usage）。
  - **VRR-AT-02（KD-1 の消去）**: `tests/vm_parity.rs` の `matrix/context_prev/*` を tree と VM の両方の `Engine::run` で流して全軸で比べ、KD-1 が `KNOWN_DIFFS` から消え、gate（一覧に無い差・差の出ない項目の検査）が通る。確かめ方: test と、PR 本文の差分一覧（消した項目・足した項目）。
  - **VRR-AT-03（継続と transaction）**: 上の「context のケース」のうち `RuntimeError`・`Exited`・`BudgetExceeded` の各ケースと、`exit` の commit の境界のケース（`let a = 1` / `exit(3)` / `let b = 2` の次の実行で `a` を読むものと `b` を読むもの、関数の中の `exit`、block の中の `exit`。決定記録 Q3=A の条件 1）で、outcome（variant・`ExecutionError` の field・`Exited` の code）、出力、usage、次の実行で見える値（commit / rollback の結果、未定義の名前の error を含む）が tree と VM で全軸一致する。`Exited` の実行で `exit` までに実行した top-level の binding だけが次の実行に残る。確かめ方: `tests/vm_parity.rs` の `context/` のケース。
  - **VRR-AT-04（制御と注入）**: pre-cancel の `Cancelled`、run の開始時点で過ぎた deadline の `DeadlineExceeded`、capability を持ち越さないこと、引数、2 回続けた import の各ケースで、outcome・出力・usage が tree と VM で一致する。確かめ方: `tests/vm_parity.rs` の `context/` のケース。
  - **VRR-AT-05（host function の拒否）**: `VmExperimental` で空でない registry を設定した build が `ConfigError::HostFunctionsWithExperimentalBackend` を返し、空の registry の `VmExperimental` と、registry を設定した `TreeWalk` の build は今までどおり成功する。確かめ方: test。
  - **VRR-AT-06（非破壊）**: alpha facade・CLI・tree の観測挙動を変えない。既存の test が期待値を変えずに緑で、KD-2〜KD-4 は変わらない。例外は `tests/vm_parity.rs` の、KD-1 と `Mode::Context` の経路なしを前提にした 2 か所（VPD-AT-01 の自己検査の `route` のケースと、`vpd_at_02_matrix_covers_every_combination` の KD-1 の存在の assert）だけで、上の「差分テスト」のとおり直す。確かめ方: `cargo test` と `git diff --stat`（`src/engine.rs`・`src/main.rs` を触らない）。
- **想定の変更規模**: `src/` 約 280〜510 行（`src/embedding.rs` の context の状態と VM 経路 180〜300、`src/vm.rs` の clock・token を受け取る入口と capability の後始末 20〜40、`exit` の「実行済みの文まで」の commit（初期化済みの top-level local の数の記録、frame・stack・try handler の切り詰め、compiler の top-level locals を戻す入口。決定記録 Q3=A）40〜90、outcome の写像の共有 20〜40、`ConfigError` の variant と build の検査 15〜30）。test は約 330〜550 行（`tests/vm_parity.rs` の `Mode::Context` の付け替えと自己検査 80〜150、`context/` のケース 180〜300（`exit` の境界の 4 ケースを含む）、crate 内の経路と build の test 50〜100）。触る仕組みは埋め込み API の run 経路の backend 分岐 1 つ、受入基準は 6 項目。§6.7 のとおり §14.1 の上限は当てない。90 分に収まる根拠: VM 側の手順は CLI の VM REPL に、据え直しの順序は tree の `install_execution_state` に、どちらも既にあり、組み合わせて置く作業である。`exit` の切り詰めは、`run_repl_chunk` が既に持つ checkpoint（frame・stack の長さ・try handler）と同じ場所で、巻き戻しの代わりに「初期化済みの数」まで切る分岐を足すもので、compiler 側は top-level locals の数を戻す入口 1 つで済む。新しい仕組みではなく既存の transaction の分岐なので、追加の 40〜90 行を含めても 90 分に収まる見込みである。

判断の候補（この PR に書いたもの。下の決定記録で選ばれた）:

- **Q1**: KD-1 の「`Engine::execute`」の側、つまり `Backend` を持たない alpha facade（crate root の `Engine`）に VM の経路を作るか。A（推奨）: 作らない。alpha facade は tree のままにし、差分テストの `Mode::Context` を tree・VM とも埋め込み API の `Engine::run` で流す形へ付け替えて KD-1 を消す。B: alpha facade に backend を選ぶ入口（例: `Engine::with_backend`）を足し、`Engine::execute` でも VM を回す。C: tree は alpha facade の `Engine::execute`、VM は埋め込み API の `Engine::run` で流して比べる。
- **Q2**: `VmExperimental` の engine に登録 host function があるときの扱い。A（推奨）: `EngineBuilder::build` が `ConfigError::HostFunctionsWithExperimentalBackend` で拒否する。B: 拒否せず、VM で host function の名前を呼ぶと未定義の名前の `RuntimeError` になる差を逸脱一覧に書く。C: このスライスで VM に host function の呼び出しを足す。

- **決定記録（判断役が選択（PR #537）。Q1=A・Q2=A・Q3=A）**:
  - **Q1（alpha facade に VM の経路を作るか）= A**: 作らない。alpha facade は tree のままにし、`tests/vm_parity.rs` の `Mode::Context` を tree・VM とも埋め込み API の `Engine::run` で流す形へ付け替えて KD-1 を消す。理由: backend を選ぶ場所は[組み込みAPI仕様](embedding-api.md) §3 の目標では `EngineConfig.backend`（埋め込み API の builder）だけで、alpha facade の `Engine::new()`・`execute(...)` は同 §13 で Release N に削除する alpha API である（main `82ebf03` の `src/engine.rs` に `Backend`・`Vm` の参照は無い）。そこへ入口を足さずに KD-1 を消せるので公開 API を広げない（[マニフェスト](manifesto.md) 原則 8、優先順位の表「小さく監査可能な中核」）。tree と VM を同じ `Engine::run`・同じ budget・capability で流すので、出た差を backend の差として読める（原則 5・原則 9）。alpha facade には backend の選択が無いので、tree のままでも「同じ設定で backend ごとに結果が変わる」経路は生じない。採らなかった案: B（alpha facade に backend の入口を足す）は削除予定の API に公開の入口を足し、scheduler の handle 経路まで VM に載せることになり原則 8 に反しうる。範囲も 1 本のスライスに収まらない（[開発ループ手順書](loop-runbook.md) §6.7）。C（tree は alpha facade、VM は `Engine::run` で比べる）は別の API どうしの比較になり、budget の既定・transaction・outcome の写像の差と backend の差を切り分けられず、原則 5・原則 9 に反しうる。
  - **Q2（`VmExperimental` の engine に登録 host function があるときの扱い）= A**: `EngineBuilder::build` が `ConfigError::HostFunctionsWithExperimentalBackend` で拒否する。理由: `Vm` に host function を呼ぶ経路が無い（`src/vm.rs` に registry の参照が無い）以上、登録された host function が VM で黙って消える設定は、実行前に構造化されたエラーで止めるのが原則 5（backend ごとに結果を変えない）・原則 6（失敗を制御可能な結果にする）と優先順位の表「構造化された停止・失敗 ＞ best-effort での実行継続」に沿う。既存の `ConfigError::AuditSinkWithExperimentalBackend`（PR #535 の Q2）と同じ形で一貫し、VM に host function が入るときに外せる。公開 enum に variant が 1 つ増えるが、alpha 期間の実験 backend に限った拒否で、逸脱一覧に延期先と合わせて書くので原則 8 に反しない。**条件**: 実装 PR は[組み込みAPI仕様](embedding-api.md)の逸脱一覧にこの拒否の行（延期先は E9 の残り）を足す（上の「done PR で行う逸脱一覧の更新」のとおり）。採らなかった案: B（拒否せず未定義の名前の `RuntimeError` の差を逸脱一覧に書く）は、同じ設定・入力で tree は host function を呼び VM は `RuntimeError` になる差が公開 API に出るので原則 5 に反しうる。C（このスライスで VM に host function を足す）は VM の builtin 経路と `YieldedHostCall` の待ちに触れ、KD-1 を消す 1 項目のスライスの範囲を超える（手順書 §6.7、原則 8）。host function の VM 対応は別に設計する。
  - **Q3（VM の `Exited` の commit で、`exit` の後の `let` の compiler local と、関数・block の中の `exit` の frame・stack・block local をどこまで残すか）= A**: 「実行済みの文まで」を commit する（上の「transaction」の箇条の切り詰め）。理由: [組み込みAPI仕様](embedding-api.md) §10 規則5 は `Completed` / `Exited` だけが language-state を commit すると定め、本書 §2.1 は tree を規範 backend とし、backend は結果差を許す determinism input ではないとしている。tree は `exit` の後の文を実行しないので、commit されるのは `exit` までに実行した binding だけである。VM をこれに揃えれば、このスライスが `Engine::run` の VM 経路を公開した時点で、同じ入力・設定から次の実行の結果が backend で分かれない（[マニフェスト](manifesto.md) 原則 5、優先順位の表「一貫した意味論 ＞ backend 固有の最適化」）。レビューの反例（`let a = 1` / `exit(3)` / `let b = 2` の後に `b` を読む）は main `82ebf03` の `src/vm.rs` の `run_repl_chunk`（frame・global・handler の checkpoint と一括の巻き戻し）で確かめた。commit の境界を spec に書き受入基準で確かめられる形にすることは原則 9 にも沿う。**条件**: (1) VRR-AT-03 に「`exit` の後の `let` を次の実行で参照する」「関数の中の `exit`」「block の中の `exit`」のケースを足し、tree と VM で全軸を比べる。(2) 想定の変更規模をこの切り詰めの分だけ見直す（下の「想定の変更規模」に反映した）。採らなかった案: B（このスライスでは VM の `Exited` を rollback のままにし、差を一覧に載せて別スライスへ送る）は、VM の経路を公開しながら `Exited` の commit / rollback が backend で分かれ、§10 規則5 と違う動きが公開 API から観測できるので原則 5 に反しうる。スライスは小さくなるが（原則 8）、優先順位の表では一貫した意味論が先である。C（宣言済みの local をすべて残し、実行しなかった `let` の slot を `null` で埋める）は、`exit` の後の `let` の名前が tree では未定義・VM では `null` になり、名前の解決という言語挙動が backend で分かれるので原則 5 に反しうる。実行していない文の binding を commit する点で §10 規則5 の趣旨とも合わない。

#### audit-vm-slice-fuel のスライス分割

> 状態: 設計のみ（本小節と次の小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。

`slices.toml` の `audit-vm-slice-fuel`（audit-vm-triple-c の決定記録 Q2=A（PR #556）で登録した延期先。冒頭の逸脱一覧の「監査 sink・`audit_slice_fuel`・`VmExperimental` の同時設定を、`EngineBuilder::build` が `ConfigError::AuditSliceFuelWithExperimentalBackend` で拒否する」の行）を、[開発ループ手順書](loop-runbook.md) §6.7 のフェーズのスライスとして設計する。§6.7「大きさ」のとおり §14.1 の上限は当てず、1 回の実装（§14.3 の 90 分、実装役は Opus）で終わる量に割る。元の id `audit-vm-slice-fuel` は下の 2 つに置き換えて残さない（audit-vm-triple の分割と同じ扱い。判断の候補 Q1 の推奨案 A で書き、判断役が Q1=A を選んだ（PR #562）。a の小節の決定記録）。

設計時点（main `bb926a6`）の事実:

- tree の slice fuel の yield は `Evaluator::run_driver_inner`（`src/eval.rs`）の `can_yield && (slice_exhausted() || forced_yield_due())` で判定する。判定するのは driver ループの各段で、トップレベルに限らない。[実行予算・協調実行仕様](execution-control.md) §14 の tree-expr-continuation e1〜e4 と fuel-bulk-chunk-yield で、yield 可能点は (1) トップレベルと driver 上の関数本体（文レベルの呼び出し・式 frame の呼び出し）の文/反復境界、(2) 呼び出しを含む式の operand 境界と call の引数の境界（`needs_expr_frame` が真の式）、(3) `map`・`filter`・`each` の要素ごとの境界と callback 本体の文/反復境界、(4) `join`・`contains`（List）・`sort` の 256 要素・16 KiB の chunk 境界、になっている。呼び出しも反復も含まない区間には置かない（execution-control §4.2「yield 可能点に挟まれた区間の slice 超過」）。
- 同じ境界で slice fuel と audit drain queue の上限の両方に当たると、tree は slice fuel を先に判定するので `Yielded(SliceFuelExhausted)` になる。queue の上限と cancel・deadline の checkpoint は文/反復境界だけで行い、式 frame の段の間（(2)）では行わない。
- tree の監査付き実行の driver（`run_audited_driver`、`src/embedding.rs`）は `run_slice(slice_fuel)` を回し、slice ごとに `flush_events` で配送する。`slice_fuel` は監査 sink があるときだけ `audit_slice_fuel.unwrap_or(u64::MAX)`（`install_execution_state`）で、sink の無い実行では効かない。yield の途中の監査失敗は `abort_session` で畳み、`AuditFailed { withheld: Cancelled }` にする。
- yield/resume の対（`AuditYieldPairs`）と queue の計器（`AuditQueueMeter`）は tree と VM で同じ型を持つ（audit-vm-triple-c）。VM は queue の上限の yield だけを `VmRunStep::Yielded` で返し、`run_audited_driver_vm` が `resume_repl_chunk` で続ける。VM の判定点は frame 1 段（`at_audit_queue_top_level`）の `Charge(Statement)`・`Loop`・`Return` の前と、トップレベルの末尾だけである。
- VM のユーザー関数の呼び出しは `run_frames(0)` の同じループで frame を積む（Rust の再帰をしない）ので、関数本体の中や式の途中（operand は value stack に載っている）で ip を進めずに戻れば、resume で続きから回せる。`map`・`filter`・`each` の callback は `run_frames(target_depth)` の再入（Rust の再帰）で回るので、callback の中では戻れない。`join`・`contains`・`sort` は builtin の 1 回の呼び出しの中で走り切る。
- fuel の課金点は tree と VM で揃っていて、`committed.fuel` は exact に一致する（execution-control §14「F-1 実装スライス」、§15.5 の注記）。yield の位置の観測（`Yielded` の `usage` の fuel と、host-call event との前後）は、yield 可能点の集合が課金の列の上で一致すれば一致する。
- テスト用の強制 yield フック（`ExecutionContext::force_yield_at_every_boundary_for_test`、`unstable-bytecode` 限定・`#[doc(hidden)]`）は、`VmExperimental` の context では何もしない。
- VM の `Engine::run`（sink 無し）・CLI・scheduler の engine は slice fuel の yield を持たない（[実行予算・協調実行仕様](execution-control.md)の未実装範囲「VM の式レベル continuation」）。本スライスは監査付き実行の `audit_slice_fuel` だけを扱う。

| スライス | 範囲 | 依存 | 状態 |
|---|---|---|---|
| audit-vm-slice-fuel-a | VM の `run_frames(0)` のループに、tree の yield 可能点 (1)・(2) に当たる slice fuel の判定点を置き、監査付き実行で `Yielded`/`Resumed(SliceFuelExhausted)` を tree と同じ位置に出す。強制 yield フックを VM でも効かせ、crate 内で tree と比べる。公開の build の拒否は残す | audit-vm-triple-c | ready（下の小節） |
| audit-vm-slice-fuel-b | VM の `map`・`filter`・`each` の callback を中断できる形にし（(3)）、`join`・`contains`・`sort` の chunk 境界（(4)）を yield 可能点にする。`ConfigError::AuditSliceFuelWithExperimentalBackend` を撤去し、`tests/vm_parity.rs` の `Axis::Audit` に slice fuel のケースを足す | audit-vm-slice-fuel-a | todo（a の done の後に設計し、受入基準を採番する） |

割り方の理由:

- (1)・(2) と (3)・(4) は VM の中で別の作りになる。(1)・(2) は、frame と operand がすでに heap の上の明示状態なので、判定点を置いて戻るだけである。(3) は callback の再入（Rust の再帰）を、要素の位置と途中の結果を持つ明示の状態に変える変更で、tree では e4 として別のスライスだった。(4) も tree では fuel-bulk-chunk-yield として別のスライスだった。1 本にすると、判定点の対応づけ・callback の continuation・bulk builtin の chunk の 3 つを 1 回で入れることになり、90 分に収まる根拠が無い。
- 公開の build の拒否は、b で (3)・(4) まで揃ってから外す。a の間に外すと、callback の中や bulk builtin の中で slice を使い切った VM の実行が tree より後で yield し、backend ごとに違う event 列が公開 API に出る（audit-vm-triple-c の決定記録 Q2=A の理由と同じ。[マニフェスト](manifesto.md) 原則 5・原則 6）。
- a は crate 内の比較 test で確かめる。強制 yield フックを VM でも効かせれば、全 yield 可能点で yield させた列を tree と比べられ、課金 0 の境界も含めて yield 可能点の集合の一致を固定できる（tree の TEC-AT-01 と同じ確かめ方）。

追記（audit-vm-slice-fuel-a の実装 PR #577 の判断。判断役が選択（PR #577）、Q1=A。上の表と理由は設計時点の記録として書き換えない）: b の範囲に次を足す。`ConfigError::AuditSliceFuelWithExperimentalBackend` を外す前に、builtin 名を global のユーザー関数で上書きした呼び出しで VM の式の入口・operand の yield 可能点が tree とずれうる差（a の compiler が式 frame にするかを識別子 callee の静的な束縛で決めるため。冒頭の逸脱一覧の行と a の小節の決定記録）を解消し、上書きのケースを差分テスト（AVSF-AT-01 と同じ強制 yield の比較か、`tests/vm_parity.rs` の `Axis::Audit`）に足す。

#### audit-vm-slice-fuel-a 実装スライス（VM の実行ループの slice fuel の yield 可能点と `Yielded`/`Resumed(SliceFuelExhausted)`）

> 状態: **未実装**（設計のみ）。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。上の「audit-vm-slice-fuel のスライス分割」小節の a の行を具体化する。[開発ループ手順書](loop-runbook.md) §6.7 のフェーズのスライスで、§14.1 の上限は当てず 1 回の実装（§14.3 の 90 分、実装役は Opus）に収める。下の実装範囲から決定記録（PR #562）までは最初の設計 PR（main `bb926a6`）の記録で、yield 可能点の (a)(b)・block の末尾・「判定の順」・想定の変更規模は、後半の「再設計（main `16038ae`。issue #563 の判断の反映）」で置き換える。決定記録 Q3=A（PR #562）のうち「side table は chunk の heap の課金に含めない」は、その後の「chunk の heap の課金の再設計（kamonabe の決定、issue #565 は B）」で置き換える。

- **実装範囲**（判断の候補 Q1〜Q3 は推奨案 A で書いた。判断役が Q1=A・Q2=A・Q3=A を選んだ（PR #562）。下の決定記録）:
  - **slice の計器の共有**: slice の開始時の committed fuel（`slice_fuel_base`）・上限（`slice_fuel_limit`）・判定（`slice_exhausted`。使用量は slice 開始時からの台帳の committed fuel の差で、上限以上なら真）を、tree と VM が同じ型・同じ関数で持つ（例: `src/budget.rs` か `src/audit.rs` に型を置き、`Evaluator` と `Vm` がそれを持つ）。VM 専用の写しを作らない（audit-vm-triple-c の yield/resume の対・queue の計器と同じ方針。[マニフェスト](manifesto.md) 原則 5・原則 8）。tree の観測挙動は変えない。前進の記録（tree の `audit_queue_progress`・`expr_progress`、強制 yield フックの前進保証）の意味も tree と同じにする。
  - **VM の yield 可能点（判断の候補 Q3 の推奨案 A）**: compiler が、tree の yield 可能点 (1)・(2)（上の分割小節の事実）に当たる命令の位置を chunk の side table（ip の集合）に記録する。bytecode（opcode の列）は変えない。side table は chunk の heap の課金（`bytecode_chunk`）に含めない（code・constants の長さで有界な compiler の補助情報で、VM の heap の数値を tree から遠ざけないため。§15.5）。VM の `run_frames(0)` のループは、その位置の命令を実行する前に、slice の上限を使い切っている（または強制 yield フックが効いている）なら、ip を進めずに戻る。callback の再入（`stop_depth > 0`）の中では判定しない（b の範囲）。frame の深さは問わない（関数本体の中でも yield する）。位置の対応は tree と同じ課金の列の上で決め、(a) 文/反復境界は queue の判定点と同じ命令（`Charge(Statement)` の前、反復の back-edge の前。for と `continue` の位置は audit-vm-triple-c と同じく tree と突き合わせる）、(b) 式の operand 境界と call の引数の境界は、tree の `needs_expr_frame` が真の式について、operand i の命令列の末尾の次（operand i+1 の先頭、または演算・呼び出しの命令）に置く。if・else・try・catch の本体の末尾（block の末尾）は tree の slice fuel の判定点ではないので置かない（queue の判定点の block の末尾は `audit-vm-block-end-boundary` の範囲）。
  - **判定の順**: 同じ位置で slice fuel と queue の上限の両方に当たれば `SliceFuelExhausted` を出す（tree と同じ）。queue の上限の判定は今のまま frame 1 段の文/反復境界だけで行い、式の operand 境界では行わない。cancel・deadline の checkpoint の位置は変えない（audit-vm-triple-c の範囲外と同じ）。
  - **中断と再開**: `VmRunStep::Yielded` に yield の事由を持たせ（`AuditBackpressure` か `SliceFuelExhausted`）、slice fuel の yield でも §8 規則7 のとおり accumulator を flush してから `Yielded(SliceFuelExhausted)` を buffer へ積む。`AuditYieldPairs::record_yield` を使い、poll_index の枯渇は internal error。resume（`resume_repl_chunk`）は最初の命令より前に対の `Resumed` を積み、slice の計器を張り直す（tree の `run_slice` の先頭と同じ順）。yield は transaction の境界ではない（§10 規則7。REPL の checkpoint・`exit` の commit は中断をまたいで 1 回の実行として行う。audit-vm-triple-c と同じ）。instruction watchdog の tick・total fuel は yield で戻さない。
  - **VM の driver**: `install_execution_state` が決める slice fuel（監査 sink があるときだけ `audit_slice_fuel.unwrap_or(u64::MAX)`）を VM にも渡し、`run_audited_driver_vm` が slice ごとに `flush_events` で配送して resume する（tree の `run_audited_driver` と同じ順）。yield の配送の途中の監査失敗（sink の `Failed`・不正 ack・`BackpressureDeadline`）は、audit-vm-triple-c と同じく `abort_suspended_repl_chunk` で畳んで `AuditFailed { withheld: Cancelled, failure }` を返す。
  - **強制 yield フック（判断の候補 Q2 の推奨案 A）**: `ExecutionContext::force_yield_at_every_boundary_for_test` を `VmExperimental` の context でも効かせ、VM の全 yield 可能点（上の side table の位置）で slice 残量に関係なく yield させる（前進保証は tree と同じ）。surface は今のまま（`unstable-bytecode` 限定・`#[doc(hidden)]`）。doc comment の「VM では何もしない」を、b の範囲（callback の中・bulk builtin の chunk 境界）では yield しないことに書き直す。
  - **crate 内の比較の入口**: 公開の build は監査 sink・`audit_slice_fuel`・`VmExperimental` の同時設定を拒否したままなので、crate 内の test だけが通す入口（`#[cfg(test)]`）を置いて比べる。b の撤去と一緒に消す。
  - **旧 id の延期先の付け替え**（PR #562 のレビューの指摘）: `src/embedding.rs` の `ConfigError::AuditSliceFuelWithExperimentalBackend` の doc comment・`EngineBuilder::build` の中のコメント・`run_audited_driver_vm` の doc comment が延期先として書いている `audit-vm-slice-fuel`（この設計 PR で a・b に置き換えて消した id）を、`audit-vm-slice-fuel-b` に直す。観測挙動は変えない。
- **範囲外**:
  - `map`・`filter`・`each` の callback の中と、`join`・`contains`・`sort` の chunk 境界の yield 可能点（b）。a の間、これらの中で slice を使い切った VM の実行は、callback・builtin から戻った後の最初の yield 可能点で yield する（tree より後）。公開の build が拒否するので公開 API からは観測できない。
  - `ConfigError::AuditSliceFuelWithExperimentalBackend` の撤去と `tests/vm_parity.rs` の `Axis::Audit` への slice fuel のケースの追加（b）。
  - sink の無い VM の `Engine::run`・CLI・scheduler の engine の slice yield（execution-control の未実装範囲「VM の式レベル continuation」）。
  - queue の上限の判定点に block の末尾を足すこと（`audit-vm-block-end-boundary`）、`HeapBytes` の `BudgetCharged`（KD-5）。
- **変えないもの**: tree の観測挙動（`tests/audit_*.rs`・`tests/scheduler_api.rs`・crate 内の tree の test が期待値を変えずに緑）。`audit_slice_fuel` を設定しない VM の監査付き実行の event 列（`tests/vm_parity.rs` の `Axis::Audit` と `KNOWN_DIFFS`）。sink の無い VM の実行・CLI・REPL。公開の `EngineBuilder::build` の拒否。bytecode の opcode の列と verifier。
- **受入基準**（確かめ方は crate 内の `#[cfg(test)]` の比較 test。比べ方は audit-vm-triple-c の `Axis::Audit` の除外（`HeapBytes` の `BudgetCharged`・Started の `backend`・usage の heap の数値）と同じ。source は KD-2〜KD-5 の pattern と、`map`・`filter`・`each`・`join`・`contains`・`sort` を含まないものにする）:
  - **AVSF-AT-01（強制 yield フックで yield 可能点の集合が一致）**: 強制 yield フックを有効にした監査付き実行で、トップレベルの while・for（`continue` を含む）・if・try、文レベルのユーザー関数の呼び出し（再帰を含む）、呼び出しを含む二項演算・単項演算・index・List/Dict リテラル・f-string・call の引数の各 source について、sink が受け取る列（`Yielded`/`Resumed(SliceFuelExhausted)` の数・`poll_index`・`usage` の fuel を含む）と `AuditedOutcome` が tree と一致する。
  - **AVSF-AT-02（実際の slice fuel）**: `audit_slice_fuel` を 16 から数段階（1 回の文の課金より小さい値を含む）変えた実行で、host call（fs 4 builtin の allow・deny）を関数本体の中と式の operand の位置に含む source を流し、sink が受け取る列と `AuditedOutcome` が tree と一致する。`audit_slice_fuel` を設定しない実行は `Yielded`/`Resumed(SliceFuelExhausted)` を出さない。
  - **AVSF-AT-03（queue の上限・backpressure との組み合わせ）**: `audit_budget_for_test` で queue の上限を小さくし、slice fuel と同じ境界で当たる source で事由が `SliceFuelExhausted` になる。slice fuel の yield の配送に sink が `PendingThenAck` を返すと `Yielded`/`Resumed(AuditBackpressure)` の対が tree と同じ位置に入る。yield の配送で sink が `Failed` を返すと `AuditFailed { withheld: Cancelled }` になり、context の言語状態は実行の前と同じ（tree と一致）。
  - **AVSF-AT-04（transaction と終了の経路）**: slice fuel の yield をまたいで、成功（commit）・未捕捉 error（rollback）・`exit`（実行済みの文まで commit）・fuel の上限（`BudgetExceeded`）の各終了で、`AuditedOutcome`・Terminal・次の実行から見える context の状態が tree と一致し、slice fuel を設定しない VM の実行とも（`Yielded`/`Resumed` を除いて）一致する。
  - **AVSF-AT-05（非破壊）**: 公開の `EngineBuilder::build` が監査 sink・`audit_slice_fuel`・`VmExperimental` の同時設定を今までどおり `ConfigError::AuditSliceFuelWithExperimentalBackend` で拒否する。`tests/` の既存ファイルの期待値（`tests/vm_parity.rs` の `KNOWN_DIFFS` を含む）と golden fixture を変えずに `cargo test` が緑。確かめ方: `cargo test` と `git diff`（`tests/` の既存ファイルを変えていないこと）。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B5（audit sink）。TM-011（event の drop・reorder）は、`Yielded`/`Resumed` の対を tree と同じ `AuditYieldPairs` で作り、列を tree と比べる AVSF-AT-01〜03 と既存の TM-AT-11 で確かめる。TM-017（backend 差）は AVSF-AT-01・02 で、公開 API へ出すのは b（a の間は build の拒否のまま、AVSF-AT-05）。TM-005（CPU の占有）は、slice fuel の yield がホストへ制御を返す経路で、VM でも関数本体の中と式の途中で返ることを AVSF-AT-01・02 で確かめる（[マニフェスト](manifesto.md) 原則 1・原則 4）。TM-010（payload の漏えい）は payload を変えないので既存の TM-AT-10 のまま。B2（capability dispatcher）・B3（host function）は変えない。
- **想定の変更規模**: `src/` 約 220〜420 行（slice の計器の共有の型への移動 40〜80、compiler の yield 可能点の side table 60〜120、VM の判定と中断・再開（`VmRunStep` の事由を含む）40〜80、VM の driver の slice の loop と slice fuel の受け渡し 30〜60、強制 yield フックの VM 経路 20〜40、crate 内の比較の入口 10〜20、doc comment の更新 10〜20）。test は約 350〜550 行（比較の実行器 100〜150、AVSF-AT-01 の source の matrix 100〜150、AVSF-AT-02〜04 150〜250）。触る仕組みは VM の slice fuel の yield 可能点 1 つ、受入基準は 5 項目。§6.7 のとおり §14.1 の上限は当てない。90 分に収まる根拠: 中断・再開・配送・失敗の畳み方は audit-vm-triple-c の `VmRunStep` と `run_audited_driver_vm` を事由で分けるだけで、新しく作るのは side table と判定点である。比較の実行器は c の `audit_vm_triple_c` の比較 test の組み立てを流用できる。c（PR #557）は同じ範囲の VM の中断・再開を 1 回で入れている。

判断の候補（この PR に書いたもの）:

- **Q1**: `audit-vm-slice-fuel` を分けるか。A（推奨）: a（VM の実行ループの yield 可能点。build の拒否は残す）と b（callback と bulk builtin の chunk の yield 可能点・build の拒否の撤去・`tests/vm_parity.rs` のケース）に分ける。B: 分けない（1 本）。C: a の範囲だけを入れて build の拒否も外し、callback・bulk builtin の中の yield の位置の差を `KNOWN_DIFFS` に載せる。
- **Q2**: VM の yield 可能点の集合が tree と一致することをどう確かめるか。A（推奨）: テスト用の強制 yield フックを VM でも効かせ、全 yield 可能点で yield させた列を tree と比べる（AVSF-AT-01）と、実際の slice fuel の比較（AVSF-AT-02）の両方。B: フックは VM で何もしないままにし、実際の slice fuel の値を変えた比較（AVSF-AT-02）だけで確かめる。
- **Q3**: VM の yield 可能点を bytecode の上でどう表すか。A（推奨）: compiler が chunk の side table（ip の集合）に記録し、opcode の列は変えない。side table は chunk の heap の課金に含めない。B: 新しい opcode（例: `YieldPoint`）を出す。C: 実行時の規則で決める（例: fuel を課金する命令の前で毎回判定する）。

- **決定記録（判断役が選択（PR #562）。Q1=A・Q2=A・Q3=A）**:
  - **Q1（`audit-vm-slice-fuel` を分けるか）= A**: a（VM の `run_frames(0)` のループの yield 可能点 (1)・(2)。公開の build の拒否は残す）と b（callback (3)・bulk builtin の chunk (4)・拒否の撤去・`tests/vm_parity.rs` のケース）に分ける（上の分割小節と `slices.toml` のとおり）。理由: a の間も `ConfigError::AuditSliceFuelWithExperimentalBackend` が残るので、backend ごとに違う `Yielded` の位置が公開 API に出ない（[マニフェスト](manifesto.md) 原則 5・原則 6、優先順位の表「一貫した意味論」「構造化された停止・失敗」。audit-vm-triple-c の決定記録 Q2=A（PR #556）と同じ形）。(1)(2) は frame と operand が明示状態で判定点を置いて戻るだけ、(3) は callback の再入を明示状態に変える変更、(4) は builtin を chunk で中断する変更で、tree でも e4・fuel-bulk-chunk-yield として別のスライスだった（[実行予算・協調実行仕様](execution-control.md) §14）。1 回の実装に収まる量に割る（[開発ループ手順書](loop-runbook.md) §6.7「大きさ」、原則 8・原則 9）。a が crate 内の test だけで確かめられる間が 1 回できる点は費用として認めるが、AVSF-AT-05 が拒否の維持を固定する。採らなかった案: B（1 本）は、マニフェストには反しないが、判定点の対応づけ・callback の continuation・bulk builtin の chunk の 3 つを 1 回で入れることになり、90 分に収まる根拠が無い。C（a の範囲だけで拒否を外し、差を既知の差分一覧に載せる）はマニフェストに反しうる（原則 5・原則 6・原則 4。callback・bulk builtin の中で slice を使い切った VM が tree より後で yield する event 列を公開 API に出す。既知の差分一覧は「今ある差」を持つためのもので、新しく公開する差を足すためのものではない）。
  - **Q2（VM の yield 可能点の集合が tree と一致することをどう確かめるか）= A**: テスト用の強制 yield フック（`force_yield_at_every_boundary_for_test`、`unstable-bytecode` 限定・`#[doc(hidden)]`）を VM でも効かせ、全 yield 可能点の列を tree と比べる（AVSF-AT-01）。実際の slice fuel の比較（AVSF-AT-02）も行う。理由: yield 可能点の多くは課金 0 で、slice fuel の値を変えるだけでは当たらない境界が残る（execution-control §14「テスト専用の強制 yield フック」。tree の TEC-AT-01 と同じ確かめ方）。集合の一致を再現可能な test で固定できる（原則 5・原則 9、優先順位の表「再現可能な検証」）。surface は今のまま（test 専用）で、production の既定の経路は変わらない。採らなかった案: B（slice fuel の比較だけ）は、マニフェストには反しないが、課金 0 の境界の差を見逃し、b で拒否を外すときに集合の一致の裏付けが弱くなる（原則 9）。
  - **Q3（VM の yield 可能点を bytecode の上でどう表すか）= A**: compiler が yield 可能点に当たる命令の位置を chunk の side table（ip の集合）に記録し、opcode の列は変えない。side table は chunk の heap の課金に含めない。理由: yield の位置を compiler が tree の `needs_expr_frame`・文/反復境界に対応づけて決めるので、位置が課金の列の上で tree と一致する（原則 5）。opcode・verifier・`code.len()`（`heap_size::bytecode_chunk` の入力）を動かさず、既存の差分テストの期待（`KNOWN_DIFFS`）と §15.5 の heap の扱いを変えない（原則 8）。課金に含めないのは、既存の `Chunk::lines`（命令ごとの行番号。同じく `code.len()` で有界で、`bytecode_chunk` の課金に入っていない）と同じ扱いで、大きさは code の長さで有界なので原則 3 に反しない。採らなかった案: B（新しい opcode）は、マニフェストには反しないが、`code.len()` が変わって chunk の heap の課金と `KNOWN_DIFFS` の heap の軸が動き、opcode・verifier・disassembly にも及ぶ（原則 8。このスライスの「変えないもの」と AVSF-AT-05 を広げる）。C（実行時の規則）はマニフェストに反しうる（原則 5。tree が yield 可能点を置かない「呼び出しも反復も含まない区間」（execution-control §4.2）の中の課金点でも判定し、同じ入力で `Yielded` の位置が backend ごとに変わる）。

##### 再設計（main `16038ae`。issue #563 の判断の反映）

実装役が実装の前に止まり（needs-design issue #563）、判断役が Q1=A・Q2=A を選んだ（下の決定記録）。その反映として、上の実装範囲の「VM の yield 可能点」の項の (a)(b) と「block の末尾は置かない」の文、「判定の順」の項、「想定の変更規模」を、ここに書く内容で置き換える。上の文と決定記録（PR #562）は書き換えず、設計時点の記録として残す。ほかの項（slice の計器の共有・中断と再開・VM の driver・強制 yield フック・crate 内の比較の入口・旧 id の延期先の付け替え）、範囲外、AVSF-AT-02〜04、触る trust boundary と脅威は上のまま（変えないものと AVSF-AT-05 は、下の「chunk の heap の課金の再設計」で書き足す）。PR #562 の決定記録 Q3=A の「opcode の列・verifier・`code.len()` を変えない」は保つ。「side table は chunk の heap の課金に含めない」は保たず、下の「chunk の heap の課金の再設計」で side table を chunk の課金に含める（kamonabe の決定。issue #565 の B）。

設計時点（main `16038ae`）の事実（issue #563 の報告と、原文で確かめたもの）:

- tree の `run_driver_inner`（`src/eval.rs`）は、ループの各周の先頭で frame の種類を問わず `can_yield && (slice_exhausted() || forced_yield_due())` を判定する。block の frame（`FrameKind::Scoped` の if の分岐・try の本体・catch の本体と、`FrameKind::Block` の root・driver 上の関数本体）の `cursor >= stmts.len()` の周（frame を畳む前）もここを通る。畳む処理は `audit_queue_progress` を立てるので、強制 yield フックでは block の末尾と次の判定点で同じ fuel の yield が続けて出る（issue #563 の表）。入れ子の block が同じ位置で終われば、内側から順に末尾の周が 1 回ずつある。
- ループの本体の 1 反復の `Block` frame の末尾の周は、次の反復（`advance_frame`）へ進む周で、VM の反復の back-edge の前の判定点（上の (a)）に当たる。
- `Stmt::If` は条件の真偽で `then_body` か `else_body` を選び、どちらも `enter_scoped_block` で `Scoped` frame を積む。else の無い if が偽のときも、空の `else_body` の frame を積む。したがって tree では、if はどの経路でも分岐の frame を 1 つだけ積み、その末尾の周が 1 回ある（else の無い if の偽の経路では、then の frame は作らず、空の else の frame の末尾の周がある。issue #563 の表に無い経路で、AVSF-AT-01 の matrix に足す）。try も同じで、例外の無い経路では try の本体の末尾、例外の経路では catch の本体の末尾の周が 1 回ある（例外で途中から抜けた try の本体の末尾の周は無い）。
- `break`・`continue`・`return`・例外による unwind は、畳む frame の末尾の周を通らない。return の無い関数本体と root は、本体を最後まで実行した末尾の周がある（issue #563 の表）。
- 式 frame: `run_driver_inner` の判定は式 frame の `drive_expr_step` より前にあるので、`needs_expr_frame` が真の式の frame を積んだ次の周（式の入口。その式の `Charge(Expression)` の前）も判定点である（issue #563 の表の `let a = f(1) + 2` の fuel 2・3）。
- VM の compiler（`src/compiler.rs` の `compile_if`・`compile_try_catch`）: if は「条件・`JumpIfFalse`・then の本体・then の `PopN`（local があるときだけ）・（else があれば）else を飛ぶ `Jump`・else の本体・else の `PopN`」、try は「`SetupTry`・try の本体・`PopN`・`TeardownTry`・catch を飛ぶ `Jump`・catch の本体・`PopN`（catch の変数があるので常にある）」の順に出す。本体が local を作らないと、then の末尾・else の末尾・if の後ろの合流点が同じ ip になりうる。else の無い if では `JumpIfFalse` の飛び先が then の末尾と同じ ip になりうる。
- `break`・`continue` の `Jump` の飛び先も、block の末尾と同じ ip になりうる。for は本体の `end_scope` の直後に増分の命令列を出し、`continue` の前方 `Jump` をその先頭へ patch する（`compile_continue`、`src/compiler.rs` の for の golden では本体の `continue` の `Jump(27)` の飛び先 27 が本体の末尾の次）。このため for の本体の最後の文が local を作らない if なら、その if の合流点は `continue` の飛び先と同じ ip になる。
- 逆に、block の内側から飛んで block の末尾の ip に着く経路もある（PR #564 の判断の補足で挙がり、原文で確かめた）。本体の最後の文が while なら、`compile_while` の `exit_jump`（`JumpIfFalse`）とそのループの `break` の `Jump` の飛び先は、ループの直後（= 本体の末尾の ip になりうる）である。本体の最後の文の式が短絡（`and`・`or`。`JumpIfFalseKeep`・`JumpIfTrueKeep`）で終われば、その飛び先は式の末尾の次で、本体の末尾の ip になりうる。本体が空の catch では、例外の配送（try handler への切り替え）で catch の先頭 = catch の `PopN` の ip に着く。tree はこれらの経路でも block の末尾の周を通る。

置き換える実装範囲（判断役が Q1=A・Q2=A を選んだ（issue #563）。到着の表し方は判断の候補 Q1 の推奨案 A で書き、判断役が Q1=A を選んだ（PR #564）。下の決定記録）:

- **VM の yield 可能点の side table**: compiler が chunk に「ip ごとの判定点の列」を記録する（その ip の命令を実行する前に、列の順に 1 つずつ判定する）。列の要素は判定点の種類と、block の末尾では「数える到着」を持つ。種類は次のとおり。
  - (a) 文/反復境界: `Charge(Statement)` の前（`Statement`）と反復の back-edge の前（`BackEdge`。for と `continue` の位置は audit-vm-triple-c と同じく tree と突き合わせる）。上のとおり。
  - (b) 式の境界: `needs_expr_frame` が真の式について、その式の入口（その式の `Charge(Expression)` の前。`ExprEntry`。判断役が Q2=A を選んだ（issue #563））と、operand i の命令列の末尾の次（operand i+1 の先頭、または演算・呼び出しの命令。`Operand`）。call の引数の境界も同じ。
  - (c) block の末尾（`BlockEnd`。判断役が Q1=A を選んだ（issue #563））: if の then・else の本体、try の本体、catch の本体の末尾は、その本体の scope を畳む命令（`PopN`）の前、`PopN` が無ければ本体の最後の命令の次の ip に置く。return の無い関数本体と root の末尾は、本体の最後の文の命令の次（暗黙の return の命令の前）に置く。else の無い if の空の else の末尾は、`JumpIfFalse` の飛び先の ip に置く（tree が空の else の frame を積むのに合わせる）。本体が空の分岐も、tree が frame を積むので 1 つ置く。
- **数える到着（判断役が Q1=A を選んだ（PR #564））**: `BlockEnd` の要素は、その ip へ前の命令から順に進んで来たとき（fallthrough）に効くかと、効く飛び元の ip の列を持つ。compiler が入れる飛び元は、飛び先がこの ip で、飛び元の ip がその block の本体の命令の範囲（本体の先頭から `BlockEnd` の ip の前まで）にある飛ぶ命令すべてである。入れ子の if の `JumpIfFalse`・else を飛ぶ `Jump`、try の catch を飛ぶ `Jump`、本体の中で始まるループの脱出の `JumpIfFalse` とそのループの `break` の `Jump`、短絡の `JumpIfFalseKeep`・`JumpIfTrueKeep` を含む。除くのは、その block を外側から囲むループ（block の外で始まるループ）の `break`・`continue` の `Jump`・`Loop` だけである（tree は外側のループの break・continue で畳む frame の末尾の周を通らない）。then の要素は、本体が空なら `JumpIfFalse` の不成立の fallthrough で効き、その if 自身の `JumpIfFalse` で飛んだときは効かない（飛び元が本体の範囲の外）。else の無い if の空の else の要素は、その if の `JumpIfFalse` で飛んだときだけ効き、fallthrough では効かない。catch の本体の要素は、例外の配送（try handler への切り替え）による到着でも効く（本体が空の catch はこの経路で末尾に着く。catch の `PopN` の ip には catch を通る経路でしか着かない）。VM は frame ごとに直前の到着（fallthrough・飛び元の ip・例外の配送のどれか）を 1 つ持ち、飛ぶ命令を実行して飛んだときに飛び元の ip、try handler へ切り替えたときに例外の配送に書き換え、それ以外の命令を実行したら fallthrough に戻す。callee から戻った後の呼び出し元の到着は fallthrough である。到着の状態は VM の call frame ごとに固定長の値 1 つで、call frame の数は `MAX_USER_CALL_DEPTH` で有界である。[実行予算・協調実行仕様](execution-control.md) §5.1 は call frame を課金しない（0）ので、到着の状態も call frame の他の field（ip・base）と同じく課金しない（下の「chunk の heap の課金の再設計」の「大きさの上限」）。side table は chunk の heap の課金に含める（同じく下）。`Statement`・`BackEdge`・`ExprEntry`・`Operand` の要素は到着を問わない。
- **列の順**: 同じ ip の要素は tree が周を通る順に並べる。block の末尾は内側の block から外側へ、その後に次の文の `Statement`（または `BackEdge`・外側の式の `Operand`、root・関数本体の `BlockEnd`）を置く。式の operand の末尾と次の operand の入口が同じ ip になるときは、`Operand` の後に `ExprEntry` を置く。順と数は AVSF-AT-01 の matrix で tree と突き合わせて確かめる。
- **判定の順**（上の「判定の順」の項を置き換える）: VM の `run_frames(0)` のループは、ip の命令を実行する前に、その ip の列の要素を順に判定する。効かない `BlockEnd`（到着が合わないもの）は飛ばす。効く要素ごとに、slice の上限を使い切っている（または強制 yield フックが効いていて、前の yield・resume の後に前進がある）なら、ip と列の中の位置を残して戻る。前進は tree の `audit_queue_progress`・`expr_progress` に合わせ、命令を 1 つ以上実行したか、効く要素を 1 つ以上通ったことにする（tree は block を畳む周で前進を立てるので、同じ ip の 2 つ目以降の要素でも yield する）。resume（`resume_repl_chunk`）は残した列の位置の要素から判定し直す（tree の resume の直後の周と同じく、slice を張り直し前進が無いので、その要素では yield しない）。同じ要素で slice fuel と queue の上限の両方に当たれば `SliceFuelExhausted` を出す。queue の上限の判定は今のまま frame 1 段の `Statement`・`BackEdge`・トップレベルの末尾だけで行い、`BlockEnd`・`ExprEntry`・`Operand` では行わない（queue の判定点の block の末尾は `audit-vm-block-end-boundary` の範囲）。cancel・deadline の checkpoint の位置は変えない。callback の再入（`stop_depth > 0`）の中では判定しない（b の範囲）。
- **中断の状態**: VM が戻るときに残す状態（ip と frame の列）に、列の中の位置と各 frame の到着を含める。REPL の継続・`abort_suspended_repl_chunk` の畳み方は audit-vm-triple-c と同じ。
- **受入基準の追加**: AVSF-AT-01 の source の matrix に、else の無い if の偽の経路、入れ子の if で内側だけが偽の経路、本体が空の分岐、local を作らない本体と作る本体、for・while の本体の最後の文が if で `continue`・`break` を含むもの、分岐の本体の最後の文が while・for のもの（脱出の経路とその内側のループの `break` の経路）、分岐の本体の最後の文の式が短絡（`and`・`or`）で終わるもの、本体が空の catch に例外で入る経路、try・catch の本体の最後の文が if のもの、return の有る関数本体と無い関数本体、root の末尾、入れ子の式（operand の末尾と次の operand の入口が重なるもの）を足す。受入基準の数は 5 項目のまま（AVSF-AT-01..05）。

`audit-vm-block-end-boundary`（todo）との関係: そのスライスは VM の audit drain queue の上限の判定点に block の末尾を足すもので、判定点の位置（tree の block の frame を畳む前の周）は本スライスの `BlockEnd` と同じである。本スライスが side table に `BlockEnd` と到着を入れるので、そのスライスは queue の上限の判定を `BlockEnd` の要素でも行うよう広げ、受入基準（`Resumed` より小さい上限のケースを `tests/vm_parity.rs` の `Axis::Audit` で gate する）を足す形で設計できる。重複して block の末尾の印を作らないよう、`slices.toml` で `audit-vm-block-end-boundary` の `depends_on` に本スライスを足す（order は 74 → 75 のままで、選ばれる順は変わらない）。範囲は変えない。

想定の変更規模（上の「想定の変更規模」を置き換える）: `src/` 約 300〜560 行（slice の計器の共有の型への移動 40〜80、compiler の判定点の列と `BlockEnd` の到着の記録 120〜200、VM の判定・到着の追跡・列の位置からの再開（`VmRunStep` の事由を含む）70〜130、VM の driver の slice の loop と slice fuel の受け渡し 30〜60、強制 yield フックの VM 経路 20〜40、crate 内の比較の入口 10〜20、doc comment の更新 10〜30）。test は約 420〜650 行（比較の実行器 100〜150、AVSF-AT-01 の source の matrix 170〜250、AVSF-AT-02〜04 150〜250）。触る仕組みは VM の slice fuel の yield 可能点 1 つ、受入基準は 5 項目。§6.7 のとおり §14.1 の上限は当てない。90 分に収まる根拠: 増えるのは compiler が if・try・関数本体・root を出す箇所で静的に分かる位置と飛び元の記録（`compile_if`・`compile_try_catch` の `patch_jump` の位置で分かる）と、VM の飛ぶ命令の処理で到着を書き換える 1 行ずつで、中断・再開・配送・失敗の畳み方は上のまま audit-vm-triple-c の `VmRunStep` と `run_audited_driver_vm` を事由で分けるだけである。matrix は issue #563 の再現の source をそのまま使える。最初の見積もり（220〜420 行）より上振れするので、実装役は §14.3 の区切りで経過時間を確かめ、収まらなければ機械チェックの前に止めて報告する。

判断の候補（PR #564 に書いたもの。下の決定記録で選ばれた）:

- **Q1**: block の末尾の判定点の「その block を通った経路でだけ効く印」（issue #563 の決定記録 Q1=A）を、side table と VM の状態でどう表すか。A（推奨）: `BlockEnd` の要素に「数える到着」（fallthrough で効くかと、効く飛び元の ip の列。`break`・`continue` の `Jump` は入れない）を持たせ、VM は frame ごとに直前の到着を 1 つ持つ（上の「数える到着」）。B: VM が frame ごとに開いている block の深さを実行時に持つ（side table に block の入口と末尾の両方の印を置き、入口で深さを積み、末尾で開いていれば判定する。`break`・`continue`・`return`・例外の unwind では compiler が記録した深さまで戻す）。C: block の末尾を if・try の合流点（分岐の scope を畳んだ後）に文 1 つにつき 1 つだけ置き、到着を区別しない（tree はどの経路でも分岐の frame を 1 つだけ積むので数は合う。`break`・`continue` の飛び先が合流点と重なるときだけ compiler が除外を持つ）。

- **決定記録（判断役が選択（issue #563）。Q1=A・Q2=A）**:
  - **Q1（block の末尾を VM の slice fuel の yield 可能点にするか）= A**: block の末尾（if・else・try・catch の本体の末尾、return の無い関数本体の末尾）を VM の slice fuel の yield 可能点に置き、side table を「ip の集合」から「ip ごとの判定点の列（その block を通った経路でだけ効く印を含む）」に変える。opcode の列は変えず、side table は heap の課金に含めない。理由: tree の `run_driver_inner` はループの各周の先頭で frame の種類を問わず判定し、block の frame の `cursor >= stmts.len()` の周（畳む前）もここを通る。上の実装範囲の「block の末尾は tree の slice fuel の判定点ではないので置かない」は実装の事実と合っておらず、同じ項の「位置の対応は tree と同じ課金の列の上で決め」と AVSF-AT-01（`Yielded` の数・`poll_index`・fuel の一致）の方が、本スライスの目的（tree と同じ位置に出す）に沿う（[マニフェスト](manifesto.md) 原則 5、優先順位の表「一貫した意味論 ＞ backend 固有の最適化」「再現可能な検証 ＞ 根拠のない主張」、原則 9）。PR #562 の決定記録 Q2=A（課金 0 の境界も含めて yield 可能点の集合の一致を強制 yield フックで固定し、b で拒否を外すときの裏付けにする）を保てる。Q3=A の理由のうち「opcode・verifier・`code.len()` を動かさない」「heap の課金に含めない」は保たれ、変わるのは side table の形だけである（§15.5）。費用: side table が経路を区別する形になり、compiler と VM の判定が増える（原則 8）。採らなかった案: B（置かず、AVSF-AT-01 の比較を連続した yield を畳んだ列で行う）は、マニフェストに明確に反するとまでは言えないが、強制 yield フックで集合の一致を固定するという PR #562 の Q2=A の裏付けが崩れ、畳む規則が本物の差を隠しうる（原則 9）。実際の slice fuel でも tree は block の scope を畳む前、VM は畳んだ後で yield することになり、`Yielded` の `usage` の heap の数値に位置の差が残る（今は §15.5・KD-5 の除外で見えないだけで、b で拒否を外した後に公開 API へ出うる。原則 5）。C（tree の側で block の frame を畳む周を判定しない）はマニフェストに反しうる（原則 5・原則 8）。tree の観測挙動を変え、本小節の「変えないもの」に反する。audit-vm-triple-c の決定記録 Q1 で同じ形の案 C を採らなかったこととも一貫する。
  - **Q2（式 frame の入口を (b) の判定点に入れるか）= A**: `needs_expr_frame` が真の式の入口（その式の `Charge(Expression)` の前）を (b) の判定点に入れる。理由: tree は式 frame を積んだ次の周の先頭で同じ判定を通る（`run_driver_inner` の判定は `drive_expr_step` より前にある）。入口と次の判定点は課金（`Charge(Expression)`）をはさむので、実際の slice fuel でも `Yielded` の `usage` の fuel が変わりうる位置である（原則 5、優先順位の表「一貫した意味論」、AVSF-AT-01・02、[実行予算・協調実行仕様](execution-control.md) §14 の tree-expr-continuation-e2a「式 frame の 1 段の間が yield 可能点」）。採らなかった案: B（入れない）はマニフェストに反しうる（原則 5。同じ入力で `Yielded` の列が backend ごとに変わる）うえ、AVSF-AT-01 と両立しない。

- **決定記録（判断役が選択（PR #564）。Q1=A）**:
  - **Q1（block の末尾の「その block を通った経路でだけ効く印」の表し方）= A**: `BlockEnd` の要素に「数える到着」（fallthrough で効くかと、効く飛び元の ip の列）を持たせ、VM は frame ごとに直前の到着を 1 つ持つ（上の「数える到着」）。理由: 原文（main `16038ae`）の事実として、(1) tree の `run_driver_inner` は周の先頭で判定し、block の frame を畳む（`cursor >= stmts.len()`）のはその後である。(2) `Stmt::If` は真偽どちらでも `enter_scoped_block` で `Scoped` frame を積み、else の無い if の偽の経路でも空の `else_body` の frame がある。(3) `enter_scoped_block` は `continuation_frame(0)` を heap に課金し、畳むときに戻すので、畳む前と後では `usage` の heap の数値が違う。(4) `compile_if` は else が無いと `JumpIfFalse` を then の `end_scope` の直後に patch するので、local の無い then の末尾・空の else の末尾・合流点が同じ ip になる。A はこの「どの経路で来たか」を compiler が静的に写し、scope を畳む前の位置（tree と同じ位置）で判定できる（[マニフェスト](manifesto.md) 原則 5、優先順位の表「一貫した意味論 ＞ backend 固有の最適化」）。issue #563 の決定記録 Q1=A と PR #562 の Q3=A（opcode の列・verifier・`code.len()` を変えない、heap の課金に含めない）を保つ。実行時に増える状態は frame ごとに固定長 1 つで、中断の状態も小さい（原則 8）。経路ごとの数と順は AVSF-AT-01 の matrix で tree と突き合わせて固定できる（原則 9、優先順位の表「再現可能な検証」）。採らなかった案: B（開いている block の深さを実行時に持つ）は、マニフェストに反するとは言えないが、A より大きく、単独では足りない。(4) の ip では空の else の入口の印が then を通った経路でも同じ ip で効くので、深さだけでは then の経路と偽の経路を区別できず、到着の区別か別の仕掛けが要る。break・continue・return・例外の unwind ごとに深さを戻す経路と可変長の中断の状態も増える（原則 8。戻し忘れは `Yielded` の数の差になる）。C（合流点に 1 つだけ置く）はマニフェストに反しうる（原則 5）。(3) のとおり tree は scope を畳む前、VM は畳んだ後で yield し、`Yielded` の `usage` の heap の数値に位置の差を作る（今は §15.5・KD-5 の除外で見えないだけで、b で拒否を外した後に公開 API へ出うる。issue #563 の判断で Q1 の B を採らなかった理由と同じ差）。
  - **判断の補足の反映**（判断役の補足。選択肢は足していない）: 効く飛び元の列挙が、本体の最後の文が while・for のときの脱出の `JumpIfFalse` とその内側のループの `break`、短絡の `JumpIfFalseKeep`・`JumpIfTrueKeep`、本体が空の catch への例外の配送を覆っていない可能性が挙がった。原文（`compile_while` の `exit_jump`、`compile_continue`・`compile_break`、短絡の `emit_jump`、catch の先頭の `PopN`）で確かめ、上の「数える到着」を「飛び元が block の本体の範囲にある飛ぶ命令すべて（外側のループの break・continue だけを除く）と、catch の例外の配送」に書き直し、AVSF-AT-01 の matrix に該当する source を足した。あわせて、上の設計時点の事実のうち for の golden の読み（`Jump(27)` を then の合流点としていた）を、`continue` の `Jump` の飛び先が本体の末尾の次であることに直した。

##### chunk の heap の課金の再設計（main `b8beed1`。kamonabe の決定、issue #565 は B）

上の再設計（issue #563 の判断の反映）を出した設計 PR #564 は、審査（manifesto-gate 382562d、https://github.com/kamonabe1927/Tsumugi/pull/564#issuecomment-7241659921 ）で原則 3 の疑いが出て閉じ、本スライスは `blocked` になった（issue #565）。疑いは、side table を「ip ごとの判定点の列」にし `BlockEnd` ごとに飛び元を記録する形にしたのに、heap の課金に含めないままで、大きさの上限と課金に含めない根拠が書かれていないことだった。kamonabe は回答箱 #492 で issue #565 の進め方 B（side table を chunk の heap の課金 `bytecode_chunk` に含める形で設計し直す）を選んだ（https://github.com/kamonabe1927/Tsumugi/issues/492#issuecomment-7247377772 ）。ここではその形を書く。上の再設計の yield 可能点・数える到着・列の順・判定の順・中断の状態は変えず、PR #562 の決定記録 Q3=A と issue #563 の決定記録 Q1=A のうち「side table は heap の課金に含めない」の部分だけをここで置き換える（上の決定記録は書き換えず、設計時点の記録として残す）。判断の候補 Q1〜Q3 は推奨案 A で書き、判断役が Q1=A・Q2=A・Q3=A を選んだ（PR #576。下の決定記録）。

設計時点（main `b8beed1`。`src/` は `16038ae` から変わっていない）の事実（原文で確かめたもの）:

- VM は adopt のとき（`charge_chunk_tree_into`、`src/vm.rs`）に root chunk と全 prototype chunk を 1 つずつ `heap_size::bytecode_chunk(code.len(), constants.len())`（`src/budget.rs`。64 + 16 × opcode count + 32 × constant slot count、[実行予算・協調実行仕様](execution-control.md) §5.1）で課金し、chunk ごとに 1 つの token を持つ。closure が retain する prototype chunk はこの token を共有する（A-1、execution-control §5.3）。課金は `ExecutionPhase::Compile` で、実行の前である。
- compiler（`Compiler::compile`、`src/compiler.rs`）は budget を持たず、実行の設定（監査 sink・`audit_slice_fuel`・強制 yield フック）を知らない。chunk は compile の後、adopt で初めて課金される。
- §5.1 の表は `HEAP_ACCOUNTING_REVISION = 1` として固定され、§3.1 は「課金表を変える変更は版を 1 つ上げ、受理する版を新版だけにする」（fuel の版の規則。heap も同じ扱いと書く）。版は `BudgetConfig::validate` で検査され、`ExecutionStarted` の `heap_accounting_revision` に載る（tree の実行でも同じ値）。`tests/audit_core.rs` は `ExecutionStarted` の値が 1 であることを確かめる。
- tree と VM の heap の比べ方（§15.5）: code artifact（tree の AST・VM の chunk）の `live_heap`/`peak_heap` の数値は engine 固有でよく、課金の有無と release の寿命が一致すればよい。`tests/vm_parity.rs` の `Axis::Heap` は、基準のケースを持つものは同じ engine の中の「ケース − 基準」の差を比べ（基準は同じ code で、code artifact の分は打ち消す）、基準の無いものは向き（> 0 か）だけを比べる。監査の比較（audit-vm-triple-c の `Axis::Audit`、本スライスの AVSF-AT-01〜04）は usage の heap の数値を除いて比べる。VM はいま `HeapBytes` の `BudgetCharged` を出さない（KD-5）。

追加・置き換える実装範囲:

- **side table を chunk の課金に含める（kamonabe の決定、issue #565 の B）**: chunk の論理サイズを、opcode と定数に加えて side table の判定点の要素の数と、`BlockEnd` の要素が持つ飛び元の数で決める。判断役が選んだ式（Q1=A）は `64 + 16 × opcode count + 32 × constant slot count + 16 × 判定点の要素の数 + 16 × 記録した飛び元の数` で、`heap_size::bytecode_chunk` の引数に 2 つの数を足し、`charge_chunk_tree_into` が chunk ごとに渡す。別の token・別の行にはしない（chunk の token の寿命と A-1 の retain をそのまま使い、side table の課金が chunk と同じ寿命で release される）。prototype chunk の side table はその chunk の課金に入れる。
- **常に作り、常に課金する**: compiler は実行の設定を知らないので、side table は監査付き実行かどうかにかかわらずすべての chunk に作り、adopt で課金する。設定によって同じ script の chunk の課金値が変わらない（[マニフェスト](manifesto.md) 原則 5）。このため、監査を使わない VM の実行でも chunk の課金値は side table の分だけ増える（下の「比べ方と既存の期待値への影響」）。
- **compile の途中の大きさの上限（判断役が Q2=A を選んだ（PR #576））**: compiler は side table の要素と飛び元を積むたびに数を数え、呼び出し側が渡した上限（VM の run の経路では、compile を呼ぶ時点の `HeapBytes` の残り（`max_live_heap_bytes` − live heap）を Q1 の単価で割った数）を超えたら、それ以上積まずに compile を止める。VM はそれを adopt の chunk の課金と同じ `BudgetExceeded(HeapBytes)`（`ExecutionPhase::Compile`）として返す。課金を通る前のホストのメモリが `HeapBytes` の上限を超えて膨らまない（原則 1・原則 3）。既存の `Compiler::compile`・`compile_repl_line` の signature は変えず、上限なしのまま残す（`tests/` の統合 test と `unstable-bytecode` の公開面を変えない）。上限は、下の呼び出し元の 3 か所（`run_repl_vm`・ファイル実行・`VmContextState`）だけが使う別の入口で渡す。別の入口の形（引数を足した別名の関数か、compiler に上限を持たせる設定か）は実装役に任せる（どちらでも観測挙動は同じ）。上限を渡す compile の呼び出し元は、`src/main.rs` の `run_repl_vm`（REPL の入力ごと）とファイル実行、`src/embedding.rs` の `VmContextState`（`Engine` の VM 経路の compile）である。ledger を作る前・Link の課金の前に compile する呼び出し元（`src/main.rs` のファイル実行は `Vm::with_budget` の前に compile する）では、「残り」を config の `max_live_heap_bytes` とし、`used`・`reserved` を 0 とする（その後の Link・adopt の課金で止まる保証はそのまま成り立つ。compile の上限は adopt の課金より緩いか同じなので、新しく落ちる script は増えない）。数え方と止めたときの値（判断役が選択（PR #576 のレビュー 03c977d の指摘 2）。下の決定記録）: 上限と比べる数は 1 回の compile の全 chunk（root と全 prototype）の要素と飛び元の数の合計で、chunk ごとには数えない。止めたときの `BudgetExceeded(HeapBytes)` は、`limit = max_live_heap_bytes`、`used`・`reserved` は compile を呼ぶ時点の ledger の値（ledger の無い呼び出し元では上のとおり 0）、`requested = 16 ×（超えた時点の要素と飛び元の数の合計）` とする（`used + reserved + requested > limit` が記録の上で成り立つ）。
- **到着の状態**: 上の再設計の「数える到着」のとおり、call frame ごとに固定長の値 1 つで、課金しない（§5.1 の call frame と同じ。数は `MAX_USER_CALL_DEPTH` で有界）。
- **会計の版（判断役が Q3=A を選んだ（PR #576））**: §5.1 の bytecode chunk の行を変えるので、`HEAP_ACCOUNTING_REVISION` を 2 に上げ、`BudgetConfig::validate` が受理する版を 2 だけにする（§3.1 の規則）。tree の課金値は変わらず、tree で変わるのは `ExecutionStarted` の `heap_accounting_revision` の値と、版 1 を指定した config が `ConfigError::UnsupportedHeapAccountingRevision(1)` になることだけである。
- **目標の章の更新**（この設計 PR で行った）: execution-control §5.1 の表の bytecode chunk の行（Q1 の式）・side table の課金の説明・版の値、§3.1 の既定値の表と受理する版、[検証・リリース運用](verification-release-operations.md) §6.2 の受理する版。実装との差は execution-control の未実装範囲と verification-release-operations の逸脱一覧に行を足した（本スライスの実装 PR で消す）。本書の `ExecutionStarted` の説明は版の値を書いていないので変えない。

大きさの上限（審査の疑いへの答え）: 判定点の要素は、AST の 1 つの構造（文・反復・`needs_expr_frame` が真の式・その operand・block）につき定数個（高々 2）なので、要素の数は AST node の数の定数倍で有界である。飛び元は、飛ぶ命令 1 つにつき、その命令を本体に含み末尾の ip が飛び先と同じ block の数だけ記録されるので、1 つにつき高々 `MAX_AST_DEPTH`（256）個、合計は飛ぶ命令の数 × 256 以下である。審査が挙げた入れ子（local を作らない else の無い if を d 段）では飛び元が d(d+1)/2 個になり、code の長さの定数倍には収まらない。この形を課金に含めるので、script の書き方で増える side table は `HeapBytes` の上限で止まる（原則 3）。compile の途中で上限を超えて積まないこと（上の Q2 の A）で、課金の前のホストのメモリも上限で抑える（原則 1）。

触る trust boundary と脅威（上の欄に足す。上の欄は書き換えない）: 新しい trust boundary（B1〜B6）には触れない。side table の課金と compile の途中の上限は、[脅威モデル](threat-model.md) §10 の TM-006（巨大な構造で OOM・allocator の abort を起こす）を守る。確かめ方は AVSF-AT-05 の (2)（d 段の入れ子で adopt の課金が式どおり増える）と (3)（小さな `max_live_heap_bytes` で compile の途中で止まり、積んだ数が上限以下）である。

比べ方と既存の期待値への影響:

- VM の chunk の課金値は、side table の分だけすべての VM の実行で増える。tree の課金値は変わらない。§15.5 のとおり code artifact の数値は engine 固有なので、tree と VM の比べ方は変えない。`tests/vm_parity.rs` の `Axis::Heap` は、基準のケースと同じ code（side table も同じ）なので差で打ち消し、基準の無いケースは向きだけなので、`KNOWN_DIFFS` は変わらない見込みである。監査の比較は heap の数値を除くので変わらない。
- `tests/` の既存の期待値で変わってよいのは、版の値（`tests/audit_core.rs` の `heap_accounting_revision` が 1 であることの確かめ）と、crate 内の test の版の値・不正な版の例（`src/budget.rs`・`src/embedding.rs` の版 1・2 を使う test）と、`tests/value_nesting_depth_limit.rs` の VND-AT-05 の `VM_EXPECTED`（VM の live/peak heap の絶対値で `bytecode_chunk` の課金を含むので、side table の分だけ必ず増える）だけとする。`VM_EXPECTED` は同ファイルの慣例どおり、増分の理由（side table の判定点の要素と飛び元の分、Q1 の式）を注記に書いて直し、fuel の値と `TREE_EXPECTED` は変えない（変わるなら止める）。それ以外の既存の期待値（VM の heap の数値に依る test を含む）が変わるなら、実装役は止めて報告する。
- `fix-audit-vm-heap-queue-kd5`（todo、KD-5 を消す）との関係: VM が `HeapBytes` の `BudgetCharged` を出すようにする設計になれば、その event の値に chunk の課金値（side table の分を含む）が載る。tree の AST の課金値とはもともと違う（§15.5）ので、そのスライスが event の byte 数を tree と揃える方法を決めるときに、chunk の課金値が side table の分だけ大きいことを前提にする。本スライスはそのスライスの範囲を変えない。

変えないもの・受入基準の書き足し:

- 上の「変えないもの」の「tree の観測挙動」から、`heap_accounting_revision` の値と版 1 の拒否を除く。「bytecode の opcode の列と verifier」は変えない。
- **AVSF-AT-05（非破壊）に足す確かめ**（受入基準の数は 5 のまま）: (1) `heap_size::bytecode_chunk` が Q1 の式どおりの値を返す（要素・飛び元が 0 なら今と同じ値）。(2) local を作らない else の無い if を d 段（d = 1・16・200 など）入れ子にした source で、VM の adopt の直後の live heap が chunk ごとの要素と飛び元の数から Q1 の式で計算した値と一致し、d について単調に増える。(3) その source を `max_live_heap_bytes` を小さくして VM で流すと、実行の前に `BudgetExceeded(HeapBytes)` で止まり、compile が上限を超えて side table を積まない（Q2=A。積んだ数が上限以下であることを crate 内の test で確かめる）。(4) 上の「既存の期待値への影響」の例外の外で、`tests/` の既存ファイルの期待値と golden fixture を変えずに `cargo test` が緑。確かめ方: crate 内の `#[cfg(test)]` の test、`cargo test`、`git diff`。

想定の変更規模（上の再設計の「想定の変更規模」を置き換える）: `src/` 約 360〜660 行（上の再設計の 300〜560 に、`bytecode_chunk` の式と `charge_chunk_tree_into` の受け渡し 15〜30、compile の途中の上限（compiler の数え方と呼び出し側の上限の受け渡し、`BudgetExceeded(HeapBytes)` への写し）30〜50、会計の版 10〜20 を足す）。test は約 470〜730 行（上の 420〜650 に、AVSF-AT-05 の (1)〜(3) 50〜80 を足す）。触る仕組みは VM の slice fuel の yield 可能点 1 つ（side table の課金はその side table の一部として数える）、受入基準は 5 項目。§6.7 のとおり §14.1 の上限は当てない。90 分に収まる根拠: 足すのは、すでに chunk ごとに 1 回呼んでいる `bytecode_chunk` の引数 2 つと、compiler が side table に積む箇所（上の再設計で決めた `BlockEnd`・飛び元の記録の箇所）の数え上げと上限の比較である。課金の寿命・retain・release は既存の chunk の token のままで、新しい token や経路を作らない。ただし上の再設計よりさらに上振れするので、実装役は §14.3 の区切りで経過時間を確かめ、収まらなければ機械チェックの前に止めて報告する。

判断の候補（この PR に書いたもの）:

- **Q1**: side table を chunk の課金に含める単価（論理サイズの式）。A（推奨）: `64 + 16 × opcode + 32 × constant + 16 × 判定点の要素の数 + 16 × 記録した飛び元の数`。B: `… + 32 × 判定点の要素の数 + 16 × 記録した飛び元の数`（要素を、列の位置と到着の印を持つ構造として value slot と同じ 32 で数える）。
- **Q2**: compile の途中で side table が課金の前に膨らむことをどう抑えるか。A（推奨）: compiler が積むたびに数え、呼び出し側が渡した上限（`HeapBytes` の残りから決める）を超えたら止め、`BudgetExceeded(HeapBytes)` として返す。B: 今の chunk と同じく adopt の課金だけに任せる（compile の途中には上限を置かない）。
- **Q3**: §5.1 の bytecode chunk の行を変えることと `HEAP_ACCOUNTING_REVISION` の扱い。A（推奨）: 版を 2 に上げ、受理する版を 2 だけにする。B: 版を 1 のままにする。

- **決定記録（判断役が選択（PR #576）。Q1=A・Q2=A・Q3=A）**:
  - **Q1（side table を chunk の課金に含める単価）= A**: `64 + 16 × opcode + 32 × constant + 16 × 判定点の要素の数 + 16 × 記録した飛び元の数`。理由: execution-control §5.1 の表では、参照 1 つ（tree の captured cell reference、VM の upvalue reference）と opcode 1 つが 16、32 は値そのものを持つ `Value` slot / captured cell である。判定点の要素は種類と到着の印で値を持たないので、16 の行と同じ粒度に置くと表と揃う。`BlockEnd` の要素の飛び元の列の中身は飛び元の項で別に数える。論理サイズは allocator・platform に依らない数え方（§5.1 冒頭）で、実メモリを写す必要はない（[マニフェスト](manifesto.md) 原則 3、原則 5（表の一貫性））。採らなかった案: B（要素を 32）は、マニフェストには反しないが、要素だけを 32 にする根拠の行が §5.1 に無く、最悪時に効く項（飛び元）は A と同じなので守りは強くならない。
  - **Q2（compile の途中で side table が課金の前に膨らむことの抑え方）= A**: compiler が積むたびに数え、呼び出し側が渡した上限（`HeapBytes` の残り ÷ 単価）を超えたら止め、`BudgetExceeded(HeapBytes)`（`ExecutionPhase::Compile`）として返す。理由: 飛び元は入れ子 d 段で d(d+1)/2 個になり（上の「大きさの上限」）、adopt の課金だけに任せると課金を通る前の host のメモリが `HeapBytes` の上限と無関係に膨らむ（PR #564 の審査の疑いを compile の間に残す）。A は超過を構造化された停止で返し、上限が「残りの `HeapBytes` ÷ 単価」なので compile で止まる script は adopt の課金でも必ず止まる（新しく落ちる script は増えず、止まる時点が早まるだけ）（原則 1・原則 3・原則 6、優先順位の表「制御可能な最悪時負荷」「構造化された停止・失敗」）。採らなかった案: B（adopt の課金だけ）はマニフェストに反しうる（原則 1・原則 3）。変更の小ささ（原則 8）は表の上位の行に優先しない。
  - **Q3（`HEAP_ACCOUNTING_REVISION` の扱い）= A**: 版を 2 に上げ、受理する版を 2 だけにする。理由: execution-control §5.1 は表を版として「固定する」と書き、§3.1 は課金表を変えたら版を 1 つ上げて受理する版を新版だけにする規則を heap の版と対称に書いている。版 1 のまま VM の chunk の課金値を変えると、`ExecutionStarted` の `heap_accounting_revision` から heap の数値がどの表で数えられたかを読み取れない。fuel の版の前例（1→2→3、PR #470 ほか）と同じ扱いで、tree で変わるのは版の値と版 1 の拒否だけである（alpha の後方互換は目指さない）（原則 5・原則 7、execution-control §3.1・§5.1）。採らなかった案: B（版 1 のまま）はマニフェストに反しうる（原則 5・原則 7）。

- **決定記録（判断役が選択（PR #576 のレビュー 03c977d の指摘 2）。Q1=A）**:
  - **Q1（compile の途中で止めるときの上限の数え方と `BudgetExceeded(HeapBytes)` の値）= A**: 1 回の compile の全 chunk（root と全 prototype）の合計で数え、`limit = max_live_heap_bytes`、`used`・`reserved` は compile を呼ぶ時点の ledger の値、`requested = 16 ×（超えた時点の要素と飛び元の数の合計）` とする。理由: chunk ごとに数えると prototype の数だけ上限を超えて課金前の host のメモリに積め、上の決定記録 Q2=A の理由と合わない（[マニフェスト](manifesto.md) 原則 1・原則 3、優先順位の表「制御可能な最悪時負荷」）。合計で数えれば、上限 floor(残り ÷ 16) を超えた compile は adopt の課金でも必ず超え、「新しく落ちる script は増えない」を保てる。`requested` は上限と比べた量そのもので、`used + reserved + requested > limit` が記録の上で必ず成り立ち、`src/budget.rs` の `HeapLedger::charge` の超過と execution-control §7.1 の読み方、逐次に積んで打ち切る経路の `requested` を打ち切った時点の量とする既存の決定（`join` の超過、PR #403 の `path_join`）と同じ規則である（原則 7、原則 5 の説明可能性）。値は全 chunk の合計の数から一意に決まり、AVSF-AT-05 (3) と同じ数で確かめられる（原則 9）。ledger を作る前に compile する呼び出し元では、`used`・`reserved` を「残り」と同じ基準（config の `max_live_heap_bytes` に対して 0）で書く。採らなかった案: B（`requested` を作りかけの chunk 1 つの `bytecode_chunk` の値にする）は、マニフェストに反するとまでは読めないが、合計のうち他の chunk の分を含まず、`used + reserved + requested <= limit` なのに `BudgetExceeded` という記録だけでは説明できない terminal・監査 event が出うる（原則 7）。上限と比べていない量（opcode・定数）が混ざり、値が compiler の内部の進み具合に依るので固定して確かめにくい（原則 9、原則 8）。

##### 実装中の判断（PR #577。判断役が選択（PR #577）、Q1=A）

- **Q1（builtin 名を global のユーザー関数で上書きした呼び出しで、VM の式の入口・operand の yield 可能点が tree とずれうる近似を a でどう扱うか）= A**: a ではこの近似を受け入れる。compiler は式 frame にするか（tree の `needs_expr_frame`）を識別子 callee の静的な束縛（local・upvalue）で決め、静的な束縛を持たない builtin 名は builtin、それ以外の名前はユーザー関数として扱う。b の範囲に「`ConfigError::AuditSliceFuelWithExperimentalBackend` を外す前にこの差を解消し、上書きのケースを差分テストに足す」を書き（`slices.toml` の b の title・コメントと、上の分割小節の追記）、冒頭の逸脱一覧の行は残す。理由: `EngineBuilder::build` は監査 sink・`audit_slice_fuel`・`VmExperimental` の同時設定を拒否し（AVSF-AT-05）、host function も `ConfigError::HostFunctionsWithExperimentalBackend` で VM に届かないので、a の間この差は公開 API から観測できない。拒否の撤去は b の範囲そのものなので、解消を b の範囲と差分テストに結びつければ、差が公開される前に再現可能な test で拾われる（[マニフェスト](manifesto.md) 原則 5・原則 9、優先順位の表「一貫した意味論」「再現可能な検証」）。a の決定記録 Q1=A（PR #562）と audit-vm-triple-c の Q2=A（PR #556）と同じ形で、a の変更をこれ以上広げない（原則 8）。採らなかった案: B（a の中で、builtin 名の共有 lowering の経路ごとに判定点を置き分ける）は、マニフェストには反しないが、`Charge(Expression)` と `ExprEntry` が `JumpIfGlobalDefined` の分岐より前にあるため、入口の判定点を実行時の経路で効かせ分ける新しい仕掛けが lowering 3 種に及び、設計に無い機構をレビュー済みの実装 PR に足すことになる（原則 8）。C（近似を受け入れ、b の範囲には書かない）はマニフェストに反しうる（原則 5・原則 6。b の設計が拾い損ねると、同じ入力で `Yielded` の位置が backend ごとに違う event 列が公開 API に出うる）。

#### fix-audit-vm-heap-queue-kd5 実装スライス（`HeapBytes` の `BudgetCharged` を audit drain queue の判定に入れず、既知の差分一覧の KD-5 を消す）

> 状態: **未実装**（設計のみ）。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。「VM parity フェーズのスライス分割」小節の追記（D-155、kamonabe の決定（回答箱 #492 の要確認 3 への回答 A））が「KD-5 の消し方（tree と VM で queue に入る event をどう揃えるか）は fix のスライスの設計 PR で決める」としたものを具体化する。[開発ループ手順書](loop-runbook.md) §6.7 のフェーズのスライスで、§14.1 の上限は当てず 1 回の実装（§14.3 の 90 分、実装役は Opus）に収める。

設計時点（main `38ca5de`）の事実:

- `tests/vm_parity.rs` の `KNOWN_DIFFS` の KD-5（`Axis::Audit`、`audit/queue_medium_limit`）は、`AUDIT_LOOP_SOURCE` を queue の上限 `AUDIT_MEDIUM_LIMIT`（1000 byte）で流すケースである。KD-5 の pattern を外して流すと、比較の除外（`HeapBytes` の `BudgetCharged` を詰める）を当てた後の列で envelope 21 が違う（tree は全 149 件、VM は全 131 件。tree はその前に 2 回目の `Yielded(AuditBackpressure)` を出している）。
- 除外の前の列（設計役がこの PR の作業で一時的に出した。test は変えていない）では、tree だけが 2 回目の host call（`append_file`）の `HostCallStarted` の直前に `BudgetCharged { resource: HeapBytes, committed_delta: 0, released_delta: 96, charge_count: 1, .. }` を出し、その byte 数の分だけ次のトップレベル境界で queue が上限に届いて yield する。VM はこの位置ではまだ届かず、1 回後の host call の後で yield する。このケースの VM の列には `HeapBytes` の `BudgetCharged` が 1 件も無い（tree は 12 件）。ほかの監査の軸のケースでも VM は 0 件で、tree は 0〜12 件である。
- tree の `HeapBytes` の `BudgetCharged` は、`BudgetLedger::release_heap` の `note_release` からだけ来る（fix-heap-charge-audit-notify の小節の事実。`charge_heap` は通知しない）。呼び出し元は `Value::retrack_list`・`retrack_dict` の縮小（`src/value.rs`、tree と VM の共有）と、tree の評価器の continuation frame（式 frame・block・try・catch）の heap 課金の戻し（`src/eval.rs` の `finish_expr_frame` など）である。VM には continuation frame の heap 課金が無く、`src/vm.rs` は `charge_heap`・`release_heap` を呼ばない。上の 96 byte はこの continuation frame の戻しで、tree の実装に固有の値である。
- `HeapBytes` の数値（absolute heap）は backend ごとに違い、§15.5 は byte 単位の一致を求めない（KD-2・KD-3 も heap の差）。`BudgetCharged` の `usage_after`・`peak_after` も live・peak heap なので、同じ解放を両方が通知しても event の encode 長は一致するとは限らない。
- accumulator（`BudgetChargeAccumulator`、`src/audit.rs`）は tree と VM の共有で、確定 buffer（256 charge で切り出した分）の byte 数は `audit_finalized_charge_bytes` として queue の判定（`AuditQueueMeter::queued_bytes`・`exceeded`）に足される。buffer へ移す flush 点は、host call の開始前（`src/builtin.rs` と `src/vm.rs` の `emits_triple` の腕の `flush_charges_into_audit_events`、fix-audit-flush-before-host-call）、yield 前（`record_backpressure_yield` など）、terminal 前である。
- 試作（設計役がこの PR の作業で一時的に当て、元に戻した。コミットしていない）: accumulator の 256 charge の切り出しを `HeapBytes` のグループでは行わず、host call の開始前の flush で `HeapBytes` のグループだけを accumulator に残す（yield 前・terminal 前の flush は今のまま全グループ）と、`src/` 約 25 行の変更で `audit/queue_medium_limit` の差が消え、`cargo test --no-fail-fast` は KD-5 の項目が「差の出なくなった項目」として残ること以外すべて緑だった（`tests/audit_*.rs`・`tests/vm_parity.rs` の他の軸・crate 内の test を含む）。

割り方: 分けない（1 本）。触るのは accumulator の `HeapBytes` のグループの flush の時点（tree と VM の共有の関数）だけで、試作の規模は約 25 行である。

- **実装範囲**（判断の候補 Q1 は推奨案 A で書いた。判断役が Q1=A を選んだ（PR #583）。下の決定記録。§7.3 の目標の章は下の「§7.3 の改訂」の文のとおり直した）:
  - **`HeapBytes` のグループの flush の時点**: accumulator の `HeapBytes`（`Allocation`）のグループは、256 charge に達しても確定 buffer へ切り出さず（`charge_count` は 256 を超えて数え続ける）、host call の開始前の flush でも accumulator に残す。yield 前・pause 前・terminal 前の flush と、deadline・cancel の時の統合（§10.2）では、今までどおり全グループを畳んで出す。ほかの resource のグループの規則（256 charge・host call の開始前）は変えない。
  - **共有の 1 か所で**: 上の規則は accumulator（`src/audit.rs`）の flush の入口を 2 つ（全グループ用と、host call の開始前用）にして、`src/builtin.rs`（tree）と `src/vm.rs`（VM）の host call の開始前の flush が同じ入口を呼ぶ形にする。tree 用・VM 用の写しを作らない（[マニフェスト](manifesto.md) 原則 5・原則 8。audit-vm-triple-c の「queue の計器の共有」と同じ方針）。
  - **memory の上限**: `HeapBytes` のグループは accumulator の中で常に高々 1 件（`(resource, reason)` で 1 つ）で、何回 heap が動いても大きさは一定である。queue の判定に入らない分の memory は、この 1 件の大きさで有界になる。
  - **`tests/vm_parity.rs`**: `KNOWN_DIFFS` から KD-5 を消す。`audit/queue_medium_limit` は残す。中くらいの上限のケースを足す: (1) 上限を数段階（例: 600・1000・2000 byte）に変えた `AUDIT_LOOP_SOURCE`、(2) host call と host call のあいだのトップレベルで tree の `HeapBytes` のグループが 256 charge を超える source（例: トップレベルの for で `push` と `pop` を 300 回回してから `append_file` を呼ぶ）を中くらいの上限で流すもの。どれも `KNOWN_DIFFS` に項目を足さずに一致する。
- **§7.3 の改訂（判断役が Q1=A を選んだ（PR #583）ので、目標の章に反映した文）**: 「host call開始前、yield前、pause前、terminal前、または256 chargeごとにflushする。」の次に、「ただしlive heap（`HeapBytes`）のグループは、host call開始前と256 chargeごとにはflushせず、yield前・pause前・terminal前だけでflushする。heapの数値はbackendごとに違い（§15.5）、audit drain queue（§10.2）の判定に入るとyieldの位置がbackendで変わるためである。heapのグループは1件の集約なので、queueに入らない間もmemoryは一定である。」を足す。
- **範囲外**:
  - heap の確保・解放の全経路の通知（fix-heap-charge-audit-notify、blocked）と、tree と VM の heap の数値の一致（§15.5、KD-2・KD-3）。
  - queue の上限の判定点に block の末尾を足すこと（`audit-vm-block-end-boundary`）。そのスライスのケース（`Resumed` より小さい上限）はこのスライスで足さない。
  - `HeapBytes` 以外の resource の flush の時点。比較の除外（`tests/vm_parity.rs` の `comparable_audit` が `HeapBytes` の `BudgetCharged` を詰めること）は変えない（heap の数値は §15.5 のとおり比べない）。
  - sink の無い経路（accumulator を drain しない）と CLI。
- **変えないもの**: sink の無い `Engine::run`・CLI・REPL の出力・fuel・heap の課金。`HeapBytes` 以外の `BudgetCharged` の列。全 `BudgetCharged` の delta の合計と Terminal の usage の突合（cumulative resource。heap は flush の時点が変わるだけで、terminal 前に全量が出る）。`tests/` の既存ファイルの期待値（`tests/vm_parity.rs` の KD-5 の削除とケースの追加を除く）と golden fixture。
- **受入基準**（確かめ方は `tests/vm_parity.rs` の `Axis::Audit` と crate 内の `#[cfg(test)]` の test）:
  - **HQK-AT-01（KD-5 の解消）**: `KNOWN_DIFFS` に KD-5 が無く、`audit/queue_medium_limit` を含む監査の軸のケースの差が既知の差分一覧と完全一致する（AVT-AT-15 の test がそのまま緑）。
  - **HQK-AT-02（中くらいの上限の一致）**: 上の「`tests/vm_parity.rs`」の (1)・(2) のケースで、`Yielded`/`Resumed(AuditBackpressure)` の位置と数を含む列と `AuditedOutcome` が tree と一致し、どのケースでも tree の `Yielded(AuditBackpressure)` が 1 回以上ある（yield の起きないケースで一致しても確かめにならないため）。(2) のケースで、tree の列の `HeapBytes` の `BudgetCharged` の `charge_count` が 256 を超える（256 charge で切り出していないこと）。yield 前の flush で tree だけが出す `HeapBytes` の event は buffer に入って queue に数えられるので、resume の後の yield の位置まで揃うことを、(1) の複数の上限のケースで確かめる。揃わない上限があれば、実装役は止まって判断の候補を出す（判断役が選択（PR #583）の条件）。
  - **HQK-AT-03（flush の時点）**: crate 内の accumulator の test で、`HeapBytes` に 300 回 `note_release` しても確定 buffer に入らず（`finalized_queue_bytes` が 0）、host call の開始前用の flush は `HeapBytes` 以外のグループだけを返して `HeapBytes` のグループを残し、全グループ用の flush（yield 前・terminal 前）は `HeapBytes` を `charge_count` 300 の 1 件で返す。`Fuel` は今までどおり 256 charge で切り出す。tree の監査付き実行で、host call の直前の `HostCallStarted` より前に `HeapBytes` の `BudgetCharged` が無く、Terminal より前の列の `HeapBytes` の `released_delta` の合計が今と同じである。
  - **HQK-AT-04（非破壊）**: 上の「変えないもの」のとおり、`tests/` の既存の期待値（KD-5 の削除を除く）と golden fixture を変えずに `cargo test` が緑。確かめ方: `cargo test` と `git diff`（`tests/` の既存ファイルの変更が `tests/vm_parity.rs` の KD-5 の削除とケースの追加だけであること）。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B5（audit sink）。TM-011（event の drop・reorder）: `HeapBytes` の `BudgetCharged` は捨てず、出る位置が yield 前・terminal 前に移るだけである。sequence・Started/Terminal・fail-closed は変えず、HQK-AT-03 の突合と既存の TM-AT-11 で確かめる。TM-017（backend 差）: backend ごとに違う heap の数値が yield の位置に出なくなることを HQK-AT-01・02 で gate する。TM-006・TM-018（memory の枯渇）: queue の判定に入らない `HeapBytes` は accumulator の中の 1 件で一定の大きさなので、ホストが設定した `max_pending_bytes` の守り方は今と同じ（トップレベル境界の soft limit。冒頭の逸脱一覧の B-2 の行）で、HQK-AT-03 で確かめる。B2（capability dispatcher）・B3（host function）・redaction（TM-010）は変えない。
- **想定の変更規模**: `src/` 約 30〜60 行（accumulator の 256 charge の切り出しの条件と host call の開始前用の flush の入口 15〜30、`BudgetLedger` の委譲 5〜10、tree と VM の host call の開始前の呼び出し 5〜10、doc comment の更新 5〜10）。test は約 120〜220 行（`tests/vm_parity.rs` のケースと yield の数の確かめ 60〜120、crate 内の accumulator と tree の列の test 60〜100）。触る仕組みは監査の `BudgetCharged` の flush 1 つ、受入基準は 4 項目。§6.7 のとおり §14.1 の上限は当てない。90 分に収まる根拠: 試作で `src/` 約 25 行・既存の test がすべて緑であることを確かめた。
- **done PR で行う逸脱一覧の更新**: 冒頭の逸脱一覧の VM の監査付き実行の行から、「tree だけが出す `HeapBytes` の `BudgetCharged` も audit drain queue に数えるため、…KD-5 は `fix-audit-vm-heap-queue-kd5` で消す。…）」の文を消す（`HeapBytes` の `BudgetCharged` と usage の heap の数値が一致しないこと、block の末尾の判定点の文は残す）。
- **ほかのスライスとの関係**: fix-heap-charge-audit-notify（blocked）の決定記録 Q1=A（PR #456）は、heap の 256 charge ごとの確定 event を理由の 1 つにしている。Q1=A で §7.3 の heap の flush の時点がその前提と食い違うので、そのスライスを blocked から戻す設計で、その前提（heap の 256 charge ごとの確定）を新しい §7.3 に合わせて直す（判断役が選択（PR #583）の条件。このスライスはその小節を書き換えない）。audit-vm-slice-fuel-a（ready、実装 PR #577 は一時停止）とは、slice fuel の yield 前の flush が全グループ用の入口のままなので、範囲は重ならない。

判断の候補（この PR に書いたもの）:

- **Q1**: KD-5 をどう消すか（tree と VM で、audit drain queue の判定に入る event をどう揃えるか）。A（推奨）: `HeapBytes` のグループを host call の開始前と 256 charge の flush の対象から外し、yield 前・pause 前・terminal 前だけで出す（§7.3 を改訂）。B: flush の時点は変えず、queue の判定（`queued_bytes`・`exceeded`）だけで `HeapBytes` の `BudgetCharged` の byte 数を数えない。C: VM も tree と同じ `HeapBytes` の `BudgetCharged` を出すようにする（heap の通知と数値を tree と揃える。fix-heap-charge-audit-notify と KD-2・KD-3 が先に要る）。

- **決定記録（判断役が選択（PR #583）。Q1=A）**:
  - **Q1（KD-5 をどう消すか）= A**: `HeapBytes` のグループを host call の開始前と 256 charge の flush から外し、yield 前・pause 前・terminal 前だけで出す。§7.3 に heap の例外を足し、入口は tree と VM が共有する 1 か所に置く（上の「実装範囲」と「§7.3 の改訂」のとおり）。理由: (1) heap の数値は backend ごとに違ってよい（§15.5）が、いまはその数値が `Yielded`/`Resumed(AuditBackpressure)` の位置という公開の観測に出ている。A はその経路を断ち、yield の位置を backend によらず揃える（[マニフェスト](manifesto.md) 原則 5、優先順位の表「一貫した意味論 ＞ backend 固有の最適化」、D-155 の「差をなくす」）。(2) queue の判定は、buffer に実際に入った event を今までどおり全部数える。数えないのは accumulator の進行中グループだけで、`BudgetChargeAccumulator`（`src/audit.rs`）が今も「(resource, reason) ごとに 1 件で有界なので数えない」としている扱いと同じである。heap のグループは 1 件の集約で大きさが一定なので、`max_pending_bytes`（§10.2・§11）の守り方は変わらない（原則 1・原則 3）。(3) heap の event は捨てず、§8 規則 7（flush してから Yielded/Terminal）と §7.3 の突合（delta の合計と Terminal の usage）は保たれる（原則 7）。(4) 変更が小さく共有の 1 か所で、試作と HQK-AT-01..04 で確かめられる（原則 8・原則 9）。条件: 失うのは heap の `BudgetCharged` の途中の区切り（host call ごと・256 charge ごとの `usage_after`・`peak_after`）で、全量と peak は残る。原則 7 に反するとは読まないが、§7.3 の目標の章を変えるので、「§7.3 の改訂」の文をこの PR で反映する（反映した）。fix-heap-charge-audit-notify の決定記録 Q1=A（PR #456）の前提は、そのスライスを blocked から戻す設計で直す（上の「ほかのスライスとの関係」）。resume の後の位置まで揃うことは HQK-AT-02 の複数の上限のケースで確かめ、揃わなければ実装役は止まって候補を出す（HQK-AT-02 に書き足した）。採らなかった案: B（flush の時点は変えず、queue の判定でだけ `HeapBytes` を数えない）はマニフェストに反しうる（原則 1・原則 3。heap の event が host call の回数と 256 charge の確定の数だけ buffer に溜まり、それを判定から外すと、ホストが設定した `max_pending_bytes` を超えて memory が溜まりうる。audit-vm-triple-c の決定記録 Q1 の採らなかった案 C（PR #556）と同じ理由）。C（VM も tree と同じ heap の event を出す）は、マニフェストには反しないが、KD-5 を消す手段として成り立つ根拠が無い（§15.5 は heap の byte 単位の一致を求めず、`usage_after`・`peak_after` の値が違えば encode 長が揃うとは限らない。fix-heap-charge-audit-notify（blocked）と KD-2・KD-3 が先に要り、要確認 3 の回答 A の「KD-5 を消す fix をフェーズの次の作業にする」が実現しない）。

#### audit-vm-block-end-boundary 実装スライス（VM の audit drain queue の上限の判定点に block の末尾を足す）

> 状態: **未実装**（設計のみ）。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。audit-vm-triple-c の小節の決定記録 Q1=A（PR #556、実装 #557）が後続へ送った「VM の queue の上限の判定点に、tree の `run_driver` と同じ block の末尾を足す」を具体化する。audit-vm-slice-fuel-a の小節の再設計（issue #563 の判断の反映）の「`audit-vm-block-end-boundary`（todo）との関係」のとおり、a が side table に入れた `BlockEnd` と到着を使い、block の末尾の印を別に作らない。[開発ループ手順書](loop-runbook.md) §6.7 のフェーズのスライスで、§14.1 の上限は当てず 1 回の実装（§14.3 の 90 分、実装役は Opus）に収める。

設計時点（main `01a43bb`）の事実:

- 依存の audit-vm-triple-c（PR #557）・audit-vm-slice-fuel-a（PR #577）は done。fix-audit-vm-heap-queue-kd5（PR #586）も done で、`tests/vm_parity.rs` の `KNOWN_DIFFS` に監査の軸の項目は無い。
- tree の `run_driver_inner`（`src/eval.rs`）は、ループの各周で slice fuel の判定（frame の種類を問わない）の後、最上位が式 frame でなく、`can_yield` で、driver 上の関数呼び出しの中でない（`!in_driver_call()`）ときに queue の上限を判定する。block の frame（if・else・try・catch の本体、ループの 1 反復の本体、root）の `cursor >= stmts.len()` の周（frame を畳む前）もこの判定を通り、その周で `audit_queue_progress` を立てる。文を実行する周でも立てる（関数本体・callback の中の文も同じ関数を通るので立てる）。resume（`run_slice` の先頭）は `Resumed` を積んでから `audit_queue_progress` を偽に戻すので、resume の直後の周では queue の判定は偽で、その周を通ると前進が立つ。上限が `Resumed` 1 件の計上 byte 数より小さいと、次の周（同じ位置の外側の block の末尾や次の文）でまた yield する。
- VM（`src/vm.rs` の `run_frames`）の queue の判定は、frame 1 段・`stop_depth == 0`・計器ありのとき、命令の種類が `Charge(Statement)`・`Loop`・`Return` の命令の前（と命令列の尽きた位置）だけで行い（`audit_queue_boundary`）、side table の要素は見ない。yield したときの再開位置は、その ip の列の末尾（`slice_resume_point` の列の位置を列の長さにする）で、同じ ip の残りの要素を判定し直さない。前進（`audit_queue_progress`）は、この判定を yield せずに通ったときだけ立つ。
- side table（`Chunk::yield_points`、audit-vm-slice-fuel-a）は、tree の driver の周に当たる位置を ip ごとの列で持つ: `Statement`・`BackEdge`（for の最初の反復の前の fallthrough だけで効く要素を含む）・`BlockEnd`（if・else・try・catch・ループの本体の末尾、root・関数本体の末尾。数える到着つき）・`ExprEntry`・`Operand`。`slice_fuel_boundary` は列を順に判定し、効く要素ごとに slice fuel を判定する（slice fuel と強制 yield フックが無ければ何もしない）。
- 測定（設計役がこの PR の作業で一時的に `tests/vm_parity.rs` に足した probe。コミットしていない）: 監査の軸の実行器（`run_audited_case`）で、`Yielded` の数（tree / VM）は、3 反復の while で上限 0 が 14 / 11、1 と 64 が 12 / 9、`AUDIT_LOOP_SOURCE` で 0 が 53 / 40、1 と 64 が 51 / 38、入れ子の if・本体が空の catch を通る source で 0 が 8 / 5、1 と 64 が 3 / 2 だった。上限 400（`AUDIT_TINY_LIMIT`）ではどれも列と outcome が一致した。差はどれも `KNOWN_DIFFS` に載っていない（監査の軸のケースの上限は 400 以上だけなので、gate にかからない）。
- 試作（同じく一時的に当てて元に戻した）: `slice_fuel_boundary` の列の判定の中で、効く要素のうち `ExprEntry`・`Operand` 以外の要素で、frame 1 段・計器ありなら slice fuel の判定の後に queue の上限を判定し、yield したらその要素の位置を再開位置に残し、yield しなければ前進を立てる形にし、命令の種類による判定を外すと、上の probe のどの上限でも列と outcome が tree と一致した（`src/` 約 35 行）。試作は下の判断の候補 Q1 の推奨案 A（frame 2 段以上の要素でも前進を立てる）を含む。

割り方: 分けない（1 本）。触るのは VM の queue の上限の判定点（判定する位置・順・再開位置・前進）だけで、判定点の位置は a の side table がすでに持っている。試作は `src/` 約 35 行で、増えるのは test のケースである。

- **実装範囲**（判断の候補 Q1 は推奨案 A で書いた。判断役が Q1=A を選んだ（PR #592）。下の決定記録）:
  - **判定点を side table の要素にする**: VM の queue の上限の判定を、命令の種類（`Charge(Statement)`・`Loop`・`Return`）ではなく、ip の列の効く要素のうち `Statement`・`BackEdge`・`BlockEnd` の要素で行う（`ExprEntry`・`Operand` では行わない。tree が式 frame の周で queue を判定しないのと同じ）。判定するのは今と同じく frame 1 段・`stop_depth == 0`・計器ありのときだけで、関数本体（frame 2 段以上。tree の `!in_driver_call()`）と callback の再入の中では判定しない。効かない `BlockEnd`（到着が合わないもの）では判定しない。root の末尾は root の `BlockEnd` の要素（`Return` の前）で判定し、命令列の尽きた位置の判定は、compiler の出力では到達しないことを実装時に確かめて、同じ末尾で 2 回判定しない形にする。
  - **判定の順**: 同じ要素では、slice fuel の判定（今のまま）→ queue の上限の判定 → 前進の記録の順にする（tree の 1 つの周の順。両方に当たれば `SliceFuelExhausted`）。queue の上限で yield したら、slice fuel の yield と同じく ip と列の中のその要素の位置を残して戻る。resume はその要素から判定し直す（slice を張り直し、前進が偽なので、その要素ではどちらも yield せず、通って前進が立つ。tree の resume の直後の周と同じ）。今の「列の末尾から再開する」形はやめる。
  - **前進**（判断の候補 Q1 の推奨案 A）: `audit_queue_progress` は、`run_frames(0)` の列の判定で `Statement`・`BackEdge`・`BlockEnd` の効く要素を通ったとき、frame の段数によらず立てる（tree は関数本体の文・block の末尾の周でも立てる）。queue の判定をしない frame 2 段以上でも立てるので、slice fuel の yield（関数本体や式の operand の境界）から resume した後の最初のトップレベルの判定点で、tree と同じく前進が立っている。callback の再入（`stop_depth > 0`）の中の前進は audit-vm-slice-fuel-b へ送る（下の「範囲外」）。
  - **列の判定の入口**: slice fuel の上限・強制 yield フック・queue の計器のどれも無ければ、今と同じく列を引かない（sink の無い経路・CLI・REPL の命令ごとの費用は変えない）。
- **範囲外**:
  - callback（`map`・`filter`・`each`）と bulk builtin の中の yield 可能点と前進（`audit-vm-slice-fuel-b`）。queue の上限は callback の中では tree も判定しないので、b が callback の中の前進を tree に合わせるまで、slice fuel の callback の中の yield から resume した直後の前進だけが残りうる（公開の build は `AuditSliceFuelWithExperimentalBackend` で拒否したまま）。
  - queue の上限の判定を関数本体の中でも行うこと（冒頭の逸脱一覧の B-2 の「トップレベル境界だけの soft limit」の行。tree と同じく soft limit のまま）と、engine 全体の上限（`audit-queue-engine-limit`、blocked）。
  - side table の要素の種類・位置・数える到着（audit-vm-slice-fuel-a のまま。足さない・変えない）と、heap の課金。
  - `HeapBytes` の `BudgetCharged` と usage の heap の数値（§15.5、KD-2・KD-3）。
- **変えないもの**: tree の監査付き経路の event 列と outcome。上限が `Resumed` 以上のときの VM の列（今も tree と一致している）。sink の無い `Engine::run`・CLI・REPL の出力・fuel・heap の課金。cancel・deadline の checkpoint の位置。`tests/` の既存の期待値（下のケースの追加を除く）と golden fixture。`KNOWN_DIFFS` に項目を足さない。
- **受入基準**（確かめ方は `tests/vm_parity.rs` の `Axis::Audit` と crate 内の `#[cfg(test)]` の test）:
  - **VBE-AT-01（`Resumed` より小さい上限の一致）**: `tests/vm_parity.rs` の監査の軸に、上限 0・1・64 byte（`audit_budget_for_test` で設定）で次の source を流すケースを足し、`KNOWN_DIFFS` に項目を足さずに列と `AuditedOutcome` が tree と一致する（AVT-AT-15 の gate がそのまま緑）: `AUDIT_LOOP_SOURCE`、3 反復の while、block の matrix（else の無い if の偽の経路、入れ子の if で内側だけが偽の経路、本体が空の分岐、local を作る本体と作らない本体、for・while の本体の最後の文が if で `continue`・`break` を含むもの、分岐の本体の最後の文が while のもの、分岐の本体の最後の文の式が短絡で終わるもの、本体が空の catch に例外で入る経路、try・catch の本体の最後の文が if のもの、root の末尾）。各 source で、上限 0 の tree の列に `Resumed(AuditBackpressure)` の直後に `Yielded(AuditBackpressure)` が来る対が 1 つ以上ある（同じ ip の 2 つ目以降の要素での yield を確かめるため。無い source は確かめにならないので matrix を直す）。
  - **VBE-AT-02（判定しない位置）**: VBE-AT-01 と同じ上限で、トップレベルの式の中のユーザー関数の呼び出し（例: `let a = f(1) + g(2)` で f・g の本体に host call と if を持つもの）と、関数本体の中の block の末尾を通る source、`map`・`each` の callback の中で host call を呼ぶ source が tree と一致する（式の境界・関数本体・callback の中では queue で yield しない）。
  - **VBE-AT-03（slice fuel との同じ要素・前進）**: crate 内の比較の入口（audit-vm-slice-fuel-a の AVSF-AT の入口）で、`audit_slice_fuel` と `Resumed` より小さい queue の上限を同時に設定した実行が、VBE-AT-01・02 の source で tree と同じ列と outcome になる（同じ要素で両方に当たれば `SliceFuelExhausted` が先。関数本体・式の operand の境界の slice fuel の yield から resume した後の最初のトップレベルの判定点の queue の yield の有無が一致する。判断の候補 Q1 の確かめ）。
  - **VBE-AT-04（前進と中断の畳み方）**: 上限 0 でも VM は前進して完了し、`Yielded`/`Resumed(AuditBackpressure)` の対の数が tree と同じで有界である（今の `avt_at_13_tiny_limit_makes_progress_on_vm` を tree との一致へ強める）。数える到着つきの `BlockEnd`（else の無い if の偽の経路・本体が空の catch）で yield して resume した後も列が一致する（到着を中断の状態に残していること）。REPL の commit・rollback・`exit` の commit と、yield の配送の途中の sink の `Failed` の畳み方（AVT-AT-13 の既存の test）が、block の末尾で yield するケースでも今と同じになる。
  - **VBE-AT-05（非破壊）**: 上の「変えないもの」のとおり、`tests/` の既存の期待値と golden fixture を変えずに `cargo test` が緑。確かめ方: `cargo test` と `git diff`（`tests/` の既存ファイルの変更がケースの追加と VBE-AT-04 の test の強化だけであること）。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B5（audit sink）。TM-011（event の drop・reorder）: 変わるのは `Yielded`/`Resumed(AuditBackpressure)` の対が出る位置と数だけで、sequence・Started/Terminal・fail-closed は変えない。VBE-AT-04・05 と既存の TM-AT-11 で確かめる。TM-017（backend 差）: `Resumed` より小さい上限の差を VBE-AT-01〜03 で gate する。TM-006・TM-018（memory の枯渇）: 判定点が増えるだけで、ホストの上限（`max_pending_bytes`）を超えた queue を tree より遅く畳むことはない（トップレベル境界の soft limit のまま）。前進保証で yield と resume だけを繰り返さないことを VBE-AT-04 で確かめる。B2（capability dispatcher）・B3（host function）・redaction（TM-010）は変えない。
- **想定の変更規模**: `src/` 約 50〜120 行（列の判定への queue の判定の移動と再開位置 20〜40、命令の種類による判定と末尾の判定の整理 10〜30、frame 2 段以上の前進 5〜15、doc comment の更新 15〜35）。test は約 250〜450 行（`tests/vm_parity.rs` の source の matrix とケース 120〜220、crate 内の slice fuel との組み合わせ・前進・中断の test 130〜230）。触る仕組みは VM の監査の queue の判定点 1 つ、受入基準は 5 項目。§6.7 のとおり §14.1 の上限は当てない。90 分に収まる根拠: 試作で `src/` 約 35 行・上の probe のすべての上限で一致を確かめた。test の matrix は audit-vm-slice-fuel-a の AVSF-AT-01 の source を流用できる。
- **done PR で行う逸脱一覧の更新**: 冒頭の逸脱一覧の VM の監査付き実行の行から、「また、VM の queue の上限の判定点は … `audit-vm-block-end-boundary` で解消予定。audit-vm-triple-c の決定記録 Q1=A（PR #557））」の文を消す（`HeapBytes` の `BudgetCharged` と usage の heap の数値の文は残す）。範囲外の callback の中の前進が残るなら、`audit_slice_fuel` の行（`audit-vm-slice-fuel-b` で解消予定）に 1 文足す。

判断の候補（この PR に書いたもの）:

- **Q1**: VM の `audit_queue_progress`（queue の上限の前進保証）を、queue を判定しない frame 2 段以上（トップレベルから呼んだ関数本体）の文・block の末尾・反復の境界でも立てるか。tree は関数本体の文と block の末尾の周でも立てるので、slice fuel の yield（関数本体・式の operand の境界）から resume した後の最初のトップレベルの判定点で、tree は前進が真、今の VM は偽になりうる（slice fuel が要るので、公開の build では `AuditSliceFuelWithExperimentalBackend` の拒否で届かない）。A（推奨）: このスライスで立てる（列の判定で frame の段数によらず `Statement`・`BackEdge`・`BlockEnd` の効く要素を通ったら立てる。callback の中は b へ）。B: 立てない。差は冒頭の逸脱一覧の `audit_slice_fuel` の行に書き、`audit-vm-slice-fuel-b`（拒否を外すスライス）へ送る。

- **決定記録（判断役が選択（PR #592）。Q1=A）**:
  - **Q1（frame 2 段以上での前進）= A**: このスライスで、frame の段数によらず `Statement`・`BackEdge`・`BlockEnd` の効く要素を通ったら `audit_queue_progress` を立てる（callback の再入の中は `audit-vm-slice-fuel-b` へ）。理由: (1) tree の `run_driver_inner` は、文を実行する周と block の `cursor >= stmts.len()` の周で、driver 上の関数呼び出しの中かどうかを見ずに前進を立てる（`!in_driver_call()` で絞るのは queue の判定だけ）。VM は queue の判定を yield せずに通ったときだけ立てるので、frame 2 段以上では立たない。tree が規範（§2.1）なので tree に揃える。(2) 前進の規則は queue の yield の有無を決める規則の一部で、このスライスが揃える判定点・順・再開位置と切り離すと、同じ判定の半分だけが tree と違う形で残る（[マニフェスト](manifesto.md) 原則 5、優先順位の表「一貫した意味論 ＞ backend 固有の最適化」、「VM parity フェーズのスライス分割」の追記、[開発ループ手順書](loop-runbook.md) §6.7）。(3) 立てない側では、slice fuel の resume の後の最初のトップレベルの判定点で、上限を超えた queue を VM が tree より 1 判定点ぶん遅く畳む。A は tree と同じ時点で畳む（原則 1・原則 3）。(4) 同じ関数の中の 5〜15 行で済み、試作が probe のすべての上限で一致した。VBE-AT-03 で確かめられる（原則 8・原則 9）。条件: VBE-AT-03 で一致しなければ、実装役は止まって判断の候補を出す。callback の再入の中の前進は範囲外のまま b へ送り、done PR で冒頭の逸脱一覧の `audit_slice_fuel` の行に書く（上の「done PR で行う逸脱一覧の更新」）。採らなかった案: B（立てずに b へ送る）は、公開の build が拒否で届かないのでマニフェストには反しないが、分かっている差を数行で消せるのに逸脱一覧へ送ることになり、b の範囲が広がる。このスライスで書き換える前進の記録を b でもう一度触るので、変更の小ささと検証のしやすさでも A に劣る。

#### audit-vm-slice-fuel-b のスライス分割

> 状態: 設計のみ（本小節と次の小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。

`slices.toml` の `audit-vm-slice-fuel-b`（「audit-vm-slice-fuel のスライス分割」小節の b の行と、その追記（audit-vm-slice-fuel-a の実装 PR #577 の判断、判断役が選択（PR #577）、Q1=A））を、[開発ループ手順書](loop-runbook.md) §6.7 のフェーズのスライスとして設計する。§6.7「大きさ」のとおり §14.1 の上限は当てず、1 回の実装（§14.3 の 90 分、実装役は Opus）で終わる量に割る。b の範囲は、(3) `map`・`filter`・`each` の callback の中の yield 可能点、(4) `join`・`contains`・`sort` の chunk 境界の yield 可能点、(5) builtin 名を global のユーザー関数で上書きした呼び出しの式の入口・operand の yield 可能点の差の解消、(6) `ConfigError::AuditSliceFuelWithExperimentalBackend` の撤去と `tests/vm_parity.rs` の `Axis::Audit` の slice fuel のケース、の 4 つで、audit-vm-block-end-boundary の設計（PR #592）が (7) callback の再入の中の queue の前進（`audit_queue_progress`）を b へ送った。元の id `audit-vm-slice-fuel-b` は下の 2 つに置き換えて残さない（audit-vm-slice-fuel の a・b の分割と同じ扱い。判断の候補 Q1 の推奨案 A で書き、判断役が Q1=A を選んだ（PR #593）。b1 の小節の決定記録）。

設計時点（main `5026a38`）の事実:

- VM の `map`・`filter`・`each`（`src/vm.rs` の builtin の dispatch の腕）は、要素ごとに `call_fn_value` を呼ぶ。`call_fn_value` は要素の走査 1（`Element`）と invocation 1 を課金し、深さを検査し、callback の `CallFrame` を積んで `run_frames(target_depth)` を Rust の再帰で回し、戻り値を受け取る。部分結果（`map` の `Vec`、`filter` の `Vec`）は Rust の局所変数で、完了の後に `Value::new_list` で課金する。`run_frames` の `stop_depth > 0` の呼び出し元はこの 1 か所だけである。`run_frames` は `stop_depth > 0` の中では slice fuel と queue の上限を判定せず（`slice_fuel_boundary` は `stop_depth == 0` のときだけ呼ぶ）、try handler は `handler.frame_depth > stop_depth` のものだけを扱う（それより浅い handler へは Rust の `Err` で callback の外へ戻す）。
- tree の callback（`step_callback_call`、`src/eval.rs`、[実行予算・協調実行仕様](execution-control.md) §14 の tree-expr-continuation e4）は、式 frame の中の `CallbackIter`（list・func・index・部分結果・`filter` の item・実行中の印）で要素を進め、各要素の callback 本体を driver 上の `FrameKind::Call`（`CallDest::Callback`）で回す。式 frame の 1 段ごとに `Ok(None)` を返して driver の周へ戻るので、周の先頭の slice fuel の判定（`run_driver_inner`）が次の位置で効く: 第 2 引数を評価した後（状態を作る段の前。VM では a の side table の `CallBuiltin` の前の `Operand`）、状態を作った後（要素 0 の呼び出しか、空の List なら完了の段の前）、各要素の callback 本体の中（関数本体の文/反復境界・block の末尾・式の境界。a で VM の side table にある）、callback から戻った後（部分結果へ入れる段の前）、部分結果へ入れた後（次の要素の呼び出しか完了の段の前）。callback の frame は driver 上の関数呼び出しなので、queue の上限はその中で判定しない（`!in_driver_call()`）。部分結果と `CallbackIter` は heap に課金しない（式 frame は課金しない。e2a の判断 Q1=A）。
- tree の `join`・`contains`・`sort`（fuel-bulk-chunk-yield）は、式 frame に `BulkState`（`src/builtin_core.rs`、tree と VM の共有の型）を持ち、`bulk_step` の 1 回（256 要素、`join` は 16 KiB の追記も）ごとに周へ戻る。VM は `builtin_join_budgeted`・`builtin_contains_budgeted`・`builtin_sort_budgeted`（同じ `bulk_step` を完了まで回す wrapper）を 1 回の命令の中で呼ぶ。
- builtin 名の呼び出しは `compile_shared_builtin_call` で、`ExprEntry`（a）と `Charge(Expression)` の後の `JumpIfGlobalDefined` で user 経路と builtin 経路に分かれ、引数の命令列は両方の経路で共有する（issue #292）。式 frame にするか（`ExprEntry`・`Operand` を置くか）は compile 時に静的な束縛で決まり、経路で変わらない（冒頭の逸脱一覧の行、a の小節の「実装中の判断（PR #577）」）。

| スライス | 範囲 | 依存 | 状態 |
|---|---|---|---|
| audit-vm-slice-fuel-b1 | (3)。VM の `map`・`filter`・`each` を、Rust の再帰（`run_frames(target_depth)`）をやめて VM の明示の状態で回し、tree の `step_callback_call` の段の間と callback 本体の中を slice fuel の yield 可能点にする。強制 yield フックでも効かせ、crate 内で tree と比べる。公開の build の拒否は残す | audit-vm-slice-fuel-a | ready（下の小節） |
| audit-vm-slice-fuel-b2 | (4)・(5)・(6)・(7)。`join`・`contains`・`sort` の chunk 境界を yield 可能点にし、builtin 名を上書きした呼び出しの式の yield 可能点の差を解消し、callback の中の queue の前進を tree に合わせてから、`ConfigError::AuditSliceFuelWithExperimentalBackend` を撤去して `tests/vm_parity.rs` の `Axis::Audit` に slice fuel のケースを足す | audit-vm-slice-fuel-b1・audit-vm-block-end-boundary | todo（b1 と audit-vm-block-end-boundary の done の後に設計し、受入基準を採番する） |

割り方の理由:

- (3) は VM の中で別の作りになる。Rust の再帰で回している callback を、要素の位置と部分結果を持つ明示の状態に変え、例外・`exit`・error の unwind と REPL の中断の畳み方をその状態に通す変更で、tree でも e4 として 1 つのスライスだった。(4) は共有の `BulkState` を VM の中断の状態に持たせる変更で、tree でも fuel-bulk-chunk-yield として別のスライスだった。(5) は経路（`JumpIfGlobalDefined`）で効き方の変わる判定点を side table に持たせる変更で、a の判断（PR #577）で採らなかった案 B の機構に当たる。4 つを 1 本にすると、a の再設計（src/ 約 360〜660 行）に近い量の 3 つの違う変更を 1 回で入れることになり、90 分に収まる根拠が無い。
- 最も大きい (3) を b1 に 1 つで置く。(4)・(5) は (3) より小さく、(6) の拒否の撤去は (3)〜(5) と (7) が揃ってからでないと外せない（a の間と同じく、揃う前に外すと backend ごとに違う event 列が公開 API に出る。[マニフェスト](manifesto.md) 原則 5・原則 6）ので、b2 に (6) と一緒に置く。
- (7) は audit-vm-block-end-boundary（ready、order 75）が書き換える前進の記録の上に作るので、b2 の依存に入れる。b1 はその前進の記録を触らない（callback の中で queue を判定しないのは tree と同じで、今の VM とも同じ）。order は b1 が 76（元の b の位置）、b2 が空いている 77 で、audit-vm-block-end-boundary（75）が先に選ばれる。b1 の実装範囲は、audit-vm-block-end-boundary の前でも後でも同じに読める形で書く（下の小節の「audit-vm-block-end-boundary との関係」）。

#### audit-vm-slice-fuel-b1 実装スライス（VM の `map`・`filter`・`each` の callback を明示の状態で回し、slice fuel の yield 可能点にする）

> 状態: **未実装**（設計のみ）。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。上の「audit-vm-slice-fuel-b のスライス分割」小節の b1 の行を具体化する。[開発ループ手順書](loop-runbook.md) §6.7 のフェーズのスライスで、§14.1 の上限は当てず 1 回の実装（§14.3 の 90 分、実装役は Opus）に収める。

- **実装範囲**（判断の候補 Q1・Q2 は推奨案 A で書いた。判断役が Q1=A・Q2=A を選んだ（PR #593）。下の決定記録）:
  - **callback の明示の状態（判断の候補 Q2 の推奨案 A）**: VM の `map`・`filter`・`each` は、`run_frames(target_depth)` の再帰をやめ、`run_frames(0)` の同じループで callback の `CallFrame` を積んで回す。呼び出しごとに、list（`Rc` を共有し複製しない）・func・次の要素の index・部分結果・`filter` の item・builtin 名・行・その呼び出しが待っている callback の frame の深さを持つ状態を VM に置き（callback の呼び出しの入れ子の数だけ積む。数は frame の数以下で、frame の数は `MAX_USER_CALL_DEPTH` で有界）、callback の `ReturnValue` がその深さへ戻ったら、戻り値を状態へ渡して次の段へ進む。監査付き実行かどうか・slice fuel の有無にかかわらず、この 1 つの経路だけで回す（再帰の経路を残さない）。課金（要素の走査 1・invocation 1・`Value::new_list`・`check_collection`・`check_elements_depth`）の種類・量・順と、error の種類・位置は今の `call_fn_value` と dispatch の腕のまま変えない。部分結果と状態は heap に課金しない（今の Rust の局所変数と同じ。tree の `CallbackIter` も課金しない）。
  - **yield 可能点**: tree の `step_callback_call` の段の間に当たる位置で、slice fuel を判定する（a の `slice_fuel_boundary` と同じ判定・同じ前進の規則）。位置は、状態を作った後（要素 0 の呼び出しか完了の前）、callback から戻った後（部分結果へ入れる前）、部分結果へ入れた後（次の要素の呼び出しか完了の前）である。第 2 引数を評価した後の位置は a の `Operand` のままで、足さない。callback 本体の中は、a の side table の要素（関数本体の文/反復境界・block の末尾・式の境界）を `stop_depth == 0` のときと同じく判定する（今の「callback の再入（`stop_depth > 0`）の中では判定しない」をやめる）。数と順は AVSF-AT-01 と同じく強制 yield フックの列で tree と突き合わせる（下の VSB1-AT-01）。
  - **中断と再開**: 上の位置で yield したら、callback の状態の段（どの位置か）を中断の状態に残して戻り、resume はその段から判定し直す（a の列の位置と同じく、resume の直後の位置では yield しない）。callback 本体の中で yield したときは、a の中断の状態（ip・列の位置・frame の到着）に加えて callback の状態の stack を残す。REPL の継続・`abort_suspended_repl_chunk` の畳み方は a と同じで、畳むときに callback の状態も捨てる。
  - **unwind**: callback 本体の中の例外は、今と同じ handler に着く（callback の中の try handler はその中で、callback の外の try handler は呼び出し元で捕まえる）。例外・`exit`・error で callback の frame を畳むときは、その呼び出しの状態も畳む（部分結果を捨てる）。今の `handler.frame_depth > stop_depth` の区別は、状態が待っている深さで置き換える。
  - **queue の上限と前進**: callback の中では queue の上限を判定しない（tree の `!in_driver_call()` と同じ。今の VM とも同じ）。callback の中の queue の前進（`audit_queue_progress`）は触らない（b2 の (7)）。
  - **延期先の付け替え**: `src/vm.rs`・`src/embedding.rs` の doc comment とコメントが延期先として書いている `audit-vm-slice-fuel-b` を、callback の中の yield 可能点は b1（この実装で解消）、それ以外は `audit-vm-slice-fuel-b2` に直す。強制 yield フックの doc comment の「b の範囲では yield しない」を、bulk builtin の chunk 境界だけに書き直す。観測挙動は変えない。
- **範囲外**:
  - `join`・`contains`・`sort` の chunk 境界の yield 可能点、builtin 名を上書きした呼び出しの式の yield 可能点の差、callback の中の queue の前進、`ConfigError::AuditSliceFuelWithExperimentalBackend` の撤去と `tests/vm_parity.rs` の `Axis::Audit` の slice fuel のケース（すべて b2）。
  - sink の無い VM の `Engine::run`・CLI・scheduler の engine の slice yield（execution-control の未実装範囲「VM の式レベル continuation」）。
  - side table の要素の種類・位置・数える到着と heap の課金（a のまま）。
- **変えないもの**: tree の観測挙動。sink の無い VM の実行・CLI・REPL の出力・fuel・heap の課金・error（callback を含む script で、`tests/` の既存の期待値と golden fixture が変わらない）。`audit_slice_fuel` を設定しない VM の監査付き実行の event 列（`tests/vm_parity.rs` の `Axis::Audit` と `KNOWN_DIFFS`）。公開の `EngineBuilder::build` の拒否。bytecode の opcode の列と verifier。
- **受入基準**（確かめ方は crate 内の `#[cfg(test)]` の比較 test（a の AVSF-AT の入口）と `cargo test`。比べ方は a の AVSF-AT と同じ除外）:
  - **VSB1-AT-01（強制 yield フックで callback の yield 可能点が一致）**: 強制 yield フックを有効にした監査付き実行で、`map`・`filter`・`each` を、空の List・1 要素・複数要素、callback 本体に while・for・if・try を含むもの、callback の中のユーザー関数の呼び出しと再帰、callback の中の `map`（入れ子）、文の位置と式の operand の位置（例: `let n = len(map(xs, f)) + 1`）、`filter` の真偽の両方の経路で流し、sink が受け取る列（`Yielded`/`Resumed(SliceFuelExhausted)` の数・`poll_index`・`usage` の fuel を含む）と `AuditedOutcome` が tree と一致する。
  - **VSB1-AT-02（実際の slice fuel）**: `audit_slice_fuel` を数段階（1 回の callback の課金より小さい値を含む）変え、callback 本体の中に host call（fs 4 builtin の allow・deny）を含む source を流し、列と `AuditedOutcome` が tree と一致する。強制 yield フックも slice fuel も無い実行では、callback を含む source の列が今と同じ。
  - **VSB1-AT-03（unwind と終了の経路）**: callback の中で yield した後に、callback の中の例外を callback の中の try で捕まえる経路・callback の外の try で捕まえる経路・未捕捉 error（rollback）・`exit`・fuel の上限（`BudgetExceeded`）・callback の arity 違いと呼べない値の error の各経路で、`AuditedOutcome`・Terminal・次の実行から見える context の状態が tree と一致し、yield の配送で sink が `Failed` を返したときは `AuditFailed { withheld: Cancelled }` で context の言語状態が実行の前と同じになる。
  - **VSB1-AT-04（深さと有界性）**: `MAX_USER_CALL_DEPTH` に届く callback の入れ子（callback の中の `map` の再帰）で、error の種類・行が今と同じで、tree とも一致する。callback の状態の数が frame の数以下であることを crate 内の test で確かめ、`src/vm.rs` に `run_frames` を `stop_depth > 0` で呼ぶ箇所が残っていないこと（Rust の再帰で callback を回さないこと）を `git grep` で確かめる。
  - **VSB1-AT-05（非破壊）**: 公開の `EngineBuilder::build` が監査 sink・`audit_slice_fuel`・`VmExperimental` の同時設定を今までどおり拒否する。`tests/` の既存ファイルの期待値（`tests/vm_parity.rs` の `KNOWN_DIFFS` を含む）と golden fixture を変えずに `cargo test` が緑。確かめ方: `cargo test` と `git diff`（`tests/` の既存ファイルを変えていないこと）。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B5（audit sink）。TM-011（event の drop・reorder）は、`Yielded`/`Resumed` の対を a と同じ `AuditYieldPairs` で作り、列を tree と比べる VSB1-AT-01〜03 と既存の TM-AT-11 で確かめる。TM-017（backend 差）は VSB1-AT-01・02 で、公開 API へ出すのは b2（b1 の間は build の拒否のまま、VSB1-AT-05）。TM-005（callback で CPU を占有する）は、callback の中でも slice fuel の yield でホストへ制御を返すことを VSB1-AT-01・02 で確かめる。TM-007（native callback で stack を枯渇させる）は、VM の callback が Rust の再帰を使わなくなることを VSB1-AT-04 で確かめる（[マニフェスト](manifesto.md) 原則 1・原則 4）。B2（capability dispatcher）・B3（host function）・TM-010（payload）は変えない。
- **audit-vm-block-end-boundary との関係**: そのスライス（ready、order 75）は `slice_fuel_boundary` の列の判定に queue の上限の判定と前進を足す。b1 が callback の中でも列を判定するようにしても、queue の判定は frame 1 段・`stop_depth == 0` 相当（callback の中でない）のときだけにする条件をそのスライスの形のまま保つ（callback の中では queue を判定しない）。どちらが先に入っても、b1 は callback の中の queue の前進を変えない（b2 の (7)）。そのスライスの小節（「範囲外」「前進」「done PR で行う逸脱一覧の更新」）は、callback の中の前進の延期先を `audit-vm-slice-fuel-b` と書いている。この設計 PR で b を b1・b2 に置き換えたので、それは `audit-vm-slice-fuel-b2` と読む。そのスライスの done PR が冒頭の逸脱一覧の `audit_slice_fuel` の行に 1 文足すときも、延期先を `audit-vm-slice-fuel-b2` と書く（ready の小節の本文は設計時点の記録として書き換えない。PR #593 のレビューの指摘 1）。
- **想定の変更規模**: `src/` 約 180〜340 行（callback の明示の状態と `ReturnValue` での受け渡し 70〜130、yield 可能点と中断・再開の段 40〜80、unwind と handler の深さの置き換え・REPL の畳み方 40〜80、doc comment とコメントの付け替え 20〜40、crate 内の比較の入口の追加 10〜20）。test は約 350〜550 行（VSB1-AT-01 の source の matrix 120〜180、VSB1-AT-02・03 150〜250、VSB1-AT-04 40〜80、比較の実行器は a のものを流用）。触る仕組みは VM の callback の実行 1 つ、受入基準は 5 項目。§6.7 のとおり §14.1 の上限は当てない。90 分に収まる根拠: 再帰の呼び出し元は `call_fn_value` の 1 か所で、callback の frame は今も `run_frames` の同じ `CallFrame` なので、変わるのは戻り値の受け渡しと要素の段の進め方である。判定・中断・再開・配送・失敗の畳み方は a の `slice_fuel_boundary` と `run_audited_driver_vm` をそのまま使う。tree の e4 の `CallbackIter` が状態の持ち方の手本になる。収まらなければ、実装役は §14.3 の区切りで機械チェックの前に止めて報告する。
- **done PR で行う逸脱一覧の更新**: 冒頭の逸脱一覧の `audit_slice_fuel` の行から「`map`・`filter`・`each` の callback の中と」と「callback の中は `audit-vm-slice-fuel-b1`、」を消し、yield 可能点の列挙に callback の中を足す（延期先の id はこの設計 PR で b1・b2 に書き換えた）。

判断の候補（この PR に書いたもの）:

- **Q1**: `audit-vm-slice-fuel-b` を分けるか。A（推奨）: b1（callback の明示の状態と yield 可能点。拒否は残す）と b2（bulk builtin の chunk 境界・builtin 名の上書きの差・callback の中の queue の前進・拒否の撤去・`tests/vm_parity.rs` のケース）に分ける（上の分割小節）。B: 分けない（1 本）。C: 3 つに分ける（b1 callback、b2 bulk builtin と上書きの差、b3 前進・拒否の撤去・ケース）。
- **Q2**: VM の callback の明示の状態を、どの実行で使うか。A（推奨）: すべての VM の実行でこの 1 つの経路だけを使い、Rust の再帰（`run_frames(target_depth)`）を消す。B: slice fuel・強制 yield フックのある実行（yield しうる実行）だけで明示の状態を使い、それ以外は今の再帰の経路を残す。

- **決定記録（判断役が選択（PR #593）。Q1=A・Q2=A）**:
  - **Q1（`audit-vm-slice-fuel-b` を分けるか）= A**: b1（(3)。callback を明示の状態で回して yield 可能点にし、公開の build の拒否は残す。ready）と b2（(4)〜(7)。depends_on は b1 と `audit-vm-block-end-boundary`。todo）に分ける（上の分割小節と `slices.toml` のとおり）。理由: どの案でも `ConfigError::AuditSliceFuelWithExperimentalBackend` を外すのは (3)〜(7) が揃ってからなので、backend ごとに違う event 列は公開 API に出ない（[マニフェスト](manifesto.md) 原則 5・原則 6）。優先順位の表では差が付かないので、[開発ループ手順書](loop-runbook.md) §6.7「大きさ」（1 回の実装 90 分で終わる量に割る）、変更の小ささ（原則 8）、検証のしやすさ（原則 9）で比べた。(3) は VM の `call_fn_value` の `run_frames(target_depth)` の再帰（`stop_depth > 0` の呼び出し元は 1 か所）を明示の状態へ移し、unwind・REPL の中断をその状態に通す変更である。tree でも tree-expr-continuation-e4 として 1 スライスだった。(4) も fuel-bulk-chunk-yield として別のスライスだった。b1 を先に ready にでき、VSB1-AT-01..05 で callback だけを tree と突き合わせられる。audit-vm-slice-fuel の a・b の分割（決定記録 Q1=A、PR #562）とも一貫する。採らなかった案: B（1 本）は、マニフェストには反しない。ただ、(3)(4)(5) の違う機構を 1 回に重ねるので 90 分に収まる根拠が無い。さらに (7) が done でない `audit-vm-block-end-boundary` に依存するので、b 全体が ready の条件 3 を満たせず、フェーズが止まる。C（3 つに分ける）も、マニフェストには反しない。ただ、b3（前進・拒否の撤去・ケース）を今切る根拠が弱い。b2 を設計する時点で、事実を見てさらに割るかを決められる。
  - **Q2（VM の callback の明示の状態をどの実行で使うか）= A**: すべての VM の実行で明示の状態の 1 つの経路だけを使い、Rust の再帰（`run_frames(target_depth)`）を消す。理由: 経路が 1 つなので、監査・slice fuel・強制 yield フックの有無で callback の課金・error・unwind の順が分かれない（原則 5、原則 8「小さく理解可能な中核」、優先順位の表「一貫した意味論」）。Rust の stack を callback の入れ子の数だけ使わなくなる（原則 1・原則 6、[脅威モデル](threat-model.md) TM-007）。費用として、sink の無い VM の実行（`Engine::run`・CLI・REPL）が通る経路も変わる。ただし本小節は課金の種類・量・順と error の種類・位置を変えないと定めている。その確かめは VSB1-AT-05（`tests/` の既存の期待値と golden fixture を変えずに `cargo test` が緑）と VSB1-AT-04（`stop_depth > 0` の呼び出しが残らないこと、深さの error が今と同じ）で行う。採らなかった案: B（yield しうる実行だけで明示の状態を使い、ほかは再帰を残す）はマニフェストに反しうる（原則 5）。同じ script の callback が設定によって別の経路で実行され、課金・error・unwind の順を 2 つの経路で保つことになる。差が出ても、sink の無い経路の差分テストは片方しか見ない（原則 9）。変更の影響が狭い利点はあるが、仕組みを 2 つ持つことになる。

#### audit-vm-slice-fuel-b2 のスライス分割

> 状態: 設計のみ（本小節と次の小節は設計時点の記録）。現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。

`slices.toml` の `audit-vm-slice-fuel-b2`（上の「audit-vm-slice-fuel-b のスライス分割」小節の b2 の行。(4)・(5)・(6)・(7)）を、[開発ループ手順書](loop-runbook.md) §6.7 のフェーズのスライスとして設計する。§6.7「大きさ」のとおり §14.1 の上限は当てず、1 回の実装（§14.3 の 90 分、実装役は Opus）で終わる量に割る。元の id `audit-vm-slice-fuel-b2` は下の 2 つに置き換えて残さない（audit-vm-slice-fuel の a・b、b の b1・b2 の分割と同じ扱い。判断の候補 Q1 で、判断役が Q1=C を選んだ（PR #602）。b2a の小節の決定記録）。

設計時点（main `15463ca`）の事実:

- 依存の audit-vm-slice-fuel-b1（PR #597）と audit-vm-block-end-boundary（PR #594）は done。`tests/vm_parity.rs` の `KNOWN_DIFFS` に監査の軸の項目は無い。
- (4) tree の `join`・`contains`・`sort` は式 frame で進める（`is_bulk_call`、`needs_expr_frame` が常に真。ただし親が式 frame でなければ子も式 frame にならない）。引数をすべて評価した dispatch の段で `bulk_start` の状態（`BulkState`、`src/builtin_core.rs`、tree と VM の共有の型）を作って同じ段で最初の chunk を進め、`bulk_step` が `Continue` を返すたびに段を終えて driver の周へ戻る（`step_bulk_call`、`src/eval.rs`）。周の先頭の slice fuel の判定と強制 yield フック（`expr_progress` が前進）だけが効き、queue の上限・cancel/deadline の checkpoint・`audit_queue_progress` は式 frame の周なので触らない。評価済みの引数は `track_bulk_result` まで operand stack に残し、状態は heap に課金しない。VM の `CallBuiltin` の dispatch（`src/vm.rs`）は `builtin_join_budgeted`・`builtin_contains_budgeted`・`builtin_sort_budgeted`（同じ `bulk_step` を完了まで回す wrapper）を 1 回の命令の中で呼ぶ。
- (5) VM の compiler は、式 frame にするか（`ExprEntry`・`Operand` を置くか）を識別子 callee の静的な束縛（local・upvalue）で決める（`needs_expr_frame`・`is_frame_only_builtin_call`、`src/compiler.rs`）。静的な束縛を持たない builtin 名の呼び出しは、`Charge(Expression)` の後の `JumpIfGlobalDefined` で実行時に user 経路と builtin 経路に分かれる（引数が識別子 1 個だけの形は 2 経路を別々に出し、それ以外は引数の命令列を共有する。issue #292）が、`ExprEntry` はこの分岐より前にあり、共有の引数の `Operand` も builtin 経路の判定で置く。tree は実行時の束縛（`env.get_cell(name)`）で決める。
- 測定（設計役がこの設計の作業で crate 内の AVSF-AT の入口（`audit_vm_slice_fuel_a_tests`）に一時的に足した probe。コミットしていない。強制 yield フックの列の件数、tree / VM）: 上書きする関数を使う位置より前に宣言した形（`fn len(x)` を先に置いて `let a = len(2) + 1`、`fn map` を先に置いて文の `map(1, 2)`、`fn join` を先に置いて `let s = join(1, 2)`、`fn pop` を先に置いて `let a = pop(h(1)) + 1`）は一致した（compiler が静的な束縛として解決する）。使う関数の本体より後で global に宣言した形は一致しなかった: `fn g()` の中の `return len(2) + 1` が 33 / 28、`fn g()` の中の文の `map(1, 2)` が 21 / 29、`fn g()` の中の `return pop(h(1)) + 1`（引数に呼び出しを含む）が 44 / 34。上書きしない `let a = pop(h(1))` は一致した。`join`（600 要素の List）は 7833 / 7829、`sort`（600 要素）は 6631 / 6624 で、VM は chunk 境界で yield しない分だけ少ない。
- (7) VM の `yield_point_boundary`（`src/vm.rs`）は、`Statement`・`BackEdge`・`BlockEnd` の効く要素を通ったとき `audit_queue_progress` を立てるが、`callback_states` が空でない（`map`・`filter`・`each` の callback の中）ときだけ立てない。tree は callback の本体（driver 上の `FrameKind::Call`）の文と block の末尾の周でも立てる（`run_driver_inner`）。測定: callback の本体に `append_file` を持つ `map` の source を、`audit_slice_fuel` 1〜50 と queue の上限 0・1・64・400 の組で流すと、slice fuel 8 以上で上限 0・1・64 の組（50 では 400 も）が tree と一致しなかった。この 1 か所の条件を外す試作（一時的に当てて元に戻した）では、すべての組が一致し、crate 内の `audit_vm` の既存の test と `tests/vm_parity.rs` も緑だった。
- (6) `EngineBuilder::build`（`src/embedding.rs`）は、監査 sink・`audit_slice_fuel`・`VmExperimental` の同時設定を `ConfigError::AuditSliceFuelWithExperimentalBackend` で拒否する。`ConfigError` は `#[non_exhaustive]`。この variant を確かめる test は crate 内だけにあり（AVT-AT-14・AVSF-AT-05・VSB1-AT-05）、`tests/` には無い。[組み込みAPI仕様](embedding-api.md) の逸脱一覧に同じ拒否の行があり、「variant を残すか消すかは、先に入る方のスライス（fix-engine-config-audit-fields か `audit-vm-slice-fuel-b2`）で扱う」と書いている（fix-engine-config-audit-fields は todo）。host function は `ConfigError::HostFunctionsWithExperimentalBackend` で VM に届かない。

| スライス | 範囲 | 依存 | 状態 |
|---|---|---|---|
| audit-vm-slice-fuel-b2a | (4)・(7)。`join`・`contains`・`sort` の chunk 境界を slice fuel の yield 可能点にし、callback の中でも queue の前進を立てる。crate 内で tree と比べる。公開の build の拒否は残す | audit-vm-slice-fuel-b1・audit-vm-block-end-boundary | ready（下の小節） |
| audit-vm-slice-fuel-b2b | (5)・(6)。builtin 名を上書きした呼び出しの式の yield 可能点を経路の条件で tree に合わせ、`ConfigError::AuditSliceFuelWithExperimentalBackend` の variant と判定を消して、`tests/vm_parity.rs` の `Axis::Audit` に slice fuel のケースを足す | audit-vm-slice-fuel-b2a | todo（b2a の done の後に設計し、受入基準を採番する。下の「b2b の設計の材料」） |

割り方の理由（判断役が Q1=C を選んだ（PR #602）。b2a の小節の決定記録）:

- (4) は tree と共有の `bulk_step` の `Continue` の後に a の判定を置き、b1 の callback の状態と同じ形で中断する変更で、(7) は試作で 1 か所の条件を外して一致を確かめた。どちらも crate 内の比較（a の AVSF-AT の入口）だけで確かめられ、公開の build の拒否を残したまま入れても、backend ごとに違う event 列は公開 API に出ない（[マニフェスト](manifesto.md) 原則 5・原則 6）。
- (5) は新しい仕組み（経路の条件を持つ side table の要素）で、実装時に束縛が変わりうる経路が見つかれば止まる条件を持つ（下の「b2b の設計の材料」）。(6) の拒否の撤去は (4)・(5)・(7) が揃ってからでないと外せないので、(5) と同じ b2b に置き、(5) の一致を公開 API の差分テスト（`tests/vm_parity.rs`）と同じ PR で確かめる。1 本にすると、(5) で止まったときに確かめ済みの (4)・(7) も一緒に止まる。

b2b の設計の材料（b2b の設計 PR で小節にする。判断役が Q2=A・Q3=A・Q4=A を選んだ（PR #602）。決定記録は b2a の小節）:

- **(5) builtin 名を上書きした呼び出し**（Q2=A）: 静的な束縛を持たない builtin 名の呼び出しで、builtin 経路と user 経路とで tree の式 frame の判定（`needs_expr_frame`・文の値の e1 の形の判定）が違うとき、compiler は両方の経路の判定点を置き、経路でしか効かない要素（呼び出しの `ExprEntry`、共有の引数の `Operand`、引数の中の子の式 frame の要素）に経路の条件（builtin 名と、user 経路か builtin 経路か。入れ子なら外側の条件と合わせる）を持たせる。VM は条件を `JumpIfGlobalDefined` と同じ大域の束縛の有無で評価する（`ExprEntry` は分岐より前なので、判定の時点で束縛を引く）。判定の時点と `JumpIfGlobalDefined` の時点で束縛が変わりえないこと（その間に大域の宣言を実行する経路が無いこと）を実装時に確かめ、変わりうる経路があれば止まって判断の候補を出す。経路の判定が両方で同じ呼び出し（静的な束縛で解決する上書きを含む）の side table は今と同じにする。bytecode の opcode の列と verifier は変えない。受入基準の候補: 使う位置より後で global に宣言したユーザー関数で builtin 名（`len`・`pop`・`map`・`each`・`filter`・`join`・`sort`・`contains` と、引数が識別子 1 個だけの形）を上書きした呼び出しを、文の値（e1 の形を含む）・式の operand・引数に呼び出しを含む形（例: `pop(h(1))`）・入れ子で流し、強制 yield フックと実際の slice fuel で列と `AuditedOutcome` が tree と一致する。上書きしない形・先に宣言した形の side table は今と同じ。
- **(6) build の拒否の撤去**（Q4=A）: `ConfigError::AuditSliceFuelWithExperimentalBackend` の variant と `EngineBuilder::build` の判定を消す（`#[non_exhaustive]` の enum の variant の削除。audit-vm-triple-c が `ConfigError::AuditSinkWithExperimentalBackend` を消したのと同じ扱い）。拒否を確かめていた crate 内の test（AVT-AT-14・AVSF-AT-05・VSB1-AT-05 と b2a の拒否の test）は、公開の build が通すことを確かめる形に直す。`tests/vm_parity.rs` の監査の軸（`run_audited_case`）に `audit_slice_fuel`（1 と数段階）を設定するケースを足し、トップレベル・関数本体・式の operand・callback・bulk builtin・上書きを含む source を、queue の上限の有無と組み合わせて流し、`KNOWN_DIFFS` に項目を足さずに一致させる（TM-017 の gate）。
- **host function の呼び出し**（Q3=A）: 扱わない。冒頭の逸脱一覧の compiler の行の host function の部分を、延期先を VM に host function を入れるスライス（[組み込みAPI仕様](embedding-api.md) の E9 の残り。`ConfigError::HostFunctionsWithExperimentalBackend` が拒否する間は公開 API から観測できない）にして残す。
- **b2b の done PR で行う逸脱一覧の更新**: 冒頭の逸脱一覧の `audit_slice_fuel` の拒否の行を消し、compiler の行は host function の部分だけを残す。[組み込みAPI仕様](embedding-api.md) の逸脱一覧の同じ拒否の行を消す。

#### audit-vm-slice-fuel-b2a 実装スライス（VM の `join`・`contains`・`sort` の chunk 境界を slice fuel の yield 可能点にし、callback の中でも audit drain queue の前進を立てる）

> 状態: **未実装**（設計のみ）。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。上の「audit-vm-slice-fuel-b2 のスライス分割」小節の b2a の行を具体化する。[開発ループ手順書](loop-runbook.md) §6.7 のフェーズのスライスで、§14.1 の上限は当てず 1 回の実装（§14.3 の 90 分、実装役は Opus）に収める。

- **実装範囲**:
  - **(4) bulk builtin の chunk 境界**: VM の `join`・`contains`・`sort` の `CallBuiltin` は、tree の `step_bulk_call` と同じく `bulk_start` で状態を作って最初の chunk を進め、`bulk_step` が `Continue` を返すたびに slice fuel を判定する（a の `slice_fuel_boundary` と同じ判定。強制 yield フックの前進は chunk を 1 つ進めたことで立てる。tree の `expr_progress` と同じ）。判定するのは、その呼び出しが tree で式 frame になるとき（compile 時の式 frame の判定が真。親が式 frame でない引数の中の呼び出しでは判定しない）だけで、compiler はその印を side table に置く（opcode と verifier は変えない）。queue の上限は判定せず、`audit_queue_progress` も立てない（tree の式 frame の周と同じ）。yield したら状態と `CallBuiltin` の ip を中断の状態に残して戻り、resume は同じ命令から `bulk_step` を続ける（resume の直後の境界では yield しない。a の列の位置と同じ）。評価済みの引数は完了まで operand stack に残す。状態は同時に 1 つまで（bulk builtin はユーザーのコードを呼ばない）で、heap に課金しない（tree と同じ）。課金の種類・量・順と error の種類・位置は、今の wrapper と同じ `bulk_step` の列のまま変えない。chunk の途中の error（捕まえられるもの・`BudgetExceeded`）と REPL の中断の畳み方（`abort_suspended_repl_chunk`）では、状態を捨てる。
  - **(7) callback の中の queue の前進**: `yield_point_boundary` で、callback の中（`callback_states` が空でない）でも `Statement`・`BackEdge`・`BlockEnd` の効く要素を通ったら `audit_queue_progress` を立てる（tree の `run_driver_inner` と同じ。audit-vm-block-end-boundary の決定記録 Q1=A が範囲外として b へ送ったもの）。callback の中で queue の上限を判定しないことは変えない（frame 1 段でだけ判定する）。
  - **延期先の付け替え**: `src/vm.rs`・`src/embedding.rs`・`src/compiler.rs` の doc comment とコメントの延期先 `audit-vm-slice-fuel-b2` のうち、bulk builtin の chunk 境界と callback の中の前進は実装した内容に書き直し、build の拒否・公開 API からは `u64::MAX` だけが届くこと・builtin 名の上書きは `audit-vm-slice-fuel-b2b` に直す。強制 yield フックの doc comment の「`join`・`contains`・`sort` の chunk 境界では yield しない」を消す。観測挙動は変えない。
- **範囲外**:
  - builtin 名を上書きした呼び出しの式の yield 可能点の差、`ConfigError::AuditSliceFuelWithExperimentalBackend` の撤去と `tests/vm_parity.rs` の `Axis::Audit` の slice fuel のケース（`audit-vm-slice-fuel-b2b`）。host function の呼び出しの式の yield 可能点の差（Q3=A。VM に host function を入れるスライス）。
  - sink の無い VM の `Engine::run`・CLI・scheduler の engine の slice yield（execution-control の未実装範囲「VM の式レベル continuation」）。
  - queue の上限の判定を関数本体・callback の中でも行うこと（冒頭の逸脱一覧の B-2 の行。tree と同じ soft limit のまま）。
  - `HeapBytes` の `BudgetCharged` と usage の heap の数値（§15.5、KD-2・KD-3。vm-parity-for-iter-peak-heap）。
- **変えないもの**: tree の観測挙動。sink の無い VM の実行・CLI・REPL の出力・fuel・heap の課金・error（bulk builtin を含む script で、`tests/` の既存の期待値と golden fixture が変わらない）。slice fuel・強制 yield フック・queue の計器のどれも無い実行の命令ごとの費用（今と同じく列を引かない）。bytecode の opcode の列と verifier。`audit_slice_fuel` を設定しない VM の監査付き実行の event 列（`tests/vm_parity.rs` の `Axis::Audit` と `KNOWN_DIFFS`）。公開の `EngineBuilder::build` の拒否。
- **受入基準**（確かめ方は crate 内の `#[cfg(test)]` の比較 test（a の AVSF-AT の入口）と `cargo test`。比べ方は a の AVSF-AT と同じ除外）:
  - **VSB2A-AT-01（bulk builtin の chunk 境界の位置）**: 強制 yield フックと、`audit_slice_fuel` を数段階（1 を含む）変えた実行で、`join`（256・257・512・600 要素、1 要素が長く 16 KiB の追記で区切れるもの、空の List）・`contains`（先頭・途中の chunk・末尾で見つかるもの、見つからないもの、第 1 引数が List でないもの）・`sort`（256 要素以下・257 要素以上・空の List）を、文の値・式の operand・関数本体の中・`map` の callback の中・式 frame にならない親の引数の中に置いて流し、sink が受け取る列（`Yielded`/`Resumed(SliceFuelExhausted)` の数・`poll_index`・`usage` の fuel を含む）と `AuditedOutcome` が tree と一致する。
  - **VSB2A-AT-02（chunk の途中の error と終了の経路）**: chunk の境界で yield した後に、後の chunk で起きる error を try で捕まえる経路・未捕捉の経路（rollback）・fuel の上限（`BudgetExceeded`）・`exit` の各経路で、`AuditedOutcome`・Terminal・次の実行から見える context の状態が tree と一致し、捕まえた後の実行が続く。yield の配送で sink が `Failed` を返したときは `AuditFailed { withheld: Cancelled }` で context の言語状態が実行の前と同じになる。中断の状態（bulk の状態）が畳んだ後に残らないことを crate 内の test で確かめる。
  - **VSB2A-AT-03（callback の中の queue の前進）**: `map`・`filter`・`each` の callback の本体に host call（fs 4 builtin の allow・deny）を持つ source を、`audit_slice_fuel` を数段階（1〜50 を含む）と queue の上限 0・1・64・400 の組で流し、列と `AuditedOutcome` が tree と一致する（callback の中の slice fuel の yield から resume した後の最初のトップレベルの判定点の queue の yield の有無が一致する）。上限 0 でも前進して完了し、`Yielded`/`Resumed` の対の数が有界である。
  - **VSB2A-AT-04（非破壊）**: 公開の `EngineBuilder::build` が監査 sink・`audit_slice_fuel`・`VmExperimental` の同時設定を今までどおり拒否する。`tests/` の既存ファイルの期待値（`tests/vm_parity.rs` の `KNOWN_DIFFS` を含む）と golden fixture を変えずに `cargo test` が緑。確かめ方: `cargo test` と `git diff`（`tests/` の既存ファイルを変えていないこと）。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B5（audit sink）。TM-011（event の drop・reorder）: `Yielded`/`Resumed` の対を a と同じ `AuditYieldPairs` で作り、sequence・Started/Terminal・fail-closed は変えない。VSB2A-AT-01〜03 と既存の TM-AT-11 で確かめる。TM-017（backend 差）: VSB2A-AT-01〜03 で crate 内で tree と比べ、公開 API へ出すのは b2b（b2a の間は build の拒否のまま、VSB2A-AT-04）。TM-005（bulk builtin で CPU を占有する）: 大きな List の `join`・`contains`・`sort` でも chunk ごとに slice fuel の yield でホストへ制御を返すことを VSB2A-AT-01 で確かめる（[マニフェスト](manifesto.md) 原則 1・原則 4）。TM-006・TM-018（memory の枯渇）: callback の中の前進を立てても queue の判定点は増えず、トップレベル境界の soft limit のまま、上限 0 でも前進して完了することを VSB2A-AT-03 で確かめる。B2（capability dispatcher）・B3（host function。VM に届かないまま）・TM-010（payload）は変えない。
- **想定の変更規模**: `src/` 約 85〜170 行（bulk builtin の状態と chunk 境界の判定・side table の印・中断と再開・畳み方 60〜120、callback の中の前進 3〜10、doc comment とコメントの付け替え 20〜40）。test は約 250〜400 行（VSB2A-AT-01 の source の matrix 100〜160、VSB2A-AT-02 80〜140、VSB2A-AT-03 40〜80、VSB2A-AT-04 は既存の test、比較の実行器は a のものを流用）。触る仕組みは VM の監査付き実行の slice fuel の yield 可能点と queue の前進 1 つ（b1 と同じ数え方）、受入基準は 4 項目。§6.7 のとおり §14.1 の上限は当てない。90 分に収まる根拠: (7) は試作で 1 か所の条件を外して一致を確かめた。(4) は tree と共有の `bulk_step` の `Continue` の後に a の判定を置くだけで、中断の状態は b1 の callback の状態と同じ形にできる。収まらなければ、実装役は §14.3 の区切りで機械チェックの前に止めて報告する。
- **ほかのスライスとの関係**: vm-parity-for-iter-peak-heap（ready）は VM の for の反復の heap の課金を変え、監査の軸では heap の数値を比べない（§15.5）ので、範囲は重ならない（同じ `src/vm.rs` を触るので、後に入る方が rebase する）。
- **done PR で行う逸脱一覧の更新**: 冒頭の逸脱一覧の `audit_slice_fuel` の行から、「`join`・`contains`・`sort` の chunk 境界では yield しない」と callback の中の queue の前進の文を消し、yield 可能点の列挙に bulk builtin の chunk 境界を足す。拒否と延期先は `audit-vm-slice-fuel-b2b` と書く。[組み込みAPI仕様](embedding-api.md) の逸脱一覧の同じ拒否の行も、chunk 境界の記述を消して延期先を `audit-vm-slice-fuel-b2b` にする。

判断の候補（この PR に書いたもの）:

- **Q1**: `audit-vm-slice-fuel-b2` をさらに分けるか。A（推奨）: 分けない（1 本）。B: b2a（(4)・(5)・(7)。拒否は残す）と b2b（(6) の拒否の撤去と `tests/vm_parity.rs` のケース）に分ける。C: b2a（(4)・(7)）と b2b（(5)・(6)）に分ける。
- **Q2**: (5) の上書きの差をどの仕組みで消すか。A（推奨）: side table の要素に経路の条件を持たせ、VM が `JumpIfGlobalDefined` と同じ大域の束縛の有無で評価する（opcode と verifier は変えない）。B: 経路を記録する命令（または `JumpIfGlobalDefined` の operand）を足し、VM が通った経路で要素を効かせ分ける（opcode と verifier を変える）。C: tree の式 frame の判定を compile 時の静的な束縛に合わせる（tree の観測挙動を変える）。
- **Q3**: 冒頭の逸脱一覧の compiler の行のうち host function の呼び出しの部分を、このスライスで扱うか。A（推奨）: 扱わない（host function の部分を残し、延期先を VM に host function を入れるスライス（E9 の残り）にする）。B: VM の compiler が host function 名を tree と同じく host の呼び出しとして式 frame の判定をするようにする。
- **Q4**: `ConfigError::AuditSliceFuelWithExperimentalBackend` の variant を消すか。A（推奨）: 消す。B: variant を残して使わない（fix-engine-config-audit-fields で消す）。

- **決定記録（判断役が選択（PR #602）。Q1=C・Q2=A・Q3=A・Q4=A）**:
  - **Q1（`audit-vm-slice-fuel-b2` を分けるか）= C**: b2a（(4) bulk builtin の chunk 境界・(7) callback の中の queue の前進。拒否は残す。ready）と b2b（(5) 上書きの経路の条件・(6) 拒否の撤去と `tests/vm_parity.rs` のケース。depends_on は b2a。todo）に分ける（上の分割小節と `slices.toml` のとおり）。理由: どの案でも拒否を外すのは (4)(5)(7) が揃ってからなので、マニフェストに反しうる案は無く（原則 5・原則 6）、優先順位の表でも差が付かないので、変更の小ささ・検証のしやすさと [開発ループ手順書](loop-runbook.md) §6.7「大きさ」（1 回の実装で終わる量に割る）で比べた。1 回で入った b1（PR #597）は +750/−164 行で、1 本の b2 の見積もり（`src/` 約 190〜400 行・tests 約 400〜650 行、4 つの変更と 3 つの比較の matrix）は上側が b1 を超える。(5) は新しい仕組みで止まる条件を持ち、1 本にすると (5) で止まったときに、共有の `bulk_step` に判定を置くだけの (4) と試作で一致を確かめた (7) も一緒に止まる。C なら (4)(7) は crate 内の比較だけで確かめて先に入り、(5) は拒否の撤去と公開 API の差分テストと同じ PR で確かめられる（原則 9。b の分割の決定記録 Q1=A（PR #593）の「b2 を設計する時点で、事実を見てさらに割るかを決められる」）。採らなかった案: A（1 本）は、見積もりの上側が 1 回で入った実績を超え、止まる条件を持つ (5) が確かめ済みの (4)(7) を巻き込む。設計の周が 1 つ減る利点はあるが、マニフェストは開発の速さを優先の対象にしていない。B は、(5) が (4)(7) と同じ側に残るので止まる範囲は A と変わらず、b2b は削除と test だけになって同じ source を 2 回組む。
  - **Q2（(5) の仕組み）= A**: side table の要素に経路の条件を持たせ、VM が `JumpIfGlobalDefined` と同じ大域の束縛の有無で評価する。理由: tree の実行時の束縛での判定（§2.1 の規範 backend）に VM を合わせる向きで、bytecode の opcode の列と verifier の契約を変えず、経路の判定が同じ呼び出しの side table は今のままにできる（原則 5、原則 8、b1 の「変えないもの」）。判定の時点と分岐の時点で束縛が変わりえないことの確かめは、実装時に行う（変わりうる経路があれば止まる）。採らなかった案: B は opcode と verifier の契約を広げるのに、`ExprEntry` が分岐より前にある問題は残る（原則 8、優先順位の表「小さく監査可能な中核」）。C は規範の tree の観測挙動を実験 backend の compile 時の都合に合わせて変えることになり、§2.1 と逆向きである。tree は呼び出し自体を実行時の束縛で解決するので、式 frame の判定だけを静的にすると tree の中でも食い違う。
  - **Q3（host function の部分）= A**: 扱わない。理由: host function は `ConfigError::HostFunctionsWithExperimentalBackend` で VM に届かず、VM の compiler に registry が無いので、tree との一致を test で裏付けられない（原則 9、優先順位の表「再現可能な検証」）。差は逸脱一覧の行に延期先（VM に host function を入れるスライス、E9 の残り）と一緒に残り、その拒否がある間は公開 API に出ない（原則 5 を損なわない）。a の実装中の判断 Q1=A（PR #577）の扱いとも同じ。採らなかった案: B は確かめられない変更を入れて逸脱一覧の行を消すことになり、「満たしている」と記録する裏付けが無い（[マニフェスト](manifesto.md)「現在地の扱い」、原則 9）。
  - **Q4（variant を消すか）= A**: 消す（b2b の範囲）。理由: 返さない variant を公開 API に残すと、ホストが拒否がまだあると読める。`ConfigError` は `#[non_exhaustive]` で、alpha の公開 API の完全な後方互換は「目指さないもの」。audit-vm-triple-c が `ConfigError::AuditSinkWithExperimentalBackend` を消したのと同じ扱いで、[組み込みAPI仕様](embedding-api.md) の逸脱一覧の「先に入る方のスライスで扱う」にも沿う（原則 8）。採らなかった案: B は、使われない variant と「返さない」の但し書きが、fix-engine-config-audit-fields が入るまで公開 API に残る。

#### audit-vm-slice-fuel-b2b 実装スライス（VM の builtin 名を上書きした呼び出しの式の yield 可能点を経路の条件で tree に合わせ、`ConfigError::AuditSliceFuelWithExperimentalBackend` を撤去して `tests/vm_parity.rs` の監査の軸に slice fuel のケースを足す）

> 状態: **未実装**（設計のみ）。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。上の「audit-vm-slice-fuel-b2 のスライス分割」小節の b2b の行と「b2b の設計の材料」（判断役が Q2=A・Q3=A・Q4=A を選んだ（PR #602）。決定記録は b2a の小節）を具体化する。[開発ループ手順書](loop-runbook.md) §6.7 のフェーズのスライスで、§14.1 の上限は当てず 1 回の実装（§14.3 の 90 分、実装役は Opus）に収める。

設計時点（main `c1aeb62`）の事実（原文で確かめたもの）:

- 依存の audit-vm-slice-fuel-b2a（PR #605）は done。冒頭の逸脱一覧の `audit_slice_fuel` の拒否の行は、拒否を残す理由を「builtin 名を上書きした呼び出しの式の yield 可能点の差（compiler の行）」だけにしている。`tests/vm_parity.rs` の `KNOWN_DIFFS` に監査の軸（`Axis::Audit`）の項目は無く、`run_audited_case` は `audit_slice_fuel: None` で流す。
- compiler（`src/compiler.rs`）の式 frame の判定: `compile_expr` は `frame_next` が真なら式の入口（`ExprEntry`）を置き、`compile_operand` は親が式 frame なら子の判定（`needs_expr_frame`）と operand の境界（`Operand`）を置く。`compile_value_expr` は callee と全引数が呼び出しを含まない呼び出し（e1 の形）を式 frame にしないが、`map`・`filter`・`each`・`join`・`contains`・`sort` の呼び出し（`is_frame_only_builtin_call`）は e1 の形でも式 frame にする。`needs_expr_frame` は、静的な束縛（local・upvalue）を持たない builtin 名を builtin として判定する（`map`・`filter`・`each` と bulk builtin は真、`input`・`args`・`now`・`pop` は偽、それ以外は引数が呼び出しを含むとき真）。ユーザー関数の呼び出しは真である。したがって、静的な束縛を持たない builtin 名の呼び出しで builtin 経路と user 経路の判定が違うのは、(i) operand・根の式の位置では `input`・`args`・`now`・`pop` の呼び出しと、それ以外の（callback・bulk でない）builtin 名で引数が呼び出しを含まない呼び出し（builtin 経路は偽、user 経路は真）、(ii) 文の値の位置では e1 の形の `map`・`filter`・`each`・`join`・`contains`・`sort`（builtin 経路は真、user 経路は偽）である。`print` は予約 token で常に builtin なので対象外である。
- 静的な束縛を持たない builtin 名の呼び出しは、`Charge(Expression)` の後の `JumpIfGlobalDefined(name)` で、実行時の大域の束縛（`self.globals.contains_key(name)`、`src/vm.rs`）があれば user 経路へ飛ぶ。引数が識別子 1 個だけの形は builtin 経路（`compile_builtin_call`）と user 経路（`compile_user_call`）を別々に出し、それ以外は `compile_shared_builtin_call` で経路ごとの前処理だけを分けて引数の命令列を共有する（issue #292）。今は、どちらの形も呼び出しの `framed`（builtin 経路の判定）を両方の経路に渡す。`ExprEntry` は `compile_expr` が分岐より前に置く。
- b2a の印（`Chunk::bulk_yield_calls`、`src/chunk.rs`）は `compile_builtin_call` の中で `framed` かつ bulk builtin の `CallBuiltin` の ip を積む。上書きの経路でしか効かない印にはならないが、外側の呼び出しの共有の引数の中にあれば、外側の経路で効くかが変わる（例: 関数本体の `return pop(join(xs, ","))` で `pop` を後で上書きすると、user 経路では `join` が式 frame になる）。
- side table（`Chunk::yield_points`）の要素は `ip`・`kind`・`arrival` を持ち、要素の数と飛び元の数を chunk の heap の課金（`heap_size::bytecode_chunk`、[実行予算・協調実行仕様](execution-control.md) §5.1 の `HEAP_ACCOUNTING_REVISION = 2` の式）と compile の途中の上限に数える（audit-vm-slice-fuel-a の「chunk の heap の課金の再設計」）。`bulk_yield_calls` は命令の数で有界として課金に含めない（b2a）。
- 大域の束縛が増えるのは `RegisterGlobal` の実行だけで、compiler が `RegisterGlobal` を出すのは script のトップレベルの宣言（`declare_local` の `is_script_top_level`）だけである。設計時点の読みでは、式の評価の途中（分岐より前の判定点から分岐まで、また外側の分岐から内側の判定点まで）に大域の束縛が増える経路は無い（実装時に確かめる。下の「止まる条件」）。tree はこの判定を実行時の束縛（`env.get_cell(name)`）で行い、名前に束縛されているのが関数でない値でも user 経路と同じ判定になる（VM の `JumpIfGlobalDefined` も値の種類を見ない）。
- `EngineBuilder::build`（`src/embedding.rs`）の拒否は、監査 sink・`audit_slice_fuel`・`VmExperimental` の同時設定だけを `ConfigError::AuditSliceFuelWithExperimentalBackend` で拒否する。variant を確かめる test は crate 内だけにある（AVT-AT-14 の `src/embedding.rs` 4226 行付近、AVSF-AT-05・VSB1-AT-05・VSB2A-AT-04 の入口の各 1 か所）。`ConfigError` は `#[non_exhaustive]`。host function は `ConfigError::HostFunctionsWithExperimentalBackend` で VM に届かない（Q3=A のとおり扱わない）。

- **実装範囲**:
  - **(5) 経路の条件**（Q2=A）: 静的な束縛を持たない builtin 名の呼び出しで、上の (i)・(ii) のように builtin 経路と user 経路とで式 frame の判定が違うとき、compiler は経路ごとにその経路の判定で compile し、どちらか一方の経路でしか効かない判定点に経路の条件を付ける。条件は「builtin 名と、その名前の大域の束縛があるとき（user 経路）に効くか、無いとき（builtin 経路）に効くか」の組で、入れ子では外側の条件と合わせた積（すべてが成り立つときに効く）にする。条件を付けるのは次の 3 つ:
    - 呼び出し自身の `ExprEntry`（分岐より前にあるので、効くのは判定が真の経路だけ）。
    - 共有の引数の `Operand` と、引数の中の子の式 frame の要素（`ExprEntry`・`Operand`・`Dict` の段の `Operand`・`BlockEnd` などすべての種類）と `bulk_yield_calls` の印（親が式 frame でなければ子も式 frame にならないので、引数の中の要素は親の判定が真の経路でだけ効く）。
    - 引数が識別子 1 個だけの形で経路ごとに別々に出す命令列の中の要素は、その命令列が経路の条件そのものなので、この呼び出しの条件は付けない（外側の条件だけを持つ）。
    VM は、条件を持つ要素と印を、その ip に来たとき条件の名前ごとに `JumpIfGlobalDefined` と同じ大域の束縛の有無（`globals.contains_key`）を引いて評価し、すべて成り立つときだけ今の要素と同じく判定する。条件を持たない要素は今と同じである。経路の判定が両方で同じ呼び出し（静的な束縛で解決する上書き、引数が呼び出しを含む `len` など、ユーザー関数）の side table と印は今と同じにする。ただし例外が 1 つだけある: 共有の形の `push(識別子, 値)` の user 経路の第 1 引数の後には、user 経路の判定が真なら `Operand` の境界を置き、経路の判定が両方で同じ呼び出し（上書きしない普通の `push(識別子, 呼び出しを含む式)` を含む）にも置く（判断役が選択（PR #609）、Q1=A。下の決定記録）。bytecode の opcode の列と verifier は変えない（条件は side table の側に持つ。Q2=A）。
  - **条件の表と heap の課金**（判断役が Q1=B を選んだ（PR #606）。下の決定記録）: compiler は chunk ごとに条件の表を置く。表の要素 1 つは、経路を分ける `JumpIfGlobalDefined` の ip・効く経路（user 経路か builtin 経路か）・外側の条件の番号（無ければ無し）の固定長の組で、builtin 名はその ip の命令から読む（表に文字列を持たない）。入れ子は外側の条件の番号 1 つで表すので、表の要素は入れ子の深さで増えない。side table の要素と `bulk_yield_calls` の印は、条件の番号を高々 1 つ持つ（固定長）。VM は番号から外側へたどって積を評価する。上限: 条件の表の要素の数 ≤ 2 × その chunk の `JumpIfGlobalDefined` の数（経路ごとに高々 1 個）で、要素は固定長である。課金: 条件の表は [実行予算・協調実行仕様](execution-control.md) §5.1 の bytecode chunk の課金に含めず、式と `HEAP_ACCOUNTING_REVISION`（2）は変えない。根拠: 表の要素は `JumpIfGlobalDefined` の命令ごとに定数個・固定長で、その命令は opcode として 16 で課金されるので、課金されない表は課金される opcode の数の定数倍で有界である（`Chunk::lines` と b2a の `bulk_yield_calls` と同じ扱い）。入れ子の深さで増える側（条件を持つ判定点の要素）は今の「判定点の要素数」の項で課金し、compile の途中の上限にも数える。実装でこの上限が成り立たない形（表の要素が可変長になる、`JumpIfGlobalDefined` 1 つあたり 2 個を超える）になるなら、実装役はこの形のまま進めず、止まって判断の候補を出し直す。
  - **止まる条件**: 条件の評価の時点（要素の ip）と、その条件の `JumpIfGlobalDefined` の時点とで、大域の束縛が変わりうる経路（式の評価の途中で `RegisterGlobal` が実行される経路、import・REPL の入力の途中を含む）を実装時に確かめ、見つかれば実装を止めて判断の候補を出す（「b2b の設計の材料」のとおり）。
  - **(6) 拒否の撤去**（Q4=A）: `ConfigError::AuditSliceFuelWithExperimentalBackend` の variant と `EngineBuilder::build` の判定を消す。`audit_slice_fuel` の doc comment と、`src/embedding.rs`・`src/vm.rs`・`src/compiler.rs` の doc comment・コメントのうち拒否と延期先 `audit-vm-slice-fuel-b2b` を書いたものを、実装した内容に書き直す（host function の部分の延期先は VM に host function を入れるスライスのまま）。拒否を確かめていた crate 内の test（AVT-AT-14・AVSF-AT-05・VSB1-AT-05・VSB2A-AT-04 の入口）は、同じ設定の公開の build が通り、`run_audited` の列と `AuditedOutcome` が tree と一致することを確かめる形に直す（AT の ID と意図の記録は test の名前・コメントに残す）。
  - **`tests/vm_parity.rs` の監査の軸**: `run_audited_case` に `audit_slice_fuel` を渡せるようにし、`Axis::Audit` に slice fuel のケースを足す（下の VSB2B-AT-04）。`KNOWN_DIFFS` に項目を足さない。
- **範囲外**:
  - host function の呼び出しの式の yield 可能点の差（Q3=A。VM に host function を入れるスライス、[組み込みAPI仕様](embedding-api.md) の E9 の残り）。冒頭の逸脱一覧の compiler の行は host function の部分だけを残す。
  - sink の無い VM の `Engine::run`・CLI・scheduler の engine の slice yield（execution-control の未実装範囲「VM の式レベル continuation」）。強制 yield フックの公開。
  - queue の上限の判定を関数本体・callback の中でも行うこと（冒頭の逸脱一覧の B-2 の行）。
  - `HeapBytes` の `BudgetCharged` と usage の heap の数値の tree と VM の比べ方（§15.5）。
  - determinism-and-audit §2.1 の VM の `experimental` を外すか（§6.7 の「終わり」の設計 PR で扱う）。fix-engine-config-audit-fields（todo）の `audit_slice_fuel` の扱い。
- **変えないもの**: tree の観測挙動。bytecode の opcode の列と verifier。経路の判定が両方で同じ呼び出しだけを含む chunk の side table・印・chunk の heap の課金値（例外: 共有の形の `push(識別子, 呼び出しを含む式)` を含む chunk は、push の user 経路の第 1 引数の `Operand` の境界の分だけ、その push の呼び出し 1 つにつき side table が 1 要素、VM の chunk の heap の課金値が 16 増える（push の呼び出しが k 個なら k 要素・16 × k）。判断役が選択（PR #609）、Q1=A）。sink の無い VM の実行の出力・fuel・error（この chunk の課金値の分を除く。課金値は sink の無い VM の `Engine::run` でも `max_live_heap_bytes` の判定と `BudgetCharged(HeapBytes)` に出る）と、`audit_slice_fuel` を設定しない VM の監査付き実行の event 列。§5.1 の bytecode chunk の行の式と `HEAP_ACCOUNTING_REVISION`（2。Q1=B）。
- **既存の期待値への影響**: 経路の判定が違う呼び出し（例: 式 frame の中の `len(x)`・`pop(xs)`、文の `map(xs, f)`）を含む chunk では、もう一方の経路の判定点が side table に増えるので、VM の chunk の heap の課金値が要素の単価（16）× 増えた数だけ増える（上書きしているかどうかにかかわらず。side table は実行の設定によらず常に作り常に課金する、audit-vm-slice-fuel-a の「常に作り、常に課金する」）。tree の課金値は変わらない。§15.5 のとおり code artifact の数値は engine 固有で、`tests/vm_parity.rs` の `Axis::Heap` は基準との差か向きだけを比べ、監査の比較は heap の数値を除くので、`KNOWN_DIFFS` は変わらない見込みである。`tests/` の既存の期待値が VM の chunk の課金値の分だけ変わるときは、実装役はその期待値だけを直し、ファイル・ケース・旧値と新値・増えた要素の数を PR 本文の「仕様外で判断した点」に列挙する。それ以外の期待値（出力・fuel・error・tree の値）は変えない。上書きしない普通の `push(識別子, 呼び出しを含む式)` を含む chunk でも、共有の形の push の user 経路の第 1 引数の `Operand` の境界の分だけ、その push の呼び出し 1 つにつき side table が 1 要素増え、VM の chunk の heap の課金値が 16 増える（push の呼び出しが k 個なら k 要素・16 × k。2 周目のレビューの測定: push 2 つの関数本体で 11 → 13 要素・1776 → 1808）（判断役が選択（PR #609）、Q1=A。レビューの測定の例: トップレベルの `push(xs, h(2))` は 10 → 11 要素・1104 → 1120、関数本体の同じ文は 13 → 14 要素・1376 → 1392。`push(xs, 1)` は変わらない）。この値は sink の無い VM の `Engine::run` でも `max_live_heap_bytes` の判定と `BudgetCharged(HeapBytes)` に出る。
- **受入基準**（VSB2B-AT-01〜03・05 の確かめ方は crate 内の `#[cfg(test)]` の比較 test（a の AVSF-AT の入口 `audit_vm_slice_fuel_a_tests`）と `cargo test`。比べ方は a の AVSF-AT と同じ除外。VSB2B-AT-04 は `tests/vm_parity.rs`）:
  - **VSB2B-AT-01（上書きした呼び出しの位置）**: 使う関数の本体より後で global に宣言したユーザー関数で builtin 名（`len`・`pop`・`push`・`map`・`each`・`filter`・`join`・`sort`・`contains`）を上書きした呼び出しを、引数が識別子 1 個だけの形と共有の形の両方で、文の値（e1 の形を含む）・式の operand・引数に呼び出しを含む形（例: `pop(h(1))`）・入れ子（外側だけ・内側だけ・両方を上書き。例: `return len(pop(h(1))) + 1`、`return pop(join(xs, ","))`）に置いて流し、強制 yield フックと実際の slice fuel（1 を含む数段階）で、sink が受け取る列（`Yielded`/`Resumed(SliceFuelExhausted)` の数・`poll_index`・`usage` の fuel を含む）と `AuditedOutcome` が tree と一致する。設計時点の測定で一致しなかった 3 つ（`fn g()` の中の `return len(2) + 1`・文の `map(1, 2)`・`return pop(h(1)) + 1`）を含める。大域に関数でない値を束縛した名前（`let len = 3` を後で宣言）の呼び出しの error の経路も含める。
  - **VSB2B-AT-02（変えない side table と有界）**: 上書きしない形・使う位置より前に宣言した形（静的な束縛）・引数が呼び出しを含む `len` などの、経路の判定が両方で同じ呼び出しだけの source では、compile した chunk の side table と `bulk_yield_calls` に条件を持つ要素が無く、要素の列が条件の導入前と同じである（crate 内の test で、条件を持つ要素の数が 0 であることと、代表の source の要素の列を固定値と比べる）。例外は共有の形の `push(識別子, 呼び出しを含む式)` で、条件を持つ要素は 0 のまま、要素の列は導入前より push の user 経路の第 1 引数の `Operand` が 1 つだけ増える（トップレベルと関数本体の source で固定値と比べ、`push(識別子, 呼び出しを含まない式)` は導入前と同じであることも固定する。判断役が選択（PR #609）、Q1=A）。経路の判定が違う呼び出しを d 段入れ子にした source（共有の形と引数が識別子 1 個だけの形を含む）で、各 chunk の条件の表の要素の数が 2 × その chunk の `JumpIfGlobalDefined` の数以下で（Q1=B の上限。表の要素の型が固定長であることは型で固定する）、d を増やしても `JumpIfGlobalDefined` 1 つあたりの表の要素が 2 個を超えず、chunk の heap の課金値が §5.1 の今の式（条件を持つ判定点の要素は「判定点の要素数」の項に入り、条件の表は入らない）どおりになる。小さな `max_live_heap_bytes` で、条件を持つ要素も compile の途中の上限に数えて止まる。
  - **VSB2B-AT-03（拒否の撤去）**: 監査 sink・`audit_slice_fuel`・`VmExperimental` を同時に設定した公開の `EngineBuilder::build` が通り、その engine の `run_audited` が、トップレベル・関数本体・callback・bulk builtin・上書きを含む source で tree の同じ設定の engine と同じ列と `AuditedOutcome` を返す（crate 内の AVT-AT-14・AVSF-AT-05・VSB1-AT-05・VSB2A-AT-04 の入口の拒否の test を、この形に直したもの）。`ConfigError::AuditSliceFuelWithExperimentalBackend` が `src/` に残っていないことを `git grep` で確かめる。sink の無い build・tree の build の結果は変わらない。
  - **VSB2B-AT-04（公開 API の差分テスト）**: `tests/vm_parity.rs` の `Axis::Audit` に、`audit_slice_fuel` を 1 と数段階（例: 1・2・7・50）設定したケースを足す。source はトップレベル・関数本体・式の operand・`map`・`filter`・`each` の callback・`join`・`contains`・`sort`（256 要素を超える List を含む）・builtin 名の上書き（VSB2B-AT-01 の代表）・fs の host call（allow・deny）を含み、queue の上限（無し・0・1・64）と組み合わせて流す。tree と VM の列と `AuditedOutcome` が一致し、`KNOWN_DIFFS` に項目を足さない（`Axis::Audit` の項目が 0 件のままであることを今の gate が確かめる）。
  - **VSB2B-AT-05（非破壊）**: tree の出力・fuel・heap・error、sink の無い VM の実行の出力・fuel・error、`audit_slice_fuel` を設定しない VM の監査付き実行の event 列が変わらない。`tests/` の既存の期待値と golden fixture は、上の「既存の期待値への影響」で列挙した VM の chunk の heap の課金値のほかは変えずに `cargo test` が緑。確かめ方: `cargo test` と `git diff`（`tests/` の既存の期待値の変更が列挙したものだけであること）。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B5（audit sink）と B1（公開の embedding API。`EngineBuilder::build` の拒否を外す）。TM-017（backend 差）: 公開の build が VM の監査付き実行に `audit_slice_fuel` を通すので、yield の位置の差がホストから観測できるようになる。外す前に VSB2B-AT-01・03 で crate 内で tree と比べ、VSB2B-AT-04 で公開 API の差分テストの gate（`KNOWN_DIFFS`）にかける（[マニフェスト](manifesto.md) 原則 5）。TM-011（event の drop・reorder）: `Yielded`/`Resumed` の対は a と同じ `AuditYieldPairs` で作り、sequence・Started/Terminal・fail-closed は変えない。VSB2B-AT-01・04 と既存の TM-AT-11 で確かめる。TM-005（CPU の占有）: 公開の VM の監査付き実行でも slice fuel の yield でホストへ制御を返すことを VSB2B-AT-04 で確かめる（原則 1・原則 4）。TM-006（巨大な構造で OOM）: 条件を持つ判定点の要素は chunk の課金と compile の途中の上限に数え、課金しない条件の表は 2 × `JumpIfGlobalDefined` の数以下・固定長で有界にする（Q1=B）ことを VSB2B-AT-02 で確かめる（原則 3）。B2（capability dispatcher）・B3（host function。VM に届かないまま）・TM-010（payload）は変えない。
- **想定の変更規模**: `src/` 約 150〜300 行（compiler の経路ごとの判定と条件の付与 70〜140、side table の条件の型と VM の評価 30〜60、拒否の variant・判定の削除と doc comment・コメントの書き直し 30〜60、条件を持つ要素の課金と compile の途中の上限への算入 10〜30）。test は約 350〜550 行（VSB2B-AT-01 の source の matrix 120〜200、VSB2B-AT-02 40〜80、VSB2B-AT-03 の拒否の test の書き直し 40〜80、VSB2B-AT-04 の `tests/vm_parity.rs` のケース 100〜160、既存の期待値の更新は件数次第）。触る仕組みは VM の監査付き実行の slice fuel の yield 可能点 1 つ（b1・b2a と同じ数え方。拒否の撤去はその公開の入口）、受入基準は 5 項目。§6.7 のとおり §14.1 の上限は当てない。90 分に収まる根拠: 1 回で入った b1（PR #597）は +750/−164 行で、本スライスの上側（`src/` 300 + test 550）はそれ以下である。比較の実行器は a の AVSF-AT の入口と `run_audited_case` を流用する。経路の判定の違う形は上の (i)・(ii) に限られ、`compile_builtin_call`・`compile_user_call`・`compile_shared_builtin_call` の 3 か所で経路ごとの `framed` を渡し分ければよい。収まらなければ、実装役は §14.3 の区切りで機械チェックの前に止めて報告する（(5) で止まったときは (6) も入れない。拒否は (5) の一致を確かめてから外す）。
- **ほかのスライスとの関係**: vm-parity-binding-slot-heap（order 78）は VM の binding の heap の課金を変え、監査の軸では heap の数値を比べないので範囲は重ならない（同じ `src/vm.rs`・`src/compiler.rs` を触るので、後に入る方が rebase する）。fix-engine-config-audit-fields（todo）は、本スライスで variant が消えた後の `audit_slice_fuel` の扱いを、そのスライスの設計で見直す。
- **done PR で行う逸脱一覧の更新**: 冒頭の逸脱一覧の `audit_slice_fuel` の拒否の行を消す（行の中の VM の監査付き実行の yield 可能点の列挙も一緒に消す。拒否が無くなり、yield 可能点が目標の §2.1・§8 のとおり tree と同じになるため）。compiler の行は host function の部分だけを残す（延期先は VM に host function を入れるスライス）。[組み込みAPI仕様](embedding-api.md) の逸脱一覧の同じ拒否の行を消す。

判断の候補（この PR に書いたもの）:

- **Q1**: 経路の条件をどう持ち、chunk の heap の課金にどう数えるか。A: chunk ごとに条件の表（要素 1 つ = 経路を分ける `JumpIfGlobalDefined` の ip・効く経路・外側の条件の番号。名前はその ip の命令から読む）を置き、side table の要素と印は条件の番号を 1 つだけ持つ。条件の表の要素を §5.1 の bytecode chunk の行に新しい項（16 × 経路の条件の数）として足し、`HEAP_ACCOUNTING_REVISION` を 3 に上げる（execution-control §5.1・§3.1 と verification-release-operations §6.2 の目標の章を、判断の反映の commit で直す）。B（推奨）: A と同じ条件の表を置くが、条件の表は §5.1 の課金に含めない（式と版は変えない）。条件の表の要素は `JumpIfGlobalDefined` 1 つにつき高々 2 個（経路ごと）で、その命令は opcode として課金されるので、opcode の数の定数倍で有界であり、b2a の `bulk_yield_calls` と同じ根拠で書く。条件を持つ要素そのものは side table の判定点の要素として今の項で課金し、compile の途中の上限にも数える。C: 条件を要素ごとに名前と経路の列（入れ子の深さぶん）で持ち、列の長さを §5.1 の飛び元の項と同じ扱いの新しい項で課金して版を上げる。
  マニフェストに反しうる選択肢: なし（B は課金しない表を持つが、上限（`JumpIfGlobalDefined` の数の 2 倍、それぞれ固定長）と根拠を書くので、原則 3 の予算の外で増えるメモリにはならない。issue #565 の疑いは、上限と課金に含めない根拠が書かれていないことだった）。

- **決定記録（判断役が選択（PR #606）。Q1=B）**:
  - **Q1（経路の条件の持ち方と heap の課金）= B**: 条件の表を chunk ごとに置き、§5.1 の課金の式と `HEAP_ACCOUNTING_REVISION`（2）は変えない（上の実装範囲の「条件の表と heap の課金」）。理由: (1) 原則 3: 条件の表の要素は固定長で、`JumpIfGlobalDefined` 1 つにつき高々 2 個（経路ごと。入れ子は外側の条件の番号 1 つで表すので深さで増えない）。その命令は opcode として 16 で課金されるので、課金されない表は課金される opcode の数の定数倍で有界になる。issue #565 の疑い（飛び元が入れ子の深さ倍に膨らみうるのに、上限と課金に含めない根拠が無い）とは形が違い、深さで増える側（条件を持つ判定点の要素）は今の「判定点の要素数」の項で課金し、compile の途中の上限にも数える。上限と根拠を小節に書き、VSB2B-AT-02 で有界の式を test で固定する（原則 9、優先順位の表「再現可能な検証」）。(2) 既存の決定との一貫性: `Chunk::lines` と b2a の `bulk_yield_calls`（命令の数で有界として課金に含めない）と同じ扱いになる。(3) 変更の小ささ（原則 8）: VM の内部の表のために §5.1 の表・execution-control §3.1 の受理する版・verification-release-operations §6.2・tree の `ExecutionStarted` の `heap_accounting_revision` を動かさずに済む。採らなかった案: A は、マニフェストには反しないが、opcode の数の定数倍で有界な VM 内部の表のために、tree も含む公開の契約（受理する config の版、監査 event の版）を上げることになり、得られるもの（すでに有界なメモリの厳密な課金）に対して変更が広い（原則 8）。優先順位の表「制御可能な最悪時負荷」は B でも満たす。C は、マニフェストには反しないが、要素 × 入れ子の深さでメモリが増える形で、issue #565 で疑いになった「深さ倍」の構造をもう一度持ち込み、版も上がる（原則 3 の最悪値、原則 8）。
  - **反映のときの条件**（判断役が付けたもの）: 小節に上限（条件の表の要素の数 ≤ 2 × `JumpIfGlobalDefined` の数、要素は固定長）と課金に含めない根拠を明記し、VSB2B-AT-02 の有界の式をこの上限にする（上の実装範囲と VSB2B-AT-02 に反映した）。実装でこの上限が成り立たない形（要素が可変長になる、1 命令あたり 2 個を超える）になるなら、B のまま進めず止まって候補を出し直す（実装範囲の「条件の表と heap の課金」の末尾に書いた）。

実装中に分かった事実（実装 PR #609。実装役が main `9469a8c` の上の作業ブランチ `feat/audit-vm-slice-fuel-b2b` で確かめ、レビュー（`6cec9e2`）が main と比べて確かめた）:

- 共有の形の `push(識別子, 値)`（`compile_shared_builtin_call`）は、user 経路の第 1 引数を user 経路だけの前処理で `compile_expr` し、`compile_user_call` と違って第 1 引数の後に `Operand` の境界を置いていなかった。設計時点の事実「どちらの形も呼び出しの `framed` を両方の経路に渡す」はこの差を拾えていなかった。この境界が無いと、上書きした push でも、経路の判定が両方で真の `push(xs, h(2))` でも、VM の `Yielded`/`Resumed` が tree より少ない（VSB2B-AT-01 の push の source で 5 件）。境界は user 経路だけの命令列の中にあるので、条件を付けても要素の数は減らず、VSB2B-AT-01（tree と一致）と「経路の判定が両方で同じ呼び出しの side table を変えない」を両方満たす形は無い。
- 境界を置くと、上書きしない普通の `push(識別子, 呼び出しを含む式)` を含む chunk でも side table が 1 要素・VM の chunk の heap の課金値が 16 増える（レビューの測定: トップレベルの `push(xs, h(2))` を含む chunk は 10 → 11 要素・1104 → 1120、関数本体は 13 → 14・1376 → 1392。`push(xs, 1)` は変わらない。実装役の VSB2B-AT-02 (1) の test の source では、トップレベルの root の chunk が 8 → 9 要素・chunk 木の課金値 1184 → 1200、関数本体の `g` の chunk が 7 → 8 要素・1376 → 1392）。`tests/` の既存の期待値と golden の変更は 0 件。

判断の候補（実装 PR #609 のレビューで出たもの）:

- **Q1**: 共有の形の `push(識別子, 値)` の user 経路の第 1 引数の `Operand` の境界を、経路の判定が両方で同じ呼び出しにも置くか。A（推奨）: 今の実装のまま置き、小節 (5)・「変えないもの」・VSB2B-AT-02 (1) の例外として決定記録に残す。VSB2B-AT-02 (1) の文言と test を、push を含む source でこの例外の分だけ増えることを確かめる形にする。B: 経路の判定が両方で同じ呼び出しの side table を spec どおり変えず、push の user 経路の差は `KNOWN_DIFFS` か逸脱一覧に残し、拒否の撤去（(6)）は差を消す後続スライスまで延ばす（設計の差し戻し）。
  マニフェストに反しうる選択肢: なし（B は差が残るあいだ拒否を保つので、原則 5 の観測差は公開されない）。

- **決定記録（判断役が選択（PR #609）。Q1=A）**: 実装 PR #609 のレビュー（`6cec9e2`）の指摘「選択肢あり 1」を Q1 として判断役が選んだ。
  - **Q1（push の user 経路の第 1 引数の `Operand` の境界）= A**: 経路の判定が両方で同じ呼び出しにも置く（実装のまま）。理由: (1) 原則 5 と優先順位の表「一貫した意味論」。この境界が無いと上書きした push でも `push(xs, h(2))` でも tree より `Yielded`/`Resumed` が少ない。小節の中で VSB2B-AT-01 と「今と同じ side table」がぶつかるのは設計時点の事実の拾い漏れのためで、スライスの目的（yield 可能点を tree に合わせて拒否を外す。§6.7 のフェーズ）に沿うのは VSB2B-AT-01 の側である。(2) 原則 3: 増える要素は §5.1 の今の「判定点の要素数」の項で 16 として課金され、compile の途中の上限にも数えられる。課金されないメモリは増えず、式と `HEAP_ACCOUNTING_REVISION`（2）は変わらない（Q1=B（PR #606）の範囲のまま）。(3) 既存の決定との一貫性: 「既存の期待値への影響」はすでに、上書きの有無にかかわらず判定点が増えた分だけ VM の chunk の課金値が増えることを認めている（audit-vm-slice-fuel-a の「常に作り、常に課金する」、§15.5 のとおり code artifact の数値は engine 固有）。今回の +16 は同じ性質で、対象の形が 1 つ増えるだけである。(4) 原則 9: 例外を小節に書き、push を含む source を VSB2B-AT-02 (1) の固定値の test に入れて検証できる形にする。採らなかった案: B は、マニフェストには反しないが、tree と一致する実装が test で確かめられているのに、VM 内部の side table の 1 要素・16 bytes を保つために既知の差を残し、拒否の撤去と VSB2B-AT-03・04 を後続へ延ばす設計の差し戻しになる。後続のスライスが差を消すときも同じ境界が要るので、行き着く形は A と同じで、優先順位の表（一貫した意味論 > backend 固有の都合）と変更の小ささ（原則 8）で A に劣る。
  - **反映のときの条件**（判断役が付けたもの）: (a) 例外は「共有の形の push の user 経路の第 1 引数の operand の境界」1 つに限る。ほかの形で経路の判定が両方で同じ呼び出しの side table が変わるものが見つかれば、この決定には含めず、止まって候補を出し直す。(b) 上書きしない普通の `push(識別子, 呼び出しを含む式)` を含む chunk で VM の chunk の heap の課金値が 16 増え、sink の無い VM の `Engine::run` でも `max_live_heap_bytes` の判定と `BudgetCharged(HeapBytes)` に出ることを「変えないもの」「既存の期待値への影響」に明記する（上の実装範囲・変えないもの・既存の期待値への影響・VSB2B-AT-02 に反映した）。

#### vm-parity-for-iter-peak-heap 実装スライス（VM も block の scope の continuation frame と block の中の binding を tree と同じ点・量で heap に課金し、既知の差分一覧の KD-2・KD-3 を消す）

> 状態: **未実装**（設計のみ）。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。週次計画 #587 の P-1 から PM が切ったスライス（[開発ループ手順書](loop-runbook.md) §10.1 の空振りの拾い）で、`tests/vm_parity.rs` の `KNOWN_DIFFS` の KD-2（`matrix/*/for_list_*`）・KD-3（`matrix/*/for_dict_*`）を消す。§6.7 のフェーズのスライスで、§14.1 の上限は当てず 1 回の実装（§14.3 の 90 分、実装役は Opus）に収める。

設計時点（main `56b5173`）の事実（設計役がこの PR の作業で一時的に test と `src/budget.rs` を書き換えて流し、元に戻した。コミットしていない）:

- KD-2・KD-3 の pattern を外して流すと、`for` を含む 48 ケース（6 つの置き場所 × `for_list_*`・`for_dict_*` の 4 つ × 2 つの持ち方）のすべてで、基準との差 `[live, peak, reserved]` の peak だけが違う。例: `matrix/top/for_list_plain/unique` は tree `[0, 192, 0]`・VM `[0, 0, 0]`、`matrix/top/for_dict_mutate/unique` は tree `[0, 1354, 0]`・VM `[0, 1194, 0]`、`matrix/repl_prev/for_list_plain/unique` は tree `[0, 288, 0]`・VM `[0, 0, 0]`。live はどれも一致する。
- 差の原因は `for` の反復列の作り方（`src/eval.rs` の `materialize_for_items`）ではない。List は tree・VM とも backing を `Rc` で共有し、Dict の key の列は tree・VM とも `Value::new_iter_str_list` で同じ量を課金する（`src/vm.rs` の `ToIterList`。execution-control §5.2 の反復列の規則、issue #358）。
- 原因は、tree だけが課金する次の 2 つである。
  1. **scope を作る frame の continuation frame**（execution-control §5.1 の「96 + local slot 32 × count」と、その注記「課金するのはスコープを作る frame」）。tree は `if` の分岐（else の無い `if` の偽の経路の空の `else` を含む）・`while` の反復・`try` の本体で 96、`for` の反復・`catch` の本体で 128 を `BudgetLedger::charge_heap` で課金し、frame を畳むときに `release_heap` で戻す（`src/eval.rs` の `enter_scoped_block`・`begin_loop_iteration`・`begin_for_iteration`・`enter_try`・catch の入口）。VM（`src/vm.rs`）は `charge_heap`・`release_heap` を呼ばず、block の scope は compiler の中だけにあって実行時の課金が無い。
  2. **binding の cell**（§5.1 の「Value slot / captured cell 32」）。tree は `let`・ループ変数・catch の変数のどれでも `Env::set` で cell を作って 32 を課金し、scope を畳むと release する。VM の local は stack slot で課金せず、closure に捕捉されて `ensure_local_cell` で cell に昇格したときだけ 32 を課金する。
- 試作 1: tree の `continuation_frame` を 0 にして流すと、`for_*_mutate` の差は 32（ループ変数の cell）、`for_*_plain` の差は 64（ループ変数と、`if on` の中の `let s` の cell）に縮み、ほかの差は出なかった。
- 試作 2: matrix と同じ形（本体を `if on` で囲み、基準は `on = false`）で、`for` 以外の構文を流すと、同じ原因の差が出る。`while`（本体に `let` なし）tree `[0, 128, 0]`・VM `[0, 0, 0]`、`while`（本体に `let`）tree 160・VM 0、`try`（本体に `let`）tree 128・VM 0、`catch`（error を catch）tree 160・VM 0、入れ子の `if`（内側に `let`）tree 224・VM 0（いずれも peak、live は一致）。今の matrix の OPS が `for` 以外でこの差を出さないのは、`push`・`pop` などの本体を囲む `if on` の frame が、基準の側でも空の `else` の frame として同じ 96 を課金して打ち消されるためで、差が無いからではない。
- 関数の定義と呼び出し（`fn g(p) … end` と `g(1)` を `if on` の中に置く）でも差が出る（tree 160・VM 48、引数なしで tree 128・VM 48）。ここには §5.1 が engine ごとに定める function instance の大きさ（tree 64・VM 48 + 16 × 捕捉の数）の差と、引数・関数名の binding の差が混ざっている。
- live が一致し peak だけが違うのは、1・2 の課金が scope を畳むと戻るためである。ただし peak は `max_live_heap_bytes` の判定と同じ live の上に乗るので、同じ script が heap の上限の近くで tree では `BudgetExceeded(HeapBytes)` になり VM では完了する、という観測の差になりうる（[マニフェスト](manifesto.md) 原則 5「資源消費が実行 backend ごとに変わることを許容しない」）。

割り方: 判断の候補 Q2 の推奨案 A で書いた。このスライスは、scope を作る frame の continuation frame（1）と、その scope の中で宣言する binding（ループ変数・catch の変数・block の中の `let`）の課金（2 のうち block に閉じるもの）を、VM で tree と同じ点・量・寿命にする。2 のうち関数の引数・関数の本体の直下の `let`・トップレベルの binding・REPL と `ExecutionContext` に残る binding（baseline の課金、§5.2）は、寿命が scope の外（関数の活性・context）に及び、触る経路（呼び出しと return・REPL の commit / rollback・context の baseline）が別なので、新しい todo のスライス `vm-parity-binding-slot-heap`（Q2=A により、この PR で `slices.toml` に足した。depends_on はこのスライス）へ送る。KD-2・KD-3 を消すのに要るのはこのスライスの範囲だけである（試作 1 の残りの 32・64 はループ変数と block の中の `let`）。この最後の文は、REPL・context の置き場所については足りなかった（下の「実装中に分かった事実」。issue #599 の判断で、このスライスの範囲に rollback journal entry の課金を足した）。

実装中に分かった事実（needs-design issue #599。実装役が main `b5d269a` の上の作業ブランチ `feat/vm-parity-for-iter-peak-heap`（`59baf8d`）で確かめた）:

- 下の実装範囲の continuation frame と block の中の binding の課金を VM に足して KD-2・KD-3 を外すと、`for_list_*`・`for_dict_*` の 48 ケースのうち単発の置き場所（`top`・`fn_local`・`upvalue1`・`upvalue2`）の 32 ケースは全軸で一致し、`matrix/repl_prev/for_*`・`matrix/context_prev/for_*` の 16 ケースだけ、基準との差の peak が tree の方が 48 か 96 大きい（live は一致）。例: `matrix/repl_prev/for_list_plain/unique` は tree `[0, 288, 0]`・VM `[0, 192, 0]`。
- 原因は REPL・context の submission の rollback journal entry（execution-control §5.1 の「rollback journal entry 48 + 保持する旧 value の到達 payload」）である。tree の `Env::set` は journal を張っている間、どの scope の binding でも `journal_scope_entry`（`src/env.rs`）で鍵 `(scope の番号, 名前)` ごとに 1 回だけ entry を作って 48 を課金し、submission の終わり（commit・rollback）まで持つ。鍵の scope の番号は `Env.scopes` の絶対の位置で、global が 0、関数の呼び出しごとに 1（`push_call_frame`）、block の frame ごとに 1 積まれる。VM の journal（`checkpoint_stack_slot`・`checkpoint_cell`、`src/vm.rs`）は入力の開始時点にあった stack slot と cell だけを記録するので、新しい block の binding では entry を作らない。block の中の `let s` とループ変数の 2 つで 96、ループ変数だけで 48 となり、差と数が合う。
- tree の `journal_scope_entry` を一時的に global の scope だけで取るようにすると、matrix の 108 ケースが KD-2・KD-3 なしで一致した（確かめのための変更で、コミットしていない。tree は変えない）。

実装中に分かった事実（needs-design issue #603。実装役が main `15463ca` を取り込んだ作業ブランチ `feat/vm-parity-for-iter-peak-heap`（`c573afd`）で確かめた）:

- 下の実装範囲（continuation frame・block の中の binding・issue #599 の Q1=A の journal entry・Q3=A の opcode と verifier）と FIH-AT-01〜05 の test を書き終えた時点で、`cargo fmt --check`・`cargo clippy` は通り、`cargo test` で落ちるのは `tests/value_nesting_depth_limit.rs` の VND-AT-05（`vnd_at_05_usage_unchanged_within_limit`）だけである。VM の usage `(fuel, live_heap, peak_heap)` は `(3996, 25508, 25508)` から `(3996, 25572, 25580)` に変わる。tree は `(3996, 25204, 25204)` のままで、tree との差は live が 304 → 368、peak が 304 → 376 に広がる（下の「変えないもの」の「tree との差が縮む向き」に当たらない）。
- live の +64 は、足した opcode の bytecode chunk の課金（§5.1 の 16 × 命令数。この script では 2 つの `while` の `HeapFrameEnter`・`HeapFrameExit` の 4 命令）である。下の「§5.1 の表と版」が予告した code artifact の分（§15.5、execution-control §5.3 の A-1 で engine 固有）で、実行時の課金は終わると戻るので、live に残るのはこの分だけである。
- peak の +8（live を超える分）は、最後の `while` の反復で VM が tree と同じ continuation frame（96）を持つようになり、その時点の live が終わった時点の live を 8 上回るためである。tree で peak = live になるのは、トップレベルの binding（`xs`・`i`・`m`・`p`・`s`・`deep`・`j`・`d2`）の cell（32 ずつ）を tree だけが課金し、終わった時点の live の方が大きいためで、これは `vm-parity-binding-slot-heap` の範囲（下の決定記録 Q2=A（PR #596）で送った差）である。
- 同じ script 全体を `if true … end` で囲み、binding をすべて block の中にする（このスライスの範囲の binding だけになる）と、tree と VM の `peak − live` はどちらも 20564 で一致した（tree live 4864・peak 25428、VM live 5600・peak 26164。一時的な test で確かめ、コミットしていない）。
- crate 内の `vm::avsf_side_table_tests::avsf_at_05_adopt_charges_side_table_by_formula`（audit-vm-slice-fuel-a の AVSF-AT-05 の (2) を確かめる test）の「yield の飛び元の数が入れ子の段数の 2 乗以上で増える」assertion が成り立たなくなる。else の無い `if` の偽の経路に空の `else` の frame の入口と出口が入り、段ごとの block の末尾が別の命令の位置に分かれたため、飛び元の数は d − 1 になる。課金が audit-vm-slice-fuel-a の Q1 の式と一致することと、d について単調に増えることは成り立つ。

- **実装範囲**（判断の候補 Q1・Q2・Q3 は推奨案 A で書いた。判断役が Q1=A・Q2=A・Q3=A を選んだ（PR #596）。下の決定記録。rollback journal entry の項は issue #599 の Q1=A（判断役が選択（issue #599））で足した）:
  - **continuation frame の課金（VM）**: VM は、tree が continuation frame を課金するのと同じ構文の同じ経路で、同じ量（`heap_size::continuation_frame(n)`。`if` の分岐・`while` の反復・`try` の本体は n=0、`for` の反復・`catch` の本体は n=1）を `BudgetLedger::charge_heap`（Run フェーズ）で課金し、tree が畳むのと同じ時点で `release_heap` で戻す。合わせるのは tree の frame であって VM の compiler の scope の数ではない（VM の `for` は隠しローカルの外側の scope と本体の scope の 2 段だが、課金は tree の反復の frame 1 つ分を反復ごとに行う。else の無い `if` の偽の経路では空の `else` の分を課金して戻す）。
  - **戻す経路**: 本体の末尾まで実行したときに加え、`break`・`continue`・`return`（関数の中の block を抜ける）・例外の unwind（`catch` へ飛ぶとき、捕まらずに関数・実行を抜けるとき）・runtime error と budget の terminal・REPL の error の入力の rollback（`rollback_repl_chunk`）・`ExecutionContext` の rollback で、開いている frame の課金をすべて戻す。slice fuel・audit backpressure・pause の yield と resume では課金を持ったまま止まり、resume の後に同じ時点で戻す。どの経路でも、終わった後の `live_heap_bytes` が tree と同じになる。
  - **block の中の binding の課金（VM）**: tree が scope の中で `Env::set` で cell を作る binding（ループ変数・catch の変数・`if`・`while`・`for`・`try`・`catch` の本体の中の `let`）について、VM は宣言の時点で §5.1 の 32 を課金し、その scope を畳むときに戻す。`for` のループ変数は tree と同じく反復ごとに課金し直す。closure の捕捉で `ensure_local_cell` が cell に昇格するときは、宣言の時点の課金を cell の課金に移し、32 を二重に数えない（tree は cell 1 つ分しか課金しない）。昇格した cell の寿命（最後の参照の drop で release）は今のまま変えない。
  - **課金の順**: 1 つの frame の中では tree と同じく continuation frame を先に、binding を後に課金する（`begin_for_iteration` と同じ順）。上限を超えたときの error（`BudgetExceeded(HeapBytes)` の resource・phase・line）と、超えた時点で戻すもの（tree は frame の課金を戻し scope を畳む）も tree と同じにする。
  - **block の中の binding の rollback journal entry（VM。issue #599 の Q1=A）**: VM の REPL・`ExecutionContext` の journal を張っている間（tree の `Env` の journal がある間と同じ。REPL の入力と context の execution）、上の「block の中の binding の課金」で課金する binding を宣言するたびに、tree と同じ鍵 `(tree の scope の番号, 名前)` がその submission でまだ記録されていなければ、§5.1 の rollback journal entry（`heap_size::rollback_journal_entry(0)`、48）を 1 回だけ課金して鍵を記録する。同じ鍵の 2 回目以降（`for` の次の反復・同じ深さに続く別の block の同じ名前など）は課金しない。課金した token は既存の VM の journal の entry の token の列（checkpoint の `entry_tokens`）に載せ、submission の終わり（commit・rollback。REPL の error の入力の rollback と context の rollback を含む）まで持ち、ほかの entry とまとめて release する。binding の scope を畳んでも release しない（tree と同じ寿命）。
    - **鍵の scope の番号**: tree の `Env.scopes` の絶対の位置と同じ値にする（global が 0、関数の呼び出しごとに 1、block の frame ごとに 1）。VM では「その時点の call frame の数 − 1 + すべての call frame にわたって開いている heap の frame の数」に当たる（issue #599 の実装役の分析。実装役が tree の鍵を VM で同じに作れない場合があると分かったら、止まって判断の候補を出す）。名前は binding の名前で、VM の binding の課金の opcode（Q3）が名前を持つ形にしてよい（opcode の operand は VM の内部の表し方で、chunk の課金は上の「§5.1 の表と版」のとおり code artifact の数値）。
    - **課金の順と超過**: tree の `Env::set` と同じく、binding の課金（32）を先に、journal entry（48）を後にする。entry の課金で上限を超えたときの error（`BudgetExceeded(HeapBytes)` の resource・phase・line）と、超えた後の `live_heap_bytes`（tree は先に作った cell を捨てて 32 を戻し、鍵を記録しない）も tree と同じにする。このため entry の課金は、`charge_journal_entry`（超過を `pending_heap_stop` に退避し、次の命令の dispatch 前に次の命令の line で表に出す。`pop` などの infallible な checkpoint の経路のためのもの）を経ず、binding の課金の opcode の中で `Value::new_heap_token` の `Result` をその場で返して、その opcode の line（tree の `Env::set` を呼ぶ文の line）で失敗させる。token だけを checkpoint の `entry_tokens` に載せる（PR #600 のレビューの指摘の反映。Q1=A の範囲の中の書き方の修正）。
    - **範囲**: このスライスで課金する block の中の binding だけに付ける。関数の引数・関数の本体の直下・トップレベルの binding の journal entry は、それらの binding の課金そのものと一緒に `vm-parity-binding-slot-heap` の範囲のまま（Q2=A）で、この項はそれを広げない。
  - **VM の表し方（Q3）**: compiler が、scope を作る構文の入口と出口、`break`・`continue` で抜ける frame の数、各 frame の binding の課金を、新しい opcode（例: frame の課金と戻し、binding の課金）として chunk に出す。`return` と例外の unwind は、`CallFrame`・`TryHandler` が入口の時点の「開いている frame の課金の深さ」を持ち、そこまで戻す。verifier は新しい opcode の入口と出口の釣り合いを検査する。
  - **audit**: VM の `release_heap` は tree と同じく accumulator に `HeapBytes` の `BudgetCharged` を通知する（共有の `BudgetLedger` の経路）。`tests/vm_parity.rs` の `comparable_audit` が `HeapBytes` の `BudgetCharged` を詰める比較はそのまま使う。
  - **§5.1 の表と版**: execution-control §5.1 の表（continuation frame・captured cell）は変えないので、`HEAP_ACCOUNTING_REVISION` は 2 のまま（§3.1 の版の規則は表を変えたときに上げる）。VM の bytecode chunk の課金（§5.1 の opcode の数）は、足す opcode の分だけ増える（code artifact の数値は §15.5 と §5.3 の A-1 のとおり engine 固有）。
  - **`tests/vm_parity.rs`**: `KNOWN_DIFFS` から KD-2・KD-3 を消す。matrix の OPS に、試作 2 の構文（`while`・本体に `let` のある `while`・本体に `let` のある `try`・error を catch する `try`/`catch`・内側に `let` のある入れ子の `if`）と、`for` を `break`・`continue` で抜けるもの、本体の中の closure がループ変数を捕捉して外へ持ち出すもの（`push(fs, fn() return x end)` の形）を足す。`return` と、捕まらない例外が `for` の中から抜けるものは、関数の定義を `if on` の外（宣言の側）に置く専用の case 群で足す（function instance の大きさの差を差に入れないため。`dict_retrack_cases` と同じ形）。どれも `KNOWN_DIFFS` に項目を足さずに、全ての置き場所で一致する。REPL 継続の case（`repl_cases`）に、journal entry の鍵を確かめる入力を足す（issue #599 の Q1=A）: (1) 同じ名前の `let` を本体に持つ `for` を数回回す入力（鍵は反復をまたいで 1 回）、(2) 同じ深さに続く 2 つの `if` の本体で同じ名前を `let` する入力（鍵は 1 回）、(3) 深さの違う block で同じ名前を `let` する入力（鍵は深さごと）、(4) 前の入力で定義した関数を呼び、その関数の中の block で `let` する入力（鍵の scope の番号に call frame が入る）。どれも次の入力で前の binding を読み、`KNOWN_DIFFS` に項目を足さずに全軸で一致する。
- **範囲外**:
  - 関数の引数・関数の本体の直下の `let`・トップレベルの binding・REPL と `ExecutionContext` に残る binding の課金（上の「割り方」。Q2=A により `vm-parity-binding-slot-heap` へ）。
  - §5.1 が engine ごとに定める function instance・AST と bytecode chunk の大きさの差（§15.5、§5.3 の A-1）。
  - Call frame・ループの制御 frame・式 frame（§5.1 の注記のとおり課金しない。tree・VM とも 0 のまま）。
  - KD-4（REPL の error の入力の fuel。`vm-parity-repl-error-fuel`）。
  - tree の課金（量・点・寿命。tree は規範で変えない）。
- **変えないもの**: tree の観測挙動（値・error・出力・fuel・budget の各カウンタ・heap・監査の列）。VM の値・error・出力・fuel・heap 以外の budget のカウンタ。`tests/` の既存ファイルの期待値と golden fixture（`tests/vm_parity.rs` の KD-2・KD-3 の削除とケースの追加を除く）。VM の heap の絶対値を期待値に持つ test が足した課金で変わるなら、実装役は変わった test・期待値・理由を PR 本文に一覧にし、tree との差が縮む向きであることを示す（縮まないなら止まって判断の候補を出す）。 issue #603 の Q1=A・Q2=A（判断役が選択（issue #603））で、VND-AT-05 の `VM_EXPECTED` と、crate 内の `avsf_at_05_adopt_charges_side_table_by_formula` の飛び元の数の assertion は、下の決定記録のとおり tree との差が縮む向きでなくても変える。例外はこの 2 つだけで、ほかに縮む向きでない変化が出たら止まって判断の候補を出す。
- **受入基準**（確かめ方はどれも `tests/vm_parity.rs` の matrix と専用の case 群、または crate 内の `#[cfg(test)]` の test）:
  - **FIH-AT-01（KD-2・KD-3 の解消）**: `KNOWN_DIFFS` に KD-2・KD-3 が無く、`vpd_at_02_matrix_matches_known_diffs` が緑（`for_list_*`・`for_dict_*` の 48 ケースで、基準との差 `[live, peak, reserved]` が tree と一致する）。
  - **FIH-AT-02（ほかの scope の構文）**: 上の「`tests/vm_parity.rs`」で足した `while`・`try`・`catch`・入れ子の `if`・`break`・`continue` の OPS が、全ての置き場所と持ち方で、heap の差を含む全軸で tree と一致する。設計時点の main ではこれらのうち少なくとも `while`・`try`・`catch`・入れ子の `if` の peak が一致しないこと（試作 2）を、PR 本文に変更前の実行結果として貼る（一致しない入力で一致を確かめるため）。
  - **FIH-AT-03（戻す経路）**: `return` で `for`・`while`・`try` の中から関数を抜ける case、捕まらない例外が `for` の中から関数を抜けて外側の `catch` に届く case、REPL で `for` の中の runtime error で終わった入力の次の入力（error の入力の rollback で、block の中の binding の journal entry もほかの entry と一緒に戻る）、上の「`tests/vm_parity.rs`」で足した journal entry の鍵の REPL 継続の case（issue #599 の Q1=A）、slice fuel の yield を `for` の本体の途中で起こして resume する実行（公開の build は VM の audit の slice fuel をまだ拒否するので、crate 内の test で tree と VM の監査付きの実行を直接組み立てる。audit-vm-slice-fuel-a の test と同じ形）で、各時点の `live_heap_bytes` の基準との差と、終わった後の `peak_heap_bytes` の基準との差が tree と一致する。
  - **FIH-AT-04（cell の昇格で二重に数えない）**: ループ変数と block の中の `let` を closure が捕捉して持ち出す case で、捕捉の前後と、持ち出した closure を捨てた後の live・peak の基準との差が tree と一致する（宣言の 32 と cell の 32 を重ねない）。
  - **FIH-AT-05（非破壊）**: 上の「変えないもの」のとおり、`tests/` の既存の期待値（KD-2・KD-3 の削除・ケースの追加と、PR 本文に一覧にした VM の heap の絶対値の期待値を除く）と golden fixture を変えずに `cargo test` が緑。新しい opcode を verifier が受け、入口と出口の釣り合わない chunk を拒否する crate 内の test がある。 issue #603 の Q1=A・Q2=A で変える 2 つ（VND-AT-05 の `VM_EXPECTED`、`avsf_at_05_adopt_charges_side_table_by_formula` の飛び元の数の assertion）は、下の決定記録の注記を付け、PR 本文の一覧に載せる。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B1〜B6 のどの境界も動かさない（VM の内部の heap の会計だけで、capability・host function・audit sink の口と OS の境界は変えない）。触る脅威は TM-006（memory の枯渇。VM が scope の frame と binding を heap の予算の外で持たないようにする向きで、FIH-AT-01〜04 で課金の量と寿命を確かめる）と TM-017（backend 差。同じ script の heap の peak と、それに乗る上限の判定が backend で変わらない向きで、FIH-AT-01・02 を `tests/vm_parity.rs` の gate に載せる）。B5 の audit sink は、VM の `release_heap` が `HeapBytes` の `BudgetCharged` を通知するようになるが、比較の除外と queue の判定の規則（§7.3 の heap の例外）は変えず、既存の AVT-AT-15・HQK-AT-01・02 の test がそのまま緑であることで確かめる（FIH-AT-05）。
- **想定の変更規模**: `src/` 約 250〜550 行（compiler の scope の入口・出口と `break`・`continue` の出力 60〜120、opcode の定義・verifier・disassembly 40〜80、VM の実行の課金と戻し・`CallFrame`・`TryHandler`・REPL と context の rollback の巻き戻し 100〜250、`ensure_local_cell` の課金の移し替え 20〜50、doc comment 30〜50）。test は約 200〜350 行（`tests/vm_parity.rs` の OPS と専用の case 群 120〜200、crate 内の verifier と戻す経路の test 80〜150）。issue #599 の Q1=A で、block の中の binding の journal entry の課金（binding の課金の opcode に名前を持たせる、鍵の集合を VM の REPL・context の checkpoint に持たせる、catch の変数の入口の課金）に `src/` 約 40〜80 行、REPL 継続の case に test 約 30〜60 行を足す（実装役の見積もり。合わせて `src/` 約 290〜630 行、test 約 230〜410 行）。触る仕組みは VM の block の scope の heap の会計 1 つ（journal entry は既存の VM の journal の課金に載せ、新しい仕組みを作らない）、受入基準は 5 項目。§6.7 のとおり §14.1 の上限は当てない。90 分に収まる根拠: tree の課金の点は `src/eval.rs` の 5 か所に集まっていて写す対象が決まっており、差は試作 1・2 で原因ごとに量まで分かっている。関数・トップレベル・REPL と context に残る binding（寿命が scope の外に及ぶもの）を Q2=A で外したので、VM の呼び出しと commit の経路には入らない（issue #599 の Q1=A の journal entry は、既存の journal の `entry_tokens` に 1 件足すだけで、commit・rollback の release の経路は今のものをそのまま使う。実装役は 90 分の中に収まる見込みとしている）。実装役が 90 分に収まらないと分かったら、止まって分割の候補を出す。 issue #603 の Q1=A・Q2=A は既存の test の期待値と注記の書き換えだけで、`src/` の行数と受入基準の数は変わらない。
- **done PR で行う逸脱一覧の更新**: 冒頭の未実装範囲の「VM 適合 gate のうち audit 以外の残り」の行の既知の差分一覧の項目から KD-2/KD-3 を消す。関数・トップレベル・REPL と context に残る binding の課金が VM に無いこと（tree との heap の peak の差）を、同じ行か逸脱一覧の新しい行に `vm-parity-binding-slot-heap` への延期として書く（Q2=A）。
- **ほかのスライスとの関係**: `fix-audit-vm-heap-queue-kd5`（done）は `HeapBytes` のグループを yield 前・pause 前・terminal 前だけで flush するので、VM が新しく出す `HeapBytes` の `BudgetCharged` は host call の開始前の flush に入らない。yield 前の flush では buffer に入って queue に数えられるので、監査の軸（`Axis::Audit`）の中くらいの上限のケース（HQK-AT-02）で yield の位置が動いたら、実装役は止まって判断の候補を出す。`audit-vm-slice-fuel-b1`（ready）とは、callback の明示の状態の中で開く block の frame の課金を戻す経路が重なりうる。先に入った方の形に合わせ、後の方が戻す経路の test（FIH-AT-03 か VSB1 の test）を足す。

判断の候補（この PR に書いたもの）:

- **Q1**: KD-2・KD-3 をどちらの backend に揃えて消すか。A（推奨）: VM が tree と同じ点・量・寿命で continuation frame と binding を課金する。B: tree の continuation frame と binding の課金をやめて VM に揃える（execution-control §5.1 を改訂）。C: continuation frame と binding の課金を code artifact と同じく engine 固有の数値とし（§15.5 を改訂）、`tests/vm_parity.rs` の heap の軸の比べ方を変えて一覧から外す。
- **Q2**: このスライスの範囲。A（推奨）: scope を作る frame の continuation frame と、その scope の中の binding（ループ変数・catch の変数・block の中の `let`）だけ。関数の引数・関数の本体の直下・トップレベル・REPL と context に残る binding は新しい todo のスライスへ送る。B: binding の課金を全部（関数・トップレベル・REPL と context の baseline を含む）このスライスで揃える。C: `for` の反復の frame とループ変数だけ（スライスの title のとおり）。
- **Q3**: VM で課金の点をどう表すか。A（推奨）: 新しい opcode を compiler が出し、`return`・例外は `CallFrame`・`TryHandler` が持つ深さまで戻す。B: opcode の列を変えず、yield 可能点と同じく chunk の side table（ip ごとの課金と戻し）に記録して実行ループが引く。

- **決定記録（判断役が選択（PR #596）。Q1=A・Q2=A・Q3=A）**:
  - **Q1（KD-2・KD-3 をどちらの backend に揃えて消すか）= A**: VM が tree と同じ点・量・寿命で、scope を作る frame の continuation frame と binding を heap に課金する。理由: §2.1 は tree を規範 backend とし、backend を結果差を許す determinism input としない。execution-control §5.1 の表が engine ごとに分けるのは function instance と code artifact だけで、continuation frame（96 + 32 × slot）と Value slot / captured cell（32）は分けていない。設計時点の main で、tree は `src/eval.rs` の 5 か所で `heap_size::continuation_frame` を課金し、`src/vm.rs` は `charge_heap`・`release_heap` を呼ばない。peak は `max_live_heap_bytes` の判定と同じ live に乗るので、この差は「同じ script が tree では `BudgetExceeded(HeapBytes)`、VM では完了」という観測の差になりうる（[マニフェスト](manifesto.md) 原則 5、優先順位の表「一貫した意味論」「制御可能な最悪時負荷」）。VM が実際には持たない scope の分まで課金することになるが、§5.1 は allocator に依らない論理サイズで、多めに数える向きなのでホストの予算を緩めない（原則 1・原則 3）。採らなかった案: B（tree の課金をやめる）はマニフェストに反しうる（原則 3。tree が実際に持つ scope と cell の memory を heap の予算の外に出し、規範 backend の課金を検査の都合で減らす）。C（engine 固有の数値として比べ方を変える）はマニフェストに反しうる（原則 5。上限の判定の差が残ったまま一覧から外すだけになる。一覧は差を減らすためのものという D-155 の決定（「VM parity フェーズのスライス分割」の追記）とも合わない。§15.5 が engine 固有でよいとするのは code artifact の数値だけである）。
  - **Q2（このスライスの範囲）= A**: block に閉じる課金（`if`・`while`・`for`・`try`・`catch` の frame と、その中の binding）だけにし、寿命が scope の外に及ぶ binding（関数の引数・関数の本体の直下・トップレベル・REPL と context）は新しい todo のスライス `vm-parity-binding-slot-heap` へ送る（この PR で `slices.toml` に足した）。理由: A と B はどちらもマニフェストに反しないので、[開発ループ手順書](loop-runbook.md) §6.7「大きさ」（1 回 90 分）、変更の小ささ（原則 8）、検証のしやすさ（原則 9）で比べた。A は KD-2・KD-3 を消すのに要る範囲と一致し（試作 1 の残りは 32・64）、同じ原因と分かった `while`・`try`・`catch`・入れ子の `if` の差も FIH-AT-02 で gate に載せる。戻す経路は scope の出入りと unwind に閉じる。残る差は `slices.toml` の todo と本小節の範囲外に書き、done PR で逸脱一覧に書くので、分かっている差が記録の外に落ちない（原則 9）。audit-vm-slice-fuel の a・b、b1・b2 の分け方とも一貫する。採らなかった案: B（binding を全部このスライスで）は、マニフェストには反しないが、VM の呼び出し・return・REPL の commit / rollback・context の baseline（§5.2）という別の経路まで 1 回に重ね、90 分に収まる根拠が無い。C（`for` だけ）はマニフェストに反しうる（原則 5。同じ原因と分かっている `while`・`try`・`catch`・入れ子の `if` の差（tree 128〜224、VM 0）が、今の matrix では検出されず一覧にも載らない形で残る）。
  - **Q3（VM で課金と戻しの点をどう表すか）= A**: 新しい opcode で表し、`return` と例外の unwind は `CallFrame`・`TryHandler` が入口の時点で持つ深さまで戻す。理由: どちらもマニフェストに反せず優先順位の表でも差が付かないので、spec の既存の決定との一貫性・変更の小ささ・検証のしやすさで比べた。(1) VM は fuel の課金点をすでに opcode（`OpCode::Charge(ChargeKind)`）で表し、verifier が種別を検査している。heap の課金と戻しも「課金点は命令の列にある」同じ形になる。(2) 課金と戻しは入口と出口が対になる状態の変更で、verifier が釣り合いを静的に検査できる（FIH-AT-05、原則 9）。(3) §5.1 の bytecode chunk の式は opcode の数をすでに含むので、表を変えず `HEAP_ACCOUNTING_REVISION` は 2 のままで済む。chunk の課金の増加は code artifact の数値で engine 固有でよく（§15.5、§5.3 の A-1）、matrix は同じ code の基準との差を取るので打ち消される（vm-parity-diff-a の決定記録 Q3=A）。採らなかった案: B（side table）は、マニフェストには反しないが、side table は chunk の課金に含める形になっている（audit-vm-slice-fuel-a の「chunk の heap の課金の再設計」、kamonabe の決定（issue #565 は B））。新しい side table も同じ扱いなら §5.1 の表の改訂と版の引き上げ（2 → 3）が要り、A より spec の変更が大きい。含めなければ #565 と同じ疑いが出る。加えて `break`・`continue`・unwind で何段戻すかを表に持ち、実行ループが ip ごとに引く分岐が増える（原則 8）。PR #562 の Q3=A が side table を選んだ理由（yield 可能点は状態を変えない判定の位置で、`code.len()` を動かさない）は、状態を変える課金と戻しには当てはまらない。

- **決定記録（判断役が選択（issue #599）。Q1=A）**: 実装役が実装中に止まって出した判断の候補（needs-design issue #599。上の「実装中に分かった事実」）。
  - **Q1（REPL・context の置き場所に残る、tree の rollback journal entry（block の中の binding ごとに 48）の peak の差をどう扱うか）= A**: このスライスで VM も、REPL・context の submission の間、block の中の binding を課金するときに tree と同じ鍵（tree の scope の番号、名前）で 1 回だけ rollback journal entry（48）を課金し、submission の終わりまで持つ（上の実装範囲の「block の中の binding の rollback journal entry」）。理由: (1) execution-control §5.1 の表は rollback journal entry（48 + 旧 value の payload）を engine ごとに分けていない（分けるのは function instance と code artifact だけ）。tree は `Env::set` → `journal_scope_entry`（`src/env.rs`）で `(scope, 名前)` ごとに 1 回 48 を課金して commit / rollback まで持ち、VM の `checkpoint_stack_slot`・`checkpoint_cell`（`src/vm.rs`）は入力の開始時点にあった slot と cell しか記録しない。差は peak に出て `max_live_heap_bytes` の判定に乗るので、同じ入力が backend で `BudgetExceeded(HeapBytes)` と完了に分かれうる（[マニフェスト](manifesto.md) 原則 5、優先順位の表「一貫した意味論」「制御可能な最悪時負荷」）。(2) 上の決定記録 Q1=A（tree を規範とし、VM が tree と同じ点・量・寿命で課金する。§2.1）の延長で、FIH-AT-01（48 ケースの一致）と「変えないもの」（tree の heap）を書き換えずに満たす。VM が実際には持たない entry の分を数えることになるが、論理サイズを多めに数える向きでホストの予算を緩めない（原則 1・3。上の Q1=A と同じ理由）。(3) 既存の VM の journal の entry の token の列（`entry_tokens`）に載せるので仕組みは増えず、`KNOWN_DIFFS` は項目を足さずに KD-2・KD-3 が消える（原則 8・9）。関数の引数・関数の本体の直下の binding の journal entry は、binding の課金そのものと一緒に `vm-parity-binding-slot-heap` の範囲のまま（上の Q2=A）で、この決定はそれを広げない。実装役が 90 分に収まらない、または tree の鍵を VM で再現できない場合があると分かったら、止まって候補を出す。採らなかった案: B（REPL・context の 16 ケースを新しい既知の差分の項目として残し、`vm-parity-binding-slot-heap` へ送る）は、マニフェストには反しない（差は一覧に残る）が、FIH-AT-01 を 32 ケースへ弱め、既知の差分一覧に新しい項目を足すことになる（一覧は差を減らすためのもの。D-155）。原因と量が分かっていて block の中の binding の課金と同じ点で直せる backend の差を未設計の todo へ送る理由が「触る経路をまとめる」だけで、優先順位の表の「一貫した意味論」で A に劣る。C（tree の `Env` の journal を、submission の終わりに残らない block の scope の binding では取らないようにして VM に揃える）はマニフェストに反しうる（規範 backend である tree の heap の課金を VM に合わせて減らす向きで、上の Q1 が B を外したのと同じく原則 3 に触れうる。block の scope の journal entry が rollback に本当に要らないかは issue #599 の材料では確かめられておらず、本小節の「変えないもの: tree の観測挙動（heap を含む）」と §2.1 にも反する）。

- **決定記録（判断役が選択（issue #603）。Q1=A・Q2=A）**: 実装役が実装中に止まって出した判断の候補（needs-design issue #603。上の「実装中に分かった事実（needs-design issue #603）」）。
  - **Q1（VND-AT-05 の VM の期待値が tree から離れる向きに変わる（live +64・peak +72）のを、このスライスでどう扱うか）= A**: `tests/value_nesting_depth_limit.rs` の `VM_EXPECTED` を `(3996, 25572, 25580)` に更新し、理由を test の注記と PR 本文に書く。注記と PR 本文には、+64（足した opcode 4 命令の bytecode chunk の課金。code artifact）と +8（トップレベルの binding の cell を tree だけが課金する差）の内訳と、script 全体を `if true` で囲むと tree と VM の `peak − live` が一致した確かめ（コミットしていない一時的な test であること）を書き、残る差の延期先 `vm-parity-binding-slot-heap` を名指しする。理由: (1) +64 は上の「§5.1 の表と版」が「足す opcode の分だけ増える」と予告した code artifact の分で、§15.5 と execution-control §5.3 の A-1 は code artifact の heap の数値を engine 固有とする。この定数は F-2b（+96）・F-2c（+1440）・audit-vm-slice-fuel-a（+432）でも同じ理由で tree から離れる向きに更新して注記してきた（`tests/value_nesting_depth_limit.rs` の既存の注記）。(2) +8 は、VM が最後の `while` の反復で tree と同じ continuation frame を持つようになった結果で、tree で peak = live になるのはトップレベルの binding の cell（32 × 8）を tree だけが課金するためである。これは上の決定記録 Q2=A（PR #596）で `vm-parity-binding-slot-heap` へ送り、done PR で逸脱一覧に延期として書くと決めてある差である。(3) 実行時の課金が tree と一致することの再現可能な検証は、基準との差で code artifact を打ち消す `tests/vm_parity.rs` の matrix と専用の case 群（FIH-AT-01〜04）が受け持つので、A でも [マニフェスト](manifesto.md) 原則 5・9 の裏付けは test に残る（優先順位の表「一貫した意味論」「再現可能な検証」）。上の「変えないもの」の「縮まないなら止まって判断の候補を出す」の手続きは issue #603 で踏まれており、A はその趣旨（離れる理由を説明できない変化を入れない）に合う。採らなかった案: B（VND-AT-05 の比較を、code artifact を除いた実行時の課金の比較（script を `if true` で囲んだ形を足し、tree と VM の `peak − live` の一致を確かめる）に書き換えたうえで期待値を更新する）は、マニフェストには反しないが、既存の test の形を変えて受入基準の外へ範囲を広げる。切り分けの検証は FIH-AT-01〜04 の matrix（置き場所 `top` を含む）と重なり、足す検証の分だけ変更が大きくなる（原則 8、上の「変えないもの」）。C（`vm-parity-binding-slot-heap` が done になるまでこのスライスを止め、`depends_on` を入れ替える）は、マニフェストには反しないが、`vm-parity-binding-slot-heap` の `depends_on` はこのスライスで（上の Q2=A）、順を入れ替えると決定記録と食い違い、KD-2・KD-3（heap の上限の近くで tree と VM の結果が分かれうる差。原則 5）の解消が遅れる。+64 は code artifact なので、待っても live の差がこの test で縮む向きだけになるわけではない。
  - **Q2（crate 内の `vm::avsf_side_table_tests::avsf_at_05_adopt_charges_side_table_by_formula` の「yield の飛び元の数が入れ子の段数の 2 乗以上で増える」assertion が成り立たなくなるのをどう扱うか）= A**: assertion を今の lowering で成り立つ値（飛び元の数 = d − 1）に書き換えて理由を注記し、課金が audit-vm-slice-fuel-a の Q1 の式と一致することと、段数 d について単調に増えることの検査はそのまま残す。理由: audit-vm-slice-fuel-a の小節の AVSF-AT-05 の (2) が求めているのは「adopt の直後の live heap が要素と飛び元の数から Q1 の式で計算した値と一致し、d について単調に増える」ことで、「2 乗以上で増える」は受入基準ではなく、その時点の lowering での入力の形を確かめる test 内の assertion だった。飛び元が減ったのは、このスライスの実装範囲（else の無い `if` の偽の経路で空の `else` の frame を課金して戻す。上の Q3=A の opcode）の帰結である。side table の最悪時の大きさの守り（原則 3、[脅威モデル](threat-model.md) の TM-006）は、数に比例する課金の式（AVSF-AT-05 の (2)）と compile の途中の上限（同 (3)。`avsf_at_05_compile_stops_at_side_table_limit` は変わらず緑）が担い、どちらも飛び元の増え方の次数に依らない。audit-vm-slice-fuel-a の小節（過去のスライスの記録）は書き換えない。採らなかった案: B（新しい lowering でも飛び元が 2 乗で増える別の source を探して test の入力を差し替える）は、マニフェストには反しないが、今の構文で 2 乗になる形があるかは未確認で、探索は受入基準の外の作業になり 90 分の枠を使う。形が見つかっても守りは式と上限のままで、検証が増えるわけではない（原則 8・9）。

- **決定記録（判断役が選択（PR #607）。Q1=A）**: 実装 PR #607 のレビュー（`86f2991`）の指摘「選択肢あり 1」を Q1 として判断役が選んだ。
  - **事実**: 同じ block の中で同じ名前を再宣言（`let`・block の中の `fn`）すると、tree の `Env::set`（`src/env.rs`）は新しい cell を課金し（journal を張っていれば鍵ごとに 1 回 entry も課金し）、その後に同じ scope の古い cell を `insert` で置き換え、捕捉されていなければ古い 32 をその場で戻す。`86f2991` の VM は再宣言ごとに新しい slot に `HeapBinding` を出し（`src/compiler.rs` の `declare_local`）、古い binding の 32 を frame を閉じるまで持っていたので、基準との差の peak が VM で 32 ×（再宣言の数）大きかった（例: `let a` を 3 回で tree 64・VM 96。live は終わると一致）。matrix と `scope_cases` に再宣言の形が無く、gate は通っていた。
  - **Q1（再宣言の差をどう扱うか）= A**: このスライスで直す。VM の `HeapBinding`（catch の変数を含む）は、新しい binding の 32 と journal entry を課金した後に、最も内側の frame（同じ call frame のもの）にまだ cell へ昇格していない同じ名前の binding があれば、その 32 を戻して置き換える（tree と同じ順なので peak も一致する。journal entry は同じ鍵なので 2 回目は課金しない点も tree と同じ）。cell へ昇格済みの binding は課金が cell へ移っていて触れず、別の call frame の frame にも触れない。`for` のループ変数と catch の変数を本体で再宣言する形も、tree ではループ変数・catch の変数と本体の `let` が同じ scope に入るので、同じ規則で一致する。`tests/vm_parity.rs` の `scope_cases` に再宣言の case（`let` 3 回、再宣言の後に List を作る、`while` の本体、ループ変数・catch の変数の再宣言、捕捉で cell に昇格した後の再宣言、関数の中の block）を、`repl_cases` に REPL の入力の block の中の再宣言を足した。理由: 本小節の「割り方」と実装範囲は block の中の `let` の課金を「tree と同じ点・量・寿命」にすると定め、FIH-AT-02 は heap の差を含む全軸の一致を求める（§2.1、[マニフェスト](manifesto.md) 原則 5、優先順位の表「一貫した意味論」「再現可能な検証」）。再宣言は block の中の `let` で、`vm-parity-binding-slot-heap` へ送った範囲には当たらない。触るのは `HeapScope.bindings` に名前を持たせることと `HeapBinding` の実行だけで、opcode・公開 API・新しい仕組みを足さない（原則 8）。VM が古い分を戻すのは新しい分を課金した後なので、peak は tree を下回らない（原則 1・3）。採らなかった案: B（新しい既知の差分 KD-N として一覧と逸脱一覧に載せ、fix のスライスへ送る）は、マニフェストには反しないが、このスライスの受入基準（FIH-AT-02 の全軸一致）の中の差を満たさないまま done にし、0 件になった既知の差分一覧を 1 件に戻す。原因も直し方も分かっていて、延期の理由（寿命が scope の外に及ぶ・触る経路が別）も当たらない。block の中の `fn` の再宣言と `if on` の中で作る closure では function instance の大きさ（§5.1 の engine 固有の値）が混ざるので、その比べ方はこのスライスの範囲外。

- **決定記録（判断役が選択（PR #607）。CI の件、Q1=B）**: `f0d7fe1` の CI の Coverage で、重いループの CLI の test（`tests/integration.rs` の `cli_default_budget_is_finite_in_both_engines`・`f1_fuel_limit_is_not_catchable_in_both_engines`）の VM の側が 30 秒の上限を超えた件。実装役が callgrind（debug build、VM で `while i < 300000`）で数えると、命令数は main `c1aeb62` 14,426,205,431、`86f2991` 15,828,697,732、`f0d7fe1` 15,833,200,315 だった（このスライスで +9.7%）。増えた分は、反復ごとに足した `HeapFrameEnter`・`HeapFrameExit` の dispatch と heap の課金・戻しに加え、`BudgetChargeAccumulator` に `HeapBytes` のグループが増え、毎回の fuel の `note_charge` で走る `position` の線形探索が 1.03G から 1.32G に伸びた分である。
  - **Q1（余裕の減りをどう扱うか）= B**: このスライスで `BudgetChargeAccumulator`（`src/audit.rs`）の `(resource, reason)` の引き方を、`(resource, reason)` の番号で引く索引に替えて速くする。集約の結果・`charge_count`・256 charge の切り出し・`finalized_event_bytes`・event の順は変えない（`groups` の並びが変わるときに索引を作り直す）。**このため、このスライスの触る範囲は VM の block の scope の heap の会計から audit の accumulator（tree と共有）に広がった**（手順書 §6.7 のとおりフェーズのスライスには §14.1 の仕組みの数の上限を当てない）。理由: 原因はこのスライスが VM の `release_heap` から `HeapBytes` のグループを足したことにあり、`failure` の CI を再実行で通すのは手順書 §6.1 の 6・§6.4 と食い違う。上限を緩める案（D）は原則 9 に反しうる。opcode を減らす案（C）は Q3=A を変える。採らなかった案: A（再実行して別スライスへ送る）、C、D。
- **決定記録（判断役が選択（PR #607）。CI の件の 2 回目、Q1=A）**: 上の Q1=B（accumulator の索引）の後も、VM の重いループの命令数は main より多い。`2667301` の CI がすべて success（Coverage を含む）だったので、残りを Q3=A（PR #596）で選んだ課金の点の帰結として記録して進める。
  - **計測**（callgrind、debug build、`tsumugi --vm` で `let i = 0 / while i < 300000 / i = i + 1 / end`、PROGRAM TOTALS）:

    | commit | 命令数 | main 比 |
    |---|---|---|
    | main `c1aeb62` | 14,426,205,431 | — |
    | `86f2991` | 15,828,697,732 | +9.7% |
    | `f0d7fe1` | 15,833,200,315 | +9.8% |
    | `2667301`（accumulator の索引と、`HeapBinding` の再宣言の静的な解決の後） | 15,073,702,243 | +4.5% |

  - **内訳**: accumulator の `position` は 1.32G から 0.18G に減った。残りの +4.5% は、`while`・`for` の反復ごとに足した `HeapFrameEnter`・`HeapFrameExit` の 2 命令の dispatch（命令ごとの共通処理。debug で 1 命令あたり約 1,100 命令）と、その中の heap の課金・戻し（`charge_heap`・`release_heap`・`note_release`）の分である。
  - **未解決事項**: VM の 1 反復あたりのコストは **main の水準には戻っていない**（debug の命令数で main 比 +4.5%）。CI の Coverage の重いループの CLI の test（`tests/support/cli_fixture.rs` の 30 秒の上限）の余裕は、`86f2991`（+9.7%、緑）より大きいが、main より小さい。下げるには、VM の命令ごとの共通処理を軽くする（判断の候補の B）か、反復の境界の 2 命令をまとめる opcode にする（C。Q3=A の形と verifier V11、yield 可能点の扱いを変える）かが要り、どちらもこのスライスの範囲外である。上限を緩めて通すことはしない。
- **決定記録（判断役が選択（PR #607）。再レビューの Q1=A）**: `f0d7fe1` の `HeapBinding` は、再宣言でない宣言でも最も内側の frame の binding を名前で線形に探していたので、1 命令の重さが frame の binding の数に比例した（1 つの block に `let` 3000 個を 20,000,000 fuel まで回すと、debug build で VM 110.8 秒。`86f2991` は 12.8 秒。再レビューの計測）。
  - **Q1 = A**: 同じ heap の frame の中の同じ名前の前の宣言を compiler が静的に見つけ、そのときだけ `HeapBinding` の 3 つ目の operand に前の宣言の slot を持たせる（`HeapBinding(name, slot, Option<slot>)`。verifier は前の slot が新しい slot より前であることを検査する）。VM は binding の課金が残っているかを stack の位置ごとの印で O(1) で引き、名前の探索をしない（cell への昇格の `take_heap_binding` も同じ印で O(1)）。compiler の探索の範囲は開いている heap の frame ごとの `locals` の始まりからで、`for` のループ変数（外側の隠しローカルの scope にある）は反復の frame の範囲に含め、catch の変数は catch の frame の範囲に入る。閉じた内側の scope の local は `locals` から外れているので対象にならない。課金の点・量・順（新しい 32 と journal entry の後に古い 32 を戻す）は上の再宣言の Q1=A のまま。`scope/redeclare_after_inner_block`（内側の block で同じ名前を宣言した後の外側の再宣言）と `scope/redeclare_per_iteration`（`while` の反復ごとの frame）を足して、範囲が tree の scope と一致することを確かめた。理由: 原則 1・3（1 命令の重さを入力の大きさに依らない定数にする。TM-005）、原則 5、Q3=A（課金の点を compiler が opcode として出し verifier が検査する）の延長。採らなかった案: B（VM の frame に名前の索引を持つ）、C（今の形で入れて逸脱として記録する）。

#### vm-parity-repl-error-fuel 実装スライス（VM の REPL の入力の rollback で committed fuel を戻さず、既知の差分一覧の KD-4 を消す）

> 状態: **未実装**（設計のみ）。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。週次計画 #587 の P-1 から PM が切ったスライス（[開発ループ手順書](loop-runbook.md) §10.1 の空振りの拾い）で、`tests/vm_parity.rs` の `KNOWN_DIFFS` の KD-4（`Axis::Fuel`、`repl/*`）を消す。§6.7 のフェーズのスライスで、§14.1 の上限は当てず 1 回の実装（§14.3 の 90 分、実装役は Opus）に収める。

設計時点（main `5d465e5`）の事実（設計役がこの PR の作業で一時的に test と `src/vm.rs` を書き換えて流し、元に戻した。コミットしていない）:

- KD-4 の項目を外して `vpd_at_03_repl_continuation_matches_known_diffs` を流すと、差は `Axis::Fuel` の 3 件だけである（入力の番号は 0 始まり）。`repl/rollback_after_error` の入力 1（`1 / 0` で終わる入力）は tree 50・VM 0、`repl/closure_from_previous_input` の入力 2（前の入力の closure を呼んだ後の `1 / 0`）は tree 79・VM 0、`repl/compile_error_then_continue` の入力 1（`a = 2` の後のループの外の `break`）は tree 4・VM 0。ほかの軸（値・error・出力・budget の各カウンタ・heap）と、error で終わらない入力の fuel は一致する。
- 原因は 1 か所である。`Vm::rollback_repl_chunk`（`src/vm.rs`）は、`repl_rollback_keeps_fuel` が false のとき committed fuel を入力の開始時点（`ReplRunCheckpoint.steps`。`begin_repl_submission` の直後なので 0）へ `BudgetLedger::restore_fuel` で戻す。tree の REPL（`Evaluator::run_repl_submission`）は rollback しても消費した fuel を usage に残す。`repl_rollback_keeps_fuel` を true にするのは埋め込み API の `Engine::run` の VM 経路（`src/embedding.rs` の `VmContextState::new`、vm-engine-run-route の VRR-AT-03）だけで、CLI の VM REPL（`src/main.rs` の `run_repl_vm`）と `Vm::new_repl_with_budget` をそのまま使う経路（`tests/vm_parity.rs` の `Mode::Repl`）は false のままである。
- KD-4 の説明の「compile error は実行しない」は今は当たらない。ループの外の `break` は fix-vm-loop-control-outside-loop で VM でも到達時の runtime error になり、VM は `a = 2` を実行してから rollback で fuel を 0 へ戻している。`print(undefined_name)` などの compile 時に止まる入力は tree・VM で fuel が一致している（差に出ていない）。
- 試作: `rollback_repl_chunk` の `restore_fuel` を外すと、KD-4 を外した `tests/vm_parity.rs` の 24 の test がすべて緑だった。`cargo test --no-fail-fast` の結果は下の「試作の全体の test」に書く。
- [実行制御仕様](execution-control.md) §10 の rollback の対象は language-state（binding・List/Dict の mutation・captured cell・function 定義・loaded module marker）で、`BudgetUsage` は入らない。本書 §2.1 は tree を規範 backend とする。`exit()`（`ProcessExit`）の入力は vm-engine-run-route の Q3=A ですでに commit し、fuel を残している。

試作の全体の test: 上の試作（`restore_fuel` を外し、KD-4 の項目を外した状態）で `cargo test --no-fail-fast` を流すと、失敗は 0 件だった（crate 内の test・`tests/` のすべての test binary。VM の REPL の rollback で fuel が戻ることを期待値に持つ test は main に無い）。

割り方: 分けない（1 本）。触るのは VM の REPL の入力の rollback の 1 か所と、その選択の flag の撤去だけで、差の原因と直した後の一致を試作で確かめてある。test の追加（REPL の error の入力の形を広げる case）を含めても 90 分に十分収まる。

- **実装範囲**:
  - **rollback で fuel を戻さない（VM）**: `Vm::rollback_repl_chunk` は、どの呼び出し元（入力の未捕捉 error、`abort_suspended_repl_chunk` の監査の失敗による中断の畳み。後者を呼ぶのは `src/embedding.rs` の監査付きの VM 経路だけで、今もすでに残す側）でも committed fuel を戻さない。frame・stack・global・try handler・cell の巻き戻しは今のまま。tree と同じく、rollback した入力でも消費した fuel が `budget_usage()` に残る。
  - **flag の撤去**: `Vm` の `repl_rollback_keeps_fuel` の field と `set_repl_rollback_keeps_fuel`、`src/embedding.rs` の `VmContextState::new` の呼び出しを消す（どの経路も常に「残す」になるので選ぶ値が無い）。flag を残して CLI でだけ true にする形は採らない（`tests/vm_parity.rs` の `Mode::Repl` と、`Vm::new_repl_with_budget` を直接使う埋め込み側が KD-4 の挙動のまま残るため）。
  - **chunk の課金の超過の腕**: `run_repl_chunk_resumable` の `charge_chunk_tree` の失敗の腕は 1 命令も実行していないので、`restore_fuel` で戻しても残しても committed fuel は同じ値になる。消すか残すかは実装役が選んでよい（観測は変わらない）。`ReplRunCheckpoint.steps` が使われなくなれば消す。
  - **doc comment**: `src/vm.rs` の KD-4 に触れている doc comment を、tree と同じく消費した fuel を残す旨に直す。
  - **`tests/vm_parity.rs`**: `KNOWN_DIFFS` から KD-4 を消す。REPL 継続の case（`repl_cases`）に、error で終わる入力の形を足す: (1) `while` で数十回回した後の未捕捉の `1 / 0`、(2) ループの中から関数を呼び、その関数の中の未捕捉の error、(3) `try`/`catch` で 1 回捕まえた後の未捕捉の error、(4) builtin の引数の型 error（例: `len(1)`）、(5) 前の入力の List を `for` で回している本体の中の error。どの case も error の入力の次に、前の入力の binding を読む入力と fuel を消費する入力を続ける（rollback と次の入力の fuel の数え直しを同時に見る）。どれも `KNOWN_DIFFS` に項目を足さずに全軸で一致する。`repl/compile_error_then_continue` の case のコメント（「compile 時に見つかる error」）は、ループの外の `break` が到達時の runtime error であることに合わせて直してよい。
- **範囲外**:
  - tree の REPL・`ExecutionContext` の rollback（tree は規範で変えない）。
  - fuel 以外の budget のカウンタ・heap の rollback 時の扱い（今の差分テストで差が出ていない）。
  - KD-2・KD-3（`vm-parity-for-iter-peak-heap`）、binding の slot の heap（`vm-parity-binding-slot-heap`）。
  - CLI の REPL の表示（CLI は入力ごとの usage を表示しない）。
- **変えないもの**: tree の観測挙動。VM の値・error・出力・heap・fuel 以外の budget のカウンタと、rollback した後の language-state（次の入力で見える binding・List/Dict・cell）。CLI の VM REPL の stdout・stderr・終了コード（usage を表示しないので変わらない）。埋め込み API の `Engine::run` の VM 経路（すでに残す側）。`tests/` の既存の期待値と golden fixture（`tests/vm_parity.rs` の KD-4 の削除と case の追加を除く）。VM の REPL の rollback で fuel が戻ることを期待値に持つ既存の test があれば、実装役は test 名・変えた期待値・理由（tree と同じ値になること）を PR 本文に一覧にする。
- **受入基準**（確かめ方はどれも `tests/vm_parity.rs` の REPL 継続の case、または crate 内の `#[cfg(test)]` の test）:
  - **RFE-AT-01（KD-4 の解消）**: `KNOWN_DIFFS` に KD-4 が無く、`vpd_at_03_repl_continuation_matches_known_diffs` が緑（上の 3 つの入力の committed fuel が tree と一致する）。
  - **RFE-AT-02（error の入力の形を広げる）**: 上の「`tests/vm_parity.rs`」で足した (1)〜(5) の case が、全軸で tree と一致する。設計時点の main ではこれらの error の入力の fuel が一致しないことを、PR 本文に変更前の実行結果として貼る（一致しない入力で一致を確かめるため）。
  - **RFE-AT-03（どの経路でも残す）**: crate 内の test で、`Vm::new_repl_with_budget` をそのまま使う経路（CLI の VM REPL と同じ組み立て）と `Engine::run` の VM 経路の両方で、runtime error で終わった入力の後の `budget_usage()` の committed fuel が 0 でなく tree と同じ値で、次の入力で前の入力の binding が rollback された値で見える。`abort_suspended_repl_chunk` で畳んだ実行も、flag の撤去の後に committed fuel を戻さない（audit-vm-triple-c の監査の失敗の test と同じ組み立てで、畳む前後の committed fuel が同じ）。`repl_rollback_keeps_fuel` と `set_repl_rollback_keeps_fuel` が `src/` に無い。
  - **RFE-AT-04（非破壊）**: 上の「変えないもの」のとおり、既存の期待値（KD-4 の削除・case の追加と、PR 本文に一覧にした期待値を除く）と golden fixture を変えずに `cargo test` が緑。`tests/vm_parity.rs` の `cli/` の case（CLI の VM の stdout・stderr・終了コード）も一覧に項目を足さずに緑。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B1〜B6 のどの境界も動かさない（VM の内部の fuel の会計の rollback だけで、capability・host function・audit sink の口と OS の境界は変えない）。触る脅威は TM-005（CPU の占有。error で終わった入力の消費を usage から消さず、host が見る消費量を実際の実行量に合わせる向きで、RFE-AT-01〜03 で確かめる）と TM-017（backend 差。同じ入力の列の usage が backend で変わらない向きで、RFE-AT-01・02 を `tests/vm_parity.rs` の gate に載せる）。B5 の audit sink の経路（`abort_suspended_repl_chunk` を呼ぶ監査付きの VM 経路）は今もすでに fuel を残す側で、観測は変わらない。既存の監査の test が緑であることで確かめる（RFE-AT-04）。
- **想定の変更規模**: `src/` 約 15〜40 行（`rollback_repl_chunk` の 3 行、flag の field・初期化 2 か所・setter・`src/embedding.rs` の呼び出しの削除 10〜20、doc comment 5〜15）。test は約 80〜160 行（`tests/vm_parity.rs` の case 50〜100、crate 内の RFE-AT-03 の test 30〜60）。触る仕組みは VM の REPL の入力の rollback 1 つ、受入基準は 4 項目。§6.7 のとおり §14.1 の上限は当てない。90 分に収まる根拠: 原因が 1 か所で、試作で KD-4 が消えることを確かめてある。
- **done PR で行う逸脱一覧の更新**: 冒頭の未実装範囲の「VM 適合 gate のうち audit 以外の残り」の行の既知の差分一覧の項目から KD-4 を消す（`vm-parity-for-iter-peak-heap` が先に done になっていれば、残りの項目が無いことに合わせて書き直す）。
- **ほかのスライスとの関係**: `vm-parity-for-iter-peak-heap`（ready）は `rollback_repl_chunk` で開いている frame の heap の課金を戻す経路を足す。同じ関数に触るので、後に入る方が先の方の形に合わせる（fuel を戻さないことと heap の課金を戻すことは独立で、どちらの順でも衝突しない）。

判断の候補: なし。目標は本書 §2.1（tree が規範 backend）と execution-control §10（rollback の対象は language-state で、usage は入らない）で決まっており、埋め込み API の VM 経路は vm-engine-run-route（VRR-AT-03）ですでに同じ挙動である。flag の撤去は内部の実装の形（`pub(crate)`）で、公開の型は変えない（`Vm::run_repl_chunk` の後の `budget_usage()` の値は tree に揃う向きに変わる）。

#### vm-parity-binding-slot-heap 実装スライス（VM も関数の引数・self-binding・関数の本体の直下・トップレベル・REPL と context に残る binding の cell を tree と同じ点・量・寿命で heap に課金する）

> 状態: **未実装**（設計のみ）。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。vm-parity-for-iter-peak-heap の決定記録 Q2=A（PR #596）で足したスライスで、冒頭の逸脱一覧の「VM は、関数の引数・関数の本体の直下の `let`・トップレベルの binding・REPL と `ExecutionContext` に残る binding の cell … を heap に課金しない」の行を減らす。§6.7 のフェーズのスライスで、§14.1 の上限は当てず 1 回の実装（§14.3 の 90 分、実装役は Opus）に収める。

設計時点（main `9469a8c`）の事実（設計役がこの PR の作業で一時的に `tests/vm_parity.rs` に観測用の test を足して流し、元に戻した。コミットしていない）:

- 既知の差分一覧（`KNOWN_DIFFS`）は 0 件で、このスライスの差は gate に出ていない。matrix・`scope_cases` は同じ code の基準との差を取り、これらの binding は基準の側にもあって打ち消し合うためである（`scope_cases` の注記も、関数の定義を `if on` の外に置いてこの差を外している）。
- 観測（`Mode::Single` は 1 回の実行の後、`Mode::Repl`・`Mode::Context(Plain)` は入力ごと。`peak − live` は終わった時点の値で、code artifact の課金は実行の前に入って終わるまで残るので、engine 固有の code artifact の数値が打ち消される）:

  | source | tree の `peak − live` | VM の `peak − live` | 差の内訳（tree だけが持つもの） |
  |---|---|---|---|
  | `if true`（List を作る）の後にトップレベルの `let` 3 つ | 568 | 664 | トップレベルの cell 32 × 3（tree は終わった時点の live に入る） |
  | `fn g(p) return p end` と `print(g(1))` | 64 | 0 | self-binding `g` と引数 `p` の cell 32 × 2 |
  | `fn g()` の本体の直下で List を作る | 600 | 536 | self-binding と本体の直下の `let` の cell 32 × 2 |
  | `fn g(p)` の本体の直下で `let q`・List | 664 | 536 | self-binding・`p`・`q`・List の binding の cell 32 × 4 |
  | `let g = fn(p) …`（lambda）の呼び出し | 600 | 536 | 引数と本体の直下の `let`（lambda は self-binding を作らない） |
  | 5 段の再帰（引数 `n`・本体の直下の `let m`） | 640 | 96 | 段ごとの self-binding・`n`・`m` |
  | `map(xs, cb)`（`cb(v)` の本体の直下で List） | 632 | 536 | callback の self-binding・`v`・本体の直下の `let` |
  | REPL の入力 `let a = 1` / `let b = 2` | 96 | 0 | 鍵 `(0, a)`・`(0, b)` の rollback journal entry 48 × 2（commit で戻る） |
  | REPL で前の入力の `fn g(p) let q = p return q end` を呼ぶ | 240 | 0 | 呼び出しの self-binding・`p`・`q` の journal entry 48 × 3 と cell 32 × 3 |
  | `Engine::run` の context の入力 `let a = 1` / `let b = 2` | 96 | 0 | REPL と同じ |

- 原因（tree、`src/env.rs`・`src/eval.rs`）:
  1. **トップレベルの binding**: `Env::set` が global の scope（`scopes[0]`）に cell を作って 32 を課金する（`let`・トップレベルの `fn` の定義）。cell は `Evaluator` が残るあいだ（REPL・context では入力をまたいで）残り、実行の後の `budget_usage()` の live に入る。
  2. **関数の呼び出し**: 呼び出しの入口（`bind_user_call`、`src/eval.rs`）で `push_call_frame` の後に、捕捉した名前を `set_shared` で束縛し（cell は作らず、journal を張っていれば鍵ごとに entry 48 だけ）、名前付きの関数（`<lambda>` でないもの）は self-binding を `Env::set`（32）し、引数を順に `Env::set`（32 ずつ。self-binding と同じ名前の引数は self-binding の cell を置き換える）する。本体の直下の `let` も `Env::set`（32）。`pop_call_frame` で scope を畳むと、捕捉されていない cell は drop で戻る。課金の超過は call frame を畳んでから呼び出しの line で `BudgetExceeded(HeapBytes)` にする。
  3. **同じ scope の再宣言**: `Env::set` は新しい cell を課金した後に古い cell を置き換える。journal が無ければ古い cell（捕捉されていなければ）はその場で戻り、journal があれば undo log が古い cell を持つので commit で戻り、rollback では古い cell が戻って新しい cell が戻る。
  4. **REPL・context の rollback journal entry**: 1〜3 の `Env::set`・`set_shared` は、journal を張っている間、鍵 `(scope の番号, 名前)` ごとに 1 回 48 を課金して submission の終わりまで持つ（vm-parity-for-iter-peak-heap の小節の「実装中に分かった事実（needs-design issue #599）」）。`set_shared` の名前は、関数の定義の時点で見えていた名前のうち本体が参照するもの（`capture_referenced(referenced_names(body))`。トップレベルで定義した関数ではトップレベルの binding を含む）である。
- VM（`src/compiler.rs`・`src/vm.rs`）: `declare_local` は `heap_frames > 0`（block の frame の中）のときだけ `HeapBinding` を出す。トップレベルの binding は stack slot と `RegisterGlobal`（`globals` の名前 → slot）で、課金しない。`Call` は引数を stack slot に置くだけで、self-binding の slot も引数の slot も課金しない。VM はトップレベルの binding を名前（`globals`）で引くので、トップレベルで定義した関数の upvalue にトップレベルの binding は入らず、tree の `set_shared` の名前の集合を VM は持っていない。
- 差は peak に出て `max_live_heap_bytes` の判定に乗り、トップレベルの cell は live にも残るので、同じ script が heap の上限の近くで tree では `BudgetExceeded(HeapBytes)`、VM では完了しうる（[マニフェスト](manifesto.md) 原則 5）。

割り方: 判断の候補 Q1 の推奨案 A で書いた（判断役が Q1=A・Q2=A・Q3=A を選んだ（PR #608）。下の決定記録）。このスライスは、上の 1〜3 の **cell（§5.1 の Value slot / captured cell 32）** を VM で tree と同じ点・量・寿命にする（REPL・context の commit / rollback での寿命を含む）。4 の **rollback journal entry（48）** のうちこのスライスの binding（トップレベル・self-binding・引数・本体の直下）と、呼び出しの入口の `set_shared` の名前の entry は、新しい todo のスライス `vm-parity-binding-journal-heap`（Q1=A により、この PR で `slices.toml` に足した。depends_on はこのスライス）へ送る。理由: cell は binding を作る経路（`RegisterGlobal`・`Call`・本体の直下の宣言）だけに閉じるが、`set_shared` の entry は tree が関数の定義の時点で見えていた名前の集合（トップレベルの binding を含む）を VM が新たに持つ必要があり、別の仕組み（closure の生成と呼び出しの入口）を触る。cell だけで 1 回の実装の量（下の「想定の変更規模」）に達する。

実装中に分かった事実（needs-design issue #614。実装役が実装 PR #613 の作業ブランチ `feat/vm-parity-binding-slot-heap`（`c539b23`）で一時的な test を足して流し、元に戻した。コミットしていない）:

- 下の BSH-AT-02 の後半が名指しした組み立て（vm-parity-for-iter-peak-heap の FIH-AT-03 と同じ。`src/embedding.rs` の `slice_side` → `ExecutionContext::new` → `Engine::run`）は、`ExecutionContext` の rollback journal を張った経路で流れる。slice fuel の yield は `audit_slice_fuel` を設定した Engine の run の経路にだけあり、`Vm::run` / `Evaluator::run` を直接呼ぶ経路では起きない。
- この組み立てで強制 yield を起こすと、cell（32）は tree と VM で一致し、tree だけが rollback journal entry（48）を余分に持つ。例: `let h = fn()…` の後の `let a = h()` で、yield の時点の peak が tree は +80、VM は +32。`fn(p)` の呼び出しでは、引数の分の +48 が tree だけに出る。
- この 48 は、下の決定記録 Q1=A（PR #608）が `vm-parity-binding-journal-heap` へ送った範囲（トップレベル・self-binding・引数・本体の直下の binding と、`set_shared` の名前の entry）である。したがってこのスライスの範囲では、名指しされた組み立てで BSH-AT-02 の後半を満たせない（受入基準の文言が範囲の決定と食い違っていた）。BSH-AT-02 の前半（`binding/` の (9)〜(11)）と BSH-AT-01・03・04・05 は PR #613 で満たしている。

実装中に分かった事実（実装 PR #613 の Gemini のレビューへの対応 G3。実装役と判断役が PR #613 の head `c539b23` で原文を確かめた）:

- `BudgetExceeded.phase` は `crate::budget::control_stop_to_error`（`src/budget.rs`）で `TsumugiError` に写すときに落ち、`ExecutionOutcome::BudgetExceeded`（`src/embedding.rs`）にも無い。crate 内に残るのは resource だけ（tree・VM の `take_pending_budget_resource`）で、phase は tree と VM のどちらからも test で取り出せない。
- このスライスの課金点（tree の `Env::set` の cell の作成（`src/env.rs`）、VM の `RegisterGlobal`・`Call` の入口・`HeapBinding` の `charge_heap`（`src/vm.rs`））は、どれも `ExecutionPhase::Run` の定数で課金する。
- PR #613 の BSH-AT-04 の test（`tests/vm_parity.rs` の `bsh_at_04_binding_charge_exceeds_heap_limit`）は、crate 内の `#[cfg(test)]` ではなく integration test で、公開の入口（`Evaluator::with_budget`・`Vm::with_budget`）から error の種類（`ErrorKind::HeapLimit`）・line・終わった後の live の差を tree と VM で比べ、tree の line を固定値とも比べている。

実装中に分かった事実（実装 PR #613 の審査（manifesto-gate `c6d4d22`、`判定: 疑いあり`）と needs-design issue #618。PR #613 は閉じ、このスライスは状態整理の PR #619 で `blocked` にした。PR #613 のブランチ `feat/vm-parity-binding-slot-heap` は消えているが、head `c6d4d22` は `refs/pull/613/head` で取れる）:

- **疑い 1（原則 3・5・9）**: `c6d4d22` の `src/vm.rs` の `rollback_repl_chunk` は、入力の中で cell へ昇格した開始時点のトップレベルの binding の 32 を、stack を畳んで cell の 32 が戻った後に `recharge_promoted_globals` で課金し直す。課金し直しは `BudgetLedger::charge_heap`（`src/budget.rs`）を使い、`charge_heap` は上限の前に cancel と deadline を確かめるので、cancel・deadline で終わった入力の rollback では必ず失敗する。失敗は `.is_ok()` で捨てられ、印（`binding_charged`）も立たないので、その binding の 32 が以後の heap の会計から落ちる。審査役の一時的な test（コミットなし。`Engine::run` で 1 つの context を使い回し、`let a = 1` / `let w = fn() return a end` の後に `print` の中で host が token を cancel する入力 / `let y = a` / `let z = a`、基準は `return 1`）で、3・4 番目の入力の後の `live_heap_bytes` の基準との差は tree が 0・0、VM が −32・−32 だった（deadline は同じ経路と読めるが未実行）。tree は rollback で undo log が持っていた古い cell を戻すだけで課金し直さないので、停止の理由によらず一致する。
- **疑い 2（原則 1、原則 3 にも関わる）**: `c6d4d22` の `charge_call_bindings` は、引数ごとに `(first..slot).rev().find(..)` で同じ名前の前の binding（self-binding と同じ名前の引数、重複した引数の名前）を探すので、1 つの `Call` の中で引数の数の 2 乗に比例する文字列比較が走る。下の実装範囲の「VM の表し方（Q2）」の「名前の探索をしない」と衝突する。`Call(arg_count)` の `arg_count` に上限は無く（`usize`）、main の `Call` の実行は引数の数によらない（frame を積むだけ）。
- レビュー役（`c6d4d22`、`結論: 指摘なし`）が「別の issue の候補」として、トップレベルの名前を `let` で宣言し直したとき、tree は前の cell を drop して値ごと戻す（基準との live の差 −184）が、VM は前の stack slot に値が残り cell の 32 しか戻らない（−32）という差を挙げた（main では未確認。既知の差分一覧にも逸脱一覧にも無い）。
- kamonabe は回答箱 #492 で #618 の進め方 A を選んだ（https://github.com/kamonabe1927/Tsumugi/issues/492#issuecomment-7309517053 ）。`blocked` を解き、#613 のブランチを土台に実装し直す。先に設計 PR で、この小節の受入基準に疑い 1・2 の 2 つを足す（下の BSH-AT-06・07）。レビュー役の再宣言の件は、この反映に含めず、main で確かめてから別に扱う（下の範囲外）。
- この反映の最初の設計 PR #620 は、審査（manifesto-gate `8890edc`、`判定: 疑いあり`）が「守りを弱めていないか」（loop-guard §2・§4.3）を疑いとして閉じた（needs-design issue #622、状態整理の PR #623 で `blocked` のまま理由を更新）。回答の「1 命令の重さを引数の数によらない定数にする」を、判断役が「引数 1 つあたりが定数（`Call` 全体は引数の数に比例）」と読んで `blocked` を解く形になり、読み替えが kamonabe の意図どおりかを審査役が判断できなかったため。kamonabe は回答箱 #492 の要確認 6 に A（引数 1 つあたりが定数でよい）と答えた（https://github.com/kamonabe1927/Tsumugi/issues/492#issuecomment-7329683371 。下の「kamonabe の回答（要確認 6）」）。この小節の実装範囲・受入基準・決定記録（PR #620）は #620 の内容のまま出し直し、設計 PR #626 はその出し直しの PR である。

実装中に分かった事実（needs-design issue #628。実装役が作業ブランチ `feat/vm-parity-binding-slot-heap`（head `df35c8e`。PR #613 の `c6d4d22` に main `277558b` を取り込んだもの）で実装し、一時的な test で測った。測った test はコミットしていない）:

- VM の `Call` と callback の呼び出しの入口が持っているのは `FunctionPrototype` ではなく `Value::VmFn` で、`VmFn` が prototype から写しているのは `name`・`arity`・`params`・`chunk`（`Rc<Chunk>`。`FunctionPrototype::chunk` と同じ関数の本体の chunk）だけである。決定記録（PR #620）の Q2=A の「`FunctionPrototype` に持たせる」には、列を呼び出しの入口まで運ぶ方法が書かれていなかった。
- 字義に最も近い形（`MakeClosure` で `Value::VmFn` に `same_name_params: Vec<(usize, usize)>` を写す）では、`size_of::<Value>()` が 128 → 152 byte（+24）になり（`VmFn` が最も大きい variant のため）、`cargo clippy --all-targets --all-features -- -D warnings` が触っていない `src/eval.rs` の `StmtStep` で `large_enum_variant` になって落ちる（main では通る）。
- `Chunk` には、上限と根拠を書いて課金に含めない side table（`bulk_yield_calls`・`route_conds`。どちらも `pub(crate)`）がすでにある。

- **実装範囲**（判断の候補 Q1・Q2 は推奨案 A で書いた。判断役が Q1=A・Q2=A・Q3=A を選んだ（PR #608）。下の決定記録）:
  - **トップレベルの binding の cell（VM）**: VM は、script のトップレベル・REPL の入力のトップレベル・`ExecutionContext` の入力のトップレベルの binding（`let`・`fn` の定義。compiler が `RegisterGlobal` を出す binding）を宣言の時点で §5.1 の 32 を課金する。課金は `RegisterGlobal` の実行の中で行い（命令の列を変えない）、超過の error（`BudgetExceeded(HeapBytes)` の resource・phase・line）は tree の `Env::set` を呼ぶ文の line と同じにする。課金は、その slot が binding である間（REPL・context では入力をまたいで）持ち、実行の終わり（トップレベルの `Return`）では戻さない（tree は `Evaluator` が残るあいだ cell を持ち、実行の後の `budget_usage()` の live に入る）。
  - **関数の呼び出しの cell（VM）**: VM は、ユーザー関数の呼び出し（`Call`、`map`・`filter`・`each`・`sort` などの callback の呼び出しを含む）の入口で、tree の `bind_user_call` と同じ順に、名前付きの関数なら self-binding の 32、引数ごとに 32 を課金する（prototype の名前と引数の数から決まるので命令の列を変えない）。self-binding と同じ名前の引数は、下の再宣言の規則で self-binding の 32 を戻す。超過のときは tree と同じく、呼び出しを始めずに呼び出しの line で失敗し、それまでに課金した分を戻す。
  - **関数の本体の直下の `let`（VM）**: compiler は関数の本体の直下（`heap_frames == 0` の関数の compiler）の `declare_local` でも、block の中と同じく `HeapBinding`（再宣言の前の slot の operand を含む。vm-parity-for-iter-peak-heap の決定記録（PR #607）の Q1=A）を出す。VM はこれを呼び出しの単位で持ち、関数を抜けるときに戻す。
  - **戻す経路**: 呼び出しの単位の課金（self-binding・引数・本体の直下の `let`）は、`return`・本体の末尾・例外の unwind（関数を抜けるとき）・runtime error と budget の terminal・REPL の error の入力の rollback・`ExecutionContext` の rollback で、cell へ昇格していないものをすべて戻す（tree の `pop_call_frame` で cell が drop されるのと同じ時点）。slice fuel・audit backpressure・pause の yield と resume では持ったまま止まる。
  - **再宣言**: トップレベルと関数の本体の直下で同じ名前を再宣言したとき、VM は tree の `Env::set` と同じく新しい 32 を課金した後に、前の binding の課金（cell へ昇格していなければ）を戻す。REPL・context の journal を張っている間のトップレベルの再宣言は、その名前を submission の中で初めて置き換えるときだけ、submission の開始時点にあった binding（前の入力の binding）の 32 を commit まで持ち、commit で戻す（tree の `Env::journal_scope_entry` は鍵 `(scope の番号, 名前)` ごとに submission で 1 回だけ、その時点の cell を undo log に持つ）。同じ submission の中で作った binding の再宣言は、journal が無いときと同じく前の binding の 32 をその場で戻す（tree の `Env::set` は 2 回目以降の鍵を記録せず、`insert` で置き換えた cell は捕捉されていなければその場で drop される）。rollback では submission の中で作った binding の 32 を戻し、開始時点の binding の課金を残す。
  - **REPL・context の rollback**: rollback した入力で新しく作ったトップレベルの binding の 32 を戻す（tree は binding を消して cell を drop する）。commit した binding の課金は次の入力へ持ち越す。`ExecutionContext` は台帳を持ち越す経路（execution-control §5.2、§14「fix-link-context-baseline-charge 実装スライス」）なので、残った課金はそのまま次の execution の baseline に入り、baseline の走査を足さない。
  - **停止で終わった入力の rollback の会計（kamonabe の回答（回答箱 #492、issue #618 の A））**: REPL・context の入力が cancel・deadline（ほかの budget の terminal、error、監査の abort を含む、rollback するすべての終わり方）で終わったときも、rollback の会計（作った binding の 32 を戻す、置き換えた開始時点の binding に課金を戻す、cell へ昇格した開始時点の binding に 32 を付け直す）は失敗しない形にする。形は kamonabe の回答が挙げた次のどちらかで、実装役が選ぶ: (a) 停止の確認より前に会計を戻す（昇格した開始時点の binding の 32 を、捨てる cell の分を戻さずにそのまま binding へ付け替えるなど、課金し直しそのものを要らなくする）、(b) 失敗しない会計の入口を使う（cancel・deadline を確かめない `src/budget.rs` の crate 内の入口。同じ rollback の中で戻した分だけを付け直す用途に限り、rollback の前の live を超えない）。どちらでも、rollback の経路で課金の結果を `.is_ok()` などで捨てない。tree の観測挙動と `BudgetLedger::charge_heap` の意味（cancel・deadline を先に確かめる。§7-1）は変えない。
  - **cell への昇格**: closure の捕捉で `ensure_local_cell` がトップレベル・引数・本体の直下の slot を cell に昇格させるときは、block の中の binding と同じく宣言の課金を cell の課金へ移し（`take_heap_binding`）、32 を二重に数えない。昇格した cell の寿命は今のまま変えない。
  - **VM の表し方（Q2）**: トップレベルは `RegisterGlobal`、self-binding と引数は `Call`（と callback の呼び出しの入口）の中で課金し、新しい opcode を足さない。本体の直下の `let` だけ既存の `HeapBinding` を出す（vm-parity-for-iter-peak-heap の Q3=A の opcode。chunk の課金は §5.1 の opcode の数のとおり増え、code artifact の数値で engine 固有）。課金が残っているかは、vm-parity-for-iter-peak-heap の stack の位置ごとの印（`binding_charged`）で O(1) で引き、名前の探索をしない（1 命令の重さを入力の大きさに依らない定数にする）。ここでいう「1 命令の重さ」は、引数 1 つあたりの課金と印の処理の重さである。`Call`（と callback の呼び出しの入口）1 命令の課金の処理全体は引数の数に比例し、その分は引数を積む式の fuel で有界である（kamonabe の回答（要確認 6: A）。下の「引数の名前の解決を compile 時に」）。
  - **引数の名前の解決を compile 時に（kamonabe の回答（回答箱 #492、issue #618 の A）。判断役が Q1=A・Q2=A を選んだ（PR #620）。Q1 の読みは kamonabe が要確認 6 で A と答えた。下の決定記録と回答の記録）**: self-binding と引数の同じ名前の前の binding（self-binding と同じ名前の引数、重複した引数の名前。重複した名前の最後の slot を含む）は、compiler が関数の prototype を作るときに決め、関数の本体の `Chunk`（`FunctionPrototype::chunk` が指し、`Value::VmFn` も `chunk: Rc<Chunk>` で持つ chunk。`src/chunk.rs`）に持たせる。`FunctionPrototype` 自体と `Value::VmFn` には field を足さない（判断役が選択（issue #628）Q1=A。`Value` の大きさを変えない）。列の可視性は同じ chunk の side table（`bulk_yield_calls`・`route_conds`）と同じく `pub(crate)` とし、関数の本体でない chunk（トップレベルの chunk）では空にする。持たせるのは、同じ名前の前の slot がある引数についての「(その引数の slot, 前の slot)」の対の列だけで、重複が無い関数では空にする（Q2=A。heap の課金には含めない）。列の上限: 要素は固定長の slot の対で、対の数は引数の数以下（同じ名前の前の slot を持つ引数 1 つにつき 1 個。self-binding と同じ名前の引数も数える）、入れ子や呼び出しで掛け算に増えない。同じ関数の prototype の今も課金していない `params`（引数名の文字列）より小さく、引数の数は host が決める source の上限（`max_source_bytes`）で有界なので、予算の外で増えるメモリの桁を変えない（`bulk_yield_calls`・`route_conds`（PR #606 の Q1=B）と同じく、上限と根拠を書いたうえで課金に含めない）。§5.1 の表と `HEAP_ACCOUNTING_REVISION` は変えない。VM の `Call`（と callback の呼び出しの入口）は、実行時に名前の文字列を比べず、この列だけを見て前の binding の 32 を戻す。引数 1 つあたりの課金と印の処理は引数の数・名前の長さによらない定数で、`Call` 1 命令の課金の処理全体は引数の数に比例する（Q1=A、kamonabe の回答（要確認 6: A）。tree の `bind_user_call` も引数ごとに `Env::set` し、引数を積む式はそれぞれ fuel を払っている）。verifier は、prototype ごとに本体の chunk の列を `proto.arity` で見て、対の列の slot が範囲の中にあり、前の slot が後の slot より小さいことを検査する。
  - **§5.1 の表と版**: execution-control §5.1 の表は変えないので `HEAP_ACCOUNTING_REVISION` は 2 のまま。
  - **`tests/vm_parity.rs`**: binding の課金の差を出す case 群（名前の接頭辞 `binding/`。`switched_case` の形で、基準は `on = false`）を足す。peak の時点が binding の前に来るか、binding が `if on` の中の呼び出しで作られる形にして、基準と打ち消し合わないようにする: (1) `if on` の中で List を作った後にトップレベルの `let` を続ける、(2) 外で定義した名前付きの関数（引数あり・なし、本体の直下に `let` と List）を `if on` の中で呼ぶ、(3) lambda の呼び出し、(4) 再帰（段ごとに引数と本体の直下の `let`）、(5) `map`・`filter`・`each` の callback（引数と本体の直下の `let`）、(6) self-binding と同じ名前の引数、(7) トップレベルの再宣言の後に List を作る、(8) 関数の本体の直下の再宣言、(9) 引数・本体の直下の `let` を closure が捕捉して持ち出す・捨てる、(10) 引数を持つ関数の中の捕まらない例外が外側の `catch` に届く、(11) `return` を本体の直下と block の中から行う。どれも `KNOWN_DIFFS` に項目を足さずに、全軸で一致する。REPL・context の case（`Mode::Repl`・`Mode::Context`）は、`vm-parity-binding-journal-heap` の範囲の journal entry の差が peak に残るので、この gate には足さず、下の BSH-AT-03 の専用の test で live の軸だけを比べる。
- **範囲外**:
  - REPL・`ExecutionContext` の journal を張っている間の、トップレベル・self-binding・引数・本体の直下の binding の rollback journal entry（48）と、呼び出しの入口の `set_shared` の名前の entry（Q1=A により `vm-parity-binding-journal-heap` へ）。
  - slice fuel の yield を引数を持つ関数の本体の途中で起こして resume する実行（FIH-AT-03 と同じ組み立て）の各時点の `live_heap_bytes` の tree との比較（issue #614 の Q1=A により `vm-parity-binding-journal-heap` の受入基準へ）。このため、上の「戻す経路」の「slice fuel・audit backpressure・pause の yield と resume では持ったまま止まる」は、呼び出しの単位の binding（self-binding・引数・本体の直下の `let`）については、このスライスでは直接の test を持たない（未検証のまま延期）。
  - §5.1 が engine ごとに定める function instance・AST と bytecode chunk の大きさの差（§15.5、§5.3 の A-1）。
  - block の中の binding と continuation frame（vm-parity-for-iter-peak-heap で済み）。Call frame（§5.1 の注記のとおり課金しない）。
  - tree の課金（量・点・寿命。tree は規範で変えない）。
  - トップレベル（と本体の直下・block の中）の名前を `let` で宣言し直したときに、置き換えた前の binding の値（List など）の寿命が tree と VM で違う件（実装 PR #613 のレビュー役の「別の issue の候補」。上の「実装中に分かった事実（実装 PR #613 の審査 …）」）。このスライスの cell の 32 の差ではなく、kamonabe の回答（回答箱 #492、issue #618）のとおり、この反映には含めず main で確かめてから別に扱う。
- **変えないもの**: tree の観測挙動（値・error・出力・fuel・budget の各カウンタ・heap・監査の列）。VM の値・error・出力・fuel・heap 以外の budget のカウンタ。`tests/` の既存の期待値と golden fixture（`tests/vm_parity.rs` のケースの追加を除く）。VM の heap の絶対値を期待値に持つ test（設計時点で `tests/value_nesting_depth_limit.rs`・`tests/for_iter_charge.rs`・`tests/for_iter_copy_order.rs`・`tests/value_depth_settle_charge.rs`・`tests/dict_retrack_key_bytes.rs`・`tests/vm_builtin_call_lowering.rs`・`tests/differential.rs` が VM の heap を読む）の期待値が変わるときは、Q3=A（判断役が選択（PR #608））のとおり、変わった量がこのスライスの課金（32 × binding の数と、`HeapBinding` の chunk の課金 16 × 命令数）で説明できることを test の注記と PR 本文の一覧に書いて更新する。説明できない変化が出たら止まって判断の候補を出す。
- **受入基準**（確かめ方はどれも `tests/vm_parity.rs` の case 群と専用の test、または crate 内の `#[cfg(test)]` の test）:
  - **BSH-AT-01（トップレベルと呼び出しの binding）**: 上の「`tests/vm_parity.rs`」の `binding/` の (1)〜(8) が、全ての持ち方で、heap の差を含む全軸で tree と一致する（`KNOWN_DIFFS` は 0 件のまま）。設計時点の main ではこれらのうち少なくとも (1)〜(5) の peak が一致しないことを、PR 本文に変更前の実行結果として貼る（一致しない入力で一致を確かめるため）。
  - **BSH-AT-02（戻す経路と昇格）**: `binding/` の (9)〜(11) が全軸で一致する。slice fuel の yield をまたぐ `live_heap_bytes` の比較（設計時点の文言は「crate 内の test で、slice fuel の yield を引数を持つ関数の本体の途中で起こして resume する実行（vm-parity-for-iter-peak-heap の FIH-AT-03 と同じ組み立て）の各時点の `live_heap_bytes` の基準との差が tree と一致する」）は、このスライスの受入基準から外し、`vm-parity-binding-journal-heap` の受入基準へ移した（判断役が選択（issue #614）。Q1=A。下の決定記録）。
  - **BSH-AT-03（REPL・context の寿命）**: `Mode::Repl` と `Mode::Context(Plain)` で、トップレベルの `let`・`fn` の定義、前の入力の binding の再宣言、同じ入力の中で同じトップレベルの名前を 2 回以上再宣言する入力（前の入力にその binding がある場合と無い場合の両方）、前の入力の関数の呼び出し、error で終わる入力（新しい binding と再宣言を含む）、次の入力での読み出しを並べた入力の列を流し、入力ごとの `live_heap_bytes` と（journal entry を含まない）`committed` の値・出力・error が tree と一致することを確かめる専用の test（peak は `vm-parity-binding-journal-heap` で gate に載せる）。
  - **BSH-AT-04（超過）**: `tests/vm_parity.rs` の専用の test で、トップレベルの `let`・引数の束縛・本体の直下の `let` のそれぞれでちょうど上限を超える `max_live_heap_bytes` を tree と VM に与え（基準の実行の peak から求める）、error の種類（`ErrorKind::HeapLimit`。`BudgetExceeded(HeapBytes)` の resource に 1 対 1 で写る）・line と、終わった後の `live_heap_bytes` の基準との差が tree と一致し、tree の line が課金した文の line（固定値）と一致する。phase は tree・VM のどちらからも観測できないので比べない（課金点はどちらも `ExecutionPhase::Run` の定数。上の「実装中に分かった事実（実装 PR #613 の Gemini のレビューへの対応 G3）」）。設計時点の文言は「crate 内の test で … `BudgetExceeded(HeapBytes)` の resource・phase・line と、終わった後の `live_heap_bytes` の基準との差が tree と一致する」で、確かめ方を観測できる値と置き場所に直した（判断役が選択（PR #613）。G3 の Q1=C。下の決定記録）。目標の挙動（上の実装範囲の「超過の error（`BudgetExceeded(HeapBytes)` の resource・phase・line）は tree … と同じにする」）は変えない。
  - **BSH-AT-05（非破壊）**: 上の「変えないもの」のとおり、`tests/` の既存の期待値（ケースの追加と、PR 本文に一覧にした VM の heap の絶対値の期待値を除く）と golden fixture を変えずに `cargo test` が緑。`HeapBinding` を関数の本体の直下に出した chunk を verifier が受ける crate 内の test がある。
  - **BSH-AT-06（停止で終わった入力の rollback の会計。issue #618 の疑い 1、kamonabe の回答で追加）**: 専用の test（context は `tests/vm_parity.rs` の `bsh_at_06_context_rollback_after_mid_stop`、REPL は `src/vm.rs` の crate 内の `#[cfg(test)]` の test `binding_slot_heap_repl_stop_tests::bsh_at_06_repl_rollback_after_mid_stop`）で、`Mode::Repl` と `Mode::Context` のそれぞれについて、前の入力のトップレベルの binding を closure が捕捉して cell へ昇格させた後に、入力の途中で cancel で終わる入力と、入力の途中で deadline で終わる入力（組み立て（host が token を cancel する、`FakeClock` を進めるなど）は実装役が選ぶ。開始の前に止まる pre-cancel・過ぎた deadline ではなく、昇格の後に止まること）を並べ、続く 2 つ以上の入力でその binding を読み出して、停止で終わった入力の後のどの入力の後でも `live_heap_bytes` の基準との差・`committed`（journal entry を含まない値）・出力・error・停止の種類（context は `ExecutionOutcome` の `Cancelled`・`DeadlineExceeded`、REPL は error の種類）が tree と一致する。昇格した開始時点の binding と、置き換えた開始時点の binding（再宣言）と、その入力で作った binding の 3 つを含める。`src/vm.rs` の rollback の経路（`rollback_repl_chunk` から呼ぶもの）に、課金の結果を捨てる箇所が無いことを PR 本文に書く。 設計時点の文言は「`tests/vm_parity.rs` の専用の test で、`Mode::Repl` と `Mode::Context` のそれぞれについて」で、確かめ方の置き場所を実装に合わせて直した（判断役が選択（PR #630）。Q1=A。下の決定記録）。確かめる中身と目標の挙動は変えない。
  - **BSH-AT-07（引数の名前の解決を compile 時に。issue #618 の疑い 2、kamonabe の回答で追加）**: crate 内の `#[cfg(test)]` の test で、(1) compiler が関数の本体の `Chunk` に作る同じ名前の対の列（置き場所は判断役が選択（issue #628）Q1=A）が、重複の無い関数（名前付き・lambda）では空、self-binding と同じ名前の引数（`fn g(g)`）・重複した引数の名前（`fn g(a, b, a, a)` のように 3 回以上の重複を含む）では期待の対（前の slot は同じ名前の直前の slot）になること、(2) verifier が範囲の外の slot と、前の slot が後の slot 以上の対を拒否すること、を確かめる。あわせて `tests/vm_parity.rs` の `binding/` に、重複した引数の名前を 3 回以上持つ関数と self-binding と同じ名前の引数を `if on` の中で呼ぶ case を足し、heap の差を含む全軸で tree と一致する（`KNOWN_DIFFS` は 0 件のまま）。`src/vm.rs` の `Call`・callback の呼び出しの入口の課金の処理に、名前の文字列の比較と引数の数に比例する探索の繰り返しが無いことを PR 本文に書く（コードの該当箇所を示す）。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B1〜B6 のどの境界も動かさない（VM の内部の heap の会計と、compiler が関数の本体の chunk に持たせる対の列・verifier の検査だけで、capability・host function・audit sink の口と OS の境界は変えない。compiler・verifier の変更は B1 の口と扱いを変えず、verifier には検査を足す向きである）。触る脅威は TM-005（CPU の占有。1 つの `Call` の中で引数の数の 2 乗の名前の探索をせず、引数 1 つあたりの処理を定数にして払った fuel に比例させる向きで、BSH-AT-07 で確かめる。issue #618 の疑い 2）と TM-006（memory の枯渇。VM が binding の cell を heap の予算の外で持たない向きで、BSH-AT-01〜04 で量と寿命を、BSH-AT-06 で cancel・deadline で終わった入力の rollback の後も binding の 32 が会計から落ちないことを確かめる。issue #618 の疑い 1）と TM-017（backend 差。同じ script の heap の peak・live と、それに乗る上限の判定が backend で変わらない向きで、BSH-AT-01・02 と、BSH-AT-06 の REPL・context × cancel・deadline の比較、BSH-AT-07 の `binding/` の case を `tests/vm_parity.rs` の gate に載せる）。B5 の audit sink は、VM の課金と戻しが `HeapBytes` の `BudgetCharged` の accumulator に入るが、比較の除外と queue の判定の規則（§7.3 の heap の例外）は変えず、既存の監査の test がそのまま緑であることで確かめる（BSH-AT-05）。
- **想定の変更規模**: `src/` 約 180〜380 行（`RegisterGlobal` の課金と再宣言・REPL の commit / rollback の寿命 60〜120、`Call` と callback の入口の self-binding・引数の課金と超過の巻き戻し 40〜80、呼び出しの単位の binding の保持と return・unwind・rollback での戻し 40〜100、compiler の本体の直下の `HeapBinding` と verifier 10〜30、doc comment 30〜50）。test は約 250〜400 行（`tests/vm_parity.rs` の `binding/` の case 群と BSH-AT-03 の専用の test 150〜250、crate 内の BSH-AT-02・04・05 の test 100〜150）。触る仕組みは VM の binding の heap の会計 1 つ（vm-parity-for-iter-peak-heap の `binding_charged` の印と `take_heap_binding` を広げる）、受入基準は 5 項目。§6.7 のとおり §14.1 の上限は当てない。90 分に収まる根拠: 課金の点は tree の `Env::set` を呼ぶ 3 つの経路（トップレベル・呼び出しの入口・本体の直下）に集まり、量は上の観測で原因ごとに分かっている。block の中の binding で作った印・昇格の移し替え・再宣言の解決を使い回せる。journal entry と `set_shared` の名前の集合（VM が新しく持つ必要がある）は Q1=A で別のスライスに分けた。
  - **issue #618 の反映で足す分（BSH-AT-06・07）**: 実装し直しは PR #613 の head `c6d4d22`（`refs/pull/613/head`。`src/` +265 −35、受入基準 BSH-AT-01〜05 を満たしたもの）を土台にし、main を取り込んだうえで足す。`src/` の追加は約 40〜110 行（rollback の会計を失敗しない形にする 15〜40、prototype の同じ名前の対の列と compiler・verifier 15〜45、`Call` と callback の入口をその列で引く形にする 10〜25）、test の追加は約 150〜250 行（BSH-AT-06 の REPL・context × cancel・deadline 100〜160、BSH-AT-07 の crate 内の test と `binding/` の case 50〜90）。受入基準は 7 項目（§6.7 のとおり §14.1 の上限は当てない）。90 分に収まる根拠: BSH-AT-01〜05 の実装と test は `c6d4d22` にあり、足すのは審査が名指しした 2 か所（`recharge_promoted_globals` と `charge_call_bindings` の名前の探索）と、その test である。BSH-AT-06 の組み立ては審査役の一時的な test（上の事実）と `tests/vm_parity.rs` の `Mode::Context` の cancel・deadline の組み立て（`ContextSetup`）を使い回せる。
- **done PR で行う逸脱一覧の更新**: 冒頭の逸脱一覧の「VM は、関数の引数・関数の本体の直下の `let`・トップレベルの binding・REPL と `ExecutionContext` に残る binding の cell … を heap に課金しない」の行を、残りの rollback journal entry（トップレベル・self-binding・引数・本体の直下の binding と、呼び出しの入口の捕捉した名前の entry）だけの行に書き直し、延期先を `vm-parity-binding-journal-heap` にする（Q1=A）。書き直した行には、slice fuel の yield の時点の `live_heap_bytes` の tree との比較（呼び出しの単位の binding を持ったまま止まることの確かめ）も未検証で同じ延期先にあることを書く（issue #614 の Q1=A）。VND-AT-05 の例の記述は、変わった値に合わせて直す。
- **ほかのスライスとの関係**: `audit-vm-slice-fuel-b2b`（ready）とは、callback の呼び出しの入口（b1 の明示の状態で回す呼び出し）が重なりうる。先に入った方の形に合わせ、後の方が callback の引数の課金の test（BSH-AT-01 の (5) か VSB2B の test）を足す。`fix-vm-heap-scope-charge-cost`（ready、order 35）は同じ `src/vm.rs` の block の scope の課金と戻しを触るので、`c6d4d22` の後に main に入っていれば、実装し直しのときに取り込んで先に入った形に合わせる（PR #621 で done になり main に入った。#620 の出し直しの時点の事実）（観測値を変えないスライスなので、BSH-AT-01〜07 の期待は変わらない）。

- **決定記録（判断役が選択（PR #608）。Q1=A・Q2=A・Q3=A）**:
  - **Q1（このスライスの範囲）= A**: このスライスは binding の cell（32）だけ（トップレベル・self-binding・引数・本体の直下。REPL・context の commit / rollback の寿命を含む）にし、rollback journal entry（48）と呼び出しの入口の `set_shared` の名前の entry は `vm-parity-binding-journal-heap`（todo）へ送る。理由: A・B・C のどれもマニフェストに反しない（残る差は `slices.toml`・本小節の範囲外・逸脱一覧の延期先に名指しで残り、BSH-AT-03 が REPL・context の live を tree と比べるので、分かっている差が検出も記録もされずに残る形にならない。原則 5・9）ので、[開発ループ手順書](loop-runbook.md) §6.7「大きさ」（1 回の実装 90 分に割り、割り方の理由を小節に書く）、変更の小ささ（原則 8）、検証のしやすさ（原則 9）で比べた。cell は tree の `Env::set` を呼ぶ 3 つの経路に閉じ、vm-parity-for-iter-peak-heap の `binding_charged`・`take_heap_binding` を広げる 1 つの仕組みで済む。`set_shared` の entry は、VM が今は持たない「定義の時点で見えていた名前の集合」を新しく持つ別の仕組みで、上の観測の表でも原因が cell と分かれている。境界を狭めることについて: §6.7 は割る役を設計役とし、[documentation-guide](documentation-guide.md)「ready の条件」4 も収まらなければ sub-slice に分けて設計するとしている。元の title は「未設計で見積もりは設計 PR で書く」としたエントリのもので、観測の後に範囲を合わせるのは手順書 §10 の分割の規則（フェーズのスライスは §6.7 の「大きさ」に従う、既存の order を変えない、エントリの直前に切った部分と理由を書く）に沿う。新しいエントリは `parent = "VM parity"`・depends_on 付き・空いている order 81 で、既存の order を動かしていない。vm-parity-for-iter-peak-heap の Q2=A（PR #596）と同じ分け方でもある。採らなかった案: B（cell と journal entry を全部）は、マニフェストには反しないが、呼び出し・return・REPL の commit / rollback に加えて closure の生成と呼び出しの入口の名前の集合まで 1 回に重ね、90 分に収まる根拠が無い（§6.7。実装の途中で止まれば ready と todo の往復になる）。C（関数の呼び出しの binding だけ）は、マニフェストには反しないが、トップレベルの cell は live に残る差（観測で 32 × 3）で、script の 1 回の実行でも `max_live_heap_bytes` の判定に乗る。呼び出しの cell と同じ仕組み・同じ印で扱えるのに後へ送る理由が無い（原則 5、優先順位の表「一貫した意味論」）。
  - **Q2（VM でトップレベル・self-binding・引数の課金の点をどう表すか）= A**: トップレベルは `RegisterGlobal`、self-binding と引数は `Call`（と callback の入口）の実行の中で課金し、新しい opcode を足さない。本体の直下の `let` だけ既存の `HeapBinding` を出す。理由: どちらもマニフェストに反せず、優先順位の表でも差が付かないので、spec の既存の決定との一貫性・変更の小ささ・検証のしやすさで比べた。(1) tree の `bind_user_call` は超過のとき呼び出しを始めずに呼び出しの line で失敗する。課金を `Call` の中に置けば error の phase・line と巻き戻しがそのまま同じ点になる（BSH-AT-04、原則 5）。関数の入口に命令を並べる B は、呼び出しが始まった後の line で課金することになり、合わせるための特別扱いが要る。(2) 課金の量は prototype の名前と引数の数・宣言の数で静的に決まり、課金点は今ある命令（`RegisterGlobal`・`Call`）なので、PR #596 の Q3=A の「課金点は命令の列にある」形を崩さず、side table も足さない。§5.1 の表と `HEAP_ACCOUNTING_REVISION` は変わらない。(3) 命令を足さないので chunk の課金（16 × 命令数。code artifact）と呼び出しごとの dispatch を増やさず、VM の heap の絶対値を持つ既存の期待値の変化も小さくなる（Q3 の一覧が短くなり確かめやすい。原則 8・9）。本体の直下の `let` は実行の途中の時点で課金が要り、再宣言の前の slot の operand も要るので、既存の `HeapBinding` を使うのが block の中と同じ形になる。採らなかった案: B（関数の入口とトップレベルの宣言にも `HeapBinding`）は、マニフェストには反しない。課金の点を verifier で見られる利点はあるが、引数と self-binding の課金は入口と出口が対になる命令ではなく（戻しは `CallFrame` が関数を抜けるときに行う）、verifier が釣り合いを検査する対象が増えるわけではない。呼び出しごとに引数の数 + 1 命令が増え、error の line を tree に合わせる処理と期待値の変化が増える。
  - **Q3（VM の heap の絶対値を期待値に持つ既存の test の扱い）= A**: 変わった量がこのスライスの課金（32 × binding の数と `HeapBinding` の chunk の課金 16 × 命令数）で説明できれば、test の注記と PR 本文の一覧を付けて更新する。説明できない変化は止まって判断の候補を出す。理由: どちらもマニフェストに反しないので、既存の決定との一貫性と検証のしやすさで比べた。§15.5 と execution-control §5.3 の A-1 は code artifact の heap の数値を engine 固有とし、tree と VM の一致は `tests/vm_parity.rs` の基準との差で gate にかけている（vm-parity-diff-a の Q3=A）。絶対値の期待値は意図しない変化を見つけるための定数で、「tree に近づく向き」は一致の検査になっていない（VM の code artifact が大きいので、tree と同じ課金を足すと絶対値の差は広がりうる。VND-AT-05）。A は変化ごとに内訳の式での説明を求めるので、確かめを緩めずに再現できる形で残せる（原則 9）。issue #603 の Q1=A と同じ理由である。採らなかった案: B（「tree との差が縮む向き」に限る）は、マニフェストには反しないが、「縮む向き」は issue #603 で例外を 2 つ足すことになった基準で、同じ形の変化（code artifact の増加）がこのスライスでも見込まれる。止まっても選べるのは同じ更新だけで、ready と needs-design の往復が増えるのに見つかる誤りが増えない。
- **決定記録（判断役が選択（issue #614）。Q1=A）**: 実装役が実装中に止まって出した判断の候補（needs-design issue #614。上の「実装中に分かった事実（needs-design issue #614 …）」）。
  - **Q1（BSH-AT-02 の後半（slice fuel の yield をまたぐ `live_heap_bytes` の比較の crate 内の test）をどう扱うか）= A**: BSH-AT-02 の後半を `vm-parity-binding-journal-heap` の受入基準へ移し、このスライスの BSH-AT-02 は `binding/` の (9)〜(11) だけにする。理由: A・B・C のどれもマニフェストに反しないので、spec の既存の決定との一貫性・変更の小ささ（原則 8）・検証のしやすさ（原則 9）で比べた。(1) tree の `Env::journal_scope_entry`（`src/env.rs`）は journal を張っている間、鍵 `(scope, 名前)` ごとに 48 を課金して submission の終わりまで持つので、yield の時点の live に入る。FIH-AT-03 の組み立ては journal のある経路で、上の観測の表（context の入力で tree だけが 48 × 鍵の数）とも合う。この 48 は上の Q1=A（PR #608）が `vm-parity-binding-journal-heap` へ送った範囲そのもので、受入基準の文言が範囲の決定と食い違っていた。(2) この小節はすでに同じ形で分けている: BSH-AT-03 は REPL・context で live だけを比べ「peak は `vm-parity-binding-journal-heap` で gate に載せる」とし、`binding/` の case も journal の差が残る `Mode::Repl`・`Mode::Context` には足していない。yield の時点の比較も journal のある経路なので、同じ延期先に置くのが一貫する。(3) 残る差は `slices.toml` の todo（エントリの直前のコメント）・この小節の範囲外・逸脱一覧の延期先に名指しで残り、延期先の受入基準として検査が予約されるので、分かっている差が記録も検出もされずに残る形にならない（原則 5・9、優先順位の表「一貫した意味論」「再現可能な検証」）。本番の経路（journal あり）での一致は、どの案でも journal entry を揃えるまで確かめられない。(4) 変更が最も小さく、[開発ループ手順書](loop-runbook.md) §6.7「大きさ」（1 回 90 分。PR #613 は一度時間の上限で区切っている）に収まる。残る弱み（未解決事項として記録する。原則 9）: 上の「戻す経路」の「slice fuel の yield と resume では持ったまま止まる」は、呼び出しの単位の binding については、このスライスでは直接の test を持たないまま done になる（戻しは block の frame と同じ `HeapScope` の経路に乗り、その経路の yield は既存の FIH-AT-03 の test が見ている）。`vm-parity-binding-journal-heap` の設計 PR は、FIH-AT-03 と同じ組み立てで、引数を持つ関数の本体の途中の slice fuel の yield をまたぐ各時点の `live_heap_bytes` の基準との差が tree と一致することを受入基準に入れる。採らなかった案: B（journal を張らずに slice fuel の yield を起こす test 用の組み立てを足して比べる）は、マニフェストには反しないが、slice fuel の yield は `audit_slice_fuel` を設定した Engine の run の経路にしか無く、journal を外した yield は本番に無い経路になる。test のためだけに実行経路の口を足し（原則 8）、確かめられるのは本番に無い組み立てでの一致で、`vm-parity-binding-journal-heap` が FIH-AT-03 の組み立てで比べるようになれば要らなくなる。90 分に収まる根拠も無い。C（FIH-AT-03 の組み立てのまま tree の値から journal entry の分を引いて比べる）は、マニフェストに反するとまでは言えないが、期待値の側が tree の journal の鍵の数え方（`set_shared` の名前の集合を含む）を持つことになり、比べる相手が tree の観測でなくなる。cell 32 × 3 と entry 48 × 2 がどちらも 96 で、cell の数え違いが補正の中に隠れうるので、検証の質が A より下がる（原則 9、優先順位の表「再現可能な検証」）。
- **決定記録（判断役が選択（PR #613）。Gemini 対応 G3 の Q1=C）**: 実装役が実装 PR #613 で Gemini のレビューの指摘（G3）に対して出した判断の候補（PR #613 のコメント。上の「実装中に分かった事実（実装 PR #613 の Gemini のレビューへの対応 G3）」）。
  - **Q1（BSH-AT-04 の「resource・phase・line が tree と一致することを crate 内の test で確かめる」に対し、phase を比べていない今の test をどう扱うか。test が crate 内ではなく integration test にある点を含む）= C**: BSH-AT-04 の文言を、test が実際に比べている値（`ErrorKind::HeapLimit` に 1 対 1 で写る resource・line・終わった後の live の差）と置き場所（`tests/vm_parity.rs`）に合わせて直す（上の BSH-AT-04）。理由: A・B・C のどれもマニフェストの原則 1〜9 と「目指さないもの」に反しないので、優先順位の表と、spec との一貫性・変更の小ささ・検証のしやすさで比べた。(1) phase は `TsumugiError` に写すときに落ち、tree と VM のどちらからも test で取り出せない。(2) このスライスの課金点は tree・VM のどれも `ExecutionPhase::Run` の定数である（今は外から観測できない）。(3) 今の test は公開の入口から種類・行・live の差を tree と VM で比べ、tree の行は固定値とも比べている。受入基準は done の判定に使う正本なので、test が確かめていないこと（phase、crate 内）を確かめたと書いたまま残さず、再現できる確かめに揃える（原則 9、優先順位の表「再現可能な検証」、CLAUDE.md「spec が実装の正本」）。目標の挙動を書く範囲の文（上の実装範囲の「超過の error（resource・phase・line）は tree … と同じにする」）は変えず、直すのは BSH-AT-04 の確かめ方の文言だけなので、原則 5 の向きは弱まらない。phase は、構造化された `BudgetExceeded` として外へ出る後続（`ExecutionOutcome::BudgetExceeded` の注記「`failure` の構造化 `BudgetExceeded` 形は後続で追加する」）で、公開の値として比べる方が検証として意味を持つ（どのスライスで比べるかは、この判断では決めていない）。採らなかった案: A（test は据え置き、PR 本文に phase が `Run` の定数であることとその根拠の行を書く）は、マニフェストには反しないが、spec の BSH-AT-04 が「crate 内の test で phase を比べる」と書いたまま、根拠が PR 本文のコードの行の引用だけになる。受入基準と test が食い違ったまま done になり、整合点検やレビューで同じ指摘が繰り返される（原則 9「設計判断を後から検証できる状態」）。B（crate 内の test にして `ControlStop` の `BudgetExceeded.phase` を tree と VM で直に比べる）は、マニフェストには反せず、spec の文言にはそのまま合うが、phase を取り出すには tree と VM の両方に spec に無い観測用の状態を足す必要があり、確かめる値は課金点に書いた定数どうしの一致にとどまる。スライスの範囲（VM の課金）の外の tree の実行系と監査の経路に手を入れることになる（原則 8、優先順位の表「小さく監査可能な中核」）。
- **kamonabe の回答（回答箱 #492、https://github.com/kamonabe1927/Tsumugi/issues/492#issuecomment-7309517053 。needs-design issue #618 の進め方 A）**: `blocked` を解き、#613 のブランチを土台に実装し直す。先に設計 PR で受入基準に 2 つを足す: (1) 疑い 1 は、REPL・context の入力が cancel・deadline で終わったときも rollback の課金し直しが失敗しない形にし（停止の確認より前に会計を戻す、または失敗しない会計の入口を使う）、cancel・deadline で終わった入力の後の `live_heap_bytes` を tree と比べる test を足す（上の実装範囲の「停止で終わった入力の rollback の会計」と BSH-AT-06）。(2) 疑い 2 は、引数の名前の探索を compile 時に済ませ（重複した名前の最後の slot も compile 時に決める）、1 命令の重さを引数の数によらない定数にする（上の実装範囲の「引数の名前の解決を compile 時に」と BSH-AT-07）。レビュー役の再宣言の件は含めず、main で確かめてから別に扱う（上の範囲外）。kamonabe の指示なので判断役は通さない。(2) の文言の読み方と、compile 時に決めた表の置き場所・課金は、この反映の設計 PR の判断の候補 Q1・Q2 に出し、判断役が選んだ（下の決定記録（PR #620））。

- **決定記録（判断役が選択（PR #620）。Q1=A・Q2=A）**: kamonabe の回答の反映の設計 PR #620 で設計役が出した判断の候補（https://github.com/kamonabe1927/Tsumugi/pull/620#issuecomment-7310009529 、決定 https://github.com/kamonabe1927/Tsumugi/pull/620#issuecomment-7310057887 ）。
  - **Q1（kamonabe の回答の疑い 2 の「1 命令の重さを引数の数によらない定数にする」を `Call` の課金の処理のどこまでに当てるか）= A**: 「引数 1 つあたりの課金と印の処理を、引数の数・名前の長さによらない定数にする（実行時に名前の文字列の比較と探索をしない）」と読む。`Call` 1 命令の課金の処理全体は引数の数に比例する。理由: (1) 原則 5 と優先順位の表「一貫した意味論」。tree の `bind_user_call`（`src/eval.rs`）は self-binding と引数を 1 つずつ `Env::set` して上限を確かめるので、引数ごとの課金なら点・量・peak・超過の line を 1 本の経路でそのまま再現できる。(2) 原則 1・3。審査（`c6d4d22`）の疑い 2 の 2 乗の文字列比較は無くなる。残る比例の項は、引数を積む命令がそれぞれ fuel を払っているので払った fuel に比例して有界で、main の `Return` も `truncate_stack(frame.base)` で引数の数に比例して値を落としているから、呼び出しと戻りの対の重さの桁は main から変わらない。上の「VM の表し方（Q2）」の「名前の探索をしない」も満たす。(3) 原則 8・9。vm-parity-for-iter-peak-heap の `binding_charged`（stack の位置ごとの印）と `c6d4d22` の BSH-AT-01〜05 をそのまま使え、変更が小さく検証しやすい。回答の文言は #618 の A の「引数の名前の探索を compile 時に済ませ、1 命令の重さを定数にする」を受けたもので、指しているのは名前の探索の分と読んだ。kamonabe が字義（`Call` 全体を O(1)）を意図していたなら `判断:` で上書きできる。採らなかった案: B（`Call` 1 命令の課金を字義どおり O(1) にする。compile 時に総量と途中の最大を求めて 1 回で課金し、印を呼び出しの単位の範囲で持ち、超過のときだけ引数ごとに課金し直す）は、マニフェストに反するからではなく、通常と超過で経路が分かれて tree との一致を 2 通りで保つことになり（原則 5 の検証が重くなる）、`binding_charged` を呼び出しの単位の範囲（例外の集合つき）に作り替える大きさ（原則 8）で採らない。
  - **Q2（compile 時に決めた「同じ名前の前の slot」の表の置き場所と heap の課金）= A**: `FunctionPrototype`（`src/chunk.rs`）に「(slot, 前の slot)」の対の列を持たせ、重複が無い関数では空にする。heap の課金には含めない（§5.1 の表・`HEAP_ACCOUNTING_REVISION` = 2 は変えない）。上限と根拠は上の実装範囲の「引数の名前の解決を compile 時に」に書いた。理由: (1) 原則 3 に反しない。issue #565 の疑いは「課金されない表が入れ子の深さ倍に膨らみうるのに、上限と課金に含めない根拠が書かれていない」ことだった。この列は固定長の要素で、長さは引数の数以下、入れ子や呼び出しで掛け算に増えず、今も課金していない `params` より小さく、引数の数は `max_source_bytes` で有界である。(2) 原則 8・変更の小ささ。B は §5.1 の表と版（2→3）を変え、execution-control の改訂と版を記録する監査・test に波及し、重複した引数を持つ関数だけ `params` と扱いが分かれる。(3) 原則 9。重複の無い関数では空なので既存の VM の heap の絶対値の期待値が動かず、BSH-AT-07 の (1) で形を確かめられる。採らなかった案: B（bytecode chunk の課金に含め、§5.1 と版を変える）は、マニフェストには反しない（漏れが無く #565 の決定と同じ向き）が、(2) の範囲の広がりで採らない。C（重複した引数名を compile エラーにする）は、今 tree が受ける `fn g(a, a)` を変える言語の挙動の変更で、VM だけで行えば原則 5 に反しうる。両方で変えるなら別の issue が要り、このスライスの範囲を超える。
- **kamonabe の回答（要確認 6。回答箱 #492、https://github.com/kamonabe1927/Tsumugi/issues/492#issuecomment-7329683371 。要確認のコメントは https://github.com/kamonabe1927/Tsumugi/issues/492#issuecomment-7328477547 。needs-design issue #622）**: 「要確認 6: A」。A は「引数 1 つあたりが定数でよい（名前の探索を compile 時に済ませて 2 乗の項を消し、`Call` 全体は引数の数に比例。その分は引数の式の fuel で有界）」で、判断役が #620 で選んだ形（上の決定記録（PR #620）の Q1=A）である。これにより、上の kamonabe の回答（#618 の A）の (2)「1 命令の重さを引数の数によらない定数にする」は、引数 1 つあたりの課金と印の処理の重さのことと kamonabe が決めた。Q1 の読みは判断役の読みではなく kamonabe の指示による（loop-guard §2）。決定記録（PR #620）の Q1 の末尾の「字義を意図していたなら `判断:` で上書きできる」は、この回答で字義（B: `Call` 1 命令を引数の数によらない O(1)）を採らないと決まった。kamonabe の指示なので判断役は通さない。Q2 の決定は変えない。この回答を受けて、#620 の内容で設計を出し直した（loop-runbook §6.5「進行の回の応え方」の 1。`blocked` の解除は loop-guard §4.3 の回答箱のコメントによる）。
- **決定記録（判断役が選択（issue #628）。Q1=A）**: 実装役が実装中に止まって出した判断の候補（needs-design issue #628。上の「実装中に分かった事実（needs-design issue #628 …）」、決定 https://github.com/kamonabe1927/Tsumugi/issues/628#issuecomment-7334152235 ）。上の決定記録（PR #620）の Q2 の置き場所（`FunctionPrototype`）をこの決定で改め、上限と課金の扱い（固定長の対・数は引数の数以下・課金に含めない・§5.1 の表と `HEAP_ACCOUNTING_REVISION` は変えない）は Q2=A のまま。実装範囲の「引数の名前の解決を compile 時に」と BSH-AT-07 の (1)、触る trust boundary の置き場所の文言をこの決定に合わせて直した。
  - **Q1（compile 時に決めた同じ名前の対の列を、呼び出しの入口（`Call` と callback の入口）までどう運ぶか）= A**: 関数の本体の `Chunk`（`FunctionPrototype::chunk` が指し、`Value::VmFn` も `chunk: Rc<Chunk>` で持つ chunk）に列を持たせ、`FunctionPrototype` 自体と `Value::VmFn` には field を足さない。verifier は prototype ごとに本体の chunk の列を `proto.arity` で検査する。列の可視性は既存の side table と同じ `pub(crate)` で、トップレベルの chunk では空にする（判断役の注記）。理由: (1) 原則 1・3 と優先順位の表「制御可能な最悪時負荷」。§5.1 の heap の会計は論理サイズなので、B の `Value` 128 → 152 byte は tree と VM のすべての値の実メモリを、予算の数値を変えないまま約 19% 増やす。A は `Value` の大きさを変えない。さらに Q2=A（PR #620）が課金に含めない根拠にした「入れ子や呼び出しで掛け算に増えない」は、列が 1 関数に 1 つであることに乗っており、A はこの形を保つ。(2) 原則 5。置き場所は VM の内部の表現で、tree の課金・観測できる挙動・BSH-AT-01〜07 の確かめる中身は変わらない。呼び出しの入口が列だけを見て名前を比べないこと（kamonabe の回答（#618 の A、要確認 6: A））もそのまま満たす。kamonabe の回答が決めたのは「名前の探索を compile 時に済ませる」ことで、置き場所は判断役の Q2（PR #620）なので、kamonabe の書き込みの読み替えには当たらない。(3) 原則 8・変更の小ささ。`Chunk` には同じ種類の side table（`bulk_yield_calls`・`route_conds`）がすでにあり、新しい仕組みを足さない。tree の `src/eval.rs` に触れず、clippy のゲートも範囲の中の変更だけで通る。(4) 原則 9。BSH-AT-07 の (1)（compiler が作る列の形）と (2)（verifier の拒否）は置き場所を変えても同じ test で確かめられる。採らなかった案: B（`FunctionPrototype` に持たせ、`MakeClosure` で `Value::VmFn` に写し、clippy を通すため `src/eval.rs` の `StmtStep` を Box 化する）は、マニフェストに反するとまでは言えないが、すべての値を 24 byte 大きくして予算に現れない実メモリを増やし（原則 1・3 の向きで A に劣る）、closure を作るたびに列を写すので Q2=A の上限の根拠が closure の数に比例する形に弱まり、範囲の外の tree の型に手が入る（原則 8）。C（`FunctionPrototype` に持たせ、VM が chunk を adopt するときに「本体の chunk のポインタ → 列」の表を作って呼び出しの入口で引く）は、マニフェストに反するとまでは言えないが、重複の無い関数を含むすべての呼び出しに hash の探索が 1 回増え（原則 1、issue #618 の疑い 2 が減らそうとした呼び出しの入口の重さに逆向き）、VM に課金しない表がもう 1 つ増えて上限の根拠を書き直す必要があり（原則 3・8）、ポインタを鍵にする表は寿命の管理と検証が A より重い（原則 9）。
- **決定記録（判断役が選択（PR #630）。Q1=A）**: 実装 PR #630 のレビュー（https://github.com/kamonabe1927/Tsumugi/pull/630#issuecomment-7338507864 の指摘 2）で、BSH-AT-06 の REPL の側の test が受入基準の書く `tests/vm_parity.rs` ではなく `src/vm.rs` の crate 内の test にあることを候補にした（決定 https://github.com/kamonabe1927/Tsumugi/pull/630#issuecomment-7338530680 ）。
  - **Q1（BSH-AT-06 の REPL × cancel・deadline の test の置き場所をどう扱うか）= A**: crate 内の test（`src/vm.rs` の `binding_slot_heap_repl_stop_tests::bsh_at_06_repl_rollback_after_mid_stop`）のままとし、上の BSH-AT-06 の確かめ方の文言を置き場所（context は `tests/vm_parity.rs`、REPL は `src/vm.rs` の crate 内の test）に合わせて直す。理由: A・B のどちらもマニフェストの原則 1〜9 と「目指さないもの」に反しないので、優先順位の表と、spec との一貫性・変更の小ささ・検証のしやすさで比べた。(1) `Vm::begin_repl_submission(config)` は token を ledger から引き継ぎ clock に `None` を渡し（「VM REPL は clock を持たない」）、token と clock を受ける `Vm::begin_execution` は `pub(crate)` で、`Vm` に公開の `cancellation_token()` も無いので、公開 API を足さずに `tests/` から入力の途中の cancel・deadline を組み立てられない。(2) この小節の受入基準の頭書きは crate 内の `#[cfg(test)]` の test も確かめ方として認めている。(3) crate 内の test は `cargo test` で毎回走り、tree（`rearm_budget_for_repl`）と VM に同じ token・`FakeClock` を渡して、error の種類・出力・live の基準との差・committed を比べる。確かめる中身は BSH-AT-06 のとおりで、弱まるのは「公開の入口から」という点だけである（原則 9、優先順位の表「再現可能な検証」）。(4) 置き場所が受入基準の文言と食い違ったまま done にしないために spec を直すのは、上の G3 の Q1=C（PR #613）と同じ扱いで、目標の挙動（停止で終わった入力の rollback の会計が tree と一致する）は変えない（原則 5 の向きは弱まらない）。採らなかった案: B（VM の REPL に token・clock を渡す公開の入口を足して `tests/vm_parity.rs` へ移す）は、マニフェストには反しないが、test を置くためだけの公開 API の追加で、このスライスの実装範囲に無く、embedding-api §12 に沿う「VM REPL は clock を持たない」今の入口の形も変える。確かめる値は A と同じで、検証は強くならず公開の面だけが増える（原則 8、優先順位の表「小さく監査可能な中核」）。VM の REPL に deadline・cancel の公開の入口が要るかは、別のスライスの設計で決める。

#### fix-vm-heap-scope-charge-cost 実装スライス（VM の block の scope の heap の課金と戻しの 1 回あたりの固定費を下げ、計装ビルドの重いループの時間を vm-parity-for-iter-peak-heap の前の水準に戻す）

> 状態: **未実装**（設計のみ）。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。kamonabe の issue #615（「優先」）から作ったスライスで、vm-parity-for-iter-peak-heap の決定記録「CI の件の 2 回目、Q1=A」（PR #607）が未解決事項に残した、VM の 1 反復あたりのコストの増えを解く。観測値は何も変えない内部の速さの修正で、`parent = "VM parity"` の §6.7 のフェーズのスライスとして扱う（§14.1 の上限は当てず、1 回の実装（§14.3 の 90 分、実装役は Opus）に収める）。手順書 §14.1 の「言語の挙動・課金・監査を変える変更は tree と VM を同じスライスに」には当たらない（課金の点・量・順と監査の event を変えないため。tree と共有する `BudgetLedger`・`BudgetChargeAccumulator` を触るときも結果を変えない）。

設計時点（main `ba368f9`）の事実（issue #615 の kamonabe の計測と、設計役の手元の確かめ）:

- PR #612 の CI の `Coverage`（`cargo llvm-cov --all-features`、計装ビルド）で、`tests/integration.rs` の `f1_fuel_limit_is_not_catchable_in_both_engines`（`try / while true / end / catch e / … / end`）と `cli_default_budget_is_finite_in_both_engines`（`let i = 0 / while i < 100000000 / i = i + 1 / end`）が `[vm=true]` で `tests/support/cli_fixture.rs` の `DEFAULT_TIMEOUT`（30 秒）を超えた。同じ時間切れは #607 の CI（`f0d7fe1`）でも起きている。11/24〜12/1 の CI 約 290 回のうちこの 2 回だけである。
- f1 のスクリプトを VM で 1 本だけ流した時間（kamonabe の手元の 4 コア）: 計装ビルド（`-C instrument-coverage`）は #607 の前（`a206844`）12.6〜13.4 秒 → 後（`9469a8c`）18.2〜19.0 秒、通常の debug は 8.3 秒 → 11.1 秒、release は 1.0 秒 → 0.9 秒。#577〜#605 は 13 秒前後のままで、#607 で上がった。計装ビルドを 4 本同時に流すと 19.9 秒、8 本で 37.8 秒。設計役の手元（4 コア、debug、`ba368f9`）では 1 本 12.0 秒だった。
- callgrind（debug、f1 と同じ形を 1,000,000 step で止める）: 33.7 億命令 → 45.9 億命令（+36%）。増えた分は、`while` の反復ごとの `HeapFrameEnter(0)`・`HeapFrameExit(1)` の課金と返却（`enter_heap_scope` 約 1.7 億、`release_heap_scopes_to` 約 3.1 億。返却のたびに `BudgetLedger::release_heap` が heap の台帳を 2 回 borrow し、`BudgetChargeAccumulator::note_release` が `(resource, reason)` を索引で引く）と、命令が 2 つ増えた分の命令ごとの共通処理（`run_frames_loop` の命令の `clone`・frame と行番号の引き直し・`yield_point_boundary`・`surface_pending_heap_stop`・`dispatch` への受け渡し。debug で 1 命令あたり約 1,100 命令）である。本体が空のループは 1 反復の命令が少ないので、この固定費の比が最も大きい（本体が `i = i + 1` なら 3〜8% 増）。
- 既知の差分一覧（`tests/vm_parity.rs` の `KNOWN_DIFFS`）は 0 件。

- **実装範囲**（判断の候補 Q1・Q2 は推奨案 A で書いた。判断役が Q1=A・Q2=A を選んだ（PR #616）。下の決定記録）:
  - VM の block の scope の heap の課金と戻し（`Vm::enter_heap_scope`・`release_heap_scopes_to`・`release_heap_scope`、`OpCode::HeapFrameEnter`・`HeapFrameExit` の実行）の 1 回あたりの固定費を下げる。例: binding の無い frame で binding の走査を飛ばす、`BudgetLedger::release_heap` の台帳の borrow を 1 回にする、`HeapBytes` の accumulator のグループを引く手を短くする（索引の作り直しの条件は今のまま）、2 つの opcode を `dispatch` の大きな `match` に回さず実行ループの側で扱う。
  - VM の命令ごとの共通処理（`Vm::run_frames_loop` の 1 命令の周）の固定費を下げる。例: 命令の取り出しで所有する値を持つ variant を毎回 `clone` しない、frame と行番号を 1 回で引く、yield 可能点の side table の要素が無い ip では `yield_point_boundary` の探索を短くする。命令の実行の順・判定の点（yield 可能点・保留中の heap 超過・watchdog）と、それぞれで返す結果は変えない。
  - 上の 2 つで受入基準の時間に届かないときは、届かない数値を添えて実装を止め、`needs-design` issue に判断の候補（例: Q1 の B）を書く（下の Q1）。
- **範囲外**:
  - opcode の集合・compiler の出力・verifier の規則（V11 の frame の深さ）・yield 可能点の side table の形を変えること（vm-parity-for-iter-peak-heap の Q3=A（PR #596）の形のまま。変えるのは Q1 の B で、判断が要る）。
  - tree の実行の速さ。release ビルドの速さ（遅くなっていない）。
  - `tests/support/cli_fixture.rs` の `DEFAULT_TIMEOUT`、`tests/integration.rs` の上の 2 つの test のスクリプト・`#[ignore]` の有無（issue #615 の「テストを緩めない」）。CI の workflow（`.github/` は凍結）。
- **変えないもの**: tree と VM の観測値のすべて（値・error・出力・fuel・budget の各カウンタ・heap の live と peak・監査の event の件数・中身・順、`BudgetCharged` の `charge_count`・`released_delta`・`usage_after`・`peak_after`）と、tree と VM の一致。`tests/` の既存ファイルの期待値と golden fixture。bytecode の命令列（`src/compiler.rs` の命令列の unit test の期待値）。VM の命令数で止める watchdog の数え方。
- **受入基準**:
  - **HSC-AT-01（観測値が変わらない）**: `cargo test` が既存の期待値を変えずに通り、`tests/vm_parity.rs` の既知の差分一覧が 0 件のまま gate が通る。加えて `tests/vm_parity.rs` に、本体が空の `while`・本体に `let` のある `while`・`for`・`try` の中の `while` を fuel の上限で止めるケースを足し、tree と VM で一致する。監査付き（`run_audited`）で流すケースも足し、tree と VM は既存の `comparable_audit`（`BudgetCharged { resource: HeapBytes }` を除き、残りの順序は保つ。audit-vm-triple-a の決定記録 Q1=A（PR #531））で比べて一致する。`HeapBytes` の `BudgetCharged` は engine 間では比べず、VM の raw の event 列で、`HeapBytes` の各 event の 4 つの field（`charge_count`・`released_delta`・`usage_after`・`peak_after`）と列の中の位置が、VM の実装の前（main）の raw 列と exact に一致することを確かめる（期待値は数値で持つ。実装の前の main で同じケースを流した値。HSC-AT-02 と同じ形）（判断役が選択（PR #616）、Gemini 対応 G1、Q1=A。下の決定記録）。確かめ方: differential test と、VM の raw 列を数値の期待値と比べる test。
  - **HSC-AT-02（課金と戻しの点が変わらない）**: crate 内の `#[cfg(test)]` の test で、block の frame の入口・出口・`break`・`continue`・例外での巻き戻し・`return` での畳み込みのそれぞれで、`BudgetLedger` の live と peak と、accumulator の `HeapBytes` のグループの `charge_count` が、実装の前と同じ値になることを確かめる（期待値は数値で持つ。実装の前の main で同じ test を流した値）。accumulator の引き方を変えたときは、`HeapBytes` と fuel のグループを交互に通知し、256 charge の切り出しと `flush` の後の event 列が変わらないことも確かめる。
  - **HSC-AT-03（テストを緩めていない）**: `git diff origin/main...HEAD -- tests/support/cli_fixture.rs` が空で、`tests/integration.rs` の `f1_fuel_limit_is_not_catchable_in_both_engines`・`cli_default_budget_is_finite_in_both_engines` の本体と属性に差分が無い。確かめ方: 実装 PR 本文に 2 つの diff の結果を貼る。
  - **HSC-AT-04（命令数）**: 下の「時間の測り方」の (1) で、`a206844`（vm-parity-for-iter-peak-heap の前）比が f1 で +10% 以内、`cli_default_budget` のスクリプトで +5% 以内。確かめ方: 実装 PR 本文に 3 つの commit（`a206844`・main・PR の head）の値と比を貼る。
  - **HSC-AT-05（計装ビルドの時間）**: 下の「時間の測り方」の (2) で、同じ機械で測った f1 の VM の 1 本の時間の中央値が `a206844` の中央値の 1.10 倍以内で、4 本同時のときの最も遅い 1 本も、同じ機械で測った `a206844` の 4 本同時の最も遅い 1 本の 1.10 倍以内（判断役が選択（PR #616）、Q3=A。下の決定記録）。あわせて実装 PR の CI の `Coverage` が成功する（再実行で通したものは数えない）。確かめ方: 実装 PR 本文に測った機械（コア数）・各回の値・中央値・比を貼る。
- **時間の測り方**（HSC-AT-04・05。CI の workflow は凍結されていて測る job を足せず、壁時計の時間を `cargo test` の assertion にすると機械と負荷で揺れるので、手順を固定して実装 PR 本文に結果を貼り、レビュー役が手順どおりかを確かめる）:
  - 対象のスクリプト: f1 は `try\n  while true\n  end\ncatch e\n  print("caught")\nend\nprint("after")\n`、`cli_default_budget` は `let i = 0\nwhile i < 100000000\n  i = i + 1\nend\n`（どちらも `tests/integration.rs` と同じ。既定の 20,000,000 fuel で止まる）。
  - (1) 命令数: 比べる commit ごとに debug ビルド（`cargo build`）を作り、`valgrind --tool=callgrind --callgrind-out-file=<file> target/debug/tsumugi --vm <script>` の `PROGRAM TOTALS`（`callgrind_annotate <file> | head`）を取る。時間を短くするため、スクリプトは変えずに fuel の上限だけを `TSUMUGI_MAX_STEPS=1000000` で 1,000,000 に下げて流してよい（3 つの commit で同じ値）。命令数は決定的なので 1 回でよい。
  - (2) 計装ビルドの時間: 比べる commit ごとに `RUSTFLAGS="-C instrument-coverage" cargo build --target-dir target/cov`（`LLVM_PROFILE_FILE=/dev/null` で profile の書き出しを捨てる）を作り、f1 を `--vm` で 1 本ずつ 5 回流して経過時間の中央値を取る。続けて 4 本を同時に流し、最も遅い 1 本の時間を取る（`a206844` でも同じく 4 本同時を測り、比の分母にする）。ほかの重い処理を止め、3 つの commit を同じ機械で続けて測る。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B1〜B6 のどの境界も動かさない（VM の内部の実行ループと heap の会計の速さだけで、capability・host function・audit sink の口と OS の境界は変えない）。触る脅威は TM-005（CPU の枯渇。fuel・watchdog の判定の点を変えずに 1 命令の重さを下げる向きで、§11 の TM-AT-05 の既存の受入試験と HSC-AT-01 の fuel で止めるケースで確かめる）と TM-006（memory の枯渇。heap の課金の点・量を変えないことを HSC-AT-01・02 で確かめる）。
- **想定の変更規模**: `src/` 約 80〜250 行（`src/vm.rs` の実行ループの命令の取り出しと 2 つの opcode の扱い 40〜120、heap の scope の課金と戻し 20〜60、`src/budget.rs`・`src/audit.rs` の `release_heap`・accumulator の引き方 20〜70）。test は約 200〜350 行（`tests/vm_parity.rs` のケース 80〜150、crate 内の test 120〜200）。受入基準 5（HSC-AT-01..05）。計測（3 つの commit のビルドと callgrind・計装ビルドの実行）に 30〜40 分かかるので、90 分に収めるため、実装役は先に (1) の `a206844` と main の値を取ってから手を入れる。
- **done PR で行う逸脱一覧の更新**: 冒頭の逸脱一覧に、この件の行は無い（観測値の逸脱ではない）。HSC-AT-04・05 の基準に届いたことは実装 PR 本文と、この小節の後に足す「実装の結果」の記録（実装 PR で足してよい。過去の小節の本文は書き換えない）に残す。
- **ほかのスライスとの関係**: PR #612（ずれの修正 D-162〜164）は、このスライスが done になるまで一時停止（`loop:paused`、再開の条件 `fix-vm-heap-scope-charge-cost` が done。issue #615）。`vm-parity-binding-slot-heap`（ready）は `Call`・`RegisterGlobal` の実行に課金を足すので、先にこのスライスで共通処理を軽くしておくと余裕が増える。先に入った方の形に合わせる。

判断の候補（PR 本文にも同じものを書く）:

- **Q1**: 固定費を下げる手をどこまでにするか。A（推奨）: opcode の集合・compiler の出力・verifier・yield 可能点の side table は変えず、2 つの opcode の実行と命令ごとの共通処理と heap の会計の内部だけを軽くする。届かなければ実装役が数値を添えて止まる。B: 反復の境界の命令をまとめる（例: `Charge(LoopIteration)` と `HeapFrameEnter` を 1 つの opcode に、`HeapFrameExit` を back-edge の `Loop` と 1 つに）ことも範囲に入れる（Q3=A（PR #596）の形と verifier の V11・yield 可能点の side table の要素の置き場所を変える）。C: 本体に binding の無い frame の課金を省く（heap の peak と `BudgetCharged` の `charge_count` が変わり、tree と一致しなくなる）。根拠: A は観測値と Q3=A の形を変えず、issue #615 の「観測値は変えない」に沿い、届かないときに数値を持って判断し直せる（原則 9）。B は yield 可能点の置き場所を変えるので、slice fuel と audit drain queue の判定の点が tree と揃い続けるかを確かめ直す範囲が広がり、1 回の実装に収まりにくい。C は原則 5 と issue #615 に反する。マニフェストに反しうる選択肢: C（原則 5。最適化で資源消費を backend ごとに変える）。
- **Q2**: 「#607 の前と同じくらい」を受入基準でどう測るか。A（推奨）: 同じ機械で `a206844` と比べた比（計装ビルドの f1 の中央値が 1.10 倍以内、callgrind の命令数が f1 で +10%・`cli_default_budget` で +5% 以内）と、4 本同時の最も遅い 1 本が 20 秒未満、CI の `Coverage` の成功を、固定した手順で測って実装 PR 本文に貼る（上の「時間の測り方」）。B: issue の目安の絶対値（計装ビルドの単独 13 秒台）をそのまま基準にする。C: 測る CI の job か、時間・命令数を `cargo test` で assert する test を足す。根拠: A は機械に依らず再現でき（原則 9）、kamonabe の計測（12.6〜13.4 秒 → 目安 13 秒台）は比で 1.10 倍前後に当たる。B は機械と負荷で値が変わり、実装役・レビュー役の手元で確かめられない。C は `.github/` が凍結されていて job を足せず、壁時計の assert は揺れて CI を不安定にする（命令数の assert は valgrind を CI に要る）。マニフェストに反しうる選択肢: なし。

- **決定記録（判断役が選択（PR #616）。Q1=A・Q2=A）**:
  - **Q1（固定費を下げる手をどこまでにするか）= A**: opcode の集合・compiler の出力・verifier・yield 可能点の side table は変えず、2 つの opcode の実行・命令ごとの共通処理・heap の会計の内部だけを軽くする。受入基準の時間に届かなければ、実装役は数値を添えて止まり `needs-design` issue に判断の候補を書く。理由: A は vm-parity-for-iter-peak-heap の Q3=A（PR #596）の課金の点の形と一貫し、変更が小さく（原則 8）、tree と VM の一致を確かめ直す範囲が HSC-AT-01・02 に収まる（原則 9、トレードオフの表の「一貫した意味論 ＞ backend 固有の最適化」）。届かないときは計測に基づいて B を判断し直せる（原則 9）。採らなかった案: B（反しはしないが、yield 可能点の要素の置き場所と verifier の規則を変えるので、slice fuel・audit drain queue の判定点が tree と揃い続けるかの確かめが広がる。A で届かないという数値が出る前に広げる根拠が無い）、C（heap の peak と `BudgetCharged` の `charge_count` が tree と離れ、原則 5 に反しうる。issue #615 の「観測値は変えない」にも反する）。
  - **Q2（「#607 の前と同じくらい」を受入基準でどう測るか）= A**: 上の「時間の測り方」の手順で、同じ機械で `a206844` と比べた比（計装ビルドの f1 の VM の 1 本の中央値が 1.10 倍以内、callgrind の命令数が f1 で +10%・`cli_default_budget` で +5% 以内）と、4 本同時の最も遅い 1 本が 20 秒未満、CI の `Coverage` の成功（再実行で通したものは数えない）を確かめ、実装 PR 本文に貼る（HSC-AT-04・05）。理由: 比と固定した手順は機械に依らず実装役・レビュー役が再現でき（原則 9、表の「再現可能な検証 ＞ 根拠のない性能の主張」）、issue #615 の「時間の測り方も受入基準に含める」「テストを緩めない」を満たす。issue の目安（12.6〜13.4 秒 → 13 秒台）は比 1.10 倍前後に当たり、4 本同時と CI の `Coverage` で実際に落ちた条件も押さえる。採らなかった案: B（絶対値は機械と負荷で変わり、kamonabe の手元以外で確かめられない）、C（`.github/` は凍結（loop-guard §3）で job を足せず、壁時計の assert は CI を揺らし、命令数の assert は CI に valgrind が要る）。
- **決定記録（判断役が選択（PR #616）。レビュー `9d4d34c` の指摘 1、Q3=A）**: HSC-AT-05 の 4 本同時の条件を、絶対値（30 秒の 2/3 の 20 秒未満）から、同じ機械で測った `a206844` の 4 本同時の最も遅い 1 本との比（1.10 倍以内）に置き換え、「時間の測り方」(2) に `a206844` でも 4 本同時を測ることを書いた。上の Q2=A の決定記録の「4 本同時の最も遅い 1 本が 20 秒未満」は、この比に置き換わる。理由: 20 秒の絶対値は、issue #615 の kamonabe の計測（#607 の後で 4 本同時 19.9 秒）では main のままでも満たして何も確かめず、遅い機械では比を満たしても落ちる。比は Q2=A（同じ機械で `a206844` と比べる。絶対値の B を外した）と一貫し、実際に CI で落ちた並列の負荷の条件を、どの機械でも実装役・レビュー役が確かめられる形で残す（原則 9、トレードオフの表の「再現可能な検証 ＞ 根拠のない性能・安全性の主張」）。`DEFAULT_TIMEOUT` と 2 つの test は触らない。採らなかった案: B（4 本同時の条件を外し CI の `Coverage` の成功で押さえる。#607 の後でも約 290 回のうち 2 回しか落ちておらず、1 回の成功では余裕が戻った裏付けとして弱い）、C（20 秒を残し測る機械のコア数を固定する。機械の速さは固定されず、基準の機械では main のままでも満たしうる点が残り、Q2 で B を外した理由と食い違う）。
- **決定記録（判断役が選択（PR #616）。Gemini 対応 G1、Q1=A。この小節の上の Q1〜Q3 とは別の番号）**: HSC-AT-01 の監査付きのケースを、tree と VM は既存の `comparable_audit`（`HeapBytes` の `BudgetCharged` を除く）で比べ、`HeapBytes` の 4 つの field（`charge_count`・`released_delta`・`usage_after`・`peak_after`）と列の中の位置は VM の実装の前（main）の raw 列と exact に一致すること（期待値は数値で持つ）に書き直した。理由: (1) 前の文面（`HeapBytes` を tree と VM で一致させる）は、audit-vm-triple-a の決定記録 Q1=A（PR #531。`HeapBytes` は engine 間で比べず、`tests/vm_parity.rs` に監査の軸を足すときも同じ除外を基準にする）と `tests/vm_parity.rs` の `comparable_audit`、冒頭の逸脱一覧（`HeapBytes` の `BudgetCharged` は tree と一致しない。§15.5）と食い違い、満たせなかった。A は既存の決定を動かさずにこれを解く。(2) この小節の「変えないもの」に挙げた 4 つの field と event の件数・中身・順を、VM の実装の前後で直接確かめる（原則 9、トレードオフの表の「再現可能な検証 ＞ 根拠のない性能・安全性の主張」。最適化で資源消費の観測値を変えない点は原則 5、監査の event を保つ点は原則 7）。(3) HSC-AT-02 の「実装の前の main で流した値を数値で持つ」と検証の形が揃う。採らなかった案: B（HSC-AT-01 から `HeapBytes` の比較を外し HSC-AT-02 に任せる。HSC-AT-02 は live・peak・`charge_count` しか見ず、`released_delta`・`usage_after`・`peak_after` と event の位置が受入基準から外れる。原則 9）、C（基準のケースとの差で比べる。event の数と構造が engine ごとに違い、差の定義が定まらず再現できる形で書けない。原則 9。audit-vm-triple-a Q1=A の「engine 間で比べない」とも向きが合わない）。

- **実装の結果（実装 PR #621。小節の上の本文は設計時点の記録のまま）**: Q1=A の範囲（opcode の集合・compiler の出力・verifier・yield 可能点の side table は変えない）で届いた。手を入れたのは、`Vm::run_frames_loop` の 1 命令の周（frame と行番号を `Result` を介さずに 1 回で引く、yield 可能点の列を引く経路が無いときは `yield_point_boundary` を呼ばない、`HeapFrameEnter`・`HeapFrameExit` を命令を複製せず `dispatch` に回さずに実行する、後始末（error の配送・到着の記録・watchdog の (W1)）を 1 つの関数にまとめ closure を通さない）、`surface_pending_heap_stop`（保留が無ければ `ControlStop` を `take` で動かさない）、`release_heap_scope`（binding の無い frame は走査しない）、`BudgetLedger::release_heap`（台帳の borrow を 1 回にする）。accumulator の引き方は変えていない。測った機械は 4 コア（設計の「時間の測り方」の手順どおり）。
  - HSC-AT-04（callgrind、debug、`TSUMUGI_MAX_STEPS=1000000`）: f1 は `a206844` 3,371,754,787 → main（`aaa9d63`）4,587,756,981 → PR 3,164,424,664（`a206844` 比 0.938）。`cli_default_budget` は 4,008,233,364 → 4,200,266,870 → 3,173,017,271（同 0.792）。
  - HSC-AT-05（計装ビルド、f1 の VM、5 回の中央値と 4 本同時の最も遅い 1 本、3 つの commit を続けて測った）: `a206844` 14.47 秒・15.80 秒、main 20.75 秒・21.72 秒、PR 15.53 秒・16.93 秒。PR の比は 1 本が 1.074 倍、4 本同時が 1.072 倍（どちらも 1.10 倍以内）。
- **後のスライスによる固定値の更新（経緯の記録。小節の上の本文と「変えないもの」はこのスライスの時点の記録のまま）**: fix-heap-charge-audit-notify（heap の確保・解放を全経路で `BudgetCharged` の accumulator へ通知する）で、HSC-AT-02 の `src/vm.rs` の `hsc_at_02_scope_charge_points_unchanged` が固定する HeapBytes の `charge_count`・`released_delta` と、HSC-AT-01 の `tests/vm_parity.rs` の `HEAP_COST_VM_RAW` が固定する HeapBytes の `charge_count`・`released_delta`・`usage_after` を、通知の変更の結果の値に直す（live・peak・fuel・event の位置・件数・`peak_after` は変えず、比較は exact のまま）。判断役が選択（issue #662、Q1=A）。更新前後の値は、そのスライスの実装 PR 本文と各テストの doc に残る。

#### vm-parity-binding-journal-heap 実装スライス（VM も REPL・context の間、トップレベル・self-binding・引数・関数の本体の直下の binding と呼び出しの入口の捕捉した名前の rollback journal entry を tree と同じ鍵・点・量で heap に課金する）

> 状態: **未実装**（設計のみ）。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。vm-parity-binding-slot-heap の決定記録 Q1=A（PR #608）で足したスライスで、冒頭の逸脱一覧の「VM は、REPL・`ExecutionContext` の journal を張っている間、トップレベル・self-binding・引数・関数の本体の直下の binding の rollback journal entry … を heap に課金しない」の行を消す。issue #614 の Q1=A で、vm-parity-binding-slot-heap の BSH-AT-02 の後半（slice fuel の yield をまたぐ `live_heap_bytes` の tree との比較）をこのスライスの受入基準に持つ。§6.7 のフェーズのスライスで、§14.1 の上限は当てず 1 回の実装（§14.3 の 90 分、実装役は Opus）に収める。needs-design issue #633 の判断（Q1=A・Q2=A・Q3=A）の反映として、末尾の「名前の列と closure ごとの集合の課金の再設計」が下の実装範囲・範囲外・変えないもの・受入基準・触る trust boundary と脅威・想定の変更規模の一部を置き換える（両方に書いた項目は再設計の側が正）。

設計時点（main `0d949be`）の事実（設計役がコードを読んで確かめた。観測用の test は足していない。差の量は vm-parity-binding-slot-heap の小節の観測の表と「実装中に分かった事実（needs-design issue #614 …）」による）:

- tree（`src/env.rs`・`src/eval.rs`）: journal を張っている間（REPL の入力と context の execution。`Env::begin_submission` から commit・rollback まで）、`Env::set` と `Env::set_shared` は `journal_scope_entry` で鍵 `(scope の番号, 名前)` がその submission でまだ記録されていなければ rollback journal entry（`heap_size::rollback_journal_entry(0)`、48）を 1 回課金し、鍵を `seen_scope_entries` に記録して submission の終わりまで持つ。`Env::set` は cell（32）を先に、entry を後に課金する。entry の課金で上限を超えたら、作った cell を捨て（32 が戻る）、鍵を記録せずに失敗する。`set_shared` は cell を作らず entry だけを課金する。鍵は scope が畳まれた後も submission の終わりまで残るので、同じ深さで別の関数を呼んでも、同じ名前なら 2 回目は課金しない。
- tree の呼び出しの入口（`bind_user_call`）は、`push_call_frame` の後に (1) 定義の時点の捕捉（`Value::Fn` の `captured`。関数の値を作るときの `capture_referenced(referenced_names(body))`、つまり本体（入れ子の本体を含む）が参照する名前のうち、定義の時点で `visible_scopes`（その時点の call frame の scope 群とトップレベルの scope）に cell があったもの）を `set_shared`、(2) 名前付きの関数（`<lambda>` でないもの）は self-binding を `set`、(3) 引数を順に `set` する。どれも同じ呼び出しの scope の番号の鍵で、捕捉した名前と同じ名前の self-binding・引数・本体の直下の `let` は鍵が同じなので entry を 2 回課金しない。超過のときは `pop_call_frame` して呼び出しの line で失敗し、それまでに課金した entry は journal に残る（submission の終わりに戻る）。
- tree のトップレベルの binding（`let`・トップレベルの `fn` の定義・再宣言）は鍵 `(0, 名前)`。関数の本体の直下の `let`・`fn` は鍵 `(呼び出しの scope の番号, 名前)`。
- VM（`src/vm.rs`）: block の中の binding の entry は vm-parity-for-iter-peak-heap（issue #599 の Q1=A）で `charge_heap_binding` が課金している（鍵は `ReplStackCheckpoint::scope_entry_keys`、tree の scope の番号は「call frame の数 − 1 + 呼び出しの単位でない heap の frame の数」）。同じ関数は本体の直下（`heap_scopes` の最も内側が呼び出しの単位の frame）では entry を課金しない（vm-parity-binding-slot-heap の決定記録 Q1=A）。`RegisterGlobal` と `charge_call_bindings`（self-binding・引数）は cell の 32 だけを課金し、entry を課金しない。
- VM はトップレベルの binding を名前（`globals`）で引くので、トップレベルで定義した関数の upvalue にトップレベルの binding は入らない。また upvalue は compiler が外側の関数の local に解決した名前だけで、本体の中で宣言する名前（tree では外側に同じ名前があれば捕捉する）を含まない。このため VM は tree の (1) の名前の集合を持っていない。`Value::VmFn` は `header: Rc<FnHeader>`（`FnHeader = Tracked<()>`。closure ごとに `MakeClosure` で 1 つ作る）を持ち、tree の `Value::Fn` も同じ型の header を持つ。
- slice fuel の yield は `audit_slice_fuel` を設定した Engine の run の経路にだけあり、FIH-AT-03（`src/embedding.rs` の `fih_at_03_scope_heap_across_slice_yields_matches_tree`。`slice_side` → `ExecutionContext::new` → `Engine::run`）の組み立ては journal を張った経路である。issue #614 の観測では、この組み立てで引数を持つ関数の本体の途中に yield を起こすと、cell は一致し、tree だけが entry（引数の分の +48 など）を余分に持つ。

割り方: 分けずに 1 本にする。課金の点は tree の `journal_scope_entry` を呼ぶ 4 つの経路（トップレベルの `set`・呼び出しの入口の `set_shared`・self-binding と引数の `set`・本体の直下の `set`）で、うち 3 つは VM がすでに cell の 32 を課金している点（`RegisterGlobal`・`charge_call_bindings`・`charge_heap_binding`）に entry の課金を足すだけで、鍵の集合と課金の順・超過の扱いは block の中の binding（issue #599 の Q1=A）の仕組みを使い回す。新しく作るのは `set_shared` の名前の集合（定義の時点の捕捉）だけで、これは issue #614 の Q1=A の受入基準（引数を持つ関数の本体の途中の yield）でも、関数が外の名前を参照すると tree の側に必ず現れるので、分けると前半のスライスの gate の case から「外の名前を参照する関数」を外す必要が出て、残る差が見えにくくなる。量は下の「想定の変更規模」で 1 回に収まる。

- **実装範囲**（判断の候補 Q1〜Q4 は判断役が選択（PR #631）Q1=A・Q2=A・Q3=A・Q4=A。下の決定記録）:
  - **トップレベルの binding の entry（VM）**: VM の REPL・`ExecutionContext` の journal を張っている間（`repl_stack_checkpoint` があるあいだ。tree の `Env` の journal と同じ期間）、`RegisterGlobal`（トップレベルの `let`・`fn` の定義・再宣言）で cell の 32 を課金した後に、鍵 `(0, 名前)` がその submission でまだ記録されていなければ entry（48）を 1 回課金して鍵を `scope_entry_keys` に記録する。
  - **呼び出しの単位の binding の entry（VM）**: `charge_call_bindings`（call frame を積む唯一の経路 `push_call_frame` から呼ばれ、`Call`・callback の呼び出しのどちらの入口も通る。今 self-binding と引数の 32 を課金している処理）で、tree の `bind_user_call` と同じ順に、(1) 下の「定義の時点の捕捉の名前の集合」の名前ごとに entry だけ、(2) self-binding（名前付きの関数だけ）、(3) 引数を順に、それぞれ cell の 32 を先に、鍵 `(呼び出しの scope の番号, 名前)` が未記録なら entry を後に課金する。呼び出しの scope の番号は block の中の binding と同じ式（call frame を積んだ後の「call frame の数 − 1 + 呼び出しの単位でない heap の frame の数」）。`charge_heap_binding` の本体の直下の除外（`body_direct`）を外し、本体の直下の `let`・`fn` も同じ鍵で entry を課金する。名前は VM の関数の値の `name`・`params` と、本体の直下の `HeapBinding` が持つ名前を使う。
  - **定義の時点の捕捉の名前の集合（VM）**: compiler は関数の prototype を作るとき、本体について tree と同じ `ast::referenced_names` で名前の集合を作り、関数の本体の `Chunk` に名前の列（重複なし・決まった順）として持たせる（置き場所は vm-parity-binding-slot-heap の決定記録 Q1=A（issue #628）の同じ名前の対の列と同じ考え方。`FunctionPrototype` と `Value::VmFn` には field を足さない）。`MakeClosure` は、journal を張っている間だけ、この列のうち定義の時点で tree の `visible_scopes` に cell がある名前、つまり (a) compiler がその定義の点で外側の関数（トップレベルの block を含む）の local に解決できる名前、(b) 今の call frame の関数の値が持つ定義の時点の集合に入っている名前（tree では呼び出しの scope に `set_shared` されて見える）、(c) その時点で `globals` に登録済みの名前、のどれかに当たるものを選び、closure ごとの集合として持つ（置き場所は Q1=A: closure ごとに `MakeClosure` で 1 つ作る header の `Rc` の中。`Value::VmFn` の `header` の field の型を、課金の token と名前の集合（chunk の名前の列の添字の部分集合）を持つ VM 用の型に替え、tree の `Value::Fn` の header は変えない。`Value::VmFn` の field の数は変えず、`header` は `Rc` のままなので `Value` の大きさも変わらない。上の「`FunctionPrototype` と `Value::VmFn` には field を足さない」はこの意味で、`header` の型が変わることと食い違わない）。(a) の区別は compiler が列の要素ごとに印として持たせ、実行時に名前の探索をしない。(b) の判定の材料と仕方（Q3=A）: `push_call_frame` で、呼ばれた関数の値の header（Q1=A）が持つ集合を `CallFrame` に `Rc::clone` で 1 つ持たせる（トップレベルの root frame は持たない。O(1)、寿命は frame と同じ。stack の slot 0 は本体で書き換えうる self-binding なので読まない）。compiler は子の列の要素ごとに、(a) の印と並べて「親（その関数の定義を含む関数）の列の中の同じ名前の添字」（無ければ無し）を持たせる。`ast::referenced_names` は入れ子の本体を辿るので親の列は子の列の名前をすべて含み、対応は compile 時に決まる（トップレベルの chunk は列を持たないので、トップレベルで定義した関数の要素は添字を持たない）。集合は列の添字ごとの印（bit 列など）で持ち、`MakeClosure` は子の要素ごとに (a) の印、親の添字で引いた `CallFrame` の集合の印、`globals` の登録の順に見るだけで、名前の比較も探索もしない（closure の生成は子の列の長さに比例し、名前 1 つあたり定数）。親の添字は chunk に載る値なので、範囲の検査は既存の verifier の (V12)（同じ名前の対の列）と同じく `src/verifier.rs` の prototype の検査で行い（子の各要素の親の添字が親の列の長さ未満であること、列と印の長さが揃っていること）、範囲の外は `ChunkVerifyError` にして実行時に panic させない（原則 6）。VM の側も添字で引くときに範囲の外を内部エラーとして扱い、panic しない。journal を張っていないとき（`Mode::Single`・`Engine::run` の context なし）は集合を作らず、呼び出しの入口でも課金しない。VM の関数の値が journal を張っていない実行で作られて journal を張った実行で呼ばれる経路は無い（REPL と context は入力ごとに journal を張り、`Vm::run` の 1 回の実行は張らない）。実装役が、そのような経路を見つけたら止まって判断の候補を出す。
  - **鍵の持ち方（Q2=A）**: 鍵は block の中の binding と同じ `scope_entry_keys`（`(usize, String)` の hash の集合）に入れる。呼び出しの入口の 1 つの名前あたりの処理は hash の集合への 1 回の問い合わせで、名前の数に対しては期待値で定数である。ただしその 1 回は、名前の長さに比例する hash の計算と鍵の文字列の用意を含む（tree の `journal_scope_entry` も同じ点で同じことをする）。名前どうしの比較や、引数・捕捉の名前の数に比例する探索の繰り返しはしない（vm-parity-binding-slot-heap の BSH-AT-07 の向き）。kamonabe の回答（回答箱 #492 の要確認 6: A「引数 1 つあたりが定数でよい」）は vm-parity-binding-slot-heap の `Call` の引数についての回答で、このスライスの捕捉した名前に直接答えたものではない。この持ち方はその回答の向きに沿うが、根拠は回答ではなく、tree と VM の block の中の binding が同じ型の鍵で同じ問い合わせをしていることである（下の決定記録）。journal を張っていないときは問い合わせ自体をしない。
  - **課金の順と超過**: tree と同じく、cell の 32 を先に、entry の 48 を後にする。entry の課金で上限を超えたときの error（`BudgetExceeded(HeapBytes)` の resource・phase・line）と、超えた後の `live_heap_bytes` を tree と同じにする: `RegisterGlobal`・本体の直下では先に課金した 32 を戻して鍵を記録せずにその命令の line で失敗する（今の `charge_heap_binding` と同じ）。呼び出しの入口では、それまでに課金した 32 を戻して積んだ call frame を外し（今の `charge_call_bindings` の超過と同じ）、それまでに課金した entry と記録した鍵は submission の終わりまで残して、呼び出しの line で失敗する。
  - **寿命**: 課金した entry は今の `ReplStackCheckpoint::entry_tokens` に積み、commit・rollback でほかの entry と一緒に戻す（新しい戻し方は足さない）。slice fuel・audit backpressure・pause の yield と resume では、entry も呼び出しの単位の binding の 32 も持ったまま止まる。
- **範囲外**:
  - journal を張っていない実行（`Mode::Single`）の heap の会計。vm-parity-binding-slot-heap で一致しており、このスライスは変えない。
  - §5.1 の表・`HEAP_ACCOUNTING_REVISION`・tree の会計。VM の closure ごとの名前の集合（Q1）と chunk の名前の列は heap の課金に含めない（上限は下の「触る trust boundary と脅威」）。
  - 既知の差分一覧の項目（`KNOWN_DIFFS` は 0 件のまま）。逸脱一覧の上の行のほかの行。
- **変えないもの**: tree の会計と挙動、VM の値・出力・error・fuel、`Mode::Single` の heap の値、公開 API の振る舞い。`pub enum Value` の `VmFn` の `header` の field の型は Q1=A で VM 用の型に替わるが、`Value` の大きさ・variant・field の並びは変えず、埋め込み側が `VmFn` の値を作ったり header を読んだりする口は今も無い（`FnHeader` を使う tree の `Value::Fn` は変えない）。
- **受入基準**（ID と確かめ方）:
  - **BJH-AT-01（トップレベル・self-binding・引数・本体の直下の entry）**: `tests/vm_parity.rs` に、vm-parity-binding-slot-heap の `binding/` の case (1)〜(11) と同じ形の入力の列を `Mode::Repl` と `Mode::Context(Plain)` で流す case 群（名前の接頭辞 `binding_journal/`）を足し、peak を含む全軸で tree と一致する（`KNOWN_DIFFS` に項目を足さない）。列には、vm-parity-binding-slot-heap の小節の観測の表の REPL・context の行（`let a = 1` / `let b = 2`、前の入力の `fn g(p) let q = p return q end` を呼ぶ）、同じ入力の中で同じトップレベルの名前を 2 回以上宣言するもの、同じ深さで別の関数を 2 回呼ぶもの（同じ鍵を 2 回課金しない）、`if` の中から関数を呼ぶもの（scope の番号がずれる）、再帰、`map`・`filter`・`each` の callback、self-binding と同じ名前の引数、error で終わる入力とその次の入力を含める。
  - **BJH-AT-02（呼び出しの入口の捕捉した名前の entry）**: 同じ `binding_journal/` に、定義の時点の捕捉の名前の集合が tree と一致することを heap の軸で見る case を足し、`Mode::Repl`・`Mode::Context(Plain)` で全軸一致する: (1) トップレベルで定義した関数が、定義の前に宣言したトップレベルの名前と、定義の後に宣言したトップレベルの名前を参照する（後者は捕捉されない）、(2) 前の入力で定義した関数を次の入力で呼ぶ・前の入力の binding を参照する関数を定義する、(3) 関数の中で定義した関数（名前付き・lambda）が、外側の引数・本体の直下の `let`・block の中の `let`・外側の関数が捕捉した名前を参照する、(4) 捕捉した名前と同じ名前の引数・本体の直下の `let`（鍵が同じ）、(5) 定義の時点の自分の名前を参照する再帰（最初の定義と再定義）、(6) 本体の中で宣言するだけの名前が外側にもある（tree は捕捉する）、(7) 代入と添字の代入だけで参照する名前、f-string の中の名前、(8) 名前付きの関数の本体で自分の名前に代入した（`g = 1` の形）後に closure を作り、その closure が外側の関数が捕捉した名前を参照する（Q3=A）。
  - **BJH-AT-03（slice fuel の yield をまたぐ live。issue #614 の Q1=A）**: `src/embedding.rs` の crate 内の test で、FIH-AT-03 と同じ組み立て（`slice_side` → `ExecutionContext::new` → `Engine::run`、強制 yield・slice 2・slice 5）で、引数を持つ関数の本体の途中に slice fuel の yield を起こして resume する実行の、基準の yield 以降の各 yield の時点の `live_heap_bytes` と `peak_heap_bytes` の、基準の yield の時点の `live_heap_bytes` との差（FIH-AT-03 の `heap_trace` と同じく、live・peak のどちらも基準の時点の live を引く）が tree と一致する（Q4=A）。基準の yield は「最初の呼び出しの前のトップレベルの yield（source の関数の値をすべて作った後）」とする。理由: 関数の値の header の課金は §5.1 の function instance の大きさ（tree は `64 + 16×captured`、VM は `48 + 16×upvalue`）で tree と VM で違い、§5.1 の表はこのスライスの範囲外なので、基準の後に関数の値を作ると journal entry と無関係なこの差が比べる差に入る。source の制約: 名前付きの関数（引数 1 つ以上・本体の直下の `let`）、lambda（引数あり）、再帰（段ごとの引数）、callback（`map` の引数あり）、外の名前を参照する関数（BJH-AT-02 の捕捉の entry を持つ）の関数の値はすべて基準の yield より前のトップレベルで作り、基準の後に新しい関数の値を作らない（callback には前に作った関数の値を渡し、本体の中で closure を作らない）。test は、基準の yield が来ること（基準より後に yield が 2 つ以上あること）と、基準の時点で source の関数の値をすべて作り終えていること（基準の後の呼び出しの中に関数の値を作る式が無い source であること）を確かめる。少なくとも 1 つの yield の時点で、基準との差に呼び出しの単位の binding の 32 と entry の 48 が入っていること（関数の本体の途中で持ったまま止まっていること）も確かめる。基準の後に関数の値を作る経路（呼び出しの中の closure の生成）は BJH-AT-03 では見ず、その捕捉の集合と entry は BJH-AT-02 が見る。この形で FIH-AT-03 と同じ組み立てに合わないと実装役が分かったら（例: 基準の yield を一意に取り出せない）、止まって判断の候補を出す。
  - **BJH-AT-04（超過）**: `tests/vm_parity.rs` で、`Mode::Repl`・`Mode::Context(Plain)` の heap の上限を、(1) トップレベルの `let` の entry、(2) 呼び出しの入口の捕捉した名前の entry、(3) 引数の entry、(4) 本体の直下の `let` の entry のちょうどで超える値にした入力（上限は tree の観測から決める）で、error の種類・resource・line、その入力の後の `live_heap_bytes`・committed、次の入力の結果が tree と一致する。
  - **BJH-AT-05（REPL・context の寿命の peak と既存の test）**: vm-parity-binding-slot-heap の BSH-AT-03 の専用の test（`bsh_at_03_repl_and_context_binding_lifetime`）の入力の列で、入力ごとの `peak_heap_bytes` も tree と一致することを確かめる（BSH-AT-03 は live と committed だけを比べていた）。あわせて、crate 内の `#[cfg(test)]` の test で、compiler が関数の本体の `Chunk` に作る名前の列が `ast::referenced_names` と同じ集合で、(a) の印が外側の local に解決できる名前にだけ立つこと、入れ子の関数の列の要素ごとの親の添字が親の列の同じ名前を指すこと（トップレベルで定義した関数では添字を持たないこと）、verifier が範囲の外の親の添字と長さの揃わない列を拒否することを確かめる（Q3=A）。既存の test（FIH-AT-03・BSH-AT-01〜07・監査の test）がそのまま緑である。`src/vm.rs` の呼び出しの入口の処理と `MakeClosure` の集合の選び出しに、名前どうしの比較と、引数・捕捉の名前の数に比例する探索の繰り返しが無いことを PR 本文に書く（コードの該当箇所を示す。Q3=A）。
- **done PR で行う逸脱一覧の更新**: 冒頭の逸脱一覧の「VM は、REPL・`ExecutionContext` の journal を張っている間、トップレベル・self-binding・引数・関数の本体の直下の binding の rollback journal entry …」の行（slice fuel の yield の時点の比較の未検証の記述を含む）を消す。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B1〜B6 のどの境界も動かさない（VM の内部の heap の会計と、compiler が関数の本体の chunk に持たせる名前の列だけで、capability・host function・audit sink の口と OS の境界は変えない。compiler の変更は B1 の口と扱いを変えない）。触る脅威は TM-005（CPU の占有。呼び出しの入口と closure の生成の処理を名前 1 つあたり定数にし、journal を張っていない実行では足さない向きで、BJH-AT-05 の PR 本文の記述と既存の TM-AT-05 で確かめる）と TM-006（memory の枯渇。VM が journal entry を heap の予算の外で持たない向きで、BJH-AT-01〜04 で量と寿命と超過を確かめる。chunk の名前の列は本体の参照する名前の数以下で source の大きさに比例し、closure ごとの集合はその部分集合で、closure の header（課金済み）1 つにつき 1 つしか作らない）と TM-017（backend 差。同じ入力の列の heap の peak・live と、それに乗る上限の判定が backend で変わらない向きで、BJH-AT-01・02・04 を `tests/vm_parity.rs` の gate に載せる）。B5 の audit sink は、VM の課金が `HeapBytes` の `BudgetCharged` の accumulator に入るが、比較の除外と queue の判定の規則（§7.3 の heap の例外）は変えず、既存の監査の test と BJH-AT-03 がそのまま緑であることで確かめる。
- **想定の変更規模**: `src/` 約 200〜420 行（compiler の名前の列と (a) の印 30〜60、親の列の添字の対応表 20〜40、verifier の親の添字の検査 10〜20、`MakeClosure` の集合の選び出しと置き場所 30〜70、`CallFrame` の集合の field と `push_call_frame` での受け渡し 10〜30、`RegisterGlobal`・`charge_call_bindings`・`charge_heap_binding` の entry の課金と超過 50〜120、doc comment 30〜50）。test は約 280〜500 行（`tests/vm_parity.rs` の `binding_journal/` の case 群と BJH-AT-04 150〜250、`src/embedding.rs` の BJH-AT-03 60〜120、BJH-AT-05 の拡張と compiler・verifier の test 70〜130）。触る仕組みは VM の binding の heap の会計 1 つ（vm-parity-binding-slot-heap の課金点と、issue #599 の Q1=A の鍵の集合を広げる）、受入基準は 5 項目。§6.7 のとおり §14.1 の上限は当てない。90 分に収まる根拠: 4 つの課金点のうち 3 つは VM がすでに cell を課金している点で、鍵の式・課金の順・超過の扱いは `charge_heap_binding` の既存の処理をそのまま使える。新しい仕組みは名前の列（tree の `referenced_names` を使い回す）と親の添字の対応表（同じ名前の対の列（issue #628 の Q1=A）と verifier の (V12) の形を使い回す）、closure ごとの集合の選び出しだけである。test の組み立ては `binding/` の case・FIH-AT-03・BSH-AT-03 の既存の形を使う。
- **決定記録（判断役が選択（PR #631）。Q1=A・Q2=A・Q3=A・Q4=A）**: 設計役が設計 PR #631 に出した判断の候補（Q1・Q2 は https://github.com/kamonabe1927/Tsumugi/pull/631#issuecomment-7344054307 、Q3・Q4 は下）。決定 https://github.com/kamonabe1927/Tsumugi/pull/631#issuecomment-7344090104 。
  - **Q1（VM の closure ごとの定義の時点の捕捉の名前の集合をどこに持たせるか）= A**: closure ごとに 1 つ作る header の `Rc` の中に持たせる（`Value::VmFn` の `header` を VM 用の型にし、tree の `Value::Fn` の header は変えない）。理由: (1) C を外した残りの A・B はどちらも tree の `captured` と同じ名前の集合を持てるので原則 5 を満たし、差は置き場所だけである。(2) `Value::VmFn` に field を足すと `Value` が大きくなり（issue #628 で 128 → 152 byte、範囲外の `src/eval.rs` の `StmtStep` で clippy の `large_enum_variant` が落ちた。`Value::VmFn` は今もいちばん大きい variant）、tree と VM のすべての値に効く。A は `Value` の大きさを変えず、範囲外の tree のコードに触れない（原則 8、優先順位の表「小さく監査可能な中核」。issue #628 の Q1=A と同じ向き）。(3) 集合の寿命が課金済みの header と同じになり、戻し方を足さない。集合を heap の課金に含めない点は A・B に共通で（今の `Value::VmFn` も `name`・`params` を課金せずに持つ）、量は closure 1 つにつき本体の参照する名前の数以下で source の大きさで決まる（上の TM-006）。採らなかった案: B は、マニフェストには反しないが、`Value` の大きさが変わり #628 と同じ波及が起きうり、#628 の決定と一貫しない。C（集合を持たず呼び出しの入口で今見える名前を数える）は、定義の後に宣言したトップレベルの名前の entry を VM だけが課金し、同じ入力で peak と `BudgetExceeded(HeapBytes)` の判定が backend で変わる差を意図して残すので、マニフェストに反しうる（原則 5）。BJH-AT-02 の (1) も満たせない。
  - **Q2（呼び出しの入口の entry の鍵をどう持つか）= A**: block の中の binding と同じ `ReplStackCheckpoint::scope_entry_keys`（`(usize, String)` の hash の集合）に入れる。理由: (1) tree の `journal_scope_entry`（`src/env.rs`。`seen_scope_entries: HashSet<(usize, String)>`）と VM の `charge_heap_binding`（issue #599 の Q1=A）が同じ型の鍵を使っており、同じ集合に入れれば、捕捉した名前・self-binding・引数・本体の直下の `let` が同じ鍵なら 1 回だけ課金するという tree の規則が 1 か所で成り立ち、鍵の数え方が 2 系統に割れない（原則 5・8）。(2) 1 名前あたりの処理は hash の集合への 1 回の問い合わせ（名前の長さに比例する hash と鍵の文字列の用意を含む。tree も同じ）で、名前どうしの比較や名前の数に比例する探索の繰り返しが無い。(3) 新しい仕組みを足さず、BJH-AT-01・02・04 の gate でそのまま確かめられる（原則 9）。kamonabe の回答（回答箱 #492 の要確認 6: A）は vm-parity-binding-slot-heap の `Call` の引数についての回答で、この選択はその向きに沿うという位置づけにとどめ、根拠にはしない。採らなかった案: B（名前を整数の id にし、REPL の入力をまたいで id を保つ表を VM に持つ）は、マニフェストには反しないが、新しい仕組みと block の中の binding の鍵の持ち方（#599 の Q1=A）の書き換えが要り、得るものは文字列の hash を避ける速さだけである（優先順位の表は「小さく監査可能な中核」「一貫した意味論」を速さより先に置く）。必要になれば計測を添えて別のスライスにできる。
  - **Q3（`MakeClosure` で今の関数が定義の時点で捕捉した名前の集合をどこから引き、子の名前の列の要素をどう照らすか。レビュー `e4b099f` の指摘 1）= A**: 判断役が選択（PR #631）。候補 https://github.com/kamonabe1927/Tsumugi/pull/631#issuecomment-7344227916 、決定 https://github.com/kamonabe1927/Tsumugi/pull/631#issuecomment-7344249020 。(i) `push_call_frame` で呼ばれた関数の header の集合を `CallFrame` に `Rc::clone` で持たせ（root frame は持たない）、(ii) compiler が子の列の要素ごとに親の列の同じ名前の添字を持たせ、集合は添字ごとの印で持ち、実行時は添字で引くだけにする（上の実装範囲）。理由: (1) (i) を frame に持たせるので、self-binding を書き換えた後に作る closure でも tree と同じ集合になる（tree は `bind_user_call` で捕捉を呼び出しの scope に `set_shared` し、その後の代入で消えない）（原則 5）。(2) Q1=A の決定記録の「chunk の名前の列の添字の部分集合」をそのまま使う。(3) `ast::referenced_names` は入れ子の `FnDef`・`Lambda` の本体と名前・引数を辿るので、親の列は子の列の名前をすべて含み、対応は compile 時に必ず決まる。(4) 実行時は名前を比べず探索もせず、closure の生成は子の列の長さに比例し、最悪時の負荷が期待値でなく確定の定数になる（原則 1、優先順位の表「制御可能な最悪時負荷」）。compile 時に決めた対応を chunk に持たせる形は issue #628 の Q1=A と同じで、BJH-AT-05 の compiler の test で確かめられる（原則 9）。採らなかった案: B（stack の slot 0 から読む）は、slot 0 が本体で書き換えうる self-binding で、`g = 1` の後に作る closure で判定が崩れ、peak と `BudgetExceeded(HeapBytes)` の判定が backend で変わるので、マニフェストに反しうる（原則 5）。C（親の集合を名前の hash の集合で持つ）は、マニフェストには反しないが、Q1=A で決めた集合の表し方（添字の部分集合）と食い違い、closure ごとに文字列の複製と hash が要る。D（名前の線形の比較）は、1 つの `MakeClosure` の重さが子と親の名前の数の積になり、払った fuel に比例しない最悪時の負荷を作るので、マニフェストに反しうる（原則 1・3）。
  - **Q4（BJH-AT-03 で関数の値の header の tree と VM の差を比べる差に入れないために、基準の yield と source の組み方をどう決めるか。2 周目のレビュー `2865083` の指摘 1）= A**: 判断役が選択（PR #631）。候補 https://github.com/kamonabe1927/Tsumugi/pull/631#issuecomment-7344366172 、決定 https://github.com/kamonabe1927/Tsumugi/pull/631#issuecomment-7344387939 。基準を「最初の呼び出しの前のトップレベルの yield（source の関数の値をすべて作った後）」に置き、source の関数の値はすべて基準より前に作り、基準の後に作らない（上の BJH-AT-03）。理由: 関数の値の header は tree が `heap_size::tree_function(captured) = 64 + 16×captured`（`src/budget.rs`、`src/eval.rs` の `new_fn_header`）、VM が `vm_function(upvalue) = 48 + 16×upvalue`（`MakeClosure`）で、tree は定義の時点で見えるトップレベルの名前も captured に数えるので差は少なくとも 16 あり、§5.1 の表はこのスライスの範囲外である。A にすれば比べる量が journal entry と呼び出しの単位の binding の課金だけになり、issue #614 の Q1=A の要求をそのまま満たし、比べる相手は tree の観測のままである。FIH-AT-03 と `tests/vm_parity.rs` の `scope_cases`（function instance の大きさの差を差に入れない組み立て）とも一貫する（原則 9、優先順位の表「再現可能な検証」）。採らなかった案: B（基準は最初の yield のまま、比べる yield を最初の呼び出しの前の yield 以降に限る）は、マニフェストには反しないが、A と中身が同じで基準が 2 段になり複雑になるだけで、source の制約も結局要る。C（header の差を期待値の側で引く）は、マニフェストに反するとまでは言えないが、期待値が tree と VM の課金の式と捕捉の数え方を持つことになり、比べる相手が tree の観測でなくなる。補正の中に journal entry（48）や cell（32）の数え違いが隠れうるので、issue #614 の Q1 で C を外したのと同じ理由で検証の質が下がる（原則 9）。

##### 名前の列と closure ごとの集合の課金の再設計（main `08d4d5a`。needs-design issue #633 の判断 Q1=A・Q2=A・Q3=A の反映）

上の設計（PR #631）で出した実装 PR #632（head `23ad58f`、ブランチ `feat/vm-parity-binding-journal-heap`）は、審査（manifesto-gate `23ad58f`、https://github.com/kamonabe1927/Tsumugi/pull/632#issuecomment-7347960975 ）で原則 1・3・9 と優先順位の表「制御可能な最悪時負荷」の疑いが出て閉じた（loop-guard §4.3。issue #633）。判断役が issue #633 の判断の候補（https://github.com/kamonabe1927/Tsumugi/issues/633 の 1 件目のコメント）から Q1=A・Q2=A・Q3=A を選んだ（「直せる疑い」。決定は同じ issue の 2 件目のコメント）。この小節は、その反映として上の実装範囲・範囲外・変えないもの・受入基準・触る trust boundary と脅威・想定の変更規模の一部を置き換える（置き換えない項目は上のまま）。

設計時点の事実（閉じた PR #632 の head `23ad58f` のコードを読み、設計役が一時的な test で数えた。test は commit していない）:

- compile: `Compiler::child_capture_names`（`src/compiler.rs`）は `FnDef`・`Lambda` ごとに `ast::referenced_names(body)`（入れ子の本体も辿る）を作り直し、名前を `String` で写して子の `Chunk::capture_names` に持たせる。列の要素の総数は「名前の数 × 入れ子の深さ」で、compile の仕事も同じ倍率である。`heap_size::bytecode_chunk` の 4 項にも `SideTableBudget`（yield 点と飛び元だけを数える）にも入らず、journal の有無によらず作る。
- 審査の再現の形（200 段の入れ子の関数の最も内側の本体が 20,000 個の名前を参照する。設計役は `fn f0()` … `fn f199()` の入れ子の最も内側を `return [v0, v1, …, v19999]` にした source 151,588 byte で数えた）: 全 chunk の列の要素の合計は 4,019,900（`String` の中身だけで約 118 MB、課金 0）。同じ形を小さくした 64 段 × 500 名前（source 3,720 byte）は 34,016 要素である。opcode は 61,005、yield 点は 402。列の要素の数は `ast::referenced_names` の集合の大きさで決まるので、下の再設計でも変わらない。変わるのは、要素が固定長になり、すべてが課金と compile の上限に入ることである。
- 実行時: `VmFnHeader = Tracked<Rc<[bool]>>`（`src/value.rs`）は、journal を張っている間 `MakeClosure`（`select_captured_names`、`src/vm.rs`）が closure ごとに本体の列と同じ長さの集合を作るが、header の課金は `48 + 16×upvalue` のままで、集合は課金しない。
- VM の chunk を作る本番の compile の経路は、CLI の script（`src/main.rs` の `compile_limited`）、CLI の REPL（同 `compile_repl_line_limited`）、`ExecutionContext` の実行（`src/embedding.rs` の `compile_repl_line_limited`）の 3 つで、どれも上限つきである（main `08d4d5a`）。上限の無い `Compiler::compile`・`compile_repl_line` を直接呼ぶのは test だけである。

置き換える実装範囲:

- **名前表と列の要素（Q1=A）**: compiler は 1 回の compile（`compile`・`compile_repl_line` の 1 回。子の compiler と共有する）に 1 つの名前表を持ち、列に現れる名前の文字列を表に 1 つずつ置く（同じ名前は同じ番号）。各関数の本体の chunk の列（上の「定義の時点の捕捉の名前の集合」の名前の列）の要素は、名前の番号・(a) の印・親の列の中の同じ名前の添字（無ければ無し）だけを持つ固定長の値にし、文字列を持たない。列は名前の番号の昇順で重複が無い。chunk は名前表を `Rc` で共有して持ち、呼び出しの入口は要素の名前の番号から表の文字列を引いて鍵 `(scope の番号, 名前)` を作る。
- **列の組み立て（Q1=A）**: 列は入れ子の内側から組み立て、定義ごとに `ast::referenced_names` を辿り直さない。ある定義の列は、その本体の直下の名前（入れ子の定義の名前・引数を含み、入れ子の本体の中は含まない）と、直接の子の定義の列の和で、`ast::referenced_names(body)` と同じ集合になる。親の添字は、親の列が決まった後（親の本体の compile の後）に直接の子の要素へ埋める（子の chunk は compile の間は親の compiler だけが持つ）。子の列は親の列の部分集合で同じ順に並ぶので、子の要素の親の添字は列の順に増える。(a) の印は、子の要素ごとに 1 回の問い合わせ（compiler が持つ「外側の local の名前ごとの数」の hash の表。local を積む・外すときに更新する）で決め、定義ごとに外側の local をすべて辿らない。こうして compile の仕事は列の要素の総数（課金し、上限で止める量）に比例する。
- **compile の途中の上限（Q1=A）**: 列の要素を 1 つ積むたびに、yield 点・飛び元と同じ `SideTableBudget` の単位に数え、上限を超えるなら積まずに止める（`LimitedCompileError::SideTableExceeded` → `BudgetExceeded(HeapBytes)`、`ExecutionPhase::Compile`。`requested = 16 × 超えた時点の単位の合計`。audit-vm-slice-fuel-a の決定記録 Q1=A・Q2=A（PR #576）と同じ）。上限の無い compile（test だけ）は数えない。
- **chunk の課金（Q1=A）**: `heap_size::bytecode_chunk` に「16 × 定義の時点の捕捉の名前の列の要素数」の項を足し、adopt（`charge_chunk_tree_into`）で chunk と同じ token で課金して同じ寿命で release する。列は journal の有無によらずすべての関数の本体の chunk に作るので、`Mode::Single` を含むすべての VM の実行で、名前を参照する関数を持つ source の chunk の課金値が要素の分だけ増える。名前表は課金しない（判断役が選択（PR #634）。Q2=A。下の決定記録）。表の文字列は 1 回の compile の source に現れる名前ごとに 1 つで合計は source の byte 長以下、表の寿命はその compile の chunk が 1 つでも残っている間である。長い名前 1 つは、列の要素 1 つ（16）につき名前の byte 長を課金の外に持つ（大きな文字列の定数を持つ chunk が closure に残る場合と同じ性質）。
- **closure ごとの集合（Q2=A）**: `MakeClosure` が journal を張っている間に作る集合を「印の立った要素の、本体の列の中の添字」の昇順の列（長さは捕捉した名前の数 k）にし、header と同じ課金の token に `16 × k` を足す（`Value::new_vm_fn_header` の課金を `vm_function(upvalue) + 16 × k` にする）。journal を張っていない実行では k = 0 で、header の課金は今と同じである。tree は同じ集合を `tree_function(captured) = 64 + 16 × captured` で header に課金しており、捕捉の数え方が揃えば k = captured になる。
- **(b) の判定（上の実装範囲の「今の call frame の関数の値が持つ定義の時点の集合に入っている名前」）**: `CallFrame` は今の設計どおり呼ばれた関数の header の集合を `Rc::clone` で持つ。子の要素の親の添字がその集合の列（添字の昇順で重複が無い）にあるかは、子の要素ごとに列を二分探索して判定する（判断役が選択（PR #634）。Q1=A。下の決定記録）。比べるのは整数だけで名前どうしを比べず、1 要素あたり高々 ⌈log2(k+1)⌉ 回である。k は header に 16 × k で課金されるので `max_live_heap_bytes` ÷ 16 以下（既定で係数は高々 22）で、closure の生成の仕事は「子の列の長さ × ⌈log2(k+1)⌉」に確定の上限を持つ。二分探索は列が昇順で重複しないことに依るので、`MakeClosure` が作る列がそうなっていることを BJH-AT-05 の test で確かめる。
- **verifier**: 既存の (V13) の検査を、名前の番号が名前表の長さ未満であること、列が名前の番号の昇順で重複しないこと、親の添字が親の列の長さ未満で、指す要素の名前の番号が子の要素と同じであることにする。範囲の外は `ChunkVerifyError` にし、VM の側も添字で引くときの範囲の外を内部エラーとして扱い、panic しない（原則 6）。
- **会計の版**: §5.1 の表を変えるので、`HEAP_ACCOUNTING_REVISION` を 3 に上げ、`BudgetConfig::validate` が受理する版を 3 だけにする（[実行予算・協調実行仕様](execution-control.md) §3.1 の規則。audit-vm-slice-fuel-a の決定記録 Q3=A（PR #576）と同じ扱い）。tree の課金値は変わらず、tree で変わるのは `ExecutionStarted` の `heap_accounting_revision` の値と、版 2 を指定した config が `ConfigError::UnsupportedHeapAccountingRevision(2)` になることだけである。
- **目標の章の更新**（この設計 PR で行った）: execution-control §5.1 の表の bytecode chunk の行と VM function instance の行、表の後の説明、版の値、§3.1 の既定値の表と受理する版、[検証・リリース運用](verification-release-operations.md) §6.2 の受理する版。実装との差は execution-control の未実装範囲と verification-release-operations の逸脱一覧に行を足した（実装 PR が消す）。

置き換える範囲外と変えないもの:

- 上の「範囲外」の 1 項目目「journal を張っていない実行（`Mode::Single`）の heap の会計。vm-parity-binding-slot-heap で一致しており、このスライスは変えない」を、「journal を張っていない実行（`Mode::Single`）の journal entry・binding・closure の header の heap の会計（chunk の列の項を除く）。vm-parity-binding-slot-heap で一致しており、このスライスは変えない」に狭める。`Mode::Single` でも、chunk の課金は列の要素の分だけ変わりうる（上の「chunk の課金」）。
- 上の「範囲外」の「§5.1 の表・`HEAP_ACCOUNTING_REVISION`・tree の会計。VM の closure ごとの名前の集合（Q1）と chunk の名前の列は heap の課金に含めない」を、「tree の会計」だけにする（§5.1 の表と版は上の「会計の版」のとおり変える）。
- 上の「変えないもの」の「`Mode::Single` の heap の値」を外す。`Mode::Single` の VM の heap の値は、chunk の列の要素の分だけ変わりうる（closure の集合の分は変わらない）。tree の会計と挙動、VM の値・出力・error・fuel、公開 API の振る舞いは変えない（`BudgetConfig::validate` が受理する版の値を除く）。

既存の期待値と比べ方への影響:

- §15.5 のとおり code artifact（tree の AST・VM の chunk）の heap の数値は engine 固有でよいので、tree と VM の比べ方は変えない。`tests/vm_parity.rs` の `Axis::Heap` は基準のケースと同じ code の差で打ち消す。BJH-AT-01・02 の case は、関数の値を作る位置が基準と打ち消し合う形（PR #632 の `binding_journal/` の case と同じ組み立て。closure は基準の側でも作る）で、Q2=A の `16 × k` を含めて全軸一致し、`KNOWN_DIFFS` が 0 件のままであることを実装役が確かめる。BSH-AT-03（基準は再宣言を同じ長さの別の名前の宣言にした列）で、入力と基準の関数の捕捉の数が違って差が出るなら、実装役は止めて判断の候補を出す。
- `tests/` の既存の期待値で変わってよいのは、版の値（`tests/audit_core.rs` の `heap_accounting_revision`、crate 内の test の版の値と不正な版の例）と、VM の heap の絶対値を固定した期待値のうち source に名前を参照する関数（lambda を含む）があるものだけで、増分は列の要素の数 × 16 に限る。設計時点で当たると読めたのは `tests/value_nesting_depth_limit.rs` の VND-AT-05 の `VM_EXPECTED`（`map(xs, fn(x) [x] end)` の lambda の列 1 要素で live・peak とも +16 の見込み）で、同ファイルの慣例どおり増分の理由を注記に書いて直す。`tests/vm_parity.rs` の `HEAP_COST_VM_RAW`（HSC-AT-01）の source は関数を持たないので変わらない見込みである。fuel・tree の値・それ以外の期待値が変わるなら、実装役は止めて報告する。

審査の再現の扱い（Q3=A。再現手順として記録する）: 上の「設計時点の事実」の source（200 段 × 20,000 名前）を `tsumugi --vm` で流す。列の要素 4,019,900 の課金は 16 × 4,019,900 = 64,318,400 byte で、opcode・定数・yield 点を含めた chunk の課金の合計は約 65.3 MB（約 62.3 MiB）になり、既定の `max_live_heap_bytes`（64 MiB = 67,108,864）の内側に収まる。つまりこの入力は既定の上限では止まらず、量の全部が課金されたまま通りうる（残りは約 1.8 MB）。`max_live_heap_bytes` をそれより小さくすると（例: 32 MiB）、compile の途中の上限で `BudgetExceeded(HeapBytes)`（`ExecutionPhase::Compile`）で止まる。実装役は実装 PR の本文に、この source を既定の上限と 32 MiB の上限で流した結果（終わり方、`peak_heap_bytes`、止まったときの phase と `requested`）を書く。時間と RSS は参考の値として書いてよいが、受入基準にしない。

未解決事項（原則 5・9。done PR で逸脱一覧に記録する）: 同じ source が tree では通り、VM では chunk の課金（列の要素を含む）か compile の途中の上限で `BudgetExceeded(HeapBytes)` になりうる。code artifact の大きさは engine 固有（§15.5）で、yield 点の side table と同じ性質である（audit-vm-slice-fuel-a）。列の要素の数は「名前の数 × 入れ子の深さ」で、tree の AST の課金（source に比例）より大きくなりうる。

done PR で行う逸脱一覧の更新（上の「done PR で行う逸脱一覧の更新」に足す）: 上の未解決事項を冒頭の逸脱一覧に行として足す（発生スライスはこのスライス）。execution-control の未実装範囲の版 `3` の行と、verification-release-operations の逸脱一覧の版 `3` の行を消す。

置き換える受入基準（BJH-AT-05 の compiler の test の書き方を直し、BJH-AT-06 を足す。受入基準は 6 項目。§6.7 のとおり §14.1 の上限は当てない）:

- **BJH-AT-05 の compiler・verifier の test**: 「compiler が関数の本体の `Chunk` に作る名前の列が `ast::referenced_names` と同じ集合」は、名前表で引いた列の名前の集合が `ast::referenced_names(body)` と同じであることで確かめる。列が名前の番号の昇順で重複しないこと、親の添字が親の列の同じ名前の番号の要素を指すこと、verifier が範囲の外の名前の番号・親の添字と、名前の番号の合わない親の添字と、昇順でない列を拒否することを足す。`MakeClosure` が作る closure ごとの集合の列が添字の昇順で重複しないことも確かめる（Q1=A の二分探索の前提）。PR 本文の「名前どうしの比較と、名前の数に比例する探索の繰り返しが無いこと」の記述には、Q1=A の二分探索（整数の比較だけ）と、その 1 要素あたりの仕事の上限（⌈log2(k+1)⌉ 回、k ≤ `max_live_heap_bytes` ÷ 16）を含める。
- **BJH-AT-06（名前の列と closure ごとの集合の量の上限。Q3=A）**: 数で確かめ、時間や RSS は測らない。
  (1) crate 内の test で、入れ子の深さ D = 64 と最も内側の名前の数 N = 500 の source（上の「設計時点の事実」の形）を compile し、全 chunk の列の要素の合計が 34,016 であることと、adopt の直後の `live_heap_bytes` のうち列の項（16 × 要素）がその合計と一致すること（`bytecode_chunk` を列の項 0 で計算した値との差で見る）を確かめる。
  (2) 上限つきの compile（AVSF-AT-05 (3) の `compile_repl_line_limited_for_test` の形）で、(1) の source を上限をその合計より小さくして compile すると `LimitedCompileError::SideTableExceeded` で止まり、積んだ単位の数が上限以下であることを確かめる。`ExecutionContext` の経路（`Mode::Context(Plain)` に当たる `Engine::run`）で、`max_live_heap_bytes` を同じ source の chunk の課金より小さくすると `BudgetExceeded(HeapBytes)`（`ExecutionPhase::Compile`）で終わることも確かめる。
  (3) `Mode::Repl` と `Mode::Context(Plain)` で、列の長い関数（例: 本体が 200 個の名前を参照する）を前の入力で定義し、次の入力でその関数の中で作る closure を List に溜め続ける入力が、`max_live_heap_bytes` で `BudgetExceeded(HeapBytes)` になり、止まるまでの closure 1 つあたりの live の増分が `vm_function(upvalue) + 16 × k`（k はその closure の捕捉した名前の数）を含むこと、同じ入力を journal を張らない `Mode::Single` で流すと増分に `16 × k` が入らないことを確かめる。

置き換える「触る trust boundary と脅威」: B1〜B6 のどの境界も動かさないことは上のとおり。TM-005（CPU の占有）: compile の名前の列の組み立ては列の要素の総数に比例し、その総数は compile の途中の上限で止まる（定義ごとに `referenced_names` を辿り直さない）。closure の生成の仕事は「子の列の長さ × ⌈log2(k+1)⌉」の整数の比較で（Q1=A）、名前どうしを比べない。呼び出しの入口の仕事は捕捉した名前の数 k に比例し、k は header に課金される。TM-006（memory の枯渇）: 列の要素は固定長で chunk の課金に、closure ごとの集合は header の課金に入り、どちらも `max_live_heap_bytes` の内側で寿命も token と同じである。課金しないのは名前表（Q2=A）だけで、その文字列は 1 回の compile の source に現れる名前ごとに 1 つ（合計は source の byte 長以下。source は `max_single_source_bytes`・`max_source_bytes` で有界）、寿命はその compile の chunk が 1 つでも残っている間である。長い名前 1 つは列の要素 1 つ（16）につき名前の byte 長を課金の外に持つ。倍率（名前の数 × 入れ子の深さ）は列の要素の側にあり、そちらは全部課金する。上の「chunk の名前の列は本体の参照する名前の数以下で source の大きさに比例し」は事実と合わない（列の総量は名前の数 × 入れ子の深さ）ので、この欄で置き換える。確かめ方は BJH-AT-06。TM-017 は上のとおり。

置き換える「想定の変更規模」: `src/` 約 430〜650 行。閉じた PR #632 の `src/`（`#[cfg(test)]` を除いて約 300〜350 行の追加。ブランチ `feat/vm-parity-binding-journal-heap` に残る。実装役は資料として読み、使い回してよい）に、名前表と内側からの組み立て・(a) の印の表 60〜120、compile の途中の上限の数え方 15〜30、`bytecode_chunk` の項と adopt の受け渡し 15〜30、closure の集合の添字の列と header の課金 20〜40、(b) の判定 10〜20、verifier の検査の書き換え 15〜30、会計の版 10〜20 を足し、`child_capture_names` を置き換える。test は約 380〜650 行（PR #632 の約 500 行に、BJH-AT-06 80〜130、BJH-AT-05 の書き換え 20〜40、版の値と VND-AT-05 の期待値の更新 10〜20）。触る仕組みは VM の binding の heap の会計 1 つのまま（chunk の課金と compile の上限は、同じ会計の課金点を既存の side table の仕組みで足すもの）。90 分に収まる根拠: 課金点・鍵・超過・寿命と test の組み立ては PR #632 で書かれてレビュー 2 周目で指摘なしになっており、置き換えるのは名前の列の持ち方と課金だけで、compile の上限と版の上げ方は audit-vm-slice-fuel-a（PR #577）の形をそのまま使える。実装が 90 分に収まらないと分かったら、実装役は止めて PM に返す（分けるなら、chunk の列の課金と compile の上限・版を先のスライスにし、このスライスの残りを後にする）。

判断の候補（この PR に書いたもの。§7.2）:

- **Q1**: `MakeClosure` で、子の要素の親の添字が今の call frame の集合（Q2=A で添字の昇順の列）にあるかをどう判定するか。A（推奨）: 子の要素ごとに集合の列を二分探索する（整数の比較。1 要素あたり高々 ⌈log2(k+1)⌉ 回で、k は header に課金されるので `max_live_heap_bytes` ÷ 16 以下）。B: 子の列と集合の列を前から突き合わせる（子の親の添字は列の順に増えるので 1 回の走査。仕事は子の列の長さ + 親の集合の長さ）。C: 集合とは別に、本体の列の長さの bit 列を closure ごとに持ち、header に `⌈列の長さ / 8⌉` を課金する。
- **Q2**: 1 回の compile の名前表（名前の文字列）の memory を課金するか。A（推奨）: 課金しない。表の文字列は 1 回の compile の source に現れる名前ごとに 1 つ（合計は source の byte 長以下）で、表の要素はどれも 16 で課金される列の要素から 1 つ以上指される。§5.1 の bytecode chunk の行が定数を 1 つ 32 で数えて文字列の定数の byte 長を数えないこと、prototype の `name`・`params` を課金しないことと同じ扱いにする。B: 名前表に専用の課金の token を持たせ、名前ごとに `24 + byte 長`（String body と同じ）を課金し、表を指す最後の chunk が drop したときに release する（§5.1 に行を足す）。

- **決定記録（判断役が選択（PR #634）。Q1=A・Q2=A）**: 候補 https://github.com/kamonabe1927/Tsumugi/pull/634#issuecomment-7350525768 、決定 https://github.com/kamonabe1927/Tsumugi/pull/634#issuecomment-7350574683 。
  - **Q1（`MakeClosure` で子の要素の親の添字が今の call frame の集合にあるかの判定）= A**: 子の要素ごとに集合の列を二分探索する。理由: `MakeClosure` は fuel 1 単位の中で走るので、closure 1 つあたりの仕事が何で決まるかで比べた。A は「子の列の長さ × ⌈log2(k+1)⌉」で、子の列はもともと `MakeClosure` が 1 回辿る量であり、足されるのは整数の比較の log の係数だけである。k は header に 16 × k で課金される（issue #633 の Q2=A）ので `max_live_heap_bytes` ÷ 16 以下、既定で係数は高々 22 で、確定の上限を持つ。名前どうしを比べず、集合の表し方と課金は #633 の Q2=A のままで、構造も §5.1 の行も足さない（原則 1・8、優先順位の表「制御可能な最悪時負荷」、TM-005）。二分探索は列が昇順で重複しないことに依るので、verifier の (V13) の検査と BJH-AT-05 の test・PR 本文の記述で裏付ける（原則 9）。採らなかった案: B（前から突き合わせる）は、仕事が「子の列の長さ + 親の集合の長さ k」になり、捕捉の多い関数の中で小さな closure をループで作ると、closure 1 つごとに作るものの大きさと無関係な k に比例する仕事が fuel の外で走る（原則 1・TM-005 で A に劣る）。C（closure ごとの bit 列を足して課金する）は、判定は定数になるが、#633 の Q2=A で決めた集合の表し方と課金に別の項を足して §5.1 の行を決定と違う形に変え、closure の数 × 列の長さの memory も戻る（既存の決定との一貫性と原則 8 で A に劣る）。
  - **Q2（名前表の文字列の memory を課金するか）= A**: 課金しない。理由: 表の文字列は 1 回の compile の source に現れる名前ごとに 1 つで合計は source の byte 長以下、source は `max_single_source_bytes`（既定 2 MiB）・`max_source_bytes`（既定 16 MiB）で host が上限を持つ（execution-control §3.1）。審査が挙げた倍率（名前の数 × 入れ子の深さ）は列の要素の側にあり、そちらは 16 × 要素で全部課金し compile の途中の上限で止める（#633 の Q1=A）ので、課金の外に残る量に倍率は無い。§5.1 の bytecode chunk の行は定数を `32 × constant slot count` で数え文字列の定数の byte 長を数えないので、表を持つ chunk が closure に残っている間 source の大きさ以下の memory が課金の外に残る点は、大きな文字列の定数を持つ chunk が closure に残る場合と同じ性質・同じ大きさの上限で、新しい種類の課金の外の量を作らない（原則 5・8）。反映の注文どおり、長い名前 1 つが列の要素 1 つ（16）につき名前の byte 長を課金の外に持つことと、表の寿命（その compile の chunk が 1 つでも残る間）を、上の実装範囲・execution-control §5.1 の説明・触る trust boundary と脅威の TM-006 の欄に書いた（原則 9）。採らなかった案: B（専用の token で `24 + byte 長` を課金する）は、memory の全部が課金の内側に入るが、chunk と別の寿命の token を新しく足し、#633 の決定に無い §5.1 の行が増え、文字列の定数・`name`・`params` の扱いと食い違う。名前や定数の文字列を課金に入れるなら、定数も含めて §5.1 をまとめて見直す別の設計として扱う。

#### vm-experimental-exit-decision 実装スライス（VM の `experimental` を外すかを判断にかけ、結果を未実装範囲とロードマップの VM parity の行に揃える）

> 状態: **未実装**（設計のみ）。本小節は設計時点の記録で、現在の逸脱・未実装範囲は冒頭の逸脱一覧が正本である。

週次計画 #707 の P-2 から作ったスライス（`slices.toml` のエントリは PR #712 で足し、`parent` は判断役が選択（PR #712）Q1=A で `Phase 5 残`）。
[開発ループ手順書](loop-runbook.md) §6.7 の「終わり」は、フェーズ（tree と VM の差分をなくすフェーズ。issue #525）が終わったときの設計 PR で、本書 §2.1 の VM の `experimental` を外すかを判断の候補にすると定める。
本小節はその設計 PR である。外す・外さない（外さないなら残る条件）は spec に無い判断なので、設計役は選ばずに判断の候補（下の Q1〜Q3）を出し、判断役が選ぶ。
下の実装範囲・受入基準は推奨案（Q1=A・Q2=A・Q3=A）の形で書いた。判断役は推奨案どおり Q1=A・Q2=A・Q3=A を選んだ（判断役が選択（PR #719）。小節末尾の決定記録）。
実装範囲 2 の `Phase 5 残` の行の扱いは、レビュー（Gemini G2）を受けて出した Q4 で判断役が B を選んだ形で書いた（同じ決定記録）。

- **設計時点の事実**（main `16896ec`）:
  - 目標の章: §2.1（92 行）は「VMは全適合gateを通るまで`experimental`」、105〜109 行は VM を embedding API の production 選択肢・record 作成 backend・監査保証対象にする条件を 3 つ挙げる。
    (1) 全規範 fixture で value・error・context commit・side effect・fuel・`normalize_for_conformance` 後の audit semantic event が tree と一致する、
    (2) AUD-016・AUD-017・AUD-019・AUD-024・AUD-048 を含む既知非適合が 0 件、
    (3) differential matrix・limit 境界・REPL 継続・pause/resume・record/replay・fuzz gate を通る。
    §14 Slice 6 の 2 つ目の項目（2777 行）は「既知非適合が0件になったcommitでのみexperimental flagを外す」、§15.5 の最後の項目は「差分が1件でもあるbuildではVM production featureを有効化できないCI gateを置く」、
    §16 は Phase 5 の完了を「treeが唯一のproduction backend」かつ「VMのproduction化に差分0件gateが設定された時点」とする。[脅威モデル](threat-model.md) §10 の TM-017（194 行）の Mitigation は「treeを規範、VMはexperimental」、
    §11 Phase 1 の TM-AT-17（216 行）は「差が1件でもあるVMをstable backendとして公開しない」。
    [検証・リリース・運用仕様](verification-release-operations.md) §6.4（Backend conformance、471〜485 行）は VM を表の全行が 0 差分になるまで `experimental` とし、その known deviations の行（483 行）は各 spec の逸脱一覧にある既知非適合 0 件を求める。
    同書 §17 の VRO-AT-09（1500 行）は「treeが規範backend。VMは差分0までexperimentalを強制」とする。
  - フェーズの終わり: `slices.toml` の `parent = "VM parity"` のスライス（vm-parity-diff-a・b、vm-engine-run-route、audit-vm-slice-fuel-a・b1・b2a・b2b、vm-parity-for-iter-peak-heap、vm-parity-repl-error-fuel、
    vm-parity-binding-slot-heap、vm-parity-binding-journal-heap、fix-audit-vm-heap-queue-kd5、audit-vm-block-end-boundary、fix-vm-heap-scope-charge-cost）と audit-vm-triple-a・b・c はすべて `done`。
    `tests/vm_parity.rs:2723` の `KNOWN_DIFFS` は空の配列（`&[]`）で、同じファイルのテストが `KNOWN_DIFFS.is_empty()` を確かめる（2945 行）。探し方: `slices.toml` を `tomllib` で読み、`parent` と `id` の接頭辞 `audit-vm` で数えた。
  - `experimental` の印（コード）: `src/embedding.rs:46` の `Backend::VmExperimental`、`:365` の `EngineBuilder::allow_experimental_backend`、`:478-479` の build の拒否（`ConfigError::ExperimentalBackendNotEnabled`）、
    `:483-484` の host function との同時設定の拒否（`ConfigError::HostFunctionsWithExperimentalBackend`）、`src/cli_capability.rs:104` の CLI の `--vm` の警告の 1 行、`src/audit.rs:2926` の監査の backend の符号（`VmExperimental = 1`）。
    これらを確かめるテストは `src/embedding.rs:4372` の `vm_experimental_requires_opt_in` と `tests/cli_vm_warning.rs:52` の `cvw_at_01_vm_file_warns_once_before_script` ほか。警告の文字列は `tests/` の 8 ファイルが同じ値で持つ（`grep -rn "experimental な VM backend" tests`）。
  - §2.1 の条件のうち、main で満たしていないもの（逸脱一覧・未実装範囲の行と、コードで確かめた）:
    - (1) の audit: `normalize_for_conformance` が未実装（本書の未実装範囲 56 行）。VM の監査付き実行の `HeapBytes` の `BudgetCharged` と Terminal・`Yielded`・`Resumed` の heap の `usage` が tree と一致しない（本書の逸脱一覧 26 行）。
      fuel・audit の一致を確かめる頑健性テストも欠ける: `tests/random_input_robustness.rs` は、[検証・リリース・運用仕様](verification-release-operations.md) §5.4 が VM パリティのフェーズの終わりのあとに加えるとする
      fuel・budget の各カウンタ・heap の軸の比較と、監査付き実行と REPL の入力の列を含まない（同書の逸脱一覧 48 行。robustness-seed-b で足す。`slices.toml` で `todo`・order 143）。
    - (3) の limit 境界・pause/resume・fuzz gate: 本書の未実装範囲 55 行（「VM 適合 gate のうち audit 以外の残り」）が「残りは、limit 境界（各上限の N と N−1）の網羅、pause/resume、fuzz gate」と書く。
      scheduler の engine（`src/engine.rs`）には `Vm`・`Backend` の参照が無く（grep）、VM は handle の経路（pause/resume・cancel）を持たない。リポジトリに fuzz の crate・ディレクトリは無い
      （[検証・リリース・運用仕様](verification-release-operations.md) の逸脱一覧 49 行。`fuzz/` が無く、§5.2 の `vm` target も無い。`ci.yml` に `fuzz-smoke` job も無い）。
    - (3) の record/replay: tree・VM とも未実装（本書の未実装範囲 53 行）。
    - 公開の経路の差: VM には登録 host function を呼ぶ経路が無く、build が同時設定を拒否する（[組み込みAPI仕様](embedding-api.md) の逸脱一覧 38 行、[Capability Model仕様](capability-model.md) の逸脱一覧 30 行）。
      CLI の VM の経路は Engine API を通らない（[組み込みAPI仕様](embedding-api.md) の逸脱一覧 39 行）。VM の式レベル continuation が無い（[実行予算・協調実行仕様](execution-control.md) の未実装範囲 65 行、備考「Slice 6（VM が experimental の間）」）。
      host function の呼び出しの式の yield 可能点が tree とずれうる（本書の逸脱一覧 27 行。host function が VM に届かない間は観測できない）。同じ source が VM では compile の heap で止まりうる（本書の逸脱一覧 40 行）。
      `Engine::compile` は `Backend` を見ず `CompileDiagnosticCode::Backend` を返さず、EMB-AT-17 の VM 側（CLI）が未実装（[組み込みAPI仕様](embedding-api.md) の逸脱一覧 37 行。延期先は E9 の残り）。
    - (1) の error・side effect・fuel と (2) の既知非適合: Dict リテラルの key が `Str` でないときの型検査の位置が tree と VM で違い、エラーで止まったときの committed fuel（`let d = {"a": 1, 2: 3}` は tree 6 / VM 7）、
      副作用（`{2: print("side")}` は VM だけ先に出力する）、エラーの種別（`{2: 1 / 0}` は tree が `type`、VM がゼロ除算）が一致しない（[実行予算・協調実行仕様](execution-control.md) の逸脱一覧 51 行）。
      `tests/vm_parity.rs` の `KNOWN_DIFFS` には載っていない。後続の fix-vm-dict-key-check-order（`slices.toml` で `todo`・order 122。`parent = "REV-001"` なので上のフェーズの終わりの数には入らない）で直す。
    - (2) の AUD 項目: `tests/` と `src/` で AUD-016・017・019・024・048 の語を探すと、`tests/integration.rs` ほかに現れる。それらを tree と VM の対で流して既知非適合を数える gate（§15.5 の 4 つ目の項目の「AUD-019/024/048の専用fixture」）があるかは、設計時点で確かめていない（探し方は語の grep の 1 種類だけ）。
  - ロードマップ: 「ステータス一覧」の `VM parity` の行（`docs/roadmap.md:64`）は 🟡 で、一行概要は「…差をなくすフェーズ…網羅的な差分テストと既知の差分一覧の CI gate から始め、一覧の項目を減らす」。`Phase 5 残` の行（62 行）は 🟡 で、残りに「VM parity」を挙げる。
    `tests/slices_contract.rs:261-265` は `parent` がステータス一覧の ID 列にあることを状態によらず確かめるので、`parent = "VM parity"` の `done` のスライスがある限り `VM parity` の行は消せない。
  - 既存テストで期待値が変わりうるもの: 推奨案（Q1=A）では `src/` を変えないので、上の印を確かめるテストと `tests/vm_parity.rs` の期待値は変わらない。`tests/slices_contract.rs` はロードマップの行の ID だけを見るので、行の状態や一行概要を変えても変わらない。
    文書を読むテストのうち `docs/determinism-and-audit.md` を読むものは無く（`grep -rln "determinism-and-audit" tests/*.rs` はコメントだけ）、`docs/roadmap.md` を読むのは `tests/slices_contract.rs`（ID 列だけ）である。

- **実装範囲**（推奨案 Q1=A・Q2=A・Q3=A の形）:
  1. 本書冒頭の未実装範囲の「VM 適合 gate のうち audit 以外の残り」の行を、§2.1 の 3 条件ごとに「満たしていない要素」を並べる行に書き直す（行の名前は「VM の `experimental` を外す条件（§2.1）のうち満たしていないもの」の趣旨にする）。
     書く要素は設計時点の事実の「満たしていないもの」の 6 つの項目で、要素ごとに正本の行（本書・他の spec の逸脱一覧と未実装範囲の行。
     (1) の頑健性テストの軸と (3) の fuzz gate は [検証・リリース・運用仕様](verification-release-operations.md) の逸脱一覧 48・49 行も、
     (1)・(2) の Dict リテラルの key の型検査の位置は [実行予算・協調実行仕様](execution-control.md) の逸脱一覧 51 行も、公開の経路の差は [組み込みAPI仕様](embedding-api.md) の逸脱一覧 37 行も）を指し、中身を再掲しない。満たした部分（既知の差分一覧 0 件の matrix・fixture・REPL 継続・`Engine::run` の context の比較）は 1 文で書く。
     (2) の AUD 項目は「tree と VM の対で数える gate は確かめていない」と書き、満たしたと書かない。備考の列は「Slice 6（VM conformance）。experimental は外さない（vm-experimental-exit-decision の決定記録）」の趣旨にする。
  2. [ロードマップ](roadmap.md)「ステータス一覧」の `VM parity` の行を ✅ にし（Q2=A）、一行概要を「tree と VM の観測結果の差をなくすフェーズ（手順書 §6.7、issue #525）。フェーズのスライスはすべて done で既知の差分一覧は 0 件。
     VM の `experimental` は外さず、外す条件の残りは [決定性・実行時監査仕様](determinism-and-audit.md) の未実装範囲」の趣旨にする。
     `Phase 5 残` の行（62 行）は状態を変えず（🟡 のまま）、一行概要の残りに挙げた `VM parity` の語だけを「VM conformance（`experimental` を外す条件の残り）」の趣旨に言い換える（Q4=B）。
  3. `tests/vm_experimental_exit.rs` を足し（Q3=A）、次の 2 つの契約テストを置く:
     - `vxd_at_02_remaining_conditions_are_recorded`: `docs/determinism-and-audit.md` の §2.1 の 3 条件の行（105〜109 行の箇条書き）がそのままあることと、未実装範囲の表に 1 の行があり、その行が要素の語
       （`normalize_for_conformance`・`limit 境界`・`pause/resume`・`record/replay`・`fuzz`・`host function`・`AUD-019`・`Dict リテラル`）を含むことを確かめる。1 つでも無ければ、無い語を出して失敗する。表の行は先頭のセルの文字列で探す。
     - `vxd_at_03_roadmap_row_matches_decision`: `docs/roadmap.md` の「ステータス一覧」の `VM parity` の行の状態の列が ✅ で、一行概要が `experimental` と `determinism-and-audit.md` を含むことを確かめる（列はヘッダの列名で決める）。
  4. `slices.toml` の `status = "done"`・`impl_pr`。
- **範囲外**:
  - `experimental` の印のコード（`Backend::VmExperimental`・`allow_experimental_backend`・`ConfigError` の 2 つの variant・CLI の警告・監査の backend の符号）を変えること。§2.1・§15.5・§16 の目標の章、
    [脅威モデル](threat-model.md) の TM-017・TM-AT-17 の文言を変えること（推奨案では変える理由が無い）。
  - 満たしていない条件を満たすスライスを `slices.toml` に足すこと（PM の分割、手順書 §10）。足すときに `parent = "VM parity"` にしないことは PR #712 の Q1=A の理由（フェーズを再開させない）と同じだが、本スライスでは決めない。
  - (2) の AUD 項目の gate があるかの調査と、TM-AT-17 を `docs/phase-gates.toml` の行にすること。
  - 手順書 §6.7 の文言（「終わった後は §14.1 の…規則で進める」はそのまま当たる）。
  - 探し方の限界: 「満たしていないもの」は、本書・embedding-api・capability-model・execution-control・verification-release-operations の逸脱一覧と未実装範囲で VM・`experimental` の語を探した行と、`src/` の grep から集めた。
    verification-release-operations の逸脱一覧 48・49 行はレビュー（PR #719）の指摘で足した（48 行は `VM` の語を含むが設計時に拾い漏らし、49 行は `VM` の語を含まず §2.1 (3) の `fuzz` の語で当たる）。
    同じレビューの指摘で、[実行予算・協調実行仕様](execution-control.md) の逸脱一覧 51 行（Dict リテラルの key の型検査の位置）と [組み込みAPI仕様](embedding-api.md) の逸脱一覧 37 行（`Engine::compile` と EMB-AT-17 の VM 側）も足した。
    どちらも `VM` の語を含むが設計時に拾い漏らした。
    language-spec・semantic-decisions の行は語で探して VM の公開を止める行を見つけなかったが、§2.1 の 3 条件の要素の語（`fuzz` のように `VM` を含まない語）で書かれた行や、別の言い回しで書かれた行は残りうる。実装の契約テストは語を探すだけで、語を残したまま意味を変える書き換えは検出しない（レビュー役が差分を読む）。
- **受入基準（vm-experimental-exit-decision）**:
  - **VXD-AT-01**（`experimental` の印が残る）: `src/` の差分が 0 行で、`vm_experimental_requires_opt_in`（`src/embedding.rs`）と `cvw_at_01_vm_file_warns_once_before_script`・`cvw_at_01_vm_stdin_warns_once`（`tests/cli_vm_warning.rs`）が変えずに通る。
    確かめ方: `git diff --numstat origin/main...HEAD -- src/` が空であることと CI。
  - **VXD-AT-02**（残る条件の記録）: `vxd_at_02_remaining_conditions_are_recorded` が通り、要素の語を 1 つずつ一時的に消すとそのたびにその語を出して失敗する。確かめ方: 実装 PR で語ごとに一時的に消して失敗を確かめ、消した語と失敗の文を PR 本文に書く
    （phase0-tm-at-12-gate の TMG-AT-01 と同じ確かめ方）。レビュー役は、書き直した行が設計時点の事実の 6 つの項目をすべて指し、(2) の AUD 項目を満たしたと書いていないことを差分で確かめる。
  - **VXD-AT-03**（ロードマップとの整合）: `vxd_at_03_roadmap_row_matches_decision` と `cargo test --test slices_contract` が通る。確かめ方: CI と差分。
- **想定の変更規模**: `src/` の差分 0 行。`tests/vm_experimental_exit.rs` +60〜120 行（表の行を先頭のセルと列名で読む小さな関数と 2 つのテスト）、本書の未実装範囲の 1 行の書き直し、ロードマップの 2 行（`VM parity` の行と、`Phase 5 残` の行の一行概要の語（Q4=B））。
  触る仕組みは文書の契約テスト 1 つ、受入基準 3 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。言語の挙動・課金・監査を変えないので、§14.1 の tree と VM の規則は当たらない。
- **触る trust boundary と脅威**: 推奨案では実行時の境界の挙動を変えない（`src/` の差分 0）。関わる脅威は [脅威モデル](threat-model.md) §10 の TM-017（backend 差を使って認可・評価順・error・副作用順を変える。Mitigation「treeを規範、VMはexperimental」）で、
  受入は §11 の TM-AT-17。同じ線を [検証・リリース・運用仕様](verification-release-operations.md) の §6.4（471〜485 行）と VRO-AT-09（1500 行）も引く。推奨案は VM を stable backend として公開しないまま（VXD-AT-01）なので、TM-017 の Mitigation を保つ。Q1 の B・C は TM-AT-17 を満たす前に VM を公開する側に動くので、選ぶなら B1（入力）・B2（認可）・B3（host function）・B5（監査）の各境界を VM で確かめる受入基準が要る。

判断の候補（PR #719 に書いた。手順書 §7.2。候補 https://github.com/kamonabe1927/Tsumugi/pull/719#issuecomment-7515490354 ）:

- **Q1**: §2.1 の VM の `experimental` を外すか。A（推奨）: 外さない。§2.1 の 3 条件を変えず、満たしていない要素を未実装範囲の 1 行に集める。B: 外す（§2.1 の条件を今の到達点まで緩め、印のコードを外す）。
  C: 一部だけ外す（host function・監査・pause/resume を使わない実行に限って production にする段を §2.1 に足す）。
- **Q2**: ロードマップの `VM parity` の行の状態。A（推奨）: ✅ にし、一行概要で残る条件の置き場所を指す。B: 🟡 のまま、`experimental` を外すまで残す。
- **Q3**: 残る条件の記録をどう確かめるか。A（推奨）: 文書の語を確かめる契約テストを置く。B: テストを置かず、レビュー役が差分で確かめる。

- **決定記録（判断役が選択（PR #719）、Q1=A・Q2=A・Q3=A。判断 https://github.com/kamonabe1927/Tsumugi/pull/719#issuecomment-7515532014 ）:**
  - Q1=A（`experimental` を外すか）: 外さない。§2.1 の 3 条件は変えず、満たしていない要素を未実装範囲の 1 行に集める。理由: main `16896ec` で満たしたのは既知の差分一覧 0 件
    （`tests/vm_parity.rs:2723` の `KNOWN_DIFFS` が `&[]`、`parent = "VM parity"` と `audit-vm*` の 17 本がすべて `done`）の範囲だけで、(1) の `normalize_for_conformance` は `src/`・`tests/` に無く、
    VM の `HeapBytes` の `BudgetCharged` は tree と一致しない（逸脱一覧の行）。(3) の limit 境界・pause/resume・fuzz gate は未実装範囲の行に残り、`src/engine.rs` に `Vm`・`Backend` の参照は無く、fuzz のファイルも無い。
    record/replay は `TerminalOutcome` の variant と符号があるだけで store・replay の経路が無い。この状態で外すと、§2.1「次を満たすまで…production選択肢…にしない」・§14 Slice 6「既知非適合が0件になったcommitでのみ
    experimental flagを外す」・§15.5 の PR-6c の線引き（卒業 gate は conformance）・[脅威モデル](threat-model.md) TM-017 の Mitigation と TM-AT-17 に反する（[マニフェスト](manifesto.md) 原則 5・9、「現在地の扱い」、
    優先順位の表「一貫した意味論 > backend固有の最適化」「再現可能な検証 > 根拠のない性能・安全性の主張」）。issue #525 の最後の項目（kamonabe）は字義どおり「外すかを判断の候補にする」で、外すことを求めていない。
    反映の注文: (2) の AUD 項目を tree と VM の対で数える gate は設計時点で確かめていないので、実装範囲 1 のとおり未実装範囲の行に「確かめていない」と書き、満たしたと書かない。
    採らなかった案: B（外す）は、目標の章を今の到達点に合わせて緩め、audit・pause/resume・record/replay・host function を tree と確かめていない backend を規範と同格で公開し、公開 API（`Backend`・`ConfigError`）も変わる（原則 5・9 に反しうる）。
    C（一部だけ外す）は、§2.1 に無い部分公開の段と境目の検査という新しい仕組みが要り（原則 8）、TM-AT-17「差が1件でもあるVMを…公開しない」の読み方を弱める（原則 5 に反しうる）。VM には host function の経路が無く、
    CLI の VM 経路は Engine API を通らないので、境目の内側を確かめる手段も今は無い。
  - Q2=A（ロードマップの `VM parity` の行）: ✅ にし、一行概要で「`experimental` は外さず、外す条件の残りは本書の未実装範囲」と指す。理由: 行の一行概要は「差をなくすフェーズ（手順書 §6.7、issue #525）」で、
    行が表すのはフェーズである。§6.7 の終わりの条件（フェーズのスライスがすべて `done`・一覧 0 件）は満たしており、[ドキュメント運用ガイド](documentation-guide.md)「項目の状態は配下スライスの状態から判断する」のとおり ✅ になる。
    残る条件は spec の未実装範囲が正本で（同「状態の正本は粒度ごとに 1 箇所だけ」）、`Phase 5 残` の行が 🟡 のまま残りを持つ。✅ が「VM が production になった」と読まれないよう、一行概要に `experimental` を外していないことと
    参照先を書くことが条件で、VXD-AT-03 がそれを確かめる（原則 9・「現在地の扱い」）。採らなかった案: B（🟡 のまま）は、配下に `todo`・`ready` が無いまま 🟡 が続いて documentation-guide の決め方と食い違い、
    行の意味を「フェーズ」から「VM の production 化」に広げる。残りを `parent = "VM parity"` で足せば、PR #712 の Q1=A で避けたフェーズの字義上の再開（§6.2 の絞り込みの切り替え）に戻る。issue #525 の最後の項目は行の状態を定めていない。
  - Q3=A（残る条件の記録の確かめ方）: `tests/vm_experimental_exit.rs` に契約テスト（VXD-AT-02・03）を置く。理由: Q1=A で残す条件は文書の行だけが持つので、テストが無ければ後の PR が行を書き換えて要素を落としても何も落ちない。
    要素の語が消えれば CI が落ちる形にすると、条件を黙って落とせない（原則 9、優先順位の表「再現可能な検証」、「現在地の扱い」）。`src/` の差分は 0 で中核を増やさない（原則 8 に触れない）。
    PR #716 の Q1=A（TM-AT-12 の記述を要素ごとに確かめる契約テスト）と同じ形で、この行だけの決定であり一般の規則にしない（PR #716 の Q2=B と揃う）。テストが語の有無だけを見て意味の書き換えを検出しないことは、
    範囲外の「探し方の限界」のとおりレビュー役の差分の確認と合わせる。採らなかった案: B（テストを置かない）は、実装は小さいが受入基準が文書の差分だけになり、マージ後に条件の行が欠けても検出する仕組みが無い。
    小ささの利点は `tests/` の 60〜120 行ぶんで、検証を落とす理由として弱い。
  - Q4=B（`VM parity` の行が ✅ になったあとの `Phase 5 残` の行の一行概要の `VM parity` の語）: 判断役が選択（PR #719）。レビュー（Gemini のコメント https://github.com/kamonabe1927/Tsumugi/pull/719#issuecomment-7521991630 ）の G2 から出した候補。
    候補 https://github.com/kamonabe1927/Tsumugi/pull/719#issuecomment-7528557862 、決定 https://github.com/kamonabe1927/Tsumugi/pull/719#issuecomment-7528585035 。
    実装 PR で `Phase 5 残` の一行概要の「VM parity」の語を「VM conformance（`experimental` を外す条件の残り）」の趣旨に言い換え、状態は 🟡 のままにする（実装範囲 2。ロードマップはこの設計 PR では変えない）。
    理由: `docs/roadmap.md:62` は残りを「Slice 2〜6（HostBoundary/FakeHost・VM parity・…）」と挙げるので、実装範囲 2 で `:64` の `VM parity` を ✅ にすると、現在の到達点の正本であるステータス一覧の中で、✅ の行の ID と同じ語が 🟡 の行の残りに並ぶ
    （[マニフェスト](manifesto.md)「現在地の扱い」、[ドキュメント運用ガイド](documentation-guide.md)「状態の正本は粒度ごとに 1 箇所だけ」）。Q2=A は「行が表すのはフェーズ」「✅ が『VM が production になった』と読まれないよう」としており、
    終わったフェーズ（`VM parity`）と残る条件（§2.1 の卒業条件）を語で分けるのは同じ向きである。言い換え先の語は本書に既にある（§14 の見出し「Slice 6: VM conformance」、未実装範囲の備考「Slice 6（VM conformance）」）ので新しい用語を足さない。
    `Phase 5 残` が 🟡 のまま残りを持つこと（Q2=A）と、状態の正本が未実装範囲であることは変わらない。`tests/slices_contract.rs:261-265` は ID 列だけを見、VXD-AT-03 は `VM parity` の行だけを見るので、受入基準とテストは変わらない
    （原則 8 の小ささ、原則 9、優先順位の表「再現可能な検証 ＞ 根拠のない性能・安全性の主張」）。
    採らなかった案: A（そのままにする）は差分は最小だが、✅ の ID と同じ語を 🟡 の行の残りとして残し、「VM parity は終わったのか残っているのか」の読み分けを読み手に任せ（「現在地の扱い」に弱く反しうる）、
    Q2=A の条件を `:64` の一行概要だけで支えることになる。B が同じ規模で反しないので A を選ぶ理由が無い。

## 15. 受入基準

Phase 5/6実装完了には次をすべて自動化する。

### 15.1 決定性

- same DeterminismInputを100回実行し、value/outcome、context、effect log、budget、semantic audit eventが一致する
- fresh contextだけでなく、binding/loaded module/FunctionId counterが異なる`ContextSnapshot`を復元し、同snapshotでは一致・1 field差では規定差を検出する
- 同じpoll scheduleではyield/resume/poll indexまで一致する。sliceだけを変えるmetamorphic testは、fake monotonic tick固定・deadline未到達・pauseなし・host completion checkpoint固定のprofileでterminal/context/effect/budget totalだけを比較する
- OS locale、timezone、current directory、environment、worker数を変えてもFakeHost実行結果が変わらない
- source hashはLF/CRLF、BOM、Unicode normalization差を区別し、同じbyte列では一致する
- module map挿入順を変えてもimport graph hashと実行結果が変わらない
- Dict iteration、nested serialization、path sortがBTreeMap/normalized byte順になる
- NaN payloadを変えて入力してもcanonical output/error/audit fingerprintになる
- slice fuel、worker割当、pause位置を変えても、control eventを同じsemantic checkpointへ正規化した場合のterminal結果とside effect順が一致する

### 15.2 fake host・record/replay

- clock/env/args/input/output/module/host functionがambient OSへアクセスしないことをdeny adapterで検証する
- recordした全fixtureをnetwork/filesystemなしでreplayし、terminal/context/effect/audit semantic streamが一致する
- RecordStoreのprepare/finish各失敗、idempotent retry、prepareだけ残るcrash recovery、Cancelled/Detached/Unknownを検証し、外部効果前後のfailure channelが規定どおりになる
- request順、引数、call ID、entry countを1つ変えると必ずReplayMismatchになる
- replayがcapabilityまたはbudgetをbypassしない
- record/audit store失敗時、外部効果開始前にfail-closedになる

### 15.3 audit完全性

- 全terminal pathでStartedがsequence 0に1件、Terminalが最後に1件だけある
- sequenceが0からgap・重複なく、再送してもsinkのlogical recordが重複しない
- 全host callにStarted/Finishedのpairがあり、call IDが一致する。deny、cancel、detach、host errorもpairを閉じる
- audit残量がHostCallStartedだけには足りるがlifecycle 3 eventには足りない境界で、Started/外部効果を0件のままAuditFailureになり、予約後のsink failureではclose reserveからDecision/Finishedを出す
- capability allow/denyが外部効果前にackされ、HostCallFinishedがscriptへの結果公開前にackされる
- BudgetChargedの合計とTerminal usageがcumulative/live resourceで一致し、SingleString/SingleSource/CollectionElementsはTerminal `BudgetPeaks`と実測最大candidateが一致する
- YieldedとResumedが交互に対応し（入れ子の組は §8 のとおり一番内側から閉じる）、pause、host pending、audit backpressureを区別できる
- sink permanent error、protocol error、永続Pending、event/byte上限でscriptが成功扱いにならずAuditFailure terminalになる
- max_events/max_encoded_bytesを通常eventで使い切っても、予約済みevent 1件・64 KiBからTerminalを必ずappendできる
- Pending ticketのwake、spurious wake、ack/error一度だけ、cancel/drop後のorphan queue引継ぎでeventを欠落・重複しない
- sink callbackのEngine再入を拒否し、deadlockしない

### 15.4 redaction

- path、source、input/output body、host args/result、env value、credentialへ異なるcanary secretを入れ、audit encoded byteとsink diagnosticに平文が1 byteも現れない
- `AuditField`全variant/classをcanonical CBORでround-tripし、original byte count、HMAC digest、Omitted、Body allow-listをschemaどおり保持する
- deny/error/backtrace相当の経路でもraw path・body・secretが漏れない
- HMAC keyが違えばPath hashが変わり、同じkey/normalized pathなら一致する
- Secret型がDebug/Display/serializeできないcompile-fail testを持つ
- Body Reveal allow-listとbyte上限がない限り、hostがRevealを要求してもomitする

### 15.5 tree/VM differential

- stdout/stderrではなくFakeHost effect logをbyte単位・順序込みで比較する
- StableError全field、function identity生成履歴、context rollback、fuel/yield、`normalize_for_conformance`後のaudit payloadを完全一致させる
- §3の「terminal時`BudgetUsage`のbackend一致」に従い、charge traceの突合はREPL持続closureがretainするcode（tree=本体AST／VM=prototype chunk）の課金も含める。[実行予算・協調実行仕様](execution-control.md) §5.3のA-1モデル（closure寿命トークンで課金）により、retained closureのcodeがreachableな限り両engineとも課金し続ける（従来の片側だけrelease-時に落ちるunder-chargeが解消する）ことを突合する。突合対象は**課金の有無とrelease寿命が両engineで一致すること**であり、課金額はengineごとのartifact単位（tree=`ast_node`／VM=`bytecode_chunk`）のままで、§5.3「ASTまたはbytecode」どおりcode artifactの`live_heap`/`peak_heap`数値はengine固有であってよい（byte単位の数値一致まで求めるA-2は採らない）
- AUD-019/024/048の専用fixtureと、AUD-022の生成matrix/fuzzで差分0件を確認する
- 差分が1件でもあるbuildではVM production featureを有効化できないCI gateを置く

> **PR-6c 線引き（REV-015 Slice 6）**: この§15.5のうち、**charge/budget parity**（budget usageの
> engine間不変な軸・terminal reason=`TsumugiError`全field・stdout/stderrのtree/VM一致）は
> REV-015 Slice 6 PR-6cで`tests/differential.rs`に自動化済みである。比較は軸別ポリシーを用い、
> engine間不変な軸（I/O counter・string/source/import counts・per-item peak・terminal reasonの
> kind/message）はexact一致を、fuel countとabsolute heap（`live_heap`/`peak_heap`）は向き・符号・
> release寿命の一致を突合する（byte-exact一致は§5.3のA-1どおりbackend間で成立しないため要求しない。
> fuel枯渇のterminal `line`もstep粒度差でengine間に差があり、fuel parityはStepLimit terminalの
> observable一致で担保する）。
> **（2026-10-20 注記）** 両engineとも上限に達するscriptだけを比べていたため、「treeでは成功しVMでは
> step上限」というobservable差を検出できなかった。fuelは[実行予算・協調実行仕様](execution-control.md)
> §14「F-1 実装スライス」でtreeの課金点に揃え、`committed.fuel`のexact一致で突合する。
>
> 一方、**FakeHost effect logのbyte/順序比較・StableError生成履歴・`normalize_for_conformance`後の
> audit payload・yield/fuelの完全一致・AUD-019/024/048 fixture・AUD-022生成matrix/fuzz**は
> Phase 5/6のdifferential gateの管轄で、PR-6cの射程外である（基盤が未実装）。
> **pause/resume・cancel・host pending**はVMがscheduler非経由（Readyフォールバック・`vm.rs`不変）で
> 実行経路を持たないため**VM対象外**（treeは`tests/scheduler_api.rs`で担保）。
>
> **PR-6c-min完了はVMのexperimental卒業ではない。** 卒業gateは本節§16のconformance（differential
> matrix/fuzz差分0件・差分0件CI gate）であり後続フェーズの管轄である。

## 16. Phase完了条件

Phase 5は、treeが唯一のproduction backendとなり、すべてのambient inputがHostBoundaryへ移り、DeterminismInputとbackend非依存規則が自動検証され、VMのproduction化に差分0件gateが設定された時点で完了とする。

Phase 6は、schema version 2（§7.1）の全event、redaction、bounded journal、fail-closed sink、host call correlation、budget集約、Started/Terminal完全性、record/replay連携が全terminal pathで検証された時点で完了とする。
