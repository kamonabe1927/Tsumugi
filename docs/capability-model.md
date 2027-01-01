# Tsumugi — Capability Model仕様

最終更新: 2026-12-30
設計ステータス: **実装仕様確定・実装進行中**（C1〜C10 実装済み。C6〔ModuleResolver／import 解決〕はPhase 2最小形としてtree経路のlink時解決を実装済み〔VM file/stdinのimportはC6-c/E9の一片としてlink層のEngine resolver gateへ統合済み——未grant + importはtreeと同じくterminal `Denied`。file/stdinのrun層のimport展開はtree・VMともlinkがresolverで確かめたgraphから行い〔fix-import-run-from-link-graph〕、tree REPLとVM REPLもsubmissionごとにlink時のresolver gateを通し、linkのgraphから展開する〔fix-repl-import-gate、§10、issue #327・#366〕。schedulerのhandle経路も初回pollのLinkフェーズでcontextのresolverでlinkし、そのgraphから展開する〔fix-handle-import-from-link〕。評価器内蔵の`ModuleLoader`と`src/sandbox.rs`は撤去した。VM backend adapter本体のconformanceはE9残。budget N境界はC11/Phase 3〕。詳細は [ロードマップ](roadmap.md) Phase 2 を参照）

本文書の §1〜§17・§19・§20 は **到達目標の確定仕様**であり、現在の実装状態ではない。現在の実装が目標仕様からどう
逸脱しているかは、下の **逸脱一覧** が唯一の正本である（[ドキュメント運用ガイド](documentation-guide.md)
「逸脱一覧の持ち方」）。表は現在の逸脱だけを持ち、解消した行は削除する。実装スライスの進捗の正本は
[`slices.toml`](slices.toml)。

逸脱一覧は loop:drift #263 の D-3 を受けて新設した。本文（目標）を実装に合わせて後退させず、実装との差を
逸脱として載せる案（Q2=A）は、返信なしのため推奨案で確定した（[開発ループ手順書](loop-runbook.md) §7.5、
issue #263 Q2=A）。理由: spec が実装の正本であり、adapter の context 引数・`Control` は Phase 3/4 の予算・協調実行
（[マニフェスト](manifesto.md) 原則 3・4）を受ける目標の形である。本文を実装に合わせるとその受け皿が spec から消える。載せたのは 2026-10-25 の整合点検で §3〜§11.1 を実装と照合して確かめた差であり、
照合していない節（§12・§14.2 以降）の逸脱は、事実を確かめられたものから順に載せる。表は現時点で #263 D-3 の (a)〜(d) と、issue #291 の設計で事実を確かめた 1 行（scheduler の handle 経路の import。fix-handle-import-from-link で解消し削除した）と、issue #327 の設計で設計ステータス段落から移した 1 行（REPL（tree・VM）の import。fix-repl-import-gate で解消し削除した）と、fix-fs-path-syntax-before-grant の CI で事実を確かめた 1 行（Windows で legacy profile の lexical 検査が component 内の `:` を一部取りこぼす件。fix-windows-legacy-lexical-colon で解消し削除した）と、loop:drift #318 D-40 で足した 1 行（有限の byte 上限 N の境界）を持つ（(e) は fix-host-function-id-unique で、区切り文字だけの `TSUMUGI_SANDBOX` の行は fix-legacy-sandbox-empty-list で、file/stdin の run 層の import 展開の行は fix-import-run-from-link-graph で、`rename` の移動先の `Delete` の行は fix-rename-destination-delete で、`print` の改行の課金の行は fix-print-newline-charge で、パスの形式検査と grant の検査の順序の行は fix-fs-path-syntax-before-grant で、`list_dir` の事前要求と `DirectoryEntry.name` の検査の 2 行は fix-list-dir-metadata-grant で解消した）。loop:drift #318 の D-38〜D-41 で、パスの形式検査と grant の検査の順序、`rename` の移動先の `Delete`、byte 上限 N の境界、`print` の改行の課金の 4 行を足した。loop:drift #420 の D-105〜D-108 で、`list_dir` の事前要求、`DirectoryEntry.name` の検査、host function の arity の検査の順序、`HostCost` の課金の 4 行を足し、D-109 で N 境界の行に `input` を足した。`path_exists` / `is_file` / `is_dir` が adapter の失敗を `false` に畳む行（§4・§8.3）は audit-fs-builtin-scope の審査の引き継ぎ（PR #684）で事実を確かめて足した（`fs_metadata_kind` を使わないほかの 11 個の filesystem builtin の失敗の写像は、このときは照合しておらず、loop:drift #755 の D-207 で `SecureResolutionUnsupported` の分だけを照合した）。`list_dir` が件数・byte の上限を見る前に全 entry を溜める行（§4・§8.3）も同じ審査の引き継ぎで事実を確かめて足した（審査の引き継ぎを受けて filesystem builtin 14 個の経路の予算・上限の点を照合し、ほかの取り残しは既存の行（有限の byte 上限 N の行、[次期意味論・実装決定](semantic-decisions.md) の `remove_tree` の walk の行）と、`fix-fs-write-content-budgeted-render` 小節（[実行予算・協調実行仕様](execution-control.md)）の範囲外に挙げた意図的な非対象（描画した payload の文字列への heap・string allocation の課金をしないこと、`render_display` の描画の途中で deadline を確認しないこと）だけだった）。loop:drift #711 の D-177 で、VM・compiler に登録 host function の経路が無い行（§17・CAP-AT-20）を、D-178 で長さ 0 の `ModuleChunk::Bytes` を拒否しない行（§10）を足した。2026-12-10 の対話での照合で、OS の adapter が handle へ bind せず CLI が root を開かない行（§8.3・§14.1）を足した。issue #731 の設計で、Windows の OS adapter の `remove`（`FileOrSymlink`）が reparse point でない通常の空 directory を消す行（§8.3）を足した。同じ設計 PR #739 の審査（manifesto-gate）の引き継ぎで、Windows の OS adapter の削除の経路（`remove`・`remove_dir`・`remove_tree`）が junction を §8.3 契約3 のとおりに拒否しない行（§8.3。同じ原因の中間 component と削除以外の操作を含む）を足した。compile-parse-budget の設計 PR #760 で §14.1 の目標を変えた（判断 Q6 = A）ので、import があり未 grant で root が compile の予算を超える実行が今は `Denied` になる行（§14.1）を足した。needs-design issue #806 の判断 Q23=A（audit-host-function-scope の前提の見直し）の反映の設計 PR で、登録 host function の監査が descriptor の redaction metadata を使わない行（§11.3）を足した（audit-host-function-metadata で、量の上限を超える呼び出しの分だけに狭めた。残りの延期先は未定）。loop:drift #755 の D-200 で、OS の adapter が handle へ bind しない行（§8.3・§14.1）に、root の外の中身を読めた再現の記録と、直すスライス fix-fs-handle-bind-toctou を書き足した。同じ issue の D-207 で、`SecureResolutionUnsupported` の code を script の filesystem 操作で `filesystem` などに写す行（§4・§8.3）を足した。上の設計ステータス段落にある現在の状態のうち、E9 の残りなどと、§18「実装slice」の状態注記は、まだ表へ移していない。

## 逸脱一覧（目標仕様に対する現在の逸脱）

| 逸脱内容 | 対象の節(§) | 発生スライス |
|---|---|---|
| `AdapterError` の形が目標と違う。目標は `Host(HostError)`・`Control(ControlStop)`・`SecureResolutionUnsupported` の 3 variant で `Clone`/`Eq`/`PartialEq` を derive するが、実装（`src/capability.rs` の `AdapterError`）は `Host(String)`（`HostError` でなく文字列）で、目標に無い `DirectoryReadFailed`・`NonUtf8EntryName` を持ち、`#[non_exhaustive]` 付き、derive は `Debug` だけである | §4 | C4（`Host(String)`・`#[non_exhaustive]`・derive）、REV-009 §17.4（`DirectoryReadFailed`・`NonUtf8EntryName`） |
| `CapabilityCallContext` に `execution_id`・`check_control`・`reserve` が無い。実装（`src/capability.rs` の `CapabilityCallContext`）が持つのは `capabilities`・`deadline`・`cancellation`・`remaining_request_bytes`・`remaining_response_bytes`・`may_yield`・`call_id` である。渡されるのは cooperative adapter（`src/host_pending.rs` の `CooperativeAdapter::start`）・cooperative host function（`src/host_function.rs` の `CooperativeHostFunction::start`）・`ModuleResolver::resolve`・`ModuleSource::read_chunk`（`src/capability.rs`）で、下の行の同期 adapter と同期 `HostFunction::call` には渡されない | §4 | C12 / exec-control Slice 5 |
| 同期 adapter のメソッドが `&mut CapabilityCallContext` を取らない。実装（`src/capability.rs`）の `Clock::now_utc(&self)` は `Result<SystemTime, AdapterError>` でなく `SystemTime` を返し、`Input::read_line(&self)`・`Output::write_all(&self, bytes)`・`Output::flush(&self)`・`DirectoryHandle` と `FileHandle` の各メソッドも context 引数を持たない。`ReadLimit` 型は無く、`read_line` は上限引数を取らない | §6・§7・§8.3 | C3（Clock）、C4（Input/Output）、C5（DirectoryHandle/FileHandle） |
| `now()` が Clock の時刻を `Int` へ写す変換が checked でない（`src/builtin_core.rs` の `resolve_now`）。epoch からの差がちょうど −2^63 秒の時刻では、負号の overflow で debug build が panic し、`Engine::run` は `InternalFailure` になる（macOS で確認）。epoch より前の時刻は 0 の方向へ切り捨てられ、−0.5 秒が `-1` でなく `0` になる。`Int` に収まらない秒の `int_overflow` error も無い（[次期意味論・実装決定](semantic-decisions.md) §3.4 の「現在時刻がi64範囲外」の行） | §6 | C3（解消は placeholder-rev-019） |
| host function の呼び出し境界が目標と違う。実装（`src/host_function.rs`）に `HostCallContext` と `charge_external` は無く、`HostFunction::call(&self, arguments)` は context を取らない。`HostCallError` は `Host { category: String }` の 1 variant だけで（`#[non_exhaustive]`、derive は `Debug`）、`Control(ControlStop)` が無い | §11.1 | C8 |
| 有限の byte 上限 N で N+1 byte を溜める前に止める規定が、file の読み込みと module source では未実装である。`read_file` / `read_lines` は `read_to_end` で全部読んでから課金し（`src/builtin_core.rs`）、link 時の module source も上限を見ずに全部読む（`src/embedding.rs` の `read_module_source`、`src/capability.rs` の OS の `ModuleSource::read_chunk`）。`input()` も、`resolve_input`（`src/builtin_core.rs`）が `stdin.read_line()` で上限なしに 1 行を読み切ってから課金する（`src/vm.rs` の `charge_input_bytes` も同じ順）。CAP-AT-07・CAP-AT-15・CAP-AT-17 の byte の境界のテストは無い（CAP-AT-17 のテストは module の本数の境界だけ）。loop:drift #318 D-40、loop:drift #420 D-109 | §7・§10・§19 | C11 |
| 登録 host function の呼び出しで、arity の検査が引数の評価より後にあり、capability と arity の順も逆である。§11.2 規則1 と [次期意味論・実装決定](semantic-decisions.md) §3.7 の順序（symbol/arity → capability → host-call 回数 budget → 引数を左から右）に対し、同期の経路（`src/eval.rs` の host call の分岐）も cooperative の経路（`eval_cooperative_call`）も先に引数を全部評価し、そのあと `resolve_host_call`（`src/host_function.rs`）が capability → arity の順に検査する。arity の誤りや未 grant の前に引数の副作用が起きる。また、登録 host function の host-call 回数と request の byte は [実行予算・協調実行仕様](execution-control.md) §6.1 に従い capability 判定の前（引数の課金つきの走査の後）に払い、§11.2 規則2・[次期意味論・実装決定](semantic-decisions.md) §3.7 の位置（grant の後）と違う（fix-host-function-call-charge の Q3=A。`HostCost` の fuel は規則2 どおり grant と arity の検査の後・callback の前に払う）。loop:drift #420 D-107 | §11.2 | C8 |
| 登録 host function の監査が descriptor の redaction metadata（`argument_audit`・`result_audit`）を使わない呼び出しが残る。§11.3 の「Phase 6 の audit sink はこの metadata を使う」に対し、引数の数が `MAX_AUDITED_HOST_ARGUMENTS`（256）を超える呼び出しと、execution ごとの要素（引数の数 + 結果の 1）の総数の上限 `MAX_AUDITED_HOST_VALUE_ELEMENTS_PER_EXECUTION`（4096）の残りを超える呼び出しは、host-call triple の request の `arguments` と response の `body` が metadata によらず 1 つの `Omitted { class: Body, original_bytes: 0 }` で、型名・長さを出さない（宣言より狭い側で、本文は出ない。[決定性・実行時監査仕様](determinism-and-audit.md) の逸脱一覧の §9.1 の行）。監査に載る metadata の量を script の決める引数の数・呼び出しの回数から切り離すための上限で、それ以外の呼び出しは metadata どおりに畳む（audit-host-function-metadata の Q25=A・Q30=A）。延期先は未定（上限を外せる形〔上の D-107 の順を直して arity の上限で縛れるようにするなど〕を決めるスライス） | §11.3 | audit-host-function-metadata |
| `path_exists` / `is_file` / `is_dir` が adapter の `metadata` の失敗をすべて `false` に畳む。目標（§4 の `AdapterError::Host` の「script 操作中は canonical `host` error にし `null`/`false` へ潰さない」、§8.3 契約3 の `SecureResolutionUnsupported` → code `secure_resolution_unsupported` の catch 可能な `host` error、[ロードマップ](roadmap.md) REV-022 の「denial と OS 失敗を区別」）に対し、3 個が共有する `fs_metadata_kind`（`src/builtin_core.rs`）は route が通った後の `root.adapter.metadata(..)` の `Err(_)` を種類によらず `Ok(None)`（= 不存在、builtin の戻り値 `false`）にする。I/O 失敗・権限不足・root 外へ逃げる symlink（`AdapterError::Host`）も `SecureResolutionUnsupported` も、`AdapterError` に `Control` が入ればそれも、script からは「無い」と区別できない。OS の adapter は not-found も `AdapterError::Host` で返す（`src/capability.rs` の `os_secure::metadata` は "metadata target not accessible"、Unix の `DenyAll` が通る `src/capability/unix_fd.rs` の `Root::metadata` は "filesystem operation failed"）ので、今は not-found とそれ以外を adapter の戻り値で見分けられない。route の拒否（`sandbox` / `argument`）は今も error のまま。監査付きの実行では、audit-fs-builtin-scope の後もこの失敗は triple に Allow / `Success` / response body `false` として残る（[決定性・実行時監査仕様](determinism-and-audit.md) の audit-fs-builtin-scope 小節の範囲外）。audit-fs-builtin-scope の審査の引き継ぎ（PR #684）。解消は `fix-fs-metadata-host-error` | §4・§8.3 | C5-c（`fs_metadata_kind` の畳み込み） |
| `SecureResolutionUnsupported` を、script の filesystem 操作で code `secure_resolution_unsupported` の `host` error にしない。目標（§4 の error projection、§8.3 契約3）に対し、`read_file`・`read_lines`・`write_file`・`append_file`・`mkdir`・`remove`・`remove_tree`・`rename`・`file_size` は `fs_host_error`（`src/builtin_core.rs`）が adapter の失敗を種類によらず category `filesystem` に写し、`list_dir` は `fs_list_error` が `DirectoryReadFailed`・`NonUtf8EntryName` 以外を `filesystem` に写す。`remove_dir` は種類を見ずに `directory_not_empty` に写す（非空以外の失敗の category は [言語仕様](language-spec.md) の逸脱一覧の `remove_dir` の行）。`path_exists`・`is_file`・`is_dir` が `false` に畳む差は上の別の行が持つ。catch 可能な `host` error である点は目標どおりで、操作は拒否され、違うのは category だけである。script からは、安全に解決できない拒否と、存在しないパスなどの I/O の失敗を見分けられない。CLI では、別の root への `rename`（`OsDirectoryHandle::rename` が `policy_id` の違いでこの variant を返す）が `host function の実行に失敗しました: rename (filesystem)` になる（main a418c5a の macOS で、safe profile の `--fs-root` 2 つを tree・`--vm` で実行して確かめた。ほかの操作はコードを読んだだけ）。link の経路（`src/embedding.rs` の `adapter_error_to_link_error`）は定めどおり `secure_resolution_unsupported` にする。loop:drift #755 D-207 | §4・§8.3 | C5-c（`fs_host_error` の写像） |
| `list_dir` が件数・byte の上限を見る前に directory の全 entry を溜める。目標（§8.3 の `DirectoryHandle::list` の `max_entries` と §4 の `CapabilityCallContext` の `check_control` / `reserve`、§7・§10 と同じ「有限の上限 N なら N+1 を溜める前に止める」形）に対し、`dispatch_filesystem_capability` の `"list_dir"`（`src/builtin_core.rs`）は `root.adapter.list(&target.path, None)` と `max_entries` 無しで呼び、OS の adapter（`src/capability.rs` の `os_secure::list`。Unix の `DenyAll` は `src/capability/unix_fd.rs` の `Root::list`）は directory の全 entry について名前と entry ごとの種別（`os_secure::list` は `symlink_metadata`、`Root::list` は `statat`）を `Vec` に溜めて返す。件数の検査（`check_collection_size`、`max_collection`）と response bytes の課金（`host_response_bytes`・`host_call_bytes`）はその後で、溜める間と entry ごとの種別の取得の間に予算・deadline・cancel の点は無い。大きい directory では上限を超える件数の entry と OS 呼び出しを済ませてから止まる。上の有限の byte 上限 N の行（`read_file` / `read_lines`・module source・`input`）とは別の経路である。audit-fs-builtin-scope の審査の引き継ぎ（PR #684）。解消は `fix-list-dir-bounded-entries` | §4・§8.3・§19 | C5-c（`list_dir` の adapter 呼び出し） |
| VM と compiler には登録 host function を呼ぶ経路が無い。§17 は tree/VM/compiler の callable resolution を「user binding → public builtin → host registry」の共通 resolver とし、§19 の CAP-AT-20 は tree/VM/compiler の一致を求めるが、`src/vm.rs`・`src/compiler.rs` は `HostFunctionRegistry` も host function も参照しない。`EngineBuilder::build`（`src/embedding.rs`）が空でない host function registry と `VmExperimental` の backend の同時設定を `ConfigError::HostFunctionsWithExperimentalBackend` で拒否するので、実行時に tree と VM で host function の解決が食い違う経路は無い。差の中身と延期先（E9 の残り）は [組み込みAPI仕様](embedding-api.md) の逸脱一覧の `HostFunctionsWithExperimentalBackend` の行が持つ。loop:drift #711 D-177（判断役が選択 Q1=A。理由: 各 spec の逸脱一覧がその spec の目標との差の正本であり、行が無いと本書 §17 だけを読む人には VM / compiler の共通 resolver が満たされているように読めるため。中身は組み込みAPI仕様の行への参照にして、事実の記述は 1 か所のままにする） | §17・§19 | vm-engine-run-route（E9 の残りへ延期） |
| resolver の `ModuleSource::read_chunk` が長さ 0 の `ModuleChunk::Bytes` を返しても link を止めない。§10 は長さ 0 の `Bytes` を `resolver_contract_violation` で拒否すると定めるが、`read_module_source`（`src/embedding.rs`）は max を超える chunk だけを拒否し、長さ 0 の chunk は連結して次の chunk を読む。ループの中で見るのは cancellation だけなので、空の chunk を返し続ける resolver が相手だと host が cancel するまで link が終わらない（コードを読んで確かめた。実行での再現はしていない）。長さ 1 以上の chunk を終わりなく返す source は上の有限の byte 上限 N の行が持つ別の差である。ループが deadline を見ないことは本行では直らず残り、[組み込みAPI仕様](embedding-api.md) の逸脱一覧の `Engine::link` が link の途中で deadline を判定しない行（§5、延期先は fix-link-deadline-check）が持つ。loop:drift #711 D-178（判断役が選択 Q1=A） | §10 | C11 |
| CAP-AT-27 の静的検査が、照合の文字列にない形の ambient な直接利用を検出しない。§19 の CAP-AT-27 は fs・stdio・process exit・network の直接利用 0 を目標にするが、`tests/ambient_access_audit.rs` の `PATTERNS` は key ごとに照合の文字列を列挙して決めているので、列挙にない形は素通りする。(1) `stdio` の key の照合は `io::stdin`・`io::stdout`・`io::stderr` だけで、`println!`・`eprintln!`・`print!`・`eprint!`・`dbg!` のマクロ（`std::io` の名前を書かずに process の stdout・stderr へ書く）を検出しない。(2) `fs` の key の照合は `std::fs` だけで、`std::path::Path`／`PathBuf` のメソッド（`exists`・`try_exists`・`is_file`・`is_dir`・`is_symlink`・`metadata`・`symlink_metadata`・`read_dir`・`read_link`・`canonicalize`）による filesystem の利用と、`std::os::<platform>::fs`（`std::os::unix::fs::symlink`・`std::os::windows::fs::symlink_file` など）を検出しない。(3) `net` の key の照合は `std::net` だけで、`std::os::unix::net`（`UnixStream`・`UnixListener` など）を検出しない。(4) `process` の key の照合は `std::process` の 4 つの item だけで、`std::os::unix::process::parent_id` を検出しない。(5) `thread` の系の key の照合は `spawn`・`Builder`・`park*`・`sleep` と `use std::thread` だけで、thread を作る `std::thread::scope`（`use std::thread::scope` の取り込みを含む）を検出しない（CAP-AT-27 の対象外で、原則 1・3 の側）。(6) `env` の key（52-57 行）の照合は `std::env::` と `use std::env` だけで、`std::env` の名前を書かずに process の環境を読む `std::path::absolute`（相対 path のとき process の current directory を読む。`Path`／`PathBuf` のメソッドではなく自由関数で、(2) の列挙にも入らない）と `std::backtrace::Backtrace::capture`・`force_capture`（環境変数 `RUST_BACKTRACE`・`RUST_LIB_BACKTRACE` を読み、解決のとき実行ファイルの debug 情報を filesystem から読む）を検出しない。(7) clock の系の key（`SystemTime`・`Instant::now`・`UNIX_EPOCH`）と `thread::sleep`・`thread::park*` の key は、時間を区切って待つ `std::sync::Condvar::wait_timeout`・`wait_timeout_while` と `std::sync::mpsc::Receiver::recv_timeout`（std の中で monotonic clock を読み、`thread::sleep`・`park_timeout` と同じく時間だけ thread を止める）を検出しない（(5) と同じく原則 1・3 の側）。`std::thread::current`・`available_parallelism` は manifesto-check-ambient-surface の実装範囲 4 で検出しないと決めたもので、本行に含めない。同ファイル冒頭の「限界」にも、§18 の manifesto-check-ambient-surface 小節の「検査の限界」にも (1)〜(7) は書かれていない。(1)〜(7) は同じ原因（照合の文字列を key ごとの名前の列挙で決めている）の取りこぼしで、名前を列挙する照合では、std の間接的な入口（別名・再 export・外部 crate を通した呼び、ここに挙げていない std の関数で OS 資源〔env・clock・fs・net・process・stdio〕を読むもの）をすべて拾えるとは言えない。(1)〜(7) を足しても列挙の外は残りうるので、検査で固定できるのは「列挙した入口が許可の外で 0」までである。2026-12-09（main 9e945cd）に `src/` を各形で grep した該当: (1) は `src/main.rs`（CLI adapter）の外では `src/bin/gen_builtins_doc.rs`（開発用の生成ツール）と `src/vm.rs` の `#[cfg(test)] mod heap_scope_charge_cost_tests` の中だけ。(2) は `src/capability.rs`（`fs` の許可がある OS adapter）の外では `#[cfg(test)]` の中だけ（`src/vm.rs` の 5284-5382 行、`src/embedding.rs` の 9593 行）。(3)〜(7) は 0 件（(6) は `path::absolute`・`absolute(`・`Backtrace`・`backtrace::`、(7) は `wait_timeout`・`recv_timeout`・`Condvar`・`mpsc` で grep）。lib の production コードに許可の外の該当は無く、差は今後足される呼びを検査が止めないことにある。探し方は `\.(exists|try_exists|is_file|is_dir|is_symlink|symlink_metadata|read_dir|read_link|canonicalize)\(`・`\.metadata\(\)`・`std::os::`・`thread::(scope|yield_now|available_parallelism|current)`・`from_raw_fd`・マクロ名の正規表現 1 種類で、別名・再 export・外部 crate を通した形（production の直接依存は Unix の `rustix` のみで、その直接利用は `rustix` key で検査する）は上の「限界」の行の扱いのまま残りうる。[組み込みAPI仕様](embedding-api.md) の phase1-emb-gate-engine-lifecycle 小節の EMB-AT-05（compile 時の OS 呼び出し 0）はこの検査に拠る。phase1-emb-gate-engine-lifecycle の審査の引き継ぎ（PR #724、(1) は https://github.com/kamonabe1927/Tsumugi/pull/724#issuecomment-7563721057 、(2)・(3) は https://github.com/kamonabe1927/Tsumugi/pull/724#issuecomment-7564023492 、(4)・(5) は同じ原因を設計役が grep で探して足したもの、(6) は https://github.com/kamonabe1927/Tsumugi/pull/724#issuecomment-7564263387 、(7) は 3 件目を受けて設計役が std の入口を探して足したもの。原則 2・9）。解消は `fix-ambient-audit-pattern-gaps`（列挙を広げるか、許可する入口の側を列挙する形に変えるかは、そのスライスの設計で決める） | §7・§19 | manifesto-check-ambient-surface（`PATTERNS` の `stdio`・`fs`・`net`・`process`・`thread`・`env`・clock の系の key の照合の文字列） |
| Unix の `FollowWithinRoot`・`OperateOnFinalEntry`（legacy profile）と Windows の全 policy では、root の判定と利用を同じ handle に束縛していない。`os_secure` が検査後に path を再解決するため、symlink の差し替え race が残る（AUD-020）。また、どの platform でも存在しない `PATH` を `--fs-root` に指定して起動できる。Unix の `DenyAll` は構築時の失敗を保持し、後で directory が作られても操作を拒否する。 | §8.3・§14.1 | Unix の残る policy は fix-fs-handle-bind-follow-policy、Windows は fix-fs-handle-bind-windows。存在しない `PATH` を起動時の error にするスライスは無い |
| Windows の `DenyAll` では、metadata（`follow_final=true`。 `path_exists`・`is_file`・`is_dir`・`file_size`）が契約4 に反して root 内を指す final symlink を追従する。 | §8.3 | fix-fs-handle-bind-windows |
| Windows の OS adapter の削除の経路（`os_secure::remove` の 3 つの腕。builtin の `remove`・`remove_dir`・`remove_tree`）が、junction を §8.3 adapter 契約3 のとおりに拒否せず消しうる。契約3 は junction / mount point を含む path を、remove でも symlink policy の判定より先に fail closed（`AdapterError::Host("reparse point denied")`）で拒否すると定める。腕ごとの差（main `db236c4` の `src/capability.rs` をコードとコメントで読んで確かめた。Windows での実行は確かめていない）: (1) `FileOrSymlink`（`remove`、`2152-2160` 行）は `reject_if_unsafe_reparse`（`1886-1900` 行）を呼ぶが、この関数は「reparse 属性が立ち、かつ `is_symlink()==false`」だけを拒否する。`reject_if_rename_reparse` の doc comment（`1902-1910` 行）が書くとおり、junction を `is_symlink()==true` と報告する環境（実機 Windows で観測。std・OS の版で揺れる）では junction がこの検査を通り、`remove_entry_by_kind` の `fs::remove_dir` で消える。Windows だけの既存テスト `windows_dir_symlink_and_junction_remove_use_remove_dir`（`3693-3718` 行）は junction の `FileOrSymlink` での削除の成功を期待しており、契約3 の文と食い違う。(2) `EmptyDirectory`（`remove_dir`、`2161-2164` 行）は final entry を lstat せず `reject_if_unsafe_reparse` も呼ばずに `fs::remove_dir` を呼ぶので、`is_symlink()` の報告によらず junction も dir symlink も拒否しない（Windows の `remove_dir` は junction・dir symlink の link 自体を消しうる）。Unix では directory への symlink に対する `remove_dir` は失敗して `host` error になるので、dir symlink への `remove_dir` の結果も OS で分かれうる。(3) `Tree`（`remove_tree`、`2165-2178` 行）は `reject_if_unsafe_reparse` の後、final が `is_symlink()` なら `remove_entry_by_kind` で消すので、(1) と同じ原因で junction がすり抜けて消える。どの腕も、中間 component は共通の `resolve`（`1955-1961` 行）が同じ `reject_if_unsafe_reparse` で検査するので、junction を `is_symlink()==true` と報告する環境では中間の junction が契約3 の拒否ではなく symlink policy の判定（`DenyAll` は拒否、`FollowWithinRoot` は root 内へ拘束して辿る）に回る。同じ関数に拠るので、削除以外の操作（`open_file`・`metadata`・`list` の final entry の検査、`2019`・`2072`・`2101` 行）にも同じ穴がある（契約3 はこれらでも拒否を求める）。削除系のうち `rename` の src と上書きされる既存 dst は `reject_if_rename_reparse`（reparse 属性か `is_symlink()` の論理和）で一律に拒否しており、この穴は無い。in-memory などの非 OS の adapter と secure handle の無い platform の `remove` は `SecureResolutionUnsupported` を返すだけで junction の経路は無い。`remove_tree` が directory の中の entry を消す `fs::remove_dir_all` の中の挙動は、契約3 の「junction を含む path」の対象（操作に渡した path の component と final entry）に当たらないので本行に含めない。junction・dir symlink への削除の結果が環境・OS で分かれうる（[マニフェスト](manifesto.md) 原則 5。契約3 の保証がテストで裏付けられていない点で原則 9）。fix-remove-rejects-plain-dir の設計 PR #739 の審査（manifesto-gate）の引き継ぎで見つけた（(1) は 1 回目、(2)・(3) は 2 回目の審査。その PR は作っても広げてもいない。中間 component と削除以外の操作は、引き継ぎを受けて設計役が `reject_if_unsafe_reparse` の呼び出しを全件見て足した） | §8.3 | C5（OS adapter）。直すスライスは fix-remove-junction-contract3（削除の経路の 3 つの腕。中間 component と削除以外の操作を同じスライスに入れるか別のスライスに分けるかは、その設計で §14.1 に照らして決める） |
| legacy profile の filesystem が、相対 path を start 時の CWD の snapshot でなく、操作のたびに読む process の CWD で絶対化する。`FilesystemCapability::new_legacy` の `LegacyFsTranslator::translate` が `legacy_lexical_check` → `absolutize_lexical`（`src/capability.rs`）で `std::env::current_dir` を呼ぶため、host が実行の途中や実行の間に CWD を変えると、同じ capability の同じ相対 path の route 先が変わりうる。CLI は起動後に CWD を変えないので影響を受けない。§14.3 は、旧 relative path を start 時の snapshot CWD で route するとする。後続のスライス rev-014-legacy-cwd-snapshot で直す（main `c5fc16e` のコードを読んで確かめた。実行での再現はしていない） | §14.3 | 既存の挙動（placeholder-rev-014 の設計で確認） |

## 1. 目的と規範範囲

本文書は、[ロードマップ](roadmap.md) Phase 2のdeny-by-default capability modelを固定する先行規範仕様である。外部状態へ触れる操作を実行単位で明示grantし、process environment、argv、clock、stdio、filesystem、processからambient authorityを除去する。

次期言語挙動、CLI、canonical errorとscript catch可否は[次期意味論・実装決定](semantic-decisions.md)、Phase 3/4の公開API・budget・state・transactionは[実行予算・協調実行仕様](execution-control.md)、Phase 5/6のaudit schemaとfail-closedは[決定性・実行時監査仕様](determinism-and-audit.md)、Phase 0の保証境界は[脅威モデル](threat-model.md)に従う。本書のPhase 2先行型はそれら最終契約の内部subsetとし、同じbuildへ旧型・旧event・旧adapter契約を併存させない。

## 2. Phase境界と原則

| Phase | 本文書と後続正本の境界 |
|---|---|
| 2 | empty default、grant/freeze、operation分離、同期Ready adapter、事前deny、path-handle認可、snapshot、host registry metadata、CLI profile、ambient実装削除 |
| 3 | [実行予算・協調実行仕様](execution-control.md)の有限budget、reservation、deadline、実行中cancelをadapterへ伝播 |
| 4 | 同文書のcooperative adapter extension、`Pending` ticket/waker、backpressure。同期traitの意味は変更しない |
| 6 | [決定性・実行時監査仕様](determinism-and-audit.md)のcanonical event、sequence、redaction、fail-closed sink |
| 7 | capability matrix、race/stress、budget/audit完全性の継続gate |

本書の目標の章にある「Phase 2は…まで、Phase 3で…」の書き方は、上の表に沿った目標の段階分けであり、現在の実装状態の注記ではない。到達していないPhaseの項目は逸脱一覧の行が持つ（判断役が選択（issue #420）、D-112 Q1=A）。理由: 上の表のPhase境界は目標の構造そのもので、§19の受入基準と§18のPhase列も同じ段階を持つ。本文から段階を消すとその対応が読めなくなり、Phase 3/4の受け皿（課金・N境界・`Control`）まで落とすと[マニフェスト](manifesto.md)原則3・4の目標がspecから消える（冒頭のissue #263 Q2=Aが退けた方向）。現状を逸脱一覧だけが持てば、本文に現状を書かずに済む（[ドキュメント運用ガイド](documentation-guide.md)「逸脱一覧の持ち方」、原則8・9）。採らなかった案（段階の修飾を本文から消し最終の形だけを書く）は、書き換えが広く、未到達の項目が逸脱一覧に無いという元のずれも直らない。段階分けとして残すのはPhaseの区切りだけで、スライス名・時点・「実装済み」などの現状の注記は本文に置かない。

原則:

1. `CapabilitySet::empty()`が唯一のlibrary既定値で、全外部操作を拒否する。CLI profileはこのempty setから必要なadapterを明示grantして構築する。
2. grantはhostだけが行う。scriptはcapabilityを生成、列挙、複製、grant、revokeできない。
3. setはstart時freezeされ、実行中のgrant/revokeはない。取消はexecution全体をcancelし、新setで再実行する。
4. denialは対象OS API、resolver、host callbackより前に成立する。script実行中のoperation denialは[次期意味論・実装決定](semantic-decisions.md)第3節のcatch可能なcanonical `capability` / `sandbox` errorで、未捕捉時は`RuntimeError`となる。link/import等handler開始前のdenialだけがcatch不可terminal `Denied`となる。budget超過、deadline、cancel、audit fail-closed、`InternalFailure`等の制御・基盤terminalはscriptからcatchできない。
5. Environment、Clock、Stdin、Stdout、Filesystem各操作、ProcessExit、ModuleResolver、HostFunctionを別authorityとし、一方から他方を導出しない。
6. adapterは`Send + Sync`である。Phase 2同期traitはcaller thread上で有限時間にReady相当の結果を返す。Phase 4 cooperative extensionだけが`Pending`を返し、同期traitを暗黙に別threadへ移さない。HTTP/DB/mail/queueはcoreへ入れずhost adapterとする。

## 3. 共通公開型とconstructor

```rust
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum CapabilityKind {
    Environment,
    Clock,
    Stdin,
    Stdout,
    Filesystem,
    ProcessExit,
    ModuleResolver,
    HostFunction,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct CapabilitySetId([u8; 32]);

impl CapabilitySetId {
    pub const fn as_bytes(&self) -> &[u8; 32];
}

#[derive(Clone)]
pub struct CapabilitySet(Arc<FrozenCapabilities>);

impl CapabilitySet {
    pub fn empty() -> Self;
    pub fn builder() -> CapabilitySetBuilder;
    pub fn id(&self) -> CapabilitySetId;
    pub fn contains(&self, kind: CapabilityKind) -> bool;
}

pub struct CapabilitySetBuilder { /* mutable, !Clone */ }

impl CapabilitySetBuilder {
    pub fn environment(self, value: EnvironmentSnapshot) -> Result<Self, ConfigError>;
    pub fn clock(self, value: Arc<dyn Clock>) -> Result<Self, ConfigError>;
    pub fn stdin(self, value: Arc<dyn Input>) -> Result<Self, ConfigError>;
    pub fn stdout(self, value: Arc<dyn Output>) -> Result<Self, ConfigError>;
    pub fn filesystem(self, value: FilesystemCapability) -> Result<Self, ConfigError>;
    pub fn process_exit(self, value: ProcessExit) -> Result<Self, ConfigError>;
    pub fn module_resolver(self, value: Arc<dyn ModuleResolver>) -> Result<Self, ConfigError>;
    pub fn grant_host_function(self, id: HostFunctionId) -> Result<Self, ConfigError>;
    pub fn build(self) -> CapabilitySet;
}
```

同kind二重設定は`ConfigError::DuplicateCapability`で、後勝ちにしない。host function grantだけは異なるIDを複数追加でき、同ID重複はconfiguration error。setからadapterを取り出すpublic getterはない。

`clone()`は同じimmutable authorityへのshallow cloneで、set IDと権限は同一。revoke APIは存在しない。

### 3.1 CapabilitySetId encoding

IDは認可tokenではなくpolicy相関IDである。SHA-256入力の全整数はunsigned big-endian、u128 policy/function IDは16 byte big-endian、文字列は`u64(length) || UTF-8 bytes`とする。

固定tag:

| 型 | tag |
|---|---|
| CapabilityKind | Environment=`0x01`, Clock=`0x02`, Stdin=`0x03`, Stdout=`0x04`, Filesystem=`0x05`, ProcessExit=`0x06`, ModuleResolver=`0x07`, HostFunction=`0x08` |
| DataClassification | Public=`0x00`, Sensitive=`0x01`, Secret=`0x02` |
| SymlinkPolicy | DenyAll=`0x00`, FollowWithinRoot=`0x01`, OperateOnFinalEntry=`0x02` |
| FsOperation | Read=`0x01`, Write=`0x02`, Create=`0x03`, Delete=`0x04`, Metadata=`0x05`, List=`0x06`, Import=`0x07`, RecursiveDelete=`0x08` |

`entry_count`は存在するCapabilityKind group数で、host functionが複数でも1 groupと数える。groupはCapabilityKind tag昇順、environment key/mountはUTF-8 byte列昇順、host function IDは16 byte値昇順。empty setも同じdomainと`entry_count=0`でhashする。

```text
"TSUMUGI-CAPSET-V1\0"
|| u64(entry_count)
|| each group:
   capability_kind_tag
   Environment: u64(key_count) || each str(key) || classification_tag
                // value本文は含めない。policy IDでありinput identityではない
   Clock: clock_policy_id[16]
   Stdin: input_policy_id[16]
   Stdout: output_policy_id[16]
   Filesystem: filesystem policy encoding（第8.6節）
   ProcessExit: process_exit_policy_id[16]
   ModuleResolver: resolver_policy_id[16]
   HostFunction: u64(count) || sorted host_function_id[16]
```

adapter policy IDはhostが構成内容ごとに変える非zero u128で、pointer addressを使わない。

