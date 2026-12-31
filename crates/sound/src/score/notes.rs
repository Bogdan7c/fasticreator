//! Ноты одного узла на своих отсчётах.
use super::{
    Note,
    carried::Carrier,
    hits::{ends, seed_of},
    note::{NoteId, Pitch},
    voices::{Edge, Ramp, Voice, Voices, near, seat},
};
use crate::{
    node::{NotePort, ReachFrom, SLIDE},
    wave::Phase,
};
use std::{collections::HashSet, ops::Range};

/// Нота внутри блока. Места отсчитываются от его начала.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundingNote {
    /// Первый отсчёт ноты; меньше нуля — она началась раньше и ещё звучит.
    pub offset: i32,
    /// Отсчёт, с которого ноту отпустили.
    pub let_go: i32,
    /// Отсчёт, с которого ноты уже не слышно.
    pub until: i32,
    /// Своё число у каждого звучания ноты.
    pub seed: u32,
    pub strength: f32,
    /// Высота в полутонах, без скольжения.
    pub pitch: f32,
    /// Как нота вступает посреди звука: её добавили или поправили на ходу.
    pub enters: Ramp,
    /// Как нота стихает, уступив место новой или исчезнув после правки.
    pub leaves: Ramp,
    pub course: PitchCourse,
}

/// Ход фазы ноты: постоянная частота, а потом, если велено, скольжение к другой. Всё в целых долях оборота
/// ([`Phase`]), поэтому фаза одинакова до бита у видеокарты и процессора и считается с любого места.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PitchCourse {
    /// Шаг фазы за отсчёт.
    pub step: u32,
    /// Через сколько отсчётов после начала ноты высота трогается с места.
    pub slides_after: u32,
    /// Сколько отсчётов она едет. Ноль — стоит всегда.
    pub slide_frames: u32,
    /// На сколько в каждом из них растёт шаг.
    pub slide_step: i32,
    /// На сколько шаг вырос, когда высота доехала.
    pub rise: i32,
}

impl PitchCourse {
    /// Фаза голоса, частота которого в `ratio` раз выше самой ноты, через `age` отсчётов после её начала.
    pub fn phase(&self, age: u32, ratio: f32) -> Phase {
        // Доля шага отбрасывается: высота от этого меняется меньше чем на миллионную.
        let step = (self.step as f32 * ratio) as u32;
        let steady = step.wrapping_mul(age);
        if self.slide_frames == 0 || age <= self.slides_after {
            return Phase(steady);
        }
        let passed = age - self.slides_after;
        let inside = passed.min(self.slide_frames);
        let slide_step = ((self.slide_step as f32 * ratio) as i32).cast_unsigned();
        let rise = ((self.rise as f32 * ratio) as i32).cast_unsigned();
        let slid = slide_step.wrapping_mul(pairs(inside));
        let after = rise.wrapping_mul(passed - inside);
        Phase(steady.wrapping_add(slid).wrapping_add(after))
    }

    /// Частота ноты в этот миг, в герцах.
    pub fn hertz(&self, age: u32, rate: f32) -> f32 {
        let passed = age.saturating_sub(self.slides_after).min(self.slide_frames);
        let step = self.step as f32 + self.slide_step as f32 * passed as f32;
        step * rate * (1.0 / 4_294_967_296.0)
    }
}

/// Сумма чисел от нуля до `count - 1` по кругу 2³².
const fn pairs(count: u32) -> u32 {
    if count.is_multiple_of(2) {
        (count / 2).wrapping_mul(count.wrapping_sub(1))
    } else {
        count.wrapping_mul((count - 1) / 2)
    }
}

impl SoundingNote {
    /// Сколько отсчётов прошло с начала ноты. `None` — сейчас её не слышно.
    pub fn age(&self, frame: i32) -> Option<u32> {
        let is_heard = (self.offset..self.until).contains(&frame);
        is_heard.then(|| frame.wrapping_sub(self.offset).cast_unsigned())
    }

    /// Сколько отсчётов прошло с тех пор, как ноту отпустили; меньше нуля — её ещё держат.
    pub const fn released(&self, frame: i32) -> i32 {
        frame - self.let_go
    }

    /// Доля громкости на плавных краях.
    pub fn fade(&self, frame: i32) -> f32 {
        let enters = match self.enters.frames {
            0 => 1.0,
            _ => self.enters.passed(frame),
        };
        let leaves = match self.leaves.frames {
            0 => 1.0,
            _ => 1.0 - self.leaves.passed(frame),
        };
        enters * leaves
    }
}

