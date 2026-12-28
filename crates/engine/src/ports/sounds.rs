//! Ресурс `project.sound`: участок звука подтверждённого проекта отсчётами.
use super::{
    ServingLimits,
    frames::{IfLacking, outside},
    input,
    montages::{Lacking, Montages, Need},
    studio::Craft,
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
    Capability, CapabilityKind, CopyCost, Delivery, HistoryEffect, Refusal, RefusalCode,
    ResourceShape, Right,
};
use schemars::JsonSchema;
use serde::Deserialize;
use std::{
    num::NonZeroU32,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(super) const SOUND: &str = "project.sound";

/// Столько отсчётов сводят за раз. Не настройка: такими блоками идёт звук в файл, и отсчёты у клиента те же, что в нём.
const BLOCK: usize = 1024;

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
    longest: Duration,
    if_lacking: IfLacking,
}

pub(super) fn order(wanted: &Wanted<'_>, limits: &ServingLimits) -> Result<SoundOrder, Refusal> {
    let input: SoundInput = input::read(wanted.input)?;
    if !wanted.deliveries.contains(&Delivery::Raw) {
        return Err(Refusal::new(RefusalCode::Unavailable).because(reasons::LEASE_DELIVERY));
    }
    Ok(SoundOrder {
        need: Need {
            frozen: wanted.frozen.clone(),
            place: wanted.place,
            purpose: Purpose::Final,
            show: Show::Sound,
        },
        first_frame: input.first_frame,
        frames: input.frames.get(),
        longest: limits.sound,
        if_lacking: input.if_lacking,
    })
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

    fn make(
        &mut self,
        order: SoundOrder,
        kit: Kit,
        cancel: &AtomicBool,
    ) -> Result<Supply, Refusal> {
        let (variant, revision) = (order.need.frozen.variant, order.need.frozen.revision);
        let montage = self.montages.ready(order.need, &kit, cancel)?;
        let timeline = &montage.timeline;
        let format = timeline.audio;
        let heard = heard_range(timeline, order.first_frame, order.frames, order.longest)?;
        let mut lacking = Lacking::of(&montage, heard);
        lacking.note(lacks_voices(timeline, heard), Lacking::CLEAN_VOICE);
        if !lacking.is_empty() {
            self.montages.look_again(&kit);
        }
        order.if_lacking.check(&lacking)?;
        self.mixer.start_over();
        self.mixer.retry_broken();
        let mut samples = vec![0.0; order.frames as usize * usize::from(format.channels)];
        let mut place = order.first_frame;
        for block in samples.chunks_mut(BLOCK * usize::from(format.channels.max(1))) {
            if cancel.load(Ordering::Relaxed) {
                return Err(Refusal::new(RefusalCode::Unavailable));
            }
            let issues = self.mixer.mix(timeline, format, place, block);
            lacking.note(!issues.is_empty(), Lacking::SOURCE);
            place += BLOCK as i64;
        }
        order.if_lacking.check(&lacking)?;
        let bytes: Arc<[u8]> = samples.iter().flat_map(|own| own.to_le_bytes()).collect();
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

fn heard_range(
    timeline: &Timeline,
    first_frame: i64,
    frames: u32,
    longest: Duration,
) -> Result<MediaRange, Refusal> {
    let AudioFormat { sample_rate, .. } = timeline.audio;
    let most = longest.as_secs().saturating_mul(sample_rate.into());
    if u64::from(frames) > most {
        return Err(Refusal::new(RefusalCode::OutOfRange)
            .because(reasons::SOUND_TOO_LONG)
            .in_field("frames")
            .with("most", most));
    }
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
