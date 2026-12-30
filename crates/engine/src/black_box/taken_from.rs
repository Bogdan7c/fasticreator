//! Откуда снят кусок, словами проекта: какой клип, где он стоит и какой это кадр. В самом отчёте клип назван номером, а имя человек
//! видит только у себя, пока выбирает, что отдать.
use super::papers::Case;
use document::model::{
    project::{Clip, Project},
    settings::FrameRate,
    time::Time,
};
use recorder::{CaptureNote, CapturePoint, DrawnFor};

/// Клип, каким он был в миг беды.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedClip {
    pub name: String,
    /// Имя составного клипа, в котором он лежит.
    pub inside: Option<String>,
    /// Где на таймлайне он начинается, а лежащий в составном — где начинается составной.
    pub starts: Time,
}

/// Место, из которого сняли.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakenFrom {
    pub point: CapturePoint,
    /// `None` — снят не клип или такого клипа в проекте не нашлось.
    pub clip: Option<NamedClip>,
    /// Который кадр монтажа. У звука его нет.
    pub frame_at: Option<Time>,
    pub frame_rate: FrameRate,
    /// Кадр видел не человек, а программа.
    pub drawn_for: Option<DrawnFor>,
}

/// `None` — у программы не было проекта.
pub(super) fn taken_from(note: &CaptureNote, case: &Case) -> Option<TakenFrom> {
    let whole = &case.past.as_ref()?.whole;
    let branches = whole.variants.list.iter().map(|own| &own.document);
    // Снимали ту ветку, что была на экране, а какая она, снимок не знает: клип ищут в главной, потом в остальных.
    let mut documents = std::iter::once(&whole.document).chain(branches);
    let clip = documents.find_map(|document| named(document, &note.clip));
    Some(TakenFrom {
        point: note.point,
        clip,
        frame_at: note
            .at_seconds
            .and_then(|seconds| Time::try_from_secs_f64(seconds).ok()),
        frame_rate: whole.document.settings().frame_rate(),
        drawn_for: note.drawn_for,
    })
}

/// `path` — номера составных клипов снаружи и самого клипа.
fn named(document: &Project, path: &[u64]) -> Option<NamedClip> {
    let found = |id: u64| -> Option<&Clip> {
        let mut clips = document
            .sequences()
            .flat_map(|(_, montage)| montage.clips());
        clips.find(|clip| clip.id().value() == id)
    };
    let clip = found(*path.last()?)?;
    let outer = found(*path.first()?)?;
    Some(NamedClip {
        name: clip.name().to_owned(),
        inside: (path.len() > 1).then(|| outer.name().to_owned()),
        starts: outer.start(),
    })
}
