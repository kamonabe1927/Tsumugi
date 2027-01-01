//! 組み込み関数の共通ロジック
//!
//! ツリーウォーク評価器 (builtin.rs) と VM (vm.rs) の両方から呼び出される。
//! 引数は評価済みの `&[Value]` で受け取るため、引数評価の順序と副作用は各engineの責務。
//!
//! `builtin_*` の多くは副作用のない値変換で、一部は filesystem に触る（`read_file` /
//! `write_file` / `mkdir` / `remove` / `rename` / `list_dir` など）。これらは
//! `sandbox` の認可を通すロジックも両engineで共有したいため、ここに置く。
//!
//! 各engine側に残すのは、実行コンテキスト（capability set・stdio・argv・変数 binding・
//! closure）そのものを必要とするものだけ:
//! - `print` / `input` / `exit` / `args` — process の stdio・argv・終了
//! - `env` / `now` — Environment / Clock capability を consult する（Phase 2 C3）
//! - `push` / `pop` — 変数bindingへの書き戻し
//! - `map` / `filter` / `each` — クロージャ呼び出し
//!
//! `env` / `now` の型・arity 検査後の解決ロジックは [`resolve_env`] / [`resolve_now`] に
//! 共有として置き、capability set は各 engine が [`crate::capability::CapabilitySet`] から
//! 渡す（`exit` の [`resolve_exit`] と同じ形）。
//!
//! language-visible builtin 名の正本は [`crate::builtin_registry`] の
//! `PUBLIC_BUILTINS` 1か所だけである（AUD-049）。本モジュールの `dispatch` は
//! PureCore builtin の handler 正本であり、名前の可否判定は registry から導出する。
//! 内部命令 `__pop_update` は public registry へ置かず、Compiler の pop lowering
//! 専用 opcode として実装するため source から到達できない。

use std::rc::Rc;

use crate::error::TsumugiError;
use crate::value::{IndexTarget, NumericOrder, NumericOrdering, Tracked, Value};

// collection を返す純粋 builtin は untracked backing（`Tracked::constant`）で生成し、
// 呼び出し側（eval/vm）の `track_result` が dispatch 境界で課金・tracked 化する。
// in-place mutation（index 代入・push/pop）は ledger を受け取り、tracked mutation
// primitive で delta 課金する（REV-015 案A、§5.2）。

// =============================================================================
// コレクションサイズ上限（メモリ DoS 対策 / REV-015 Slice 1）
// =============================================================================
//
// 上限値の正本は各 engine が保持する [`crate::budget::BudgetLedger`] の
// `max_collection_elements` である。共有 builtin handler（両 engine から dispatch
// される）は engine の ledger へ直接触れないため、上限値を引数で受け取る。
// これにより、旧実装の process-global な `OnceLock` を廃止し、上限を execution
// 単位の config へ一本化する（execution-control.md §13）。

#[deny(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn clamp_position(position: i64, len: usize) -> usize {
    let bounded = u64::try_from(position).unwrap_or(0).min(len as u64);
    usize::try_from(bounded).unwrap_or(len)
}

#[deny(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn resolve_index(index: i64, len: usize) -> Option<usize> {
    let len = i64::try_from(len).ok()?;
    let actual = if index < 0 { len + index } else { index };
    if (0..len).contains(&actual) {
        usize::try_from(actual).ok()
    } else {
        None
    }
}

const MAX_LIST_ELEMENTS: u64 = (isize::MAX as usize / size_of::<Value>()) as u64;

#[derive(Debug, PartialEq)]
enum RangeError {
    IntOverflow,
    CollectionLimit { requested: u64 },
}

// 課金前の検査ではエラー文言も確保しない。dispatch で同じ検査を行い文言を作る。
#[deny(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn range_count(start: i64, end: i64, limit: u64, capacity: u64) -> Result<u64, RangeError> {
    if start >= end {
        return Ok(0);
    }
    let count = end.abs_diff(start);
    if count > i64::MAX as u64 {
        Err(RangeError::IntOverflow)
    } else if count > limit {
        Err(RangeError::CollectionLimit { requested: count })
    } else if count > capacity {
        Err(RangeError::CollectionLimit {
            requested: u64::MAX,
        })
    } else {
        Ok(count)
    }
}

/// コレクションサイズが上限を超えていないかチェックする（上限は呼び出し側が渡す）。
#[deny(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn check_collection_size(size: u64, limit: u64, line: usize) -> Result<(), TsumugiError> {
    if size > limit {
        return Err(TsumugiError::collection_limit(line, size, limit));
    }
    Ok(())
}

// =============================================================================
// ユーティリティ
// =============================================================================

pub fn check_arity_count(
    name: &str,
    actual: usize,
    expected: usize,
    line: usize,
) -> Result<(), TsumugiError> {
    if actual != expected {
        Err(TsumugiError::builtin_arity(line, name, expected, actual))
    } else {
        Ok(())
    }
}

pub fn check_arity(
    name: &str,
    args: &[Value],
    expected: usize,
    line: usize,
) -> Result<(), TsumugiError> {
    check_arity_count(name, args.len(), expected, line)
}

pub fn is_context_builtin(name: &str) -> bool {
    // 名前一覧は単一の BuiltinSpec registry から導出する（AUD-049）。
    // `print` は Compiler が予約 token として直接 lowering するため、context
    // builtin だが本 registry 判定の対象にはならない（ValidateBuiltinCall を出さない）。
    crate::builtin_registry::is_context_builtin(name) && !matches!(name, "print")
}

pub fn validate_context_builtin_call(
    name: &str,
    arg_count: usize,
    first_arg_is_identifier: bool,
    line: usize,
) -> Result<(), TsumugiError> {
    match name {
        "input" | "args" | "now" => check_arity_count(name, arg_count, 0, line),
        "env" => check_arity_count(name, arg_count, 1, line),
        "exit" => {
            if arg_count > 1 {
                Err(TsumugiError::runtime_with_message_id(
                    line,
                    crate::error::ErrorKind::Argument,
                    crate::stable_error::message_id::ARGUMENT_EXIT_ARITY,
                    format!("exit() は引数0〜1個ですが、{}個渡されました", arg_count),
                ))
            } else {
                Ok(())
            }
        }
        "push" | "pop" => {
            let expected = if name == "push" { 2 } else { 1 };
            check_arity_count(name, arg_count, expected, line)?;
            if first_arg_is_identifier {
                Ok(())
            } else {
                Err(TsumugiError::mutation_target_not_variable(line, name))
            }
        }
        "map" | "filter" | "each" => check_arity_count(name, arg_count, 2, line),
        _ => Ok(()),
    }
}

/// `exit(code)` の code を検証する共通ロジック（Phase 2 C7、REV-023）。tree/VM 両 engine が使う。
///
/// - arity（0〜1）は呼び出し側が既に検査済みで、ここは評価済み code を受け取る。
/// - `code` が `0..=255` の範囲外なら catch 可能な `argument` エラー（第3.4節「`exit` code範囲外」）。
/// - `has_process_exit` が false（ProcessExit 未 grant）なら catch 可能な `capability` エラー
///   （第3.4節「host function capability拒否」、`{name}` = `exit`）。OS/process へは触れない。
/// - 両方通れば `Ok(u8)` を返す。呼び出し側が `Evaluator`/`Vm` の `record_exit` で terminal 信号へ写す。
///
/// `code` の `None` は引数なし呼び出し（`exit()`）で、終了コード 0 を意味する。
pub fn resolve_exit(
    code: Option<i64>,
    has_process_exit: bool,
    line: usize,
) -> Result<u8, TsumugiError> {
    let code = code.unwrap_or(0);
    // 範囲検査を capability 検査より先に行う（第3.7節 error precedence: 引数・型を authority
    // より先に確定する。malformed 引数と authority 不足の channel を混在させない）。
    let code = u8::try_from(code).map_err(|_| TsumugiError::exit_code_out_of_range(line, code))?;
    if !has_process_exit {
        return Err(TsumugiError::capability_denied(line, "exit"));
    }
    Ok(code)
}

/// builtin 引数が Str であることを要求し、そうでなければ canonical な引数型エラーを返す。
fn require_str<'a>(
    value: &'a Value,
    builtin: &str,
    position: usize,
    line: usize,
) -> Result<&'a String, TsumugiError> {
    match value {
        Value::Str(s) => Ok(s),
        other => Err(TsumugiError::builtin_arg_type(
            line, builtin, position, "Str", other,
        )),
    }
}

// =============================================================================
// コレクション操作系
// =============================================================================

pub fn builtin_len(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("len", args, 1, line)?;
    match &args[0] {
        Value::List(v) => Ok(Value::Int(v.len() as i64)),
        Value::Str(s) => Ok(Value::Int(s.chars().count() as i64)),
        Value::Dict(m) => Ok(Value::Int(m.len() as i64)),
        other => Err(TsumugiError::builtin_arg_type(
            line,
            "len",
            1,
            "List/Str/Dict",
            other,
        )),
    }
}

/// `target[index] = value` を対象コレクションへ in-place で適用する。
///
/// ツリーウォーク評価器と VM の双方がこの関数だけを使うため、境界判定・
/// コレクション上限・エラーメッセージは両エンジンで同一になる。
/// 呼び出し側は index と value を評価し終えた後に呼ぶこと（規範評価順）。
#[deny(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn assign_index(
    target: &mut Value,
    index: &Value,
    value: Value,
    max_collection: u64,
    budget: &mut crate::budget::BudgetLedger,
    line: usize,
) -> Result<(), TsumugiError> {
    // ターゲット種別ごとに index/key と上限を検査し、正規化した IndexTarget を作る。
    // 実際の書き込みと heap の delta 課金は tracked mutation primitive に集約する
    // （REV-015 案A、§5.2）。両エンジンが同じ経路を通り parity を保つ。
    let normalized = match target {
        Value::List(list) => {
            let i = match index {
                Value::Int(n) => *n,
                other => {
                    return Err(TsumugiError::list_index_type(line, other));
                }
            };
            let actual = resolve_index(i, list.len())
                .ok_or_else(|| TsumugiError::list_index_out_of_range(line, i, list.len()))?;
            IndexTarget::ListIndex(actual)
        }
        Value::Dict(map) => {
            let key = match index {
                Value::Str(s) => s.to_string(),
                other => {
                    return Err(TsumugiError::dict_key_type(line, other));
                }
            };
            // key の検索と copy の fuel（それぞれ `ceil(key の byte 長 / 64)`。版 `6` から。fuel-bulk-charge-b2）。
            // key の型の検査の後、`max_collection_elements` の検査・複製・挿入の前に払う。
            for _ in 0..2 {
                budget
                    .charge_utf8_scan(key.len() as u64, crate::budget::ExecutionPhase::Run)
                    .map_err(|stop| {
                        crate::budget::control_stop_to_error(stop, budget.live_heap_bytes(), line)
                    })?;
            }
            if !map.contains_key(&key) {
                check_collection_size(map.len().saturating_add(1) as u64, max_collection, line)?;
            }
            IndexTarget::DictKey(key)
        }
        other => return Err(TsumugiError::index_assign_unsupported(line, other)),
    };
    // 値のネスト深度の上限（semantic-decisions §21.3）。primitive を呼ぶ前に検査する。
    value.check_element_depth(line)?;
    target
        .index_set_tracked(
            normalized,
            value,
            budget,
            crate::budget::ExecutionPhase::Run,
        )
        .map_err(|stop| crate::budget::control_stop_to_error(stop, budget.live_heap_bytes(), line))
}

pub fn builtin_push(
    args: &[Value],
    max_collection: u64,
    line: usize,
) -> Result<Value, TsumugiError> {
    check_arity("push", args, 2, line)?;
    if let Value::List(v) = &args[0] {
        check_collection_size(v.len().saturating_add(1) as u64, max_collection, line)?;
        args[1].check_element_depth(line)?;
        // COW: backing を複製して 1 要素追加し、untracked で包む。heap 課金は
        // 呼び出し側の `track_result` で行う（REV-015 案A）。
        let mut data: Vec<Value> = (**v).clone();
        data.push(args[1].clone());
        Ok(Value::List(Tracked::constant_with_depth(data)))
    } else {
        Err(TsumugiError::builtin_arg_type(
            line, "push", 1, "List", &args[0],
        ))
    }
}

pub fn builtin_pop(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("pop", args, 1, line)?;
    if let Value::List(v) = &args[0] {
        // pop は末尾要素（値）を返す。list 本体の書き戻しは呼び出し側の
        // `Value::list_pop_tracked` が行う（VM の PopBinding・tree の pop）。
        match v.last() {
            Some(last) => Ok(last.clone()),
            None => Err(TsumugiError::pop_empty_list(line)),
        }
    } else {
        Err(TsumugiError::builtin_arg_type(
            line, "pop", 1, "List", &args[0],
        ))
    }
}

pub fn builtin_pop_update(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("__pop_update", args, 1, line)?;
    if let Value::List(v) = &args[0] {
        if v.is_empty() {
            return Ok(args[0].clone());
        }
        // COW: backing を複製して末尾を除き、untracked で包む。heap 課金は
        // 呼び出し側の `track_result` で行う（REV-015 案A）。
        let mut data: Vec<Value> = (**v).clone();
        data.pop();
        Ok(Value::List(Tracked::constant_with_depth(data)))
    } else {
        Ok(args[0].clone())
    }
}

pub fn builtin_keys(
    args: &[Value],
    max_collection: u64,
    line: usize,
) -> Result<Value, TsumugiError> {
    check_arity("keys", args, 1, line)?;
    if let Value::Dict(map) = &args[0] {
        check_collection_size(map.len() as u64, max_collection, line)?;
        let keys: Vec<Value> = map.keys().map(|k| Value::str_constant(k.clone())).collect();
        Ok(Value::List(Tracked::constant(keys)))
    } else {
        Err(TsumugiError::builtin_arg_type(
            line, "keys", 1, "Dict", &args[0],
        ))
    }
}

pub fn builtin_values(
    args: &[Value],
    max_collection: u64,
    line: usize,
) -> Result<Value, TsumugiError> {
    check_arity("values", args, 1, line)?;
    if let Value::Dict(map) = &args[0] {
        check_collection_size(map.len() as u64, max_collection, line)?;
        let vals: Vec<Value> = map.values().cloned().collect();
        Ok(Value::List(Tracked::constant(vals)))
    } else {
        Err(TsumugiError::builtin_arg_type(
            line, "values", 1, "Dict", &args[0],
        ))
    }
}

pub fn builtin_has_key(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("has_key", args, 2, line)?;
    match (&args[0], &args[1]) {
        (Value::Dict(map), Value::Str(key)) => Ok(Value::Bool(map.contains_key(key.as_str()))),
        (Value::Dict(_), other) => Err(TsumugiError::builtin_arg_type(
            line, "has_key", 2, "Str", other,
        )),
        (other, _) => Err(TsumugiError::builtin_arg_type(
            line, "has_key", 1, "Dict", other,
        )),
    }
}

pub fn builtin_type(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("type", args, 1, line)?;
    let t = match &args[0] {
        Value::Int(_) => "int",
        Value::Float(_) => "float",
        Value::Str(_) => "str",
        Value::Bool(_) => "bool",
        Value::Null => "null",
        Value::List(_) => "list",
        Value::Dict(_) => "dict",
        Value::Fn { .. } | Value::VmFn { .. } => "fn",
        Value::Error { .. } => "error",
    };
    Ok(Value::str_from(t))
}

#[deny(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn builtin_slice(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("slice", args, 3, line)?;
    let start = match &args[1] {
        Value::Int(n) => n,
        other => {
            return Err(TsumugiError::builtin_arg_type(
                line, "slice", 2, "Int", other,
            ));
        }
    };
    let end = match &args[2] {
        Value::Int(n) => n,
        other => {
            return Err(TsumugiError::builtin_arg_type(
                line, "slice", 3, "Int", other,
            ));
        }
    };
    match &args[0] {
        Value::List(v) => {
            let s = clamp_position(*start, v.len());
            let e = clamp_position(*end, v.len());
            // start > end の場合は空リストを返す（パニックしない）
            if s > e {
                return Ok(Value::List(Tracked::constant(Vec::new())));
            }
            Ok(Value::List(Tracked::constant(v[s..e].to_vec())))
        }
        Value::Str(s) => {
            let chars: Vec<char> = s.chars().collect();
            let st = clamp_position(*start, chars.len());
            let en = clamp_position(*end, chars.len());
            // start > end の場合は空文字列を返す（パニックしない）
            if st > en {
                return Ok(Value::str_constant(String::new()));
            }
            Ok(Value::str_constant(
                chars[st..en].iter().collect::<String>(),
            ))
        }
        other => Err(TsumugiError::builtin_arg_type(
            line, "slice", 1, "List/Str", other,
        )),
    }
}

/// `contains` の Str・Dict 分岐（値の比較を含まないので budget 不要）。List は
/// [`builtin_contains_budgeted`] が処理する（`Vec::contains` の再帰比較は fuel を課金せず、
/// 共有 DAG で指数時間になるため使わない。issue #290）。
fn contains_non_list(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    match &args[0] {
        Value::Str(s) => {
            if let Value::Str(sub) = &args[1] {
                Ok(Value::Bool(s.contains(sub.as_str())))
            } else {
                Ok(Value::Bool(false))
            }
        }
        Value::Dict(map) => {
            if let Value::Str(key) = &args[1] {
                Ok(Value::Bool(map.contains_key(key.as_str())))
            } else {
                Ok(Value::Bool(false))
            }
        }
        other => Err(TsumugiError::builtin_arg_type(
            line,
            "contains",
            1,
            "List/Str/Dict",
            other,
        )),
    }
}

/// `contains` の budget-aware 版（issue #290、`fix-contains-budgeted-equality`）。
///
/// 第 1 引数が List のとき、先頭から順に各要素と第 2 引数を `==` と同じ
/// [`crate::budget::BudgetLedger::values_equal`] で比べ、等しい要素が見つかった時点で `true` を返す。
/// fuel 超過は `==` と同じく catch できない terminal になる。Str・Dict の挙動は
/// `contains_non_list` と同じ（値の比較を含まないので課金しない）。
pub fn builtin_contains_budgeted(
    args: &[Value],
    budget: &mut crate::budget::BudgetLedger,
    line: usize,
) -> Result<Value, TsumugiError> {
    run_bulk_to_end(bulk_start_contains(args, line)?, budget)
}

/// `sort` の budget-aware 版（REV-001 / REV-017）。
///
/// revision 0.21 以降（§17.8）は全値型を覆う単一の全順序 [`crate::value::TotalOrder`] で
/// 安定ソートする。描画文字列キーを作らず、値どうしを直接比較する（`sort([3, 10, 2])` が
/// 数値順の `[2, 3, 10]` になる）。per-element 走査課金は charge table の `1 / element`
/// （execution-control.md）を維持するため明示的に行う。文字列描画をやめることで `render_display`
/// の per-item byte 課金が sort 経路から外れ、同じ入力でも fuel 消費が 0.20 より減る
/// （§17.8.5 / §17.8.7 の観測差。charge table の値は不変）。
///
/// revision 0.20 以下は従来どおり **文字列表現比較**（`str` の Unicode コードポイント順）を
/// 維持する。各要素を `BudgetLedger::render_display` で描画し、共有 DAG の指数時間／出力を
/// fuel + per-item byte 上限で有限化してから `sort_by_key(to_string)` 相当の安定ソートを行う。
///
/// どちらの revision でも tree/VM の dispatch 境界が同じこの関数を呼び、backend 固有分岐を
/// 作らない。安定性（同順位要素は元順序を保つ）は両 revision で維持する。
pub fn builtin_sort_budgeted(
    args: &[Value],
    budget: &mut crate::budget::BudgetLedger,
    revision: crate::embedding::LanguageRevision,
    line: usize,
) -> Result<Value, TsumugiError> {
    run_bulk_to_end(bulk_start_sort(args, revision, line)?, budget)
}

pub fn builtin_reverse(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("reverse", args, 1, line)?;
    match &args[0] {
        Value::List(list) => {
            let mut rev = (**list).clone();
            rev.reverse();
            Ok(Value::List(Tracked::constant(rev)))
        }
        Value::Str(s) => Ok(Value::str_constant(s.chars().rev().collect::<String>())),
        other => Err(TsumugiError::builtin_arg_type(
            line, "reverse", 1, "List/Str", other,
        )),
    }
}

#[deny(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn builtin_range(
    args: &[Value],
    max_collection: u64,
    line: usize,
) -> Result<Value, TsumugiError> {
    check_arity("range", args, 2, line)?;
    let start = match &args[0] {
        Value::Int(n) => *n,
        other => {
            return Err(TsumugiError::builtin_arg_type(
                line, "range", 1, "Int", other,
            ));
        }
    };
    let end = match &args[1] {
        Value::Int(n) => *n,
        other => {
            return Err(TsumugiError::builtin_arg_type(
                line, "range", 2, "Int", other,
            ));
        }
    };
    range_count(start, end, max_collection, MAX_LIST_ELEMENTS).map_err(|err| match err {
        RangeError::IntOverflow => TsumugiError::int_overflow(line, "range の範囲が大きすぎます"),
        RangeError::CollectionLimit { requested } => {
            TsumugiError::collection_limit(line, requested, max_collection)
        }
    })?;
    let list: Vec<Value> = (start..end).map(Value::Int).collect();
    Ok(Value::List(Tracked::constant(list)))
}

// =============================================================================
// 文字列操作系
// =============================================================================

pub fn builtin_split(
    args: &[Value],
    max_collection: u64,
    line: usize,
) -> Result<Value, TsumugiError> {
    check_arity("split", args, 2, line)?;
    let s = require_str(&args[0], "split", 1, line)?;
    let sep = require_str(&args[1], "split", 2, line)?;
    let mut parts = Vec::new();
    for part in s.split(sep.as_str()) {
        check_collection_size(parts.len().saturating_add(1) as u64, max_collection, line)?;
        parts.push(Value::str_constant(part.to_string()));
    }
    Ok(Value::List(Tracked::constant(parts)))
}

/// `join` の budget-aware 版（REV-001）。要素を `to_string` で materialize する代わりに
/// `BudgetLedger::render_display` で描画し、共有 DAG の指数時間／出力を fuel + per-item
/// byte 上限で有限化する。tree/VM の dispatch 境界が budget を渡して呼ぶ。
pub fn builtin_join_budgeted(
    args: &[Value],
    budget: &mut crate::budget::BudgetLedger,
    line: usize,
) -> Result<Value, TsumugiError> {
    run_bulk_to_end(bulk_start_join(args, line)?, budget)
}

// =============================================================================
// callback なし bulk builtin の段階実行（fuel-bulk-chunk-yield、execution-control §4.1・§4.2）
// =============================================================================

/// 1 chunk で処理する要素数の上限（§4.1 の 256 elements）。
pub const BULK_CHUNK_ELEMENTS: usize = 256;

/// `join` の 1 chunk で buffer へ追記する byte 数の目安（§4.1 の 16 KiB）。達したら次の要素の前で区切る。
pub const BULK_CHUNK_BYTES: usize = 16 * 1024;

/// 段階実行する bulk builtin か（`join` / `contains` / `sort`）。
pub fn is_bulk_builtin(name: &str) -> bool {
    matches!(name, "join" | "contains" | "sort")
}

/// [`bulk_step`] を 1 回呼んだ結果。
pub enum BulkStep {
    /// chunk を 1 つ終えた。次の段で続きを進める（段の間が yield 可能点）。
    Continue,
    /// 完了した。値は同期経路（wrapper）の戻り値と同じ。
    Done(Value),
}

/// bulk builtin の途中状態（yield を跨いで保存する）。第 1 引数の List は `Rc` を共有し、複製しない。
/// 部分結果（`join` の buffer・`sort` の描画キー）は完了まで heap に課金しない（同期経路と同じ）。
pub struct BulkState {
    line: usize,
    phase: BulkPhase,
}

enum BulkPhase {
    /// `join`: 次の要素の index と追記途中の buffer。
    Join {
        list: Rc<crate::value::TrackedList>,
        sep: Rc<crate::value::TrackedStr>,
        next: usize,
        out: String,
    },
    /// `contains`（第 1 引数が List）: 次に比べる要素の index。
    Contains {
        list: Rc<crate::value::TrackedList>,
        needle: Value,
        next: usize,
    },
    /// `sort`（revision 0.21 以降）の走査課金（1 / element）。
    SortScan {
        list: Rc<crate::value::TrackedList>,
        next: usize,
    },
    /// `sort`（revision 0.21 以降）の比較の段。1 段で実行する（§4.2 の有界な超過）。
    SortCompare { list: Rc<crate::value::TrackedList> },
    /// `sort`（revision 0.20 以下）の描画キーの生成。
    SortKeys {
        list: Rc<crate::value::TrackedList>,
        next: usize,
        keyed: Vec<(String, Value)>,
    },
    /// 引数の検査の段で結果が決まった（`contains` の第 1 引数が List でない）。
    Ready(Value),
    /// 完了済み（`Done` を返した後）。
    Finished,
}

/// `join` の状態を作る（arity → 第 1 引数 → 区切りの順に検査する）。
pub fn bulk_start_join(args: &[Value], line: usize) -> Result<BulkState, TsumugiError> {
    check_arity("join", args, 2, line)?;
    let Value::List(list) = &args[0] else {
        return Err(TsumugiError::builtin_arg_type(
            line, "join", 1, "List", &args[0],
        ));
    };
    let Value::Str(sep) = &args[1] else {
        return Err(TsumugiError::builtin_arg_type(
            line, "join", 2, "Str", &args[1],
        ));
    };
    Ok(BulkState {
        line,
        phase: BulkPhase::Join {
            list: Rc::clone(list),
            sep: Rc::clone(sep),
            next: 0,
            out: String::new(),
        },
    })
}

/// `contains` の状態を作る。第 1 引数が List でなければ結果をこの段で決める（課金しない）。
pub fn bulk_start_contains(args: &[Value], line: usize) -> Result<BulkState, TsumugiError> {
    check_arity("contains", args, 2, line)?;
    let phase = match &args[0] {
        Value::List(list) => BulkPhase::Contains {
            list: Rc::clone(list),
            needle: args[1].clone(),
            next: 0,
        },
        _ => BulkPhase::Ready(contains_non_list(args, line)?),
    };
    Ok(BulkState { line, phase })
}

/// `sort` の状態を作る。revision 0.21 以降は走査課金 → 比較の段、0.20 以下は描画キーの生成。
pub fn bulk_start_sort(
    args: &[Value],
    revision: crate::embedding::LanguageRevision,
    line: usize,
) -> Result<BulkState, TsumugiError> {
    check_arity("sort", args, 1, line)?;
    let Value::List(list) = &args[0] else {
        return Err(TsumugiError::builtin_arg_type(
            line, "sort", 1, "List", &args[0],
        ));
    };
    let list = Rc::clone(list);
    let phase = if revision >= crate::embedding::LanguageRevision::V0_21 {
        BulkPhase::SortScan { list, next: 0 }
    } else {
        let keyed = Vec::with_capacity(list.len());
        BulkPhase::SortKeys {
            list,
            next: 0,
            keyed,
        }
    };
    Ok(BulkState { line, phase })
}

