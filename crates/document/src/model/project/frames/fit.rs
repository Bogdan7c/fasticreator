//! Как монтаж встаёт в другой кадр, пока его не поправили руками.
//!
//! - Съёмка, которая закрывала основной кадр, закрывает и новый.
//! - Титры, плашки и картинки поверх неё держат тот же размер и своё место: у края, посередине или между.
//! - Клипы, которые стоят друг за друга, переезжают вместе: одно умножение и один сдвиг на всех.
use super::super::{Clip, ClipContent, LaidArea, Project};
use crate::model::{
    frame_place::{Fit, PlacePart, Refit},
    ids::ClipId,
    knowledge::Knowledge,
    mask::MaskVector,
    ruler,
    settings::FrameSize,
    shape::LineEnd,
    text::TextKind,
    time::Time,
};
use property::Id;
use std::collections::BTreeMap;

/// Насколько картинка может не дотянуться до края, чтобы всё ещё считаться картинкой на весь кадр. Доля
/// стороны.
const NEAR_EDGE: f32 = 0.01;
/// Просветы по сторонам отличаются меньше этой доли кадра — вещь стоит посередине.
const NEAR_MIDDLE: f32 = 0.1;
/// Ближе этой доли кадра к краю вещь держится за край. Дальше она стоит на той же доле кадра.
const BY_THE_EDGE: f32 = 0.25;
/// Конец линии касается вещи, если до неё не дальше этой доли меньшей стороны кадра.
const TOUCHING: f32 = 0.03;
/// Отступ от края у вещи, которую к этому краю прижали руками. Доля меньшей стороны кадра.
const USUAL_MARGIN: f32 = 0.05;

/// Кадр, в который вещи встают, и свободное место в нём.
pub(super) struct Target<'a> {
    /// Тот же монтаж, но уже в новом кадре. Места клипов в нём ещё прежние.
    pub(super) project: &'a Project,
    /// Место, не закрытое площадкой.
    pub(super) free: LaidArea,
}

/// Кадр как прямоугольник вокруг своей середины.
pub(super) fn whole(frame: FrameSize) -> LaidArea {
    LaidArea {
        center: MaskVector::ZERO,
        size: MaskVector::new(frame.width() as f32, frame.height() as f32),
    }
}

/// Клипы, которые едут вместе: родитель с детьми, ряд, плашка с её текстом. Первым стоит тот, от кого
/// зависят остальные.
pub(super) fn bundles(project: &Project) -> Vec<Vec<ClipId>> {
    let clips: Vec<&Clip> = project
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .filter(|clip| clip.has_place())
        .collect();
    let numbers: BTreeMap<ClipId, usize> = clips
        .iter()
        .enumerate()
        .map(|(number, clip)| (clip.id(), number))
        .collect();
    let mut heads: Vec<usize> = (0..clips.len()).collect();
    fn head(heads: &[usize], mut number: usize) -> usize {
        while heads[number] != number {
            number = heads[number];
        }
        number
    }
    let mut leans = vec![false; clips.len()];
    for (number, clip) in clips.iter().enumerate() {
        let parents = clip.belonging().into_iter().flat_map(|own| &own.pieces);
        let neighbours = clip.beside().into_iter().flat_map(|own| &own.pieces);
        let wrapped = clip.shape().into_iter().flat_map(|shape| shape.wraps());
        for other in parents.chain(neighbours).chain(wrapped.flatten()) {
            let Some(other) = numbers.get(other) else {
                continue;
            };
            leans[number] = true;
            let (own, other) = (head(&heads, number), head(&heads, *other));
            heads[own] = other;
        }
    }
    let mut found: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for number in 0..clips.len() {
        found.entry(head(&heads, number)).or_default().push(number);
    }
    found
        .into_values()
        .map(|mut bundle| {
            bundle.sort_by_key(|number| leans[*number]);
            bundle.into_iter().map(|it| clips[it].id()).collect()
        })
        .collect()
}

/// Какие поправки формата учесть.
#[derive(Clone, Copy)]
pub(super) enum Care {
    /// Никаких: клип встаёт, как обычно.
    Usual,
    /// Как человек велел стоять клипу.
    Fit(Id),
    /// И размер, который он поставил руками: место считается уже с ним.
    FitAndSize(Id),
}

impl Care {
    const fn format(self) -> Option<Id> {
        match self {
            Self::Usual => None,
            Self::Fit(format) | Self::FitAndSize(format) => Some(format),
        }
    }
}

