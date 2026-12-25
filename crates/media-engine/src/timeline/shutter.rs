//! Затвор движущегося слоя: сколько времени слой «снимают» на один кадр.
use super::{Material, MediaSegment, VisualClip, VisualContent};
use crate::time::{MediaRange, MediaTime};

/// Сколько мест слоя помещается в один проход, больше в шейдере нет места.
pub const MOST_SAMPLES: u32 = 128;

/// Как снимать слой, который за время кадра успевает сдвинуться.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerShutter {
    /// Какую часть кадра затвор открыт. Половина — как у кинокамеры, больше единицы — смаз длиннее
    /// самого кадра.
    pub share: f64,
    /// Сколько самое большее мест слоя складывать. Столько нужно лишь очень быстрому движению.
    pub most_samples: u32,
}

impl VisualClip {
    /// Лежит ли в клипе целый монтаж.
    pub(crate) fn is_nested(&self) -> bool {
        matches!(
            &self.content,
            VisualContent::Media(MediaSegment {
                material: Material::Montage(_),
                ..
            })
        )
    }

    /// Пока затвор открыт. Он стоит посередине кадра, поэтому смаз не отстаёт от движения и не
    /// обгоняет его. За край клипа затвор не заглядывает. `None` — смаз выключен.
    ///
    /// `frame` — сколько времени этого монтажа проходит за один показанный кадр.
    pub(crate) fn open_shutter(&self, at: MediaTime, frame: MediaTime) -> Option<MediaRange> {
        let shutter = self.shutter.filter(|_| self.range.contains(at))?;
        let half = (frame.ticks() as f64 * shutter.share.max(0.0) / 2.0).round() as i64;
        let half = MediaTime::from_ticks(half);
        let from = at.saturating_sub(half).max(self.range.start);
        let to = at.saturating_add(half).min(self.range.end);
        (from < to).then(|| MediaRange::new(from, to))
    }
}

impl MediaSegment {
    /// Сколько времени вложенного монтажа проходит за кадр `frame` снаружи: замедленная композиция
    /// смазана слабее, ускоренная — сильнее. На стоп-кадре остаётся смаз обычного хода.
    pub(crate) fn frame_inside(
        &self,
        offset: MediaTime,
        frame: MediaTime,
        usual: MediaTime,
    ) -> MediaTime {
        let [now, next] = [offset, offset.saturating_add(frame)].map(|at| self.source_time(at));
        let passed = MediaTime::from_ticks(next.saturating_sub(now).ticks().abs());
        if passed > MediaTime::ZERO {
            passed
        } else {
            usual
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{
        test_support::{clip, range, seconds, steady},
        timeline::{Material, VisualContent, VisualStyle},
    };

    const FRAME: MediaTime = MediaTime::from_ticks(1_000);

    fn filmed(share: Option<f64>) -> VisualClip {
        let mut clip = clip(1, VisualContent::Missing, VisualStyle::default());
        clip.shutter = share.map(|share| LayerShutter {
            share,
            most_samples: MOST_SAMPLES,
        });
        clip
    }

    #[test]
    fn the_shutter_stands_around_the_frame_and_inside_the_clip() {
        let ticks = MediaTime::from_ticks;
        let clip = filmed(Some(0.5));
        let open = clip.open_shutter(ticks(5_000), FRAME).unwrap();
        assert_eq!((open.start, open.end), (ticks(4_750), ticks(5_250)));
        let first = clip.open_shutter(MediaTime::ZERO, FRAME).unwrap();
        assert_eq!((first.start, first.end), (ticks(0), ticks(250)));
        let last = clip.range.end.saturating_sub(ticks(1));
        assert_eq!(clip.open_shutter(last, FRAME).unwrap().end, clip.range.end);
        // Переход выглядывает за край клипа, но движения там нет.
        assert_eq!(clip.open_shutter(clip.range.end, FRAME), None);
    }

    #[test]
    fn no_shutter_and_a_closed_shutter_are_the_same() {
        for share in [None, Some(0.0), Some(-1.0)] {
            assert_eq!(filmed(share).open_shutter(seconds(1.0), FRAME), None);
        }
    }

    #[test]
    fn a_frame_inside_is_as_long_as_the_time_that_passed_there() {
        let mut segment = MediaSegment::new(Material::File("none".into()), MediaTime::ZERO);
        let usual = MediaTime::from_ticks(777);
        let passed =
            |segment: &MediaSegment| segment.frame_inside(range(0.0, 1.0).end, FRAME, usual);
        assert_eq!(passed(&segment), FRAME);
        segment.pace = steady(-3);
        assert_eq!(passed(&segment), MediaTime::from_ticks(3_000));
        segment.pace = steady(0);
        assert_eq!(passed(&segment), usual);
    }
}
