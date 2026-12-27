//! Клип ведут на место, где уже что-то лежит: прижать к соседу, увести на свободную дорожку или затереть.
//!
//! Дорожки над главной и звук принимают клип поверх другого, и нижний тогда не видно и не взять
//! мышью. Здесь решают, как этого избежать. Модуль только отвечает: документ меняют команды.
use super::{
    Clip, ClipOpError, EditStep, GapPolicy, LinkPolicy, NewTrackPlace, PlannedClip, Project, Track,
    TrackKind,
};
use crate::model::{
    ids::{ClipId, TrackId},
    knowledge::Knowledge,
    time::{Time, TimeRange},
};
use std::collections::HashMap;

/// Что делать с клипом, под которым занято.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OccupiedSpot {
    /// Уходит на ближнюю свободную дорожку, а нет такой — на новую.
    #[default]
    GoesAside,
    /// Остаётся, где отпустили, и затирает то, что под ним.
    Replaces,
}

/// Новая дорожка и клипы, которые на неё встанут.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRow {
    pub kind: TrackKind,
    pub place: NewTrackPlace,
    /// Клип и его новое начало.
    pub clips: Vec<(ClipId, Time)>,
}

/// Перенос, в котором никто никого не закрывает.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settled {
    pub steps: Vec<EditStep>,
    /// Дорожки, которых не хватило: их заводит отпускание кнопки.
    pub new_rows: Vec<NewRow>,
}

/// Промежуток дорожки, который расчищают под клип.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TakenSpot {
    pub track: TrackId,
    pub range: TimeRange,
}

/// Клип жеста там, куда его ведут.
#[derive(Debug, Clone, Copy)]
struct Landing {
    clip: ClipId,
    row: usize,
    range: TimeRange,
    /// Клип не сдвинулся: раз он уже лежал с кем-то внахлёст, пусть лежит.
    stays: bool,
}

/// Где окажутся клипы документа, когда перенос закончится.
struct Afterwards<'a> {
    project: &'a Project,
    moved: HashMap<ClipId, (usize, TimeRange)>,
    /// Клипы жеста: друг другу они не помеха.
    gesture: Vec<ClipId>,
    main: Option<usize>,
}

impl Afterwards<'_> {
    fn position(&self, clip: ClipId) -> Option<(usize, TimeRange)> {
        self.moved.get(&clip).copied().or_else(|| {
            // Клипа жеста нет среди переездов: он уходит на свою новую дорожку.
            if self.gesture.contains(&clip) {
                return None;
            }
            let mut rows = self.project.tracks().iter().enumerate();
            rows.find_map(|(row, track)| Some((row, track.clip(clip)?.timeline())))
        })
    }

    /// Звук клипа, картинка которого лежит на главной дорожке.
    fn sounds_for_main(&self, clip: ClipId) -> bool {
        let partners = self.project.linked_partners(clip);
        let rows = partners.iter().filter_map(|clip| self.position(*clip));
        rows.map(|(row, _)| Some(row)).any(|row| row == self.main)
    }

    /// Чужие клипы, которые клип `clip` закрыл бы на строке `row`.
    fn covered(&self, clip: ClipId, row: usize, range: TimeRange) -> Vec<ClipId> {
        let Some(track) = self.project.tracks().get(row) else {
            return Vec::new();
        };
        let own = track.clips().iter().map(Clip::id);
        let own = own.filter(|other| !self.moved.contains_key(other));
        let arrived = self.moved.iter().filter(|(_, place)| place.0 == row);
        let others = own.chain(arrived.map(|(other, _)| *other));
        others
            .filter(|other| !self.gesture.contains(other))
            .filter(|other| {
                self.position(*other)
                    .is_some_and(|place| place.1.intersects(range))
            })
            // Звук соседних клипов монтажа заходит друг на друга нарочно: так делают J- и L-склейки.
            .filter(|other| {
                track.kind() != TrackKind::Audio
                    || !(self.sounds_for_main(clip) && self.sounds_for_main(*other))
            })
            .collect()
    }

    fn collides(&self, landing: &Landing, row: usize) -> bool {
        !self.covered(landing.clip, row, landing.range).is_empty()
    }

    /// Встанут ли клипы, если увести их всех на `delta` строк.
    fn fit(&self, landings: &[Landing], kind: TrackKind, delta: i64) -> bool {
        landings.iter().all(|landing| {
            let Some(row) = row_after(landing.row, delta) else {
                return false;
            };
            let Some(track) = self.project.tracks().get(row) else {
                return false;
            };
            let is_layer = self
                .project
                .clip(landing.clip)
                .is_some_and(Clip::is_adjustment);
            track.kind() == kind
                && !track.locked()
                && Some(row) != self.main
                && (is_layer || !track.holds_only_layers())
                && !self.collides(landing, row)
        })
    }

    /// Ближняя строка, где всем есть место.
    ///
    /// Картинка ищет только выше: ниже она спряталась бы под тем, на кого её положили. Титр меньше
    /// кадра, ему годится и нижняя дорожка, а звуку порядок безразличен.
    fn free_delta(&self, landings: &[Landing], kind: TrackKind) -> Option<i64> {
        let count = i64::try_from(self.project.tracks().len()).ok()?;
        let up = (1..=count).map(|step| -step);
        let down = 1..=count;
        let ways: Vec<i64> = match kind {
            TrackKind::Video => up.collect(),
            TrackKind::Text => up.chain(down).collect(),
            TrackKind::Audio => down.chain(up).collect(),
        };
        let mut ways = ways.into_iter();
        ways.find(|delta| self.fit(landings, kind, *delta))
    }
}

