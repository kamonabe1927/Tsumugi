# Tsumugi — 脅威モデル

最終更新: 2026-12-18
設計ステータス: **実装仕様確定・実装進行中**

本文書の §1〜§13 は **到達目標の確定仕様**であり、現在の実装状態ではない。現在の実装が目標からどう逸脱しているかは、下の
**逸脱一覧** が唯一の正本である（[ドキュメント運用ガイド](documentation-guide.md)「逸脱一覧の持ち方」）。表は現在の逸脱と
未実装範囲だけを持ち、解消した行は削除する。実装スライスの進捗の正本は [`slices.toml`](slices.toml)。

逸脱一覧は loop:drift #318 の D-24 で新設した。冒頭の状態を「実装仕様確定・未実装」のままにせず、逸脱一覧を作ること（Q1=A）は
判断役が選択（issue #318）した。理由: spec の実装状態は各 spec の逸脱一覧だけが持ち、移行中の spec も輪番で事実を確かめたものから
寄せる（ドキュメント運用ガイド「逸脱一覧の持ち方」）。状態の行を消すだけの案（B）は、未実装範囲の正本が無くなるので選ばなかった。
載せたのは 2026-11-02 の整合点検の輪番（§3・§7.1・§7.2・TM-002・TM-004・TM-016・TM-AT-01/04/15/16 を実装と release ビルドの
tree・`--vm` で照合）と、その点検で見つかったずれのうち D-27・D-29 を確かめた分だけである。照合していない節
（TM-003・TM-010〜014・TM-017・TM-020〜023、Phase 3/6/7 の受入試験、§9・§12・§13）の逸脱は、まだ表へ移していない。

TM-024・TM-AT-24 の行は loop:drift #318 の D-26 で足した。TM-024・TM-AT-24 の目標は変えず（REPL と scheduler の handle 経路の
import も対象に含め、範囲を file/stdin に絞らない）、この 2 経路の import が resolver gate を通らない件を残余リスクとして本文に
固定せず、未解消の逸脱として表に載せることは kamonabe が選択した（issue #318 のコメント、2026-11-03）。理由: 目標の範囲を
file/stdin に絞る案（判断役の Q1=A）は、それを反映した PR #319 の審査で原則 2（明示的 capability ＞ ambient authority）の疑いと
なった。目標を保ったまま逸脱として記録すれば、その疑いを避け、目標と逸脱一覧の食い違いもなくなる。REPL の import を塞ぐか
どうか（[Capability Model仕様](capability-model.md) §10 の issue #291 Q1=A「REPL は範囲外」の見直しを含む）は、別の
`needs-design` issue で決める。これは issue #327 で決まった（REPL と scheduler の handle 経路も link 時の resolver gate に揃える。Q1=A・Q2=A・Q3=A、
判断役が選択。決定記録は [Capability Model仕様](capability-model.md) §10、実装は同書 §18 の fix-repl-import-gate〔issue #366 で tree・VM の 2 本 fix-repl-import-gate-tree / -vm を 1 本にまとめた〕と fix-handle-import-from-link）。

## 逸脱一覧（目標仕様に対する現在の逸脱）

| 逸脱内容 | 対象の節(§) | 発生スライス |
|---|---|---|
| fuel の charge point が §4.1 の課金表（statement / expression / operation 単位）に揃いきっていない。主要な charge point、collection element の走査・copy・生成の per-element、UTF-8 payload（`ceil(bytes / 64)`）のうち新しい String body の copy・Str の引数を走査する builtin と Str の index 式・stdio と filesystem builtin の payload・source（root・import）の UTF-8 payload・AST node（`Engine::link` と run の `Link` フェーズ。fuel-bulk-charge-c）・Dict の key の copy と検索・`env` の key・`input`・`args()`・Str の index 式の結果の copy（fuel-bulk-charge-b2）・値どうしの比較・等価判定の中の Str・Dict の key・error 値の文字列の走査と `list_dir` の整列の価格（fuel-bulk-charge-b3）・登録 host function の引数・結果の走査（1 / node）と request / response の payload と `HostCost` の fuel（fix-host-function-call-charge）は課金するが、それ以外で UTF-8 を走査・copy する操作（`catch` で束縛する error 値の copy・関数値の複製ごとの copy など。網羅ではない）、serialize の per-element（監査の値・`join` の要素の描画）は課金しない。TM-005 の「fuel hookを全評価・callback経路へ置く」と TM-AT-05 の「全loop/function/callback/collection builtin/host callでfuel N-1/Nは完了、N+1は`BudgetExceeded`」は、この残りの範囲では成り立たない。source・AST node の fuel は仕事のあとに払う場合がある（run の `Link` フェーズの root と全 module の parse は課金より前、`Engine::link` の module の AST node は parse のあと）ので、「parse が fuel で止まる」とは読まない。`Engine::compile` の lex・parse は、lex の前の source の長さ・fuel の上限で仕事を抑えるが、途中では止まらない（compile-parse-budget）。詳細は [実行予算・協調実行仕様](execution-control.md) の未実装範囲の §4.1 課金表の行にある | §10 TM-005、§11 TM-AT-05 | —（未実装範囲。execution-control では compile-parse-budget・fix-str-result-heap-track・fix-value-owned-string-clone ほかで扱う） |
| closure の capture の連鎖（`f = fn() g() end` で前の関数値を capture し続ける）の破棄が host stack を枯渇させる。関数値の深度は 0 と数えるので、値のネスト深度上限では防げず、20 万段の連鎖の破棄で tree・`--vm` とも abort する（exit 134）。TM-007 の「深い値で stack を枯渇させる」攻撃に対して、構造化 error にならない。詳細は [実行予算・協調実行仕様](execution-control.md) の未実装範囲の closure の capture の連鎖の行にある | §10 TM-007、§11 TM-AT-07 | —（未実装範囲。fix スライス fix-closure-capture-chain-stack で直す） |
| ツリーウォーク版で、user 関数の再帰が call depth の上限 128 に届く前に host の stack を使い切り、構造化 error にならずにプロセスごと abort する入力がある（変わるシードの頑健性テストで見つかった。abort するのは同期経路〔`Evaluator::run` 系、`can_yield = false`〕で、`Engine::run`・CLI のような poll の入口と `--vm` 版は同じ入力で構造化 error を返す）。TM-007 の「深い call で stack を枯渇させる」攻撃に対して、TM-AT-07 の「call depth の境界が host abort ではなく構造化 error になる」が成り立たない入力が残る。詳細は [言語仕様](language-spec.md) の逸脱一覧のツリーウォーク版の user 関数の再帰の行にある | §10 TM-007、§11 TM-AT-07 | —（発生スライスは未特定。直すスライスは fix-tree-sync-recursion-stack-abort（週次計画 #753 P-1、todo）） |
| import source の byte 予算は link と run の両方で課金・判定するが、module source は上限を見ずに全部読んでから課金し、N+1 byte を溜める前に止めない（`src/embedding.rs` の `read_module_source`）。そのため TM-019 の残余リスクの範囲（budget 上限までの source 読込み）を超えて読み、TM-AT-19 は「N+1 byte を溜める前の停止」の分が成り立たない（byte と module 数の上限の N で Ok・N+1 で `BudgetExceeded` は成り立つ）。詳細は [Capability Model仕様](capability-model.md) の逸脱一覧の有限の byte 上限 N の行にある | §10 TM-019、§11 TM-AT-19 | C11 |

