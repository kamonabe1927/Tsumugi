[English](CONTRIBUTING.md) | **日本語**

# コントリビューションガイド

Tsumugi への貢献に興味を持ってくれてありがとう。このドキュメントは、変更を提案するときに知っておくべき原則・手順・検証をまとめる。

Tsumugi は教育・実験用途の **alpha 版**であり、言語仕様・組み込みAPI・CLI の後方互換性は保証していない。この段階では、設計の一貫性と検証の再現性を特に重視する。

## はじめに: 設計ドキュメントが正本

Tsumugi では **`docs/` の設計ドキュメントが正本**であり、実装はそれに従う。

- 実装を変える前に、`docs/` の該当仕様を確認する
- 仕様の変更を伴う変更では、コードと同じ PR でドキュメントも更新する
- 迷ったら次を参照する
  - [Tsumugi Manifesto](docs/manifesto.md) — 価値基準・設計原則・非目標
  - [設計ドキュメント](docs/design.md) — 現行実装のアーキテクチャ
  - [言語仕様](docs/language-spec.md) — 現行実装の観測仕様（規範）
  - [ロードマップ](docs/roadmap.md) — 項目の状態・進捗
  - 各 spec 冒頭の逸脱一覧 — 目標仕様に対する現在の逸脱・未実装範囲（tree-walk と VM の差を含む。[ドキュメント運用ガイド](docs/documentation-guide.md)「逸脱一覧の持ち方」）

ホストの安定性を実行速度より優先する、というマニフェストの原則を全体の指針とする。

## 開発環境

- 言語: Rust（edition 2024）。MSRV は `Cargo.toml` の `rust-version` を参照する（意図せず上げる変更は禁止）
- ベンチ: Criterion 0.8（`benches/interpreter.rs`）

```bash
# ビルド
cargo build

# ファイル実行（ツリーウォーク）
cargo run -- examples/hello.tsg

# バイトコードVMモードで実行
cargo run -- --vm examples/hello.tsg

# REPL
cargo run
```

## 変更を出すまでの流れ

Git 運用は次のとおり。`main` は保護されており、直接 push はできない。

```bash
# 1. main を最新化
git checkout main && git pull

# 2. ブランチを切る（prefix は下記のコミット種別に準じる。エージェントの作業ブランチ claude/… は例外）
git checkout -b <prefix>/<短い説明>

# 3. 変更してコミット
git add <files>
git commit -m "<type>: <summary>"

# 4. push して PR を作成
git push -u origin <ブランチ名>
```

### コミットメッセージ規約

| prefix | 用途 |
|---|---|
| `feat:` | 新機能 |
| `fix:` | バグ修正 |
| `refactor:` | リファクタリング |
| `test:` | テストだけの変更 |
| `docs:` | ドキュメント変更 |
| `style:` | フォーマット修正（機能変更なし） |
| `ci:` | CI/CD 設定変更 |
| `deps:` | 依存関係更新 |

### GitHub アカウントの使い分け（メンテナの手元）

Tsumugi では、GitHub アカウントを次のように使い分ける。

| アカウント | 位置付け | 使う場所 |
|---|---|---|
| `kamonabe1927`（user id `19951033`） | kamonabe 本人 | ブラウザだけ。指示・`判断:`・`保留:` などの書き込み、マージの承認 |
| `kamonabe1927-stack`（user id `348768222`） | システム処理用 | CLI のすべて。定時実行のループに加え、対話で頼まれたエージェントの commit・push・PR・コメントも含む |

kamonabe は Tsumugi のコードを自分で書かないので、CLI から kamonabe1927 名義で書き込むことはない。
この使い分けにより、ループの守り（[loop-guard](docs/loop-guard.md) §2）の「kamonabe の書き込みだけを指示にする」を、書き込んだアカウントの user id（kamonabe は `19951033`）だけで見分けられる。login では見分けない。
CLI から kamonabe1927 名義で書き込むと、エージェントの書き込みが指示として読まれうるので避ける。

手元の clone では、次のように設定する（ほかのリポジトリは kamonabe1927 のまま）。

```bash
# stack の gh 設定を別のディレクトリに置く（ブラウザは stack でログインしておく）
GH_CONFIG_DIR=~/.config/gh-stack gh auth login --hostname github.com --git-protocol https --web -s workflow

# この clone の git を stack にする（worktree も引き継ぐ）
git remote set-url origin https://github.com/kamonabe1927/Tsumugi.git
git config --local --replace-all credential.https://github.com.helper ""
git config --local --add credential.https://github.com.helper '!GH_CONFIG_DIR="$HOME/.config/gh-stack" gh auth git-credential'
git config --local user.name kamonabe1927-stack
git config --local user.email 348768222+kamonabe1927-stack@users.noreply.github.com
```

