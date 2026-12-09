//! ランダムな入力に対する頑健性テスト（依存を足さない固定シードの fuzz）。
//!
//! 手で書いたケースでは届かない入力でも、処理系が次を守ることを確かめる。
//!
//! - lexer・parser・compiler・評価器・VM のどこでも panic しない（host を落とさない。
//!   threat-model TM-AT-07・TM-AT-15）
//! - fuel の上限の中で必ず止まる（無限ループや無限再帰でも、予算超過のエラーで止まる）
//! - tree-walk と VM で、パースの成否、実行の成否、エラーの kind・message・line、
//!   stdout の内容が一致する（TM-AT-17。tree が規範で、差は VM 側の問題として扱う）
//!
//! 入力は 3 種類を作る。
//!
//! 1. 文法どおりのプログラム: 文と式を文法に沿ってランダムに組み立てる。実行時の型・範囲・
//!    予算のエラーや、capability の拒否（stdout 以外は grant しない）は起きてよく、両 engine で比べる
//! 2. token の列: 予約語・演算子・リテラル・括弧・改行を固定の表からランダムに並べる
//! 3. fixture の変異: `tests/fixtures/*.tsg` の正常系を、文字の削除・複製・token の挿入で崩す
//!
//! 乱数は自前の xorshift64 で、環境変数 `TSUMUGI_FUZZ_SEED` が無いときのシードはテストごとの
//! 固定値なので毎回同じ入力になる（CI はこちら）。`TSUMUGI_FUZZ_SEED`（10 進、または `0x` で始まる
//! 16 進の `u64`）があるときは、その値とテストごとの固定値の排他的論理和を各テストのシードにする
//! （朝の点検がその日の日付で走らせる。verification-release-operations §5.4）。値が読めないときは
//! 固定シードに戻さず、理由を出してテストを失敗させる。失敗したときはメッセージの先頭に
//! `seed=<元のシード、無ければ fixed> test=<テスト名> case=<ラベル>` を、続けて入力を出すので、
//! そのまま再現できる。
//!
//! 見つかった失敗の入力は `REGRESSION_CASES` の表に文字列で残す（生成器を変えるとシードと
//! ケース番号からは作り直せないため）。期待は「一致」か「既知の失敗」で、既知の失敗は今も同じ形で
//! 起きることを確かめ、直って一致するようになったらテストを落とす。host を落とす abort は
//! 表で受けられないので、`#[ignore]` のテストにして逸脱一覧の行から指す。
//! 外部への作用を避けるため、capability は stdout（メモリへの書き込み）だけを与え、
//! `import` を含む入力は使わない。

use std::num::NonZeroU128;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::{Arc, Mutex};

use tsumugi::budget::BudgetConfig;
use tsumugi::capability::{CapabilitySet, Output};
use tsumugi::compiler::Compiler;
use tsumugi::error::TsumugiError;
use tsumugi::eval::Evaluator;
use tsumugi::lexer::Lexer;
use tsumugi::parser::Parser;
use tsumugi::vm::Vm;

/// 1 ケースあたりの fuel。無限ループもこの範囲で予算超過になる。
const FUEL: u64 = 20_000;
/// collection 要素数の上限。
const MAX_ELEMENTS: u64 = 10_000;
/// token の列のケース数。
const TOKEN_CASES: usize = 400;
/// 文法どおりのプログラムのケース数。
const PROGRAM_CASES: usize = 600;
/// fixture 1 つあたりの変異の数。
const MUTATIONS_PER_FIXTURE: usize = 8;

/// `TSUMUGI_FUZZ_SEED` が無いときの、テストごとの固定シード。
/// 環境変数があるときは、これと元のシードの排他的論理和を使う。生成器を広げても変えない。
const PROGRAM_SEED: u64 = 0x5052_4F47_5241_4D53;
const TOKEN_SEED: u64 = 0x5453_554D_5547_4931;
const FIXTURE_SEED: u64 = 0x4649_5854_5552_4553;

/// xorshift64。
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

/// 頑健性テストのシードを渡す環境変数。
const SEED_ENV: &str = "TSUMUGI_FUZZ_SEED";

/// `TSUMUGI_FUZZ_SEED` の文字列を `u64` にする。10 進、または `0x` で始まる 16 進。
fn parse_seed(text: &str) -> Result<u64, String> {
    let parsed = match text.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => text.parse::<u64>(),
    };
    parsed.map_err(|e| {
        format!(
            "{SEED_ENV}={text:?} を u64（10 進、または 0x で始まる 16 進）として読めません: {e}"
        )
    })
}

/// 元のシード（環境変数の文字列。無ければ `None`）とテストごとの固定値から、
/// そのテストのシードと、失敗メッセージ用の元のシードの表記を決める。
fn resolve_seed(env: Option<&str>, fixed: u64) -> Result<(u64, String), String> {
    match env {
        None => Ok((fixed, "fixed".to_owned())),
        Some(text) => {
            let base = parse_seed(text)?;
            Ok((base ^ fixed, base.to_string()))
        }
    }
}

/// テスト 1 つ分のシードと、失敗メッセージの先頭に付ける表記。
struct SeedContext {
    seed: u64,
    base: String,
    test: &'static str,
}

impl SeedContext {
    /// 環境変数を読む。読めない値は固定シードに戻さず、理由を出して失敗する。
    fn from_env(test: &'static str, fixed: u64) -> Self {
        let env = match std::env::var(SEED_ENV) {
            Ok(text) => Some(text),
            Err(std::env::VarError::NotPresent) => None,
            Err(std::env::VarError::NotUnicode(raw)) => {
                panic!("test={test}: {SEED_ENV}={raw:?} が UTF-8 でありません")
            }
        };
        match resolve_seed(env.as_deref(), fixed) {
            Ok((seed, base)) => Self { seed, base, test },
            Err(reason) => panic!("test={test}: {reason}"),
        }
    }

    fn rng(&self) -> Rng {
        Rng::new(self.seed)
    }

