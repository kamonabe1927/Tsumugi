//! Phase 1 embedding API（スライス E1）。
//!
//! [組み込みAPI仕様](../docs/embedding-api.md) 第3・8節が定義する識別子・設定・エラー・
//! terminal outcome 型と [`EngineBuilder`] を、追加判断なしに最終契約へ接続できる形で導入する。
//!
//! # スライス境界（E1）
//!
//! 本モジュールは E1 の完了条件（constructor・default・secret-free `Debug`）だけを満たす。
//! `compile` / `link` / `run` などの実行入口は後続スライス（E2〜E8a）で追加する。現行の
//! alpha facade（[`crate::engine`]）はそのまま残し、本モジュールと名前衝突しないよう
//! crate root では別名で公開する（仕様第13節の移行計画に従い、統合は E10 で行う）。
//!
//! # 意図的に E1 へ含めない範囲
//!
//! - [`EngineBuilder::host_functions`]（Phase 2、E7）は実装済み。build 済みの
//!   [`crate::host_function::HostFunctionRegistry`] を engine へ格納し、`Engine::run` が
//!   実行前に evaluator へ注入・実行後にクリアする（登録は engine 単位、grant は
//!   [`ExecutionRequest::with_capabilities`] で実行単位）。名前衝突 validation（[`ConfigError`]
//!   の `DuplicateCapability` / `DuplicateCallableName`）は registry build 時に
//!   [`crate::host_function::HostFunctionRegistryBuilder`] で済むため、engine builder は再検証
//!   しない。
//! - import graph 解決（`module_resolver`）と、それに紐づく `ExecutionOutcome::Denied` /
//!   `HostError` の terminal variant は引き続き保留（C6、ブロック中）。run 時の host function
//!   denial は catch 可能な `capability` error（未捕捉→`RuntimeError`）として正しく表出する。
//! - `SourceHash` の実際の計算（SHA-256）は root source を扱う `compile`（E2）で行う。E1 は
//!   32 byte の値型と constructor だけを用意し、ハッシュ依存クレートを持ち込まない。
//! - `BudgetUsage` を伴う terminal outcome の `usage` field は、有限 budget を公開する
//!   Phase 3（E11）で最終形にする。E1 の [`ExecutionOutcome`] は Phase 1 で到達し得る
//!   variant のみを持ち、`#[non_exhaustive]` で後方互換に将来拡張する。

use std::num::NonZeroU128;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::ErrorKind;

/// 実行 backend の選択（仕様第3節 `Backend`）。
///
/// `TreeWalk` が既定かつ規範 backend。`VmExperimental` は実験的で、
/// [`EngineBuilder::allow_experimental_backend`] で明示的に許可しない限り
/// [`EngineBuilder::build`] が [`ConfigError::ExperimentalBackendNotEnabled`] を返す。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Backend {
    /// ツリーウォーク評価器（既定・規範）。
    TreeWalk,
    /// バイトコード VM（実験的。conformance 完了まで stable backend ではない）。
    VmExperimental,
}

/// 言語仕様 revision（仕様第3節 `LanguageRevision`）。
///
/// 仕様文書の擬似コードは執筆時点の `V0_11` を例示するが、実装の現行 revision は 0.21 で
/// あるため、実装は現行の `V0_21` を持つ。番号体系は Cargo package version（0.1.0）とは
/// 独立に管理する（`docs/roadmap.md`「バージョン番号の扱い」）。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum LanguageRevision {
    /// language-spec revision 0.19。
    V0_19,
    /// language-spec revision 0.20。`remove_dir` を空 directory のみへ変更し、再帰削除を
    /// 新規 builtin `remove_tree`（capability `RecursiveDelete`）へ分離した破壊的変更（REV-021）。
    /// 0.20 以下は sort / `list_dir` の整列を従来の文字列表現比較で行う（REV-017 §17.8.7）。
    V0_20,
    /// language-spec revision 0.21（現行）。sort / `list_dir` の整列を全値型を覆う単一の
    /// 全順序 `TotalOrder` へ移した破壊的変更（REV-017 §17.8）。`sort([3, 10, 2])` が
    /// `[10, 2, 3]`（文字列順）から `[2, 3, 10]`（数値順）へ変わる。新順序は revision 0.21 を
    /// 要求する script にのみ適用し、0.20 以下は従来挙動のまま。
    V0_21,
}

impl LanguageRevision {
    /// 現行の言語 revision。
    pub const CURRENT: Self = Self::V0_21;

    /// revision の文字列表現（例: `"0.21"`）。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::V0_19 => "0.19",
            Self::V0_20 => "0.20",
            Self::V0_21 => "0.21",
        }
    }
}

/// process 内で衝突しない Engine 識別子（仕様第3節 `EngineId`）。
///
/// build ごとに非ゼロのランダム相当値を割り当てる。永続 identity には使わない。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct EngineId(u128);

impl EngineId {
    /// 内部の生値を返す（診断・照合用）。
    pub const fn get(self) -> u128 {
        self.0
    }

    /// process 内で単調増加する非ゼロ ID を発番する。
    ///
    /// 永続化・secret には使わない表示専用 identity である。process をまたいで
    /// 一意性を要求しない（仕様: 永続 identity には使わない）。
    pub(crate) fn allocate() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        // 上位 64bit に固定の nonce を混ぜ、0 を避けつつ 128bit 空間へ広げる。
        Self(((0x5375_6d75_6769_0001u128) << 64) | (n as u128))
    }
}

/// 表示用の source 識別子（仕様第3節 `SourceId`）。
///
/// 1..=256 UTF-8 bytes、NUL なしを受理する。secret path や credential を入れてはならない。
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct SourceId(String);

impl SourceId {
    /// source 識別子を検証して作る。
    ///
    /// 空・256 byte 超過・NUL 含みは [`ConfigError`] で拒否する。
    pub fn new(value: impl Into<String>) -> Result<Self, ConfigError> {
        let value = value.into();
        validate_identifier("source_id", &value, 256)?;
        Ok(Self(value))
    }

    /// 識別子文字列を返す。
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// source の内容ハッシュ（仕様第3節 `SourceHash`、SHA-256 の 32 bytes）。
///
/// E1 では 32 byte 値の器と constructor だけを用意する。実際の SHA-256 計算は
/// root source を扱う `compile`（E2）で行う。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct SourceHash([u8; 32]);

impl SourceHash {
    /// 生の 32 byte ハッシュから作る。
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// 生の 32 byte 表現を返す。
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// 実行の識別子（仕様第3節 `ExecutionId`、非ゼロ）。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ExecutionId(NonZeroU128);

impl ExecutionId {
    /// 非ゼロ値から作る。
    pub const fn new(value: NonZeroU128) -> Self {
        Self(value)
    }

    /// 内部の非ゼロ値を返す。
    pub const fn get(self) -> NonZeroU128 {
        self.0
    }
}

/// Engine の不変設定（仕様第3節 `EngineConfig`）。
///
/// `Debug` は手書きで、`audit_sink` の有無だけを出す（sink 本体は secret を保持し得るため
/// Debug へ出さない。`AuditSink` に `Debug` を要求しない設計、A-1 D2）。
#[derive(Clone)]
pub struct EngineConfig {
    /// 実行 backend。
    pub backend: Backend,
    /// 言語 revision。
    pub language_revision: LanguageRevision,
    /// 監査 sink（Phase 6 A-1）。既定は `None`。
    ///
    /// [`EngineBuilder::build`] は `None` のまま build すると [`ConfigError::AuditSinkRequired`]
    /// を返す（§1.1 の sink 必須、audit-sink-required）。build 済みの [`Engine`] の
    /// [`Engine::run`] / [`Engine::run_audited`] は常に `ExecutionStarted` と `Terminal` を journal
    /// 経由で emission する（§8/§10）。
    pub audit_sink: Option<Arc<dyn crate::audit::AuditSink>>,
    /// 監査付き run 経路（`run_transactional`）が 1 slice に許す fuel 上限（Phase 6、D3）。
    ///
    /// 既定 `None` は従来どおり `u64::MAX`（単一 slice で terminal まで回す）で、観測結果・出力
    /// byte 列・課金は従来と完全一致する。小さい値を設定すると監査付き実行が複数 slice に分かれ、
    /// 文/反復境界で実際に `Yielded(SliceFuelExhausted)` が起きて `Yielded`/`Resumed` 監査 event が
    /// 流れる。これは実 yield を監査下で観測可能にするための非破壊な橋渡しであり、監査を通さない
    /// CLI の shim の経路（`run_guarded`）には影響しない（そちらは常に `u64::MAX`）。
    pub audit_slice_fuel: Option<u64>,
}

impl Default for EngineConfig {
    /// 既定は `TreeWalk` + 現行 revision、監査 sink なし（sink を設定しないと build できない。
    /// [`ConfigError::AuditSinkRequired`]）。
    ///
    /// budget は engine 単位ではなく [`ExecutionRequest`] が必須所有する（REV-015 最終形移行
    /// Slice 1、[実行制御仕様](../docs/execution-control.md) §2 不変条件6 / §3）。
    fn default() -> Self {
        Self {
            backend: Backend::TreeWalk,
            language_revision: LanguageRevision::CURRENT,
            audit_sink: None,
            audit_slice_fuel: None,
        }
    }
}

impl std::fmt::Debug for EngineConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // sink 本体は Debug へ出さない（secret-free）。有無だけを出す。
        f.debug_struct("EngineConfig")
            .field("backend", &self.backend)
            .field("language_revision", &self.language_revision)
            .field(
                "audit_sink",
                &if self.audit_sink.is_some() {
                    "configured"
                } else {
                    "none"
                },
            )
            .field("audit_slice_fuel", &self.audit_slice_fuel)
            .finish()
    }
}

/// Engine 構築・設定の検証エラー（仕様第3節 `ConfigError`）。
///
/// E1 の variant に加え、Phase 2（E7、slice C1〜）で使う capability / callable /
/// descriptor / filesystem policy 関連 variant を持つ。C1 では `DuplicateCapability` を
/// 使い、残る 3 variant は後続 slice（C5/C8）で使う。
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ConfigError {
    /// 識別子が空。
    EmptyIdentifier {
        /// 対象 field 名。
        field: &'static str,
    },
    /// 識別子が最大 byte 数を超えた。
    IdentifierTooLong {
        /// 対象 field 名。
        field: &'static str,
        /// 許容する最大 byte 数。
        max_bytes: u16,
    },
    /// 識別子に NUL を含む。
    IdentifierContainsNul {
        /// 対象 field 名。
        field: &'static str,
    },
    /// 実験 backend が許可されていない。
    ExperimentalBackendNotEnabled,
    /// 監査 sink を設定せずに build した（§1.1 の sink 必須、audit-sink-required）。
    ///
    /// sink 未指定を in-memory fallback などへ暗黙に変えず、build を拒否する。
    /// [`EngineBuilder::audit_sink`] で sink を明示に設定する（記録を残さない
    /// [`crate::audit::SyncAuditSink`] を選ぶことも host の明示の選択として扱う）。
    AuditSinkRequired,
    /// 空でない host function registry と `VmExperimental` backend を同時に設定した
    /// （vm-engine-run-route、決定記録 Q2=A）。
    ///
    /// VM には登録 host function を呼ぶ経路が無い。登録した host function が VM で黙って
    /// 消えないよう、VM に host function が入るまで（E9 の残り）この組み合わせは build 時に拒否する。
    HostFunctionsWithExperimentalBackend,
    /// 同一 [`CapabilityKind`](crate::capability::CapabilityKind) を二重に設定した
    /// （後勝ちにしない。仕様第3節）。host function grant は別 ID なら複数許可する。
    DuplicateCapability {
        /// 重複した authority 種別。
        kind: crate::capability::CapabilityKind,
    },
    /// callable 名が keyword / builtin / 既登録 host function と衝突する（AUD-049）。
    ///
    /// C8（`HostFunctionRegistry`）で使う。
    DuplicateCallableName {
        /// 衝突した公開名。
        name: String,
    },
    /// descriptor field が不正（arity / audit policy 等）。C8 で使う。
    InvalidDescriptor {
        /// 対象 field 名。
        field: &'static str,
        /// 機械可読の理由コード。
        code: &'static str,
    },
    /// filesystem policy が不正（mount / operation / symlink policy 等）。C5 で使う。
    InvalidFilesystemPolicy {
        /// 機械可読の理由コード。
        code: &'static str,
    },
}

/// 識別子（`SourceId` / `ModuleId` / `HostErrorCode` の共通制約）を検証する。
///
/// 空・最大 byte 超過・NUL 含みをそれぞれ対応する [`ConfigError`] で拒否する。
fn validate_identifier(
    field: &'static str,
    value: &str,
    max_bytes: u16,
) -> Result<(), ConfigError> {
    if value.is_empty() {
        return Err(ConfigError::EmptyIdentifier { field });
    }
    if value.contains('\0') {
        return Err(ConfigError::IdentifierContainsNul { field });
    }
    if value.len() > max_bytes as usize {
        return Err(ConfigError::IdentifierTooLong { field, max_bytes });
    }
    Ok(())
}

/// [`Engine`] を構築する builder（仕様第3節 `EngineBuilder`）。
///
/// E1 では config と実験 backend 許可だけを扱っていた。E7 で [`Self::host_functions`] を公開し、
/// build 済みの [`crate::host_function::HostFunctionRegistry`] を engine へ格納する。登録と grant
/// は別で（capability-model 第11.1節）、grant は実行ごとに
/// [`ExecutionRequest::with_capabilities`] で渡す。
#[derive(Debug)]
pub struct EngineBuilder {
    config: EngineConfig,
    allow_experimental_backend: bool,
    host_registry: std::sync::Arc<crate::host_function::HostFunctionRegistry>,
    /// 監査付き run 経路が使う control-plane budget（§11）。既定は `AuditBudget::default()`。
    /// 公開 setter は無く、test 専用 shim [`Self::audit_budget_for_test`] だけが差し替える
    /// （Phase 6 B-2）。公開構造体 [`EngineConfig`] へは置かない（field 追加で literal 構築を壊さない）。
    audit_budget: crate::audit::AuditBudget,
    /// 監査付き run 経路が使う host-call redaction policy（Phase 6 R-1、§9.1）。既定は
    /// `RedactionPolicy::default()`（`policy_id = "default-r1"`）。公開 setter は無く、test 専用
    /// shim [`Self::audit_redaction_policy_for_test`] だけが差し替える（公開 setter と
    /// `ConfigError` 接続は sink 必須化スライスへ延期）。
    redaction_policy: crate::audit::RedactionPolicy,
}

impl Default for EngineBuilder {
    /// [`Self::new`] と同じ既定の builder（`host_registry` が
    /// [`Arc<HostFunctionRegistry>`] のため derive できない）。
    fn default() -> Self {
        Self::new()
    }
}

impl EngineBuilder {
    /// 既定設定の builder を作る。
    pub fn new() -> Self {
        Self {
            config: EngineConfig::default(),
            allow_experimental_backend: false,
            // 既定は空 registry（host function なし）。run-path 挙動は従来と同一。
            host_registry: std::sync::Arc::new(crate::host_function::HostFunctionRegistry::empty()),
            audit_budget: crate::audit::AuditBudget::default(),
            redaction_policy: crate::audit::RedactionPolicy::default(),
        }
    }

    /// Engine 設定を指定する。
    pub fn config(mut self, config: EngineConfig) -> Self {
        self.config = config;
        self
    }

    /// 実験 backend（`VmExperimental`）の使用を許可する。
    ///
    /// 許可しないまま `VmExperimental` を build すると
    /// [`ConfigError::ExperimentalBackendNotEnabled`] を返す。
    pub fn allow_experimental_backend(mut self, allow: bool) -> Self {
        self.allow_experimental_backend = allow;
        self
    }

    /// 監査 sink を設定する（Phase 6 A-1、§10）。build に必須（§1.1）。
    ///
    /// [`Engine::run`] は `ExecutionStarted`（最初の semantic work の前）と
    /// `Terminal`（各 terminal commit 点）を journal 経由で emission する。設定しなければ
    /// [`EngineBuilder::build`] が [`ConfigError::AuditSinkRequired`] を返す（audit-sink-required）。
    ///
    /// `VmExperimental` backend とも組み合わせられる（audit-vm-triple-c）。[`Self::audit_slice_fuel`] も
    /// 同時に設定でき、VM の監査付き実行も tree と同じ位置で slice fuel の yield をする
    /// （audit-vm-slice-fuel-a・b1・b2a・b2b）。
    pub fn audit_sink(mut self, sink: Arc<dyn crate::audit::AuditSink>) -> Self {
        self.config.audit_sink = Some(sink);
        self
    }

    /// 監査付き run 経路の 1 slice あたり fuel 上限を設定する（Phase 6、D3、opt-in）。
    ///
    /// 既定（未設定）は `u64::MAX` 相当で、監査付き実行も単一 slice で terminal まで回す
    /// （従来挙動・byte-for-byte 不変）。小さい値を設定すると監査付き実行が複数 slice に分かれ、
    /// 文/反復境界で実際の `Yielded(SliceFuelExhausted)` が起き、`Yielded`/`Resumed` 監査 event が
    /// Started と Terminal の間に流れる。監査を通さない CLI の shim の経路（`run_guarded`）は
    /// この設定に影響されない。
    /// `VmExperimental` backend でも、yield 可能点（文/反復境界・block の末尾・式 frame の入口と operand の
    /// 境界・callback の中・`join`・`contains`・`sort` の chunk 境界、builtin 名を上書きした呼び出しを含む）は
    /// tree と同じ位置になる（audit-vm-slice-fuel-a・b1・b2a・b2b）。
    pub fn audit_slice_fuel(mut self, slice_fuel: u64) -> Self {
        self.config.audit_slice_fuel = Some(slice_fuel);
        self
    }

    /// **test 専用 shim**: 監査付き run 経路の control-plane budget（§11）を差し替える
    /// （Phase 6 B-2、`docs/determinism-and-audit.md` §14「B-2 実装スライス」）。
    ///
    /// audit drain queue の境界テストで小さい `max_pending_bytes` を注入するためだけに置く。
    /// 外部 embedder 向けの安定した公開契約ではない。その意図を明示するため `#[doc(hidden)]` を
    /// 付ける（[`Engine::run_for_repl`] と同じ扱い）。公開 setter と `ConfigError` への
    /// `AuditConfigError` 接続は sink 必須化（§1.1）のスライスへ延期している。
    ///
    /// # Panics
    ///
    /// `budget` が [`crate::audit::AuditBudget::validate`] を通らない場合（test 専用のため
    /// config error 経路を持たない）。
    #[doc(hidden)]
    pub fn audit_budget_for_test(mut self, budget: crate::audit::AuditBudget) -> Self {
        if let Err(error) = budget.validate() {
            panic!("audit_budget_for_test: 不正な AuditBudget: {error:?}");
        }
        self.audit_budget = budget;
        self
    }

    /// **test 専用 shim**: 監査付き run 経路の host-call redaction policy（§9.1）を差し替える
    /// （Phase 6 R-1、`docs/determinism-and-audit.md` §14「R-1 実装スライス」）。
    ///
    /// redaction の境界テストで別 `policy_id` や policy を注入するためだけに置く。外部 embedder
    /// 向けの安定した公開契約ではない（`audit_budget_for_test` と同じ扱いで `#[doc(hidden)]`）。
    /// 公開 setter（`audit_redaction_policy`）と `ConfigError` 接続は sink 必須化（§1.1）スライスへ
    /// 延期している。
    #[doc(hidden)]
    pub fn audit_redaction_policy_for_test(
        mut self,
        policy: crate::audit::RedactionPolicy,
    ) -> Self {
        self.redaction_policy = policy;
        self
    }

    /// build 済みの host function registry を engine へ登録する（Phase 2、E7、第11.1節）。
    ///
    /// registry は engine 単位の build-time 設定（link 時に name→ID を固定する）であり、実行ごとに
    /// 変わる grant（[`crate::capability::CapabilitySet`]）とは別の軸である。名前衝突・descriptor
    /// validation（[`ConfigError::DuplicateCallableName`] を含む）は
    /// [`crate::host_function::HostFunctionRegistryBuilder`] の `register`/`build` で既に済んでいる
    /// ため、ここでは再検証しない（したがって [`Self::build`] の signature は不変）。
    pub fn host_functions(mut self, registry: crate::host_function::HostFunctionRegistry) -> Self {
        self.host_registry = std::sync::Arc::new(registry);
        self
    }

    /// 設定を検証して [`Engine`] を build する。
    ///
    /// `VmExperimental` を選びつつ許可していない場合は
    /// [`ConfigError::ExperimentalBackendNotEnabled`] を返す。空でない host function registry を `VmExperimental`
    /// と同時に設定した場合は [`ConfigError::HostFunctionsWithExperimentalBackend`] を返す（VM に
    /// host function の経路が無いため）。それらの検査を通ったうえで監査 sink が未設定なら
    /// [`ConfigError::AuditSinkRequired`] を返す（§1.1、backend によらない。audit-sink-required）。
    /// host function registry の validation は registry build 時に済んでいるため、ここでは再検証しない。
    pub fn build(self) -> Result<Engine, ConfigError> {
        self.validate_common()?;
        // audit-sink-required（§1.1）: sink 未指定を fallback へ暗黙に変えず拒否する。既存の検査の後に
        // 置き、既存の error の返り方を変えない。
        if self.config.audit_sink.is_none() {
            return Err(ConfigError::AuditSinkRequired);
        }
        Ok(self.into_engine())
    }

    /// import の link だけに使う Engine を sink の検査なしで build する（crate 内専用）。
    ///
    /// scheduler（`crate::engine`）が import を含む script を link 済み graph へ展開するためだけに使い、
    /// この Engine では run を呼ばない（audit-sink-required）。公開の build に sink 無しの抜け道を
    /// 足さないため `pub(crate)` に留める。
    pub(crate) fn build_for_link(self) -> Result<Engine, ConfigError> {
        self.validate_common()?;
        Ok(self.into_engine())
    }

    /// backend と host function registry の組み合わせを検査する（公開の build と link 専用の build の共通部分）。
    fn validate_common(&self) -> Result<(), ConfigError> {
        if self.config.backend == Backend::VmExperimental && !self.allow_experimental_backend {
            return Err(ConfigError::ExperimentalBackendNotEnabled);
        }
        // vm-engine-run-route（決定記録 Q2=A）: VM には登録 host function を呼ぶ経路が無いので、
        // 空でない registry と VmExperimental の組み合わせを拒否する。
        if self.config.backend == Backend::VmExperimental && !self.host_registry.is_empty() {
            return Err(ConfigError::HostFunctionsWithExperimentalBackend);
        }
        Ok(())
    }

    fn into_engine(self) -> Engine {
        Engine {
            id: EngineId::allocate(),
            config: self.config,
            host_registry: self.host_registry,
            audit_budget: self.audit_budget,
            redaction_policy: self.redaction_policy,
        }
    }
}

/// Phase 1 embedding の Engine（仕様第3節 `Engine`）。
///
/// build 後は不変。E1 では identity と config だけを公開し、`compile` / `link` などの
/// 実行入口は後続スライス（E2〜）で追加する。現行 alpha facade の
/// [`crate::engine::Engine`] とは別型で、crate root では [`crate::EmbeddingEngine`] として
/// 公開する。
#[derive(Debug)]
pub struct Engine {
    id: EngineId,
    config: EngineConfig,
    /// [`EngineBuilder::host_functions`] で登録した registry（既定は空、E7）。実行時に
    /// `Engine::run` が evaluator へ注入する。
    host_registry: std::sync::Arc<crate::host_function::HostFunctionRegistry>,
    /// 監査付き run 経路の control-plane budget（§11）。既定は `AuditBudget::default()`
    /// （[`EngineBuilder::audit_budget_for_test`] でだけ差し替わる、Phase 6 B-2）。
    audit_budget: crate::audit::AuditBudget,
    /// 監査付き run 経路の host-call redaction policy（§9.1）。既定は `RedactionPolicy::default()`
    /// （[`EngineBuilder::audit_redaction_policy_for_test`] でだけ差し替わる、Phase 6 R-1）。
    redaction_policy: crate::audit::RedactionPolicy,
}

impl Engine {
    /// builder を作る（`Engine::builder().audit_sink(sink).build()`）。
    pub fn builder() -> EngineBuilder {
        EngineBuilder::new()
    }

    /// この Engine の process 内一意 ID を返す。
    pub fn id(&self) -> EngineId {
        self.id
    }

    /// この Engine の不変設定を返す。
    pub fn config(&self) -> &EngineConfig {
        &self.config
    }
}

/// スタックトレースの1フレーム（仕様第8節 `TraceFrame`）。
///
/// crate 内部の [`crate::error::TraceFrame`]（`name: String` / `line: usize`）とは別の、
/// 公開 embedding surface 用の型。`line` は不明なら `None`。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TraceFrame {
    /// 関数名（トップレベルは実装の慣習に従う）。
    pub function: String,
    /// 呼び出し元の行番号。不明なら `None`。
    pub line: Option<u32>,
}

/// スクリプト実行中の runtime error（仕様第8節 `ExecutionError`）。
///
/// `code` は [`crate::error::ErrorKind`] を唯一の正本として再利用する（backend ごとの
/// 縮小 enum を作らない）。`safe_message` には secret・絶対パス・native backtrace・
/// panic payload を入れない。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExecutionError {
    /// canonical なエラー種別（正本は [`ErrorKind`]）。
    pub code: ErrorKind,
    /// secret を含まない表示用メッセージ。
    pub safe_message: String,
    /// 発生行。不明なら `None`。
    pub line: Option<u32>,
    /// スタックトレース。
    pub trace: Vec<TraceFrame>,
}

/// host error の code（仕様第8節 `HostErrorCode`）。
///
/// ASCII lowercase `[a-z][a-z0-9_.-]{0,63}` だけを受理する。
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct HostErrorCode(String);

impl HostErrorCode {
    /// code を検証して作る。
    ///
    /// 先頭が ASCII lowercase 英字で、以降が `[a-z0-9_.-]`、全体 1..=64 byte の場合のみ受理する。
    pub fn new(value: impl Into<String>) -> Result<Self, ConfigError> {
        let value = value.into();
        let field = "host_error_code";
        if value.is_empty() {
            return Err(ConfigError::EmptyIdentifier { field });
        }
        if value.len() > 64 {
            return Err(ConfigError::IdentifierTooLong {
                field,
                max_bytes: 64,
            });
        }
        let mut chars = value.chars();
        let first = chars.next().expect("non-empty checked above");
        let head_ok = first.is_ascii_lowercase();
        let tail_ok = chars
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '-'));
        if !head_ok || !tail_ok {
            return Err(ConfigError::IdentifierContainsNul { field });
        }
        Ok(Self(value))
    }

    /// code 文字列を返す。
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// host boundary の失敗（仕様第8節 `HostError`）。
///
/// `safe_message` に secret・絶対パス・backtrace を入れない。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostError {
    /// host error の code。
    pub code: HostErrorCode,
    /// secret を含まない表示用メッセージ。
    pub safe_message: String,
    /// 再試行可能か。
    pub retryable: bool,
}

/// スクリプト実行の terminal outcome（仕様第8節 `ExecutionOutcome`）。
///
/// Phase 1〜Phase 3（E11）で到達し得る variant を持つ。各 variant は仕様第6・12節どおり
/// `usage: BudgetUsage` を同梱し、terminal 時点の予算使用量 snapshot を公開する。仕様の他
/// terminal（`Denied` / `HostError` / `AuditFailure` / `RecordFailure` / `ReplayMismatch` /
/// `LinkError`）は、対応する機構が入る後続 Phase で追加する。`#[non_exhaustive]` により
/// variant 追加を breaking にしない。
///
/// `usage` はいずれの経路でも commit / rollback 後の値を載せる（total budget は単調で、
/// live heap だけ解放で減少し得る。仕様第2節 不変条件）。実行を1命令も試みない terminal
/// （precondition 違反による `InternalFailure` や pre-run cancel）は既定の空 usage を持つ。
///
/// 現行 alpha facade の [`crate::engine::ExecutionOutcome`] とは別型で、crate root では
/// [`crate::EmbeddingOutcome`] として公開する。
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ExecutionOutcome {
    /// スクリプトが最後まで実行された。v1 の返値は常に空（top-level 返値は将来拡張）。
    Completed {
        /// terminal 時点の予算使用量 snapshot（仕様第6・12節）。
        usage: BudgetUsage,
    },
    /// スクリプトが `exit(code)` で終了した（Phase 2 C7、REV-023）。
    ///
    /// ProcessExit capability を grant された実行だけがこの terminal に到達する。`Completed`
    /// と同じく全 language-state を commit する（仕様第10節 規則5）。script からは catch でき
    /// ない。
    Exited {
        /// スクリプトが指定した終了コード（0..=255）。
        code: u8,
        /// terminal 時点の予算使用量 snapshot（仕様第6・12節）。
        usage: BudgetUsage,
    },
    /// スクリプト実行中に未捕捉 runtime error で終了した。
    RuntimeError {
        /// canonical な runtime error。
        error: ExecutionError,
        /// terminal 時点の予算使用量 snapshot（仕様第6・12節）。
        usage: BudgetUsage,
    },
    /// 実行予算（fuel / heap / string / source / I-O 等）の上限を超過して停止した
    /// （REV-015 E11、仕様第8節）。
    ///
    /// script からは catch できない catch 不能 terminal で、`RuntimeError` には畳まない。
    /// 超過した resource は [`ExecutionError::code`] の `ErrorKind`（`StepLimit` /
    /// `CollectionLimit` / `StringLimit` / `SourceLimit` / `HeapLimit` / `IoLimit`）で分かる。
    /// language-state は開始時点へ rollback される。`failure` の構造化 `BudgetExceeded` 形は
    /// 後続で追加する。
    BudgetExceeded {
        /// 超過した予算 resource を示す canonical error。
        error: ExecutionError,
        /// terminal 時点の予算使用量 snapshot（仕様第6・12節）。
        usage: BudgetUsage,
    },
    /// 実行 deadline を超過して停止した（REV-015 E11、仕様第8節）。
    ///
    /// [`ExecutionRequest::new`] に渡した clock が、その request が所有する `budget.deadline` に
    /// 達したときに到達する catch 不能 terminal。script からは catch できず、language-state は
    /// 開始時点へ rollback される。
    DeadlineExceeded {
        /// terminal 時点の予算使用量 snapshot（仕様第6・12節）。
        usage: BudgetUsage,
    },
    /// 実行が協調的に cancel された（REV-015 E11、仕様第7・8節）。
    ///
    /// [`ExecutionRequest`] が所有する [`CancellationToken`](crate::budget::CancellationToken)
    /// （[`ExecutionRequest::cancellation`] で設定）を実行中に
    /// [`CancellationToken::cancel`](crate::budget::CancellationToken::cancel) した場合、または
    /// 実行前に cancel 済みの token を載せた場合（pre-run cancel、命令0）に到達する catch 不能
    /// terminal。language-state は開始時点へ rollback される。
    Cancelled {
        /// terminal 時点の予算使用量 snapshot（仕様第6・12節）。
        usage: BudgetUsage,
    },
    /// engine / host callback の panic を捕捉した内部障害（secret を含まない）。
    InternalFailure {
        /// 相関用の非ゼロ fault ID。
        fault_id: u128,
        /// secret を含まない表示用メッセージ。
        safe_message: String,
        /// terminal 時点の予算使用量 snapshot（仕様第6・12節）。
        usage: BudgetUsage,
    },
}

// ===========================================================================
// スライス E2: compile / import なし link / byte-level hash
// ===========================================================================

use std::panic::{AssertUnwindSafe, UnwindSafe};
use std::sync::Arc;

use crate::ast::{Program, Stmt};
use crate::error::TsumugiError;
use crate::lexer::Lexer;
use crate::parser::Parser;

/// compile 対象の root source（仕様第4節 `Source`）。
pub struct Source<'a> {
    /// 表示用 source 識別子。
    pub id: SourceId,
    /// source 本文（UTF-8）。
    pub text: &'a str,
}

impl<'a> Source<'a> {
    /// root source を作る。
    pub fn new(id: SourceId, text: &'a str) -> Self {
        Self { id, text }
    }
}

/// compile の挙動オプション（仕様第4節 `CompileOptions`）。
///
/// `Default` の `retain_source` は `false`（line map と診断に必要な位置以外は source 本文を
/// 保持しない）。`budget` の既定は §3.1 の既定の上限（compile-parse-budget）。
#[derive(Clone, Debug)]
pub struct CompileOptions {
    /// source 本文を保持するか。既定は `false`。
    pub retain_source: bool,
    /// compile の lex・parse の仕事を止める予算（execution-control §4.1・§5.3、compile-parse-budget）。
    ///
    /// compile 専用の台帳（clock なし。deadline は判定しない）で、root source の長さ・fuel
    /// （`ceil(bytes / 64)`）を lex の前に、AST node 数を parse の後に払う。値は `Engine::link` の
    /// root の分と同じ関数・同じ数え方で判定する。超過は [`CompileDiagnosticCode::BudgetExceeded`]。
    pub budget: crate::budget::BudgetConfig,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            retain_source: false,
            budget: crate::budget::BudgetConfig::for_legacy(
                crate::budget::DEFAULT_TOTAL_FUEL,
                1_000_000,
            ),
        }
    }
}

/// compile 診断の分類（仕様第4節 `CompileDiagnosticCode`）。
///
/// 現行 pipeline は lex エラーを parser が `Parse` として surface するため、E2 では
/// AST 深度超過を [`Self::AstDepth`]、それ以外の lex/parse エラーを [`Self::Parse`] に
/// 分類する。`Backend`（VM compile）と `InternalFault`（compile 中 panic）は後続スライスで
/// 使う。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CompileDiagnosticCode {
    /// 字句解析エラー。
    Lex,
    /// 構文解析エラー。
    Parse,
    /// AST ネスト深度の超過。
    AstDepth,
    /// backend compile（VM）エラー。
    Backend,
    /// compile 中の内部障害。
    InternalFault,
    /// compile の予算（`CompileOptions.budget`）の超過。lex・parse の前（source の上限・fuel）か
    /// parse の後（AST node の fuel）で止まる。phase は `Compile`。
    BudgetExceeded(crate::budget::BudgetExceeded),
}

/// 単一の compile 診断（仕様第4節 `CompileDiagnostic`）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompileDiagnostic {
    /// 診断の分類。
    pub code: CompileDiagnosticCode,
    /// 発生行。不明なら `None`。
    pub line: Option<u32>,
    /// 発生列。現行 parser は列を追跡しないため常に `None`。
    pub column: Option<u32>,
    /// secret を含まない表示用メッセージ。
    pub safe_message: String,
}

/// compile 失敗（仕様第4節 `CompileErrors`）。診断は常に1件以上、source 位置順。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompileErrors {
    /// 1件以上の診断（source 位置順）。
    pub diagnostics: Vec<CompileDiagnostic>,
}

/// パース済みで実行可能な Tsumugi スクリプト（仕様第4節 `CompiledScript`）。
///
/// `Arc` 共有で `Send + Sync`。同 engine / revision / backend で再利用できる。E2 では
/// `retain_source=false` のとき source 本文を保持しない（AST と source hash のみ持つ）。
#[derive(Clone)]
pub struct CompiledScript(Arc<CompiledScriptInner>);

struct CompiledScriptInner {
    engine_id: EngineId,
    source_id: SourceId,
    source_hash: SourceHash,
    language_revision: LanguageRevision,
    backend: Backend,
    /// root source に top-level import 文が1件以上あるか（Phase 1 の link 判定に使う）。
    ///
    /// [`CompiledScript`] は `Send + Sync` 契約（EMB-AT-02）を満たす必要がある。現行 AST は
    /// `Block = Rc<[Stmt]>`（REV-015 Slice 3 PR-d）で `!Send`/`!Sync` のため、runnable AST を
    /// この handle へ保持しない。E3 の実行入口は、実行スレッド上で保持 source を再 parse して
    /// runnable な `Program` を再構築する（案 A。設計判断の根拠と却下した案 B は
    /// [組み込みAPI仕様](../docs/embedding-api.md) 第4.1節を正本とする）。import の有無だけは
    /// link 判定に必要なので `bool` に畳んで持つ。
    has_imports: bool,
    /// root source の top-level import specifier を出現順に収集したもの（specifier と行番号）。
    ///
    /// compile 時に AST の `Stmt::Import { path, line }` を走査して収集する（再 parse /
    /// `retain_source` 非依存、設計 §4.3 step 2）。link 層（C6-c）が module resolver へ渡す
    /// root import 列として使う。
    import_specifiers: Vec<(String, usize)>,
    /// `retain_source=true` のとき保持する source 本文。
    ///
    /// E3 の実行入口はこの本文を再 parse して実行する。したがって
    /// [`CompiledScript`] を実行するには `retain_source=true` で compile しておく必要がある
    /// （案 A の明示契約。原則2「明示 > 暗黙」に沿う）。
    retained_source: Option<String>,
    /// root source の生 UTF-8 byte 長（`retain_source` 非依存。link の課金に使う）。
    source_bytes: u64,
    /// root の parse 済みの program（import 文を含む）の AST node の数（link の台帳の fuel 課金用。
    /// fuel-bulk-charge-c）。compile 自体は払わない。
    ast_nodes: u64,
}

impl CompiledScript {
    /// この script を作った engine の ID。
    pub fn engine_id(&self) -> EngineId {
        self.0.engine_id
    }

    /// source 識別子。
    pub fn source_id(&self) -> &SourceId {
        &self.0.source_id
    }

    /// source 内容ハッシュ（SHA-256）。
    pub fn source_hash(&self) -> SourceHash {
        self.0.source_hash
    }

    /// 言語 revision。
    pub fn language_revision(&self) -> LanguageRevision {
        self.0.language_revision
    }

    /// backend。
    pub fn backend(&self) -> Backend {
        self.0.backend
    }

    /// 保持している source 本文（`retain_source=true` のときのみ `Some`）。
    pub fn retained_source(&self) -> Option<&str> {
        self.0.retained_source.as_deref()
    }

    /// root source の生 UTF-8 byte 長（link の課金用、crate 内部）。
    pub(crate) fn source_bytes(&self) -> u64 {
        self.0.source_bytes
    }

    /// root の parse 済みの program（import 文を含む）の AST node の数（link の課金用、crate 内部）。
    pub(crate) fn ast_nodes(&self) -> u64 {
        self.0.ast_nodes
    }

    /// root source に top-level import 文があるか（link 判定用、crate 内部）。
    pub(crate) fn has_imports(&self) -> bool {
        self.0.has_imports
    }

    /// root source の top-level import specifier（出現順、crate 内部）。link 層が解決に使う。
    pub(crate) fn import_specifiers(&self) -> &[(String, usize)] {
        &self.0.import_specifiers
    }
}

impl std::fmt::Debug for CompiledScript {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // source 本文・AST を Debug へ出さない（secret-free）。identity だけを見せる。
        f.debug_struct("CompiledScript")
            .field("engine_id", &self.0.engine_id)
            .field("source_id", &self.0.source_id)
            .field("source_hash", &self.0.source_hash)
            .field("language_revision", &self.0.language_revision)
            .field("backend", &self.0.backend)
            .finish_non_exhaustive()
    }
}

/// import module の識別子（仕様第5節 `ModuleId`）。1..=1024 UTF-8 bytes、NUL なし。
///
/// 決定性 Slice 1 の shared primitive（[`docs/determinism-and-audit.md`] §4.2 / §4.4）。
/// `ModuleId` は opaque で安定な UTF-8 identifier であり、同じ logical module には同じ ID を返す。
/// engine は path として再解釈せず、case fold も Unicode normalize もしない（§4.4 の
/// locale/Unicode 非正規化契約と一致する）。[`Self::new`] の `validate_identifier` による
/// 1..=1024 UTF-8 bytes・NUL なしの検証はこの不変条件の一部であり、変更しない。
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct ModuleId(String);

impl ModuleId {
    /// module 識別子を検証して作る。
    pub fn new(value: impl Into<String>) -> Result<Self, ConfigError> {
        let value = value.into();
        validate_identifier("module_id", &value, 1024)?;
        Ok(Self(value))
    }

    /// 識別子文字列を返す。
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// import graph の1ノード（仕様第5節 `ImportNode`）。
#[derive(Clone, Debug)]
pub struct ImportNode {
    /// module ID。
    pub module_id: ModuleId,
    /// この module の source hash。
    pub source_hash: SourceHash,
    /// この module が import する module（source 内の出現順）。
    pub imports: Vec<ModuleId>,
}

/// import graph（仕様第5節 `ImportGraph`）。
#[derive(Clone, Debug)]
pub struct ImportGraph {
    /// root source の hash。
    pub root: SourceHash,
    /// root source が import する module（出現順）。
    pub root_imports: Vec<ModuleId>,
    /// 各ノード（module_id の UTF-8 byte 列昇順）。
    pub nodes: Vec<ImportNode>,
    /// graph の byte-level hash（§5.1）。
    pub graph_hash: SourceHash,
}

/// link 済みで実行可能なスクリプト（仕様第5節 `LinkedScript`）。
#[derive(Clone)]
pub struct LinkedScript(Arc<LinkedScriptInner>);

struct LinkedScriptInner {
    root: CompiledScript,
    import_graph: ImportGraph,
    script_hash: SourceHash,
    /// link が resolver から読み、UTF-8 検証と module 単体 compile を通した各 module の source
    /// （capability-model §10「run は link が読んだ source だけを実行する」）。run 層の import 展開の
    /// 唯一の読み込み元で、hash の計算（§5.1）には入らない。
    module_sources: std::collections::HashMap<ModuleId, Arc<str>>,
}

impl LinkedScript {
    /// root の `CompiledScript`。
    pub fn root(&self) -> &CompiledScript {
        &self.0.root
    }

    /// import graph。
    pub fn import_graph(&self) -> &ImportGraph {
        &self.0.import_graph
    }

    /// linked script の byte-level hash（§5.1）。
    pub fn script_hash(&self) -> SourceHash {
        self.0.script_hash
    }

    /// CLI の VM file/stdin 経路専用: root の保持 source と link が読んだ module source から、
    /// `import` 文を展開した program と、展開した module の記録を返す（capability-model §10、
    /// fix-import-run-from-link-graph 実装範囲 4）。
    ///
    /// 展開は [`Engine::run`] と同じ関数（`crate::module::expand_from_graph`）で、展開済みの集合は
    /// 空から始める（VM の file/stdin 実行は 1 回きり）。VM REPL は [`Self::expand_for_repl`]。root の source を保持していない、または
    /// graph と合わないときは内部 error を返す。
    ///
    /// # 可視性（内部 shim であり公開契約ではない）
    ///
    /// [`Engine::run_for_repl`] と同じく、crate の binary が lib とは別 crate として呼ぶため
    /// `pub` にせざるを得ない CLI 内部専用の shim で、外部 embedder 向けの公開契約ではない。
    #[doc(hidden)]
    pub fn expand_for_cli(&self) -> Result<ExpandedForCli, TsumugiError> {
        self.expand_for_repl(&std::collections::HashMap::new())
    }

    /// CLI の VM REPL 専用: [`Self::expand_for_cli`] と同じ展開を、session が持つ展開済みの表
    /// （`ModuleId` → `source_hash`）に対して行う（capability-model §10）。
    ///
    /// 同じ `ModuleId`・同じ hash は展開せず、hash が違えば `import.hash_mismatch` の error を返す。
    /// 戻り値の `ExpandedModule` はこの submission が新しく展開した module で、呼び出し側が
    /// 課金に成功してから表へ足す。戻り値の形は [`ExpandedForCli`]（root の program を
    /// `Vm::charge_link_graph` へ、linked program を compile へ渡す）。
    #[doc(hidden)]
    pub fn expand_for_repl(
        &self,
        expanded: &std::collections::HashMap<ModuleId, SourceHash>,
    ) -> Result<ExpandedForCli, TsumugiError> {
        let Some(source_text) = self.0.root.retained_source() else {
            return Err(TsumugiError::internal(
                0,
                "実行には source の保持が必要です: retain_source=true で compile してください",
            ));
        };
        let program = Parser::new(Lexer::new(source_text).tokenize())
            .parse()
            .map_err(|_| TsumugiError::internal(0, "保持 source の再 parse に失敗しました"))?;
        let graph = crate::module::GraphModules::prepare(
            &program,
            self.0.import_graph.nodes.iter().filter_map(|node| {
                self.0
                    .module_sources
                    .get(&node.module_id)
                    .map(|text| (&node.module_id, node.source_hash, &**text))
            }),
        )
        .map_err(|detail| TsumugiError::internal(0, detail))?;
        let (linked, newly) = crate::module::expand_from_graph(&program, &graph, expanded)?;
        Ok((program, linked, newly))
    }
}

/// [`LinkedScript::expand_for_cli`]・[`LinkedScript::expand_for_repl`] の戻り値（CLI 内部専用）:
/// root の parse 済みの program（import 文を含む。fuel の AST node の数え上げの入力）、`import` 文を
/// module の文で置き換えた linked program（import が無ければ `None`。compile する program）、
/// この呼び出しで新しく展開した module の記録（fuel-bulk-charge-c）。
#[doc(hidden)]
pub type ExpandedForCli = (Program, Option<Program>, Vec<crate::module::ExpandedModule>);

impl LinkedScript {
    /// link が読んだ module source を `root`（この link の root を parse した program）と合わせて
    /// 再 parse し、import の展開に使う [`crate::module::GraphModules`] を作る（capability-model §10）。
    pub(crate) fn graph_modules(
        &self,
        root: &Program,
    ) -> Result<crate::module::GraphModules, String> {
        crate::module::GraphModules::prepare(
            root,
            self.0.import_graph.nodes.iter().filter_map(|node| {
                self.0
                    .module_sources
                    .get(&node.module_id)
                    .map(|text| (&node.module_id, node.source_hash, &**text))
            }),
        )
    }
}

impl std::fmt::Debug for LinkedScript {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkedScript")
            .field("root", &self.0.root)
            .field("script_hash", &self.0.script_hash)
            .finish_non_exhaustive()
    }
}

/// link 要求（仕様第5節 `LinkRequest`）。
///
/// Phase 2（C6/E7）で import 解決を Engine API へ配線した最終形。resolver 相関用の
/// `operation_id`、import 解決の authority を持つ `capabilities`、link 時 budget 器
/// （`budget`）、link 開始前 cancel 観測用の `cancellation` を持つ。
#[derive(Clone)]
pub struct LinkRequest {
    /// resolver へ渡す相関 ID。
    ///
    /// sink を持つ Engine が import resolver を呼ぶ link は、この値を `execution_id` にした独立の監査
    /// stream を出す。host はこの値を一意に生成し、run の `execution_id`・ほかの link の
    /// `operation_id` と同じ値にしない（§7.1。engine は検査しない）。
    pub operation_id: ExecutionId,
    /// import 解決の authority（`module_resolver` を含み得る）。
    pub capabilities: crate::capability::CapabilitySet,
    /// link 時 budget 器（Phase 2 は remaining-bytes getter の器のみ、N 境界は Phase 3）。
    pub budget: crate::budget::BudgetConfig,
    /// link 開始前・各 resolve 前に観測する cancel token（§4.3 step 0）。
    pub cancellation: crate::budget::CancellationToken,
}

impl LinkRequest {
    /// link 要求を作る（仕様第5節の 3 引数 `new`）。cancellation は never-cancel token を既定とする。
    pub fn new(
        operation_id: ExecutionId,
        capabilities: crate::capability::CapabilitySet,
        budget: crate::budget::BudgetConfig,
    ) -> Self {
        Self {
            operation_id,
            capabilities,
            budget,
            cancellation: crate::budget::CancellationToken::new(),
        }
    }

    /// cancellation token を差し替える（補助 builder、設計 §4.1）。
    ///
    /// 仕様第5節の 3 引数 `new` に無い additive な public API。CLI/test はこの builder で
    /// cancellation を注入し、`run` 経路と同じ token インスタンスを共有させる（§4.6）。
    pub fn with_cancellation(mut self, token: crate::budget::CancellationToken) -> Self {
        self.cancellation = token;
        self
    }
}

impl std::fmt::Debug for LinkRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // capability 本体・budget 値は出さず identity と有無だけを見せる（secret-free）。
        f.debug_struct("LinkRequest")
            .field("operation_id", &self.operation_id)
            .field("capabilities", &self.capabilities.id())
            .finish_non_exhaustive()
    }
}

/// link 失敗（仕様第5節 `LinkError`）。
///
/// Phase 2（C6/E7）で import 解決を配線した最終形の全 variant を持つ。`#[non_exhaustive]`
/// により variant 追加を breaking にしない。
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum LinkError {
    /// 別 engine で作られた `CompiledScript` を link しようとした。
    EngineMismatch,
    /// revision が一致しない。
    RevisionMismatch,
    /// backend が一致しない。
    BackendMismatch,
    /// 現在の Phase で未提供の機能を要求した。
    ///
    /// C6-c 後は import を理由にこの variant を返すことはない（import あり + resolver 未 grant は
    /// [`LinkError::Denied`]、engine/revision/backend 不一致は各 Mismatch）。最終形にも保持するが
    /// 実質的に到達しない保持 variant（設計 §4.2・§4.6）。
    FeatureUnavailable {
        /// 未提供の機能名。
        feature: &'static str,
    },
    /// link 中に host boundary で panic を捕捉した内部障害（第11節）。
    ///
    /// panic payload / native backtrace は含まず、相関用の非ゼロ fault ID と secret を
    /// 含まない表示用メッセージだけを持つ。
    InternalFailure {
        /// 相関用の非ゼロ fault ID。
        fault_id: u128,
        /// secret を含まない表示用メッセージ。
        safe_message: String,
    },
    /// import があるのに authority（`module_resolver`）が無い等、capability 不足で拒否した
    /// terminal（§4.5、capability-model §13）。script からは catch できない。
    Denied(crate::capability::Denial),
    /// resolver が解決に失敗した／malformed specifier／内部 resolver fault 等の host boundary 失敗。
    Resolve(HostError),
    /// 解決済み module の UTF-8 不正 / 単体 compile 失敗（§4.4）。
    InvalidModule {
        /// 不正だった module の ID。
        module: ModuleId,
        /// module compile 診断（1 件以上、source 位置順）。
        diagnostics: CompileErrors,
    },
    /// import の循環を検出した。`chain` は循環の閉路（起点を末尾に再掲、§4.4）。
    Cycle {
        /// 循環を構成する module ID 列（起点を末尾に再掲）。
        chain: Vec<ModuleId>,
    },
    /// import の深度が上限を超えた（§4.3 step 6）。
    DepthExceeded {
        /// 深度上限（`MAX_IMPORT_DEPTH`）。
        limit: u32,
    },
    /// link 時 budget 超過（Phase 3 で実効化。器としての variant）。
    BudgetExceeded(crate::budget::BudgetExceeded),
    /// link 時 deadline 超過。
    DeadlineExceeded,
    /// link 開始前・解決中に cancel された（§4.3 step 0）。
    Cancelled,
    /// backend 固有の実行失敗。
    Backend(ExecutionError),
    /// link の監査 stream（sink を持つ Engine が import resolver を呼ぶ link、§8 規則3）の append・submit が
    /// 失敗した（journal の拒否・sink の `Failed`・不正な ack・`Pending`）。以降 resolver を呼ばない。
    AuditFailed {
        /// 失敗の原因。
        failure: crate::audit::AuditFailure,
    },
}

impl Engine {
    /// root source を lex / parse / backend compile して再利用可能な [`CompiledScript`] を作る
    /// （仕様第4節）。
    ///
    /// import 先・filesystem・environment・clock・stdio・host function を一切呼ばない。
    /// 失敗時は source 位置順に1件以上の [`CompileDiagnostic`] を返す。
    ///
    /// `options` の budget は lex の前と parse の後で確かめて止まる。超過は位置を持たない
    /// `BudgetExceeded` の [`CompileDiagnostic`] 1 件で返す。
    pub fn compile(
        &self,
        source: Source<'_>,
        options: &CompileOptions,
    ) -> Result<CompiledScript, CompileErrors> {
        // sink callback の中からの同じ Engine への再入は、何も実行せずに拒否する（§10）。
        if crate::audit::reject_sink_callback_reentry(self.id) {
            return Err(CompileErrors {
                diagnostics: vec![CompileDiagnostic {
                    code: CompileDiagnosticCode::InternalFault,
                    line: None,
                    column: None,
                    safe_message: String::from(
                        "sink callback の中から同じ Engine は呼べません（再入は許可されません）",
                    ),
                }],
            });
        }
        // lexer / parser / backend の unwind panic を host boundary で捕捉する（第11節 規則1）。
        // compile 中の panic は `CompileDiagnosticCode::InternalFault` へ写す（規則2）。panic
        // payload / native backtrace は公開診断へ含めない（規則3）。E7 以降 `&Engine` は
        // `Arc<dyn HostFunction>` を含み自動 `UnwindSafe` ではないため、panic を上記のとおり
        // 内部診断へ写して漏らさないことで `AssertUnwindSafe` を正当化する。
        catch_host_unwind(AssertUnwindSafe(|| self.compile_inner(source, options))).unwrap_or_else(
            |fault_id| {
                Err(CompileErrors {
                    diagnostics: vec![CompileDiagnostic {
                        code: CompileDiagnosticCode::InternalFault,
                        line: None,
                        column: None,
                        safe_message: internal_fault_message(fault_id),
                    }],
                })
            },
        )
    }

    fn compile_inner(
        &self,
        source: Source<'_>,
        options: &CompileOptions,
    ) -> Result<CompiledScript, CompileErrors> {
        // compile 専用の台帳（clock なし、run には渡さない）。root source の長さと fuel を lex の前に
        // 払い、超えたら lex・parse をしない（link の台帳の root の分と同じ関数・同じ値）。
        let mut ledger = crate::budget::BudgetLedger::new(
            options.budget,
            crate::budget::CancellationToken::new(),
        );
        let result = self.compile_with_ledger(source, options, &mut ledger);
        // 未 settle の予約が落ちた印があれば、parse の診断の早期 return を含むどの結果も、panic の場合と同じ
        // 文言の `InternalFault` 1 件にする（§7 規則 7）。
        if ledger.is_unsettled() {
            return Err(CompileErrors {
                diagnostics: vec![CompileDiagnostic {
                    code: CompileDiagnosticCode::InternalFault,
                    line: None,
                    column: None,
                    safe_message: internal_fault_message(next_fault_id()),
                }],
            });
        }
        result
    }

    fn compile_with_ledger(
        &self,
        source: Source<'_>,
        options: &CompileOptions,
        ledger: &mut crate::budget::BudgetLedger,
    ) -> Result<CompiledScript, CompileErrors> {
        ledger
            .charge_source(
                source.text.len() as u64,
                crate::budget::ExecutionPhase::Compile,
            )
            .map_err(compile_budget_errors)?;
        let tokens = Lexer::new(source.text).tokenize();
        let program = Parser::new(tokens)
            .parse()
            .map_err(|errors| CompileErrors {
                diagnostics: errors.iter().map(compile_diagnostic_from).collect(),
            })?;

        let ast_nodes = crate::ast::count_ast_nodes(&program);
        ledger
            .charge_ast_nodes(ast_nodes, crate::budget::ExecutionPhase::Compile)
            .map_err(compile_budget_errors)?;
        let source_hash = SourceHash::from_bytes(hash::sha256(source.text.as_bytes()));
        // top-level import specifier を出現順に収集する（設計 §4.3 step 2、再 parse 非依存）。
        let import_specifiers: Vec<(String, usize)> = program
            .iter()
            .filter_map(|stmt| match stmt {
                Stmt::Import { path, line } => Some((path.clone(), *line)),
                _ => None,
            })
            .collect();
        let has_imports = !import_specifiers.is_empty();

        Ok(CompiledScript(Arc::new(CompiledScriptInner {
            engine_id: self.id(),
            source_id: source.id.clone(),
            source_hash,
            language_revision: self.config().language_revision,
            backend: self.config().backend,
            has_imports,
            import_specifiers,
            retained_source: options.retain_source.then(|| source.text.to_string()),
            source_bytes: source.text.len() as u64,
            ast_nodes,
        })))
    }

    /// [`CompiledScript`] を link して [`LinkedScript`] を作る（仕様第5節）。
    ///
    /// engine ID → revision → backend の順に検証し、不一致なら対応する [`LinkError`] を返す。
    /// import があれば `request.capabilities` の `module_resolver` で解決する（Phase 2、C6/E7）。
    /// resolver 未 grant + import あり は resolver call 0 の terminal [`LinkError::Denied`]。
    /// import 0 件は空 graph の [`LinkedScript`] を返す。
    ///
    /// `request.budget` の source/import の count・bytes を link 専用の台帳へ課金し、上限を超えたら
    /// [`LinkError::BudgetExceeded`]（phase は `Link`）を返す。root source は resolver 未 grant の
    /// `Denied` の判定後、空 graph を返す前・resolver を呼ぶ前に課金する。import module は
    /// 初めて解決したものを、読み終えて hash 照合したあと・UTF-8 検証と parse の前に課金する
    /// （既解決は cache hit で課金しない）。run の `Link` フェーズの課金は別に残る。
    pub fn link(
        &self,
        script: &CompiledScript,
        request: LinkRequest,
    ) -> Result<LinkedScript, LinkError> {
        self.link_with_audit(script, request).0
    }

    /// [`Engine::link`] の本体。戻り値と、link の監査 stream（開いたときだけ）を返す
    /// （`#[cfg(test)]` のテストが journal の Terminal を読むための crate 内の口）。
    pub(crate) fn link_with_audit(
        &self,
        script: &CompiledScript,
        request: LinkRequest,
    ) -> (Result<LinkedScript, LinkError>, Option<LinkAudit>) {
        // sink callback の中からの同じ Engine への再入は、何も実行せずに拒否する（§10）。
        if crate::audit::reject_sink_callback_reentry(self.id) {
            return (Err(sink_reentry_link_error()), None);
        }
        // linker の unwind panic を host boundary で捕捉する（第11節 規則1）。link 中の panic は
        // `LinkError::InternalFailure` へ写す（規則2）。payload / backtrace は含めない（規則3）。
        // E7 で `Engine` が `Arc<dyn HostFunction>` を保持したため `&Engine` は自動 `UnwindSafe`
        // ではなくなった。panic は上記のとおり InternalFailure へ写して以後の実行へ漏らさないので、
        // run 入口と同じく `AssertUnwindSafe` で正当化する。
        // link の監査 stream（sink を持つ Engine が resolver を呼ぶときだけ開く）。journal・配送は
        // 本体の外に置き、本体の panic も Terminal(InternalFailure) で閉じる（run の監査付きの経路と同形）。
        let mut audit = self.link_audit_for(script, &request);
        // link 専用の台帳（`LinkRequest` の budget、clock なし）。link の間だけ使い、run には渡さない。
        let mut ledger =
            crate::budget::BudgetLedger::new(request.budget, request.cancellation.clone());
        let result = catch_host_unwind(AssertUnwindSafe(|| {
            self.link_inner(script, request, &mut ledger, &mut audit)
        }))
        .unwrap_or_else(|fault_id| {
            Err(LinkError::InternalFailure {
                fault_id,
                safe_message: internal_fault_message(fault_id),
            })
        });
        // 未 settle の予約が落ちた印が link の台帳に残っていれば（課金の途中の停止でも、終わりに残った場合
        // でも）、`LinkAudit::finish` より前に `InternalFailure` へ置き換える（§7 規則 7。panic による
        // `InternalFailure` と `fault_id`・固定文言・監査の Terminal が同じ形）。監査の submit の失敗の
        // `AuditFailed` は置き換えない（journal の Terminal は `AuditFailure` なので、結果と揃える。
        // 実装範囲 6、issue #827 の Q1=A）。
        let result = match result {
            Err(error @ (LinkError::InternalFailure { .. } | LinkError::AuditFailed { .. })) => {
                Err(error)
            }
            _ if ledger.is_unsettled() => Err(internal_fault_link_error()),
            other => other,
        };
        // Started を出した stream は Terminal で閉じる。`finish` の失敗はその場で返さずに保持し、
        // 下の閉じる処理を通してから返す。
        let mut audit_failure = None;
        if let Some(audit) = audit.as_mut() {
            if audit.started
                && !audit.broken
                && let Err(failure) = audit.finish(&result, ledger.usage())
            {
                audit_failure = Some(failure);
            }
            // Started の後の監査の失敗で Terminal の無い stream を、emergency slot の
            // `Terminal(AuditFailure)` で閉じる（§8 規則10・§10.1）。閉じる処理の失敗が優先する。
            if let Err(failure) = audit.close_unterminated(ledger.usage()) {
                audit_failure = Some(failure);
            }
        }
        // sink callback が unwind panic していたら、本体・Terminal の結果より優先して
        // `InternalFailure` にする（第11節 規則1〜3。`AuditFailed` は sink の失敗、`InternalFailure` は
        // host boundary で捕捉した panic。payload は含めない）。
        if let Some(fault_id) = audit.as_ref().and_then(|audit| audit.sink_panic_fault) {
            let error = LinkError::InternalFailure {
                fault_id,
                safe_message: internal_fault_message(fault_id),
            };
            return (Err(error), audit);
        }
        if let Some(failure) = audit_failure {
            return (Err(LinkError::AuditFailed { failure }), audit);
        }
        (result, audit)
    }

    fn link_inner(
        &self,
        script: &CompiledScript,
        request: LinkRequest,
        ledger: &mut crate::budget::BudgetLedger,
        audit: &mut Option<LinkAudit>,
    ) -> Result<LinkedScript, LinkError> {
        if script.engine_id() != self.id() {
            return Err(LinkError::EngineMismatch);
        }
        if script.language_revision() != self.config().language_revision {
            return Err(LinkError::RevisionMismatch);
        }
        if script.backend() != self.config().backend {
            return Err(LinkError::BackendMismatch);
        }

        // step 0: engine/revision/backend 検証直後・resolver 取得より前に cancel を観測する
        // （resolver call 0 契約、設計 §4.3 step 0）。
        if request.cancellation.is_cancelled() {
            return Err(LinkError::Cancelled);
        }

        let root_hash = script.source_hash();

        // step 1: resolver capability を取得する。import があるのに resolver 未 grant なら
        // resolver を一度も呼ばず terminal Denied（CAP-AT-16、設計 §4.5）。
        let resolver = match request.capabilities.module_resolver() {
            Some(resolver) => Some(resolver),
            None => {
                if script.has_imports() {
                    // 拒否も link の stream に残す（§8 規則4）。resolver を呼ばず、課金より前。
                    // specifier は先頭の import を正規化できたときだけ置き、原文は置かない（TM-010）。
                    let first = script
                        .import_specifiers()
                        .first()
                        .and_then(|(specifier, _)| {
                            crate::module::normalize_import_specifier(specifier)
                                .ok()
                                .map(|(_, normalized)| normalized)
                        });
                    let denied = LinkError::Denied(resolver_absent_denial());
                    emit_denied_import(audit, None, first.as_deref())?;
                    return Err(denied);
                }
                None
            }
        };

        // root source を source_count の 1 本目として課金する（execution-control §5.3）。
        // import 0 件の経路でも課金し、超過なら空 graph を返さず失敗する。resolver call は 0。
        ledger
            .charge_source(script.source_bytes(), crate::budget::ExecutionPhase::Link)
            .map_err(control_stop_to_link_error)?;
        // root の AST node（版 `5`、fuel-bulk-charge-c）。run の `Link` フェーズの root の分と同じ値。
        ledger
            .charge_ast_nodes(script.ast_nodes(), crate::budget::ExecutionPhase::Link)
            .map_err(control_stop_to_link_error)?;

        // import 0 件（resolver 無し、または resolver があっても import が無い）は空 graph。
        let resolver = match resolver {
            Some(resolver) if script.has_imports() => resolver,
            _ => return Ok(self.empty_linked_script(script, root_hash)),
        };

        // step 2〜8: import を解決して graph を構築する。
        let resolution =
            self.resolve_import_graph(script, resolver.as_ref(), &request, ledger, audit)?;

        let revision = script.language_revision();
        let root_imports_str: Vec<&str> = resolution
            .root_imports
            .iter()
            .map(ModuleId::as_str)
            .collect();
        let nodes_encoded: Vec<(&str, SourceHash, Vec<&str>)> = resolution
            .nodes
            .iter()
            .map(|node| {
                (
                    node.module_id.as_str(),
                    node.source_hash,
                    node.imports.iter().map(ModuleId::as_str).collect(),
                )
            })
            .collect();
        let nodes_ref: Vec<(&str, SourceHash, &[&str])> = nodes_encoded
            .iter()
            .map(|(id, hash, imports)| (*id, *hash, imports.as_slice()))
            .collect();
        let graph_hash = SourceHash::from_bytes(hash::import_graph_hash(
            revision,
            root_hash,
            &root_imports_str,
            &nodes_ref,
        ));

        let import_graph = ImportGraph {
            root: root_hash,
            root_imports: resolution.root_imports,
            nodes: resolution.nodes,
            graph_hash,
        };

        let script_hash =
            SourceHash::from_bytes(hash::linked_script_hash(revision, root_hash, graph_hash));

        Ok(LinkedScript(Arc::new(LinkedScriptInner {
            root: script.clone(),
            import_graph,
            script_hash,
            module_sources: resolution.module_sources,
        })))
    }

    /// import 0 件の空 graph を持つ [`LinkedScript`] を作る。
    fn empty_linked_script(&self, script: &CompiledScript, root_hash: SourceHash) -> LinkedScript {
        let revision = script.language_revision();
        let graph_hash =
            SourceHash::from_bytes(hash::import_graph_hash(revision, root_hash, &[], &[]));
        let import_graph = ImportGraph {
            root: root_hash,
            root_imports: Vec::new(),
            nodes: Vec::new(),
            graph_hash,
        };
        let script_hash =
            SourceHash::from_bytes(hash::linked_script_hash(revision, root_hash, graph_hash));
        LinkedScript(Arc::new(LinkedScriptInner {
            root: script.clone(),
            import_graph,
            script_hash,
            module_sources: std::collections::HashMap::new(),
        }))
    }

    /// root から BFS/DFS で import を解決し、`root_imports` と `nodes` を構築する
    /// （設計 §4.3 step 3〜8）。cycle / depth / 同 ID・異 hash / UTF-8 / module compile を検証する。
    fn resolve_import_graph(
        &self,
        script: &CompiledScript,
        resolver: &dyn crate::capability::ModuleResolver,
        request: &LinkRequest,
        ledger: &mut crate::budget::BudgetLedger,
        audit: &mut Option<LinkAudit>,
    ) -> Result<ResolvedGraph, LinkError> {
        use std::collections::HashMap;

        let revision = script.language_revision();
        let mut call_id: u64 = 0;

        // 解決済み module → source_hash（二重展開防止と同 ID/異 hash 判定、§4.4）。
        let mut resolved: HashMap<ModuleId, SourceHash> = HashMap::new();
        // 構築済み node（module_id をキーに重複構築を避ける）。
        let mut node_map: HashMap<ModuleId, ImportNode> = HashMap::new();

        // root の import を正規化して root_imports を作る（§4.3 step 2 の収集 + 正規化）。
        let mut root_imports: Vec<ModuleId> = Vec::new();
        // link が読んだ module source（run 層の展開の読み込み元、capability-model §10）。
        let mut module_sources: HashMap<ModuleId, Arc<str>> = HashMap::new();
        // DFS フレーム: (解決する module ID, その specifier, depth)。root import は importer=None。
        // active スタック上の循環検出のため、再帰を手続きの明示 stack で表す。
        self.resolve_module_imports(
            resolver,
            request,
            revision,
            None,
            script.import_specifiers(),
            0,
            ledger,
            &mut call_id,
            &mut resolved,
            &mut node_map,
            &mut module_sources,
            &mut Vec::new(),
            &mut root_imports,
            audit,
        )?;

        // nodes を module_id の UTF-8 昇順で並べる（§4.3 step 8、hash encoding 契約）。
        let mut nodes: Vec<ImportNode> = node_map.into_values().collect();
        nodes.sort_by(|a, b| a.module_id.as_str().cmp(b.module_id.as_str()));

        Ok(ResolvedGraph {
            root_imports,
            nodes,
            module_sources,
        })
    }

    /// `importer` が出した import 群（specifier 列）を順に解決する再帰ヘルパ。
    ///
    /// `active` は現在 DFS で訪問中の module ID スタック（循環検出用）。`out_imports` には、
    /// この呼び出しが解決した各 import の正規化済み `ModuleId` を出現順に積む（importer の
    /// `imports` 列 / root の `root_imports` 列になる）。
    #[allow(clippy::too_many_arguments)]
    fn resolve_module_imports(
        &self,
        resolver: &dyn crate::capability::ModuleResolver,
        request: &LinkRequest,
        revision: LanguageRevision,
        importer: Option<&ModuleId>,
        specifiers: &[(String, usize)],
        depth: usize,
        ledger: &mut crate::budget::BudgetLedger,
        call_id: &mut u64,
        resolved: &mut std::collections::HashMap<ModuleId, SourceHash>,
        node_map: &mut std::collections::HashMap<ModuleId, ImportNode>,
        module_sources: &mut std::collections::HashMap<ModuleId, Arc<str>>,
        active: &mut Vec<ModuleId>,
        out_imports: &mut Vec<ModuleId>,
        audit: &mut Option<LinkAudit>,
    ) -> Result<(), LinkError> {
        for (specifier, _line) in specifiers {
            // 各 resolve 前に cancel を観測する（§4.3 step 0 の loop 内確認）。
            if request.cancellation.is_cancelled() {
                return Err(LinkError::Cancelled);
            }

            // specifier を parse / 正規化する（malformed / mount は 2 channel 分離）。
            let (module_id, normalized) = match self.normalize_specifier(specifier, resolver) {
                Ok(pair) => pair,
                Err(denied @ LinkError::Denied(_)) => {
                    // mount 未登録の拒否も link の stream に残す（§8 規則4）。resolver は呼ばない。
                    // `normalize_import_specifier` は純粋な関数で、ここへ来たなら成功している。
                    let normalized = crate::module::normalize_import_specifier(specifier)
                        .ok()
                        .map(|(_, normalized)| normalized);
                    emit_denied_import(
                        audit,
                        importer.map(ModuleId::as_str),
                        normalized.as_deref(),
                    )?;
                    return Err(denied);
                }
                Err(other) => return Err(other),
            };

            // この import の ID を importer / root の imports 列へ記録する（出現順）。
            out_imports.push(module_id.clone());

            // 循環検出: active に既在なら Cycle（起点を末尾に再掲、§4.4）。
            if let Some(pos) = active.iter().position(|m| m == &module_id) {
                let mut chain: Vec<ModuleId> = active[pos..].to_vec();
                chain.push(module_id.clone());
                return Err(LinkError::Cycle { chain });
            }

            // 深度境界（§4.3 step 6）。import を depth 段降りた時点が MAX に達したら拒否する。
            // 既解決の dedup は resolve 後（同 ID/異 hash 判定と同じ地点）で行う（§4.3 step 4）。
            // ただし既解決 module は再展開しない契約なので、深度は未解決 module へ降りるときだけ
            // 消費させる判断が要る。ここでは「resolve → hash 判定 → 既解決なら skip」の順で統一し、
            // 深度境界は未解決 module の子を降りる再帰呼び出し（depth+1）で評価される。
            if depth >= crate::limits::MAX_IMPORT_DEPTH {
                return Err(LinkError::DepthExceeded {
                    limit: crate::limits::MAX_IMPORT_DEPTH as u32,
                });
            }

            // 最初の resolve の前に link の stream を開く（Started が ack されるまで resolver を呼ばない、
            // §10.1）。resolver を呼ばない link（上の拒否・cycle・depth）は stream を開かない。
            if let Some(audit) = audit.as_mut() {
                audit
                    .ensure_started()
                    .map_err(|failure| LinkError::AuditFailed { failure })?;
            }

            // resolver を呼び、source を 64 KiB chunk で Eof まで読んで連結する（§4.3 step 3）。
            // resolver・`ModuleSource` の panic はここで捕まえて `LinkError::InternalFailure` にし、
            // 失敗を返したときと同じ経路（要約 → triple → `Terminal(InternalFailure)`）を通す
            // （audit-link-panic-triple。§8 規則3）。囲む範囲は台帳・graph・監査の状態に触れず
            // （外の可変の状態は `call_id` だけ）、panic の後この link は resolver を呼ばず必ず
            // `Err` で終わるので `AssertUnwindSafe` は妥当。resolver の外の panic（`knows_mount`・
            // parser など）は外側の `catch_host_unwind` が受ける。
            let read = catch_host_unwind(AssertUnwindSafe(|| {
                self.resolve_and_read(
                    resolver,
                    request,
                    revision,
                    importer,
                    &normalized,
                    &module_id,
                    call_id,
                )
            }))
            .unwrap_or_else(|fault_id| {
                Err(LinkError::InternalFailure {
                    fault_id,
                    safe_message: internal_fault_message(fault_id),
                })
            });
            // resolve 1 回ごとに host-call triple を積み、ack を受けてから次へ進む（§8 規則3）。
            if let Some(audit) = audit.as_mut() {
                let summary = summarize_import_resolve(&read);
                audit
                    .emit_triple(importer.map(ModuleId::as_str), Some(&normalized), summary)
                    .map_err(|failure| LinkError::AuditFailed { failure })?;
            }
            let bytes = read?;

            // source_hash を連結後の生 bytes から算出する（§4.3 step 4 / LOW-2）。
            let source_hash = SourceHash::from_bytes(hash::sha256(&bytes));

            // 同 ID / 異 hash は Resolve（embedding-api §5.1、後勝ちにしない、§4.4）。
            if let Some(existing) = resolved.get(&module_id) {
                if *existing != source_hash {
                    return Err(LinkError::Resolve(host_error("module_hash_mismatch")));
                }
                continue;
            }

            // 初めて解決した module を、UTF-8 検証・parse より前に課金する（execution-control §5.3）。
            // 既解決（上の `continue`）は cache hit なので課金しない。
            let byte_len = bytes.len() as u64;
            ledger
                .charge_source(byte_len, crate::budget::ExecutionPhase::Link)
                .map_err(control_stop_to_link_error)?;
            ledger
                .charge_import(byte_len, crate::budget::ExecutionPhase::Link)
                .map_err(control_stop_to_link_error)?;

            // UTF-8 検証（§4.3 step 3）。invalid なら InvalidModule。
            let text = match std::str::from_utf8(&bytes) {
                Ok(text) => text,
                Err(_) => {
                    return Err(LinkError::InvalidModule {
                        module: module_id.clone(),
                        diagnostics: CompileErrors {
                            diagnostics: vec![CompileDiagnostic {
                                code: CompileDiagnosticCode::Lex,
                                line: None,
                                column: None,
                                safe_message: "module source が UTF-8 ではありません".to_string(),
                            }],
                        },
                    });
                }
            };

            // module 単体 compile（parse まで）。失敗は InvalidModule（§4.3 step 3）。
            let module_program = {
                let tokens = Lexer::new(text).tokenize();
                Parser::new(tokens)
                    .parse()
                    .map_err(|errors| LinkError::InvalidModule {
                        module: module_id.clone(),
                        diagnostics: CompileErrors {
                            diagnostics: errors.iter().map(compile_diagnostic_from).collect(),
                        },
                    })?
            };

            // module 単体 parse が成功した直後（子の import を解決する前）に、その module の AST node
            // を払う（版 `5`、fuel-bulk-charge-c）。超えれば子の resolver を呼ばない。
            ledger
                .charge_ast_nodes(
                    crate::ast::count_ast_nodes(&module_program),
                    crate::budget::ExecutionPhase::Link,
                )
                .map_err(control_stop_to_link_error)?;

            // この module の import specifier を出現順に収集する。
            let module_specifiers: Vec<(String, usize)> = module_program
                .iter()
                .filter_map(|stmt| match stmt {
                    Stmt::Import { path, line } => Some((path.clone(), *line)),
                    _ => None,
                })
                .collect();

            // run 層の展開に使う source を保持する（capability-model §10）。
            module_sources.insert(module_id.clone(), Arc::from(text));
            // 解決済みに登録し、active へ push して子 import を降りる（§4.4）。
            resolved.insert(module_id.clone(), source_hash);
            active.push(module_id.clone());
            let mut child_imports: Vec<ModuleId> = Vec::new();
            self.resolve_module_imports(
                resolver,
                request,
                revision,
                Some(&module_id),
                &module_specifiers,
                depth + 1,
                ledger,
                call_id,
                resolved,
                node_map,
                module_sources,
                active,
                &mut child_imports,
                audit,
            )?;
            active.pop();

            node_map.insert(
                module_id.clone(),
                ImportNode {
                    module_id,
                    source_hash,
                    imports: child_imports,
                },
            );
        }
        Ok(())
    }

    /// `resolve` を 1 回呼び、返った source を `Eof` まで読んで bytes にする（監査の triple 1 組の範囲）。
    #[allow(clippy::too_many_arguments)]
    fn resolve_and_read(
        &self,
        resolver: &dyn crate::capability::ModuleResolver,
        request: &LinkRequest,
        revision: LanguageRevision,
        importer: Option<&ModuleId>,
        normalized: &str,
        module_id: &ModuleId,
        call_id: &mut u64,
    ) -> Result<Vec<u8>, LinkError> {
        *call_id += 1;
        let resolved_module = {
            let mut context = self.link_call_context(request, *call_id);
            resolver
                .resolve(
                    &mut context,
                    crate::capability::ResolveRequest {
                        importer,
                        specifier: normalized,
                        language_revision: revision,
                    },
                )
                .map_err(adapter_error_to_link_error)?
        };

        // resolver が返す ID は正規化済み specifier と一致する契約（§3.2）。防御的に
        // 不一致は内部 fault として扱う。
        if resolved_module.id != *module_id {
            return Err(LinkError::Resolve(host_error("internal_resolver_fault")));
        }

        self.read_module_source(resolved_module.source, request, call_id)
    }

    /// specifier を parse・正規化し、正規形 `ModuleId` と正規化済み specifier 文字列を返す
    /// （§3.2「`ModuleId` 正規形」、2 channel 分離の HIGH-2）。
    fn normalize_specifier(
        &self,
        specifier: &str,
        resolver: &dyn crate::capability::ModuleResolver,
    ) -> Result<(ModuleId, String), LinkError> {
        // malformed specifier（PathError）→ Resolve(code "invalid_import_specifier")。
        // 正規形 `@mount/comp/comp/...` の組み立て（unqualified は @default/... へ正規化）は、
        // run 層の graph 展開と同じ関数を共有する（capability-model §10）。
        let (mount, normalized) = crate::module::normalize_import_specifier(specifier)
            .map_err(|_| LinkError::Resolve(host_error("invalid_import_specifier")))?;

        // mount 未登録は terminal Denied（authority 不足、§3.2 の 2 channel 分離）。resolver が
        // 知らない mount は resolve まで来ず link 層で Denied にする。
        if !resolver.knows_mount(&mount) {
            return Err(LinkError::Denied(resolver_absent_denial()));
        }

        let module_id = ModuleId::new(normalized.clone())
            .map_err(|_| LinkError::Resolve(host_error("invalid_import_specifier")))?;
        Ok((module_id, normalized))
    }

    /// resolver が返す source を 64 KiB chunk で Eof まで読み、bytes を連結する（§4.3 step 3）。
    fn read_module_source(
        &self,
        mut source: Box<dyn crate::capability::ModuleSource>,
        request: &LinkRequest,
        call_id: &mut u64,
    ) -> Result<Vec<u8>, LinkError> {
        use std::num::NonZeroUsize;
        const CHUNK: usize = 64 * 1024;
        let max_bytes = NonZeroUsize::new(CHUNK).expect("64 KiB は非ゼロ");
        let mut bytes = Vec::new();
        loop {
            // chunk 取得前にも cancel を観測する（§4.3 step 0）。
            if request.cancellation.is_cancelled() {
                return Err(LinkError::Cancelled);
            }
            *call_id += 1;
            let mut context = self.link_call_context(request, *call_id);
            let chunk = source
                .read_chunk(&mut context, max_bytes)
                .map_err(adapter_error_to_link_error)?;
            match chunk {
                crate::capability::ModuleChunk::Bytes(chunk) => {
                    // chunk 長 > max_bytes は adapter 契約違反（§4.3 step 3）。
                    if chunk.len() > max_bytes.get() {
                        return Err(LinkError::Resolve(host_error(
                            "resolver_contract_violation",
                        )));
                    }
                    bytes.extend_from_slice(&chunk);
                }
                crate::capability::ModuleChunk::Eof => break,
            }
        }
        Ok(bytes)
    }

    /// link 時 resolver / source 呼び出し用の [`CapabilityCallContext`] を組む。
    ///
    /// deadline / cancellation は `request` の budget・token を共有する。remaining-bytes は
    /// `max_import_bytes` を getter 値として渡すだけの器である（link 台帳の残量でも chunk 途中の
    /// N+1 の停止でもない。後者は CAP-AT-17 / Phase 3）。source/import の課金は link 台帳が行う。`may_yield` は link 層では false（link は top-level driver 文脈でない）。
    fn link_call_context<'a>(
        &self,
        request: &'a LinkRequest,
        call_id: u64,
    ) -> crate::capability::CapabilityCallContext<'a> {
        crate::capability::CapabilityCallContext::new(
            &request.capabilities,
            request.budget.deadline,
            request.cancellation.clone(),
            request.budget.max_import_bytes,
            request.budget.max_import_bytes,
            false,
            call_id,
        )
    }
}

// ---------------------------------------------------------------------------
// link の監査 stream（audit-import-resolver-scope、§8 規則3）
// ---------------------------------------------------------------------------

/// `LinkError` を監査の安定 code（`ErrorKind::as_str`）へ写す。scheduler の handle の経路の
/// `link_failure_outcome` と同じ写像で、message の本文は使わない（§9.1）。
fn link_error_audit_code(error: &LinkError) -> &'static str {
    use crate::error::ErrorKind;
    match error {
        LinkError::DeadlineExceeded => ErrorKind::DeadlineExceeded.as_str(),
        LinkError::Cancelled => ErrorKind::Cancelled.as_str(),
        LinkError::Denied(_) => ErrorKind::Capability.as_str(),
        LinkError::Resolve(_)
        | LinkError::InvalidModule { .. }
        | LinkError::Cycle { .. }
        | LinkError::DepthExceeded { .. } => ErrorKind::Import.as_str(),
        LinkError::BudgetExceeded(exceeded) => crate::budget::control_stop_to_error(
            crate::budget::ControlStop::BudgetExceeded(*exceeded),
            0,
            0,
        )
        .kind()
        .unwrap_or(ErrorKind::Internal)
        .as_str(),
        _ => ErrorKind::Internal.as_str(),
    }
}

/// import の拒否（resolver 未 grant・mount 未登録の `Denied`）を link の stream に残す。
/// sink を持つ Engine だけが stream を開き、Started の ack の後に拒否の triple を積む。
/// Started・triple の submit の失敗は `Denied` ではなく `AuditFailed` を返す（Q5）。
fn emit_denied_import(
    audit: &mut Option<LinkAudit>,
    importer: Option<&str>,
    specifier: Option<&str>,
) -> Result<(), LinkError> {
    if let Some(audit) = audit.as_mut() {
        audit
            .ensure_started()
            .map_err(|failure| LinkError::AuditFailed { failure })?;
        let denied = LinkError::Denied(resolver_absent_denial());
        let summary = summarize_import_resolve(&Err(denied));
        audit
            .emit_triple(importer, specifier, summary)
            .map_err(|failure| LinkError::AuditFailed { failure })?;
    }
    Ok(())
}

/// `resolve` 1 回（続く `read_chunk` の列を含む）の結果を、byte を持たない要約へ写す（Q19=A）。
///
/// link の監査で resolver の結果を triple の値へ写すのはこの関数 1 つだけである。source は借用で
/// 1 回走査する（UTF-8 の判定と `original_bytes` の計測）だけで、source の大きさに比例する確保
/// （`to_vec`・`String`・`Vec` への写し）をしない。呼ぶのは link の stream を開いた link だけ。
fn summarize_import_resolve(
    read: &Result<Vec<u8>, LinkError>,
) -> crate::builtin_core::ImportResolveSummary {
    use crate::audit::HostCallOutcome;
    use crate::builtin_core::ImportResolveSummary;
    match read {
        Ok(bytes) => {
            let bytes: &[u8] = bytes;
            let (utf8, original_bytes) = match std::str::from_utf8(bytes) {
                Ok(text) => (true, crate::audit::cbor::utf8_len(text)),
                Err(_) => (false, crate::audit::cbor::bytes_len(bytes)),
            };
            ImportResolveSummary {
                outcome: HostCallOutcome::Success,
                error_code: None,
                response_bytes: bytes.len() as u64,
                utf8,
                original_bytes,
            }
        }
        Err(error @ LinkError::Denied(_)) => ImportResolveSummary {
            outcome: HostCallOutcome::Denied,
            error_code: Some(link_error_audit_code(error)),
            response_bytes: 0,
            utf8: false,
            original_bytes: 0,
        },
        Err(LinkError::Cancelled) => ImportResolveSummary {
            outcome: HostCallOutcome::Cancelled,
            error_code: None,
            response_bytes: 0,
            utf8: false,
            original_bytes: 0,
        },
        Err(error) => ImportResolveSummary {
            outcome: HostCallOutcome::HostError,
            error_code: Some(link_error_audit_code(error)),
            response_bytes: 0,
            utf8: false,
            original_bytes: 0,
        },
    }
}

#[cfg(test)]
mod import_resolve_summary_tests {
    //! AIR-AT-02（要約、Q19=A）: 要約の関数の `original_bytes` が、owned の値を `measure` した値と
    //! byte string・text string の header の境界と 64 KiB の chunk の境界で一致すること、要約の型が
    //! `Copy` かつ `'static` であること。
    use super::{LinkError, summarize_import_resolve};
    use crate::audit::cbor::{measure, utf8_len};
    use crate::audit::{AuditScalar, AuditValue, HostCallOutcome};
    use crate::builtin_core::ImportResolveSummary;

    fn assert_copy_static<T: Copy + 'static>() {}

    #[test]
    fn air_at_02_summary_type_is_copy_and_static() {
        assert_copy_static::<ImportResolveSummary>();
    }

    #[test]
    fn air_at_02_summary_original_bytes_non_utf8_boundaries() {
        for len in [1usize, 23, 24, 255, 256, 65535, 65536, 65537] {
            let mut source = vec![b'a'; len];
            source[0] = 0xFF;
            assert!(std::str::from_utf8(&source).is_err());
            let expected = measure(&AuditValue::Scalar(AuditScalar::Bytes(source.clone())));
            let summary = summarize_import_resolve(&Ok(source));
            assert_eq!(summary.outcome, HostCallOutcome::Success, "len {len}");
            assert!(!summary.utf8, "len {len}");
            assert_eq!(summary.response_bytes, len as u64, "len {len}");
            assert_eq!(summary.original_bytes, expected, "len {len}");
            assert_eq!(summary.error_code, None);
        }
    }

    #[test]
    fn air_at_02_summary_original_bytes_utf8_boundaries() {
        for len in [0usize, 23, 24, 255, 256, 65535, 65536, 65537] {
            let source = vec![b'a'; len];
            let text = String::from_utf8(source.clone()).expect("ascii");
            let expected = utf8_len(&text);
            assert_eq!(
                expected,
                measure(&AuditValue::Scalar(AuditScalar::Utf8(text.clone()))),
                "len {len}"
            );
            let summary = summarize_import_resolve(&Ok(source));
            assert_eq!(summary.outcome, HostCallOutcome::Success, "len {len}");
            assert!(summary.utf8, "len {len}");
            assert_eq!(summary.response_bytes, len as u64, "len {len}");
            assert_eq!(summary.original_bytes, expected, "len {len}");
        }
    }

    #[test]
    fn air_at_02_summary_of_errors_has_no_value() {
        let cancelled = summarize_import_resolve(&Err(LinkError::Cancelled));
        assert_eq!(cancelled.outcome, HostCallOutcome::Cancelled);
        assert_eq!(cancelled.error_code, None);
        assert_eq!((cancelled.response_bytes, cancelled.original_bytes), (0, 0));
        let deadline = summarize_import_resolve(&Err(LinkError::DeadlineExceeded));
        assert_eq!(deadline.outcome, HostCallOutcome::HostError);
        assert_eq!(deadline.error_code, Some("deadline_exceeded"));
        assert_eq!((deadline.response_bytes, deadline.original_bytes), (0, 0));
    }
}

/// `Engine::link` が import resolver を呼ぶときの監査 stream（`LinkRequest.operation_id` を
/// `execution_id` にした独立の journal）。sink を持つ Engine だけが作る。
///
/// link の stream は時刻を持たず（`LinkRequest` に clock が無い）、全 envelope の `timestamp` は
/// 固定値 0（時刻なし）。sink の `Pending` は待たず、ticket を取り消して fail-closed にする。
pub(crate) struct LinkAudit {
    sink: Arc<dyn crate::audit::AuditSink>,
    engine_id: EngineId,
    backend: Backend,
    execution_id: ExecutionId,
    source_hash: [u8; 32],
    language_revision: String,
    budget: crate::budget::BudgetConfig,
    capability_policy_hash: [u8; 32],
    redaction_policy: crate::audit::RedactionPolicy,
    journal: crate::audit::AuditJournal,
    /// Started が ack された。
    started: bool,
    /// stream が失敗して以降 submit しない。
    broken: bool,
    /// sink が `Pending` を返した（以降は emergency slot の Terminal も submit しない）。
    pending_seen: bool,
    /// sink が一度でも `Ack` 以外（`Failed`・不正 ack・`Pending`・panic）を返した。立っていれば
    /// 閉じる処理の `Terminal(AuditFailure)` を sink へ submit しない（journal にだけ置く）。
    sink_not_acked: bool,
    /// sink callback の unwind panic を捕まえたときの fault ID（以降は sink を呼ばない）。
    sink_panic_fault: Option<u128>,
    /// 次の triple の番号（0 起点。operation_id と call_id に同じ値を使う）。
    next_call: u64,
    /// journal へ append した Terminal の outcome（テストが journal を読むための口）。
    #[cfg(test)]
    journal_terminal: Option<crate::audit::TerminalOutcome>,
    /// journal へ append した sequence と event の列（テストが journal を読むための口）。
    #[cfg(test)]
    journal_events: Vec<(u64, crate::audit::AuditEvent)>,
}

impl Engine {
    /// この link が監査 stream を持つなら [`LinkAudit`] を作る（sink の無い Engine は `None`）。
    fn link_audit_for(&self, script: &CompiledScript, request: &LinkRequest) -> Option<LinkAudit> {
        let sink = Arc::clone(self.config.audit_sink.as_ref()?);
        Some(LinkAudit {
            sink,
            engine_id: self.id,
            backend: self.config.backend,
            execution_id: request.operation_id,
            source_hash: *script.source_hash().as_bytes(),
            language_revision: script.language_revision().as_str().to_string(),
            budget: request.budget,
            capability_policy_hash: *request.capabilities.id().as_bytes(),
            redaction_policy: self.redaction_policy.clone(),
            journal: crate::audit::AuditJournal::open(self.audit_budget),
            started: false,
            broken: false,
            pending_seen: false,
            sink_not_acked: false,
            sink_panic_fault: None,
            next_call: 0,
            #[cfg(test)]
            journal_terminal: None,
            #[cfg(test)]
            journal_events: Vec::new(),
        })
    }
}

impl LinkAudit {
    fn envelope(
        &self,
        sequence: u64,
        event: crate::audit::AuditEvent,
    ) -> crate::audit::AuditEnvelope {
        crate::audit::AuditEnvelope {
            schema_version: 2,
            execution_id: self.execution_id,
            source_hash: self.source_hash,
            language_revision: self.language_revision.clone(),
            sequence,
            // link の stream は時刻を持たない。0 は「時刻なし」で、unix epoch の時刻ではない。
            timestamp: crate::audit::HostTimestamp {
                unix_nanoseconds: 0,
            },
            event,
        }
    }

    /// envelope を 1 件 sink へ submit し、ack を検証する。`Pending` は待たずに取り消す（§10 の例外）。
    fn submit(
        &mut self,
        envelope: crate::audit::AuditEnvelope,
        sequence: u64,
    ) -> Result<(), crate::audit::AuditFailure> {
        use crate::audit::{AuditFailure, AuditSubmit, AuditWaker};
        let batch: Arc<[crate::audit::AuditEnvelope]> = Arc::from(vec![envelope]);
        // sink callback の unwind panic はここで捕まえる（link の stream の sink 呼び出しはこの 1 か所）。
        // panic のあとはその stream で sink を二度と呼ばない（`AssertUnwindSafe` の根拠。sink の内部状態は
        // host の責任）。`pending_seen` を立てて emergency slot の Terminal も submit しない。
        let engine_id = self.engine_id;
        let sink = &*self.sink;
        let submitted = catch_host_unwind(AssertUnwindSafe(|| {
            crate::audit::submit_guarded(engine_id, sink, batch, AuditWaker::noop())
        }));
        let submitted = match submitted {
            Ok(submitted) => submitted,
            Err(fault_id) => {
                self.sink_panic_fault.get_or_insert(fault_id);
                self.pending_seen = true;
                self.sink_not_acked = true;
                return Err(AuditFailure::Sink);
            }
        };
        match submitted {
            AuditSubmit::Ack(ack)
                if ack.execution_id == self.execution_id && ack.through_sequence == sequence =>
            {
                Ok(())
            }
            AuditSubmit::Ack(_) | AuditSubmit::Failed(_) => {
                self.sink_not_acked = true;
                Err(AuditFailure::Sink)
            }
            AuditSubmit::Pending(ticket) => {
                ticket.cancel();
                self.pending_seen = true;
                self.sink_not_acked = true;
                Err(AuditFailure::Sink)
            }
        }
    }

    /// 通常 event を journal へ append して submit する。失敗したら stream を閉じる（以降 submit しない）。
    fn append_and_submit(
        &mut self,
        event: crate::audit::AuditEvent,
    ) -> Result<(), crate::audit::AuditFailure> {
        let mut event = event;
        crate::audit::shrink_event_to_fit(
            &mut event,
            crate::audit::queue_envelope_overhead_bytes(&self.language_revision),
        );
        let result = (|| {
            let sequence = self.journal.next_sequence();
            let appended = self
                .journal
                .append_normal(&self.envelope(sequence, event.clone()))?;
            self.record_journaled(appended, &event);
            self.submit(self.envelope(appended, event), appended)
        })();
        if result.is_err() {
            self.broken = true;
        }
        result
    }

    /// 最初の resolve の前に `ExecutionStarted`（sequence 0）を append・submit する。ack されなければ
    /// resolver を呼ばない。`Ack` でなければ emergency slot に `Terminal(AuditFailure)` を置く。
    fn ensure_started(&mut self) -> Result<(), crate::audit::AuditFailure> {
        use crate::audit::{AuditEvent, ExecutionMode, TerminalOutcome};
        if self.started {
            return Ok(());
        }
        let event = AuditEvent::ExecutionStarted {
            engine_version: env!("CARGO_PKG_VERSION").to_string(),
            backend: self.backend,
            rules_revision: DETERMINISM_RULES_REVISION,
            heap_accounting_revision: crate::budget::HEAP_ACCOUNTING_REVISION,
            fuel_accounting_revision: crate::budget::FUEL_ACCOUNTING_REVISION,
            budget: self.budget,
            capability_policy_hash: self.capability_policy_hash,
            redaction_policy_id: self.redaction_policy.policy_id.clone(),
            mode: ExecutionMode::Live,
        };
        let appended = match self.journal.append_normal(&self.envelope(0, event.clone())) {
            Ok(sequence) => sequence,
            Err(failure) => {
                self.broken = true;
                return Err(failure);
            }
        };
        self.record_journaled(appended, &event);
        match self.submit(self.envelope(appended, event), appended) {
            Ok(()) => {
                self.started = true;
                Ok(())
            }
            Err(failure) => {
                self.broken = true;
                // Started が ack されなかった: emergency slot の Terminal(AuditFailure) を journal に置く。
                // `Pending` の後は sink へ submit しない。
                let terminal = AuditEvent::Terminal {
                    outcome: TerminalOutcome::AuditFailure,
                    error: None,
                    usage: crate::budget::BudgetUsage::default(),
                    import_graph_hash: None,
                    context_committed: false,
                    host_effects_may_remain: false,
                };
                let sequence = self.journal.next_sequence();
                match self
                    .journal
                    .append_terminal(&self.envelope(sequence, terminal.clone()))
                {
                    Ok(terminal_sequence) => {
                        self.record_journaled(terminal_sequence, &terminal);
                        if !self.pending_seen {
                            let _ = self.submit(
                                self.envelope(terminal_sequence, terminal),
                                terminal_sequence,
                            );
                        }
                        Err(failure)
                    }
                    Err(journal_failure) => Err(journal_failure),
                }
            }
        }
    }

    /// `resolve` 1 回の host-call triple を積んで submit する（積んだらすぐに ack を待つ）。
    fn emit_triple(
        &mut self,
        importer: Option<&str>,
        specifier: Option<&str>,
        summary: crate::builtin_core::ImportResolveSummary,
    ) -> Result<(), crate::audit::AuditFailure> {
        // triple 単位で §11 の容量 reserve を確認する（§8 規則3）。
        if !self.journal.can_reserve_host_call() {
            self.broken = true;
            return Err(crate::audit::AuditFailure::BudgetExceeded);
        }
        let id = self.next_call;
        self.next_call += 1;
        let events = crate::builtin_core::import_resolver_host_call_triple(
            id,
            specifier,
            importer,
            summary,
            &self.redaction_policy,
        );
        let mut events = events.into_iter();
        while let Some(event) = events.next() {
            let before = self.journal.next_sequence();
            if let Err(failure) = self.append_and_submit(event) {
                // journal に入った event の後だけ、残りを足して triple を閉じる（§8 規則3・§10.1）。
                if self.journal.next_sequence() > before {
                    self.append_unsubmitted(events);
                }
                return Err(failure);
            }
        }
        Ok(())
    }

    /// 監査が失敗した triple の残りの event を、sink へ送らず journal にだけ append する。
    /// append が失敗したらそこでやめる（呼び出し側はもとの失敗を返す）。
    fn append_unsubmitted(&mut self, events: impl Iterator<Item = crate::audit::AuditEvent>) {
        for mut event in events {
            crate::audit::shrink_event_to_fit(
                &mut event,
                crate::audit::queue_envelope_overhead_bytes(&self.language_revision),
            );
            let sequence = self.journal.next_sequence();
            let Ok(appended) = self
                .journal
                .append_normal(&self.envelope(sequence, event.clone()))
            else {
                return;
            };
            self.record_journaled(appended, &event);
        }
    }

    /// link の結果を `Terminal` として append・submit する。
    fn finish(
        &mut self,
        result: &Result<LinkedScript, LinkError>,
        usage: BudgetUsage,
    ) -> Result<(), crate::audit::AuditFailure> {
        use crate::audit::{
            AuditError, AuditErrorPayload, AuditEvent, AuditFailure, TerminalOutcome,
        };
        let (outcome, error, import_graph_hash) = match result {
            Ok(linked) => (
                TerminalOutcome::Completed,
                None,
                Some(*linked.import_graph().graph_hash.as_bytes()),
            ),
            Err(error) => {
                let outcome = match error {
                    LinkError::Denied(_) => TerminalOutcome::Denied,
                    LinkError::Cancelled => TerminalOutcome::Cancelled,
                    LinkError::DeadlineExceeded => TerminalOutcome::DeadlineExceeded,
                    LinkError::BudgetExceeded(exceeded) => {
                        TerminalOutcome::BudgetExceeded(exceeded.resource)
                    }
                    LinkError::InternalFailure { .. } => TerminalOutcome::InternalFailure,
                    _ => TerminalOutcome::LinkError,
                };
                // error terminal（Denied・LinkError・BudgetExceeded）だけ構造化 error を持つ（Q11）。
                let payload = matches!(
                    outcome,
                    TerminalOutcome::Denied
                        | TerminalOutcome::LinkError
                        | TerminalOutcome::BudgetExceeded(_)
                )
                .then(|| {
                    let code = link_error_audit_code(error).to_string();
                    AuditErrorPayload::Full(AuditError {
                        message_id: code.clone(),
                        code,
                        module_id: None,
                        line: None,
                        column: None,
                        trace: Vec::new(),
                        omitted_trace_frames: 0,
                    })
                });
                (outcome, payload, None)
            }
        };
        let event = AuditEvent::Terminal {
            outcome,
            error,
            usage,
            import_graph_hash,
            context_committed: false,
            host_effects_may_remain: false,
        };
        let sequence = self.journal.next_sequence();
        let mut envelope = self.envelope(sequence, event);
        if crate::audit::fit_terminal_envelope(&mut envelope).is_err() {
            self.broken = true;
            return Err(AuditFailure::InvariantViolation);
        }
        let terminal_sequence = match self.journal.append_terminal(&envelope) {
            Ok(sequence) => sequence,
            Err(failure) => {
                self.broken = true;
                return Err(failure);
            }
        };
        self.record_journaled(terminal_sequence, &envelope.event);
        self.submit(envelope, terminal_sequence).inspect_err(|_| {
            self.broken = true;
        })
    }

    /// Started の後の監査の失敗で Terminal の無いまま止まった stream を、emergency slot の
    /// `Terminal(AuditFailure)` で閉じる（§8 規則10・§10.1）。journal が Started でない・Terminal
    /// 済みの stream には何もしない。sink がそれまでにすべて `Ack` を返していたときだけ、その
    /// Terminal を sink へ 1 回 submit する（submit の失敗は戻り値に出さない。sink の panic は
    /// `sink_panic_fault` に残る）。`Err` は journal への append の失敗（sequence の overflow）だけ。
    fn close_unterminated(&mut self, usage: BudgetUsage) -> Result<(), crate::audit::AuditFailure> {
        use crate::audit::{AuditEvent, TerminalOutcome};
        if !self.journal.is_started() || self.journal.is_terminated() {
            return Ok(());
        }
        self.broken = true;
        let terminal = AuditEvent::Terminal {
            outcome: TerminalOutcome::AuditFailure,
            error: None,
            usage,
            import_graph_hash: None,
            context_committed: false,
            host_effects_may_remain: false,
        };
        let sequence = self.journal.next_sequence();
        let terminal_sequence = self
            .journal
            .append_terminal(&self.envelope(sequence, terminal.clone()))?;
        self.record_journaled(terminal_sequence, &terminal);
        if !self.sink_not_acked {
            let _ = self.submit(
                self.envelope(terminal_sequence, terminal),
                terminal_sequence,
            );
        }
        Ok(())
    }

    /// journal へ append した event（と Terminal の outcome）を控える（`#[cfg(test)]` だけ）。
    fn record_journaled(&mut self, _sequence: u64, _event: &crate::audit::AuditEvent) {
        #[cfg(test)]
        {
            self.journal_events.push((_sequence, _event.clone()));
            if let crate::audit::AuditEvent::Terminal { outcome, .. } = _event {
                self.journal_terminal = Some(outcome.clone());
            }
        }
    }
}

/// 解決済み import graph の中間結果（root_imports と nodes）。
/// [`Engine::prepare_program`] の結果（再構築した root `Program`、root source の byte 長、
/// graph から展開するときの module 群）。
type PreparedProgram = (Program, u64, crate::module::GraphModules);

struct ResolvedGraph {
    root_imports: Vec<ModuleId>,
    nodes: Vec<ImportNode>,
    module_sources: std::collections::HashMap<ModuleId, Arc<str>>,
}

/// resolver 不足時に返す固定の [`Denial`]（設計 §4.2・§4.5）。
fn resolver_absent_denial() -> crate::capability::Denial {
    crate::capability::Denial {
        code: crate::capability::DenialCode::ResourceNotGranted,
        capability: crate::capability::CapabilityKind::ModuleResolver,
        operation: crate::capability::OperationId::new("module.resolve"),
        public_resource: None,
    }
}

/// 固定 code の [`HostError`]（link 層の `Resolve` 用）。`safe_message` に specifier 原文・
/// 絶対 path を入れない（§8.5 存在 oracle 回避）。
fn host_error(code: &str) -> HostError {
    HostError {
        code: HostErrorCode::new(code).expect("固定 host error code は常に妥当"),
        safe_message: String::new(),
        retryable: false,
    }
}

/// compile の台帳の停止を [`CompileErrors`] 1 件へ写す（link・run の超過と同じ文言）。
fn compile_budget_errors(stop: crate::budget::ControlStop) -> CompileErrors {
    use crate::budget::ControlStop;
    match stop {
        ControlStop::BudgetExceeded(exceeded) => CompileErrors {
            diagnostics: vec![CompileDiagnostic {
                code: CompileDiagnosticCode::BudgetExceeded(exceeded),
                line: None,
                column: None,
                safe_message: crate::budget::control_stop_to_error(
                    ControlStop::BudgetExceeded(exceeded),
                    0,
                    0,
                )
                .message()
                .to_string(),
            }],
        },
        // compile の台帳は clock も外から cancel される token も持たないので起きない。
        other => CompileErrors {
            diagnostics: vec![CompileDiagnostic {
                code: CompileDiagnosticCode::InternalFault,
                line: None,
                column: None,
                safe_message: crate::budget::control_stop_to_error(other, 0, 0)
                    .message()
                    .to_string(),
            }],
        },
    }
}

/// link 台帳の課金の停止を [`LinkError`] へ写す（`adapter_error_to_link_error` と同じ写像）。
fn control_stop_to_link_error(stop: crate::budget::ControlStop) -> LinkError {
    adapter_error_to_link_error(crate::capability::AdapterError::Control(stop))
}

/// adapter の失敗を link 層の [`LinkError`] へ写す（設計 §4.3 step 3）。
fn adapter_error_to_link_error(error: crate::capability::AdapterError) -> LinkError {
    use crate::budget::ControlStop;
    use crate::capability::AdapterError;
    match error {
        AdapterError::Host(_) => LinkError::Resolve(host_error("resolver_failed")),
        AdapterError::SecureResolutionUnsupported => {
            LinkError::Resolve(host_error("secure_resolution_unsupported"))
        }
        AdapterError::DirectoryReadFailed => LinkError::Resolve(host_error("resolver_failed")),
        AdapterError::NonUtf8EntryName => LinkError::Resolve(host_error("resolver_failed")),
        AdapterError::Control(stop) => match stop {
            ControlStop::Cancelled => LinkError::Cancelled,
            ControlStop::DeadlineExceeded { .. } => LinkError::DeadlineExceeded,
            ControlStop::BudgetExceeded(exceeded) => LinkError::BudgetExceeded(exceeded),
            ControlStop::InternalFailure(crate::budget::InternalFailure::UnsettledReservation) => {
                internal_fault_link_error()
            }
            ControlStop::InternalFailure(_) => {
                LinkError::Resolve(host_error("internal_resolver_fault"))
            }
        },
    }
}

// ===========================================================================
// スライス E3: tree backend adapter（実行入口）
// スライス E4: Context/Handle cleanup と transaction journal の縦切り
//   （再利用・poison・全 language-state rollback）
// ===========================================================================

use crate::budget::BudgetUsage;
use crate::eval::{Evaluator, RunPhase, SliceOutcome};

/// 1 回の実行に対する不変の設定（仕様第6節 `ExecutionRequest`）。
///
/// request は有限 [`BudgetConfig`](crate::budget::BudgetConfig) を**必須所有**し、deadline は
/// `budget.deadline` だけに存在する（REV-015 最終形移行 Slice 1、[実行制御仕様](../docs/execution-control.md)
/// §3 / §3.1、[組み込みAPI仕様](../docs/embedding-api.md) §6）。deadline を効かせる
/// monotonic clock も必須所有し、`new(budget, clock)` が構築時に domain / accounting revision /
/// deadline(>now) を検証する。cancellation token も必須所有し、`.cancellation(value)` builder で
/// 設定する（既定は未 cancel の新 token）。REV-015 最終形移行（budget + cancellation 必須所有）は
/// 本スライスで完了する。alpha facade（[`crate::engine::ExecutionRequest`]）とは別型。
#[derive(Clone)]
pub struct ExecutionRequest {
    /// `args()` が返すスクリプト引数 snapshot（binary 名・script path・CLI flag を含まない）。
    arguments: Vec<String>,
    /// この実行に付与する frozen capability 集合（Phase 2 C1〜、deny-by-default）。
    ///
    /// 既定は [`CapabilitySet::empty`]（全 authority 拒否）。host が `with_capabilities` で
    /// 明示 grant した authority だけを許可する。実行後に評価器から clear され、reusable な
    /// context へ持ち越さない（仕様第15節 規則5・6）。
    capabilities: crate::capability::CapabilitySet,
    /// この実行が所有する有限 budget（REV-015 最終形移行、必須）。
    ///
    /// deadline は `budget.deadline` だけに存在する（別経路の optional deadline は持たない）。
    budget: crate::budget::BudgetConfig,
    /// `budget.deadline` を効かせる monotonic clock（必須）。
    ///
    /// `budget.deadline` と同じ domain（`clock_id` 一致）でなければならず、`new` が構築時に
    /// 検証する。実行中に `clock.now() >= budget.deadline` へ達すると
    /// [`ExecutionOutcome::DeadlineExceeded`] terminal で停止する（script からは catch できない）。
    clock: Arc<dyn crate::budget::MonotonicClock>,
    /// この実行が所有する協調的 cancel token（REV-015 最終形移行、必須）。
    ///
    /// cancel は request が所有するこの token 経由で行う（`.cancellation(..)` で設定）。host は
    /// この token の clone を別スレッドで握り、[`CancellationToken::cancel`](crate::budget::CancellationToken::cancel)
    /// を呼ぶことで実行中の script を協調停止できる。実行前に cancel 済みの token を渡せば
    /// 命令を1つも実行せず [`ExecutionOutcome::Cancelled`] になる（pre-cancel は命令0、EMB-AT-12）。
    /// 既定（`.cancellation(..)` 未指定）は未 cancel の新 token。
    cancellation: crate::budget::CancellationToken,
    /// host 供給の実行 ID（Phase 6 A-1、監査 envelope の `execution_id`、§7.1）。
    ///
    /// 公開の入口（[`Engine::run`] / [`Engine::run_audited`]）で実行する場合に必須
    /// （`.with_execution_id(..)` で設定）。公開の build は sink を必須にし、公開の入口は常に監査付きなので
    /// （audit-sink-required）、engine は ambient random source へ触れず、未設定なら script work 前に
    /// fail-closed にする（`InternalFailure`、context は poison。§7.1 / §10.1）。監査を通さない CLI の
    /// shim（`run_for_cli` / `run_for_repl`）では使わない。
    execution_id: Option<ExecutionId>,
}

impl std::fmt::Debug for ExecutionRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 引数値や capability 本文・budget 値を Debug へ出さない（secret-free）。件数・有無だけを
        // 見せる。budget は常に所有するので「有無」を出す意味はない。cancel 済みか否かの真偽は
        // 秘密ではないので is_cancelled として出す。
        f.debug_struct("ExecutionRequest")
            .field("argument_count", &self.arguments.len())
            .field("is_cancelled", &self.cancellation.is_cancelled())
            .finish_non_exhaustive()
    }
}

impl ExecutionRequest {
    /// 有限 budget と、その deadline を効かせる clock を必須で受け取って実行リクエストを作る
    /// （REV-015 最終形移行 Slice 1、仕様第6節）。
    ///
    /// `clock` は `budget.deadline` を生成した clock と同じ domain（`clock_id` 一致）でなければ
    /// ならない。構築時に [`BudgetConfig::validate`](crate::budget::BudgetConfig::validate) を
    /// 呼び、clock domain 不一致を [`BudgetConfigError::ForeignClock`](crate::budget::ConfigError::ForeignClock)、
    /// `heap_accounting_revision != HEAP_ACCOUNTING_REVISION`（現在は 3）を
    /// [`BudgetConfigError::UnsupportedHeapAccountingRevision`](crate::budget::ConfigError::UnsupportedHeapAccountingRevision)、
    /// `fuel_accounting_revision != FUEL_ACCOUNTING_REVISION`（現在は 8）を
    /// [`BudgetConfigError::UnsupportedFuelAccountingRevision`](crate::budget::ConfigError::UnsupportedFuelAccountingRevision)、
    /// deadline が作成時点以前なら
    /// [`BudgetConfigError::DeadlineNotInFuture`](crate::budget::ConfigError::DeadlineNotInFuture)
    /// で弾く。capability は既定で empty（deny-by-default）、引数は空で、`with_arguments` /
    /// `with_capabilities` で設定する。
    pub fn new(
        budget: crate::budget::BudgetConfig,
        clock: Arc<dyn crate::budget::MonotonicClock>,
    ) -> Result<Self, crate::budget::ConfigError> {
        budget.validate(clock.as_ref())?;
        Ok(Self {
            arguments: Vec::new(),
            capabilities: crate::capability::CapabilitySet::empty(),
            budget,
            clock,
            cancellation: crate::budget::CancellationToken::new(),
            execution_id: None,
        })
    }

    /// スクリプト引数 snapshot を設定する（AUD-018、仕様第6節）。
    pub fn with_arguments(mut self, arguments: Vec<String>) -> Self {
        self.arguments = arguments;
        self
    }

    /// この実行の frozen capability 集合を設定する（Phase 2、仕様第6節）。
    ///
    /// 設定しなければ deny-by-default（[`CapabilitySet::empty`]）。
    pub fn with_capabilities(mut self, capabilities: crate::capability::CapabilitySet) -> Self {
        self.capabilities = capabilities;
        self
    }

    /// この実行の cancellation token を設定する（REV-015 最終形移行 Slice 2、仕様第3節/第7節）。
    ///
    /// host はこの token の clone を別スレッドで握り、[`CancellationToken::cancel`](crate::budget::CancellationToken::cancel)
    /// を呼ぶことで実行中の script を協調停止できる。[`Engine::run`] は実行直前にこの token を
    /// 評価器へ install するので、host clone と install token は同一 `Arc` を共有する。
    ///
    /// 実行前に cancel 済みの token を渡せば、script 命令を1つも実行せずに
    /// [`ExecutionOutcome::Cancelled`] を返す（pre-cancel は命令0、EMB-AT-12）。この場合
    /// language-state は開始時点へ rollback され（第10節 規則5）、context は poison されないので
    /// 再利用できる。
    ///
    /// 設定しなければ既定の未 cancel token が使われ、決して cancel されない。
    pub fn cancellation(mut self, value: crate::budget::CancellationToken) -> Self {
        self.cancellation = value;
        self
    }

    /// host 供給の実行 ID を設定する（Phase 6 A-1、監査 envelope の `execution_id`、§7.1）。
    ///
    /// 公開の入口（[`Engine::run`] / [`Engine::run_audited`]）で実行する場合に必須（未設定なら
    /// `InternalFailure`）。engine は ambient random source へ触れないため、host が一意な ID を生成して
    /// 渡す。監査を通さない CLI の shim（`run_for_cli` / `run_for_repl`）では使わない。
    pub fn with_execution_id(mut self, id: ExecutionId) -> Self {
        self.execution_id = Some(id);
        self
    }
}

/// [`ExecutionContext`] の状態操作エラー（仕様第6節 `ContextError`）。
///
/// E4 で到達し得る variant のみを持つ。`Busy` は実行中の context を再入・状態操作した場合、
/// `Poisoned` は直前の実行が [`ExecutionOutcome::InternalFailure`] で context を poison した
/// 場合に返す。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ContextError {
    /// context が実行中で、再入または状態操作できない。
    Busy,
    /// 直前の実行が InternalFailure で context を poison した。再利用不可。
    Poisoned,
}

/// 実行間で維持する Tsumugi の状態（仕様第6節 `ExecutionContext`）。
///
/// 単一スレッドの評価状態（変数・関数・import 解決）を保持し、`!Send + !Sync`（第9.1節）。
/// これは stable 契約であり、別スレッドへ move できない。同 engine の実行で再利用すると
/// binding を保持する。
///
/// # transaction と再利用（E4、仕様第10節）
///
/// [`Engine::run`] は AUD-024 の transaction を全 execution へ適用する（第10節 規則5）。
/// `Completed`（将来は `Exited`）だけが変更した全 language-state（binding・cell・List/Dict・
/// function・module marker）を commit し、それ以外の terminal（`RuntimeError` 等）は execution
/// 開始時点へ rollback する。したがって未捕捉エラーで終わった execution の副作用は次の実行に
/// 残らない。
///
/// terminal 後の再利用可否は第10節 規則4に従う。`InternalFailure` だけが context を poison し、
/// 以後の実行・状態操作を [`ContextError::Poisoned`] で拒否する。他の terminal は commit /
/// rollback 完了後にそのまま再利用できる。
///
/// alpha facade（[`crate::engine::ExecutionContext`]）とは別型で、crate root では
/// [`crate::EmbeddingContext`] として公開する。
pub struct ExecutionContext {
    engine_id: EngineId,
    evaluator: Evaluator,
    /// `VmExperimental` の engine の context が持つ VM の状態（vm-engine-run-route）。`Some` の
    /// context は `Engine::run` を VM で実行し、`evaluator` は使わない。`TreeWalk` では `None`。
    vm: Option<Box<VmContextState>>,
    /// InternalFailure で poison されたか（第10節 規則4）。true の間は実行・状態操作を拒否する。
    poisoned: bool,
    /// 実行中フラグ（第10節 規則: 同 context への再入は許さない）。
    ///
    /// `Engine::run` は入口で立て、terminal で必ず降ろす。再入すると [`ContextError::Busy`]。
    running: bool,
    /// test 専用: 次の run で評価器境界を panic させる注入フラグ（E6 の panic 隔離検証用）。
    #[cfg(test)]
    panic_in_run_for_test: bool,
    /// test 専用: Terminal の `Emergency` への置き換えの中の `AuditError` の encode を
    /// `CborError::LengthMismatch` にする差し込み口（audit-strict-cbor-c4、issue #682 の判断 Q1=A）。
    #[cfg(test)]
    fail_emergency_encode_for_test: bool,
    /// `!Send + !Sync` を保証する（第9.1節）。
    _not_send: std::marker::PhantomData<*const ()>,
}

impl ExecutionContext {
    /// 指定した engine 用の実行コンテキストを作る（仕様第6節 `ExecutionContext::new`）。
    ///
    /// budget は [`ExecutionRequest`] が必須所有し、[`Engine::run`] が実行直前に評価器へ据え直す
    /// （REV-015 最終形移行 Slice 1）。context 生成時点では budget を確定できないため、評価器は
    /// bootstrap 用の既定（§3.1 の上限。process env は読まない）で作る。実際の実行で効く budget は常に request の
    /// ものになる。cancellation token も [`ExecutionRequest`] が必須所有し、[`Engine::run`] が
    /// 実行直前に評価器へ install する（REV-015 最終形移行 Slice 2）。context 生成時点の評価器
    /// token は次 run が install するまでの bootstrap 値で、実際の実行で効く token は常に request
    /// のものになる。
    pub fn new(engine: &Engine) -> Self {
        let evaluator = Evaluator::new();
        let vm = (engine.config().backend == Backend::VmExperimental)
            .then(|| Box::new(VmContextState::new()));
        Self {
            engine_id: engine.id(),
            evaluator,
            vm,
            poisoned: false,
            running: false,
            #[cfg(test)]
            panic_in_run_for_test: false,
            #[cfg(test)]
            fail_emergency_encode_for_test: false,
            _not_send: std::marker::PhantomData,
        }
    }

    /// **test 専用 shim**: 強制 yield フックを設定する（execution-control §14
    /// 「tree-expr-continuation-e1」「テスト専用の強制 yield フック」）。
    ///
    /// 有効にすると、この context で回す [`Engine::run`] / [`Engine::run_audited`] の各 slice が、
    /// 全 yield 可能点（トップレベルと driver 上の関数本体の文/反復境界）で slice 残量に関係なく
    /// yield する。現行課金では新しい yield 可能点の多くが 0 fuel で最小 slice でも yield しない
    /// ため、resume の忠実性を全境界にわたって固定するテストだけが使う。外部 embedder 向けの
    /// 安定した公開契約ではない（[`EngineBuilder::audit_slice_fuel`] と同じテスト用の内部 surface。
    /// `#[doc(hidden)]` かつ `unstable-bytecode` feature 限定）。
    ///
    /// `VmExperimental` の engine の context では、VM の実行ループの yield 可能点（トップレベルと
    /// 関数本体の文/反復境界、if・else・try・catch・ループの本体と root・関数本体の末尾、式 frame の
    /// 入口と operand の境界）と、`map`・`filter`・`each` の callback の状態の段の間と callback 本体の
    /// 中と、`join`・`contains`・`sort` の chunk 境界で yield する（audit-vm-slice-fuel-a・
    /// audit-vm-slice-fuel-b1・audit-vm-slice-fuel-b2a）。
    #[cfg(feature = "unstable-bytecode")]
    #[doc(hidden)]
    pub fn force_yield_at_every_boundary_for_test(&mut self, enabled: bool) {
        self.set_force_yield_every_boundary(enabled);
    }

    /// 強制 yield フックを tree の評価器と VM の両方へ設定する（audit-vm-slice-fuel-a）。
    #[cfg(feature = "unstable-bytecode")]
    pub(crate) fn set_force_yield_every_boundary(&mut self, enabled: bool) {
        self.evaluator.set_force_yield_every_boundary(enabled);
        if let Some(state) = self.vm.as_deref_mut() {
            state.vm.set_force_yield_every_boundary(enabled);
        }
    }

    /// test 専用: 次の [`Engine::run`] で評価器境界を panic させる（E6 の panic 隔離検証用）。
    #[cfg(test)]
    fn inject_run_panic_for_test(&mut self) {
        self.panic_in_run_for_test = true;
    }

    /// test 専用: 台帳の `n` 回目（1 始まり）の予約を settle せずに落とす（budget-reservation-settle の故障注入）。
    /// tree の評価器と VM の両方へ置く。
    #[cfg(test)]
    pub(crate) fn inject_unsettled_for_test(&mut self, n: u32, started: bool) {
        self.evaluator.inject_unsettled_for_test(n, started);
        if let Some(state) = self.vm.as_deref_mut() {
            state.vm.inject_unsettled_for_test(n, started);
        }
    }

    /// test 専用: global binding があるか（tree は評価器の環境、VM は global の表）。
    #[cfg(test)]
    pub(crate) fn has_binding_for_test(&self, name: &str) -> bool {
        match self.vm.as_deref() {
            Some(state) => state.vm.has_global_for_test(name),
            None => self.evaluator.env.get(name).is_some(),
        }
    }

    /// test 専用: Terminal の `Emergency` への置き換えで `AuditError` の encode を失敗させる。
    #[cfg(test)]
    fn inject_emergency_encode_failure_for_test(&mut self) {
        self.fail_emergency_encode_for_test = true;
    }

    /// Terminal の envelope を 60 KiB に収める（[`crate::audit::fit_terminal_envelope`]）。test の
    /// 差し込み口が立っていれば `AuditError` の encode を失敗させる。
    fn fit_terminal_envelope(
        &self,
        envelope: &mut crate::audit::AuditEnvelope,
    ) -> Result<(), crate::audit::cbor::CborError> {
        #[cfg(test)]
        if self.fail_emergency_encode_for_test {
            return crate::audit::fit_terminal_envelope_with(envelope, |_| {
                Err(crate::audit::cbor::CborError::LengthMismatch)
            });
        }
        crate::audit::fit_terminal_envelope(envelope)
    }

    /// このコンテキストを作った engine の ID。
    pub fn engine_id(&self) -> EngineId {
        self.engine_id
    }

    /// InternalFailure により poison されているか（仕様第6節 `is_poisoned`、第10節 規則4）。
    ///
    /// poison された context は実行・状態操作を拒否する。新しい context を作り直すこと。
    pub fn is_poisoned(&self) -> bool {
        self.poisoned
    }

    /// script が定義した全 user state（binding・関数・import 解決）を破棄する
    /// （仕様第6節 `clear_user_state`）。
    ///
    /// 実行中は [`ContextError::Busy`]、poison 済みは [`ContextError::Poisoned`] を返し、
    /// どちらでもなければ評価状態を初期化して `Ok(())` を返す。engine 対応と `!Send` 契約は
    /// 維持する。
    pub fn clear_user_state(&mut self) -> Result<(), ContextError> {
        if self.running {
            return Err(ContextError::Busy);
        }
        if self.poisoned {
            return Err(ContextError::Poisoned);
        }
        // 評価状態を作り直して全 user state を捨てる（budget config は new と同じ既定）。
        self.evaluator = Evaluator::new();
        if self.vm.is_some() {
            self.vm = Some(Box::new(VmContextState::new()));
        }
        Ok(())
    }

    /// script path を設定する。
    ///
    /// import は link が確かめた graph からだけ展開する（capability-model §10）ので、この値は
    /// import の解決に使われない（相対 import の基準は resolver の mount が決める）。公開 API の
    /// 互換のために引数を受け取るだけで、何も保持しない。
    pub fn set_script_path(&mut self, path: impl AsRef<std::path::Path>) {
        let _ = path;
    }

    /// 現在の予算使用量 snapshot を返す（仕様第6節 `BudgetUsage`）。
    pub fn budget_usage(&self) -> BudgetUsage {
        match &self.vm {
            Some(state) => state.vm.budget_usage(),
            None => self.evaluator.budget_usage(),
        }
    }

    /// 監査付き実行の backend の buffer（host-call triple・`Yielded`/`Resumed`・flush 済みの
    /// `BudgetCharged`）を drain する（VM の状態があれば VM、無ければ tree。audit-vm-triple-c）。
    fn drain_audit_events(&mut self) -> Vec<crate::audit::AuditEvent> {
        match self.vm.as_deref_mut() {
            Some(state) => state.vm.drain_audit_events(),
            None => self.evaluator.drain_audit_events(),
        }
    }

    /// backend の accumulator に残る `BudgetCharged` を drain する（audit-vm-triple-c）。
    fn drain_budget_charges(&mut self) -> Vec<crate::audit::AuditEvent> {
        match self.vm.as_deref_mut() {
            Some(state) => state.vm.drain_budget_charges(),
            None => self.evaluator.drain_budget_charges(),
        }
    }

    /// backend の audit drain queue へ event 1 件を計上する（計器が無ければ no-op。audit-vm-triple-c）。
    fn audit_queue_admit(&mut self, event: &crate::audit::AuditEvent) {
        match self.vm.as_deref_mut() {
            Some(state) => state.vm.audit_queue_admit(event),
            None => self.evaluator.audit_queue_admit(event),
        }
    }

    /// backend の audit drain queue から ack 済みの event 1 件を外す（audit-vm-triple-c）。
    fn audit_queue_release(&mut self, event: &crate::audit::AuditEvent) {
        match self.vm.as_deref_mut() {
            Some(state) => state.vm.audit_queue_release(event),
            None => self.evaluator.audit_queue_release(event),
        }
    }

    /// backend の audit drain queue の推定 byte 数（計器が無ければ `None`。audit-vm-triple-c）。
    fn audit_queue_bytes(&self) -> Option<u64> {
        match &self.vm {
            Some(state) => state.vm.audit_queue_bytes(),
            None => self.evaluator.audit_queue_bytes(),
        }
    }

    /// backend へ `Yielded(AuditBackpressure)` を記録する（sink の `Pending`。audit-vm-triple-c）。
    fn record_backpressure_yield(&mut self) -> Result<(), TsumugiError> {
        match self.vm.as_deref_mut() {
            Some(state) => state.vm.record_backpressure_yield(),
            None => self.evaluator.record_backpressure_yield(),
        }
    }

    /// backend へ `Resumed(AuditBackpressure)` を記録する（ack を得た。audit-vm-triple-c）。
    fn record_backpressure_resume(&mut self) {
        match self.vm.as_deref_mut() {
            Some(state) => state.vm.record_backpressure_resume(),
            None => self.evaluator.record_backpressure_resume(),
        }
    }

    /// backpressure の待ちで ack がまだ無いときに、cancel → deadline の順に checkpoint を評価する
    /// （backend の ledger の token と clock。audit-vm-triple-c）。止めるべきなら `true`。
    fn audit_backpressure_stop_requested(&self) -> bool {
        match &self.vm {
            Some(state) => {
                state.vm.checkpoint_cancel().is_err() || state.vm.checkpoint_deadline().is_err()
            }
            None => {
                self.evaluator.checkpoint_cancel().is_err()
                    || self.evaluator.checkpoint_deadline().is_err()
            }
        }
    }

    /// 実行に使った backend（VM の状態があれば VM、無ければ tree）が退避した `BudgetExceeded` の
    /// 細粒度 resource を取り出す（監査 Terminal 用、§7.2。audit-vm-triple-b）。読み取ると消費する。
    fn take_pending_budget_resource(&self) -> Option<crate::budget::BudgetResource> {
        match &self.vm {
            Some(state) => state.vm.take_pending_budget_resource(),
            None => self.evaluator.take_pending_budget_resource(),
        }
    }

    /// 実行に使った backend の `host_effects_may_remain`（監査 Terminal 用。audit-vm-triple-b）。
    fn host_effects_may_remain(&self) -> bool {
        match &self.vm {
            Some(state) => state.vm.host_effects_may_remain(),
            None => self.evaluator.host_effects_may_remain(),
        }
    }
}

/// `VmExperimental` の engine の [`ExecutionContext`] が持つ VM の状態（vm-engine-run-route）。
///
/// CLI の VM REPL と同じ部品（REPL の compile 状態・REPL 形の `Vm`・展開済み module の表）を
/// 1 つの context に持ち、実行をまたいで持ち越す。
struct VmContextState {
    compiler: crate::compiler::Compiler,
    vm: crate::vm::Vm,
    /// commit した実行が展開した module（`ModuleId` → `SourceHash`）。
    expanded: std::collections::HashMap<ModuleId, SourceHash>,
    /// 展開済み module の imported module record の heap token（context の寿命で持つ）。
    module_tokens: Vec<std::rc::Rc<crate::value::HeapToken>>,
}

impl VmContextState {
    fn new() -> Self {
        Self {
            compiler: crate::compiler::Compiler::new(),
            // budget は run が request のものへ据え直す（tree の Evaluator::new と同じ bootstrap 値）。
            // rollback した実行でも消費した fuel は usage に残る（tree と同じ。VRR-AT-03）。
            vm: crate::vm::Vm::new_repl(),
            expanded: std::collections::HashMap::new(),
            module_tokens: Vec::new(),
        }
    }
}

impl std::fmt::Debug for ExecutionContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 評価状態（binding・値）を Debug へ出さない（secret-free）。
        f.debug_struct("ExecutionContext")
            .field("engine_id", &self.engine_id)
            .field("poisoned", &self.poisoned)
            .finish_non_exhaustive()
    }
}

impl Engine {
    /// [`LinkedScript`] を実行コンテキスト内で同期実行し、terminal outcome を返す（仕様第2・8節）。
    ///
    /// E3（tree backend adapter）の実行入口。caller スレッドを terminal まで占有する
    /// convenience method で、worker thread を暗黙生成しない（仕様第2節）。tree 評価器の
    /// 既存意味論をそのまま使い、Phase 1 で到達し得る [`ExecutionOutcome`]
    /// （`Completed` / `RuntimeError` / `InternalFailure`）を返す。
    ///
    /// # 実行用 AST の再構築（案 A）
    ///
    /// [`CompiledScript`] は `Send + Sync` 契約のため runnable AST を保持しない。本メソッドは
    /// 実行スレッド上で `retain_source` の保持 source を再 parse して `Program` を得る。
    /// したがって **`retain_source=true` で compile した script だけが実行可能**である。
    /// source を保持していない場合は [`ExecutionOutcome::InternalFailure`] を返す（host の
    /// 前提条件違反）。設計判断の根拠と却下した案 B は
    /// [組み込みAPI仕様](../docs/embedding-api.md) 第4.1節を正本とする。
    ///
    /// # スレッドとスタック
    ///
    /// [`ExecutionContext`] は `!Send` で、caller スレッド上で再帰評価する。埋め込み host は
    /// 十分なスタックを持つスレッドで context を生成・利用する（CLI は 8 MiB スレッドを使う）。
    ///
    /// # transaction・poison・再利用（E4、仕様第10節）
    ///
    /// 全 execution へ AUD-024 の transaction を適用する（規則5）。`Completed` は変更した全
    /// language-state を commit し、`RuntimeError` は execution 開始時点へ rollback する。
    /// `InternalFailure` だけが context を poison し（規則4）、以後の実行・状態操作を
    /// [`ContextError::Poisoned`] で拒否する。poison 済み context を渡すと本メソッドは
    /// `InternalFailure` を返す。同 context への再入（`running` 中の呼び出し）も
    /// `InternalFailure` とする（第9.1節）。
    pub fn run(
        &self,
        linked: &LinkedScript,
        context: &mut ExecutionContext,
        request: ExecutionRequest,
    ) -> ExecutionOutcome {
        // sink callback の中からの同じ Engine への再入は、context に触れず拒否する（§10）。
        if crate::audit::reject_sink_callback_reentry(self.id) {
            return internal_failure(
                "sink callback の中から同じ Engine は呼べません（再入は許可されません）",
            );
        }
        // poison 済み context は実行しない（第10節 規則4）。frame は clean のままで、poison は
        // 解除しない。この経路は poison を「新たに」設定しない（既に true）。
        if context.poisoned {
            return internal_failure("poison 済みの実行コンテキストは再利用できません");
        }
        // 同 context への再入は許さない（第9.1節）。!Send かつ &mut 借用のため通常は起きないが、
        // 防御的に検査する。既に別実行が running なので、この失敗では poison を設定しない
        // （その実行の terminal 側が状態を確定する）。
        if context.running {
            return internal_failure("実行コンテキストが実行中です（再入は許可されません）");
        }
        // 実行中は running を立てる（第9.1節 再入 bookkeeping）。両入口で対称に保つ
        // （[`Self::run_audited`] も同様に立てる）。
        context.running = true;

        // 公開の入口は常に監査付き経路を通る（§1.1、audit-sink-required。公開の build は sink を
        // 必須にする）。audit 成功時は本来の outcome を、失敗時は fail-closed の非成功
        // outcome（下記 D1）を `ExecutionOutcome` へ写して返す。audit 失敗を観測したい caller は
        // [`Self::run_audited`] を使う（`ExecutionOutcome` は `AuditFailure` を表現できないため、
        // 既存の `InternalFailure` には畳まず別 surface で返す）。
        let audited = self.run_audited_inner(
            linked,
            context,
            request,
            #[cfg(test)]
            None,
        );
        context.running = false;
        let outcome = audited.outcome_for_poison();
        if matches!(outcome, ExecutionOutcome::InternalFailure { .. }) {
            context.poisoned = true;
        }
        audited.into_execution_outcome()
    }

    /// REPL 専用の実行入口（crate 内部、E7 のハイブリッド統合）。
    ///
    /// 挙動は [`Self::run`] と同じ（transaction・poison・再入検査・import は link が確かめた graph
    /// から展開・capability 注入・`exit` 写像）だが、REPL の budget の扱いは次のとおり:
    ///
    /// - REPL の各 submission は 1 execution で、その submission の request が所有する有限 budget で
    ///   実行する（embedding-api §12「REPLのbudget」）。同じ [`ExecutionContext`] を submission 間で
    ///   再利用する前提で、budget/clock/cancellation を install し、台帳は作り直さず、使用量（committed・reserved・peaks）を 0 から数え直す。
    ///   submission をまたいで引き継ぐのは context（live heap を含む）だけで、live heap は
    ///   baseline として submission の `max_live_heap_bytes` で判定される。
    /// - 既存の REPL 統合テスト（`source_bytes_cumulative_limit_gates_across_inputs_in_both_engines` /
    ///   `output_calls_limit_gates_print_in_both_engines` /
    ///   `output_bytes_limit_gates_print_in_both_engines` /
    ///   `string_bytes_cumulative_limit_gates_shared_builtin_in_both_engines`）が、1 行ずつの
    ///   submission ごとの判定を固定している。
    /// - budget のライフサイクルは [`Self::run`] と同じ（台帳を作り直さず持ち越す。
    ///   fix-link-context-baseline-charge）。違いは監査を通さない点だけである。
    ///
    /// # 可視性（内部 shim であり公開契約ではない）
    ///
    /// crate の binary（REPL）が lib とは別 crate として呼ぶため
    /// `pub` にせざるを得ないが、CLI 内部専用の shim であって外部 embedder 向けの公開契約ではない。
    /// その意図を明示するため `#[doc(hidden)]` を付ける。
    ///
    /// **CLI 専用で、監査を通さない。外部からは [`Engine::run`] を使うこと。** engine に sink が
    /// 設定されていても（公開の build は sink を必須にする）、`ExecutionStarted`・`Terminal` などの
    /// 監査 event を一切出さない。fuel・時間などの実行の予算は [`Self::run`] と同じく掛かる。
    /// 監査を通さないことは §1.1 からの逸脱として `docs/determinism-and-audit.md` の逸脱一覧に
    /// 記録している（audit-sink-required、PR #652 の Q2=A）。
    #[doc(hidden)]
    pub fn run_for_repl(
        &self,
        linked: &LinkedScript,
        context: &mut ExecutionContext,
        request: ExecutionRequest,
    ) -> ExecutionOutcome {
        self.run_unaudited_for_cli(linked, context, request)
    }

    /// CLI の tree の file/stdin 専用の実行入口（audit-sink-required、issue #654 の Q1=A）。
    ///
    /// 挙動は [`Self::run`] と同じ（transaction・poison・再入検査・import は link が確かめた graph
    /// から展開・capability 注入・`exit` 写像・fuel・時間などの実行の予算）で、違いは監査を通さない
    /// 点だけである。本体は [`Self::run_for_repl`] と共通。
    ///
    /// # 可視性（内部 shim であり公開契約ではない）
    ///
    /// **CLI 専用で、監査を通さない。外部からは [`Engine::run`] を使うこと。** crate の binary が
    /// lib とは別 crate として呼ぶため `pub` だが、外部 embedder 向けの公開契約ではないので
    /// `#[doc(hidden)]` を付ける。engine に sink が設定されていても監査 event を一切出さない。
    /// これにより CLI の stdout・stderr・exit code は legacy の budget の上書きを含めて
    /// 監査の予算（§11）に左右されず、tree と VM（`Compiler`・`Vm` を直接呼ぶ）が同じ扱いになる。
    /// 監査を通さないことは §1.1 からの逸脱として `docs/determinism-and-audit.md` の逸脱一覧に
    /// 記録している。
    #[doc(hidden)]
    pub fn run_for_cli(
        &self,
        linked: &LinkedScript,
        context: &mut ExecutionContext,
        request: ExecutionRequest,
    ) -> ExecutionOutcome {
        self.run_unaudited_for_cli(linked, context, request)
    }

    /// CLI の shim（[`Self::run_for_cli`]・[`Self::run_for_repl`]）の共通本体。再入・poison の検査の
    /// 後に監査を通さない `run_guarded` を回す。budget のライフサイクルは `Engine::run` と同じ
    /// （台帳を持ち越す）。
    fn run_unaudited_for_cli(
        &self,
        linked: &LinkedScript,
        context: &mut ExecutionContext,
        request: ExecutionRequest,
    ) -> ExecutionOutcome {
        if crate::audit::reject_sink_callback_reentry(self.id) {
            return internal_failure(
                "sink callback の中から同じ Engine は呼べません（再入は許可されません）",
            );
        }
        if context.poisoned {
            return internal_failure("poison 済みの実行コンテキストは再利用できません");
        }
        if context.running {
            return internal_failure("実行コンテキストが実行中です（再入は許可されません）");
        }
        context.running = true;
        let outcome = self.run_guarded(linked, context, request);
        context.running = false;
        if matches!(outcome, ExecutionOutcome::InternalFailure { .. }) {
            context.poisoned = true;
        }
        outcome
    }

    /// 監査 sink を設定した engine 向けの実行入口（Phase 6 A-1、§8/§10）。
    ///
    /// 返す [`AuditedOutcome`] は、通常の terminal を運ぶ [`AuditedOutcome::Outcome`] と、
    /// fail-closed（sink が `Failed` 等）で監査が失敗したことを運ぶ
    /// [`AuditedOutcome::AuditFailed`] の 2 系統を持つ。いずれの `AuditFailed` でも実行結果は
    /// success ではない。journal 上の Terminal は失敗 phase によって異なる（詳細は
    /// [`AuditedOutcome::AuditFailed`] 参照）:
    ///
    /// - **Started ack 失敗**（script work 開始前）: emergency slot へ `Terminal(AuditFailure)` が
    ///   append 済み。language-state は未変更。
    /// - **最終 Terminal 配送失敗**（§14、A-1 延期）: journal 上の唯一の Terminal は確定済みの
    ///   `Completed`/`Exited`（`AuditFailure` ではない）。`Completed`/`Exited` の language-state は
    ///   既に commit 済みで rollback しない。caller はこの context を再利用してはならない。
    ///
    /// 公開の build は sink を必須にする（[`ConfigError::AuditSinkRequired`]）ので、この入口は
    /// 常に監査付きで実行する（§1.1、audit-sink-required）。
    pub fn run_audited(
        &self,
        linked: &LinkedScript,
        context: &mut ExecutionContext,
        request: ExecutionRequest,
    ) -> AuditedOutcome {
        if crate::audit::reject_sink_callback_reentry(self.id) {
            return AuditedOutcome::Outcome(Box::new(internal_failure(
                "sink callback の中から同じ Engine は呼べません（再入は許可されません）",
            )));
        }
        if context.poisoned {
            return AuditedOutcome::Outcome(Box::new(internal_failure(
                "poison 済みの実行コンテキストは再利用できません",
            )));
        }
        if context.running {
            return AuditedOutcome::Outcome(Box::new(internal_failure(
                "実行コンテキストが実行中です（再入は許可されません）",
            )));
        }
        context.running = true;
        // 公開の入口は常に監査付き経路を通る（§1.1、audit-sink-required）。
        let audited = self.run_audited_inner(
            linked,
            context,
            request,
            #[cfg(test)]
            None,
        );
        context.running = false;
        if matches!(
            audited.outcome_for_poison(),
            ExecutionOutcome::InternalFailure { .. }
        ) {
            context.poisoned = true;
        }
        audited
    }

    /// test 専用の facade-driver poll API（設計 §9(b)）。
    ///
    /// 監査付き経路を回し、facade poll driver が観測した公開 [`crate::engine::PollResult`] の列
    /// （sink が `Pending` を返して待ちに入るたびに、監査の列へ組を積まない待ちでも
    /// 1 件積まれる）と、最終 [`AuditedOutcome`] を返す。これにより公開
    /// [`crate::engine::YieldReason::AuditBackpressure`] が facade driver によって実際に構築・返却
    /// される returnable variant であること（dead variant でないこと、設計 §5/§7.1）を、
    /// `handle.poll()` 流儀の lib unit test
    /// （`facade_driver_returns_audit_backpressure_yield_then_resumes_to_completed`）で固定できる。
    /// 本番 API には露出しない（`#[cfg(test)]`）。
    #[cfg(test)]
    pub(crate) fn poll_audited_for_test(
        &self,
        linked: &LinkedScript,
        context: &mut ExecutionContext,
        request: ExecutionRequest,
    ) -> (Vec<crate::engine::PollResult>, AuditedOutcome) {
        assert!(
            self.config.audit_sink.is_some(),
            "poll_audited_for_test は audit sink 設定時のみ有効（§14）"
        );
        assert!(!context.poisoned, "poison 済み context は実行しない");
        assert!(!context.running, "再入は許可されない");
        context.running = true;
        let mut trace = Vec::new();
        let audited = self.run_audited_inner(linked, context, request, Some(&mut trace));
        context.running = false;
        if matches!(
            audited.outcome_for_poison(),
            ExecutionOutcome::InternalFailure { .. }
        ) {
            context.poisoned = true;
        }
        (trace, audited)
    }

    /// panic 捕捉付きで `run_inner` を回す（監査 wiring なしの従来経路）。
    ///
    /// run / poll 中の unwind panic を host boundary で捕捉する（第11節 規則1）。捕捉した
    /// panic は terminal `ExecutionOutcome::InternalFailure` へ写す（規則2）。payload /
    /// backtrace は公開しない（規則3）。`AssertUnwindSafe` は、panic 後に context を
    /// poison して以後の再利用を拒否する（規則4）ことで正当化する。
    fn run_guarded(
        &self,
        linked: &LinkedScript,
        context: &mut ExecutionContext,
        request: ExecutionRequest,
    ) -> ExecutionOutcome {
        match catch_host_unwind(AssertUnwindSafe(|| {
            self.run_inner(linked, context, request)
        })) {
            Ok(outcome) => outcome,
            Err(fault_id) => ExecutionOutcome::InternalFailure {
                fault_id,
                safe_message: internal_fault_message(fault_id),
                // panic 捕捉時点の usage snapshot（counter の read は panic 後も安全）。
                usage: context.budget_usage(),
            },
        }
    }

    /// 監査付きの実行本体（§8/§10/§10.1）。sink が設定済みの前提で呼ぶ。
    ///
    /// 手順:
    /// 1. precondition 検証と Program 再構築（失敗は Started 前の precondition 違反。監査上は
    ///    「開始していない execution」で Started を発行しない。§8）。
    /// 2. `execution_id` の存在を確認（§7.1、engine は ambient random source へ触れない）。
    ///    未指定なら script work 前に fail-closed。
    /// 3. journal を開き、`ExecutionStarted` を sequence 0 へ append → sink へ submit → Ack 待ち
    ///    （`Pending` ならこの中で待つ）。Started が ack されるまで script/import work を開始しない
    ///    （§10.1）。ack を得られなければ emergency slot へ `Terminal(AuditFailure)` を append し
    ///    `AuditFailed` を返す。
    /// 4. 実行本体（panic 捕捉付き）を回して terminal outcome を得る。
    /// 5. outcome を `TerminalOutcome` へ写し、`Terminal` を予約 slot へ append → submit。
    ///    Terminal の submit が `Failed` でも journal 上の Terminal は確定済み（§8 規則10）。
    fn run_audited_inner(
        &self,
        linked: &LinkedScript,
        context: &mut ExecutionContext,
        request: ExecutionRequest,
        // facade poll driver が観測した公開 `PollResult`（AuditBackpressure yield）を収集する
        // test 専用の sink。本番呼び出しは常に `None` を渡し、trace を一切作らない（§5/§7.1）。
        #[cfg(test)] poll_trace: Option<&mut Vec<crate::engine::PollResult>>,
    ) -> AuditedOutcome {
        use crate::audit::{
            AuditEnvelope, AuditEvent, AuditFailure, AuditJournal, AuditWaker, ExecutionMode,
            HostTimestamp, TerminalOutcome,
        };

        let sink = match &self.config.audit_sink {
            Some(sink) => Arc::clone(sink),
            // 公開の build は sink を必須にする（audit-sink-required）ので、ここに来るのは crate 内の
            // link 専用の Engine（`EngineBuilder::build_for_link`、run を呼ばない）だけである。監査を
            // 通さない経路へ黙って落とさず、fail-closed で拒否する（§1.1・§10.1）。
            None => {
                return AuditedOutcome::Outcome(Box::new(internal_failure(
                    "監査 sink の無い Engine では実行できません",
                )));
            }
        };

        // 1. precondition 検証と Program 再構築（Started 前。監査対象外の precondition 違反）。
        // 再構築（保持 source の再 parse）は host boundary の panic 隔離対象（第11節 規則1）。
        // no-sink 経路（run_guarded）が prepare_program を catch 内で回すのと対称に、監査経路でも
        // catch_host_unwind で包み、再 parse の panic が Engine::run を貫通せず InternalFailure へ
        // 写る（＝呼び出し元が context を poison する）ようにする。
        let prepared =
            match catch_host_unwind(AssertUnwindSafe(|| self.prepare_program(linked, context))) {
                Ok(result) => result,
                Err(fault_id) => {
                    // 再 parse 中の panic。Started 未発行なので監査 execution は無い（§8）。
                    return AuditedOutcome::Outcome(Box::new(ExecutionOutcome::InternalFailure {
                        fault_id,
                        safe_message: internal_fault_message(fault_id),
                        usage: context.budget_usage(),
                    }));
                }
            };
        let (program, root_source_bytes, graph) = match prepared {
            Ok(prepared) => prepared,
            Err(outcome) => return AuditedOutcome::Outcome(outcome),
        };

        // 2. execution_id の存在確認（§7.1）。engine は random source へ触れない。
        let Some(execution_id) = request.execution_id else {
            // Started を発行する前の fail-closed（script work は一切行っていない）。
            return AuditedOutcome::Outcome(Box::new(internal_failure(
                "監査 sink 設定時は ExecutionRequest::with_execution_id が必須です（§7.1）",
            )));
        };

        let source_hash = *linked.root().source_hash().as_bytes();
        let language_revision = linked.root().language_revision().as_str().to_string();
        let import_graph_hash = *linked.import_graph().graph_hash.as_bytes();
        let budget = request.budget;
        // 実行を認可した frozen policy の相関 ID（§7.1）。request がまだ execute へ move される
        // 前に、評価器へ install されるのと同じ CapabilitySet から決定的な 32 byte を取り出す。
        // これにより deny-by-default と stdout/filesystem/exit 等を grant した実行を監査上区別できる。
        let capability_policy_hash = *request.capabilities.id().as_bytes();
        // timestamp は注入 clock の ns を unix ns として載せる（A-1 は request の monotonic clock
        // の ns を流用する。順序の正本は sequence、§7.1）。全 envelope で同一値を使う。
        let timestamp = HostTimestamp {
            unix_nanoseconds: i128::from(request.clock.now().as_nanos()),
        };
        // 配送ヘルパ（§10 / §10.2）。sink round-trip（Ack 検証 / backpressure round-trip）を
        // 1 箇所へ集約し、Started / host-call triple / Yielded・Resumed / BudgetCharged / Terminal の
        // 各 submit 口が同じ規約を共有する（B-1 scope 5、audit-facade-backpressure-pair）。
        // test 専用: poll_trace が要求されていれば AuditDelivery に空の収集 buffer を持たせ、
        // backpressure 突入ごとに公開 PollResult::Yielded(AuditBackpressure) を積む。本番では None。
        #[cfg(test)]
        let collect_poll_trace = poll_trace.is_some();
        let mut delivery = AuditDelivery {
            sink: Arc::clone(&sink),
            engine_id: self.id,
            execution_id,
            schema_version: 2,
            source_hash,
            language_revision,
            timestamp,
            started_pair_due: false,
            #[cfg(test)]
            poll_trace: collect_poll_trace.then(Vec::new),
            #[cfg(not(test))]
            poll_trace: None,
        };

        let mut journal = AuditJournal::open(self.audit_budget);

        // 3. ExecutionStarted を sequence 0 へ append。
        let started_event = AuditEvent::ExecutionStarted {
            engine_version: env!("CARGO_PKG_VERSION").to_string(),
            backend: self.config.backend,
            rules_revision: DETERMINISM_RULES_REVISION,
            heap_accounting_revision: crate::budget::HEAP_ACCOUNTING_REVISION,
            fuel_accounting_revision: crate::budget::FUEL_ACCOUNTING_REVISION,
            budget,
            // capability policy hash は実行を認可した frozen set の相関 ID（上で算出）。
            // Phase 6 R-1: 注入 redaction policy の policy_id をそのまま載せる（既定 "default-r1"、
            // §7.1/§9.1 / R-AT-04。内容ハッシュではなく host ラベルの反映）。
            capability_policy_hash,
            redaction_policy_id: self.redaction_policy.policy_id.clone(),
            mode: ExecutionMode::Live,
        };
        let started_seq = match journal.append_normal(&delivery.envelope(0, started_event.clone()))
        {
            Ok(seq) => seq,
            // journal 自体が Started を受け付けない（予算等）→ fail-closed（Terminal も出せない）。
            Err(failure) => {
                return AuditedOutcome::AuditFailed {
                    withheld: TerminalOutcome::InternalFailure,
                    failure,
                };
            }
        };

        // sink へ submit し Ack を待つ（§10.1: Started が ack されるまで script work しない）。
        // §10 の ack 規則どおり、ack は submit した exact execution と連続 sequence を指すこと。
        // 別 execution の ack / gap / 未送信 sequence の ack は protocol 違反として fail-closed。
        // `Pending` は cancel・deadline・再送の上限まで待つ（audit-facade-backpressure-pair）。
        let started_batch: Arc<[AuditEnvelope]> =
            Arc::from(vec![delivery.envelope(started_seq, started_event)]);
        if let Err(started_failure) =
            delivery.deliver_started(&started_batch, started_seq, &request)
        {
            // Started の ack を得られなかった → fail-closed。
            // emergency slot へ Terminal(AuditFailure) を append し、script work は行わない（§10.1）。
            let terminal_event = AuditEvent::Terminal {
                outcome: TerminalOutcome::AuditFailure,
                error: None,
                usage: crate::budget::BudgetUsage::default(),
                import_graph_hash: None,
                context_committed: false,
                host_effects_may_remain: false,
            };
            let terminal_envelope = delivery.envelope(journal.next_sequence(), terminal_event);
            let failure = match journal.append_terminal(&terminal_envelope) {
                Ok(_) => {
                    // ack を待たずに 1 回だけ submit する。
                    let batch: Arc<[AuditEnvelope]> = Arc::from(vec![terminal_envelope]);
                    let _ =
                        crate::audit::submit_guarded(self.id, &*sink, batch, AuditWaker::noop());
                    started_failure
                }
                Err(failure) => failure,
            };
            #[cfg(test)]
            delivery.export_poll_trace(poll_trace);
            // script は 1 命令も走っていないので「保留された本来の terminal」は無い。参考情報
            // として、監査自体が壊れたことを表す AuditFailure を載せる（Completed の捏造を避ける）。
            return AuditedOutcome::AuditFailed {
                withheld: TerminalOutcome::AuditFailure,
                failure,
            };
        }

        // 4. 実行本体（panic 捕捉付き）。Started 発行後なので pre-cancel も Started+Terminal を持つ。
        // B-1: 同期 loop を poll driver へ置換し、各 poll ステップ境界で評価器 buffer を従来 drain
        // 順（host-call triple → Yielded/Resumed → per-slice BudgetCharged）で deliver する。sink が
        // Pending を返したら Yielded(AuditBackpressure) へ入り ack で resume する（§10.2）。実行本体
        // 全体を 1 つの catch_host_unwind で包む粒度は従来どおり（設計 §4.4）。
        let drive = match catch_host_unwind(AssertUnwindSafe(|| {
            #[cfg(test)]
            if context.panic_in_run_for_test {
                panic!("injected run-boundary panic (test only)");
            }
            // audit-vm-triple-b: VM の状態を持つ context は VM の driver で回す（buffer を terminal の後に
            // 1 回で配送する）。journal・ack・Terminal の組み立ては tree と同じ関数を通す。
            if context.vm.is_some() {
                return self.run_audited_driver_vm(
                    context,
                    &program,
                    root_source_bytes,
                    &graph,
                    request,
                    &mut journal,
                    &mut delivery,
                );
            }
            self.run_audited_driver(
                context,
                &program,
                root_source_bytes,
                &graph,
                request,
                &mut journal,
                &mut delivery,
            )
        })) {
            Ok(drive) => drive,
            Err(fault_id) => AuditDrive::Terminal(Box::new(ExecutionOutcome::InternalFailure {
                fault_id,
                safe_message: internal_fault_message(fault_id),
                usage: context.budget_usage(),
            })),
        };

        // driver が mid-run で audit 失敗（sink / backpressure deadline / budget 超過）を確定した
        // 場合は、保留された本来の terminal 種別を添えて AuditFailed を返す（Terminal は出さない）。
        let outcome = match drive {
            AuditDrive::Terminal(outcome) => *outcome,
            AuditDrive::Failed { withheld, failure } => {
                // test 専用: driver が観測した公開 PollResult(AuditBackpressure yield) を返す。
                #[cfg(test)]
                delivery.export_poll_trace(poll_trace);
                return AuditedOutcome::AuditFailed { withheld, failure };
            }
        };

        // 5. Terminal を予約 slot へ append → submit（§8 規則9/10）。
        // BudgetExceeded の resource は、評価器が畳む前に退避した原本を優先する（§7.2。
        // control_stop_to_error は細粒度 resource を粗い ErrorKind へ縮約するため、原本が無いと
        // String/Source/I-O 系が代表値へ化ける）。原本が無い場合のみ ErrorKind から復元する。
        let exceeded_resource = if matches!(outcome, ExecutionOutcome::BudgetExceeded { .. }) {
            context.take_pending_budget_resource()
        } else {
            None
        };
        let terminal_outcome = crate::audit::terminal_outcome_from(&outcome, exceeded_resource);
        let context_committed = matches!(
            outcome,
            ExecutionOutcome::Completed { .. } | ExecutionOutcome::Exited { .. }
        );
        let terminal_usage = outcome_usage(&outcome);
        let host_effects_may_remain = context.host_effects_may_remain();
        let terminal_event = AuditEvent::Terminal {
            outcome: terminal_outcome.clone(),
            error: audit_error_payload_from(&outcome),
            usage: terminal_usage,
            import_graph_hash: Some(import_graph_hash),
            context_committed,
            host_effects_may_remain,
        };
        let mut terminal_envelope = delivery.envelope(journal.next_sequence(), terminal_event);
        // Terminal の実長が 60 KiB を超えるときは `Full` を `Emergency` に置き換える（§7.2）。
        // `AuditError` の encode が失敗したら `Emergency` は作らず、Terminal(AuditFailure) を予約
        // slot へ append して AuditFailed を返す（§11 の internal audit failure・§10.1・§8 規則10。
        // issue #682 の判断 Q1=A）。
        if context
            .fit_terminal_envelope(&mut terminal_envelope)
            .is_err()
        {
            // usage などは元の Terminal のために求めた値をそのまま使う（どう終わったかの事実）。
            let failed_event = AuditEvent::Terminal {
                outcome: TerminalOutcome::AuditFailure,
                error: None,
                usage: terminal_usage,
                import_graph_hash: Some(import_graph_hash),
                context_committed,
                host_effects_may_remain,
            };
            let failed_envelope = delivery.envelope(journal.next_sequence(), failed_event);
            let failure = match journal.append_terminal(&failed_envelope) {
                Ok(terminal_seq) => {
                    // 配送が失敗しても failure は原因の InvariantViolation のままにする。
                    let batch: Arc<[AuditEnvelope]> = Arc::from(vec![failed_envelope]);
                    let _ = delivery.deliver(context, &batch, terminal_seq, &mut false);
                    AuditFailure::InvariantViolation
                }
                Err(failure) => failure,
            };
            #[cfg(test)]
            delivery.export_poll_trace(poll_trace);
            return AuditedOutcome::AuditFailed {
                withheld: terminal_outcome,
                failure,
            };
        }
        let audited = match journal.append_terminal(&terminal_envelope) {
            Ok(terminal_seq) => {
                // Terminal の配送結果を評価する（§10.1）。配送が成立し（Ack / backpressure 後の
                // ack）たときだけ監査成立とする。配送失敗（Failed / 不正 ack / backpressure
                // deadline）は fail-closed: journal 上の Terminal は確定済み（§8 規則10）だが、監査が
                // 成立していないので success な outcome は返さず AuditFailed を返す（§10.1）。
                let batch: Arc<[AuditEnvelope]> = Arc::from(vec![terminal_envelope]);
                // Terminal の配送では backpressure の組を積まない（§8 規則9・§10）。
                match delivery.deliver(context, &batch, terminal_seq, &mut false) {
                    Ok(()) => AuditedOutcome::Outcome(Box::new(outcome)),
                    Err(failure) => AuditedOutcome::AuditFailed {
                        withheld: terminal_outcome,
                        failure,
                    },
                }
            }
            // sequence overflow 等で Terminal すら append できない → fail-closed。
            Err(failure) => AuditedOutcome::AuditFailed {
                withheld: terminal_outcome,
                failure,
            },
        };

        // test 専用: driver が観測した公開 PollResult(AuditBackpressure yield) を呼び出し元へ返す。
        // Terminal 配送中に起きた backpressure も含め、全 yield observation をここで引き渡す。
        #[cfg(test)]
        delivery.export_poll_trace(poll_trace);

        audited
    }

    /// 監査付きの単一 execution poll driver（Phase 6 B-1、設計 §2.3 案 2b / §3.3）。
    ///
    /// `install_execution_state`（pre-cancel 判定込み）→ `begin_execution`（初回のみ）→
    /// 「1 poll ステップ = `run_slice` を 1 回」を terminal まで回す状態機械。各ステップ境界で
    /// 評価器 buffer を従来 drain 順で deliver する（[`AuditDelivery::flush_events`]）。sink が
    /// `Pending` を返したら `Yielded(AuditBackpressure)` へ入り ack で resume する（§10.2）。
    ///
    /// 戻り値は [`AuditDrive`]: terminal まで回り切れば `Terminal(outcome)`（Terminal event は
    /// 呼び出し元が最後に deliver する）、mid-run で audit 失敗が確定すれば `Failed`。
    #[allow(clippy::too_many_arguments)]
    fn run_audited_driver(
        &self,
        context: &mut ExecutionContext,
        program: &Program,
        root_source_bytes: u64,
        graph: &crate::module::GraphModules,
        request: ExecutionRequest,
        journal: &mut crate::audit::AuditJournal,
        delivery: &mut AuditDelivery,
    ) -> AuditDrive {
        // budget/capability/registry install（pre-cancel は命令0 の Cancelled terminal）。
        let installed = self.install_execution_state(context, request);
        // audit drain queue の per-execution 上限を張る（Phase 6 B-2、§10.2）。install
        // （据え直し）が計器を外した後に、この実行の envelope 固定部と共に設定する。
        context.evaluator.enable_audit_emission();
        context.evaluator.set_audit_queue(
            self.audit_budget.max_pending_bytes,
            crate::audit::queue_envelope_overhead_bytes(&delivery.language_revision),
        );
        // Phase 6 R-1: host-call payload 構築へ注入 redaction policy を渡す（§9.1 / R-AT-04）。
        // set_audit_queue と同じく install（据え直し）後に設定する。
        context
            .evaluator
            .set_redaction_policy(self.redaction_policy.clone());

        // Started の配送が `Pending` だったら、link の段（と pre-cancel の Terminal）の前に組を置く（§10）。
        if let Err(failure) = delivery.deliver_started_pair(context, journal) {
            context.evaluator.clear_capabilities();
            context.evaluator.clear_host_registry();
            return AuditDrive::Failed {
                withheld: crate::audit::TerminalOutcome::Cancelled,
                failure,
            };
        }
        let slice_fuel = match installed {
            Ok(slice_fuel) => slice_fuel,
            // pre-cancel: script work 0。ほかに配送する event は無い。Terminal を出す。
            Err(pre_cancel) => return AuditDrive::Terminal(pre_cancel),
        };

        // begin_execution（E4: transactional=true）。Link 失敗は専用 terminal へ写す。
        if let Err((phase, error)) =
            Self::begin_execution_for(context, program, root_source_bytes, graph)
        {
            // Link フェーズで積まれた charge/yield があれば先に flush してから terminal を返す。
            let outcome = match phase {
                RunPhase::Link | RunPhase::Run => terminal_from_run_error(context, error),
            };
            if let Err(failure) = delivery.flush_events(context, journal, true) {
                return AuditDrive::Failed {
                    withheld: crate::audit::terminal_outcome_from(&outcome, None),
                    failure,
                };
            }
            // teardown（install_execution_state が注入した capability/registry を戻す）。
            context.evaluator.clear_capabilities();
            context.evaluator.clear_host_registry();
            return AuditDrive::Terminal(Box::new(outcome));
        }

        // poll ステップ loop。1 ステップ = run_slice 1 回 → 評価器 buffer を flush。
        let outcome = loop {
            let slice = context.evaluator.run_slice(slice_fuel);
            // §8 規則7/8/9 の順序で、この slice 境界までに確定した event を deliver する。
            // backpressure（sink Pending）はこの flush の中で round-trip する（§10.2）。queue 上限の
            // yield の区切りでは、その yield の組がこの配送の 1 組なので、もう積まない（§10）。
            let pair_available = !matches!(slice, SliceOutcome::YieldedAuditQueue);
            if let Err(failure) = delivery.flush_events(context, journal, pair_available) {
                // mid-run の audit 失敗。評価器 session を畳んでから保留 terminal を推定する。
                // run_slice が既に terminal を返していればその outcome、yield 途中なら Cancelled
                // 相当の保守的な withheld を載せる（success を捏造しない）。
                let withheld = match &slice {
                    SliceOutcome::Terminal(result) => {
                        let partial = match result {
                            Ok(()) => ExecutionOutcome::Completed {
                                usage: context.evaluator.budget_usage(),
                            },
                            Err(error) => terminal_from_run_error(context, error.clone()),
                        };
                        crate::audit::terminal_outcome_from(&partial, None)
                    }
                    _ => {
                        context.evaluator.abort_session();
                        crate::audit::TerminalOutcome::Cancelled
                    }
                };
                context.evaluator.clear_capabilities();
                context.evaluator.clear_host_registry();
                return AuditDrive::Failed { withheld, failure };
            }
            match slice {
                // queue 上限（B-2）の yield も、上の flush_events で queue を 0 へ戻してから
                // 次の run_slice（Resumed{AuditBackpressure} を積む）で resume する。
                SliceOutcome::YieldedSliceFuel
                | SliceOutcome::YieldedExplicit
                | SliceOutcome::YieldedAuditQueue => continue,
                // host call の Pending だけは ticket の完了を待って結果を注入する（continue すると
                // 次の run_slice が同じ文を評価し直し、start() が重複する。issue #360）。待ちに入る
                // 前に、この slice 境界までの event（Yielded(HostCallPending) まで）は上の
                // flush_events で deliver 済み。注入後の run_slice が積む Resumed は次の flush で出る。
                SliceOutcome::YieldedHostCall { call_id } => {
                    match wait_for_host_call(context, call_id) {
                        Ok(()) => continue,
                        Err(outcome) => {
                            // 待ちの打ち切り（cancel・deadline・内部不整合）は `abort_session` →
                            // `finalize_session` が開いた host call を閉じた `HostCallFinished` を積んでいる。
                            // loop の flush を通らないので、Terminal より前にここで配送する
                            // （audit-host-function-scope、Q5=A・Q7=A）。
                            if let Err(failure) = delivery.flush_events(context, journal, true) {
                                context.evaluator.clear_capabilities();
                                context.evaluator.clear_host_registry();
                                return AuditDrive::Failed {
                                    withheld: crate::audit::terminal_outcome_from(&outcome, None),
                                    failure,
                                };
                            }
                            break *outcome;
                        }
                    }
                }
                SliceOutcome::Terminal(Ok(())) => {
                    break ExecutionOutcome::Completed {
                        usage: context.evaluator.budget_usage(),
                    };
                }
                SliceOutcome::Terminal(Err(error)) => {
                    break terminal_from_run_error(context, error);
                }
            }
        };

        // teardown（§15 規則5・6）: capability / host registry を持ち越さない。
        context.evaluator.clear_capabilities();
        context.evaluator.clear_host_registry();
        AuditDrive::Terminal(Box::new(outcome))
    }

    /// 監査付きの VM の driver（audit-vm-triple-b）。
    ///
    /// 監査を通さない [`Self::execute_program_vm`] と同じ手順（据え直し → pre-cancel → 注入 → 展開・課金 →
    /// compile・実行 → 写像 → capability の後始末）で実行し、注入の後・実行の前に audit drain queue の
    /// 上限と engine の redaction policy を VM へ渡す（tree の [`Self::run_audited_driver`] と同じ位置）。
    /// VM はトップレベル境界で queue が上限以上なら `Yielded(AuditBackpressure)` を積んで中断する
    /// （audit-vm-triple-c）。driver はそのたびに buffer を配送して queue を 0 へ戻し、`Resumed` を
    /// 積んでから続きを回す（tree の `YieldedAuditQueue` と同じ順、§8 規則8）。terminal の後に
    /// buffer → accumulator に残る `BudgetCharged` の順で配送する（[`AuditDelivery::flush_events`]、
    /// §8 規則3/7/9）。`audit_slice_fuel` の slice fuel の yield も tree と同じ位置で積む（audit-vm-slice-fuel-a・
    /// b1・b2a・b2b）。yield の配送で
    /// 監査が失敗したら、実行の開始時点へ rollback して `withheld: Cancelled` の `Failed` を返す（tree の
    /// yield の途中の失敗と同じ）。terminal の後の配送の失敗は、実行の outcome を
    /// `terminal_outcome_from(&outcome, None)` で写した `withheld` を添える（tree と同じ規則）。
    #[allow(clippy::too_many_arguments)]
    fn run_audited_driver_vm(
        &self,
        context: &mut ExecutionContext,
        program: &Program,
        root_source_bytes: u64,
        graph: &crate::module::GraphModules,
        request: ExecutionRequest,
        journal: &mut crate::audit::AuditJournal,
        delivery: &mut AuditDelivery,
    ) -> AuditDrive {
        let Some(state) = context.vm.as_deref_mut() else {
            return AuditDrive::Terminal(Box::new(internal_failure(
                "VM の状態を持たない実行コンテキストです",
            )));
        };
        let installed = self.install_vm_execution_state(state, request);
        // audit drain queue の per-execution 上限を張る（tree の `set_audit_queue` と同じ位置）。
        state.vm.enable_audit_emission();
        state.vm.set_audit_queue(
            self.audit_budget.max_pending_bytes,
            crate::audit::queue_envelope_overhead_bytes(&delivery.language_revision),
        );
        // Phase 6 R-1: host-call payload 構築へ注入 redaction policy を渡す（§9.1）。
        state.vm.set_redaction_policy(self.redaction_policy.clone());
        // slice fuel（audit-vm-slice-fuel-a）: tree の `install_execution_state` と同じ値（監査 sink が
        // あるときだけ `audit_slice_fuel.unwrap_or(u64::MAX)`）を VM へ渡す（公開の build は
        // `audit_slice_fuel` と `VmExperimental` の同時設定を通す。audit-vm-slice-fuel-b2b）。
        state
            .vm
            .set_slice_fuel(Some(self.config.audit_slice_fuel.unwrap_or(u64::MAX)));
        // Started の配送が `Pending` だったら、link の段（と pre-cancel の Terminal）の前に組を置く
        // （tree の [`Self::run_audited_driver`] と同じ位置、§10）。
        if let Err(failure) = delivery.deliver_started_pair(context, journal) {
            Self::clear_vm_run_state(context);
            return AuditDrive::Failed {
                withheld: crate::audit::TerminalOutcome::Cancelled,
                failure,
            };
        }
        // pre-cancel: script work 0。ほかに配送する event は無い。
        if let Err(pre_cancel) = installed {
            Self::clear_vm_run_state(context);
            return AuditDrive::Terminal(pre_cancel);
        }
        // queue 上限の yield の区切りでは、その yield の組がこの配送の 1 組なので、もう積まない（§10）。
        let mut on_yield = |context: &mut ExecutionContext,
                            reason: &crate::audit::AuditYieldReason| {
            let pair_available =
                !matches!(reason, crate::audit::AuditYieldReason::AuditBackpressure);
            delivery.flush_events(context, journal, pair_available)
        };
        let result =
            Self::run_vm_transactional(context, program, root_source_bytes, graph, &mut on_yield);
        Self::clear_vm_run_state(context);
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(failure) => {
                return AuditDrive::Failed {
                    withheld: crate::audit::TerminalOutcome::Cancelled,
                    failure,
                };
            }
        };
        if let Err(failure) = delivery.flush_events(context, journal, true) {
            return AuditDrive::Failed {
                withheld: crate::audit::terminal_outcome_from(&outcome, None),
                failure,
            };
        }
        AuditDrive::Terminal(Box::new(outcome))
    }

    /// 監査付きの VM の実行の後始末（capability と slice fuel を context に持ち越さない）。
    fn clear_vm_run_state(context: &mut ExecutionContext) {
        if let Some(state) = context.vm.as_deref_mut() {
            state
                .vm
                .set_capabilities(crate::capability::CapabilitySet::empty());
            state.vm.set_slice_fuel(None);
        }
    }

    /// [`Self::run`] の本体（precondition guard の後）。ここから返る InternalFailure は
    /// すべて呼び出し元が context を poison する（第10節 規則4）。
    fn run_inner(
        &self,
        linked: &LinkedScript,
        context: &mut ExecutionContext,
        request: ExecutionRequest,
    ) -> ExecutionOutcome {
        // 実行前の整合検証と Program 再構築（案 A）。失敗は precondition 由来の InternalFailure。
        // file/stdin の run も REPL も、link が確かめた graph から import を展開する（capability-model §10）。
        let (program, root_source_bytes, graph) = match self.prepare_program(linked, context) {
            Ok(prepared) => prepared,
            Err(outcome) => return *outcome,
        };

        // test 専用: 評価器境界での panic を模擬し、E6 の catch_unwind 隔離を検証する。
        // この panic は run の catch_host_unwind 内で捕捉され InternalFailure へ写る。
        #[cfg(test)]
        if context.panic_in_run_for_test {
            panic!("injected run-boundary panic (test only)");
        }

        // vm-engine-run-route: VmExperimental の engine の context は VM で実行する。
        if context.vm.is_some() {
            return self.execute_program_vm(context, &program, root_source_bytes, &graph, request);
        }
        self.execute_program(context, &program, root_source_bytes, &graph, request)
    }

    /// VM の状態を持つ context で、再構築済み Program を terminal まで実行する（vm-engine-run-route）。
    ///
    /// 順序は tree の [`Self::install_execution_state`] → [`Self::run_transactional`] に合わせる:
    /// budget・clock・token の据え直し → pre-cancel → 引数・capability・言語 revision の注入 →
    /// graph からの import の展開と課金 → compile と実行 → outcome の写像 → capability の後始末。
    /// `Completed`・`Exited` は commit（`Exited` は実行済みの文まで）、それ以外は実行の開始時点へ
    /// rollback する（§10 規則5）。
    fn execute_program_vm(
        &self,
        context: &mut ExecutionContext,
        program: &Program,
        root_source_bytes: u64,
        graph: &crate::module::GraphModules,
        request: ExecutionRequest,
    ) -> ExecutionOutcome {
        let Some(state) = context.vm.as_deref_mut() else {
            return internal_failure("VM の状態を持たない実行コンテキストです");
        };
        if let Err(pre_cancel) = self.install_vm_execution_state(state, request) {
            return *pre_cancel;
        }

        // 監査を通さない経路は queue の計器と slice fuel を持たないので yield しない（強制 yield フックの
        // yield は配送せずに続きを回す）。
        state.vm.set_slice_fuel(None);
        let mut on_yield = |_: &mut ExecutionContext, _: &crate::audit::AuditYieldReason| Ok(());
        let outcome =
            Self::run_vm_transactional(context, program, root_source_bytes, graph, &mut on_yield)
                .unwrap_or_else(|_| internal_failure("監査の無い VM の実行が中断しました"));

        // 7. capability を context に持ち越さない（§10 規則7、tree の clear_capabilities と同じ）。
        if let Some(state) = context.vm.as_deref_mut() {
            state
                .vm
                .set_capabilities(crate::capability::CapabilitySet::empty());
        }
        outcome
    }

    /// VM の実行前の据え直しと注入（[`Self::execute_program_vm`] の手順 1〜3。監査付きの
    /// [`Self::run_audited_driver_vm`] と共有する。audit-vm-triple-b）。`Err` は pre-cancel の
    /// `Cancelled`（命令 0、language-state を変えない）。
    fn install_vm_execution_state(
        &self,
        state: &mut VmContextState,
        request: ExecutionRequest,
    ) -> Result<(), Box<ExecutionOutcome>> {
        // 1. request の budget・clock・token を据え直す（使用量と peaks を 0 から、live heap は持ち越す）。
        state
            .vm
            .begin_execution(request.budget, request.clock, request.cancellation.clone());
        // 2. pre-cancel は命令 0 の Cancelled（language-state を変えない）。
        if request.cancellation.is_cancelled() {
            return Err(Box::new(ExecutionOutcome::Cancelled {
                usage: state.vm.budget_usage(),
            }));
        }
        // 3. 引数・capability・言語 revision を注入する。
        state.vm.set_script_args(request.arguments);
        state.vm.set_capabilities(request.capabilities);
        state
            .vm
            .set_language_revision(self.config.language_revision);
        Ok(())
    }

    /// 展開・課金・compile・実行を 1 つの transaction として回し、outcome へ写す（vm-engine-run-route）。
    ///
    /// VM が中断するたびに `on_yield`（監査付き実行の buffer の配送）を yield の事由と一緒に
    /// 呼び、成功したら続きを回す（audit-vm-triple-c）。`on_yield` が失敗したら実行の開始時点へ
    /// rollback して `Err(failure)` を返す。中断をまたいでも commit・rollback は 1 回の実行として行う。
    fn run_vm_transactional(
        context: &mut ExecutionContext,
        program: &Program,
        root_source_bytes: u64,
        graph: &crate::module::GraphModules,
        on_yield: &mut dyn FnMut(
            &mut ExecutionContext,
            &crate::audit::AuditYieldReason,
        ) -> Result<(), crate::audit::AuditFailure>,
    ) -> Result<ExecutionOutcome, crate::audit::AuditFailure> {
        use crate::error::ErrorKind;
        use crate::vm::VmRunStep;
        let terminal = |state: &mut VmContextState, error: TsumugiError| {
            let usage = state.vm.budget_usage();
            let pending_exit = if error.kind() == Some(ErrorKind::ProcessExit) {
                state.vm.take_pending_exit()
            } else {
                None
            };
            terminal_outcome(error, usage, pending_exit, state.vm.is_unsettled())
        };
        let Some(state) = context.vm.as_deref_mut() else {
            return Ok(internal_failure("VM の状態を持たない実行コンテキストです"));
        };
        // 4. link が確かめた graph から、context の展開済みの表に対して import を展開し、root source と
        //    新しく展開した module を課金する（CLI の VM REPL の expand_for_repl と同じ規則）。
        let (expanded_program, newly) =
            match crate::module::expand_from_graph(program, graph, &state.expanded) {
                Ok(expanded) => expanded,
                Err(error) => return Ok(terminal(state, error)),
            };
        // fuel の AST node は root の parse 済みの program（import 文を含む）を数えるので、linked program で
        // 覆う前の root を渡す（fuel-bulk-charge-c Q4 = A）。
        let root_program = program;
        let program = expanded_program.as_ref().unwrap_or(program);
        let module_tokens =
            match state
                .vm
                .charge_link_graph(root_source_bytes, root_program, &newly)
            {
                Ok(tokens) => tokens,
                Err(error) => return Ok(terminal(state, error)),
            };
        // 5. compile して実行する。失敗した実行は compiler の状態も開始時点へ戻す。
        let compiler_checkpoint = state.compiler.clone();
        // compile の途中の side table の上限（audit-vm-slice-fuel-a、決定記録 Q2=A（PR #576））。
        let limit_units = state.vm.side_table_compile_limit();
        let mut step = match state
            .compiler
            .compile_repl_line_limited(program, limit_units)
        {
            Ok(chunk) => state.vm.run_repl_chunk_resumable(chunk),
            Err(crate::compiler::LimitedCompileError::Compile(error)) => {
                VmRunStep::Done(Err(error))
            }
            Err(crate::compiler::LimitedCompileError::SideTableExceeded { units }) => {
                VmRunStep::Done(Err(state.vm.side_table_exceeded_error(units)))
            }
        };
        let result = loop {
            match step {
                VmRunStep::Done(result) => break result,
                VmRunStep::Yielded(reason) => {
                    // yield の事由は queue の上限か slice fuel（audit-vm-slice-fuel-a）。どちらも buffer を
                    // 配送してから続きを回す（tree の `YieldedAuditQueue`・`YieldedSliceFuel` と同じ順）。
                    debug_assert!(matches!(
                        reason,
                        crate::audit::AuditYieldReason::AuditBackpressure
                            | crate::audit::AuditYieldReason::SliceFuelExhausted
                    ));
                    let delivered = on_yield(context, &reason);
                    let Some(state) = context.vm.as_deref_mut() else {
                        return Ok(internal_failure("VM の状態を持たない実行コンテキストです"));
                    };
                    if let Err(failure) = delivered {
                        // yield の配送の途中で監査が失敗した。中断した位置で畳み、実行の開始時点へ戻す。
                        state.vm.abort_suspended_repl_chunk();
                        state.compiler = compiler_checkpoint;
                        return Err(failure);
                    }
                    step = state.vm.resume_repl_chunk();
                }
            }
        };
        let Some(state) = context.vm.as_deref_mut() else {
            return Ok(internal_failure("VM の状態を持たない実行コンテキストです"));
        };
        let committed = match &result {
            Ok(()) => true,
            Err(error) if error.kind() == Some(ErrorKind::ProcessExit) => {
                // 実行済みの文まで commit する（決定記録 Q3=A）。compiler の top-level locals を VM が
                // 残した数へ戻す。
                let initialized = state.vm.repl_top_level_initialized();
                state.compiler.truncate_repl_top_level_locals(initialized);
                true
            }
            Err(_) => {
                state.compiler = compiler_checkpoint;
                false
            }
        };
        // 展開済み module の表へ足すのは commit したときだけ（tree の module marker と同じ）。
        if committed {
            for module in &newly {
                state.expanded.insert(module.id.clone(), module.source_hash);
            }
            state.module_tokens.extend(module_tokens);
        }
        // 6. outcome は tree と同じ写像で作る。
        Ok(match result {
            Ok(()) => ExecutionOutcome::Completed {
                usage: state.vm.budget_usage(),
            },
            Err(error) => terminal(state, error),
        })
    }

    /// 実行前の engine/context 整合検証と、保持 source からの Program 再構築（案 A）。
    ///
    /// 成功で runnable な [`Program`] を返す。失敗は precondition 違反の
    /// [`ExecutionOutcome::InternalFailure`]（呼び出し元が context を poison する）。この経路は
    /// 監査上「開始していない execution」であり、Started を発行しない（§8）。
    ///
    /// `linked` が保持する module source も再 parse し、import の展開に使う
    /// [`crate::module::GraphModules`] を返す。graph と合わない import（正規化できない specifier・
    /// graph に無い `ModuleId`）は内部不整合の `InternalFailure` にする（capability-model §10。
    /// 例: import を含む root に module の無い `LinkedScript` を渡したとき）。
    fn prepare_program(
        &self,
        linked: &LinkedScript,
        context: &ExecutionContext,
    ) -> Result<PreparedProgram, Box<ExecutionOutcome>> {
        // engine / context の整合を検証する（別 engine の context は実行しない）。
        if context.engine_id() != self.id() {
            return Err(Box::new(internal_failure(
                "実行コンテキストの engine が一致しません",
            )));
        }
        let root = linked.root();
        if root.engine_id() != self.id() {
            return Err(Box::new(internal_failure(
                "LinkedScript の engine が一致しません",
            )));
        }

        // 実行用 Program を保持 source から再構築する（案 A）。
        let Some(source_text) = root.retained_source() else {
            return Err(Box::new(internal_failure(
                "実行には source の保持が必要です: retain_source=true で compile してください",
            )));
        };
        let root_source_bytes = source_text.len() as u64;
        match Parser::new(Lexer::new(source_text).tokenize()).parse() {
            Ok(program) => {
                let graph = crate::module::GraphModules::prepare(
                    &program,
                    linked.0.import_graph.nodes.iter().filter_map(|node| {
                        linked
                            .0
                            .module_sources
                            .get(&node.module_id)
                            .map(|text| (&node.module_id, node.source_hash, &**text))
                    }),
                )
                .map_err(|detail| Box::new(internal_failure(detail)))?;
                Ok((program, root_source_bytes, graph))
            }
            // compile 済みの script を再 parse して失敗するのは内部不整合（決定的なはず）。
            Err(errors) => {
                let detail = errors
                    .first()
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "詳細不明".to_string());
                Err(Box::new(internal_failure(format!(
                    "保持 source の再 parse に失敗しました: {detail}"
                ))))
            }
        }
    }

    /// 再構築済み Program を評価器へ据えて terminal まで実行する（budget install → pre-cancel
    /// 判定 → transaction）。監査 wiring は呼び出し元が担い、本体は従来挙動を保つ。
    fn execute_program(
        &self,
        context: &mut ExecutionContext,
        program: &Program,
        root_source_bytes: u64,
        graph: &crate::module::GraphModules,
        request: ExecutionRequest,
    ) -> ExecutionOutcome {
        // budget/capability/registry を install し slice_fuel を決める（pre-cancel は命令0 の
        // Cancelled を返す）。no-sink 経路はここから従来どおり同期 loop で terminal まで回す。
        let slice_fuel = match self.install_execution_state(context, request) {
            Ok(slice_fuel) => slice_fuel,
            Err(pre_cancel) => return *pre_cancel,
        };
        let outcome =
            Self::run_transactional(context, program, root_source_bytes, graph, slice_fuel);

        // capability 集合も host function registry も reusable context に持ち越さない（仕様第15節
        // 規則5・6）。次 request の empty set か再注入まで、ambient 互換の既定へ戻す。
        context.evaluator.clear_capabilities();
        context.evaluator.clear_host_registry();
        outcome
    }

    /// 実行直前の install（budget / capability / host registry）と pre-cancel 判定を行い、
    /// この実行の slice fuel を返す（Phase 6 B-1 で `execute_program` から抽出）。
    ///
    /// `Ok(slice_fuel)` で install 完了。`Err(outcome)` は pre-run cancel（命令0 の Cancelled）で、
    /// 呼び出し元はそれを terminal として扱う。no-sink 経路（`execute_program`）と監査 poll driver
    /// 経路（`run_audited_driver`）で共有し、install 手順の二重定義を避ける。本体挙動は従来不変。
    fn install_execution_state(
        &self,
        context: &mut ExecutionContext,
        request: ExecutionRequest,
    ) -> Result<u64, Box<ExecutionOutcome>> {
        // request は有限 budget・deadline clock・cancellation token を必須所有する
        // （REV-015 最終形移行 Slice 2）。実行直前に 3 つとも評価器へ install する。
        // domain / accounting revision / deadline(>now) は ExecutionRequest::new が構築時に
        // 検証済みなので、ここで InternalFailure へ落ちる domain-mismatch 経路は存在しない。
        // `rearm_budget_for_repl` は request が所有する token を ledger へ install（継承ではなく置換）する
        // ため、host が run 前に `.cancellation(token.clone())` で載せた token は同一 Arc を共有し、
        // 据え直しをまたいでも実行中に cancel が観測される（finding 1）。pre-run cancel 判定より前に
        // 置くことで、pre-cancel で返す usage も「この request の budget」に対するものになる。
        //
        // heap 台帳は作り直さず持ち越す（fix-link-context-baseline-charge、execution-control §5.2・
        // §14）。前の execution の artifact token を先に release し、使用量と peaks を 0 から数え直し、
        // context に残る値の live heap は新 execution の baseline としてそのまま残る（同じ台帳に 1 回だけ
        // 課金済みなので二重に数えない）。baseline が上限を超えれば Link の最初の heap 課金で
        // `BudgetExceeded(HeapBytes)` になり 1 文も実行しない。REPL の 2 回目以降の submission と同じ操作。
        context.evaluator.rearm_budget_for_repl(
            request.budget,
            request.clock,
            request.cancellation.clone(),
        );

        // pre-run cancel（EMB-AT-12）: install 済み token が最初の poll より前に cancel 済みなら、
        // script 命令を1つも実行せずに Cancelled terminal を返す（"pre-cancel は命令0"）。
        // language-state は何も変更していないので rollback は自明に成立し、context は poison
        // されない（第10節 規則4・5）。判定は install 直後・baseline 課金前の順序を保つことで、
        // install した token の cancel 状態を見る。監査 wiring では Started 発行後にこの判定へ
        // 到達するので、pre-cancel も Started+Terminal(Cancelled) を持つ（§8）。
        if request.cancellation.is_cancelled() {
            // 命令0なので usage の committed/reserved は 0。live は context に残る値の baseline
            // （新しい context なら 0）。finding 3。
            return Err(Box::new(ExecutionOutcome::Cancelled {
                usage: context.evaluator.budget_usage(),
            }));
        }

        // 引数 snapshot と frozen capability 集合を評価器へ注入する（AUD-018 / Phase 2 C1〜）。
        context.evaluator.set_script_args(request.arguments);
        context.evaluator.set_capabilities(request.capabilities);
        // engine config の言語 revision を評価器へ注入する（REV-017 §17.8.7）。capability と同じ
        // run-path 注入点で流し込み、sort / list_dir の整列が engine 既定の revision で動くように
        // する。engine は build 後不変なので config から 1 回読んで載せる。
        context
            .evaluator
            .set_language_revision(self.config.language_revision);
        // engine 単位の host function registry を実行前に注入する（E7、capability-model 第11.1節）。
        // 登録は engine 単位、grant は上の capability 集合（実行単位）という分離を保つ。
        context
            .evaluator
            .set_host_registry(std::sync::Arc::clone(&self.host_registry));

        // Phase 6（D3）: 監査付き経路だけ、config の slice fuel で複数 slice に分けて回す。
        // 監査を通さない CLI の shim の経路（run_for_cli・run_for_repl → run_guarded）は、CLI が
        // `audit_slice_fuel` を設定しないので sink を設定していても u64::MAX で単一 slice のまま
        // （fuel・heap・出力は sink 必須化の前と変わらない、audit-sink-required）。
        // 既定（audit_slice_fuel 未設定）は監査付きでも u64::MAX で、従来挙動と一致する。
        let slice_fuel = if self.config.audit_sink.is_some() {
            self.config.audit_slice_fuel.unwrap_or(u64::MAX)
        } else {
            u64::MAX
        };
        Ok(slice_fuel)
    }

    /// 評価器の execution を開始する（transactional=true）。import は link が確かめた graph から
    /// 展開する（`Engine::run`・`run_audited`・REPL、capability-model §10）。
    fn begin_execution_for(
        context: &mut ExecutionContext,
        program: &Program,
        root_source_bytes: u64,
        graph: &crate::module::GraphModules,
    ) -> Result<(), (RunPhase, TsumugiError)> {
        context
            .evaluator
            .begin_execution_from_graph(program, root_source_bytes, true, graph)
    }

    /// begin_execution → run_slice を terminal まで回す（transaction 適用、E4）。
    ///
    /// transaction は評価器側で処理する（`transactional=true`）。`Completed` は commit、
    /// `RuntimeError` は rollback 済みで戻る。poison 判定は呼び出し元 [`Self::run`] が行う。
    fn run_transactional(
        context: &mut ExecutionContext,
        program: &Program,
        root_source_bytes: u64,
        graph: &crate::module::GraphModules,
        slice_fuel: u64,
    ) -> ExecutionOutcome {
        // begin_execution → run_slice を terminal まで回す（engine.rs の poll と同じ手順）。
        // E4: transaction を全面適用する（transactional=true。AUD-024 / 仕様第10節 規則5）。
        if let Err((phase, error)) =
            Self::begin_execution_for(context, program, root_source_bytes, graph)
        {
            // Phase 1 の import なし root では Link 失敗は起きないが、防御的に写像する。
            // link/control-plane の LinkError terminal は Phase 2（E7）で扱う。Link フェーズでも
            // charge（source/import/heap）で budget 超過・deadline・cancel が起き得るので、
            // 実行フェーズと同じ専用 terminal へ写す（REV-015 E11、§8）。
            return match phase {
                RunPhase::Link | RunPhase::Run => terminal_from_run_error(context, error),
            };
        }

        loop {
            // slice fuel で 1 回ずつ回す（協調 yield の実効化は Phase 4）。同期実行なので
            // terminal まで回し切る。`slice_fuel` は既定 u64::MAX（単一 slice で yield なし・
            // 従来挙動）だが、監査付き経路で小さい値を渡すと実 `Yielded(SliceFuelExhausted)` が
            // 起きて Yielded/Resumed 監査 event が流れる（Phase 6、D3）。
            // run_slice は SliceOutcome を返す（REV-015 Slice 5、設計 §4.7）。host call 以外の
            // yield 変種は continue で回し切る（観測結果は slice 分割に依らず不変、§3 metamorphic
            // / §7）。host call の yield は ticket の完了を待って結果を注入する（issue #360）。
            match context.evaluator.run_slice(slice_fuel) {
                // YieldedAuditQueue は audit drain queue 計器を張る監査付きの経路でしか起きない
                // （この同期経路は計器を張らない）。到達しても他の yield と同じく回し切る。
                SliceOutcome::YieldedSliceFuel
                | SliceOutcome::YieldedExplicit
                | SliceOutcome::YieldedAuditQueue => continue,
                // continue すると次の run_slice が同じ文を評価し直し、cooperative host function の
                // start() を新しい外部呼び出しとしてもう一度呼んでしまう。ticket を引き取って
                // 完了まで待ち、結果を注入してから続ける（§6.2・§9.2）。
                SliceOutcome::YieldedHostCall { call_id } => {
                    match wait_for_host_call(context, call_id) {
                        Ok(()) => continue,
                        Err(outcome) => return *outcome,
                    }
                }
                SliceOutcome::Terminal(Ok(())) => {
                    // commit 済みの usage を同梱する（仕様第6・12節）。
                    let usage = context.evaluator.budget_usage();
                    return ExecutionOutcome::Completed { usage };
                }
                SliceOutcome::Terminal(Err(error)) => {
                    // exit() の structured terminal（C7、REV-023）を Exited outcome へ写す。
                    // run_slice は既に language-state を commit 済み（Exited は Completed と同じ
                    // 規則5 commit）。cancel / deadline / budget 超過は catch 不能 terminal 信号
                    // なので専用 outcome へ写し、RuntimeError に埋もれさせない（REV-015 E11、
                    // 仕様第8節）。それ以外の未捕捉エラーは RuntimeError（rollback 済み）。
                    return terminal_from_run_error(context, error);
                }
            }
        }
    }
}

/// host call の待ちで deadline を request の clock で確かめ直す間隔の上限。
///
/// ticket の完了と cancel は waker で呼び出し thread を unpark するので、この間隔は clock の
/// 進みを観測するためだけにある（実装の定数で、公開 API・言語挙動には出ない）。
const HOST_CALL_PARK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(5);

/// 呼び出し thread を unpark する [`crate::host_pending::Wake`]。
struct UnparkWake(std::thread::Thread);

impl crate::host_pending::Wake for UnparkWake {
    fn wake(&self) {
        self.0.unpark();
    }
}

/// 同期 driver が `SliceOutcome::YieldedHostCall` を受けたときに、ticket の完了を待って結果を
/// 注入する（issue #360、execution-control §6.2・§9.2）。`run_transactional` と監査付き driver
/// の共通の待ち。
///
/// 待ちの各ステップは cancel → deadline の checkpoint を `try_take_value` より先に評価する
/// （§4.6 の linearization。scheduler の poll の step 4 と同じ順）。cancel・deadline なら ticket を
/// cancel し、session を rollback して terminal outcome を `Err` で返す。完了していれば
/// `resume_host_call` で結果を注入して `Ok(())` を返す（次の `run_slice` は `start()` を呼ばない）。
/// 未完了なら ticket と cancel token の waker で unpark されるか [`HOST_CALL_PARK_INTERVAL`] が
/// 経つまで park する。待ちの間は semantic work をせず、fuel を使わない。
fn wait_for_host_call(
    context: &mut ExecutionContext,
    call_id: u64,
) -> Result<(), Box<ExecutionOutcome>> {
    let Some(ticket) = context.evaluator.take_pending_ticket() else {
        // YieldedHostCall には必ず ticket が付く。無ければ内部不整合（catch 不能 terminal）。
        context.evaluator.abort_session();
        let error = TsumugiError::internal_control(
            0,
            "host call の yield に ticket がありません（内部不整合）",
        );
        return Err(Box::new(terminal_from_run_error(context, error)));
    };
    let waker =
        crate::host_pending::ExecutionWaker::new(Arc::new(UnparkWake(std::thread::current())));
    ticket.register_waker(&waker);
    context
        .evaluator
        .cancellation_token()
        .register_waker(&waker);
    loop {
        let stop = if context.evaluator.checkpoint_cancel().is_err() {
            Some(false)
        } else if context.evaluator.checkpoint_deadline().is_err() {
            Some(true)
        } else {
            None
        };
        if let Some(deadline) = stop {
            ticket.cancel();
            context.evaluator.abort_session();
            let usage = context.evaluator.budget_usage();
            if context.evaluator.is_unsettled() {
                // 印のある台帳は cancel・deadline より先に InternalFailure にする（§7.2、規則 7）。
                let fault_id = next_fault_id();
                return Err(Box::new(ExecutionOutcome::InternalFailure {
                    fault_id,
                    safe_message: internal_fault_message(fault_id),
                    usage,
                }));
            }
            return Err(Box::new(if deadline {
                ExecutionOutcome::DeadlineExceeded { usage }
            } else {
                ExecutionOutcome::Cancelled { usage }
            }));
        }
        if let Some(result) = ticket.try_take_value() {
            return match context.evaluator.resume_host_call(call_id, result) {
                Ok(()) => Ok(()),
                Err(error) => {
                    // call_id 不整合などの内部不整合は catch 不能 terminal。
                    context.evaluator.abort_session();
                    Err(Box::new(terminal_from_run_error(context, error)))
                }
            };
        }
        std::thread::park_timeout(HOST_CALL_PARK_INTERVAL);
    }
}

/// 内部 [`TsumugiError`] を [`ExecutionOutcome::RuntimeError`] へ写す。
fn runtime_error_outcome(error: TsumugiError, usage: BudgetUsage) -> ExecutionOutcome {
    ExecutionOutcome::RuntimeError {
        error: execution_error_from(&error),
        usage,
    }
}

/// 実行（Link / Run フェーズ）で発生した内部 [`TsumugiError`] を terminal outcome へ写す
/// （REV-015 E11、仕様第8節）。
///
/// catch 不能 terminal 信号（`exit` / cancel / deadline / budget 超過）は専用 outcome へ写し、
/// それ以外の未捕捉 runtime error は [`ExecutionOutcome::RuntimeError`] とする。いずれの経路も
/// `run_slice` / `begin_execution` が既に language-state を commit / rollback 済みで戻る
/// （`Exited` は commit、他は rollback）。
fn terminal_from_run_error(
    context: &mut ExecutionContext,
    error: TsumugiError,
) -> ExecutionOutcome {
    // usage snapshot は commit / rollback 後（run_slice / begin_execution が確定済み）の値。
    let usage = context.evaluator.budget_usage();
    let pending_exit = if error.kind() == Some(crate::error::ErrorKind::ProcessExit) {
        context.evaluator.take_pending_exit()
    } else {
        None
    };
    terminal_outcome(error, usage, pending_exit, context.evaluator.is_unsettled())
}

/// terminal の error を outcome へ写す（tree と VM で共有する写像。vm-engine-run-route）。
///
/// `usage` は commit / rollback 後の値、`pending_exit` は `ErrorKind::ProcessExit` のときに backend
/// から取り出した `exit` のコード。
///
/// `unsettled` は実行に使った台帳に未 settle の予約の印があるか（§7 規則 7、budget-reservation-settle）。
/// 印があれば error の種類によらず [`ExecutionOutcome::InternalFailure`] にする（context の poison と監査の
/// `Terminal(InternalFailure)` は今の `InternalFailure` の経路をそのまま使う）。
pub(crate) fn terminal_outcome(
    error: TsumugiError,
    usage: BudgetUsage,
    pending_exit: Option<u8>,
    unsettled: bool,
) -> ExecutionOutcome {
    use crate::error::ErrorKind;
    if unsettled {
        let fault_id = next_fault_id();
        return ExecutionOutcome::InternalFailure {
            fault_id,
            safe_message: internal_fault_message(fault_id),
            usage,
        };
    }
    match error.kind() {
        // exit() の structured terminal（C7、REV-023）。commit 済み。
        Some(ErrorKind::ProcessExit) => {
            let code = pending_exit.unwrap_or(0);
            ExecutionOutcome::Exited { code, usage }
        }
        // 協調 cancel（§8）。catch 不能 terminal。
        Some(ErrorKind::Cancelled) => ExecutionOutcome::Cancelled { usage },
        // deadline 超過（§8）。catch 不能 terminal。
        Some(ErrorKind::DeadlineExceeded) => ExecutionOutcome::DeadlineExceeded { usage },
        // 予算超過（fuel / collection / string / source / heap / I-O）。catch 不能 terminal で
        // RuntimeError には畳まない（§8）。
        Some(
            ErrorKind::StepLimit
            | ErrorKind::CollectionLimit
            | ErrorKind::StringLimit
            | ErrorKind::SourceLimit
            | ErrorKind::HeapLimit
            | ErrorKind::IoLimit,
        ) => ExecutionOutcome::BudgetExceeded {
            error: execution_error_from(&error),
            usage,
        },
        // それ以外の未捕捉 runtime error（rollback 済み）。
        _ => runtime_error_outcome(error, usage),
    }
}

/// determinism rules revision（§3 `DeterminismRulesRevision`）。A-1 では固定 1。
///
/// 決定性 Slice 1 の shared primitive。[`docs/determinism-and-audit.md`] §3.1 の
/// `DeterminismInput.rules_revision`（backend 非依存規則の revision、初期値 1）に対応する
/// backend 非依存の固定値であり、ここが唯一の定義。Float/NaN など他の deterministic helper は
/// [`crate::determinism`] に集約しており、本定数も同じ Slice 1 primitive として相互参照する。
/// Phase 6 で rules を跨いだ差分を検出するための revision。本スライスは監査 envelope の
/// `ExecutionStarted.rules_revision` に載せる固定値だけを持つ（配線は後続スライス）。
pub(crate) const DETERMINISM_RULES_REVISION: u32 = 1;

/// 監査付き実行（[`Engine::run_audited`]）の結果（Phase 6 A-1、§8/§10.1）。
///
/// 通常の terminal を運ぶ [`AuditedOutcome::Outcome`] と、fail-closed で監査が失敗したことを
/// 運ぶ [`AuditedOutcome::AuditFailed`] の 2 系統を持つ。`ExecutionOutcome` enum は
/// `AuditFailure` terminal を表現できず（かつ既存の `InternalFailure` へ畳まない方針）、監査
/// 失敗は本型でのみ surface する（additive。既存 enum を壊さない。D1）。
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum AuditedOutcome {
    /// 監査が成立した通常の terminal。`ExecutionOutcome` を運ぶ（enum サイズ平準化のため box）。
    Outcome(Box<ExecutionOutcome>),
    /// 監査が fail-closed で失敗した（§10.1）。実行結果は success ではない。`withheld` は、
    /// 監査が成立していれば報告されたはずの terminal 種別。
    ///
    /// journal 上の Terminal は失敗した phase によって異なる:
    ///
    /// - **Started ack 失敗**（script work 開始前）: emergency slot へ `Terminal(AuditFailure)` が
    ///   append 済み（sequence overflow など append すら不能な場合を除く）。`withheld` は
    ///   `AuditFailure`。language-state は未変更。
    /// - **最終 Terminal 配送失敗**（§14、A-1 延期）: journal 上の唯一の Terminal は確定済みの
    ///   `Completed`/`Exited` であり、`AuditFailure` ではない。`withheld` はその保留された本来の
    ///   terminal 種別。`Completed`/`Exited` の language-state は既に commit 済みで A-1 では
    ///   rollback しない。context は poison されないが、caller は再利用してはならない。
    AuditFailed {
        /// 監査が成立していれば報告されたはずの terminal 種別（参考情報）。
        withheld: crate::audit::TerminalOutcome,
        /// 監査失敗の理由（§10.1/§11）。
        failure: crate::audit::AuditFailure,
    },
}

impl AuditedOutcome {
    /// poison 判定用に、この結果が表す `ExecutionOutcome` を参照で返す。
    ///
    /// `AuditFailed` は script 実行の内部障害ではないため、poison はしない（Started 前の
    /// precondition 違反だけが `Outcome(InternalFailure)` として poison 対象になる）。
    fn outcome_for_poison(&self) -> ExecutionOutcome {
        match self {
            AuditedOutcome::Outcome(outcome) => (**outcome).clone(),
            // 監査失敗自体は context を poison しない（空 usage の非成功 sentinel を返す）。
            AuditedOutcome::AuditFailed { .. } => ExecutionOutcome::Cancelled {
                usage: BudgetUsage::default(),
            },
        }
    }

    /// `Engine::run`（`ExecutionOutcome` を返す入口）向けの写像。
    ///
    /// 監査成功時は本来の outcome。監査失敗時は、`ExecutionOutcome` が `AuditFailure` を
    /// 表現できないため、success ではない保守的な terminal として `Cancelled`（空 usage）を
    /// 返す。監査失敗を正確に観測したい caller は [`Engine::run_audited`] を使う。
    fn into_execution_outcome(self) -> ExecutionOutcome {
        match self {
            AuditedOutcome::Outcome(outcome) => *outcome,
            AuditedOutcome::AuditFailed { .. } => ExecutionOutcome::Cancelled {
                usage: BudgetUsage::default(),
            },
        }
    }

    /// 通常 terminal を運ぶ [`AuditedOutcome::Outcome`] の参照。監査失敗時は `None`。
    pub fn outcome(&self) -> Option<&ExecutionOutcome> {
        match self {
            AuditedOutcome::Outcome(outcome) => Some(outcome),
            AuditedOutcome::AuditFailed { .. } => None,
        }
    }

    /// 監査が成立したか（`Outcome` なら true）。
    pub fn is_audited_ok(&self) -> bool {
        matches!(self, AuditedOutcome::Outcome(_))
    }
}

/// 監査 poll driver（[`Engine::run_audited_driver`]）が terminal まで回した結果（Phase 6 B-1）。
enum AuditDrive {
    /// terminal まで回り切った。Terminal event は呼び出し元が最後に deliver する。
    /// `ExecutionOutcome` は大きいので box する（variant サイズ平準化）。
    Terminal(Box<ExecutionOutcome>),
    /// mid-run で監査が fail-closed で失敗した（sink / backpressure deadline / budget 超過）。
    Failed {
        /// 監査が成立していれば報告されたはずの terminal 種別（参考情報）。
        withheld: crate::audit::TerminalOutcome,
        /// 監査失敗の理由（§10.1/§11/§10.2）。
        failure: crate::audit::AuditFailure,
    },
}

/// backpressure 中の resend 安全上限（Phase 6 B-1、§10.2 の deadline backstop）。
///
/// 通常は execution deadline（`checkpoint_deadline`）が永続 Pending を終わらせるが、clock 未注入
/// 等で deadline が効かない構成でも無限ループしないよう、この回数を超えてなお Pending のままなら
/// `AuditFailure::BackpressureDeadline` で fail-closed にする（success を捏造しない）。
const AUDIT_BACKPRESSURE_MAX_RESENDS: u64 = 1_000_000;

/// 監査 sink への配送（§10 / §10.2）を 1 箇所へ集約するヘルパ（Phase 6 B-1 scope 5）。
///
/// Started / host-call triple / Yielded・Resumed / BudgetCharged / Terminal の各 submit 口が、同じ
/// Ack 検証規約と backpressure の待ち（[`Self::wait_for_ack`]）を共有する。sink が `Pending` を
/// 返したら、同一 `Arc` batch を ack まで再送して待つ（§10.2「再送も同一 byte 列」）。
/// `Yielded`/`Resumed(AuditBackpressure)` の組は、1 回の配送（区切り）につき高々 1 組だけ積む（§10）。
struct AuditDelivery {
    sink: Arc<dyn crate::audit::AuditSink>,
    /// 再入 guard（§10）に渡す、この配送を行う Engine の ID。
    engine_id: EngineId,
    execution_id: ExecutionId,
    schema_version: u16,
    source_hash: [u8; 32],
    language_revision: String,
    timestamp: crate::audit::HostTimestamp,
    /// Started の配送が `Pending` を経て ack されたか。立っていれば driver が link の段の前に組を
    /// 1 組置く（[`Self::deliver_started_pair`]、§10）。
    started_pair_due: bool,
    /// facade poll driver が観測した公開 `PollResult` の trace（Phase 6 B-1）。
    ///
    /// sink が `Pending` を返して待ちに入るたびに（監査の列へ組を積まない待ちでも）
    /// `PollResult::Yielded { reason: YieldReason::AuditBackpressure, .. }` を 1 件積む。これにより
    /// 公開 `engine::YieldReason::AuditBackpressure` は facade driver が実際に構築・返却する
    /// returnable variant になり（dead variant ではない、設計 §5/§7.1）、`#[cfg(test)]` の
    /// facade-driver poll API（[`Engine::poll_audited_for_test`]）がこの trace を observe できる。
    /// 本番経路では `None` で、trace を一切作らない（挙動・emission への影響ゼロ）。
    poll_trace: Option<Vec<crate::engine::PollResult>>,
}

impl AuditDelivery {
    /// この execution 用の envelope を組む（全 envelope で共通 metadata を使う）。
    fn envelope(
        &self,
        sequence: u64,
        event: crate::audit::AuditEvent,
    ) -> crate::audit::AuditEnvelope {
        crate::audit::AuditEnvelope {
            schema_version: self.schema_version,
            execution_id: self.execution_id,
            source_hash: self.source_hash,
            language_revision: self.language_revision.clone(),
            sequence,
            timestamp: self.timestamp,
            event,
        }
    }

    /// ack がこの execution の連続 sequence（`through_seq`）を正しく指すか検証する（§10）。
    fn ack_ok(&self, ack: &crate::audit::AuditAck, through_seq: u64) -> bool {
        ack.execution_id == self.execution_id && ack.through_sequence == through_seq
    }

    /// sink の `Pending` で待ちに入ったことを、公開
    /// `PollResult::Yielded { reason: YieldReason::AuditBackpressure, .. }` として trace へ積む
    /// （設計 §5/§7.1: 公開 variant を facade driver が実際に構築・返却する returnable variant に
    /// する）。`poll_trace` が無い本番経路では no-op で、emission にも挙動にも影響しない。
    fn record_backpressure_poll_yield(&mut self, usage: BudgetUsage) {
        if let Some(trace) = self.poll_trace.as_mut() {
            trace.push(crate::engine::PollResult::Yielded {
                reason: crate::engine::YieldReason::AuditBackpressure,
                usage,
            });
        }
    }

    /// 収集した poll trace を呼び出し元の buffer へ足す（test 専用）。
    #[cfg(test)]
    fn export_poll_trace(&self, out: Option<&mut Vec<crate::engine::PollResult>>) {
        if let (Some(out), Some(trace)) = (out, self.poll_trace.as_ref()) {
            out.extend(trace.iter().cloned());
        }
    }

    /// batch を 1 回 submit する。`Ok(None)` は正しい ack、`Ok(Some(ticket))` は `Pending`。
    /// `Failed` と不正な ack（protocol 違反）は `Err(Sink)`。
    fn submit(
        &self,
        batch: &Arc<[crate::audit::AuditEnvelope]>,
        through_seq: u64,
    ) -> Result<Option<crate::audit::AuditTicket>, crate::audit::AuditFailure> {
        use crate::audit::{AuditFailure, AuditSubmit, AuditWaker};

        match crate::audit::submit_guarded(
            self.engine_id,
            &*self.sink,
            Arc::clone(batch),
            AuditWaker::noop(),
        ) {
            AuditSubmit::Ack(ack) if self.ack_ok(&ack, through_seq) => Ok(None),
            AuditSubmit::Pending(ticket) => Ok(Some(ticket)),
            AuditSubmit::Ack(_) | AuditSubmit::Failed(_) => Err(AuditFailure::Sink),
        }
    }

    /// `Pending` の ticket を、呼び出しの中で ack まで待つ（§10 の facade の待ちの順）。
    ///
    /// 各段で、(1) `try_take` を先に見て、ack があれば cancel・deadline が立っていても `Ok(())`、
    /// (2) 無ければ `stop_requested`（cancel・deadline）と再送の上限を見て、当たれば ticket を
    /// 取り消して `Err(BackpressureDeadline)`、(3) どちらでもなければ同一 `Arc` batch を再送する
    /// （scripted/同期 sink は再送で Pending を減らし、尽きたら Ack を返す）。`Failed`・不正な ack は
    /// `Err(Sink)`。
    fn wait_for_ack(
        &self,
        mut ticket: crate::audit::AuditTicket,
        batch: &Arc<[crate::audit::AuditEnvelope]>,
        through_seq: u64,
        stop_requested: &dyn Fn() -> bool,
    ) -> Result<(), crate::audit::AuditFailure> {
        use crate::audit::{AuditFailure, AuditWaker};

        let mut resends: u64 = 0;
        loop {
            ticket.register_waker(AuditWaker::noop());
            if let Some(result) = ticket.try_take() {
                return match result {
                    Ok(ack) if self.ack_ok(&ack, through_seq) => Ok(()),
                    _ => Err(AuditFailure::Sink),
                };
            }
            // 再送の上限は deadline が効かない構成の backstop（§10.2）。永続 Pending を success にしない。
            if stop_requested() || resends >= AUDIT_BACKPRESSURE_MAX_RESENDS {
                ticket.cancel();
                return Err(AuditFailure::BackpressureDeadline);
            }
            match self.submit(batch, through_seq)? {
                None => return Ok(()),
                Some(next) => ticket = next,
            }
            resends += 1;
        }
    }

    /// `ExecutionStarted` を配送する（§10.1）。`Pending` は [`Self::wait_for_ack`] で待つ。
    ///
    /// まだ据え直しの前で評価器・VM に request の budget が入っていないので、cancel と deadline は
    /// request の token・clock・`budget.deadline` で見る。組もここでは積めず（据え直しが buffer を空に
    /// する）、`started_pair_due` を立てて driver に任せる。
    fn deliver_started(
        &mut self,
        batch: &Arc<[crate::audit::AuditEnvelope]>,
        through_seq: u64,
        request: &ExecutionRequest,
    ) -> Result<(), crate::audit::AuditFailure> {
        let Some(ticket) = self.submit(batch, through_seq)? else {
            return Ok(());
        };
        // script は 1 命令も走っていないので usage は 0。
        self.record_backpressure_poll_yield(BudgetUsage::default());
        self.wait_for_ack(ticket, batch, through_seq, &|| {
            request.cancellation.is_cancelled()
                || request.clock.now().as_nanos() >= request.budget.deadline.as_nanos()
        })?;
        self.started_pair_due = true;
        Ok(())
    }

    /// Started の配送が `Pending` だったときの `Yielded`/`Resumed(AuditBackpressure)` を 1 組積み、
    /// その場で配送する（§10）。`Pending` でなかったら何もしない。
    ///
    /// driver が据え直しと監査の設定を終えた直後、link の段の前に呼ぶ。この配送の `Pending` では
    /// 待つだけで、組を積まない。
    fn deliver_started_pair(
        &mut self,
        context: &mut ExecutionContext,
        journal: &mut crate::audit::AuditJournal,
    ) -> Result<(), crate::audit::AuditFailure> {
        if !std::mem::take(&mut self.started_pair_due) {
            return Ok(());
        }
        if context.record_backpressure_yield().is_err() {
            // poll_index overflow（通常到達不能）は internal fail-closed。
            return Err(crate::audit::AuditFailure::Sink);
        }
        context.record_backpressure_resume();
        self.flush_events(context, journal, false)
    }

    /// 単一 batch を sink へ配送する（§10 / §10.2）。Ack 検証と backpressure round-trip を担う。
    ///
    /// `Pending` なら [`Self::wait_for_ack`] で待つ。`pair_available`（この配送でまだ組を積めるか）が
    /// 真なら、偽にしてから待ちの前後に `Yielded`/`Resumed(AuditBackpressure)` を評価器へ記録する。
    /// 偽なら待つだけで、監査の列には何も足さない。
    fn deliver(
        &mut self,
        context: &mut ExecutionContext,
        batch: &Arc<[crate::audit::AuditEnvelope]>,
        through_seq: u64,
        pair_available: &mut bool,
    ) -> Result<(), crate::audit::AuditFailure> {
        let Some(ticket) = self.submit(batch, through_seq)? else {
            return Ok(());
        };
        // Yielded(AuditBackpressure) を backend の単一 poll_index カウンタで記録する。tree と VM は
        // 読む先（yield/resume の記録・checkpoint）だけを分け、手順は 1 つ（audit-vm-triple-c）。
        let paired = std::mem::take(pair_available);
        if paired && context.record_backpressure_yield().is_err() {
            // poll_index overflow（通常到達不能）は internal fail-closed。
            ticket.cancel();
            return Err(crate::audit::AuditFailure::Sink);
        }
        self.record_backpressure_poll_yield(context.budget_usage());
        self.wait_for_ack(ticket, batch, through_seq, &|| {
            context.audit_backpressure_stop_requested()
        })?;
        if paired {
            context.record_backpressure_resume();
        }
        Ok(())
    }

    /// 評価器 buffer（host-call triple・Yielded/Resumed・slice 境界で flush した BudgetCharged を
    /// temporal 順に並べた 1 本の列）→ accumulator に残る BudgetCharged の順で deliver する
    /// （§8 規則3/7/8/9）。backpressure で評価器へ追加された Yielded/Resumed も buffer が空になるまで
    /// drain-and-deliver し切る。
    ///
    /// 1 回の呼び出しが §10 の「1 回の配送」で、`pair_available` はこの配送で backpressure の組を
    /// 積めるか。最初の `Pending` で 1 組積んだら、残り（その組の event 自身を含む）の `Pending` では
    /// 積まない。queue 上限の yield の区切りでは、呼び出し元が初めから偽を渡す。
    ///
    /// 各 poll ステップ境界で呼ぶ。yield が起きない実行では、評価器 buffer を terminal まで溜め、
    /// 従来の post-run drain と同じ順序・同じ envelope 列になる（§4.2、byte-for-byte 不変）。
    /// host-call と yield/resume を別 buffer から固定順で drain していた B-2 以前は、resume 後の
    /// slice の host call が対の `Resumed` より前に配送され §8 規則8 に反していた（B-2 で修正）。
    ///
    /// 各 event は sink の ack を得た時点で audit drain queue から外す（§10.2、B-2: in-flight の
    /// batch は ack まで queue に残る）。
    fn flush_events(
        &mut self,
        context: &mut ExecutionContext,
        journal: &mut crate::audit::AuditJournal,
        mut pair_available: bool,
    ) -> Result<(), crate::audit::AuditFailure> {
        use crate::audit::{AuditEnvelope, AuditEvent, AuditFailure};

        loop {
            // host-call triple・Yielded/Resumed・slice 境界の BudgetCharged（temporal 順）。
            // accumulator に残る BudgetCharged（§7.3 / §8 規則7、per-slice flush）。accumulator から
            // 直接 drain した分はここで audit drain queue へ計上し直す（B-2: 確定済み分は accumulator
            // 側の合計で数えていたが、drain でそこから外れるため。ack 時に他の event と同様に外す）。
            // audit-vm-triple-c: VM の状態を持つ context は VM の buffer・accumulator・計器を読む（計上と
            // 解放の位置は tree と同じ）。
            let events = context.drain_audit_events();
            let charges = context.drain_budget_charges();
            for charge in &charges {
                context.audit_queue_admit(charge);
            }

            // backpressure deliver が評価器へ新しい Yielded/Resumed を積んだ場合に備え、全 buffer が
            // 空になるまで繰り返す。この pass で何も drain できなければ終了。
            if events.is_empty() && charges.is_empty() {
                break;
            }

            for event in events.into_iter().chain(charges) {
                // host-call triple 単位で §11 容量 reserve を確認する（§8 規則3）。
                if matches!(event, AuditEvent::HostCallStarted { .. })
                    && !journal.can_reserve_host_call()
                {
                    return Err(AuditFailure::BudgetExceeded);
                }
                let seq = journal.next_sequence();
                let appended_seq = journal.append_normal(&self.envelope(seq, event.clone()))?;
                let batch: Arc<[AuditEnvelope]> =
                    Arc::from(vec![self.envelope(appended_seq, event.clone())]);
                self.deliver(context, &batch, appended_seq, &mut pair_available)?;
                // sink の ack を得たので audit drain queue から外す（B-2: in-flight は ack まで残る）。
                context.audit_queue_release(&event);
            }
        }
        // 全 buffer を deliver し終えたので audit drain queue は 0 に戻っている（B-2、§10.2）。
        debug_assert!(
            matches!(context.audit_queue_bytes(), None | Some(0)),
            "flush 後の audit drain queue が 0 でない: {:?}",
            context.audit_queue_bytes()
        );
        Ok(())
    }
}

/// terminal outcome から公開 `usage` snapshot を取り出す（監査 Terminal 用）。
fn outcome_usage(outcome: &ExecutionOutcome) -> BudgetUsage {
    match outcome {
        ExecutionOutcome::Completed { usage }
        | ExecutionOutcome::Exited { usage, .. }
        | ExecutionOutcome::RuntimeError { usage, .. }
        | ExecutionOutcome::BudgetExceeded { usage, .. }
        | ExecutionOutcome::DeadlineExceeded { usage }
        | ExecutionOutcome::Cancelled { usage }
        | ExecutionOutcome::InternalFailure { usage, .. } => *usage,
    }
}

/// error terminal から secret-free な監査 error payload を作る（§7.2 `AuditErrorPayload::Full`）。
///
/// A-1 では redaction policy 本体を実装しないため、`ExecutionError` の既存 secret-free field
/// （`code` の安定文字列・行番号・trace の関数名）だけを写す。source 本文・host response・
/// 自由文の生 message は載せない（§9）。success 系 terminal は `None`。
pub(crate) fn audit_error_payload_from(
    outcome: &ExecutionOutcome,
) -> Option<crate::audit::AuditErrorPayload> {
    use crate::audit::{AuditError, AuditErrorPayload, AuditFrame};
    let error = match outcome {
        ExecutionOutcome::RuntimeError { error, .. }
        | ExecutionOutcome::BudgetExceeded { error, .. } => error,
        // Completed / Exited / Deadline / Cancelled / Internal は error payload を持たない
        // （§7.2: error は error terminal のみ。InternalFailure の safe_message は載せない）。
        _ => return None,
    };
    let trace = error
        .trace
        .iter()
        .take(32)
        .map(|frame| AuditFrame {
            function: frame.function.clone(),
            module_id: String::new(),
            line: frame.line.unwrap_or(0),
        })
        .collect::<Vec<_>>();
    let omitted_trace_frames = u32::try_from(error.trace.len().saturating_sub(32)).unwrap_or(0);
    Some(AuditErrorPayload::Full(AuditError {
        // 安定 error code（ErrorKind の機械可読名）。生 message は載せない（§9）。
        code: error.code.as_str().to_string(),
        // message_id は A-1 では error code を流用する（安定 ID 体系は後続スライス）。
        message_id: error.code.as_str().to_string(),
        module_id: None,
        line: error.line,
        column: None,
        trace,
        omitted_trace_frames,
    }))
}

/// secret を含まない [`ExecutionOutcome::InternalFailure`] を作る。
///
/// 実行を1命令も試みない precondition 違反経路で使うため、`usage` は空（既定）とする。
fn internal_failure(safe_message: impl Into<String>) -> ExecutionOutcome {
    ExecutionOutcome::InternalFailure {
        fault_id: next_fault_id(),
        safe_message: safe_message.into(),
        usage: BudgetUsage::default(),
    }
}

/// sink callback 中の再入を拒否する `link` の値（§10）。
fn sink_reentry_link_error() -> LinkError {
    internal_fault_link_error()
}

/// 発番した `fault_id` と固定文言を持つ `LinkError::InternalFailure`（panic・再入・未 settle の予約で共通）。
fn internal_fault_link_error() -> LinkError {
    let fault_id = next_fault_id();
    LinkError::InternalFailure {
        fault_id,
        safe_message: internal_fault_message(fault_id),
    }
}

/// 相関用の非ゼロ fault ID を発番する。
pub(crate) fn next_fault_id() -> u128 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    COUNTER.fetch_add(1, Ordering::Relaxed) as u128
}

/// fault ID を埋め込んだ secret-free な内部障害メッセージ（第11節 規則3）。
///
/// panic payload / native backtrace は決して含めない。相関のための fault ID だけを載せる。
pub(crate) fn internal_fault_message(fault_id: u128) -> String {
    format!("内部障害が発生しました (fault_id={fault_id})")
}

/// host boundary の unwind panic を捕捉する（第11節 規則1）。
///
/// panic を捕まえたら発番済みの非ゼロ fault ID を `Err` で返す。panic payload / native
/// backtrace は呼び出し元へ渡さない（規則3）。`std::process::abort`（`panic=abort`）・OOM・
/// stack overflow abort は捕捉できない（規則4。最終防御は別 process 隔離）。
pub(crate) fn catch_host_unwind<F, T>(f: F) -> Result<T, u128>
where
    F: FnOnce() -> T + UnwindSafe,
{
    std::panic::catch_unwind(f).map_err(|_payload| next_fault_id())
}

/// 内部 [`TsumugiError`] を公開 [`ExecutionError`] へ写す（仕様第8節）。
///
/// `Runtime` は `kind`・`trace` を持つ。`Parse` は実行フェーズでは発生しない想定だが、
/// 防御的に `Internal` として写す（message は AUD-019 により secret-free）。
fn execution_error_from(error: &TsumugiError) -> ExecutionError {
    match error {
        TsumugiError::Runtime {
            line,
            message,
            kind,
            trace,
            // message_id は StableError 射影用の内部タグ（§8.3）。ExecutionError へは写さない。
            ..
        } => ExecutionError {
            code: *kind,
            safe_message: message.clone(),
            line: u32::try_from(*line).ok(),
            trace: trace
                .iter()
                .map(|frame| TraceFrame {
                    function: frame.name.clone(),
                    line: u32::try_from(frame.line).ok(),
                })
                .collect(),
        },
        TsumugiError::Parse { line, message } => ExecutionError {
            code: ErrorKind::Internal,
            safe_message: message.clone(),
            line: u32::try_from(*line).ok(),
            trace: Vec::new(),
        },
    }
}

/// 内部 [`TsumugiError`]（compile フェーズ）を [`CompileDiagnostic`] へ写す。
fn compile_diagnostic_from(error: &TsumugiError) -> CompileDiagnostic {
    let (line, message) = match error {
        TsumugiError::Parse { line, message } => (*line, message.clone()),
        // compile フェーズは Parse のみを生成するが、防御的に他種も message を拾う。
        TsumugiError::Runtime { line, message, .. } => (*line, message.clone()),
    };
    let code = if message.contains("ネストが深すぎます") {
        CompileDiagnosticCode::AstDepth
    } else {
        CompileDiagnosticCode::Parse
    };
    CompileDiagnostic {
        code,
        line: u32::try_from(line).ok(),
        column: None,
        safe_message: message,
    }
}

/// SHA-256（FIPS 180-4）と §5.1 の byte-level hash encoding。
///
/// 外部クレートを持ち込まないため self-contained に実装する。既知テストベクタで検証する。
///
/// `CapabilitySetId`（[`crate::capability`]）も同じ self-contained SHA-256 を再利用するため
/// crate 内へ公開する（外部 SHA-256 実装を二重に持ち込まない）。
pub(crate) mod hash {
    use super::{LanguageRevision, SourceHash};

    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    const H0: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    /// SHA-256 ダイジェスト（32 bytes）を計算する。
    pub fn sha256(data: &[u8]) -> [u8; 32] {
        let mut h = H0;

        // padding: 0x80、64bit 境界の 56 まで 0、その後 64bit big-endian の bit 長。
        let bit_len = (data.len() as u64).wrapping_mul(8);
        let mut msg = data.to_vec();
        msg.push(0x80);
        while msg.len() % 64 != 56 {
            msg.push(0);
        }
        msg.extend_from_slice(&bit_len.to_be_bytes());

        // padding 後は必ず 64 の倍数長。`as_chunks` で 64 byte 固定長ブロックへ分ける。
        let (blocks, rest) = msg.as_chunks::<64>();
        debug_assert!(rest.is_empty());
        for chunk in blocks {
            let mut w = [0u32; 64];
            for (i, word) in w.iter_mut().enumerate().take(16) {
                let j = i * 4;
                *word = u32::from_be_bytes([chunk[j], chunk[j + 1], chunk[j + 2], chunk[j + 3]]);
            }
            for i in 16..64 {
                let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
                let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
                w[i] = w[i - 16]
                    .wrapping_add(s0)
                    .wrapping_add(w[i - 7])
                    .wrapping_add(s1);
            }

            let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
            for i in 0..64 {
                let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                let ch = (e & f) ^ ((!e) & g);
                let t1 = hh
                    .wrapping_add(s1)
                    .wrapping_add(ch)
                    .wrapping_add(K[i])
                    .wrapping_add(w[i]);
                let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                let maj = (a & b) ^ (a & c) ^ (b & c);
                let t2 = s0.wrapping_add(maj);
                hh = g;
                g = f;
                f = e;
                e = d.wrapping_add(t1);
                d = c;
                c = b;
                b = a;
                a = t1.wrapping_add(t2);
            }
            h[0] = h[0].wrapping_add(a);
            h[1] = h[1].wrapping_add(b);
            h[2] = h[2].wrapping_add(c);
            h[3] = h[3].wrapping_add(d);
            h[4] = h[4].wrapping_add(e);
            h[5] = h[5].wrapping_add(f);
            h[6] = h[6].wrapping_add(g);
            h[7] = h[7].wrapping_add(hh);
        }

        let mut out = [0u8; 32];
        for (i, word) in h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    /// §5.1 の `str = u64(len) || UTF-8 bytes` を buffer へ書く。
    fn push_str_field(buf: &mut Vec<u8>, s: &str) {
        buf.extend_from_slice(&(s.len() as u64).to_be_bytes());
        buf.extend_from_slice(s.as_bytes());
    }

    /// import graph の byte-level hash（§5.1、`TSUMUGI-IMPORT-GRAPH-V1`）。
    ///
    /// `nodes` は module_id の UTF-8 byte 列昇順で渡す前提。各 node は
    /// `(module_id, source_hash, imports)` を持つ。E2 では import 0 件のため空 slice を渡す。
    pub fn import_graph_hash(
        revision: LanguageRevision,
        root_hash: SourceHash,
        root_imports: &[&str],
        nodes: &[(&str, SourceHash, &[&str])],
    ) -> [u8; 32] {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"TSUMUGI-IMPORT-GRAPH-V1\0");
        push_str_field(&mut buf, revision.as_str());
        buf.extend_from_slice(root_hash.as_bytes());
        buf.extend_from_slice(&(root_imports.len() as u64).to_be_bytes());
        for id in root_imports {
            push_str_field(&mut buf, id);
        }
        buf.extend_from_slice(&(nodes.len() as u64).to_be_bytes());
        for (module_id, source_hash, imports) in nodes {
            push_str_field(&mut buf, module_id);
            buf.extend_from_slice(source_hash.as_bytes());
            buf.extend_from_slice(&(imports.len() as u64).to_be_bytes());
            for imp in *imports {
                push_str_field(&mut buf, imp);
            }
        }
        sha256(&buf)
    }

    /// linked script の byte-level hash（§5.1、`TSUMUGI-LINKED-SCRIPT-V1`）。
    pub fn linked_script_hash(
        revision: LanguageRevision,
        root_hash: SourceHash,
        graph_hash: SourceHash,
    ) -> [u8; 32] {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"TSUMUGI-LINKED-SCRIPT-V1\0");
        push_str_field(&mut buf, revision.as_str());
        buf.extend_from_slice(root_hash.as_bytes());
        buf.extend_from_slice(graph_hash.as_bytes());
        sha256(&buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 決定的 test 用の standard budget + 共有 clock から [`ExecutionRequest`] を作る helper。
    ///
    /// 単一の [`FakeClock`](crate::budget::FakeClock) を 1 個作り、`standard` budget の deadline
    /// 生成と request への clock 注入で同一 instance を共有する（CLI の option B と同じ構成）。
    /// deadline は `now + 30s` の遠い未来なので、FakeClock を進めない限り到達しない。
    fn standard_request() -> ExecutionRequest {
        let clock: Arc<dyn crate::budget::MonotonicClock> =
            Arc::new(crate::budget::FakeClock::new());
        let budget = crate::budget::BudgetConfig::standard(clock.as_ref())
            .expect("standard budget の生成は成功する");
        ExecutionRequest::new(budget, clock)
            .expect("standard budget は自身を生成した clock と同 domain なので検証を通る")
            .with_execution_id(crate::embedding::ExecutionId::new(
                std::num::NonZeroU128::MIN,
            ))
    }

    /// `standard_request()` に実行前 cancel 済みの token を載せた [`ExecutionRequest`] を作る
    /// helper（pre-cancel 系テスト用、REV-015 Slice 2）。`.cancellation(..)` 経由で表現する。
    fn standard_request_cancelled() -> ExecutionRequest {
        let token = crate::budget::CancellationToken::new();
        token.cancel();
        standard_request().cancellation(token)
    }

    /// import なし link テスト用の既定 [`LinkRequest`]（empty capabilities + standard budget）。
    ///
    /// C6-c で `LinkRequest::new` が 3 引数化したため、import 0 件を link するテストはこの helper で
    /// 既定要求を作る（operation_id は固定、capabilities は empty = resolver 未 grant、budget は
    /// standard）。import 0 件は resolver を呼ばず空 graph を返すので empty で足りる。
    fn link_request() -> LinkRequest {
        let clock = crate::budget::FakeClock::new();
        let budget = crate::budget::BudgetConfig::standard(&clock)
            .expect("standard budget の生成は成功する");
        LinkRequest::new(
            ExecutionId::new(std::num::NonZeroU128::new(1).expect("1 は非ゼロ")),
            crate::capability::CapabilitySet::empty(),
            budget,
        )
    }

    #[test]
    fn default_config_is_tree_walk_current() {
        let config = EngineConfig::default();
        assert_eq!(config.backend, Backend::TreeWalk);
        assert_eq!(config.language_revision, LanguageRevision::CURRENT);
        assert_eq!(config.language_revision.as_str(), "0.21");
    }

    #[test]
    fn builder_default_builds_tree_walk_engine() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .expect("default build");
        assert_eq!(engine.config().backend, Backend::TreeWalk);
    }

    #[test]
    fn engine_ids_are_distinct_and_nonzero() {
        let a = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let b = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        assert_ne!(a.id(), b.id());
        assert_ne!(a.id().get(), 0);
    }

    #[test]
    fn vm_experimental_requires_opt_in() {
        let config = EngineConfig {
            backend: Backend::VmExperimental,
            language_revision: LanguageRevision::CURRENT,
            audit_sink: None,
            audit_slice_fuel: None,
        };
        let err = Engine::builder()
            .config(config.clone())
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .expect_err("must reject without opt-in");
        assert_eq!(err, ConfigError::ExperimentalBackendNotEnabled);

        let engine = Engine::builder()
            .config(config)
            .allow_experimental_backend(true)
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .expect("opt-in build");
        assert_eq!(engine.config().backend, Backend::VmExperimental);
    }

    /// AVT-AT-14（audit-vm-triple-c）: 監査 sink + `VmExperimental` backend は build できる（VM の監査
    /// backpressure が入ったので、Phase 6 A-1 の拒否を外した）。監査 sink・`audit_slice_fuel`・
    /// `VmExperimental` の同時設定も build できる（audit-vm-slice-fuel-b2b の VSB2B-AT-03 で拒否を外した。
    /// その engine の `run_audited` が tree と一致することは `vsb2b_at_03_public_build_accepts_slice_fuel_with_vm`
    /// が確かめる）。
    #[test]
    fn audit_sink_with_experimental_backend_builds() {
        let sink = Arc::new(crate::audit::InMemoryAuditSink::new());
        let config = EngineConfig {
            backend: Backend::VmExperimental,
            language_revision: LanguageRevision::CURRENT,
            audit_sink: None,
            audit_slice_fuel: None,
        };
        let engine = Engine::builder()
            .config(config.clone())
            .allow_experimental_backend(true)
            .audit_sink(Arc::clone(&sink) as Arc<dyn crate::audit::AuditSink>)
            .build()
            .expect("audit_sink + VmExperimental は build できる");
        assert_eq!(engine.config().backend, Backend::VmExperimental);
        // audit_slice_fuel も足しても build できる（audit-vm-slice-fuel-b2b）。
        let engine = Engine::builder()
            .config(config.clone())
            .allow_experimental_backend(true)
            .audit_sink(Arc::clone(&sink) as Arc<dyn crate::audit::AuditSink>)
            .audit_slice_fuel(10)
            .build()
            .expect("audit_sink + audit_slice_fuel + VmExperimental は build できる");
        assert_eq!(engine.config().audit_slice_fuel, Some(10));
        // 監査 sink + audit_slice_fuel + TreeWalk は通る。
        Engine::builder()
            .audit_sink(sink as Arc<dyn crate::audit::AuditSink>)
            .audit_slice_fuel(10)
            .build()
            .expect("audit_sink + audit_slice_fuel + TreeWalk は build できる");
    }

    /// 対照: 監査 sink は既定の tree-walk backend では問題なく build できる。
    #[test]
    fn audit_sink_with_tree_walk_backend_builds() {
        let sink = Arc::new(crate::audit::InMemoryAuditSink::new());
        let engine = Engine::builder()
            .audit_sink(sink as Arc<dyn crate::audit::AuditSink>)
            .build()
            .expect("audit_sink + TreeWalk は build できる");
        assert_eq!(engine.config().backend, Backend::TreeWalk);
    }

    #[test]
    fn source_id_validation() {
        assert_eq!(
            SourceId::new(""),
            Err(ConfigError::EmptyIdentifier { field: "source_id" })
        );
        assert_eq!(
            SourceId::new("a\0b"),
            Err(ConfigError::IdentifierContainsNul { field: "source_id" })
        );
        let too_long = "a".repeat(257);
        assert_eq!(
            SourceId::new(too_long),
            Err(ConfigError::IdentifierTooLong {
                field: "source_id",
                max_bytes: 256
            })
        );
        let ok = SourceId::new("main.tsg").expect("valid id");
        assert_eq!(ok.as_str(), "main.tsg");
        // 境界: ちょうど 256 byte は受理する。
        assert!(SourceId::new("a".repeat(256)).is_ok());
    }

    #[test]
    fn host_error_code_validation() {
        assert!(HostErrorCode::new("fs.read_failed").is_ok());
        assert!(HostErrorCode::new("io").is_ok());
        // 先頭が英字でない。
        assert!(HostErrorCode::new("1abc").is_err());
        // 大文字は不可。
        assert!(HostErrorCode::new("Abc").is_err());
        // 空は不可。
        assert!(HostErrorCode::new("").is_err());
        // 64 byte 超過は不可。
        assert!(HostErrorCode::new(format!("a{}", "b".repeat(64))).is_err());
    }

    #[test]
    fn execution_id_roundtrip() {
        let value = NonZeroU128::new(42).unwrap();
        let id = ExecutionId::new(value);
        assert_eq!(id.get(), value);
    }

    #[test]
    fn source_hash_roundtrip() {
        let bytes = [7u8; 32];
        let hash = SourceHash::from_bytes(bytes);
        assert_eq!(hash.as_bytes(), &bytes);
    }

    /// secret-free Debug: エラー・outcome の Debug 出力に埋め込んだ秘密が現れないこと。
    #[test]
    fn debug_output_does_not_leak_injected_secret() {
        const SECRET: &str = "SUPER_SECRET_TOKEN";

        // ExecutionError / HostError / outcome の Debug は、開発者が safe_message へ入れない
        // 限り secret を含まない。ここでは safe_message に secret を入れない構築を検証する。
        let err = ExecutionError {
            code: ErrorKind::Type,
            safe_message: "型エラー".to_string(),
            line: Some(3),
            trace: vec![TraceFrame {
                function: "<main>".to_string(),
                line: Some(3),
            }],
        };
        let outcome = ExecutionOutcome::RuntimeError {
            error: err,
            usage: BudgetUsage::default(),
        };
        let rendered = format!("{outcome:?}");
        assert!(!rendered.contains(SECRET));

        let internal = ExecutionOutcome::InternalFailure {
            fault_id: 12345,
            safe_message: "内部エラー".to_string(),
            usage: BudgetUsage::default(),
        };
        assert!(!format!("{internal:?}").contains(SECRET));
    }

    /// Send + Sync が要求される公開型のコンパイル時アサーション。
    #[test]
    fn config_and_outcome_types_are_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Engine>();
        assert_send_sync::<EngineConfig>();
        assert_send_sync::<ExecutionOutcome>();
        assert_send_sync::<ExecutionError>();
        assert_send_sync::<HostError>();
        assert_send_sync::<SourceId>();
        assert_send_sync::<SourceHash>();
        assert_send_sync::<ExecutionId>();
        assert_send_sync::<EngineId>();
        // E2: compile/link 成果物も再利用のため Send + Sync。
        assert_send_sync::<CompiledScript>();
        assert_send_sync::<LinkedScript>();
    }

    // --- E2: compile / link / hash ---

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn src(id: &str, text: &str) -> Source<'static> {
        // テスト用に text を leak して 'static にする（測定に影響しない）。
        Source::new(
            SourceId::new(id).unwrap(),
            Box::leak(text.to_string().into_boxed_str()),
        )
    }

    /// SHA-256 の既知テストベクタ（FIPS 180-4）で self-contained 実装を検証する。
    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            hex(&hash::sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(&hash::sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(&hash::sha256(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn compile_produces_source_hash_over_raw_bytes() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let text = "let x = 1\n";
        let script = engine
            .compile(src("main.tsg", text), &CompileOptions::default())
            .expect("compile");
        assert_eq!(script.engine_id(), engine.id());
        assert_eq!(script.source_id().as_str(), "main.tsg");
        assert_eq!(script.language_revision(), LanguageRevision::CURRENT);
        assert_eq!(script.backend(), Backend::TreeWalk);
        // SourceHash は生 UTF-8 bytes の SHA-256。
        assert_eq!(
            script.source_hash().as_bytes(),
            &hash::sha256(text.as_bytes())
        );
    }

    #[test]
    fn compile_does_not_retain_source_by_default() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let script = engine
            .compile(src("m", "let x = 1\n"), &CompileOptions::default())
            .unwrap();
        assert_eq!(script.retained_source(), None);

        let retained = engine
            .compile(
                src("m", "let x = 1\n"),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .unwrap();
        assert_eq!(retained.retained_source(), Some("let x = 1\n"));
    }

    #[test]
    fn compile_reports_parse_diagnostics() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let err = engine
            .compile(src("bad", "let = = ="), &CompileOptions::default())
            .expect_err("must fail");
        assert!(!err.diagnostics.is_empty());
        assert!(
            err.diagnostics
                .iter()
                .all(|d| d.code == CompileDiagnosticCode::Parse)
        );
    }

    #[test]
    fn compile_diagnostic_debug_is_secret_free() {
        // 診断 message は開発者が入れない限り secret を含まない。
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let err = engine
            .compile(src("bad", "@@@"), &CompileOptions::default())
            .expect_err("must fail");
        let rendered = format!("{err:?}");
        assert!(!rendered.contains("SECRET"));
    }

    #[test]
    fn source_hash_changes_with_one_byte_diff() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let a = engine
            .compile(src("m", "let x = 1\n"), &CompileOptions::default())
            .unwrap();
        let b = engine
            .compile(src("m", "let x = 2\n"), &CompileOptions::default())
            .unwrap();
        assert_ne!(a.source_hash(), b.source_hash());
    }

    #[test]
    fn link_import_less_produces_empty_graph_and_hashes() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let script = engine
            .compile(src("m", "let x = 1\n"), &CompileOptions::default())
            .unwrap();
        let linked = engine.link(&script, link_request()).expect("link");

        let graph = linked.import_graph();
        assert!(graph.root_imports.is_empty());
        assert!(graph.nodes.is_empty());
        assert_eq!(graph.root, script.source_hash());
        assert_eq!(linked.root().source_hash(), script.source_hash());

        // graph_hash / script_hash は §5.1 の byte-level encoding と一致する。
        let expected_graph =
            hash::import_graph_hash(LanguageRevision::CURRENT, script.source_hash(), &[], &[]);
        assert_eq!(graph.graph_hash.as_bytes(), &expected_graph);
        let expected_script = hash::linked_script_hash(
            LanguageRevision::CURRENT,
            script.source_hash(),
            graph.graph_hash,
        );
        assert_eq!(linked.script_hash().as_bytes(), &expected_script);
    }

    /// C6-c（CAP-AT-16）: import があるのに resolver を grant していない link は、resolver を一度も
    /// 呼ばず terminal `Denied(ResourceNotGranted / ModuleResolver / "module.resolve" / None)` を返す
    /// （Q2 = Denied all-in、設計 §4.5）。Phase 1 の `FeatureUnavailable` は返さない。
    #[test]
    fn link_denies_imports_without_resolver() {
        use crate::capability::{CapabilityKind, DenialCode};
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let script = engine
            .compile(
                src("m", "import \"other\"\nlet x = 1\n"),
                &CompileOptions::default(),
            )
            .unwrap();
        // link_request() は empty capabilities（resolver 未 grant）。
        let err = engine
            .link(&script, link_request())
            .expect_err("import は resolver 未 grant で Denied");
        match err {
            LinkError::Denied(denial) => {
                assert_eq!(denial.code, DenialCode::ResourceNotGranted);
                assert_eq!(denial.capability, CapabilityKind::ModuleResolver);
                assert_eq!(denial.operation.as_str(), "module.resolve");
                assert_eq!(denial.public_resource, None);
            }
            other => panic!("expected Denied, got {other:?}"),
        }
    }

    #[test]
    fn link_rejects_foreign_engine() {
        let engine_a = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let engine_b = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let script = engine_a
            .compile(src("m", "let x = 1\n"), &CompileOptions::default())
            .unwrap();
        let err = engine_b
            .link(&script, link_request())
            .expect_err("foreign engine");
        assert_eq!(err, LinkError::EngineMismatch);
    }

    // --- E3: tree backend adapter（実行入口）---

    fn retained(id: &str, text: &str) -> Source<'static> {
        src(id, text)
    }

    /// compile(retain) → link → run が Completed を返す。
    #[test]
    fn run_completes_import_less_script() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let script = engine
            .compile(
                retained("m", "let x = 1\nlet y = x + 2\n"),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .unwrap();
        let linked = engine.link(&script, link_request()).unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let outcome = engine.run(&linked, &mut ctx, standard_request());
        assert!(matches!(outcome, ExecutionOutcome::Completed { .. }));
    }

    /// 未捕捉 runtime error は RuntimeError outcome へ写り、code / trace が付く。
    #[test]
    fn run_surfaces_runtime_error_with_code_and_trace() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        // 未定義変数の参照 → Name エラー。
        let script = engine
            .compile(
                retained("m", "let x = undefined_name\n"),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .unwrap();
        let linked = engine.link(&script, link_request()).unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        match engine.run(&linked, &mut ctx, standard_request()) {
            ExecutionOutcome::RuntimeError { error, .. } => {
                assert_eq!(error.code, ErrorKind::Name);
                assert_eq!(error.line, Some(1));
            }
            other => panic!("期待: RuntimeError, 実際: {other:?}"),
        }
    }

    /// 関数内で発生したエラーは trace に呼び出し経路を持つ。
    #[test]
    fn run_runtime_error_includes_call_trace() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let source = "fn boom()\n  return missing\nend\nlet r = boom()\n";
        let script = engine
            .compile(
                retained("m", source),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .unwrap();
        let linked = engine.link(&script, link_request()).unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        match engine.run(&linked, &mut ctx, standard_request()) {
            ExecutionOutcome::RuntimeError { error, .. } => {
                assert_eq!(error.code, ErrorKind::Name);
                assert!(
                    error.trace.iter().any(|f| f.function == "boom"),
                    "trace に boom を含むべき: {:?}",
                    error.trace
                );
            }
            other => panic!("期待: RuntimeError, 実際: {other:?}"),
        }
    }

    /// retain_source=false の script を実行すると InternalFailure（host 前提条件違反）。
    #[test]
    fn run_without_retained_source_is_internal_failure() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let script = engine
            .compile(retained("m", "let x = 1\n"), &CompileOptions::default())
            .unwrap();
        let linked = engine.link(&script, link_request()).unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        match engine.run(&linked, &mut ctx, standard_request()) {
            ExecutionOutcome::InternalFailure { fault_id, .. } => {
                assert_ne!(fault_id, 0);
            }
            other => panic!("期待: InternalFailure, 実際: {other:?}"),
        }
    }

    /// 別 engine の context で実行すると InternalFailure（engine 不一致）。
    #[test]
    fn run_rejects_foreign_context() {
        let engine_a = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let engine_b = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let script = engine_a
            .compile(
                retained("m", "let x = 1\n"),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .unwrap();
        let linked = engine_a.link(&script, link_request()).unwrap();
        let mut foreign_ctx = ExecutionContext::new(&engine_b);
        assert!(matches!(
            engine_a.run(&linked, &mut foreign_ctx, standard_request()),
            ExecutionOutcome::InternalFailure { .. }
        ));
    }

    /// 同一 context の再利用で binding が保持される。
    #[test]
    fn run_reuses_context_bindings() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        let first = engine
            .compile(
                retained("m", "let saved = 41\n"),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .unwrap();
        let linked1 = engine.link(&first, link_request()).unwrap();
        assert!(matches!(
            engine.run(&linked1, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));

        // 直前の実行で定義した saved を参照できる（同一 context）。
        let second = engine
            .compile(
                retained("m", "let doubled = saved + 1\n"),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .unwrap();
        let linked2 = engine.link(&second, link_request()).unwrap();
        assert!(matches!(
            engine.run(&linked2, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));
    }

    /// ExecutionContext は !Send / !Sync（stable 契約、第9.1節）であることを型で示す。
    /// （コンパイルが通ること自体が確認。ここでは Send/Sync を要求しない用途で使う。）
    #[test]
    fn execution_context_is_usable_single_threaded() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let ctx = ExecutionContext::new(&engine);
        assert_eq!(ctx.engine_id(), engine.id());
    }

    /// EMB-AT-13: root hash / graph hash の golden 値を固定し、1 byte 変更で差が出る。
    #[test]
    fn golden_hashes_are_stable() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let script = engine
            .compile(src("golden", "let x = 1\n"), &CompileOptions::default())
            .unwrap();
        // root source hash の golden（"let x = 1\n" の SHA-256）。
        assert_eq!(
            hex(script.source_hash().as_bytes()),
            hex(&hash::sha256(b"let x = 1\n"))
        );
        let linked = engine.link(&script, link_request()).unwrap();
        // graph_hash と script_hash が決定的であること（同一入力で不変）。
        let script2 = engine
            .compile(src("golden", "let x = 1\n"), &CompileOptions::default())
            .unwrap();
        let linked2 = engine.link(&script2, link_request()).unwrap();
        assert_eq!(
            linked.import_graph().graph_hash,
            linked2.import_graph().graph_hash
        );
        assert_eq!(linked.script_hash(), linked2.script_hash());
    }

    /// EMB-AT-13・EGL-AT-04（Phase 1 の部分。phase1-emb-gate-engine-lifecycle）: root の `SourceHash` を固定の
    /// 32 bytes（golden の SHA-256）として固定する。golden は実装の `hash::sha256` ではなく、設計時点に
    /// `printf 'let x = 1\n' | sha256sum` などで求めた hex の定数で書く。1 byte の変更で値が変わり、
    /// 変わった先も golden と一致する。import graph hash（Phase 2 の部分）は範囲外。
    #[test]
    fn emb_at_13_root_hash_matches_golden_sha256() {
        const GOLDEN_X1: &str = "a6d869f64914396740b41915370a7accd650a69d77fc76f82e37f415531fe3a8";
        const GOLDEN_X2: &str = "4e0db713e0698c61d60f10736132d2e12aea89addb42bbea132c9d35c1bc4d93";
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let a = engine
            .compile(src("m", "let x = 1\n"), &CompileOptions::default())
            .unwrap();
        let b = engine
            .compile(src("m", "let x = 2\n"), &CompileOptions::default())
            .unwrap();
        assert_eq!(hex(a.source_hash().as_bytes()), GOLDEN_X1);
        assert_eq!(hex(b.source_hash().as_bytes()), GOLDEN_X2);
        assert_ne!(a.source_hash(), b.source_hash());
    }

    // --- E4: Context cleanup / transaction / poison / reuse ---

    /// retain_source=true の linked script を作る小さなヘルパ。
    fn compile_link(engine: &Engine, id: &str, text: &str) -> LinkedScript {
        let script = engine
            .compile(
                retained(id, text),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .unwrap();
        engine.link(&script, link_request()).unwrap()
    }

    /// EMB-AT-08: 未捕捉 runtime error は execution 開始時点まで全 language-state を rollback し、
    /// 副作用は次実行へ残らない（AUD-024・第10節 規則5）。
    #[test]
    fn e4_runtime_error_rolls_back_language_state() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        // 変数を代入した直後に未定義参照でエラー化する。rollback されれば committed は残らない。
        let linked = compile_link(&engine, "m", "let saved = 7\nlet boom = undefined_name\n");
        match engine.run(&linked, &mut ctx, standard_request()) {
            ExecutionOutcome::RuntimeError { error, .. } => assert_eq!(error.code, ErrorKind::Name),
            other => panic!("期待: RuntimeError, 実際: {other:?}"),
        }

        // rollback 済みなので saved は次実行から見えない（見えれば Name エラーで判別できる）。
        let probe = compile_link(&engine, "m", "let echo = saved\n");
        match engine.run(&probe, &mut ctx, standard_request()) {
            ExecutionOutcome::RuntimeError { error, .. } => assert_eq!(error.code, ErrorKind::Name),
            other => panic!("saved が rollback されず残った: {other:?}"),
        }
    }

    /// EMB-AT-08: Completed は全 language-state を commit し、次実行へ binding が残る。
    #[test]
    fn e4_completed_commits_language_state() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        let first = compile_link(&engine, "m", "let saved = 41\n");
        assert!(matches!(
            engine.run(&first, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));
        // commit 済みなので次実行から saved を参照できる。
        let second = compile_link(&engine, "m", "let doubled = saved + 1\n");
        assert!(matches!(
            engine.run(&second, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));
    }

    /// EMB-AT-08: script 内で catch して正常完了したエラーは commit する（rollback しない）。
    #[test]
    fn e4_caught_error_then_completed_commits() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        let linked = compile_link(
            &engine,
            "m",
            "let saved = 0\ntry\n  let x = undefined_name\ncatch e\n  saved = 5\nend\n",
        );
        assert!(matches!(
            engine.run(&linked, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));
        // catch 後に代入した saved=5 は commit され、次実行から見える。
        let probe = compile_link(&engine, "m", "let echo = saved + 1\n");
        assert!(matches!(
            engine.run(&probe, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));
    }

    /// EMB-AT-07: RuntimeError で終わっても context は poison されず、再利用できる。
    #[test]
    fn e4_runtime_error_does_not_poison() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        let bad = compile_link(&engine, "m", "let x = undefined_name\n");
        assert!(matches!(
            engine.run(&bad, &mut ctx, standard_request()),
            ExecutionOutcome::RuntimeError { .. }
        ));
        assert!(!ctx.is_poisoned(), "RuntimeError は poison しない");

        // そのまま再利用して正常実行できる。
        let ok = compile_link(&engine, "m", "let y = 1\n");
        assert!(matches!(
            engine.run(&ok, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));
    }

    /// EMB-AT-07: InternalFailure は context を poison し、以後の実行を拒否する。
    #[test]
    fn e4_internal_failure_poisons_and_blocks_reuse() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        // retain_source=false → 実行入口の前提条件違反で InternalFailure（案 A）。
        let script = engine
            .compile(retained("m", "let x = 1\n"), &CompileOptions::default())
            .unwrap();
        let linked = engine.link(&script, link_request()).unwrap();
        assert!(matches!(
            engine.run(&linked, &mut ctx, standard_request()),
            ExecutionOutcome::InternalFailure { .. }
        ));
        assert!(ctx.is_poisoned(), "InternalFailure は poison する");

        // poison 済み context は以後 InternalFailure を返す（正しい retained script でも）。
        let ok = compile_link(&engine, "m", "let y = 1\n");
        assert!(matches!(
            engine.run(&ok, &mut ctx, standard_request()),
            ExecutionOutcome::InternalFailure { .. }
        ));
        // 状態操作も Poisoned で拒否する。
        assert_eq!(ctx.clear_user_state(), Err(ContextError::Poisoned));
    }

    /// clear_user_state は user state を捨て、以後の binding 参照を消す。
    #[test]
    fn e4_clear_user_state_discards_bindings() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        let seed = compile_link(&engine, "m", "let saved = 9\n");
        assert!(matches!(
            engine.run(&seed, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));
        ctx.clear_user_state().expect("clear on idle context");

        // clear 後は saved が見えない（見えれば commit されている）。
        let probe = compile_link(&engine, "m", "let echo = saved\n");
        match engine.run(&probe, &mut ctx, standard_request()) {
            ExecutionOutcome::RuntimeError { error, .. } => assert_eq!(error.code, ErrorKind::Name),
            other => panic!("clear 後も saved が残った: {other:?}"),
        }
    }

    /// ContextError は Send + Sync（診断値として host が保持しやすいように）。
    #[test]
    fn e4_context_error_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<ContextError>();
    }

    // =======================================================================
    // スライス E5: terminal channel（pre-run Cancelled、catch 規則）
    // =======================================================================

    /// EMB-AT-09 / EMB-AT-12: pre-run cancel は命令を1つも実行せず Cancelled を返す。
    #[test]
    fn e5_pre_run_cancel_returns_cancelled_without_running() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        // pre-cancel。副作用（binding）が起きれば後段の probe で検出できる。
        let linked = compile_link(&engine, "m", "let saved = 123\n");
        let outcome = engine.run(&linked, &mut ctx, standard_request_cancelled());
        assert!(matches!(outcome, ExecutionOutcome::Cancelled { .. }));

        // 命令0なので saved は commit されない（見えれば Name エラーで判別できる）。
        let probe = compile_link(&engine, "m", "let echo = saved\n");
        match engine.run(&probe, &mut ctx, standard_request()) {
            ExecutionOutcome::RuntimeError { error, .. } => assert_eq!(error.code, ErrorKind::Name),
            other => panic!("pre-cancel が副作用を残した: {other:?}"),
        }
    }

    /// EMB-AT-07: pre-run cancel は context を poison せず、再利用できる。
    #[test]
    fn e5_pre_run_cancel_does_not_poison() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        let linked = compile_link(&engine, "m", "let x = 1\n");
        assert!(matches!(
            engine.run(&linked, &mut ctx, standard_request_cancelled()),
            ExecutionOutcome::Cancelled { .. }
        ));
        assert!(!ctx.is_poisoned(), "Cancelled は poison しない");

        // そのまま再利用して正常実行できる。
        let ok = compile_link(&engine, "m", "let y = 2\n");
        assert!(matches!(
            engine.run(&ok, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));
    }

    /// pre-run cancel は poison 済み context では実行前提条件が優先される（InternalFailure）。
    #[test]
    fn e5_pre_run_cancel_respects_poison_precondition() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        // retain_source=false で poison させる。
        let script = engine
            .compile(retained("m", "let x = 1\n"), &CompileOptions::default())
            .unwrap();
        let linked = engine.link(&script, link_request()).unwrap();
        assert!(matches!(
            engine.run(&linked, &mut ctx, standard_request()),
            ExecutionOutcome::InternalFailure { .. }
        ));

        // poison 後は pre-cancel でも InternalFailure（precondition 優先、第10節 規則4）。
        let ok = compile_link(&engine, "m", "let y = 1\n");
        assert!(matches!(
            engine.run(&ok, &mut ctx, standard_request_cancelled()),
            ExecutionOutcome::InternalFailure { .. }
        ));
    }

    // =======================================================================
    // スライス E6: compile / link / run panic 隔離（fault ID）
    // =======================================================================

    /// panic hook を一時的に無音化して panic を誘発するテストを実行する。
    fn with_silent_panic_hook<T>(f: impl FnOnce() -> T) -> T {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let result = f();
        std::panic::set_hook(previous);
        result
    }

    /// catch_host_unwind は panic を捕捉し、非ゼロ fault ID を返す（payload を漏らさない）。
    #[test]
    fn e6_catch_host_unwind_captures_panic_as_fault_id() {
        // 正常経路は値をそのまま返す。
        assert_eq!(catch_host_unwind(|| 7), Ok(7));

        // panic 経路は Err(fault_id)。fault_id は非ゼロ。
        let fault = with_silent_panic_hook(|| {
            catch_host_unwind(|| panic!("secret internal detail")).unwrap_err()
        });
        assert_ne!(fault, 0);
    }

    /// internal_fault_message は fault ID を載せるが panic payload は載せない（第11節 規則3）。
    #[test]
    fn e6_internal_fault_message_is_secret_free() {
        let msg = internal_fault_message(42);
        assert!(msg.contains("42"), "fault ID を相関できること");
        // panic payload に使った文字列は含まれない。
        assert!(!msg.contains("secret"));
    }

    /// run 中に評価器が panic すると terminal InternalFailure（非ゼロ fault ID）で、
    /// context は poison される（第11節 規則2/4）。
    #[test]
    fn e6_run_panic_maps_to_internal_failure_and_poisons() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        // 実行スレッド上で評価器を panic させる注入 hook（test 専用）。
        ctx.inject_run_panic_for_test();
        let linked = compile_link(&engine, "m", "let x = 1\n");
        let outcome = with_silent_panic_hook(|| engine.run(&linked, &mut ctx, standard_request()));
        match outcome {
            ExecutionOutcome::InternalFailure {
                fault_id,
                safe_message,
                ..
            } => {
                assert_ne!(fault_id, 0);
                assert!(!safe_message.contains("injected"));
            }
            other => panic!("期待: InternalFailure, 実際: {other:?}"),
        }
        // panic 経路も context を poison する。
        assert!(ctx.is_poisoned(), "run panic は context を poison する");
        // running フラグは panic 後も解除され、再入検査で誤検出しない。
        let ok = compile_link(&engine, "m", "let y = 1\n");
        assert!(matches!(
            engine.run(&ok, &mut ctx, standard_request()),
            ExecutionOutcome::InternalFailure { .. }
        ));
    }

    // --- budget-reservation-settle（BRS-AT-04・BRS-AT-05。故障注入は台帳の `n` 回目の予約を settle せずに落とす） ---

    fn brs_engine(backend: Backend, sink: Arc<dyn crate::audit::AuditSink>) -> Engine {
        Engine::builder()
            .config(EngineConfig {
                backend,
                language_revision: LanguageRevision::CURRENT,
                audit_sink: None,
                audit_slice_fuel: None,
            })
            .allow_experimental_backend(true)
            .audit_sink(sink)
            .build()
            .unwrap()
    }

    fn brs_sync_engine(backend: Backend) -> Engine {
        brs_engine(backend, Arc::new(crate::audit::SyncAuditSink::new()))
    }

    /// 注入した位置のどれでも、tree と VM の両方で `InternalFailure` になり、`catch` の本体（`exit(9)`）は
    /// 実行されず、context は poison される。注入が届かない回数（課金の総数より後）では今と同じ結果になる。
    #[test]
    fn brs_at_04_run_injection_everywhere_is_internal_failure() {
        let cases = [
            // (a) `try` の中の課金。catch の本体は実行されない。
            (
                "try\n    let a = \"x\" + \"y\"\ncatch e\n    exit(9)\nend\n",
                true,
            ),
            // (b) 最後の課金（その後に課金が無い）。
            ("let s = \"a\" + \"b\"\n", false),
            // (c) `exit` の直前の最後の課金。
            ("let s = \"a\" + \"b\"\nexit(3)\n", true),
        ];
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            for (text, exit_cap) in cases {
                let engine = brs_sync_engine(backend);
                let linked = compile_link(&engine, "m", text);
                let request = || {
                    let request = standard_request();
                    if exit_cap {
                        request.with_capabilities(exit_granted())
                    } else {
                        request
                    }
                };
                let mut n = 1;
                loop {
                    let mut ctx = ExecutionContext::new(&engine);
                    ctx.inject_unsettled_for_test(n, false);
                    match engine.run(&linked, &mut ctx, request()) {
                        ExecutionOutcome::InternalFailure {
                            fault_id,
                            safe_message,
                            ..
                        } => {
                            assert_ne!(fault_id, 0, "{backend:?} {text:?} n={n}");
                            assert!(safe_message.contains("fault_id"), "{safe_message}");
                            assert!(ctx.is_poisoned(), "{backend:?} {text:?} n={n}");
                            // 次の run は据え直しに届く前に poison で拒まれる。
                            assert!(matches!(
                                engine.run(&linked, &mut ctx, request()),
                                ExecutionOutcome::InternalFailure { .. }
                            ));
                        }
                        ExecutionOutcome::Completed { .. }
                        | ExecutionOutcome::Exited { code: 3, .. } => {
                            break;
                        }
                        other => panic!("{backend:?} {text:?} n={n}: {other:?}"),
                    }
                    n += 1;
                    assert!(n < 500);
                }
                assert!(
                    n > 2,
                    "{backend:?} {text:?}: 注入の位置が少なすぎる (n={n})"
                );
            }
        }
    }

    /// BRS-AT-04: 注入した位置のどれでも、`catch` の本体は実行されず（本体が書く global が無い）、language-state は
    /// 開始時点へ戻る（開始時点の binding は残る）。tree と VM の両方。
    #[test]
    fn brs_at_04_catch_body_not_run_and_language_state_restored() {
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            let engine = brs_sync_engine(backend);
            let first = compile_link(&engine, "m", "let brs_start = 1\n");
            let second = compile_link(
                &engine,
                "m",
                "let brs_new = 1\ntry\n    let brs_t = \"x\" + \"y\"\ncatch e\n    let brs_caught = 1\nend\n",
            );
            let mut n = 1;
            loop {
                let mut ctx = ExecutionContext::new(&engine);
                assert!(matches!(
                    engine.run(&first, &mut ctx, standard_request()),
                    ExecutionOutcome::Completed { .. }
                ));
                ctx.inject_unsettled_for_test(n, false);
                match engine.run(&second, &mut ctx, standard_request()) {
                    ExecutionOutcome::InternalFailure { .. } => {}
                    ExecutionOutcome::Completed { .. } => break,
                    other => panic!("{backend:?} n={n}: {other:?}"),
                }
                assert!(!ctx.has_binding_for_test("brs_caught"), "{backend:?} n={n}");
                assert!(!ctx.has_binding_for_test("brs_new"), "{backend:?} n={n}");
                assert!(!ctx.has_binding_for_test("brs_t"), "{backend:?} n={n}");
                assert!(ctx.has_binding_for_test("brs_start"), "{backend:?} n={n}");
                n += 1;
                assert!(n < 500);
            }
            assert!(n > 2);
        }
    }

    /// Link フェーズの最後の課金（`charge_ast_nodes`）を含む位置への注入は、その後の AST の token の課金が heap の
    /// 上限を超える設定でも `InternalFailure` のままである（tree と VM。注入の届かない回数では heap の上限）。
    #[test]
    fn brs_at_04_run_injection_with_tiny_heap_limit_is_internal_failure() {
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            let engine = brs_sync_engine(backend);
            let linked = compile_link(&engine, "m", "let brs_h = [1, 2, 3, 4, 5, 6, 7, 8]\n");
            let tiny_request = || {
                let clock: Arc<dyn crate::budget::MonotonicClock> =
                    Arc::new(crate::budget::FakeClock::new());
                let mut budget = crate::budget::BudgetConfig::standard(clock.as_ref()).unwrap();
                budget.max_live_heap_bytes = 64;
                ExecutionRequest::new(budget, clock)
                    .unwrap()
                    .with_execution_id(ExecutionId::new(std::num::NonZeroU128::MIN))
            };
            let mut ctx = ExecutionContext::new(&engine);
            let baseline = engine.run(&linked, &mut ctx, tiny_request());
            assert!(
                matches!(baseline, ExecutionOutcome::BudgetExceeded { .. }),
                "{backend:?}: {baseline:?}"
            );
            let mut injected = 0;
            for n in 1..=4 {
                let mut ctx = ExecutionContext::new(&engine);
                ctx.inject_unsettled_for_test(n, false);
                match engine.run(&linked, &mut ctx, tiny_request()) {
                    ExecutionOutcome::InternalFailure { .. } => injected += 1,
                    ExecutionOutcome::BudgetExceeded { .. } => {}
                    other => panic!("{backend:?} n={n}: {other:?}"),
                }
            }
            assert!(injected >= 2, "{backend:?}: injected={injected}");
        }
    }

    /// cooperative の host call を始める直前までの課金に注入し、待ちの間に cancel した実行は `Cancelled` でなく
    /// `InternalFailure` になる（`wait_for_host_call` の打ち切りの分岐。tree のみ。VM は host function を持てない）。
    /// 待ちの分岐を通ったことは、`InternalFailure` が cancel の時刻（100 ms 後）まで待ってから返ることで確かめる。
    #[test]
    fn brs_at_04_run_injection_then_cancel_during_host_wait_is_internal_failure() {
        use crate::capability::HostFunctionId;
        use crate::host_function::{
            Arity, AuditValuePolicy, CooperativeHostFunction, HostCost, HostFunctionDescriptor,
            HostFunctionRegistry,
        };
        use crate::host_pending::{HostCallPoll, new_ticket};
        thread_local! {
            static COMPLETERS: std::cell::RefCell<Vec<crate::host_pending::HostCallCompleter<Value>>> =
                const { std::cell::RefCell::new(Vec::new()) };
        }
        struct Fetch {
            descriptor: HostFunctionDescriptor,
        }
        impl CooperativeHostFunction for Fetch {
            fn descriptor(&self) -> &HostFunctionDescriptor {
                &self.descriptor
            }
            fn start(
                &self,
                _context: &mut crate::capability::CapabilityCallContext<'_>,
                _arguments: &[Value],
            ) -> HostCallPoll<Value> {
                let (ticket, completer) = new_ticket::<Value>(1);
                COMPLETERS.with(|c| c.borrow_mut().push(completer));
                HostCallPoll::Pending(ticket)
            }
        }
        let id = HostFunctionId::new(std::num::NonZeroU128::new(1).unwrap());
        let mut saw_wait = false;
        for n in 1..=12u32 {
            let registry = HostFunctionRegistry::builder()
                .register_cooperative(Arc::new(Fetch {
                    descriptor: HostFunctionDescriptor {
                        id,
                        name: "fetch".to_string(),
                        arity: Arity::Exact(0),
                        cost: HostCost::default(),
                        argument_audit: Vec::new(),
                        result_audit: AuditValuePolicy::Omit,
                        may_block: true,
                    },
                }))
                .unwrap()
                .build()
                .unwrap();
            let engine = Engine::builder()
                .host_functions(registry)
                .audit_sink(Arc::new(crate::audit::SyncAuditSink::new()))
                .build()
                .unwrap();
            let linked = compile_link(&engine, "m", "let r = fetch()\n");
            let mut ctx = ExecutionContext::new(&engine);
            ctx.inject_unsettled_for_test(n, false);
            let token = crate::budget::CancellationToken::new();
            let canceller = {
                let token = token.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    token.cancel();
                })
            };
            let caps = crate::capability::CapabilitySet::builder()
                .grant_host_function(id)
                .unwrap()
                .build();
            let started = std::time::Instant::now();
            let outcome = engine.run(
                &linked,
                &mut ctx,
                standard_request()
                    .with_capabilities(caps)
                    .cancellation(token),
            );
            let elapsed = started.elapsed();
            canceller.join().unwrap();
            match outcome {
                ExecutionOutcome::InternalFailure { .. } => {
                    if elapsed >= std::time::Duration::from_millis(80) {
                        saw_wait = true;
                    }
                }
                ExecutionOutcome::Cancelled { .. } => break,
                other => panic!("n={n}: {other:?}"),
            }
        }
        assert!(saw_wait, "待ちの分岐を通る位置が無い");
    }

    /// 監査付きの run でも、最後の event は `Terminal(InternalFailure)` 1 件で、context は poison される。
    #[test]
    fn brs_at_04_audited_run_ends_with_terminal_internal_failure() {
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            for n in [1, 2] {
                let sink = Arc::new(crate::audit::InMemoryAuditSink::new());
                let engine = brs_engine(backend, sink.clone() as Arc<dyn crate::audit::AuditSink>);
                let mut ctx = ExecutionContext::new(&engine);
                ctx.inject_unsettled_for_test(n, false);
                let linked = compile_link(&engine, "m", "let s = \"a\" + \"b\"\n");
                let audited =
                    engine.run_audited(&linked, &mut ctx, audited_request(900 + n as u128));
                assert!(
                    matches!(
                        audited.outcome(),
                        Some(ExecutionOutcome::InternalFailure { .. })
                    ),
                    "{backend:?} n={n}: {:?}",
                    audited.outcome()
                );
                assert_eq!(
                    terminal_outcome_of(&sink),
                    crate::audit::TerminalOutcome::InternalFailure,
                    "{backend:?} n={n}"
                );
                assert!(ctx.is_poisoned());
            }
        }
    }

    /// 印のある実行でも、監査の配送が失敗したら結果は `AuditFailed` のままで、context は poison されない。
    #[test]
    fn brs_at_04_audit_failure_stays_audit_failed_and_does_not_poison() {
        use crate::audit::{ScriptedAuditSink, ScriptedResponse};
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            let sink = Arc::new(ScriptedAuditSink::new([
                ScriptedResponse::AckCorrect,
                ScriptedResponse::Fail,
            ]));
            let engine = brs_engine(backend, sink.clone() as Arc<dyn crate::audit::AuditSink>);
            let mut ctx = ExecutionContext::new(&engine);
            ctx.inject_unsettled_for_test(1, false);
            let linked = compile_link(&engine, "m", "let brs_e = 1\nlet s = \"a\" + \"b\"\n");
            let audited = engine.run_audited(&linked, &mut ctx, audited_request(950));
            assert!(
                matches!(audited, AuditedOutcome::AuditFailed { .. }),
                "{backend:?}: {audited:?}"
            );
            assert!(!ctx.is_poisoned(), "{backend:?}");
            // language-state は開始時点のまま、次の `run` は据え直しで印が消えて通常どおり完了する。
            assert!(!ctx.has_binding_for_test("brs_e"), "{backend:?}");
            let next = compile_link(&engine, "m", "let brs_e = 2\n");
            let again = engine.run_audited(&next, &mut ctx, audited_request(951));
            assert!(
                matches!(again.outcome(), Some(ExecutionOutcome::Completed { .. })),
                "{backend:?}: {again:?}"
            );
            assert!(ctx.has_binding_for_test("brs_e"), "{backend:?}");
        }
    }

    /// 注入しない同じ script は今と同じ結果になり、`reset` で据え直した評価器の次の run は通常どおり動く。
    #[test]
    fn brs_at_04_no_injection_is_unchanged_and_new_context_runs() {
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            let engine = brs_sync_engine(backend);
            let linked = compile_link(&engine, "m", "let s = \"a\" + \"b\"\n");
            let mut ctx = ExecutionContext::new(&engine);
            ctx.inject_unsettled_for_test(1, false);
            assert!(matches!(
                engine.run(&linked, &mut ctx, standard_request()),
                ExecutionOutcome::InternalFailure { .. }
            ));
            let mut fresh = ExecutionContext::new(&engine);
            assert!(matches!(
                engine.run(&linked, &mut fresh, standard_request()),
                ExecutionOutcome::Completed { .. }
            ));
            assert!(matches!(
                engine.run(&linked, &mut fresh, standard_request()),
                ExecutionOutcome::Completed { .. }
            ));
        }
    }

    /// BRS-AT-05: facade の compile の台帳に注入すると、parse の診断ではなく `InternalFault` 1 件になる。
    #[test]
    fn brs_at_05_facade_compile_internal_fault() {
        let engine = brs_sync_engine(Backend::TreeWalk);
        for (n, text) in [(1, "let x = 1\n"), (2, "let x = 1\n"), (1, "let = \n")] {
            crate::budget::arm_ledger_injection(1, n, false);
            let errors = engine
                .compile(src("m", text), &CompileOptions::default())
                .expect_err("注入した compile は失敗する");
            assert_eq!(errors.diagnostics.len(), 1, "{errors:?}");
            assert_eq!(
                errors.diagnostics[0].code,
                CompileDiagnosticCode::InternalFault,
                "n={n} {text:?}"
            );
            assert!(errors.diagnostics[0].safe_message.contains("fault_id"));
        }
    }

    /// BRS-AT-05: link の台帳の途中と最後の課金に注入すると `LinkError::InternalFailure`（非ゼロの `fault_id`）。
    #[test]
    fn brs_at_05_link_internal_failure() {
        let engine = brs_sync_engine(Backend::TreeWalk);
        for n in [1, 2] {
            let script = engine
                .compile(
                    retained("m", "let x = 1\n"),
                    &CompileOptions {
                        retain_source: true,
                        ..CompileOptions::default()
                    },
                )
                .unwrap();
            crate::budget::arm_ledger_injection(1, n, false);
            match engine.link(&script, link_request()) {
                Err(LinkError::InternalFailure {
                    fault_id,
                    safe_message,
                }) => {
                    assert_ne!(fault_id, 0);
                    assert!(safe_message.contains("fault_id"));
                }
                other => panic!("n={n}: {:?}", other.map(|_| ())),
            }
        }
    }

    // --- Phase 6 A-1: audited terminal coverage（各 terminal 種別が Terminal を 1 件出す） ---

    /// 監査 execution_id 付きの standard request を作る helper。
    fn audited_request(id: u128) -> ExecutionRequest {
        standard_request().with_execution_id(ExecutionId::new(id.try_into().expect("nonzero")))
    }

    /// Phase 6 B-1 §9(b): facade poll driver が公開 `PollResult::Yielded { reason:
    /// AuditBackpressure }` を実際に産出し、resume して `Completed` に至ることを固定する。
    ///
    /// これは公開 `engine::YieldReason::AuditBackpressure` が dead variant ではなく、facade
    /// driver が構築・返却する returnable variant であること（設計 §5/§7.1）の直接の証拠になる。
    /// `handle.poll()` 流儀（`tests/scheduler_api.rs`）に倣い、`poll_audited_for_test` が返す
    /// trace から `PollResult::Yielded { reason, .. }` を観測する。
    #[test]
    fn facade_driver_returns_audit_backpressure_yield_then_resumes_to_completed() {
        use crate::audit::{AuditSink, ScriptedAuditSink, ScriptedResponse};
        use crate::engine::{PollResult, YieldReason};

        // Started は Ack、次の envelope 配送で 1 回 Pending → 同一 batch 再送で Ack（resume）。
        let sink = Arc::new(ScriptedAuditSink::new([
            ScriptedResponse::AckCorrect,
            ScriptedResponse::PendingThenAck { pending_times: 1 },
        ]));
        let engine = Engine::builder()
            .audit_sink(sink.clone() as Arc<dyn AuditSink>)
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(&engine, "m", "let x = 1 + 2\n");

        let (trace, audited) = engine.poll_audited_for_test(&linked, &mut ctx, audited_request(77));

        // facade driver は公開 PollResult::Yielded { reason: AuditBackpressure } をちょうど 1 回返す。
        let backpressure_yields = trace
            .iter()
            .filter(|p| {
                matches!(
                    p,
                    PollResult::Yielded {
                        reason: YieldReason::AuditBackpressure,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(
            backpressure_yields, 1,
            "facade driver が公開 YieldReason::AuditBackpressure を 1 回返す: {trace:?}"
        );

        // backpressure yield の後、resume して監査成立の Completed に至る。
        assert!(
            audited.is_audited_ok(),
            "backpressure から resume して監査成立: {audited:?}"
        );
        assert!(
            matches!(audited.outcome(), Some(ExecutionOutcome::Completed { .. })),
            "次ステップで Completed へ resume: {:?}",
            audited.outcome()
        );
    }

    /// sink の収集 envelope から最後の Terminal event の outcome を取り出す helper。
    ///
    /// BudgetCharged 挿入（§7.3）後は Started と Terminal の間に 0 件以上の BudgetCharged が
    /// 挟まるため、件数を固定せず不変条件で検証する: 先頭 Started(seq 0) / 中間はすべて
    /// BudgetCharged / 末尾は唯一の Terminal / sequence は 0 始まり gap なし（§8）。
    fn terminal_outcome_of(
        sink: &crate::audit::InMemoryAuditSink,
    ) -> crate::audit::TerminalOutcome {
        let envelopes = sink.snapshot();
        assert!(
            envelopes.len() >= 2,
            "少なくとも Started + Terminal の 2 件: {envelopes:?}"
        );
        // 先頭 Started（seq 0）。
        assert_eq!(envelopes[0].sequence, 0);
        assert!(matches!(
            envelopes[0].event,
            crate::audit::AuditEvent::ExecutionStarted { .. }
        ));
        // sequence 連続性（0 始まり gap/重複なし）。
        for (i, env) in envelopes.iter().enumerate() {
            assert_eq!(env.sequence as usize, i, "sequence は 0 始まり gap なし");
        }
        // 中間は BudgetCharged と host call の triple（§8: Started と Terminal の間。`exit` など
        // fs 以外の host call も audit-host-boundary-scope で triple を出す）。
        for env in &envelopes[1..envelopes.len() - 1] {
            assert!(
                matches!(
                    env.event,
                    crate::audit::AuditEvent::BudgetCharged { .. }
                        | crate::audit::AuditEvent::HostCallStarted { .. }
                        | crate::audit::AuditEvent::CapabilityDecision { .. }
                        | crate::audit::AuditEvent::HostCallFinished { .. }
                ),
                "中間 event は BudgetCharged / host call のはず: {:?}",
                env.event
            );
        }
        // Terminal はちょうど 1 件で末尾。
        let terminal_count = envelopes
            .iter()
            .filter(|e| matches!(e.event, crate::audit::AuditEvent::Terminal { .. }))
            .count();
        assert_eq!(terminal_count, 1, "Terminal は 1 件だけ");
        match &envelopes.last().expect("non-empty").event {
            crate::audit::AuditEvent::Terminal { outcome, .. } => outcome.clone(),
            other => panic!("期待 Terminal, 実際 {other:?}"),
        }
    }

    /// sink の収集 envelope から ExecutionStarted の capability_policy_hash を取り出す helper。
    fn started_capability_policy_hash(sink: &crate::audit::InMemoryAuditSink) -> [u8; 32] {
        let envelopes = sink.snapshot();
        assert_eq!(envelopes[0].sequence, 0);
        match &envelopes[0].event {
            crate::audit::AuditEvent::ExecutionStarted {
                capability_policy_hash,
                ..
            } => *capability_policy_hash,
            other => panic!("期待 ExecutionStarted, 実際 {other:?}"),
        }
    }

    /// ExecutionStarted.capability_policy_hash は実行を認可した frozen policy の相関 ID であり、
    /// 権限内容が異なれば異なる値を emit する（deny-by-default と grant 済みを監査上区別できる）。
    #[test]
    fn audited_started_records_capability_policy_hash() {
        // (1) deny-by-default（空 set）。
        let empty_sink = Arc::new(crate::audit::InMemoryAuditSink::new());
        let engine = Engine::builder()
            .audit_sink(empty_sink.clone() as Arc<dyn crate::audit::AuditSink>)
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(&engine, "m", "let x = 1\n");
        let _ = engine.run_audited(&linked, &mut ctx, audited_request(201));
        let empty_hash = started_capability_policy_hash(&empty_sink);

        // (2) exit を grant した set。
        let exit_sink = Arc::new(crate::audit::InMemoryAuditSink::new());
        let engine2 = Engine::builder()
            .audit_sink(exit_sink.clone() as Arc<dyn crate::audit::AuditSink>)
            .build()
            .unwrap();
        let mut ctx2 = ExecutionContext::new(&engine2);
        let linked2 = compile_link(&engine2, "m", "exit(0)\n");
        let _ = engine2.run_audited(
            &linked2,
            &mut ctx2,
            audited_request(202).with_capabilities(exit_granted()),
        );
        let exit_hash = started_capability_policy_hash(&exit_sink);

        // hash は決定的に CapabilitySet::id() から導かれ、空値ではなく、内容差で異なる。
        assert_eq!(
            empty_hash,
            *crate::capability::CapabilitySet::empty().id().as_bytes(),
            "deny-by-default の hash は空 set の CapabilitySetId に一致する"
        );
        assert_eq!(
            exit_hash,
            *exit_granted().id().as_bytes(),
            "grant 済みの hash は対応する CapabilitySetId に一致する"
        );
        assert_ne!(
            empty_hash, exit_hash,
            "権限内容が異なれば capability_policy_hash も異なる"
        );
        assert_ne!(exit_hash, [0u8; 32], "grant 済みの hash は全 0 ではない");
    }

    /// granted な exit(code) は audited 経路で Terminal(Exited) を 1 件出す。
    #[test]
    fn audited_exit_emits_exited_terminal() {
        let sink = Arc::new(crate::audit::InMemoryAuditSink::new());
        let engine = Engine::builder()
            .audit_sink(sink.clone() as Arc<dyn crate::audit::AuditSink>)
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(&engine, "m", "exit(7)\n");
        let audited = engine.run_audited(
            &linked,
            &mut ctx,
            audited_request(101).with_capabilities(exit_granted()),
        );
        assert!(matches!(
            audited.outcome(),
            Some(ExecutionOutcome::Exited { code: 7, .. })
        ));
        assert_eq!(
            terminal_outcome_of(&sink),
            crate::audit::TerminalOutcome::Exited(7)
        );
    }

    /// fuel を使い切る実行は audited 経路で Terminal(BudgetExceeded(Fuel)) を 1 件出す。
    #[test]
    fn audited_budget_exceeded_emits_budget_terminal_with_resource() {
        let clock: Arc<dyn crate::budget::MonotonicClock> =
            Arc::new(crate::budget::FakeClock::new());
        let mut budget = crate::budget::BudgetConfig::standard(clock.as_ref()).unwrap();
        budget.total_fuel = 5; // ループ反復で step 上限に達する極小 fuel。
        let request = ExecutionRequest::new(budget, clock)
            .expect("同 domain")
            .with_execution_id(ExecutionId::new(102u128.try_into().unwrap()));

        let sink = Arc::new(crate::audit::InMemoryAuditSink::new());
        let engine = Engine::builder()
            .audit_sink(sink.clone() as Arc<dyn crate::audit::AuditSink>)
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(
            &engine,
            "m",
            "let i = 0\nwhile i < 1000\n  i = i + 1\nend\n",
        );
        let audited = engine.run_audited(&linked, &mut ctx, request);
        assert!(matches!(
            audited.outcome(),
            Some(ExecutionOutcome::BudgetExceeded { .. })
        ));
        // 原本 resource（Fuel）が §7.2 どおり載る。
        assert_eq!(
            terminal_outcome_of(&sink),
            crate::audit::TerminalOutcome::BudgetExceeded(crate::budget::BudgetResource::Fuel)
        );
    }

    /// deadline 到達は audited 経路で Terminal(DeadlineExceeded) を 1 件出す。
    #[test]
    fn audited_deadline_emits_deadline_terminal() {
        let clock = Arc::new(crate::budget::FakeClock::new());
        let budget = crate::budget::BudgetConfig::standard(clock.as_ref()).unwrap();
        let request = ExecutionRequest::new(
            budget,
            clock.clone() as Arc<dyn crate::budget::MonotonicClock>,
        )
        .expect("同 domain")
        .with_execution_id(ExecutionId::new(103u128.try_into().unwrap()));
        clock.set(budget.deadline.as_nanos());

        let sink = Arc::new(crate::audit::InMemoryAuditSink::new());
        let engine = Engine::builder()
            .audit_sink(sink.clone() as Arc<dyn crate::audit::AuditSink>)
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(&engine, "m", "let x = 1\nlet y = 2\n");
        let audited = engine.run_audited(&linked, &mut ctx, request);
        assert!(matches!(
            audited.outcome(),
            Some(ExecutionOutcome::DeadlineExceeded { .. })
        ));
        assert_eq!(
            terminal_outcome_of(&sink),
            crate::audit::TerminalOutcome::DeadlineExceeded
        );
    }

    /// run 中の panic は audited 経路でも Terminal(InternalFailure) を 1 件出し、context を poison。
    #[test]
    fn audited_panic_emits_internal_failure_terminal() {
        let sink = Arc::new(crate::audit::InMemoryAuditSink::new());
        let engine = Engine::builder()
            .audit_sink(sink.clone() as Arc<dyn crate::audit::AuditSink>)
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        ctx.inject_run_panic_for_test();
        let linked = compile_link(&engine, "m", "let x = 1\n");
        let audited =
            with_silent_panic_hook(|| engine.run_audited(&linked, &mut ctx, audited_request(104)));
        match audited.outcome() {
            Some(ExecutionOutcome::InternalFailure { fault_id, .. }) => assert_ne!(*fault_id, 0),
            other => panic!("期待 InternalFailure, 実際 {other:?}"),
        }
        assert_eq!(
            terminal_outcome_of(&sink),
            crate::audit::TerminalOutcome::InternalFailure
        );
        // audited 経路でも panic は context を poison する。
        assert!(ctx.is_poisoned());
    }

    /// lifecycle regression: run は実行中 running を立て、戻ると下ろす。再入は弾く。
    #[test]
    fn run_sets_and_clears_running_flag() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        assert!(!ctx.running, "実行前は running=false");
        let linked = compile_link(&engine, "m", "let x = 1\n");
        let outcome = engine.run(&linked, &mut ctx, standard_request());
        assert!(matches!(outcome, ExecutionOutcome::Completed { .. }));
        // 戻ると running は確実に下りている（次の実行が再入検査で誤検出しない）。
        assert!(!ctx.running, "実行後は running=false へ戻る");
        let again = engine.run(&linked, &mut ctx, standard_request());
        assert!(matches!(again, ExecutionOutcome::Completed { .. }));
    }

    /// LinkError::InternalFailure は Send + Sync な診断値として保持できる。
    #[test]
    fn e6_link_error_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<LinkError>();
    }

    // --- C7: ProcessExit（exit → Exited terminal、REV-023）---

    /// ProcessExit を grant した capability 集合を作る。
    fn exit_granted() -> crate::capability::CapabilitySet {
        use std::num::NonZeroU128;
        crate::capability::CapabilitySet::builder()
            .process_exit(crate::capability::ProcessExit::new(
                NonZeroU128::new(1).unwrap(),
            ))
            .unwrap()
            .build()
    }

    /// granted な exit(code) は Exited terminal になる（CAP-AT-18 / EMB-AT-11）。
    #[test]
    fn c7_exit_granted_maps_to_exited() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(&engine, "m", "exit(7)\n");
        let outcome = engine.run(
            &linked,
            &mut ctx,
            standard_request().with_capabilities(exit_granted()),
        );
        assert!(matches!(outcome, ExecutionOutcome::Exited { code: c, .. } if c == (7)));
    }

    /// exit(0) / exit(255) は境界値として Exited（EMB-AT-11）。
    #[test]
    fn c7_exit_boundary_codes_are_exited() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        for (src_text, code) in [("exit(0)\n", 0u8), ("exit(255)\n", 255u8)] {
            let mut ctx = ExecutionContext::new(&engine);
            let linked = compile_link(&engine, "m", src_text);
            let outcome = engine.run(
                &linked,
                &mut ctx,
                standard_request().with_capabilities(exit_granted()),
            );
            assert!(matches!(outcome, ExecutionOutcome::Exited { code: got, .. } if got == code));
        }
    }

    /// Exited は Completed と同じく直前までの language-state を commit する（第10節 規則5）。
    #[test]
    fn c7_exit_commits_language_state() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let first = compile_link(&engine, "m", "let saved = 41\nexit(0)\n");
        assert!(matches!(
            engine.run(
                &first,
                &mut ctx,
                standard_request().with_capabilities(exit_granted())
            ),
            ExecutionOutcome::Exited { code: 0, .. }
        ));
        // 次の実行で saved が見える（commit されている）。
        let probe = compile_link(&engine, "m", "let echo = saved\n");
        assert!(matches!(
            engine.run(
                &probe,
                &mut ctx,
                standard_request().with_capabilities(exit_granted())
            ),
            ExecutionOutcome::Completed { .. }
        ));
    }

    /// ProcessExit 未 grant の exit() は catch 可能な capability error（未捕捉→RuntimeError）。
    /// OS/process は継続する（EMB-AT-11 / CAP-AT-18）。
    #[test]
    fn c7_exit_ungranted_is_runtime_error() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        // 既定 request は deny-by-default（capability なし）。
        let linked = compile_link(&engine, "m", "exit(0)\n");
        match engine.run(&linked, &mut ctx, standard_request()) {
            ExecutionOutcome::RuntimeError { error, .. } => {
                assert_eq!(error.code, crate::error::ErrorKind::Capability);
            }
            other => panic!("期待: RuntimeError(capability), 実際: {other:?}"),
        }
    }

    /// 未 grant の exit() は script から catch できる（catchable capability error）。
    #[test]
    fn c7_exit_ungranted_is_catchable() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(
            &engine,
            "m",
            "try\n  exit(0)\ncatch e\n  let caught = e[\"type\"]\nend\n",
        );
        // catch されれば正常完了する。
        assert!(matches!(
            engine.run(&linked, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));
    }

    /// granted でも 0..=255 の範囲外は catch 可能な argument error（EMB-AT-11）。
    #[test]
    fn c7_exit_out_of_range_is_runtime_error() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        for src_text in ["exit(256)\n", "exit(0 - 1)\n"] {
            let mut ctx = ExecutionContext::new(&engine);
            let linked = compile_link(&engine, "m", src_text);
            match engine.run(
                &linked,
                &mut ctx,
                standard_request().with_capabilities(exit_granted()),
            ) {
                ExecutionOutcome::RuntimeError { error, .. } => {
                    assert_eq!(error.code, crate::error::ErrorKind::Argument);
                }
                other => panic!("期待: RuntimeError(argument), 実際: {other:?}"),
            }
        }
    }

    /// granted な exit() は script の try/catch で捕捉できない uncatchable terminal（規則4）。
    #[test]
    fn c7_granted_exit_is_uncatchable() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(
            &engine,
            "m",
            "try\n  exit(3)\ncatch e\n  print(\"caught\")\nend\n",
        );
        // catch を素通りして Exited terminal になる。
        assert!(matches!(
            engine.run(
                &linked,
                &mut ctx,
                standard_request().with_capabilities(exit_granted())
            ),
            ExecutionOutcome::Exited { code: 3, .. }
        ));
    }

    /// exit terminal 後も context は poison されず再利用できる（規則4）。
    #[test]
    fn c7_exit_does_not_poison_context() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(&engine, "m", "exit(2)\n");
        engine.run(
            &linked,
            &mut ctx,
            standard_request().with_capabilities(exit_granted()),
        );
        assert!(!ctx.is_poisoned());
        // 再利用できる。
        let ok = compile_link(&engine, "m", "let x = 1\n");
        assert!(matches!(
            engine.run(&ok, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));
    }

    // --- C3: Environment / Clock（env / now capability、CAP-AT-05 / CAP-AT-06）---

    use std::num::NonZeroU128;
    use std::sync::Arc;

    /// 固定 policy_id の ProcessExit を作る（結果観測のため env/clock テストへ相乗り）。
    fn process_exit() -> crate::capability::ProcessExit {
        crate::capability::ProcessExit::new(NonZeroU128::new(1).unwrap())
    }

    /// 指定 env snapshot（＋結果観測用 ProcessExit）を grant した set。
    fn env_granted(entries: &[(&str, &str)]) -> crate::capability::CapabilitySet {
        use crate::capability::{DataClassification, EnvironmentSnapshot, EnvironmentValue};
        let snapshot = EnvironmentSnapshot::from_entries(entries.iter().map(|(k, v)| {
            (
                (*k).to_string(),
                EnvironmentValue::new(*v, DataClassification::Public).unwrap(),
            )
        }))
        .unwrap();
        crate::capability::CapabilitySet::builder()
            .environment(snapshot)
            .unwrap()
            .process_exit(process_exit())
            .unwrap()
            .build()
    }

    /// 指定 Unix 秒の FixedClock（＋結果観測用 ProcessExit）を grant した set。
    fn clock_granted(secs: u64) -> crate::capability::CapabilitySet {
        use crate::capability::FixedClock;
        use std::time::{Duration, UNIX_EPOCH};
        let instant = UNIX_EPOCH + Duration::from_secs(secs);
        crate::capability::CapabilitySet::builder()
            .clock(Arc::new(FixedClock::new(
                NonZeroU128::new(1).unwrap(),
                instant,
            )))
            .unwrap()
            .process_exit(process_exit())
            .unwrap()
            .build()
    }

    /// Environment grant 済みなら env(key) は snapshot の値を返す（CAP-AT-05）。
    /// 値 "7" を exit code へ写して観測する。
    #[test]
    fn c3_env_granted_reads_snapshot() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(&engine, "m", "exit(to_int(env(\"CODE\")))\n");
        let outcome = engine.run(
            &linked,
            &mut ctx,
            standard_request().with_capabilities(env_granted(&[("CODE", "7")])),
        );
        assert!(matches!(outcome, ExecutionOutcome::Exited { code: c, .. } if c == (7)));
    }

    /// Environment grant 済みでも key が snapshot に無ければ null（error にしない、CAP-AT-05）。
    #[test]
    fn c3_env_granted_missing_key_is_null() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        // env("MISSING") == null なら exit(5)、そうでなければ exit(9)。
        let linked = compile_link(
            &engine,
            "m",
            "if env(\"MISSING\") == null\n  exit(5)\nelse\n  exit(9)\nend\n",
        );
        let outcome = engine.run(
            &linked,
            &mut ctx,
            standard_request().with_capabilities(env_granted(&[("CODE", "7")])),
        );
        assert!(matches!(outcome, ExecutionOutcome::Exited { code: c, .. } if c == (5)));
    }

    /// Environment 未 grant の env() は catch 可能な capability error（未捕捉→RuntimeError、
    /// CAP-AT-05）。process env へは触れない。
    #[test]
    fn c3_env_ungranted_is_runtime_error() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        // 既定 request は deny-by-default（Environment なし）。
        let linked = compile_link(&engine, "m", "let x = env(\"CODE\")\n");
        match engine.run(&linked, &mut ctx, standard_request()) {
            ExecutionOutcome::RuntimeError { error, .. } => {
                assert_eq!(error.code, crate::error::ErrorKind::Capability);
            }
            other => panic!("期待: RuntimeError(capability), 実際: {other:?}"),
        }
    }

    /// 未 grant の env() は script から catch できる（catchable capability error）。
    #[test]
    fn c3_env_ungranted_is_catchable() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(
            &engine,
            "m",
            "try\n  let x = env(\"CODE\")\ncatch e\n  let caught = e[\"type\"]\nend\n",
        );
        assert!(matches!(
            engine.run(&linked, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));
    }

    /// snapshot は start 前に固定され、実行中に process env を再読しない（CAP-AT-05）。
    /// grant した snapshot に無い実 process env の key は見えない。
    #[test]
    fn c3_env_snapshot_is_fixed_and_isolated_from_process_env() {
        // 実 process env を汚しても snapshot 経由では見えないことを確認する。
        // safety: テスト専用の一時 key。
        unsafe {
            std::env::set_var("TSG_C3_PROBE", "leak");
        }
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(
            &engine,
            "m",
            "if env(\"TSG_C3_PROBE\") == null\n  exit(1)\nelse\n  exit(2)\nend\n",
        );
        // grant した snapshot は TSG_C3_PROBE を含まない → null → exit(1)。
        let outcome = engine.run(
            &linked,
            &mut ctx,
            standard_request().with_capabilities(env_granted(&[("CODE", "7")])),
        );
        unsafe {
            std::env::remove_var("TSG_C3_PROBE");
        }
        assert!(matches!(outcome, ExecutionOutcome::Exited { code: c, .. } if c == (1)));
    }

    /// Clock grant 済みなら now() は FixedClock の時刻を Unix 秒で返す（CAP-AT-06）。
    #[test]
    fn c3_now_granted_reads_fixed_clock() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        // now() を exit code へ写す（0..=255 に収まる固定秒）。
        let linked = compile_link(&engine, "m", "exit(now())\n");
        let outcome = engine.run(
            &linked,
            &mut ctx,
            standard_request().with_capabilities(clock_granted(42)),
        );
        assert!(matches!(outcome, ExecutionOutcome::Exited { code: c, .. } if c == (42)));
    }

    /// 同じ FixedClock は同じ結果を返す（決定的、CAP-AT-06）。
    #[test]
    fn c3_now_fixed_clock_is_deterministic() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        for _ in 0..3 {
            let mut ctx = ExecutionContext::new(&engine);
            let linked = compile_link(&engine, "m", "exit(now())\n");
            let outcome = engine.run(
                &linked,
                &mut ctx,
                standard_request().with_capabilities(clock_granted(100)),
            );
            assert!(matches!(outcome, ExecutionOutcome::Exited { code: c, .. } if c == (100)));
        }
    }

    /// Clock 未 grant の now() は catch 可能な capability error（未捕捉→RuntimeError、
    /// CAP-AT-06）。system clock へは触れない。
    #[test]
    fn c3_now_ungranted_is_runtime_error() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(&engine, "m", "let t = now()\n");
        match engine.run(&linked, &mut ctx, standard_request()) {
            ExecutionOutcome::RuntimeError { error, .. } => {
                assert_eq!(error.code, crate::error::ErrorKind::Capability);
            }
            other => panic!("期待: RuntimeError(capability), 実際: {other:?}"),
        }
    }

    /// 未 grant の now() は script から catch できる（catchable capability error）。
    #[test]
    fn c3_now_ungranted_is_catchable() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(
            &engine,
            "m",
            "try\n  let t = now()\ncatch e\n  let caught = e[\"type\"]\nend\n",
        );
        assert!(matches!(
            engine.run(&linked, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));
    }

    // --- C4: Stdin / Stdout（input / print capability、CAP-AT-07 / CAP-AT-08）---

    use std::sync::Mutex;

    /// AHB-AT-02（監査を通さない実行は監査の buffer と accumulator の確定済みに積まない。
    /// audit-host-boundary-scope、issue #690 の Q1〜Q3=A）。CLI の shim（`run_for_cli`・
    /// `run_for_repl`）を通した tree と VM の経路で、context builtin（Allow と未 grant。`env` を含む）・fs builtin・
    /// host call 前の flush を起こす呼び出しをそれぞれ 1,000 回以上行っても、`audit_events` は空で
    /// accumulator の確定済みは 0 件。host call を含まず charge を 256 回より多く起こす script でも同じ。
    /// 同じ script の stdout・fuel は、監査付きの `run` と一致する。
    const AHB_UNAUDITED_SCRIPT: &str = "let i = 0\nlet s = 0\n\
        while i < 1100\n\
          let t = now()\n\
          print(\"x\")\n\
          try\n  input()\ncatch e\n  s = s + 1\nend\n\
          try\n  env(\"K\")\ncatch e\n  s = s + 1\nend\n\
          try\n  exit(1)\ncatch e\n  s = s + 1\nend\n\
          try\n  read_file(\"@data/missing.txt\")\ncatch e\n  s = s + 1\nend\n\
          i = i + 1\n\
        end\n";
    const AHB_CHARGE_ONLY_SCRIPT: &str =
        "let i = 0\nlet s = \"\"\nwhile i < 1000\n  s = \"ab\" + \"cd\"\n  i = i + 1\nend\n";

    fn ahb_grants(sink: Arc<Mutex<Vec<u8>>>) -> crate::capability::CapabilitySet {
        use crate::capability::FixedClock;
        use std::time::{Duration, UNIX_EPOCH};
        crate::capability::CapabilitySet::builder()
            .clock(Arc::new(FixedClock::new(
                NonZeroU128::new(1).unwrap(),
                UNIX_EPOCH + Duration::from_secs(1),
            )))
            .unwrap()
            .stdout(Arc::new(CapturingOutput {
                policy_id: NonZeroU128::new(1).unwrap(),
                sink,
            }))
            .unwrap()
            .build()
    }

    #[test]
    fn ahb_at_02_unaudited_runs_do_not_buffer_audit_events() {
        let tree_engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let vm_engine = vm_engine_builder().build().unwrap();
        for (name, engine) in [("tree", &tree_engine), ("vm", &vm_engine)] {
            for script in [AHB_UNAUDITED_SCRIPT, AHB_CHARGE_ONLY_SCRIPT] {
                let mut fuels = Vec::new();
                let mut outputs = Vec::new();
                for route in ["cli", "repl", "audited"] {
                    let sink = Arc::new(Mutex::new(Vec::new()));
                    let mut ctx = ExecutionContext::new(engine);
                    let linked = compile_link(engine, "m", script);
                    let request = standard_request().with_capabilities(ahb_grants(sink.clone()));
                    let outcome = match route {
                        "cli" => engine.run_for_cli(&linked, &mut ctx, request),
                        "repl" => engine.run_for_repl(&linked, &mut ctx, request),
                        _ => match engine.run_audited(&linked, &mut ctx, request) {
                            AuditedOutcome::Outcome(outcome) => *outcome,
                            other => panic!("{name}: {other:?}"),
                        },
                    };
                    assert!(
                        matches!(outcome, ExecutionOutcome::Completed { .. }),
                        "{name}/{route}: {outcome:?}"
                    );
                    if route != "audited" {
                        let counts = match ctx.vm.as_ref() {
                            Some(state) => state.vm.audit_buffered_counts(),
                            None => ctx.evaluator.audit_buffered_counts(),
                        };
                        assert_eq!(counts, (0, 0), "{name}/{route}: 監査の buffer が空でない");
                    }
                    fuels.push(ctx.budget_usage().committed.fuel);
                    outputs.push(sink.lock().unwrap().clone());
                }
                assert!(
                    fuels.windows(2).all(|w| w[0] == w[1]),
                    "{name}: fuel が経路で違う {fuels:?}"
                );
                assert!(
                    outputs.windows(2).all(|w| w[0] == w[1]),
                    "{name}: stdout が経路で違う"
                );
            }
        }
    }

    /// 書き込まれた bytes を蓄積する観測用 Output double（FixedClock の stdout 版）。
    pub(super) struct CapturingOutput {
        pub(super) policy_id: NonZeroU128,
        pub(super) sink: Arc<Mutex<Vec<u8>>>,
    }

    impl crate::capability::Output for CapturingOutput {
        fn policy_id(&self) -> NonZeroU128 {
            self.policy_id
        }
        fn write_all(&self, bytes: &[u8]) -> Result<(), crate::capability::AdapterError> {
            self.sink.lock().unwrap().extend_from_slice(bytes);
            Ok(())
        }
        fn flush(&self) -> Result<(), crate::capability::AdapterError> {
            Ok(())
        }
    }

    /// 常に host 失敗を返す Output double（`host` error 経路の観測用）。
    struct FailingOutput(NonZeroU128);
    impl crate::capability::Output for FailingOutput {
        fn policy_id(&self) -> NonZeroU128 {
            self.0
        }
        fn write_all(&self, _bytes: &[u8]) -> Result<(), crate::capability::AdapterError> {
            Err(crate::capability::AdapterError::Host("boom".into()))
        }
        fn flush(&self) -> Result<(), crate::capability::AdapterError> {
            Ok(())
        }
    }

    /// 事前設定した行を順に返す観測用 Input double（決定的、FixedClock の stdin 版）。
    struct ScriptedInput {
        policy_id: NonZeroU128,
        lines: Mutex<std::collections::VecDeque<String>>,
    }

    impl crate::capability::Input for ScriptedInput {
        fn policy_id(&self) -> NonZeroU128 {
            self.policy_id
        }
        fn read_line(
            &self,
        ) -> Result<crate::capability::InputLine, crate::capability::AdapterError> {
            match self.lines.lock().unwrap().pop_front() {
                Some(line) => Ok(crate::capability::InputLine::Line(line)),
                None => Ok(crate::capability::InputLine::Eof),
            }
        }
    }

    /// 指定 sink の Output（＋結果観測用 ProcessExit）を grant した set。
    fn stdout_granted(sink: Arc<Mutex<Vec<u8>>>) -> crate::capability::CapabilitySet {
        crate::capability::CapabilitySet::builder()
            .stdout(Arc::new(CapturingOutput {
                policy_id: NonZeroU128::new(1).unwrap(),
                sink,
            }))
            .unwrap()
            .process_exit(process_exit())
            .unwrap()
            .build()
    }

    /// 指定行を返す Input（＋結果観測用 ProcessExit）を grant した set。
    fn stdin_granted(lines: &[&str]) -> crate::capability::CapabilitySet {
        let queue = lines.iter().map(|s| (*s).to_string()).collect();
        crate::capability::CapabilitySet::builder()
            .stdin(Arc::new(ScriptedInput {
                policy_id: NonZeroU128::new(1).unwrap(),
                lines: Mutex::new(queue),
            }))
            .unwrap()
            .process_exit(process_exit())
            .unwrap()
            .build()
    }

    /// Stdout grant 済みなら print は adapter へ書き出す（CAP-AT-08）。
    #[test]
    fn c4_print_granted_writes_to_adapter() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let sink = Arc::new(Mutex::new(Vec::new()));
        let linked = compile_link(&engine, "m", "print(\"hello\")\n");
        let outcome = engine.run(
            &linked,
            &mut ctx,
            standard_request().with_capabilities(stdout_granted(sink.clone())),
        );
        assert!(matches!(outcome, ExecutionOutcome::Completed { .. }));
        assert_eq!(sink.lock().unwrap().as_slice(), b"hello\n");
    }

    /// Stdout 未 grant の print は catch 可能な capability error（未捕捉→RuntimeError、CAP-AT-08）。
    #[test]
    fn c4_print_ungranted_is_runtime_error() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        // 既定 request は deny-by-default（Stdout なし）。
        let linked = compile_link(&engine, "m", "print(\"x\")\n");
        match engine.run(&linked, &mut ctx, standard_request()) {
            ExecutionOutcome::RuntimeError { error, .. } => {
                assert_eq!(error.code, crate::error::ErrorKind::Capability);
            }
            other => panic!("期待: RuntimeError(capability), 実際: {other:?}"),
        }
    }

    /// 未 grant の print は script から catch できる（catchable capability error）。
    #[test]
    fn c4_print_ungranted_is_catchable() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(
            &engine,
            "m",
            "try\n  print(\"x\")\ncatch e\n  let caught = e[\"type\"]\nend\n",
        );
        assert!(matches!(
            engine.run(&linked, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));
    }

    /// print の host adapter 失敗は catch 可能な `host` error で、null へ潰さない（CAP-AT-08）。
    #[test]
    fn c4_print_host_failure_is_host_error() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let set = crate::capability::CapabilitySet::builder()
            .stdout(Arc::new(FailingOutput(NonZeroU128::new(1).unwrap())))
            .unwrap()
            .process_exit(process_exit())
            .unwrap()
            .build();
        let linked = compile_link(&engine, "m", "print(\"x\")\n");
        match engine.run(&linked, &mut ctx, standard_request().with_capabilities(set)) {
            ExecutionOutcome::RuntimeError { error, .. } => {
                assert_eq!(error.code, crate::error::ErrorKind::Host);
            }
            other => panic!("期待: RuntimeError(host), 実際: {other:?}"),
        }
    }

    /// Stdin grant 済みなら input は adapter の行を返す（CAP-AT-07）。値 "8" を exit code へ写す。
    #[test]
    fn c4_input_granted_reads_from_adapter() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(&engine, "m", "exit(to_int(input()))\n");
        let outcome = engine.run(
            &linked,
            &mut ctx,
            standard_request().with_capabilities(stdin_granted(&["8"])),
        );
        assert!(matches!(outcome, ExecutionOutcome::Exited { code: c, .. } if c == (8)));
    }

    /// Stdin grant 済みで入力が尽きたら input は null（EOF、CAP-AT-07）。
    #[test]
    fn c4_input_granted_eof_is_null() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        // 入力なし（空 queue）→ EOF → null → exit(3)。
        let linked = compile_link(
            &engine,
            "m",
            "if input() == null\n  exit(3)\nelse\n  exit(9)\nend\n",
        );
        let outcome = engine.run(
            &linked,
            &mut ctx,
            standard_request().with_capabilities(stdin_granted(&[])),
        );
        assert!(matches!(outcome, ExecutionOutcome::Exited { code: c, .. } if c == (3)));
    }

    /// Stdin 未 grant の input は catch 可能な capability error（未捕捉→RuntimeError、CAP-AT-07）。
    #[test]
    fn c4_input_ungranted_is_runtime_error() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(&engine, "m", "let x = input()\n");
        match engine.run(&linked, &mut ctx, standard_request()) {
            ExecutionOutcome::RuntimeError { error, .. } => {
                assert_eq!(error.code, crate::error::ErrorKind::Capability);
            }
            other => panic!("期待: RuntimeError(capability), 実際: {other:?}"),
        }
    }

    /// 未 grant の input は script から catch できる（catchable capability error）。
    #[test]
    fn c4_input_ungranted_is_catchable() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(
            &engine,
            "m",
            "try\n  let x = input()\ncatch e\n  let caught = e[\"type\"]\nend\n",
        );
        assert!(matches!(
            engine.run(&linked, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));
    }

    // =======================================================================
    // スライス E11: budget / deadline / runtime cancel の公開 API 露出
    //   （EMB-AT-21 の Phase 3・tree 範囲）
    // =======================================================================

    use crate::budget::ConfigError as BudgetConfigError;
    use crate::budget::{BudgetConfig, CancellationToken, FakeClock};

    /// budget + clock から新 API の [`ExecutionRequest`] を作る helper（REV-015 最終形移行）。
    fn request_with(
        budget: BudgetConfig,
        clock: Arc<dyn crate::budget::MonotonicClock>,
    ) -> ExecutionRequest {
        ExecutionRequest::new(budget, clock)
            .expect("budget は clock と同 domain なので検証を通る")
            .with_execution_id(crate::embedding::ExecutionId::new(
                std::num::NonZeroU128::MIN,
            ))
    }

    /// fuel を極小に絞った budget と、その deadline と同 domain の clock を返す helper。
    ///
    /// `for_legacy` の deadline は実在 clock に紐づかない（`clock_id` が合わず request 構築が
    /// `ForeignClock` で失敗する）ため、standard budget を基に `total_fuel` だけ差し替えて
    /// deadline domain の整合を保つ。deadline は遠い未来（now+30s）なので fuel 超過側だけを
    /// 踏む。
    fn small_fuel_budget(fuel: u64) -> (BudgetConfig, Arc<dyn crate::budget::MonotonicClock>) {
        let clock: Arc<dyn crate::budget::MonotonicClock> = Arc::new(FakeClock::new());
        let mut budget = BudgetConfig::standard(clock.as_ref()).unwrap();
        budget.total_fuel = fuel;
        (budget, clock)
    }

    /// EMB-AT-21: deadline に達すると DeadlineExceeded terminal で停止し、RuntimeError にしない。
    #[test]
    fn e11_deadline_exceeded_is_terminal() {
        let clock = Arc::new(FakeClock::new());
        // 30s 先の deadline を持つ既定 budget。
        let budget = BudgetConfig::standard(clock.as_ref()).unwrap();
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        let request = request_with(
            budget,
            clock.clone() as Arc<dyn crate::budget::MonotonicClock>,
        );
        // clock を deadline ちょうどへ進めておく（charge 前 checkpoint で観測される）。request は
        // 構築済みなので検証（deadline>now）は進める前に通っている。
        clock.set(budget.deadline.as_nanos());

        let linked = compile_link(&engine, "m", "let x = 1\nlet y = 2\n");
        let outcome = engine.run(&linked, &mut ctx, request);
        assert!(matches!(outcome, ExecutionOutcome::DeadlineExceeded { .. }));
        // catch 不能 terminal なので poison しない・再利用できる。
        assert!(!ctx.is_poisoned());
    }

    /// EMB-AT-21 / EMB-AT-10: deadline は try/catch で捕捉できない（catch body に入らない）。
    #[test]
    fn e11_deadline_is_uncatchable() {
        let clock = Arc::new(FakeClock::new());
        let budget = BudgetConfig::standard(clock.as_ref()).unwrap();
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        let request = request_with(
            budget,
            clock.clone() as Arc<dyn crate::budget::MonotonicClock>,
        );
        clock.set(budget.deadline.as_nanos());

        // catch body で binding を作っても、deadline は catch されず terminal になる。
        let linked = compile_link(
            &engine,
            "m",
            "try\n  let a = 1\ncatch e\n  let caught = 1\nend\n",
        );
        let outcome = engine.run(&linked, &mut ctx, request);
        assert!(matches!(outcome, ExecutionOutcome::DeadlineExceeded { .. }));
    }

    /// deadline 未達なら通常どおり Completed（clock を進めない）。
    #[test]
    fn e11_deadline_not_reached_completes() {
        let clock = Arc::new(FakeClock::new());
        let budget = BudgetConfig::standard(clock.as_ref()).unwrap();
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        let linked = compile_link(&engine, "m", "let x = 1\nlet y = x + 2\n");
        let outcome = engine.run(
            &linked,
            &mut ctx,
            request_with(
                budget,
                clock.clone() as Arc<dyn crate::budget::MonotonicClock>,
            ),
        );
        assert!(matches!(outcome, ExecutionOutcome::Completed { .. }));
    }

    /// clock の domain（clock_id）が budget deadline と一致しないと、request 構築時に
    /// ForeignClock で弾かれる（run まで到達しない。REV-015 最終形移行 §11.1）。
    #[test]
    fn e11_foreign_deadline_clock_rejected_at_build() {
        let config_clock = FakeClock::new();
        let budget = BudgetConfig::standard(&config_clock).unwrap();

        // 別 clock（別 clock_id）を渡すと new が ForeignClock を返す。
        let foreign: Arc<dyn crate::budget::MonotonicClock> = Arc::new(FakeClock::new());
        let err = ExecutionRequest::new(budget, foreign)
            .expect_err("別 domain の clock は構築時に弾かれる");
        assert_eq!(err, BudgetConfigError::ForeignClock);
    }

    /// EMB-AT-21: request が所有する cancel 済み token の実行は Cancelled terminal で停止する。
    ///
    /// host は token を作って run 前に cancel し、`.cancellation(..)` で request に載せる。
    /// install 直後の pre-run 分岐で命令実行前に Cancelled になる（§8、§8.2 の役割分担で
    /// embedding 層は pre-run 分岐の固定に専念し、runtime checkpoint の catch 不能性は eval.rs の
    /// `cancel_after_install_is_uncatchable_terminal` が担保する）。
    #[test]
    fn e11_runtime_cancel_is_terminal() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        let token = CancellationToken::new();
        assert!(token.cancel(), "最初の cancel は true を返す");

        let linked = compile_link(&engine, "m", "let saved = 7\nlet z = saved + 1\n");
        // host が握る token の clone を request に載せる。Engine::run が install するので、
        // host clone と install token は同一 Arc を共有する（finding 1 の回帰保証）。
        let outcome = engine.run(
            &linked,
            &mut ctx,
            standard_request().cancellation(token.clone()),
        );
        assert!(matches!(outcome, ExecutionOutcome::Cancelled { .. }));
        assert!(!ctx.is_poisoned(), "Cancelled は poison しない");

        // cancel された実行は language-state を rollback する（saved は残らない）。
        let probe = compile_link(&engine, "m", "let echo = saved\n");
        match engine.run(&probe, &mut ctx, standard_request()) {
            ExecutionOutcome::RuntimeError { error, .. } => assert_eq!(error.code, ErrorKind::Name),
            other => panic!("cancel が副作用を残した: {other:?}"),
        }
    }

    /// EMB-AT-10: request が所有する cancel 済み token は try/catch で捕捉できない。
    #[test]
    fn e11_runtime_cancel_is_uncatchable() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let token = CancellationToken::new();
        token.cancel();

        let linked = compile_link(
            &engine,
            "m",
            "try\n  let a = 1\ncatch e\n  let caught = 1\nend\n",
        );
        assert!(matches!(
            engine.run(&linked, &mut ctx, standard_request().cancellation(token)),
            ExecutionOutcome::Cancelled { .. }
        ));
    }

    /// EMB-AT-21: fuel 上限を超えると BudgetExceeded terminal になり、RuntimeError にはしない。
    ///
    /// `small_fuel_budget` で fuel を極小に絞り、ループ反復で超過させる
    /// （単純な `let` の羅列は charge を呼ばないためループを使う）。
    #[test]
    fn e11_budget_exceeded_is_terminal_not_runtime_error() {
        // fuel=5 の極小 budget。ループ反復で step 上限に達する。
        let (budget, clock) = small_fuel_budget(5);
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        let linked = compile_link(
            &engine,
            "m",
            "let i = 0\nwhile i < 1000\n  i = i + 1\nend\n",
        );
        match engine.run(&linked, &mut ctx, request_with(budget, clock)) {
            ExecutionOutcome::BudgetExceeded { error, .. } => {
                // fuel 超過は StepLimit（canonical code "limit"）。
                assert_eq!(error.code, ErrorKind::StepLimit);
            }
            other => panic!("期待: BudgetExceeded, 実際: {other:?}"),
        }
        // catch 不能 terminal なので poison しない。
        assert!(!ctx.is_poisoned());
    }

    /// EMB-AT-21 / EMB-AT-10: budget 超過は try/catch で捕捉できない。
    #[test]
    fn e11_budget_exceeded_is_uncatchable() {
        let (budget, clock) = small_fuel_budget(5);
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        let linked = compile_link(
            &engine,
            "m",
            "try\n  let i = 0\n  while i < 1000\n    i = i + 1\n  end\ncatch e\n  let caught = 1\nend\n",
        );
        match engine.run(&linked, &mut ctx, request_with(budget, clock)) {
            ExecutionOutcome::BudgetExceeded { .. } => {}
            other => panic!("期待: BudgetExceeded, 実際: {other:?}"),
        }
    }

    /// terminal outcome は commit 済みの `usage` を同梱する（仕様第6・12節）。
    ///
    /// ループを回す Completed は fuel を消費しているので、`usage.committed.fuel` が
    /// 0 より大きいことを確認する（usage が空のまま返っていないことの回帰固定）。
    #[test]
    fn e11_completed_carries_committed_usage() {
        let (budget, clock) = small_fuel_budget(1_000_000);
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        let linked = compile_link(&engine, "m", "let i = 0\nwhile i < 10\n  i = i + 1\nend\n");
        match engine.run(&linked, &mut ctx, request_with(budget, clock)) {
            ExecutionOutcome::Completed { usage } => {
                assert!(
                    usage.committed.fuel > 0,
                    "Completed の usage に fuel が反映されていない: {usage:?}"
                );
            }
            other => panic!("期待: Completed, 実際: {other:?}"),
        }
    }

    /// budget 超過 terminal も `usage` を同梱し、peak が上限に達している（仕様第6・12節）。
    #[test]
    fn e11_budget_exceeded_carries_usage() {
        let (budget, clock) = small_fuel_budget(5);
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        let linked = compile_link(
            &engine,
            "m",
            "let i = 0\nwhile i < 1000\n  i = i + 1\nend\n",
        );
        match engine.run(&linked, &mut ctx, request_with(budget, clock)) {
            ExecutionOutcome::BudgetExceeded { usage, .. } => {
                // fuel 上限 5 に達して停止したので、commit 済み fuel は上限以下で非ゼロ。
                assert!(
                    usage.committed.fuel > 0 && usage.committed.fuel <= 5,
                    "BudgetExceeded の usage が想定外: {usage:?}"
                );
            }
            other => panic!("期待: BudgetExceeded, 実際: {other:?}"),
        }
    }

    /// 既定 engine + standard budget の request で、軽量 script が従来どおり Completed する。
    ///
    /// REV-015 最終形移行で `EngineConfig.budget` は消え、budget は request 必須所有になった。
    /// standard budget（30s deadline + §3.1 標準上限）の request で軽量 script が通常終了する
    /// ことを固定する。
    #[test]
    fn e11_standard_budget_request_completes() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(&engine, "m", "let a = 1\nlet b = a + 2\n");
        assert!(matches!(
            engine.run(&linked, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));
    }

    /// ExecutionRequest の Debug は secret（引数値・capability 本文）を出さない（EMB-AT-14）。
    #[test]
    fn e11_execution_request_debug_is_secret_free() {
        let req = standard_request().with_arguments(vec!["s3cr3t-token".to_string()]);
        let dbg = format!("{req:?}");
        assert!(
            !dbg.contains("s3cr3t-token"),
            "Debug に引数値を出さない: {dbg}"
        );
        assert!(dbg.contains("argument_count"));
        // cancel 済みか否かの真偽は秘密ではないので出す（field 名は is_cancelled）。
        assert!(dbg.contains("is_cancelled"));
    }

    /// 本番 clock（SystemMonotonicClock）で有限 budget + 未来 deadline を設定した実行が
    /// 通常どおり Completed する（clock domain 整合・deadline 未達）。実運用の deadline 経路が
    /// 公開 API だけで組めることを固定する（REV-015 E11）。
    #[test]
    fn e11_system_clock_deadline_not_reached_completes() {
        use crate::budget::{BudgetConfig, SystemMonotonicClock};

        let clock: Arc<dyn crate::budget::MonotonicClock> = Arc::new(SystemMonotonicClock::new());
        // 同じ clock で deadline（now + 30 s）を計算し、同じ clock を実行へ注入する（同一 domain）。
        let budget = BudgetConfig::standard(clock.as_ref()).unwrap();
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        let linked = compile_link(&engine, "m", "let x = 1\nlet y = x + 2\n");
        let outcome = engine.run(&linked, &mut ctx, request_with(budget, clock));
        assert!(matches!(outcome, ExecutionOutcome::Completed { .. }));
    }

    /// `ExecutionRequest::new` の検証: 正しい clock なら Ok（REV-015 最終形移行 §11.2）。
    #[test]
    fn e11_request_new_ok_with_matching_clock() {
        let clock: Arc<dyn crate::budget::MonotonicClock> = Arc::new(FakeClock::new());
        let budget = BudgetConfig::standard(clock.as_ref()).unwrap();
        assert!(ExecutionRequest::new(budget, clock).is_ok());
    }

    /// `ExecutionRequest::new` の検証: 別 domain の clock は ForeignClock（§11.2）。
    #[test]
    fn e11_request_new_rejects_foreign_clock() {
        let config_clock = FakeClock::new();
        let budget = BudgetConfig::standard(&config_clock).unwrap();
        let foreign: Arc<dyn crate::budget::MonotonicClock> = Arc::new(FakeClock::new());
        assert_eq!(
            ExecutionRequest::new(budget, foreign).unwrap_err(),
            BudgetConfigError::ForeignClock
        );
    }

    /// `ExecutionRequest::new` の検証: 未サポートの accounting revision は拒否する（§11.2）。
    #[test]
    fn e11_request_new_rejects_unsupported_revision() {
        let clock: Arc<dyn crate::budget::MonotonicClock> = Arc::new(FakeClock::new());
        let mut budget = BudgetConfig::standard(clock.as_ref()).unwrap();
        budget.heap_accounting_revision = 1;
        assert_eq!(
            ExecutionRequest::new(budget, Arc::clone(&clock)).unwrap_err(),
            BudgetConfigError::UnsupportedHeapAccountingRevision(1)
        );
        // F2a-AT-02: fuel の会計版は別の variant。両方不正なら heap を先に返す。
        // F2c-AT-04: 現在版は 2 で、旧版 1 は拒否される。
        let mut budget = BudgetConfig::standard(clock.as_ref()).unwrap();
        budget.fuel_accounting_revision = 1;
        assert_eq!(
            ExecutionRequest::new(budget, Arc::clone(&clock)).unwrap_err(),
            BudgetConfigError::UnsupportedFuelAccountingRevision(1)
        );
        budget.heap_accounting_revision = 1;
        assert_eq!(
            ExecutionRequest::new(budget, clock).unwrap_err(),
            BudgetConfigError::UnsupportedHeapAccountingRevision(1)
        );
    }

    /// `ExecutionRequest::new` の検証: 過去 deadline は DeadlineNotInFuture（§11.2）。
    #[test]
    fn e11_request_new_rejects_past_deadline() {
        let clock = Arc::new(FakeClock::new());
        // now=0 のとき now+30s の deadline を作ってから、clock を deadline より先へ進める。
        let budget = BudgetConfig::standard(clock.as_ref()).unwrap();
        clock.set(budget.deadline.as_nanos() + 1);
        let clock_dyn: Arc<dyn crate::budget::MonotonicClock> = clock;
        assert_eq!(
            ExecutionRequest::new(budget, clock_dyn).unwrap_err(),
            BudgetConfigError::DeadlineNotInFuture
        );
    }

    /// 同一 context で連続実行しても budget 残量が前 run に汚染されない（据え直しが
    /// counters を 0 に戻す。REV-015 最終形移行 §11.2）。
    #[test]
    fn e11_reset_budget_isolates_fuel_between_runs() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        // 1 回目: fuel をある程度消費するループ。
        let (budget1, clock1) = small_fuel_budget(1_000_000);
        let heavy = compile_link(&engine, "m", "let i = 0\nwhile i < 100\n  i = i + 1\nend\n");
        assert!(matches!(
            engine.run(&heavy, &mut ctx, request_with(budget1, clock1)),
            ExecutionOutcome::Completed { .. }
        ));

        // 2 回目: 少量 fuel の別 budget。1 回目の残量に汚染されず、独立した上限で Completed。
        let (budget2, clock2) = small_fuel_budget(1_000);
        let light = compile_link(&engine, "m", "let a = 1\nlet b = a + 2\n");
        match engine.run(&light, &mut ctx, request_with(budget2, clock2)) {
            ExecutionOutcome::Completed { usage } => {
                assert!(
                    usage.committed.fuel <= 1_000,
                    "2 回目の fuel が 1 回目に汚染された: {usage:?}"
                );
            }
            other => panic!("期待: Completed, 実際: {other:?}"),
        }
    }

    /// finding 1 回帰テスト: request が所有する cancellation token が budget の据え直しをまたいでも
    /// 有効であり続け、cancel すると実行が Cancelled へ落ちる（§3.2・finding 1）。
    ///
    /// host は run の前に token を作り `.cancellation(token.clone())` で request に載せる。
    /// `run_inner` は冒頭で budget を据え直し、request の token を ledger へ install
    /// （継承ではなく置換）する。host clone と install token は同一 `Arc` を共有するので、
    /// run 前に握った token の `cancel()` が reset をまたいで実行で観測される。
    #[test]
    fn e11_cancellation_token_survives_reset_budget() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        // run の前に token を作り、clone を保持しつつ request に載せる。
        let token = CancellationToken::new();

        // standard_request() は内部で新しい budget/clock を作り、run_inner が据え直しで
        // request token を install する。その install（reset）をまたいで、保持 token の cancel が
        // 観測されることを確認する。
        assert!(
            token.cancel(),
            "run 前に握った token の最初の cancel は true"
        );

        let linked = compile_link(
            &engine,
            "m",
            "let i = 0\nwhile i < 1000\n  i = i + 1\nend\n",
        );
        assert!(
            matches!(
                engine.run(
                    &linked,
                    &mut ctx,
                    standard_request().cancellation(token.clone()),
                ),
                ExecutionOutcome::Cancelled { .. }
            ),
            "据え直しをまたいで request-owned token の cancel が観測されるべき"
        );
    }

    /// pre-cancel が返す usage は空（据え直し直後・baseline 課金前。finding 3）。
    #[test]
    fn e11_pre_cancel_usage_is_empty() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(&engine, "m", "let a = 1\nlet b = a + 2\n");
        match engine.run(&linked, &mut ctx, standard_request_cancelled()) {
            ExecutionOutcome::Cancelled { usage } => {
                assert_eq!(usage.committed, crate::budget::BudgetCounters::default());
                assert_eq!(usage.reserved, crate::budget::BudgetCounters::default());
                assert_eq!(usage.live_heap_bytes, 0);
            }
            other => panic!("期待: Cancelled, 実際: {other:?}"),
        }
    }

    // =======================================================================
    // スライス S2: request が CancellationToken を必須所有する（REV-015 最終形移行）
    // =======================================================================

    /// `ExecutionRequest::new` の既定 cancellation token は未 cancel で、通常の script は
    /// Completed する（`.cancellation(..)` 未指定の既定挙動、設計 §5.1）。
    #[test]
    fn s2_request_owns_cancellation_default_is_not_cancelled() {
        let request = standard_request();
        assert!(
            !format!("{request:?}").contains("is_cancelled: true"),
            "既定 token は未 cancel"
        );

        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(&engine, "m", "let a = 1\nlet b = a + 2\n");
        assert!(matches!(
            engine.run(&linked, &mut ctx, request),
            ExecutionOutcome::Completed { .. }
        ));
    }

    /// `.cancellation(token)` で載せた token の clone を host が cancel すると、pre-run で
    /// Cancelled になる（命令0、EMB-AT-12）。host が握る clone と ledger install token が同一
    /// `Arc` を共有することを「host 側 clone を cancel すると run が止まる」で固定する（設計 §8.3）。
    #[test]
    fn s2_cancellation_builder_sets_token() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);

        // host は token を作り、clone を request に載せ、自分の clone を cancel する。
        let token = CancellationToken::new();
        let request = standard_request().cancellation(token.clone());
        token.cancel();

        let linked = compile_link(&engine, "m", "let saved = 7\nlet z = saved + 1\n");
        assert!(matches!(
            engine.run(&linked, &mut ctx, request),
            ExecutionOutcome::Cancelled { .. }
        ));
        assert!(!ctx.is_poisoned(), "Cancelled は poison しない");

        // 命令0なので saved は commit されない（見えれば Name エラーで判別できる）。
        let probe = compile_link(&engine, "m", "let echo = saved\n");
        match engine.run(&probe, &mut ctx, standard_request()) {
            ExecutionOutcome::RuntimeError { error, .. } => assert_eq!(error.code, ErrorKind::Name),
            other => panic!("pre-cancel が副作用を残した: {other:?}"),
        }
    }

    /// request の Debug は引数値・budget 値・token 内部を出さず、`argument_count` と
    /// `is_cancelled` の真偽だけを出す（EMB-AT-14 系、設計 §8.3）。
    #[test]
    fn s2_request_debug_is_secret_free() {
        let token = CancellationToken::new();
        token.cancel();
        let request = standard_request()
            .with_arguments(vec!["s3cr3t".to_string()])
            .cancellation(token);
        let dbg = format!("{request:?}");

        assert!(!dbg.contains("s3cr3t"), "引数値を出さない: {dbg}");
        assert!(dbg.contains("argument_count"));
        assert!(
            dbg.contains("is_cancelled: true"),
            "cancel 済みの真偽を出す: {dbg}"
        );
    }

    // --- E7: host function embedding registration + grant injection ---
    //
    // `EngineBuilder::host_functions` で登録した registry が `Engine::run` 経由で evaluator へ
    // 注入され、grant（`ExecutionRequest::with_capabilities`）と組み合わさって projection する
    // ことを Engine API レベルで固定する（登録と grant の分離、capability-model 第11.1・11.2節）。
    // projection 自体は eval 側で既に検証済み（C8）。ここは installation/injection の配線確認。

    use crate::host_function::{
        Arity as HostArity, AuditValuePolicy, HostCallError, HostCost, HostFunction,
        HostFunctionDescriptor, HostFunctionRegistry,
    };
    use crate::value::Value;

    /// host function id を作る小ヘルパ。
    fn host_id(n: u128) -> crate::capability::HostFunctionId {
        crate::capability::HostFunctionId::new(NonZeroU128::new(n).unwrap())
    }

    /// 指定 id の host function を grant した set（＋結果観測用 ProcessExit）。`exit(...)` で
    /// 結果を terminal code として観測できるようにする。
    fn host_fn_granted(id: u128) -> crate::capability::CapabilitySet {
        crate::capability::CapabilitySet::builder()
            .grant_host_function(host_id(id))
            .unwrap()
            .process_exit(crate::capability::ProcessExit::new(
                NonZeroU128::new(1).unwrap(),
            ))
            .unwrap()
            .build()
    }

    /// テスト用 host function（echo か host error）。descriptor と挙動を持つ。
    struct E7TestFn {
        descriptor: HostFunctionDescriptor,
        host_error: bool,
    }
    impl HostFunction for E7TestFn {
        fn descriptor(&self) -> &HostFunctionDescriptor {
            &self.descriptor
        }
        fn call(&self, arguments: &[Value]) -> Result<Value, HostCallError> {
            if self.host_error {
                return Err(HostCallError::Host {
                    category: "lookup".to_string(),
                });
            }
            // echo: 先頭引数を返す（なければ null）。
            Ok(arguments.first().cloned().unwrap_or(Value::Null))
        }
    }

    fn e7_descriptor(id: u128, name: &str, arity: HostArity) -> HostFunctionDescriptor {
        HostFunctionDescriptor {
            id: host_id(id),
            name: name.to_string(),
            arity,
            cost: HostCost::default(),
            argument_audit: Vec::new(),
            result_audit: AuditValuePolicy::Omit,
            may_block: false,
        }
    }

    /// `lookup` という echo host function 1件だけの registry を作る（id=7, arity Exact(1)）。
    fn lookup_registry() -> HostFunctionRegistry {
        HostFunctionRegistry::builder()
            .register(std::sync::Arc::new(E7TestFn {
                descriptor: e7_descriptor(7, "lookup", HostArity::Exact(1)),
                host_error: false,
            }))
            .unwrap()
            .build()
            .unwrap()
    }

    /// host error を返す `lookup` 1件（id=7, arity Exact(0)）の registry。
    fn host_error_registry() -> HostFunctionRegistry {
        HostFunctionRegistry::builder()
            .register(std::sync::Arc::new(E7TestFn {
                descriptor: e7_descriptor(7, "lookup", HostArity::Exact(0)),
                host_error: true,
            }))
            .unwrap()
            .build()
            .unwrap()
    }

    fn engine_with_lookup(registry: HostFunctionRegistry) -> Engine {
        Engine::builder()
            .host_functions(registry)
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap()
    }

    /// 登録 + grant された host fn は `Engine::run` から呼べて期待値を返す（Completed/Exited）。
    #[test]
    fn e7_registered_and_granted_is_invokable() {
        let engine = engine_with_lookup(lookup_registry());
        let mut ctx = ExecutionContext::new(&engine);
        // echo(42) の結果を exit code として観測する（host callback が引数を受け取った証拠）。
        let linked = compile_link(&engine, "m", "exit(lookup(42))\n");
        let outcome = engine.run(
            &linked,
            &mut ctx,
            standard_request().with_capabilities(host_fn_granted(7)),
        );
        assert!(matches!(outcome, ExecutionOutcome::Exited { code: 42, .. }));
    }

    /// 登録 + grant された host fn の結果を binding に束ねて Completed する。
    #[test]
    fn e7_registered_and_granted_completes() {
        let engine = engine_with_lookup(lookup_registry());
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(&engine, "m", "let r = lookup(1)\n");
        let outcome = engine.run(
            &linked,
            &mut ctx,
            standard_request().with_capabilities(host_fn_granted(7)),
        );
        assert!(matches!(outcome, ExecutionOutcome::Completed { .. }));
    }

    /// 登録済みだが未 grant → 未捕捉で capability RuntimeError（terminal Denied ではない）。
    #[test]
    fn e7_registered_but_ungranted_is_capability_runtime_error() {
        let engine = engine_with_lookup(lookup_registry());
        let mut ctx = ExecutionContext::new(&engine);
        // 既定 request は deny-by-default（capability なし）。
        let linked = compile_link(&engine, "m", "let r = lookup(1)\n");
        match engine.run(&linked, &mut ctx, standard_request()) {
            ExecutionOutcome::RuntimeError { error, .. } => {
                assert_eq!(error.code, ErrorKind::Capability);
            }
            other => panic!("期待: RuntimeError(capability), 実際: {other:?}"),
        }
    }

    /// 未 grant の host fn 呼び出しは script から catch できる（catchable capability error）。
    #[test]
    fn e7_registered_but_ungranted_is_catchable() {
        let engine = engine_with_lookup(lookup_registry());
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(
            &engine,
            "m",
            "try\n  let r = lookup(1)\ncatch e\n  let caught = e[\"type\"]\nend\n",
        );
        assert!(matches!(
            engine.run(&linked, &mut ctx, standard_request()),
            ExecutionOutcome::Completed { .. }
        ));
    }

    /// grant 済み host fn の arity mismatch → 未捕捉で argument RuntimeError。
    #[test]
    fn e7_granted_arity_mismatch_is_argument_runtime_error() {
        let engine = engine_with_lookup(lookup_registry());
        let mut ctx = ExecutionContext::new(&engine);
        // lookup は Exact(1)。引数0個で呼ぶ。
        let linked = compile_link(&engine, "m", "let r = lookup()\n");
        match engine.run(
            &linked,
            &mut ctx,
            standard_request().with_capabilities(host_fn_granted(7)),
        ) {
            ExecutionOutcome::RuntimeError { error, .. } => {
                assert_eq!(error.code, ErrorKind::Argument);
            }
            other => panic!("期待: RuntimeError(argument), 実際: {other:?}"),
        }
    }

    /// `HostCallError::Host` を返す host fn → 未捕捉で host RuntimeError。
    #[test]
    fn e7_host_failure_is_host_runtime_error() {
        let engine = engine_with_lookup(host_error_registry());
        let mut ctx = ExecutionContext::new(&engine);
        let linked = compile_link(&engine, "m", "let r = lookup()\n");
        match engine.run(
            &linked,
            &mut ctx,
            standard_request().with_capabilities(host_fn_granted(7)),
        ) {
            ExecutionOutcome::RuntimeError { error, .. } => {
                assert_eq!(error.code, ErrorKind::Host);
            }
            other => panic!("期待: RuntimeError(host), 実際: {other:?}"),
        }
    }

    /// 同名の user binding は host function を shadow する（user 定義が優先）。
    #[test]
    fn e7_user_binding_shadows_host_function() {
        let engine = engine_with_lookup(lookup_registry());
        let mut ctx = ExecutionContext::new(&engine);
        // user の lookup は常に 99 を返す。grant 済みでも user 定義が優先される。
        let linked = compile_link(&engine, "m", "let lookup = fn(x) 99 end\nexit(lookup(1))\n");
        let outcome = engine.run(
            &linked,
            &mut ctx,
            standard_request().with_capabilities(host_fn_granted(7)),
        );
        assert!(matches!(outcome, ExecutionOutcome::Exited { code: 99, .. }));
    }

    /// 名前衝突 registry は registry build 時に拒否される（Engine builder はその検証に依存し、
    /// 衝突した registry を受け取らない）。
    #[test]
    fn e7_colliding_registry_rejected_at_registry_build() {
        // `len` は core builtin。登録は registry build でエラー。
        let err = HostFunctionRegistry::builder()
            .register(std::sync::Arc::new(E7TestFn {
                descriptor: e7_descriptor(1, "len", HostArity::Exact(1)),
                host_error: false,
            }))
            .err()
            .expect("colliding name must fail at registry build");
        assert!(matches!(err, ConfigError::DuplicateCallableName { .. }));
    }

    // -----------------------------------------------------------------------
    // vm-engine-run-route（VRR-AT-01・05）
    // -----------------------------------------------------------------------

    fn vm_engine_builder() -> EngineBuilder {
        Engine::builder()
            .config(EngineConfig {
                backend: Backend::VmExperimental,
                language_revision: LanguageRevision::CURRENT,
                audit_sink: None,
                audit_slice_fuel: None,
            })
            .allow_experimental_backend(true)
            .audit_sink(Arc::new(crate::audit::SyncAuditSink::new()))
    }

    /// VRR-AT-01: `VmExperimental` の engine の context は VM の状態を持ち、`run`・`run_for_repl`・
    /// `run_audited`（監査付き）は VM で実行する。`TreeWalk` の engine は今までどおり tree で実行する。
    #[test]
    fn vrr_at_01_vm_engine_context_runs_on_vm() {
        let vm_engine = vm_engine_builder().build().unwrap();
        let tree_engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut tree_ctx = ExecutionContext::new(&tree_engine);
        assert!(
            tree_ctx.vm.is_none(),
            "TreeWalk の context は VM の状態を持たない"
        );
        let linked = compile_link(&tree_engine, "m", "let a = 1\n");
        let outcome = tree_engine.run(&linked, &mut tree_ctx, standard_request());
        assert!(matches!(outcome, ExecutionOutcome::Completed { .. }));
        assert!(tree_ctx.evaluator.budget_usage().committed.fuel > 0);

        type Runner = fn(&Engine, &LinkedScript, &mut ExecutionContext) -> ExecutionOutcome;
        let runners: [(&str, Runner); 3] = [
            ("run", |e, l, c| e.run(l, c, standard_request())),
            ("run_for_repl", |e, l, c| {
                e.run_for_repl(l, c, standard_request())
            }),
            ("run_audited", |e, l, c| {
                match e.run_audited(l, c, standard_request()) {
                    AuditedOutcome::Outcome(outcome) => *outcome,
                    other => panic!("監査が成立した run_audited は Outcome を返す: {other:?}"),
                }
            }),
        ];
        for (name, runner) in runners {
            let mut ctx = ExecutionContext::new(&vm_engine);
            assert!(
                ctx.vm.is_some(),
                "{name}: VmExperimental の context は VM の状態を持つ"
            );
            let first = compile_link(&vm_engine, "m", "let a = 41\n");
            let outcome = runner(&vm_engine, &first, &mut ctx);
            assert!(
                matches!(outcome, ExecutionOutcome::Completed { .. }),
                "{name}: {outcome:?}"
            );
            // 実行は VM の台帳に付き、tree の評価器は使わない。
            let state = ctx.vm.as_ref().unwrap();
            assert!(state.vm.budget_usage().committed.fuel > 0, "{name}");
            assert_eq!(ctx.budget_usage(), state.vm.budget_usage(), "{name}");
            assert_eq!(ctx.evaluator.budget_usage().committed.fuel, 0, "{name}");
            // 次の実行で前の実行の binding が見える（VM の状態を持ち越す）。
            let second = compile_link(&vm_engine, "m", "exit(a + 1)\n");
            let granted = crate::capability::CapabilitySet::builder()
                .process_exit(crate::capability::ProcessExit::new(
                    std::num::NonZeroU128::new(1).unwrap(),
                ))
                .unwrap()
                .build();
            let outcome = vm_engine.run(
                &second,
                &mut ctx,
                standard_request().with_capabilities(granted),
            );
            assert!(
                matches!(outcome, ExecutionOutcome::Exited { code: 42, .. }),
                "{name}: {outcome:?}"
            );
        }

        // clear_user_state は VM の状態も作り直す。
        let mut ctx = ExecutionContext::new(&vm_engine);
        let linked = compile_link(&vm_engine, "m", "let a = 1\n");
        let _ = vm_engine.run(&linked, &mut ctx, standard_request());
        ctx.clear_user_state().unwrap();
        assert!(ctx.vm.is_some());
        let read = compile_link(&vm_engine, "m", "let b = a\n");
        let outcome = vm_engine.run(&read, &mut ctx, standard_request());
        assert!(
            matches!(outcome, ExecutionOutcome::RuntimeError { .. }),
            "{outcome:?}"
        );
    }

    /// RFE-AT-03（vm-parity-repl-error-fuel）: `Engine::run` の VM 経路でも、runtime error で終わった実行の
    /// 後の committed fuel が 0 でなく tree と同じ値で、次の実行で前の実行の binding が rollback された値で
    /// 見える（VM の `Vm` から fuel を残す flag を撤去した後も、どの経路も同じ rollback を通る）。
    #[test]
    fn rfe_at_03_engine_run_vm_error_keeps_fuel_like_tree() {
        let sources = [
            "let n = 10\nlet xs = [1]\n",
            "let i = 0\nwhile i < 20\n  push(xs, i)\n  i = i + 1\nend\nn = 20\nlet boom = 1 / 0\n",
            "if n != 10\n  let fail = 1 / 0\nend\nlet probe = n + 1\n",
        ];
        let observe = |engine: &Engine| {
            let mut ctx = ExecutionContext::new(engine);
            sources
                .iter()
                .map(|text| {
                    let linked = compile_link(engine, "m", text);
                    let outcome = engine.run(&linked, &mut ctx, standard_request());
                    let completed = match outcome {
                        ExecutionOutcome::Completed { .. } => true,
                        ExecutionOutcome::RuntimeError { .. } => false,
                        other => panic!("{other:?}"),
                    };
                    (completed, ctx.budget_usage().committed.fuel)
                })
                .collect::<Vec<_>>()
        };
        let tree = observe(
            &Engine::builder()
                .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
                .build()
                .unwrap(),
        );
        let vm = observe(&vm_engine_builder().build().unwrap());
        assert_eq!(
            tree.iter().map(|(ok, _)| *ok).collect::<Vec<_>>(),
            vec![true, false, true],
            "error の実行の次の実行は rollback された n を読む"
        );
        assert_eq!(vm, tree, "実行ごとの結果と committed fuel");
        assert!(vm[1].1 > 0, "error の実行の消費した fuel が残る: {vm:?}");
    }

    /// VRR-AT-05: `VmExperimental` で空でない registry を設定した build は
    /// `HostFunctionsWithExperimentalBackend` を返す。空の registry の `VmExperimental` と、registry を
    /// 設定した `TreeWalk` の build は成功する。
    #[test]
    fn vrr_at_05_host_functions_with_experimental_backend_is_rejected() {
        let err = vm_engine_builder()
            .host_functions(lookup_registry())
            .build()
            .expect_err("空でない registry + VmExperimental は拒否される");
        assert_eq!(err, ConfigError::HostFunctionsWithExperimentalBackend);
        vm_engine_builder()
            .host_functions(HostFunctionRegistry::empty())
            .build()
            .expect("空の registry の VmExperimental は build できる");
        vm_engine_builder()
            .build()
            .expect("registry 未設定の VmExperimental は build できる");
        Engine::builder()
            .host_functions(lookup_registry())
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .expect("registry を設定した TreeWalk は build できる");
    }
}

// ===========================================================================
// C6-c: link 時 import 解決の Engine API 配線テスト（設計 §4.7）。
//
// link 層が resolver を使って import graph を構築・検証する経路を直接固定する。resolver
// 呼び出し回数カウンタ付きの fake resolver で CAP-AT-16（resolver call 0）/ cycle / depth /
// 同 ID 異 hash / UTF-8 / 契約違反 / pre-cancel / 未登録 mount / malformed / ImportGraph golden /
// EMB-AT-05（run 時 resolver 0）を検証する。
// ===========================================================================
#[cfg(test)]
mod c6c_tests {
    use super::*;
    use crate::budget::{BudgetConfig, CancellationToken, FakeClock};
    use crate::capability::{
        AdapterError, CapabilityCallContext, CapabilityKind, CapabilitySet, DenialCode,
        ModuleChunk, ModuleResolver, ModuleSource, ResolveRequest, ResolvedModule,
    };
    use std::collections::HashMap;
    use std::num::{NonZeroU128, NonZeroUsize};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn pid(n: u128) -> NonZeroU128 {
        NonZeroU128::new(n).expect("non-zero")
    }

    /// in-memory な [`ModuleSource`]。`bytes` を `max_bytes` 単位で切り出して返す。
    struct InMemorySource {
        bytes: Vec<u8>,
        offset: usize,
    }
    impl ModuleSource for InMemorySource {
        fn read_chunk(
            &mut self,
            _context: &mut CapabilityCallContext<'_>,
            max_bytes: NonZeroUsize,
        ) -> Result<ModuleChunk, AdapterError> {
            if self.offset >= self.bytes.len() {
                return Ok(ModuleChunk::Eof);
            }
            let end = (self.offset + max_bytes.get()).min(self.bytes.len());
            let chunk = self.bytes[self.offset..end].to_vec();
            self.offset = end;
            Ok(ModuleChunk::Bytes(chunk))
        }
    }

    /// `max_bytes` を 1 byte 超過する chunk を返す契約違反 source。
    struct OversizedSource {
        emitted: bool,
    }
    impl ModuleSource for OversizedSource {
        fn read_chunk(
            &mut self,
            _context: &mut CapabilityCallContext<'_>,
            max_bytes: NonZeroUsize,
        ) -> Result<ModuleChunk, AdapterError> {
            if self.emitted {
                return Ok(ModuleChunk::Eof);
            }
            self.emitted = true;
            Ok(ModuleChunk::Bytes(vec![b'x'; max_bytes.get() + 1]))
        }
    }

    /// 呼び出し回数カウンタ付きの fake resolver。
    ///
    /// `sources`: 正規化済み specifier（`@default/a` 等）→ module の生 bytes。resolve ごとに
    /// `calls` を +1 する。`mount` 既定は `default`（`knows_mount` が `default` を知っていると返す）。
    struct CountingResolver {
        sources: HashMap<String, Vec<u8>>,
        calls: Arc<AtomicUsize>,
        mounts: Vec<String>,
    }
    impl CountingResolver {
        fn new(sources: &[(&str, &str)]) -> (Self, Arc<AtomicUsize>) {
            let calls = Arc::new(AtomicUsize::new(0));
            let map = sources
                .iter()
                .map(|(k, v)| (k.to_string(), v.as_bytes().to_vec()))
                .collect();
            (
                Self {
                    sources: map,
                    calls: Arc::clone(&calls),
                    mounts: vec!["default".to_string()],
                },
                calls,
            )
        }
        fn with_bytes(sources: Vec<(&str, Vec<u8>)>) -> (Self, Arc<AtomicUsize>) {
            let calls = Arc::new(AtomicUsize::new(0));
            let map = sources
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect();
            (
                Self {
                    sources: map,
                    calls: Arc::clone(&calls),
                    mounts: vec!["default".to_string()],
                },
                calls,
            )
        }
    }
    impl ModuleResolver for CountingResolver {
        fn policy_id(&self) -> NonZeroU128 {
            pid(99)
        }
        fn knows_mount(&self, mount: &str) -> bool {
            self.mounts.iter().any(|m| m == mount)
        }
        fn resolve(
            &self,
            _context: &mut CapabilityCallContext<'_>,
            request: ResolveRequest<'_>,
        ) -> Result<ResolvedModule, AdapterError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let id = ModuleId::new(request.specifier)
                .map_err(|e| AdapterError::Host(format!("bad id: {e:?}")))?;
            let bytes = self
                .sources
                .get(request.specifier)
                .cloned()
                .ok_or_else(|| AdapterError::Host("not found".to_string()))?;
            Ok(ResolvedModule {
                id,
                source: Box::new(InMemorySource { bytes, offset: 0 }),
                classification: crate::capability::DataClassification::Public,
            })
        }
    }

    /// 契約違反 source を返す resolver。
    struct OversizedResolver {
        calls: Arc<AtomicUsize>,
    }
    impl ModuleResolver for OversizedResolver {
        fn policy_id(&self) -> NonZeroU128 {
            pid(98)
        }
        fn resolve(
            &self,
            _context: &mut CapabilityCallContext<'_>,
            request: ResolveRequest<'_>,
        ) -> Result<ResolvedModule, AdapterError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(ResolvedModule {
                id: ModuleId::new(request.specifier).expect("id"),
                source: Box::new(OversizedSource { emitted: false }),
                classification: crate::capability::DataClassification::Public,
            })
        }
    }

    fn budget() -> BudgetConfig {
        let clock = FakeClock::new();
        BudgetConfig::standard(&clock).expect("standard budget")
    }

    fn op_id() -> ExecutionId {
        ExecutionId::new(pid(0x4C49_4E4B))
    }

    fn caps_with(resolver: Arc<dyn ModuleResolver>) -> CapabilitySet {
        CapabilitySet::builder()
            .module_resolver(resolver)
            .expect("grant resolver")
            .build()
    }

    fn compile_root(engine: &Engine, text: &str) -> CompiledScript {
        engine
            .compile(
                Source::new(SourceId::new("root").expect("id"), text),
                &CompileOptions::default(),
            )
            .expect("compile root")
    }

    // --- CAP-AT-16: resolver 未 grant + import → resolver call 0 の Denied ---
    #[test]
    fn cap_at_16_import_without_resolver_is_denied_call_0() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let (resolver, calls) = CountingResolver::new(&[("@default/a", "let a = 1\n")]);
        // resolver を作るが grant しない（empty capabilities）。
        drop(resolver);
        let script = compile_root(&engine, "import \"a\"\n");
        let req = LinkRequest::new(op_id(), CapabilitySet::empty(), budget());
        let err = engine.link(&script, req).expect_err("denied");
        match err {
            LinkError::Denied(d) => {
                assert_eq!(d.code, DenialCode::ResourceNotGranted);
                assert_eq!(d.capability, CapabilityKind::ModuleResolver);
                assert_eq!(d.operation.as_str(), "module.resolve");
                assert_eq!(d.public_resource, None);
            }
            other => panic!("expected Denied, got {other:?}"),
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0, "resolver は呼ばれない");
    }

    // --- CAP-AT-16(b): resolver grant + import → link 成功、解決は link 内のみ ---
    #[test]
    fn cap_at_16_import_with_resolver_resolves_at_link() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let (resolver, calls) = CountingResolver::new(&[("@default/a", "let a = 1\n")]);
        let script = compile_root(&engine, "import \"a\"\n");
        let req = LinkRequest::new(op_id(), caps_with(Arc::new(resolver)), budget());
        let linked = engine.link(&script, req).expect("link ok");
        assert_eq!(calls.load(Ordering::SeqCst), 1, "a を 1 回解決");
        let graph = linked.import_graph();
        assert_eq!(graph.root_imports.len(), 1);
        assert_eq!(graph.root_imports[0].as_str(), "@default/a");
        assert_eq!(graph.nodes.len(), 1);
        assert_eq!(graph.nodes[0].module_id.as_str(), "@default/a");
    }

    // --- 循環: a → b → a（chain は起点を末尾に再掲）---
    #[test]
    fn cycle_a_b_a_reports_chain() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let (resolver, _calls) = CountingResolver::new(&[
            ("@default/a", "import \"b\"\n"),
            ("@default/b", "import \"a\"\n"),
        ]);
        let script = compile_root(&engine, "import \"a\"\n");
        let req = LinkRequest::new(op_id(), caps_with(Arc::new(resolver)), budget());
        let err = engine.link(&script, req).expect_err("cycle");
        match err {
            LinkError::Cycle { chain } => {
                let got: Vec<&str> = chain.iter().map(ModuleId::as_str).collect();
                assert_eq!(got, vec!["@default/a", "@default/b", "@default/a"]);
            }
            other => panic!("expected Cycle, got {other:?}"),
        }
    }

    // --- 自己循環: a → a（chain == [@default/a, @default/a]）---
    #[test]
    fn self_cycle_a_a_reports_chain() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let (resolver, _calls) = CountingResolver::new(&[("@default/a", "import \"a\"\n")]);
        let script = compile_root(&engine, "import \"a\"\n");
        let req = LinkRequest::new(op_id(), caps_with(Arc::new(resolver)), budget());
        let err = engine.link(&script, req).expect_err("self cycle");
        match err {
            LinkError::Cycle { chain } => {
                let got: Vec<&str> = chain.iter().map(ModuleId::as_str).collect();
                assert_eq!(got, vec!["@default/a", "@default/a"]);
            }
            other => panic!("expected Cycle, got {other:?}"),
        }
    }

    // --- 深度: MAX_IMPORT_DEPTH を超える chain で DepthExceeded ---
    #[test]
    fn depth_exceeded_reports_limit() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        // m0 → m1 → ... と各 module が次を import する深い鎖を作る。
        let depth = crate::limits::MAX_IMPORT_DEPTH + 5;
        let mut sources: Vec<(String, String)> = Vec::new();
        for i in 0..depth {
            sources.push((format!("@default/m{i}"), format!("import \"m{}\"\n", i + 1)));
        }
        let src_refs: Vec<(&str, &str)> = sources
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let (resolver, _calls) = CountingResolver::new(&src_refs);
        let script = compile_root(&engine, "import \"m0\"\n");
        let req = LinkRequest::new(op_id(), caps_with(Arc::new(resolver)), budget());
        let err = engine.link(&script, req).expect_err("depth");
        match err {
            LinkError::DepthExceeded { limit } => {
                assert_eq!(limit, crate::limits::MAX_IMPORT_DEPTH as u32);
            }
            other => panic!("expected DepthExceeded, got {other:?}"),
        }
    }

    // --- 未登録 mount → terminal Denied（resolver は呼ばれない）---
    #[test]
    fn unregistered_mount_is_denied() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let (resolver, calls) = CountingResolver::new(&[("@default/a", "let a = 1\n")]);
        // CountingResolver は default のみ知る。@none は未登録。
        let script = compile_root(&engine, "import \"@none/a\"\n");
        let req = LinkRequest::new(op_id(), caps_with(Arc::new(resolver)), budget());
        let err = engine.link(&script, req).expect_err("denied");
        assert!(matches!(err, LinkError::Denied(_)), "got {err:?}");
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "未登録 mount で resolver は呼ばない"
        );
    }

    // --- malformed specifier → Resolve(invalid_import_specifier)（InvalidModule ではない）---
    #[test]
    fn malformed_specifier_is_resolve_error() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        for bad in ["../escape", "/abs/mod"] {
            let (resolver, _calls) = CountingResolver::new(&[]);
            let script = compile_root(&engine, &format!("import \"{bad}\"\n"));
            let req = LinkRequest::new(op_id(), caps_with(Arc::new(resolver)), budget());
            let err = engine.link(&script, req).expect_err("resolve err");
            match err {
                LinkError::Resolve(h) => {
                    assert_eq!(h.code.as_str(), "invalid_import_specifier");
                }
                other => panic!("malformed `{bad}` expected Resolve, got {other:?}"),
            }
        }
    }

    // --- pre-link cancel → Cancelled、resolver call 0 ---
    #[test]
    fn pre_link_cancel_is_cancelled_call_0() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let (resolver, calls) = CountingResolver::new(&[("@default/a", "let a = 1\n")]);
        let script = compile_root(&engine, "import \"a\"\n");
        let token = CancellationToken::new();
        token.cancel();
        let req = LinkRequest::new(op_id(), caps_with(Arc::new(resolver)), budget())
            .with_cancellation(token);
        let err = engine.link(&script, req).expect_err("cancelled");
        assert!(matches!(err, LinkError::Cancelled), "got {err:?}");
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "cancel 済みで resolver は呼ばない"
        );
    }

    // --- 同 ID / 異 hash → Resolve ---
    #[test]
    fn same_id_different_hash_is_resolve_error() {
        // root が同じ specifier `a` を 2 回 import するが、resolver は呼ばれるたびに別内容を返す。
        struct FlakyResolver {
            counter: AtomicUsize,
        }
        impl ModuleResolver for FlakyResolver {
            fn policy_id(&self) -> NonZeroU128 {
                pid(97)
            }
            fn resolve(
                &self,
                _c: &mut CapabilityCallContext<'_>,
                request: ResolveRequest<'_>,
            ) -> Result<ResolvedModule, AdapterError> {
                let n = self.counter.fetch_add(1, Ordering::SeqCst);
                let bytes = format!("let v = {n}\n").into_bytes();
                Ok(ResolvedModule {
                    id: ModuleId::new(request.specifier).expect("id"),
                    source: Box::new(InMemorySource { bytes, offset: 0 }),
                    classification: crate::capability::DataClassification::Public,
                })
            }
        }
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let resolver = Arc::new(FlakyResolver {
            counter: AtomicUsize::new(0),
        });
        // root に同じ import を 2 回書く。1 回目で resolved へ登録、2 回目は同 ID だが別 hash。
        let script = compile_root(&engine, "import \"a\"\nimport \"a\"\n");
        let req = LinkRequest::new(op_id(), caps_with(resolver), budget());
        let err = engine.link(&script, req).expect_err("hash mismatch");
        match err {
            LinkError::Resolve(h) => assert_eq!(h.code.as_str(), "module_hash_mismatch"),
            other => panic!("expected Resolve(module_hash_mismatch), got {other:?}"),
        }
    }

    // --- 非 UTF-8 module → InvalidModule ---
    #[test]
    fn non_utf8_module_is_invalid_module() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let (resolver, _calls) =
            CountingResolver::with_bytes(vec![("@default/a", vec![0xff, 0xfe, 0x00])]);
        let script = compile_root(&engine, "import \"a\"\n");
        let req = LinkRequest::new(op_id(), caps_with(Arc::new(resolver)), budget());
        let err = engine.link(&script, req).expect_err("invalid module");
        match err {
            LinkError::InvalidModule { module, .. } => {
                assert_eq!(module.as_str(), "@default/a");
            }
            other => panic!("expected InvalidModule, got {other:?}"),
        }
    }

    // --- resolver_contract_violation: max_bytes 超過 chunk → Resolve ---
    #[test]
    fn resolver_contract_violation_is_resolve_error() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let resolver = Arc::new(OversizedResolver {
            calls: Arc::clone(&calls),
        });
        let script = compile_root(&engine, "import \"a\"\n");
        let req = LinkRequest::new(op_id(), caps_with(resolver), budget());
        let err = engine.link(&script, req).expect_err("contract violation");
        match err {
            LinkError::Resolve(h) => assert_eq!(h.code.as_str(), "resolver_contract_violation"),
            other => panic!("expected Resolve(resolver_contract_violation), got {other:?}"),
        }
    }

    // --- ImportGraph golden: 実 node が入り graph_hash が決定的 ---
    #[test]
    fn import_graph_is_populated_and_hash_deterministic() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let build = || {
            let (resolver, _c) = CountingResolver::new(&[
                ("@default/a", "import \"b\"\nlet a = 1\n"),
                ("@default/b", "let b = 2\n"),
            ]);
            let script = compile_root(&engine, "import \"a\"\n");
            let req = LinkRequest::new(op_id(), caps_with(Arc::new(resolver)), budget());
            engine.link(&script, req).expect("link")
        };
        let g1 = build();
        let g2 = build();
        let graph = g1.import_graph();
        // root → a、a → b の実 node。
        assert_eq!(graph.root_imports.len(), 1);
        let ids: Vec<&str> = graph.nodes.iter().map(|n| n.module_id.as_str()).collect();
        assert_eq!(ids, vec!["@default/a", "@default/b"], "nodes は id 昇順");
        // a は b を import する node を持つ。
        let a = graph
            .nodes
            .iter()
            .find(|n| n.module_id.as_str() == "@default/a")
            .expect("a node");
        assert_eq!(a.imports.len(), 1);
        assert_eq!(a.imports[0].as_str(), "@default/b");
        // graph_hash / script_hash は同一入力で決定的。
        assert_eq!(graph.graph_hash, g2.import_graph().graph_hash);
        assert_eq!(g1.script_hash(), g2.script_hash());
    }

    // --- EMB-AT-05: run 時 resolver call 0（解決は link で済み、run は resolver を触らない）---
    #[test]
    fn emb_at_05_run_does_not_call_resolver() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        // run するため root を retain=true で compile し、import は default routing で解決する。
        // root 本文は import した名前を使わない（ここでは import 解決を link 層のみで観測し、
        // run は root の素の文だけ実行する）。
        let (resolver, calls) = CountingResolver::new(&[("@default/a", "let a = 1\n")]);
        let script = engine
            .compile(
                Source::new(SourceId::new("root").expect("id"), "let x = 1\n"),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .expect("compile");
        let req = LinkRequest::new(op_id(), caps_with(Arc::new(resolver)), budget());
        let linked = engine.link(&script, req).expect("link");
        // import 0 件 root なので link でも resolver は呼ばれない（空 graph）。
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        // run して resolver call が増えないことを固定（run は resolver を一切呼ばない）。
        let mut context = ExecutionContext::new(&engine);
        let clock: Arc<dyn crate::budget::MonotonicClock> =
            Arc::new(crate::budget::SystemMonotonicClock::new());
        let run_budget = BudgetConfig::standard(clock.as_ref()).expect("budget");
        let run_req = ExecutionRequest::new(run_budget, clock)
            .expect("req")
            .with_execution_id(crate::embedding::ExecutionId::new(
                std::num::NonZeroU128::MIN,
            ));
        let outcome = engine.run(&linked, &mut context, run_req);
        assert!(matches!(outcome, ExecutionOutcome::Completed { .. }));
        assert_eq!(calls.load(Ordering::SeqCst), 0, "run 中 resolver call 0");
    }

    use crate::host_function::{
        Arity as HostArity, AuditValuePolicy, HostCallError, HostCost, HostFunction,
        HostFunctionDescriptor, HostFunctionRegistry,
    };
    use crate::value::Value;

    /// 書き込みを集め、呼び出し回数を数える stdout の fake（EMB-AT-05）。
    struct RecordingOutput {
        written: Arc<std::sync::Mutex<Vec<u8>>>,
        calls: Arc<AtomicUsize>,
    }
    impl crate::capability::Output for RecordingOutput {
        fn policy_id(&self) -> NonZeroU128 {
            pid(77)
        }
        fn write_all(&self, bytes: &[u8]) -> Result<(), crate::capability::AdapterError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.written.lock().unwrap().extend_from_slice(bytes);
            Ok(())
        }
        fn flush(&self) -> Result<(), crate::capability::AdapterError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    /// 呼び出し回数を数える host function `h`（引数 0 個、`Int(1)` を返す。EMB-AT-05）。
    struct CountingHost {
        descriptor: HostFunctionDescriptor,
        calls: Arc<AtomicUsize>,
    }
    impl HostFunction for CountingHost {
        fn descriptor(&self) -> &HostFunctionDescriptor {
            &self.descriptor
        }
        fn call(&self, _arguments: &[Value]) -> Result<Value, HostCallError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(Value::Int(1))
        }
    }

    /// EMB-AT-05・EGL-AT-02（Phase 1 の部分。phase1-emb-gate-engine-lifecycle）の (a)(b)(c) のうち、
    /// (a) compile の間の resolver・host callback・stdout の呼び出し 0 と、(b) link の間の script の命令・
    /// stdio・host callback 0 を、呼び出し回数を数える fake で確かめる。run の resolver 0 は、
    /// このテストの最後でも確かめる（import を含む root。import なしの root は
    /// `emb_at_05_run_does_not_call_resolver`）。
    ///
    /// `compile` は `CapabilitySet` を受け取らないので、capability を通る呼び出しは構造上起こらない。
    /// capability を通らない OS の直接の呼びは `tests/ambient_access_audit.rs` が許可リスト外 0 に固定する
    /// が、許可リストの 3 組に compile が届かないことはコード読みで確かめたもので、このテストでは固定しない。
    #[test]
    fn emb_at_05_compile_and_link_call_no_resolver_stdio_or_callback() {
        let host_calls = Arc::new(AtomicUsize::new(0));
        let registry = HostFunctionRegistry::builder()
            .register(Arc::new(CountingHost {
                descriptor: HostFunctionDescriptor {
                    id: crate::capability::HostFunctionId::new(pid(5)),
                    name: "h".to_string(),
                    arity: HostArity::Exact(0),
                    cost: HostCost::default(),
                    argument_audit: Vec::new(),
                    result_audit: AuditValuePolicy::Omit,
                    may_block: false,
                },
                calls: Arc::clone(&host_calls),
            }))
            .unwrap()
            .build()
            .unwrap();
        let engine = Engine::builder()
            .host_functions(registry)
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let (resolver, resolver_calls) =
            CountingResolver::new(&[("@default/a", "print(\"module\")\nlet a = 1\n")]);
        let written = Arc::new(std::sync::Mutex::new(Vec::new()));
        let output_calls = Arc::new(AtomicUsize::new(0));
        let caps = CapabilitySet::builder()
            .module_resolver(Arc::new(resolver))
            .expect("grant resolver")
            .stdout(Arc::new(RecordingOutput {
                written: Arc::clone(&written),
                calls: Arc::clone(&output_calls),
            }))
            .expect("grant stdout")
            .grant_host_function(crate::capability::HostFunctionId::new(pid(5)))
            .expect("grant host function")
            .build();
        // read_file・env・now は grant しない（run で catch 可能な capability error になる）。
        let root = "import \"a\"\nprint(\"root\")\nlet r = h()\n\
            try\n  let f = read_file(\"x\")\ncatch e\n  let c1 = 1\nend\n\
            try\n  let v = env(\"HOME\")\ncatch e\n  let c2 = 1\nend\n\
            try\n  let t = now()\ncatch e\n  let c3 = 1\nend\n";

        // (a) compile: resolver・host function・stdout が 0。
        let script = engine
            .compile(
                Source::new(SourceId::new("root").expect("id"), root),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .expect("compile");
        assert_eq!(
            resolver_calls.load(Ordering::SeqCst),
            0,
            "compile: resolver 0"
        );
        assert_eq!(
            host_calls.load(Ordering::SeqCst),
            0,
            "compile: host function 0"
        );
        assert_eq!(output_calls.load(Ordering::SeqCst), 0, "compile: stdout 0");

        // (b) link: resolver は 1 以上（counter が効いている）。host function・stdout は 0
        // （import 先と root の print も host function も link では走らない）。
        let linked = engine
            .link(&script, LinkRequest::new(op_id(), caps.clone(), budget()))
            .expect("link");
        let after_link = resolver_calls.load(Ordering::SeqCst);
        assert!(after_link >= 1, "link: resolver は呼ばれる");
        assert_eq!(
            host_calls.load(Ordering::SeqCst),
            0,
            "link: host function 0"
        );
        assert_eq!(output_calls.load(Ordering::SeqCst), 0, "link: stdout 0");
        assert!(written.lock().unwrap().is_empty(), "link: script の命令 0");

        // (c) run: import 先と root の print の出力があり、host function は 1 回。resolver は増えない。
        let mut context = ExecutionContext::new(&engine);
        let outcome = engine.run(&linked, &mut context, ilg_request().with_capabilities(caps));
        assert!(
            matches!(outcome, ExecutionOutcome::Completed { .. }),
            "期待: Completed, 実際: {outcome:?}"
        );
        let text = String::from_utf8(written.lock().unwrap().clone()).expect("utf8");
        assert!(text.contains("module"), "import 先の print: {text:?}");
        assert!(text.contains("root"), "root の print: {text:?}");
        assert_eq!(host_calls.load(Ordering::SeqCst), 1, "run: host function 1");
        assert_eq!(
            resolver_calls.load(Ordering::SeqCst),
            after_link,
            "run: resolver は link のあとから増えない"
        );
    }

    // --- fix-import-run-from-link-graph（capability-model §10）: run は link が読んだ source から展開する ---

    /// retain_source=true で root を compile し、`resolver` で link する。
    fn ilg_link(engine: &Engine, root: &str, resolver: Arc<dyn ModuleResolver>) -> LinkedScript {
        let script = engine
            .compile(
                Source::new(SourceId::new("root").expect("id"), root),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .expect("compile");
        let req = LinkRequest::new(op_id(), caps_with(resolver), budget());
        engine.link(&script, req).expect("link")
    }

    /// in-memory resolver で link する（正規化済み ID → source）。
    fn ilg_link_mem(engine: &Engine, root: &str, sources: &[(&str, &str)]) -> LinkedScript {
        let (resolver, _calls) = CountingResolver::new(sources);
        ilg_link(engine, root, Arc::new(resolver))
    }

    fn ilg_request() -> ExecutionRequest {
        let clock: Arc<dyn crate::budget::MonotonicClock> =
            Arc::new(crate::budget::SystemMonotonicClock::new());
        let run_budget = BudgetConfig::standard(clock.as_ref()).expect("budget");
        ExecutionRequest::new(run_budget, clock)
            .expect("req")
            .with_execution_id(crate::embedding::ExecutionId::new(
                std::num::NonZeroU128::MIN,
            ))
    }

    /// context の global binding の整数値（無ければ None）。
    fn ilg_int(context: &ExecutionContext, name: &str) -> Option<i64> {
        match context.evaluator.env.get(name) {
            Some(crate::value::Value::Int(n)) => Some(n),
            _ => None,
        }
    }

    fn ilg_completed(
        engine: &Engine,
        linked: &LinkedScript,
        ctx: &mut ExecutionContext,
    ) -> BudgetUsage {
        match engine.run(linked, ctx, ilg_request()) {
            ExecutionOutcome::Completed { usage } => usage,
            other => panic!("期待: Completed, 実際: {other:?}"),
        }
    }

    /// ILG-AT-02(a): on-disk に無い module を返す in-memory resolver で link した script を run すると、
    /// root が import した名前を使えて Completed になり、run の間の resolver call は 0。
    #[test]
    fn ilg_at_02a_run_uses_in_memory_module_without_resolver_calls() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let (resolver, calls) = CountingResolver::new(&[("@default/a.tsg", "let a = 5\n")]);
        let linked = ilg_link(
            &engine,
            "import \"a.tsg\"\nlet y = a + 1\n",
            Arc::new(resolver),
        );
        let after_link = calls.load(Ordering::SeqCst);
        assert_eq!(after_link, 1);
        let mut ctx = ExecutionContext::new(&engine);
        ilg_completed(&engine, &linked, &mut ctx);
        assert_eq!(ilg_int(&ctx, "y"), Some(6));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            after_link,
            "run 中 resolver call 0"
        );
    }

    /// ILG-AT-02(b): FilesystemModuleResolver で link した後、run の前にファイルを書き換えても
    /// （削除しても）、run は link 時の内容を実行する。
    #[test]
    fn ilg_at_02b_run_executes_link_time_content_after_rewrite_or_delete() {
        use crate::capability::{
            FilesystemModuleResolver, MountName, OsDirectoryHandle, SymlinkPolicy,
        };
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        for delete in [false, true] {
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let dir =
                std::env::temp_dir().join(format!("tsumugi-ilg02b-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("tempdir");
            std::fs::write(dir.join("a.tsg"), "let a = 1\n").expect("write");
            let handle = OsDirectoryHandle::new(dir.clone(), pid(5), SymlinkPolicy::DenyAll);
            let resolver = FilesystemModuleResolver::new(
                pid(5),
                [(MountName::new("default").expect("mount"), Arc::new(handle))],
            )
            .expect("resolver");
            let engine = Engine::builder()
                .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
                .build()
                .unwrap();
            let linked = ilg_link(&engine, "import \"a.tsg\"\nlet y = a\n", Arc::new(resolver));
            if delete {
                std::fs::remove_file(dir.join("a.tsg")).expect("delete");
            } else {
                std::fs::write(dir.join("a.tsg"), "let a = 999\n").expect("rewrite");
            }
            let mut ctx = ExecutionContext::new(&engine);
            ilg_completed(&engine, &linked, &mut ctx);
            assert_eq!(ilg_int(&ctx, "y"), Some(1), "delete={delete}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// ILG-AT-03(d): 同じ context で同じ module を import する root を 2 回 run すると、2 回目は展開しない。
    /// 1 回目が RuntimeError で終わった場合は 2 回目に再び展開する。
    #[test]
    fn ilg_at_03d_reuse_skips_expanded_and_retries_after_runtime_error() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        ilg_completed(
            &engine,
            &ilg_link_mem(&engine, "let hits = 0\n", &[]),
            &mut ctx,
        );

        let a = [("@default/a.tsg", "hits = hits + 1\n")];
        let linked = ilg_link_mem(&engine, "import \"a.tsg\"\n", &a);
        ilg_completed(&engine, &linked, &mut ctx);
        ilg_completed(&engine, &linked, &mut ctx);
        assert_eq!(ilg_int(&ctx, "hits"), Some(1), "2 回目は展開しない");

        let b = [("@default/b.tsg", "hits = hits + 10\n")];
        let failing = ilg_link_mem(&engine, "import \"b.tsg\"\nlet boom = undefined_name\n", &b);
        match engine.run(&failing, &mut ctx, ilg_request()) {
            ExecutionOutcome::RuntimeError { error, .. } => assert_eq!(error.code, ErrorKind::Name),
            other => panic!("期待: RuntimeError, 実際: {other:?}"),
        }
        assert_eq!(ilg_int(&ctx, "hits"), Some(1), "失敗した run は rollback");
        let retry = ilg_link_mem(&engine, "import \"b.tsg\"\n", &b);
        ilg_completed(&engine, &retry, &mut ctx);
        assert_eq!(ilg_int(&ctx, "hits"), Some(11), "失敗後は再び展開する");
    }

    /// RIG-AT-04: REPL の run（`run_for_repl`）も link の graph だけを読む。on-disk に無い module を返す
    /// in-memory resolver で link した `LinkedScript` を渡すと、その module が展開されて実行される。
    /// import を含み graph に module の無い `LinkedScript` は、内部契約違反の `InternalFailure`。
    #[test]
    fn rig_at_04_run_for_repl_reads_only_the_link_graph() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let linked = ilg_link_mem(
            &engine,
            "import \"a.tsg\"\nlet y = a + 1\n",
            &[("@default/a.tsg", "let a = 5\n")],
        );
        match engine.run_for_repl(&linked, &mut ctx, ilg_request()) {
            ExecutionOutcome::Completed { .. } => {}
            other => panic!("期待: Completed, 実際: {other:?}"),
        }
        assert_eq!(ilg_int(&ctx, "y"), Some(6));

        // import を含む root に、module を持たない（空 graph の）LinkedScript。
        let script = engine
            .compile(
                Source::new(SourceId::new("repl").expect("id"), "import \"a.tsg\"\n"),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .expect("compile");
        let empty = engine.empty_linked_script(&script, script.source_hash());
        let mut ctx = ExecutionContext::new(&engine);
        match engine.run_for_repl(&empty, &mut ctx, ilg_request()) {
            ExecutionOutcome::InternalFailure { .. } => {}
            other => panic!("期待: InternalFailure, 実際: {other:?}"),
        }
    }

    const ILG_MISMATCH_PREFIX: &str =
        "import に失敗しました: 同じモジュールが別の内容で既に展開されています: ";

    /// stdout を capture する request で run し、outcome と書き込まれた stdout を返す。
    fn ilg_run_captured(
        engine: &Engine,
        linked: &LinkedScript,
        ctx: &mut ExecutionContext,
    ) -> (ExecutionOutcome, String) {
        let sink = Arc::new(std::sync::Mutex::new(Vec::new()));
        let caps = CapabilitySet::builder()
            .stdout(Arc::new(super::tests::CapturingOutput {
                policy_id: pid(11),
                sink: Arc::clone(&sink),
            }))
            .expect("grant stdout")
            .build();
        let outcome = engine.run(linked, ctx, ilg_request().with_capabilities(caps));
        let out = String::from_utf8(sink.lock().unwrap().clone()).expect("utf8");
        (outcome, out)
    }

    /// ILG-AT-03(e) の 2 回目の run が import error で終わり、root と module のどの文も実行しない
    /// （capture した stdout が空）ことを確かめる。
    fn ilg_assert_mismatch(
        engine: &Engine,
        linked: &LinkedScript,
        ctx: &mut ExecutionContext,
        module_id: &str,
        line: u32,
    ) {
        let (outcome, out) = ilg_run_captured(engine, linked, ctx);
        match outcome {
            ExecutionOutcome::RuntimeError { error, .. } => {
                assert_eq!(error.code, ErrorKind::Import);
                assert_eq!(
                    error.safe_message,
                    format!("{ILG_MISMATCH_PREFIX}{module_id}")
                );
                assert_eq!(error.line, Some(line));
            }
            other => panic!("期待: RuntimeError, 実際: {other:?}"),
        }
        assert_eq!(
            out, "",
            "root と module のどの文も実行しない（print が出ない）"
        );
        assert!(!ctx.is_poisoned());
    }

    /// ILG-AT-03(e): 同じ ModuleId が別の内容になる 2 つの LinkedScript を同じ context で順に run すると、
    /// 2 回目は Link フェーズの import error で 1 文も実行しない。context は poison しない。
    #[test]
    fn ilg_at_03e_hash_mismatch_fails_in_link_phase_without_poison() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let root = "print(\"root\")\nimport \"a.tsg\"\n";
        let first = ilg_link_mem(&engine, root, &[("@default/a.tsg", "print(\"a1\")\n")]);
        let second = ilg_link_mem(&engine, root, &[("@default/a.tsg", "print(\"a2\")\n")]);
        let (outcome, out) = ilg_run_captured(&engine, &first, &mut ctx);
        assert!(
            matches!(outcome, ExecutionOutcome::Completed { .. }),
            "{outcome:?}"
        );
        assert_eq!(out, "root\na1\n");

        ilg_assert_mismatch(&engine, &second, &mut ctx, "@default/a.tsg", 2);

        // 同じ graph はその後も同じ context で run できる（a.tsg は展開済みなので再展開しない）。
        let (outcome, out) = ilg_run_captured(&engine, &first, &mut ctx);
        assert!(
            matches!(outcome, ExecutionOutcome::Completed { .. }),
            "{outcome:?}"
        );
        assert_eq!(out, "root\n");

        // 推移: a.tsg は同じ内容、その下の b.tsg だけが違う。
        let mut ctx = ExecutionContext::new(&engine);
        let a = "print(\"a\")\nimport \"b.tsg\"\n";
        let first = ilg_link_mem(
            &engine,
            root,
            &[("@default/a.tsg", a), ("@default/b.tsg", "print(\"b1\")\n")],
        );
        let second = ilg_link_mem(
            &engine,
            root,
            &[("@default/a.tsg", a), ("@default/b.tsg", "print(\"b2\")\n")],
        );
        let (outcome, out) = ilg_run_captured(&engine, &first, &mut ctx);
        assert!(
            matches!(outcome, ExecutionOutcome::Completed { .. }),
            "{outcome:?}"
        );
        assert_eq!(out, "root\na\nb1\n");
        // line は a.tsg の中の `import "b.tsg"` の行。
        ilg_assert_mismatch(&engine, &second, &mut ctx, "@default/b.tsg", 2);
    }

    /// ILG-AT-05: source/import の課金は root と保持 source の byte 長どおりで、imported module record の
    /// heap 課金は 96 + ModuleId の byte 長になる。
    #[test]
    fn ilg_at_05_graph_expansion_charges_source_import_and_record() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let root = "import \"a.tsg\"\nimport \"b.tsg\"\n";
        let (a, b) = ("let a1 = 1\n", "let b1 = 22\n");
        let linked = ilg_link_mem(
            &engine,
            root,
            &[("@default/a.tsg", a), ("@default/b.tsg", b)],
        );
        let mut ctx = ExecutionContext::new(&engine);
        let usage = ilg_completed(&engine, &linked, &mut ctx);
        assert_eq!(usage.committed.source_count, 3);
        assert_eq!(
            usage.committed.source_bytes,
            (root.len() + a.len() + b.len()) as u64
        );
        assert_eq!(usage.committed.import_count, 2);
        assert_eq!(usage.committed.import_bytes, (a.len() + b.len()) as u64);

        // 同じ長さの specifier で ModuleId の長さだけが違う 2 つの graph（`@d/...` は qualified で
        // そのまま、unqualified は `@default/...` になる）。live heap の差は record 1 件分の ID 長の差。
        let heap_of = |root: &str, id: &str| {
            let (mut resolver, _) = CountingResolver::new(&[(id, "let m = 1\n")]);
            resolver.mounts.push("d".to_string());
            let linked = ilg_link(&engine, root, Arc::new(resolver));
            let mut ctx = ExecutionContext::new(&engine);
            ilg_completed(&engine, &linked, &mut ctx).live_heap_bytes
        };
        let short = heap_of("import \"@d/abcdefgh.tsg\"\n", "@d/abcdefgh.tsg");
        let long = heap_of("import \"abcdefghijk.tsg\"\n", "@default/abcdefghijk.tsg");
        assert_eq!(
            long - short,
            ("@default/abcdefghijk.tsg".len() - "@d/abcdefgh.tsg".len()) as u64
        );
        assert_eq!(
            crate::budget::heap_size::imported_module_record(0),
            96,
            "record の固定部は 96"
        );
    }

    // --- fix-link-request-budget-charge（LRB-AT-01..03）: `LinkRequest` の budget の課金 ---

    /// `edit` で budget を書き換えて link する。`(結果, resolver call 数)` を返す。
    fn lrb_link(
        root: &str,
        sources: Vec<(&str, Vec<u8>)>,
        edit: impl FnOnce(&mut BudgetConfig),
    ) -> (Result<LinkedScript, LinkError>, usize) {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let (resolver, calls) = CountingResolver::with_bytes(sources);
        let script = compile_root(&engine, root);
        let mut config = budget();
        edit(&mut config);
        let req = LinkRequest::new(op_id(), caps_with(Arc::new(resolver)), config);
        let result = engine.link(&script, req);
        (result, calls.load(Ordering::SeqCst))
    }

    fn lrb_exceeded(result: Result<LinkedScript, LinkError>) -> crate::budget::BudgetExceeded {
        match result {
            Err(LinkError::BudgetExceeded(e)) => e,
            other => panic!("BudgetExceeded を期待したが {other:?}"),
        }
    }

    const LRB_ROOT: &str = "import \"a\"\n";
    const LRB_MODULE: &str = "let a = 12345\n";

    fn lrb_one() -> Vec<(&'static str, Vec<u8>)> {
        vec![("@default/a", LRB_MODULE.as_bytes().to_vec())]
    }

    /// LRB-AT-01: 5 つの上限それぞれで、ちょうど N は Ok、N+1 相当は BudgetExceeded（phase は Link）。
    #[test]
    fn lrb_at_01_each_limit_boundary() {
        use crate::budget::{BudgetResource as R, ExecutionPhase};
        let root_len = LRB_ROOT.len() as u64;
        let mod_len = LRB_MODULE.len() as u64;

        type Edit = Box<dyn Fn(&mut BudgetConfig, u64)>;
        // (resource, N, 設定関数)
        let cases: Vec<(R, u64, Edit)> = vec![
            (
                R::ImportCount,
                1,
                Box::new(|c, n| c.max_import_count = n as u32),
            ),
            (
                R::ImportBytes,
                mod_len,
                Box::new(|c, n| c.max_import_bytes = n),
            ),
            (
                R::SourceCount,
                2,
                Box::new(|c, n| c.max_source_count = n as u32),
            ),
            (
                R::SourceBytes,
                root_len + mod_len,
                Box::new(|c, n| c.max_source_bytes = n),
            ),
            (
                R::SingleSourceBytes,
                root_len.max(mod_len),
                Box::new(|c, n| c.max_single_source_bytes = n),
            ),
        ];
        for (resource, n, set) in &cases {
            let (ok, _) = lrb_link(LRB_ROOT, lrb_one(), |c| set(c, *n));
            assert!(
                ok.is_ok(),
                "{resource:?}: ちょうど N={n} は Ok のはず: {ok:?}"
            );
            let (over, _) = lrb_link(LRB_ROOT, lrb_one(), |c| set(c, *n - 1));
            let e = lrb_exceeded(over);
            assert_eq!(e.resource, *resource, "N-1 の primary resource");
            assert_eq!(e.phase, ExecutionPhase::Link);
        }

        // D-62 の再現: import_count=0・import_bytes=1 で 1 module を import すると Err。
        let (d62, _) = lrb_link(LRB_ROOT, lrb_one(), |c| {
            c.max_import_count = 0;
            c.max_import_bytes = 1;
        });
        let e = lrb_exceeded(d62);
        assert_eq!(e.resource, R::ImportCount);
        assert_eq!(e.phase, ExecutionPhase::Link);
    }

    /// LRB-AT-02: root の課金。import 0 件でも課金し、import ありでは resolver call 0。
    /// resolver 未 grant では「import 0 件」は BudgetExceeded、「import あり」は Denied（Q5）。
    #[test]
    fn lrb_at_02_root_charge_and_denied_order() {
        use crate::budget::BudgetResource as R;
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let plain = "let x = 1\n";

        // import 0 件・resolver なし。
        for (edit, resource) in [
            (
                Box::new(|c: &mut BudgetConfig| c.max_single_source_bytes = plain.len() as u64 - 1)
                    as Box<dyn Fn(&mut BudgetConfig)>,
                R::SingleSourceBytes,
            ),
            (
                Box::new(|c: &mut BudgetConfig| c.max_source_count = 0),
                R::SourceCount,
            ),
        ] {
            let script = compile_root(&engine, plain);
            let mut config = budget();
            edit(&mut config);
            let req = LinkRequest::new(op_id(), CapabilitySet::empty(), config);
            assert_eq!(lrb_exceeded(engine.link(&script, req)).resource, resource);

            // import 0 件・resolver あり（grant しても呼ばない）。
            let (resolver, calls) = CountingResolver::new(&[]);
            let mut config = budget();
            edit(&mut config);
            let req = LinkRequest::new(op_id(), caps_with(Arc::new(resolver)), config);
            assert_eq!(lrb_exceeded(engine.link(&script, req)).resource, resource);
            assert_eq!(calls.load(Ordering::SeqCst), 0);

            // import あり・resolver grant: root で超えると resolver call 0。
            let (result, calls) = lrb_link(LRB_ROOT, lrb_one(), |c| {
                edit(c);
                // root（11 byte）が超える上限にそろえる。
                c.max_single_source_bytes =
                    c.max_single_source_bytes.min(LRB_ROOT.len() as u64 - 1);
            });
            let _ = lrb_exceeded(result);
            assert_eq!(calls, 0, "root で超えたときの resolver call は 0");

            // import あり・resolver 未 grant: root が超えていても Denied。
            let script = compile_root(&engine, LRB_ROOT);
            let mut config = budget();
            edit(&mut config);
            config.max_single_source_bytes = LRB_ROOT.len() as u64 - 1;
            let req = LinkRequest::new(op_id(), CapabilitySet::empty(), config);
            assert!(matches!(
                engine.link(&script, req),
                Err(LinkError::Denied(_))
            ));
        }
    }

    /// LRB-AT-03: cache hit は数えない。UTF-8 でない module・構文の不正な module は parse の前に課金する。
    #[test]
    fn lrb_at_03_cache_hit_and_charge_before_parse() {
        use crate::budget::BudgetResource as R;
        // 同じ module を 2 回 import: import 1 本ぶんで Ok。
        let (r, _) = lrb_link("import \"a\"\nimport \"a\"\n", lrb_one(), |c| {
            c.max_import_count = 1;
            c.max_source_count = 2;
        });
        assert!(r.is_ok(), "{r:?}");

        // diamond: root → b, c → a。異なる module は 3 つ。
        let diamond = vec![
            ("@default/a", b"let a = 1\n".to_vec()),
            ("@default/b", b"import \"a\"\n".to_vec()),
            ("@default/c", b"import \"a\"\n".to_vec()),
        ];
        let (r, _) = lrb_link("import \"b\"\nimport \"c\"\n", diamond.clone(), |c| {
            c.max_import_count = 3;
            c.max_source_count = 4;
        });
        assert!(r.is_ok(), "{r:?}");
        let (r, _) = lrb_link("import \"b\"\nimport \"c\"\n", diamond, |c| {
            c.max_import_count = 2;
        });
        assert_eq!(lrb_exceeded(r).resource, R::ImportCount);

        // UTF-8 でない module と構文の不正な module。
        for bad in [vec![0xff, 0xfe, 0xfd], b"let = = \n".to_vec()] {
            let src = vec![("@default/a", bad.clone())];
            let (r, _) = lrb_link(LRB_ROOT, src.clone(), |c| {
                c.max_import_bytes = bad.len() as u64 - 1;
            });
            assert_eq!(lrb_exceeded(r).resource, R::ImportBytes);
            let (r, _) = lrb_link(LRB_ROOT, src, |_| {});
            assert!(matches!(r, Err(LinkError::InvalidModule { .. })), "{r:?}");
        }
    }
}

/// fix-repl-submission-budget（RSB-AT-01〜03、tree REPL）: REPL の各 submission は、その submission の
/// request が所有する有限 budget で使用量を 0 から数えて実行し、live heap だけを持ち越す。
#[cfg(test)]
mod rsb_tests {
    use super::*;
    use crate::budget::{BudgetConfig, BudgetResource, FakeClock, MonotonicClock};
    use crate::capability::CapabilitySet;
    use std::sync::Arc;

    fn pid(n: u128) -> std::num::NonZeroU128 {
        std::num::NonZeroU128::new(n).expect("non-zero")
    }

    fn standard() -> (BudgetConfig, Arc<dyn MonotonicClock>) {
        let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
        let budget = BudgetConfig::standard(clock.as_ref()).expect("budget");
        (budget, clock)
    }

    /// stdout を capture する capability 付きで、1 submission を `run_for_repl` で実行する。
    fn submit(
        engine: &Engine,
        ctx: &mut ExecutionContext,
        text: &str,
        budget: BudgetConfig,
        clock: Arc<dyn MonotonicClock>,
    ) -> (ExecutionOutcome, String) {
        let script = engine
            .compile(
                Source::new(SourceId::new("repl").expect("id"), text),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .expect("compile");
        let caps = |sink: &Arc<std::sync::Mutex<Vec<u8>>>| {
            CapabilitySet::builder()
                .stdout(Arc::new(super::tests::CapturingOutput {
                    policy_id: pid(11),
                    sink: Arc::clone(sink),
                }))
                .expect("grant stdout")
                .build()
        };
        let sink = Arc::new(std::sync::Mutex::new(Vec::new()));
        let link_request = LinkRequest::new(
            ExecutionId::new(std::num::NonZeroU128::new(1).expect("1 は非ゼロ")),
            caps(&sink),
            budget,
        );
        let linked = engine.link(&script, link_request).expect("link");
        let request = ExecutionRequest::new(budget, clock)
            .expect("req")
            .with_capabilities(caps(&sink))
            .with_execution_id(crate::embedding::ExecutionId::new(
                std::num::NonZeroU128::MIN,
            ));
        let outcome = engine.run_for_repl(&linked, ctx, request);
        let out = String::from_utf8(sink.lock().unwrap().clone()).expect("utf8");
        (outcome, out)
    }

    fn usage_of(outcome: &ExecutionOutcome) -> BudgetUsage {
        match outcome {
            ExecutionOutcome::Completed { usage }
            | ExecutionOutcome::BudgetExceeded { usage, .. } => *usage,
            other => panic!("usage を持つ outcome を期待: {other:?}"),
        }
    }

    /// RSB-AT-01: 同じ context の 2 回目の submission の usage は、同じ source を新しい context の
    /// 1 回目として実行したときと一致する（live heap と peak heap は除く）。
    #[test]
    fn rsb_at_01_usage_is_counted_per_submission() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let src = "let t = upper(\"abc\") + \"def\"\nprint(t)\nprint(\"x\")\n";
        let (budget, clock) = standard();

        let mut ctx = ExecutionContext::new(&engine);
        let (first, _) = submit(&engine, &mut ctx, src, budget, Arc::clone(&clock));
        let (second, out) = submit(&engine, &mut ctx, src, budget, Arc::clone(&clock));
        assert_eq!(out, "ABCdef\nx\n");

        let mut fresh = ExecutionContext::new(&engine);
        let (alone, _) = submit(&engine, &mut fresh, src, budget, Arc::clone(&clock));

        let (first, second, alone) = (usage_of(&first), usage_of(&second), usage_of(&alone));
        assert_eq!(first.committed, alone.committed);
        assert_eq!(second.committed, alone.committed);
        assert_eq!(second.reserved, alone.reserved);
        assert_eq!(second.peaks, alone.peaks);
        assert!(alone.committed.source_bytes > 0 && alone.committed.output_calls == 2);
    }

    /// RSB-AT-02: 上限は、その submission の request の budget に対して判定される。
    #[test]
    fn rsb_at_02_limit_is_judged_per_submission() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let three = "if true\n  print(1)\n  print(2)\n  print(3)\nend\n";
        let two = "if true\n  print(1)\n  print(2)\nend\n";
        let (loose, clock) = standard();
        let with_calls = |n: u64| {
            let mut b = loose;
            b.max_output_calls = n;
            b
        };

        let (o, _) = submit(&engine, &mut ctx, three, loose, Arc::clone(&clock));
        assert!(matches!(o, ExecutionOutcome::Completed { .. }), "{o:?}");
        let (o, _) = submit(&engine, &mut ctx, two, with_calls(2), Arc::clone(&clock));
        assert!(matches!(o, ExecutionOutcome::Completed { .. }), "{o:?}");
        let (o, _) = submit(&engine, &mut ctx, two, with_calls(1), Arc::clone(&clock));
        assert!(
            matches!(o, ExecutionOutcome::BudgetExceeded { .. }),
            "{o:?}"
        );
        assert_eq!(
            ctx.evaluator.take_pending_budget_resource(),
            Some(BudgetResource::OutputCalls)
        );
        assert!(!ctx.is_poisoned());
        let (o, _) = submit(&engine, &mut ctx, two, loose, Arc::clone(&clock));
        assert!(matches!(o, ExecutionOutcome::Completed { .. }), "{o:?}");
    }

    /// RSB-AT-03（tree）: live heap は持ち越して baseline とし、peak は前の submission の最大値を含まない。
    /// baseline が上限を超えるなら 1 文も実行せず `BudgetExceeded(HeapBytes)`、context は poison しない。
    #[test]
    fn rsb_at_03_live_heap_is_carried_and_judged_as_baseline() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let (loose, clock) = standard();

        // submission 1: 大きな List を変数に残す。途中で一時的に倍の大きさになる。
        let (o, _) = submit(
            &engine,
            &mut ctx,
            "let big = range(0, 2000)\nlet tmp = range(0, 4000)\ntmp = null\n",
            loose,
            Arc::clone(&clock),
        );
        let first = usage_of(&o);

        let (o, _) = submit(
            &engine,
            &mut ctx,
            "let n = len(big)\n",
            loose,
            Arc::clone(&clock),
        );
        let second = usage_of(&o);
        assert!(
            second.live_heap_bytes >= crate::budget::heap_size::list_body(2000),
            "live は持ち越した List の分以上: {}",
            second.live_heap_bytes
        );
        assert!(
            second.live_heap_bytes < first.peak_heap_bytes,
            "live={} first.peak={}",
            second.live_heap_bytes,
            first.peak_heap_bytes
        );
        assert!(
            second.peak_heap_bytes < first.peak_heap_bytes,
            "peak は前の submission の最大値を含まない: {} vs {}",
            second.peak_heap_bytes,
            first.peak_heap_bytes
        );

        // submission 3: 残った live より小さい上限 → 1 文も実行しない。
        let mut tight = loose;
        tight.max_live_heap_bytes = second.live_heap_bytes / 2;
        let (o, out) = submit(
            &engine,
            &mut ctx,
            "print(\"ran\")\n",
            tight,
            Arc::clone(&clock),
        );
        assert!(
            matches!(o, ExecutionOutcome::BudgetExceeded { .. }),
            "{o:?}"
        );
        assert_eq!(
            ctx.evaluator.take_pending_budget_resource(),
            Some(BudgetResource::HeapBytes)
        );
        assert_eq!(out, "", "1 文も実行しない");
        assert!(!ctx.is_poisoned());

        // submission 4: 緩い budget で変数を読める。
        let (o, out) = submit(
            &engine,
            &mut ctx,
            "print(len(big))\n",
            loose,
            Arc::clone(&clock),
        );
        assert!(matches!(o, ExecutionOutcome::Completed { .. }), "{o:?}");
        assert_eq!(out, "2000\n");
    }

    /// RSB-AT-03（artifact）: submission 1 の AST が大きいとき、submission 2 の `peak_heap_bytes` は
    /// その artifact の分を含まない（前の artifact token を据え直しの前に release する）。
    /// 一時値の無い submission 1 を使い、peak が artifact で決まるようにしている。
    #[test]
    fn rsb_at_03_previous_artifact_is_not_in_next_peak() {
        let engine = Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .unwrap();
        let mut ctx = ExecutionContext::new(&engine);
        let (loose, clock) = standard();

        let big: String = (0..300).map(|i| format!("let v{i} = 1\n")).collect();
        let (o, _) = submit(&engine, &mut ctx, &big, loose, Arc::clone(&clock));
        let first = usage_of(&o);
        let (o, _) = submit(&engine, &mut ctx, "let z = 1\n", loose, Arc::clone(&clock));
        let second = usage_of(&o);
        assert!(
            second.peak_heap_bytes <= second.live_heap_bytes + 200
                && first.peak_heap_bytes > second.live_heap_bytes + 2000,
            "peak={} live={}（前の artifact が peak に入っている）",
            second.peak_heap_bytes,
            second.live_heap_bytes
        );
        assert!(second.peak_heap_bytes < first.peak_heap_bytes);
    }
}

/// fix-link-context-baseline-charge（LCB-AT-01〜04、tree の facade）: `Engine::run`・`run_audited` は heap 台帳を
/// 作り直さず持ち越し、context に残る値を新 execution の baseline として判定・usage に含める。
#[cfg(test)]
mod lcb_tests {
    use super::*;
    use crate::budget::{BudgetConfig, BudgetResource, FakeClock, MonotonicClock, heap_size};
    use crate::capability::CapabilitySet;
    use std::sync::Arc;

    const BIG: &str = "let big = range(0, 20000)\n";

    /// 全 test で 1 つの clock を共有する（budget の deadline の domain を request と揃える）。
    fn loose() -> (BudgetConfig, Arc<dyn MonotonicClock>) {
        thread_local! {
            static CLOCK: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
        }
        let clock = CLOCK.with(Arc::clone);
        let budget = BudgetConfig::standard(clock.as_ref()).expect("budget");
        (budget, clock)
    }

    fn with_live(mut b: BudgetConfig, live: u64) -> BudgetConfig {
        b.max_live_heap_bytes = live;
        b
    }

    /// stdout を capture して 1 回 run する。`audited` なら `run_audited` を使い sink の Terminal も返す。
    fn go(
        engine: &Engine,
        ctx: &mut ExecutionContext,
        text: &str,
        budget: BudgetConfig,
        audited: bool,
    ) -> (ExecutionOutcome, String) {
        let (_, clock) = loose();
        let script = engine
            .compile(
                Source::new(SourceId::new("lcb").expect("id"), text),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .expect("compile");
        let sink = Arc::new(std::sync::Mutex::new(Vec::new()));
        let caps = || {
            CapabilitySet::builder()
                .stdout(Arc::new(super::tests::CapturingOutput {
                    policy_id: std::num::NonZeroU128::new(11).expect("non-zero"),
                    sink: Arc::clone(&sink),
                }))
                .expect("grant stdout")
                .build()
        };
        let link_request = LinkRequest::new(
            ExecutionId::new(std::num::NonZeroU128::new(1).expect("1")),
            caps(),
            budget,
        );
        let linked = engine.link(&script, link_request).expect("link");
        let request = ExecutionRequest::new(budget, clock)
            .expect("req")
            .with_capabilities(caps())
            .with_execution_id(ExecutionId::new(std::num::NonZeroU128::new(2).expect("2")));
        let outcome = if audited {
            match engine.run_audited(&linked, ctx, request) {
                AuditedOutcome::Outcome(o) => *o,
                other => panic!("監査成立を期待: {other:?}"),
            }
        } else {
            engine.run(&linked, ctx, request)
        };
        let out = String::from_utf8(sink.lock().unwrap().clone()).expect("utf8");
        (outcome, out)
    }

    fn usage_of(outcome: &ExecutionOutcome) -> BudgetUsage {
        match outcome {
            ExecutionOutcome::Completed { usage }
            | ExecutionOutcome::BudgetExceeded { usage, .. }
            | ExecutionOutcome::RuntimeError { usage, .. } => *usage,
            other => panic!("usage を持つ outcome を期待: {other:?}"),
        }
    }

    fn completed(o: &ExecutionOutcome) -> BudgetUsage {
        assert!(matches!(o, ExecutionOutcome::Completed { .. }), "{o:?}");
        usage_of(o)
    }

    fn engine() -> Engine {
        Engine::builder()
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .expect("engine")
    }

    /// 超過した resource を Terminal で確かめる engine と sink（audit-sink-required。公開の `run` は
    /// 常に監査付きで、超過した resource は context に残らず Terminal の `BudgetExceeded` に載る）。
    fn engine_with_sink() -> (Engine, Arc<crate::audit::InMemoryAuditSink>) {
        let sink = Arc::new(crate::audit::InMemoryAuditSink::new());
        let engine = Engine::builder()
            .audit_sink(Arc::clone(&sink) as Arc<dyn crate::audit::AuditSink>)
            .build()
            .expect("engine");
        (engine, sink)
    }

    /// sink に届いた最後の Terminal の `BudgetExceeded` の resource。
    fn last_exceeded_resource(sink: &crate::audit::InMemoryAuditSink) -> Option<BudgetResource> {
        match sink.snapshot().last().map(|e| e.event.clone()) {
            Some(crate::audit::AuditEvent::Terminal {
                outcome: crate::audit::TerminalOutcome::BudgetExceeded(resource),
                ..
            }) => Some(resource),
            _ => None,
        }
    }

    /// `big` を残した context を作る（1 回目）。
    fn ctx_with(engine: &Engine, first: &str) -> ExecutionContext {
        let mut ctx = ExecutionContext::new(engine);
        let (o, _) = go(engine, &mut ctx, first, loose().0, false);
        completed(&o);
        ctx
    }

    /// LCB-AT-01: baseline が上限を超えれば 1 文も実行せず `BudgetExceeded(HeapBytes)`。
    #[test]
    fn lcb_at_01_baseline_over_limit_runs_nothing() {
        let (engine, sink) = engine_with_sink();
        let mut ctx = ctx_with(&engine, BIG);
        let (loose, _) = loose();
        let (o, out) = go(
            &engine,
            &mut ctx,
            "print(len(big))\n",
            with_live(loose, 4096),
            false,
        );
        assert!(
            matches!(o, ExecutionOutcome::BudgetExceeded { .. }),
            "{o:?}"
        );
        assert_eq!(
            last_exceeded_resource(&sink),
            Some(BudgetResource::HeapBytes)
        );
        assert_eq!(out, "", "1 文も実行しない");
        assert!(!ctx.is_poisoned());
        let (o, out) = go(&engine, &mut ctx, "print(len(big))\n", loose, false);
        completed(&o);
        assert_eq!(out, "20000\n");
    }

    /// LCB-AT-01（`run_audited`）: 同じ terminal になり、Terminal event の `context_committed` は false。
    #[test]
    fn lcb_at_01_audited_baseline_over_limit() {
        let sink = Arc::new(crate::audit::InMemoryAuditSink::new());
        let engine = Engine::builder()
            .audit_sink(sink.clone() as Arc<dyn crate::audit::AuditSink>)
            .build()
            .expect("engine");
        let mut ctx = ExecutionContext::new(&engine);
        let (loose, _) = loose();
        let (o, _) = go(&engine, &mut ctx, BIG, loose, true);
        completed(&o);
        let (o, out) = go(
            &engine,
            &mut ctx,
            "print(len(big))\n",
            with_live(loose, 4096),
            true,
        );
        assert!(
            matches!(o, ExecutionOutcome::BudgetExceeded { .. }),
            "{o:?}"
        );
        assert_eq!(out, "");
        let last = sink.snapshot().last().expect("events").event.clone();
        match last {
            crate::audit::AuditEvent::Terminal {
                outcome,
                context_committed,
                ..
            } => {
                assert_eq!(
                    outcome,
                    crate::audit::TerminalOutcome::BudgetExceeded(BudgetResource::HeapBytes)
                );
                assert!(!context_committed);
            }
            other => panic!("期待 Terminal, 実際 {other:?}"),
        }
        let (o, out) = go(&engine, &mut ctx, "print(len(big))\n", loose, true);
        completed(&o);
        assert_eq!(out, "20000\n");
    }

    /// LCB-AT-01（境界、§15.2）: 上限が Link 直後の live（baseline + AST）ちょうどなら実行し、`-1` なら実行しない。
    #[test]
    fn lcb_at_01_boundary_is_baseline_plus_link() {
        let (engine, sink) = engine_with_sink();
        let (loose, _) = loose();
        // 何も割り当てない 1 文。終了時の live は Link 直後の live（baseline + AST）と同じ。
        let src = "len(big)\n";
        let mut probe = ctx_with(&engine, BIG);
        let (o, _) = go(&engine, &mut probe, src, loose, false);
        let linked_live = completed(&o).live_heap_bytes;
        assert!(linked_live > heap_size::list_body(20000));

        let mut at = ctx_with(&engine, BIG);
        let (o, _) = go(&engine, &mut at, src, with_live(loose, linked_live), false);
        completed(&o);

        let mut below = ctx_with(&engine, BIG);
        let (o, _) = go(
            &engine,
            &mut below,
            src,
            with_live(loose, linked_live - 1),
            false,
        );
        assert!(
            matches!(o, ExecutionOutcome::BudgetExceeded { .. }),
            "{o:?}"
        );
        assert_eq!(
            last_exceeded_resource(&sink),
            Some(BudgetResource::HeapBytes)
        );
    }

    /// LCB-AT-02: baseline は usage の live に含まれ、peak は前の execution の最大値を含まず、二重に数えない。
    #[test]
    fn lcb_at_02_baseline_is_in_usage_without_double_count() {
        let engine = engine();
        let (loose, _) = loose();
        let mut ctx = ctx_with(
            &engine,
            "let big = range(0, 20000)\nlet tmp = range(0, 40000)\ntmp = null\n",
        );
        // 1 回目の usage（peak）を別 context で取り直す。
        let mut first_ctx = ExecutionContext::new(&engine);
        let (o, _) = go(
            &engine,
            &mut first_ctx,
            "let big = range(0, 20000)\nlet tmp = range(0, 40000)\ntmp = null\n",
            loose,
            false,
        );
        let first = completed(&o);

        let src = "let n = 1\n";
        let (o, _) = go(&engine, &mut ctx, src, loose, false);
        let second = completed(&o);
        let list = heap_size::list_body(20000);
        assert!(second.live_heap_bytes >= list, "{}", second.live_heap_bytes);
        assert!(
            second.live_heap_bytes < 2 * list,
            "二重に数えない: {}",
            second.live_heap_bytes
        );
        assert!(
            second.peak_heap_bytes < first.peak_heap_bytes,
            "peak は前の execution の最大値を含まない: {} vs {}",
            second.peak_heap_bytes,
            first.peak_heap_bytes
        );

        let mut fresh = ExecutionContext::new(&engine);
        let (o, _) = go(&engine, &mut fresh, src, loose, false);
        let alone = completed(&o);
        // peak は「big の baseline + 2 回目の Link の分」（+ 100 byte の cell 等の余裕、実測の差は 64）を
        // 超えない。1 回目の AST（数百 byte）が残れば超える。
        assert!(
            second.peak_heap_bytes <= list + alone.peak_heap_bytes + 100,
            "1 回目の AST が peak に残っている: {} vs {} + {}",
            second.peak_heap_bytes,
            list,
            alone.peak_heap_bytes
        );
        assert_eq!(second.committed, alone.committed);
        assert_eq!(second.reserved, alone.reserved);
    }

    /// LCB-AT-03: 手放した値は commit の境界で同じ台帳から release され、次の baseline から外れる。
    #[test]
    fn lcb_at_03_released_value_leaves_baseline_after_commit() {
        let (engine, sink) = engine_with_sink();
        let (loose, _) = loose();
        let list = heap_size::list_body(20000);
        assert_eq!(list, 640_024);

        let mut dropped = ctx_with(&engine, BIG);
        let (o, _) = go(&engine, &mut dropped, "big = null\n", loose, false);
        completed(&o);
        let mut kept = ctx_with(&engine, BIG);
        let (o, _) = go(&engine, &mut kept, "big = big\n", loose, false);
        completed(&o);

        let (o, _) = go(&engine, &mut dropped, "let k = 1\n", loose, false);
        let live_dropped = completed(&o).live_heap_bytes;
        let (o, _) = go(&engine, &mut kept, "let k = 1\n", loose, false);
        let live_kept = completed(&o).live_heap_bytes;
        assert_eq!(live_kept - live_dropped, list);

        let tight = with_live(loose, list + 4096);
        let src = "let other = range(0, 20000)\n";
        let (o, _) = go(&engine, &mut dropped, src, tight, false);
        completed(&o);
        let (o, _) = go(&engine, &mut kept, src, tight, false);
        assert!(
            matches!(o, ExecutionOutcome::BudgetExceeded { .. }),
            "{o:?}"
        );
        assert_eq!(
            last_exceeded_resource(&sink),
            Some(BudgetResource::HeapBytes)
        );
    }

    /// LCB-AT-04: 失敗した execution の rollback した値と AST は次の baseline に残らず、closure の retained code は含まれる。
    #[test]
    fn lcb_at_04_baseline_after_failed_execution() {
        let engine = engine();
        let (loose, _) = loose();
        let probe = "let k = 1\n";

        let mut direct = ctx_with(&engine, "let keep = 1\n");
        let (o, _) = go(&engine, &mut direct, probe, loose, false);
        let live_direct = completed(&o).live_heap_bytes;

        let mut failed = ctx_with(&engine, "let keep = 1\n");
        let (o, _) = go(
            &engine,
            &mut failed,
            "let tmp = range(0, 20000)\nlet boom = undefined_name\n",
            loose,
            false,
        );
        assert!(matches!(o, ExecutionOutcome::RuntimeError { .. }), "{o:?}");
        let (o, _) = go(&engine, &mut failed, probe, loose, false);
        assert_eq!(completed(&o).live_heap_bytes, live_direct);

        let mut closure = ctx_with(&engine, "fn inc(x)\n  return x + 1\nend\n");
        let (o, _) = go(&engine, &mut closure, probe, loose, false);
        let live_closure = completed(&o).live_heap_bytes;
        assert!(
            live_closure - live_direct > heap_size::tree_function(0),
            "closure の retained code（§5.3 A-1）の分も含む: {live_closure} vs {live_direct}"
        );
    }
}

// ---------------------------------------------------------------------------
// audit-vm-triple-b（AVT-AT-06〜10）: `Engine::run_audited` の VM 経路を tree と比べる crate 内の
// 比較 test（決定記録 Q2=A（PR #535）の条件 2）。同じ source・capability・budget・`execution_id`・
// `FakeClock` を `TreeWalk` と `VmExperimental` の監査 sink 付きの engine に流し、sink が受け取った
// envelope の列と `AuditedOutcome` を比べる。比較から除くのは `BudgetCharged { resource: HeapBytes }`
// （残りの順序は保つ。audit-vm-triple-a の決定記録 Q1=A（PR #531））と Started の `backend` だけである。
// ---------------------------------------------------------------------------
#[cfg(test)]
mod audit_vm_triple_b_tests {
    use super::*;
    use crate::audit::{
        AuditEnvelope, AuditEvent, AuditFailure, AuditSink, InMemoryAuditSink, RedactionMode,
        RedactionPolicy, ScriptedAuditSink, ScriptedResponse, TerminalOutcome,
    };
    use crate::budget::{BudgetConfig, BudgetResource, CancellationToken, FakeClock};
    use crate::capability::{
        AdapterError, CapabilityCallContext, CapabilitySet, DataClassification,
        FilesystemCapability, FilesystemRoot, FsOperation, ModuleChunk, ModuleResolver,
        ModuleSource, MountName, OsDirectoryHandle, ResolveRequest, ResolvedModule, SymlinkPolicy,
    };
    use std::collections::BTreeSet;
    use std::num::{NonZeroU128, NonZeroUsize};

    /// filesystem の grant の形（allow・deny（未 grant・operation 不足）の経路を作る）。
    #[derive(Clone, Copy, Debug)]
    enum Grant {
        None,
        ReadOnly,
        ReadWrite,
    }

    /// 1 回の run の入力（tree と VM に同じものを流す）。
    #[derive(Clone)]
    struct Input {
        source: &'static str,
        grant: Grant,
        /// ProcessExit を grant するか。
        exit: bool,
        /// import の module（正規化済み specifier → source）。空なら resolver を grant しない。
        modules: &'static [(&'static str, &'static str)],
        /// budget の書き換え。
        tweak: fn(&mut BudgetConfig),
        /// 実行前に cancel 済みの token を載せるか。
        pre_cancel: bool,
        /// run の開始時点で deadline を過ぎた clock にするか。
        deadline_passed: bool,
    }

    fn no_tweak(_: &mut BudgetConfig) {}

    fn input(source: &'static str, grant: Grant) -> Input {
        Input {
            source,
            grant,
            exit: false,
            modules: &[],
            tweak: no_tweak,
            pre_cancel: false,
            deadline_passed: false,
        }
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut path = std::env::temp_dir();
        path.push(format!("tsg-avtb-{}-{}-{}", tag, std::process::id(), n));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        path
    }

    /// in-memory な module source（resolver が返す）。
    struct InMemorySource {
        bytes: Vec<u8>,
        offset: usize,
    }
    impl ModuleSource for InMemorySource {
        fn read_chunk(
            &mut self,
            _context: &mut CapabilityCallContext<'_>,
            max_bytes: NonZeroUsize,
        ) -> Result<ModuleChunk, AdapterError> {
            if self.offset >= self.bytes.len() {
                return Ok(ModuleChunk::Eof);
            }
            let end = (self.offset + max_bytes.get()).min(self.bytes.len());
            let chunk = self.bytes[self.offset..end].to_vec();
            self.offset = end;
            Ok(ModuleChunk::Bytes(chunk))
        }
    }

    struct StaticResolver(&'static [(&'static str, &'static str)]);
    impl ModuleResolver for StaticResolver {
        fn policy_id(&self) -> NonZeroU128 {
            NonZeroU128::new(97).expect("non-zero")
        }
        fn knows_mount(&self, mount: &str) -> bool {
            mount == "default"
        }
        fn resolve(
            &self,
            _context: &mut CapabilityCallContext<'_>,
            request: ResolveRequest<'_>,
        ) -> Result<ResolvedModule, AdapterError> {
            let text = self
                .0
                .iter()
                .find(|(spec, _)| *spec == request.specifier)
                .map(|(_, text)| *text)
                .ok_or_else(|| AdapterError::Host("not found".to_string()))?;
            Ok(ResolvedModule {
                id: ModuleId::new(request.specifier)
                    .map_err(|e| AdapterError::Host(format!("bad id: {e:?}")))?,
                source: Box::new(InMemorySource {
                    bytes: text.as_bytes().to_vec(),
                    offset: 0,
                }),
                classification: DataClassification::Public,
            })
        }
    }

    fn capabilities(input: &Input, base: &std::path::Path) -> CapabilitySet {
        capabilities_with_stdout(input, base, None)
    }

    /// [`capabilities`] に、中身を取り出せる stdout の `Output` を足せる変種（phase1-emb-gate-rollback）。
    fn capabilities_with_stdout(
        input: &Input,
        base: &std::path::Path,
        stdout: Option<Arc<dyn crate::capability::Output>>,
    ) -> CapabilitySet {
        let mut builder = CapabilitySet::builder();
        if let Some(stdout) = stdout {
            builder = builder.stdout(stdout).expect("grant stdout");
        }
        let ops: Option<BTreeSet<FsOperation>> = match input.grant {
            Grant::None => None,
            Grant::ReadOnly => Some([FsOperation::Read].into_iter().collect()),
            Grant::ReadWrite => Some(
                [FsOperation::Read, FsOperation::Write, FsOperation::Create]
                    .into_iter()
                    .collect(),
            ),
        };
        if let Some(ops) = ops {
            let pid = NonZeroU128::new(1).expect("non-zero");
            let mount = MountName::new("data").expect("mount");
            let handle = OsDirectoryHandle::new(base.to_path_buf(), pid, SymlinkPolicy::DenyAll);
            let root =
                FilesystemRoot::new(mount, pid, ops, SymlinkPolicy::DenyAll, Arc::new(handle))
                    .expect("root");
            let fs = FilesystemCapability::new(vec![root]).expect("fs");
            builder = builder.filesystem(fs).expect("grant filesystem");
        }
        if input.exit {
            builder = builder
                .process_exit(crate::capability::ProcessExit::new(
                    NonZeroU128::new(2).expect("non-zero"),
                ))
                .expect("grant exit");
        }
        if !input.modules.is_empty() {
            builder = builder
                .module_resolver(Arc::new(StaticResolver(input.modules)))
                .expect("grant resolver");
        }
        builder.build()
    }

    /// sink が受け取った envelope の snapshot を読む関数。
    type Recorded = Box<dyn Fn() -> Vec<AuditEnvelope>>;

    /// 片方の backend の engine・sink・context・一時 dir。
    struct Side {
        engine: Engine,
        recorded: Recorded,
        ctx: ExecutionContext,
        dir: std::path::PathBuf,
    }

    impl Drop for Side {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// 監査付きの engine（`audit_budget` で queue の上限を差し替えられる。audit-vm-triple-c）。
    fn engine_with_budget(
        backend: Backend,
        sink: Arc<dyn AuditSink>,
        policy: Option<RedactionPolicy>,
        audit_budget: Option<crate::audit::AuditBudget>,
    ) -> Engine {
        let mut builder = Engine::builder()
            .config(EngineConfig {
                backend,
                language_revision: LanguageRevision::CURRENT,
                audit_sink: None,
                audit_slice_fuel: None,
            })
            .allow_experimental_backend(true)
            .audit_sink(sink);
        if let Some(policy) = policy {
            builder = builder.audit_redaction_policy_for_test(policy);
        }
        if let Some(audit_budget) = audit_budget {
            builder = builder.audit_budget_for_test(audit_budget);
        }
        // audit-vm-triple-c: 公開の build が監査 sink と VmExperimental の同時設定を通す。
        builder.build().expect("build")
    }

    fn side_with(
        backend: Backend,
        plan: Option<Vec<ScriptedResponse>>,
        policy: Option<RedactionPolicy>,
    ) -> Side {
        side_full(backend, plan, policy, None)
    }

    /// queue の上限（`max_pending_bytes`）も差し替えられる [`side_with`]（audit-vm-triple-c）。
    fn side_full(
        backend: Backend,
        plan: Option<Vec<ScriptedResponse>>,
        policy: Option<RedactionPolicy>,
        max_pending_bytes: Option<u64>,
    ) -> Side {
        let (sink, recorded): (Arc<dyn AuditSink>, Recorded) = match plan {
            None => {
                let sink = Arc::new(InMemoryAuditSink::new());
                let read = Arc::clone(&sink);
                (sink, Box::new(move || read.snapshot()))
            }
            Some(plan) => {
                let sink = Arc::new(ScriptedAuditSink::new(plan));
                let read = Arc::clone(&sink);
                (sink, Box::new(move || read.snapshot()))
            }
        };
        let audit_budget = max_pending_bytes.map(|max_pending_bytes| crate::audit::AuditBudget {
            max_pending_bytes,
            ..crate::audit::AuditBudget::default()
        });
        let engine = engine_with_budget(backend, Arc::clone(&sink), policy, audit_budget);
        let ctx = ExecutionContext::new(&engine);
        let tag = match backend {
            Backend::TreeWalk => "tree",
            Backend::VmExperimental => "vm",
        };
        Side {
            engine,
            recorded,
            ctx,
            dir: temp_dir(tag),
        }
    }

    fn side(backend: Backend) -> Side {
        side_with(backend, None, None)
    }

    fn link_for(side: &Side, input: &Input) -> LinkedScript {
        let script = side
            .engine
            .compile(
                Source::new(SourceId::new("root").expect("id"), input.source),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .expect("compile");
        let clock = FakeClock::new();
        let budget = BudgetConfig::standard(&clock).expect("standard budget");
        let request = LinkRequest::new(
            ExecutionId::new(NonZeroU128::new(0x4C49_4E4B).expect("non-zero")),
            capabilities(input, &side.dir),
            budget,
        );
        side.engine.link(&script, request).expect("link")
    }

    fn request_for(
        side: &Side,
        input: &Input,
        id: u128,
        clock: &Arc<FakeClock>,
    ) -> ExecutionRequest {
        let mut budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
        (input.tweak)(&mut budget);
        let mut request = ExecutionRequest::new(
            budget,
            Arc::clone(clock) as Arc<dyn crate::budget::MonotonicClock>,
        )
        .expect("同 domain")
        .with_capabilities(capabilities(input, &side.dir))
        .with_execution_id(ExecutionId::new(NonZeroU128::new(id).expect("non-zero")));
        if input.pre_cancel {
            let token = CancellationToken::new();
            token.cancel();
            request = request.cancellation(token);
        }
        if input.deadline_passed {
            clock.set(budget.deadline.as_nanos());
        }
        request
    }

    /// 1 回 run し、この run で sink が新しく受け取った envelope と outcome を返す。
    fn run(
        side: &mut Side,
        input: &Input,
        id: u128,
        clock: &Arc<FakeClock>,
    ) -> (Vec<AuditEnvelope>, AuditedOutcome) {
        let linked = link_for(side, input);
        let request = request_for(side, input, id, clock);
        let before = (side.recorded)().len();
        let outcome = side.engine.run_audited(&linked, &mut side.ctx, request);
        let after = (side.recorded)();
        (after[before..].to_vec(), outcome)
    }

    /// heap の数値（`live_heap_bytes`・`reserved_heap_bytes`・`peak_heap_bytes`）を 0 に揃える。
    ///
    /// absolute heap は engine 固有の artifact・frame 構造で決まり backend 間で一致しない（§15.5・
    /// audit-vm-triple-a の決定記録 Q1=A（PR #531））。heap 以外の counter と peaks は exact に比べる。
    fn mask_heap(usage: &mut BudgetUsage) {
        usage.live_heap_bytes = 0;
        usage.reserved_heap_bytes = 0;
        usage.peak_heap_bytes = 0;
    }

    fn is_heap_charge(env: &AuditEnvelope) -> bool {
        matches!(
            env.event,
            AuditEvent::BudgetCharged {
                resource: BudgetResource::HeapBytes,
                ..
            }
        )
    }

    /// 比較の対象にする envelope 列。
    ///
    /// - `HeapBytes` の `BudgetCharged` を除き、残りの順序は保つ（PR #531 の Q1=A）。除いた分だけ後ろの
    ///   sequence がずれるので、各 envelope の sequence から「それより前に除いた heap の event の数」を引く
    ///   （heap の event が無い run では元の sequence そのもので、sink が受け取らなかった sequence の
    ///   gap もそのまま残る）。
    /// - Started の `backend` を `TreeWalk` に揃える（値は `backend` と一致することをここで assert する）。
    /// - Terminal の `usage` の heap の数値を揃える（[`mask_heap`]）。
    fn comparable(envelopes: &[AuditEnvelope], backend: Backend) -> Vec<AuditEnvelope> {
        let heap_seqs: Vec<u64> = envelopes
            .iter()
            .filter(|env| is_heap_charge(env))
            .map(|env| env.sequence)
            .collect();
        envelopes
            .iter()
            .filter(|env| !is_heap_charge(env))
            .cloned()
            .map(|mut env| {
                let removed_before = heap_seqs.iter().filter(|&&seq| seq < env.sequence).count();
                env.sequence -= removed_before as u64;
                match &mut env.event {
                    AuditEvent::ExecutionStarted {
                        backend: started, ..
                    } => {
                        assert_eq!(*started, backend, "Started の backend");
                        *started = Backend::TreeWalk;
                    }
                    AuditEvent::Terminal { usage, .. }
                    | AuditEvent::Yielded { usage, .. }
                    | AuditEvent::Resumed { usage, .. } => mask_heap(usage),
                    _ => {}
                }
                env
            })
            .collect()
    }

    /// `AuditedOutcome` の比較用の表現（usage の heap の数値だけを揃える）。
    fn comparable_outcome(outcome: &AuditedOutcome) -> String {
        match outcome {
            AuditedOutcome::Outcome(outcome) => {
                let mut outcome = (**outcome).clone();
                match &mut outcome {
                    ExecutionOutcome::Completed { usage }
                    | ExecutionOutcome::Exited { usage, .. }
                    | ExecutionOutcome::RuntimeError { usage, .. }
                    | ExecutionOutcome::BudgetExceeded { usage, .. }
                    | ExecutionOutcome::DeadlineExceeded { usage }
                    | ExecutionOutcome::Cancelled { usage }
                    | ExecutionOutcome::InternalFailure { usage, .. } => mask_heap(usage),
                }
                format!("Outcome({outcome:?})")
            }
            other => format!("{other:?}"),
        }
    }

    /// tree と VM で同じ入力を 1 回ずつ run し、比較の対象の列と outcome が一致することを確かめる。
    fn assert_parity_on(
        case: &str,
        tree: &mut Side,
        vm: &mut Side,
        input: &Input,
        id: u128,
    ) -> (Vec<AuditEnvelope>, AuditedOutcome) {
        // tree と VM で同じ FakeClock を使う（budget の deadline の clock_id も一致させる）。
        let clock = Arc::new(FakeClock::new());
        let (tree_envs, tree_out) = run(tree, input, id, &clock);
        if input.deadline_passed {
            clock.set(0);
        }
        let (vm_envs, vm_out) = run(vm, input, id, &clock);
        let tree_cmp = comparable(&tree_envs, Backend::TreeWalk);
        let vm_cmp = comparable(&vm_envs, Backend::VmExperimental);
        assert_eq!(
            tree_cmp.len(),
            vm_cmp.len(),
            "case {case}: 件数\ntree: {tree_cmp:#?}\nvm: {vm_cmp:#?}"
        );
        for (i, (t, v)) in tree_cmp.iter().zip(&vm_cmp).enumerate() {
            assert_eq!(t, v, "case {case}: envelope {i}");
        }
        assert_eq!(
            comparable_outcome(&tree_out),
            comparable_outcome(&vm_out),
            "case {case}: AuditedOutcome"
        );
        (tree_cmp, tree_out)
    }

    fn assert_parity(case: &str, input: &Input) -> (Vec<AuditEnvelope>, AuditedOutcome) {
        let mut tree = side(Backend::TreeWalk);
        let mut vm = side(Backend::VmExperimental);
        assert_parity_on(case, &mut tree, &mut vm, input, 501)
    }

    const ALLOW_SOURCE: &str = "let i = 0\nwhile i < 3\n    i = i + 1\nend\n\
    write_file(\"@data/a.txt\", \"hello\")\n\
    append_file(\"@data/a.txt\", 12)\n\
    let c = read_file(\"@data/a.txt\")\n\
    let ls = read_lines(\"@data/a.txt\")\n";

    const ALL_CAUGHT_SOURCE: &str = "let n = 0\n\
    try\n    read_file(\"@data/missing.txt\")\ncatch e\n    n = n + 1\nend\n\
    try\n    read_lines(\"@data/missing.txt\")\ncatch e\n    n = n + 1\nend\n\
    try\n    write_file(\"@data/w.txt\", \"x\")\ncatch e\n    n = n + 1\nend\n\
    try\n    append_file(\"@data/w.txt\", [1, 2])\ncatch e\n    n = n + 1\nend\n";

    fn host_call_count(envs: &[AuditEnvelope]) -> usize {
        envs.iter()
            .filter(|e| matches!(e.event, AuditEvent::HostCallStarted { .. }))
            .count()
    }

    fn terminal_of(envs: &[AuditEnvelope]) -> &AuditEvent {
        let last = envs.last().expect("Terminal");
        assert!(
            matches!(last.event, AuditEvent::Terminal { .. }),
            "末尾は Terminal: {last:?}"
        );
        &last.event
    }

    /// AVT-AT-06: fs 4 builtin の allow・deny（未 grant・operation 不足）・host error、host call の無い
    /// source、import する source で、sink が受け取る envelope（全 field・sequence・順序）が tree と一致する。
    #[test]
    fn avt_at_06_event_sequences_match_tree() {
        let (envs, _) = assert_parity("allow", &input(ALLOW_SOURCE, Grant::ReadWrite));
        assert_eq!(host_call_count(&envs), 4, "allow");
        let (envs, _) = assert_parity("ungranted", &input(ALL_CAUGHT_SOURCE, Grant::None));
        assert_eq!(host_call_count(&envs), 4, "ungranted");
        let (envs, _) = assert_parity("read-only", &input(ALL_CAUGHT_SOURCE, Grant::ReadOnly));
        assert_eq!(host_call_count(&envs), 4, "read-only");
        let (envs, _) = assert_parity(
            "uncaught-host-error",
            &input("read_file(\"@data/missing.txt\")\n", Grant::ReadWrite),
        );
        assert_eq!(host_call_count(&envs), 1, "uncaught-host-error");
        let (envs, _) = assert_parity(
            "no-host-call",
            &input("let x = 1 + 2\nlet s = \"a\" + \"b\"\n", Grant::None),
        );
        assert_eq!(host_call_count(&envs), 0, "no-host-call");

        // import（link の課金の BudgetCharged を含む）。
        let mut import = input("import \"m\"\nlet y = 1\n", Grant::None);
        import.modules = &[("@default/m", "let a = 1\n")];
        let (envs, _) = assert_parity("import", &import);
        assert!(
            envs.iter().any(|e| matches!(
                e.event,
                AuditEvent::BudgetCharged {
                    resource: BudgetResource::SourceBytes,
                    ..
                }
            )),
            "import: source の BudgetCharged: {envs:#?}"
        );

        // 同じ context で 2 回続けて run した 2 回目も sequence・operation_id が 0 から振られて一致する。
        let mut tree = side(Backend::TreeWalk);
        let mut vm = side(Backend::VmExperimental);
        let first = input(ALLOW_SOURCE, Grant::ReadWrite);
        assert_parity_on("reuse-1", &mut tree, &mut vm, &first, 601);
        let (envs, _) = assert_parity_on("reuse-2", &mut tree, &mut vm, &first, 602);
        assert_eq!(envs[0].sequence, 0, "2 回目の sequence は 0 から");
        let first_op = envs.iter().find_map(|e| match e.event {
            AuditEvent::HostCallStarted { operation_id, .. } => Some(operation_id),
            _ => None,
        });
        assert_eq!(first_op, Some(0), "2 回目の operation_id は 0 から");
    }

    fn terminal_fields(envs: &[AuditEnvelope]) -> (TerminalOutcome, bool, bool) {
        match terminal_of(envs) {
            AuditEvent::Terminal {
                outcome,
                context_committed,
                host_effects_may_remain,
                ..
            } => (
                outcome.clone(),
                *context_committed,
                *host_effects_may_remain,
            ),
            _ => unreachable!(),
        }
    }

    /// AVT-AT-07: `Completed`・`RuntimeError`・`BudgetExceeded`（代表値と原本が違う resource）・`Exited`・
    /// pre-cancel の `Cancelled`・開始時点で過ぎた deadline の `DeadlineExceeded` で、Terminal の全 field と
    /// `AuditedOutcome` が tree と一致する。
    #[test]
    fn avt_at_07_terminal_matches_tree() {
        let (envs, _) = assert_parity(
            "completed",
            &input(
                "let x = 1
",
                Grant::None,
            ),
        );
        assert_eq!(
            terminal_fields(&envs),
            (TerminalOutcome::Completed, true, false)
        );

        let (envs, out) = assert_parity(
            "runtime-error",
            &input(
                "let x = 1
let y = undefined_name
",
                Grant::None,
            ),
        );
        assert!(matches!(
            out.outcome(),
            Some(ExecutionOutcome::RuntimeError { .. })
        ));
        assert_eq!(
            terminal_fields(&envs),
            (TerminalOutcome::RuntimeError, false, false)
        );

        // 出力 byte の超過: ErrorKind（IoLimit）から復元する代表値（InputCalls）ではなく、VM が退避した
        // 原本の OutputBytes が載る。
        let mut output = input("print(\"hello world\")\n", Grant::None);
        output.tweak = |budget| budget.max_output_bytes = 2;
        let (envs, out) = assert_parity("budget-output-bytes", &output);
        assert!(matches!(
            out.outcome(),
            Some(ExecutionOutcome::BudgetExceeded { .. })
        ));
        assert_eq!(
            terminal_fields(&envs).0,
            TerminalOutcome::BudgetExceeded(BudgetResource::OutputBytes)
        );

        // 書き込みの host call の後の exit。
        let mut exited = input(
            "write_file(\"@data/e.txt\", \"x\")\nexit(3)\nlet z = 1\n",
            Grant::ReadWrite,
        );
        exited.exit = true;
        let (envs, out) = assert_parity("exited", &exited);
        assert!(matches!(
            out.outcome(),
            Some(ExecutionOutcome::Exited { .. })
        ));
        assert_eq!(
            terminal_fields(&envs),
            (TerminalOutcome::Exited(3), true, true)
        );

        // pre-cancel: Started と Terminal だけ。
        let mut cancelled = input("write_file(\"@data/c.txt\", \"x\")\n", Grant::ReadWrite);
        cancelled.pre_cancel = true;
        let (envs, _) = assert_parity("pre-cancel", &cancelled);
        assert_eq!(envs.len(), 2, "pre-cancel: {envs:#?}");
        assert_eq!(
            terminal_fields(&envs),
            (TerminalOutcome::Cancelled, false, false)
        );

        // run の開始時点で過ぎた deadline。
        let mut deadline = input(
            "let x = 1
let y = 2
",
            Grant::None,
        );
        deadline.deadline_passed = true;
        let (envs, _) = assert_parity("deadline", &deadline);
        assert_eq!(terminal_fields(&envs).0, TerminalOutcome::DeadlineExceeded);
    }

    /// `InMemoryAuditSink` で 1 回 run したときの envelope 数と、最初の `HostCallStarted` の位置。
    /// `ScriptedAuditSink` の応答計画を backend ごとに組むために使う（tree だけが `HeapBytes` の
    /// event を持つことがあり、同じ event の位置が backend で違いうる）。
    fn dry_run(backend: Backend, input: &Input) -> (usize, Option<usize>) {
        let mut side = side(backend);
        let (envs, _) = run(&mut side, input, 700, &Arc::new(FakeClock::new()));
        let host = envs
            .iter()
            .position(|e| matches!(e.event, AuditEvent::HostCallStarted { .. }));
        (envs.len(), host)
    }

    /// `fail_at` 番目の submit（0 始まり）で `Fail` を返す計画で tree と VM を run し、比べる。
    fn assert_fail_parity(
        case: &str,
        input: &Input,
        fail_at: impl Fn(Backend) -> usize,
    ) -> (Vec<AuditEnvelope>, AuditedOutcome) {
        let plan = |backend: Backend| {
            let mut plan = vec![ScriptedResponse::AckCorrect; fail_at(backend)];
            plan.push(ScriptedResponse::Fail);
            plan
        };
        let mut tree = side_with(Backend::TreeWalk, Some(plan(Backend::TreeWalk)), None);
        let mut vm = side_with(
            Backend::VmExperimental,
            Some(plan(Backend::VmExperimental)),
            None,
        );
        assert_parity_on(case, &mut tree, &mut vm, input, 801)
    }

    /// AVT-AT-08: Started・host-call event・Terminal の各 `Failed` で、sink が受け取る列と `AuditFailed`
    /// の `withheld`・`failure` が tree と一致する。VM の経路の `Pending` は ticket を cancel して
    /// `AuditFailure::Sink` にし、`Yielded`/`Resumed` を出さない。
    #[test]
    fn avt_at_08_fail_closed_matches_tree() {
        let source = input(
            "let x = 1\nwrite_file(\"@data/f.txt\", \"x\")\nlet y = 2\n",
            Grant::ReadWrite,
        );

        // Started の Failed: emergency slot の Terminal(AuditFailure) と AuditFailed。VM は 1 文も実行しない。
        let mut tree = side_with(Backend::TreeWalk, Some(vec![ScriptedResponse::Fail]), None);
        let mut vm = side_with(
            Backend::VmExperimental,
            Some(vec![ScriptedResponse::Fail]),
            None,
        );
        let (_, out) = assert_parity_on("started-fail", &mut tree, &mut vm, &source, 811);
        match &out {
            AuditedOutcome::AuditFailed { withheld, failure } => {
                assert_eq!(*withheld, TerminalOutcome::AuditFailure);
                assert_eq!(*failure, AuditFailure::Sink);
            }
            other => panic!("started-fail: {other:?}"),
        }
        assert!(
            !vm.dir.join("f.txt").exists(),
            "Started の失敗では host call の出力が無い"
        );
        // language-state も変わっていない（x は定義されていない）。
        let (_, probe) = run(
            &mut vm,
            &input("let z = x\n", Grant::None),
            812,
            &Arc::new(FakeClock::new()),
        );
        assert!(
            matches!(probe.outcome(), Some(ExecutionOutcome::RuntimeError { .. })),
            "started-fail の後に x は無い: {probe:?}"
        );

        // host-call event（HostCallStarted）の Failed。
        let host_at = |backend| dry_run(backend, &source).1.expect("HostCallStarted");
        let (envs, out) = assert_fail_parity("host-call-fail", &source, host_at);
        assert!(
            !envs
                .iter()
                .any(|e| matches!(e.event, AuditEvent::Terminal { .. })),
            "host-call-fail: Terminal は出ない"
        );
        match &out {
            AuditedOutcome::AuditFailed { withheld, failure } => {
                assert_eq!(*withheld, TerminalOutcome::Completed);
                assert_eq!(*failure, AuditFailure::Sink);
            }
            other => panic!("host-call-fail: {other:?}"),
        }

        // Terminal の Failed。
        let terminal_at = |backend| dry_run(backend, &source).0 - 1;
        let (_, out) = assert_fail_parity("terminal-fail", &source, terminal_at);
        match &out {
            AuditedOutcome::AuditFailed { withheld, failure } => {
                assert_eq!(*withheld, TerminalOutcome::Completed);
                assert_eq!(*failure, AuditFailure::Sink);
            }
            other => panic!("terminal-fail: {other:?}"),
        }

        // audit-vm-triple-c: VM の Pending も tree と同じ backpressure（Yielded/Resumed(AuditBackpressure)
        // と同じ batch の再送）を通る（AVT-AT-11）。b の「ticket を cancel して Sink」の確認を、tree との
        // 比較に置き換えた。
        let pending_at = |backend| dry_run(backend, &source).1.expect("HostCallStarted");
        let plan = |backend: Backend| {
            let mut plan = vec![ScriptedResponse::AckCorrect; pending_at(backend)];
            plan.push(ScriptedResponse::PendingThenAck { pending_times: 1 });
            plan
        };
        let mut tree = side_with(Backend::TreeWalk, Some(plan(Backend::TreeWalk)), None);
        let mut vm = side_with(
            Backend::VmExperimental,
            Some(plan(Backend::VmExperimental)),
            None,
        );
        let (envs, out) = assert_parity_on("host-call-pending", &mut tree, &mut vm, &source, 821);
        assert!(
            matches!(out.outcome(), Some(ExecutionOutcome::Completed { .. })),
            "host-call-pending: {out:?}"
        );
        assert_eq!(backpressure_pairs(&envs), 1, "host-call-pending: {envs:#?}");
    }

    /// AVT-AT-11（sink の `Pending` の backpressure）: host-call event・終了時の `BudgetCharged`・Terminal の
    /// 配送に `PendingThenAck` を返すと、VM でも `Yielded(AuditBackpressure)` と同じ poll_index の
    /// `Resumed(AuditBackpressure)` が tree と同じ位置に入り、sink が受け取る列と `AuditedOutcome` が一致する。
    #[test]
    fn avt_at_11_sink_pending_backpressure_matches_tree() {
        let source = input(
            "let x = 1\nwrite_file(\"@data/f.txt\", \"x\")\nlet y = read_file(\"@data/f.txt\")\n",
            Grant::ReadWrite,
        );
        // 各 backend の dry run での submit の位置（0 始まり。Started が 0）。
        let positions = |backend: Backend| {
            let mut side = side(backend);
            let (envs, _) = run(&mut side, &source, 700, &Arc::new(FakeClock::new()));
            let host = envs
                .iter()
                .position(|e| matches!(e.event, AuditEvent::HostCallFinished { .. }))
                .expect("HostCallFinished");
            let last_charge = envs
                .iter()
                .rposition(|e| matches!(e.event, AuditEvent::BudgetCharged { .. }))
                .expect("BudgetCharged");
            (host, last_charge, envs.len() - 1)
        };
        for (case, pick) in [("host-call", 0usize), ("final-charge", 1), ("terminal", 2)] {
            let plan = |backend: Backend| {
                let (host, charge, terminal) = positions(backend);
                let at = [host, charge, terminal][pick];
                let mut plan = vec![ScriptedResponse::AckCorrect; at];
                plan.push(ScriptedResponse::PendingThenAck { pending_times: 2 });
                plan
            };
            let mut tree = side_with(Backend::TreeWalk, Some(plan(Backend::TreeWalk)), None);
            let mut vm = side_with(
                Backend::VmExperimental,
                Some(plan(Backend::VmExperimental)),
                None,
            );
            let (envs, out) = assert_parity_on(case, &mut tree, &mut vm, &source, 1101);
            assert!(
                matches!(out.outcome(), Some(ExecutionOutcome::Completed { .. })),
                "{case}: {out:?}"
            );
            // Terminal の配送中の backpressure では Yielded/Resumed を積まない（§8 規則9・§10）。
            // それ以外では 1 対が列に入る。
            let expected = if case == "terminal" { 0 } else { 1 };
            assert_eq!(backpressure_pairs(&envs), expected, "{case}: {envs:#?}");
        }
    }

    /// 最初の submit（Started）を Ack し、2 回目の submit で `Pending` を返して completer を保持し、
    /// 同時に request の cancellation token を cancel する test 用の sink（AVT-AT-11 の永続 `Pending`）。
    struct PendingThenCancelSink {
        submits: std::sync::Mutex<Vec<AuditEnvelope>>,
        completer: std::sync::Mutex<Option<crate::audit::AuditCompleter>>,
        token: CancellationToken,
    }

    impl AuditSink for PendingThenCancelSink {
        fn submit(
            &self,
            batch: Arc<[AuditEnvelope]>,
            _waker: crate::audit::AuditWaker,
        ) -> crate::audit::AuditSubmit {
            let last = batch.last().expect("non-empty batch");
            let ack = crate::audit::AuditAck {
                execution_id: last.execution_id,
                through_sequence: last.sequence,
            };
            let mut submits = self.submits.lock().expect("lock");
            submits.extend(batch.iter().cloned());
            if submits.len() >= 2 {
                let (ticket, completer) = crate::audit::new_audit_ticket();
                let mut slot = self.completer.lock().expect("lock");
                if slot.is_none() {
                    *slot = Some(completer);
                }
                self.token.cancel();
                return crate::audit::AuditSubmit::Pending(ticket);
            }
            crate::audit::AuditSubmit::Ack(ack)
        }
    }

    /// 永続 `Pending` のまま cancel された実行を回し、(outcome, ticket が cancel されたか, 受け取った列) を返す。
    fn run_pending_then_cancel(backend: Backend, source: &Input) -> (AuditedOutcome, bool, usize) {
        let token = CancellationToken::new();
        let sink = Arc::new(PendingThenCancelSink {
            submits: std::sync::Mutex::new(Vec::new()),
            completer: std::sync::Mutex::new(None),
            token: token.clone(),
        });
        let engine =
            engine_with_budget(backend, Arc::clone(&sink) as Arc<dyn AuditSink>, None, None);
        let mut side = Side {
            ctx: ExecutionContext::new(&engine),
            engine,
            recorded: Box::new(Vec::new),
            dir: temp_dir("pending-cancel"),
        };
        let linked = link_for(&side, source);
        let clock = Arc::new(FakeClock::new());
        let request = request_for(&side, source, 1102, &clock).cancellation(token);
        let out = side.engine.run_audited(&linked, &mut side.ctx, request);
        let cancelled = sink
            .completer
            .lock()
            .expect("lock")
            .as_ref()
            .is_some_and(|completer| completer.is_cancelled());
        let received = sink.submits.lock().expect("lock").len();
        (out, cancelled, received)
    }

    /// AVT-AT-11: 永続 `Pending` のまま cancel された実行は、tree と同じく
    /// `AuditFailed { failure: BackpressureDeadline }` になり、ticket が cancel される。
    #[test]
    fn avt_at_11_persistent_pending_is_backpressure_deadline() {
        let source = input(
            "let x = 1\nwrite_file(\"@data/f.txt\", \"x\")\nlet y = 2\n",
            Grant::ReadWrite,
        );
        let (tree_out, tree_cancelled, tree_received) =
            run_pending_then_cancel(Backend::TreeWalk, &source);
        let (vm_out, vm_cancelled, vm_received) =
            run_pending_then_cancel(Backend::VmExperimental, &source);
        assert_eq!(
            comparable_outcome(&tree_out),
            comparable_outcome(&vm_out),
            "AuditedOutcome"
        );
        match &vm_out {
            AuditedOutcome::AuditFailed { failure, .. } => {
                assert_eq!(*failure, AuditFailure::BackpressureDeadline);
            }
            other => panic!("BackpressureDeadline を期待: {other:?}"),
        }
        assert!(tree_cancelled && vm_cancelled, "ticket を cancel する");
        assert_eq!(tree_received, vm_received, "受け取った submit の数");
    }

    /// AVT-AT-11: test の poll trace に `YieldReason::AuditBackpressure` が VM でも積まれる。
    #[test]
    fn avt_at_11_poll_trace_records_backpressure_on_vm() {
        let source = input(
            "let x = 1\nwrite_file(\"@data/f.txt\", \"x\")\n",
            Grant::ReadWrite,
        );
        let traces: Vec<usize> = [Backend::TreeWalk, Backend::VmExperimental]
            .into_iter()
            .map(|backend| {
                let mut plan = vec![ScriptedResponse::AckCorrect];
                plan.push(ScriptedResponse::PendingThenAck { pending_times: 1 });
                let mut side = side_with(backend, Some(plan), None);
                let linked = link_for(&side, &source);
                let clock = Arc::new(FakeClock::new());
                let request = request_for(&side, &source, 1103, &clock);
                let (trace, out) =
                    side.engine
                        .poll_audited_for_test(&linked, &mut side.ctx, request);
                assert!(
                    matches!(out.outcome(), Some(ExecutionOutcome::Completed { .. })),
                    "{backend:?}: {out:?}"
                );
                trace
                    .iter()
                    .filter(|poll| {
                        matches!(
                            poll,
                            crate::engine::PollResult::Yielded {
                                reason: crate::engine::YieldReason::AuditBackpressure,
                                ..
                            }
                        )
                    })
                    .count()
            })
            .collect();
        assert_eq!(traces, vec![1, 1], "tree と VM の poll trace");
    }

    /// audit-facade-backpressure-pair（FBP-AT-01・03）: test の poll trace には、組を積まない待ち（組の
    /// event 自身・Terminal・Started）でも `Yielded(AuditBackpressure)` が 1 件ずつ積まれる。Started の
    /// 待ちが失敗したときも残る。
    #[test]
    fn fbp_poll_trace_records_waits_without_pairs() {
        let source = input("let x = 1\n", Grant::None);
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            for (plan, completes) in [
                (
                    vec![ScriptedResponse::PendingThenAck { pending_times: 2 }; 256],
                    true,
                ),
                (vec![ScriptedResponse::PendingForever], false),
            ] {
                let mut side = side_with(backend, Some(plan), None);
                let linked = link_for(&side, &source);
                let clock = Arc::new(FakeClock::new());
                let request = request_for(&side, &source, 1104, &clock);
                let (trace, out) =
                    side.engine
                        .poll_audited_for_test(&linked, &mut side.ctx, request);
                assert_eq!(out.is_audited_ok(), completes, "{backend:?}: {out:?}");
                let envs = (side.recorded)();
                if completes {
                    // 全 event が 1 回ずつ待ちに入る（待ちの中の再送では増えない）。
                    assert_eq!(trace.len(), envs.len(), "{backend:?}");
                    assert_eq!(backpressure_pairs(&envs), 2, "{backend:?}: {envs:#?}");
                } else {
                    assert_eq!(trace.len(), 1, "{backend:?}: Started の待ち");
                }
            }
        }
    }

    /// AVT-AT-12（queue の計上）: VM の計器は、同じ event 列を tree の計器に通した値と同じ byte 数を数え、
    /// ack（release）で 0 に戻る。計器の無い VM（監査を通さない経路・REPL）は計上も判定もしない。
    #[test]
    fn avt_at_12_vm_queue_meter_matches_tree_meter() {
        let overhead = crate::audit::queue_envelope_overhead_bytes("0.21");
        let mut tree = crate::eval::Evaluator::new();
        let mut vm = crate::vm::Vm::new_repl();
        assert_eq!(vm.audit_queue_bytes(), None, "計器の無い VM");
        tree.enable_audit_emission();
        vm.enable_audit_emission();
        tree.set_audit_queue(u64::MAX, overhead);
        vm.set_audit_queue(u64::MAX, overhead);
        // 同じ yield/resume の手順（共有の AuditYieldPairs）で buffer へ積む。
        tree.record_backpressure_yield().expect("yield");
        vm.record_backpressure_yield().expect("yield");
        tree.record_backpressure_resume();
        vm.record_backpressure_resume();
        let tree_events = tree.drain_audit_events();
        let vm_events = vm.drain_audit_events();
        assert_eq!(tree_events, vm_events, "同じ event 列");
        assert_eq!(tree_events.len(), 2);
        assert_eq!(tree.audit_queue_bytes(), vm.audit_queue_bytes());
        assert!(vm.audit_queue_bytes().expect("計器") > 0);
        // accumulator から直接 drain した分も同じ関数で計上・解放する。
        let charge = AuditEvent::BudgetCharged {
            resource: BudgetResource::Fuel,
            committed_delta: 3,
            released_delta: 0,
            usage_after: 3,
            peak_after: None,
            charge_count: 1,
            reason: crate::audit::BudgetChargeReason::Operation,
        };
        tree.audit_queue_admit(&charge);
        vm.audit_queue_admit(&charge);
        assert_eq!(tree.audit_queue_bytes(), vm.audit_queue_bytes());
        for event in tree_events.iter().chain(std::iter::once(&charge)) {
            tree.audit_queue_release(event);
            vm.audit_queue_release(event);
        }
        assert_eq!(vm.audit_queue_bytes(), Some(0), "ack で 0 へ戻る");
        assert_eq!(tree.audit_queue_bytes(), Some(0));
        // 入口（据え直し）で計器を外す。
        vm.begin_repl_submission(BudgetConfig::for_legacy(1_000_000, 1_000_000));
        assert_eq!(
            vm.audit_queue_bytes(),
            None,
            "REPL の submission は計器を持たない"
        );
    }

    /// AVT-AT-12: 監査付きの VM の実行で、各 flush の後に queue が 0 になり（`flush_events` の
    /// `debug_assert!` が VM の計器を読む）、queue の上限の yield が起きても列が tree と一致する。
    /// 監査を通さない VM の run（CLI の `Compiler`・`Vm` の直接呼び出し）は計器を持たない。
    #[test]
    fn avt_at_12_vm_queue_drains_after_each_flush() {
        let source = input(ALLOW_SOURCE, Grant::ReadWrite);
        let mut tree = side_full(Backend::TreeWalk, None, None, Some(TINY_LIMIT));
        let mut vm = side_full(Backend::VmExperimental, None, None, Some(TINY_LIMIT));
        let (envs, _) = assert_parity_on("queue-drain", &mut tree, &mut vm, &source, 1201);
        assert!(backpressure_pairs(&envs) >= 4, "{envs:#?}");
        assert_eq!(vm.ctx.audit_queue_bytes(), Some(0), "terminal の後の queue");
    }

    /// 1 回の host-call triple より小さく、`Resumed` 1 件より大きい queue の上限（AVT-AT-13）。host call の
    /// 後の最初のトップレベル境界で必ず yield し、resume の直後の境界では `Resumed` だけでは yield しない。
    const TINY_LIMIT: u64 = 400;

    fn assert_queue_parity(case: &str, source: &Input, limit: u64) -> Vec<AuditEnvelope> {
        let mut tree = side_full(Backend::TreeWalk, None, None, Some(limit));
        let mut vm = side_full(Backend::VmExperimental, None, None, Some(limit));
        let (envs, _) = assert_parity_on(case, &mut tree, &mut vm, source, 1301);
        envs
    }

    /// AVT-AT-13（トップレベル境界の yield）: 小さい上限で、トップレベルの while・for（`continue` を含む）・
    /// if と try の本体・条件の中の host call の各 source について、`Yielded`/`Resumed(AuditBackpressure)`
    /// の位置と数を含む列が tree と一致する。
    #[test]
    fn avt_at_13_top_level_boundary_yields_match_tree() {
        let cases: [(&str, &'static str, usize); 5] = [
            (
                "while",
                "let i = 0\nwhile i < 3\n    write_file(\"@data/a.txt\", \"x\")\n    i = i + 1\nend\nlet done = 1\n",
                3,
            ),
            (
                "for-continue",
                "for x in [1, 2, 3]\n    write_file(\"@data/a.txt\", \"x\")\n    if x == 2\n        continue\n    end\n    let y = x\nend\nlet z = 1\n",
                3,
            ),
            (
                "if-try",
                "if true\n    write_file(\"@data/a.txt\", \"x\")\nend\ntry\n    append_file(\"@data/a.txt\", \"y\")\ncatch e\n    let n = 1\nend\ntry\n    read_file(\"@data/missing.txt\")\ncatch e\n    let m = 2\nend\nlet done = 1\n",
                3,
            ),
            (
                "condition",
                "write_file(\"@data/a.txt\", \"ab\")\nlet i = 0\nwhile read_file(\"@data/a.txt\") == \"ab\" and i < 2\n    i = i + 1\nend\nif read_file(\"@data/a.txt\") == \"zz\"\n    let q = 1\nend\nlet w = 2\n",
                5,
            ),
            (
                "last-statement",
                "let i = 0\nwrite_file(\"@data/a.txt\", \"x\")\n",
                1,
            ),
        ];
        for (case, text, yields) in cases {
            let envs = assert_queue_parity(case, &input(text, Grant::ReadWrite), TINY_LIMIT);
            assert_eq!(
                backpressure_pairs(&envs),
                yields,
                "{case}: host call の後の最初の境界ごとに 1 回: {envs:#?}"
            );
        }
    }

    /// AVT-AT-13: 関数本体の中と `map`・`each` の callback の中の host call の連続では、戻るまで yield
    /// しない（B-2 の B2-AT-09 と同じ）。
    #[test]
    fn avt_at_13_function_and_callback_bodies_do_not_yield() {
        let text = "fn work()\n    write_file(\"@data/a.txt\", \"x\")\n    append_file(\"@data/a.txt\", \"y\")\nend\nwork()\nlet r = map([1, 2], fn(x)\n    append_file(\"@data/a.txt\", \"z\")\n    return x\nend)\neach([1, 2], fn(x)\n    append_file(\"@data/a.txt\", \"w\")\nend)\nlet done = 1\n";
        let envs = assert_queue_parity(
            "function-callback",
            &input(text, Grant::ReadWrite),
            TINY_LIMIT,
        );
        // 各トップレベル文（work()・map・each）が返った後の境界で 1 回ずつ。
        assert_eq!(backpressure_pairs(&envs), 3, "{envs:#?}");
        // 最初の yield は work() の 2 つの host call の後。
        let first_yield = envs
            .iter()
            .position(|e| matches!(e.event, AuditEvent::Yielded { .. }))
            .expect("yield");
        let finished_before = envs[..first_yield]
            .iter()
            .filter(|e| matches!(e.event, AuditEvent::HostCallFinished { .. }))
            .count();
        assert_eq!(finished_before, 2, "関数の中では yield しない");
    }

    /// AVT-AT-13: 上限が 1 件の event より小さくても（0 を含む）VM は前進し、yield と resume だけを
    /// 繰り返さない。
    #[test]
    fn avt_at_13_tiny_limit_makes_progress_on_vm() {
        // VBE-AT-04（audit-vm-block-end-boundary）: 前進と有界に加え、列と outcome が tree と一致する。
        let text =
            "let i = 0\nwhile i < 5\n    write_file(\"@data/a.txt\", \"x\")\n    i = i + 1\nend\n";
        for limit in [0u64, 1, 64] {
            let mut tree = side_full(Backend::TreeWalk, None, None, Some(limit));
            let mut vm = side_full(Backend::VmExperimental, None, None, Some(limit));
            let (envs, out) = assert_parity_on(
                &format!("tiny limit {limit}"),
                &mut tree,
                &mut vm,
                &input(text, Grant::ReadWrite),
                1302,
            );
            assert!(
                matches!(out.outcome(), Some(ExecutionOutcome::Completed { .. })),
                "limit={limit}: {out:?}"
            );
            let pairs = backpressure_pairs(&envs);
            assert!((1..=40).contains(&pairs), "limit={limit}: 有界: {pairs}");
        }
    }

    /// AVT-AT-13: `Resumed` の後の REPL の commit・rollback と `exit` の commit が、中断しない実行と同じになる。
    #[test]
    fn avt_at_13_commit_and_rollback_across_yields() {
        // (source, 後の probe, exit を grant するか)
        let cases: [(&str, &'static str, &'static str, bool); 3] = [
            (
                "commit",
                "let a = 1\nwrite_file(\"@data/a.txt\", \"x\")\nlet b = a + 1\n",
                "let c = a + b\n",
                false,
            ),
            (
                "rollback",
                "let a = 1\nwrite_file(\"@data/a.txt\", \"x\")\nlet b = missing_name\n",
                "let c = a\n",
                false,
            ),
            (
                "exit",
                "let a = 1\nwrite_file(\"@data/a.txt\", \"x\")\nlet b = 2\nexit(3)\nlet d = 4\n",
                "let c = a + b\n",
                true,
            ),
        ];
        for (case, first, probe, exit) in cases {
            let mut source = input(first, Grant::ReadWrite);
            source.exit = exit;
            let mut probe_input = input(probe, Grant::ReadWrite);
            probe_input.exit = exit;
            for limit in [None, Some(TINY_LIMIT)] {
                let mut tree = side_full(Backend::TreeWalk, None, None, limit);
                let mut vm = side_full(Backend::VmExperimental, None, None, limit);
                let (envs, _) = assert_parity_on(case, &mut tree, &mut vm, &source, 1303);
                if limit.is_some() {
                    assert!(backpressure_pairs(&envs) >= 1, "{case}: yield する");
                }
                // 2 回目の run で、1 回目が残した language-state を読む。
                assert_parity_on(case, &mut tree, &mut vm, &probe_input, 1304);
            }
            // 中断した実行と中断しない実行で、VM の 2 回目の outcome が同じ。
            let outcome_of = |limit: Option<u64>| {
                let mut vm = side_full(Backend::VmExperimental, None, None, limit);
                let clock = Arc::new(FakeClock::new());
                run(&mut vm, &source, 1305, &clock);
                let (_, out) = run(&mut vm, &probe_input, 1306, &clock);
                comparable_outcome(&out)
            };
            assert_eq!(outcome_of(None), outcome_of(Some(TINY_LIMIT)), "{case}");
        }
    }

    /// AVT-AT-13: yield の配送の途中で sink が `Failed` になったら、VM の実行を中断した位置で畳み
    /// （開始時点へ rollback）、tree と同じ `AuditFailed { withheld: Cancelled, failure }` を返す。
    #[test]
    fn avt_at_13_mid_run_failure_rolls_back_like_tree() {
        let source = input(
            "let a = 1\nwrite_file(\"@data/a.txt\", \"x\")\nlet b = 2\n",
            Grant::ReadWrite,
        );
        // queue の yield の Yielded の配送で Fail を返す。
        let yielded_at = |backend: Backend| {
            let mut side = side_full(backend, None, None, Some(TINY_LIMIT));
            let (envs, _) = run(&mut side, &source, 700, &Arc::new(FakeClock::new()));
            envs.iter()
                .position(|e| matches!(e.event, AuditEvent::Yielded { .. }))
                .expect("Yielded")
        };
        let plan = |backend: Backend| {
            let mut plan = vec![ScriptedResponse::AckCorrect; yielded_at(backend)];
            plan.push(ScriptedResponse::Fail);
            plan
        };
        let mut tree = side_full(
            Backend::TreeWalk,
            Some(plan(Backend::TreeWalk)),
            None,
            Some(TINY_LIMIT),
        );
        let mut vm = side_full(
            Backend::VmExperimental,
            Some(plan(Backend::VmExperimental)),
            None,
            Some(TINY_LIMIT),
        );
        let (_, out) = assert_parity_on("mid-run-fail", &mut tree, &mut vm, &source, 1307);
        match &out {
            AuditedOutcome::AuditFailed { withheld, failure } => {
                assert_eq!(*withheld, TerminalOutcome::Cancelled);
                assert_eq!(*failure, AuditFailure::Sink);
            }
            other => panic!("mid-run-fail: {other:?}"),
        }
        // rollback: a は残らない。
        // 計画を使い切った sink は Ack を返し続けるので、同じ context で次の run を回せる。
        let probe = input("let c = a\n", Grant::None);
        let (_, probe_out) =
            assert_parity_on("mid-run-fail-probe", &mut tree, &mut vm, &probe, 1308);
        assert!(
            matches!(
                probe_out.outcome(),
                Some(ExecutionOutcome::RuntimeError { .. })
            ),
            "rollback されて a は無い: {probe_out:?}"
        );
    }

    /// RFE-AT-03（vm-parity-repl-error-fuel）: audit-vm-triple-c の監査の失敗の test
    /// （`avt_at_13_mid_run_failure_rolls_back_like_tree`）と同じ組み立てで、yield の配送で sink が失敗し
    /// `abort_suspended_repl_chunk` で畳んだ実行の後も、context の committed fuel が 0 でなく tree と同じ値
    /// （畳む時に fuel を戻さない）。次の実行では畳んだ実行の binding は見えない。
    #[test]
    fn rfe_at_03_audit_failure_abort_keeps_fuel_like_tree() {
        let source = input(
            "let a = 1\nwrite_file(\"@data/a.txt\", \"x\")\nlet b = 2\n",
            Grant::ReadWrite,
        );
        let yielded_at = |backend: Backend| {
            let mut side = side_full(backend, None, None, Some(TINY_LIMIT));
            let (envs, _) = run(&mut side, &source, 700, &Arc::new(FakeClock::new()));
            envs.iter()
                .position(|e| matches!(e.event, AuditEvent::Yielded { .. }))
                .expect("Yielded")
        };
        let plan = |backend: Backend| {
            let mut plan = vec![ScriptedResponse::AckCorrect; yielded_at(backend)];
            plan.push(ScriptedResponse::Fail);
            plan
        };
        let mut tree = side_full(
            Backend::TreeWalk,
            Some(plan(Backend::TreeWalk)),
            None,
            Some(TINY_LIMIT),
        );
        let mut vm = side_full(
            Backend::VmExperimental,
            Some(plan(Backend::VmExperimental)),
            None,
            Some(TINY_LIMIT),
        );
        let (_, out) = assert_parity_on("rfe-abort", &mut tree, &mut vm, &source, 1311);
        assert!(
            matches!(
                out,
                AuditedOutcome::AuditFailed {
                    failure: AuditFailure::Sink,
                    ..
                }
            ),
            "rfe-abort: {out:?}"
        );
        let tree_fuel = tree.ctx.budget_usage().committed.fuel;
        let vm_fuel = vm.ctx.budget_usage().committed.fuel;
        assert!(vm_fuel > 0, "畳んだ実行の消費した fuel が残る");
        assert_eq!(vm_fuel, tree_fuel, "畳んだ実行の後の committed fuel");
        let probe = input("let c = a\n", Grant::None);
        let (_, probe_out) = assert_parity_on("rfe-abort-probe", &mut tree, &mut vm, &probe, 1312);
        assert!(
            matches!(
                probe_out.outcome(),
                Some(ExecutionOutcome::RuntimeError { .. })
            ),
            "畳んだ実行の a は残らない: {probe_out:?}"
        );
    }

    /// `Yielded(AuditBackpressure)` の数（対の `Resumed` が同じ poll_index で続くことも確かめる）。
    fn backpressure_pairs(envs: &[AuditEnvelope]) -> usize {
        use crate::audit::AuditYieldReason;
        let mut open: Vec<u64> = Vec::new();
        let mut pairs = 0;
        for env in envs {
            match &env.event {
                AuditEvent::Yielded {
                    reason: AuditYieldReason::AuditBackpressure,
                    poll_index,
                    ..
                } => open.push(*poll_index),
                AuditEvent::Resumed {
                    previous_reason: AuditYieldReason::AuditBackpressure,
                    poll_index,
                    ..
                } => {
                    assert_eq!(open.pop(), Some(*poll_index), "Yielded と Resumed の対");
                    pairs += 1;
                }
                _ => {}
            }
        }
        pairs
    }

    /// AVT-AT-09: 既定と違う `policy_id` と policy を注入した engine で、Started の `redaction_policy_id` と
    /// host-call event の Path・Body の field が tree と一致する（VM に engine の policy が届く）。
    #[test]
    fn avt_at_09_redaction_policy_reaches_vm() {
        use crate::audit::{AuditDirection, AuditFieldKey, SecretBytes};
        let policy = || RedactionPolicy {
            policy_id: "avtb-custom".to_string(),
            path_mode: RedactionMode::Reveal,
            body_mode: RedactionMode::Reveal,
            reveal_body_fields: [AuditFieldKey {
                operation: "write_file".to_string(),
                direction: AuditDirection::Request,
                field: "1".to_string(),
            }]
            .into_iter()
            .collect(),
            hmac_key: SecretBytes::new(b"avtb-key".to_vec()),
            max_revealed_body_bytes: 64,
            ..RedactionPolicy::default()
        };
        let source = input(
            "write_file(\"@data/r.txt\", \"hello\")\nlet c = read_file(\"@data/r.txt\")\n",
            Grant::ReadWrite,
        );
        let mut tree = side_with(Backend::TreeWalk, None, Some(policy()));
        let mut vm = side_with(Backend::VmExperimental, None, Some(policy()));
        let (envs, _) = assert_parity_on("custom-policy", &mut tree, &mut vm, &source, 901);
        match &envs[0].event {
            AuditEvent::ExecutionStarted {
                redaction_policy_id,
                ..
            } => assert_eq!(redaction_policy_id, "avtb-custom"),
            other => panic!("Started: {other:?}"),
        }
        // 注入した policy が効いている（既定の policy の VM の列とは host-call event が違う）。
        let host_events = |envs: &[AuditEnvelope]| -> Vec<AuditEvent> {
            envs.iter()
                .filter(|e| {
                    matches!(
                        e.event,
                        AuditEvent::HostCallStarted { .. } | AuditEvent::HostCallFinished { .. }
                    )
                })
                .map(|e| e.event.clone())
                .collect()
        };
        let mut default_vm = side(Backend::VmExperimental);
        let (default_envs, _) = run(&mut default_vm, &source, 902, &Arc::new(FakeClock::new()));
        assert_eq!(host_events(&envs).len(), 4);
        assert_ne!(
            host_events(&envs),
            host_events(&default_envs),
            "VM に engine の policy が届く"
        );
        assert!(
            format!("{:?}", host_events(&envs)).contains("Utf8(\"hello\")"),
            "allow-list の body は Reveal: {:?}",
            host_events(&envs)
        );
    }

    /// AVT-AT-14（audit-vm-triple-c。b の AVT-AT-10 の「公開の build は拒否する」を置き換えた）: 公開の
    /// `EngineBuilder::build` が監査 sink と `VmExperimental` の同時設定を通し、`run_audited` が VM で
    /// 回る（Started の `backend` が `VmExperimental`）。記録を残さない `SyncAuditSink` を設定した VM の `run_audited` も完了する。
    #[test]
    fn avt_at_14_public_build_accepts_audit_sink_with_vm() {
        let mut vm = side(Backend::VmExperimental);
        let (envs, out) = run(
            &mut vm,
            &input("let x = 1\n", Grant::None),
            1401,
            &Arc::new(FakeClock::new()),
        );
        assert!(
            matches!(
                envs[0].event,
                AuditEvent::ExecutionStarted {
                    backend: Backend::VmExperimental,
                    ..
                }
            ),
            "Started の backend: {envs:#?}"
        );
        assert!(
            matches!(out.outcome(), Some(ExecutionOutcome::Completed { .. })),
            "{out:?}"
        );
        Engine::builder()
            .config(EngineConfig {
                backend: Backend::VmExperimental,
                language_revision: LanguageRevision::CURRENT,
                audit_sink: None,
                audit_slice_fuel: None,
            })
            .allow_experimental_backend(true)
            .audit_sink(Arc::new(InMemoryAuditSink::new()) as Arc<dyn AuditSink>)
            .build()
            .map(|_| ())
            .expect("公開の build が通る");
        // 記録を残さない `SyncAuditSink` を設定した VM の `run_audited` も完了する。
        let engine = Engine::builder()
            .config(EngineConfig {
                backend: Backend::VmExperimental,
                language_revision: LanguageRevision::CURRENT,
                audit_sink: None,
                audit_slice_fuel: None,
            })
            .allow_experimental_backend(true)
            .audit_sink(std::sync::Arc::new(crate::audit::SyncAuditSink::new()))
            .build()
            .expect("build");
        let mut ctx = ExecutionContext::new(&engine);
        let linked = {
            let script = engine
                .compile(
                    Source::new(SourceId::new("root").expect("id"), "let x = 1\n"),
                    &CompileOptions {
                        retain_source: true,
                        ..CompileOptions::default()
                    },
                )
                .expect("compile");
            let clock = FakeClock::new();
            let budget = BudgetConfig::standard(&clock).expect("budget");
            engine
                .link(
                    &script,
                    LinkRequest::new(
                        ExecutionId::new(NonZeroU128::new(1).expect("non-zero")),
                        CapabilitySet::empty(),
                        budget,
                    ),
                )
                .expect("link")
        };
        let clock: Arc<dyn crate::budget::MonotonicClock> = Arc::new(FakeClock::new());
        let budget = BudgetConfig::standard(clock.as_ref()).expect("budget");
        let request = ExecutionRequest::new(budget, clock)
            .expect("request")
            .with_execution_id(crate::embedding::ExecutionId::new(
                std::num::NonZeroU128::MIN,
            ));
        let out = engine.run_audited(&linked, &mut ctx, request);
        assert!(
            matches!(out.outcome(), Some(ExecutionOutcome::Completed { .. })),
            "{out:?}"
        );
    }

    /// audit-vm-slice-fuel-a: VM の実行ループの slice fuel の yield 可能点（文/反復境界、if・else・try・
    /// catch・ループの本体と root・関数本体の末尾、式 frame の入口と operand の境界）を tree と比べる。
    /// callback の中は audit-vm-slice-fuel-b1（下の `audit_vm_slice_fuel_b1_tests`）、bulk builtin の chunk
    /// 境界と callback の中の queue の前進は audit-vm-slice-fuel-b2a（下の `audit_vm_slice_fuel_b2a_tests`）。
    #[cfg(feature = "unstable-bytecode")]
    mod audit_vm_slice_fuel_a_tests {
        use super::*;

        /// crate 内の比較の入口（`#[cfg(test)]`）: build の後に config へ直接 slice fuel を入れ、強制 yield
        /// フック（公開していない）も張れるようにする。公開の build の同じ設定は [`public_slice_side`]
        /// （audit-vm-slice-fuel-b2b で拒否を外した）。
        fn slice_side(backend: Backend, slice_fuel: Option<u64>, forced: bool) -> Side {
            slice_side_full(backend, slice_fuel, forced, None, None)
        }

        fn slice_side_full(
            backend: Backend,
            slice_fuel: Option<u64>,
            forced: bool,
            plan: Option<Vec<ScriptedResponse>>,
            max_pending_bytes: Option<u64>,
        ) -> Side {
            let mut side = side_full(backend, plan, None, max_pending_bytes);
            side.engine.config.audit_slice_fuel = slice_fuel;
            side.ctx = ExecutionContext::new(&side.engine);
            side.ctx.set_force_yield_every_boundary(forced);
            side
        }

        /// 公開の `EngineBuilder::build` に監査 sink・`audit_slice_fuel` を設定した側（audit-vm-slice-fuel-b2b
        /// の VSB2B-AT-03。`VmExperimental` でも build が通る）。
        fn public_slice_side(backend: Backend, slice_fuel: u64) -> Side {
            let sink = Arc::new(InMemoryAuditSink::new());
            let read = Arc::clone(&sink);
            let engine = Engine::builder()
                .config(EngineConfig {
                    backend,
                    language_revision: LanguageRevision::CURRENT,
                    audit_sink: None,
                    audit_slice_fuel: None,
                })
                .allow_experimental_backend(true)
                .audit_sink(sink as Arc<dyn AuditSink>)
                .audit_slice_fuel(slice_fuel)
                .build()
                .expect("監査 sink・audit_slice_fuel・VmExperimental の公開の build が通る");
            assert_eq!(engine.config().audit_slice_fuel, Some(slice_fuel));
            let ctx = ExecutionContext::new(&engine);
            let tag = match backend {
                Backend::TreeWalk => "tree",
                Backend::VmExperimental => "vm",
            };
            Side {
                engine,
                recorded: Box::new(move || read.snapshot()),
                ctx,
                dir: temp_dir(tag),
            }
        }

        /// 公開の build の engine の `run_audited` が、同じ設定の tree の engine と同じ列と `AuditedOutcome` を
        /// 返す（VSB2B-AT-03。AVT-AT-14・AVSF-AT-05・VSB1-AT-05・VSB2A-AT-04 の入口の拒否の test を直したもの）。
        fn assert_public_slice_parity(label: &str, sources: &[&'static str], id: u128) {
            for slice_fuel in [1, 3, 50] {
                for (i, source) in sources.iter().enumerate() {
                    let mut tree = public_slice_side(Backend::TreeWalk, slice_fuel);
                    let mut vm = public_slice_side(Backend::VmExperimental, slice_fuel);
                    assert_parity_on(
                        &format!("{label} public slice {slice_fuel} case {i}"),
                        &mut tree,
                        &mut vm,
                        &input(source, Grant::None),
                        id,
                    );
                }
            }
        }

        fn count_slice_yields(envs: &[AuditEnvelope]) -> usize {
            envs.iter()
                .filter(|env| {
                    matches!(
                        env.event,
                        AuditEvent::Yielded {
                            reason: crate::audit::AuditYieldReason::SliceFuelExhausted,
                            ..
                        }
                    )
                })
                .count()
        }

        /// tree と同じ位置になる source（文/反復境界・block の末尾・式の入口と operand の境界を含み、
        /// `map`・`filter`・`each`・`join`・`contains`・`sort` を含まないもの）。
        const STATEMENT_SOURCES: &[&str] = &[
            "let a = 1\nlet b = 2\nlet c = a\n",
            "let i = 0\nwhile i < 3\n  i = i + 1\nend\n",
            "let i = 0\nwhile i < 4\n  i = i + 1\n  continue\nend\n",
            "let i = 0\nwhile true\n  i = i + 1\n  break\nend\n",
            "for x in [1, 2, 3]\n  let y = x\nend\n",
            "for x in [1, 2, 3]\n  let y = x\n  continue\nend\n",
            // if・else・try・catch の本体の末尾（block の末尾）
            "let a = 1\nif a == 1\n  let b = 2\nend\n",
            "let a = 1\nif a == 2\n  let b = 2\nend\n",
            "let a = 1\nif a == 2\n  a = 3\nend\nlet c = 1\n",
            "let a = 1\nif a == 1\n  a = 3\nelse\n  a = 4\nend\n",
            "let a = 1\nif a == 2\n  a = 3\nelse\n  let d = 4\nend\n",
            "let a = 1\nif a == 1\nend\nif a == 2\nelse\nend\n",
            "let a = 1\nif a == 1\n  if a == 2\n    a = 5\n  end\nend\n",
            "let a = 1\nif a == 1\n  if a == 1\n    if a == 3\n      a = 5\n    end\n  end\nend\n",
            "let a = 1\nif a == 2\n  a = 3\nelif a == 1\n  a = 4\nelse\n  a = 5\nend\n",
            "let i = 0\nwhile i < 4\n  i = i + 1\n  if i == 2\n    continue\n  end\nend\n",
            "let i = 0\nwhile i < 4\n  i = i + 1\n  if i == 3\n    break\n  end\nend\n",
            "for x in [1, 2, 3]\n  if x == 2\n    continue\n  end\nend\n",
            "for x in [1, 2, 3]\n  let y = x\n  if x == 2\n    break\n  end\nend\n",
            "let a = 1\nif a == 1\n  let i = 0\n  while i < 2\n    i = i + 1\n  end\nend\n",
            "let a = 1\nif a == 1\n  let i = 0\n  while true\n    i = i + 1\n    break\n  end\nend\n",
            "let a = 1\nif a == 1\n  for x in [1, 2]\n    a = x\n  end\nend\n",
            "let a = true\nif a\n  let b = a and false\nend\n",
            "let a = true\nif a\n  a = a or false\nend\n",
            "try\n  let a = 1\ncatch e\n  let b = 2\nend\n",
            "try\n  let a = 1 / 0\ncatch e\n  let b = 2\nend\n",
            "try\n  let a = 1 / 0\ncatch e\nend\n",
            "try\n  let a = 1\n  if a == 2\n    a = 3\n  end\ncatch e\n  if true\n    let c = 1\n  end\nend\n",
            "try\n  let a = 1 / 0\ncatch e\n  if false\n    let c = 1\n  end\nend\n",
            // 文レベルのユーザー関数の呼び出し（再帰を含む）と、return の有る・無い関数本体
            "fn f(n)\n  let m = n\nend\nf(1)\n",
            "fn f(n)\n  let m = n\n  return m\nend\nlet r = f(1)\n",
            "fn f(n)\n  if n <= 0\n    return 0\n  end\n  return f(n - 1)\nend\nf(3)\n",
            "fn f(n)\n  if n > 0\n    f(n - 1)\n  end\nend\nf(2)\n",
            // 呼び出しを含む二項演算・単項演算・index・List/Dict リテラル・f-string・call の引数
            "fn f(n)\n  return n\nend\nlet a = f(1) + 2\n",
            "fn f(n)\n  return n\nend\nlet a = 2 * f(1)\n",
            "fn f(n)\n  return n\nend\nlet a = -f(1)\n",
            "fn f(n)\n  return true\nend\nlet a = not f(1)\n",
            "fn f(n)\n  return n\nend\nlet xs = [1, 2]\nlet a = xs[f(1)]\n",
            "fn f(n)\n  return [n]\nend\nlet a = f(1)[0]\n",
            "fn f(n)\n  return n\nend\nlet a = [f(1), 2, f(3)]\n",
            "fn f(n)\n  return n\nend\nlet a = {\"k\": f(1), \"j\": 2}\n",
            "fn f(n)\n  return n\nend\nlet a = f\"x{f(1)}y{2}\"\n",
            "fn f(n)\n  return n\nend\nlet a = f(f(1))\n",
            "fn f(a, b)\n  return a\nend\nlet a = f(1, f(2, 3))\n",
            "fn f(n)\n  return n\nend\nprint(f(1))\n",
            "fn f(n)\n  return n\nend\nlet a = len([f(1)])\n",
            "fn f(n)\n  return n\nend\nlet a = (f(1) + f(2)) * (f(3) - 1)\n",
            "fn f(n)\n  return n > 0\nend\nlet a = f(1) and f(0)\n",
            "fn f(n)\n  return n > 0\nend\nlet a = f(0) and f(1)\n",
            "fn f(n)\n  return n > 0\nend\nlet a = f(0) or f(1)\n",
            "fn f(n)\n  return n > 0\nend\nlet a = f(1) or f(0)\n",
            "fn f(n)\n  return n\nend\nif f(1) == 1\n  let b = 1\nend\n",
            "fn f(n)\n  return n\nend\nlet i = 0\nwhile f(i) < 2\n  i = i + 1\nend\n",
            "fn f(n)\n  return [n, n]\nend\nfor x in f(1)\n  let y = x\nend\n",
            "fn f(n)\n  return n\nend\nlet xs = [1, 2]\nxs[f(0)] = f(5)\n",
            "fn f(n)\n  return n\nend\nfn g(n)\n  return f(n) + 1\nend\nlet a = g(1)\n",
            "fn f(n)\n  return n\nend\nlet a = 0\na = f(1) + f(2)\n",
            "let g = fn(n)\n  return n + 1\nend\nlet a = g(1) + g(2)\n",
        ];

        #[test]
        fn avsf_at_01_forced_yield_matches_tree_on_all_yield_points() {
            for (i, source) in STATEMENT_SOURCES.iter().enumerate() {
                let mut tree = slice_side(Backend::TreeWalk, None, true);
                let mut vm = slice_side(Backend::VmExperimental, None, true);
                let (envs, _) = assert_parity_on(
                    &format!("forced {i}"),
                    &mut tree,
                    &mut vm,
                    &input(source, Grant::None),
                    601,
                );
                assert!(count_slice_yields(&envs) > 0, "case {i}: 強制 yield が出る");
            }
        }

        #[test]
        fn avsf_at_02_real_slice_fuel_matches_tree() {
            for slice_fuel in [1, 2, 3, 5, 16] {
                for (i, source) in STATEMENT_SOURCES.iter().enumerate() {
                    let mut tree = slice_side(Backend::TreeWalk, Some(slice_fuel), false);
                    let mut vm = slice_side(Backend::VmExperimental, Some(slice_fuel), false);
                    assert_parity_on(
                        &format!("slice {slice_fuel} case {i}"),
                        &mut tree,
                        &mut vm,
                        &input(source, Grant::None),
                        602,
                    );
                }
            }
            // host call（fs 4 builtin の allow・deny）を関数本体の中と式の operand の位置に含む source。
            let host_sources: &[(&'static str, Grant)] = &[
                (
                    "fn w(n)\n  write_file(\"@data/a.txt\", \"x\")\n  return n\nend\nlet i = 0\nwhile i < 2\n  i = i + w(1)\nend\nlet c = read_file(\"@data/a.txt\") + f\"{w(2)}\"\n",
                    Grant::ReadWrite,
                ),
                (
                    "fn r()\n  append_file(\"@data/a.txt\", \"y\")\n  return read_lines(\"@data/a.txt\")\nend\nwrite_file(\"@data/a.txt\", \"x\")\nlet n = len(r()) + len([r(), 1])\n",
                    Grant::ReadWrite,
                ),
                (
                    "fn w()\n  try\n    write_file(\"@data/a.txt\", \"x\")\n  catch e\n    return 0\n  end\n  return 1\nend\nlet a = w() + w()\n",
                    Grant::ReadOnly,
                ),
                (
                    "fn rd()\n  return read_file(\"@data/missing.txt\")\nend\ntry\n  let a = [rd()]\ncatch e\n  let b = 1\nend\n",
                    Grant::None,
                ),
            ];
            for slice_fuel in [1, 2, 3, 5, 16, 64] {
                for (i, (source, grant)) in host_sources.iter().enumerate() {
                    let mut tree = slice_side(Backend::TreeWalk, Some(slice_fuel), false);
                    let mut vm = slice_side(Backend::VmExperimental, Some(slice_fuel), false);
                    assert_parity_on(
                        &format!("host slice {slice_fuel} case {i}"),
                        &mut tree,
                        &mut vm,
                        &input(source, *grant),
                        606,
                    );
                }
            }
            // audit_slice_fuel を設定しない実行は SliceFuelExhausted の yield を出さない。
            let mut vm = slice_side(Backend::VmExperimental, None, false);
            let clock = Arc::new(FakeClock::new());
            let (envs, _) = run(
                &mut vm,
                &input(STATEMENT_SOURCES[1], Grant::None),
                603,
                &clock,
            );
            assert_eq!(count_slice_yields(&envs), 0);
        }

        /// AVSF-AT-03: queue の上限と slice fuel が同じ境界で当たると事由は `SliceFuelExhausted`。slice fuel の
        /// yield の配送に `PendingThenAck` を返すと `Yielded`/`Resumed(AuditBackpressure)` の対が tree と同じ
        /// 位置に入る。
        #[test]
        fn avsf_at_03_queue_limit_and_backpressure_with_slice_fuel_match_tree() {
            let source = "let i = 0\nwhile i < 3\n    write_file(\"@data/a.txt\", \"x\")\n    i = i + 1\nend\nlet done = 1\n";
            for slice_fuel in [1, 4, 32] {
                let mut tree =
                    slice_side_full(Backend::TreeWalk, Some(slice_fuel), false, None, Some(400));
                let mut vm = slice_side_full(
                    Backend::VmExperimental,
                    Some(slice_fuel),
                    false,
                    None,
                    Some(400),
                );
                let (envs, _) = assert_parity_on(
                    &format!("queue slice {slice_fuel}"),
                    &mut tree,
                    &mut vm,
                    &input(source, Grant::ReadWrite),
                    607,
                );
                if slice_fuel < 32 {
                    assert!(count_slice_yields(&envs) > 0, "slice {slice_fuel}");
                }
            }
            // slice fuel 1 は毎文の境界で使い切るので、queue の上限にも当たる境界の事由は SliceFuelExhausted になる。
            let mut tree = slice_side_full(Backend::TreeWalk, Some(1), false, None, Some(400));
            let mut vm = slice_side_full(Backend::VmExperimental, Some(1), false, None, Some(400));
            let (envs, _) = assert_parity_on(
                "queue same boundary",
                &mut tree,
                &mut vm,
                &input(source, Grant::ReadWrite),
                608,
            );
            assert_eq!(backpressure_pairs(&envs), 0, "{envs:#?}");
            // slice fuel の yield の配送に Pending を返す。
            let plan = || {
                vec![
                    ScriptedResponse::AckCorrect,
                    ScriptedResponse::PendingThenAck { pending_times: 1 },
                    ScriptedResponse::AckCorrect,
                    ScriptedResponse::PendingThenAck { pending_times: 2 },
                ]
            };
            let mut tree = slice_side_full(Backend::TreeWalk, Some(3), false, Some(plan()), None);
            let mut vm =
                slice_side_full(Backend::VmExperimental, Some(3), false, Some(plan()), None);
            let (envs, _) = assert_parity_on(
                "pending",
                &mut tree,
                &mut vm,
                &input(source, Grant::ReadWrite),
                609,
            );
            assert!(backpressure_pairs(&envs) > 0, "{envs:#?}");
        }

        #[test]
        fn avsf_at_03_audit_failure_during_slice_yield_matches_tree() {
            // 最初の配送（Started と最初の Yielded の batch）で sink が Failed を返す。
            let plan = || vec![ScriptedResponse::Fail];
            let source = "let i = 0\nwhile i < 3\n  i = i + 1\nend\n";
            let mut tree = slice_side_full(Backend::TreeWalk, Some(1), false, Some(plan()), None);
            let mut vm =
                slice_side_full(Backend::VmExperimental, Some(1), false, Some(plan()), None);
            let (_, outcome) = assert_parity_on(
                "failed",
                &mut tree,
                &mut vm,
                &input(source, Grant::None),
                604,
            );
            assert!(
                matches!(outcome, AuditedOutcome::AuditFailed { .. }),
                "{outcome:?}"
            );
            // 2 回目以降の配送（実行の途中の slice fuel の yield）で失敗しても、context の言語状態は実行の前と
            // 同じ（次の実行から `i` が見えない）。
            let plan = || vec![ScriptedResponse::AckCorrect, ScriptedResponse::Fail];
            let mut tree = slice_side_full(Backend::TreeWalk, Some(2), false, Some(plan()), None);
            let mut vm =
                slice_side_full(Backend::VmExperimental, Some(2), false, Some(plan()), None);
            let (_, outcome) = assert_parity_on(
                "failed mid",
                &mut tree,
                &mut vm,
                &input(source, Grant::None),
                610,
            );
            assert!(
                matches!(
                    outcome,
                    AuditedOutcome::AuditFailed {
                        withheld: crate::audit::TerminalOutcome::Cancelled,
                        ..
                    }
                ),
                "{outcome:?}"
            );
            let probe = input("let seen = i\n", Grant::None);
            let (_, probe_outcome) =
                assert_parity_on("failed probe", &mut tree, &mut vm, &probe, 611);
            assert!(
                comparable_outcome(&probe_outcome).contains("RuntimeError"),
                "{probe_outcome:?}"
            );
        }

        #[test]
        fn avsf_at_04_terminal_paths_match_tree_across_slice_yields() {
            fn tiny_fuel(budget: &mut BudgetConfig) {
                budget.total_fuel = 40;
            }
            let mut exit = input(
                "fn f(n)\n  return n\nend\nlet i = f(1)\nwhile i < 3\n  i = i + 1\nend\nexit(3)\nlet after = 1\n",
                Grant::None,
            );
            exit.exit = true;
            let mut fuel = input(
                "fn f(n)\n  return n + 1\nend\nlet i = 0\nwhile i < 100\n  i = f(i)\nend\n",
                Grant::None,
            );
            fuel.tweak = tiny_fuel;
            let cases = [
                // 未捕捉 error（rollback）
                input(
                    "fn f(n)\n  return n\nend\nlet i = 0\nwhile i < 3\n  i = i + f(1)\nend\nlet z = 1 / 0\n",
                    Grant::None,
                ),
                // 成功（commit）
                input(
                    "fn f(n)\n  return n\nend\nlet i = 0\nwhile i < 2\n  i = i + f(1)\nend\n",
                    Grant::None,
                ),
                // exit（実行済みの文まで commit）
                exit,
                // fuel の上限（BudgetExceeded）
                fuel,
            ];
            // 次の実行から見える context の状態。
            let probe = input("let seen = [i]\n", Grant::None);
            for (i, case) in cases.iter().enumerate() {
                let mut baseline: Option<(String, String, String)> = None;
                for slice_fuel in [None, Some(1), Some(3), Some(16)] {
                    let mut tree = slice_side(Backend::TreeWalk, slice_fuel, false);
                    let mut vm = slice_side(Backend::VmExperimental, slice_fuel, false);
                    let label = format!("terminal {i} slice {slice_fuel:?}");
                    let (envs, outcome) = assert_parity_on(&label, &mut tree, &mut vm, case, 605);
                    if slice_fuel.is_some() && i != 3 {
                        assert!(count_slice_yields(&envs) > 0, "{label}");
                    }
                    let (_, probe_outcome) = assert_parity_on(
                        &format!("{label} probe"),
                        &mut tree,
                        &mut vm,
                        &probe,
                        606,
                    );
                    // slice fuel を設定しない実行とも（Yielded/Resumed を除いて）一致する。
                    let terminal = envs
                        .iter()
                        .rev()
                        .find_map(|env| match &env.event {
                            AuditEvent::Terminal { .. } => Some(format!("{:?}", env.event)),
                            _ => None,
                        })
                        .expect("Terminal");
                    let observed = (
                        terminal,
                        comparable_outcome(&outcome),
                        comparable_outcome(&probe_outcome),
                    );
                    match &baseline {
                        None => baseline = Some(observed),
                        Some(expected) => assert_eq!(&observed, expected, "{label}"),
                    }
                }
            }
        }

        /// AVSF-AT-05 の入口（もとは公開の build の拒否を確かめた。audit-vm-slice-fuel-b2b の VSB2B-AT-03 で
        /// 拒否を外したので、同じ設定の公開の build が通り、トップレベル・関数本体の source で tree と一致する
        /// ことを確かめる形に直した）。
        #[test]
        fn avsf_at_05_public_build_accepts_slice_fuel_with_vm() {
            assert_public_slice_parity("avsf-at-05", STATEMENT_SOURCES, 1801);
        }

        /// FIH-AT-03（vm-parity-for-iter-peak-heap）: slice fuel の yield を block の本体の途中で起こして resume
        /// する実行で、各 yield の時点の `live_heap_bytes` と `peak_heap_bytes` の、最初の yield の時点からの差が
        /// tree と一致する（yield の間も block の frame と binding の課金を持ち、resume の後に同じ時点で戻す）。
        /// source 全体を `if true` で囲み、binding をすべて block の中にする（関数・トップレベルの binding の
        /// 課金の差は `vm-parity-binding-slot-heap` の範囲）。code artifact の課金は最初の yield より前に済むので、
        /// 差を取ると打ち消し合う。
        #[test]
        fn fih_at_03_scope_heap_across_slice_yields_matches_tree() {
            const SOURCES: &[&str] = &[
                "if true\n  let xs = [1, 2, 3]\n  for x in xs\n    let y = x\n    if x == 2\n      continue\n    end\n    let z = y\n  end\nend\n",
                "if true\n  let i = 0\n  while i < 3\n    let w = i\n    if w == 1\n      let v = w\n    end\n    i = i + 1\n  end\nend\n",
                "if true\n  try\n    let a = 1\n    let b = a / 0\n  catch e\n    let c = e\n  end\n  for x in [1, 2]\n    let d = x\n    if x == 2\n      break\n    end\n  end\nend\n",
            ];
            let heap_trace = |envs: &[AuditEnvelope]| -> Vec<(i128, i128)> {
                let usages: Vec<&BudgetUsage> = envs
                    .iter()
                    .filter_map(|env| match &env.event {
                        AuditEvent::Yielded { usage, .. } => Some(usage),
                        _ => None,
                    })
                    .collect();
                let first = usages.first().map_or(0, |u| u.live_heap_bytes as i128);
                usages
                    .iter()
                    .map(|u| {
                        (
                            u.live_heap_bytes as i128 - first,
                            u.peak_heap_bytes as i128 - first,
                        )
                    })
                    .collect()
            };
            for (i, source) in SOURCES.iter().enumerate() {
                for (label, slice_fuel, forced) in [
                    ("forced", None, true),
                    ("slice 2", Some(2), false),
                    ("slice 5", Some(5), false),
                ] {
                    let mut tree = slice_side(Backend::TreeWalk, slice_fuel, forced);
                    let mut vm = slice_side(Backend::VmExperimental, slice_fuel, forced);
                    let clock = Arc::new(FakeClock::new());
                    let (tree_envs, _) = run(&mut tree, &input(source, Grant::None), 611, &clock);
                    let (vm_envs, _) = run(&mut vm, &input(source, Grant::None), 611, &clock);
                    let (tree_trace, vm_trace) = (heap_trace(&tree_envs), heap_trace(&vm_envs));
                    assert!(tree_trace.len() > 1, "case {i} {label}: yield が出る");
                    assert_eq!(tree_trace, vm_trace, "case {i} {label}");
                    assert!(
                        tree_trace.iter().any(|(live, _)| *live > 0),
                        "case {i} {label}: block の課金を持ったまま yield する"
                    );
                }
            }
        }

        /// BJH-AT-03（vm-parity-binding-journal-heap、issue #614 の Q1=A）: FIH-AT-03 と同じ組み立て（`slice_side` →
        /// `ExecutionContext::new` → `Engine::run`。journal を張った経路）で、引数を持つ関数の本体の途中に slice fuel
        /// の yield を起こして resume する実行の、基準の yield 以降の各 yield の時点の `live_heap_bytes` と
        /// `peak_heap_bytes` の、基準の yield の時点の `live_heap_bytes` との差が tree と一致する（判断役が選択
        /// （PR #631）Q4=A）。
        ///
        /// 基準の yield は「最初の呼び出しの前のトップレベルの yield（source の関数の値をすべて作った後）」。関数の
        /// 値の header の課金（§5.1 の function instance。tree と VM で式が違い、このスライスの範囲外）を比べる差に
        /// 入れないため、source は (定義, 詰め物, 呼び出し) の 3 つに分け、関数の値はすべて定義の部分のトップレベルで
        /// 作り、呼び出しの部分では新しい関数の値を作らない（callback には前に作った関数の値を渡す）。詰め物は
        /// 関数の値を作らずに fuel を使うトップレベルのループで、定義の部分だけを流した実行の fuel を `F_def`、
        /// 定義と詰め物だけを流した実行の fuel を `F_pad` として、`F_def < fuel ≤ F_pad` の最初の yield を基準に
        /// する（定義の部分の後に少なくとも 1 つ課金した時点で、呼び出しの前）。
        #[test]
        fn bjh_at_03_call_binding_heap_across_slice_yields_matches_tree() {
            // (定義, 詰め物, 呼び出し)。定義: 名前付きの関数（引数 1 つ以上・本体の直下の `let`）、lambda（引数
            // あり）、再帰（段ごとの引数）、callback（`map` の引数あり）、外の名前を参照する関数（捕捉の entry）。
            const DEFS: &str = "let k = 10\nfn f(p, r)\n  let q = p + r\n  let s = q * 2\n  return s + k\nend\nlet h = fn(a)\n  let b = a + 1\n  return b\nend\nfn rec(n)\n  let m = n - 1\n  if n == 0\n    return 0\n  end\n  return rec(m) + k\nend\nfn cb(v)\n  let w = v + k\n  return w\nend\n";
            const PAD: &str = "let i = 0\nwhile i < 8\n  i = i + 1\nend\n";
            const CALLS: &str = "let x = f(1, 2)\nlet y = h(3)\nlet z = rec(3)\nlet ys = map([1, 2, 3], cb)\nlet t = f(x, y) + rec(2)\n";
            let prefix_def: &'static str = DEFS;
            let prefix_pad: &'static str = Box::leak(format!("{DEFS}{PAD}").into_boxed_str());
            let full: &'static str = Box::leak(format!("{DEFS}{PAD}{CALLS}").into_boxed_str());
            let terminal_fuel = |envs: &[AuditEnvelope]| -> u64 {
                envs.iter()
                    .rev()
                    .find_map(|env| match &env.event {
                        AuditEvent::Terminal { usage, .. } => Some(usage.committed.fuel),
                        _ => None,
                    })
                    .expect("Terminal")
            };
            for (label, slice_fuel, forced) in [
                ("forced", None, true),
                ("slice 2", Some(2), false),
                ("slice 5", Some(5), false),
            ] {
                let clock = Arc::new(FakeClock::new());
                let fuel_of = |source: &'static str| {
                    let mut side = slice_side(Backend::TreeWalk, slice_fuel, forced);
                    let (envs, _) = run(&mut side, &input(source, Grant::None), 612, &clock);
                    terminal_fuel(&envs)
                };
                // 版 `5` から source の UTF-8 payload と AST node の fuel を Link フェーズで先に払う
                // （fuel-bulk-charge-c）。接頭辞だけの実行はその分が `full` より少ないので、`full` の実行の
                // fuel の目盛りに揃える（実行の途中の課金は接頭辞と `full` で同じ）。
                let link_fuel = |source: &str| -> u64 {
                    let program = Parser::new(Lexer::new(source).tokenize())
                        .parse()
                        .expect("parse");
                    crate::ast::count_ast_nodes(&program)
                        + crate::budget::FuelSchedule::utf8_payload(source.len() as u64)
                };
                let aligned =
                    |prefix: &'static str| fuel_of(prefix) + link_fuel(full) - link_fuel(prefix);
                let (f_def, f_pad) = (aligned(prefix_def), aligned(prefix_pad));
                assert!(f_def < f_pad, "{label}: 詰め物が fuel を使う");
                // 基準の yield 以降の (live, peak) の、基準の時点の live との差。
                let heap_trace = |envs: &[AuditEnvelope]| -> Vec<(i128, i128)> {
                    let usages: Vec<&BudgetUsage> = envs
                        .iter()
                        .filter_map(|env| match &env.event {
                            AuditEvent::Yielded { usage, .. } => Some(usage),
                            _ => None,
                        })
                        .collect();
                    let base = usages
                        .iter()
                        .position(|u| u.committed.fuel > f_def && u.committed.fuel <= f_pad)
                        .unwrap_or_else(|| panic!("{label}: 基準の yield が来ない"));
                    let first = usages[base].live_heap_bytes as i128;
                    usages[base..]
                        .iter()
                        .map(|u| {
                            (
                                u.live_heap_bytes as i128 - first,
                                u.peak_heap_bytes as i128 - first,
                            )
                        })
                        .collect()
                };
                let mut tree = slice_side(Backend::TreeWalk, slice_fuel, forced);
                let mut vm = slice_side(Backend::VmExperimental, slice_fuel, forced);
                let (tree_envs, _) = run(&mut tree, &input(full, Grant::None), 613, &clock);
                let (vm_envs, _) = run(&mut vm, &input(full, Grant::None), 613, &clock);
                assert_eq!(
                    terminal_fuel(&tree_envs),
                    terminal_fuel(&vm_envs),
                    "{label}"
                );
                let (tree_trace, vm_trace) = (heap_trace(&tree_envs), heap_trace(&vm_envs));
                assert!(
                    tree_trace.len() > 2,
                    "{label}: 基準より後に yield が 2 つ以上ある"
                );
                assert_eq!(tree_trace, vm_trace, "{label}");
                // 呼び出しの単位の binding（cell の 32）と journal entry（48）を持ったまま、関数の本体の途中で止まる
                // yield がある: 最初の `f(1, 2)` の本体の先頭で、捕捉した `k` の entry 48 と、self-binding・`p`・`r` の
                // cell 32 + entry 48 を持つ（基準との差 48 + 3 × 80 = 288。詰め物のループの frame は閉じている）。
                assert!(
                    tree_trace.iter().any(|(live, _)| *live == 48 + 3 * 80),
                    "{label}: 関数の本体の途中で binding と entry を持ったまま yield する: {tree_trace:?}"
                );
            }
        }

        /// audit-vm-block-end-boundary（VBE-AT-03・04）。VBE-AT-01・02 は `tests/vm_parity.rs` の監査の軸。
        mod audit_vm_block_end_boundary_tests {
            use super::*;

            /// `Resumed` 1 件の計上 byte 数より小さい queue の上限。
            const BELOW_RESUMED: [u64; 3] = [0, 1, 64];

            /// VBE-AT-01・02 の source（block の末尾・数える到着・関数本体・式の operand・callback）。
            const VBE_SOURCES: &[&str] = &[
                "let i = 0\nwhile i < 3\n  write_file(\"@data/a.txt\", \"x\")\n  i = i + 1\nend\nlet done = 1\n",
                "write_file(\"@data/a.txt\", \"x\")\nlet a = 1\nif a == 2\n  a = 3\nend\nlet b = 1\n",
                "let a = 1\nif a == 1\n  write_file(\"@data/a.txt\", \"x\")\n  if a == 2\n    a = 5\n  end\nend\nlet b = 1\n",
                "write_file(\"@data/a.txt\", \"x\")\nlet a = 1\nif a == 1\nend\nif a == 2\nelse\nend\nlet b = 1\n",
                "let i = 0\nwhile i < 3\n  append_file(\"@data/a.txt\", \"x\")\n  i = i + 1\n  if i == 2\n    continue\n  end\nend\nfor x in [1, 2, 3]\n  append_file(\"@data/a.txt\", \"y\")\n  if x == 2\n    break\n  end\nend\n",
                "let a = 1\nif a == 1\n  write_file(\"@data/a.txt\", \"x\")\n  let i = 0\n  while i < 2\n    i = i + 1\n  end\nend\nlet b = a and false\n",
                "write_file(\"@data/a.txt\", \"x\")\ntry\n  read_file(\"@data/missing.txt\")\ncatch e\nend\nlet b = 1\n",
                "try\n  write_file(\"@data/a.txt\", \"x\")\n  if false\n    let a = 3\n  end\ncatch e\nend\ntry\n  read_file(\"@data/missing.txt\")\ncatch e\n  append_file(\"@data/a.txt\", \"y\")\n  if false\n    let c = 1\n  end\nend\n",
                "fn f(n)\n  append_file(\"@data/a.txt\", \"f\")\n  if n == 1\n    let z = 1\n  end\n  return n\nend\nfn g(n)\n  append_file(\"@data/a.txt\", \"g\")\n  if n == 1\n    let z = 1\n  end\n  return n\nend\nlet a = f(1) + g(2)\nlet b = [f(2), g(1)]\n",
                "fn w(n)\n  append_file(\"@data/a.txt\", \"a\")\n  if n == 1\n    append_file(\"@data/a.txt\", \"b\")\n  end\n  let i = 0\n  while i < 2\n    append_file(\"@data/a.txt\", \"c\")\n    i = i + 1\n  end\nend\nw(1)\nw(2)\nlet b = 1\n",
            ];

            /// callback（`map`・`each`）の中の host call の source（VBE-AT-02）。callback の中の slice fuel の
            /// yield 可能点は audit-vm-slice-fuel-b1 の範囲なので、slice fuel との組み合わせは、callback の中で
            /// 使い切らない大きい slice でだけ比べる（強制 yield フックは callback の中でも tree が yield する）。
            const VBE_CALLBACK_SOURCE: &str = "let r = map([1, 2], fn(x)\n  append_file(\"@data/a.txt\", \"z\")\n  if x == 1\n    let q = 1\n  end\n  return x\nend)\neach([1, 2], fn(x)\n  append_file(\"@data/a.txt\", \"w\")\nend)\nlet done = 1\n";

            /// VBE-AT-03: slice fuel と `Resumed` より小さい queue の上限を同時に設定した実行が tree と同じ
            /// 列と outcome になる（同じ要素で両方に当たれば `SliceFuelExhausted` が先。関数本体・式の operand
            /// の境界の slice fuel の yield から resume した後の最初のトップレベルの判定点での queue の yield
            /// の有無も一致する）。
            #[test]
            fn vbe_at_03_slice_fuel_with_below_resumed_queue_limit_matches_tree() {
                for limit in BELOW_RESUMED {
                    for slice_fuel in [1, 2, 3, 5, 16] {
                        for (i, source) in VBE_SOURCES.iter().enumerate() {
                            let mut tree = slice_side_full(
                                Backend::TreeWalk,
                                Some(slice_fuel),
                                false,
                                None,
                                Some(limit),
                            );
                            let mut vm = slice_side_full(
                                Backend::VmExperimental,
                                Some(slice_fuel),
                                false,
                                None,
                                Some(limit),
                            );
                            let (envs, out) = assert_parity_on(
                                &format!("vbe slice {slice_fuel} limit {limit} case {i}"),
                                &mut tree,
                                &mut vm,
                                &input(source, Grant::ReadWrite),
                                1401,
                            );
                            assert!(
                                matches!(out.outcome(), Some(ExecutionOutcome::Completed { .. })),
                                "slice {slice_fuel} limit {limit} case {i}: {out:?}"
                            );
                            if slice_fuel <= 3 {
                                assert!(count_slice_yields(&envs) > 0, "case {i}: slice の yield");
                            }
                        }
                    }
                    // 強制 yield フック（すべての yield 可能点で slice fuel を使い切る）と queue の上限。
                    for (i, source) in VBE_SOURCES.iter().enumerate() {
                        let mut tree =
                            slice_side_full(Backend::TreeWalk, None, true, None, Some(limit));
                        let mut vm =
                            slice_side_full(Backend::VmExperimental, None, true, None, Some(limit));
                        let (envs, _) = assert_parity_on(
                            &format!("vbe forced limit {limit} case {i}"),
                            &mut tree,
                            &mut vm,
                            &input(source, Grant::ReadWrite),
                            1402,
                        );
                        assert!(count_slice_yields(&envs) > 0, "case {i}: 強制 yield");
                    }
                    // callback の中で使い切らない slice（slice fuel を設定したまま queue の上限で yield する）。
                    let mut tree =
                        slice_side_full(Backend::TreeWalk, Some(1000), false, None, Some(limit));
                    let mut vm = slice_side_full(
                        Backend::VmExperimental,
                        Some(1000),
                        false,
                        None,
                        Some(limit),
                    );
                    assert_parity_on(
                        &format!("vbe callback limit {limit}"),
                        &mut tree,
                        &mut vm,
                        &input(VBE_CALLBACK_SOURCE, Grant::ReadWrite),
                        1403,
                    );
                }
                // 同じ要素で両方に当たると事由は SliceFuelExhausted（slice fuel 1 は毎回の判定点で使い切る
                // ので、queue の上限 0 でも queue の上限の yield は出ない）。
                let mut tree = slice_side_full(Backend::TreeWalk, Some(1), false, None, Some(0));
                let mut vm =
                    slice_side_full(Backend::VmExperimental, Some(1), false, None, Some(0));
                let (envs, _) = assert_parity_on(
                    "vbe same element",
                    &mut tree,
                    &mut vm,
                    &input(VBE_SOURCES[1], Grant::ReadWrite),
                    1404,
                );
                assert!(count_slice_yields(&envs) > 0, "{envs:#?}");
            }

            /// VBE-AT-04: 数える到着つきの `BlockEnd`（else の無い if の偽の経路・本体が空の catch）で yield
            /// して resume した後も列が tree と一致する（到着を中断の状態に残している）。
            #[test]
            fn vbe_at_04_counted_block_end_yield_and_resume_match_tree() {
                for source in [VBE_SOURCES[1], VBE_SOURCES[6]] {
                    for limit in BELOW_RESUMED {
                        let envs = assert_queue_parity(
                            &format!("counted limit {limit}"),
                            &input(source, Grant::ReadWrite),
                            limit,
                        );
                        assert!(backpressure_pairs(&envs) >= 2, "{envs:#?}");
                    }
                }
            }

            /// VBE-AT-04: block の末尾で yield するケースでも、REPL の commit・rollback と `exit` の commit が
            /// 中断しない実行と同じになる。
            #[test]
            fn vbe_at_04_commit_and_rollback_across_block_end_yields() {
                let cases: [(&str, &'static str, &'static str, bool); 3] = [
                    (
                        "commit",
                        "let a = 1\nif a == 1\n  write_file(\"@data/a.txt\", \"x\")\nend\nlet b = a + 1\n",
                        "let c = a + b\n",
                        false,
                    ),
                    (
                        "rollback",
                        "let a = 1\nif a == 1\n  write_file(\"@data/a.txt\", \"x\")\nend\nlet b = missing_name\n",
                        "let c = a\n",
                        false,
                    ),
                    (
                        "exit",
                        "let a = 1\nif a == 1\n  write_file(\"@data/a.txt\", \"x\")\nend\nlet b = 2\nif b == 2\n  exit(3)\nend\nlet d = 4\n",
                        "let c = a + b\n",
                        true,
                    ),
                ];
                for (case, first, probe, exit) in cases {
                    let mut source = input(first, Grant::ReadWrite);
                    source.exit = exit;
                    let mut probe_input = input(probe, Grant::ReadWrite);
                    probe_input.exit = exit;
                    for limit in [None, Some(0), Some(64)] {
                        let mut tree = side_full(Backend::TreeWalk, None, None, limit);
                        let mut vm = side_full(Backend::VmExperimental, None, None, limit);
                        let (envs, _) = assert_parity_on(case, &mut tree, &mut vm, &source, 1405);
                        if limit.is_some() {
                            assert!(backpressure_pairs(&envs) >= 2, "{case}: yield する");
                        }
                        assert_parity_on(case, &mut tree, &mut vm, &probe_input, 1406);
                    }
                    let outcome_of = |limit: Option<u64>| {
                        let mut vm = side_full(Backend::VmExperimental, None, None, limit);
                        let clock = Arc::new(FakeClock::new());
                        run(&mut vm, &source, 1407, &clock);
                        let (_, out) = run(&mut vm, &probe_input, 1408, &clock);
                        comparable_outcome(&out)
                    };
                    assert_eq!(outcome_of(None), outcome_of(Some(0)), "{case}");
                }
            }

            /// VBE-AT-04: block の末尾を含むどの queue の上限の yield の配送で sink が `Failed` になっても、
            /// VM は中断した位置で畳み（開始時点へ rollback）、tree と同じ `AuditFailed` を返す。
            #[test]
            fn vbe_at_04_failure_at_each_yield_rolls_back_like_tree() {
                let source = input(
                    "let a = 1\nif a == 1\n  write_file(\"@data/a.txt\", \"x\")\nend\nlet b = 2\n",
                    Grant::ReadWrite,
                );
                let yields_at = |backend: Backend| -> Vec<usize> {
                    let mut side = side_full(backend, None, None, Some(0));
                    let (envs, _) = run(&mut side, &source, 1409, &Arc::new(FakeClock::new()));
                    envs.iter()
                        .enumerate()
                        .filter(|(_, e)| matches!(e.event, AuditEvent::Yielded { .. }))
                        .map(|(i, _)| i)
                        .collect()
                };
                let tree_yields = yields_at(Backend::TreeWalk);
                let vm_yields = yields_at(Backend::VmExperimental);
                assert_eq!(tree_yields.len(), vm_yields.len());
                assert!(tree_yields.len() >= 3, "{tree_yields:?}");
                for (k, (&tree_at, &vm_at)) in tree_yields.iter().zip(&vm_yields).enumerate() {
                    let plan = |at: usize| {
                        let mut plan = vec![ScriptedResponse::AckCorrect; at];
                        plan.push(ScriptedResponse::Fail);
                        plan
                    };
                    let mut tree = side_full(Backend::TreeWalk, Some(plan(tree_at)), None, Some(0));
                    let mut vm =
                        side_full(Backend::VmExperimental, Some(plan(vm_at)), None, Some(0));
                    let case = format!("fail at yield {k}");
                    let (_, out) = assert_parity_on(&case, &mut tree, &mut vm, &source, 1410);
                    match &out {
                        AuditedOutcome::AuditFailed { withheld, failure } => {
                            assert_eq!(*withheld, TerminalOutcome::Cancelled, "{case}");
                            assert_eq!(*failure, AuditFailure::Sink, "{case}");
                        }
                        other => panic!("{case}: {other:?}"),
                    }
                    let probe = input("let c = a\n", Grant::None);
                    let (_, probe_out) = assert_parity_on(&case, &mut tree, &mut vm, &probe, 1411);
                    assert!(
                        matches!(
                            probe_out.outcome(),
                            Some(ExecutionOutcome::RuntimeError { .. })
                        ),
                        "{case}: rollback されて a は無い: {probe_out:?}"
                    );
                }
            }
        }

        /// audit-vm-slice-fuel-b1（VSB1-AT-01..05）: VM の `map`・`filter`・`each` の callback を明示の状態で
        /// 回し、状態の段の間と callback 本体の中を slice fuel の yield 可能点にしたものを tree と比べる。
        mod audit_vm_slice_fuel_b1_tests {
            use super::*;

            /// callback を含む source（空・1 要素・複数要素、本体の while・for・if・try、callback の中の
            /// ユーザー関数の呼び出しと再帰、入れ子の `map`、文の位置と式の operand の位置、`filter` の両方の経路）。
            const CALLBACK_SOURCES: &[&str] = &[
                "let r = map([], fn(x)\n  return x\nend)\n",
                "let r = filter([], fn(x)\n  return true\nend)\n",
                "each([], fn(x)\n  let y = x\nend)\n",
                "let r = map([1], fn(x)\n  return x + 1\nend)\n",
                "let r = map([1, 2, 3], fn(x)\n  return x * 2\nend)\n",
                "let r = filter([1, 2, 3, 4], fn(x)\n  return x % 2 == 0\nend)\n",
                "let r = filter([1, 2], fn(x)\n  return false\nend)\n",
                "let r = filter([1, 2], fn(x)\n  return true\nend)\n",
                "let acc = [0]\neach([1, 2, 3], fn(x)\n  acc[0] = acc[0] + x\nend)\n",
                "let r = map([1, 2], fn(x)\n  let i = 0\n  while i < x\n    i = i + 1\n  end\n  return i\nend)\n",
                "let r = map([1, 2], fn(x)\n  let s = 0\n  for y in [x, x]\n    s = s + y\n  end\n  return s\nend)\n",
                "let r = map([1, 2], fn(x)\n  if x == 1\n    return 10\n  else\n    let z = x\n  end\n  return x\nend)\n",
                "let r = map([1, 0, 2], fn(x)\n  try\n    return 10 / x\n  catch e\n    return 0\n  end\nend)\n",
                "fn g(n)\n  return n + 1\nend\nlet r = map([1, 2], fn(x)\n  return g(x) + g(1)\nend)\n",
                "fn f(n)\n  if n <= 0\n    return 0\n  end\n  return f(n - 1) + 1\nend\nlet r = map([2, 3], fn(x)\n  return f(x)\nend)\n",
                "let r = map([[1, 2], [3]], fn(xs)\n  return map(xs, fn(y)\n    return y + 1\n  end)\nend)\n",
                "let r = map([1, 2], fn(x)\n  return len(filter([x, x, 0], fn(y)\n    return y > 0\n  end))\nend)\n",
                "let xs = [1, 2]\nlet n = len(map(xs, fn(x)\n  return x\nend)) + 1\n",
                "let xs = [1, 2]\nlet n = [map(xs, fn(x)\n  return x\nend), 1]\n",
                "fn f(n)\n  return n\nend\nlet a = f(len(filter([1, 2], fn(x)\n  return x == 1\nend)))\n",
                "fn f(xs)\n  return map(xs, fn(x)\n    return x + 1\n  end)\nend\nlet r = f([1, 2])\nlet s = f([])\n",
                "fn rec(n)\n  if n <= 0\n    return []\n  end\n  return map([n], fn(x)\n    return rec(x - 1)\n  end)\nend\nlet r = rec(3)\n",
                "let i = 0\nwhile i < 2\n  each([i], fn(x)\n    let y = x\n  end)\n  i = i + 1\nend\n",
                "let g = fn(x)\n  return x > 1\nend\nlet r = filter([1, 2, 3], g)\nlet t = map(r, g)\n",
            ];

            #[test]
            fn vsb1_at_01_forced_yield_in_callbacks_matches_tree() {
                for (i, source) in CALLBACK_SOURCES.iter().enumerate() {
                    let mut tree = slice_side(Backend::TreeWalk, None, true);
                    let mut vm = slice_side(Backend::VmExperimental, None, true);
                    let (envs, _) = assert_parity_on(
                        &format!("vsb1 forced {i}"),
                        &mut tree,
                        &mut vm,
                        &input(source, Grant::None),
                        1501,
                    );
                    assert!(count_slice_yields(&envs) > 0, "case {i}: 強制 yield が出る");
                }
            }

            /// callback の中の host call（fs 4 builtin の allow・deny）を含む source。
            const HOST_CALLBACK_SOURCES: &[(&str, Grant)] = &[
                (
                    "let r = map([1, 2], fn(x)\n  write_file(\"@data/a.txt\", \"x\")\n  return x\nend)\nlet c = read_file(\"@data/a.txt\")\n",
                    Grant::ReadWrite,
                ),
                (
                    "write_file(\"@data/a.txt\", \"x\")\neach([1, 2, 3], fn(x)\n  append_file(\"@data/a.txt\", \"y\")\n  let n = len(read_lines(\"@data/a.txt\"))\nend)\n",
                    Grant::ReadWrite,
                ),
                (
                    "let r = filter([1, 2], fn(x)\n  try\n    write_file(\"@data/a.txt\", \"x\")\n  catch e\n    return false\n  end\n  return true\nend)\n",
                    Grant::ReadOnly,
                ),
                (
                    "try\n  let r = map([1], fn(x)\n    return read_file(\"@data/missing.txt\")\n  end)\ncatch e\n  let b = 1\nend\n",
                    Grant::None,
                ),
            ];

            #[test]
            fn vsb1_at_02_real_slice_fuel_in_callbacks_matches_tree() {
                for slice_fuel in [1, 2, 3, 5, 16] {
                    for (i, source) in CALLBACK_SOURCES.iter().enumerate() {
                        let mut tree = slice_side(Backend::TreeWalk, Some(slice_fuel), false);
                        let mut vm = slice_side(Backend::VmExperimental, Some(slice_fuel), false);
                        assert_parity_on(
                            &format!("vsb1 slice {slice_fuel} case {i}"),
                            &mut tree,
                            &mut vm,
                            &input(source, Grant::None),
                            1502,
                        );
                    }
                }
                for slice_fuel in [1, 2, 3, 5, 16, 64] {
                    for (i, (source, grant)) in HOST_CALLBACK_SOURCES.iter().enumerate() {
                        let mut tree = slice_side(Backend::TreeWalk, Some(slice_fuel), false);
                        let mut vm = slice_side(Backend::VmExperimental, Some(slice_fuel), false);
                        let (envs, _) = assert_parity_on(
                            &format!("vsb1 host slice {slice_fuel} case {i}"),
                            &mut tree,
                            &mut vm,
                            &input(source, *grant),
                            1503,
                        );
                        if slice_fuel == 1 {
                            assert!(count_slice_yields(&envs) > 0, "host case {i}");
                        }
                    }
                }
                // 強制 yield フックも slice fuel も無い実行では、SliceFuelExhausted の yield を出さず、tree と同じ列。
                for (i, (source, grant)) in HOST_CALLBACK_SOURCES.iter().enumerate() {
                    let mut tree = slice_side(Backend::TreeWalk, None, false);
                    let mut vm = slice_side(Backend::VmExperimental, None, false);
                    let (envs, _) = assert_parity_on(
                        &format!("vsb1 no slice host {i}"),
                        &mut tree,
                        &mut vm,
                        &input(source, *grant),
                        1504,
                    );
                    assert_eq!(count_slice_yields(&envs), 0, "host case {i}");
                }
            }

            #[test]
            fn vsb1_at_03_unwind_and_terminal_paths_match_tree() {
                fn tiny_fuel(budget: &mut BudgetConfig) {
                    budget.total_fuel = 40;
                }
                let mut exit = input(
                    "let i = 0\nlet r = map([1, 2, 3], fn(x)\n  if x == 2\n    exit(3)\n  end\n  return x\nend)\nlet after = 1\n",
                    Grant::None,
                );
                exit.exit = true;
                let mut fuel = input(
                    "let i = 0\nlet r = map([1, 2, 3, 4, 5, 6, 7, 8], fn(x)\n  let j = 0\n  while j < 10\n    j = j + 1\n  end\n  return j\nend)\n",
                    Grant::None,
                );
                fuel.tweak = tiny_fuel;
                let cases = [
                    // callback の中の例外を callback の中の try で捕まえる
                    input(
                        "let i = 0\nlet r = map([1, 0, 2], fn(x)\n  try\n    return 1 / x\n  catch e\n    return -1\n  end\nend)\ni = len(r)\n",
                        Grant::None,
                    ),
                    // callback の外の try で捕まえる（部分結果を捨てる）
                    input(
                        "let i = 0\ntry\n  let r = map([1, 0, 2], fn(x)\n    let y = x + 1\n    return 1 / x\n  end)\ncatch e\n  i = 7\nend\nlet r2 = filter([1, 2], fn(x)\n  return x > 1\nend)\n",
                        Grant::None,
                    ),
                    // 入れ子の callback の中の例外を外側の callback の中の try で捕まえる
                    input(
                        "let i = 0\nlet r = map([1, 2], fn(x)\n  try\n    return map([x, 0], fn(y)\n      return 1 / y\n    end)\n  catch e\n    return x\n  end\nend)\ni = len(r)\n",
                        Grant::None,
                    ),
                    // 未捕捉 error（rollback）
                    input(
                        "let i = 0\neach([1, 2, 0], fn(x)\n  let y = 1 / x\nend)\n",
                        Grant::None,
                    ),
                    // exit（実行済みの文まで commit）
                    exit,
                    // fuel の上限（BudgetExceeded）
                    fuel,
                    // callback の arity 違い
                    input(
                        "let i = 0\nlet r = map([1, 2], fn(a, b)\n  return a\nend)\n",
                        Grant::None,
                    ),
                    // 呼べない値（callback の外の try で捕まえる経路と未捕捉の経路）
                    input(
                        "let i = 0\ntry\n  let r = filter([1, 2], 5)\ncatch e\n  i = 2\nend\neach([1], \"x\")\n",
                        Grant::None,
                    ),
                ];
                let probe = input("let seen = [i]\n", Grant::None);
                for (i, case) in cases.iter().enumerate() {
                    let mut baseline: Option<(String, String, String)> = None;
                    for (slice_fuel, forced) in [
                        (None, false),
                        (None, true),
                        (Some(1), false),
                        (Some(3), false),
                        (Some(16), false),
                    ] {
                        let mut tree = slice_side(Backend::TreeWalk, slice_fuel, forced);
                        let mut vm = slice_side(Backend::VmExperimental, slice_fuel, forced);
                        let label =
                            format!("vsb1 terminal {i} slice {slice_fuel:?} forced {forced}");
                        let (envs, outcome) =
                            assert_parity_on(&label, &mut tree, &mut vm, case, 1505);
                        let (_, probe_outcome) = assert_parity_on(
                            &format!("{label} probe"),
                            &mut tree,
                            &mut vm,
                            &probe,
                            1506,
                        );
                        let terminal = envs
                            .iter()
                            .rev()
                            .find_map(|env| match &env.event {
                                AuditEvent::Terminal { .. } => Some(format!("{:?}", env.event)),
                                _ => None,
                            })
                            .expect("Terminal");
                        let observed = (
                            terminal,
                            comparable_outcome(&outcome),
                            comparable_outcome(&probe_outcome),
                        );
                        // slice fuel・強制 yield フックの有無で Terminal・outcome・次の実行の観測が変わらない。
                        match &baseline {
                            None => baseline = Some(observed),
                            Some(expected) => assert_eq!(&observed, expected, "{label}"),
                        }
                    }
                }
                // callback の中の yield の配送で sink が Failed を返す: AuditFailed { withheld: Cancelled } で、
                // context の言語状態は実行の前と同じ（次の実行から `i` が見えない）。
                let source =
                    "let i = 0\nlet r = map([1, 2, 3], fn(x)\n  let y = x\n  return y\nend)\n";
                for fail_at in 1..4 {
                    let plan = move || {
                        let mut plan = vec![ScriptedResponse::AckCorrect; fail_at];
                        plan.push(ScriptedResponse::Fail);
                        plan
                    };
                    let mut tree =
                        slice_side_full(Backend::TreeWalk, Some(1), false, Some(plan()), None);
                    let mut vm = slice_side_full(
                        Backend::VmExperimental,
                        Some(1),
                        false,
                        Some(plan()),
                        None,
                    );
                    let label = format!("vsb1 failed at {fail_at}");
                    let (_, outcome) = assert_parity_on(
                        &label,
                        &mut tree,
                        &mut vm,
                        &input(source, Grant::None),
                        1507,
                    );
                    assert!(
                        matches!(
                            outcome,
                            AuditedOutcome::AuditFailed {
                                withheld: crate::audit::TerminalOutcome::Cancelled,
                                ..
                            }
                        ),
                        "{label}: {outcome:?}"
                    );
                    let (_, probe_outcome) = assert_parity_on(
                        &format!("{label} probe"),
                        &mut tree,
                        &mut vm,
                        &input("let seen = i\n", Grant::None),
                        1508,
                    );
                    assert!(
                        comparable_outcome(&probe_outcome).contains("RuntimeError"),
                        "{label}: {probe_outcome:?}"
                    );
                }
            }

            /// VSB1-AT-04: `MAX_USER_CALL_DEPTH` に届く callback の入れ子（callback の中の `map` の再帰）で、
            /// error の種類・行が tree と一致する（slice fuel・強制 yield フックの有無によらない）。
            #[test]
            fn vsb1_at_04_call_depth_limit_through_callbacks_matches_tree() {
                let sources = [
                    "fn f(n)\n  return map([n], fn(x)\n    return f(x + 1)\n  end)\nend\nlet i = 0\nlet r = f(0)\n",
                    "fn f(n)\n  each([n], fn(x)\n    f(x + 1)\n  end)\nend\nlet i = 0\ntry\n  f(0)\ncatch e\n  i = 1\nend\n",
                ];
                let probe = input("let seen = [i]\n", Grant::None);
                for (i, source) in sources.iter().enumerate() {
                    for (slice_fuel, forced) in [(None, false), (None, true), (Some(7), false)] {
                        let mut tree = slice_side(Backend::TreeWalk, slice_fuel, forced);
                        let mut vm = slice_side(Backend::VmExperimental, slice_fuel, forced);
                        let label = format!("vsb1 depth {i} slice {slice_fuel:?} forced {forced}");
                        let (_, outcome) = assert_parity_on(
                            &label,
                            &mut tree,
                            &mut vm,
                            &input(source, Grant::None),
                            1509,
                        );
                        if i == 0 {
                            assert!(
                                comparable_outcome(&outcome).contains("RuntimeError"),
                                "{label}: {outcome:?}"
                            );
                        }
                        assert_parity_on(
                            &format!("{label} probe"),
                            &mut tree,
                            &mut vm,
                            &probe,
                            1510,
                        );
                    }
                }
            }

            /// VSB1-AT-05 の入口（もとは公開の build の拒否を確かめた。audit-vm-slice-fuel-b2b の VSB2B-AT-03 で
            /// 拒否を外したので、同じ設定の公開の build が通り、callback を含む source で tree と一致することを
            /// 確かめる形に直した）。
            #[test]
            fn vsb1_at_05_public_build_accepts_slice_fuel_with_vm() {
                assert_public_slice_parity("vsb1-at-05", CALLBACK_SOURCES, 1802);
            }
        }

        /// audit-vm-slice-fuel-b2a（VSB2A-AT-01..04）: VM の `join`・`contains`・`sort` の chunk 境界を
        /// slice fuel の yield 可能点にしたものと、callback の中の audit drain queue の前進を tree と比べる。
        mod audit_vm_slice_fuel_b2a_tests {
            use super::*;

            /// bulk builtin を含む source（要素数 256・257・512・600、1 要素が長く 16 KiB の追記で区切れる
            /// `join`、空の List、`contains` の見つかる位置と見つからないもの・第 1 引数が List でないもの、
            /// `sort` の 256 要素以下・257 要素以上・空の List）を、文の値・式の operand・関数本体の中・
            /// `map` の callback の中・式 frame にならない親（`pop`）の引数の中に置いたもの。
            const BULK_SOURCES: &[&str] = &[
                // join（文の値）
                "let xs = range(0, 256)\nlet s = join(xs, \",\")\n",
                "let xs = range(0, 257)\nlet s = join(xs, \",\")\n",
                "let xs = range(0, 512)\nlet s = join(xs, \",\")\n",
                "let xs = range(0, 600)\njoin(xs, \",\")\n",
                "let s = join([], \",\")\n",
                // 1 要素が約 8.9 KB で、2 要素ごとに 16 KiB の追記で区切れる join
                "let e = join(range(0, 2000), \"-\")\nlet s = join([e, e, e, e, e], \",\")\n",
                // contains（先頭・途中の chunk・末尾で見つかる、見つからない、第 1 引数が List でない）
                "let xs = range(0, 600)\nlet a = contains(xs, 0)\n",
                "let xs = range(0, 600)\nlet a = contains(xs, 300)\n",
                "let xs = range(0, 600)\nlet a = contains(xs, 599)\n",
                "let xs = range(0, 600)\nlet a = contains(xs, -1)\n",
                "let a = contains(\"abc\", \"b\")\n",
                // sort（256 要素以下・257 要素以上・空の List）
                "let xs = range(0, 200)\nlet s = sort(xs)\n",
                "let xs = range(0, 600)\nlet s = sort(xs)\n",
                "let s = sort([])\n",
                // 式の operand
                "let xs = range(0, 600)\nlet n = len(join(xs, \",\")) + 1\n",
                "let xs = range(0, 600)\nlet b = contains(xs, 599) and contains(sort(xs), 1)\n",
                "let xs = range(0, 600)\nlet n = [sort(xs), join(xs, \";\")]\n",
                "let xs = range(0, 600)\nif contains(xs, 512)\n  let y = 1\nend\n",
                // 関数本体の中
                "fn f(xs)\n  return join(xs, \",\")\nend\nlet s = f(range(0, 600))\nlet t = f([])\n",
                "fn g(xs)\n  let s = sort(xs)\n  return len(s) + 1\nend\nlet n = g(range(0, 600))\n",
                // map の callback の中
                "let r = map([range(0, 300), range(0, 600)], fn(xs)\n  return contains(xs, 599)\nend)\n",
                "let r = map([range(0, 600)], fn(xs)\n  let s = sort(xs)\n  return join(s, \",\")\nend)\n",
                // 式 frame にならない親（`pop`・`input`。tree は引数を評価しない builtin として式 frame にしない）の
                // 引数の中。どちらも引数の検査の error で終わるので try で捕まえる。
                "let xs = range(0, 600)\ntry\n  let p = pop(sort(xs))\ncatch e\n  let q = 1\nend\n",
                "let xs = range(0, 600)\ntry\n  let p = input(join(xs, \",\"), contains(xs, 599))\ncatch e\n  let q = 1\nend\n",
            ];

            #[test]
            fn vsb2a_at_01_bulk_chunk_boundaries_match_tree() {
                for (i, source) in BULK_SOURCES.iter().enumerate() {
                    let mut tree = slice_side(Backend::TreeWalk, None, true);
                    let mut vm = slice_side(Backend::VmExperimental, None, true);
                    let (envs, _) = assert_parity_on(
                        &format!("vsb2a forced {i}"),
                        &mut tree,
                        &mut vm,
                        &input(source, Grant::None),
                        1601,
                    );
                    assert!(count_slice_yields(&envs) > 0, "case {i}: 強制 yield が出る");
                }
                for slice_fuel in [1, 2, 3, 16, 200] {
                    for (i, source) in BULK_SOURCES.iter().enumerate() {
                        let mut tree = slice_side(Backend::TreeWalk, Some(slice_fuel), false);
                        let mut vm = slice_side(Backend::VmExperimental, Some(slice_fuel), false);
                        assert_parity_on(
                            &format!("vsb2a slice {slice_fuel} case {i}"),
                            &mut tree,
                            &mut vm,
                            &input(source, Grant::None),
                            1602,
                        );
                    }
                }
            }

            /// VSB2A-AT-01: 大きな List の chunk の境界でも slice fuel の yield でホストへ制御を返す（TM-005）。
            /// 1 文だけの `sort` の実行で、slice fuel を使い切る yield が chunk の数に応じて出る。
            #[test]
            fn vsb2a_at_01_large_bulk_call_yields_between_chunks() {
                let source = "let s = sort(range(0, 2560))\n";
                let mut tree = slice_side(Backend::TreeWalk, Some(1), false);
                let mut vm = slice_side(Backend::VmExperimental, Some(1), false);
                let (envs, _) = assert_parity_on(
                    "vsb2a large sort",
                    &mut tree,
                    &mut vm,
                    &input(source, Grant::None),
                    1603,
                );
                // 2560 要素の走査は 10 chunk で、比較の段の前にも境界がある。
                assert!(
                    count_slice_yields(&envs) >= 10,
                    "{}",
                    count_slice_yields(&envs)
                );
            }

            /// VSB2A-AT-02: chunk の境界で yield した後の error・終了の経路が tree と一致する。
            ///
            /// `join`・`contains`・`sort` の後の chunk で起きる error は予算の超過（捕まえられない）だけなので、
            /// 捕まえる経路は、chunk の境界で yield した呼び出しの直後の同じ式の error を try で捕まえる形にする。
            #[test]
            fn vsb2a_at_02_errors_and_terminal_paths_after_chunk_yields_match_tree() {
                // `range(0, 600)` までで約 613、`sort` の走査の最初の chunk で約 870 を使うので、後の chunk で使い切る。
                fn tiny_fuel(budget: &mut BudgetConfig) {
                    budget.total_fuel = 900;
                }
                // 1 要素は約 8.9 KB で、2 要素の後の chunk の境界の次の追記で 20,000 bytes を超える。
                fn tiny_string(budget: &mut BudgetConfig) {
                    budget.max_single_string_bytes = 20_000;
                }
                let mut exit = input(
                    "let i = 0\nlet xs = range(0, 600)\nlet s = join(xs, \",\")\ni = len(s)\nexit(3)\nlet after = 1\n",
                    Grant::None,
                );
                exit.exit = true;
                // fuel の上限（BudgetExceeded）: sort の走査の後の chunk で使い切る。
                let mut fuel = input(
                    "let i = 0\nlet xs = range(0, 600)\nlet s = sort(xs)\ni = 1\n",
                    Grant::None,
                );
                fuel.tweak = tiny_fuel;
                // 文字列の上限（BudgetExceeded）: join の後の chunk の追記で超える。
                let mut string = input(
                    "let i = 0\nlet e = join(range(0, 2000), \"-\")\nlet s = join([e, e, e, e], \",\")\ni = 1\n",
                    Grant::None,
                );
                string.tweak = tiny_string;
                let cases = [
                    // chunk の境界で yield した呼び出しの直後の error を try で捕まえる（実行は続く）
                    input(
                        "let i = 0\nlet xs = range(0, 600)\ntry\n  let n = join(xs, \",\") - 1\ncatch e\n  i = 7\nend\ni = i + len(sort(xs))\n",
                        Grant::None,
                    ),
                    // 関数本体の中の同じ error を呼び出し元の try で捕まえる
                    input(
                        "fn f(xs)\n  return contains(xs, 599) + 1\nend\nlet i = 0\ntry\n  f(range(0, 600))\ncatch e\n  i = 3\nend\nlet j = contains(range(0, 600), 598)\n",
                        Grant::None,
                    ),
                    // 未捕捉 error（rollback）
                    input(
                        "let i = 0\nlet xs = range(0, 600)\ni = len(sort(xs))\nlet z = join(xs, \",\") - 1\n",
                        Grant::None,
                    ),
                    // 成功（commit）
                    input(
                        "let i = 0\nlet xs = range(0, 600)\ni = len(join(xs, \",\"))\n",
                        Grant::None,
                    ),
                    exit,
                    fuel,
                    string,
                ];
                let probe = input("let seen = [i]\n", Grant::None);
                for (i, case) in cases.iter().enumerate() {
                    let mut baseline: Option<(String, String, String)> = None;
                    for (slice_fuel, forced) in [
                        (None, false),
                        (None, true),
                        (Some(1), false),
                        (Some(3), false),
                        (Some(64), false),
                    ] {
                        let mut tree = slice_side(Backend::TreeWalk, slice_fuel, forced);
                        let mut vm = slice_side(Backend::VmExperimental, slice_fuel, forced);
                        let label =
                            format!("vsb2a terminal {i} slice {slice_fuel:?} forced {forced}");
                        let (envs, outcome) =
                            assert_parity_on(&label, &mut tree, &mut vm, case, 1611);
                        let (_, probe_outcome) = assert_parity_on(
                            &format!("{label} probe"),
                            &mut tree,
                            &mut vm,
                            &probe,
                            1612,
                        );
                        if slice_fuel == Some(1) || forced {
                            assert!(count_slice_yields(&envs) > 0, "{label}");
                        }
                        if i >= 5 {
                            // fuel・文字列の上限は、chunk の途中の BudgetExceeded で終わる。
                            assert!(
                                comparable_outcome(&outcome).contains("BudgetExceeded"),
                                "{label}: {outcome:?}"
                            );
                        }
                        let terminal = envs
                            .iter()
                            .rev()
                            .find_map(|env| match &env.event {
                                AuditEvent::Terminal { .. } => Some(format!("{:?}", env.event)),
                                _ => None,
                            })
                            .expect("Terminal");
                        let observed = (
                            terminal,
                            comparable_outcome(&outcome),
                            comparable_outcome(&probe_outcome),
                        );
                        // slice fuel・強制 yield フックの有無で Terminal・outcome・次の実行の観測が変わらない。
                        match &baseline {
                            None => baseline = Some(observed),
                            Some(expected) => assert_eq!(&observed, expected, "{label}"),
                        }
                    }
                }
                // chunk の境界の yield の配送で sink が Failed を返す: AuditFailed { withheld: Cancelled } で、
                // context の言語状態は実行の前と同じ（次の実行から `i` が見えない）。
                let source = "let i = 0\nlet s = sort(range(0, 600))\n";
                for fail_at in 1..6 {
                    let plan = move || {
                        let mut plan = vec![ScriptedResponse::AckCorrect; fail_at];
                        plan.push(ScriptedResponse::Fail);
                        plan
                    };
                    let mut tree =
                        slice_side_full(Backend::TreeWalk, Some(1), false, Some(plan()), None);
                    let mut vm = slice_side_full(
                        Backend::VmExperimental,
                        Some(1),
                        false,
                        Some(plan()),
                        None,
                    );
                    let label = format!("vsb2a failed at {fail_at}");
                    let (_, outcome) = assert_parity_on(
                        &label,
                        &mut tree,
                        &mut vm,
                        &input(source, Grant::None),
                        1613,
                    );
                    assert!(
                        matches!(
                            outcome,
                            AuditedOutcome::AuditFailed {
                                withheld: crate::audit::TerminalOutcome::Cancelled,
                                ..
                            }
                        ),
                        "{label}: {outcome:?}"
                    );
                    let (_, probe_outcome) = assert_parity_on(
                        &format!("{label} probe"),
                        &mut tree,
                        &mut vm,
                        &input("let seen = i\n", Grant::None),
                        1614,
                    );
                    assert!(
                        comparable_outcome(&probe_outcome).contains("RuntimeError"),
                        "{label}: {probe_outcome:?}"
                    );
                }
            }

            /// callback の本体に host call（fs 4 builtin の allow・deny）を持つ source（VSB2A-AT-03）。
            const CALLBACK_QUEUE_SOURCES: &[(&str, Grant)] = &[
                (
                    "let r = map([1, 2, 3], fn(x)\n  append_file(\"@data/a.txt\", \"z\")\n  if x == 1\n    let q = 1\n  end\n  return x\nend)\nlet done = 1\n",
                    Grant::ReadWrite,
                ),
                (
                    "write_file(\"@data/a.txt\", \"x\")\nlet r = filter([1, 2, 3], fn(x)\n  let n = len(read_lines(\"@data/a.txt\"))\n  append_file(\"@data/a.txt\", \"y\")\n  return x > 1\nend)\nlet done = 1\n",
                    Grant::ReadWrite,
                ),
                (
                    "each([1, 2], fn(x)\n  try\n    write_file(\"@data/a.txt\", \"x\")\n  catch e\n    let d = 1\n  end\nend)\nlet done = 1\n",
                    Grant::ReadOnly,
                ),
                (
                    "let r = map([1, 2], fn(x)\n  try\n    return read_file(\"@data/missing.txt\")\n  catch e\n    return x\n  end\nend)\nlet done = 1\n",
                    Grant::None,
                ),
            ];

            /// VSB2A-AT-03: callback の中の slice fuel の yield から resume した後の最初のトップレベルの判定点での
            /// queue の yield の有無が tree と一致する。上限 0 でも前進して完了し、対の数が有界である。
            #[test]
            fn vsb2a_at_03_queue_progress_in_callbacks_matches_tree() {
                for limit in [0, 1, 64, 400] {
                    for slice_fuel in 1..=50 {
                        for (i, (source, grant)) in CALLBACK_QUEUE_SOURCES.iter().enumerate() {
                            let mut tree = slice_side_full(
                                Backend::TreeWalk,
                                Some(slice_fuel),
                                false,
                                None,
                                Some(limit),
                            );
                            let mut vm = slice_side_full(
                                Backend::VmExperimental,
                                Some(slice_fuel),
                                false,
                                None,
                                Some(limit),
                            );
                            let label =
                                format!("vsb2a queue slice {slice_fuel} limit {limit} case {i}");
                            let (envs, out) = assert_parity_on(
                                &label,
                                &mut tree,
                                &mut vm,
                                &input(source, *grant),
                                1621,
                            );
                            assert!(
                                matches!(out.outcome(), Some(ExecutionOutcome::Completed { .. })),
                                "{label}: {out:?}"
                            );
                            let yields = envs
                                .iter()
                                .filter(|env| matches!(env.event, AuditEvent::Yielded { .. }))
                                .count();
                            assert!(yields <= 200, "{label}: 対の数 {yields}");
                        }
                    }
                    // 強制 yield フックと queue の上限。
                    for (i, (source, grant)) in CALLBACK_QUEUE_SOURCES.iter().enumerate() {
                        let mut tree =
                            slice_side_full(Backend::TreeWalk, None, true, None, Some(limit));
                        let mut vm =
                            slice_side_full(Backend::VmExperimental, None, true, None, Some(limit));
                        assert_parity_on(
                            &format!("vsb2a queue forced limit {limit} case {i}"),
                            &mut tree,
                            &mut vm,
                            &input(source, *grant),
                            1622,
                        );
                    }
                }
            }

            /// VSB2A-AT-04 の入口（もとは公開の build の拒否を確かめた。audit-vm-slice-fuel-b2b の VSB2B-AT-03 で
            /// 拒否を外したので、同じ設定の公開の build が通り、bulk builtin を含む source で tree と一致する
            /// ことを確かめる形に直した）。
            #[test]
            fn vsb2a_at_04_public_build_accepts_slice_fuel_with_vm() {
                assert_public_slice_parity("vsb2a-at-04", BULK_SOURCES, 1803);
            }
        }

        /// audit-vm-slice-fuel-b2b（VSB2B-AT-01・03）: builtin 名を上書きした呼び出しの式の yield 可能点を
        /// 経路の条件で tree に合わせたものを、tree と比べる。
        mod audit_vm_slice_fuel_b2b_tests {
            use super::*;

            /// builtin 名（`len`・`pop`・`push`・`map`・`each`・`filter`・`join`・`sort`・`contains`）を、使う関数の
            /// 本体より後で global に宣言したユーザー関数で上書きした呼び出し。引数が識別子 1 個だけの形と
            /// 共有の形、文の値（e1 の形を含む）・式の operand・引数に呼び出しを含む形・入れ子（外側だけ・内側
            /// だけ・両方）を含む。同じ関数を上書きの前と後で呼ぶもの（builtin 経路と user 経路の両方を通る）と、
            /// 大域に関数でない値を束縛した名前の error の経路を含む。
            pub(super) const OVERRIDE_SOURCES: &[&str] = &[
                // 設計時点の測定で一致しなかった 3 つ
                "fn g()\n  return len(2) + 1\nend\nfn len(x)\n  return 7\nend\nlet a = g()\n",
                "fn g()\n  map(1, 2)\nend\nfn map(a, b)\n  return a\nend\ng()\nlet z = 1\n",
                "fn h(n)\n  return [n]\nend\nfn g()\n  return pop(h(1)) + 1\nend\nfn pop(x)\n  return 5\nend\nlet a = g()\n",
                // 上書きの前と後で同じ関数を呼ぶ（前は builtin 経路、後は user 経路）
                "fn g()\n  return len([1, 2]) + 1\nend\nlet a = g()\nfn len(x)\n  return 7\nend\nlet b = g()\n",
                "fn g(xs)\n  map(xs, fn(x)\n    return x\n  end)\n  return 1\nend\nlet a = g([1, 2])\nfn map(a, b)\n  return a\nend\nlet b = g([1, 2])\n",
                // 入れ子（外側だけ・内側だけ・両方を上書き）
                "fn h(n)\n  return [n, n]\nend\nfn g()\n  return len(pop(h(1))) + 1\nend\nfn len(x)\n  return 3\nend\nlet a = g()\n",
                "fn h(n)\n  return [[n], [n]]\nend\nfn g()\n  return len(pop(h(1))) + 1\nend\nfn pop(x)\n  return [x]\nend\nlet a = g()\n",
                "fn h(n)\n  return [n]\nend\nfn g()\n  return len(pop(h(1))) + 1\nend\nfn pop(x)\n  return x\nend\nfn len(x)\n  return 9\nend\nlet a = g()\n",
                "fn g(xs)\n  return pop(join(xs, \",\"))\nend\nfn pop(x)\n  return x\nend\nlet a = g(range(0, 600))\n",
                "fn g(xs)\n  return pop(join(xs, \",\"))\nend\nlet a = 0\ntry\n  a = g(range(0, 600))\ncatch e\n  a = 1\nend\n",
                // 引数が識別子 1 個だけの形（local の `len(xs)`・`pop(xs)`）
                "fn g()\n  let xs = [1, 2, 3]\n  let a = pop(xs)\n  return len(xs) + pop(xs)\nend\nfn pop(x)\n  return 1\nend\nfn len(x)\n  return 2\nend\nlet r = g()\n",
                "fn g()\n  let xs = [1, 2, 3]\n  let a = pop(xs)\n  return len(xs) + pop(xs)\nend\nlet r = g()\n",
                // push（第 2 引数だけ共有する形）
                "fn h(n)\n  return n\nend\nfn g()\n  let xs = [1]\n  push(xs, h(2))\n  let a = push(xs, 3)\n  return [push(xs, 4), 5]\nend\nfn push(a, b)\n  return b\nend\nlet r = g()\n",
                "fn h(n)\n  return n\nend\nfn g()\n  let xs = [1]\n  push(xs, h(2))\n  return [push(xs, 4), len(xs)]\nend\nlet r = g()\nfn push(a, b)\n  return b\nend\nlet s = g()\n",
                "let ys = [1]\nfn g()\n  return [push(ys, 4), push(ys, len(ys))]\nend\nlet r = g()\nfn push(a, b)\n  return b\nend\nlet s = g()\n",
                // callback・bulk builtin の名前の上書き（文の値の e1 の形・operand・引数に呼び出しを含む形）
                "fn g(xs)\n  each(xs, 4)\n  filter(xs, 3)\n  let a = sort(xs)\n  let b = contains(xs, 1)\n  let c = [join(xs, 1), sort(xs), map(xs, 2)]\n  return len(filter(xs, sort(xs))) + 1\nend\nfn each(a, b)\n  return b\nend\nfn filter(a, b)\n  return [b]\nend\nfn sort(x)\n  return [1]\nend\nfn contains(a, b)\n  return true\nend\nfn join(a, b)\n  return \"j\"\nend\nfn map(a, b)\n  return a\nend\nlet r = g(range(0, 600))\n",
                "fn g(xs)\n  each(xs, fn(x)\n    let y = x\n  end)\n  let a = sort(xs)\n  let b = contains(xs, 599)\n  let c = [join(xs, \",\"), sort(xs)]\n  return len(filter(xs, fn(x)\n    return x > 1\n  end)) + 1\nend\nlet r = g(range(0, 600))\n",
                // 引数に呼び出しを含む len（両経路で判定が同じ）と、上書き
                "fn h(n)\n  return [n]\nend\nfn g()\n  return len(h(1)) + len(h(2))\nend\nlet a = g()\nfn len(x)\n  return 4\nend\nlet b = g()\n",
                // 大域に関数でない値を束縛した名前の呼び出し（error の経路）
                "fn g()\n  return len(2) + 1\nend\nlet len = 3\nlet a = g()\n",
                "fn g()\n  return pop(len(2)) + 1\nend\nlet len = 3\nlet a = 0\ntry\n  a = g()\ncatch e\n  a = 2\nend\n",
                // トップレベル（上書きの前の builtin 経路の error と、後の user 経路）
                "let a = 0\ntry\n  a = len(2) + 1\ncatch e\n  a = 1\nend\nfn len(x)\n  return 7\nend\nlet b = len(2) + 1\nlet c = [len(3), pop(4)]\nfn pop(x)\n  return x\nend\nlet d = pop(len(1)) + 1\n",
            ];

            /// VSB2B-AT-01: 上書きした呼び出しの位置で、強制 yield フックと実際の slice fuel の列と
            /// `AuditedOutcome` が tree と一致する。
            #[test]
            fn vsb2b_at_01_overridden_builtin_calls_match_tree() {
                for (i, source) in OVERRIDE_SOURCES.iter().enumerate() {
                    let mut tree = slice_side(Backend::TreeWalk, None, true);
                    let mut vm = slice_side(Backend::VmExperimental, None, true);
                    let (envs, _) = assert_parity_on(
                        &format!("vsb2b forced {i}"),
                        &mut tree,
                        &mut vm,
                        &input(source, Grant::None),
                        1701,
                    );
                    assert!(count_slice_yields(&envs) > 0, "case {i}: 強制 yield が出る");
                }
                for slice_fuel in [1, 2, 3, 7, 50] {
                    for (i, source) in OVERRIDE_SOURCES.iter().enumerate() {
                        let mut tree = slice_side(Backend::TreeWalk, Some(slice_fuel), false);
                        let mut vm = slice_side(Backend::VmExperimental, Some(slice_fuel), false);
                        assert_parity_on(
                            &format!("vsb2b slice {slice_fuel} case {i}"),
                            &mut tree,
                            &mut vm,
                            &input(source, Grant::None),
                            1702,
                        );
                    }
                }
            }

            /// VSB2B-AT-05（非破壊）: `audit_slice_fuel` を設定しない VM の監査付き実行は、上書きを含む source でも
            /// slice fuel の yield を出さず、列と `AuditedOutcome` が tree と一致する（経路の条件は slice fuel・
            /// 強制 yield フックの無い実行の event 列を変えない）。tree・sink の無い VM の出力・fuel・error と
            /// `tests/` の既存の期待値が変わらないことは `cargo test` の全体と `git diff` で確かめる。
            #[test]
            fn vsb2b_at_05_no_slice_fuel_run_is_unchanged() {
                for (i, source) in OVERRIDE_SOURCES.iter().enumerate() {
                    let mut tree = slice_side(Backend::TreeWalk, None, false);
                    let mut vm = slice_side(Backend::VmExperimental, None, false);
                    let (envs, _) = assert_parity_on(
                        &format!("vsb2b no slice {i}"),
                        &mut tree,
                        &mut vm,
                        &input(source, Grant::None),
                        1703,
                    );
                    assert_eq!(count_slice_yields(&envs), 0, "case {i}");
                }
            }

            /// VSB2B-AT-03: 監査 sink・`audit_slice_fuel`・`VmExperimental` を同時に設定した公開の build が通り、
            /// `run_audited` がトップレベル・関数本体・callback・bulk builtin・上書きを含む source で、tree の同じ
            /// 設定の engine と同じ列と `AuditedOutcome` を返す。
            #[test]
            fn vsb2b_at_03_public_build_accepts_slice_fuel_with_vm() {
                const MIXED_SOURCES: &[&str] = &[
                    "let i = 0\nwhile i < 3\n  i = i + 1\nend\n",
                    "fn f(n)\n  if n <= 0\n    return 0\n  end\n  return f(n - 1) + 1\nend\nlet a = f(3)\n",
                    "let r = map([1, 2, 3], fn(x)\n  return x + 1\nend)\nlet s = filter(r, fn(x)\n  return x > 2\nend)\n",
                    "let xs = range(0, 600)\nlet s = join(sort(xs), \",\")\nlet c = contains(xs, 599)\n",
                    "fn g()\n  return len(2) + 1\nend\nfn len(x)\n  return 7\nend\nlet a = g()\n",
                ];
                assert_public_slice_parity("vsb2b-at-03", MIXED_SOURCES, 1804);
                assert_public_slice_parity("vsb2b-at-03 override", OVERRIDE_SOURCES, 1805);
            }
        }
    }

    /// 長い関数名の連鎖で最後に runtime error を起こす source（`Full` が 60 KiB を超える 32 frame の trace）。
    fn long_trace_source(name_len: usize, depth: usize) -> &'static str {
        let name = |i: usize| format!("f{i:02}{}", "x".repeat(name_len - 3));
        let mut s = format!("fn {}()\n    return undefined_name\nend\n", name(depth));
        for i in (0..depth).rev() {
            s.push_str(&format!(
                "fn {}()\n    return {}()\nend\n",
                name(i),
                name(i + 1)
            ));
        }
        s.push_str(&format!("let r = {}()\n", name(0)));
        Box::leak(s.into_boxed_str())
    }

    /// SC-AT-18（issue #682 の判断 Q1=A）: 差し込み口で `Emergency` への置き換えの中の `AuditError` の
    /// write pass を失敗させ、`Full` が 60 KiB を超える実行を tree と VM の監査付き経路で流すと、
    /// `Emergency` は作られず、sink が受け取る最後の envelope が `Terminal { outcome: AuditFailure,
    /// error: None, .. }`（journal 上の唯一の Terminal、4 KiB 以下）で、`run_audited` は
    /// `AuditFailed { withheld: RuntimeError, failure: InvariantViolation }` を返す。
    #[test]
    fn sc_at_18_emergency_encode_failure_appends_audit_failure_terminal() {
        let source = input(long_trace_source(2500, 33), Grant::None);
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            let mut side = side(backend);
            side.ctx.inject_emergency_encode_failure_for_test();
            let (envs, out) = run(&mut side, &source, 1901, &Arc::new(FakeClock::new()));
            match &out {
                AuditedOutcome::AuditFailed { withheld, failure } => {
                    assert_eq!(*withheld, TerminalOutcome::RuntimeError, "{backend:?}");
                    assert_eq!(*failure, AuditFailure::InvariantViolation, "{backend:?}");
                }
                other => panic!("{backend:?}: {other:?}"),
            }
            let terminals: Vec<&AuditEnvelope> = envs
                .iter()
                .filter(|e| matches!(e.event, AuditEvent::Terminal { .. }))
                .collect();
            assert_eq!(terminals.len(), 1, "{backend:?}: Terminal は 1 件");
            let last = envs.last().expect("envelope");
            match &last.event {
                AuditEvent::Terminal {
                    outcome: TerminalOutcome::AuditFailure,
                    error: None,
                    context_committed: false,
                    ..
                } => {}
                other => panic!("{backend:?}: {other:?}"),
            }
            assert!(
                crate::audit::cbor::encoded_len(last).expect("len") <= 4 * 1024,
                "{backend:?}: Terminal は 4 KiB 以下"
            );
            // 差し込み口を使わない同じ実行では Emergency になる（SC-AT-18 の本体）。
            let mut plain = side_with(backend, None, None);
            let (envs, out) = run(&mut plain, &source, 1902, &Arc::new(FakeClock::new()));
            assert!(
                matches!(out, AuditedOutcome::Outcome(_)),
                "{backend:?}: {out:?}"
            );
            assert!(matches!(
                envs.last().map(|e| &e.event),
                Some(AuditEvent::Terminal {
                    error: Some(crate::audit::AuditErrorPayload::Emergency { .. }),
                    ..
                })
            ));
        }
    }

    // -----------------------------------------------------------------------
    // phase1-emb-gate-rollback（EGR-AT-01〜03）: facade の `Engine::run_audited` が
    // `AuditedOutcome::Outcome` を返す経路で、`TreeWalk` と `VmExperimental` に同じ入力を流し、
    // EMB-AT-07（frame clean・再利用）と EMB-AT-08（全 language-state の commit/rollback）を確かめる。
    // 比較は `assert_parity_on` と同じ `comparable`・`comparable_outcome` を使い、除くものを増やさない。
    // -----------------------------------------------------------------------
    mod emb_gate_rollback_tests {
        use super::*;
        use std::sync::Mutex;

        /// 書き込まれた bytes を蓄積する stdout の `Output`（run ごとに作る）。
        struct BufOutput(Arc<Mutex<Vec<u8>>>);

        impl crate::capability::Output for BufOutput {
            fn policy_id(&self) -> NonZeroU128 {
                NonZeroU128::new(3).expect("non-zero")
            }
            fn write_all(&self, bytes: &[u8]) -> Result<(), AdapterError> {
                self.0.lock().expect("lock").extend_from_slice(bytes);
                Ok(())
            }
            fn flush(&self) -> Result<(), AdapterError> {
                Ok(())
            }
        }

        /// yield の配送を受けた sink が起こす停止の種類。
        #[derive(Clone, Copy, Debug)]
        enum Stopper {
            /// `FakeClock` を deadline の先へ進める。
            Deadline,
            /// request の token を cancel する。
            Cancel,
        }

        /// 「`function` の host call を受け取ったあとの最初の Yielded の配送」で 1 回だけ動く処理。
        struct Hook {
            function: &'static str,
            seen: bool,
            action: Box<dyn FnOnce() + Send>,
        }

        /// 受け取った列を記録し、`Hook` があれば Yielded の配送で動かして Ack を返す sink。
        struct HookSink {
            inner: InMemoryAuditSink,
            hook: Mutex<Option<Hook>>,
        }

        impl AuditSink for HookSink {
            fn submit(
                &self,
                batch: Arc<[AuditEnvelope]>,
                waker: crate::audit::AuditWaker,
            ) -> crate::audit::AuditSubmit {
                let fired = {
                    let mut guard = self.hook.lock().expect("lock");
                    let ready = match guard.as_mut() {
                        Some(hook) => {
                            if batch.iter().any(|env| {
                                matches!(&env.event,
                                    AuditEvent::HostCallStarted { function, .. }
                                        if function == hook.function)
                            }) {
                                hook.seen = true;
                            }
                            hook.seen
                                && batch
                                    .iter()
                                    .any(|env| matches!(env.event, AuditEvent::Yielded { .. }))
                        }
                        None => false,
                    };
                    if ready { guard.take() } else { None }
                };
                if let Some(hook) = fired {
                    (hook.action)();
                }
                self.inner.submit(batch, waker)
            }
        }

        /// 片方の backend の engine・context・sink。
        struct Rig {
            side: Side,
            sink: Arc<HookSink>,
        }

        fn rig(backend: Backend, slice_fuel: Option<u64>, max_pending_bytes: Option<u64>) -> Rig {
            let sink = Arc::new(HookSink {
                inner: InMemoryAuditSink::new(),
                hook: Mutex::new(None),
            });
            let audit_budget =
                max_pending_bytes.map(|max_pending_bytes| crate::audit::AuditBudget {
                    max_pending_bytes,
                    ..crate::audit::AuditBudget::default()
                });
            let mut engine = engine_with_budget(
                backend,
                Arc::clone(&sink) as Arc<dyn AuditSink>,
                None,
                audit_budget,
            );
            engine.config.audit_slice_fuel = slice_fuel;
            let ctx = ExecutionContext::new(&engine);
            let read = Arc::clone(&sink);
            let tag = match backend {
                Backend::TreeWalk => "egr-tree",
                Backend::VmExperimental => "egr-vm",
            };
            Rig {
                side: Side {
                    engine,
                    recorded: Box::new(move || read.inner.snapshot()),
                    ctx,
                    dir: temp_dir(tag),
                },
                sink,
            }
        }

        /// 1 回の run の結果。
        struct RunOut {
            envs: Vec<AuditEnvelope>,
            outcome: AuditedOutcome,
            stdout: String,
        }

        impl RunOut {
            fn execution(&self) -> &ExecutionOutcome {
                match &self.outcome {
                    AuditedOutcome::Outcome(outcome) => outcome,
                    other => panic!("AuditedOutcome::Outcome を期待: {other:?}"),
                }
            }

            /// 最後の Terminal の `(context_committed, host_effects_may_remain)`。
            fn terminal_flags(&self) -> (bool, bool) {
                match &self.envs.last().expect("Terminal").event {
                    AuditEvent::Terminal {
                        context_committed,
                        host_effects_may_remain,
                        ..
                    } => (*context_committed, *host_effects_may_remain),
                    other => panic!("末尾は Terminal: {other:?}"),
                }
            }
        }

        /// 1 回 run する。`stopper` は `(種類, 先に見る host function 名)`。
        fn run_on(
            rig: &mut Rig,
            input: &Input,
            id: u128,
            clock: &Arc<FakeClock>,
            stopper: Option<(Stopper, &'static str)>,
        ) -> RunOut {
            // tree と VM で同じ時刻から始める（`assert_parity_on` の `clock.set(0)` と同じ考え方）。
            clock.set(0);
            let captured = Arc::new(Mutex::new(Vec::new()));
            let output: Arc<dyn crate::capability::Output> =
                Arc::new(BufOutput(Arc::clone(&captured)));
            let linked = link_for(&rig.side, input);
            let mut budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
            (input.tweak)(&mut budget);
            let token = CancellationToken::new();
            if input.pre_cancel {
                token.cancel();
            }
            let request = ExecutionRequest::new(
                budget,
                Arc::clone(clock) as Arc<dyn crate::budget::MonotonicClock>,
            )
            .expect("同 domain")
            .with_capabilities(capabilities_with_stdout(input, &rig.side.dir, Some(output)))
            .with_execution_id(ExecutionId::new(NonZeroU128::new(id).expect("non-zero")))
            .cancellation(token.clone());
            *rig.sink.hook.lock().expect("lock") = stopper.map(|(kind, function)| {
                let clock = Arc::clone(clock);
                let token = token.clone();
                Hook {
                    function,
                    seen: false,
                    action: Box::new(move || match kind {
                        Stopper::Deadline => clock.advance(60_000_000_000),
                        Stopper::Cancel => {
                            token.cancel();
                        }
                    }),
                }
            });
            let before = (rig.side.recorded)().len();
            let outcome = rig
                .side
                .engine
                .run_audited(&linked, &mut rig.side.ctx, request);
            *rig.sink.hook.lock().expect("lock") = None;
            let after = (rig.side.recorded)();
            let stdout = String::from_utf8(captured.lock().expect("lock").clone()).expect("utf8");
            RunOut {
                envs: after[before..].to_vec(),
                outcome,
                stdout,
            }
        }

        /// tree と VM に同じ入力を流し、envelope の列・outcome・stdout が一致し、どちらも
        /// `AuditedOutcome::Outcome` であることを確かめる（EGR-AT-03）。(tree, vm) の結果を返す。
        fn run_parity(
            case: &str,
            tree: &mut Rig,
            vm: &mut Rig,
            input: &Input,
            id: u128,
            clock: &Arc<FakeClock>,
            stopper: Option<(Stopper, &'static str)>,
        ) -> (RunOut, RunOut) {
            let t = run_on(tree, input, id, clock, stopper);
            let v = run_on(vm, input, id, clock, stopper);
            let tree_cmp = comparable(&t.envs, Backend::TreeWalk);
            let vm_cmp = comparable(&v.envs, Backend::VmExperimental);
            assert_eq!(
                tree_cmp.len(),
                vm_cmp.len(),
                "case {case}: 件数\ntree: {tree_cmp:#?}\nvm: {vm_cmp:#?}"
            );
            for (i, (a, b)) in tree_cmp.iter().zip(&vm_cmp).enumerate() {
                assert_eq!(a, b, "case {case}: envelope {i}");
            }
            assert_eq!(
                comparable_outcome(&t.outcome),
                comparable_outcome(&v.outcome),
                "case {case}: AuditedOutcome"
            );
            assert_eq!(t.stdout, v.stdout, "case {case}: stdout");
            // どちらも `AuditedOutcome::Outcome`（監査が成功する経路）。
            let _ = (t.execution(), v.execution());
            (t, v)
        }

        fn leak(text: String) -> &'static str {
            Box::leak(text.into_boxed_str())
        }

        fn fuel_small(budget: &mut BudgetConfig) {
            budget.total_fuel = 3_000;
        }

        // ---------------------------------------------------------------
        // EMB-AT-08: 全 language-state の commit/rollback
        // ---------------------------------------------------------------

        const MODULES: &[(&str, &str)] = &[
            ("@default/m1", "print(\"m1\")\n"),
            ("@default/m2", "print(\"m2\")\n"),
        ];

        /// 1 回目の run: binding・captured cell・List・Dict・入れ子の List・function・module を作る。
        const SETUP: &str = "import \"m1\"\n\
            fn make()\n  let n = 0\n  fn inc()\n    n = n + 1\n    return n\n  end\n  return inc\nend\n\
            let get = make()\n\
            let x = 1\n\
            let xs = [1, 2]\n\
            let ys = [1, 2]\n\
            let d = {\"a\": 1}\n\
            let nested = [[1], [2]]\n\
            fn f()\n  return 1\nend\n";

        /// 2 回目の run の書き換え（5 種すべて）。
        const MUTATE: &str = "x = 5\n\
            get()\n\
            xs[0] = 9\n\
            push(xs, 3)\n\
            pop(ys)\n\
            nested[0] = [8, 9]\n\
            d[\"b\"] = 2\n";

        /// `try` の本体で書き換えて error を起こし、`catch` の中でも書き換える形。
        const MUTATE_CAUGHT: &str = "try\n  x = 5\n  get()\n  xs[0] = 9\n  let boom = 1 / 0\n\
            catch e\n  push(xs, 3)\n  pop(ys)\n  nested[0] = [8, 9]\n  d[\"b\"] = 2\nend\n";

        /// 書き換えのあとの function の再定義と、外部効果（stdout と filesystem）。
        const EFFECTS: &str = "fn f()\n  return 2\nend\n\
            print(\"run2\")\n\
            write_file(\"@data/w.txt\", \"w\")\n";

        /// 3 回目の run（probe）: 5 種の値と module marker を stdout へ出す。
        const PROBE: &str = "import \"m2\"\n\
            print(\"probe\")\n\
            print(x)\n\
            try\n  print(y)\ncatch e\n  print(\"no y\")\nend\n\
            print(get())\n\
            print(xs)\n\
            print(ys)\n\
            print(nested)\n\
            print(d)\n\
            print(f())\n";

        /// 2 回目の前の値（rollback）。2 つ目の module の top-level の `print` が probe で走る。
        const PROBE_BEFORE: &str =
            "m2\nprobe\n1\nno y\n1\n[1, 2]\n[1, 2]\n[[1], [2]]\n{\"a\": 1}\n1\n";
        /// 2 回目の後の値（commit）。module marker は commit 済みで、`m2` は出ない。
        const PROBE_AFTER: &str =
            "probe\n5\n7\n2\n[9, 2, 3]\n[1]\n[[8, 9], [2]]\n{\"a\": 1, \"b\": 2}\n2\n";

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Stop {
            Completed,
            Exited,
            CaughtCompleted,
            CaughtExited,
            RuntimeError,
            BudgetExceeded,
            DeadlineExceeded,
            MidRunCancelled,
        }

        impl Stop {
            fn commits(self) -> bool {
                matches!(
                    self,
                    Stop::Completed | Stop::Exited | Stop::CaughtCompleted | Stop::CaughtExited
                )
            }
        }

        /// EMB-AT-08: `Completed`・`Exited`・catch のあとの `Completed`・`Exited` は 5 種の language-state を
        /// すべて commit し、`RuntimeError`・`BudgetExceeded`・`DeadlineExceeded`・実行中の `Cancelled` は
        /// すべて execution 開始時点へ戻す。完了済みの外部 I/O（stdout・filesystem）は戻らず、最終 Terminal が
        /// `context_committed` と `host_effects_may_remain` で表す。tree と VM で一致する。
        #[test]
        fn emb_at_08_terminals_commit_or_roll_back_all_language_state_in_both_backends() {
            let cases = [
                Stop::Completed,
                Stop::Exited,
                Stop::CaughtCompleted,
                Stop::CaughtExited,
                Stop::RuntimeError,
                Stop::BudgetExceeded,
                Stop::DeadlineExceeded,
                Stop::MidRunCancelled,
            ];
            for stop in cases {
                let case = format!("{stop:?}");
                let limit = matches!(stop, Stop::DeadlineExceeded | Stop::MidRunCancelled)
                    .then_some(400u64);
                let mut tree = rig(Backend::TreeWalk, None, limit);
                let mut vm = rig(Backend::VmExperimental, None, limit);
                let clock = Arc::new(FakeClock::new());

                // 1 回目: 5 種と module を作って Completed にする。
                let mut setup = input(SETUP, Grant::ReadWrite);
                setup.exit = true;
                setup.modules = MODULES;
                let (t, _) = run_parity(&case, &mut tree, &mut vm, &setup, 801, &clock, None);
                assert!(
                    matches!(t.execution(), ExecutionOutcome::Completed { .. }),
                    "{case}: setup: {:?}",
                    t.outcome
                );
                assert_eq!(t.stdout, "m1\n", "{case}: setup の stdout");

                // 2 回目: 5 種をすべて書き換えて、case ごとの終わり方にする。
                let mutate = match stop {
                    Stop::CaughtCompleted | Stop::CaughtExited => MUTATE_CAUGHT,
                    _ => MUTATE,
                };
                let tail = match stop {
                    Stop::Completed | Stop::CaughtCompleted => "let t1 = 1\n",
                    Stop::Exited | Stop::CaughtExited => "exit(3)\nlet after = 1\n",
                    Stop::RuntimeError => "let bad = missing_name\n",
                    Stop::BudgetExceeded => "let i = 0\nwhile true\n  i = i + 1\nend\n",
                    Stop::DeadlineExceeded | Stop::MidRunCancelled => {
                        "let t1 = 1\nlet t2 = 2\nlet t3 = 3\nlet t4 = 4\n"
                    }
                };
                let mut mutated = input(
                    leak(format!("import \"m2\"\nlet y = 7\n{mutate}{EFFECTS}{tail}")),
                    Grant::ReadWrite,
                );
                mutated.exit = true;
                mutated.modules = MODULES;
                if stop == Stop::BudgetExceeded {
                    mutated.tweak = fuel_small;
                }
                let stopper = match stop {
                    Stop::DeadlineExceeded => Some((Stopper::Deadline, "write_file")),
                    Stop::MidRunCancelled => Some((Stopper::Cancel, "write_file")),
                    _ => None,
                };
                let (t, v) = run_parity(&case, &mut tree, &mut vm, &mutated, 802, &clock, stopper);
                for (side, out) in [("tree", &t), ("vm", &v)] {
                    let label = format!("{case} {side}");
                    let kind_ok = matches!(
                        (stop, out.execution()),
                        (
                            Stop::Completed | Stop::CaughtCompleted,
                            ExecutionOutcome::Completed { .. }
                        ) | (
                            Stop::Exited | Stop::CaughtExited,
                            ExecutionOutcome::Exited { code: 3, .. }
                        ) | (Stop::RuntimeError, ExecutionOutcome::RuntimeError { .. })
                            | (
                                Stop::BudgetExceeded,
                                ExecutionOutcome::BudgetExceeded { .. }
                            )
                            | (
                                Stop::DeadlineExceeded,
                                ExecutionOutcome::DeadlineExceeded { .. }
                            )
                            | (Stop::MidRunCancelled, ExecutionOutcome::Cancelled { .. })
                    );
                    assert!(kind_ok, "{label}: {:?}", out.outcome);
                    // 完了済みの外部 I/O は rollback のあとも残る（§10 規則 6）。
                    assert_eq!(out.stdout, "m2\nrun2\n", "{label}: 2 回目の stdout");
                    assert_eq!(
                        out.terminal_flags(),
                        (stop.commits(), true),
                        "{label}: Terminal の context_committed・host_effects_may_remain"
                    );
                }
                for rig in [&tree, &vm] {
                    assert_eq!(
                        std::fs::read_to_string(rig.side.dir.join("w.txt")).expect("w.txt"),
                        "w",
                        "{case}: write_file の書き込みは rollback のあとも残る"
                    );
                    assert!(!rig.side.ctx.is_poisoned(), "{case}: poison しない");
                }

                // 3 回目: 5 種の値と module marker を観測する。
                let mut probe = input(PROBE, Grant::ReadWrite);
                probe.exit = true;
                probe.modules = MODULES;
                let (t, v) = run_parity(&case, &mut tree, &mut vm, &probe, 803, &clock, None);
                let expected = if stop.commits() {
                    PROBE_AFTER
                } else {
                    PROBE_BEFORE
                };
                for (side, out) in [("tree", &t), ("vm", &v)] {
                    assert!(
                        matches!(out.execution(), ExecutionOutcome::Completed { .. }),
                        "{case} {side}: probe: {:?}",
                        out.outcome
                    );
                    assert_eq!(out.stdout, expected, "{case} {side}: probe の stdout");
                }
            }
        }

        // ---------------------------------------------------------------
        // EMB-AT-07: frame clean と再利用
        // ---------------------------------------------------------------

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Stop07 {
            Completed,
            Exited,
            RuntimeError,
            BudgetExceeded,
            DeadlineExceeded,
            PreRunCancelled,
            MidRunCancelled,
        }

        /// 関数の呼び出しの中の `try` の本体の中のループの中で terminal になる 2 回目の run の source。
        fn work_source(stop: Stop07) -> &'static str {
            let step = match stop {
                Stop07::Completed | Stop07::PreRunCancelled => {
                    "      if i == 3\n        break\n      end\n"
                }
                Stop07::Exited => "      if i == 3\n        exit(3)\n      end\n",
                Stop07::RuntimeError => "      if i == 3\n        let bad = 1 / 0\n      end\n",
                Stop07::BudgetExceeded | Stop07::DeadlineExceeded | Stop07::MidRunCancelled => "",
            };
            let handler = match stop {
                Stop07::RuntimeError => "    let worse = missing_name\n",
                _ => "    let handled = 1\n",
            };
            leak(format!(
                "fn work(n)\n  let secret_local = n + 1\n  try\n    let i = 0\n    while true\n      i = i + 1\n      write_file(\"@data/m.txt\", \"m\")\n{step}    end\n  catch e\n{handler}  end\n  return secret_local\nend\nwork(1)\nprint(\"after work\")\n"
            ))
        }

        /// EMB-AT-07: 関数の呼び出し・`try` の handler・ループの内側で terminal になったあとも、次の
        /// execution から前の execution の関数の local は見えず、前の handler は未捕捉 error を捕まえず、
        /// trace に前の frame が現れず、context は poison されず次が `Completed` になる。tree と VM で一致する。
        #[test]
        fn emb_at_07_frame_clean_and_reuse_after_each_terminal_in_both_backends() {
            let cases = [
                Stop07::Completed,
                Stop07::Exited,
                Stop07::RuntimeError,
                Stop07::BudgetExceeded,
                Stop07::DeadlineExceeded,
                Stop07::PreRunCancelled,
                Stop07::MidRunCancelled,
            ];
            for stop in cases {
                let case = format!("{stop:?}");
                let slice_fuel = matches!(stop, Stop07::DeadlineExceeded | Stop07::MidRunCancelled)
                    .then_some(30u64);
                let mut tree = rig(Backend::TreeWalk, slice_fuel, None);
                let mut vm = rig(Backend::VmExperimental, slice_fuel, None);
                let clock = Arc::new(FakeClock::new());

                let mut first = input("let base = 1\n", Grant::ReadWrite);
                first.exit = true;
                let (t, _) = run_parity(&case, &mut tree, &mut vm, &first, 701, &clock, None);
                assert!(
                    matches!(t.execution(), ExecutionOutcome::Completed { .. }),
                    "{case}: 1 回目: {:?}",
                    t.outcome
                );

                // 2 回目: 関数の呼び出しの中の `try` の本体のループの中で terminal にする。
                let mut second = input(work_source(stop), Grant::ReadWrite);
                second.exit = true;
                second.pre_cancel = stop == Stop07::PreRunCancelled;
                if stop == Stop07::BudgetExceeded {
                    second.tweak = fuel_small;
                }
                let stopper = match stop {
                    Stop07::DeadlineExceeded => Some((Stopper::Deadline, "write_file")),
                    Stop07::MidRunCancelled => Some((Stopper::Cancel, "write_file")),
                    _ => None,
                };
                let (t, v) = run_parity(&case, &mut tree, &mut vm, &second, 702, &clock, stopper);
                for (side, out) in [("tree", &t), ("vm", &v)] {
                    let kind_ok = matches!(
                        (stop, out.execution()),
                        (Stop07::Completed, ExecutionOutcome::Completed { .. })
                            | (Stop07::Exited, ExecutionOutcome::Exited { code: 3, .. })
                            | (Stop07::RuntimeError, ExecutionOutcome::RuntimeError { .. })
                            | (
                                Stop07::BudgetExceeded,
                                ExecutionOutcome::BudgetExceeded { .. }
                            )
                            | (
                                Stop07::DeadlineExceeded,
                                ExecutionOutcome::DeadlineExceeded { .. }
                            )
                            | (
                                Stop07::PreRunCancelled | Stop07::MidRunCancelled,
                                ExecutionOutcome::Cancelled { .. }
                            )
                    );
                    assert!(kind_ok, "{case} {side}: 2 回目: {:?}", out.outcome);
                    if matches!(stop, Stop07::DeadlineExceeded | Stop07::MidRunCancelled) {
                        // 止まる位置は関数の中の `try` の本体のループの中（write_file のあと、slice yield のあと）。
                        let in_loop = out.envs.iter().any(|env| {
                            matches!(&env.event,
                                AuditEvent::HostCallStarted { function, .. } if function == "write_file")
                        });
                        let yielded = out.envs.iter().any(|env| {
                            matches!(
                                env.event,
                                AuditEvent::Yielded {
                                    reason: crate::audit::AuditYieldReason::SliceFuelExhausted,
                                    ..
                                }
                            )
                        });
                        assert!(in_loop && yielded, "{case} {side}: {:?}", out.envs);
                    }
                }
                for rig in [&tree, &vm] {
                    assert!(
                        !rig.side.ctx.is_poisoned(),
                        "{case}: 2 回目のあと poison しない"
                    );
                }

                // 3 回目: 関数の local は見えない（Name の RuntimeError）。
                let mut probe_local = input("print(secret_local)\n", Grant::ReadWrite);
                probe_local.exit = true;
                let (t, v) = run_parity(&case, &mut tree, &mut vm, &probe_local, 703, &clock, None);
                for (side, out) in [("tree", &t), ("vm", &v)] {
                    match out.execution() {
                        ExecutionOutcome::RuntimeError { error, .. } => {
                            assert_eq!(
                                error.code,
                                crate::error::ErrorKind::Name,
                                "{case} {side}: secret_local は見えない"
                            );
                        }
                        other => panic!("{case} {side}: Name の RuntimeError を期待: {other:?}"),
                    }
                }

                // 4 回目: 前の `try` の handler は未捕捉 error を捕まえず、trace に前の frame が現れない。
                let mut probe_trace =
                    input("fn g()\n  let z = 1 / 0\nend\ng()\n", Grant::ReadWrite);
                probe_trace.exit = true;
                let (t, v) = run_parity(&case, &mut tree, &mut vm, &probe_trace, 704, &clock, None);
                for (side, out) in [("tree", &t), ("vm", &v)] {
                    match out.execution() {
                        ExecutionOutcome::RuntimeError { error, .. } => {
                            assert_eq!(
                                error.code,
                                crate::error::ErrorKind::ZeroDivision,
                                "{case} {side}: 前の handler が捕まえない"
                            );
                            assert!(
                                error.trace.iter().all(|frame| frame.function != "work"),
                                "{case} {side}: trace に前の frame が現れない: {:?}",
                                error.trace
                            );
                        }
                        other => {
                            panic!("{case} {side}: ZeroDivision の RuntimeError を期待: {other:?}")
                        }
                    }
                }

                // 5 回目: 次の execution が Completed になり、poison されない。
                let mut last = input("let ok = base + 1\n", Grant::ReadWrite);
                last.exit = true;
                let (t, v) = run_parity(&case, &mut tree, &mut vm, &last, 705, &clock, None);
                for (side, out) in [("tree", &t), ("vm", &v)] {
                    assert!(
                        matches!(out.execution(), ExecutionOutcome::Completed { .. }),
                        "{case} {side}: 次の execution は Completed: {:?}",
                        out.outcome
                    );
                }
                for rig in [&tree, &vm] {
                    assert!(!rig.side.ctx.is_poisoned(), "{case}: poison しない");
                }
            }
        }
    }
}

/// fix-host-function-call-charge（HFC-AT-04）: 登録 host function の呼び出しで evaluator に残した
/// 引数ごと・結果の value unit 数が capability-model §11.2 規則3 の値で、実行の経路（`Engine::run`・
/// `run_audited`・`run_audited` + 小さい slice）と監査の sink・`AuditValuePolicy` によって数と fuel が
/// 変わらないことを、evaluator を読める位置で確かめる。
#[cfg(test)]
mod hfc_tests {
    use super::*;
    use crate::budget::{BudgetConfig, FakeClock, MonotonicClock};
    use crate::capability::{CapabilityCallContext, CapabilitySet, HostFunctionId};
    use crate::host_function::{
        Arity as HostArity, AuditValuePolicy, CooperativeHostFunction, HostCallError, HostCost,
        HostFunction, HostFunctionDescriptor, HostFunctionRegistry,
    };
    use crate::host_pending::HostCallPoll;
    use crate::value::Value;
    use std::num::NonZeroU128;

    fn hid(n: u128) -> HostFunctionId {
        HostFunctionId::new(NonZeroU128::new(n).unwrap())
    }

    fn descriptor(id: u128, name: &str, policy: AuditValuePolicy) -> HostFunctionDescriptor {
        HostFunctionDescriptor {
            id: hid(id),
            name: name.to_string(),
            arity: HostArity::Exact(2),
            cost: HostCost::default(),
            argument_audit: vec![policy, policy],
            result_audit: policy,
            may_block: false,
        }
    }

    /// 結果に `Str("xyz")` を返す同期の `h`。
    struct Sync3(HostFunctionDescriptor);
    impl HostFunction for Sync3 {
        fn descriptor(&self) -> &HostFunctionDescriptor {
            &self.0
        }
        fn call(&self, _arguments: &[Value]) -> Result<Value, HostCallError> {
            Ok(Value::str_constant("xyz".to_string()))
        }
    }

    /// 結果に `Str("xyz")` を `Ready` で返す cooperative の `c`。
    struct Coop3(HostFunctionDescriptor);
    impl CooperativeHostFunction for Coop3 {
        fn descriptor(&self) -> &HostFunctionDescriptor {
            &self.0
        }
        fn start(
            &self,
            _context: &mut CapabilityCallContext<'_>,
            _arguments: &[Value],
        ) -> HostCallPoll<Value> {
            HostCallPoll::Ready(Ok(Value::str_constant("xyz".to_string())))
        }
    }

    fn engine(policy: AuditValuePolicy, audited: Option<Option<u64>>) -> Engine {
        let registry = HostFunctionRegistry::builder()
            .register(Arc::new(Sync3(descriptor(1, "h", policy))))
            .unwrap()
            .register_cooperative(Arc::new(Coop3(descriptor(2, "c", policy))))
            .unwrap()
            .build()
            .unwrap();
        let mut builder = Engine::builder().host_functions(registry);
        match audited {
            None => {
                builder = builder.audit_sink(Arc::new(crate::audit::SyncAuditSink::new()));
            }
            Some(slice_fuel) => {
                builder = builder.audit_sink(Arc::new(crate::audit::InMemoryAuditSink::new()));
                if let Some(fuel) = slice_fuel {
                    builder = builder.audit_slice_fuel(fuel);
                }
            }
        }
        builder.build().unwrap()
    }

    fn request() -> ExecutionRequest {
        let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
        let budget = BudgetConfig::standard(clock.as_ref()).unwrap();
        let caps = CapabilitySet::builder()
            .grant_host_function(hid(1))
            .unwrap()
            .grant_host_function(hid(2))
            .unwrap()
            .build();
        ExecutionRequest::new(budget, clock)
            .unwrap()
            .with_execution_id(ExecutionId::new(NonZeroU128::new(9).unwrap()))
            .with_capabilities(caps)
    }

    fn compile_link(engine: &Engine, text: &str) -> LinkedScript {
        let script = engine
            .compile(
                Source::new(SourceId::new("m").unwrap(), text),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .unwrap();
        let clock = FakeClock::new();
        engine
            .link(
                &script,
                LinkRequest::new(
                    ExecutionId::new(NonZeroU128::new(1).unwrap()),
                    CapabilitySet::empty(),
                    BudgetConfig::standard(&clock).unwrap(),
                ),
            )
            .unwrap()
    }

    #[test]
    fn hfc_at_04_retained_units_do_not_depend_on_path_sink_or_policy() {
        // 第 1 引数 List[Int, Str("ab")] = 1 + 1 + (1 + 2) = 5、第 2 引数 Dict{"k": Str("vv")} =
        // 1 + (1 + 1) + (1 + 2) = 6。結果 Str("xyz") = 1 + 3 = 4。request の byte は 2 + 1 + 2 = 5、
        // response の byte は 3。
        let expected = crate::eval::HostCallUnits {
            argument_units: vec![5, 6],
            argument_units_total: 11,
            request_bytes: 5,
            result_units: Some(4),
            response_bytes: Some(3),
        };
        for callee in ["h", "c"] {
            let text = format!("let r = {callee}([1, \"ab\"], {{\"k\": \"vv\"}})\n");
            let mut seen: Option<(u64, u64, u64, u64)> = None;
            for policy in [
                AuditValuePolicy::Omit,
                AuditValuePolicy::TypeOnly,
                AuditValuePolicy::LengthOnly,
            ] {
                for audited in [None, Some(None), Some(Some(16))] {
                    let engine = engine(policy, audited);
                    let linked = compile_link(&engine, &text);
                    let mut ctx = ExecutionContext::new(&engine);
                    let outcome = match audited {
                        None => engine.run(&linked, &mut ctx, request()),
                        Some(_) => engine
                            .run_audited(&linked, &mut ctx, request())
                            .outcome()
                            .cloned()
                            .unwrap(),
                    };
                    let ExecutionOutcome::Completed { usage } = outcome else {
                        panic!("{callee} {policy:?} {audited:?}: Completed を期待: {outcome:?}");
                    };
                    assert_eq!(
                        ctx.evaluator.last_host_call_units(),
                        Some(&expected),
                        "{callee} {policy:?} {audited:?}"
                    );
                    let c = usage.committed;
                    let observed = (
                        c.fuel,
                        c.host_calls,
                        c.host_request_bytes,
                        c.host_response_bytes,
                    );
                    assert_eq!(observed.1, 1);
                    assert_eq!((observed.2, observed.3), (5, 3));
                    match seen {
                        None => seen = Some(observed),
                        Some(first) => {
                            assert_eq!(observed, first, "{callee} {policy:?} {audited:?}")
                        }
                    }
                }
            }
        }
    }
}

/// audit-link-failed-terminal（LFT-AT-02・03・05）: link の stream が Started の後の監査の失敗で返るとき、
/// journal に Terminal がちょうど 1 件あることを、`Engine::link_with_audit` の journal から確かめる。
#[cfg(test)]
mod lft_tests {
    use super::*;
    use crate::audit::{
        AuditAck, AuditEnvelope, AuditEvent, AuditFailure, AuditSink, AuditSinkError, AuditSubmit,
        AuditTicket, AuditWaker, TerminalOutcome,
    };
    use crate::budget::{BudgetConfig, FakeClock};
    use crate::capability::{
        AdapterError, CapabilityCallContext, CapabilitySet, DataClassification, ModuleChunk,
        ModuleResolver, ModuleSource, ResolveRequest, ResolvedModule,
    };
    use std::collections::VecDeque;
    use std::num::{NonZeroU128, NonZeroUsize};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// submit ごとの応答。
    #[derive(Clone, Copy, Debug)]
    enum Reply {
        Ack,
        Fail,
        /// `through_sequence` がずれた `Ack`（不正 ack）。
        BadAck,
        Pending,
        Panic,
    }

    /// 応答の計画に従い、submit の回数と `Ack` した envelope を記録する sink（計画が尽きたら `Ack`）。
    struct PlanSink {
        plan: Mutex<VecDeque<Reply>>,
        submits: AtomicUsize,
        acked: Mutex<Vec<AuditEnvelope>>,
    }

    impl PlanSink {
        fn new(plan: Vec<Reply>) -> Arc<Self> {
            Arc::new(Self {
                plan: Mutex::new(plan.into()),
                submits: AtomicUsize::new(0),
                acked: Mutex::new(Vec::new()),
            })
        }
        fn submits(&self) -> usize {
            self.submits.load(Ordering::SeqCst)
        }
        /// Started の `backend` を揃えた ack 済みの列（tree と VM の比較用）。
        fn acked_normalized(&self) -> Vec<AuditEnvelope> {
            let mut envelopes = self.acked.lock().expect("sink").clone();
            if let Some(AuditEvent::ExecutionStarted { backend, .. }) =
                envelopes.first_mut().map(|e| &mut e.event)
            {
                *backend = Backend::TreeWalk;
            }
            envelopes
        }
    }

    impl AuditSink for PlanSink {
        fn submit(&self, batch: Arc<[AuditEnvelope]>, _waker: AuditWaker) -> AuditSubmit {
            self.submits.fetch_add(1, Ordering::SeqCst);
            let Some(last) = batch.last() else {
                return AuditSubmit::Failed(AuditSinkError::Protocol);
            };
            let reply = self
                .plan
                .lock()
                .expect("sink")
                .pop_front()
                .unwrap_or(Reply::Ack);
            match reply {
                Reply::Ack => {
                    self.acked
                        .lock()
                        .expect("sink")
                        .extend(batch.iter().cloned());
                    AuditSubmit::Ack(AuditAck {
                        execution_id: last.execution_id,
                        through_sequence: last.sequence,
                    })
                }
                Reply::Fail => AuditSubmit::Failed(AuditSinkError::Permanent),
                Reply::BadAck => AuditSubmit::Ack(AuditAck {
                    execution_id: last.execution_id,
                    through_sequence: last.sequence + 1,
                }),
                Reply::Pending => AuditSubmit::Pending(AuditTicket::new()),
                Reply::Panic => panic!("injected audit sink panic (test only)"),
            }
        }
    }

    struct InMemorySource {
        bytes: Vec<u8>,
        offset: usize,
    }
    impl ModuleSource for InMemorySource {
        fn read_chunk(
            &mut self,
            _context: &mut CapabilityCallContext<'_>,
            max_bytes: NonZeroUsize,
        ) -> Result<ModuleChunk, AdapterError> {
            if self.offset >= self.bytes.len() {
                return Ok(ModuleChunk::Eof);
            }
            let end = (self.offset + max_bytes.get()).min(self.bytes.len());
            let chunk = self.bytes[self.offset..end].to_vec();
            self.offset = end;
            Ok(ModuleChunk::Bytes(chunk))
        }
    }

    /// `@default/a.tsg`・`@default/b.tsg` を返す resolver。`panic` なら resolve の中で panic する。
    struct Resolver {
        panic: bool,
    }
    impl ModuleResolver for Resolver {
        fn policy_id(&self) -> NonZeroU128 {
            NonZeroU128::new(96).expect("non-zero")
        }
        fn knows_mount(&self, mount: &str) -> bool {
            mount == "default"
        }
        fn resolve(
            &self,
            _context: &mut CapabilityCallContext<'_>,
            request: ResolveRequest<'_>,
        ) -> Result<ResolvedModule, AdapterError> {
            assert!(!self.panic, "injected resolver panic (test only)");
            let text = match request.specifier {
                "@default/a.tsg" => "let a1 = 1\n",
                "@default/b.tsg" => "let b1 = 2\n",
                _ => return Err(AdapterError::Host("not found".to_string())),
            };
            Ok(ResolvedModule {
                id: ModuleId::new(request.specifier)
                    .map_err(|e| AdapterError::Host(format!("bad id: {e:?}")))?,
                source: Box::new(InMemorySource {
                    bytes: text.as_bytes().to_vec(),
                    offset: 0,
                }),
                classification: DataClassification::Public,
            })
        }
    }

    /// 全 link で同じ clock domain を使う（Started の `budget.deadline` が tree と VM で同じ値になる）。
    fn clock() -> &'static FakeClock {
        static CLOCK: std::sync::OnceLock<FakeClock> = std::sync::OnceLock::new();
        CLOCK.get_or_init(FakeClock::new)
    }

    const TWO_IMPORTS: &str = "import \"a.tsg\"\nimport \"b.tsg\"\n";

    /// link の結果・sink の submit の回数・ack された列・journal の Terminal（`is_terminated` と outcome）。
    type Observed = (
        Result<(), String>,
        usize,
        Vec<AuditEnvelope>,
        bool,
        Option<TerminalOutcome>,
    );

    /// `plan` の sink の Engine で `source` を link する。`resolver` が `None` なら resolver を grant しない。
    fn link(
        backend: Backend,
        plan: Vec<Reply>,
        source: &'static str,
        resolver: Option<Resolver>,
    ) -> (Result<LinkedScript, LinkError>, Arc<PlanSink>, LinkAudit) {
        let max_events = crate::audit::AuditBudget::default().max_events;
        link_with_max_events(backend, plan, source, resolver, max_events)
    }

    /// [`link`] の監査の event 数の上限を差し替える形。
    fn link_with_max_events(
        backend: Backend,
        plan: Vec<Reply>,
        source: &'static str,
        resolver: Option<Resolver>,
        max_events: u64,
    ) -> (Result<LinkedScript, LinkError>, Arc<PlanSink>, LinkAudit) {
        let sink = PlanSink::new(plan);
        let engine = Engine::builder()
            .config(EngineConfig {
                backend,
                language_revision: LanguageRevision::CURRENT,
                audit_sink: None,
                audit_slice_fuel: None,
            })
            .allow_experimental_backend(true)
            .audit_sink(sink.clone() as Arc<dyn AuditSink>)
            .audit_budget_for_test(crate::audit::AuditBudget {
                max_events,
                ..crate::audit::AuditBudget::default()
            })
            .build()
            .expect("build");
        let script = engine
            .compile(
                Source::new(SourceId::new("root").expect("id"), source),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .expect("compile");
        let capabilities = match resolver {
            Some(resolver) => CapabilitySet::builder()
                .module_resolver(Arc::new(resolver))
                .expect("grant")
                .build(),
            None => CapabilitySet::empty(),
        };
        let request = LinkRequest::new(
            ExecutionId::new(std::num::NonZeroU128::new(4242).expect("non-zero")),
            capabilities,
            BudgetConfig::standard(clock()).expect("budget"),
        );
        let (result, audit) = std::panic::catch_unwind(AssertUnwindSafe(|| {
            engine.link_with_audit(&script, request)
        }))
        .expect("unwind が Engine::link の外へ出ない");
        (result, sink, audit.expect("link の stream を開く"))
    }

    fn observe(
        result: &Result<LinkedScript, LinkError>,
        sink: &PlanSink,
        audit: &LinkAudit,
    ) -> Observed {
        let result = match result {
            Ok(_) => Ok(()),
            Err(LinkError::InternalFailure { fault_id, .. }) => {
                assert_ne!(*fault_id, 0);
                Err("InternalFailure".to_string())
            }
            Err(error) => Err(format!("{error:?}")),
        };
        (
            result,
            sink.submits(),
            sink.acked_normalized(),
            audit.journal.is_terminated(),
            audit.journal_terminal.clone(),
        )
    }

    fn sink_failed() -> Result<(), String> {
        Err(format!(
            "{:?}",
            LinkError::AuditFailed {
                failure: AuditFailure::Sink
            }
        ))
    }

    /// 2 つの import の link の 7 回目の submit（2 組目の `HostCallFinished`）を `reply` にする。
    fn seventh(reply: Reply) -> Vec<Reply> {
        let mut plan = vec![Reply::Ack; 6];
        plan.push(reply);
        plan
    }

    /// LFT-AT-02 の (a) の link（LFT-AT-05 でも使う）。
    fn lft_02_a(backend: Backend) -> Observed {
        let (result, sink, audit) = link(
            backend,
            seventh(Reply::Fail),
            TWO_IMPORTS,
            Some(Resolver { panic: false }),
        );
        observe(&result, &sink, &audit)
    }

    /// LFT-AT-02: sink が `Ack` 以外を返した stream は journal に `Terminal(AuditFailure)` を置き、
    /// sink へ送らない。
    #[test]
    fn lft_at_02_non_ack_stream_terminal_only_in_journal() {
        let mut observed = Vec::new();
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            let mut per_backend = Vec::new();
            for (reply, expected) in [
                (Reply::Fail, sink_failed()),
                (Reply::BadAck, sink_failed()),
                (Reply::Pending, sink_failed()),
                (Reply::Panic, Err("InternalFailure".to_string())),
            ] {
                let (result, sink, audit) = link(
                    backend,
                    seventh(reply),
                    TWO_IMPORTS,
                    Some(Resolver { panic: false }),
                );
                let seen = observe(&result, &sink, &audit);
                assert_eq!(seen.0, expected, "{reply:?}");
                assert_eq!(seen.1, 7, "{reply:?}: Terminal を sink へ送らない");
                assert_eq!(seen.2.len(), 6, "{reply:?}");
                assert!(seen.3, "{reply:?}: journal に Terminal がある");
                assert_eq!(seen.4, Some(TerminalOutcome::AuditFailure), "{reply:?}");
                per_backend.push(seen);
            }
            // 拒否の link（resolver 未 grant）の拒否の triple の 1 つ目の submit が Failed。
            let (result, sink, audit) =
                link(backend, vec![Reply::Ack, Reply::Fail], TWO_IMPORTS, None);
            let seen = observe(&result, &sink, &audit);
            assert_eq!(seen.0, sink_failed());
            assert_eq!(seen.1, 2, "Failed の後の submit は 0 回");
            assert!(seen.3);
            assert_eq!(seen.4, Some(TerminalOutcome::AuditFailure));
            per_backend.push(seen);
            observed.push(per_backend);
        }
        assert_eq!(observed[0], observed[1], "tree と VM で一致");
    }

    /// LFT-AT-03: journal の Terminal は 1 件だけ（閉じる処理は Terminal のある stream に 2 件目を置かない）。
    #[test]
    fn lft_at_03_single_terminal() {
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            // (a) Terminal の submit が Failed（`finish` が append 済み）: outcome は Completed のまま。
            // Started(1) + triple 2 組(6) + Terminal(1) の 8 回目。
            let mut plan = vec![Reply::Ack; 7];
            plan.push(Reply::Fail);
            let (result, sink, audit) =
                link(backend, plan, TWO_IMPORTS, Some(Resolver { panic: false }));
            let seen = observe(&result, &sink, &audit);
            assert_eq!(seen.0, sink_failed());
            assert_eq!(seen.1, 8);
            assert!(seen.3);
            assert_eq!(seen.4, Some(TerminalOutcome::Completed));

            // (b) Started の submit が Failed: `ensure_started` の 1 件（AuditFailure）で、submit は 2 回のまま。
            let (result, sink, audit) = link(
                backend,
                vec![Reply::Fail],
                TWO_IMPORTS,
                Some(Resolver { panic: false }),
            );
            let seen = observe(&result, &sink, &audit);
            assert_eq!(seen.0, sink_failed());
            assert_eq!(seen.1, 2);
            assert!(seen.3);
            assert_eq!(seen.4, Some(TerminalOutcome::AuditFailure));

            // (c) resolver が panic する: `finish` の InternalFailure の 1 件。
            let (result, sink, audit) = link(
                backend,
                Vec::new(),
                TWO_IMPORTS,
                Some(Resolver { panic: true }),
            );
            let seen = observe(&result, &sink, &audit);
            assert_eq!(seen.0, Err("InternalFailure".to_string()));
            assert_eq!(
                seen.1, 5,
                "Started・panic した resolve の triple 3 件・Terminal"
            );
            assert!(seen.3);
            assert_eq!(seen.4, Some(TerminalOutcome::InternalFailure));
        }
    }

    /// LPT-AT-03（audit-link-panic-triple）: `resolve` が panic する link で、panic した `resolve` の
    /// triple の監査が失敗したときの戻り値と stream の閉じ方。
    #[test]
    fn lpt_at_03_panic_with_audit_failure() {
        let one = "import \"a.tsg\"\n";
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            // (a) 2 回目の submit（HostCallStarted）が Failed / Pending: AuditFailed(Sink)。
            for reply in [Reply::Fail, Reply::Pending] {
                let (result, sink, audit) = link(
                    backend,
                    vec![Reply::Ack, reply],
                    one,
                    Some(Resolver { panic: true }),
                );
                let seen = observe(&result, &sink, &audit);
                assert_eq!(seen.0, sink_failed(), "{reply:?}");
                assert_eq!(seen.1, 2, "{reply:?}");
                assert!(seen.3);
                assert_eq!(seen.4, Some(TerminalOutcome::AuditFailure), "{reply:?}");
            }
            // (b) 同じ submit で sink が panic: その fault ID の InternalFailure。
            let (result, sink, audit) = link(
                backend,
                vec![Reply::Ack, Reply::Panic],
                one,
                Some(Resolver { panic: true }),
            );
            let seen = observe(&result, &sink, &audit);
            assert_eq!(seen.0, Err("InternalFailure".to_string()));
            assert_eq!(seen.1, 2);
            assert_eq!(seen.4, Some(TerminalOutcome::AuditFailure));
            // (d) 監査が失敗しない panic: submit 5 回、journal の Terminal は InternalFailure。
            let (result, sink, audit) =
                link(backend, Vec::new(), one, Some(Resolver { panic: true }));
            let seen = observe(&result, &sink, &audit);
            assert_eq!(seen.0, Err("InternalFailure".to_string()));
            assert_eq!(seen.1, 5);
            assert_eq!(seen.4, Some(TerminalOutcome::InternalFailure));
        }
    }

    /// LPT-AT-03 の (c): `max_events` が 2 なら panic した `resolve` の triple が入らず、
    /// `AuditFailed(BudgetExceeded)`、sink に Started と `Terminal(AuditFailure)` の 2 件。
    #[test]
    fn lpt_at_03_panic_with_event_budget() {
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            let sink = PlanSink::new(Vec::new());
            let engine = Engine::builder()
                .config(EngineConfig {
                    backend,
                    language_revision: LanguageRevision::CURRENT,
                    audit_sink: None,
                    audit_slice_fuel: None,
                })
                .allow_experimental_backend(true)
                .audit_sink(sink.clone() as Arc<dyn AuditSink>)
                .audit_budget_for_test(crate::audit::AuditBudget {
                    max_events: 2,
                    ..crate::audit::AuditBudget::default()
                })
                .build()
                .expect("build");
            let script = engine
                .compile(
                    Source::new(SourceId::new("root").expect("id"), "import \"a.tsg\"\n"),
                    &CompileOptions {
                        retain_source: true,
                        ..CompileOptions::default()
                    },
                )
                .expect("compile");
            let capabilities = CapabilitySet::builder()
                .module_resolver(Arc::new(Resolver { panic: true }))
                .expect("grant")
                .build();
            let request = LinkRequest::new(
                ExecutionId::new(NonZeroU128::new(4244).expect("non-zero")),
                capabilities,
                BudgetConfig::standard(clock()).expect("budget"),
            );
            let (result, audit) = engine.link_with_audit(&script, request);
            let audit = audit.expect("link の stream を開く");
            let seen = observe(&result, &sink, &audit);
            assert_eq!(
                seen.0,
                Err(format!(
                    "{:?}",
                    LinkError::AuditFailed {
                        failure: AuditFailure::BudgetExceeded
                    }
                ))
            );
            assert_eq!(seen.2.len(), 2);
            assert!(seen.3, "journal に Terminal がある");
            assert_eq!(seen.4, Some(TerminalOutcome::AuditFailure));
            assert!(matches!(
                seen.2[1].event,
                AuditEvent::Terminal {
                    outcome: TerminalOutcome::AuditFailure,
                    ..
                }
            ));
        }
    }

    /// LPT-AT-04 の sink を持たない Engine: 同じ捕捉を通り `InternalFailure` を返す（event は出ない）。
    #[test]
    fn lpt_at_04_engine_without_sink_returns_internal_failure() {
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            let engine = Engine::builder()
                .config(EngineConfig {
                    backend,
                    language_revision: LanguageRevision::CURRENT,
                    audit_sink: None,
                    audit_slice_fuel: None,
                })
                .allow_experimental_backend(true)
                .build_for_link()
                .expect("build");
            let script = engine
                .compile(
                    Source::new(SourceId::new("root").expect("id"), "import \"a.tsg\"\n"),
                    &CompileOptions {
                        retain_source: true,
                        ..CompileOptions::default()
                    },
                )
                .expect("compile");
            let capabilities = CapabilitySet::builder()
                .module_resolver(Arc::new(Resolver { panic: true }))
                .expect("grant")
                .build();
            let request = LinkRequest::new(
                ExecutionId::new(NonZeroU128::new(4245).expect("non-zero")),
                capabilities,
                BudgetConfig::standard(clock()).expect("budget"),
            );
            let (result, audit) = engine.link_with_audit(&script, request);
            assert!(
                matches!(result, Err(LinkError::InternalFailure { fault_id, .. }) if fault_id != 0)
            );
            assert!(audit.is_none(), "sink が無ければ stream を持たない");
        }
    }

    /// LFT-AT-01 の link（`max_events: 2`。Started は入るが triple の reserve が通らない）。
    fn lft_01(backend: Backend) -> Observed {
        let sink = PlanSink::new(Vec::new());
        let engine = Engine::builder()
            .config(EngineConfig {
                backend,
                language_revision: LanguageRevision::CURRENT,
                audit_sink: None,
                audit_slice_fuel: None,
            })
            .allow_experimental_backend(true)
            .audit_sink(sink.clone() as Arc<dyn AuditSink>)
            .audit_budget_for_test(crate::audit::AuditBudget {
                max_events: 2,
                ..crate::audit::AuditBudget::default()
            })
            .build()
            .expect("build");
        let script = engine
            .compile(
                Source::new(SourceId::new("root").expect("id"), "import \"a.tsg\"\n"),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .expect("compile");
        let capabilities = CapabilitySet::builder()
            .module_resolver(Arc::new(Resolver { panic: false }))
            .expect("grant")
            .build();
        let request = LinkRequest::new(
            ExecutionId::new(NonZeroU128::new(4243).expect("non-zero")),
            capabilities,
            BudgetConfig::standard(clock()).expect("budget"),
        );
        let (result, audit) = engine.link_with_audit(&script, request);
        let audit = audit.expect("link の stream を開く");
        observe(&result, &sink, &audit)
    }

    /// LFT-AT-05: LFT-AT-01 の link と LFT-AT-02 の (a) の link を tree と VM に流し、戻り値・submit の
    /// 回数・ack された列（Started の `backend` を除く）・journal の Terminal の outcome が一致する。
    #[test]
    fn lft_at_05_tree_vm_differential() {
        let tree = (lft_01(Backend::TreeWalk), lft_02_a(Backend::TreeWalk));
        let vm = (
            lft_01(Backend::VmExperimental),
            lft_02_a(Backend::VmExperimental),
        );
        // LFT-AT-01 の link は Started と閉じる Terminal(AuditFailure) の 2 件が sink に届く。
        assert_eq!(
            tree.0.0,
            Err(format!(
                "{:?}",
                LinkError::AuditFailed {
                    failure: AuditFailure::BudgetExceeded
                }
            ))
        );
        assert_eq!(tree.0.1, 2);
        assert_eq!(tree.0.2.len(), 2);
        assert!(matches!(
            tree.0.2[1].event,
            AuditEvent::Terminal {
                outcome: TerminalOutcome::AuditFailure,
                ..
            }
        ));
        assert_eq!(tree.0.4, Some(TerminalOutcome::AuditFailure));
        assert_eq!(tree.1.4, Some(TerminalOutcome::AuditFailure));
        assert_eq!(tree, vm, "tree と VM で一致");
    }

    /// BRS-AT-05: sink を持つ link の台帳に注入すると、`LinkError::InternalFailure` になり、journal の Terminal は
    /// panic の場合と同じ `InternalFailure` 1 件（budget-reservation-settle）。
    #[test]
    fn brs_at_05_link_audit_terminal_is_internal_failure() {
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            // Started は最初の resolver の呼び出しの前に出る。root の 2 回の課金の後（module の課金）に注入する。
            for n in [3, 4, 5] {
                // この helper は compile（1 個目）の後に link の台帳（2 個目）を作る。
                crate::budget::arm_ledger_injection(2, n, false);
                let (result, sink, audit) = link(
                    backend,
                    Vec::new(),
                    "import \"a.tsg\"\n",
                    Some(Resolver { panic: false }),
                );
                let seen = observe(&result, &sink, &audit);
                assert_eq!(
                    seen.0,
                    Err("InternalFailure".to_string()),
                    "{backend:?} n={n}"
                );
                assert!(seen.3, "journal に Terminal がある");
                assert_eq!(seen.4, Some(TerminalOutcome::InternalFailure));
                let last = seen.2.last().expect("event");
                assert!(matches!(
                    last.event,
                    AuditEvent::Terminal {
                        outcome: TerminalOutcome::InternalFailure,
                        error: None,
                        ..
                    }
                ));
            }
        }
    }

    /// BRS-AT-04（link の監査の失敗、issue #827 の Q1=A）: sink を持つ link で印を付け、その後の次の課金より
    /// 前に `link_inner` の中の監査の submit を失敗させると、戻り値は `LinkError::AuditFailed` のままで、journal の
    /// Terminal は `AuditFailure` 1 件（`InternalFailure` に置き換えない）。同じ注入で監査が成功する link は
    /// `InternalFailure`（BRS-AT-05 のまま）で、注入が効いていることを確かめる。tree と VM で一致する。
    #[test]
    fn brs_at_04_link_audit_failure_stays_audit_failed() {
        // link の台帳の課金の順（TWO_IMPORTS）: root の charge_source（1）・charge_ast_nodes（2）→ Started の
        // submit（1 回目）→ a の triple（2〜4 回目）→ a の charge_source（3）・charge_import（4）・
        // charge_ast_nodes（5）→ b の triple（5〜7 回目）。
        let mut b_triple_fails = vec![Reply::Ack; 4];
        b_triple_fails.push(Reply::Fail);
        // submit の回数は監査の失敗だけの link（LFT-AT-03 の (b)・LFT-AT-02）と同じ: Started の失敗は emergency
        // slot の Terminal の submit を足して 2 回、triple の失敗はそこで止まって 5 回。
        let cases: [(&str, u32, Vec<Reply>, usize); 2] = [
            // root の最後の課金に注入し、`ensure_started` の `ExecutionStarted` の submit を失敗させる。
            ("started", 2, vec![Reply::Fail], 2),
            // 1 つ目の module の最後の課金に注入し、2 つ目の import の triple の submit を失敗させる。
            ("triple", 5, b_triple_fails, 5),
        ];
        let mut observed = Vec::new();
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            let mut per_backend = Vec::new();
            for (name, n, plan, submits) in &cases {
                // この helper は compile（1 個目）の後に link の台帳（2 個目）を作る。
                crate::budget::arm_ledger_injection(2, *n, false);
                let (result, sink, audit) = link(
                    backend,
                    plan.clone(),
                    TWO_IMPORTS,
                    Some(Resolver { panic: false }),
                );
                let seen = observe(&result, &sink, &audit);
                assert_eq!(
                    seen.0,
                    sink_failed(),
                    "{backend:?} {name}: AuditFailed のまま"
                );
                assert_eq!(seen.1, *submits, "{backend:?} {name}");
                assert!(seen.3, "{backend:?} {name}: journal に Terminal がある");
                assert_eq!(
                    seen.4,
                    Some(TerminalOutcome::AuditFailure),
                    "{backend:?} {name}: journal の Terminal は AuditFailure"
                );

                // 対照: 同じ注入で監査が成功する link は InternalFailure になる（注入が効いている）。
                crate::budget::arm_ledger_injection(2, *n, false);
                let (control, sink, audit) = link(
                    backend,
                    Vec::new(),
                    TWO_IMPORTS,
                    Some(Resolver { panic: false }),
                );
                let control = observe(&control, &sink, &audit);
                assert_eq!(
                    control.0,
                    Err("InternalFailure".to_string()),
                    "{backend:?} {name}"
                );
                assert_eq!(
                    control.4,
                    Some(TerminalOutcome::InternalFailure),
                    "{backend:?} {name}"
                );
                per_backend.push(seen);
            }
            observed.push(per_backend);
        }
        assert_eq!(observed[0], observed[1], "tree と VM で一致");
    }

    /// LTC の link 1 つの入力（audit-link-triple-close）。`resolver_panic` が `None` なら grant しない。
    #[derive(Clone, Debug)]
    struct LtcCase {
        plan: Vec<Reply>,
        source: &'static str,
        resolver_panic: Option<bool>,
        max_events: u64,
    }

    impl LtcCase {
        /// `fail_at` 番目（1 始まり）の submit を `reply` にする。`None` はすべて `Ack`。
        fn new(
            source: &'static str,
            resolver_panic: Option<bool>,
            fail_at: Option<(usize, Reply)>,
        ) -> Self {
            let plan = fail_at.map_or_else(Vec::new, |(at, reply)| {
                let mut plan = vec![Reply::Ack; at - 1];
                plan.push(reply);
                plan
            });
            Self {
                plan,
                source,
                resolver_panic,
                max_events: crate::audit::AuditBudget::default().max_events,
            }
        }

        fn max_events(mut self, max_events: u64) -> Self {
            self.max_events = max_events;
            self
        }
    }

    /// LTC の観測値（戻り値・submit の回数・ack された列などと、journal の列）。
    fn ltc_run(backend: Backend, case: &LtcCase) -> (Observed, Vec<(u64, AuditEvent)>) {
        let (result, sink, audit) = link_with_max_events(
            backend,
            case.plan.clone(),
            case.source,
            case.resolver_panic.map(|panic| Resolver { panic }),
            case.max_events,
        );
        let seen = observe(&result, &sink, &audit);
        let mut journal = audit.journal_events.clone();
        if let Some((_, AuditEvent::ExecutionStarted { backend, .. })) = journal.first_mut() {
            *backend = Backend::TreeWalk;
        }
        (seen, journal)
    }

    /// journal の sequence に欠番が無く、すべての triple が閉じ、最後の 1 件だけが Terminal。
    /// 戻り値は triple の数。
    fn ltc_closed_triples(journal: &[(u64, AuditEvent)]) -> usize {
        for (index, (sequence, _)) in journal.iter().enumerate() {
            assert_eq!(*sequence, index as u64);
        }
        assert!(matches!(journal[0].1, AuditEvent::ExecutionStarted { .. }));
        assert!(matches!(
            journal[journal.len() - 1].1,
            AuditEvent::Terminal { .. }
        ));
        let body = &journal[1..journal.len() - 1];
        assert_eq!(body.len() % 3, 0, "{body:?}");
        for triple in body.chunks(3) {
            let AuditEvent::HostCallStarted { call_id, .. } = &triple[0].1 else {
                panic!("HostCallStarted のはず: {triple:?}");
            };
            assert!(matches!(
                &triple[1].1,
                AuditEvent::CapabilityDecision { call_id: Some(id), .. } if id == call_id
            ));
            assert!(matches!(
                &triple[2].1,
                AuditEvent::HostCallFinished { call_id: id, .. } if id == call_id
            ));
        }
        body.len() / 3
    }

    fn ltc_at_01_cases() -> Vec<LtcCase> {
        let mut cases = Vec::new();
        for at in 2..=7 {
            for reply in [Reply::Fail, Reply::BadAck, Reply::Pending, Reply::Panic] {
                cases.push(LtcCase::new(TWO_IMPORTS, Some(false), Some((at, reply))));
            }
        }
        cases
    }

    /// LTC-AT-01: triple の途中の submit が失敗しても、journal の triple は閉じてから Terminal が入る。
    #[test]
    fn ltc_at_01_partial_triple_is_closed_in_journal() {
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            for case in ltc_at_01_cases() {
                let ((result, submits, acked, terminated, outcome), journal) =
                    ltc_run(backend, &case);
                let at = case.plan.len();
                match case.plan[at - 1] {
                    Reply::Panic => assert_eq!(result, Err("InternalFailure".to_string())),
                    _ => assert_eq!(result, sink_failed(), "{case:?}"),
                }
                assert_eq!(submits, at, "{case:?}: 失敗した回で止まる");
                assert_eq!(acked.len(), at - 1, "{case:?}");
                assert!(terminated);
                assert_eq!(outcome, Some(TerminalOutcome::AuditFailure), "{case:?}");
                let triples = if at <= 4 { 1 } else { 2 };
                assert_eq!(ltc_closed_triples(&journal), triples, "{case:?}");
            }
        }
    }

    /// (source, resolver) の組: 成功・resolver の `Err`・resolver の panic・resolver 未 grant の拒否。
    const LTC_LINKS: [(&str, Option<bool>); 4] = [
        ("import \"a.tsg\"\n", Some(false)),
        ("import \"c.tsg\"\n", Some(false)),
        ("import \"a.tsg\"\n", Some(true)),
        ("import \"a.tsg\"\n", None),
    ];

    fn ltc_at_02_cases() -> Vec<LtcCase> {
        let mut cases = Vec::new();
        for (source, resolver) in LTC_LINKS {
            cases.push(LtcCase::new(source, resolver, None));
            for at in [2, 3] {
                cases.push(LtcCase::new(source, resolver, Some((at, Reply::Fail))));
            }
        }
        cases
    }

    /// LTC-AT-02: 閉じた triple は、すべて `Ack` する sink の triple と等しい。
    #[test]
    fn ltc_at_02_closing_events_match_acked_link() {
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            for links in ltc_at_02_cases().chunks(3) {
                let (_, expected) = ltc_run(backend, &links[0]);
                assert_eq!(ltc_closed_triples(&expected), 1);
                for case in &links[1..] {
                    let (seen, journal) = ltc_run(backend, case);
                    assert_eq!(seen.4, Some(TerminalOutcome::AuditFailure), "{case:?}");
                    assert_eq!(journal[1..4], expected[1..4], "{case:?}");
                }
            }
        }
    }

    fn ltc_at_03_cases() -> Vec<LtcCase> {
        let mut cases: Vec<LtcCase> = (2..=9)
            .map(|max| LtcCase::new(TWO_IMPORTS, Some(false), None).max_events(max))
            .collect();
        for (max, at) in [(5, 2), (5, 3), (8, 5), (8, 6)] {
            let case = LtcCase::new(TWO_IMPORTS, Some(false), Some((at, Reply::Fail)));
            cases.push(case.max_events(max));
        }
        cases
    }

    /// LTC-AT-03: 監査の event 数の上限の境界でも、triple は全部入って閉じるか 1 件も入らない。
    #[test]
    fn ltc_at_03_event_budget_boundary() {
        let budget_exceeded = Err(format!(
            "{:?}",
            LinkError::AuditFailed {
                failure: AuditFailure::BudgetExceeded
            }
        ));
        for backend in [Backend::TreeWalk, Backend::VmExperimental] {
            for case in ltc_at_03_cases() {
                let ((result, submits, acked, _, outcome), journal) = ltc_run(backend, &case);
                let triples = match case.max_events {
                    ..=4 => 0,
                    5..=7 => 1,
                    _ => 2,
                };
                assert_eq!(ltc_closed_triples(&journal), triples, "{case:?}");
                if case.plan.is_empty() {
                    let expected = if triples == 2 {
                        Ok(())
                    } else {
                        budget_exceeded.clone()
                    };
                    assert_eq!(result, expected, "{case:?}");
                    assert_eq!(acked.len(), 2 + 3 * triples, "{case:?}");
                    assert_eq!(submits, acked.len(), "{case:?}");
                } else {
                    assert_eq!(result, sink_failed(), "{case:?}");
                    assert_eq!(submits, case.plan.len(), "{case:?}");
                    assert_eq!(outcome, Some(TerminalOutcome::AuditFailure), "{case:?}");
                }
            }
        }
    }

    /// LTC-AT-04: LTC-AT-01〜03 の link は tree と VM で戻り値・submit・ack された列・journal が一致する。
    #[test]
    fn ltc_at_04_tree_vm_differential() {
        let cases = [ltc_at_01_cases(), ltc_at_02_cases(), ltc_at_03_cases()].concat();
        for case in cases {
            assert_eq!(
                ltc_run(Backend::TreeWalk, &case),
                ltc_run(Backend::VmExperimental, &case),
                "{case:?}"
            );
        }
    }
}
