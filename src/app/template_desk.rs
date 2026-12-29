//! Свои шаблоны: сохранить графику, поставить её в любой проект, обновить до нового издания.
//!
//! Файлы читает и пишет хозяин полок ([`crate::shelves`]); документ меняется здесь обычными командами, поэтому и
//! вставка, и обновление отменяются.
use super::{EditorApp, shelf_desk::Awaited};
use crate::{
    editor::{CommandOutcome, CompoundEdit, EditorCommand},
    model::{
        ids::{ClipId, CompoundId},
        project::{Delivery, LinkPolicy, Project},
        time::Time,
    },
    personal_file::IfTaken,
    project_file::Renumbering,
    shelves::{Deed, Order, named},
    template_shelf::{Template, TemplateKey},
    ui::{
        editor_request::{TemplateCopies, TemplateSave},
        notices,
    },
};
use protocol::{ObjectId, ShelfItem, ShelfName};
use std::path::PathBuf;

const SHELF: ShelfName = ShelfName::Templates;

impl EditorApp {
    pub(super) fn import_templates(&mut self, files: Vec<PathBuf>) {
        for from in files {
            let deed = Deed::Import {
                shelf: SHELF,
                from,
                if_taken: IfTaken::AddNumber,
            };
            self.ask_shelf(deed, Awaited::ImportedTemplate);
        }
    }

    pub(super) fn rename_template(&mut self, key: TemplateKey, name: String) {
        if let Some(item) = self.shelved_template(key) {
            let deed = Deed::Rename {
                shelf: SHELF,
                item,
                to: name,
                if_taken: IfTaken::AddNumber,
            };
            self.ask_shelf(self.about_shown(deed), Awaited::RenamedTemplate);
        }
    }

    pub(super) fn remove_template(&mut self, key: TemplateKey) {
        if let Some(item) = self.shelved_template(key) {
            let deed = Deed::Remove { shelf: SHELF, item };
            let removed = Awaited::Word(notices::TEMPLATE_REMOVED);
            self.ask_shelf(self.about_shown(deed), removed);
        }
    }

    /// Просьба о том, что человек видит: файл под этим именем успели сменить — его не трогают.
    fn about_shown(&self, deed: Deed) -> Order {
        let expected = Some(self.shelves.version());
        Order { deed, expected }
    }

    /// Имя, под которым шаблон с этой плитки знает хозяин полок.
    fn shelved_template(&self, key: TemplateKey) -> Option<ShelfItem> {
        let mut all = self.state.library.templates.all.iter();
        all.find(|it| it.key == key).map(|it| named(it.place()))
    }

    pub(super) fn open_template_folder(&mut self) {
        let Some(folder) = self.shelves.home().templates_folder() else {
            return self.state.notify(notices::NO_TEMPLATES);
        };
        let folder = folder.to_owned();
        // Пока шаблонов нет, нет и папки, а класть файлы человеку уже надо куда-то.
        if let Err(error) = std::fs::create_dir_all(&folder) {
            let text = notices::folder_not_made(&error);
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
        let Some(taken) = self.take_for_shelf(SHELF, &ObjectId::Clip(clip.value()), None) else {
            return;
        };
        let entry = self.controller.document().compound(compound);
        let known = entry.and_then(|entry| entry.template());
        let known = known.filter(|_| save == TemplateSave::NewEdition);
        let tiles = &self.state.library.templates;
        // Новое издание заменяет файл, который человек видит на полке. Сменился он с тех пор — остаётся как есть.
        let former = known.and_then(|mark| Some(tiles.of_key(mark.key)?.0.place()));
        let (item, if_taken, expected) = match former {
            Some(former) => (
                named(former),
                IfTaken::Replace,
                Some(self.shelves.version()),
            ),
            None => {
                let name = taken.graphic.map(|(_, name)| name).unwrap_or_default();
                (named(name), IfTaken::AddNumber, None)
            }
        };
        let deed = Deed::Put {
            item,
            content: Box::new(taken.content),
            if_taken,
        };
        self.ask_shelf(Order { deed, expected }, Awaited::Template(Some(compound)));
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
                let text = notices::template_not_placed(&notices::template_load_error(&error));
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
