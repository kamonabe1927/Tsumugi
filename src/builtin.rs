//! 組み込み関数の実装
//!
//! eval.rs から分離した組み込み関数群。
//! コンテキスト依存のビルトイン（push/pop/map/filter/each/print/input/exit/args）のみ残し、
//! 残りは builtin_core モジュールに委譲する。

use crate::ast::Expr;
use crate::budget::ExecutionPhase;
use crate::error::TsumugiError;
use crate::value::Value;

use super::Evaluator;

impl Evaluator {
    /// callback 呼び出しの前処理: `charge`（callback 種別）→ 深度検査 → callable 検査 → arity 検査
    /// （同期経路の `call_fn_value` と式 frame の段階評価で共有する、tree-expr-continuation-e4）。
    /// callback は常に `arg_count` 個の引数で呼ぶため、arity 不一致は callback 専用 message で報告する。
    pub(super) fn callback_precheck(
        &mut self,
        builtin: &str,
        func: &Value,
        arg_count: usize,
        line: usize,
    ) -> Result<(), TsumugiError> {
        // 要素の走査 1（§4.1、fuel-bulk-charge-a）は callback の invocation の前、要素を渡す直前に払う。
        // 式 frame の段階実行は yield を跨ぐが、この前処理は要素ごとに 1 回だけ通る（resume で再課金しない）。
        self.charge(crate::budget::ChargeKind::Element, line)?;
        // 再帰制限チェック（通常の関数呼び出しと同じガードを適用）
        self.charge(crate::budget::ChargeKind::Invocation, line)?;
        if self.call_stack.len() >= super::MAX_USER_CALL_DEPTH {
            return Err(TsumugiError::call_depth_limit(
                line,
                super::MAX_USER_CALL_DEPTH,
            ));
        }
        match func {
            Value::Fn { def, .. } if def.params.len() != arg_count => Err(
                TsumugiError::callback_arity(line, builtin, def.params.len()),
            ),
            Value::Fn { .. } => Ok(()),
            _ => Err(TsumugiError::callback_not_callable(line, builtin, func)),
        }
    }

    /// callback の戻り値 `value` を部分結果へ入れる（`map` は戻り値、`filter` は truthy なら要素 `item`、
    /// `each` は捨てる）。同期経路と式 frame で共有する（tree-expr-continuation-e4）。
    pub(super) fn collect_callback_value(
        &mut self,
        builtin: &str,
        result: &mut Vec<Value>,
        item: Option<Value>,
        value: Value,
        line: usize,
    ) -> Result<(), TsumugiError> {
        match builtin {
            "map" => {
                self.check_collection(result.len().saturating_add(1), line)?;
                result.push(value);
            }
            "filter" if value.is_truthy() => {
                self.check_collection(result.len().saturating_add(1), line)?;
                result.push(item.expect("filter keeps the element"));
            }
            _ => {}
        }
        Ok(())
    }

    /// 全要素の後の結果の組み立て（`map` は深度検査 → List、`filter` は List、`each` は `Null`）。
    /// 同期経路と式 frame で共有する（tree-expr-continuation-e4）。
    pub(super) fn finish_callback_collection(
        &mut self,
        builtin: &str,
        result: Vec<Value>,
        line: usize,
    ) -> Result<Value, TsumugiError> {
        match builtin {
            "map" => {
                Value::check_elements_depth(result.iter(), line)?;
            }
            "filter" => {}
            _ => return Ok(Value::Null),
        }
        Value::new_list(result, &mut self.budget, ExecutionPhase::Run)
            .map_err(|stop| self.control_stop_to_error(stop, line))
    }

