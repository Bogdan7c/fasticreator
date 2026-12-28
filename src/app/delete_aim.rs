//! Delete человека: куда он целит и что стирает.
//!
//! Цель считают по тому, что выбрано, или берут прежнюю, если на экране сейчас выбор чужой программы
//! ([`DeleteHold`](crate::state::delete_aim::DeleteHold)). Стирает и то и другое одна функция: [`EditorApp::delete_target`].
use super::EditorApp;
use crate::{
    editor::{EditorAction, EditorCommand, PinEdit, transition_edit::remove_transition},
    library::CardKey,
    model::{
        ids::{ClipId, NoteId},
        project::{GapPolicy, MaskEdit, Material, NoteEdit, PatternEdit},
    },
    state::{
        EditorInputZone,
        delete_aim::{DeleteHold, DeleteTarget},
        key_desk::KeyframeSelection,
    },
    ui::left_library::LibraryAction,
};

pub(super) const NO_SELECTED_CLIP: &str = "Select a clip first.";

/// Клавиша не сработала: на экране выбор программы, а своего у человека нет или больше нет.
fn not_your_choice(held: &DeleteHold) -> String {
    let chosen_by = &held.chosen_by;
    format!("Nothing deleted: “{chosen_by}” selected this, not you. Click it first.")
}

impl EditorApp {
    /// К чему относится Delete прямо сейчас: к тому, что держат за человеком, или к тому, что на экране.
    pub(super) fn delete_aim(&self) -> DeleteTarget {
        let held = self.state.held_delete().cloned();
        held.unwrap_or_else(|| self.visible_delete_aim())
    }

    /// То, на что Delete указывает на экране. Старшинство то же, в каком клавишу разбирают: сперва инструмент на кадре, потом
    /// таблица, ноты и библиотека, а за ними монтаж.
    fn visible_delete_aim(&self) -> DeleteTarget {
        let clip = self
            .controller
            .document()
            .sole_subject(self.state.selection().clips())
            .map(|clip| clip.id());
        if let Some((clip, mask)) = clip.zip(self.state.mask_tool.mask_to_delete()) {
            return DeleteTarget::Mask { clip, mask };
        }
        let pins = &self.state.pin_tool;
        if let Some((clip, pin)) = pins.clip().zip(pins.chosen()) {
            return DeleteTarget::Pin { clip, pin };
        }
        if self.state.input_zone() == EditorInputZone::Table
            && let Some(table) = self.state.tables.open_table()
        {
            return DeleteTarget::Cells(table);
        }
        self.chosen_delete_aim()
    }

    /// Цель среди выбранного: без инструментов кадра и таблицы, у которых свои клавиши.
    fn chosen_delete_aim(&self) -> DeleteTarget {
        let notes = self.state.timeline.notes.selected();
        if let Some(note) = notes.first()
            && self.controller.document().pattern_of_note(*note).is_some()
        {
            return DeleteTarget::Notes(notes.to_vec());
        }
        // Щелчок был по словам расшифровки: из монтажа уходят они.
        if self.selected_speech().is_some()
            && let Some(span) = self.state.speech_selection.span()
        {
            return DeleteTarget::Words(span);
        }
        // Щелчок был по карточке библиотеки: стереть вместо неё клип монтажа нельзя.
        if self.state.input_zone() == EditorInputZone::Library {
            if let Some(CardKey::Table(table)) = self.state.library.selected_card() {
                return DeleteTarget::Table(table);
            }
            if let Some(material) = self.state.library.selected_material() {
                return DeleteTarget::Material(material);
            }
        }
        self.montage_delete_aim()
    }

    /// Самое мелкое из выбранного на монтаже: ключ, переход, маркер, отрезок и только потом клипы.
    fn montage_delete_aim(&self) -> DeleteTarget {
        let keys = self.selected_keyframes();
        if !keys.is_empty() {
            return DeleteTarget::Keys(keys);
        }
        if let Some(transition) = self.state.selection().transition() {
            return DeleteTarget::Transition(transition);
        }
        let clips = self.state.selection().clips();
        if !clips.is_empty() {
            return DeleteTarget::Clips(clips.to_vec());
        }
        if let Some(marker) = self.state.marker.selected() {
            return DeleteTarget::Marker(marker);
        }
        let range = self.selected_range();
        range.map_or(DeleteTarget::Nothing, DeleteTarget::Range)
    }

    /// Delete и вырезание: стирают то, куда человек целил. Того, что с тех пор исчезло, другим не заменяют.
    pub(super) fn delete_aimed(&mut self, gap: GapPolicy) {
        let Some(mut held) = self.state.delete_hold().cloned() else {
            let target = self.chosen_delete_aim();
            return self.delete_target(target, gap);
        };
        match self.held_target(&held) {
            Some(target) => {
                let before = self.controller.revision();
                self.delete_target(target, gap);
                if self.controller.revision() != before {
                    // Своё человек стёр, а чужого ещё не выбрал: следующий Delete снова не о нём.
                    held.target = DeleteTarget::Nothing;
                }
                self.state.keep_hand(self.state.input_zone(), Some(held));
            }
            None => self.state.notify(not_your_choice(&held)),
        }
    }

