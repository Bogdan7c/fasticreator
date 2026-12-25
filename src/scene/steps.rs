//! Шаги, которые записал сценарий.
use serde::Deserialize;
use serde_json::{Map, Value};

/// Номер того, что сделал сценарий: клипа или предмета.
pub(super) type MadeId = u32;
/// Ручки по именам. Что они значат, решает тот, кому они достались.
pub(super) type Options = Map<String, Value>;

#[derive(Debug, Deserialize)]
pub(super) struct Step {
    /// Строка сценария.
    pub(super) line: Option<u32>,
    #[serde(flatten)]
    pub(super) action: Action,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub(super) enum Action {
    Scene {
        options: Options,
    },
    Shape {
        id: MadeId,
        kind: String,
        options: Options,
    },
    Pen {
        id: MadeId,
        points: Vec<PenPoint>,
        options: Options,
    },
    Text {
        id: MadeId,
        text: String,
        options: Options,
    },
    File {
        id: MadeId,
        path: String,
        options: Options,
    },
    Svg {
        id: MadeId,
        path: String,
        options: Options,
    },
    Gather {
        id: MadeId,
        #[serde(rename = "as")]
        into: Gathering,
        clips: Vec<MadeId>,
        options: Options,
    },
    Move {
        clip: MadeId,
        edge: StepEdge,
        preset: String,
        options: Options,
    },
    During {
        clip: MadeId,
        kind: String,
        options: Options,
    },
    Key {
        clip: MadeId,
        knob: String,
        at: f64,
        value: Value,
        ease: Value,
    },
    Set {
        clip: MadeId,
        options: Options,
    },
    Belong {
        clip: MadeId,
        parent: MadeId,
    },
    Fit {
        clip: MadeId,
        titles: Vec<MadeId>,
    },
    Mask {
        clip: MadeId,
        mask: MadeId,
        reads: Option<Reads>,
        invert: bool,
    },
    Track {
        id: MadeId,
        clip: MadeId,
        #[serde(rename = "box")]
        area: [f32; 4],
        at: f64,
    },
    Follow {
        clip: MadeId,
        object: MadeId,
        end: Option<StepEnd>,
        at: f64,
    },
}

impl Action {
    /// Что появится после шага.
    pub(super) const fn makes(&self) -> Option<MadeId> {
        match self {
            Self::Shape { id, .. }
            | Self::Pen { id, .. }
            | Self::Text { id, .. }
            | Self::File { id, .. }
            | Self::Svg { id, .. }
            | Self::Gather { id, .. }
            | Self::Track { id, .. } => Some(*id),
            _ => None,
        }
    }

    /// Что шагу нужно готовым.
    pub(super) fn needs(&self) -> Vec<MadeId> {
        match self {
            Self::Scene { .. }
            | Self::Shape { .. }
            | Self::Pen { .. }
            | Self::Text { .. }
            | Self::File { .. }
            | Self::Svg { .. } => Vec::new(),
            Self::Gather { clips, .. } => clips.clone(),
            Self::Move { clip, .. }
            | Self::During { clip, .. }
            | Self::Key { clip, .. }
            | Self::Set { clip, .. }
            | Self::Track { clip, .. } => vec![*clip],
            Self::Belong { clip, parent } => vec![*clip, *parent],
            Self::Fit { clip, titles } => [&[*clip], titles.as_slice()].concat(),
            Self::Mask { clip, mask, .. } => vec![*clip, *mask],
            Self::Follow { clip, object, .. } => vec![*clip, *object],
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(super) enum PenPoint {
    Corner([f32; 2]),
    Bent {
        at: [f32; 2],
        #[serde(default, rename = "in")]
        before: [f32; 2],
        #[serde(default, rename = "out")]
        after: [f32; 2],
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Gathering {
    Graphic,
    Group,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum StepEdge {
    In,
    Out,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum StepEnd {
    Start,
    Finish,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Reads {
    Shape,
    Brightness,
}