/// 名前で bulk builtin の状態を作る（tree の式 frame の dispatch の段）。
pub fn bulk_start(
    name: &str,
    args: &[Value],
    revision: crate::embedding::LanguageRevision,
    line: usize,
) -> Result<BulkState, TsumugiError> {
    match name {
        "join" => bulk_start_join(args, line),
        "contains" => bulk_start_contains(args, line),
        "sort" => bulk_start_sort(args, revision, line),
        _ => Err(TsumugiError::internal_control(
            line,
            "bulk_start on a non-bulk builtin",
        )),
    }
}

/// bulk builtin を 1 chunk 進める。課金の順序・量・エラー点は 1 段で完了まで回す同期経路と同じで、
/// chunk の境目（256 要素、`join` は 16 KiB の追記も）でだけ `Continue` を返す。要素の途中では区切らない。
pub fn bulk_step(
    state: &mut BulkState,
    budget: &mut crate::budget::BudgetLedger,
) -> Result<BulkStep, TsumugiError> {
    let line = state.line;
    let phase = crate::budget::ExecutionPhase::Run;
    let to_error = |stop| crate::budget::control_stop_to_error(stop, 0, line);
    let value = match &mut state.phase {
        BulkPhase::Join {
            list,
            sep,
            next,
            out,
        } => {
            let (start, start_len) = (*next, out.len());
            while let Some(item) = list.get(*next) {
                if *next - start >= BULK_CHUNK_ELEMENTS || out.len() - start_len >= BULK_CHUNK_BYTES
                {
                    return Ok(BulkStep::Continue);
                }
                // 要素と区切りを 1 つの buffer へ順に書き出し、書き足すたびに累積長を確かめる。
                if *next > 0 {
                    out.push_str(sep);
                    budget
                        .check_single_string_len(Some(out.len() as u64), phase)
                        .map_err(to_error)?;
                }
                budget
                    .render_display_append(out, item, phase)
                    .map_err(to_error)?;
                *next += 1;
            }
            Value::str_constant(std::mem::take(out))
        }
        BulkPhase::Contains { list, needle, next } => {
            let start = *next;
            while let Some(item) = list.get(*next) {
                if *next - start >= BULK_CHUNK_ELEMENTS {
                    return Ok(BulkStep::Continue);
                }
                let equal = budget.values_equal(item, needle, phase).map_err(to_error)?;
                *next += 1;
                if equal {
                    state.phase = BulkPhase::Finished;
                    return Ok(BulkStep::Done(Value::Bool(true)));
                }
            }
            Value::Bool(false)
        }
        BulkPhase::SortScan { list, next } => {
            // 要素数ぶんの走査課金（§17.8.5 の 1 / element）を chunk ごとに行う。
            let end = list.len().min(*next + BULK_CHUNK_ELEMENTS);
            while *next < end {
                budget.charge_fuel(1, phase).map_err(to_error)?;
                *next += 1;
            }
            if *next < list.len() {
                return Ok(BulkStep::Continue);
            }
            state.phase = BulkPhase::SortCompare {
                list: Rc::clone(list),
            };
            return Ok(BulkStep::Continue);
        }
        BulkPhase::SortCompare { list } => {
            // REV-017: 全順序 TotalOrder で値どうしを直接比較する（描画キーを作らない）。
            // 失敗を返せる自前の安定マージソート（`stable_merge_sort_by`）で整列し、最初の
            // `ControlStop` でその場で整列をやめて error へ写す（fuel-bulk-charge-b3、#705-Q1 = A）。
            // 同順位要素は元順序を保つ。
            let sorted: Vec<Value> = (***list).clone();
            let sorted = stable_merge_sort_by(sorted, &mut |a: &Value, b: &Value| {
                crate::value::TotalOrder::compare_budgeted(a, b, budget, phase)
            })
            .map_err(to_error)?;
            Value::List(Tracked::constant(sorted))
        }
        BulkPhase::SortKeys { list, next, keyed } => {
            // revision <= 0.20: 各要素の描画キーを budget-aware に生成する（materialize 前に打ち切る）。
            let end = list.len().min(*next + BULK_CHUNK_ELEMENTS);
            while *next < end {
                let v = &list[*next];
                let key = budget.render_display(v, phase).map_err(to_error)?;
                keyed.push((key, v.clone()));
                *next += 1;
            }
            if *next < list.len() {
                return Ok(BulkStep::Continue);
            }
            // 安定ソート（`stable_merge_sort_by`）。キーが同じ要素は元の順序を保ち、
            // sort_by_key(to_string) と同一の並びになる。比較 1 回ごとに、比べる前に 2 つの
            // 描画キーの `ceil(min(左, 右の byte 長) / 64)` を払う（版 `7` から。fuel-bulk-charge-b3）。
            let keyed = std::mem::take(keyed);
            let keyed =
                stable_merge_sort_by(keyed, &mut |a: &(String, Value), b: &(String, Value)| {
                    budget.charge_str_compare(a.0.len(), b.0.len(), phase)?;
                    Ok(a.0.cmp(&b.0))
                })
                .map_err(to_error)?;
            let sorted: Vec<Value> = keyed.into_iter().map(|(_, v)| v).collect();
            Value::List(Tracked::constant(sorted))
        }
        BulkPhase::Ready(_) => match std::mem::replace(&mut state.phase, BulkPhase::Finished) {
            BulkPhase::Ready(value) => value,
            _ => {
                return Err(TsumugiError::internal_control(line, "bulk ready state"));
            }
        },
        BulkPhase::Finished => {
            return Err(TsumugiError::internal_control(
                line,
                "bulk_step after completion",
            ));
        }
    };
    state.phase = BulkPhase::Finished;
    Ok(BulkStep::Done(value))
}

/// [`bulk_step`] を完了まで回す（同期経路・VM の wrapper）。
fn run_bulk_to_end(
    mut state: BulkState,
    budget: &mut crate::budget::BudgetLedger,
) -> Result<Value, TsumugiError> {
    loop {
        if let BulkStep::Done(value) = bulk_step(&mut state, budget)? {
            return Ok(value);
        }
    }
}

/// `to_str` の budget-aware 版（REV-001）。`to_string` の代わりに
/// `BudgetLedger::render_display` で描画し、共有 DAG の指数時間／出力を有限化する。
pub fn builtin_to_str_budgeted(
    args: &[Value],
    budget: &mut crate::budget::BudgetLedger,
    line: usize,
) -> Result<Value, TsumugiError> {
    check_arity("to_str", args, 1, line)?;
    let rendered = budget
        .render_display(&args[0], crate::budget::ExecutionPhase::Run)
        .map_err(|stop| crate::budget::control_stop_to_error(stop, 0, line))?;
    Ok(Value::str_constant(rendered))
}

pub fn builtin_trim(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("trim", args, 1, line)?;
    let s = require_str(&args[0], "trim", 1, line)?;
    Ok(Value::str_constant(s.trim().to_string()))
}

pub fn builtin_upper(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("upper", args, 1, line)?;
    let s = require_str(&args[0], "upper", 1, line)?;
    Ok(Value::str_constant(s.to_uppercase()))
}

pub fn builtin_lower(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("lower", args, 1, line)?;
    let s = require_str(&args[0], "lower", 1, line)?;
    Ok(Value::str_constant(s.to_lowercase()))
}

pub fn builtin_starts_with(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("starts_with", args, 2, line)?;
    let s = require_str(&args[0], "starts_with", 1, line)?;
    let prefix = require_str(&args[1], "starts_with", 2, line)?;
    Ok(Value::Bool(s.starts_with(prefix.as_str())))
}

pub fn builtin_ends_with(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("ends_with", args, 2, line)?;
    let s = require_str(&args[0], "ends_with", 1, line)?;
    let suffix = require_str(&args[1], "ends_with", 2, line)?;
    Ok(Value::Bool(s.ends_with(suffix.as_str())))
}

pub fn builtin_replace(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("replace", args, 3, line)?;
    let s = require_str(&args[0], "replace", 1, line)?;
    let old = require_str(&args[1], "replace", 2, line)?;
    let new = require_str(&args[2], "replace", 3, line)?;
    Ok(Value::str_constant(s.replace(old.as_str(), new.as_str())))
}

/// `replace` の結果の byte 長 `s_len + m × (new_len − old_len)`（`m` は一致の数）。
/// u64 に収まらなければ `None`（§7.1 の overflow）。途中は u128 で求めるので wrap しない。
pub fn replace_result_len(s_len: u64, m: u64, old_len: u64, new_len: u64) -> Option<u64> {
    let total = u128::from(s_len) + u128::from(m) * u128::from(new_len);
    let removed = u128::from(m) * u128::from(old_len);
    u64::try_from(total.checked_sub(removed)?).ok()
}

/// `replace` の budget-aware 版。結果を作る前に長さを求めて `max_single_string_bytes` と比べ、
/// 超えるなら結果を作らずに `SingleStringBytes` 超過で止まる（`requested` = 結果の長さ）。
pub fn builtin_replace_budgeted(
    args: &[Value],
    budget: &mut crate::budget::BudgetLedger,
    line: usize,
) -> Result<Value, TsumugiError> {
    check_arity("replace", args, 3, line)?;
    let s = require_str(&args[0], "replace", 1, line)?;
    let old = require_str(&args[1], "replace", 2, line)?;
    let new = require_str(&args[2], "replace", 3, line)?;
    // `str::replace` と同じ、左から重ならずに取る一致の数（空パターンは文字数 + 1）。
    let m = s.matches(old.as_str()).count() as u64;
    let len = replace_result_len(s.len() as u64, m, old.len() as u64, new.len() as u64);
    budget
        .check_single_string_len(len, crate::budget::ExecutionPhase::Run)
        .map_err(|stop| crate::budget::control_stop_to_error(stop, 0, line))?;
    Ok(Value::str_constant(s.replace(old.as_str(), new.as_str())))
}

// =============================================================================
// 型変換・数値系
// =============================================================================

/// Float→Int 変換の丸めモード（AUD-036）。
#[derive(Clone, Copy)]
enum RoundMode {
    /// 0 方向へ切り捨て（`to_int`）
    TowardZero,
    /// 負の無限大方向（`floor`）
    Floor,
    /// 正の無限大方向（`ceil`）
    Ceil,
    /// 最も近い整数、中間は 0 から遠い側（`round`）
    Nearest,
}

/// finite な Float を丸めて i64 へ変換する。NaN・±Infinity・i64 範囲外は
/// `conversion` エラーにする（AUD-036）。lossy な `as i64` を使わず、丸め後の
/// 数学値が半開区間 `[-2^63, 2^63)` に入ることを検査してから変換する。
///
/// `i64::MAX as f64` は 2^63 へ丸められるため、上端 2^63 は表現できず受理しない。
/// 下端 `-2^63`（= `i64::MIN`）は f64 で正確に表現できるため受理する。
///
/// これは Float→Int 変換の検査層であり、Float の bit canonicalization
/// （[`crate::determinism::canonicalize_float`]）とは別層。入力 NaN は canonical かどうかに
/// 関わらず一律にエラーへ落とすため、挙動は本 Slice で不変。
fn checked_float_to_i64(
    value: f64,
    mode: RoundMode,
    builtin: &str,
    line: usize,
) -> Result<i64, TsumugiError> {
    if value.is_nan() {
        return Err(TsumugiError::runtime_with_message_id(
            line,
            crate::error::ErrorKind::Conversion,
            crate::stable_error::message_id::CONVERSION_FLOAT_TO_INT,
            format!("{builtin} で Int に変換できません: NaN"),
        ));
    }
    if value.is_infinite() {
        return Err(TsumugiError::runtime_with_message_id(
            line,
            crate::error::ErrorKind::Conversion,
            crate::stable_error::message_id::CONVERSION_FLOAT_TO_INT,
            format!("{builtin} で Int に変換できません: 非有限値"),
        ));
    }

    let rounded = match mode {
        RoundMode::TowardZero => value.trunc(),
        RoundMode::Floor => value.floor(),
        RoundMode::Ceil => value.ceil(),
        RoundMode::Nearest => value.round(),
    };

    // 半開区間 [-2^63, 2^63) を境界で判定する。上端 2^63 は i64 で表現できない。
    // 定数は f64 で正確に表現できる 2 の冪なので比較は厳密。
    const MIN: f64 = -9_223_372_036_854_775_808.0; // -2^63 = i64::MIN
    const LIMIT: f64 = 9_223_372_036_854_775_808.0; // 2^63（受理しない上端）
    if !(MIN..LIMIT).contains(&rounded) {
        return Err(TsumugiError::runtime_with_message_id(
            line,
            crate::error::ErrorKind::Conversion,
            crate::stable_error::message_id::CONVERSION_FLOAT_TO_INT,
            format!("{builtin} で Int に変換できません: i64 範囲外"),
        ));
    }

    Ok(rounded as i64)
}

/// OS が返す `u64` のファイルサイズを i64 へ変換する。`i64::MAX` を超える場合は
/// wrap・負値を返さず `int_overflow` エラーにする（AUD-036）。
fn checked_file_size_to_i64(size: u64, line: usize) -> Result<i64, TsumugiError> {
    i64::try_from(size).map_err(|_| {
        TsumugiError::runtime_with_message_id(
            line,
            crate::error::ErrorKind::IntOverflow,
            crate::stable_error::message_id::INT_OVERFLOW_FILE_SIZE,
            "ファイルサイズを Int で表現できません",
        )
    })
}

pub fn builtin_to_int(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("to_int", args, 1, line)?;
    match &args[0] {
        Value::Int(n) => Ok(Value::Int(*n)),
        Value::Float(f) => Ok(Value::Int(checked_float_to_i64(
            *f,
            RoundMode::TowardZero,
            "to_int",
            line,
        )?)),
        Value::Bool(b) => Ok(Value::Int(if *b { 1 } else { 0 })),
        Value::Str(s) => s.parse::<i64>().map(Value::Int).map_err(|_| {
            TsumugiError::runtime_with_message_id(
                line,
                crate::error::ErrorKind::Conversion,
                crate::stable_error::message_id::CONVERSION_TO_INT,
                "to_int で Int に変換できません: 数値として解釈できません",
            )
        }),
        other => Err(TsumugiError::builtin_arg_type(
            line,
            "to_int",
            1,
            "Int/Float/Bool/Str",
            other,
        )),
    }
}

pub fn builtin_to_float(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("to_float", args, 1, line)?;
    match &args[0] {
        Value::Float(f) => Ok(Value::Float(crate::determinism::canonicalize_float(*f))),
        Value::Int(n) => Ok(Value::Float(crate::determinism::canonicalize_float(
            *n as f64,
        ))),
        Value::Str(s) => crate::determinism::parse_float(s)
            .map(Value::Float)
            .map_err(|_| {
                TsumugiError::runtime_with_message_id(
                    line,
                    crate::error::ErrorKind::Conversion,
                    crate::stable_error::message_id::CONVERSION_TO_FLOAT,
                    "to_float で Float に変換できません: 数値として解釈できません",
                )
            }),
        other => Err(TsumugiError::builtin_arg_type(
            line,
            "to_float",
            1,
            "Int/Float/Str",
            other,
        )),
    }
}

pub fn builtin_abs(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("abs", args, 1, line)?;
    match &args[0] {
        Value::Int(n) => n
            .checked_abs()
            .map(|v| Ok(Value::Int(v)))
            .unwrap_or_else(|| {
                Err(TsumugiError::int_overflow(
                    line,
                    "abs の結果が表現できません",
                ))
            }),
        Value::Float(f) => Ok(Value::Float(crate::determinism::canonicalize_float(
            f.abs(),
        ))),
        other => Err(TsumugiError::builtin_arg_type(
            line,
            "abs",
            1,
            "Int/Float",
            other,
        )),
    }
}

/// min / max の共通実装（REV-003）。
///
/// NumericOrder で厳密比較し、選択した operand を**元の型のまま**返す
/// （Int を渡せば Int が返る）。同値時は第 1 引数を返す。いずれかが NaN の
/// ときは canonical NaN（[`crate::determinism::canonical_nan`]）を返す。
fn builtin_min_max(
    name: &str,
    args: &[Value],
    line: usize,
    want_min: bool,
) -> Result<Value, TsumugiError> {
    check_arity(name, args, 2, line)?;
    // 型検査は第1・第2引数の順で行い、非数値を早期に拒否する。
    if !matches!(args[0], Value::Int(_) | Value::Float(_)) {
        return Err(TsumugiError::builtin_arg_type(
            line,
            name,
            1,
            "Int/Float",
            &args[0],
        ));
    }
    if !matches!(args[1], Value::Int(_) | Value::Float(_)) {
        return Err(TsumugiError::builtin_arg_type(
            line,
            name,
            2,
            "Int/Float",
            &args[1],
        ));
    }

    match NumericOrder::compare(&args[0], &args[1]) {
        // NaN が絡む場合は canonical NaN を返す。
        Some(NumericOrdering::UnorderedNaN) | None => {
            Ok(Value::Float(crate::determinism::canonical_nan()))
        }
        Some(NumericOrdering::Equal) => Ok(args[0].clone()),
        Some(NumericOrdering::Less) => {
            // args[0] < args[1]
            Ok(if want_min {
                args[0].clone()
            } else {
                args[1].clone()
            })
        }
        Some(NumericOrdering::Greater) => {
            // args[0] > args[1]
            Ok(if want_min {
                args[1].clone()
            } else {
                args[0].clone()
            })
        }
    }
}

pub fn builtin_min(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    builtin_min_max("min", args, line, true)
}

pub fn builtin_max(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    builtin_min_max("max", args, line, false)
}

pub fn builtin_floor(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("floor", args, 1, line)?;
    match &args[0] {
        Value::Float(f) => Ok(Value::Int(checked_float_to_i64(
            *f,
            RoundMode::Floor,
            "floor",
            line,
        )?)),
        Value::Int(n) => Ok(Value::Int(*n)),
        other => Err(TsumugiError::builtin_arg_type(
            line,
            "floor",
            1,
            "Int/Float",
            other,
        )),
    }
}

pub fn builtin_ceil(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("ceil", args, 1, line)?;
    match &args[0] {
        Value::Float(f) => Ok(Value::Int(checked_float_to_i64(
            *f,
            RoundMode::Ceil,
            "ceil",
            line,
        )?)),
        Value::Int(n) => Ok(Value::Int(*n)),
        other => Err(TsumugiError::builtin_arg_type(
            line,
            "ceil",
            1,
            "Int/Float",
            other,
        )),
    }
}

pub fn builtin_round(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("round", args, 1, line)?;
    match &args[0] {
        Value::Float(f) => Ok(Value::Int(checked_float_to_i64(
            *f,
            RoundMode::Nearest,
            "round",
            line,
        )?)),
        Value::Int(n) => Ok(Value::Int(*n)),
        other => Err(TsumugiError::builtin_arg_type(
            line,
            "round",
            1,
            "Int/Float",
            other,
        )),
    }
}

// =============================================================================
// 日時系
// =============================================================================

pub fn builtin_format_time(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_arity("format_time", args, 2, line)?;
    let Value::Int(ts) = &args[0] else {
        return Err(TsumugiError::builtin_arg_type(
            line,
            "format_time",
            1,
            "Int",
            &args[0],
        ));
    };
    let fmt = require_str(&args[1], "format_time", 2, line)?;
    Ok(Value::str_constant(format_unix_timestamp(*ts, fmt)))
}

// =============================================================================
// 標準出力
// =============================================================================

// script の `print` による標準出力書き込みは C4（Phase 2）で [`resolve_print`] 経由の
// Stdout adapter（[`crate::capability::SystemOutput`] 等）へ移した。broken pipe を panic
// させず構造化エラー化する挙動（AUD-035）は adapter の `write_all` が引き継ぐ。

// =============================================================================
// ファイルI/O系（サンドボックスチェック付き）
// =============================================================================

/// この builtin が host 境界（filesystem 等）を越える host call として回数と byte を課金される
/// かどうか（§6.1、REV-015 Slice 2、fix-fs-builtin-host-call-charge）。
///
/// stdio（`print` / `input`）は各 engine が固有実装を持ち、`charge_output` /
/// `charge_input_call` / `charge_input_bytes` で別途課金するためここには含めない。filesystem builtin の 14 個すべて
/// （[`is_filesystem_builtin`]）が capability 判定・adapter の呼び出しの前に host call として
/// 課金される。env・clock 等その他の host 境界 builtin の課金は本関数の範囲外。
pub fn is_host_call_builtin(name: &str) -> bool {
    is_filesystem_builtin(name)
}

/// 実行時監査の host-call triple（`HostCallStarted` → `CapabilityDecision` →
/// `HostCallFinished`）と、その前の `BudgetCharged` の flush を出す builtin かどうか。
///
/// 課金（[`is_host_call_builtin`]）とは別の述語だが、集合は同じ（`audit-fs-builtin-scope`）で、
/// filesystem builtin の 14 個すべて（[`is_filesystem_builtin`]）が真。
pub fn emits_host_call_triple(name: &str) -> bool {
    is_filesystem_builtin(name)
}

/// 外部の状態を変える filesystem builtin か（`effect_status` が `Committed` / `Unknown` になりうる
/// 向き。`audit-fs-builtin-scope` Q4 = A）。読むだけの builtin と Deny は `None`。
fn is_mutating_fs_builtin(name: &str) -> bool {
    matches!(
        name,
        "write_file" | "append_file" | "mkdir" | "remove" | "remove_dir" | "remove_tree" | "rename"
    )
}

/// host call の request payload byte 長（host へ渡す内容）。§6.1、REV-015 Slice 2。
///
/// write/append は書き込む内容の byte 長、他の filesystem builtin は request payload を持たない
/// ため 0。path 引数の byte は request に含めない（write 内容だけを payload とする）。
///
/// write/append の第 2 引数は [`render_fs_content_budgeted`] で `Str` へ描画済みであること
/// （境界が request 課金の前に必ず通す）。`Str` 以外は予算を見ない描画をしないため 0 とする。
pub fn host_call_request_bytes(name: &str, args: &[Value]) -> u64 {
    match name {
        "write_file" | "append_file" => match args.get(1) {
            Some(Value::Str(s)) => s.len() as u64,
            _ => 0,
        },
        _ => 0,
    }
}

/// write/append の第 2 引数が `Str` でなければ、予算付きの `render_display` で 1 回だけ描画し、
/// 描画結果の `Str` で `args[1]` を置き換える（execution-control §6.1・§7、issue #356）。
///
/// request bytes の算出・`dispatch_fs` の書き込み内容・監査の request body は、この 1 回の描画
/// 結果を共有する。描画は fuel と `max_single_string_bytes` で有限に止まり、`ControlStop` は
/// 呼び出し側が terminal にする。`Str` 引数・引数 2 未満・他の builtin では何もしない。
pub fn render_fs_content_budgeted(
    name: &str,
    args: &mut [Value],
    budget: &mut crate::budget::BudgetLedger,
) -> Result<(), crate::budget::ControlStop> {
    if !matches!(name, "write_file" | "append_file") {
        return Ok(());
    }
    if let Some(content) = args.get_mut(1)
        && !matches!(content, Value::Str(_))
    {
        let rendered = budget.render_display(content, crate::budget::ExecutionPhase::Run)?;
        *content = Value::str_constant(rendered);
    }
    Ok(())
}

/// host call の response payload byte 長（host から受け取る内容）。§6.1、REV-015 Slice 2。
///
/// read_file は読み込んだ文字列の byte 長、read_lines は各行の byte 長の合計、list_dir は
/// 返した名前の byte 長の合計。他の builtin は response payload を持たないため 0（返り値の
/// `Bool` / `Int` は payload ではない）。
pub fn host_call_response_bytes(name: &str, result: &Value) -> u64 {
    match name {
        "read_file" => match result {
            Value::Str(s) => s.len() as u64,
            _ => 0,
        },
        "read_lines" | "list_dir" => match result {
            Value::List(items) => items
                .iter()
                .map(|v| match v {
                    Value::Str(s) => s.len() as u64,
                    _ => 0,
                })
                .fold(0u64, |acc, n| acc.saturating_add(n)),
            _ => 0,
        },
        _ => 0,
    }
}

/// Identifier class（capability 名・host function 名・rule ID 等）を既定 policy で畳んだ
/// `AuditField` を作る（§9.1 / ユーザー判断 A＝(イ)）。Reveal 既定では UTF-8 text を `Revealed`、
/// policy が omit/hash 設定なら `Omitted` に畳む（[`crate::audit::fold_audit_field`] が一元管理）。
fn identifier_field(
    policy: &crate::audit::RedactionPolicy,
    value: &str,
) -> crate::audit::AuditField {
    use crate::audit::{AuditFieldClass, AuditScalar, AuditValue, fold_audit_field};
    fold_audit_field(
        policy,
        AuditFieldClass::Identifier,
        crate::audit::cbor::utf8_len(value),
        None,
        Some(AuditValue::Scalar(AuditScalar::Utf8(value.to_string()))),
    )
}

/// host call の body 値（R-1b）。Reveal 条件を満たすときだけ組む（[`host_call_body_values`]）。
pub(crate) struct HostCallBodies {
    /// request 側の自由文（write/append の書き込み内容）。
    pub(crate) request: Option<crate::audit::AuditValue>,
    /// response 側の自由文（read の読み込み内容）。
    pub(crate) response: Option<crate::audit::AuditValue>,
    /// request body の `original_bytes`（借用のまま 1 回だけ測った値）。
    pub(crate) request_original_bytes: u64,
    /// response body の `original_bytes`（同上）。
    pub(crate) response_original_bytes: u64,
}

/// 先頭の Str 引数（requested path）。無ければ（引数型エラー等）`None`。
fn requested_path(args: &[Value]) -> Option<&str> {
    match args.first() {
        Some(Value::Str(s)) => Some(s.as_str()),
        _ => None,
    }
}

/// write/append の第 2 引数（書き込み内容。境界で描画済みの `Str`）。
fn request_text<'a>(name: &str, args: &'a [Value]) -> Option<&'a str> {
    match (name, args.get(1)) {
        ("write_file" | "append_file", Some(Value::Str(s))) => Some(s.as_str()),
        _ => None,
    }
}

/// request body の `original_bytes`（redaction 前の値の §9.2 encoding の長さ。借用のまま測る）。
/// `AuditValue` へ写せない（内容が無い・`Str` でない）ときは 0（判断 Q2 = A）。
fn request_original_bytes(name: &str, args: &[Value]) -> u64 {
    request_text(name, args).map_or(0, crate::audit::cbor::utf8_len)
}

