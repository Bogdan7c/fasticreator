//! Какая операция языка — какая команда документа.
//!
//! Одна таблица даёт перевод в обе стороны, и оба разбора исчерпывающие: ни новая команда документа, ни новая
//! операция не соберутся, пока здесь не появится строка. Поле, которое в документе лежит под другим именем или вместе
//! с соседним, показано прямо в строке: `pin: (clip, number)` значит, что одно имя «pin:12/3» несёт и клип, и номер.
use super::{
    ClipOperation as Clip, EffectOperation as Effect, GraphicOperation as Graphic,
    GroupOperation as Group, KeyOperation as Key, LibraryOperation as Library,
    MaskOperation as Mask, MusicOperation as Music, Operation, PhysicsOperation as Physics,
    RepeatOperation as Repeat, TimelineOperation as Timeline, TitleOperation as Title,
};
use crate::{
    fault::Fault,
    wire::{Around, Wire},
};
use document::{
    editor::{
        CompoundEdit, CopiesEdit, EditorCommand as Command, FamilyEdit, ParticlesEdit, PhysicsEdit,
        PinEdit,
    },
    model::{
        creative::FolderEdit,
        project::{
            CellEdit, FrameEdit, InstrumentEdit, LookEdit, MaskEdit, MotionEdit, MusicEdit, NewRow,
            OtherTakes, OutsideEdit, OutsideListEdit, PathEdit, PatternEdit, PerformanceEdit,
            TableEdit, TakenSpot, TrackEffectChange, TrackState, TrackingEdit,
        },
        shape::ShapeEdit,
        text::TextEdit,
    },
};

/// Читает поле операции под тем именем, под которым его ждёт команда.
macro_rules! bind {
    ($around:expr, $field:ident) => {
        let $field =
            Wire::read($field, $around).map_err(|fault| fault.inside(stringify!($field)))?;
    };
    ($around:expr, $field:ident : $inside:tt) => {
        let $inside =
            Wire::read($field, $around).map_err(|fault| fault.inside(stringify!($field)))?;
    };
}

/// Обратное к [`bind`].
macro_rules! unbind {
    ($field:ident) => {
        Wire::write($field)
    };
    ($field:ident : ( $($part:ident),+ )) => {
        Wire::write(&($($part.to_owned()),+))
    };
    ($field:ident : $inside:ident) => {
        Wire::write($inside)
    };
}

macro_rules! both_ways {
    ($(
        $area:ident {
            $(
                $operation:ident { $( $field:ident $(: $inside:tt)? ),* $(,)? } = $command:tt;
            )+
        }
    )+) => {
        pub(super) fn command_of(
            operation: Operation,
            around: &Around<'_>,
        ) -> Result<Command, Fault> {
            Ok(match operation {
                $(Operation::$area(operation) => match *operation {
                    $($area::$operation { $($field),* } => {
                        $(bind!(around, $field $(: $inside)?);)*
                        #[allow(unused_parens, reason = "скобки держат строку таблицы вместе")]
                        $command
                    })+
                }),+
            })
        }

        #[allow(unused_parens, reason = "скобки держат строку таблицы вместе")]
        pub(super) fn operation_of(command: &Command) -> Operation {
            match command {
                $($($command => Operation::$area(Box::new($area::$operation {
                    $($field: unbind!($field $(: $inside)?)),*
                }))),+),+
            }
        }

        /// Строки таблицы словами: по ним сверяют язык с независимым инвентарём.
        #[cfg(test)]
        pub(super) const ROWS: &[(&str, &str, &str)] = &[$($((
            stringify!($area),
            stringify!($operation),
            stringify!($command),
        )),+),+];
    };
}