照合済みの節に残っている逸脱は上の表の行だけである（照合していない節に逸脱が無いことを意味しない）。

TM-005・TM-007・TM-019 の 3 行は loop:drift #395 の D-93・D-94・D-95 で足した。2026-11-14 の整合点検の輪番で、TM-005（fuel の charge point）・TM-007（closure の capture の連鎖）・TM-019（import source の byte 上限）を、他の spec の逸脱一覧の行と実装（`src/embedding.rs` の `read_module_source` など）に照らして照合した分である。照合済みの節は、上の 2026-11-02 の輪番の範囲にこの 3 つを加えたものである。3 行とも、内容を再掲せず他の spec の行を参照する形で持つ（当時あった TM-024 の行と同じ持ち方。TM-024 の行は fix-repl-import-gate・fix-handle-import-from-link の done で消えた）。

debug build の `--vm` の callback を通る再帰の行（TM-007）は、loop:drift #475 の D-142 で足した。TM-007 は照合済みの節で、上の「照合済みの節に残っている逸脱は上の表の行だけ」を事実に合わせるため、D-95 と同じく [言語仕様](language-spec.md) の行を参照する形で載せた。この行は loop:drift #610 の D-162 で削除した。audit-vm-slice-fuel-b1（PR #597）で VM の callback が Rust の再帰でなく明示の `callback_states` で回るようになり、debug build の `--vm` でも tree と同じ構造化 error（exit 1）になったためである。行を消し、`tests/integration.rs` の `user_call_depth_limit_applies_to_all_call_forms` に行と同じ形の case を足して裏付ける案（Q1=A）は判断役が選択した（issue #610）。理由と採らなかった案は [言語仕様](language-spec.md) の逸脱一覧の下の決定記録にある。TM-AT-07 の open（[`phase-gates.toml`](phase-gates.toml)）からも fix-vm-callback-recursion-stack を外し、fix-closure-capture-chain-stack だけを残した。

ツリーウォーク版の user 関数の再帰が深度上限の手前で abort する行（TM-007）は、loop:drift #720 の D-184 で足した。D-142 と同じく、照合済みの節の TM-007 について「照合済みの節に残っている逸脱は上の表の行だけ」を事実に合わせるため、[言語仕様](language-spec.md) の行を参照する形で載せた。`すり抜け` の印が無いので、開発ループ手順書 §12.3 のとおり、このときは直す fix スライスを足さなかった。その後、週次計画 #753 の P-1 から fix-tree-sync-recursion-stack-abort を切った（PR #754。下の D-184 の決定記録）。