    /// 失敗メッセージの先頭に付けるラベル。
    fn label(&self, case: &str) -> String {
        format!("seed={} test={} case={case}", self.base, self.test)
    }
}

/// token の列に使う表。`import` と、外部に作用する組み込み関数の名前は入れない。
const TOKENS: &[&str] = &[
    "let",
    "fn",
    "if",
    "elif",
    "else",
    "end",
    "while",
    "for",
    "in",
    "break",
    "continue",
    "return",
    "try",
    "catch",
    "and",
    "or",
    "not",
    "true",
    "false",
    "null",
    "=",
    "==",
    "!=",
    "<",
    ">",
    "<=",
    ">=",
    "+",
    "-",
    "*",
    "/",
    "%",
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    ",",
    ":",
    "\n",
    "\n",
    "\n",
    "a",
    "b",
    "f",
    "g",
    "xs",
    "d",
    "e",
    "0",
    "1",
    "2",
    "-1",
    "9223372036854775807",
    "1.5",
    "0.0",
    "\"s\"",
    "\"\"",
    "f\"{a}\"",
    "print",
    "len",
    "push",
    "str",
    "map",
    "x",
    "#c",
];

fn token_soup(rng: &mut Rng) -> String {
    let count = 1 + rng.below(40);
    let mut out = String::new();
    for _ in 0..count {
        out.push_str(rng.pick(TOKENS));
        out.push(' ');
    }
    out
}

/// 変数名の表。プログラムの先頭で全部宣言するので、未定義の名前のエラーばかりにはならない。
const VARS: &[&str] = &["a", "b", "c", "xs", "d", "s"];

/// 外部に作用しない組み込み関数と引数の数。
const PURE_BUILTINS: &[(&str, usize)] = &[
    ("len", 1),
    ("push", 2),
    ("pop", 1),
    ("keys", 1),
    ("values", 1),
    ("type", 1),
    ("slice", 3),
    ("contains", 2),
    ("has_key", 2),
    ("split", 2),
    ("join", 2),
    ("to_int", 1),
    ("to_str", 1),
    ("to_float", 1),
    ("range", 2),
    ("trim", 1),
    ("upper", 1),
    ("replace", 3),
    ("abs", 1),
    ("min", 2),
    ("max", 2),
    ("sort", 1),
    ("reverse", 1),
    ("floor", 1),
    ("round", 1),
    ("map", 2),
    ("filter", 2),
    ("each", 2),
    ("lower", 1),
    ("starts_with", 2),
    ("ends_with", 2),
    ("ceil", 1),
    ("format_time", 2),
    ("path_join", 2),
];

/// capability が要る組み込み関数。stdout 以外は grant しないので、拒否されることを両 engine で比べる。
const DENIED_CALLS: &[&str] = &[
    "read_file(\"x.txt\")",
    "write_file(\"x.txt\", \"y\")",
    "env(\"HOME\")",
    "now()",
    "list_dir(\".\")",
    "input()",
    "exit(1)",
    "append_file(\"x.txt\", \"y\")",
    "read_lines(\"x.txt\")",
    "file_size(\"x.txt\")",
    "is_dir(\"x\")",
    "is_file(\"x.txt\")",
    "path_exists(\"x.txt\")",
    "mkdir(\"x\")",
    "remove(\"x.txt\")",
    "remove_dir(\"x\")",
    "remove_tree(\"x\")",
    "rename(\"x.txt\", \"y.txt\")",
];

/// どちらの表にも置かない builtin と、その理由。
const EXCLUDED_BUILTINS: &[(&str, &str)] = &[
    (
        "print",
        "文の `print(...)` として生成器が別の形で出す（式として呼ぶ形は作らない）",
    ),
    (
        "args",
        "capability が要らず、stdout だけの grant でも拒否にならない（入力に依らない値を返すだけで、生成器に足しても得るものが無い）",
    ),
];

const INT_LITERALS: &[&str] = &[
    "0",
    "1",
    "2",
    "3",
    "-1",
    "10",
    "255",
    "9223372036854775807",
    "-9223372036854775807",
];

/// 文法どおりのプログラムを作る生成器。実行時の型・範囲・予算のエラーは起きてよい。
struct ProgramGen<'r> {
    rng: &'r mut Rng,
    out: String,
    /// ループの中か（break / continue をここで出す。たまにループの外にも出す）
    loop_depth: usize,
    /// 関数の中か（return は関数の中でだけ出す。外はパースエラーになるため）
    fn_depth: usize,
}

impl<'r> ProgramGen<'r> {
    fn new(rng: &'r mut Rng) -> Self {
        Self {
            rng,
            out: String::new(),
            loop_depth: 0,
            fn_depth: 0,
        }
    }

    fn program(mut self) -> String {
        self.out.push_str(
            "let a = 1\nlet b = 2\nlet c = \"t\"\nlet xs = [1, 2, 3]\nlet d = {\"k\": 1}\nlet s = \"abc\"\n",
        );
        self.out
            .push_str("fn f(p)\n  return p\nend\nfn g(p, q)\n  return p + q\nend\n");
        // closure を返す関数 mk と、外側の変数 a を capture したまま後で呼ぶ closure k。
        self.out
            .push_str("fn mk(p)\n  return fn(q) p + q end\nend\nlet k = fn(q) q + a end\n");
        let count = 1 + self.rng.below(10);
        for _ in 0..count {
            // 実行時エラーで最初の文だけで止まらないよう、半分の文は try で包み、
            // catch したエラー値を出力して比べる。
            if self.rng.below(2) == 0 {
                self.out.push_str("try\n");
                self.stmt(1, 0);
                self.out.push_str("catch e\n  print(e)\nend\n");
            } else {
                self.stmt(0, 0);
            }
        }
        self.out
    }

    fn indent(&mut self, level: usize) {
        for _ in 0..level {
            self.out.push_str("  ");
        }
    }

    fn block(&mut self, level: usize, depth: usize) {
        let count = 1 + self.rng.below(3);
        for _ in 0..count {
            self.stmt(level, depth + 1);
        }
    }

