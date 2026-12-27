//! Ход клипа по материалу: вперёд, назад или стоп-кадр. Вся связь времени монтажа с временем
//! исходника считается здесь, поэтому обрезка, разрез и движок не могут понимать её по-разному.

use super::{Clip, ClipOpError, EditOutcome, LinkPolicy, Project};
use crate::model::effects::EffectTarget;
use crate::model::ids::ClipId;
use crate::model::time::{TICKS_PER_SECOND, Time, TimeRange, TimeSpan};

/// Один отсчёт звука 48 кГц: погрешность короче него не видна и не слышна.
pub(super) const MATERIAL_ROUNDING: Time = Time::from_ticks(TICKS_PER_SECOND / 48_000);

/// Как клип проходит по своему материалу.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ClipMotion {
    #[default]
    Forward,
    Reverse,
    /// Один и тот же кадр всю длину клипа: материал не расходуется, звука нет.
    Hold,
}

/// Отрезок клипа, на котором материал идёт с одной скоростью.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeedStretch {
    /// Начало отрезка от начала клипа.
    pub offset: Time,
    /// Момент материала в начале отрезка.
    pub source: Time,
    /// Секунд материала на секунду монтажа; назад — отрицательная, у стоп-кадра ноль.
    pub speed: f64,
}

impl Clip {
    pub fn motion(&self) -> ClipMotion {
        self.motion
    }

    /// Материал, который занимает клип. У стоп-кадра он пуст: это точка.
    pub fn source_range(&self) -> TimeSpan {
        TimeSpan::new(self.source_start, self.source_end())
    }

    fn source_end(&self) -> Time {
        self.source_after(self.source_start, self.duration())
    }

    /// Хватает ли клипу источника длиной `length`.
    ///
    /// Место в материале пересчитывается через скорость с округлением до тика, и после разрезов
    /// ускоренного клипа набегают лишние тики. Они короче звукового отсчёта: их не видно и не
    /// слышно, а отказ не дал бы открыть сохранённый проект.
    pub fn fits_material(&self, length: Time) -> bool {
        self.source_end() <= plus(length, MATERIAL_ROUNDING)
    }

    /// Момент материала, который виден в момент монтажа `at`.
    pub fn source_time_at(&self, at: Time) -> Time {
        match self.motion {
            ClipMotion::Forward => {
                self.source_after(self.source_start, minus(at, self.timeline.start()))
            }
            // Назад клип идёт с конца материала к его началу.
            ClipMotion::Reverse => {
                self.source_after(self.source_start, minus(self.timeline.end(), at))
            }
            ClipMotion::Hold => self.source_start,
        }
    }

    /// Момент монтажа, в который виден момент материала `source`. У стоп-кадра это его начало:
    /// один и тот же кадр виден всю длину.
    pub fn timeline_time_of(&self, source: Time) -> Time {
        let passed = self.speed.clock_of(source.ticks() as f64)
            - self.speed.clock_of(self.source_start.ticks() as f64);
        let passed = Time::from_ticks(passed.round() as i64);
        match self.motion {
            ClipMotion::Forward => plus(self.timeline.start(), passed),
            ClipMotion::Reverse => minus(self.timeline.end(), passed),
            ClipMotion::Hold => self.timeline.start(),
        }
    }

    /// Есть ли у клипа скорость: у стоп-кадра и у титра менять нечего.
    pub fn changes_speed(&self) -> bool {
        self.has_material() && self.motion != ClipMotion::Hold
    }

    /// Во сколько раз клип в целом короче своего материала.
    pub fn average_speed(&self) -> f64 {
        match self.speed.constant() {
            Some(speed) => speed.ratio().as_f64(),
            None => {
                let material = self.source_range().duration().as_secs_f64();
                material / self.duration().as_secs_f64()
            }
        }
    }

    /// Отрезки с постоянной скоростью, слева направо. Каждый тянется до следующего, первый и
    /// последний — без конца; отрезки за краями клипа нужны переходам, которые туда
    /// заглядывают. Ступени плавных переходов — тоже отрезки, поэтому движку и таймлайну
    /// знать о кривой ничего не надо.
    pub fn stretches(&self) -> Vec<SpeedStretch> {
        let steps: Vec<_> = self.speed.steps().collect();
        if steps.is_empty() || self.motion == ClipMotion::Hold {
            let speed = self.speed.first().ratio().as_f64();
            return vec![SpeedStretch {
                offset: Time::ZERO,
                source: self.source_time_at(self.start()),
                speed: match self.motion {
                    ClipMotion::Forward => speed,
                    ClipMotion::Reverse => -speed,
                    ClipMotion::Hold => 0.0,
                },
            }];
        }
        let ticks = |value: f64| Time::from_ticks(value.round() as i64);
        let stretch = |source: f64, speed: f64| {
            let source = ticks(source);
            SpeedStretch {
                offset: minus(self.timeline_time_of(source), self.start()),
                source,
                speed,
            }
        };
        if self.motion == ClipMotion::Forward {
            return steps
                .iter()
                .map(|(source, _, speed)| stretch(*source, *speed))
                .collect();
        }
        // Назад каждая граница открывает ступень, которая стоит в кривой перед ней. Последняя
        // ступень кривой границы справа не имеет: начинаем её секундой раньше.
        let mut backward = Vec::with_capacity(steps.len() + 1);
        if let Some((source, _, speed)) = steps.last() {
            let second = TICKS_PER_SECOND as f64;
            backward.push(stretch(source + speed * second, -speed));
        }
        for pair in steps.windows(2).rev() {
            backward.push(stretch(pair[1].0, -pair[0].2));
        }
        backward
    }

