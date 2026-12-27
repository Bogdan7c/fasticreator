//! Свои шаблоны: сохранить графику, поставить её в любой проект, обновить до нового издания.
//!
//! Файлы читает и пишет отдельный поток ([`Shelf`]); документ меняется здесь обычными командами, поэтому и
//! вставка, и обновление отменяются.
use super::EditorApp;
use crate::{
    editor::{CommandOutcome, CompoundEdit, EditorAction, EditorCommand},
    model::{
        ids::{ClipId, CompoundId},
        project::{Delivery, LinkPolicy, Project, TemplateMark},
        time::Time,
    },
    project_file::Renumbering,
    template_shelf::{
        Shelf, ShelfNews, ShelfOrder, ShelfPlaces, Template, TemplateDraft, TemplateKey,
    },
    ui::{
        editor_request::{TemplateCopies, TemplateSave},
        notices,
    },
};
use anyhow::Context as _;
use lettering::Fonts;
use media_engine::playback::Wake;
use std::{collections::HashMap, path::PathBuf};

const TEMPLATES_FOLDER: &str = "templates";
/// Распакованные картинки шаблонов. Чистка кэша сюда не заходит: на них ссылаются проекты.
const FILES_FOLDER: &str = "template-files";

#[derive(Default)]
pub(super) struct TemplateDesk {
    /// `None` — папки для данных нет, или поток не запустили.
    shelf: Option<Shelf>,
    /// Что сохраняется: номер просьбы и графика, которой достанется отметка.
    saving: HashMap<u64, CompoundId>,
    asked: u64,
}

impl EditorApp {
    /// Без папки для данных свои шаблоны хранить негде.
    pub(super) fn start_templates(&mut self, wake: Wake) -> anyhow::Result<()> {
        let Some(home) = self.data_folder.clone() else {
            return Ok(());
        };
        let settings = self.workspace.settings().templates.clone();
        let own_folder = || home.join(TEMPLATES_FOLDER);
        let places = ShelfPlaces {
            templates: settings.folder.clone().unwrap_or_else(own_folder),
            files: home.join(FILES_FOLDER),
            fonts: self.fonts.folder().map(PathBuf::from),
            most_bytes: settings.most_bytes(),
        };
        let every = self.config.background.template_check_interval;
        let shelf = Shelf::start(places, Fonts::shared().clone(), every, wake)
            .context("Не удалось запустить чтение шаблонов")?;
        self.templates.shelf = Some(shelf);
        Ok(())
    }

    pub(super) fn follow_templates(&mut self) {
        // Пока клип тянут, документ меняет рука: новости подождут.
        if self.controller.gesture_active() {
            return;
        }
        while let Some(news) = self.templates.shelf.as_ref().and_then(Shelf::news) {
            self.take_template_news(news);
        }
    }

    fn take_template_news(&mut self, news: ShelfNews) {
        let tiles = &mut self.state.library.templates;
        let text = match news {
            ShelfNews::Content(all) => {
                tiles.all = all;
                tiles.unreadable = None;
                return;
            }
            ShelfNews::Unreadable(problem) => {
                let text = notices::templates_unreadable(&problem);
                tiles.unreadable = Some(problem);
                text
            }
            ShelfNews::Saved { ticket, saved } => {
                let compound = self.templates.saving.remove(&ticket);
                match saved {
                    Ok(saved) => {
                        self.mark_saved(compound, saved.mark);
                        notices::template_saved(&saved.name, &saved.left_fonts)
                    }
                    Err(error) => notices::template_not_saved(&error.to_string()),
                }
            }
            ShelfNews::Imported { file, name } => match name {
                Ok(name) => notices::template_imported(&name),
                Err(problem) => {
                    let problem = notices::template_problem_text(&problem);
                    notices::template_not_imported(&file, &problem)
                }
            },
            ShelfNews::Refused(problem) => notices::template_not_changed(&problem),
        };
        self.state.notify(text);
    }

