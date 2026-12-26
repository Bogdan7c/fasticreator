//! Звуковые монтажи, по которым видно, что сведение не изменилось.
//!
//! Каждый монтаж проходит двумя путями: так, как его играют, и так, как его пишут в файл. Оба
//! сверяются между собой по отсчётам, а путь файла — ещё и с записанными здесь эталонами.
//!
//! Исходники тест пишет сам, из целых чисел: ни от версии FFmpeg, ни от его генераторов они не
//! зависят. Это шум, поэтому сдвиг даже на один отсчёт меняет эталон целиком.
use super::*;
use crate::{test_support::*, timeline::*};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// Частоты, на которых обычно собирают монтаж, и одна, где отсчёт не делится на тики.
const RATES: [u32; 3] = [44_100, 48_000, 96_000];
/// Длина исходников. Монтажи читают их с разных мест и в обе стороны.
const SOURCE_SECONDS: f64 = 4.0;

/// Насколько звук игры вправе отличаться от звука файла.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Agreement {
    /// Ни одним битом.
    Exact,
    /// Громкость меряют каждые 64 отсчёта и ведут между замерами прямой. Замеры идут от начала
    /// куска, а куски у игры вдвое короче, чем у файла: после начала клипа сетка у них разная,
    /// и на кривой остаётся ошибка прямой. Самая крутая кривая набора — спад в 50 мс при 44,1 кГц:
    /// 64² / 8 · (π/2 / 2205)² · 0,25 громкости шума.
    CurveError,
}

impl Agreement {
    fn limit(self) -> f32 {
        match self {
            Self::Exact => 0.0,
            Self::CurveError => 7e-5,
        }
    }
}

/// Сколько отрезков у эталона из чисел.
const PARTS: usize = 4;

/// Чему обязан быть равен звук.
#[derive(Clone, Copy, Debug)]
enum Golden {
    /// В этом звуке только сложения и умножения: он одинаков до бита на любой машине.
    Bits(u64),
    /// Синусы и степени у разных систем расходятся в последнем знаке, а фильтры — между версиями
    /// FFmpeg. Поэтому здесь по числу на отрезок: сумма его отсчётов, у которых знаки
    /// перемешаны одинаково для всех, делённая на корень из их числа.
    Numbers { parts: [f64; PARTS], tolerance: f64 },
}

/// Своя арифметика движка: расходиться может только последний знак.
const OWN_MATH: f64 = 2e-6;
/// Звук прошёл через фильтр FFmpeg: сотая доля от самого звука.
const FFMPEG_FILTER: f64 = 1e-3;

/// Монтаж и место, с которого его играют.
pub(crate) struct SoundCase {
    name: String,
    pub(crate) timeline: Timeline,
    pub(crate) range: MediaRange,
    agreement: Agreement,
    golden: Golden,
}

impl SoundCase {
    /// Значений в звуке этого куска: отсчёты всех каналов вперемежку.
    pub(crate) fn length(&self) -> usize {
        let rate = self.timeline.audio.sample_rate;
        let frames = self.range.end.to_samples(rate) - self.range.start.to_samples(rate);
        frames as usize * usize::from(self.timeline.audio.channels)
    }
}

/// Свёртка отсчётов: FNV-1a по их битам.
fn bits_of(sound: &[f32]) -> u64 {
    let bytes = sound
        .iter()
        .flat_map(|sample| sample.to_bits().to_le_bytes());
    bytes.fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn numbers_of(sound: &[f32]) -> [f64; PARTS] {
    let part = sound.len() / PARTS;
    std::array::from_fn(|index| {
        let mut signs = Noise::new(7);
        let samples = &sound[index * part..(index + 1) * part];
        let mixed = samples.iter().map(|sample| {
            let sign = if signs.next() < 0 { -1.0 } else { 1.0 };
            f64::from(*sample) * sign
        });
        mixed.sum::<f64>() / (part as f64).sqrt()
    })
}

/// Предсказуемый шум из целых чисел.
struct Noise(u64);

impl Noise {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Следующее число от −32768 до 32767.
    fn next(&mut self) -> i16 {
        let next = self.0.wrapping_mul(0x5851_f42d_4c95_7f2d);
        self.0 = next.wrapping_add(0x1405_7b7e_f767_814f);
        (self.0 >> 48) as u16 as i16
    }
}

/// Файл с шумом в четверть предельной громкости; каналы разные.
pub(crate) fn noise(rate: u32, seed: u64) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-media");
    let path = folder.join(format!("golden-noise-{rate}-{seed}.wav"));
    if path.exists() {
        return path;
    }
    let mut noise = Noise::new(seed);
    let frames = (SOURCE_SECONDS * f64::from(rate)) as u32;
    let samples = (0..frames * 2).flat_map(|_| (f32::from(noise.next()) / 131_072.0).to_le_bytes());
    let mut file = wav_header(rate, frames);
    file.extend(samples);
    std::fs::create_dir_all(&folder).unwrap();
    // Соседние тесты пишут тот же файл: имя появляется только у целиком готового.
    let unfinished = path.with_extension(format!("{:?}.part", std::thread::current().id()));
    std::fs::write(&unfinished, file).unwrap();
    std::fs::rename(&unfinished, &path).unwrap();
    path
}