impl Project {
    /// Уводит клипы жеста с занятых мест. Клипы одного рода сдвигаются вместе: титр и его плашка не
    /// меняются местами. Главную дорожку сюда не вмешивают: у неё свои правила.
    pub fn settle_aside(&self, mut steps: Vec<EditStep>, moving: &[PlannedClip]) -> Settled {
        let after = self.afterwards(&steps, moving);
        let landings = self.landings(&after, moving);
        let mut new_rows = Vec::new();
        for kind in [TrackKind::Text, TrackKind::Video, TrackKind::Audio] {
            let is_ours = |landing: &&Landing| {
                self.tracks()[landing.row].kind() == kind && Some(landing.row) != after.main
            };
            let ours: Vec<Landing> = landings.iter().filter(is_ours).copied().collect();
            let mut taken = ours.iter().filter(|landing| !landing.stays);
            if !taken.any(|landing| after.collides(landing, landing.row)) {
                continue;
            }
            if let Some(delta) = after.free_delta(&ours, kind) {
                for landing in &ours {
                    let row = row_after(landing.row, delta).and_then(|row| self.tracks().get(row));
                    if let Some(track) = row {
                        send_to(&mut steps, landing.clip, track.id());
                    }
                }
            } else {
                let is_leaving = |clip: ClipId| ours.iter().any(|landing| landing.clip == clip);
                steps.retain(
                    |step| !matches!(*step, EditStep::Move { clip, .. } if is_leaving(clip)),
                );
                new_rows.extend(self.rows_for(&ours, kind));
            }
        }
        Settled { steps, new_rows }
    }

    /// Места, которые надо расчистить, чтобы клипы жеста встали ровно туда, куда их ведут.
    ///
    /// Затирает только то, что ведут рукой: картинка — картинки, звук — звуки. Звук, который едет за
    /// своей картинкой, чужого не трогает, а ищет свободную дорожку, как обычно.
    pub fn settle_over(
        &self,
        steps: Vec<EditStep>,
        moving: &[PlannedClip],
        primary: ClipId,
        links: LinkPolicy,
    ) -> (Vec<TakenSpot>, Settled) {
        let after = self.afterwards(&steps, moving);
        let is_sound = |row: usize| self.tracks()[row].kind() == TrackKind::Audio;
        let led = after.moved.get(&primary).map(|(row, _)| is_sound(*row));
        let landings = self.landings(&after, moving);
        let is_led = |landing: &&Landing| led == Some(is_sound(landing.row));
        let mut spots = Vec::new();
        // Затёртая картинка уводит с собой свой звук, и его место тоже свободно.
        let mut leaving: Vec<PlannedClip> = moving.to_vec();
        let snapshot = self.clip_snapshot();
        for landing in landings.iter().filter(is_led).filter(|it| !it.stays) {
            let covered = after.covered(landing.clip, landing.row, landing.range);
            if covered.is_empty() {
                continue;
            }
            spots.push(TakenSpot {
                track: self.tracks()[landing.row].id(),
                range: landing.range,
            });
            let gone = match is_sound(landing.row) {
                true => covered,
                false => self.with_partners(&covered, links),
            };
            leaving.extend(snapshot.iter().filter(|it| gone.contains(&it.clip)));
        }
        let is_following = |clip: ClipId| !landings.iter().filter(is_led).any(|it| it.clip == clip);
        let (following, led): (Vec<EditStep>, Vec<EditStep>) = steps
            .into_iter()
            .partition(|step| matches!(*step, EditStep::Move { clip, .. } if is_following(clip)));
        let mut settled = self.settle_aside(following, &leaving);
        settled.steps.extend(led);
        (spots, settled)
    }

