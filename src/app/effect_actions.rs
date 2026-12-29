//! Меню эффекта: обновить, сохранить себе, размножить, посмотреть и выгрузить.
use super::{
    EditorApp,
    file_dialogs::FilePurpose,
    shelf_desk::{Awaited, place_of},
};
use crate::model::ids::MotionId;
use crate::model::motion::{Edge, MotionKind};
use crate::model::project::MotionEdit;
use crate::model::time::Time;
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{
        creative::EffectKind,
        ids::{ClipId, EffectId, TransitionId},
    },
    personal_file::IfTaken,
    shelves::{Content, Deed, Exported, Taken, code_of, named},
    state::{
        effect_note::{EffectAction, EffectSubject},
        effect_source::EffectSource,
    },
    ui::{inspector::PresetRequest, notices},
};
use effect_catalog::{Effect, EffectFiles};
use property::Id;
use protocol::{ShelfItem, ShelfName};
use std::{path::Path, sync::Arc};

/// Где стоит эффект.
#[derive(Clone, Copy)]
enum Place {
    Clip(ClipId, EffectId),
    Cut(TransitionId),
    /// На свободном краю клипа.
    Edge {
        clip: ClipId,
        motion: MotionId,
        edge: Edge,
        duration: Time,
    },
}

/// Эффект, о котором просят, со всем, что для этого нужно.
struct Subject {
    /// Где он стоит. `None` — лежит в библиотеке.
    place: Option<Place>,
    kind: EffectKind,
}

impl Subject {
    fn files(&self) -> Option<&EffectFiles> {
        code_of(&self.kind)
    }

    /// Правка, которая ставит на его место код `code`. `None` — места нет: он в библиотеке.
    fn change_code(&self, code: Arc<Effect>) -> Option<EditorCommand> {
        Some(match self.place? {
            Place::Clip(clip, effect) => EditorCommand::ChangeEffectCode { clip, effect, code },
            Place::Cut(transition) => EditorCommand::SetTransitionKind {
                transition,
                kind: self.kind.with_code(&code)?,
            },
            Place::Edge {
                clip,
                motion,
                edge,
                duration,
            } => EditorCommand::EditClipMotion {
                clip,
                edit: MotionEdit::Change {
                    motion,
                    kind: MotionKind::Join {
                        edge,
                        duration,
                        effect: self.kind.with_code(&code)?,
                    },
                },
            },
        })
    }
}

impl EditorApp {
    pub(super) fn apply_effect_action(&mut self, named: EffectSubject, action: EffectAction) {
        // Эффект могли убрать отменой, пока было открыто меню.
        let Some(subject) = self.effect_subject(named) else {
            self.state.notify(notices::EFFECT_IS_GONE);
            return;
        };
        match action {
            EffectAction::CheckAgain => {
                if let Some(settings) = subject.kind.settings() {
                    let effect = Arc::clone(settings.effect());
                    self.playback.check_effect_again(effect);
                }
            }
            EffectAction::Update => self.update_effect(&subject),
            EffectAction::UpdateEverywhere => {
                if let Some(code) = self.state.effects.other_version(&subject.kind).cloned() {
                    self.change_effect(EditorCommand::UpdateEffectEverywhere { code });
                }
            }
            EffectAction::SaveToLibrary => self.save_effect_to_library(named),
            EffectAction::DuplicateAndEdit => self.duplicate_effect(named, &subject),
            EffectAction::ViewSource => {
                let source = subject.files();
                let source = source.map(|files| EffectSource::new(subject.kind.label(), files));
                self.state.effect_source = source;
            }
            EffectAction::Export => {
                if let (Some(files), Some(id)) = (subject.files(), subject.kind.catalog_id()) {
                    let files = files.clone();
                    self.ask_for_file(FilePurpose::ExportEffect { id, files });
                }
            }
        }
    }

    fn effect_subject(&self, subject: EffectSubject) -> Option<Subject> {
        match subject {
            EffectSubject::Placed(id) => {
                let tracks = self.controller.document().tracks().iter();
                let mut clips = tracks.flat_map(|track| track.clips());
                clips.find_map(|clip| {
                    let instance = clip.effects().instance(id)?;
                    Some(Subject {
                        place: Some(Place::Clip(clip.id(), id)),
                        kind: instance.kind().clone(),
                    })
                })
            }
            EffectSubject::Joining(id) => {
                let mut transitions = self.controller.document().transitions().iter();
                let transition = transitions.find(|it| it.id() == id)?;
                Some(Subject {
                    place: Some(Place::Cut(id)),
                    kind: transition.kind().clone(),
                })
            }
            EffectSubject::OnEdge(id) => {
                let tracks = self.controller.document().tracks().iter();
                let mut clips = tracks.flat_map(|track| track.clips());
                clips.find_map(|clip| match clip.motions().get(id)?.kind() {
                    MotionKind::Join {
                        edge,
                        duration,
                        effect,
                    } => Some(Subject {
                        place: Some(Place::Edge {
                            clip: clip.id(),
                            motion: id,
                            edge: *edge,
                            duration: *duration,
                        }),
                        kind: effect.clone(),
                    }),
                    _ => None,
                })
            }
            EffectSubject::Library(id) => Some(Subject {
                place: None,
                kind: EffectKind::from(self.state.effects.effect(id)?),
            }),
        }
    }

