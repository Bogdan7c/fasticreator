//! Сведение целиком: дорожки, общий выход и индикаторы.
use super::*;

/// Столько отсчётов громкость идёт к новому значению.
const RAMP_LENGTH: usize = super::super::ramp::RAMP;

/// Ровный уровень 0,5 в обоих каналах: множители видны прямо в отсчётах.
fn steady_level() -> PathBuf {
    media(
        "half.wav",
        "-f lavfi -i aevalsrc=0.5|0.5:s=48000:d=4 -c:a pcm_f32le",
    )
}

fn on_track(id: u64, height: usize) -> AudioClip {
    let mut clip = audio_clip(id, steady_level(), 0.0, 4.0, 0.0);
    clip.height = height;
    clip
}

fn track(id: u64, height: usize, gain: f32, position: f32) -> AudioTrack {
    AudioTrack {
        effects: Default::default(),
        id,
        height,
        gain,
        balance: Balance::new(position),
        automation: GainCurve::default(),
    }
}

/// Оба канала вперемежку с начала монтажа.
fn stereo(mixer: &mut AudioMixer, timeline: &Timeline, from: i64, frames: usize) -> Vec<f32> {
    let mut heard = vec![0.0; frames * 2];
    assert_eq!(
        mixer.mix(timeline, timeline.audio, from, &mut heard),
        vec![]
    );
    heard
}

#[test]
fn track_volume_and_balance_act_on_every_clip_of_the_track_only() {
    let mut montage = with_clips(vec![on_track(1, 0), on_track(2, 0), on_track(3, 1)]);
    montage.audio_tracks = vec![track(70, 0, 0.5, 0.0), track(71, 1, 0.4, 1.0)];
    let mut mixer = AudioMixer::new();
    let heard = stereo(&mut mixer, &montage, 0, 4800);
    // Две половинки первой дорожки вполсилы и вторая дорожка, сдвинутая вправо до упора.
    close(heard[2000], 0.5, 1e-6);
    close(heard[2001], 0.7, 1e-6);
    let mut levels = mixer.take_levels();
    levels.tracks.sort_by_key(|level| level.track);
    let peaks: Vec<_> = levels.tracks.iter().map(|level| level.peaks).collect();
    close(peaks[0][0], 0.5, 1e-6);
    assert_eq!(peaks[1][0], 0.0);
    close(peaks[1][1], 0.2, 1e-6);
    close(levels.output[1], 0.7, 1e-6);
    assert_eq!(levels.reduction_db, 0.0);
    assert_eq!(mixer.take_levels(), SoundLevels::default(), "забрали всё");
}

/// Эффект дорожки меняет сумму её клипов, соседнюю дорожку не трогает и не замечает, какими
/// кусками его читают.
#[test]
fn track_effects_change_the_whole_track_and_nothing_else() {
    let mut second = on_track(2, 0);
    second.range = range(1.0, 2.0);
    let mut montage = with_clips(vec![on_track(1, 0), second, on_track(3, 1)]);
    let mut voice = track(70, 0, 1.0, 0.0);
    // Срез низких частот убирает постоянный уровень целиком.
    voice.effects = vec![AudioEffect::HighPass {
        frequency_hz: 200.0,
    }]
    .into();
    montage.audio_tracks = vec![voice, track(71, 1, 0.5, 0.0)];
    let whole = stereo(&mut AudioMixer::new(), &montage, 0, 96_000);
    close(whole[40_000], 0.25, 1e-3);
    close(whole[2 * 90_000], 0.25, 1e-3);
    let mut mixer = AudioMixer::new();
    let mut pieces = Vec::new();
    for length in [700, 4800, 20_000, 70_500] {
        pieces.extend(stereo(
            &mut mixer,
            &montage,
            pieces.len() as i64 / 2,
            length,
        ));
    }
    assert!(
        whole
            .iter()
            .zip(&pieces)
            .all(|(one, other)| (one - other).abs() < 1e-5)
    );

    // Эффект сняли на ходу: дорожка снова звучит как есть.
    montage.audio_tracks[0].effects = Vec::new().into();
    let plain = stereo(&mut mixer, &montage, 96_000, 9600);
    close(plain[9000], 0.75, 1e-3);
}

