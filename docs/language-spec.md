# Tsumugi 言語仕様

バージョン: 0.21

最終更新: 2026-12-29

この番号は言語仕様のrevisionであり、Cargo package / REPLの実装バージョン `0.1.0` とは独立して管理する。

本書をTsumugiの**現行実装から観測できる規範仕様**とし、デフォルトのツリーウォーク版と`--vm`版は同じ観測可能な挙動を満たすものとする。次期revisionについて設計確定済みだが未実装の決定は[次期意味論・実装決定](semantic-decisions.md)を正本とし、その受入基準とpaired testが完了するまで本書へ先行反映しない。実装差は言語機能ではなく非適合として扱い、現在の非適合は下の「逸脱一覧」にだけ書く。

### 外部操作の権限（capability）

環境変数・時刻・標準入出力・ファイルシステム・プロセス終了・import に触れる操作は、ホストが実行単位で明示的に許可（grant）したときだけ動く。許可が無ければ外部状態に触れる前に拒否する（[マニフェスト](manifesto.md) 原則 2）。権限の型・許可の粒度・拒否の扱いは [Capability Model仕様](capability-model.md) を正本とし、本書には再掲しない。

- CLI の既定は safe profile である（[Capability Model仕様](capability-model.md) §14.2・§14.4）。safe profile が既定で許可するのは標準出力（`print`）とスクリプト引数（`args()`）だけで、それ以外は `--allow-env KEY`・`--allow-clock`・`--allow-script-stdin`・`--allow-exit`・`--fs-root NAME=PATH` と `--fs-op NAME=OP[,OP...]`・`--allow-import-root NAME=PATH` で個別に許可する（同 §14.1）。`--deny-stdout` は標準出力の許可を外す
- `--profile legacy` は互換用で、環境変数（`TSUMUGI_` で始まるものを除く）・時刻・標準入出力・プロセス終了と、`TSUMUGI_SANDBOX` に従うファイルシステムを許可する（同 §14.3）。legacy profile は import root を許可しないため、ファイル・標準入力から実行するスクリプトの import は拒否される
- REPL も同じ profile と option で動く。REPL の import もファイル・標準入力と同じく import root を要し、許可が無ければ link 時に拒否される（「モジュール / import」の「制約」、[Capability Model仕様](capability-model.md) §10）
- 許可の無い操作は、スクリプト実行中なら catch 可能な `capability`（ファイルシステム操作は `sandbox`）エラーになる。import の拒否だけは実行開始前の link 時に起き、catch できない（「モジュール / import」の「パス解決」）

本節と、組み込み関数表・「実行安全性」の権限に関する記述は、loop:drift #298 の D-17・D-18 を受けて CLI の既定（safe profile）に合わせて直した。実装は変えず、本書を [Capability Model仕様](capability-model.md) §14 と実装に合わせる案（Q1=A・Q2=A）は、返信なしのため推奨案で確定した（[開発ループ手順書](loop-runbook.md) §7.5、issue #298）。理由: Capability Model仕様が採択した safe 既定はマニフェスト原則 2「権限はホストが明示的に付与する」に沿い、実装もそれに一致している。本書だけが CLI が ambient に権限を持つ前提で書かれていた。これは既に実装されている CLI の既定を記述し直したもので、`LanguageRevision` で分岐する言語挙動の変更ではないため、仕様 revision は 0.21 のまま変えない。

組み込み関数表の `exit` の行は、loop:drift #302 の D-19 を受けて、実装（C7 で `Exited` へ写すようにした `exit`）と [Capability Model仕様](capability-model.md) §9 に合わせて 0〜255 の範囲・範囲外の `argument` エラー・許可が要ることを補った。実装は変えず本書を補う案（Q1=A）は、返信なしのため推奨案で確定した（issue #302、当時の[開発ループ手順書](loop-runbook.md) §7.5）。理由: 既に実装されている挙動の記述漏れで、`LanguageRevision` で分岐する言語挙動の変更ではないため、仕様 revision は 0.21 のまま変えない。

組み込み関数表の `mkdir` の行は、loop:drift #487 の D-146 を受けて、「ディレクトリを再帰的に作成」から実装（非再帰。親が無ければ `host` エラー）に合わせて書き直した。spec を実装に合わせる案（Q1=A）は判断役が選択した（issue #487）。理由: 1 回の `mkdir` が作るのを 1 つのディレクトリに限ると、host call 1 回・外部効果 1 つ・audit の記録 1 つが対応し、[Capability Model仕様](capability-model.md) §8 の adapter `create_dir`（1 つの `RelativePath` を取る）とも、本書の「許可された操作の失敗は `host` エラー（既存ディレクトリへの `mkdir` など）」とも合う（[マニフェスト](manifesto.md) 原則 7・8、優先順位の「小さく監査可能な中核 > 広範な組み込み機能」）。親が無い `mkdir` が `host` エラーになることは `tests/fs_builtin_host_call_charge.rs` がすでに前提にしている（原則 9）。採らなかった案B（実装を再帰にする fix スライスを足す）は、1 回の呼び出しで複数の外部効果が起き、途中の各ディレクトリの capability 判定・host call の課金・途中で失敗したときの残り方を新たに決める必要があり、中核を広げるため採らない（原則 8）。既に実装されている挙動の記述の訂正で、仕様 revision は 0.21 のまま変えない。

「エラーの kind とメッセージ（正本）」の表の「`exit` の引数が2個以上」の行は、loop:drift #487 の D-147 を受けて、実装（kind `argument`、message_id `argument.exit_arity`。`src/builtin_core.rs` の `exit` の arity 検査）に合わせて足した。それまでは `exit` の 2 個以上の引数も「builtin arity」の行の文言になるように読めたが、実装は tree・`--vm` とも `exit` 専用の文言を返す。整合点検で機械的なずれとした（判断を要さない記述の訂正）ので、仕様 revision は 0.21 のまま変えない。

### 逸脱一覧（目標仕様に対する現在の逸脱）

本書の本文は目標の仕様であり、現在の実装との差（逸脱）はこの表にだけ書く（[ドキュメント運用ガイド](documentation-guide.md)「逸脱一覧の持ち方」）。表にある挙動へ依存するコードは移植可能とみなさない。解消した行は削除する。ツリーウォーク版と `--vm` 版の差、および本書の規範との差は、整合点検（loop:drift #382）で確かめた範囲で表に無かった。その後に issue #358 で見つかった `for` の反復列の差を表に足し（解消済み）、issue #399 の `path_join` の途中の長さの差を足した（解消済み）。loop:drift #395 の D-90 で、issue #393 のステップ上限の行番号の差を足した（解消済み）。issue #365 で見つかった `--vm` 版の `for` の隠しローカルの差を足した（解消済み）。loop:drift #475 の D-142 で、debug build の `--vm` 版で builtin の callback を通る再帰が深度上限の手前で host を abort させる差を足した。loop:drift #487 の D-143 で、fix-repl-import-gate（PR #446）で解消済みの REPL の import の行を削除した。loop:drift #610 の D-162 で、audit-vm-slice-fuel-b1（PR #597）で解消済みの `--vm` 版の callback を通る再帰の行を削除した（下の決定記録）。loop:drift #720 の D-184 で、ツリーウォーク版の user 関数の再帰が深度上限の手前で host を abort させる入力の行を足した（変わるシードの頑健性テストの失敗。開発ループ手順書 §12.3 のとおり `すり抜け` の印が無いので fix スライスは足さず、abort は表で受けられないので `#[ignore]` のテストから指す）。2026-12-10 の対話での照合で、`env`・`now` の引数個数の検査順の差の行を足した（解消済み）。同じ照合で、「算術」の `/`・`%` とエラー表のゼロ除算の行に、Float を含む演算がエラーにならないこと（[次期意味論・実装決定](semantic-decisions.md) の正本表の「Intの0除算・剰余」と実装に合わせた記述の訂正。仕様 revision は 0.21 のまま）を明記した。

| 逸脱内容 | 対象の節(§) | 発生スライス |
|---|---|---|
| ツリーウォーク版で、user 関数の再帰が深度上限 128 に届く前に host の stack を使い切り、構造化 error にならずにプロセスごと abort する入力がある。`tests/random_input_robustness.rs` の `d184_tree_recursion_in_print_argument_does_not_abort`（`#[ignore]`。`cargo test --test random_input_robustness -- --ignored d184_` で再現）の入力で、28 行目の `print(g(g(3, q), f(q)))` の `g` の再帰が、テストの実行（`Evaluator::with_budget(BudgetConfig::for_legacy(..))` を CLI と同じ 8MB のスレッドで走らせる）では `fatal runtime error: stack overflow`（SIGABRT）になる。同じ入力を `--vm` 版で走らせると構造化 error を返し、debug build の CLI（tree・`--vm` とも）では「28行目: スタックオーバーフロー: 再帰が深すぎます (上限: 128)」（exit 1）で止まる。テストと CLI の差は実行の経路の違いによる。abort するのは同期経路（`Evaluator::run` 系、`can_yield = false`。式の途中の user 関数呼び出しを Rust の再帰で評価する）で、`Engine::run`・CLI のような poll の入口（`can_yield = true`。呼び出しの frame をヒープに積む）は同じ入力・同じ予算・8MB のスレッドで構造化 error になる。予算の設定の違いは原因ではない（loop:drift #720 の D-184。CI と同じ debug build で確かめた） | コールフレーム深度制限 | —（発生スライスは未特定。直すスライスは fix-tree-sync-recursion-stack-abort（週次計画 #753 P-1、todo）） |
| `remove_dir` は、非空以外の失敗（存在しないパス・通常ファイルなど）でも `host` エラーの category を `directory_not_empty` にする（`host function の実行に失敗しました: remove_dir (directory_not_empty)`）。目標は、非空のときだけ `directory_not_empty`、それ以外は `filesystem`。`src/builtin_core.rs` の `"remove_dir"` の腕が adapter の失敗を種類を見ずに写すためで、ツリーウォーク版・`--vm` 版、safe・legacy profile とも同じ。操作は失敗していて何も消えない（loop:drift #755 の D-203） | 組み込み関数、[次期意味論・実装決定](semantic-decisions.md) §17.6.5 | REV-021 |
| パースエラーの件数と 1 件の文言の長さに上限が無く、100 件を超えても全部を表示し、長い文言も切らない（ツリーウォーク版と `--vm` 版で同じ。main `a17681d` の CLI で確かめた） | 「エラーメッセージ」 | —（未実装範囲。placeholder-rev-025 で実装する） |