    /// Убирает с дорожки то, что попадает в промежуток, кроме клипов `keep`.
    ///
    /// Со звуковой дорожки исчезает только звук: его картинка может стоять в самом монтаже.
    pub(crate) fn clear_spot(
        &mut self,
        spot: TakenSpot,
        keep: &[ClipId],
        links: LinkPolicy,
        knowledge: &Knowledge,
    ) -> Result<(), ClipOpError> {
        let track = self.track(spot.track).ok_or(ClipOpError::TrackNotFound)?;
        if track.locked() {
            return Err(ClipOpError::TrackLocked);
        }
        let links = match track.kind() {
            TrackKind::Audio => LinkPolicy::IgnoreLinks,
            TrackKind::Video | TrackKind::Text => links,
        };
        let transitions = self.remembered_transitions();
        for at in [spot.range.start(), spot.range.end()] {
            let crossed = self.strangers(spot.track, keep, |clip| {
                clip.start() < at && at < clip.end()
            });
            if !crossed.is_empty() {
                self.split_anywhere(&crossed, at, links)?;
            }
        }
        let covered = self.strangers(spot.track, keep, |clip| {
            clip.timeline().intersects(spot.range)
        });
        if !covered.is_empty() {
            self.delete_clips(&covered, GapPolicy::Keep, links, knowledge)?;
        }
        self.revive_transitions(&transitions);
        Ok(())
    }

    /// Дорожка для клипа, которого ещё нет в документе, или место новой, если `track` занята.
    pub fn row_for_new(&self, track: TrackId, range: TimeRange) -> Result<TrackId, NewTrackPlace> {
        let after = self.afterwards(&[], &[]);
        let tracks = self.tracks();
        let Some(row) = tracks.iter().position(|known| known.id() == track) else {
            return Err(NewTrackPlace::Bottom);
        };
        let is_free = |row: usize| tracks[row].is_free_at(range);
        if is_free(row) {
            return Ok(track);
        }
        // Номера у нового клипа ещё нет, поэтому спрашиваем строки, а не клип.
        let kind = tracks[row].kind();
        let suits = |row: &usize| {
            let track = &tracks[*row];
            track.kind() == kind
                && !track.locked()
                && Some(*row) != after.main
                && !track.holds_only_layers()
                && is_free(*row)
        };
        let up = (0..row).rev();
        let down = row + 1..tracks.len();
        let found = match kind {
            TrackKind::Video => up.into_iter().find(suits),
            TrackKind::Text => up.chain(down).find(suits),
            TrackKind::Audio => down.chain(up).find(suits),
        };
        found.map_or_else(
            || Err(self.beside_row(row, kind)),
            |row| Ok(tracks[row].id()),
        )
    }

    /// Звуки двух клипов главной дорожки: они заходят друг на друга нарочно, так делают J- и L-склейки.
    pub(super) fn sounds_may_meet(&self, first: ClipId, second: ClipId) -> bool {
        let after = self.afterwards(&[], &[]);
        [first, second].into_iter().all(|clip| {
            let track = self.track_of_clip(clip);
            track.is_some_and(|track| track.kind() == TrackKind::Audio)
                && after.sounds_for_main(clip)
        })
    }

    /// Начало клипа, который лишь задел соседа: он встаёт к нему вплотную. `None` — задел не слегка,
    /// никого не задел или вплотную места нет.
    ///
    /// Чтобы короткий клип не перескочил через соседа, прижимают не дальше половины каждого из них.
    pub fn pressed_start(
        &self,
        track: TrackId,
        range: TimeRange,
        moving: &[ClipId],
        reach: Time,
    ) -> Option<Time> {
        let track = self.track(track)?;
        let others = || {
            let clips = track.clips().iter();
            clips.filter(|clip| !moving.contains(&clip.id()))
        };
        let half = |length: Time| length.ticks() / 2;
        let mut shift = None;
        for clip in others().filter(|clip| clip.timeline().intersects(range)) {
            let reach = reach.ticks().min(half(range.duration()));
            let reach = reach.min(half(clip.duration()));
            let right = clip.end().ticks() - range.start().ticks();
            let left = clip.start().ticks() - range.end().ticks();
            let way = if right <= -left { right } else { left };
            // Задел сразу двоих: между ними тесно.
            if way.abs() > reach || shift.is_some() {
                return None;
            }
            shift = Some(way);
        }
        let start = Time::from_ticks(range.start().ticks().checked_add(shift?)?);
        let end = Time::from_ticks(start.ticks().checked_add(range.duration().ticks())?);
        let range = TimeRange::new(start, end).ok()?;
        let is_free = !start.is_negative() && others().all(|it| !it.timeline().intersects(range));
        is_free.then_some(start)
    }

