use super::*;
use crate::playback::capabilities::*;

struct SupportedExecutor;
impl ExecutionCapabilities for SupportedExecutor {
    fn assess(&self, _: CapabilityOperation, _: CapabilitySubject<'_>) -> CapabilitySupport {
        CapabilitySupport::Supported
    }
}
struct FailedExecutor;
impl ExecutionCapabilities for FailedExecutor {
    fn assess(&self, _: CapabilityOperation, _: CapabilitySubject<'_>) -> CapabilitySupport {
        CapabilitySupport::Unavailable {
            reason: CapabilityReason::Provider("device unavailable".into()),
        }
    }
}

#[test]
fn audio_only_full_plan_reaches_capability_provider_and_preserves_missing_path_error() {
    let mut project = Project::new(ProjectSettings::default());
    let source = project
        .add_source(MediaSourceSpec::new(
            "sound",
            MediaStreams {
                video: false,
                audio: true,
            },
            secs(10.0),
        ))
        .unwrap();
    let track = project.add_track(TrackKind::Audio, "sound");
    let clip = project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "sound",
                source,
                MediaKind::Audio,
                interval(1.0, 4.0),
                secs(2.0),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let consumer = receive(&project);
    assert!(consumer.plan().active_visual_at(secs(2.0)).next().is_none());
    assert_eq!(
        consumer
            .plan()
            .active_audio_at(secs(2.0))
            .next()
            .unwrap()
            .clip()
            .id(),
        clip
    );
    assert!(consumer.plan().active_audio_at(secs(4.0)).next().is_none());
    let report = consumer.plan().capability_report(&SupportedExecutor);
    assert!(
        report
            .entries()
            .iter()
            .any(|entry| entry.operation == CapabilityOperation::MixAudio
                && entry.support == CapabilitySupport::Supported)
    );
    assert!(
        !report
            .entries()
            .iter()
            .any(|entry| entry.operation == CapabilityOperation::ComposeLayers)
    );
    assert_eq!(report.required_unavailable().count(), 1);
    let refusal = report.required_unavailable().next().unwrap();
    assert_eq!(refusal.element, CapabilityElement::Clip(clip));
    assert_eq!(refusal.operation, CapabilityOperation::DecodeAudio);
    assert_eq!(
        refusal.support,
        CapabilitySupport::Unavailable {
            reason: CapabilityReason::MissingAssetPath
        }
    );
    let failed = consumer.plan().capability_report(&FailedExecutor);
    assert!(
        failed
            .entries()
            .iter()
            .any(|entry| entry.operation == CapabilityOperation::MixAudio
                && entry.support
                    == CapabilitySupport::Unavailable {
                        reason: CapabilityReason::Provider("device unavailable".into())
                    })
    );
}

#[test]
fn queries_and_reports_ignore_selection_viewport_and_do_not_change_document() {
    let mut project = Project::new(ProjectSettings::default());
    let track = project.add_track(TrackKind::Text, "titles");
    let clip = project
        .add_clip(track, ClipSpec::text("title", "before", interval(0.0, 4.0)))
        .unwrap();
    let controller = EditorController::new(project);
    let revision = controller.revision();
    let save_state = controller.save_state();
    let bytes = saved_bytes(controller.document());
    let consumer = receive(controller.document());
    let original_plan = consumer.plan().clone();
    let original_report = consumer.plan().capability_report(&PreparationCapabilities);
    let mut selection = ClipSelection::default();
    let mut viewport = crate::state::timeline::TimelineState::default();
    for selected in [true, false] {
        if selected {
            selection.select_only(clip);
        } else {
            selection.clear();
        }
        viewport.scroll_to(
            secs(3.0),
            crate::model::time::TimeSpan::of_project(secs(4.0)),
            100.0,
        );
        viewport.zoom_in(
            20.0,
            crate::model::time::TimeSpan::of_project(secs(4.0)),
            100.0,
        );
        assert_eq!(
            consumer
                .plan()
                .active_visual_at(secs(1.0))
                .next()
                .unwrap()
                .clip()
                .id(),
            clip
        );
        assert_eq!(
            consumer.plan().capability_report(&PreparationCapabilities),
            original_report
        );
        assert_eq!(consumer.plan(), &original_plan);
    }
    assert_eq!(controller.revision(), revision);
    assert_eq!(controller.save_state(), save_state);
    assert!(!controller.can_undo());
    assert_eq!(saved_bytes(controller.document()), bytes);
    let supported = consumer.plan().capability_report(&SupportedExecutor);
    assert!(supported.required_unavailable().next().is_none());
}
