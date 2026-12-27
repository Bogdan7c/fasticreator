//! Точная подрезка: правки, которые не меняют общую длину монтажа.
//!
//! Сначала документ решает, какие клипы участвуют ([`Project::plan_fine_trim`]), потом правку
//! можно двигать сколько угодно раз. Состав не пересчитывается на ходу: иначе склейка звука,
//! мимо которой проехала склейка картинки, прилипала бы к ней.

use super::{
    Clip, ClipEdge, ClipMotion, ClipOpError, EditOutcome, LinkPolicy, Project, Track, TrackKind,
};
use crate::model::ids::ClipId;
use crate::model::time::Time;
use std::collections::HashMap;

/// Что двигает пользователь.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FineTrimKind {
    /// Склейку между двумя соседями: один короче, другой длиннее.
    Roll { left: ClipId, right: ClipId },
    /// Материал внутри клипа: сам клип стоит на месте.
    Slip { clip: ClipId },
    /// Клип между соседями: они уступают ему место.
    Slide { clip: ClipId },
}

/// Как участвует в правке один клип.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Edge(ClipEdge),
    /// Клип целиком.
    Whole,
    /// Материал внутри клипа.
    Content,
}

/// Правка с уже выбранными участниками.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FineTrim {
    kind: FineTrimKind,
    parts: Vec<(ClipId, Part)>,
}

impl FineTrim {
    pub const fn kind(&self) -> FineTrimKind {
        self.kind
    }

    /// Правка с участниками, которых выбрали раньше: по этому же монтажу или по его прежней версии.
    pub const fn restored(kind: FineTrimKind, parts: Vec<(ClipId, Part)>) -> Self {
        Self { kind, parts }
    }

    pub fn parts(&self) -> &[(ClipId, Part)] {
        &self.parts
    }

    pub fn clips(&self) -> impl Iterator<Item = ClipId> {
        self.parts.iter().map(|(clip, _)| *clip)
    }

    fn add(&mut self, clips: impl IntoIterator<Item = ClipId>, part: Part) {
        for clip in clips {
            if self.clips().all(|known| known != clip) {
                self.parts.push((clip, part));
            }
        }
    }
}

/// На сколько ещё можно сдвинуть правку: `back` не больше нуля, `forward` не меньше.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrimRoom {
    pub back: Time,
    pub forward: Time,
}

/// «Без ограничений» с запасом, чтобы сложение со временем клипа не переполнилось.
const BOUNDLESS: i64 = i64::MAX / 4;

impl TrimRoom {
    const ANY: Self = Self::of(-BOUNDLESS, BOUNDLESS);

    const fn of(back: i64, forward: i64) -> Self {
        Self {
            back: Time::from_ticks(back),
            forward: Time::from_ticks(forward),
        }
    }

    pub fn clamp(self, shift: Time) -> Time {
        shift.clamp(self.back, self.forward)
    }

    fn and(self, other: Self) -> Self {
        Self {
            back: self.back.max(other.back).min(Time::ZERO),
            forward: self.forward.min(other.forward).max(Time::ZERO),
        }
    }
}

impl Project {
    /// Выбирает участников правки. Связанный клип участвует, если его край стоит там же.
    pub fn plan_fine_trim(
        &self,
        kind: FineTrimKind,
        links: LinkPolicy,
    ) -> Result<FineTrim, ClipOpError> {
        let mut trim = FineTrim {
            kind,
            parts: Vec::new(),
        };
        match kind {
            FineTrimKind::Roll { left, right } => {
                if self.neighbour(left, ClipEdge::End) != Some(right) {
                    return Err(ClipOpError::ClipsNotAdjacent);
                }
                trim.add(self.aligned(left, ClipEdge::End, links), END);
                trim.add(self.aligned(right, ClipEdge::Start, links), START);
            }
            FineTrimKind::Slip { clip } => {
                let clips = self.with_partners(&[clip], links);
                let moving = clips
                    .into_iter()
                    .filter(|clip| self.has_moving_source(*clip));
                trim.add(moving, Part::Content);
                if trim.parts.is_empty() {
                    return Err(ClipOpError::NothingToSlip);
                }
            }
            FineTrimKind::Slide { clip } => {
                let moving = self.with_partners(&[clip], links);
                // Соседей ищем у картинки на главной дорожке, даже если взялись за её звук:
                // только там клипу некуда ехать, пока сосед не уступит.
                let on_main = |id: &ClipId| {
                    self.track_of_clip(*id)
                        .is_some_and(|track| self.is_main_track(track.id()))
                };
                let clip = moving.iter().copied().find(on_main).unwrap_or(clip);
                trim.add(moving, Part::Whole);
                if let Some(before) = self.neighbour(clip, ClipEdge::Start) {
                    trim.add(self.aligned(before, ClipEdge::End, links), END);
                }
                if let Some(after) = self.neighbour(clip, ClipEdge::End) {
                    trim.add(self.aligned(after, ClipEdge::Start, links), START);
                }
            }
        }
        for clip in trim.clips() {
            self.editable_track_of(clip)?;
        }
        Ok(trim)
    }

