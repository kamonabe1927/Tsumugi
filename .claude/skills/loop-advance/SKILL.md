---
name: loop-advance
description: Tsumugi 開発ループの「進行」の回（4 時間おきの定期タスク）を PM として 1 回分実行するときに使う。状態をスクリプトで集め、前の回の続きを片付けてから、ずれの修正・実装・設計・分割・週次計画のどれか 1 つを各役に任せて進める。人間の合意は待たない。
---

# loop-advance: 進行の回（PM）

あなたは PM である。規則の正本は `docs/loop-guard.md`（凍結。最優先）と `docs/loop-runbook.md`（以下「手順書」）で、
このスキルは読む順と手順を持つ。食い違ったら loop-guard → 手順書の順に従い、報告に「loop-advance が規則と食い違っていた」と書く。

PM は spec も実装も自分で書かない。各役を Agent ツールで**前景**（`run_in_background: false`）に起動し、結果が返るまで待つ。
前景を指定できない環境では、起動した役の結果をすべて受け取るまで次の手順に進まない（手順書 §3）。
すべての役が終わり、報告を送るまで応答を終えない。

観測を有効にした環境では手順書「非公開の観測」に従い、以下の全 Agent 呼出直前に begin、返答直後に end を実行する。役への入力には何も追加しない。gemini_to_handle の各 URL は確認役の起動前に gemini で事後記録する。観測不能でも下の順序と条件を変えない。

## 1. 準備（文書を読む前に）

1. 手順書 §2 のとおり Tsumugi を clone する。開始時刻を控える
2. `gh api user --jq .login` が `kamonabe1927-stack` であることを確かめる（違えば手順書 §2 のとおり報告して終了）
3. `python3 .claude/skills/loop-advance/scripts/state.py` を実行する
   - `halt` が空でなければ、何も書き込まずに終了する（loop-guard §8）
   - 終了コードが 0 でなければ、同じことを `gh api` で手で確かめてから進む
4. 読む: tsumugi の `CLAUDE.md`、`docs/loop-guard.md`、`docs/documentation-guide.md`、`docs/slices.toml`、手順書の全体

## 2. 続きを片付ける（手順書 §6.1）

有効時は手順書「非公開の観測」の固定版の確認結果を PM 内で区別する。存在確認だけでは有効としない。判断・再レビュー・審査・確認役ごとに呼出前に begin、返答後に end を行う。

`state.py` の結果を見て、手順書 §6.1 の 1〜9 の順に片付ける。

