//! 登録 host function の triple に載る metadata の期待値（audit-host-function-metadata、AHM-AT-01..05）。
//!
//! `original_bytes` は実装の encoder を使わず、§9.2 の encoding の規則から別に数えた長さと比べる。

#![allow(dead_code)]

use tsumugi::{AuditField, AuditFieldClass, AuditScalar, AuditValue};

/// 最短幅の整数・長さ header の byte 数（RFC 8949）。
fn head(n: u64) -> u64 {
    match n {
        0..24 => 1,
        24..0x100 => 2,
        0x100..0x1_0000 => 3,
        0x1_0000..0x1_0000_0000 => 5,
        _ => 9,
    }
}

fn text(s: &str) -> u64 {
    head(s.len() as u64) + s.len() as u64
}

/// `AuditValue` の §9.2 encode 長（このスライスが載せる形だけ）。
fn value_len(value: &AuditValue) -> u64 {
    // どの variant も `[tag, field]`（array header 1 + tag 1）。
    2 + match value {
        AuditValue::Scalar(AuditScalar::Utf8(s)) => 2 + text(s),
        AuditValue::Scalar(AuditScalar::Int(n)) => 2 + head(u64::try_from(*n).unwrap()),
        AuditValue::Scalar(other) => panic!("載せない scalar: {other:?}"),
        AuditValue::Sequence(items) => {
            head(items.len() as u64) + items.iter().map(field_len).sum::<u64>()
        }
        AuditValue::Object(map) => {
            let entries = map.iter().map(|(k, f)| 1 + text(k) + field_len(f));
            head(map.len() as u64) + entries.sum::<u64>()
        }
    }
}

/// `AuditField` の §9.2 encode 長。
pub fn field_len(field: &AuditField) -> u64 {
    // `[tag, [class], ...]`: array header 1 + tag 1 + class 2。
    4 + match field {
        AuditField::Revealed {
            value,
            original_bytes,
            ..
        } => value_len(value) + head(*original_bytes),
        AuditField::Omitted { original_bytes, .. } => head(*original_bytes),
        other => panic!("載せない field: {other:?}"),
    }
}

fn revealed(value: AuditValue) -> AuditField {
    AuditField::Revealed {
        class: AuditFieldClass::Public,
        original_bytes: value_len(&value),
        value,
    }
}

/// `Omit`・上限を超えた呼び出し・`Ok` でない response の形。
pub fn omitted() -> AuditField {
    AuditField::Omitted {
        class: AuditFieldClass::Body,
        original_bytes: 0,
    }
}

/// `TypeOnly`（`length` が `None`）・`LengthOnly` の要素。
pub fn typed(type_name: &str, length: Option<i64>) -> AuditField {
    let scalar = |s| revealed(AuditValue::Scalar(s));
    let mut map = std::collections::BTreeMap::new();
    map.insert(
        "type".to_string(),
        scalar(AuditScalar::Utf8(type_name.to_string())),
    );
    if let Some(length) = length {
        map.insert("length".to_string(), scalar(AuditScalar::Int(length)));
    }
    revealed(AuditValue::Object(map))
}

/// 引数の要素の列（request の `arguments`）。
pub fn sequence(items: Vec<AuditField>) -> AuditField {
    revealed(AuditValue::Sequence(items))
}