    /// Клип той же дорожки, который стоит встык к этому краю.
    pub fn neighbour(&self, clip: ClipId, edge: ClipEdge) -> Option<ClipId> {
        let track = self.track_of_clip(clip)?;
        let clip = track.clip(clip)?;
        let touching = |other: &&Clip| match edge {
            ClipEdge::Start => other.end() == clip.start(),
            ClipEdge::End => other.start() == clip.end(),
        };
        track.clips().iter().find(touching).map(Clip::id)
    }

    /// Сколько ещё места у правки: материал, соседи, начало монтажа и переходы.
    pub fn fine_trim_room(&self, trim: &FineTrim) -> Result<TrimRoom, ClipOpError> {
        let mut room = TrimRoom::ANY;
        for (id, part) in &trim.parts {
            let clip = self.clip(*id).ok_or(ClipOpError::ClipNotFound)?;
            room = room
                .and(self.own_room(clip, *part))
                .and(self.room_beside(clip, *part, trim));
        }
        Ok(room)
    }

    /// Почему правку не сдвинуть на `by`. Документ остаётся прежним.
    pub fn check_fine_trim(&self, trim: &FineTrim, by: Time) -> Result<(), ClipOpError> {
        self.clone().fine_trim(trim, by).map(drop)
    }

    /// Двигает правку на `by`: вправо — положительное время.
    pub(crate) fn fine_trim(
        &mut self,
        trim: &FineTrim,
        by: Time,
    ) -> Result<EditOutcome, ClipOpError> {
        if self.fine_trim_room(trim)?.clamp(by) != by {
            return Err(ClipOpError::NoRoomToTrim);
        }
        if by == Time::ZERO {
            return Ok(EditOutcome::Unchanged);
        }
        let transitions = self.remembered_transitions();
        let mut moved = HashMap::new();
        for (id, part) in &trim.parts {
            match part {
                Part::Edge(edge) => {
                    let clip = self.clip(*id).ok_or(ClipOpError::ClipNotFound)?;
                    self.trim_clip(*id, *edge, plus(edge_time(clip, *edge), by))?;
                }
                Part::Whole => {
                    moved.insert(*id, by.ticks());
                }
                Part::Content => self.slip(*id, by)?,
            }
        }
        self.shift_clips(&moved)?;
        self.revive_transitions(&transitions);
        Ok(EditOutcome::Changed)
    }

    fn slip(&mut self, id: ClipId, by: Time) -> Result<(), ClipOpError> {
        let length = self.material_length(self.clip(id).ok_or(ClipOpError::ClipNotFound)?);
        let clip = self.editable_clip_mut(id)?;
        // Материал едет вправо — клип показывает то, что было видно на `by` раньше.
        let earlier = |time: Time| Time::from_ticks(time.ticks().saturating_sub(by.ticks()));
        let wanted = clip
            .source_start_of(earlier(clip.start()), earlier(clip.end()))
            .ticks();
        // Округление при смене скорости может увести на тик за край материала.
        let backward = Time::from_ticks(-clip.duration().ticks());
        let last = length.map_or(i64::MAX, |length| {
            clip.source_after(length, backward).ticks().max(0)
        });
        clip.set_geometry(clip.timeline(), Time::from_ticks(wanted.clamp(0, last)));
        Ok(())
    }

    /// Клип и те его пары, у которых этот край стоит в той же точке.
    fn aligned(&self, clip: ClipId, edge: ClipEdge, links: LinkPolicy) -> Vec<ClipId> {
        let at = |id: ClipId| self.clip(id).map(|clip| edge_time(clip, edge));
        let mut clips = self.with_partners(&[clip], links);
        clips.retain(|id| at(*id) == at(clip));
        clips
    }