/// Заголовок WAV с двумя каналами f32.
fn wav_header(rate: u32, frames: u32) -> Vec<u8> {
    const FLOAT: u16 = 3;
    const CHANNELS: u16 = 2;
    const BYTES: u16 = 4;
    let sound = frames * u32::from(CHANNELS * BYTES);
    let mut header = Vec::new();
    header.extend(b"RIFF");
    header.extend((36 + sound).to_le_bytes());
    header.extend(b"WAVEfmt ");
    header.extend(16u32.to_le_bytes());
    header.extend(FLOAT.to_le_bytes());
    header.extend(CHANNELS.to_le_bytes());
    header.extend(rate.to_le_bytes());
    header.extend((rate * u32::from(CHANNELS * BYTES)).to_le_bytes());
    header.extend((CHANNELS * BYTES).to_le_bytes());
    header.extend((BYTES * 8).to_le_bytes());
    header.extend(b"data");
    header.extend(sound.to_le_bytes());
    header
}

/// Громкость по ключам: между ними прямая. Клип от этого звучит кривой только на изломах.
#[derive(Debug)]
struct Keys(Vec<(f64, f32)>);

impl StyleSource for Keys {
    fn visual_at(&self, _at: Moment<'_>) -> VisualStyle {
        VisualStyle::default()
    }

    fn gain_at(&self, at: MediaTime) -> f32 {
        let at = at.as_secs_f64();
        let next = self.0.partition_point(|(key, _)| *key <= at);
        match (
            next.checked_sub(1).map(|index| self.0[index]),
            self.0.get(next),
        ) {
            (Some((from, before)), Some((to, after))) => {
                before + (after - before) * ((at - from) / (to - from)) as f32
            }
            (Some((_, gain)), None) => gain,
            (None, first) => first.map_or(1.0, |(_, gain)| *gain),
        }
    }
}

fn volume(gain: f32) -> Arc<dyn StyleSource> {
    Arc::new(FixedStyle(VisualStyle::default(), gain))
}

fn keys(points: &[(f64, f32)]) -> Arc<dyn StyleSource> {
    Arc::new(Keys(points.to_vec()))
}

fn montage(rate: u32, clips: Vec<AudioClip>) -> Timeline {
    let mut montage = timeline(Vec::new());
    montage.audio.sample_rate = rate;
    montage.audio_clips = clips;
    montage
}

fn track(id: u64, height: usize, gain: f32, balance: f32) -> AudioTrack {
    AudioTrack {
        id,
        height,
        gain,
        balance: Balance::new(balance),
        effects: Effects::default(),
        automation: GainCurve::default(),
    }
}

fn layer(gain: f32, effects: Vec<AudioEffect>) -> AudioLayer {
    AudioLayer {
        id: 90,
        height: 1,
        range: range(0.1, 0.5),
        style: volume(gain),
        effects: effects.into(),
        fade_in: MediaTime::ZERO,
        fade_out: MediaTime::ZERO,
    }
}

/// Два клипа на нижней дорожке внахлёст, третий на верхней.
fn three_clips(rate: u32) -> Vec<AudioClip> {
    let mut first = audio_clip(1, noise(rate, 1), 0.0, 0.4, 0.5);
    first.style = volume(0.5);
    let second = audio_clip(2, noise(rate, 2), 0.3, 0.8, 1.25);
    let mut above = audio_clip(3, noise(rate, 3), 0.1, 0.65, 2.0);
    above.height = 1;
    vec![first, second, above]
}

