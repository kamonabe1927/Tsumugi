//! record/replay の crate 内部の土台（determinism-and-audit §6・§9.2）。
//!
//! 1 本目のスライス（`audit-record-replay`）の範囲: §6 の record の型、§9.2 の request fingerprint、
//! §6.2 の strict replay matcher。どの実行経路にもつながない（record も replay も起きない）。
//! crate 内部（`pub(crate)`）にとどめ、公開の入口は後続のスライスで決める。
//!
//! encode は [`crate::audit::cbor`] の [`Encode`] と helper だけを使い、CBOR の header・長さを
//! 自前で書かない（§9.2 末尾: audit encoder と record encoder は別実装の size 推定を持たない）。

use std::collections::BTreeMap;

use crate::audit::cbor::{
    CborError, CborOut, Encode, array_header, boolean, bytes, int, text, uint,
};
use crate::audit::{EffectStatus, HostTimestamp};
use crate::capability::OperationId;
use crate::determinism::canonicalize_float;
use crate::embedding::hash::sha256;

/// monotonic clock の opaque な u64 ns tick（§6・§9.2）。値は `MonotonicInstant::as_nanos()` で、
/// clock instance の識別子は持たない。fingerprint にも matcher の比較にも入らない。
pub(crate) type MonotonicTick = u64;

/// fingerprint の domain separator（末尾 NUL を含む 24 byte、§9.2）。
pub(crate) const FINGERPRINT_DOMAIN: &[u8; 24] = b"TSUMUGI-HOST-REQUEST-V1\0";

/// host 境界の operation（§5 の 5 つの入口と §4.3 の filesystem）。tag は宣言順の 0 始まり。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HostOperation {
    /// import の解決。
    ResolveModule,
    /// 入力の読み取り。
    ReadInput,
    /// 出力の書き込み（response を持たなくてよい）。
    WriteOutput,
    /// wall clock。
    WallClock,
    /// filesystem。
    Filesystem,
    /// host function。
    HostFunction,
}

impl HostOperation {
    /// response を必ず持つ operation か（§6.2 の「response必須operation」）。`WriteOutput` 以外。
    pub(crate) fn requires_response(self) -> bool {
        !matches!(self, Self::WriteOutput)
    }
}

/// request の対象（§9.2 の「host function ID または capability operation ID」）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum RecordTarget {
    /// capability operation ID。
    Operation(OperationId),
    /// `HostFunctionId` の u128 big-endian。
    HostFunction([u8; 16]),
}

/// record 用の値（§9.2 の Value の tag 順）。tag 7（Error）は作らない（番号は空けておく）。
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RecordedValue {
    /// Null（tag 0）。
    Null,
    /// Bool（tag 1）。
    Bool(bool),
    /// Int（tag 2）。
    Int(i64),
    /// Float（tag 3）。encode のとき NaN を canonical NaN へ揃える。
    Float(f64),
    /// String（tag 4）。
    String(String),
    /// List（tag 5）。
    List(Vec<RecordedValue>),
    /// Dict（tag 6）。key の UTF-8 byte 順。
    Dict(BTreeMap<String, RecordedValue>),
}

/// record する request（§9.2）。execution ID・call ID・timestamp・worker・redaction の結果は持たない。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RecordedHostRequest {
    /// operation の stable ID。
    pub operation: HostOperation,
    /// 対象。
    pub target: RecordTarget,
    /// language revision。
    pub language_revision: String,
    /// capability set ID（32 byte）。
    pub capability_set_id: [u8; 32],
    /// 型 tag 付きの raw argument / resource payload。
    pub payload: Vec<RecordedValue>,
}

/// record する response（§6.1）。
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RecordedHostResponse {
    /// 値なしの成功（tag 0）。
    Unit,
    /// 値（tag 1）。
    Value(RecordedValue),
    /// script に見える canonical な host error（tag 2）。
    HostError {
        /// error code。
        code: String,
        /// error message。
        message: String,
    },
}

