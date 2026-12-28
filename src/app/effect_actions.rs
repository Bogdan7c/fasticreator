//! Меню эффекта: обновить, сохранить себе, размножить, посмотреть и выгрузить.
use super::{EditorApp, file_dialogs::FilePurpose};
use crate::model::ids::MotionId;
use crate::model::motion::{Edge, MotionKind};
use crate::model::project::MotionEdit;
use crate::model::time::Time;
use crate::{
    editor::{EditorAction, EditorCommand},
    effect_library::{self, EffectFolder},
    model::{
        creative::EffectKind,
        ids::{ClipId, EffectId, TransitionId},
    },
    state::{
        effect_note::{EffectAction, EffectSubject},
        effect_source::EffectSource,
    },
    ui::{inspector::PresetRequest, notices},
};
use effect_catalog::{Effect, EffectFiles};
use property::Id;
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
        match &self.kind {
            EffectKind::Catalog(settings) => Some(settings.effect().files()),
            EffectKind::Unknown(effect) => effect.copy.as_deref(),
            EffectKind::Lut(_) => None,
        }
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
    pub(super) fn apply_effect_action(&mut self, subject: EffectSubject, action: EffectAction) {
        // Эффект могли убрать отменой, пока было открыто меню.
        let Some(subject) = self.effect_subject(subject) else {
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
            EffectAction::SaveToLibrary => self.save_effect_to_library(&subject),
            EffectAction::DuplicateAndEdit => self.duplicate_effect(&subject),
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

    fn save_effect_to_library(&mut self, subject: &Subject) {
        if let (Some(files), Some(id)) = (subject.files(), subject.kind.catalog_id())
            && self.write_to_library(id, files).is_some()
        {
            self.state.notify("Saved to your effects.");
        }
    }

    /// Копия получает своё имя, встаёт на место оригинала и открывается для правки.
    fn duplicate_effect(&mut self, subject: &Subject) {
        let (Some(files), Some(id)) = (subject.files(), subject.kind.catalog_id()) else {
            return;
        };
        let Some(free) = self.state.effects.free_copy_id(id) else {
            self.state
                .notify("There are too many copies of this effect.");
            return;
        };
        let name = format!("{} copy", subject.kind.label());
        let copy = files.renamed(free, &name).and_then(|files| {
            let effect = Effect::from_files(files.clone())?;
            Ok((files, Arc::new(effect)))
        });
        let (files, code) = match copy {
            Ok(copy) => copy,
            Err(error) => {
                self.state
                    .notify(format!("The effect could not be copied: {error}."));
                return;
            }
        };
        let Some(folder) = self.write_to_library(free, &files) else {
            return;
        };
        if let Some(command) = subject.change_code(code) {
            self.change_effect(command);
        }
        self.show_folder(&folder);
    }

    /// Кладёт файлы в папку эффектов. О неудаче говорит сам.
    fn write_to_library(&mut self, id: Id, files: &EffectFiles) -> Option<std::path::PathBuf> {
        let Some(home) = self.effect_folder.as_ref().map(EffectFolder::path) else {
            self.state.notify(notices::NO_EFFECTS_FOLDER);
            return None;
        };
        match effect_library::write(home, id.as_str(), files) {
            Ok(place) => Some(place),
            Err(error) => {
                self.state
                    .notify(format!("The effect could not be saved: {error}."));
                None
            }
        }
    }

    /// Человек выбрал, куда выгрузить эффект.
    pub(super) fn export_effect(&mut self, id: Id, files: &EffectFiles, parent: &Path) {
        let text = match effect_library::write(parent, id.as_str(), files) {
            Ok(place) => format!("The effect is saved to {}.", place.display()),
            Err(error) => format!("The effect could not be saved: {error}."),
        };
        self.state.notify(text);
    }

    pub(super) fn follow_preset_request(&mut self, request: PresetRequest) {
        let presets = &mut self.state.effect_presets;
        match request {
            PresetRequest::Save {
                effect,
                name,
                values,
            } => {
                let saved = presets.save(effect, &name, values);
                self.explain_keeping(saved, "Preset saved.");
            }
            PresetRequest::Forget { effect, name } => {
                let forgotten = presets.forget(effect, &name);
                self.explain_keeping(forgotten, "Preset deleted.");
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
