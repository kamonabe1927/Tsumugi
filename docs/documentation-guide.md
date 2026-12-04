# Tsumugi — ドキュメント運用ガイド

このガイドは「どの情報をどのドキュメントに書くか」を定める。仕様駆動開発であり、設計正本（spec doc）が実装の正本である。各ドキュメントの役割を固定することで、情報の重複・drift・置き場所の誤りを防ぐ。

AI エージェント・人間のどちらも、新しい情報を書く前にまず「その情報はどの種別か」を判断し、下表の owning document へ書くこと。

## 大原則

- **仕様駆動開発であり、spec doc が実装の正本。** 実装と spec が食い違う場合は spec を正とし、spec を更新してから実装を直す。
- **ロードマップは spec を要約しない。進捗だけを追う。** 機能の詳細・採用/不採用の理由は spec に書く。ロードマップに detail を書き始めたら、それは置き場所の誤りである。
- **状態の正本は粒度ごとに 1 箇所だけ。** 項目（REV/AUD/Phase 残など）の状態（✅/🟡/⬜）は [ロードマップ](roadmap.md) の「ステータス一覧」表、実装スライスの状態は [`slices.toml`](slices.toml) が唯一の正本である。spec の実装状態（目標仕様に対する逸脱・未実装範囲）は各 spec の **逸脱一覧**（下記「逸脱一覧の持ち方」）が唯一の正本である。他の節・表・ドキュメントは状態を再掲せず、これらを参照する。同じ事項の状態を複数箇所に書くと食い違いの原因になる。

## 逸脱一覧の持ち方

各 spec の本文（章立てされた仕様）は **到達目標の確定仕様**であり、現在の実装状態ではない。目標と現状を同じ本文に混ぜると、正本が目標なのか現状なのか分からなくなる。そこで次のように置き場所を 1 つずつに分ける。

- **目標** = spec 本文の各章。実装状態を書かない。
- **現状** = spec ごとに **逸脱一覧を 1 つだけ**持つ。目標仕様に対する現在の逸脱と未実装範囲を表形式で記録する（逸脱と未実装範囲は 1 表でも、明確に分けた 2 表でもよい）。表は現在の逸脱と未実装範囲だけを持ち、**解消した行は削除する**（どのスライスで解消したかはスライス小節と git 履歴に任せる）。列は最低限、逸脱は「逸脱内容 / 対象の節(§) / 発生スライス」、未実装範囲は「未実装範囲 / 対象の節(§)」を持つ（1 表にまとめる場合は逸脱の列に揃える）。行があること自体が「残っている」ことを表すので、「解消スライス」「状態」の列は置かない。spec 冒頭の設計ステータス段落がこの役割を担う。
- **経緯** = 各実装スライス小節。そのスライスを実装した時点の記録として凍結する。

**状態（どの逸脱・未実装範囲が今残っているか）の正本はこの逸脱一覧だけである。** 表に行があることが「残っている」ことを表す。スライス小節は状態を再掲しない（上記「状態の正本は粒度ごとに 1 箇所だけ」と同じ原則）。逸脱一覧は「今の実装がどう振る舞うか」を書くので、記述だけで判断できない項目はコードやテストで事実を確かめてから書く。

> **移行中:** [`design.md`](design.md) は逸脱一覧をまだ持たない（[`semantic-decisions.md`](semantic-decisions.md) は loop:drift #302 の D-20 で、[`threat-model.md`](threat-model.md) は loop:drift #318 の D-24 で、[`verification-release-operations.md`](verification-release-operations.md) は同じ issue の D-33 で、[`language-spec.md`](language-spec.md) は loop:drift #382 の D-82 で逸脱一覧を作ったが、どれも照合した節の分だけを持つ。semantic-decisions の本文の節ごとの「ステータス」注記は loop:drift #395 の D-86・D-87 で消した）。各 spec の次の done 実装 PR か、[開発ループ手順書](loop-runbook.md)「整合点検」の輪番で事実を確かめたものから寄せる（逸脱一覧は事実を確かめてから書くため、まとめて一度には作らない。loop:drift #263 の D-2 で kamonabe が選択）。