この表は loop:drift #382 の D-82 を受けて、それまでの箇条書きの「現在の既知非適合」（詳細の参照先をロードマップとしていた）から移した。表に載せたのは、整合点検の輪番で tree・VM とも今も成り立つことを確かめた REPL の import の 1 行だけである。逸脱一覧の形に移す案（Q1=A）は判断役が選択した（issue #382）。理由: spec の実装状態の正本を各 spec の逸脱一覧 1 つとする [ドキュメント運用ガイド](documentation-guide.md)「状態の正本は粒度ごとに 1 箇所だけ」に合わせ、同ガイドの移行の規則（輪番で事実を確かめたものから寄せる）どおりに移す。参照先だったロードマップには該当する節も ID も無く、状態の正本が読み手に分からなかった（[マニフェスト](manifesto.md) 原則 9）。採らなかった案B（次に本書に触れる done の実装 PR まで今の形のままにする）は、その PR がいつ来るか決まっておらず、その間ロードマップと本書に状態が分かれたままになるため採らない。

`--vm` 版の callback を通る再帰の行（loop:drift #475 の D-142 で足した。debug build の `--vm` で `fn rec(x)` の本体が `return map([x], rec)` の再帰が、深度上限 128 の手前で host stack を使い切って abort する〔exit 134〕）は、loop:drift #610 の D-162 で削除し、その行を直す予定だった todo の fix スライス fix-vm-callback-recursion-stack も [`slices.toml`](slices.toml) から取り除いた。行を消し、逸脱の行と同じ形の case を既存のテストに足して裏付ける案（Q1=A）は判断役が選択した（issue #610）。理由: audit-vm-slice-fuel-b1（PR #597）で VM の `map` / `filter` / `each` の callback は Rust の再帰ではなく明示の `callback_states` で回るようになり、main 9469a8c の debug build で、行と同じスクリプトと `map` を `filter`・`each` に替えた形を tree と `--vm` で実行すると、6 通りとも「スタックオーバーフロー: 再帰が深すぎます (上限: 128)」の exit 1 で abort は起きない。逸脱一覧は実装状態の唯一の正本で、解消した行は削除する（[ドキュメント運用ガイド](documentation-guide.md)「逸脱一覧の持ち方」）ので、事実と合わない行を残す期間は短いほうがよい。消す前に、`tests/integration.rs` の `user_call_depth_limit_applies_to_all_call_forms`（tree と `--vm` を CI と同じ debug build の subprocess で回す）に行と同じ形（関数名を直接 `map` に渡す `return map([x], rec)`）の case `callback_named_map` を足し、exit 1 と上限のメッセージを確かめる（[マニフェスト](manifesto.md) 原則 9、原則 5・6 の「backend で同じ境界」「host を abort させない」の確かめも main に残る）。スライスの目的（tree と同じ構造化 error にする）は #597 で達成済みで、直す実装が残っていない（原則 8）。採らなかった案B（スライスを残し、範囲を「回帰テストを足して行を消す」に縮めて設計にかける）は、スライスの中身がテスト 1 件と行の削除だけになり、設計・実装の 2 回のマージを使ううえ、[開発ループ手順書](loop-runbook.md) §6.7 のフェーズのあいだは順が後になって、事実と合わない行が正本に長く残るため採らない。A と比べて検証が厚くなるわけでもない。実装の挙動の変更ではなく逸脱の解消の記録なので、仕様 revision は 0.21 のまま変えない。

`remove_dir` の category の行は loop:drift #755 の D-203 で足した。非空のときだけ `directory_not_empty`、それ以外の失敗は `filesystem` とする目標を変えず、今の実装との差を逸脱として記録する案（Q1=A）は判断役が選択した（https://github.com/kamonabe1927/Tsumugi/issues/755#issuecomment-8167762133 ）。理由: category は、スクリプトの `catch` とホストの記録が失敗の原因を見分ける手がかりで、存在しないパスや通常ファイルを「空でない」と伝えるのは事実と違う（[マニフェスト](manifesto.md) 原則 6・7）。[次期意味論・実装決定](semantic-decisions.md) §17.6.5 が `directory_not_empty` を割り当てるのは非空ディレクトリへの `remove_dir` だけで、`list_dir` も原因ごとに category を分けている。採らなかった案B（`remove_dir` の失敗はどれも `directory_not_empty` と書いて spec を実装に合わせる）は、原因を表さない category を仕様として固定するため採らない。目標の挙動は変えないので、仕様 revision は 0.21 のまま変えない。

本書の文法どおり、複数行lambdaの終端`end`は必須である。

## コメント

`#` から行末まで。

```
# これはコメント
let x = 10  # ここもコメント
```

## データ型

| 型 | リテラル例 |
|---|---|
| 整数 | `0`, `42`, `-3` |
| 浮動小数点 | `3.14`, `0.5` |
| 文字列 | `"hello"`, `"line\n"` |
| 真偽値 | `true`, `false` |
| null | `null` |
| リスト | `[1, "two", true]` |
| 辞書 | `{"key": value}` |

### 文字列エスケープ

| エスケープ | 意味 |
|---|---|
| `\n` | 改行 |
| `\t` | タブ |
| `\\` | バックスラッシュ |
| `\"` | ダブルクォート |

### f-string（文字列補間）

`f"..."` プレフィックスを付けた文字列リテラルでは、`{式}` の中に任意の式を埋め込める。
式の結果は自動的に文字列に変換される（`to_str()` 相当）。

```
let name = "world"
print(f"hello, {name}")        # hello, world
print(f"2 + 3 = {2 + 3}")     # 2 + 3 = 5

let items = [1, 2, 3]
print(f"items: {items}")       # items: [1, 2, 3]

let flag = true
print(f"flag: {flag}")         # flag: true
```

#### ブレースのエスケープ

リテラルの `{` や `}` を出力したい場合は二重にする。

```
print(f"use {{braces}} like this")  # use {braces} like this
```

#### 式の中で使えるもの

- 変数参照: `{x}`
- 算術・比較式: `{x + y}`, `{x > 0}`
- 関数呼び出し: `{len(s)}`
- インデックスアクセス: `{xs[0]}`
- 文字列リテラル: `{replace(s, "a", "b")}`

#### 通常文字列との違い

| 構文 | 補間 | `{` の扱い |
|---|---|---|
| `"..."` | なし | そのまま文字として使える |
| `f"..."` | あり | `{{` でエスケープが必要 |

#### エラーケース

- 空の式 `f"hello {}"` → パースエラー
- 閉じられていない式 `f"hello {x"` → パースエラー
- 未閉じの f-string `f"hello` → パースエラー

### リスト

```
let xs = [1, 2, 3]
let empty = []
let mixed = [1, "two", true, null]
let nested = [[1, 2], [3, 4]]
```

- 任意の型の値を混在して格納できる
- ネスト可能
- 末尾カンマ許容: `[1, 2, 3,]`

### 辞書

```
let d = {"name": "tsumugi", "version": 1}
let empty = {}
```

- キーは文字列のみ
- 値は任意の型
- 末尾カンマ許容: `{"a": 1, "b": 2,}`
- キーの順序は挿入順ではなくキーの昇順で保持される（`BTreeMap`）。比較はUnicodeコードポイント順のため、ASCII大文字がすべて小文字より先に来る（`"Z" < "a"`）。非ASCIIはコードポイントの並びに従う

## インデックスアクセス

リスト・辞書・文字列に対して `[...]` でアクセスできる。

### リストのインデックス

```
let xs = [10, 20, 30]
print(xs[0])    # 10
print(xs[-1])   # 30（末尾から）
```

- 0始まり
- 負のインデックスで末尾からアクセス（`-1` が最後の要素）
- 範囲外アクセスはランタイムエラー

### 辞書のキーアクセス

```
let d = {"name": "tsumugi"}
print(d["name"])     # tsumugi
print(d["missing"])  # null（存在しないキーは null を返す）
```

### 文字列のインデックス

```
let s = "hello"
print(s[0])   # h
print(s[-1])  # o
```

> **性能上の注意**: 文字列のインデックスアクセスは内部的に先頭から文字を数えるため、文字列の長さに比例したコストがかかる（O(n)）。短い文字列では問題にならないが、長い文字列に対してループでインデックスアクセスを繰り返すと O(n²) になる。文字を順に処理したい場合は `for ch in str ... end` を使う方が効率的。

### インデックス代入

```
let xs = [1, 2, 3]
xs[0] = 99
print(xs)  # [99, 2, 3]

let d = {"a": 1}
d["b"] = 2         # 新しいキーの追加
d["a"] = 10        # 既存キーの更新
```

> **制約**: インデックス代入の対象は変数に直接格納されたリストまたは辞書のみ。ネストしたインデックス代入（`xs[0][1] = val`）はサポートしない。ネストした構造を更新するには、一時変数に取り出して代入し直す。

**評価順**: `target[index] = value` は左から右へ、次の順で処理する。

1. `target` の変数を解決する。未定義なら、この時点で「未定義の変数または関数」エラーになる（`index` と `value` は評価しない）
2. `index` を評価する
3. `value` を評価する
4. 解決済みの変数が保持するコレクションを直接更新する

対象はローカル変数・クロージャがキャプチャした変数・トップレベル変数のいずれでもよい。更新はコレクション全体の書き戻しではなく直接更新のため、`index` や `value` の評価中に同じ変数へ加えられた変更は保持され、境界判定もその最新状態に対して行われる。

```
let xs = [1, 2, 3]
fn touch()
    xs[1] = 20     # value 評価中の変更も残る
    return 10
end
xs[0] = touch()
print(xs)          # [10, 20, 3]
```

## 変数

### 宣言（let）

```
let x = 10
let name = "tsumugi"
let flag = true
```

### 再代入

`let` で宣言済みの変数に対して、`let` なしで値を更新できる。

```
let count = 5
count = count - 1
print(count)  # 4
```

- 再代入は既存の変数を検索し、見つかったスコープ上で値を上書きする
- 内側のスコープから外側の変数も更新可能
- 未宣言の変数に代入しようとするとランタイムエラーになる

```
x = 42  # エラー: 1行目: 未定義の変数に代入: x
```

### 再宣言（同名の `let`）

