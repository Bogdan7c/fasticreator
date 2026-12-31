//! Глубокий захват глазами клиента ядра: действие `diagnostics.capture`, чтение `diagnostics.captures` и сами байты.
//!
//! Снимать разрешает право `read_deep`, а отдают байты по праву на их содержимое: картинку — `read_frames`, звук —
//! `read_sound`, числа физики — `read_deep`. Больше, чем разрешил в настройках человек, просьба не снимет.
use super::{
    diagnostics::{told, valued},
    input,
};
use crate::black_box::{CaptureWish, FragmentId, NoAnswer, Whose, Witness};
use kernel::{Acted, Asked, LentBytes, Offer, Prepared, Reading, Supply, Wanted, reasons};
use protocol::{
    ActsOn, Capability, CapabilityKind, ColorMeaning, CopyCost, Delivery, HistoryEffect, Refusal,
    RefusalCode, ResourceShape, Right, Value,
};
use recorder::{CaptureLayout, CapturePoint, Captured, PinRefused};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::BTreeSet, sync::Arc, time::Duration};

pub(super) const CAPTURE: &str = "diagnostics.capture";
pub(super) const CAPTURES: &str = "diagnostics.captures";
const PICTURE: &str = "diagnostics.captured_picture";
const SOUND: &str = "diagnostics.captured_sound";
const NUMBERS: &str = "diagnostics.captured_numbers";

/// Просьба снять. Её же готовой отдаёт стадия `color.path`, поэтому пишется и читается она одним типом.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub(super) struct CaptureInput {
    /// Что снимать: «source», «clip», «mask», «matter», «frame», «sound». Не названо — как в настройках. Чего человек в
    /// настройках не выбрал, того просьба не снимет.
    #[serde(skip_serializing_if = "Option::is_none")]
    points: Option<Vec<String>>,
    /// Номер клипа. Не назван — каждый клип кадра.
    #[serde(skip_serializing_if = "Option::is_none")]
    clip: Option<u64>,
    /// Сколько кадров до просьбы и после неё, но не больше, чем в настройках. Кадры до неё есть, только если захват держали
    /// наготове.
    #[serde(skip_serializing_if = "Option::is_none")]
    before_frames: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    after_frames: Option<u32>,
    /// Длинная сторона снимка, но не больше, чем в настройках.
    #[serde(skip_serializing_if = "Option::is_none")]
    longest_side: Option<u32>,
    /// Снимать не то, что на экране, а кадры, которые рисуют этой же программе: `project.frame`, `color.path` и `color.scopes`. Без окна
    /// других кадров нет, и снимают их.
    own_frames: bool,
}