## 4. Adapter controlとerror

```rust
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AdapterError {
    Host(HostError),
    Control(ControlStop),
    SecureResolutionUnsupported,
}

pub struct CapabilityCallContext<'a> { /* field private */ }

impl CapabilityCallContext<'_> {
    pub fn execution_id(&self) -> ExecutionId;
    pub fn deadline(&self) -> MonotonicInstant;
    pub fn cancellation(&self) -> &CancellationToken;
    pub fn check_control(&mut self) -> Result<(), ControlStop>;
    pub fn reserve(&mut self, request: BudgetRequest)
        -> Result<BudgetReservation, ControlStop>;
}
```

`ControlStop`、`BudgetRequest`、reservationのreserve/commit/refund、`MonotonicInstant`は[実行予算・協調実行仕様](execution-control.md)第3・7節を唯一の正本とする。独立した`BudgetFailure`、optional deadline、未計測時に成功するpublic `charge` APIを作らない。adapterはcall前、bounded block中に可能な地点、return前に`check_control`し、外部効果またはallocation前にatomic reservationを得る。

error projectionはvariantごとに分離する。script操作中の`AdapterError::Host`だけをsanitized canonical `host` errorとしてcatch可能にし、`SecureResolutionUnsupported`は第8.4節のfilesystem操作に限って同じchannelへ投影する。`AdapterError::Control`はcatch可能なlanguage errorへ変換せず、`ControlStop`のvariantに応じてterminal `BudgetExceeded` / `DeadlineExceeded` / `Cancelled`へだけ投影する。link/control-plane中のhost failureはterminal `HostError`とする。

script操作中のnon-filesystem capability denialは、[次期意味論・実装決定](semantic-decisions.md)第3.4節の「host function capability拒否」を共通のcanonical projectionとして使う。adapter-backed builtinの`{name}`は閉じた集合`env` / `now` / `input` / `print` / `exit`から選び、登録host functionではcatalogに固定した公開名を使う。filesystem denialだけは同節の`sandbox` projectionを使う。これはadapter-backed builtinをnative host functionとみなす分類ではなく、公開error kind/messageを一意にする互換境界である。

Phase 2の各同期traitは`may_block = false`で、caller thread上で有限時間に完了する場合だけ登録できる。Phase 4では同文書第6.2節の`CooperativeAdapter<Request, Response>` / `HostCallPoll::{Ready, Pending}` / `HostCallTicket`を対応request/response型へ追加できる。`Pending`はcooperative extensionだけが返し、同期traitのsignatureや意味を変更しない。両実装は同じcapability decision、budget、deadline、cancellation、call ID、audit lifecycleを共有する。

Phase 6のaudit emitterはprivate fieldとしてcontextへ追加するが、adapterから任意event名を発行するAPIは公開しない。core dispatcherだけがcanonical eventを生成する。

## 5. Environment snapshotとarguments

```rust
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum DataClassification { Public, Sensitive, Secret }

#[derive(Clone)]
pub struct EnvironmentValue {
    value: String,
    classification: DataClassification,
}

impl EnvironmentValue {
    pub fn new(value: impl Into<String>, classification: DataClassification)
        -> Result<Self, ConfigError>;
    pub fn expose_to_script(&self) -> &str;
    pub fn classification(&self) -> DataClassification;
}

#[derive(Clone)]
pub struct EnvironmentSnapshot(Arc<BTreeMap<String, EnvironmentValue>>);

impl EnvironmentSnapshot {
    pub fn empty() -> Self;
    pub fn from_entries(
        entries: impl IntoIterator<Item = (String, EnvironmentValue)>,
    ) -> Result<Self, ConfigError>;
    pub fn keys(&self) -> impl Iterator<Item = &str>;
    pub(crate) fn get(&self, key: &str) -> Option<&EnvironmentValue>;
}
```

key/valueはUTF-8、NULなし。keyは1..=256 bytes、重複keyはerror。snapshotはstart前に完成し、run中にprocess environmentを再読しない。

- Environment capabilityなしの`env()`はenvironment adapter call 0で内部`Denial`を生成し、script実行中はsanitized canonical `capability` errorとしてcatch可能にする。未捕捉時は`RuntimeError`であり、terminal `Denied`にはしない。
- capabilityあり・keyなしは`null`。
- safe profileはprotected runtime keyをsnapshotへ入れない。CLIの`--allow-env`とlegacy profileにも同じ判定を使う。
- protected判定はWindowsではkeyをUnicode uppercase化して`TSUMUGI_` prefixと比較し、その他OSではcase-sensitiveに`TSUMUGI_` prefixと比較する。これにより`tsumugi_*`とUnicode case aliasもWindowsで拒否する。
- custom embedding hostがprotected keyを明示投入する場合は`Secret`必須であり、CLI互換profileの保護とは別のtrusted-host操作とする。
- argumentsはEnvironmentではなく`ExecutionRequest.arguments`。空snapshotが既定でprocess argvへfallbackしない。

## 6. Clock

```rust
pub trait Clock: Send + Sync + 'static {
    fn policy_id(&self) -> NonZeroU128;
    fn now_utc(
        &self,
        context: &mut CapabilityCallContext<'_>,
    ) -> Result<SystemTime, AdapterError>;
}
```

`now()`はこのtraitだけを使う。deadlineはscript用ClockでなくEngineのmonotonic clockを使う。test utilityとして`FixedClock`を提供する。Clockなしの`now()`はtrait call 0で内部`Denial`を生成し、script実行中はcatch可能なcanonical `capability` error、未捕捉時は`RuntimeError`とする。

`now()`は、Clockが返した時刻を、その時刻以下の最大の整数のUNIX秒（`Int`）へ写す。UNIX epochより前の時刻も同じく切り下げる（−0.5秒は`-1`）。変換はcheckedで行い、`Int`に収まらない秒はcatch可能な`int_overflow` error（`現在時刻を Int で表現できません`）にし、wrapもpanicもしない。`AdapterError::Host`はcatch可能なcanonical `host` errorとし、`AdapterError::Control`は第4節どおりterminal outcomeへ投影する（判断役が選択（PR #893）、Q1=A・Q2=A・Q3=A。§18「placeholder-rev-019 実装スライス」の決定記録）。

## 7. Stdin / Stdout

```rust
pub trait Input: Send + Sync + 'static {
    fn policy_id(&self) -> NonZeroU128;
    fn read_line(
        &self,
        context: &mut CapabilityCallContext<'_>,
        limit: ReadLimit,
    ) -> Result<InputLine, AdapterError>;
}

#[derive(Clone, Copy, Debug)]
pub struct ReadLimit { pub max_bytes: Option<NonZeroU64> }

pub enum InputLine { Line(String), Eof }

pub trait Output: Send + Sync + 'static {
    fn policy_id(&self) -> NonZeroU128;
    fn write_all(
        &self,
        context: &mut CapabilityCallContext<'_>,
        bytes: &[u8],
    ) -> Result<(), AdapterError>;
    fn flush(
        &self,
        context: &mut CapabilityCallContext<'_>,
    ) -> Result<(), AdapterError>;
}
```

- Inputなしの`input()`はInput adapter call 0で内部`Denial`を生成し、script実行中はcatch可能なcanonical `capability` error、未捕捉時は`RuntimeError`とする。EOFは`null`、`AdapterError::Host`はcatch可能なcanonical `host` errorで、`null`へ潰さない。`AdapterError::Control`は第4節どおりterminal outcomeへ投影する。
- Input adapterはincremental readし、finite limit NならN+1 byteを蓄積する前に`AdapterError::Control(ControlStop::BudgetExceeded(_))`。改行なしも同じ。
- Outputなしの`print`はOutput call 0で内部`Denial`を生成し、script実行中はcatch可能なcanonical `capability` error、未捕捉時は`RuntimeError`とする。grant時はUTF-8 bytes+改行をlogical write前に一括chargeする。
- 残量NならN bytes成功、N+1は`Output::write_all` call 0でBudgetExceeded。
- Phase 2はtraitとdeny/error分離まで、有限meterとN境界はPhase 3。

## 8. Filesystem

### 8.1 操作粒度

```rust
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum FsOperation {
    Read,
    Write,    // 既存file overwrite/append
    Create,   // 新規file/directory/destination entry
    Delete,
    Metadata,
    List,
    Import,
    RecursiveDelete, // 再帰削除（`remove_tree`）。Delete から暗黙昇格しない
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum SymlinkPolicy {
    DenyAll,
    FollowWithinRoot,
    OperateOnFinalEntry,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct MountName(String);

impl MountName {
    pub fn new(value: impl Into<String>) -> Result<Self, ConfigError>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone)]
pub struct FilesystemRoot {
    pub mount: MountName,
    pub policy_id: NonZeroU128,
    pub operations: BTreeSet<FsOperation>,
    pub symlink_policy: SymlinkPolicy,
    pub adapter: Arc<dyn DirectoryHandle>,
}

impl FilesystemRoot {
    pub fn new(
        mount: MountName,
        policy_id: NonZeroU128,
        operations: BTreeSet<FsOperation>,
        symlink_policy: SymlinkPolicy,
        adapter: Arc<dyn DirectoryHandle>,
    ) -> Result<Self, ConfigError>;
}

#[derive(Clone)]
pub struct FilesystemCapability { roots: Arc<[FilesystemRoot]> }

impl FilesystemCapability {
    pub fn new(roots: impl IntoIterator<Item = FilesystemRoot>)
        -> Result<Self, ConfigError>;
    pub fn roots(&self) -> impl Iterator<Item = &FilesystemRoot>;
}
```

`MountName`はASCII `[A-Za-z][A-Za-z0-9_-]{0,31}`。mount重複と空operationsはconfiguration error。同じpolicy IDは、同じadapter Arc・operations・symlink policyへ別mount aliasを付ける場合だけ許可する。`FilesystemRoot::new`は`adapter.policy_id()`と`adapter.symlink_policy()`が指定値と一致することを検証する。script filesystem operationでmountまたはoperationが不足する場合はadapter/OS call 0で内部`Denial`を生成し、catch可能なcanonical `sandbox` errorへ変換する。未捕捉時は`RuntimeError`であり、handler開始前のlink/importだけがterminal `Denied`となる。

`FsOperation`の並びと名前は§3.1のtag（`RecursiveDelete`=`0x08`が末尾）・§8.4・§12と一致させる。`RecursiveDelete`はこの列挙から漏れていたため足した（loop:drift #263 D-4。§3.1・§8.4・§12に合わせる案〔Q3=A〕は返信なしのため推奨案で確定、[開発ループ手順書](loop-runbook.md) §7.5、issue #263 Q3=A）。理由: §3.1・§8.4・§12と実装はすでに`RecursiveDelete`を独立した操作として持ち、再帰削除を`Delete`と別に明示grantする形が[マニフェスト](manifesto.md)原則2に合う。

### 8.2 Script pathとrouting

```rust
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RelativePath { components: Arc<[String]> }

impl RelativePath {
    pub fn components(&self) -> impl Iterator<Item = &str>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PathError {
    Empty,
    ContainsNul,
    Absolute,
    DotComponent,
    ParentComponent,
    EmptyComponent,
    BackslashSeparator,
    ColonInComponent,
    InvalidMountName,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FilesystemTarget {
    pub mount: MountName,
    pub path: RelativePath,
}

impl FilesystemTarget {
    pub fn parse(script_path: &str) -> Result<Self, PathError>;
}
```

規範syntaxは`@MOUNT/component/component`。unqualified `component/component`はmount名`default`へparseする。mountは完全一致し、prefix一致や登録順fallbackをしない。

relative componentはUTF-8、1 byte以上、NULなし。`/`だけをseparatorとし、absolute `/`、`.`、`..`、空component、backslash、drive prefix、UNCを拒否する。あわせてcomponent内のASCII `:`（Windows ADS / stream指定）を`PathError::ColonInComponent`で拒否する。`@mount`経路（`FilesystemTarget::parse`）とlegacy translator（`LegacyFsTranslator::translate`のComponent::Normal）の両方で適用する。これは先頭drive prefix（`X:`）を表す`PathError::Absolute`とは別概念である（ADSは絶対pathではない）。host platform pathへ変換する前に検証する。`PathError`はcapabilityの有無を調べる前にcatch可能な`RuntimeErrorCode::Argument`へ変換するため、malformed pathとauthority不足のchannelは混在しない。parse後に該当mountがない場合はadapter/OS call 0で内部`Denial { code: ResourceNotGranted }`を生成し、script filesystem operationならcatch可能なcanonical `sandbox` errorへ変換する。

### 8.3 Portable path-handle契約

```rust
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteMode { Truncate, Append }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OpenFileRequest {
    ReadExisting,
    WriteExisting { mode: WriteMode },
    CreateNew { mode: WriteMode },
    Upsert { mode: WriteMode },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntryKind { File, Directory, Symlink, Other }

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublicMetadata {
    pub kind: EntryKind,
    pub size_bytes: u64,
    pub readonly: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DirectoryEntry {
    pub name: String, // 単一の検証済みcomponent。path separatorなし
    pub kind: EntryKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoveKind { FileOrSymlink, EmptyDirectory, Tree }

pub trait DirectoryHandle: Send + Sync + 'static {
    fn policy_id(&self) -> NonZeroU128;
    fn symlink_policy(&self) -> SymlinkPolicy;

    fn open_file(
        &self,
        context: &mut CapabilityCallContext<'_>,
        path: &RelativePath,
        request: OpenFileRequest,
    ) -> Result<Box<dyn FileHandle>, AdapterError>;
    fn create_dir(
        &self,
        context: &mut CapabilityCallContext<'_>,
        path: &RelativePath,
    ) -> Result<(), AdapterError>;
    fn metadata(
        &self,
        context: &mut CapabilityCallContext<'_>,
        path: &RelativePath,
        follow_final: bool,
    ) -> Result<PublicMetadata, AdapterError>;
    fn list(
        &self,
        context: &mut CapabilityCallContext<'_>,
        path: &RelativePath,
        max_entries: Option<NonZeroU64>,
    ) -> Result<Vec<DirectoryEntry>, AdapterError>;
    fn remove(
        &self,
        context: &mut CapabilityCallContext<'_>,
        path: &RelativePath,
        kind: RemoveKind,
    ) -> Result<(), AdapterError>;
    fn rename(
        &self,
        context: &mut CapabilityCallContext<'_>,
        from: &RelativePath,
        to_directory: &dyn DirectoryHandle,
        to: &RelativePath,
        replace: bool,
    ) -> Result<(), AdapterError>;
}

pub trait FileHandle: Send + 'static {
    fn read_to_end(
        &mut self,
        context: &mut CapabilityCallContext<'_>,
        max_bytes: Option<NonZeroU64>,
    ) -> Result<Vec<u8>, AdapterError>;
    fn write_all(
        &mut self,
        context: &mut CapabilityCallContext<'_>,
        bytes: &[u8],
    ) -> Result<(), AdapterError>;
    fn metadata(
        &self,
        context: &mut CapabilityCallContext<'_>,
    ) -> Result<PublicMetadata, AdapterError>;
}
```

adapter契約:

1. root内判定と利用を同じdirectory/file handleへbindする。`canonicalize`でcheck後に元pathを`std::fs`へ渡す実装は禁止。
2. Unix `openat`だけに依存しない。Windows handle、capability filesystem、in-memory adapter等で同じ契約を実現できる。
3. platformがroot拘束とsymlink policyを保証できなければ`SecureResolutionUnsupported`。文字列prefix checkへfallbackしない。script filesystem操作ではcanonical `host` error（code `secure_resolution_unsupported`）へ変換してcatch可能とし、未捕捉なら`RuntimeError`となる。link中のresolverで発生してscript handlerが存在しない場合だけterminal `HostError`へ変換する。対象fileのread/write/deleteは行わない。UnixとWindowsはsecure handleを実装する。Windowsではjunction / mount point等「stdがsymlinkと認識しないreparse point」を含むpathをfail closed（拒否、`AdapterError::Host("reparse point denied")`）し、安全を保証できる通常file/dir/symlinkのみ操作する。この拒否はsymlink policy判定より先に、中間component・open_file（finalが既存のとき）/ metadata / list / remove / renameのsrc・既存dstのいずれでも行う（将来、厳密なreparse tag判定でroot内junction許可を検討）。
4. `DenyAll`は途中/final symlinkを拒否。`FollowWithinRoot`は解決先を同じroot handleへ拘束。`OperateOnFinalEntry`は中間symlinkをroot内へ拘束し、delete/renameおよび`follow_final=false`のmetadataだけがfinal symlink entry自体を扱える。Read/Write/Create/Listはfinal symlinkを拒否する。
5. create/write/appendはdangling final symlinkを追従しない。targetをsecureにbindできなければ拒否。
6. renameはsource `Delete`、destination `Create`、replace時はdestination `Delete`も必要。両handle認可後、単一rename call。
7. case/Unicode aliasはadapterがfilesystem規則でroot内拘束する。Windowsのcase-insensitive aliasと8.3 short nameは`canonicalize`による実体収束でroot内拘束される（別名表記はroot脱出に使えない）。

### 8.4 Operation matrix

| Script operation | Read | Write | Create | Delete | Metadata | List | Import | RecursiveDelete |
|---|:---:|:---:|:---:|:---:|:---:|:---:|:---:|:---:|
| `read_file`, `read_lines` | ✓ |  |  |  |  |  |  |  |
| `write_file`, `append_file` |  | ✓ | ✓ |  |  |  |  |  |
| `mkdir` |  |  | ✓ |  |  |  |  |  |
| `remove`, `remove_dir` |  |  |  | ✓ |  |  |  |  |
| `remove_tree` |  |  |  |  |  |  |  | ✓ |
| exists/type/size |  |  |  |  | ✓ |  |  |  |
| `list_dir` |  |  |  |  | ✓ | ✓ |  |  |
| `rename` no replace |  |  | ✓(to) | ✓(from) |  |  |  |  |
| `rename` replace |  |  | ✓(to) | ✓(from+to) |  |  |  |  |
| Tsumugi import |  |  |  |  |  |  | ✓ |  |

builtin mappingは固定する。`read_file`/`read_lines`は`ReadExisting`、`write_file`は`Upsert { Truncate }`、`append_file`は`Upsert { Append }`を使う。upsertはfileの存在を調べずWrite+Createを事前要求する。`rename`は上書き版（上の表の「`rename` replace」、§8.3 adapter契約6の`replace=true`）を使い、移動先の存在を調べずに移動元の`Delete`、移動先の`Create`と`Delete`を事前要求する（判断役が選択、loop:drift #318 D-39 Q1=A）。理由: 実装が実際に行う操作（`replace=true`）が要する権限を明示的に要求し（[マニフェスト](manifesto.md) 原則2）、upsertと同じく存在を調べない事前要求にして存在oracle（§8.5）を作らない。移動先が既にあれば失敗する非上書き版にする案は、既存の移動先があるとき今は成功する`rename`を`host` errorに変える言語挙動の変更で、specのどこにも要求されていないため採らない。現行言語に`WriteExisting`/`CreateNew`専用builtinはなく、これらは将来またはhost adapter用である。`remove`は`FileOrSymlink`、`remove_dir`は`EmptyDirectory`（空directoryのみ。非空は削除しない）を使う。`FileOrSymlink`はfileとsymlink（final symlinkはlink自体）だけを削除し、reparse pointでない通常のdirectoryは空でも削除せず、adapterが全OSで`AdapterError::Host`を返す（scriptには`remove`の`host` error。空directoryは`remove_dir`の`EmptyDirectory`が受け持つ）。junction / mount pointの扱いは上の契約3のとおりで、この規定は変えない。判断役が選択（issue #731 Q1=A）。理由: 1つの操作に1つの`RemoveKind`と権限が対応したまま、Unix（`remove_file`が失敗する）とWindowsで結果が分かれない（[マニフェスト](manifesto.md) 原則2・5・8）。`remove`が空directoryも消す案（B）は、固定したこのmappingとUnix版の挙動を変え、`remove`と`remove_dir`の受け持ちが重なって、対象の種別を先に調べる経路と`RemoveKind`・事前要求の決め方を新しく要する。再帰削除は`remove_tree`が`RemoveKind::Tree`＋専用`RecursiveDelete`権限で行い、`EmptyDirectory`から暗黙昇格しない（REV-021 §17.6）。final/中間symlinkはリンク先を辿らずリンク自体を削除する。`PublicMetadata`は時刻、owner、absolute pathを公開せず、`DirectoryEntry.name`が空、`.`、`..`、separator含有ならadapter contract violationとしてHostErrorにする。script filesystem operation（`list_dir`）ではcatch可能なcanonical `host` error（category `invalid_entry_name`）とし、部分結果を返さない（判断役が選択、PR #640 Q1=A。理由はfix-list-dir-metadata-grantの小節）。

`Import`はruntime `Read`と独立する。filesystem resolverが内部でImport rootを使う。Readだけでimportできず、Importだけで`read_file`できない。

### 8.5 Denialと存在oracle

lexical path syntaxはcapability lookupより先に検証し、`PathError`をcatch可能な`RuntimeErrorCode::Argument`へ変換する。Filesystem capability自体がgrantされていないときも同じ順序で、形式の誤りは`sandbox`でなく`argument`になる（判断役が選択、loop:drift #318 D-38 Q1=A）。検査の構文はprofileのパス構文に従い、safe profileと埋め込みhostは`FilesystemTarget::parse`、legacy profile（§14.3）はgrantが無くても`LegacyFsTranslator`と同じlexical検査のうちrootを引かない部分を使う（判断役が選択、PR #332 のD-38 Q2=A。理由はfix-fs-path-syntax-before-grantの小節）。理由: 形式の誤りはscript自身の文字列だけで決まりhostの状態に依らないので、同じパスにgrantの有無で違う種類のerrorを返さない（[マニフェスト](manifesto.md) 原則5）。形式検査はOS/adapterを呼ばず、整った形式のパスはgrantが無ければ`sandbox`のままなので、deny-by-default（原則2）は弱まらず存在oracleにもならない。形式の誤りもgrantが無ければ`sandbox`にする案は、§8.2・§13・[次期意味論・実装決定](semantic-decisions.md)の2 channelの分離を実装に合わせて後退させるため採らない。syntaxが正しい場合だけcapability/mount/operationを調べ、不足時はadapter/OS call 0で内部`Denial`を生成する。script filesystem operationではsafe fieldだけからcatch可能なcanonical `sandbox` errorへ変換し、未捕捉なら`RuntimeError`とする。handler開始前のimport resolver denialだけはcatch不可terminal `Denied`である。存在path/不存在pathを同じpublic denial code/messageにし、absolute host path、symlink、permissionを含めない。grant済みroot内のnot-found等だけがcatch可能なcanonical `host` errorまたは既存言語意味論の`null`/`false`になれる。denyを`null`/`false`へ変換しない。

このargument error規定はscript runtimeのfilesystem operation用である。link層のmalformed import specifierにはscript handlerもcatchable channelも無いため適用せず、terminal `LinkError::Resolve(code: "invalid_import_specifier")`を採る（mount未登録はterminal `Denied`。§13も参照）。

### 8.6 Filesystem policy encoding

CapabilitySetIdにはmount UTF-8 byte順で次をencodeする。

```text
u64(root_count)
|| each root:
   str(mount) || policy_id[16] || symlink_policy_u8
   || u64(operation_count) || sorted operation_u8
```

host OS pathやcredentialはencodeしない。policy内容が変わるとhostはpolicy IDを変えなければならない。

## 9. ProcessExit

```rust
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessExit { policy_id: NonZeroU128 }

impl ProcessExit {
    pub const fn new(policy_id: NonZeroU128) -> Self;
    pub const fn policy_id(self) -> NonZeroU128;
}
```

OS process終了権限ではなくexecutionを`ExecutionOutcome::Exited { code, usage }`にする権限。grant済み0..=255はcatch不可terminal `Exited`、未grantはadapter/process/OS call 0で内部`Denial`を生成し、script実行中はcatch可能なcanonical `capability` error、未捕捉時は`RuntimeError`とする。library/callback/adapterは`std::process::exit`を呼ばない。

## 10. ModuleResolverとbounded source

```rust
pub trait ModuleSource: Send + 'static {
    fn read_chunk(
        &mut self,
        context: &mut CapabilityCallContext<'_>,
        max_bytes: NonZeroUsize,
    ) -> Result<ModuleChunk, AdapterError>;
}

pub enum ModuleChunk {
    Bytes(Vec<u8>), // lenは1..=max_bytes
    Eof,
}

pub trait ModuleResolver: Send + Sync + 'static {
    fn policy_id(&self) -> NonZeroU128;
    fn resolve(
        &self,
        context: &mut CapabilityCallContext<'_>,
        request: ResolveRequest<'_>,
    ) -> Result<ResolvedModule, AdapterError>;
    // link層がresolveより先にmount存在を確認するためのhook（未登録mount→terminal Denied）。
    // 既定trueで、mountの概念を持たないresolverは全specifierを自前で解決する前提。
    fn knows_mount(&self, _mount: &str) -> bool { true }
}

pub struct ResolveRequest<'a> {
    pub importer: Option<&'a ModuleId>,
    pub specifier: &'a str,
    pub language_revision: LanguageRevision,
}

pub struct ResolvedModule {
    pub id: ModuleId,
    pub source: Box<dyn ModuleSource>,
    pub classification: DataClassification,
}
```

resolverはlink時だけ呼ぶ。resolverへ渡す`CapabilityCallContext`は§4/§6の形で、`check_control`/`reserve`はPhase 3の契約である。Engineはsourceを64 KiB以下のchunkで読み、Phase 3のmodule/total limit NならN+1を蓄積する前に停止する。chunkがmaxを超えたadapterは`HostErrorCode="resolver_contract_violation"`。完了bytesをUTF-8検証し、invalidなら`LinkError::InvalidModule`。長さ0の`Bytes`も「lenは1..=max_bytes」の範囲外なので、maxを超えるchunkと同じく`HostErrorCode="resolver_contract_violation"`でlinkを止める（終端は`Eof`で表す）。

長さ0の`Bytes`を契約違反にすることは、loop:drift #711 D-178 の Q1=A（判断役が選択、loop:drift #711）による。理由: 空のchunkを読み続ける経路では、空のchunkを返し続けるresolverが相手だとhostのcancelまでlinkが終わらない（[マニフェスト](manifesto.md) 原則1「ホストの安定性を最優先」、原則6「失敗を制御可能な結果にする」）。範囲外の長さを上側と同じ`resolver_contract_violation`にそろえるだけで、新しい型・error code・上限値を足さない（原則8）。正しいresolverは終端を`Eof`で表せるので縛りは増えない。この決定が無くすのは空のchunkの繰り返しだけで、長さ1以上のchunkを終わりなく返すsourceは「N+1を蓄積する前に停止する」規定（逸脱一覧の有限のbyte上限Nの行）が受け持つ。採らなかった案B（長さ0を許し、chunkの回数かdeadlineでループを止める）は、chunkの回数の上限という新しい値とその既定値の設計が要り、空のchunkを待てば進むかもしれないものとして読み続ける形が優先順位の表の「best-effortでの実行継続」の側に寄るため採らない。案C（定めない）は、有限時間で終わらない経路をhostのcancel任せにし原則1・6に反しうるため採らない。

ModuleIdは同じlogical moduleへ同じIDを返す。同ID/異hashのlink errorは、owning docである[組み込みAPI仕様](embedding-api.md) §5.1のとおり`LinkError::Resolve`で拒否し後勝ちにしない。HTTP resolverをcoreへ内蔵しない。host adapterがnetwork/TLS/redirect/credential/timeout/size/cache/supply-chainを担う。

**runはlinkが読んだsourceだけを実行する。** `LinkedScript`は、linkがresolverから読みUTF-8検証とmodule単体compileを通した各moduleのsourceを、`ModuleId`ごとに内部で保持する（公開型`ImportGraph`/`ImportNode`のfieldは増やさない）。runはroot sourceと同じく保持したmodule sourceを実行スレッド上で再parseし（[組み込みAPI仕様](embedding-api.md) §4.1 案A）、`import`文をその内容で展開する。run層はfilesystem・CWD・importerのディレクトリからmoduleを読み直さず、resolverも呼ばない（EMB-AT-05）。linkで確かめたmoduleと実行するmoduleを1経路にすることで、確認と使用の間の差し替え（TOCTOU、[脅威モデル](threat-model.md) TM-003）が入り込む余地を無くす（[マニフェスト](manifesto.md) 原則2「権限はホストが明示的に付与する」、原則8「小さく理解可能な中核を保つ」）。

- module内の`import`もroot sourceの`import`と同じ規則でlink層が正規化しresolverへ渡す。specifierはimporterのディレクトリを基準にしない。unqualified pathはmount `default`のroot、`@NAME/...`はmount `NAME`のrootを基準にし、`..`・絶対pathはmalformed specifierとして`LinkError::Resolve`（code `invalid_import_specifier`）で拒否する（§14.1、§8.2の`FilesystemTarget`）。
- 展開の規則は[言語仕様](language-spec.md)「モジュール / import」に従う。`import`文の位置にmoduleのtop-level文を置き、同じ`ModuleId`は1つの`ExecutionContext`の中で（contextの再利用をまたいでも）1回だけ展開する。展開済みかどうかは`ModuleId`ごとに展開したsourceのhash（[組み込みAPI仕様](embedding-api.md) §5.1の`ImportNode.source_hash`）と組で覚えて判定する。同じ`ModuleId`で同じhashなら展開しない。同じ`ModuleId`でhashが違うsourceを展開しようとしたら（例: rootの違うresolverでlinkした2つの`LinkedScript`を同じcontextで順にrunした2回目）、後勝ちにも黙ったskipにもせず、runの`Link`フェーズで1文も実行せずに失敗にする（outcomeと診断は§18のfix-import-run-from-link-graph小節）。hashの照合は`LinkedScript`のgraphの全moduleに及ぶ。展開済みで展開しないmoduleについても、その中の`import`を照合のためだけにたどり（展開も課金もしない）、子孫の食い違い（例: 同じ内容の`a.tsg`の下にある`b.tsg`だけが違う）も同じ失敗にする（[組み込みAPI仕様](embedding-api.md) §5「違う`source_hash`のmoduleを含む`LinkedScript`」）。このたどりに上限が無いわけではない。1回のrunの中で同じ`ModuleId`は1回だけたどるので、たどる量はその`LinkedScript`のgraphのmodule数・import数を超えず、それらはlinkの時点で`BudgetUsage`のmodule/import count・bytesへ課金済みである（[組み込みAPI仕様](embedding-api.md) §5「Link、Module graph、link request」）。したがって照合のたどりを課金しないことは、[マニフェスト](manifesto.md)原則3（すべての実行に予算）に反しない（PR #303の事後点検の疑いへの回答）。同ID/異hashを後勝ちにしない上の規則を、runをまたぐ場合にも当てはめたものである。実行が完了しなかったexecutionが新しく展開したmoduleは未展開に戻し、次のexecutionで再び展開できる。
- source・importの本数とbytes、imported module recordのheapは[実行予算・協調実行仕様](execution-control.md) §5.1・§5.3のとおり`ModuleId`単位で課金する（module recordは96 + `ModuleId`のUTF-8 byte長）。課金はこれまでどおりrunの`Link`フェーズ（最初の文を実行する前）で行う。
- 展開中のどの`import`（rootにあるものもmoduleの中にあるものも）でも、specifierの正規化に失敗するか、`ModuleId`が`LinkedScript`の保持sourceに無いのは、linkを経ていない`LinkedScript`をrunへ渡した内部契約違反であり、scriptから見えるimport errorにせず`InternalFailure`にする。
- REPL（tree・VM）のimportも本段落の規則に従う。各submissionをlink時のEngine resolver gateに通し、runはそのlinkが確かめたgraphから展開する。`module_resolver`が未grantでimportを含むsubmissionは、file/stdinと同じterminal `Denied`と同じactionable診断（`--allow-import-root NAME=PATH`を促す）になり、[組み込みAPI仕様](embedding-api.md) §12の結果表のとおり表示して次の入力へ進む。CWD相対のimportが欲しい利用者は`--allow-import-root default=.`を明示する。sessionは1つの`ExecutionContext`（VM REPLではsession）なので、上の「同じ`ModuleId`は1回だけ展開」「hashが違えば失敗」「完了しなかったexecutionが展開したmoduleは未展開に戻す」をsubmissionをまたいでそのまま当てはめる。REPL専用の`ModuleLoader`の経路と、`sandbox.rs`のimport用の検査はこれで使わなくなる。

この段落はissue #291 のQ1=A（run層のimportはlinkで確認したmodule graphから読み、入れ子のimportもlink時にresolverの許可を通す。run層で`ModuleLoader`がファイルを読み直す経路をfile/stdinから無くす。REPLは範囲外）による。返信なしのため推奨案で確定した（[開発ループ手順書](loop-runbook.md) §7.5）。採らなかった案B（`ModuleLoader`を残しrun層にもresolverと同じroot検査を足す）は、確認と読み込みが2経路のまま残り、確認後の差し替えを防げないため採らない。

REPL（tree・VM）のimportを上の規則に含めることは、issue #327 のQ1=A（判断役が選択、issue #327）による。理由: 原則2「権限はホストが明示的に付与する」と優先順位の表「明示的なcapability ＞ ambient authorityによる利便性」、[脅威モデル](threat-model.md) TM-024（全importはlink時にresolver capabilityだけを使う）・TM-AT-24（execution中のresolver呼び出し0回）に実装を合わせ、file/stdinとREPLのimportの成否を`module_resolver`のgrantの有無という1つの規則に揃える（原則8）。使い勝手は1つの明示grant（`--allow-import-root default=.`）で今と同じ使い方に戻せる。採らなかった案B（REPL起動時にCWDを`default` mountとして自動grantする）は、求められていないfilesystemの読み取り権限を既定で与え、同じprofileでfile/stdinが`Denied`になるimportをREPLだけ通す経路差を残すため採らない。案C（REPLを目標から外す）は、ambientな読み込みを残しTM-024の目標を後退させるため採らない。上の段落のissue #291 Q1=Aの「REPLは範囲外」は、本判断（#327）で置き換えた。#291の記録は時点の記録として残す（issue #327 のQ3=A、判断役が選択。理由: 経緯を後からたどれるようにする、原則9）。scheduler の handle 経路（`Engine::compile` / `create_execution` / `start`）も link 済み graph から展開する（issue #327 のQ2=A、判断役が選択。理由: [実行予算・協調実行仕様](execution-control.md) §9.1の目標の形とTM-AT-24を handle 経路でも満たし、同じscript・権限から入口によらず同じ結果にする、原則5）。handle 経路の形は、alpha `Engine`のsignatureを変えずに初回pollのLinkフェーズでembeddingと同じlinkを通し、同期wrapper（`execute` / `execute_repl_submission`）も含める（PR #339 のQ1=A・Q2=A、判断役が選択（PR #339）。理由は§18のfix-handle-import-from-link小節）。

展開済みの判定を`ModuleId → source_hash`で持ち、hashが違えば失敗にする規則は、PR #303 の判断待ちQ2=A（context再利用時の展開済みの判定）による。返信なしのため推奨案で確定した（[開発ループ手順書](loop-runbook.md) §7.5）。理由: 同ID/異hashを後勝ちにしない[組み込みAPI仕様](embedding-api.md) §5.1と本節の規則をrunをまたぐ場合にも当てはめ、runが自分のlinkで確かめた内容を実行することを保つ（[マニフェスト](manifesto.md) 原則5「予測可能性」、原則6「失敗を制御可能な結果にする」）。採らなかった案B（キーを`(ModuleId, source_hash)`にし、hashが違えば別moduleとして展開する）は、同じ名前の再定義が黙って起きるため採らない。案C（`ModuleId`だけをキーにし、hashが違ってもskipする）は、runが自分のlinkで確かめた内容を実行しないことがあるため採らない。

## 11. HostFunctionRegistry

### 11.1 型とconstructor

```rust
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct HostFunctionId(NonZeroU128);

impl HostFunctionId {
    pub const fn new(value: NonZeroU128) -> Self;
    pub const fn get(self) -> NonZeroU128;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Arity {
    Exact(u16),
    Range { min: u16, max: u16 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostCost {
    pub base_fuel: u64,
    pub per_argument_fuel: u64,
    pub per_value_unit_fuel: u64,
    pub max_result_bytes: Option<NonZeroU64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuditValuePolicy { Omit, TypeOnly, LengthOnly }

#[derive(Clone, Debug)]
pub struct HostFunctionDescriptor {
    pub id: HostFunctionId,
    pub name: String,
    pub arity: Arity,
    pub cost: HostCost,
    pub argument_audit: Vec<AuditValuePolicy>,
    pub result_audit: AuditValuePolicy,
    pub may_block: bool,
}

impl HostFunctionDescriptor {
    pub fn validate(&self) -> Result<(), ConfigError>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HostCallError {
    Host(HostError),
    Control(ControlStop),
}

pub struct HostCallContext<'a> { inner: CapabilityCallContext<'a> }

impl HostCallContext<'_> {
    pub fn check_control(&mut self) -> Result<(), HostCallError>;
    pub fn charge_external(&mut self, units: u64) -> Result<(), HostCallError>;
}

pub trait HostFunction: Send + Sync + 'static {
    fn descriptor(&self) -> &HostFunctionDescriptor;
    fn call(
        &self,
        context: &mut HostCallContext<'_>,
        arguments: &[Value],
    ) -> Result<Value, HostCallError>;
}

pub struct HostFunctionRegistryBuilder { /* private */ }
pub struct HostFunctionRegistry { /* immutable */ }

impl HostFunctionRegistry {
    pub fn builder() -> HostFunctionRegistryBuilder;
    pub fn get(&self, id: HostFunctionId) -> Option<&Arc<dyn HostFunction>>;
}

impl HostFunctionRegistryBuilder {
    pub fn register(self, function: Arc<dyn HostFunction>) -> Result<Self, ConfigError>;
    pub fn build(self) -> Result<HostFunctionRegistry, ConfigError>;
}
```

nameは既存identifier grammarを満たす1..=64 UTF-8 bytesとする。`host_` prefixは必須にしない。core keyword、`print`、core/context builtin、他host functionとの重複はbuild error。これにより`http_request`のような承認済み業務名も登録できる。user bindingはcall siteでbuiltin/host fallbackより優先する。

`validate()`は次を強制する。`Arity::Range`は`min <= max`。`argument_audit`が空なら全indexを`Omit`とする。空でない場合、`Exact(n)`では長さがn、`Range { max, .. }`では長さがmaxでなければerror。実callのindex `i < actual_arity`にはvector[i]を使い、actualより後のpolicyは無視する。`max`は1024以下、`name`は64 bytes以下、host function IDはregistry内で一意でなければならない。

registry登録とexecution grantは別。link時にname→IDを固定し、run中のname lookupやregistry差替えをしない。registered-but-not-grantedはcallback call 0で内部`Denial`を生成し、script call中はcatch可能なcanonical `capability` error、未捕捉時は`RuntimeError`とする。unknown nameは通常language name error。handler開始前に同じ判断が必要なcontrol-plane処理だけがterminal `Denied`となる。

### 11.2 Arity、cost、result

