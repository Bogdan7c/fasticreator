//! Клипы, которые вышли в файл без того, о чём их просили: шум остался, детали не прибавлены, плавные кадры не нарисованы.
//!
//! Ролик из-за этого не бросают: так же эти клипы видны и в окне. Но и молчать нельзя, иначе человек узнает о них от зрителей.
use crate::{
    ahead::footage::{FootageKind, left_unimproved},
    helper_channel::Unimproved,
    model::project::Project,
    shelves::Shelves,
};
use media_engine::{time::MediaRange, timeline::Timeline};

/// Каждый клип отрезка один раз, даже если его графика стоит в монтаже много раз.
pub(super) fn unimproved(
    project: &Project,
    (timeline, range): (&Timeline, MediaRange),
    shelves: &Shelves,
) -> Vec<Unimproved> {
    let left = left_unimproved((timeline, range), shelves).into_iter();
    let named = left.map(|(clip, lacks)| {
        let mut clips = project.sequences().flat_map(|(_, montage)| montage.clips());
        let own = clips.find(|own| own.id().value() == clip);
        Unimproved {
            clip,
            name: own.map_or_else(|| format!("clip {clip}"), |own| own.name().to_owned()),
            lacks: lacks.into_iter().map(FootageKind::shelf).collect(),
        }
    });
    named.collect()
}