    /// Value::Fn を呼び出すヘルパー（map/filter/each 用）
    fn call_fn_value(
        &mut self,
        builtin: &str,
        func: &Value,
        arg_values: Vec<Value>,
        line: usize,
    ) -> Result<Value, TsumugiError> {
        self.callback_precheck(builtin, func, arg_values.len(), line)?;
        match func {
            Value::Fn { def, captured, .. } => {
                // Rcを複製して以降の借用から切り離す（値の複製は起きない）
                let def = std::rc::Rc::clone(def);
                let captured = std::rc::Rc::clone(captured);
                let name = def.name.as_str();
                let params = &def.params;

                let saved_scopes = self.env.push_call_frame();
                for (k, cell) in captured.iter() {
                    // journal entry の課金超過でも call frame を解放してから返す（REV-015 PR-d）。
                    if let Err(e) = self.env.set_shared(k, cell.clone()) {
                        self.env.pop_call_frame(saved_scopes);
                        return Err(self.control_stop_to_error(e, line));
                    }
                }
                // 通常callと同じく、名前付き関数を宣言名へself-bindする。
                // cell 課金の超過でも call frame を解放してから返す（REV-015 PR-c）。
                if name != "<lambda>"
                    && let Err(e) = self.env.set(name, func.clone())
                {
                    self.env.pop_call_frame(saved_scopes);
                    return Err(self.control_stop_to_error(e, line));
                }
                // parameterはself-bindingと同名ならshadowする。
                for (param, val) in params.iter().zip(arg_values) {
                    if let Err(e) = self.env.set(param, val) {
                        self.env.pop_call_frame(saved_scopes);
                        return Err(self.control_stop_to_error(e, line));
                    }
                }

                use crate::error::TraceFrame;
                self.call_stack.push(TraceFrame {
                    name: name.to_string(),
                    line,
                });

                // callback 本体も通常の関数呼び出しと同じく明示 Call frame として driver で
                // 実行する（REV-015 Slice 3 PR-c）。スコープ退避（`saved_scopes`）と call trace
                // の巻き戻しは全終了経路で Call frame の pop_frame が行い、エラー時のトレース
                // 付加は driver の attach_trace が担うため、ここでは終了後に env /
                // trace を触らない。ループ外 break/continue はその文の行番号でエラー化する。
                match self.drive_call_body(def, saved_scopes) {
                    Ok(super::EvalResult::Return(v)) => Ok(v),
                    Ok(super::EvalResult::Val) => Ok(Value::Null),
                    Ok(super::EvalResult::Break(err_line)) => {
                        Err(TsumugiError::break_outside_loop(err_line))
                    }
                    Ok(super::EvalResult::Continue(err_line)) => {
                        Err(TsumugiError::continue_outside_loop(err_line))
                    }
                    Err(e) => Err(e),
                }
            }
            _ => Err(TsumugiError::callback_not_callable(line, builtin, func)),
        }
    }

    /// 組み込み関数を評価する。
    /// 該当する組み込み関数があれば Ok(Some(value))、なければ Ok(None)、エラーなら Err を返す。
    pub(crate) fn eval_builtin(
        &mut self,
        name: &str,
        args: &[Expr],
        line: usize,
    ) -> Result<Option<Value>, TsumugiError> {
        // invocation（§4.1、F-2c Q3 = A 規則 4）: core builtin も引数の評価より前に 5 を払う。
        // builtin 名でなければ（`Ok(None)` を返す名前）課金しない。
        if name != "print" && !crate::builtin_registry::is_public_builtin(name) {
            return Ok(None);
        }
        self.charge(crate::budget::ChargeKind::Invocation, line)?;
        crate::builtin_core::validate_context_builtin_call(
            name,
            args.len(),
            matches!(args.first(), Some(Expr::Ident(_))),
            line,
        )?;

        match name {
            // --- コンテキスト依存（ツリーウォーク固有の実装が必要） ---
            "print" | "input" | "args" | "exit" | "env" | "now" => {
                self.builtin_io(name, args, line)
            }

            // push/pop はツリーウォークでは変数を直接変更するため固有実装
            "push" | "pop" => self.builtin_collection(name, args, line),

            // map/filter/each はクロージャ呼び出しが必要
            "map" | "filter" | "each" => self.builtin_collection(name, args, line),

            // --- 共通モジュールに委譲可能なビルトイン ---
            // 引数を評価してから builtin_core::dispatch に委譲
            // len(識別子) はコレクションを複製せず長さだけ読む（AUD-041）
            "len"
                if args.len() == 1
                    && matches!(args.first(), Some(Expr::Ident(name)) if self.env.get_cell(name).is_some()) =>
            {
                let Some(Expr::Ident(name)) = args.first() else {
                    return Ok(None);
                };
                let Some(cell) = self.env.get_cell(name) else {
                    return Ok(None);
                };
                // 引数の識別子は読み取らないが expression 1 は払う（VM の `LenLocal` と同じ）。
                self.charge(crate::budget::ChargeKind::Expression, line)?;
                let collection = cell.borrow();
                // Str は文字数の数え上げの前に走査の fuel を払う（fuel-bulk-charge-b。同じ共有 helper）。
                crate::builtin_core::charge_str_scan(
                    "len",
                    std::slice::from_ref(&collection),
                    &mut self.budget,
                )
                .map_err(|stop| self.control_stop_to_error(stop, line))?;
                crate::builtin_core::builtin_len(std::slice::from_ref(&collection), line).map(Some)
            }

            // --- PureCore builtin は引数を評価してから builtin_core::dispatch へ委譲 ---
            // 名前一覧は単一の BuiltinSpec registry から導出する（AUD-049）。
            // ここへ手書きの名前列挙を復活させない。
            _ if crate::builtin_registry::is_pure_core_builtin(name) => {
                let mut evaluated = Vec::with_capacity(args.len());
                for arg in args {
                    evaluated.push(self.eval_expr(arg, line)?);
                }
                self.apply_pure_core_builtin(name, evaluated, line)
            }

            _ => Ok(None),
        }
    }

