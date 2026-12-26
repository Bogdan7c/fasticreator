//! Круги на воде: из эффектов «Ripples» получаются сетка высот и запись каждого шага.
//!
//! Процессор знает, где и как часто капает. Где сейчас волны, он не знает: высоты лежат на ленте в видеопамяти.
use super::{
    Units,
    actor::{Stand, moment_of, step_at},
    cast::Cast,
    gas::FrameGrid,
    limp::Owner,
};
use crate::{
    engine::plan::track::PlaybackClip,
    model::{
        creative::{DropsFall, RippleKnob as Knob, Ripples as Effect},
        ids::{ClipId, EffectId},
        settings::FrameSize,
        time::Time,
    },
};
use physics::{Banks, Drops, Pond, Ripples, STEPS_PER_SECOND};
use std::{
    hash::{Hash, Hasher},
    ops::Range,
    sync::Arc,
};

/// Скорость обычной волны: половину кадра она проходит за полторы секунды.
const SPEED: f32 = 3.5;
/// Какой глубины ямку оставляет капля, долей её радиуса.
const DEPTH: f32 = 1.6;
/// За сколько времён, в которые волна слабеет вдвое, от неё ничего не остаётся.
const FORGOTTEN: f32 = 6.0;

/// Вода одного эффекта.
pub(super) struct Water {
    clip: PlaybackClip,
    effect: EffectId,
    /// Группа, по которой решают, какие тела она замечает.
    group: usize,
    span: Span,
    /// Сколько капель упало к началу каждого шага, считая с [`Span::origin`].
    fallen: Arc<[f32]>,
}

/// Когда вода живёт, в шагах.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Span {
    /// Отсюда считают капли: разгон до самого рождения эффекта.
    origin: i64,
    /// Начало эффекта. Раньше начала клипа, если его подрезали или разрезали.
    born: i64,
    /// С этого шага воду считают: что было раньше, к началу клипа уже улеглось.
    begins: i64,
    ends: i64,
}

impl Span {
    fn of(clip: &PlaybackClip, own: &Effect<'_>) -> Self {
        let steps = |seconds: f32| (seconds.max(0.0) * STEPS_PER_SECOND as f32).ceil() as i64;
        let (start, part) = step_at(clip.timeline().start());
        let start = start + i64::from(part > 0.0);
        let born = start - step_at(own.head_start()).0;
        let origin = born - steps(own.number(Knob::WarmUp, Time::ZERO));
        let settles = steps(own.number(Knob::Lasts, Time::ZERO) * FORGOTTEN);
        Self {
            origin,
            born,
            begins: origin.max(start - settles).min(start),
            ends: step_at(clip.timeline().end()).0,
        }
    }
}

/// Все включённые эффекты ряби на клипе.
fn effects_of(clip: &PlaybackClip) -> impl Iterator<Item = (EffectId, Effect<'_>)> {
    let effects = clip.effects().instances().iter();
    let effects = effects.filter(|effect| effect.enabled());
    effects.filter_map(|effect| Some((effect.id(), effect.ripples()?)))
}

/// Первый и последний шаг всей ряби клипа.
pub(super) fn waves_span(clip: &PlaybackClip) -> impl Iterator<Item = (i64, i64)> + '_ {
    effects_of(clip).map(|(_, own)| {
        let span = Span::of(clip, &own);
        (span.begins, span.ends)
    })
}

impl Water {
    pub(super) fn owner(&self) -> (ClipId, EffectId) {
        (self.clip.id(), self.effect)
    }

    /// Пока вода только разгоняется, мир ещё не начался.
    pub(super) const fn warming(&self) -> Range<i64> {
        self.span.begins..self.span.born
    }

    pub(super) const fn lives(&self) -> Range<i64> {
        self.span.born..self.span.ends
    }