- **D-93（TM-005）:** 本文の Residual risk にあった「fuel の charge point が §4.1 課金表に揃うまでの差は…逸脱一覧にある」という時点つきの注記を消し、この表に行を足す案（Q1=A）は判断役が選択（issue #395）した。理由: 時点つきの状態は目標の章に置けず（ドキュメント運用ガイド「逸脱一覧の持ち方」）、TM-AT-05 は本書自身の目標なので、その未達は本書の逸脱一覧が正本である。注記だけ消す案（B）は、未達が本書のどこにも残らず、上の「照合済みの節に残っている逸脱は上の表の行だけ」という一文が事実と合わなくなるので採らなかった。
- **D-94（TM-007）:** closure の capture の連鎖の破棄による stack 枯渇を、本文の Residual risk（受け入れるリスク）から外し、直す予定の逸脱としてこの表に載せる案（Q1=A）は判断役が選択（issue #395）した。理由: execution-control は同じ事項を未実装範囲に載せ、fix スライス（fix-closure-capture-chain-stack）があるので、受け入れるリスクではない。script 起因の host の abort を目標の章の残余リスクに固定すると、[マニフェスト](manifesto.md) 原則 1・原則 6 に対して目標を弱める読み方が残る。目標の章にスライス名を置かない点もドキュメント運用ガイドに揃う。スライス名だけ消して残余リスクに残す案（B）は、spec どうしの位置づけの食い違いが残るので採らなかった。OS stack overflow 一般と「別 process が最終防御」の残余リスクは本文に残す。
- **D-95（TM-019）:** import source の byte 上限の未実装を、capability-model の行を参照する形でこの表に載せ、照合範囲に TM-019 を入れる案（Q1=A）は判断役が選択（issue #395）した。理由: TM-AT-19 は本書自身の目標で、予算（原則 3）の未達が脅威モデルから見え、未解決事項の記録が保たれる（原則 9）。他の spec の逸脱一覧にある事項は載せないと決める案（B）は、kamonabe が選んだ TM-024 の行（issue #318、2026-11-03）も外すことになるので採らなかった。
- **D-158（TM-019）:** TM-019 の行を消さずに残し、「byte 予算は link と run の両方で課金・判定するが、module source は全部読んでから課金し、N+1 byte を溜める前に止めない（`read_module_source`）。そのため TM-019 の残余リスクの範囲（上限までの読込み）を超えて読む」に書き直して、TM-AT-19 の未達を「溜める前の停止」に限る案（Q1=A）は判断役が選択（issue #590）した。理由: link の byte 上限は fix-link-request-budget-charge（`lrb_at_01_each_limit_boundary`）、run は `charge_link_graph` で判定が成り立つ一方、§10 TM-019 の残余リスクは「budget 上限までの source 読込み」で、上限を超えて読む今の実装は本書自身の目標に対する逸脱である。逸脱が残るかぎり本書の逸脱一覧に行があることが「残っている」ことを表し（ドキュメント運用ガイド「逸脱一覧の持ち方」）、未解決事項の記録（[マニフェスト](manifesto.md) 原則 9）と予算の抜け（原則 1・3）が脅威モデルから見える。詳細を capability-model の行へ参照で渡すのは TM-005・TM-007 の行と同じ持ち方である。行を消して capability-model の逸脱一覧だけに任せる案（B）は、TM-019 の残余リスクを超える読込みが本書から見えなくなり「行が無い＝残っていない」と読まれる（原則 9 に反しうる）ので採らなかった。「状態の正本は粒度ごとに 1 箇所」は spec ごとの逸脱一覧を指し、本書の目標に対する逸脱を他の spec の一覧だけに任せる根拠にならない。
- **D-184（TM-007・TM-AT-07）:** TM-AT-07 の行（[`phase-gates.toml`](phase-gates.toml)）は `open` を変えず、`note` に「D-184 の abort が言語仕様・本書の逸脱一覧に残り、直すスライスが無いので `open` に置けない。`open` が空になっても D-184 の行が逸脱一覧に残るあいだは TM-AT-07 は未達」と書き足す案（Q1=A）は判断役が選択（PR #722）した。理由: gate を読む人に未達が見え、`#[ignore]` の再現テストと逸脱一覧の行で裏付けが残る（[マニフェスト](manifesto.md) 原則 9、優先順位の「再現可能な検証 ＞ 根拠のない安全性の主張」）。手順書 §12.3 の流入の弁（`すり抜け` の印の無い D-N から fix スライスを作らない）と、検証・リリース運用仕様 §19.2・§19.3（`open` は `slices.toml` の done でないスライスの id だけ、`note` は任意の文字列）にも合う。ただし `note` は数に効かないので、fix-closure-capture-chain-stack が done になって `open` から外れると、機械の数では TM-AT-07 が「満たした」に入る。A が守るのは読む人に隠さないことまでで、数そのものは直らない。スライスにするかどうかは週次計画（手順書 §9）の P の項目に残る。D-184 を直す fix スライスを足して `open` に入れる案（B）は、原則 1・6 の方向に最も沿い数も正しくなるが、印の無い D-N からスライスを作る §12.3 の例外を 1 件の判断で開くことになるので採らなかった（決定時点では原因が未特定で、CLI では構造化 error になる入力。印を付けるかは朝の点検、スライスにするかは週次計画の役目）。`phase-gates.toml` を変えない案（C）は、closure の連鎖のスライスが done になった時点で未達が gate の数からも `note` からも見えなくなり、原則 9 に反しうるので採らなかった。 その後、週次計画 #753 の P-1 から手順書 §10 の分割で D-184 を直す fix-tree-sync-recursion-stack-abort（todo）を切り、TM-AT-07 の `open` に置いて `note` のただし書きを書き換えた（判断役が選択（PR #754）、Q1=A）。理由: B を採らなかった理由（印の無い D-N からスライスを作る §12.3 の例外）は、計画の経路でスライスができた今は当たらず、closure の連鎖のスライスが先に done になっても機械の数で TM-AT-07 が満たしたに入らない（原則 9）。

## 1. 目的と適用範囲

本文書は、Tsumugiをサーバーアプリケーションまたは業務システムへ組み込むときの保証境界、攻撃主体、資産、責任分界、残余リスクを固定するPhase 0の規範文書である。[Tsumugi Manifesto](manifesto.md)の原則を脅威へ展開し、[組み込みAPI仕様](embedding-api.md)と[capability model](capability-model.md)が満たすべきsecurity要件を定める。

対象はTsumugi library、公式CLI adapter、Tsumugi sourceとimport、hostが登録するcapabilityおよびhost functionである。HTTP、database、mail等のhost adapterと外部serviceは境界上の主体として扱うが、core実装には含めない。

本文書の「拒否」は、指定がない限りOS操作、host callback、外部service呼び出しより前に成立することを意味する。「実行」はroot sourceのcompile、import graphのlink、scriptのstartからterminal outcomeまでを指す。

## 2. 文書間の規範関係