    /// 評価済みの引数から PureCore builtin の結果を作る（request 課金 → dispatch → response 課金 →
    /// `track_result`）。同期経路（`eval_builtin`）と式 frame（tree-expr-continuation-e3）で共有する。
    pub(super) fn apply_pure_core_builtin(
        &mut self,
        name: &str,
        mut evaluated: Vec<Value>,
        line: usize,
    ) -> Result<Option<Value>, TsumugiError> {
        // filesystem host call（14 個すべて）の count + request bytes（書き込み内容）を、境界へ
        // 入る（副作用が始まる）前に課金する（§6.1、REV-015 Slice 2、fix-fs-builtin-host-call-charge）。
        // write/append 以外は request 0 byte。監査の triple も 14 個すべてが出す
        // （`builtin_core::emits_host_call_triple`、audit-fs-builtin-scope）。
        let is_host_call = crate::builtin_core::is_host_call_builtin(name);
        let emits_triple = crate::builtin_core::emits_host_call_triple(name);
        // request byte 数は課金と、Phase 6 の host-call lifecycle 監査（HostCallStarted /
        // request payload）で共有する。非 host-call は 0。
        let request_bytes_for_audit = if is_host_call {
            if emits_triple {
                // §7.3: host call の開始前に accumulator を flush する。host call より前の消費の
                // `BudgetCharged` が、この host call の `HostCallStarted` より前に出る。host call
                // 自身の課金（以降の request・response）は次の flush 点で出る。live heap
                // （`HeapBytes`）のグループは残し、yield 前・terminal 前に出す（§7.3）。
                self.flush_charges_before_host_call();
            }
            // write/append の非 Str 内容は予算付きで 1 回だけ描画し、request bytes・書き込み内容・
            // 監査の body で共有する。描画の fuel は host call 自身の課金（flush の後）。
            crate::builtin_core::render_fs_content_budgeted(name, &mut evaluated, &mut self.budget)
                .map_err(|stop| self.control_stop_to_error(stop, line))?;
            let request_bytes = crate::builtin_core::host_call_request_bytes(name, &evaluated);
            // host call attempt（§4.1、F-2c Q1 = A）は回数の課金の直前。
            self.charge(crate::budget::ChargeKind::HostCallAttempt, line)?;
            self.budget
                .charge_host_call_request_with_path(
                    request_bytes,
                    crate::builtin_core::host_call_path_bytes(name, &evaluated),
                    ExecutionPhase::Run,
                )
                .map_err(|stop| self.control_stop_to_error(stop, line))?;
            request_bytes
        } else {
            0
        };
        // Str の引数を走査する builtin は、arity・型の検査の後、走査の前に、走査しうる Str 引数の
        // byte 長の合計の `ceil(bytes / 64)` を払う（fuel-bulk-charge-b。VM の `exec_builtin` と同じ位置・
        // 同じ共有 helper）。
        crate::builtin_core::charge_str_scan(name, &evaluated, &mut self.budget)
            .map_err(|stop| self.control_stop_to_error(stop, line))?;
        let max_collection = self.budget.max_collection_elements();
        let language_revision = self.language_revision();
        // REV-001: to_str / join は値を表示して文字列化するため、budget-aware な
        // render_display 経由（fuel + per-item byte 上限）で有限化する。budget を
        // 持てない builtin_core::dispatch へ入れず、境界で先に intercept する。
        // `list_dir` の整列の価格（fuel-bulk-charge-b3）。filesystem builtin のときだけ dispatch_fs が決める。
        let mut list_dir_sort_fuel: u64 = 0;
        let result = if name == "to_str" {
            Some(crate::builtin_core::builtin_to_str_budgeted(
                &evaluated,
                &mut self.budget,
                line,
            )?)
        } else if name == "join" {
            Some(crate::builtin_core::builtin_join_budgeted(
                &evaluated,
                &mut self.budget,
                line,
            )?)
        } else if name == "replace" {
            Some(crate::builtin_core::builtin_replace_budgeted(
                &evaluated,
                &mut self.budget,
                line,
            )?)
        } else if name == "path_join" {
            Some(crate::builtin_core::builtin_path_join_budgeted(
                &evaluated,
                &mut self.budget,
                line,
            )?)
        } else if name == "contains" {
            Some(crate::builtin_core::builtin_contains_budgeted(
                &evaluated,
                &mut self.budget,
                line,
            )?)
        } else if name == "sort" {
            Some(crate::builtin_core::builtin_sort_budgeted(
                &evaluated,
                &mut self.budget,
                language_revision,
                line,
            )?)
        } else if crate::builtin_core::is_filesystem_builtin(name) {
            // C10: filesystem builtin は grant 有無に関わらず常に capability 経路を通す。
            // 未 grant（filesystem() が None）なら dispatch_fs が adapter/OS call 0 で
            // 単一の sandbox denial を返す。ambient std::fs fallback へは落ちない。
            let dispatched_fs = crate::builtin_core::dispatch_fs(
                name,
                &evaluated,
                self.capabilities().filesystem(),
                self.capabilities().is_legacy_fs_syntax(),
                max_collection,
                language_revision,
                line,
            );
            // Phase 6 R-1: dispatch_fs が返す canonical label（Deny は None）を triple へ渡す。
            list_dir_sort_fuel = dispatched_fs.list_dir_sort_fuel;
            let fs_label = dispatched_fs.label;
            let fs_destination_label = dispatched_fs.destination_label;
            let fs_result = dispatched_fs.outcome;
            // Phase 6（§7.2/§8）: filesystem は唯一の tree host-call 境界なので、ここで
            // host-call lifecycle triple（HostCallStarted → CapabilityDecision →
            // HostCallFinished）を監査バッファへ積む。buffer は監査付きの経路（facade・
            // sink を持つ handle）が drain するときだけ emission され、sink 無し経路は drain しない（opt-in、byte 不変）。
            // 既存の制御フロー（成功時 response byte 課金・error 伝播）は triple を積んだ後
            // も厳密に保つため、`fs_result` を `?` で畳む前に triple を構築・push する。
            if emits_triple {
                let op_id = self.alloc_host_call_operation_id(line)?;
                let triple = crate::builtin_core::fs_host_call_triple(
                    op_id,
                    name,
                    &evaluated,
                    &fs_result,
                    request_bytes_for_audit,
                    self.redaction_policy(),
                    fs_label.as_deref(),
                    fs_destination_label.as_deref(),
                );
                self.push_host_call_events(triple);
            }
            // ここで初めて error を伝播する（triple は deny/host-error でも push 済み）。
            Some(fs_result?)
        } else {
            // 要素を作る・複製する builtin は、結果の要素数 n を確保の前に 1 回で払う
            // （fuel-bulk-charge-a。VM の `exec_builtin` と同じ位置・同じ共有 helper）。
            if let Some(count) =
                crate::builtin_core::result_element_count(name, &evaluated, max_collection)
            {
                self.budget
                    .charge_elements(count, ExecutionPhase::Run)
                    .map_err(|stop| self.control_stop_to_error(stop, line))?;
            }
            crate::builtin_core::dispatch(name, &evaluated, max_collection, line)?
        };
        match result {
            Some(value) => {
                // filesystem host call の response bytes（読み込み内容）を、結果が
                // 確定した後に課金する（§6.1）。write 系は response 0 byte。
                if is_host_call {
                    let response_bytes =
                        crate::builtin_core::host_call_response_bytes(name, &value);
                    self.budget
                        .charge_host_response_bytes(response_bytes, ExecutionPhase::Run)
                        .map_err(|stop| self.control_stop_to_error(stop, line))?;
                    // `list_dir` の整列の価格（版 `7` から。fuel-bulk-charge-b3、VM と同じ位置）。
                    self.budget
                        .charge_fuel_amount(list_dir_sort_fuel, ExecutionPhase::Run)
                        .map_err(|stop| self.control_stop_to_error(stop, line))?;
                }
                // builtin が生成した untracked collection を tracked 化しつつ heap
                // 課金し、新規 String body も課金する（REV-015 案A / Slice 2）。
                let tracked = self
                    .budget
                    .track_result(value, ExecutionPhase::Run)
                    .map_err(|stop| self.control_stop_to_error(stop, line))?;
                Ok(Some(tracked))
            }
            None => Ok(None),
        }
    }

