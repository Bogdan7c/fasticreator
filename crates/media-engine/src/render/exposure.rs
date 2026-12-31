//! Кадр, сложенный из нескольких кадров файла.
//!
//! На замедлении у файла нет картинки для каждого момента: между двумя соседними кадрами одна
//! плавно сменяется другой. На ускорении за один кадр монтажа пролетает несколько кадров
//! файла: их среднее — тот самый смаз, который дала бы камера с длинной выдержкой.
use super::{
    Assembly, FrameRenderer,
    colour::{Picture, Space},
    colour_path::ColourStep,
    fusion::Chain,
    passes::{EMPTY_SLOTS, PassRequest, Passes, Shader, TRANSPARENT, canvas},
    readers::Reading,
    source::SourcePicture,
    steady,
};
use crate::{
    decode::stream::{DecodePath, Footage},
    error::Result,
    steady::Steadied,
    time::MediaTime,
    timeline::Retouch,
    timeline::{MediaSegment, PixelSize},
};
use gpu::{Graph, Image, Load};
use std::path::Path;

/// Больше кадров глаз от настоящего смаза не отличит, а видеопамять они занимают.
const MOST_FRAMES: i64 = 6;
/// Сколько импортированных кадров помнить: все кадры выдержки и ещё один соседний.
pub(super) const REMEMBERED: usize = MOST_FRAMES as usize + 1;
/// Запас поверхностей декодера: кадры этой выдержки и прошлой, которую ещё читает видеокарта.
pub(super) const SPARE_SURFACES: usize = REMEMBERED * 2;
/// Скорость, которую от обычной не отличить: смешивать нечего.
const NORMAL_SPEED: std::ops::RangeInclusive<f64> = 0.99..=1.01;
/// Меньшая доля соседнего кадра — это погрешность времени. Порог намного тоньше ступени цвета:
/// кадры складываются как свет, и сотая доля белого на чёрном уже хорошо видна.
const VISIBLE_SHARE: f64 = 1e-5;

/// Кадр и его доля в смеси всех кадров до него включительно.
pub(super) type Exposed = Vec<(SourcePicture, f32)>;

/// На сколько кадров файла картинка заглядывает дальше показанного: на замедлении он плавно сменяется следующим. По этому числу готовят и маски: что возьмёт рисование, то и должно лежать на
/// плёнке.
pub(crate) const BLENDS_AHEAD: usize = 1;

/// Что за время одного кадра монтажа проходит перед зрителем.
pub(crate) struct Shutter {
    /// Момент исходника в начале кадра.
    pub(crate) opens: MediaTime,
    /// И в его конце; назад — раньше начала.
    pub(super) closes: MediaTime,
    /// Сколько секунд исходника приходится на секунду монтажа.
    speed: f64,
}

impl Shutter {
    pub(crate) fn new(segment: &MediaSegment, offset: MediaTime, frame: MediaTime) -> Self {
        let opens = segment.source_time(offset);
        let closes = segment.source_time(offset.saturating_add(frame));
        let passed = closes.saturating_sub(opens).as_secs_f64();
        Self {
            opens,
            closes,
            speed: passed / frame.as_secs_f64(),
        }
    }

    /// Моменты исходника с долями. `shown` — кадр момента `opens` и начало следующего за ним. Дальше [`BLENDS_AHEAD`] кадров от показанного времени отсюда не уходят.
    pub(crate) fn moments(&self, shown: (MediaTime, MediaTime)) -> Vec<(MediaTime, f32)> {
        let single = vec![(self.opens, 1.0)];
        let spacing = shown.1.saturating_sub(shown.0).ticks();
        if spacing <= 0 || self.speed == 0.0 || NORMAL_SPEED.contains(&self.speed.abs()) {
            return single;
        }
        let passed = self.closes.saturating_sub(self.opens).ticks();
        if passed.abs() < spacing {
            let into = self.opens.saturating_sub(shown.0).ticks();
            let share = into as f64 / spacing as f64;
            if !(VISIBLE_SHARE..=1.0).contains(&share) {
                return single;
            }
            return vec![(self.opens, 1.0), (shown.1, share as f32)];
        }
        let count = (passed.abs() + spacing - 1) / spacing;
        let count = count.clamp(2, MOST_FRAMES);
        (0..count)
            .map(|index| {
                let into = passed * (index * 2 + 1) / (count * 2);
                let at = self.opens.saturating_add(MediaTime::from_ticks(into));
                // Поочерёдное смешивание с такими долями даёт обычное среднее.
                (at, 1.0 / (index + 1) as f32)
            })
            .collect()
    }
}

