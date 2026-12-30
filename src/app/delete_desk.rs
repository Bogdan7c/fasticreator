//! Delete, Backspace и удаление со сдвигом. Убирают то, что выбрали последним, а отвечает за это один хозяин —
//! [`LastChoice`](crate::state::last_choice::LastChoice).
//!
//! Нельзя убрать выбранное или выбранного больше нет — окно говорит почему и соседа вместо него не ищет.
use super::EditorApp;
use crate::{
    editor::{
        CopiesEdit, EditorAction, EditorCommand, ParticlesEdit, PinEdit,
        shape_edit::commands_for_shape_knobs, style_edit::EditMoment,
        transition_edit::remove_transition,
    },
    library::CardKey,
    model::{
        ids::{ClipId, EffectId, MaskId},
        mask::{Contour, ContourEdit},
        project::{Clip, GapPolicy, MaskEdit, TrackingEdit},
        shape::{PenPath, ShapeKnob},
        time::Time,
    },
    state::{effect_choice::ChosenEffect, key_desk::KeyframeSelection, last_choice::LastChoice},
    ui::{inspector::effect_removal, left_library::LibraryAction},
};
use property::KnobValue;

const NOTHING_CHOSEN: &str = "Click what you want to delete first.";
const UNDER_THE_HAND: &str = "Finish the current change first.";
const BEHIND_THE_TABLE: &str = "The table covers the timeline. Close it to delete clips.";
const NOTES_OUT_OF_SIGHT: &str = "The selected notes are out of sight. Show them to delete them.";
const TABLE_ROWS: &str = "Delete a row or a column from the menu on its number or name.";
const STILL_IMPORTING: &str = "This file is not in the project yet: there is nothing to delete.";
const NOT_ON_THE_CLIP: &str = "This correction is not on the clip yet: there is nothing to delete.";
const LAST_KNOTS: &str = "A path needs at least two points.";
const LAST_MASK_POINTS: &str =
    "A mask needs at least three points. Right click it to delete the mask.";
const ONLY_CLIPS_ARE_COPIED: &str = "Only clips can be copied. Click a clip first.";
const ONLY_CLIPS_ARE_CUT: &str = "Only whole clips can be cut. Click the clip first.";

/// Почему выбранное не убрали.
type Refused = &'static str;

/// Видно на кадре, и там это берут рукой.
const fn is_on_picture(last: LastChoice) -> bool {
    match last {
        LastChoice::Mask(_)
        | LastChoice::MaskPoint { .. }
        | LastChoice::Contour
        | LastChoice::PenPath
        | LastChoice::Pin { .. }
        | LastChoice::Effect { .. }
        | LastChoice::Zone { .. }
        | LastChoice::Force { .. }
        | LastChoice::Knot { .. }
        | LastChoice::Tracked(_) => true,
        LastChoice::Nothing
        | LastChoice::Clips
        | LastChoice::Transition(_)
        | LastChoice::Marker(_)
        | LastChoice::Range
        | LastChoice::Keys
        | LastChoice::Notes
        | LastChoice::Words
        | LastChoice::Card(_)
        | LastChoice::TableCells => false,
    }
}

/// Видно на таймлайне: открытая таблица это закрывает.
const fn is_on_tracks(last: LastChoice) -> bool {
    match last {
        LastChoice::Clips
        | LastChoice::Transition(_)
        | LastChoice::Marker(_)
        | LastChoice::Range
        | LastChoice::Keys
        | LastChoice::Notes => true,
        LastChoice::Words | LastChoice::Card(_) | LastChoice::TableCells | LastChoice::Nothing => {
            false
        }
        LastChoice::Mask(_)
        | LastChoice::MaskPoint { .. }
        | LastChoice::Contour
        | LastChoice::PenPath
        | LastChoice::Pin { .. }
        | LastChoice::Effect { .. }
        | LastChoice::Zone { .. }
        | LastChoice::Force { .. }
        | LastChoice::Knot { .. }
        | LastChoice::Tracked(_) => false,
    }
}