    /// Прежняя цель человека, если на неё ещё смотрят и от неё что-то осталось. `None` — стирать нечего.
    pub(super) fn held_target(&self, held: &DeleteHold) -> Option<DeleteTarget> {
        let is_of_project = matches!(
            held.target,
            DeleteTarget::Table(_) | DeleteTarget::Material(_)
        );
        let seat = self.controller.seat();
        let is_seen = if is_of_project {
            seat.variant == held.seat.variant
        } else {
            seat.sees_montage_of(held.seat)
        };
        let target = is_seen.then(|| held.target.clone());
        self.still_there(target?)
    }

    fn delete_target(&mut self, target: DeleteTarget, gap: GapPolicy) {
        match target {
            DeleteTarget::Nothing | DeleteTarget::Cells(_) => self.state.notify(NO_SELECTED_CLIP),
            DeleteTarget::Mask { clip, mask } => {
                self.edit_clip_mask(clip, MaskEdit::Remove { mask });
            }
            DeleteTarget::Pin { clip, pin } => {
                self.state.pin_tool.choose(None);
                let edit = PinEdit::Remove(pin);
                let command = EditorCommand::EditPins { clip, edit };
                self.apply_actions(vec![EditorAction::Command(command)]);
            }
            DeleteTarget::Notes(notes) => self.delete_notes(&notes),
            DeleteTarget::Words(span) => self.cut_words(span),
            DeleteTarget::Table(table) => {
                self.apply_library_actions(vec![LibraryAction::DeleteTable(table)]);
            }
            DeleteTarget::Material(material) => {
                self.apply_library_actions(vec![match material {
                    Material::Media(media) => LibraryAction::DeleteSource { media },
                    Material::Compound(compound) => LibraryAction::DeleteCompound { compound },
                }]);
            }
            DeleteTarget::Keys(keys) => self.delete_keys(keys),
            DeleteTarget::Transition(transition) => {
                let document = self.controller.document();
                self.apply_command(remove_transition(document, transition, self.link_policy()));
            }
            DeleteTarget::Marker(marker) => {
                self.apply_command(EditorCommand::DeleteMarker { marker });
            }
            DeleteTarget::Range(range) => {
                self.remove_range(range, gap, Vec::new());
            }
            DeleteTarget::Clips(clips) => {
                let links = self.link_policy();
                self.apply_command(EditorCommand::DeleteClips { clips, gap, links });
            }
        }
    }

    fn delete_keys(&mut self, keys: Vec<KeyframeSelection>) {
        self.state.timeline.keys.clear_selection();
        let parts = keys
            .into_iter()
            .map(|key| EditorCommand::DeleteClipKeyframe {
                clip: key.clip,
                parameter: key.parameter,
                at: key.at,
            });
        self.apply_command(EditorCommand::Group(parts.collect()));
    }

    fn delete_notes(&mut self, notes: &[NoteId]) {
        let document = self.controller.document();
        let pattern = notes.first();
        let pattern = pattern.and_then(|note| document.pattern_of_note(*note));
        if let Some(pattern) = pattern {
            let edits = notes.iter().map(|note| NoteEdit::Remove(*note)).collect();
            let edit = PatternEdit::Notes(edits);
            self.apply_command(EditorCommand::EditPattern { pattern, edit });
        }
    }

    /// Что из цели человека ещё есть. Пока на экране чужой выбор, проект меняли и другие.
    fn still_there(&self, target: DeleteTarget) -> Option<DeleteTarget> {
        let document = self.controller.document();
        let clip_of = |clip: ClipId| document.clip(clip);
        let is_there = match &target {
            // Человек ничего и не выбирал.
            DeleteTarget::Nothing => false,
            // Клавиши открытой таблицы до монтажа не доходят, а закрытую стирать нечем.
            DeleteTarget::Cells(_) => false,
            DeleteTarget::Mask { clip, mask } => {
                clip_of(*clip).is_some_and(|clip| clip.mask(*mask).is_some())
            }
            DeleteTarget::Pin { clip, pin } => {
                let pins = clip_of(*clip).and_then(|clip| clip.pins());
                pins.is_some_and(|pins| pins.numbers().any(|known| known == *pin))
            }
            DeleteTarget::Notes(notes) => {
                let left = notes.iter().copied();
                let left = left.filter(|note| document.pattern_of_note(*note).is_some());
                let left: Vec<_> = left.collect();
                return (!left.is_empty()).then_some(DeleteTarget::Notes(left));
            }
            DeleteTarget::Words(span) => self.words_of(*span).is_some(),
            DeleteTarget::Table(table) => document.tables().get(*table).is_some(),
            DeleteTarget::Material(Material::Media(media)) => {
                document.media_source(*media).is_some()
            }
            DeleteTarget::Material(Material::Compound(compound)) => {
                document.compound(*compound).is_some()
            }
            DeleteTarget::Keys(keys) => {
                let left = keys.iter().filter(|key| self.has_key(key)).copied();
                let left: Vec<_> = left.collect();
                return (!left.is_empty()).then_some(DeleteTarget::Keys(left));
            }
            DeleteTarget::Transition(transition) => {
                let mut known = document.transitions().iter();
                known.any(|known| known.id() == *transition)
            }
            DeleteTarget::Marker(marker) => {
                document.markers().iter().any(|own| own.id() == *marker)
            }
            DeleteTarget::Range(range) => range.start() < document.content_duration(),
            DeleteTarget::Clips(clips) => {
                let left = clips.iter().copied();
                let left: Vec<_> = left.filter(|clip| clip_of(*clip).is_some()).collect();
                return (!left.is_empty()).then_some(DeleteTarget::Clips(left));
            }
        };
        is_there.then_some(target)
    }
}