/// Переезд связки `clips` из кадра `from` в кадр `target`.
pub(super) fn refit(
    from: &Project,
    clips: &[ClipId],
    target: &Target<'_>,
    care: Care,
    knowledge: &Knowledge,
) -> Refit {
    let members: Vec<&Clip> = clips.iter().filter_map(|id| from.clip(*id)).collect();
    let Some(first) = members.first() else {
        return Refit::NONE;
    };
    let (old, new) = (
        from.settings().frame_size(),
        target.project.settings().frame_size(),
    );
    let shorter = |frame: FrameSize| frame.width().min(frame.height()) as f32;
    // Графика со своим кадром в новом кадре уже выросла сама: она в него вписана.
    let laid = |project: &Project| {
        let inside = only(&members).and_then(Clip::compound);
        inside.map_or(1.0, |inside| project.growth_of(inside))
    };
    let grown = laid(target.project) / laid(from);
    let usual = shorter(new) / shorter(old) / grown;
    if let Some(refit) = carried(&members, usual) {
        return refit;
    }
    let own_places = members
        .iter()
        .filter_map(|clip| clip.frames().own(care.format()?));
    let fit = own_places
        .clone()
        .map(|own| own.fit)
        .find(|fit| *fit != Fit::Auto)
        .unwrap_or_default();
    let resized = match members.as_slice() {
        [_] if matches!(care, Care::FitAndSize(_)) => own_places
            .into_iter()
            .find(|own| own.has(PlacePart::Size))
            .map(|own| own.place().style.scale / first.style().scale)
            .filter(|growth| growth.is_finite() && *growth > 0.0),
        _ => None,
    };

    let at = middle_of(first);
    let measured = |project: &Project| {
        let end = only(&members).and_then(|clip| free_end(clip, at));
        // Карточку с фото меряют ею самой, а не пустым кадром вокруг неё.
        let inside = only(&members).and_then(|clip| {
            ruler::content_on_frame(project, project.clip(clip.id())?, at, knowledge)
        });
        end.or(inside)
            .or_else(|| ruler::area_on_frame(project, clips, at, knowledge))
    };
    let (Some(was), Some(now)) = (measured(from), measured(target.project)) else {
        return Refit {
            growth: resized.unwrap_or(usual),
            shift: MaskVector::ZERO,
        };
    };
    let frames = [old, new].map(whole);
    let seen = seen_in(was, frames[0]);
    let is_footage = members.len() == 1 && fills(from, first, seen, frames[0]);
    if matches!(fit, Fit::Fill | Fit::Whole) || (fit == Fit::Auto && is_footage) {
        // Съёмку меряют тем, что от неё было видно, остальное — целиком.
        let area = if is_footage {
            LaidArea {
                center: seen.center.times(grown),
                size: seen.size.times(grown),
            }
        } else {
            now
        };
        let (x, y) = (
            frames[1].size.x / area.size.x.max(1.0),
            frames[1].size.y / area.size.y.max(1.0),
        );
        let growth = if fit == Fit::Whole {
            x.min(y)
        } else {
            x.max(y)
        };
        let growth = resized.unwrap_or(growth);
        return Refit {
            growth,
            shift: area.center.times(-growth),
        };
    }

    let growth = resized.unwrap_or_else(|| {
        // Вещь, которая стояла с отступом, не прижимается к краю, а шедшая от края до края так и идёт.
        let room = |axis: Axis| {
            let (was, old) = (axis.of(was), axis.of(frames[0]));
            let margin = shorter(new) * USUAL_MARGIN;
            let gaps = [was.start() - old.start(), old.end() - was.end()];
            let kept: f32 = gaps
                .map(|gap| (gap * usual * grown).clamp(0.0, margin))
                .iter()
                .sum();
            (axis.of(target.free).size - kept) / axis.of(now).size.max(1.0)
        };
        let mut room = [room(Axis::Across), room(Axis::Down)];
        if let Some(widest) = widest_caption(first, new) {
            // Все субтитры одного размера, какой бы длины ни была строка.
            room = [target.free.size.x / widest, f32::INFINITY];
        }
        usual.min(room[0]).min(room[1])
    });
    let spot = match fit {
        Fit::Hold(spot) => spot.sides().map(Some),
        _ => [None, None],
    };
    let shift = [Axis::Across, Axis::Down].map(|axis| {
        let stand = Stand {
            was: axis.of(was),
            size: axis.of(now).size * growth,
            old: axis.of(frames[0]).size,
            new: axis.of(frames[1]).size,
            free: axis.of(target.free),
            growth: growth * grown,
            margin: shorter(new) * USUAL_MARGIN,
        };
        stand.middle(spot[axis as usize]) - axis.of(now).middle * growth
    });
    Refit {
        growth,
        shift: MaskVector::new(shift[0], shift[1]),
    }
}

