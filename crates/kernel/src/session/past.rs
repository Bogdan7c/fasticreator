//! Проект, каким он был недавно. Разбирающему беду нужен документ того мига, а не нынешний: пока о ней узнали, его могли
//! поправить.
//!
//! История правок для этого не годится: у окна без гостей прежних версий не помнят вовсе, а у кого помнят — забывают по памяти, а
//! не по времени. Здесь помнят ровно последние секунды.
use super::{
    branches::{Branch, Grown},
    saving::Whole,
    state::Inside,
};
use crate::time::Now;
use document::{
    model::project::Project,
    project_file::{SavedVariant, Variants},
};
use protocol::{ProjectId, Revision, VariantId};
use std::{collections::VecDeque, time::Duration};

/// Сколько прошлого помнят. Не настройка: о беде рассказывают через доли секунды, и дольше документ держать не для кого.
const RECENT: Duration = Duration::from_secs(10);
/// Правки программы бывают чаще кадров, а помнить каждую незачем.
const MOST: usize = 256;

/// Документ, который встал в ветке в этот миг.
struct Stood {
    revision: Revision,
    at: Duration,
    document: Project,
}

/// Документы ветки за последние секунды. С нынешним у них общее всё, чего правки не касались.
pub(super) struct Recent {
    stood: VecDeque<Stood>,
    /// Самый ранний из них стоит здесь с начала ветки.
    has_first: bool,
}

impl Recent {
    pub fn new(revision: Revision, document: &Project) -> Self {
        let first = Stood {
            revision,
            at: Duration::ZERO,
            document: document.clone(),
        };
        Self {
            stood: VecDeque::from([first]),
            has_first: true,
        }
    }

    /// Вышла новая версия. Отдаёт документы, которые помнить больше незачем: под замком их не освобождают.
    pub fn note(&mut self, revision: Revision, document: &Project, at: Duration) -> Vec<Project> {
        self.stood.push_back(Stood {
            revision,
            at,
            document: document.clone(),
        });
        let oldest = at.saturating_sub(RECENT);
        let mut former = Vec::new();
        // Последний из вставших до этого срока ещё стоял в его начале.
        while self.stood.len() > MOST || self.stood.get(1).is_some_and(|next| next.at <= oldest) {
            former.extend(self.stood.pop_front().map(|stood| stood.document));
            self.has_first = false;
        }
        former
    }

    /// Забирает документы ветки, которой больше нет: сама она уходит без них.
    fn taken(&mut self) -> Self {
        Self {
            stood: std::mem::take(&mut self.stood),
            has_first: self.has_first,
        }
    }

    /// Что стояло в тот миг. `None` — уже забыто.
    fn at(&self, moment: Duration) -> Option<&Stood> {
        let own = self.stood.iter().rev().find(|stood| stood.at <= moment);
        own.or_else(|| self.stood.front().filter(|_| self.has_first))
    }
}

/// Ветка, которую убрали за последние секунды.
pub(super) struct GoneBranch {
    /// Какой она легла бы в файл. Документ здесь последний, а прежние — рядом.
    saved: SavedVariant,
    recent: Recent,
    grown_at: Duration,
    gone_at: Duration,
}

impl GoneBranch {
    /// Какой она легла бы в файл с документом того мига. Лишней копии документа здесь не бывает: освобождать её под замком нельзя.
    fn stood_as(&self, stood: Option<&Stood>) -> SavedVariant {
        let SavedVariant {
            id,
            name,
            parent,
            made_by,
            base,
            document: last,
        } = &self.saved;
        SavedVariant {
            id: *id,
            name: name.clone(),
            parent: *parent,
            made_by: made_by.clone(),
            base: base.clone(),
            document: stood.map_or(last, |stood| &stood.document).clone(),
        }
    }
}

/// Какие ветки были в проекте за последние секунды и какую показывали. Нынешний состав беды не объясняет: ветку могли завести уже после
/// неё или успеть убрать.
pub(super) struct FormerBranches {
    gone: VecDeque<GoneBranch>,
    /// До какого мига убранных уже не помнят.
    forgotten_until: Duration,
    /// Какую ветку показывали и с какого мига.
    shown: VecDeque<(Duration, VariantId)>,
}