    fn stmt(&mut self, level: usize, depth: usize) {
        self.indent(level);
        let choice = if depth >= 3 {
            self.rng.below(5)
        } else {
            self.rng.below(14)
        };
        let var = self.rng.pick(VARS);
        match choice {
            0 => {
                let e = self.expr(0);
                self.out.push_str(&format!("{var} = {e}\n"));
            }
            1 => {
                let e = self.expr(0);
                self.out.push_str(&format!("print({e})\n"));
            }
            2 => {
                let e = self.expr(0);
                self.out.push_str(&format!("let {var} = {e}\n"));
            }
            3 => {
                let i = self.expr(1);
                let v = self.expr(1);
                let target = self.rng.pick(&["xs", "d", "s", "a"]);
                self.out.push_str(&format!("{target}[{i}] = {v}\n"));
            }
            4 => {
                let keyword = self.control_keyword();
                self.out.push_str(&format!("{keyword}\n"));
            }
            5 | 6 => {
                let cond = self.expr(0);
                self.out.push_str(&format!("if {cond}\n"));
                self.block(level + 1, depth);
                if self.rng.below(2) == 0 {
                    let cond = self.expr(0);
                    self.indent(level);
                    self.out.push_str(&format!("elif {cond}\n"));
                    self.block(level + 1, depth);
                }
                if self.rng.below(2) == 0 {
                    self.indent(level);
                    self.out.push_str("else\n");
                    self.block(level + 1, depth);
                }
                self.indent(level);
                self.out.push_str("end\n");
            }
            7 => {
                let cond = self.expr(0);
                self.out.push_str(&format!("while {cond}\n"));
                self.loop_depth += 1;
                self.block(level + 1, depth);
                self.loop_depth -= 1;
                self.indent(level);
                self.out.push_str("end\n");
            }
            8 | 9 => {
                let iterable = self.expr(0);
                self.out.push_str(&format!("for {var} in {iterable}\n"));
                self.loop_depth += 1;
                self.block(level + 1, depth);
                self.loop_depth -= 1;
                self.indent(level);
                self.out.push_str("end\n");
            }
            10 => {
                let name = self.rng.pick(&["f", "g", "h"]);
                self.out.push_str(&format!("fn {name}(p, q)\n"));
                let saved = self.loop_depth;
                self.loop_depth = 0;
                self.fn_depth += 1;
                self.block(level + 1, depth);
                self.fn_depth -= 1;
                self.loop_depth = saved;
                self.indent(level);
                self.out.push_str("end\n");
            }
            11 | 12 => {
                self.out.push_str("try\n");
                self.block(level + 1, depth);
                self.indent(level);
                self.out.push_str("catch e\n");
                self.block(level + 1, depth);
                self.indent(level);
                self.out.push_str("end\n");
            }
            _ => {
                let e = self.expr(0);
                self.out.push_str(&format!("{e}\n"));
            }
        }
    }

    /// break / continue / return。たまにループの外の break / continue も出す（実行時の
    /// control_flow エラーになり、両 engine で同じになるべきもの）。
    fn control_keyword(&mut self) -> String {
        if self.fn_depth > 0 && self.rng.below(2) == 0 {
            let e = self.expr(1);
            return format!("return {e}");
        }
        if self.loop_depth > 0 || self.rng.below(4) == 0 {
            return self.rng.pick(&["break", "continue"]).to_owned();
        }
        let e = self.expr(1);
        format!("print({e})")
    }

    fn expr(&mut self, depth: usize) -> String {
        let leaf = depth >= 3 || self.rng.below(3) == 0;
        if leaf {
            return self.atom();
        }
        match self.rng.below(13) {
            0 | 1 => {
                let op = self.rng.pick(&[
                    "+", "-", "*", "/", "%", "==", "!=", "<", ">", "<=", ">=", "and", "or",
                ]);
                let l = self.expr(depth + 1);
                let r = self.expr(depth + 1);
                format!("({l} {op} {r})")
            }
            2 => {
                let op = self.rng.pick(&["-", "not "]);
                let e = self.expr(depth + 1);
                format!("{op}{e}")
            }
            3 | 4 => {
                let (name, arity) = PURE_BUILTINS[self.rng.below(PURE_BUILTINS.len())];
                let args: Vec<String> = (0..arity).map(|_| self.expr(depth + 1)).collect();
                format!("{name}({})", args.join(", "))
            }
            5 => {
                let (name, mut arity) = if self.rng.below(2) == 0 {
                    ("f", 1)
                } else {
                    ("g", 2)
                };
                // たまに引数の数を間違える（argument エラーを両 engine で比べる）。
                if self.rng.below(8) == 0 {
                    arity = self.rng.below(4);
                }
                let args: Vec<String> = (0..arity).map(|_| self.expr(depth + 1)).collect();
                format!("{name}({})", args.join(", "))
            }
            6 => {
                let target = self.expr(depth + 1);
                let index = self.expr(depth + 1);
                format!("{target}[{index}]")
            }
            7 => {
                let body = self.expr(depth + 1);
                // 文の先頭の `fn(` は関数定義として読まれるため、括弧で包む。
                format!("(fn(p) {body} end)")
            }
            8 => {
                // closure を返す関数を呼び、返った closure をそのまま呼ぶ。
                let p = self.expr(depth + 1);
                let q = self.expr(depth + 1);
                format!("mk({p})({q})")
            }
            9 => {
                // 外側の変数を capture したまま後で呼ぶ closure。
                let q = self.expr(depth + 1);
                format!("k({q})")
            }
            10 => {
                // List に入れた関数値の呼び出し。
                let index = if self.rng.below(4) == 0 {
                    self.expr(depth + 1)
                } else {
                    self.rng.pick(&["0", "1"]).to_owned()
                };
                let list = self.rng.pick(&["[f, g]", "[g, f]", "[f, mk(a)]"]);
                let arg = self.expr(depth + 1);
                format!("{list}[{index}]({arg})")
            }
            11 => {
                // Dict に入れた関数値の呼び出し。
                let dict = self
                    .rng
                    .pick(&["{\"k\": f}", "{\"k\": mk(b)}", "{\"k\": k}"]);
                let key = self.rng.pick(&["\"k\"", "\"k\"", "\"z\""]);
                let arg = self.expr(depth + 1);
                format!("{dict}[{key}]({arg})")
            }
            _ => {
                let items: Vec<String> = (0..self.rng.below(4))
                    .map(|_| self.expr(depth + 1))
                    .collect();
                if self.rng.below(2) == 0 {
                    format!("[{}]", items.join(", "))
                } else {
                    let entries: Vec<String> = items
                        .iter()
                        .enumerate()
                        .map(|(i, v)| format!("\"k{i}\": {v}"))
                        .collect();
                    format!("{{{}}}", entries.join(", "))
                }
            }
        }
    }