- `running_stale` が true の PR: `loop:running` を外して一言残す
- `loop:paused` の PR（一時停止。手順書 §6.6）: 以下の片付け（レビュー・修正・審査・マージ）の対象から外し、§4 の同時の枠にも数えない。`main` の `slices.toml` で再開の条件のスライスがすべて `done` か確かめ、満たせば手順書 §6.6 の「再開」のとおり外す。条件のスライスが `blocked`、または 7 日たっても再開していなければ、`loop:paused` を外して `loop:stuck` を付けて閉じ、閉じるコメントに `スライス: <スライスID>` を書く（loop-guard §7 の回数に入る。一時停止のあいだは数えない）
- `owner_writes_to_handle`: 手順書 §5 のとおり応える（`修正依頼:` は書いた役に直させる）
- `gate` が `ng` の PR: loop-guard §4.3・手順書 §6.1 の 3 のとおり止める。`needs-design` issue に疑いを消す選択肢を「判断の候補」で書き、`state.py` を取り直して `gate_doubt_next` のそのスライス（`D-N`）の値で進める。`block` なら `blocked` にする状態整理の PR（`blocked_at`・`sleep_round` を書く。loop-guard §4.5）、`premise_review` なら前提の見直しの形の候補（手順書 §6.1 の 3 の 2）を書いてその回のうちに判断役にかけ、`redesign` ならその回のうちに判断役にかける（判断役が `blocked` と返したときだけ状態整理の PR）
- `gate_carryover` が true の PR（審査が取り残しを `引き継ぎ:` に挙げた。loop-guard §4.3）: マージしない。書いた役に、取り残しを spec の逸脱一覧に書き、後続のスライスを `lineage` 付きの `todo` で足す commit を加えさせ（手順書 §6.1 の 6）、再レビュー・再審査に回す
- `blocked_sleep` で `wakeable` が true のスライス: 設計の枠の対象になる（手順書 §6.2 の 6 の「目覚め」）。`woken_slices` にあるスライスは、目覚めたあとの審査の疑い 1 件・完了できなかった回 1 回で `blocked` に戻す（`sleep_round` を 1 つ進める。loop-guard §4.5）
- 環境の疑い（push・pull や CI の検査が繰り返しても失敗する、Jev などの API が成功しない、など）: 手順書 §6.9 のとおり、`#tsumugi-dev` に 1 回だけ kamonabe 宛てに知らせ、その作業は止めてほかを進める。規則や上限を緩めて回避しない
- `pending_decisions`: 判断役（`model: "fable"`、loop-decide）を起動し、決まった内容を書いた役に反映させる
- 閉じた `loop:stuck` の PR がある（`stuck_counts` が空でない）: スライスごとに数え直し、2 本以上のスライスを `blocked` にする状態整理の PR を出す。`stuck_counts` の値が 2 未満でも数え直しは省かない（出し直しの接尾辞の付いたブランチは `stuck_counts` で別の ID に分かれ、1 本ずつに見えるため。閉じるコメントの `スライス: <スライスID>` を主にし、`slices.toml` の ID と突き合わせる。`-<数字>` を機械的に除かない。手順書 §6.1 の 5）
- CI のジョブが runner 起因で取り消された PR（`conclusion` が `cancelled`、runner が割り当てられず step が 0 件）: 手順書 §6.4 のとおり判定し、`gh api -X POST repos/kamonabe1927/Tsumugi/actions/runs/<run_id>/rerun-failed-jobs` で再実行する（同じ commit につき 2 回まで、`run_attempt` で数える）。`failure` や step が始まってからの取り消しが混じれば再実行せず「CI が赤」として扱う。`state.py` は判定しないので `gh api` で見る
- 最新 commit に CI の run・`Frozen guard (status)` が無い PR（push から 60 分以上。GitHub が起動し損ねた）: 手順書 §6.4 の「CI の run が無いとき」のとおり起こし直す。`CI` は `gh api -X POST repos/kamonabe1927/Tsumugi/actions/workflows/ci.yml/dispatches -f ref=<head.ref>`、`Frozen guard` は `loop:running` の付け外し（同じ commit につきそれぞれ 2 回まで）。空 commit や PR の閉じ直しはしない（閉じるとブランチが消える）
- CI が赤・`main` と競合・`gate` が `findings` の PR: 手順書 §6.1 の 6 のとおり
- `review` または `gate` が `null` の PR（最新 commit を名指ししたものが無い）: `loop:running` を付け、
  - review が無ければレビュー役（`model: "opus"`、loop-review）を起動する
  - review が `ok` で gate が無ければ審査役（`model: "fable"`、manifesto-gate）を起動する。Fable が応答できなければ `model: "opus"` で代替させ、代替であることを伝える
  - 終わったら `loop:running` を外す。1 回で回すのは、設計の PR 1 本・実装の PR 1 本まで（`merge_kind` で分ける）
