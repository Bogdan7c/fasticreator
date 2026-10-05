//! Recording consumer наблюдает полные active descriptors, не утверждает GPU render.
use super::*;
use crate::playback::capabilities::*;
use crate::playback::plan::active::ActiveInstance;

struct ObservedInstance {
    track: crate::model::ids::TrackId,
    clip: crate::model::ids::ClipId,
    layer: usize,
    content: ClipContent,
    trim: Time,
    speed: Speed,
    style: crate::model::clip_style::ClipStyle,
    effects: crate::model::creative::EffectStack,
    text: Option<crate::model::creative::TextPresentation>,
}
fn observe_instance(instance: ActiveInstance<'_>) -> ObservedInstance {
    ObservedInstance {
        track: instance.track().id(),
        clip: instance.clip().id(),
        layer: instance.track().layer_order(),
        content: instance.clip().content().clone(),
        trim: instance.clip().source_start(),
        speed: instance.clip().speed(),
        style: instance.evaluated_style().clone(),
        effects: instance.clip().effects().clone(),
        text: instance.clip().text_presentation(),
    }
}
impl RecordingConsumer {
    fn visual(&self, at: Time) -> Vec<ObservedInstance> {
        self.plan()
            .active_visual_at(at)
            .map(observe_instance)
            .collect()
    }
    fn audio(&self, at: Time) -> Vec<ObservedInstance> {
        self.plan()
            .active_audio_at(at)
            .map(observe_instance)
            .collect()
    }
}