## スライス小節は凍結された時点の記録

実装スライス小節は、そのスライスを実装した時点の記録であり、**後から書き換えない**。後続スライスが前のスライス小節の状態注記を遡って直す運用はやめる（この運用があると、直し忘れで古い記述が残り、状態が複数箇所に散る）。

- A-1 小節の「redaction 本体が未実装」といった記述は誤りではなく、A-1 時点では正しかった時点の記録である。それが時点の記録だと読み手（AI・人間）に伝わるよう、spec の実装slice章の冒頭に一度だけ「各スライス小節は実装時点の記録。現在の逸脱・未実装範囲は逸脱一覧を見る」と書き、[`CLAUDE.md`](../CLAUDE.md) にも同じ読み方を一文で置く。
- 現在の状態は spec 本文でもスライス小節でもなく、**逸脱一覧だけ**が持つ。解消した逸脱・未実装範囲は逸脱一覧から行を削除する（スライス小節の記述は直さない）。

## 用語

| 用語 | 意味 | 例 |
|---|---|---|
| Phase | 目標アーキテクチャへの移行段階（0〜7） | Phase 6 実行時監査 |
| 項目 | ロードマップ「ステータス一覧」の 1 行 | REV-015、AUD-020、Phase 6 残 |
| spec の slice | 各 spec の「実装slice」章にある粗い段階 | determinism Slice 5、E9、C12 |
| **実装スライス** | 1 実装 PR で完了させる単位。spec の slice を実装可能な大きさに切ったもの | A-1、B-2、R-1a、F-1 |

以下、単に「スライス」と書いた場合は実装スライスを指す。

## 情報種別 → owning document

| 情報種別 | owning document | ロードマップに書くか |
|---|---|---|
| プロジェクトの価値基準・非目標・設計原則 | [マニフェスト](manifesto.md) | ✕（link のみ） |
| 言語構文・組み込み関数・言語挙動の規範 | [言語仕様](language-spec.md) | ✕ |
| 全体アーキテクチャ・モジュール構成・設計トレードオフ | [設計](design.md) | ✕ |
| 埋め込み API（Engine 系・terminal outcome・exit code） | [組み込みAPI仕様](embedding-api.md) | ✕ |
| 実行予算・協調実行・transaction・scheduler | [実行予算・協調実行仕様](execution-control.md) | ✕ |
| capability モデル・adapter・filesystem・host function | [Capability Model仕様](capability-model.md) | ✕ |
| 決定性・監査・StableError・record/replay | [決定性・実行時監査仕様](determinism-and-audit.md) | ✕ |
| 脅威モデル・security boundary・TOCTOU | [脅威モデル](threat-model.md) | ✕ |
| 次期言語挙動・採用/却下理由・class/HTTP/i18n 等の設計判断 | [次期意味論・実装決定](semantic-decisions.md) | ✕ |
| 検証・リリース・MSRV・運用 gate | [検証・リリース・運用設計](verification-release-operations.md) | ✕ |
| 実装スライスの設計（実装範囲・逸脱・受入基準の記録） | 該当する spec の「実装slice」章の小節（時点の記録として凍結） | ✕ |
| spec の現在の実装状態（目標仕様に対する逸脱・未実装範囲） | 該当する spec の **逸脱一覧**（冒頭の設計ステータス段落、表形式、spec ごとに 1 つ） | ✕ |
| **実装スライスの一覧・状態・依存・着手順** | **[`slices.toml`](slices.toml)** | ✕（link のみ） |
| Phase の完了 gate の受入 ID の一覧と、各 ID を満たすテスト（Phase ごとの残りの数は `tests/phase_gates_contract.rs` が出す） | `docs/phase-gates.toml`（形と検査は[検証・リリース・運用設計](verification-release-operations.md) §19。作るのは phase-gates-a〜c） | ✕（「完了 gate」列から参照のみ） |
| 開発ループの守り（信頼する入力・凍結・マニフェストの 3 段の守り・マージの条件・上限・人間の入口）。凍結 | [開発ループの守り](loop-guard.md) | ✕ |
| 定時実行の開発ループの実行手順 | [開発ループ手順書](loop-runbook.md) | ✕ |
| 開発ループの各モード・各役の手順（規則は loop-guard と手順書が正本） | `.claude/skills/<名前>/`（進行は [loop-advance](../.claude/skills/loop-advance/SKILL.md)、朝の点検は [loop-morning](../.claude/skills/loop-morning/SKILL.md)。審査役の [manifesto-gate](../.claude/skills/manifesto-gate/SKILL.md) は凍結） | ✕ |
| 詳細レビュー報告書（原本） | [`semantic-review/Tsumugi-detailed-review-20260907.md`](../semantic-review/Tsumugi-detailed-review-20260907.md) | ✕（link のみ） |
| 歴史的測定値・ベンチマーク・検証スナップショット | [`docs/history/`](history/) | ✕ |
| **今後の予定: どの update-image（マイルストーン）が存在し、どこまで終わり、何が残るか（項目の状態のみ）** | **[ロードマップ](roadmap.md)** | ◯（唯一の役割） |

