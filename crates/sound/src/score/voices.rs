//! Голоса одного узла: кому хватило места и кто звучит в этом блоке.
//!
//! Правило одно для ударов и нот. Разом звучит не больше `most` голосов, сколько назвал узел. Лишний вытесняет самый
//! старый из звучащих, и тот стихает за `fade`. Кого вытеснили на его же первом отсчёте, того не было вовсе. Стихающих
//! тоже не больше `most`: следующий обрывает самого старого из них. Считается это по всей партитуре сразу, поэтому от
//! нарезки на блоки и от места старта не зависит.
use std::{collections::VecDeque, ops::Range};

/// Плавный край: доля громкости меняется за `frames` отсчётов начиная с `from`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Edge {
    pub(super) from: i64,
    pub(super) frames: u32,
}

/// Тот же край относительно блока. Ноль отсчётов — края нет.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ramp {
    pub from: i32,
    pub frames: u32,
}

impl Ramp {
    pub(super) fn of(edge: Option<Edge>, first: i64) -> Self {
        edge.map_or(Self::default(), |edge| Self {
            from: near(edge.from.saturating_sub(first)),
            frames: edge.frames,
        })
    }

    /// Доля пройденного: от нуля до единицы.
    pub(crate) fn passed(self, frame: i32) -> f32 {
        (frame.saturating_sub(self.from) as f32 / self.frames.max(1) as f32).clamp(0.0, 1.0)
    }
}

/// Место рядом с блоком. Кто звучит дольше, чем помещается в 32 бита, звучит и до конца блока. Запас в половину
/// числа нужен шейдеру: он вычитает эти места друг из друга.
pub(super) fn near(offset: i64) -> i32 {
    const FARTHEST: i64 = 1 << 30;
    offset.clamp(-FARTHEST, FARTHEST) as i32
}

/// Удар или нота на своём отсчёте.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Voice<T> {
    pub(super) frame: i64,
    /// Где голос смолк бы сам, если бы место осталось за ним.
    pub(super) own_end: i64,
    /// Отсчёт, с которого голоса уже не слышно.
    pub(super) until: i64,
    /// С какого отсчёта голос стихает, уступив место новому.
    pub(super) displaced: Option<Edge>,
    pub(super) seed: u32,
    pub(super) strength: f32,
    /// Числа, которые голос несёт с собой: в том порядке, в каком их назвал узел.
    pub(super) carried: Box<[u32]>,
    pub(super) own: T,
}

/// Все голоса узла по порядку начала.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Voices<T> {
    list: Vec<Voice<T>>,
    /// Самый поздний конец среди первых `n + 1` голосов: он только растёт, и начало звучащих ищут по нему.
    latest_ends: Vec<i64>,
}

impl<T> Voices<T> {
    /// `list` уже стоит по порядку начала.
    pub(super) fn new(list: Vec<Voice<T>>) -> Self {
        let mut latest = i64::MIN;
        let ends = list.iter().map(|voice| {
            latest = latest.max(voice.until);
            latest
        });
        Self {
            latest_ends: ends.collect(),
            list,
        }
    }

    pub(super) fn all(&self) -> &[Voice<T>] {
        &self.list
    }

    /// Голоса, которые начинаются на этих отсчётах. Вытесненных в тот же миг в списке нет: их убрали при рассадке.
    pub(super) fn began(&self, within: &Range<i64>) -> impl Iterator<Item = &Voice<T>> {
        let from = self
            .list
            .partition_point(|voice| voice.frame < within.start);
        let own = self.list[from..].iter();
        own.take_while(move |voice| voice.frame < within.end)
    }

    /// Голоса, которые слышны на отсчётах `first..first + frames`.
    pub(super) fn sounding(&self, first: i64, frames: u32) -> impl Iterator<Item = &Voice<T>> {
        let end = first + i64::from(frames);
        let begun = self.list.partition_point(|voice| voice.frame < end);
        let from = self.latest_ends.partition_point(|latest| *latest <= first);
        let near = self.list.get(from..begun).unwrap_or_default().iter();
        near.filter(move |voice| voice.until > first)
    }
}