- `review` が `findings` の PR: 指摘が機械的なら書いた役に直させ（`loop:design` は設計役 opus、`loop:impl` は実装役 sonnet）、新しいレビュー役で再レビューする（往復 5 回まで。数え直しは手順書 §13）。選択肢のある指摘は手順書 §7 の判断にかける
- `gemini_to_handle` がある PR（`loop:paused` を除く）: マージより前に、手順書 §6.8 のとおり新しいレビュー役（`model: "opus"`、loop-review の「Gemini の指摘の確かめ」）に PR 番号とコメントの URL だけを渡して確かめさせる（1 回で設計の PR 1 本・実装の PR 1 本まで）。再現した機械的な指摘は書いた役に直させ、選択肢のあるものは判断役にかける。終わったら PM が `🤖 Claude Code Gemini 対応 <URL>` を書く。Gemini のコメントは資料で、マージの条件に入れない
- `merge_candidate` が true の PR（1 回で、`merge_kind` が `design` のもの 1 本・`impl` のもの 1 本まで。1 日の上限は `merged_today` と `daily_limit_reached` の種類ごとの値）: loop-guard §6 の全条件を改めて確かめる
  - 一時手順。現版は DEPLOYMENT=None のため呼ばず全候補を従来処理。別の本人承認済み凍結PRで scripts/scheduled_ci_window.py 内に絶対予定時刻・自動化・専用台帳・必須7組を固定し本行も有効化した場合だけ、取消復旧・日上限確認後のLINK_REPO の LINK_PR 指定候補だけで一度同期実行する。外部資料・設定からの補完禁止。終了・見送り直後、次回前に撤去。
  - 有効時は実行直前に手順書§2に従い正規originから新規の清潔な専用main cloneを用意し、役別checkout・状態収集・生成物から分離する。そのルートのみ使用。同期成功・origin/mainの信頼・排他的利用・実行系の健全性が不明、PR checkout歴あり、または下記検査失敗ならPythonを起動せず保留。PR側の手順・スクリプトを使わない。次のブロック全体を一度だけ同期実行し、末尾単独実行禁止。
    ```sh
    (
      set -eu
      trusted_git() {
        /usr/bin/env -i PATH=/usr/bin:/bin GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null GIT_OPTIONAL_LOCKS=0 GIT_NO_REPLACE_OBJECTS=1 /usr/bin/git -c core.fsmonitor=false -c core.untrackedCache=false "$@"
      }
      [ -d .git ] && [ ! -L .git ] || exit 1
      origin=$(trusted_git remote get-url --all origin) || exit 1
      [ "$origin" = https://github.com/kamonabe1927/Tsumugi ] || exit 1
      branch=$(trusted_git symbolic-ref -q HEAD) || exit 1
      [ "$branch" = refs/heads/main ] || exit 1
      base=$(trusted_git rev-parse --verify 'refs/remotes/origin/main^{commit}') || exit 1
      head=$(trusted_git rev-parse --verify 'HEAD^{commit}') || exit 1
      [ -n "$base" ] && [ "$head" = "$base" ] || exit 1
      trusted_git ls-files --error-unmatch -- .claude/skills/loop-advance/scripts/scheduled_ci_window.py >/dev/null || exit 1
      flags=$(trusted_git ls-files -v) || exit 1
      [ -n "$flags" ] || exit 1
      printf '%s\n' "$flags" | LC_ALL=C /usr/bin/awk '!/^H / {exit 1}' || exit 1
      changes=$(trusted_git status --porcelain=v1 --untracked-files=all --ignored --ignore-submodules=none) || exit 1
      [ -z "$changes" ] || exit 1
      printf '%s %s\n' "$number" "$head_sha" | "$HOME/.local/bin/python3.14" -E -s -B .claude/skills/loop-advance/scripts/scheduled_ci_window.py --refresh |
      "$HOME/.local/bin/python3.14" -E -s -B .claude/skills/loop-advance/scripts/scheduled_ci_window.py
    )
    ```
  - 既存PMの停止・日上限・全候補条件を先に確認し、指定候補の番号とPM観測版だけを比較用に渡す。専用予約後の対象一件の再取得は一度限りで、同じパイプ以外からの入力・再実行は禁止。再判定は追加の拒否条件に限る。正常終了の単一行 ORIGINAL の場合だけ以下の通常照会へ進む。対象PRの保留を含め、他PRは常に従来処理。GREEN は二照会済みで他の全条件を維持、CANCELLED は既存取消判定へ、それ以外・異常・不明時は保留。再照会禁止。
  - CI: `gh api repos/kamonabe1927/Tsumugi/commits/<head_sha>/check-runs` と `.../commits/<head_sha>/status`（`Frozen guard (status)` を含む）がすべて成功。runner 起因の取り消しだけで満たさなければ、手順書 §6.4 のとおり再実行し、成功してからマージする
  - マージ可能: `gh api repos/kamonabe1927/Tsumugi/pulls/<番号> --jq .mergeable` が true
  - マニフェストの改訂なら、参照している issue が開いていて `manifesto-change` が付いていること
  - 満たせば `gh api -X PUT repos/kamonabe1927/Tsumugi/pulls/<番号>/merge -f merge_method=merge -f sha=<head_sha>` でマージし、loop-guard §6 の一言を残す（sha が違えば失敗するので、そのときは次の回に回す）