/// `prepare` に渡す意図（§6）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RecordIntent {
    /// store 内で一意な index。
    pub index: u64,
    /// call ID。
    pub call_id: u64,
    /// operation。
    pub operation: HostOperation,
    /// request fingerprint。
    pub request_fingerprint: [u8; 32],
    /// 準備時の tick。
    pub prepared_at: MonotonicTick,
}

/// completion の終わり方（§6）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RecordDisposition {
    /// 完了。
    Finished,
    /// 外部効果の開始前に cancel された。
    Cancelled,
    /// 開始後に完了不明のまま切り離された。
    Detached,
}

/// `finish` に渡す結果（§6）。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RecordCompletion {
    /// response。
    pub response: Option<RecordedHostResponse>,
    /// effect の状態。
    pub effect_status: EffectStatus,
    /// wall clock の時刻。
    pub wall_timestamp: HostTimestamp,
    /// 完了時の tick。
    pub completed_at: MonotonicTick,
    /// 終わり方。
    pub disposition: RecordDisposition,
}

/// `prepare` が返す token（§6）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RecordToken {
    /// index。
    pub index: u64,
    /// nonce。
    pub nonce: u128,
}

/// store が読み戻す 1 件（§6）。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReplayEntry {
    /// 意図。
    pub intent: RecordIntent,
    /// 結果。
    pub completion: RecordCompletion,
}

/// `RecordStore` の失敗（§6）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub(crate) enum RecordStoreError {
    /// store に届かない・durable にできない。
    Unavailable,
    /// store の約束に反する（同じ token への異なる内容の `finish`、index の重複など）。
    Protocol,
}

/// host が実装する record の保存先（§6）。`prepare`・`finish` は return 前に durable でなければならない。
pub(crate) trait RecordStore: Send + Sync {
    /// 外部 call の前に意図を durable にする。
    fn prepare(&self, intent: &RecordIntent) -> Result<RecordToken, RecordStoreError>;
    /// 外部 call の後に結果を durable にする。
    fn finish(
        &self,
        token: &RecordToken,
        completion: &RecordCompletion,
    ) -> Result<(), RecordStoreError>;
}

// ---- encode（§9.2。audit::cbor の共有 encoder を使う） ----

/// `[tag, field...]` の header。`fields` は tag 以降の要素数。
fn variant<O: CborOut>(out: &mut O, tag: u64, fields: usize) -> Result<(), CborError> {
    array_header(out, 1 + fields)?;
    uint(out, tag)
}

impl Encode for HostOperation {
    fn encode<O: CborOut>(&self, out: &mut O) -> Result<(), CborError> {
        let tag = match self {
            Self::ResolveModule => 0,
            Self::ReadInput => 1,
            Self::WriteOutput => 2,
            Self::WallClock => 3,
            Self::Filesystem => 4,
            Self::HostFunction => 5,
        };
        variant(out, tag, 0)
    }
}

impl Encode for RecordTarget {
    fn encode<O: CborOut>(&self, out: &mut O) -> Result<(), CborError> {
        match self {
            Self::Operation(id) => {
                variant(out, 0, 1)?;
                text(out, id.as_str())
            }
            Self::HostFunction(id) => {
                variant(out, 1, 1)?;
                bytes(out, id)
            }
        }
    }
}

impl Encode for RecordedValue {
    fn encode<O: CborOut>(&self, out: &mut O) -> Result<(), CborError> {
        match self {
            Self::Null => variant(out, 0, 0),
            Self::Bool(b) => {
                variant(out, 1, 1)?;
                boolean(out, *b)
            }
            Self::Int(i) => {
                variant(out, 2, 1)?;
                int(out, *i)
            }
            Self::Float(f) => {
                variant(out, 3, 1)?;
                bytes(out, &canonicalize_float(*f).to_bits().to_be_bytes())
            }
            Self::String(s) => {
                variant(out, 4, 1)?;
                text(out, s)
            }
            Self::List(items) => {
                variant(out, 5, 1)?;
                items.encode(out)
            }
            Self::Dict(map) => {
                variant(out, 6, 1)?;
                map.encode(out)
            }
        }
    }
}