## ロードマップと spec の責務分離

ロードマップは「今後の予定」、つまり「今どのフェーズにいて、この先に何が残るか」と「各項目の状態」だけを管理する。次に何をやるか（スライスの一覧・状態・着手順）は [`slices.toml`](slices.toml)、日々の進捗（何がいつ終わったか）は git log と spec の実装スライス小節が持つ。ロードマップは日報ではないので、スライスが進むたびには書き換えない。具体的には次を持つ。

- 現在地（今のフェーズ）を数行で。次の作業は [`slices.toml`](slices.toml) を指す 1 行だけにし、スライス名・直近完了・完了の履歴は書かない。
- マイルストーン（Phase 0〜7）の目的・設計正本 link・状態・完了 gate。
- 項目の状態の唯一の正本である「ステータス一覧」表（ID・一行概要・状態・owning spec）。項目の状態は配下スライスの状態から判断する。
- 今後の予定（フェーズ単位の優先順）。スライス単位の着手順は [`slices.toml`](slices.toml) の `order` を正とし、ロードマップは link だけを持つ。

ロードマップは次を持たない。

- 次に何をやるか・スライスの状態（[`slices.toml`](slices.toml) の役割）。
- 日々の進捗・完了の履歴（git log と spec の実装スライス小節の役割）。

次は spec doc の役割である。

- 機能の実装詳細（型名・PR 単位の変更内容・コミット単位の説明）。
- 設計判断の根拠（採用理由・却下した案・トレードオフ）。
- 受入基準の本文（gate の名前は参照してよいが、条件の全文は spec に置く）。

新しく仕様を書くときは、まず上表で owning document を特定し、そのドキュメントの既存の節構成・prose スタイルに合わせて追記する。ロードマップ側は「状態」と「spec への link」だけを更新する。

## 実装スライスの運用

ここでいう **ループ** とは、エージェントが「`ready` のスライスを 1 つ選ぶ → spec を読んで実装する → 実装 PR を出す → マージを待つ」を繰り返す開発の進め方を指す。定時実行でも対話でも、規則は本節に従う。定時実行の守り（マージの条件など）は [開発ループの守り](loop-guard.md)、役・モード・判断の扱いは [開発ループ手順書](loop-runbook.md) に置く。

### 書き手と承認

- [`slices.toml`](slices.toml) を書き換えるのはエージェント（Claude Code）だけである。人間は直接編集しない。
- 書き換えは必ず PR の中で行い、main へ直接 push しない。
- **その PR がマージされた時点で状態が確定する（マージ = 承認）。** 人間はファイルを編集しない。承認として扱うのは次のいずれかだけである。
  - リポジトリ所有者（kamonabe）によるマージ
  - ループの PR が [開発ループの守り](loop-guard.md) §6「マージの条件」（CI 成功・別エージェントのレビューで指摘なし・審査役の `manifesto-gate` で適合・kamonabe が止めていない等）をすべて満たしたときに、エージェントが行うマージ。人間の承認は待たない