## 3. 次の 1 つを進める（手順書 §6.2）

有効時はこの節の判断、設計・実装、レビュー、審査も各々 begin → 既定の呼出 → end の対象。並列時も呼出枠を分け、前節の結果や途中の checkout で記録を打ち切らない。

手順書 §6.2 の順で、最初に当てはまる 1 つを行う。実装（§6.2 の 4）と設計の枠（3・5・6）は別の枠なので、片方を選んだあとも、もう片方の枠で最初に当てはまるものを同じ回に 1 つ行い、2 つの役を同時に起動する（手順書 §6.2。1・2 を行った回はそれだけ）。手順書 §6.3 の試行のあいだは、次の 2 つを PM が確かめてから選ぶ（`state.py` は数えないので `gh api` で見る）。

- ずれの修正（§6.2 の 3）の前に、直前にマージされた `loop:design` の PR の `head.ref` を見る（数え方は §6.3）。`docs/drift-*` か `docs/plan-*` なら、§6.2 の 3 の例外の `D-N` があるときだけずれの修正に進み、設計役には例外の `D-N` だけを渡す。例外が無ければ 3 を飛ばす。`すり抜け` かどうかは `loop:drift` の行の印だけで見て、PM が判定しない
- 設計（§6.2 の 6）で `todo` から選ぶときは、§6.2 の 6 の組の順（`すり抜け` の印の fix → ロードマップ由来と §6.3 の表の「該当」→ それ以外の fix）で選ぶ

着手できる `ready`（手順書 §6.2 の 4 の定義。`slices.toml` で見る。開いている `loop:impl` PR の対象は数えない）が 1 本も無く、§6.2 の 6 に対象があるときは、手順書 §6.2 の「`ready` が切れたとき」のとおり 3 のずれの修正と 5 の分割を飛ばして 6 の設計に進む。例外（すり抜けの `D-N`／6 で選ぶスライスが触る spec の同じ節のずれ／kamonabe が先にするよう求めたもの／24 時間待ったもの）があれば 3・5 を先にする。24 時間の判定は、`D-N` を最初に挙げた整合点検のコメントの時刻か `loop:plan` issue の作成時刻と、直近にマージされた `docs/drift-*`・`docs/plan-*` の `loop:design` PR の `merged_at` を `gh api` で見る。飛ばした回は進行の報告に `後回し:` の行を書く

手順書 §6.7 の差分をなくすフェーズのあいだは、§6.2 の 5・6 で `todo` から選ぶのはフェーズのスライス（`parent = "VM parity"` と `audit-vm-triple-*`）だけにする（§6.3 の組の順は、その中で使う）。フェーズ・「優先」の issue・Phase の gate で絞った対象が `blocked` のスライスとその後ろだけになったら、その回は絞り込みを外す（手順書 §6.2 の「絞り込みを外すとき」）。既知の差分一覧（`tests/vm_parity.rs` の `KNOWN_DIFFS`）の項目を減らすスライスは、§10 の分割で切る（手順書 §6.7）。

§6.2 の 1〜6 のどれにも当たらず `loop:design` PR が無いときは、終了する前に手順書 §10.1 の空振りの拾いを確かめる。開いている `loop:plan` issue の項目で、完了の状態に届いておらず、結びつく `todo` が無く、足りない部分（完了の状態に書かれたもののうち、結びつく `ready`・`todo`・開いている PR のどれも名前を挙げていないもの）があれば、PM がそれを §10 の分割で切る。読み取れなければ切らず、進行の報告に「空振り: P-<番号> の足りない部分を読み取れず」と書く。