    fn atom(&mut self) -> String {
        match self.rng.below(12) {
            0..=3 => self.rng.pick(VARS).to_owned(),
            4 | 5 => self.rng.pick(INT_LITERALS).to_owned(),
            6 => self
                .rng
                .pick(&["1.5", "0.0", "-2.5", "1000000000000.5"])
                .to_owned(),
            7 => self
                .rng
                .pick(&["\"\"", "\"x\"", "\"あい\"", "f\"{a}-{c}\""])
                .to_owned(),
            8 => self.rng.pick(&["true", "false", "null"]).to_owned(),
            9 if self.fn_depth > 0 => self.rng.pick(&["p", "q"]).to_owned(),
            10 if self.rng.below(4) == 0 => self.rng.pick(DENIED_CALLS).to_owned(),
            _ => self.rng.pick(&["f", "g"]).to_owned(),
        }
    }
}

/// 文字単位で入力を崩す。削除・複製・token の挿入を 1〜4 回行う。
fn mutate(source: &str, rng: &mut Rng) -> String {
    let mut chars: Vec<char> = source.chars().collect();
    let edits = 1 + rng.below(4);
    for _ in 0..edits {
        if chars.is_empty() {
            break;
        }
        let at = rng.below(chars.len());
        match rng.below(3) {
            0 => {
                let len = 1 + rng.below(8.min(chars.len() - at));
                chars.drain(at..at + len);
            }
            1 => {
                let len = 1 + rng.below(16.min(chars.len() - at));
                let copy: Vec<char> = chars[at..at + len].to_vec();
                let to = rng.below(chars.len() + 1);
                chars.splice(to..to, copy);
            }
            _ => {
                let token: Vec<char> = format!(" {} ", rng.pick(TOKENS)).chars().collect();
                chars.splice(at..at, token);
            }
        }
    }
    chars.into_iter().collect()
}

/// stdout をメモリへ写す [`Output`]。
struct CapturingOutput {
    buffer: Arc<Mutex<Vec<u8>>>,
}

impl Output for CapturingOutput {
    fn policy_id(&self) -> NonZeroU128 {
        NonZeroU128::new(1).expect("non-zero")
    }
    fn write_all(&self, bytes: &[u8]) -> Result<(), tsumugi::AdapterError> {
        self.buffer
            .lock()
            .expect("buffer lock")
            .extend_from_slice(bytes);
        Ok(())
    }
    fn flush(&self) -> Result<(), tsumugi::AdapterError> {
        Ok(())
    }
}

fn capabilities(buffer: &Arc<Mutex<Vec<u8>>>) -> CapabilitySet {
    CapabilitySet::builder()
        .stdout(Arc::new(CapturingOutput {
            buffer: Arc::clone(buffer),
        }))
        .expect("stdout grant")
        .build()
}

/// 1 engine の結果。パースの失敗はエラー文字列の列、実行の失敗は (kind, message, line)。
#[derive(Debug, PartialEq)]
enum Outcome {
    ParseError(Vec<String>),
    Completed { stdout: String },
    Failed { error: String, stdout: String },
}

fn describe(error: &TsumugiError) -> String {
    format!(
        "{:?} / {} / {}行目",
        error.kind(),
        error.message(),
        error.line()
    )
}

fn budget() -> BudgetConfig {
    BudgetConfig::for_legacy(FUEL, MAX_ELEMENTS)
}

fn run_tree(source: &str) -> Outcome {
    let program = match Parser::new(Lexer::new(source).tokenize()).parse() {
        Ok(program) => program,
        Err(errors) => return Outcome::ParseError(errors.iter().map(|e| e.to_string()).collect()),
    };
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let mut evaluator = Evaluator::with_budget(budget());
    evaluator.set_capabilities(capabilities(&buffer));
    let result = evaluator.run(&program, source.len() as u64);
    let stdout = String::from_utf8_lossy(&buffer.lock().expect("buffer lock")).into_owned();
    match result {
        Ok(()) => Outcome::Completed { stdout },
        Err(error) => Outcome::Failed {
            error: describe(&error),
            stdout,
        },
    }
}

fn run_vm(source: &str) -> Outcome {
    let program = match Parser::new(Lexer::new(source).tokenize()).parse() {
        Ok(program) => program,
        Err(errors) => return Outcome::ParseError(errors.iter().map(|e| e.to_string()).collect()),
    };
    // VM は一部の診断（ループ外の break など）を compile 時に返すが、canonical な
    // kind・message・line は tree の実行時エラーと同じになる（canonical_error_inventory と同じ扱い）。
    let chunk = match Compiler::new().compile(&program) {
        Ok(chunk) => chunk,
        Err(error) => {
            return Outcome::Failed {
                error: describe(&error),
                stdout: String::new(),
            };
        }
    };
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let mut vm = Vm::with_budget(chunk, budget());
    vm.set_capabilities(capabilities(&buffer));
    // link 時の課金 token は実行が終わるまで持っておく。
    let result = vm
        .charge_link_graph(source.len() as u64, &program, &[])
        .and_then(|_tokens| vm.run());
    let stdout = String::from_utf8_lossy(&buffer.lock().expect("buffer lock")).into_owned();
    match result {
        Ok(()) => Outcome::Completed { stdout },
        Err(error) => Outcome::Failed {
            error: describe(&error),
            stdout,
        },
    }
}

