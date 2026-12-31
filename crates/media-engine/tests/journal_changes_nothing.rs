//! Журнал только смотрит: кадры и звук с ним и без него одинаковы до бита. Отдельная программа: первый прогон обязан
//! пройти, пока журнала у процесса ещё нет.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{footage, montage, plain, raw_pictures};
use gpu::Gpu;
use media_engine::{
    audio::{AudioMixer, GraphSettings, SoundWorkshop, TrackGraph, Urgency},
    journal,
    render::{FrameRenderer, RenderPace},
    test_support::*,
    timeline::*,
};
use sound::{Graph, Id, Link, NodeKey, Origin, Passage, Score, built_in_node};
use std::{collections::BTreeSet, num::NonZeroUsize, sync::Arc, time::Duration};
use trace::{FrameTrace, Level, Limits, PlanId, Recorder, Subsystem};

const PATIENCE: Duration = Duration::from_secs(20);
/// Отсчётов в одном куске сведения.
const BLOCK: usize = 512;

/// Снятое с эффектом, над ним полупрозрачная заливка, а звук идёт через граф на видеокарте.
fn scene(gpu: &Gpu) -> Timeline {
    let mut filmed = footage(1, raw_pictures(), 0.0, 2.0);
    filmed.effects = vec![effect("gaussian_blur", &[])].into();
    let mut tint = plain(2, 0.5, 2.0);
    let style = VisualStyle {
        opacity: 0.4,
        ..VisualStyle::default()
    };
    tint.style = Arc::new(FixedStyle(style, 1.0));
    let mut scene = montage(vec![filmed]);
    scene.visual_tracks.push(VisualTrack {
        clips: vec![tint],
        ..VisualTrack::default()
    });
    let tone = media(
        "journal-tone.wav",
        "-f lavfi -i sine=f=300:r=48000:d=6 -ac 2 -c:a pcm_s16le",
    );
    scene.audio_clips = vec![audio_clip(3, tone, 0.0, 6.0, 0.0)];
    let key = NodeKey(1);
    let delay = built_in_node(Id::new("delay").unwrap()).unwrap().clone();
    let graph = Graph {
        nodes: vec![(key, delay)],
        links: vec![Link {
            from: Origin::Entry,
            to: key,
            port: Id::new("input").unwrap(),
            passage: Passage::Instant,
        }],
        exit: key,
    };
    let workshop = SoundWorkshop::on_card(gpu.clone(), GraphSettings::default());
    let show = TrackGraph::new(workshop.prepare(&graph).unwrap(), Score::default()).unwrap();
    scene.audio_tracks = vec![AudioTrack {
        id: 1,
        height: 0,
        gain: 1.0,
        balance: Balance::CENTER,
        effects: vec![AudioEffect::Graph(show)].into(),
        automation: GainCurve::default(),
    }];
    scene
}

/// Пиксели кадров подряд и звук под ними.
fn play(gpu: &Gpu, scene: &Arc<Timeline>) -> (Vec<Vec<u8>>, Vec<f32>) {
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    let plan = PlanId::fresh();
    let mut pictures = Vec::new();
    for index in 0..24 {
        renderer.work_for(FrameTrace::ordered(Some(plan)));
        let at = scene.frame_rate.frame_start(index);
        let frame = renderer.render(scene, at, CANVAS).unwrap();
        assert_eq!(frame.issues, []);
        gpu.wait(frame.submission.unwrap(), PATIENCE).unwrap();
        pictures.push(read_pixels(&frame).tight());
    }
    let mut mixer = AudioMixer::new();
    mixer.set_urgency(Urgency::File);
    let mut sound = vec![0.0; 48_000 * 2];
    let frames = scene.frame_rate.frame_start(24).to_samples(48_000) as usize;
    sound.truncate(frames * 2);
    let blocks = sound.chunks_mut(BLOCK * 2).enumerate();
    for (index, block) in blocks {
        let start = (index * BLOCK) as i64;
        assert_eq!(mixer.mix(scene, scene.audio, start, block), []);
    }
    gpu.wait_idle(PATIENCE).unwrap();
    (pictures, sound)
}

#[test]
fn frames_and_sound_are_the_same_to_the_bit_at_every_level() {
    let gpu = gpu();
    let scene = Arc::new(scene(&gpu));
    let unwatched = play(&gpu, &scene);
    assert!(
        unwatched.0.windows(2).any(|pair| pair[0] != pair[1]),
        "картинка живая"
    );
    assert!(
        unwatched.1.iter().any(|sample| sample.abs() > 0.05),
        "звук есть"
    );

    let records_per_thread = NonZeroUsize::new(1 << 15).unwrap();
    let recorder = Recorder::new(Limits {
        memory_bytes: Limits::memory_for(8, records_per_thread),
        records_per_thread,
    });
    trace::install(recorder.unwrap()).unwrap();
    let recorder = trace::installed().unwrap();
    let mut before = 0;
    for level in [
        Level::Off,
        Level::Events,
        Level::Telemetry,
        Level::FrameSnapshot,
        Level::Trace,
    ] {
        recorder.set_every_level(level);
        assert!(
            play(&gpu, &scene) == unwatched,
            "{level:?} изменил кадры или звук"
        );
        let written = recorder.status().written - before;
        before += written;
        // Молчавший журнал ничего бы не доказал.
        assert_eq!(written > 0, level > Level::Off, "{level:?}: {written}");
    }
    let told = recorder.last(Duration::from_secs(600));
    // Подробности внутри кадра называют оба клипа сцены.
    let laid = told.records().filter(|record| record.is(&journal::LAY));
    let laid: BTreeSet<String> = laid
        .filter_map(|record| record.value("clip"))
        .map(|clip| format!("{:?}", clip.number))
        .collect();
    assert_eq!(laid, ["Whole(1)", "Whole(2)"].map(str::to_owned).into());
    for subsystem in [Subsystem::Card, Subsystem::Decoding, Subsystem::Sound] {
        let mut records = told.records();
        assert!(
            records.any(|record| record.subsystem() == subsystem),
            "{subsystem:?}"
        );
    }
}