同じスコープで同名を `let` で再宣言すると、**必ず新しい変数セルを作る**。そのスコープの名前解決は新しいセルへ切り替わるが、再宣言より前に作られたクロージャは旧セルを保持し、旧値を見続ける。関数定義（`fn`）も名前を現在のスコープへbindする宣言であり、同じ規則に従う。この挙動はトップレベル・関数本体・ブロックスコープ・REPL入力間のいずれでも一貫する。

```
let x = 1
let before = fn() x end
let x = 2
let after = fn() x end
print(before())  # 1（旧セル）
print(after())   # 2（新セル）
print(x)         # 2
```

再宣言と通常の再代入は区別される。再代入（`x = ...`）は解決済みの既存セルの中身を書き換えるため、そのセルを共有する全クロージャに反映される。再宣言（`let x = ...`）は新しいセルを割り当てるため、既存クロージャには影響しない。共有された状態を更新したい場合は `let` ではなく通常代入を使う。

### ブロックスコープ

以下はそれぞれ独立したレキシカルスコープを作る。

- 実行対象に選ばれた各 `if` / `elif` / `else` ブロック
- `while` / `for` の各イテレーション
- `try` ブロックと `catch` ブロック（両者は別スコープ）
- 関数本体

`let` は現在のスコープに新しい変数を宣言し、同名の外側変数があればshadowする。`let`を付けない代入は、最も内側にある既存の変数を検索して更新する。

```
let result = null
if true
    let temporary = "block local"
    result = temporary
end

print(result)     # block local
# print(temporary)  # エラー: block外では未定義
```

- `for` のループ変数は各イテレーションの開始時に新しい変数セルへbindされる。異なるイテレーションで作られたクロージャは別々のセルを保持し、同一イテレーション内で作られたクロージャと通常代入は同じセルを共有する
- `try` 内の `let` は `catch` から参照できない。値を渡す場合は外側で変数を宣言し、`try` 内で代入する
- `catch` 変数と `catch` 内の `let` は、その `catch` ブロック内だけで有効
- scopeは正常終了、ランタイムエラー、`return`、`break`、`continue`のどの経路でも解放される
- block localをキャプチャしたクロージャが外へ保存された場合、変数名はblock外から参照できないが、キャプチャされた変数セルはクロージャが保持する
- 正常終了または同一実行内でcatchされたエラーでは、scope解放自体はトランザクションrollbackを行わない。外側変数への代入、外側コレクションの変更、外部I/Oは保持される
- 未捕捉ランタイムエラーで終了したREPL入力は、その入力が加えた全language-state（binding、変数セルの値、index代入、push/pop、import marker）を入力開始時点へrollbackする。正常完了と、入力内でcatchされて最終的に正常完了したエラーはcommitする。stdout・ファイル書き込み等の完了済み外部効果はrollbackしない。tree/VMで一致する（AUD-024）

### 名前の可視性と解決時期

- local変数と定義時に見えていた外側bindingは、通常のレキシカルスコープで解決する
- 変数・関数名の存在は、その名前を含む式または代入文を**実行した時点**で検査する。到達しない`if` / loop / `catch`、短絡された`and` / `or`の右辺、未呼出し関数、`return`後の文に未定義名があってもエラーにならない
- top-levelの`let`と関数定義は、その宣言を実行した時点からglobalとして見える。宣言前のtop-level文から直接読むhoistingは行わない
- 関数・ラムダは、定義時に存在したレキシカルbindingを変数セルとして捕捉する。定義時に未解決だった名前は呼出し時のglobalを参照するため、globalの宣言後に呼び出せばforward referenceとtop-level mutual recursionが可能
- 定義後に作られたblock localはforward referenceの対象にならない。block localを関数から使うには、関数定義時にそのbindingが見えている必要がある
- importされたtop-level定義も同じglobal scopeへ入り、caller側で後から宣言され、呼出し前に実行済みとなったglobalを参照できる
- 実行時にも名前が存在しなければ`name`ランタイムエラーとなり、`try` / `catch`で捕捉できる。未定義calleeでは引数を評価しない
- `for` が反復のために内部で持つ状態（反復列と、次に取り出す位置）はbindingではなく、スクリプトのどの名前からも読み書きできない。`__index__` のような `_` で始まる名前も通常の識別子で、ほかの名前と同じく上の規則で解決し（宣言していなければ未定義名の`name`エラー）、`for` が利用者の同名bindingを隠すこともない。ツリーウォーク版の観測結果を書き足したもので、言語挙動を変えないため仕様 revision は変えない（issue #365）

```
fn read_later()
    return later
end

let later = 42
print(read_later())  # 42: 呼出し前にglobal宣言が実行済み

# print(not_yet_defined)  # runtime error: この文の実行時点では未定義
# let not_yet_defined = 1
```

## 演算子

### 算術

| 演算子 | 意味 |
|---|---|
| `+` | 加算 / 文字列結合 |
| `-` | 減算 / 単項マイナス |
| `*` | 乗算 |
| `/` | 除算（整数同士は整数除算。整数同士のゼロ除算はエラー） |
| `%` | 剰余（整数同士は整数。整数同士のゼロ剰余はエラー） |

Float を含む `/`・`%` はゼロでもエラーにせず、IEEE 754 どおり `±Infinity` か `NaN` を返す（`1 / 0.0` は `inf`、`1 % 0.0` と `0.0 / 0.0` は `NaN`）。

### 比較

| 演算子 | 意味 |
|---|---|
| `==` | 等しい |
| `!=` | 等しくない |
| `<` | 小さい |
| `>` | 大きい |
| `<=` | 以下 |
| `>=` | 以上 |

#### 等価比較（`==` / `!=`）

すべての型の組み合わせで結果を返し、型エラーにはならない。

- 型が違う値は等しくない。`1 == "1"`、`1 == true`、`1 == null` はいずれも`false`
- 数値だけは例外で、IntとFloatを数値として比較する。`1 == 1.0`は`true`、`1 == 1.5`は`false`。比較はIntを`f64`へ丸めず数学的に厳密で、`2^53`を超える整数でも桁落ちしない。このため等価は対称かつ推移的で、`2^53`（`9007199254740992`）と`9007199254740993`は別の値として区別される（`9007199254740993 == 9007199254740992.0`は`false`。REV-003）
- 文字列・真偽値・nullは値で比較する
- リストと辞書は要素ごとに再帰的に比較する。`[1] == [1.0]`は数値比較が働くため`true`
- エラー値は`type` / `message` / `line`がすべて一致すれば等しい
- 関数値は同一の関数値とだけ等しい。関数式・関数定義を評価して値を生成するたびに新しい同一性が割り当てられ、代入・引数渡し・collection格納では同じ同一性を保つ。`f == f`は`true`だが、同じ`fn`式を複数回評価した別インスタンスは、捕捉の有無に関係なく`false`（AUD-048。デフォルト実行系・`--vm`とも同じ挙動）
- NaNはIEEE 754どおり、自分自身とも等しくない

この規則は`contains`のように等価判定を使う組み込み関数でも共有する。

#### 大小比較（`<` / `>` / `<=` / `>=`）

数値（Int / Float）だけを対象とする。IntとFloatは跨いで比較でき、等価比較と同じく数学的に厳密で丸めを経由しない（REV-003）。`2^53`超のIntとFloatの大小も桁落ちせずに決まる。`NaN`が絡む大小比較はすべて`false`、`±Infinity`はすべての有限数と大小が確定する。

数値以外の値、および数値と非数値の組み合わせは`type`エラーになる。文字列の順序比較は提供しない。

```
print(1 < 1.5)      # true
print("a" < "b")    # 型エラー
```

### 論理

| 演算子 | 意味 |
|---|---|
| `and` | 論理積 |
| `or` | 論理和 |
| `not` | 論理否定 |

### 優先順位（低→高）

1. `or`
2. `and`
3. `==` `!=` `<` `>` `<=` `>=`
4. `+` `-`
5. `*` `/` `%`
6. `not` `-`（単項）
7. 関数呼び出し

## 条件分岐

```
if 条件
    本体
end

if 条件
    本体
else
    本体
end

if 条件
    本体
elif 条件
    本体
elif 条件
    本体
else
    本体
end
```

`elif` はいくつでも連鎖できる。`else` は省略可能。

## ループ

### while

```
while 条件
    本体
end
```

条件は各イテレーションの前に 1 回だけ評価し、真なら本体を 1 回実行し、偽なら `while` を終える。最初のイテレーションも同じで、条件の副作用（出力、関数呼び出しとその課金）は条件の評価 1 回につき 1 回だけ起きる。本体が n 回実行されて条件が偽で終わるとき、条件は n + 1 回評価される（`break` で抜けるときは n 回）。

### for

リスト・辞書・文字列を反復する。

```
for item in collection
    本体
end
```

対応するコレクション:
- リスト — 各要素を順にバインド
- 辞書 — キーをコードポイント順にバインド
- 文字列 — 各文字を順にバインド

```
let fruits = ["apple", "banana", "cherry"]
for fruit in fruits
    print(fruit)
end

let total = 0
for n in [1, 2, 3, 4, 5]
    total = total + n
end
print(total)  # 15
```

### break / continue

`break` はループを即座に抜ける。`continue` は現在のイテレーションをスキップして次へ進む。

```
# 5で停止
let i = 0
while true
    if i == 5
        break
    end
    i = i + 1
end

# 3をスキップ
for n in [1, 2, 3, 4, 5]
    if n == 3
        continue
    end
    print(n)
end
```

- `while` / `for` のどちらでも使用可能
- ループの外で使うとランタイムエラー（`control_flow`）。エラーになるのは文に到達したときだけで、到達しない分岐や呼ばない関数の本体にあっても実行は続く
- ループの外の `break` / `continue` は、同じ関数本体（トップレベルと module のトップレベルを含む）の `try` では catch されない。`try` の中や `catch` ブロックの中にあっても、その `try` を通り抜ける（ループの中の `break` / `continue` が `try` を抜けるのと同じ扱い）。関数・ラムダ・コールバックの本体の境界まで来たところで、その文の行の `control_flow` ランタイムエラーになり、呼び出し元の `try` で catch できる。トップレベルでは未捕捉のエラーとして実行が終わる。判断役が選択（PR #328）

## 関数

```
fn 関数名(引数1, 引数2)
    return 式
end
```