/// panic を捕まえる。panic したときは、ケースを特定できるメッセージを `Err` で返す。
fn run_guarded(label: &str, source: &str, use_vm: bool) -> Result<Outcome, String> {
    let mode = if use_vm { "VM" } else { "tree" };
    catch_unwind(AssertUnwindSafe(|| {
        if use_vm {
            run_vm(source)
        } else {
            run_tree(source)
        }
    }))
    .map_err(|_| format!("{label} [{mode}]: panic しました。入力: {source:?}"))
}

/// 1 つの入力に対する tree と VM の結果の関係。
#[derive(Debug, PartialEq)]
enum Verdict {
    /// どちらも panic せず、結果が一致した
    Agree,
    /// どちらも panic せず、結果が違った
    Diverge,
    /// tree だけが panic した
    PanicTree,
    /// VM だけが panic した
    PanicVm,
    /// 両方が panic した
    PanicBoth,
}

fn verdict(tree: &Result<Outcome, String>, vm: &Result<Outcome, String>) -> Verdict {
    match (tree, vm) {
        (Ok(t), Ok(v)) if t == v => Verdict::Agree,
        (Ok(_), Ok(_)) => Verdict::Diverge,
        (Err(_), Ok(_)) => Verdict::PanicTree,
        (Ok(_), Err(_)) => Verdict::PanicVm,
        (Err(_), Err(_)) => Verdict::PanicBoth,
    }
}

fn check_case(label: &str, source: &str) {
    let tree = run_guarded(label, source, false);
    let vm = run_guarded(label, source, true);
    match verdict(&tree, &vm) {
        Verdict::Agree => {}
        Verdict::Diverge => {
            let (tree, vm) = (tree.expect("diverge"), vm.expect("diverge"));
            panic!(
                "{label}: tree と VM の結果が違います。\n入力:\n{source}\ntree: {}\nVM:   {}",
                summarize(&tree),
                summarize(&vm)
            );
        }
        _ => {
            let messages: Vec<String> = [tree, vm].into_iter().filter_map(Result::err).collect();
            panic!("{}", messages.join("\n"));
        }
    }
}

/// 失敗メッセージ用に、stdout を末尾 200 文字までに縮めて結果を書く。
fn summarize(outcome: &Outcome) -> String {
    let tail = |stdout: &str| {
        let chars: Vec<char> = stdout.chars().collect();
        let start = chars.len().saturating_sub(200);
        format!(
            "stdout {} 文字（末尾: {:?}）",
            chars.len(),
            chars[start..].iter().collect::<String>()
        )
    };
    match outcome {
        Outcome::ParseError(errors) => format!("パースエラー {errors:?}"),
        Outcome::Completed { stdout } => format!("完了、{}", tail(stdout)),
        Outcome::Failed { error, stdout } => format!("エラー {error}、{}", tail(stdout)),
    }
}

/// CLI と同じ 8MB のスタックで実行する（深いネストでも native stack を使い切らないこと自体は
/// depth の上限が守る。ここでは CLI と同じ条件にそろえる）。
fn with_cli_stack(body: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(body)
        .expect("thread spawn")
        .join()
        .unwrap_or_else(|payload| std::panic::resume_unwind(payload));
}

#[test]
fn random_valid_programs_never_panic_and_engines_agree() {
    with_cli_stack(|| {
        let seed = SeedContext::from_env(
            "random_valid_programs_never_panic_and_engines_agree",
            PROGRAM_SEED,
        );
        let mut rng = seed.rng();
        for case in 0..PROGRAM_CASES {
            let source = ProgramGen::new(&mut rng).program();
            check_case(&seed.label(&format!("program#{case}")), &source);
        }
    });
}

#[test]
fn random_token_sequences_never_panic_and_engines_agree() {
    with_cli_stack(|| {
        let seed = SeedContext::from_env(
            "random_token_sequences_never_panic_and_engines_agree",
            TOKEN_SEED,
        );
        let mut rng = seed.rng();
        for case in 0..TOKEN_CASES {
            let source = token_soup(&mut rng);
            check_case(&seed.label(&format!("token#{case}")), &source);
        }
    });
}

#[test]
fn mutated_fixtures_never_panic_and_engines_agree() {
    with_cli_stack(|| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let mut names: Vec<_> = std::fs::read_dir(&dir)
            .expect("fixtures ディレクトリを読めません")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "tsg"))
            .collect();
        names.sort();
        let seed = SeedContext::from_env(
            "mutated_fixtures_never_panic_and_engines_agree",
            FIXTURE_SEED,
        );
        let mut rng = seed.rng();
        for path in names {
            let source = std::fs::read_to_string(&path).expect("fixture を読めません");
            if source.contains("import") {
                continue;
            }
            let name = path.file_stem().expect("file stem").to_string_lossy();
            for case in 0..MUTATIONS_PER_FIXTURE {
                let mutated = mutate(&source, &mut rng);
                if mutated.contains("import") {
                    continue;
                }
                check_case(&seed.label(&format!("{name}#{case}")), &mutated);
            }
        }
    });
}

/// 乱数生成器と変異と生成器が決定的であること（失敗の再現性の前提）。
#[test]
fn generators_are_deterministic() {
    let mut a = Rng::new(42);
    let mut b = Rng::new(42);
    assert_eq!(token_soup(&mut a), token_soup(&mut b));
    assert_eq!(mutate("let x = 1\n", &mut a), mutate("let x = 1\n", &mut b));
    // 3 つの固定シードから、同じ入力の列を 2 回作ると一致する（RSD-AT-01）。
    for seed in [PROGRAM_SEED, TOKEN_SEED, FIXTURE_SEED] {
        let programs = |seed: u64| {
            let mut rng = Rng::new(seed);
            (0..PROGRAM_CASES)
                .map(|_| ProgramGen::new(&mut rng).program())
                .collect::<Vec<_>>()
        };
        assert_eq!(programs(seed), programs(seed));
        let tokens = |seed: u64| {
            let mut rng = Rng::new(seed);
            (0..TOKEN_CASES)
                .map(|_| token_soup(&mut rng))
                .collect::<Vec<_>>()
        };
        assert_eq!(tokens(seed), tokens(seed));
    }
}