    fn change_effect(&mut self, command: EditorCommand) {
        self.apply_actions(vec![EditorAction::Command(command)]);
    }

    fn update_effect(&mut self, subject: &Subject) {
        let code = self.state.effects.other_version(&subject.kind).cloned();
        if let Some(command) = code.and_then(|code| subject.change_code(code)) {
            self.change_effect(command);
        }
    }

    /// Код берут из подтверждённого монтажа: туда он попал с проектом, а в библиотеке этого человека его ещё нет.
    fn save_effect_to_library(&mut self, subject: EffectSubject) {
        let taken =
            place_of(subject).and_then(|from| self.take_for_shelf(ShelfName::Effects, &from, None));
        if let Some(Taken {
            content,
            effect: Some(id),
            ..
        }) = taken
        {
            self.shelve_effect(id, content, Awaited::Word("Saved to your effects."));
        }
    }

    fn shelve_effect(&mut self, id: Id, content: Content, awaited: Awaited) {
        let deed = Deed::Put {
            item: named(id.as_str()),
            content: Box::new(content),
            if_taken: IfTaken::Refuse,
        };
        self.ask_shelf(deed, awaited);
    }

    /// Копия получает своё имя и ложится в библиотеку, а потом встаёт на место оригинала и открывается для правки.
    fn duplicate_effect(&mut self, subject: EffectSubject, original: &Subject) {
        let (Some(files), Some(id)) = (original.files(), original.kind.catalog_id()) else {
            return;
        };
        let Some(free) = self.state.effects.free_copy_id(id) else {
            self.state
                .notify("There are too many copies of this effect.");
            return;
        };
        let name = format!("{} copy", original.kind.label());
        let copy = files.renamed(free, &name).and_then(|files| {
            let effect = Effect::from_files(files.clone())?;
            Ok((files, Arc::new(effect)))
        });
        match copy {
            Ok((files, code)) => {
                self.shelve_effect(
                    free,
                    Content::Effect(files),
                    Awaited::Copy { subject, code },
                );
            }
            Err(error) => self
                .state
                .notify(format!("The effect could not be copied: {error}.")),
        }
    }

    /// Копия легла в библиотеку: встаёт на место оригинала, если он ещё стоит.
    pub(super) fn wear_copy(&mut self, subject: EffectSubject, code: Arc<Effect>) {
        let original = self.effect_subject(subject);
        if let Some(command) = original.and_then(|original| original.change_code(code)) {
            self.change_effect(command);
        }
    }

    /// Человек выбрал, куда выгрузить эффект.
    pub(super) fn export_effect(&mut self, id: Id, files: EffectFiles, parent: &Path) {
        let deed = Deed::Export {
            what: Exported::Effect { id, files },
            into: parent.to_owned(),
        };
        self.ask_shelf(deed, Awaited::Exported);
    }

    pub(super) fn follow_preset_request(&mut self, request: PresetRequest) {
        match request {
            PresetRequest::Save { subject, name, at } => {
                let taken = place_of(subject)
                    .and_then(|from| self.take_for_shelf(ShelfName::EffectPresets, &from, at));
                if let Some(Taken {
                    content, effect, ..
                }) = taken
                {
                    let effect = effect.map(|id| id.as_str().to_owned());
                    let item = ShelfItem { effect, name };
                    self.put_in_list(item, content, "Preset saved.");
                }
            }
            PresetRequest::Forget { effect, name } => {
                let effect = Some(effect.as_str().to_owned());
                let item = ShelfItem { effect, name };
                self.remove_from_list(ShelfName::EffectPresets, item, "Preset deleted.");
            }
        }
    }

    pub(super) fn toggle_favorite_effect(&mut self, effect: Id) {
        let is_known = self.state.library.favorites.contains(&effect);
        self.change_settings(|own| {
            let favorites = &mut own.favorite_effects;
            favorites.retain(|name| name != effect.as_str());
            if !is_known {
                favorites.push(effect.as_str().to_owned());
            }
        });
    }

    pub(super) fn show_effect_source(&mut self, ui: &mut egui::Ui) {
        if let Some(source) = &mut self.state.effect_source
            && crate::ui::effect_source::show(ui, source, &self.config)
        {
            self.state.effect_source = None;
        }
    }
}

#[cfg(test)]
#[path = "effect_action_tests.rs"]
mod tests;