    /// 段階実行した `join` / `contains` / `sort` の結果を、同期経路（[`Self::apply_pure_core_builtin`]）の
    /// 結果と同じく tracked 化して heap 課金する（fuel-bulk-chunk-yield）。この 3 つは host call では
    /// ないので response の課金は無い。
    pub(super) fn track_bulk_result(
        &mut self,
        value: Value,
        line: usize,
    ) -> Result<Value, TsumugiError> {
        self.budget
            .track_result(value, ExecutionPhase::Run)
            .map_err(|stop| self.control_stop_to_error(stop, line))
    }

    /// `print` の引数 1 つを描画する（同期経路と式 frame で共有、tree-expr-continuation-e3）。
    pub(super) fn render_print_part(
        &mut self,
        val: &Value,
        line: usize,
    ) -> Result<String, TsumugiError> {
        // budget-aware に描画する（REV-001）。共有 DAG を to_string で指数サイズに
        // materialize する前に、各複合ノードの fuel と per-item byte 上限で打ち切る。
        self.budget
            .render_display(val, ExecutionPhase::Run)
            .map_err(|stop| self.control_stop_to_error(stop, line))
    }

    /// fs 以外の context builtin 4 つ（`print` / `input` / `now` / `exit`）の host call の triple を発番・構築して buffer へ積む
    /// （`audit-host-boundary-scope`。VM の `emit_context_host_call` と同じ共有関数を通す）。
    fn emit_context_host_call(
        &mut self,
        call: &crate::builtin_core::ContextHostCall<'_>,
        result: &Result<Value, TsumugiError>,
        line: usize,
    ) -> Result<(), TsumugiError> {
        let op_id = self.alloc_host_call_operation_id(line)?;
        let triple = crate::builtin_core::context_host_call_triple(
            op_id,
            call,
            result,
            self.redaction_policy(),
        );
        self.push_host_call_events(triple);
        Ok(())
    }

