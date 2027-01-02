# Tsumugi — 検証・リリース・運用設計

最終更新: 2026-12-07
設計ステータス: **実装仕様確定・部分実装**

本文書の §1〜§19 は **到達目標の確定仕様**であり、現在の実装状態ではない。現在の実装が目標からどう逸脱しているか・どこが未実装かは、
下の **逸脱一覧** が唯一の正本である（[ドキュメント運用ガイド](documentation-guide.md)「逸脱一覧の持ち方」）。表は現在の逸脱と
未実装範囲だけを持ち、解消した行は削除する。実装スライスの進捗の正本は [`slices.toml`](slices.toml)。

逸脱一覧は loop:drift #318 の D-33 で新設した。冒頭の状態行と §1・§2.2 の「実装済み／未実装」の記述を本文に置き続けず、逸脱一覧を
作って事実を確かめた逸脱だけを載せること（Q1=A）は判断役が選択（issue #318）した。理由: spec の実装状態は各 spec の逸脱一覧だけが
持ち、移行中の spec も輪番で事実を確かめたものから寄せる（ドキュメント運用ガイド「逸脱一覧の持ち方」）。threat-model（D-24）・
semantic-decisions（D-20）と同じ形にそろう。状態行と §1 の列挙だけを直す案（B）は、本文に現在の状態を置き続け、正本が目標か現状か
分からない状態が残るので選ばなかった。
載せたのは 2026-11-03 の整合点検の輪番（`.github/workflows/ci.yml`・`Cargo.toml`・`README.md`・`README.ja.md`・`src/main.rs`、
リポジトリに `fuzz/`・`deploy/`・`Dockerfile`・release workflow が無いこと）と、D-33〜D-35 を直すときに確かめた分だけである。
branch protection の required checks（VRO-AT-01）は GitHub の設定なので照合しておらず、§2.2 の表の capability/budget/audit の領域の現状、
§5〜§6 の matrix の中身は他の spec との照合をまだしていない（§6.1 の「grantなし」列と `FsOperation` の数だけは、loop:drift #395 の
D-99・D-100 で capability-model に合わせた）。

目標の章（§1〜§15）から、スライス名・時点・現状の注記（§1.1 の「本文書の追加と同時に」、§2.2 の照合状況、§5.2・§9.2 の「将来の」、
§7.1 の「Slice 4までに」、§10.5 の「現repositoryには」、§11.2 の「Slice 6で」、§15.1・§15.4 の見出しの時点と §15.4 の
「本文書作成時点では実行対象が存在しない」）を外すこと（Q1=A）は判断役が選択（issue #395 の D-104）した。理由: 目標の章は
実装状態を書かず、現状は逸脱一覧だけが持つ（ドキュメント運用ガイド「逸脱一覧の持ち方」「状態の正本は粒度ごとに 1 箇所だけ」）。
実装の順序は §16 が「依存順を次に固定する」として持ち（Slice 4 の `tsumugi --version` の固定出力、Slice 6 の
`scripts/verify-kubernetes-smoke.sh`）、現状は逸脱一覧の `--version`・fuzz・OCI・Kubernetes の行が持つので、外しても失う情報は無い。
§7.1・§11.2 の「SliceN までに」を依存順の規範として残す案（B）は、順序が §16 と二重になり、片方だけ直したときに食い違うので
選ばなかった。§4.1 の `manifest` job の「将来のOCI/Kubernetes manifest」も同じ種類の注記なので、同じ理由で外した。

## 逸脱一覧（目標仕様に対する現在の逸脱と未実装範囲）

| 逸脱内容 | 対象の節(§) | 発生スライス |
|---|---|---|
| CI の coverage は gate になっていない。`ci.yml` の `coverage` job は `cargo llvm-cov --all-features --lcov --output-path lcov.info` で `lcov.info` を作って artifact にするだけで、line coverage 80% 未満でも失敗しない（`--fail-under-lines` が無い）。目標の command（§4.1・§15.2）の `--workspace` も無い。VRO-AT-02 の coverage 80% の分 | §4.1・§15.2・§17 VRO-AT-02 | — |
| `fmt` と `clippy` が別の job になっていない。`ci.yml` は 1 つの `lint` job（「Lint (fmt + clippy)」）で `cargo fmt --check` と `cargo clippy` を続けて走らせる | §4.1 | — |
| docs link・drift を検査する `docs` job と、manifest を検査する `manifest` job（`cargo metadata`・`cargo package`・`actionlint`）が `ci.yml` に無い。VRO-AT-02 の docs drift・manifest validation の分 | §4.2・§4.3・§17 VRO-AT-02 | — |
| `ci.yml` と `frozen-guard.yml` の `uses:` が 40 桁の commit SHA に固定されていない。`ci.yml` は `actions/checkout@v7`・`actions/cache@v6`・`actions/upload-artifact@v7`・`dtolnay/rust-toolchain@stable`・`dtolnay/rust-toolchain@master`・`taiki-e/install-action@cargo-llvm-cov`、`frozen-guard.yml` は `actions/checkout@v7` の mutable な参照だけである | §4.4・§17 VRO-AT-03 | — |
| `lcov.info` の保存期間を 30 日に指定していない。`ci.yml` の `actions/upload-artifact` に `retention-days` が無く、リポジトリの既定の保存期間に従う | §4.5 | — |
| `README.md`・`README.ja.md` に Git tag からの `cargo install`・`$HOME/.cargo/bin` を PATH に足す手順・uninstall の案内が無い | §7.1・§16 Slice 1 | Slice 1 |
| `tsumugi --version` の stdout が目標の `tsumugi <package-version> (language <revision>, commit <12桁SHA>)` でなく、`tsumugi <package-version>` だけである（`src/main.rs` の `CliOutcome::Version` の分岐が `CARGO_PKG_VERSION` だけを出す） | §7.1 | — |
| `FilesystemModuleResolver` の resolve の契約を確かめる unit test（`src/capability.rs` の C6-b の節）は、空 root・重複 mount の 2 件を除き `#[cfg(unix)]` で、Windows の CI では走らない（§4.1.1 の先送り。Phase 7 で解除する） | §4.1.1 | capability-model C6-b |
| secure OS adapter の unit test（`src/capability.rs` の `mod os_adapter`。C5-b）のうち symlink を作るもの（`std::os::unix::fs::symlink` を使う `rename_src_symlink_is_rejected`・`deny_all_rejects_final_symlink_open`・`dangling_final_symlink_upsert_denied_for_all_policies`・`intermediate_symlink_*` の 3 件・`metadata_follow_final_false_sees_symlink_kind`・`remove_final_symlink_does_not_touch_target`。CAP-AT-11・DSW-AT-01、TM-AT-03 の分）は `#[cfg(unix)]` で、Windows の CI では走らない（§4.1.1 の先送り。Windows を範囲外とすることは capability-model の fix-dangling-final-symlink-write の判断 Q1=A〔PR #472〕。Phase 7 で解除する） | §4.1.1 | capability-model C5-b・fix-dangling-final-symlink-write |
| filesystem builtin を `CapabilitySet` の grant 経路で実行する VM の unit test（`src/vm.rs` の `mod fs_capability`。CAP-AT-12/13/14）は module ごと `#[cfg(unix)]` で、Windows の CI では走らない（§4.1.1 の先送り。Phase 7 で解除する）。module の上のコメントは理由を「secure OS adapter は Unix 限定」とするが、`os_secure` は `cfg(any(unix, windows))`（capability-model の fix-dangling-final-symlink-write の判断 Q1=A の記録）で、この理由は今の実装と合わない。module の中で Unix に依存するのは `std::os::unix::fs::symlink` を使う `remove_tree_on_symlink_removes_link_not_target` である。コメントはテストを変えずに今の状態へ直す（挙動は変わらない） | §4.1.1 | capability-model C5-c |
| legacy profile の symlink の CLI test（`tests/cli_legacy_profile.rs` の `legacy_symlink_follow_within_root_intermediate`・`legacy_symlink_escaping_root_is_denied`。CAP-AT-24 の「legacy symlink は `FollowWithinRoot`」の分）は `#[cfg(unix)]` で、Windows の CI では走らない（§4.1.1 の先送り。Phase 7 で解除する） | §4.1.1 | capability-model C9 |
| dangling final symlink への `write_file` / `append_file` の CLI test（`tests/cli_safe_profile.rs` の `dangling_final_symlink_write_and_append_are_denied`〔DSW-AT-02〕と `tests/cli_legacy_profile.rs` の `legacy_dangling_final_symlink_write_and_append_are_denied`〔DSW-AT-03〕、TM-AT-03 の分）は `#[cfg(unix)]` で、Windows の CI では走らない（§4.1.1 の先送り。Windows を範囲外とすることは capability-model の同スライスの判断 Q1=A〔PR #472〕。Phase 7 で解除する） | §4.1.1 | capability-model fix-dangling-final-symlink-write |
| release workflow・release artifact・GitHub Release が無い（リポジトリに release 用の workflow が無い） | §7・§8・§17 VRO-AT-10/11 | — |
| release ビルドでだけ走るテスト（`tests/integration.rs` の `asr_at_03_reviewer_reproduction_script_release`。debug では `cfg_attr(debug_assertions, ignore)`。audit-sink-required の ASR-AT-03 の 800 万回の審査役の再現の script）が CI のどこでも走っていない。`ci.yml` の `test`・`msrv`・`coverage` はどれも debug ビルドで、`--release` の test の実行が無い（fix-asr-at-03-cli-timeout の設計 PR #664 の判断 Q1=A で記録。debug で同じ script・同じ legacy の上書きを使う ASR-AT-03 の 3 つの観測は CI で走る） | §4.1 | audit-sink-required |
| `tests/random_input_robustness.rs` は、§5.4 の「生成器の範囲」が VM パリティのフェーズの終わりのあとに加えるとする fuel・budget の各カウンタ・heap の軸の比較と、監査付き実行（sink を付けた `Engine::run_audited`）と REPL の入力の列を含まない（フェーズが終わり既知の差分一覧が 0 件になるまで入れない範囲） | §5.4 | —（未実装範囲。robustness-seed-b で足す） |
| fuzz target と stress・資源制約・failure injection の test 階層が無い（リポジトリに `fuzz/` が無い）。`ci.yml` に `fuzz-smoke` job も無い | §4.1・§5・§17 VRO-AT-04/05 | — |
| OCI image が無い（`Dockerfile` が無い） | §9・§17 VRO-AT-12 | — |
| Kubernetes の参照用 Job・NetworkPolicy が無い（`deploy/` が無い。§1.1 のとおり image の公開前には作らない） | §10・§11・§17 VRO-AT-13/14 | — |
| 運用 SLO・運用指標が無い | §13・§17 VRO-AT-15 | — |
| Phase の完了 gate の一覧（`docs/phase-gates.toml`）に Phase 2〜4 の行が無い | §19 | —（未実装範囲。Phase 2 は phase-gates-b、Phase 3・4 は phase-gates-b2 で作る） |

## 1. 目的と適用範囲

本文書は、[ロードマップ](roadmap.md) Phase 7「運用保証と検証」、AUD-022「REPL・differential・limit境界・defensive VMテスト」、AUD-045「配布・実行手順とtoolchainの下限」を完了させるため、検証、配布、supply chain、OCI image、参照用Kubernetes Job、rollback、deprecation、runbookの実装契約を定める。

本文書が定めるgate・資材のうち、まだ実装されていないものは冒頭の逸脱一覧が持つ。逸脱一覧に行がある範囲は、現在の保証として扱わない。

本文書では次を決定済みとし、各実装sliceで再選択しない。

- MSRVはRust 1.97とし、`Cargo.toml`へ`rust-version = "1.97"`を宣言する。
- PR CIはrolling stableとMSRV 1.97の両方を検証する。
- Cargo package version、言語仕様revision、Git tag、binary artifact、OCI tagの対応関係を固定する。
- release artifactはLinux / macOS / Windowsのx86_64 / aarch64を対象とする。
- Phase 7のrelease gateにfuzz、stress、資源制約、failure injection、capability、budget、audit、backend conformanceを含める。
- OCI imageはCLI配布形式でありserviceではない。Helm chartは作らない。
- Kubernetes資材はOCI image公開後だけ作成し、参照用のone-shot Jobとdeny-all NetworkPolicyに限定する。
- Kustomize導入はmanifest作成時の別承認事項とし、本文書だけでは作成しない。

### 1.1 本文書で作成しないもの

Kubernetes manifestはOCI imageの公開前に作成せず、Kustomize資材は§10.5の別承認なしに作成しない。Helm chartは作らない。特に、存在しないimageを参照する`deploy/kubernetes/smoke-job.yaml`や`networkpolicy-deny-all.yaml`を先行作成してはならない。

### 1.2 規範語

- **必須**: releaseまたはPhase完了に必要で、省略不可。
- **禁止**: 実装または運用で採用してはならない。
- **任意**: 既定動作を変えず、追加してもrelease互換性を壊さないもの。

## 2. 正本、状態、責務境界

### 2.1 正本の優先順位

| 順位 | 正本 | 本文書との関係 |
|---:|---|---|
| 1 | [Tsumugi Manifesto](manifesto.md) | ホスト安定性、明示的capability、有限budget、決定性、audit、OS隔離の価値基準 |
| 2 | [言語仕様](language-spec.md) | scriptから観測可能な規範意味論と言語revision |
| 3 | [Capability仕様](capability-model.md)、[実行予算・協調実行仕様](execution-control.md)、[決定性・監査仕様](determinism-and-audit.md)、[組み込みAPI仕様](embedding-api.md)、[脅威モデル](threat-model.md) | Phase 1〜6の公開型、不変条件、受入基準 |
| 4 | 本文書 | Phase 7、release、配布、運用のgateと手順 |
| 5 | [ロードマップ](roadmap.md) | PhaseとAUD項目の実装状態 |
| 6 | `README.md`、`.github/workflows/*.yml`、`Cargo.toml` | 利用者向け手順と実装された設定 |

本文書は言語意味論、capability、budget、audit schemaを再定義しない。矛盾時は上位の正本を修正してから本文書を追随させる。

### 2.2 現行と目標の分離

下表は、各領域の「本文書の完了状態」（Phase 7完了時の目標）を表す。現在の構成が目標に対してどこまで未到達かは表に書かず、冒頭の逸脱一覧を正本とする。

以前は表に「現行」列を置いていたが、外した。本文に実装状態を書かず、状態は逸脱一覧の 1 箇所だけが持つ（[ドキュメント運用ガイド](documentation-guide.md)「逸脱一覧の持ち方」「状態の正本は粒度ごとに 1 箇所だけ」）。coverage・fuzz/stress・release（release artifact smoke を含む）・OCI・Kubernetes の現状は逸脱一覧の該当行が持ち、toolchain・Clippy・backend の現状は完了状態と同じなので、外しても失う記述は無い。列を残して決定記録の側を「照合が済むまで残す」と直す案（B）は、本文に状態を置き続け、D-33 で退けた形を別の形で戻すので選ばなかった（PR #326 のレビューの指摘 1 の Q1=A。判断役が選択（PR #326））。

| 領域 | 本文書の完了状態 |
|---|---|
| toolchain | stable + Rust 1.97、`rust-version = "1.97"` |
| Clippy | `--all-targets --all-features -D warnings` |
| test | stable 3 OS + MSRV + release artifact smoke |
| coverage | line coverage 80%以上をgate化 |
| fuzz/stress | PR smoke + weekly + release candidate gate |
| release | 6 platform artifact、SHA-256、SBOM、provenance、署名 |
| OCI | amd64/arm64 image、nonroot、署名・SBOM |
| Kubernetes | image公開後に参照用Jobとdeny-all NetworkPolicy |
| capability/budget/audit | 各正本の受入基準をPhase 7 gateで再検証 |
| backend | 差分0のgateを満たさない限りVM experimentalを維持 |

## 3. バージョンと互換性

### 3.1 二つのversion軸

Tsumugiは次のversionを独立管理する。

1. **Cargo package version**: `Cargo.toml`の`package.version`。実装、CLI、embedding API、配布物全体へSemVerを適用する。
2. **言語仕様revision**: `docs/language-spec.md`のrevision。scriptから観測可能な意味論の規範版でありSemVerではない。

関係を次で固定する。

- 1つのpackage releaseは、必ず1つの言語仕様revisionをrelease metadataと`ExecutionStarted` metadataへ記録する。
- packageだけの修正では言語revisionを変更しなくてよく、複数package releaseが同じ言語revisionを実装してよい。
- scriptから観測可能な意味論を変更する場合は、先に言語仕様とrevisionを更新し、そのrevisionを実装するpackage versionを上げる。
- 言語revisionの増加だけではCargo package releaseを意味しない。
- release noteには`Package version`と`Language revision`を別項目で必ず記載する。
- package `0.x`の間もSemVerを使う。breakingな公開API・CLI・言語変更はminor、後方互換な修正はpatch、release candidateは`-rc.N`とする。
- package `1.0.0`以降は通常のSemVer互換性規則を適用する。

### 3.2 MSRV

MSRVは**Rust 1.97**とする。

```toml
[package]
rust-version = "1.97"
```

運用規則:

- CIのMSRV jobは`1.97.0`を明示installし、`cargo test --all-features --locked`を実行する。
- stable jobはrolling stableを使い、将来のcompilerでの退行を検出する。
- MSRVを意図せず上げるdependency updateは禁止する。`Cargo.lock`更新PRはMSRV jobを必須とする。
- MSRV引き上げはpackage `0.x`ではminor、`1.x`以降ではmajorでのみ行い、release noteのBreaking Changesへ理由、移行先、旧MSRVで利用可能な最終versionを記載する。
- security修正が旧MSRVで実装不能な場合だけ例外を許し、security advisoryとrelease noteで明示する。

### 3.3 tagとrelease名

- Git tag: `v<semver>`、例`v0.2.0`、`v0.2.0-rc.1`。
- GitHub Release title: `Tsumugi v<semver>`。
- OCI tag: `ghcr.io/kamonabe1927/tsumugi:<semver>`。先頭の`v`を付けない。
- `latest`、branch名、日付だけのtagを配布・manifest・runbookで使用しない。
- tag、GitHub Release asset、OCI manifestはimmutableとし、同じversionへ異なるbytesを再公開しない。
- tagのversion、`Cargo.toml`のversion、artifact名、OCI label `org.opencontainers.image.version`は完全一致させる。

## 4. CI設計

### 4.1 workflow構成

PRと`main` pushでは次を必須checkとする。release tag workflowは同じcheckを再実行し、PR結果だけを流用しない。

| Job | OS / toolchain | 必須コマンド・判定 |
|---|---|---|
| `fmt` | Ubuntu / stable | `cargo fmt --check` |
| `clippy` | Ubuntu / stable | `cargo clippy --all-targets --all-features -- -D warnings` |
| `test` | Ubuntu, macOS, Windows / stable | `cargo test --all-features --locked`、`fail-fast: false` |
| `msrv` | Ubuntu / 1.97.0 | `cargo test --all-features --locked` |
| `coverage` | Ubuntu / stable | `cargo llvm-cov --all-features --workspace --fail-under-lines 80 --lcov --output-path lcov.info` |
| `docs` | Ubuntu / stable | `cargo doc --all-features --no-deps`、local link、version・件数・既知差分drift検査 |
| `manifest` | Ubuntu / stable | Cargo metadata/package、workflow、OCI/Kubernetes manifest検証 |
| `fuzz-smoke` | Ubuntu / nightly | lexer/parser/engine/vmを各60秒、RSS 512 MiB上限で実行 |

`coverage`はline coverage **80%以上**をrelease gateとする。過去のスナップショット値をbaselineとして固定せず、同じcommandの当該commit結果を判定する。生成物、third-party code、fuzz corpusはcoverage対象外にできるが、手書きのproduction moduleを除外してはならない。coverage低下を回避するための到達不能コード追加や`cfg`除外は禁止する。

### 4.1.1 Windowsの保証レベル（開発フェーズとPhase 7の区別）

Tsumugiは最終的にOSへ依存しない言語を目指すが、その**機能完全性の保証はrelease（Phase 7）の対象**とする。開発フェーズ（alpha、Phase 1〜6）では次の原則で運用する。

- **開発フェーズではWindowsの機能完全性を必須としない。** OS境界に触れる機能（filesystem、secure resolution等）はUnixとWindowsで実装負荷の差が大きく、Windows固有の罠（reparse point / junction、`\\?\` verbatim prefix、case-insensitive FS、ADS）への完全対応を各sliceの完了条件に含めると、言語中核の開発が停滞する。機能完全性の引き上げはPhase 7のrelease gateで行う。
- **ただし次の2つは開発フェーズでも維持する。**
  1. **退行検出:** `test` jobのWindows行（Ubuntu, macOS, Windows / stable、`fail-fast: false`）は止めない。OS非依存の言語中核（型・計算・制御フロー・VM等）の退行はWindowsでも即検出する。これらはOS差がほぼ無く維持コストが低い。
  2. **セキュリティ境界の健全性:** capabilityモデル・secure resolution・sandboxに関わるWindowsテストはgreenを優先する。OS固有のセキュリティホール（例: junction / reparse pointによるroot脱出）はWindowsでのみ露出し、Tsumugiの中核価値であるcapability境界を直接脅かす。これらを「releaseまで未検出」にすると、崩れた前提の上に後続Phaseの設計が積み上がる。
- **重いOS固有対応の先送りの作法:** OS境界機能でWindows対応が重く、当該sliceのスコープを超える場合は、該当する個別テストを**削除せず** `#[ignore]`（または `#[cfg(unix)]`）＋理由コメント＋本書の逸脱一覧への行の追加（対象の節と発生スライスを書く）で可視化を保つ。テストを消して「都合よくgreen」にしない。先送りの事実と返済先を常に追跡可能にする。
  - 先送りの記録先は、ロードマップでなく本書の逸脱一覧とする。ロードマップは項目の状態だけを持ち、個別のTODOを持たない（[ドキュメント運用ガイド](documentation-guide.md)「ロードマップと spec の責務分離」）。逸脱一覧の行（対象の節・発生スライス）で、先送りの事実と返済先を同じく追跡できる。ロードマップのステータス一覧に「Phase 7 TODO」の行を足して受ける案（B）は、ロードマップに個別のTODOが戻り責務分離を崩すので選ばなかった（loop:drift #318 の D-35 Q1=A。判断役が選択（issue #318））。
  - 先送りした `#[cfg(unix)]` の OS 境界・security 境界のテストは、ほかの spec（capability-model のスライス小節と脅威モデルの TM-AT-03）に「Windows は範囲外・未検証」と記録してあっても、本書の逸脱一覧にも行を足す。他の spec の記録はそのまま残し、本書の逸脱一覧の行を返済先の索引にする（loop:drift #656 の D-168 Q1=A。判断役が選択（issue #656））。理由: 本節がすでに記録先を本書の逸脱一覧と決めていて（上の D-35 Q1=A）、C6-b の行という先例もある。1 か所にあれば Phase 7 の release gate が解除の対象を数えられる（[マニフェスト](manifesto.md) 原則 9、優先順位の表「再現可能な検証 ＞ 根拠のない安全性の主張」、[ドキュメント運用ガイド](documentation-guide.md)「状態の正本は粒度ごとに 1 箇所だけ」）。capability-model の PR #472 Q1=A は試験を Unix だけで走らせ Windows を未検証として残す決定で、逸脱一覧に行を足すことと食い違わない。記録先を「本書の逸脱一覧、または対象の spec の小節と脅威モデルの AT」に広げる案（B）は、先送りの記録が 3 か所に分かれ、Phase 7 で OS 境界・security 境界の試験の解除漏れを拾いにくくするので選ばなかった。
- **release（Phase 7）での引き上げ:** release gate（§4.1の全job + §6 matrix）でWindowsを含む全対象OSの機能完全性を検証する。`#[ignore]` / `#[cfg(unix)]` で先送りしたOS境界テストは、Phase 7で解除・実装し、全対象OSでgreenにすることをreleaseの前提とする。

この区別は[ロードマップ](roadmap.md)のPhase 7完了gateに紐づく。開発フェーズのWindows CIは「機能の完全性保証」ではなく「退行検出とセキュリティ境界の番人」として位置づける。

### 4.2 docs linkとdrift

`docs` jobは最低限次を検証する。

- `README.md`、`LANG_GUIDE.md`、`docs/**/*.md`の相対linkとanchorが存在する。
- `Cargo.toml`のpackage versionとrelease tagが一致する。
- `README.md`に記載するpackage versionと言語revisionが各正本と一致する。
- builtin catalog、tree、VM、compiler、生成文書のbuiltin名・arity・metadataが一致する。
- `language-spec.md`が既知backend差として挙げる事項と、各specの逸脱一覧にある既知backend差の行が一致する（既知の差の状態の正本は各specの逸脱一覧で、ロードマップには持たない。§4.1.1の決定と同じ）。
- `README.md`のCI job・ローカルcommand・artifact名がworkflowと一致する。
- release noteのpackage version、language revision、MSRVがrelease metadataと一致する。

local Markdown linkはnetworkなしで検証し、外部URLは週次jobで検証する。外部site障害はPRを即時blockせず、2週連続失敗または恒久的404を修正対象とする。相対link・anchor失敗は常にPRをblockする。

### 4.3 manifest validation

`manifest` jobは段階に応じて次を実行する。

```bash
cargo metadata --locked --no-deps --format-version 1
cargo package --locked
cargo package --locked --list
```

- `.github/workflows/*.yml`は`actionlint`で検証する。
- `Cargo.toml`と`Cargo.lock`は`cargo metadata`および`cargo package`成功を必須とする。
- Dockerfile作成後はBuildKitの構文check、両platform build、container smokeを追加する。
- Kubernetes manifest作成後は本書10.1の`kubeconform`とserver-side dry-runを追加する。
- release assetの許可list外ファイル、secret、`target/`、fuzz crash artifactを`cargo package --list`へ含めない。

### 4.4 GitHub Actions SHA pin

- 全`uses:`は40桁commit SHAへ固定し、同じ行のcommentにupstream tagを記載する。
- `@v4`、`@main`、branch、mutable tagだけの参照は禁止する。
- Action更新は自動PRで行い、変更元repository、release note、SHAとtagの対応をreviewする。
- third-party Actionが不要な処理はshell commandまたは公式Actionを優先する。
- fork PRへwrite permission、OIDC token、package write、release writeを付与しない。
  - 例外: 凍結ガード（`.github/workflows/frozen-guard.yml`、[開発ループの守り](loop-guard.md) §3.2）は`pull_request_target`で動き、workflow単位で`pull-requests: write`と`statuses: write`を持つ。これは次の条件をすべて満たすときだけ許す。(1) workflowの定義と実行するscriptはmain側のものだけを使い、PRのコードをcheckout・実行しない。(2) checkoutは`persist-credentials: false`にする。(3) 権限はラベルの操作とstatusの付与に要る`pull-requests: write`・`statuses: write`だけを最小限に書き、`id-token`・`packages`・release（`contents`）のwriteは付けない。このwrite tokenはPRのコードではなくmain側の定義に渡るので、本項が禁じる「fork PRのコードへのwrite付与」とは別物である。凍結ガードの権限を外す・job単位に絞る案（B）は、凍結ファイルの変更で`frozen-ok`が要り（loop-guard §3.1）、ラベルの除去と必須statusの付与ができなくなると守りが働かなくなるので選ばなかった（loop:drift #318 の D-36 Q1=A。判断役が選択（issue #318））。
  - 例外: 閉じたブランチの削除（`.github/workflows/delete-closed-branch.yml`）は`pull_request_target`の`closed`で動き、workflow単位で`contents: write`を持つ。マージされずに閉じたPRのブランチを消すためで、マージされたPRのブランチを消すリポジトリの設定（Automatically delete head branches）は閉じただけのPRには効かない。これは次の条件をすべて満たすときだけ許す。(1) workflowの定義はmain側のものだけを使い、PRのコードをcheckout・実行せず、`uses:`も使わない。(2) jobはマージされずに閉じた、同じrepositoryのbranchからのPRのときだけ動かし、fork PRではjobを動かさない（write tokenを作らない）。(3) 消すのはそのPRのhead branchだけで、既定のbranch、同じbranchをheadにするopenのPRがあるbranch、閉じた時点のhead commitから動いたbranchは消さない。(4) 権限は`contents: write`と`pull-requests: read`だけとし、`id-token`・`packages`のwriteは付けない。releaseは作らない。ループがPRを閉じて新しいbranchで出し直すたびにbranchが残っていたため、kamonabeが2026-11-17に対話で承認した。
- `pull_request_target`で動くworkflowは、repositoryの設定のActions policy（Settings → Actions → Policies）が許可したものだけが起動する。GitHubは2026-12-02から公開repositoryで`pull_request_target`を既定で止めており（GitHub Changelog 2026-11-02「pull_request_target blocked by default December 2」）、許可の無いworkflowはjobが0件の`startup_failure`になる。Tsumugiのpolicy `pull_request_target`は、`pull_request_target`の起動を`.github/workflows/frozen-guard.yml`と`.github/workflows/delete-closed-branch.yml`のpathだけに許可している（kamonabeが2026-12-03に設定）。このpolicyはrepositoryの中には無く、PRの差分からは見えないので、`pull_request_target`を使うworkflowを足す・名前を変える・消すPRは、本文に「Actions policyの対象の変更が要る」と書き、kamonabeがマージの前後にpolicyのpathを直す。レビューではこの一文の有無を確かめる。
- provenance、署名、GHCR pushに必要な`id-token: write`と`packages: write`はprotected tagのrelease jobだけにjob単位で付与する。

### 4.5 CI artifact retention

| Artifact | Retention |
|---|---:|
| `lcov.info` | 30日 |
| PR fuzz smoke failure | 30日 |
| weekly fuzz/stress failure | 90日 |
| release candidate binary | 30日 |
| published GitHub Release asset | release存続中 |
| SBOM / provenance / signature | 対象releaseと同期間 |

## 5. Phase 7検証戦略

### 5.1 テスト階層

| 階層 | 実行契機 | 目的 |
|---|---|---|
| unit / integration / golden | 全PR | 規範意味論、error、REPL、現行回帰 |
| defensive / scaling | 全PR | host panic防止、計算量・解放漏れ |
| fuzz smoke | 全PR | 明白なpanic、hang、memory blow-upの早期検出 |
| capability / budget / audit matrix | 該当Phase変更の全PR | Phase 2〜6契約の完全性 |
| resource-constrained | main、release candidate | 低資源下の完了・停止・失敗の観測 |
| weekly fuzz / stress / failure injection | 週次schedule | 長時間・競合・稀な入力の検出 |
| release conformance | release tag前 | 全backend、artifact、OCI、運用gate |

wall-clockに敏感なstressは通常のunit testへ混在させない。決定可能な性質はgolden、logical counter、allocation byte、fake clock、barrierで検証する。

### 5.2 fuzz target

`fuzz/`は次の4 targetを持つ。target名を`lexer`、`parser`、`engine`、`vm`に固定する。

| Target | 入力 | Oracle |
|---|---|---|
| `lexer` | 任意byte列をUTF-8 lossless/invalid caseに分類したsource | panic、abort、stack overflow、timeoutなし。token列または構造化lex/parse error |
| `parser` | lexer出力とgrammar dictionaryで変異したsource | panicなし。成功ASTは深度・span不変条件を満たし、失敗は構造化error |
| `engine` | fixture由来・生成source、deterministic `ExecutionContext`、有限budget | terminalまたは構造化compile/link error。ambient OS accessなし。同じseedとDeterminismInputで同じ結果 |
| `vm` | sourceからcompileしたChunkと公開APIへ渡す破損Chunk | host panicなし。正当Chunkはtreeとのconformance oracle、破損Chunkは構造化internal error |

#### Corpusとseed

- initial corpusは`tests/fixtures/`、parser/REPL/limit regression、過去の最小failureから生成する。
- random seedは実行ごとに記録し、CI failure summaryとartifact名へ含める。
- grammar dictionaryは予約語、operator、delimiter、f-string、import、try/catch、function、collection、path literalを含む`fuzz/dictionaries/tsumugi.dict`に固定する。
- confidential source、環境変数、filesystem内容をcorpusやartifactへ入れない。
- tree/VM差分oracleは既知非適合を無条件allow-listにしない。未解消差分はAUD ID、最小入力、期限を持つ明示的expectationとし、VM production gateは差分1件でも失敗させる。

#### 時間とmemory

| 実行 | 各target時間 | RSS上限 | 1入力timeout |
|---|---:|---:|---:|
| PR smoke | 60秒 | 512 MiB | 10秒 |
| weekly | 15分 | 1 GiB | 10秒 |
| release candidate | 30分 | 1 GiB | 10秒 |

- Linux isolated runner上で実行し、runner全体のjob timeoutはtarget合計時間の2倍に固定する。
- sanitizerがOOMする前にRSS上限で停止させ、OOM自体を成功扱いしない。
- timeout、OOM、panic、abort、backend差、非決定結果はすべてfailureである。

#### Minimizeとartifact

1. failure inputを自動保存する。
2. `cargo fuzz tmin <target> <artifact>`相当で最小化する。
3. 最小入力を同じcommit・seed・targetで3回再現する。
4. `fuzz/artifacts/<target>/<UTC日付>-<commit SHA>/`をCI artifactとして保存する。
5. 修正時は最小入力をcorpusへ加え、可能ならunit/golden/defensive testにも昇格する。
6. secret混入scan後だけartifactを共有する。外部へ自動公開しない。

### 5.3 stress、資源制約、failure injection

#### 資源制約profile

resource-constrained jobはLinux container/cgroupで次を固定する。

- CPU: 1 vCPU
- memory: 512 MiB、swapなし
- PID: 64
- `/tmp`: 64 MiB
- network: deny
- wall-clock timeout: test suite 20分、個別process 60秒
- test thread: `cargo test -j 1 -- --test-threads=1`

確認事項:

- 通常fixture、import、REPL継続、tree、VM defensive testが上限内で完了する。
- budget超過はOOM killより前に構造化terminalとなる。
- timeout harnessが子processと子孫processを残さない。
- memory peak、実行時間、終了理由をcommit SHA、OS、arch、rustcとともに記録する。

#### Stress profile

weekly stressは固定seedを含む30分のsoakを行い、最低限次のworkloadを反復する。

- AST/import/call chainは各上限のN-1/N/N+1を各100回。
- List/Dict/String、copy-on-write、allocate/free、closure、rollback journalは要素数1,000と2,000を各100回。logical allocation比を2.2以下とする。
- REPLのcompile error、runtime error、catch、cancel、pause/resumeを10,000 chunk。warm-up 1,000 chunk後のlogical live bytes増加を1 MiB以下とする。
- active/queueを各設定上限まで満たすroundを1,000回。観測queue長は設定上限以下、Started数とTerminal数を完全一致させる。
- filesystem symlink policy、rename、dangling link、check/use raceを各policy 10,000回。root外変更を0件とする。
- record/replay、audit backpressure、orphan queueを各1,000 round。sequence gap・重複を0件とする。

panic、deadlock、root外I/O、terminal重複、audit欠落、cgroup OOMを1件でも検出したら失敗とする。30分終了時のprocess RSSは384 MiB以下、最後のfixture解放後のlogical live heapはbaseline + 1 MiB以下とする。wall-clock throughputはgateにせず、上記のlogical counter、ratio、上限だけを判定に使う。

#### Failure injection

fake hostとfaulting adapterで次を注入する。

- stdin EOF/read error、stdout short write/broken pipe。
- filesystem permission denied、not found、ENOSPC相当、partial write、rename failure、secure resolution unsupported。
- module resolver denial/error/cycle/depth超過。
- host function error、panic隔離、pending、late response、oversized response。
- monotonic deadline一致、clock後退、cancelとのbarrier race。
- audit sink temporary/permanent error、protocol error、永続Pending、event/byte上限。
- record store prepare/finish error、crash recovery、replay mismatch。
- malformed VM Chunk、invalid slot/constant/upvalue/jump/line table。

外部効果開始前の失敗はfail closed、開始後の効果は`effect_status`とterminalへ記録し、language stateは[実行予算・協調実行仕様](execution-control.md)どおりrollbackする。

### 5.4 依存を足さない頑健性テスト（`tests/random_input_robustness.rs`）

issue #548 を受け入れて足した。§5.2 の cargo-fuzz の 4 target とは別に、依存 crate を足さない自前の乱数（xorshift64）で入力を作る
頑健性テストを `cargo test` の中に持つ。§5.2 を置き換えるものではない（`fuzz/` の target・corpus・minimize は §5.2 のまま目標に残る）。
読む検査（設計・レビュー・審査・判断・事後点検）が同じ系統のモデルに閉じていても、実行で判定する検査は外から確かめられる、というのが置く理由である。

- **確かめること**: lexer・parser・compiler・評価器・VM のどこでも panic しない（[脅威モデル](threat-model.md) TM-AT-07・TM-AT-15）。fuel の上限の中で止まる。
  tree と VM で、パースの成否・実行の成否・error の kind・message・line・stdout が一致する（TM-AT-17。tree が規範で、差は VM 側の問題として扱う）。
- **入力**: 文法どおりのプログラム（生成器）、token の列、`tests/fixtures/*.tsg` の変異の 3 種類。capability は stdout（メモリへの書き込み）だけを grant し、
  `import` を含む入力は使わない（外部への作用を避ける）。
- **生成器の範囲**: [開発ループ手順書](loop-runbook.md) §6.7 の差分テスト（`tests/vm_parity.rs`）で tree と VM の値・error・出力の差が無い範囲を入れる。
  `tests/vm_parity.rs` の既知の差分一覧の項目と、tree と VM の差・host の abort が逸脱一覧に載っていて直すスライスが `done` でない範囲は、そのスライスが `done` になるまで入れない
  （入れると、直していない既知の差で CI が落ちるため）。比べる軸は上の「確かめること」の軸で、fuel・budget の各カウンタ・heap は次の条件までは比べない（§6.7 の差分テストが持つ）。
  §6.7 の VM パリティのフェーズが終わり、`tests/vm_parity.rs` の既知の差分一覧が 0 件になったら、比べる軸に fuel・budget の各カウンタ・heap を加え、
  入力に監査付き実行（sink を付けた `Engine::run_audited`）と REPL の入力の列を加える（それまでは、直していない既知の差で CI が落ちるので加えない）。
  比べる軸と入力の列をフェーズの後に加えることは、判断役が選択（issue #590 の D-161、Q1=A）した。理由: 資源消費が backend ごとに変わらないこと（[マニフェスト](manifesto.md) 原則 5）を、
  生成した入力でも実行で確かめる目標を残すため（手順書 §6.7 の背景のとおり、COW の複製の差は heap にしか出ず、読む検査のどれにもかからなかった）。条件を目標に書くので、
  直していない既知の差で CI を落とさないという上の理由も保たれる。足す範囲は robustness-seed-a の小節の範囲外の 1・2 で、host function の呼び出しは加えない
  （VM に host function を呼ぶ経路が無く、その制約は[組み込みAPI仕様](embedding-api.md)の逸脱一覧の行が持つ）。§5.4 を今のまま正とし、逸脱一覧の行を消して
  robustness-seed-b の範囲を見直す案（B）は、計画済みの検証（seed-a の設計 PR #567 が「残り」とした範囲）を目標から外し、`slices.toml` にも変更が広がるので採らなかった。
- **シード**: 環境変数 `TSUMUGI_FUZZ_SEED` が無いときは、テストごとの固定シードで走る（CI の結果は毎回同じ）。あるときは、その値（10 進の `u64`、または `0x` で始まる 16 進）を
  元のシードにし、テストごとの固定の定数と排他的論理和を取ったものを各テストのシードにする。値が読めないときは固定シードに戻さず、テストを失敗させて理由を出す
  （渡したつもりのシードで走らなかったことを見落とさないため）。失敗のメッセージには、元のシード・テスト名・ケース番号・入力を出す。
  CI で毎回違うシードを使わない理由: 見つかった失敗が無関係な PR の CI を落としてループが止まり、同じ PR が通ったり落ちたりする。
- **変わるシードで走らせる場所**: 朝の点検（[開発ループ手順書](loop-runbook.md) §12.1）で、その日の日付（JST の `YYYYMMDD` の 10 進）を `TSUMUGI_FUZZ_SEED` に渡して 1 回走らせる。
  失敗は `loop:drift` の `D-N` に、シード・テスト名・ケース番号・入力を書く。`.github/` の workflow に長時間の fuzz ジョブは置かない（置くときは kamonabe が決める。凍結ファイルのため `frozen-ok` が要る）。
- **回帰ケース**: 見つかった失敗の入力は、固定の回帰ケースとして同じテストファイルに残す（生成器を変えるとシードとケース番号からは同じ入力を作り直せないので、入力の文字列で持つ）。足すのは、その `D-N` を扱う手順書 §12.3 のずれの修正の PR で、期待を「既知の失敗」にする。直すスライスがその期待を「一致」に変える（robustness-seed-a の決定記録。判断役が選択（PR #567）、Q1=A）。
- **時間**: CI での実行時間の伸びは 3 OS とも数分以内に収める。ケース数を増やす変更は、PR に 3 OS の実測を書く。

## 6. Phase 7受入matrix

### 6.1 Capability matrix

`CapabilitySet::empty()`を既定にし、各rowは他authorityなしで単独検証する。deny時はadapter、callback、OS callが0でなければ失敗とする。

「grantなし」列の結果は[Capability仕様](capability-model.md)第2節の原則4に従う。script実行中の拒否はcatch可能なcanonical `capability`（filesystemは`sandbox`）errorで、未捕捉時は`RuntimeError`となる。handler開始前のlink/importでの拒否（`Filesystem.Import`・`ModuleResolver`）だけがterminal `Denied`となる。

| Authority | grantなし | grantあり | 隣接authority分離 | 主な受入ID |
|---|---|---|---|---|
| `Environment` | `env()`はenvironment adapter call 0でcatch可能な`capability` error（未捕捉時`RuntimeError`） | snapshot内keyだけ取得、missingは`null` | process env変更、Clock、argsへ波及しない | CAP-AT-01/02/05/26/27 |
| `Clock` | clock trait call 0でcatch可能な`capability` error（未捕捉時`RuntimeError`） | injected fixed clockだけ参照 | deadline用monotonic clockと混同しない | CAP-AT-01/02/06/27 |
| `Stdin` | input adapter call 0でcatch可能な`capability` error（未捕捉時`RuntimeError`） | EOF、HostError、入力値を区別 | Stdoutを暗黙grantしない | CAP-AT-01/02/07/09 |
| `Stdout` | output adapter call 0でcatch可能な`capability` error（未捕捉時`RuntimeError`） | 許可された出力だけwrite | Stdin、filesystemを暗黙grantしない | CAP-AT-01/02/08 |
| `Filesystem.Read` | adapter/OS call 0でcatch可能な`sandbox` error（未捕捉時`RuntimeError`） | `read_file`/`read_lines`だけ成功 | Import、Metadataを許可しない | CAP-AT-01/02/10〜15 |
| `Filesystem.Write` + `Create` | upsert前にadapter/OS call 0でcatch可能な`sandbox` error（未捕捉時`RuntimeError`） | `write_file`/`append_file`。新規作成には両方必要 | Read/Deleteを許可しない | CAP-AT-01/02/10〜15 |
| `Filesystem.Delete` | remove/rename前にadapter/OS call 0でcatch可能な`sandbox` error（未捕捉時`RuntimeError`） | granted root・policy内だけ削除 | rename先Create、replace先Deleteを別検査 | CAP-AT-01/02/10〜15 |
| `Filesystem.Metadata` | metadata前にadapter/OS call 0でcatch可能な`sandbox` error（未捕捉時`RuntimeError`） | exists/type/sizeだけ成功 | Read/Listを許可しない | CAP-AT-01/02/10〜15 |
| `Filesystem.List` | list前にadapter/OS call 0でcatch可能な`sandbox` error（未捕捉時`RuntimeError`） | Metadata+Listの両方で`list_dir` | Read/Importを許可しない | CAP-AT-01/02/10〜15 |
| `Filesystem.RecursiveDelete` | `remove_tree`はadapter/OS call 0でcatch可能な`sandbox` error（未捕捉時`RuntimeError`） | granted root内の再帰削除だけ | `Delete`から暗黙に昇格しない | CAP-AT-01/02/10〜15/23 |
| `Filesystem.Import` | resolver/file call 0で`Denied` | link時だけmodule取得 | runtime Readへ流用しない | CAP-AT-01/02/13/16/17 |
| `ProcessExit` | processを終了せず、process/OS call 0でcatch可能な`capability` error（未捕捉時`RuntimeError`） | 0..255を`Exited` outcome化 | OS process自体を終了しない | CAP-AT-01/02/18/27 |
| `ModuleResolver` | import時resolver call 0で`Denied` | link時だけresolve | runtime filesystemを暗黙grantしない | CAP-AT-01/02/16 |
| `HostFunction` | callback 0でcatch可能な`capability` error（未捕捉時`RuntimeError`） | registeredかつgranted IDだけcall | 未登録/未grant/arityを分離 | CAP-AT-01/02/19〜22 |

追加の必須条件:

- `CapabilitySet` cloneはID・権限が一致し、revoke APIを持たない。
- start後にset、snapshot、adapter、redaction policyを変更できない。
- filesystemは8つの`FsOperation`全組合せ、3つのsymlink policy、複数mount、存在/不存在oracleを検証する。
- safe/legacy profileの差はgolden化し、safeではambient OS accessを0にする。
- CAP-AT-01〜30のうち実装Phaseに該当する全項目を通過しなければPhase 7適合としない。

### 6.2 Budget N-1 / N / N+1

各limitは独立fixtureで、消費量を厳密に`N-1`、`N`、`N+1`へ構成する。`N-1`と`N`は成功、`N+1`は対象操作・allocation・I/O・callbackの**前**に対応する`BudgetExceeded`となる。`N=0`は0消費成功と1消費失敗を別testにする。

| `BudgetConfig` field | 単位・対象 | N+1で必要な結果 |
|---|---|---|
| `heap_accounting_revision` | revision | 現在版（`BudgetConfig::standard`の既定値）だけ受理、他はconfiguration error（[実行予算・協調実行仕様](execution-control.md) §3.1・§5.1） |
| `fuel_accounting_revision` | revision | 現在版（`BudgetConfig::standard`の既定値）だけ受理、他はconfiguration error（[実行予算・協調実行仕様](execution-control.md) §3.1・§4.1） |
| `total_fuel` | logical fuel | `BudgetExceeded(Fuel)`、script catch不可 |
| `max_live_heap_bytes` | live logical bytes | allocation前`HeapBytes`、reservation refund |
| `max_string_allocations` | 累積count | `StringAllocations` |
| `max_string_bytes` | 累積bytes | `StringBytes` |
| `max_single_string_bytes` | 1 String bytes | `SingleStringBytes`、peakはN |
| `max_source_count` | root + module count | `SourceCount`、parse前拒否 |
| `max_source_bytes` | 累積source bytes | `SourceBytes`、chunk蓄積前拒否 |
| `max_single_source_bytes` | 1 source bytes | `SingleSourceBytes` |
| `max_import_count` | import count | `ImportCount`、resolver副作用前拒否 |
| `max_import_bytes` | import bytes | `ImportBytes` |
| `max_collection_elements` | 1 List/Dict elements | `CollectionElements`、mutation前拒否 |
| `max_input_calls` | call count | `InputCalls`、adapter callなし |
| `max_input_bytes` | response bytes | `InputBytes`、蓄積前拒否 |
| `max_output_calls` | call count | `OutputCalls`、adapter callなし |
| `max_output_bytes` | request bytes | `OutputBytes`、writeなし |
| `max_host_calls` | call count | `HostCalls`、callbackなし |
| `max_host_request_bytes` | request bytes | `HostRequestBytes`、callbackなし |
| `max_host_response_bytes` | response bytes | `HostResponseBytes`、script公開なし |
| `max_host_call_bytes` | request + response bytes | `HostCallBytes`、固定優先順位で判定 |
| `deadline` | monotonic ns | deadline直前は実行、等しい時点で`DeadlineExceeded` |

全fieldで次も必須とする。

- `u64::MAX`近傍、`usize`変換、加算・乗算overflowでwrapしない。
- 複合reservationはatomicで、部分commitしない。
- cumulative、live、per-itemのaccountingを区別する。
- `BudgetCharged`合計、`Terminal.usage`、`BudgetPeaks`が一致する。
- yield、pause、resumeを跨いでもtotal usageを補充しない。
- tree/VMでcharge point、N境界、terminal reasonを一致させる。

### 6.3 Audit completeness

| 観点 | 必須条件 |
|---|---|
| lifecycle | `ExecutionStarted`がsequence 0に1件、`Terminal`が最後に1件。gap・重複・terminal後eventなし |
| capability | 全allow/denyを`CapabilityDecision`で外部効果前に記録しackする |
| host call | `HostCallStarted` → `CapabilityDecision` → `HostCallFinished`を同じoperation/call IDで閉じる。deny/cancel/detach/errorもpairを閉じる |
| budget | `BudgetCharged`合計とterminal usage、per-item peakが一致する |
| cooperation | `Yielded`と`Resumed`が交互に対応し、pause、host pending、audit backpressureを識別できる |
| sink failure | temporary/permanent/protocol/Pending/上限で成功扱いにせずfail closed。Terminal reserveを常に残す |
| redaction | path/source/body/args/result/env/credentialのcanaryがencoded eventとdiagnosticへ平文で出ない |
| replay | capability/budgetをbypassせず、request順・ID・entry差を`ReplayMismatch`にする |
| drop/cancel | orphan queue引継ぎでもevent欠落・重複なし、callback再入でdeadlockなし |

監査event名は`ExecutionStarted`、`CapabilityDecision`、`HostCallStarted`、`HostCallFinished`、`BudgetCharged`、`Yielded`、`Resumed`、`Terminal`を正式名とし、旧暫定名を追加しない。

### 6.4 Backend conformance

production backendはtreeだけとする。VMは次の全行が0差分になるまでexperimentalであり、release assetへ含めてもproduction選択肢として宣伝しない。

| 比較対象 | 合格条件 |
|---|---|
| 規範fixture | return value、error、source位置、trace、context commitが完全一致 |
| host effect | FakeHost effect logがbyte・順序とも一致 |
| resource | fuel charge、budget usage/peak、yield位置、terminal reasonが一致 |
| audit | `normalize_for_conformance`後のsemantic event、sequence、payloadが一致 |
| identity | function生成履歴、closure、同一scope再宣言を含む値同一性が一致 |
| state | REPL継続、未捕捉error、rollback、import marker、pause/resumeが一致 |
| record/replay | tree recordとVM replayを含む全組合せが一致 |
| fuzz | AUD-022 generation matrixと4 fuzz targetで差分0 |
| known deviations | 各specの逸脱一覧（逸脱一覧をまだ持たない移行中のspecは、整備され次第その一覧）にある既知非適合0件 |

known deviationsの行は、既知非適合の状態を本文に列挙せず、正本である各specの逸脱一覧を指す（gateの条件「0件」は変えない）。以前ここに挙げていたAUD-016・AUD-017・AUD-019・AUD-024・AUD-048は解消済みで、回帰の検出は上の各行（error・state・identity等）と既存のconformance test（`tests/canonical_error_inventory.rs`等）が担う。ID の列挙を残して「解消済み（回帰しないこと）」と注記する案（B）は、本文に状態を書くことになるので選ばなかった（loop:drift #318 の D-34 Q1=A。判断役が選択（issue #318））。

stdoutだけの一致、hello smoke、benchmark優位性はconformanceの証拠にしない。

## 7. Cargo installとbinary release

### 7.1 install経路

本文書の初期release範囲ではcrates.io publishを行わない。supportedなCargo installはsource checkoutまたはimmutable Git tagから行う。

```bash
# source checkoutから開発版をinstall
cargo install --locked --path . --bin tsumugi

# 同じpackageを明示的に再install
cargo install --locked --path . --bin tsumugi --force

# 公開済みrelease tagからinstall
cargo install --locked --git https://github.com/kamonabe1927/tsumugi.git --tag v<semver> --bin tsumugi tsumugi
```

- `--bin tsumugi`を必ず付け、開発用のbin（`gen_builtins_doc`）を利用者の`bin`へ入れない（理由はplaceholder-aud-045の決定記録のQ2）。
- install先はCargo既定の`$CARGO_HOME/bin`、未設定時は`~/.cargo/bin`とする。
- PATHへ`$HOME/.cargo/bin`を追加する。
- bare `cargo install tsumugi`はcrates.io publishを別途承認するまでsupported手順に記載しない。
- uninstallは`cargo uninstall tsumugi`とする。
- Git tagからのsource installはGitHub repository access controlとtag immutabilityを信頼する**低保証経路**であり、Sigstore署名済みbinaryと同等のsupply-chain保証を持たない。検証可能なproduction installにはGitHub Release binaryまたは署名済みOCI digestを使う。
- `tsumugi --version`のstdoutを`tsumugi <package-version> (language <revision>, commit <12桁SHA>)`の1行へ固定する。install smokeはこの値とfile実行のstdout完全一致を両方検証する。

### 7.2 platform artifact名

releaseは次の6 artifactを必須とする。各archiveは`tsumugi-v<semver>-<target>/`というtop-level directoryをちょうど1つ持ち、その直下へbinary、`README.md`、`LICENSE`を置く。root直下へのfile配置、追加の親directory、absolute path、symlinkを禁止する。

| OS | Arch | Rust target | Artifact |
|---|---|---|---|
| Linux | x86_64 | `x86_64-unknown-linux-gnu` | `tsumugi-v<semver>-x86_64-unknown-linux-gnu.tar.gz` |
| Linux | aarch64 | `aarch64-unknown-linux-gnu` | `tsumugi-v<semver>-aarch64-unknown-linux-gnu.tar.gz` |
| macOS | x86_64 | `x86_64-apple-darwin` | `tsumugi-v<semver>-x86_64-apple-darwin.tar.gz` |
| macOS | aarch64 | `aarch64-apple-darwin` | `tsumugi-v<semver>-aarch64-apple-darwin.tar.gz` |
| Windows | x86_64 | `x86_64-pc-windows-msvc` | `tsumugi-v<semver>-x86_64-pc-windows-msvc.zip` |
| Windows | aarch64 | `aarch64-pc-windows-msvc` | `tsumugi-v<semver>-aarch64-pc-windows-msvc.zip` |

binary名はUnixで`tsumugi`、Windowsで`tsumugi.exe`とする。support floorはLinux glibc 2.36、macOS 13.0、Windows x86_64はWindows 10 22H2 / Server 2022、Windows aarch64はWindows 11とする。Linux artifactはDebian 12相当のpinned builder、macOSは`MACOSX_DEPLOYMENT_TARGET=13.0`、WindowsはMSVC targetでbuildする。

6 artifactはすべて、artifact SHA-256、release commit、target、runner image、package/language versionを記録した自動smokeを必須とする。native runnerを第一選択とし、Linux aarch64だけはQEMUによる自動実行を許可する。macOS/Windowsはnative runnerを必須とし、manual attestationをrelease成功へ数えない。必要なrunnerが利用できない場合は当該releaseをpublishしない。

### 7.3 SHA-256

- 6 archiveをfilename byte順に並べた`SHA256SUMS`を生成する。
- 形式はlowercase 64桁hex、空白2文字、filename、LF終端とする。
- `SHA256SUMS`自身は署名対象とし、同じfileへ自己hashを入れない。
- 利用者向け検証commandはLinux/macOSで`sha256sum -c SHA256SUMS`、Windowsで`Get-FileHash -Algorithm SHA256`による照合を示す。

### 7.4 GitHub Release内容

GitHub Releaseには最低限次を添付する。

- 6 platform archive
- `SHA256SUMS`
- 各archiveと`SHA256SUMS`のkeyless signature `.sig`およびcertificate `.pem`
- `tsumugi-v<semver>-sbom.spdx.json`
- `tsumugi-v<semver>-provenance.intoto.jsonl`
- SBOMの`.sig` / `.pem`
- release note

release noteの固定section:

1. Package version
2. Language revision
3. MSRV
4. Highlights
5. Breaking Changes / Deprecations
6. Security
7. Known backend deviations
8. Install
9. SHA-256 / signature / provenance検証
10. Rollback

### 7.5 promotion stateとrelease手順

1つのreleaseは次の状態を順に進む。後段を通過する前にGitHub Releaseを公開しない。

```text
PreflightValidated
  -> TagPushed
  -> BinaryDraftVerified
  -> OciPublishedUnrecommended
  -> ClusterValidated
  -> ReleasePublished
```

1. release PRでversion、language revision参照、release noteを確定し、stable/MSRV CI、coverage、docs、manifest、fuzz/stress、Phase 7 matrixを通す。
2. tag ruleset、required checks、release environment approval、job単位の最小permissionを有効化する。
3. protected environmentの手動承認後、`v<semver>` annotated tagを検証済みrelease commitへpushする。tag push後はversionを消費済みとし、workflow失敗時もtagを移動・再利用しない。
4. protected tag workflowがclean checkoutから6 artifactをbuildし、archive smoke、SHA-256、SBOM、provenance、署名を生成する。
5. draft GitHub Releaseへassetをuploadし、allow-list、hash、signature、subject commit、version、language revisionを独立verify jobで再検証する。draftは非公開のまま維持する。
6. 同じtag/commitからOCI imageをbuildし、第9章のgateを通してGHCRへ公開する。この時点のimageは`OciPublishedUnrecommended`であり、GitHub Releaseはまだdraftである。
7. image公開後にだけ第10章のmanifest PRを作成し、cluster smokeを完了する。初回manifest追加と後続version更新のどちらも同じgateに従う。
8. cluster smoke成功後、GitHub Releaseをpublishし、OCI imageを推奨対象へ昇格する。
9. release記録へtag、commit、workflow run、artifact hash、OCI index digest、SBOM/provenance digest、Kubernetes smoke証跡を保存する。

pre-tag検証失敗時はtagを作らない。tag push後の失敗時はそのSemVerをburnし、draft ReleaseとOCIの状態を記録して配布推奨にせず、修正を新しいSemVerで行う。同じtagを別commitまたは別bytesへ付け替えない。

## 8. Provenance、SBOM、signing

### 8.1 Binary provenance

- protected GitHub Actions OIDCを使い、SLSA provenance v1互換のin-toto JSONLを生成する。
- subjectは6 archive、`SHA256SUMS`、SBOMを含む。
- materialsにrepository URL、release commit SHA、`Cargo.lock` digest、workflow pathとcommit SHAを含める。
- self-hostedまたはmanual build artifactを正式releaseへ混在させない。manual attestationは実行smokeの補助だけに使い、artifact build provenanceを置換しない。

### 8.2 SBOM

- binary releaseはSPDX 2.3 JSONを正本とする。
- package、Rust dependencies、version、license、source commit、artifact digestを含める。
- OCI imageはimage indexと各platform manifestへSPDX JSON SBOMをOCI referrerとしてattachする。
- SBOM生成toolのversionとdatabase snapshotをprovenanceへ記録する。

### 8.3 Signing

- release assetはSigstore keyless `cosign sign-blob`相当で署名し、signatureとcertificateをGitHub Releaseへ添付する。
- OCI imageはtagでなくindex digestへ`cosign sign`相当で署名する。
- provenanceとSBOMはattestationとしてdigestへbindする。
- verify時はOIDC issuerを`https://token.actions.githubusercontent.com`、certificate identityを当repositoryのprotected release workflowへ制限する。
- private signing keyをrepository secretへ保存しない。
- signature、certificate、attestation検証に失敗したasset/imageは配布しない。

## 9. OCI image設計

### 9.1 位置づけ

OCI imageはTsumugi CLIを再現可能に実行する配布形式であり、daemon、HTTP service、controllerではない。image内のcapability/budgetはdefense-in-depthであり、container runtimeのCPU、memory、PID、mount、network隔離を置換しない。

### 9.2 Dockerfile要件

Dockerfileは次をすべて満たす。

- BuildKit syntaxを使うmulti-stage build。
- builderはRust 1.97のDebian slim系multi-arch image、runtimeはdistroless `cc-debian12:nonroot`系multi-arch imageとする。
- `FROM`はtagに加えて検証済みmulti-arch index digestへpinする。digestは実装時にregistryから機械取得し、review対象としてcommitする。
- buildは`cargo build --release --locked`を使用し、`Cargo.lock`不一致で失敗する。
- `.dockerignore`をDockerfileと同時に作成し、build contextから`.git`、`target`、fuzz artifact、local secret、editor cacheを除外する。CIは各禁止fileを一時配置したnegative context testでimage/layerへ含まれないことを確認する。
- runtimeへcopyする実行物は`/usr/local/bin/tsumugi`と必要なlicense metadataだけとする。compiler、Cargo、shell、package manager、source treeを含めない。
- `USER 65532:65532`、`WORKDIR /work`とする。
- entrypointはJSON形式`["/usr/local/bin/tsumugi"]`に固定する。
- image自体へscriptを焼き込まない。
- OCI label `source`、`revision`、`version`、`licenses=MIT`、`title=Tsumugi`を設定する。
- imageのroot filesystemは実行時read-onlyで動作し、書込みが必要な場合は明示mountした`/tmp`だけを使う。
- HEALTHCHECKは設定しない。serviceでないためhealth endpointを持たない。

### 9.3 build・tag・platform

```text
ghcr.io/kamonabe1927/tsumugi:<semver>
platforms = linux/amd64,linux/arm64
```

- `latest`をpushしない。
- `buildx`で1つのmulti-platform OCI indexを生成する。
- 各platformでnonroot、entrypoint、file smoke、read-only rootfsを検証する。
- index digestとplatform manifest digestをrelease記録へ保存する。
- tagを別digestへ付け替えない。

### 9.4 OCI supply chain gate

publish前に次を必須とする。

1. Linux amd64/arm64の両manifestが存在する。
2. container内のUID/GIDが65532である。
3. read-only rootfs、networkなし、64 MiB memory、100m CPUでsmoke scriptが完了する。
4. entrypoint以外のshell/package managerが存在しない。
5. SPDX SBOMとprovenanceがindex digestへattachされる。
6. index digestのkeyless signatureを独立jobでverifyする。
7. pinned versionのTrivyでOS/package scanを行う。DB snapshotは取得後24時間以内、DB取得・署名検証・scanのいずれかが失敗した場合はfail closedとする。CriticalまたはHighは既定でpublishをblockする。例外はrepository maintainer 1名の承認、CVE、影響分析、緩和策、owner、最長30日の期限を持つmachine-readable allow-listだけを許可し、期限切れをCIで拒否する。

## 10. Kubernetes参照Job

### 10.1 作成gate

次をすべて満たすまで`deploy/kubernetes/`とmanifestを作成してはならない。

- 対象SemVerのOCI imageがGHCRへ公開済み。
- amd64/arm64 index、SBOM、provenance、signatureをverify済み。
- image tagが実在するimmutable digestへ解決される。
- container smokeが両architectureで成功済み。
- manifest PRで`<semver>`を実在する完全なSemVerへ、`<index-digest>`を署名検証済みOCI indexの64桁SHA-256へ置換し、placeholder、`latest`、存在しないtag/digestが0件。

manifest作成時のimage fieldは`ghcr.io/kamonabe1927/tsumugi:<semver>@sha256:<index-digest>`とし、**完全なSemVer tagとindex digestの両方**を固定する。例えば公開済みversionが`0.2.0`なら、tag `ghcr.io/kamonabe1927/tsumugi:0.2.0`が解決した検証済みindex digestを同じfieldへ付記する。以下の規範template中の2つのplaceholderは設計上の置換位置であり、そのままcommitしてはならない。

### 10.2 HelmとMitori CronJob規約を流用しない理由

Tsumugiはserviceでも定期実行applicationでもなく、配布物はCLI/libraryである。参照資材の目的はimageのone-shot smokeだけであるため、Helmのvalues、release lifecycle、Service、Deployment、probe、Ingressを持たせない。

MitoriのCronJob規約は、k3s上で定期収集・通知するapplication向けである。Tsumugi smokeにはschedule、`concurrencyPolicy`、Job履歴数、DB/Slack Secret、`common-lib`、service固有ConfigMap generatorが存在しないため、そのまま流用しない。一方、namespace明示、固定image、`ghcr-secret`、resources、nonroot、最小権限というcluster共通の安全要件は採用する。

### 10.3 `deploy/kubernetes/smoke-job.yaml`の完成形

このfileはConfigMapとJobの2 documentだけを含む。scriptはimageへ焼き込まずConfigMapから`/scripts/smoke.tsg`へread-only mountする。

```yaml
apiVersion: v1
kind: ConfigMap
metadata:
  name: tsumugi-smoke-script
  namespace: app
  labels:
    app.kubernetes.io/name: tsumugi
    app.kubernetes.io/component: smoke-test
    app.kubernetes.io/managed-by: kubectl
immutable: true
data:
  smoke.tsg: |
    print("tsumugi smoke ok")
---
apiVersion: batch/v1
kind: Job
metadata:
  name: tsumugi-smoke
  namespace: app
  labels:
    app.kubernetes.io/name: tsumugi
    app.kubernetes.io/component: smoke-test
    app.kubernetes.io/managed-by: kubectl
spec:
  completions: 1
  parallelism: 1
  backoffLimit: 0
  activeDeadlineSeconds: 60
  ttlSecondsAfterFinished: 300
  template:
    metadata:
      labels:
        app.kubernetes.io/name: tsumugi
        app.kubernetes.io/component: smoke-test
    spec:
      automountServiceAccountToken: false
      enableServiceLinks: false
      restartPolicy: Never
      terminationGracePeriodSeconds: 5
      imagePullSecrets:
        - name: ghcr-secret
      securityContext:
        runAsNonRoot: true
        runAsUser: 65532
        runAsGroup: 65532
        seccompProfile:
          type: RuntimeDefault
      containers:
        - name: tsumugi
          image: ghcr.io/kamonabe1927/tsumugi:<semver>@sha256:<index-digest>
          imagePullPolicy: IfNotPresent
          command:
            - /usr/local/bin/tsumugi
          args:
            - /scripts/smoke.tsg
          workingDir: /tmp
          stdin: false
          tty: false
          env:
            - name: HOME
              value: /tmp
            - name: TMPDIR
              value: /tmp
          securityContext:
            runAsNonRoot: true
            runAsUser: 65532
            runAsGroup: 65532
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities:
              drop:
                - ALL
          resources:
            requests:
              cpu: 10m
              memory: 16Mi
            limits:
              cpu: 100m
              memory: 64Mi
          volumeMounts:
            - name: smoke-script
              mountPath: /scripts/smoke.tsg
              subPath: smoke.tsg
              readOnly: true
            - name: tmp
              mountPath: /tmp
          terminationMessagePolicy: FallbackToLogsOnError
      volumes:
        - name: smoke-script
          configMap:
            name: tsumugi-smoke-script
            defaultMode: 0444
            items:
              - key: smoke.tsg
                path: smoke.tsg
        - name: tmp
          emptyDir:
            sizeLimit: 16Mi
```

Jobは`tsumugi smoke ok`を1行だけstdoutへ出し、exit 0で完了しなければ失敗とする。`backoffLimit: 0`なので自動retryせず、原因を確認して新しいJobとして再実行する。

### 10.4 `deploy/kubernetes/networkpolicy-deny-all.yaml`の完成形

```yaml
apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: tsumugi-smoke-deny-all
  namespace: app
  labels:
    app.kubernetes.io/name: tsumugi
    app.kubernetes.io/component: smoke-test
    app.kubernetes.io/managed-by: kubectl
spec:
  podSelector:
    matchLabels:
      app.kubernetes.io/name: tsumugi
      app.kubernetes.io/component: smoke-test
  policyTypes:
    - Ingress
    - Egress
  ingress: []
  egress: []
```

smoke scriptはnetworkを必要としない。DNSを含むegressを許可しない。将来networkを使うhost function smokeはこのJobを変更せず、別設計・別manifest・別承認で追加する。

NetworkPolicyの存在だけをdenyの証拠にしない。deploy対象clusterはNetworkPolicy ingress/egress enforcement対応CNIを必須とし、直近30日以内にupstream準拠のnetwork-policy conformance testへ成功していなければdeployを中止する。deploy前検証は`app` namespace内の全NetworkPolicy selectorを評価し、smoke Podを選択してegressをallowする別policyが1件でもあれば失敗する。

apply後はrepositoryへ保存しない一時negative-probe Podを同じPod labelsで起動し、Kubernetes API ClusterIPへのTCP接続と外部DNS解決がtimeout/denyになることを確認する。probe imageはworkflowでdigest pin・署名検証したnetwork diagnostic imageとし、probe成功（通信成立）はgate失敗、通信拒否確認後は必ず削除する。Tsumugi Job成功、negative probeの通信失敗、競合allow policy 0件の3条件をまとめて「deny-all下で成功」と判定する。

### 10.5 Kustomizeの扱い

上記2 fileだけではoverlayやgeneratorが不要なため、初回はplain manifestとし、`kustomization.yaml`を置かない。Kustomize導入、`kustomization.yaml`作成、ConfigMap generator化はmanifest作成時の**別承認**を必須とし、本文書の承認に含めない。

Kustomizeを将来承認した場合も、generated ConfigMap名とJob参照の整合、固定image tag、namespace `app`、security context、NetworkPolicyを`kustomize build`出力に対して再検証する。

## 11. Kubernetes検証、deploy、rollback

### 11.1 kubeconform

manifest作成後、CIではKubernetes 1.30.0を最低schema baselineとして次を実行する。

```bash
kubeconform \
  -strict \
  -summary \
  -kubernetes-version 1.30.0 \
  deploy/kubernetes/networkpolicy-deny-all.yaml \
  deploy/kubernetes/smoke-job.yaml
```

対象clusterへdeployする前に、clusterのserver versionとserver-side schemaでも検証する。

```bash
kubectl apply --dry-run=server \
  -f deploy/kubernetes/networkpolicy-deny-all.yaml \
  -f deploy/kubernetes/smoke-job.yaml
```

`-ignore-missing-schemas`は使用しない。warning、unknown field、namespace欠落、placeholder image、`latest`、security field欠落をfailureとする。

### 11.2 deploy順

1. `app` namespaceと`ghcr-secret`の存在だけを確認する。本文書のmanifestから作成しない。
2. manifestのimage tagをGHCRでresolveし、release記録のindex digestと一致することを確認する。
3. OCI signature、SBOM、provenanceをverifyする。
4. `kubeconform`とserver-side dry-runを実行する。
5. 同名Job/immutable ConfigMapが残る場合は、log保存後にJob、ConfigMapの順で削除する。
6. NetworkPolicyを先にapplyする。
7. ConfigMap + Jobをapplyする。
8. Job完了を待つ。
9. `scripts/verify-kubernetes-smoke.sh`を実行し、stdout byte列、Pod/Container status、実行digest、security context、NetworkPolicy競合、negative egress probeを機械判定する。scriptはmanifestと同時に用意し、差異時にnon-zeroを返す。
10. 結果をrelease記録へ保存し、TTL後にJobが削除されたことを確認する。

```bash
kubectl apply -f deploy/kubernetes/networkpolicy-deny-all.yaml
kubectl apply -f deploy/kubernetes/smoke-job.yaml
kubectl wait --namespace app --for=condition=complete job/tsumugi-smoke --timeout=90s
scripts/verify-kubernetes-smoke.sh \
  --namespace app \
  --job tsumugi-smoke \
  --expected-output 'tsumugi smoke ok' \
  --expected-index-digest 'sha256:<index-digest>'
```

検証scriptは最低限、次をassertする。

- Job `Complete=True`、`Failed` conditionなし、Pod phase `Succeeded`、container exit code 0、restart count 0。
- stdoutはUTF-8 `tsumugi smoke ok\n`とのbyte完全一致で、stderrは空。
- Podのresolved image IDが署名検証済みindex配下の対象platform manifest digestと一致。
- effective Pod specがUID/GID 65532、nonroot、read-only rootfs、privilege escalation false、capabilities drop ALL、RuntimeDefault seccomp、service account tokenなし。
- active deadline内に完了し、requests/limits、ConfigMap read-only mount、`/tmp` emptyDirが規範templateと一致。
- 対象Podを選ぶ別のegress allow NetworkPolicyが0件。
- digest pinした一時probeからKubernetes API ClusterIPへのTCP接続と外部DNS解決が失敗し、probe自体は判定結果を保存して削除される。

JSON表示や人手でのlog確認だけを合格判定に使用しない。

### 11.3 rollback

Kubernetes資材は参照用Jobでありtrafficを持たない。rollbackは次とする。

1. 失敗Jobのdescribe、events、logs、Pod image IDを保存する。
2. `kubectl delete job tsumugi-smoke -n app --ignore-not-found`を実行する。
3. script変更がある場合はimmutable ConfigMapも削除する。
4. manifestのimageを直前の検証済みSemVerへ戻す。tagを付け替えない。
5. kubeconform、signature/digest verify、server-side dry-runを再実行する。
6. NetworkPolicyを残したままConfigMap + Jobを再applyし、同じsmokeを確認する。

NetworkPolicy自体に問題がある場合だけ、影響を記録して削除する。deny-allを一時的に緩和してsmokeを通してはならない。

## 12. Runbook

### 12.1 Release前

- release commit、tag予定version、Cargo version、language revision、MSRVを照合する。
- required CI、weekly fuzz/stressの直近成功がrelease commitを含むことを確認する。
- known backend deviationsをrelease noteへ列挙する。
- 6 target runner、OIDC、GHCR permission、GitHub environment approvalを確認する。
- dependency、license、vulnerability、secret scanを確認する。

### 12.2 Release失敗

| 症状 | 対応 |
|---|---|
| pre-tag build/test失敗 | tagを作成せず修正PR |
| tag push後のbuild/test失敗 | tagを移動せず当該SemVerをburnし、draftを非公開のまま記録して新SemVerで修正 |
| hash/signature不一致 | 全assetを破棄しworkflowを調査。部分release禁止 |
| SBOM/provenance欠落 | release publish禁止 |
| 1 platformだけ失敗 | 6 platformが揃うまでpublish禁止 |
| GitHub upload一部失敗 | draftのまま保持し、同じverified artifactだけ再upload |
| OCI 1 arch失敗 | image publishとKubernetes manifest作成を禁止 |
| Kubernetes smoke失敗 | image ID/log/eventを保存し、releaseを推奨対象にしない |

### 12.3 公開後の不具合

1. severityと影響platform/versionを判定する。
2. compromised release pageの先頭へ警告を追記し、install推奨を停止する。
3. tagを別bytesへ付け替えず、必要なら危険なasset/imageを配布先からremove/revokeする。
4. 直前の安全なSemVerへのrollback commandを公開する。
5. 修正版を新しいpatch/minor versionでreleaseする。
6. root cause、検出できなかったgate、追加testを、該当specの実装スライス小節（修正のスライス）とissueへ記録する。修正版のreleaseまで残る逸脱は該当specの逸脱一覧に載せる（記録先は§4.1.1の決定と同じく、ロードマップに持たない）。

### 12.4 証跡

各releaseについて次を保存する。

- Git tag、commit SHA、package version、language revision、MSRV
- workflow run URLと使用したAction SHA
- 6 archive hash、SBOM/provenance/signature hash
- OCI index/platform digestとsignature verification結果
- test/fuzz/stress/capability/budget/audit/backend gate結果
- Kubernetes smokeのnamespace、Job UID、Pod image ID、開始/終了時刻、stdout、終了code
- 例外承認がある場合の理由、owner、期限

## 13. SLOと運用指標

Tsumugiはserviceではないため、uptime、request latency、throughputのservice SLOは設定しない。次をrelease operation SLOとする。

| SLO | 目標 |
|---|---:|
| 公開releaseの必須asset・hash・SBOM・provenance・署名完全性 | 100% |
| 公開releaseの6 platform smoke成功 | 100% |
| 公開OCIのamd64/arm64、nonroot、read-only smoke成功 | 100% |
| Kubernetes参照Jobの完了 | 60秒以内、成功率100%をrelease gateとする |
| Job stdout | `tsumugi smoke ok` 1行との完全一致100% |
| confirmed critical releaseのinstall推奨停止と警告掲示 | 判定後60分以内 |
| rollback手順の公開 | 判定後4時間以内 |
| weekly fuzz/stress failureのtriage | 次の2営業日以内 |

release gateの100%は統計的availabilityではなく、1件でも欠ければ公開しないという完全性条件である。

監視する指標:

- CI job時間、flaky retry数、coverage、fuzz executions、unique crash数。
- stress時peak RSS、logical heap、queue長、terminal reason分布。
- release asset download error、signature verification failure報告。
- OCI digest、vulnerability scan、Kubernetes Job duration/reason。

## 14. Rollbackとdeprecation policy

### 14.1 Binary / source rollback

- rollback先は直前の検証済みSemVerとcommit SHAで指定する。
- Git tagとartifactを上書きしない。
- Cargo installは旧tagを明示して再installする。

```bash
cargo install --locked --force \
  --git https://github.com/kamonabe1927/tsumugi.git \
  --tag v<previous-semver> \
  --bin tsumugi \
  tsumugi
```

- GitHub binaryは旧releaseのSHA-256とsignatureをverifyして置換する。
- 実行中continuation、REPL state、record storeをversion間でresumeしない。script sourceとhost側dataから新processで開始する。

### 14.2 OCI rollback

- manifestのimageを旧SemVer tagと、そのtagに対応する検証済みindex digestの組へ戻し、signature/SBOMを再verifyする。
- `latest`や同じtagのretagでrollbackしない。
- security理由でrevokeしたdigestへ戻さない。

### 14.3 Deprecation

- package `0.x`でも、通常の公開API・CLI・言語機能削除は最低1 minor releaseのdeprecation期間を設ける。
- deprecation開始releaseでrelease note、compiler/runtime warning、移行例、削除予定versionを提供する。
- security、data corruption、host panicを防ぐ緊急変更はdeprecation期間を省略できるが、release noteとsecurity advisoryへ理由を記載する。
- 言語意味論変更は言語revisionを上げ、旧revisionを実装する最終package versionを記録する。
- audit schema、record format、OCI layoutの互換性変更はmigration/rollback手順なしに行わない。
- VM experimentalの挙動は互換保証対象外だが、既知差分と修正はAUD IDで追跡する。

## 15. ローカル検証command

### 15.1 基本検証

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features --locked
cargo test -j 1 -- --test-threads=1
cargo check --lib --no-default-features
cargo build --release --locked
cargo run -- examples/hello.tsg
cargo run -- --vm examples/hello.tsg
```

### 15.2 MSRVとcoverage

```bash
rustup toolchain install 1.97.0 --profile minimal
cargo +1.97.0 test --all-features --locked
cargo llvm-cov --all-features --workspace \
  --fail-under-lines 80 \
  --lcov --output-path lcov.info
```

### 15.3 Package / install smoke

```bash
cargo metadata --locked --no-deps --format-version 1
cargo package --locked
cargo package --locked --list
cargo install --locked --path . --bin tsumugi --force

smoke_file="$(mktemp)"
printf 'print("tsumugi smoke ok")\n' > "$smoke_file"
tsumugi "$smoke_file"
rm -f "$smoke_file"
```

WindowsではPowerShellのtemporary fileと`tsumugi.exe`で同じstdoutを検証する。

### 15.4 fuzzとKubernetes manifest

```bash
# fuzz smoke
cargo fuzz run lexer -- -max_total_time=60 -timeout=10 -rss_limit_mb=512
cargo fuzz run parser -- -max_total_time=60 -timeout=10 -rss_limit_mb=512
cargo fuzz run engine -- -max_total_time=60 -timeout=10 -rss_limit_mb=512
cargo fuzz run vm -- -max_total_time=60 -timeout=10 -rss_limit_mb=512

# Kubernetes schema
kubeconform -strict -summary -kubernetes-version 1.30.0 \
  deploy/kubernetes/networkpolicy-deny-all.yaml \
  deploy/kubernetes/smoke-job.yaml
```

## 16. 実装slice

各スライス小節はそのスライスを実装した時点の記録であり、書き換えない。現在の逸脱・未実装範囲は冒頭の逸脱一覧を見ること。

依存順を次に固定する。各sliceは独立PRとし、前sliceの受入を通してから次へ進む。

### Slice 1 — MSRVとversion関係

変更対象:

- `Cargo.toml`へ`rust-version = "1.97"`
- READMEへCargo install、PATH、package/language revision関係
- MSRV CI job

受入:

- Rust 1.97.0とstableで`cargo test --all-features --locked`成功。
- 1.96ではsupportを主張しない。
- AUD-045のtoolchain/install部分を完了扱いにできる。

### Slice 2 — CI hardening

変更対象:

- Clippy all-targets/all-features
- coverage 80% gate
- docs link/drift、Cargo/workflow manifest validation
- 全ActionのSHA pin

受入:

- 3 OS stable、Ubuntu MSRVがrequired check。
- relative link、version drift、unpinned Actionを故意に入れるnegative testが失敗する。
- current main相当の正常caseが成功する。

### Slice 3 — AUD-022 fuzz / matrix / failure injection

変更対象:

- 4 fuzz target、corpus、dictionary、minimize手順
- PR smoke、weekly、release candidate schedule
- capability、budget、audit、backend matrix harness
- resource-constrained、stress、failure injection

受入:

- 5章と6章の全表を自動化。
- crash artifactを最小化・再実行・retentionできる。
- timeout、memory、secret scanが機能する。
- AUD-022の残るmatrix/fuzzを完了扱いにできる。

### Slice 4 — Binary release candidate

開始条件: branch protection required checks、protected tag ruleset、release environment approval、publish jobの最小permissionが有効であること。

変更対象:

- `tsumugi --version`の固定出力
- pre-tag validationとprotected tag release workflow
- 6 artifact、SHA256SUMS、draft GitHub Release
- SBOM、provenance、keyless signing
- install/rollback runbook

受入:

- draft releaseで全artifact名、archive内容、hash、signature、provenance subjectを検証。
- tag/Cargo/CLI/artifact version不一致をblock。
- partial releaseをpublishできず、tag push後の失敗SemVerを再利用できない。
- source installの低保証経路と署名済みbinaryの検証経路を区別する。
- AUD-045のrelease/install部分を完了扱いにできる。

### Slice 5 — OCI image

開始条件: Slice 4のtagと検証済みdraft GitHub Release assetが存在し、GitHub Release自体は未公開であること。

変更対象:

- multi-stage Dockerfileと`.dockerignore`
- amd64/arm64 build/push
- OCI SBOM、provenance、signature、scan

受入:

- 9章の全gate成功。
- UID/GID 65532、read-only、networkなし、resource制約下でsmoke成功。
- build context禁止fileがimage/layerに含まれないnegative test成功。
- `latest`とmutable tagが存在せず、公開imageは`OciPublishedUnrecommended`として記録される。

### Slice 6 — Kubernetes参照Job

開始条件: 対象OCI imageが公開・verify済みで、GitHub Releaseがdraftであること。

変更対象:

- `deploy/kubernetes/smoke-job.yaml`
- `deploy/kubernetes/networkpolicy-deny-all.yaml`
- `scripts/verify-kubernetes-smoke.sh`
- kubeconform/server dry-run/CNI conformance/競合policy/negative probe手順

受入:

- 10.3と10.4の全fieldに一致し、imageは実在する固定SemVer tagと署名済みindex digestの両方を持つ。
- kubeconform strictとserver-side dry-run成功。
- NetworkPolicy対応CNI、競合allow policy 0件、negative probe通信拒否を機械判定する。
- deny-all下で60秒以内、stdout完全一致、restart 0、exit 0。
- Helm、Service、Deployment、CronJobを追加しない。
- Kustomizeは別承認がない限り追加しない。

### Slice 7 — 公開・運用gate

変更対象:

- cluster smoke成功後のGitHub Release publish/promotion
- runbook、SLO証跡、rollback drill

受入:

- binary draft、OCI、Kubernetesの部分成功でGitHub Releaseをpublishできない。
- 旧SemVerへのbinary/OCI/Kubernetes rollback drillを完了する。
- release記録の全fieldを追跡できる。
- `ReleasePublished`後にartifact/tag/image bytesを変更できない。

### fix-no-default-features-build 実装スライス（`default-features = false` の構成で build でき、`cargo test` で検査する）

issue #294 を受け入れて足した。`Cargo.toml` の「安定利用者は `default-features = false` で封印できる」という約束（REV-018）に対し、
その構成では bin `tsumugi` が build できず、CI も `--all-features` の構成しか試さない（[次期意味論・実装決定](semantic-decisions.md) の
逸脱一覧の該当行）。目標は同書 §17.7.9。本節の §16 の Slice 1〜7 とは別の、不具合を直す 1 本である。
bin の扱い（Q1=A）・検査の置き場所（Q2=A）・dead code の warning の扱い（Q3=A）は判断役が選択（PR #322）した。
選んだ内容と理由は同書 §17.7.9 の決定記録にある。
`order` は 8 のまま進め、マージ後に PM が付け直しだけの状態整理 PR を出して、このスライスを今ある `ready`（0・1・2・5・7）より前に移す
（C1=A。判断役が選択（PR #322））。これは [開発ループ手順書](loop-runbook.md) §8 の「不具合の報告 → 今ある `ready` より前。空きが無ければ
付け直しの状態整理 PR を先に出す」からの外れである。理由: §8 の目的（不具合を先にやる）は付け直しで果たせ、同時に開ける `loop:design` は
1 本までなので、先に付け直しの PR を出すにはこの PR を止めて 1 往復増やすしかなく、得られるのは文言どおりの順序だけである（原則 8）。
`slices_contract` が `order` の重複なしを検査するので、付け直しの前後で状態を確かめられる（原則 9）。採らなかった B（この PR を止め、先に
付け直しの PR をマージしてから `order` を直す）は、§8 の文言どおりだが設計 PR が 1 往復増え、A に無い利点が無い。

- **実装範囲**:
  1. `Cargo.toml` に bin `tsumugi` の `[[bin]]`（`name = "tsumugi"`、`path = "src/main.rs"`、`required-features = ["unstable-bytecode"]`）を足す。
     `default-run = "tsumugi"` と `[features]` の既定（`default = ["unstable-bytecode"]`）は変えない。`[features]` の上のコメントに、
     無効にした構成では bin `tsumugi` を作らないことを一文足す。
  2. `src/lib.rs` の `#[cfg(not(feature = "unstable-bytecode"))] pub(crate) mod …;` の宣言（`chunk` / `compiler` / `opcode` / `verifier` / `vm`）に、
     無効時に限って `dead_code` を許可する属性を付け、`unstable-bytecode` を無効にした library の build で warning を出さないようにする。
     有効時の宣言と module の中身は変えない。
  3. integration test（例: `tests/no_default_features_build.rs`）を足す。`env!("CARGO")` の cargo を、`CARGO_TARGET_TMPDIR` の下の専用の
     target directory と `--manifest-path`（`CARGO_MANIFEST_DIR` の `Cargo.toml`）、`--locked` で呼び、
     (a) `cargo check --lib --no-default-features`、(b) `cargo build --no-default-features --bins` を実行して、どちらも成功することを確かめる。
     warning を error にするため、子の cargo には `RUSTFLAGS=-D warnings` を明示して渡し、親から継承した `CARGO_ENCODED_RUSTFLAGS` は
     渡さない（coverage の job などの rustflags に左右されないようにする）。失敗したときは子の stderr を assert の message に含める。
- **範囲外**:
  - `.github/workflows/ci.yml` の変更（凍結ファイル。[開発ループの守り](loop-guard.md) §3.1）。検査は CI が走らせる `cargo test` の中で行う。
  - `unstable-bytecode` を無効にした構成での `cargo test`・`cargo bench`・`cargo clippy`（CLI の subprocess test・VM の内部テスト・bench は
    feature を前提にする）。
  - CLI を unstable な module に依存しない形に作り直すこと（semantic-decisions §17.7.9。E9 のとき改めて扱う）。
  - 既定の構成（feature 有効）の CLI・library の挙動。
- **観測される変化**: `cargo build --no-default-features` が成功し、bin `tsumugi` は作られない（`gen_builtins_doc` は作られる）。
  `cargo run --no-default-features` は cargo の「requires the features: `unstable-bytecode`」で止まる。既定の構成の build・CLI・
  `cargo test --all-features` の結果は変わらない。`cargo test` に子の cargo の build が 1 回分（crate 1 つ、外部依存なし）加わる。
- **受入基準（fix-no-default-features-build）**:
  - **NDF-AT-01**（library）: `unstable-bytecode` を無効にした library の check（`cargo check --lib --no-default-features`、`RUSTFLAGS=-D warnings`）が成功する。
    確かめ方: 実装範囲 3 の (a)。
  - **NDF-AT-02**（bin）: `cargo build --no-default-features --bins` が成功する。bin `tsumugi` に `required-features = ["unstable-bytecode"]` が付いている。
    確かめ方: 実装範囲 3 の (b)。加えて、実装 PR で `[[bin]]` の `required-features` を一時的に外すと (b) が E0603 で失敗することを手元で
    確かめ、その結果を PR 本文に書く（検査が実際に壊れを拾うことの確認）。
  - **NDF-AT-03**（既定の構成）: 既定の構成で bin `tsumugi` が今までどおり作られ、`cargo test --all-features` の既存の test（CLI の subprocess
    test を含む）がすべて通る。`cargo run -- examples/hello.tsg` と `cargo run -- --vm examples/hello.tsg` の stdout が変わらない。
    確かめ方: `cargo test` 全体と、2 つの `cargo run` の stdout を実装 PR の本文に貼る。
- **想定の変更規模**: 本体（`#[cfg(test)]` を除く `src/`）は `src/lib.rs` の属性 5 行程度。`Cargo.toml` は +5〜8 行。テストは新しい
  integration test 1 ファイルで +40〜80 行。触る仕組みは package の構成（feature と target）の 1 つ、受入基準は 3 項目で、
  [開発ループ手順書](loop-runbook.md) §14.1 に収まる。done にする実装 PR で、[次期意味論・実装決定](semantic-decisions.md) の逸脱一覧の
  `default-features = false` の行を削除する（本書は逸脱一覧をまだ持たない）。

### phase-gates-a 実装スライス（Phase の完了 gate の一覧の形と検査を作り、Phase 0・1 を載せる）

issue #547 を受け入れて足した。目標は §19。§19 の一覧を Phase 0〜7 まで一度に作ると、受入 ID と既存テストの突き合わせが
数百件になり 1 回の実装（[開発ループ手順書](loop-runbook.md) §14.3 の 90 分）に収まらないので、3 本に分ける。

| スライス | 範囲 |
|---|---|
| phase-gates-a（本節） | `docs/phase-gates.toml` の形（冒頭のフィールド定義）、`tests/phase_gates_contract.rs`、Phase 0・1 の行 |
| phase-gates-b（`todo`） | Phase 2・3・4 の行（Capability の CAP-AT、execution-control §15・§16、EMB-AT-21・22 ほか） |
| phase-gates-c（`todo`） | Phase 5・6・7 の行（determinism-and-audit §15・§16、EMB-AT-23・CAP-AT-30、VRO-AT-01〜15 ほか） |

割り方の理由: 形と検査を最初の 1 本に置けば、b・c は行を足すだけになり、足した行は a の検査がその場で確かめる。
Phase 0・1 は gate の受入 ID が少なく（TM-AT と EMB-AT の 20 件前後）、形と検査の妥当性を小さく確かめられる。
b・c はスライスの大きさを a の結果（1 Phase あたりの行数）で見積もり直して設計する。
- **決定記録（判断役が選択（PR #558）、Q1=A）:** a を §6.7 の VM パリティのフェーズのあいだに `ready`（order 121）で置く。理由: §6.7 が絞るのは手順書 §6.2 の 5・6 だけで 4（実装）は絞らず、order 121 はフェーズのスライス（audit-vm-slice-fuel 74・audit-vm-block-end-boundary 75）より後なので、それらが `ready` になれば先に選ばれる。小節と受入基準がそろったものを `todo`（未設計）に置くと状態の読み方が崩れる（原則 9）。採らなかった B（フェーズ後まで `todo`）は、その食い違いが残り、`ready` にするだけの設計 PR が 1 本増える。
- **blocked の解除と実装し直し（issue #560、回答箱 #492 の kamonabe の判断 A: https://github.com/kamonabe1927/Tsumugi/issues/492#issuecomment-7247377772 ）:**
  実装 PR #559 の審査が、`docs/phase-gates.toml` の EMB-AT-01（`tests/engine_api.rs::compile_and_execute_returns_completed` は facade の compile→execute だけで
  `link`・`run` を呼ばない）と EMB-AT-15（`tests/integration.rs` の 3 つのテストは引数 0 個・3 個・非 UTF-8 だけ）が、範囲の一部しか確かめないテストで
  §19.2 の「満たした」に数えられるとして原則 9 の疑いを出し、本スライスを `blocked` にした（issue #560）。kamonabe は進め方 A を選んだ: #559 の判断
  （判断役が選択（PR #559、Q1=A）。範囲の一部しか確かめないテストは `tests = []` にして部分を `note` に書き、残りに数える）を EMB-AT-01・15 にも当てて
  実装し直す。これを実装範囲 2 の基準（全行に同じく当てる）と PGT-AT-04 に書き、`blocked` を解いて `ready` に戻した。範囲・範囲外・受入 ID の数は変えない。
  - #559 の Q1=A の理由（PR #559 の判断のコメントから）: §19.2 は `tests` を「満たすテスト」、「満たした」を「`tests` が空でなく `open` が空」と定めるので、
    範囲の一部しか確かめないテストを `tests` に置くと、確かめていない条件まで「満たした」に数えられる（原則 9、マニフェスト「現在地の扱い」）。
    採らなかった B（部分のテストを `tests` に残して「満たした」に数える）は原則 9 に反しうる。C（足りない部分のテストを書く fix スライスを足して `open` に書く）は、
    `open` が逸脱一覧の行が残る部分実装を直すスライスを指すもので、実装 PR に範囲外のスライス追加が混ざる。
  - 実装し直すときの材料（指示ではなく、#559 以後に分かっていること）: EMB-AT-01 は、embed-host-example（`done`、PR #569）の
    `tests/embed_host_example.rs` が compile→link→run の public example を確かめる（同スライスの実装範囲 4 で、本スライスが EMB-AT-01 の行を作るときに
    紐づける材料とした）。これが範囲を覆うかを実装範囲 2 の基準で見る。#559 のレビュー 1 周目の機械的な指摘（EMB-AT-17 の `open` に
    `fix-cli-repl-compile-diagnostics`、EMB-AT-13 の `tests` に `src/embedding.rs` の 2 つのテスト）と、#559 で `tests = []` にした EMB-AT-05・16 も、
    同じ基準で見直す。
  - **決定記録（判断役が選択（PR #572）、Q1=A）:** 実装範囲 2 の基準（`tests` には範囲を全体として確かめるテストだけを置く）は本小節だけに置き、§19.2（目標の章）には
    足さない。phase-gates-b・c は、それぞれの設計のときに同じ基準を小節に書く。理由: `blocked` を解く根拠は回答箱 #492 の kamonabe のコメント（#560 の進め方 A）だけで
    （loop-guard §4.3）、進め方 A は「全受入 ID の行を同じ基準で見直すことを小節に足す」なので、解除の PR の差分を回答の範囲に留めれば根拠と差分が 1 対 1 で
    対応し、あとから検証できる（原則 9）。§19.2 は `tests` を「満たすテスト」、「満たした」を「`tests` が空でなく `open` が空」と定め、§19.4 は中身の判定を
    レビュー役が見るとしており、範囲の一部しか確かめないテストが「満たすテスト」でないことは今の文言から読める（#559 の Q1=A もこの文言を根拠にした）。
    #559 で起きたのは定義の欠落ではなく基準を全行に当てなかったことで、実装範囲 2 と PGT-AT-04 への追記で直る（原則 8）。採らなかった B（§19.2 にも 1 文足し、
    b・c にも当たる形にする）は、b・c で基準が抜ける余地を減らす利点はあるが、回答の範囲を越えて目標の章を変える差分が `blocked` の解除の PR に混ざり、
    解除の根拠が回答だけでなくなる。b・c の設計で §19.2 の文言では足りないと分かれば、そのときの設計 PR か整合点検のずれとして目標の章を直す。
- **2 回目の blocked の解除と実装し直し（issue #574、回答箱 #492 の kamonabe の判断 A: https://github.com/kamonabe1927/Tsumugi/issues/492#issuecomment-7250907757 ）:**
  実装し直した実装 PR #573 の審査（manifesto-gate 7f58375）が、`docs/phase-gates.toml` の EMB-AT-07（embedding-api §15「InternalFailure以外のterminal後はframe cleanで
  commit/rollback規則どおり再利用可、InternalFailureだけpoison」）の行を原則 9 の疑いとし、#573 を閉じて本スライスを `blocked` にした（issue #574）。紐づけた 4 テスト
  （`src/embedding.rs` の `e4_runtime_error_does_not_poison`・`e4_internal_failure_poisons_and_blocks_reuse`・`e5_pre_run_cancel_does_not_poison`・`run_reuses_context_bindings`）は
  poison の有無と次の実行が Completed になることだけを確かめ、呼び出しや handler の途中で失敗したあとの frame の復元（§10 規則 3）と、commit/rollback 規則どおりの
  再利用を確かめない。行の `note` は範囲を「再利用と poison」に絞っていたが、その根拠は spec に無かった。kamonabe は進め方 A を選んだ: EMB-AT-07 を `tests = []` にし、
  確かめていない部分（frame clean・commit/rollback 規則どおりの再利用）を `note` に書いて実装し直す。あわせて、実装範囲 2 と PGT-AT-04 に「対応表は受入 ID の原文を
  要素ごとに分け、テストの無い要素が残れば `tests = []`」「Phase の範囲を絞ってよいのは原文が『Phase N で』と分けて書いているときだけ」を足す。足りない部分を
  確かめるテストのスライスを足すこと（進め方 B）は今回は行わない。これを実装範囲 2 と PGT-AT-04 に書き、`blocked` を解いて `ready` に戻した。範囲・範囲外・受入 ID の数は変えない。
  - **決定記録（判断役が選択（PR #573、閉）、Q1=A）:** EMB-AT-08 を `tests = []` にし、紐づけていた 3 テスト（`src/embedding.rs` の `e4_runtime_error_rolls_back_language_state`・
    `e4_completed_commits_language_state`・`e4_caught_error_then_completed_commits`）の名前と、確かめていない部分（List/Dict の書き換え・captured cell・function・module marker の
    rollback ほか）を `note` に書いて残りに数える。理由: §10 規則 5・§14 の E4 の完了条件・§15 の EMB-AT-08 はどれも全 language-state を対象にし、3 テストは top-level の
    `let` binding の見え方しか確かめない。範囲を binding に絞る根拠は spec に無い（原則 9）。#573 は閉じたので、この記録は本 PR で小節に移した。
  - **決定記録（判断役が選択（PR #580）、Q1=A）:** 実装範囲 2 の「原文が『Phase N で』と分けて書いているとき」には、受入 ID の原文そのものが Phase ごとの部分を
    書き分けているときだけを数える。「Phase N で」の文言と、原文がその Phase の見出しの下で部分を名指ししているもの（threat-model §11 の「TM-AT-12（host部分）」）を数え、
    表の Phase の列だけでは絞らない。理由: threat-model §11 は「TM-AT-12（host部分）」を Phase 0 の見出しの下、「TM-AT-12（engine部分）」を Phase 1 の見出しの下に別の項目として
    書いており、これは実装者の読みで範囲を切るのではなく原文の書き分けに従うもので、EMB-AT-07 の形（根拠の無い範囲の切り方）に当たらない（原則 9）。ロードマップの Phase 0 の
    完了 gate 列（「TM-AT-12（host 部分）」）と §19.2（部分がある ID は `id` を `TM-AT-12` にし、部分を `note` に書く）とも一貫する。絞った行は根拠の原文の箇所を対応表に引く
    （PGT-AT-04）ので、レビュー役が原文と突き合わせて確かめられる。採らなかった B（文字どおり「Phase N で」の文言だけを数える）は、threat-model §11 が Phase 1 に置く engine 部分を
    Phase 0 の gate に数え、正本（threat-model §11・ロードマップの完了 gate 列・§19.2）と一覧が食い違う（Phase 1 の「TM-AT-20（context部分）」「TM-AT-23（error部分）」も同じ形）。
    C（表の Phase の列も数える）は、列がどの部分がどの Phase かを言わず読み分けが推測になり、確かめていない条件を「満たした」に数えうるので、原則 9・「現在地の扱い」に反しうるとして外した。
  - 実装し直すときの材料（指示ではなく、#573 で分かっていること）: Phase 0・1 の受入 ID のうち、原文が Phase ごとに分けて書いているのは embedding-api §15 の
    EMB-AT-05（「Phase 2で」import）・EMB-AT-09・EMB-AT-13（「Phase 1で」「Phase 2で」）と、threat-model §11 の Phase 0 の見出しの下の「TM-AT-12（host部分）」である。
    EMB-AT-07・08・16・17 などは表の Phase の列（`1〜4`・`1/5` など）だけで、原文は分けていない。#573 で `tests` を残した行もすべて、要素ごとの対応表で見直す。

- **実装範囲**:
  1. `docs/phase-gates.toml` を作り、冒頭のコメントに §19.2 のフィールドの定義を置く。
  2. Phase 0・1 の行を置く。対象は[ロードマップ](roadmap.md)の「完了 gate」列の Phase 0（[脅威モデル](threat-model.md) §11 Phase 0、TM-AT-07・TM-AT-12 の host 部分）と
     Phase 1（[組み込みAPI仕様](embedding-api.md) 第14〜15節 E1〜E6・E8a、EMB-AT-01〜09・13・15〜17）で、§19.2 のとおり受入 ID に開く。
     各行の `tests` は、既存のテストを `grep` で受入 ID・テスト名から探して紐づけ、見つからなければ `[]` にする。
     逸脱一覧に行が残る ID は、その行を直すスライスを `open` に書く（直すスライスが無ければ `open` を空にし、`note` に逸脱一覧の行を指す）。
     `tests` に置くのは、受入 ID の Phase の範囲（その Phase の完了 gate が求める部分）を全体として確かめるテストだけにする。範囲を覆う既存テストを探して
     `tests` に足し、それでも覆えない部分が残る ID は `tests = []` にして、部分を確かめるテストの名前と確かめていない部分を `note` に書く（残りに数える）。
     この基準は Phase 0・1 の全行（`[[gate]]` のすべての受入 ID）に同じく当て、行ごとに範囲を覆うかを実装 PR の本文の対応表（PGT-AT-04）に書く。
     対応表では受入 ID の原文を要素ごとに分け、要素ごとに確かめるテストを書く。テストの無い要素が 1 つでも残る ID は `tests = []` にする。
     受入 ID の範囲を原文より絞ってよいのは、原文が「Phase N で」と分けて書いているときだけで、そのときは Phase 0・1 に当たる部分だけを要素に分ける
     （threat-model §11 の Phase 0 の見出しの下の「TM-AT-12（host部分）」のように、原文がその Phase の部分を名指ししているときも同じに扱う）。表の Phase の列（`1〜4`・`1/2` など）だけでは絞らない。
  3. `tests/phase_gates_contract.rs` を足し、§19.3 の 1〜4 を確かめる。TOML の部分集合パーサは `tests/slices_contract.rs` から
     `tests/support/toml_subset.rs` へ移し、両方のテストから `#[path = "support/toml_subset.rs"] mod toml_subset;` で取り込む（`[[slice]]` 以外の表名 `[[gate]]`・`[[unnumbered]]` も読めるようにする。
     読める書き方の範囲は変えず、部分集合の外は今までどおり失敗させる）。`slices_contract.rs` の検査の中身は変えない。
  4. ロードマップのマイルストーン表の Phase 0・1 の「完了 gate」列から `docs/phase-gates.toml` を参照させる。
  5. 本書の逸脱一覧の §19 の行を、Phase 2〜7 の行がまだ無いことだけを書く形に直す。
- **範囲外**: Phase 2〜7 の行（phase-gates-b・c）。§19.4 の各項目。手順書 §6.2 の 6・§9・§9.1 の文言（issue #547 の設計 PR で先に入れる）。
  受入 ID の採番が無い条件に新しく ID を振ること（各 spec の設計で行う。ここでは `[[unnumbered]]` に置くだけ）。
- **受入基準（phase-gates-a）**:
  - **PGT-AT-01**（形）: `[[gate]]`・`[[unnumbered]]` の必須フィールドの欠け・`phase` の範囲外・`source` の見出しの不在と、`[[gate]]` の同じ `phase` と `id` の組の重複・
    見出しの節に `id` が現れないことを、それぞれ検査が失敗として報告する。確かめ方: 実装 PR で各種類の壊れた行を一時的に足して失敗を確かめ、
    結果を PR 本文に書く（`slices_contract.rs` の `subset_parser_rejects_unsupported_forms` と同じく、パーサの拒否はテストに持つ）。
  - **PGT-AT-02**（テストの紐づけ）: `tests` の項目のパスが `tests/` か `src/` の下の `.rs` でない・ファイルが無い・`fn <関数名>` が無い・`open` の id が `slices.toml` に無いか `done` で
    あることを、検査が失敗として報告する。確かめ方: PGT-AT-01 と同じ。
  - **PGT-AT-03**（数）: `cargo test --test phase_gates_contract -- --nocapture` が Phase 0〜7 の 8 行（Phase 2〜7 は `一覧なし`）を出し、
    数によって失敗しない。確かめ方: 出力を実装 PR の本文に貼る。
  - **PGT-AT-04**（Phase 0・1 の行）: ロードマップの Phase 0・1 の「完了 gate」列に挙がる受入 ID がすべて一覧にあり、受入 ID の無い条件は
    `[[unnumbered]]` にある。`tests` が空でない `[[gate]]` の行は、紐づけたテストが受入 ID の Phase の範囲を全体として確かめる（実装範囲 2 の基準）。
    対応表は受入 ID の原文を要素ごとに分けたもので、テストの無い要素が残る行は `tests = []` である。範囲を原文より絞った行は、絞る根拠になる原文の
    「Phase N で」の箇所（または Phase の部分を名指しした箇所）を対応表に引く。
    `cargo test`（`slices_contract` を含む）がすべて通る。確かめ方: 列と一覧の対応表（行ごとに、原文の要素、要素ごとに紐づけたテスト、テストの無い要素）を
    実装 PR の本文に書き、レビュー役が受入 ID の原文と突き合わせて見る。
- **想定の変更規模**: `src/` の差分は 0 行。テストは `tests/phase_gates_contract.rs` +200〜350 行と、パーサの移動（`tests/slices_contract.rs` −160 行程度・
  `tests/support/toml_subset.rs` +170 行程度）。`docs/phase-gates.toml` は Phase 0・1 で 25〜40 行のエントリ。触る仕組みは文書の契約テスト 1 つ、
  受入基準は 4 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。言語の挙動・課金・監査を変えないので、§14.1 の tree と VM の規則は当たらない。
- **触る trust boundary と脅威**: 該当なし。文書とテストだけを足し、[脅威モデル](threat-model.md) §6 の B1〜B6 のどの境界の実行時の挙動も変えない。

### robustness-seed-a 実装スライス（頑健性テストのシードを環境変数で渡せるようにし、生成器を広げる）

issue #548 を受け入れて足した。目標は §5.4。issue #548 の 3 つの依頼のうち、1（生成器を広げる）と 2（シード）を本スライスに置き、
3（Rust の host から組み込む例）は[組み込みAPI仕様](embedding-api.md)の embed-host-example に分ける（触る仕組みが別で、受入基準も別の spec の EMB-AT-01 に結びつくため）。

| スライス | 範囲 |
|---|---|
| robustness-seed-a（本節） | `TSUMUGI_FUZZ_SEED`、生成器の builtin の表と registry の突き合わせ、closure の形、回帰ケースの置き場、朝の点検の手順 |
| robustness-seed-b（`todo`） | §6.7 のフェーズが終わってから入れる範囲（下の「範囲外」の 1〜3） |

割り方の理由: issue #548 は「VM パリティのフェーズ（手順書 §6.7）で揃えた範囲を入れる」としている。設計の時点（2026-11-28）で `tests/vm_parity.rs` の既知の差分一覧には
KD-2・KD-3（`for` の反復の peak heap）・KD-4（REPL の error の入力の fuel）・KD-5（監査の `HeapBytes`）が残り、VM の audit の slice fuel（audit-vm-slice-fuel-a・b）も終わっていない。
値・error・出力の軸ではすでに差が無いので、本スライスはその軸の範囲だけを広げ、fuel・カウンタ・heap・監査の軸と REPL は b に送る。

- **実装範囲**（`tests/random_input_robustness.rs` と手順書・朝の点検のスキル。`src/` は変えない）:
  1. **シード**: §5.4 の「シード」のとおり `TSUMUGI_FUZZ_SEED` を読む。無いときの各テストのシードは今の定数のまま（`0x5052_4F47_5241_4D53` ほか）で、生成器を広げても
     この 3 つの定数は変えない。あるときは「元のシード XOR そのテストの定数」を使う（元のシードが 0 になる組み合わせは `Rng::new` の今の扱いのまま 1 にする）。
     失敗のメッセージの先頭に `seed=<元のシード、無ければ fixed> test=<テスト名> case=<ラベル>` を出す。値が読めないときは理由を出して失敗する。
  2. **builtin の表**: `PURE_BUILTINS` に、`tsumugi::builtin_registry::PUBLIC_BUILTINS` のうち capability の要らないもので今無いもの（`lower`・`starts_with`・`ends_with`・`ceil`・`format_time`・`path_join`）を足す。
     `DENIED_CALLS` に、capability の要るもののうち今無いもの（`exit`・`append_file`・`read_lines`・`file_size`・`is_dir`・`is_file`・`path_exists`・`mkdir`・`remove`・`remove_dir`・`remove_tree`・`rename`・`args` のうち、stdout だけの grant で
     拒否になるもの。拒否にならないものは理由を付けて除外の表に置く）を足す。`print` と、生成器が別の形で出すもの（`map`・`filter`・`each` など、今の表にあるもの）はそのまま。
     PUBLIC_BUILTINS のどの名前も、`PURE_BUILTINS`・`DENIED_CALLS`・除外の表（理由付き）のどれか 1 つにだけあることを確かめるテストを足す（builtin を足したときの入れ漏れを止める）。
  3. **closure の形**: 生成器の文と式に、closure を返す関数（`fn mk(p) return fn(q) p + q end end` の形の呼び出し）、外側の変数を capture したまま後で呼ぶ closure、
     List・Dict に入れた関数値の呼び出し（`[f, g][0](a)`・`d["k"](a)` の形）を足す。入れ子は今の深さの上限（文 3・式 3）の中に収め、
     [脅威モデル](threat-model.md)の逸脱一覧にある closure の capture の連鎖（fix-closure-capture-chain-stack）と callback を通る再帰（fix-vm-callback-recursion-stack）に届く長さの連鎖・再帰は作らない（§5.4 の「生成器の範囲」）。〔注: callback を通る再帰は audit-vm-slice-fuel-b1（#597）で解消し、fix-vm-callback-recursion-stack は loop:drift #610 の D-162 で取り除いた。今の逸脱一覧に残るのは closure の capture の連鎖だけである〕
  4. **回帰ケース**: 固定の回帰ケースの表（ラベルと入力の文字列。ラベルは `D-N` かシードとケース番号）と、表の全件を `check_case` に通すテストを足す。
     今ある `known_divergence_step_limit_line_after_caught_error`（issue #393）はこの表に移してよい。表の各行は期待を持つ。「一致」（tree と VM が一致し panic しない）と「既知の失敗」（失敗の kind と、tree と VM のどちらがどう違うか）の 2 種類である。
     「既知の失敗」の行は、その失敗が今も同じ形で起きることを確かめる。失敗しなくなったらテストを落とす（`tests/vm_parity.rs` の `KNOWN_DIFFS` の「差の出ない項目」と同じ）。
     host を落とす abort は表で受けられないので、`#[ignore]` のテストにして逸脱一覧の行から指す。
  - **決定記録（判断役が選択（PR #567）、Q1=A）:** 朝の点検で変わるシードの失敗が見つかったら、その `D-N` を扱う[開発ループ手順書](loop-runbook.md) §12.3 のずれの修正の PR で、
    入力を回帰ケースの表に「既知の失敗」として足す。直すスライスがその期待を「一致」に変える。
    理由: §12.3 の流入の弁では、`すり抜け` の印が無い `D-N` は fix のスライスにならず逸脱一覧に留まる。§5.4 のとおり、生成器を変えるとシードとケース番号からは入力を作り直せない。
    このため、入力がテストに残るのはこの形だけである（[マニフェスト](manifesto.md)原則 9 の再現可能な検証）。直ったことも CI で分かり、tree が規範のまま差を一覧で持つ（原則 5）。
    §12.3 の「この PR では実装を変えない」には当たらない（`src/` を変えず、`tests/` の表に行を足すだけ）。abort を `#[ignore]` にして逸脱一覧から指すのは、CI を落とさずに未達を隠さない形である（原則 1・6）。
    採らなかった案:
    - B（直す実装 PR で「一致」として足す）: 直されないかぎり、入力が `D-N` と逸脱一覧の文章にしか残らない。
    - C（朝の点検の回が `#[ignore]` のテストを足す PR を出す）: 手順書 §12 の「見つけて記録するだけで、直さない」という分担を変える。A で同じ入力が残るので、分担を変える理由が無い（原則 8）。
  5. **ケース数と時間**: `PROGRAM_CASES`・`TOKEN_CASES`・`MUTATIONS_PER_FIXTURE` は変えない。実装 PR の本文に、3 OS の CI の `random_input_robustness` の実行時間を main の直近の値と並べて書く（§5.4 の「時間」）。
  6. **朝の点検**: [開発ループ手順書](loop-runbook.md) §12.1 に「変わるシードの頑健性テスト（毎回）」の項目を足し、`.claude/skills/loop-morning/SKILL.md` の手順に同じ 1 行を足す。
     内容は §5.4 の「変わるシードで走らせる場所」のとおり（`TSUMUGI_FUZZ_SEED=<JST の YYYYMMDD> cargo test --test random_input_robustness` を CI と同じ debug build で 1 回走らせ、失敗は `D-N` に書く）。あわせて手順書 §12.3 に、その `D-N` を扱うずれの修正の PR が入力を回帰ケースの表に「既知の失敗」として足すことを 1 行足す（4 の決定記録）。
- **範囲外**（robustness-seed-b 以降）:
  1. fuel・budget の各カウンタ・heap の軸の比較（KD-2〜KD-4 が残るあいだは、生成した入力で同じ原因の差が出て一覧の外の失敗になる）。
  2. 監査付き実行（sink を付けた `Engine::run_audited`）と REPL の入力の列（KD-4・KD-5、audit-vm-slice-fuel-a・b、audit-vm-block-end-boundary）。
  3. host function の呼び出し（VM に host function を呼ぶ経路が無い。[組み込みAPI仕様](embedding-api.md)の逸脱一覧の `HostFunctionsWithExperimentalBackend` の行）。
  4. §5.2 の cargo-fuzz の target、`.github/` の workflow の変更、長時間の fuzz ジョブ。
- **受入基準（robustness-seed-a）**:
  - **RSD-AT-01**（シードが無いとき）: `TSUMUGI_FUZZ_SEED` が無いとき、各テストのシードは今の 3 つの定数のままで、同じ入力の列を 2 回作ると一致する。確かめ方: `generators_are_deterministic` を
    広げた生成器（ProgramGen を含む）にも当てる。実装 PR の本文に「シードの定数は変えず、入力は生成器を広げた分だけ変わった」ことを書く。
  - **RSD-AT-02**（シードがあるとき）: `TSUMUGI_FUZZ_SEED` に 10 進と 16 進の同じ値を渡すと同じ入力の列になり、違う値では違う列になり、読めない値（`abc`・空文字列・`u64` を超える値）ではテストが理由を出して失敗する。
    失敗のメッセージにシード・テスト名・ケース番号が出る。確かめ方: 環境変数の文字列を受けてシードを返す関数を unit test で確かめ、実装 PR で `TSUMUGI_FUZZ_SEED=20261128` と `=0x1352908` で 1 回ずつ走らせた結果を本文に書く。
  - **RSD-AT-03**（builtin の表）: `PUBLIC_BUILTINS` のどの名前も 3 つの表のどれか 1 つにだけある。確かめ方: 足すテスト。実装 PR で表から 1 つ消して失敗することを確かめ、本文に書く。
  - **RSD-AT-04**（広げた生成器で tree と VM が一致）: 広げた生成器で `random_valid_programs_never_panic_and_engines_agree`・`random_token_sequences_never_panic_and_engines_agree`・`mutated_fixtures_never_panic_and_engines_agree` と回帰ケースのテストが
    `cargo test` で通る（[開発ループ手順書](loop-runbook.md) §14.1 の tree と VM の差分テストへの追加に当たる）。生成した入力に closure を返す関数と List・Dict に入れた関数値の呼び出しが現れる。確かめ方: 生成した 600 ケースのうちそれぞれの形を含むケースの数を数えるテスト。
    広げた結果、tree と VM の差か panic が出たら、推測で生成器から外さずに止まって報告する（§5.4 の「生成器の範囲」に当たる既知の差かどうかの判断が要るため）。
  - **RSD-AT-05**（朝の点検）: 手順書 §12.1 と loop-morning のスキルに 6 の 1 行がある。確かめ方: レビュー役が差分を読む。
- **想定の変更規模**: `src/` の差分は 0 行。`tests/random_input_robustness.rs` +150〜250 行。手順書・スキルの各数行。触る仕組みは頑健性テスト 1 つ、受入基準は 5 項目で、
  [開発ループ手順書](loop-runbook.md) §14.1 に収まる。言語の挙動・課金・監査を変えないが、tree と VM に同じ入力を流すテストなので §14.1 の差分テストの規則には沿う。
- **触る trust boundary と脅威**: B1（lexer/parser/linker の入力検証境界）に、生成した入力を通すテストを足す。TM-007・TM-015・TM-017 に対して、TM-AT-07（深さの境界が構造化 error）・TM-AT-15（panic で host が落ちない）・
  TM-AT-17（tree と VM の一致）を、生成した入力の範囲で確かめる（RSD-AT-04）。実行時の境界の挙動は変えない。capability は stdout だけを grant する（B2 の明示の付与のまま）。

### phase0-tm-at-12-gate 実装スライス（Phase 0 の gate の TM-AT-12〔host 部分〕の行を、文書の記述を確かめる契約テストで満たす）

週次計画 #707 の P-1（「まだ無いスライス」の TM-AT-12 の行を満たす、または扱いを決めるスライス。#709 で `todo` に切った）から設計した。目標は §19 と
[脅威モデル](threat-model.md) §11 Phase 0 の「**TM-AT-12（host部分）:** dependency lock、review、OS隔離がTsumugi保証外のhost責任として明記される。」である。
`docs/phase-gates.toml` の Phase 0 の TM-AT-12 の行は `tests = []` で `open` も無く、`note` が host 部分を「文書の項目でテストの対象外」としている。
§19.2 の「満たした」は「`tests` が空でなく `open` が空」なので、この行は今の書き方のままでは満たした側に数えられる道が無く、Phase 0 の残りが 0 にならない。
本スライスは、設計 PR #716 で判断役が選んだ形（Q1=A・Q2=B・Q3=B。下の決定記録）で行を満たす。

- **受入 ID の原文の要素**（phase-gates-a の実装範囲 2 と同じく、原文を要素ごとに分ける。原文は Phase 0 の見出しの下で「host部分」と名指ししているので、
  範囲を host 部分に絞ってよい〔phase-gates-a の決定記録（判断役が選択（PR #580）、Q1=A）〕）:
  - (a) dependency lock が host 責任として明記される
  - (b) review が host 責任として明記される
  - (c) OS 隔離が host 責任として明記される
  - (d) (a)〜(c) が Tsumugi の保証外として明記される
- **実装範囲**:
  1. `tests/threat_model_traceability.rs` に、`docs/threat-model.md` を読んで要素 (a)〜(d) の記述が決まった節にあることを確かめるテスト
     `tm_at_12_host_part_is_stated_as_host_responsibility` を足す。要素ごとに、どの見出しの節のどの記述を見るかを固定し、1 つでも無ければ要素の名前と節を出して失敗する。
     見る箇所:
     - (a)・(b): §9「責任分界」の表の `supply chain` の行の host の列に `lockfile` と `review` がある。§10 の TM-012 の行の Mitigation に `lockfile/署名/reviewはhost責任` がある。
     - (c): §9 の表に足す `OS隔離` の行（実装範囲 3）の host の列が、§6 の最後の段落の組み合わせ（別process・非root・最小mount・cgroup または同等の CPU/memory 制限ほか）を書いている
       （行の有無と、host の列の `別process`・`cgroup` の語を見る）。
     - (d): §8「保証しない性質」の番号付きの項目に `Tsumugiだけで敵対的codeを完全隔離すること` と、`dependency` を含む項目（今の 7）がある。§6 の本文に `Tsumugi単体はsecurity boundaryではない` がある。§9 の `OS隔離` の行の Tsumugi の列に `security boundaryではない` がある。
     表の行は、先頭のセルの文字列で探す（行の順番や列の位置の変化で黙って通らないよう、ヘッダの列名 `host`・`Tsumugi` で列を決める）。
  2. 同じファイルの対応表 `TABLE` の TM-AT-12 の行に、1 のテストを足す。`Coverage` は `Partial` のままにし、理由の文を「host 部分（Phase 0）は 1 のテストが文書の記述を確かめる。
     engine 部分（Phase 1）を原文の要素ごとに突き合わせたかは本スライスの範囲外」の趣旨に直す（engine 部分の 4 つのテストは変えない）。
  3. [脅威モデル](threat-model.md) §9 の表の `supply chain` の行の後ろに、`OS隔離` の行を 1 行足す（Q3=B）。中身は §6（B6 の行と最後の段落）・§8 の 1 の原文が既に定める分担
     （OS 隔離は Tsumugi の保証外で、host が併用する。§11 の TM-AT-12〔host部分〕）を表の形に書いたもので、各列は §6・§8 の 1 に既にある語の範囲で書き、
     新しい保証・非保証・host の義務を足さない:
     `| OS隔離 | 敵対的scriptは別process、非root、最小mount、cgroupまたは同等のCPU/memory制限、OS deadline、必要ならnetwork namespaceと組み合わせる（§6） | sandbox、path check、step limit、capability modelはdefense-in-depthであり、security boundaryではない（§6・§8の1） | 敵対的scriptに対する強制的なCPU、memory、process、filesystemのsecurity boundaryになり得る（§6のB6） |`
     threat-model の「最終更新」を実装の日付にする。
  4. `docs/phase-gates.toml` の Phase 0 の TM-AT-12 の行の `tests` に 1 のテストを置き、`note` を「host 部分（dependency lock・review・OS 隔離が Tsumugi 保証外の host 責任と明記されること）を、
     threat-model の §6・§8・§9・§10 の記述を確かめる契約テストで満たす。engine 部分は Phase 1 の節にあり、対応は tests/threat_model_traceability.rs」の趣旨に直す。`open` は置かない。
  - 本書 §19.2 の TM-AT-12 の行の決定記録（Q2=B）は設計 PR #716 で置いた。実装では §19.2・§19.3 を変えない。
- **範囲外**:
  - TM-AT-12 の engine 部分（threat-model §11 Phase 1）の要素ごとの突き合わせと、Phase 1 の gate に TM-AT-12 の行を足すかどうか（ロードマップの Phase 1 の「完了 gate」列は embedding-api だけを挙げる）。
  - Phase 0 の `[[unnumbered]]` の 2 行（「release documentation から参照できる」「孤立 ID がない」）と、それに受入 ID を振ること。`SECURITY.md`・`README` の文言。
  - threat-model §12 の「OS隔離guideの完了は別途必要」の OS 隔離 guide（文書が無い。本スライスは責任分界の明記だけを扱い、guide を作らない）。
  - TM-AT-07 の行（fix-closure-capture-chain-stack が `open`）。Phase 2〜7 の行（phase-gates-b・c）。
  - 「文書の記述を求める行は語を確かめる契約テストで満たす」を §19.2 の一般の規則にすること（Q2=B）。phase-gates-b・c の行は各設計で決める。b・c の設計で同種の行
    （「明記される」など文書の記述を求める行）が実際に出たら、§19.2 の TM-AT-12 の決定記録を根拠にその設計 PR で一般化できる。
  - 文書の記述の中身が正しいか（host 責任の分け方そのもの）の判定。テストは記述があることだけを見る。分け方の変更は threat-model §13 の変更管理による。
  - 探し方の限界: テストは決まった節の決まった語を文字列で探す。別の言い回しで同じことを書いた箇所や、§9 以外の節の記述は見ない。語を消すと失敗するが、語を残したまま意味を変える書き換えは検出しない（レビュー役が差分を読む）。
- **受入基準（phase0-tm-at-12-gate）**:
  - **TMG-AT-01**（要素ごとの記述の検査）: `tm_at_12_host_part_is_stated_as_host_responsibility` が実装範囲 3 の行を足したあとの文書で通り、要素 (a)〜(d) の見る箇所の
    語を 1 つずつ一時的に消すと、そのたびにその要素の名前を出して失敗する。確かめ方: 実装 PR で見る箇所ごとに一時的に消して失敗を確かめ、結果（消した箇所と失敗の文）を PR 本文に書く
    （phase-gates-a の PGT-AT-01 と同じ確かめ方）。レビュー役は、実装範囲 3 で §9 に足した行の各列が §6・§8 の 1 にある語の範囲に収まり、新しい保証・非保証・host の義務を足していないこと
    （threat-model §13 の「責任分界の変更」に当たらず、既存の分担の書き直しであること）を、§6・§8・§11 の原文と突き合わせて確かめる（PR #716 の Q3=B の「設計で守ること」）。
  - **TMG-AT-02**（gate の行）: `docs/phase-gates.toml` の Phase 0 の TM-AT-12 の行の `tests` が 1 のテストだけで、`open` が無い。`cargo test --test phase_gates_contract -- --nocapture` の
    Phase 0 の行の「満たした」が実装前（設計時点 `満たした 0 / 全 2`）より 1 増え、`phase_gates_follow_field_definitions` が通る。確かめ方: 実装前後の出力を PR 本文に貼る。
    PR 本文に、要素 (a)〜(d) ごとに見る箇所（節と語）を並べた対応表を書き、レビュー役が threat-model §11 の原文と突き合わせる（phase-gates-a の PGT-AT-04 と同じ形）。
  - **TMG-AT-03**（対応表と既存テスト）: `tests/threat_model_traceability.rs` の `table_lists_every_acceptance_id_in_section_11_exactly_once`・`every_listed_test_exists` と、
    `cargo test`（`slices_contract`・`phase_gates_contract` を含む）がすべて通る。対応表の TM-AT-12 の行に 1 のテストがあり、理由の文が「テストの対象外」を含まない。確かめ方: CI と差分。
- **想定の変更規模**: `src/` の差分は 0 行。`tests/threat_model_traceability.rs` +60〜120 行（表のセルを列名で読む小さな関数と、要素ごとの検査）。`docs/phase-gates.toml` 1 行の書き換え、
  `docs/threat-model.md` §9 の表に 1 行。触る仕組みは文書の契約テスト 1 つ、受入基準は 3 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
  言語の挙動・課金・監査を変えないので、§14.1 の tree と VM の規則は当たらない。
- **触る trust boundary と脅威**: 実行時の境界の挙動はどれも変えない（`src/` の差分 0）。文書の側では、OS 隔離（B6。process/container/OS の境界）を Tsumugi の保証外として host が併用することと、TM-012（改竄 import・依存 crate・
  host adapter の更新。受入 TM-AT-12）の host の責任（lockfile・review）が明記されていることを、TMG-AT-01 で確かめる。§9 に足す行（Q3=B）は §6・§8 の 1 の語の範囲で書いた既存の分担の書き直しで、
  保証を緩めず責任分界を変えない（threat-model §13 の変更管理に当たる「責任分界の変更」ではない）。
- **設計時点の事実**（main ef3cb1c）:
  - `docs/phase-gates.toml:40-45` の TM-AT-12 の行は `tests = []`、`open` 無し、`note` が host 部分を「文書の項目でテストの対象外」とする。
    `cargo test --test phase_gates_contract -- --nocapture` の出力は `Phase 0: 満たした 0 / 全 2（残り 2。ID 未採番 2）`（TM-AT-07 は `open` に fix-closure-capture-chain-stack〔`todo`〕がある）。
  - `tests/phase_gates_contract.rs` の §19.3 の 3 の検査（`check_test`）は、`tests` の項目が `tests/` か `src/` の下の `.rs` で `fn <関数名>` を含むことだけを見る。
    `tests/threat_model_traceability.rs` に足すテストはこれを満たす。数の出力（`print_counts`）は数で失敗しない（`phase_gates_follow_field_definitions`）ので、満たした数が増えても既存テストの期待値は変わらない。
    `pgt_at_01_shape_violations_are_reported`・`pgt_at_02_test_and_open_links_are_checked`・`counts_distinguish_satisfied_open_and_empty` は埋め込みの文字列を使い、`docs/phase-gates.toml` を読まないので変わらない。
  - `tests/threat_model_traceability.rs` の TM-AT-12 の行（`TABLE` の Phase 0 の 2 行目）は `Coverage::Partial`（理由: host 部分は文書の項目でテストの対象外）で、engine 部分の 4 テスト
    （`src/embedding.rs` の `compile_produces_source_hash_over_raw_bytes` ほか）を挙げる。`every_listed_test_exists` は `Partial` に「テストが空でない・理由が空でない」を求めるので、
    実装範囲 2 で `Partial` のままテストを 1 つ足しても通る。`ids_in_section_11` は §11 の TM-AT の ID だけを読み、§9 の表の行が増えても変わらない（`table_lists_every_acceptance_id_in_section_11_exactly_once` は変わらない）。
  - `tests/` で `docs/threat-model.md` を読むのは `tests/threat_model_traceability.rs`（§11）と、`tests/phase_gates_contract.rs`（`source` の見出し `Phase 0` の存在と、節の本文に `TM-AT-12` が現れること）だけである
    （`grep -rn "threat-model" tests/*.rs` で探した。ほかのファイルはコメントで名前を出すだけ）。§9 に行を足しても、Phase 0 の節の本文は変わらない。
  - `docs/threat-model.md` の今の記述: §6 の最後の段落（129 行）が「**Tsumugi単体はsecurity boundaryではない**。敵対的scriptは別process、非root、最小mount、cgroup…と組み合わせる」と書くが、
    組み合わせる主体（host）を書かない。§8 の 1（145 行）が「Tsumugiだけで敵対的codeを完全隔離すること」、7（151 行）が「host、audit backend、dependency、import source、外部serviceそのものの正当性」を保証しない性質に挙げる。
    §9 の表（156〜169 行）の `supply chain` の行の host の列が「lockfile、署名、review、更新」、§10 の TM-012 の行（188 行）の Mitigation が「lockfile/署名/reviewはhost責任」である。
    §9 の表には OS 隔離そのものの行が無く、CPU・memory・stack の行の host の列が「OS hard limitを設定」「process memory limit設定」「適切なthread/別process」、filesystem の行が mount・namespace の隔離を
    OS / container の列に置く。非 root・最小 mount・network namespace を host が構成することを書いた箇所は無い（Q3 の材料）。§12 の Phase 0 は「OS隔離guideの完了は別途必要」とするが、その guide の文書は無い。
  - 逸脱一覧との関係: threat-model の逸脱一覧に TM-012・TM-AT-12 の行は無く、照合済みの節にも入っていない（逸脱一覧の上の段落）。本スライスは逸脱一覧の行を足さず消さない。
    本書の逸脱一覧の §19 の行（Phase 2〜7 の行が無い）は変わらない。

- **決定記録（判断役が選択（PR #716）、Q1=A・Q2=B・Q3=B）:**
  - Q1=A（行の満たし方）: threat-model の決まった節の記述を要素 (a)〜(d) ごとに確かめる契約テストを `tests/threat_model_traceability.rs` に足し、行の `tests` に置く。§19.2 の形と §19.3 の検査は
    変えない。理由: threat-model §11 Phase 0 の原文が求めるのは文書に記述があることで、その記述を要素ごとに確かめる契約テストは原文の求める性質そのものの再現可能な裏付けになり、語が消えれば
    CI が落ちる（[マニフェスト](manifesto.md) 原則 9、「現在地の扱い」、優先順位の表「再現可能な検証」）。§19.2 の「満たした」と §19.3 の検査（`check_test` はパスと `fn <関数名>(` の有無だけを見る）を
    変えずに済み、phase-gates-a 実装範囲 2 の「原文を要素ごとに分け、テストの無い要素が残れば `tests = []`」をそのまま当てられる（原則 8）。テストが記述の有無だけを見て中身の正しさを見ないことは
    範囲外に書いたとおりで、§19.4 のレビュー役の確認と合わせて読む。採らなかった B（`phase-gates.toml` に文書の項目の種類を足し、見出しの実在で満たしたと数える）は、中身を確かめていない
    条件を満たしたに数えうるうえ（原則 9・「現在地の扱い」）、1 行のために一覧の形と検査を広げる（原則 8）。C（`tests = []` のまま残す）は、数え方は正直だが、原文の性質をテストで確かめられるのに
    確かめないままにする理由が無く、文書の語が消えても何も落ちない。
  - Q2=B（§19 への記録の範囲）: 決定記録は §19.2 に TM-AT-12 の行のものとして置き、一般の規則にしない。phase-gates-b・c の行は各設計で決める。理由: 一般化の根拠に挙げた
    「Phase 7 の VRO-AT など文書の性質を求める行は b・c でも出る見込み」を §17 の VRO-AT-01〜15 の原文で確かめると、CI・artifact・手順の再現・manifest などの動作や成果物を求める行で、
    「文書に明記される」形の行は見当たらなかった。裏付けが 1 例のまま一般の規則にすると、b・c で記述の有無より強い性質を求める行にも当てられ、確かめていない条件を満たしたに数える余地が
    生まれる（原則 9・「現在地の扱い」）。PR #572 の決定記録（基準を §19.2 に足さず、b・c の設計で足りないと分かったときに目標の章を直す）とも揃い、差分が小さい（原則 8）。
    #707 P-1 の完了の状態「判断で決まり、§19 に記録されている」は、行だけの決定記録でも満たす。採らなかった A（§19.2 に一般の規則として置く）は、同じ判断の繰り返しは減るが、
    一般化の根拠（b・c に同種の行が出ること）を原文で確かめられなかった。b・c の設計で同種の行が実際に出たら、この決定記録を根拠にその設計 PR で一般化できる。
  - Q3=B（OS 隔離の要素）: threat-model §9 の表に `OS隔離` の行を 1 行足し（実装範囲 3）、テストはその行を見る。理由: §6 の最後の段落は「敵対的scriptは別process、非root、最小mount、cgroup…と
    組み合わせる」と書くが主体を書かず、§9 の表に OS 隔離の行は無く、host の列にあるのは「OS hard limitを設定」「process memory limit設定」「適切なthread/別process」だけで、mount・namespace の
    隔離は OS / container の列にある。今の記述だけで要素 (c) を満たしたに数えるのは、確かめていない要素を満たしたに数えることになる（原則 9・「現在地の扱い」）。足す行は §6・§8 の 1・
    §11 の TM-AT-12（host部分）の原文が既に定める分担（OS 隔離は Tsumugi の保証外で host が併用する）を表の形に書いたもので、マニフェストの原則 3（言語内の制限を OS レベルの制限と
    組み合わせる）と「目指さないもの」（単体で敵対的コードを完全に隔離する sandbox）に沿い、保証を緩めず分担を動かさない。`docs/threat-model.md` は凍結ファイルではない。
    設計で守ること: 足す行の host・Tsumugi・OS の各列は §6・§8 の 1 に既にある語（別process・非root・最小mount・cgroup または同等の CPU/memory 制限・OS deadline・必要なら network namespace、
    defense-in-depth）の範囲で書き、新しい保証・非保証・host の義務を足さない（実装範囲 3・TMG-AT-01 のレビュー役の確認）。採らなかった A（今の記述で足りるとし threat-model を変えない）は、
    主体を書かない文と一部の行だけを見るテストで (c) を満たしたに数えうる（原則 9・「現在地の扱い」に反しうる）。

### phase-gates-b 実装スライス（Phase の完了 gate の一覧に Phase 2 の受入 ID とテストを載せる）

issue #547 を受け入れて足した §19 の一覧の 2 本目（phase-gates-a 小節の分け方の表）。目標は §19。phase-gates-a の小節は「b・c はスライスの大きさを a の結果（1 Phase あたりの行数）で見積もり直して設計する」とし、
`slices.toml` の phase-gates-b の見積もりは「大きければ設計で Phase ごとに分ける」としている。a の結果は Phase 0・1 で `[[gate]]` 15 行・`[[unnumbered]]` 8 行で、実装 PR は 2 度 `blocked` になった
（issue #560・#574。行ごとの要素の対応表の不足）。Phase 2 だけで `[[gate]]` が 32 行・`[[unnumbered]]` が 9 行になり（下の実装範囲 1。Phase 1 の 2 倍強）、Phase 3・4 は execution-control の受入 ID の無い節
（第3〜12・15・16節）を `[[unnumbered]]` に開く読み方を別に決める必要があるので、Phase ごとに分ける（判断役が選択（PR #831）、Q1=A。下の決定記録）。

| スライス | 範囲 |
|---|---|
| phase-gates-b（本節） | Phase 2 の行（Capability 第18〜19節 C1〜C10・Phase 2 の CAP-AT、Embedding E7・E8b） |
| phase-gates-b2（`todo`） | Phase 3・4 の行（execution-control 第3〜12・15・16節、EMB-AT-21・22 ほか） |
| phase-gates-c（`todo`） | Phase 5・6・7 の行（変えない） |

- **Phase 2 の gate の開き方**（[ロードマップ](roadmap.md)の Phase 2 の「完了 gate」列「Capability 第18〜19節 C1〜C10・Phase 2 CAP-AT、Embedding E7・E8b」を §19.2 のとおり受入 ID に開く）:
  - **Phase 2 の CAP-AT**: [Capability Model仕様](capability-model.md) §19 の表で Phase の列に 2 を含む 24 件（CAP-AT-01・02・03・04・05・06・09・10・11・12・13・14・16・18・19・20・21・22・23・24・26・27・28・29）。
    `source` は `{ doc = "docs/capability-model.md", section = "19. 受入基準" }`。
  - **C1〜C10**（Capability §18 の表の「完了条件」の列）: 受入 ID の無い文章なので、Phase 1 の E1〜E6 と同じく `[[unnumbered]]` に 1 slice 1 行で置く（`source` は `"18. 実装slice"`）。
    C2 の完了条件「AUD-049」は §20 が「単一catalogとCAP-AT-20を完了条件とする」と開くので、CAP-AT-20 は上の行に任せ、`[[unnumbered]]` には単一 catalog の条件を置く。
    C9 の完了条件「AUD-018」は Phase 1 の E8a と同じく EMB-AT-15 に開く（判断役が選択（PR #831）、Q3=A）。C9 の migration warning は descope 済み（§14.4）で行を置かない。`[[unnumbered]]` は C1〜C8・C10 の 9 行になる。
  - **E7**（[組み込みAPI仕様](embedding-api.md) §14 の表、完了条件「capability Phase 2基準」）: 完了条件は上の Phase 2 の CAP-AT そのものなので別の行を置かない。あわせて、E7 の内容の列
    （capability/import graph/Denied/Exited/HostError/host function接続）に当たり、原文が「Phase 2で」と書き分けている EMB-AT-05・09・13 の Phase 2 の部分を行にする（判断役が選択（PR #831）、Q2=A）。
  - **E8b**（完了条件「EMB-AT-10/11/16、CAP-AT-23〜26」）: EMB-AT-10・11・16 の行を置く（`source` は `"15. 受入基準"`）。CAP-AT-23〜26 は Capability の行で、CAP-AT-25（Phase の列は `N`）も E8b の完了条件が名指しするので Phase 2 の行に入れる。
  - 置かないもの: [脅威モデル](threat-model.md) §11 の Phase 2 の TM-AT（ロードマップの Phase 2 の列が threat-model を挙げない。phase0-tm-at-12-gate が Phase 1 の gate に TM-AT-12 の engine 部分を足さなかったのと同じ扱い。判断役が選択（PR #831）、Q4=A）、
    EMB-AT-14（ロードマップの Phase 2 の列・E7 と E8b の完了条件・embedding §16 の Phase 2 の段落が名指しせず、E7 の内容の列も secret の非表示を挙げない。原文は表の Phase の列が `1/2` だけで
    「Phase 2で」の書き分けが無い。Phase 1 の gate〔ロードマップの Phase 1 の列・embedding §16 の Phase 1〕も EMB-AT-14 を挙げない。判断役が選択（PR #831）、レビュー指摘 1 の Q1=A）。
- **実装範囲**:
  1. `docs/phase-gates.toml` に `# ── Phase 2（…）──` の見出しのコメントと、上の開き方の行（`[[gate]]` 32 行〔CAP-AT 25・EMB-AT-05・09・10・11・13・15・16〕、`[[unnumbered]]` 9 行）を足す。冒頭のフィールド定義と Phase 0・1 の行は変えない。
  2. 各行の `tests` と `open` は phase-gates-a 小節の実装範囲 2 と同じ基準で置く（`tests` には受入 ID の Phase 2 の範囲を全体として確かめるテストだけを置き、受入 ID の原文を要素ごとに分けて、テストの無い要素が 1 つでも残る ID は
     `tests = []` にして部分を確かめるテストの名前と確かめていない部分を `note` に書く。逸脱一覧に行が残る ID は、その行を直すスライスを `open` に書く。直すスライスが無ければ `open` を空にし、`note` に逸脱一覧の行を指す）。
     範囲を原文より絞ってよいのは、原文が「Phase N で」と分けて書いているときだけ（phase-gates-a の決定記録（判断役が選択（PR #580）、Q1=A））。設計時点で該当するのは CAP-AT-04・19・21（「Phase 3で」）・22（「Phase 6で」）・24（「Phase 6でも」）と、
     EMB-AT-05・09・13（「Phase 2で」の部分だけを要素に分ける）である。CAP-AT-09（`2/3`）・11（`2/7`）・EMB-AT-10（`2〜6`）・16（`1〜3`）は表の Phase の列だけなので絞らない。
     Phase 2 の EMB-AT-15 の行（Q3=A）は Phase 1 の EMB-AT-15 の行と同じ原文の全体（(a) 0 個〜(f) `ExecutionRequest.arguments` への転送）を範囲にして絞らず、要素の分け方と `tests`・`open` の置き方を Phase 1 の行
     （`docs/phase-gates.toml` の Phase 1 の EMB-AT-15 の行。設計時点は `open = ["cli-vm-engine-route"]`）と食い違わせない。実装の時点で Phase 1 の行が変わっていれば、それに揃える。
     capability-model §20 の AUD-018 の「`args()` は request snapshot だけを読み」の側は、C3 の `[[unnumbered]]`（ambient process read 0）と CAP-AT-27 の行が持つ。
     文書の記述を求める行（「明記される」の形）が出たら、§19.2 の TM-AT-12 の決定記録（PR #716、Q2=B）を根拠に一般化するかを判断の候補にして止まる（設計時点の Phase 2 の原文には見当たらない）。
  3. [ロードマップ](roadmap.md)のマイルストーン表の Phase 2 の「完了 gate」列を、Phase 0・1 と同じ形（「受入 ID の一覧とテストの対応は `docs/phase-gates.toml` の Phase 2（元の gate: …）」）に直す。元の gate の文章は残してよいが、残りの数は書かない（§19.1）。
  4. 本書の逸脱一覧の §19 の行を、Phase 3〜7 の行がまだ無いことだけを書く形に直す（延期先は Phase 3・4 が phase-gates-b2、Phase 5〜7 が phase-gates-c）。
- **範囲外**: Phase 3〜7 の行（phase-gates-b2・c）。§19.2・§19.3・`tests/phase_gates_contract.rs` の検査の中身（形は phase-gates-a で決まっている）。§19.4 の各項目。
  足りない要素を確かめるテストを書くこと（行は `tests = []` か `open` にして残りに数える。phase-gates-a の #574 の進め方 A と同じ）。受入 ID の無い条件に新しく ID を振ること。
  Capability・Embedding の逸脱一覧の行を足す・消すこと（行が残る ID を `open`・`note` で指すだけ）。
  探し方の限界: 開き方は、ロードマップの Phase 2 の列・Capability §18〜20・Embedding §14〜16 の文言を読んで決めた（Phase の列を目で数えた）。他の spec の受入 ID で Phase 2 を名乗るもの（threat-model §11 の Phase 2 ほか）は、列が挙げないので数えていない。
  EMB-AT-14（「fake secretがpublic error/Debugへ現れない」、Phase の列 `1/2`）は、ロードマップの Phase 1・2 の列、embedding §16 の Phase 1・Phase 2 の段落、E7・E8b の完了条件のどれも名指ししないので、Phase 1・2 のどちらの gate にも挙がらず、一覧に現れない（設計時点の main 43926a9 の `docs/phase-gates.toml` の Phase 1 の `[[gate]]` は EMB-AT-01〜09・13・15〜17 で、EMB-AT-14 の行は無い）。EMB-AT-14 をどの Phase の gate に入れるか（ロードマップの列を変えるか）は本スライスでは決めない。
- **受入基準（phase-gates-b）**:
  - **PGB-AT-01**（行の過不足）: `docs/phase-gates.toml` の Phase 2 の `[[gate]]` の `id` の集合が、上の開き方（CAP-AT 25 件・EMB-AT-05・09・10・11・13・15・16）と一致し、同じ `phase` と `id` の組が 1 行だけで、
    `[[unnumbered]]` が C1〜C8・C10 の完了条件の 9 行である。Phase 2 の EMB-AT-15 の行の `tests`・`open` が実装範囲 2 のとおり Phase 1 の行と食い違わない（Q3=A の設計で守ること）。各行の `source` の見出しが完全一致で存在し、`[[gate]]` の `id` がその節の本文に現れる。
    確かめ方: `cargo test --test phase_gates_contract`（§19.3 の 1〜3）と、PR 本文に開き方と行の対応（ロードマップの列の項目ごとに、置いた行の `id` または `[[unnumbered]]` の `note`）を書き、レビュー役が Capability §18〜20・Embedding §14〜16 の原文と突き合わせる。
  - **PGB-AT-02**（tests の基準）: `tests` が空でない Phase 2 の `[[gate]]` の行は、紐づけたテストが受入 ID の Phase 2 の範囲を全体として確かめる（実装範囲 2 の基準）。テストの無い要素が残る行は `tests = []` で、
    `note` に部分を確かめるテストの名前と確かめていない部分がある。範囲を原文より絞った行は、絞る根拠になる原文の「Phase N で」の箇所を対応表に引く。確かめ方: 行ごとの対応表
    （原文の要素、要素ごとに紐づけたテスト、テストの無い要素）を実装 PR の本文に書き、レビュー役が受入 ID の原文と突き合わせる（phase-gates-a の PGT-AT-04 と同じ形）。
  - **PGB-AT-03**（数）: `cargo test --test phase_gates_contract -- --nocapture` の Phase 2 の行が `一覧なし` でなく、`全` が PGB-AT-01 の `[[gate]]` の行数、`ID 未採番` が `[[unnumbered]]` の行数になる。Phase 0・1 の行は設計時点と同じで、
    Phase 3〜7 は `一覧なし` のまま。確かめ方: 実装前後の出力を PR 本文に貼る。
  - **PGB-AT-04**（参照と逸脱一覧）: ロードマップの Phase 2 の「完了 gate」列が `docs/phase-gates.toml` の Phase 2 を参照し、残りの数を書かない。本書の逸脱一覧の §19 の行が Phase 3〜7 の行の無いことだけを書く。
    `cargo test`（`slices_contract`・`phase_gates_contract` を含む）がすべて通る。確かめ方: 差分と CI。
- **想定の変更規模**: `src/` の差分は 0 行。`docs/phase-gates.toml` +250〜350 行（41 行のエントリ）、ロードマップ 1 行、本書の逸脱一覧 1 行。テストの変更は無い。触る仕組みは文書の契約テストの入力 1 つ、受入基準は 4 項目で、
  [開発ループ手順書](loop-runbook.md) §14.1 に収まる。行数より、41 行それぞれの要素の対応表（PGB-AT-02）が実装の手間の大半で、Phase 0・1（23 行）の 2 倍弱になる。言語の挙動・課金・監査を変えないので、§14.1 の tree と VM の規則は当たらない。
- **触る trust boundary と脅威**: 該当なし。文書だけを足し、[脅威モデル](threat-model.md) §6 の B1〜B6 のどの境界の実行時の挙動も変えない。一覧は capability（B2・B3 の境界）の受入 ID の現在地を数える観測で、
  確かめていない要素を「満たした」に数えないこと（PGB-AT-02）が、保証の範囲を過大に見せない守りになる（[マニフェスト](manifesto.md)原則 9、「現在地の扱い」）。
- **設計時点の事実**（main 43926a9。初めの設計 PR #831 は main bf4846e で書き、一時停止のあと閉じた〔[開発ループ手順書](loop-runbook.md) §6.6〕。出し直しの PR #842 で、下の各項を main 43926a9 で確かめ直した。
  bf4846e から 43926a9 までの `docs/phase-gates.toml` の差分は Phase 1 の EMB-AT-08 の行の `note` 1 行だけで、下で引く行番号は変わらない。`docs/capability-model.md`・`docs/embedding-api.md`・`docs/roadmap.md`・`tests/phase_gates_contract.rs` に差分は無い）:
  - `docs/phase-gates.toml` は Phase 0・1 だけを持ち（`[[gate]]` 15 行・`[[unnumbered]]` 8 行）、`cargo test --test phase_gates_contract -- --nocapture` の出力は `Phase 0: 満たした 1 / 全 2（残り 1。ID 未採番 2）`、
    `Phase 1: 満たした 4 / 全 13（残り 9。ID 未採番 6）`、Phase 2〜7 は `一覧なし` で、5 テストが通る。Phase 1 の見出しのコメント（`docs/phase-gates.toml:47-50`）が E1〜E6 を `[[unnumbered]]` に置き、E8a の完了条件の AUD-018 を
    「EMB-AT-15 の原文が引く CLI 引数の契約」として EMB-AT-15 に開いている（Q3 の材料）。
  - `tests/phase_gates_contract.rs` の `phase_gates_follow_field_definitions` は `docs/phase-gates.toml` を読み、§19.3 の 1〜3 に反する行で失敗し、数では失敗しない。`pgt_at_01_shape_violations_are_reported`・
    `pgt_at_02_test_and_open_links_are_checked`・`counts_distinguish_satisfied_open_and_empty` は埋め込みの文字列を使い、`docs/phase-gates.toml` を読まないので、行を足しても期待値は変わらない。
    `open` の id は `slices.toml` にあり `done` でないことを見るので、`open` に置けるのは `todo`・`ready`・`blocked` のスライスだけである。
  - 見出し: `docs/capability-model.md` に `## 18. 実装slice`（844 行）・`## 19. 受入基準`（1896 行）があり、§19 の表に CAP-AT-01〜30 の 30 件がある（Phase の列: 2 が 17 件、`2/3` が 4 件〔04・09・19・21〕、`2/6` が 2 件〔22・24〕、
    `2/7` が 1 件〔11〕、3 が 4 件〔07・08・15・17〕、`N` が 1 件〔25〕、6 が 1 件〔30〕）。`docs/embedding-api.md` に `## 14. 実装slice`（638 行）・`## 15. 受入基準`（1954 行）がある。
  - Embedding §16 の Phase 2 の段落は「E7・E8b、EMB-AT-10/11/16、CAP-AT-23〜26と capability model の Phase 2 基準を完了する」「E8b の Phase 2 受入は EMB-AT-10/11/16・CAP-AT-23〜26」と書く。
    EMB-AT-05・09・13 の原文は「Phase 2で」の部分を持つが、§16 の Phase 2 の段落とロードマップの列は名指ししない（Q2 の材料）。Phase 1 の EMB-AT-05 の行（`docs/phase-gates.toml:114-118`）の `note` は Phase 2 の部分を範囲外として書く。
  - Capability §20 の Phase 2 の項は「C1〜C10とPhase 2のCAP-ATを完了条件とする」、AUD-049 の項は「単一catalogとCAP-AT-20を完了条件とする」と書く。
  - ロードマップの Phase 2 の行（`docs/roadmap.md:24`）の完了 gate 列は節・slice の文章で、`docs/phase-gates.toml` を参照しない。本書の逸脱一覧の §19 の行（53 行）は延期先を「Phase 2〜4 は phase-gates-b、Phase 5〜7 は phase-gates-c」とする
    （設計 PR #831 とその出し直しの PR #842 で Phase 2 を phase-gates-b、Phase 3・4 を phase-gates-b2 に直した）。

- **決定記録（判断役が選択（PR #831）、Q1=A・Q2=A・Q3=A・Q4=A）:**
  - Q1=A（分け方）: phase-gates-b を Phase 2 だけにし、Phase 3・4 を phase-gates-b2 に分ける。理由: `slices.toml` の見積もり（「大きければ設計で Phase ごとに分ける」）と phase-gates-a 小節（「b・c は a の結果で見積もり直して設計する」）が
    設計での分割を予定しており、Phase 2 だけで 41 行（main の Phase 0・1 は `[[gate]]` 15・`[[unnumbered]]` 8 の 23 行）になる。行ごとの要素の対応表（PGB-AT-02）が「確かめていない要素を満たしたに数えない」守りなので、
    1 回の実装で丁寧に突き合わせられる量にする（[マニフェスト](manifesto.md)原則 9、「再現可能な検証」、[開発ループ手順書](loop-runbook.md) §14.1・§14.3）。Phase 単位の分割なので §19.3 の 4 の出力は Phase ごとに全数を表す。
    採らなかった B（分けずに Phase 2・3・4 を 1 本にする）は、60〜80 行で対応表の突き合わせが粗くなり、a が 23 行で 2 度 `blocked` になった形を大きくして繰り返す。C（Phase 2 をさらに CAP-AT とそれ以外に分ける）は、
    同じ Phase の行が 2 本の PR にまたがり、途中の `Phase 2: 満たした M / 全 K` が Phase 2 の全数を表さない（§19.3 の 4、「現在地の扱い」）。
  - Q2=A（E7 の開き方）: EMB-AT-05・09・13 の Phase 2 の部分を Phase 2 の `[[gate]]` に置く。理由: [組み込みAPI仕様](embedding-api.md) §15 の表はこの 3 つの Phase の列を `1/2` とし、原文が「Phase 2で」と分けて書く。
    Phase 1 の EMB-AT-05 の行の `note` は Phase 2 の部分を「範囲外」としており（`docs/phase-gates.toml:118`）、Phase 2 に置かなければ、この部分はどの Phase の残りにも数えられないまま Phase 1 の行が満たしたになりうる。
    とくに EMB-AT-13 の import graph hash の golden は、Phase 2 の CAP-AT に同じ内容の行が無い（CAP-AT-28 は CapabilitySetId・filesystem encoding の golden）。ロードマップの列は E7 を名指しし、E7 の内容の列
    （import graph/Denied/Exited/HostError）がこの部分に当たるので、§19.2 の「slice の受入基準にある受入 ID に開く」の範囲内で、範囲を絞る根拠も phase-gates-a の決定記録（判断役が選択（PR #580）、Q1=A。原文が「Phase N で」と分けるときだけ）と揃う（原則 9、「現在地の扱い」）。
    採らなかった B（列と embedding §16 が名指しする ID だけに留める）は、文言どおりで読みの余地は無いが、受入 ID の原文が Phase 2 と名指しする部分が一覧のどこにも現れず、残りを少なく見せる側に倒れる。
  - Q3=A（C9 の AUD-018）: Phase 2 の EMB-AT-15 の行に開く。理由: Phase 1 の見出しのコメント（`docs/phase-gates.toml:48-49`）が E8a の AUD-018 を「EMB-AT-15 の原文が引く CLI 引数の契約」として EMB-AT-15 に開いており、
    同じ監査項目を Phase によって別の読み方にしない。§19.2 は同じ ID を「完了 gate に挙がる Phase ごとに 1 行」持つ形を認めている。受入 ID とテストに結びつくので残りを検査の出力で数えられ（原則 9）、
    Phase 1 の行は `open`（cli-vm-engine-route）で残りに数えられているので、Phase 2 でも残りに数える側に倒れる。設計で守ること: Phase 2 の行は Phase 1 の行と同じ原文の全体を範囲にし（絞らない）、
    `tests`・`open` の基準を Phase 1 の行と食い違わせない（実装範囲 2・PGB-AT-01）。capability-model §20 の AUD-018 の「`args()` は request snapshot だけを読み」の側は C3 の `[[unnumbered]]`（ambient process read 0）と CAP-AT-27 の行が持つ。
    採らなかった B（`[[unnumbered]]` に置き Phase 1 の行を指す）は、受入 ID のある契約を ID 未採番として全数の外に置き、テストに結びつかないまま残り、Phase 1 と読み方が食い違う。
  - Q4=A（threat-model の Phase 2）: [脅威モデル](threat-model.md) §11 の Phase 2 の TM-AT は Phase 2 の gate に置かず、範囲外と探し方の限界に書く。理由: §19 の一覧はロードマップの「完了 gate」列を受入 ID に開くもので（§19 冒頭・§19.2）、
    Phase 2 の列（`docs/roadmap.md:24`）は threat-model を挙げない。Phase 1 の行も、列が embedding-api だけを挙げるので threat-model §11 Phase 1 の TM-AT を持たない（phase0-tm-at-12-gate 小節は「Phase 1 の gate に TM-AT-12 の行を足すかどうか」を範囲外としたまま）。
    Q2 と違い、列が名指しする slice の受入 ID ではない。数えていないことは範囲外の「探し方の限界」に残るので、未解決事項の記録（原則 9）は保たれる。採らなかった B（置く）は、列に無い ID を一覧だけが足し、
    完了 gate の正本（ロードマップの列）と一覧が食い違う。足すならロードマップの列を変える設計が先に要り、Phase 1 の扱いとも揃わなくなる。

- **決定記録（判断役が選択（PR #831）、レビュー指摘 1 の Q1=A。レビュー 647f0df の指摘 1 の問いで、上の決定記録の Q1 とは別）:** EMB-AT-14 は Phase 2 の `[[gate]]` に置かないまま、「置かないもの」の理由を事実に合わせて直し、
  「探し方の限界」に一覧に現れないことを書く。理由: 設計時点（main bf4846e）の `docs/phase-gates.toml` の Phase 1 の `[[gate]]` は EMB-AT-01〜09・13・15〜17 で EMB-AT-14 の行は無く、ロードマップの Phase 1 の列（`docs/roadmap.md:23`）と
  embedding §16 の Phase 1 も 14 を挙げない。Phase 2 の列（24 行）・§16 の Phase 2（EMB-AT-10/11/16、CAP-AT-23〜26）・E8b の完了条件も挙げず、E7 の内容の列に secret の非表示は無い。EMB-AT-14 の原文（§15）は Phase の列が `1/2` だけで「Phase 2で」の書き分けが無い。
  初めの「置かないもの」の理由は事実と違っていた。事実と違う理由を消し、一覧に現れないことを記録として残せば未解決を隠さない（[マニフェスト](manifesto.md)原則 9）。列が名指ししない ID を一覧だけが足さない Q4=A と、原文が「Phase N で」と分けるときだけ部分を行にする Q2=A
  （phase-gates-a の決定記録（判断役が選択（PR #580）、Q1=A））と揃う。変えるのは小節の文だけで、`[[gate]]` 32 行・`[[unnumbered]]` 9 行・PGB-AT-01〜04 は変えない（原則 8）。
  採らなかった B（Phase 2 の `[[gate]]` に EMB-AT-14 を置く）は、根拠が表の Phase の列の `2` だけになり、Q4=A・Q2=A の線引きと食い違う。原文が Phase ごとに分けていないので Phase 2 の行が何を満たせば「満たした」かを原文から決められず、
  同じ列の `1` を根拠に Phase 1 にも行が要ることになるが、Phase 0・1 の行は本スライスで変えないので片側だけの扱いになる。完了 gate の正本（ロードマップの列）と一覧も食い違う。
  Phase 1 の `[[unnumbered]]` の E1 の行（`docs/phase-gates.toml:52-55`、「secret-free Debug」）は受入 ID の無い slice の完了条件で、EMB-AT-14 の行ではない。

### phase-gates-b の目覚めの設計（Phase 2 の行を、テストの観測と逸脱一覧の行ごとの突き合わせで数える）

[開発ループの守り](loop-guard.md) §4.5 の目覚め（`sleep_round` 1、`blocked_at` 2026-12-24T22:56:06Z、main af72605）。上の「phase-gates-b 実装スライス」小節は設計 PR #842 の時点の記録で、Phase 2 の開き方（行の集合）と決定記録（判断役が選択（PR #831）、Q1〜Q4=A とレビュー指摘 1 の Q1=A）は本節でもそのまま使う。
実装範囲・受入基準は本節のものに置き換える（受入 ID は PGW-AT-01..05。上の小節の PGB-AT-01..04 は記録として残し、着手の対象ではない）。

- **止まった原因**: 実装 PR #846 は朝の点検（12/25）の事後点検で取り消された（PR #854、loop-guard §4.4）。`docs/phase-gates.toml` の CAP-AT-06 の行が、原文（[Capability Model仕様](capability-model.md) §19 の CAP-AT-06「Clockなしはtrait call 0」）の要素について
  `note` で「call 数を数えるテストは無い」と書きながら `tests` に 6 本を置き、「満たした」に数えた（PGB-AT-02 と食い違う。原則 9）。同じ PR の CAP-AT-05 の行は「構造上同じ」と読む案を採らず `tests = []` にしており（判断役が選択（PR #846）、Q2=A）、2 つの行で基準が割れていた。
  あわせて点検役は、逸脱一覧に行が残る ID を直すスライスが無いと `open` を空にして「満たした」に数える前の規則の穴を引き継ぎに挙げた（#846 の CAP-AT-19 の行が当たる）。
- **原因が今も残るか**（main af72605 で確かめた）:
  1. 逸脱一覧の行が残る ID の穴は、§19.2 の決定記録（判断役が選択（loop:drift #755 の D-198）、Q1=A）で塞がった。上の小節の実装範囲 2 の「直すスライスが無ければ `open` を空にし、`note` に逸脱一覧の行を指す」は前の規則で、本節は §19.2 に従う。
  2. 「テストの無い要素」の読み方の割れは、上の小節の実装範囲 2 の文言（「テストの無い要素が 1 つでも残る ID は `tests = []`」）だけでは防げなかった。#846 の対応表は CAP-AT-06 の要素を「trait call 0 は clock が無いので自明（数えるテストなし）」と書き、
     「テストの無い要素」の列に入れずに数えた。実装の構造からの読み（「adapter が無いので call 0 は自明」）をテストの観測と同じに扱う余地が文言に残っており、これが今も残る原因である。
  3. レビュー・審査は対応表の「テストの無い要素」の列が `-` かを見ていて、`note` の文がテストの無い要素を書いていることを見落とした。`tests` が空でない行の `note` を、確かめていない要素を書く語で見直す手順が無かった。
- **前提の見直し**（共通する原因を消す形）: 2 と 3 を、次の実装範囲 2・3 と PGW-AT-02・03 で塞ぐ。行の集合・開き方・スライスの境界は変えず、スライスは分けない（41 行で、#846 はレビューと審査を通った。止まったのは 1 行の基準の当てはめで、量ではない）。

- **実装範囲**:
  1. `docs/phase-gates.toml` に `# ── Phase 2（…）──` の見出しのコメントと、上の小節の「Phase 2 の gate の開き方」の行（`[[gate]]` 32 行〔CAP-AT 25・EMB-AT-05・09・10・11・13・15・16〕、`[[unnumbered]]` 9 行〔C1〜C8・C10〕）を、Phase 1 と Phase 5 の行のあいだに足す。
     冒頭のフィールド定義と Phase 0・1・5・6 の行の `tests`・`open`・`phase`・`id` は変えない。PR #846 の差分は材料として使ってよいが、各行は main（実装の時点）で確かめ直す。
  2. **テストの観測で数える。** 各行は、受入 ID の Phase 2 の範囲の原文を要素に分け、要素ごとに「その要素をテストが assert で観測するか」で分ける。次のものは **テストの無い要素** に数え、1 つでも残る行は「満たした」に数えない。その要素を直すスライスがあれば `open` に書いて `tests` を残してよく（実装範囲 3 と、Phase 1 の EMB-AT-05・15 の行と同じ形）、無ければ `tests = []` にする。どちらでも、部分を確かめるテストの名前と確かめていない要素を `note` に書く。
     - 実装の構造やコードの読みからは成り立つが、テストが観測していない要素（「adapter・Clock が無いので call 0 は自明」「同じ関数を通るので同じ」「構造上同じ」の形）。CAP-AT-06 の「Clockなしはtrait call 0」はこれに当たる
       （下の設計時点の事実。`CapabilitySet` の clock は `Option` で、未 grant のテストは error の種類だけを assert し、Clock の実装の呼び出しを数えない）。CAP-AT-01・05 の「adapter call 0」も同じ基準で読む。
     - 片方の engine・片方の入口・一部の操作だけで確かめた要素（原文がその範囲を求めるのに、テストが一部だけを見るもの。#846 の CAP-AT-01 の FS 7 操作が例）。
     範囲を原文より絞ってよいのは、原文が「Phase N で」と分けて書いているときだけ（上の小節の実装範囲 2 と同じ。CAP-AT-04・19・21・22・24、EMB-AT-05・09・13）。
     実装 PR #846 の決定記録（判断役が選択（PR #846）、Q1=A・Q2=A。取り消しで main から消えたので、下の「前の実装 PR の決定記録」に残す）は、この基準の当てはめとしてそのまま使う。
  3. **逸脱一覧の行を行ごとに突き合わせる。** §19.2 の決定記録（D-198、Q1=A）に従い、逸脱一覧に行が残る ID（行がその Phase 2 の範囲の要素に当たるもの）は「満たした」に数えない（行を直すスライスがあれば `open`、無ければ `tests = []` にして `note` に逸脱一覧の行を書く）。
     当たるかは次の 2 つの探し方で決め、PR 本文に両方の結果を書く。
     (a) ID の文字列: `docs/*.md` の逸脱一覧の表で、Phase 2 の 32 行の ID を名指しする行。
     (b) 行ごとの割り当て: [Capability Model仕様](capability-model.md)と[組み込みAPI仕様](embedding-api.md)の逸脱一覧の**すべての行**（設計時点で 14 行と 21 行）を 1 行ずつ読み、当たる Phase 2 の ID（無ければ「なし」と理由 1 句）を表にする。
     (a) で見つからず (b) で見つかったもの（#846 の CAP-AT-19 と Capability の §11.2 の行の形）は、そのまま (b) の結果に従う。
  4. **`note` の見直し。** 「満たした」に数える Phase 2 の `[[gate]]` の行（§19.2 のとおり `tests` が空でなく `open` が空の行）の `note` を、確かめていない要素を書く語（「無い」「自明」「見ていない」「確かめていない」「未確認」「コード読み」「固定していない」「間接」）で探し、ヒットした句ごとに、
     それが「Phase N で」と分けた範囲外の部分を指すのか、その行の範囲の要素を指すのかを PR 本文に書く。範囲の要素を指すなら 2 の基準で `tests = []` にする。
  5. Phase 2 の EMB-AT-15 の行は、実装の時点の Phase 1 の EMB-AT-15 の行（設計時点は `open = ["cli-vm-engine-route"]`）と `tests`・`open` を揃える（上の小節の Q3=A の設計で守ること）。
  6. [ロードマップ](roadmap.md)のマイルストーン表の Phase 2 の「完了 gate」列を、Phase 0・1 と同じ形（「受入 ID の一覧とテストの対応は `docs/phase-gates.toml` の Phase 2（元の gate: …）」）に直す。残りの数は書かない（§19.1）。
  7. 本書の逸脱一覧の §19 の行を、Phase 3・4・7 の行がまだ無いことだけを書く形に直す（延期先は Phase 3・4 が phase-gates-b2、Phase 7 が phase-gates-c2）。
  8. `docs/phase-gates.toml` の Phase 6 の 3 か所（見出しのコメントの「Phase 2 の行〔phase-gates-b で置く。いまの main には無い〕」、CAP-AT-22・24 の `note` の「Phase 2 の行（phase-gates-b で置く。いまの main には無い）」。loop:drift #755 の D-199、PR #858）を、置いた Phase 2 の行を指す文に直す。`tests`・`open` は変えない。
- **範囲外**: 上の小節の範囲外（Phase 3・4・7 の行、§19.2・§19.3・`tests/phase_gates_contract.rs` の検査の中身、§19.4、足りない要素を確かめるテストを書くこと、受入 ID の無い条件への採番、Capability・Embedding の逸脱一覧の行を足す・消すこと）。
  CAP-AT-06 の「trait call 0」を数えるテストを書くこと（行は `tests = []` で残りに数える。テストを足すのは後続の設計）。
  探し方の限界: 実装範囲 3 の (b) は Capability と Embedding の逸脱一覧だけを行ごとに読む。ほかの spec（execution-control・determinism-and-audit・threat-model ほか）の逸脱一覧は (a) の ID の文字列でだけ探すので、ID を名指しせずに Phase 2 の要素に当たる行は残りうる。
  実装範囲 4 は語の一覧で探すので、一覧に無い言い方で確かめていない要素を書いた `note` は残りうる（2 の対応表の突き合わせがそれを補う）。EMB-AT-14 が一覧に現れないことは上の小節のまま。
- **受入基準（phase-gates-b の目覚め）**:
  - **PGW-AT-01**（行の過不足）: `docs/phase-gates.toml` の Phase 2 の `[[gate]]` の `id` の集合が上の小節の開き方（CAP-AT 25 件・EMB-AT-05・09・10・11・13・15・16）と一致し、同じ `phase` と `id` の組が 1 行だけで、`[[unnumbered]]` が C1〜C8・C10 の 9 行である。
    Phase 2 の EMB-AT-15 の行の `tests`・`open` が Phase 1 の行と同じ（実装範囲 5）。確かめ方: `cargo test --test phase_gates_contract`（§19.3 の 1〜3）と、PR 本文の開き方と行の対応（ロードマップの列の項目ごとに置いた行）をレビュー役が Capability §18〜20・Embedding §14〜16 の原文と突き合わせる。
  - **PGW-AT-02**（テストの観測で数える）: 行ごとの対応表（原文の要素、要素ごとに assert で観測するテスト、テストの無い要素）を PR 本文に書く。「満たした」に数える行（`tests` が空でなく `open` が空の行。§19.2）は、対応表の「テストの無い要素」がすべて空で、
    実装範囲 2 の形（構造・コード読みでの成立、一部だけの確かめ）の要素を持たない。テストの無い要素が残る行は、直すスライスを `open` に書くか `tests = []` で、`note` にその要素を書く。CAP-AT-06 の行は `tests = []` で、`note` に「Clockなしはtrait call 0」を確かめていない要素として書く。CAP-AT-05 は `tests = []`、CAP-AT-10 は Q1=A のとおり数える（下の決定記録）。
    確かめ方: レビュー役が対応表を受入 ID の原文と突き合わせ、「満たした」に数える行のテストを開いて、要素ごとに assert があることを見る。
  - **PGW-AT-03**（逸脱一覧と `note`）: PR 本文に実装範囲 3 の (a) の結果と (b) の表（Capability 14 行・Embedding 21 行〔実装の時点で行数が変わっていればその数〕のすべて）があり、当たる行のある ID は `open` か `tests = []` になっている。
    実装範囲 4 の語のヒットと、句ごとの扱いが PR 本文にある。確かめ方: レビュー役が (b) の表の行数を逸脱一覧の表の行数と比べ、当たると書いた行の ID の行が「満たした」でないことを見る。
  - **PGW-AT-04**（数）: `cargo test --test phase_gates_contract -- --nocapture` の Phase 2 の行が `一覧なし` でなく、`全` が 32、`ID 未採番` が 9 になる。Phase 0・1・5・6 の行は実装前と同じで、Phase 3・4・7 は `一覧なし` のまま。確かめ方: 実装前後の出力を PR 本文に貼る。
  - **PGW-AT-05**（参照と逸脱一覧）: ロードマップの Phase 2 の「完了 gate」列が `docs/phase-gates.toml` の Phase 2 を参照し、残りの数を書かない。本書の逸脱一覧の §19 の行が Phase 3・4・7 の行の無いことだけを書く。`docs/phase-gates.toml` に「いまの main には無い」が残らない（実装範囲 8）。
    `cargo test`（`slices_contract`・`phase_gates_contract` を含む）がすべて通る。確かめ方: 差分・`grep` と CI。
- **想定の変更規模**: `src/` の差分は 0 行。`docs/phase-gates.toml` +260〜360 行（41 行のエントリと Phase 6 の 3 か所）、ロードマップ 1 行、本書の逸脱一覧 1 行。テストの変更は無い。触る仕組みは文書の契約テストの入力 1 つ、受入基準 5 項目で、
  [開発ループ手順書](loop-runbook.md) §14.1 に収まる。#846 より増えるのは PR 本文の表（逸脱一覧の 35 行の割り当てと `note` の語のヒット）で、行の数は変わらない。言語の挙動・課金・監査を変えないので、§14.1 の tree と VM の規則は当たらない。
- **触る trust boundary と脅威**: 該当なし。文書だけを足し、[脅威モデル](threat-model.md) §6 の B1〜B6 のどの境界の実行時の挙動も変えない。一覧は capability（B2・B3 の境界）の受入 ID の現在地を数える観測で、
  確かめていない要素と逸脱の残る要素を「満たした」に数えないこと（PGW-AT-02・03）が、保証の範囲を過大に見せない守りになる（[マニフェスト](manifesto.md)原則 9、「現在地の扱い」）。
- **設計時点の事実**（main af72605）:
  - `cargo test --test phase_gates_contract -- --nocapture` の出力は `Phase 0: 満たした 1 / 全 2（残り 1。ID 未採番 2）`、`Phase 1: 満たした 3 / 全 13（残り 10。ID 未採番 6）`、`Phase 5: 満たした 0 / 全 0（残り 0。ID 未採番 26）`、
    `Phase 6: 満たした 0 / 全 4（残り 4。ID 未採番 19）`、Phase 2・3・4・7 は `一覧なし` で、5 テストが通る。`docs/phase-gates.toml` の見出しのコメントは Phase 0（20 行）・Phase 1（47 行）・Phase 5（184 行）・Phase 6（319 行）で、`phase  = 2` の行は無い。
  - 上の小節が引いた事実のうち変わったもの: Embedding の見出しは `## 14. 実装slice` が 639 行・`## 15. 受入基準` が 1955 行（1 行ずれた）。Capability の `## 18. 実装slice`（844 行）・`## 19. 受入基準`（1896 行）、ロードマップの Phase 2 の行（`docs/roadmap.md:24`、`docs/phase-gates.toml` を参照しない）は同じ。
    Phase 1 の EMB-AT-05 の行は `docs/phase-gates.toml:112-118` で、`note` は Phase 2 の部分を範囲外とする。Phase 1 の EMB-AT-15 の行（159-165 行）は `open = ["cli-vm-engine-route"]`（`slices.toml` で `todo`）のまま。
    Phase 1 の EMB-AT-09 の行の `note` と `open` は D-198 の反映（PR #855）で変わった。Phase 2 の EMB-AT-09 の行の範囲（「Phase 2で」の部分）は Phase 1 の行と分かれているので、揃える対象ではない。
  - CAP-AT-06 の原文は `docs/capability-model.md:1905`「fixed clockで同結果。Clockなしはtrait call 0のcatch可能capability errorで、未捕捉時RuntimeError」。`CapabilitySet` の clock は `Option<Arc<dyn Clock>>`（`src/capability.rs:1361`）で、
    未 grant のテスト `src/embedding.rs::c3_now_ungranted_is_runtime_error`（7210 行）・`c3_now_ungranted_is_catchable`（7227 行）・`src/vm.rs::c3_vm_now_ungranted_is_capability_error`（5063 行）は outcome と error の種類だけを assert し、Clock の実装の呼び出しを数えない。
    Engine の deadline は script 用 Clock でなく Engine の monotonic clock を使う（`src/capability.rs:281-284` の doc comment）。「trait call 0」を観測するには、数える Clock を別の口から渡して呼ばれないことを見るテストが要り、今の main には無い。
  - 逸脱一覧の行数: Capability は 14 行（`docs/capability-model.md` の 1〜36 行の表）、Embedding は 21 行（`docs/embedding-api.md` の 1〜55 行の表）。ID の文字列で Phase 2 の ID を名指しするのは、Capability が CAP-AT-20（1 行）・CAP-AT-27（3 か所）・EMB-AT-05（1 か所）、
    Embedding が CAP-AT-27（1 か所）。CAP-AT-19 を名指しする行は無いが、Capability の 6 行目（§11.2、登録 host function の arity の検査の順）は CAP-AT-19 の「arity」の要素に当たる（#846 の CAP-AT-19 の行の `note` が指した行。§19.2 の D-198 の記録）。ID の文字列だけでは見つからない例で、実装範囲 3 の (b) が要る理由である。
  - `tests/phase_gates_contract.rs` の `phase_gates_follow_field_definitions` は `docs/phase-gates.toml` を読み §19.3 の 1〜3 で失敗し、数では失敗しない。ほかの 4 テストは埋め込みの文字列を使うので、行を足しても期待値は変わらない（上の小節の事実から変わっていない）。
  - D-199（PR #858）で直した Phase 6 の 3 か所は `docs/phase-gates.toml` の 320・345・352 行で、どれも「いまの main には無い」を含む（`grep -n "いまの main には無い" docs/phase-gates.toml` の 3 件）。

- **前の実装 PR の決定記録（判断役が選択（PR #846）、Q1=A・Q2=A。実装 PR #846 のレビュー指摘 R1・R2 の問い。#846 の取り消し〔PR #854〕で小節から消えたので、同じ内容をここに残す）:**
  - Q1=A（CAP-AT-10 の「prefix衝突」）: tests 2 本で満たしたに数える。理由: 「prefix衝突」は capability-model に定義が無いが、[脅威モデル](threat-model.md)の TM-002 の行が受入 ID に TM-AT-02 と CAP-AT-10 を並べ、TM-AT-02 は「mount prefix衝突を拒否」と書く。
    mount の規範は capability-model §8.2「mountは完全一致し、prefix一致や登録順fallbackをしない」で、`fs_capability_root_lookup_is_exact_match`（`src/capability.rs`）は `data` を登録した set で `dat` が引けないことを assert する。読み方の根拠が原文にあり、その要素をテストが直接見る（原則 9）。
    設計で守ること: note の読み方の根拠に TM-AT-02 と §8.2 を引き、mount を 2 つ以上登録したときの routing は CAP-AT-29 の行（`tests = []`）が未確認として持つので CAP-AT-10 の note で覆ったと書かない。
    採らなかった B（root の文字列 prefix と読み、tests に 1 本を残して note に「未確認」）は、根拠が原文に無く、tests を残したまま未確認を書くと満たしたに数わる。
  - Q2=A（CAP-AT-05 の「snapshot後process env変更が不変」）: 満たしたに数えない。理由: `c3_env_snapshot_is_fixed_and_isolated_from_process_env` は set_var のあとに明示の entry から snapshot を作るので、snapshot のあとの変更を見ていない。
    「テストの無い要素が 1 つでも残る ID は `tests = []`」に当たる（原則 9、「現在地の扱い」）。設計で守ること: CAP-AT-05 を `tests = []` にし、テストの名前は note に「部分を確かめるテスト」として移し、確かめていない要素を note に書く。
    採らなかった B（「構造上同じ」と読んで数える）は実装の読みでテストが観測した事実ではなく、C（足りないテストを書く）は範囲外である。本節の実装範囲 2 は、この Q2=A の理由を CAP-AT-06 を含むすべての行に当てたものである。
- **判断の候補**: なし。実装範囲 2 の「構造・コード読みでの成立はテストの無い要素に数える」は、上の Q2=A の理由と §19.2 の D-198 の記録の当てはめで、反対の選択（構造からの読みで満たしたに数える）は事後点検が原則 9 に反するとした形そのものなので、選択肢にしない。
  実装範囲 3・4 は探し方の手順で、数え方（§19.2・§19.3）を変えない。

### phase-gates-c 実装スライス（Phase の完了 gate の一覧に Phase 5・6 の受入 ID と未採番の条件を載せる）

issue #547 を受け入れて足した §19 の一覧の 3 本目（phase-gates-a 小節の分け方の表）。目標は §19。`slices.toml` の phase-gates-c の見積もりは「大きければ設計で Phase ごとに分ける」とし、
phase-gates-a 小節は「b・c はスライスの大きさを a の結果（1 Phase あたりの行数）で見積もり直して設計する」としている。Phase 5・6・7 をロードマップの列のとおり開くと、Phase 5 が `[[unnumbered]]` 26 行、
Phase 6 が `[[gate]]` 4 行・`[[unnumbered]]` 19 行、Phase 7 が `[[gate]]` 15 行（VRO-AT-01〜15）と `[[unnumbered]]` 数行になり、合わせて 65 行を超える（phase-gates-b は 41 行で Phase ごとに分けた）。
Phase 5・6 は 1 つの spec（[決定性・実行時監査仕様](determinism-and-audit.md)）の §14〜§16 からほぼ `[[unnumbered]]` に開くだけで、要素の対応表が要る `[[gate]]` は 4 行である。Phase 7 は別の spec（本書）の
`[[gate]]` 15 行で、要素の対応表が実装の手間の大半になる。そこで本スライスを Phase 5・6 にし、Phase 7 を phase-gates-c2 に分ける（判断役が選択（PR #847）、Q1=A。下の決定記録）。

| スライス | 範囲 |
|---|---|
| phase-gates-c（本節） | Phase 5・6 の行（Determinism §14 Slice 1〜6・§15・§16、EMB-AT-23・CAP-AT-30、CAP-AT-22・24 の Phase 6 の部分） |
| phase-gates-c2（`todo`） | Phase 7 の行（本書 §6 matrix・§17 VRO-AT-01〜15・§18） |

- **Phase 5・6 の gate の開き方**（[ロードマップ](roadmap.md)の Phase 5 の列「Determinism 第2〜6・14節 Slice 1〜4/6・15.1/15.2/15.5・16節」と Phase 6 の列「第7〜12・14節 Slice 5・15.3/15.4・16節、EMB-AT-23・CAP-AT-30」を §19.2 のとおり開く）:
  - [決定性・実行時監査仕様](determinism-and-audit.md)は受入 ID を採番していない（§15 は箇条だけで ID が無い）。§19.2 の「受入 ID が採番されていない条件は `[[unnumbered]]` に 1 行ずつ置く」に従い、次を `[[unnumbered]]` に置く（判断役が選択（PR #847）、Q2=A）。
    - §15 の箇条: 1 箇条 1 行。Phase 5 は `15.1 決定性`（9 箇条）・`15.2 fake host・record/replay`（6 箇条）・`15.5 tree/VM differential`（5 箇条）の 20 行、Phase 6 は `15.3 audit完全性`（11 箇条）・`15.4 redaction`（6 箇条）の 17 行。
      `source` はその箇条の見出し（例 `{ doc = "docs/determinism-and-audit.md", section = "15.1 決定性" }`）。§15.5 の引用の段落（「PR-6c 線引き」）は箇条でなく経緯の記録なので行にしない。
    - §14 の Slice: 1 slice 1 行（Phase 1 の E1〜E6、Phase 2 の C1〜C10 と同じ）。Phase 5 は Slice 1〜4・6 の 5 行、Phase 6 は Slice 5 の 1 行。`source` は `"Slice 1: deterministic primitive"` などの見出しで、`note` にその Slice の箇条を書く。
      Slice の下の実装スライス小節（audit-record-replay・A-1・R-1・vm-parity-diff-a など）の受入 ID には開かない。小節はその時点の記録で、現在状態・目標として読まない（tsumugi の `CLAUDE.md`「spec の読み方」）。
    - §16 の段落: Phase ごとに 1 行（Phase 5・Phase 6 の各段落。`source` は `"16. Phase完了条件"`）。
    - 第2〜6節・第7〜12節（目標の章）は別の行を置かない。§15 の冒頭が「Phase 5/6実装完了には次をすべて自動化する」とし、章の目標を確かめる条件は §15 の箇条と §16 の段落が持つ。
  - **EMB-AT-23**（[組み込みAPI仕様](embedding-api.md) §15、Phase の列 6）・**CAP-AT-30**（[Capability Model仕様](capability-model.md) §19、Phase の列 6）: 列が名指しするので Phase 6 の `[[gate]]` に置く。
  - **CAP-AT-22・24 の Phase 6 の部分**: 原文が「Phase 6でsink eventも同じ」「Phase 6でも別eventを追加せずcanonical schemaとfail-closedを維持」と書き分けている。phase-gates-b の Phase 2 の行はこの部分を範囲外にするので
    （phase-gates-b 小節の実装範囲 2）、Phase 6 の `[[gate]]` にその部分だけを範囲にした行を置く（判断役が選択（PR #847）、Q3=A。phase-gates-b の決定記録（判断役が選択（PR #831）、Q2=A）と同じ形）。
  - 置かないもの: [脅威モデル](threat-model.md) §11 の Phase 6 の TM-AT（TM-AT-10・11）と Phase 7 の TM-AT-03 stress（列が threat-model を挙げない。phase-gates-b の決定記録（判断役が選択（PR #831）、Q4=A）と同じ扱い）、
    EMB-AT-10（Phase の列 `2〜6`）・EMB-AT-17（`1/5`）（原文に「Phase 5で」「Phase 6で」の書き分けが無く、列も名指ししない。phase-gates-b の EMB-AT-14 の決定記録と同じ扱い）、
    [次期意味論・実装決定](semantic-decisions.md)（Phase 5 の設計正本の列にあるが、完了 gate の列が挙げない）。
- **実装範囲**:
  1. `docs/phase-gates.toml` に `# ── Phase 5（…）──`・`# ── Phase 6（…）──` の見出しのコメントと、上の開き方の行（Phase 5: `[[unnumbered]]` 26 行。Phase 6: `[[gate]]` 4 行〔EMB-AT-23・CAP-AT-30・CAP-AT-22・CAP-AT-24〕、`[[unnumbered]]` 19 行）を足す。
     冒頭のフィールド定義と、ほかの Phase の行は変えない。`[[unnumbered]]` の `note` は原文の箇条をそのまま写し、要約で条件を落とさない。
  2. `[[gate]]` 4 行の `tests` と `open` は phase-gates-a 小節の実装範囲 2 と同じ基準で置く（`tests` には受入 ID の Phase 6 の範囲を全体として確かめるテストだけを置き、受入 ID の原文を要素ごとに分けて、テストの無い要素が 1 つでも残る ID は
     `tests = []` にして部分を確かめるテストの名前と確かめていない部分を `note` に書く。逸脱一覧に行が残る ID は、その行を直すスライスを `open` に書く。直すスライスが無ければ `open` を空にし、`note` に逸脱一覧の行を指す）。
     範囲を原文より絞ってよいのは原文が「Phase N で」と分けて書いているときだけ（phase-gates-a の決定記録（判断役が選択（PR #580）、Q1=A））で、本スライスで絞るのは CAP-AT-22・24（「Phase 6で」「Phase 6でも」の部分だけを要素に分ける）である。
     EMB-AT-23・CAP-AT-30 は列が `6` だけなので原文の全体を範囲にする。
     文書の記述を求める行（「明記される」の形）が出たら、§19.2 の TM-AT-12 の決定記録（PR #716、Q2=B）を根拠に一般化するかを判断の候補にして止まる（設計時点の 4 行の原文には見当たらない）。
  3. [ロードマップ](roadmap.md)のマイルストーン表の Phase 5・6 の「完了 gate」列を、Phase 0・1 と同じ形（「受入 ID の一覧とテストの対応は `docs/phase-gates.toml` の Phase 5（元の gate: …）」）に直す。元の gate の文章は残してよいが、残りの数は書かない（§19.1）。
  4. 本書の逸脱一覧の §19 の行から Phase 5・6 を外し、まだ行の無い Phase と延期先だけを書く形に直す（実装の時点の main で、phase-gates-b・b2 が done かを見て残る Phase を書く。Phase 7 の延期先は phase-gates-c2）。
- **範囲外**: Phase 7 の行（phase-gates-c2）と Phase 2〜4 の行（phase-gates-b・b2）。§19.2・§19.3・`tests/phase_gates_contract.rs` の検査の中身。§19.4 の各項目。
  足りない要素を確かめるテストを書くこと（行は `tests = []` か `open` にして残りに数える）。[決定性・実行時監査仕様](determinism-and-audit.md)の §15 の箇条に受入 ID を振ること（各 spec の設計で行う。§19.2 の決定記録（PR #558、Q3=A））。
  Determinism・Capability・Embedding の逸脱一覧の行を足す・消すこと（行が残る ID を `open`・`note` で指すだけ）。
  探し方の限界: 開き方は、ロードマップの Phase 5・6 の列と、Determinism §14〜§16・Embedding §15・Capability §19 の表の Phase の列と原文の「Phase 5で」「Phase 6で」の文言を読んで決めた（目で数えた）。
  ほかの spec の受入 ID で Phase 5・6 を名乗るもの（threat-model §11 の TM-AT-10・11、EMB-AT-10・17）は、列が名指ししないので一覧に現れない。Determinism 第2〜6・7〜12節の目標のうち §15・§16 に書かれていないものは一覧に現れない。
  §14 の実装スライス小節の受入 ID（audit-record-replay の RRC-AT など）は一覧に現れない。これらをどの Phase の gate に入れるか（ロードマップの列を変えるか、Determinism に受入 ID を振るか）は本スライスでは決めない。
- **受入基準（phase-gates-c）**:
  - **PGC-AT-01**（行の過不足）: `docs/phase-gates.toml` の Phase 5 に `[[gate]]` が無く、`[[unnumbered]]` が §15.1・§15.2・§15.5 の箇条ごとの 20 行と Slice 1〜4・6 の 5 行と §16 の 1 行の 26 行である。
    Phase 6 の `[[gate]]` の `id` の集合が EMB-AT-23・CAP-AT-30・CAP-AT-22・CAP-AT-24 と一致し、同じ `phase` と `id` の組が 1 行だけで、`[[unnumbered]]` が §15.3・§15.4 の箇条ごとの 17 行と Slice 5 の 1 行と §16 の 1 行の 19 行である。
    各行の `source` の見出しが完全一致で存在し、`[[gate]]` の `id` がその節の本文に現れる。確かめ方: `cargo test --test phase_gates_contract`（§19.3 の 1〜3）と、PR 本文に開き方と行の対応（ロードマップの列の項目と §15 の箇条ごとに、置いた行の `id` または `[[unnumbered]]` の `note`）を書き、
    レビュー役が Determinism §14〜§16・Embedding §15・Capability §19 の原文と突き合わせる。
  - **PGC-AT-02**（tests の基準）: `tests` が空でない Phase 6 の `[[gate]]` の行は、紐づけたテストが受入 ID の Phase 6 の範囲を全体として確かめる（実装範囲 2 の基準）。テストの無い要素が残る行は `tests = []` で、
    `note` に部分を確かめるテストの名前と確かめていない部分がある。CAP-AT-22・24 の行は、絞る根拠になる原文の「Phase 6で」「Phase 6でも」の箇所を対応表に引く。確かめ方: 行ごとの対応表
    （原文の要素、要素ごとに紐づけたテスト、テストの無い要素）を実装 PR の本文に書き、レビュー役が受入 ID の原文と突き合わせる（phase-gates-a の PGT-AT-04 と同じ形）。
  - **PGC-AT-03**（数）: `cargo test --test phase_gates_contract -- --nocapture` の Phase 5 の行が `Phase 5: 満たした 0 / 全 0（残り 0。ID 未採番 26）`、Phase 6 の行の `全` が 4、`ID 未採番` が 19 になる。ほかの Phase の行は実装前と同じ。
    確かめ方: 実装前後の出力を PR 本文に貼る。
  - **PGC-AT-04**（参照と逸脱一覧）: ロードマップの Phase 5・6 の「完了 gate」列が `docs/phase-gates.toml` の Phase 5・6 を参照し、残りの数を書かない。本書の逸脱一覧の §19 の行が Phase 5・6 を挙げない。
    `cargo test`（`slices_contract`・`phase_gates_contract` を含む）がすべて通る。確かめ方: 差分と CI。
- **想定の変更規模**: `src/` の差分は 0 行。`docs/phase-gates.toml` +230〜320 行（49 行のエントリ。うち要素の対応表が要る `[[gate]]` は 4 行）、ロードマップ 2 行、本書の逸脱一覧 1 行。テストの変更は無い。
  触る仕組みは文書の契約テストの入力 1 つ、受入基準は 4 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。手間の大半は `[[unnumbered]]` 45 行の原文の写しと、`[[gate]]` 4 行の対応表である。
  言語の挙動・課金・監査を変えないので、§14.1 の tree と VM の規則は当たらない。
- **触る trust boundary と脅威**: 該当なし。文書だけを足し、[脅威モデル](threat-model.md) §6 の B1〜B6 のどの境界の実行時の挙動も変えない。一覧は監査（TM-010 の redaction、B5 の audit sink の境界）の条件の現在地を数える観測で、
  確かめていない要素を「満たした」に数えないこと（PGC-AT-02）と、ID の無い条件を全数の外に別に数えること（§19.2）が、保証の範囲を過大に見せない守りになる（[マニフェスト](manifesto.md)原則 9、「現在地の扱い」）。
- **設計時点の事実**（main f485a0e）:
  - `docs/phase-gates.toml` は Phase 0・1 だけを持ち（`[[gate]]` 15 行・`[[unnumbered]]` 8 行。phase-gates-b は `ready` で Phase 2 の行はまだ無い）、`cargo test --test phase_gates_contract -- --nocapture` の出力は
    `Phase 0: 満たした 1 / 全 2（残り 1。ID 未採番 2）`、`Phase 1: 満たした 4 / 全 13（残り 9。ID 未採番 6）`、Phase 2〜7 は `一覧なし` で、5 テストが通る。
  - `tests/phase_gates_contract.rs` の `check`（219〜228 行）は `[[unnumbered]]` の行でも Phase の数の行を作るので、`[[gate]]` が無く `[[unnumbered]]` だけの Phase は `一覧なし` でなく
    `満たした 0 / 全 0（残り 0。ID 未採番 U）` と出る（PGC-AT-03 の Phase 5 の期待値の根拠）。`section_body`（33 行〜）は見出しの `#` を除いて前後の空白を落とした文字列と完全一致で探す。
    `pgt_at_01_shape_violations_are_reported` などの 4 テストは埋め込みの文字列を使い、`docs/phase-gates.toml` を読まないので、行を足しても期待値は変わらない。
  - 見出し: `docs/determinism-and-audit.md` に `### Slice 1: deterministic primitive`（840 行）・`### Slice 2: HostBoundaryとFakeHost`（848）・`### Slice 3: tree規範化`（854）・`### Slice 4: record/replay`（860）・
    `### Slice 5: audit core`（948）・`### Slice 6: VM conformance`（3461）・`## 15. 受入基準`（4937）・`### 15.1 決定性`（4941）・`### 15.2 fake host・record/replay`（4953）・`### 15.3 audit完全性`（4962）・
    `### 15.4 redaction`（4976）・`### 15.5 tree/VM differential`（4985）・`## 16. Phase完了条件`（5014）がある。§15 に受入 ID は無く、箇条（`- ` で始まる行）は 15.1 が 9、15.2 が 6、15.3 が 11、15.4 が 6、15.5 が 5 である（各見出しから次の見出しまでの `- ` の行を数えた）。
  - `docs/embedding-api.md` の `## 15. 受入基準`（1954 行）の表で Phase の列が 6 だけのものは EMB-AT-23 だけで、5・6 を含むのは EMB-AT-10（`2〜6`）・EMB-AT-17（`1/5`）である。
    `docs/capability-model.md` の `## 19. 受入基準`（1896 行）の表で 6 を含むのは CAP-AT-22・24（`2/6`）・30（`6`）で、22・24 の原文が「Phase 6で」「Phase 6でも」の部分を持つ（Q3 の材料）。
  - ロードマップの Phase 5・6 の行（`docs/roadmap.md:27-28`）の完了 gate 列は節・slice の文章で、`docs/phase-gates.toml` を参照しない。本書の逸脱一覧の §19 の行（53 行）は延期先を「Phase 5〜7 は phase-gates-c」とする（本 PR で Phase 5・6 を phase-gates-c、Phase 7 を phase-gates-c2 に直した）。
  - [脅威モデル](threat-model.md) §11 は TM-AT-10・11 を「（Phase 6）」、TM-AT-03 stress を「（Phase 7）」と書く（`docs/threat-model.md:246-247・252`）。ロードマップの Phase 6・7 の列は threat-model を挙げない。

- **決定記録（判断役が選択（PR #847）、Q1=A・Q2=A・Q3=A）:**
  - Q1=A（分け方）: 本スライスを Phase 5・6 にし、Phase 7 を phase-gates-c2（`todo`）に分ける。理由: `slices.toml` の見積もり（「大きければ設計で Phase ごとに分ける」）と phase-gates-a 小節（「b・c は a の結果で見積もり直す」）に沿う。
    Phase 5・6 は 1 つの spec（[決定性・実行時監査仕様](determinism-and-audit.md) §14〜§16）から `[[unnumbered]]` に写す行が大半で、要素の対応表が要る `[[gate]]` は 4 行、Phase 7 は別の spec（本書 §17）の `[[gate]]` 15 行で対応表が手間の大半になり、
    突き合わせる原文と手間の種類で切れる。レビュー役が原文と行を 1 回で突き合わせられる大きさにするのは再現可能な検証（[マニフェスト](manifesto.md)原則 9）と[開発ループ手順書](loop-runbook.md) §14.1 に合う。Phase 単位なので §19.3 の 4 の出力は Phase ごとに全数を表す。
    採らなかった B（分けずに 1 本）は、65 行超で 2 つの spec と 19 行の対応表を 1 本の PR で突き合わせることになり、phase-gates-a の実装 PR が対応表の不足で 2 度 `blocked` になった形（issue #560・#574）を大きくする。
    C（Phase ごとに 3 本）は、Phase 5 と 6 が同じ spec の同じ節（§14〜§16）を同じ読み方で開くので、分けても突き合わせは軽くならず PR が 1 本増えるだけである（原則 8）。
  - Q2=A（受入 ID の無い条件の粒度）: §15 の箇条を 1 箇条 1 行、§14 の Slice を 1 slice 1 行（その下の実装スライス小節の受入 ID には開かない）、§16 の段落を Phase ごとに 1 行にし、第2〜6・7〜12節には別の行を置かない。
    理由: §19.2 は節・slice で書かれた gate をその節・slice の受入基準に開き、受入 ID の無い条件を `[[unnumbered]]` に 1 行ずつ置くとし、Determinism §15 冒頭の「Phase 5/6実装完了には次をすべて自動化する」が目標の章の受入基準に当たる。
    箇条ごとなら残りを 1 条件ずつ数えられる（原則 9、「現在地の扱い」）。Slice を 1 行にするのは `docs/phase-gates.toml` の Phase 1 の E1〜E6 と同じ形で、実装スライス小節は経緯の記録で目標として読まない（tsumugi の `CLAUDE.md`「spec の読み方」）。
    第2〜6・7〜12節の目標のうち §15・§16 に無いものが一覧に現れないことは、範囲外の「探し方の限界」に書いてあり隠れない。
    採らなかった B（1 章 1 行を足す）は、「章の目標どおり」の 11 行が何を満たせば消えるかを原文から決められず、§15 の箇条と重なって同じ条件を 2 度数える。C（§15 を小節ごとに 1 行）は、1 行に 5〜11 個の条件がまとまり未解決の条件の数が見えなくなるので、原則 9・「現在地の扱い」に反しうるとして外した。
  - Q3=A（CAP-AT-22・24 の Phase 6 の部分）: その部分だけを範囲にした行を Phase 6 の `[[gate]]` に置く（EMB-AT-23・CAP-AT-30 と合わせて 4 行）。理由: [Capability Model仕様](capability-model.md) §19 の表はこの 2 つの Phase の列を `2/6` とし、
    原文が「Phase 6でsink eventも同じ」「Phase 6でも別eventを追加せずcanonical schemaとfail-closedを維持」と分けて書く。phase-gates-b 小節の実装範囲 2 は Phase 2 の行からこの部分を外すので、置かなければどの Phase の残りにも数えられず、残りを少なく見せる（原則 9、「現在地の扱い」）。
    内容はロードマップの Phase 6 の列が挙げる第7〜12節（§9 redaction、§7・§10 の schema と fail-closed）の受入に当たり、範囲を絞る根拠は「原文が Phase N で分けるときだけ」（判断役が選択（PR #580）、Q1=A。判断役が選択（PR #831）、Q2=A）と揃う。
    列が名指ししない ID を足さない PR #831 の Q4=A・EMB-AT-14 の記録とは、原文が Phase を書き分けている点で分かれる。採らなかった B（置かずに探し方の限界に書く）は、原文が Phase 6 と名指しする部分が Phase 2 でも Phase 6 でも残りに数えられない。
- **決定記録（判断役が選択（PR #853）、Q1=A。実装 PR #853 のレビュー役の確かめ d7db6cd〔Gemini の指摘 G1〕の問い。判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/853#issuecomment-8044018437 、判断 https://github.com/kamonabe1927/Tsumugi/pull/853#issuecomment-8044058040 ）:** CAP-AT-22 の Phase 6 の行を `tests = []` にし、`tests/audit_redaction.rs` の ahf_at_03 と `tests/audit_hostcall.rs` の ahf_at_03_shape_follows_descriptor_metadata・`tests/sync_run_host_call.rs` の ahf_at_04_reevaluated_sync_call_does_not_leak_into_unconsumed_result を「部分を確かめるテスト」として `note` に移し、結果側の Omit・TypeOnly を fake secret で確かめていないと書く。Phase 6 は `満たした 0 / 全 4（残り 4。ID 未採番 19）` になる（PGC-AT-03 の `全` が 4・`ID 未採番` が 19 は変わらない）。
  理由: 実装範囲 2・PGC-AT-02（テストの無い要素が 1 つでも残る ID は `tests = []`）と、マニフェスト原則 9・優先順位の表「再現可能な検証 > 根拠のない性能・安全性の主張」・「現在地の扱い」（再現可能なテストで裏付けられるまで保証として扱わない）。原文（capability-model §19 の「Phase 6でsink eventも同じ」）の範囲は、sink に届く event のどこにも 3 つの policy で fake secret の本文が出ないことで、sink event は request（引数）と response（結果）の両方を運ぶ。ahf_at_03 は結果が LengthOnly だけで、ahf_at_03_shape_follows_descriptor_metadata は結果の Omit の形を見るが fake secret の不在を見ず、ahf_at_04 は消費されない pending の結果の TypeOnly の形を見るが fake secret を使わない。
  採らなかったもの: B（引数側で 3 つとも確かめているので「満たした」のまま、`note` の書き方だけ直す）は、原文が引数と結果を分けていないことが結果側を範囲の外に置く根拠にならず、範囲を絞ってよいのは原文が「Phase N で」と書き分けているときだけ（実装範囲 2）で、確かめていない経路を残して数えると保証を過大に見せうる（原則 9）。C（2 本を `tests` に足して「満たした」のまま）は、足す 2 本が形を見るテストで結果側の Omit・TypeOnly を fake secret で確かめず、テストの無い要素が残るので B と同じ。

### phase-gates-b2 実装スライス（Phase の完了 gate の一覧に Phase 3・4 の受入 ID と未採番の条件を載せる）

issue #547 を受け入れて足した §19 の一覧の 4 本目（phase-gates-b 小節の分け方の表で、phase-gates-b から Phase 3・4 を分けたもの。判断役が選択（PR #831）、Q1=A）。目標は §19。
Phase 3・4 の gate の正本（[ロードマップ](roadmap.md)の列）は [実行予算・協調実行仕様](execution-control.md)の節と EMB-AT-21・22 を挙げ、execution-control は目標の章に受入 ID を採番していない（§15 は箇条だけ）。
そのため Phase 5・6（phase-gates-c）と同じく、行の大半は §15 の箇条を `[[unnumbered]]` に写すもので、要素の対応表が要る `[[gate]]` は 6 行である。合わせて 47 行で phase-gates-c（49 行、`[[gate]]` 4 行）と同じ程度なので、
本スライスはこれ以上分けない（下の「想定の変更規模」）。

- **Phase 3・4 の gate の開き方**（ロードマップの Phase 3 の列「第3〜8・10・15.1〜15.3・16節、EMB-AT-21」と Phase 4 の列「第6.2・9・11〜12・15.3〜15.5・16節、EMB-AT-22」を §19.2 のとおり開く）:
  - **§15 の箇条**（execution-control `## 15. 境界受入テスト` の冒頭「実装完了には、通常unit testに加えて次をすべて自動化する」）: 1 箇条 1 行の `[[unnumbered]]` に置き、`source` はその箇条の見出し
    （例 `{ doc = "docs/execution-control.md", section = "15.1 budget" }`）。§15.5 の引用の段落（「PR-6c 線引き」）は箇条でなく経緯の記録なので行にしない。
    第3〜12節（目標の章）には別の行を置かない。章の目標を確かめる条件は §15 の箇条と §16 の段落が持つ（判断役が選択（PR #852）、Q2=A。phase-gates-c の決定記録（判断役が選択（PR #847）、Q2=A）と同じ形）。
    - Phase 3: `15.1 budget`（7 箇条）・`15.2 heap`（5）・`15.3 state・race`（9）の 21 行。
    - Phase 4: `15.3 state・race`（9 箇条）・`15.4 fairness・backpressure・host`（6）・`15.5 differential`（3）の 18 行。
    - §15.3 は両方の列が挙げる（Phase 3 の「15.1〜15.3」と Phase 4 の「15.3〜15.5」）ので、9 箇条を Phase 3 と Phase 4 の両方に置く（判断役が選択（PR #852）、Q1=A）。
  - **§16 の段落**: Phase ごとに 1 行（`source` は `"16. 完了条件"`）。Phase 3 の段落と Phase 4 の段落（「VMは…experimentalのままとする」の文を含む）をそれぞれ写す。
  - **EMB-AT-21**（[組み込みAPI仕様](embedding-api.md) §15、Phase の列 3）・**EMB-AT-22**（同、列 4）: 列が名指しするので、それぞれ Phase 3・Phase 4 の `[[gate]]` に置く（`source` は `"15. 受入基準"`）。
  - **原文が「Phase 3で」と書き分けている部分**（判断役が選択（PR #852）、Q3=A）: [Capability Model仕様](capability-model.md) §19 の CAP-AT-04（「Phase 3で旧実行だけCancelled」）・CAP-AT-19（「Phase 3でfuel N-1/N/N+1」）・
    CAP-AT-21（「Phase 3でresult N+1 BudgetExceeded」）と、embedding §15 の EMB-AT-12（「Phase 3でloop/host call境界cancelを各1 terminalにする」）の Phase 3 の部分だけを範囲にした行を Phase 3 の `[[gate]]` に置く
    （`source` は `"19. 受入基準"`・`"15. 受入基準"`）。phase-gates-b の Phase 2 の CAP-AT-04・19・21 の行はこの部分を範囲外としている（`docs/phase-gates.toml` の該当行の `note`）。
    EMB-AT-12 の行は「Phase 3で」の文言の部分だけを範囲にし、Phase 1 の部分（「pre-cancelは命令0」）は含めない。
  - 置かないもの:
    - [脅威モデル](threat-model.md) §11 の Phase 3 の TM-AT（TM-AT-05・06・08・13・16・18・19）。列が threat-model を挙げない。phase-gates-b の決定記録（判断役が選択（PR #831）、Q4=A）と同じ扱い。
    - Phase の列が 3 だけの CAP-AT-07（input）・08（output）・15（file read/write）・17（source）の N-1/N/N+1。列が capability-model もこの 4 つの ID も挙げず、原文に「Phase 3で」の書き分けも無い（判断役が選択（PR #852）、Q4=B）。budget の境界の条件そのものは §15.1 の箇条（「全fieldについてlimitちょうどが成功し…」）が Phase 3 の `[[unnumbered]]` に入る。
    - EMB-AT-07・08（Phase の列 `1〜4`）・EMB-AT-10（`2〜6`）・EMB-AT-16（`1〜3`）と CAP-AT-09（`2/3`）。原文に「Phase 3で」「Phase 4で」の書き分けが無く、列も名指ししない（phase-gates-b の EMB-AT-14 の決定記録、phase-gates-c の EMB-AT-10・17 と同じ扱い）。
      どれも Phase 1 または Phase 2 の `[[gate]]` に原文の全体を範囲にした行がある。
    - Capability §20 の「Phase 3/4」の項と embedding §16 の段落。前者は execution-control を正本とするとだけ書き、後者に Phase 3・4 の段落は無い。
- **実装範囲**:
  1. `docs/phase-gates.toml` の Phase 2 の行の後に `# ── Phase 3（…）──`・`# ── Phase 4（…）──` の見出しのコメントと、上の開き方の行を足す。
     Phase 3: `[[gate]]` 5 行〔EMB-AT-21・EMB-AT-12・CAP-AT-04・19・21〕、`[[unnumbered]]` 22 行（§15.1〜§15.3 の 21 箇条と §16 の 1 行）。
     Phase 4: `[[gate]]` 1 行〔EMB-AT-22〕、`[[unnumbered]]` 19 行（§15.3〜§15.5 の 18 箇条と §16 の 1 行）。
     冒頭のフィールド定義と、ほかの Phase の行は変えない。`[[unnumbered]]` の `note` は原文の箇条をそのまま写し、要約で条件を落とさない。Phase 3 と Phase 4 の §15.3 の行は同じ文を写す。
  2. `[[gate]]` 6 行の `tests` と `open` は phase-gates-a 小節の実装範囲 2 と同じ基準で置く（`tests` には受入 ID のその Phase の範囲を全体として確かめるテストだけを置き、受入 ID の原文を要素ごとに分けて、テストの無い要素が 1 つでも残る ID は
     `tests = []` にして部分を確かめるテストの名前と確かめていない部分を `note` に書く。逸脱一覧に行が残る ID は、その行を直すスライスを `open` に書く。直すスライスが無ければ `open` を空にし、`note` に逸脱一覧の行を指す）。
     範囲を原文より絞ってよいのは原文が「Phase N で」と分けて書いているときだけ（phase-gates-a の決定記録（判断役が選択（PR #580）、Q1=A））で、本スライスで絞るのは CAP-AT-04・19・21・EMB-AT-12（「Phase 3で」の部分だけを要素に分ける）である。
     EMB-AT-21・22 は列が 3 または 4 だけなので原文の全体を範囲にする。
     逸脱一覧は [実行予算・協調実行仕様](execution-control.md)・[Capability Model仕様](capability-model.md)・[組み込みAPI仕様](embedding-api.md)の各表を見る（EMB-AT-22 の状態機械は execution-control §9 の逸脱の行が多い）。
     文書の記述を求める行（「明記される」の形）が出たら、§19.2 の TM-AT-12 の決定記録（PR #716、Q2=B）を根拠に一般化するかを判断の候補にして止まる（設計時点の 6 行の原文には見当たらない）。
  3. [ロードマップ](roadmap.md)のマイルストーン表の Phase 3・4 の「完了 gate」列を、Phase 0〜2 と同じ形（「受入 ID の一覧とテストの対応は `docs/phase-gates.toml` の Phase 3（元の gate: …）」）に直す。元の gate の文章は残してよいが、残りの数は書かない（§19.1）。
  4. 本書の逸脱一覧の §19 の行から Phase 3・4 を外し、まだ行の無い Phase と延期先だけを書く形に直す（実装の時点の main で、phase-gates-c・c2 が done かを見て残る Phase を書く）。
- **範囲外**: Phase 5〜7 の行（phase-gates-c・c2）と Phase 0〜2 の行（ほかの行の `note` に「Phase 3 は範囲外」と書いてあっても直さない）。§19.2・§19.3・`tests/phase_gates_contract.rs` の検査の中身。§19.4 の各項目。
  足りない要素を確かめるテストを書くこと（行は `tests = []` か `open` にして残りに数える）。[実行予算・協調実行仕様](execution-control.md)の §15 の箇条に受入 ID を振ること（各 spec の設計で行う。§19.2 の決定記録（PR #558、Q3=A））。
  execution-control・Capability・Embedding の逸脱一覧の行を足す・消すこと（行が残る ID を `open`・`note` で指すだけ）。§14 の実装スライス小節（F-1・F-2・fuel-bulk-charge など）の受入 ID を一覧に入れること（列が §14 を挙げない。小節は経緯の記録で目標として読まない）。
  探し方の限界: 開き方は、ロードマップの Phase 3・4 の列と、execution-control §15・§16、Embedding §15・Capability §19 の表の Phase の列と原文の「Phase 3で」「Phase 4で」の文言を読んで決めた（目で数え、箇条は各見出しから次の見出しまでの `- ` で始まる行を数えた）。
  ほかの spec の受入 ID で Phase 3・4 を名乗るもの（threat-model §11 の TM-AT-05・06・08・13・16・18・19、CAP-AT-07・08・15・17、EMB-AT-07・08・10・16、CAP-AT-09）は Phase 3・4 の一覧に現れない（EMB-AT-07・08・10・16・CAP-AT-09 は Phase 1・2 の行にある）。
  TM-AT-05・06・08・13・16・18・19 と CAP-AT-07・08・15・17 はどの Phase の一覧にも現れない（Q4=B）。
  EMB-AT-12 の Phase 1 の部分（「pre-cancelは命令0」）は、ロードマップの Phase 1 の列（EMB-AT-01〜09・13・15〜17）が挙げないので、どの Phase の一覧にも現れない。
  execution-control 第3〜12節の目標のうち §15・§16 に書かれていないものは一覧に現れない。これらをどの Phase の gate に入れるか（ロードマップの列を変えるか、execution-control に受入 ID を振るか）は本スライスでは決めない。
- **受入基準（phase-gates-b2）**:
  - **PGB2-AT-01**（行の過不足）: `docs/phase-gates.toml` の Phase 3 の `[[gate]]` の `id` の集合が EMB-AT-21・EMB-AT-12・CAP-AT-04・19・21 と一致し、`[[unnumbered]]` が §15.1・§15.2・§15.3 の箇条ごとの 21 行と §16 の 1 行の 22 行である。
    Phase 4 の `[[gate]]` の `id` の集合が EMB-AT-22 と一致し、`[[unnumbered]]` が §15.3・§15.4・§15.5 の箇条ごとの 18 行と §16 の 1 行の 19 行である。どちらの Phase も同じ `phase` と `id` の組が 1 行だけで、
    各行の `source` の見出しが完全一致で存在し、`[[gate]]` の `id` がその節の本文に現れる。確かめ方: `cargo test --test phase_gates_contract`（§19.3 の 1〜3）と、PR 本文に開き方と行の対応（ロードマップの列の項目と §15 の箇条ごとに、置いた行の `id` または `[[unnumbered]]` の `note`）を書き、
    レビュー役が execution-control §15・§16・Embedding §15・Capability §19 の原文と突き合わせる。
  - **PGB2-AT-02**（tests の基準）: `tests` が空でない Phase 3・4 の `[[gate]]` の行は、紐づけたテストが受入 ID のその Phase の範囲を全体として確かめる（実装範囲 2 の基準）。テストの無い要素が残る行は `tests = []` で、
    `note` に部分を確かめるテストの名前と確かめていない部分がある。CAP-AT-04・19・21・EMB-AT-12 の行は、絞る根拠になる原文の「Phase 3で」の箇所を対応表に引く。確かめ方: 行ごとの対応表
    （原文の要素、要素ごとに紐づけたテスト、テストの無い要素）を実装 PR の本文に書き、レビュー役が受入 ID の原文と突き合わせる（phase-gates-a の PGT-AT-04 と同じ形）。
  - **PGB2-AT-03**（数）: `cargo test --test phase_gates_contract -- --nocapture` の Phase 3 の行の `全` が 5・`ID 未採番` が 22、Phase 4 の行の `全` が 1・`ID 未採番` が 19 になる。ほかの Phase の行は実装前と同じ。
    確かめ方: 実装前後の出力を PR 本文に貼る。
  - **PGB2-AT-04**（参照と逸脱一覧）: ロードマップの Phase 3・4 の「完了 gate」列が `docs/phase-gates.toml` の Phase 3・4 を参照し、残りの数を書かない。本書の逸脱一覧の §19 の行が Phase 3・4 を挙げない。
    `cargo test`（`slices_contract`・`phase_gates_contract` を含む）がすべて通る。確かめ方: 差分と CI。
- **想定の変更規模**: `src/` の差分は 0 行。`docs/phase-gates.toml` +220〜310 行（47 行のエントリ。うち要素の対応表が要る `[[gate]]` は 6 行）、ロードマップ 2 行、本書の逸脱一覧 1 行。テストの変更は無い。
  触る仕組みは文書の契約テストの入力 1 つ、受入基準は 4 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。手間の大半は `[[unnumbered]]` 41 行の原文の写しと、`[[gate]]` 6 行の対応表である
  （phase-gates-b は `[[gate]]` 32 行の対応表を 1 本で通し、phase-gates-c は 49 行を 1 本にした〔判断役が選択（PR #847）、Q1=A〕ので、分けない）。言語の挙動・課金・監査を変えないので、§14.1 の tree と VM の規則は当たらない。
- **触る trust boundary と脅威**: 該当なし。文書だけを足し、[脅威モデル](threat-model.md) §6 の B1〜B6 のどの境界の実行時の挙動も変えない。一覧は資源枯渇（TM-005・TM-008 ほか、budget・deadline・cancel の境界）の条件の現在地を数える観測で、
  確かめていない要素を「満たした」に数えないこと（PGB2-AT-02）と、ID の無い条件を全数の外に別に数えること（§19.2）が、保証の範囲を過大に見せない守りになる（[マニフェスト](manifesto.md)原則 9、「現在地の扱い」）。
- **設計時点の事実**（main 6f62bfb）:
  - `docs/phase-gates.toml` は Phase 0〜2 を持ち（Phase 2 は phase-gates-b で足した `[[gate]]` 32 行・`[[unnumbered]]` 9 行）、`cargo test --test phase_gates_contract -- --nocapture` の出力は
    `Phase 0: 満たした 1 / 全 2（残り 1。ID 未採番 2）`、`Phase 1: 満たした 4 / 全 13（残り 9。ID 未採番 6）`、`Phase 2: 満たした 7 / 全 32（残り 25。ID 未採番 9）`、Phase 3〜7 は `一覧なし` で、5 テストが通る（設計役が手元で実行した）。
  - Phase 2 の CAP-AT-04 の行（`docs/phase-gates.toml:256-261`）の `note` は「「旧実行だけ Cancelled」は Phase 3」、CAP-AT-19 の行（337-342）は「Phase 3 の fuel N-1/N/N+1 は範囲外」、CAP-AT-21 の行（351-356）は「「Phase 3で result N+1 BudgetExceeded」を除く」と書き、
    この部分は今どの Phase の行の範囲にも入っていない（Q3 の材料）。Phase 1 の `[[gate]]` は EMB-AT-01〜09・13・15〜17 で（84〜176 行）、EMB-AT-12 の行はどの Phase にも無い。
  - `tests/phase_gates_contract.rs` の `section_body`（33 行〜）は code fence の中の `#` を見出しに数えず、見出しの `#` を除いて前後の空白を落とした文字列と完全一致で探す。`check`（97 行〜）は `[[unnumbered]]` の行でも Phase の数の行を作る。
    `pgt_at_01_shape_violations_are_reported` などの 4 テストは埋め込みの文字列を使い `docs/phase-gates.toml` を読まないので、行を足しても期待値は変わらない（phase-gates-c 小節の設計時点の事実と同じで、main 6f62bfb でも同じ）。
  - 見出し: `docs/execution-control.md` に `## 15. 境界受入テスト`（6327 行）・`### 15.1 budget`（6331）・`### 15.2 heap`（6341）・`### 15.3 state・race`（6349）・`### 15.4 fairness・backpressure・host`（6361）・`### 15.5 differential`（6370）・
    `## 16. 完了条件`（6403）が 1 つずつある。§15・§16 に受入 ID は無い。箇条（`- ` で始まる行）は 15.1 が 7、15.2 が 5、15.3 が 9、15.4 が 6、15.5 が 3 である（15.5 の引用の段落の `> - ` の行は数えない）。§16 は Phase 3・Phase 4 の 2 段落である。
  - `docs/embedding-api.md` の `## 15. 受入基準`（1955 行）の表で Phase の列が 3 だけのものは EMB-AT-21、4 だけのものは EMB-AT-22 で、3・4 を含むのは EMB-AT-07・08（`1〜4`）・10（`2〜6`）・12（`1/3`）・16（`1〜3`）である。原文が「Phase 3で」の部分を持つのは EMB-AT-12 だけである。
    embedding §16 に Phase 3・4 の段落は無い。
  - `docs/capability-model.md` の `## 19. 受入基準`（1896 行）の表で 3 を含むのは CAP-AT-04・09・19・21（`2/3`）と 07・08・15・17（`3`）で、4 を含むものは無い。原文が「Phase 3で」の部分を持つのは 04・19・21 である。
    §20 の「Phase 3/4」の項は「finite budget/controlとcooperative `Pending`は実行予算・協調実行仕様を正本とし」とだけ書く。
  - [脅威モデル](threat-model.md) §11 の `### Phase 3、6、7およびOS隔離` は TM-AT-05・06・08・13・16・18・19 を「（Phase 3）」または「（Phase 3/OS）」と書く（`docs/threat-model.md:243-251`）。ロードマップの Phase 3・4 の列は threat-model を挙げない。
  - ロードマップの Phase 3・4 の行（`docs/roadmap.md:25-26`）の完了 gate 列は節・受入 ID の文章で、`docs/phase-gates.toml` を参照しない。本書の逸脱一覧の §19 の行（53 行）は延期先を「Phase 3・4 は phase-gates-b2」とする。

- **決定記録（判断役が選択（PR #852）、Q1=A・Q2=A・Q3=A・Q4=B）:**
  - Q1=A（§15.3 の置き場所）: §15.3 の 9 箇条を Phase 3・Phase 4 の両方に置く。理由: ロードマップの列は Phase 3 が「15.1〜15.3」、Phase 4 が「15.3〜15.5」で、どちらも §15.3 を節ごと挙げる（`docs/roadmap.md:25-26`）。
    §19.2 は同じ条件を「完了 gate に挙がる Phase ごとに 1 行」持つ形を認めており、Phase 1・2 の EMB-AT-15・16 が同じ原文の全体を両方の Phase に持つ前例（判断役が選択（PR #831）、Q3=A）と揃う。数は Phase ごとに出るので、1 つの Phase の中で 2 度数えない（[マニフェスト](manifesto.md)原則 9、「現在地の扱い」）。
    採らなかった B（箇条の中身で Phase に振り分ける）は、振り分けの根拠が原文（列・§15.3・§16）に無く、判断役・設計役の読みが一覧に入る。C（Phase 4 にだけ置く）は、Phase 3 の列が挙げる条件を Phase 3 の残りから外し、未解決を少なく見せうる（原則 9 に反しうるので外した）。
  - Q2=A（受入 ID の無い条件の粒度）: §15 の箇条を 1 箇条 1 行、§16 の段落を Phase ごとに 1 行にし、第3〜12節には別の行を置かない。理由: execution-control §15 冒頭の「実装完了には…次をすべて自動化する」が目標の章の受入基準に当たり、
    §19.2 の「受入 ID が採番されていない条件は `[[unnumbered]]` に 1 行ずつ」のとおりになる。phase-gates-c の決定記録（判断役が選択（PR #847）、Q2=A）と同じ読み方で、同じ形の spec を Phase によって別の粒度にしない。
    §15・§16 に無い章の目標が一覧に現れないことは「探し方の限界」に書いてあり隠れない（原則 9）。採らなかった B（列が挙げる節ごとにも 1 行）は、節ごとの行が何を満たせば消えるかを原文から決められず、§15 の箇条と同じ条件を 2 度数える。
    C（§15 を小節ごとに 1 行）は、1 行に 3〜9 個の条件がまとまり未解決の数が見えなくなる（原則 9・「現在地の扱い」に反しうるので外した）。
  - Q3=A（「Phase 3で」の部分）: CAP-AT-04・19・21・EMB-AT-12 の「Phase 3で」の部分だけを範囲にした行を Phase 3 の `[[gate]]` に置く。理由: 原文（`docs/capability-model.md:1903・1918・1920`、`docs/embedding-api.md:1970`）が「Phase 3で」と書き分けており、
    Phase 2 の CAP-AT-04・19・21 の行の `note` はこの部分を範囲外にしている（`docs/phase-gates.toml:261・342・356`）。置かなければ、同じ ID の一部がどの Phase の残りにも数えられない（原則 9、「現在地の扱い」）。
    線引きは既存の決定記録（判断役が選択（PR #580）、Q1=A。判断役が選択（PR #831）、Q2=A。判断役が選択（PR #847）、Q3=A。「原文が Phase N で分けるときだけ部分を行にする」）のとおりで、新しい規則を足さない。
    設計で守ること: 範囲は「Phase 3で」の文言の部分だけにし、EMB-AT-12 の Phase 1 の部分（「pre-cancelは命令0」）は行に含めず「探し方の限界」に残す。
    採らなかった B（置かずに探し方の限界に書く）は、原文が Phase 3 と名指しする部分が一覧のどこにも現れず、Phase 2 の行が範囲外とした部分が宙に浮く（PR #847 の Q3 で同じ理由で外した）。
  - Q4=B（Phase の列が 3 だけの CAP-AT-07・08・15・17）: Phase 3 の `[[gate]]` に置かず、「探し方の限界」に一覧に現れないことを書く（設計役の推奨は A で、判断役が B を選んだ）。理由: §19 の一覧はロードマップの「完了 gate」列を開くもので（§19 冒頭・§19.2）、
    Phase 3 の列は capability-model もこの 4 つの ID も挙げない。既存の線引きは「列（または列が名指しする slice）が挙げる ID」と「原文が『Phase N で』と書き分ける部分」の 2 つだけで（判断役が選択（PR #831）、Q4=A・レビュー指摘 1 の Q1=A。判断役が選択（PR #847）、Q3=A）、
    この 4 つはどちらにも当たらない。A の根拠（Phase の列が 3 だけで、内容が列の挙げる節の受入に当たる）は、本小節が「置かないもの」にした threat-model §11 の TM-AT-05・13・16・19（どれも「（Phase 3）」だけで、内容は fuel・host call cost・catch 不能・source byte の N-1/N/N+1。
    `docs/threat-model.md:243-251`）にも同じく当てはまるので、A を採ると同じ小節の中で扱いが食い違い、完了 gate の正本（ロードマップの列）と一覧も食い違う。足すならロードマップの列を変える設計が先に要る（PR #831 の Q4=A の理由と同じ）。
    一覧に現れないことは「探し方の限界」に残り（原則 9）、Phase 3 の `[[unnumbered]]` には §15.1 の「全fieldについてlimitちょうどが成功し、同一操作の`+1`が対応する`BudgetExceeded`になる」が入るので、budget の境界の条件そのものは Phase 3 の残りに数えられる。
    設計で守ること: 行の数（実装範囲 1・PGB2-AT-01・03、見積もり、`slices.toml` のコメント）を Phase 3 の `[[gate]]` 5 行〔EMB-AT-21・EMB-AT-12・CAP-AT-04・19・21〕にし、「探し方の限界」に CAP-AT-07・08・15・17 がどの Phase の一覧にも現れないことを TM-AT と並べて書く。
    採らなかった A（Phase 3 の `[[gate]]` に置く）は、マニフェストには反しないが、列が名指しせず原文の書き分けも無い ID を一覧だけが足す新しい規則になり、TM-AT を置かない扱いと両立しない。
- **決定記録（phase-gates-b の取り消しのあとの扱い。判断役が選択（PR #852）、2026-12-26 の Q1=A。上の Q1〜Q4〔2026-12-24〕とは別の Q）:**
  - Q1=A: phase-gates-b の実装 PR #846 が取り消され（PR #854、main 2ffa01c で `phase-gates-b` は `blocked`）、本スライスの依存が `done` でなくなったので、`phase-gates-b2` を `todo` に戻す（`depends_on` は変えない）。
    小節・受入基準・上の決定記録・`spec`・`acceptance`・`design_pr` は消さない。上の「設計時点の事実」は main 6f62bfb の記録のまま書き換えない（main 2ffa01c の `docs/phase-gates.toml` に Phase 2 の行は無く、`phase =` の値は 0・1・5・6 だけ）。
    理由: [文書運用ガイド](documentation-guide.md)「ready の条件」3（`depends_on` のスライスがすべて `done`）を今は満たせない。小節は Phase 2 の行を前提にしており（実装範囲 1「Phase 2 の行の後に」、設計時点の事実の行番号と `Phase 2: 満たした 7 / 全 32`）、
    ready の条件 6 を今の main で満たしたことにしない。決定記録と小節と、取り消しで前提が崩れた経緯が残る（[マニフェスト](manifesto.md)原則 9）。
    設計で守ること: `ready` に戻す設計 PR では、phase-gates-b が `done` になった時点の main で、Phase 2 の行の数・`note`・行番号・`phase_gates_contract` の出力を取り直す。
    採らなかった B（PR を開いたまま phase-gates-b の完了を待つ）は、CI が赤の PR が `loop:design` の枠（手順書 §4）を塞ぎ、phase-gates-b の目覚めの PR を出せなくなる。
    C（`depends_on` を phase-gates-a に変えて書き直す）は、Q3=A の前提（Phase 2 の行の `note` が範囲外にした部分を切り出す）を変える設計のやり直しになり、phase-gates-b の `sleep_round` は 1 で依存の組み直しを比べる場面（loop-guard §4.5）でもない。
    D（PR を閉じる）は、決定記録と小節が main に残らず同じ判断をやり直す（原則 9 で A に劣る）。

### phase-gates-c2 実装スライス（Phase の完了 gate の一覧に Phase 7 の受入 ID と未採番の条件を載せる）

issue #547 を受け入れて足した §19 の一覧の 5 本目（phase-gates-c 小節の分け方の表で、phase-gates-c から Phase 7 を分けたもの。判断役が選択（PR #847）、Q1=A）。目標は §19。
[ロードマップ](roadmap.md)の Phase 7 の列「第6節 matrix、第17節 VRO-AT-01〜15、第18節」を §19.2 のとおり開く。`[[gate]]` 15 行と `[[unnumbered]]` 21 行の 36 行で、phase-gates-c（49 行）より少ないので分けない。
Phase 2〜4 の行（phase-gates-b・b2）には依存しない。

- **Phase 7 の gate の開き方**（判断役が選択（PR #885）、Q1=A・Q2=A・Q4=A。下の決定記録）:
  - **§17**: VRO-AT-01〜15 を `[[gate]]` に 1 行ずつ置く（15 行。`source` は `"17. 最終受入基準"`）。範囲は原文の全体で、絞らない（「Phase N で」の書き分けが無い）。
  - **§6 の matrix**: VRO-AT の原文が matrix の名前か観点を挙げている条件は、その VRO-AT の行の要素にする。挙げていない条件だけを `[[unnumbered]]` に 1 条件 1 行で置く（16 行）。

    | 節 | VRO-AT の行の要素にするもの | `[[unnumbered]]` に置くもの |
    |---|---|---|
    | 6.1 | 冒頭の 2 段落（`CapabilitySet::empty()` が既定、各 row は他 authority なしで単独検証、deny 時は adapter・callback・OS call が 0、拒否の結果が catch 可能な error か terminal `Denied` か）・表の 14 行・「追加の必須条件」の 5 箇条のすべて（VRO-AT-06 の「Capability matrix」） | なし |
    | 6.2 | 冒頭の段落（N-1/N/N+1 と `N=0`、対象操作の前の拒否）・表の全 field・overflow の箇条・複合 reservation の箇条（VRO-AT-07）。`BudgetCharged` 合計・`Terminal.usage`・`BudgetPeaks` の一致の箇条（VRO-AT-08 の「budget」。§6.3 の budget の行と同じ条件） | 残りの 3 箇条（cumulative・live・per-item の区別、yield・pause・resume で total usage を補充しない、tree/VM の charge point・N 境界・terminal reason の一致） |
    | 6.3 | lifecycle・host call・budget・cooperation・sink failure・redaction の 6 行（VRO-AT-08） | capability・replay・drop/cancel の 3 行と、表の下の正式な event 名の段落の 4 行 |
    | 6.4 | 冒頭の段落（production backend は tree だけ、全行が 0 差分になるまで experimental、production 選択肢として宣伝しない）（VRO-AT-09） | 表の 9 行 |

    `source` は `"6.2 Budget N-1 / N / N+1"`・`"6.3 Audit completeness"`・`"6.4 Backend conformance"`。§6.4 の表の下の 2 段落（known deviations の決定記録、証拠にしないものの説明）は条件でないので行にしない。
  - **§18**: 4 箇条（Phase 7・AUD-022・AUD-045・配布・運用資材不足）を 1 箇条 1 行の `[[unnumbered]]` に置く（`source` は `"18. ロードマップ・AUD項目との対応"`）。最後の段落（未決定事項は残さない）は条件でないので行にしない。
  - **§4.1.1**: 「release（Phase 7）での引き上げ」の箇条を 1 行の `[[unnumbered]]` に置く（`source` は `"4.1.1 Windowsの保証レベル（開発フェーズとPhase 7の区別）"`）。列は §4.1.1 を挙げないが、同節が「この区別はロードマップのPhase 7完了gateに紐づく」と書く。
    同節の開発フェーズの箇条（退行検出・セキュリティ境界の健全性・先送りの作法）は行にしない。
  - 置かないもの: §16 の Slice 1〜7（列が挙げない。§18 の箇条が Slice を指す）、[脅威モデル](threat-model.md) §11 の TM-AT-03 stress（列が threat-model を挙げない。判断役が選択（PR #831）、Q4=A と同じ扱い）、
    CAP-AT-11（Phase の列 `2/7`）の独立した行（原文に「Phase 7で」の書き分けが無い。race の stress は §6.1 の「CAP-AT-01〜30のうち実装Phaseに該当する全項目」として VRO-AT-06 の要素に入れる）、E9（`5/7`。conformance は §6.4 の行が持つ）。
- **実装範囲**:
  1. `docs/phase-gates.toml` の末尾に `# ── Phase 7（…）──` の見出しのコメントと、上の 36 行を足す。冒頭のフィールド定義と、ほかの Phase の行は変えない。`[[unnumbered]]` の `note` は原文の箇条・表の行をそのまま写し、要約で条件を落とさない。
  2. `[[gate]]` の `tests`・`open` は §19.2 と、「phase-gates-b の目覚めの設計」の実装範囲 2・3 と同じ基準で置く。原文を要素に分け、要素ごとに「リポジトリのテストが assert で観測するか」を見る。
     - 1 つでもテストの無い要素か、逸脱一覧に行が残る要素があれば「満たした」に数えない。`tests = []` にし、直すスライスを `open` に書き、部分を確かめるテストの名前と確かめていない要素と逸脱一覧の行を `note` に書く。
     - 構造やコードの読みだけで成り立つ要素、片方の入口・片方の backend・一部の field や authority だけで確かめた要素は、テストの無い要素に数える。
     - リポジトリのテストで観測できない要素は、下の 3 のとおり扱う。
  3. **リポジトリのテストの外にある要素**（判断役が選択（PR #885）、Q3=A）: GitHub の設定（VRO-AT-01 の「required」、VRO-AT-03 の protected job・environment）、公開済みの成果物や cluster での実行（VRO-AT-10〜12・14・15）、
     「存在せず」「追加せず」の形（VRO-AT-13・15）は、確かめるテストが無いかぎりテストの無い要素に数える。CI の設定ファイルに job が書いてあること、GitHub API の応答、ファイルが今は無いことを見ただけでは「満たした」に数えない。見た事実を `note` に書くときは、テストの観測でないと分かる書き方にし、日付を添える。
  4. 設計時点の各行の見込みは次の表のとおり（15 行とも「満たした」に数えない）。実装の時点の main で各行を確かめ直し、違っていれば PR 本文に根拠を書く。

     | ID | 「満たした」に数えない理由 | `open` |
     |---|---|---|
     | VRO-AT-01 | `rust-version`・CI の job・required check を確かめるテストが無い | placeholder-aud-045 |
     | VRO-AT-02 | 逸脱一覧の coverage の行と、`docs`・`manifest` job の行 | placeholder-aud-045 |
     | VRO-AT-03 | 逸脱一覧の `uses:` の SHA pin の行。release workflow が無い | placeholder-aud-045 |
     | VRO-AT-04・05 | 逸脱一覧の fuzz・stress・資源制約・failure injection の行 | placeholder-aud-022 |
     | VRO-AT-06 | §6.1 の matrix を全 authority で確かめる harness が無い。CAP-AT-20 は [Capability Model仕様](capability-model.md) の逸脱一覧に行がある | placeholder-aud-022 |
     | VRO-AT-07 | 全 field の N-1/N/N+1 を確かめる harness が無い。String の counter に数えない body が[実行予算・協調実行仕様](execution-control.md) の逸脱一覧（§5.1〜§5.3 の `input`・`args()` の行）にある | placeholder-aud-022・fix-str-result-heap-track |
     | VRO-AT-08 | 監査の失敗で Terminal を append しない経路が[決定性・実行時監査仕様](determinism-and-audit.md) の逸脱一覧（§10.1/§10.2 の行）にある | placeholder-aud-022・audit-failed-terminal |
     | VRO-AT-09 | 「差分0まで」を backend の公開の条件として確かめるテストが無い。CLI の `--vm` は Engine API の opt-in（`allow_experimental_backend`）を通らない（[組み込みAPI仕様](embedding-api.md) の逸脱一覧の CLI の VM 経路の行） | placeholder-aud-022・cli-vm-engine-route |
     | VRO-AT-10・11 | 逸脱一覧の release の行。11 は README の install・uninstall の案内の行も | placeholder-aud-045 |
     | VRO-AT-12 | 逸脱一覧の OCI の行 | placeholder-aud-045 |
     | VRO-AT-13・14 | 逸脱一覧の Kubernetes の行 | placeholder-aud-045 |
     | VRO-AT-15 | 逸脱一覧の運用 SLO の行。service・Helm・CronJob が無いことを確かめるテストも無い | placeholder-aud-045 |

     VRO-AT-06〜08 は他の spec の受入 ID と逸脱一覧の全体に掛かる。`note` には上の例と、残りの正本（`docs/phase-gates.toml` の Phase 1〜6 の行と各 spec の逸脱一覧）を指すことだけを書き、行を写し切らない。`open` の列は当たるスライスの全数ではないので、`open` が空になっても、要素の対応表を作り直すまで「満たした」にしないことを 3 行の `note` に書く。
  5. ロードマップのマイルストーン表の Phase 7 の「完了 gate」列を、Phase 5・6 と同じ形（「受入 ID の一覧とテストの対応は `docs/phase-gates.toml` の Phase 7（元の gate: 第6節 matrix、第17節 VRO-AT-01〜15、第18節）」）に直す。残りの数は書かない（§19.1）。
  6. 本書の逸脱一覧の §19 の行から Phase 7 を外し、実装の時点でまだ行の無い Phase（設計時点なら Phase 2〜4）と延期先だけを書く形に直す。
- **範囲外**: Phase 2〜4 の行。§19.2・§19.3・`tests/phase_gates_contract.rs` の検査の中身。§19.4 の各項目。足りない要素を確かめるテスト・CI の job・release や Kubernetes の資材を作ること（`.github/` は凍結）。§6・§18・§4.1.1 の条件に受入 ID を振ること。各 spec の逸脱一覧の行を足す・消すこと（上の 6 を除く）。
  探し方の限界: 開き方は、列が挙げる §6・§17・§18 の原文と、`docs/*.md` を `Phase 7` の文字列で探した結果と、Embedding §14・Capability §19 の表の Phase の列に 7 を含む行から決めた。別の言い方で Phase 7 の条件を書いた箇所は残りうる。
  §16 の各 Slice の「受入」の箇条、§5 の表、§7〜§14 の目標のうち VRO-AT と §18 の原文に現れないものは、一覧に独立した行として現れない。上の見込みの表の逸脱一覧の行は、本書の逸脱一覧の全行と、他の spec は例として挙げた行だけを確かめたもので、VRO-AT-06〜09 に当たる行の全数ではない。
- **受入基準（phase-gates-c2）**:
  - **PGC2-AT-01**（行の過不足）: `docs/phase-gates.toml` の Phase 7 の `[[gate]]` の `id` の集合が VRO-AT-01〜15 と一致し、`[[unnumbered]]` が §6.2 の 3 行・§6.3 の 4 行・§6.4 の 9 行・§18 の 4 行・§4.1.1 の 1 行の 21 行である。
    確かめ方: `cargo test --test phase_gates_contract`（§19.3 の 1〜3）と、PR 本文に §6.1・§6.2・§6.4 の冒頭の段落、§6 の表の行と箇条、§6.3 の表の下の段落、§18 の箇条ごとに、置いた行か、要素として持つ VRO-AT の行を書き（どちらも無い段落・表の行・箇条を残さない）、レビュー役が原文と突き合わせる。
  - **PGC2-AT-02**（tests の基準）: 15 行の対応表（原文の要素、要素ごとに assert で観測するテスト、テストの無い要素、当たる逸脱一覧の行）が PR 本文にある。VRO-AT-06〜09 の要素には、上の開き方の表で「VRO-AT の行の要素にするもの」とした §6 の条件がすべて入る。テストの無い要素か逸脱一覧の行が残る行は `tests = []` で、`note` にその要素がある。
    「満たした」に数える行があれば、全要素にテストの assert がある。VRO-AT-06〜08 の `note` に実装範囲 4 の最後の文がある。確かめ方: レビュー役が対応表を §17・§6 の原文と突き合わせる。
  - **PGC2-AT-03**（数）: `cargo test --test phase_gates_contract -- --nocapture` の Phase 7 の行の `全` が 15、`ID 未採番` が 21 になる。ほかの Phase の行は実装前と同じ。確かめ方: 実装前後の出力を PR 本文に貼る。
  - **PGC2-AT-04**（参照と逸脱一覧）: ロードマップの Phase 7 の「完了 gate」列が `docs/phase-gates.toml` の Phase 7 を参照し、残りの数を書かない。本書の逸脱一覧の §19 の行が Phase 7 を行の無い Phase に挙げない。`cargo test`（`slices_contract`・`phase_gates_contract` を含む）がすべて通る。確かめ方: 差分と CI。
- **想定の変更規模**: `src/` の差分は 0 行。`docs/phase-gates.toml` +170〜240 行（36 行のエントリ）、ロードマップ 1 行、本書の逸脱一覧 1 行。テストの変更は無い。触る仕組みは文書の契約テストの入力 1 つ、受入基準は 4 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
  手間の大半は `[[gate]]` 15 行の対応表である。言語の挙動・課金・監査を変えないので、§14.1 の tree と VM の規則は当たらない。
- **触る trust boundary と脅威**: 該当なし。文書だけを足し、[脅威モデル](threat-model.md) §6 の B1〜B6 のどの境界の実行時の挙動も変えない。確かめていない要素を「満たした」に数えないこと（PGC2-AT-02）が、保証の範囲を過大に見せない守りになる（[マニフェスト](manifesto.md)原則 9、「現在地の扱い」）。
- **設計時点の事実**（main 4e6d8b4）:
  - `cargo test --test phase_gates_contract -- --nocapture` の出力は、Phase 0 が `満たした 1 / 全 2（残り 1。ID 未採番 2）`、Phase 1 が `満たした 3 / 全 13（残り 10。ID 未採番 6）`、Phase 5 が `満たした 0 / 全 0（残り 0。ID 未採番 26）`、Phase 6 が `満たした 0 / 全 4（残り 4。ID 未採番 19）`、Phase 2・3・4・7 が `一覧なし` で、5 テストが通る。
  - `tests/phase_gates_contract.rs` で `docs/phase-gates.toml` を読むのは `phase_gates_follow_field_definitions` だけで、問題の一覧が空かだけを assert し、数では失敗しない。残りの 4 テストは埋め込みの文字列を使う。行を足しても既存テストの期待値は変わらない。
    `open` の id は `slices.toml` にあり `done` でないことが要る（`check`）。placeholder を分割して id が消えるとこのテストが落ち、行の読み直しが起きる。Phase 1 の行も `placeholder-e10-scheduler-facade-unify` を `open` に置いている。
  - 見出し: `### 4.1.1 …`（180 行）・`## 6. Phase 7受入matrix`（382）・`### 6.1`（384）・`### 6.2`（415）・`### 6.3`（453）・`### 6.4`（469）・`## 17. 最終受入基準`（1871）・`## 18. …`（1893）。VRO-AT-01〜15 は §17 の表に 1 行ずつある。
    数えた行: §6.1 の冒頭の段落 2（386・388 行）と表 14 行と追加の箇条 5、§6.2 の「全fieldで次も必須」の箇条 6、§6.3 の表 9 行、§6.4 の表 9 行、§18 の箇条 4。
  - `tests/*.rs` と `src/` を `rust-version`・`ci.yml`・`.github`・`deploy/`・`Dockerfile` で探すと、当たるのは `tests/slices_contract.rs:303`（Markdown のリンクの検査で `.github` をたどる）だけで、VRO-AT-01・13・15 を確かめるテストは無い。リポジトリに `fuzz/`・`deploy/`・`Dockerfile` は無い。
  - `Cargo.toml:11` は `rust-version = "1.97"`、`ci.yml` は 3 OS の `test` と `msrv`（1.97.0）の job を持つ。GitHub API（`rulesets`、2026-12-30 に読んだ）では main のルールセットの required status check に 3 OS の Test・MSRV・Lint・Coverage がある。これはリポジトリの外の設定で、テストの観測ではない（Q3=A のとおり数えない）。
  - VRO-AT-09 の部分を確かめるテストは、`src/embedding.rs` の `default_config_is_tree_walk_current`・`builder_default_builds_tree_walk_engine`（既定が tree）・`vm_experimental_requires_opt_in`（opt-in 無しの build を拒否）と、`tests/cli_vm_warning.rs` の `cvw_at_01_*`（CLI の警告）である。
    `tests/vm_experimental_exit.rs` は文書の語の有無だけを見る（同ファイルの冒頭のコメント）。VM が experimental である条件の残りは[決定性・実行時監査仕様](determinism-and-audit.md) の未実装範囲の行（60 行）が持つ。
  - 見込みの表が挙げる他の spec の行: `docs/capability-model.md:31`（CAP-AT-20）、`docs/execution-control.md:53`、`docs/determinism-and-audit.md:21`、`docs/embedding-api.md:41`。挙げたスライス（placeholder-aud-022・placeholder-aud-045・fix-str-result-heap-track・audit-failed-terminal・cli-vm-engine-route）はどれも `todo` である。
  - ロードマップの Phase 7 の行（`docs/roadmap.md:29`）は `docs/phase-gates.toml` を参照しない。本書の逸脱一覧の §19 の行（53 行）は「Phase 2〜4・7 の行が無い」とする。
  - 「phase-gates-b の目覚めの設計」の PGW-AT-04 と実装範囲 7 は「Phase 7 は一覧なし」を前提にする。本スライスが先に `done` になると合わなくなるが、phase-gates-b は `blocked` で、次の目覚めの設計がその時点の main で書き直す。
  - VRO-AT-01〜15 の原文に「文書に明記される」の形の行は無い。§19.2 の TM-AT-12 の決定記録（判断役が選択（PR #716）、Q2=B）を一般化する必要は生じない。
- **決定記録（判断役が選択（PR #885）、Q1=A・Q2=A・Q3=A・Q4=A。判断 https://github.com/kamonabe1927/Tsumugi/pull/885#issuecomment-8219528027 ）:**
  - Q1=A（§6 の matrix の開き方）: VRO-AT-06〜09 の原文が挙げる条件はその行の要素にし、挙げない 16 条件だけを `[[unnumbered]]` に 1 条件 1 行で置く。理由: ロードマップの列は「第6節 matrix」を節ごと挙げ、§19.2 は受入 ID の無い条件を 1 行ずつ置くとする。
    この形なら列が挙げる条件が 1 つも落ちず、同じ条件が Phase 7 の中で 2 か所に現れない（原則 9、「現在地の扱い」）。設計で守ること: 要素にした条件は、対応表で §6 の表の行・箇条ごとにどの VRO-AT の行が持つかを書き、要素から落とさない（PGC2-AT-01・02）。
    採らなかった B（すべて VRO-AT に任せる）は、16 条件が一覧に現れず未解決を少なく見せうるので、原則 9・「現在地の扱い」に反しうるとして外した。C（表の全行と全箇条を置く）は、同じ条件を `[[gate]]` の要素と `[[unnumbered]]` で 2 度数え、60 行を超えて突き合わせが粗くなる。
  - Q2=A（§18 の開き方）: 4 箇条を 1 箇条 1 行の `[[unnumbered]]` に置き、§16 の Slice 1〜7 には開かない。理由: 列は §18 を挙げ §16 を挙げない。AUD-022 の「維持」や「存在しないimageを参照する先行manifestは禁止」は VRO-AT の原文と同じ言い方では現れず、行を置けば落ちない（原則 9）。
    `[[unnumbered]]` は全数に入らないので、VRO-AT との重なりで「全」は増えない。採らなかった B（Slice の行も置く）は、列が Slice を名指しする Phase 5 と違い根拠が無い。C（行を置かない）は、列が挙げる条件が一覧に現れず原則 9 に反しうるとして外した。
  - Q3=A（リポジトリのテストの外にある要素）: 確かめるテストが無いかぎりテストの無い要素に数え、その行は `tests = []` で残りに数える。理由: 「現在地の扱い」は再現可能なテストで裏付けられるまで保証として扱わないとし、§19.2 の「満たした」と D-198 の決定記録を変えずに当てられる（優先順位の表「再現可能な検証」）。
    採らなかった B（契約テストをこのスライスで足す）は、required の設定や公開後の条件が残って「満たした」になる行が増えず、一覧を足すスライスにテストの追加が混ざる（原則 8）。足すなら Slice 1〜7 の設計で決める。
    C（GitHub API の応答や手での確認で数える）は、設定が変わっても CI が落ちず、原則 9・「現在地の扱い」に反しうるとして外した。
  - Q4=A（§4.1.1 の条件）: 「release（Phase 7）での引き上げ」を `[[unnumbered]]` に 1 行置く。理由: 原文が Phase 7 の完了 gate を名指しし、本書の逸脱一覧の 5 行が「Phase 7 で解除する」としてこの条件を待っている。どの VRO-AT の原文にも現れないので、置かなければ残りに数えられない（原則 9）。
    原文が Phase を名指しする点で、列も原文も名指ししないものを足さない PR #831 の Q4=A・PR #852 の Q4=B と分かれる。設計で守ること: 行はこの箇条だけにし、同節の開発フェーズの箇条は行にしない。採らなかった B（「探し方の限界」に書く）は、残りに数えられない。

### placeholder-rev-011 実装スライス（言語 revision・package version・MSRV の現在値を、正本と契約テストで突き合わせる）

> 状態: **ready**（本小節は設計時点の記録）。進捗は [`slices.toml`](slices.toml) の `placeholder-rev-011` を正とする。[詳細レビュー報告書](../semantic-review/Tsumugi-detailed-review-20260907.md) の REV-011（revision・engine 差・実装 status の文書の drift）のうち、版の番号の分を直す。目標は §3.1・§3.2 と §4.2 の「package versionと言語revisionが各正本と一致する」。判断の候補 Q1〜Q3 を設計 PR #887 に出し、判断役が Q1〜Q3 = A を選択した（PR #887）。下の実装範囲・受入基準はその形で書いてある。選んだ内容と理由は下の「決定記録」に書く。

- **設計時点の事実**（main `788b4db`。探し方は 3 種類: (1) `git ls-files` の全ファイルから `docs/slices.toml`・`semantic-review/`・`docs/history/` を除き、今の値の `0.21`・`V0_21`・`0_21`・`0.1.0`・`1.97` を文字列で探して 1 件ずつ読んだ。(2) ルートの `*.md`・`docs/`・`.github/` から `0.10`〜`0.29` を探し、revision・version・現行などの語がある行を読んで、古い番号が現在値として残っていないかを見た。(3) (1) と同じ範囲（コード・コメント・テスト・スクリプト・凍結ファイルを含む）を、番号でなく「現行 revision」「既定」と revision の組・「バージョン」・MSRV・`rust-version`・toolchain・package version・`CURRENT`・`V0_`・`CARGO_PKG_VERSION` などの語で探し、当たった行を読んだ。(3) は PR #887 のレビューの指摘 1・2 を受けて足した。これらの語も番号も使わずに版を述べる文は見つからない）:
  1. 報告書が挙げた番号の食い違い（README 0.14・design 0.11・embedding-api `V0_11`）は、今はどれも直っている。現在値の写しのうち、検査の対象にするものは下の表で、値はすべて一致している。コメントの写しは事実 4、検査に入れない写しは「範囲外」に挙げる。残る問題は、一致を確かめる検査が無く、次に番号を上げたときに同じずれが起きることである。

     | 値 | 正本 | 現在値を写している箇所 |
     |---|---|---|
     | 言語 revision `0.21` | `docs/language-spec.md:3`（「バージョン: 0.21」。§3.1 の 2） | `src/embedding.rs:71` の `LanguageRevision::CURRENT`、`docs/embedding-api.md:89-94`（§3 の擬似コード）、`README.ja.md:32`、`docs/design.md:349` |
     | package version `0.1.0` | `Cargo.toml:3`（§3.1 の 1） | `README.ja.md:32`、`docs/design.md:349`、`docs/language-spec.md:7` |
     | MSRV `1.97` | `Cargo.toml:11` の `rust-version`（§3.2） | §3.2 の「MSRVは**Rust 1.97**とする」、`docs/design.md:340`・`:345`、`CONTRIBUTING.ja.md:128`、`CONTRIBUTING.md:128`、`docs/roadmap.md:60`（AUD-045 の行の「MSRV 1.97」）、`.github/workflows/ci.yml:90-98` の `msrv` job |
  2. `README.md`（英語の概要）は package version・言語 revision・MSRV のどれも書いていない。番号があるのは `README.ja.md` だけである。
  3. 実行時の値はすでに 1 か所から出ている。監査の envelope の `language_revision` は `LanguageRevision::as_str()`（`src/embedding.rs:2151`・`:3422`）、`engine_version` と CLI の `--version`・REPL の起動行は `CARGO_PKG_VERSION`（`src/embedding.rs:2266`・`:3460`、`src/engine/audit_drive.rs:190`、`src/main.rs:102`・`:591`・`:863`）を使う。
  4. コードのコメントにも現在値の写しがある。`src/vm.rs:250`・`:494`・`:555` と `src/eval.rs:722`・`:819` の「（=0.21）」、`src/embedding.rs:62` の `V0_21` の説明の「（現行）」、`tests/integration.rs:2427` の「default profile（revision 0.21）」、`src/embedding.rs:51-53` の `LanguageRevision` の説明である。最後のものは「仕様文書の擬似コードは `V0_11` を例示する」と古く、参照先の「`docs/roadmap.md`『バージョン番号の扱い』」という節も無い。`V0_11` の記述は [組み込みAPI仕様](embedding-api.md) の逸脱一覧（loop:drift #755 の D-195 の (1)）に行がある。
  5. §4.2 の検査のうち、相対 link（anchor を除く）は `tests/slices_contract.rs` の `markdown_relative_links_resolve`、builtin の一覧と生成文書は `tests/builtin_registry_contract.rs` が、どちらも `cargo test` で確かめている。版の番号を確かめるテストは無い。`docs` job も無く（冒頭の逸脱一覧）、`.github/**` は凍結ファイルなのでループは job を足せない。`cargo test` に置けば今の CI で走る。
  6. engine 差には、機械可読な一覧が 1 つある。`tests/vm_parity.rs:2808` の `KNOWN_DIFFS`（0 件）で、実際の差と完全一致しなければ CI が落ちる。ただし比べるのは同テストのケースの範囲だけで、VM だけに当たる行は各 spec の逸脱一覧に残っている（例: `docs/determinism-and-audit.md:26`、`docs/execution-control.md:52`、`docs/capability-model.md:31`）。その行を backend 差として見分ける印は無く、§4.2 の「`language-spec.md`が既知backend差として挙げる事項と、各specの逸脱一覧にある既知backend差の行が一致する」は機械では確かめられない。
  7. 実装 status の正本は、報告書のあとに粒度ごとに 1 か所へ分かれた（[ドキュメント運用ガイド](documentation-guide.md)「状態の正本は粒度ごとに 1 箇所だけ」）。スライスは `slices.toml`（`tests/slices_contract.rs` が検査）、Phase の完了 gate は `docs/phase-gates.toml`（`tests/phase_gates_contract.rs` が検査。§19）、項目はロードマップの表、逸脱は各 spec の逸脱一覧である。項目と逸脱は機械可読なファイルではない。
- **実装範囲:**
  1. `tests/version_contract.rs` を足す。正本から 3 つの値を読む: 言語 revision は `docs/language-spec.md` の「バージョン: 」の行（ちょうど 1 行あること）、package version と MSRV は Cargo が渡す `CARGO_PKG_VERSION`・`CARGO_PKG_RUST_VERSION`。依存 crate は足さない。
  2. 写しの箇所を表にして持つ。1 項目は「ファイル・値の種類・値を差し込む文の型」で、正本の値を差し込んだ文がそのファイルにあることを確かめる。無ければ、ファイルと期待する文を並べて 1 度に全部報告する。項目は事実 1 の表の「写している箇所」のうち、`LanguageRevision::CURRENT` を除くすべてとする。`ci.yml` は読むだけで変えない。改行は CRLF を LF に直してから比べる（Windows の CI）。
  3. `LanguageRevision::CURRENT.as_str()` が正本と一致することを確かめる。あわせて、`docs/embedding-api.md` §3 の擬似コードの `LanguageRevision` の variant の並びが、`src/embedding.rs` の enum と一致することを確かめる。
  4. 検査は「ファイルの中身の表 → 問題の一覧」の関数にし、古い番号を入れた文字列で落ちることを同じファイルのテストで確かめる。
  5. 事実 4 のコメントから現在値の番号を外す（「既定は `CURRENT`」の形）。`src/embedding.rs:62` は「（現行）」だけを外し、その版で変わった挙動の説明は残す。`src/embedding.rs:51-53` は、番号の正本が言語仕様で、package version とは独立に管理する（本書 §3.1）という説明に直す。挙動は変えない。
- **番号を上げるときの手順（この検査のあと）:** 正本を直して `cargo test` を走らせ、報告された箇所を直す。報告書の受入条件「1 箇所変更すると生成物以外の手修正不要」は満たさない（写しは手で直す）。直し忘れは CI で落ちる（Q1=A）。
- **範囲外（逸脱）:**
  - engine 差の突き合わせ（事実 6）。後続の `rev-011-backend-deviations`（`todo`）で扱う（Q2=A）。
  - 実装 status の新しい正本や、文書どうしの status の突き合わせ。状態の正本は粒度ごとに 1 か所ずつ決まっていて（事実 7）、別の正本を足すと同じ状態が 2 か所になる（Q3=A）。
  - release manifest・release note・Git tag・OCI label との一致と、`tsumugi --version` に言語 revision と commit を出すこと。§16 Slice 4・5 の範囲で、冒頭の逸脱一覧に行がある。
  - `docs` job（凍結ファイル）、Markdown の anchor の検査、§4.2 のほかの項目。
  - 表に無い写し。検査が通っても、番号を上げたときに次の箇所は古いまま残りうるので、手で直す。新しい文書に現在値を書いたときも、表に足さなければ検査されない。
    - MSRV: `Cargo.toml:9` と `.github/workflows/ci.yml:87` のコメント（1.97.0）、`.claude/skills/loop-advance/scripts/scheduled_ci_window.py:193` の job 名（後の 2 つは凍結ファイル）、本書の中で §3.2 の宣言の文以外に書いた行（§1・§2.2・§3.2 の例と運用規則・§4.1 の表・§9.2・§15.2・§17 の VRO-AT-01）。
    - 言語 revision: `docs/language-spec.md:1058`（「言語仕様のバージョン（0.21）は変えず」）。
    - `Cargo.lock` の package version は Cargo が管理し、CI の `--locked` が食い違いで落ちるので、表に入れない。
  - ある版で挙動が変わったことの記録（「revision 0.21 以降」、決定記録の「仕様 revision は 0.21 のまま変えない」、`docs/design.md:779` の経緯、過去のスライス小節など）と、期待値や例の入力として番号を直接書く既存テスト。その時点の記録か固定の値で、現在値の写しではない。
- **既存テスト:** 期待値の変わるものは無い。`src/embedding.rs` の `default_config_is_tree_walk_current` と `tests/audit_core.rs:225` は `"0.21"` を直接書き、`tests/differential.rs` の `fbcb3_at_05_revision_7_and_default_total_fuel` は `CURRENT` が `V0_21` であることを確かめる。本スライスは番号を変えないので、どれも今のまま通る。番号を上げる PR では、意図した変更として手で直す。
- **done にする実装 PR で直す文書:** 冒頭の逸脱一覧の `docs` job の行に、版の番号は `cargo test` で確かめていることを書き足す（job が無い逸脱は残る）。組み込みAPI仕様の逸脱一覧の D-195 の行から (1) を外す（(2)・(3) は残す）。ロードマップの REV-011 を 🟡 にし、owning spec を本書にする。
- **想定の変更規模:** `src/` はコメントだけで 10〜20 行。テストは 150〜250 行（既存テストはコメント 1 行）。文書は 5〜10 行。触る仕組みは文書の契約テスト 1 つ、受入基準は 5 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。言語の挙動・課金・監査を変えないので、同節の tree と VM の規則は当たらない。
- **触る trust boundary と脅威:** 該当なし。テストとコメントだけで、[脅威モデル](threat-model.md) §6 の B1〜B6 の実行時の挙動を変えない。
- **受入基準:**
  - **VDC-AT-01（言語 revision）:** `docs/language-spec.md` の「バージョン: 」の値が、`LanguageRevision::CURRENT.as_str()` と、事実 1 の表の言語 revision の写しすべてに一致する。組み込みAPI仕様 §3 の variant の並びが `src/embedding.rs` の enum と一致する。確かめ方: `tests/version_contract.rs`。
  - **VDC-AT-02（package version）:** `Cargo.toml` の `version` が、事実 1 の表の package version の写しすべてに一致する。確かめ方: 同上。
  - **VDC-AT-03（MSRV）:** `Cargo.toml` の `rust-version` が、事実 1 の表の MSRV の写しすべて（`ci.yml` の `msrv` job の toolchain を含む）に一致する。確かめ方: 同上。
  - **VDC-AT-04（ずれを入れると落ちる）:** 表のどの項目についても、その箇所だけを古い番号にした文字列を渡すと、そのファイルを挙げた問題がちょうど 1 件返る。variant を 1 つ欠いた擬似コードと、「バージョン: 」の行が無い・2 行ある言語仕様も問題になる。確かめ方: 同じファイルのテスト。
  - **VDC-AT-05（挙動を変えない）:** `src/` の差分がコメントだけで、事実 4 に挙げた箇所すべて（`src/embedding.rs:51-53`・`:62` を含む）に、現在値としての番号と「（現行）」が残らない（`:62` の `V0_21` の説明にある版の番号そのものは残す）。既存テストは `tests/integration.rs` のコメント 1 行のほかを変えずに `cargo test` が通る。確かめ方: 差分と CI。
- **決定記録（判断役が選択（PR #887）。Q1=A・Q2=A・Q3=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/887#issuecomment-8232253348 、決定 https://github.com/kamonabe1927/Tsumugi/pull/887#issuecomment-8232306118 。
  - **Q1 = A**（番号のそろえ方）: 正本は今のまま（言語 revision は `docs/language-spec.md` の「バージョン: 」、package version と MSRV は `Cargo.toml`）にし、写しとの一致を `cargo test` の契約テストで確かめる。理由: §4.2 が求めるのは各正本と一致することの検査で、生成ではない。足す仕組みがテスト 1 つで済み（原則 8）、ずれが再現可能な検査で落ちる（原則 9、優先順位の表「再現可能な検証」）。報告書の「1 箇所変更すると生成物以外の手修正不要」は満たさない（上の「番号を上げるときの手順」）。採らなかった案: B（`project-metadata.toml` を正本にして生成する）は、§3.1 の正本の決定を変え、build か生成の仕組みが増える。variant の追加は挙動の分岐を伴い enum を生成しきれないので、手修正も残る。C（文書の一部だけをツールで書き換える）は、写しが 10 か所ほどで番号の変わる頻度も低く、手書きの文章に生成の区間の印を入れる重さに見合わない。
  - **Q2 = A**（分け方）: 本スライスは版の番号だけにし、engine 差は後続の `rev-011-backend-deviations`（`todo`）に分ける。理由: engine 差は、逸脱一覧の行を backend 差と見分ける印の形を先に決め、8 つの spec の行を仕分ける必要がある別の判断である。分ければ番号の検査が先に入り、§4.2 の engine 差の項目は `todo` のスライスとして残る（原則 9、[開発ループ手順書](loop-runbook.md) §14.1）。採らなかった案: B（1 本で両方を扱う）は、印の判断と仕分けが同じ PR に入り、番号の検査が遅れる。C（`KNOWN_DIFFS` で足りるとし、スライスを作らない）は、逸脱一覧に残る VM の行を確かめないまま差が無いように見せうるので、原則 5・9 に反しうるとして外した。
  - **Q3 = A**（実装 status）: 新しい正本は作らない。理由: ドキュメント運用ガイド「状態の正本は粒度ごとに 1 箇所だけ」が置き場所を 1 つずつ決めている。別の status のファイルを足すと同じ事項の状態が 2 か所になり、報告書が直したかった drift を作る側に回る（原則 8）。採らなかった案: B（ロードマップと `slices.toml` の食い違いを調べるテストを後続にする）は、REV-022 が ✅ のまま `todo` のスライス（`fix-fs-metadata-host-error`）を持つ今の状態で落ちるか、✅ のあとに fix を足してよいかの規則をテストが先に決めることになる。規則が決まってから別に扱える。C（項目ごとの status のファイルを作る）は、ロードマップの表と二重になり、同ガイドの決定と食い違う。

### placeholder-rev-024 実装スライス（workflow の Action の参照と権限を、`cargo test` の契約テストで確かめる）

> 状態: **ready**（本小節は設計時点の記録）。進捗は [`slices.toml`](slices.toml) の `placeholder-rev-024` を正とする。[詳細レビュー報告書](../semantic-review/Tsumugi-detailed-review-20260907.md) の REV-024（CI／release gate の現状差）の残りのうち、ループが凍結ファイルを変えずに進められる分を切る。目標は §4.4。判断の候補 Q1〜Q3 を設計 PR #894 に出し、判断役が Q1〜Q3 = A を選択した（PR #894）。下の実装範囲・受入基準はその形で書いてある。選んだ内容と理由は下の「決定記録」に書く。

- **設計時点の事実**（main `8543c42`）:
  1. 報告書の REV-024 が挙げた現状差のうち、次はもう直っている: MSRV の宣言（`Cargo.toml` の `rust-version`）と `msrv` job、Clippy の `--all-targets --all-features`、test の `--locked`（どれも `.github/workflows/ci.yml` を読んで確かめた）。
  2. 残っているのは、Action の SHA pin、coverage 80% の gate、`docs`・`manifest`・`fuzz-smoke` の job、stress、release の workflow と artifact で、どれも冒頭の逸脱一覧に行がある。
  3. `.github/**` は凍結ファイル（`.github/frozen-paths.txt`）で、ループはこれを変える PR を自分から出さない（[開発ループの守り](loop-guard.md) §3.1）。一方、`ci.yml` の `test`・`msrv` job は `cargo test --all-features --locked` を走らせるので、`tests/` に足した検査は `.github/` を変えずに CI で走る。
  4. workflow は `ci.yml`・`delete-closed-branch.yml`・`frozen-guard.yml` の 3 つで、`.github/actions/` は無い（`git ls-files`）。`uses:` は 16 か所あり、40 桁の SHA に固定されたものは 0 である。

     | workflow | 固定されていない Action（か所） |
     |---|---|
     | `ci.yml` | `actions/checkout`（5）、`dtolnay/rust-toolchain`（4）、`actions/cache`（4）、`taiki-e/install-action`（1）、`actions/upload-artifact`（1） |
     | `frozen-guard.yml` | `actions/checkout`（1） |
  5. `permissions:` は 3 つとも workflow 単位に 1 つずつあり、job 単位のものは無い。write は `frozen-guard.yml` の `pull-requests`・`statuses` と `delete-closed-branch.yml` の `contents` だけで、§4.4 の 2 つの例外と一致する。`pull_request_target` を使うのもこの 2 つだけである。`frozen-guard.yml` の checkout は 1 つで `persist-credentials: false` があり `ref:` は無い。`delete-closed-branch.yml` に `uses:` は無い。
  6. 事実 4・5 の数は、下の実装範囲 1 の読み方を試作したスクリプト（commit していない）で数えた。今の 3 つの workflow に、この読み方で読めない行は無い。
  7. workflow の中身を確かめるテストは `tests/`・`src/` に無い（`workflows/` を含むファイルを `git grep` で探した）。設計ずみの placeholder-rev-011 は `ci.yml` の MSRV の番号だけを読む。
- **実装範囲**（`tests/workflow_contract.rs` を足す。`src/`・`.github/` は変えず、依存 crate も足さない）:
  1. **読み方**: `.github/workflows/` の `*.yml`・`*.yaml` と、あれば `.github/actions/` の下の `action.yml`・`action.yaml` を全部読む。YAML の全体は解釈せず、行ごとに読む。CRLF は LF に直し（それでも残る CR は失敗にする）、空行と、空白を除いた先頭が `#` の行は除く。`uses`・`permissions` は単語の区切りで見分ける（`statuses:` は `uses` に当たらない）。読める形は `uses: <owner>/<repo>[/<path>]@<ref>`（後ろに ` # <tag>` があってよい）と、`permissions:` の下に字下げして `<名前>: read|write|none` を並べたものだけとする。`permissions:` の範囲は、字下げが `permissions:` の行と同じか浅い行の手前までで、間の空行や comment では終わらない。範囲の中が空のものと、上の形でない行も失敗にする。それ以外の形（引用符付きの key、`{…}` の形、`write-all` など）で `uses`・`permissions` が出たら、黙って飛ばさず「読めない行」として失敗にする。
  2. **Action の参照**: 40 桁の小文字の 16 進で、同じ行に upstream の tag の comment がある `uses:` だけを固定ずみとする。固定ずみでないものを（workflow・Action・か所の数）で数え、テストの中の既知の一覧（事実 4 の表）と完全に一致することを確かめる。増えたときも減ったときも失敗にし、失敗の文に、一覧を直すのか workflow を直すのかを書く。一覧に tag は書かない（自動 PR が tag を上げても落ちない）。
  3. **権限**: どの workflow にも workflow 単位（字下げの無い行）の `permissions:` があること、write の一覧が事実 5 の 3 つ（workflow・名前）と完全に一致することを、job 単位の `permissions:` も含めて確かめる。
  4. **`pull_request_target`**: 使う workflow が事実 5 の 2 つだけであること、その 2 つに `ref:`・`repository:` の key が無いこと、どの `actions/checkout`（大文字と小文字を区別しない）にも同じ step の中に `persist-credentials: false` があること、`delete-closed-branch.yml` に `uses:` が無いことを確かめる（§4.4 の例外の条件のうち、文面から分かるもの）。「使う」は、comment を除いた行に `pull_request_target` の語が単語の区切りで出ることとし、形を問わない（`on:` の下の key、`on: pull_request_target`、`on: [push, pull_request_target]` のどれも当たる）。今の 3 つの workflow で当たるのは、2 つの workflow の trigger の行だけである。step の範囲は、その `uses:` を含む `- ` の行から、字下げがその行と同じか浅い次の行の手前までとする。使う workflow では、`ref`・`repository`・`persist-credentials` の key も、`<key>: <値>` だけの行を読める形とする。引用符付きの key や `{…}` の中の key は「読めない行」として失敗にする。key でない所に出る同じ語（`github.repository`・`head.ref` など）は対象にしない。今の 2 つの workflow で key として出るのは `frozen-guard.yml` の `persist-credentials: false` の 1 行だけである。
  5. 検査は「ファイル名と中身の表、既知の一覧 → 問題の一覧」の関数にし（既知の一覧は定数を直接読まず、引数で渡す）、問題は 1 度に全部報告する。わざと崩した文字列で落ちることを、同じファイルのテストで確かめる。
- **範囲外（逸脱）:**
  - `package` に入るファイルの検査（§4.3 の `cargo package --list`）。後続の `rev-024-package-contents`（`todo`）で扱う（Q2=A）。
  - fuzz・stress・failure injection は `placeholder-aud-022`、release・artifact・署名は `placeholder-aud-045` が持つ。REV-024 の側に同じスライスを作らない（Q2=A）。
  - **ループの外の分**（`.github/**` の変更。kamonabe の `frozen-ok` が要る。Q3=A）: 事実 4 の 16 か所の SHA pin、`coverage` job の `--fail-under-lines 80` と `--workspace`、`lcov.info` の `retention-days: 30`、`fmt` と `clippy` の job の分割、`docs`・`manifest`・`fuzz-smoke` の job、release ビルドのテストを走らせる job。冒頭の逸脱一覧の行はそのまま残る。
  - このテストは凍結ガードの代わりにならない。PR の側のテストで動くので、同じ PR でテストも変えれば通る。`.github/**` を守るのは凍結ガードである。
  - `run:` の中の shell が PR のコードを取ってくること、SHA と tag の comment の対応、`actionlint` が見る文法の誤りは確かめない。同じ workflow の中で、固定していない同じ Action を 1 つ足して 1 つ消した場合も見分けない。YAML の escape（`"us\x65s"` など）や `? ` で始まる key のように、語や key をわざと隠す書き方も見分けない（レビューと凍結ガードで見る）。
- **既存テスト:** 変えるものは無い。新しいテストファイルを足すだけで、読む対象も今のまま通る（事実 6）。
- **SHA pin の PR が来たとき:** 固定した分だけ既知の一覧を同じ PR で減らす。減らし忘れは実装範囲 2 の検査で落ちる。一覧が空になったら、冒頭の逸脱一覧の SHA pin の行を外せる。
- **done にする実装 PR で直す文書:** 冒頭の逸脱一覧の SHA pin の行に、固定していない参照が増えないことは `tests/workflow_contract.rs` で確かめていることを書き足す（固定していない逸脱は残る）。ロードマップの REV-024 は 🟡 のままにする。
- **想定の変更規模:** `src/` 0 行、テスト 200〜300 行、文書 2〜3 行。触る仕組みは workflow の契約テスト 1 つ、受入基準は 5 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。言語の挙動・課金・監査を変えないので、同節の tree と VM の規則は当たらない。
- **触る trust boundary と脅威:** 該当なし。テストを足すだけで、[脅威モデル](threat-model.md) §6 の B1〜B6 の実行時の挙動を変えない。
- **受入基準:**
  - **WFC-AT-01（Action の参照）:** 固定ずみでない `uses:` が、既知の一覧と workflow・Action・か所の数まで一致する。確かめ方: `tests/workflow_contract.rs`。
  - **WFC-AT-02（権限）:** どの workflow にも workflow 単位の `permissions:` があり、write の一覧が §4.4 の例外の 3 つと一致する。確かめ方: 同上。
  - **WFC-AT-03（`pull_request_target`）:** 使う workflow が 2 つだけで、実装範囲 4 の条件を満たす。確かめ方: 同上。
  - **WFC-AT-04（崩すと落ちる）:** 次の文字列をそれぞれ渡すと、そのファイルを挙げた問題が返る: 一覧に無い Action を tag で足す、一覧にある Action を 1 か所増やす、1 か所を SHA に固定して一覧を直さない、SHA だけで tag の comment が無い、`permissions:` が無い、job 単位で `id-token: write` を足す、`permissions: write-all`、`permissions:` の中の空行のあとに write を足す、3 つ目の workflow に `pull_request_target` を key の形で足す、同じく `on: [push, pull_request_target]` の形で足す、`ref:` の付いた checkout、`persist-credentials: false` の無い checkout、`persist-credentials: false` が別の step にある checkout、`persist-credentials: false` を字下げした comment にした checkout、`with: { ref: …, persist-credentials: false }` の checkout、引用符付きの `"ref": …`、読めない形の `uses`。全部を SHA と tag の comment で固定した中身の表と、空の既知の一覧を渡すと、問題が 0 件になる。確かめ方: 同じファイルのテスト。
  - **WFC-AT-05（変えない範囲）:** 差分に `src/`・`.github/`・`Cargo.toml`・`Cargo.lock` が無く、既存テストを変えずに 3 OS の `cargo test` が通る。確かめ方: 差分と CI。
- **決定記録（判断役が選択（PR #894）。Q1=A・Q2=A・Q3=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/894#issuecomment-8258228495 、決定 https://github.com/kamonabe1927/Tsumugi/pull/894#issuecomment-8258294472 。
  - **Q1 = A**（契約テストで何を落とすか）: 今の 16 か所を既知の一覧（workflow・Action・か所の数）として持ち、増えても減っても落とす。理由: 逸脱の量を両方向で固定するので、増えたときだけでなく、固定したあとに tag の参照へ戻したときも落ちる（[マニフェスト](manifesto.md) 原則 9、優先順位の表「再現可能な検証」）。凍結ファイルを変えずに今の CI で走る。SHA pin の PR で一覧を減らす手間は、どのみち `frozen-ok` が要る PR の中の数行である。採らなかった案: B（増えたときだけ落とす）は、一覧に古い項目が残り、固定した参照を元に戻しても気づけない。C（SHA pin が済むまでテストを足さない）は、§4.4 の逸脱や権限が増えても再現できる検査で分からないので、原則 9 に反しうるとして外した。
  - **Q2 = A**（分け方）: 本スライスは workflow の検査だけにし、package の中身の検査を `rev-024-package-contents`（`todo`）に分ける。fuzz・stress は `placeholder-aud-022`、release は `placeholder-aud-045` に任せる。理由: 2 つの検査は読む対象も決めることも別で、後者は何を package に入れるかの判断が先に要る（原則 8、[開発ループ手順書](loop-runbook.md) §14.1）。採らなかった案: B（package の検査も入れる）は、仕組みが 2 つになり、その判断が本スライスを止めうる。C（fuzz・stress のスライスを REV-024 の側にも作る）は、`placeholder-aud-022` と重なり、状態の正本が 2 か所になる（[ドキュメント運用ガイド](documentation-guide.md)「状態の正本は粒度ごとに 1 箇所だけ」）。
  - **Q3 = A**（`.github/**` の変更が要る残り）: スライスにせず、上の「ループの外の分」と冒頭の逸脱一覧の行に残し、REV-024 は 🟡 のままにする。kamonabe には報告の「要確認」で知らせる。理由: ループは `guard` 区分のファイルを変える PR を自分から出さず、改善したいことは「要確認」に書く（[開発ループの守り](loop-guard.md) §3.1）。未実装範囲の正本は逸脱一覧で、`slices.toml` に写す必要はない。採らなかった案: B（`blocked` のスライスを作る）は、同 §4.5 の寝かせの期限ごとに目覚め、凍結が解けないかぎり同じ理由で寝かせ直す PR が出る。

### placeholder-aud-021 実装スライス（言語仕様と LANG_GUIDE のコード例を、`cargo test` で tree と VM の両方で走らせて確かめる）

> 状態: **ready**（本小節は設計時点の記録）。進捗は [`slices.toml`](slices.toml) の `placeholder-aud-021` を正とする。AUD-021（language-spec / LANG_GUIDE / design の drift 解消）のうち、言語仕様と LANG_GUIDE のコード例の分を切る。判断の候補 Q1〜Q3 を設計 PR #900 に出し、判断役が Q1〜Q3 = A を選択した（PR #900）。下の実装範囲・受入基準はその形で書いてある。選んだ内容と理由は下の「決定記録」に書く。

- **設計時点の事実**（main `dd7c2f9`）:
  1. コード例を走らせるテストは無い。`tests/`・`src/` で [`language-spec.md`](language-spec.md) を読むのは `tests/builtin_registry_contract.rs` の `language_spec_builtin_rows`（組み込み関数の表だけ）で、`LANG_GUIDE.md` を読むものは無い（`language-spec`・`LANG_GUIDE` を `git grep` で探した）。今は整合点検の輪番の回にだけ走らせている（[開発ループ手順書](loop-runbook.md) §12.1）。
  2. 対象のコード例は 62 個ある。`LANG_GUIDE.md` の `tsg` の印が付いた 17 個と、`language-spec.md` の 45 個（印はどれも無い）である。`LANG_GUIDE.md` にはほかに印の無いブロックが 23 個あり、誤りの例・文法・予約語の一覧である。
  3. 62 個を debug build の CLI に、ファイルとして option 無し（safe profile）で渡し、tree と `--vm` で走らせた。終了コード・stdout・stderr（`--vm` の experimental の警告の 1 行を除く）は 62 個とも両方で同じだった。
  4. 62 個のうち 43 個は、終了コード 0 で、下の実装範囲 3 の読み方でコメントと出力が合う。残る 19 個の内訳は次の表のとおりで、どれも文書の誤りではない。「#n」は、そのファイルの中で同じ見出しの文の下にあるブロックの通し番号（印の有無を問わず数える）である。見出しは、行頭の `#` の並びと続く空白を除いた全文（バッククォートも含む）で書く。

     | 扱い | `LANG_GUIDE.md` | `language-spec.md` |
     |---|---|---|
     | 走らせない（書式の型・断片・出力の例。14 個） | Anonymous Functions (Lambda) #1、Control Flow #1、Loops #1、Import #1、Built-in Functions (Calling Convention) #1 | 条件分岐 #1、while #1、for #1、関数 #1・#2、モジュール / import #1、エラー処理（try / catch） #1、エラーメッセージ #1・#2 |
     | エラーで終わる（2 個） | — | 再代入 #2（1 行目、未定義の変数に代入）、大小比較（`<` / `>` / `<=` / `>=`） #1（2 行目、`<` は Str と Str に適用できない） |
     | module が要る（1 個） | — | 基本的な使い方 #2（すぐ前の #1 が `math.tsg`） |
     | コメントが値そのものでない行がある（2 個） | Error Handling Pattern #1（3 行） | 基本的な使い方 #4（1 行） |
  5. 「module が要る」の 1 個は、#1 を `math.tsg` として同じ directory に置き、`--allow-import-root default=<directory>` を付けると、tree・`--vm` とも `25`・`27` を出して終了コード 0 になる。
  6. 事実 2〜5 は、実装範囲の読み方を試作したスクリプト（commit していない）で確かめた。
  7. 子プロセスの時間の上限と `--vm` の警告の除き方は、`tests/support/cli_fixture.rs` の `wait_with_timeout`・`DEFAULT_TIMEOUT`・`stderr_without_vm_warning` にある。
  8. [設計](design.md) は逸脱一覧を持たない（[ドキュメント運用ガイド](documentation-guide.md)「逸脱一覧の持ち方」の移行中の注記）。`src/` の `*.rs` のうち、ファイル名が一度も出てこないものが 12 個ある（`audit.rs`・`scheduler.rs`・`determinism.rs`・`record.rs`・`stable_error.rs`・`host_function.rs`・`engine/audit_drive.rs` など。ファイル名の文字列で探した）。本文の記述が今の実装と合うかは、本設計では照合していない。
- **実装範囲**（`tests/doc_examples.rs` を足す。`src/` は変えず、依存 crate も足さない）:
  1. **読み方**: 2 つのファイルを読み、CRLF は LF に直す。行頭の ` ``` ` で始まる行から次の ` ``` ` の行までを 1 個とし、直前の見出しの文と通し番号（事実 4 の数え方）で呼ぶ。閉じていないブロックは失敗にする。`LANG_GUIDE.md` は `tsg` の印が付いたもの、`language-spec.md` は全部を対象にする。
  2. **実行**: 対象を CLI の子プロセスで tree と `--vm` の両方に流し、終了コード・stdout・stderr（警告の行を除く）が両方で同じことを確かめる。例外の一覧に無いものは、終了コード 0 で stderr が空であることを求める。時間の上限は事実 7 のものを使う。
  3. **コメントとの照合**: 行頭の空白を除いて `print(...)` で始まり（字下げした行も含む）、行末に `# ` のコメントがある行を上から順に拾う。コメントが stdout の空でない 1 行と等しいか、その 1 行で始まって直後が空白・`（`・`(`・`:`・`：` であるとき、合うとする。コメントの並びは stdout の行の並びの部分列になっていなければならない。コメントの無い `print` と、例外の一覧に書いた行のコメント（「エラーで終わる」のエラーになる行、「値そのものでない行」）は照合しない。それ以外の行は、例外の一覧にあるブロックでも、走らせるものなら照合する。
  4. **例外の一覧**: 事実 4 の表の 19 個を、ファイル・見出し・番号・扱い・理由の表としてテストの中に持つ。「エラーで終わる」は終了コード 1、エラーになる行の番号、stderr に含まれる文を（その行のコメントは照合せず、stderr の文で確かめる）、「module が要る」は module にするブロックを、「値そのものでない行」はその行のコメントの文を、それぞれ書く。一覧にあるのに文書に無い項目は失敗にする。「走らせない」以外の扱いのものは、その扱いで走らせる。
  5. 問題はファイル名・行番号・見出しを付けて 1 度に全部報告する。失敗の文に「まず spec と実装のどちらが正しいかを確かめ、例を直すか実装のずれとして扱う。一覧に足すのは走らせられない例だけ」と書く。ブロックの切り出し・照合・一覧の突き合わせは文字列を受け取る関数にし、崩した文字列で落ちることを同じファイルで確かめる。
- **範囲外（逸脱）:**
  - `LANG_GUIDE.md` の印の無い 23 個（誤りの例など）。1 個に複数の誤りが並び、行ごとの期待を文書から読み取れない。構文の拒否は `tests/syntax_error_coverage.rs` が見ている。
  - `LANG_GUIDE.md` に印を付けずに足した例と、`tsg` の印が消えた例。対象を印で選ぶので黙って外れ、このテストでは検出を求めない。整合点検の輪番（[開発ループ手順書](loop-runbook.md) §12.1 の 7）で見る。
  - コード例でない文章・表の記述、コメントの無い `print` の出力、`README.md`・`README.ja.md`・ほかの spec の例。これらは整合点検の輪番（[開発ループ手順書](loop-runbook.md) §12.1）で見る。
  - [設計](design.md) の照合と逸脱一覧の新設。後続の `aud-021-design-reconcile`（`todo`）で扱う（Q3=A）。
  - §4.2 の `docs` job と、相対 link・anchor の検査。冒頭の逸脱一覧の行はそのまま残る。
  - 照合はコメントの先頭だけを見るので、出力が短くなってコメントの先頭の語と一致した場合（出力 `2`、コメント `2 + 3` など）は見逃す。
- **既存テスト:** 変えるものは無い。`src/` を変えず、2 つの文書の例も今のまま通る（事実 3〜5）ので、期待値が変わるテストは無い。
- **done にする実装 PR で直す文書:** 例外の一覧に当たらない例が実装時点の main で落ちたら、spec と実装のどちらが正しいかを確かめる。文書の誤りならその PR で直し、実装のずれなら推測で直さずに止まって報告する。[設計](design.md)「テスト設計」にこのテストの 1 段落を足す。ロードマップの AUD-021 は 🟡 のままにする（`aud-021-design-reconcile` が残る）。
- **想定の変更規模:** `src/` 0 行、テスト 250〜350 行、文書 5〜10 行。触る仕組みは文書の例のテスト 1 つ、受入基準は 5 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。言語の挙動・課金・監査を変えないので、同節の tree と VM の規則は当たらない。
- **触る trust boundary と脅威:** 該当なし。テストを足すだけで、[脅威モデル](threat-model.md) §6 の B1〜B6 の実行時の挙動を変えない。走らせるのはリポジトリの中の例だけで、safe profile のまま、import root は一時 directory だけに許可する。
- **受入基準:**
  - **DEX-AT-01（走る）:** 対象のコード例のうち例外の一覧に無いものが、tree と `--vm` の両方で終了コード 0・stderr 空で終わり、stdout が両方で同じになる。確かめ方: `tests/doc_examples.rs`。
  - **DEX-AT-02（コメントと合う）:** 実装範囲 3 の照合で、`print` の行のコメントが出力と合う。「走らせない」ブロックと、実装範囲 3 で照合しないと決めた行（「エラーで終わる」のエラーになる行、「値そのものでない行」）は除く。確かめ方: 同上。
  - **DEX-AT-03（例外の一覧）:** 一覧の項目がすべて文書にあり、「走らせない」以外の項目が、書いてある扱いのとおりに tree と `--vm` で同じ結果になる。確かめ方: 同上。
  - **DEX-AT-04（崩すと落ちる）:** 次の文字列をそれぞれ渡すと問題が返る: コメントの値を変えた例、コメントの順を入れ替えた例、一覧に無いのに構文エラーになる例、一覧にあるのに無い見出し、閉じていないブロック。CRLF に変えた正しい例では問題が 0 件になる。確かめ方: 同じファイルのテスト。
  - **DEX-AT-05（変えない範囲）:** 差分に `src/`・`.github/`・`Cargo.toml`・`Cargo.lock` が無く、既存テストを変えずに 3 OS の `cargo test` が通る。確かめ方: 差分と CI。
- **決定記録（判断役が選択（PR #900）。Q1=A・Q2=A・Q3=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/900#issuecomment-8280045110 、決定 https://github.com/kamonabe1927/Tsumugi/pull/900#issuecomment-8280080672 。
  - **Q1 = A**（言語仕様・LANG_GUIDE の分を何をもって進めるか）: 言語仕様の 45 個と LANG_GUIDE の `tsg` の印付き 17 個を走らせる契約テストを足し、done のときもロードマップの AUD-021 は 🟡 のままにする。理由: 再現可能なテストで裏付ける（[マニフェスト](manifesto.md) 原則 9、優先順位の表「再現可能な検証」）。tree と `--vm` で同じ結果になることも確かめられる（原則 5）。今この例を見ているのは整合点検の輪番だけ（[開発ループ手順書](loop-runbook.md) §12.1。LANG_GUIDE は利用者向けの文書の輪番で 4 週に 1 周、言語仕様は spec の輪番）で、AUD-021 の題は design を含むので、この 1 本では ✅ にできない。この選択は、事実 3・4 の試作の結果には依らない。採らなかった案: B（LANG_GUIDE の印の無い 23 個と README も対象にする）は、1 個に複数の誤りが並ぶ例の期待を読み取るのに文書の書き直しが要り、構文の拒否は `tests/syntax_error_coverage.rs` がすでに見ていて、受入基準 5 項目を超えうる（原則 8）。C（テストを足さず輪番に任せて済みとする）は、CI で再現できる裏付けが無いので、原則 9 に反しうるとして外した。
  - **Q2 = A**（走らせない例・エラーになる例をどこで見分けるか）: テストの中の例外の一覧（19 個）で見分ける。理由: 言語仕様の例と、LANG_GUIDE の `tsg` の印が付いた例では、一覧に無いものは必ず走るので、新しく足した例が黙って対象から外れない（原則 9）。LANG_GUIDE の印の無い例には当たらない（上の「範囲外」）。文書を変えずに済み（原則 8）、一覧にあるのに文書に無い項目も失敗になる。採らなかった案: B（文書のブロックの印で分ける）は、言語仕様の印の無い 45 個すべてに印を付ける変更が要り、付け忘れ・付け替えで例が黙って外れる弱さが、LANG_GUIDE だけでなく言語仕様にも広がる。
  - **Q3 = A**（`design.md` の照合の扱い）: 後続の `aud-021-design-reconcile`（`todo`）に分ける。理由: [設計](design.md) は 1,271 行で逸脱一覧を持たず、照合の範囲を先に決める必要がある。テストの追加とは読む対象も決めることも別である（原則 8、[開発ループ手順書](loop-runbook.md) §14.1、[ドキュメント運用ガイド](documentation-guide.md)「逸脱一覧の持ち方」）。**後続のスライスで守ること:** 同ガイドの移行中の注記「事実を確かめたものから寄せる（まとめて一度には作らない）」を字義どおりに読み、逸脱一覧には、照合して事実を確かめた節の行だけを書く（先例: [言語仕様](language-spec.md) などの「照合した節の分だけ」）。照合の範囲はそのスライスの設計で決める。採らなかった案: B（本スライスに含める）は、約 1,300 行の照合で規模を見積もれず、テストの追加がその判断で止まりうる。C（スライスを作らず輪番と次の done の実装 PR に任せる）は、design の分がいつ終わるかが決まらず、ロードマップの 🟡 を閉じる条件が残らない。

### placeholder-aud-022 実装スライス（`BudgetConfig` の全 field の境界を、tree と VM の同じ表で確かめる）

> 状態: **ready**（本小節は設計時点の記録）。進捗は [`slices.toml`](slices.toml) の `placeholder-aud-022` を正とする。AUD-022（fuzz・stress・failure injection・網羅 matrix の gate）の残りのうち、§6.2 の budget の境界の表を切る。判断の候補 Q1〜Q3 を設計 PR #902 に出し、判断役が Q1〜Q3 = A を選択した（PR #902）。下の実装範囲・受入基準はその形で書いてある。選んだ内容と理由は下の「決定記録」に書く。

- **設計時点の事実**（main `541d91e`。値は、実装範囲の形を試作したテスト〔commit していない〕を `cargo test` で走らせて得た）:
  1. §6.2 の表の field は 22 個（版 2、上限 19、`deadline`）ある。上限の境界のテストは `src/budget.rs`・`src/embedding.rs`・`tests/integration.rs`・`tests/host_function_call_charge.rs` などに散らばっていて、全 field を 1 つの表で tree と VM の両方に流すテストは無い（`tests/` と `src/` を `max_` の field 名と `limit`・`boundary` を含むテスト名で探した。別の名前のテストは残りうる）。
  2. 下の表の script を、公開の埋め込み API（`compile` → `link` → `run_audited`。backend は `TreeWalk` と `VmExperimental`）に既定の budget で流すと、使用量 U は次のとおりで、`heap` 以外は tree と VM で同じだった。

     | 上限の field | script の中身 | U |
     |---|---|---|
     | `total_fuel` | `while` を 5 回 | 79 |
     | `max_live_heap_bytes` | List literal と文字列の連結 | tree 954・VM 1012（peak） |
     | `max_string_allocations`・`max_string_bytes`・`max_single_string_bytes` | `"ab" + "cd"` と、それに `"e"` を連結 | 5・14・5 |
     | `max_source_count`・`max_source_bytes`・`max_import_count`・`max_import_bytes` | 10 byte の module を 2 つ import する 46 byte の root | 3・66・2・20 |
     | `max_single_source_bytes` | 10 byte の root | 10 |
     | `max_collection_elements` | `[1,2,3]` | 3 |
     | `max_input_calls`・`max_input_bytes` | 5 byte の行を `input()` で 2 回 | 2・10 |
     | `max_output_calls`・`max_output_bytes`・`max_host_request_bytes` | `print(1)` と `print(2)` | 2・4・4 |
     | `max_host_calls`・`max_host_response_bytes`・`max_host_call_bytes` | 5 byte の名前を返す `list_dir` を 2 回 | 2・10・10 |
  3. run の budget の上限を U+1・U にすると `Completed`、U−1 と 0 にすると監査の Terminal が `BudgetExceeded(<その resource>)` になった（19 個すべて、tree と VM）。U−1 で止まった run の使用量は上限以下、`usage.reserved` は 0 だった。上限を `u64::MAX`（`u32` の field は `u32::MAX`）にした run は `Completed` だった。
  4. 上限が 0 で消費も 0 の run は、空の script で `Completed` になる。例外は 2 つで、空の script でも root の 1 本を数える `max_source_count` と、実行の土台を数える `max_live_heap_bytes` は `BudgetExceeded` になる。この 2 つは消費 0 の入力を作れない。
  5. 上限を U−1 にしたときの adapter の呼び出しの回数は、`max_input_calls`・`max_output_calls`・`max_output_bytes`・`max_host_calls`・`max_host_request_bytes` が 1 回（超える 2 回目を呼ばない）、`max_input_bytes`・`max_host_response_bytes`・`max_host_call_bytes` が 2 回（応答を受け取ってから数える）だった。`input` を読み切ってから数えることは [Capability Model仕様](capability-model.md) の逸脱一覧（§7・§10・§19 の行）にある。
  6. 表の script を `try` で囲み `catch` に `print` を置いた script は、その script の使用量より 1 小さい上限で `BudgetExceeded` になり、`catch` の `print` は呼ばれなかった（tree・VM）。import は top level にしか書けないので、import を使う 4 個では試していない。
  7. `deadline`（作成時 + 30 秒）の 1 ns 前に始めた run は `Completed`、ちょうどと 1 ns 後は `DeadlineExceeded` で、`print` は 0 回だった（tree・VM）。版の 2 つは、現在の値の前後の版を `BudgetConfig::validate` と `EmbeddingRequest::new` がそれぞれの `ConfigError` で拒否した。
  8. **目標との差 1:** `BudgetUsage.peaks.collection_elements` は、共有の builtin と index 代入で作った要素数を映さない。`range(0, 7)`・`split`（3 要素）・`list_dir`（2 件）・空の Dict への新しい key の代入は、上限の判定は正しく効く（U−1 で `BudgetExceeded`）のに peak は 0 のままである（tree・VM）。`src/builtin_core.rs` の `check_collection_size` が上限だけを見て、`src/budget.rs` の `note_collection_elements` を呼ぶ所が無い。[実行予算・協調実行仕様](execution-control.md) §3 は成功した検査で peak を更新すると定める。同仕様の Slice 1 の小節に「未接続」の記録はあるが、逸脱一覧に行は無い。
  9. **目標との差 2:** `Engine::link` は `max_import_count` を超える import でも resolver を 1 回呼ぶ（上限 1 で 2 つ import すると 2 回、上限 0 で 1 回。tree・VM）。§6.2 の表は「resolver副作用前拒否」とする。module を読み終えてから数える順（`src/embedding.rs:1731-1735`）は [組み込みAPI仕様](embedding-api.md) の fix-link-request-budget-charge で決めたものだが、§6.2 との差は逸脱一覧に無い。
- **実装範囲**（`tests/budget_boundary_matrix.rs` を足す。`src/` は変えず、依存 crate も足さない）:
  1. **表**: 事実 2 の 19 個の上限を 1 行ずつ、field の設定・使用量の読み方・script・期待する U・U−1 のときの adapter の呼び出しの回数として持つ。U は `total_fuel` と `max_live_heap_bytes` だけ既定の budget の run から取り、ほかは表に数で書く（読み方と課金が同じ向きに誤ったときに気づくため）。
  2. **境界**: 行ごとに、上限を U+1・U・U−1 にして tree と VM で流す。script の消費が上限に対して N−1・N・N+1 になることに当たる（Q3）。上限 0 は、空の script の成功と、消費する script の失敗を別のテストにする（§6.2 の「0消費成功と1消費失敗を別test」）。
  3. **`BudgetConfig` の field の数え漏れ**: テストの中で `BudgetConfig` を `..` なしで分解し、field が増えたらコンパイルが通らないようにする。
  4. **link**: source と import の 5 個は、`LinkRequest` の budget でも U と U−1 を流し、`LinkError::BudgetExceeded` の resource と phase、resolver の呼び出しの回数を見る。
  5. **既知の差**: 事実 8・9 は、今の値を期待として持つ別の表にし、差が消えたらテストが落ちて表と逸脱一覧の行を消すことに気づけるようにする。失敗の文にそう書く。表の注記と失敗の文には、この表が目標を変えるものではないこと（§6.2 の「resolver副作用前拒否」と[実行予算・協調実行仕様](execution-control.md) §3 の peak の更新は目標のまま）も書く（Q2）。
- **範囲外（逸脱）:**
  - AUD-022 のほかの残り。§6.1 は `aud-022-capability-matrix`、§6.3 と §6.2 の「全fieldで次も必須とする」の箇条は `aud-022-audit-budget-matrix`、§5.3 は `aud-022-failure-stress`、§5.2 は `aud-022-fuzz-targets`、§6.4 は `aud-022-backend-conformance`（どれも `todo`。Q1）。
  - adapter を通らない上限の「操作の前の拒否」の順序（§6.2 の `max_live_heap_bytes` の「allocation前」、`max_source_count` の「parse前拒否」、`max_collection_elements` の「mutation前拒否」など）。本スライスの表は停止の理由・使用量・adapter の呼び出しの回数だけを見るので、確保や parse をしてから止まる実装でも通る。`aud-022-audit-budget-matrix` が持つ。一部は既存テストが見ている（REPL の `push` が上限で止まったときに List が変わらないことは `tests/integration.rs` の `collection_limit_is_consistent_in_both_engines`、link が module の parse の前に課金することは `src/embedding.rs` の `lrb_at_03_cache_hit_and_charge_before_parse`）。
  - 目標との差 1・2 を直すこと（Q2）。
  - 受け取る byte を溜める前に止めること（Capability Model仕様の逸脱一覧の行）、`input`・`args()` の String を数えること（`fix-str-result-heap-track`）、compile の budget（`tests/compile_parse_budget.rs`）、登録 host function の課金（`tests/host_function_call_charge.rs`）、REPL と scheduler の経路。
  - `.github/**` の変更が要る分（§4.1 の `fuzz-smoke`、§5.1 の weekly・release の実行、§5.3 の資源制約の job）。凍結ファイルなのでループは変えない（[開発ループの守り](loop-guard.md) §3.1）。placeholder-rev-024 の Q3=A と同じく、スライスにせず冒頭の逸脱一覧の行に残す。
- **既存テスト:** 変えるものは無い。`src/` を変えず新しいファイルを足すだけで、期待値は事実 2〜9 の今の挙動である。
- **done にする実装 PR で直す文書:** [実行予算・協調実行仕様](execution-control.md) の逸脱一覧に目標との差 1、本書の逸脱一覧に目標との差 2 の行を足す。[脅威モデル](threat-model.md) の逸脱一覧の TM-019 の行にも、差 2（上限を超える import で resolver を 1 回呼び、残余リスクの「budget上限までのresolver呼出し」を超える）を、本書の行を参照する形で書き足す。`docs/phase-gates.toml` は VRO-AT-04〜09 の `open` から `placeholder-aud-022` を外す（後続のスライスの id は設計 PR で `open` に足してある）。VRO-AT-07 は、範囲外の要素が残るので `open` を残し、`tests` にこのテストを足して `note` を直す。ロードマップの AUD-022 は 🟡 のままにする。
- **想定の変更規模:** `src/` 0 行、テスト 350〜450 行、文書 5〜10 行。触る仕組みは budget の境界のテスト 1 つ、受入基準は 5 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。言語の挙動・課金・監査を変えないので、同節の tree と VM の規則は当たらない。
- **触る trust boundary と脅威:** テストを足すだけで、[脅威モデル](threat-model.md) §6 の B1〜B6 の実行時の挙動は変えない。確かめる性質は TM-005・TM-006・TM-018・TM-019（資源の枯渇）、TM-016（budget の停止を catch できない）、TM-017（backend の差）に当たり、BBM-AT-01〜04 が示す。
- **受入基準:**
  - **BBM-AT-01（境界）:** 19 個の上限のそれぞれで、U+1 と U は `Completed`、U−1 は `BudgetExceeded` になり、監査の Terminal の resource がその field のものである。U は tree と VM で同じ（`max_live_heap_bytes` を除く）。確かめ方: `tests/budget_boundary_matrix.rs`。
  - **BBM-AT-02（0）:** 上限 0 で、消費する script は `BudgetExceeded`、空の script は `Completed` になる。消費 0 の入力を作れない `max_source_count` と `max_live_heap_bytes` は、空の script でも `BudgetExceeded` になることを確かめる。消費する script と空の script は別のテストにする。確かめ方: 同上。
  - **BBM-AT-03（止まり方）:** U−1 の run で、adapter の呼び出しの回数が表のとおりで、使用量は上限以下、`usage.reserved` は全部 0 である。import を使わない 15 個は、`try` で囲んでも `catch` の中の `print` が呼ばれない。確かめ方: 同上。
  - **BBM-AT-04（版・deadline・link）:** 版の 2 つは前後の版を `ConfigError` で拒否し、`deadline` は 1 ns 前で `Completed`、ちょうどで `DeadlineExceeded`（`print` 0 回）になる。link は実装範囲 4 のとおりになる。確かめ方: 同上。
  - **BBM-AT-05（既知の差と変えない範囲）:** 実装範囲 5 の表が今の挙動と一致し、目標を変えないことが表の注記と失敗の文にあり、差 1 の行が実行予算・協調実行仕様の、差 2 の行が本書の逸脱一覧にあり、脅威モデルの逸脱一覧の TM-019 の行にも差 2 がある。差分に `src/`・`.github/`・`Cargo.toml`・`Cargo.lock` が無く、既存テストを変えずに 3 OS の `cargo test` が通る。確かめ方: 同上、差分と CI。
- **決定記録（判断役が選択（PR #902）。Q1=A・Q2=A・Q3=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/902#issuecomment-8289172933 、決定 https://github.com/kamonabe1927/Tsumugi/pull/902#issuecomment-8289215289 。
  - **Q1 = A**（AUD-022 の残りの分け方と最初のスライス）: §6.2 の budget の境界の表を本スライスにし、残りを後続 5 本（`todo`）に分ける。理由: §16 Slice 3 の変更対象は 4 つの仕組み（fuzz target、schedule、matrix harness、stress・failure injection）を並べていて、1 本では[開発ループ手順書](loop-runbook.md) §14.1 に収まらない。budget の表は `src/`・依存・凍結ファイルを変えず、今の CI の `cargo test` で走るので、すぐに再現可能な検証になる（原則 3・9、優先順位の表「再現可能な検証」）。本スライスの範囲は §6.2 の表の境界だけで、同節の「全fieldで次も必須とする」の箇条は `aud-022-audit-budget-matrix` に残る。採らなかった案: B（fuzz target を先にする）は、nightly と依存 crate を本体の build・MSRV から切り離す形の判断が先に要り、PR の `fuzz-smoke` は `.github/**`（凍結）なので CI で走らせる場所がまだ無い。C（capability・budget・audit の matrix を 1 本にまとめる）は、仕組みが 3 つになり、受入基準も 5 項目を超えて §14.1 の上限に収まらない（原則 8）。
  - **Q2 = A**（目標との差 1・2 の扱い）: 実装 PR で逸脱一覧に行を足し、テストは今の値を「既知の差」の表として持つ。`src/` は変えず、直すスライスは足さない。理由: 差が記録に残り、差が消えたらテストが落ちて行を消すことに気づける（原則 9）。テストを足すスライスに tree と VM の `src/` の変更を混ぜない（原則 8、手順書 §14.1）。逸脱一覧の行をスライスにするのは週次計画か kamonabe の issue、という流入の弁（手順書 §12.3）にも合う。どちらの差も上限の判定は効いたままで、main に前からあり、このスライスが作るものでも広げるものでもない。**守ること:** 既知の差の表は目標を変えない（実装範囲 5）。審査が引き継ぎとして後続のスライスを求めたときは、[開発ループの守り](loop-guard.md) §4.3 に従う（この決定は審査の結論を先取りしない）。採らなかった案: B（collection の peak だけを直す）は、tree と VM の `src/` の変更が入って仕組みが 2 つになり、課金・監査の観測値を変える変更として別の受入基準と差分テストが要る。差 2 は残り、扱いも揃わない。C（差を書かない）は、分かった差を記録せず、原則 9「未解決事項も記録」に反しうる。
  - **Q3 = A**（N−1・N・N+1 の作り方）: script を固定し、上限を使用量 U の U+1・U・U−1（と 0）にする。§6.2 の「消費量を厳密に`N-1`、`N`、`N+1`へ構成する」は、この形で満たすと読む。§6.2 の本文（目標）は書き換えない。理由: 「消費 U・上限 U+1／U／U−1」は「上限 N・消費 N−1／N／N+1」と同じ大小関係で、§6.2 が確かめたい境界をそのまま見る。fuel と heap は課金表の版で値が動き、1 刻みの script を 3 本ずつ持つ形は版のたびに作り直しになる。1 つの形で 19 個を書け（原則 8）、fuel と heap 以外の U を表に数で書くので、読み方と課金が同じ向きに誤っても気づける（原則 9）。挙動・公開 API は変えない。採らなかった案: B（上限を N に固定し、消費の違う script を 3 本ずつ作る）は §6.2 の字面どおりだが、fuel と heap で 1 刻みの script を作りにくい。確かめられる関係は A と同じで、壊れやすさだけが増える。

### placeholder-aud-045 実装スライス（README に install の案内を書き、案内の command を `cargo test` で確かめる）

> 状態: **ready**（本小節は設計時点の記録）。進捗は [`slices.toml`](slices.toml) の `placeholder-aud-045` を正とする。AUD-045（MSRV・CI・install・release・OCI・運用 gate）の残りのうち、§16 Slice 1 で未了の install の案内（§7.1）を切る。判断の候補 Q1〜Q4 を設計 PR #906 に出し、判断役が Q1〜Q4 = A を選択した（PR #906）。下の実装範囲・受入基準はその形で書いてある。選んだ内容と理由は下の「決定記録」に書く。

- **設計時点の事実**（main `897749b`。cargo 1.99.1・macOS で、リポジトリの外の一時 directory に install して確かめた）:
  1. `README.md`・`README.ja.md` に `cargo install`・`.cargo/bin`・uninstall の記述は無い（`install`・`PATH` を文字列で探した）。package version と言語 revision が独立した番号であることは `README.ja.md:32` にある。§16 Slice 1 のほかの変更対象（`rust-version`、`msrv` job）は入っている（`Cargo.toml`、`.github/workflows/ci.yml`）。
  2. Git tag と GitHub Release は 0 件である（GitHub の API）。§7.1 の tag からの install は、まだ実行できない。
  3. `cargo install --locked --path .` は成功し、install した `tsumugi` は script の出力を出して終了コード 0 になる。同じ version をもう一度 install すると、`--force` の有無によらず置き換わる。`cargo uninstall tsumugi` は入れた実行ファイルを消す。
  4. **分かった問題:** main `897749b` の §7.1 の command（`--bin` が無い）だと、`tsumugi` のほかに開発用の `gen_builtins_doc` も install される（`src/bin/gen_builtins_doc.rs`。実行した場所に `docs/generated/builtins.md` を作るツール）。`--bin tsumugi` を付けると `tsumugi` だけになる。§7.2 の archive は binary を 1 つだけ置く形で、`gen_builtins_doc` を配る想定は無い。
  5. tag からの経路は、リポジトリの写しに `v0.1.0`・`v0.2.0` の tag を付けた一時リポジトリを `--git file://…` に渡して試した。`--tag` と `--bin tsumugi` を付けた install、新しい tag への更新、`--force` を付けた古い tag への戻し、uninstall がどれも成功し、`tsumugi --version` の番号が tag に合って変わった。
  6. 空の `CARGO_HOME` で `cargo test --no-run --locked --all-features --test slices_contract` を走らせたあと、`cargo install` は `--offline` で成功した。debug build で約 5 秒だった。
  7. 子の cargo を呼ぶテストの先例は `tests/no_default_features_build.rs`（専用の `--target-dir`）。`cargo install` を走らせるテストは無い（`tests/` を `cargo install` で探した）。`--version` の stdout を完全一致で見るテストも無い（`tests/cli_vm_warning.rs:112` は warning の数だけを見る）。
  8. main の ruleset の必須 check は `Lint (fmt + clippy)`・`Loop scripts (python)`・`Test`（3 OS）・`MSRV (1.97.0)`・`Coverage` の 7 つである（GitHub の API）。VRO-AT-01 の「required」に当たる設定は入っているが、リポジトリの外の設定なので `cargo test` では確かめられない。
- **AUD-045 の残りの仕分け**（Q1）:

  | 残り | 扱い |
  |---|---|
  | README の install の案内（§7.1） | 本スライス |
  | `tsumugi --version` の固定の出力（§7.1） | 後続の `aud-045-version-output`（`todo`） |
  | `coverage`・`docs`・`manifest` の job、SHA pin、artifact の保存期間、release の workflow（§4・§7・§8） | `.github/**` は凍結ファイルで、ループは変えない（[開発ループの守り](loop-guard.md) §3.1）。冒頭の逸脱一覧の行に残す |
  | OCI image（§9） | 検証済みの draft release のあとに始める（§16 Slice 5 の開始条件）。逸脱一覧の行に残す |
  | Kubernetes の参照用 Job（§10・§11） | image の公開前に作らない（§1.1）。逸脱一覧の行に残す |
  | 運用 SLO・証跡（§13） | 参照用 Job のあと（§16 Slice 7）。逸脱一覧の行に残す |
- **実装範囲**（`README.md`・`README.ja.md` と、新しい `tests/install_contract.rs`。`src/` は変えず、依存 crate も足さない）:
  1. **README**: `README.ja.md` に「## インストール」、`README.md` に「## Install」を、クイックスタートの前に足す。中身は次のとおり。
     - source からの install: `cargo install --locked --path . --bin tsumugi`
     - 同じものの再 install: `cargo install --locked --path . --bin tsumugi --force`
     - release tag からの install: `cargo install --locked --git https://github.com/kamonabe1927/tsumugi.git --tag v<semver> --bin tsumugi tsumugi`。公開した release はまだ無く、最初の release のあとに使えることを、command のすぐ前に書く（Q3）。この注記は command から離さず、最初の release の PR で消す。
     - install 先（`$CARGO_HOME/bin`、未設定なら `~/.cargo/bin`）と、PATH への追加: `export PATH="$HOME/.cargo/bin:$PATH"`（Windows は `%USERPROFILE%\.cargo\bin`）。`CARGO_HOME` を変えているときは、その `bin` を足す。
     - uninstall: `cargo uninstall tsumugi`
     - 要る Rust は `Cargo.toml` の `rust-version` を見ること（番号は写さない。写しを増やすと placeholder-rev-011 の検査の表に足すことになる）。
     - crates.io には公開していないこと、tag からの install は低保証の経路で、署名ずみ binary と同じ保証を持たないこと（§7.1）。
  2. **目標の章の command**（本設計 PR で直した。Q2）: §7.1 の 3 つの `cargo install` と、§14.1・§15.3 の `cargo install` に `--bin tsumugi` を足した。変わるのは command の文面だけで、実装 PR では変えない。
  3. **文書の検査**: 両方の README の install の節の `bash` のブロックに上の 5 つの command が 1 行ずつあること、README 全体で `cargo install` で始まる行がどれも `--locked` と `--bin tsumugi` を持ち、`--path .` か `--git … --tag …` のどちらかを使うこと（`cargo install tsumugi` を案内しない）を確かめる。§7.1 の 3 つの command が README と同じであることも確かめる。検査は「ファイルの中身 → 問題の一覧」の関数にし、崩した文字列で落ちることを同じファイルのテストで確かめる。改行は CRLF を LF に直してから読む。
  4. **実行の検査**（Q4）: README の source からの command を、`CARGO_TARGET_TMPDIR` の下の `--root`・`--target-dir` に向けて子の cargo で走らせる。足す引数はこの 2 つと `--offline`・`--debug` だけで、`RUSTFLAGS`・`CARGO_ENCODED_RUSTFLAGS` は外す。install した実行ファイルを §15.3 の smoke の script で走らせ、`--force` で入れ直し、uninstall する。CI で延びる時間は測っていない（事実 6 は手元の値）ので、実装 PR の本文に CI の実測を書く。
- **範囲外（逸脱）:**
  - 上の表で本スライス以外に回したもの。冒頭の逸脱一覧の行はそのまま残る。
  - tag からの install・更新・戻しを `cargo test` で確かめること。release tag がまだ無い。事実 5 は一時リポジトリでの確かめで、GitHub の release tag で再現できること（VRO-AT-11）の証拠にはしない。
  - rollback の案内（§14.1）。戻す先の release が無いので、§16 Slice 4 の install/rollback runbook で書く。
  - PATH の command の実行。shell と OS で違うので、文があることだけを確かめる。
  - release build での install。検査は時間を抑えるため `--debug` で走らせる。
  - `gen_builtins_doc` を bin でなくすこと（Q2 の B）。`--bin` を付けずに install した人には、今と同じく両方が入る。
- **既存テスト:** 変えるものは無い。`markdown_relative_links_resolve`（`tests/slices_contract.rs`）は README も読むので、足すリンクは実在するファイルに向ける。
- **done にする実装 PR で直す文書:** 冒頭の逸脱一覧から README の install の行を消す。`docs/phase-gates.toml` は VRO-AT-01〜03・10〜15 の `open` から `placeholder-aud-045` を外す。どの行も確かめていない要素が残るので `tests = []` のままにし（§19.2 の D-198 の決定記録）、残りの数は変わらない。VRO-AT-11 の `note` には、source からの install はこのテストが確かめ、GitHub の release tag からの install・更新・rollback は確かめていないことを書く（`open` の `aud-045-version-output` は残す）。`README.ja.md` の `tests/` の一覧に 1 行足す。ロードマップの AUD-045 は 🟡 のままにする。
- **想定の変更規模:** `src/` 0 行、テスト 150〜250 行、文書 50〜70 行。触る仕組みは install の契約テスト 1 つ、受入基準は 5 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。言語の挙動・課金・監査を変えないので、同節の tree と VM の規則は当たらない。
- **触る trust boundary と脅威:** [脅威モデル](threat-model.md) §6 の B1〜B6 の実行時の挙動は変えない。配布の経路は TM-012（改竄された依存・更新）に関わり、`--locked` を必ず付けること、tag からの install が低保証であることを README に書く（INS-AT-01・02）。
- **受入基準:**
  - **INS-AT-01（案内の command）:** 両方の README の install の節に、source からの install・再 install・tag からの install・PATH への追加・uninstall の 5 つの command があり、`cargo install` の 3 つは §7.1 と一致する。確かめ方: `tests/install_contract.rs`。
  - **INS-AT-02（誤った案内をしない）:** README の `cargo install` の行は、どれも `--locked` と `--bin tsumugi` を持ち、`--path .` か `--git … --tag …` を使う。公開した release がまだ無いこと（tag からの command のすぐ前）、crates.io に無いこと、tag からの install が低保証であることが両方の README にある。確かめ方: 行の形は同上、3 つの文は差分のレビュー。
  - **INS-AT-03（実行）:** source からの command で install すると、`bin` に入るのは `tsumugi` だけで、smoke の script の stdout が `tsumugi smoke ok` と改行に完全に一致し、終了コードが 0、`--version` の stdout が `tsumugi <package version>` で始まる（後続の `aud-045-version-output` が続きを足しても通る形）。`--force` の入れ直しが成功し、uninstall のあとに実行ファイルが残らない。確かめ方: 同上（3 OS の CI）。
  - **INS-AT-04（崩すと落ちる）:** 次の文字列をそれぞれ渡すと、そのファイルを挙げた問題が返る: 5 つの command のどれか 1 つを消す、`--locked` を外す、`--bin tsumugi` を外す、`cargo install tsumugi` を足す、`--tag` を `--branch main` にする、install の節を消す、§7.1 の command だけを変える。確かめ方: 同じファイルのテスト。
  - **INS-AT-05（変えない範囲）:** 差分に `src/`・`.github/`・`Cargo.toml`・`Cargo.lock` が無く、既存テストを変えずに CI が通る。確かめ方: 差分と CI。
- **決定記録（判断役が選択（PR #906）。Q1=A・Q2=A・Q3=A・Q4=A）**: 判断の候補 https://github.com/kamonabe1927/Tsumugi/pull/906#issuecomment-8301899274 、決定 https://github.com/kamonabe1927/Tsumugi/pull/906#issuecomment-8301938367 。
  - **Q1 = A**（AUD-045 の残りの分け方）: README の install の案内と契約テストを本スライスにし、`--version` の固定の出力を後続の `aud-045-version-output`（`todo`）に分ける。`.github/**` の変更が要る分と、release・image の公開を待つ分はスライスにせず、逸脱一覧の行に残す。理由: §16 は依存順を固定していて、Slice 1 の未了分が先である。`src/` を変えない 1 つの仕組みに収まる（原則 8、[開発ループ手順書](loop-runbook.md) §14.1）。ループは `guard` 区分のファイルを変える PR を自分から出さず（[開発ループの守り](loop-guard.md) §3.1。先例は placeholder-rev-024 の Q3=A）、残りは逸脱一覧に記録が残る（原則 9）。採らなかった案: B（`--version` も入れる）は、commit の SHA の取り方という別の判断と `src/`・build script の変更が入り、仕組みが 2 つになる。C（残りを全部スライスにする）は、凍結と開始条件が解けないかぎり進まず、寝かせと目覚めを繰り返すだけで、逸脱一覧より見える情報も増えない。
  - **Q2 = A**（`gen_builtins_doc` も入ること）: 案内する `cargo install` に `--bin tsumugi` を付け、§7.1・§14.1・§15.3 の command も同じ形に直す。理由: `src/`・`Cargo.toml` を変えずに、利用者に入るものを `tsumugi` だけにでき、変更が最も小さい（原則 8）。§7.2 の archive が binary を 1 つだけ置く形ともそろう。言語の挙動・公開 API は変えない。採らなかった案: B（`examples/` に移す）は、生成の command と、それを書いた文書・生成物・監査テストの除外の一覧を直す別の変更が入る。C（そのままにして README に書く）は、実行した場所にファイルを作る開発用ツールが利用者の PATH に残る。
  - **Q3 = A**（release の前に tag からの install を書くか）: command を書き、公開した release はまだ無く最初の release のあとに使えることを、すぐ前に書く。理由: §7.1 は tag からの install を supported な経路に挙げ、逸脱一覧の README の行もこの案内が無いことを逸脱とする。今は使えないことを同じ場所に書くので、確かめていない経路を使えるようには見せない（原則 9）。**守ること:** GitHub の release tag で確かめていないことを、範囲外の記述と VRO-AT-11 の `open`・`note` に残す。注記は最初の release の PR まで command から離さない。採らなかった案: B（最初の release まで書かない）は、逸脱一覧の行が半分残り、案内とテストの変更が release の作業に持ち越される。C（注記なしで書く）は、今は失敗する command を使えるものとして案内し、原則 9 に反しうるとして外した。
  - **Q4 = A**（確かめ方）: 文の検査に加えて、source からの install・smoke・入れ直し・uninstall を `cargo test` の中で子の cargo に実行させる。理由: §15.3 の install smoke を 3 OS の CI で毎回再現でき、`bin` に入るのが `tsumugi` だけであることも実行で確かめられる（原則 9、優先順位の表「再現可能な検証」）。**守ること:** 実装 PR に CI の実測の時間を書く。採らなかった案: B（文の検査だけ）は、command や bin の構成が変わって壊れても気づけない。

## 17. 最終受入基準

本文書の「実装済み」への変更は次をすべて満たした場合だけ許可する。

| ID | 基準 |
|---|---|
| VRO-AT-01 | `rust-version = "1.97"`、stable/MSRV CI、3 OS testがrequired |
| VRO-AT-02 | fmt、all-targets Clippy、coverage 80%、docs drift、manifest validation成功 |
| VRO-AT-03 | 全Actionが40桁SHA pin、release permissionがprotected jobだけ |
| VRO-AT-04 | 4 fuzz targetのPR/weekly/release profile、minimize、artifact retentionが動作 |
| VRO-AT-05 | resource-constrained、stress、failure injectionでpanic/deadlock/OOM前無制限allocationが0 |
| VRO-AT-06 | Capability matrixとCAP-AT-01〜30の該当項目が成功 |
| VRO-AT-07 | 全`BudgetConfig` fieldのN-1/N/N+1、overflow、reservation、deadlineが成功 |
| VRO-AT-08 | audit Started/Terminal、sequence、host pair、budget、yield/resume、redaction、sink failureが完全 |
| VRO-AT-09 | treeが規範backend。VMは差分0までexperimentalを強制 |
| VRO-AT-10 | 6 binary artifact、SHA256SUMS、GitHub Release、SBOM、provenance、signatureが完全 |
| VRO-AT-11 | Cargo install、upgrade、uninstall、rollback手順がrelease tagで再現可能 |
| VRO-AT-12 | OCI amd64/arm64、fixed SemVer tag/index digest、UID/GID 65532、read-only、entrypoint、SBOM、署名が完全 |
| VRO-AT-13 | image公開前にKubernetes manifestが存在せず、公開後manifestは規範templateと一致 |
| VRO-AT-14 | kubeconform strict、server dry-run、CNI/競合policy/negative probe、deploy順、rollback drillが成功 |
| VRO-AT-15 | service/Helm/CronJobを追加せず、参照用JobのSLOと証跡を満たす |

## 18. ロードマップ・AUD項目との対応

- **Phase 7:** timeout・golden・scalingという現行土台へ、本文書のfuzz、stress、資源制約、failure injection、capability、budget、audit、backend conformance、release/OCI/Kubernetes gateを追加する。VRO-AT-01〜15完了までPhase 7は部分実装のままとする。
- **AUD-022:** 既存のtimeout、完全一致golden、fixture整合、一時directory分離を維持し、Slice 3で網羅matrix、fuzz、failure artifact、backend semantic comparisonを完成させる。
- **AUD-045:** Slice 1、2、4でMSRV、Cargo install、release artifact、GitHub Release、Action SHA pin、rollbackを完成させる。
- **配布・運用資材不足:** Slice 4〜7でbinary release、OCI、参照用Kubernetes Job、runbook、SLOを順に追加する。存在しないimageを参照する先行manifestは禁止する。

本文書で未決定事項は残さない。toolやbase imageのpatch version・digestは、実装時点で本文書の固定policyに従って機械取得しSHAへpinする実装値であり、architectureや運用方針を再判断する事項ではない。

## 19. Phase の完了 gate の一覧と検査

issue #547 を受け入れて足した。[ロードマップ](roadmap.md)のマイルストーン表の「完了 gate」列は、Phase ごとの完了条件を節・spec の slice・受入 ID の文章で並べている。
これでは「その Phase の残りはいくつか」を数えられず、作業の選び方（[開発ループ手順書](loop-runbook.md) §6.2 の 6・§9）にも振り返り（同 §9.1）にも使えない。
そこで、各 Phase の完了 gate を受入 ID の一覧にし、各 ID を満たすテストを紐づけ、Phase ごとの「満たした数 / 全数」を `cargo test` で出す。
数は振り返りのための観測であり、目標値や閾値を置かない（同 §9.1）。数を理由に CI を落とすことはしない。

### 19.1 置き場所

- 一覧は `docs/phase-gates.toml` の 1 ファイルに置く（Phase 0〜7 を 1 ファイルで持つ）。理由: 検査のテストが機械的に読む正本で、[`slices.toml`](slices.toml) と同じく 1 ファイル・同じ TOML の部分集合にすると、検査の書き方と読み手の探し方が 1 つで済む。Phase ごとに各 spec へ表を置く形は、Phase 2・5・6 のように gate が複数の spec にまたがる Phase で同じ ID の行が 2 か所に分かれる。
- ファイルの冒頭のコメントにフィールドの定義だけを置き、運用の規則は本節と手順書に置く（`slices.toml` と同じ分け方）。
- ロードマップの「完了 gate」列は、一覧に載った Phase について `docs/phase-gates.toml` の該当 Phase を参照する形に変える。列の文章は残してよいが、残りの数は書かない（状態の正本は一覧と検査の出力。[ドキュメント運用ガイド](documentation-guide.md)「状態の正本は粒度ごとに 1 箇所だけ」）。

### 19.2 エントリの形

```toml
[[gate]]
phase  = 0                                          # 必須。0〜7
id     = "TM-AT-07"                                 # 必須。受入 ID（spec にある名前そのまま）
source = { doc = "docs/threat-model.md", section = "Phase 0" }  # 必須。ID が書かれた見出し（完全一致）
tests  = ["tests/value_nesting_depth_limit.rs::<関数名>"]  # 必須。満たすテスト。まだ無ければ []
open   = ["fix-closure-capture-chain-stack"]        # 任意。満たすのにまだ要るスライスの id
note   = "closure の capture の連鎖の破棄は open のスライスで直す"  # 任意

[[unnumbered]]
phase  = 0                                          # 必須。0〜7
source = { doc = "docs/threat-model.md", section = "Phase 0" }  # 必須。条件が書かれた見出し（完全一致）
note   = "actor・asset・trust boundary・保証/非保証・責任分界が release documentation から参照できる（受入 ID が未採番）"  # 必須。条件の中身
```

- `[[unnumbered]]` の必須フィールドは `phase`・`source`・`note` の 3 つで、`id`・`tests`・`open` は持たない。

- `tests` の 1 項目は `<リポジトリからの相対パス>::<関数名>` と書く。パスは `tests/` か `src/` の下の `.rs` で、その中に `fn <関数名>` がある。
- 1 つの受入 ID は、その ID が完了 gate に挙がる Phase ごとに 1 行だけ持つ（同じ `phase` と `id` の組を 2 行にしない）。ID に部分がある書き方（「TM-AT-12（host 部分）」など）は、`id` を `TM-AT-12` にし、部分を `note` に書く。
- 完了 gate が節や spec の slice（「第11節 Phase 0」「C1〜C10」など）で書かれているものは、その節・slice の受入基準にある受入 ID に開いて並べる。受入 ID が採番されていない条件は `[[unnumbered]]` に 1 行ずつ置き、全数に入れずに別に数える。
- **決定記録（判断役が選択（PR #558）、Q3=A）:** 受入 ID の無い条件は `[[unnumbered]]` に置き、全数に入れずに別に数える。ID の採番は各 spec の設計で行う。理由: 一覧の `id` を spec にある名前だけにすれば、spec が実装の正本のままで、§19.3 の 2 の検査を例外なしに当てられ、未採番の条件も失われない（原則 9）。採らなかった B（一覧の中で仮の ID を振って全数に入れる）は、spec に無い ID が一覧にだけ生まれ、ID の正本が 2 か所になる。
- **決定記録（TM-AT-12 の行。判断役が選択（PR #716）、Q2=B）:** Phase 0 の TM-AT-12（host 部分）の行は、[脅威モデル](threat-model.md) §11 の原文（dependency lock・review・OS 隔離が
  Tsumugi 保証外の host 責任として明記される）を要素に分け、要素ごとに threat-model の決まった節の記述の語を確かめる契約テスト（`tests/threat_model_traceability.rs`）を `tests` に置いて満たす
  （同 PR の Q1=A。本項の形と §19.3 の検査は変えない）。これは TM-AT-12 の行だけの記録で、文書の記述を求める行一般の規則ではない。phase-gates-b・c の行は各設計で決める。
  理由: 一般化の根拠（b・c に「文書に明記される」形の行が出ること）を §17 の VRO-AT の原文で確かめられず、裏付けが 1 例のまま一般化すると、記述の有無より強い性質を求める行を
  満たしたに数える余地が生まれる（原則 9）。PR #572 の決定記録と同じく、b・c の設計で同種の行が実際に出たら、この記録を根拠にその設計 PR で一般化する。詳細は
  「phase0-tm-at-12-gate 実装スライス」の決定記録。
- **満たした**: `tests` が空でなく、`open` が空のもの。`tests` があっても `open` があるもの（逸脱一覧の行が残る部分実装）と、`tests` が空のもの（まだ無い）は残りに数える。
- **決定記録（逸脱一覧に行が残る ID。判断役が選択（loop:drift #755 の D-198）、Q1=A）:** 逸脱一覧に行が残る受入 ID（行がその Phase の範囲の要素に当たるもの）は、
  直すスライスが無くても「満たした」に数えない。行を直すスライスがあれば `open` に書き、無ければ `tests = []` にして、部分を確かめるテストの名前と逸脱一覧の行を `note` に書く（残りに数える）。
  上の「満たした」の定義・§19.3 の検査・`tests/phase_gates_contract.rs` は変えない。phase-gates-a・b・c・b2 の小節の実装範囲 2 にある「直すスライスが無ければ `open` を空にし、
  `note` に逸脱一覧の行を指す」は、この記録より前の規則である。小節は設計時点の記録として残し、以後の行の置き方（phase-gates-b・b2・c2 の設計と実装を含む）はこの記録に従う。
  理由: マニフェストの「現在地の扱い」（正本に「満たしている」と記録され、再現可能なテストで裏付けられるまでは現行実装の保証として扱わない）と原則 9。上の項は `open` のある行を
  「逸脱一覧の行が残る部分実装」として残りに数えるので、逸脱が残る ID を残りに数えるのがこの定義の趣旨である。直すスライスが無いときだけ `open` を空にすると、同じ逸脱が「満たした」に入る
  （脅威モデルの D-184 の決定記録〔判断役が選択（PR #722）、Q1=A〕も「`note` は数に効かない」とこの穴を記録している）。テストの無い要素が 1 つでも残る ID を `tests = []` にする
  規則（phase-gates-a 小節の実装範囲 2）ともそろう。phase-gates-a の決定記録（PR #572）は基準を小節だけに置いたが、b・c の設計で §19.2 の文言では足りないと分かれば
  目標の章を直すとしており、これはその場合に当たる。採らなかった B（直さないと決めた逸脱は受け入れた差として「満たした」に数える）は、目標との差を逸脱一覧に残したまま
  Phase の完了の数に入れる。差を受け入れるなら目標の章か受入 ID の原文を変えるのが筋で、gate の数え方で吸収しない。
  反映の時点（main 190d4b9）で当たる行は Phase 1 の EMB-AT-09 の 1 行で、`open` に `fix-host-unwind-payload-drop` と `fix-run-audit-sink-panic` を置いた（`cargo test --test phase_gates_contract -- --nocapture` の Phase 1 の行が `満たした 4 / 全 13` から `満たした 3 / 全 13` になる）。
  `note` は e6 のテストで「run の中の panic も InternalFailure として返る」とするが、[組み込みAPI仕様](embedding-api.md)の逸脱一覧の `catch_host_unwind` の行（payload の `Drop` の panic が
  `run` の入口を貫通する。§11）と、sink の `submit` の unwind panic の行（公開の `Engine::run` は常に監査付きの `run_audited_inner` を通り、e6 のテストも audit sink を持つ engine で `run` を呼ぶ。その sink の `submit` の panic が `run` の入口を貫通する。§11）が、その要素に ID を名指しせずに当たる。これらは最初の探し方では見つからず、前者は PR #855 の審査の引き継ぎで、後者は同 PR の再レビューの指摘で挙がった（下の探し方の限界の形そのもの）。探し方: `docs/phase-gates.toml` の `[[gate]]` のうち「満たした」に数える 5 行（Phase 0 の TM-AT-12、
  Phase 1 の EMB-AT-01・04・09・13。Phase 5 は `[[gate]]` が無く、Phase 6 の 4 行と残りの Phase 0・1 の行は `open` があるか `tests = []` で、もともと残りに数える）の `note` を読んだ。
  あわせて、`source` の spec（[脅威モデル](threat-model.md)・[組み込みAPI仕様](embedding-api.md)）の逸脱一覧の表に、5 行の ID を名指しする行があるかを ID の文字列で探した（無かった）。
  審査の引き継ぎのあと、EMB-AT-09 の行を `note` の要素ごとに embedding-api の逸脱一覧の §11 の行と突き合わせた。残りの 4 行（TM-AT-12・EMB-AT-01・04・13）は要素ごとの突き合わせをしていない。
  EMB-AT-04 の `note` が指す `StartError` の行（`ContextBusy` が無い）は、原文が「borrowまたはContextBusyで拒否」で borrow による拒否で足りるので、当たらない。
  逸脱一覧の行が ID を名指しせずにその要素に当たり、`note` も触れていないものは、この探し方では見つからない（残りうる。ほかの spec の逸脱一覧も ID の名指しでは探していない）。
  Phase 2 の行は phase-gates-b の実装 PR #846 の取り消し（PR #854）で main に無い。#846 の CAP-AT-19 の行（`tests` 13 本・`open` なし。`note` が [Capability](capability-model.md) の
  逸脱一覧の §11.2 の行〔延期先は C8〕を指す。main 6f62bfb）が当たる例で、phase-gates-b の設計し直しでこの記録に従う。

### 19.3 検査（`tests/phase_gates_contract.rs`）

`tests/slices_contract.rs` と同じく、依存 crate を足さずに TOML の部分集合を読んで、次を確かめる。

1. 各 `[[gate]]` と各 `[[unnumbered]]` に必須フィールド（§19.2）があり、`phase` が 0〜7 である。`[[gate]]` は同じ `phase` と `id` の組が 1 行だけである。
2. 各 `[[gate]]` と各 `[[unnumbered]]` の `source.doc` が実在し、`source.section` がその見出しとして完全一致で存在する。`[[gate]]` は `id` がその見出しの節の本文に現れる（`[[unnumbered]]` は `id` を持たないので、この確かめは当てない）。
3. `tests` の各項目のパスが `tests/` か `src/` の下の `.rs` で（§19.2）、そのファイルが実在し、`fn <関数名>` を含む。`open` の各 id が `slices.toml` にあり、`done` でない。
4. Phase ごとに `Phase N: 満たした M / 全 K（残り K-M。ID 未採番 U）` を 1 行ずつ標準出力に出す（`cargo test --test phase_gates_contract -- --nocapture` で見える）。一覧に 1 行も無い Phase は `Phase N: 一覧なし` と出す。この行は数を出すだけで、数によって失敗しない。

1〜3 に反する行があればテストを失敗させ、どの行がどう反するかをまとめて出す（`slices_contract.rs` の `report` と同じ形）。

### 19.4 範囲外

- テストが tree と VM の両方で走っているかの検査（受入 ID の文面が両 engine を求めるかの読み取りは機械的に決まらない。[開発ループ手順書](loop-runbook.md) §6.7 の差分テストが engine の差を持つ）。
- テストが本当にその受入 ID の内容を確かめているかの判定（レビュー役が一覧を足す PR で見る）。
- `.github/workflows/` の変更（凍結ファイル。検査は CI が走らせる `cargo test` の中で行う）。
