//! Адрес куска звука: где он стоит, какой длины и какого вида.
use crate::time::SampleRate;
use std::{num::NonZeroU16, ops::Range};

/// Как отсчёты каналов лежат в памяти.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Arrangement {
    /// Каналы одного аудиокадра подряд: так считает микшер.
    #[default]
    Interleaved,
    /// Каждый канал отдельным куском: так принимает кодер.
    Planar,
}

/// Раскладка: сколько каналов и как они лежат. Сами отсчёты — `f32` без предела громкости.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Layout {
    channels: NonZeroU16,
    pub arrangement: Arrangement,
}

impl Layout {
    /// `None` — звука без каналов не бывает.
    pub const fn new(channels: u16, arrangement: Arrangement) -> Option<Self> {
        match NonZeroU16::new(channels) {
            Some(channels) => Some(Self {
                channels,
                arrangement,
            }),
            None => None,
        }
    }

    /// Каналы вперемежку. Ноль каналов считается одним.
    pub const fn interleaved(channels: u16) -> Self {
        Self {
            channels: match NonZeroU16::new(channels) {
                Some(channels) => channels,
                None => NonZeroU16::MIN,
            },
            arrangement: Arrangement::Interleaved,
        }
    }

    pub const fn channels(self) -> usize {
        self.channels.get() as usize
    }

    /// Шаги до следующего аудиокадра и до следующего канала в куске на `room` аудиокадров.
    pub const fn strides(self, room: usize) -> [usize; 2] {
        match self.arrangement {
            Arrangement::Interleaved => [self.channels(), 1],
            Arrangement::Planar => [1, room],
        }
    }
}

/// Куда идёт воспроизведение. Сами блоки всегда считаются вперёд: назад проигрывают готовое.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Direction {
    #[default]
    Forward,
    Backward,
}

/// Поколение транспорта: растёт при прыжке, петле и смене плана. Блок прежнего поколения никто не услышит.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Generation(u64);

impl Generation {
    pub const fn number(self) -> u64 {
        self.0
    }

    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// Кусок звука. Единица длины — аудиокадр: по одному отсчёту на каждый канал.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    /// Первый аудиокадр от начала проекта.
    pub first_frame: i64,
    /// Длина этого блока: у соседних она бывает разной.
    pub frames: u32,
    pub rate: SampleRate,
    pub layout: Layout,
    pub direction: Direction,
    pub generation: Generation,
}

impl Block {
    /// Аудиокадр сразу за блоком: он принадлежит уже следующему.
    pub const fn end(&self) -> i64 {
        self.first_frame + self.frames as i64
    }

    pub const fn places(&self) -> Range<i64> {
        self.first_frame..self.end()
    }

    /// Значений во всех каналах вместе.
    pub const fn samples(&self) -> usize {
        self.frames as usize * self.layout.channels()
    }

    /// Идёт ли блок сразу за `earlier` в том же звучании.
    pub fn continues(&self, earlier: &Self) -> bool {
        self.first_frame == earlier.end()
            && self.generation == earlier.generation
            && self.rate == earlier.rate
            && self.layout == earlier.layout
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(first_frame: i64, frames: u32) -> Block {
        Block {
            first_frame,
            frames,
            rate: SampleRate::new(48_000).unwrap(),
            layout: Layout::new(2, Arrangement::Interleaved).unwrap(),
            direction: Direction::Forward,
            generation: Generation::default(),
        }
    }

    #[test]
    fn a_block_continues_only_its_own_run() {
        let (first, second) = (block(100, 64), block(164, 37));
        assert!(second.continues(&first));
        assert!(!block(165, 64).continues(&first));
        let mut after_seek = second;
        after_seek.generation = after_seek.generation.next();
        assert!(!after_seek.continues(&first));
        assert_eq!((second.end(), second.samples()), (201, 74));
    }

    #[test]
    fn channels_lie_as_the_layout_says() {
        let layout = |arrangement| Layout::new(2, arrangement).unwrap();
        assert_eq!(layout(Arrangement::Interleaved).strides(64), [2, 1]);
        assert_eq!(layout(Arrangement::Planar).strides(64), [1, 64]);
        assert_eq!(Layout::new(0, Arrangement::Planar), None);
    }
}