/// Составной клип с монтажом `inner`, который начинается с самого начала.
fn compound(id: u64, mut inner: Timeline, length: f64) -> AudioClip {
    inner.duration = seconds(length);
    let mut outer = audio_clip(id, PathBuf::new(), 0.0, length, 0.0);
    outer.segment.material = Material::Montage(Arc::new(inner));
    outer
}

/// Разгон от половины обычной скорости до двойной.
fn accelerating(pitch: Pitch) -> AudioClip {
    let mut clip = audio_clip(1, noise(48_000, 1), 0.0, 0.8, 1.0);
    clip.segment.pitch = pitch;
    let stretch = |offset, source, speed| Stretch {
        offset: seconds(offset),
        source: seconds(source),
        speed,
    };
    clip.segment.pace = Pace::Varying(
        vec![
            stretch(0.0, 1.0, 0.5),
            stretch(0.3, 1.15, 1.0),
            stretch(0.5, 1.35, 2.0),
        ]
        .into(),
    );
    clip
}

fn case(name: &str, timeline: Timeline, agreement: Agreement, golden: Golden) -> SoundCase {
    SoundCase {
        name: format!("{name}, {} Гц", timeline.audio.sample_rate),
        timeline,
        range: range(0.0, 0.7),
        agreement,
        golden,
    }
}

/// Монтажи, звук которых складывается и умножается без единого фильтра.
fn plain_cases(rate: u32, [sum, turned, nested, middle]: [u64; 4]) -> Vec<SoundCase> {
    let mut tracks = montage(rate, three_clips(rate));
    tracks.audio_tracks = vec![track(70, 0, 0.8, 0.0), track(71, 1, 0.6, -0.5)];
    let mut backward = montage(rate, three_clips(rate));
    for clip in &mut backward.audio_clips {
        clip.segment.source_start = seconds(3.0);
        clip.segment.pace = steady(-1);
    }
    let inside = montage(rate, vec![compound(8, tracks.clone(), 0.8)]);
    let outside = montage(rate, vec![compound(9, inside, 0.8)]);
    let mut late = case(
        "с середины",
        tracks.clone(),
        Agreement::Exact,
        Golden::Bits(middle),
    );
    // Кадр 30 к/с посреди клипов.
    late.range = range(1.0 / 6.0, 0.5);
    vec![
        case(
            "дорожки и клипы",
            tracks,
            Agreement::Exact,
            Golden::Bits(sum),
        ),
        case("назад", backward, Agreement::Exact, Golden::Bits(turned)),
        case(
            "вложенный дважды",
            outside,
            Agreement::Exact,
            Golden::Bits(nested),
        ),
        late,
    ]
}

/// Громкость, которая меняется сама: ключи, спады и автоматика дорожки.
fn moving_gain(rate: u32, parts: [f64; PARTS]) -> SoundCase {
    let mut clips = three_clips(rate);
    clips[0].style = keys(&[(0.0, 0.2), (0.2, 1.0), (0.25, 0.4)]);
    clips[1].fade_in = seconds(0.1);
    clips[1].fade_out = seconds(0.3);
    clips[2].style = keys(&[(0.1, 1.0), (0.6, 0.0)]);
    clips[2].fade_in = seconds(0.05);
    let mut moving = montage(rate, clips);
    let point = |at, db| GainPoint {
        at: seconds(at),
        db,
    };
    let mut quieter = track(70, 0, 1.0, 0.0);
    quieter.automation = GainCurve::new(vec![point(0.1, 0.0), point(0.4, -9.0)]);
    moving.audio_tracks = vec![quieter];
    let golden = Golden::Numbers {
        parts,
        tolerance: OWN_MATH,
    };
    case(
        "ключи, спады и автоматика",
        moving,
        Agreement::CurveError,
        golden,
    )
}