    /// Ставит клипы на новую дорожку.
    pub(crate) fn move_clips_to_new_track(&mut self, row: NewRow) -> Result<TrackId, ClipOpError> {
        let mut attempt = self.clone();
        let track = attempt.add_track_at(row.kind, row.place)?;
        for (clip, start) in row.clips {
            attempt.move_clip(clip, track, start)?;
        }
        *self = attempt;
        Ok(track)
    }

    fn afterwards(&self, steps: &[EditStep], moving: &[PlannedClip]) -> Afterwards<'_> {
        let mut moved = HashMap::new();
        for step in steps {
            let EditStep::Move {
                clip,
                to_track,
                start,
            } = *step
            else {
                continue;
            };
            let mut rows = self.tracks().iter();
            let row = rows.position(|track| track.id() == to_track);
            if let Some((row, length)) = row.zip(self.clip(clip).map(Clip::duration)) {
                let end = Time::from_ticks(start.ticks().saturating_add(length.ticks()));
                moved.insert(clip, (row, TimeRange::assume(start, end)));
            }
        }
        let main = self.main_track();
        let mut rows = self.tracks().iter();
        Afterwards {
            project: self,
            moved,
            gesture: moving.iter().map(|planned| planned.clip).collect(),
            main: rows.position(|track| Some(track.id()) == main),
        }
    }

    fn landings(&self, after: &Afterwards<'_>, moving: &[PlannedClip]) -> Vec<Landing> {
        let landed = moving.iter().filter_map(|planned| {
            let (row, range) = *after.moved.get(&planned.clip)?;
            Some(Landing {
                clip: planned.clip,
                row,
                range,
                stays: row == planned.track_index && range.start() == planned.start,
            })
        });
        landed.collect()
    }

    /// Новые дорожки взамен занятых: сколько строк занимали клипы, столько и заводим, в том же порядке.
    fn rows_for(&self, landings: &[Landing], kind: TrackKind) -> Vec<NewRow> {
        let mut rows: Vec<usize> = landings.iter().map(|landing| landing.row).collect();
        rows.sort_unstable();
        rows.dedup();
        let edge = match kind {
            TrackKind::Audio => rows.last(),
            TrackKind::Video | TrackKind::Text => rows.first(),
        };
        let Some(place) = edge.map(|row| self.beside_row(*row, kind)) else {
            return Vec::new();
        };
        let clips_of = |row: usize| {
            let own = landings.iter().filter(move |landing| landing.row == row);
            own.map(|landing| (landing.clip, landing.range.start()))
        };
        rows.into_iter()
            .map(|row| NewRow {
                kind,
                place,
                clips: clips_of(row).collect(),
            })
            .collect()
    }

    /// Место новой дорожки рядом с занятой: картинке и титру над ней, звуку под ней.
    fn beside_row(&self, row: usize, kind: TrackKind) -> NewTrackPlace {
        let neighbour = match kind {
            TrackKind::Audio => row + 1,
            TrackKind::Video | TrackKind::Text => row,
        };
        let neighbour = self.tracks().get(neighbour).map(Track::id);
        neighbour.map_or(NewTrackPlace::Bottom, NewTrackPlace::Above)
    }

    fn strangers(
        &self,
        track: TrackId,
        keep: &[ClipId],
        suits: impl Fn(&Clip) -> bool,
    ) -> Vec<ClipId> {
        let clips = self.track(track).into_iter().flat_map(Track::clips);
        clips
            .filter(|clip| !keep.contains(&clip.id()) && suits(clip))
            .map(Clip::id)
            .collect()
    }
}

fn send_to(steps: &mut [EditStep], wanted: ClipId, track: TrackId) {
    for step in steps {
        if let EditStep::Move { clip, to_track, .. } = step
            && *clip == wanted
        {
            *to_track = track;
        }
    }
}

fn row_after(row: usize, delta: i64) -> Option<usize> {
    usize::try_from(i64::try_from(row).ok()?.checked_add(delta)?).ok()
}

#[cfg(test)]
#[path = "occupied_tests.rs"]
mod tests;
