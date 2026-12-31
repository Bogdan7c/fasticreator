//! Ветки открытого проекта: чей каждая документ, от чего выросла и что о ней уже рассказали.
//!
//! У каждой ветки свой владелец документа: своя история, версии, жесты и сохранность. Общее у них — счёт номеров объектов и
//! версий, ответы служб и неизменённые части самого документа, поэтому ветка стоит столько, сколько в ней сделали.
//!
//! Главная ветка есть всегда и потому лежит отдельно: искать её и не найти нельзя.
use super::{
    bases::Base,
    past::{FormerBranches, GoneBranch, Recent},
    saving::{Moment, WorkVersion},
    state::{Released, named, told},
};
use crate::reasons;
use document::{
    editor::{DocumentOrigin, EditorController, HistoryLimits},
    project_file::{LAST_VARIANT, Variants},
};
use protocol::{ConnectorId, EventNumber, Refusal, RefusalCode, Revision, VariantId};
use std::{collections::BTreeMap, time::Duration};

/// Документ одной ветки и всё, что о нём рассказывают.
pub(super) struct Branch {
    pub editor: EditorController,
    /// Первая его версия: раньшей в этой ветке не было ни у кого.
    pub first: Released,
    /// Какая версия лежит в файле.
    pub in_file: Option<Released>,
    /// После какого события появилась каждая из версий, которые ещё помнят.
    released: BTreeMap<Revision, EventNumber>,
    /// Из каких веток пришла принятая работа — по версии, которой она вышла в последний раз.
    accepted: BTreeMap<Revision, VariantId>,
    /// Что клиентам сказано о файле. `None` — ещё ничего.
    pub told_unsaved: Option<bool>,
    /// Документы последних секунд.
    pub recent: Recent,
}

impl Branch {
    pub fn new(editor: EditorController, event: EventNumber) -> Self {
        let first = Released {
            revision: told(editor.revision()),
            event,
        };
        Self {
            in_file: editor.document_in_file().map(|_| first),
            recent: Recent::new(first.revision, editor.confirmed_document()),
            editor,
            first,
            released: BTreeMap::new(),
            accepted: BTreeMap::new(),
            told_unsaved: None,
        }
    }

    pub fn revision(&self) -> Revision {
        told(self.editor.revision())
    }

    /// Нынешняя версия и событие, которым о ней рассказали.
    pub fn current(&self) -> Released {
        self.released_as(self.revision())
    }

    /// То же о прежней версии. У первой своего события нет: её принесло само появление ветки.
    pub fn released_as(&self, revision: Revision) -> Released {
        let event = self.released.get(&revision).copied();
        Released {
            revision,
            event: event.unwrap_or(self.first.event),
        }
    }

    /// О версии рассказали событием. Забытым версиям память не нужна.
    pub fn note(&mut self, revision: Revision, event: EventNumber) {
        self.released.insert(revision, event);
        let oldest = told(self.editor.oldest_revision());
        while let Some(first) = self.released.first_entry()
            && *first.key() < oldest
        {
            first.remove();
        }
    }

    /// Работа из ветки `from` принята этой версией.
    pub fn note_accepted(&mut self, revision: Revision, from: VariantId) {
        self.accepted.insert(revision, from);
        let past: Vec<_> = self.editor.past().map(|edit| edit.revision).collect();
        self.accepted
            .retain(|revision, _| past.contains(&named(*revision)));
    }

    /// Правку, вышедшую версией `was`, обратили версией `now`: в истории она теперь под новой.
    pub fn renumber(&mut self, was: Revision, now: Revision) {
        if let Some(from) = self.accepted.remove(&was) {
            self.accepted.insert(now, from);
        }
    }

    /// Ветки, работу которых сюда принимали.
    pub fn sources(&self) -> impl Iterator<Item = VariantId> {
        self.accepted.values().copied()
    }

    pub fn accepted_from(&self, revision: Revision) -> Option<VariantId> {
        self.accepted.get(&revision).copied()
    }

    /// Другой документ в той же ветке: так на место прежнего проекта встаёт новый. Прежние документы отдаёт: под замком их не
    /// освобождают.
    #[must_use]
    pub fn starts_again(&mut self, event: EventNumber) -> Recent {
        self.first = Released {
            revision: self.revision(),
            event,
        };
        self.in_file = self.editor.document_in_file().map(|_| self.first);
        self.released.clear();
        self.accepted.clear();
        self.told_unsaved = None;
        let recent = Recent::new(self.first.revision, self.editor.confirmed_document());
        std::mem::replace(&mut self.recent, recent)
    }
}

/// Выросшая ветка: документ и то, откуда он взялся.
pub(super) struct Grown {
    pub branch: Branch,
    pub name: String,
    pub parent: VariantId,
    /// Коннектор, который её завёл. `None` — человек.
    pub made_by: Option<ConnectorId>,
    pub base: Base,
    /// Когда она здесь появилась. Ноль — пришла вместе с проектом.
    pub grown_at: Duration,
}

