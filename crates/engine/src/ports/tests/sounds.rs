//! Звук отсчётами: те же, что лягут в файл, начатый с этого места.
use super::*;
use media_engine::{
    audio::AudioMixer,
    test_support::media,
    timeline::{AudioFormat, Timeline},
};

pub(super) const TO_HEAR: [Right; 2] = [Right::ReadProject, Right::ReadSound];

/// Две секунды ровного тона.
fn tone() -> Project {
    tone_of(2)
}

pub(super) fn tone_of(length: u32) -> Project {
    let sine = format!("sine=frequency=440:duration={length}:sample_rate=48000");
    let arguments = format!("-f lavfi -i {sine} -c:a pcm_s16le");
    let path = media(&format!("ports-tone-{length}.wav"), &arguments);
    film_of(
        &path,
        MediaStreams::only(MediaKind::Audio),
        f64::from(length),
    )
}

fn samples(program: &Program, lease: &Lease) -> Vec<f32> {
    let bytes = program.bytes(lease);
    let samples = bytes.as_chunks::<4>().0.iter();
    samples.map(|own| f32::from_le_bytes(*own)).collect()
}

/// Монтаж проекта, каким его собирает помощник экспорта.
fn timeline_of(bench: &Bench, project: Project) -> Timeline {
    use crate::whole_montage::{Assembly, Show, WholeMontage};
    let gpu = media_engine::test_support::gpu();
    let solids = crate::solids::SolidsWorks::new(gpu.clone(), Arc::new(|| {})).unwrap();
    let whole = WholeMontage::assemble(Assembly {
        gpu: &gpu,
        project,
        knowledge: &Default::default(),
        shelves: crate::shelves::Shelves::within(bench.folder.path()),
        solids: &solids,
        purpose: crate::plan::Purpose::Final,
        show: Show::Sound,
        cancel: &Default::default(),
        because: trace::Causes::UNKNOWN,
    });
    whole.unwrap().timeline
}

#[test]
fn a_program_gets_the_samples_that_go_into_the_file() {
    let project = tone();
    let bench = Bench::new(project.clone());
    let program = bench.program("listener", &TO_HEAR);
    let input = json!({ "first_frame": 24_000, "frames": 5_000 });
    let lease = program.lease("project.sound", input).unwrap();
    let ResourceShape::Sound {
        first_frame,
        frames,
        rate,
        channels,
    } = lease.shape
    else {
        panic!("ждали звука: {lease:?}");
    };
    assert_eq!((first_frame, frames, rate), (24_000, 5_000, 48_000));
    assert!(!lease.is_draft, "{lease:?}");
    let own = samples(&program, &lease);
    assert_eq!(own.len(), 5_000 * usize::from(channels));
    assert!(own.iter().any(|sample| sample.abs() > 0.05), "тишина");

    let timeline = timeline_of(&bench, project);
    let format = AudioFormat {
        sample_rate: rate,
        channels,
    };
    let mut expected = vec![0.0; own.len()];
    // Помощник сводит звук блоками кодера; здесь — одним куском: отсчёты от этого не зависят.
    let issues = AudioMixer::new().mix(&timeline, format, first_frame, &mut expected);
    assert!(issues.is_empty());
    assert_eq!(own, expected);
    // Просьба та же — отсчёты те же, что бы ни просили между ними.
    program
        .lease("project.sound", json!({ "frames": 100 }))
        .unwrap();
    let input = json!({ "first_frame": 24_000, "frames": 5_000 });
    let again = program.lease("project.sound", input).unwrap();
    assert_eq!(samples(&program, &again), own);
}

#[test]
fn a_wrong_piece_of_sound_is_refused_with_its_reason() {
    let bench = Bench::new(tone());
    let program = bench.program("listener", &TO_HEAR);
    let why = |input: Value| {
        let refused = program.lease("project.sound", input).unwrap_err();
        reason(&refused).to_owned()
    };
    let far = json!({ "first_frame": 96_000, "frames": 10 });
    assert_eq!(why(far), reasons::MOMENT_OUTSIDE);
    let early = json!({ "first_frame": -1, "frames": 10 });
    assert_eq!(why(early), reasons::MOMENT_OUTSIDE);
    let long = json!({ "frames": 48_000 * 6 });
    assert_eq!(why(long), reasons::SOUND_TOO_LONG);
    assert_eq!(why(json!({ "frames": 0 })), reasons::MESSAGE_MALFORMED);
}

/// За концом монтажа тишина: длина ответа всегда та, что просили.
#[test]
fn the_piece_is_as_long_as_asked() {
    let bench = Bench::new(tone());
    let program = bench.program("listener", &TO_HEAR);
    let input = json!({ "first_frame": 95_000, "frames": 48_000 });
    let lease = program.lease("project.sound", input).unwrap();
    let own = samples(&program, &lease);
    let ResourceShape::Sound { channels, .. } = lease.shape else {
        panic!("ждали звука");
    };
    assert_eq!(own.len(), 48_000 * usize::from(channels));
    assert!(own[own.len() / 2..].iter().all(|sample| *sample == 0.0));
}

#[test]
fn sound_needs_its_own_right() {
    let bench = Bench::new(tone());
    let blind = bench.program("watcher", &[Right::ReadProject, Right::ReadFrames]);
    let refused = blind.lease("project.sound", json!({ "frames": 10 }));
    assert_eq!(refused.unwrap_err().code, RefusalCode::Forbidden);
}

/// Звуку нет дела до потерянного кадра: отсчёты те же, и черновиком их не зовут.
#[test]
fn a_lost_picture_does_not_spoil_the_sound() {
    let whole = Bench::new(tone());
    let lost = Bench::new(with_a_lost_file(tone(), MediaKind::Video));
    let input = json!({ "first_frame": 4_800, "frames": 9_600, "if_lacking": "refuse" });
    let [expected, own] = [&whole, &lost].map(|bench| {
        let program = bench.program("listener", &TO_HEAR);
        let lease = program.lease("project.sound", input.clone()).unwrap();
        assert!(!lease.is_draft);
        samples(&program, &lease)
    });
    assert_eq!(own, expected);
}
