//! Проба незнакомых эффектов: код из чужой папки или чужого проекта сначала рисуется в
//! отдельном процессе на маленькой картинке, и только потом попадает в монтаж.
//!
//! - [`records`] — итоги на диске: проба повторяется только для нового кода, другой видеокарты
//!   или другого драйвера. Там же метка «проба начата»: осталась без итога — эффект сорвал
//!   работу, и сам он больше не запустится;
//! - [`helper`] — сторона помощника: рисует и записывает итог;
//! - [`process`] — сторона редактора: запускает помощника и ждёт его;
//! - [`queue`] — проба в фоне, пока монтаж правят.
mod helper;
mod process;
mod queue;
mod records;

pub(crate) use helper::run as run_helper;
pub(crate) use process::HelperJudge;
pub(crate) use queue::{EffectNews, EffectStanding, EffectTrials};

use crate::{
    engine::effect_permits::{EffectPermits, needs_trial},
    model::{creative::EffectKind, project::Project},
};
use effect_catalog::{Effect, Fingerprint};
use media_engine::effect_cost::EffectCost;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};

/// Ключ запуска программы в роли помощника.
pub(crate) const HELPER_FLAG: &str = "--effect-helper";

/// Чем кончилась проба.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Outcome {
    Passed(EffectCost),
    Refused(Refusal),
}

/// Почему эффект не рисуется.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Refusal {
    /// Код эффекта не годится: `file` — эффект и его файл, `reason` — суть одной строкой.
    Broken {
        file: String,
        line: Option<u32>,
        reason: String,
    },
    /// Проба оборвалась: эффект сорвал работу видеокарты или программа закрылась аварийно.
    Interrupted,
    /// Проба не началась: эффект ни при чём. На диск такой итог не попадает.
    NotStarted(String),
}

/// Тот, кто решает, можно ли рисовать эффект.
pub(crate) trait Judge: Send {
    /// Ждёт конца пробы. Известный итог отдаёт сразу.
    fn judge(&self, effect: &Effect) -> Outcome;
    /// Забывает итог: следующая просьба проведёт пробу заново.
    fn forget(&self, effect: &Effect);
}

/// Эффекты проекта, которым нужна проба, по одному разу.
pub(crate) fn unfamiliar_effects(project: &Project) -> Vec<Arc<Effect>> {
    let clips = project.clips_everywhere();
    let kinds = clips.flat_map(|clip| clip.effects().instances().iter().map(|it| it.kind()));
    let effects = kinds.filter_map(|kind| match kind {
        EffectKind::Catalog(settings) => Some(settings.effect()),
        EffectKind::Lut(_) | EffectKind::Unknown(_) => None,
    });
    let unfamiliar: HashMap<Fingerprint, Arc<Effect>> = effects
        .filter(|effect| needs_trial(effect))
        .map(|effect| (effect.fingerprint(), Arc::clone(effect)))
        .collect();
    unfamiliar.into_values().collect()
}

/// Разрешения для всего проекта сразу: экспорту некуда откладывать пробу.
pub(crate) fn permits_now(judge: &dyn Judge, project: &Project) -> EffectPermits {
    let mut permits = EffectPermits::default();
    for effect in unfamiliar_effects(project) {
        match judge.judge(&effect) {
            Outcome::Passed(cost) => permits.allow(effect.fingerprint(), cost),
            Outcome::Refused(refusal) => {
                eprintln!("effect: {} не рисуется: {refusal:?}", effect.id().as_str());
            }
        }
    }
    permits
}

/// Судья для проверок: итоги задаёт тест, процессов нет.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    #[derive(Default)]
    pub(crate) struct FakeState {
        /// Итог для любого эффекта. `None` — проба пока идёт.
        pub(crate) outcome: Option<Outcome>,
        pub(crate) judged: Vec<String>,
    }

    #[derive(Clone, Default)]
    pub(crate) struct FakeJudge(Arc<Mutex<FakeState>>);

    impl FakeJudge {
        pub(crate) fn state(&self) -> MutexGuard<'_, FakeState> {
            self.0.lock().unwrap()
        }

        pub(crate) fn answering(outcome: Outcome) -> Self {
            let judge = Self::default();
            judge.state().outcome = Some(outcome);
            judge
        }
    }

    impl Judge for FakeJudge {
        fn judge(&self, effect: &Effect) -> Outcome {
            self.state().judged.push(effect.id().as_str().to_owned());
            loop {
                if let Some(outcome) = self.state().outcome.clone() {
                    return outcome;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }

        fn forget(&self, _: &Effect) {}
    }
}