impl EditorApp {
    /// Убирает то, что выбрали последним. Дыру после клипов и отрезка закрывают по `gap`.
    pub(super) fn delete_chosen(&mut self, gap: GapPolicy) {
        self.settle_choice();
        let last = self.state.last_choice();
        if !self.is_there(last) {
            return self.state.notify(NOTHING_CHOSEN);
        }
        // Убрать вещь из-под пальцев — не то, о чём просят.
        if self.controller.gesture_active() && is_on_picture(last) {
            return self.state.notify(UNDER_THE_HAND);
        }
        if self.state.tables.open_table().is_some() && is_on_tracks(last) {
            return self.state.notify(BEHIND_THE_TABLE);
        }
        if let Err(reason) = self.delete(last, gap) {
            self.state.notify(reason);
        }
    }

    fn delete(&mut self, last: LastChoice, gap: GapPolicy) -> Result<(), Refused> {
        let document = self.controller.document();
        let command = match last {
            LastChoice::Nothing => return Err(NOTHING_CHOSEN),
            LastChoice::Clips => self.clip_removal(self.taken_clips(), gap),
            LastChoice::Transition(transition) => {
                remove_transition(document, transition, self.link_policy())
            }
            LastChoice::Marker(marker) => EditorCommand::DeleteMarker { marker },
            LastChoice::Range => {
                if let Some(range) = self.selected_range() {
                    self.remove_range(range, gap, Vec::new());
                }
                return Ok(());
            }
            LastChoice::Keys => {
                let keys = self.live_keyframes().into_iter();
                let parts = keys.map(|key| EditorCommand::DeleteClipKeyframe {
                    clip: key.clip,
                    parameter: key.parameter,
                    at: key.at,
                });
                EditorCommand::Group(parts.collect())
            }
            // Видимые ноты правит их стол: сюда доходят только спрятанные.
            LastChoice::Notes => return Err(NOTES_OUT_OF_SIGHT),
            LastChoice::Mask(mask) => {
                let clip = self.edited_clip().ok_or(NOTHING_CHOSEN)?.id();
                let edit = MaskEdit::Remove { mask };
                EditorCommand::EditClipMask { clip, edit }
            }
            LastChoice::MaskPoint { mask, index } => {
                let clip = self.edited_clip().ok_or(NOTHING_CHOSEN)?;
                let contour = self.seen_contour(clip, mask).ok_or(NOTHING_CHOSEN)?;
                contour.without_point(index).ok_or(LAST_MASK_POINTS)?;
                let edit = ContourEdit::Remove { index };
                EditorCommand::EditClipMask {
                    clip: clip.id(),
                    edit: MaskEdit::Points { mask, edit },
                }
            }
            LastChoice::Contour => {
                self.undo_draft_point();
                return Ok(());
            }
            LastChoice::PenPath => {
                self.state.draw_tool.undo_point();
                return Ok(());
            }
            LastChoice::Pin { clip, pin } => {
                let edit = PinEdit::Remove(pin);
                EditorCommand::EditPins { clip, edit }
            }
            LastChoice::Effect { clip, effect } => {
                let effect = self.placed_effect(clip, effect).ok_or(NOT_ON_THE_CLIP)?;
                let selected = self.state.selection().clips();
                effect_removal(document, clip, effect, selected).ok_or(NOTHING_CHOSEN)?
            }
            LastChoice::Zone { clip, zone } => EditorCommand::EditCopies {
                clip,
                edit: CopiesEdit::RemoveZone(zone),
            },
            LastChoice::Force { clip, force } => EditorCommand::EditParticles {
                clip,
                edit: ParticlesEdit::RemoveForce(force),
            },
            LastChoice::Knot { clip, index } => self.without_knot(clip, index).ok_or(LAST_KNOTS)?,
            LastChoice::Tracked(object) => {
                EditorCommand::EditTracking(TrackingEdit::Remove { object })
            }
            LastChoice::Words => {
                self.cut_speech();
                return Ok(());
            }
            LastChoice::Card(key) => {
                let removal = match key {
                    CardKey::Source(media) => LibraryAction::DeleteSource { media },
                    CardKey::Compound(compound) => LibraryAction::DeleteCompound { compound },
                    CardKey::Table(table) => LibraryAction::DeleteTable(table),
                    CardKey::Import(_) => return Err(STILL_IMPORTING),
                };
                self.apply_library_actions(vec![removal]);
                return Ok(());
            }
            LastChoice::TableCells => return Err(TABLE_ROWS),
        };
        self.apply_actions(vec![EditorAction::Command(command)]);
        Ok(())
    }