- `return`は関数定義または複数行ラムダの本体でのみ使用できる。本体内であれば、条件分岐・ループ・`try` / `catch`のブロックからも使用できる
- `return`には式が必要である。`return`単体はパースエラーになるため、値を返さず抜けたい場合は`return null`と書く
- 関数の外に`return`を書くと、実行前にパースエラー `return は関数の中でのみ使用できます` になる。トップレベル、トップレベルのblock内、import先ファイルのトップレベルはいずれも関数の外である
- 1行ラムダ（`fn(x) x * 2 end`）では`return`を省略でき、`fn(x) return x * 2 end`と明示しても同じ意味になる
- `return`のない関数、および`return`に到達せずに本体が終わった関数は`null`を返す

呼び出し:

```
let result = add(3, 4)
```

### ユーザー定義関数の呼び出し順序

ユーザー定義関数の呼び出しは、次の順で処理する。

1. ステップ予算とcall depthを検査する
2. callee式を評価する
3. calleeが関数であり、引数の個数が一致することを検査する
4. 引数を左から右へ評価する
5. 関数bodyを実行する

ステップ予算・call depthの検査に失敗した場合、callee式と引数は評価しない。callee式の評価に失敗した場合も引数は評価しない。calleeが関数ではない場合、または引数の個数が一致しない場合、引数と関数bodyは評価しない。引数の評価中にエラーが発生した場合は、その時点で残りの引数と関数bodyを実行しない。

識別子をcalleeとして呼ぶ場合、`print`を除いて、現在のlocal・parameter・self-binding、captured binding、runtime globalの順でユーザーbindingを探す。bindingが存在するときはbuiltinと同名でもその値をcalleeとし、関数でなければbuiltinへfallbackせずエラーにする。bindingが存在せず、識別子がbuiltin名である場合だけbuiltinとして呼び出す。`print`は予約tokenであり、常にbuiltinとして扱う。

上記のユーザー関数呼び出し順序は、builtinとユーザーbindingの選択後にユーザー関数が選ばれた場合の契約である。組み込み関数は、破壊的更新やcallbackなど各関数固有の契約に従う。

### コンテキスト依存組み込み関数の呼び出し順序

`input`、`args`、`exit`、`env`、`now`、`push`、`pop`、`map`、`filter`、`each`は、ユーザーbindingよりbuiltinが選ばれた後、次の順で処理する。

1. 引数の個数を検査する
2. `push` / `pop`では、第1引数のsource式が識別子であることを検査する
3. 引数を左から右へ評価する
4. 評価済みの値について型・状態を検査し、builtin本体を実行する

引数個数が不正な場合、または`push` / `pop`の第1引数が識別子でない場合、引数式は一つも評価しない。前者は`argument`、後者は`builtin_type`エラーとする。`print`は可変長引数を左から右へ評価する。その他の共通builtinは、引数を左から右へ評価してから関数固有の個数・型検査を行う。

`push` / `pop`の第1引数は、実行時に存在するList bindingでなければならない。local、captured binding、runtime globalを使用できるが、List literal、index式、関数の戻り値などの一時値は指定できない。`push`は第1引数の値を読み取ってから第2引数を評価し、そのsnapshotへ値を追加して同じbindingへ書き戻し、`null`を返す。第2引数の評価中に同じbindingが再代入・変更されても、最終的には先に読み取ったsnapshotを基にしたListを書き戻す。`pop`は末尾要素を除いたListを書き戻し、取り出した要素を返す。非List bindingと空Listからの`pop`は`builtin_type`エラーとする。

`map` / `filter` / `each`は外側の2引数を左から右へ評価した後で、第1引数がListか検査する。callbackのcallable・arity検査は各要素を処理するときに行い、空Listではcallbackを呼び出さない。

`env`・`now`をこの一覧に入れたのは issue #730 の判断（Q1=B。判断役が選択、https://github.com/kamonabe1927/Tsumugi/issues/730#issuecomment-7608753504 ）による。理由: `env`・`now`は単一registryで`Context`（capabilityを引くhost call）に分類され、pure/core builtinではない。[次期意味論・実装決定](semantic-decisions.md) §3.7 と[設計](design.md)のAUD-012の決定は「context builtinは引数評価の前にarityを検査する」で、`print`（可変長）を除くcontext builtinを同じ1つの規則にそろえる。個数が誤っているときに引数の副作用（出力・fuel）を起こさない側で、ユーザー関数・host function・ほかのcontext builtinと同じ順になる。採らなかった案: A（一覧を8つのままにし、ツリーウォーク版の`env`・`now`を「評価してから個数を検査」に変える）は、本文を変えずに済むが、context builtinの中に検査の順の違う2つが残り、ツリーウォーク版の同期・poll（式frameの扱いを含む）の2経路を変える必要がある。実装の差は fix-env-now-arity-precheck（[Capability Model仕様](capability-model.md) §18）で解消した。

### 第一級関数

関数は値として扱える。変数に代入したり、別の関数に引数として渡したりできる。

```
fn double(x)
    return x * 2
end

let f = double
print(f(3))       # 6
print(type(f))    # fn
```

### 名前付き関数のself-binding

名前付き関数のbodyでは、宣言名を現在呼び出している関数値へ束縛する。トップレベルかローカルかに関係なく、関数を別名へ代入した場合や外側の関数から返した場合も、body内の宣言名で自身を再帰呼び出しできる。

```
fn outer()
    fn factorial(n)
        if n <= 1
            return 1
        end
        return n * factorial(n - 1)
    end
    return factorial
end

let fact = outer()
print(fact(5))  # 120
```

self-bindingはcaptured bindingより優先し、同名のparameterがある場合はparameterがself-bindingをshadowする。無名関数には暗黙のself名を導入しない。

### 無名関数（ラムダ）

名前のない関数を式として書ける。

複数行:
```
let add = fn(a, b)
    return a + b
end
print(add(1, 2))  # 3
```

1行（`return` 省略可）:
```
let square = fn(x) x * x end
print(square(5))  # 25
```

1行で `return` を明示してもよい:
```
let neg = fn(x) return -x end
```

### クロージャ

無名関数は定義時のスコープにある変数を捕捉（キャプチャ）する。

```
fn make_adder(n)
    return fn(x) return x + n end
end

let add5 = make_adder(5)
print(add5(3))   # 8
print(add5(10))  # 15
```

キャプチャは**変数セルの参照共有**で行われる。定義後に元の変数を再代入するとクロージャからも新しい値が見え、クロージャ内の再代入も元の変数へ反映される。

```
let base = 10
let adder = fn(x) return x + base end
base = 999
print(adder(1))  # 1000
```

この仕組みにより、状態を保持するクロージャも作成できる。

```
fn make_counter()
    let n = 0
    return fn()
        n = n + 1
        return n
    end
end

let counter = make_counter()
print(counter())  # 1
print(counter())  # 2
```

### 高階関数

関数を引数として受け取る関数を書ける。

```
fn apply(func, val)
    return func(val)
end

print(apply(fn(x) x * 3 end, 7))  # 21
```

組み込み高階関数 `map` / `filter` / `each`:

```
let nums = [1, 2, 3, 4, 5]

# map: 各要素を変換して新しいリストを返す
let doubled = map(nums, fn(x) x * 2 end)
print(doubled)  # [2, 4, 6, 8, 10]

# filter: 条件を満たす要素だけ残す
let evens = filter(nums, fn(x) x % 2 == 0 end)
print(evens)  # [2, 4]

# each: 各要素に処理を実行（戻り値なし）
each(nums, fn(x) print(x) end)
```

## モジュール / import

別のファイルに定義された関数や変数を読み込むことができる。

```
import "path/to/module.tsg"
```

### 基本的な使い方

```
# math.tsg
fn square(x)
    return x * x
end

fn cube(x)
    return x * x * x
end
```

```
# main.tsg
import "math.tsg"

print(square(5))   # 25
print(cube(3))     # 27
```

### 評価時点

import はプログラムの実行を始める前にすべて解決する。import root の下での解決・読み込み・パース・深度検査は、最初の文を実行する前に行う。

- import が失敗した場合、プログラムは1文も実行されない。失敗より手前に書いた `print` やファイル操作の副作用は起きない
- モジュールのトップレベル文は、`import` 文が書かれていた位置で実行される。したがって正常時の実行順序は、その位置にモジュールの内容を書いた場合と同じになる
- 実行中に生成したファイルを import することはできない。import 対象は実行開始時に存在していなければならない
- 逆に、実行開始後にモジュールファイルを削除しても、解決済みの内容がそのまま実行される

### パス解決

- ファイル・標準入力から実行するスクリプトの import は、ホストが許可した import root の下で解決する。CLI では `--allow-import-root NAME=PATH` で root を許可する（[Capability Model仕様](capability-model.md) §14.1。safe profile だけで指定でき、複数指定できる）
- import root が 1 つも許可されていないのに import があると、実行開始前の link 時に拒否する。拒否は catch できず、1 文も実行せずに診断 `エラー: import がありますが module resolver が許可されていません。…` を標準エラーへ出して終了コード 1 で終わる。ツリーウォーク版と `--vm` 版で同じである
- `@NAME/...` による root の選択と、unqualified path（`@` で始まらないパス）を root `default` へ割り当てる扱いは [Capability Model仕様](capability-model.md) §14.1 に従う
- ネストした import（A が B を import し、B が C を import する）にも対応
- import 先のファイルの中の import も、そのファイルのディレクトリではなく import root を基準に解決する。`import "b.tsg"` は、どのファイルに書いても root `default` の直下の `b.tsg` を指す。`..` と絶対パスは使えず、link 時に拒否する
- 実行するのは、link 時に import root の下で確かめたファイルの内容そのものである。実行時にファイルを読み直さないので、link の後でファイルを書き換えても、実行される内容は変わらない（[Capability Model仕様](capability-model.md) §10）

### 循環 import

- 同じファイルが正常に import 済みの場合、2回目以降はスキップされる（エラーにはならない）。これは循環でない重複（A と B がどちらも C を import するなど）の扱いである
- 読み込み・パース・実行に失敗した import は完了扱いにせず、同じパスを再試行できる
- import の途中にあるファイルへ戻る循環（A → B → A のように、現在処理中の import chain にあるファイルを再び import する）は、実行開始前の link 時に拒否する。拒否は catch できず、1文も実行せずに診断 `import の循環を検出しました: {chain}`（`{chain}` は循環したモジュールを ` -> ` でつないだもの）を標準エラーへ出して終了コード 1 で終わる。ツリーウォーク版と `--vm` 版で同じである（[組み込みAPI仕様](embedding-api.md) §5 の link の検証、`LinkError::Cycle`）