- 凍結ファイル（[マニフェスト](manifesto.md)・[開発ループの守り](loop-guard.md)・`CLAUDE.md`・`.github/` 配下など。正本は [`.github/frozen-paths.txt`](../.github/frozen-paths.txt)）を変える PR は、[開発ループの守り](loop-guard.md) §3.1 の条件が要る。
- ループが同時に開いておける PR は、`loop:design` 1 本・`loop:impl` 1 本までとする（`loop:revert` は数えない）。

| 遷移 | 行う PR | PR に含めるもの |
|---|---|---|
| （新規追加）→ todo | 設計 PR または状態整理 PR | `slices.toml` へのエントリ追加 |
| （新規追加）→ ready（issue から、[開発ループ手順書](loop-runbook.md)「issue の仕分け」） | 設計 PR | `slices.toml` へのエントリ追加と、todo → ready と同じもの。ready の条件を満たさなければ todo で追加する |
| todo → ready | 設計 PR | spec の実装スライス小節の追加・更新、`status` の変更、`spec`・`acceptance`・`design_pr` の記入 |
| ready → done | 実装 PR | 実装・テスト、spec の逸脱一覧の更新（新しい逸脱・未実装範囲の追加、解消した行の削除）、`status` の変更、`impl_pr` の記入、ロードマップの「ステータス一覧」の該当行の更新（項目の状態が変わる場合）、そのスライスの id が `docs/phase-gates.toml` の `open` にあれば外し、満たすテストを `tests` に足すこと（[検証・リリース運用](verification-release-operations.md) §19.2 の「満たした」と §19.3 の 3） |
| （新規追加）→ done（fix スライスの設計 PR 自身の CI が、直す対象のテストで赤になるとき。[開発ループ手順書](loop-runbook.md) §6.1 の 6） | 実装 PR（設計 PR のブランチから切り、設計 PR は閉じる） | `slices.toml` へのエントリ追加と、todo → ready と ready → done の両方に含めるもの。`design_pr`・`impl_pr` とも実装 PR の番号にする。レビュー役は ready の条件と done の条件の両方を見る。対象は直す対象のテストで設計 PR 自身の CI が赤になる fix スライスに限り、ふつうのスライスには使わない（PR #664 の判断 Q2=A） |
| ready → todo（差し戻しの確定） | 設計 PR | spec の修正、`issues` への追記、needs-design issue のクローズ |
| → blocked | 状態整理 PR | `blocked_reason`・`blocked_at`・`sleep_round` の記入（[開発ループの守り](loop-guard.md) §4.5） |
| blocked → todo / ready（目覚め・kamonabe の issue） | 設計 PR | `blocked_reason` の削除、`woken_at` の記入（`blocked_at`・`sleep_round` は残す）、ready なら todo → ready と同じもの |

### 実効状態

main 上の `status` には承認済みの状態だけを書く。設計中・レビュー待ち・差し戻し中といった一時的な状態はファイルに書かず、GitHub 上の PR と issue から導出する。

| main 上の status | GitHub 上の状況 | 実効状態 |
|---|---|---|
| todo | なし | 未設計 |
| todo | オープンな設計 PR あり | 設計レビュー待ち |
| ready | なし | **着手可能** |
| ready | オープンな実装 PR あり | 実装レビュー待ち |
| ready | オープンな `needs-design` issue あり | 差し戻し中（着手しない） |
| done | — | 完了 |
| blocked | — | 着手不可（寝かせ中。期限が来たらループが再挑戦する） |

PR・issue とスライスは次の命名で紐付ける。