/// RSD-AT-01: 環境変数が無いときのシードは固定値のままで、元のシードの表記は `fixed` になる。
#[test]
fn seed_without_env_is_the_fixed_constant() {
    assert_eq!(
        (PROGRAM_SEED, TOKEN_SEED, FIXTURE_SEED),
        (
            0x5052_4F47_5241_4D53,
            0x5453_554D_5547_4931,
            0x4649_5854_5552_4553
        )
    );
    for fixed in [PROGRAM_SEED, TOKEN_SEED, FIXTURE_SEED] {
        assert_eq!(resolve_seed(None, fixed), Ok((fixed, "fixed".to_owned())));
    }
}

/// RSD-AT-02: 10 進と 16 進の同じ値は同じシード、違う値は違うシード、読めない値は理由付きの失敗。
#[test]
fn seed_from_env_text() {
    let fixed = PROGRAM_SEED;
    let dec = resolve_seed(Some("20261128"), fixed).expect("10 進");
    let hex = resolve_seed(Some("0x1352908"), fixed).expect("16 進");
    assert_eq!(dec, hex);
    assert_eq!(dec.0, 20261128 ^ fixed);
    assert_eq!(dec.1, "20261128");
    let other = resolve_seed(Some("20261129"), fixed).expect("別の値");
    assert_ne!(dec.0, other.0);
    // 同じ値からは同じ入力の列、違う値からは違う列になる。
    let programs = |seed: u64| {
        let mut rng = Rng::new(seed);
        (0..20)
            .map(|_| ProgramGen::new(&mut rng).program())
            .collect::<Vec<_>>()
    };
    assert_eq!(programs(dec.0), programs(hex.0));
    assert_ne!(programs(dec.0), programs(other.0));
    // u64 の上限と、元のシードが固定値と同じ（XOR が 0 になる）組み合わせ。
    assert!(resolve_seed(Some("18446744073709551615"), fixed).is_ok());
    assert!(resolve_seed(Some("0xFFFFFFFFFFFFFFFF"), fixed).is_ok());
    let zero = resolve_seed(Some(&fixed.to_string()), fixed).expect("XOR が 0");
    assert_eq!(zero.0, 0);
    let mut rng = Rng::new(zero.0);
    assert_ne!(rng.next(), 0);
    for bad in [
        "abc",
        "",
        "0x",
        "0xZZ",
        "-1",
        " 1",
        "18446744073709551616",
        "0x10000000000000000",
    ] {
        let reason = resolve_seed(Some(bad), fixed).expect_err(bad);
        assert!(
            reason.contains(SEED_ENV) && reason.contains("読めません"),
            "{reason}"
        );
    }
}

/// RSD-AT-02: 失敗のメッセージの先頭に、元のシード・テスト名・ケース番号が出る。
#[test]
fn failure_label_has_seed_test_and_case() {
    let (seed, base) = resolve_seed(Some("7"), TOKEN_SEED).expect("seed");
    let ctx = SeedContext {
        seed,
        base,
        test: "some_test",
    };
    assert_eq!(
        ctx.label("program#3"),
        "seed=7 test=some_test case=program#3"
    );
    let fixed = SeedContext {
        seed: TOKEN_SEED,
        base: "fixed".to_owned(),
        test: "some_test",
    };
    assert_eq!(fixed.label("x#0"), "seed=fixed test=some_test case=x#0");
}

/// 呼び出しの文字列（`name(...)`）から名前を取る。
fn call_name(call: &str) -> &str {
    call.split('(').next().expect("name")
}

/// RSD-AT-03: `PUBLIC_BUILTINS` のどの名前も、`PURE_BUILTINS`・`DENIED_CALLS`・
/// `EXCLUDED_BUILTINS` のどれか 1 つにだけある（builtin を足したときの入れ漏れを止める）。
#[test]
fn every_public_builtin_is_in_exactly_one_table() {
    use tsumugi::builtin_registry::PUBLIC_BUILTINS;
    let mut seen: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    let pure = PURE_BUILTINS.iter().map(|(name, _)| *name);
    let denied = DENIED_CALLS.iter().map(|call| call_name(call));
    let excluded = EXCLUDED_BUILTINS.iter().map(|(name, _)| *name);
    // 表の名前は、同じ表の中でも 1 回だけ数える（DENIED_CALLS は 1 名前 1 行）。
    for name in pure.chain(denied).chain(excluded) {
        *seen.entry(name).or_default() += 1;
    }
    for spec in PUBLIC_BUILTINS {
        assert_eq!(
            seen.remove(spec.name),
            Some(1),
            "builtin `{}` が表に無いか、複数の表にあります",
            spec.name
        );
    }
    assert!(
        seen.is_empty(),
        "registry に無い名前が表にあります: {seen:?}"
    );
    for (name, reason) in EXCLUDED_BUILTINS {
        assert!(!reason.is_empty(), "{name} の除外の理由が空です");
    }
}

/// 期待が「既知の失敗」の行が求める失敗の形。
#[derive(Debug)]
enum KnownFailure {
    /// tree と VM の結果が違う。両方の結果の要約（[`summarize`]）がそれぞれの文字列を含む
    Diverge {
        tree: &'static str,
        vm: &'static str,
    },
    /// 片方だけが panic する
    PanicTree,
    PanicVm,
    /// 両方が panic する（lexer・parser・linker は共有なので、パースの panic はこの形）
    PanicBoth,
}