- [次期意味論・実装決定](semantic-decisions.md): 次期言語挙動、CLI、canonical error、script catch可否の正本
- [実行予算・協調実行仕様](execution-control.md): Phase 3/4の公開API、状態機械、有限budget、AUD-024 transactionの正本
- [決定性・実行時監査仕様](determinism-and-audit.md): Phase 5/6のaudit schema、record/replay、redaction、fail-closedの正本
- 本文書: Phase 0の保証、非保証、責任分界、脅威と検証条件の正本
- [組み込みAPI仕様](embedding-api.md): Phase 1/2のEngine、compile/link、source identity、terminal channelの先行契約
- [Capability Model仕様](capability-model.md): Phase 2の外部効果認可、path-handle、adapter、deny-by-defaultの先行契約
- [言語仕様](language-spec.md): 次期revision統合前の現行観測意味論の正本
- [ロードマップ](roadmap.md): Phase と項目（REV/AUD など）の状態の正本。実装スライスの状態と着手順は [`slices.toml`](slices.toml)、各 spec の実装状態は各 spec の逸脱一覧が正本

新規6文書で矛盾した場合は上記の領域別正本を優先する。embedding/capabilityの先行bootstrapが後続最終契約と異なる場合は後続へ統合し、同じbuildへ旧型・旧状態・旧event・旧transactionを併存させない。security boundaryとhost/Tsumugi/OS責任は本文書を優先するが、catch可否やAPI名を本文書だけで上書きしない。ロードマップの完了表示は各正本の受入基準を緩和しない。

## 3. 用語

| 用語 | 定義 |
|---|---|
| host | Tsumugi libraryを呼び出し、source、入力、capability、予算、audit sinkを所有するアプリケーション |
| script | root sourceおよびlinkされたTsumugi moduleのコード |
| ambient access | 実行requestに明示されていないprocess環境、filesystem、clock、stdio、argv、network等へのアクセス |
| capability | hostが1実行へ明示的に付与する、偽造不能かつ実行中不変の外部操作権限 |
| host function | hostがregistryへ登録し、さらに実行単位でgrantした場合だけ呼べる同期callback |
| terminal outcome | `Completed`、`Exited`、`Denied`、`LinkError`、`RuntimeError`、`HostError`、`BudgetExceeded`、`DeadlineExceeded`、`Cancelled`、`AuditFailure`、`InternalFailure`、`RecordFailure`、`ReplayMismatch`のいずれか |
| security boundary | それ単独で信頼度の異なるコードを隔離できる境界 |
| safe point | evaluator/compilerがcancellation、fuel、deadlineを確認し、hostへ制御を返せる地点 |
| N | 設定された上限値。N-1、N、N+1は境界試験の消費量を表す |

## 4. Actor

| Actor | 信頼 | 能力と前提 |
|---|---|---|
| 信頼済みhost | trusted computing base | Engineを構成し、source、capability、adapter、予算、audit方針を渡す。誤設定・実装bugはあり得る |
| 誤作動script | 非信頼 | 善意だが、無限loop、巨大allocation、誤path、secret出力、過剰なhost callを起こし得る |
| 敵対的script | 非信頼 | parser/evaluator差、resource limit、symlink race、error/audit、host functionを利用して権限取得・情報窃取・可用性低下を狙う |
| 外部service | 部分信頼または非信頼 | host adapter経由で遅延、巨大応答、不正応答、secret要求、supply-chain由来の挙動を持ち得る |
| OS・container runtime | TCB | process、file descriptor、memory、CPU、thread、signal、filesystem namespaceを隔離する |
| Tsumugi実装・依存crate | TCBだが欠陥を想定 | parser、tree backend、VM、adapter interface、依存ライブラリ。panic、resource accounting漏れ、backend差を起こし得る |

hostが悪意を持つ場合、同一process内のscriptをhostから保護することは目標にしない。host functionまたはadapterが契約に違反した場合、Tsumugiは検出できる範囲だけを`HostError`または`InternalFailure`へ変換する。

## 5. Asset

1. **host可用性**: event loop、worker、他tenant、process継続、応答時間
2. **host完全性**: host memory、execution context、registry、他実行の状態、filesystem、外部service状態
3. **機密性**: environment、stdin、filesystem、host function引数・結果、認証情報、source、error、audit record
4. **実行の完全性**: source hash、language revision、import graph、backend、入力、capability、予算、評価順、終了理由
5. **監査完全性**: start、grant、allow/deny、host call、resource消費、terminal outcomeの対応関係
6. **供給網完全性**: Tsumugi crate、依存crate、binary、import source、host adapter、外部service client

## 6. Trust boundary

```text
非信頼script/source
        |
        | B1: lexer/parser/linker（不正入力・import graph）
        v
Tsumugi core ── B2: capability dispatcher ──> host adapter ── B4 ──> OS / 外部service
        |                    |
        | B3: host function registry/callback
        v                    v
 ExecutionContext       信頼済みhost code
        |
        | B5: audit sink（redaction済みeventのみ）
        v
   audit backend

Tsumugi process全体 ── B6: process/container/cgroup/OS boundary ──> 他process・host OS
```

- **B1**は入力検証境界であり、sourceを信頼済みに昇格させない。
- **B2**は認可境界である。capabilityがなければOS APIを呼ばない。
- **B3**はnative code境界である。host callbackはscriptより強い権限を持ち得る。
- **B4**はTsumugi外のI/O境界である。timeout、TLS、credential、response上限はadapter/host責任である。
- **B5**は情報流出境界である。audit sinkを信頼しても、不要な値をeventへ載せない。
- **B6**だけが敵対的scriptに対する強制的なCPU、memory、process、filesystemのsecurity boundaryになり得る。