    /// 描画済みの部分から `print` を完了する（output 課金 → Stdout authority → write）。
    pub(super) fn apply_print(
        &mut self,
        parts: &[String],
        line: usize,
    ) -> Result<Value, TsumugiError> {
        let payload = parts.join(" ");
        // output（stdio host call）を課金する（§6.1、REV-015 Slice 2、I-O accounting）。
        // payload を host へ渡す前に課金する。host call attempt（§4.1、F-2c Q1 = A）はその直前。
        // §7.3: host call の開始前に accumulator を flush する（audit-host-boundary-scope）。
        self.flush_charges_before_host_call();
        self.charge(crate::budget::ChargeKind::HostCallAttempt, line)?;
        let request_bytes = crate::builtin_core::print_charge_bytes(&payload);
        self.budget
            .charge_output(request_bytes, ExecutionPhase::Run)
            .map_err(|stop| self.control_stop_to_error(stop, line))?;
        // C4（CAP-AT-08）: Stdout authority を consult してから adapter へ write する。
        // 未 grant は adapter call 0 の catch 可能な `capability` error。
        let result =
            crate::builtin_core::resolve_print(self.capabilities().stdout(), &payload, line)
                .map(|()| Value::Null);
        let call = crate::builtin_core::ContextHostCall {
            name: "print",
            granted: self.capabilities().stdout().is_some(),
            print_payload: Some(&payload),
            exit_code: None,
            request_bytes,
        };
        self.emit_context_host_call(&call, &result, line)?;
        result
    }

    /// 評価済みの key から `env` を完了する（型検査 → Environment authority → `track_result`）。
    pub(super) fn apply_env(&mut self, key: Value, line: usize) -> Result<Value, TsumugiError> {
        let key = match key {
            Value::Str(key) => key,
            other => {
                return Err(TsumugiError::builtin_arg_type(
                    line, "env", 1, "Str", &other,
                ));
            }
        };
        // host call attempt（§4.1、F-2c Q1 = A）は capability 判定より前。
        self.charge(crate::budget::ChargeKind::HostCallAttempt, line)?;
        // key は host へ渡す payload なので byte 長の `ceil(bytes / 64)` を、authority の検査（拒否・key が無い場合も）
        // の前に払う（版 `6` から。fuel-bulk-charge-b2）。正規化の copy を含む 1 回。
        self.budget
            .charge_utf8_scan(key.len() as u64, ExecutionPhase::Run)
            .map_err(|stop| self.control_stop_to_error(stop, line))?;
        // host call の count（`HostCalls` +1。request bytes 0）は key の fuel の後・capability 判定の前
        // （§6.1、fix-context-host-call-charge）。
        self.budget
            .charge_host_call_request(0, ExecutionPhase::Run)
            .map_err(|stop| self.control_stop_to_error(stop, line))?;
        let value = crate::builtin_core::resolve_env(
            self.capabilities().environment(),
            key.as_str(),
            line,
        )?;
        // env が生成した untracked String body を tracked 化しつつ heap 課金する
        // （PureCore builtin と同じ dispatch 境界の扱い、REV-015 案A / Slice 2）。
        self.budget
            .track_result(value, ExecutionPhase::Run)
            .map_err(|stop| self.control_stop_to_error(stop, line))
    }