/// response body の `original_bytes`。`read_file` は文字列、`read_lines` / `list_dir` は各要素を
/// `Revealed` の Body 要素とした `Sequence` の encode 長（借用のまま測る）、`file_size` /
/// `is_file` / `is_dir` / `path_exists` は返した `Int` / `Bool` の scalar の encode 長。
/// それ以外（状態を変える builtin の `true` を含む）・失敗は 0。
fn response_original_bytes(name: &str, result: &Result<Value, TsumugiError>) -> u64 {
    use crate::audit::cbor::{StrLinesRef, measure, utf8_len};
    match (name, result) {
        ("read_file", Ok(Value::Str(s))) => utf8_len(s.as_str()),
        ("read_lines" | "list_dir", Ok(Value::List(items))) => {
            measure(&StrLinesRef(items.as_slice()))
        }
        ("file_size" | "is_file" | "is_dir" | "path_exists", Ok(value)) => {
            fs_scalar_body(value).map_or(0, |v| measure(&v))
        }
        _ => 0,
    }
}

/// metadata 系 builtin の返り値（`Int` / `Bool`）を response body の scalar へ写す。
fn fs_scalar_body(value: &Value) -> Option<crate::audit::AuditValue> {
    use crate::audit::{AuditScalar, AuditValue};
    match value {
        Value::Int(n) => Some(AuditValue::Scalar(AuditScalar::Int(*n))),
        Value::Bool(b) => Some(AuditValue::Scalar(AuditScalar::Bool(*b))),
        _ => None,
    }
}

/// body allow-list Reveal（§9.1、R-1b）に渡す本文値を組む。各 body の `AuditFieldKey`
/// （operation=host function 名・direction・field=`"body"`／arguments は index 文字列）が
/// [`crate::audit::RedactionPolicy::allows_body_reveal`] を、借用の値で測った新しい
/// `original_bytes`（CBOR header を含む長さ）で満たすものだけ値を複製する。既定 policy と上限を
/// 超える本文では何も複製しない（audit-strict-cbor-c3、判断 Q3c = A・#650 Q1 = A）。
pub(crate) fn host_call_body_values(
    name: &str,
    args: &[Value],
    result: &Result<Value, TsumugiError>,
    policy: &crate::audit::RedactionPolicy,
) -> HostCallBodies {
    use crate::audit::{AuditDirection, AuditField, AuditFieldClass, AuditFieldKey};
    use crate::audit::{AuditScalar, AuditValue};
    let key = |direction, field: &str| AuditFieldKey {
        operation: name.to_string(),
        direction,
        field: field.to_string(),
    };
    let utf8 = |s: &str| AuditValue::Scalar(AuditScalar::Utf8(s.to_string()));
    let request_bytes = request_original_bytes(name, args);
    let response_bytes = response_original_bytes(name, result);
    let mut bodies = HostCallBodies {
        request: None,
        response: None,
        request_original_bytes: request_bytes,
        response_original_bytes: response_bytes,
    };
    if matches!(name, "write_file" | "append_file")
        && (policy.allows_body_reveal(&key(AuditDirection::Request, "body"), request_bytes)
            || policy.allows_body_reveal(&key(AuditDirection::Request, "1"), request_bytes))
    {
        bodies.request = request_text(name, args).map(utf8);
    }
    if policy.allows_body_reveal(&key(AuditDirection::Response, "body"), response_bytes) {
        bodies.response = match (name, result) {
            ("read_file", Ok(Value::Str(s))) => Some(utf8(s.as_str())),
            // read_lines は各行を独立の Body 要素として並びを保つ（行の結合で内容を変えない）。
            ("read_lines" | "list_dir", Ok(Value::List(items))) => Some(AuditValue::Sequence(
                items
                    .iter()
                    .filter_map(|v| match v {
                        Value::Str(s) => Some(AuditField::Revealed {
                            class: AuditFieldClass::Body,
                            value: utf8(s.as_str()),
                            original_bytes: crate::audit::cbor::utf8_len(s.as_str()),
                        }),
                        _ => None,
                    })
                    .collect(),
            )),
            ("file_size" | "is_file" | "is_dir" | "path_exists", Ok(value)) => {
                fs_scalar_body(value)
            }
            _ => None,
        };
    }
    bodies
}

/// filesystem host call 1 件を監査 lifecycle triple（§7.2/§8）へ分類する純関数。
///
/// 設計正本は [`docs/determinism-and-audit.md`](../docs/determinism-and-audit.md) §7.2（event
/// schema・`effect_status` 意味）/ §8（emission 順序）/ §9（redaction 既定）である。tree backend の
/// host-call 境界（[`dispatch_fs`]）が返した `result` を受け取り、`HostCallStarted` →
/// `CapabilityDecision` → `HostCallFinished` の順に 3 event を構築して返す。tree と VM が同じ payload を組む（[`fs_host_call_triple`]）。
///
/// `id` は 1 host call へ発番した単調 operation id で、`operation_id` と `call_id`（fs 操作は
/// host call なので `Some`）に同値で使う（§7.2 の triple ID 再利用）。
///
/// # 分類（§7.2）
///
/// - **Deny**: `dispatch_fs` が `filesystem_denied`（`ErrorKind::Sandbox`）を返した場合、または
///   capability lookup 前の path lexical error（`ErrorKind::Argument`）。外部効果は発生していない。
///   `CapabilityDecision.decision = Deny`、`HostCallFinished { outcome: Denied, effect_status: None }`。
/// - **HostError**: adapter/OS call が失敗（`ErrorKind::Host`）。`decision = Allow`（認可は通り
///   adapter まで到達した）、`HostCallFinished.outcome = HostError`。`effect_status` は方向依存:
///     - read 系（`read_file` / `read_lines`）は mutation しないので `None`。
///     - write 系（`write_file` / `append_file`）は部分適用があり得るため `Unknown`（§7.2
///       「crash recovery で prepare だけ残る entry は Unknown 相当」の方針に合わせ、失敗時に
///       副作用が残り得る方向を Unknown とする）。
/// - **Success**: `Ok`。`decision = Allow`、`outcome = Success`。`effect_status` は方向依存:
///     - read 系は外部 mutation がないので `None`。
///     - write 系は commit 済みなので `Committed`。
///
/// # payload（§9.1 redaction・R-1a 既定 policy）
///
/// 既定 policy を [`crate::audit::fold_audit_field`] で適用して §9.1 の `AuditField` ツリーへ
/// 畳む。path は Path class なので Allow では canonical label の `HmacSha256`（生 path を漏らさ
/// ない）・Deny では `Omitted`（label の有無を問わず raw/label 非露出）。request/response body は
/// Body class で、既定 policy では常に `Omitted`（allow-list Reveal は R-1b、`fold_body_field`）。`arguments` は外側
/// `Revealed{class:Public, Sequence}`（個数と並びだけ開示）で各要素を Path/Body へ畳む。
/// `function` / `capability` / `action` / `rule_id` は Identifier class（既定 Reveal）で載せる
/// （ユーザー判断 A＝(イ)）。`error_code` は安定 `ErrorCode` 文字列（`ErrorKind::as_str`）で
/// script 可視 message は載せない（§9 意図）。
///
/// `args` は評価済みの引数で、requested path（先頭の `Str`）・write の内容（第 2 引数）・`result` の
/// 本文の `original_bytes` を借用のまま測るのに使う。`request_bytes` / `response_bytes` は event の
/// field（I/O の原本の byte 長）で `original_bytes` とは別の量。`bodies` は Reveal 候補の本文値
/// （[`host_call_body_values`]）で、`None` の body は `Omitted` になる。
#[allow(clippy::too_many_arguments)]
pub(crate) fn host_call_triple_with_bodies(
    id: u64,
    name: &str,
    args: &[Value],
    result: &Result<Value, TsumugiError>,
    request_bytes: u64,
    response_bytes: u64,
    policy: &crate::audit::RedactionPolicy,
    label: Option<&str>,
    destination_label: Option<&str>,
    bodies: HostCallBodies,
) -> [crate::audit::AuditEvent; 3] {
    use crate::audit::{
        AuditDirection, AuditEvent, AuditField, AuditFieldClass, AuditFieldKey, AuditPayload,
        AuditValue, CapabilityDecisionKind, EffectStatus, HostCallOutcome, fold_audit_field,
        fold_body_field,
    };
    use crate::error::ErrorKind;
    use std::collections::BTreeMap;

    let is_write = matches!(name, "write_file" | "append_file");
    let is_mutating = is_mutating_fs_builtin(name);
    let is_rename = name == "rename";
    // `original_bytes` は redaction 前の値の §9.2 encoding の長さ（audit-strict-cbor-c3）。
    // 借用した値のまま size pass で測り、本文・path を複製しない。
    let requested_path = requested_path(args);
    let request_text = request_text(name, args);
    // path 引数の個数（rename だけ 2 つ、他は 1 つ）。index ごとの requested path の encode 長。
    let path_arg_count = if is_rename { 2 } else { 1 };
    let path_arg_text = |index: usize| match args.get(index) {
        Some(Value::Str(s)) => Some(s.as_str()),
        _ => None,
    };
    let path_arg_len = |index: usize| path_arg_text(index).map_or(0, crate::audit::cbor::utf8_len);
    let path_original_bytes = requested_path.map_or(0, crate::audit::cbor::utf8_len);
    let HostCallBodies {
        request: request_body,
        response: response_body,
        request_original_bytes,
        response_original_bytes,
    } = bodies;

    // decision / outcome / effect_status / error_code / rule_id を分類する（audit-fs-builtin-scope
    // Q3 = A・Q4 = A）。decision は error kind でなく label の有無（`fs_route` が通り、追加の operation
    // 検査でも Deny に戻していない）で決める。Allow の `Err` は kind によらず `HostError`、
    // `error_code` はその kind の文字列。`effect_status` は状態を変える builtin だけが
    // Success で `Committed`・HostError で `Unknown`、読むだけの builtin と Deny は `None`。
    let allow = label.is_some() || result.is_ok();
    let (decision, outcome, effect_status, error_code, rule_id) = match result {
        Ok(_) => (
            CapabilityDecisionKind::Allow,
            HostCallOutcome::Success,
            if is_mutating {
                EffectStatus::Committed
            } else {
                EffectStatus::None
            },
            None,
            "mount-granted".to_string(),
        ),
        Err(error) if allow => (
            CapabilityDecisionKind::Allow,
            HostCallOutcome::HostError,
            if is_mutating {
                EffectStatus::Unknown
            } else {
                EffectStatus::None
            },
            error.kind().map(|kind| kind.as_str().to_string()),
            "mount-granted".to_string(),
        ),
        Err(error) => match error.kind() {
            // path lexical error（capability lookup 前）。外部効果なし＝Deny 扱い。
            Some(kind @ ErrorKind::Argument) => (
                CapabilityDecisionKind::Deny,
                HostCallOutcome::Denied,
                EffectStatus::None,
                Some(kind.as_str().to_string()),
                "invalid-path".to_string(),
            ),
            // filesystem_denied（mount 未登録・op 未 grant・sandbox 範囲外）。既定の deny。
            Some(kind) => (
                CapabilityDecisionKind::Deny,
                HostCallOutcome::Denied,
                EffectStatus::None,
                Some(kind.as_str().to_string()),
                "deny-by-default".to_string(),
            ),
            // kind なし（parse error 等）は到達しない想定だが、fail-safe に deny 扱い。
            None => (
                CapabilityDecisionKind::Deny,
                HostCallOutcome::Denied,
                EffectStatus::None,
                None,
                "deny-by-default".to_string(),
            ),
        },
    };

    // §9.1 redaction tree（既定 policy）を適用して payload を組む。畳み規則はすべて
    // `fold_audit_field` へ集約する（Secret は常に Omit、Path は HMAC mode だけ digest ほか、
    // R-1 スライス）。Body は §9.1 の allow-list Reveal 条件を `fold_body_field` が判定する
    // （R-1b）。key は
    // operation=host function 名・direction・field（payload の key 名、arguments は index 文字列）。
    let body_field = |direction: AuditDirection,
                      field: &str,
                      original_bytes: u64,
                      value: Option<AuditValue>|
     -> AuditField {
        let key = AuditFieldKey {
            operation: name.to_string(),
            direction,
            field: field.to_string(),
        };
        fold_body_field(policy, Some(&key), original_bytes, value)
    };
    // decision が Allow のとき Path を HMAC、Deny のとき Omitted に畳む helper。label の有無・
    // original_bytes を渡し、HMAC 入力・raw 非露出は `fold_audit_field` が一元管理する
    // （§9.1 / R-AT-01・R-AT-02）。
    let path_field = |label: Option<&str>, path_original_bytes: u64| -> AuditField {
        match decision {
            // Allow は label 確定済み（Success/HostError 両方）。label を値とする `Scalar(Utf8)` の
            // §9.2 encoding の長さを original_bytes にする。label 不在の異常時は requested path
            // の長さで代用し Omitted へ畳む。
            CapabilityDecisionKind::Allow => {
                let original_bytes = label
                    .map(crate::audit::cbor::utf8_len)
                    .unwrap_or(path_original_bytes);
                fold_audit_field(policy, AuditFieldClass::Path, original_bytes, label, None)
            }
            // Deny は label を渡さない（手元にあっても漏らさない）。original_bytes は requested
            // path の encode 長（label 長を漏らさない）。引数型エラーで path が無いときは 0。
            CapabilityDecisionKind::Deny => fold_audit_field(
                policy,
                AuditFieldClass::Path,
                path_original_bytes,
                None,
                None,
            ),
        }
    };

    // request payload: body（その値の §9.2 encoding の長さ）＋ arguments。
    let mut request_fields: BTreeMap<String, AuditField> = BTreeMap::new();
    request_fields.insert(
        "body".to_string(),
        body_field(
            AuditDirection::Request,
            "body",
            request_original_bytes,
            request_body.clone(),
        ),
    );
    // arguments は §9.1 どおり外側を Revealed{class:Public, Sequence([..])} とし、開示するのは
    // 引数の個数と並びだけにする。各要素は引数の種類に応じて Path（path 引数）/ Body（書き込み
    // 内容などの自由文）へ畳むため raw path も自由文も露出しない。path の HMAC は resource 側だけが
    // 持ち arguments 側では HMAC しない（各要素 Path は label を渡さず Omitted）。各要素の
    // original_bytes はその引数の redaction 前の値の §9.2 encoding の長さ（§9.1）。
    let mut argument_elements: Vec<AuditField> = Vec::new();
    // path 引数（rename は第 1・第 2 引数の 2 つ、他は第 1 引数）。要素側は label を渡さず
    // Omitted{class:Path} に畳む（HMAC は resource 側だけ）。
    for index in 0..path_arg_count {
        argument_elements.push(fold_audit_field(
            policy,
            AuditFieldClass::Path,
            path_arg_len(index),
            None,
            None,
        ));
    }
    // write/append は第 2 引数が書き込み内容（自由文）＝ Body。original_bytes は内容の §9.2 encoding の長さ
    // （event の request_bytes とは別の量）。read 系は第 2 引数を持たない。
    if is_write {
        argument_elements.push(body_field(
            AuditDirection::Request,
            "1",
            request_original_bytes,
            request_body,
        ));
    }
    // 外側の Sequence は、子をすべて Revealed とした redaction 前 subtree の encode 長。
    // `AuditValue` へ写せない子は Omitted{class, 0}（§9.1、Q2・Q3b）。
    let arguments_original_bytes = {
        use crate::audit::cbor::{ChildRef, SeqRef, measure};
        let mut children: Vec<ChildRef<'_>> = (0..path_arg_count)
            .map(|index| match path_arg_text(index) {
                Some(path) => ChildRef::Text(AuditFieldClass::Path, path),
                None => ChildRef::Unmapped(AuditFieldClass::Path),
            })
            .collect();
        if is_write {
            children.push(match request_text {
                Some(text) => ChildRef::Text(AuditFieldClass::Body, text),
                None => ChildRef::Unmapped(AuditFieldClass::Body),
            });
        }
        measure(&SeqRef(&children))
    };
    request_fields.insert(
        "arguments".to_string(),
        AuditField::Revealed {
            class: AuditFieldClass::Public,
            value: AuditValue::Sequence(argument_elements),
            original_bytes: arguments_original_bytes,
        },
    );
    request_fields.insert("function".to_string(), identifier_field(policy, name));
    let request_payload = AuditPayload {
        fields: request_fields,
    };

    // resource payload: path field。decision が Allow なら canonical label を HMAC、Deny なら
    // label が手元にあっても Omitted{class:Path}（§9.1 / R-AT-01・R-AT-02）。
    let mut resource_fields: BTreeMap<String, AuditField> = BTreeMap::new();
    if is_rename {
        // rename は source_path / destination_path の 2 field（`path` field は置かない。PR #238）。
        resource_fields.insert(
            "source_path".to_string(),
            path_field(label, path_arg_len(0)),
        );
        resource_fields.insert(
            "destination_path".to_string(),
            path_field(destination_label, path_arg_len(1)),
        );
    } else {
        resource_fields.insert("path".to_string(), path_field(label, path_original_bytes));
    }
    // capability 名・rule ID は Identifier class（既定 Reveal）で payload にも載せる（§9.1 /
    // ユーザー判断 A＝(イ)）。これにより slice 文面の「既定 Reveal」と実装が一致する。
    resource_fields.insert(
        "capability".to_string(),
        identifier_field(policy, "filesystem"),
    );
    resource_fields.insert("rule_id".to_string(), identifier_field(policy, &rule_id));
    resource_fields.insert("action".to_string(), identifier_field(policy, name));
    let resource_payload = AuditPayload {
        fields: resource_fields,
    };

    // response payload: body（その値の §9.2 encoding の長さ。event の response_bytes とは別の量）。
    let mut response_fields: BTreeMap<String, AuditField> = BTreeMap::new();
    response_fields.insert(
        "body".to_string(),
        body_field(
            AuditDirection::Response,
            "body",
            response_original_bytes,
            response_body,
        ),
    );
    let response_payload = AuditPayload {
        fields: response_fields,
    };

    [
        AuditEvent::HostCallStarted {
            operation_id: id,
            call_id: id,
            function: name.to_string(),
            request: request_payload,
            request_bytes,
        },
        AuditEvent::CapabilityDecision {
            operation_id: id,
            call_id: Some(id),
            capability: "filesystem".to_string(),
            action: name.to_string(),
            resource: resource_payload,
            decision,
            rule_id,
        },
        AuditEvent::HostCallFinished {
            operation_id: id,
            call_id: id,
            outcome,
            response: response_payload,
            response_bytes,
            error_code,
            effect_status,
        },
    ]
}

/// 1 host call へ監査 operation_id を発番する（Phase 6、§7.2）。tree の `Evaluator` と VM の `Vm`
/// が同じ規則で使う（audit-vm-triple-a）。
///
/// `next` は execution 内で 0 始まり単調増加の counter。`checked_add` で overflow を fail-closed
/// にし、通常運用で到達不能な overflow は internal error（terminal）へ写す。発番した id は triple
/// の operation_id / call_id に兼用する。
pub(crate) fn alloc_host_call_operation_id(
    next: &mut u64,
    line: usize,
) -> Result<u64, TsumugiError> {
    let id = *next;
    *next = next.checked_add(1).ok_or_else(|| {
        TsumugiError::internal(line, "host-call operation_id を割り当てできません")
    })?;
    Ok(id)
}

/// 監査 event が「外部効果が残りうる」host call の完了か（Terminal の `host_effects_may_remain`
/// の元、§7.2）。`HostCallFinished` の `effect_status` が `None` 以外なら真。tree と VM の buffer
/// への push で共有する（audit-vm-triple-a）。
pub(crate) fn audit_event_marks_host_effect(event: &crate::audit::AuditEvent) -> bool {
    matches!(
        event,
        crate::audit::AuditEvent::HostCallFinished { effect_status, .. }
            if !matches!(effect_status, crate::audit::EffectStatus::None)
    )
}

/// fs host call（[`emits_host_call_triple`] の 14 builtin）の lifecycle triple を、評価済みの引数と
/// [`dispatch_fs`] の結果から組む（Phase 6 §7.2/§8・R-1 §9.1）。tree の `apply_pure_core_builtin`
/// と VM の `exec_builtin` が同じ位置で呼ぶ共有関数（audit-vm-triple-a、VM 専用の写しを作らない）。
///
/// response bytes は成功時の [`host_call_response_bytes`]、失敗時 0（event の field。
/// `AuditField` の `original_bytes` は別に、借用した値の §9.2 encoding の長さで測る）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn fs_host_call_triple(
    operation_id: u64,
    name: &str,
    args: &[Value],
    result: &Result<Value, TsumugiError>,
    request_bytes: u64,
    policy: &crate::audit::RedactionPolicy,
    label: Option<&str>,
    destination_label: Option<&str>,
) -> [crate::audit::AuditEvent; 3] {
    let response_bytes = match result {
        Ok(value) => host_call_response_bytes(name, value),
        Err(_) => 0,
    };
    let bodies = host_call_body_values(name, args, result, policy);
    host_call_triple_with_bodies(
        operation_id,
        name,
        args,
        result,
        request_bytes,
        response_bytes,
        policy,
        label,
        destination_label,
        bodies,
    )
}

/// fs 以外の context builtin 4 つ（`print` / `input` / `now` / `exit`）の host call 1 件の
/// 入力（[`context_host_call_triple`]、`audit-host-boundary-scope`）。`env` は判断 Q1 = A（PR #700）で
/// fix-env-key-audit-bytes へ移したので、ここでは扱わない。
pub(crate) struct ContextHostCall<'a> {
    /// builtin 名（4 つのどれか）。
    pub(crate) name: &'a str,
    /// その capability の authority が grant されているか（`stdout()` など）。
    pub(crate) granted: bool,
    /// `print` が書き込む payload（引数を描画して空白で結んだ文字列）。
    pub(crate) print_payload: Option<&'a str>,
    /// `exit` の引数の code（引数なしは `None`）。
    pub(crate) exit_code: Option<i64>,
    /// event の `request_bytes`。
    pub(crate) request_bytes: u64,
}

/// fs 以外の context builtin 4 つの host call 1 件を監査 lifecycle triple へ分類して組む
/// （`audit-host-boundary-scope`、§5・§7.2・§8 規則3・§9.1）。tree と VM が同じ位置で呼ぶ共有関数で、
/// fs の [`host_call_triple_with_bodies`] とは別にして fs の分類には触らない。
///
/// `result` は `resolve_*` の結果（`print` / `exit` は成功なら `Ok(Null)`。`input` は入力の byte の課金と
/// 結果の copy の fuel までを含める）。decision は authority の有無で決め、Allow の `Err` は kind
/// によらず `HostError`。`exit` の範囲外の code（`argument`）は authority の有無にかかわらず Deny。
pub(crate) fn context_host_call_triple(
    id: u64,
    call: &ContextHostCall<'_>,
    result: &Result<Value, TsumugiError>,
    policy: &crate::audit::RedactionPolicy,
) -> [crate::audit::AuditEvent; 3] {
    use crate::audit::cbor::{ChildRef, SeqRef, measure, utf8_len};
    use crate::audit::{
        AuditDirection, AuditEvent, AuditField, AuditFieldClass, AuditFieldKey, AuditPayload,
        AuditScalar, AuditValue, CapabilityDecisionKind, EffectStatus, HostCallOutcome,
        fold_body_field,
    };
    use crate::error::ErrorKind;
    use std::collections::BTreeMap;

    let name = call.name;
    let capability = match name {
        "print" => "stdout",
        "input" => "stdin",
        "now" => "clock",
        _ => "process_exit",
    };
    let is_print = name == "print";

    // decision / outcome / effect_status / error_code / rule_id（Q3 = A・Q4 = A）。
    let kind_str = |error: &TsumugiError| error.kind().map(|kind| kind.as_str().to_string());
    let (decision, outcome, effect_status, error_code, rule_id) = match result {
        Ok(_) => (
            CapabilityDecisionKind::Allow,
            HostCallOutcome::Success,
            if is_print {
                EffectStatus::Committed
            } else {
                EffectStatus::None
            },
            None,
            "capability-granted",
        ),
        Err(error) if name == "exit" && error.kind() == Some(ErrorKind::Argument) => (
            CapabilityDecisionKind::Deny,
            HostCallOutcome::Denied,
            EffectStatus::None,
            kind_str(error),
            "invalid-argument",
        ),
        Err(error) if call.granted => (
            CapabilityDecisionKind::Allow,
            HostCallOutcome::HostError,
            if is_print {
                EffectStatus::Unknown
            } else {
                EffectStatus::None
            },
            kind_str(error),
            "capability-granted",
        ),
        Err(error) => (
            CapabilityDecisionKind::Deny,
            HostCallOutcome::Denied,
            EffectStatus::None,
            kind_str(error),
            "deny-by-default",
        ),
    };

    let key = |direction: AuditDirection, field: &str| AuditFieldKey {
        operation: name.to_string(),
        direction,
        field: field.to_string(),
    };
    // Body の field。値は Reveal 条件を満たすときだけ組む（既定 policy では複製しない）。
    let body_field = |direction: AuditDirection,
                      field: &str,
                      original_bytes: u64,
                      value: &dyn Fn() -> Option<AuditValue>|
     -> AuditField {
        let key = key(direction, field);
        let value = if policy.allows_body_reveal(&key, original_bytes) {
            value()
        } else {
            None
        };
        fold_body_field(policy, Some(&key), original_bytes, value)
    };
    let utf8 = |s: &str| AuditValue::Scalar(AuditScalar::Utf8(s.to_string()));

    // request: body と arguments（要素 0〜1 個）。
    let mut request_fields: BTreeMap<String, AuditField> = BTreeMap::new();
    let mut argument_elements: Vec<AuditField> = Vec::new();
    let (request_body, arguments_original_bytes) = match (name, call.print_payload) {
        ("print", Some(payload)) => {
            let original = utf8_len(payload);
            argument_elements.push(body_field(AuditDirection::Request, "0", original, &|| {
                Some(utf8(payload))
            }));
            (
                body_field(AuditDirection::Request, "body", original, &|| {
                    Some(utf8(payload))
                }),
                measure(&SeqRef(&[ChildRef::Text(AuditFieldClass::Body, payload)])),
            )
        }
        _ => {
            let arguments_original_bytes = if let (true, Some(code)) =
                (name == "exit", call.exit_code)
            {
                let value = AuditValue::Scalar(AuditScalar::Int(code));
                let original = measure(&value);
                argument_elements.push(body_field(AuditDirection::Request, "0", original, &|| {
                    Some(AuditValue::Scalar(AuditScalar::Int(code)))
                }));
                measure(&SeqRef(&[AuditField::Revealed {
                    class: AuditFieldClass::Body,
                    value,
                    original_bytes: original,
                }]))
            } else {
                measure(&SeqRef::<ChildRef<'_>>(&[]))
            };
            (
                body_field(AuditDirection::Request, "body", 0, &|| None),
                arguments_original_bytes,
            )
        }
    };
    request_fields.insert("body".to_string(), request_body);
    request_fields.insert(
        "arguments".to_string(),
        AuditField::Revealed {
            class: AuditFieldClass::Public,
            value: AuditValue::Sequence(argument_elements),
            original_bytes: arguments_original_bytes,
        },
    );
    request_fields.insert("function".to_string(), identifier_field(policy, name));

    // resource: capability・action・rule_id。
    let mut resource_fields: BTreeMap<String, AuditField> = BTreeMap::new();
    resource_fields.insert(
        "capability".to_string(),
        identifier_field(policy, capability),
    );
    resource_fields.insert("action".to_string(), identifier_field(policy, name));
    resource_fields.insert("rule_id".to_string(), identifier_field(policy, rule_id));

    // response: 値は `input` の行・`now` の `Int` だけ（Q2 = A）。
    let response_value = match (name, result) {
        ("input", Ok(Value::Str(s))) => Some(utf8(s.as_str())),
        ("input", Ok(Value::Null)) => Some(AuditValue::Scalar(AuditScalar::Null)),
        ("now", Ok(Value::Int(n))) => Some(AuditValue::Scalar(AuditScalar::Int(*n))),
        _ => None,
    };
    let response_original_bytes = response_value.as_ref().map_or(0, measure);
    let response_body = body_field(
        AuditDirection::Response,
        "body",
        response_original_bytes,
        &|| response_value.clone(),
    );
    let mut response_fields: BTreeMap<String, AuditField> = BTreeMap::new();
    response_fields.insert("body".to_string(), response_body);
    let response_bytes = match (name, result) {
        ("input", Ok(Value::Str(s))) => s.len() as u64,
        _ => 0,
    };

    [
        AuditEvent::HostCallStarted {
            operation_id: id,
            call_id: id,
            function: name.to_string(),
            request: AuditPayload {
                fields: request_fields,
            },
            request_bytes: call.request_bytes,
        },
        AuditEvent::CapabilityDecision {
            operation_id: id,
            call_id: Some(id),
            capability: capability.to_string(),
            action: name.to_string(),
            resource: AuditPayload {
                fields: resource_fields,
            },
            decision,
            rule_id: rule_id.to_string(),
        },
        AuditEvent::HostCallFinished {
            operation_id: id,
            call_id: id,
            outcome,
            response: AuditPayload {
                fields: response_fields,
            },
            response_bytes,
            error_code,
            effect_status,
        },
    ]
}

/// 登録 host function の呼び出し 1 件の request 側（`HostCallStarted`・`CapabilityDecision` の入力、
/// audit-host-function-scope）。引数の値は持たず、descriptor が宣言した範囲へ畳んだ field
/// （[`RegisteredHostValues`]、audit-host-function-metadata）だけを持つ。
pub(crate) struct RegisteredHostCall<'a> {
    /// host function の公開名（`validate_callable_name` で 1..=64 byte）。
    pub(crate) name: &'a str,
    /// grant 済みか（`false` は Deny）。
    pub(crate) granted: bool,
    /// fix-host-function-call-charge が課金した request の byte。
    pub(crate) request_bytes: u64,
    /// request の `arguments` の field（[`registered_host_values`] が決めたもの）。
    pub(crate) arguments: crate::audit::AuditField,
}

