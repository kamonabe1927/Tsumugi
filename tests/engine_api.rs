//! 埋め込み利用向け公開 API の契約テスト。
//!
//! CLI 経由の統合テストではなく、crate root から re-export される型だけを使い、
//! `Engine` と `ExecutionContext` の利用方法を固定する。

#[path = "support/counting_resolver.rs"]
mod counting_resolver;

use tsumugi::{Engine, ExecutionContext, ExecutionOutcome};

#[test]
fn compile_and_execute_returns_completed() {
    let engine = Engine::new();
    let script = engine
        .compile("let answer = 40 + 2")
        .unwrap_or_else(|errors| panic!("有効なスクリプトのcompileに失敗しました: {errors:?}"));
    let mut context = ExecutionContext::new();

    let outcome = engine
        .execute(&script, &mut context)
        .unwrap_or_else(|error| panic!("有効なスクリプトの実行に失敗しました: {error}"));

    assert_eq!(outcome, ExecutionOutcome::Completed);
}

#[test]
fn compile_returns_all_parse_errors_with_line_numbers() {
    let engine = Engine::new();
    let errors = match engine.compile("let = oops\nlet valid = 1\nlet = bad") {
        Ok(_) => panic!("不正なスクリプトのcompileが成功しました"),
        Err(errors) => errors,
    };

    assert_eq!(errors.len(), 2, "想定外の構文エラー一覧: {errors:?}");
    assert_eq!(errors[0].line(), 1);
    assert_eq!(errors[1].line(), 3);
    assert!(errors.iter().all(|error| error.error_type() == "parse"));
}

#[test]
fn context_reuse_preserves_bindings_without_leaking_between_contexts() {
    let engine = Engine::new();
    let define = engine
        .compile("let answer = 42")
        .unwrap_or_else(|errors| panic!("定義のcompileに失敗しました: {errors:?}"));
    let use_binding = engine
        .compile("let next = answer + 1")
        .unwrap_or_else(|errors| panic!("参照のcompileに失敗しました: {errors:?}"));

    let mut shared = ExecutionContext::default();
    engine
        .execute(&define, &mut shared)
        .unwrap_or_else(|error| panic!("定義の実行に失敗しました: {error}"));
    assert_eq!(
        engine.execute(&use_binding, &mut shared),
        Ok(ExecutionOutcome::Completed),
        "同じcontextでは以前のbindingを参照できる必要があります"
    );

    let mut isolated = ExecutionContext::new();
    let error = engine
        .execute(&use_binding, &mut isolated)
        .expect_err("別contextへbindingが漏洩しています");
    assert_eq!(error.error_type(), "name");
    assert!(
        error.message().contains("answer"),
        "想定外のエラーメッセージ: {}",
        error.message()
    );
}

/// `set_script_args` で注入した snapshot を `args()` が返す（AUD-018）。
/// process argv ではなく実行 context に属することを固定する。
#[test]
fn args_returns_injected_snapshot() {
    let engine = Engine::new();
    let script = engine
        .compile("let a = args()\nlet joined = a[0] + \",\" + a[1]\n")
        .unwrap_or_else(|errors| panic!("compileに失敗しました: {errors:?}"));

    let mut context = ExecutionContext::new();
    context.set_script_args(vec!["first".to_string(), "second".to_string()]);

    assert_eq!(
        engine.execute(&script, &mut context),
        Ok(ExecutionOutcome::Completed),
        "注入した script 引数で実行できる必要があります"
    );
}

/// script 引数を注入しない場合、`args()` は空リストを返す（AUD-018）。
#[test]
fn args_is_empty_without_injection() {
    let engine = Engine::new();
    let script = engine
        .compile("let empty = args()\nlet ok = len(empty) == 0\n")
        .unwrap_or_else(|errors| panic!("compileに失敗しました: {errors:?}"));

    let mut context = ExecutionContext::new();
    assert_eq!(
        engine.execute(&script, &mut context),
        Ok(ExecutionOutcome::Completed),
        "引数未注入でも空リストで実行できる必要があります"
    );
}

// =============================================================================
// REV-015 Slice 3 PR-a: state machine surface（第9節）
// =============================================================================

use tsumugi::{
    CancellationToken, ExecutionHandle, ExecutionRequest, ExecutionState, HandleError, PauseReason,
    PausedState, PollResult, PollSlice, ResumeState,
};

/// create_execution は Created から始まり、poll で Terminal(Completed) へ到達する。
#[test]
fn create_execution_polls_to_completed_terminal() {
    let engine = Engine::new();
    let script = engine.compile("let x = 1 + 2\n").unwrap();
    let mut context = ExecutionContext::new();

    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");
    assert_eq!(handle.state(), ExecutionState::Created);
    assert!(handle.outcome().is_none());

    let result = handle.poll(PollSlice::default()).expect("poll が失敗した");
    match result {
        PollResult::Terminal { outcome, .. } => {
            assert_eq!(outcome, ExecutionOutcome::Completed);
        }
        other => panic!("Terminal を期待したが {other:?}"),
    }
    assert_eq!(handle.state(), ExecutionState::Terminal);
    assert_eq!(handle.outcome(), Some(&ExecutionOutcome::Completed));
}