impl Encode for RecordedHostRequest {
    fn encode<O: CborOut>(&self, out: &mut O) -> Result<(), CborError> {
        array_header(out, 5)?;
        self.operation.encode(out)?;
        self.target.encode(out)?;
        self.language_revision.encode(out)?;
        self.capability_set_id.encode(out)?;
        self.payload.encode(out)
    }
}

impl Encode for RecordedHostResponse {
    fn encode<O: CborOut>(&self, out: &mut O) -> Result<(), CborError> {
        match self {
            Self::Unit => variant(out, 0, 0),
            Self::Value(v) => {
                variant(out, 1, 1)?;
                v.encode(out)
            }
            Self::HostError { code, message } => {
                variant(out, 2, 2)?;
                text(out, code)?;
                text(out, message)
            }
        }
    }
}

/// `SHA-256("TSUMUGI-HOST-REQUEST-V1\0" || deterministic_cbor(request))`（§9.2）。
pub(crate) fn request_fingerprint(request: &RecordedHostRequest) -> Result<[u8; 32], CborError> {
    let body = crate::audit::cbor::encode_to_vec(request)?;
    let mut input = Vec::with_capacity(FINGERPRINT_DOMAIN.len() + body.len());
    input.extend_from_slice(FINGERPRINT_DOMAIN);
    input.extend_from_slice(&body);
    Ok(sha256(&input))
}

// ---- strict replay matcher（§6.2） ----

/// replay の食い違いの種類（§6.2）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReplayMismatchKind {
    /// entry が残っていない。
    EntryExhausted,
    /// `intent.index` がカーソル位置または entry の index と違う。
    IndexMismatch,
    /// operation が違う。
    OperationMismatch,
    /// call ID が違う。
    CallIdMismatch,
    /// request fingerprint が違う。
    FingerprintMismatch,
    /// `disposition` が `Finished` でない。
    NotFinished,
    /// `effect_status` が `Unknown`。
    EffectUnknown,
    /// response 必須の operation で response が無い。
    MissingResponse,
    /// 使われずに残った entry がある。
    SurplusEntries,
}

/// catch 不能の `ReplayMismatch`（§6.2）。`index` は食い違いを見つけたときのカーソル位置。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ReplayMismatch {
    /// カーソル位置（0 始まり。それまでに消費した entry の数）。
    pub index: u64,
    /// 種類。
    pub kind: ReplayMismatchKind,
}

/// entry を順に突き合わせる strict matcher。構築は entry 列を検証せず、失敗しない。
#[derive(Debug)]
pub(crate) struct ReplayCursor {
    entries: Vec<ReplayEntry>,
    pos: usize,
}

impl ReplayCursor {
    /// entry 列から作る。
    pub(crate) fn new(entries: Vec<ReplayEntry>) -> Self {
        Self { entries, pos: 0 }
    }

    fn mismatch(&self, kind: ReplayMismatchKind) -> ReplayMismatch {
        ReplayMismatch {
            index: self.pos as u64,
            kind,
        }
    }