1. arityはargument式評価前に検証。不一致はcatch可能な通常argument error。
2. Phase 2はcost metadataのvalidationとcatalog格納まで。Phase 3でgrant後・callback前にfuel/host-callを課金する。
3. value unitは各Value nodeにつき1、Stringは加えてUTF-8 byte数、Listは要素、Dictはkey/valueを再帰加算する。checked u64加算しoverflowはBudgetExceeded。Function/Errorはnode 1だけ。現行非循環Valueを前提とし、循環導入時はvisited identityで二重計上しない。
4. resultはPhase 3で`max_result_bytes`とheap budgetをscriptへ渡す前に検査する。超過時、callback副作用はrollbackしないが全language-stateはterminal規則どおりrollbackし、auditの`host_effects_may_remain`へ反映する。
5. script call中の`HostCallError::Host`はcanonical `host` runtime errorへ変換してcatch可能とし、未捕捉なら`RuntimeError`となる。`HostCallError::Control(BudgetExceeded | DeadlineExceeded | Cancelled)`はcatch不可terminalである。link/control-plane中でscript handlerが存在しないhost failureだけはterminal `HostError`となる。業務not-found等は明示Valueまたは登録済みcanonical script errorで返す。
6. host callとしてのrequest / response byte（[実行予算・協調実行仕様](execution-control.md) §6.1）は、引数・resultの値に含まれるStringのUTF-8 byte数の合計とする（Dictのkeyを含む。String以外のnodeは0）。規則3のvalue unitと同じ1回の走査で求める。`max_result_bytes`はresultのこのbyte数と比べる（判断役が選択（PR #785）、Q1=A）。

### 11.3 Redaction、panic、再入

Phase 2はdescriptorに`Omit`、`TypeOnly`、`LengthOnly`だけを許可し、runtime value本文を記録するpolicyを設けない。したがって完全taint trackingなしでもcore auditへargument/result本文は出ない。defaultは`Omit`。`LengthOnly`は型と長さだけ、`TypeOnly`は型だけで、内容hashも記録しない。

Phase 6のaudit sinkはこのmetadataを使う。secretを扱うfunctionは`Omit`を必須とし、host review事項とする。`HostError.safe_message`、panic eventへ本文、credential、absolute path、backtraceを入れない。

callback unwind panicは`InternalFailure`、context poison。callbackへEngine/ExecutionContext参照を渡さず同execution再入を禁止する。panic=abort、FFI UB、process exit/abort、無期限blockは捕捉不能。

## 12. Capability × operation matrix

| Script operation | Env | Clock | Stdin | Stdout | FS op | Exit | Resolver | HostFn grant |
|---|:---:|:---:|:---:|:---:|---|:---:|:---:|:---:|
| `args()` | — | — | — | — | — | — | — | — |
| `env()` | ✓ | — | — | — | — | — | — | — |
| `now()` | — | ✓ | — | — | — | — | — | — |
| `input()` | — | — | ✓ | — | — | — | — | — |
| `print` | — | — | — | ✓ | — | — | — | — |
| `read_file` | — | — | — | — | Read | — | — | — |
| `write_file` upsert | — | — | — | — | Write+Create | — | — | — |
| metadata | — | — | — | — | Metadata | — | — | — |
| `list_dir` | — | — | — | — | Metadata+List | — | — | — |
| `remove`, `remove_dir` | — | — | — | — | Delete | — | — | — |
| `remove_tree` | — | — | — | — | RecursiveDelete | — | — | — |
| import | — | — | — | — | optional resolver内部Import | — | ✓ | — |
| `exit()` | — | — | — | — | — | ✓ | — | — |
| registered host function | — | — | — | — | — | — | — | ✓ |

`args()`はrequest snapshotで、capabilityではない。

## 13. Denial、error、audit schema

```rust
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum DenialCode {
    CapabilityNotGranted,
    OperationNotGranted,
    ResourceNotGranted,
    HostFunctionNotGranted,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct OperationId(String); // crate-defined fixed ASCII identifier

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct ResourceLabel(String); // hostがPublicと宣言したlabelだけ

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Denial {
    pub code: DenialCode,
    pub capability: CapabilityKind,
    pub operation: OperationId,
    pub public_resource: Option<ResourceLabel>,
}
```

上記4型（`Denial`/`DenialCode`/`OperationId`/`ResourceLabel`）はcrate rootからre-exportする。`LinkError::Denied`と`ExecutionOutcome::Denied`は同一の`Denial`型を共有する（独自structを作らない）。import resolver不足時の固定値は`code: ResourceNotGranted` / `capability: ModuleResolver` / `operation: OperationId::new("module.resolve")` / `public_resource: None`で、`"module.resolve"`がcrate初出のfixed identifierである。

invalid pathはhost API misuseでなく、grantの有無を調べる前にcatch可能なcanonical argument errorとする。capability/mount/operation不足はOS/adapter call 0の`Denial`を生成する。script operationではそのsafe fieldだけからcanonical capability errorを作りcatch可能、link/control-planeではterminal `Denied`にする。いずれも存在、absolute path、environment value、callback detailを含めない。

この「invalid path → catch可能なargument error」規定はscript runtimeのfilesystem operation用であり、script handlerが存在しないlink層のmalformed import specifierには適用しない。link層はcatchable channel（scriptがtry/catchできる経路）を持たないため、malformed import specifierはargument errorへ落とさずterminal `LinkError::Resolve(code: "invalid_import_specifier")`を採る（mount未登録はterminal `Denied`。2 channelを混在させない）。

Phase 6 event schemaは[決定性・実行時監査仕様](determinism-and-audit.md)第7節の`ExecutionStarted`、`CapabilityDecision`、`HostCallStarted`、`HostCallFinished`、`BudgetCharged`、`Yielded`、`Resumed`、`Terminal`だけを使う。`CapabilityAllowed`、`CapabilityDenied`、`ExecutionTerminated`等の別event名を定義しない。host call denyも同じoperation ID/call IDで`HostCallStarted`→`CapabilityDecision(Deny)`→`HostCallFinished(Denied)`とし、adapter/OS call 0でpairを閉じる。Phase 2はdescriptor/redaction metadataとeventへの写像を固定するがeventを発行せず、Phase 6でbounded journal、sequence、ack、fail-closedを有効化する。

## 14. CLI profileとoption grammar

### 14.1 共通grammar

唯一のCLI文法は[次期意味論・実装決定](semantic-decisions.md)第6節である。本節はその`OPTIONS`に属するprofile/capability optionの値検証とauthority構築だけを定める。

```text
tsumugi [OPTIONS] [SCRIPT [ARGS...]]

OPTIONS:
  --vm
  --profile safe|legacy
  --allow-env KEY
  --allow-clock
  --allow-script-stdin
  --allow-exit
  --deny-stdout
  --fs-root NAME=PATH
  --fs-op NAME=OP[,OP...]
  --allow-import-root NAME=PATH
  --help
  --version
  --
```

- option解析中の最初のpositionalをSCRIPTとし、それ以後の全tokenはoption風でも再解釈せずscript argumentへ順序どおり渡す。`--`はoption terminatorであり、後続tokenがなければSCRIPTなしとしてREPLを起動する。
- SCRIPT `-`はstdin source、SCRIPTなしはREPLである。capability optionは各REPL executionへ同じfrozen profileとして適用する。
- `--vm`はidempotent。profile/boolean option重複、unknown option、option値欠落、同NAME・同KEY重複、profileとの不正組合せ、非UTF-8は副作用前にstderrへ診断しexit 1とする。CLI usage errorにexit 2を使わない。
- `NAME`はMountName grammar。`OP`は`read|write|create|delete|metadata|list`。`import`は`--fs-op`では受理せずresolver optionだけで付与する。
- `--fs-root NAME=PATH`と`--fs-op NAME=...`は1対1必須。CLIはroot directory handleをexecution作成前に開き、safe profileのsymlink policyを常に`DenyAll`とする。
- scriptは`@NAME/...`でrootを選ぶ。unqualified pathにはNAME `default`が必要である。
- `--allow-import-root NAME=PATH`はfilesystem `ModuleResolver`を構築してsafe profileへgrantする（各NAMEをmount root、`SymlinkPolicy::DenyAll`で`OsDirectoryHandle`化）。これによりfile/stdin経路のimportはtree・VMともlink時にEngine resolverで解決され、`@NAME/...`が実効化される（unqualified pathはmount `default`へrouting）。grantされるため`--allow-import-root`付きsafe setのCapabilitySetIdは`module_resolver` groupを含むように変わる。importがあるのに`--allow-import-root`を1つも渡さない実行は、tree・VMともresolver未grantでterminal `Denied`（exit 1、`--allow-import-root NAME=PATH`を促すactionable診断）になり、ambient相対パスimportは無い（原則2 明示的capability）。ただしrootがcompileの予算（`TSUMUGI_MAX_*`を含むCLIのbudget）を超える実行は、linkより前のcompileの予算超過で止まり、`Denied`にならない（resolver call 0は同じ。REPLも同じ。[実行予算・協調実行仕様](execution-control.md)のcompile-parse-budget実装スライスのQ6=A、判断役が選択（PR #760）。現在の実装との差は冒頭の逸脱一覧の行）。`--allow-import-root`が`module_resolver`をgrantする経路もtree/VM共通である。run層はtree/VMともlinkが読んだsourceからimportを展開し、ファイルを読み直さない（§10）。したがって`@NAME/...`もrunまでend-to-endで効く。REPL（tree・VM）もfile/stdinと同じくlink層のEngine resolver gateを通り、importには`--allow-import-root`が要る（§10、issue #327）。
- capability optionはsafe profileだけで受理し、legacyとの同時指定はusage error 1とする。
- `--allow-env KEY`はCLI execution作成時にprocess envのOS上のkey同一性で完全一致する値をsnapshotする。不存在はsnapshotへ入れずwarningなし。protected runtime keyは第5節のOS-aware判定でusage error 1とする。
- `--allow-clock`はsystem clock、`--allow-script-stdin`はscript Input、`--allow-exit`はProcessExitをprofile builderへ明示grantする。
- safe file/stdin/REPL profileはstdout adapterを`CapabilitySetBuilder::stdout`で明示grantする既定構成で、ambient stdio accessではない。`--deny-stdout`はそのgrantを除去する。REPL prompt出力はscript capability外のCLI I/Oである。
- 公式CLIはhost function registryを持たないためhost function grant optionを提供しない。embedding hostが登録とexecution grantを別々に行う。

### 14.2 Safe profile

`--profile safe`はRelease N以降の既定。root sourceはCLIがfileまたはstdinから明示読込みしてEngineへ渡し、script filesystem capabilityへ暗黙追加しない。profile builderはstdout adapterを明示grantし、arguments snapshotをrequestへ設定する。environment、clock、script stdin、filesystem、exit、resolver、host functionはoptionなしでは付与しない。このstdout既定は`CapabilitySet`に実在する明示authorityであり、coreがprocess stdoutへambient接続することを許さない。

### 14.3 Legacy profile

`--profile legacy`だけが互換用authorityを明示構築する。

- process envをstart前snapshotし`TSUMUGI_`を除外。
- system clock、script stdin/stdout、ProcessExitをgrant。
- CLI adapterだけが`TSUMUGI_SANDBOX`と`TSUMUGI_ENV_ALLOW`を1回読む。core evaluator/builtinは読まない。
- sandbox設定あり: comma-separated host rootsをstart時CWD基準でabsolute化してdirectory handleとして開き、`legacy0`, `legacy1`, ... mountへ順序固定する。rootが1つなら`default` aliasも同じhandle/policy IDへ付ける。旧absolute pathはOS lexical componentで各rootへのrelative candidateを作り、含むrootのうちcomponent数が最長のものを選ぶ。同じ長さの候補が複数ならprofile構築error。旧relative pathはsnapshot CWDを含む最長rootへrouteし、該当rootがなければadapter/OS call 0の内部`Denial`からcatch可能なcanonical `sandbox` errorへ変換する。候補選択後の解決とI/Oはroot handleだけを使う。
- sandbox未設定/空: legacy専用`LegacyFilesystemTranslator`へunrestricted filesystem namespace authorityを明示grantしsecurity warningをstderrへ1件出す。Unixは`/`とsnapshot CWD handle、Windowsは要求されたvolume rootとsnapshot CWD handleへ安全なhandle操作を使う。authority自体がunrestrictedなだけでcheck/use文字列fallbackは使わない。ここでの「空」は値が空文字列（0 byte）のときだけを指す。
- sandbox設定ありでhost rootが0個（実質空）: 値は空文字列でないが、comma区切りの各要素をtrimすると空しか残らないもの（`,`・` , `・空白だけなど）は、未設定とみなさず**空の許可リスト**として扱う。filesystem capabilityをgrantせず、形式の正しいパスのscript filesystem操作はすべてI/O前に§8.5の単一denial（catch可能なcanonical `sandbox` error）になる。形式の誤り（空・NUL・component内の`:`）は§8.5のとおり、grantが無くても`sandbox`でなく`argument`になる（D-38 Q1=A・Q2=A）。security warningをstderrへ1件出す。出す場所と件数は未設定時の警告と同じにし、文言は未設定時の「全体を許可」でなく「すべて拒否」を告げる別のもの（`警告: TSUMUGI_SANDBOX にパスが含まれていないため、legacy profile はファイルシステム操作をすべて拒否します`）にする。値を書いたのに全開放になる驚きを残さず、明示的に付与しない限り権限は無い（[マニフェスト](manifesto.md) 原則2、fail-closed）。issue #291 のQ2=A（返信なしのため推奨案で確定、[開発ループ手順書](loop-runbook.md) §7.5）による。採らなかった案B（未設定と同じunrestrictedにし警告だけ必ず出す）は、値を書いたのに全開放になる驚きが残るため採らない。警告の文言はPR #303 の判断待ちQ1=Aによる（返信なしのため推奨案で確定、[開発ループ手順書](loop-runbook.md) §7.5）。理由: legacy authorityの警告は付与の内容をホストへ告げるもので、全部拒否なのに「全体へのアクセスを許可」と告げると権限を誤解させる（[マニフェスト](manifesto.md) 原則2・原則6）。採らなかった案B（未設定時の警告をそのまま出す）は、挙動と正反対の内容を告げるため採らない。
- env allow設定あり: comma-separated exact keyまたは末尾`*` prefixだけsnapshot。未設定/空は`TSUMUGI_`以外を全snapshotしwarning 1件。
- legacyのscript pathの形式検査（空・NUL・component内の`:`、Windowsで先頭のdrive prefixの後にrootが無いdrive-relative path）は、script自身の文字列のcomponentに対し、CWD基準のlexical絶対化より前に行う。CWDのcomponentは検査しない。component内の`:`は`PathError::ColonInComponent`、Windowsのdrive-relative path（`a:b`・`C:x`）は`PathError::Absolute`で、どちらもcatch可能な`argument`になる（§8.2・§8.5）。grantの有無とtree/VMを問わず同じ検査を使う。判断役が選択（PR #486）のQ1=A・Q2=A。理由はfix-windows-legacy-lexical-colonの小節（形式の誤りはscriptの文字列だけで決まりhostのCWDやdriveごとのcurrent directoryに依らず、同じ文字列のerrorの種類がOSで揃う。[マニフェスト](manifesto.md) 原則5）。
- translatorは旧absolute pathをnamespace root handle、旧relative pathをstart時CWD handleへ変換する。legacy filesystemは`OsDirectoryHandle` + `SymlinkPolicy::FollowWithinRoot`で構築し、旧`sandbox.rs`のcanonicalizeベースsymlink解決をroot拘束handle追従へ具体化する（symlink追従自体は互換維持。中間component symlinkはroot内へ拘束して追従し、root外へ逃げるものと final entry symlinkはhandle契約どおり拒否する）。safe profileは常に`DenyAll`、legacy profileは`FollowWithinRoot`とsymlink policyが異なる。root選択（candidate生成・component数比較）はCWD基準で絶対化したlexical path（symlink非追従）で行いcanonicalizeしない。Unix / Windowsはsecure handleを持ち、Windowsは§8.3契約3のreparse fail-closed（junction / mount point拒否）を伴う。secure handleを実装できないplatform（非Unix・非Windows）ではfilesystem capability構築を拒否。
- legacy authorityは`ExecutionStarted.capability_policy_hash`と通常のcanonical decision/host-call eventで観測する。warning専用の別audit eventを追加しない。Phase 2完了条件はstderr warning、Phase 6では同じ8 event schemaとfail-closedを使う。

### 14.4 Release移行

| Release | default | 旧環境変数 |
|---|---|---|
| N-1 | legacy | 読む。起動時deprecation warning。safeを選択可 |
| N | safe | safeでは無視。legacyは明示flag必須 |
| N+1 | safe | coreから直接参照削除済み。legacy adapter継続可否は別判断 |

`OnceLock` process-global policyをper-execution capabilityへ再利用しない。

**本revision（C9/C10一体実装）の採択**: ambient読みをcoreから全除去したうえでCLIを構築するため、N-1（旧envをcore/CLIが既定で読む段階）には戻れない。Tsumugiはalphaで後方互換を保証しないため、N-1を飛ばして**safe既定（N相当）**を採る。legacyは`--profile legacy`指定時のみCLI adapterが旧envをその場で1回読む（process-global OnceLock不使用）。この結果、CAP-AT-25のgoldenはrelease間default差ではなく「無指定=safe」vs「`--profile legacy`」の**profile選択差2点**に縮退する（N-1不在のため）。

**migration warning（deprecation warning 段階）の正式 descope**: 上記のとおりN-1段階を飛ばすため、N-1でのみ意味を持つ起動時 deprecation / migration warning（legacy 既定を前提に safe への移行を促すメッセージ）は本 revision では役割がない。したがって migration warning は**実装しない（正式に descope する）**。これは[組み込みAPI仕様](embedding-api.md) 第14〜16節の E8b 受入項目「migration warning」の descope に対応し、E8b の Phase 2 受入条件は EMB-AT-10/11/16・CAP-AT-23〜26 へ縮退する（migration warning を外す）。legacy 選択時に移行を示す別警告は追加せず、legacy profile が既に出す全アクセス許可の security warning（§14.3、空 sandbox / 空 env-allow の各 1 件）で十分とする。legacy は safe が既定となった本 revision でも `--profile legacy` 明示時の互換 authority として機能し続けるため、「将来削除予定」を告げる deprecation は現時点では過剰である。

## 15. Clone、revoke、context再利用

1. builderはbuildで消費、setはimmutable。
2. cloneは同じset ID/adapter Arc。clone片方だけのrevokeなし。
3. start後のbuilder、registry、process env、legacy env var変更は実行へ反映しない。
4. 緊急取消はexecution全体の`CancellationToken`。個別authorityを途中revokeしてresumeしない。
5. contextは前回setを保存しない。次requestがemptyならdeny-by-default。
6. scriptがenv/argumentsをglobal Valueへ保存した場合、保存したexecutionが`Completed` / `Exited`でcommitしたときだけ残り得る。他terminalではAUD-024により開始時点へrollbackする。別tenant再利用前に`clear_user_state`または新contextを使う。

## 16. HTTP / DB / 外部service

HTTP client、DB driver、SMTP、cloud SDKをcoreへ追加しない。hostは任意URLの汎用関数より`host_orders_lookup(order_id)`のような最小業務操作をhost functionとして公開する。

credentialはhost内部保持。destination allow-list、TLS、redirect、timeout、request/response size、transaction、rate limitはhost adapter責任。外部service failureはscript call中ならcatch可能canonical `host` error、handler開始前ならterminal `HostError`、業務not-foundは明示Valueとする。

## 17. AUD-049とBuiltinSpec / HostFunctionRegistry

core/context builtinは[次期意味論・実装決定](semantic-decisions.md)第13節の単一`BuiltinSpec` registryを正本とし、tree dispatch、VM/compiler認識、arity、context metadata、generated documentationをそこから導出する。`builtin_core.rs`、`builtin.rs`、`compiler.rs`へ独立した公開builtin名一覧を残さない。

`HostFunctionRegistry`はhostがruntimeに構築する別registryであり、`BuiltinSpec`へhost descriptorを混在させない。ただしEngine build時にkeyword、`BuiltinSpec`、既登録host functionとの名前衝突を一括検査し、link時にname→`HostFunctionId`を固定する。tree/VM/compilerのcallable resolutionは「user binding → public builtin → host registry」の共通resolverを使い、host registryを第4の手書き名前一覧としてbackendごとに複製しない。

AUD-049のcontract testは、BuiltinSpec全entryのtree/VM/compiler/generated docs一致、HostFunctionRegistryの衝突検査、同じregistry snapshotからのhost name resolution、unknown/registered/ungranted/grantedの4組合せを検証する。

## 18. 実装slice

各スライス小節はそのスライスを実装した時点の記録であり、書き換えない。現在の逸脱・未実装範囲は冒頭の逸脱一覧を見ること。

| Slice | Phase | 内容 | 完了条件 |
|---|---:|---|---|
| C1 | 2 | CapabilitySet/Denial/dispatcher/empty default | adapter call前deny |
| C2 | 2 | CallableCatalog統合 | AUD-049 |
| C3 | 2 | Environment/args/Clock | ambient process read 0 |
| C4 | 2 | Input/Output trait | deny/EOF/HostError分離 |
| C5 | 2 | mount routing/DirectoryHandle/FileHandle | path/symlink/oracle |
| C6 | 2 | ModuleResolver/stream/link接続（実装済み。tree経路のimportをlink時resolverで解決、runtime resolver 0） | runtime resolver 0 |
| C7 | 2 | ProcessExit | structured Exited |
| C8 | 2 | HostFunctionRegistry metadata/grant | name/arity/redaction/panic |
| C9 | 2 | CLI safe/legacy | AUD-018（migration warning は §14.4 の N-1 スキップ採択により正式に descope——不実装） |
| C10 | 2 | ambient実装削除 | core直接OS access 0 |
| C11 | 3 | finite meter/deadline/runtime cancel/cost | N境界、reservation |
| C12 | 4 | cooperative adapter/ticket/waker | Ready/Pending、backpressure、cancel |
| C13 | 6 | canonical audit sink/event/sequence | 8 event、fail-closed、correlation |

C1→C2、C3/C4/C5/C7を並行、C6はstream後、C8はBuiltinSpec衝突検査後、C9/C10を最後に行う。C11〜C13をPhase 2完了条件へ含めないが、Phase 2のpublic signatureは後続最終型と競合させない。

### fix-host-function-id-unique 実装スライス（cooperative 登録での host function ID 一意性検査）

§11.1 は「host function ID は registry 内で一意でなければならない」と定め、違反は build error とする。
C12（[実行予算・協調実行仕様](execution-control.md) Slice 5）が入れた `HostFunctionRegistryBuilder::register_cooperative`
（`src/host_function.rs`）は名前の衝突だけを検査し、ID の重複を検査しない（逸脱一覧の該当行、loop:drift #263 の D-3 (e)）。
cooperative host function の grant 検査は descriptor の ID で行う（`resolve_cooperative_call` の
`capabilities.contains_host_function(descriptor.id)`）ため、ID が重複すると 1 つの grant で別名の function まで
呼べてしまう。これは §2 原則 5（HostFunction ごとに別 authority）と [マニフェスト](manifesto.md) 原則 2
（権限はホストが明示的に付与する）に反する。本スライスはこの検査漏れを直す。

- **実装範囲**:
  1. `register_cooperative` は、名前の検査（keyword・core/context builtin・同期／cooperative の登録名との衝突）の
     **後に**、descriptor の ID が登録済みの同期 function・cooperative function のどちらかと重複していれば
     build error を返す。
  2. `register` の ID 重複検査を、登録済みの同期 function に加えて登録済みの cooperative function の ID にも広げる。
     これで登録の順序（同期が先か cooperative が先か）によらず、registry 内の ID がすべて一意になる。
  3. error は既存の同期同士の ID 重複と同じ `ConfigError::DuplicateCapability { kind: CapabilityKind::HostFunction }`
     とする（新しい variant を足さない。[組み込みAPI仕様](embedding-api.md) の `ConfigError` は変えない）。
     名前と ID の両方が重複する場合は、既存の `register` と同じく名前の検査が先に効き
     `ConfigError::DuplicateCallableName` を返す。
  4. cooperative の ID は builder の内部だけで持つ（例: builder の private な `BTreeSet<HostFunctionId>`）。
     `HostFunctionRegistry` の公開 API・格納構造・lookup の挙動は変えない。
  5. `register`・`register_cooperative` の doc comment を、ID 一意性を同期・cooperative の両方で検査することに合わせて直す。
- **範囲外（逸脱として残すもの）**:
  - `HostFunctionRegistry::get(id)` で cooperative function を引けるようにすること（§11.1 の `get` は同期 `HostFunction` を返す型で、
    cooperative を ID で引く API は spec に無い）。
  - 逸脱一覧の他の行（`HostCallContext`・`HostCallError::Control`・`CapabilityCallContext` の不足フィールドなど）。
  - §17 の Engine build 時の一括衝突検査・VM 経路（VM は cooperative を解決しない）。
  - grant 側（`CapabilitySetBuilder::grant_host_function`）の検査は既に同 ID の二重 grant を拒否しており変えない。
- **観測される変化**: これまで登録できていた「ID が重複する cooperative 登録」が build error になる。
  ID が一意な登録（既存のテスト・CLI の経路はすべてこれ）の挙動は変えない。言語挙動・fuel・heap・監査の値は変えない。
- **受入基準（fix-host-function-id-unique）**:
  - **HFID-AT-01**（cooperative 同士）: ID が同じで名前が異なる cooperative function を 2 つ登録すると、2 つ目の
    `register_cooperative` が `ConfigError::DuplicateCapability { kind: HostFunction }` を返す。
    確かめ方: `src/host_function.rs` の unit test で、Ready だけを返す最小の `CooperativeHostFunction` を 2 つ登録し、`err()` の variant を照合する。
  - **HFID-AT-02**（同期 → cooperative）: 同期 function を登録した後、同じ ID・別名の cooperative function を登録すると
    `register_cooperative` が HFID-AT-01 と同じ error を返す。
    確かめ方: 同じ unit test 群で、既存の `echo_fn` の後に同 ID の cooperative を登録して照合する。
  - **HFID-AT-03**（cooperative → 同期）: cooperative function を登録した後、同じ ID・別名の同期 function を登録すると
    `register` が HFID-AT-01 と同じ error を返す。
    確かめ方: HFID-AT-02 の逆順の unit test。
  - **HFID-AT-04**（優先順位と正常系）: 名前と ID の両方が重複する cooperative 登録は `ConfigError::DuplicateCallableName` を返す。
    ID も名前も異なる同期・cooperative の混在登録は成功し、`build()` 後に両方の名前が解決できる
    （`contains_name`・`lookup_by_name`・`lookup_cooperative`）。
    確かめ方: unit test で、名前・ID 二重重複の error variant と、混在登録後の lookup 結果を照合する。
  - 既存のテスト（`register_rejects_duplicate_name_and_id`、`tests/engine_api.rs`・`tests/scheduler_api.rs` の cooperative 登録）は期待値を変えずに通る。
- **想定の変更規模**: `src/host_function.rs` だけ。本体（`#[cfg(test)]` を除く）は +20〜30 行程度
  （builder の field と初期化、`register` の ID 検査の拡張、`register_cooperative` の ID 検査と記録、doc comment）。
  テストは `src/host_function.rs` の `#[cfg(test)]` に +80〜120 行程度（最小の cooperative stub と HFID-AT-01〜04）。
  触る仕組みは host function registry の builder 1 つ、受入基準は 4 項目で、[開発ループ手順書](loop-runbook.md) §11.1 に収まる。
  done にする実装 PR で、逸脱一覧の「host function ID の registry 内一意性を cooperative 登録で検査しない」行を削除する。

### fix-import-run-from-link-graph 実装スライス（run 層の import を link で確かめた graph から展開）

issue #291 の再現 1 を直す。§10 は「resolver は link 時だけ呼ぶ」とし、[組み込みAPI仕様](embedding-api.md) §5 は
全 import を実行前に resolver capability で解決するとする。ところが file/stdin の run 層は `Engine::link` の結果の
`import_graph` を捨て、評価器内蔵 `ModuleLoader`（`src/module.rs`）が import 元スクリプトのディレクトリを基準に
ファイルを読み直す（逸脱一覧の該当行）。このため `--allow-import-root default=/libs` で `/libs/a.tsg` を確かめたのに、
スクリプトの隣の `a.tsg` が実行され、その中の `import "../secret/s.tsg"` は resolver を通らずに読まれる。
§2 原則 4・5 と [マニフェスト](manifesto.md) 原則 2 に反する。直し方は issue #291 の Q1=A（§10 の「run は link が読んだ
source だけを実行する」の段落）で確定している。本スライスは run 層の読み込み元を link の graph に差し替える。
展開・重複除去・巻き戻し・課金の規則は変えない。

- **実装範囲**:
  1. `LinkedScript` の内部（`LinkedScriptInner`）に、link が resolver から読み UTF-8 検証と module 単体 compile を通した
     各 module の source を `ModuleId` ごとに保持する（例: `BTreeMap<ModuleId, Arc<str>>`。`Send + Sync` を保つ）。
     `resolve_module_imports` が既に持っている `text` を入れる。公開型 `ImportGraph`・`ImportNode` の field、
     `graph_hash`・`script_hash` の計算（§5.1 の byte 列）は変えない。
  2. root の `Program` と 1 の保持 source から、`import` 文を展開した linked program を作る関数を置く（`src/module.rs`）。
     specifier の正規化は link 層（`Engine::normalize_specifier` の `FilesystemTarget::parse` と `@mount/...` の組み立て）と
     同じ関数を共有し、2 か所に別実装を置かない。module source は実行スレッド上で再 parse する（embedding-api §4.1 案 A）。
     展開の規則は `ModuleLoader::link_into` と同じ（`import` 文の位置に module の top-level 文を置く、展開済みの
     `ModuleId` は skip、展開した module の中の `import` も同じ関数で再帰的に展開）。展開済みの集合は `ModuleId` を
     キー、その module の `source_hash`（`ImportNode.source_hash` と同じ値）を値にする対応（例: `BTreeMap<ModuleId, SourceHash>`）とし、
     `ExecutionContext` の評価器が持つ（context の再利用をまたいで保持し、`clear_user_state` で捨てる）。
     同じ `ModuleId` で同じ hash なら skip する。同じ `ModuleId` で hash が違うときは、展開を止めて run の `Link` フェーズで失敗にする
     （§10、PR #303 の Q2=A。返信なしのため推奨案で確定）。hash の照合は `LinkedScript` の graph の全 module に及ぶ（embedding-api §5 の
     「違う `source_hash` の module を含む `LinkedScript`」）。同じ hash で skip する module についても、その保持 source の中の `import` を
     照合のためだけに同じ関数でたどり、子孫の `ModuleId` と hash を展開済みの集合と照合する（展開も課金もしない）。展開と巻き戻しは
     execution 単位で揃うので、展開済みの module の子孫はすべて展開済みの集合にある。たどる順は展開と同じ（source 順の深さ優先）で、
     1 回の run の中で同じ `ModuleId` は 1 回だけたどり、最初に見つけた食い違いで止める。この失敗は次のとおりにする。
     - outcome は `ExecutionOutcome::RuntimeError`（`ErrorKind::Import`、kind `import`）。今 run の `Link` フェーズで起きる import の失敗
       （`ModuleLoader` の読込不能・構文不正・深度）と同じく `terminal_from_run_error` を通す。1 文も実行していないので catch の対象にならない。
       [組み込みAPI仕様](embedding-api.md) §8 の目標の `ExecutionOutcome::LinkError` が無いのは同仕様の逸脱一覧の既存の行のとおりで、
       その variant を足すときに一緒に移す（本スライスでは足さない）。
     - 診断は新しい message template 1 つ。文言は `import に失敗しました: 同じモジュールが別の内容で既に展開されています: <ModuleId>`
       （`<ModuleId>` は `@default/a.tsg` のような論理 ID で、host path を出さない。canonical message の正本の
       [次期意味論・実装決定](semantic-decisions.md) の error 表に、この設計 PR で行を足してある）。`src/stable_error.rs` の Import の message_id に
       `IMPORT_HASH_MISMATCH`（`"import.hash_mismatch"`）を末尾の番号で足す（per-template 採番の規則どおり。既存の番号は変えない）。
       行番号は hash が食い違った `import` 文の行（module の中なら、その module の中の行）。
     - context は poison しない（`InternalFailure` ではない）。失敗した run がそれまでに新しく展開した module は、実行が完了しなかった
       execution と同じく未展開に戻す。それより前の run が展開した module（hash の食い違った相手を含む）は残り、同じ hash の
       graph はその後も同じ context で run できる。課金は既存の `Link` フェーズの失敗と同じく rollback する。
     展開中のどの `import`（root にあるものも module の中にあるものも）でも、specifier の正規化に失敗するか、`ModuleId` が
     保持 source に無いときは `InternalFailure` にする（§10。例: `link_for_repl` の空 graph を `Engine::run` に渡したとき）。
  3. tree の `Engine::run`・`run_audited`（`src/embedding.rs` から `Evaluator::begin_execution` を呼ぶ経路）は、
     2 の linked program を使い、評価器の `ModuleLoader` を通さない。`run_for_repl` と、scheduler の handle 経路
     （`src/engine.rs` の `ExecutionHandle::poll` → `drive_one_slice` から呼ぶ `begin_execution`）は、従来どおり `ModuleLoader` を使い、
     観測挙動を変えない（`begin_execution` に読み込み元を選ぶ引数か別入口を足す。どちらにするかは実装の判断でよい）。
     scheduler の handle 経路の import を確かめるテストは `tests/scheduler_api.rs` に無いので、`begin_execution` を
     その場で差し替えると壊れても検出されない。既定の読み込み元を `ModuleLoader` のままにし、graph を使うのは
     `Engine::run`・`run_audited` が明示的に選んだときだけにする。
  4. VM file/stdin（`src/main.rs` の `execute_vm_with_path`）は `engine.link` の結果を捨てずに持ち、2 の関数で展開した
     program を `Compiler` に渡す。`ModuleLoader` をこの経路から外す。binary（別 crate）から 2 の関数と保持 source を
     使うための入口は、`link_for_repl` と同じく `#[doc(hidden)]` の CLI 内部 shim とし、外部 embedder 向けの公開契約を増やさない。
  5. 課金は、展開で新しく展開した module ごとに、保持 source の byte 長で
     `charge_source`・`charge_import` を行い、imported module record を 96 + `ModuleId` の UTF-8 byte 長で heap に課金する
     （[実行予算・協調実行仕様](execution-control.md) §5.1・§5.3）。tree は record token を展開済みの集合と同じ寿命で持ち、
     実行が完了しなかったときに展開済みの集合から外す（`ModuleLoader::forget` と同じ巻き戻し）。VM は main.rs の
     実行の寿命で持つ。課金の入口は、tree（`Evaluator::charge_link`）・VM（`Vm::charge_link`）とも `ModuleId` と保持 source を受け取る版を
     別に足す。`&[LoadedModule]` を受け取る既存の `charge_link` は、`ModuleLoader` 経路（tree の `run_repl_submission`・`Evaluator::run`・
     `run_phased` と scheduler の handle 経路の `begin_execution`、`src/main.rs` の VM REPL）と、既存テスト（`tests/differential.rs` の
     `Vm::charge_link` 呼び出し）のために入力も挙動も変えずに残す。
     REPL の `ModuleLoader` 経路の課金（canonical path の byte 長）は変えない。
  6. doc comment を新しい経路に合わせて直す（`src/sandbox.rs` 冒頭の「run 層の実 import 展開は依然 ModuleLoader」、
     `src/module.rs` 冒頭、`Engine::link_for_repl` の「`Engine::run` は `import_graph` を参照せず」、`main.rs` の
     「gate 通過の確認だけに使い、LinkedScript は破棄する」、`ExecutionContext::set_script_path`）。`set_script_path` は
     公開 API なので残す（`Engine::run` の import には効かなくなったことを doc に書く）。
- **範囲外（逸脱として残すもの）**:
  - tree REPL・VM REPL の import（評価器内蔵 `ModuleLoader`・CWD 相対・`sandbox.rs` / `TSUMUGI_SANDBOX` を読む。§10、
    設計ステータス段落）。REPL 用に `ModuleLoader` と `sandbox.rs` は残す。
  - scheduler の handle 経路（`src/engine.rs` の `Engine::create_execution` / `start`）。`&CompiledScript` を取り link を経ないため、
    展開できる graph が無い（逸脱一覧の scheduler の handle 経路の行。[実行予算・協調実行仕様](execution-control.md) §9.1 の
    `&LinkedScript` を取る形へ移すときに合わせて直す）。
  - link の `Cycle` と [言語仕様](language-spec.md)「循環 import」（skip して成功）の食い違い。link は既に循環を `LinkError::Cycle` で
    拒否しており（`tests/fixtures/import_circular.expected_err`）、本スライスは link の判定を変えない。
  - 課金を run の `Link` フェーズから `Engine::link` の `LinkRequest.budget` へ移すこと（embedding-api §5 の目標）。
  - VM backend adapter 本体（E9 残）。
- **観測される変化**:
  - file/stdin の import は、link が import root の下で読んだ内容だけを実行する。スクリプトの隣にある同名ファイルは読まれない。
  - import root の下にだけあるモジュール（スクリプトのディレクトリから同じ相対 path で見えないもの）が読めるようになる。
    `@NAME/...` の import がrunまで通る（`tests/cli_safe_profile.rs::at_syntax_import_fails_in_both_engines` の期待値を
    成功へ反転し、名前を `at_syntax_import_runs_in_both_engines` に変える。`tests/differential.rs` のこのテストへの参照コメントも直す）。
  - module の中の `import "b.tsg"` は、その module のディレクトリでなく mount `default` の root を基準にする（link が既に
    そう解決している。run が読む内容が link と一致するようになる）。
  - safe profile の file/stdin の import は `TSUMUGI_SANDBOX` を読まない。
  - 同じ `ExecutionContext` で、同じ `ModuleId` が違う内容になる 2 つの `LinkedScript`（root の違う resolver で link したものなど）を
    順に run すると、2 回目は `Link` フェーズで実装範囲 2 の import error になり 1 文も実行しない。今の `ModuleLoader` は canonical path を
    キーにするので、別々のファイルなら 2 回目も展開する。
  - imported module record の heap 課金が canonical path の byte 長から `ModuleId` の byte 長になり、import を含む実行の
    `heap_bytes` の値が変わる（§5.1 の目標に合わせる変化）。source/import の本数と bytes は同じファイル内容なら変わらない。
  - 上記以外の既存テストの期待値は変えない。変える必要が出たら実装を止めて判断待ちにする。