#[test]
fn full_active_instances_reach_consumer_in_compositor_order_without_media_dedup() {
    let mut project = Project::new(ProjectSettings::default());
    let source = project
        .add_source(MediaSourceSpec::new(
            "video",
            MediaStreams {
                video: true,
                audio: false,
            },
            secs(40.0),
        ))
        .unwrap();
    let top = project.add_track(TrackKind::Text, "top");
    let audio = project.add_track(TrackKind::Audio, "empty sound");
    let bottom = project.add_track(TrackKind::Video, "bottom");
    let title = project
        .add_clip(top, ClipSpec::subtitle("title", "Text", interval(0.0, 5.0)))
        .unwrap();
    let first = project
        .add_clip(
            bottom,
            ClipSpec::media_stream(
                "first",
                source,
                MediaKind::Video,
                interval(1.0, 5.0),
                secs(3.0),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let second = project
        .add_clip(
            bottom,
            ClipSpec::media_stream(
                "overlap",
                source,
                MediaKind::Video,
                interval(2.0, 4.0),
                secs(10.0),
                Speed::from_multiplier(2.0).unwrap(),
            ),
        )
        .unwrap();
    let effect = project
        .add_clip_effect(first, EffectKind::TestMonochrome)
        .unwrap();
    project
        .set_clip_keyframe(first, KeyframeParameter::Opacity, Time::ZERO, 0.2)
        .unwrap();
    project
        .set_clip_keyframe(first, KeyframeParameter::Opacity, secs(4.0), 0.8)
        .unwrap();
    project
        .set_clip_keyframe(first, KeyframeParameter::PositionX, Time::ZERO, 10.0)
        .unwrap();
    project
        .set_clip_keyframe(first, KeyframeParameter::PositionX, secs(4.0), 50.0)
        .unwrap();
    project
        .set_clip_keyframe_interpolation(
            first,
            KeyframeParameter::PositionX,
            KeyframeInterpolation::Hold,
        )
        .unwrap();
    let consumer = receive(&project);
    let observed = consumer.visual(secs(3.0));
    assert_eq!(
        observed.iter().map(|item| item.clip).collect::<Vec<_>>(),
        [first, second, title]
    );
    assert_eq!(
        observed.iter().map(|item| item.layer).collect::<Vec<_>>(),
        [2, 2, 0]
    );
    assert_eq!(observed[0].track, bottom);
    assert_eq!(observed[2].track, top);
    assert_eq!(observed[0].content, observed[1].content);
    assert_ne!(observed[0].trim, observed[1].trim);
    assert_ne!(observed[0].speed, observed[1].speed);
    assert_eq!(observed[0].effects.instances()[0].id(), effect);
    assert_eq!(
        observed[2].text,
        project.clip(title).unwrap().text_presentation()
    );
    assert_eq!(
        observed[0].style,
        project.clip(first).unwrap().evaluated_style_at(secs(3.0))
    );
    assert_eq!(observed[0].style.pos_x, 10.0);
    assert!((observed[0].style.opacity - 0.5).abs() < f32::EPSILON);
    assert!(consumer.audio(secs(3.0)).is_empty());
    assert_eq!(consumer.plan().audio().tracks()[0].id(), audio);
    assert!(
        consumer
            .plan()
            .active_visual_at(secs(4.0))
            .all(|item| item.clip().id() != second)
    );
}

#[test]
fn boundaries_gaps_negative_time_and_project_end_reach_empty_consumer_set() {
    let mut project = Project::new(ProjectSettings::default());
    let track = project.add_track(TrackKind::Text, "titles");
    let first = project
        .add_clip(track, ClipSpec::text("first", "A", interval(1.0, 2.0)))
        .unwrap();
    let next = project
        .add_clip(track, ClipSpec::text("next", "B", interval(2.0, 3.0)))
        .unwrap();
    let after_gap = project
        .add_clip(track, ClipSpec::text("last", "C", interval(4.0, 5.0)))
        .unwrap();
    let consumer = receive(&project);
    for at in [
        Time::from_ticks(-1),
        Time::ZERO,
        secs(3.0),
        secs(5.0),
        Time::from_ticks(i64::MAX),
    ] {
        assert!(consumer.visual(at).is_empty());
        assert!(consumer.audio(at).is_empty());
    }
    for (at, id) in [(1.0, first), (2.0, next), (4.0, after_gap)] {
        assert_eq!(consumer.visual(secs(at))[0].clip, id);
    }
    let before_split = Time::from_ticks(secs(2.0).ticks() - 1);
    assert_eq!(consumer.visual(before_split)[0].clip, first);
    let empty = receive(&Project::new(ProjectSettings::default()));
    assert!(empty.visual(Time::ZERO).is_empty());
    assert!(empty.audio(Time::ZERO).is_empty());
    assert!(
        empty
            .plan()
            .capability_report(&PreparationCapabilities)
            .required_unavailable()
            .next()
            .is_none()
    );
}

#[test]
fn hidden_and_muted_filters_are_branch_specific_and_keep_full_plan() {
    let mut project = Project::new(ProjectSettings::default());
    let source = project
        .add_source(MediaSourceSpec::new(
            "audio",
            MediaStreams {
                video: false,
                audio: true,
            },
            secs(10.0),
        ))
        .unwrap();
    let hidden = project.add_track(TrackKind::Text, "hidden");
    let visible = project.add_track(TrackKind::Text, "visible but muted");
    let sound = project.add_track(TrackKind::Audio, "hidden sound");
    let muted = project.add_track(TrackKind::Audio, "muted sound");
    project
        .add_clip(hidden, ClipSpec::text("hidden", "H", interval(0.0, 2.0)))
        .unwrap();
    let title = project
        .add_clip(visible, ClipSpec::text("visible", "V", interval(0.0, 2.0)))
        .unwrap();
    for track in [sound, muted] {
        project
            .add_clip(
                track,
                ClipSpec::media_stream(
                    "sound",
                    source,
                    MediaKind::Audio,
                    interval(0.0, 2.0),
                    Time::ZERO,
                    Speed::NORMAL,
                ),
            )
            .unwrap();
    }
    project
        .set_track_state(hidden, TrackState::Visibility(false))
        .unwrap();
    project
        .set_track_state(visible, TrackState::Muted(true))
        .unwrap();
    project
        .set_track_state(sound, TrackState::Visibility(false))
        .unwrap();
    project
        .set_track_state(muted, TrackState::Muted(true))
        .unwrap();
    let consumer = receive(&project);
    assert_eq!(consumer.visual(Time::ZERO)[0].clip, title);
    assert_eq!(consumer.visual(Time::ZERO).len(), 1);
    assert_eq!(consumer.audio(Time::ZERO).len(), 1);
    assert_eq!(consumer.audio(Time::ZERO)[0].track, sound);
    assert_eq!(consumer.plan().visual().tracks().len(), 2);
    assert_eq!(consumer.plan().audio().tracks().len(), 2);
    let report = consumer.plan().capability_report(&PreparationCapabilities);
    assert_eq!(
        report
            .entries()
            .iter()
            .filter(|entry| entry.usage == CapabilityUse::InactiveTrack)
            .count(),
        4
    );
}

/// Fake объявляет simulation, но не имитирует настоящий GPU/decoder proof.
struct SimulatedExecutor;
impl ExecutionCapabilities for SimulatedExecutor {
    fn assess(&self, _: CapabilityOperation, subject: CapabilitySubject<'_>) -> CapabilitySupport {
        // Полный subject действительно дошёл до executor boundary.
        match subject {
            CapabilitySubject::Plan(plan) => {
                let _ = plan.settings();
            }
            CapabilitySubject::Clip { clip, source } => {
                let _ = (clip.keyframes(), clip.style(), clip.selected_stream());
                if let Some(source) = source {
                    assert_eq!(
                        source.content_key().media(),
                        match clip.content() {
                            ClipContent::Media(media) => *media,
                            _ => unreachable!(),
                        }
                    );
                }
            }
            CapabilitySubject::Effect { clip, effect } => {
                assert!(clip.effects().instance(effect.id()).is_some());
            }
            CapabilitySubject::Transition(transition) => {
                let _ = transition.duration();
            }
        }
        CapabilitySupport::Simulated {
            reason: CapabilityReason::Provider("controllable test executor".into()),
        }
    }
}

#[test]
fn unavailable_elements_reach_consumer_and_cannot_become_success_by_simulation() {
    let mut project = Project::new(ProjectSettings::default());
    let track = project.add_track(TrackKind::Text, "titles");
    let first = project
        .add_clip(track, ClipSpec::text("A", "A", interval(0.0, 2.0)))
        .unwrap();
    let next = project
        .add_clip(track, ClipSpec::text("B", "B", interval(2.0, 4.0)))
        .unwrap();
    let known = project
        .add_clip_effect(first, EffectKind::TestMonochrome)
        .unwrap();
    let unknown = project
        .add_clip_effect(
            first,
            EffectKind::Unknown {
                provider_id: "other".into(),
                kind_id: "missing".into(),
            },
        )
        .unwrap();
    let disabled = project
        .add_clip_effect(
            next,
            EffectKind::Unknown {
                provider_id: "other".into(),
                kind_id: "disabled".into(),
            },
        )
        .unwrap();
    project
        .set_clip_effect_enabled(next, disabled, false)
        .unwrap();
    let transition = project
        .add_transition(
            first,
            next,
            secs(1.0),
            TransitionKind::Unknown {
                provider_id: "other".into(),
                kind_id: "fade".into(),
            },
        )
        .unwrap();
    let consumer = receive(&project);
    let report = consumer.plan().capability_report(&SimulatedExecutor);
    for (clip, effect, usage) in [
        (first, unknown, CapabilityUse::Required),
        (next, disabled, CapabilityUse::DisabledEffect),
    ] {
        let entry = report
            .entries()
            .iter()
            .find(|entry| entry.element == CapabilityElement::Effect { clip, effect })
            .unwrap();
        assert_eq!(entry.usage, usage);
        assert_eq!(
            entry.support,
            CapabilitySupport::Unavailable {
                reason: CapabilityReason::UnknownEffect
            }
        );
    }
    assert!(report.entries().iter().any(|entry| entry.element
        == CapabilityElement::Effect {
            clip: first,
            effect: known
        }
        && matches!(entry.support, CapabilitySupport::Simulated { .. })));
    assert!(report.entries().iter().any(|entry| entry.element
        == CapabilityElement::Transition(transition)
        && entry.support
            == CapabilitySupport::Unavailable {
                reason: CapabilityReason::UnknownTransition
            }));
    assert_eq!(report.required_unavailable().count(), 2);
    assert_eq!(consumer.visual(Time::ZERO)[0].effects.instances().len(), 2);
    assert_eq!(consumer.plan().transitions()[0].id(), transition);
    let preparation = consumer.plan().capability_report(&PreparationCapabilities);
    assert!(
        preparation
            .entries()
            .iter()
            .filter(|entry| entry.operation == CapabilityOperation::ApplyEffect)
            .all(|entry| matches!(entry.support, CapabilitySupport::Unavailable { .. }))
    );
}

#[test]
fn overlapping_audio_instances_reach_consumer_in_track_order_with_independent_trim_speed_and_volume()
 {
    let mut project = Project::new(ProjectSettings::default());
    let source = project
        .add_source(MediaSourceSpec::new(
            "shared sound",
            MediaStreams {
                video: false,
                audio: true,
            },
            secs(30.0),
        ))
        .unwrap();
    let first_track = project.add_track(TrackKind::Audio, "first track");
    let second_track = project.add_track(TrackKind::Audio, "second track");
    let first = project
        .add_clip(
            first_track,
            ClipSpec::media_stream(
                "first",
                source,
                MediaKind::Audio,
                interval(0.0, 4.0),
                secs(1.0),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let overlapping = project
        .add_clip(
            first_track,
            ClipSpec::media_stream(
                "overlap",
                source,
                MediaKind::Audio,
                interval(1.0, 4.0),
                secs(10.0),
                Speed::from_multiplier(2.0).unwrap(),
            ),
        )
        .unwrap();
    let other_track = project
        .add_clip(
            second_track,
            ClipSpec::media_stream(
                "other track",
                source,
                MediaKind::Audio,
                interval(0.0, 4.0),
                secs(20.0),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    project
        .set_clip_keyframe(first, KeyframeParameter::Volume, Time::ZERO, 0.2)
        .unwrap();
    project
        .set_clip_keyframe(first, KeyframeParameter::Volume, secs(4.0), 0.8)
        .unwrap();
    let consumer = receive(&project);
    let observed = consumer.audio(secs(2.0));
    assert_eq!(
        observed.iter().map(|item| item.clip).collect::<Vec<_>>(),
        [first, overlapping, other_track]
    );
    assert_eq!(
        observed.iter().map(|item| item.track).collect::<Vec<_>>(),
        [first_track, first_track, second_track]
    );
    assert_eq!(
        observed.iter().map(|item| item.trim).collect::<Vec<_>>(),
        [secs(1.0), secs(10.0), secs(20.0)]
    );
    assert_eq!(observed[0].speed, Speed::NORMAL);
    assert_eq!(observed[1].speed, Speed::from_multiplier(2.0).unwrap());
    assert_eq!(
        observed[0].style,
        project.clip(first).unwrap().evaluated_style_at(secs(2.0))
    );
    assert!((observed[0].style.volume - 0.5).abs() < f32::EPSILON);
    assert!(consumer.visual(secs(2.0)).is_empty());
    assert!(consumer.audio(secs(4.0)).is_empty());
    // Simulation допустима без path, но не превращается в Supported decode.
    let report = consumer.plan().capability_report(&SimulatedExecutor);
    assert!(report.required_unavailable().next().is_none());
    assert_eq!(
        report
            .entries()
            .iter()
            .filter(|entry| entry.operation == CapabilityOperation::DecodeAudio
                && matches!(entry.support, CapabilitySupport::Simulated { .. }))
            .count(),
        3
    );
}
