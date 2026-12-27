//! Видимые границы: то, что окно меряет движком, а клиенту со стороны мерить нечем.
use crate::wire::{
    Wire,
    amounts::{Area, FrameArea},
};
use document::model::{
    ids::ClipId,
    knowledge::Knowledge,
    project::{Clip, LaidArea, Project},
    ruler::{area_on_frame, visible_area},
    time::Time,
};
use protocol::ObjectId;
use schemars::JsonSchema;
use serde::Serialize;

/// Что у одного клипа видно.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct ClipBounds {
    pub clip: ObjectId,
    /// Прямоугольник вокруг видимого в точках самого клипа, вместе с копиями. Не назван — в этот момент его
    /// не видно: это звук, пустой титр или клип ещё не начался.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inside: Option<Area>,
}

/// Видимое у клипов в один момент монтажа.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct BoundsView {
    /// Прямоугольник вокруг всех вместе, в кадре проекта. Не назван — в этот момент не видно ни одного.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_frame: Option<FrameArea>,
    pub clips: Vec<ClipBounds>,
}

/// Видимое у клипа. У звука его собственный кадр — кадр файла, но на экране его нет.
fn seen(project: &Project, clip: &Clip, at: Time, knowledge: &Knowledge) -> Option<LaidArea> {
    area_on_frame(project, &[clip.id()], at, knowledge)?;
    visible_area(project, clip, at, knowledge)
}

impl BoundsView {
    pub(crate) fn of(project: &Project, clips: &[ClipId], at: Time, knowledge: &Knowledge) -> Self {
        let own = clips.iter().filter_map(|id| {
            let clip = project.clip(*id)?;
            Some(ClipBounds {
                clip: ObjectId::Clip(id.value()),
                inside: Wire::write(&seen(project, clip, at, knowledge)),
            })
        });
        Self {
            on_frame: Wire::write(&area_on_frame(project, clips, at, knowledge)),
            clips: own.collect(),
        }
    }
}