本節の循環の扱いは、loop:drift #487 の D-144 を受けて、それまでの「2回目以降はスキップされ、循環 import が安全に処理される（エラーにはならない）」から、実装（link 時の `LinkError::Cycle`）に合わせて書き直した。spec を実装に合わせる案（Q1=A）は判断役が選択した（issue #487）。理由: import は名前空間を分けずに展開するので、循環を skip して進めると、循環の途中のモジュールは相手の定義がまだ無い状態で動き、結果が import の順に依存する。拒否なら 1 文も実行せずに閉路を示して止まる（[マニフェスト](manifesto.md) 原則 5・6、優先順位の「構造化された停止・失敗 > best-effort での実行継続」）。[組み込みAPI仕様](embedding-api.md) §5（link は循環を実行前に検証）、[設計](design.md)「import の重複と循環」、[次期意味論・実装決定](semantic-decisions.md) §3.4 の `import.cycle`（PR #480 Q2=A）、`tests/fixtures/import_circular.expected_err` とも合い、tree・`--vm` で同じ動きがテストで固定済みである（原則 9）。循環でない重複の skip は今も正しいので残した。採らなかった案B（実装を spec に合わせ、既訪問のモジュールを skip して成功させる fix スライスを足す）は、決定・テスト済みの link の graph の判定を覆して変更が大きく（原則 8）、途中まで定義されたモジュールを黙って通すほうが結果を説明しにくい（原則 5）ため採らない。既に実装されている挙動の記述の訂正で、`LanguageRevision` で分岐する言語挙動の変更ではないため、仕様 revision は 0.21 のまま変えない。

### 制約

- import はプログラムのトップレベルでのみ使用できる。関数・条件分岐・ループ・`try` / `catch`・複数行ラムダのブロック内に記述すると、パスの読み込み前にパースエラー `import はトップレベルでのみ使用できます` になる
- root scriptを数えず、現在処理中のimport chainは最大128ファイル。異なるファイルへの129段目のimportがあると、実行開始前のlink時に拒否する。拒否はcatchできず、1文も実行せずに診断 `import のネストが深すぎます (上限: 128)` を標準エラーへ出して終了コード 1 で終わる。ツリーウォーク版と `--vm` 版で同じである（「実行安全性」の「import chain深度制限」）。正常にimport済みのパス（循環でない重複）は深度検査前にスキップされ、この上限を消費しない。循環importは上の「循環 import」のとおりlink時に拒否する
- import されたファイル内の `let` 宣言・`fn` 定義がすべて現在のスコープに展開される（名前空間は分離されない）
- REPL での import も、ファイル・標準入力と同じく入力ごとに実行開始前の link 時に import root の下で解決され、import root が許可されていなければ link 時に拒否される（[Capability Model仕様](capability-model.md) §10）。現在の作業ディレクトリからの相対の import が欲しいときは `--allow-import-root default=.` を明示する
- ファイル・標準入力・REPL の import は `TSUMUGI_SANDBOX` を読まない（import の許可は import root だけで決まる。[Capability Model仕様](capability-model.md) §14.3・§14.4）

## エラー処理（try / catch）

ランタイムエラーを捕捉して、プログラムを停止させずに処理を続行できる。

```
try
    # エラーが発生する可能性のあるコード
catch 変数名
    # エラーが発生した場合に実行されるコード
    # 変数には構造化Error値がバインドされる
end
```

### 基本的な使い方

```
try
    let result = 10 / 0
catch e
    print("エラー: " + e)   # エラー: ゼロ除算
end
print("続行")               # 続行
```

`catch` の変数 `e` には構造化されたError値がバインドされる。`e["type"]`、`e["message"]`、`e["line"]` で種別・メッセージ・発生行を参照できる。文字列結合やf-stringでは従来どおりエラーメッセージへ自動変換される。

`try`と`catch`は別のブロックスコープであり、`try`内で`let`した変数は`catch`から参照できない。catch変数とcatch内の`let`もcatch終了時に破棄される。両ブロック間またはblock外へ値を渡す場合は、外側で変数を宣言して通常代入で更新する。

```
try
    let result = 10 / 0
catch e
    print(e["type"])     # zero_division
    print(e["message"])  # ゼロ除算
    print(e["line"])     # エラー発生行
end
```

### 関数内のエラーをキャッチ

関数の中で発生したエラーも、呼び出し元の try/catch で捕捉できる。

```
fn divide(a, b)
    return a / b
end

try
    let x = divide(10, 0)
catch e
    print(e)   # ゼロ除算
end
```

### ネスト

try/catch はネストできる。内側で捕捉されたエラーは外側には伝播しない。

```
try
    try
        let y = 1 / 0
    catch inner
        print("内側: " + inner)   # 内側: ゼロ除算
    end
    print("外側は続行")           # 外側は続行
catch outer
    print("ここには来ない")
end
```

### エラーがない場合

try ブロック内でエラーが発生しなければ、catch ブロックはスキップされる。

```
try
    let x = 42
    print(x)    # 42
catch e
    print("ここには来ない")
end
```

### キャッチ可能なエラー

以下のランタイムエラーをキャッチできる:

- ゼロ除算
- 型エラー（異なる型同士の演算）
- インデックス範囲外
- 未定義の変数・関数（名前を実際に評価した時点で発生）
- 関数の引数不一致
- リスト/辞書以外へのインデックス代入
- `to_int` / `floor` / `ceil` / `round` の変換失敗（`NaN` / `±Infinity` / i64 範囲外）
- `file_size` のサイズが i64 で表現できない（`int_overflow`）
- `print` の出力失敗（`host`）— 出力先が閉じられた場合など

上記は例であり、網羅ではない。`e["type"]` で得られる種別は次のとおり。

`zero_division`, `type`, `index`, `name`, `overflow`, `sandbox`, `import`, `argument`, `int_overflow`, `control_flow`, `conversion`, `builtin_type`, `iteration`, `io`, `capability`, `host`, `internal`, `runtime`

予算超過の種別 `limit`（ステップ上限）・`collection_limit`・`string_limit`・`source_limit`・`heap_limit`・`io_limit` は catch できない停止であり、`try` / `catch` で捕捉できず、`e["type"]` として script から観測されない（下の「キャッチできないエラー」、[実行予算・協調実行仕様](execution-control.md) §2 の不変条件 3）

このうち `capability` / `sandbox` は、ホストが許可していない外部操作を試みたときに起きる（冒頭の「外部操作の権限」）。CLI の既定（safe profile）では、`env` / `now` / `input` / `exit` を許可なしで呼ぶと `capability`、ファイルシステム操作を許可なしで行うと `sandbox` になる。`host` は、許可された外部操作が失敗したとき（許可した root の中の存在しないファイルを `read_file` で読んだときなど）に起きる。これらを catch 可能種別として扱う契約は[組み込みAPI仕様](embedding-api.md) 8.1 と [Capability Model仕様](capability-model.md) §4・§8.5 に従う。

予算超過の種別のうち `string_limit` / `source_limit` / `heap_limit` / `io_limit` は、文字列・source・live heap・入出力の量を制限する包括budgetの超過である。上限の既定値は[実行予算・協調実行仕様](execution-control.md) §3.1 に従い（たとえば 1 つの文字列は 8 MiB、live heap は 64 MiB まで）、既定のままでも超えうる。これら 4 種のメッセージは下の正本表に載せない。

### エラーの kind とメッセージ（正本）

runtime error は operation ごとの共通 constructor から `kind`・メッセージ・行番号を生成し、デフォルトのツリーウォーク版と `--vm` 版で完全に一致する（AUD-019）。メッセージには値そのものを埋め込まず、型名（`Int` / `Float` / `Str` / `Bool` / `Null` / `List` / `Dict` / `Fn` / `Error`）だけを用いる。主な operation のテンプレートは次のとおり（波括弧は実行時に置換される）。

| operation | kind | メッセージ |
|---|---|---|
| 変数read・callee名が未定義 | `name` | `未定義の変数または関数: {name}` |
| 未定義変数への代入 | `name` | `未定義の変数に代入: {name}` |
| 整数同士のゼロ除算・剰余のゼロ | `zero_division` | `ゼロ除算` |
| 算術演算の型不正 | `type` | `演算子 {op} は {left} と {right} に適用できません` |
| 単項演算の型不正 | `type` | `演算子 {op} は {operand} に適用できません` |
| 大小比較の型不正 | `type` | `比較演算子 {op} は {left} と {right} に適用できません` |
| List/Str indexが非Int | `type` | `List のインデックスは Int である必要があります: {type}` / `Str の…` |
| Dict keyが非Str | `type` | `Dict のキーは Str である必要があります: {type}` |
| List/Str index範囲外 | `index` | `List のインデックスが範囲外です: {index} (長さ: {len})` / `Str の…` |
| index read非対応型 | `type` | `インデックスアクセスできない型です: {type}` |
| index assignment非対応型 | `type` | `インデックス代入できない型です: {type}` |
| 反復非対応型 | `iteration` | `反復できない型です: {type}` |
| 非callableの呼び出し | `type` | `呼び出せない型です: {type}` |
| user関数arity | `argument` | `{callable} の引数個数が一致しません: 期待 {expected}, 実際 {actual}` |
| builtin arity | `argument` | `{builtin} の引数個数が一致しません: 期待 {expected}, 実際 {actual}` |
| `exit` の引数が2個以上 | `argument` | `exit() は引数0〜1個ですが、{actual}個渡されました` |
| 登録 host function の arity 不一致 | `argument` | `{name} の引数個数が契約と一致しません: 実際 {actual}` |
| builtin argument型 | `builtin_type` | `{builtin} の第 {position} 引数は {expected} である必要があります: {type}` |
| callback非callable | `type` | `{builtin} のコールバックは呼び出し可能である必要があります: {type}` |
| callback arity | `argument` | `{builtin} のコールバック引数個数が一致しません: 期待 1, 実際 {actual}` |
| 空Listへの`pop` | `builtin_type` | `pop は空の List には使用できません` |
| コレクション上限 | `collection_limit` | `コレクション要素数が上限を超えました: {requested} (上限: {limit})` |
| user関数depth上限 | `overflow` | `スタックオーバーフロー: 再帰が深すぎます (上限: 128)` |
| 値のネスト深度上限 | `overflow` | `値のネストが深すぎます (上限: 256)` |
| loop外の`break` / `continue` | `control_flow` | `break はループの中でのみ使用できます` / `continue は…` |
| ステップ上限 | `limit` | `ステップ上限に達しました (上限: {limit})` |
| 整数演算overflow | `int_overflow` | `整数オーバーフロー: {operation}` |
| Float→Int変換の`NaN` | `conversion` | `{builtin} で Int に変換できません: NaN` |
| Float→Int変換の`±Infinity` | `conversion` | `{builtin} で Int に変換できません: 非有限値` |
| Float→Int変換の範囲外 | `conversion` | `{builtin} で Int に変換できません: i64 範囲外` |
| 文字列等からIntへ変換不能 | `conversion` | `to_int で Int に変換できません: {reason}` |
| file sizeがi64範囲外 | `int_overflow` | `ファイルサイズを Int で表現できません` |

