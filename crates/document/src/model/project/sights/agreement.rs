//! Для проверок: видит ли клип других там же, где их видят все.
//!
//! Место чужого клипа считают заново внутри каждого взгляда, и ответ обязан быть тем же, что у самого этого клипа. Разойтись они вправе лишь в
//! круге.
use super::{ClipSights, Stage, seeing::Around};
use crate::model::{
    clip_style::ClipStyle,
    knowledge::Knowledge,
    mask::MaskVector,
    project::{Clip, LaidArea, Project},
    ruler::{self, letters_corners},
    time::Time,
};

/// Ближе этого, в точках кадра, места считаются одним: при сильном увеличении числа с плавающей точкой дают заметный остаток.
const SAME: f32 = 0.5;

fn is_near(one: MaskVector, other: MaskVector) -> bool {
    let reach = one.length().max(other.length()).max(1.0);
    one.minus(other).length() <= SAME.max(reach * 1e-3)
}

fn stands_alike(one: &ClipStyle, other: &ClipStyle) -> bool {
    // По двум точкам видно и место, и поворот, и увеличение.
    let points = [MaskVector::ZERO, MaskVector::new(100.0, 40.0)];
    points
        .iter()
        .all(|point| is_near(one.on_frame(*point), other.on_frame(*point)))
}

fn lies_alike(one: Option<LaidArea>, other: Option<LaidArea>) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => {
            let corners = one.corners().into_iter().zip(other.corners());
            corners.into_iter().all(|(one, other)| is_near(one, other))
        }
        (one, other) => one.is_none() && other.is_none(),
    }
}

impl ClipSights {
    /// Сколько чужих клипов стоит в этом взгляде, вместе с теми, кого спрашивали они.
    fn weight(&self) -> usize {
        self.stages_around()
            .map(|stage| 1 + stage.sights.weight())
            .sum()
    }
}

impl Project {
    /// Во сколько чужих клипов приходится заглянуть, чтобы поставить на место клип `clip`.
    pub(crate) fn looks_around_from(&self, clip: &Clip) -> usize {
        self.sights_of(clip.id(), &Knowledge::default()).weight()
    }

    /// Чьё место клип `clip` видит не там, где оно на самом деле. Пусто — все согласны, или во взгляде есть круг.
    pub(crate) fn disagreements_of(&self, clip: &Clip, at: Time) -> Vec<String> {
        let knowledge = Knowledge::default();
        let around = Around::new(self.tracks(), &knowledge);
        let (sights, circles) = self.look_with_circles(around, clip);
        if !circles.is_empty() {
            return Vec::new();
        }
        let mut wrong = Vec::new();
        let own_sights = |stage: &Stage| self.sights_of(stage.clip.id(), &knowledge);
        let held = [&sights.parent].into_iter().chain(&sights.grips).flatten();
        let held = held.filter_map(|view| view.piece_at(at));
        let objects = sights.ends.iter().chain([&sights.carrier]).flatten();
        for stage in held.chain(objects.flat_map(|view| &view.stages)) {
            let real = own_sights(stage);
            let seen = stage.clip.shown_style_at(at, &stage.sights);
            if !stands_alike(&seen, &stage.clip.shown_style_at(at, &real)) {
                wrong.push(format!("{} держится за {}", clip.name(), stage.clip.name()));
            }
        }
        if let Some(stage) = sights.neighbour.as_ref().and_then(|view| view.piece_at(at)) {
            let real = own_sights(stage);
            let (near, other) = (stage.clip.nearest_moment(at), &stage.clip);
            let is_same = if clip.rides_with(other) {
                lies_alike(
                    other.area_in_line(at, &stage.sights),
                    other.area_in_line(at, &real),
                )
            } else {
                let seen = other.shown_style_at(near, &stage.sights);
                stands_alike(&seen, &other.shown_style_at(near, &real))
                    && lies_alike(
                        ruler::drawn_area(other, near, &stage.sights),
                        ruler::drawn_area(other, near, &real),
                    )
            };
            if !is_same {
                wrong.push(format!("{} стоит за {}", clip.name(), other.name()));
            }
        }
        let plate = clip.shown_style_at(at, &sights);
        for title in clip.wrapped_at(at, &sights) {
            let real = self.sights_of(title.clip.id(), &knowledge);
            let shown = title.clip.shown_style_at(title.moment, &real);
            let mut corners = letters_corners(title.clip, title.moment, sights.frame()).into_iter();
            // Плашка и титр стоят в кадре, и титр обязан лежать там, где плашка его меряла.
            if at == title.moment
                && !corners.all(|corner| {
                    is_near(
                        plate.on_frame(title.on_plate(corner)),
                        shown.on_frame(corner),
                    )
                })
            {
                wrong.push(format!("{} облегает {}", clip.name(), title.clip.name()));
            }
        }
        wrong
    }
}