/// 登録 host function の呼び出し 1 件の結果（`HostCallFinished` の入力、audit-host-function-scope）。
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RegisteredHostCallEnd {
    /// 未 grant（Deny / `Denied` / `None` / `capability`）。
    Denied,
    /// grant 済みで結果が `Ok`（Allow / `Success` / `Committed`）。値は response の `body`
    /// （[`registered_value_field`]、audit-host-function-metadata）。
    Success(crate::audit::AuditField),
    /// grant 済みで `Err`、または callback・`start` の後で止まった（Allow / `HostError` / `Unknown`、Q4=A・Q13=A）。
    HostError(Option<String>),
    /// `start` の後に完了が分からないまま打ち切った（`Detached` / `Unknown` / error_code なし、§6.1）。
    Detached,
}

/// 引数ごとの要素の列を監査に載せる、1 呼び出しの引数の数の上限（audit-host-function-metadata、Q25=A）。
///
/// 1 event の大きさを script の決める引数の数から切り離し、§7.2 の縮退に頼らず 60 KiB に収める。
pub(crate) const MAX_AUDITED_HOST_ARGUMENTS: usize = 256;

/// 1 execution で監査に載せる引数・結果の要素の総数の上限（audit-host-function-metadata、Q30=A）。
///
/// 関数本体の中では audit drain queue の byte 上限が効かないので、metadata が足す byte を呼び出しの回数に
/// よらない定数で縛る。
pub(crate) const MAX_AUDITED_HOST_VALUE_ELEMENTS_PER_EXECUTION: usize = 4096;

/// 値を監査へ載せないときの field（request の `body`、`Omit`、上限を超えた呼び出し、`Ok` でない response）。
fn registered_value_omitted() -> crate::audit::AuditField {
    crate::audit::AuditField::Omitted {
        class: crate::audit::AuditFieldClass::Body,
        original_bytes: 0,
    }
}

/// `value` を `Public` の `Revealed` で包む。`original_bytes` は `value` の §9.2 encode 長（Q27=A）。
fn registered_revealed(value: crate::audit::AuditValue) -> crate::audit::AuditField {
    crate::audit::AuditField::Revealed {
        class: crate::audit::AuditFieldClass::Public,
        original_bytes: crate::audit::cbor::measure(&value),
        value,
    }
}

/// 登録 host function の引数・結果 1 つを descriptor の policy で畳む（audit-host-function-metadata、Q27=A）。
///
/// 本文は allow-list によらず出さない。`units` は課金つきの走査で求めた value unit 数で、無い（未消費の
/// 結果）か `i64` に収まらない（Q29=A）なら `LengthOnly` でも型名だけにする。値はたどらない。
pub(crate) fn registered_value_field(
    policy: crate::host_function::AuditValuePolicy,
    value: &Value,
    units: Option<u64>,
) -> crate::audit::AuditField {
    use crate::audit::{AuditScalar, AuditValue};
    use crate::host_function::AuditValuePolicy;

    let length = match policy {
        AuditValuePolicy::Omit => return registered_value_omitted(),
        AuditValuePolicy::TypeOnly => None,
        AuditValuePolicy::LengthOnly => units.and_then(|units| i64::try_from(units).ok()),
    };
    let scalar = |scalar| registered_revealed(AuditValue::Scalar(scalar));
    let type_name = crate::host_function::value_type_name(value).to_string();
    let mut fields = std::collections::BTreeMap::new();
    fields.insert("type".to_string(), scalar(AuditScalar::Utf8(type_name)));
    if let Some(length) = length {
        fields.insert("length".to_string(), scalar(AuditScalar::Int(length)));
    }
    registered_revealed(AuditValue::Object(fields))
}

/// 登録 host function の呼び出し 1 件の、監査に載せる値の決まり（[`registered_host_values`] の結果）。
#[derive(Debug, PartialEq)]
pub(crate) struct RegisteredHostValues {
    /// request の `arguments` の field。
    pub(crate) arguments: crate::audit::AuditField,
    /// response の `body` に使う policy。固定の形にする呼び出しでは `Omit`。
    pub(crate) result_audit: crate::host_function::AuditValuePolicy,
}

/// 登録 host function の呼び出し 1 件の引数を畳み、結果の policy を決める（audit-host-function-metadata）。
/// 監査に載せる metadata の量を縛るのはここだけで、Allow・Deny・cooperative のどの呼び出しも通る。
///
/// 引数の数が [`MAX_AUDITED_HOST_ARGUMENTS`] を超えるか、要素の数（引数の数 + 結果の 1）が execution の
/// 残り `remaining` を超える呼び出しは、引数も結果も `Omitted { class: Body, original_bytes: 0 }` にして
/// `remaining` を減らさない。それ以外は要素の数を `remaining` から引く。`units` は引数ごとの value unit 数。
pub(crate) fn registered_host_values(
    descriptor: &crate::host_function::HostFunctionDescriptor,
    arguments: &[Value],
    units: &[u64],
    remaining: &mut usize,
) -> RegisteredHostValues {
    let left = if arguments.len() <= MAX_AUDITED_HOST_ARGUMENTS {
        remaining.checked_sub(arguments.len() + 1)
    } else {
        None
    };
    let Some(left) = left else {
        return RegisteredHostValues {
            arguments: registered_value_omitted(),
            result_audit: crate::host_function::AuditValuePolicy::Omit,
        };
    };
    *remaining = left;
    let elements = arguments
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let policy = descriptor.argument_policy(index);
            registered_value_field(policy, value, units.get(index).copied())
        })
        .collect();
    RegisteredHostValues {
        arguments: registered_revealed(crate::audit::AuditValue::Sequence(elements)),
        result_audit: descriptor.result_audit,
    }
}

/// 登録 host function の `CapabilityDecision` の capability 名（`CapabilityKind::HostFunction` の snake_case）。
const REGISTERED_HOST_FUNCTION_CAPABILITY: &str = "host_function";

/// 登録 host function の `HostCallStarted` と `CapabilityDecision` を組む（audit-host-function-scope、§7.2・
/// §8 規則3）。cooperative の `Pending` はこの 2 つを `Yielded(HostCallPending)` より前に積み、
/// `HostCallFinished`（[`registered_host_call_finished`]）を結果を script へ写すときに積む（Q5=A）。
pub(crate) fn registered_host_call_head(
    id: u64,
    call: RegisteredHostCall<'_>,
    policy: &crate::audit::RedactionPolicy,
) -> [crate::audit::AuditEvent; 2] {
    use crate::audit::{AuditEvent, AuditField, AuditPayload, CapabilityDecisionKind};
    use std::collections::BTreeMap;

    let (decision, rule_id) = if call.granted {
        (CapabilityDecisionKind::Allow, "capability-granted")
    } else {
        (CapabilityDecisionKind::Deny, "deny-by-default")
    };
    let mut request_fields: BTreeMap<String, AuditField> = BTreeMap::new();
    request_fields.insert("function".to_string(), identifier_field(policy, call.name));
    request_fields.insert("arguments".to_string(), call.arguments);
    request_fields.insert("body".to_string(), registered_value_omitted());
    let capability = REGISTERED_HOST_FUNCTION_CAPABILITY;
    let mut resource_fields: BTreeMap<String, AuditField> = BTreeMap::new();
    resource_fields.insert(
        "capability".to_string(),
        identifier_field(policy, capability),
    );
    resource_fields.insert("action".to_string(), identifier_field(policy, call.name));
    resource_fields.insert("rule_id".to_string(), identifier_field(policy, rule_id));
    [
        AuditEvent::HostCallStarted {
            operation_id: id,
            call_id: id,
            function: call.name.to_string(),
            request: AuditPayload {
                fields: request_fields,
            },
            request_bytes: call.request_bytes,
        },
        AuditEvent::CapabilityDecision {
            operation_id: id,
            call_id: Some(id),
            capability: capability.to_string(),
            action: call.name.to_string(),
            resource: AuditPayload {
                fields: resource_fields,
            },
            decision,
            rule_id: rule_id.to_string(),
        },
    ]
}

/// 登録 host function の `HostCallFinished` を組む（audit-host-function-scope、Q4=A・Q5=A・Q13=A・Q20=A・Q23=A）。
///
/// `response_bytes` は fix-host-function-call-charge が課金した（commit した）response の byte で、課金の
/// 前に止まった呼び出し・`Err`・Deny・打ち切りでは呼び出し側が 0 を渡す。response の `body` は
/// `Success` が持つ field で、それ以外は `Omitted { class: Body, original_bytes: 0 }`。
pub(crate) fn registered_host_call_finished(
    id: u64,
    end: &RegisteredHostCallEnd,
    response_bytes: u64,
) -> crate::audit::AuditEvent {
    use crate::audit::{AuditEvent, AuditField, AuditPayload, EffectStatus, HostCallOutcome};
    use std::collections::BTreeMap;

    let (outcome, effect_status, error_code) = match end {
        RegisteredHostCallEnd::Denied => (
            HostCallOutcome::Denied,
            EffectStatus::None,
            Some(crate::error::ErrorKind::Capability.as_str().to_string()),
        ),
        RegisteredHostCallEnd::Success(_) => {
            (HostCallOutcome::Success, EffectStatus::Committed, None)
        }
        RegisteredHostCallEnd::HostError(code) => (
            HostCallOutcome::HostError,
            EffectStatus::Unknown,
            code.clone(),
        ),
        RegisteredHostCallEnd::Detached => (HostCallOutcome::Detached, EffectStatus::Unknown, None),
    };
    let mut response_fields: BTreeMap<String, AuditField> = BTreeMap::new();
    let body = match end {
        RegisteredHostCallEnd::Success(body) => body.clone(),
        _ => registered_value_omitted(),
    };
    response_fields.insert("body".to_string(), body);
    AuditEvent::HostCallFinished {
        operation_id: id,
        call_id: id,
        outcome,
        response: AuditPayload {
            fields: response_fields,
        },
        response_bytes,
        error_code,
        effect_status,
    }
}

/// 登録 host function の呼び出し 1 件の triple を組む（同期と cooperative の `Ready`、audit-host-function-scope）。
pub(crate) fn registered_host_call_triple(
    id: u64,
    call: RegisteredHostCall<'_>,
    end: &RegisteredHostCallEnd,
    response_bytes: u64,
    policy: &crate::audit::RedactionPolicy,
) -> [crate::audit::AuditEvent; 3] {
    let [started, decision] = registered_host_call_head(id, call, policy);
    let finished = registered_host_call_finished(id, end, response_bytes);
    [started, decision, finished]
}

/// import resolver の `resolve` 1 回（続く `read_chunk` の列を含む）の結果の要約（`audit-import-resolver-scope`、Q19=A）。
///
/// source の byte も、source を借りる参照・lifetime も持たない。`Copy` かつ `'static` の型なので、
/// 所有する buffer（`Vec<u8>`・`String`・`Box`）と借用の field を持てない。作るのは
/// `Engine::link` の要約の関数（`summarize_import_resolve`）1 つだけで、triple の組み立て
/// （[`import_resolver_host_call_triple`]）はこの要約だけを受け取る。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ImportResolveSummary {
    /// `Success`（`Eof` まで読み終えた）・`HostError`（adapter の失敗・契約違反）・`Cancelled`（§6.1）。
    pub(crate) outcome: crate::audit::HostCallOutcome,
    /// `HostError` のときの安定 code（`LinkError` を写した `ErrorKind::as_str`）。それ以外は `None`。
    pub(crate) error_code: Option<&'static str>,
    /// 読んだ source の生の byte 長（成功のとき）。それ以外は 0（Q14）。
    pub(crate) response_bytes: u64,
    /// 読んだ source が UTF-8 として正しいか（成功のとき）。それ以外は `false`。
    pub(crate) utf8: bool,
    /// 読んだ source を `Scalar(Utf8)`・`Scalar(Bytes)` にした値の §9.2 encoding の長さ（Q15）。成功以外は 0。
    pub(crate) original_bytes: u64,
}

/// `Engine::link` の import resolver の呼び出し 1 回を host-call triple へ組む（§5・§7.2・§8 規則3・§9.1、
/// `audit-import-resolver-scope`）。tree と VM は同じ `Engine::link` を通るので共有関数は 1 つ。
///
/// `id` は link の stream の中の 0 起点の番号（operation_id と call_id に同じ値を使う）。
/// `specifier` は正規化済み specifier、`importer` は root のとき `None`（`arguments` は要素 1 個、それ以外は 2 個）。
/// 判定は常に Allow（resolver は呼ばれた時点で grant 済み）。body は常に `Omitted`。
/// 結果は byte を持たない要約（[`ImportResolveSummary`]）だけで受け取り、source の `&[u8]`・`&str` は取らない（Q19=A）。
pub(crate) fn import_resolver_host_call_triple(
    id: u64,
    specifier: Option<&str>,
    importer: Option<&str>,
    summary: ImportResolveSummary,
    policy: &crate::audit::RedactionPolicy,
) -> [crate::audit::AuditEvent; 3] {
    use crate::audit::cbor::measure;
    use crate::audit::{
        AuditDirection, AuditEvent, AuditField, AuditFieldClass, AuditFieldKey, AuditPayload,
        AuditValue, CapabilityDecisionKind, EffectStatus, HostCallOutcome, fold_body_field,
    };
    use std::collections::BTreeMap;

    const FUNCTION: &str = "resolve";
    const CAPABILITY: &str = "module_resolver";
    const ACTION: &str = "import";
    // 拒否（outcome = Denied）は fs・print などの拒否と同じ `deny-by-default`（Q3）。
    let (decision, rule_id) = if summary.outcome == HostCallOutcome::Denied {
        (CapabilityDecisionKind::Deny, "deny-by-default")
    } else {
        (CapabilityDecisionKind::Allow, "capability-granted")
    };

    let body_key = |direction: AuditDirection| AuditFieldKey {
        operation: FUNCTION.to_string(),
        direction,
        field: "body".to_string(),
    };

    // request: body（Omitted・0）、arguments（specifier [, importer]）、function。
    // specifier は拒否で正規化できなかったときだけ無い（原文は置かない）。
    let mut arguments: Vec<AuditField> = specifier
        .map(|specifier| identifier_field(policy, specifier))
        .into_iter()
        .collect();
    if let Some(importer) = importer {
        arguments.push(identifier_field(policy, importer));
    }
    let arguments_value = AuditValue::Sequence(arguments);
    let arguments_original_bytes = measure(&arguments_value);
    let mut request_fields: BTreeMap<String, AuditField> = BTreeMap::new();
    request_fields.insert(
        "body".to_string(),
        fold_body_field(policy, Some(&body_key(AuditDirection::Request)), 0, None),
    );
    request_fields.insert(
        "arguments".to_string(),
        AuditField::Revealed {
            class: AuditFieldClass::Public,
            value: arguments_value,
            original_bytes: arguments_original_bytes,
        },
    );
    request_fields.insert("function".to_string(), identifier_field(policy, FUNCTION));

    // resource: capability・action・rule_id に、認可した資源の specifier を足す（Q12）。
    let mut resource_fields: BTreeMap<String, AuditField> = BTreeMap::new();
    resource_fields.insert(
        "capability".to_string(),
        identifier_field(policy, CAPABILITY),
    );
    resource_fields.insert("action".to_string(), identifier_field(policy, ACTION));
    resource_fields.insert("rule_id".to_string(), identifier_field(policy, rule_id));
    if let Some(specifier) = specifier {
        resource_fields.insert("specifier".to_string(), identifier_field(policy, specifier));
    }

    // response: 成功は読んだ source の byte 長と §9.2 encoding の長さ、それ以外は値なし（0、Q14・Q15・Q16）。
    let ImportResolveSummary {
        outcome,
        error_code,
        response_bytes,
        original_bytes: response_original_bytes,
        ..
    } = summary;
    let error_code = error_code.map(str::to_string);
    let mut response_fields: BTreeMap<String, AuditField> = BTreeMap::new();
    response_fields.insert(
        "body".to_string(),
        fold_body_field(
            policy,
            Some(&body_key(AuditDirection::Response)),
            response_original_bytes,
            None,
        ),
    );

    [
        AuditEvent::HostCallStarted {
            operation_id: id,
            call_id: id,
            function: FUNCTION.to_string(),
            request: AuditPayload {
                fields: request_fields,
            },
            request_bytes: 0,
        },
        AuditEvent::CapabilityDecision {
            operation_id: id,
            call_id: Some(id),
            capability: CAPABILITY.to_string(),
            action: ACTION.to_string(),
            resource: AuditPayload {
                fields: resource_fields,
            },
            decision,
            rule_id: rule_id.to_string(),
        },
        AuditEvent::HostCallFinished {
            operation_id: id,
            call_id: id,
            outcome,
            response: AuditPayload {
                fields: response_fields,
            },
            response_bytes,
            error_code,
            effect_status: EffectStatus::None,
        },
    ]
}

// C10: ambient fs builtin（read_file/read_lines/write_file/append_file ほか 14 名）の
// `sandbox::check_path` + 生 `std::fs` 実装は削除した。fs builtin は tree/VM の dispatch 境界で
// 必ず capability 経路（[`dispatch_fs`] → [`dispatch_filesystem_capability`]）を通る。

// =============================================================================
// 環境系
// =============================================================================

// C10: `ENV_ALLOW` OnceLock / `env_allowed_keys` / `is_env_key_allowed` /
// `ambient_environment_snapshot` / `is_protected_env_key` は削除した。process env の走査・
// allow-list 適用（`TSUMUGI_ENV_ALLOW`）と `TSUMUGI_` 保護は CLI の safe/legacy profile builder
// （binary crate 側 `cli_capability`）がその場で 1 回行い、frozen `EnvironmentSnapshot` として
// 注入する。`env()` builtin（`resolve_env`）は snapshot だけを読む。
//
// `normalize_ambient_env_key` は `resolve_env` の lookup 正規化が参照するため残す。

/// 環境変数 key を OS 規則で正規化する（`resolve_env` lookup 用）。
///
/// Windows の process env lookup は case-insensitive なので、snapshot 構築時・lookup 時とも
/// key を大文字化してこの ambient 挙動を保つ（legacy の `std::env::var` 相当）。他 OS は
/// case-sensitive なのでそのまま返す。`is_protected_env_key` の Windows 大文字化と整合する。
pub(crate) fn normalize_ambient_env_key(key: &str) -> String {
    #[cfg(windows)]
    {
        key.to_uppercase()
    }
    #[cfg(not(windows))]
    {
        key.to_string()
    }
}

/// `env(key)` を解決する共通ロジック（Phase 2 C3、CAP-AT-05）。tree/VM 両 engine が使う。
///
/// - arity（1）と型（Str）は呼び出し側が検査済みで、ここは評価済み key と Environment
///   snapshot の有無を受け取る。
/// - `environment` が `None`（Environment 未 grant）なら environment adapter call 0 のまま
///   catch 可能な `capability` エラーを返す（第5節、`{name}` = `env`）。process env へは触れない。
/// - grant 済みなら snapshot だけを引く。missing key は `null`（error にしない）。
///
/// snapshot は start 前に固定され、実行中に process env を再読しない（CAP-AT-05）。
pub fn resolve_env(
    environment: Option<&crate::capability::EnvironmentSnapshot>,
    key: &str,
    line: usize,
) -> Result<Value, TsumugiError> {
    // authority 検査を snapshot lookup より先に行う（第3.7節 error precedence）。
    let Some(snapshot) = environment else {
        return Err(TsumugiError::capability_denied(line, "env"));
    };
    // Windows は case-insensitive な OS env に合わせ key を正規化して引く（ambient 経路の
    // snapshot も同じ正規化で構築される）。他 OS は case-sensitive の exact match。
    let lookup_key = normalize_ambient_env_key(key);
    match snapshot.get(&lookup_key) {
        Some(value) => Ok(Value::str_constant(value.expose_to_script().to_string())),
        None => Ok(Value::Null),
    }
}

/// `now()` を解決する共通ロジック（Phase 2 C3、CAP-AT-06）。tree/VM 両 engine が使う。
///
/// - arity（0）は呼び出し側が検査済み。
/// - `clock` が `None`（Clock 未 grant）なら trait call 0 のまま catch 可能な `capability`
///   エラーを返す（第6節、`{name}` = `now`）。system clock へは触れない。
/// - grant 済みなら Clock adapter の `now_utc` を Unix 秒（`Int`）へ写す。UNIX epoch より前や
///   極端な時刻は従来どおり秒へ丸め、負値も許す（AUD-036 の完全な checked 変換は別追跡）。
pub fn resolve_now(
    clock: Option<&std::sync::Arc<dyn crate::capability::Clock>>,
    line: usize,
) -> Result<Value, TsumugiError> {
    use std::time::UNIX_EPOCH;
    let Some(clock) = clock else {
        return Err(TsumugiError::capability_denied(line, "now"));
    };
    let now = clock.now_utc();
    let secs = match now.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        // epoch より前は負の秒数として表現する（従来の unwrap_or_default は 0 化していたが、
        // fixed clock で epoch 前を設定できるため符号を保つ）。
        Err(e) => -(e.duration().as_secs() as i64),
    };
    Ok(Value::Int(secs))
}

/// `input()` を解決する共通ロジック（Phase 2 C4、CAP-AT-07）。tree/VM 両 engine が使う。
///
/// - arity（0）は呼び出し側が検査済み。
/// - `stdin` が `None`（Stdin 未 grant）なら Input adapter call 0 のまま catch 可能な
///   `capability` エラーを返す（第7節、`{name}` = `input`）。process stdin へは触れない。
/// - grant 済みなら Input adapter の `read_line` を呼ぶ。EOF は `null` へ写し、
///   `AdapterError::Host` は catch 可能な canonical `host` エラーへ写す（`null` へ潰さない）。
pub fn resolve_input(
    stdin: Option<&std::sync::Arc<dyn crate::capability::Input>>,
    line: usize,
) -> Result<Value, TsumugiError> {
    use crate::capability::InputLine;
    // authority 検査を adapter call より先に行う（第3.7節 error precedence）。
    let Some(stdin) = stdin else {
        return Err(TsumugiError::capability_denied(line, "input"));
    };
    match stdin.read_line() {
        Ok(InputLine::Line(text)) => Ok(Value::str_constant(text)),
        Ok(InputLine::Eof) => Ok(Value::Null),
        // host 起因の失敗は null へ潰さず catch 可能な `host` エラーにする（第7節）。
        // stdio に secure resolution はないが、`AdapterError` は non_exhaustive のため
        // 他 variant も host 失敗として安全側に写す。
        Err(_) => Err(TsumugiError::host_adapter_failed(line, "input", "stdin")),
    }
}

/// `print` の output 課金量（第7節: UTF-8 bytes + 改行）。payload の byte 長に改行の 1 byte を
/// 飽和加算で足す（overflow は上限超過と同じ扱いにするため `u64::MAX`）。tree と VM が共有する。
pub(crate) fn print_charge_bytes(payload: &str) -> u64 {
    (payload.len() as u64).saturating_add(1)
}

/// `print` を解決する共通ロジック（Phase 2 C4、CAP-AT-08）。tree/VM 両 engine が使う。
///
/// - 引数の評価・join・budget 課金は呼び出し側が済ませ、logical write 対象の `payload` を渡す。
/// - `stdout` が `None`（Stdout 未 grant）なら Output adapter call 0 のまま catch 可能な
///   `capability` エラーを返す（第7節、`{name}` = `print`）。process stdout へは触れない。
/// - grant 済みなら UTF-8 bytes + 改行を一括 write する。`AdapterError::Host`（broken pipe
///   等）は catch 可能な canonical `host` エラーへ写す（従来 `write_stdout_line` は `Io` error
///   にしていたが、C4 では adapter 経由の `host` error に統一する）。
pub fn resolve_print(
    stdout: Option<&std::sync::Arc<dyn crate::capability::Output>>,
    payload: &str,
    line: usize,
) -> Result<(), TsumugiError> {
    // authority 検査を adapter call より先に行う（第3.7節 error precedence）。
    let Some(stdout) = stdout else {
        return Err(TsumugiError::capability_denied(line, "print"));
    };
    // UTF-8 bytes + 改行を一括 write する（第7節「logical write 前に一括 charge」に対応する
    // 単一 write）。改行を含めて 1 回の write_all で渡す。
    let mut bytes = payload.as_bytes().to_vec();
    bytes.push(b'\n');
    match stdout.write_all(&bytes) {
        Ok(()) => Ok(()),
        // stdio に secure resolution はないが、`AdapterError` は non_exhaustive のため
        // 他 variant も host 失敗として安全側に写す。
        Err(_) => Err(TsumugiError::host_adapter_failed(line, "print", "stdout")),
    }
}