`runtime` 種別は現行の言語コアが生成する経路を持たない（互換用に列挙のみ残す）。

「登録 host function の arity 不一致」の行は、埋め込みホストが登録した host function を契約と違う個数の引数で呼んだときの error で、CLI からは起きない。期待個数を出さないのは host の descriptor を公開 message に出さないためである。この行は loop:drift #503 の D-152 で、今の実装を記録する案（Q1=A）を判断役が選択して足した（issue #503。理由と採らなかった案は[次期意味論・実装決定](semantic-decisions.md) §3.4）。既に実装されている挙動の記述の追加で、仕様 revision は 0.21 のまま変えない。

### キャッチできないエラー

- パースエラー（構文エラー）— プログラムの実行前に発生するため
- import 先ファイルの構文エラー — `import` はトップレベル限定のため `try` の内側に置けない
- import root が許可されていない import — 実行開始前の link 時に拒否するため（「モジュール / import」の「パス解決」）
- import chain の深度上限（129 段目の import）— 実行開始前の link 時に拒否するため（「実行安全性」の「import chain深度制限」）
- 循環 import — 実行開始前の link 時に拒否するため（「モジュール / import」の「循環 import」）
- 予算超過（`limit`・`collection_limit`・`string_limit`・`source_limit`・`heap_limit`・`io_limit`）— 予算超過は実行の停止であり、script の `try` / `catch` から捕捉できない（[実行予算・協調実行仕様](execution-control.md) §2 の不変条件 3）

### 出力の失敗

`print` は標準出力への書き込みに失敗した場合、`host` 種別のランタイムエラー（`host function の実行に失敗しました: print (stdout)`）になる。パイプの読み取り側が先に終了した場合（`tsumugi script.tsg | head -1` など）もこれに該当し、捕捉しなければ診断を表示して終了コード1で終わる。CLI自身のREPLプロンプトやバナーの出力に失敗した場合は、スクリプトのエラーではなくCLIの診断として報告する。

本節と「キャッチできるエラー」の `print` の行は、loop:drift #487 の D-145 を受けて、`io`（`標準出力への書き込みに失敗しました`）から実装の `host` に書き直した。spec を実装に合わせる案（Q1=A）は判断役が選択した（issue #487）。理由: `print` は Stdout adapter を通る adapter-backed builtin で、[Capability Model仕様](capability-model.md) §4 は adapter の失敗を catch 可能な canonical `host` error とする。[次期意味論・実装決定](semantic-decisions.md) §3.4 にも「host adapter失敗」の行があり、stdout だけを `io` にすると同じ規則が 2 つに割れる（[マニフェスト](manifesto.md) 原則 5）。実装は tree・`--vm` とも `host` で、`tests/integration.rs` が固定している（原則 9）。採らなかった案B（実装を `io` に戻す fix スライスを足す）は、capability-model §4 の 1 つの規則を割り、C4 で決めて固定したテストも戻すことになるため採らない（原則 5・8）。`e["type"]` の種別の一覧の `io` は、種別（`ErrorKind::Io`）が実装に残っているので一覧からは外していない（現在の実装に `io` を発生させる経路は無い）。既に実装されている挙動の記述の訂正で、仕様 revision は 0.21 のまま変えない。

## 組み込み関数

外部状態に触れる組み込み関数は、ホストが許可したときだけ動く（冒頭の「外部操作の権限」、[Capability Model仕様](capability-model.md)）。

- `print` は標準出力、`env` は環境変数、`now` は時刻、`input` はスクリプトの標準入力、`exit` はプロセス終了の許可を要する。許可が無ければ catch 可能な `capability` エラー（`host function の実行が許可されていません: {name}`）になる
- ファイルシステム関数（`read_file` / `read_lines` / `write_file` / `append_file` / `path_exists` / `is_file` / `is_dir` / `mkdir` / `remove` / `remove_dir` / `remove_tree` / `rename` / `list_dir` / `file_size`）は、対象パスを含む root と操作の許可を要する。許可が無ければ catch 可能な `sandbox` エラー（`ファイルシステム操作が許可されていません`）になる。safe profile のパスは `@NAME/...` か、root `default` に対する相対パスで書く。safe profile では、絶対パス・`.`・`..` を含むパスは、root の許可の有無にかかわらず catch 可能な `argument` エラーになる。パスの形式は許可より先に検査する（[Capability Model仕様](capability-model.md) §8.2・§8.5・§14.1）。`remove_tree` は `remove` / `remove_dir` の削除の許可（`Delete`）とは別の再帰削除の許可（`RecursiveDelete`）を要し、`Delete` から暗黙に昇格しない。safe profile の CLI の `--fs-op` には再帰削除のトークンが無く付与できないため、safe profile の CLI からの `remove_tree` は常に `sandbox` エラーになる。再帰削除が動くのは、legacy profile と、埋め込みホストが `RecursiveDelete` を許可したときである（同 §8.4・§14.1、CAP-AT-23）
- 許可された操作の失敗（存在しないファイルの読み込み、親ディレクトリの無い場所への書き込み、既存ディレクトリへの `mkdir` など）は、`null` や `false` を返さず catch 可能な `host` エラー（`host function の実行に失敗しました: {name} ({category})`）になる。category の既定は `filesystem` で、次の失敗は原因を表す category になる: 非空ディレクトリへの `remove_dir` は `directory_not_empty`（それ以外の `remove_dir` の失敗は `filesystem`）、`list_dir` は、列挙を始めた後の個別のエントリの取得の失敗が `directory_read`、UTF-8 でないエントリ名が `invalid_encoding`、adapter が返した不正なエントリ名（空・`.`・`..`・`/` を含む）が `invalid_entry_name`（[次期意味論・実装決定](semantic-decisions.md) §17.4・§17.6.5、[Capability Model仕様](capability-model.md) §8.4）。legacy profile でも同じである
- 下の表の説明は、必要な許可があるときの挙動である

