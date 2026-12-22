//! Перенос клипов, когда включён магнит главной дорожки.
//!
//! На главной дорожке клип встаёт между другими: соседи расступаются, дыра за ним смыкается.
//! Уносят клип на другую дорожку — монтаж смыкается, приносят обратно — раздвигается.
//! Места считаются от снимка на начало жеста, поэтому мышь можно вести туда и обратно
//! сколько угодно: положение зависит только от того, где указатель сейчас.

use super::ripple::RipplePlan;
use super::{
    ClipOpError, EditPlan, EditStep, LinkPolicy, Placement, PlannedClip, Project, TrackKind,
};
use crate::model::ids::{ClipId, TrackId};
use crate::model::time::Time;
use std::collections::{HashMap, HashSet};

/// Что переносят и куда.
#[derive(Debug, Clone, Copy)]
pub struct MagneticMove<'a> {
    /// Клипы жеста вместе со связанными, места — на момент нажатия.
    pub moving: &'a [PlannedClip],
    /// Клип под указателем.
    pub primary: ClipId,
    /// Все клипы документа на момент нажатия.
    pub snapshot: &'a [PlannedClip],
    pub time_shift: Time,
    /// На сколько строк увели клип под указателем.
    pub track_delta: i64,
    pub links: LinkPolicy,
}

/// Уход клипа на новую дорожку.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiftPlan {
    /// Начало самого клипа.
    pub start: Time,
    /// Что сдвигается следом: связанные клипы и соседи, смыкающие оставленное место.
    pub companions: Vec<EditStep>,
}

impl LiftPlan {
    /// Берёт время клипа из шагов переноса, а дорожку ему назовёт вызывающий.
    fn from_steps(mut steps: Vec<EditStep>, primary: PlannedClip) -> Self {
        let mut start = primary.start;
        steps.retain(|step| match *step {
            EditStep::Move {
                clip, start: at, ..
            } if clip == primary.clip => {
                start = at;
                false
            }
            _ => true,
        });
        Self {
            start,
            companions: steps,
        }
    }
}

/// Новое место клипа главной дорожки.
struct Slot {
    clip: PlannedClip,
    start: Time,
}

impl Project {
    pub fn plan_magnetic_move(&self, edit: MagneticMove<'_>) -> RipplePlan {
        match self.magnetic_steps(edit) {
            Ok(Some(steps)) => RipplePlan::Applied(EditPlan::Steps(steps)),
            Ok(None) => RipplePlan::NotApplicable,
            Err(error) => RipplePlan::Applied(EditPlan::Refused(error)),
        }
    }

    /// Уход клипа на новую дорожку: где он встанет и что сдвинется следом.
    ///
    /// Связанные клипы едут на столько же, с магнитом смыкается оставленное место. Когда
    /// новую дорожку получает звук, его картинка остаётся на главной и подчиняется её
    /// правилам: с магнитом она переставляется, без него — не заходит на соседа.
    pub fn plan_lift(
        &self,
        edit: MagneticMove<'_>,
        close_gap: bool,
    ) -> Result<LiftPlan, ClipOpError> {
        let primary = find(edit.moving, edit.primary)?;
        self.editable_track_of(edit.primary)?;
        let main = self.main_track_place();
        let on_main = main.is_some_and(|(_, index)| primary.track_index == index);
        if close_gap && !on_main {
            let along_main = MagneticMove {
                track_delta: 0,
                ..edit
            };
            if let Some(steps) = self.magnetic_steps(along_main)? {
                return Ok(LiftPlan::from_steps(steps, primary));
            }
        }
        let start = plus(primary.start, edit.time_shift);
        if start.is_negative() {
            return Err(ClipOpError::NegativeTimelineStart);
        }
        let mut steps = Vec::new();
        let mut moved = vec![edit.primary];
        self.push_linked_moves(
            &mut steps,
            &mut moved,
            edit.primary,
            edit.time_shift,
            edit.snapshot,
            edit.links,
        )?;
        self.check_free(&steps, edit.moving)?;
        if let Some((main, main_index)) = main.filter(|_| close_gap && on_main) {
            let rest = without(edit.snapshot, main_index, &[primary]);
            let slots = closed(&rest, &[primary]);
            self.push_slots(&mut steps, &mut moved, &slots, main, edit)?;
        }
        Ok(LiftPlan {
            start,
            companions: steps,
        })
    }

