//! Проба незнакомых эффектов: код из чужой папки или чужого проекта сначала рисуется в
//! отдельном процессе на маленькой картинке, и только потом попадает в монтаж.
//!
//! - [`records`] — итоги на диске: проба повторяется только для нового кода, другой видеокарты
//!   или другого драйвера. Там же метка «проба начата»: осталась без итога — эффект сорвал
//!   работу, и сам он больше не запустится. Решает об эффекте одно окно на все программы;
//! - [`helper`] — сторона помощника: рисует и записывает итог;
//! - [`process`] — сторона редактора: запускает помощника и ждёт его;
//! - [`known`] — что об эффектах уже известно: память без диска, одна у пробующего и у окна.
//!
//! Своего потока и своей очереди здесь нет: пробует тот, кто зовёт судью.
mod helper;
mod known;
mod process;
mod records;
#[cfg(test)]
mod two_windows_tests;

pub use helper::run as run_helper;
pub use known::{EffectNews, EffectStanding, KnownEffect, KnownEffects, Sought};
pub use process::HelperJudge;

use crate::{
    effect_permits::{EffectPermits, needs_trial},
    helpers::Nurse,
    model::{creative::EffectKind, project::Project},
};
use effect_catalog::Effect;
use media_engine::effect_cost::EffectCost;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::Arc};

/// Ключ запуска программы в роли помощника.
pub const HELPER_FLAG: &str = "--effect-helper";

/// Чем кончилась проба.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Passed(EffectCost),
    Refused(Refusal),
}

/// Почему эффект не рисуется.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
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
    /// Пробу остановили. На диск не попадает и это.
    Stopped,
}

impl Refusal {
    /// Постоянное имя причины: его видят чужие программы.
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Broken { .. } => "broken",
            Self::Interrupted => "interrupted",
            Self::NotStarted(_) => "not_started",
            Self::Stopped => "stopped",
        }
    }

    /// Есть ли смысл пробовать снова. Тот же код на том же драйвере дал бы тот же ответ.
    pub const fn can_change(&self) -> bool {
        !matches!(self, Self::Broken { .. })
    }
}

/// Пробу остановили раньше, чем она кончилась: об эффекте по-прежнему ничего не известно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stopped;

/// Тот, кто решает, можно ли рисовать эффект.
pub trait Judge: Send + Sync {
    /// Ждёт конца пробы. Известный итог отдаёт сразу. Помощника заводит `nurse`, и она же говорит, не пора ли перестать ждать.
    fn judge(&self, effect: &Effect, nurse: &dyn Nurse) -> Result<Outcome, Stopped>;
    /// Забывает итог: следующая просьба проведёт пробу заново.
    fn forget(&self, effect: &Effect);
}

/// Эффекты проекта, которым нужна проба, по одному разу и в том порядке, в каком они в нём встретились.
pub fn unfamiliar_effects(project: &Project) -> Vec<Arc<Effect>> {
    let effects = project
        .effect_kinds_everywhere()
        .filter_map(|kind| match kind {
            EffectKind::Catalog(settings) => Some(settings.effect()),
            EffectKind::Lut(_) | EffectKind::Unknown(_) => None,
        });
    let unfamiliar = effects.filter(|effect| needs_trial(effect));
    once_each(unfamiliar.cloned())
}

/// Каждый эффект по одному разу, в том порядке, в каком он встретился первым.
fn once_each(effects: impl Iterator<Item = Arc<Effect>>) -> Vec<Arc<Effect>> {
    let mut met = HashSet::new();
    let fresh = effects.filter(|effect| met.insert(effect.fingerprint()));
    fresh.collect()
}

/// Разрешения для всего проекта сразу: экспорту некуда откладывать пробу. Велели остановиться — отдаёт то, что успели узнать: картинки уже не ждут.
pub(crate) fn permits_now(
    judge: &dyn Judge,
    project: &Project,
    nurse: &dyn Nurse,
) -> EffectPermits {
    let mut permits = EffectPermits::default();
    for effect in unfamiliar_effects(project) {
        match judge.judge(&effect, nurse) {
            Ok(Outcome::Passed(cost)) => permits.allow(effect.fingerprint(), cost),
            Ok(Outcome::Refused(refusal)) => {
                eprintln!("effect: {} не рисуется: {refusal:?}", effect.id().as_str());
            }
            Err(Stopped) => break,
        }
    }
    permits
}

/// Судья для проверок: итоги задаёт тест, процессов нет.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake {
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    #[derive(Default)]
    pub struct FakeState {
        /// Итог для любого эффекта. `None` — проба пока идёт.
        pub outcome: Option<Outcome>,
        pub judged: Vec<String>,
    }

    #[derive(Clone, Default)]
    pub struct FakeJudge(Arc<Mutex<FakeState>>);

    impl FakeJudge {
        pub fn state(&self) -> MutexGuard<'_, FakeState> {
            self.0.lock().unwrap()
        }

        /// Любой эффект исправен.
        pub fn passing() -> Self {
            Self::answering(Outcome::Passed(EffectCost::BUILT_IN))
        }

        pub fn answering(outcome: Outcome) -> Self {
            let judge = Self::default();
            judge.state().outcome = Some(outcome);
            judge
        }
    }

    impl Judge for FakeJudge {
        fn judge(&self, effect: &Effect, nurse: &dyn Nurse) -> Result<Outcome, Stopped> {
            self.state().judged.push(effect.id().as_str().to_owned());
            while nurse.keeps_waiting() {
                if let Some(outcome) = self.state().outcome.clone() {
                    return Ok(outcome);
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            Err(Stopped)
        }

        fn forget(&self, _: &Effect) {}
    }
}
