//! Контуры рисунка, пришедшего из SVG. Сам файл SVG проекту больше не нужен.
use super::{
    LoadError,
    knobs::{KnobValuesFile, knob_values_file, knob_values_of},
};
use crate::model::{
    drawing::{DrawingFile, Origin},
    mask::MaskVector,
};
use figures::{Knot, Outlines, Piece, Rule, Track};
use serde::{Deserialize, Serialize};

/// Точка: место, ус до неё и ус после. У угла усов нет.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum KnotFile {
    Corner([f64; 2]),
    Bent([[f64; 2]; 3]),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackFile {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub closed: bool,
    pub knots: Vec<KnotFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PieceFile {
    /// Дырка через раз, а не по направлению обхода.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub even_odd: bool,
    pub tracks: Vec<TrackFile>,
}

/// Какой деталь прочитали: по этому видно, что в ней тронула рука.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OriginFile {
    pub name: String,
    pub values: KnobValuesFile,
    pub place: [f32; 2],
}

/// Файл, из которого пришла графика.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawingFileFile {
    pub path: String,
    pub print: u64,
    pub follows: bool,
    pub scale_millionths: u64,
    pub names: Vec<String>,
}

pub(super) fn origin_file(origin: &Origin) -> OriginFile {
    OriginFile {
        name: origin.name.clone(),
        values: knob_values_file(&origin.values),
        place: [origin.place.x, origin.place.y],
    }
}

pub(super) fn origin_of(file: &OriginFile) -> Result<Origin, LoadError> {
    let [x, y] = file.place;
    Ok(Origin {
        name: file.name.clone(),
        values: knob_values_of(&file.values)?,
        place: MaskVector::new(x, y),
    })
}

pub(super) fn source_file(file: &DrawingFile) -> DrawingFileFile {
    DrawingFileFile {
        path: file.path.clone(),
        print: file.print,
        follows: file.is_followed,
        scale_millionths: file.scale_millionths,
        names: file.names.clone(),
    }
}

pub(super) fn source_of(file: &DrawingFileFile) -> DrawingFile {
    DrawingFile {
        path: file.path.clone(),
        print: file.print,
        is_followed: file.follows,
        // Нулевой масштаб — это порча файла: рисунок стал бы точкой.
        scale_millionths: file.scale_millionths.max(1),
        names: file.names.clone(),
    }
}

pub(super) fn drawing_file(outlines: &Outlines) -> Vec<PieceFile> {
    let pieces = outlines.pieces().iter();
    pieces
        .map(|piece| PieceFile {
            even_odd: piece.rule == Rule::EvenOdd,
            tracks: piece.tracks.iter().map(track_file).collect(),
        })
        .collect()
}

fn track_file(track: &Track) -> TrackFile {
    let knots = track.knots.iter().map(|knot| {
        if knot.before == [0.0; 2] && knot.after == [0.0; 2] {
            KnotFile::Corner(knot.at)
        } else {
            KnotFile::Bent([knot.at, knot.before, knot.after])
        }
    });
    TrackFile {
        closed: track.is_closed,
        knots: knots.collect(),
    }
}

pub(super) fn drawing_of(file: &[PieceFile]) -> Result<Outlines, LoadError> {
    let pieces = file.iter().map(|piece| Piece {
        tracks: piece.tracks.iter().map(track_of).collect(),
        rule: if piece.even_odd {
            Rule::EvenOdd
        } else {
            Rule::Winding
        },
    });
    Outlines::restored(pieces.collect()).ok_or(LoadError::BrokenPath)
}

fn track_of(file: &TrackFile) -> Track {
    let knots = file.knots.iter().map(|knot| match *knot {
        KnotFile::Corner(at) => Knot {
            at,
            ..Knot::default()
        },
        KnotFile::Bent([at, before, after]) => Knot {
            at,
            before,
            after,
            ..Knot::default()
        },
    });
    Track {
        knots: knots.collect(),
        is_closed: file.closed,
    }
}