/// Автоматика ведёт громкость дорожки по кривой, без ступенек и одинаково с любого места.
#[test]
fn a_track_follows_its_automatic_curve() {
    let mut montage = with_clips(vec![on_track(1, 0), on_track(2, 1)]);
    let mut music = track(70, 0, 0.5, 0.0);
    let point = |at, db| GainPoint {
        at: seconds(at),
        db,
    };
    music.automation = GainCurve::new(vec![point(1.0, 0.0), point(1.5, -12.0)]);
    montage.audio_tracks = vec![music, track(71, 1, 0.0, 0.0)];
    let heard = stereo(&mut AudioMixer::new(), &montage, 0, 96_000);
    let left: Vec<f32> = heard.iter().step_by(2).copied().collect();
    close(left[40_000], 0.25, 1e-5);
    close(left[60_000], 0.25 * 0.501, 2e-3);
    close(left[90_000], 0.25 * 0.2512, 1e-4);
    let steps = left.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    assert!(steps.fold(0.0, f32::max) < 1e-4);
    let sought = stereo(&mut AudioMixer::new(), &montage, 60_000, 4800);
    for (sought, whole) in sought.iter().zip(&heard[120_000..]).skip(2 * RAMP_LENGTH) {
        close(*sought, f64::from(*whole), 2e-4);
    }
}

#[test]
fn moving_a_fader_during_playback_makes_no_click() {
    let mut montage = with_clips(vec![on_track(1, 0)]);
    let mut mixer = AudioMixer::new();
    montage.audio_tracks = vec![track(70, 0, 1.0, 0.0)];
    let mut heard = stereo(&mut mixer, &montage, 0, 4800);
    montage.audio_tracks[0].gain = 0.2;
    montage.master.gain = 0.5;
    heard.extend(stereo(&mut mixer, &montage, 4800, 4800));
    let left: Vec<f32> = heard.iter().step_by(2).copied().collect();
    let step = left.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    assert!(step.fold(0.0, f32::max) < 0.01);
    close(left[9000], 0.05, 1e-6);
}

/// Выключить дорожку и вернуть её посреди волны можно без щелчка, а пока она молчит, её файл
/// не читается: сломанный не мешает.
#[test]
fn silenced_track_fades_out_rests_and_fades_in() {
    let mut montage = with_clips(vec![on_track(1, 0)]);
    let mut mixer = AudioMixer::new();
    let mut heard = Vec::new();
    for (block, gain) in [1.0, 0.0, 0.0, 1.0].into_iter().enumerate() {
        montage.audio_tracks = vec![track(70, 0, gain, 0.0)];
        heard.extend(stereo(&mut mixer, &montage, block as i64 * 4800, 4800));
    }
    let left: Vec<f32> = heard.iter().step_by(2).copied().collect();
    let steps = left.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    assert!(steps.fold(0.0, f32::max) < 0.01);
    assert_eq!(left[12_000], 0.0);
    close(left[19_000], 0.5, 1e-6);

    let missing = audio_clip(1, PathBuf::from("нет-такого.wav"), 0.0, 4.0, 0.0);
    let mut silent = with_clips(vec![missing]);
    silent.audio_tracks = vec![track(70, 0, 0.0, 0.0)];
    assert!(
        stereo(&mut AudioMixer::new(), &silent, 0, 4800)
            .iter()
            .all(|sample| *sample == 0.0)
    );
}

#[test]
fn overload_is_limited_smoothly_and_reported() {
    let clips = (1..=3).map(|id| on_track(id, 0)).collect();
    let mut montage = with_clips(clips);
    let mut mixer = AudioMixer::new();
    let heard = stereo(&mut mixer, &montage, 0, 9600);
    assert!(heard.iter().all(|sample| (0.999..=1.0).contains(sample)));
    // Полтора вместо единицы — это 3,5 дБ лишних.
    close(mixer.take_levels().reduction_db, 3.52, 0.01);

    montage.master.ceiling = 0.8;
    let heard = stereo(&mut AudioMixer::new(), &montage, 0, 9600);
    assert!(heard.iter().all(|sample| (0.799..=0.8).contains(sample)));
}

