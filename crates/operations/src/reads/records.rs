//! Записи, которые проект принимает обратно: кусок монтажа и шаблон графики. Делает их сама программа, клиент носит.
use crate::{
    fault::Fault,
    refusals::fault_of_clip,
    wire::{
        Wire,
        fragment::{Fragment, Json},
        graphics::{Parcel, TemplateMark},
    },
};
use document::{
    model::{
        ids::{ClipId, CompoundId},
        knowledge::Knowledge,
        project::{Clip, Project},
    },
    project_file::{ProjectRecord, encode},
};
use schemars::JsonSchema;
use serde::Serialize;

/// Кусок монтажа, каким его ждёт поле `fragment` команды `clip.paste` и соседних.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct FragmentRecord {
    pub recorded: Json,
}

impl FragmentRecord {
    pub(crate) fn of(project: &Project, clips: &[ClipId]) -> Result<Self, Fault> {
        let copied = project.copy_clip_fragment(clips).map_err(fault_of_clip)?;
        let recorded = match Fragment::write(&copied) {
            Fragment::Recorded(recorded) => recorded,
            // Записывают куски только целиком.
            Fragment::CopyOf(_) => Json(serde_json::Value::Null),
        };
        Ok(Self { recorded })
    }
}

/// Графика клипа шаблоном, каким его ждёт `template.accept`.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct TemplateRecord {
    pub parcel: Parcel,
    /// Отметка шаблона, из которого графика пришла или в который её сохранили. Не названа — такого шаблона нет, и
    /// отметку даёт тот, кто его заводит.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<TemplateMark>,
}

impl TemplateRecord {
    pub(crate) fn of(
        project: &Project,
        clip: ClipId,
        knowledge: &Knowledge,
    ) -> Result<Self, Fault> {
        let parcel = project.parcel_of(clip, knowledge).map_err(fault_of_clip)?;
        let graphic: Option<CompoundId> = project.clip(clip).and_then(Clip::compound);
        let graphic = graphic.and_then(|graphic| project.compound(graphic));
        Ok(Self {
            parcel: Parcel {
                file: Json::of(encode(ProjectRecord::excerpt(&parcel))),
                is_numbered: false,
            },
            mark: Wire::write(&graphic.and_then(|graphic| graphic.template())),
        })
    }
}
