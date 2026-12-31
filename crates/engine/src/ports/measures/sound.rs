//! Чтение `sound.measure`: громкость, уровни, огибающая и спектр названного отрезка.
//!
//! Отрезок сводит тот же микшер, что пишет звук в файл, а показания снимают те же измерители, что и у человека в окне.
use super::{described as measured, empty_range, told};
use crate::{
    model::{ids::TrackId, project::Place},
    ports::{
        ServingLimits,
        frames::IfLacking,
        input,
        sounds::{Mixed, SoundCraft, SoundOrder, sound_of},
        workshop::Kit,
    },
    timeline::to_media_time,
};
use kernel::{ReadingAsked, reasons};
use media_engine::{
    analysis::SoundMeter,
    audio::{Peaks, SoundLevels},
    time::MediaTime,
};
use operations::wire::{Around, ids::Numbered as _, time::Moment};
use protocol::{Capability, Refusal, Right, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{num::NonZeroU16, sync::atomic::AtomicBool};

pub(in crate::ports) const MEASURE: &str = "sound.measure";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MeasureInput {
    /// Начало отрезка, момент монтажа.
    from: Moment,
    /// Его конец, он в отрезок не входит. За концом монтажа тишина.
    to: Moment,
    /// На сколько частей делить огибающую.
    #[serde(default = "usual_parts")]
    #[schemars(range(min = 1, max = 1000))]
    parts: NonZeroU16,
    #[serde(default)]
    if_lacking: IfLacking,
}

/// Подробностей, которых хватает увидеть удары в нескольких секундах, а ответ остаётся коротким.
const USUAL_PARTS: NonZeroU16 = NonZeroU16::new(50).unwrap();
const MOST_PARTS: u16 = 1_000;

const fn usual_parts() -> NonZeroU16 {
    USUAL_PARTS
}

#[derive(Serialize, JsonSchema)]
struct MeasuredTold {
    span: SpanTold,
    /// Чего-то не хватило: окончательный звук может быть другим.
    is_draft: bool,
    lacking: Vec<String>,
    /// Пик левого и правого каналов после предела громкости: 1 — предел цифрового звука.
    peaks: Peaks,
    /// Самое высокое место волны между отсчётами, dBTP. Пусто — тишина.
    true_peak_db: Option<f64>,
    /// На сколько децибел предел убавил самое громкое место.
    reduction_db: f32,
    /// Громкость отрезка на слух, LUFS. Пусто — звука мало или он не слышен.
    integrated_lufs: Option<f64>,
    /// Громкость последних трёх секунд отрезка.
    short_term_lufs: Option<f64>,
    /// Дорожки после их громкости и баланса. Молчавших здесь нет.
    tracks: Vec<TrackTold>,
    /// Самый громкий отсчёт в каждой равной части отрезка.
    envelope: Vec<f32>,
    /// Полосы частот от низких к высоким, в среднем за отрезок.
    spectrum: Vec<BandTold>,
}

/// Что измерили на самом деле.
#[derive(Serialize, JsonSchema)]
struct SpanTold {
    /// Номера первого отсчёта и отсчёта сразу за отрезком, от начала проекта.
    first_frame: i64,
    end_frame: i64,
    rate: u32,
    channels: u16,
    /// Отсчётов в одной части огибающей. Последняя бывает короче.
    frames_in_part: usize,
}

#[derive(Serialize, JsonSchema)]
struct TrackTold {
    track: String,
    peaks: Peaks,
}

#[derive(Serialize, JsonSchema)]
struct BandTold {
    from_hz: f32,
    to_hz: f32,
    /// Средняя мощность, dBFS. Пусто — тишина.
    level_db: Option<f64>,
}

/// Разобранная просьба.
pub(in crate::ports) struct Question {
    order: SoundOrder,
    span: (i64, u32),
    parts: usize,
}

impl Question {
    pub fn read(asked: &ReadingAsked<'_>, limits: &ServingLimits) -> Result<Self, Refusal> {
        let input: MeasureInput = input::read(asked.input)?;
        let frozen = &asked.frozen;
        let names = input::no_names();
        let around = Around::new(&frozen.document, &names, &frozen.knowledge);
        let rate = frozen.document.settings().audio().sample_rate_hz();
        let sample = |moment, field| {
            let at = input::field(moment, &around, field)?;
            Ok::<_, Refusal>(to_media_time(at).max(MediaTime::ZERO).to_samples(rate))
        };
        let (first, end) = (sample(input.from, "from")?, sample(input.to, "to")?);
        if end <= first {
            return Err(empty_range());
        }
        // Отрезок длиннее, чем помещается в число, длиннее и любого предела: об этом и скажет отказ.
        let frames = u32::try_from(end - first).unwrap_or(u32::MAX);
        let (_, order) = sound_of(
            (frozen, Place::MAIN),
            (first, frames),
            input.if_lacking,
            limits,
        )
        .map_err(in_own_words)?;
        Ok(Self {
            order,
            span: (first, frames),
            parts: input.parts.get().min(MOST_PARTS).into(),
        })
    }

    pub fn answer(
        self,
        craft: &mut SoundCraft,
        kit: &Kit,
        stop: &AtomicBool,
    ) -> Result<Value, Refusal> {
        let (first_frame, frames) = self.span;
        let format = self.order.format();
        let mut meter = SoundMeter::new(format, frames as usize, self.parts);
        let Mixed {
            lacking, levels, ..
        } = craft
            .mix(self.order, kit, stop, |block| meter.push(block))
            .map_err(in_own_words)?;
        let heard = meter.finish();
        let seconds = f64::from(frames) / f64::from(format.sample_rate.max(1));
        let SoundLevels {
            output,
            reduction_db,
            loudness,
            tracks,
        } = levels;
        let bands = heard.bands.averages(0.0..seconds).into_iter();
        told(&MeasuredTold {
            span: SpanTold {
                first_frame,
                end_frame: first_frame + i64::from(frames),
                rate: format.sample_rate,
                channels: format.channels,
                frames_in_part: (frames as usize).div_ceil(self.parts),
            },
            is_draft: !lacking.is_empty(),
            lacking: lacking.names(),
            peaks: output,
            true_peak_db: in_decibels(f64::from(heard.true_peak), 20.0),
            reduction_db,
            integrated_lufs: loudness.integrated,
            short_term_lufs: loudness.short_term,
            tracks: tracks
                .into_iter()
                .map(|own| TrackTold {
                    track: TrackId::from_value(own.track).name(),
                    peaks: own.peaks,
                })
                .collect(),
            envelope: heard.peaks,
            spectrum: bands
                .map(|band| BandTold {
                    from_hz: band.from_hertz,
                    to_hz: band.to_hertz,
                    level_db: in_decibels(f64::from(band.power), 10.0),
                })
                .collect(),
        })
    }
}

/// Ресурс `project.sound` называет отрезок номером отсчёта и длиной, а здесь его назвали двумя моментами.
fn in_own_words(refusal: Refusal) -> Refusal {
    match refusal.field.as_deref() {
        Some("first_frame") => refusal.in_field("from"),
        Some("frames") => refusal.in_field("to"),
        _ => refusal,
    }
}

/// `share` — двадцать для величины, десять для мощности.
fn in_decibels(value: f64, share: f64) -> Option<f64> {
    (value > 0.0).then(|| share * value.log10())
}

pub(super) fn described(limits: &ServingLimits) -> Capability {
    let seconds = limits.sound.as_secs();
    measured::<MeasureInput, MeasuredTold>(
        MEASURE,
        &format!(
            "Звук отрезка числами: пик и настоящий пик, громкость на слух, уровни дорожек, огибающая и спектр. Отрезок назван отсчётами. \
             Сводит его тот же микшер, что пишет файл. За раз не больше {seconds} секунд."
        ),
        Right::ReadSound,
        &[
            reasons::CARD_NOT_OPENED,
            reasons::MOMENT_OUTSIDE,
            reasons::SOUND_TOO_LONG,
            operations::reasons::RANGE_EMPTY,
            reasons::RESOURCE_LACKING,
            reasons::ENGINE_FAILED,
        ],
    )
}