/// 回帰ケースの期待。
#[derive(Debug)]
enum Expect {
    /// tree と VM が一致し、panic しない
    Agree,
    /// 失敗が今も同じ形で起きる。失敗しなくなったら（直ったら）テストを落とし、
    /// 直すスライスが期待を `Agree` に変える
    KnownFailure(KnownFailure),
}

/// 見つかった失敗の固定の回帰ケース（ラベル、入力の文字列、期待）。
/// ラベルは `D-N` かシードとケース番号。足すのは、その `D-N` を扱うずれの修正の PR で、期待は
/// `KnownFailure` にする（verification-release-operations §5.4・robustness-seed-a の決定記録）。
const REGRESSION_CASES: &[(&str, &str, Expect)] = &[(
    // issue #393 の最小の再現。外側の try の中で、catch したエラーを挟む入れ子のループが
    // ステップ上限に達しても、tree と VM で行番号まで一致する（fix-tree-while-condition-once、TWC-AT-03）。
    "issue#393",
    "let xs = [1, 2, 3]\nfn f(p)\n  return p\nend\ntry\n  while f(f)\n    try\n      while xs\n        a = f(g)\n      end\n    catch e\n    end\n  end\ncatch e\nend\n",
    Expect::Agree,
)];

/// 回帰ケース 1 件の結果を期待と突き合わせる。合わなければ理由を `Err` で返す。
fn judge_regression(
    label: &str,
    expect: &Expect,
    tree: &Result<Outcome, String>,
    vm: &Result<Outcome, String>,
) -> Result<(), String> {
    let actual = verdict(tree, vm);
    match expect {
        Expect::Agree => {
            if actual == Verdict::Agree {
                Ok(())
            } else {
                Err(format!("{label}: 期待は「一致」ですが {actual:?} でした"))
            }
        }
        Expect::KnownFailure(known) => {
            let matches = match (known, &actual) {
                (KnownFailure::PanicTree, Verdict::PanicTree)
                | (KnownFailure::PanicVm, Verdict::PanicVm)
                | (KnownFailure::PanicBoth, Verdict::PanicBoth) => true,
                (KnownFailure::Diverge { tree: t, vm: v }, Verdict::Diverge) => {
                    let (Ok(tree), Ok(vm)) = (tree, vm) else {
                        return Err(format!("{label}: 内部の不整合"));
                    };
                    summarize(tree).contains(t) && summarize(vm).contains(v)
                }
                _ => false,
            };
            if matches {
                Ok(())
            } else {
                Err(format!(
                    "{label}: 既知の失敗 {known:?} が同じ形で起きなくなりました（結果: {actual:?}）。\
                     直ったなら期待を Agree に変えてください"
                ))
            }
        }
    }
}

/// RSD-AT-04: 回帰ケースの表の全件が期待どおりになる。
#[test]
fn regression_cases_meet_their_expectations() {
    with_cli_stack(|| {
        for (label, source, expect) in REGRESSION_CASES {
            let tree = run_guarded(label, source, false);
            let vm = run_guarded(label, source, true);
            if let Err(reason) = judge_regression(label, expect, &tree, &vm) {
                panic!("{reason}\n入力:\n{source}");
            }
        }
    });
}

/// 後方互換: issue #393 の再現（`tests/while_condition_once.rs` の文書から参照されている名前）。
#[test]
fn known_divergence_step_limit_line_after_caught_error() {
    with_cli_stack(|| {
        let (label, source, _) = REGRESSION_CASES
            .iter()
            .find(|(label, _, _)| *label == "issue#393")
            .expect("issue#393 の行");
        check_case(label, source);
    });
}

/// loop:drift #720 の D-184 の入力（シード 20261209・`random_valid_programs_never_panic_and_engines_agree`・
/// `program#66`）。28 行目の `print(g(g(3, q), f(q)))` で `g` が自分を再帰で呼ぶ。
const D184_SOURCE: &str = r#"let a = 1
let b = 2
let c = "t"
let xs = [1, 2, 3]
let d = {"k": 1}
let s = "abc"
fn f(p)
  return p
end
fn g(p, q)
  return p + q
end
fn mk(p)
  return fn(q) p + q end
end
let k = fn(q) q + a end
try
  for b in s
    while d
      s[k(g)] = starts_with(-2.5, join(xs, a))
    end
    print({"k": k}["k"]((1 % 0.0)))
  end
catch e
  print(e)
end
fn g(p, q)
  print(g(g(3, q), f(q)))
  fn f(p, q)
    a[contains(s, f(d))] = f
    try
      d = 0
      let xs = not {"k": mk(b)}["k"]([c])
    catch e
      d = (fn(p) null end)
    end
    if (fn(p) xs end)
      d[f] = ""
      return b
      print(9223372036854775807)
    else
      xs[c] = (path_join(xs, 2) and -xs)
      print(-1)
    end
  end
  for b in (true or g()[(b < f"{a}-{c}")])
    try
      s[c] = k(-1)
      a[a] = not -b
    catch e
      d[(fn(p) c[p] end)] = {"k": f}["k"]([g, f][1](-2.5))
      d[lower({"k": f}["k"](q))] = g
    end
    d[({"k": k}["z"](f) % [f, g][1](-2.5))] = upper(null[a])
    for a in 1
      d[{"k0": mk(255)(g), "k1": k(9223372036854775807), "k2": {}}] = ""
      xs[((a + f) * -2.5)] = a
    end
  end
end
if c
  s = [[k(-1), not "x", 2], [f, mk(a)][1](g(xs, a)), "x"]
elif xs
  s = type(g)
  if "x"
    for s in c
      a = (([2, g, f] == [g, f][1](a)) <= g)
      print(mk(c)({"k": f}["k"](k(f))))
    end
    while f"{a}-{c}"
      print({"k0": k(g(2, s)), "k1": {"k": f}["k"](xs)[[g, f][0](b)], "k2": g})
      s[(fn(p) b end)] = s
      xs = 1000000000000.5
    end
  elif true
    try
      let a = 1000000000000.5
      s[a] = min(f, ("" * d))
    catch e
      print([g, f][0](min(c, f"{a}-{c}")))
      print([])
    end
  end