    /// 評価済みの code から `exit` を完了する。成功時も catch 不可の `ProcessExit` 信号を `Err` で返す。
    pub(super) fn apply_exit(
        &mut self,
        code: Option<Value>,
        line: usize,
    ) -> Result<Value, TsumugiError> {
        let code = match code {
            None => None,
            Some(Value::Int(n)) => Some(n),
            Some(other) => {
                return Err(TsumugiError::builtin_arg_type(
                    line, "exit", 1, "Int", &other,
                ));
            }
        };
        // host call attempt（§4.1、F-2c Q1 = A）は capability 判定より前。
        // §7.3: host call の開始前に accumulator を flush する（audit-host-boundary-scope）。
        self.flush_charges_before_host_call();
        self.charge(crate::budget::ChargeKind::HostCallAttempt, line)?;
        // host call の count は capability 判定・範囲の検査（`resolve_exit`）の前（§6.1、fix-context-host-call-charge）。
        self.budget
            .charge_host_call_request(0, ExecutionPhase::Run)
            .map_err(|stop| self.control_stop_to_error(stop, line))?;
        let has_exit = self.capabilities().process_exit().is_some();
        let resolved = crate::builtin_core::resolve_exit(code, has_exit, line);
        // triple は terminal 信号（Exited）より前に積む（audit-host-boundary-scope）。
        let result = resolved.as_ref().map(|_| Value::Null).map_err(Clone::clone);
        let call = crate::builtin_core::ContextHostCall {
            name: "exit",
            granted: has_exit,
            print_payload: None,
            exit_code: code,
            request_bytes: 0,
        };
        self.emit_context_host_call(&call, &result, line)?;
        let code = resolved?;
        // record_exit は pending_exit を載せ、catch 不可の ProcessExit 信号を返す。
        Err(self.record_exit(code, line))
    }

    /// `push` の代入先 binding の cell を解決し、その時点の値を snapshot として読む
    /// （第 2 引数の評価より前。未定義名のエラーはここ）。snapshot は値の clone（`Rc` の複製）。
    pub(super) fn push_target_cell(
        &self,
        target: &Expr,
        line: usize,
    ) -> Result<(crate::value::SharedValue, Value), TsumugiError> {
        let Expr::Ident(var_name) = target else {
            unreachable!("push target was validated before argument evaluation")
        };
        let cell = self
            .env
            .get_cell(var_name)
            .ok_or_else(|| TsumugiError::undefined_name(line, var_name))?;
        let snapshot = cell.borrow().clone();
        Ok((cell, snapshot))
    }

    /// 評価済みの snapshot と値を push して cell へ書き戻す（型・上限の検査 → journal → 書き戻し）。
    pub(super) fn apply_push(
        &mut self,
        cell: &crate::value::SharedValue,
        snapshot: Value,
        value: Value,
        line: usize,
    ) -> Result<Value, TsumugiError> {
        // 型・上限は評価済みの snapshot で検査する。
        let Value::List(v) = &snapshot else {
            return Err(TsumugiError::builtin_arg_type(
                line, "push", 1, "List", &snapshot,
            ));
        };
        self.check_collection(v.len().saturating_add(1), line)?;
        value.check_element_depth(line)?;
        // 書き戻し前に元値を記録する（AUD-024）。
        self.env
            .journal_cell(cell)
            .map_err(|stop| self.control_stop_to_error(stop, line))?;
        // 変更が無ければ in-place の delta 課金、あれば snapshot へ追加して書き戻す。
        cell.borrow_mut()
            .list_push_snapshot_writeback(snapshot, value, &mut self.budget, ExecutionPhase::Run)
            .map_err(|stop| crate::budget::control_stop_to_error(stop, 0, line))?;
        Ok(Value::Null)
    }

    // =========================================================================
    // I/O・環境系: print, input, env, args, exit
    // =========================================================================

