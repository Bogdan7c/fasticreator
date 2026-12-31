//! Правки документа мимо команд и истории: ими тесты других крейтов собирают себе монтаж.
//!
//! В обычной сборке эти методы закрыты внутри крейта: программа меняет документ через
//! [`EditorController`](crate::editor::EditorController). Тест, которому они нужны, берёт трейт явно:
//! `use crate::test_support::DirectEdits;`.
use crate::model::{
    clip_style::ClipStyle,
    copies::Copies,
    creative::{EffectKind, EffectPlacement, FolderContent, FolderEdit, Joint},
    drawing::Drawing,
    error::ModelError,
    ids::{
        ClipId, CompoundId, EffectId, FolderId, IdAllocator, LinkGroupId, MarkerId, MaskId,
        MediaId, TrackId, TransitionId,
    },
    keyframe::{Bend, Easing, KeyframeParameter},
    knowledge::Knowledge,
    marker::MarkerOpError,
    mask::MaskVector,
    media::{MediaKind, MediaOpError, MediaSourceSpec},
    motion_blur::ClipBlur,
    physics::{ForceKind, Physics},
    project::{
        Clip, ClipClipboard, ClipEdge, ClipFades, ClipOpError, ClipSpec, CompoundOpError,
        EditOutcome, FoldedClips, GapPolicy, InsertedMedia, KnobTake, LinkPolicy, MaskEdit,
        Material, MediaPlace, MotionEdit, NewTrackPlace, OutsideEdit, OutsideListEdit, Project,
        SequenceId, SourceEdit, TrackCleanup, TrackKind, TrackState, TrackingEdit, TrackingOutcome,
    },
    settings::{FrameSize, ProjectSettings, SettingsEdit},
    shape::{LineEnd, ShapeEdit},
    simulation::{ForceNumber, ForcePush, MeetingKind},
    sound_care::VoiceCare,
    source_color::SourceColor,
    speech_fixes::SpeechFix,
    speed_curve::{SpeedCurve, SpeedRendering},
    text::TextEdit,
    time::{Time, TimeRange},
};
use effect_catalog::KnobValues;
use property::KnobValue;