/// Все ветки проекта.
pub(super) struct Branches {
    main: Branch,
    grown: BTreeMap<VariantId, Grown>,
    /// Номер, который получит следующая. Прежние не возвращаются: по ним помнят ответы, ссылки и права.
    next: u64,
    /// Какую показывает человек.
    shown: VariantId,
    /// Сколько раз он выбирал другую.
    choices: u64,
    /// Сколько раз менялось то, что лежит рядом с документами: список веток, их имена и начала.
    changes: u64,
    /// Самая поздняя версия, какая была у закрытых веток.
    closed_at: Revision,
    /// При каком счёте это лежит в файле.
    pub changes_in_file: u64,
    /// Последняя запись файла не удалась.
    pub has_failed: bool,
    /// Сколько прошлого держать на весь проект.
    past: HistoryLimits,
    /// Каким состав веток был последние секунды.
    former: FormerBranches,
}

pub(super) fn no_such(variant: VariantId) -> Refusal {
    Refusal::new(RefusalCode::NotFound)
        .because(reasons::VARIANT_NOT_FOUND)
        .in_field("variant")
        .with("variant", variant.0)
}

impl Branches {
    pub fn new(main: Branch, past: HistoryLimits) -> Self {
        Self {
            main,
            past,
            grown: BTreeMap::new(),
            next: Variants::default().next,
            shown: VariantId::MAIN,
            choices: 0,
            changes: 0,
            closed_at: Revision(0),
            changes_in_file: 0,
            has_failed: false,
            former: FormerBranches::new(VariantId::MAIN),
        }
    }

    pub const fn former(&self) -> &FormerBranches {
        &self.former
    }

    /// Забывает ветки, убранные давно, и отдаёт их: под замком документы не освобождают.
    #[must_use]
    pub fn forget_gone(&mut self, now: Duration) -> Vec<GoneBranch> {
        self.former.forget_old(now)
    }

    pub const fn main(&self) -> &Branch {
        &self.main
    }

    pub const fn main_mut(&mut self) -> &mut Branch {
        &mut self.main
    }

    pub fn get(&self, variant: VariantId) -> Option<&Branch> {
        if variant == VariantId::MAIN {
            return Some(&self.main);
        }
        Some(&self.grown.get(&variant)?.branch)
    }

    pub fn get_mut(&mut self, variant: VariantId) -> Option<&mut Branch> {
        if variant == VariantId::MAIN {
            return Some(&mut self.main);
        }
        Some(&mut self.grown.get_mut(&variant)?.branch)
    }

    /// Откуда ветка выросла. `None` — это главная, или такой нет.
    pub fn grown(&self, variant: VariantId) -> Option<&Grown> {
        self.grown.get(&variant)
    }

    pub fn grown_mut(&mut self, variant: VariantId) -> Option<&mut Grown> {
        self.grown.get_mut(&variant)
    }

    /// Все ветки, главная первой, дальше по порядку появления.
    pub fn each(&self) -> impl Iterator<Item = (VariantId, &Branch)> {
        let grown = self.grown.iter();
        let grown = grown.map(|(variant, grown)| (*variant, &grown.branch));
        std::iter::once((VariantId::MAIN, &self.main)).chain(grown)
    }

    pub fn each_mut(&mut self) -> impl Iterator<Item = (VariantId, &mut Branch)> {
        let grown = self.grown.iter_mut();
        let grown = grown.map(|(variant, grown)| (*variant, &mut grown.branch));
        std::iter::once((VariantId::MAIN, &mut self.main)).chain(grown)
    }

    pub fn each_grown(&self) -> impl Iterator<Item = (VariantId, &Grown)> {
        let grown = self.grown.iter();
        grown.map(|(variant, grown)| (*variant, grown))
    }

    pub fn each_grown_mut(&mut self) -> impl Iterator<Item = (VariantId, &mut Grown)> {
        let grown = self.grown.iter_mut();
        grown.map(|(variant, grown)| (*variant, grown))
    }