    fn knobs(&self) -> Option<Effect<'_>> {
        self.clip.effects().instance(self.effect)?.ripples()
    }

    /// `None` — эффекта на клипе нет: такого не бывает, вода собрана из него же.
    fn ripples(&self, cast: &Cast, number: i64) -> Option<Ripples> {
        let own = self.knobs()?;
        let at = moment_of(number);
        let local = self.clip.local_time(at);
        let length = |knob| cast.units.length(own.number(knob, local));
        let share = |knob| own.number(knob, local) / 100.0;
        let radius = length(Knob::Size);
        let falls = own.falls();
        let is_gone = !(self.span.begins..self.span.ends).contains(&number);
        let [frame_width, frame_height] = cast.pond_frame;
        let (place, sides) = match falls {
            DropsFall::Rain | DropsFall::Nowhere => ([0.0; 2], [frame_width, frame_height]),
            DropsFall::Drip => {
                let seen = at.clamp(self.clip.timeline().start(), self.clip.timeline().end());
                let stand = Stand::of_clip(&self.clip, seen);
                (stand.hold(own.place(local), cast.units).0.place, [0.0; 2])
            }
        };
        let fallen = [number, number + 1].map(|step| {
            let place = usize::try_from(step - self.span.origin).unwrap_or(0);
            let known = self.fallen.get(place).or(self.fallen.last());
            known.copied().unwrap_or(0.0)
        });
        let rains = !is_gone && falls != DropsFall::Nowhere;
        Some(Ripples {
            edges: [own.flag(Knob::Edges); 4],
            drops: Drops {
                place,
                turn: 0.0,
                sides,
                fallen,
                pace: own.number(Knob::Often, local),
                rings: own.number(Knob::Rings, Time::ZERO).max(1.0) as u32,
                radius,
                depth: if rains { radius * DEPTH } else { 0.0 },
                uneven: share(Knob::Uneven),
                seed: own.number(Knob::Pattern, Time::ZERO).max(0.0) as u32,
            },
            speed: SPEED * share(Knob::Speed),
            lasts: own.number(Knob::Lasts, local),
            pushes: share(Knob::Wake),
            banks: if own.flag(Knob::Banks) {
                Banks::Stop
            } else {
                Banks::Pass
            },
            is_gone,
        })
    }
}

/// Сколько капель упало к началу каждого шага.
fn fallen(clip: &PlaybackClip, own: &Effect<'_>, span: Span) -> Arc<[f32]> {
    let part = 1.0 / STEPS_PER_SECOND as f32;
    let pace = |step: i64| {
        let local = clip.local_time(moment_of(step));
        own.number(Knob::Often, local).max(0.0)
    };
    // Сумма длинная, и в одинарной точности она бы со временем поплыла.
    let mut sum = 0.0_f64;
    let steady = own.has_steady_rain().then(|| pace(span.ends));
    let steps = (span.origin..=span.ends).map(|step| {
        let before = sum;
        sum += f64::from(steady.unwrap_or_else(|| pace(step)) * part);
        before as f32
    });
    steps.collect()
}

impl Cast {
    /// Добавляет рябь, когда все тела уже на местах.
    pub(super) fn add_waves(&mut self, clips: Vec<PlaybackClip>, frame: FrameSize) {
        let mut detail: Option<f32> = None;
        for clip in clips {
            let effects: Vec<_> = effects_of(&clip)
                .map(|(effect, own)| {
                    let cells = own.number(Knob::Detail, Time::ZERO);
                    detail = Some(detail.map_or(cells, |known| known.max(cells)));
                    let span = Span::of(&clip, &own);
                    (effect, span, fallen(&clip, &own, span))
                })
                .collect();
            for (effect, span, fallen) in effects {
                let group = self.new_group(Owner::Waves);
                self.waters.push(Water {
                    clip: clip.clone(),
                    effect,
                    group,
                    span,
                    fallen,
                });
            }
        }
        let units = self.units;
        self.pond_frame = [frame.width(), frame.height()].map(|side| units.length(side as f32));
        let clips = self.waters.iter().map(|water| water.group).collect();
        self.pond = detail.map(|detail| pond_of(frame, units, detail, clips));
    }

    /// Записи всей ряби на шаге.
    pub(super) fn ripples(&self, number: i64) -> Vec<Ripples> {
        let waters = self.waters.iter();
        waters
            .filter_map(|water| water.ripples(self, number))
            .collect()
    }

    pub(super) fn note_waves(&self, hasher: &mut impl Hasher) {
        // Запись словами различает любые два числа.
        format!("{:?}", self.pond).hash(hasher);
    }
}

fn pond_of(frame: FrameSize, units: Units, detail: f32, clips: Vec<usize>) -> Pond {
    let grid = FrameGrid::around(frame, units, (detail, 2));
    Pond {
        corner: grid.corner,
        cell: grid.cell,
        size: grid.size,
        shown: grid.shown,
        clips,
    }
}