    /// Графика помнит свой шаблон: та же плитка даст ещё одну копию, а не вторую такую же графику.
    fn mark_saved(&mut self, compound: Option<CompoundId>, mark: TemplateMark) {
        // Пока файл писался, графику могли удалить, а проект — закрыть.
        let document = self.controller.document();
        let Some(compound) = compound.filter(|id| document.compound(*id).is_some()) else {
            return;
        };
        let edit = CompoundEdit::MarkTemplate { compound, mark };
        self.apply_actions(vec![EditorAction::Command(EditorCommand::Compound(edit))]);
    }

    /// Проект сменился: номера графики в нём другие.
    pub(super) fn forget_saving_templates(&mut self) {
        self.templates.saving.clear();
    }

    fn ask_shelf(&mut self, order: ShelfOrder) {
        let shelf = self.templates.shelf.as_ref();
        if !shelf.is_some_and(|shelf| shelf.ask(order)) {
            self.state.notify(notices::NO_TEMPLATES);
        }
    }

    pub(super) fn import_templates(&mut self, files: Vec<PathBuf>) {
        for file in files {
            self.ask_shelf(ShelfOrder::Import(file));
        }
    }

    pub(super) fn rename_template(&mut self, key: TemplateKey, name: String) {
        if let Some(path) = self.template_path(key) {
            self.ask_shelf(ShelfOrder::Rename { path, name });
        }
    }

    pub(super) fn remove_template(&mut self, key: TemplateKey) {
        if let Some(path) = self.template_path(key) {
            self.ask_shelf(ShelfOrder::Remove(path));
            self.state.notify(notices::TEMPLATE_REMOVED);
        }
    }

    fn template_path(&self, key: TemplateKey) -> Option<PathBuf> {
        let mut all = self.state.library.templates.all.iter();
        all.find(|it| it.key == key).map(|it| it.path.clone())
    }

    pub(super) fn open_template_folder(&mut self) {
        let Some(folder) = self.templates.shelf.as_ref().map(Shelf::folder) else {
            return self.state.notify(notices::NO_TEMPLATES);
        };
        let folder = folder.to_owned();
        // Пока шаблонов нет, нет и папки, а класть файлы человеку уже надо куда-то.
        if let Err(error) = std::fs::create_dir_all(&folder) {
            let text = notices::template_not_changed(&error.to_string());
            return self.state.notify(text);
        }
        self.show_folder(&folder);
    }

    /// Выделенная графика: клип и что он показывает.
    fn selected_graphic(&self) -> Option<(ClipId, CompoundId)> {
        let document = self.controller.document();
        let clip = document.sole_subject(self.state.selection().clips())?;
        Some((clip.id(), clip.compound()?))
    }

    /// Сохраняет выделенную графику такой, какой её показывает этот клип.
    pub(super) fn save_template(&mut self, save: TemplateSave) {
        let Some((clip, compound)) = self.selected_graphic() else {
            return;
        };
        let document = self.controller.document();
        let parcel = match document.parcel_of(clip, self.controller.knowledge()) {
            Ok(parcel) => parcel,
            Err(error) => return self.state.notify(notices::clip_error_text(error)),
        };
        let entry = document.compound(compound);
        let known = entry.and_then(|entry| entry.template());
        let known = known.filter(|_| save == TemplateSave::NewEdition);
        let tiles = &self.state.library.templates;
        let instead_of = known.and_then(|mark| {
            let (shelved, _) = tiles.of_key(mark.key)?;
            Some((shelved.path.clone(), mark.key))
        });
        let draft = TemplateDraft {
            name: entry.map_or_else(String::new, |entry| entry.name().to_owned()),
            parcel,
            instead_of,
        };
        self.templates.asked += 1;
        let ticket = self.templates.asked;
        self.templates.saving.insert(ticket, compound);
        let draft = Box::new(draft);
        self.ask_shelf(ShelfOrder::Save { ticket, draft });
    }

