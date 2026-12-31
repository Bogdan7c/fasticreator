//! Ресурс `project.sound`: участок звука подтверждённого проекта отсчётами.
use super::{
    ServingLimits,
    frames::{IfLacking, outside},
    input,
    montages::{Lacking, Montages, Need},
    studio::{Craft, go_on},
    workshop::Kit,
};
use crate::{plan::Purpose, whole_montage::Show};
use kernel::{LentBytes, Offer, Supply, Wanted, reasons};
use media_engine::{
    audio::AudioMixer,
    time::{MediaRange, MediaTime},
    timeline::{AudioFormat, Timeline, VoiceNeed},
};
use protocol::{
    ActsOn, Capability, CapabilityKind, CopyCost, Delivery, HistoryEffect, Refusal, RefusalCode,
    ResourceShape, Right,
};
use schemars::JsonSchema;
use serde::Deserialize;
use std::{
    num::NonZeroU32,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

pub(super) const SOUND: &str = "project.sound";

/// Столько отсчётов сводят за раз. Не настройка: такими блоками идёт звук в файл, и отсчёты у клиента те же, что в нём.
const BLOCK: usize = 1024;

/// Байтов в одном отсчёте: f32.
const SAMPLE: usize = size_of::<f32>();

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SoundInput {
    /// Номер первого отсчёта от начала проекта.
    #[serde(default)]
    first_frame: i64,
    /// Сколько отсчётов отдать. За концом монтажа тишина.
    frames: NonZeroU32,
    #[serde(default)]
    if_lacking: IfLacking,
}

pub(super) fn described(limits: &ServingLimits) -> Capability {
    Capability {
        id: SOUND.to_owned(),
        kind: CapabilityKind::Resource,
        summary: format!(
            "Звук проекта: отсчёты f32 от младшего байта, каналы вперемежку, частота и число каналов — проектные. Звучит он \
             так, как звучал бы файл, выведенный с этого места. За раз не больше {} секунд.",
            limits.sound.as_secs()
        ),
        input: input::schema_of::<SoundInput>(),
        output: serde_json::json!({ "type": "null" }),
        rights: vec![Right::ReadSound],
        acts_on: ActsOn::OneVariant,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: [
            reasons::CARD_NOT_OPENED,
            reasons::MOMENT_OUTSIDE,
            reasons::SOUND_TOO_LONG,
            reasons::RESOURCE_LACKING,
            reasons::LEASE_DELIVERY,
            reasons::ENGINE_FAILED,
        ]
        .map(str::to_owned)
        .to_vec(),
    }
}

pub(super) struct SoundOrder {
    need: Need,
    first_frame: i64,
    frames: u32,
    if_lacking: IfLacking,
}

/// Первым отвечает, сколько байт звук займёт.
pub(super) fn order(
    wanted: &Wanted<'_>,
    limits: &ServingLimits,
) -> Result<(u64, SoundOrder), Refusal> {
    let input: SoundInput = input::read(wanted.input)?;
    if !wanted.deliveries.contains(&Delivery::Raw) {
        return Err(Refusal::new(RefusalCode::Unavailable).because(reasons::LEASE_DELIVERY));
    }
    let audio = wanted.frozen.document.settings().audio();
    let frames = input.frames.get();
    check_length(frames, audio.sample_rate_hz(), limits.sound)?;
    let bytes = u64::from(frames) * u64::from(audio.channels()) * SAMPLE as u64;
    let order = SoundOrder {
        need: Need {
            frozen: wanted.frozen.clone(),
            place: wanted.place,
            purpose: Purpose::Final,
            show: Show::Sound,
        },
        first_frame: input.first_frame,
        frames,
        if_lacking: input.if_lacking,
    };
    Ok((bytes, order))
}

/// Сводит звук для клиентов.
pub(super) struct SoundCraft {
    montages: Montages,
    /// Открытые файлы остаются от просьбы к просьбе, а само звучание каждый раз начинается заново.
    mixer: AudioMixer,
}

impl SoundCraft {
    pub fn new() -> Self {
        Self {
            montages: Montages::default(),
            mixer: AudioMixer::new(),
        }
    }
}

impl Craft for SoundCraft {
    type Order = SoundOrder;
    type Made = Supply;

    fn make(&mut self, order: SoundOrder, kit: Kit, stop: &AtomicBool) -> Result<Supply, Refusal> {
        let (variant, revision) = (order.need.frozen.variant, order.need.frozen.revision);
        let montage = self.montages.ready(order.need, &kit, stop)?;
        let timeline = &montage.timeline;
        let format = timeline.audio;
        let heard = heard_range(timeline, order.first_frame, order.frames)?;
        let mut lacking = Lacking::of(&montage, heard);
        lacking.note(lacks_voices(timeline, heard), Lacking::CLEAN_VOICE);
        if !lacking.is_empty() {
            self.montages.look_again(&kit);
        }
        order.if_lacking.check(&lacking)?;
        self.mixer.start_over();
        self.mixer.retry_broken();
        let mut block = vec![0.0; BLOCK * usize::from(format.channels)];
        // Байты пишут сразу на место: второго такого же массива отсчётов рядом нет.
        let length = order.frames as usize * usize::from(format.channels) * SAMPLE;
        let mut bytes: Arc<[u8]> = std::iter::repeat_n(0, length).collect();
        // Памятью, которую только что завели, больше никто не владеет.
        let place = Arc::get_mut(&mut bytes).ok_or_else(|| Refusal::new(RefusalCode::Failed))?;
        let mut first_frame = order.first_frame;
        for place in place.chunks_mut((block.len() * SAMPLE).max(1)) {
            go_on(stop)?;
            let block = &mut block[..place.len() / SAMPLE];
            block.fill(0.0);
            let issues = self.mixer.mix(timeline, format, first_frame, block);
            lacking.note(!issues.is_empty(), Lacking::SOURCE);
            for (place, sample) in place.as_chunks_mut().0.iter_mut().zip(block) {
                *place = sample.to_le_bytes();
            }
            first_frame += BLOCK as i64;
        }
        order.if_lacking.check(&lacking)?;
        Ok(Supply {
            offer: Offer {
                variant,
                revision,
                shape: ResourceShape::Sound {
                    first_frame: order.first_frame,
                    frames: order.frames,
                    rate: format.sample_rate,
                    channels: format.channels,
                },
                delivery: Delivery::Raw,
                // Сводит процессор: с карты готовый звук не читают.
                cost: CopyCost {
                    bytes: bytes.len() as u64,
                    ..CopyCost::default()
                },
                is_draft: !lacking.is_empty(),
                inputs: String::new(),
                lacking: lacking.names(),
                keep_for: Duration::MAX,
            },
            resource: Arc::new(LentBytes(bytes)),
        })
    }

    fn rest(&mut self) {
        *self = Self::new();
    }
}

fn check_length(frames: u32, sample_rate: u32, longest: Duration) -> Result<(), Refusal> {
    let most = longest.as_secs().saturating_mul(sample_rate.into());
    if u64::from(frames) <= most {
        return Ok(());
    }
    Err(Refusal::new(RefusalCode::OutOfRange)
        .because(reasons::SOUND_TOO_LONG)
        .in_field("frames")
        .with("most", most))
}

fn heard_range(timeline: &Timeline, first_frame: i64, frames: u32) -> Result<MediaRange, Refusal> {
    let AudioFormat { sample_rate, .. } = timeline.audio;
    let end = timeline.duration.to_samples(sample_rate);
    if first_frame != 0 && !(0..end).contains(&first_frame) {
        return Err(outside("first_frame", timeline.duration));
    }
    let [start, end] = [first_frame, first_frame + i64::from(frames)]
        .map(|place| MediaTime::from_samples(place, sample_rate));
    Ok(MediaRange::new(start, end))
}

/// Есть ли в отрезке голос, который ещё не вычистили. Содержимое составных клипов смотрят целиком.
fn lacks_voices(timeline: &Timeline, heard: MediaRange) -> bool {
    let is_heard = |need: &VoiceNeed| {
        let mut own = timeline.audio_clips.iter();
        own.find(|clip| clip.id == need.clip)
            .is_none_or(|clip| clip.range.start < heard.end && heard.start < clip.range.end)
    };
    let needs = timeline.voices_to_clean(heard.start);
    needs.iter().any(|need| is_heard(need) && !need.is_ready())
}