/// Собственные числа ноты.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shape {
    id: NoteId,
    let_go: i64,
    pitch: f32,
    course: PitchCourse,
    /// С какого отсчёта нота вступает плавно: до него звучала другая версия партитуры.
    enters: Option<Edge>,
    /// С какого отсчёта она стихает: в новой версии партитуры её нет или она другая.
    leaves: Option<Edge>,
}

impl Shape {
    pub(super) const fn id(&self) -> NoteId {
        self.id
    }

    pub(super) const fn pitch(&self) -> Pitch {
        Pitch(self.pitch)
    }

    pub(super) const fn let_go(&self) -> i64 {
        self.let_go
    }
}

/// Партитура нот узла.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct NotePart {
    voices: Voices<Shape>,
    most: usize,
}

impl NotePart {
    pub(super) fn new(port: &NotePort, notes: Vec<&Note>, carrier: &Carrier<'_>) -> Self {
        let mut known: HashSet<NoteId> = HashSet::new();
        // Нота, у которой сила или высота — не число, не звучит, а повторный номер — та же самая нота. Нота выше
        // половины частоты звука вместо себя дала бы совсем другую.
        let highest = f64::from(carrier.rate.hertz()) / 2.0;
        let mut notes: Vec<&Note> = notes
            .into_iter()
            .filter(|note| note.strength.is_finite() && note.pitch.0.is_finite())
            .filter(|note| note.pitch.hertz() < highest && known.insert(note.id))
            .collect();
        notes.sort_by_key(|note| note.at);
        let slides = port
            .expression
            .iter()
            .find(|knob| knob.id().as_str() == SLIDE);
        let voices = (0..notes.len()).map(|index| {
            let note = notes[index];
            let frame = carrier.rate.frame_at(note.at);
            let let_go = carrier.rate.frame_at(note.let_go).max(frame);
            let reach = carrier.reach(&port.reach, &port.keeps, frame);
            let own_end = match port.reach_from {
                ReachFrom::Release => ends(let_go, reach),
                ReachFrom::Start => ends(frame, reach),
            };
            let slide = slides.map_or(0.0, |knob| {
                super::carried::expression(knob, note.expressed(knob.id()))
            });
            let target = nearest_of_the_next(&notes[index..]).filter(|_| slide > 0.0);
            let course = course(note.pitch, target, let_go - frame, slide, carrier);
            Voice {
                frame,
                own_end,
                until: own_end,
                displaced: None,
                seed: seed_of(note.id.note) ^ seed_of(note.id.place).rotate_left(1),
                strength: note.strength,
                carried: carrier.words(&port.carried, frame, |id| note.expressed(id)),
                own: Shape {
                    id: note.id,
                    let_go,
                    pitch: note.pitch.0,
                    course,
                    enters: None,
                    leaves: None,
                },
            }
        });
        let most = port.most as usize;
        Self {
            voices: seat(voices.collect(), most, carrier.frames(port.fade)),
            most,
        }
    }

    /// Ноты, которые начинаются на этих отсчётах.
    pub(super) fn began(&self, within: &Range<i64>) -> impl Iterator<Item = &Voice<Shape>> {
        self.voices.began(within)
    }

    /// Сколько нот слышно на этих отсчётах.
    pub(super) fn sounding(&self, first: i64, frames: u32) -> usize {
        self.voices.sounding(first, frames).count()
    }

    /// Дописывает ноты, которые слышны в этих отсчётах, и числа, которые они несут.
    pub(super) fn collect(
        &self,
        first: i64,
        frames: u32,
        notes: &mut Vec<SoundingNote>,
        words: &mut Vec<u32>,
    ) {
        for voice in self.voices.sounding(first, frames) {
            let own = &voice.own;
            notes.push(SoundingNote {
                offset: near(voice.frame - first),
                let_go: near(own.let_go.saturating_sub(first)),
                until: near(voice.until.saturating_sub(first)),
                seed: voice.seed,
                strength: voice.strength,
                pitch: own.pitch,
                enters: Ramp::of(own.enters, first),
                leaves: Ramp::of(own.leaves.or(voice.displaced), first),
                course: own.course,
            });
            words.extend_from_slice(&voice.carried);
        }
    }

