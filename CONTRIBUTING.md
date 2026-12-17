**English** | [日本語](CONTRIBUTING.ja.md)

# Contribution Guide

Thank you for your interest in contributing to Tsumugi. This document summarizes the principles, workflow, and verification you should know when proposing a change.

Tsumugi is an **alpha** release for educational and experimental use, and backward compatibility of the language specification, embedding API, and CLI is not guaranteed. At this stage, we place particular emphasis on design consistency and reproducible verification.

## First: the design documents are the source of truth

In Tsumugi, **the design documents under `docs/` are the source of truth**, and the implementation follows them.

- Before changing the implementation, check the relevant spec under `docs/`
- For changes that alter a spec, update the documentation in the same PR as the code
- When in doubt, refer to the following (the documents below are in Japanese):
  - [Tsumugi Manifesto](docs/manifesto.md) — values, design principles, non-goals
  - [Design document](docs/design.md) — architecture of the current implementation
  - [Language specification](docs/language-spec.md) — observed spec of the current implementation (normative)
  - [Roadmap](docs/roadmap.md) — status and progress of items
  - The deviation list at the top of each spec — current deviations and unimplemented ranges against the target spec, including differences between tree-walk and the VM (see "逸脱一覧の持ち方" in the [documentation guide](docs/documentation-guide.md))

Let the manifesto principle "prioritize host stability over execution speed" guide the whole effort.

## Development environment

- Language: Rust (edition 2024). For the MSRV, refer to `rust-version` in `Cargo.toml` (do not raise it unintentionally)
- Benchmarks: Criterion 0.8 (`benches/interpreter.rs`)

```bash
# Build
cargo build

# Run a file (tree-walk)
cargo run -- examples/hello.tsg

# Run in bytecode VM mode
cargo run -- --vm examples/hello.tsg

# REPL
cargo run
```

## Workflow up to submitting a change

The Git workflow is as follows. `main` is protected and cannot be pushed to directly.

```bash
# 1. Update main
git checkout main && git pull

# 2. Create a branch (the prefix follows the commit types below; agent working branches claude/… are an exception)
git checkout -b <prefix>/<short-description>

# 3. Make changes and commit
git add <files>
git commit -m "<type>: <summary>"

# 4. Push and open a PR
git push -u origin <branch-name>
```

### Commit message convention

| prefix | Use |
|---|---|
| `feat:` | New feature |
| `fix:` | Bug fix |
| `refactor:` | Refactoring |
| `test:` | Test-only change |
| `docs:` | Documentation change |
| `style:` | Formatting only (no behavior change) |
| `ci:` | CI/CD configuration change |
| `deps:` | Dependency update |

### GitHub accounts (maintainer's machine)

Tsumugi uses GitHub accounts as follows.

| Account | Role | Where |
|---|---|---|
| `kamonabe1927` (user id `19951033`) | kamonabe in person | Browser only: instructions, `判断:`, `保留:` and other comments, approving merges |
| `kamonabe1927-stack` (user id `348768222`) | System account | Everything on the CLI: the scheduled loop, and also commits, pushes, PRs and comments by agents working interactively |

kamonabe does not write Tsumugi code personally, so nothing is written from the CLI as kamonabe1927.
This lets the loop's guard ([loop-guard](docs/loop-guard.md) §2, "only kamonabe's writes are instructions") tell writes apart by the writing account's user id alone (kamonabe is `19951033`), not by login.
Writing from the CLI as kamonabe1927 is avoided, because an agent's write could then be read as an instruction.

Configure the local clone as follows (other repositories stay on kamonabe1927).

```bash
# Keep the stack account's gh config in its own directory (log in to the browser as stack first)
GH_CONFIG_DIR=~/.config/gh-stack gh auth login --hostname github.com --git-protocol https --web -s workflow

# Make git in this clone use stack (worktrees inherit it)
git remote set-url origin https://github.com/kamonabe1927/Tsumugi.git
git config --local --replace-all credential.https://github.com.helper ""
git config --local --add credential.https://github.com.helper '!GH_CONFIG_DIR="$HOME/.config/gh-stack" gh auth git-credential'
git config --local user.name kamonabe1927-stack
git config --local user.email 348768222+kamonabe1927-stack@users.noreply.github.com
```

