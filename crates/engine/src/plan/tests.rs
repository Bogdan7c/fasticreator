//! Проверяем принятый consumer-ом plan, включая жизнь после уничтожения документа.
use super::track::SelectedStream;
use super::*;
use crate::editor::{EditorCommand, EditorController};
use crate::model::clip_style::CropInsets;
use crate::model::creative::{EffectKind, EffectPlacement};
use crate::model::keyframe::{Easing, StyleParameter};
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
use crate::model::project::{ClipContent, ClipSpec, Place, Speed, TrackState};
use crate::model::settings::{AudioSettings, FrameRate, FrameSize};
use crate::model::text::{TextAlignment, TextColor, TextEdit, TextStyle, whole_style};
use crate::model::time::TimeRange;
use crate::test_support::DirectEdits;
use crate::test_support::tuned;

#[derive(Default)]
struct RecordingConsumer {
    received: Option<PlaybackPlan>,
}
impl RecordingConsumer {
    fn install(&mut self, plan: PlaybackPlan) {
        self.received = Some(plan);
    }
    fn plan(&self) -> &PlaybackPlan {
        self.received.as_ref().unwrap()
    }
}
fn saved_bytes(project: &Project) -> Vec<u8> {
    struct RecordingWriter(std::sync::Mutex<Vec<u8>>);
    impl crate::project_file::ProjectWriter for RecordingWriter {
        fn write(
            &self,
            _: &std::path::Path,
            bytes: &[u8],
            _: crate::project_file::Grounds<'_>,
        ) -> Result<std::time::SystemTime, crate::project_file::WriteError> {
            *self.0.lock().unwrap() = bytes.to_vec();
            Ok(std::time::SystemTime::UNIX_EPOCH)
        }
    }
    let writer = RecordingWriter(std::sync::Mutex::default());
    crate::project_file::save_document(project, std::path::Path::new("snapshot.fcreator"), &writer)
        .unwrap();
    writer.0.into_inner().unwrap()
}
fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}
fn interval(start: f64, end: f64) -> TimeRange {
    TimeRange::new(secs(start), secs(end)).unwrap()
}
fn receive(project: &Project) -> RecordingConsumer {
    let mut consumer = RecordingConsumer::default();
    consumer.install(PlaybackPlan::snapshot(project).unwrap());
    consumer
}