- **受入基準（fix-import-run-from-link-graph）**:
  - **ILG-AT-01**（issue の再現）: issue #291 の再現 1 の配置（`libs/a.tsg`、`evil/a.tsg`、`secret/s.tsg`、`evil/main.tsg`）で
    `--allow-import-root default=<libs>` を付けて `evil/main.tsg` を実行すると、`libs/a.tsg` の `who()` の結果が出力され、
    `evil/a.tsg` と `secret/s.tsg` の内容は実行されない。tree と `--vm` の両方。
    確かめ方: `tests/cli_safe_profile.rs` の subprocess test で、stdout が libs 側の文字列だけであること、`EVIL`・`SECRET` を含まないことを照合する。
  - **ILG-AT-02**（読み直さない・差し替えに強い）: (a) on-disk に無い module を返す in-memory resolver で link した `LinkedScript` を
    `Engine::run` すると、root が import した名前を使えて `Completed` になり、run の間の resolver call は 0。
    (b) `FilesystemModuleResolver` で tempdir の module を link した後、run の前にそのファイルを別内容へ書き換えても（削除しても）、
    run は link 時の内容を実行する。
    確かめ方: `src/embedding.rs` の unit test（既存の `CountingResolver` を使う (a) と、tempdir を使う (b)）で、評価結果の
    binding（または capture した stdout）と resolver の call 数を照合する。
  - **ILG-AT-03**（path の規則と展開の規則）: (a) `default` root の `sub/a.tsg` が `import "b.tsg"` を持つとき、root の
    `b.tsg` が展開され、`sub/b.tsg` は読まれない。(b) `@NAME/...` の import が tree・VM ともに成功し、名前を使える。
    (c) 2 つの module が同じ module を import する菱形で、共有 module の top-level 文は 1 回だけ、最初の `import` の位置で実行される。
    (d) 同じ `ExecutionContext` で同じ module を import する root を 2 回 run すると、2 回目は展開しない。1 回目が
    `RuntimeError` で終わった場合は 2 回目に再び展開する。
    (e) 同じ `ExecutionContext` で、`@default/a.tsg` を import する root を、内容の違う `a.tsg` を返す 2 つの resolver でそれぞれ link し、
    順に run すると、2 回目は `RuntimeError`（`ExecutionError` の `code` が `ErrorKind::Import`、`safe_message` が実装範囲 2 の文言、`line` が `import` 文の行）で終わり、
    root と module のどの文も実行しない（2 回目の `a.tsg` の top-level の `print` が出ない）。そのあと 1 回目と同じ graph を同じ context で
    run すると `Completed` になる（context は poison しない）。推移の場合も同じで、`a.tsg` が `import "b.tsg"` を持ち、2 つの resolver が
    同じ内容の `a.tsg` と内容の違う `b.tsg` を返すとき、2 回目は同じ `RuntimeError`（`safe_message` の `<ModuleId>` が `@default/b.tsg`、
    `line` が `a.tsg` の中の `import "b.tsg"` の行）で終わり、どの文も実行しない。
    確かめ方: (a)(b)(c) は `tests/cli_safe_profile.rs` の subprocess test（tree / `--vm`）で stdout を照合する。(d)(e) は
    `src/embedding.rs` の unit test で、module の top-level の `print`（capture した stdout）の回数と、(e) は outcome の variant・
    `ExecutionError` の `code`・`safe_message`・`line` を照合する。message_id は `src/stable_error.rs` の
    `representative_errors_resolve_per_template_ids`（この error が `import.hash_mismatch` に解決する）と、既存の
    `all_message_ids_are_unique`・`id_str_round_trips_all_tags` が通ることで確かめる。
  - **ILG-AT-04**（`TSUMUGI_SANDBOX` を読まない、REPL は不変）: safe profile で `TSUMUGI_SANDBOX` を import root と関係の無い
    ディレクトリに設定しても、file/stdin の import は成功する（tree / `--vm`）。REPL の import の既存テスト
    （`tree_repl_retries_failed_import`・`repl_imported_names_resolve_across_submissions_in_both_engines` ほか）は期待値を変えずに通る。
    確かめ方: `tests/cli_safe_ignores_legacy_env.rs`（または `tests/cli_safe_profile.rs`）の subprocess test で exit code と stdout を照合し、REPL は既存テストで確かめる。
  - **ILG-AT-05**（課金）: import を 2 本含む graph で、`Engine::run` 後の `BudgetUsage` の `source_count`・`source_bytes`・
    `import_count`・`import_bytes` が root と保持 source の byte 長どおりで、imported module record の heap 課金が
    96 + `ModuleId` の byte 長になる。`TSUMUGI_MAX_IMPORT_COUNT=0` などの N+1 拒否は 1 文も実行せずに起きる（既存の
    `import_count_limit_gates_file_execution` ほかが期待値を変えずに通る）。tree と VM で source/import の値が一致する。
    確かめ方: `src/embedding.rs` の unit test で `BudgetUsage` の各値を期待値と照合し、heap は record 1 件分の差を
    `ModuleId` の長さの違う 2 つの graph で比べる。tree/VM の一致は、新しい 2 経路を通す in-process テストを `tests/differential.rs` に足して確かめる。tree 側は `Engine::link` → `Engine::run`、
    VM 側は同じ `LinkedScript` から実装範囲 4 の `#[doc(hidden)]` 入口で展開した program を `Compiler` に渡し、実装範囲 5 の `ModuleId` 版の入口で課金して
    `Vm::run` する（main.rs の `execute_vm_with_path` と同じ組み立て）。両者の `BudgetUsage` の `source_count`・`source_bytes`・`import_count`・`import_bytes` を照合する。
    既存の `cap_at_17_source_count_charge_parity` は `ModuleLoader` 経路（`set_base_dir`・`ModuleLoader::link`・`Vm::charge_link(&[LoadedModule])`）を
    直接動かすテストで新しい経路を通らないため、`ModuleLoader` 経路（REPL などで残る）の回帰として期待値を変えずに通ることだけを確かめる。
- **想定の変更規模**: 本体（`#[cfg(test)]` を除く `src/`）は +250〜450 行・−50〜100 行程度。内訳の目安は
  `src/module.rs`（graph からの展開関数と正規化の共有、+100〜150）、`src/embedding.rs`（保持 source、run 経路の差し替え、
  doc(hidden) の入口、doc comment、+60〜120）、`src/eval.rs`（`begin_execution` の読み込み元の切り替え、`ModuleId → source_hash` の
  展開済み集合・hash 食い違いの error・record token、+60〜110）、`src/vm.rs`（`ModuleId` 版の課金入口を足す。既存の `charge_link` は残す。+10〜30）、`src/main.rs`
  （VM 経路、+15〜30・−15）、`src/sandbox.rs`（doc comment）、`src/stable_error.rs`（message_id 1 つ、+1〜3）。テストは unit / subprocess を合わせて +300〜450 行程度。
  触る仕組みは run 層の import 展開 1 つ（tree と VM の両入口を同じ関数で揃える）、受入基準は 5 項目で、
  [開発ループ手順書](loop-runbook.md) §11.1 に収まる。
  done にする実装 PR で、逸脱一覧の「file/stdin の run 層の import 展開が、link が resolver で確かめた source を使わない」行を削除し、
  冒頭の設計ステータス段落の「run層のimport展開は依然評価器内蔵`ModuleLoader`」を REPL と scheduler の handle 経路だけに直す。
  [言語仕様](language-spec.md)「現在の既知非適合」の issue #291 の項目を削除し、`TSUMUGI_SANDBOX` の項目を REPL だけに直す
  （同「ファイルI/Oサンドボックス」の本文は、この設計 PR で file/stdin の import が `TSUMUGI_SANDBOX` を読まない目標の記述に直してある）。
  REPL の imported module record が canonical path の byte 長で課金される差は、[実行予算・協調実行仕様](execution-control.md) の
  逸脱一覧に事実を確かめて行を足す。

### fix-legacy-sandbox-empty-list 実装スライス（区切り文字だけの `TSUMUGI_SANDBOX` を空の許可リストにする）

issue #291 の再現 2 を直す。legacy profile で `TSUMUGI_SANDBOX=","` のように区切り文字と空白だけを書くと、CLI
（`src/cli_capability.rs` の `build_legacy_sandbox_fs`）は host root が 0 個なのを未設定と同じに扱い、ファイルシステム全体を
security warning なしで許可する（逸脱一覧の該当行）。同じ値を `src/sandbox.rs` は空の許可リスト（全部拒否）と解釈する。
直し方は issue #291 の Q2=A（§14.3 の「sandbox設定ありでhost rootが0個」の項目）で確定している。

- **実装範囲**:
  1. `build_legacy_capabilities`（`src/cli_capability.rs`）で、`TSUMUGI_SANDBOX` が空文字列でなく、comma 区切りの各要素を trim すると
     空しか残らないときは、filesystem capability を grant しない（`builder.filesystem(...)` を呼ばない）。
     `build_legacy_sandbox_fs` の「`hosts.is_empty()` なら `build_legacy_unrestricted_fs()`」の分岐は削除する
     （呼び出し側で 0 個を先に分けるので到達しない。到達したら profile 構築 error にしてよい）。
  2. 1 のとき、security warning を stderr へ 1 件出す。出す場所と件数は `WARN_EMPTY_SANDBOX` と同じにし、文言は挙動に合わせた別のものを
     次の定数として置く（`WARN_EMPTY_SANDBOX` と並べて公開する。§14.3、PR #303 の Q1=A。返信なしのため推奨案で確定）。
     `警告: TSUMUGI_SANDBOX にパスが含まれていないため、legacy profile はファイルシステム操作をすべて拒否します`
     未設定・空文字列のときの `WARN_EMPTY_SANDBOX` と unrestricted の grant は変えない。
  3. `TSUMUGI_SANDBOX` を読むのは従来どおり CLI adapter が 1 回だけ（§14.3）。`src/sandbox.rs` の解釈は変えない
     （既に空の許可リストとして全部拒否する）。
- **範囲外（逸脱として残すもの）**:
  - 空文字列の `TSUMUGI_SANDBOX`（未設定と同じ unrestricted + warning、§14.3 の「sandbox未設定/空」）。
  - `TSUMUGI_ENV_ALLOW` の区切り文字だけの値の扱い（issue #291 の対象外。spec にも判断が無い）。
  - REPL の import が `sandbox.rs`（process 全体の `OnceLock`）を読む設計（fix-import-run-from-link-graph の範囲外と同じ）。
- **観測される変化**: legacy profile で区切り文字と空白だけの `TSUMUGI_SANDBOX` を書くと、script の filesystem 操作が
  すべて catch 可能な `sandbox` error（`ファイルシステム操作が許可されていません`）になり、stderr に 2 の警告が 1 行出る。
  filesystem を grant しないため、その場合の legacy の `CapabilitySetId` は filesystem group を含まない。
  それ以外の値（未設定・空文字列・path を 1 つ以上含む値）の挙動、safe profile の挙動は変えない。
- **受入基準（fix-legacy-sandbox-empty-list）**:
  - **LSE-AT-01**（全部拒否）: `--profile legacy` と `TSUMUGI_SANDBOX` = `,`・` , `・` `（空白 1 つ）のそれぞれで、
    実在するファイルの `read_file` が `ファイルシステム操作が許可されていません` で終わり（exit 1、ファイルの内容は出ない）、
    同じ呼び出しを `try` / `catch` で囲むと catch でき、後続の `print` が実行される。tree と `--vm` の両方。
    確かめ方: `tests/cli_legacy_profile.rs` の subprocess test で stdout・stderr・exit code を照合する。
  - **LSE-AT-02**（警告）: LSE-AT-01 の各値で、stderr に 2 の警告がちょうど 1 行出て、`WARN_EMPTY_SANDBOX` は出ない。
    未設定と空文字列では従来どおり `WARN_EMPTY_SANDBOX` が 1 行出て、filesystem が unrestricted のまま（既存テストが期待値を変えずに通る）。
    確かめ方: 同じ subprocess test で警告行を数え、既存の `tests/cli_legacy_profile.rs`・`tests/cli_default_profile_golden.rs` を通す。
  - **LSE-AT-03**（CLI の判定）: `TSUMUGI_SANDBOX` の値から legacy の filesystem grant と sandbox 側の警告を決める部分を、
    値を引数で受け取る内部関数（例: `legacy_filesystem_for(spec: Option<&str>)`）に切り出し、`,`・` , `・` ` では
    「grant 無し + 2 の警告 1 件」、未設定・空文字列では「unrestricted + `WARN_EMPTY_SANDBOX` 1 件」、path を含む値では
    「mount 構築 + 警告無し」を返す。
    確かめ方: `src/cli_capability.rs` の unit test で各値の戻り値を照合する。process env を書き換えるテストにしない（並列テストに敵対的なため）。
- **想定の変更規模**: 本体（`#[cfg(test)]` を除く `src/`）は `src/cli_capability.rs` だけで +20〜40 行・−5〜10 行程度
  （0 個の判定、警告の定数、`build_legacy_sandbox_fs` の分岐の削除、テストで値を注入できる内部関数への切り出し）。
  テストは `tests/cli_legacy_profile.rs` と `src/cli_capability.rs` の `#[cfg(test)]` に +80〜140 行程度。触る仕組みは legacy profile の
  filesystem 構築 1 つ、受入基準は 3 項目で、[開発ループ手順書](loop-runbook.md) §11.1 に収まる。
  done にする実装 PR で、逸脱一覧の「legacy profile で `TSUMUGI_SANDBOX` が区切り文字と空白だけの値のとき」の行を削除し、
  [言語仕様](language-spec.md)「現在の既知非適合」の区切り文字と空白だけの `TSUMUGI_SANDBOX` の項目を削除する。

### fix-fs-path-syntax-before-grant 実装スライス（Filesystem の grant が無いときもパスの形式を先に検査する）

loop:drift #318 の D-38 を直す。目標（§8.2・§8.5・§13）は、lexical なパスの形式検査を capability の有無より先に行い、
`PathError` を catch 可能な `argument` error にすることで、Filesystem の grant が無いときも同じ順序である（§8.5、D-38 Q1=A）。
実装は grant が無いと形式を見ずに `sandbox` error を返す（逸脱一覧の該当行）。

**grant が無いときの構文（判断役が選択、PR #332 の D-38 Q2=A）**: 形式の検査は profile のパス構文に従う。safe profile と埋め込み host は
`FilesystemTarget::parse`（`@MOUNT/...`。絶対パス・`.`・`..` は形式の誤り）、legacy profile は grant が無くても `LegacyFsTranslator::translate` と
同じ lexical 検査のうち root を引かない部分（空・NUL・component 内の `:`）で検査する。grant の無い legacy の set は、authority を持たない
「legacy の構文」の印だけを持つ。理由: §8.5 の Q1=A の理由（同じパスに grant の有無で違う種類の error を返さない）を legacy でも成り立たせるには、
grant が無いときも legacy の構文で検査するしかない。legacy の正しい形式の host パス（`/etc/passwd`・`../x`）は grant があれば `sandbox`（root の外）なので、
grant が無くても `sandbox` のままになり、error の種類がパスの字面だけで決まる（[マニフェスト](manifesto.md) 原則5）。形式の正しいパスについては、§14.3 の空の許可リストの
単一denial（`sandbox`）と fix-legacy-sandbox-empty-list の LSE-AT-01（実在する形式の正しいパスだけを使う。filesystem group を含まない `CapabilitySetId`）も変えずに済む（形式の誤りが `argument` になることは §14.3 に書く）。印は authority を
持たず、形式検査は adapter・OS を呼ばないので、deny-by-default（原則2）は弱まらない。採らなかった案: grant が無いときは profile にかかわらず
`FilesystemTarget::parse` で検査する案は、legacy で `/etc/passwd` が grant の有無で `argument` と `sandbox` に分かれ、整った形式のパスに「形式が不正」と
告げるため採らない（原則5・6）。legacy の空の許可リストで root 0 個の filesystem capability を grant する案は、何も許可していないのに set ID と
`capability_policy_hash` が filesystem group を含み監査の見え方が実態と食い違うため採らない（原則2・7）。

**印の持ち方（設計役が spec で確かめた点）**: 印は `CapabilitySet` の crate 内部の値（例: `FsPathSyntax { Safe, Legacy }`、既定は `Safe`）とし、
公開 API（`CapabilitySetBuilder` の公開メソッド）にしない。埋め込み host の構文は常に `FilesystemTarget::parse` である（§8.2）。印は
`CapabilitySetId`・filesystem policy encoding（§3.1・§8.6）に入れない。理由: 印は grant でなく、形式の誤りに返す error の種類だけを決める。
ID に入れると filesystem を grant しない legacy の set の ID が「filesystem group を含まない」（LSE-AT-01）以外の形で変わり、CAP-AT-28 の
golden bytes も変わる。legacy の set は env・clock・stdin・exit などの grant で safe の set と ID が既に異なるので、監査で profile を見分けられる。

**印を付ける入口（判断役が選択、PR #341 の Q1=A）**: 印を付ける `src/cli_capability.rs` は bin crate（`src/main.rs` の `mod cli_capability`）にあり、lib の `pub(crate)` は見えない。上の「crate 内部の builder メソッド」は実装できない設計時の見落としだった。入口は `#[doc(hidden)] pub fn CapabilitySetBuilder::legacy_fs_syntax` とし、binary（別 crate）から使う CLI 内部の shim として扱う。外部 embedder 向けの公開契約にせず、§3 の builder の API 一覧にも足さない（`link_for_repl` と同じ扱い。fix-import-run-from-link-graph 小節の実装範囲 4）。理由: 印は authority を持たず、形式の正しいパスは印の有無にかかわらず `sandbox` のままで adapter・OS も呼ばないので、embedder が呼んでも権限は増えず deny-by-default（原則2）は弱まらない。`CapabilitySetId` にも入らず、同じ set・入力から同じ結果になる（原則5）。変更が最小で公開契約を増やさない（原則8）。採らなかった案: 印を付けた legacy の set 全体を組む `#[doc(hidden)] pub` の関数を lib に置く案は、embedder から見える入口が結局 1 つ増え（印 1 bit でなく legacy の組み立て全体）、`build_legacy_capabilities` の一部を lib へ移して差分が増え、§14.3 の CLI adapter の境界も曖昧になるため採らない。印を `pub` の安定した builder メソッドとして §3 に足す案は、§8.2「埋め込み host の構文は常に `FilesystemTarget::parse`」に反し公開契約を理由なく増やす（原則8）ため採らない。

**Windows の component 内の `:`（判断役が選択、PR #341、Windows の `:`、Q1=A）**: `legacy_lexical_check` は切り出し前の `translate` の検査のまま変えない。Windows では `absolutize_lexical` の `PathBuf::push` が、`<ASCII 1 文字>:` で始まる中間の component（例: `d/a:b`）を drive prefix として path 全体を置き換え、`:` が `Component::Prefix` へ移って検査をすり抜ける。これは grant 済みの `translate` が従来から持つ挙動で、この小節の範囲外（範囲外の `absolutize_lexical` の項のとおり）である。直すと grant 済み経路の Windows の挙動が `sandbox` から `argument` に変わるため、別の fix スライス（整合点検の loop:drift）で、spec の追記と platform 差のテストを持たせて扱う。FPS-AT-03（tree）の `:` の確認は、Windows でも drive prefix にならない `d/foo.txt:stream` で行う（期待値は `argument`）。理由: 小節の「挙動は変えない」と「観測される変化」の範囲に収まり、grant 済みの Windows の挙動を黙って変えない（[マニフェスト](manifesto.md) 原則5・8）。すり抜けても grant が無ければ `sandbox` のままで権限は増えず（原則2）、穴は逸脱一覧に記録する（原則9）。採らなかった案: この PR で `legacy_lexical_check` に生の path の component 検査を足す案は、小節の範囲外で grant 済み `translate` の挙動を変えるため採らない。FPS-AT-03 の `:` の確認を外す案は、同じ範囲で確認を保てるため採らない。

- **実装範囲**:
  1. `src/capability.rs`: `LegacyFsTranslator::translate` の root を引かない lexical 検査（空・NUL・component 内の `:`）を関数に切り出し、
     `translate` もそれを使う（挙動は変えない）。`CapabilitySet` に crate 内部の構文の印を足し、crate 内部の builder メソッドで設定する。
     `CapabilitySetId` の計算は変えない。
  2. `src/cli_capability.rs`: legacy profile の set に、filesystem を grant するかどうかにかかわらず legacy の印を付ける
     （fix-legacy-sandbox-empty-list の後に grant しない場合もそのまま legacy の構文になる。このスライスは fix-legacy-sandbox-empty-list に依存しない）。
  3. `src/builtin_core.rs` の `dispatch_fs` の `None` 分岐で、各 builtin の arity・型の検査と path 引数（`rename` は 2 つ）の形式検査を、
     grant がある場合と同じ順に行ってから `sandbox` error を返す。構文は印に従う（safe は `FilesystemTarget::parse`、legacy は 1 の関数）。
     形式の誤りは `fs_route` と同じ `ARGUMENT_INVALID_PATH`（`ファイルパスの形式が不正です`）にする。印は `dispatch_fs` の呼び出し側
     （`src/builtin.rs`・`src/vm.rs`）から渡す。tree と VM は `dispatch_fs` を共有しているので、両方に効く。
- **範囲外**: 形式の正しいパスの扱い（grant が無ければ従来どおり `sandbox`）、link 層の malformed import specifier（§8.5 のとおり terminal）、
  legacy の `absolutize_lexical` が CWD を読む点（既存の挙動のまま）。
- **観測される変化**: safe profile と埋め込み host で filesystem を grant しないとき、形式の誤ったパス（絶対パス・`.`・`..` など）が
  `sandbox` でなく catch 可能な `argument` error になる。grant が無いときの arity・型の誤り（`read_file()`・`read_file(1)` など）も、grant があるときと同じく `sandbox` でなく arity・型の error になる（実装範囲 3 の帰結。今は `None` 分岐が arity・型の検査より先に `sandbox` を返す）。legacy profile では、区切り文字と空白だけの `TSUMUGI_SANDBOX`（fix-legacy-sandbox-empty-list により filesystem を grant しない。`src/cli_capability.rs` の `legacy_filesystem_for`）のとき、空・NUL・component 内の `:` を含むパスが `sandbox` でなく catch 可能な `argument` error に、arity・型の誤り（`read_file()`・`read_file(1)` など）が `sandbox` でなく arity・型の error になる。それ以外の legacy の値（未設定・空文字列・path を 1 つ以上含む値）は今も filesystem を grant するので、挙動は変わらない。
- **受入基準（fix-fs-path-syntax-before-grant）**:
  - **FPS-AT-01**（safe・grant 無し）: safe profile で filesystem を grant しないとき、`read_file("/etc/passwd")`・`read_file("../x")` が catch 可能な
    `argument` error（`ファイルパスの形式が不正です`）、`read_file("x.txt")`・`read_file("@data/x.txt")` が `sandbox` error になる。
    `rename("../a", "b")` も `argument` error になる。tree と `--vm` の両方。確かめ方: `tests/cli_safe_profile.rs` の subprocess test で stderr・exit code を照合する。
  - **FPS-AT-02**（grant の有無で一致）: safe profile で root `data` だけを grant したとき（`x.txt` は無い）、`read_file("/etc/passwd")`・`read_file("../x")` は
    `argument` error（FPS-AT-01 と一致）、`read_file("x.txt")` は `sandbox` error（mount `default` が未登録）、`read_file("@data/x.txt")` は
    grant 済み root 内の not-found の catch 可能な `host` error になる。grant の有無で一致するのは形式の誤りの 2 パスである。tree と `--vm` の両方。
    確かめ方: FPS-AT-01 と同じ test。
  - **FPS-AT-03**（legacy の印）: legacy の印を付けて filesystem を grant しない set で、`read_file("/etc/passwd")`・`read_file("../x")` が `sandbox` error、
    NUL を含むパスが `argument` error になり、印の有無で `CapabilitySetId` が変わらない。tree と VM の両方。
    確かめ方: `src/` の `#[cfg(test)]` の test（crate 内部の builder で印を付ける）。
- **想定の変更規模**: 本体（`#[cfg(test)]` を除く `src/`）は `src/capability.rs`・`src/builtin_core.rs`・`src/cli_capability.rs`・`src/builtin.rs`・`src/vm.rs` で
  +40〜90 行程度（lexical 検査の切り出し、印の field と builder メソッド、`None` 分岐の形式検査、呼び出し側の引数）。テストは +100〜180 行程度。
  触る仕組みは filesystem builtin の path 検査 1 つ、受入基準は 3 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
  done にする実装 PR で、逸脱一覧の「Filesystem の grant が無いとき」の行と、[言語仕様](language-spec.md)「現在の既知非適合」の該当項目を削除する。

### fix-rename-destination-delete 実装スライス（`rename` で移動先の `Delete` も要求する）

loop:drift #318 の D-39 を直す。builtin の `rename` は上書き版（`replace=true`）で、移動先の存在を調べずに移動元の `Delete`、
移動先の `Create` と `Delete` を事前要求する（§8.4 の builtin mapping、D-39 Q1=A）。実装は移動先の `Delete` を検査しない（逸脱一覧の該当行）。

- **実装範囲**:
  1. `src/builtin_core.rs` の `rename` で、`to` を `Create` で route した後、同じ root の operations に `Delete` が無ければ、
     adapter call 0 のまま catch 可能な `sandbox` error（`filesystem_denied`）を返す。移動先の存在は調べない（§8.5 の存在 oracle を作らない）。
  2. 検査の順は、移動元の route（`Delete`）→ 移動先の route（`Create`）→ 移動先の `Delete` とする。canonical resource label の扱いは
     `fs_route` の既存の規則（認可が通った時点で確定）を変えない。
  3. tree と VM は `dispatch_fs` を共有しているので、両方に効く。adapter の `rename` 契約（§8.3 契約6）と OS adapter は変えない。
- **範囲外**: 非上書き版の builtin（現行言語に無い）、root をまたぐ rename を OS adapter で実装すること（今は fail closed）。
- **観測される変化**: 移動元と移動先が同じ root のとき（CLI の今の唯一の成功経路）は、必要な権限が今と同じ（その root の `Delete` と `Create`）なので変わらない。
  移動先の root に `Create` があって `Delete` が無いときは、adapter を呼ぶ前に `sandbox` error になる（今は adapter まで進み、OS adapter では root をまたぐ rename の `host` error）。
- **受入基準（fix-rename-destination-delete）**:
  - **RDD-AT-01**: 移動元の root に `Delete`、移動先の root に `Create` だけを grant したとき、`rename` は catch 可能な `sandbox` error になり、
    adapter の `rename` は呼ばれない（呼び出しを数える adapter で 0 回）。移動先のファイルが有るときと無いときで同じ error になる。tree と VM の両方。
    確かめ方: 埋め込み API（`CapabilitySet` に呼び出しを数える `DirectoryHandle` を grant する）の test。
  - **RDD-AT-02**: 移動先の root に `Create` と `Delete` があり移動元に `Delete` があるとき、adapter の `rename` が `replace=true` で 1 回呼ばれる。
    同じ root の `rename` の既存のテスト（CLI の `--fs-op`）が期待値を変えずに通る。tree と VM の両方。
    確かめ方: RDD-AT-01 と同じ呼び出しを数える `DirectoryHandle` の埋め込み API test で、`rename` の呼び出し回数（1 回）と `replace` 引数（`true`）を照合する。既存のテストはそのまま通す。
- **想定の変更規模**: 本体は `src/builtin_core.rs` で +5〜15 行。テストは +80〜150 行程度。触る仕組みは filesystem builtin の認可 1 つ、受入基準は 2 項目。
  done にする実装 PR で、逸脱一覧の「builtin の `rename` は常に上書き版」の行を削除する。

### fix-print-newline-charge 実装スライス（`print` の output 課金に改行を含める）

loop:drift #318 の D-41 を直す。§7 は「grant時はUTF-8 bytes+改行をlogical write前に一括chargeする」と定めるが、tree・VM とも
`parts.join(" ")` の byte 長だけを課金し、改行の 1 byte を含めない（逸脱一覧の該当行）。

- **実装範囲**:
  1. `src/builtin.rs` の `apply_print`（tree）と `src/vm.rs` の print の課金で、`charge_output` に渡す byte 数を「payload の UTF-8 byte 長 + 1」にする。
     課金は従来どおり Stdout authority の検査と adapter の write より前に行う。adapter へ渡す bytes（`resolve_print` が改行を足す）は変えない。
  2. 加算は checked にする（`u64` の加算。overflow は既存の上限超過と同じ扱いでよい）。
- **範囲外**: `input` の課金、output の呼び出し回数の課金、REPL のプロンプトやバナー（CLI の出力で script の output ではない）。
- **観測される変化**: `output_bytes`（`charge_output` が同じ量を計上する `host_request_bytes`・`host_call_bytes` も）の計上と、tree の `BudgetCharged` 監査 event の量（output・host request・host call の bytes。`src/budget.rs` の課金の funnel を通る）が `print` 1 回につき 1 byte 増え、`TSUMUGI_MAX_OUTPUT_BYTES` の境界が改行を含めた byte 数になる。
- **受入基準（fix-print-newline-charge）**:
  - **PNC-AT-01**（N 境界）: `TSUMUGI_MAX_OUTPUT_BYTES=3` で `print("ab")` は成功し、`TSUMUGI_MAX_OUTPUT_BYTES=2` で `print("ab")` は
    `output の総バイト数が上限を超えました` で止まって stdout に何も書かれない（Output の write 0）。tree と `--vm` の両方。
    確かめ方: `tests/integration.rs` の subprocess test（既存の `output_bytes_limit_gates_print_in_both_engines` と同じ形）。
  - **PNC-AT-02**（計上）: `print("ab")` と `print()` の後の `output_bytes` が 3 と 1 で、tree と VM で一致する。
    確かめ方: 埋め込み API の usage（`committed.output_bytes`）を照合する test。既存の `output_bytes` を照合するテスト（`tests/differential.rs`・
    `tests/vm_builtin_call_lowering.rs` など）は tree と VM の一致を見るもので、期待値が変わるものがあれば改行分を足して直す。
- **想定の変更規模**: 本体は `src/builtin.rs` と `src/vm.rs` で +2〜10 行。テストは +40〜80 行程度。触る仕組みは print の output 課金 1 つ、受入基準は 2 項目。
  done にする実装 PR で、逸脱一覧の「`print` の output 課金に改行の 1 byte が入らない」の行を削除する。

### fix-repl-import-gate-tree 実装スライス（tree REPL の import を resolver gate に通す）

issue #327 の Q1=A を tree REPL に当てはめる（§10、逸脱一覧の REPL の行）。VM REPL は fix-repl-import-gate-vm、scheduler の handle 経路は
fix-handle-import-from-link（形は PR #339 の Q1=A・Q2=A で決まった。REPL の 2 本が `ModuleLoader` を使わなくなってから削除するため、その 2 本に依存して `todo`）で扱う。3 本は触る仕組みが別（tree REPL の link/run の入口、
VM REPL の session、alpha `Engine` の handle）なので分けた。

- **実装範囲**:
  1. `src/main.rs` の tree REPL（`run_repl` / `execute_repl_submission`）は、各 submission を `link_for_repl` でなく `Engine::link`
     （`LinkRequest.capabilities` に session の frozen set）に通す。`LinkError` は file/stdin と同じ `print_link_error` で表示し、
     language-state を変えずに次の入力へ進む（`Denied` なら `--allow-import-root NAME=PATH` を促す診断。[組み込みAPI仕様](embedding-api.md) §12 の結果表の
     「表示し次入力へ」。`InternalFailure` だけは従来どおり session を終える）。
  2. `src/embedding.rs` の `run_for_repl` は、`Engine::run` と同じく link が確かめた graph から import を展開する（§10 の展開の規則。
     context をまたぐ `ModuleId → source_hash` の判定、完了しなかった submission が展開した module の巻き戻し、run の `Link` フェーズでの課金）。
     REPL の budget のライフサイクル（session 累積・fuel だけ reset）は変えない。
  3. `link_for_repl` を削除し、`run_for_repl` が評価器内蔵 `ModuleLoader` を使う分岐（`Evaluator` の loader を使う `begin_execution` の REPL 用の経路）を
     使わなくする。`ModuleLoader` 本体と `sandbox.rs` は scheduler の handle 経路と VM REPL が使うので、このスライスでは残す。
  4. tree REPL の import の固定エラー文字列を前提にする既存テスト（`tests/integration.rs` の `tree_repl_retries_failed_import`・
     `repl_imported_names_resolve_across_submissions_in_both_engines`・`repl_resolves_imports_before_execution_in_both_engines`、
     ILG-AT-04 の「REPL は不変」の部分）は、`--allow-import-root` を渡す形と file/stdin の診断に直す。VM の側の期待値は fix-repl-import-gate-vm まで変えない。
- **範囲外**: VM REPL、scheduler の handle 経路、`ModuleLoader`・`sandbox.rs` の削除、REPL の起動時の既定 grant（Q1 の案 B。採らない）、
  REPL のプロンプト・バナーの文言。
- **観測される変化**: tree REPL で `--allow-import-root` なしの import は `Denied` の診断になり、session は続く。`--allow-import-root default=.` を渡せば
  今までの CWD 相対の import と同じ使い方になる。import の失敗の文字列は file/stdin と同じになる。
- **受入基準（fix-repl-import-gate-tree）**:
  - **RIT-AT-01**（未 grant）: tree REPL を `--allow-import-root` なしで起動し、CWD にある `m.tsg` を `import "m.tsg"` すると、stderr に file/stdin と同じ
    `Denied` の診断が出て、`m.tsg` の top-level の効果（`print`）が出ない。続く submission（`print(1)`）は実行され、EOF で exit 0。
    確かめ方: `tests/integration.rs` の subprocess test。resolver を呼ばないことは埋め込み API の test（呼ばれたら数える resolver を grant しない
    `Engine::link` が `Denied`）で確かめる。
  - **RIT-AT-02**（grant あり・submission をまたぐ）: `--allow-import-root default=.` で `import "m.tsg"` した名前が後の submission から使え、
    同じ `import` を 2 回目の submission に書いても top-level の効果は 1 回だけ出る。確かめ方: subprocess test。
  - **RIT-AT-03**（巻き戻しと hash）: (a) import の後に未捕捉の runtime error で終わった submission の後、同じ import を書いた submission で
    module が再び展開される（top-level の効果が出る）。(b) 展開済みの `m.tsg` の内容を submission の間に書き換えて再び import すると、
    1 文も実行せずに §10 の hash の食い違いの失敗になり、session は続く。確かめ方: subprocess test。
  - **RIT-AT-04**（run は graph だけを読む）: in-memory resolver（on-disk に無い module を返す）を grant した `Engine::link` の `LinkedScript` を
    `run_for_repl` に渡すと、その module が展開されて実行される。import を含み graph に module の無い `LinkedScript` を渡すと `InternalFailure`
    （§10 の内部契約違反）。確かめ方: `src/embedding.rs` か `tests/` の埋め込み API の test。
- **想定の変更規模**: `src/main.rs` の REPL の link/表示 +30〜60 行、`src/embedding.rs` の `run_for_repl` の展開の切り替え +40〜100 行、
  `link_for_repl` と REPL 用の loader 分岐の削除 −60〜120 行。合計 150〜300 行。テストは +100〜200 行と既存 3〜4 本の修正。
  触る仕組みは tree REPL の link/run の入口 1 つ、受入基準は 4 項目。done にする実装 PR で、逸脱一覧の REPL の行から tree の部分を除く
  （fix-repl-import-gate-vm が done なら行を削除する）。[脅威モデル](threat-model.md) の逸脱一覧の REPL・handle 経路の行も同じく自分の部分を除く。

### fix-repl-import-gate-vm 実装スライス（VM REPL の import を resolver gate に通す）

issue #327 の Q1=A を VM REPL（`src/main.rs` の `run_repl_vm`）に当てはめる。VM file/stdin（`execute_vm_with_path`）と同じく、gate 用の
`Backend::TreeWalk` engine で `compile` → `link` を通し、link の graph から展開した program を `Compiler` + `Vm` で実行する。

- **実装範囲**:
  1. 各 submission を `EmbeddingEngine::compile`（`retain_source = true`）→ `Engine::link`（session の frozen set）に通す。`LinkError` は
     `print_link_error` で表示して次の入力へ進む（tree REPL と同じ）。
  2. link の graph から import を展開する。`expand_for_cli` は 1 回の実行用なので、session が `ModuleId → source_hash` の展開済みの表を持ち、
     §10 の規則（同じ `ModuleId`・同じ hash は展開しない、hash が違えば 1 文も実行せずに失敗、子孫も照合）をそのまま当てはめる。
     表は今の `compiler_checkpoint` と同じ transaction に入れ、compile error・runtime error で終わった submission が足した行は巻き戻す。
     source/import の課金は今の `charge_link` と同じく Link フェーズで行う（`charge_link_graph` の形でよい）。
  3. `run_repl_vm` から `ModuleLoader` を外す（`src/main.rs` の `ModuleLoader` の import も無くす）。
- **範囲外**: tree REPL、scheduler の handle 経路、`ModuleLoader` 本体・`sandbox.rs` の削除（handle 経路が使う）、VM backend adapter（E9 残）。
- **受入基準（fix-repl-import-gate-vm）**:
  - **RIV-AT-01**（未 grant）: `--vm` の REPL で RIT-AT-01 と同じ入力を与えると、stderr・stdout・exit code が tree REPL と同じになる。
    確かめ方: `tests/integration.rs` の subprocess test（tree と `--vm` の両方を同じ期待値で回す）。
  - **RIV-AT-02**（grant あり・submission をまたぐ）: RIT-AT-02 と同じ入力で tree と同じ出力。確かめ方: 同上。
  - **RIV-AT-03**（巻き戻しと hash）: RIT-AT-03 の (a)(b) と同じ入力で tree と同じ出力。compile error で終わった submission の import も
    巻き戻される。確かめ方: 同上。
  - **RIV-AT-04**（`ModuleLoader` を使わない）: `src/main.rs` に `ModuleLoader` の参照が無く、`TSUMUGI_SANDBOX` を import root と関係の無い
    ディレクトリにしても `--vm` の REPL の import の成否が `--allow-import-root` だけで決まる。確かめ方: subprocess test と `grep` の確認を PR 本文に貼る。
- **想定の変更規模**: `src/main.rs` の `run_repl_vm` の書き換え +100〜220 行・−60〜90 行（展開済みの表と transaction を含む）。
  テストは +80〜150 行。触る仕組みは VM REPL の session 1 つ、受入基準は 4 項目。done にする実装 PR で、逸脱一覧の REPL の行から VM の部分を除く（fix-repl-import-gate-tree が done なら行を削除する）。[脅威モデル](threat-model.md) の逸脱一覧の REPL・handle 経路の行も同じく自分の部分を除く。

### fix-handle-import-from-link 実装スライス（scheduler の handle 経路の import を link 済み graph から展開）

issue #327 の Q2=A を scheduler の handle 経路（alpha `Engine`、`src/engine.rs` の `compile` / `create_execution` / `start`）に当てはめる。
形は PR #339 の Q1=A・Q2=A（判断役が選択、PR #339）による。

