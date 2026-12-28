//! Музыка проекта: темп, размер и лад.
//!
//! Они у проекта, а не у сетки нот: по одному темпу идут все инструменты, а лад подсказывает ноты каждому. Сегодня в окне
//! темп и размер одни на всю песню, но хранится карта: в ней бывает сколько угодно перемен.
use crate::model::{
    difference::Property,
    inherit::{Inherit, Way, pick},
    wanted::Wanted,
    weight::Weight,
};
use sound::{Beat, Meter, Tempo, TempoMap};

/// Темп в четвертях в минуту, как его набрал человек.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bpm {
    typed: f64,
    /// То же число длиной четверти: по ней считают без потерь.
    tempo: Tempo,
}

impl Bpm {
    pub const SLOWEST: f64 = Tempo::SLOWEST;
    pub const FASTEST: f64 = Tempo::FASTEST;

    /// `None` — такой музыки не бывает.
    pub fn new(bpm: f64) -> Option<Self> {
        Tempo::from_bpm(bpm).map(|tempo| Self { typed: bpm, tempo })
    }

    pub const fn value(self) -> f64 {
        self.typed
    }
}

/// С этой доли песни идёт такой темп.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoMark {
    pub from: Beat,
    pub bpm: Bpm,
}

/// С этого такта действует такой размер.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeterMark {
    pub bar: i64,
    pub meter: Meter,
}

/// Полутонов в октаве.
pub const SEMITONES: u8 = 12;

/// Какие из двенадцати нот входят в лад, считая от тоники.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Scale(u16);

/// Готовый лад. Человек вправе собрать и свой.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadyScale {
    pub id: &'static str,
    pub label: &'static str,
    pub scale: Scale,
}

impl Scale {
    const EVERY: u16 = (1 << SEMITONES) - 1;
    /// Без тоники и верхних двенадцати разрядов лада нет.
    const TONIC: u16 = 1;

    /// Все двенадцать нот.
    pub const ALL_NOTES: Self = Self(Self::EVERY);

    const fn of<const COUNT: usize>(steps: [u8; COUNT]) -> Self {
        let mut mask = Self::TONIC;
        let mut index = 0;
        while index < COUNT {
            mask |= 1 << steps[index];
            index += 1;
        }
        Self(mask)
    }

    /// Готовые лады, простые первыми: в них из пяти нот две соседние почти всегда звучат вместе хорошо.
    pub const READY: [ReadyScale; 8] = [
        ReadyScale {
            id: "calm_minor",
            label: "Calm minor",
            scale: Self::of([3, 5, 7, 10]),
        },
        ReadyScale {
            id: "calm_major",
            label: "Calm major",
            scale: Self::of([2, 4, 7, 9]),
        },
        ReadyScale {
            id: "minor",
            label: "Minor",
            scale: Self::of([2, 3, 5, 7, 8, 10]),
        },
        ReadyScale {
            id: "major",
            label: "Major",
            scale: Self::of([2, 4, 5, 7, 9, 11]),
        },
        ReadyScale {
            id: "dark_minor",
            label: "Dark minor",
            scale: Self::of([1, 3, 5, 7, 8, 10]),
        },
        ReadyScale {
            id: "bright_minor",
            label: "Bright minor",
            scale: Self::of([2, 3, 5, 7, 9, 10]),
        },
        ReadyScale {
            id: "dreamy",
            label: "Dreamy",
            scale: Self::of([2, 4, 6, 7, 9, 11]),
        },
        ReadyScale {
            id: "blues",
            label: "Blues",
            scale: Self::of([3, 5, 6, 7, 10]),
        },
    ];

    /// Лад из ступеней от 0 до 11. Тоника входит всегда. `None` — такой ступени не бывает.
    pub fn from_steps(steps: impl IntoIterator<Item = u8>) -> Option<Self> {
        let mut mask = Self::TONIC;
        for step in steps {
            if step >= SEMITONES {
                return None;
            }
            mask |= 1 << step;
        }
        Some(Self(mask))
    }

    pub fn named(id: &str) -> Option<Self> {
        let mut ready = Self::READY.into_iter();
        ready.find(|ready| ready.id == id).map(|ready| ready.scale)
    }