- `gh` は、この clone の中でだけ `GH_CONFIG_DIR=~/.config/gh-stack` が効くようにする。Claude Code は `.claude/settings.local.json`（commit しない）の `env` に書き、シェルは clone の中に入ったときだけ設定する（zsh の `chpwd` フックなど）。
- 確かめ方: clone の中で `gh api user --jq .login` と `printf 'protocol=https\nhost=github.com\n\n' | git credential fill` の `username` が、どちらも `kamonabe1927-stack` になること。
- 空の `credential.https://github.com.helper` は、macOS の keychain などの既定のヘルパーを外すためのものである。外さないと、keychain の資格情報で push されることがある。

## 検証（変更後は必ず実行）

CI と同じゲートをローカルでも通してから PR を出す。Rust だけの変更では次の 3 つで足りる。

```bash
cargo fmt --check                              # フォーマット（ローカル整形は cargo fmt）
cargo clippy --all-targets --all-features -- -D warnings   # lint。warning もエラー扱い
cargo test                                     # テスト
```

ループのスクリプト（`.claude/skills/loop-advance/scripts`・`.github/scripts`）を変えたときは、CI の `loop-scripts` ジョブと同じ unit test も走らせる。ループのスクリプトは Python 3.11 以上で動かす（`tomllib` を使うため）。

```bash
python3 -m unittest discover -s .claude/skills/loop-advance/scripts -v
python3 -m unittest discover -s .github/scripts -v
```

補足:

- Claude Code で作業するときは、`git push` の直前にフック（`.claude/settings.json` → `.github/scripts/pre_push_hook.py`）が走る。main への push を止め、Rust の差分があれば `cargo fmt --check` と clippy を先に通す。落ちたら push は止まる。`cargo test` はフックでは走らないので、上のとおり自分で走らせる
- CI の clippy は `--all-targets --all-features` を付けてテストやベンチも含めて検査する。上記のとおりローカルでも同じフラグで実行すると CI との差分が出にくい
- CI の test は `cargo test --all-features --locked` を実行する。`--locked` は `Cargo.lock` の変更を許さないため、依存を更新した場合は lock も併せてコミットする
- CI には MSRV（`Cargo.toml` の `rust-version`、現状 Rust 1.97）での退行を検出する `msrv` ジョブがある。MSRV を意図せず上げる依存更新は避ける
- 資源の限られた環境では並列度を抑える: `cargo test -j 1 -- --test-threads=1`
- カバレッジは CI で `cargo llvm-cov` を実行する（ローカル必須ではない）
- テストは ubuntu / macos / windows のマトリクスで CI 実行される。パス区切り・改行など OS 依存の挙動に注意する

## 2つの実行系（tree-walk / VM）

Tsumugi は Lexer・Parser・AST を共有し、2つの実行系を持つ。

- デフォルト: ツリーウォーク評価器（**規範 backend**）
- `--vm`: バイトコードコンパイラ + スタック VM（実験的 backend、デフォルトとの既知の差異あり）

言語の挙動・課金・監査を変える変更は、**tree-walk と VM の両方を同じ PR で直し、両方で確認する**。片方だけを変える PR は出さない（2026-11-25 から。[手順書](docs/loop-runbook.md) §14.1）。両者の既知の差は、各 spec 冒頭の逸脱一覧に記録する。

## テスト方針

- 新機能・バグ修正には統合テスト（`tests/`）またはユニットテストを添える
- fixture ベースのテストは `tests/fixtures/` に `.tsg` と期待出力を置き、`fixture_tests!` へ宣言すると tree-walk 版 / VM 版の両方が生成される
- テスト構成の詳細は [README](README.ja.md) の「テスト」節と `docs/design.md` を参照する

## セキュリティ

脆弱性の報告は Issue ではなく Private Vulnerability Reporting を使う。詳細と保証境界は [SECURITY.ja.md](SECURITY.ja.md) を参照する。

## PR チェックリスト

PR を出す前に次を確認する（PR テンプレートにも同じ項目がある）。

- [ ] `cargo fmt --check` / `cargo clippy --all-targets --all-features -- -D warnings` / `cargo test` が通る
- [ ] 言語挙動を変える場合、tree-walk と VM の両方で確認した
- [ ] 仕様変更を伴う場合、`docs/` の該当ドキュメントを更新した
- [ ] 新機能・バグ修正にテストを添えた