/// Скорость, лимитер, эффекты и чужая частота: по одному месту на каждую цепочку.
fn processed_cases() -> Vec<SoundCase> {
    const RATE: u32 = 48_000;
    let numbers = |parts, tolerance| Golden::Numbers { parts, tolerance };
    let one = |clip| montage(RATE, vec![clip]);
    let source = || audio_clip(1, noise(RATE, 1), 0.0, 0.8, 0.5);
    let equalizer = AudioEffect::Equalizer {
        low_db: 6.0,
        mid_db: -9.0,
        high_db: 3.0,
    };
    let compressor = AudioEffect::Compressor {
        threshold_db: -30.0,
        ratio: 4.0,
    };

    let mut overloaded = source();
    overloaded.style = keys(&[(0.0, 1.0), (0.3, 12.0), (0.5, 2.0)]);
    let mut double = source();
    double.segment.pace = steady(2);
    let mut shaped = source();
    shaped.effects = vec![equalizer, compressor].into();
    let mut filtered = montage(RATE, three_clips(RATE));
    let mut low = track(70, 0, 0.7, 0.0);
    low.effects = vec![AudioEffect::HighPass {
        frequency_hz: 900.0,
    }]
    .into();
    filtered.audio_tracks = vec![low];
    let mut quiet_layer = montage(RATE, three_clips(RATE));
    quiet_layer.audio_layers = vec![layer(0.5, Vec::new())];
    let mut muffled = quiet_layer.clone();
    muffled.audio_layers = vec![layer(
        1.5,
        vec![AudioEffect::LowPass {
            frequency_hz: 3000.0,
        }],
    )];
    let mut moving_layer = quiet_layer.clone();
    let mut moving = layer(1.0, Vec::new());
    moving.style = keys(&[(0.1, 0.1), (0.3, 0.8), (0.4, 0.3)]);
    moving.fade_in = seconds(0.06);
    moving.fade_out = seconds(0.02);
    moving_layer.audio_layers = vec![moving];
    let foreign = audio_clip(1, noise(44_100, 1), 0.0, 0.8, 0.5);

    vec![
        case(
            "разгон с прежней высотой",
            one(accelerating(Pitch::Keep)),
            Agreement::Exact,
            numbers([-0.0112216, -0.1049185, 0.0838008, 0.0017498], OWN_MATH),
        ),
        case(
            "разгон вместе с высотой",
            one(accelerating(Pitch::FollowSpeed)),
            Agreement::Exact,
            numbers([-0.0062128, 0.0194973, 0.1080226, -0.0306992], OWN_MATH),
        ),
        case(
            "перегруз",
            one(overloaded),
            Agreement::CurveError,
            numbers([0.2701644, 0.4751280, -0.9235829, -0.0569621], OWN_MATH),
        ),
        case(
            "слой без эффектов",
            quiet_layer,
            Agreement::Exact,
            Golden::Bits(0xd227_bb28_2458_f070),
        ),
        case(
            "слой со спадами и ключами",
            moving_layer,
            Agreement::CurveError,
            numbers([0.1145308, -0.0638088, -0.2134034, -0.2205568], OWN_MATH),
        ),
        case(
            "вдвое быстрее",
            one(double),
            Agreement::Exact,
            numbers(
                [-0.0304504, -0.1247901, 0.0974123, -0.2206626],
                FFMPEG_FILTER,
            ),
        ),
        case(
            "эффекты клипа",
            one(shaped),
            Agreement::Exact,
            numbers(
                [0.0288835, 0.0317940, -0.0797164, -0.0160591],
                FFMPEG_FILTER,
            ),
        ),
        case(
            "эффект дорожки",
            filtered,
            Agreement::Exact,
            numbers(
                [0.1472216, -0.0184013, -0.1580800, -0.1749238],
                FFMPEG_FILTER,
            ),
        ),
        case(
            "слой с эффектом",
            muffled,
            Agreement::Exact,
            numbers(
                [0.0595398, -0.0843405, -0.2608922, -0.2205568],
                FFMPEG_FILTER,
            ),
        ),
        case(
            "файл другой частоты",
            one(foreign),
            Agreement::Exact,
            numbers(
                [0.1095631, 0.1845214, -0.2096849, -0.1209486],
                FFMPEG_FILTER,
            ),
        ),
    ]
}