// =============================================================================
// filesystem capability dispatch（Phase 2 C5-c、CAP-AT-12/13/14）
// =============================================================================

/// filesystem authority を consult する builtin か（tree/VM が capability 経路へ振り分ける）。
///
/// `path_join` は純粋なので含めない。`import` は resolver（C6）が扱うため含めない。
pub fn is_filesystem_builtin(name: &str) -> bool {
    matches!(
        name,
        "read_file"
            | "read_lines"
            | "write_file"
            | "append_file"
            | "path_exists"
            | "mkdir"
            | "remove"
            | "remove_dir"
            | "remove_tree"
            | "rename"
            | "list_dir"
            | "file_size"
            | "is_file"
            | "is_dir"
    )
}

/// filesystem builtin を frozen [`FilesystemCapability`] 経由で dispatch する薄い wrapper
/// （C10、tree/VM 共通）。
///
/// `filesystem` が `Some`（Filesystem authority grant 済み）なら
/// [`dispatch_filesystem_capability`] へ委譲する。`None`（未 grant）なら adapter/OS call を
/// 一切行わず、単一の catch 可能な `sandbox` denial（[`TsumugiError::filesystem_denied`]）を
/// 返す。これにより fs builtin は grant 有無に関わらず常に capability 経路を通り、ambient
/// `std::fs` fallback へは決して落ちない（CAP-AT-27）。
pub fn dispatch_fs(
    name: &str,
    args: &[Value],
    filesystem: Option<&crate::capability::FilesystemCapability>,
    legacy_fs_syntax: bool,
    max_collection: u64,
    revision: crate::embedding::LanguageRevision,
    line: usize,
) -> FsDispatch {
    let mut label: Option<String> = None;
    let mut destination_label: Option<String> = None;
    let outcome = match filesystem {
        Some(fs) => dispatch_filesystem_capability_labeled(
            name,
            args,
            fs,
            max_collection,
            revision,
            line,
            &mut label,
            &mut destination_label,
        ),
        // 未 grant（Deny、label 確定前）。label は None のまま。
        // arity・型・path の形式は grant がある場合と同じ順に先に検査する（§8.5、D-38）。
        None => fs_syntax_before_grant(name, args, legacy_fs_syntax, line)
            .and_then(|()| Err(TsumugiError::filesystem_denied(line))),
    };
    // `list_dir` の整列の価格（fuel-bulk-charge-b3、#703-Q1 = A）。整列の後の並びだけで数える。
    // error・拒否では整列しないので 0。
    let list_dir_sort_fuel = match (name, &outcome) {
        ("list_dir", Ok(Value::List(names))) => list_dir_sort_fuel(names),
        _ => 0,
    };
    FsDispatch {
        outcome,
        label,
        destination_label,
        list_dir_sort_fuel,
    }
}

/// `list_dir` の整列の fuel（§4.1、版 `7` から。fuel-bulk-charge-b3 の needs-design issue #703 の判断 Q1 = A）。
///
/// 整列の後の並びを `s_1, …, s_n` として
/// `(Σ_{i=1}^{n-1} ceil(min(len(s_i), len(s_{i+1})) / 64)) × ceil(log2 n)`（n ≤ 1 なら 0。len は byte 長）を返す。
/// 隣り合う組ごとの値は Str の比較 1 回の値（[`crate::budget::FuelSchedule::str_compare`]）と同じ式である。
/// **価格であって比較の実回数の上限ではない**: 整列後の並び（返った名前の列をコードポイント順に並べたもの）
/// だけで決まり、adapter が返した順にも std の整列の比較回数にも依らない。実際の比較との差は名前の数の上限で
/// 抑えられた §4.2 の有界な超過である。比較の comparator の中では数えない。和と積は飽和演算。
pub fn list_dir_sort_fuel(sorted: &[Value]) -> u64 {
    let n = sorted.len();
    if n <= 1 {
        return 0;
    }
    let mut pairs: u64 = 0;
    for pair in sorted.windows(2) {
        let len = |v: &Value| match v {
            Value::Str(s) => s.as_str().len(),
            _ => 0,
        };
        pairs = pairs.saturating_add(crate::budget::FuelSchedule::str_compare(
            len(&pair[0]),
            len(&pair[1]),
        ));
    }
    // ceil(log2 n)（n ≥ 2）。
    let log2_ceil = u64::from(usize::BITS - (n - 1).leading_zeros());
    pairs.saturating_mul(log2_ceil)
}

/// 未 grant のときの arity・型・path 形式の検査（adapter/OS を呼ばない、§8.5）。
///
/// 検査の順は grant 済み経路（[`dispatch_filesystem_capability`]）と同じ。構文は
/// `legacy_fs_syntax` に従い、safe / 埋め込み host は `FilesystemTarget::parse`、legacy は
/// `legacy_lexical_check`。形式の誤りは `fs_route` と同じ `argument` error。
fn fs_syntax_before_grant(
    name: &str,
    args: &[Value],
    legacy_fs_syntax: bool,
    line: usize,
) -> Result<(), TsumugiError> {
    let path_count = if name == "rename" { 2 } else { 1 };
    let arity = if matches!(name, "write_file" | "append_file" | "rename") {
        2
    } else {
        1
    };
    check_arity(name, args, arity, line)?;
    // 型の検査を path 引数すべてについて済ませてから形式を検査する（grant 済み経路の
    // `rename` arm も from/to の型 → route の順）。
    let mut paths = Vec::with_capacity(path_count);
    for (index, arg) in args.iter().take(path_count).enumerate() {
        paths.push(require_str(arg, name, index + 1, line)?);
    }
    for path in paths {
        let valid = if legacy_fs_syntax {
            crate::capability::legacy_lexical_check(path).is_ok()
        } else {
            crate::capability::FilesystemTarget::parse(path).is_ok()
        };
        if !valid {
            return Err(fs_invalid_path_error(line));
        }
    }
    Ok(())
}

/// path の形式の誤り（catch 可能な `argument` error。host path を含めない）。
fn fs_invalid_path_error(line: usize) -> TsumugiError {
    TsumugiError::runtime_with_message_id(
        line,
        crate::error::ErrorKind::Argument,
        crate::stable_error::message_id::ARGUMENT_INVALID_PATH,
        "ファイルパスの形式が不正です",
    )
}

/// [`dispatch_fs`] の戻り値（Phase 6 R-1、§9.1）。outcome に加えて canonical resource label を運ぶ。
///
/// `label` は capability decision が `Allow`（成功・host error の両方）のとき `Some`、`Deny`
/// （未 grant・path/argument エラー・mount/op denial・Upsert の Create 不足）では `None` になる。
/// label の有無は routing が通ったか（＝ decision）で決まり、その後の adapter 成否とは独立する
/// （host error でも label は保持する、R-1 スライス）。非監査経路（sink なし）も常にこの型を受け取るが
/// label を無視し、triple 構築側だけが使う（観測挙動は不変）。
pub struct FsDispatch {
    /// filesystem 操作の結果。
    pub outcome: Result<Value, TsumugiError>,
    /// 認可に使った canonical resource label（`@<mount>/<component>/...`）。Allow のとき `Some`。
    pub label: Option<String>,
    /// `rename` の移動先の canonical resource label。`rename` が Allow のときだけ `Some`
    /// （移動元は `label`）。他の builtin と Deny では常に `None`。
    pub destination_label: Option<String>,
    /// `list_dir` が成功したときの整列の価格（[`list_dir_sort_fuel`]、版 `7` から）。両 engine が
    /// `charge_host_response_bytes` の直後・`track_result` の前に 1 回で払う。他の builtin・error・拒否では 0。
    pub list_dir_sort_fuel: u64,
}

/// routing 後の [`FilesystemTarget`] を canonical resource label 文字列へ組む（§9.1 / R-1 スライス）。
///
/// 形式は `@<mount>/<component>/...`。host absolute path・CWD・symlink 解決結果は含めない。
/// 同じ mount・同じ mount 相対 path は同じ label（＝同じ digest）になる。
fn canonical_resource_label(target: &crate::capability::FilesystemTarget) -> String {
    let mut label = String::from("@");
    label.push_str(target.mount.as_str());
    for component in target.path.components() {
        label.push('/');
        label.push_str(component);
    }
    label
}

/// filesystem builtin を frozen [`FilesystemCapability`] 経由で実行する（C5-c、案 B の grant 経路）。
///
/// tree/VM 両 engine が、filesystem authority が grant されているときにこの関数へ振り分ける
/// （未 grant の ambient 経路は従来の [`dispatch`]＝process-global sandbox のまま）。
///
/// # error 分離（capability-model 第8.5節）
///
/// - 引数の arity/型（`Str`）は adapter/authority 検査より先に検査する。
/// - script path の lexical 検証（[`crate::capability::FilesystemTarget::parse`]）は
///   capability lookup より先に行い、[`crate::capability::PathError`] は catch 可能な
///   `argument` error へ写す（authority channel と混在させない）。
/// - mount 未登録・operation 未 grant・許可外の存在/不存在は adapter/OS call 0 で単一の
///   catch 可能な `sandbox` denial（[`TsumugiError::filesystem_denied`]）にする。`null`/`false`
///   へ潰さない（存在 oracle 防止）。
/// - adapter 失敗（[`crate::capability::AdapterError`]、`SecureResolutionUnsupported` を含む）は
///   catch 可能な canonical `host` error（[`TsumugiError::host_adapter_failed`]）へ写す。
pub fn dispatch_filesystem_capability(
    name: &str,
    args: &[Value],
    filesystem: &crate::capability::FilesystemCapability,
    max_collection: u64,
    revision: crate::embedding::LanguageRevision,
    line: usize,
    label: &mut Option<String>,
) -> Result<Value, TsumugiError> {
    let mut destination_label = None;
    dispatch_filesystem_capability_labeled(
        name,
        args,
        filesystem,
        max_collection,
        revision,
        line,
        label,
        &mut destination_label,
    )
}

/// [`dispatch_filesystem_capability`] の本体。`rename` の移動先の label を `destination_label` へ
/// 運ぶ（移動元は `label`。どちらも Allow のときだけ `Some`）。
#[allow(clippy::too_many_arguments)]
fn dispatch_filesystem_capability_labeled(
    name: &str,
    args: &[Value],
    filesystem: &crate::capability::FilesystemCapability,
    max_collection: u64,
    revision: crate::embedding::LanguageRevision,
    line: usize,
    label: &mut Option<String>,
    destination_label: &mut Option<String>,
) -> Result<Value, TsumugiError> {
    use crate::capability::{FsOperation, OpenFileRequest, RemoveKind, WriteMode};

    match name {
        "read_file" => {
            check_arity(name, args, 1, line)?;
            let path = require_str(&args[0], name, 1, line)?;
            let mut file = fs_open(
                name,
                filesystem,
                path,
                OpenFileRequest::ReadExisting,
                line,
                label,
            )?;
            let bytes = file
                .read_to_end(None)
                .map_err(|_| fs_host_error(name, line))?;
            let text = String::from_utf8_lossy(&bytes).into_owned();
            Ok(Value::str_constant(text))
        }
        "read_lines" => {
            check_arity(name, args, 1, line)?;
            let path = require_str(&args[0], name, 1, line)?;
            let mut file = fs_open(
                name,
                filesystem,
                path,
                OpenFileRequest::ReadExisting,
                line,
                label,
            )?;
            let bytes = file
                .read_to_end(None)
                .map_err(|_| fs_host_error(name, line))?;
            let content = String::from_utf8_lossy(&bytes).into_owned();
            let mut lines = Vec::new();
            for content_line in content.lines() {
                check_collection_size(lines.len().saturating_add(1) as u64, max_collection, line)?;
                lines.push(Value::str_constant(content_line.to_string()));
            }
            Ok(Value::List(Tracked::constant(lines)))
        }
        "write_file" => {
            check_arity(name, args, 2, line)?;
            let path = require_str(&args[0], name, 1, line)?;
            let content = fs_content_arg(&args[1], name, line)?;
            let mut file = fs_open(
                name,
                filesystem,
                path,
                OpenFileRequest::Upsert {
                    mode: WriteMode::Truncate,
                },
                line,
                label,
            )?;
            file.write_all(content.as_bytes())
                .map_err(|_| fs_host_error(name, line))?;
            Ok(Value::Bool(true))
        }
        "append_file" => {
            check_arity(name, args, 2, line)?;
            let path = require_str(&args[0], name, 1, line)?;
            let content = fs_content_arg(&args[1], name, line)?;
            let mut file = fs_open(
                name,
                filesystem,
                path,
                OpenFileRequest::Upsert {
                    mode: WriteMode::Append,
                },
                line,
                label,
            )?;
            file.write_all(content.as_bytes())
                .map_err(|_| fs_host_error(name, line))?;
            Ok(Value::Bool(true))
        }
        "mkdir" => {
            check_arity(name, args, 1, line)?;
            let path = require_str(&args[0], name, 1, line)?;
            let (root, target) =
                fs_route(name, filesystem, path, FsOperation::Create, line, label)?;
            root.adapter
                .create_dir(&target.path)
                .map_err(|_| fs_host_error(name, line))?;
            Ok(Value::Bool(true))
        }
        "remove" => {
            check_arity(name, args, 1, line)?;
            let path = require_str(&args[0], name, 1, line)?;
            let (root, target) =
                fs_route(name, filesystem, path, FsOperation::Delete, line, label)?;
            root.adapter
                .remove(&target.path, RemoveKind::FileOrSymlink)
                .map_err(|_| fs_host_error(name, line))?;
            Ok(Value::Bool(true))
        }
        "remove_dir" => {
            check_arity(name, args, 1, line)?;
            let path = require_str(&args[0], name, 1, line)?;
            // remove_dir は空 directory のみ（`EmptyDirectory`）。非空は最も一般的な失敗要因の
            // ため、capability 経路の失敗を `directory_not_empty` category の host error へ写す
            // （REV-021 §17.6.5）。再帰削除は remove_tree（`RecursiveDelete`）を使う。
            let (root, target) =
                fs_route(name, filesystem, path, FsOperation::Delete, line, label)?;
            root.adapter
                .remove(&target.path, RemoveKind::EmptyDirectory)
                .map_err(|_| {
                    TsumugiError::host_adapter_failed(line, name, "directory_not_empty")
                })?;
            Ok(Value::Bool(true))
        }
        "remove_tree" => {
            check_arity(name, args, 1, line)?;
            let path = require_str(&args[0], name, 1, line)?;
            // 再帰削除は専用 capability `RecursiveDelete` を要求する（`EmptyDirectory` から
            // 暗黙昇格させない、REV-021 §17.6）。symlink は adapter がリンク自体を削除する。
            let (root, target) = fs_route(
                name,
                filesystem,
                path,
                FsOperation::RecursiveDelete,
                line,
                label,
            )?;
            root.adapter
                .remove(&target.path, RemoveKind::Tree)
                .map_err(|_| fs_host_error(name, line))?;
            Ok(Value::Bool(true))
        }
        "rename" => {
            check_arity(name, args, 2, line)?;
            let from = require_str(&args[0], name, 1, line)?;
            let to = require_str(&args[1], name, 2, line)?;
            // rename は source `Delete` と destination `Create` を要求する（第8.4節）。
            let (from_root, from_target) =
                fs_route(name, filesystem, from, FsOperation::Delete, line, label)?;
            let (to_root, to_target) = fs_route(
                name,
                filesystem,
                to,
                FsOperation::Create,
                line,
                destination_label,
            )
            .inspect_err(|_| *label = None)?;
            // rename は上書き版（replace=true）なので移動先の `Delete` も要求する（第8.4節、
            // D-39）。移動先の存在は調べない（§8.5）。Deny なので Upsert の Create 不足と同じく
            // 2 つの label を戻す（移動元の route だけ通った Deny も両方 None）。
            if !to_root.operations.contains(&FsOperation::Delete) {
                *label = None;
                *destination_label = None;
                return Err(TsumugiError::filesystem_denied(line));
            }
            from_root
                .adapter
                .rename(
                    &from_target.path,
                    to_root.adapter.as_ref(),
                    &to_target.path,
                    true,
                )
                .map_err(|_| fs_host_error(name, line))?;
            Ok(Value::Bool(true))
        }
        "list_dir" => {
            check_arity(name, args, 1, line)?;
            let path = require_str(&args[0], name, 1, line)?;
            let (root, target) = fs_route(name, filesystem, path, FsOperation::List, line, label)?;
            // `list_dir` は `Metadata` も事前に要求する（§8.4・§12、D-105）。path の存在は
            // 調べず adapter call 0 のまま、`List` 不足と同じ sandbox error にする（Deny なので
            // label を戻す）。
            if !root.operations.contains(&FsOperation::Metadata) {
                *label = None;
                return Err(TsumugiError::filesystem_denied(line));
            }
            // REV-009 §17.4（safe profile）: 個別 entry 取得失敗・非 UTF-8 名を黙殺せず、
            // それぞれ `directory_read` / `invalid_encoding` category の catch 可能な `host`
            // error へ写す（部分結果を成功 List として返さない）。
            let entries = root
                .adapter
                .list(&target.path, None)
                .map_err(|e| fs_list_error(name, e, line))?;
            let mut names = Vec::new();
            for entry in entries {
                // adapter の契約違反（空・`.`・`..`・`/` 入り、§8.4）は catch 可能な host error
                // （category `invalid_entry_name`）にし、部分結果を成功 List にしない（D-106・D-156）。
                if !is_valid_entry_name(&entry.name) {
                    return Err(TsumugiError::host_adapter_failed(
                        line,
                        name,
                        "invalid_entry_name",
                    ));
                }
                check_collection_size(names.len().saturating_add(1) as u64, max_collection, line)?;
                names.push(Value::str_constant(entry.name));
            }
            // REV-017: 整列キーを全順序 TotalOrder へ一本化する。list_dir の要素は常に Str
            // なので実効順序はコードポイント順で両 revision 同一だが、キー経路を全順序へ
            // 寄せて backend 差・将来の型拡張差を作らない（§17.8.4）。整列はエラーにならな
            // かった名前集合に対してのみ行う（REV-009 の per-entry 処理は不変）。
            // 両 revision で同じ比較（Str のコードポイント順）で整列する。revision 0.20 以下の
            // `sort_by_key(to_string)` は比較ごとに 2 つの名前を描画するだけで並びは同じなので
            // やめた（fuel-bulk-charge-b3 の Q3 = A）。払う量は整列の後の並びで決まる価格
            // （[`list_dir_sort_fuel`]、`dispatch_fs` で数える）で、比較の回数に依らない。
            let _ = revision;
            names.sort_by(crate::value::TotalOrder::compare);
            Ok(Value::List(Tracked::constant(names)))
        }
        "file_size" => {
            check_arity(name, args, 1, line)?;
            let path = require_str(&args[0], name, 1, line)?;
            let (root, target) =
                fs_route(name, filesystem, path, FsOperation::Metadata, line, label)?;
            let meta = root
                .adapter
                .metadata(&target.path, true)
                .map_err(|_| fs_host_error(name, line))?;
            Ok(Value::Int(checked_file_size_to_i64(meta.size_bytes, line)?))
        }
        "is_file" => {
            check_arity(name, args, 1, line)?;
            let path = require_str(&args[0], name, 1, line)?;
            let kind = fs_metadata_kind(name, filesystem, path, line, label)?;
            Ok(Value::Bool(matches!(
                kind,
                Some(crate::capability::EntryKind::File)
            )))
        }
        "is_dir" => {
            check_arity(name, args, 1, line)?;
            let path = require_str(&args[0], name, 1, line)?;
            let kind = fs_metadata_kind(name, filesystem, path, line, label)?;
            Ok(Value::Bool(matches!(
                kind,
                Some(crate::capability::EntryKind::Directory)
            )))
        }
        "path_exists" => {
            check_arity(name, args, 1, line)?;
            let path = require_str(&args[0], name, 1, line)?;
            let kind = fs_metadata_kind(name, filesystem, path, line, label)?;
            Ok(Value::Bool(kind.is_some()))
        }
        // is_filesystem_builtin と本 match は同じ名前集合を持つ。ここへ来ない。
        _ => Err(TsumugiError::filesystem_denied(line)),
    }
}

/// write/append の content 引数を取り出す。境界が [`render_fs_content_budgeted`] で `Str` へ
/// 描画済みにするので、予算を見ない `Display` の描画はここでは行わず、`Str` 以外は型エラーにする。
fn fs_content_arg(value: &Value, name: &str, line: usize) -> Result<String, TsumugiError> {
    Ok(require_str(value, name, 2, line)?.to_string())
}

/// adapter が返した `DirectoryEntry.name` が §8.4 の契約を満たすか。空・`.`・`..`・`/` を
/// 含む名前は契約違反。separator は §8.2 のとおり `/` だけで、`\`・`:` などは検査しない。
fn is_valid_entry_name(entry_name: &str) -> bool {
    !(entry_name.is_empty() || entry_name == "." || entry_name == ".." || entry_name.contains('/'))
}

/// filesystem 操作失敗を canonical `host` error（category `filesystem`）へ写す。
fn fs_host_error(name: &str, line: usize) -> TsumugiError {
    TsumugiError::host_adapter_failed(line, name, "filesystem")
}

/// `list_dir` の adapter 失敗を category 付きの `host` error へ写す（REV-009 §17.4）。
///
/// 個別 entry 取得失敗は `directory_read`、非 UTF-8 名は `invalid_encoding`、その他は
/// 一般の `filesystem` category とする。
fn fs_list_error(name: &str, error: crate::capability::AdapterError, line: usize) -> TsumugiError {
    let category = match error {
        crate::capability::AdapterError::DirectoryReadFailed => "directory_read",
        crate::capability::AdapterError::NonUtf8EntryName => "invalid_encoding",
        _ => "filesystem",
    };
    TsumugiError::host_adapter_failed(line, name, category)
}

/// script path を parse し、mount routing と operation 認可を行う（第8.2・8.4・8.5節）。
///
/// lexical error は `argument`、mount 未登録・operation 未 grant は単一の `sandbox` denial。
fn fs_route<'a>(
    name: &str,
    filesystem: &'a crate::capability::FilesystemCapability,
    path: &str,
    operation: crate::capability::FsOperation,
    line: usize,
    label: &mut Option<String>,
) -> Result<
    (
        &'a crate::capability::FilesystemRoot,
        crate::capability::FilesystemTarget,
    ),
    TsumugiError,
> {
    let _ = name;
    // legacy profile は host path（絶対/相対）を登録 root 最長一致で mount 相対へ翻訳する
    // （§4.2/§5）。safe / 埋め込み host（translator なし）は従来どおり `@mount/...` 構文を
    // `FilesystemTarget::parse` で解釈し、絶対パスは `PathError::Absolute` で拒否する。
    let target = match filesystem.legacy_translator() {
        Some(translator) => match translator.translate(path) {
            // route 先 root 無し（sandbox 範囲外）は単一の sandbox denial（存在 oracle 防止）。
            Ok(None) => return Err(TsumugiError::filesystem_denied(line)),
            Ok(Some(target)) => target,
            Err(_) => {
                return Err(TsumugiError::runtime_with_message_id(
                    line,
                    crate::error::ErrorKind::Argument,
                    crate::stable_error::message_id::ARGUMENT_INVALID_PATH,
                    "ファイルパスの形式が不正です",
                ));
            }
        },
        None => crate::capability::FilesystemTarget::parse(path).map_err(|_| {
            // lexical 検証を capability lookup より先に行う（PathError は catch 可能な argument
            // error。authority channel と分離する、第8.5節）。message に host path を含めない。
            TsumugiError::runtime_with_message_id(
                line,
                crate::error::ErrorKind::Argument,
                crate::stable_error::message_id::ARGUMENT_INVALID_PATH,
                "ファイルパスの形式が不正です",
            )
        })?,
    };
    // mount 完全一致で root を引く。未登録は単一の sandbox denial（存在 oracle 防止）。
    let Some(root) = filesystem.root(&target.mount) else {
        return Err(TsumugiError::filesystem_denied(line));
    };
    // operation が grant されていなければ adapter call 0 で denial。
    if !root.operations.contains(&operation) {
        return Err(TsumugiError::filesystem_denied(line));
    }
    // routing と operation 認可が通った時点で canonical resource label を確定する（§9.1 / R-1）。
    // この後 adapter が失敗（host error）しても label は保持する。
    *label = Some(canonical_resource_label(&target));
    Ok((root, target))
}

/// path を route してから file を open する（read/write 系）。
fn fs_open(
    name: &str,
    filesystem: &crate::capability::FilesystemCapability,
    path: &str,
    request: crate::capability::OpenFileRequest,
    line: usize,
    label: &mut Option<String>,
) -> Result<Box<dyn crate::capability::FileHandle>, TsumugiError> {
    use crate::capability::{FsOperation, OpenFileRequest};
    // open request に対応する FsOperation を確定する（第8.4節 operation matrix）。
    let operation = match request {
        OpenFileRequest::ReadExisting => FsOperation::Read,
        OpenFileRequest::WriteExisting { .. } => FsOperation::Write,
        OpenFileRequest::CreateNew { .. } => FsOperation::Create,
        // Upsert は Write+Create を事前要求する（第8.4節）。ここでは Write を代表 op として
        // route し、Create の可否は下で追加検査する。
        OpenFileRequest::Upsert { .. } => FsOperation::Write,
    };
    let (root, target) = fs_route(name, filesystem, path, operation, line, label)?;
    // Upsert は Write+Create を事前要求する（第8.4節）。route では Write を検査済みなので、
    // 追加で Create の grant を確認する（不足なら adapter call 0 の sandbox denial）。
    if matches!(request, OpenFileRequest::Upsert { .. })
        && !root.operations.contains(&FsOperation::Create)
    {
        // Upsert の Create 不足は route 成功後の Deny（§9.1 / R-AT-02d）。label は fs_route で
        // 立っているが decision が Deny なので None へ戻し、Path を Omitted にする。
        *label = None;
        return Err(TsumugiError::filesystem_denied(line));
    }
    root.adapter
        .open_file(&target.path, request)
        .map_err(|_| fs_host_error(name, line))
}