    /// Ставит на место прежних ветки, прочитанные из файла, а прежние отдаёт. Главная к этому мигу уже новая. Ветки спасённой копии
    /// в своём файле ещё не лежат.
    pub fn plant(
        &mut self,
        variants: Variants,
        origin: DocumentOrigin,
        event: EventNumber,
    ) -> (Vec<Grown>, FormerBranches) {
        let former = std::mem::take(&mut self.grown).into_values().collect();
        // Прежние ветки были у прежнего проекта: в прошлом этого их нет.
        let recent = FormerBranches::new(VariantId(variants.shown));
        let recent = std::mem::replace(&mut self.former, recent);
        self.next = variants.next;
        self.shown = VariantId(variants.shown);
        self.choices = 0;
        let is_shared = self.main.editor.is_shared();
        let mut grown_from = Vec::with_capacity(variants.list.len());
        for saved in variants.list {
            let sprout = self.main.editor.sprout_from(saved.document);
            let mut editor = match origin {
                DocumentOrigin::File { written_at, .. } => sprout.grow_from_file(written_at),
                DocumentOrigin::New | DocumentOrigin::Rescued => sprout.grow(),
            };
            if is_shared {
                editor.begin_sharing();
            }
            let branch = Branch::new(editor, event);
            let (variant, parent) = (VariantId(saved.id), VariantId(saved.parent));
            grown_from.push((variant, parent));
            let first = branch.revision();
            let grown = Grown {
                base: Base::new(saved.base, first, first),
                branch,
                name: saved.name,
                parent,
                made_by: saved.made_by.and_then(|name| ConnectorId::new(name).ok()),
                grown_at: Duration::ZERO,
            };
            self.grown.insert(variant, grown);
        }
        // Родитель в файле бывает и позже выросшей из него, поэтому его версию узнают, когда на месте уже все.
        for (variant, parent) in grown_from {
            let parents = self.get(parent).unwrap_or(&self.main).revision();
            if let Some(grown) = self.grown.get_mut(&variant) {
                grown.base.stands_on(parents);
            }
        }
        self.share_the_past();
        self.changes_in_file = self.changes;
        self.has_failed = false;
        (former, recent)
    }

    pub const fn next(&self) -> u64 {
        self.next
    }

    /// Сколько веток, кроме главной.
    pub fn count(&self) -> usize {
        self.grown.len()
    }

    /// Номер, который получит следующая ветка. `None` — номера кончились: столько лежало в файле.
    pub const fn next_variant(&self) -> Option<VariantId> {
        if self.next < LAST_VARIANT {
            Some(VariantId(self.next))
        } else {
            None
        }
    }

    /// Ставит новую ветку под номером, который ей дал [`Self::next_variant`].
    pub fn add(&mut self, variant: VariantId, grown: Grown) {
        self.next = self.next.max(variant.0.saturating_add(1));
        self.grown.insert(variant, grown);
        self.share_the_past();
        self.touch();
    }

    pub fn remove(&mut self, variant: VariantId, at: Duration) -> Option<Grown> {
        let mut gone = self.grown.remove(&variant)?;
        self.closed_at = self.closed_at.max(gone.branch.revision());
        self.former.note_gone(variant, &mut gone, at);
        if self.shown == variant {
            self.show(gone.parent, at);
        }
        self.share_the_past();
        self.touch();
        Some(gone)
    }

    /// Ветки, которые выросли из этой.
    pub fn children_of(&self, parent: VariantId) -> impl Iterator<Item = VariantId> {
        let grown = self.grown.iter();
        let grown = grown.filter(move |(_, grown)| grown.parent == parent);
        grown.map(|(variant, _)| *variant)
    }

    pub const fn shown(&self) -> VariantId {
        self.shown
    }

    pub fn show(&mut self, variant: VariantId, at: Duration) {
        if self.shown != variant {
            self.former.note_shown(variant, at);
            self.shown = variant;
            self.choices += 1;
        }
    }

    /// Список веток, имя или начало стало другим: в файле этого ещё нет.
    pub const fn touch(&mut self) {
        self.changes += 1;
    }

    pub const fn changes(&self) -> u64 {
        self.changes
    }

    /// Самая поздняя версия проекта, в какой бы ветке она ни вышла.
    pub fn latest(&self) -> Revision {
        let all = self.each().map(|(_, branch)| branch.revision());
        all.max().unwrap_or(self.main.revision())
    }

    /// До какого места дошла вся работа. Счёт версий у веток общий, и каждая правка, где бы она ни вышла, новее всех прежних. Версии
    /// закрытых веток помнят, а перемены самих веток считают отдельно: иначе назад пошёл бы и этот счёт.
    pub fn work_version(&self) -> WorkVersion {
        WorkVersion(self.latest().max(self.closed_at).0 + self.changes)
    }

    pub fn moment(&self) -> Moment {
        Moment {
            work: self.work_version(),
            choices: self.choices,
        }
    }

    /// Предел памяти на прошлое — один на проект. Половина его — главной: сколько бы веток рядом ни завели, шаги отмены у
    /// человека не кончаются. Вторую половину остальные делят поровну.
    fn share_the_past(&mut self) {
        let count = self.grown.len();
        let mains = if count == 0 { 1 } else { 2 };
        let share = |parts: usize| HistoryLimits {
            bytes: self.past.bytes / parts,
            ..self.past
        };
        let (mains, others) = (share(mains), share(2 * count.max(1)));
        self.main.editor.set_history_limits(mains);
        for (_, grown) in self.each_grown_mut() {
            grown.branch.editor.set_history_limits(others);
        }
    }
}