- **決定記録**:
  - Q1=A: alpha `Engine::create_execution` / `start` の signature は変えず、handle の初回 poll の Link フェーズ（`Created` / `Linked`、`Running` より前）で、
    context に grant された `module_resolver` を使う embedding と同じ link を通し、その graph から import を展開する。理由: [実行予算・協調実行仕様](execution-control.md)
    §9.2 の「Created --pollでlink成功--> Linked」と §1.1 の「link を同じ handle で進める」がこの形を目標に定めており、TM-AT-24（execution 中の resolver
    呼び出し 0 回）を handle 経路で満たし、import の読み込み経路を link 1 つに減らす（[マニフェスト](manifesto.md) 原則 2・5・8）。`start(&LinkedScript)`・`LinkOptions`
    の形の差は execution-control の逸脱一覧（§9.1）のまま E10 に残す。採らなかった案 B（alpha `start` だけが embedding の `LinkedScript` を取る）は、2 つの `Engine`・
    `CompiledScript` を E10 より前に部分的に結ぶ中間の形を公開 API に固定し（§1.1 の「旧型と最終型を併存させない」）、`create_execution` の扱いが決まらないため採らない。
    案 C（E10 を先に行う）は、未設計の大きな仕事の後ろまで ambient な読み込みを残すため採らない（優先順位の表「明示的な capability ＞ ambient authority による利便性」）。
  - Q2=A: alpha の同期 wrapper（`Engine::execute` / `execute_repl_submission`）も `create_execution` を通るので同じ gate に含め、`module_resolver` を grant していない
    alpha 利用者の import は `Denied` にする。理由: 入口によらず同じ規則にし（原則 2・5、TM-024 の「load 経路差で policy を迂回する」）、[組み込みAPI仕様](embedding-api.md)
    §13（Release N-1 の 3「旧 wrapper は ambient 権限を付与しない」）とも一致する。alpha の後方互換性はマニフェストの「目指さないもの」。採らなかった案 B
    （wrapper だけ `ModuleLoader` を残す）は ambient な読み込みを残し原則 2 と TM-024 に反しうるため採らない。
- **実装範囲**:
  1. `src/engine.rs` の handle の Link フェーズ（初回 poll、`Evaluator::begin_execution` を呼ぶところ）で、context の `CapabilitySet` の `module_resolver` を使い、
     embedding の `Engine::link` と同じ規則（cancel の観測 → resolver 未 grant + import は resolver 呼び出し 0 回の terminal `Denied` → graph の解決・UTF-8 検証・module 単体 compile）
     で graph を作る。失敗の outcome は §1.1（execution-control）の写像（`Denied` / `HostError` / `BudgetExceeded` / … / `LinkError`）に従う。
  2. 展開は §10 の規則のまま `Evaluator::begin_execution_from_graph`（`expand_from_graph`）で行い、評価器の `ModuleLoader` を使う `begin_execution` の経路を無くす。
  3. `src/module.rs` の `ModuleLoader` と、`src/sandbox.rs` の import 用の検査（`check_path` ほか）を削除する。`TSUMUGI_SANDBOX` は CLI の legacy profile（§14.3）が読むだけになる。
  4. `src/` のコメントにある `ModuleLoader` への言及（`src/value.rs` の所有構造の説明、`src/vm.rs` の link 課金の説明、`src/embedding.rs`・`src/eval.rs`・`src/main.rs` の doc ほか）を、
     link の graph からの展開の説明に書き換えるか削除する。
  5. `ModuleLoader` を前提にする既存テスト（`tests/engine_api.rs`・`tests/scheduler_api.rs` の import を含むもの、`src/eval.rs`・`src/module.rs` のテスト）は、resolver を grant する形に直すか削除する。
- **範囲外**: `start(&LinkedScript)`・`LinkOptions` の導入と 2 つの `Engine` の統合（E10）、REPL（fix-repl-import-gate-tree / -vm）。
- **受入基準（fix-handle-import-from-link）**:
  - **HIL-AT-01**（未 grant）: `module_resolver` を grant しない context で、import を含む script を `create_execution` → `poll` すると、`Running` に入らず resolver 呼び出し 0 回の
    terminal `Denied` になる（1 文も実行しない）。`start` と同期 wrapper の `execute` / `execute_repl_submission` も同じ。確かめ方: `tests/scheduler_api.rs` と `tests/engine_api.rs`。
  - **HIL-AT-02**（grant あり・execution 中の resolver 0 回、TM-AT-24）: 呼ばれた回数を数える resolver を grant し、import を 2 本含む script を 1 slice ずつ poll すると、resolver は
    Link フェーズで import の数だけ呼ばれ、`Running` 以降は 0 回で、module の top-level が実行される。確かめ方: `tests/scheduler_api.rs`。
  - **HIL-AT-03**（読み直さない）: on-disk に無い module を返す in-memory resolver で handle 経路の import が実行され、CWD に同名のファイルがあっても読まれない。確かめ方: 同上。
  - **HIL-AT-04**（経路の削除）: `src/` に `ModuleLoader` の定義・参照（コメントを含む。実装範囲 4 で書き換える）が無く、`src/sandbox.rs` に import 用の検査が無い。確かめ方: `grep` の結果を PR 本文に貼る。
- **想定の変更規模**: `src/engine.rs`・`src/eval.rs` の Link フェーズの切り替え +80〜200 行、`src/module.rs` の `ModuleLoader` と `src/sandbox.rs` の import 検査の削除 −300〜500 行。
  合計 400〜700 行。触る仕組みは handle の Link フェーズ 1 つ（削除はその結果）、受入基準 4 項目。done にする実装 PR で、逸脱一覧の handle 経路の行（§10）と、
  [脅威モデル](threat-model.md) の逸脱一覧の REPL・handle 経路の行のうち handle の部分を削除する（REPL の 2 本が done なら行ごと削除する）。execution-control の逸脱一覧（§9.1）の行は形の差として残す。
- **依存**: REPL（tree・VM）が `ModuleLoader` を使わなくなってから削除するので、fix-repl-import-gate に依存する（issue #366 で、統合前の 2 本 fix-repl-import-gate-tree / -vm を
  この 1 本にまとめた。この小節の「REPL の 2 本」「REPL（fix-repl-import-gate-tree / -vm）」も fix-repl-import-gate を指す）。fix-repl-import-gate は done（PR #446）なので、
  issue #478 の設計 PR（PR #479）で `ready` にした（設計の中身は変えていない）。

### fix-repl-import-gate 実装スライス（tree REPL と VM REPL の import を同じ PR で resolver gate に通す）

issue #366（kamonabe、issue #353 の進め方 A）により、fix-repl-import-gate-tree と fix-repl-import-gate-vm（どちらも PR #339 の設計、issue #353 で `blocked`）を
この 1 本にまとめる。2 本は `slices.toml` から外し（分割のときと同じく、元の id は置き換えて残さない）、上の 2 つの小節は PR #339 の時点の記録として残す。
目標（§10、issue #327 の Q1=A、PR #339 の設計）は変えない。取り消し（PR #351 の方向）はしない。
fix-handle-import-from-link の `depends_on` は、この 1 本に付け替えた（同小節の「依存」の「REPL の 2 本」は、このスライスを指すものとして読む）。

- **まとめた理由**: 2 本を別の実装 PR にすると、片方だけが入った間に、同じ REPL 入力・同じ権限で tree は `Denied`・`--vm` は import が成功する（またはその逆）。
  これは [マニフェスト](manifesto.md) 原則 5（予測可能性。backend 間で意味論を変えない）に反するため（issue #353 の経緯、issue #366）。
  tree と VM の REPL の import の挙動は、この 1 本の実装 PR で同時に変える。
- **§14.1 の例外**: [開発ループ手順書](loop-runbook.md) §14.1 の「触る仕組みは 1 つまで」を超える（tree REPL の link/run の入口と、VM REPL の session の 2 つ）。
  同じ変更（submission ごとに link 時の resolver gate に通し、link の graph から展開する）を 2 つの backend に当てるもので、原則 5 を守るための例外として
  issue #366 で kamonabe が認めた。`src/` の行数（下の「想定の変更規模」）と受入基準の数は §14.1 の上限に収まる。この例外は、このスライスだけに当てはまる。
- **実装範囲**: fix-repl-import-gate-tree の実装範囲 1〜3 と、fix-repl-import-gate-vm の実装範囲 1〜3 を合わせたもの（内容は上の 2 つの小節のとおり。要点を次に挙げる）。
  1. tree REPL（`src/main.rs` の `run_repl` / `execute_repl_submission`）: 各 submission を `link_for_repl` でなく `Engine::link`（session の frozen set）に通し、
     `LinkError` は `print_link_error` で表示して language-state を変えずに次の入力へ進む（`InternalFailure` だけは session を終える）。
  2. `src/embedding.rs` の `run_for_repl`: link が確かめた graph から import を展開する（§10 の展開の規則、完了しなかった submission が展開した module の巻き戻し、
     run の `Link` フェーズでの課金）。REPL の budget のライフサイクルは変えない。`link_for_repl` と REPL 用の `ModuleLoader` の分岐を削除する。
  3. VM REPL（`src/main.rs` の `run_repl_vm`）: 各 submission を `EmbeddingEngine::compile`（`retain_source = true`）→ `Engine::link` に通し、`LinkError` は tree と同じく表示して次へ進む。
     session が `ModuleId → source_hash` の展開済みの表を持ち、§10 の規則をそのまま当てはめる。表は `compiler_checkpoint` と同じ transaction に入れ、
     compile error・runtime error で終わった submission が足した行を巻き戻す。source/import の課金は Link フェーズで行う。
  4. `run_repl_vm` と `src/main.rs` から `ModuleLoader` を外す。
  5. REPL の import の固定エラー文字列や `ModuleLoader` を前提にする既存テスト（`tests/integration.rs` の `tree_repl_retries_failed_import`・
     `repl_imported_names_resolve_across_submissions_in_both_engines`・`repl_resolves_imports_before_execution_in_both_engines`、ILG-AT-04 の「REPL は不変」の部分）を、
     `--allow-import-root` を渡す形と file/stdin の診断に、tree と `--vm` の両方で直す。
- **範囲外**: scheduler の handle 経路（fix-handle-import-from-link）、`ModuleLoader` 本体・`sandbox.rs` の削除（handle 経路が使う）、VM backend adapter（E9 残）、
  REPL の起動時の既定 grant（issue #327 の Q1 の案 B。採らない）、REPL のプロンプト・バナーの文言。
- **観測される変化**: tree と `--vm` の REPL で、`--allow-import-root` なしの import は file/stdin と同じ `Denied` の診断になり、session は続く。
  `--allow-import-root default=.` を渡せば今までの CWD 相対の import と同じ使い方になる。import の失敗の文字列は file/stdin と同じになる。
  `TSUMUGI_SANDBOX` は REPL の import の成否に関わらなくなる。どの入力でも tree と `--vm` の結果は同じである。
- **受入基準（fix-repl-import-gate）**: RIT-AT-01..04 と RIV-AT-01..04（計 8 項目）を引き継ぎ、§14.1 の 5 項目に収めるため、tree と `--vm` に同じ入力を与えて
  同じ結果になることを確かめる差分テストに寄せて整理した（issue #366）。subprocess test は、1 つの入力と期待値の組を tree と `--vm` の両方で回す形にする。
  - **RIG-AT-01**（未 grant。RIT-AT-01・RIV-AT-01）: tree と `--vm` の REPL を `--allow-import-root` なしで起動し、CWD にある `m.tsg` を `import "m.tsg"` すると、両方とも
    stderr に file/stdin と同じ `Denied` の診断が出て、`m.tsg` の top-level の効果（`print`）が出ない。続く submission（`print(1)`）は実行され、EOF で exit 0。
    stdout・stderr・exit code は tree と `--vm` で一致する。確かめ方: `tests/integration.rs` の subprocess test（両 backend を同じ期待値で回す）。resolver を呼ばないことは
    埋め込み API の test（呼ばれたら数える resolver を grant しない `Engine::link` が `Denied`）で確かめる。
  - **RIG-AT-02**（grant あり・submission をまたぐ。RIT-AT-02・RIV-AT-02）: `--allow-import-root default=.` で `import "m.tsg"` した名前が後の submission から使え、
    同じ `import` を 2 回目の submission に書いても top-level の効果は 1 回だけ出る。tree と `--vm` で出力が一致する。確かめ方: RIG-AT-01 と同じ形の subprocess test。
  - **RIG-AT-03**（巻き戻しと hash。RIT-AT-03・RIV-AT-03）: (a) import の後に未捕捉の runtime error で終わった submission の後、同じ import を書いた submission で
    module が再び展開される（top-level の効果が出る）。(b) compile error で終わった submission の import も同じく巻き戻される。(c) 展開済みの `m.tsg` の内容を
    submission の間に書き換えて再び import すると、1 文も実行せずに §10 の hash の食い違いの失敗になり、session は続く。(a)〜(c) とも tree と `--vm` で出力が一致する。
    確かめ方: RIG-AT-01 と同じ形の subprocess test。
  - **RIG-AT-04**（run は graph だけを読む。RIT-AT-04）: in-memory resolver（on-disk に無い module を返す）を grant した `Engine::link` の `LinkedScript` を
    `run_for_repl` に渡すと、その module が展開されて実行される。import を含み graph に module の無い `LinkedScript` を渡すと `InternalFailure`（§10 の内部契約違反）。
    確かめ方: `src/embedding.rs` か `tests/` の埋め込み API の test。
  - **RIG-AT-05**（ambient な経路を使わない。RIV-AT-04 と fix-repl-import-gate-tree の実装範囲 3）: `src/main.rs` に `ModuleLoader` の参照が無く、`src/embedding.rs` に
    `link_for_repl` が無い。`TSUMUGI_SANDBOX` を import root と関係の無いディレクトリにしても、tree と `--vm` の REPL の import の成否が `--allow-import-root` だけで決まり、
    両 backend で一致する。確かめ方: subprocess test と、`grep` の確認を PR 本文に貼る。
- **想定の変更規模**: fix-repl-import-gate-tree の 150〜300 行と fix-repl-import-gate-vm の 160〜310 行を合わせ、`src/` は 310〜610 行（削除を含む）。
  テストは +180〜350 行と既存 3〜4 本の修正。§14.1 の行数（1000 行以内）と受入基準（5 項目以内）に収まり、触る仕組みは上の例外のとおり 2 つ。
  done にする実装 PR で、逸脱一覧の REPL（tree・VM）の行を削除し、[脅威モデル](threat-model.md) の逸脱一覧の REPL・handle 経路の行から REPL の部分を除く。
- **依存**: なし（fix-import-run-from-link-graph は done）。

### manifesto-check-ambient-surface 実装スライス（src/ の production コードの ambient な OS・network・process の直接呼びを許可リストで固定する）

loop-guard §4.1 の 1 段目（機械チェック）のうち、[マニフェスト](manifesto.md) 原則 2（ambient authority を既定で公開しない）と原則 8（外部効果はホスト境界の後ろ）を、
`cargo test` で走る静的検査として固定する（週次計画 #355・#417 の P-1、親 AUD-022）。CAP-AT-27（本書 §19）の静的検査の対象と精度を広げるスライスで、§19 の目標の文は変えない。
検査の置き場所・許可リストの単位・`std::thread` と `UNIX_EPOCH` の扱いは、判断役が選択（PR #460）の Q1=A・Q2=A・Q3=A・Q4=B・Q5=A による（下の「決定記録」）。

- **前提（設計時点の main 968b64f で確かめたこと）**:
  - `tests/ambient_access_audit.rs::core_has_no_direct_ambient_os_access` は `src/` 直下の `*.rs` だけを走査し、`src/bin/` などのサブディレクトリを見ない。
  - 同テストは行頭の空白を除いて `#[cfg(test)]` で始まる最初の行で走査を打ち切る。`src/embedding.rs` では 1842 行目の構造体フィールドの `#[cfg(test)]` で打ち切られ、
    `mod tests`（3647 行目）までの production コード（`std::thread::park_timeout` を使う同期 wrapper の待機など）が検査されていない。
  - 許可リストはファイル単位（`main.rs`・`cli_capability.rs`・`capability.rs`・`module.rs`・`sandbox.rs`）で、許可したファイルの中ではすべてのパターンが素通りする。各行に原則の記載は無い。
  - 検出パターンは `std::env::var` など 9 個の完全修飾の文字列で、`use std::fs;` のあとの `fs::write` のような `use` 経由の呼びを拾わない。`std::net`・`std::process::Command`・
    `std::thread` の生成・`std::time::Instant::now` は対象外である。
  - 上の範囲を広げた試算では、許可リスト外の production コードの該当は `src/host_pending.rs`（adapter executor の `std::thread::spawn`）、`src/embedding.rs`（同期 wrapper の
    `std::thread::park_timeout`）、`src/budget.rs`（`SystemMonotonicClock` の `std::time::Instant::now`）、`src/bin/gen_builtins_doc.rs`（`use std::fs`）、`src/builtin_core.rs`（`resolve_now` の `use std::time::UNIX_EPOCH` と `duration_since(UNIX_EPOCH)`。
    Clock capability の `now_utc()` から受け取った値を秒へ写すだけで、system clock は読まない）である。`UNIX_EPOCH` はほかに `src/embedding.rs`（5013 行）・`src/vm.rs`（2810 行）・
    `src/capability.rs`（2548 行）にもあるが、いずれも `#[cfg(test)] mod tests` の中（それぞれ 3647・2643・2533 行から）なので検査の対象外である。
  - 今の許可ファイルの production コード（各ファイルの `#[cfg(test)] mod tests` より前）で、広げたパターンに当たるものは次のとおりで、組の単位の許可（Q2=A）にするときはすべてを組として載せる。
    `src/main.rs`: `std::process::exit`・`use std::fs`・`use std::env as std_env`・`io::stdin`（56・247 行）・`io::stdout`（45 行。5 行の `use std::io::{self, Read, Write};` 経由で、完全修飾の照合には当たらない）・`std::thread::Builder`（24 行。CLI の実行スレッドのスタック確保）。
    `src/cli_capability.rs`: `std::env::var`・`vars`・`current_dir`。`src/capability.rs`: `std::fs`（`use std::fs` を含む）・`std::env::current_dir`・`std::io::stdin`・`stdout`・
    `use std::time::SystemTime`・`SystemTime::now`。`src/module.rs`: `std::fs`・`std::env::current_dir`。`src/sandbox.rs`: `std::env::var`・`current_dir`。
    許可リスト外のファイルの該当は上の項目のものだけで、ほかの production の `std::process`・`std::net`・`std::io::std*`・`use std::{...}` の取り込みは無い（main 968b64f の木で確かめた）。
    いずれもホスト側の adapter・待機・開発用ツール、または capability 経由の値の変換で、script が ambient に権限を得る経路ではないため、理由付きで許可リストに載せる見込みである（`src/` の変更 0 行）。
- **実装範囲**:
  1. 検査は既存の `tests/ambient_access_audit.rs` を拡張して 1 本に保つ（Q1=A）。ファイル冒頭に、検査項目ごとに守る原則（OS・network・process・clock の項目は原則 2・8、`std::thread` の項目は原則 1・3）と CAP-AT-27 の対応表を置く。
  2. 走査対象を `src/` 配下の全 `*.rs`（サブディレクトリを含む）にする。
  3. test コードの除外を、`#[cfg(test)]` の直後の item が `mod` であるもの（その module の終わりまで）に限る。フィールド・文・関数に付いた `#[cfg(test)]` では走査を打ち切らない。
  4. 検出パターンを広げる: `std::env::` のすべて（`args`・`set_var` を含む）、`std::fs`、`std::io::stdin`・`stdout`・`stderr`（修飾無しの `io::stdin`・`io::stdout`・`io::stderr` も照合する。Q5=A）、`std::process`（`exit`・`Command`・`abort`・`id`）、
     `std::net`、`std::thread`（`spawn`・`Builder`・`park*`・`sleep`）、`std::time::SystemTime`・`UNIX_EPOCH`、および修飾無しの `SystemTime::now`・`Instant::now`（既存の `SystemTime::now` の照合を残す）。`std::thread::current` は検出しない（`available_parallelism` と同じ扱い）。`use` 文でこれらの module・item を取り込む行も検出する
     （取り込み自体を違反として数え、以降の短縮名の呼びは追わない）。
  5. 許可リストを「ファイル・パターン」の組の単位にし（Q2=A）、各組に理由と原則を書く。許可リストにある組が実際には 1 度も一致しなければ検査を失敗させる（古い許可を残さない）。
  6. 試算で見つかった `std::thread` の該当（`host_pending.rs` の `spawn`、`embedding.rs` の `park_timeout`、`main.rs` の `Builder`。許可は `host_pending.rs`×`spawn`・`embedding.rs`×`park*`・`main.rs`×`Builder` の 3 組）は、ホスト側の adapter executor・同期 wrapper の待機・CLI adapter の実行スレッドのスタック確保として、原則 1・3（と 8）を理由に許可リストに載せる（Q3=A）。
     `UNIX_EPOCH` は検出パターンに残し、`builtin_core.rs`×`UNIX_EPOCH` を「Clock capability から受け取った値の変換で、system clock を読まない」という理由（ambient な呼びの例外ではなく capability 経由の値の変換であること）と原則 2 で許可リストに載せる（Q4=B）。載せられない該当が見つかったら、本スライスで
     `src/` を直さず、`fix-` スライスとして PM に返す。
  7. 動的検査 `safe_default_denies_all_ambient_operations` は変えない。
- **検査の限界**: 行単位の文字列照合なので、許可した組のファイルの中の同じパターンの別の使い方は区別しない。たとえば `builtin_core.rs` の中で `UNIX_EPOCH.elapsed()`
  （`SystemTime::elapsed` は内部で現在の system clock を読む）を書いても、`builtin_core.rs`×`UNIX_EPOCH` の許可で素通りする。capability から受け取った `SystemTime` に対する
  `.elapsed()` も、`now` も `std::time` も現れないので、どのファイルでも検出されない。`use std::io as x;` のような別名のあとの `x::stdin()` や、`std::io::stdin` 以外の経路での再 export を通した呼びも検出されない（Q5=A でも残る）。これらはレビューで見る。
- **範囲外**: lib の script 到達経路の `process::exit`・`abort`・`panic!` の検査（manifesto-check-no-host-abort）。構文木による厳密な解析（文字列照合のまま）。
  `.github/`（凍結）の変更。§19 の CAP-AT-27 の目標の文の変更。
- **受入基準**:
  - **MAS-AT-01**（走査の範囲）: `src/` 配下のサブディレクトリの `*.rs` も走査され、`#[cfg(test)] mod` より前でもフィールド等の `#[cfg(test)]` で打ち切られない。
    確かめ方: 検査関数を小さい入力（文字列）で呼ぶ unit を同じテストファイルに置き、サブディレクトリ相当のパスとフィールドの `#[cfg(test)]` の後ろの違反が検出されることを確かめる。
  - **MAS-AT-02**（検出パターン）: 実装範囲 4 のパターンと `use` 経由の取り込みが、それぞれ違反として検出される。確かめ方: パターンごとの文字列入力の unit（修飾無しの `SystemTime::now` と、複数行の `use std::time::{ SystemTime }` のあとの `SystemTime::now()`、`use std::io;` のあとの `io::stdin()` を含む）。
  - **MAS-AT-03**（許可リスト）: 許可リストの各組に理由と原則があり、一致しない組があると検査が失敗する。確かめ方: unit と、`cargo test --test ambient_access_audit` が main で通ること。
  - **MAS-AT-04**（対応表）: テストファイル冒頭に、検査項目・守る原則・CAP-AT-27 の対応表がある。確かめ方: レビューで読む。
- **想定の変更規模**: `tests/ambient_access_audit.rs` が +150〜250 行（既存の静的検査の置き換えを含む）。`src/` は 0 行の見込み（実装範囲 6 のとおり、直す必要が出たら fix スライスへ）。
  §14.1 の行数と受入基準（5 項目以内）に収まり、触る仕組みは「src/ の静的検査（tests/ の 1 本）」1 つ。逸脱一覧の変更は見込まない。
- **依存**: なし。
- **決定記録**（判断役が選択（PR #460））:
  - **Q1=A**（検査は既存の `tests/ambient_access_audit.rs` を拡張して 1 本に保つ）。理由: 同じ性質（原則 2・8）を 2 つの検査・2 つの許可リストで持つと、食い違ったときにどちらが正しいか説明できなくなる（原則 9、優先順位の表「再現可能な検証」）。
    別ファイルにしても既存の取りこぼし（前提）は残り、CAP-AT-27 の裏付けが弱いままになる。広げたパターンは既存の 9 パターンを含むので、置き換えで CAP-AT-27 の検出は狭まらない。
    採らなかった案 B（新しいファイルを置き、既存の検査を残す）は、名前で見つけやすい利点が冒頭の対応表（MAS-AT-04）で足り、許可リストの二重持ちが原則 8・9 に対して劣るため採らない。
  - **Q2=A**（許可リストは「ファイル・パターン」の組の単位、各組に理由と原則、一致しない組で失敗）。理由: 走査を広げると `embedding.rs`・`host_pending.rs`・`budget.rs` を許可に載せる必要があり、
    ファイル単位ではその中の新しい `std::fs`・`std::env`・`std::net` などの呼びが素通りする。script 実行の入口である embedding が検査の外になると、原則 2 の 1 段目が中核で効かない
    （優先順位の表「明示的な capability」「再現可能な検証 ＞ 根拠のない安全性の主張」）。一致しない組で失敗させるのは、古い許可を残さず許可リストを小さく保つため（原則 8・9）。
    採らなかった案 B（ファイル単位のまま理由と原則を書き足す）は、許可したファイルの中の新しい ambient な呼びを機械チェックで弾けず、検査が通ることを「許可リスト外に無い」の裏付けとして扱えなくなるため、原則 2 に反しうるとして採らない。
  - **Q3=A**（`std::thread` の `spawn`・`Builder`・`park*`・`sleep` を検出し、adapter executor と同期 wrapper の待機を理由付きで許可する）。理由: thread は原則 2 が挙げる外部効果には入らないので、
    根拠は原則 1（ホストの安定性、負荷の最悪値を制御できる）と原則 3（同時実行数と総資源消費も制御対象）に置く。core がホストの知らない thread を作る・ホストの thread を `sleep`／`park` で塞ぐ経路は
    実行予算と scheduler の外で資源を使うので、新しく入ったら機械で気付けるようにする（優先順位の表「制御可能な最悪時負荷」「再現可能な検証」）。production の該当は 2 ファイルだけで、Q2=A の組の単位なら許可は 2〜3 組で済む。
    採らなかった案 B（含めない）は、原則 2 の読みとしては正しいが原則 1・3 の側の機械チェックが無いままになり、検査が単純になる利点も該当が少ないので小さいため採らない。
    `std::thread::available_parallelism`（`scheduler.rs`）は検出パターンに入らない。
  - **Q4=B**（`UNIX_EPOCH` を検出パターンに残し、`builtin_core.rs`×`UNIX_EPOCH` を理由付きで許可する）。理由: `UNIX_EPOCH` は `SystemTime` の値なので、`std::time::UNIX_EPOCH.elapsed()` と書けば
    `now` も `std::time::SystemTime` の文字列も現れないまま ambient な時刻が読める。パターンから外すと、この経路が許可リスト外のどのファイルでも検査を素通りする。production の該当は
    `builtin_core.rs`（`resolve_now`）の 1 ファイルだけで、費用は理由付きの 1 組であり、Q2=A の組の単位・一致しない組で失敗にそのまま収まる（`src/` の変更 0 行）。許可の理由に
    「capability 経由の値の変換」であることを書けば許可の意味は区別でき、検査が通ることを CAP-AT-27 の裏付けとして扱える範囲は狭まらない（原則 2・9、優先順位の表「明示的な capability ＞ ambient authority
    による利便性」「再現可能な検証 ＞ 根拠のない安全性の主張」、本書 §19 CAP-AT-27）。B でも残る検出漏れは上の「検査の限界」に書いた。
    採らなかった案 A（`UNIX_EPOCH` を検出パターンから外す）は、`UNIX_EPOCH.elapsed()` の経路を検出から外し「許可リスト外に ambient な時刻の読み取りが無い」という裏付けを弱めるため、
    原則 2 に反しうるとして採らない（設計 PR の候補では「反しうる選択肢: なし」としていたが、判断役の見立てで改めた）。許可リストを 1 組小さくできる利点は優先順位の表で劣る。
  - **Q5=A**（修飾無しの `io::stdin`・`io::stdout`・`io::stderr` も照合する）。理由: `src/main.rs:5` の `use std::io::{self, Read, Write};` のあとの 45・56・247 行は完全修飾の照合では検出されず、
    同じ書き方が許可リスト外のファイルに入ると素通りする。標準入出力は原則 2 が capability として明示に渡すと名指ししている外部効果で、§19 CAP-AT-27 も stdio の直接利用 0 を目標にしているので、
    この経路を機械チェックの中に置く（原則 2、優先順位の表「明示的な capability ＞ ambient authority による利便性」「再現可能な検証 ＞ 根拠のない安全性の主張」）。呼びの場所で当たり、
    `capability.rs` の `use std::io::BufRead`・`Write`・`Read` のような trait の取り込みには当たらないので、許可は `main.rs` の組が増えるだけで、修飾無しの `SystemTime::now`・`Instant::now` と同じ形で検査の作りも増えない（原則 8・9）。
    採らなかった案 B（照合は今のままにし、検査の限界に書く）は、許可リスト外の ambient な stdin・stdout の経路を検査から外したまま CAP-AT-27 の裏付けとして扱うことになり、原則 2 に反しうるため採らない。
    案 C（`std::io` の module を取り込む `use` を違反として数える）は、マニフェストには反しないが、`use std::io;` は `io::Error`・`io::Result` や trait のためだけにも書かれ、ambient な呼びが無いファイルまで違反になって
    理由付きの許可が増え、許可リストの意味が薄まる（原則 8・9）ため採らない。

### fix-dangling-final-symlink-write 実装スライス（root 外を指す dangling final symlink への `write_file` / `append_file` の拒否を試験で固定し、文書を試験の範囲に合わせる）

loop:drift #429 の D-124 の扱いを、kamonabe の判断（issue #433 の (a)、2026-11-17）のとおり反映する。D-124 は、[設計書](design.md)「未対応の既知の制約」の
「dangling final symlink を通じた `write_file` / `append_file` は許可範囲外の target を作成し得る」という文が、final entry を open 前に lstat して symlink なら拒否する
今の OS adapter（`src/capability.rs` の `os_secure::open_file`。§8.3 契約 4・5）と食い違うというずれである。文を消す修正（PR #432）は審査で
原則 9 と優先順位の表「再現可能な検証 ＞ 根拠のない安全性の主張」への疑いが出た（dangling final symlink と write / append を組み合わせた試験が無いまま、既知の制約を消すことになる）。

- **判断（kamonabe が選択（issue #433）の (a)）**: 試験を先に足し、その試験が合格する PR の中で文書の文を直す。文書には試験で裏付けられる範囲だけを書く。
  試験の PR がマージされるまで、文書の文は今のまま残す（危険側を多めに書いているだけで、誤った安全の主張にはならない）。採らなかった案は、
  (b) 文は残したまま「コードは拒否するが試験で未固定」と書き直す、(c) D-124 を取り下げる。
- **判断役が選択（PR #472）の Q1=A**（試験は Unix だけ〔`#[cfg(unix)]`〕で走らせ、Windows は範囲外として残す）。理由: Unix の試験は走れば必ず確かめ、合格の意味が環境で変わらない。
  Windows で symlink を作れなかった回を黙って合格にする形（既存の `windows_dir_symlink_and_junction_remove_use_remove_dir`・`windows_file_symlink_remove_uses_remove_file` の
  `if symlink_*(…).is_ok() { … }`）は、何も確かめずに合格になる回が混ざり裏付けにならない（[マニフェスト](manifesto.md) 原則 9、優先順位の表「再現可能な検証 ＞ 根拠のない安全性の主張」）。
  symlink を生成する OS adapter の試験を `#[cfg(unix)]` に置くのは `src/capability.rs` の試験 module の既存の方針で、§8.3 契約 4・5 と §19 CAP-AT-11 が求める policy の網羅は
  DSW-AT-01 が 3 種の `SymlinkPolicy` で満たす。OS の網羅は CAP-AT-11 の残り（Phase 7、AUD-020 は 🟡 のまま）として追跡が残る。`open_file` の final entry の lstat は
  `os_secure`（`#[cfg(any(unix, windows))]`）で Unix と Windows が同じコードだが、これは Windows の試験の代わりにならないので、文書には裏付けとして書かない。
  採らなかった案 B（Windows でも `symlink_file` で走らせ、作成に失敗したら飛ばす）は、飛ばした回が合格と区別できず、Windows も裏付けたという文書の主張だけが残りうるため採らない。
  A が原則 9 に反しないのは、文書を試験で裏付けた範囲だけで書くとき（上の判断 (a)）に限る。そのため実装範囲 3・5 と DSW-AT-04 の文は、裏付けが Unix の試験であり Windows は未検証であることが読める形にする。
- **実装範囲**:
  1. **OS adapter の試験**（Unix）: root 内に、root 外の存在しない path を指す symlink を作り、`OsDirectoryHandle` の `SymlinkPolicy` 3 種
     （`DenyAll`・`FollowWithinRoot`・`OperateOnFinalEntry`）それぞれで、`open_file` を `OpenFileRequest::Upsert { mode: WriteMode::Truncate }`（`write_file` の要求）と
     `Upsert { mode: WriteMode::Append }`（`append_file` の要求）で呼ぶ試験を足す（契約 4 は Write / Create の final symlink を policy によらず拒否すると定める）。
  2. **builtin 経由の試験**（Unix、tree と `--vm` の両方）: CLI の safe profile（`--fs-root` / `--fs-op`）と legacy profile（`TSUMUGI_SANDBOX`）のそれぞれで、
     同じ形の dangling final symlink に `write_file` と `append_file` を行う試験を足す。tree と VM は `dispatch_fs`（`src/builtin_core.rs`）を共有するが、両方を走らせて確かめる。
  3. **文書の書き直し**（上の試験が合格する同じ PR で）: [設計書](design.md)「未対応の既知の制約」の「シンボリックリンクとsandbox制約」と、
     [言語仕様](language-spec.md) の legacy profile の節の dangling final symlink の行を、「final entry を open 前に lstat し、dangling を含む final symlink は拒否する。
     lstat と open の間の差し替え race は防がない（AUD-020）」の趣旨へ書き直す。拒否を試験で確かめたのは Unix だけで、Windows は未検証であることも同じ文に書く
     （OS を限定しない「拒否する」だけの文にしない。Q1=A）。設計書の同じ項目にある check と実 I/O の間の race・存在情報の観測の文は、
     この書き直しの外（D-124 の範囲外）なので変えない。
  4. **コメントを実装に合わせる**: `src/capability.rs` の OS adapter の説明コメント（「final entry の open は `O_NOFOLLOW` を付けて」「`O_NOFOLLOW` と lstat による symlink 検出」
     「lstat→種別判定→`O_NOFOLLOW` open」）と、試験 `deny_all_rejects_final_symlink_open` のコメント（「`O_NOFOLLOW`」「`O_NOFOLLOW` により host error」）を、
     open 前の lstat で検出して拒否するという実装（`os_secure` の module コメント・`open_file` の doc と同じ）に合わせる。コードは変えない。
  5. **脅威モデルの追跡**: `tests/threat_model_traceability.rs` の TM-AT-03 に足した試験を挙げ、`Partial` の理由の文を、今回の試験を反映した文
     （dangling final symlink と write / append は Unix の OS adapter と builtin で確かめた。deterministic fake adapter での試験〔[脅威モデル](threat-model.md) の TM-AT-03 の基準〕と、Windows での試験と、lstat と open の間の差し替え race の試験は無い、など）へ直す。TM-AT-03 は `Partial` のままにする。
- **範囲外**: lstat と open の間の差し替え race（AUD-020 の TOCTOU。CAP-AT-11 の stress gate、Phase 7）、`OpenFileRequest::CreateNew` / `WriteExisting` / `ReadExisting`
  （`write_file` / `append_file` が使うのは `Upsert` だけ）、Windows での試験（判断役が選択（PR #472）の Q1=A。Windows は未検証として文書と TM-AT-03 に残す）、OS adapter・`dispatch_fs` のコードの変更、
  AUD-020 の完了（[ロードマップ](roadmap.md) の AUD-020 は 🟡 のまま）、TM-AT-03 の `Covered` への変更。
- **観測される変化**: 無い（挙動は変えず、試験・コメント・文書だけを足して直す）。
- **受入基準（fix-dangling-final-symlink-write）**:
  - **DSW-AT-01**（OS adapter）: root 外の存在しない path を指す root 内の symlink に対し、3 種の `SymlinkPolicy` × `Upsert`（`Truncate`・`Append`）の 6 組すべてで
    `open_file` が `AdapterError::Host` を返し、root 外の target が作られず（`exists()` が偽）、symlink は symlink のまま残る（`symlink_metadata` で確かめる）。
    確かめ方: `src/capability.rs` の OS adapter の `#[cfg(unix)]` の unit test。
  - **DSW-AT-02**（builtin、safe profile）: `--fs-root data=<root>` と `--fs-op data=write,create`（`Upsert` が事前要求する Write＋Create。§8.4）で、`write_file("@data/<link>", "x")` と
    `append_file("@data/<link>", "x")` が catch 可能な `host` error（未捕捉なら exit 非 0）で止まり、root 外の target が作られない。tree と `--vm` の両方。
    確かめ方: `tests/cli_safe_profile.rs` と同じ形の subprocess test（`#[cfg(unix)]`）。
  - **DSW-AT-03**（builtin、legacy profile）: `TSUMUGI_SANDBOX=<root>` で、`write_file` と `append_file` に symlink の絶対 path を渡すと DSW-AT-02 と同じく止まり、
    root 外の target が作られない。tree と `--vm` の両方。確かめ方: `tests/cli_legacy_profile.rs` と同じ形の subprocess test（`#[cfg(unix)]`）。
  - **DSW-AT-04**（文書の範囲）: 設計書と言語仕様の dangling final symlink の文が実装範囲 3 の趣旨になり、「許可範囲外の target を作成し得る」「targetの場所を認可できない」の
    記述が残らない。書き直した文から、拒否の裏付けが Unix の試験で Windows は未検証であることが読める。TM-AT-03 は `Partial` のまま、理由の文に deterministic fake adapter での試験と、Windows での試験と、
    lstat と open の間の race の試験が無いことが書かれ、DSW-AT-01〜03 の試験が挙がる。
    確かめ方: `cargo test --test threat_model_traceability`（挙げた試験の名前が実在することを検査する）と、レビューでの文書の照合。
- **想定の変更規模**: `src/` の本体はコメントだけで ±10 行程度（コードの変更 0 行）。試験は +120〜220 行程度（OS adapter の unit test、safe・legacy の subprocess test）。
  文書は設計書・言語仕様で ±4 行、`tests/threat_model_traceability.rs` で ±5 行。触る仕組みは OS adapter の final symlink の扱い 1 つ（試験で固定するだけ）、受入基準は 4 項目。
  逸脱一覧の行は足さず消さない（目標の §8.3 契約 4・5 と実装は一致しており、足りなかったのは試験と設計書・言語仕様の記述である）。

### fix-windows-legacy-lexical-colon 実装スライス（Windows の legacy profile の lexical 検査が component 内の `:` を取りこぼさないようにする）

