//! Чьи голоса чистить: ответ документа обязан совпасть с тем, что попросит описание монтажа. Разойдись они — и чего-то не вычистили бы никогда.
use super::*;
use crate::{
    model::{
        creative::EffectKind,
        project::{LinkPolicy, SequenceId},
        sound_care::VoiceCare,
        speed_curve::SpeedCurve,
    },
    test_support::{DirectEdits, cut, transition},
    voice_cleaning::{voice_to_clean, voices_to_clean},
};

type Edit = fn(&mut Project, &[ClipId]);

/// Три куска одной долгой записи, и у каждого велено чистить голос. Первый начинается у самого края минуты.
fn interview() -> (Montage, [ClipId; 3]) {
    let mut montage = montage();
    let streams = MediaStreams {
        video: false,
        audio: true,
    };
    let long = MediaSourceSpec::new("talk.wav", streams, seconds(900.0));
    let long = long.with_path("/media/talk.wav");
    montage.media = montage.project.add_source(long).unwrap();
    let places = [
        (0.0, 40.0, 59.8),
        (40.0, 220.0, 200.0),
        (300.0, 320.0, 610.0),
    ];
    let clips = places.map(|(start, end, source)| {
        let clip = montage.add(MediaKind::Audio, range(start, end), source);
        let care = VoiceCare::default().with_cleaning(100.0);
        montage.project.set_clip_voice_care(clip, care).unwrap();
        clip
    });
    (montage, clips)
}

/// Что попросит описание монтажа: чей клип, какой файл, какие минуты и в каком порядке.
fn by_timeline(montage: &Montage, near: f64) -> Vec<(u64, PathBuf, Vec<u64>)> {
    let needs = montage
        .build()
        .voices_to_clean(to_media_time(seconds(near)));
    let needs = needs.into_iter();
    needs
        .map(|need| (need.clip, need.voice.source.clone(), need.minutes()))
        .collect()
}

fn by_document(montage: &Montage, near: f64) -> Vec<(u64, PathBuf, Vec<u64>)> {
    let needs = voices_to_clean(&montage.project, seconds(near)).into_iter();
    needs
        .map(|need| (need.clip.value(), need.voice.source, need.minutes))
        .collect()
}

#[test]
fn the_document_asks_for_the_same_minutes_as_the_montage() {
    let edits: [(&str, Edit); 8] = [
        ("как есть", |_, _| ()),
        ("вдвое быстрее", |project, clips| {
            let fast = SpeedCurve::from(Speed::from_multiplier(2.0).unwrap());
            project.set_clip_speed(clips[1], fast).unwrap();
        }),
        ("назад", |project, clips| {
            let links = LinkPolicy::IgnoreLinks;
            project.set_clips_reversed(clips, true, links).unwrap();
        }),
        ("склейка с переходом", |project, clips| {
            let fade: EffectKind = transition("cross_dissolve");
            let joint = cut(clips[0], clips[1]);
            project.add_transition(joint, seconds(4.0), fade).unwrap();
        }),
        ("клип выключен", |project, clips| {
            let links = LinkPolicy::IgnoreLinks;
            project
                .set_clips_enabled(&clips[..1], false, links)
                .unwrap();
        }),
        (
            "одному чистить не велено",
            |project, clips| {
                let care = VoiceCare::default();
                project.set_clip_voice_care(clips[2], care).unwrap();
            },
        ),
        (
            "внутри составного клипа",
            |project, clips| {
                let links = LinkPolicy::IgnoreLinks;
                project.fold_into_compound(&clips[1..], links).unwrap();
            },
        ),
        (
            "составной клип показан дважды",
            |project, clips| {
                let links = LinkPolicy::IgnoreLinks;
                let folded = project.fold_into_compound(&clips[1..], links).unwrap();
                let compound = project.compound(folded.compound).unwrap().clone();
                let copy = ClipSpec::compound(&compound, seconds(500.0)).unwrap();
                let track = project.add_track(TrackKind::Audio, "A2");
                let copy = copy.with_stream(MediaKind::Audio);
                project.add_clip(track, copy).unwrap();
            },
        ),
    ];
    for (what, edit) in edits {
        let (mut montage, clips) = interview();
        edit(&mut montage.project, &clips);
        for near in [0.0, 41.0, 130.0, 310.0, 700.0] {
            let asked = by_timeline(&montage, near);
            assert!(!asked.is_empty(), "{what}");
            assert_eq!(by_document(&montage, near), asked, "{what}, у {near} с");
        }
    }
}

/// Нечего чистить — нечего и просить, а об одном клипе говорят то же, что обо всех.
#[test]
fn one_clip_is_told_as_it_is_among_all() {
    let (mut montage, clips) = interview();
    let near = seconds(130.0);
    let all = voices_to_clean(&montage.project, near);
    for clip in clips {
        let own = voice_to_clean(&montage.project, clip, near).unwrap();
        assert!(all.contains(&own));
    }
    // Плейхед внутри второго клипа: его и чистят первым, с той минуты, которую сейчас услышат.
    assert_eq!((all[0].clip, all[0].minutes[0]), (clips[1], 4));
    for clip in clips {
        let care = VoiceCare::default();
        montage.project.set_clip_voice_care(clip, care).unwrap();
    }
    assert_eq!(voice_to_clean(&montage.project, clips[0], near), None);
    assert!(voices_to_clean(&montage.project, near).is_empty());
}

/// Графику, которой в главном монтаже нет, могут как раз править: её голоса чистят последними, но чистят.
#[test]
fn a_graphic_nobody_shows_is_asked_for_last() {
    let (mut montage, clips) = interview();
    let links = LinkPolicy::IgnoreLinks;
    let project = &mut montage.project;
    let folded = project.fold_into_compound(&clips[..1], links).unwrap();
    let shown = project.clips_using_compound(folded.compound);
    project.set_clips_enabled(&shown, false, links).unwrap();
    assert!(
        project
            .montage(SequenceId::Compound(folded.compound))
            .is_some()
    );
    let asked = voices_to_clean(project, Time::ZERO);
    let order: Vec<_> = asked.iter().map(|need| need.clip).collect();
    assert_eq!(order, [clips[1], clips[2], clips[0]]);
}