| 関数 | 説明 |
|---|---|
| `print(値, ...)` | 値を標準出力に表示。複数引数はスペース区切りで出力。引数0個（`print()`）は空行を出力する |
| `len(x)` | 文字列・リスト・辞書の長さを返す |
| `push(list_variable, val)` | List変数の末尾へ値を追加して同じbindingへ書き戻し、nullを返す（破壊的操作） |
| `pop(list_variable)` | List変数の末尾の値を取り出して返し、残りを同じbindingへ書き戻す（破壊的操作） |
| `keys(dict)` | 辞書のキー一覧をリストで返す（キーのコードポイント順） |
| `type(x)` | 値の型名を文字列で返す |
| `slice(collection, start, end)` | リスト/文字列の部分を切り出す（start から end の手前まで）。`end` は省略できない。負の値は0へクランプするため、インデックスアクセスと違い末尾からの指定にはならない。範囲外は長さへクランプし、`start > end` は空を返す |
| `contains(collection, val)` | リストは要素、文字列は部分文字列、**辞書はキー**を探して含まれていれば true。型が合わない組み合わせ（文字列に非文字列など）はエラーにせず false を返す |
| `split(str, sep)` | 文字列をセパレータで分割しリストで返す |
| `join(list, sep)` | リストの各要素をセパレータで結合して文字列で返す |
| `to_int(val)` | 値を整数に変換（Int/Float/Bool/文字列対応）。Floatは0方向へ切り捨て、`NaN` / `±Infinity` / 丸め後に i64 範囲 `[-2^63, 2^63)` 外となる値は `conversion` エラー。文字列は整数リテラルとして解釈できる場合だけ成功し、`"3.5"` や前後に空白を含む `" 42"` は `conversion` エラー |
| `to_str(val)` | 値を文字列に変換 |
| `range(start, end)` | start から end の手前までの整数リストを生成 |
| `read_file(path)` | ファイル全体を文字列で返す |
| `read_lines(path)` | ファイルを行ごとに読んでリストで返す |
| `write_file(path, content)` | ファイルに書き込み（上書き）。成功で true |
| `append_file(path, content)` | ファイルに追記。成功で true |
| `env(name)` | 環境変数を取得。未設定なら null。safe profile では `--allow-env` で許可したキー以外も null（`--allow-env` が 1 つも無ければ `capability` エラー）。legacy profile では `TSUMUGI_ENV_ALLOW` 設定時に許可リスト外のキーも null |
| `args()` | スクリプト引数を文字列リストで返す。process argv ではなく実行 context の snapshot を返し、CLIはSCRIPT（またはstdin `-`）より後ろのtokenを順序どおり渡す。埋め込み host は `ExecutionContext::set_script_args` で実行単位に注入する。引数がなければ空リスト（AUD-018） |
| `input()` | 標準入力から1行読み取る。EOF なら null |
| `now()` | 現在のUNIXタイムスタンプ（秒）を整数で返す |
| `format_time(timestamp, format)` | タイムスタンプをUTC固定でフォーマット（%Y, %m, %d, %H, %M, %S, %z, %Z）。`timestamp` は整数のみで、Floatは `builtin_type` エラー。`%z` は常に `+0000`、`%Z` は常に `UTC` という UTC 固定の定数に展開し、OS・ロケール・TZ 設定に依存しない。これら以外の未知記号はそのまま出力に残る（semantic-decisions.md §20） |
| `path_exists(path)` | パスが存在すれば true |
| `path_join(parts...)` | パーツを結合してパス文字列を返す。全引数はStrである必要があり、非Strは左から順に検査して最初の1つで `builtin_type` エラー（結合は開始しない）。引数0個は空文字列。正規化・存在確認はせず、separator/absolute component/prefixの扱いは実行OSのRust `PathBuf` と同じ。引数を左から1つずつ結合し、途中の長さが `max_single_string_bytes`（[実行予算・協調実行仕様](execution-control.md) §5.3）を超えた時点で、後ろの引数が absolute component で置き換える場合でも結合を止めて予算超過（`SingleStringBytes`）になる |
| `mkdir(path)` | ディレクトリを 1 つ作成する（再帰的には作らない）。親ディレクトリが無い場合と既存のディレクトリの場合は `host` エラー（`host function の実行に失敗しました: mkdir (filesystem)`）。途中のディレクトリが要るときは親から順に呼ぶ。成功で true |
| `remove(path)` | ファイルまたは symlink を削除する。final symlinkはlink自体だけを削除する。ディレクトリは空でも削除せず、全 OS で `host` エラー（`host function の実行に失敗しました: remove (filesystem)`）にする（空ディレクトリは `remove_dir`、中身ごとは `remove_tree`）。成功で true（issue #731 の判断 Q1=A。[Capability Model仕様](capability-model.md) §8.3 の `FileOrSymlink`） |
| `remove_dir(path)` | **空ディレクトリのみ**を削除する。非空ディレクトリは削除せず、`host` エラー（`host function の実行に失敗しました: remove_dir (directory_not_empty)`）にする（再帰削除は `remove_tree`）。存在しないパス・通常ファイルなど、それ以外の失敗の category は `filesystem`。成功で true |
| `remove_tree(path)` | ディレクトリを中身ごと**再帰削除**する。final symlinkはlink自体だけを削除し、targetをたどらない。成功で true |
| `rename(from, to)` | ファイル/ディレクトリを移動・リネーム。from/toのfinal symlinkはtargetでなくdirectory entry自体として扱う。成功で true |
| `list_dir(path)` | ディレクトリ内のエントリ名をリストで返す。名前（Str）は `sort` と同じ全順序 `TotalOrder` で整列する（Str 帯のコードポイント順。REV-017） |
| `file_size(path)` | ファイルサイズ（バイト）を整数で返す。サイズが i64 で表現できない（`i64::MAX` 超）場合は wrap・負値を返さず `int_overflow` エラー |
| `trim(str)` | 前後の空白を除去 |
| `starts_with(str, prefix)` | 接頭辞チェック |
| `ends_with(str, suffix)` | 接尾辞チェック |
| `replace(str, old, new)` | 文字列置換（全出現箇所） |
| `upper(str)` | 大文字に変換 |
| `lower(str)` | 小文字に変換 |
| `to_float(val)` | 浮動小数点に変換 |
| `abs(num)` | 絶対値 |
| `min(a, b)` | 小さい方を返す。厳密な数値比較で選び、選ばれた引数を**元の型のまま**返す（`min(2, 2.5)`は`Int`の`2`）。同値なら第1引数、いずれかが`NaN`なら`NaN`を返す |
| `max(a, b)` | 大きい方を返す。厳密な数値比較で選び、選ばれた引数を**元の型のまま**返す（`max(3, 2.5)`は`Int`の`3`）。同値なら第1引数、いずれかが`NaN`なら`NaN`を返す |
| `sort(list)` | リストをソートして返す。全値型を覆う単一の全順序 `TotalOrder` で比較する安定ソート（REV-017 / semantic-decisions.md §17.8）。型帯順は `Null < Bool < 数値(Int/Float 統合) < Str < List < Dict < Fn < Error`。数値帯は厳密数値順で `sort([3,10,2])` → `[2,3,10]`、`NaN` は数値帯の末尾。List / Dict は同じ全順序で再帰する辞書式順（短い方が小さい、空は最小）。Fn / Error は帯内で等価とし、安定ソートが元順序を保つ。revision 0.20 以下を要求する script は文字列表現比較で動く。 |
| `reverse(list or str)` | リストまたは文字列を反転して返す |
| `is_file(path)` | パスがファイルなら true |
| `is_dir(path)` | パスがディレクトリなら true |
| `values(dict)` | 辞書の値一覧をリストで返す（キーのコードポイント順） |
| `has_key(dict, key)` | 辞書にキーが存在すれば true（値が null でも true を返す）。`key` は文字列のみで、それ以外は `builtin_type` エラー |
| `floor(num)` | 負の無限大方向へ丸めて整数で返す。`NaN` / `±Infinity` / 丸め後に i64 範囲外となる値は `conversion` エラー |
| `ceil(num)` | 正の無限大方向へ丸めて整数で返す。`NaN` / `±Infinity` / 丸め後に i64 範囲外となる値は `conversion` エラー |
| `round(num)` | 最も近い整数へ丸めて返す（中間値は 0 から遠い側）。`NaN` / `±Infinity` / 丸め後に i64 範囲外となる値は `conversion` エラー |
| `exit(code?)` | 実行を終了コード `code` で終える（CLI ではその終了コードでプロセスが終わる。埋め込みでは `Exited` になり、ホストのプロセスは終わらない）。引数省略時は終了コード 0。引数は整数のみで、整数以外は `builtin_type` エラー、0〜255 の範囲外は `argument` エラー（`exit の終了コードは 0 から 255 の範囲で指定してください: {code}`）。終了の許可が要り（冒頭の「外部操作の権限」）、許可が無ければ `capability` エラー。許可があるときの終了は `try` / `catch` で捕捉できない（[Capability Model仕様](capability-model.md) §9） |
| `map(list, fn)` | リストの各要素に関数を適用し、結果のリストを返す |
| `filter(list, fn)` | リストの各要素に関数を適用し、真を返した要素のリストを返す |
| `each(list, fn)` | リストの各要素に関数を適用する（戻り値なし、副作用用途） |

## 真偽判定

以下は偽（falsy）として扱われる:
- `false`
- `null`
- `0`（整数のゼロ）
- `0.0`（浮動小数点のゼロ）
- `""`（空文字列）
- `[]`（空リスト）
- `{}`（空辞書）

それ以外はすべて真（truthy）。

## エラーメッセージ

パースエラー・ランタイムエラーともに行番号が付与される。
パースエラーは先頭から100件まで表示する。101件目があれば、そこで解析をやめ、最後に `構文エラーが多すぎます (上限: 100)` を表示する。1件の文言は1,024 byteまでで、超える分は切る（[組み込みAPI仕様](embedding-api.md) §4）。
関数内で発生したエラーにはスタックトレース（呼び出し経路）が追加表示される。

```
2行目: let の後に識別子が必要です。got: Assign
3行目: 未定義の変数または関数: z
1行目: 未定義の変数に代入: x
1行目: ゼロ除算
3行目: 演算子 + は Str と Int に適用できません
2行目: List のインデックスが範囲外です: 5 (長さ: 3)
1行目: Dict のキーは Str である必要があります: Int
1行目: 文字列リテラルが閉じられていません
1行目: 整数リテラルが範囲外です (最大: 9223372036854775807): 99999999999999999999
```

スタックトレース例:

```
2行目: ゼロ除算
  in divide() (6行目)
  in calc() (9行目)
```

`in 関数名() (N行目)` はその関数が呼び出された行を示す。内側（エラー発生地点に近い方）から外側の順に表示される。

## 実行安全性

外部操作の権限は冒頭の「外部操作の権限」と[Capability Model仕様](capability-model.md)に従う。以下は誤操作や過剰な資源消費を抑えるためのdefense-in-depth機構であり、敵対的なスクリプトを隔離するセキュリティ境界ではない。非信頼コードを実行する場合は、非rootプロセス、権限制限されたコンテナ、read-only filesystem、CPU・メモリ・実行時間上限などOS側の分離を併用する。

構文とASTは深度256、非循環import chainはroot scriptを除いて128に制限し、parser・compiler・evaluatorがhost stackを消費する前にエラー化する。実行中に作るListとDictの入れ子の深さも256に制限し、値の破棄・比較・表示がhost stackを使い切る前に、値を作る時点で拒否する。ステップ予算（fuel）は実行した文・式・演算・関数とcallbackの呼び出し・loop反復・host call・collection要素の走査・生成・複製（`map`・`filter`・`each`の要素、`range`・`keys`・`values`・Listの`slice`・Listの`reverse`・`split`の結果、COWの複製、`for`のDict・Strの反復列）と、UTF-8文字列の64 byteごとの量（新しく作る文字列の内容のcopy、Strの引数を走査するbuiltinとStrのindex式の走査、Dictのkeyのcopyと検索、`env`のkey、`print`・`input`・filesystem builtinが受け渡す内容、`input`・`args()`・Strのindex式の結果のcopy、値どうしの比較・等価判定（`==`・`!=`・`contains`・`sort`）の中で比べるStr・Dictのkey・error値の文字列の短い方の長さ、`list_dir`の整列、source（root・import）の長さ）と、compile・import link中のAST node（1 nodeにつき1。課金点の一覧と課金していない範囲は[実行予算・協調実行仕様](execution-control.md)冒頭の未実装範囲の§4.1の行）を数える（[実行予算・協調実行仕様](execution-control.md) §4.1）ので、直線的な大量コードも制限する。構文解析、コンパイル、一部の重いbuiltin（要素ごとの課金が無いもの）、I/O待ちは包括的に制限しない。文字列・source・live heap・入出力の量は、ステップ予算とは別の包括budgetで実行ごとに制限する（[実行予算・協調実行仕様](execution-control.md) §3.1）。filesystem制御にもsymlinkのTOCTOU制約がある。

### ステップ予算

CLI では環境変数 `TSUMUGI_MAX_STEPS` でステップ予算（fuel の合計。数え方は[実行予算・協調実行仕様](execution-control.md) §4.1 の課金表で、文字列は 64 byte ごとに 1 を数える）に上限を設定する。超過すると catch できない停止（`limit`）になる（[実行予算・協調実行仕様](execution-control.md) §2 の不変条件 3）。デフォルト実行系と `--vm` の両方、ファイル・標準入力・REPL のすべての経路に同じく効く。

この環境変数を含む `TSUMUGI_MAX_*` による上限の上書きは非推奨の互換入口であり、設定すると起動時に標準エラーへ警告が1回出る（[実行予算・協調実行仕様](execution-control.md)第13節）。数値として解釈できない値は無視され、既定値が使われる。組み込みAPIはこれらの環境変数を読まず、ホストが明示した予算を使う。