/// Раздаёт места заново: что было решено о голосах раньше, забывается.
pub(super) fn seat<T>(mut voices: Vec<Voice<T>>, most: usize, fade: u32) -> Voices<T> {
    voices.sort_by_key(|voice| voice.frame);
    for voice in &mut voices {
        (voice.until, voice.displaced) = (voice.own_end, None);
    }
    let mut sounding: VecDeque<usize> = VecDeque::with_capacity(most + 1);
    let mut fading: VecDeque<usize> = VecDeque::with_capacity(most + 1);
    for next in 0..voices.len() {
        let now = voices[next].frame;
        sounding.retain(|known| voices[*known].until > now);
        fading.retain(|known| voices[*known].until > now);
        if sounding.len() >= most
            && let Some(oldest) = sounding.pop_front()
        {
            let voice = &mut voices[oldest];
            if voice.frame < now && fade > 0 {
                voice.displaced = Some(Edge {
                    from: now,
                    frames: fade,
                });
                voice.until = voice.until.min(now + i64::from(fade));
                fading.push_back(oldest);
            } else {
                voice.until = now;
            }
            if fading.len() > most
                && let Some(oldest) = fading.pop_front()
            {
                voices[oldest].until = now;
            }
        }
        sounding.push_back(next);
    }
    voices.retain(|voice| voice.until > voice.frame);
    Voices::new(voices)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voices(spans: &[(i64, i64)]) -> Vec<Voice<()>> {
        let voices = spans.iter().map(|(frame, until)| Voice {
            frame: *frame,
            own_end: *until,
            until: *until,
            displaced: None,
            seed: 0,
            strength: 1.0,
            carried: Box::default(),
            own: (),
        });
        voices.collect()
    }

    fn ends(seated: &Voices<()>) -> Vec<(i64, i64)> {
        let all = seated.all().iter();
        all.map(|voice| (voice.frame, voice.until)).collect()
    }

    /// Долгий голос не теряет места оттого, что рядом успели прозвучать и стихнуть многие короткие.
    #[test]
    fn a_long_voice_outlives_short_neighbours_and_yields_only_to_a_crowd() {
        let long = (0, 100_000);
        let short = (1..50).map(|number| (number * 100, number * 100 + 90));
        let spans: Vec<_> = std::iter::once(long).chain(short).collect();
        assert_eq!(ends(&seat(voices(&spans), 2, 10))[0], long);
        let crowd = [long, (100, 5000), (200, 5000), (300, 5000)];
        let seated = seat(voices(&crowd), 2, 10);
        assert_eq!(
            ends(&seated),
            [(0, 210), (100, 310), (200, 5000), (300, 5000)]
        );
        let fades: Vec<_> = seated.all().iter().map(|voice| voice.displaced).collect();
        let edge = |from| Some(Edge { from, frames: 10 });
        assert_eq!(fades, [edge(200), edge(300), None, None]);
    }

    /// Сколько бы голосов ни вступало подряд, разом слышно не больше двух мест на каждое объявленное.
    #[test]
    fn a_hail_never_takes_more_than_twice_the_seats() {
        let hail: Vec<_> = (0..1000).map(|frame| (frame, frame + 500)).collect();
        for fade in [0, 7, 100] {
            let seated = seat(voices(&hail), 4, fade);
            let most = (0..1600).map(|frame| seated.sounding(frame, 1).count());
            let most = most.max().unwrap();
            assert_eq!(most, if fade == 0 { 4 } else { 8 }, "{fade}");
        }
    }

    #[test]
    fn the_sounding_are_found_behind_one_that_lasts() {
        let seated = seat(voices(&[(0, 1000), (10, 20), (30, 40), (50, 60)]), 8, 5);
        let heard = |first, frames| -> Vec<i64> {
            let heard = seated.sounding(first, frames);
            heard.map(|voice| voice.frame).collect()
        };
        assert_eq!(heard(0, 1), [0]);
        assert_eq!(heard(35, 10), [0, 30]);
        assert_eq!(heard(35, 16), [0, 30, 50]);
        assert_eq!(heard(1000, 10), [] as [i64; 0]);
    }
}
