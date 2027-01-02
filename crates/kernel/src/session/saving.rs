//! Запись проекта в файл. Все ветки уходят одним снимком, взятым под одним замком: ветка, принятая в главную, не окажется в
//! файле и там и там или нигде.
//!
//! Начинает и заканчивает запись главная ветка, по её метке запись и узнают. Что из записанного с тех пор стало другим, каждая
//! ветка решает сама.
use super::{
    branches::{Branches, Grown},
    host::{Host, name_of},
    state::{Inside, Released, Writing},
};
use crate::{
    events::{Cause, News},
    record,
    time::Now,
};
use document::{
    editor::{
        AutosaveBegin, AutosaveScope, CountBegin, PastWork, SaveBegin, SaveState, SaveTarget,
        SaveTicket,
    },
    model::{identity::ProjectIdentity, project::Project},
    project_file::{SavedVariant, Variants},
};
use protocol::{EventBody, VariantId};
use std::{sync::Arc, time::SystemTime};

/// Проект целиком: главная ветка и остальные.
#[derive(Clone, Debug, PartialEq)]
pub struct Whole {
    pub document: Project,
    pub variants: Variants,
}

impl From<Project> for Whole {
    /// Проект с одной главной веткой.
    fn from(document: Project) -> Self {
        Self {
            document,
            variants: Variants::NONE,
        }
    }
}

// Назад версия работы не идёт, поэтому по ней и судят, что новее: копия, файл или то, с чем человек согласился расстаться.
pub use protocol::WorkVersion;

/// Каким проект был в один миг: до какого места дошла работа и какую ветку показывали. Выбор ветки — не работа, расставаясь с ним, никого
/// не спрашивают, но файл открывается на ней же, и поэтому в счёт он входит.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub work: WorkVersion,
    /// Сколько раз показанную ветку меняли с тех пор, как проект открыли.
    pub choices: u64,
}

impl Moment {
    /// Нет ли в `other` чего-нибудь новее.
    pub fn covers(self, other: Self) -> bool {
        other.work <= self.work && other.choices <= self.choices
    }
}

/// Начатая запись. Метку возвращают вместе с тем, чем она кончилась.
#[derive(Clone, Debug)]
pub struct ProjectSave {
    pub ticket: SaveTicket,
    /// Главная ветка.
    pub snapshot: Arc<Project>,
    pub variants: Variants,
    /// Всё до этого мига в снимок вошло.
    pub at: Moment,
    /// Личность, с которой проект записывают.
    pub identity: Option<ProjectIdentity>,
}

/// Что именно пора записать.
#[derive(Clone, Debug)]
pub enum AutosaveStart {
    Project(ProjectSave),
    /// Один счёт номеров.
    Counter(CountBegin),
}

impl Branches {
    /// Ветки, какими они ложатся в файл.
    fn saved(&self) -> Variants {
        let list = self.each_grown().map(|(variant, grown)| {
            let document = grown.branch.editor.confirmed_document();
            grown.saved(variant, document.clone())
        });
        Variants {
            shown: self.shown().0,
            next: self.next(),
            list: list.collect(),
        }
    }

    /// Есть ли рядом с главной то, чего нет в файле. Чего ещё не сверили, того в нём, может быть, и нет.
    fn is_ahead_of_file(&self) -> bool {
        let mut grown = self.each_grown();
        self.changes() != self.changes_in_file
            || grown.any(|(_, grown)| grown.is_unsaved() != Some(false))
    }
}

impl Grown {
    /// Какой ветка ложится в файл с этим документом.
    pub fn saved(&self, variant: VariantId, document: Project) -> SavedVariant {
        SavedVariant {
            id: variant.0,
            name: self.name.clone(),
            parent: self.parent.0,
            made_by: self.made_by.as_ref().map(|own| own.as_str().to_owned()),
            base: self.base.document().clone(),
            document,
        }
    }

    /// Есть ли в ветке то, чего нет в файле. Той, которой в файле ещё нет, нет там и целиком. `None` — это ещё сверяют.
    pub fn is_unsaved(&self) -> Option<bool> {
        let editor = &self.branch.editor;
        if editor.document_in_file().is_none() {
            return Some(true);
        }
        editor.has_unsaved()
    }
}

impl Inside {
    /// Сохранность всего проекта: файл у веток один.
    pub fn save_state(&self) -> SaveState {
        let main = self.branches.main().editor.save_state();
        if !matches!(main, SaveState::Saved | SaveState::NeverSaved)
            || !self.branches.is_ahead_of_file()
        {
            return main;
        }
        if self.branches.has_failed {
            SaveState::SaveFailed
        } else {
            SaveState::Dirty
        }
    }