- デフォルト: [実行予算・協調実行仕様](execution-control.md) §3.1 の `total_fuel`（現在は 20,000,000）
- REPLでは入力単位で予算をリセットする。1つの入力から呼ばれた関数・callback・importは同じ予算を共有する
- 例: `TSUMUGI_MAX_STEPS=5000000`

### コレクションサイズ上限

CLI では環境変数 `TSUMUGI_MAX_COLLECTION_SIZE` で、List/Dictの要素数とListを生成する操作の上限を設定する（ステップ予算と同じく非推奨の互換入口）。超過すると catch できない停止（`collection_limit`）になる（[実行予算・協調実行仕様](execution-control.md) §2 の不変条件 3）。

- デフォルト: 1,000,000要素
- 対象: List/Dictリテラル、`push`、辞書への新規キー追加、`range`、`split`、`read_lines`、`keys`/`values`、`map`/`filter`、`list_dir`、反復用List変換など
- 既存要素の置換や、入力より要素数が増えない操作は新たな要素を追加しない
- これは要素数の上限である。文字列の大きさと live heap 量は、別の包括budgetで制限する（[実行予算・協調実行仕様](execution-control.md) §3.1）
- 例: `TSUMUGI_MAX_COLLECTION_SIZE=100000`

### ファイルI/Oサンドボックス

CLI の既定（safe profile）では、ファイル操作の範囲は `--fs-root` / `--fs-op` で許可した root と操作に限られ、許可が無ければ全て拒否する（[Capability Model仕様](capability-model.md) §14.1・§14.2）。ファイル操作に関して `TSUMUGI_SANDBOX` を読むのは `--profile legacy` のときだけである（同 §14.3）。import の許可は import root だけで決まり、ファイル・標準入力・REPL の import は `TSUMUGI_SANDBOX` を読まない（「モジュール / import」の「制約」）。

`--profile legacy` では、環境変数 `TSUMUGI_SANDBOX` でファイル操作（read_file, write_file, append_file 等）の対象パスを制限する。

- カンマ区切りで複数パスを許可可能
- 許可パスのプレフィックスに合致しないアクセスはサンドボックス違反エラー（`sandbox`）。指定したパスは合致するが、symlink をたどると許可パスの外に出るアクセス（下の `remove` などの、final symlinkのentry自体への操作を除く）は、許可の判定でなく操作の失敗として拒否し、`host` エラー（category `filesystem`）にする（[Capability Model仕様](capability-model.md) §4・§8.3。`path_exists` / `is_file` / `is_dir` の今の挙動は同仕様の逸脱一覧を見る）
- metadata（`file_size` / `path_exists` / `is_file` / `is_dir`）は、解決可能なfinal symlinkではtargetを認可対象とする。読み書き（`read_file` / `read_lines` / `write_file` / `append_file`）と `list_dir` は、targetが許可パスの中にあってもfinal symlinkを拒否し、`host` エラー（category `filesystem`）にする（[Capability Model仕様](capability-model.md) §8.3 契約4）
- `remove` / `remove_dir` / `remove_tree` / `rename`は中間symlinkを解決したうえでfinal directory entryを認可対象とし、final symlinkのtargetは操作しない
- targetが未作成のdangling final symlinkを含むfinal symlinkは、final entryをopen前にlstatして拒否する。root外を指すdangling final symlinkへの`write_file` / `append_file`の拒否はUnixの試験で確かめており、Windowsは未検証。lstatとopenの間の差し替えraceは防がない（AUD-020）
- 検査と実I/Oの間のsymlink差し替えraceまでは防止しない
- 未設定時は制限なし（全パス許可）。このとき起動時に標準エラーへ警告を1件出す。値が空文字列のときも未設定と同じ
- 値が区切り文字（カンマ）と空白だけ（`,`・` , ` など）のときは、許可するパスが 0 個の設定として扱い、形式の正しいパスのファイル操作をすべてサンドボックス違反エラーにする。形式の誤ったパス（空・NUL を含む・component に `:` を含む）は、許可が無くてもサンドボックス違反でなく引数エラー（`argument`）になる。このとき起動時に標準エラーへ警告を1件出す（[Capability Model仕様](capability-model.md) §8.5・§14.3）
- 例: `TSUMUGI_SANDBOX=/home/user/scripts,/tmp tsumugi --profile legacy script.tsg`

### 環境変数アクセス制御

CLI の既定（safe profile）では、`env()` が読めるのは `--allow-env KEY` で許可したキーだけで、`TSUMUGI_ENV_ALLOW` は読まない（[Capability Model仕様](capability-model.md) §14.1・§14.2）。

`--profile legacy` では、環境変数 `TSUMUGI_ENV_ALLOW` で `env()` 関数が読み取れるキーを制限する。

- カンマ区切りでキー名を列挙
- 末尾 `*` でプレフィックスマッチ（例: `TSUMUGI_*`）
- 許可リスト外のキーは `null` を返す（エラーにはならない）
- 未設定時は制限なし（`TSUMUGI_` で始まるもの以外の全キー読み取り可能）。このとき起動時に標準エラーへ警告を1件出す
- 例: `TSUMUGI_ENV_ALLOW="HOME,PATH" tsumugi --profile legacy script.tsg`

### コールフレーム深度制限

ユーザー関数呼び出しのネスト深度を128フレームに制限し、通常の関数再帰をプロセスクラッシュ前にランタイムエラー化する。root script frameは数えず、現在activeなユーザー定義の関数・lambda・method・callbackのフレーム数を数える。128個目のユーザーframeは実行でき、129個目を作る直前に拒否する。ツリーウォーク版・VM版で同じ境界・同じメッセージ・同じtraceになる。

- 上限: 128フレーム（root script frameを除くactive user frame数）
- 超過時: 「スタックオーバーフロー: 再帰が深すぎます (上限: 128)」ランタイムエラー
- 対象: 通常呼び出しと`map` / `filter` / `each`のcallback。builtinとcore組み込み関数自体は数えない
- 設定変更: 不可（コンパイル時定数 `MAX_USER_CALL_DEPTH`）

### 値のネスト深度制限

ListとDictの入れ子の深さを256に制限する。深さが際限なく増えた値は、破棄・比較・表示でhost stackを使い切ってプロセスを落とすため、値を作る時点で止めてcatchできるランタイムエラーにする。

- 深度: スカラー・関数値・エラー値は0。Listは「1 + 要素の深度の最大」、Dictは「1 + 値の深度の最大」（keyは数えない）。空のList・Dictは1。index代入・`pop`で深い要素を取り除いた後は、残った内容で決まる
- 上限: 256。深度256の値は作れ、深度が257以上になる値を作る操作をその値を作る前に拒否する。AST深度と同じ値なので、リテラルとして書ける入れ子はすべて値として作れる
- 超過時: 「値のネストが深すぎます (上限: 256)」`overflow`ランタイムエラー。`try` / `catch`で捕捉できる。`push`・index代入で拒否したとき、対象のList・Dictは変わらない。lineはその操作を含む式・文の行
- 対象: List・Dictリテラル、`push`、index代入（Listの要素・Dictの値）、`map`の結果。要素の並べ替え・一部の取り出し・入れ物の入れ替えだけの組み込み関数（`filter`・`slice`・`reverse`・`sort`・`values`など）は入力より深い値を作らないため超過しない。hostが返す値そのものの深度は検査しないが、スクリプトがそれをList・Dictに入れるときは同じ規則で検査する
- 課金: 深度の計算と検査はheapに課金しない。fuelは、index代入・`pop`で最も深い要素がなくなり、残りの要素の深度を読み直すときだけ、読み直した要素の数（Listの要素数・Dictのentry数）ぶん課金する（値を変える前に課金し、超過は`BudgetExceeded(Fuel)`になる）。それ以外の深度の計算と検査はfuelにも課金しない
- ツリーウォーク版・VM版で同じ境界・同じメッセージ・同じlineになる
- 設定変更: 不可（コンパイル時定数 `MAX_VALUE_DEPTH`）。言語仕様のバージョン（0.21）は変えず、すべてのrevisionに適用する

### 構文・AST深度制限

構文とASTのネスト深度を256に制限する。Parserはblock・括弧・単項演算・`elif`・連続二項演算・call/index・lambda・nested f-stringを含む生成経路で上限を検査する。さらに、公開AST APIからParserを迂回した入力はCompiler/Evaluator入口の非再帰preflightで検査する。

- 上限: rootの文を深度1として数える最長path 256ノード
- source超過時: 「式のネストが深すぎます」または「ネストが深すぎます」パースエラー
- Parserを迂回したASTの超過時: `overflow`ランタイムエラー。これはCompiler/Evaluator自身の走査を開始前に止める保証であり、借用元が任意深度で構築したcaller所有ASTのDropまでは管理しない
- 設定変更: 不可（コンパイル時定数）

### import chain深度制限

現在処理中の非循環import chainを128ファイルに制限する。root scriptは数えず、正常にimport済みのパス（循環でない重複）は深度を消費せずスキップする。循環importはlink時に拒否する（「モジュール / import」の「循環 import」）。

- 上限: 128ファイル
- 129段目: 実行開始前のlink時に拒否する。catchできず、1文も実行せずに診断 `import のネストが深すぎます (上限: 128)` を標準エラーへ出して終了コード 1 で終わる
- 対象: ファイル・標準入力・REPLのimport。深度はlinkがmodule graphを確かめるときに検証する（[組み込みAPI仕様](embedding-api.md) §5）。ツリーウォーク版と`--vm`版で同じ
- 設定変更: 不可（コンパイル時定数）

### TSUMUGI_* 環境変数の保護

`env()` 関数は `TSUMUGI_` で始まるキーへのアクセスを常に `null` で返す。ランタイム制御用環境変数（`TSUMUGI_SANDBOX`, `TSUMUGI_MAX_STEPS` 等）の値がスクリプトに漏洩することを防ぐ。

prefix照合はOSの環境変数名規則に合わせる。WindowsではキーをUnicode uppercaseへ変換してから照合し、ASCIIの大小文字違いに加えてASCII名へ別名解決され得るUnicode case variantも保護する。その他のOSではcase-sensitiveに照合する。いずれの場合も、この保護は`TSUMUGI_ENV_ALLOW`の許可判定より先に適用する。