Tsumugiのsandbox、path check、step limit、capability modelはdefense-in-depthであり、**Tsumugi単体はsecurity boundaryではない**。敵対的scriptは別process、非root、最小mount、cgroupまたは同等のCPU/memory制限、OS deadline、必要ならnetwork namespaceと組み合わせる。

## 7. 保証する性質

Phase 0〜2の受入完了時、次を保証する。

1. 新しい`Engine`は`CapabilitySet::empty()`でdeny-by-defaultである。safe CLI profileはprofile builderがstdout adapterだけを明示grantする既定構成であり、ambient stdio accessではない。filesystem、environment、clock、script stdin、process exit、module resolver、host functionはoptionなしでgrantしない。
2. capability denialは対象のOS操作、callback、resolver呼び出しより前に成立する。script操作中はsanitizedなcanonical `capability` / `sandbox` errorとしてcatchできるが権限は得られず、未捕捉なら`RuntimeError`になる。link/import等のhandler開始前はterminal `Denied`でcatchできない。
3. library実行経路はscript入力によって`std::process::exit`を呼ばない。catch可能なpanicをhost境界外へunwindさせない。
4. root source hash、language revision、link済みimport graph、backend、capability ID、terminal outcomeをhostが構造化して取得できる。
5. capabilityとregistryは実行開始時にfreezeされ、その実行中のgrant/revokeはできない。別実行・別contextへ暗黙に継承しない。
6. tree-walkを規範backendとし、VMはconformance完了までexperimentalとして明示される。
7. errorはsecret本文を記録しない。Phase 2でaudit用redaction metadataを固定し、Phase 6でeventを発行する場合も同じpolicyを適用する。

## 8. 保証しない性質

1. Tsumugiだけで敵対的codeを完全隔離すること
2. Rust processのOOM abort、stack overflow abort、`panic=abort`、OS kill、hardware faultからの同一process回復
3. host callbackが`abort`、`_exit`、undefined behavior、無制限blocking、権限外I/Oを行わないこと
4. OS・filesystemがsecure handle契約を提供しない環境で、path文字列検査だけによりTOCTOUを排除すること。この場合adapterは操作を拒否しなければならない
5. deadline到達時に、実行中のblocking OS callまたは外部service callをTsumugi coreがpreemptすること
6. global heap quota、全allocation accounting、engine全体の同時実行制御。これらはPhase 3/4で扱う
7. host、audit backend、dependency、import source、外部serviceそのものの正当性
8. rollback不能な外部副作用を含むexecution transaction

## 9. 責任分界

| 責任 | host | Tsumugi | OS / container |
|---|---|---|---|
| source・import元の選定 | 所有 | hash・link情報を記録 | file/network隔離 |
| capability grant | 最小権限で構成 | deny-by-default・事前判定 | 最終強制 |
| filesystem symlink/TOCTOU | secure adapterを選択 | portable handle契約を要求し、未対応adapterを拒否 | descriptor・namespace・mount隔離 |
| CPU | Phase 3のexecution budgetとOS hard limitを設定 | Phase 3でsafe pointのfuel/deadline/cancelを確認 | cgroup/rlimit/別processでhard limit |
| memory/OOM | process memory limit設定 | 既存collection上限、Phase 3のheap/input上限 | cgroup/rlimit/OOM isolation |
| stack | 適切なthread/別process | AST/call/import深度検査、panic変換 | stack limit・process隔離 |
| blocking I/O | timeout対応adapter | Phase 3でdeadline/cancel contextを有効化 | socket timeout・signal・process kill |
| secret | 必要最小限だけ注入 | snapshot・redaction・deny | process/mount/credential隔離 |
| audit | sink保護・retention | Phase 2でschema/redactionを固定し、Phase 6でevent/sequenceを発行 | log storage ACL |
| host function | 安全なcallback実装 | arity/grant/cost/redaction/panic捕捉 | native codeの最終隔離 |
| supply chain | lockfile、署名、review、更新 | revision/hash公開 | package/image verification |
| OS隔離 | 敵対的scriptは別process、非root、最小mount、cgroupまたは同等のCPU/memory制限、OS deadline、必要ならnetwork namespaceと組み合わせる（§6） | sandbox、path check、step limit、capability modelはdefense-in-depthであり、security boundaryではない（§6・§8の1） | 敵対的scriptに対する強制的なCPU、memory、process、filesystemのsecurity boundaryになり得る（§6のB6） |
| terminal outcome処理 | outcomeを必ず処理 | 全正常・制御失敗を構造化 | process deathは別channelで通知 |

## 10. 脅威一覧

`受入`列のIDは第11節の試験を指す。Phase 3以降を含む脅威は、Phase 0〜2では残余リスクを明記しinterfaceだけを固定する。