/// Монтаж `parcel`, вставший в кадр открытого монтажа `home` по тем же правилам, что и в другой формат.
pub(in crate::model::project) fn land_in(
    parcel: &Project,
    home: &Project,
    knowledge: &Knowledge,
) -> Project {
    let settings = home.settings();
    let mut moved = parcel.clone();
    let inside: Vec<_> = parcel.compounds().iter().map(|entry| entry.id()).collect();
    for compound in inside {
        moved.set_frame_inside(compound, parcel.frame_inside(compound));
    }
    moved.settings = settings;
    let mut landed = moved.clone();
    let target = Target {
        project: &moved,
        free: whole(settings.frame_size()),
    };
    for bundle in bundles(parcel) {
        let refit = refit(parcel, &bundle, &target, Care::Usual, knowledge);
        let clips = landed
            .tracks_mut()
            .iter_mut()
            .flat_map(|track| &mut track.clips);
        for clip in clips.filter(|clip| bundle.contains(&clip.id)) {
            let place = refit.place(&clip.placement());
            clip.stand(&place);
        }
    }
    landed
}

/// Клип, который едет за предметом: место ему даёт предмет, а он в новом кадре уже стоит где надо.
fn carried(members: &[&Clip], usual: f32) -> Option<Refit> {
    let follow = members.iter().find_map(|clip| clip.follow())?;
    if follow.surface || follow.size {
        return Some(Refit::NONE);
    }
    // Откуда отсчитан отступ от предмета, переезжает вместе с местом.
    follow.position.then_some(Refit {
        growth: usual,
        shift: MaskVector::ZERO,
    })
}

/// Свободный конец линии, у которой за предметом едет только второй. Место в кадре у такой линии одно — это
/// он. `None` — это не такая линия.
fn free_end(clip: &Clip, at: Time) -> Option<LaidArea> {
    let shape = clip.shape()?;
    let mut free = LineEnd::BOTH
        .into_iter()
        .filter(|end| shape.tie(*end).is_none());
    let (Some(end), None) = (free.next(), free.next()) else {
        return None;
    };
    let place = shape.end_at(end, clip.local_time(at));
    Some(LaidArea {
        center: clip.evaluated_style_at(at).on_frame(place),
        size: MaskVector::ZERO,
    })
}

/// Единственный клип связки.
fn only<'a>(members: &[&'a Clip]) -> Option<&'a Clip> {
    match members {
        [single] => Some(single),
        _ => None,
    }
}

/// Свободный конец линии, которая ни с кем не связана: где он в кадре и когда. `None` — это не такая связка.
pub(super) fn free_line_end(project: &Project, bundle: &[ClipId]) -> Option<(MaskVector, Time)> {
    let [line] = bundle else {
        return None;
    };
    let clip = project.clip(*line)?;
    let at = middle_of(clip);
    Some((free_end(clip, at)?.center, at))
}

/// Вещь, которой касается конец линии: самая маленькая из тех, что стоят в этом месте. Съёмка на весь кадр не
/// в счёт — на ней стоит всё.
pub(super) fn touched(
    project: &Project,
    bundles: &[Vec<ClipId>],
    (end, at): (MaskVector, Time),
    knowledge: &Knowledge,
) -> Option<ClipId> {
    let frame = whole(project.settings().frame_size());
    let reach = frame.size.x.min(frame.size.y) * TOUCHING;
    let mut found: Option<(f32, ClipId)> = None;
    for bundle in bundles {
        let Some(first) = bundle.first().and_then(|id| project.clip(*id)) else {
            continue;
        };
        if !first.timeline().contains(at) || free_line_end(project, bundle).is_some() {
            continue;
        }
        let Some(area) = ruler::area_on_frame(project, bundle, at, knowledge) else {
            continue;
        };
        let away = end.minus(area.center);
        let is_near =
            away.x.abs() <= area.size.x / 2.0 + reach && away.y.abs() <= area.size.y / 2.0 + reach;
        let is_whole = fills(project, first, seen_in(area, frame), frame);
        let space = area.size.x * area.size.y;
        if is_near && !is_whole && found.is_none_or(|(least, _)| space < least) {
            found = Some((space, first.id()));
        }
    }
    found.map(|(_, clip)| clip)
}

/// Клип меряют посередине: появление и уход к этому времени закончены.
fn middle_of(clip: &Clip) -> Time {
    Time::from_ticks(clip.start().ticks() + clip.duration().ticks() / 2)
}

/// Ширина самой длинной строки субтитра. `None` — это не субтитр.
fn widest_caption(clip: &Clip, frame: FrameSize) -> Option<f32> {
    let text = clip.text_presentation()?;
    let is_caption = matches!(text.kind(), TextKind::Subtitle { .. });
    is_caption.then(|| frame.width() as f32 * text.style().room.longest / 100.0)
}