    fn builtin_io(
        &mut self,
        name: &str,
        args: &[Expr],
        line: usize,
    ) -> Result<Option<Value>, TsumugiError> {
        match name {
            "print" => {
                let mut parts = Vec::new();
                for arg in args {
                    let val = self.eval_expr(arg, line)?;
                    parts.push(self.render_print_part(&val, line)?);
                }
                self.apply_print(&parts, line).map(Some)
            }
            "input" => {
                if !args.is_empty() {
                    return Err(TsumugiError::builtin_arity(line, "input", 0, args.len()));
                }
                // C4（CAP-AT-07）: Stdin authority を consult する。未 grant は adapter call 0 の
                // catch 可能な `capability` error。EOF は null、host 失敗は catch 可能な `host` error。
                // host call attempt（§4.1、F-2c Q1 = A）は capability 判定・読み取りより前。
                // §7.3: host call の開始前に accumulator を flush する（audit-host-boundary-scope）。
                self.flush_charges_before_host_call();
                self.charge(crate::budget::ChargeKind::HostCallAttempt, line)?;
                // count の側（`InputCalls`・`HostCalls` +1）は capability 判定・読み取りの前に払う
                // （§6.1、fix-context-host-call-charge）。未 grant・host error の `input` も数える。
                self.budget
                    .charge_input_call(ExecutionPhase::Run)
                    .map_err(|stop| self.control_stop_to_error(stop, line))?;
                // triple の結果は byte の側の課金と結果の copy の fuel までを含める
                // （audit-host-boundary-scope。fuel-bulk-charge-b2 の判断 Q4 = A）。
                let result = crate::builtin_core::resolve_input(self.capabilities().stdin(), line)
                    .and_then(|value| {
                        // byte の側（§6.1、REV-015 Slice 2）。受け取った payload の byte 長を課金する
                        // （EOF 時は 0 byte）。
                        let payload_bytes = match &value {
                            Value::Str(s) => s.len() as u64,
                            _ => 0,
                        };
                        self.budget
                            .charge_input_bytes(payload_bytes, ExecutionPhase::Run)
                            .map_err(|stop| self.control_stop_to_error(stop, line))?;
                        // 結果の String body の copy の fuel（`ceil(bytes / 64)`。`track_result` を通らない。
                        // 版 `6` から。fuel-bulk-charge-b2。`input` の byte の側の課金の直後）。
                        self.budget
                            .charge_utf8_scan(payload_bytes, ExecutionPhase::Run)
                            .map_err(|stop| self.control_stop_to_error(stop, line))?;
                        Ok(value)
                    });
                let call = crate::builtin_core::ContextHostCall {
                    name: "input",
                    granted: self.capabilities().stdin().is_some(),
                    print_payload: None,
                    exit_code: None,
                    request_bytes: 0,
                };
                self.emit_context_host_call(&call, &result, line)?;
                result.map(Some)
            }
            "args" => {
                if !args.is_empty() {
                    return Err(TsumugiError::builtin_arity(line, "args", 0, args.len()));
                }
                // process argv ではなく実行 context の snapshot を返す（AUD-018）
                let argv: Vec<Value> = self
                    .script_args()
                    .iter()
                    .map(|arg| Value::str_constant(arg.clone()))
                    .collect();
                self.check_collection(argv.len(), line)?;
                // 各要素の String body の copy の fuel（要素ごとの `ceil(bytes / 64)` の和。版 `6` から。
                // fuel-bulk-charge-b2）。
                let copy_fuel = crate::builtin_core::args_copy_fuel(&argv);
                self.budget
                    .charge_fuel_amount(copy_fuel, ExecutionPhase::Run)
                    .map_err(|stop| self.control_stop_to_error(stop, line))?;
                let listed = Value::new_list(argv, &mut self.budget, ExecutionPhase::Run)
                    .map_err(|stop| self.control_stop_to_error(stop, line))?;
                Ok(Some(listed))
            }
            "env" => {
                // C3（CAP-AT-05）: 引数（arity 1・Str）を評価してから Environment authority を
                // consult する共通ロジックへ渡す。ambient read はせず snapshot だけを引く。
                // 個数は共通の validator が引数の評価の前に検査済みで、ここは防御として残す。
                crate::builtin_core::check_arity_count(name, args.len(), 1, line)?;
                let key = self.eval_expr(&args[0], line)?;
                self.apply_env(key, line).map(Some)
            }
            "now" => {
                // C3（CAP-AT-06）: Clock authority を consult する。system clock へは触れない。
                // 個数は共通の validator が検査済みで、ここは防御として残す。
                crate::builtin_core::check_arity_count(name, args.len(), 0, line)?;
                // host call attempt（§4.1、F-2c Q1 = A）は capability 判定より前。
                // §7.3: host call の開始前に accumulator を flush する（audit-host-boundary-scope）。
                self.flush_charges_before_host_call();
                self.charge(crate::budget::ChargeKind::HostCallAttempt, line)?;
                // host call の count は capability 判定の前（§6.1、fix-context-host-call-charge）。
                self.budget
                    .charge_host_call_request(0, ExecutionPhase::Run)
                    .map_err(|stop| self.control_stop_to_error(stop, line))?;
                let result = crate::builtin_core::resolve_now(self.capabilities().clock(), line);
                let call = crate::builtin_core::ContextHostCall {
                    name: "now",
                    granted: self.capabilities().clock().is_some(),
                    print_payload: None,
                    exit_code: None,
                    request_bytes: 0,
                };
                self.emit_context_host_call(&call, &result, line)?;
                result.map(Some)
            }
            "exit" => {
                if args.len() > 1 {
                    return Err(TsumugiError::runtime_with_message_id(
                        line,
                        crate::error::ErrorKind::Argument,
                        crate::stable_error::message_id::ARGUMENT_EXIT_ARITY,
                        format!("exit() は引数0〜1個ですが、{}個渡されました", args.len()),
                    ));
                }
                // C7（REV-023）: プロセスを終了せず structured terminal（Exited）へ写す。
                // 引数を評価し（型検査は Int 要求）、範囲・ProcessExit authority を共通ロジックで
                // 検証してから terminal 信号を返す。
                let code = if args.is_empty() {
                    None
                } else {
                    Some(self.eval_expr(&args[0], line)?)
                };
                self.apply_exit(code, line).map(Some)
            }
            _ => Ok(None),
        }
    }