/// Запас до предела держится и между отсчётами: их пики волну не показывают.
#[test]
fn a_ceiling_with_headroom_holds_between_the_samples() {
    // Четверть частоты дискретизации со сдвигом фазы: отсчёты на 3 дБ ниже настоящего пика.
    let wave = media(
        "between-samples.wav",
        "-f lavfi -i aevalsrc='sin(PI/2*(n+0.5))|sin(PI/2*(n+0.5))':s=48000:d=2 -c:a pcm_f32le",
    );
    let mut montage = with_clips(vec![audio_clip(1, wave, 0.0, 2.0, 0.0)]);
    let highest = |montage: &Timeline| {
        let heard = stereo(&mut AudioMixer::new(), montage, 0, 48_000);
        heard[4800..]
            .iter()
            .fold(0f32, |peak, value| peak.max(value.abs()))
    };
    close(highest(&montage), 0.707, 0.002);
    montage.master.ceiling = 0.891;
    close(highest(&montage), 0.707 * 0.891, 0.01);
}

/// Индикатор громкости показывает то, что вышло, и начинает заново с нового места.
#[test]
fn the_output_reports_how_loud_it_sounds() {
    let montage = with_clips(vec![audio_clip(1, tone(1000), 0.0, 4.0, 0.0)]);
    let mut mixer = AudioMixer::new();
    stereo(&mut mixer, &montage, 0, 48_000 * 3);
    let loudness = mixer.take_levels().loudness;
    let (long, short) = (loudness.integrated.unwrap(), loudness.short_term.unwrap());
    assert!((long - short).abs() < 0.2, "{long} и {short}");
    stereo(&mut mixer, &montage, 48_000 * 60, 4800);
    assert_eq!(mixer.take_levels().loudness, Loudness::default());
}

/// Синус громче предела остаётся синусом: срез верхушек дал бы лишние частоты.
#[test]
fn limited_tone_stays_a_clean_tone() {
    let mut loud = audio_clip(1, tone(440), 0.0, 3.0, 0.0);
    loud.style = Arc::new(FixedStyle(VisualStyle::default(), 20.0));
    let heard = listen(&mut AudioMixer::new(), &with_clips(vec![loud]), 0.5, 1.0);
    let part = |turns: f64| {
        let wave = |index: usize| std::f64::consts::TAU * 440.0 * turns * index as f64 / 48_000.0;
        let (mut sine, mut cosine) = (0.0, 0.0);
        for (index, sample) in heard.iter().enumerate() {
            sine += f64::from(*sample) * wave(index).sin();
            cosine += f64::from(*sample) * wave(index).cos();
        }
        sine.hypot(cosine)
    };
    assert!(part(3.0) < part(1.0) * 0.01, "третья гармоника слышна");
}

#[test]
fn tracks_keep_their_volume_under_a_layer_and_inside_a_compound() {
    let mut beneath = with_clips(vec![on_track(1, 0)]);
    beneath.audio_tracks = vec![track(70, 0, 0.5, 0.0)];
    beneath.duration = seconds(4.0);
    let mut layered = beneath.clone();
    // Слой без эффектов: сведение идёт через него, а звук не меняется.
    layered.audio_layers = vec![layer(9, 1, 0.0, 4.0, Vec::new())];
    let mut mixer = AudioMixer::new();
    close(stereo(&mut mixer, &layered, 0, 4800)[4000], 0.25, 1e-6);
    let levels = mixer.take_levels();
    assert_eq!(levels.tracks.len(), 1);
    close(levels.tracks[0].peaks[0], 0.25, 1e-6);

    // Общий выход вложенного монтажа не действует: он у проекта один.
    beneath.master.gain = 0.1;
    let mut outer = audio_clip(5, PathBuf::new(), 0.0, 4.0, 0.0);
    outer.segment.material = Material::Montage(Arc::new(beneath));
    let mut mixer = AudioMixer::new();
    let nested = with_clips(vec![outer]);
    close(stereo(&mut mixer, &nested, 0, 4800)[4000], 0.25, 1e-6);
    assert_eq!(mixer.take_levels().tracks, vec![]);
}