impl FormerBranches {
    pub fn new(shown: VariantId) -> Self {
        Self {
            gone: VecDeque::new(),
            forgotten_until: Duration::ZERO,
            shown: VecDeque::from([(Duration::ZERO, shown)]),
        }
    }

    pub fn note_shown(&mut self, variant: VariantId, at: Duration) {
        self.shown.push_back((at, variant));
        let oldest = at.saturating_sub(RECENT);
        while self.shown.len() > MOST || self.shown.get(1).is_some_and(|next| next.0 <= oldest) {
            self.shown.pop_front();
        }
    }

    /// Ветку `variant` убирают. Её последние секунды остаются здесь.
    pub fn note_gone(&mut self, variant: VariantId, grown: &mut Grown, at: Duration) {
        self.gone.push_back(GoneBranch {
            saved: grown.saved(variant, grown.branch.editor.confirmed_document().clone()),
            recent: grown.branch.recent.taken(),
            grown_at: grown.grown_at,
            gone_at: at,
        });
    }

    /// Отдаёт ветки, о которых помнить уже незачем: под замком их не освобождают.
    pub fn forget_old(&mut self, now: Duration) -> Vec<GoneBranch> {
        let oldest = now.saturating_sub(RECENT);
        let mut former = Vec::new();
        while self.gone.len() > MOST || self.gone.front().is_some_and(|own| own.gone_at < oldest) {
            let Some(gone) = self.gone.pop_front() else {
                break;
            };
            self.forgotten_until = gone.gone_at;
            former.push(gone);
        }
        former
    }

    fn shown_at(&self, moment: Duration) -> Option<VariantId> {
        let own = self.shown.iter().rev().find(|(since, _)| *since <= moment);
        own.or_else(|| self.shown.front()).map(|(_, own)| *own)
    }
}

/// Весь проект на один прошедший миг.
#[derive(Clone, Debug)]
pub struct Past {
    pub whole: Whole,
    pub project: ProjectId,
    /// Самая поздняя версия среди веток: счёт версий у них общий.
    pub revision: Revision,
    /// Тот ли это миг. `false` — его документ забыт или открывали тогда другой проект, а здесь нынешний.
    pub is_exact: bool,
}

impl Inside {
    /// Каким проект был `ago` назад: и документы, и сам состав веток. Имена веток здесь нынешние.
    pub fn whole_ago(&self, ago: Duration, now: Now) -> Past {
        let moment = now.running.saturating_sub(ago);
        let mut revision = Revision(0);
        let mut is_exact = moment >= self.world.opened_at;
        let mut then = |branch: &Branch| {
            let stood = branch.recent.at(moment);
            is_exact &= stood.is_some();
            revision = revision.max(stood.map_or(branch.revision(), |stood| stood.revision));
            let document = stood.map(|stood| &stood.document);
            document
                .unwrap_or_else(|| branch.editor.confirmed_document())
                .clone()
        };
        let document = then(self.branches.main());
        let grown = self.branches.each_grown();
        let grown = grown.filter(|(_, grown)| grown.grown_at <= moment);
        let mut list: Vec<SavedVariant> = grown
            .map(|(variant, grown)| grown.saved(variant, then(&grown.branch)))
            .collect();
        let former = self.branches.former();
        is_exact &= moment >= former.forgotten_until;
        for gone in &former.gone {
            if gone.grown_at <= moment && moment < gone.gone_at {
                let stood = gone.recent.at(moment);
                is_exact &= stood.is_some();
                revision = revision.max(stood.map_or(Revision(0), |stood| stood.revision));
                list.push(gone.stood_as(stood));
            }
        }
        list.sort_by_key(|saved| saved.id);
        let shown = former.shown_at(moment).map_or(0, |shown| shown.0);
        let is_here = list.iter().any(|saved| saved.id == shown);
        let variants = Variants {
            shown: if is_here { shown } else { VariantId::MAIN.0 },
            next: self.branches.next(),
            list,
        };
        Past {
            whole: Whole { document, variants },
            project: self.world.project.clone(),
            revision,
            is_exact,
        }
    }
}
