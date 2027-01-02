//! От какой работы пошла нынешняя. По этим отметкам решают всё: которая копия новее, есть ли её работа в файле и к чему относится ответ человека.
//! Ни содержимое, ни часы тут не решают ничего: прежнюю работу человек мог вернуть и сам, а часы переводят.
use crate::{
    identity::SystemIdentities,
    model::{identity::IdentitySource as _, project::Project},
    project_file::{Opening, Variants, WorkMark, WorkMarks},
};
use kernel::{Moment, Whole, WorkVersion};

/// Чья это работа: чем её отмечают в файлах и копиях.
#[derive(Debug)]
pub(super) struct Lineage {
    /// Это открытие проекта.
    opening: Opening,
    /// Что уже лежало в файле или в копии, с которых его открыли.
    former: WorkMarks,
    untouched: Untouched,
}

/// До какого места в проекте всё ещё так, как было при открытии.
#[derive(Debug)]
enum Untouched {
    /// Проект открыли таким, и об этом ещё не спрашивали.
    Unknown {
        opened: Box<Whole>,
        /// На каком месте сессия с него начала. `None` — самой сессии ещё нет.
        at: Option<Moment>,
    },
    Until(Moment),
    /// Его уже поменяли, и новое место у работы своё, даже если всё вернули как было.
    No,
}

impl Default for Lineage {
    fn default() -> Self {
        Self::after(WorkMarks::none(), None)
    }
}

impl Lineage {
    /// Каждое открытие — новое, даже если открыли тот же файл: от прежнего места работа могла пойти в две стороны. `opened` — каким его открыли.
    pub fn after(former: WorkMarks, opened: Option<Whole>) -> Self {
        Self {
            opening: Opening::new(SystemIdentities.fresh()),
            former,
            untouched: opened.map_or(Untouched::No, |opened| Untouched::Unknown {
                opened: Box::new(opened),
                at: None,
            }),
        }
    }

    /// Сессия открыла этот проект, и счёт работы в ней сейчас стоит здесь.
    pub fn begins(&mut self, now: WorkVersion) {
        if let Untouched::Unknown { at, .. } = &mut self.untouched {
            *at = Some(Moment {
                work: now,
                // С этого счёт выбора веток начинает каждый открытый проект.
                choices: 0,
            });
        }
    }

    /// Отметки записи, в которую вошло всё до этого мига.
    pub fn up_to(&self, at: Moment) -> WorkMarks {
        self.former.continued(WorkMark {
            opening: self.opening,
            work: at.work.0,
            choices: at.choices,
        })
    }

    /// Вся работа этого открытия, включая ту, что ещё выйдет.
    pub fn whole(&self) -> WorkMarks {
        self.former.continued(WorkMark::whole(self.opening))
    }

    /// То, что лежало в файле или копии, с которых проект открыли.
    pub const fn former(&self) -> &WorkMarks {
        &self.former
    }

    /// Ничего ли не поменяли с тех пор, как проект открыли. Поменяли и вернули как было — это уже новая работа, и место говорит об этом само. А содержимое сверяют один раз, в
    /// первый вопрос: чужая правка могла успеть между открытием и взглядом на счёт.
    pub fn is_untouched(
        &mut self,
        at: Moment,
        (document, variants): (&Project, &Variants),
    ) -> bool {
        if let Untouched::Unknown { opened, at: began } = &self.untouched {
            let is_there = began.is_none_or(|began| began == at);
            let is_same = is_there && opened.document == *document && opened.variants == *variants;
            self.untouched = match is_same {
                true => Untouched::Until(at),
                false => Untouched::No,
            };
        }
        matches!(self.untouched, Untouched::Until(until) if until == at)
    }

    /// Отметки для его же файла. Не поменяли ничего — они прежние, и файл остаётся байт в байт таким же.
    pub fn in_own_file(&mut self, at: Moment, now: (&Project, &Variants)) -> WorkMarks {
        match self.is_untouched(at, now) {
            true => self.former.clone(),
            false => self.up_to(at),
        }
    }

    /// Проект живёт теперь в другом файле, и отметки там уже новые.
    pub fn has_moved(&mut self) {
        self.untouched = Untouched::No;
    }
}