/// Короткий спад слоя и ключи его громкости идут прямой: ни одной ступеньки круче её самой.
#[test]
fn a_short_fade_of_a_layer_has_no_steps() {
    /// Громкость растёт с нуля до единицы за сотую долю секунды, начиная с первой секунды.
    #[derive(Debug)]
    struct Rise;
    impl StyleSource for Rise {
        fn visual_at(&self, _at: Moment<'_>) -> VisualStyle {
            VisualStyle::default()
        }
        fn gain_at(&self, at: MediaTime) -> f32 {
            ((at.as_secs_f64() - 1.0) * 100.0).clamp(0.0, 1.0) as f32
        }
    }
    const FADE: f64 = 0.01;
    /// На столько меняется уровень 0,5 за отсчёт такого спада.
    const SLOPE: f32 = 0.5 / 480.0;
    let mut faded = layer(9, 1, 1.0, 1.5, Vec::new());
    faded.style = Arc::new(FixedStyle(VisualStyle::default(), 0.0));
    faded.fade_in = seconds(FADE);
    faded.fade_out = seconds(FADE);
    let mut keyed = layer(9, 1, 0.0, 4.0, Vec::new());
    keyed.style = Arc::new(Rise);
    for (name, layer, silent) in [("спад", faded, 60_000), ("ключи", keyed, 40_000)] {
        let mut montage = with_clips(vec![on_track(1, 0)]);
        montage.audio_layers = vec![layer];
        let heard = stereo(&mut AudioMixer::new(), &montage, 0, 96_000);
        let left: Vec<f32> = heard.iter().step_by(2).copied().collect();
        assert_eq!(left[silent], 0.0, "{name}");
        close(left[90_000], 0.5, 1e-6);
        let steepest = left.windows(2).map(|pair| (pair[1] - pair[0]).abs());
        let steepest = steepest.fold(0.0, f32::max);
        assert!(steepest < SLOPE * 1.01, "{name}: {steepest} при {SLOPE}");
    }
}

/// Громкость клипа сменили во время звучания: ступеньки, то есть щелчка, нет.
#[test]
fn a_new_clip_volume_is_reached_without_a_click() {
    let mut montage = with_clips(vec![on_track(1, 0)]);
    let mut mixer = AudioMixer::new();
    let before = stereo(&mut mixer, &montage, 0, 4800);
    montage.audio_clips[0].style = Arc::new(FixedStyle(VisualStyle::default(), 0.1));
    let after = stereo(&mut mixer, &montage, 4800, 4800);
    let heard: Vec<f32> = before.iter().chain(&after).step_by(2).copied().collect();
    let largest = heard.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    assert!(largest.fold(0.0, f32::max) < 0.45 / RAMP_LENGTH as f32 * 1.5);
    close(*heard.last().unwrap(), 0.05, 1e-6);
    // С нового места переходить не от чего: громкость сразу новая.
    montage.audio_clips[0].style = Arc::new(FixedStyle(VisualStyle::default(), 1.0));
    close(stereo(&mut mixer, &montage, 96_000, 100)[0], 0.5, 1e-6);
}

/// Один испорченный отсчёт в файле не глушит ни звук, ни измеритель громкости.
#[test]
fn a_broken_sample_does_not_silence_the_rest() {
    let path = media(
        "one-nan.wav",
        "-f lavfi -i aevalsrc=if(eq(n\\,1000)\\,0/0\\,0.3*sin(2*PI*440*t)):s=48000:d=4 -ac 1 -c:a pcm_f32le",
    );
    let mut clip = audio_clip(1, path, 0.0, 4.0, 0.0);
    clip.height = 0;
    let montage = with_clips(vec![clip]);
    let mut mixer = AudioMixer::new();
    let heard = stereo(&mut mixer, &montage, 0, 150_000);
    assert!(heard.iter().all(|value| value.is_finite()));
    let loudness = mixer.take_levels().loudness.integrated.unwrap();
    assert!((-20.0..-5.0).contains(&loudness), "{loudness}");
}