    /// Есть ли ещё в проекте то, что выбрали последним. Его могли отменить или убрать чужими руками.
    pub(super) fn is_there(&self, last: LastChoice) -> bool {
        let document = self.controller.document();
        let clip = |clip: ClipId| document.clip(clip);
        match last {
            LastChoice::Nothing => false,
            LastChoice::Clips => {
                let mut selected = self.state.selection().clips().iter();
                selected.all(|own| clip(*own).is_some())
            }
            LastChoice::Transition(transition) => {
                let mut alive = document.transitions().iter();
                alive.any(|own| own.id() == transition)
            }
            LastChoice::Marker(marker) => document.markers().iter().any(|own| own.id() == marker),
            LastChoice::Range => self.selected_range().is_some(),
            LastChoice::Keys => !self.live_keyframes().is_empty(),
            LastChoice::Notes => {
                let mut selected = self.state.timeline.notes.selected().iter();
                selected.any(|note| document.pattern_of_note(*note).is_some())
            }
            LastChoice::Mask(mask) => self
                .edited_clip()
                .is_some_and(|clip| clip.mask(mask).is_some()),
            LastChoice::MaskPoint { mask, index } => {
                let contour = self.edited_clip();
                let contour = contour.and_then(|clip| self.seen_contour(clip, mask));
                contour.is_some_and(|contour| index < contour.points().len())
            }
            // Контур и путь пера ещё не в проекте: они есть, пока их рисуют.
            LastChoice::Contour | LastChoice::PenPath => true,
            LastChoice::Pin { clip: owner, pin } => {
                let pins = clip(owner).and_then(Clip::pins);
                pins.is_some_and(|pins| pins.numbers().any(|own| own == pin))
            }
            LastChoice::Effect {
                clip: owner,
                effect,
            } => clip(owner).is_some_and(|clip| match effect {
                ChosenEffect::Offered => true,
                ChosenEffect::Placed(effect) => clip.effects().instance(effect).is_some(),
            }),
            LastChoice::Zone { clip: owner, zone } => {
                let copies = clip(owner).and_then(Clip::copies);
                copies.is_some_and(|copies| copies.zones().any(|own| own == zone))
            }
            LastChoice::Force { clip: owner, force } => {
                let simulation = clip(owner).and_then(Clip::simulation);
                simulation.is_some_and(|own| own.forces().any(|own| own == force))
            }
            LastChoice::Knot { clip: owner, index } => {
                let path = clip(owner).and_then(|clip| self.seen_path(clip));
                path.is_some_and(|path| index < path.points().len())
            }
            LastChoice::Tracked(object) => document.tracked_objects().get(object).is_some(),
            LastChoice::Words => self.speech_words().is_some(),
            LastChoice::Card(CardKey::Source(media)) => document.media_source(media).is_some(),
            LastChoice::Card(CardKey::Compound(compound)) => document.compound(compound).is_some(),
            LastChoice::Card(CardKey::Table(table)) => document.tables().get(table).is_some(),
            LastChoice::Card(CardKey::Import(import)) => self.imports.get(import).is_some(),
            LastChoice::TableCells => true,
        }
    }

    /// Клипы, которых касается то, что делают с выделенным: при включённой связи — вместе с парами. Выделить могли и без пары, а связь
    /// включить потом. Удаляют, копируют и вырезают всегда ровно их.
    pub(super) fn taken_clips(&self) -> Vec<ClipId> {
        let (document, links) = (self.controller.document(), self.link_policy());
        let mut taken = self.state.selection().clips().to_vec();
        // Парой бывает и группа, а у клипов в ней есть свои пары: список растёт, пока есть кого добавить.
        loop {
            let wider = document.with_partners(&taken, links);
            if wider.len() == taken.len() {
                return taken;
            }
            taken = wider;
        }
    }

