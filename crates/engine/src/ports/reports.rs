//! Отчёт о происшествии глазами клиента ядра: состав чтением `diagnostics.contents` и запись действием
//! `diagnostics.save_report`.
//!
//! Программа отдаёт в отчёт только обезличенное: записи, сведения о сборке и машине, открытые настройки, строение проекта без
//! слов. Имён, текстов, картинок и звука она в него не положит, что бы ни стояло в настройках: галочку с них снимает человек в
//! окне. Снятое изнутри читают отдельно и по своему праву — [`captures`](super::captures).
//!
//! Службой с работой в ядре отчёт не стал нарочно, хотя остановить его нельзя и доли он не говорит. Служба стоит в общем ряду и ждёт руки, а отчёт нужен как раз тогда, когда соседи
//! зависли. Здесь его пишет поток самого просящего, и ничего у ядра он не ждёт. Недописанного не остаётся: папка появляется под своим именем целиком или не появляется вовсе.
use super::{
    diagnostics::{told, valued},
    input,
};
use crate::black_box::{FragmentId, ReportDraft, ReportRefusal, Witness, words};
use kernel::{Acted, Asked, Reading, reasons};
use operations::Access;
use protocol::{
    ActsOn, Capability, CapabilityKind, HistoryEffect, Refusal, RefusalCode, Right, Value,
};
use recorder::Cancel;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

pub(super) const SAVE: &str = "diagnostics.save_report";
pub(super) const CONTENTS: &str = "diagnostics.contents";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ContentsInput {
    /// Номер происшествия из `diagnostics.incidents`.
    incident: u64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveInput {
    incident: u64,
    /// Новая папка отчёта. На место прежней он не ляжет.
    path: String,
}

pub(super) fn contents_input() -> Value {
    input::schema_of::<ContentsInput>()
}

pub(super) fn action() -> Capability {
    Capability {
        id: SAVE.to_owned(),
        kind: CapabilityKind::Action,
        summary: "Пишет отчёт о происшествии в новую папку: записи, причины, версии, открытые настройки, строение проекта без имён \
                  и текстов. Личное в него добавляет только человек в окне. Проверить отчёт можно командой --check-report."
            .to_owned(),
        input: input::schema_of::<SaveInput>(),
        output: json!({
            "type": "object",
            "properties": {
                "path": { "type": "string" },
                "bytes": { "type": "integer" },
                "files": { "type": "integer" },
            },
            "required": ["path", "bytes", "files"],
        }),
        rights: vec![Right::ReadDeep, Right::WriteFiles],
        rights_by_input: Vec::new(),
        acts_on: ActsOn::Whole,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: [
            reasons::RECORDING_OFF,
            reasons::INCIDENT_GONE,
            reasons::INCIDENT_STILL_RECORDING,
            reasons::INCIDENT_ON_DISK,
            reasons::FILE_EXISTS,
            reasons::REPORT_FAILED,
        ]
        .map(str::to_owned)
        .to_vec(),
    }
}

pub(super) fn access(input: &Value) -> Result<Vec<Access>, Refusal> {
    Ok(vec![Access {
        right: Right::WriteFiles,
        path: Some(input::read::<SaveInput>(input)?.path),
    }])
}

fn prepared(witness: &Witness, incident: u64) -> Result<ReportDraft, Refusal> {
    let mut draft = witness.prepare_report(FragmentId(incident)).map_err(told)?;
    draft.leave_out_the_personal();
    Ok(draft)
}

pub(super) fn save(witness: &Witness, asked: &Asked, input: &Value) -> Result<Acted, Refusal> {
    let input: SaveInput = input::read(input)?;
    let target = asked.real(&input.path).map(kernel::RealPath::as_path);
    let target = target.ok_or_else(|| Refusal::new(RefusalCode::Forbidden).in_field("path"))?;
    let draft = prepared(witness, input.incident)?;
    let saved = draft.save(target, &Cancel::new());
    let saved = saved.map_err(|refusal| match refusal {
        ReportRefusal::TargetIsTaken => Refusal::new(RefusalCode::NotAllowedHere)
            .because(reasons::FILE_EXISTS)
            .in_field("path"),
        ReportRefusal::Unavailable(_) => {
            Refusal::new(RefusalCode::NotFound).because(reasons::INCIDENT_GONE)
        }
        why @ (ReportRefusal::TooLarge { .. } | ReportRefusal::Failed(_)) => {
            // Что ответила система, видит владелец: в её словах бывают пути.
            eprintln!("black box: отчёт для программы не записан: {why:?}");
            Refusal::new(RefusalCode::Unavailable).because(reasons::REPORT_FAILED)
        }
    })?;
    Ok(Acted::Done(json!({
        "path": input.path,
        "bytes": saved.bytes,
        "files": saved.files.len(),
    })))
}

/// Что вошло бы в отчёт, что осталось бы за человеком, чего нет и чего по нему не сказать.
pub(super) fn contents(witness: &Witness, input: &Value) -> Result<Reading, Refusal> {
    let input: ContentsInput = input::read(input)?;
    let draft = prepared(witness, input.incident)?;
    let limits = draft.limits();
    let limits = limits.iter().map(|limit| {
        let mut told = valued(limit)?;
        told["words"] = words::limit(limit).into();
        Ok(told)
    });
    Ok(Reading {
        items: json!({
            "pieces": draft.items().map(valued).collect::<Result<Vec<_>, _>>()?,
            "total": valued(&draft.total())?,
            "missing": valued(&draft.missing())?,
            "limits": limits.collect::<Result<Vec<Value>, Refusal>>()?,
        }),
        next: None,
    })
}
