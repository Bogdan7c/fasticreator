//! Опись пакета.
use super::{PieceKind, Sensitivity};
use crate::{
    captures::CaptureNote, entry::Period, forms::named_kinds, settings::Levels, trigger::Fired,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub(super) const MANIFEST: &str = "manifest.json";
pub(super) const SEAL: &str = "seal.json";
/// Меняется, когда прежняя программа перестаёт понимать опись.
pub(super) const PACKAGE_FORMAT: u32 = 1;

/// Короткое сведение: `driver`, «версия», «Mesa 25.3».
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub kind: PieceKind,
    pub name: String,
    pub value: String,
}

named_kinds! {
    pub enum WhyMissing {
        /// Программа об этом куске ничего не сказала.
        NotProvided = "not_provided",
        /// Захват был выключен или этот кадр в него не попал.
        NotCaptured = "not_captured",
        /// Подсистема этого не записывала.
        NotRecorded = "not_recorded",
        /// Нет прав или носитель недоступен.
        NoAccess = "no_access",
        /// Кусок не удалось подготовить.
        Failed = "failed",
        /// На этой системе такого не бывает.
        NotSupported = "not_supported",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Missing {
    pub kind: PieceKind,
    pub why: WhyMissing,
}

/// Кусок был, но его решили не отдавать. Подписи нет намеренно: она сама бывает тайной.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hidden {
    pub kind: PieceKind,
    pub sensitivity: BTreeSet<Sensitivity>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackedFile {
    pub name: String,
    pub kind: PieceKind,
    pub title: String,
    pub format: String,
    pub sensitivity: BTreeSet<Sensitivity>,
    pub bytes: u64,
    pub crc32: u32,
    /// Как читать захваченное: размеры, вид точек, цвет и что ужато.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture: Option<CaptureNote>,
}

/// О чём пакет.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Incident {
    pub fired: Vec<Fired>,
    pub period: Option<Period>,
    /// Начало интервала настенными часами.
    pub started_unix_ms: Option<i64>,
    /// С какой подробностью писали.
    pub levels: Option<Levels>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Manifest {
    pub format: u32,
    pub created_unix_ms: i64,
    pub incident: Incident,
    pub facts: Vec<Fact>,
    pub files: Vec<PackedFile>,
    pub hidden: Vec<Hidden>,
    pub missing: Vec<Missing>,
}

/// По нему видно, что пакет дописан и опись цела.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Seal {
    pub manifest_bytes: u64,
    pub manifest_crc32: u32,
}