| ID | Attack / failure | Mitigation | Residual risk | Phase | 受入 |
|---|---|---|---|---|---|
| TM-001 | scriptがprocess env、cwd、argv、stdio、clockへambient accessする | `CapabilitySet::empty()`を既定とし、全外部builtinをdispatcher経由へ移す | legacy CLI profileは明示的に広い権限を持つ | 2 | TM-AT-01, CAP-AT-01 |
| TM-002 | `..`、absolute path、separator差、case alias、Windows ADS（`:`）でfilesystem rootを脱出する | normalized relative pathのみ受理し、root-bound handle adapter内で認可とopenを一体化。component内`:`はlexical拒否（`ColonInComponent`） | OS/filesystem固有alias。secure adapter未対応platform（非Unix・非Windows）は拒否。Windowsのjunction / mount pointはfail-closed拒否で安全策とする | 2 | TM-AT-02, CAP-AT-10 |
| TM-003 | check/use間のsymlink差替え、dangling final symlink、Windows junction/reparseで許可外へcreate/writeする | path文字列のcanonicalize→I/Oを廃止。directory/file handleに束縛し、symlink policyをadapterが原子的に強制。Windowsのreparse(junction/mount point)はsecure handleでroot拘束し、stdが確定できないreparse種別は拒否する | malicious filesystem、契約違反adapter。TOCTOU反復raceはAUD-020 / CAP-AT-11 stress（Phase 7） | 2/OS | TM-AT-03, CAP-AT-11 |
| TM-004 | canonicalize、metadata、import error差で許可外pathの存在をoracle化する | capability/grant/rootの拒否をresolver/OS操作前に同一のsanitized denialとして生成し、script操作ではcanonical error、link/control-planeでは`Denied`へ写像する。許可外pathをcanonicalizeしない | 許可済みroot内の存在情報は操作仕様上観測可能 | 2 | TM-AT-04 |
| TM-005 | loop、callback、host call連打でCPUを占有する | fuel hookを全評価・callback経路へ置き、host call costを事前課金 | host callback・adapter内部のCPU消費はfuelの外（事前課金するcostだけを数える）。hard CPU limitはOS責任 | 3/OS | TM-AT-05 |
| TM-006 | 巨大文字列、総collection、input/host resultでOOMまたはallocator abortを起こす | 入出力・host resultのbyte上限、将来の総heap budget、上限超過前の拒否 | Rust allocation failureは同一process回復不能の場合がある | 3/OS | TM-AT-06 |
| TM-007 | 深いAST/call/import/値またはnative callbackでstackを枯渇させる | 既存AST/call/import深度検査、List/Dictの値のネスト深度検査（上限256、値を作る時点で拒否）、tree実行thread要件、host callbackの再入禁止 | OS stack overflowはabortし得る。host functionの戻り値の値の深度は検査しない。別processが最終防御 | 0/1/OS | TM-AT-07 |
| TM-008 | `input()`、filesystem、resolver、host function、外部serviceが無期限blockする | Phase 3でcallbackへdeadline/cancellationを渡し、adapterに有限timeoutを要求する | 同期v1は実行中syscallをpreemptできない | 3/OS | TM-AT-08 |
| TM-009 | env、file、stdin、host resultのsecretをstdout、error、traceへ漏らす | 必要値だけsnapshot/grant、output別capability、errorにsecret値を含めない | scriptへ正当に渡したsecretの意図的出力は情報フロー制御対象外 | 2 | TM-AT-09 |
| TM-010 | audit eventへsource、path、引数、result、secret、PIIが漏れる | Phase 2でredaction metadataと既定`Omit`を固定し、Phase 6でsink前redactionする | hostがsafe messageへsecretを入れる誤設定 | 2/6 | TM-AT-10 |
| TM-011 | eventをdrop/reorderし、denyまたはhost callを監査から隠す | execution IDと単調sequence、start/terminal必須、sink failure policyを設定 | crash/abort直前のbuffered event消失 | 6 | TM-AT-11 |
| TM-012 | 改竄import、依存crate、host adapter、外部service updateで挙動が変わる | source/import hashとrevision固定、lockfile/署名/reviewはhost責任 | trusted dependencyの未知脆弱性 | 0/1/Host | TM-AT-12 |
| TM-013 | host functionが未grantでも呼ばれる、arity/costを迂回する、core builtinをshadowする | Phase 2でregistry/grant、単一catalog、name/arityを固定し、Phase 3でcostをcallback前課金 | callback内部の隠れたresource消費 | 2/3 | TM-AT-13, CAP-AT-20 |
| TM-014 | host functionがpanic、再入、`exit`、abort、長時間blockする | callbackを`catch_unwind`し`InternalFailure`、同一contextへの再入禁止、契約違反を文書化 | `panic=abort`、FFI UB、process exit/abortは捕捉不能 | 2/OS | TM-AT-14 |
| TM-015 | scriptの`exit()`、runtime bug、panicがhost processを終了する | `exit()`は`Exited` outcome。libraryからprocess exit禁止。catch可能panicを`InternalFailure`へ変換 | OOM/stack/panic=abortは非保証 | 1/2 | TM-AT-15 |
| TM-016 | scriptが`try/catch`でcontrol-plane failureを捕捉して無制限再開する、またはcatch可能なcapability/host errorから権限を得る | script操作中のcanonical capability/host errorはcatch可能だが対象adapter/OS/callbackを呼ばない。budget、deadline、cancel、valid `exit`、panic、audit/record/replay failureとlink/control-planeの`Denied` / `HostError`はcatch不可terminalにする | host functionがpolicy errorを通常値として返す誤実装 | 1/2/3/6 | TM-AT-16 |
| TM-017 | backend差を使い認可・評価順・error・副作用順を変える | treeを規範、VMはexperimental、全security testをbackend pairで実行し差があればVM拒否 | tree自身のbug | 1/5/7 | TM-AT-17 |
| TM-018 | stdout、file、host function resultを大量生成してmemory/disk/logを枯渇させる | capability単位byte予算、N超過は書込み前拒否、auditは値を省略 | filesystem自体のquota、partial OS write | 3/OS | TM-AT-18 |
| TM-019 | import graphを循環・大量・巨大化し、実行前にresourceを消費する | resolver capability、opaque module ID、既存depth制限、source/import byte・module数予算 | budget上限までのresolver呼出しとsource読込みのcostはhostが負う。resolver callbackの無期限blockはTM-008 | 2/3 | TM-AT-19 |
| TM-020 | context再利用で前実行のcapability、args、env、import、secretが次実行へ漏れる | contextは言語stateだけ保持。request/capability/inputはhandle所有でterminal時破棄。engine/revision一致検査 | scriptが前実行で明示的にglobalへ保存した通常Value | 1/2 | TM-AT-20 |
| TM-021 | 実行中にgrant/revokeされ、check後にauthorityが変わる | start時freeze。grant/revoke APIなし。取消はtokenで実行全体をcancelし、新しいsetで再実行 | adapter内部の外部ACL変更 | 2 | TM-AT-21 |
| TM-022 | builtin名一覧のdriftによりVMだけruntime fallbackし、認可を迂回する | core builtinとhost callableを単一catalogからparser/compiler/tree/VMへ導出 | generator自体のbug | 2/5 | TM-AT-22 |
| TM-023 | error messageのpath・存在・host内部情報からsecretを得る | public error codeとsafe messageを分離、causeはhost側診断のみ、Deniedは対象情報を含めない | timing side channelは完全には除去しない | 1/2 | TM-AT-23 |
| TM-024 | root sourceは制限外、importだけ制限内等、load経路差でpolicyを迂回する | root sourceはhostが明示供給、全importはlink時にresolver capabilityだけを使う。runtime import禁止 | hostがrootを不安全に読む責任 | 1/2 | TM-AT-24 |