    /// 次の entry が `intent` と一致すれば、その completion を返してカーソルを進める。
    /// 最初に食い違った点を返し、そのときカーソルは進めない。
    pub(crate) fn next(
        &mut self,
        intent: &RecordIntent,
    ) -> Result<&RecordCompletion, ReplayMismatch> {
        use ReplayMismatchKind as K;
        let Some(entry) = self.entries.get(self.pos) else {
            return Err(self.mismatch(K::EntryExhausted));
        };
        let cursor = self.pos as u64;
        let kind = if intent.index != cursor || intent.index != entry.intent.index {
            Some(K::IndexMismatch)
        } else if intent.operation != entry.intent.operation {
            Some(K::OperationMismatch)
        } else if intent.call_id != entry.intent.call_id {
            Some(K::CallIdMismatch)
        } else if intent.request_fingerprint != entry.intent.request_fingerprint {
            Some(K::FingerprintMismatch)
        } else if entry.completion.disposition != RecordDisposition::Finished {
            Some(K::NotFinished)
        } else if entry.completion.effect_status == EffectStatus::Unknown {
            Some(K::EffectUnknown)
        } else if entry.intent.operation.requires_response() && entry.completion.response.is_none()
        {
            Some(K::MissingResponse)
        } else {
            None
        };
        if let Some(kind) = kind {
            return Err(self.mismatch(kind));
        }
        self.pos += 1;
        Ok(&self.entries[self.pos - 1].completion)
    }