fn seen_in(area: LaidArea, frame: LaidArea) -> LaidArea {
    let [x, y] = [Axis::Across, Axis::Down].map(|axis| {
        let (area, frame) = (axis.of(area), axis.of(frame));
        let start = area.start().max(frame.start());
        let end = area.end().min(frame.end()).max(start);
        Part {
            middle: (start + end) / 2.0,
            size: end - start,
        }
    });
    LaidArea {
        center: MaskVector::new(x.middle, y.middle),
        size: MaskVector::new(x.size, y.size),
    }
}

/// Съёмка ли это на весь кадр: она тянется от края до края хотя бы по одной стороне и стоит посередине
/// другой.
fn fills(project: &Project, clip: &Clip, seen: LaidArea, frame: LaidArea) -> bool {
    let is_picture = match clip.content() {
        ClipContent::Media(_)
        | ClipContent::Shape(_)
        | ClipContent::Simulation(_)
        | ClipContent::Matter => true,
        ClipContent::Compound(compound) => !project.is_graphic(*compound),
        ClipContent::Text { .. }
        | ClipContent::Adjustment
        | ClipContent::Group { .. }
        | ClipContent::Instrument(_)
        | ClipContent::Force => false,
    };
    let axes = [Axis::Across, Axis::Down].map(|axis| (axis.of(seen), axis.of(frame)));
    let reaches = |(seen, frame): (Part, Part)| seen.size >= frame.size * (1.0 - NEAR_EDGE);
    let is_centered = |(seen, frame): (Part, Part)| (seen.middle).abs() <= frame.size * NEAR_EDGE;
    is_picture && axes.into_iter().any(reaches) && axes.into_iter().all(is_centered)
}

#[derive(Clone, Copy)]
enum Axis {
    Across,
    Down,
}

impl Axis {
    const fn of(self, area: LaidArea) -> Part {
        match self {
            Self::Across => Part {
                middle: area.center.x,
                size: area.size.x,
            },
            Self::Down => Part {
                middle: area.center.y,
                size: area.size.y,
            },
        }
    }
}

/// Отрезок по одной стороне.
#[derive(Clone, Copy)]
struct Part {
    middle: f32,
    size: f32,
}

impl Part {
    fn start(self) -> f32 {
        self.middle - self.size / 2.0
    }

    fn end(self) -> f32 {
        self.middle + self.size / 2.0
    }
}

/// Одна сторона вещи, которой ищут место в новом кадре.
struct Stand {
    was: Part,
    /// Размер в новом кадре.
    size: f32,
    /// Стороны прежнего и нового кадра.
    old: f32,
    new: f32,
    free: Part,
    growth: f32,
    margin: f32,
}

impl Stand {
    /// Где встанет середина. `side` — сторона, к которой прижали руками: −1, 0 или 1.
    fn middle(&self, side: Option<i8>) -> f32 {
        let gaps = [
            self.was.start() + self.old / 2.0,
            self.old / 2.0 - self.was.end(),
        ];
        let is_near = |gap: f32| gap < self.old * BY_THE_EDGE;
        let wanted = match side {
            Some(0) => return self.free.middle,
            Some(side) if side < 0 => self.by_start(gaps[0], is_near(gaps[0])),
            Some(_) => self.by_end(gaps[1], is_near(gaps[1])),
            None if (gaps[0] - gaps[1]).abs() < self.old * NEAR_MIDDLE => {
                self.was.middle * self.growth
            }
            None if gaps[0] < gaps[1] && is_near(gaps[0]) => self.by_start(gaps[0], true),
            None if gaps[1] < gaps[0] && is_near(gaps[1]) => self.by_end(gaps[1], true),
            None => self.was.middle * self.new / self.old,
        };
        self.within(wanted)
    }

    fn gap(&self, gap: f32, is_near: bool) -> f32 {
        if is_near {
            gap * self.growth
        } else {
            self.margin
        }
    }

    fn by_start(&self, gap: f32, is_near: bool) -> f32 {
        let edge = self.gap(gap, is_near) - self.new / 2.0;
        // Отрицательный просвет — вещь нарочно уходит за край.
        let edge = if gap < 0.0 {
            edge
        } else {
            edge.max(self.free.start())
        };
        edge + self.size / 2.0
    }

    fn by_end(&self, gap: f32, is_near: bool) -> f32 {
        let edge = self.new / 2.0 - self.gap(gap, is_near);
        let edge = if gap < 0.0 {
            edge
        } else {
            edge.min(self.free.end())
        };
        edge - self.size / 2.0
    }

    /// Вещь, которая целиком была в кадре, остаётся на свободном месте, если помещается.
    fn within(&self, middle: f32) -> f32 {
        let was_inside =
            self.was.start() >= -self.old / 2.0 - 1.0 && self.was.end() <= self.old / 2.0 + 1.0;
        let spare = (self.free.size - self.size) / 2.0;
        if !was_inside || spare < 0.0 {
            return middle;
        }
        middle.clamp(self.free.middle - spare, self.free.middle + spare)
    }
}
