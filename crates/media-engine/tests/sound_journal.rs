//! Журнал звука графа. Отдельная программа: журнал у процесса один на всех.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use media_engine::{
    audio::{AudioMixer, GraphSettings, SoundWorkshop, TrackGraph, Urgency},
    time::{FrameRate, MediaTime},
    timeline::*,
};
use sound::{Graph, Id, NodeKey, Score, built_in_node};
use std::num::NonZeroUsize;
use trace::{Level, Limits, Recorder, Subsystem};

/// Монтаж из одной дорожки, на которой звучит тон.
fn montage() -> Timeline {
    let key = NodeKey(1);
    let sine = built_in_node(Id::new("sine").unwrap()).unwrap().clone();
    let graph = Graph {
        nodes: vec![(key, sine)],
        links: Vec::new(),
        exit: key,
    };
    let workshop = SoundWorkshop::on_processor(GraphSettings::default());
    let show = TrackGraph::new(workshop.prepare(&graph).unwrap(), Score::default()).unwrap();
    let track = AudioTrack {
        id: 1,
        height: 0,
        gain: 1.0,
        balance: Balance::CENTER,
        effects: vec![AudioEffect::Graph(show)].into(),
        automation: GainCurve::default(),
    };
    let canvas = PixelSize {
        width: 640,
        height: 360,
    };
    Timeline {
        canvas,
        material_frame: canvas,
        frame_rate: FrameRate {
            numerator: 30,
            denominator: 1,
        },
        audio: AudioFormat {
            sample_rate: 48_000,
            channels: 2,
        },
        duration: MediaTime::from_secs_f64(5.0),
        after_end: AfterEnd::Empty,
        visual_tracks: Vec::new(),
        felt_tracks: Vec::new(),
        audio_tracks: vec![track],
        master: MasterOutput::default(),
        audio_clips: Vec::new(),
        audio_layers: Vec::new(),
        contents: Default::default(),
        echoes: Vec::new(),
    }
}

fn play(montage: &Timeline) -> Vec<f32> {
    let mut mixer = AudioMixer::new();
    mixer.set_urgency(Urgency::Live);
    let mut sound = vec![0.0; 48_000 * 4];
    assert_eq!(mixer.mix(montage, montage.audio, 0, &mut sound), vec![]);
    sound
}

/// Читатель журнала не пришёл ни разу, и кольцо переполнилось во много раз. Пропали старые записи, и журнал сам
/// говорит сколько, а звук тот же до бита, что и без журнала.
#[test]
fn a_reader_who_never_comes_loses_records_and_not_the_sound() {
    let montage = montage();
    let unwatched = play(&montage);
    assert!(unwatched.iter().any(|sample| sample.abs() > 0.1));
    let records = NonZeroUsize::new(16).unwrap();
    let recorder = Recorder::new(Limits {
        memory_bytes: Limits::memory_for(1, records),
        records_per_thread: records,
    })
    .unwrap();
    recorder.set_level(Subsystem::Sound, Level::Trace);
    trace::install(recorder.clone()).unwrap();
    assert!(play(&montage) == unwatched);
    let losses = recorder.losses();
    assert!(!losses.is_empty(), "переполнение не замечено");
    let kept = recorder.last(std::time::Duration::from_secs(60));
    let sound = kept
        .records()
        .filter(|record| record.subsystem() == Subsystem::Sound);
    assert!((1..=records.get()).contains(&sound.count()));
}