    // =========================================================================
    // コレクション操作系（ツリーウォーク固有: push, pop, map, filter, each）
    // =========================================================================

    fn builtin_collection(
        &mut self,
        name: &str,
        args: &[Expr],
        line: usize,
    ) -> Result<Option<Value>, TsumugiError> {
        match name {
            "push" => {
                let (cell, snapshot) = self.push_target_cell(&args[0], line)?;
                // 第1引数の識別子の expression 1（§4.1。VM の builtin 経路の読み取りと同じ位置）。
                self.charge(crate::budget::ChargeKind::Expression, line)?;
                // 第1引数を snapshot として読んでから第2引数を評価し、同じbindingへ書き戻す。
                let value = self.eval_expr(&args[1], line)?;
                self.apply_push(&cell, snapshot, value, line).map(Some)
            }
            "pop" => {
                let Expr::Ident(var_name) = &args[0] else {
                    unreachable!("pop target was validated before argument evaluation")
                };
                // 第1引数の識別子の expression 1（§4.1。VM の `pop` の引数の読み取りと同じ）。
                self.charge(crate::budget::ChargeKind::Expression, line)?;
                let cell = self
                    .env
                    .get_cell(var_name)
                    .ok_or_else(|| TsumugiError::undefined_name(line, var_name))?;
                // 末尾要素を取り出す（型検査と空チェックを含む）。
                let popped = {
                    let target = cell.borrow();
                    let Value::List(v) = &*target else {
                        return Err(TsumugiError::builtin_arg_type(
                            line, "pop", 1, "List", &target,
                        ));
                    };
                    match v.last() {
                        Some(last) => last.clone(),
                        None => return Err(TsumugiError::pop_empty_list(line)),
                    }
                };
                // 書き戻し前に元値を記録する（AUD-024）。
                self.env
                    .journal_cell(&cell)
                    .map_err(|stop| self.control_stop_to_error(stop, line))?;
                // tracked backing から delta release 付きで末尾を除く（REV-015 案A）。
                self.budget_list_pop(&cell, line)?;
                Ok(Some(popped))
            }
            "map" => {
                let list_value = self.eval_expr(&args[0], line)?;
                let func = self.eval_expr(&args[1], line)?;
                let list = match list_value {
                    Value::List(v) => v,
                    other => {
                        return Err(TsumugiError::builtin_arg_type(
                            line, "map", 1, "List", &other,
                        ));
                    }
                };
                let mut result = Vec::new();
                for item in list.iter().cloned() {
                    let val = self.call_fn_value("map", &func, vec![item], line)?;
                    self.collect_callback_value("map", &mut result, None, val, line)?;
                }
                self.finish_callback_collection("map", result, line)
                    .map(Some)
            }
            "filter" => {
                let list_value = self.eval_expr(&args[0], line)?;
                let func = self.eval_expr(&args[1], line)?;
                let list = match list_value {
                    Value::List(v) => v,
                    other => {
                        return Err(TsumugiError::builtin_arg_type(
                            line, "filter", 1, "List", &other,
                        ));
                    }
                };
                let mut result = Vec::new();
                for item in list.iter().cloned() {
                    let val = self.call_fn_value("filter", &func, vec![item.clone()], line)?;
                    self.collect_callback_value("filter", &mut result, Some(item), val, line)?;
                }
                self.finish_callback_collection("filter", result, line)
                    .map(Some)
            }
            "each" => {
                let list_value = self.eval_expr(&args[0], line)?;
                let func = self.eval_expr(&args[1], line)?;
                let list = match list_value {
                    Value::List(v) => v,
                    other => {
                        return Err(TsumugiError::builtin_arg_type(
                            line, "each", 1, "List", &other,
                        ));
                    }
                };
                for item in list.iter().cloned() {
                    self.call_fn_value("each", &func, vec![item], line)?;
                }
                Ok(Some(Value::Null))
            }
            _ => Ok(None),
        }
    }
}