    /// Возвращает на место соседей, которые расступились раньше в этом же жесте.
    ///
    /// Предпросмотр меняет сам документ. Клип занесли на главную дорожку и увели обратно:
    /// обычный план двигает только его, и раздвинутый монтаж остался бы с дырой.
    pub fn steps_back_home(
        &self,
        snapshot: &[PlannedClip],
        moving: &[PlannedClip],
    ) -> Vec<EditStep> {
        let current: HashMap<ClipId, (TrackId, Time)> = self
            .tracks()
            .iter()
            .flat_map(|track| {
                let place = |clip: &super::Clip| (clip.id(), (track.id(), clip.start()));
                track.clips().iter().map(place)
            })
            .collect();
        let dragged: HashSet<ClipId> = moving.iter().map(|entry| entry.clip).collect();
        snapshot
            .iter()
            .filter(|entry| !dragged.contains(&entry.clip))
            .filter_map(|entry| {
                let home = (self.tracks().get(entry.track_index)?.id(), entry.start);
                let away = *current.get(&entry.clip)? != home;
                away.then_some(EditStep::Move {
                    clip: entry.clip,
                    to_track: home.0,
                    start: home.1,
                })
            })
            .collect()
    }

    /// Связанный клип не встаёт поверх соседа главной дорожки.
    fn check_free(&self, steps: &[EditStep], moving: &[PlannedClip]) -> Result<(), ClipOpError> {
        let group: Vec<ClipId> = moving.iter().map(|entry| entry.clip).collect();
        for step in steps {
            let EditStep::Move {
                clip,
                to_track,
                start,
            } = *step
            else {
                continue;
            };
            match self.plan_move(clip, to_track, start, &group) {
                Placement::Free => {}
                Placement::Blocked { by } => return Err(ClipOpError::SpotTaken { by }),
                Placement::Refused(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// Переносит звуковые клипы группы на строки, куда их ведёт мышь.
    ///
    /// Строка считается от начала жеста: предпросмотр уже мог переставить клип в документе.
    /// Если хоть одному клипу там нет незапертой звуковой дорожки, все остаются на своих:
    /// иначе группа рассыпалась бы.
    fn move_sound_rows(&self, steps: &mut [EditStep], edit: MagneticMove<'_>) {
        let sound_track = |row: usize| {
            self.tracks()
                .get(row)
                .filter(|track| track.kind() == TrackKind::Audio && !track.locked())
                .map(|track| track.id())
        };
        let sounds: Vec<&PlannedClip> = edit
            .moving
            .iter()
            .filter(|entry| sound_track(entry.track_index).is_some())
            .collect();
        let led_by_sound = sounds.iter().any(|entry| entry.clip == edit.primary);
        let shifted = |entry: &PlannedClip| {
            row_after(entry.track_index, edit.track_delta).and_then(sound_track)
        };
        let follows_pointer = led_by_sound && sounds.iter().all(|entry| shifted(entry).is_some());
        for step in steps {
            let EditStep::Move { clip, to_track, .. } = step else {
                continue;
            };
            let Some(entry) = sounds.iter().find(|entry| entry.clip == *clip) else {
                continue;
            };
            let row = if follows_pointer {
                shifted(entry)
            } else {
                sound_track(entry.track_index)
            };
            if let Some(track) = row {
                *to_track = track;
            }
        }
    }

    fn main_track_place(&self) -> Option<(TrackId, usize)> {
        let main = self.main_track()?;
        let index = self.tracks().iter().position(|track| track.id() == main)?;
        Some((main, index))
    }

    fn magnetic_steps(&self, edit: MagneticMove<'_>) -> Result<Option<Vec<EditStep>>, ClipOpError> {
        let Some((main, main_index)) = self.main_track_place() else {
            return Ok(None);
        };
        let primary = find(edit.moving, edit.primary)?;
        let mut block: Vec<PlannedClip> = edit
            .moving
            .iter()
            .filter(|planned| planned.track_index == main_index)
            .copied()
            .collect();
        let primary_row = self.tracks().get(primary.track_index);
        let primary_is_picture = primary_row.is_some_and(|row| row.kind() != TrackKind::Audio);
        let picture_delta = if primary_is_picture {
            edit.track_delta
        } else {
            0
        };
        let primary_lands = primary.track_index != main_index
            && primary_row.is_some_and(|row| row.kind() == TrackKind::Video)
            && row_after(primary.track_index, edit.track_delta) == Some(main_index);
        if block.is_empty() && !primary_lands {
            return Ok(None);
        }
        if self.track(main).is_some_and(|track| track.locked()) {
            return Err(ClipOpError::TrackLocked);
        }

        // Уходят с главной дорожки на другую видеодорожку: там клип встаёт, где отпустят.
        if !block.is_empty() && picture_delta != 0 {
            let leaves =
                self.place_on_rows(edit.moving, edit.primary, edit.time_shift, picture_delta);
            if let Some(placed) = leaves {
                let mut steps = placed;
                let mut moved: Vec<ClipId> = edit.moving.iter().map(|entry| entry.clip).collect();
                let rest = without(edit.snapshot, main_index, &block);
                let slots = closed(&rest, &block);
                self.push_slots(&mut steps, &mut moved, &slots, main, edit)?;
                return Ok(Some(steps));
            }
            // Там картинке не место (звуковая строка, край списка): она остаётся на главной.
        }

        // За кем следит расстановка: за клипом под указателем, а если он не на главной
        // дорожке (потянули за звук пары), то за первым из тех, что на ней.
        block.sort_by_key(|planned| planned.start);
        let lead = if primary_lands || primary.track_index == main_index {
            primary
        } else {
            block[0]
        };
        let slots = if primary_lands {
            block.push(primary);
            block.sort_by_key(|planned| planned.start);
            let rest = without(edit.snapshot, main_index, &block);
            landed(&rest, &block, lead, edit.time_shift)
        } else {
            let rest = without(edit.snapshot, main_index, &block);
            rearranged(&rest, &block, lead, edit.time_shift)
        };

        let lead_start = slots
            .iter()
            .find(|slot| slot.clip.clip == lead.clip)
            .map_or(lead.start, |slot| slot.start);
        let lead_shift = minus(lead_start, lead.start);
        let mut steps = Vec::new();
        let mut moved: Vec<ClipId> = Vec::new();
        self.push_slots(&mut steps, &mut moved, &slots, main, edit)?;
        // Остальные клипы жеста (титры, наложения) держат расстояние до ведущего.
        for entry in edit.moving {
            if moved.contains(&entry.clip) {
                continue;
            }
            let start = plus(entry.start, lead_shift);
            if start.is_negative() {
                return Err(ClipOpError::NegativeTimelineStart);
            }
            let track = self
                .tracks()
                .get(entry.track_index)
                .ok_or(ClipOpError::TrackNotFound)?;
            if track.locked() {
                return Err(ClipOpError::TrackLocked);
            }
            steps.push(EditStep::Move {
                clip: entry.clip,
                to_track: track.id(),
                start,
            });
            moved.push(entry.clip);
        }
        self.move_sound_rows(&mut steps, edit);
        Ok(Some(steps))
    }

    fn place_on_rows(
        &self,
        moving: &[PlannedClip],
        primary: ClipId,
        time_shift: Time,
        track_delta: i64,
    ) -> Option<Vec<EditStep>> {
        let main = self.main_track();
        let placed = self.place_exactly(moving, primary, time_shift, track_delta)?;
        // Кто-то из группы сам попал бы на главную дорожку: такой перенос магнит не считает.
        if placed.iter().any(|placement| Some(placement.track) == main) {
            return None;
        }
        let steps = placed.into_iter().map(|placement| EditStep::Move {
            clip: placement.clip,
            to_track: placement.track,
            start: placement.start,
        });
        Some(steps.collect())
    }

    /// Ставит клипы главной дорожки по местам, их связанные клипы едут на столько же.
    fn push_slots(
        &self,
        steps: &mut Vec<EditStep>,
        moved: &mut Vec<ClipId>,
        slots: &[Slot],
        main: TrackId,
        edit: MagneticMove<'_>,
    ) -> Result<(), ClipOpError> {
        moved.extend(slots.iter().map(|slot| slot.clip.clip));
        for slot in slots {
            let clip = slot.clip.clip;
            let dragged = edit.moving.iter().any(|entry| entry.clip == clip);
            let stands = self
                .clip(clip)
                .is_some_and(|current| current.start() == slot.start);
            if stands && !dragged {
                continue;
            }
            steps.push(EditStep::Move {
                clip,
                to_track: main,
                start: slot.start,
            });
            let shift = minus(slot.start, slot.clip.start);
            self.push_linked_moves(steps, moved, clip, shift, edit.snapshot, edit.links)?;
        }
        Ok(())
    }
}

/// Перестановка внутри главной дорожки.
///
/// Клип меняется местами с соседом, когда его передний край проходит середину соседа.
/// До этого он стоит на месте или едет в пределах уже имеющейся рядом дыры.
fn rearranged(
    rest: &[PlannedClip],
    block: &[PlannedClip],
    lead: PlannedClip,
    time_shift: Time,
) -> Vec<Slot> {
    let new_start = plus(lead.start, time_shift);
    let new_end = plus(end_of(&lead), time_shift);
    let home = rest.partition_point(|clip| clip.start < lead.start);
    let before = if time_shift.is_negative() {
        rest[..home].partition_point(|clip| middle(clip) <= new_start)
    } else {
        home + rest[home..].partition_point(|clip| middle(clip) < new_end)
    };
    if before != home {
        return inserted(closed(rest, block), block, before);
    }
    let from = block.first().map_or(Time::ZERO, |clip| clip.start);
    let to = block.last().map_or(Time::ZERO, end_of);
    let left = home
        .checked_sub(1)
        .map_or(Time::ZERO, |index| end_of(&rest[index]));
    // Справа за последним клипом места нет намеренно: магнит не оставляет дыр.
    let right = rest.get(home).map_or(to, |clip| clip.start);
    let scattered = left > from || right < to;
    let shift = if scattered {
        0
    } else {
        time_shift
            .ticks()
            .clamp(minus(left, from).ticks(), minus(right, to).ticks())
    };
    let stay = rest.iter().map(|clip| Slot {
        clip: *clip,
        start: clip.start,
    });
    let moved = block.iter().map(|clip| Slot {
        clip: *clip,
        start: Time::from_ticks(clip.start.ticks().saturating_add(shift)),
    });
    stay.chain(moved).collect()
}

/// Клип приходит на главную дорожку с другой: в имеющуюся дыру или на ближнюю склейку.
fn landed(
    rest: &[PlannedClip],
    block: &[PlannedClip],
    lead: PlannedClip,
    time_shift: Time,
) -> Vec<Slot> {
    let slots = closed(rest, block);
    let start = plus(lead.start, time_shift);
    let end = plus(end_of(&lead), time_shift);
    let after = slots.partition_point(|slot| slot.start < start);
    let left = after
        .checked_sub(1)
        .map_or(Time::ZERO, |index| slot_end(&slots[index]));
    let fits = slots.get(after).is_some_and(|next| end <= next.start) && left <= start;
    if fits && block.len() == 1 {
        let mut slots = slots;
        slots.push(Slot { clip: lead, start });
        return slots;
    }
    let before = slots.partition_point(|slot| {
        slot.start.ticks() + slot.clip.duration.ticks() / 2 <= start.ticks()
    });
    inserted(slots, block, before)
}

/// Главная дорожка без клипов `gone`: всё, что стояло после, подъехало на их длину.
fn closed(rest: &[PlannedClip], gone: &[PlannedClip]) -> Vec<Slot> {
    rest.iter()
        .map(|clip| {
            let freed: i64 = gone
                .iter()
                .filter(|gone| gone.start < clip.start && gone.track_index == clip.track_index)
                .map(|gone| gone.duration.ticks())
                .sum();
            Slot {
                clip: *clip,
                start: Time::from_ticks(clip.start.ticks() - freed),
            }
        })
        .collect()
}

/// Ставит `block` подряд после `before` клипов, остальные отодвигаются на его длину.
fn inserted(mut slots: Vec<Slot>, block: &[PlannedClip], before: usize) -> Vec<Slot> {
    let mut at = before
        .checked_sub(1)
        .map_or(Time::ZERO, |index| slot_end(&slots[index]));
    let length: i64 = block.iter().map(|clip| clip.duration.ticks()).sum();
    for slot in &mut slots[before..] {
        slot.start = Time::from_ticks(slot.start.ticks().saturating_add(length));
    }
    for clip in block {
        slots.push(Slot {
            clip: *clip,
            start: at,
        });
        at = plus(at, clip.duration);
    }
    slots
}

fn without(snapshot: &[PlannedClip], track_index: usize, gone: &[PlannedClip]) -> Vec<PlannedClip> {
    let mut rest: Vec<PlannedClip> = snapshot
        .iter()
        .filter(|planned| planned.track_index == track_index)
        .filter(|planned| gone.iter().all(|gone| gone.clip != planned.clip))
        .copied()
        .collect();
    rest.sort_by_key(|planned| planned.start);
    rest
}

fn find(clips: &[PlannedClip], wanted: ClipId) -> Result<PlannedClip, ClipOpError> {
    clips
        .iter()
        .find(|planned| planned.clip == wanted)
        .copied()
        .ok_or(ClipOpError::ClipNotFound)
}

fn row_after(row: usize, delta: i64) -> Option<usize> {
    usize::try_from(i64::try_from(row).ok()?.checked_add(delta)?).ok()
}

fn end_of(clip: &PlannedClip) -> Time {
    plus(clip.start, clip.duration)
}

fn slot_end(slot: &Slot) -> Time {
    plus(slot.start, slot.clip.duration)
}

fn middle(clip: &PlannedClip) -> Time {
    Time::from_ticks(clip.start.ticks() + clip.duration.ticks() / 2)
}

fn plus(left: Time, right: Time) -> Time {
    Time::from_ticks(left.ticks().saturating_add(right.ticks()))
}

fn minus(left: Time, right: Time) -> Time {
    Time::from_ticks(left.ticks().saturating_sub(right.ticks()))
}