both_ways! {
    Timeline {
        PlaceMaterial { material, way: edit, at, links } = (Command::PlaceSource { material, edit, at, links });
        Connect { new: spec } = (Command::ConnectClip { spec });
        Insert { new: spec, place } = (Command::InsertMedia { spec, place });
        AddVoiceTake { file: source, place, older, newer }
            = (Command::AddVoiceTake { source, place, takes: OtherTakes { older, newer } });
        Paste { fragment, at, links } = (Command::PasteClipFragment { fragment, at, links });
        Delete { clips, gap, links } = (Command::DeleteClips { clips, gap, links });
        Split { clips, at, links } = (Command::SplitClips { clips, at, links });
        TrimTo { clips, edge, at, gap, links } = (Command::TrimClipsTo { clips, edge, at, gap, links });
        Trim { clip, edge, at } = (Command::TrimClip { clip, edge, at });
        Move { clip, to: to_track, start } = (Command::MoveClip { clip, to_track, start });
        MoveToNewTrack { kind, place, clips } = (Command::MoveToNewTrack(NewRow { kind, place, clips }));
        ClearSpot { track, range, keep, links }
            = (Command::ClearSpot { spot: TakenSpot { track, range }, keep, links });
        CloseGap { track, at, links } = (Command::CloseGap { track, at, links });
        RemoveRanges { ranges, gap, spared } = (Command::RemoveRanges { ranges, gap, spared });
        RestoreCuts { places, spared } = (Command::RestoreCuts { places, spared });
        FineTrim { trim, by } = (Command::FineTrim { trim, by });
        FreezeFrame { clip, at, duration, links } = (Command::FreezeFrame { clip, at, duration, links });
        Link { clips } = (Command::LinkClips { clips });
        Unlink { clips } = (Command::UnlinkClips { clips });
        SetTrackVisible { track, visible }
            = (Command::SetTrackState { track, state: TrackState::Visibility(visible) });
        SetTrackLocked { track, locked } = (Command::SetTrackState { track, state: TrackState::Lock(locked) });
        SetTrackMuted { track, muted } = (Command::SetTrackState { track, state: TrackState::Muted(muted) });
        SetTrackSolo { track, solo } = (Command::SetTrackState { track, state: TrackState::Solo(solo) });
        SetTrackVolume { track, volume } = (Command::SetTrackState { track, state: TrackState::Volume(volume) });
        SetTrackBalance { track, balance }
            = (Command::SetTrackState { track, state: TrackState::Balance(balance) });
        SetTrackRole { track, role } = (Command::SetTrackState { track, state: TrackState::Role(role) });
        SetTrackDucking { track, ducking }
            = (Command::SetTrackState { track, state: TrackState::Ducking(ducking) });
        AddTrackEffect { track, kind } = (Command::ChangeTrackEffects { track, change: TrackEffectChange::Add(kind) });
        SwitchTrackEffect { track, effect, enabled }
            = (Command::ChangeTrackEffects { track, change: TrackEffectChange::Switch { effect, enabled } });
        AdjustTrackEffect { track, effect, kind }
            = (Command::ChangeTrackEffects { track, change: TrackEffectChange::Adjust { effect, kind } });
        RemoveTrackEffect { track, effect }
            = (Command::ChangeTrackEffects { track, change: TrackEffectChange::Remove(effect) });
        AddTransition { joint, duration, kind } = (Command::AddTransition { joint, duration, kind });
        SetTransitionKind { transition, kind } = (Command::SetTransitionKind { transition, kind });
        SetTransitionDuration { transition, duration } = (Command::SetTransitionDuration { transition, duration });
        RemoveTransition { transition } = (Command::RemoveTransition { transition });
        AddMarker { at } = (Command::AddMarker { at });
        MoveMarker { marker, at } = (Command::MoveMarker { marker, at });
        DeleteMarker { marker } = (Command::DeleteMarker { marker });
        RenameMarker { marker, name } = (Command::RenameMarker { marker, name });
    }
    Clip {
        SetLook { clip, look: edits } = (Command::EditClipStyle { clip, edits });
        ReplaceLook { clip, look: style } = (Command::SetClipStyle { clip, style });
        SetEnabled { clips, enabled, links } = (Command::SetClipsEnabled { clips, enabled, links });
        SetReversed { clips, reversed, links } = (Command::SetClipsReversed { clips, reversed, links });
        SetFades { clip, fades } = (Command::SetClipFades { clip, fades });
        SetEnds { clip, ends } = (Command::SetClipEnds { clip, ends });
        SetBlur { clips, blur } = (Command::SetClipsBlur { clips, blur });
        SetVoiceCare { clip, care } = (Command::SetClipVoiceCare { clip, care });
        SetSteadiness { clip, steadiness } = (Command::SetClipSteadiness { clip, steadiness });
        SetSpeeds { paces, gap, links } = (Command::SetClipSpeeds { paces, gap, links });
        SetSpeedRendering { clip, rendering } = (Command::SetClipSpeedRendering { clip, rendering });
        PasteAttributes { fragment, clips } = (Command::PasteClipAttributes { fragment, clips });
        PasteEffects { fragment, clips } = (Command::PasteClipEffects { fragment, clips });
        SetPlaceAxes { clip, axes } = (Command::SetClipPlaceAxes { clip, axes });
        SetPivot { clip, pivot, seen_at } = (Command::SetClipPivot { clip, pivot, seen_at });
        HoldInPlace { clip, by } = (Command::HoldClipInPlace { clip, by });
        AddMotion { clip, motion } = (Command::EditClipMotion { clip, edit: MotionEdit::Add(motion) });
        ChangeMotion { clip, motion, kind }
            = (Command::EditClipMotion { clip, edit: MotionEdit::Change { motion, kind } });
        SwitchMotion { clip, motion, enabled: is_on }
            = (Command::EditClipMotion { clip, edit: MotionEdit::Switch { motion, is_on } });
        RemoveMotion { clip, motion } = (Command::EditClipMotion { clip, edit: MotionEdit::Remove(motion) });
        StretchMotion { clip, edge, length }
            = (Command::EditClipMotion { clip, edit: MotionEdit::Stretch { edge, length } });
        ReplaceMotions { clip, motions } = (Command::EditClipMotion { clip, edit: MotionEdit::Replace(motions) });
        SetParent { clip, parent, at } = (Command::Family(FamilyEdit::SetParent { clip, parent, at }));
        StandBeside { clip, beside, at } = (Command::Family(FamilyEdit::StandBeside { clip, beside, at }));
        LineUp { clips, way, at } = (Command::Family(FamilyEdit::LineUp { clips, way, at }));
        SetMatte { clip, matte } = (Command::Family(FamilyEdit::SetMatte { clip, matte }));
        WrapPlate { plate, titles, frames, at }
            = (Command::Family(FamilyEdit::Wrap { plate, titles, frames, at }));
        MakeGroup { clips, middle, at } = (Command::Family(FamilyEdit::Group { clips, middle, at }));
        ReleaseGroup { group, at } = (Command::Family(FamilyEdit::Ungroup { group, at }));
        FoldGroup { group, folded } = (Command::Family(FamilyEdit::Fold { group, folded }));
    }
    Key {
        Set { clip, knob: parameter, at, value } = (Command::SetClipKeyframe { clip, parameter, at, value });
        Delete { clip, knob: parameter, at } = (Command::DeleteClipKeyframe { clip, parameter, at });
        Move { clip, keys, by } = (Command::MoveClipKeyframes { clip, keys, by });
        SetEasing { clip, knob: parameter, at, easing }
            = (Command::SetClipKeyframeEasing { clip, parameter, at, easing });
        Repeat { clip, knob: parameter, way } = (Command::RepeatClipKeyframes { clip, parameter, way });
        Stop { clip, knob: parameter, value } = (Command::StopClipAnimation { clip, parameter, value });
        Lead { clip, knob: parameter, lead } = (Command::LeadClipKnob { clip, parameter, lead });
        Record { clip, takes, care } = (Command::RecordClipKnobs { clip, takes, care });
        Bake { clip, knob: parameter } = (Command::BakeClipLead { clip, parameter });
        SetPoint { clip, at, place, bend } = (Command::SetClipPathPoint { clip, at, place, bend });
        MarkPath { clip, at } = (Command::EditClipPath { clip, edit: PathEdit::Mark { at } });
        BendPath { clip, at, bend } = (Command::EditClipPath { clip, edit: PathEdit::Bend { at, bend } });
        PullPath { clip, at, side, tip, other }
            = (Command::EditClipPath { clip, edit: PathEdit::Pull { at, side, tip, other } });
        ShiftPath { clip, by } = (Command::EditClipPath { clip, edit: PathEdit::Shift { by } });
        EvenOutPath { clip } = (Command::EditClipPath { clip, edit: PathEdit::EvenOut });
    }
    Title {
        Write { clip, text } = (Command::EditClipText { clip, edit: TextEdit::Write(text) });
        ReplaceText { clip, range, with } = (Command::EditClipText { clip, edit: TextEdit::Replace { range, with } });
        SetFont { clip, change } = (Command::EditClipText { clip, edit: TextEdit::Font(change) });
        SetValues { clip, values } = (Command::EditClipText { clip, edit: TextEdit::Values(values) });
        SetColor { clip, ink, color } = (Command::EditClipText { clip, edit: TextEdit::Ink { ink, color } });
        SwitchLayer { clip, layer, enabled: on }
            = (Command::EditClipText { clip, edit: TextEdit::Switch { layer, on } });
        Align { clip, alignment } = (Command::EditClipText { clip, edit: TextEdit::Align(alignment) });
        Count { clip, from } = (Command::EditClipText { clip, edit: TextEdit::Count(from) });
        SetOverflow { clip, overflow } = (Command::EditClipText { clip, edit: TextEdit::Overflow(overflow) });
        HoldAt { clip, spot } = (Command::EditClipText { clip, edit: TextEdit::Hold(spot) });
        SetPlate { clip, shape } = (Command::EditClipText { clip, edit: TextEdit::Plate(shape) });
        SetSpoken { clip, shape } = (Command::EditClipText { clip, edit: TextEdit::Spoken(shape) });
        SetPartFont { clip, range, change }
            = (Command::EditClipText { clip, edit: TextEdit::PartFont { range, change } });
        SetPartSize { clip, range, size: percent }
            = (Command::EditClipText { clip, edit: TextEdit::PartSize { range, percent } });
        SetPartColor { clip, range, color }
            = (Command::EditClipText { clip, edit: TextEdit::PartColor { range, color } });
        ResetPart { clip, range } = (Command::EditClipText { clip, edit: TextEdit::ResetPart { range } });
        Dress { clip, template } = (Command::EditClipText { clip, edit: TextEdit::Dress(template) });
        PutBehind { clip, mask, text } = (Command::PutTitleBehind { clip, mask, text });
        PlaceCaptions { captions, dress } = (Command::PlaceCaptions { captions, dress });
        EditCaptions { edits } = (Command::EditCaptions { edits });
        FrameShape { clip, area, at } = (Command::FrameClipShape { clip, area, at });
        BecomeShape { clip, kind } = (Command::EditClipShape { clip, edit: ShapeEdit::Become(kind) });
        SetShape { clip, values } = (Command::EditClipShape { clip, edit: ShapeEdit::Values(values) });
        ResetShape { clip } = (Command::EditClipShape { clip, edit: ShapeEdit::Reset });
    }
    Repeat {
        AddPin { clip, place, at } = (Command::EditPins { clip, edit: PinEdit::Add { place, at } });
        RemovePin { pin: (clip, pin) } = (Command::EditPins { clip, edit: PinEdit::Remove(pin) });
        SetPins { clip, values } = (Command::EditPins { clip, edit: PinEdit::Values(values) });
        ClearPins { clip } = (Command::EditPins { clip, edit: PinEdit::Clear });
        AddCopies { clip, copies } = (Command::EditCopies { clip, edit: CopiesEdit::Add(copies) });
        RemoveCopies { clip } = (Command::EditCopies { clip, edit: CopiesEdit::Remove });
        GuideCopies { clip, guide } = (Command::EditCopies { clip, edit: CopiesEdit::Guide(guide) });
        AddZone { clip, place, radius } = (Command::EditCopies { clip, edit: CopiesEdit::AddZone { place, radius } });
        RemoveZone { zone: (clip, zone) } = (Command::EditCopies { clip, edit: CopiesEdit::RemoveZone(zone) });
        SetCopies { clip, values } = (Command::EditCopies { clip, edit: CopiesEdit::Values(values) });
        SetParticles { clip, values } = (Command::EditParticles { clip, edit: ParticlesEdit::Values(values) });
        SourceParticles { clip, source } = (Command::EditParticles { clip, edit: ParticlesEdit::Source(source) });
        MeetParticles { clip, way: kind, object }
            = (Command::EditParticles { clip, edit: ParticlesEdit::Meeting { kind, object } });
        PictureParticles { clip, media } = (Command::EditParticles { clip, edit: ParticlesEdit::Media(media) });
        ClipParticles { clip, picture } = (Command::EditParticles { clip, edit: ParticlesEdit::Clip(picture) });
        AddParticleForce { clip, push, place, radius }
            = (Command::EditParticles { clip, edit: ParticlesEdit::AddForce { push, place, radius } });
        RemoveParticleForce { force: (clip, force) }
            = (Command::EditParticles { clip, edit: ParticlesEdit::RemoveForce(force) });
    }
    Physics {
        Add { clip, physics } = (Command::EditPhysics { clip, edit: PhysicsEdit::Add(physics) });
        Remove { clip } = (Command::EditPhysics { clip, edit: PhysicsEdit::Remove });
        SetValues { clip, values } = (Command::EditPhysics { clip, edit: PhysicsEdit::Values(values) });
        SetForce { clip, kind } = (Command::EditPhysics { clip, edit: PhysicsEdit::Force(kind) });
        SetMatter { clip, kind } = (Command::EditPhysics { clip, edit: PhysicsEdit::Matter(kind) });
        SetMatterObject { clip, object } = (Command::EditPhysics { clip, edit: PhysicsEdit::MatterObject(object) });
        SetJoint { clip, kind } = (Command::EditPhysics { clip, edit: PhysicsEdit::Joint(kind) });
        Grip { clip, end, held, seen_at }
            = (Command::EditPhysics { clip, edit: PhysicsEdit::Grip { end, held, seen_at } });
        Fasten { clip, held, seen_at }
            = (Command::EditPhysics { clip, edit: PhysicsEdit::Fasten { held, seen_at } });
        ToggleName { clip, other } = (Command::EditPhysics { clip, edit: PhysicsEdit::ToggleName(other) });
        SetSound { clip, sound } = (Command::EditPhysics { clip, edit: PhysicsEdit::Sound(sound) });
        SetRelease { clip, particles } = (Command::EditPhysics { clip, edit: PhysicsEdit::Release(particles) });
        TurnIntoKeys { clip, from, takes }
            = (Command::EditPhysics { clip, edit: PhysicsEdit::TurnIntoKeys { from, takes } });
        ReturnFromKeys { clip } = (Command::EditPhysics { clip, edit: PhysicsEdit::BackToPhysics });
    }
    Effect {
        Add { clip, kind, place: placement } = (Command::AddClipEffect { clip, kind, placement });
        AddLayer { kind: effect, range, place } = (Command::AddEffectLayer { effect, range, place });
        SetEnabled { clip, effect, enabled } = (Command::SetClipEffectEnabled { clip, effect, enabled });
        Rename { clip, effect, name } = (Command::RenameClipEffect { clip, effect, name });
        SetKnobs { clip, effect, values } = (Command::SetClipEffectKnobs { clip, effect, values });
        SetLutInput { clip, effect, input } = (Command::SetClipLutInput { clip, effect, input });
        Replace { clip, effect, kind } = (Command::SetClipEffectKind { clip, effect, kind });
        SetCode { clip, effect, code } = (Command::ChangeEffectCode { clip, effect, code });
        UpdateEverywhere { code } = (Command::UpdateEffectEverywhere { code });
        Remove { clip, effect } = (Command::RemoveClipEffect { clip, effect });
        Move { clip, effect, place: placement } = (Command::MoveClipEffect { clip, effect, placement });
        Share { clip, effect, with: target } = (Command::ShareClipEffect { clip, effect, target });
        AddShared { clips, kind } = (Command::AddSharedEffect { clips, kind });
        Detach { clip, effect } = (Command::DetachClipEffect { clip, effect });
        RemoveShared { clip, effect } = (Command::RemoveSharedEffect { clip, effect });
        AddFolder { clip, content } = (Command::AddEffectFolder { clip, content });
        RenameFolder { clip, folder, name }
            = (Command::EditEffectFolder { clip, folder, edit: FolderEdit::Rename(name) });
        SwitchFolder { clip, folder, enabled }
            = (Command::EditEffectFolder { clip, folder, edit: FolderEdit::Switch { enabled } });
        OrderFolder { clip, folder, order }
            = (Command::EditEffectFolder { clip, folder, edit: FolderEdit::Order(order) });
        MoveFolder { clip, folder, place }
            = (Command::EditEffectFolder { clip, folder, edit: FolderEdit::Move(place) });
        DissolveFolder { clip, folder } = (Command::EditEffectFolder { clip, folder, edit: FolderEdit::Dissolve });
        RemoveFolder { clip, folder } = (Command::EditEffectFolder { clip, folder, edit: FolderEdit::Remove });
    }
    Mask {
        Add { clip, owner, mask: template } = (Command::EditClipMask { clip, edit: MaskEdit::Add { owner, template } });
        Remove { clip, mask } = (Command::EditClipMask { clip, edit: MaskEdit::Remove { mask } });
        SetSettings { clip, mask, settings, seen_at }
            = (Command::EditClipMask { clip, edit: MaskEdit::Settings { mask, settings, seen_at } });
        SetValues { clip, mask, values }
            = (Command::EditClipMask { clip, edit: MaskEdit::Values { mask, values } });
        Reshape { clip, mask, key, contour }
            = (Command::EditClipMask { clip, edit: MaskEdit::Shape { mask, key, contour } });
        EditPoints { clip, mask, edit: change }
            = (Command::EditClipMask { clip, edit: MaskEdit::Points { mask, edit: change } });
        Follow { clip, mask, follow, seen_at }
            = (Command::EditClipMask { clip, edit: MaskEdit::Follow { mask, follow, seen_at } });
        ShowObject { clip, mask, object }
            = (Command::EditClipMask { clip, edit: MaskEdit::Object { mask, object } });
        MaskLooksRight { clip, mask } = (Command::EditClipMask { clip, edit: MaskEdit::LooksRight { mask } });
        AddObject { object, attach, at, lay, when_hidden }
            = (Command::EditTracking(TrackingEdit::Add { object, attach, at, lay, when_hidden }));
        Lay { clip, laying, area, at } = (Command::EditTracking(TrackingEdit::Lay { clip, laying, area, at }));
        Mend { object, path, checked } = (Command::EditTracking(TrackingEdit::Mend { object, path, checked }));
        Retrack { object, path } = (Command::EditTracking(TrackingEdit::Retrack { object, path }));
        PathLooksRight { object } = (Command::EditTracking(TrackingEdit::LooksRight { object }));
        EditSurface { object, edit } = (Command::EditTracking(TrackingEdit::Surface { object, edit }));
        RenameObject { object, name } = (Command::EditTracking(TrackingEdit::Rename { object, name }));
        RemoveObject { object } = (Command::EditTracking(TrackingEdit::Remove { object }));
        FollowObject { clip, follow, seen_at }
            = (Command::EditTracking(TrackingEdit::Follow { clip, follow, seen_at }));
        HoldEnd { clip, end, follow, seen_at }
            = (Command::EditTracking(TrackingEdit::HoldEnd { clip, end, follow, seen_at }));
    }
    Graphic {
        Fold { clips, links, center } = (Command::Compound(CompoundEdit::Fold { clips, links, center }));
        BreakApart { clips, links } = (Command::Compound(CompoundEdit::BreakApart { clips, links }));
        MakeIndependent { clip } = (Command::Compound(CompoundEdit::MakeIndependent { clip }));
        Rename { graphic: compound, name } = (Command::Compound(CompoundEdit::Rename { compound, name }));
        AddDrawing { drawing, length } = (Command::Compound(CompoundEdit::AddDrawing { drawing, length }));
        UpdateDrawing { graphic: compound, drawing }
            = (Command::Compound(CompoundEdit::UpdateDrawing { compound, drawing }));
        FollowFile { graphic: compound, is_followed }
            = (Command::Compound(CompoundEdit::FollowFile { compound, is_followed }));
        AddChart { name, chart: spec, length }
            = (Command::Compound(CompoundEdit::AddChart { name, spec, length }));
        EditChart { graphic: compound, chart: spec }
            = (Command::Compound(CompoundEdit::EditChart { compound, spec }));
        SetEnds { graphic: compound, ends } = (Command::Compound(CompoundEdit::SetEnds { compound, ends }));
        AcceptTemplate { template: (parcel, mark), delivery }
            = (Command::Compound(CompoundEdit::AcceptTemplate { parcel, mark, delivery }));
        MarkTemplate { graphic: compound, mark }
            = (Command::Compound(CompoundEdit::MarkTemplate { compound, mark }));
        Remove { graphic: compound } = (Command::Compound(CompoundEdit::Remove { compound }));
        AddLook { graphic: compound, like }
            = (Command::Compound(CompoundEdit::Look { compound, edit: LookEdit::Add { like } }));
        RenameLook { look: (compound, look), name }
            = (Command::Compound(CompoundEdit::Look { compound, edit: LookEdit::Rename { look, name } }));
        ForgetLook { look: (compound, look), clips }
            = (Command::Compound(CompoundEdit::Look { compound, edit: LookEdit::Forget { look, clips } }));
        RemoveLook { look: (compound, look) }
            = (Command::Compound(CompoundEdit::Look { compound, edit: LookEdit::Remove(look) }));
        Repaint { clip, colors } = (Command::RepaintClip { clip, colors });
        ResetPaint { clip } = (Command::ResetPaint { clip });
        ShowOutside { graphic: compound, socket }
            = (Command::EditOutsideList { compound, edit: OutsideListEdit::Show(socket) });
        HideOutside { graphic: compound, knob }
            = (Command::EditOutsideList { compound, edit: OutsideListEdit::Hide(knob) });
        RenameOutside { graphic: compound, knob: id, name }
            = (Command::EditOutsideList { compound, edit: OutsideListEdit::Rename { id, name } });
        MoveOutside { graphic: compound, knob: id, before }
            = (Command::EditOutsideList { compound, edit: OutsideListEdit::Move { id, before } });
        SetOutside { clip, values } = (Command::EditOutside { clip, edit: OutsideEdit::Put(values) });
        ResetOutside { clip, knob } = (Command::EditOutside { clip, edit: OutsideEdit::Reset(knob) });
        ResetAllOutside { clip } = (Command::EditOutside { clip, edit: OutsideEdit::ResetAll });
        PlaceRows { clip, rows, links } = (Command::PlaceRows { clip, rows, links });
    }
    Library {
        SetProject { settings: edits } = (Command::EditProjectSettings { edits });
        AddMedia { file: spec } = (Command::AddMediaSource { spec });
        RemoveMedia { media, policy } = (Command::RemoveMediaSource { media, policy });
        RelinkMedia { media, path } = (Command::RelinkMediaSource { media, path });
        RenewMedia { media, file: found } = (Command::RenewMediaSource { media, found });
        RecognizeMedia { media, content: mark } = (Command::RecognizeMediaSource { media, mark });
        SetMediaColor { media: sources, color } = (Command::SetSourceColor { sources, color });
        FixSpeech { media, fix, heard } = (Command::FixSpeech { media, fix, heard });
        AddTable { table: spec } = (Command::EditTable(TableEdit::Add(spec)));
        RemoveTable { table } = (Command::EditTable(TableEdit::Remove(table)));
        RenameTable { table, name } = (Command::EditTable(TableEdit::Rename { table, name }));
        RefillTable { table, sheet } = (Command::EditTable(TableEdit::Refill { table, sheet }));
        SetTableFile { table, file } = (Command::EditTable(TableEdit::SetFile { table, file }));
        SetTableMark { table, mark } = (Command::EditTable(TableEdit::SetMark { table, mark }));
        WriteCell { table, row, column, text }
            = (Command::EditTable(TableEdit::Cells { table, edit: CellEdit::Write { row, column, text } }));
        ReplaceCells { table, sheet }
            = (Command::EditTable(TableEdit::Cells { table, edit: CellEdit::Replace(sheet) }));
        PasteCells { table, row, column, cells }
            = (Command::EditTable(TableEdit::Cells { table, edit: CellEdit::Paste { row, column, cells } }));
        InsertRow { table, row } = (Command::EditTable(TableEdit::Cells { table, edit: CellEdit::InsertRow(row) }));
        RemoveRow { table, row } = (Command::EditTable(TableEdit::Cells { table, edit: CellEdit::RemoveRow(row) }));
        AddColumn { table, name } = (Command::EditTable(TableEdit::Cells { table, edit: CellEdit::AddColumn(name) }));
        RenameColumn { table, column, name }
            = (Command::EditTable(TableEdit::Cells { table, edit: CellEdit::RenameColumn { column, name } }));
        RemoveColumn { table, column }
            = (Command::EditTable(TableEdit::Cells { table, edit: CellEdit::RemoveColumn(column) }));
        AddFormat { size, name } = (Command::Frames(FrameEdit::Add { size, name }));
        RenameFormat { format, name } = (Command::Frames(FrameEdit::Rename { format, name }));
        RemoveFormat { format } = (Command::Frames(FrameEdit::Remove(format)));
        SetFormatZone { format, zone } = (Command::Frames(FrameEdit::SetZone { format, zone }));
        FitFormat { format, clips, fit } = (Command::Frames(FrameEdit::Fit { format, clips, fit }));
        ForgetFormat { format, clips, parts } = (Command::Frames(FrameEdit::Forget { format, clips, parts }));
    }
    Music {
        Place { new: place } = (Command::PlaceInstrument(place));
        Rename { instrument, name } = (Command::EditInstrument { instrument, edit: InstrumentEdit::Rename(name) });
        SetValues { instrument, values }
            = (Command::EditInstrument { instrument, edit: InstrumentEdit::SetKnobs(values) });
        SetSound { instrument, sound }
            = (Command::EditInstrument { instrument, edit: InstrumentEdit::BecomeKind(sound) });
        PlayHits { clip, hits } = (Command::EditPerformance { clip, edit: PerformanceEdit::PlayHits(hits) });
        PlayNotes { clip } = (Command::EditPerformance { clip, edit: PerformanceEdit::PlayNotes });
        SetRepeats { clip, repeats }
            = (Command::EditPerformance { clip, edit: PerformanceEdit::SetRepeats(repeats) });
        RenamePattern { pattern, name } = (Command::EditPattern { pattern, edit: PatternEdit::Rename(name) });
        SetPatternLength { pattern, length }
            = (Command::EditPattern { pattern, edit: PatternEdit::SetLength(length) });
        EditNotes { pattern, notes } = (Command::EditPattern { pattern, edit: PatternEdit::Notes(notes) });
        SetTempo { tempo } = (Command::EditMusic(MusicEdit::Tempo(tempo)));
        SetMeter { meter } = (Command::EditMusic(MusicEdit::Meter(meter)));
        SetKey { key } = (Command::EditMusic(MusicEdit::Key(key)));
    }
    Group {
        Group { commands } = (Command::Group(commands));
    }
}