/// Доли для поочерёдного смешивания, которое даёт картинкам вес `weights`.
pub(super) fn in_turn(pictures: Vec<(SourcePicture, f32)>) -> Exposed {
    let mut sum = 0.0;
    let mut mixed = Exposed::with_capacity(pictures.len());
    for (picture, weight) in pictures {
        sum += weight;
        mixed.push((picture, if sum > 0.0 { weight / sum } else { 1.0 }));
    }
    mixed
}

/// Вес каждой картинки в смеси, которую дают доли `shares`.
fn weights(shares: &[f32]) -> Vec<f32> {
    let mut rest = 1.0;
    let mut weights: Vec<f32> = shares
        .iter()
        .rev()
        .map(|share| {
            let own = rest * share;
            rest *= 1.0 - share;
            own
        })
        .collect();
    weights.reverse();
    // Первая картинка занимает всё, что осталось, какой бы ни была её доля.
    if let Some(first) = weights.first_mut() {
        *first += rest;
    }
    weights
}

impl FrameRenderer {
    /// Кадры файла, из которых складывается картинка. `None` — в файле нет ни одного.
    pub(super) fn exposed_pictures(
        &mut self,
        clip: &[u64],
        file: &Path,
        retouch: &Retouch,
        shutter: &Shutter,
        backward: bool,
    ) -> Result<Option<(Exposed, DecodePath)>> {
        let blended = Reading {
            backward,
            blended: true,
            footage: Footage::Imported,
        };
        let Some(first) = self.clip_pictures(clip, file, retouch, shutter.opens, blended)? else {
            return Ok(None);
        };
        let path = first.decode_path;
        // За последним кадром файла смешивать не с чем.
        let Some(until) = first.until else {
            return Ok(Some((first.pictures, path)));
        };
        let shown = (first.from, until);
        let moments = shutter.moments(shown);
        let parts = weights(&moments.iter().map(|(_, share)| *share).collect::<Vec<_>>());
        let mut pictures = Vec::new();
        for ((at, _), part) in moments.into_iter().zip(parts) {
            if let Some(shown) = self.clip_pictures(clip, file, retouch, at, blended)? {
                // Кадр и сам бывает смесью отретушированного с оригиналом.
                let own = weights(
                    &shown
                        .pictures
                        .iter()
                        .map(|(_, share)| *share)
                        .collect::<Vec<_>>(),
                );
                let taken = shown.pictures.into_iter().zip(own);
                pictures.extend(taken.map(|((picture, _), own)| (picture, own * part)));
            }
        }
        Ok(Some((in_turn(pictures), path)))
    }
}

/// Имя прохода, который складывает кадры.
const BLENDING: &str = "Frame blending";

/// Проявляет кадры и смешивает их в одну картинку размера `size`.
pub(super) fn develop(
    passes: &mut Passes,
    assembly: &mut Assembly<'_>,
    pictures: &[(SourcePicture, f32)],
    steadied: Option<&Steadied>,
    rims: &[Option<SourcePicture>],
    size: PixelSize,
) -> Result<Option<Picture>> {
    let mut mixed: Option<Picture> = None;
    for (place, (picture, share)) in pictures.iter().enumerate() {
        let graph = &mut assembly.graph;
        let rim = rims.get(place).and_then(Option::as_ref);
        let mut lit = |passes: &mut Passes| in_light(passes, graph, picture, steadied, rim, size);
        let Some(before) = mixed else {
            mixed = Some(lit(passes)?);
            continue;
        };
        // Кадры одного клипа проявляют одинаково: в пути цвета хватит первого.
        let next = passes.unnoted(lit)?;
        mixed = Some(Picture {
            image: mix(passes, graph, [before.image, next.image], *share, size)?,
            ..next
        });
    }
    if pictures.len() > 1 {
        passes.note(|| ColourStep::Worked {
            label: BLENDING.to_owned(),
            effect: None,
            takes: Space::Light.into(),
            gives: Space::Light.into(),
        });
    }
    Ok(mixed)
}