    /// Проходят ли клипы материал шаг в шаг: общая правка края не разведёт их. Обрезаны они
    /// могут быть по-разному: кривая привязана к материалу, а не к краям клипа.
    pub(super) fn keeps_pace_with(&self, other: &Self) -> bool {
        self.speed == other.speed
            && (self.speed.constant().is_some() || self.motion == other.motion)
    }

    /// Тот же материал с той же скоростью и в ту же сторону.
    pub fn shares_pace_with(&self, other: &Self) -> bool {
        self.content() == other.content()
            && self.motion == other.motion
            && self.speed == other.speed
    }

    /// Начало материала для куска, который займёт на монтаже время от `from` до `to`.
    /// Кусок может выходить за края клипа и даже за начало монтажа: так считаются
    /// растягивание и сдвиг материала внутри клипа.
    pub(super) fn source_start_of(&self, from: Time, to: Time) -> Time {
        match self.motion {
            // Назад клип идёт с конца материала, поэтому его начало стоит на правом краю.
            ClipMotion::Reverse => self.source_time_at(to),
            ClipMotion::Forward | ClipMotion::Hold => self.source_time_at(from),
        }
    }

    /// Момент материала через `timeline` времени монтажа, если идти по материалу вперёд.
    /// Стоп-кадр материала не расходует.
    pub(super) fn source_after(&self, source: Time, timeline: Time) -> Time {
        match self.motion {
            ClipMotion::Forward | ClipMotion::Reverse => self.speed.advance(source, timeline),
            ClipMotion::Hold => source,
        }
    }
}

impl Project {
    /// Разворачивает клипы. Стоп-кадр и текст хода не имеют и остаются как есть.
    pub(crate) fn set_clips_reversed(
        &mut self,
        clips: &[ClipId],
        reversed: bool,
        links: LinkPolicy,
    ) -> Result<EditOutcome, ClipOpError> {
        let motion = if reversed {
            ClipMotion::Reverse
        } else {
            ClipMotion::Forward
        };
        let mut outcome = EditOutcome::Unchanged;
        for id in self.with_partners(clips, links) {
            let clip = self.editable_clip_mut(id)?;
            let turns = clip.has_material() && clip.motion != ClipMotion::Hold;
            if turns && clip.motion != motion {
                clip.motion = motion;
                outcome = EditOutcome::Changed;
            }
        }
        Ok(outcome)
    }

    /// Вставляет стоп-кадр картинки `clip` в точке `at` и раздвигает монтаж на его длину.
    /// Отдаёт номер вставленного клипа.
    pub(crate) fn freeze_frame(
        &mut self,
        clip: ClipId,
        at: Time,
        duration: Time,
        links: LinkPolicy,
    ) -> Result<ClipId, ClipOpError> {
        let track = self.editable_track_of(clip)?;
        let original = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        if !original.accepts_effects_on(EffectTarget::Picture) || !original.has_material() {
            return Err(ClipOpError::EffectUnsupportedForClip);
        }
        if !original.timeline().contains(at) {
            return Err(ClipOpError::SplitPointOutsideClip);
        }
        let local = minus(at, original.start());
        let mut frozen = original.clone();
        frozen.source_start = original.source_time_at(at);
        frozen.motion = ClipMotion::Hold;
        // Время в кадре стоит: точки скорости ему ни к чему.
        frozen.speed = frozen.speed.first().into();
        frozen.timeline =
            TimeRange::new(at, plus(at, duration)).map_err(|_| ClipOpError::TimelineOutOfRange)?;
        frozen.freeze_animation(local);
        frozen.fades = Default::default();
        frozen.link = None;
        frozen.id = self.ids.clip();
        frozen.effects = frozen.effects.with_fresh_ids(&mut self.ids);
        frozen.masks = frozen.masks.with_fresh_ids(&mut self.ids);
        frozen.motions = frozen
            .motions
            .with_fresh_ids(&mut self.ids)
            .middle_from(local);

        let transitions = self.remembered_transitions();
        self.open_space(track, at, duration, links)?;
        let id = frozen.id;
        let track = self
            .tracks_mut()
            .iter_mut()
            .find(|existing| existing.id == track)
            .ok_or(ClipOpError::TrackNotFound)?;
        track.insert_clip(frozen);
        self.revive_transitions(&transitions);
        Ok(id)
    }
}

fn plus(left: Time, right: Time) -> Time {
    Time::from_ticks(left.ticks().saturating_add(right.ticks()))
}

fn minus(left: Time, right: Time) -> Time {
    Time::from_ticks(left.ticks().saturating_sub(right.ticks()))
}

#[cfg(test)]
#[path = "motion_tests.rs"]
mod tests;
