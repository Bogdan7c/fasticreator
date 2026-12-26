//! Движения клипа в файле проекта и в сохранённых видах титров.
use super::numbers::Number;
use super::{
    effects::{Shelf, effect_kind_file, effect_kind_of},
    error::LoadError,
    keyframes::{EasingFile, easing_file, easing_of},
    schema::{EffectKindFile, is_default},
    text::{finite, named_in_file},
};
use crate::model::{
    ear::{Ear, EarParameter, EarSource, Hears},
    ids::{MotionId, TrackId},
    motion::{
        ClipMotions, Cycle, CycleKind, DrawStyle, Edge, Edges, Leaves, Motion, MotionKind,
        MoveOrder, Movement, Pose, Subject, TextUnit, Travel,
    },
    time::Time,
};
use effect_catalog::Role;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MotionFile {
    pub id: Number,
    #[serde(default, skip_serializing_if = "is_default")]
    pub disabled: bool,
    /// Сколько движение шло до начала клипа.
    #[serde(default, skip_serializing_if = "is_default")]
    pub begun_ticks: i64,
    #[serde(flatten)]
    pub kind: MotionKindFile,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MotionKindFile {
    Move {
        edge: EdgeFile,
        pose: PoseFile,
        unit: TextUnitFile,
        order: MoveOrderFile,
        duration_ticks: i64,
        overlap: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        easing: Option<EasingFile>,
        /// Как рисуются линии. Нет — как обычно.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        draw: Option<DrawFile>,
    },
    /// Переход из каталога на краю клипа.
    Transition {
        edge: EdgeFile,
        duration_ticks: i64,
        effect: EffectKindFile,
    },
    Cycle {
        cycle: CycleKindFile,
        unit: TextUnitFile,
        strength: f32,
        period_ticks: i64,
        #[serde(default, skip_serializing_if = "is_default")]
        covers_edges: bool,
        /// Движение идёт под звук.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sound: Option<EarFile>,
        /// Как волна идёт по копиям. Нет — как обычно.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wave: Option<WaveFile>,
    },
    /// Медленный ход: проценты и градусы в секунду.
    Travel {
        x: f32,
        y: f32,
        zoom: f32,
        turn: f32,
        #[serde(default, skip_serializing_if = "is_default")]
        covers_edges: bool,
    },
}

/// Как движение идёт по копиям клипа.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WaveFile {
    pub order: MoveOrderFile,
    pub crossing_ticks: i64,
}

fn wave_file(cycle: &Cycle) -> Option<WaveFile> {
    let usual = Cycle::new(cycle.kind, Subject::Picture);
    let is_usual = (cycle.order, cycle.crossing) == (usual.order, usual.crossing);
    (!is_usual).then(|| WaveFile {
        order: cycle.order.into(),
        crossing_ticks: cycle.crossing.ticks(),
    })
}