    pub(super) fn clip_removal(&self, clips: Vec<ClipId>, gap: GapPolicy) -> EditorCommand {
        EditorCommand::DeleteClips {
            clips,
            gap,
            links: self.link_policy(),
        }
    }

    /// Почему копию клипов сейчас не взять. Выбранная часть клипа копированию не мешает: вместе с ней выделен и сам клип.
    pub(super) fn why_not_copied(&self) -> Option<Refused> {
        let last = self.state.last_choice();
        let is_about_clips =
            matches!(last, LastChoice::Nothing | LastChoice::Clips) || last.is_inside_clip();
        (!is_about_clips).then_some(ONLY_CLIPS_ARE_COPIED)
    }

    /// Почему выбранное не вырезать. Вырезанное должно возвращаться вставкой, а вставить умеют только клипы.
    pub(super) fn why_not_cut(&self) -> Option<Refused> {
        (self.state.last_choice() != LastChoice::Clips).then_some(ONLY_CLIPS_ARE_CUT)
    }

    /// Клип, которому принадлежат открытые инструменты.
    pub(super) fn edited_clip(&self) -> Option<&Clip> {
        let selected = self.state.selection().clips();
        self.controller.document().sole_subject(selected)
    }

    /// Выбранные ключи, которые ещё стоят на дорожках. После отмены или смены выделения адрес может указывать в пустоту или на
    /// чужой клип: такой ключ выделенным не считается.
    fn live_keyframes(&self) -> Vec<KeyframeSelection> {
        let selected = self.state.timeline.keys.selected();
        // Чей это ряд, выясняют по всему выделению: без ключей спрашивать незачем.
        if selected.is_empty() {
            return Vec::new();
        }
        let Some(clip) = self.edited_clip() else {
            return Vec::new();
        };
        let is_there = |key: &&KeyframeSelection| {
            let track = clip.keyframe_track(key.parameter);
            clip.id() == key.clip && track.is_some_and(|track| track.key_at(key.at).is_some())
        };
        selected.iter().filter(is_there).copied().collect()
    }

    /// Ключи, выделенные в раскрытой панели.
    pub(super) fn selected_keyframes(&self) -> Vec<KeyframeSelection> {
        if self.state.timeline.keys.is_open() {
            self.live_keyframes()
        } else {
            Vec::new()
        }
    }

    /// Мгновение монтажа, которое показывает плеер.
    fn seen_moment(&self) -> Time {
        let playhead = self.state.player.playhead();
        self.controller.document().shown_time(playhead)
    }

    /// Путь, нарисованный пером, каким он виден сейчас. `None` — это не путь.
    pub(super) fn seen_path(&self, clip: &Clip) -> Option<PenPath> {
        clip.shape()?.path_at(clip.local_time(self.seen_moment()))
    }

    /// Контур маски, каким он виден сейчас. `None` — такой маски у клипа нет.
    pub(super) fn seen_contour(&self, clip: &Clip, mask: MaskId) -> Option<Contour> {
        let at = clip.local_time(self.seen_moment());
        Some(clip.mask(mask)?.contour_at(at))
    }

    /// Правка, которая убирает точку пути. `None` — без неё пути не останется.
    fn without_knot(&self, clip: ClipId, index: usize) -> Option<EditorCommand> {
        let document = self.controller.document();
        let clip = document.clip(clip)?;
        let path = self.seen_path(clip)?.without_point(index)?;
        let form = [(ShapeKnob::Form.id(), KnobValue::Form(path.form()))];
        let moment = EditMoment::new(document, self.seen_moment());
        commands_for_shape_knobs(clip, &form, moment).pop()
    }

    /// Правка, которая лежит на клипе. Предложенная коррекция ложится от первого движения ручки и тогда уже на нём.
    pub(super) fn placed_effect(&self, clip: ClipId, chosen: ChosenEffect) -> Option<EffectId> {
        let open = match chosen {
            ChosenEffect::Placed(_) => chosen,
            ChosenEffect::Offered => {
                let clip = self.controller.document().clip(clip)?;
                self.state.effect_choice.of(clip)?
            }
        };
        match open {
            ChosenEffect::Placed(effect) => Some(effect),
            ChosenEffect::Offered => None,
        }
    }
}