/// Трейт, который отдаёт наружу закрытые методы своего хозяина под их же именами. Правки из `knowing nothing` зависят
/// от ответов служб, а здесь идут так, будто служб ещё не спрашивали: кому нужны ответы, тот правит командой.
macro_rules! opened_for_tests {
    (
        $(#[$about:meta])*
        trait $opened:ident for $owner:ty {
            $(fn $method:ident(&mut self $(, $argument:ident: $kind:ty)*) $(-> $answer:ty)?;)*
        }
        $(knowing nothing {
            $(fn $naive:ident(&mut self $(, $word:ident: $sort:ty)*) $(-> $reply:ty)?;)*
        })?
    ) => {
        $(#[$about])*
        pub trait $opened {
            $(fn $method(&mut self $(, $argument: $kind)*) $(-> $answer)?;)*
            $($(fn $naive(&mut self $(, $word: $sort)*) $(-> $reply)?;)*)?
        }

        impl $opened for $owner {
            $(fn $method(&mut self $(, $argument: $kind)*) $(-> $answer)? {
                // У типа есть свой метод с этим именем, и он важнее метода трейта.
                <$owner>::$method(self $(, $argument)*)
            })*
            $($(fn $naive(&mut self $(, $word: $sort)*) $(-> $reply)? {
                <$owner>::$naive(self $(, $word)*, &Knowledge::default())
            })*)?
        }
    };
}

opened_for_tests! {
    /// Правки монтажа, которые программа делает только командами.
    trait DirectEdits for Project {
        fn paste_clip_fragment(&mut self, fragment: &ClipClipboard, at: Time, links: LinkPolicy) -> Result<Vec<ClipId>, ClipOpError>;
        fn rename_compound(&mut self, id: CompoundId, name: &str) -> Result<EditOutcome, CompoundOpError>;
        fn enter_sequence(&mut self, sequence: SequenceId) -> Result<(), CompoundOpError>;
        fn set_clip_copies(&mut self, clip: ClipId, copies: Option<Copies>) -> Result<EditOutcome, ClipOpError>;
        fn place_clip_effect(&mut self, clip_id: ClipId, kind: EffectKind, placement: EffectPlacement) -> Result<EffectId, ClipOpError>;
        fn set_clip_effect_enabled(&mut self, clip_id: ClipId, effect: EffectId, enabled: bool) -> Result<EditOutcome, ClipOpError>;
        fn set_clip_effect_kind(&mut self, clip_id: ClipId, effect: EffectId, kind: EffectKind) -> Result<EditOutcome, ClipOpError>;
        fn remove_clip_effect(&mut self, clip_id: ClipId, effect: EffectId) -> Result<EditOutcome, ClipOpError>;
        fn move_clip_effect(&mut self, clip_id: ClipId, effect: EffectId, placement: EffectPlacement) -> Result<EditOutcome, ClipOpError>;
        fn add_effect_folder(&mut self, clip_id: ClipId, content: FolderContent) -> Result<FolderId, ClipOpError>;
        fn edit_effect_folder(&mut self, clip_id: ClipId, folder: FolderId, edit: FolderEdit) -> Result<EditOutcome, ClipOpError>;
        fn add_media_source(&mut self, name: &str, kind: MediaKind, duration: Time) -> Result<MediaId, ModelError>;
        fn add_track(&mut self, kind: TrackKind, name: &str) -> TrackId;
        fn move_clip_to_new_track(&mut self, clip: ClipId, start: Time, place: NewTrackPlace) -> Result<TrackId, ClipOpError>;
        fn add_clip(&mut self, track_id: TrackId, spec: ClipSpec) -> Result<ClipId, ClipOpError>;
        fn split_clip(&mut self, clip_id: ClipId, at: Time) -> Result<ClipId, ClipOpError>;
        fn move_clip(&mut self, clip_id: ClipId, to_track: TrackId, start: Time) -> Result<EditOutcome, ClipOpError>;
        fn trim_clip(&mut self, clip_id: ClipId, edge: ClipEdge, at: Time) -> Result<EditOutcome, ClipOpError>;
        fn set_clip_speed(&mut self, clip_id: ClipId, speed: SpeedCurve) -> Result<EditOutcome, ClipOpError>;
        fn set_settings(&mut self, settings: ProjectSettings) -> EditOutcome;
        fn set_clip_style(&mut self, clip_id: ClipId, style: ClipStyle, knowledge: &Knowledge) -> Result<EditOutcome, ClipOpError>;
        fn set_track_state(&mut self, track_id: TrackId, state: TrackState) -> Result<EditOutcome, ClipOpError>;
        fn insert_media(&mut self, spec: ClipSpec, place: MediaPlace) -> Result<InsertedMedia, ClipOpError>;
        fn insert_effect_layer(&mut self, effect: EffectKind, range: TimeRange, place: MediaPlace) -> Result<InsertedMedia, ClipOpError>;
        fn set_clip_voice_care(&mut self, clip: ClipId, care: VoiceCare) -> Result<EditOutcome, ClipOpError>;
        fn remove_ranges(&mut self, ranges: &[TimeRange], gap: GapPolicy, spared: &[TrackId], knowledge: &Knowledge) -> Result<Vec<ClipId>, ClipOpError>;
        fn edit_clip_text(&mut self, clip: ClipId, edit: TextEdit, knowledge: &Knowledge) -> Result<EditOutcome, ClipOpError>;
        fn set_frame_inside(&mut self, compound: CompoundId, frame: FrameSize);
        fn add_clip_effect(&mut self, clip_id: ClipId, kind: EffectKind) -> Result<EffectId, ClipOpError>;
        fn tie_together(&mut self, knowledge: &Knowledge);
        fn edit_settings(&mut self, edits: &[SettingsEdit]) -> Result<EditOutcome, ModelError>;
        fn add_marker(&mut self, at: Time) -> Result<MarkerId, MarkerOpError>;
        fn link_clips(&mut self, clips: &[ClipId]) -> Result<(LinkGroupId, EditOutcome), ClipOpError>;
        fn set_clip_keyframe(&mut self, clip: ClipId, parameter: KeyframeParameter, at: Time, value: impl Into<KnobValue>) -> Result<EditOutcome, ClipOpError>;
        fn delete_clip_keyframe(&mut self, clip: ClipId, parameter: KeyframeParameter, at: Time) -> Result<EditOutcome, ClipOpError>;
        fn set_clip_keyframe_easing(&mut self, clip: ClipId, parameter: KeyframeParameter, at: Time, easing: Easing) -> Result<EditOutcome, ClipOpError>;
        fn bake_clip_lead(&mut self, clip: ClipId, parameter: KeyframeParameter) -> Result<EditOutcome, ClipOpError>;
        fn set_matter_object(&mut self, clip: ClipId, object: Option<ClipId>) -> Result<EditOutcome, ClipOpError>;
        fn set_clips_reversed(&mut self, clips: &[ClipId], reversed: bool, links: LinkPolicy) -> Result<EditOutcome, ClipOpError>;
        fn freeze_frame(&mut self, clip: ClipId, at: Time, duration: Time, links: LinkPolicy) -> Result<ClipId, ClipOpError>;
        fn edit_outside_list(&mut self, compound: CompoundId, edit: OutsideListEdit) -> Result<EditOutcome, ClipOpError>;
        fn edit_outside(&mut self, clip: ClipId, edit: OutsideEdit) -> Result<EditOutcome, ClipOpError>;
        fn set_clip_path_point(&mut self, clip: ClipId, at: Time, place: MaskVector, bend: Bend) -> Result<EditOutcome, ClipOpError>;
        fn set_clip_physics(&mut self, clip: ClipId, physics: Option<Physics>) -> Result<EditOutcome, ClipOpError>;
        fn set_physics_values(&mut self, clip: ClipId, values: &KnobValues) -> Result<EditOutcome, ClipOpError>;
        fn set_force_kind(&mut self, clip: ClipId, force: ForceKind) -> Result<EditOutcome, ClipOpError>;
        fn toggle_physics_name(&mut self, clip: ClipId, other: ClipId) -> Result<EditOutcome, ClipOpError>;
        fn turn_fall_into_keys(&mut self, clip: ClipId, from: Time, takes: &[KnobTake]) -> Result<EditOutcome, ClipOpError>;
        fn bring_fall_back(&mut self, clip: ClipId) -> Result<EditOutcome, ClipOpError>;
        fn set_hit_sound(&mut self, clip: ClipId, sound: Option<MediaId>) -> Result<EditOutcome, ClipOpError>;
        fn set_clips_enabled(&mut self, clips: &[ClipId], enabled: bool, links: LinkPolicy) -> Result<EditOutcome, ClipOpError>;
        fn set_clip_fades(&mut self, clip: ClipId, fades: ClipFades) -> Result<EditOutcome, ClipOpError>;
        fn set_clip_speed_rendering(&mut self, clip: ClipId, rendering: SpeedRendering) -> Result<EditOutcome, ClipOpError>;
        fn edit_clip_shape(&mut self, clip: ClipId, edit: ShapeEdit) -> Result<EditOutcome, ClipOpError>;
        fn set_particle_source(&mut self, clip: ClipId, source: ClipId) -> Result<EditOutcome, ClipOpError>;
        fn set_particle_meeting(&mut self, clip: ClipId, meeting: MeetingKind, object: Option<ClipId>) -> Result<EditOutcome, ClipOpError>;
        fn set_particle_clip(&mut self, clip: ClipId, picture: ClipId) -> Result<EditOutcome, ClipOpError>;
        fn add_particle_force(&mut self, clip: ClipId, push: ForcePush, place: (MaskVector, f32)) -> Result<ForceNumber, ClipOpError>;
        fn remove_particle_force(&mut self, clip: ClipId, force: ForceNumber) -> Result<EditOutcome, ClipOpError>;
        fn set_simulation_values(&mut self, clip: ClipId, values: &KnobValues) -> Result<EditOutcome, ClipOpError>;
        fn set_clips_blur(&mut self, clips: &[ClipId], blur: ClipBlur) -> Result<EditOutcome, ClipOpError>;
        fn set_source_color(&mut self, sources: &[MediaId], color: SourceColor) -> Result<EditOutcome, MediaOpError>;
        fn connect_clip(&mut self, spec: ClipSpec) -> Result<InsertedMedia, ClipOpError>;
        fn add_source(&mut self, spec: MediaSourceSpec) -> Result<MediaId, ModelError>;
        fn relink_media_source(&mut self, media: MediaId, path: &str) -> Result<EditOutcome, MediaOpError>;
        fn split_clips(&mut self, clips: &[ClipId], at: Time, links: LinkPolicy) -> Result<Vec<ClipId>, ClipOpError>;
        fn remove_all_empty_tracks(&mut self) -> TrackCleanup;
        fn add_drawing(&mut self, drawing: Drawing, length: Time) -> Result<CompoundId, ClipOpError>;
        fn add_transition(&mut self, joint: Joint, duration: Time, kind: EffectKind) -> Result<TransitionId, ClipOpError>;
    }
    knowing nothing {
        fn edit_clip_motion(&mut self, id: ClipId, edit: MotionEdit) -> Result<EditOutcome, ClipOpError>;
        fn set_clip_parent(&mut self, child: ClipId, parent: Option<ClipId>, seen_at: Time) -> Result<EditOutcome, ClipOpError>;
        fn fold_into_compound(&mut self, clips: &[ClipId], links: LinkPolicy) -> Result<FoldedClips, ClipOpError>;
        fn set_copies_guide(&mut self, clip: ClipId, guide: ClipId) -> Result<EditOutcome, ClipOpError>;
        fn set_copies_values(&mut self, clip: ClipId, values: &KnobValues) -> Result<EditOutcome, ClipOpError>;
        fn delete_clip(&mut self, clip_id: ClipId) -> Result<Clip, ClipOpError>;
        fn set_grip(&mut self, clip: ClipId, end: LineEnd, held: Option<(ClipId, MaskVector)>, seen_at: Time) -> Result<EditOutcome, ClipOpError>;
        fn fasten_joint(&mut self, joint: ClipId, held: [Option<ClipId>; 2], seen_at: Time) -> Result<EditOutcome, ClipOpError>;
        fn edit_clip_mask(&mut self, clip: ClipId, edit: MaskEdit) -> Result<EditOutcome, ClipOpError>;
        fn remove_range(&mut self, range: TimeRange, gap: GapPolicy, spared: &[TrackId]) -> Result<Vec<ClipId>, ClipOpError>;
        fn set_clip_pivot(&mut self, clip: ClipId, pivot: MaskVector, seen_at: Time) -> Result<EditOutcome, ClipOpError>;
        fn fix_speech(&mut self, media: MediaId, fix: SpeechFix, heard: TimeRange) -> Result<EditOutcome, ClipOpError>;
        fn place_material(&mut self, material: Material, edit: SourceEdit, at: Time, links: LinkPolicy) -> Result<InsertedMedia, ClipOpError>;
        fn edit_tracking(&mut self, edit: TrackingEdit) -> Result<TrackingOutcome, ClipOpError>;
    }
}

opened_for_tests! {
    /// Новые номера без документа.
    trait DirectIds for IdAllocator {
        fn clip(&mut self) -> ClipId;
        fn mask(&mut self) -> MaskId;
    }
}