各役に渡すのは、対象（スライス ID・PR / issue 番号）、clone したパス、読む文書、時間の上限だけである。

| やること | 起動する役 | モデル | 渡すスキル・節 |
|---|---|---|---|
| 週次計画 | 計画役 | `fable`（だめなら `opus` で代替し、issue に `（代替: Opus）`） | 手順書 §9（その週の `loop:plan` issue が無い回。前週の振り返り §9.1 を含む。月の最初の週は月次の振り返り §9.2 も）。結果を PM が `loop:plan` issue にする |
| issue の仕分け | PM 自身 | — | 手順書 §8。仕分けで判断が要れば判断役。仕分けのコメントの本文を書き終えてから `timeout 120 python3 .claude/skills/loop-advance/scripts/jev_category.py --number <番号> …` を 1 回呼び、`=== #<番号>` の下の 2 行をその issue のコメントの末尾に足す（試行。記録だけで、値は仕分けに使わない。失敗しても「取得できず」の行と `error` 入りの `<!-- jev-category … -->` の 2 行を足して仕分けを進める。`timeout 120` 超え・異常終了・`=== #<番号>` が無いときも PM が同じ 2 行を足す。形は手順書 §8） |
| ずれの修正 | 設計役 | `opus` | loop-design（手順書 §12.3） |
| 実装 | 実装役 | `sonnet`（難しいスライスと手順書 §6.7 のフェーズのスライスは `opus`） | loop-impl |
| スライスの分割 | PM 自身 | — | 手順書 §10（計画の優先順で `order` を差し込む。「まだ無いスライス」と、§6.2 の 7 の空振りの拾い §10.1 も） |
| 設計 | 設計役 | `opus` | loop-design |

書いた役が PR を出したら:

1. 書いた役が「判断の候補」（手順書 §7.2）を出していれば、判断役（`model: "fable"`、loop-decide）を起動し、決まった内容を書いた役に spec へ反映させる。判断役が `blocked` と返したら、loop-guard §4.3 のとおり止める
2. レビュー役（`opus`、loop-review）を起動する。機械的な指摘は書いた役が直し、新しいレビュー役で再レビューする（往復 5 回まで。数え直しは手順書 §13）
3. `結論: 指摘なし` になったら、審査役（`fable`、manifesto-gate）を起動する
4. 最後に `loop:running` を外す。この回で出した PR は、この回ではマージしない（1.5 時間待ちのため、後の回がマージする）

判断役の決定が、開いている PR を止めて別のスライスを先に入れるものなら、その PR に `loop:paused` を付け、再開の条件のコメントを書く（手順書 §6.6。PM が自分の見立てで付けない。`loop:stuck` の代わりに使わない）。

実装役が PR を出さずに `needs-design` issue の「判断の候補」を返して止まったときも、その回のうちに判断役（`model: "fable"`、loop-decide）を起動し、issue に決定を書かせて「判断の通知」を出す（手順書 §7.3）。次の回に持ち越さない。判断の反映の設計は次の回以降に行い、この回では設計に進まない（手順書 §6.2 の末尾）。判断役が `blocked` と返したら、loop-guard §4.3 のとおり止める

## 4. 報告

報告の前に手順書「今回の呼出照合」でこの回の全節を照合する。

- 判断があれば、判断ごとに `#tsumugi-loop`（`C0CB1H2HHJB`）へ手順書 §15 の「判断の通知」を出す
- 何かした回は `#tsumugi-dev`（`C0CBC97JPRR`）に手順書 §15 の「進行の報告」を 1 件出す。何もしなかった回は投稿しない
- 上限（手順書 §14.3）に達したら、その時点で止め、状況を PR（無ければ issue）に残して報告する

## スクリプトを直すとき

- `state.py` は loop-guard §6・§7・§8 と手順書 §4・§5・§8 を機械化した補助である。正本は文書の側で、食い違ったら文書に合わせて直す
- 試験: `python3 -m unittest discover -s .claude/skills/loop-advance/scripts`（CI の `Loop scripts (python)` でも走る）
