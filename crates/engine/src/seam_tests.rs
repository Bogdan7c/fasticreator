//! Склейка, на которой вырезано слово, не щёлкает, а простой разрез не слышен вовсе.
use super::*;
use crate::model::project::GapPolicy;
use crate::test_support::DirectEdits;
use media_engine::{audio::AudioMixer, test_support};

/// Монтаж из одного ровного тона длиной четыре секунды.
fn tone() -> Montage {
    let mut montage = montage();
    let arguments = "-f lavfi -i sine=frequency=97:sample_rate=48000:duration=4 -c:a pcm_s16le";
    let path = test_support::media("seam-tone.wav", arguments);
    let streams = MediaStreams::only(MediaKind::Audio);
    let spec = MediaSourceSpec::new("tone", streams, seconds(4.0));
    let spec = spec.with_path(path.to_str().unwrap());
    montage.media = montage.project.add_source(spec).unwrap();
    montage.add(MediaKind::Audio, range(0.0, 4.0), 0.0);
    montage
}

/// Первые две секунды звука, левый канал.
fn heard(timeline: &Timeline) -> Vec<f32> {
    let channels = usize::from(timeline.audio.channels);
    let count = timeline.audio.sample_rate as usize * 2;
    let mut samples = vec![0.0; count * channels];
    let issues = AudioMixer::new().mix(timeline, timeline.audio, 0, &mut samples);
    assert!(issues.is_empty(), "{issues:?}");
    samples.into_iter().step_by(channels).collect()
}

fn loudest(samples: &[f32]) -> f32 {
    samples
        .iter()
        .fold(0.0, |loudest, sample| sample.abs().max(loudest))
}

fn largest_jump(samples: &[f32]) -> f32 {
    let jumps = samples.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    jumps.fold(0.0, f32::max)
}

#[test]
fn a_cut_word_leaves_no_click() {
    let mut montage = tone();
    let smooth = largest_jump(&heard(&montage.build()));
    // До разреза волна почти на гребне, после — в нуле.
    let word = range(1.1, 1.5);
    let project = &mut montage.project;
    project.remove_range(word, GapPolicy::Close, &[]).unwrap();
    let timeline = montage.build();
    let mut abrupt = timeline.clone();
    for clip in &mut abrupt.audio_clips {
        (clip.fade_in, clip.fade_out) = (MediaTime::ZERO, MediaTime::ZERO);
    }
    let click = largest_jump(&heard(&abrupt));
    assert!(
        click > smooth * 10.0,
        "без спада здесь щелчок: {click} и {smooth}"
    );
    let samples = heard(&timeline);
    let jump = largest_jump(&samples);
    assert!(jump < smooth * 2.5, "щелчок остался: {jump} и {smooth}");
    // Спад короткий: через десять миллисекунд от шва звук прежний.
    let whole = loudest(&samples[..24_000]);
    let after = loudest(&samples[53_280..53_280 + 500]);
    assert!((whole - after).abs() < whole * 0.05, "{whole} и {after}");
}

#[test]
fn a_plain_split_changes_nothing() {
    let mut montage = tone();
    let whole = heard(&montage.build());
    let clip = montage
        .project
        .tracks()
        .iter()
        .flat_map(|track| track.clips());
    let clip = clip.map(|clip| clip.id()).next().unwrap();
    let links = LinkPolicy::PreserveLinks;
    let cut = montage.project.split_clips(&[clip], seconds(1.0), links);
    assert_eq!(cut.unwrap().len(), 1);
    let split = montage.build();
    assert_eq!(split.audio_clips.len(), 2);
    let is_plain =
        |clip: &AudioClip| clip.fade_in == clip.fade_out && clip.fade_in == MediaTime::ZERO;
    assert!(split.audio_clips.iter().all(is_plain));
    assert_eq!(heard(&split), whole);
}