    /// Ноты после правки посреди звучания. Через `glide` отсчётов после `at` звучит ровно то, что звучало бы, если бы
    /// новую партитуру играли с начала. Нота, которую правка не задела, идёт дальше как шла; исчезнувшая и
    /// изменившаяся стихают, а новая и изменившаяся вступают с того места, до которого уже дошли бы.
    pub(super) fn after(&self, before: &Self, at: i64, glide: u32, kept_from: i64) -> Self {
        let edge = Edge {
            from: at,
            frames: glide.max(1),
        };
        // Версия, которая вступила бы на этом же отсчёте, ещё не прозвучала: её как будто и не было.
        let is_heard = |voice: &&Voice<Shape>| {
            let is_unborn = voice.own.enters.is_some_and(|enters| enters.from >= at);
            voice.frame < at && voice.until > kept_from && !is_unborn
        };
        let mut heard: Vec<Voice<Shape>> = before
            .voices
            .all()
            .iter()
            .filter(is_heard)
            .cloned()
            .collect();
        let mut voices: Vec<Voice<Shape>> = Vec::with_capacity(self.voices.all().len());
        for fresh in self.voices.all() {
            let mut fresh = fresh.clone();
            if fresh.frame < at {
                let same = heard.iter().position(|known| goes_on(known, &fresh, at));
                if let Some(same) = same {
                    fresh.own.enters = heard.swap_remove(same).own.enters;
                } else if fresh.until > at {
                    fresh.own.enters = Some(edge);
                } else {
                    continue;
                }
            }
            voices.push(fresh);
        }
        for known in &mut heard {
            let is_stealing = known
                .displaced
                .is_some_and(|displaced| displaced.from <= at);
            if known.until > at && known.own.leaves.is_none() && !is_stealing {
                known.own.leaves = Some(edge);
                known.until = known.until.min(at + i64::from(edge.frames));
            }
        }
        // Правки бывают чаще, чем стихает прошлая: мест у стихающих столько же, сколько у звучащих.
        let mut leaving: Vec<usize> = (0..heard.len())
            .filter(|index| heard[*index].until > at)
            .collect();
        leaving.sort_by_key(|index| std::cmp::Reverse(heard[*index].until));
        for index in leaving.into_iter().skip(2 * self.most) {
            heard[index].until = at;
        }
        voices.extend(heard);
        voices.sort_by_key(|voice| voice.frame);
        Self {
            voices: Voices::new(voices),
            most: self.most,
        }
    }
}

/// Звучала ли нота `known` до отсчёта `at` точно так же, как звучала бы `fresh`.
fn goes_on(known: &Voice<Shape>, fresh: &Voice<Shape>, at: i64) -> bool {
    let is_same_so_far = |one: i64, other: i64| one == other || one.min(other) >= at;
    let displaced = |voice: &Voice<Shape>| voice.displaced.map_or(i64::MAX, |edge| edge.from);
    let slides = |voice: &Voice<Shape>| match voice.own.course.slide_frames {
        0 => i64::MAX,
        _ => voice.frame + i64::from(voice.own.course.slides_after),
    };
    known.own.leaves.is_none()
        && (known.frame, known.seed, known.strength) == (fresh.frame, fresh.seed, fresh.strength)
        && known.own.course.step == fresh.own.course.step
        && known.carried == fresh.carried
        && (known.own.course == fresh.own.course || slides(known).min(slides(fresh)) >= at)
        && is_same_so_far(known.own.let_go, fresh.own.let_go)
        && is_same_so_far(known.until, fresh.until)
        && is_same_so_far(displaced(known), displaced(fresh))
}

/// Высота, к которой скользит первая из нот: у следующего созвучия берут голос, до которого ближе всего.
fn nearest_of_the_next(notes: &[&Note]) -> Option<Pitch> {
    let own = notes.first()?;
    let next = notes.iter().find(|note| note.at > own.at)?.at;
    let chord = notes.iter().skip_while(|note| note.at < next);
    let chord = chord
        .take_while(|note| note.at == next)
        .map(|note| note.pitch);
    chord.min_by(|one, other| {
        let apart = |pitch: &Pitch| (pitch.0 - own.pitch.0).abs();
        apart(one).total_cmp(&apart(other))
    })
}

fn course(
    pitch: Pitch,
    target: Option<Pitch>,
    held: i64,
    slide: f32,
    carrier: &Carrier<'_>,
) -> PitchCourse {
    let rate = f64::from(carrier.rate.hertz());
    let step = |pitch: Pitch| Phase::step(pitch.hertz() / rate).0;
    let own = step(pitch);
    let still = PitchCourse {
        step: own,
        ..PitchCourse::default()
    };
    let held = u32::try_from(held).unwrap_or(u32::MAX);
    let slide_frames = (f64::from(held) * f64::from(slide.clamp(0.0, 1.0))).round() as u32;
    let Some(target) = target.filter(|_| slide_frames > 0) else {
        return still;
    };
    // Обе частоты ниже половины частоты звука, поэтому разность шагов помещается в число со знаком.
    let rise = step(target).wrapping_sub(own).cast_signed();
    let slide_step = (f64::from(rise) / f64::from(slide_frames)).round() as i32;
    PitchCourse {
        slides_after: held - slide_frames,
        slide_frames,
        slide_step,
        rise,
        ..still
    }
}