    fn has_moving_source(&self, clip: ClipId) -> bool {
        self.clip(clip)
            .is_some_and(|clip| clip.has_material() && clip.motion() != ClipMotion::Hold)
    }

    /// Ограничения самого клипа: материал, наименьшая длина, начало монтажа.
    fn own_room(&self, clip: &Clip, part: Part) -> TrimRoom {
        let (before, after) = self.spare_material(clip);
        let spare_length = clip.duration().ticks() - self.shortest(clip).ticks();
        let start = clip.start().ticks();
        match part {
            Part::Edge(ClipEdge::Start) => TrimRoom::of(-before.min(start), spare_length),
            Part::Edge(ClipEdge::End) => TrimRoom::of(-spare_length, after),
            Part::Whole => TrimRoom::of(-start, BOUNDLESS),
            // Материал едет вправо — в начале клипа открывается то, что было раньше.
            Part::Content => TrimRoom::of(-after, before),
        }
    }

    /// Неиспользованный материал до и после клипа, во времени монтажа.
    fn spare_material(&self, clip: &Clip) -> (i64, i64) {
        if !clip.has_material() || clip.motion() == ClipMotion::Hold {
            return (BOUNDLESS, BOUNDLESS);
        }
        let used = clip.source_range();
        let head = Self::on_timeline(clip, Time::ZERO, used.start());
        let tail = self.material_length(clip).map_or(BOUNDLESS, |length| {
            Self::on_timeline(clip, used.end(), length)
        });
        match clip.motion() {
            ClipMotion::Reverse => (tail, head),
            ClipMotion::Forward | ClipMotion::Hold => (head, tail),
        }
    }

    /// Сколько времени монтажа займёт материал между двумя моментами. Чуть меньше точного:
    /// обратный пересчёт округляется и не должен потребовать лишний тик.
    fn on_timeline(clip: &Clip, from: Time, to: Time) -> i64 {
        let speed = clip.speed();
        let rounding = if speed.is_normal() {
            0
        } else {
            (1.0 / speed.extremes().0).ceil() as i64 + 1
        };
        (speed.length_between(from, to).ticks() - rounding).max(0)
    }

    /// Клип не становится короче кадра и короче своих переходов.
    fn shortest(&self, clip: &Clip) -> Time {
        let frame = self.settings().frame_rate().frame_duration();
        self.length_for_transitions(clip.id())
            .map_or(frame, |length| length.max(frame))
            .min(clip.duration())
    }

    /// Нельзя наехать на соседа, который в правке не участвует: под чужим клипом его не видно.
    fn room_beside(&self, clip: &Clip, part: Part, trim: &FineTrim) -> TrimRoom {
        let is_sound_edge =
            |track: &Track| matches!(part, Part::Edge(_)) && track.kind() == TrackKind::Audio;
        let track = match self.track_of_clip(clip.id()) {
            // Край звука под соседний звук заводят нарочно.
            Some(track) if part != Part::Content && !is_sound_edge(track) => track,
            _ => return TrimRoom::ANY,
        };
        let mut room = TrimRoom::ANY;
        for other in track.clips() {
            if trim.clips().any(|id| id == other.id())
                || self.sounds_may_meet(clip.id(), other.id())
            {
                continue;
            }
            if other.start() >= clip.end() && part != START {
                let gap = other.start().ticks() - clip.end().ticks();
                room = room.and(TrimRoom::of(-BOUNDLESS, gap));
            }
            if other.end() <= clip.start() && part != END {
                let gap = clip.start().ticks() - other.end().ticks();
                room = room.and(TrimRoom::of(-gap, BOUNDLESS));
            }
        }
        room
    }
}

const START: Part = Part::Edge(ClipEdge::Start);
const END: Part = Part::Edge(ClipEdge::End);

fn edge_time(clip: &Clip, edge: ClipEdge) -> Time {
    match edge {
        ClipEdge::Start => clip.start(),
        ClipEdge::End => clip.end(),
    }
}

fn plus(left: Time, right: Time) -> Time {
    Time::from_ticks(left.ticks().saturating_add(right.ticks()))
}

#[cfg(test)]
#[path = "fine_trim_tests.rs"]
mod tests;
