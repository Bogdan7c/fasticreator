//! Проект, каким он был недавно. Разбирающему беду нужен документ того мига, а не нынешний: пока о ней узнали, его могли
//! поправить.
//!
//! История правок для этого не годится: у окна без гостей прежних версий не помнят вовсе, а у кого помнят — забывают по памяти, а
//! не по времени. Здесь помнят ровно последние секунды.
use super::{branches::Branch, saving::Whole, state::Inside};
use crate::time::Now;
use document::model::project::Project;
use protocol::{ProjectId, Revision};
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

    /// Что стояло в тот миг. `None` — уже забыто.
    fn at(&self, moment: Duration) -> Option<&Stood> {
        let own = self.stood.iter().rev().find(|stood| stood.at <= moment);
        own.or_else(|| self.stood.front().filter(|_| self.has_first))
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
    /// Каким проект был `ago` назад.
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
        let variants = self.branches.saved_as(then);
        Past {
            whole: Whole { document, variants },
            project: self.world.project.clone(),
            revision,
            is_exact,
        }
    }
}
