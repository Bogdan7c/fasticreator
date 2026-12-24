//! Движения клипа в файле проекта и в сохранённых видах титров.
use super::{
    effects::{Shelf, effect_kind_file, effect_kind_of},
    error::LoadError,
    keyframes::{EasingFile, easing_file, easing_of},
    schema::{EffectKindFile, is_default},
    text::{finite, named_in_file},
};
use crate::model::{
    ids::MotionId,
    motion::{
        ClipMotions, Cycle, CycleKind, Edge, Edges, Motion, MotionKind, MoveOrder, Movement, Pose,
        TextUnit, Travel,
    },
    time::Time,
};
use effect_catalog::Role;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MotionFile {
    pub id: u64,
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

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PoseFile {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub rotation: f32,
    pub blur: f32,
    pub opacity: f32,
}

named_in_file!(EdgeFile, Edge: In, Out);
named_in_file!(TextUnitFile, TextUnit: Letter, Word, Line, Whole);
named_in_file!(MoveOrderFile, MoveOrder: Forward, Backward, FromCenter, ToCenter, Random);
named_in_file!(CycleKindFile, CycleKind: Pulse, Wave, Swing, Shake, Blink);

pub(super) fn motions_file(motions: &ClipMotions) -> Vec<MotionFile> {
    let motions = motions.as_slice().iter().map(|motion| MotionFile {
        id: motion.id().value(),
        disabled: !motion.is_on(),
        begun_ticks: motion.begun().ticks(),
        kind: motion_kind_file(motion.kind()),
    });
    motions.collect()
}

pub(super) fn motions_of(files: &[MotionFile], shelf: &Shelf) -> Result<ClipMotions, LoadError> {
    let motions = files.iter().map(|file| {
        let kind = motion_kind_of(&file.kind, shelf)?;
        let motion = Motion::new(MotionId::from_value(file.id), kind);
        let begun = Time::from_ticks(file.begun_ticks.max(0));
        Ok(motion.switched(!file.disabled).begun_earlier(begun))
    });
    Ok(ClipMotions::new(motions.collect::<Result<_, LoadError>>()?))
}

/// Движения вида титра, который лежит вне проекта. Переходам из каталога хватает их имени: своих
/// файлов вид с собой не несёт.
pub(crate) fn style_motions_file(kinds: &[MotionKind]) -> Vec<MotionKindFile> {
    kinds.iter().map(motion_kind_file).collect()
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
            },
            unit: movement.unit.into(),
            order: movement.order.into(),
            duration_ticks: movement.duration.ticks(),
            overlap: movement.overlap,
            easing: easing_file(movement.easing),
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
                },
                unit: (*unit).into(),
                order: (*order).into(),
                duration: length(*duration_ticks),
                overlap: finite(*overlap)?,
                easing: easing_of(*easing)?,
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
        } => MotionKind::Cycle(Cycle {
            kind: (*cycle).into(),
            unit: (*unit).into(),
            strength: finite(*strength)?,
            period: length(*period_ticks),
            edges: edges(*covers_edges),
        }),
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