    /// Весь проект, каков он сейчас.
    fn whole(&self) -> Whole {
        Whole {
            document: self.branches.main().editor.confirmed_document().clone(),
            variants: self.branches.saved(),
        }
    }

    /// Ставит на запись и остальные ветки, когда главную уже поставили.
    fn begin_writing(&mut self, begin: SaveBegin, cause: Cause) -> ProjectSave {
        let variants = self.branches.saved();
        let grown = self.branches.each_grown_mut().filter_map(|(variant, own)| {
            let version = own.branch.current();
            // Своей записи у ветки идти не может: начинают и кончают её вместе с главной.
            let begin = own.branch.editor.begin_save(SaveTarget::OwnFile)?;
            Some((variant, begin.ticket, version))
        });
        let writing = Writing {
            cause,
            grown: grown.collect(),
            main: self.branches.main().current(),
            changes: self.branches.changes(),
        };
        self.branches.has_failed = false;
        self.writing.insert(begin.ticket, writing);
        ProjectSave {
            ticket: begin.ticket,
            snapshot: begin.snapshot,
            variants,
            at: self.branches.moment(),
            identity: begin.identity,
        }
    }

    fn begin_autosave(&mut self, scope: AutosaveScope) -> Option<AutosaveStart> {
        let main = &mut self.branches.main_mut().editor;
        let is_free = !main.save_in_progress();
        if is_free && scope == AutosaveScope::Everything && self.branches.is_ahead_of_file() {
            // Главная могла и не меняться, но файл один, и пишут его целиком.
            let main = &mut self.branches.main_mut().editor;
            let begin = main.begin_save(SaveTarget::OwnFile)?;
            return Some(AutosaveStart::Project(
                self.begin_writing(begin, Cause::kernel()),
            ));
        }
        let main = &mut self.branches.main_mut().editor;
        Some(match main.begin_autosave(scope)? {
            AutosaveBegin::Project(begin) => {
                AutosaveStart::Project(self.begin_writing(begin, Cause::kernel()))
            }
            AutosaveBegin::Counter(begin) => AutosaveStart::Counter(begin),
        })
    }

    fn end_writing(&mut self, ticket: SaveTicket, written_at: SystemTime, now: Now) -> bool {
        let main = &mut self.branches.main_mut().editor;
        let is_own = main.accept_save(ticket, written_at);
        let identity = main.identity();
        // Счёт номеров дописывают молча: человек сохранял раньше.
        let Some(written) = self.writing.remove(&ticket).filter(|_| is_own) else {
            return is_own;
        };
        let Writing {
            cause,
            grown,
            main,
            changes,
        } = written;
        if let Some(Ok(project)) = identity.map(name_of)
            && project != self.world.project
        {
            let former = std::mem::replace(&mut self.world.project, project.clone());
            self.hub.rename_project(former, project, cause.clone(), now);
        }
        record::saved(main.revision, &cause);
        self.branches.changes_in_file = changes;
        self.tell_saved(VariantId::MAIN, main, cause.clone(), now);
        for (variant, ticket, version) in grown {
            // Ветку могли убрать, пока файл писали: в файле она ещё есть, а рассказывать о ней некому.
            let Some(branch) = self.branches.get_mut(variant) else {
                continue;
            };
            branch.editor.accept_save(ticket, written_at);
            self.tell_saved(variant, version, cause.clone(), now);
        }
        is_own
    }

    fn refuse_writing(&mut self, ticket: SaveTicket) -> bool {
        let is_own = self.branches.main_mut().editor.refuse_save(ticket);
        let Some(refused) = self.writing.remove(&ticket) else {
            return is_own;
        };
        self.branches.has_failed = is_own;
        for (variant, ticket, _) in refused.grown {
            if let Some(branch) = self.branches.get_mut(variant) {
                branch.editor.refuse_save(ticket);
            }
        }
        is_own
    }