impl CaptureInput {
    /// Снять эту точку в кадре, который дальше нарисуют просящему. `clip` — чья она; `None` — всего кадра.
    pub fn of_own_frame(point: CapturePoint, clip: Option<u64>) -> Self {
        Self {
            points: Some(vec![point.name().to_owned()]),
            clip,
            own_frames: true,
            ..Self::default()
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CapturesInput {
    /// Номер происшествия из ответа `diagnostics.capture` или из `diagnostics.incidents`.
    incident: u64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PieceInput {
    incident: u64,
    /// Место в списке `diagnostics.captures`, с нуля.
    piece: usize,
}

pub(super) fn list_input() -> Value {
    input::schema_of::<CapturesInput>()
}

pub(super) fn action() -> Capability {
    Capability {
        id: CAPTURE.to_owned(),
        kind: CapabilityKind::Action,
        summary: "Снимает ближайшие кадры и звук изнутри и закрепляет вокруг них происшествие. В ответе его номер: по нему \
                  читают записи, снимки и причину. Показ кадров захвата не ждёт."
            .to_owned(),
        input: input::schema_of::<CaptureInput>(),
        output: json!({
            "type": "object",
            "properties": { "incident": { "type": "integer" } },
            "required": ["incident"],
        }),
        // Снимать — вмешиваться в ход вычислений, и снятое тут же читают; уже снятое читают с одним правом на чтение.
        rights: vec![Right::ReadDeep, Right::Engineering],
        rights_by_input: Vec::new(),
        acts_on: ActsOn::Whole,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: [reasons::RECORDING_OFF, reasons::INCIDENT_NO_ROOM]
            .map(str::to_owned)
            .to_vec(),
    }
}

/// Начинает съёмку. Просьба, пришедшая дважды, снимет один раз: повтор узнаёт само ядро.
pub(super) fn perform(witness: &Witness, asked: &Asked, input: &Value) -> Result<Acted, Refusal> {
    let input: CaptureInput = input::read(input)?;
    let points = input.points.map(|names| {
        let points = names.iter().map(|name| {
            CapturePoint::named(name).ok_or_else(|| {
                let known: Vec<_> = CapturePoint::ALL.iter().map(|own| own.name()).collect();
                Refusal::new(RefusalCode::Malformed)
                    .because(reasons::MESSAGE_MALFORMED)
                    .in_field("points")
                    .with("known", known)
            })
        });
        points.collect::<Result<BTreeSet<_>, _>>()
    });
    let is_for_screen = witness.captures().has_window() && !input.own_frames;
    let wish = CaptureWish {
        whose: if is_for_screen {
            Whose::OnScreen
        } else {
            Whose::Client(asked.client)
        },
        points: points.transpose()?,
        clip: input.clip,
        before_frames: input.before_frames,
        after_frames: input.after_frames,
        longest_side: input.longest_side,
    };
    let incident = witness.capture(&wish).map_err(|why| match why {
        PinRefused::RecordingIsOff => told(NoAnswer::IsOff),
        PinRefused::MemoryIsPinned | PinRefused::TooManyFragments | PinRefused::NoMemory => {
            Refusal::new(RefusalCode::Unavailable).because(reasons::INCIDENT_NO_ROOM)
        }
    })?;
    Ok(Acted::Done(json!({ "incident": incident.0 })))
}

/// Что снято ради этого происшествия и не снимают ли ещё.
pub(super) fn listed(witness: &Witness, input: &Value) -> Result<Reading, Refusal> {
    let input: CapturesInput = input::read(input)?;
    let pieces = witness.captured(FragmentId(input.incident)).map_err(told)?;
    let pieces = pieces.iter().enumerate().map(|(place, piece)| {
        let mut told = valued(&piece.note)?;
        if let Some(told) = told.as_object_mut() {
            told.insert("piece".to_owned(), place.into());
            told.insert("title".to_owned(), piece.title.clone().into());
            told.insert("bytes".to_owned(), piece.content.len().into());
            told.insert("resource".to_owned(), resource_of(piece.note.point).into());
        }
        Ok(told)
    });
    Ok(Reading {
        items: json!({
            "pieces": pieces.collect::<Result<Vec<Value>, Refusal>>()?,
            "status": valued(&witness.capture_status().map_err(told)?)?,
        }),
        next: None,
    })
}

const fn resource_of(point: CapturePoint) -> &'static str {
    match point {
        CapturePoint::Source | CapturePoint::Clip | CapturePoint::Mask | CapturePoint::Frame => {
            PICTURE
        }
        CapturePoint::Matter => NUMBERS,
        CapturePoint::Sound => SOUND,
    }
}

/// Байты снимков. Право у каждого вида своё.
pub(super) fn resources() -> Vec<Capability> {
    [
        (
            PICTURE,
            "Снятая картинка: клип сразу после декодера или после правок, маска, готовый кадр. Вид точек, цвет и что ужато — \
             в списке diagnostics.captures.",
        ),
        (
            SOUND,
            "Снятый звук: то, что ушло к звуковой карте вокруг происшествия.",
        ),
        (
            NUMBERS,
            "Снятые числа физики. Что значит слово, сказано в списке diagnostics.captures.",
        ),
    ]
    .map(|(id, summary)| Capability {
        id: id.to_owned(),
        kind: CapabilityKind::Resource,
        summary: summary.to_owned(),
        input: input::schema_of::<PieceInput>(),
        output: json!({ "type": "null" }),
        rights: vec![right_of(id).unwrap_or(Right::ReadDeep)],
        // Снимают то, что на экране, из какой бы ветки оно ни было.
        rights_by_input: Vec::new(),
        acts_on: ActsOn::Whole,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: [
            reasons::RECORDING_OFF,
            reasons::INCIDENT_GONE,
            reasons::CAPTURE_GONE,
            reasons::LEASE_DELIVERY,
        ]
        .map(str::to_owned)
        .to_vec(),
    })
    .to_vec()
}

/// Право на такой ресурс. `None` — он не отсюда.
pub(super) fn right_of(resource: &str) -> Option<Right> {
    match resource {
        PICTURE => Some(Right::ReadFrames),
        SOUND => Some(Right::ReadSound),
        NUMBERS => Some(Right::ReadDeep),
        _ => None,
    }
}

pub(super) fn prepare(
    witness: &Witness,
    wanted: &Wanted<'_>,
) -> Result<Prepared<'static>, Refusal> {
    let input: PieceInput = input::read(wanted.input)?;
    if !wanted.deliveries.contains(&Delivery::Raw) {
        return Err(Refusal::new(RefusalCode::Unavailable).because(reasons::LEASE_DELIVERY));
    }
    let pieces = witness.captured(FragmentId(input.incident)).map_err(told)?;
    let piece = pieces.into_iter().nth(input.piece);
    // Снимок просят тем именем, на которое есть право: под чужим именем его как будто нет.
    let piece = piece.filter(|piece| resource_of(piece.note.point) == wanted.resource);
    let piece = piece.ok_or_else(|| {
        Refusal::new(RefusalCode::NotFound)
            .because(reasons::CAPTURE_GONE)
            .in_field("piece")
    })?;
    let bytes = piece.content.len() as u64;
    let (variant, revision) = (wanted.frozen.variant, wanted.frozen.revision);
    Ok(Prepared::new(bytes, move |_| {
        Ok(Supply {
            offer: Offer {
                variant,
                revision,
                shape: shape_of(&piece),
                delivery: Delivery::Raw,
                cost: CopyCost {
                    // Числа складывает подряд шейдер, а процессор прочёл их копию ещё при съёмке.
                    on_card: 2,
                    to_processor: 1,
                    bytes,
                },
                is_draft: !piece.note.reduced.is_empty(),
                inputs: String::new(),
                lacking: Vec::new(),
                keep_for: Duration::MAX,
            },
            resource: Arc::new(LentBytes(piece.content)),
        })
    }))
}

fn shape_of(piece: &Captured) -> ResourceShape {
    match &piece.note.layout {
        CaptureLayout::Picture {
            width,
            height,
            pixel,
            color,
        } => ResourceShape::Picture {
            width: *width,
            height: *height,
            pixel: pixel.clone(),
            color: ColorMeaning {
                stage: color.stage.clone(),
                primaries: color.primaries.clone(),
                transfer: color.transfer.clone(),
            },
        },
        CaptureLayout::Numbers { words, meaning } => ResourceShape::Buffer {
            bytes: words * 4,
            stride: 4,
            meaning: meaning.clone(),
        },
        CaptureLayout::Sound {
            sample_rate,
            channels,
            frames,
        } => ResourceShape::Sound {
            // Место в монтаже звук не помнит: он снят по часам, а не по таймлайну.
            first_frame: 0,
            frames: u32::try_from(*frames).unwrap_or(u32::MAX),
            rate: *sample_rate,
            channels: u16::try_from(*channels).unwrap_or(u16::MAX),
        },
    }
}