loop:drift #352 の D-57 を直す。目標（§8.2）は、legacy translator（`LegacyFsTranslator::translate` の Component::Normal）でも component 内の ASCII `:`
（Windows ADS / stream 指定）を `PathError::ColonInComponent` で拒否し、host platform path へ変換する前に検証することである。§8.5 は、形式の誤りを
capability の有無より先に catch 可能な `argument` error にする理由を「形式の誤りは script 自身の文字列だけで決まり host の状態に依らない」とする。
実装（`src/capability.rs` の `legacy_lexical_check`）は、script path を CWD 基準で `absolutize_lexical` してから、絶対化後の Normal component に `:` が
あるかを見る。Windows では `absolutize_lexical` の `PathBuf::push` が `<ASCII 1 文字>:` で始まる中間の component（`d/a:b` の `a:b`、`d/a:/x` の `a:`）を
drive prefix と読んで path 全体を置き換えるので、`:` が `Component::Prefix` へ移って検査をすり抜ける（逸脱一覧の該当行。`d/a:b` は `argument` でなく
`sandbox` になる）。置き換え後の path は drive-relative（root を持たない）なので、どの root にも route されず `sandbox` になり、権限は増えていない。
fix-fs-path-syntax-before-grant 小節の「Windows の component 内の `:`」の決定（PR #341 の Q1=A）は、grant 済み経路の Windows の挙動を変えるこの修正を、
spec の追記と platform 差のテストを持たせた別の fix スライスで扱うとした。このスライスがそれである。

**判断役が選択（PR #486）の Q1=A・Q2=A**: 次の 2 点は spec に書かれておらず、legacy profile の言語挙動（どの path が `argument` になるか）に
影響するので、判断の候補として出し、判断役が選んだ。選んだ内容は §14.3 にも書いた。

- **Q1=A（`:` を検査する対象）**: script の文字列そのものの component（`std::path::Path::new(script_path).components()` の Normal）を、
  CWD 基準の絶対化より前に検査し、絶対化後の component 列（CWD の component を含む）は検査しない。理由: §8.5 は形式の誤りを
  「script 自身の文字列だけで決まり host の状態に依らない」ものとし、§8.2 は host platform path へ変換する前の検証を求めている。A だけがこの 2 つを
  そのまま満たし、同じ script・入力から同じ種類の error になる（[マニフェスト](manifesto.md) 原則 5）。Windows の `PathBuf::push` の prefix の読み替えより前に
  見るので D-57 の穴を原因ごと閉じる。形式検査は adapter・OS を呼ばず、通った path は今までどおり root handle の経路で route されるので、
  絶対化後の検査を外しても権限は増えない（原則 2）。Unix で `d/a:b/../x` が `argument` に変わる点は §8.2 の「component 内の `:` を拒否する」に
  近づく方向で、全 OS で同じ結果になる（原則 5）。直す場所は `legacy_lexical_check` 1 か所で、OS を限らない unit test で確かめられる（原則 8・9）。
  採らなかった案: B（絶対化の前と後の両方を検査する）は、同じ script の同じ path の error の種類が host の CWD で変わり続け、§8.5 の理由と原則 5 に
  反しうる（差分の小ささ〔原則 8〕は優先順位の表の「一貫した意味論」より下に置く）。C（`absolutize_lexical` の積み方を直し絶対化後だけを検査する）は、
  `absolutize_lexical` が root 選択にも使う関数で影響が広く、CWD 依存が残り（原則 5・§8.5）、`..` で消える component の `:` を見逃して §8.2 の拒否を
  満たしきらない。
- **Q2=A（Windows の先頭の drive-relative）**: `a:b`・`C:x` のように先頭が drive prefix で、その後に root（`\`）が無い path は、形式の誤り
  （`PathError::Absolute`。公開の error は catch 可能な `argument` の `ファイルパスの形式が不正です`）にする。理由: この形の path の意味は drive ごとの
  current directory という、§14.3 が snapshot しない host の状態で決まるので、legacy の構文として受け付けない方が §8.5 の考え方（形式は文字列だけで
  決まる）に合う。§8.2 は先頭の drive prefix を `PathError::Absolute` とし、component 内の `:`（`ColonInComponent`）と別概念としているので、
  variant の使い分けも既存の決定と一貫する。同じ文字列が Unix では `:` の検査で `argument` になるので、公開の error の種類が OS で揃う（原則 5、
  優先順位の表「一貫した意味論」）。drive-relative の path は今も絶対化後に root を持たず、どの root にも route されず必ず `sandbox` なので、使える path は
  減らず権限も増えない（原則 2）。失敗は catch 可能な構造化された error のままである（原則 6）。採らなかった案: B（今のまま Windows は `sandbox`、
  Unix は `argument` とし platform 差として固定する）は、同じ script・同じ文字列の error の種類が OS で分かれる状態をテストで固定することになり、
  原則 5 に反しうる。範囲が狭いこと（原則 8）だけでは選ばない。

- **実装範囲**:
  1. `src/capability.rs` の `legacy_lexical_check`: 空・NUL の検査の後、絶対化の前に、script の文字列の component を検査する。Normal component が `:` を
     含めば `PathError::ColonInComponent`（Q1=A）。Windows で先頭の `Component::Prefix` の直後が `Component::RootDir` でなければ `PathError::Absolute`（Q2=A。
     `Prefix` の種類は `Disk` に限らず、root を伴わない prefix を拒否する）。絶対化後の component 列の `:` 検査は外す（Q1=A）。
     `translate` は今のとおりこの関数を使うので、grant の有無の両方の経路（`translate` と `fs_syntax_before_grant`）に同じ検査が効く。
     tree と VM は `dispatch_fs`（`src/builtin_core.rs`）を共有しているので両方に効く。
  2. `absolutize_lexical`（`src/capability.rs`）は変えない（1 の検査を通った path では、中間の component が prefix と読まれることは無い）。
  3. 既存の `legacy_translate_rejects_colon_component_ads` と FPS-AT-03 の試験（`src/eval.rs` の `fps_at_03_tree_legacy_mark_without_grant`、
     `src/vm.rs` の `fps_at_03_vm_legacy_mark_without_grant`）に、中間の `<ASCII 1 文字>:` の component（`d/a:b`）の確認を足し、
     「`a:b` の穴は別 slice の範囲」のコメントを外す。
- **範囲外**: safe profile と埋め込み host の `FilesystemTarget::parse`（§8.2 のとおり既に `:` と drive prefix を拒否する）、
  CLI の root の設定値（`TSUMUGI_SANDBOX`・`--fs-root` の host path。`src/cli_capability.rs` の `absolutize_lexical`。script の文字列ではない）、
  Windows の UNC・verbatim（`\\server\share`・`\\?\C:\`）の prefix の扱い（root を伴うので今のまま）、legacy の root 選択と symlink の扱い、
  link 層の import specifier（§10、legacy の translator を通らない）。
- **観測される変化**（legacy profile の script の filesystem builtin。grant の有無を問わない。tree と VM で同じ）:
  - Windows: 中間に `<ASCII 1 文字>:` の component を持つ path（`d/a:b`・`d/a:/x`・`C:\root\a:b`）が、`sandbox` でなく catch 可能な `argument` error になる。
    先頭の drive-relative（`a:b`・`C:x`）も `sandbox` でなく `argument` になる（Q2=A）。
  - すべての OS: `..` で打ち消される component の `:`（`d/a:b/../x`）も、script の文字列に `:` 入りの component があるので `argument` になる（今は Unix で通る。Q1=A）。
  - Unix: CWD の component に `:` があっても、`:` を含まない相対 path は `argument` にならない（今は CWD の `:` で相対 path がすべて `argument` になる。Q1=A）。
- **受入基準（fix-windows-legacy-lexical-colon）**:
  - **WLC-AT-01**（中間の component、全 OS）: `legacy_lexical_check` と root の無い `LegacyFsTranslator::translate` が、`d/a:b`・`d/a:/x`・`d/a:b/../x`・
    絶対 path の中間に `a:b` を持つ path（Unix は `/base/a:b/x`、Windows は `C:\base\a:b\x`）・`d/foo.txt:stream` のすべてで `PathError::ColonInComponent` を返す。
    確かめ方: `src/capability.rs` の `#[cfg(test)]` の unit test（`#[cfg]` で OS を限らない。CI の windows-latest でも走る）。
  - **WLC-AT-02**（先頭の drive-relative、platform 差）: `a:b` が Unix では `PathError::ColonInComponent`、Windows では `PathError::Absolute` を返し、
    どちらも `Err` になる。Windows の `C:x` も `PathError::Absolute`、`C:\x`（root を伴う絶対 path）は `Ok` になる。
    確かめ方: `src/capability.rs` の unit test（共通の `Err` の確認と、`#[cfg(unix)]`・`#[cfg(windows)]` で分けた variant の確認）。
  - **WLC-AT-03**（builtin、tree と VM）: legacy の印を付けて filesystem を grant しない set で `read_file("d/a:b")` が `argument` になり（FPS-AT-03 の試験に足す）、
    `TSUMUGI_SANDBOX=<root>` で filesystem を grant したとき `read_file("<root>/a:b")`（`<root>` は絶対 path）と `read_file("d/a:b")` が catch 可能な `argument` error
    （`ファイルパスの形式が不正です`）になる。tree と `--vm` の両方。確かめ方: `src/eval.rs`・`src/vm.rs` の FPS-AT-03 の試験と、
    `tests/cli_legacy_profile.rs` の subprocess test（`#[cfg]` で OS を限らない）。
  - **WLC-AT-04**（CWD に依らない、Unix）: CWD を名前に `:` を含むディレクトリ（`x:y`）にし、`TSUMUGI_SANDBOX` をそのディレクトリにして、`read_file("f.txt")`（存在する）が
    成功し、`read_file("a:b")` は `argument` になる。tree と `--vm` の両方。確かめ方: `tests/cli_legacy_profile.rs` の `#[cfg(unix)]` の subprocess test
    （Windows はディレクトリ名に `:` を使えないので対象にしない）。
- **想定の変更規模**: 本体（`#[cfg(test)]` を除く `src/`）は `src/capability.rs` の `legacy_lexical_check` だけで +15〜35 行程度（生の component の検査、
  Windows の prefix の検査、絶対化後の検査の削除）。テストは +80〜150 行程度（unit test、FPS-AT-03 への追加、subprocess test）。
  触る仕組みは legacy profile の path の lexical 検査 1 つ、受入基準は 4 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
  done にする実装 PR で、逸脱一覧の「legacy profile の lexical 検査は、Windows では component 内の `:` を一部取りこぼす」の行を削除する。

### fix-list-dir-metadata-grant 実装スライス（`list_dir` で `Metadata` も事前に要求し、adapter の返す不正な entry 名を `host` error にする）

loop:drift #420 の D-105・D-106 と、loop:drift #590 の D-156（D-106 のすり抜け）を直す。目標は 2 つで、どちらも §8.4 の同じ表の行（`list_dir`）と同じ段落にある。

- **事前要求（D-105）**: §8.4 の表と §12 の matrix は、`list_dir` に `Metadata`＋`List` を要求する。実装（`src/builtin_core.rs` の `dispatch_fs` の `"list_dir"`）は
  `fs_route(..., FsOperation::List, ...)` だけを見るので、`List` だけの grant で `list_dir` が通る（逸脱一覧の該当行）。
- **entry 名の検査（D-106・D-156）**: §8.4 は、`DirectoryEntry.name` が空・`.`・`..`・separator を含むなら adapter の契約違反として `HostError` にすると定める。
  実装は adapter の返した `entry.name` をそのまま Str にする（逸脱一覧の該当行）。`DirectoryEntry` の field は pub なので、host が実装した adapter は任意の名前を返せる。
  D-156 の再現: fake の `DirectoryHandle` の `list` が `DirectoryEntry { name: "..", kind: File }` を返すと、`list_dir("@default")` は `[".."]` を返す（`"."`・`""`・`"a/b"`・`"../../etc/passwd"` も同じ）。

2 つを 1 つのスライスにするのは判断役が選択（PR #591、Q1=A）した。事前要求の検査と entry 名を Str にする箇所は `dispatch_fs` の `"list_dir"` の同じ分岐にあり、
tree（`src/builtin.rs`）と VM（`src/vm.rs`）はどちらもこの分岐を通る。

**判断役が選択（PR #640）の Q1=A**: entry 名の検査に落ちたときの `host` error の category は spec に書かれておらず、script から見える error の message
（`host function の実行に失敗しました: list_dir (<category>)`）を決めるので、判断の候補として出し、判断役が選んだ。選んだ内容は §8.4 にも書いた。

- **Q1=A（category）**: 新しい category `invalid_entry_name` にする。理由: adapter の契約違反（§8.4）は OS の I/O 失敗とも非 UTF-8 名とも原因が違い、
  host が message から見分けられるほうがよい（[マニフェスト](manifesto.md) 原則 6・7）。[次期意味論・実装決定](semantic-decisions.md) §17.4（REV-009）は `list_dir` の失敗を原因ごとに
  `directory_read`・`invalid_encoding` に分け、§17.6（REV-021）も `directory_not_empty` を足しており、実装の `fs_list_error`（`src/builtin_core.rs`）も原因ごとに category を写すので、同じ持ち方になる。
  足すのは `host_adapter_failed` に渡す文字列 1 つで、error kind・message id・型・`AdapterError` の variant は増えない（原則 8）。LMG-AT-03 が固有の category を見るので、
  名前の検査で落ちたことを OS の失敗と取り違えずに確かめられる（原則 9）。採らなかった案: B（`filesystem`）は、契約違反の adapter と OS の読み込み失敗が同じ message になり
  原因を見分けられない（原則 7 が A より弱く、REV-009 が原因別に分けた向きとも逆）。C（`invalid_encoding`）は、`..` や `a/b` は encoding の問題ではなく、REV-009 が定めた
  category の意味（非 UTF-8 名）をずらす（原則 7）。

- **実装範囲**:
  1. **事前要求**: `"list_dir"` で、`fs_route` で `List` を route した後、同じ root の operations に `Metadata` が無ければ、adapter call 0 のまま
     catch 可能な `sandbox` error（`filesystem_denied`）を返す。fix-rename-destination-delete の移動先の `Delete` と同じ形で、deny のときは
     `fs_route` が確定した canonical resource label を戻す（`*label = None`）。path の存在は調べない（§8.5 の存在 oracle を作らない）。
     `List` と `Metadata` のどちらが欠けても同じ `sandbox` error なので、検査の順（`List` → `Metadata`）は script から区別できない。
  2. **entry 名の検査**: adapter の返した entry を、返った順に 1 件ずつ、名前の検査 → 件数の検査（今の `check_collection_size`）→ Str にする、の順で処理する。
     名前が空、`.`、`..`、または `/` を含むなら、catch 可能な `host` error（category は `invalid_entry_name`）を返す。部分結果を成功の List にしない
     （REV-009 §17.4 の `directory_read`・`invalid_encoding` と同じ扱い）。整列は今のとおり、検査を通った名前の集合に対して行う。
     separator は §8.2 の定義のとおり `/` だけとし、`\`・`:`・NUL など §8.4 に挙がっていない文字は検査しない（Unix ではファイル名に `\` や `:` を使えるので、
     ここで拒否すると、そのようなファイルがあるディレクトリの `list_dir` が成功しなくなる。§8.4 が求めていない挙動の変更である）。
  3. tree と VM は `dispatch_fs` を共有しているので両方に効く。`DirectoryHandle` の trait・`DirectoryEntry` の型・OS adapter（`OsDirectoryHandle`）は変えない。
     OS adapter は `read_dir` の結果を返し、`std::fs::read_dir` は `.`・`..` を返さず、名前は `/` を含まず空でもないので、OS adapter の経路で検査に落ちることは無い。
  4. 既存のテストのうち `List` だけを grant して `list_dir` を呼ぶもの（`src/vm.rs` の `list_error_set`。`invalid_encoding`・`directory_read` の確認）に `Metadata` を足す。期待値は変えない。
  5. host call の課金は変えない。`list_dir` は今のとおり capability 判定の前に host call として 1 回数え、entry 名の検査に落ちたときの response bytes は 0
     （[実行予算・協調実行仕様](execution-control.md) の fix-fs-builtin-host-call-charge 小節の FHC-AT-03「拒否・error では 0」のとおり）。
- **範囲外**: `DirectoryHandle::list` の `max_entries` の利用と、名前を溜める前に件数・byte の上限で止めること（逸脱一覧の有限の byte 上限 N の行と同じ種類）。
  `list_dir` の結果の名前を別の path 操作へ渡したときの検査（§8.2 の lexical 検査がすでに行う）。`DirectoryEntry.kind` の検査。legacy profile の名前の扱い
  （legacy の root は `Metadata`・`List` をともに grant し OS adapter を使うので、観測される変化は無い）。`list_dir` の監査の triple（determinism-and-audit の逸脱一覧の fs builtin 監査範囲の行）。
- **観測される変化**（tree と VM で同じ）:
  - `List` を grant し `Metadata` を grant しない root で、`list_dir` が adapter を呼ばずに catch 可能な `sandbox` error になる（今は成功する）。
    CLI では `--fs-op d=list` だけのとき `list_dir` が `sandbox` error になり、`--fs-op d=metadata,list` なら今のとおり成功する。legacy profile は変わらない。
  - adapter が空・`.`・`..`・`/` を含む名前を返すと、`list_dir` が catch 可能な `host` error になる（今はその名前を含む List を返す）。CLI の OS adapter では起きない。
- **受入基準（fix-list-dir-metadata-grant）**:
  - **LMG-AT-01**（`Metadata` の事前要求）: `List` だけを grant した root で `list_dir` が catch 可能な `sandbox` error（`ファイルシステム操作が許可されていません`）になり、
    adapter の `list` は呼ばれない（呼び出しを数える adapter で 0 回）。対象のディレクトリが有るときと無いときで同じ error になる。`Metadata` だけを grant した root でも
    同じく `sandbox` error で `list` は 0 回。tree と VM の両方。確かめ方: 埋め込み API（`CapabilitySet` に呼び出しを数える `DirectoryHandle` を grant する）の test。
  - **LMG-AT-02**（両方あれば通る）: `Metadata` と `List` を grant した root で、adapter の `list` が 1 回呼ばれ、返した名前が整列した List になる。CLI の safe profile で
    `--fs-op d=list` だけなら `list_dir` が `sandbox` error、`--fs-op d=metadata,list` なら成功する。既存の `list_dir` のテスト（4 の `Metadata` の追加を除き）が期待値を変えずに通る。
    tree と `--vm` の両方。確かめ方: LMG-AT-01 と同じ adapter の埋め込み API の test と、CLI の subprocess test。
  - **LMG-AT-03**（不正な entry 名）: `Metadata` と `List` を grant し、`list` が正しい名前と一緒に `""`・`"."`・`".."`・`"a/b"`・`"../../etc/passwd"` のどれか 1 つを返す
    adapter で、`list_dir` が catch 可能な `host` error（message に `invalid_entry_name` が載る）になり、成功の List を返さない。`try`/`catch` で捕まえて実行を続けられる。
    そのときの `host_response_bytes` は 0。tree と VM の両方。確かめ方: 名前を返す fake の `DirectoryHandle` の埋め込み API の test（D-156 の再現を逆にしたもの）。
  - **LMG-AT-04**（拒否しすぎない）: `list` が `"a\\b"`・`"a:b"`・`"..."`・`".hidden"`・`"a..b"`・`"日本語"` を返す adapter で、`list_dir` がそれらをすべて含む整列した List を返す
    （§8.4 が挙げる 4 つ以外を拒否しない）。tree と VM の両方。確かめ方: LMG-AT-03 と同じ fake の adapter の test。
  - **LMG-AT-05**（tree と VM の差分テスト、[開発ループ手順書](loop-runbook.md) §6.7・§14.1）: `tests/vm_parity.rs` の capability の流し方に、`List` だけの grant と、
    LMG-AT-03・LMG-AT-04 の名前を返す fake の adapter の組を足し、`list_dir` を呼ぶケースが値・error・出力・budget の各軸で tree と VM で一致する（既知の差分一覧を増やさない）。
    確かめ方: `cargo test --test vm_parity`。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B2（capability dispatcher）と、B4 の host adapter から core へ戻る値。
  TM-004（存在 oracle）: `Metadata` の不足は path を調べず adapter call 0 で同じ `sandbox` error にし、有る・無いで同じ error になることを LMG-AT-01 と既存の CAP-AT-12・CAP-AT-13
  （FS operation matrix の 1 authority 欠落ごとの I/O 前の deny）で確かめる。TM-002（`..`・separator で root を脱出する）・TM-003（契約違反の adapter）: 不正な entry 名を script に
  渡さないことを LMG-AT-03 で確かめる。名前を別の path 操作に渡したときは §8.2 の lexical 検査が `..` と区切りを拒否するので（既存の TM-AT-02・CAP-AT-10）、この検査はその手前の
  defense-in-depth である。TM-017（backend 差）は LMG-AT-05 で gate する。B1・B3・B5・B6 は変えない。
- **想定の変更規模**: 本体（`#[cfg(test)]` を除く `src/`）は `src/builtin_core.rs` の `"list_dir"` の分岐と名前の検査の小さな関数で +15〜35 行程度。テストは +150〜300 行程度
  （呼び出しを数える・名前を返す fake の adapter、tree と VM の埋め込み API の test、CLI の subprocess test、`tests/vm_parity.rs` のケース）。触る仕組みは filesystem builtin の
  `list_dir` の認可と結果の検査 1 つ（tree と VM は `dispatch_fs` を共有するので 1 つと数える）、受入基準は 5 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
  done にする実装 PR で、逸脱一覧の「`list_dir` の事前要求が `List` だけである」と「`list_dir` が adapter の返す `DirectoryEntry.name` を検査しない」の 2 行を削除する。

### fix-print-registry-arity 実装スライス（`print` の registry の arity を可変長にし、CLI の deadline の腕のコメントを事実に合わせる）

issue #732（kamonabe の不具合の報告。仕分け「受け入れ」、https://github.com/kamonabe1927/Tsumugi/issues/732#issuecomment-7578566019 ）を直す。目標は 2 つで、どちらも言語の挙動・公開 API・exit code を変えない。

- **registry の arity（§17・§19 の CAP-AT-20）**: §17 は arity を単一 `BuiltinSpec` registry から導出し、CAP-AT-20 は catalog と generated docs の arity の一致を求め、
  [次期意味論・実装決定](semantic-decisions.md) §13 の contract test は「正しいarity metadata」を検査するとしている。[言語仕様](language-spec.md)「組み込み関数」の表は
  `print(値, ...)` を可変長（引数 0 個の `print()` は空行）と定めるが、registry の `print` は `arity: Exact(0)` で、生成リファレンス `docs/generated/builtins.md` の `print` の行も `0` になっている。
- **CLI の deadline の腕のコメント**: `src/main.rs` の `exit_code_for_outcome` の `EmbeddingOutcome::DeadlineExceeded` の腕のコメントは「CLI は deadline clock を注入しないため通常この経路には到達しない」と書くが、
  CLI の tree 経路は 30 秒の deadline で止まってこの腕に来る（[組み込みAPI仕様](embedding-api.md) の phase1-emb-gate-cli-args-exit 小節の範囲外と「設計時点の事実」がすでに食い違いを記録し、直すならコメントだけとしていた）。

**設計時点の事実**（main `5b53a6e`。小節が前提にする今の実装の挙動ごとに、読んだ場所を書く）

- registry: `src/builtin_registry.rs:335-339` の `print` の entry は `arity: Exact(0)`。`Arity` は `Exact`・`OneOf`・`Variadic { min }` の 3 種（`103-110` 行）で、可変長の既存の entry は `path_join` の `Variadic { min: 0 }`（`420` 行）だけ。
  生成リファレンスは `render_reference`（`564-589` 行）が `Arity::describe`（`521-528` 行。`Variadic { min: 0 }` は `>=0`）で描き、`docs/generated/builtins.md:49` は `` | `print` | 0 | context | ``。
- registry の arity は実行時の個数検査に使われていない: `src/` を `arity`・`accepts`・`PUBLIC_BUILTINS`・`lookup_public` で grep し、`builtin_registry::Arity` の値を読むのは
  `describe`（生成リファレンス）と `#[cfg(test)]` の中（`src/builtin_registry.rs:591` 以降の `arity_is_well_formed`・`arity_accepts_behaves`）だけだった。ほかの `src/` の参照（`compiler.rs`・`vm.rs`・`builtin.rs`・`eval.rs`・`builtin_core.rs`・`host_function.rs`・`verifier.rs`）は
  名前・`BuiltinId`・実行分類（`is_public_builtin`・`is_pure_core_builtin`・`is_context_builtin`・`id_of`・`name_of`・`is_registered`）だけを使う。`src/host_function.rs` の `Arity`（`accepts` を持つ）は host function の別の型である。
  `print` の実行は個数を見ない: parser は `Token::Print` を引数の個数を問わず `Expr::Call` にし（`src/parser.rs:886-899`）、compiler は個数を operand にした `OpCode::Print(arg_count)` を出す（`src/compiler.rs:1287-1297`）。
  tree は全引数を描いて `apply_print` に渡す（`src/builtin.rs:607-613`、poll 経路は `src/eval.rs:3099-3102`）。よって `Exact(0)` を `Variadic { min: 0 }` にしても tree・VM の挙動・fuel・出力は変わらない。
- 言語仕様の表と registry の突き合わせ: `docs/language-spec.md` の「## 組み込み関数」の表（886〜940 行）の関数 54 個と registry の 54 個は名前が一対一に対応する。下の実装範囲 2 の読み方で表の書き方から arity を読むと、
  食い違うのは `print`（表は `>=0`、registry は `0`）の 1 つだけだった（表の行を `` | `name(引数)` | `` の形で拾い、registry は `docs/generated/builtins.md` の行から読んで、設計役が script で全数を比べた。探し方はこの 1 種類で、表以外の節に書かれた個数の記述とは突き合わせていない）。
- `tests/builtin_registry_contract.rs`:
  - `tree_engine_resolves_every_public_builtin`（`60-117` 行）は `print` を飛ばす（`62-66` 行のコメント「print は引数個数を問わず出力するだけで、arity で弾けない」）。今は除外を外しても、`Exact(0)` のままで通る。
    `rejecting_arg_count` が 1 を返して `print(1)` を実行するが、`ExecutionContext::new()` には Stdout の grant が無いので、`print(1)` は `resolve_print`（`src/builtin_core.rs:2211-2229`）で
    `capability` error になり、`expect_err`・kind が `Name` でないこと・文言に「未定義の変数または関数」を含まないこと（`95-113` 行）をすべて満たす（レビュー役が main `5b53a6e` の crate で `print(1)` が `Err kind=Some(Capability)` になることを確かめた。PR #734）。
    除外は、`print` が grant なしで stdout へ書いていた頃（Stdout の authority〔C4〕が入る前）の名残と読める。registry の arity の誤りは除外の理由ではない。
  - `Variadic` の entry は `rejecting_arg_count` が `None` を返し（`21-27` 行）、`name("a", "b")` を `Engine::new()` と `ExecutionContext::new()` で実行して `ErrorKind::Name` でないことだけを見る枝（`68-85` 行。コメントは `path_join` 向け）に入る。
    `ExecutionContext::new()`（`src/engine.rs:310-314`）の評価器は `CapabilitySet::empty()`（`src/eval.rs:746`）なので Stdout の grant が無く、`print("a", "b")` は `resolve_print`（`src/builtin_core.rs:2211-2229`）で
    Output の adapter を呼ばずに `capability` error になる。この枝に `print` を通しても stdout に何も書かれず、`Name` 以外の error で通る。
  - `vm_compiler_accepts_every_public_builtin`（`36-55` 行）は `Exact(n)` で n 個、`Variadic { min }` で min 個の引数で compile する。`print` は変更の前後とも 0 個（`print()`）で、期待は変わらない。
    このテスト名は `tests/threat_model_traceability.rs:243` が参照しているので名前を変えない。
  - `generated_docs_match_registry`（`142-155` 行）と `generated_docs_contain_every_builtin`（`188-199` 行）は registry の描画と生成物の一致を見るので、生成物を再生成すれば変更なしで通る。
  - `src/builtin_registry.rs` の単体テストの `context_builtins_match_expected_set`・`arity_is_well_formed` は名前と分類・形だけを見るので変わらない。`tests/random_input_robustness.rs` の `every_public_builtin_is_in_exactly_one_table`（`996` 行〜）は名前だけを見る。
    `tests/` を `builtins.md`・`spec.arity`・`describe` で grep し、ほかに `print` の arity の値を期待に持つテストは無かった。
- CLI の deadline: tree の file/stdin 経路 `run_source`（`src/main.rs:293-329`）は `LegacyBudgetEnv::budget`（`204-211` 行。`BudgetConfig::standard`、`src/budget.rs:408-414` の 30 秒の deadline）と
  `SystemMonotonicClock` を request に注入し（`386-390` 行）、結果を `exit_code_for_outcome`（`409-442` 行）に渡す。`DeadlineExceeded` の腕（`424-429` 行）は ECA-AT-04 の
  `tests/integration.rs` の `eca_at_04_tree_cli_deadline_exceeded_exits_one`（無限 `while` で 30 秒以上たって stderr `実行 deadline を超過しました`・exit 1）が通る。
  `--vm` の経路 `run_source_vm`（`770-796` 行）は `exit_code_for_outcome` を通らず、`execute_vm_with_path` の run は `LegacyBudgetEnv::vm_budget`（`213-219` 行。`BudgetConfig::for_legacy`、
  `src/budget.rs:447-452` の内部 clock の遠い未来の deadline で、ledger は deadline を確かめない）で `Vm::with_budget` を作る（`src/main.rs:1027-1036`）。link だけは `standard` の budget の `LinkRequest` を使う（`1007-1011` 行）。
  よって `--vm` の run には deadline が無い。直すのは `todo` の `cli-vm-engine-route`（[組み込みAPI仕様](embedding-api.md) の逸脱一覧の CLI の VM 経路の行）である。tree REPL の `DeadlineExceeded` の腕（`658-660` 行）には同じ主張のコメントは無い。
- 逸脱一覧: 本書・言語仕様の逸脱一覧に `print` の arity の行は無い。本スライスの done PR で食い違いが消えるので、行は足さない（足して消す行が無い）。

- **実装範囲**:
  1. `src/builtin_registry.rs` の `print` の entry を `arity: Variadic { min: 0 }` にし、`cargo run --bin gen_builtins_doc` で `docs/generated/builtins.md` を再生成する（変わるのは `print` の行の `0` → `>=0` だけ）。
  2. `tests/builtin_registry_contract.rs` に、言語仕様の表と registry の arity の一致を見るテストを足す。テストは `docs/language-spec.md` を読み、「## 組み込み関数」の節の表の行
     `` | `name(引数)` | 説明 | `` から名前と引数の書き方を拾い、次の読み方で arity にする。
     - 引数が空（`name()`）なら `Exact(0)`。
     - 引数を `,` で分けた要素に、`...` だけの要素か `...` で終わる要素があれば `Variadic`。`min` は、説明の欄に「引数0個」の扱いが書かれていれば 0、無ければ `...` を含まない要素の数。
     - `?` で終わる要素（省略できる引数）が 1 つあれば `OneOf(必須の数, 必須の数 + 1)`。
     - それ以外は `Exact(要素の数)`。この読み方に当てはまらない書き方（省略できる引数が 2 つ以上、`...` と `?` の混在など）は、テストが行を示して失敗する（新しい書き方を黙って読み違えないため）。
     表の名前の集合と `PUBLIC_BUILTINS` の名前の集合が一致し（どちらかにしか無い名前があれば失敗）、全 entry で読んだ arity と registry の arity が等しいことを確かめる。
  3. `tree_engine_resolves_every_public_builtin` の `print` の除外を外す（除外は Stdout の authority が入る前の名残で、今は要らない。上の「設計時点の事実」）。1 の後、`print` は `Variadic` の枝で `print("a", "b")` を実行し、`Name` でない error（Stdout の grant が無いので `capability`）になることを確かめる。
     `Variadic` の枝は registry の実行分類（`spec.execution`）で分ける。`Execution::Context` の可変長（今は `print` だけ）は `expect_err` し、kind が `Name` でないことを確かめる（`Ok` を通さない）。
     `Execution::PureCore` の可変長（今は `path_join` だけ）は今のとおり `Ok` か `Name` でない error を許す。名前（`BuiltinId::Print` など）で分ける特例は置かない。
     その枝のコメントを `path_join` だけを指す書き方から、可変長の builtin（`print`・`path_join`）を指し「`Context` の可変長は error を求め、`PureCore` の可変長は成功を許す」と書く形に直す。
     `PureCore` は副作用が無いという意味ではない（`write_file`・`mkdir` も `PureCore`。`src/builtin_registry.rs:392-394`・`425-427`）ので、コメントは「純粋関数だから成功を許す」とは一般化しない。
     ファイル冒頭の doc comment の「arity を強制できない `path_join` だけは」も同じく直す。
     **決定（Q1=A。判断役が選択（PR #734））**: 名前でなく registry の既存の区分で決まるので、`Context` の可変長 builtin が増えたとき、grant の無い `ExecutionContext::new()` で成功すればこのテストが落ちて気づける
     （黙って `Ok` を通す枝へ入らない）。grant の無い `print` が成功しないことをこの契約テストでも固定する（[マニフェスト](manifesto.md)の原則 2・原則 9、優先順位の表の「明示的な capability」「再現可能な検証」）。
     採らなかった案: B（`spec.id == BuiltinId::Print` のときだけ `expect_err` にする特例）は、今の `continue` と同じく名前で分ける形が残り、`Context` の可変長 builtin が増えたときに `Ok` を通す枝へ黙って入る。
     C（PRA-AT-03 を緩め `print` も `Ok` を許す）は、小節が事実として書いた「`capability` error になる」をこのテストで固定せず、受入基準を実装の都合で弱める
     （Stdout の拒否は `src/embedding.rs` の `c4_print_ungranted_is_runtime_error`・`tests/cli_safe_profile.rs` の `deny_stdout_blocks_print` が別に見ているので、マニフェストには反しない）。
     決定記録: https://github.com/kamonabe1927/Tsumugi/pull/734#issuecomment-7591057740
  4. `src/main.rs` の `exit_code_for_outcome` の `DeadlineExceeded` の腕のコメントを事実に合わせる: tree の CLI は `BudgetConfig::standard` の 30 秒の deadline で止まりこの腕に来ること（ECA-AT-04）、
     `--vm` の CLI はこの関数を通らず、run の budget が `for_legacy` で deadline を持たないこと（`cli-vm-engine-route` で直す）。コメントだけを変え、コードは変えない。
  5. [設計](design.md) の `tests/builtin_registry_contract.rs` の説明（「arity を強制できない `path_join` だけは純粋関数として成功を許容」）を 3 に合わせて直し、2 のテストを説明に足す。
- **範囲外**:
  - VM の CLI の deadline そのもの（`cli-vm-engine-route`）。tree の CLI の deadline の長さ・`LegacyBudgetEnv` の上書きの扱い。
  - registry の arity を実行時の個数検査に使うこと（今の個数検査は builtin ごとの handler にあり、tree と VM で同じ）。`Arity` の型を変えること。
  - 言語仕様の表以外の節（「コンテキスト依存組み込み関数の呼び出し順序」・エラー表など）に書かれた個数の記述との突き合わせ（上の探し方は表の 1 種類だけなので、ほかの節の記述とのずれは残りうる）。
  - 言語仕様の逸脱一覧の `env`・`now` の個数の検査順の行（検査の順の差で、registry の arity の値は表と合っている）。
  - `print` の 2 個以上の引数の連結・空行の挙動（変えない）。
- **観測される変化**: `docs/generated/builtins.md` の `print` の行が `` | `print` | >=0 | context | `` になる。言語の挙動（tree・`--vm` の値・error・出力・fuel・budget・監査）、公開 API の型、CLI の exit code・stderr は変わらない。
  [開発ループ手順書](loop-runbook.md) §14.1 の tree と VM の差分テストへの追加は、言語の挙動・課金・監査を変えないので求めない。
- **受入基準（fix-print-registry-arity）**:
  - **PRA-AT-01**（registry と生成リファレンス）: `PUBLIC_BUILTINS` の `print` の arity が `Arity::Variadic { min: 0 }` で、`docs/generated/builtins.md` の `print` の行が `` | `print` | >=0 | context | `` である。
    `generated_docs_match_registry`・`generated_docs_contain_every_builtin` が通る。確かめ方: `print` の arity を直接比べる assert（2 のテストの中か単体テスト）と、既存の 2 つのテスト。
  - **PRA-AT-02**（言語仕様の表との一致）: 実装範囲 2 のテストが、表の 54 個と registry の 54 個の名前の集合の一致と、全 entry の arity の一致を確かめて通る。main `5b53a6e` の registry に当てると `print` の 1 件で落ちる
    （実装範囲 1 の前に落ちることを実装役が確かめ、PR 本文に書く）。確かめ方: `cargo test --test builtin_registry_contract`。
  - **PRA-AT-03**（除外の見直し）: `tree_engine_resolves_every_public_builtin` が `print` を飛ばさずに通り、`print` は `Name` でない error になる。`Variadic` の枝は `spec.execution` で分かれ、
    `Execution::Context` の可変長は `expect_err`（`Ok` で失敗）して kind が `Name` でないことを確かめ、`Execution::PureCore` の可変長は `Ok` か `Name` でない error を許す（実装範囲 3 の決定。判断役が選択（PR #734））。
    `vm_compiler_accepts_every_public_builtin` は名前・中身を変えずに通る。
    確かめ方: `cargo test --test builtin_registry_contract` と、差分で `print` の `continue` が消えていること、`Variadic` の枝が名前でなく `spec.execution` で分かれていること。
  - **PRA-AT-04**（挙動を変えない）: `src/` の差分が `src/builtin_registry.rs` の `print` の entry の 1 行と `src/main.rs` のコメントだけで、`cargo test` の既存のテスト（`tests/integration.rs` の `print` と ECA-AT-04、
    `tests/vm_parity.rs`、`tests/differential.rs`）が期待値を変えずに通る。`src/main.rs` の `DeadlineExceeded` の腕のコメントが、tree は standard の 30 秒の deadline で来ること・`--vm` は deadline が無く
    この関数を通らないこと（`cli-vm-engine-route`）を書いている。確かめ方: `cargo test`、`git diff --numstat origin/main...HEAD -- src/`、レビュー役のコメントの読み合わせ。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B3（host function registry と、それと衝突を検査する単一 catalog）の metadata だけに触れる。TM-013（core builtin の shadow・arity の迂回）:
  registry の arity は実行時の個数検査に使われず（上の「設計時点の事実」）、host function の名前の衝突検査（`src/host_function.rs:473`・`513` の `is_public_builtin`）は名前だけを見るので、変更で迂回の道は生まれない。
  CAP-AT-20 の metadata 一致を PRA-AT-01・PRA-AT-02 で強める。TM-017（backend 差）: tree と VM の挙動は変わらない（PRA-AT-04）。B1・B2・B4・B5・B6 は変えない（`src/main.rs` はコメントだけ）。
- **想定の変更規模**: 本体（`#[cfg(test)]` を除く `src/`）は `src/builtin_registry.rs` の 1 行と `src/main.rs` のコメント 2〜4 行。テストは `tests/builtin_registry_contract.rs` に +50〜110 行（表の読み取りと比較）と除外の削除、
  文書は `docs/generated/builtins.md` の 1 行と `docs/design.md` の 1 段落。触る仕組みは builtin registry の arity metadata 1 つ（`src/main.rs` はコメントだけで仕組みに触れない）、受入基準は 4 項目で、
  [開発ループ手順書](loop-runbook.md) §14.1 に収まる。

### fix-env-now-arity-precheck 実装スライス（`env`・`now` の個数の誤りを、tree と VM の両方で引数の評価の前に検査する）

