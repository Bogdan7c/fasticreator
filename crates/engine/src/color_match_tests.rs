//! Подгонка от измерения до картинки: найденные ручки обязаны сделать кадр похожим на образец.
use super::FrameLook;
use crate::shelves::Shelves;
use crate::test_support::DirectEdits;
use crate::{
    editor::color_match::{MatchedKnob, Portrait, matched_knobs},
    model::{
        creative::EffectKind,
        effects::BuiltInEffect,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Project, Speed, TrackKind},
        settings::ProjectSettings,
        time::{Time, TimeRange},
    },
    plan::PlaybackPlan,
    test_support::knob,
    timeline::TimelineBuilder,
    timeline::to_media_time,
};
use media_engine::{
    render::{FrameRenderer, RenderPace},
    scopes::{ScopePainter, Tones},
    test_support::{gpu, media},
    timeline::PixelSize,
};
use property::KnobValue;
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

const FRAME: PixelSize = PixelSize {
    width: 640,
    height: 360,
};

/// Яркость растёт слева направо, оттенок меняется сверху вниз. `turn` поворачивает оттенки: места
/// цветов другие, а сами они те же.
fn picture(name: &str, turn: f32) -> std::path::PathBuf {
    let part = |phase: f32| {
        format!("'255*(0.08+0.8*X/W+0.12*sin(6.283*(Y/H+{turn})+{phase})*(1-abs(2*X/W-1)))'")
    };
    let [red, green, blue] = [0.0, 2.094, 4.189].map(part);
    media(
        name,
        &format!(
            "-f lavfi -i color=black:s=640x360,format=gbrp,geq=r={red}:g={green}:b={blue},format=rgb24 -frames:v 1"
        ),
    )
}

/// Цвета ступеней яркости картинки `path` с такой коррекцией.
fn tones(path: &std::path::Path, knobs: &[(&str, KnobValue)]) -> Tones {
    let length = Time::try_from_secs_f64(2.0).unwrap();
    let mut project = Project::new(ProjectSettings::default());
    let streams = MediaStreams {
        video: true,
        audio: false,
    };
    let spec = MediaSourceSpec::new("shot.png", streams, length).with_path(path.to_str().unwrap());
    let source = project.add_source(spec).unwrap();
    let range = TimeRange::new(Time::ZERO, length).unwrap();
    let track = project.add_track(TrackKind::Video, "V1");
    let video = MediaKind::Video;
    let spec = ClipSpec::media_stream("shot", source, video, range, Time::ZERO, Speed::NORMAL);
    let clip = project.add_clip(track, spec).unwrap();
    let start = EffectKind::from(BuiltInEffect::Correction);
    let correction = knobs.iter().fold(start, |kind, (name, value)| {
        kind.with_value(knob(name), value).unwrap()
    });
    project.add_clip_effect(clip, correction).unwrap();
    let shelf = Shelves::within("unused");
    let plan = Arc::new(PlaybackPlan::snapshot(&project).unwrap());
    let nowhere = HashSet::new();
    let mut builder = TimelineBuilder::default();
    builder.build(
        &plan,
        &nowhere,
        &Arc::default(),
        &shelf,
        &Default::default(),
    );
    let look = FrameLook::Finished;
    let timeline = builder.build_look(look, &Default::default(), &nowhere, &shelf);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let at = to_media_time(Time::try_from_secs_f64(1.0).unwrap());
    let frame = renderer.render(&timeline.unwrap(), at, FRAME).unwrap();
    assert!(frame.issues.is_empty(), "{:?}", frame.issues);
    let pending = ScopePainter::new(gpu()).tones(&frame.texture).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(tones) = pending.poll().unwrap() {
            return tones;
        }
        assert!(Instant::now() < deadline, "числа не пришли");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Самая большая разница цвета у равных по счёту частей двух кадров.
fn gap(left: &Tones, right: &Tones) -> f32 {
    let parts = (0..10).map(|part| part as f32 / 10.0);
    let gaps = parts.flat_map(|from| {
        let [left, right] = [left, right].map(|tones| tones.band(from, from + 0.1).unwrap());
        [0, 1, 2].map(|channel| (left.color[channel] - right.color[channel]).abs())
    });
    gaps.fold(0.0, f32::max)
}

fn knobs_between(shot: &Tones, sample: &Tones) -> Vec<MatchedKnob> {
    let [shot, sample] = [shot, sample].map(|tones| Portrait::of(tones).unwrap());
    matched_knobs(&shot, &sample)
}

fn spread(tones: &Tones) -> f32 {
    tones.band(0.45, 0.55).unwrap().spread
}

#[test]
fn a_matched_shot_looks_like_the_sample() {
    let sample = picture("match-sample.png", 0.0);
    let shot = picture("match-shot.png", 0.4);
    let evening = [
        ("exposure", KnobValue::Number(-0.6)),
        ("temperature", KnobValue::Number(60.0)),
        ("contrast", KnobValue::Number(20.0)),
        ("saturation", KnobValue::Number(35.0)),
        ("shadows", KnobValue::Vector3([0.4, 0.0, 0.3])),
    ];
    let sample = tones(&sample, &evening);
    let before = tones(&shot, &[]);
    assert!(gap(&before, &sample) > 0.12, "кадры должны различаться");
    let knobs = knobs_between(&before, &sample);
    let after = tones(&shot, &knobs);
    let left = gap(&after, &sample);
    assert!(left < 0.035, "разница {left}: {knobs:?}");
    // Кривые без насыщенности оставили бы цвета бледнее, чем в образце.
    let (saturation, curves) = knobs.split_first().unwrap();
    assert!(matches!(saturation, ("saturation", KnobValue::Number(percent)) if *percent > 5.0));
    let apart = |tones: &Tones| (spread(tones) - spread(&sample)).abs();
    let only_curves = tones(&shot, curves);
    assert!(apart(&after) < apart(&only_curves) / 2.0, "{knobs:?}");
}

/// Подгонка под самого себя почти ничего не меняет.
#[test]
fn a_shot_already_like_the_sample_stays_as_it_is() {
    let shot = picture("match-shot.png", 0.4);
    let before = tones(&shot, &[]);
    let knobs = knobs_between(&before, &before);
    let after = tones(&shot, &knobs);
    assert!(gap(&before, &after) < 0.01, "{knobs:?}");
}