#[test]
fn mixed_plan_reaches_consumer_with_all_values_and_order() {
    let settings = ProjectSettings::new(
        FrameSize::new(1080, 1920).unwrap(),
        FrameRate::new(30000, 1001).unwrap(),
        AudioSettings::new(44100, 6).unwrap(),
    );
    let mut project = Project::new(settings);
    let source = project
        .add_source(
            MediaSourceSpec::new(
                "dual",
                MediaStreams {
                    video: true,
                    audio: true,
                },
                secs(100.0),
            )
            .with_path("/media/dual.mp4")
            .with_video_frame_size(FrameSize::new(1280, 720).unwrap()),
        )
        .unwrap();
    let video = project.add_track(TrackKind::Video, "bottom");
    let audio = project.add_track(TrackKind::Audio, "sound");
    let text = project.add_track(TrackKind::Text, "titles");
    let empty = project.add_track(TrackKind::Video, "empty overlay");
    let speed = Speed::from_multiplier(1.25).unwrap();
    let first = project
        .add_clip(
            video,
            ClipSpec::media_stream(
                "first",
                source,
                MediaKind::Video,
                interval(2.0, 6.0),
                secs(10.0),
                speed,
            ),
        )
        .unwrap();
    let second = project
        .add_clip(
            video,
            ClipSpec::media_stream(
                "second",
                source,
                MediaKind::Video,
                interval(6.0, 10.0),
                secs(20.0),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    project
        .add_clip(
            audio,
            ClipSpec::media_stream(
                "audio",
                source,
                MediaKind::Audio,
                interval(0.0, 12.0),
                secs(30.0),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let subtitle = project
        .add_clip(
            text,
            ClipSpec::subtitle("subtitle", "Full text", interval(1.0, 9.0)),
        )
        .unwrap();
    let mut look = TextStyle::default();
    look.format.size = 73.0;
    look.format.alignment = TextAlignment::Left;
    look.look.color = TextColor::rgba(10, 30, 90, 180);
    for edit in whole_style(look) {
        project
            .edit_clip_text(subtitle, edit, &Knowledge::default())
            .unwrap();
    }
    let mut style = project.clip(first).unwrap().style().clone();
    style.set_uniform_scale(false); // Значение старого API: независимые оси.
    style.set_scale_axes(1.4, 0.6);
    style.set_crop(CropInsets::new(0.1, 0.2, 0.05, 0.15));
    style.pos_x = 23.0;
    style.pos_y = -17.0;
    style.rotation = 13.0;
    style.volume = 0.7;
    project
        .set_clip_style(first, style, &Knowledge::default())
        .unwrap();
    for (index, parameter) in [
        StyleParameter::PositionX.into(),
        StyleParameter::PositionY.into(),
        StyleParameter::Scale.into(),
        StyleParameter::Rotation.into(),
        StyleParameter::Opacity.into(),
        StyleParameter::Volume.into(),
    ]
    .into_iter()
    .enumerate()
    {
        project
            .set_clip_keyframe(first, parameter, Time::ZERO, 0.2 + index as f32)
            .unwrap();
        project
            .set_clip_keyframe(first, parameter, secs(4.0), 0.8 + index as f32)
            .unwrap();
    }
    project
        .set_clip_keyframe_easing(
            first,
            StyleParameter::PositionX.into(),
            Time::ZERO,
            Easing::Hold,
        )
        .unwrap();
    let tint = project
        .add_clip_effect(
            first,
            tuned(crate::model::effects::BuiltInEffect::Tint, "strength", 37.0),
        )
        .unwrap();
    let unknown = project
        .add_clip_effect(
            first,
            EffectKind::Unknown(crate::model::creative::UnknownEffect {
                provider_id: "external".into(),
                kind_id: "retained".into(),
                values: Default::default(),
                copy: None,
            }),
        )
        .unwrap();
    project
        .move_clip_effect(first, unknown, EffectPlacement::Before(tint))
        .unwrap();
    project.set_clip_effect_enabled(first, tint, false).unwrap(); // enabled-state старого API.
    project
        .add_transition(
            crate::test_support::cut(first, second),
            secs(0.5),
            EffectKind::Unknown(crate::model::creative::UnknownEffect {
                provider_id: "external".into(),
                kind_id: "transition".into(),
                values: Default::default(),
                copy: None,
            }),
        )
        .unwrap();
    project
        .set_track_state(video, TrackState::Visibility(false))
        .unwrap();
    project
        .set_track_state(audio, TrackState::Muted(true))
        .unwrap();

    let consumer = receive(&project);
    let plan = consumer.plan();
    assert_eq!(plan.settings(), settings);
    assert_eq!(plan.duration(), secs(12.0));
    assert_eq!(
        plan.montage()
            .visual
            .tracks()
            .iter()
            .map(|t| (t.id(), t.layer_order()))
            .collect::<Vec<_>>(),
        vec![(video, 0), (text, 2), (empty, 3)]
    );
    assert_eq!(plan.montage().audio.tracks()[0].id(), audio);
    assert_eq!(plan.montage().audio.tracks()[0].layer_order(), 1);
    assert!(!plan.montage().audio.tracks()[0].contributes_to_output());
    assert!(!plan.montage().visual.tracks()[0].contributes_to_output());
    assert!(plan.montage().visual.tracks()[2].clips().is_empty());
    let original_source = project.media_source(source).unwrap();
    let received_source = &plan.sources()[0];
    assert_eq!(received_source.content_key(), original_source.content_key());
    assert_eq!(received_source.streams(), original_source.streams());
    assert_eq!(received_source.duration(), original_source.duration());
    assert_eq!(received_source.resolved().media(), source);
    assert_eq!(
        received_source.resolved().asset_path().unwrap().as_str(),
        "/media/dual.mp4"
    );
    assert_eq!(
        received_source.resolved().frame_size(),
        original_source.frame_size()
    );
    assert_eq!(&plan.montage().transitions[..], project.transitions());
    for track in plan
        .montage()
        .visual
        .tracks()
        .iter()
        .chain(plan.montage().audio.tracks())
    {
        let original_track = project
            .tracks()
            .iter()
            .find(|t| t.id() == track.id())
            .unwrap();
        assert_eq!(track.kind(), original_track.kind());
        assert_eq!(track.clips().len(), original_track.clips().len());
        for (received, original) in track.clips().iter().zip(original_track.clips()) {
            assert_eq!(received.id(), original.id());
            assert_eq!(received.content(), original.content());
            assert_eq!(received.timeline(), original.timeline());
            assert_eq!(received.source_start(), original.source_start());
            assert_eq!(received.speed(), original.speed());
            assert_eq!(received.style(), original.style());
            assert_eq!(received.keyframes(), original.keyframes());
            assert_eq!(received.text_presentation(), original.text_presentation());
            assert_eq!(received.effects(), original.effects());
            for at in [secs(1.0), secs(2.0), secs(3.5), secs(6.0), secs(20.0)] {
                assert_eq!(
                    received.evaluated_style_at(at),
                    original.evaluated_style_at(at)
                );
            }
        }
    }
    assert_eq!(
        plan.montage().audio.tracks()[0].clips()[0].selected_stream(),
        SelectedStream::Media(MediaKind::Audio)
    );
    assert_eq!(
        plan.montage().visual.tracks()[0].clips()[0].selected_stream(),
        SelectedStream::Media(MediaKind::Video)
    );
    assert_eq!(
        plan.montage().visual.tracks()[1].clips()[0].selected_stream(),
        SelectedStream::GeneratedText
    );
    // Исполнитель переживает уничтожение всех владельцев изменяемого документа.
    drop(project);
    assert_eq!(
        consumer.plan().montage().visual.tracks()[0].clips()[0]
            .effects()
            .instances()[0]
            .id(),
        unknown
    );
}

#[test]
fn document_edit_does_not_change_installed_snapshot_or_history() {
    let mut project = Project::new(ProjectSettings::default());
    let track = project.add_track(TrackKind::Text, "text");
    let clip = project
        .add_clip(track, ClipSpec::text("title", "before", interval(0.0, 4.0)))
        .unwrap();
    let mut controller = EditorController::new(project);
    let revision = controller.revision();
    let saved = controller.save_state();
    let bytes = saved_bytes(controller.document());
    let consumer = receive(controller.document());
    assert_eq!(
        consumer.plan(),
        &PlaybackPlan::snapshot(controller.document()).unwrap()
    );
    assert_eq!(controller.revision(), revision);
    assert_eq!(controller.save_state(), saved);
    assert!(!controller.can_undo());
    assert_eq!(saved_bytes(controller.document()), bytes);
    controller
        .apply(
            Place::MAIN,
            EditorCommand::EditClipText {
                clip,
                edit: TextEdit::Write("after".into()),
            },
        )
        .unwrap();
    assert_eq!(
        consumer.plan().montage().visual.tracks()[0].clips()[0].content(),
        &ClipContent::Text {
            text: "before".into()
        }
    );
    assert_ne!(
        consumer.plan(),
        &PlaybackPlan::snapshot(controller.document()).unwrap()
    );
    drop(controller);
    assert_eq!(consumer.plan().duration(), secs(4.0));
}

#[test]
fn empty_and_audio_only_plans_preserve_absent_metadata_and_gaps() {
    let mut project = Project::new(ProjectSettings::default());
    let empty = receive(&project);
    assert!(empty.plan().montage().visual.tracks().is_empty());
    assert!(empty.plan().montage().audio.tracks().is_empty());
    assert!(empty.plan().sources().is_empty());
    assert!(empty.plan().montage().transitions[..].is_empty());
    assert_eq!(empty.plan().duration(), Time::ZERO);
    let source = project
        .add_media_source("no invented path", MediaKind::Audio, secs(10.0))
        .unwrap();
    let track = project.add_track(TrackKind::Audio, "audio only");
    project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "sound",
                source,
                MediaKind::Audio,
                interval(5.0, 7.0),
                secs(1.0),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let consumer = receive(&project);
    assert!(consumer.plan().montage().visual.tracks().is_empty());
    assert_eq!(consumer.plan().duration(), secs(7.0));
    assert_eq!(
        consumer.plan().montage().audio.tracks()[0].clips()[0].timeline(),
        interval(5.0, 7.0)
    );
    assert!(
        consumer.plan().sources()[0]
            .resolved()
            .asset_path()
            .is_none()
    );
    assert!(
        consumer.plan().sources()[0]
            .resolved()
            .frame_size()
            .is_none()
    );
    assert_eq!(
        consumer.plan().sources()[0].streams(),
        MediaStreams::only(MediaKind::Audio)
    );
}

#[test]
fn refused_edit_keeps_consumer_snapshot_and_document_unchanged() {
    let mut project = Project::new(ProjectSettings::default());
    let source = project
        .add_media_source("video", MediaKind::Video, secs(5.0))
        .unwrap();
    let track = project.add_track(TrackKind::Video, "video");
    let clip = project
        .add_clip(
            track,
            ClipSpec::media(
                "clip",
                source,
                interval(0.0, 2.0),
                Time::ZERO,
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let mut controller = EditorController::new(project);
    let consumer = receive(controller.document());
    let revision = controller.revision();
    assert!(
        consumer.plan().sources()[0]
            .resolved()
            .asset_path()
            .is_none()
    );
    assert!(
        consumer.plan().sources()[0]
            .resolved()
            .frame_size()
            .is_none()
    );
    assert!(
        controller
            .apply(
                Place::MAIN,
                EditorCommand::EditClipText {
                    clip,
                    edit: TextEdit::Write("invalid".into())
                }
            )
            .is_err()
    );
    assert_eq!(controller.revision(), revision);
    assert!(!controller.can_undo());
    assert_eq!(
        consumer.plan(),
        &PlaybackPlan::snapshot(controller.document()).unwrap()
    );
}

#[test]
fn relink_changes_content_identity_without_mutating_installed_source() {
    let mut project = Project::new(ProjectSettings::default());
    let media = project
        .add_source(
            MediaSourceSpec::new("material", MediaStreams::only(MediaKind::Video), secs(5.0))
                .with_path("/old.mp4"),
        )
        .unwrap();
    let mut controller = EditorController::new(project);
    let consumer = receive(controller.document());
    let old_key = consumer.plan().sources()[0].content_key();
    let revision = controller.revision();
    assert!(
        controller
            .apply(
                Place::MAIN,
                EditorCommand::RelinkMediaSource {
                    media,
                    path: "   ".into(),
                }
            )
            .is_err()
    );
    assert_eq!(controller.revision(), revision);
    assert_eq!(
        consumer.plan(),
        &PlaybackPlan::snapshot(controller.document()).unwrap()
    );
    controller
        .apply(
            Place::MAIN,
            EditorCommand::RelinkMediaSource {
                media,
                path: "/new.mp4".into(),
            },
        )
        .unwrap();
    let new_plan = PlaybackPlan::snapshot(controller.document()).unwrap();
    assert_eq!(new_plan.sources()[0].content_key().media(), old_key.media());
    assert_ne!(new_plan.sources()[0].content_key(), old_key);
    assert_ne!(new_plan, *consumer.plan());
    assert_eq!(
        consumer.plan().sources()[0]
            .resolved()
            .asset_path()
            .unwrap()
            .as_str(),
        "/old.mp4"
    );
    assert_eq!(
        new_plan.sources()[0]
            .resolved()
            .asset_path()
            .unwrap()
            .as_str(),
        "/new.mp4"
    );
}

#[test]
fn transitions_reach_consumer_in_insertion_order_including_audio_boundaries() {
    let mut project = Project::new(ProjectSettings::default());
    let media = project
        .add_media_source("sound", MediaKind::Audio, secs(10.0))
        .unwrap();
    let track = project.add_track(TrackKind::Audio, "audio");
    let clips: Vec<_> = (0..3)
        .map(|index| {
            project
                .add_clip(
                    track,
                    ClipSpec::media_stream(
                        "audio",
                        media,
                        MediaKind::Audio,
                        interval(index as f64 * 2.0, (index + 1) as f64 * 2.0),
                        Time::ZERO,
                        Speed::NORMAL,
                    ),
                )
                .unwrap()
        })
        .collect();
    let later = project
        .add_transition(
            crate::test_support::cut(clips[1], clips[2]),
            secs(0.5),
            crate::test_support::transition("cross_dissolve"),
        )
        .unwrap();
    let earlier = project
        .add_transition(
            crate::test_support::cut(clips[0], clips[1]),
            secs(0.25),
            crate::test_support::transition("cross_dissolve"),
        )
        .unwrap();
    let consumer = receive(&project);
    drop(project);
    assert_eq!(
        consumer.plan().montage().transitions[..]
            .iter()
            .map(|t| t.id())
            .collect::<Vec<_>>(),
        vec![later, earlier]
    );
    assert_eq!(
        consumer.plan().montage().transitions[..][0]
            .joint()
            .outgoing(),
        Some(clips[1])
    );
    assert_eq!(
        consumer.plan().montage().transitions[..][1]
            .joint()
            .incoming(),
        Some(clips[1])
    );
}

/// Песня на первой дорожке, немой ролик на второй. Рядом — их файлы.
fn song_and_film() -> (Project, [MediaId; 2]) {
    let mut project = Project::new(ProjectSettings::default());
    let source = |project: &mut Project, name: &str, kind| {
        let spec = MediaSourceSpec::new(name, MediaStreams::only(kind), secs(5.0));
        project
            .add_source(spec.with_path(&format!("/{name}")))
            .unwrap()
    };
    let song = source(&mut project, "song.wav", MediaKind::Audio);
    let film = source(&mut project, "film.mp4", MediaKind::Video);
    let sound = project.add_track(TrackKind::Audio, "A1");
    let picture = project.add_track(TrackKind::Video, "V1");
    for (track, name, media, kind) in [
        (sound, "song", song, MediaKind::Audio),
        (picture, "film", film, MediaKind::Video),
    ] {
        let range = interval(0.0, 4.0);
        let clip = ClipSpec::media_stream(name, media, kind, range, Time::ZERO, Speed::NORMAL);
        project.add_clip(track, clip).unwrap();
    }
    (project, [song, film])
}

fn after(project: &Project, command: &EditorCommand) -> PlaybackPlan {
    let mut controller = EditorController::new(project.clone());
    controller.apply(Place::MAIN, command.clone()).unwrap();
    PlaybackPlan::snapshot(controller.document()).unwrap()
}

fn relink(media: MediaId) -> EditorCommand {
    let path = "/other.mp4".into();
    EditorCommand::RelinkMediaSource { media, path }
}

/// Выключает клип на дорожке с этим номером.
fn switch_off(project: &Project, track: usize) -> EditorCommand {
    EditorCommand::SetClipsEnabled {
        clips: vec![project.tracks()[track].clips()[0].id()],
        enabled: false,
        links: crate::model::project::LinkPolicy::PreserveLinks,
    }
}

/// Число звука меняет то, что слышно, а число картинки — то, что видно, и друг другу они не мешают: по ним решают, годится ли посчитанная громкость и подогнанный цвет.
#[test]
fn every_side_has_its_own_print() {
    let (project, [song, film]) = song_and_film();
    let before = PlaybackPlan::snapshot(&project).unwrap();
    let prints = |plan: &PlaybackPlan| (plan.sound_print(), plan.picture_print());
    let (sound, picture) = prints(&before);
    let again = PlaybackPlan::snapshot(&project.clone()).unwrap();
    assert_eq!(
        prints(&again),
        (sound, picture),
        "то же самое и звучит так же"
    );
    let marker = EditorCommand::AddMarker { at: secs(1.0) };
    assert_eq!(prints(&after(&project, &marker)), (sound, picture));
    let quieter = EditorCommand::SetTrackState {
        track: project.tracks()[0].id(),
        state: TrackState::Volume(crate::model::sound_mix::Volume::from_db(-3.0)),
    };
    for heard in [quieter, relink(song), switch_off(&project, 0)] {
        let plan = after(&project, &heard);
        assert_ne!(plan.sound_print(), sound, "{heard:?}");
        assert_eq!(plan.picture_print(), picture, "{heard:?}");
    }
    for seen in [relink(film), switch_off(&project, 1)] {
        let plan = after(&project, &seen);
        assert_eq!(plan.sound_print(), sound, "{seen:?}");
        assert_ne!(plan.picture_print(), picture, "{seen:?}");
    }
    assert_eq!(
        before.picture_files().into_iter().collect::<Vec<_>>(),
        [film]
    );
}