- Make `GH_CONFIG_DIR=~/.config/gh-stack` apply to `gh` only inside this clone: for Claude Code, in the `env` of `.claude/settings.local.json` (not committed); for the shell, set it only while inside the clone (for example with a zsh `chpwd` hook).
- To check: inside the clone, `gh api user --jq .login` and the `username` from `printf 'protocol=https\nhost=github.com\n\n' | git credential fill` are both `kamonabe1927-stack`.
- The empty `credential.https://github.com.helper` drops default helpers such as the macOS keychain. Without it, a push may use the keychain's credentials.

## Verification (always run after changes)

Pass the same gates as CI locally before opening a PR. For Rust-only changes, these three are enough.

```bash
cargo fmt --check                              # Formatting (use cargo fmt to format locally)
cargo clippy --all-targets --all-features -- -D warnings   # Lint; warnings are treated as errors
cargo test                                     # Tests
```

When you change the loop scripts (`.claude/skills/loop-advance/scripts`, `.github/scripts`), also run the same unit tests as CI's `loop-scripts` job. The loop scripts require Python 3.11 or later (they use `tomllib`).

```bash
python3 -m unittest discover -s .claude/skills/loop-advance/scripts -v
python3 -m unittest discover -s .github/scripts -v
```

Notes:

- When working with Claude Code, a hook runs right before `git push` (`.claude/settings.json` → `.github/scripts/pre_push_hook.py`). It blocks pushes to main and, if there is a Rust diff, runs `cargo fmt --check` and clippy first; if they fail, the push is stopped. The hook does not run `cargo test`, so run it yourself as shown above
- CI's clippy runs with `--all-targets --all-features`, so it also checks tests and benches. Running the same flags locally, as shown above, minimizes differences from CI
- CI's test runs `cargo test --all-features --locked`. `--locked` forbids changes to `Cargo.lock`, so when you update a dependency, commit the updated lock file as well
- CI has an `msrv` job that detects regressions against the MSRV (`rust-version` in `Cargo.toml`, currently Rust 1.97). Avoid dependency updates that unintentionally raise the MSRV
- In resource-constrained environments, reduce parallelism: `cargo test -j 1 -- --test-threads=1`
- Coverage is run in CI via `cargo llvm-cov` (not required locally)
- Tests run in CI on an ubuntu / macos / windows matrix. Watch out for OS-dependent behavior such as path separators and line endings

## The two engines (tree-walk / VM)

Tsumugi shares the Lexer, Parser, and AST, and has two execution engines.

- Default: tree-walk evaluator (**normative backend**)
- `--vm`: bytecode compiler + stack VM (experimental backend; known differences from the default are in the deviation lists)

For changes that alter language behavior, charging, or audit, **fix both tree-walk and the VM in the same PR and verify on both**. Do not open a PR that changes only one of them (since 2026-11-25; [runbook](docs/loop-runbook.md) §14.1, Japanese). Known differences between them are recorded in the deviation list at the top of each spec.

## Testing policy

- Add an integration test (`tests/`) or a unit test to new features and bug fixes
- For fixture-based tests, place a `.tsg` file and its expected output under `tests/fixtures/` and declare it with `fixture_tests!`; both the tree-walk and VM versions are generated
- For details on the test layout, see the "テスト" (Tests) section of the [Japanese README](README.ja.md) and `docs/design.md`

## Security

Report vulnerabilities via Private Vulnerability Reporting, not issues. For details and the assurance boundary, see [SECURITY.md](SECURITY.md).

## PR checklist

Confirm the following before opening a PR (the PR template has the same items).

- [ ] `cargo fmt --check` / `cargo clippy --all-targets --all-features -- -D warnings` / `cargo test` pass
- [ ] For changes that alter language behavior, verified on both tree-walk and the VM
- [ ] For changes involving a spec change, updated the relevant document under `docs/`
- [ ] Added tests for new features and bug fixes