/// start は Linked から始まる。
#[test]
fn start_begins_at_linked_state() {
    let engine = Engine::new();
    let script = engine.compile("let x = 1\n").unwrap();
    let mut context = ExecutionContext::new();

    let handle = engine
        .start(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");
    assert_eq!(handle.state(), ExecutionState::Linked);
}

/// terminal 到達後の poll は HandleError::Terminal を返す。
#[test]
fn poll_after_terminal_is_rejected() {
    let engine = Engine::new();
    let script = engine.compile("let x = 1\n").unwrap();
    let mut context = ExecutionContext::new();

    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");
    let _ = handle
        .poll(PollSlice::default())
        .expect("最初の poll が失敗した");
    assert_eq!(handle.state(), ExecutionState::Terminal);

    assert_eq!(
        handle.poll(PollSlice::default()),
        Err(HandleError::Terminal)
    );
}

/// terminal 後の pause / resume も Terminal エラー。
#[test]
fn pause_resume_after_terminal_are_rejected() {
    let engine = Engine::new();
    let script = engine.compile("let x = 1\n").unwrap();
    let mut context = ExecutionContext::new();

    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");
    let _ = handle.poll(PollSlice::default()).unwrap();

    assert_eq!(handle.pause(), Err(HandleError::Terminal));
    assert_eq!(handle.resume(), Err(HandleError::Terminal));
}

/// 実行中の未捕捉エラーは Terminal(RuntimeError) として outcome に現れる。
#[test]
fn runtime_error_surfaces_as_runtime_error_outcome() {
    let engine = Engine::new();
    // 未定義変数の参照は実行フェーズの runtime error。
    let script = engine.compile("let y = missing_name\n").unwrap();
    let mut context = ExecutionContext::new();

    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");
    let result = handle.poll(PollSlice::default()).unwrap();
    match result {
        PollResult::Terminal {
            outcome: ExecutionOutcome::RuntimeError { error },
            ..
        } => {
            assert_eq!(error.error_type(), "name");
            assert!(error.message().contains("missing_name"));
        }
        other => panic!("RuntimeError を期待したが {other:?}"),
    }
}

/// Link フェーズの失敗（resolver が解決できない import）は Terminal(LinkError) として現れる。
#[test]
fn link_error_surfaces_as_link_error_outcome() {
    let engine = Engine::new();
    // resolver が解決できない module の import は Link フェーズで失敗する。
    let script = engine.compile("import \"__no_such_module__\"\n").unwrap();
    let mut context = ExecutionContext::new();
    let (resolver, _calls) = counting_resolver::CountingResolver::new(&[]);
    context.set_capabilities(resolver.capabilities());

    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");
    let result = handle.poll(PollSlice::default()).unwrap();
    match result {
        PollResult::Terminal {
            outcome: ExecutionOutcome::LinkError { error },
            ..
        } => {
            assert_eq!(error.error_type(), "import");
        }
        other => panic!("LinkError を期待したが {other:?}"),
    }
}

/// HIL-AT-01（未 grant）: `module_resolver` を grant しない context の import は、`create_execution` /
/// `start` のどちらでも `Running` に入らず terminal の LinkError（resolver は grant が無いので呼ばれない）
/// になり、1 文も実行しない（committed fuel 0）。同期 wrapper の `execute` / `execute_repl_submission`
/// も同じ。
#[test]
fn hil_at_01_import_without_resolver_grant_is_denied() {
    let engine = Engine::new();
    let script = engine.compile("import \"m.tsg\"\nlet after = 1\n").unwrap();

    for use_start in [false, true] {
        let mut context = ExecutionContext::new();
        let mut handle = if use_start {
            engine.start(&script, &mut context, ExecutionRequest::new())
        } else {
            engine.create_execution(&script, &mut context, ExecutionRequest::new())
        }
        .expect("単一 execution の admit は成功する");
        match handle.poll(PollSlice::default()).unwrap() {
            PollResult::Terminal {
                outcome: ExecutionOutcome::LinkError { error },
                usage,
            } => {
                assert_eq!(error.error_type(), "capability", "start={use_start}");
                assert_eq!(
                    usage.committed.fuel, 0,
                    "1 文も実行しない: start={use_start}"
                );
            }
            other => panic!("LinkError を期待したが {other:?} (start={use_start})"),
        }
        assert_eq!(
            handle.state(),
            tsumugi::ExecutionState::Terminal,
            "Running を経ずに terminal: start={use_start}"
        );
    }

    let mut context = ExecutionContext::new();
    let error = engine
        .execute(&script, &mut context)
        .expect_err("execute は resolver 未 grant の import を拒否するはず");
    assert_eq!(error.error_type(), "capability");
    assert_eq!(context.budget_usage().committed.fuel, 0);

    let mut context = ExecutionContext::new();
    let error = engine
        .execute_repl_submission(&script, &mut context)
        .expect_err("execute_repl_submission も拒否するはず");
    assert_eq!(error.error_type(), "capability");
    assert_eq!(context.budget_usage().committed.fuel, 0);
}

/// HIL-AT-01 の補足: resolver を grant した同期 wrapper は import を実行できる（展開は link の graph から）。
#[test]
fn hil_at_01_sync_wrappers_run_import_with_resolver_grant() {
    let engine = Engine::new();
    let script = engine
        .compile("import \"m.tsg\"\nlet z = m1 + 1\n")
        .unwrap();
    for repl in [false, true] {
        let (resolver, calls) =
            counting_resolver::CountingResolver::new(&[("@default/m.tsg", "let m1 = 41\n")]);
        let mut context = ExecutionContext::new();
        context.set_capabilities(resolver.capabilities());
        let result = if repl {
            engine.execute_repl_submission(&script, &mut context)
        } else {
            engine.execute(&script, &mut context)
        };
        assert_eq!(result, Ok(ExecutionOutcome::Completed), "repl={repl}");
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}

/// poll 経由の outcome と、互換 wrapper execute の戻り値が一致する（poll-to-terminal 一致）。
#[test]
fn execute_matches_poll_to_terminal_outcome() {
    let engine = Engine::new();
    let source = "let z = 10 * 4\n";

    // execute 経由（互換 wrapper）。
    let script_a = engine.compile(source).unwrap();
    let mut ctx_a = ExecutionContext::new();
    let via_execute = engine.execute(&script_a, &mut ctx_a);
    assert_eq!(via_execute, Ok(ExecutionOutcome::Completed));

    // poll 経由（handle を terminal まで）。
    let script_b = engine.compile(source).unwrap();
    let mut ctx_b = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script_b, &mut ctx_b, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");
    let via_poll = handle.poll(PollSlice::default()).unwrap();
    assert!(matches!(
        via_poll,
        PollResult::Terminal {
            outcome: ExecutionOutcome::Completed,
            ..
        }
    ));
}

/// handle は同じ context を再利用して binding を保持する。
#[test]
fn handle_reuses_context_bindings() {
    let engine = Engine::new();
    let define = engine.compile("let shared = 7\n").unwrap();
    let use_it = engine.compile("let doubled = shared * 2\n").unwrap();
    let mut context = ExecutionContext::new();

    {
        let mut h = engine
            .create_execution(&define, &mut context, ExecutionRequest::new())
            .expect("単一 execution の admit は成功する");
        assert!(matches!(
            h.poll(PollSlice::default()).unwrap(),
            PollResult::Terminal {
                outcome: ExecutionOutcome::Completed,
                ..
            }
        ));
    }
    {
        let mut h = engine
            .create_execution(&use_it, &mut context, ExecutionRequest::new())
            .expect("単一 execution の admit は成功する");
        assert!(matches!(
            h.poll(PollSlice::default()).unwrap(),
            PollResult::Terminal {
                outcome: ExecutionOutcome::Completed,
                ..
            }
        ));
    }
}

/// ExecutionHandle は !Send + !Sync（第9.1節、作成スレッド外へ move できない）。
///
/// `static_assertions` 等の外部 crate を足さず、autotrait を条件付き実装した補助 trait で
/// 「Send な型だけが `IsSend` を実装する」ようにし、`ExecutionHandle` がそれを実装しない
/// ことをコンパイル時に固定する。`ExecutionHandle` が誤って `Send` になると、
/// `assert_is_send` の呼び出しが型検査に通ってしまう回帰を、レビューで気づけるようにする
/// 意図のドキュメント test（ここでは Send を要求しないことだけを確認する）。
#[test]
fn handle_type_exists_and_is_usable() {
    // ExecutionHandle 型が公開されており、poll/pause/resume/state/usage/outcome を持つ
    // ことをコンパイル時に確認する（!Send + !Sync は型定義の PhantomData<*const ()> で担保）。
    fn _uses_handle(h: &mut ExecutionHandle<'_, '_, '_>) {
        let _ = h.state();
        let _ = h.usage();
        let _ = h.outcome();
    }
}

/// EMB-AT-02（ECH-AT-01）: Context/Handle は `!Send + !Sync`（embedding-api §9・§15）。
///
/// 依存 crate を足さず、auto trait の曖昧さを使う static assertion（`static_assertions` の
/// `assert_not_impl_any!` と同じ仕組み）で、型が `Send`／`Sync` を実装すると
/// `AmbiguousIfImpl` の解決が E0283 で曖昧になり、この target が compile できなくなる。
/// 対象は crate root の scheduler の `ExecutionContext`・facade の `EmbeddingContext`・
/// scheduler の `ExecutionHandle`（facade に handle は無い）の 3 つ。
///
/// ECH-AT-02（gate の行）・ECH-AT-03（逸脱一覧と既存テスト）は `docs/phase-gates.toml` の EMB-AT-02 の行と
/// `phase_gates_contract`、`src/` の差分 0 行と `cargo test` で確かめる。
#[test]
fn emb_at_02_context_and_handle_are_not_send_nor_sync() {
    macro_rules! assert_not_impl {
        ($trait_:path, $($ty:ty),+ $(,)?) => {$({
            trait AmbiguousIfImpl<A> {
                fn some_item() {}
            }
            impl<T: ?Sized> AmbiguousIfImpl<()> for T {}
            #[allow(dead_code)]
            struct Invalid;
            impl<T: ?Sized + $trait_> AmbiguousIfImpl<Invalid> for T {}
            let _ = <$ty as AmbiguousIfImpl<_>>::some_item;
        })+};
    }

    assert_not_impl!(Send, tsumugi::ExecutionContext);
    assert_not_impl!(Sync, tsumugi::ExecutionContext);
    assert_not_impl!(Send, tsumugi::EmbeddingContext);
    assert_not_impl!(Sync, tsumugi::EmbeddingContext);
    assert_not_impl!(Send, tsumugi::ExecutionHandle<'static, 'static, 'static>);
    assert_not_impl!(Sync, tsumugi::ExecutionHandle<'static, 'static, 'static>);
}

// =============================================================================
// slice fuel + yield（REV-015 Slice 3 PR-d-2、実行制御仕様 §4.2 / 第9節）
// =============================================================================

use tsumugi::YieldReason;

/// 小さな slice fuel で poll すると、compute の重いスクリプトは複数 slice に分かれて
/// yield しながら進み、最終的に大きな slice 1 回と同じ terminal（Completed）へ到達する。
/// slice は公平性の量子であり、total fuel を補充しないので、消費した total fuel は
/// 分割の有無にかかわらず一致する（§4.2）。
#[test]
fn small_slice_yields_and_resumes_to_same_terminal_and_total_fuel() {
    // ループ + 関数呼び出しで fuel を十分消費するスクリプト。
    let source = "\
fn work(n)\n\
  let acc = 0\n\
  let i = 0\n\
  while i < n\n\
    acc = acc + i\n\
    i = i + 1\n\
  end\n\
  return acc\n\
end\n\
let total = 0\n\
let k = 0\n\
while k < 50\n\
  total = total + work(20)\n\
  k = k + 1\n\
end\n";

    let engine = Engine::new();

    // (A) 大きな slice 1 回で terminal まで（分割なし）。
    let script_a = engine.compile(source).unwrap();
    let mut ctx_a = ExecutionContext::new();
    let mut handle_a = engine
        .create_execution(&script_a, &mut ctx_a, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");
    let big_slice = PollSlice {
        max_fuel: 10_000_000,
    };
    let outcome_a = match handle_a.poll(big_slice).unwrap() {
        PollResult::Terminal { outcome, .. } => outcome,
        other => panic!("大きな slice では 1 回で terminal を期待: {other:?}"),
    };
    assert_eq!(outcome_a, ExecutionOutcome::Completed);
    let total_fuel_single = handle_a.usage().committed.fuel;
    assert!(total_fuel_single > 16, "テストが fuel を十分消費していない");

    // (B) 小さな slice で複数回 poll。少なくとも 1 回は yield し、最後は同じ terminal。
    let script_b = engine.compile(source).unwrap();
    let mut ctx_b = ExecutionContext::new();
    let mut handle_b = engine
        .create_execution(&script_b, &mut ctx_b, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");
    let small_slice = PollSlice { max_fuel: 16 };

    let mut yields = 0usize;
    let mut polls = 0usize;
    let final_outcome = loop {
        polls += 1;
        assert!(
            polls < 1_000_000,
            "poll が terminal に到達しない（無限ループ）"
        );
        match handle_b.poll(small_slice).unwrap() {
            PollResult::Yielded { reason, .. } => {
                assert_eq!(reason, YieldReason::SliceFuelExhausted);
                assert_eq!(
                    handle_b.state(),
                    ExecutionState::Yielded(YieldReason::SliceFuelExhausted)
                );
                yields += 1;
            }
            PollResult::Terminal { outcome, .. } => break outcome,
            PollResult::Paused { .. } => panic!("pause は要求していない"),
        }
    };

    assert!(
        yields > 0,
        "小さな slice なのに一度も yield しなかった（slice fuel が効いていない）"
    );
    assert_eq!(final_outcome, ExecutionOutcome::Completed);

    // total fuel は slice 分割の有無で変わらない（§4.2: slice は total を補充しない）。
    assert_eq!(
        handle_b.usage().committed.fuel,
        total_fuel_single,
        "分割実行の total fuel が単一 slice と一致しない"
    );
}

/// yield 後の handle は Yielded 状態で、再 poll で resume し最終的に terminal へ到達する。
/// terminal 到達後の poll は HandleError::Terminal。
#[test]
fn yielded_handle_resumes_then_rejects_poll_after_terminal() {
    let source = "\
let i = 0\n\
while i < 100\n\
  i = i + 1\n\
end\n";
    let engine = Engine::new();
    let script = engine.compile(source).unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");
    let small_slice = PollSlice { max_fuel: 16 };

    // 初回 poll は yield する（100 反復は 16 fuel に収まらない）。
    match handle.poll(small_slice).unwrap() {
        PollResult::Yielded { reason, .. } => {
            assert_eq!(reason, YieldReason::SliceFuelExhausted)
        }
        other => panic!("初回は yield を期待: {other:?}"),
    }

    // resume して terminal まで。
    loop {
        match handle.poll(small_slice).unwrap() {
            PollResult::Yielded { .. } => continue,
            PollResult::Terminal { outcome, .. } => {
                assert_eq!(outcome, ExecutionOutcome::Completed);
                break;
            }
            PollResult::Paused { .. } => panic!("pause は要求していない"),
        }
    }

    // terminal 後の poll は拒否される。
    assert_eq!(handle.poll(small_slice), Err(HandleError::Terminal));
}

/// slice 分割で実行しても、未捕捉エラーの terminal（RuntimeError）へ正しく到達する。
/// yield を跨いだ後にエラーが起きても continuation は破綻しない。
#[test]
fn slice_split_reaches_runtime_error_terminal() {
    // 50 反復ループの後に未定義変数参照で runtime error。
    let source = "\
let i = 0\n\
while i < 50\n\
  i = i + 1\n\
end\n\
let bad = missing_name\n";
    let engine = Engine::new();
    let script = engine.compile(source).unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");
    let small_slice = PollSlice { max_fuel: 16 };

    let outcome = loop {
        match handle.poll(small_slice).unwrap() {
            PollResult::Yielded { .. } => continue,
            PollResult::Terminal { outcome, .. } => break outcome,
            PollResult::Paused { .. } => panic!("pause は要求していない"),
        }
    };
    assert!(
        matches!(outcome, ExecutionOutcome::RuntimeError { .. }),
        "未定義変数参照は RuntimeError を期待: {outcome:?}"
    );
}

// =============================================================================
// pause / resume 状態機械（REV-015 Slice 4 (D)、実行制御仕様 §9.1 / §9.2 / §11 / §15.3）
// =============================================================================

/// Created から pause すると Paused(resume_to: Created) へ遷移し、resume で Created へ戻る。
/// pause 中の poll は拒否され、resume 後に poll して terminal まで到達できる。
#[test]
fn pause_from_created_resumes_to_created_and_completes() {
    let engine = Engine::new();
    let script = engine.compile("let x = 1 + 2\n").unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");
    assert_eq!(handle.state(), ExecutionState::Created);

    // Created から pause。resume_to は Created。
    handle.pause().expect("Created からの pause は成功する");
    assert_eq!(
        handle.state(),
        ExecutionState::Paused(PausedState {
            reason: PauseReason::HostRequested,
            resume_to: ResumeState::Created,
        })
    );

    // pause 中の poll は拒否される（§11: read-only、resume/cancel/drop のみ）。
    assert_eq!(
        handle.poll(PollSlice::default()),
        Err(HandleError::InvalidState {
            operation: "poll",
            state: ExecutionState::Paused(PausedState {
                reason: PauseReason::HostRequested,
                resume_to: ResumeState::Created,
            }),
        })
    );

    // resume で Created へ戻り、poll で terminal まで到達する。
    handle.resume().expect("Paused からの resume は成功する");
    assert_eq!(handle.state(), ExecutionState::Created);
    match handle.poll(PollSlice::default()).unwrap() {
        PollResult::Terminal { outcome, .. } => assert_eq!(outcome, ExecutionOutcome::Completed),
        other => panic!("resume 後は terminal を期待: {other:?}"),
    }
}

/// Yielded 状態から pause すると resume_to に YieldReason を保持し、resume で Yielded へ戻る。
/// pause/resume を挟んでも、挟まない場合と同じ terminal（Completed）へ到達する。
#[test]
fn pause_from_yielded_preserves_reason_and_completes() {
    let source = "\
let i = 0\n\
while i < 100\n\
  i = i + 1\n\
end\n";
    let engine = Engine::new();
    let script = engine.compile(source).unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");
    let small_slice = PollSlice { max_fuel: 16 };

    // 初回 poll で yield させる。
    match handle.poll(small_slice).unwrap() {
        PollResult::Yielded { reason, .. } => {
            assert_eq!(reason, YieldReason::SliceFuelExhausted)
        }
        other => panic!("初回は yield を期待: {other:?}"),
    }
    assert_eq!(
        handle.state(),
        ExecutionState::Yielded(YieldReason::SliceFuelExhausted)
    );

    // Yielded から pause。resume_to は Yielded(SliceFuelExhausted)。
    handle.pause().expect("Yielded からの pause は成功する");
    assert_eq!(
        handle.state(),
        ExecutionState::Paused(PausedState {
            reason: PauseReason::HostRequested,
            resume_to: ResumeState::Yielded(YieldReason::SliceFuelExhausted),
        })
    );

    // resume で Yielded へ戻る。
    handle.resume().expect("resume は成功する");
    assert_eq!(
        handle.state(),
        ExecutionState::Yielded(YieldReason::SliceFuelExhausted)
    );

    // 続けて poll すれば terminal まで到達する（continuation は pause/resume で失われない）。
    let outcome = loop {
        match handle.poll(small_slice).unwrap() {
            PollResult::Yielded { .. } => continue,
            PollResult::Terminal { outcome, .. } => break outcome,
            PollResult::Paused { .. } => panic!("pause は要求していない"),
        }
    };
    assert_eq!(outcome, ExecutionOutcome::Completed);
}

/// 二重 pause は InvalidState（Paused からは pause できない）。
#[test]
fn double_pause_is_rejected() {
    let engine = Engine::new();
    let script = engine.compile("let x = 1\n").unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");

    handle.pause().expect("最初の pause は成功する");
    // 2 回目の pause は Paused 状態からは不正。
    assert_eq!(
        handle.pause(),
        Err(HandleError::InvalidState {
            operation: "pause",
            state: ExecutionState::Paused(PausedState {
                reason: PauseReason::HostRequested,
                resume_to: ResumeState::Created,
            }),
        })
    );
}

/// Paused 以外からの resume は InvalidState（Created からは resume できない）。
#[test]
fn resume_without_pause_is_rejected() {
    let engine = Engine::new();
    let script = engine.compile("let x = 1\n").unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");

    assert_eq!(
        handle.resume(),
        Err(HandleError::InvalidState {
            operation: "resume",
            state: ExecutionState::Created,
        })
    );
}

/// terminal 到達後の pause / resume は HandleError::Terminal（§15.3）。
#[test]
fn pause_and_resume_after_terminal_are_rejected() {
    let engine = Engine::new();
    let script = engine.compile("let x = 1\n").unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");

    // terminal まで進める。
    let _ = handle.poll(PollSlice::default()).unwrap();
    assert_eq!(handle.state(), ExecutionState::Terminal);

    assert_eq!(handle.pause(), Err(HandleError::Terminal));
    assert_eq!(handle.resume(), Err(HandleError::Terminal));
}

// =============================================================================
// race linearization / terminal 後拒否（REV-015 Slice 4 (E)、実行制御仕様 §8 / §15.3）
// =============================================================================

/// handle は cancel token を公開し、実行前に cancel すると最初の poll で Cancelled terminal
/// になる（§8: cancel が先に観測されれば Cancelled へ遷移）。language-state は rollback される。
#[test]
fn cancel_before_poll_reaches_cancelled_terminal() {
    let source = "\
let i = 0\n\
while i < 100\n\
  i = i + 1\n\
end\n";
    let engine = Engine::new();
    let script = engine.compile(source).unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");

    // handle から cancel token を取り、実行前に cancel する（別スレッドの cancel を模す）。
    let token: CancellationToken = handle.cancellation_token();
    assert!(
        token.cancel(),
        "初回 cancel は true（§8 linearization point）"
    );

    // 最初の poll は charge 前 checkpoint で cancel を観測し、Cancelled terminal になる。
    match handle.poll(PollSlice::default()).unwrap() {
        PollResult::Terminal { outcome, .. } => {
            assert_eq!(outcome, ExecutionOutcome::Cancelled)
        }
        other => panic!("cancel 済みなら Cancelled terminal を期待: {other:?}"),
    }
    assert_eq!(handle.state(), ExecutionState::Terminal);
    assert_eq!(handle.outcome(), Some(&ExecutionOutcome::Cancelled));
}

/// yield を跨いだ後に cancel しても、次の poll で Cancelled terminal になる（§8 の確認点）。
#[test]
fn cancel_across_yield_reaches_cancelled_terminal() {
    let source = "\
let i = 0\n\
while i < 200\n\
  i = i + 1\n\
end\n";
    let engine = Engine::new();
    let script = engine.compile(source).unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");
    let token = handle.cancellation_token();
    let small_slice = PollSlice { max_fuel: 16 };

    // 初回 poll で yield させる。
    match handle.poll(small_slice).unwrap() {
        PollResult::Yielded { .. } => {}
        other => panic!("初回は yield を期待: {other:?}"),
    }

    // yield 中に cancel。次の poll で checkpoint が観測し Cancelled terminal になる。
    assert!(token.cancel());
    let outcome = loop {
        match handle.poll(small_slice).unwrap() {
            PollResult::Yielded { .. } => continue,
            PollResult::Terminal { outcome, .. } => break outcome,
            PollResult::Paused { .. } => panic!("pause は要求していない"),
        }
    };
    assert_eq!(outcome, ExecutionOutcome::Cancelled);
}

/// 正常完了後の cancel は outcome を変えない（§8「commit 後の cancel は結果を変えない」）。
/// terminal event は1回だけで、以後の poll は HandleError::Terminal。
#[test]
fn cancel_after_completion_does_not_change_outcome() {
    let engine = Engine::new();
    let script = engine.compile("let x = 1 + 2\n").unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");
    let token = handle.cancellation_token();

    // 正常完了させる。
    match handle.poll(PollSlice::default()).unwrap() {
        PollResult::Terminal { outcome, .. } => {
            assert_eq!(outcome, ExecutionOutcome::Completed)
        }
        other => panic!("Completed を期待: {other:?}"),
    }

    // 完了後に cancel しても outcome は Completed のまま。
    assert!(token.cancel(), "cancel 自体は成功する（token の状態遷移）");
    assert_eq!(handle.outcome(), Some(&ExecutionOutcome::Completed));
    // terminal event は1回だけ: 以後の poll は拒否される。
    assert_eq!(
        handle.poll(PollSlice::default()),
        Err(HandleError::Terminal)
    );
}

/// Paused 状態でも cancel でき（§11: pause 中に許可する操作は resume/cancel/drop）、
/// resume 後の poll で Cancelled terminal になる。
#[test]
fn cancel_during_pause_then_resume_reaches_cancelled() {
    let source = "\
let i = 0\n\
while i < 100\n\
  i = i + 1\n\
end\n";
    let engine = Engine::new();
    let script = engine.compile(source).unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");
    let token = handle.cancellation_token();

    // Created から pause。
    handle.pause().expect("pause は成功する");
    // pause 中に cancel（§11 で許可）。
    assert!(token.cancel());
    // resume して poll すると Cancelled terminal。
    handle.resume().expect("resume は成功する");
    match handle.poll(PollSlice::default()).unwrap() {
        PollResult::Terminal { outcome, .. } => {
            assert_eq!(outcome, ExecutionOutcome::Cancelled)
        }
        other => panic!("cancel 済みなら Cancelled terminal を期待: {other:?}"),
    }
}

/// cancel は idempotent（clone を跨いで最初の false→true だけ true、§8）。
#[test]
fn cancel_token_is_idempotent_across_clones() {
    let engine = Engine::new();
    let script = engine.compile("let x = 1\n").unwrap();
    let mut context = ExecutionContext::new();
    let handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("単一 execution の admit は成功する");

    let token_a = handle.cancellation_token();
    let token_b = handle.cancellation_token();
    assert!(token_a.cancel(), "初回 cancel は true");
    assert!(!token_b.cancel(), "clone を跨いでも 2 回目は false");
    assert!(token_a.is_cancelled() && token_b.is_cancelled());
}

// =============================================================================
// scheduler admission / run-turn（REV-015 Slice 5、実行制御仕様 §9 / §15.3、設計 §4.1/§4.3）
// =============================================================================

use tsumugi::{AdmissionPhase, EngineLimits};

/// 小さい EngineLimits（active=1, queue=small）を作るヘルパ。
fn limited_engine(max_active: usize, max_queued: usize) -> Engine {
    Engine::with_limits(EngineLimits {
        max_active_executions: std::num::NonZeroUsize::new(max_active).unwrap(),
        max_queued_executions: max_queued,
        default_slice_fuel: std::num::NonZeroU64::new(10_000).unwrap(),
    })
}

/// active + queue 満杯で create_execution が Backpressure を返し、handle を作らず context を
/// 変更しない（AC-1、設計 §4.1）。
#[test]
fn admission_full_create_returns_no_handle_no_context_change() {
    let engine = limited_engine(1, 1);
    let script = engine.compile("let a = 1\n").unwrap();

    // active=1 を占有する handle A（context_a）。
    let mut ctx_a = ExecutionContext::new();
    let _handle_a = engine
        .create_execution(&script, &mut ctx_a, ExecutionRequest::new())
        .expect("1 個目は active を取れる");

    // queue=1 を占有する handle B（context_b）。
    let mut ctx_b = ExecutionContext::new();
    let _handle_b = engine
        .create_execution(&script, &mut ctx_b, ExecutionRequest::new())
        .expect("2 個目は queue を取れる");

    // 3 個目は active+queue 満杯で Backpressure。context_c は変更されない。
    let mut ctx_c = ExecutionContext::new();
    let before = ctx_c.budget_usage().committed.fuel;
    match engine.create_execution(&script, &mut ctx_c, ExecutionRequest::new()) {
        Err(tsumugi::StartError::Backpressure {
            active,
            queued,
            limit,
        }) => {
            assert_eq!(active, 1);
            assert_eq!(queued, 1);
            assert_eq!(limit, 1);
        }
        Ok(_) => panic!("満杯なのに handle が作られた"),
        Err(other) => panic!("Backpressure を期待したが {other:?}"),
    }
    // context は借用すら発生せず不変（admit は borrow より前に失敗する）。
    assert_eq!(ctx_c.budget_usage().committed.fuel, before);
}

/// queue 待ち handle は Yielded(AdmissionQueued) から始まり、active が空くと昇格して
/// resume_to（Created）へ戻る。昇格前の poll は semantic work をせず AdmissionQueued を返す
/// （設計 §4.1/§4.3、§6.2 matrix の AdmissionQueued 行）。
#[test]
fn admission_queued_row_promotes_to_resume_to_on_active_release() {
    let engine = limited_engine(1, 2);
    let script = engine.compile("let a = 1\n").unwrap();

    let mut ctx_a = ExecutionContext::new();
    let handle_a = engine
        .create_execution(&script, &mut ctx_a, ExecutionRequest::new())
        .expect("active");
    assert_eq!(handle_a.state(), ExecutionState::Created);

    let mut ctx_b = ExecutionContext::new();
    let mut handle_b = engine
        .create_execution(&script, &mut ctx_b, ExecutionRequest::new())
        .expect("queue");
    // queue 待ちは AdmissionQueued(resume_to: Created) から始まる。
    assert_eq!(
        handle_b.state(),
        ExecutionState::Yielded(YieldReason::AdmissionQueued {
            resume_to: AdmissionPhase::Created,
        })
    );

    // 昇格前の poll は semantic work をせず AdmissionQueued を返す（state 不変）。
    match handle_b.poll(PollSlice::default()).unwrap() {
        PollResult::Yielded {
            reason: YieldReason::AdmissionQueued { resume_to },
            ..
        } => assert_eq!(resume_to, AdmissionPhase::Created),
        other => panic!("AdmissionQueued を期待: {other:?}"),
    }
    assert_eq!(
        handle_b.state(),
        ExecutionState::Yielded(YieldReason::AdmissionQueued {
            resume_to: AdmissionPhase::Created,
        })
    );

    // active を解放すると handle_b が FIFO 先頭から昇格する。
    drop(handle_a);
    // 次の poll で昇格を観測し resume_to（Created）へ戻って semantic work を進め、terminal へ。
    let outcome = loop {
        match handle_b.poll(PollSlice::default()).unwrap() {
            PollResult::Yielded { .. } => continue,
            PollResult::Terminal { outcome, .. } => break outcome,
            PollResult::Paused { .. } => panic!("pause は要求していない"),
        }
    };
    assert_eq!(outcome, ExecutionOutcome::Completed);
}

/// 非 head の poll は SchedulerPreempted を reason としてだけ返し、state は不変（Finding 4、
/// §6.2 matrix の非 head 行）。pause/resume は SchedulerPreempted を巻き込まない。
#[test]
fn non_head_poll_returns_scheduler_preempted_without_state_change() {
    // active=2 で A/B を同時 active にし、A を run-turn へ先に登録してから B を poll する。
    let engine = limited_engine(2, 0);
    // A は複数 slice に分かれる重いスクリプト（1 回の poll で terminal にしない）。
    let heavy = "\
let i = 0\n\
while i < 500\n\
  i = i + 1\n\
end\n";
    let script_a = engine.compile(heavy).unwrap();
    let script_b = engine.compile("let b = 1\n").unwrap();

    let mut ctx_a = ExecutionContext::new();
    let mut handle_a = engine
        .create_execution(&script_a, &mut ctx_a, ExecutionRequest::new())
        .expect("A active");
    let mut ctx_b = ExecutionContext::new();
    let mut handle_b = engine
        .create_execution(&script_b, &mut ctx_b, ExecutionRequest::new())
        .expect("B active");

    // A を小さい slice で poll して run-turn に登録しつつ yield させる（run_turn=[A]、head は A）。
    let small = PollSlice { max_fuel: 16 };
    match handle_a.poll(small).unwrap() {
        PollResult::Yielded {
            reason: YieldReason::SliceFuelExhausted,
            ..
        } => {}
        other => panic!("A は slice yield を期待: {other:?}"),
    }

    // B を poll すると B が run-turn 末尾へ登録され（run_turn=[A,B]）、head でないため
    // SchedulerPreempted を返す。state は元の Created のまま（Finding 4）。
    assert_eq!(handle_b.state(), ExecutionState::Created);
    match handle_b.poll(small).unwrap() {
        PollResult::Yielded {
            reason: YieldReason::SchedulerPreempted,
            ..
        } => {}
        other => panic!("非 head は SchedulerPreempted を期待: {other:?}"),
    }
    assert_eq!(
        handle_b.state(),
        ExecutionState::Created,
        "SchedulerPreempted は state を遷移させない（Finding 4）"
    );

    // pause/resume は SchedulerPreempted を巻き込まず、元の Created の resume_to へ戻る。
    handle_b.pause().expect("pause は成功する");
    assert_eq!(
        handle_b.state(),
        ExecutionState::Paused(PausedState {
            reason: PauseReason::HostRequested,
            resume_to: ResumeState::Created,
        })
    );
    handle_b.resume().expect("resume は成功する");
    assert_eq!(handle_b.state(), ExecutionState::Created);
}

/// pause → resume が元の resume_to（Created / Linked / Ready / Yielded）へ戻る
/// （既存 pause_from_* の補完、§6.2 の pause_resume_returns_to_resume_to）。
#[test]
fn pause_resume_returns_to_resume_to() {
    let engine = Engine::new();

    // Created。
    {
        let script = engine.compile("let x = 1\n").unwrap();
        let mut context = ExecutionContext::new();
        let mut handle = engine
            .create_execution(&script, &mut context, ExecutionRequest::new())
            .expect("admit");
        handle.pause().unwrap();
        handle.resume().unwrap();
        assert_eq!(handle.state(), ExecutionState::Created);
    }

    // Linked（start 入口）。
    {
        let script = engine.compile("let x = 1\n").unwrap();
        let mut context = ExecutionContext::new();
        let mut handle = engine
            .start(&script, &mut context, ExecutionRequest::new())
            .expect("admit");
        handle.pause().unwrap();
        handle.resume().unwrap();
        assert_eq!(handle.state(), ExecutionState::Linked);
    }

    // Yielded(SliceFuelExhausted)。
    {
        let source = "\
let i = 0\n\
while i < 100\n\
  i = i + 1\n\
end\n";
        let script = engine.compile(source).unwrap();
        let mut context = ExecutionContext::new();
        let mut handle = engine
            .create_execution(&script, &mut context, ExecutionRequest::new())
            .expect("admit");
        match handle.poll(PollSlice { max_fuel: 16 }).unwrap() {
            PollResult::Yielded { .. } => {}
            other => panic!("yield を期待: {other:?}"),
        }
        handle.pause().unwrap();
        handle.resume().unwrap();
        assert_eq!(
            handle.state(),
            ExecutionState::Yielded(YieldReason::SliceFuelExhausted)
        );
    }
}

// =============================================================================
// host pending protocol: set_waker / new_with_clock / 非 terminal drop
// （REV-015 Slice 5、設計 §4.5 / §4.6 / §4.8）
// =============================================================================

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tsumugi::{BudgetConfigError, ExecutionWaker, FakeClock, StartError, Wake};

/// wake 回数を数える fake Wake（thread を使わず決定的に検証する）。
struct CountWake {
    count: Arc<AtomicUsize>,
}

impl Wake for CountWake {
    fn wake(&self) {
        self.count.fetch_add(1, Ordering::SeqCst);
    }
}

fn fake_waker() -> (ExecutionWaker, Arc<AtomicUsize>) {
    let count = Arc::new(AtomicUsize::new(0));
    let waker = ExecutionWaker::new(Arc::new(CountWake {
        count: Arc::clone(&count),
    }));
    (waker, count)
}

/// set_waker は Some で置換・None で解除でき、terminal 後は Err(Terminal)（設計 §4.5、AC-4）。
#[test]
fn set_waker_replace_clear_and_terminal_err() {
    let engine = Engine::new();
    let script = engine.compile("let x = 1\n").unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("admit");

    let (w1, _c1) = fake_waker();
    let (w2, _c2) = fake_waker();
    assert_eq!(handle.set_waker(Some(w1)), Ok(()), "初回設定は Ok");
    assert_eq!(handle.set_waker(Some(w2)), Ok(()), "置換は Ok");
    assert_eq!(handle.set_waker(None), Ok(()), "解除は Ok");

    // terminal まで駆動する。
    loop {
        match handle.poll(PollSlice::default()).unwrap() {
            PollResult::Terminal { .. } => break,
            _ => continue,
        }
    }
    // terminal 後は Err(Terminal)。
    let (w3, _c3) = fake_waker();
    assert_eq!(handle.set_waker(Some(w3)), Err(HandleError::Terminal));
}

/// set_waker で登録した waker は、別経路の cancel() で鳴る（cancel waker 連携、設計 §4.5 / §8）。
#[test]
fn set_waker_registers_on_cancellation_token() {
    let engine = Engine::new();
    // 1 文で終わらない、yield する程度のループにして cancel 前に待機 state を作る。
    let source = "let i = 0\nwhile i < 1000\n  i = i + 1\nend\n";
    let script = engine.compile(source).unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, ExecutionRequest::new())
        .expect("admit");

    let (waker, count) = fake_waker();
    handle.set_waker(Some(waker)).expect("set_waker");

    // 1 slice だけ進めて yield 状態にする。
    match handle.poll(PollSlice { max_fuel: 16 }).unwrap() {
        PollResult::Yielded { .. } => {}
        other => panic!("yield を期待: {other:?}"),
    }

    // 別経路の cancel で登録 waker が鳴る（CAS 成功時 1 回）。
    let token = handle.cancellation_token();
    assert!(token.cancel(), "初回 cancel は true");
    assert_eq!(
        count.load(Ordering::SeqCst),
        1,
        "cancel で waker が 1 回鳴る"
    );

    // 次 poll は Cancelled terminal（queue/run いずれでも catch 不能）。
    loop {
        match handle.poll(PollSlice { max_fuel: 16 }).unwrap() {
            PollResult::Terminal { outcome, .. } => {
                assert_eq!(outcome, ExecutionOutcome::Cancelled);
                break;
            }
            _ => continue,
        }
    }
}

/// ExecutionContext::new_with_clock は foreign clock を ConfigError で弾く（設計 §4.6、AC-4）。
///
/// 既定 context（`ExecutionContext::new()`）の budget は legacy 由来で、別 domain の
/// FakeClock（clock_id が一致しない）は foreign clock として拒否される。
#[test]
fn new_with_clock_rejects_foreign_clock() {
    let foreign = Arc::new(FakeClock::new());
    // legacy budget の deadline domain と FakeClock の domain は一致しないため ForeignClock。
    // ExecutionContext は Debug 非実装なので、Err であることと StartError 内容を分けて確認する。
    match ExecutionContext::new_with_clock(foreign) {
        Ok(_) => panic!("foreign clock は new_with_clock で弾かれるべき"),
        Err(error) => assert_eq!(
            error,
            StartError::Config(BudgetConfigError::ForeignClock),
            "foreign clock は ConfigError::ForeignClock で拒否される"
        ),
    }
}

/// 非 terminal の handle を drop すると cancel が linearize され、rollback が blocking なしで
/// 完了する（設計 §4.8、AC-5 の smoke）。drop 後も同じ context の cancel 済み状態を観測できる。
/// language-state の rollback は `src/engine.rs` の単体テスト `her_at_03_*` が binding を直接読んで
/// 確かめる（fix-handle-execution-rollback）。
#[test]
fn nonterminal_drop_cancels_and_rolls_back_without_blocking() {
    let engine = Engine::new();
    let source = "let i = 0\nwhile i < 1000\n  i = i + 1\nend\n";
    let script = engine.compile(source).unwrap();
    let mut context = ExecutionContext::new();

    // drop 後に観測するため cancel token を先に取り出す。
    let token = {
        let mut handle = engine
            .create_execution(&script, &mut context, ExecutionRequest::new())
            .expect("admit");
        let token = handle.cancellation_token();
        // 待機 state（yield）まで進める。
        match handle.poll(PollSlice { max_fuel: 16 }).unwrap() {
            PollResult::Yielded { .. } => {}
            other => panic!("yield を期待: {other:?}"),
        }
        assert!(!token.is_cancelled(), "drop 前は未 cancel");
        token
        // ここで handle が drop される（非 terminal）。
    };
    // drop が cancel を linearize した（§4.8 step 1）。blocking せずに戻っている。
    assert!(
        token.is_cancelled(),
        "非 terminal drop で cancel が linearize される"
    );
}

// =============================================================================
// REV-015 Slice 5 FEAT-003: §15.3 state·race（cooperative host-call を含む）
// =============================================================================

use std::sync::Mutex;
use tsumugi::{
    CapabilitySet, CooperativeHostFunction, HostCallCompleter, HostCallPoll, HostCallTicket,
    HostFunctionDescriptor, HostFunctionId, HostFunctionRegistry, Value,
};

// cooperative host call は `Value`（`!Send`）を返すため completer<Value> は !Send。作成 thread の
// thread_local へ stash して、テスト（同一 thread）が complete する（設計 §9.1 / §6.1）。
thread_local! {
    static COMPLETERS: std::cell::RefCell<Vec<HostCallCompleter<Value>>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// cooperative adapter が観測可能な副作用（§15.3 irreversible host effect）を記録する。
    static HOST_EFFECTS: std::cell::RefCell<Vec<i64>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn take_completer() -> Option<HostCallCompleter<Value>> {
    COMPLETERS.with(|c| c.borrow_mut().pop())
}

fn host_fn_id(n: u128) -> HostFunctionId {
    HostFunctionId::new(std::num::NonZeroU128::new(n).unwrap())
}

/// テスト駆動の cooperative adapter（Send + Sync。completer は thread_local 経由）。
struct FakeCoop {
    descriptor: HostFunctionDescriptor,
    /// `Some(n)` なら `Ready(Ok(Int(n)))`、`None` なら `Pending`。
    ready_int: Mutex<Option<i64>>,
    /// start で記録する副作用（HOST_EFFECTS へ push する値）。rollback 不能の host effect 観測用。
    effect: Mutex<Option<i64>>,
    next_id: std::sync::atomic::AtomicUsize,
}

impl FakeCoop {
    fn new(id: u128, name: &str) -> Arc<Self> {
        Arc::new(Self {
            descriptor: HostFunctionDescriptor {
                id: host_fn_id(id),
                name: name.to_string(),
                arity: tsumugi::HostArity::Exact(0),
                cost: tsumugi::HostCost::default(),
                argument_audit: Vec::new(),
                result_audit: tsumugi::AuditValuePolicy::Omit,
                may_block: true,
            },
            ready_int: Mutex::new(None),
            effect: Mutex::new(None),
            next_id: std::sync::atomic::AtomicUsize::new(1),
        })
    }
}

impl CooperativeHostFunction for FakeCoop {
    fn descriptor(&self) -> &HostFunctionDescriptor {
        &self.descriptor
    }

    fn start(
        &self,
        _context: &mut tsumugi::CapabilityCallContext<'_>,
        _arguments: &[Value],
    ) -> HostCallPoll<Value> {
        // 観測可能な副作用（host effect）を記録する。rollback で消えないことを後で確認する。
        if let Some(e) = *self.effect.lock().unwrap() {
            HOST_EFFECTS.with(|v| v.borrow_mut().push(e));
        }
        if let Some(n) = self.ready_int.lock().unwrap().take() {
            return HostCallPoll::Ready(Ok(Value::Int(n)));
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst) as u64;
        let (ticket, completer): (HostCallTicket<Value>, HostCallCompleter<Value>) =
            tsumugi::new_ticket::<Value>(id);
        COMPLETERS.with(|c| c.borrow_mut().push(completer));
        HostCallPoll::Pending(ticket)
    }
}

fn coop_ctx(id: u128, adapter: Arc<dyn CooperativeHostFunction>) -> ExecutionContext {
    let registry = HostFunctionRegistry::builder()
        .register_cooperative(adapter)
        .expect("register")
        .build()
        .expect("build");
    let caps = CapabilitySet::builder()
        .grant_host_function(host_fn_id(id))
        .expect("grant")
        .build();
    let mut ctx = ExecutionContext::new();
    ctx.set_host_registry(Arc::new(registry));
    ctx.set_capabilities(caps);
    ctx
}

/// 各非 terminal state（Ready / Yielded(SliceFuel) / HostCallPending / Paused）から cancel でき、
/// terminal event は 1 回だけ（2 回目 poll は HandleError::Terminal）（§15.3、AC-7）。
#[test]
fn cancel_from_each_nonterminal_state_single_terminal() {
    let engine = Engine::new();

    // --- HostCallPending から cancel ---
    {
        let adapter = FakeCoop::new(1, "h");
        let script = engine.compile("let x = h()\n").unwrap();
        let mut ctx = coop_ctx(1, adapter);
        let mut handle = engine
            .create_execution(&script, &mut ctx, ExecutionRequest::new())
            .expect("active");
        // HostCallPending へ。
        match handle.poll(PollSlice::default()).unwrap() {
            PollResult::Yielded {
                reason: YieldReason::HostCallPending { .. },
                ..
            } => {}
            other => panic!("HostCallPending を期待: {other:?}"),
        }
        handle.cancellation_token().cancel();
        match handle.poll(PollSlice::default()).unwrap() {
            PollResult::Terminal { outcome, .. } => {
                assert_eq!(outcome, ExecutionOutcome::Cancelled)
            }
            other => panic!("Cancelled を期待: {other:?}"),
        }
        // terminal event は 1 回だけ: 2 回目 poll は HandleError::Terminal。
        assert_eq!(
            handle.poll(PollSlice::default()),
            Err(HandleError::Terminal)
        );
    }

    // --- Yielded(SliceFuel) から cancel ---
    {
        let script = engine
            .compile("let i = 0\nwhile i < 1000\n  i = i + 1\nend\n")
            .unwrap();
        let mut ctx = ExecutionContext::new();
        let mut handle = engine
            .create_execution(&script, &mut ctx, ExecutionRequest::new())
            .expect("active");
        match handle.poll(PollSlice { max_fuel: 16 }).unwrap() {
            PollResult::Yielded {
                reason: YieldReason::SliceFuelExhausted,
                ..
            } => {}
            other => panic!("SliceFuelExhausted を期待: {other:?}"),
        }
        handle.cancellation_token().cancel();
        loop {
            match handle.poll(PollSlice { max_fuel: 16 }).unwrap() {
                PollResult::Terminal { outcome, .. } => {
                    assert_eq!(outcome, ExecutionOutcome::Cancelled);
                    break;
                }
                _ => continue,
            }
        }
        assert_eq!(
            handle.poll(PollSlice { max_fuel: 16 }),
            Err(HandleError::Terminal)
        );
    }

    // --- Paused から cancel ---
    {
        let script = engine.compile("let a = 1\n").unwrap();
        let mut ctx = ExecutionContext::new();
        let mut handle = engine
            .create_execution(&script, &mut ctx, ExecutionRequest::new())
            .expect("active");
        handle.pause().expect("pause");
        handle.cancellation_token().cancel();
        // Paused では poll できない。resume してから poll すると Cancelled。
        handle.resume().expect("resume");
        loop {
            match handle.poll(PollSlice::default()).unwrap() {
                PollResult::Terminal { outcome, .. } => {
                    assert_eq!(outcome, ExecutionOutcome::Cancelled);
                    break;
                }
                _ => continue,
            }
        }
    }
}

/// host response 対 cancel の linearization（§15.3、AC-7）: HostCallPending の poll は
/// cancel checkpoint を try_take より先に評価するため、complete 済みでも cancel 済みなら
/// cancel が勝ち、格納/遅着 response は破棄される（§4.6 Finding 8）。
#[test]
fn host_response_vs_cancel_linearization() {
    let engine = Engine::new();

    // (a) complete してから cancel → cancel が勝つ（response は破棄）。
    {
        let adapter = FakeCoop::new(1, "h");
        let script = engine.compile("let x = h()\n").unwrap();
        let mut ctx = coop_ctx(1, adapter);
        let mut handle = engine
            .create_execution(&script, &mut ctx, ExecutionRequest::new())
            .expect("active");
        let _ = handle.poll(PollSlice::default()).unwrap(); // HostCallPending
        let completer = take_completer().expect("completer");
        completer.complete(Ok(Value::Int(7)));
        handle.cancellation_token().cancel();
        match handle.poll(PollSlice::default()).unwrap() {
            PollResult::Terminal { outcome, .. } => {
                assert_eq!(
                    outcome,
                    ExecutionOutcome::Cancelled,
                    "cancel が response より先に観測される（§4.6）"
                );
            }
            other => panic!("Cancelled を期待: {other:?}"),
        }
    }

    // (b) cancel せず complete のみ → response で resume して完了する。
    {
        let adapter = FakeCoop::new(2, "h2");
        let script = engine.compile("let x = h2()\n").unwrap();
        let mut ctx = coop_ctx(2, adapter);
        let mut handle = engine
            .create_execution(&script, &mut ctx, ExecutionRequest::new())
            .expect("active");
        let _ = handle.poll(PollSlice::default()).unwrap();
        let completer = take_completer().expect("completer");
        completer.complete(Ok(Value::Int(9)));
        let outcome = loop {
            match handle.poll(PollSlice::default()).unwrap() {
                PollResult::Terminal { outcome, .. } => break outcome,
                _ => continue,
            }
        };
        assert_eq!(outcome, ExecutionOutcome::Completed);
    }
}

/// poll / pause / resume は HostCallPending からの terminal 後に拒否される（§15.3）。
#[test]
fn poll_pause_resume_rejected_after_terminal_host_pending() {
    let engine = Engine::new();
    let adapter = FakeCoop::new(1, "h");
    let script = engine.compile("let x = h()\n").unwrap();
    let mut ctx = coop_ctx(1, adapter);
    let mut handle = engine
        .create_execution(&script, &mut ctx, ExecutionRequest::new())
        .expect("active");
    let _ = handle.poll(PollSlice::default()).unwrap(); // HostCallPending
    let completer = take_completer().expect("completer");
    completer.complete(Ok(Value::Int(1)));
    loop {
        match handle.poll(PollSlice::default()).unwrap() {
            PollResult::Terminal { .. } => break,
            _ => continue,
        }
    }
    // terminal 後は poll / pause / resume すべて拒否。
    assert_eq!(
        handle.poll(PollSlice::default()),
        Err(HandleError::Terminal)
    );
    assert_eq!(handle.pause(), Err(HandleError::Terminal));
    assert_eq!(handle.resume(), Err(HandleError::Terminal));
}

/// host-call pending を跨いで pause/resume しても continuation（binding）が保たれる（§15.3）。
#[test]
fn yield_pause_resume_preserve_continuation_host_pending() {
    let engine = Engine::new();
    let adapter = FakeCoop::new(1, "h");
    // host-call の結果を変数へ束縛し、後続で参照する。
    let script = engine.compile("let x = h()\nlet y = x + 1\n").unwrap();
    let mut ctx = coop_ctx(1, adapter);
    let mut handle = engine
        .create_execution(&script, &mut ctx, ExecutionRequest::new())
        .expect("active");

    // HostCallPending へ。
    match handle.poll(PollSlice::default()).unwrap() {
        PollResult::Yielded {
            reason: YieldReason::HostCallPending { .. },
            ..
        } => {}
        other => panic!("HostCallPending を期待: {other:?}"),
    }
    // host 待ち中に pause → resume（continuation は保たれる）。
    handle.pause().expect("pause");
    handle.resume().expect("resume");
    // 結果を注入して resume → 完了。x=42 が束縛され y=43 まで到達する。
    let completer = take_completer().expect("completer");
    completer.complete(Ok(Value::Int(42)));
    let outcome = loop {
        match handle.poll(PollSlice::default()).unwrap() {
            PollResult::Terminal { outcome, .. } => break outcome,
            _ => continue,
        }
    };
    assert_eq!(outcome, ExecutionOutcome::Completed);
}

/// 未完了 terminal（cancel）で session が畳まれ、host-call pending を含む continuation が
/// 破棄される（§15.3、§4.6/§4.8 の abort_session 経路）。cancel 後は handle が terminal で、
/// 以後の poll が拒否されることで「未完了のまま畳まれた」ことを固定する。
#[test]
fn rollback_on_noncompleted_terminal_host_pending() {
    let engine = Engine::new();
    let adapter = FakeCoop::new(1, "h");
    let script = engine.compile("let x = h()\nlet y = x + 1\n").unwrap();
    let mut ctx = coop_ctx(1, adapter);
    let mut handle = engine
        .create_execution(&script, &mut ctx, ExecutionRequest::new())
        .expect("active");
    // HostCallPending（begin_execution 済み・session 有り）へ。
    match handle.poll(PollSlice::default()).unwrap() {
        PollResult::Yielded {
            reason: YieldReason::HostCallPending { .. },
            ..
        } => {}
        other => panic!("HostCallPending を期待: {other:?}"),
    }
    // cancel → abort_session が session を rollback し continuation（frame stack）を破棄する。
    handle.cancellation_token().cancel();
    match handle.poll(PollSlice::default()).unwrap() {
        PollResult::Terminal { outcome, .. } => assert_eq!(outcome, ExecutionOutcome::Cancelled),
        other => panic!("Cancelled を期待: {other:?}"),
    }
    // 未完了のまま畳まれた: 以後の poll は拒否され、継続は残らない（terminal 1 回だけ）。
    assert_eq!(
        handle.poll(PollSlice::default()),
        Err(HandleError::Terminal)
    );
}

/// cooperative adapter が出した観測可能な host effect は、cancel で language-state が rollback
/// されても消えずに残る（§15.3、Finding N3）。
#[test]
fn irreversible_host_effect_persists_after_rollback() {
    HOST_EFFECTS.with(|v| v.borrow_mut().clear());
    let engine = Engine::new();
    let adapter = FakeCoop::new(1, "h");
    *adapter.effect.lock().unwrap() = Some(99); // start で HOST_EFFECTS へ 99 を push。
    let script = engine.compile("let x = h()\n").unwrap();
    let mut ctx = coop_ctx(1, adapter);
    {
        let mut handle = engine
            .create_execution(&script, &mut ctx, ExecutionRequest::new())
            .expect("active");
        // start が呼ばれ host effect が記録される（Pending）。
        let _ = handle.poll(PollSlice::default()).unwrap();
        // cancel で terminal（language-state は rollback される）。
        handle.cancellation_token().cancel();
        loop {
            match handle.poll(PollSlice::default()).unwrap() {
                PollResult::Terminal { .. } => break,
                _ => continue,
            }
        }
    }
    // host effect（外部作用）は rollback で消えない。
    HOST_EFFECTS.with(|v| {
        assert_eq!(
            v.borrow().as_slice(),
            &[99],
            "既に出た host effect は abort_session の rollback で消えない（§4.8 step3）"
        );
    });
}

/// host-call pending の非 terminal handle を drop すると cancel linearize + ticket detach +
/// rollback が blocking なしで完了する（§15.3、§4.8）。
#[test]
fn nonterminal_drop_rolls_back_and_closes_without_blocking_host_pending() {
    let engine = Engine::new();
    let adapter = FakeCoop::new(1, "h");
    let script = engine.compile("let x = h()\n").unwrap();
    let mut ctx = coop_ctx(1, adapter);
    let token = {
        let mut handle = engine
            .create_execution(&script, &mut ctx, ExecutionRequest::new())
            .expect("active");
        let token = handle.cancellation_token();
        let _ = handle.poll(PollSlice::default()).unwrap(); // HostCallPending
        assert!(!token.is_cancelled(), "drop 前は未 cancel");
        token
        // handle drop（非 terminal・host 待ち）。
    };
    // drop が cancel を linearize し、ticket を detach、rollback した（blocking なし）。
    assert!(token.is_cancelled(), "host 待ち drop で cancel linearize");
    // drop 後に遅着 complete しても何も起きない（ticket detach 済み）。
    if let Some(completer) = take_completer() {
        completer.complete(Ok(Value::Int(0)));
    }
}

/// REV-015 最終形移行 Slice 1: embedding Engine API で、request が必須所有する standard budget
/// （30s deadline + §3.1 標準上限）を持って import なし script を実行すると Completed になる
/// （EMB-AT-21 の成功側）。公開 API だけで有限 budget 経路を組めることを integration で固定する。
///
/// 決定的な deadline 到達は FakeClock を進める embedding ユニットで担保済みなので、ここでは
/// deadline 未達の成功側だけを置く（SystemMonotonicClock の 30s は実時間なので踏ませない）。
#[test]
fn embedding_standard_budget_request_completes_import_less_script() {
    use std::sync::Arc;
    use tsumugi::{
        BudgetConfig, CapabilitySet, EmbeddingContext, EmbeddingEngine, EmbeddingOutcome,
        EmbeddingRequest, ExecutionId, LinkRequest, MonotonicClock, Source, SourceId,
        SystemMonotonicClock, embedding::CompileOptions,
    };

    let engine = EmbeddingEngine::builder()
        .audit_sink(std::sync::Arc::new(tsumugi::SyncAuditSink::new()))
        .build()
        .expect("既定 backend の Engine build は失敗しない");
    let source_id = SourceId::new("m").expect("valid source id");
    let script = engine
        .compile(
            Source::new(source_id, "let a = 1\nlet b = a + 2\n"),
            &CompileOptions {
                retain_source: true,
                ..CompileOptions::default()
            },
        )
        .expect("import なし script の compile は成功する");
    // C6-c: LinkRequest は 3 引数化。import なし root は empty capabilities + standard budget で link
    // できる（resolver を呼ばず空 graph）。
    let link_clock = SystemMonotonicClock::new();
    let link_budget = BudgetConfig::standard(&link_clock).expect("standard budget");
    let link_request = LinkRequest::new(
        ExecutionId::new(1u128.try_into().expect("nonzero")),
        CapabilitySet::empty(),
        link_budget,
    );
    let linked = engine
        .link(&script, link_request)
        .expect("import なし root は link できる");

    let mut context = EmbeddingContext::new(&engine);

    // 単一 clock を standard budget の deadline 生成と request 注入で共有する（CLI の option B
    // と同じ構成）。clock_id が一致するため ForeignClock にならない。
    let clock: Arc<dyn MonotonicClock> = Arc::new(SystemMonotonicClock::new());
    let budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
    let request = EmbeddingRequest::new(budget, Arc::clone(&clock))
        .expect("standard budget は自身を生成した clock と同 domain なので検証を通る")
        .with_execution_id(tsumugi::ExecutionId::new(std::num::NonZeroU128::MIN));

    assert!(matches!(
        engine.run(&linked, &mut context, request),
        EmbeddingOutcome::Completed { .. }
    ));
}

// =============================================================================
// tree-expr-continuation-e1（実行制御仕様 §14「tree-expr-continuation-e1 実装スライス」）
//
// 文レベルのユーザー関数呼び出しを driver 上で実行し、関数本体の文/反復境界で yield/resume
// する。強制 yield フック（テスト専用、`unstable-bytecode` 限定）で全 yield 可能点を跨いだ
// poll 経路の結果が、yield しない同期実行と一致することを固定する。
// =============================================================================

#[cfg(feature = "unstable-bytecode")]
mod tree_expr_continuation_e1 {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use tsumugi::embedding::CompileOptions;
    use tsumugi::{
        AdapterError, AuditEvent, AuditSink, AuditedOutcome, BudgetConfig, CapabilitySet,
        EmbeddingContext, EmbeddingEngine, EmbeddingOutcome, EmbeddingRequest, Engine,
        ExecutionContext, ExecutionId, ExecutionRequest, FakeClock, InMemoryAuditSink, LinkRequest,
        MonotonicClock, PollResult, PollSlice, Source, SourceId,
    };

    /// stdout を buffer へ写す capturing な Output。
    struct Capture(Arc<Mutex<Vec<u8>>>);

    impl tsumugi::Output for Capture {
        fn policy_id(&self) -> std::num::NonZeroU128 {
            std::num::NonZeroU128::new(1).expect("non-zero")
        }
        fn write_all(&self, bytes: &[u8]) -> Result<(), AdapterError> {
            self.0.lock().expect("lock").extend_from_slice(bytes);
            Ok(())
        }
        fn flush(&self) -> Result<(), AdapterError> {
            Ok(())
        }
    }

    fn stdout_caps() -> (CapabilitySet, Arc<Mutex<Vec<u8>>>) {
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let caps = CapabilitySet::builder()
            .stdout(Arc::new(Capture(Arc::clone(&buffer))))
            .expect("stdout grant")
            .build();
        (caps, buffer)
    }

    /// 比較する実行どうしで同じ clock（clock_id）を使い、ExecutionStarted の budget を揃える。
    fn shared_clock() -> Arc<dyn MonotonicClock> {
        thread_local! {
            static CLOCK: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
        }
        CLOCK.with(Arc::clone)
    }

    fn request(caps: CapabilitySet) -> EmbeddingRequest {
        let clock = shared_clock();
        let budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
        EmbeddingRequest::new(budget, clock)
            .expect("standard budget は同 domain")
            .with_execution_id(ExecutionId::new(7u128.try_into().expect("nonzero")))
            .with_capabilities(caps)
    }

    fn link(engine: &EmbeddingEngine, text: &str) -> tsumugi::LinkedScript {
        let script = engine
            .compile(
                Source::new(SourceId::new("m").expect("source id"), text),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .expect("compile");
        let budget = BudgetConfig::standard(shared_clock().as_ref()).expect("standard budget");
        let link_request = LinkRequest::new(
            ExecutionId::new(7u128.try_into().expect("nonzero")),
            CapabilitySet::empty(),
            budget,
        );
        engine.link(&script, link_request).expect("link")
    }

    /// 監査付き実行 1 回の観測値。
    #[derive(Debug, PartialEq)]
    struct Observed {
        outcome: EmbeddingOutcome,
        stdout: String,
        /// `Yielded` / `Resumed` / `BudgetCharged` 以外の audit event 列。
        events: Vec<AuditEvent>,
        /// `BudgetCharged` を (resource, reason) ごとに集計した (committed, released, 回数)。
        /// yield 境界ごとに flush されるため、列ではなく合計で比べる（§8 規則7）。
        charges: BTreeMap<String, (u64, u64, u64)>,
    }

    /// 監査付き `Engine::run` 経路で 1 回実行する。`forced` なら強制 yield フックを有効にする。
    /// 戻り値の 2 つ目は Yielded の回数。
    fn run_audited(text: &str, forced: bool) -> (Observed, usize) {
        let sink = Arc::new(InMemoryAuditSink::new());
        let engine = EmbeddingEngine::builder()
            .audit_sink(sink.clone() as Arc<dyn AuditSink>)
            .build()
            .expect("build");
        let linked = link(&engine, text);
        let mut ctx = EmbeddingContext::new(&engine);
        ctx.force_yield_at_every_boundary_for_test(forced);
        let (caps, buffer) = stdout_caps();
        let outcome = match engine.run_audited(&linked, &mut ctx, request(caps)) {
            AuditedOutcome::Outcome(outcome) => *outcome,
            other => panic!("監査は成立する: {other:?}"),
        };
        let mut events = Vec::new();
        let mut charges = BTreeMap::new();
        let mut yields = 0;
        for envelope in sink.snapshot() {
            match envelope.event {
                AuditEvent::Yielded { .. } => yields += 1,
                AuditEvent::Resumed { .. } => {}
                AuditEvent::BudgetCharged {
                    resource,
                    reason,
                    committed_delta,
                    released_delta,
                    charge_count,
                    ..
                } => {
                    let entry = charges
                        .entry(format!("{resource:?}/{reason:?}"))
                        .or_insert((0, 0, 0));
                    entry.0 += committed_delta;
                    entry.1 += released_delta;
                    entry.2 += charge_count;
                }
                other => events.push(other),
            }
        }
        let stdout = String::from_utf8(buffer.lock().expect("lock").clone()).expect("utf-8");
        let observed = Observed {
            outcome,
            stdout,
            events,
            charges,
        };
        (observed, yields)
    }

    /// 記録を残さない sink の `Engine::run` で実行し、(outcome, stdout) を返す（audit-sink-required までは
    /// sink 無しの run_guarded 経路だった）。
    fn run_plain(text: &str, forced: bool) -> (EmbeddingOutcome, String) {
        let engine = EmbeddingEngine::builder()
            .audit_sink(std::sync::Arc::new(tsumugi::SyncAuditSink::new()))
            .build()
            .expect("build");
        let linked = link(&engine, text);
        let mut ctx = EmbeddingContext::new(&engine);
        ctx.force_yield_at_every_boundary_for_test(forced);
        let (caps, buffer) = stdout_caps();
        let outcome = engine.run(&linked, &mut ctx, request(caps));
        let stdout = String::from_utf8(buffer.lock().expect("lock").clone()).expect("utf-8");
        (outcome, stdout)
    }

    /// Rust 再帰の同期経路（`Evaluator::run`、`can_yield = false`）で実行し、
    /// (結果, stdout, committed fuel) を返す。
    fn run_recursive(text: &str) -> (Result<(), tsumugi::error::TsumugiError>, String, u64) {
        let text = text.to_string();
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let program =
                    tsumugi::parser::Parser::new(tsumugi::lexer::Lexer::new(&text).tokenize())
                        .parse()
                        .expect("parse");
                let (caps, buffer) = stdout_caps();
                let mut evaluator = tsumugi::eval::Evaluator::new();
                evaluator.set_capabilities(caps);
                let result = evaluator.run(&program, text.len() as u64);
                let stdout =
                    String::from_utf8(buffer.lock().expect("lock").clone()).expect("utf-8");
                (result, stdout, evaluator.budget_usage().committed.fuel)
            })
            .expect("spawn")
            .join()
            .expect("join")
    }

    /// 強制 yield の poll 経路が同期実行と一致することを検査し、強制側の Yielded 回数を返す。
    fn assert_matches_sync(text: &str) -> usize {
        let (forced, yields) = run_audited(text, true);
        let (plain, _) = run_audited(text, false);
        assert_eq!(
            forced, plain,
            "監査付き: 強制 yield と同期実行が食い違う\n{text}"
        );
        assert_eq!(run_plain(text, true), run_plain(text, false), "{text}");

        // Rust 再帰の同期経路とも stdout・terminal 種別・エラー行と trace・fuel が一致する。
        let (result, stdout, fuel) = run_recursive(text);
        assert_eq!(forced.stdout, stdout, "{text}");
        match (&forced.outcome, &result) {
            (EmbeddingOutcome::Completed { usage }, Ok(())) => {
                assert_eq!(usage.committed.fuel, fuel, "{text}");
            }
            (EmbeddingOutcome::RuntimeError { error, usage }, Err(e)) => {
                assert_eq!(error.line, Some(e.line() as u32), "{text}");
                assert_eq!(error.safe_message, e.message(), "{text}");
                let tsumugi::error::TsumugiError::Runtime { trace, .. } = e else {
                    panic!("runtime error を期待: {e:?}");
                };
                let trace: Vec<(String, Option<u32>)> = trace
                    .iter()
                    .map(|frame| (frame.name.clone(), Some(frame.line as u32)))
                    .collect();
                let observed: Vec<(String, Option<u32>)> = error
                    .trace
                    .iter()
                    .map(|frame| (frame.function.clone(), frame.line))
                    .collect();
                assert_eq!(observed, trace, "{text}");
                assert_eq!(usage.committed.fuel, fuel, "{text}");
            }
            other => panic!("terminal 種別が食い違う: {other:?}\n{text}"),
        }
        yields
    }

    /// TEC-AT-01（e1 分）: 4 つの値の位置・入れ子の文レベル呼び出し・関数本体のループ・再帰を
    /// 跨いで全境界で yield しても、同期実行と stdout・fuel・terminal・audit event 列が一致する。
    #[test]
    fn tec_at_01_statement_level_calls_match_sync_path() {
        let text = "\
fn add(a, b)
  return a + b
end
fn count(n)
  let i = 0
  let acc = 0
  while i < n
    acc = add(acc, i)
    i = i + 1
  end
  for x in [1, 2, 3]
    print(x)
  end
  return acc
end
fn fact(n)
  if n <= 1
    return 1
  end
  let r = fact(n - 1)
  return n * r
end
fn noret(x)
  print(x)
end
fn tail(n)
  if n == 0
    return \"done\"
  end
  return tail(n - 1)
end
let total = count(10)
print(total)
total = count(5)
print(total)
noret(3)
let nothing = noret(4)
print(nothing)
let f = fact(6)
print(f)
let t = tail(40)
print(t)
let twice = fn(a) a * 2 end
let d = twice(21)
print(d)
";
        let yields = assert_matches_sync(text);
        assert!(yields > 100, "関数本体の境界でも yield している: {yields}");
    }

    /// TEC-AT-01（e1 分）の終了経路: callee 内エラーを呼び出し元の try が捕捉する・未捕捉で
    /// terminal・関数内の break / continue がループ外エラー・受け渡し（再代入）の失敗。
    #[test]
    fn tec_at_01_exit_paths_match_sync_path() {
        let cases = [
            "fn boom(n)\n  let i = 0\n  while i < 3\n    i = i + 1\n  end\n  return n / 0\nend\n\
             fn wrapper()\n  try\n    let v = boom(1)\n    print(\"unreachable\")\n  catch e\n    print(e[\"type\"])\n  end\n  return 7\nend\n\
             let w = wrapper()\nprint(w)\n",
            "fn inner()\n  let x = missing\nend\nfn outer()\n  inner()\nend\nprint(1)\nouter()\n",
            "fn brk()\n  print(1)\n  break\nend\nbrk()\n",
            "fn cnt()\n  continue\nend\ntry\n  cnt()\ncatch e\n  print(e[\"type\"])\nend\n",
            "fn one()\n  return 1\nend\ntry\n  undefined_target = one()\ncatch e\n  print(e[\"type\"])\nend\nundefined_target = one()\n",
        ];
        for text in cases {
            assert_matches_sync(text);
        }
    }

    /// TEC-AT-04（e1 分）: poll 経路で `return f(n - 1)` 形の深い再帰が、同期経路と同じ
    /// `call_depth_limit`（同じ行・同じ trace）で止まる。
    #[test]
    fn tec_at_04_deep_recursion_hits_same_depth_limit() {
        let text = "fn down(n)\n  return down(n - 1)\nend\ndown(1000)\n";
        assert_matches_sync(text);
        let (forced, _) = run_audited(text, true);
        match forced.outcome {
            EmbeddingOutcome::RuntimeError { error, .. } => {
                assert!(error.safe_message.contains("128"), "{error:?}");
                assert_eq!(error.line, Some(2));
            }
            other => panic!("call_depth_limit を期待: {other:?}"),
        }
    }

    /// TEC-AT-05（e1 分）: 関数本体の途中の yield を跨いでも submission journal が保持され、
    /// terminal でだけ commit / rollback される。
    #[test]
    fn tec_at_05_transaction_spans_yields_inside_function_body() {
        let engine = EmbeddingEngine::builder()
            .audit_sink(std::sync::Arc::new(tsumugi::SyncAuditSink::new()))
            .build()
            .expect("build");
        let mut ctx = EmbeddingContext::new(&engine);
        ctx.force_yield_at_every_boundary_for_test(true);
        let run = |ctx: &mut EmbeddingContext, text: &str| {
            let linked = link(&engine, text);
            engine.run(&linked, ctx, request(CapabilitySet::empty()))
        };
        let body = "fn work()\n  let i = 0\n  while i < 5\n    i = i + 1\n  end\n  return i\nend\n";

        // 成功: 関数本体の途中で何度も yield しても、terminal で commit される。
        let ok = format!("let marker = 1\n{body}let got = work()\n");
        assert!(matches!(
            run(&mut ctx, &ok),
            EmbeddingOutcome::Completed { .. }
        ));
        assert!(matches!(
            run(&mut ctx, "let probe = marker + got\n"),
            EmbeddingOutcome::Completed { .. }
        ));

        // 失敗: 関数本体の途中の yield の後で未捕捉エラーになると、yield より前の束縛も rollback。
        let bad = format!(
            "let later = 2\n{body}fn fail()\n  let n = work()\n  let x = missing\nend\nfail()\n"
        );
        assert!(matches!(
            run(&mut ctx, &bad),
            EmbeddingOutcome::RuntimeError { .. }
        ));
        assert!(matches!(
            run(&mut ctx, "let probe = later\n"),
            EmbeddingOutcome::RuntimeError { .. }
        ));
        assert!(matches!(
            run(&mut ctx, "let probe = marker\n"),
            EmbeddingOutcome::Completed { .. }
        ));
    }

    /// TEC-AT-05（e1 分、REPL transaction）: REPL 経路（`link` → `run_for_repl`）の
    /// submission でも、関数本体の途中の yield を跨いで journal が保持され、成功した submission は
    /// commit、未捕捉エラーで終わった submission は submission 開始時点へ rollback される。
    #[test]
    fn tec_at_05_repl_transaction_spans_yields_inside_function_body() {
        let engine = EmbeddingEngine::builder()
            .audit_sink(std::sync::Arc::new(tsumugi::SyncAuditSink::new()))
            .build()
            .expect("build");
        let mut ctx = EmbeddingContext::new(&engine);
        ctx.force_yield_at_every_boundary_for_test(true);
        let submit = |ctx: &mut EmbeddingContext, text: &str| {
            let script = engine
                .compile(
                    Source::new(SourceId::new("repl").expect("source id"), text),
                    &CompileOptions {
                        retain_source: true,
                        ..CompileOptions::default()
                    },
                )
                .expect("compile");
            let budget = BudgetConfig::standard(shared_clock().as_ref()).expect("budget");
            let link_request = LinkRequest::new(
                ExecutionId::new(7u128.try_into().expect("nonzero")),
                CapabilitySet::empty(),
                budget,
            );
            let linked = engine.link(&script, link_request).expect("link");
            engine.run_for_repl(&linked, ctx, request(CapabilitySet::empty()))
        };
        let body = "fn work()\n  let i = 0\n  while i < 5\n    i = i + 1\n  end\n  return i\nend\n";

        // 成功 submission: 関数本体の途中で yield を挟んでも commit され、次の submission から見える。
        let ok = format!("let marker = 1\n{body}let got = work()\n");
        assert!(matches!(
            submit(&mut ctx, &ok),
            EmbeddingOutcome::Completed { .. }
        ));
        assert!(matches!(
            submit(&mut ctx, "let probe = marker + got\n"),
            EmbeddingOutcome::Completed { .. }
        ));

        // 失敗 submission: 関数本体の途中の yield の後の未捕捉エラーで、その submission の束縛は
        // すべて rollback される。前の submission の commit は残る。
        let bad = "let later = 2\nfn fail()\n  let n = work()\n  let x = missing\nend\nfail()\n";
        assert!(matches!(
            submit(&mut ctx, bad),
            EmbeddingOutcome::RuntimeError { .. }
        ));
        assert!(matches!(
            submit(&mut ctx, "let probe = later\n"),
            EmbeddingOutcome::RuntimeError { .. }
        ));
        assert!(matches!(
            submit(&mut ctx, "let probe = fail\n"),
            EmbeddingOutcome::RuntimeError { .. }
        ));
        assert!(matches!(
            submit(&mut ctx, "let probe = marker + got + work()\n"),
            EmbeddingOutcome::Completed { .. }
        ));
    }

    /// TEC-AT-06（e1 分）: 文レベルで呼んだ関数の本体にループを持つ script を最小 slice
    /// （16）で実行したとき、1 poll の実行 fuel が「slice + 区間内の bulk builtin 1 回分の単独
    /// 実測 fuel」以内（式起因の超過は現行課金で 0）。e1 以前は関数呼び出し全体が 1 poll で
    /// 実行されていた。
    #[test]
    fn tec_at_06_poll_fuel_is_bounded_inside_function_body() {
        let list = (0..40)
            .rev()
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let prelude = format!("let xs = [{list}]\n");
        let engine = Engine::new();
        let total_fuel = |text: &str| {
            let script = engine.compile(text).expect("compile");
            let mut ctx = ExecutionContext::new();
            let mut handle = engine
                .create_execution(&script, &mut ctx, ExecutionRequest::new())
                .expect("admit");
            match handle.poll(PollSlice { max_fuel: u64::MAX }).expect("poll") {
                PollResult::Terminal { usage, .. } => usage.committed.fuel,
                other => panic!("terminal を期待: {other:?}"),
            }
        };
        let bulk = total_fuel(&format!("{prelude}let s = sort(xs)\n")) - total_fuel(&prelude);
        assert!(bulk >= 40, "sort 1 回分は要素数以上: {bulk}");

        let text = format!(
            "{prelude}fn work(n, xs)\n  let s = sort(xs)\n  let i = 0\n  while i < n\n    i = i + 1\n  end\n  return i\nend\nlet r = work(300, xs)\n"
        );
        let script = engine.compile(&text).expect("compile");
        let mut ctx = ExecutionContext::new();
        let mut handle = engine
            .create_execution(&script, &mut ctx, ExecutionRequest::new())
            .expect("admit");
        let mut previous = 0;
        let mut polls = 0;
        loop {
            let result = handle.poll(PollSlice { max_fuel: 16 }).expect("poll");
            let fuel = handle.usage().committed.fuel;
            assert!(
                fuel - previous <= 16 + bulk + first_poll_link_fuel(polls, &text),
                "1 poll の実行 fuel が上限を超えた: {} > 16 + {bulk}",
                fuel - previous
            );
            previous = fuel;
            polls += 1;
            if let PollResult::Terminal { outcome, .. } = result {
                assert_eq!(outcome, tsumugi::ExecutionOutcome::Completed);
                break;
            }
        }
        assert!(
            polls > 300 / 16,
            "関数本体のループの途中で yield している: {polls}"
        );
    }

    /// TEC-AT-06（e1 分）: 関数本体の中での slice yield でも Yielded / Resumed が対になり、
    /// poll_index が単調に増える。
    #[test]
    fn tec_at_06_yield_resume_pairs_inside_function_body() {
        let sink = Arc::new(InMemoryAuditSink::new());
        let engine = EmbeddingEngine::builder()
            .audit_sink(sink.clone() as Arc<dyn AuditSink>)
            .audit_slice_fuel(16)
            .build()
            .expect("build");
        let text = "fn work(n)\n  let i = 0\n  while i < n\n    i = i + 1\n  end\n  return i\nend\nlet r = work(200)\n";
        let linked = link(&engine, text);
        let mut ctx = EmbeddingContext::new(&engine);
        let outcome = engine.run_audited(&linked, &mut ctx, request(CapabilitySet::empty()));
        assert!(matches!(
            outcome.outcome(),
            Some(EmbeddingOutcome::Completed { .. })
        ));
        let mut pending: Option<u64> = None;
        let mut last: Option<u64> = None;
        let mut pairs = 0;
        for envelope in sink.snapshot() {
            match envelope.event {
                AuditEvent::Yielded { poll_index, .. } => {
                    assert!(pending.is_none(), "Yielded が連続した");
                    assert!(
                        last.is_none_or(|prev| poll_index > prev),
                        "poll_index が単調でない"
                    );
                    pending = Some(poll_index);
                    last = Some(poll_index);
                }
                AuditEvent::Resumed { poll_index, .. } => {
                    assert_eq!(pending.take(), Some(poll_index), "Resumed が対にならない");
                    pairs += 1;
                }
                _ => {}
            }
        }
        assert!(pending.is_none());
        // work(200) の本体は 1 呼び出しで 200 反復ぶんの fuel を使う。関数本体の中で yield できる
        // ので、slice 16 の pair はおよそ 200 / 16 回以上になる。
        assert!(pairs >= 200 / 16, "関数本体の中で yield している: {pairs}");
    }

    // ---------------------------------------------------------------------
    // tree-expr-continuation-e2a: 式 frame（e1 の 4 位置での call・二項・単項）
    // ---------------------------------------------------------------------

    /// TEC-AT-01（e2a 分）: 4 位置それぞれで、call の引数・callee・二項・単項・短絡に呼び出しを
    /// 含む式（e2a の式種の中に index などの e2b の式種が入る組み合わせを含む）を全境界で yield
    /// させても、同期実行と stdout・fuel・terminal・audit event 列が一致する。
    #[test]
    fn tec_at_01_e2a_expression_calls_match_sync_path() {
        let text = "\
fn f(x)
  let i = 0
  while i < 2
    i = i + 1
  end
  print(x)
  return x + i
end
fn g(x)
  for v in [1, 2]
    print(v)
  end
  return x * 2
end
fn h(a, b)
  return a - b
end
fn adder(n)
  return fn(m) n + m end
end
fn t(x)
  print(\"t\")
  return x
end
fn via_return(x)
  return h(f(x), 1)
end
let x = 3
let y = f(x) + g(x)
print(y)
y = h(f(x), g(1)) * 2
print(y)
f(x) + g(x)
let vr = via_return(4)
print(vr)
let z = adder(f(1))(g(2))
print(z)
let n = not t(false)
print(n)
let neg = -f(0)
print(neg)
let a1 = t(false) and t(true)
let a2 = t(true) and t(7)
let o1 = t(1) or t(2)
let o2 = t(null) or t(9)
print(a1, a2, o1, o2)
let mixed = [f(1), 2][0] + {\"k\": g(3)}[\"k\"]
print(mixed)
let nested = h(h(f(1), g(1)), f(f(0)))
print(nested)
";
        let yields = assert_matches_sync(text);
        assert!(yields > 100, "式の境界でも yield している: {yields}");
    }

    /// TEC-AT-01（e2a 分）の終了経路: callee 内エラーの try 捕捉・未捕捉 terminal・callable /
    /// arity エラー・未定義名が、同期実行とエラー種別・行・trace・fuel で一致する。
    #[test]
    fn tec_at_01_e2a_exit_paths_match_sync_path() {
        let cases = [
            "fn boom(n)\n  let i = 0\n  while i < 2\n    i = i + 1\n  end\n  return n / 0\nend\n\
             fn one()\n  return 1\nend\n\
             try\n  let v = one() + boom(1)\n  print(\"unreachable\")\ncatch e\n  print(e[\"type\"])\nend\n",
            "fn inner()\n  let x = missing\nend\nfn outer(n)\n  return n + inner()\nend\nfn one()\n  return 1\nend\n\
             print(1)\nlet r = outer(one())\n",
            "fn one()\n  return 1\nend\nlet notfn = 3\nlet r = one() + notfn(1)\n",
            "fn one()\n  return 1\nend\nfn two(a, b)\n  return a + b\nend\nprint(two(one()) + 1)\n",
            "fn one()\n  return 1\nend\nfn two(a, b)\n  return a + b\nend\ntry\n  let r = two(one()) + 1\ncatch e\n  print(e[\"type\"])\nend\n",
            "fn one()\n  return 1\nend\nlet r = one() + missing(1)\n",
            "fn one()\n  return 1\nend\nlet r = -(one() + \"s\")\n",
            "fn brk()\n  print(1)\n  break\nend\nlet r = 1 + brk()\n",
        ];
        for text in cases {
            assert_matches_sync(text);
        }
    }

    /// TEC-AT-02（e2a 分）: 深い式・入れ子 call・引数評価の途中・短絡評価の途中で yield しても、
    /// resume 後の最終値と副作用列（stdout の順序）が同期実行と一致する。
    #[test]
    fn tec_at_02_e2a_resume_mid_expression_matches_sync_path() {
        let text = "\
fn say(tag, v)
  print(tag)
  let i = 0
  while i < 1
    i = i + 1
  end
  return v
end
fn sum3(a, b, c)
  return a + b + c
end
let deep = say(\"a\", 1) + (say(\"b\", 2) * (say(\"c\", 3) - say(\"d\", 4))) + say(\"e\", 5)
print(deep)
let args = sum3(say(\"x\", 1), sum3(say(\"y\", 2), 3, say(\"z\", 4)), say(\"w\", 5))
print(args)
let sc = say(\"p\", true) and (say(\"q\", false) or say(\"r\", 6))
print(sc)
let skip = say(\"s\", false) and say(\"never\", 1)
print(skip)
";
        let yields = assert_matches_sync(text);
        assert!(yields > 50, "式の途中で yield している: {yields}");
        let (observed, _) = run_audited(text, true);
        assert_eq!(
            observed.stdout,
            "a\nb\nc\nd\ne\n4\nx\ny\nz\nw\n15\np\nq\nr\n6\ns\nfalse\n"
        );
    }

    /// TEC-AT-04（e2a 分）: poll 経路で `f(n - 1) + 1` 形（式の途中の再帰）が、同期経路と同じ
    /// `call_depth_limit`（同じ行・同じ trace）で止まる。
    #[test]
    fn tec_at_04_e2a_recursion_mid_expression_hits_same_depth_limit() {
        let text = "fn down(n)\n  return down(n - 1) + 1\nend\nlet r = 0 + down(1000)\n";
        assert_matches_sync(text);
        let (forced, _) = run_audited(text, true);
        match forced.outcome {
            EmbeddingOutcome::RuntimeError { error, .. } => {
                assert!(error.safe_message.contains("128"), "{error:?}");
                assert_eq!(error.line, Some(2));
            }
            other => panic!("call_depth_limit を期待: {other:?}"),
        }
    }

    /// TEC-AT-05（e2a 分）: 式の途中の yield を跨いでも submission journal が保持され、
    /// terminal でだけ commit / rollback される（Engine::run と REPL の両方）。
    #[test]
    fn tec_at_05_e2a_transaction_spans_yields_mid_expression() {
        let engine = EmbeddingEngine::builder()
            .audit_sink(std::sync::Arc::new(tsumugi::SyncAuditSink::new()))
            .build()
            .expect("build");
        let mut ctx = EmbeddingContext::new(&engine);
        ctx.force_yield_at_every_boundary_for_test(true);
        let run = |ctx: &mut EmbeddingContext, text: &str| {
            let linked = link(&engine, text);
            engine.run(&linked, ctx, request(CapabilitySet::empty()))
        };
        let body = "fn work()\n  let i = 0\n  while i < 5\n    i = i + 1\n  end\n  return i\nend\n";

        let ok = format!("let marker = 1\n{body}let got = work() + work()\n");
        assert!(matches!(
            run(&mut ctx, &ok),
            EmbeddingOutcome::Completed { .. }
        ));
        assert!(matches!(
            run(&mut ctx, "let probe = marker + got\n"),
            EmbeddingOutcome::Completed { .. }
        ));
        let bad = format!("let later = 2\n{body}let n = work() + missing(work())\n");
        assert!(matches!(
            run(&mut ctx, &bad),
            EmbeddingOutcome::RuntimeError { .. }
        ));
        assert!(matches!(
            run(&mut ctx, "let probe = later\n"),
            EmbeddingOutcome::RuntimeError { .. }
        ));

        // REPL 経路: 成功した submission は commit、式の途中の yield の後の未捕捉エラーは rollback。
        let submit = |ctx: &mut EmbeddingContext, text: &str| {
            let script = engine
                .compile(
                    Source::new(SourceId::new("repl").expect("source id"), text),
                    &CompileOptions {
                        retain_source: true,
                        ..CompileOptions::default()
                    },
                )
                .expect("compile");
            let budget = BudgetConfig::standard(shared_clock().as_ref()).expect("budget");
            let link_request = LinkRequest::new(
                ExecutionId::new(7u128.try_into().expect("nonzero")),
                CapabilitySet::empty(),
                budget,
            );
            let linked = engine.link(&script, link_request).expect("link");
            engine.run_for_repl(&linked, ctx, request(CapabilitySet::empty()))
        };
        let mut repl = EmbeddingContext::new(&engine);
        repl.force_yield_at_every_boundary_for_test(true);
        let ok = format!("let marker = 1\n{body}let got = -work() + work()\n");
        assert!(matches!(
            submit(&mut repl, &ok),
            EmbeddingOutcome::Completed { .. }
        ));
        let bad = "let later = 2\nlet n = work() + (1 / (work() - 5))\n";
        assert!(matches!(
            submit(&mut repl, bad),
            EmbeddingOutcome::RuntimeError { .. }
        ));
        assert!(matches!(
            submit(&mut repl, "let probe = later\n"),
            EmbeddingOutcome::RuntimeError { .. }
        ));
        assert!(matches!(
            submit(&mut repl, "let probe = marker + got + work()\n"),
            EmbeddingOutcome::Completed { .. }
        ));
    }
    // ---------------------------------------------------------------------
    // tree-expr-continuation-e2b: index・list / dict・f-string と、文の式スロット
    // ---------------------------------------------------------------------

    /// e2b のテストが使う関数群。`f` / `g` / `k` は本体にループを持つので slice の境界で yield できる。
    const E2B_PRELUDE: &str = "\
fn f(x)
  let i = 0
  while i < 2
    i = i + 1
  end
  return x
end
fn g(x)
  for v in [1, 2]
    print(v)
  end
  return x * 2
end
fn k(x)
  print(\"k\")
  return \"key\"
end
fn step(n)
  print(\"s\")
  return n
end
";

    /// TEC-AT-01（e2b 分）: index・list / dict リテラル・f-string の中の呼び出しと、`if` / `while` の
    /// 条件・`for` の反復元・index 代入の index と値に呼び出しを含む script が、全境界で yield しても
    /// 同期実行と stdout・fuel・terminal・audit event 列が一致する。
    #[test]
    fn tec_at_01_e2b_expression_kinds_and_slots_match_sync_path() {
        let body = "\
let xs = [10, 20, 30]
let i = 1
let y = xs[f(i)]
print(y)
let a = [f(1), g(2)]
print(a)
let d = {k(0): f(5), \"z\": g(1)}
print(d)
let s = f\"{f(4)}-{g(3)}-lit\"
print(s)
if f(1) > 0
  print(\"if-true\")
else
  print(\"if-false\")
end
if f(0) > 0
  print(\"no\")
else
  print(\"else\")
end
let n = 0
while step(n) < 3
  n = n + 1
end
print(n)
for v in f(xs)
  print(v)
end
for v in f(\"ab\")
  print(v)
end
for v in f({\"p\": 1})
  print(v)
end
xs[f(0)] = g(7)
xs[1] = f(8)
xs[f(2)] = 9
print(xs)
let dd = {\"a\": 1}
dd[k(0)] = g(2)
print(dd)
let nested = [[f(1), 2], {\"q\": [g(1)]}][1][\"q\"][0]
print(nested)
let fs = f\"{[f(1)]}{{f(2)}}\"
print(fs)
let dup = {\"a\": f(1), \"a\": g(2)}
print(dup)
";
        let text = format!("{E2B_PRELUDE}{body}");
        let yields = assert_matches_sync(&text);
        assert!(
            yields > 150,
            "式・式スロットの境界でも yield している: {yields}"
        );
    }

    /// TEC-AT-01（e2b 分）のエラー経路: dict key の型エラー・collection 上限・index エラー・
    /// 反復できない値・未定義の index 代入先が、同期実行とエラー種別・行・trace・fuel で一致する。
    #[test]
    fn tec_at_01_e2b_error_paths_match_sync_path() {
        let cases = [
            "fn n()\n  return 1\nend\nlet d = {n(): 2}\n",
            "fn n()\n  return 1\nend\ntry\n  let d = {\"a\": 1, n(): 2}\ncatch e\n  print(e[\"type\"])\nend\n",
            "fn n()\n  return 1\nend\nlet xs = [1, 2]\nlet y = xs[n() + 5]\n",
            "fn n()\n  return 1\nend\nlet y = \"ab\"[n() + 5]\n",
            "fn n()\n  return 1\nend\nlet y = 5[n()]\n",
            "fn n()\n  return 1\nend\nfor v in n()\n  print(v)\nend\n",
            "fn n()\n  return 1\nend\ntry\n  while n() / 0 > 1\n    print(1)\n  end\ncatch e\n  print(e[\"type\"])\nend\n",
            "fn n()\n  return 1\nend\nundefined_target[n()] = n()\n",
            "fn n()\n  return 1\nend\nlet xs = [1]\nxs[n() + 4] = n()\n",
            "fn n()\n  return 1\nend\nlet xs = [1]\ntry\n  xs[0] = n() / 0\ncatch e\n  print(e[\"type\"])\nend\n",
            "fn n()\n  return 1\nend\nlet s = f\"{n() / 0}\"\n",
            "fn n()\n  return 1\nend\nlet i = 0\nwhile i < 3\n  i = i + 1\n  if n() / (i - 2) > 0\n    print(i)\n  end\nend\n",
        ];
        for text in cases {
            assert_matches_sync(text);
        }
    }

    /// TEC-AT-02（e2b 分）: list / dict の要素の途中・f-string の部分の途中・`while` の条件の途中で
    /// yield しても、resume 後の最終値と副作用列（stdout の順序）が同期実行と一致する。
    #[test]
    fn tec_at_02_e2b_resume_mid_expression_matches_sync_path() {
        let text = "\
fn say(tag, v)
  print(tag)
  let i = 0
  while i < 1
    i = i + 1
  end
  return v
end
let l = [say(\"l1\", 1), say(\"l2\", 2), say(\"l3\", 3)]
print(l)
let d = {say(\"k1\", \"a\"): say(\"v1\", 1), say(\"k2\", \"b\"): say(\"v2\", 2)}
print(d)
let s = f\"<{say(\"f1\", 1)}|{say(\"f2\", 2)}>\"
print(s)
let xs = [0, 0]
xs[say(\"i\", 1)] = say(\"v\", 5)
print(xs)
print(l[say(\"o\", 0)])
";
        let yields = assert_matches_sync(text);
        assert!(yields > 50, "式の途中で yield している: {yields}");
        // `while` の条件の途中（条件の評価ごとに副作用がある）。出力の厳密な期待値は固定せず、
        // 同期経路との一致だけを見る。
        let cond = "\
fn say(tag, v)
  print(tag)
  let i = 0
  while i < 1
    i = i + 1
  end
  return v
end
let n = 0
while say(\"c\", n) < 2
  n = n + 1
end
print(n)
";
        assert!(assert_matches_sync(cond) > 10);
        let (observed, _) = run_audited(text, true);
        assert_eq!(
            observed.stdout,
            "l1\nl2\nl3\n[1, 2, 3]\nk1\nv1\nk2\nv2\n{\"a\": 1, \"b\": 2}\nf1\nf2\n<1|2>\ni\nv\n[0, 5]\no\n1\n"
        );
    }

    /// TWC-AT-04（fix-tree-while-condition-once）: `while` の条件の呼び出しの途中・本体の途中で slice
    /// yield しても、条件の副作用の回数・stdout・fuel が同期の実行と同じになる（初回の条件も 1 回）。
    #[test]
    fn twc_at_04_while_condition_once_across_yields() {
        // 条件（`say`）は本体にループを持つので呼び出しの途中で yield できる。本体にもループがある。
        let text = "\
fn say(tag, v)
  print(tag)
  let i = 0
  while i < 1
    i = i + 1
  end
  return v
end
let n = 0
while say(\"c\", n < 2)
  let j = 0
  while j < 1
    j = j + 1
  end
  n = n + 1
end
print(n)
";
        // 強制 yield（全境界）と同期の実行で stdout・fuel・terminal が一致する。
        let yields = assert_matches_sync(text);
        assert!(yields > 10, "条件・本体の途中で yield している: {yields}");
        // 条件の評価は本体の回数 + 1 = 3 回（初回も 1 回）。
        let (observed, _) = run_audited(text, true);
        assert_eq!(observed.stdout, "c\nc\nc\n2\n");
        // 初回の反復での break（条件は 1 回）。
        let text = "\
fn say_once()
  print(\"b\")
  let i = 0
  while i < 1
    i = i + 1
  end
  return true
end
while say_once()
  break
end
";
        assert_matches_sync(text);
        let (observed, _) = run_audited(text, true);
        assert_eq!(observed.stdout, "b\n");
    }

    /// TEC-AT-06（e2a・e2b 分）: 式種と式スロットの中で呼んだ関数の本体にループを持つ script を
    /// 最小 slice（16）で実行したとき、1 poll の実行 fuel が上限以内で、Yielded / Resumed が対になり
    /// 順序が単調。
    #[test]
    fn tec_at_06_e2_poll_fuel_is_bounded_in_expressions_and_slots() {
        let engine = Engine::new();
        let work =
            "fn work(n)\n  let i = 0\n  while i < n\n    i = i + 1\n  end\n  return i\nend\n";
        let scripts = [
            "let y = work(200) + 1\n",
            "fn h(a, b)\n  return a - b\nend\nfn via(x)\n  return h(work(x), 1)\nend\nlet r = via(200)\n",
            "let a = [work(200)]\n",
            "let d = {\"k\": work(200)}\n",
            "let s = f\"{work(200)}\"\n",
            "let xs = [1, 2]\nlet y = xs[work(200) - 200]\n",
            "let c = 0\nif work(200) > 0\n  c = 1\nend\n",
            "let c = 0\nwhile work(50) > c\n  c = c + 20\nend\n",
            "for v in [work(200)]\n  let q = v\nend\n",
            "let xs = [0]\nxs[work(200) - 200] = work(200)\n",
        ];
        for body in scripts {
            let text = format!("{work}{body}");
            let script = engine.compile(&text).expect("compile");
            let mut ctx = ExecutionContext::new();
            let mut handle = engine
                .create_execution(&script, &mut ctx, ExecutionRequest::new())
                .expect("admit");
            let mut previous = 0;
            let mut polls = 0;
            loop {
                let result = handle.poll(PollSlice { max_fuel: 16 }).expect("poll");
                let fuel = handle.usage().committed.fuel;
                // 式起因の超過は、yield 可能点に挟まれた区間 1 つの課金まで（§4.2、F-2c）。
                assert!(
                    fuel - previous <= 16 + INTERVAL_FUEL_MAX + first_poll_link_fuel(polls, &text),
                    "1 poll の実行 fuel が上限を超えた: {} > 16 + {INTERVAL_FUEL_MAX}\n{body}",
                    fuel - previous
                );
                previous = fuel;
                polls += 1;
                if let PollResult::Terminal { outcome, .. } = result {
                    assert_eq!(outcome, tsumugi::ExecutionOutcome::Completed, "{body}");
                    break;
                }
            }
            assert!(
                polls > 200 / 16,
                "関数本体のループの途中で yield している: {polls}\n{body}"
            );
        }

        // Yielded / Resumed が対になり poll_index が単調に増える。
        let sink = Arc::new(InMemoryAuditSink::new());
        let audited = EmbeddingEngine::builder()
            .audit_sink(sink.clone() as Arc<dyn AuditSink>)
            .audit_slice_fuel(16)
            .build()
            .expect("build");
        let text = format!(
            "{work}let a = [work(100), {{\"k\": work(100)}}]\nwhile work(20) < 0\n  print(1)\nend\n"
        );
        let linked = link(&audited, &text);
        let mut ctx = EmbeddingContext::new(&audited);
        let outcome = audited.run_audited(&linked, &mut ctx, request(CapabilitySet::empty()));
        assert!(matches!(
            outcome.outcome(),
            Some(EmbeddingOutcome::Completed { .. })
        ));
        let mut pending: Option<u64> = None;
        let mut last: Option<u64> = None;
        let mut pairs = 0;
        for envelope in sink.snapshot() {
            match envelope.event {
                AuditEvent::Yielded { poll_index, .. } => {
                    assert!(pending.is_none(), "Yielded が連続した");
                    assert!(
                        last.is_none_or(|prev| poll_index > prev),
                        "poll_index が単調でない"
                    );
                    pending = Some(poll_index);
                    last = Some(poll_index);
                }
                AuditEvent::Resumed { poll_index, .. } => {
                    assert_eq!(pending.take(), Some(poll_index), "Resumed が対にならない");
                    pairs += 1;
                }
                _ => {}
            }
        }
        assert!(pending.is_none());
        assert!(
            pairs >= 200 / 16,
            "式の中の関数本体で yield している: {pairs}"
        );
    }

    // ---------------------------------------------------------------------
    // tree-expr-continuation-e3: builtin・host function の呼び出し引数境界
    // ---------------------------------------------------------------------

    /// TEC-AT-01（e3 分）: builtin の引数に呼び出しを含む script（`print` / PureCore builtin / `push` /
    /// `env` / `exit` / filesystem builtin、式の途中や条件・user binding による builtin の shadow）を
    /// 全境界で yield させても、同期実行と stdout・fuel・terminal・audit event 列
    /// （filesystem の host-call triple を含む）が一致する。
    #[test]
    fn tec_at_01_e3_builtin_arguments_match_sync_path() {
        let body = "\
fn trim(x)
  return \"shadow\"
end
let xs = [3, 1, 2]
print(f(1), g(2), f(3))
print(f(\"a\"))
let n = len(f(xs))
print(n)
push(xs, f(9))
print(xs)
let s = to_str(f(1)) + join(f([1, 2]), \",\")
print(s)
let w = upper(f(\"abc\"))
print(w)
if len(f(xs)) > 0
  print(\"nonempty\")
end
print(len(f(xs)) + 1)
print(sort(f([3, 1, 2])), range(0, f(3)), keys(f({\"a\": 1})))
print(trim(f(\" a \")))
try
  let v = env(k(0))
  print(v)
catch e
  print(e[\"type\"])
end
try
  let v = env(f(1))
catch e
  print(e[\"type\"])
end
try
  let r = read_file(f(\"/nonexistent/tsumugi\"))
catch e
  print(e[\"type\"])
end
try
  write_file(f(\"/nonexistent/tsumugi\"), g(\"x\"))
catch e
  print(e[\"type\"])
end
try
  exit(f(0))
catch e
  print(e[\"type\"])
end
let t = [len(f(xs)), g(2)]
print(t)
";
        let text = format!("{E2B_PRELUDE}{body}");
        let yields = assert_matches_sync(&text);
        assert!(
            yields > 100,
            "builtin の引数の境界でも yield している: {yields}"
        );
        // script が最後まで走っている（途中のエラー終了で検査が空振りしていない）。
        let (observed, _) = run_audited(&text, true);
        assert!(
            matches!(observed.outcome, EmbeddingOutcome::Completed { .. }),
            "{:?}\n{}",
            observed.outcome,
            observed.stdout
        );
        assert!(observed.stdout.ends_with("[4, 4]\n"), "{}", observed.stdout);
    }

    /// TEC-AT-01（e3 分）のエラー経路: 引数の検査・型・arity・未定義名のエラー（描画上限は `src/eval.rs` の `e3_print_render_limit_matches_sync_path`）の種別・行・
    /// trace・fuel が同期実行と一致する（`push` の代入先が未定義名なら第 2 引数の副作用が出ない）。
    #[test]
    fn tec_at_01_e3_error_paths_match_sync_path() {
        let cases = [
            "push(missing, g(1))\n",
            "let n = 1\npush(n, g(1))\n",
            "let xs = [1]\ntry\n  push(xs, g(1), 3)\ncatch e\n  print(e[\"type\"])\nend\n",
            "push(g(1), 2)\n",
            "len(f(1), g(2))\n",
            "try\n  len(f(1), g(2))\ncatch e\n  print(e[\"type\"])\nend\n",
            "env(f(1), g(2))\n",
            "try\n  let v = env(f(1))\ncatch e\n  print(e[\"type\"])\nend\n",
            "print(g(1), f(1) / 0)\n",
            "try\n  print(g(1), f(1) / 0)\ncatch e\n  print(e[\"type\"])\nend\n",
            "exit(f(\"x\"))\n",
            "exit(f(1), g(2))\n",
            "nope(f(1))\n",
            "let r = nope(g(1)) + 1\n",
            "pop(f([1]))\n",
            "input(f(1))\n",
            "map(f([1]), f(2))\n",
            "let xs = [1]\nprint(f(xs)[f(5)])\n",
            "let s = upper(f(1))\n",
            "let xs = [1, 2, 3]\ntry\n  push(xs, f(1))\ncatch e\n  print(e[\"type\"])\nend\nprint(xs)\n",
        ];
        for body in cases {
            let text = format!("{E2B_PRELUDE}{body}");
            assert_matches_sync(&text);
        }
    }

    /// TEC-AT-02（e3 分）: 引数の評価が副作用を持つ builtin の呼び出しを 1 境界ずつ yield させても、
    /// 評価済みの引数・`print` の描画済みの部分・`push` の解決済みの cell が保存され、出力順が
    /// 同期実行と一致する。
    #[test]
    fn tec_at_02_e3_resume_mid_arguments_matches_sync_path() {
        let text = "\
fn say(tag, v)
  print(tag)
  let i = 0
  while i < 1
    i = i + 1
  end
  return v
end
print(say(\"a\", 1), say(\"b\", 2), say(\"c\", 3))
let xs = []
push(xs, say(\"p\", 5))
print(xs)
let n = len(say(\"l\", [1, 2])) + say(\"r\", 1)
print(n)
let s = join(say(\"j1\", [1, 2]), say(\"j2\", \"-\"))
print(s)
";
        let yields = assert_matches_sync(text);
        assert!(yields > 30, "引数の途中で yield している: {yields}");
        let (observed, _) = run_audited(text, true);
        assert_eq!(
            observed.stdout,
            "a\nb\nc\n1 2 3\np\n[5]\nl\nr\n3\nj1\nj2\n1-2\n"
        );
    }

    /// TEC-AT-06（e3 分）: builtin の引数の中で呼んだ関数の本体にループを持つ script を最小 slice（16）で
    /// 実行したとき、1 poll の実行 fuel が上限以内で、Yielded / Resumed が対になり順序が単調。
    #[test]
    fn tec_at_06_e3_poll_fuel_is_bounded_in_builtin_arguments() {
        let engine = Engine::new();
        let work =
            "fn work(n)\n  let i = 0\n  while i < n\n    i = i + 1\n  end\n  return i\nend\n";
        let scripts = [
            "let n = to_str(work(200))\n",
            "let n = len([work(200)])\n",
            "let xs = [1]\npush(xs, work(200))\n",
            "let s = join([\"a\"], to_str(work(200)))\n",
            "let n = len(range(0, work(10))) + work(200)\n",
            "try\n  let v = env(to_str(work(200)))\ncatch e\n  let t = e\nend\n",
            // TEC-AT-06 本文の例: `print(f(x))` と登録 host function `h(f(x))`。
            "print(work(200))\n",
            "let v = h(work(200))\n",
        ];

        /// 引数 1 個を取り `Int(1)` を返す登録 host function `h`（id 1）。
        struct HostH(tsumugi::HostFunctionDescriptor);
        impl tsumugi::HostFunction for HostH {
            fn descriptor(&self) -> &tsumugi::HostFunctionDescriptor {
                &self.0
            }
            fn call(
                &self,
                _arguments: &[tsumugi::Value],
            ) -> Result<tsumugi::Value, tsumugi::HostCallError> {
                Ok(tsumugi::Value::Int(1))
            }
        }
        let host_id = tsumugi::HostFunctionId::new(std::num::NonZeroU128::new(1).expect("id"));
        let registry = Arc::new(
            tsumugi::HostFunctionRegistry::builder()
                .register(Arc::new(HostH(tsumugi::HostFunctionDescriptor {
                    id: host_id,
                    name: "h".to_string(),
                    arity: tsumugi::HostArity::Exact(1),
                    cost: tsumugi::HostCost::default(),
                    argument_audit: Vec::new(),
                    result_audit: tsumugi::AuditValuePolicy::Omit,
                    may_block: false,
                })))
                .expect("register")
                .build()
                .expect("build"),
        );
        for body in scripts {
            let text = format!("{work}{body}");
            let script = engine.compile(&text).expect("compile");
            let mut ctx = ExecutionContext::new();
            let (_, buffer) = stdout_caps();
            let caps = tsumugi::CapabilitySet::builder()
                .stdout(Arc::new(Capture(Arc::clone(&buffer))))
                .expect("stdout grant")
                .grant_host_function(host_id)
                .expect("grant")
                .build();
            ctx.set_host_registry(Arc::clone(&registry));
            ctx.set_capabilities(caps);
            let mut handle = engine
                .create_execution(&script, &mut ctx, ExecutionRequest::new())
                .expect("admit");
            let mut previous = 0;
            let mut polls = 0;
            loop {
                let result = handle.poll(PollSlice { max_fuel: 16 }).expect("poll");
                let fuel = handle.usage().committed.fuel;
                assert!(
                    fuel - previous <= 16 + INTERVAL_FUEL_MAX + first_poll_link_fuel(polls, &text),
                    "1 poll の実行 fuel が上限を超えた: {} > 16 + {INTERVAL_FUEL_MAX}\n{body}",
                    fuel - previous
                );
                previous = fuel;
                polls += 1;
                if let PollResult::Terminal { outcome, .. } = result {
                    assert_eq!(outcome, tsumugi::ExecutionOutcome::Completed, "{body}");
                    break;
                }
            }
            assert!(
                polls > 200 / 16,
                "関数本体のループの途中で yield している: {polls}\n{body}"
            );
        }

        let sink = Arc::new(InMemoryAuditSink::new());
        let audited = EmbeddingEngine::builder()
            .audit_sink(sink.clone() as Arc<dyn AuditSink>)
            .audit_slice_fuel(16)
            .build()
            .expect("build");
        let text = format!(
            "{work}let n = len([work(100)]) + len(range(0, work(20)))\nlet xs = []\npush(xs, work(100))\n"
        );
        let linked = link(&audited, &text);
        let mut ctx = EmbeddingContext::new(&audited);
        let outcome = audited.run_audited(&linked, &mut ctx, request(CapabilitySet::empty()));
        assert!(matches!(
            outcome.outcome(),
            Some(EmbeddingOutcome::Completed { .. })
        ));
        let mut pending: Option<u64> = None;
        let mut last: Option<u64> = None;
        let mut pairs = 0;
        for envelope in sink.snapshot() {
            match envelope.event {
                AuditEvent::Yielded { poll_index, .. } => {
                    assert!(pending.is_none(), "Yielded が連続した");
                    assert!(
                        last.is_none_or(|prev| poll_index > prev),
                        "poll_index が単調でない"
                    );
                    pending = Some(poll_index);
                    last = Some(poll_index);
                }
                AuditEvent::Resumed { poll_index, .. } => {
                    assert_eq!(pending.take(), Some(poll_index), "Resumed が対にならない");
                    pairs += 1;
                }
                _ => {}
            }
        }
        assert!(pending.is_none());
        assert!(
            pairs >= 200 / 16,
            "builtin の引数の中の関数本体で yield している: {pairs}"
        );
    }

    /// PSW-AT-01 / PSW-AT-04（fix-push-snapshot-writeback、式 frame 経路）: 第 2 引数の関数の本体で
    /// 全境界で yield しても、`push` は snapshot へ追加して書き戻し、同期経路と一致する。
    #[test]
    fn psw_at_04_push_snapshot_writeback_spans_yields() {
        let text = "\
let xs = [1]
fn g()
  let i = 0
  while i < 3
    i = i + 1
  end
  xs = [7, 8]
  push(xs, 5)
  return 2
end
push(xs, g())
print(xs)
fn f()
  let ys = [1]
  fn inner()
    let i = 0
    while i < 2
      i = i + 1
    end
    ys = [9]
    return 2
  end
  push(ys, inner())
  return ys
end
print(f())
";
        let yields = assert_matches_sync(text);
        assert!(yields > 0, "強制 yield が起きていない");
        let (outcome, stdout) = run_plain(text, true);
        assert!(matches!(outcome, EmbeddingOutcome::Completed { .. }));
        assert_eq!(stdout, "[1, 2]\n[1, 2]\n");
    }

    // ---------------------------------------------------------------------
    // tree-expr-continuation-e4: map / filter / each の段階実行
    // ---------------------------------------------------------------------

    /// e4 の script が使う関数（`f` / `g` / `step` は E2B_PRELUDE のもの）。
    const E4_PRELUDE: &str = "\
fn noisy(x)
  print(x)
  let i = 0
  while i < 2
    i = i + 1
  end
  return x * 2
end
fn odd(x)
  return x % 2 == 1
end
fn pair(x)
  return [x, x]
end
";

    /// TEC-AT-07: `map` / `filter` / `each`（callback が lambda・名前付き関数・captured を使う closure、
    /// 本体に `print` と `while` を持つ）を全境界（要素の途中・callback 本体の途中）で yield させても、
    /// 結果・出力順・fuel・terminal・audit event 列が同期実行と一致する。
    #[test]
    fn tec_at_07_map_filter_each_match_sync_path() {
        let body = "\
let xs = [1, 2, 3, 4]
let a = map(xs, noisy)
print(a)
let b = filter(xs, odd)
print(b)
each(xs, noisy)
let k = 10
fn adder(x)
  let i = 0
  while i < 1
    i = i + 1
  end
  return x + k
end
print(map(xs, adder))
print(map(xs, fn(x) x * x end))
print(filter(xs, fn(x) x > k - 8 end))
let r = each(xs, fn(x) print(x + k) end)
print(r)
print(map([], noisy), filter([], odd), each([], noisy))
print(map([], 5))
let ys = map(xs, fn(x)
  if x == 2
    return \"two\"
  end
  let t = 0
  for j in [1, 2]
    t = t + j
  end
  return t
end)
print(ys)
let outer = 0
let zs = map([1, 2], fn(x)
  outer = outer + x
  return outer
end)
print(zs, outer)
";
        let text = format!("{E2B_PRELUDE}{E4_PRELUDE}{body}");
        let yields = assert_matches_sync(&text);
        assert!(
            yields > 150,
            "要素と callback 本体の境界で yield している: {yields}"
        );
        let (observed, _) = run_audited(&text, true);
        assert!(
            matches!(observed.outcome, EmbeddingOutcome::Completed { .. }),
            "{:?}\n{}",
            observed.outcome,
            observed.stdout
        );
        assert!(
            observed.stdout.ends_with("[1, 3] 3\n"),
            "{}",
            observed.stdout
        );
    }

    /// TEC-AT-07 のエラー経路: 第 1 引数が List でない・callback が呼べない値（空の List では
    /// エラーにならない）・arity 違反・callback 本体の実行時エラー（callback の中と外の `try`）・
    /// callback 本体の `break` / `continue`・`map` の結果の要素数上限の種別・行・trace・fuel が
    /// 同期実行と一致する。
    #[test]
    fn tec_at_07_error_paths_match_sync_path() {
        let cases = [
            "map(1, f)\n",
            "filter(\"abc\", f)\n",
            "each(f(1), f)\n",
            "map([1], 5)\n",
            "map([], 5)\nprint(\"ok\")\n",
            "filter([1], nope)\n",
            "try\n  each([1], 3)\ncatch e\n  print(e[\"type\"])\nend\n",
            "map([1], fn(a, b) a end)\n",
            "try\n  filter([1], fn() 1 end)\ncatch e\n  print(e[\"message\"])\nend\n",
            "map([1, 2], fn(x) x / 0 end)\n",
            "let r = map([1, 2], fn(x)\n  print(x)\n  return x / 0\nend)\n",
            "try\n  map([1, 2], fn(x) x / 0 end)\ncatch e\n  print(e[\"type\"])\nend\nprint(\"after\")\n",
            "let r = map([1, 2], fn(x)\n  try\n    return x / 0\n  catch e\n    return -1\n  end\nend)\nprint(r)\n",
            "fn brk(x)\n  break\nend\neach([1], brk)\n",
            "fn cont(x)\n  continue\nend\ntry\n  each([1], cont)\ncatch e\n  print(e[\"type\"])\nend\n",
            "for i in [1, 2]\n  each([1], fn(x)\n    break\n  end)\nend\n",
            "let r = map(f([1]), 5)\n",
            "let r = map(f([1]), f(5))\n",
            "map([1], f, 3)\n",
            "map([1])\n",
        ];
        for body in cases {
            let text = format!("{E2B_PRELUDE}{body}");
            assert_matches_sync(&text);
        }
        // 結果の要素数が `max_collection_elements` を超える経路は、上限を絞れる `src/eval.rs` の
        // `e4_collection_limit_matches_sync_path` で確かめる。
    }

    /// TEC-AT-01（全体）: e1〜e4 の yield 可能点を 1 つの script の中で跨ぐ組み合わせ（式の operand・
    /// builtin の引数・`if` / `for` / index 代入・e1 の形の文に置いた `map` / `filter` / `each`、引数に
    /// 呼び出し、callback の中の入れ子のユーザー関数呼び出し・`while`・`each`・`map`）が同期実行と一致する。
    #[test]
    fn tec_at_01_e4_combined_yield_points_match_sync_path() {
        let body = "\
let xs = [1, 2, 3]
print(len(map(xs, noisy)))
let ys = len(map(xs, noisy)) + len(filter(xs, odd))
print(ys)
print(map(map(xs, noisy), noisy))
print(map(f(xs), g))
print(map(pair(2), f))
if len(filter(xs, odd)) > 0
  print(\"has odd\")
end
for y in map(xs, noisy)
  print(y)
end
let zs = [0, 0, 0]
zs[f(1)] = len(map(xs, f))
print(zs)
each(xs, noisy)
let w = map(xs, f)
fn viaret()
  return filter(xs, odd)
end
print(viaret())
print(map(xs, fn(x)
  let acc = 0
  each([1, 2], fn(j) print(j) end)
  let m = map([x, x], fn(v) f(v) + 1 end)
  while acc < 2
    acc = acc + 1
  end
  return noisy(x) + acc + len(m)
end))
print(sort(map(xs, fn(x) 0 - x end)), join(map(xs, fn(x) to_str(x) end), \"-\"))
let d = {\"k\": map(xs, f), \"n\": len(filter(xs, odd))}
print(d)
print(f\"{map(xs, f)} and {len(filter(xs, odd))}\")
let t = map(xs, f)[f(1)]
print(t)
let flag = len(map(xs, f)) > 2 and len(filter(xs, odd)) == 2
print(flag)
";
        let text = format!("{E2B_PRELUDE}{E4_PRELUDE}{body}");
        let yields = assert_matches_sync(&text);
        assert!(yields > 100, "e1〜e4 の境界で yield している: {yields}");
        let (observed, _) = run_audited(&text, true);
        assert!(
            matches!(observed.outcome, EmbeddingOutcome::Completed { .. }),
            "{:?}\n{}",
            observed.outcome,
            observed.stdout
        );
        assert!(observed.stdout.ends_with("true\n"), "{}", observed.stdout);

        // callback の中から同じ `map` を呼んで `call_depth_limit` に達する（TEC-AT-04 を持たない理由）。
        assert_matches_sync(&format!(
            "{E2B_PRELUDE}fn deep(n)\n  return map([n], fn(v) deep(v + 1) end)\nend\nlet r = deep(0)\n"
        ));
        assert_matches_sync(&format!(
            "{E2B_PRELUDE}fn deep(n)\n  return map([n], fn(v) deep(v + 1) end)\nend\ntry\n  deep(0)\ncatch e\n  print(e[\"type\"])\nend\n"
        ));
    }

    /// TEC-AT-02（e4 分）: 各要素の callback が副作用（`print`）を持つ `map` / `filter` / `each` を
    /// 1 境界ずつ yield させても、反復元・次の要素・部分結果が保存され、各 callback は 1 回だけ実行され、
    /// 出力順が同期実行と一致する。
    #[test]
    fn tec_at_02_e4_resume_mid_iteration_matches_sync_path() {
        let text = "\
fn say(x)
  print(x)
  let i = 0
  while i < 1
    i = i + 1
  end
  return x
end
let a = map([1, 2, 3], say)
let b = filter([4, 5, 6], fn(x) say(x) % 2 == 0 end)
each([7, 8], say)
print(a, b)
";
        let yields = assert_matches_sync(text);
        assert!(yields > 30, "要素の途中で yield している: {yields}");
        let (observed, _) = run_audited(text, true);
        assert_eq!(
            observed.stdout,
            "1\n2\n3\n4\n5\n6\n7\n8\n[1, 2, 3] [4, 6]\n"
        );
    }

    /// TEC-AT-05（e4 分）: callback 本体が context の変数へ書き込み・`push` する script を callback の
    /// 途中で yield させても submission journal が保持され、成功の terminal で commit・失敗の terminal で
    /// rollback される。
    #[test]
    fn tec_at_05_e4_transaction_spans_yields_inside_callback() {
        let engine = EmbeddingEngine::builder()
            .audit_sink(std::sync::Arc::new(tsumugi::SyncAuditSink::new()))
            .build()
            .expect("build");
        let mut ctx = EmbeddingContext::new(&engine);
        ctx.force_yield_at_every_boundary_for_test(true);
        let run = |ctx: &mut EmbeddingContext, text: &str| {
            let linked = link(&engine, text);
            engine.run(&linked, ctx, request(CapabilitySet::empty()))
        };
        let cb = "fn bump(x)\n  let i = 0\n  while i < 3\n    i = i + 1\n  end\n  total = total + x\n  push(log, x)\n  return x\nend\n";

        let ok = format!("let total = 0\nlet log = []\n{cb}let got = map([1, 2, 3], bump)\n");
        assert!(matches!(
            run(&mut ctx, &ok),
            EmbeddingOutcome::Completed { .. }
        ));
        assert!(matches!(
            run(
                &mut ctx,
                "if total != 6 or len(log) != 3\n  nope\nend\nlet probe = got\n"
            ),
            EmbeddingOutcome::Completed { .. }
        ));

        // 失敗: callback の途中の yield の後で未捕捉エラーになると、yield より前の書き込みも rollback。
        let bad = format!(
            "total = 100\nlet later = 2\n{cb}each([1, 2], bump)\nlet n = map([1], fn(x) missing end)\n"
        );
        assert!(matches!(
            run(&mut ctx, &bad),
            EmbeddingOutcome::RuntimeError { .. }
        ));
        assert!(matches!(
            run(&mut ctx, "let probe = later\n"),
            EmbeddingOutcome::RuntimeError { .. }
        ));
        assert!(matches!(
            run(&mut ctx, "if total != 6 or len(log) != 3\n  nope\nend\n"),
            EmbeddingOutcome::Completed { .. }
        ));
    }

    /// TEC-AT-06（全体）: callback 本体にループを持つ `map` / `filter` / `each` と、それを関数本体・
    /// builtin の引数・別の callback の中に入れ子にした script を最小 slice（16）で poll したとき、
    /// 1 poll の実行 fuel が上限以内で、Yielded / Resumed が対になり順序が単調。
    #[test]
    fn tec_at_06_e4_poll_fuel_is_bounded_in_callbacks() {
        let engine = Engine::new();
        let work =
            "fn work(n)\n  let i = 0\n  while i < n\n    i = i + 1\n  end\n  return i\nend\n";
        let scripts = [
            "let r = map([200], work)\n",
            "let r = filter([200, 1], fn(x) work(x) > 0 end)\n",
            "each([200], work)\n",
            "fn outer()\n  return map([100, 100], work)\nend\nlet r = outer()\n",
            "let n = len(map([200], work))\n",
            "let r = map([1], fn(x) each([200], work) end)\n",
            "let r = map([100], fn(x) map([100], work) end)\n",
            "let r = each([100], fn(x)\n  each([100], fn(y)\n    work(y)\n  end)\nend)\n",
        ];
        for body in scripts {
            let text = format!("{work}{body}");
            let script = engine.compile(&text).expect("compile");
            let mut ctx = ExecutionContext::new();
            let mut handle = engine
                .create_execution(&script, &mut ctx, ExecutionRequest::new())
                .expect("admit");
            let mut previous = 0;
            let mut polls = 0;
            loop {
                let result = handle.poll(PollSlice { max_fuel: 16 }).expect("poll");
                let fuel = handle.usage().committed.fuel;
                assert!(
                    fuel - previous <= 16 + INTERVAL_FUEL_MAX + first_poll_link_fuel(polls, &text),
                    "1 poll の実行 fuel が上限を超えた: {} > 16 + {INTERVAL_FUEL_MAX}\n{body}",
                    fuel - previous
                );
                previous = fuel;
                polls += 1;
                if let PollResult::Terminal { outcome, .. } = result {
                    assert_eq!(outcome, tsumugi::ExecutionOutcome::Completed, "{body}");
                    break;
                }
            }
            assert!(
                polls > 100 / 16,
                "callback 本体のループの途中で yield している: {polls}\n{body}"
            );
        }

        let sink = Arc::new(InMemoryAuditSink::new());
        let audited = EmbeddingEngine::builder()
            .audit_sink(sink.clone() as Arc<dyn AuditSink>)
            .audit_slice_fuel(16)
            .build()
            .expect("build");
        let text = format!("{work}let r = map([100, 100], fn(x) filter([x], work) end)\n");
        let linked = link(&audited, &text);
        let mut ctx = EmbeddingContext::new(&audited);
        let outcome = audited.run_audited(&linked, &mut ctx, request(CapabilitySet::empty()));
        assert!(matches!(
            outcome.outcome(),
            Some(EmbeddingOutcome::Completed { .. })
        ));
        let mut pending: Option<u64> = None;
        let mut last: Option<u64> = None;
        let mut pairs = 0;
        for envelope in sink.snapshot() {
            match envelope.event {
                AuditEvent::Yielded { poll_index, .. } => {
                    assert!(pending.is_none(), "Yielded が連続した");
                    assert!(
                        last.is_none_or(|prev| poll_index > prev),
                        "poll_index が単調でない"
                    );
                    pending = Some(poll_index);
                    last = Some(poll_index);
                }
                AuditEvent::Resumed { poll_index, .. } => {
                    assert_eq!(pending.take(), Some(poll_index), "Resumed が対にならない");
                    pairs += 1;
                }
                _ => {}
            }
        }
        assert!(pending.is_none());
        assert!(pairs >= 200 / 16, "callback 本体で yield している: {pairs}");
    }

    // =========================================================================
    // fuel-bulk-chunk-yield（execution-control の同名小節、BCY-AT-01〜05）
    // =========================================================================

    /// 2,000 要素の置換（同じ並びを Rust 側でも作る）。
    const BCY_SCALARS_2000: &str =
        "let xs = []\nfor i in range(0, 2000)\n  push(xs, (i * 7919) % 2000)\nend\n";

    /// 小さな List を要素に持つ List（`n` 要素）を作る prelude。
    fn bcy_nested(name: &str, n: usize) -> String {
        format!("let {name} = []\nfor i in range(0, {n})\n  push({name}, [i])\nend\n")
    }

    /// `PollSlice::max_fuel = 16` で terminal まで poll し、(poll ごとの commit 済み fuel の増分と
    /// SliceFuelExhausted で yield したか, terminal の outcome) を返す。
    fn bcy_poll(text: &str) -> (Vec<(u64, bool)>, tsumugi::ExecutionOutcome) {
        let engine = Engine::new();
        let script = engine.compile(text).expect("compile");
        let mut ctx = ExecutionContext::new();
        let mut handle = engine
            .create_execution(&script, &mut ctx, ExecutionRequest::new())
            .expect("admit");
        let mut previous = handle.usage().committed.fuel;
        let mut polls = Vec::new();
        loop {
            let result = handle.poll(PollSlice { max_fuel: 16 }).expect("poll");
            let fuel = handle.usage().committed.fuel;
            let slice_yield = matches!(
                result,
                PollResult::Yielded {
                    reason: tsumugi::YieldReason::SliceFuelExhausted,
                    ..
                }
            );
            polls.push((fuel - previous, slice_yield));
            previous = fuel;
            if let PollResult::Terminal { outcome, .. } = result {
                return (polls, outcome);
            }
        }
    }

    /// 0.21 の `sort` の比較の段 1 回分の fuel（`bulk_step` を走査の段のあとまで回して測る）。
    /// `nested` なら各要素を 1 要素の List にする（比較が List のノードごとに fuel を課金する）。
    fn bcy_compare_stage_fuel(items: Vec<i64>, nested: bool) -> u64 {
        use tsumugi::builtin_core::{BulkStep, bulk_start_sort, bulk_step};
        use tsumugi::value::{Tracked, Value};
        let wrap = |i: i64| {
            if nested {
                Value::List(Tracked::constant(vec![Value::Int(i)]))
            } else {
                Value::Int(i)
            }
        };
        let list = Value::List(Tracked::constant(items.into_iter().map(wrap).collect()));
        let mut budget = tsumugi::budget::BudgetLedger::with_config(BudgetConfig::for_legacy(
            u64::MAX / 2,
            1 << 20,
        ));
        let mut state = bulk_start_sort(&[list], tsumugi::embedding::LanguageRevision::CURRENT, 1)
            .expect("start");
        let mut last = budget.committed_fuel();
        loop {
            let done = matches!(
                bulk_step(&mut state, &mut budget).expect("step"),
                BulkStep::Done(_)
            );
            let now = budget.committed_fuel();
            let stage = now - last;
            last = now;
            if done {
                return stage;
            }
        }
    }

    /// 1 chunk の fuel の上限（小さな List の要素の描画・等価判定と `sort` の走査は 1 / element）。
    const BCY_CHUNK_FUEL: u64 = 256;

    /// yield 可能点に挟まれた区間 1 つの課金の上限（F-2c）。版 2 では statement / expression / operation /
    /// invocation / host call attempt が区間の中で課金され、slice は区間を抜けた最初の yield 可能点で
    /// 判定する（§4.2「yield 可能点に挟まれた区間の slice 超過」）。TEC-AT-06・BCY の script の区間は、
    /// 最も重いもので invocation 5 と host call attempt 10 に式数個を足した程度で、16 を超えない。
    const INTERVAL_FUEL_MAX: u64 = 16;

    /// 最初の poll だけが払う Link フェーズの fuel の上限（版 5 の source の `ceil(bytes / 64)` と AST node、
    /// fuel-bulk-charge-c。最初の slice に入る）。AST node は 1 つにつき source の 1 byte 以上を使うので、
    /// node 数は source の byte 長以下である。2 回目以降の poll は 0。
    fn first_poll_link_fuel(polls: usize, text: &str) -> u64 {
        if polls == 0 {
            text.len() as u64 + (text.len() as u64).div_ceil(64)
        } else {
            0
        }
    }

    /// BCY-AT-01: slice の使用量が builtin の fuel を数え、poll ごとの fuel の増分が
    /// `max_fuel + chunk 1 つ分 + sort の比較の段 1 回分` 以内で、`sort` の文の直後に
    /// `Yielded(SliceFuelExhausted)` になる。
    #[test]
    fn bcy_at_01_slice_usage_counts_builtin_fuel() {
        let order: Vec<i64> = (0..2000).map(|i| (i * 7919) % 2000).collect();
        let compare = bcy_compare_stage_fuel(order, true);
        assert!(
            compare > 16 + BCY_CHUNK_FUEL,
            "比較の段は 1 chunk より重い: {compare}"
        );
        let bound = 16 + BCY_CHUNK_FUEL + compare;
        // 2,000 要素の List の sort（要素は小さな List）と、2,000 個の List を要素に持つ List の join。
        let text = format!(
            "{BCY_SCALARS_2000}let zs = []\nfor x in xs\n  push(zs, [x])\nend\nlet s = sort(zs)\nlet j = join(zs, \",\")\n"
        );
        let (polls, outcome) = bcy_poll(&text);
        assert_eq!(outcome, tsumugi::ExecutionOutcome::Completed);
        for (increment, _) in &polls {
            assert!(*increment <= bound, "1 poll の fuel {increment} > {bound}");
        }
        // 比較の段を含む poll は、`sort` の文の直後の yield 可能点で SliceFuelExhausted になる
        // （従来は slice が count_step だけを数え、比較の段の後も文を続けていた）。
        // `range(0, 2000)` の要素数 2000 は版 3 から 1 回の課金で払う（fuel-bulk-charge-a）。その区間は
        // §4.2 の超過として別に扱い（`max_collection_elements` で有界）、比較の段としては数えない。
        let heavy: Vec<_> = polls
            .iter()
            .filter(|(increment, _)| *increment > 16 + BCY_CHUNK_FUEL + 2000)
            .collect();
        assert_eq!(heavy.len(), 1, "比較の段は 1 回: {heavy:?}");
        assert!(heavy[0].1, "比較の段のあと slice fuel で yield する");
        assert!(
            heavy[0].0 <= compare + 16,
            "比較の段のあとに文を続けない: {} > {}",
            heavy[0].0,
            compare + 16
        );
        // スカラー要素の sort は比較の段が fuel を課金しないが、走査の chunk ごとに yield する。
        let (base, _) = bcy_poll(BCY_SCALARS_2000);
        let (polls, outcome) = bcy_poll(&format!("{BCY_SCALARS_2000}let s = sort(xs)\n"));
        assert_eq!(outcome, tsumugi::ExecutionOutcome::Completed);
        assert!(
            polls.len() - base.len() >= 2000 / 256,
            "{}",
            polls.len() - base.len()
        );

        // index 代入・`pop` の深度の読み直しを含む script: ただ 1 つの最も深い子を浅い値で置き換える・
        // 外すたびに、残りの子 500 個を読み直す fuel が 1 文の中で課金される（semantic-decisions §21.3）。
        // 読み直しも slice の使用量に入るので、1 poll の増分は `16 + 1 文の読み直し分` 以内に収まる
        // （main の数え方〔count_step だけ〕では読み直しを含む文を 1 slice に何文も続けて超える）。
        let children = 500;
        let iterations = 20;
        let text = format!(
            "\
let xs = range(0, {children})
for i in range(0, {iterations})
  xs[0] = [[i]]
  xs[0] = 0
  push(xs, [[i]])
  let p = pop(xs)
end
"
        );
        let (polls, outcome) = bcy_poll(&text);
        assert_eq!(outcome, tsumugi::ExecutionOutcome::Completed);
        let total: u64 = polls.iter().map(|(increment, _)| increment).sum();
        // 反復 1 回につき index 代入で 500、`pop` で 500 の読み直し。
        assert!(
            total >= (iterations * 2 * children) as u64,
            "読み直しが課金されている: {total}"
        );
        // F-2c: 区間 1 つ分の主要 charge point の課金（§4.2）も足す。
        let reread_bound = 16 + children as u64 + 1 + INTERVAL_FUEL_MAX;
        // 最初の poll は Link フェーズの source・AST node の fuel（版 5）も払う。
        for (index, (increment, _)) in polls.iter().enumerate() {
            let bound = reread_bound + first_poll_link_fuel(index, &text);
            assert!(*increment <= bound, "1 poll の fuel {increment} > {bound}");
        }
    }

    /// 監査付き（`audit_slice_fuel(16)`）で実行し、Yielded / Resumed の対と順序を確かめて対の数を返す。
    fn bcy_audit_pairs(text: &str) -> usize {
        let sink = Arc::new(InMemoryAuditSink::new());
        let audited = EmbeddingEngine::builder()
            .audit_sink(sink.clone() as Arc<dyn AuditSink>)
            .audit_slice_fuel(16)
            .build()
            .expect("build");
        let linked = link(&audited, text);
        let mut ctx = EmbeddingContext::new(&audited);
        let outcome = audited.run_audited(&linked, &mut ctx, request(CapabilitySet::empty()));
        assert!(
            matches!(outcome.outcome(), Some(EmbeddingOutcome::Completed { .. })),
            "{text}"
        );
        let mut pending: Option<u64> = None;
        let mut last: Option<u64> = None;
        let mut pairs = 0;
        for envelope in sink.snapshot() {
            match envelope.event {
                AuditEvent::Yielded { poll_index, .. } => {
                    assert!(pending.is_none(), "Yielded が連続した");
                    assert!(
                        last.is_none_or(|prev| poll_index > prev),
                        "poll_index が単調でない"
                    );
                    pending = Some(poll_index);
                    last = Some(poll_index);
                }
                AuditEvent::Resumed { poll_index, .. } => {
                    assert_eq!(pending.take(), Some(poll_index), "Resumed が対にならない");
                    pairs += 1;
                }
                _ => {}
            }
        }
        assert!(pending.is_none());
        pairs
    }

    /// BCY-AT-02: 0.21 の `sort` の走査と、複合要素の `join`・`contains` が builtin の途中の chunk 境界で
    /// yield する（Q4 = A）。スカラー要素の `join` / `contains` は slice fuel では途中で区切れない。
    #[test]
    fn bcy_at_02_chunk_boundaries_yield_inside_builtins() {
        let n: usize = 10_000;
        let min_inside = n.div_ceil(256) - 1;
        let compare = bcy_compare_stage_fuel((0..n as i64).rev().collect(), true);
        let bound = 16 + BCY_CHUNK_FUEL + compare;
        let scalars = format!("let xs = range(0, {n})\nlet r = reverse(xs)\n");
        let nested = bcy_nested("ys", n);
        let cases = [
            (scalars.clone(), "let s = sort(r)\n"),
            (nested.clone(), "let j = join(ys, \",\")\n"),
            (
                nested.clone(),
                format!("let c = contains(ys, [{}])\n", n - 1).leak() as &str,
            ),
        ];
        for (prelude, call) in &cases {
            let (base, _) = bcy_poll(prelude);
            let text = format!("{prelude}{call}");
            let (polls, outcome) = bcy_poll(&text);
            assert_eq!(outcome, tsumugi::ExecutionOutcome::Completed, "{call}");
            let inside = polls.len() - base.len();
            assert!(
                inside >= min_inside,
                "{call}: builtin の途中の yield {inside} < {min_inside}"
            );
            for (increment, _) in &polls {
                assert!(
                    *increment <= bound,
                    "{call}: 1 poll の fuel {increment} > {bound}"
                );
            }
            let pairs = bcy_audit_pairs(&text) - bcy_audit_pairs(prelude);
            assert!(pairs >= min_inside, "{call}: Yielded/Resumed の対 {pairs}");
        }
        // スカラー要素の `join` / `contains` は要素の描画・等価判定が fuel を課金しないので、
        // slice fuel による yield が builtin の途中で起きない（範囲外の記録どおり）。
        for call in ["let j = join(xs, \",\")\n", "let c = contains(xs, -1)\n"] {
            let (base, _) = bcy_poll(&scalars);
            let (polls, outcome) = bcy_poll(&format!("{scalars}{call}"));
            assert_eq!(outcome, tsumugi::ExecutionOutcome::Completed, "{call}");
            assert!(
                polls.len() - base.len() <= 1,
                "{call}: {}",
                polls.len() - base.len()
            );
        }
    }

    /// tree（Rust 再帰の同期経路）と VM を standard の予算で走らせ、(成否と行・メッセージ, stdout,
    /// committed fuel) を返す。
    fn bcy_run_sync(
        text: &str,
        vm: bool,
        revision: tsumugi::embedding::LanguageRevision,
    ) -> (Result<(), (usize, String)>, String, u64) {
        let text = text.to_string();
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let program =
                    tsumugi::parser::Parser::new(tsumugi::lexer::Lexer::new(&text).tokenize())
                        .parse()
                        .expect("parse");
                let config = BudgetConfig::standard(shared_clock().as_ref()).expect("standard");
                let (caps, buffer) = stdout_caps();
                let (result, fuel) = if vm {
                    let chunk = tsumugi::compiler::Compiler::new()
                        .compile(&program)
                        .expect("compile");
                    let mut machine = tsumugi::vm::Vm::with_budget(chunk, config);
                    machine.set_capabilities(caps);
                    machine.set_language_revision(revision);
                    // tree の `Evaluator::run` と同じく Link フェーズで source・AST node を課金する（版 5）。
                    let result = machine
                        .charge_link_graph(text.len() as u64, &program, &[])
                        .and_then(|_tokens| machine.run());
                    (result, machine.budget_usage().committed.fuel)
                } else {
                    let mut evaluator = tsumugi::eval::Evaluator::with_budget(config);
                    evaluator.set_capabilities(caps);
                    evaluator.set_language_revision(revision);
                    let result = evaluator.run(&program, text.len() as u64);
                    (result, evaluator.budget_usage().committed.fuel)
                };
                let stdout =
                    String::from_utf8(buffer.lock().expect("lock").clone()).expect("utf-8");
                (
                    result.map_err(|e| (e.line(), e.message().to_string())),
                    stdout,
                    fuel,
                )
            })
            .expect("spawn")
            .join()
            .expect("join")
    }

    /// 埋め込みの outcome を (成否と行・メッセージ, committed fuel) に畳む。
    fn bcy_fold(outcome: &EmbeddingOutcome) -> (Result<(), (usize, String)>, u64) {
        match outcome {
            EmbeddingOutcome::Completed { usage } => (Ok(()), usage.committed.fuel),
            EmbeddingOutcome::RuntimeError { error, usage }
            | EmbeddingOutcome::BudgetExceeded { error, usage } => (
                Err((
                    error.line.expect("line") as usize,
                    error.safe_message.clone(),
                )),
                usage.committed.fuel,
            ),
            other => panic!("想定外の terminal: {other:?}"),
        }
    }

    /// BCY-AT-03 の比較: 強制 yield（全 chunk 境界）の poll 経路・同期の poll 経路（記録する sink と記録を残さない sink）・
    /// `Evaluator::run`・VM が一致する。強制側の Yielded 回数を返す。
    fn bcy_assert_matches(text: &str) -> usize {
        let (forced, yields) = run_audited(text, true);
        let (plain, _) = run_audited(text, false);
        // outcome は usage（committed fuel・live_heap / peak_heap を含む）ごと比べる。
        assert_eq!(
            forced, plain,
            "監査付き: 強制 yield と同期実行が食い違う\n{text}"
        );
        assert_eq!(run_plain(text, true), run_plain(text, false), "{text}");
        let (result, fuel) = bcy_fold(&forced.outcome);
        let revision = tsumugi::embedding::LanguageRevision::CURRENT;
        for vm in [false, true] {
            let (sync, stdout, sync_fuel) = bcy_run_sync(text, vm, revision);
            assert_eq!(forced.stdout, stdout, "vm={vm}\n{text}");
            assert_eq!(result, sync, "vm={vm}\n{text}");
            assert_eq!(fuel, sync_fuel, "vm={vm}\n{text}");
        }
        yields
    }

    /// BCY-AT-03: BCY-AT-01・02 の script とエラー経路が、強制 yield の poll 経路・同期経路・VM で一致する。
    #[test]
    fn bcy_at_03_chunked_builtins_match_sync_and_vm() {
        let nested = bcy_nested("ys", 1000);
        let scalars = "let xs = range(0, 1000)\n".to_string();
        let scripts = [
            (
                BCY_SCALARS_2000.to_string(),
                "let s = sort(xs)\nprint(s[0], s[1999], len(s))\n",
            ),
            (nested.clone(), "let j = join(ys, \", \")\nprint(len(j))\n"),
            (
                nested.clone(),
                "print(contains(ys, [999]), contains(ys, [1000]))\n",
            ),
            (nested.clone(), "let s = sort(ys)\nprint(s[0], s[999])\n"),
            (
                nested.clone(),
                "let r = reverse(ys)\nprint(contains(r, [700]))\n",
            ),
            // スカラー要素の join / contains（slice fuel では区切れないが強制 yield では区切る）。
            (
                scalars,
                "print(len(join(xs, \"-\")), contains(xs, 999), contains(xs, -1))\n",
            ),
        ];
        for (prelude, call) in &scripts {
            let base = bcy_assert_matches(prelude);
            let text = format!("{prelude}{call}");
            // 強制 yield は builtin の途中の chunk 境界（1,000 要素なら 3 つ以上）でも yield する。
            assert!(bcy_assert_matches(&text) >= base + 3, "{text}");
        }
        // 1 要素が 8 KiB の文字列の List への join: 強制 yield で 16 KiB の chunk 境界ごとに区切る。
        // 8 要素なら 2 要素（16 KiB）ごとの 4 chunk で、1 要素のとき（chunk 1 つ）より builtin の途中の
        // yield がちょうど 3 回多い（要素の途中では区切らない）。
        let join_yields = |elements: usize| {
            let prelude = format!(
                "let s = \"x\"\nfor i in range(0, 13)\n  s = s + s\nend\nlet bigs = [{}]\n",
                vec!["s"; elements].join(", ")
            );
            let base = bcy_assert_matches(&prelude);
            let joined = format!("{prelude}let j = join(bigs, \"\")\nprint(len(j))\n");
            bcy_assert_matches(&joined) - base
        };
        assert_eq!(join_yields(8), join_yields(1) + 3, "16 KiB ごとに区切る");

        // エラー経路。
        let dag = "let a = [1]\nfor i in range(0, 9)\n  a = [a, a]\nend\nlet zs = []\nfor i in range(0, 3000)\n  push(zs, a)\nend\n";
        let errors = [
            // join の途中で total fuel が尽きる（共有 DAG の描画）。
            format!("{dag}print(1)\nlet j = join(zs, \",\")\n"),
            // max_single_string_bytes（8 MiB）を超える。
            "let s = \"x\"\nfor i in range(0, 17)\n  s = s + s\nend\nlet bigs = []\nfor i in range(0, 80)\n  push(bigs, s)\nend\nlet j = join(bigs, \"\")\n".to_string(),
            "print(join([1, 2], 3))\n".to_string(),
            "print(join(5, \",\"))\n".to_string(),
            "print(contains(5, 1))\n".to_string(),
            "print(sort(\"abc\"))\n".to_string(),
            "try\n  print(join([1], 2))\ncatch e\n  print(e)\nend\n".to_string(),
            format!("{nested}print(contains(ys, [300]))\n"),
        ];
        for text in &errors {
            bcy_assert_matches(text);
            let (outcome, _) = run_plain(text, false);
            let failed = !matches!(outcome, EmbeddingOutcome::Completed { .. });
            // `contains` が途中で見つかる経路と、型違いを `try` で捕捉する経路は成功する。
            let succeeds =
                text.ends_with("print(contains(ys, [300]))\n") || text.starts_with("try");
            assert_eq!(failed, !succeeds, "{text}");
        }
        // 予算超過の 2 経路は BudgetExceeded（fuel・単一文字列の上限）。
        for text in &errors[..2] {
            assert!(
                matches!(
                    run_plain(text, false).0,
                    EmbeddingOutcome::BudgetExceeded { .. }
                ),
                "{text}"
            );
        }

        // revision 0.20 の `sort`（描画キーの chunk）: 強制 yield と同期の poll 経路・tree・VM が一致する。
        let text = format!(
            "{nested}let s = sort(ys)\nprint(s[0], s[1], s[999])\nprint(sort([10, 9, 1]))\n"
        );
        let rev = tsumugi::embedding::LanguageRevision::V0_20;
        let run = |forced: bool| {
            let config = tsumugi::EngineConfig {
                language_revision: rev,
                ..tsumugi::EngineConfig::default()
            };
            let engine = EmbeddingEngine::builder()
                .config(config)
                .audit_sink(std::sync::Arc::new(tsumugi::SyncAuditSink::new()))
                .build()
                .expect("build");
            let linked = link(&engine, &text);
            let mut ctx = EmbeddingContext::new(&engine);
            ctx.force_yield_at_every_boundary_for_test(forced);
            let (caps, buffer) = stdout_caps();
            let outcome = engine.run(&linked, &mut ctx, request(caps));
            let stdout = String::from_utf8(buffer.lock().expect("lock").clone()).expect("utf-8");
            (outcome, stdout)
        };
        let forced = run(true);
        assert_eq!(forced, run(false));
        assert!(forced.1.ends_with("[1, 10, 9]\n"), "{}", forced.1);
        let (result, fuel) = bcy_fold(&forced.0);
        for vm in [false, true] {
            let (sync, stdout, sync_fuel) = bcy_run_sync(&text, vm, rev);
            assert_eq!(
                (result.clone(), forced.1.clone(), fuel),
                (sync, stdout, sync_fuel),
                "vm={vm}"
            );
        }
    }

    /// BCY-AT-05: 同期経路（tree の `Evaluator::run` と VM）の `sort` / `join` / `contains` の fuel 値が
    /// 本スライスの前（main）と同じ。値は変更前の main で測った。
    ///
    /// F-2c の版 2 では文・式・invocation などの主要 charge point（§4.1）も課金するので、前置き（prelude）
    /// だけの script の fuel と、builtin を呼ぶ文そのものの主要 charge point の課金（§4.1 の表から手計算）を
    /// 引いた残りを、builtin 自体の fuel として変更前の値と比べる。
    #[test]
    fn bcy_at_05_sync_fuel_values_unchanged() {
        use tsumugi::embedding::LanguageRevision;
        let nested = bcy_nested("ys", 600);
        // (前置き, builtin を呼ぶ文, 版, builtin 自体の fuel, 文の主要 charge point の課金)
        // builtin 自体の fuel は、変更前の値（1799・1200・4000・1200・1208・0。最後だけ版 3 の range の 600 を足した）から前置きの版 1 の課金
        // （ループの反復 600 回、`BCY_SCALARS_2000` は 2,000 回）を引いたもの。
        // `let s = sort(ys)`: 文 1・call 式 1・invocation 5・引数 1・assignment 1 = 9。
        // `let j = join(ys, ",")`: 引数が 1 つ多く 10。`let c = contains(ys, [599])`: 引数 [599] が 2 で 11、2 文で 22。
        // `let xs = range(0, 600)` 10（結果の要素 600 は builtin 自体の fuel）・`let j = join(xs, ",")` 10・`let c = contains(xs, -1)`（`-1` は単項演算 3）12。
        // 版 4（fuel-bulk-charge-b）から `join` は UTF-8 payload の `ceil(bytes / 64)` も払う: 区切りの literal `","` の
        // copy 1・区切りの走査 1・結果の body の copy（`[0],[1],…,[599]` の 3,489 byte で 55、`0,1,…,599` の 2,289 byte で 36）。
        let cases: [(String, String, LanguageRevision, u64, u64); 6] = [
            (
                nested.clone(),
                "let s = sort(ys)\n".to_string(),
                LanguageRevision::CURRENT,
                // 版 7（fuel-bulk-charge-b3）から `sort` は自前の安定マージソートで整列し、比較の回数がその手順で
                // 決まる（整列済みの 600 要素で std の 599 回から増えた。1199 → 3260）。
                3260,
                9 + 5,
            ),
            (
                nested.clone(),
                "let s = sort(ys)\n".to_string(),
                LanguageRevision::V0_20,
                // 版 7（fuel-bulk-charge-b3）から描画キーの比較 1 回ごとに `ceil(min / 64)`（ここでは 1）を払い、
                // 整列は自前の安定マージソートで行う（600 → 3752）。
                3752,
                9 + 5,
            ),
            (
                BCY_SCALARS_2000.to_string(),
                "let s = sort(xs)\n".to_string(),
                LanguageRevision::CURRENT,
                4000 - 2000,
                9 + 4,
            ),
            (
                nested.clone(),
                "let j = join(ys, \",\")\n".to_string(),
                LanguageRevision::CURRENT,
                1200 - 600 + 1 + 1 + 55,
                10 + 6,
            ),
            (
                nested.clone(),
                "let c = contains(ys, [599])\nlet d = contains(ys, [7])\n".to_string(),
                LanguageRevision::CURRENT,
                1208 - 600,
                22 + 13,
            ),
            (
                String::new(),
                "let xs = range(0, 600)\nlet j = join(xs, \",\")\nlet c = contains(xs, -1)\n"
                    .to_string(),
                LanguageRevision::CURRENT,
                // `range(0, 600)` の結果の要素数 600（版 3 から、fuel-bulk-charge-a）と、版 4 の `join` の
                // UTF-8 payload（区切りの literal 1・走査 1・結果の body 36）。
                600 + 1 + 1 + 36,
                32 + 18,
            ),
        ];
        let mut got = Vec::new();
        for (prelude, stmt, revision, _, main_charge) in &cases {
            for vm in [false, true] {
                let text = format!("{prelude}{stmt}");
                let (result, _, fuel) = bcy_run_sync(&text, vm, *revision);
                assert!(result.is_ok(), "{text}");
                let (base_result, _, base_fuel) = bcy_run_sync(prelude, vm, *revision);
                assert!(base_result.is_ok(), "{prelude}");
                got.push(fuel - base_fuel - main_charge);
            }
        }
        let expected: Vec<u64> = cases.iter().flat_map(|c| [c.3, c.3]).collect();
        assert_eq!(got, expected);
    }

    /// BCY-AT-04（engine 分）: context の変数へ書き込んだあと bulk builtin の途中で yield させても
    /// submission journal が保たれ、成功で commit、chunk の途中の予算超過で rollback される。
    #[test]
    fn bcy_at_04_transaction_spans_yields_inside_bulk_builtins() {
        // 予算超過（強制 yield で全 chunk 境界を跨ぐ）。
        let engine = EmbeddingEngine::builder()
            .audit_sink(std::sync::Arc::new(tsumugi::SyncAuditSink::new()))
            .build()
            .expect("build");
        let mut ctx = EmbeddingContext::new(&engine);
        ctx.force_yield_at_every_boundary_for_test(true);
        let run = |ctx: &mut EmbeddingContext, text: &str| {
            let linked = link(&engine, text);
            engine.run(&linked, ctx, request(CapabilitySet::empty()))
        };
        let prelude = format!("let total = 0\n{}", bcy_nested("ys", 600));
        assert!(matches!(
            run(&mut ctx, &prelude),
            EmbeddingOutcome::Completed { .. }
        ));
        assert!(matches!(
            run(
                &mut ctx,
                "total = 6\nlet j = join(ys, \",\")\nlet s = sort(ys)\n"
            ),
            EmbeddingOutcome::Completed { .. }
        ));
        assert!(matches!(
            run(
                &mut ctx,
                "if total != 6 or len(s) != 600 or len(j) == 0\n  nope\nend\n"
            ),
            EmbeddingOutcome::Completed { .. }
        ));
        let dag = "let a = [1]\nfor i in range(0, 9)\n  a = [a, a]\nend\nlet zs = []\nfor i in range(0, 3000)\n  push(zs, a)\nend\n";
        let bad = format!("total = 100\nlet later = 2\n{dag}let j2 = join(zs, \",\")\n");
        assert!(matches!(
            run(&mut ctx, &bad),
            EmbeddingOutcome::BudgetExceeded { .. }
        ));
        assert!(matches!(
            run(&mut ctx, "let probe = later\n"),
            EmbeddingOutcome::RuntimeError { .. }
        ));
        assert!(matches!(
            run(&mut ctx, "if total != 6\n  nope\nend\n"),
            EmbeddingOutcome::Completed { .. }
        ));

        // cancel の rollback は src/engine.rs の単体テスト（bcy_at_04_cancel_inside_bulk_builtin_rolls_back）。
    }
}

// =============================================================================
// fix-handle-execution-rollback: handle 経路の transaction（execution-control §9.1・§10）
// =============================================================================

fn her_prepared_context(engine: &Engine) -> ExecutionContext {
    let mut context = ExecutionContext::new();
    let script = engine.compile("let a = 1\nlet xs = [1]\n").unwrap();
    assert_eq!(
        engine.execute(&script, &mut context),
        Ok(ExecutionOutcome::Completed)
    );
    context
}

/// `a == 1`・`len(xs) == 1` が成り立ち、`b` が未定義であること（後続の `execute` で確かめる）。
fn her_assert_rolled_back(engine: &Engine, context: &mut ExecutionContext) {
    let ok = engine
        .compile("if a != 1 or len(xs) != 1\n  nope\nend\n")
        .unwrap();
    assert_eq!(
        engine.execute(&ok, context),
        Ok(ExecutionOutcome::Completed)
    );
    let b = engine.compile("let c = b\n").unwrap();
    assert!(engine.execute(&b, context).is_err(), "b は未定義");
}

// HER-AT-01（予算超過の rollback は src/engine.rs の単体テストで確かめる）
#[test]
fn her_at_01_execute_error_rolls_back_language_state() {
    let engine = Engine::new();
    let mut context = her_prepared_context(&engine);
    let failing = engine
        .compile("a = 10\nlet b = 2\npush(xs, 2)\nnope\n")
        .unwrap();
    assert!(engine.execute(&failing, &mut context).is_err());
    her_assert_rolled_back(&engine, &mut context);
}

// HER-AT-02（RuntimeError。cancel・deadline は src/engine.rs の単体テスト）
#[test]
fn her_at_02_runtime_error_across_yields_rolls_back_for_create_and_start() {
    let engine = Engine::new();
    let source = "a = 10\nlet b = 2\nlet i = 0\nwhile i < 100\n  i = i + 1\nend\nnope\n";
    let script = engine.compile(source).unwrap();
    for use_start in [false, true] {
        let mut context = her_prepared_context(&engine);
        {
            let mut handle = if use_start {
                engine.start(&script, &mut context, ExecutionRequest::new())
            } else {
                engine.create_execution(&script, &mut context, ExecutionRequest::new())
            }
            .expect("admit");
            let mut yields = 0;
            let outcome = loop {
                match handle.poll(PollSlice { max_fuel: 16 }).unwrap() {
                    PollResult::Yielded { .. } => yields += 1,
                    PollResult::Terminal { outcome, .. } => break outcome,
                    other => panic!("想定外: {other:?}"),
                }
            };
            assert!(yields >= 2);
            assert!(matches!(outcome, ExecutionOutcome::RuntimeError { .. }));
        }
        her_assert_rolled_back(&engine, &mut context);
    }
}

// HER-AT-03（drop の rollback は src/engine.rs の単体テストで確かめる。token の cancel はここでも見る）
#[test]
fn her_at_03_nonterminal_drop_cancels_token() {
    let engine = Engine::new();
    let script = engine
        .compile("a = 10\nlet b = 2\nlet i = 0\nwhile i < 100\n  i = i + 1\nend\n")
        .unwrap();
    let mut context = her_prepared_context(&engine);
    let token = {
        let mut handle = engine
            .create_execution(&script, &mut context, ExecutionRequest::new())
            .unwrap();
        let _ = handle.poll(PollSlice { max_fuel: 16 }).unwrap();
        handle.cancellation_token()
    };
    assert!(token.is_cancelled());
}

// HER-AT-04
#[test]
fn her_at_04_success_terminals_commit_and_outcome_classes_are_unchanged() {
    use tsumugi::{CapabilitySet, ProcessExit};
    let engine = Engine::new();
    let poll_all = |script: &tsumugi::CompiledScript, context: &mut ExecutionContext| {
        let mut handle = engine
            .create_execution(script, context, ExecutionRequest::new())
            .unwrap();
        loop {
            if let PollResult::Terminal { outcome, .. } =
                handle.poll(PollSlice { max_fuel: 16 }).unwrap()
            {
                return outcome;
            }
        }
    };

    // Completed と、try で catch したあとの Completed は commit する。
    let mut context = her_prepared_context(&engine);
    let script = engine
        .compile("a = 10\nlet b = 2\npush(xs, 2)\ntry\n  nope\ncatch e\n  b = 3\nend\n")
        .unwrap();
    assert_eq!(poll_all(&script, &mut context), ExecutionOutcome::Completed);
    let check = engine
        .compile("if a != 10 or b != 3 or len(xs) != 2\n  nope\nend\n")
        .unwrap();
    assert_eq!(
        engine.execute(&check, &mut context),
        Ok(ExecutionOutcome::Completed)
    );

    // exit の ProcessExit は commit する。
    let mut context = her_prepared_context(&engine);
    context.set_capabilities(
        CapabilitySet::builder()
            .process_exit(ProcessExit::new(std::num::NonZeroU128::new(1).unwrap()))
            .unwrap()
            .build(),
    );
    let script = engine.compile("a = 10\nlet b = 2\nexit(3)\n").unwrap();
    let _ = poll_all(&script, &mut context);
    assert_eq!(context.take_pending_exit(), Some(3));
    assert_eq!(
        engine.execute(&check_a_b(&engine), &mut context),
        Ok(ExecutionOutcome::Completed)
    );

    // Link の失敗は LinkError のまま、context を変えず、解決マーカーも残さない。
    let mut context = her_prepared_context(&engine);
    let link = engine.compile("import \"__no_such_module__\"\n").unwrap();
    for _ in 0..2 {
        assert!(matches!(
            poll_all(&link, &mut context),
            ExecutionOutcome::LinkError { .. }
        ));
    }
    her_assert_rolled_back(&engine, &mut context);

    // execute_repl_submission の Link の失敗は今と同じく Err。
    assert!(engine.execute_repl_submission(&link, &mut context).is_err());
    her_assert_rolled_back(&engine, &mut context);
}

fn check_a_b(engine: &Engine) -> tsumugi::CompiledScript {
    engine
        .compile("if a != 10 or b != 2\n  nope\nend\n")
        .unwrap()
}

/// HIL-AT-04（経路の削除）: `src/` に評価器内蔵の import loader の定義・参照（コメントを含む）が無く、
/// import 用のサンドボックス検査（`src/sandbox.rs`）も無い。
#[test]
fn hil_at_04_internal_import_loader_is_removed() {
    fn visit(dir: &std::path::Path, hits: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("src を読める") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                visit(&path, hits);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = std::fs::read_to_string(&path).expect("UTF-8 の source");
                // 検索語は連結して書き、このテスト自身に一致しないようにする。
                let needle = ["Module", "Loader"].concat();
                if text.contains(&needle) {
                    hits.push(path.display().to_string());
                }
            }
        }
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut hits = Vec::new();
    visit(&src, &mut hits);
    assert!(
        hits.is_empty(),
        "import loader の参照が残っている: {hits:?}"
    );
    assert!(
        !src.join("sandbox.rs").exists(),
        "import 用の検査（sandbox.rs）が残っている"
    );
}

/// audit-sink-required（ASR-AT-01、determinism-and-audit §1.1・embedding-api §3）: 監査 sink を設定しない
/// `EngineBuilder::build` は、`TreeWalk` と `VmExperimental` の両方で `ConfigError::AuditSinkRequired` になる。
/// 既存の検査（実験 backend の未許可・空でない host function registry と VM）は従来どおりそれぞれの error を
/// 先に返す。sink を設定すれば両 backend で build できる。
mod audit_sink_required {
    use std::sync::Arc;
    use tsumugi::{
        AuditSink, Backend, ConfigError, EmbeddingEngine, EngineBuilder, EngineConfig,
        LanguageRevision, SyncAuditSink,
    };

    fn builder(backend: Backend) -> EngineBuilder {
        EmbeddingEngine::builder().config(EngineConfig {
            backend,
            language_revision: LanguageRevision::CURRENT,
            audit_sink: None,
            audit_slice_fuel: None,
        })
    }

    fn sink() -> Arc<dyn AuditSink> {
        Arc::new(SyncAuditSink::new())
    }

    fn one_host_function_registry() -> tsumugi::HostFunctionRegistry {
        struct H(tsumugi::HostFunctionDescriptor);
        impl tsumugi::HostFunction for H {
            fn descriptor(&self) -> &tsumugi::HostFunctionDescriptor {
                &self.0
            }
            fn call(
                &self,
                _arguments: &[tsumugi::Value],
            ) -> Result<tsumugi::Value, tsumugi::HostCallError> {
                Ok(tsumugi::Value::Int(1))
            }
        }
        tsumugi::HostFunctionRegistry::builder()
            .register(Arc::new(H(tsumugi::HostFunctionDescriptor {
                id: tsumugi::HostFunctionId::new(std::num::NonZeroU128::new(1).expect("id")),
                name: "h".to_string(),
                arity: tsumugi::HostArity::Exact(1),
                cost: tsumugi::HostCost::default(),
                argument_audit: Vec::new(),
                result_audit: tsumugi::AuditValuePolicy::Omit,
                may_block: false,
            })))
            .expect("register")
            .build()
            .expect("build registry")
    }

    #[test]
    fn asr_at_01_build_without_sink_is_rejected_on_both_backends() {
        // sink 未設定は backend によらず AuditSinkRequired。
        assert_eq!(
            builder(Backend::TreeWalk).build().err(),
            Some(ConfigError::AuditSinkRequired)
        );
        assert_eq!(
            EmbeddingEngine::builder().build().err(),
            Some(ConfigError::AuditSinkRequired),
            "既定の builder（TreeWalk）も sink 無しは拒否する"
        );
        assert_eq!(
            builder(Backend::VmExperimental)
                .allow_experimental_backend(true)
                .build()
                .err(),
            Some(ConfigError::AuditSinkRequired)
        );
    }

    #[test]
    fn asr_at_01_existing_checks_keep_their_errors() {
        // VmExperimental を許可していない: sink の有無によらず従来の error。
        for with_sink in [false, true] {
            let mut b = builder(Backend::VmExperimental);
            if with_sink {
                b = b.audit_sink(sink());
            }
            assert_eq!(
                b.build().err(),
                Some(ConfigError::ExperimentalBackendNotEnabled),
                "with_sink={with_sink}"
            );
        }
        // 空でない host function registry と VmExperimental: sink の有無によらず従来の error。
        for with_sink in [false, true] {
            let mut b = builder(Backend::VmExperimental)
                .allow_experimental_backend(true)
                .host_functions(one_host_function_registry());
            if with_sink {
                b = b.audit_sink(sink());
            }
            assert_eq!(
                b.build().err(),
                Some(ConfigError::HostFunctionsWithExperimentalBackend),
                "with_sink={with_sink}"
            );
        }
    }

    #[test]
    fn asr_at_01_build_with_sink_succeeds_on_both_backends() {
        let tree = builder(Backend::TreeWalk)
            .audit_sink(sink())
            .build()
            .expect("sink を設定した TreeWalk は build できる");
        assert_eq!(tree.config().backend, Backend::TreeWalk);
        let vm = builder(Backend::VmExperimental)
            .allow_experimental_backend(true)
            .audit_sink(sink())
            .build()
            .expect("sink を設定した VmExperimental は build できる");
        assert_eq!(vm.config().backend, Backend::VmExperimental);
    }
}

// =============================================================================
// EMB-AT-06・EGL-AT-03（phase1-emb-gate-engine-lifecycle）: poll していない handle の drop は命令 0
// （EGL-AT-05 の gate の 4 行は docs/phase-gates.toml と tests/phase_gates_contract.rs が確かめる）
// =============================================================================

/// 呼び出し回数を数える同期の host function `h`（引数 0 個、`Int(1)` を返す）。
struct CountingHostFunction {
    descriptor: tsumugi::HostFunctionDescriptor,
    calls: Arc<AtomicUsize>,
}

impl tsumugi::HostFunction for CountingHostFunction {
    fn descriptor(&self) -> &tsumugi::HostFunctionDescriptor {
        &self.descriptor
    }
    fn call(&self, _arguments: &[Value]) -> Result<Value, tsumugi::HostCallError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Value::Int(1))
    }
}

/// poll していない `Created`（`create_execution`）と `Linked`（`start`）の handle を drop しても、
/// host function の呼び出しは 0 で、drop の前の fuel も 0（script の命令を走らせていない）。
/// drop のあとの同じ context の再利用（EMB-AT-06 の (b)）は、今の main では context で共有する
/// cancel token が cancel されて `Cancelled` になる（issue #363）ので確かめない。
/// 再利用は `fix-handle-execution-cancel-token`（HCT-AT-01）で満たす。binding が増えないことは
/// `src/engine.rs` の `emb_at_06_unpolled_handle_drop_leaves_no_binding` が確かめる。
#[test]
fn emb_at_06_unpolled_handle_drop_runs_no_instruction() {
    let engine = Engine::new();
    let script = engine.compile("let a = 1\nlet r = h()\n").unwrap();
    let id = host_fn_id(1);
    for use_start in [false, true] {
        let calls = Arc::new(AtomicUsize::new(0));
        let registry = HostFunctionRegistry::builder()
            .register(Arc::new(CountingHostFunction {
                descriptor: HostFunctionDescriptor {
                    id,
                    name: "h".to_string(),
                    arity: tsumugi::HostArity::Exact(0),
                    cost: tsumugi::HostCost::default(),
                    argument_audit: Vec::new(),
                    result_audit: tsumugi::AuditValuePolicy::Omit,
                    may_block: false,
                },
                calls: Arc::clone(&calls),
            }))
            .expect("register")
            .build()
            .expect("build");
        let mut ctx = ExecutionContext::new();
        ctx.set_host_registry(Arc::new(registry));
        ctx.set_capabilities(
            CapabilitySet::builder()
                .grant_host_function(id)
                .expect("grant")
                .build(),
        );
        {
            let handle = if use_start {
                engine.start(&script, &mut ctx, ExecutionRequest::new())
            } else {
                engine.create_execution(&script, &mut ctx, ExecutionRequest::new())
            }
            .expect("admit");
            let expected = if use_start {
                ExecutionState::Linked
            } else {
                ExecutionState::Created
            };
            assert_eq!(handle.state(), expected);
            assert_eq!(handle.usage().committed.fuel, 0, "poll 前の fuel は 0");
            // ここで poll せずに drop する。
        }
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "poll していない handle の drop で host function は呼ばれない (use_start={use_start})"
        );
    }
}

// =============================================================================
// phase1-emb-gate-rollback-scheduler（embedding-api §15 の EMB-AT-07・EMB-AT-08 を、scheduler の
// `Engine` の `create_execution`＋`poll` の経路で確かめる統合テスト。ERS-AT-01・ERS-AT-03）
//
// scheduler の fuel は execution ごとに据え直されず同じ context で累積するので、case ごとに新しい
// context を作り、ループの回数を絞って 1,000,000 に収める。
//
// ERS-AT-05（gate の行）: このテストと `src/engine.rs` の単体テスト（ERS-AT-02・ERS-AT-04）を
// `docs/phase-gates.toml` の EMB-AT-07・EMB-AT-08 の行の `tests` に並べ、`tests/phase_gates_contract.rs` が確かめる。
// =============================================================================

/// stdout を buffer へ写す capturing な Output。
struct EmbGateCapture(Arc<Mutex<Vec<u8>>>);

impl tsumugi::Output for EmbGateCapture {
    fn policy_id(&self) -> std::num::NonZeroU128 {
        std::num::NonZeroU128::new(1).expect("non-zero")
    }
    fn write_all(&self, bytes: &[u8]) -> Result<(), tsumugi::AdapterError> {
        self.0.lock().expect("lock").extend_from_slice(bytes);
        Ok(())
    }
    fn flush(&self) -> Result<(), tsumugi::AdapterError> {
        Ok(())
    }
}

/// scheduler の gate のテストの context。module resolver・`ProcessExit`・stdout の `Capture`・
/// 一時 dir を `@data` に Read + Write + Create で grant した filesystem を 1 つの `CapabilitySet` で渡す。
struct EmbGateRig {
    context: ExecutionContext,
    stdout: Arc<Mutex<Vec<u8>>>,
    dir: std::path::PathBuf,
}

impl EmbGateRig {
    fn new(tag: &str, modules: &[(&str, &str)]) -> Self {
        use std::collections::BTreeSet;
        use std::num::NonZeroU128;
        use tsumugi::{
            CapabilitySet, FilesystemCapability, FilesystemRoot, FsOperation, MountName,
            OsDirectoryHandle, ProcessExit, SymlinkPolicy,
        };
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "tsg-emb-gate-sched-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");

        let pid = NonZeroU128::new(1).expect("non-zero");
        let ops: BTreeSet<FsOperation> =
            [FsOperation::Read, FsOperation::Write, FsOperation::Create]
                .into_iter()
                .collect();
        let handle = OsDirectoryHandle::new(dir.clone(), pid, SymlinkPolicy::DenyAll);
        let root = FilesystemRoot::new(
            MountName::new("data").expect("mount"),
            pid,
            ops,
            SymlinkPolicy::DenyAll,
            Arc::new(handle),
        )
        .expect("root");
        let (resolver, _calls) = counting_resolver::CountingResolver::new(modules);
        let stdout = Arc::new(Mutex::new(Vec::new()));
        let caps = CapabilitySet::builder()
            .module_resolver(Arc::new(resolver))
            .expect("module_resolver の grant")
            .process_exit(ProcessExit::new(NonZeroU128::new(1).expect("non-zero")))
            .expect("process_exit の grant")
            .stdout(Arc::new(EmbGateCapture(Arc::clone(&stdout))))
            .expect("stdout の grant")
            .filesystem(FilesystemCapability::new(vec![root]).expect("fs"))
            .expect("filesystem の grant")
            .build();
        let mut context = ExecutionContext::new();
        context.set_capabilities(caps);
        Self {
            context,
            stdout,
            dir,
        }
    }

    /// `create_execution`＋`poll` で terminal まで回す。
    fn poll(&mut self, engine: &Engine, text: &str) -> ExecutionOutcome {
        let script = engine.compile(text).expect("compile");
        let mut handle = engine
            .create_execution(&script, &mut self.context, ExecutionRequest::new())
            .expect("admit");
        loop {
            if let PollResult::Terminal { outcome, .. } =
                handle.poll(PollSlice { max_fuel: 16 }).expect("poll")
            {
                return outcome;
            }
        }
    }

    /// 同期 `execute`（前の状態を作る execution と probe にだけ使う）。
    fn execute(
        &mut self,
        engine: &Engine,
        text: &str,
    ) -> Result<ExecutionOutcome, tsumugi::error::TsumugiError> {
        let script = engine.compile(text).expect("compile");
        engine.execute(&script, &mut self.context)
    }

    /// stdout の buffer を取り出して空にする。
    fn take_stdout(&self) -> String {
        let bytes = std::mem::take(&mut *self.stdout.lock().expect("lock"));
        String::from_utf8(bytes).expect("utf8")
    }
}

impl Drop for EmbGateRig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EmbSched07 {
    Completed,
    Exited,
    RuntimeError,
    LinkError,
}

/// 2 回目の execution: 関数の呼び出しの中の `try` の本体の中のループの中で terminal にする。
fn emb_sched_07_source(stop: EmbSched07) -> String {
    let step = match stop {
        EmbSched07::Completed | EmbSched07::LinkError => {
            "      if i == 3\n        break\n      end\n"
        }
        EmbSched07::Exited => "      if i == 3\n        exit(3)\n      end\n",
        // try の本体の error は catch されるので、catch の中で未捕捉の error を起こす。
        EmbSched07::RuntimeError => "      if i == 3\n        let bad = 1 / 0\n      end\n",
    };
    let handler = match stop {
        EmbSched07::RuntimeError => "    let worse = missing_name\n",
        _ => "    let handled = 1\n",
    };
    let imports = match stop {
        // 解決できる module と解決できない module の 2 つの import（link_graph の失敗）。
        EmbSched07::LinkError => "import \"ok.tsg\"\nimport \"missing.tsg\"\n",
        _ => "",
    };
    format!(
        "{imports}fn work(n)\n  let secret_local = n + 1\n  try\n    let i = 0\n    while i < 10\n      i = i + 1\n{step}    end\n  catch e\n{handler}  end\n  return secret_local\nend\nwork(1)\n"
    )
}

/// ERS-AT-01: scheduler の `Engine` の `create_execution`＋`poll` で、`Completed`・`Exited`・`RuntimeError`・
/// `LinkError`（`link_graph` の失敗）のあと、別の execution から前の execution の関数の local
/// （`secret_local`）は見えず（`Name` の `RuntimeError`）、別の probe の `try` の外の未捕捉 error は
/// `RuntimeError` で返り（前の handler が捕まえない）その trace に前の関数（`work`）の frame が現れず、
/// 同じ context の次の execution が `Completed` に達する。`LinkError` では 2 回目の文は 1 つも走らないので、
/// frame に入る前の terminal での観測で、実行中の frame の巻き戻しの裏付けではない。
#[test]
fn emb_at_07_scheduler_frame_clean_and_reuse_after_terminal() {
    use tsumugi::error::{ErrorKind, TsumugiError};
    let engine = Engine::new();
    for stop in [
        EmbSched07::Completed,
        EmbSched07::Exited,
        EmbSched07::RuntimeError,
        EmbSched07::LinkError,
    ] {
        let case = format!("{stop:?}");
        let mut rig = EmbGateRig::new("07", &[("@default/ok.tsg", "let from_ok = 1\n")]);
        assert_eq!(
            rig.execute(&engine, "let base = 1\n"),
            Ok(ExecutionOutcome::Completed),
            "{case}: 1 回目"
        );

        // 2 回目: 関数の呼び出しの中の `try` の本体のループの中で terminal にする。
        let outcome = rig.poll(&engine, &emb_sched_07_source(stop));
        match (stop, &outcome) {
            (EmbSched07::Completed, ExecutionOutcome::Completed) => {}
            (EmbSched07::Exited, _) => {
                assert_eq!(
                    rig.context.take_pending_exit(),
                    Some(3),
                    "{case}: {outcome:?}"
                );
            }
            (EmbSched07::RuntimeError, ExecutionOutcome::RuntimeError { error }) => {
                assert_eq!(error.kind(), Some(ErrorKind::Name), "{case}: {error:?}");
            }
            (EmbSched07::LinkError, ExecutionOutcome::LinkError { error }) => {
                assert_eq!(error.error_type(), "import", "{case}: {error:?}");
            }
            _ => panic!("{case}: 2 回目: {outcome:?}"),
        }

        // 3 回目（probe）: 前の execution の関数の local は見えない（Name の RuntimeError）。
        match rig.poll(&engine, "let probe = secret_local\n") {
            ExecutionOutcome::RuntimeError { error } => {
                assert_eq!(error.kind(), Some(ErrorKind::Name), "{case}: {error:?}");
            }
            other => panic!("{case}: Name の RuntimeError を期待: {other:?}"),
        }

        // 4 回目（別の probe）: `try` の外の未捕捉 error は前の handler に捕まらず RuntimeError で返り、
        // その trace に前の execution の関数（work）の frame が現れない。
        match rig.poll(&engine, "fn g()\n  let z = 1 / 0\nend\ng()\n") {
            ExecutionOutcome::RuntimeError { error } => {
                assert_eq!(
                    error.kind(),
                    Some(ErrorKind::ZeroDivision),
                    "{case}: {error:?}"
                );
                let TsumugiError::Runtime { trace, .. } = &error else {
                    panic!("{case}: runtime error を期待: {error:?}");
                };
                let names: Vec<&str> = trace.iter().map(|frame| frame.name.as_str()).collect();
                assert!(names.contains(&"g"), "{case}: trace: {names:?}");
                assert!(!names.contains(&"work"), "{case}: trace: {names:?}");
            }
            other => panic!("{case}: ZeroDivision の RuntimeError を期待: {other:?}"),
        }

        // 最後の execution は Completed に達する。
        assert_eq!(
            rig.poll(&engine, "let ok = base + 1\n"),
            ExecutionOutcome::Completed,
            "{case}: 次の execution"
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EmbSched08 {
    Completed,
    Exited,
    CaughtCompleted,
    CaughtExited,
    RuntimeError,
    LinkError,
}

impl EmbSched08 {
    fn commits(self) -> bool {
        matches!(
            self,
            EmbSched08::Completed
                | EmbSched08::Exited
                | EmbSched08::CaughtCompleted
                | EmbSched08::CaughtExited
        )
    }
}

/// module `a`・`b` の top-level は stdout に名前を出す（module marker の観測）。
const EMB_SCHED_08_MODULES: &[(&str, &str)] = &[
    ("@default/a.tsg", "print(\"a\")\n"),
    ("@default/b.tsg", "print(\"b\")\n"),
];

/// 1 回目: 5 種（binding・captured cell・List/Dict・function・import 済み module marker）を作る。
const EMB_SCHED_08_SETUP: &str = "import \"a.tsg\"\n\
    fn make()\n  let n = 0\n  fn inc()\n    n = n + 1\n    return n\n  end\n  return inc\nend\n\
    let get = make()\n\
    let x = 1\n\
    let xs = [1, 2]\n\
    let ys = [1, 2]\n\
    let d = {\"a\": 1}\n\
    let nested = [[1], [2]]\n\
    fn f()\n  return 1\nend\n";

/// 2 回目の書き換え（binding の代入・新規の `let`・captured cell・index 代入・`push`・`pop`・
/// 入れ子の index 代入・Dict の key の追加）。
const EMB_SCHED_08_MUTATE: &str = "x = 5\n\
    let y = 7\n\
    get()\n\
    xs[0] = 9\n\
    push(xs, 3)\n\
    pop(ys)\n\
    nested[0] = [8, 9]\n\
    d[\"b\"] = 2\n";

/// `try` の本体で書き換えて error を起こし、`catch` の中でも書き換える形（新規の `let` は block の
/// scope に入らないよう `try` の前に置く）。
const EMB_SCHED_08_MUTATE_CAUGHT: &str = "let y = 7\ntry\n  x = 5\n  get()\n  xs[0] = 9\n  let boom = 1 / 0\n\
    catch e\n  push(xs, 3)\n  pop(ys)\n  nested[0] = [8, 9]\n  d[\"b\"] = 2\nend\n";

/// function の再定義。
const EMB_SCHED_08_REDEFINE: &str = "fn f()\n  return 2\nend\n";

/// 3 回目（probe）: 2 回目の前の値か後の値かで分岐して、違えば未定義の名前で RuntimeError にする。
const EMB_SCHED_08_PROBE_BEFORE: &str = "let got = get()\n\
    if x != 1 or got != 1 or xs[0] != 1 or len(xs) != 2 or len(ys) != 2 or nested[0][0] != 1 or len(nested[0]) != 1 or len(d) != 1 or f() != 1\n  nope\nend\n";
const EMB_SCHED_08_PROBE_AFTER: &str = "let got = get()\n\
    if x != 5 or y != 7 or got != 2 or xs[0] != 9 or len(xs) != 3 or len(ys) != 1 or nested[0][0] != 8 or len(nested[0]) != 2 or d[\"b\"] != 2 or f() != 2\n  nope\nend\n";

/// ERI-AT-01 / ERS-AT-03: scheduler の `Engine` の `create_execution`＋`poll` で、`Completed`・`Exited`・catch のあとの
/// `Completed`・`Exited` は 5 種をすべて commit し、`RuntimeError`・`LinkError`（`link_graph` の失敗）は
/// 5 種をすべて execution 開始時点へ戻す（`LinkError` で戻すのは、走らない書き換えの文と、その execution の
/// Link で展開しかけた module marker）。(e) `LinkError` 以外の 5 case では、完了済みの外部 I/O
/// （stdout と filesystem の書き込み）が terminal のあとも残る。`LinkError` では文が走らず、terminal の前に
/// 完了した外部 I/O が無い（stdout が空で file が無い）ことを観測する。
#[test]
fn emb_at_08_scheduler_terminals_commit_or_roll_back_all_language_state() {
    let engine = Engine::new();
    for stop in [
        EmbSched08::Completed,
        EmbSched08::Exited,
        EmbSched08::CaughtCompleted,
        EmbSched08::CaughtExited,
        EmbSched08::RuntimeError,
        EmbSched08::LinkError,
    ] {
        let case = format!("{stop:?}");
        let mut rig = EmbGateRig::new("08", EMB_SCHED_08_MODULES);

        // 1 回目: 5 種を作って Completed にする。
        assert_eq!(
            rig.execute(&engine, EMB_SCHED_08_SETUP),
            Ok(ExecutionOutcome::Completed),
            "{case}: 1 回目"
        );
        assert_eq!(rig.take_stdout(), "a\n", "{case}: 1 回目の stdout");

        // 2 回目: まだ import していない module `b` の import を含めて 5 種をすべて書き換え、case ごとの終わり方にする。
        let imports = match stop {
            EmbSched08::LinkError => "import \"b.tsg\"\nimport \"missing.tsg\"\n",
            _ => "import \"b.tsg\"\n",
        };
        // (e) の case: 書き換えの前に、完了済みの外部 I/O（stdout と filesystem の書き込み）を置く。
        let effects = "print(\"side\")\nwrite_file(\"@data/w.txt\", \"w\")\n";
        let mutate = match stop {
            EmbSched08::CaughtCompleted | EmbSched08::CaughtExited => EMB_SCHED_08_MUTATE_CAUGHT,
            _ => EMB_SCHED_08_MUTATE,
        };
        let tail = match stop {
            EmbSched08::Exited | EmbSched08::CaughtExited => "exit(3)\nlet after = 1\n",
            EmbSched08::RuntimeError => "let bad = missing_name\n",
            _ => "let t1 = 1\n",
        };
        let text = format!("{imports}{effects}{mutate}{EMB_SCHED_08_REDEFINE}{tail}");
        let outcome = rig.poll(&engine, &text);
        match (stop, &outcome) {
            (EmbSched08::Completed | EmbSched08::CaughtCompleted, ExecutionOutcome::Completed) => {}
            (EmbSched08::Exited | EmbSched08::CaughtExited, _) => {
                assert_eq!(
                    rig.context.take_pending_exit(),
                    Some(3),
                    "{case}: {outcome:?}"
                );
            }
            (EmbSched08::RuntimeError, ExecutionOutcome::RuntimeError { .. }) => {}
            (EmbSched08::LinkError, ExecutionOutcome::LinkError { error }) => {
                assert_eq!(error.error_type(), "import", "{case}: {error:?}");
            }
            _ => panic!("{case}: 2 回目: {outcome:?}"),
        }
        let second_stdout = rig.take_stdout();
        if stop == EmbSched08::LinkError {
            // `link_graph` の失敗では文が走らず、terminal の前に完了した外部 I/O が無い（stdout が空で
            // `w.txt` が無い）。「残る」の裏付けではなく、この落とし方での観測に限る。
            assert_eq!(second_stdout, "", "{case}: 2 回目の stdout");
            assert!(!rig.dir.join("w.txt").exists(), "{case}: w.txt は無い");
        } else {
            // (e) 完了済みの外部 I/O は rollback（RuntimeError）でも commit（Completed・Exited・catch のあと）でも残る。
            assert_eq!(second_stdout, "b\nside\n", "{case}: 2 回目の stdout");
            assert_eq!(
                std::fs::read_to_string(rig.dir.join("w.txt")).expect("w.txt"),
                "w",
                "{case}: write_file の書き込みは terminal のあとも残る"
            );
        }

        // 3 回目（probe）: module marker は 2 つ目の module をもう一度 import し、その top-level が
        // 走ったか（rollback なら走る、commit なら走らない）を stdout で観測する。
        assert_eq!(
            rig.execute(&engine, "import \"b.tsg\"\n"),
            Ok(ExecutionOutcome::Completed),
            "{case}: 再 import"
        );
        let expected_marker = if stop.commits() { "" } else { "b\n" };
        assert_eq!(rig.take_stdout(), expected_marker, "{case}: module marker");

        // 4 種（binding・captured cell・List/Dict・function）は、2 回目の前の値か後の値かで分岐する probe。
        let probe = if stop.commits() {
            EMB_SCHED_08_PROBE_AFTER
        } else {
            EMB_SCHED_08_PROBE_BEFORE
        };
        assert_eq!(
            rig.execute(&engine, probe),
            Ok(ExecutionOutcome::Completed),
            "{case}: 4 種の probe"
        );
        // 新規の `let`（y）は rollback なら未定義。
        let y = rig.execute(&engine, "let c = y\n");
        assert_eq!(y.is_ok(), stop.commits(), "{case}: y: {y:?}");
    }
}