/// Что движение слушает.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EarFile {
    /// `None` — всё, что звучит в монтаже.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<Number>,
    pub low_hz: f32,
    pub high_hz: f32,
    pub hears: HearsFile,
    pub quiet: f32,
    pub fade_ticks: i64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub delay_ticks: i64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub spread_ticks: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PoseFile {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub rotation: f32,
    pub blur: f32,
    pub opacity: f32,
    #[serde(default = "whole_line", skip_serializing_if = "is_whole_line")]
    pub drawn: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DrawFile {
    pub leaves: LeavesFile,
    pub fill_from: f32,
    pub pen: f32,
}

const fn whole_line() -> f32 {
    Pose::REST.drawn
}

// Подпись такую требует serde.
#[expect(clippy::trivially_copy_pass_by_ref, reason = "так зовёт serde")]
fn is_whole_line(drawn: &f32) -> bool {
    *drawn == whole_line()
}

named_in_file!(EdgeFile, Edge: In, Out);
named_in_file!(TextUnitFile, TextUnit: Letter, Word, Line, Whole, Part, Copy);
named_in_file!(LeavesFile, Leaves: Fill, Lines);
named_in_file!(MoveOrderFile, MoveOrder: Forward, Backward, FromCenter, ToCenter, Random, LeftToRight, TopToBottom);
named_in_file!(HearsFile, Hears: Beats, Loudness);
named_in_file!(CycleKindFile, CycleKind: Pulse, Wave, Swing, Shake, Blink);

pub(super) fn motions_file(motions: &ClipMotions) -> Vec<MotionFile> {
    let motions = motions.as_slice().iter().map(|motion| MotionFile {
        id: motion.id().into(),
        disabled: !motion.is_on(),
        begun_ticks: motion.begun().ticks(),
        kind: motion_kind_file(motion.kind()),
    });
    motions.collect()
}

pub(super) fn motions_of(files: &[MotionFile], shelf: &Shelf) -> Result<ClipMotions, LoadError> {
    let motions = files.iter().map(|file| {
        let kind = motion_kind_of(&file.kind, shelf)?;
        let motion = Motion::new(MotionId::from(file.id), kind);
        let begun = Time::from_ticks(file.begun_ticks.max(0));
        Ok(motion.switched(!file.disabled).begun_earlier(begun))
    });
    Ok(ClipMotions::new(motions.collect::<Result<_, LoadError>>()?))
}

/// Движения вида титра, который лежит вне проекта. Переходам из каталога хватает их имени: своих
/// файлов вид с собой не несёт.
pub(crate) fn style_motions_file(kinds: &[MotionKind]) -> Vec<MotionKindFile> {
    let files = kinds.iter().map(motion_kind_file).map(|mut file| {
        if let MotionKindFile::Cycle {
            sound: Some(ear), ..
        } = &mut file
        {
            // Дорожки другого проекта вид не знает: там он будет слушать всё, что звучит.
            ear.track = None;
        }
        file
    });
    files.collect()
}

pub(crate) fn style_motions_of(files: &[MotionKindFile]) -> Result<Vec<MotionKind>, LoadError> {
    let shelf = Shelf {
        luts: BTreeMap::new(),
        copies: BTreeMap::new(),
    };
    files
        .iter()
        .map(|file| motion_kind_of(file, &shelf))
        .collect()
}

fn motion_kind_file(kind: &MotionKind) -> MotionKindFile {
    match kind {
        MotionKind::Move { edge, movement } => MotionKindFile::Move {
            edge: (*edge).into(),
            pose: PoseFile {
                x: movement.pose.x,
                y: movement.pose.y,
                scale: movement.pose.scale,
                rotation: movement.pose.rotation,
                blur: movement.pose.blur,
                opacity: movement.pose.opacity,
                drawn: movement.pose.drawn,
            },
            unit: movement.unit.into(),
            order: movement.order.into(),
            duration_ticks: movement.duration.ticks(),
            overlap: movement.overlap,
            easing: easing_file(movement.easing),
            draw: (movement.draw != DrawStyle::USUAL).then(|| DrawFile {
                leaves: movement.draw.leaves.into(),
                fill_from: movement.draw.fill_from,
                pen: movement.draw.pen,
            }),
        },
        MotionKind::Join {
            edge,
            duration,
            effect,
        } => MotionKindFile::Transition {
            edge: (*edge).into(),
            duration_ticks: duration.ticks(),
            effect: effect_kind_file(effect),
        },
        MotionKind::Cycle(cycle) => MotionKindFile::Cycle {
            cycle: cycle.kind.into(),
            unit: cycle.unit.into(),
            strength: cycle.strength,
            period_ticks: cycle.period.ticks(),
            covers_edges: cycle.edges == Edges::Covered,
            sound: cycle.ear.as_ref().map(ear_file),
            wave: wave_file(cycle),
        },
        MotionKind::Travel(travel) => MotionKindFile::Travel {
            x: travel.x,
            y: travel.y,
            zoom: travel.zoom,
            turn: travel.turn,
            covers_edges: travel.edges == Edges::Covered,
        },
    }
}

pub(super) fn ear_file(ear: &Ear) -> EarFile {
    EarFile {
        track: match ear.from {
            EarSource::Track(track) => Some(track.into()),
            EarSource::Everything => None,
        },
        low_hz: ear.low,
        high_hz: ear.high,
        hears: ear.hears.into(),
        quiet: ear.quiet,
        fade_ticks: ear.fade.ticks(),
        delay_ticks: ear.delay.ticks(),
        spread_ticks: ear.spread.ticks(),
    }
}

/// Числа проходят через пределы ручек: в файле может лежать что угодно.
pub(super) fn ear_of(file: &EarFile) -> Result<Ear, LoadError> {
    let from = file.track.map_or(EarSource::Everything, |track| {
        EarSource::Track(TrackId::from(track))
    });
    let mut ear = Ear::new(from, (finite(file.low_hz)?, finite(file.high_hz)?));
    ear.hears = file.hears.into();
    let seconds = |ticks| Time::from_ticks(ticks).as_secs_f64() as f32;
    for (parameter, value) in [
        (EarParameter::Low, file.low_hz),
        (EarParameter::High, file.high_hz),
        (EarParameter::Quiet, finite(file.quiet)?),
        (EarParameter::Fade, seconds(file.fade_ticks)),
        (EarParameter::Delay, seconds(file.delay_ticks)),
        (EarParameter::Spread, seconds(file.spread_ticks)),
    ] {
        parameter.write(&mut ear, value);
    }
    Ok(ear)
}

fn motion_kind_of(file: &MotionKindFile, shelf: &Shelf) -> Result<MotionKind, LoadError> {
    // Отрицательная длительность пустила бы время назад.
    let length = |ticks: i64| Time::from_ticks(ticks.max(0));
    let edges = |covers| if covers { Edges::Covered } else { Edges::Bare };
    Ok(match file {
        MotionKindFile::Move {
            edge,
            pose,
            unit,
            order,
            duration_ticks,
            overlap,
            easing,
            draw,
        } => MotionKind::Move {
            edge: (*edge).into(),
            movement: Movement {
                pose: Pose {
                    x: finite(pose.x)?,
                    y: finite(pose.y)?,
                    scale: finite(pose.scale)?,
                    rotation: finite(pose.rotation)?,
                    blur: finite(pose.blur)?,
                    opacity: finite(pose.opacity)?,
                    drawn: finite(pose.drawn)?,
                },
                unit: (*unit).into(),
                order: (*order).into(),
                duration: length(*duration_ticks),
                overlap: finite(*overlap)?,
                easing: easing_of(*easing)?,
                draw: match draw {
                    Some(draw) => DrawStyle {
                        leaves: draw.leaves.into(),
                        fill_from: finite(draw.fill_from)?,
                        pen: finite(draw.pen)?,
                    },
                    None => DrawStyle::USUAL,
                },
            },
        },
        MotionKindFile::Transition {
            edge,
            duration_ticks,
            effect,
        } => MotionKind::Join {
            edge: (*edge).into(),
            duration: length(*duration_ticks),
            effect: effect_kind_of(effect, Role::Cut, shelf)?,
        },
        MotionKindFile::Cycle {
            cycle,
            unit,
            strength,
            period_ticks,
            covers_edges,
            sound,
            wave,
        } => {
            let usual = Cycle::new((*cycle).into(), Subject::Picture);
            let crossing = match wave {
                Some(wave) if wave.crossing_ticks >= 0 => Time::from_ticks(wave.crossing_ticks),
                _ => usual.crossing,
            };
            MotionKind::Cycle(Cycle {
                order: wave.map_or(usual.order, |wave| wave.order.into()),
                crossing,
                kind: (*cycle).into(),
                unit: (*unit).into(),
                strength: finite(*strength)?,
                period: length(*period_ticks),
                edges: edges(*covers_edges),
                ear: sound.as_ref().map(ear_of).transpose()?,
            })
        }
        MotionKindFile::Travel {
            x,
            y,
            zoom,
            turn,
            covers_edges,
        } => MotionKind::Travel(Travel {
            x: finite(*x)?,
            y: finite(*y)?,
            zoom: finite(*zoom)?,
            turn: finite(*turn)?,
            edges: edges(*covers_edges),
        }),
    })
}