/// path を route して metadata を取得し、[`EntryKind`] を返す（exists/is_file/is_dir 用）。
///
/// not-found は `None`（許可 root 内の benign な不存在。存在 oracle は route/認可で担保済み）。
/// route 失敗（mount/op 不足）は `sandbox` denial、adapter 失敗は `host` error。
fn fs_metadata_kind(
    name: &str,
    filesystem: &crate::capability::FilesystemCapability,
    path: &str,
    line: usize,
    label: &mut Option<String>,
) -> Result<Option<crate::capability::EntryKind>, TsumugiError> {
    use crate::capability::FsOperation;
    let (root, target) = fs_route(name, filesystem, path, FsOperation::Metadata, line, label)?;
    match root.adapter.metadata(&target.path, true) {
        Ok(meta) => Ok(Some(meta.kind)),
        // 許可 root 内の not-found は benign（false へ写す）。それ以外の adapter 失敗も
        // exists/type 系は従来 bool を返すため、ここでは None（=不存在扱い）に畳む。
        Err(_) => Ok(None),
    }
}

// =============================================================================
// パス・ファイルシステム系
// =============================================================================

pub fn builtin_path_join(args: &[Value], line: usize) -> Result<Value, TsumugiError> {
    check_path_join_args(args, line)?;
    let mut path = std::path::PathBuf::new();
    for arg in args {
        if let Value::Str(s) = arg {
            path.push(s.as_str());
        }
    }
    Ok(Value::str_constant(path.to_string_lossy().to_string()))
}

/// 全引数を左から右へ Str として検査し、非 Str を1つでも見つけたら結合を開始しない。
/// 非 Str を無言で欠落させない（AUD-034, semantic-decisions.md §9）。
fn check_path_join_args(args: &[Value], line: usize) -> Result<(), TsumugiError> {
    for (index, arg) in args.iter().enumerate() {
        if !matches!(arg, Value::Str(_)) {
            return Err(TsumugiError::builtin_arg_type(
                line,
                "path_join",
                index + 1,
                "Str",
                arg,
            ));
        }
    }
    Ok(())
}

/// `path_join` の budget-aware 版。型の検査のあと、引数を左から 1 つずつ `PathBuf::push` し、
/// push のたびに path の長さを `max_single_string_bytes` と比べる。超えた時点で残りを push せずに
/// `SingleStringBytes` 超過で止まる（`requested` = 超えた時点の path の長さ）。
pub fn builtin_path_join_budgeted(
    args: &[Value],
    budget: &mut crate::budget::BudgetLedger,
    line: usize,
) -> Result<Value, TsumugiError> {
    check_path_join_args(args, line)?;
    let mut path = std::path::PathBuf::new();
    for arg in args {
        if let Value::Str(s) = arg {
            path.push(s.as_str());
            budget
                .check_single_string_len(
                    Some(path.as_os_str().len() as u64),
                    crate::budget::ExecutionPhase::Run,
                )
                .map_err(|stop| crate::budget::control_stop_to_error(stop, 0, line))?;
        }
    }
    Ok(Value::str_constant(path.to_string_lossy().to_string()))
}

// C10: ambient fs builtin（mkdir/remove/remove_dir/remove_tree/rename/list_dir/file_size/
// is_file/is_dir と remove_symlink_entry helper）の `sandbox::check_*` + 生 `std::fs` 実装は
// 削除した。これらは tree/VM の dispatch 境界で必ず capability 経路（[`dispatch_fs`] →
// [`dispatch_filesystem_capability`]）を通る。`path_join` は純関数なので残す。

// =============================================================================
// 結果の要素数の課金（fuel-bulk-charge-a、execution-control §4.1）
// =============================================================================

/// 要素を作る・複製する builtin（`range` / `keys` / `values` / List の `slice` / List の `reverse` /
/// `split`）の結果の要素数 n を、`dispatch` の前に tree・VM が同じ位置で fuel へ払うために数える。
///
/// 順は「arity・型の検査 → 要素数の上限の検査（range は Vec の容量も） → fuel n → 結果の確保」。ここは検査を
/// 通る引数のときだけ `Some(n)` を返し、arity・型の誤りや n が上限を超える場合は `None`（課金せず、
/// その後の `dispatch` が同じ error を返す）。Str の `slice` / `reverse` は要素でなく UTF-8 の copy
/// なので `None`（fuel-bulk-charge-b の範囲）。
#[deny(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn result_element_count(name: &str, args: &[Value], max_collection: u64) -> Option<u64> {
    let count: u64 = match (name, args) {
        ("range", [Value::Int(start), Value::Int(end)]) => {
            range_count(*start, *end, max_collection, MAX_LIST_ELEMENTS).ok()?
        }
        ("keys", [Value::Dict(map)]) | ("values", [Value::Dict(map)]) => map.len() as u64,
        ("slice", [Value::List(v), Value::Int(start), Value::Int(end)]) => {
            let start = clamp_position(*start, v.len());
            let end = clamp_position(*end, v.len());
            end.saturating_sub(start) as u64
        }
        ("reverse", [Value::List(v)]) => v.len() as u64,
        ("split", [Value::Str(s), Value::Str(sep)]) => {
            // 上限を 1 つ超えたところで数えるのをやめる（`dispatch` が collection の上限の error を返す）。
            let cap = max_collection.saturating_add(1);
            let mut n: u64 = 0;
            for _ in s.split(sep.as_str()) {
                n += 1;
                if n >= cap {
                    break;
                }
            }
            n
        }
        _ => return None,
    };
    (count <= max_collection).then_some(count)
}

// =============================================================================
// Str 引数の走査の課金（fuel-bulk-charge-b、execution-control §4.1）
// =============================================================================

/// Str の引数を走査する builtin が走査しうる Str 引数の byte 長の合計を、走査の前に tree・VM が同じ
/// 位置（arity・型の検査の後、走査の前）で `ceil(bytes / 64)` の fuel へ払うために数える。
///
/// 規則は「Str の引数を走査したら払う」の 1 つで、結果が新しい String body を作るか（作れば body の copy は
/// 別に `charge_string` で払う）で分けない。arity・型が合わない呼び出しは `None`（課金せず、その後の
/// builtin が同じ error を返す）。List の `slice` / `reverse`・List の `contains` は対象でない。
pub fn str_scan_bytes(name: &str, args: &[Value]) -> Option<u64> {
    fn len(s: &str) -> u64 {
        s.len() as u64
    }
    let bytes = match (name, args) {
        ("len", [Value::Str(s)])
        | ("to_int", [Value::Str(s)])
        | ("to_float", [Value::Str(s)])
        | ("upper", [Value::Str(s)])
        | ("lower", [Value::Str(s)])
        | ("trim", [Value::Str(s)])
        | ("reverse", [Value::Str(s)])
        | ("contains", [Value::Str(s), Value::Str(_)])
        | ("slice", [Value::Str(s), Value::Int(_), Value::Int(_)])
        | ("format_time", [Value::Int(_), Value::Str(s)])
        | ("join", [Value::List(_), Value::Str(s)]) => len(s),
        // Dict の key の検索（版 `6` から。fuel-bulk-charge-b2）。key の byte 長。
        ("has_key", [Value::Dict(_), Value::Str(k)])
        | ("contains", [Value::Dict(_), Value::Str(k)]) => len(k),
        ("starts_with", [Value::Str(s), Value::Str(t)])
        | ("ends_with", [Value::Str(s), Value::Str(t)]) => len(s).min(len(t)),
        ("split", [Value::Str(s), Value::Str(t)]) => len(s).saturating_add(len(t)),
        ("replace", [Value::Str(s), Value::Str(old), Value::Str(new)]) => {
            len(s).saturating_add(len(old)).saturating_add(len(new))
        }
        ("path_join", _) => {
            let mut total: u64 = 0;
            for arg in args {
                let Value::Str(s) = arg else {
                    return None;
                };
                total = total.saturating_add(len(s));
            }
            total
        }
        _ => return None,
    };
    Some(bytes)
}

/// `sort` の整列に使う、失敗を返せる自前の安定マージソート（fuel-bulk-charge-b3、needs-design issue #705 の
/// 判断 Q1 = A）。`SortCompare`（revision 0.21 以降）と `SortKeys`（revision 0.20 以下）の両方がこれで整列する。
///
/// 手順（比較の回数と組を決め、fuel の値の一部になる。変えるときは `fuel_accounting_revision` を上げる。§3.1）:
///
/// - 要素数 n が 1 以下なら比較せずに返す。
/// - それ以外は前半 `n / 2`（切り捨て）個と後半の残りに分け、前半・後半の順に再帰で整列してから merge する。
/// - merge は左（前半）と右（後半）の先頭を `cmp(左, 右)` で比べ、`Greater` のときだけ右を取り、それ以外
///   （`Less`・`Equal`）は左を取る（安定）。片方が尽きたら残りを比較せずに続ける。
///
/// 比較の回数は `n × ceil(log2 n)` 以下で、std の整列の実装（toolchain の版）に依らない。再帰の深さは
/// `ceil(log2 n)` 以下で、要素の値の入れ子の深さに依らない。要素は clone せず move する（`T` に `Clone` を
/// 求めない。`Vec::split_off` と merge 先の `Vec` の間で要素を動かす）。比較関数が最初に `Err` を返した
/// ところで整列をやめてその `Err` を返す（以降の比較をしない）。途中の並びは返さない。
pub fn stable_merge_sort_by<T, E>(
    items: Vec<T>,
    cmp: &mut dyn FnMut(&T, &T) -> Result<std::cmp::Ordering, E>,
) -> Result<Vec<T>, E> {
    let n = items.len();
    if n <= 1 {
        return Ok(items);
    }
    let mut left = items;
    let right = left.split_off(n / 2);
    let left = stable_merge_sort_by(left, cmp)?;
    let right = stable_merge_sort_by(right, cmp)?;
    let mut merged = Vec::with_capacity(n);
    let mut li = left.into_iter().peekable();
    let mut ri = right.into_iter().peekable();
    loop {
        let take_right = match (li.peek(), ri.peek()) {
            (Some(l), Some(r)) => cmp(l, r)? == std::cmp::Ordering::Greater,
            (Some(_), None) => false,
            (None, Some(_)) => true,
            (None, None) => break,
        };
        let next = if take_right { ri.next() } else { li.next() };
        if let Some(item) = next {
            merged.push(item);
        }
    }
    Ok(merged)
}

/// [`str_scan_bytes`] の走査の fuel を払う（tree・VM の builtin 境界と bulk の開始の段で共有する）。
pub fn charge_str_scan(
    name: &str,
    args: &[Value],
    budget: &mut crate::budget::BudgetLedger,
) -> Result<(), crate::budget::ControlStop> {
    match str_scan_bytes(name, args) {
        Some(bytes) => budget.charge_utf8_scan(bytes, crate::budget::ExecutionPhase::Run),
        None => Ok(()),
    }
}

/// `args()` の各要素（`Value::Str`）の String body の copy の fuel（要素ごとの `ceil(bytes / 64)` の和。
/// 版 `6` から。fuel-bulk-charge-b2）。tree・VM が同じ値を払う。
pub fn args_copy_fuel(argv: &[Value]) -> u64 {
    argv.iter()
        .map(|v| match v {
            Value::Str(s) => crate::budget::FuelSchedule::utf8_payload(s.len() as u64),
            _ => 0,
        })
        .fold(0u64, u64::saturating_add)
}

/// filesystem builtin の path 引数（Str）の byte 長の合計（fuel-bulk-charge-b）。`write_file` /
/// `append_file` の第 2 引数（内容）は含めない。path は `host_request_bytes` の counter には数えない
/// （[`host_call_request_bytes`]）が、host 境界へ渡して capability の path の検査で走査するので、
/// request の fuel（`ceil(bytes / 64)`）には内容と合わせて数える。
pub fn host_call_path_bytes(name: &str, args: &[Value]) -> u64 {
    let content_index = matches!(name, "write_file" | "append_file").then_some(1);
    args.iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != content_index)
        .map(|(_, v)| match v {
            Value::Str(s) => s.len() as u64,
            _ => 0,
        })
        .fold(0u64, |acc, n| acc.saturating_add(n))
}

// =============================================================================
// ディスパッチ関数
// =============================================================================

/// PureCore builtin と、両engineが値だけで実行できる `push` / `pop` を名前で呼び出す。
/// 該当すれば Ok(Some(value))、該当しなければ Ok(None) を返す。
/// map/filter/each/print/input/exit/args は実行コンテキスト依存のため含まない。
/// 内部命令 `__pop_update` は public 名として持たない（AUD-049）。list 本体の書き戻しは、
/// VM の [`crate::opcode::OpCode::PopBinding`] と tree の pop 実装が binding の値を
/// [`crate::value::Value::list_pop_tracked`] で書き換えて行う（fix-cow-copy-parity）。
pub fn dispatch(
    name: &str,
    args: &[Value],
    max_collection: u64,
    line: usize,
) -> Result<Option<Value>, TsumugiError> {
    let result = match name {
        "len" => builtin_len(args, line)?,
        "push" => builtin_push(args, max_collection, line)?,
        "pop" => builtin_pop(args, line)?,
        "keys" => builtin_keys(args, max_collection, line)?,
        "values" => builtin_values(args, max_collection, line)?,
        "has_key" => builtin_has_key(args, line)?,
        "type" => builtin_type(args, line)?,
        "slice" => builtin_slice(args, line)?,
        "reverse" => builtin_reverse(args, line)?,
        "range" => builtin_range(args, max_collection, line)?,
        "split" => builtin_split(args, max_collection, line)?,
        // sort / join / to_str / contains / replace / path_join は budget-aware 版（builtin_sort_budgeted /
        // builtin_join_budgeted / builtin_to_str_budgeted / builtin_contains_budgeted /
        // builtin_replace_budgeted / builtin_path_join_budgeted）へ移し、tree/VM の dispatch
        // 境界が intercept する。ここへは到達しない（budget を持てない dispatch では
        // 共有 DAG の指数時間／出力を有限化できない）。
        "trim" => builtin_trim(args, line)?,
        "upper" => builtin_upper(args, line)?,
        "lower" => builtin_lower(args, line)?,
        "starts_with" => builtin_starts_with(args, line)?,
        "ends_with" => builtin_ends_with(args, line)?,
        "to_int" => builtin_to_int(args, line)?,
        "to_float" => builtin_to_float(args, line)?,
        "abs" => builtin_abs(args, line)?,
        "min" => builtin_min(args, line)?,
        "max" => builtin_max(args, line)?,
        "floor" => builtin_floor(args, line)?,
        "ceil" => builtin_ceil(args, line)?,
        "round" => builtin_round(args, line)?,
        "format_time" => builtin_format_time(args, line)?,
        // C10: fs builtin（read_file/.../is_dir の 14 名）は dispatch へ来ない。tree/VM の
        // 境界が `is_filesystem_builtin` で intercept し capability 経路（dispatch_fs）へ回す。
        // `path_join` は budget-aware 版へ移し、上の注記のとおり dispatch 境界が intercept する。
        _ => return Ok(None),
    };
    Ok(Some(result))
}

// =============================================================================
// ヘルパー関数
// =============================================================================