/// Один кадр светом: кадры складываются как свет, и смаз выходит такой же, как в камере.
fn in_light(
    passes: &mut Passes,
    graph: &mut Graph,
    picture: &SourcePicture,
    steadied: Option<&Steadied>,
    rim: Option<&SourcePicture>,
    size: PixelSize,
) -> Result<Picture> {
    // Каждый кадр выправлен по-своему, поэтому складываем уже выправленные.
    let mut chain = match steadied {
        Some(steadied) => steady::develop(passes, graph, picture, steadied, rim, size)?,
        None => Chain::from_source(picture.develop(graph, size), size, picture.tone()),
    };
    chain.settle_as(passes, graph, Space::Light)
}

pub(super) fn mix(
    passes: &mut Passes,
    graph: &mut Graph,
    [before, next]: [Image; 2],
    share: f32,
    size: PixelSize,
) -> Result<Image> {
    let target = canvas(graph, size);
    let mut slots = EMPTY_SLOTS;
    slots[0][1] = share;
    passes.add(
        graph,
        PassRequest {
            label: BLENDING,
            shader: Shader::Dissolve,
            target,
            load: Load::Clear(TRANSPARENT),
            first: before,
            second: Some(next),
            slots: &slots,
        },
    )?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        test_support::{seconds, segment, steady},
        timeline::{Pace, PlaybackSpeed},
    };

    /// Кадры файла и проекта — тридцать в секунду, показан кадр номер шестьдесят.
    fn moments(pace: Pace, start: f64) -> Vec<(f64, f32)> {
        let mut source = segment("clip.mp4".into(), start);
        source.pace = pace;
        let shutter = Shutter::new(&source, MediaTime::ZERO, seconds(1.0 / 30.0));
        let shown = (seconds(2.0), seconds(61.0 / 30.0));
        let found = shutter.moments(shown).into_iter();
        found
            .map(|(at, share)| ((at.as_secs_f64() * 30.0 * 100.0).round() / 100.0, share))
            .collect()
    }

    #[test]
    fn slow_motion_turns_one_frame_into_the_next() {
        let slow = Pace::Steady(PlaybackSpeed {
            numerator: 1,
            denominator: 4,
        });
        let quarter = 1.0 / 120.0;
        assert_eq!(moments(slow.clone(), 2.0), [(60.0, 1.0)]);
        let found = moments(slow, 2.0 + quarter);
        assert_eq!(found[0], (60.25, 1.0));
        assert_eq!(found[1].0, 61.0);
        assert!((found[1].1 - 0.25).abs() < 1e-4);
    }

    #[test]
    fn a_fast_clip_averages_every_frame_that_flies_by() {
        assert_eq!(moments(steady(2), 2.0), [(60.5, 1.0), (61.5, 0.5)]);
        assert_eq!(moments(steady(-2), 2.0), [(59.5, 1.0), (58.5, 0.5)]);
        assert_eq!(moments(steady(40), 2.0).len(), MOST_FRAMES as usize);
    }

    #[test]
    fn shares_and_weights_are_two_ways_to_say_the_same() {
        let near = |found: Vec<f32>, wanted: &[f32]| {
            let pairs = found.iter().zip(wanted);
            assert!(
                found.len() == wanted.len() && pairs.clone().all(|(a, b)| (a - b).abs() < 1e-6),
                "{found:?}"
            );
        };
        near(weights(&[1.0, 0.25]), &[0.75, 0.25]);
        near(weights(&[1.0, 0.5, 1.0 / 3.0]), &[1.0 / 3.0; 3]);
        near(weights(&[1.0]), &[1.0]);
    }

    #[test]
    fn normal_speed_and_a_still_frame_stay_sharp() {
        for pace in [1, -1, 0] {
            assert_eq!(moments(steady(pace), 2.0).len(), 1, "{pace}");
        }
    }
}
