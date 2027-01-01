//! Ресурс `project.sound`: участок звука подтверждённого проекта отсчётами.
use super::{
    ServingLimits,
    frames::{IfLacking, outside},
    input,
    montages::{Lacking, Montages, Need},
    studio::go_on,
    workshop::Kit,
};
use crate::{
    model::project::Place,
    plan::Purpose,
    whole_montage::{Show, WholeMontage},
};
use kernel::{Frozen, LentBytes, Offer, Supply, Wanted, reasons};
use media_engine::{
    audio::{AudioMixer, SoundLevels},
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
        rights_by_input: Vec::new(),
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
    channels: u16,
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
    let part = (input.first_frame, input.frames.get());
    sound_of(
        (&wanted.frozen, wanted.place),
        part,
        input.if_lacking,
        limits,
    )
}

/// Разбирает, какой отрезок нужен: первый отсчёт и сколько их.
pub(super) fn sound_of(
    (frozen, place): (&Frozen, Place),
    (first_frame, frames): (i64, u32),
    if_lacking: IfLacking,
    limits: &ServingLimits,
) -> Result<(u64, SoundOrder), Refusal> {
    let audio = frozen.document.settings().audio();
    check_length(frames, audio.sample_rate_hz(), limits.sound)?;
    let channels = audio.channels();
    let bytes = u64::from(frames) * u64::from(channels) * SAMPLE as u64;
    let order = SoundOrder {
        need: need_of(frozen, place),
        first_frame,
        frames,
        channels,
        if_lacking,
    };
    Ok((bytes, order))
}

/// Звук монтажа таким, каким он ляжет в файл.
pub(super) fn need_of(frozen: &Frozen, place: Place) -> Need {
    Need {
        frozen: frozen.clone(),
        place,
        purpose: Purpose::Final,
        show: Show::Sound,
    }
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

impl SoundOrder {
    /// Частота и каналы, в которых его сведут.
    pub fn format(&self) -> AudioFormat {
        AudioFormat {
            sample_rate: self
                .need
                .frozen
                .document
                .settings()
                .audio()
                .sample_rate_hz(),
            channels: self.channels,
        }
    }
}

/// Сведённый отрезок: чего ему не хватило и что при этом показали измерители.
pub(super) struct Mixed {
    pub format: AudioFormat,
    pub lacking: Lacking,
    /// То, что за этот отрезок показали бы индикаторы проигрывателя.
    pub levels: SoundLevels,
}

impl SoundCraft {
    /// Монтаж, каким он ляжет в файл.
    pub fn montage(
        &mut self,
        need: Need,
        kit: &Kit,
        stop: &AtomicBool,
    ) -> Result<Arc<WholeMontage>, Refusal> {
        self.montages.ready(need, kit, stop)
    }

    /// См. [`Montages::look_again`].
    pub fn look_again(&mut self, kit: &Kit) {
        self.montages.look_again(kit);
    }

    /// Сводит отрезок и отдаёт его кусок за куском. Дорога одна и та же, отдают ли отсчёты или меряют.
    pub fn mix(
        &mut self,
        order: SoundOrder,
        kit: &Kit,
        stop: &AtomicBool,
        mut take: impl FnMut(&[f32]),
    ) -> Result<Mixed, Refusal> {
        let montage = self.montages.ready(order.need, kit, stop)?;
        let timeline = &montage.timeline;
        let format = timeline.audio;
        let heard = heard_range(timeline, order.first_frame, order.frames)?;
        let mut lacking = Lacking::of(&montage, heard);
        lacking.note(lacks_voices(timeline, heard), Lacking::CLEAN_VOICE);
        lacking.note(montage.physics_over(heard).has_broken(), Lacking::STRIKES);
        if !lacking.is_empty() {
            self.montages.look_again(kit);
        }
        order.if_lacking.check(&lacking)?;
        self.mixer.start_over();
        self.mixer.retry_broken();
        // Показания прежней просьбы сюда не относятся.
        self.mixer.take_levels();
        let end = order.first_frame + i64::from(order.frames);
        self.mixer.measure_within(order.first_frame..end);
        let channels = usize::from(format.channels);
        let mut block = vec![0.0; BLOCK * channels];
        let mut left = order.frames as usize;
        let mut first_frame = order.first_frame;
        while left > 0 {
            go_on(stop)?;
            let frames = left.min(BLOCK);
            let block = &mut block[..frames * channels];
            block.fill(0.0);
            let issues = self.mixer.mix(timeline, format, first_frame, block);
            lacking.note(!issues.is_empty(), Lacking::SOURCE);
            take(block);
            left -= frames;
            first_frame += frames as i64;
        }
        order.if_lacking.check(&lacking)?;
        Ok(Mixed {
            format,
            lacking,
            levels: self.mixer.take_levels(),
        })
    }

    /// Отсчёты ресурсом.
    pub fn hand(
        &mut self,
        order: SoundOrder,
        kit: &Kit,
        stop: &AtomicBool,
    ) -> Result<Supply, Refusal> {
        let (variant, revision) = (order.need.frozen.variant, order.need.frozen.revision);
        let (first_frame, frames, channels) = (order.first_frame, order.frames, order.channels);
        // Байты пишут сразу на место: второго такого же массива отсчётов рядом нет.
        let length = frames as usize * usize::from(channels) * SAMPLE;
        let mut bytes: Arc<[u8]> = std::iter::repeat_n(0, length).collect();
        // Памятью, которую только что завели, больше никто не владеет.
        let place = Arc::get_mut(&mut bytes).ok_or_else(|| Refusal::new(RefusalCode::Failed))?;
        let mut places = place.as_chunks_mut().0.iter_mut();
        let mixed = self.mix(order, kit, stop, |block| {
            // Кончиться первым обязан кусок: иначе на его границе одно место под отсчёт пропало бы.
            for (sample, place) in block.iter().zip(places.by_ref()) {
                *place = sample.to_le_bytes();
            }
        })?;
        let Mixed {
            format, lacking, ..
        } = mixed;
        Ok(Supply {
            offer: Offer {
                variant,
                revision,
                shape: ResourceShape::Sound {
                    first_frame,
                    frames,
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

    pub fn put_away(&mut self) {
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
pub(super) fn lacks_voices(timeline: &Timeline, heard: MediaRange) -> bool {
    let is_heard = |need: &VoiceNeed| {
        let mut own = timeline.audio_clips.iter();
        own.find(|clip| clip.id == need.clip)
            .is_none_or(|clip| clip.range.start < heard.end && heard.start < clip.range.end)
    };
    let needs = timeline.voices_to_clean(heard.start);
    needs.iter().any(|need| is_heard(need) && !need.is_ready())
}