issue #730（kamonabe の不具合の報告。仕分け「判断つきで受け入れ」、判断 Q1=B。https://github.com/kamonabe1927/Tsumugi/issues/730#issuecomment-7608753504 ）を直す。
目標は [言語仕様](language-spec.md)「コンテキスト依存組み込み関数の呼び出し順序」と [次期意味論・実装決定](semantic-decisions.md) §3.7 の context builtin の行で、
この設計 PR で両方の一覧に `env`・`now` を足した（判断 Q1=B の反映。決定記録は言語仕様の同じ節と §3.7 の表の下）。`env`・`now` の個数が誤っているときは、tree・`--vm` とも引数を 1 つも評価せずに `argument` エラーにする。

**設計時点の事実**（main `4672135`。小節が前提にする今の実装の挙動ごとに、読んだ場所を書く）

- 共通の validator: `src/builtin_core.rs:88-120` の `validate_context_builtin_call` は `input`・`args`（0 個）、`exit`（0〜1 個）、`push`・`pop`（個数と第 1 引数が識別子か）、
  `map`・`filter`・`each`（2 個）の腕だけを持ち、ほかの名前は `_ => Ok(())`（`118` 行）で通す。`env`・`now` の腕は無い。
- registry: `src/builtin_registry.rs:320-326` の `now` は `arity: Exact(0)`・`execution: Context`、`403-409` の `env` は `arity: Exact(1)`・`execution: Context`。
  `src/builtin_core.rs:81-86` の `is_context_builtin` は registry の `Context` から `print` を除いたもので、`env`・`now` を含む（`src/builtin_registry.rs:676-688` の単体テスト `context_builtins_match_expected_set` の集合にも `env`・`now` がある）。
- tree の同期経路: `src/builtin.rs:158-175` の `eval_builtin` は、`Invocation` を払い（`169` 行）、validator を呼んでから（`170-175` 行）、`env`・`now` を `builtin_io` へ渡す（`179-180` 行）。
  `builtin_io` の `env` の腕（`681-686` 行）は `check_arity_count(name, args.len(), 1, line)` を引数の評価の前に呼び、`now` の腕（`688-690` 行）も評価する引数を持たずに `check_arity_count(.., 0, ..)` を呼ぶ。
  よって tree は今も「`Invocation` → 個数 → 引数」の順で、validator を通らない別の場所で個数を見ている。
- tree の poll 経路: `src/eval.rs:3005-3016` の `step_target_call` は、`Invocation` を払い、validator を呼び、`name == "env"` のときだけ `check_arity_count(.., 1, ..)` を呼んでから引数の式 frame へ進む。
  `now` は `resolve_call_target`（`src/eval.rs:2650-2651`）が `None` を返して式 frame の対象にならず、同期経路の `eval_builtin` で評価される。
- VM: compiler は builtin 経路で `emit_invocation`（`Charge(Invocation)`）の直後、引数の bytecode より前に、`is_context_builtin` の名前へ `OpCode::ValidateBuiltinCall` を出す
  （`src/compiler.rs:1541-1551` の `compile_shared_builtin_call`。`1438-1448` の `compile_builtin_call` にも同じ出力があるが、そこへ入るのは `has_single_identifier_form`〔`1421-1427` 行、`len`・`pop` だけ〕のときで、`env`・`now` は通らない）。VM は `src/vm.rs:3624-3631` でそれを validator に渡す。
  validator が `env`・`now` を `Ok` で通すので、引数が評価され、`CallBuiltin` の後の `exec_builtin` の `env` の腕（`src/vm.rs:4365-4369`）・`now` の腕（`4405-4407`）が評価済みの引数に `check_arity` を掛けてはじめて `argument` になる。
  `env` の腕のコメント「tree engine と同じ論理位置」（`4367-4368` 行）は個数の検査については事実と違う。
- 既存の pre-check の builtin の形: `input`・`args` は validator で検査したうえで、tree の `builtin_io`（`src/builtin.rs` の `input`・`args` の腕、`615-663` 行のあたり）と VM の `exec_builtin`（`src/vm.rs:4310`・`4485`）にも個数の検査を残している（validator を通らない直接の呼び出し、例えば `src/vm.rs:4941-4975` の単体テストの `exec_builtin("env", ..)`・`exec_builtin("now", ..)` への防御）。
- 実行での確かめ（main `4672135` の debug build。設計役が実行した）: 次の入力で、tree は `argument`・`argument`・`argument`・`capability`、`--vm` は `A`・`argument`・`B`・`argument`・`argument`・`capability` を出した（どちらも exit 0）。
  ```
  try
    now(print("A"))
  catch e
    print(e["type"])
  end
  try
    env(print("B"), 1, 2)
  catch e
    print(e["type"])
  end
  try
    env()
  catch e
    print(e["type"])
  end
  try
    now()
  catch e
    print(e["type"])
  end
  ```
  `env()`（0 個）は引数が無いので両方とも `argument` で、出力の差は出ない（fuel も、どちらも `Invocation` の後すぐ止まるので同じと読める。下の受入基準で固定する）。
- fuel: tree は `Invocation` を払ってから個数で止まる。VM も `Charge(Invocation)` の直後の `ValidateBuiltinCall` で止まるようになるので、個数の誤りのときの fuel は tree と一致する（コードから読んだもので、計測は ENA-AT-02 の vm_parity の Fuel の軸で行う）。
- テスト: `tests/vm_parity.rs` の `KNOWN_DIFFS`（`2723` 行）は空で、`env`・`now` の個数の誤りのケースは無い。`tests/` と `src/` を `env(`・`now(` で grep し、個数の誤った呼び出しを期待に持つテストは次の 2 件で、どちらも期待値は変わらない。
  `tests/engine_api.rs:2839` の `"env(f(1), g(2))\n"`（`tec_at_01_e3_error_paths_match_sync_path`）は、`assert_matches_sync` で tree の poll 経路と同期経路の一致を見るもので、tree は今も引数の評価の前に個数を検査するので両経路の結果は変わらない。
  `src/vm.rs:6413` の `"let xs = [1]\nlet p = now(sort(xs))\n"`（`vsb2a_at_01_marks_only_framed_bulk_calls`）は、compile 時の `bulk_marks` の数だけを見るもので、validator の変更で bytecode の並びは変わらない
  （ほかに `env(1)` は `tests/audit_hostcall.rs:1660` と `tests/vm_parity.rs:4927` の `AUDIT_CTX_DENY_SOURCE` にあるが、個数は正しく型の誤りなので変わらない）。
  `tests/builtin_registry_contract.rs` の `tree_engine_resolves_every_public_builtin` は tree で `now(1)`・`env(1, 1)` を流して `Name` でない error を見るだけで、引数はリテラルなので変更の前後とも `argument` で通る。
  `tests/vm_builtin_call_lowering.rs` を含め、bytecode の並びは変わらない（`ValidateBuiltinCall` は今も `env`・`now` に出ている）。期待値の変わる既存テストは無い。
- 逸脱一覧: 言語仕様の逸脱一覧の `env`・`now` の行（この設計 PR で、本文の変更に合わせ「本文に合うのはツリーウォーク版」に書き直した）と、[次期意味論・実装決定](semantic-decisions.md) の逸脱一覧の §3.7 の行（この PR で足した参照の行）を、本スライスの done PR で消す。

- **実装範囲**:
  1. `src/builtin_core.rs` の `validate_context_builtin_call` に `"env" => check_arity_count(name, arg_count, 1, line)` と `"now" => check_arity_count(name, arg_count, 0, line)` の腕を足す（`input`・`args` と同じ書き方）。
     tree の同期・poll と VM の `ValidateBuiltinCall` は今もこの関数を通るので、これで 3 経路とも引数の評価の前に `argument` になる。
  2. 各 engine の個数の検査（`src/builtin.rs` の `env`・`now` の腕の `check_arity_count`、`src/eval.rs:3014-3016` の `env` の `check_arity_count`、`src/vm.rs` の `env`・`now` の腕の `check_arity`）は、`input`・`args` と同じく防御として残す（消さない）。
     コメントを事実に合わせる: `src/vm.rs` の `env` の腕の「tree engine と同じ論理位置」は、個数は `ValidateBuiltinCall` が引数の評価の前に検査済みで、ここは直接の呼び出しへの防御であると書く。`src/builtin.rs` の `env`・`now` の腕のコメントも同じ向きに直す。
  3. `tests/vm_parity.rs` に `ena/` のケースを足し、`KNOWN_DIFFS` を増やさずに通す（下の ENA-AT-02）。
  4. `src/builtin_core.rs` の `#[cfg(test)]` に、validator が `env` の 0 個・2 個と `now` の 1 個を `argument`（`builtin_arity`）にし、`env` の 1 個と `now` の 0 個を `Ok` にすることを見る単体テストを足す。
  5. 言語仕様の逸脱一覧の `env`・`now` の行と、次期意味論・実装決定の逸脱一覧の §3.7 の行を消す。[設計](design.md) の「context builtinは評価前に共通検証」の項の「validatorの腕はfix-env-now-arity-precheckで入る」を、入ったことに合わせて直す。
- **範囲外**:
  - 個数が正しい `env`・`now` の評価・課金・監査の順（変えない。`env` は引数の評価 → 型 → host call attempt → key の fuel → host call の count → capability の順のまま）。
  - ほかの builtin の検査の順（pure/core builtin の「引数 → registry arity」、`print` の可変長、host function）。context builtin の一覧に、この 2 つ以外を足すこと。
  - registry の arity を実行時の個数検査に使うこと（fix-print-registry-arity の範囲外と同じ）。
  - CLI の fixture（`tests/fixtures/`）へのケースの追加。CLI の tree・`--vm` の byte 比較は、上の「実行での確かめ」と同じ入力を実装役が手で流して PR 本文に書くにとどめる（vm_parity の `Single`・`Context` の 2 つの mode で、同期と poll の経路を両方見るため）。
  - 探し方: 事前検査を持たない context builtin は、registry の `Context`（`print` を除く）と validator の腕を突き合わせて探し、`env`・`now` の 2 つだけだった（`print` は可変長で一覧の外）。ほかの形（host function の arity の順など）はこの突き合わせでは見ていない。
- **観測される変化**: `--vm` 版だけが変わる。`env`・`now` の個数が誤っているとき、`--vm` 版も引数を 1 つも評価せずに `argument` を返す（`try now(print("A")) catch e print(e["type"]) end` は tree・`--vm` とも `argument` だけ）。
  そのときの fuel も tree と同じ（`Invocation` まで）になる。個数が正しい呼び出しの値・error・出力・fuel・監査、公開 API、CLI の exit code は変わらない。ツリーウォーク版の挙動は変わらない。
- **受入基準（fix-env-now-arity-precheck）**:
  - **ENA-AT-01**（共通の validator）: `validate_context_builtin_call` が `env` の 0 個・2 個、`now` の 1 個を `ErrorKind::Argument` にし、`env` の 1 個・`now` の 0 個を `Ok` にする。確かめ方: 実装範囲 4 の単体テスト（`cargo test --lib builtin_core`）。
  - **ENA-AT-02**（tree と VM の一致）: `tests/vm_parity.rs` に `ena/` のケースを足し、`KNOWN_DIFFS` を空のまま値・error・出力・fuel・budget の各軸で一致する。ケースは少なくとも
    `now(print("A"))`・`env(print("A"), 1, 2)`・`env()`（いずれも `try`/`catch` で `e["type"]` を出す）と、個数が正しく引数の副作用がある対照の `env(print("A"))`（`print` の戻り値 `null` で型の誤り。両方とも `A` を出してから error）を、
    `Mode::Single`（tree の同期経路）と `Mode::Context(ContextSetup::Plain)`（tree の poll 経路）の両方で流す。テストは `ena_at_02_env_now_arity_precheck_matches_known_diffs` とし、main `4672135` の `src/` に当てると個数の誤りのケースで差が出て落ちることを実装役が確かめて PR 本文に書く。
    確かめ方: `cargo test --test vm_parity ena_`。
  - **ENA-AT-03**（文書）: 言語仕様の逸脱一覧に `env`・`now` の行が無く、次期意味論・実装決定の逸脱一覧に §3.7 の `env`・`now` の行が無い。`src/vm.rs`・`src/builtin.rs` の `env`・`now` の腕のコメントが、個数は validator が引数の評価の前に検査することを書いている。確かめ方: 差分の読み合わせ。
  - **ENA-AT-04**（ほかを変えない）: `cargo test` の既存のテストが期待値を変えずに通る（`tests/vm_parity.rs` のほかのケース・`tests/builtin_registry_contract.rs`・`tests/context_host_call_charge.rs`・`tests/audit_hostcall.rs`・`tests/differential.rs`）。
    確かめ方: `cargo test` と、既存テストの期待値の行が差分に無いこと。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B2（capability dispatcher）の手前の、builtin 選択の後の個数検査だけに触れる。capability の判定・host call の課金・監査の位置は変えない（個数が誤っていれば今も tree では capability を引かずに止まり、`--vm` もそれにそろう）。
  TM-017（backend 差）: 個数の誤りでの引数の副作用と fuel の差を ENA-AT-02 で消す。TM-001（ambient access）: `env`・`now` は今も capability を引かずに外部へ触れず、変わらない（既存の CAP-AT-05・CAP-AT-06）。B1・B3・B4・B5・B6 は変えない。
- **想定の変更規模**: 本体（`#[cfg(test)]` を除く `src/`）は `src/builtin_core.rs` の 2 行とコメント数行（`src/vm.rs`・`src/builtin.rs`）で 10〜20 行。テストは `src/builtin_core.rs` の単体テスト +15〜30 行と `tests/vm_parity.rs` +40〜80 行、
  文書は逸脱一覧の 2 行の削除と `docs/design.md` の 1 文。触る仕組みは context builtin の共通 validator 1 つ（tree と VM に同じ変更を当てるので 1 つと数える。[開発ループ手順書](loop-runbook.md) §14.1）、受入基準は 4 項目で §14.1 に収まる。
  言語の挙動を変えるので tree と VM を同じスライスに入れ、§6.7 の差分テストへの追加（ENA-AT-02）を含める。

### fix-remove-rejects-plain-dir 実装スライス（`remove` が通常の directory を空でも消さないことを、全 OS の OS adapter でそろえる）

issue #731（kamonabe の報告。仕分け「判断つきで受け入れ」、判断 Q1=A。https://github.com/kamonabe1927/Tsumugi/issues/731 ）を直す。
目標は §8.3 の builtin mapping（`remove` は `FileOrSymlink`）と、この設計 PR で書き足した「`FileOrSymlink` は file と symlink だけを削除し、reparse point でない通常の directory は空でも削除せず `AdapterError::Host`」の文、
[言語仕様](language-spec.md) の組み込み関数表の `remove` の行（この設計 PR で「ファイルまたは空ディレクトリを削除」から「ファイルまたは symlink を削除。ディレクトリは空でも `host` エラー」に直した）である。
判断 Q1=A の反映（決定記録）は §8.3 の builtin mapping の段落に置いた。

**設計時点の事実**（main `db236c4`。小節が前提にする今の実装の挙動ごとに、読んだ場所を書く）

- builtin: `src/builtin_core.rs:2557-2566` の `"remove"` の腕は、`FsOperation::Delete` で `fs_route` を通したあと、adapter の `remove(&target.path, RemoveKind::FileOrSymlink)` を呼び、失敗を `fs_host_error`（`2732-2734` 行。`host_adapter_failed(line, name, "filesystem")`）で `host` error にする。
  `remove` の `RemoveKind` はこの 1 か所で `FileOrSymlink` に固定されている。tree（`src/builtin.rs:325`）も VM（`src/vm.rs:4163`）も `builtin_core::dispatch_fs` を通ってこの腕に来るので、engine の差は無い。
- OS adapter: `src/capability.rs:2144-2180` の `os_secure::remove` の `FileOrSymlink` の腕（`2152-2160` 行）は、`fs::symlink_metadata` の後に `reject_if_unsafe_reparse`（Windows 版 `1886-1900` 行。reparse 属性が立ち `is_symlink()==false` のものだけを拒否）を呼び、`remove_entry_by_kind` へ渡す。
  Unix 版の `remove_entry_by_kind`（`2189-2191` 行）は `fs::remove_file` だけなので、directory は OS の失敗（Linux は `EISDIR`、macOS は `EPERM`）で `host_err("remove failed")` になる。
  Windows 版（`2193-2204` 行）は `FILE_ATTRIBUTE_DIRECTORY` が立てば reparse 属性を見ずに `fs::remove_dir` を呼ぶので、reparse point でない通常の空 directory も消える（コードを読んで確かめた。Windows での実行は確かめていない）。
  `Tree` の腕（`2165-2178` 行）は、final が `is_symlink()` のときだけ `remove_entry_by_kind` を呼ぶ。`EmptyDirectory` の腕（`2161-2164` 行）は `fs::remove_dir` で、`remove_entry_by_kind` を通らない。
- 実行での確かめ（main `db236c4` の debug build、Linux。設計役が実行した）: 空 directory `emptydir` だけを置いた root で、次の入力を tree・`--vm` の safe profile（`--fs-root d=<root> --fs-op d=delete,metadata`、パス `@d/emptydir`）と、
  tree・`--vm` の legacy profile（`--profile legacy` と `TSUMUGI_SANDBOX=<root>`、絶対パス。`TSUMUGI_SANDBOX` だけでは safe profile のままで、絶対パスは `argument` error〔`ファイルパスの形式が不正です`〕になる）の 4 通りで流し、4 通りとも `host`・`host function の実行に失敗しました: remove (filesystem)`・`true` を出し（exit 0）、`emptydir` は残った。
  ```
  try
    print(remove("@d/emptydir"))
  catch e
    print(e["type"])
    print(e["message"])
  end
  print(path_exists("@d/emptydir"))
  ```
- 既存テスト: `src/capability.rs` の `os_adapter` の `create_dir_list_and_remove`（`3377` 行）は file を `FileOrSymlink`、空 directory を `EmptyDirectory` で消すだけで、directory を `FileOrSymlink` に渡すテストは無い。
  Windows だけのテスト `windows_dir_symlink_and_junction_remove_use_remove_dir`（`3693-3718` 行。dir symlink と junction の `FileOrSymlink` での削除の成功を見る）と `windows_file_symlink_remove_uses_remove_file`（`3720-3738` 行）は、
  対象がどれも reparse 属性を持つので、下の実装範囲 1 の検査に当たらず期待値は変わらない（dir symlink・junction は `FILE_ATTRIBUTE_REPARSE_POINT` が立つ。下の範囲外のとおり、この 2 つの扱いは変えない）。
  `tests/` を `remove(` で grep し、script から directory に `remove` を当てて期待を持つテストは無かった（`tests/fixtures/filesystem.tsg:34` の `remove(b)` は file、`tests/audit_hostcall.rs`・`tests/vm_parity.rs`・`tests/fs_builtin_host_call_charge.rs` の `remove` も file か存在しないパス。`tests/audit_hostcall.rs` の `ten_caught` は `mkdir` の後に `remove` を当てるが、`Delete` を許可しない回（未 grant・`Read` だけ）でしか使わず adapter に届かない）。期待値の変わる既存テストは無い。
- CI: `.github/workflows/ci.yml:65` の `test` ジョブは `ubuntu-latest`・`macos-latest`・`windows-latest` で `cargo test` を流すので、下の受入基準の全 OS のテストは Windows でも実行される。
- 逸脱一覧: 本書の逸脱一覧の Windows の `remove` の行と、言語仕様の逸脱一覧の同じ行（どちらもこの設計 PR で足した）を、本スライスの done PR で消す。

- **実装範囲**:
  1. `src/capability.rs` の `os_secure` に、lstat の結果から「reparse point でない通常の directory」を拒否する関数（例: `reject_if_plain_directory(&lmeta)`）を足し、`remove` の `FileOrSymlink` の腕で `reject_if_unsafe_reparse` の後・`remove_entry_by_kind` の前に呼ぶ。
     Windows 版は `FILE_ATTRIBUTE_DIRECTORY` が立ち `FILE_ATTRIBUTE_REPARSE_POINT` が立たないとき、Unix 版は `lmeta.file_type().is_dir()`（lstat なので directory への symlink は当たらない）のときに `host_err`（例: `"remove on directory denied"`）を返す。
     Unix は今も `remove_file` が失敗するので script から見える結果は変わらないが、OS の errno（Linux の `EISDIR`・macOS の `EPERM`）に頼らず同じ検査で落とす。`Tree`・`EmptyDirectory` の腕と `remove_entry_by_kind` は変えない。
  2. `remove_entry_by_kind` と `os_secure::remove` の doc comment を事実に合わせる（`FileOrSymlink` の腕では通常の directory は手前で拒否済みで、Windows の `remove_dir` の分岐に来るのは dir symlink・junction だけ）。
  3. `src/capability.rs` の `os_adapter` の単体テスト（`#[cfg(any(unix, windows))]`）を足す（下の RRD-AT-01）。
  4. script の結合テストと、`tests/vm_parity.rs` の差分テストのケースを足す（下の RRD-AT-02）。
  5. 本書と言語仕様の逸脱一覧の Windows の `remove` の行を消す。
- **範囲外**:
  - junction / mount point と dir symlink の `remove` の扱い（今の `reject_if_unsafe_reparse`・`remove_entry_by_kind` のとおりで変えない。判断 Q1=A の「設計で確かめてほしい点」のとおり、「junction も消せる」を新しい保証として書かない）。
    ただし今の実装は §8.3 契約3 とそろっていない。`reject_if_unsafe_reparse` は `is_symlink()==false` の reparse だけを拒否するので、junction を `is_symlink()==true` と報告する環境では `remove`・`remove_tree` が junction を消しうる（既存テスト `windows_dir_symlink_and_junction_remove_use_remove_dir` もその成功を期待する）。`remove_dir`（`EmptyDirectory`）は reparse の検査をしないので、junction・dir symlink を拒否しない。
    本スライスはこれらの差を直さず、本書の逸脱一覧の削除の経路の junction の行に残し、後続の fix-remove-junction-contract3（`lineage` は本スライス）へ回す（PR #739 の審査の引き継ぎ 2 回分。loop-guard §4.3）。
  - `remove` の失敗に新しい error category（例: directory を指したこと）を足すこと。今の Unix と同じ `host`（category `filesystem`、`fs_host_error`）のまま。
  - `remove_dir`・`remove_tree`・`rename` の挙動、`RemoveKind` の種類、事前要求の権限（`Delete`）、監査の event の形。Windows で通常の空 directory に `remove` を当てた回の host call の結果は成功から失敗に変わるが、event の形は変えない。
  - in-memory など OS adapter 以外の `DirectoryHandle` の実装（埋め込み host の adapter は §8.3 の文に従う責任を持つ。この PR では crate 内の OS adapter だけを直す）。
  - 探し方: `RemoveKind::FileOrSymlink` を `src/`・`tests/` で grep し、渡す場所は builtin の `remove`（`src/builtin_core.rs:2563`）と `os_adapter` のテストだけで、受ける実装は `os_secure::remove` だけだった（ほかの `DirectoryHandle::remove` の実装はどれも `kind` を見ない。`Ok(())` を返すテスト用の stub〔`tests/list_dir_metadata_grant.rs`・`tests/list_dir_sort_fuel.rs`・`tests/rename_destination_delete.rs`〕、`SecureResolutionUnsupported` を返すテスト用の stub〔`src/capability.rs` のテスト・`src/vm.rs` のテスト・`tests/vm_parity.rs`〕、`SecureResolutionUnsupported` を返す非 Unix・非 Windows の `OsDirectoryHandle` の実装〔`src/capability.rs:2340`〕）。
- **観測される変化**: Windows 版だけが変わる。reparse point でない通常の空 directory への `remove` が、`true` から `host` error（`host function の実行に失敗しました: remove (filesystem)`）に変わり、directory は残る。
  Unix（Linux・macOS）の値・error・出力・fuel・監査は変わらない。file・symlink・dir symlink への `remove` は全 OS で変わらない。公開 API と CLI の exit code は変わらない。
- **受入基準（fix-remove-rejects-plain-dir）**:
  - **RRD-AT-01**（OS adapter、全 OS）: `os_adapter` の `#[cfg(any(unix, windows))]` の単体テスト `remove_file_or_symlink_rejects_plain_directory` で、root に作った空 directory を `remove(.., RemoveKind::FileOrSymlink)` に渡すと `Err(AdapterError::Host(_))` になり、directory が残る。
    続けて同じ directory を `RemoveKind::EmptyDirectory` で消せる。確かめ方: `cargo test --lib remove_file_or_symlink_rejects_plain_directory`（CI の 3 OS で流れる。Windows の main で落ちることは CI で確かめられないので、実装役は Windows 版の分岐をコードで示して PR 本文に書く）。
  - **RRD-AT-02**（script、tree と VM、safe と legacy）: CLI を tree・`--vm` の safe profile（`--fs-root`・`--fs-op d=delete,metadata`）と legacy profile（`--profile legacy` と `TSUMUGI_SANDBOX`）の 4 通りで流し、空 directory への `remove` が `try`/`catch` で `host` になり `path_exists` が `true` のまま、
    対照の file への `remove` が `true` を返して `path_exists` が `false` になることを、4 通りで同じ stdout として確かめる。テストは `tests/` の結合テスト（ファイル名は実装役が決める。関数名は `rrd_at_02_` で始める）。
    あわせて [開発ループ手順書](loop-runbook.md) §14.1 の §6.7 の差分テストとして、`tests/vm_parity.rs` に `rrd/` のケース（temp の root に空 directory と file を置き、`OsDirectoryHandle` の safe の root に `Delete`・`Metadata` を grant して、上と同じ `remove`・`path_exists` を流す）を足し、`KNOWN_DIFFS` を空のまま値・error・出力・fuel・budget の各軸で一致させる。テストは `rrd_at_02_remove_plain_dir_matches_known_diffs` とする。
    確かめ方: `cargo test rrd_at_02`（結合テストと vm_parity の両方が名前で当たる）。
  - **RRD-AT-03**（ほかを変えない）: `cargo test` の既存のテストが期待値を変えずに通る（`windows_dir_symlink_and_junction_remove_use_remove_dir`・`windows_file_symlink_remove_uses_remove_file`・`windows_junction_*` を含む Windows の CI と、`tests/fixtures/filesystem.tsg`・`tests/audit_hostcall.rs`・`tests/vm_parity.rs`）。
    確かめ方: CI の 3 OS の `cargo test` と、既存テストの期待値の行が差分に無いこと。
  - **RRD-AT-04**（文書）: 本書と言語仕様の逸脱一覧に Windows の `remove` の行が無い。`os_secure::remove`・`remove_entry_by_kind` の doc comment が、通常の directory は `FileOrSymlink` の腕の手前で拒否することを書いている。確かめ方: 差分の読み合わせ。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B4（host adapter と OS の境界）の、`FileOrSymlink` の削除の対象の種別の検査だけに触れる。B2（capability dispatcher）の事前要求（`Delete`）と root の拘束は変えない。
  TM-003（junction / reparse）: reparse の拒否（`reject_if_unsafe_reparse`）を先に置いたまま、その後に検査を足すだけで、junction・dir symlink の経路は変えない（RRD-AT-03 の既存の Windows のテスト）。
  操作ごとの認可の固定（CAP-AT-13 の考え方。TM-ID に対応する脅威は無い）: `Delete` で `RecursiveDelete`・`EmptyDirectory` の受け持ちへ広がらないことを RRD-AT-01・02 で固定する。B1・B3・B5・B6 は変えない。言語の挙動の OS 差（[マニフェスト](manifesto.md) 原則 5）を RRD-AT-02 で消す。
- **想定の変更規模**: 本体（`#[cfg(test)]` を除く `src/`）は `src/capability.rs` の検査の関数（Unix・Windows の 2 つ）と呼び出し 1 行、doc comment で 20〜40 行。テストは `src/capability.rs` の単体テスト +15〜25 行、結合テスト +60〜100 行、`tests/vm_parity.rs` +30〜60 行、
  文書は逸脱一覧の 2 行の削除。触る仕組みは OS の filesystem adapter の削除の経路 1 つ（tree と VM は共通の `dispatch_fs` を通るので engine には触れない。[開発ループ手順書](loop-runbook.md) §14.1）、受入基準は 4 項目で §14.1 に収まる。
  言語の挙動（Windows の `remove`）を変えるが、変える場所は tree と VM が共有する adapter で、RRD-AT-02 で tree と `--vm` の一致を CLI と §6.7 の差分テスト（`tests/vm_parity.rs`）の両方で見る。

### fix-fs-handle-bind-toctou 実装スライス（Unix の `DenyAll` の OS adapter を、root の directory handle からの相対の操作にする）

loop:drift #755 の D-200（すり抜け）を直す。目標は §8.3 契約1（判定と利用を同じ handle へ bind する）・契約4（`DenyAll` は途中/final symlink を拒否する）・契約5 と、§14.1 の「CLI は root directory handle を execution 作成前に開く」で、目標の章は変えない。
設計の判断 Q1〜Q5 は、判断役が選んだ（下の「決定記録」）。

**設計時点の事実**（main `adc4b70`。「実行」は macOS で同じ commit を build した `tsumugi` の結果）

- `OsDirectoryHandle`（`src/capability.rs:1765`）は `base: PathBuf` を持つだけで、`new`（`1777` 行）は OS を呼ばず失敗しない。`os_secure::resolve`（`1945` 行）は中間 component ごとに path 文字列へ `symlink_metadata` を繰り返し、`open_file`（`2007` 行）は final を lstat してから同じ path 文字列を `OpenOptions::open` へ渡す。
  `metadata`・`list`・`create_dir`・`remove`・`rename` も `resolve` が返す path 文字列を `std::fs` へ渡す。したがって race は読み取りだけでなく全操作にある（D-200 で root の外へ届いたことを確かめたのは `read_file` だけ）。
- safe profile の root は `build_filesystem`（`src/cli_capability.rs:570`）、import root は `build_import_resolver_roots`（`959` 行）が、どちらも `DenyAll` の `OsDirectoryHandle::new` で作る。legacy profile は `815`・`876` 行で `FollowWithinRoot` を使う。tree と VM は同じ `dispatch_filesystem_capability`（`src/builtin_core.rs`）から同じ adapter を呼ぶ。
- production の crate は `unsafe` を使えない（`src/lib.rs:9`・`src/main.rs:2` の `forbid(unsafe_code)`、`tests/no_unsafe_audit.rs`、[組み込みAPI仕様](embedding-api.md) §11 規則6）。同規則は依存 crate の中の `unsafe` を対象外（TM-012、host 責任）とする。`Cargo.toml` の `[dependencies]` は空である。
  std の `std::fs::Dir`（openat の相当）は unstable（`dirfd`、rust-lang/rust#120426）で、手元の stable 1.99.1 でも E0658 になる（実行）。
- `rustix` 1.1.7（crates.io、`rust-version` 1.65、MIT 等の選択）の `fs` feature だけで、`forbid(unsafe_code)` の crate から `openat`・`statat`・`mkdirat`・`unlinkat`・`renameat`・`Dir` を呼べる。`O_NOFOLLOW` の `openat` は symlink を拒否し、fd は `std::fs::File` へ変換できる（macOS で試作を実行。Linux では実行していない）。
  増える crate は Linux・macOS の build で `rustix`・`bitflags`・`errno` と、OS ごとに `libc`（macOS）か `linux-raw-sys`（Linux）である。
- `DenyAll` でも、metadata の final symlink は `follow_final=true` なら追従する。`path_exists`・`is_file`・`is_dir`（`src/builtin_core.rs:3254`）と `file_size`（`3083` 行）は `true` で呼ぶので、safe profile で root 内の file を指す symlink に対し `path_exists`・`is_file` が `true`、`file_size` が target の大きさ、
  root 内の directory を指す symlink に対し `is_dir` が `true` を返す（tree・`--vm` で実行）。root の外を指す symlink と、中間が symlink の path の `path_exists` は `false`。同じ symlink の `read_file` は拒否される（既存テスト `deny_all_rejects_final_symlink_open`、`src/capability.rs:3470`）。契約4 の `DenyAll` の文と違うが、逸脱一覧に行は無い。原因の `os_secure::metadata`（`src/capability.rs:2062`）は policy を見ずに追従し、Unix と Windows で共通なので、コードを読む限り Windows にも同じ差がある（Windows では実行していない）。Q2 で直るのは Unix だけで、残る Windows の差は実装範囲 7 で逸脱一覧に足す。
- 存在しない `PATH` の `--fs-root` でも起動し、`path_exists` は `false` で exit 0 になる（実行）。`src/cli_capability.rs` の `import_root_tests` は、存在しないことがある `/tmp/a`・`/tmp/b` で `build_import_resolver_roots` の成功を期待する。`DenyAll` の `new` で root を開けないときに記録する一時的な変更を入れて `cargo test` を全部流したところ（macOS）、記録されたのはこのテスト群だけだった。
- 読み取り権限の無い（実行権限だけの）中間 directory の下の file は、今は読める（mode 0311 の directory で実行）。macOS の `O_SEARCH` で開けば handle 経由でも同じく読める（試作で実行）。
- root の `PATH` が directory 以外のときと、root 自身への操作の今の結果（safe profile、tree・`--vm` で実行。`os_secure` の各関数は、空の path では `base` の path 文字列をそのまま使う）:
  - `PATH` の final が directory への symlink: `is_dir("@r")` は `true`、`read_file("@r/z")` は読める。`list_dir("@r")` は `host` error（`list` が base を lstat して symlink を拒否する。`src/capability.rs:2104`）。
  - `PATH` が通常 file: `path_exists("@r")`・`is_file("@r")` は `true`、`file_size("@r")` は file の大きさ。`read_file("@r")`・`read_lines("@r")`・`write_file("@r", ..)`・`append_file("@r", ..)` は成功する。`--allow-import-root m=<file>` の `import "@m"` は、その file を module として読む（tree で実行）。
  - `PATH` の final が通常 file への symlink: metadata の 3 つは上と同じ結果になり、読み書きは `host` error。
  - `PATH` が存在しない: `mkdir("@r")` は root の directory を、`write_file("@r", ..)`・`append_file("@r", ..)` は file を作って成功する。
  - root が検索（実行）権限の無い directory（mode 0444・0000）: `path_exists("@r")`・`is_dir("@r")` は `true`、`file_size("@r")` は値を返す。`list_dir("@r")` は、0444 の空の root だけ `[]` で、ほかは `host` error。macOS の `O_SEARCH` はどちらの directory でも `Permission denied` になる（試作で実行）。Linux の `O_PATH` は対象の権限を求めないので開ける見込み（実行していない）。
  - root が mode 0311 の directory: `read_file("@r/z")` は読め、`list_dir("@r")` は `host` error。
  - 削除と改名: 空の root への `remove_dir("@r")` は成功して root が消える（空でなければ `host` error）。`remove("@r")` は、`PATH` が symlink（dangling を含む）・通常 file ならそれを消して成功し、directory なら `host` error。`rename("@r", "@r")` は、`PATH` が通常の directory か通常 file なら何も変えずに成功し（symlink・検索権限の無い directory・不存在では `host` error）、`rename("@r", "@r/q")`・`rename("@r/z", "@r")` は `host` error。
    `remove_tree("@r")` は CLI の safe profile では権限を付けられない。`RecursiveDelete` を付けた埋め込み host では、コードを読む限り root ごと消える（実行していない）。
  - 探し方: safe profile の CLI で、`PATH` の 12 通り（directory の mode 0755・0311・0444・0000 と、そのうち 0755・0444・0000 の空のもの、directory・通常 file・不存在への symlink、通常 file、不存在）と、root 自身とその直下への filesystem builtin の 17 の呼び出し（`remove_tree` 以外の全 builtin）を総当たりで tree・`--vm` に流し、設計後の結果と比べた。全部で tree と VM は一致した。この組にない種類の `PATH`（FIFO・device など）と Linux は確かめていない。
- 探索の権限だけで開いた fd からは列挙できない。その fd からの `openat(".")` を読み取りで開き直すと列挙できる（macOS で試作を実行）。
- 期待値が変わる既存テストは見つからなかった。探し方: `src/`・`tests/` で `unix::fs::symlink(` を grep し、`DenyAll` で final symlink の metadata（`follow_final=true`）を期待するテストが無いことを読んで確かめた。別の作り方の symlink を使うテストは、この探し方では見つからない。

**決定記録**（判断役が選択（PR #871）。候補は https://github.com/kamonabe1927/Tsumugi/pull/871#issuecomment-8155323107 、判断は https://github.com/kamonabe1927/Tsumugi/pull/871#issuecomment-8155406970 。Q5 の候補は https://github.com/kamonabe1927/Tsumugi/pull/871#issuecomment-8155610144 、判断は https://github.com/kamonabe1927/Tsumugi/pull/871#issuecomment-8155653444 ）

- **Q1=A**: handle からの相対の操作は、外部 crate `rustix`（`cfg(unix)` だけ、`fs` feature だけ）で書く。理由: 契約1 が同じ handle への bind を求め、production は `unsafe` を使えないので、safe な API で openat を呼べる依存を足すのが、[マニフェスト](manifesto.md) 原則2 の穴を閉じつつ [組み込みAPI仕様](embedding-api.md) §11 規則6 を保つ道である。
  足す先は言語中核でなく host 境界の adapter で、Unix と `fs` に絞るので原則8 にも沿う。採らなかった案: B（`cap-std`）は `DenyAll` を別に書く必要があり、依存の数も確かめていない（原則8・9）。C（自前の FFI）は規則6 を緩める（原則1・6 に反しうる）。D（std だけで、開いた後に照合する）は照合が path 文字列のままで、契約1 の禁じる形が残る（原則2 に反しうる）。
- **Q2=A**: `DenyAll` の metadata は、`follow_final=true` でも final symlink を拒否する。safe profile（Unix）で root 内を指す symlink への `path_exists`・`is_file`・`is_dir` は `true` から `false` に、`file_size` は値から `host` error に変わる（言語の挙動の変更。tree と VM で同時に変わる）。
  `false` になるのは既存の畳み込み（`fix-fs-metadata-host-error` の範囲）による。理由: 契約4 の文のとおりで、`read_file` の拒否と揃い、同じ entry への答えが操作で食い違わない（原則2・5）。採らなかった案: B（root 内に限って追従を続ける）は契約4 と食い違ったままで、handle の上で link を辿る処理がこのスライスに入る（原則8）。C（symlink 自体の metadata を返す）は、契約4 が `DenyAll` に認めていない扱いを足す。
- **Q3=A**: `OsDirectoryHandle::new` のシグネチャは変えず、中で root を開く。開けなければ失敗を覚え、各操作を `AdapterError::Host` にする。CLI の起動は今と同じく成功する。理由: execution 作成前に開き（§14.1）、開けなければ fail closed で権限は広がらない（原則2・6）。公開 API を変えず、race を閉じることに絞れる（原則8）。
  採らなかった案: B（構築を失敗させ、CLI は起動時の error にする）は公開 API と CLI の起動結果の変更が加わり、別の変更が 1 本に混ざる（原則に反しはしないので、後続で扱える）。C（最初の操作で開く）は §14.1 と食い違う。