/// Весь набор. Эталоны записаны до перемен в звуке: меняется число — изменился и звук.
fn cases() -> Vec<SoundCase> {
    let plain = [
        [
            0xb088_bb55_fd5d_5e87,
            0x33a6_c8e0_e264_65c6,
            0xb088_bb55_fd5d_5e87,
            0x8caa_c581_2004_3dfd,
        ],
        [
            0xe0e0_2ae6_19c4_cdeb,
            0x083f_d62c_c0ac_f790,
            0xe0e0_2ae6_19c4_cdeb,
            0x31d4_050a_a88f_54e8,
        ],
        [
            0x3988_3ca6_51dc_b8cd,
            0x7647_1cd7_cdfc_68e1,
            0x3988_3ca6_51dc_b8cd,
            0x380c_696b_7f1b_2c9a,
        ],
    ];
    let moving = [
        [0.1397992, -0.0055166, 0.0767161, -0.0586866],
        [0.0881528, 0.0158725, -0.1043711, -0.0402459],
        [0.0420742, -0.0062284, -0.0363357, -0.0340652],
    ];
    let mut cases = processed_cases();
    for ((rate, plain), moving) in RATES.into_iter().zip(plain).zip(moving) {
        cases.extend(plain_cases(rate, plain));
        cases.push(moving_gain(rate, moving));
    }
    cases
}

/// Что не так со звуком; пусто — всё на месте.
fn complaint(case: &SoundCase, sound: &[f32]) -> Option<String> {
    let name = &case.name;
    match case.golden {
        Golden::Bits(golden) => {
            let bits = bits_of(sound);
            (bits != golden).then(|| format!("{name}: {bits:#018x}"))
        }
        Golden::Numbers { parts, tolerance } => {
            let numbers = numbers_of(sound);
            let apart = numbers.iter().zip(parts);
            let worst = apart
                .map(|(one, other)| (one - other).abs())
                .fold(0.0, f64::max);
            (worst > tolerance).then(|| format!("{name}: {numbers:.7?}, расхождение {worst:.1e}"))
        }
    }
}

#[test]
fn montages_sound_as_they_always_did() {
    let complaints: Vec<_> = cases()
        .iter()
        .filter_map(|case| {
            let sound = case.as_exported();
            let loudest = sound.iter().fold(0.0f32, |top, one| top.max(one.abs()));
            assert!(loudest > 0.05, "{}: тишину сверять незачем", case.name);
            complaint(case, &sound)
        })
        .collect();
    assert!(complaints.is_empty(), "{}", complaints.join("\n"));
}

/// Слышно при игре и попало в файл одно и то же, отсчёт в отсчёт.
#[test]
fn the_player_and_the_file_carry_the_same_samples() {
    for case in cases() {
        let (played, exported) = (case.as_played(), case.as_exported());
        assert_eq!(played.len(), exported.len(), "{}", case.name);
        let apart = played.iter().zip(&exported);
        let (at, worst) = apart
            .map(|(played, exported)| (played - exported).abs())
            .enumerate()
            .fold(
                (0, 0.0),
                |worst, next| {
                    if next.1 > worst.1 { next } else { worst }
                },
            );
        let limit = case.agreement.limit();
        assert!(
            worst <= limit,
            "{}: расхождение {worst:.1e} в значении {at}, можно {limit:.1e}",
            case.name
        );
    }
}

/// Сведение живёт весь сеанс, и второй пуск звучит на нём как первый: ни фильтр, ни лимитер, ни
/// громкость не начинают с того, на чём кончился прошлый.
#[test]
fn a_montage_played_again_sounds_the_same() {
    for case in cases() {
        assert!(case.as_replayed() == case.as_played(), "{}", case.name);
    }
}

/// С какого отсчёта ни начни, слышно то же, что и подряд с самого начала. Отсчёт на 32, 96 и
/// 192 кГц — дробное число тиков, и по дороге через тики терялся именно он.
#[test]
fn a_start_from_any_sample_continues_the_whole() {
    for rate in [32_000, 44_100, 48_000, 96_000, 192_000] {
        let mut whole = plain_cases(rate, [0; 4]).remove(0);
        let sound = whole.as_exported();
        for first in [1, 3, 4801, 12_346, 12_347] {
            whole.range.start = MediaTime::from_samples(first, rate);
            let expected = &sound[first as usize * 2..];
            for heard in [whole.as_exported(), whole.as_played()] {
                assert!(heard == expected, "{rate} Гц с отсчёта {first}");
            }
        }
    }
}

/// Монтаж, сыгранный назад, — тот же звук с конца, до бита и на стыках кусков.
#[test]
fn the_montage_played_backward_mirrors_itself() {
    for rate in RATES {
        for case in plain_cases(rate, [0; 4]) {
            let mut backward = case.as_played_backward();
            backward.reverse();
            let (moments, _) = backward.as_chunks_mut::<2>();
            moments.iter_mut().for_each(|moment| moment.reverse());
            assert!(backward == case.as_exported(), "{}", case.name);
        }
    }
}