    /// Рассказывает, какие ветки разошлись с файлом или снова с ним совпали.
    pub fn tell_about_the_file(&mut self, now: Now) {
        let news: Vec<_> = {
            let branches = self.branches.each();
            let changed = branches.filter_map(|(variant, branch)| {
                let is_unsaved = match self.branches.grown(variant) {
                    Some(grown) => grown.is_unsaved(),
                    None => branch.editor.has_unsaved(),
                }?;
                let is_told = branch.told_unsaved.unwrap_or_default() == is_unsaved;
                (!is_told).then_some((variant, is_unsaved))
            });
            changed.collect()
        };
        for (variant, is_unsaved) in news {
            let Some(branch) = self.branches.get_mut(variant) else {
                continue;
            };
            branch.told_unsaved = Some(is_unsaved);
            let version = branch.current();
            if is_unsaved {
                let body = EventBody::Unsaved {
                    variant,
                    revision: version.revision,
                };
                self.hub.publish(News::new(Cause::kernel(), body), now);
            } else if branch.editor.document_in_file().is_some() {
                self.tell_saved(variant, version, Cause::kernel(), now);
            }
        }
    }

    /// Эта версия лежит в файле. Всё, что новее, ещё предстоит сверить.
    fn tell_saved(&mut self, variant: VariantId, version: Released, cause: Cause, now: Now) {
        if let Some(branch) = self.branches.get_mut(variant) {
            branch.in_file = Some(version);
            branch.told_unsaved = Some(false);
        }
        let body = EventBody::Saved {
            variant,
            revision: version.revision,
            project: self.world.project.clone(),
        };
        self.hub.publish(News::new(cause, body), now);
    }
}

impl Host {
    /// Весь проект вместе с ветками и миг, в который его взяли. Записи этим не начинают: так берут копию на крайний
    /// случай. Одной главной отдельно не отдают: положи её кто-нибудь в файл, и непринятая работа веток пропала бы молча.
    pub fn work(&self) -> (Whole, Moment) {
        self.inside(|inside| (inside.whole(), inside.branches.moment()))
    }

    /// Всё, к чему ещё можно вернуться отменой или повтором: документы до и после каждой правки, которую помнят, во всех ветках. Отдают одни указатели, но правок бывают сотни, поэтому спрашивают об этом
    /// при уборке, а не в кадре.
    pub fn undoable_work(&self) -> Vec<PastWork> {
        self.inside(|inside| {
            let grown = inside.branches.each_grown().map(|(_, grown)| &grown.branch);
            let all = std::iter::once(inside.branches.main()).chain(grown);
            all.flat_map(|branch| branch.editor.past().map(|edit| edit.work()))
                .collect()
        })
    }

    pub fn work_version(&self) -> WorkVersion {
        self.inside(|inside| inside.branches.work_version())
    }

    /// Начинает запись в файл: пишут подтверждённое, без чьих-либо жестов. `None` — запись уже идёт. `cause` — кто попросил:
    /// его назовут, когда файл запишут.
    pub fn begin_save(&self, target: SaveTarget, cause: Cause) -> Option<ProjectSave> {
        // Личность для копии берут заранее: под замком порт не спрашивают. Не понадобилась — не жалко.
        let copy = self.fresh_identity();
        self.inside(|inside| {
            let main = &mut inside.branches.main_mut().editor;
            let begin = main.begin_save_naming(target, Some(copy))?;
            Some(inside.begin_writing(begin, cause))
        })
    }

    pub fn begin_autosave(&self, scope: AutosaveScope) -> Option<AutosaveStart> {
        self.inside(|inside| inside.begin_autosave(scope))
    }

    /// Файл записан. `false` — запись была не о том: проект уже другой или её успели отменить.
    pub fn complete_save(&self, ticket: SaveTicket, written_at: SystemTime) -> bool {
        let session = self.session();
        let is_own = session.within(|inside, now| inside.end_writing(ticket, written_at, now));
        session.tidy();
        is_own
    }

    /// Программа увидела на диске, что в файле проекта его работы больше нет: лежит там чужое или нет самого файла. С этого мига проект не сохранён, и спросят о нём везде, где спросили бы о
    /// несохранённой правке. Ответ — было ли это новостью.
    pub fn work_left_its_file(&self) -> bool {
        self.inside(|inside| inside.branches.main_mut().editor.work_left_its_file())
    }

    /// Чужую запись отменили: в файле снова лежит то, что проект в нём оставил.
    pub fn work_is_back_in_its_file(&self) {
        self.inside(|inside| inside.branches.main_mut().editor.work_is_back_in_its_file());
        self.session().tidy();
    }

    pub fn fail_save(&self, ticket: SaveTicket) -> bool {
        let is_own = self.inside(|inside| inside.refuse_writing(ticket));
        self.session().tidy();
        is_own
    }
}