## 11. Phase別受入試験

### Phase 0

- 本文書のactor、asset、trust boundary、保証/非保証、責任分界、全脅威IDがrelease documentationから参照できる。
- 各TM-IDにAttack、Mitigation、Residual risk、Phase、受入IDが1件以上あり、孤立IDがない。
- **TM-AT-07:** AST深度256/257、import深度128/129、call depth、値のネスト深度256/257（List・Dictのリテラル、`push`、index代入、`map`の結果。`tests/value_nesting_depth_limit.rs` の VND-AT-01・VND-AT-02）の各境界が、host abortではなく構造化errorになり、tree・VMで同じ境界になることを確認する。
- **TM-AT-12（host部分）:** dependency lock、review、OS隔離がTsumugi保証外のhost責任として明記される。

### Phase 1

- **TM-AT-12（engine部分）:** 同じroot bytes、revision、import bytesから同じsource/import graph hashを得て、1 byte変更でhashが変わる。
- **TM-AT-15:** library経路のruntime panicは`InternalFailure`となりhost processが継続する。Phase 2で`exit(0/255)`を`Exited`、範囲外を`RuntimeError`として追加検証する。
- **TM-AT-17:** security関連golden testをtree/VMで比較し、差が1件でもあるVMをstable backendとして公開しない。
- **TM-AT-20（context部分）:** 同じcontextで2実行し、前回requestのargsが次回へ現れず、scriptがglobalへ明示保存した通常Valueだけが残る。
- **TM-AT-23（error部分）:** public `HostError`と`ExecutionError`のDebug/Displayにfake secretが含まれない。
- **TM-AT-24:** compile後・start前に全importがresolver経由でlinkされ、execution中のresolver呼出しは0回。

### Phase 2

- **TM-AT-01:** empty capabilityでenv/clock/stdin/stdout/filesystem/exit/host functionを各1回試し、対象OS/callback呼出し0回のcanonical capability errorになり、未捕捉時は`RuntimeError`となる。importはhandler開始前なのでresolver呼出し0回のterminal `Denied`になる。
- **TM-AT-02:** absolute、`..`、mixed separator、mount prefix衝突を拒否する。
- **TM-AT-03:** deterministic fake adapterでsymlink途中/final/danglingとcreate/write/appendを検証し、root外変更0。secure resolution不能adapterは拒否する。反復race stressはPhase 7。
- **TM-AT-04:** 許可外の存在path/不存在pathでresolver/OS呼出し0回、同じdenial code/public message。
- **TM-AT-09:** secret snapshotを読める実行でも、grantされていないstdout/file/host functionへ流せず、public errorにsecret本文がない。
- **TM-AT-10（metadata部分）:** host functionの`Omit`、`TypeOnly`、`LengthOnly`で値本文を出さず、既定`Omit`。
- **TM-AT-13（grant/arity部分）:** registered-but-not-granted、unknown、arity不一致でcallback呼出し0。cost不足はPhase 3。
- **TM-AT-14:** unwind panicするhost functionでhost processが継続し`InternalFailure`。`panic=abort`は隔離process異常終了という非保証を確認する。
- **TM-AT-16（deny/host部分）:** `try/catch`内のscript操作中capability denialとsanitized host failureはcatch bodyへ入り、対象adapter/OS/callback呼出し0のまま継続できる。link/control-planeの`Denied` / `HostError`、valid `Exited`、panicはcatch bodyへ入らずterminalになる。
- **TM-AT-20（capability部分）:** 前回capability/env/inputが次実行へ現れない。
- **TM-AT-21:** start後に元builderを変更してもset不変で、revoke APIが存在しない。
- **TM-AT-22:** generated callable catalogとtree/VM/compilerの公開名・arity・metadata集合が完全一致。
- **TM-AT-23（denial部分）:** Deniedの存在path/不存在path表現にsecretまたはhost pathがない。

### Phase 3、6、7およびOS隔離