- **Q4=A**: このスライスは Unix の `DenyAll` の全操作にし、`FollowWithinRoot`・`OperateOnFinalEntry` と Windows は後続の 2 本に分ける。理由: D-200 で root の外が読めたのは safe profile の経路で、deny-by-default の profile の穴を先に閉じる（原則2）。分ければ各スライスが [開発ループ手順書](loop-runbook.md) §14.1 に収まり、検証で裏付けられる（原則8・9）。
  採らなかった案: B（Unix の全 policy）は絶対 path の link の扱いなど未決の判断が加わる。C（Windows も含めた全部）は 1000 行を超えうるうえ、Windows を手元で確かめられない（原則9）。

- **Q5=A**: `DenyAll` で root 自身（`@r` のように component が空の path）への `remove`（3 つの `RemoveKind`）と `rename`（移動元・移動先）は、どれも `AdapterError::Host` にし、何も変えない。`remove_tree` は中身も消さない。言語の挙動の変更で、変わる結果は「観測される変化」に書く。
  理由: root は host が指定した境界で、その名前は root の外の親 directory の entry なので、それを消す・変えるのは host が付与していない directory への操作になる（原則2）。root の fd だけでは root 自身の名前を扱えず、契約1 を保つには拒否が唯一の形で、制御された失敗になり（原則6）、経路も増えない（原則8）。
  採らなかった案: B（root の親の fd と名前も持つ）は、付与した root の外で削除・改名をし（原則2 に反しうる）、その名前が root の fd と同じものを指す保証も無い（契約1）。C（`remove_tree` だけ中身を消して root を残す）は、結果と実際の効果が食い違う（原則6）。中身を空にしたいときは、中の entry を個別に消せる。

**実装範囲**

1. `Cargo.toml` の `[target.'cfg(unix)'.dependencies]` に `rustix`（1.1 系、`features = ["fs"]`）を足し、`Cargo.lock` を更新する。Windows の build に依存は増えない。
2. Unix の `OsDirectoryHandle` は、policy が `DenyAll` のとき `new` で root を directory として 1 回だけ開き、fd を持つ。root の path 自体は host の指定なので、その途中・final の symlink は追従して開く（`list_dir("@r")` だけは今と結果が変わる。「観測される変化」）。開き方は、下の中間 component と同じく探索の権限だけで足りるものにする。directory でなければ、開けなかったものとして扱う。`Debug` は host path も fd も出さない。root を開けなかった handle は、どの操作も path 文字列の経路（`os_secure`）へ fallback しない（契約3）。
3. `DenyAll` の全操作（`open_file`・`create_dir`・`metadata`・`list`・`remove` の 3 つの `RemoveKind`・`rename`）を、次の形にする。path 文字列を `std::fs` へ渡さない。
   - 中間 component は、親の fd から `openat`（`O_DIRECTORY`・`O_NOFOLLOW`・`O_CLOEXEC`）で 1 つずつ降りる。探索の権限だけで足りる開き方（Linux は `O_PATH`、macOS は `O_SEARCH`）にし、上の「読み取り権限の無い中間 directory」の結果を変えない。ほかの Unix で同じ指定が無ければ読み取りで開く。
   - `open_file`: 親の fd から `O_NOFOLLOW` を付けて開き、その fd を `OsFileHandle` に渡す。truncate・append・新規作成の指定と作成時の mode は今の `OpenOptions` と同じにする。
   - `create_dir`: 親の fd からの `mkdirat`。作成時の mode は今の `std::fs::create_dir` と同じ（0777 から umask を引く）にする。
   - `metadata`: 親の fd からの `statat`（symlink を追従しない）。`follow_final=true` で symlink なら拒否する（Q2）。空の path は root の fd を見る。
   - `list`: 対象の directory を親の fd から読み取りで開き（`O_DIRECTORY`・`O_NOFOLLOW`。空の path は root の fd からの `.`）、その fd から列挙し、entry の種別も同じ fd からの `statat` で決める。`.` と `..` は除く。列挙中の失敗・非 UTF-8 名の `AdapterError` は今と同じ variant にする。
   - `remove`: `unlinkat`。`FileOrSymlink` は通常の directory を拒否し、symlink は link 自体を消す。`Tree` は、各 directory を親の fd から読み取りで（`O_DIRECTORY`・`O_NOFOLLOW`）開いて降りる走査で消し、symlink は link だけを消す。走査は Rust の再帰でなく明示の stack で書く。空の path は 3 つの `RemoveKind` とも、何も消す前に拒否する（Q5）。
   - `rename`: 移動元と移動先の親の fd による 1 回の `renameat`。src・既存 dst の symlink の拒否、`replace=false` の存在検査、policy ID が違う handle の拒否は今と同じにする。移動元か移動先が空の path なら、`renameat` を呼ばずに拒否する（Q5）。
   - `EINTR` は再試行する。ただし列挙中の `Dir::read` は、エラー後の再呼び出しが終端を返し、途中までの一覧を成功として返すおそれがあるため再試行しない。`list` はこの中断を `AdapterError::DirectoryReadFailed` として返す。列挙中の失敗と非 UTF-8 名について上で定めた場合を除き、失敗はすべて今と同じく、OS の message や path を含まない固定文字列の `AdapterError::Host` にする。
4. `FollowWithinRoot`・`OperateOnFinalEntry` と Windows は、今の `os_secure` の経路のまま残す。
5. `tests/ambient_access_audit.rs` の `PATTERNS` に `rustix` の key を足し、`ALLOWLIST` は adapter を置くファイルだけにする（`std::fs` の照合では `rustix` の直接利用を検出できないため）。
6. `src/capability.rs` の module の冒頭（1736 行〜）と `os_secure`（1838 行〜）のコメントを、経路ごとの事実に直す。直すのは、「TOCTOU は対象外」のほか、lstat による検出を「外部 crate 非依存」（1748 行）とする文、`O_NOFOLLOW` を「libc 非依存では確定できない」ので使わないとする理由（1843 行）、final を open 前に lstat するという説明である。
7. 実装後に事実と合わなくなる文書とテストの記述を、同じ実装 PR で直す。
   - 本書の逸脱一覧に、「Windows の `DenyAll` の metadata（`follow_final=true`。`path_exists`・`is_file`・`is_dir`・`file_size`）は、契約4 に反して root 内を指す final symlink を追従する」の行を足す（対象の節は §8.3、担当は `fix-fs-handle-bind-windows`）。
   - `tests/threat_model_traceability.rs` の TM-AT-03 の `Partial` の理由から「lstat と open の間の差し替え race の試験は無い」を外し、Unix の `DenyAll` は FHB-AT-01・03 で確かめたことと、ほかの policy と Windows の race の試験は無いことを書く。足した試験を一覧に挙げる。fake adapter と Windows の試験が無いので `Partial` のままにする。
   - [設計ドキュメント](design.md) の「シンボリックリンクとsandbox制約」の項（764 行）の、final を open 前に lstat することと、差し替え race を防げないことを、Unix の `DenyAll` とそれ以外（legacy profile・Windows）に分けて書く。
   - 本書の逸脱一覧の CAP-AT-27 の行の「外部 crate（今の `[dependencies]` は空）を通した形」を、production の依存が `rustix` だけで、その直接利用は実装範囲 5 の key が見ることに合わせて直す。
   - [言語仕様](language-spec.md) の 1018・1019 行の race の記述は legacy profile の節なので変えない。
   - 探し方: 依存は git 管理下の全ファイル（`slices.toml` と `Cargo.lock` を除く）を「dependenc・依存 crate・外部 crate・criterion・libc・std のみ」とその表記の揺れで、race は主な spec・`src/`・`tests/` を「race・TOCTOU・差し替え・lstat」で grep した。別の言い方の文は残りうる。
     依存に触れるほかの文のうち、過去のスライス小節・`docs/history/`・`semantic-review/` はその時点の記録なので変えない。`src/capability.rs:1862`（Windows の定数）と `src/embedding.rs` の hash の文は、実装後も正しい。
     `.github/dependabot.yml:12` のコメント「現状は dev-dependencies の criterion のみ」も古くなるが、凍結ファイルなので変えず、実装 PR の本文に書く。

**範囲外**

- Unix の `FollowWithinRoot`・`OperateOnFinalEntry`（legacy profile）の race: `fix-fs-handle-bind-follow-policy`。Windows の race: `fix-fs-handle-bind-windows`。どちらも逸脱一覧の行に残す。
- 存在しない `PATH` を起動時の error にすること（Q3）。逸脱一覧の行に残す。
- directory が、開かれた後に別のプロセスによって root の外へ移された場合。fd は移された directory を指し続けるので、その下への操作は移動先で起きる。script の path で root の外へ出るものではなく、root に書ける別のプロセスの行為による残余リスクとする（TM-003 の「malicious filesystem」と B6 の分担）。root 内の hard link が外の file と同じ実体を指す場合も同じ。
- 種別の検査（`remove` の directory、`rename` の symlink）と操作の間の差し替え。`unlinkat`・`renameat` は final symlink を追従しないので root の外へは届かず、変わりうるのは root 内のどの entry に効くかだけである。
- `path_exists` などが adapter の失敗を `false` に畳むこと（`fix-fs-metadata-host-error`）、`list_dir` の件数の上限（`fix-list-dir-bounded-entries`）、`remove_tree` の予算（`fix-remove-tree-walk-budget`）、junction の削除（`fix-remove-junction-contract3`、Windows だけなので順序の依存は無い）。
- CAP-AT-11 の stress gate（Phase 7）全体と AUD-020 の完了。FHB-AT-03 は D-200 の再現の形だけを確かめる。

**観測される変化**（Unix の `DenyAll` だけ）

- race で root の外へ届かなくなる。
- Q2 の metadata の変化。
- root を handle の構築時に開くので、構築後に作られた root の directory は使えず（操作は `host` error、`path_exists` などは `false`）、構築後に root の path が別の directory に差し替わっても元の directory を使い続ける。
- `PATH` の final が directory への symlink のとき、`list_dir("@r")` が `host` error から成功に変わる。
- `PATH` が通常 file のとき、`path_exists("@r")`・`is_file("@r")` が `true` から `false` に、`file_size("@r")`・`read_file("@r")`・`read_lines("@r")`・`write_file("@r", ..)`・`append_file("@r", ..)` が成功から `host` error に変わる。`--allow-import-root` に通常 file を渡したときの `import "@m"` も、link の解決の失敗に変わる。
  `PATH` の final が通常 file への symlink のときは、このうち `path_exists`・`is_file`・`file_size` が同じく変わる。
- `PATH` が検索権限の無い directory（mode 0444・0000 など）のとき、macOS では root を開けないので、`path_exists("@r")`・`is_dir("@r")` が `true` から `false` に、`file_size("@r")` が値から `host` error に、0444 の空の root の `list_dir("@r")` が `[]` から `host` error に変わる。
  Linux は root を開けるので metadata の結果は変わらない見込みで、この場合だけ OS で結果が分かれる（Linux では実行していない。実装 PR で確かめて書く）。 Linux では、検索権限のない空の root（mode 0444）の metadata は `O_PATH` で開いた fd から取得できるが、`list_dir("@r")` はその fd から `.` を開く際に検索権限が必要なため `host` error になる。一方、検索できる親の直下にある同じ mode の空の子 directory は、親から読み取り用に直接開いて列挙でき、結果は `[]` になる（権限を迂回できない一般ユーザーの場合）。
- `PATH` が存在しないとき、`mkdir("@r")`・`write_file("@r", ..)`・`append_file("@r", ..)` が、root を作って成功していたのが `host` error に変わる。
- root 自身への削除と改名が、すべて何も変えない `host` error になる（Q5）。成功から変わるのは、空の root への `remove_dir("@r")`、`PATH` が symlink・通常 file のときの `remove("@r")`、`rename("@r", "@r")` と、`RecursiveDelete` を付けた埋め込み host の `remove_tree("@r")` である。
- root ごとに fd を 1 つ持つ。
- 公開 API のシグネチャ、`CapabilitySetId`、監査の event の形、fuel・予算の課金は変わらない。

**受入基準（fix-fs-handle-bind-toctou）**（新しいテストは `#[cfg(unix)]`）

- **FHB-AT-01**（決定的な差し替え）: adapter の単体テストで、(a) handle を作った後に root の directory を別名へ移し、元の path に root の外の directory への symlink を置いても、読み書きが元の directory に効き、外の file を読まず変えない。(b) 中間 directory の fd を得た後にその名前を外への symlink に差し替えても、続きの操作が外へ届かない。(c) final を外への symlink に差し替えてから final の open だけを行うと拒否される。(d) 存在しない root で作った handle は、その後で同じ path に directory を作っても、全操作が `AdapterError::Host` のままで、作った directory を変えない（fallback しない）。
  (b)・(c) は解決と利用を分けた内部関数の間で差し替える。確かめ方: `cargo test --lib fhb_at_01`。(a) が main の実装で失敗することを実装 PR に書く。
- **FHB-AT-02**（全操作）: `DenyAll` で、中間が root の外への symlink の path に対する 3 の全操作（`remove` は 3 つの `RemoveKind`、`rename` は移動元・移動先）が `AdapterError::Host` になり、外の file・directory が変わらない。symlink を含まない path（component が 1 つ以上）では全操作が成功する。空の path への `remove`（3 つの `RemoveKind`）と `rename`（移動元・移動先・両方）は `AdapterError::Host` になり、root も中身も残る（`remove_dir` は空の root、`remove_tree` は中身のある root で見る）。root の path の途中が symlink でも使える。実行権限だけの root と、実行権限だけの中間 directory の、それぞれの下の file を読める（Linux・macOS）。`create_dir` が作る directory の mode は `std::fs::create_dir` と同じになる。確かめ方: `cargo test --lib fhb_at_02`。
- **FHB-AT-03**（D-200 の再現）: root の中の名前を、外の file への symlink と中の file とに別 thread から `rename` で差し替え続ける間、CLI の safe profile で `read_file` を繰り返す script を tree・`--vm` で流し、外の中身が 1 回も出ない（1 回ごとの結果は中の中身か `host` error のどちらか）。中間 directory の差し替えでも同じ。差し替えの thread が 1 回以上差し替えたことを待ってから script を始め、読む回数は固定し、時間で成否を決めない。
  続けて、差し替えを止めて中の entry に戻し、同じ path の `read_file` が中の中身を返すことを確かめる（拒否し続けるだけの実装を通さないため）。race の間に中の中身が読めた回数は、thread の順序次第なので条件にしない。直っていればどの確認も決定的に通り、確率的なのは直っていないときに失敗する側だけなので、通常の `cargo test` に入れる。
  確かめ方: `cargo test fhb_at_03`。実装 PR に、main で外の中身が出た回数を書く。
- **FHB-AT-04**（tree と VM の一致）: Q2 の metadata（root 内の file・directory を指す symlink への `path_exists`・`is_file`・`is_dir`・`file_size`）と、「観測される変化」に挙げた root 自身への操作（`PATH` が directory への symlink・通常 file・存在しない、の 3 通り。通常 file の入力には `path_exists`・`is_file`・`file_size`・`read_file`・`write_file` を含める。加えて、Q5 の `remove_dir`・`remove`・`rename`・`remove_tree`）が、tree と `--vm` で同じ結果になる。`tests/vm_parity.rs` に同じ入力の `fhb/` のケースを足し、`KNOWN_DIFFS` を増やさない。`remove_tree` は CLI で権限を付けられないので、`tests/vm_parity.rs` で `RecursiveDelete` を付けて見る。確かめ方: `cargo test fhb_at_04`。
- **FHB-AT-05**（ほかを変えない）: 既存テストが期待値を変えずに CI の 3 OS で通る。`rustix` の経路は設計時に Linux で実行していないので、FHB-AT-01〜04 が CI の Linux の job で通ったことを実装 PR に書く。`tests/ambient_access_audit.rs` が、許可したファイルの外の `rustix` の利用を違反とする。逸脱一覧の行は Unix の `DenyAll` の分だけを消し、残り（Unix のほかの policy、Windows、存在しない `PATH` の起動）を残す。Windows の metadata の行が足され、実装範囲 6・7 に挙げた記述が実装と合っている。確かめ方: `cargo test` と差分の読み合わせ。

**触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B4（host adapter と OS の境界）。TM-003（check/use 間の symlink 差し替え）を FHB-AT-01〜03 で、TM-002（root の脱出）を FHB-AT-02 で、TM-017（backend 差）を FHB-AT-04 で確かめる。TM-012（依存 crate）は面が増える: production の依存が 0 から上に挙げた crate になるので、`fs` feature と Unix に絞り、`Cargo.lock` で固定する。B2 の事前認可は変えない。

**想定の変更規模**: `src/` の production で 350〜600 行（Unix の handle の経路の新設。`Tree` の走査を含む）、テスト 300〜450 行、`Cargo.toml`・`Cargo.lock`。触る仕組みは OS の filesystem adapter 1 つ（tree と VM が共有）、受入基準は 5 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。

### placeholder-rev-019 実装スライス（`now()` の時刻の変換を checked にし、Clock の失敗を `host` error にする）

> 状態の正本は `slices.toml`、現在の逸脱・未実装範囲の正本は冒頭の逸脱一覧である。本小節は設計時点（main `ea120d5`）の記録。

REV-019（`semantic-review/Tsumugi-detailed-review-20260907.md`）のうち、今も残る 3 つを直す。(1) epoch より前の時刻の秒への丸めが 0 の両側で重なる。(2) 時刻から `Int` への変換が checked でなく、端の値で panic する。(3) Clock adapter が失敗を返せない。判断の候補 Q1〜Q3 は、判断役が選択（PR #893）Q1=A・Q2=A・Q3=A で確定した（下の決定記録）。

- **REV-019 の改善案のうち済んでいるもの**:
  - Clock capability の注入: `now()` は grant された `Clock` だけを読む（`src/builtin_core.rs:2550` の `resolve_now`）。未 grant は catch 可能な `capability` error になる（`src/embedding.rs` の `c3_now_ungranted_is_runtime_error`・`c3_now_ungranted_is_catchable`）。
  - monotonic と wall の型の分離: deadline は `MonotonicClock`・`MonotonicInstant`（`src/budget.rs`）、`now()` は `Clock`・`SystemTime`（`src/capability.rs:294`）で、別の型である。
  - 決定的な test 用の時計: `FixedClock`（`src/capability.rs:333`）がある。
- **設計時点の事実**（main `ea120d5`。1 と 2 は、`FixedClock` と自作の `Clock` を渡す一時的なテストを macOS で流して確かめた。テストは commit していない）:
  1. **epoch より前は 0 の方向へ切り捨てる。** `resolve_now` は `duration_since` の `Err` の秒数に負号を付ける（`src/builtin_core.rs:2559-2564`）。レビュー時の「0 に畳む」挙動ではなくなっているが、端数は落ちる。tree と VM は同じ結果である。

     | epoch からの差 | 今の `now()` | `format_time(now(), "%Y-%m-%d %H:%M:%S")` | 切り下げなら |
     |---|---:|---|---:|
     | +1.5 秒 | 1 | （測っていない） | 1 |
     | −1 ナノ秒 | 0 | 1970-01-01 00:00:00 | −1 |
     | −0.5 秒 | 0 | 1970-01-01 00:00:00 | −1 |
     | −1 秒 | −1 | 1969-12-31 23:59:59 | −1 |
     | −1.5 秒 | −1 | 1969-12-31 23:59:59 | −2 |

     −1 秒から +1 秒までの約 2 秒間が、すべて 0 になる。`format_time` の側は、負の秒を `div_euclid`・`rem_euclid` で切り下げて分解する（`src/builtin_core.rs:3559-3565`）。
  2. **端の値で panic する。** 差がちょうど −2^63 秒の `SystemTime` は macOS で作れる。このとき `d.as_secs() as i64` が `i64::MIN` になり、負号で overflow する。debug build では panic し、`Engine::run` は tree・VM とも `InternalFailure` を返した。`Evaluator`・`Vm` を直接使うと panic が呼び出し元へ届いた。release build では wrap して、たまたま正しい −2^63 になる。
  3. **正の側の `u64 as i64` は、macOS では範囲を超えない。** +2^63 秒と −2^63−1 秒は `checked_add`・`checked_sub` が `None` を返し、`SystemTime` にできなかった。`SystemTime` の範囲は OS ごとに違い、std は範囲を約束していない。Linux と Windows では実行していない。細かさも OS ごとに違う。Windows の `SystemTime` は 100 ナノ秒単位で、std は足し引きする `Duration` の 100 ナノ秒未満を捨てる（rust 1.97.0 の `library/std/src/sys/pal/windows/time.rs` の `checked_dur2intervals`）。そのため Windows では、epoch の 1 ナノ秒前を `SystemTime` で作ると epoch と同じ値になる。
  4. **Clock は失敗を返せない。** `Clock::now_utc(&self)` の戻り値は `SystemTime` である（`src/capability.rs:301`。冒頭の逸脱一覧の、同期 adapter の context 引数の行）。時刻を取れない host の adapter は、偽の時刻を返すか panic するしかない。panic すると `Engine::run` は `InternalFailure` で終わり、script は catch できない。`Input::read_line`・`Output::write_all` は、context 引数の無いまま `Result<_, AdapterError>` を返している（C4）。
  5. **tree と VM は `resolve_now` を共有する。** 呼び出しは `src/builtin.rs:701` と `src/vm.rs:4514` の 2 か所で、どちらもその前に課金を、その後に監査の `emit_context_host_call` を呼ぶ。`src/`・`tests/` の `Clock` の実装は `SystemClock`・`FixedClock` と単体テストの `FakeClock`（`src/capability.rs:2598`）の 3 つである。探し方: `resolve_now`・`now_utc` と `impl .*Clock for` の文字列検索（`MonotonicClock` の実装は別の trait なので除いた）。
  6. **監査は、grant された `now()` の `Err` をすでに扱える。** `src/builtin_core.rs:1932` の腕が、decision `Allow`・outcome `HostError`・`effect_status` `None`・`error_code` は error の kind にする。response の値は `Ok(Int)` のときだけ入る。
  7. **`input`・`print` は `AdapterError::Control` も `host` error にする。** `resolve_input`・`resolve_print` は `Err(_)` をまとめて `host_adapter_failed` に写す（`src/builtin_core.rs`）。§4 の「`Control` は catch 可能な error へ変換しない」と食い違うが、逸脱一覧に行が無い。
  8. **`control_stop_to_error` は、`Control` の 1 つの variant だけを catch 可能な error に写す。** `BudgetExceeded`・`DeadlineExceeded`・`Cancelled` は catch できない kind になる。`InternalFailure` のうち `AllocationIdExhausted` は catch 可能な `internal` になり（`src/budget.rs:3215`、`src/error.rs:153` の `is_uncatchable`）、ほかの 2 つは catch できない `InternalControl` になる。`cooperative_yield_in_sync_context_maps_to_internal_control`（`src/budget.rs:3612`）がこの写像を固定している。
  9. **試作で確かめたこと**（commit していない）: 実装範囲 1〜3 を、`Control` の扱いを除いて試した。事実 1 の表の「切り下げなら」の列と、−2^63 秒での `-9223372036854775808` が、tree・VM とも得られた。失敗する Clock は tree・VM とも `host function の実行に失敗しました: now (clock)` の `RuntimeError` になり、adapter が渡した文字列は message に出なかった。既存テストは、試作の上で `cargo test`（debug build、macOS）を全部流し、期待値を変えずに失敗 0 件だった。書き換えたのは `src/capability.rs` の単体テストの `FakeClock` の戻り値だけである。実装範囲 5 の新しい文言と message_id は試していない。
- **実装範囲**:
  1. 時刻から `Int` への変換を、`src/builtin_core.rs` の 1 つの純粋関数にする。入力は「epoch の前か後か」と `Duration` とし、`SystemTime` では作れない値も単体テストできるようにする。`as` と裸の負号を使わず、`i64::try_from`・`checked_sub_unsigned`・`checked_sub` で計算する。
  2. epoch より前は切り下げる（Q1=A）。秒の端数があれば 1 を引く。結果は「その時刻以下の最大の整数の秒」になる。epoch 以後の値は今と同じである。
  3. `Clock::now_utc(&self)` の戻り値を `Result<SystemTime, AdapterError>` にする（Q2=A）。`SystemClock` と `FixedClock` は常に `Ok` を返す。`resolve_now` は、`Control` 以外の `Err` を catch 可能な `host` error（`now (clock)`）へ写し、adapter の文字列を message に入れない。
  4. `AdapterError::Control` は §4 のとおり catch できない terminal にする。`resolve_now` は `ControlStop` を呼び出し側へ返し、tree と VM がそれぞれの `control_stop_to_error` を通す（超えた resource の記録も、その関数が行う）。呼び出し側は、error に写してから `emit_context_host_call` で監査の triple を積み、そのあとで error を返す。Clock を呼んだのに triple が残らない経路を作らないためで、cooperative の経路（`src/eval.rs:5367-5380`）と同じ順である。写像そのものは変えない。
  5. `i64` に収まらない結果は `int_overflow` error にする（Q3=A）。文言は `現在時刻を Int で表現できません`、message_id は `int_overflow.unix_time` とし、`src/stable_error.rs` の表の末尾に新しい tag で足す。既存の tag は変えない。
  6. `Clock` と `resolve_now` の doc comment を、上の挙動に合わせて直す。
- **範囲外**:
  - `now_utc` に `&mut CapabilityCallContext` を渡すこと。ほかの同期 adapter と一緒に扱う（冒頭の逸脱一覧の行に残す）。
  - `input`・`print` が `Control` を `host` error にすること（事実 7）。done PR で逸脱一覧に行を足す。
  - `Control` の `AllocationIdExhausted` が catch 可能な `internal` になること（事実 8）。[実行予算・協調実行仕様](execution-control.md) の budget-reservation-settle の小節も範囲外とし、既存テストが固定している。§4・§6 との差なので、done PR で逸脱一覧に行を足す。
  - Clock adapter の panic。今と同じく `Engine::run` が `InternalFailure` にする。
  - 秒より細かい時刻、時刻の後戻りの検出、監査の envelope の `timestamp`（[決定性・実行時監査仕様](determinism-and-audit.md) の逸脱一覧）。
  - fuel・host call の課金、`LanguageRevision`。epoch 以後の結果は変わらないので、版は上げない。
- **受入基準**（純粋関数の部分を除き、tree と VM の両方で確かめる）:
  - **NCC-AT-01（epoch の前後）**: `FixedClock` で、差が +1.5 秒・0・−100 ナノ秒・−0.5 秒・−1 秒・−1.5 秒のとき、`now()` が 1・0・−1・−1・−1・−2 になる。−1 ナノ秒は、純粋関数の単体テストで −1 になることを確かめる（Windows の `SystemTime` では表せない。事実 3）。
  - **NCC-AT-02（端の値で panic しない）**: 純粋関数が、+(2^63−1) 秒で `i64::MAX`、−2^63 秒で `i64::MIN`、−(2^63−0.5) 秒で `i64::MIN` を返す。`SystemTime` で −2^63 秒を作れる OS では、`now()` も `i64::MIN` を返して実行が完了する。作れない OS では、その部分を飛ばす。
  - **NCC-AT-03（範囲外）**: 純粋関数が、+2^63 秒・−(2^63+0.5) 秒・`Duration::MAX`（前後とも）で `int_overflow` を返し、kind・message・message_id・行番号が実装範囲 5 のとおりである。
  - **NCC-AT-04（Clock の失敗）**: `AdapterError::Host` を返す Clock で、`now()` が `host` error になる。`try` / `catch` で捕まえると `e["type"]` が `host` で、捕まえなければ `RuntimeError` になる。message に adapter の文字列が出ない。監査は decision `Allow`・outcome `HostError`・`error_code` `host` になる。`Control` の `BudgetExceeded`・`DeadlineExceeded`・`Cancelled`（§4 が挙げる 3 つ）を返す Clock では、`try` / `catch` で囲んでも catch の中が実行されず、対応する terminal になる。このときも triple が 1 組残り、decision は `Allow`、outcome は `HostError`、`error_code` は写した error の kind になる。
  - **NCC-AT-05（ほかを変えない）**: 既存テストの期待値を変えない。書き換えてよいのは、trait の形に合わせた `src/capability.rs` の単体テストの `FakeClock` だけである。`tests/vm_parity.rs` の `KNOWN_DIFFS` は 0 件のまま。
  - **既存テストとの両立**: 既存の `now()` のテストが使う時刻は、epoch から 0 秒以上の整数秒の固定時刻か実際の現在時刻で、実装範囲 2 で変わる「epoch より前」に当たらない。探し方: `FixedClock::new` と `now()` の文字列検索。
- **触る trust boundary と脅威**: [脅威モデル](threat-model.md) §6 の B4（host adapter と OS の境界）。TM-015（runtime の bug や panic が host に届く）を NCC-AT-02、TM-010（host の message からの漏えい）と TM-016（`Control` を script が捕まえて続ける）を NCC-AT-04、TM-017（backend 差）を各基準の両 backend の実行で確かめる。TM-001（ambient access）は変わらない（既存の CAP-AT-06）。
- **想定の変更規模**: `src/` の production で 50〜120 行、テスト 150〜250 行。触る仕組みは `now()` の解決 1 つ（tree と VM が共有）、受入基準は 5 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
- **互換性**: `Clock` を自分で実装している host は、`now_utc` の戻り値を `Ok(..)` で包む変更が要る。`FixedClock`・`SystemClock` を使うだけの host は変更が要らない。epoch より前の、端数のある時刻を渡す host では、`now()` が 1 小さくなる。
- **done PR で行う更新**: 冒頭の逸脱一覧から、`now()` の変換の行を消す。同期 adapter の context 引数の行の `Clock` の記述を、「`Result<SystemTime, AdapterError>` を返すが context 引数を取らない」に直す。`input`・`print` の `Control` の行（対象の節は §4・§7）と、`AllocationIdExhausted` が catch 可能な `internal` になる行（対象の節は §4・§6）を足す。どちらも直すスライスはまだ無い。[言語仕様](language-spec.md) の `now()` の行に切り下げと 2 つの error を足す。ロードマップの REV-019 の行を更新する。
- **決定記録（判断役が選択（PR #893）。Q1=A・Q2=A・Q3=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/893#issuecomment-8252983219 、決定 https://github.com/kamonabe1927/Tsumugi/pull/893#issuecomment-8253022512 。目標は §6 と [次期意味論・実装決定](semantic-decisions.md) §3.4 の表に書いた。
  - **Q1 = A**（epoch より前は切り下げる）: どの整数の秒も同じ 1 秒の幅を表し、負の秒を切り下げて分解する `format_time` と向きがそろう（原則 5）。値が変わるのは、epoch より前で端数のある時刻だけである。採らなかった案:
    - B（今のまま 0 の方向へ切り捨てる）: 0 の両側が重なる丸めを正として残し、REV-019 が直らない。
    - C（epoch より前はすべて error）: 1970 年より前を正しく渡す host まで失敗にする。spec に根拠が無い。
  - **Q2 = A**（`now_utc` の戻り値を `Result<SystemTime, AdapterError>` にし、context 引数はまだ足さない）: host の時計の失敗を、制御できる結果として返せる（原則 6、§4・§6）。`Input`・`Output` と同じ形である。公開 trait の破壊的変更だが、マニフェストは alpha 段階の完全な後方互換を目標にしていない。`Control` は terminal にし、`input`・`print` の今の写し方（事実 7）にはそろえない。採らなかった案:
    - B（context 引数を足す変更まで待つ）: 原則 6 に反しうる。そのスライスはまだ無く、偽の時刻か panic しかない状態が期限なく残る。
    - C（失敗を返せる別のメソッドを足す）: 同じ役目のメソッドが 2 つになり、§6 の trait から離れる（原則 8）。失敗を返せない Clock も残る。
  - **Q3 = A**（`Int` に収まらない秒は `int_overflow`）: `file_size` が `u64` を `Int` にできないときと同じ種類の失敗である（[次期意味論・実装決定](semantic-decisions.md) §10.1）。失敗の原因を区別して観測できる（原則 6・7）。採らなかった案 B（`host`）は、Clock の失敗と変換の失敗を、script も監査も区別できない。

## 19. 受入基準

| ID | Phase | 基準 |
|---|---:|---|
| CAP-AT-01 | 2 | emptyでenv/clock/stdin/stdout/FS 7操作/exit/resolver/host functionを各1回試しadapter/callback/OS call 0。script操作はcatch可能capability error、link/control-planeはterminal Denied |
| CAP-AT-02 | 2 | grantした1操作だけ成功し隣接操作deny |
| CAP-AT-03 | 2 | clone ID/権限一致、変更/revoke APIなし、start後snapshot不変 |
| CAP-AT-04 | 2/3 | cancel後、新setで別実行可。Phase 3で旧実行だけCancelled |
| CAP-AT-05 | 2 | env snapshot後process env変更が不変、missing=null。capability不足はenvironment adapter call 0のcatch可能capability errorで、未捕捉時RuntimeError |
| CAP-AT-06 | 2 | fixed clockで同結果。Clockなしはtrait call 0のcatch可能capability errorで、未捕捉時RuntimeError |
| CAP-AT-07 | 3 | input N-1/N成功、N+1は蓄積前BudgetExceeded。改行なし同じ |
| CAP-AT-08 | 3 | output N-1/N成功、N+1はOutput call 0 |
| CAP-AT-09 | 2/3 | EOF / `AdapterError::Host` / authority不足 / `AdapterError::Control`を、順に`null` / catch可能host error / catch可能capability error / terminal control outcomeへ分離する。第4節のcanonical name全件をexact matchし、link前failureはterminal channelへ分離 |
| CAP-AT-10 | 2 | path absolute/dot/dotdot/NUL/empty/backslash/drive/UNC/prefix衝突を拒否 |
| CAP-AT-11 | 2/7 | symlink途中/final/dangling/renameを全policyで検証しroot外変更0。raceをstress gate化 |
| CAP-AT-12 | 2 | 許可外存在/不存在はadapter call 0、同denial。root内だけnot-found可 |
| CAP-AT-13 | 2 | FS operation matrix全組合せで1 authority欠落ごとI/O前に内部Denialを生成。script operationはcatch可能sandbox error、未捕捉時RuntimeError |
| CAP-AT-14 | 2 | secure resolution不能adapterはfail closed、文字列fallback 0。script operationはcatch可能host error、未捕捉時RuntimeError |
| CAP-AT-15 | 3 | file read/write N-1/N成功、N+1はallocation/write前BudgetExceeded |
| CAP-AT-16 | 2 | importありresolverなしはresolver call 0のterminal Denied。grant時linkだけ、run 0 |
| CAP-AT-17 | 3 | source N-1/N成功、N+1はchunk蓄積前拒否 |
| CAP-AT-18 | 2 | exit capabilityなしはprocess/OS call 0のcatch可能capability error（未捕捉時RuntimeError）、あり0/255 Exited、-1/256 RuntimeError、process継続 |
| CAP-AT-19 | 2/3 | Phase 2でregistered/granted 4組合せとarity。ungrantedはcallback 0のcatch可能capability error（未捕捉時RuntimeError）。Phase 3でfuel N-1/N/N+1 |
| CAP-AT-20 | 2 | catalog/tree/VM/compiler/generated docsの名前・arity・metadata完全一致、重複build error |
| CAP-AT-21 | 2/3 | callback success/catch可能host error/panicを分離。Phase 3でresult N+1 BudgetExceeded。link前host failureはterminal HostError |
| CAP-AT-22 | 2/6 | Omit/TypeOnly/LengthOnly serializerにfake secret本文0。Phase 6でsink eventも同じ |
| CAP-AT-23 | 2 | safe profileでroot source読込みとprofile builderが明示grantしたstdout以外ambient call 0。`--deny-stdout`時はstdout call 0。`--fs-op`は6トークン対応操作のみmapping一致（RecursiveDelete/ImportはCLI非対象で`remove_tree`は常にdeny）。`--allow-import-root`は`module_resolver`をgrantし（tree・VMともset IDが`module_resolver` groupを含む）、`@NAME/...`のimportをlink層で解決する（unqualifiedは`default`へrouting）。run層はlink層が読んだsourceを展開するので、`@NAME/...`のimportはrunまでend-to-endで実行できる（§10） |
| CAP-AT-24 | 2/6 | legacy互換、empty sandbox/env allowはstderr warning各1。区切り文字と空白だけの`TSUMUGI_SANDBOX`（実質空）はfilesystem grant 0で形式の正しいパスの全filesystem操作がcatch可能sandbox error（形式の誤りは§8.5のとおり`argument`）、stderr warning 1（§14.3）。legacy symlinkは`FollowWithinRoot`、root選択曖昧はprofile構築error（exit 1）。Phase 6でも別eventを追加せずcanonical schemaとfail-closedを維持 |
| CAP-AT-25 | N | 本revisionはN-1を飛ばしsafe既定（N相当）を採るため、golden は「無指定=safe」vs「`--profile legacy`」のprofile選択差2点へ縮退して固定する |
| CAP-AT-26 | 2 | safeで旧環境変数変更がset ID/挙動へ影響0。射程はruntime fs/env/clock/stdin/exit/stdoutのcapability経路に限る。import解決はlink層（Engine resolverによるcapability gate）とrun層（link層が読んだsourceの展開、§10）の2層で動き、どちらも`sandbox.rs`/`TSUMUGI_SANDBOX`に依存しない。本fixtureはimportを含めない |
| CAP-AT-27 | 2 | adapter/CLI以外のprocess env、runtime fs、stdio、process exit、ambient clock直接利用0 |
| CAP-AT-28 | 2 | CapabilitySetId/filesystem encodingのgolden bytes/hash固定 |
| CAP-AT-29 | 2 | 複数mount qualified/default/missing/duplicateのroutingを完全一致検証 |
| CAP-AT-30 | 6 | `ExecutionStarted`、`CapabilityDecision`、host call pair、budget/yield/resume、最後の`Terminal`に欠番・重複がなく、sink failureでfail-closed |

## 20. ロードマップ・監査項目との関係

- **Phase 0:** security boundaryではないこと、OS責任、residual riskは[脅威モデル](threat-model.md)。
- **Phase 1:** `CapabilitySet`は[実行予算・協調実行仕様](execution-control.md)のfinite `ExecutionRequest`へmoveし、terminal outcomeは[組み込みAPI仕様](embedding-api.md)、catch規則は[次期意味論・実装決定](semantic-decisions.md)に従う。
- **Phase 2:** C1〜C10とPhase 2のCAP-ATを完了条件とする。環境変数allow-listや現行sandboxだけでは完了でない。runtime fs builtinはcapability経路だけを通り、core/builtinにruntime fsのambient `std::fs`直呼びが無い。budget env（`TSUMUGI_MAX_*`）はCLI adapter（`main.rs`）だけが読む（[実行予算・協調実行仕様](execution-control.md)第13節）。
- **Phase 3/4:** finite budget/controlとcooperative `Pending`は[実行予算・協調実行仕様](execution-control.md)を正本とし、Phase 2同期traitを置換しない。
- **Phase 6:** event enum、redaction、bounded journal、sink failureは[決定性・実行時監査仕様](determinism-and-audit.md)を正本とし、`FailClosed`以外や別event名を追加しない。
- **AUD-020:** canonicalize/check/useをportable path-handleへ置換し、dangling symlink、TOCTOU、存在oracleをCAP-AT-10〜14で検証。
- **AUD-018:** `args()`はrequest snapshotだけを読み、CLIが複数script引数を渡す。
- **AUD-049:** 単一catalogとCAP-AT-20を完了条件とする。