    /// Отдаёт поставленные клипы: при отказе их нет.
    pub(super) fn place_template(&mut self, key: TemplateKey, at: Time) -> Vec<ClipId> {
        let mut all = self.state.library.templates.all.iter();
        let Some(shelved) = all.find(|it| it.key == key) else {
            self.state.notify(notices::TEMPLATE_GONE);
            return Vec::new();
        };
        let Ok(template) = shelved.content.clone() else {
            self.state.notify(notices::TEMPLATE_UNREADABLE);
            return Vec::new();
        };
        // Такая графика в проекте уже есть: новая копия показывает её же.
        let document = self.controller.document();
        let same = document.compounds().iter();
        let mut same = same.filter(|entry| entry.template() == Some(template.mark));
        let same = same.next().map(|entry| entry.id());
        let delivery = Delivery::Place {
            at: at.max(Time::ZERO),
            links: LinkPolicy::of(self.state.timeline.linked_tracks),
        };
        let done = self.accept_template(&template, same, delivery);
        done.map_or_else(Vec::new, |done| done.change().placed_clips())
    }

    /// Обновляет выделенную графику до издания, которое сейчас на полке.
    pub(super) fn update_from_template(&mut self, copies: TemplateCopies) {
        let Some((clip, compound)) = self.selected_graphic() else {
            return;
        };
        let document = self.controller.document();
        let mark = document.compound(compound).and_then(|it| it.template());
        let tiles = &self.state.library.templates;
        let known = mark.and_then(|mark| tiles.of_key(mark.key));
        let mut all = tiles.all.iter();
        let template = known.and_then(|(shelved, _)| all.find(|it| it.key == shelved.key));
        let Some(Ok(template)) = template.map(|it| it.content.clone()) else {
            return self.state.notify(notices::TEMPLATE_GONE);
        };
        let mut compounds = document.compounds().iter();
        let (known, delivery) = match copies {
            TemplateCopies::All => (Some(compound), Delivery::Renew),
            TemplateCopies::This => {
                // Новое издание в проекте уже может быть: его показывает другая копия.
                let newer = compounds.find(|entry| entry.template() == Some(template.mark));
                (newer.map(|entry| entry.id()), Delivery::Swap { clip })
            }
        };
        self.accept_template(&template, known, delivery);
    }

    /// `known` — графика проекта, которую считают графикой шаблона.
    fn accept_template(
        &mut self,
        template: &Template,
        known: Option<CompoundId>,
        delivery: Delivery,
    ) -> Option<CommandOutcome> {
        let document = self.controller.document();
        let numbers = numbers_for(document, &template.project, known);
        let parcel = match template.renumbered(numbers) {
            Ok(parcel) => Box::new(parcel),
            Err(error) => {
                let text = notices::template_not_imported(
                    &PathBuf::from("The template"),
                    &notices::template_load_error(&error),
                );
                self.state.notify(text);
                return None;
            }
        };
        let edit = CompoundEdit::AcceptTemplate {
            parcel,
            mark: template.mark,
            delivery,
        };
        self.carry_out(EditorCommand::Compound(edit))
    }
}

/// Под какими номерами читать шаблон, чтобы он не задел проект. Файл, который в проекте уже есть, остаётся
/// одним и тем же файлом.
fn numbers_for(document: &Project, template: &Project, known: Option<CompoundId>) -> Renumbering {
    let own = template.parcel_subject().zip(known);
    let own = own.map(|(theirs, ours)| (theirs.value(), ours.value()));
    let same_files = template.media_sources().iter().filter_map(|theirs| {
        let path = theirs.asset_path()?;
        let mut ours = document.media_sources().iter();
        let ours = ours.find(|ours| ours.asset_path() == Some(path))?;
        Some((theirs.id().value(), ours.id().value()))
    });
    Renumbering {
        shift: document.free_number(),
        known: own.into_iter().chain(same_files).collect(),
    }
}

#[cfg(test)]
#[path = "template_tests.rs"]
mod tests;