    /// Готовый лад с этими ступенями. `None` — лад свой.
    pub fn ready(self) -> Option<ReadyScale> {
        Self::READY.into_iter().find(|ready| ready.scale == self)
    }

    pub fn steps(self) -> impl Iterator<Item = u8> {
        (0..SEMITONES).filter(move |step| self.0 & (1 << step) != 0)
    }
}

/// Лад вместе с нотой, от которой он идёт.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    tonic: u8,
    pub scale: Scale,
}

impl Key {
    /// `tonic` — полутонов от до. `None` — их всего двенадцать.
    pub fn new(tonic: u8, scale: Scale) -> Option<Self> {
        (tonic < SEMITONES).then_some(Self { tonic, scale })
    }

    pub const fn tonic(self) -> u8 {
        self.tonic
    }

    /// Входит ли в лад нота этой высоты. Доли полутона относят к ближайшей ноте.
    pub fn holds(self, pitch: f32) -> bool {
        let step = (pitch.round() as i64 - i64::from(self.tonic)).rem_euclid(SEMITONES.into());
        self.scale.steps().any(|known| i64::from(known) == step)
    }

    /// Тоника в средней октаве: с неё начинают, когда высоту никто не назвал.
    pub fn middle_tonic(self) -> f32 {
        const MIDDLE_C: f32 = 60.0;
        MIDDLE_C + f32::from(self.tonic)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Music {
    /// Первая перемена стоит в начале песни.
    tempos: Vec<TempoMark>,
    meters: Vec<MeterMark>,
    pub key: Key,
}

/// Темп, с которого начинает новый проект: его первым называет любая программа, и он ложится на секунды.
const USUAL_BPM: f64 = 120.0;

impl Default for Music {
    #[expect(clippy::expect_used, reason = "обычный темп проверен тестом")]
    fn default() -> Self {
        Self {
            tempos: vec![TempoMark {
                from: Beat::ZERO,
                bpm: Bpm::new(USUAL_BPM).expect("обычный темп годится"),
            }],
            meters: vec![MeterMark {
                bar: 0,
                meter: Meter::COMMON,
            }],
            key: Key {
                tonic: 0,
                scale: Scale::READY[0].scale,
            },
        }
    }
}

impl Music {
    /// Музыка из файла. `None` — перемены идут не по порядку или первой нет.
    pub fn restored(tempos: Vec<TempoMark>, meters: Vec<MeterMark>, key: Key) -> Option<Self> {
        let starts_well = tempos.first().is_some_and(|mark| mark.from == Beat::ZERO)
            && meters.first().is_some_and(|mark| mark.bar == 0);
        let is_ordered = tempos.windows(2).all(|pair| pair[0].from < pair[1].from)
            && meters.windows(2).all(|pair| pair[0].bar < pair[1].bar);
        (starts_well && is_ordered).then_some(Self {
            tempos,
            meters,
            key,
        })
    }

    pub fn tempos(&self) -> &[TempoMark] {
        &self.tempos
    }

    pub fn meters(&self) -> &[MeterMark] {
        &self.meters
    }

    /// Темп начала песни.
    pub fn bpm(&self) -> Bpm {
        self.tempos[0].bpm
    }

    /// Размер начала песни.
    pub fn meter(&self) -> Meter {
        self.meters[0].meter
    }

    /// Один темп на всю песню.
    pub(in crate::model) fn set_bpm(&mut self, bpm: Bpm) {
        self.tempos = vec![TempoMark {
            from: Beat::ZERO,
            bpm,
        }];
    }

    /// Один размер на всю песню.
    pub(in crate::model) fn set_meter(&mut self, meter: Meter) {
        self.meters = vec![MeterMark { bar: 0, meter }];
    }

    /// Карта для движка и сетки: доли такта в моменты и обратно.
    pub fn map(&self) -> TempoMap {
        let mut map = TempoMap::steady(self.bpm().tempo, self.meter());
        // Порядок перемен проверен, когда их принимали, и отказать карте не в чем.
        for mark in &self.tempos[1..] {
            if let Ok(longer) = map.clone().with_tempo(mark.from, mark.bpm.tempo) {
                map = longer;
            }
        }
        for mark in &self.meters[1..] {
            if let Ok(longer) = map.clone().with_meter(mark.bar, mark.meter) {
                map = longer;
            }
        }
        map
    }

    pub(in crate::model) fn changed_since(&self, before: &Self) -> Vec<Property> {
        let fields = [
            (self.tempos != before.tempos).then_some(TEMPO),
            (self.meters != before.meters).then_some(METER),
            (self.key != before.key).then_some(KEY),
        ];
        fields.into_iter().flatten().map(Property::Field).collect()
    }

    /// Берёт у `now` выбранное: темп, размер или лад.
    pub(in crate::model) fn take(&mut self, now: &Self, wanted: Wanted<'_>) {
        wanted.put(TEMPO, &mut self.tempos, &now.tempos);
        wanted.put(METER, &mut self.meters, &now.meters);
        wanted.put(KEY, &mut self.key, &now.key);
    }
}

/// Имена, под которыми музыка меняется у проекта.
pub(in crate::model) const TEMPO: &str = "tempo";
pub(in crate::model) const METER: &str = "meter";
pub(in crate::model) const KEY: &str = "key";

impl Inherit for Music {
    fn inherited(&self, then: &Self, now: &Self, _: Way) -> Self {
        Self {
            tempos: pick(&self.tempos, &then.tempos, &now.tempos),
            meters: pick(&self.meters, &then.meters, &now.meters),
            key: pick(&self.key, &then.key, &now.key),
        }
    }
}

impl Weight for Music {
    fn heap(&self) -> usize {
        size_of_val(&*self.tempos) + size_of_val(&*self.meters)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ready_scales_are_all_different_and_known_by_their_steps() {
        let known: HashSet<_> = Scale::READY.iter().map(|ready| ready.scale).collect();
        assert_eq!(known.len(), Scale::READY.len());
        for ready in Scale::READY {
            assert_eq!(Scale::named(ready.id), Some(ready.scale));
            assert_eq!(ready.scale.ready(), Some(ready));
            let again = Scale::from_steps(ready.scale.steps()).unwrap();
            assert_eq!(again, ready.scale);
        }
        let own = Scale::from_steps([0, 1, 2]).unwrap();
        assert_eq!(own.ready(), None);
        assert_eq!(Scale::from_steps([12]), None);
    }

    #[test]
    fn a_key_knows_its_notes_in_every_octave() {
        // До, ми-бемоль, фа, соль, си-бемоль: ровно строки сетки на макете.
        let key = Music::default().key;
        let rows: Vec<i32> = (60..72).filter(|pitch| key.holds(*pitch as f32)).collect();
        assert_eq!(rows, [60, 63, 65, 67, 70]);
        let from_a = Key::new(9, Scale::named("major").unwrap()).unwrap();
        assert!(from_a.holds(69.0) && from_a.holds(61.2) && !from_a.holds(60.0));
        assert!(from_a.holds(-3.0));
        assert_eq!(Key::new(12, Scale::ALL_NOTES), None);
    }

    #[test]
    fn a_map_of_several_tempos_is_kept_and_played() {
        let mark = |quarter, bpm| TempoMark {
            from: Beat::new(quarter, 0, 1),
            bpm: Bpm::new(bpm).unwrap(),
        };
        let meters = vec![MeterMark {
            bar: 0,
            meter: Meter::COMMON,
        }];
        let key = Music::default().key;
        let restored = |tempos| Music::restored(tempos, meters.clone(), key);
        let music = restored(vec![mark(0, 60.0), mark(4, 120.0)]).unwrap();
        let ends = music.map().time_of(Beat::new(6, 0, 1));
        assert_eq!(ends.ticks(), 5 * sound::TICKS_PER_SECOND);
        assert_eq!(restored(vec![mark(4, 60.0)]), None);
        assert_eq!(restored(vec![mark(0, 60.0), mark(0, 90.0)]), None);
        assert_eq!(Bpm::new(0.0), None);
    }
}