pub fn format_unix_timestamp(timestamp: i64, format: &str) -> String {
    let secs_per_day: i64 = 86400;

    // days と day_secs を正しく計算（負のタイムスタンプ対応）
    // Rust の % は truncated division なので、負の場合は補正する
    let mut days = timestamp.div_euclid(secs_per_day);
    let day_secs = timestamp.rem_euclid(secs_per_day) as u32;
    let hours = day_secs / 3600;
    let minutes = (day_secs % 3600) / 60;
    let seconds = day_secs % 60;

    // Gregorian暦は400年ごとに曜日・うるう年の並びが繰り返される。
    // 先に周期分を移動しておくことで、年ごとの反復をtimestampによらず最大399回に制限する。
    const YEARS_PER_GREGORIAN_CYCLE: i64 = 400;
    const DAYS_PER_GREGORIAN_CYCLE: i64 = 146_097;
    let cycles = days.div_euclid(DAYS_PER_GREGORIAN_CYCLE);
    days = days.rem_euclid(DAYS_PER_GREGORIAN_CYCLE);
    let mut year = 1970 + cycles * YEARS_PER_GREGORIAN_CYCLE;

    loop {
        let days_in_year = if is_leap_year(year) { 366 } else { 365 };
        if days < days_in_year {
            break;
        }
        days -= days_in_year;
        year += 1;
    }

    let month_days = if is_leap_year(year) {
        [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    } else {
        [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    };
    let mut month: u32 = 1;
    for md in month_days {
        if days < md {
            break;
        }
        days -= md;
        month += 1;
    }
    let day = days + 1;

    format
        .replace("%Y", &format!("{:04}", year))
        .replace("%m", &format!("{:02}", month))
        .replace("%d", &format!("{:02}", day))
        .replace("%H", &format!("{:02}", hours))
        .replace("%M", &format!("{:02}", minutes))
        .replace("%S", &format!("{:02}", seconds))
        // UTC 固定のタイムゾーンマーカー（semantic-decisions.md §20）。
        // 置換値は定数リテラルで、chrono・システム TZ・ロケール・システムクロックに依存しない。
        .replace("%z", "+0000")
        .replace("%Z", "UTC")
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

#[cfg(test)]
mod host_call_triple_tests {
    //! `host_call_triple_with_bodies` の分類ユニットテスト（§7.2/§8）。full run を回さずに、deny/allow/
    //! host-error × read/write の分類と triple の ID 再利用・emission 順序を固定する。
    use super::{HostCallBodies, host_call_body_values, host_call_triple_with_bodies};
    use crate::audit::{
        AuditEvent, AuditField, AuditFieldClass, AuditPayload, AuditScalar, AuditValue,
        CapabilityDecisionKind, EffectStatus, HostCallOutcome, RedactionPolicy,
    };
    use crate::error::{ErrorKind, TsumugiError};
    use crate::value::Tracked;
    use crate::value::Value;

    /// SC-AT-11: 文字列 1 つの redaction 前の値（`Scalar(Utf8)`）の §9.2 encoding の長さ。借用の型を使わず
    /// owned の `AuditValue` で測る（borrowed と owned の一致の確かめを兼ねる）。
    fn owned_len(s: &str) -> u64 {
        crate::audit::cbor::encoded_len(&AuditValue::Scalar(AuditScalar::Utf8(s.to_string())))
            .expect("encode できる")
    }

    /// 文字列の引数列。
    fn strs(items: &[&str]) -> Vec<Value> {
        items
            .iter()
            .map(|s| Value::str_constant((*s).to_string()))
            .collect()
    }

    /// 既定 policy・sample label でのテスト用 triple 構築（Allow は label あり、Deny は None を
    /// 呼び出し側で与える）。`args` は評価済みの引数（先頭が requested path。空なら引数型エラー）。
    fn triple(
        id: u64,
        name: &str,
        request_bytes: u64,
        result: &Result<Value, TsumugiError>,
        response_bytes: u64,
        label: Option<&str>,
        args: &[Value],
    ) -> [AuditEvent; 3] {
        host_call_triple_with_bodies(
            id,
            name,
            args,
            result,
            request_bytes,
            response_bytes,
            &RedactionPolicy::default(),
            label,
            None,
            HostCallBodies {
                request: None,
                response: None,
                request_original_bytes: super::request_original_bytes(name, args),
                response_original_bytes: super::response_original_bytes(name, result),
            },
        )
    }

    /// R-1b: allow-list 入り policy で write 系の body が Reveal され、read 系 request は body 無し。
    #[test]
    fn body_reveal_follows_allow_list_for_write_and_read() {
        use crate::audit::{AuditDirection, AuditFieldKey, RedactionMode};
        let key = |op: &str, direction, field: &str| AuditFieldKey {
            operation: op.to_string(),
            direction,
            field: field.to_string(),
        };
        // "hello" の redaction 前の値は [0,[4,"hello"]] = 10 byte（CBOR header 込み）。
        assert_eq!(owned_len("hello"), 10);
        let policy_with_limit = |limit: u64| RedactionPolicy {
            body_mode: RedactionMode::Reveal,
            reveal_body_fields: [
                key("write_file", AuditDirection::Request, "body"),
                key("write_file", AuditDirection::Request, "1"),
            ]
            .into_iter()
            .collect(),
            max_revealed_body_bytes: limit,
            ..RedactionPolicy::default()
        };
        let args = strs(&["0123456", "hello"]);
        let text = AuditValue::Scalar(AuditScalar::Utf8("hello".to_string()));
        let ok: Result<Value, TsumugiError> = Ok(Value::Bool(true));
        let build = |policy: &RedactionPolicy| {
            let bodies = host_call_body_values("write_file", &args, &ok, policy);
            host_call_triple_with_bodies(
                1,
                "write_file",
                &args,
                &ok,
                5,
                0,
                policy,
                Some("@data/a"),
                None,
                bodies,
            )
        };

        // 上限（CBOR header 込み）とちょうど等しい本文は Reveal される（SC-AT-13）。
        let t = build(&policy_with_limit(10));
        let revealed = AuditField::Revealed {
            class: AuditFieldClass::Body,
            value: text,
            original_bytes: 10,
        };
        match &t[0] {
            AuditEvent::HostCallStarted { request, .. } => {
                assert_eq!(request.fields["body"], revealed);
                match &request.fields["arguments"] {
                    AuditField::Revealed {
                        value: AuditValue::Sequence(items),
                        ..
                    } => {
                        assert!(matches!(
                            items[0],
                            AuditField::Omitted {
                                class: AuditFieldClass::Path,
                                ..
                            }
                        ));
                        assert_eq!(items[1], revealed);
                    }
                    other => panic!("{other:?}"),
                }
            }
            other => panic!("{other:?}"),
        }
        // response 側は allow-list 外なので Omitted。
        match &t[2] {
            AuditEvent::HostCallFinished { response, .. } => assert!(matches!(
                response.fields["body"],
                AuditField::Omitted {
                    class: AuditFieldClass::Body,
                    original_bytes: 0
                }
            )),
            other => panic!("{other:?}"),
        }

        // 1 byte 超えると全体 Omitted。本文の複製も作られない（SC-AT-13）。
        let over = policy_with_limit(9);
        let bodies = host_call_body_values("write_file", &args, &ok, &over);
        assert!(bodies.request.is_none() && bodies.response.is_none());
        match &build(&over)[0] {
            AuditEvent::HostCallStarted { request, .. } => assert_eq!(
                request.fields["body"],
                AuditField::Omitted {
                    class: AuditFieldClass::Body,
                    original_bytes: 10
                }
            ),
            other => panic!("{other:?}"),
        }
        // 既定 policy（max_revealed_body_bytes = 0）でも複製しない。original_bytes は同じ。
        let default = RedactionPolicy::default();
        let bodies = host_call_body_values("write_file", &args, &ok, &default);
        assert!(bodies.request.is_none() && bodies.response.is_none());
        assert_eq!(
            super::request_original_bytes("write_file", &args),
            10,
            "借用の値の size pass"
        );
    }

    /// SC-AT-14: canary を入れた path・本文は、triple を §9.2 の encoder で encode した byte 列に平文で
    /// 現れない（Allow・Deny、既定 policy と上限超え）。同じ入力では byte 列が 100 回一致する。
    #[test]
    fn canary_is_absent_from_encoded_bytes_and_encoding_is_deterministic() {
        use crate::audit::RedactionMode;
        use crate::audit::cbor::encode_to_vec;
        let contains = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).any(|w| w == needle);
        use crate::audit::{AuditDirection, AuditFieldKey};
        let key = |op: &str, direction, field: &str| AuditFieldKey {
            operation: op.to_string(),
            direction,
            field: field.to_string(),
        };
        // allow-list に載せ、上限だけで Reveal を止める（上限の比較が効いていることを確かめる）。
        let with_limit = |limit: u64| RedactionPolicy {
            body_mode: RedactionMode::Reveal,
            reveal_body_fields: [
                key("write_file", AuditDirection::Request, "body"),
                key("write_file", AuditDirection::Request, "1"),
                key("read_file", AuditDirection::Response, "body"),
            ]
            .into_iter()
            .collect(),
            max_revealed_body_bytes: limit,
            ..RedactionPolicy::default()
        };
        let over_limit = with_limit(4);
        let args = strs(&["@data/CANARYPATH.txt", "CANARYBODY"]);
        let write_ok: Result<Value, TsumugiError> = Ok(Value::Bool(true));
        let denied: Result<Value, TsumugiError> = Err(TsumugiError::filesystem_denied(1));
        let read_ok: Result<Value, TsumugiError> =
            Ok(Value::str_constant("CANARYBODY".to_string()));
        let encode_all = |policy: &RedactionPolicy,
                          name: &str,
                          result: &Result<Value, TsumugiError>,
                          label: Option<&str>| {
            let bodies = host_call_body_values(name, &args, result, policy);
            let events = host_call_triple_with_bodies(
                1, name, &args, result, 10, 10, policy, label, None, bodies,
            );
            events
                .iter()
                .flat_map(|e| encode_to_vec(e).expect("encode できる"))
                .collect::<Vec<u8>>()
        };
        for policy in [RedactionPolicy::default(), over_limit] {
            let cases = [
                ("write_file", &write_ok, Some("@data/CANARYPATH.txt")),
                ("write_file", &denied, None),
                ("read_file", &read_ok, Some("@data/CANARYPATH.txt")),
            ];
            for (name, result, label) in cases {
                let first = encode_all(&policy, name, result, label);
                assert!(
                    !contains(&first, b"CANARY"),
                    "{name}: canary が byte 列に現れる"
                );
                assert!(!contains(&first, b"CANARYPATH"));
                for _ in 0..100 {
                    assert_eq!(first, encode_all(&policy, name, result, label));
                }
            }
        }
        // 空振りでないこと: 上限を encode 長（15）以上にすると本文は現れ、path は現れない。
        let roomy = with_limit(owned_len("CANARYBODY"));
        let bytes = encode_all(
            &roomy,
            "write_file",
            &write_ok,
            Some("@data/CANARYPATH.txt"),
        );
        assert!(contains(&bytes, b"CANARYBODY"));
        assert!(!contains(&bytes, b"CANARYPATH"));
    }

    /// read_file / read_lines の response の `original_bytes` と Reveal の境界（SC-AT-11・SC-AT-13）。
    #[test]
    fn response_original_bytes_measures_read_results_by_encoding() {
        use crate::audit::{AuditDirection, AuditFieldKey, RedactionMode};
        let read_file: Result<Value, TsumugiError> = Ok(Value::str_constant("hello".to_string()));
        assert_eq!(super::response_original_bytes("read_file", &read_file), 10);
        // 失敗・write は 0。
        let failed: Result<Value, TsumugiError> = Err(TsumugiError::filesystem_denied(1));
        assert_eq!(super::response_original_bytes("read_file", &failed), 0);
        // read_lines: 各行を Revealed の Body 要素にした Sequence の encode 長（owned の型で測る）。
        let lines = ["ab", "cde"];
        let list = Value::List(Tracked::constant(
            lines
                .iter()
                .map(|l| Value::str_constant((*l).to_string()))
                .collect(),
        ));
        let expected = crate::audit::cbor::encoded_len(&AuditValue::Sequence(
            lines
                .iter()
                .map(|l| AuditField::Revealed {
                    class: AuditFieldClass::Body,
                    value: AuditValue::Scalar(AuditScalar::Utf8((*l).to_string())),
                    original_bytes: owned_len(l),
                })
                .collect(),
        ))
        .expect("encode できる");
        let read_lines: Result<Value, TsumugiError> = Ok(list);
        let measured = super::response_original_bytes("read_lines", &read_lines);
        assert_eq!(measured, expected);
        // 上限とちょうど等しければ Reveal、1 byte 少なければ複製しない。
        let policy = |limit: u64| RedactionPolicy {
            body_mode: RedactionMode::Reveal,
            reveal_body_fields: [AuditFieldKey {
                operation: "read_lines".to_string(),
                direction: AuditDirection::Response,
                field: "body".to_string(),
            }]
            .into_iter()
            .collect(),
            max_revealed_body_bytes: limit,
            ..RedactionPolicy::default()
        };
        let args = strs(&["p"]);
        let at = super::host_call_body_values("read_lines", &args, &read_lines, &policy(measured));
        let Some(AuditValue::Sequence(items)) = at.response else {
            panic!("上限と等しい本文は Reveal される");
        };
        assert_eq!(items.len(), 2);
        let below =
            super::host_call_body_values("read_lines", &args, &read_lines, &policy(measured - 1));
        assert!(below.response.is_none(), "1 byte 超えると複製を作らない");
    }

    /// triple[1]（CapabilityDecision）の resource.path field を取り出す。
    fn resource_path(triple: &[AuditEvent; 3]) -> &AuditField {
        match &triple[1] {
            AuditEvent::CapabilityDecision { resource, .. } => resource
                .fields
                .get("path")
                .expect("resource に path field がある"),
            other => panic!("triple[1] は CapabilityDecision のはず: {other:?}"),
        }
    }

    /// triple を (operation_id, call_id, decision, outcome, effect_status, error_code) へ畳む。
    #[allow(clippy::type_complexity)]
    fn parts(
        triple: &[AuditEvent; 3],
    ) -> (
        u64,
        Option<u64>,
        u64,
        CapabilityDecisionKind,
        HostCallOutcome,
        EffectStatus,
        Option<String>,
    ) {
        let (started_op, started_call) = match &triple[0] {
            AuditEvent::HostCallStarted {
                operation_id,
                call_id,
                ..
            } => (*operation_id, *call_id),
            other => panic!("期待 HostCallStarted, 実際 {other:?}"),
        };
        let (decision, dec_op, dec_call) = match &triple[1] {
            AuditEvent::CapabilityDecision {
                operation_id,
                call_id,
                decision,
                ..
            } => (*decision, *operation_id, *call_id),
            other => panic!("期待 CapabilityDecision, 実際 {other:?}"),
        };
        let (outcome, effect_status, error_code, fin_op, fin_call) = match &triple[2] {
            AuditEvent::HostCallFinished {
                outcome,
                effect_status,
                error_code,
                operation_id,
                call_id,
                ..
            } => (
                *outcome,
                *effect_status,
                error_code.clone(),
                *operation_id,
                *call_id,
            ),
            other => panic!("期待 HostCallFinished, 実際 {other:?}"),
        };
        // ID はすべて triple 内で同値（§7.2 の再利用）。
        assert_eq!(started_op, started_call);
        assert_eq!(dec_op, started_op);
        assert_eq!(dec_call, Some(started_op));
        assert_eq!(fin_op, started_op);
        assert_eq!(fin_call, started_op);
        (
            started_op,
            dec_call,
            started_call,
            decision,
            outcome,
            effect_status,
            error_code,
        )
    }

    #[test]
    fn read_success_is_allow_success_none() {
        let result = Ok(Value::str_constant("hello".to_string()));
        let triple = triple(0, "read_file", 0, &result, 5, Some("@default/a.txt"), &[]);
        let (_, _, _, decision, outcome, effect, code) = parts(&triple);
        assert_eq!(decision, CapabilityDecisionKind::Allow);
        assert_eq!(outcome, HostCallOutcome::Success);
        assert_eq!(effect, EffectStatus::None);
        assert_eq!(code, None);
        // Allow の Path は HmacSha256（§9.1 / R-AT-01）。
        assert!(matches!(
            resource_path(&triple),
            AuditField::HmacSha256 {
                class: AuditFieldClass::Path,
                ..
            }
        ));
    }

    #[test]
    fn write_success_is_allow_success_committed() {
        let result = Ok(Value::Bool(true));
        let triple = triple(
            3,
            "write_file",
            11,
            &result,
            0,
            Some("@default/out.txt"),
            &[],
        );
        let (op, call, _, decision, outcome, effect, code) = parts(&triple);
        assert_eq!(op, 3);
        assert_eq!(call, Some(3));
        assert_eq!(decision, CapabilityDecisionKind::Allow);
        assert_eq!(outcome, HostCallOutcome::Success);
        assert_eq!(effect, EffectStatus::Committed);
        assert_eq!(code, None);
    }

    #[test]
    fn denied_is_deny_denied_none_with_pair_and_triple() {
        // filesystem_denied（ErrorKind::Sandbox）。Deny/Denied/None の 3 event が揃う（§8 規則4）。
        let result: Result<Value, TsumugiError> = Err(TsumugiError::filesystem_denied(1));
        let triple = triple(0, "read_file", 0, &result, 0, None, &strs(&["0123456789"]));
        // 順序は Started → Decision → Finished。
        assert!(matches!(triple[0], AuditEvent::HostCallStarted { .. }));
        assert!(matches!(triple[1], AuditEvent::CapabilityDecision { .. }));
        assert!(matches!(triple[2], AuditEvent::HostCallFinished { .. }));
        let (_, _, _, decision, outcome, effect, code) = parts(&triple);
        assert_eq!(decision, CapabilityDecisionKind::Deny);
        assert_eq!(outcome, HostCallOutcome::Denied);
        assert_eq!(effect, EffectStatus::None);
        assert_eq!(code, Some(ErrorKind::Sandbox.as_str().to_string()));
        // Deny の Path は Omitted{class:Path}、original_bytes は requested path 長（§9.1 / R-AT-02）。
        assert!(matches!(
            resource_path(&triple),
            AuditField::Omitted {
                class: AuditFieldClass::Path,
                original_bytes: 15,
            }
        ));
        // 15 = [0,[4,"0123456789"]] の encode 長（SC-AT-11 の Deny の Path）。
        assert_eq!(owned_len("0123456789"), 15);
    }

    #[test]
    fn host_error_write_is_allow_hosterror_unknown() {
        let result: Result<Value, TsumugiError> = Err(TsumugiError::host_adapter_failed(
            1,
            "write_file",
            "filesystem",
        ));
        // Allow/HostError: route 成功後に adapter 失敗。label は確定済み。
        let triple = triple(
            1,
            "write_file",
            4,
            &result,
            0,
            Some("@default/out.txt"),
            &[],
        );
        let (_, _, _, decision, outcome, effect, code) = parts(&triple);
        assert_eq!(decision, CapabilityDecisionKind::Allow);
        assert_eq!(outcome, HostCallOutcome::HostError);
        assert_eq!(effect, EffectStatus::Unknown);
        assert_eq!(code, Some(ErrorKind::Host.as_str().to_string()));
        // Allow/HostError でも Path は HmacSha256（§9.1 / R-AT-01）。
        assert!(matches!(
            resource_path(&triple),
            AuditField::HmacSha256 {
                class: AuditFieldClass::Path,
                ..
            }
        ));
    }

    #[test]
    fn host_error_read_is_allow_hosterror_none() {
        let result: Result<Value, TsumugiError> = Err(TsumugiError::host_adapter_failed(
            1,
            "read_file",
            "filesystem",
        ));
        let triple = triple(2, "read_file", 0, &result, 0, Some("@default/a.txt"), &[]);
        let (_, _, _, decision, outcome, effect, _) = parts(&triple);
        assert_eq!(decision, CapabilityDecisionKind::Allow);
        assert_eq!(outcome, HostCallOutcome::HostError);
        assert_eq!(effect, EffectStatus::None);
        // Allow/HostError（read）でも Path は HmacSha256。
        assert!(matches!(
            resource_path(&triple),
            AuditField::HmacSha256 {
                class: AuditFieldClass::Path,
                ..
            }
        ));
    }

    // -------------------------------------------------------------------------
    // arguments（Public Sequence）と Identifier field の payload 構造検査（§9.1）。
    // 1 周目レビューで入れた arguments の Public Sequence 化・identifier_mode の payload 反映を
    // 固定する（指摘 B）。
    // -------------------------------------------------------------------------

    /// triple[0]（HostCallStarted）の request payload を取り出す。
    fn request_payload(triple: &[AuditEvent; 3]) -> &AuditPayload {
        match &triple[0] {
            AuditEvent::HostCallStarted { request, .. } => request,
            other => panic!("triple[0] は HostCallStarted のはず: {other:?}"),
        }
    }

    /// triple[1]（CapabilityDecision）の resource payload を取り出す。
    fn resource_payload(triple: &[AuditEvent; 3]) -> &AuditPayload {
        match &triple[1] {
            AuditEvent::CapabilityDecision { resource, .. } => resource,
            other => panic!("triple[1] は CapabilityDecision のはず: {other:?}"),
        }
    }

    /// payload field が `Revealed{class:Identifier}` で値が `Utf8(expected)` か検査する。
    fn assert_identifier_field(payload: &AuditPayload, key: &str, expected: &str) {
        match payload.fields.get(key) {
            Some(AuditField::Revealed {
                class: AuditFieldClass::Identifier,
                value: AuditValue::Scalar(crate::audit::AuditScalar::Utf8(text)),
                original_bytes,
            }) => {
                assert_eq!(text, expected, "{key} は Identifier として値を開示する");
                assert_eq!(
                    *original_bytes,
                    owned_len(expected),
                    "{key} の original_bytes は値の §9.2 encoding の長さ"
                );
            }
            other => panic!("{key} は Revealed{{class:Identifier}} のはず: {other:?}"),
        }
    }

    /// payload ツリー全体（Debug 表現）に `needle` が 1 文字も現れないことを確認する。
    /// Omitted/HmacSha256 は値を持たないので raw path・書き込み内容は payload に出ない（leak-free）。
    fn assert_payload_has_no_substring(payload: &AuditPayload, needle: &str) {
        let rendered = format!("{payload:?}");
        assert!(
            !rendered.contains(needle),
            "payload に raw 文字列 {needle:?} が現れてはいけない: {rendered}"
        );
    }

    /// `arguments` の外側 Sequence の redaction 前 subtree の encode 長。`Some` は `Revealed`、`None`
    /// （`AuditValue` へ写せない子）は `Omitted { class, 0 }`。owned の型で測る。
    fn owned_arguments_len(children: &[(AuditFieldClass, Option<&str>)]) -> u64 {
        let elements = children
            .iter()
            .map(|(class, text)| match text {
                Some(t) => AuditField::Revealed {
                    class: *class,
                    value: AuditValue::Scalar(AuditScalar::Utf8((*t).to_string())),
                    original_bytes: owned_len(t),
                },
                None => AuditField::Omitted {
                    class: *class,
                    original_bytes: 0,
                },
            })
            .collect();
        crate::audit::cbor::encoded_len(&AuditValue::Sequence(elements)).expect("encode できる")
    }

    /// 型エラーの引数（`AuditValue` へ写せない）は 0 の Omitted とみなして測る（SC-AT-15）。
    #[test]
    fn type_error_argument_is_measured_as_omitted_zero() {
        let result: Result<Value, TsumugiError> = Err(TsumugiError::filesystem_denied(1));
        let args = vec![Value::Bool(true), Value::str_constant("body".to_string())];
        let triple = triple(1, "write_file", 4, &result, 0, None, &args);
        let request = request_payload(&triple);
        match request.fields.get("arguments") {
            Some(AuditField::Revealed {
                value: AuditValue::Sequence(elements),
                original_bytes,
                ..
            }) => {
                assert!(matches!(
                    elements[0],
                    AuditField::Omitted {
                        class: AuditFieldClass::Path,
                        original_bytes: 0
                    }
                ));
                assert_eq!(
                    *original_bytes,
                    owned_arguments_len(&[
                        (AuditFieldClass::Path, None),
                        (AuditFieldClass::Body, Some("body")),
                    ])
                );
            }
            other => panic!("{other:?}"),
        }
        match resource_path(&triple) {
            AuditField::Omitted { original_bytes, .. } => assert_eq!(*original_bytes, 0),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn read_arguments_is_public_sequence_with_single_omitted_path() {
        // SC-AT-15: 外側の arguments の original_bytes は redaction 前 subtree の encode 長。
        // read 系は path 引数 1 つ＝要素 1 つ（Omitted{class:Path}）。raw path は arguments にも
        // payload 全体にも現れない。
        let raw_path = "@default/secret-read.txt";
        let result = Ok(Value::str_constant("hello".to_string()));
        let triple = triple(
            7,
            "read_file",
            0,
            &result,
            5,
            Some(raw_path),
            &strs(&[raw_path]),
        );
        let request = request_payload(&triple);

        // arguments 外側は Revealed{class:Public, Sequence}（開示は個数と並びだけ）。
        let (elements, outer_bytes) = match request.fields.get("arguments") {
            Some(AuditField::Revealed {
                class: AuditFieldClass::Public,
                value: AuditValue::Sequence(elements),
                original_bytes,
            }) => (elements, *original_bytes),
            other => panic!("arguments は Revealed{{Public, Sequence}} のはず: {other:?}"),
        };
        assert_eq!(elements.len(), 1, "read 系は path 引数 1 つ＝要素 1 つ");
        // 第 1 要素は path 引数＝Omitted{class:Path}、original_bytes は引数の §9.2 encoding の長さ。
        match &elements[0] {
            AuditField::Omitted {
                class: AuditFieldClass::Path,
                original_bytes,
            } => assert_eq!(*original_bytes, owned_len(raw_path)),
            other => panic!("read の arg[0] は Omitted{{class:Path}} のはず: {other:?}"),
        }
        // read 系の arguments 外側 original_bytes は、子を Revealed とした Sequence の encode 長。
        assert_eq!(
            outer_bytes,
            owned_arguments_len(&[(AuditFieldClass::Path, Some(raw_path))])
        );

        // Identifier field: request.function は Revealed{class:Identifier}。
        assert_identifier_field(request, "function", "read_file");
        // resource の capability / rule_id / action も Identifier（既定 Reveal）。
        let resource = resource_payload(&triple);
        assert_identifier_field(resource, "capability", "filesystem");
        assert_identifier_field(resource, "rule_id", "mount-granted");
        assert_identifier_field(resource, "action", "read_file");

        // leak-free: raw path は request/resource payload のどこにも現れない。
        assert_payload_has_no_substring(request, raw_path);
        assert_payload_has_no_substring(resource, raw_path);
    }

    #[test]
    fn write_arguments_is_public_sequence_with_path_and_body_omitted() {
        // write 系は path + 書き込み内容の 2 要素（Omitted{class:Path} + Omitted{class:Body}）。
        let raw_path = "@default/secret-write.txt";
        let raw_body = "TOPSECRETWRITECONTENT";
        let request_bytes = raw_body.len() as u64;
        let result = Ok(Value::Bool(true));
        let triple = triple(
            8,
            "write_file",
            request_bytes,
            &result,
            0,
            Some(raw_path),
            &strs(&[raw_path, raw_body]),
        );
        let request = request_payload(&triple);

        let (elements, outer_bytes) = match request.fields.get("arguments") {
            Some(AuditField::Revealed {
                class: AuditFieldClass::Public,
                value: AuditValue::Sequence(elements),
                original_bytes,
            }) => (elements, *original_bytes),
            other => panic!("arguments は Revealed{{Public, Sequence}} のはず: {other:?}"),
        };
        assert_eq!(elements.len(), 2, "write 系は path + body の 2 要素");
        // 第 1 要素: path 引数＝Omitted{class:Path}。
        match &elements[0] {
            AuditField::Omitted {
                class: AuditFieldClass::Path,
                original_bytes,
            } => assert_eq!(*original_bytes, owned_len(raw_path)),
            other => panic!("write の arg[0] は Omitted{{class:Path}} のはず: {other:?}"),
        }
        // 第 2 要素: 書き込み内容＝Omitted{class:Body}、original_bytes は内容の §9.2 encoding の長さ。
        match &elements[1] {
            AuditField::Omitted {
                class: AuditFieldClass::Body,
                original_bytes,
            } => assert_eq!(*original_bytes, owned_len(raw_body)),
            other => panic!("write の arg[1] は Omitted{{class:Body}} のはず: {other:?}"),
        }
        // write 系の arguments 外側 original_bytes は、path と body を Revealed とした Sequence の encode 長。
        assert_eq!(
            outer_bytes,
            owned_arguments_len(&[
                (AuditFieldClass::Path, Some(raw_path)),
                (AuditFieldClass::Body, Some(raw_body)),
            ])
        );

        // Identifier field も載る（action は builtin 名）。
        assert_identifier_field(request, "function", "write_file");
        let resource = resource_payload(&triple);
        assert_identifier_field(resource, "capability", "filesystem");
        assert_identifier_field(resource, "action", "write_file");

        // leak-free: raw path も書き込み内容も payload のどこにも現れない（Omitted は値を持たない）。
        assert_payload_has_no_substring(request, raw_path);
        assert_payload_has_no_substring(request, raw_body);
        assert_payload_has_no_substring(resource, raw_path);
        assert_payload_has_no_substring(resource, raw_body);
    }

    /// AFS-AT-04: `rename` の resource は `source_path` / `destination_path` の 2 field で、`arguments` の
    /// Path は 2 要素。`original_bytes` は Allow ではそれぞれの label、Deny ではそれぞれの requested path
    /// の §9.2 encoding の長さ（Q1 = A）。
    #[test]
    fn afs_at_04_rename_has_two_path_fields_with_per_field_original_bytes() {
        let args = strs(&["@a/from-long-name", "@b/to"]);
        let ok: Result<Value, TsumugiError> = Ok(Value::Bool(true));
        let policy = RedactionPolicy::default();
        let build = |result: &Result<Value, TsumugiError>, l: Option<&str>, d: Option<&str>| {
            host_call_triple_with_bodies(
                1,
                "rename",
                &args,
                result,
                0,
                0,
                &policy,
                l,
                d,
                HostCallBodies {
                    request: None,
                    response: None,
                    request_original_bytes: 0,
                    response_original_bytes: 0,
                },
            )
        };
        let allow = build(&ok, Some("@a/x"), Some("@b/yy"));
        let resource = resource_payload(&allow);
        assert!(!resource.fields.contains_key("path"));
        for (key, label) in [("source_path", "@a/x"), ("destination_path", "@b/yy")] {
            match &resource.fields[key] {
                AuditField::HmacSha256 { original_bytes, .. } => {
                    assert_eq!(*original_bytes, owned_len(label), "{key}");
                }
                other => panic!("{key}: {other:?}"),
            }
        }
        let (_, _, _, decision, outcome, effect, _) = parts(&allow);
        assert_eq!(decision, CapabilityDecisionKind::Allow);
        assert_eq!(outcome, HostCallOutcome::Success);
        assert_eq!(effect, EffectStatus::Committed);
        // Deny は両方 Omitted。original_bytes はそれぞれの requested path。
        let denied: Result<Value, TsumugiError> = Err(TsumugiError::filesystem_denied(1));
        let deny = build(&denied, None, None);
        let resource = resource_payload(&deny);
        for (key, raw) in [
            ("source_path", "@a/from-long-name"),
            ("destination_path", "@b/to"),
        ] {
            assert_eq!(
                resource.fields[key],
                AuditField::Omitted {
                    class: AuditFieldClass::Path,
                    original_bytes: owned_len(raw)
                },
                "{key}"
            );
        }
        match request_payload(&deny).fields.get("arguments") {
            Some(AuditField::Revealed {
                class,
                value: AuditValue::Sequence(elements),
                original_bytes,
            }) => {
                assert_eq!(*class, AuditFieldClass::Public);
                assert_eq!(elements.len(), 2);
                for (element, raw) in elements.iter().zip(["@a/from-long-name", "@b/to"]) {
                    assert_eq!(
                        *element,
                        AuditField::Omitted {
                            class: AuditFieldClass::Path,
                            original_bytes: owned_len(raw)
                        },
                        "{raw}"
                    );
                }
                assert_eq!(
                    *original_bytes,
                    owned_arguments_len(&[
                        (AuditFieldClass::Path, Some("@a/from-long-name")),
                        (AuditFieldClass::Path, Some("@b/to")),
                    ])
                );
            }
            other => panic!("{other:?}"),
        }
    }

    /// AFS-AT-04: `list_dir` と metadata 系の response body の `original_bytes` と Reveal の境界。
    /// 状態を変える builtin の戻り値は 0・Reveal なし。
    #[test]
    fn afs_at_04_response_body_for_list_dir_and_metadata_builtins() {
        let names = ["aa", "b"];
        let list = Value::List(Tracked::constant(
            names
                .iter()
                .map(|n| Value::str_constant((*n).to_string()))
                .collect(),
        ));
        let list_dir: Result<Value, TsumugiError> = Ok(list);
        let is_file: Result<Value, TsumugiError> = Ok(Value::Bool(false));
        let file_size: Result<Value, TsumugiError> = Ok(Value::Int(5));
        let expected_list = crate::audit::cbor::encoded_len(&AuditValue::Sequence(
            names
                .iter()
                .map(|n| AuditField::Revealed {
                    class: AuditFieldClass::Body,
                    value: AuditValue::Scalar(AuditScalar::Utf8((*n).to_string())),
                    original_bytes: owned_len(n),
                })
                .collect(),
        ))
        .expect("encode できる");
        let scalar_len = |v: AuditScalar| {
            crate::audit::cbor::encoded_len(&AuditValue::Scalar(v)).expect("encode できる")
        };
        assert_eq!(
            super::response_original_bytes("list_dir", &list_dir),
            expected_list
        );
        assert_eq!(
            super::response_original_bytes("is_file", &is_file),
            scalar_len(AuditScalar::Bool(false))
        );
        assert_eq!(
            super::response_original_bytes("file_size", &file_size),
            scalar_len(AuditScalar::Int(5))
        );
        for name in ["mkdir", "remove", "remove_dir", "remove_tree", "rename"] {
            let ok: Result<Value, TsumugiError> = Ok(Value::Bool(true));
            assert_eq!(super::response_original_bytes(name, &ok), 0, "{name}");
            let bodies = host_call_body_values(name, &strs(&["p"]), &ok, &permissive(name, 1000));
            assert!(bodies.response.is_none(), "{name}");
        }
        // 上限とちょうど等しければ Reveal、1 byte 少なければ複製しない。
        let policy = permissive;
        let args = strs(&["p"]);
        for (name, result, len) in [
            ("list_dir", &list_dir, expected_list),
            ("is_file", &is_file, scalar_len(AuditScalar::Bool(false))),
        ] {
            let at = host_call_body_values(name, &args, result, &policy(name, len));
            assert!(at.response.is_some(), "{name}: 上限と等しければ Reveal");
            let below = host_call_body_values(name, &args, result, &policy(name, len - 1));
            assert!(below.response.is_none(), "{name}: 1 byte 超えると Omitted");
            let default = host_call_body_values(name, &args, result, &RedactionPolicy::default());
            assert!(default.response.is_none(), "{name}: 既定 policy は Omitted");
        }
        // triple の response body は既定で Omitted（original_bytes は測った長さ）。
        let t = triple(
            0,
            "list_dir",
            0,
            &list_dir,
            3,
            Some("@d/x"),
            &strs(&["@d/x"]),
        );
        match &t[2] {
            AuditEvent::HostCallFinished { response, .. } => assert_eq!(
                response.fields["body"],
                AuditField::Omitted {
                    class: AuditFieldClass::Body,
                    original_bytes: expected_list
                }
            ),
            other => panic!("{other:?}"),
        }
    }

    /// `name` の response body だけを allow-list に入れた Reveal policy。
    fn permissive(name: &str, limit: u64) -> RedactionPolicy {
        use crate::audit::{AuditDirection, AuditFieldKey, RedactionMode};
        RedactionPolicy {
            body_mode: RedactionMode::Reveal,
            reveal_body_fields: [AuditFieldKey {
                operation: name.to_string(),
                direction: AuditDirection::Response,
                field: "body".to_string(),
            }]
            .into_iter()
            .collect(),
            max_revealed_body_bytes: limit,
            ..RedactionPolicy::default()
        }
    }
}

#[cfg(test)]
mod aud_036_tests {
    //! AUD-036: checked 変換 helper のユニットテスト。file_size の u64→i64 境界は
    //! `i64::MAX` 超のファイルを実際に作れないため、helper を直接検査する（§10.3）。
    use super::*;
    use crate::error::ErrorKind;

    #[test]
    fn file_size_accepts_i64_max() {
        let size = i64::MAX as u64;
        assert_eq!(checked_file_size_to_i64(size, 1).unwrap(), i64::MAX);
    }

    #[test]
    fn file_size_rejects_i64_max_plus_one() {
        let size = (i64::MAX as u64) + 1;
        let error = checked_file_size_to_i64(size, 5).expect_err("i64::MAX+1 は範囲外");
        assert_eq!(error.kind(), Some(ErrorKind::IntOverflow));
        assert_eq!(error.message(), "ファイルサイズを Int で表現できません");
        assert_eq!(error.line(), 5);
    }

    #[test]
    fn file_size_rejects_u64_max() {
        let error = checked_file_size_to_i64(u64::MAX, 1).expect_err("u64::MAX は範囲外");
        assert_eq!(error.kind(), Some(ErrorKind::IntOverflow));
    }

    #[test]
    fn file_size_accepts_zero() {
        assert_eq!(checked_file_size_to_i64(0, 1).unwrap(), 0);
    }

    #[test]
    fn checked_float_accepts_i64_min() {
        let v = checked_float_to_i64(i64::MIN as f64, RoundMode::TowardZero, "to_int", 1).unwrap();
        assert_eq!(v, i64::MIN);
    }

    #[test]
    fn checked_float_rejects_two_pow_63() {
        // i64::MAX as f64 は 2^63 へ丸められるため上端として受理しない。
        let error = checked_float_to_i64(i64::MAX as f64, RoundMode::TowardZero, "to_int", 1)
            .expect_err("2^63 は範囲外");
        assert_eq!(error.kind(), Some(ErrorKind::Conversion));
        assert_eq!(
            error.message(),
            "to_int で Int に変換できません: i64 範囲外"
        );
    }
}

#[cfg(test)]
mod ena_at_01_validator_tests {
    use super::*;

    fn kind(result: Result<(), TsumugiError>) -> Option<crate::error::ErrorKind> {
        result.err().and_then(|e| e.kind())
    }

    /// ENA-AT-01: `env` の 0 個・2 個と `now` の 1 個は `argument`、`env` の 1 個と `now` の 0 個は `Ok`。
    #[test]
    fn ena_at_01_validator_checks_env_now_arity() {
        for count in [0, 2] {
            assert_eq!(
                kind(validate_context_builtin_call("env", count, false, 1)),
                Some(crate::error::ErrorKind::Argument),
                "env {count} 個"
            );
        }
        assert_eq!(
            kind(validate_context_builtin_call("now", 1, false, 1)),
            Some(crate::error::ErrorKind::Argument)
        );
        assert!(validate_context_builtin_call("env", 1, false, 1).is_ok());
        assert!(validate_context_builtin_call("now", 0, false, 1).is_ok());
    }
}

/// fuel-bulk-chunk-yield の段階実行（BCY-AT-04 の unit 分）。
#[cfg(test)]
mod bulk_chunk_tests {
    use super::*;
    use crate::budget::{BudgetConfig, BudgetLedger};
    use crate::embedding::LanguageRevision;

    fn ledger(fuel: u64) -> BudgetLedger {
        BudgetLedger::with_config(BudgetConfig::for_legacy(fuel, 1_000_000))
    }

    fn list(items: Vec<Value>) -> Value {
        Value::List(Tracked::constant(items))
    }

    fn ints(n: usize) -> Value {
        list((0..n as i64).rev().map(Value::Int).collect())
    }

    fn nested(n: usize) -> Value {
        list((0..n as i64).map(|i| list(vec![Value::Int(i)])).collect())
    }

    /// `bulk_step` を 1 回ずつ回し、(結果, 台帳の commit 済み fuel, 段の数) を返す。
    fn stepped(
        name: &str,
        args: &[Value],
        revision: LanguageRevision,
        fuel: u64,
    ) -> (Result<Value, String>, u64, usize) {
        let mut budget = ledger(fuel);
        let mut steps = 0;
        let result = (|| {
            let mut state = bulk_start(name, args, revision, 1)?;
            loop {
                steps += 1;
                if let BulkStep::Done(value) = bulk_step(&mut state, &mut budget)? {
                    return Ok(value);
                }
            }
        })();
        (
            result.map_err(|e: TsumugiError| format!("{e:?}")),
            budget.committed_fuel(),
            steps,
        )
    }

    /// 同期経路の wrapper で 1 回実行し、(結果, 台帳の commit 済み fuel) を返す。
    fn wrapped(
        name: &str,
        args: &[Value],
        revision: LanguageRevision,
        fuel: u64,
    ) -> (Result<Value, String>, u64) {
        let mut budget = ledger(fuel);
        let result = match name {
            "join" => builtin_join_budgeted(args, &mut budget, 1),
            "contains" => builtin_contains_budgeted(args, &mut budget, 1),
            "sort" => builtin_sort_budgeted(args, &mut budget, revision, 1),
            _ => unreachable!(),
        };
        (
            result.map_err(|e| format!("{e:?}")),
            budget.committed_fuel(),
        )
    }

    /// 段階実行と wrapper が同じ値・同じ fuel になることを確かめ、段の数を返す。
    fn assert_same(name: &str, args: &[Value], revision: LanguageRevision, fuel: u64) -> usize {
        let (value, used, steps) = stepped(name, args, revision, fuel);
        let (expected, expected_used) = wrapped(name, args, revision, fuel);
        assert_eq!(value, expected, "{name}");
        assert_eq!(used, expected_used, "{name}");
        steps
    }

    #[test]
    fn bcy_at_04_join_chunks_match_wrapper() {
        let sep = Value::str_constant(", ".to_string());
        for (n, steps) in [(0, 1), (1, 1), (255, 1), (256, 1), (257, 2), (513, 3)] {
            assert_eq!(
                assert_same(
                    "join",
                    &[ints(n), sep.clone()],
                    LanguageRevision::CURRENT,
                    1_000_000
                ),
                steps,
                "n = {n}"
            );
        }
        assert_eq!(
            assert_same(
                "join",
                &[nested(600), sep.clone()],
                LanguageRevision::CURRENT,
                1_000_000
            ),
            3
        );
        // 16 KiB の境目: 1 要素 8 KiB なら 2 要素（16 KiB + 区切り）で chunk を区切る。要素の途中では区切らない。
        let big = Value::str_constant("x".repeat(BULK_CHUNK_BYTES / 2));
        let five = list(vec![big.clone(); 5]);
        assert_eq!(
            assert_same(
                "join",
                &[five, sep.clone()],
                LanguageRevision::CURRENT,
                1_000_000
            ),
            3
        );
        let just_under = Value::str_constant("y".repeat(BULK_CHUNK_BYTES - 1));
        let two = list(vec![just_under; 2]);
        let empty = Value::str_constant(String::new());
        assert_eq!(
            assert_same("join", &[two, empty], LanguageRevision::CURRENT, 1_000_000),
            1,
            "16 KiB に届かない chunk は区切らない"
        );
        // エラー経路: 型違い・chunk の途中の fuel 切れ。
        assert_same(
            "join",
            &[ints(3), Value::Int(1)],
            LanguageRevision::CURRENT,
            10,
        );
        assert_same(
            "join",
            &[Value::Int(3), sep.clone()],
            LanguageRevision::CURRENT,
            10,
        );
        assert_same("join", &[nested(600), sep], LanguageRevision::CURRENT, 400);
    }

    #[test]
    fn bcy_at_04_contains_chunks_match_wrapper() {
        let needle = list(vec![Value::Int(599)]);
        assert_eq!(
            assert_same(
                "contains",
                &[nested(600), needle.clone()],
                LanguageRevision::CURRENT,
                1_000_000
            ),
            3
        );
        let early = list(vec![Value::Int(10)]);
        assert_eq!(
            assert_same(
                "contains",
                &[nested(600), early],
                LanguageRevision::CURRENT,
                1_000_000
            ),
            1
        );
        let missing = list(vec![Value::Int(-1)]);
        assert_same(
            "contains",
            &[nested(512), missing.clone()],
            LanguageRevision::CURRENT,
            1_000_000,
        );
        assert_same(
            "contains",
            &[nested(600), missing],
            LanguageRevision::CURRENT,
            300,
        );
        let text = Value::str_constant("abc".to_string());
        let b = Value::str_constant("b".to_string());
        assert_eq!(
            assert_same("contains", &[text, b], LanguageRevision::CURRENT, 10),
            1
        );
        assert_same(
            "contains",
            &[Value::Int(1), needle],
            LanguageRevision::CURRENT,
            10,
        );
    }

    #[test]
    fn bcy_at_04_sort_chunks_match_wrapper() {
        // 0.21: 走査課金の chunk（256 要素ごと）のあとに比較の段が 1 つ。
        for (n, steps) in [(0, 2), (256, 2), (257, 3), (600, 4)] {
            assert_eq!(
                assert_same("sort", &[ints(n)], LanguageRevision::CURRENT, 1_000_000),
                steps,
                "n = {n}"
            );
        }
        assert_same("sort", &[nested(600)], LanguageRevision::CURRENT, 1_000_000);
        // 0.20: 描画キーの chunk の最後の段で並べる。
        for (n, steps) in [(0, 1), (256, 1), (257, 2), (600, 3)] {
            assert_eq!(
                assert_same("sort", &[ints(n)], LanguageRevision::V0_20, 1_000_000),
                steps,
                "n = {n}"
            );
        }
        assert_same("sort", &[nested(600)], LanguageRevision::V0_20, 1_000_000);
        // エラー経路: 走査の途中・比較の段・描画キーの途中の fuel 切れと型違い。
        assert_same("sort", &[ints(600)], LanguageRevision::CURRENT, 300);
        assert_same("sort", &[ints(600)], LanguageRevision::CURRENT, 700);
        assert_same("sort", &[nested(600)], LanguageRevision::V0_20, 300);
        assert_same("sort", &[Value::Int(1)], LanguageRevision::CURRENT, 10);
    }
}

/// AHB-AT-04 の単体（audit-host-boundary-scope）: `print` / `input` / `now` の triple の body は既定 policy で
/// `Omitted { class: Body }` になり、値は strict CBOR で encode した byte 列に現れない。allow-list と上限を
/// 満たすときだけ `Revealed` になり、上限を `original_bytes` より 1 小さくすると `Omitted` に戻る。
#[cfg(test)]
mod ahb_at_04_context_triple_tests {
    use super::*;
    use crate::audit::cbor::encode_to_vec;
    use crate::audit::{
        AuditDirection, AuditEvent, AuditField, AuditFieldClass, AuditFieldKey, RedactionMode,
        RedactionPolicy,
    };

    const NEEDLE: &str = "needle-0123456789abcdef";

    fn reveal(operation: &str, direction: AuditDirection, limit: u64) -> RedactionPolicy {
        RedactionPolicy {
            body_mode: RedactionMode::Reveal,
            reveal_body_fields: [AuditFieldKey {
                operation: operation.to_string(),
                direction,
                field: "body".to_string(),
            }]
            .into_iter()
            .collect(),
            max_revealed_body_bytes: limit,
            ..RedactionPolicy::default()
        }
    }

    fn call(name: &'static str, print_payload: Option<&'static str>) -> ContextHostCall<'static> {
        ContextHostCall {
            name,
            granted: true,
            print_payload,
            exit_code: None,
            request_bytes: 0,
        }
    }

    fn encoded(triple: &[AuditEvent; 3]) -> Vec<u8> {
        triple
            .iter()
            .flat_map(|event| encode_to_vec(event).expect("strict CBOR で encode できる"))
            .collect()
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack.windows(needle.len()).any(|w| w == needle)
    }

    fn request_body(triple: &[AuditEvent; 3]) -> &AuditField {
        match &triple[0] {
            AuditEvent::HostCallStarted { request, .. } => &request.fields["body"],
            other => panic!("{other:?}"),
        }
    }

    fn response_body(triple: &[AuditEvent; 3]) -> &AuditField {
        match &triple[2] {
            AuditEvent::HostCallFinished { response, .. } => &response.fields["body"],
            other => panic!("{other:?}"),
        }
    }

    fn omitted_bytes(field: &AuditField) -> u64 {
        match field {
            AuditField::Omitted {
                class: AuditFieldClass::Body,
                original_bytes,
            } => *original_bytes,
            other => panic!("Omitted {{ class: Body }} のはず: {other:?}"),
        }
    }

    #[test]
    fn print_request_body_reveal_boundary() {
        let call = call("print", Some(NEEDLE));
        let ok = Ok(Value::Null);
        let triple = context_host_call_triple(0, &call, &ok, &RedactionPolicy::default());
        let original = omitted_bytes(request_body(&triple));
        assert_eq!(original, crate::audit::cbor::utf8_len(NEEDLE));
        assert!(!contains(&encoded(&triple), NEEDLE.as_bytes()));
        let policy = reveal("print", AuditDirection::Request, original);
        let triple = context_host_call_triple(0, &call, &ok, &policy);
        assert!(matches!(request_body(&triple), AuditField::Revealed { .. }));
        assert!(contains(&encoded(&triple), NEEDLE.as_bytes()));
        let policy = reveal("print", AuditDirection::Request, original - 1);
        let triple = context_host_call_triple(0, &call, &ok, &policy);
        assert_eq!(omitted_bytes(request_body(&triple)), original);
        assert!(!contains(&encoded(&triple), NEEDLE.as_bytes()));
    }

    #[test]
    fn input_and_now_response_body_default_omitted() {
        let input = call("input", None);
        let line = Ok(Value::str_constant(NEEDLE.to_string()));
        let triple = context_host_call_triple(0, &input, &line, &RedactionPolicy::default());
        let original = omitted_bytes(response_body(&triple));
        assert_eq!(original, crate::audit::cbor::utf8_len(NEEDLE));
        assert_eq!(omitted_bytes(request_body(&triple)), 0);
        assert!(!contains(&encoded(&triple), NEEDLE.as_bytes()));
        let policy = reveal("input", AuditDirection::Response, original);
        let triple = context_host_call_triple(0, &input, &line, &policy);
        assert!(contains(&encoded(&triple), NEEDLE.as_bytes()));

        let now = call("now", None);
        let value = Ok(Value::Int(1_700_000_000));
        let triple = context_host_call_triple(0, &now, &value, &RedactionPolicy::default());
        let original = omitted_bytes(response_body(&triple));
        let policy = reveal("now", AuditDirection::Response, original);
        let triple = context_host_call_triple(0, &now, &value, &policy);
        assert!(matches!(
            response_body(&triple),
            AuditField::Revealed { .. }
        ));
        let policy = reveal("now", AuditDirection::Response, original - 1);
        let triple = context_host_call_triple(0, &now, &value, &policy);
        assert_eq!(omitted_bytes(response_body(&triple)), original);
    }
}

#[cfg(test)]
mod ahf_registered_triple_tests {
    //! audit-host-function-scope の共有の組み立て関数の単体テスト（AHF-AT-02・AHF-AT-03 の一部）。
    use super::*;
    use crate::audit::{
        AuditEvent, AuditField, AuditFieldClass, CapabilityDecisionKind, EffectStatus,
        HostCallOutcome, NORMAL_EVENT_MAX_BYTES, RedactionPolicy, queue_envelope_overhead_bytes,
        queued_event_bytes,
    };
    use crate::host_function::{AuditValuePolicy, HostFunctionDescriptor};

    fn omitted() -> AuditField {
        AuditField::Omitted {
            class: AuditFieldClass::Body,
            original_bytes: 0,
        }
    }

    fn descriptor(arity: u16, audit: AuditValuePolicy) -> HostFunctionDescriptor {
        HostFunctionDescriptor {
            id: crate::capability::HostFunctionId::new(std::num::NonZeroU128::MIN),
            name: "n".repeat(64),
            arity: crate::host_function::Arity::Exact(arity),
            cost: crate::host_function::HostCost::default(),
            argument_audit: vec![audit; usize::from(arity)],
            result_audit: audit,
            may_block: false,
        }
    }

    /// 型名が最長（`"function"`）の値。
    fn function_value() -> Value {
        Value::Fn {
            id: crate::value::FunctionId(1),
            def: std::rc::Rc::new(crate::value::FnDef {
                name: "f".to_string(),
                params: vec![],
                body: std::rc::Rc::from(vec![]),
            }),
            captured: std::rc::Rc::new(std::collections::HashMap::new()),
            header: Value::fn_header_untracked(),
            retain_tokens: Vec::new(),
        }
    }

    /// `arguments` と `Success` の `body` は渡した field のまま、それ以外の値の field は `Omitted { Body, 0 }`。
    /// resource・rule・error_code の値（Q4=A）。
    #[test]
    fn ahf_at_03_triple_payload_is_fixed_shape() {
        let policy = RedactionPolicy::default();
        let arguments = registered_revealed(crate::audit::AuditValue::Sequence(vec![omitted()]));
        let body = registered_value_field(AuditValuePolicy::LengthOnly, &Value::Null, Some(1));
        for granted in [true, false] {
            let call = RegisteredHostCall {
                name: "lookup",
                granted,
                request_bytes: 6,
                arguments: arguments.clone(),
            };
            let end = if granted {
                RegisteredHostCallEnd::Success(body.clone())
            } else {
                RegisteredHostCallEnd::Denied
            };
            let triple = registered_host_call_triple(5, call, &end, 9, &policy);
            let AuditEvent::HostCallStarted {
                operation_id,
                call_id,
                request,
                request_bytes,
                ..
            } = &triple[0]
            else {
                panic!("Started");
            };
            assert_eq!((*operation_id, *call_id, *request_bytes), (5, 5, 6));
            assert_eq!(request.fields.len(), 3);
            assert_eq!(request.fields.get("arguments"), Some(&arguments));
            assert_eq!(request.fields.get("body"), Some(&omitted()));
            let AuditEvent::CapabilityDecision {
                capability,
                action,
                decision,
                rule_id,
                call_id,
                resource,
                ..
            } = &triple[1]
            else {
                panic!("Decision");
            };
            assert_eq!(capability, "host_function");
            assert_eq!(action, "lookup");
            assert_eq!(*call_id, Some(5));
            assert_eq!(resource.fields.len(), 3);
            let (expected_decision, expected_rule) = if granted {
                (CapabilityDecisionKind::Allow, "capability-granted")
            } else {
                (CapabilityDecisionKind::Deny, "deny-by-default")
            };
            assert_eq!(*decision, expected_decision);
            assert_eq!(rule_id, expected_rule);
            let AuditEvent::HostCallFinished {
                outcome,
                effect_status,
                error_code,
                response,
                response_bytes,
                ..
            } = &triple[2]
            else {
                panic!("Finished");
            };
            assert_eq!(response.fields.len(), 1);
            let expected_body = if granted { &body } else { &omitted() };
            assert_eq!(response.fields.get("body"), Some(expected_body));
            assert_eq!(*response_bytes, 9);
            if granted {
                assert_eq!(*outcome, HostCallOutcome::Success);
                assert_eq!(*effect_status, EffectStatus::Committed);
                assert_eq!(*error_code, None);
            } else {
                assert_eq!(*outcome, HostCallOutcome::Denied);
                assert_eq!(*effect_status, EffectStatus::None);
                assert_eq!(error_code.as_deref(), Some("capability"));
            }
        }
        for (end, outcome, code) in [
            (
                RegisteredHostCallEnd::HostError(Some("host".to_string())),
                HostCallOutcome::HostError,
                Some("host"),
            ),
            (
                RegisteredHostCallEnd::Detached,
                HostCallOutcome::Detached,
                None,
            ),
        ] {
            let AuditEvent::HostCallFinished {
                outcome: got,
                effect_status,
                error_code,
                response,
                ..
            } = registered_host_call_finished(1, &end, 0)
            else {
                panic!("Finished");
            };
            assert_eq!(got, outcome);
            assert_eq!(effect_status, EffectStatus::Unknown);
            assert_eq!(error_code.as_deref(), code);
            assert_eq!(response.fields.get("body"), Some(&omitted()));
        }
    }

    /// 上限個の `LengthOnly` 要素（最長の型名・最大の length）、64 byte の登録名、最大の整数でも、3 event は
    /// §7.2 の通常 event の 60 KiB に収まり、縮退（`function` の `Omitted`）に頼らない（AHM-AT-03）。
    #[test]
    fn ahf_at_02_registered_events_fit_normal_event_max_bytes() {
        let descriptor = descriptor(256, AuditValuePolicy::LengthOnly);
        let max = i64::MAX as u64;
        let arguments = vec![function_value(); MAX_AUDITED_HOST_ARGUMENTS];
        let units = vec![max; MAX_AUDITED_HOST_ARGUMENTS];
        let mut left = MAX_AUDITED_HOST_VALUE_ELEMENTS_PER_EXECUTION;
        let values = registered_host_values(&descriptor, &arguments, &units, &mut left);
        let element = registered_value_field(values.result_audit, &function_value(), Some(max));
        let element_bytes = crate::audit::cbor::measure(&element);
        assert!(element_bytes <= 84, "要素 1 つ {element_bytes} byte");
        // 要素の列の包み（1 呼び出し 20 byte 以下）と合わせた execution ごとの最悪値（Q30=A）。
        let wrapped = crate::audit::cbor::measure(&values.arguments);
        assert!(wrapped <= 256 * element_bytes + 20, "{wrapped}");
        assert!(4096 * (element_bytes + 20) <= 420 * 1024);
        let overhead =
            queue_envelope_overhead_bytes(crate::embedding::LanguageRevision::CURRENT.as_str());
        let policy = RedactionPolicy::default();
        for end in [
            RegisteredHostCallEnd::Denied,
            RegisteredHostCallEnd::Success(element),
            RegisteredHostCallEnd::HostError(Some(
                crate::error::ErrorKind::InternalControl
                    .as_str()
                    .to_string(),
            )),
            RegisteredHostCallEnd::Detached,
        ] {
            let call = RegisteredHostCall {
                name: &descriptor.name,
                granted: false,
                request_bytes: u64::MAX,
                arguments: values.arguments.clone(),
            };
            for event in registered_host_call_triple(u64::MAX, call, &end, u64::MAX, &policy) {
                let total = overhead + queued_event_bytes(&event);
                assert!(total <= NORMAL_EVENT_MAX_BYTES, "{total} byte");
                let mut shrunk = event.clone();
                crate::audit::shrink_event_to_fit(&mut shrunk, overhead);
                assert_eq!(shrunk, event, "縮退しない");
            }
        }
    }

    /// AHM-AT-03（Q29=A）: `i64::MAX` ちょうどは `{type, length}`、1 多ければ `TypeOnly` と同じ形。引数と結果の両方。
    #[test]
    fn ahm_at_03_length_that_does_not_fit_i64_becomes_type_only() {
        let value = Value::Int(1);
        let max = i64::MAX as u64;
        let type_only = registered_value_field(AuditValuePolicy::TypeOnly, &value, Some(1));
        let fits = registered_value_field(AuditValuePolicy::LengthOnly, &value, Some(max));
        assert_ne!(fits, type_only);
        let AuditField::Revealed {
            value: crate::audit::AuditValue::Object(fields),
            ..
        } = &fits
        else {
            panic!("{fits:?}");
        };
        assert_eq!(
            fields.get("length"),
            Some(&registered_revealed(crate::audit::AuditValue::Scalar(
                crate::audit::AuditScalar::Int(i64::MAX)
            )))
        );
        let over = registered_value_field(AuditValuePolicy::LengthOnly, &value, Some(max + 1));
        assert_eq!(over, type_only);

        let descriptor = descriptor(2, AuditValuePolicy::LengthOnly);
        let mut left = MAX_AUDITED_HOST_VALUE_ELEMENTS_PER_EXECUTION;
        let arguments = [value.clone(), value];
        let values = registered_host_values(&descriptor, &arguments, &[max, max + 1], &mut left);
        assert_eq!(
            values.arguments,
            registered_revealed(crate::audit::AuditValue::Sequence(vec![fits, type_only]))
        );
    }

    /// AHM-AT-03（Q25=A・Q30=A）: 1 呼び出しの上限と execution の残りの境界。固定の形の呼び出しは残りを減らさない。
    #[test]
    fn ahm_at_03_limits_at_the_boundary() {
        let descriptor = descriptor(300, AuditValuePolicy::LengthOnly);
        let fixed = RegisteredHostValues {
            arguments: omitted(),
            result_audit: AuditValuePolicy::Omit,
        };
        let judge = |count: usize, mut left: usize| {
            let arguments = vec![Value::Null; count];
            let values =
                registered_host_values(&descriptor, &arguments, &vec![1; count], &mut left);
            (values, left)
        };
        // (引数の数, 残り) → 残り。`None` は固定の形。
        for (count, left, expected) in [
            (256, 4096, Some(3839)),
            (257, 4096, None),
            (3, 4, Some(0)),
            (3, 3, None),
            (0, 1, Some(0)),
            (0, 0, None),
        ] {
            let (values, after) = judge(count, left);
            match expected {
                Some(expected) => {
                    assert_eq!(after, expected, "{count} / {left}");
                    assert_eq!(values.result_audit, AuditValuePolicy::LengthOnly);
                    let AuditField::Revealed {
                        value: crate::audit::AuditValue::Sequence(items),
                        ..
                    } = &values.arguments
                    else {
                        panic!("{:?}", values.arguments);
                    };
                    assert_eq!(items.len(), count);
                }
                None => {
                    assert_eq!(after, left, "残りは減らない: {count} / {left}");
                    assert_eq!(values, fixed);
                }
            }
        }
    }
}

#[cfg(test)]
mod checked_conversion_tests {
    use super::*;

    // CUC-AT-01
    #[test]
    fn slice_clamp_matches_charged_count() {
        let max = i64::from(u32::MAX);
        let cases = [
            (i64::MIN, 0),
            (-1, 0),
            (0, 0),
            (1, 1),
            (3, 3),
            (4, 3),
            (max, 3),
            (max + 1, 3),
            (i64::MAX, 3),
        ];
        let list = Value::List(Tracked::constant(vec![Value::Int(1); 3]));
        for (start, s) in cases {
            assert_eq!(clamp_position(start, 3), s);
            for (end, e) in cases {
                let args = [list.clone(), Value::Int(start), Value::Int(end)];
                let Value::List(result) = builtin_slice(&args, 1).unwrap() else {
                    panic!("List を期待")
                };
                assert_eq!(result.len(), e.saturating_sub(s));
                assert_eq!(
                    result_element_count("slice", &args, 3),
                    Some(result.len() as u64)
                );
            }
        }
    }

    // CUC-AT-02
    #[test]
    fn range_checks_limit_before_32_bit_capacity() {
        let cap = i64::from(i32::MAX) / size_of::<Value>() as i64;
        let count = |start, end, limit| range_count(start, end, limit, cap as u64);
        assert_eq!(count(0, cap, cap as u64), Ok(cap as u64));
        for n in [cap + 1, 1 << 32, i64::MAX] {
            assert_eq!(
                count(0, n, u64::MAX),
                Err(RangeError::CollectionLimit {
                    requested: u64::MAX
                })
            );
            assert_eq!(
                count(0, n, 1),
                Err(RangeError::CollectionLimit {
                    requested: n as u64
                })
            );
        }
        assert_eq!(count(i64::MIN, 0, 0), Err(RangeError::IntOverflow));
        assert_eq!(count(3, 3, 0), Ok(0));
        assert_eq!(count(i64::MAX, i64::MIN, 0), Ok(0));
    }

    // CUC-AT-03
    #[test]
    fn index_checks_before_conversion() {
        for (i, expected) in [(-3, 0), (-1, 2), (0, 0), (2, 2)] {
            assert_eq!(resolve_index(i, 3), Some(expected));
            assert_eq!(resolve_index(i, 0), None);
        }
        for len in [0, 3] {
            for i in [-4, 3, 1 << 32, -(1i64 << 32) - 1, i64::MIN, i64::MAX] {
                assert_eq!(resolve_index(i, len), None);
            }
        }
    }

    // CUC-AT-05
    #[test]
    fn conversion_lints_and_shared_count_helpers() {
        fn checked_body<'a>(source: &'a str, name: &str) -> &'a str {
            let (prefix, body) = source.split_once(&format!("fn {name}(")).unwrap();
            assert_eq!(
                prefix
                    .rsplit_once('\n')
                    .unwrap()
                    .0
                    .lines()
                    .next_back()
                    .unwrap()
                    .trim(),
                "#[deny(clippy::cast_possible_truncation, clippy::cast_sign_loss)]",
                "{name}"
            );
            body.split_once("\n}").unwrap().0
        }
        let core = include_str!("builtin_core.rs");
        for name in [
            "assign_index",
            "check_collection_size",
            "clamp_position",
            "resolve_index",
            "range_count",
        ] {
            checked_body(core, name);
        }
        checked_body(include_str!("budget.rs"), "control_stop_to_error");
        checked_body(include_str!("eval.rs"), "eval_index");
        checked_body(include_str!("vm.rs"), "eval_index");
        let count = checked_body(core, "result_element_count");
        for (name, helper) in [("slice", "clamp_position("), ("range", "range_count(")] {
            let builtin = checked_body(core, &format!("builtin_{name}"));
            let arm = count
                .split_once(&format!("(\"{name}\","))
                .unwrap()
                .1
                .split("\n        (\"")
                .next()
                .unwrap();
            assert!(arm.contains(helper) && builtin.contains(helper));
        }
        for cast in ["as usize", "usize::try_from", "try_into"] {
            assert!(!count.contains(cast));
        }
    }
}
