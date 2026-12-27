//! Где встать составному клипу, чтобы картинка осталась прежней.
//!
//! Выбранные клипы лежали на разных слоях, а после сворачивания лежат на одном. Если между ними
//! были чужие, порядок может измениться: ищем слой, на котором этого не случится.

use super::{Clip, Project};
use crate::model::blend::BlendMode;
use crate::model::ids::{ClipId, TrackId};
use crate::model::project::TrackKind;

/// Осталась ли картинка прежней.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldedPicture {
    Same,
    /// Чужие клипы лежали между выбранными или были видны сквозь них: сохранить нельзя.
    Changed,
}

/// Слой, рядом с которым встанет картинка составного клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PictureSeat {
    /// `None` — среди выбранных нет ничего, что лежит на дорожке нужного вида.
    pub(super) beside: Option<TrackId>,
    pub(super) picture: FoldedPicture,
}

/// Видимый клип и номер его дорожки; первая дорожка — верхняя.
type Layer<'a> = (usize, &'a Clip);

impl Project {
    /// `kind` — дорожки, на которых живёт такой составной клип.
    pub(super) fn picture_seat_for(&self, chosen: &[ClipId], kind: TrackKind) -> PictureSeat {
        let is_chosen = |clip: &Clip| chosen.contains(&clip.id);
        let rows = || self.tracks().iter().enumerate();
        // Скрытое тоже переезжает внутрь, поэтому место считается по всем выбранным, а порядок —
        // только по тому, что видно.
        let seats: Vec<usize> = rows()
            .filter(|(_, track)| track.kind == kind)
            .map(|(row, _)| row)
            .collect();
        let taken: Vec<usize> = rows()
            .filter(|(_, track)| track.kind != TrackKind::Audio)
            .filter(|(_, track)| track.clips.iter().any(is_chosen))
            .map(|(row, _)| row)
            .collect();
        let (inside, outside): (Vec<Layer>, Vec<Layer>) = rows()
            .filter(|(_, track)| track.kind != TrackKind::Audio && track.visible)
            .flat_map(|(row, track)| track.clips.iter().map(move |clip| (row, clip)))
            .filter(|(_, clip)| clip.enabled)
            .partition(|(_, clip)| is_chosen(clip));

        let lowest = seats.iter().rev().copied().find(|row| taken.contains(row));
        let top = taken.first().copied().unwrap_or_default();
        // Снизу вверх: чем ниже встанет составной клип, тем привычнее он лежит.
        let mut candidates = seats
            .iter()
            .rev()
            .copied()
            .filter(|row| lowest.is_some_and(|lowest| (top..=lowest).contains(row)));
        let kept = candidates.find(|seat| keeps_order(*seat, &inside, &outside));
        // Одни титры встают поверх всего, где и были.
        let order_kept = kept.is_some() || lowest.is_none();
        let picture = match order_kept && !changes_what_is_beneath(&inside, &outside) {
            true => FoldedPicture::Same,
            false => FoldedPicture::Changed,
        };
        PictureSeat {
            beside: kept.or(lowest).map(|row| self.tracks()[row].id),
            picture,
        }
    }
}

/// Чужие клипы останутся с той же стороны от выбранных, если составной встанет на `seat`.
/// Занятая чужим дорожка годится: тогда он встаёт прямо над ней.
fn keeps_order(seat: usize, inside: &[Layer], outside: &[Layer]) -> bool {
    overlaps(inside, outside).all(|((row, _), (other, _))| (other < row) == (other < seat))
}

/// Слой эффектов и режим наложения действовали на то, что ниже; внутри они туда не достают.
fn changes_what_is_beneath(inside: &[Layer], outside: &[Layer]) -> bool {
    overlaps(inside, outside).any(|((row, clip), (other, _))| {
        other > row && (clip.is_adjustment() || clip.style.blend != BlendMode::Normal)
    })
}

/// Пары «выбранный и чужой», которые видны одновременно и лежат на разных дорожках.
fn overlaps<'a>(
    inside: &'a [Layer<'a>],
    outside: &'a [Layer<'a>],
) -> impl Iterator<Item = (Layer<'a>, Layer<'a>)> {
    inside.iter().flat_map(move |chosen| {
        let meets = move |other: &&Layer<'a>| {
            other.0 != chosen.0 && other.1.timeline().intersects(chosen.1.timeline())
        };
        let others = outside.iter().filter(meets);
        others.map(move |other| (*chosen, *other))
    })
}