- ブランチ: `docs/<スライスID>`（設計 PR）、`feat/<スライスID>` または `fix/<スライスID>`（実装 PR）。prefix はワークスペース共通の Git 運用ルールに合わせる
- ラベル: `loop:design`、`loop:impl`、`loop:revert`（事後点検による取り消し）、`needs-design`、`loop:drift`（文書と実装のずれの記録。[開発ループ手順書](loop-runbook.md)「整合点検」）、`loop:plan`（週次計画と月次の振り返り。[開発ループ手順書](loop-runbook.md)「週次計画」）。kamonabe だけが付けるラベル: `frozen-ok`・`manifesto-change`・`loop:halt`（[開発ループの守り](loop-guard.md) §3.2・§8）
- issue タイトル: `[needs-design] <スライスID>: <止まった理由の要約>`

### ready の条件（Definition of Ready）

設計 PR で `ready` にしてよいのは、次をすべて満たすときだけである。

1. `spec.section` が `spec.doc` に見出しとして存在し、その小節に実装範囲・範囲外（逸脱）・受入基準 ID が書かれている。
2. `acceptance` が空でない。
3. `depends_on` のスライスがすべて `done` である。
4. 小節に「想定の変更規模」が書かれており、[開発ループ手順書](loop-runbook.md)「1 回分の上限」のスライスの大きさの目安に収まっている。収まらない場合は sub-slice に分けて設計する。
5. 小節に「触る trust boundary と脅威」が書かれている。[脅威モデル](threat-model.md) §6 の B1〜B6 と §10 の TM-ID を挙げ、その脅威に対する受入基準（または §11 の既存の受入試験）を示す。触れないなら「該当なし」と理由を 1 行書く。既存の受入基準・受入試験を指すだけでよく、このために受入基準を増やすことは求めない（受入基準の数の上限は[開発ループ手順書](loop-runbook.md)「スライスの大きさ」のまま）。この項目は issue #541 で足したもので、それより前に `ready`・`done` になったスライスの小節には遡って求めない（「スライス小節は凍結された時点の記録」）。

本ガイド導入前に完了したスライス（`done`）は、受入基準 ID が未採番（`acceptance = []`）でも、設計 PR を経ずに完了したため `design_pr` が無くても登録してよい（`design_pr` は後から作れないため、`slices.toml` には書かない。loop:drift #263 の D-5 で kamonabe が選択）。

### done の条件（Definition of Done）

実装 PR で `ready` → `done` にするとき、次をすべて満たす。

1. 実装とテストが揃い、受入基準を満たす。
2. **done にする実装 PR で、その spec の逸脱一覧に新しい逸脱・未実装範囲を追加し、解消した行を削除する**（「逸脱一覧の持ち方」）。状態の正本は逸脱一覧なので、ここを更新しないと現状が古いままになる。
3. 過去のスライス小節は書き換えない（「スライス小節は凍結された時点の記録」）。現在の状態は逸脱一覧の側だけで更新する。
4. `slices.toml` の `status` を `done` にし、`impl_pr` を記入する。

### 実装中に止まる場合

実装中に spec に書かれていない判断が必要になり、その判断が実装範囲・公開 API・データ構造・言語挙動に影響する場合は、推測で埋めずに実装を止める。止めたときは `needs-design` issue を立て、どこで止まったか・考えられる選択肢・推奨案を書く。ループでは、選択肢を出した役とは別の判断役が選び、選んだ内容と理由を spec に記録する（[開発ループの守り](loop-guard.md) §5.2、[開発ループ手順書](loop-runbook.md)「判断の扱い」）。人間の返信は待たない。マニフェストに反しない選択肢が無い場合は、そのスライスを `blocked` にする（同 §4.3）。`blocked` は人の答えを待つ状態ではなく、ループが寝かせてから再挑戦する（同 §4.5）。設計中に同じ種類の判断が必要になった場合も同様に扱う（このときは issue ではなく設計 PR に書く）。

止めるほどではない小さな判断は実装 PR 本文の「仕様外で判断した点」に必ず列挙する（[PR テンプレート](../.github/pull_request_template.md)）。レビューでその判断が誤りと分かった場合は、レビューコメントに `[判断NG]` を付ける。