- **TM-AT-05（Phase 3）:** 全loop/function/callback/collection builtin/host callでfuel N-1/Nは完了、N+1は`BudgetExceeded`。超過後callback/副作用0。
- **TM-AT-06（Phase 3/OS）:** heap/source/input/host resultのN-1/N/N+1と、OS memory上限下の隔離process試験。
- **TM-AT-08（Phase 3/OS）:** deadline対応fake callbackは`DeadlineExceeded`。意図的blocking native callbackは同一processでpreempt不能、隔離process timeoutで停止。
- **TM-AT-10（Phase 6）:** sinkへ出た全redaction eventにfake secret本文0。
- **TM-AT-11（Phase 6）:** execution audit sequenceに欠番/重複なし、start/terminal各1、sink failure policyどおり。
- **TM-AT-13（Phase 3）:** host call cost N-1/N成功、N+1はcallback 0のBudgetExceeded。
- **TM-AT-16（Phase 3）:** budget/deadline/runtime cancelがscript catch bodyへ入らずterminal。
- **TM-AT-18（Phase 3/OS）:** stdout/file/host resultのN-1/N byte成功、N+1は追加I/O前拒否。
- **TM-AT-19（Phase 3）:** import source byte、module数、graph総量のN-1/N/N+1。
- **TM-AT-03 stress（Phase 7）:** symlink交換raceを隔離環境で反復しroot外変更0。

## 12. 既存監査項目との関係

- **Phase 0:** 本文書により、[ロードマップ](roadmap.md)のPhase 0にある対象actor、保証境界、host/Tsumugi/OS責任を固定する。実装とOS隔離guideの完了は別途必要である。
- **Phase 1:** terminal outcome、panic/exit、backend、source identityは[組み込みAPI仕様](embedding-api.md)で固定する。
- **Phase 2:** ambient access廃止とpath handle認可は[capability model](capability-model.md)で固定する。
- **AUD-020:** security boundaryではないこと、fail-open legacy、TOCTOU、dangling symlink、存在oracleをTM-002〜004および責任分界へ取り込んだ。現行`canonicalize`検査の文書化だけでは完了とせず、CAP-AT-10〜12合格を実装完了条件とする。
- **AUD-018:** `args()`はprocess argvを読まず、ExecutionRequestのsnapshotだけを読む。CLI引数転送と移行は組み込みAPI仕様のCLI mappingで固定する。
- **AUD-049:** host function追加で名前表を増やさず、単一callable catalogを要求する。TM-022とCAP-AT-20を完了条件とする。

## 13. 変更管理

脅威の削除、保証の緩和、script catch可否、security boundary、責任分界の変更はsecurity-relevant breaking changeである。変更時はthreat IDを再利用せず、新IDを追加し、影響するAPI/capability/受入試験と言語revisionを同一変更で更新する。

## 14. 実装slice

各スライス小節は実装時点の記録である。現在の逸脱・未実装範囲は冒頭の逸脱一覧を見る。

### TM-005・TM-019 の残余リスクの決定記録（loop:drift #318 の D-30）

TM-005・TM-019 の残余リスクから「Phase 2 時点」の文を消し、実装済みの source/import budget を前提にした今の残余リスクに書き直した
（Q1=A）。判断役が選択（issue #318）。理由: 本文は目標と残余リスクを書き、時点つきの状態を持たない（ドキュメント運用ガイド
「状態の正本は粒度ごとに 1 箇所だけ」）。過去の記述は git 履歴が持つ。「Phase 3 以降は実装済み」と注記して残す案（B）は、本文に
状態を書くことになるので選ばなかった。

### fix-depth-boundary-tests 実装スライス（AST 深度と import 深度の境界テストを足す）

loop:drift #318 の D-27 を直す。TM-AT-07 は AST 深度 256/257 と import 深度 128/129 の境界が構造化 error になることを求めるが、
境界そのものを固定するテストが無い（逸脱一覧の該当行）。call depth と値のネスト深度の境界テストは既にある
（`tests/integration.rs` の call depth の test、`tests/value_nesting_depth_limit.rs`）。D-28 の参照切れ（AUD-017）は本文の修正で
解消した。

- **実装範囲**: テストだけを足す。`src/` の本体は変えない。
  1. AST 深度: 入れ子の深さがちょうど `MAX_AST_DEPTH`（256）の source が compile でき、257 の source が構造化された compile error
     （`ネストが深すぎます (上限: 256)` 系の文言）になることを、式の入れ子と文（block）の入れ子のそれぞれで確かめる。
  2. import 深度: 深さがちょうど `MAX_IMPORT_DEPTH`（128）の import の chain が link でき、129 の chain が `DepthExceeded { limit: 128 }`
     の link error になることを確かめる。
  3. 1・2 を tree と VM の両方で走らせ、同じ境界で同じ種類の error になることを確かめる。
  4. 深さの数え方は既存の検査（`src/parser.rs`・`src/ast.rs`・`src/embedding.rs` の import 深度の検査）のとおりとする。テストで境界が
     TM-AT-07 の 256/257・128/129 とずれると分かったら、上限や数え方を推測で変えずに止まって報告する（spec に無い判断になるため）。
- **範囲外**: 上限値の変更、error の文言の変更、call depth と値のネスト深度のテスト（既にある）。
- **観測される変化**: なし（テストだけ）。
- **受入基準（fix-depth-boundary-tests）**:
  - **DBT-AT-01**（AST 深度）: 実装範囲 1 の 256 は成功、257 は構造化 compile error（panic・abort でない）。tree と `--vm` の両方。
    確かめ方: `tests/` の integration test。
  - **DBT-AT-02**（import 深度）: 実装範囲 2 の 128 は link 成功、129 は `DepthExceeded { limit: 128 }`。tree と VM の両方の経路。
    確かめ方: 一時ディレクトリに chain を書き出し、`module_resolver` を grant した Engine API（または CLI の `--allow-import-root`）で走らせる test。
- **想定の変更規模**: `src/` の本体は 0 行。テストは +60〜120 行程度。受入基準は 2 項目で、[開発ループ手順書](loop-runbook.md) §14.1 に収まる。
  done にする実装 PR で、逸脱一覧の「TM-AT-07 の AST 深度 256/257 と import 深度 128/129 の境界を固定するテストが無い」行を削除する。