    /// 使われずに残った entry があれば `SurplusEntries`（index は残った最初の entry の位置）。
    pub(crate) fn finish(self) -> Result<(), ReplayMismatch> {
        if self.pos < self.entries.len() {
            Err(self.mismatch(ReplayMismatchKind::SurplusEntries))
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::cbor::{encode_to_vec, encoded_len};
    use std::sync::Arc;

    fn req(op: HostOperation, payload: Vec<RecordedValue>) -> RecordedHostRequest {
        RecordedHostRequest {
            operation: op,
            target: RecordTarget::Operation(OperationId::new("test.write")),
            language_revision: "rev1".into(),
            capability_set_id: [0xAB; 32],
            payload,
        }
    }

    fn fp(r: &RecordedHostRequest) -> [u8; 32] {
        request_fingerprint(r).unwrap()
    }

    fn intent(index: u64, call_id: u64, op: HostOperation, f: [u8; 32]) -> RecordIntent {
        RecordIntent {
            index,
            call_id,
            operation: op,
            request_fingerprint: f,
            prepared_at: 7,
        }
    }

    fn completion(resp: Option<RecordedHostResponse>) -> RecordCompletion {
        RecordCompletion {
            response: resp,
            effect_status: EffectStatus::Committed,
            wall_timestamp: HostTimestamp {
                unix_nanoseconds: 1,
            },
            completed_at: 9,
            disposition: RecordDisposition::Finished,
        }
    }

    fn entry(index: u64, call_id: u64, op: HostOperation) -> ReplayEntry {
        ReplayEntry {
            intent: intent(index, call_id, op, [index as u8; 32]),
            completion: completion(Some(RecordedHostResponse::Unit)),
        }
    }

    // RRC-AT-01
    #[test]
    fn rrc_at_01_golden_bytes_and_fingerprint() {
        let r = req(
            HostOperation::WriteOutput,
            vec![RecordedValue::String("hi".into())],
        );
        let mut expected = vec![0x85, 0x81, 0x02, 0x82, 0x00, 0x6a];
        expected.extend_from_slice(b"test.write");
        expected.extend_from_slice(&[0x64]);
        expected.extend_from_slice(b"rev1");
        expected.extend_from_slice(&[0x58, 0x20]);
        expected.extend_from_slice(&[0xAB; 32]);
        expected.extend_from_slice(&[0x81, 0x82, 0x04, 0x62, b'h', b'i']);
        assert_eq!(encode_to_vec(&r).unwrap(), expected);

        let mut input = b"TSUMUGI-HOST-REQUEST-V1\0".to_vec();
        assert_eq!(input.len(), 24);
        input.extend_from_slice(&expected);
        assert_eq!(fp(&r), sha256(&input));

        // call_id・index・prepared_at は fingerprint に入らない。
        let f = fp(&r);
        let a = intent(0, 1, HostOperation::WriteOutput, f);
        let mut b = intent(5, 9, HostOperation::WriteOutput, f);
        b.prepared_at = 1234;
        assert_eq!(a.request_fingerprint, b.request_fingerprint);
        assert_eq!(fp(&r), f);
    }

    // RRC-AT-02
    #[test]
    fn rrc_at_02_every_field_changes_fingerprint() {
        use RecordedValue as V;
        let base = req(HostOperation::WriteOutput, vec![V::Int(1), V::Int(2)]);
        let f0 = fp(&base);
        let mut variants: Vec<RecordedHostRequest> = Vec::new();
        let mut v = base.clone();
        v.operation = HostOperation::ReadInput;
        variants.push(v);
        let mut v = base.clone();
        v.target = RecordTarget::Operation(OperationId::new("test.read"));
        variants.push(v);
        let mut v = base.clone();
        v.target = RecordTarget::HostFunction([1; 16]);
        variants.push(v);
        let mut v = base.clone();
        v.language_revision = "rev2".into();
        variants.push(v);
        let mut v = base.clone();
        v.capability_set_id[31] ^= 1;
        variants.push(v);
        let mut v = base.clone();
        v.payload = vec![V::Int(2), V::Int(1)];
        variants.push(v);
        for p in [
            vec![V::Int(1)],
            vec![V::Float(1.0)],
            vec![V::String("1".into())],
            vec![V::List(vec![V::Int(1)])],
            vec![V::List(vec![V::List(vec![V::Int(1)])])],
            vec![V::Null],
            vec![V::Bool(true)],
        ] {
            let mut v = base.clone();
            v.payload = p;
            variants.push(v);
        }
        let mut seen = vec![f0];
        for v in &variants {
            let f = fp(v);
            assert!(!seen.contains(&f), "fingerprint collision: {v:?}");
            seen.push(f);
        }
        // HostFunction の ID も効く。
        let mut a = base.clone();
        a.target = RecordTarget::HostFunction([1; 16]);
        let mut b = base.clone();
        b.target = RecordTarget::HostFunction([2; 16]);
        assert_ne!(fp(&a), fp(&b));

        // Dict の挿入順は結果に影響しない。
        let mut d1 = BTreeMap::new();
        d1.insert("b".to_string(), V::Int(1));
        d1.insert("a".to_string(), V::Int(2));
        let mut d2 = BTreeMap::new();
        d2.insert("a".to_string(), V::Int(2));
        d2.insert("b".to_string(), V::Int(1));
        let r1 = req(HostOperation::WriteOutput, vec![V::Dict(d1)]);
        let r2 = req(HostOperation::WriteOutput, vec![V::Dict(d2)]);
        assert_eq!(fp(&r1), fp(&r2));

        // NaN は payload の bit が違っても同じ。
        let nan_a = f64::from_bits(0x7ff8_0000_0000_0000);
        let nan_b = f64::from_bits(0x7ff8_0000_0000_1234);
        assert!(nan_b.is_nan());
        let rn1 = req(HostOperation::WriteOutput, vec![V::Float(nan_a)]);
        let rn2 = req(HostOperation::WriteOutput, vec![V::Float(nan_b)]);
        assert_eq!(fp(&rn1), fp(&rn2));
        // -0.0 と 0.0 は区別される。
        let z1 = req(HostOperation::WriteOutput, vec![V::Float(0.0)]);
        let z2 = req(HostOperation::WriteOutput, vec![V::Float(-0.0)]);
        assert_ne!(fp(&z1), fp(&z2));

        // Value の tag（0〜6）を値ごとの期待 byte で確かめる。
        let enc = |v: &RecordedValue| encode_to_vec(v).unwrap();
        assert_eq!(enc(&V::Null), [0x81, 0x00]);
        assert_eq!(enc(&V::Bool(true)), [0x82, 0x01, 0xf5]);
        assert_eq!(enc(&V::Int(-1)), [0x82, 0x02, 0x20]);
        assert_eq!(enc(&V::Int(300)), [0x82, 0x02, 0x19, 0x01, 0x2c]);
        let mut fl = vec![0x82, 0x03, 0x48];
        fl.extend_from_slice(&1.0f64.to_bits().to_be_bytes());
        assert_eq!(enc(&V::Float(1.0)), fl);
        let mut fnan = vec![0x82, 0x03, 0x48];
        fnan.extend_from_slice(&0x7ff8_0000_0000_0000u64.to_be_bytes());
        assert_eq!(enc(&V::Float(nan_b)), fnan);
        assert_eq!(enc(&V::String("a".into())), [0x82, 0x04, 0x61, b'a']);
        assert_eq!(enc(&V::List(vec![V::Null])), [0x82, 0x05, 0x81, 0x81, 0x00]);
        let mut d = BTreeMap::new();
        d.insert("k".to_string(), V::Null);
        assert_eq!(
            enc(&V::Dict(d)),
            [0x82, 0x06, 0x81, 0x82, 0x61, b'k', 0x81, 0x00]
        );
    }

    // RRC-AT-03
    #[test]
    fn rrc_at_03_matcher_matches_in_order_and_detects_each_mismatch() {
        let entries = vec![
            entry(0, 10, HostOperation::ReadInput),
            entry(1, 11, HostOperation::WallClock),
        ];
        let mut c = ReplayCursor::new(entries.clone());
        assert!(c.next(&entries[0].intent).is_ok());
        assert!(c.next(&entries[1].intent).is_ok());
        assert_eq!(c.finish(), Ok(()));

        let cases: [(RecordIntent, ReplayMismatchKind); 4] = [
            (
                RecordIntent {
                    operation: HostOperation::Filesystem,
                    ..entries[0].intent.clone()
                },
                ReplayMismatchKind::OperationMismatch,
            ),
            (
                RecordIntent {
                    call_id: 99,
                    ..entries[0].intent.clone()
                },
                ReplayMismatchKind::CallIdMismatch,
            ),
            (
                RecordIntent {
                    request_fingerprint: [0xEE; 32],
                    ..entries[0].intent.clone()
                },
                ReplayMismatchKind::FingerprintMismatch,
            ),
            (
                RecordIntent {
                    index: 3,
                    ..entries[0].intent.clone()
                },
                ReplayMismatchKind::IndexMismatch,
            ),
        ];
        for (bad, kind) in cases {
            let mut c = ReplayCursor::new(entries.clone());
            assert_eq!(c.next(&bad).unwrap_err(), ReplayMismatch { index: 0, kind });
        }

        // 2 つ目の消費でも、カーソル位置が index に入る。
        let mut c = ReplayCursor::new(entries.clone());
        c.next(&entries[0].intent).unwrap();
        let bad = RecordIntent {
            call_id: 99,
            ..entries[1].intent.clone()
        };
        assert_eq!(
            c.next(&bad).unwrap_err(),
            ReplayMismatch {
                index: 1,
                kind: ReplayMismatchKind::CallIdMismatch
            }
        );

        // entry 側の index だけが壊れた列（重複）。構築は成功し、使う時点で IndexMismatch。
        let mut dup = entries.clone();
        dup[1].intent.index = 0;
        let mut c = ReplayCursor::new(dup);
        c.next(&entries[0].intent).unwrap();
        assert_eq!(
            c.next(&entries[1].intent).unwrap_err(),
            ReplayMismatch {
                index: 1,
                kind: ReplayMismatchKind::IndexMismatch
            }
        );
    }

    // RRC-AT-04
    #[test]
    fn rrc_at_04_unusable_entries_and_exhaustion() {
        let check = |e: ReplayEntry, kind: Option<ReplayMismatchKind>| {
            let mut c = ReplayCursor::new(vec![e.clone()]);
            match (c.next(&e.intent), kind) {
                (Ok(_), None) => {}
                (Err(m), Some(k)) => assert_eq!(m, ReplayMismatch { index: 0, kind: k }),
                (r, k) => panic!("unexpected {r:?} / {k:?}"),
            }
        };
        for d in [RecordDisposition::Cancelled, RecordDisposition::Detached] {
            let mut e = entry(0, 1, HostOperation::ReadInput);
            e.completion.disposition = d;
            check(e, Some(ReplayMismatchKind::NotFinished));
        }
        let mut e = entry(0, 1, HostOperation::ReadInput);
        e.completion.effect_status = EffectStatus::Unknown;
        check(e, Some(ReplayMismatchKind::EffectUnknown));
        for op in [
            HostOperation::ReadInput,
            HostOperation::WallClock,
            HostOperation::Filesystem,
        ] {
            let mut e = entry(0, 1, op);
            e.completion.response = None;
            check(e, Some(ReplayMismatchKind::MissingResponse));
        }
        let mut e = entry(0, 1, HostOperation::WriteOutput);
        e.completion.response = None;
        check(e, None);

        let e = entry(0, 1, HostOperation::ReadInput);
        let mut c = ReplayCursor::new(vec![e.clone()]);
        c.next(&e.intent).unwrap();
        assert_eq!(
            c.next(&entry(1, 2, HostOperation::ReadInput).intent)
                .unwrap_err(),
            ReplayMismatch {
                index: 1,
                kind: ReplayMismatchKind::EntryExhausted
            }
        );
        let c = ReplayCursor::new(vec![e.clone(), entry(1, 2, HostOperation::ReadInput)]);
        assert_eq!(
            c.finish().unwrap_err(),
            ReplayMismatch {
                index: 0,
                kind: ReplayMismatchKind::SurplusEntries
            }
        );
        let mut c = ReplayCursor::new(vec![e.clone(), entry(1, 2, HostOperation::ReadInput)]);
        c.next(&e.intent).unwrap();
        assert_eq!(c.finish().unwrap_err().index, 1);
    }

    // RRC-AT-05
    #[test]
    fn rrc_at_05_shared_encoder_and_store_trait_object() {
        use RecordedValue as V;
        let mut d = BTreeMap::new();
        d.insert("k".to_string(), V::List(vec![V::Int(-5), V::Float(1.5)]));
        let r = req(
            HostOperation::HostFunction,
            vec![V::Dict(d), V::String("x".repeat(300)), V::Null],
        );
        assert_eq!(
            encoded_len(&r).unwrap(),
            encode_to_vec(&r).unwrap().len() as u64
        );
        for resp in [
            RecordedHostResponse::Unit,
            RecordedHostResponse::Value(V::List(vec![V::String("y".repeat(70_000))])),
            RecordedHostResponse::HostError {
                code: "host".into(),
                message: "m".repeat(40),
            },
        ] {
            assert_eq!(
                encoded_len(&resp).unwrap(),
                encode_to_vec(&resp).unwrap().len() as u64
            );
        }

        struct Dummy;
        impl RecordStore for Dummy {
            fn prepare(&self, i: &RecordIntent) -> Result<RecordToken, RecordStoreError> {
                Ok(RecordToken {
                    index: i.index,
                    nonce: 1,
                })
            }
            fn finish(
                &self,
                _: &RecordToken,
                _: &RecordCompletion,
            ) -> Result<(), RecordStoreError> {
                Err(RecordStoreError::Unavailable)
            }
        }
        fn assert_send_sync<T: Send + Sync + ?Sized>() {}
        assert_send_sync::<dyn RecordStore>();
        let store: Arc<dyn RecordStore> = Arc::new(Dummy);
        let i = intent(4, 1, HostOperation::ReadInput, [0; 32]);
        assert_eq!(store.prepare(&i).unwrap().index, 4);

        // 自前の CBOR header 書きが無い（共有 encoder の helper だけを使う）。
        let src = include_str!("record.rs");
        let prod = src.split("#[cfg(test)]").next().unwrap();
        for needle in ["<< 5", "0xf6", "to_be_bytes()[", "fn head"] {
            assert!(!prod.contains(needle), "unexpected `{needle}` in record.rs");
        }
    }
}