end
try
  let b = a
catch e
  print(e)
end
try
  print([1, false, f"{a}-{c}"])
catch e
  print(e)
end
"#;

/// D-184: tree の実行が、CLI と同じ 8MB のスレッドで user 関数の深度上限（128）に届く前に host の stack を
/// 使い切り、プロセスごと abort する（`fatal runtime error: stack overflow`。VM は同じ入力で構造化 error を返す）。
/// abort は `catch_unwind` でも `REGRESSION_CASES` の表でも受けられないので `#[ignore]` にし、言語仕様
/// （`docs/language-spec.md`）の逸脱一覧の行から指す（verification-release-operations §5.4、開発ループ手順書 §12.3）。
/// 直したら `#[ignore]` を外す（tree と VM が一致し、panic しないことを `check_case` で確かめる）。
/// 再現: `cargo test --test random_input_robustness -- --ignored d184_`
#[test]
#[ignore = "D-184: tree が user 関数の深度上限の手前で stack overflow の abort になる（言語仕様の逸脱一覧）"]
fn d184_tree_recursion_in_print_argument_does_not_abort() {
    with_cli_stack(|| check_case("D-184", D184_SOURCE));
}

/// 回帰ケースの判定そのものの確かめ。「既知の失敗」の行は、同じ形で起きているときだけ通り、
/// 一致するようになったら（直ったら）落ちる。
#[test]
fn regression_judging_fails_when_a_known_failure_is_fixed() {
    let done = |stdout: &str| {
        Ok(Outcome::Completed {
            stdout: stdout.to_owned(),
        })
    };
    let panicked = || Err::<Outcome, String>("panic".to_owned());
    let diverge = Expect::KnownFailure(KnownFailure::Diverge {
        tree: "完了",
        vm: "エラー",
    });
    let failed = Ok(Outcome::Failed {
        error: "e".to_owned(),
        stdout: String::new(),
    });
    // 同じ形で失敗している間は通る。
    assert!(judge_regression("x", &diverge, &done("a"), &failed).is_ok());
    assert!(
        judge_regression(
            "x",
            &Expect::KnownFailure(KnownFailure::PanicVm),
            &done("a"),
            &panicked()
        )
        .is_ok()
    );
    assert!(
        judge_regression(
            "x",
            &Expect::KnownFailure(KnownFailure::PanicTree),
            &panicked(),
            &done("a")
        )
        .is_ok()
    );
    // 両方が panic する形の通過と、直ったら落ちること。
    let both = Expect::KnownFailure(KnownFailure::PanicBoth);
    assert!(judge_regression("x", &both, &panicked(), &panicked()).is_ok());
    assert!(judge_regression("x", &both, &done("a"), &done("a")).is_err());
    assert!(judge_regression("x", &both, &panicked(), &done("a")).is_err());
    // 一致するようになったら落ちる。
    assert!(judge_regression("x", &diverge, &done("a"), &done("a")).is_err());
    assert!(
        judge_regression(
            "x",
            &Expect::KnownFailure(KnownFailure::PanicVm),
            &done("a"),
            &done("a")
        )
        .is_err()
    );
    // 違う形の失敗になっても落ちる。
    assert!(judge_regression("x", &diverge, &done("a"), &panicked()).is_err());
    // 「一致」の行は、違いが出たら落ちる。
    assert!(judge_regression("x", &Expect::Agree, &done("a"), &done("a")).is_ok());
    assert!(judge_regression("x", &Expect::Agree, &done("a"), &failed).is_err());
}

/// RSD-AT-04: 広げた生成器が、closure を返す関数・capture した closure・List・Dict に入れた
/// 関数値の呼び出しを実際に作る（固定シードの 600 ケースのうち、それぞれの形を含む数を数える）。
#[test]
fn generator_produces_closure_shapes() {
    let mut rng = Rng::new(PROGRAM_SEED);
    let (mut returned, mut captured, mut in_list, mut in_dict) = (0, 0, 0, 0);
    for _ in 0..PROGRAM_CASES {
        // 先頭の宣言（fn mk と let k）は全ケースにあるので、本体だけを見る。
        let source = ProgramGen::new(&mut rng).program();
        let body = source
            .split_once("let k = fn(q) q + a end\n")
            .expect("header")
            .1;
        returned += usize::from(body.contains("mk(") && body.contains(")("));
        captured += usize::from(
            body.match_indices("k(")
                .any(|(at, _)| !body[..at].ends_with('m')),
        );
        in_list += usize::from(
            ["[f, g][", "[g, f][", "[f, mk(a)]["]
                .iter()
                .any(|shape| body.contains(shape)),
        );
        in_dict += usize::from(body.contains("{\"k\": ") && body.contains("}[\""));
    }
    eprintln!(
        "closure の形（{PROGRAM_CASES} ケース中）: 返す関数 {returned}、capture {captured}、List {in_list}、Dict {in_dict}"
    );
    assert!(returned > 0 && captured > 0 && in_list > 0 && in_dict > 0);
}

/// 表の呼び出しは、stdout だけの grant ではどれも拒否される（拒否にならないものは
/// `EXCLUDED_BUILTINS` に理由を付けて置く）。
#[test]
fn denied_calls_are_denied_with_stdout_only() {
    for call in DENIED_CALLS {
        let source = format!("{call}\n");
        let tree = run_tree(&source);
        let vm = run_vm(&source);
        assert_eq!(tree, vm, "{call}");
        match tree {
            Outcome::Failed { error, .. } => {
                // `list_dir(".")` は元からある行で、`.` が不正なパスとして先に弾かれる（Argument）。
                if *call != "list_dir(\".\")" {
                    assert!(
                        error.contains("Capability") || error.contains("Sandbox"),
                        "{call}: 拒否の kind ではありません: {error}"
                    );
                }
            }
            other => panic!("{call}: 拒否になりませんでした: {}", summarize(&other)),
        }
    }
}
