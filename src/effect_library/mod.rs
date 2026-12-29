//! Библиотека эффектов: встроенные и те, что лежат папками у пользователя, вместе с его таблицами
//! цвета.
//!
//! Папку читает [`EffectFolder`], а смотрит за ней хозяин полок. Прочитанный эффект сначала кандидат: в
//! библиотеку он попадает, когда пройдёт пробу. Поэтому неудачная правка файла не отнимает
//! прежнюю рабочую версию, а только показывает рядом, что с новой не так.
mod folder;
mod luts;
mod offers;
mod reading;
mod writing;

pub(crate) use folder::{EffectFolder, Found, Snapshot};
pub(crate) use luts::is_table;
pub use luts::{LutKey, MAX_LUTS, OwnLut, OwnLuts};
pub use offers::EffectAction;
pub(crate) use reading::read_alone;
pub(crate) use writing::{is_id_taken, put_effect_folder};

use crate::model::{creative::EffectKind, sound_nodes::known_effect};
use effect_catalog::{Effect, EffectTarget, Role, built_in};
use property::Id;
use std::{path::PathBuf, sync::Arc};

/// Что не так с эффектом из папки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectProblem {
    pub text: String,
    /// Проба оборвалась не по вине кода, и её можно повторить.
    pub can_check_again: bool,
}

/// Итог пробы глазами библиотеки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Verdict {
    Waiting,
    Works,
    Refused(EffectProblem),
}

/// Одна папка с эффектом.
#[derive(Debug, Clone)]
pub struct OwnEffect {
    /// Имя папки: им эффект назван, пока описание не прочитано.
    folder: String,
    path: PathBuf,
    /// Последняя рабочая версия.
    working: Option<Arc<Effect>>,
    /// Версия, которая ещё не прошла пробу.
    candidate: Option<Arc<Effect>>,
    problem: Option<EffectProblem>,
}

impl OwnEffect {
    pub fn folder(&self) -> &str {
        &self.folder
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn effect(&self) -> Option<&Arc<Effect>> {
        self.working.as_ref()
    }

    pub fn problem(&self) -> Option<&EffectProblem> {
        self.problem.as_ref()
    }
}

#[derive(Debug, Clone, Default)]
pub struct EffectLibrary {
    own: Vec<OwnEffect>,
    luts: OwnLuts,
    /// Почему не читается сама папка эффектов.
    unreadable: Option<String>,
}

impl EffectLibrary {
    /// Эффект по постоянному имени.
    pub fn effect(&self, id: Id) -> Option<&Arc<Effect>> {
        known_effect(id).or_else(|| self.own_working().find(|effect| effect.id() == id))
    }

    /// Все рабочие переходы: сначала встроенные, затем свои.
    pub fn transitions(&self) -> impl Iterator<Item = &Arc<Effect>> {
        let own = self.own_working();
        let own = own.filter(|effect| effect.role() == Role::Cut);
        built_in::transitions().iter().chain(own)
    }

    /// Папки пользователя по алфавиту, вместе с негодными.
    pub fn own(&self) -> &[OwnEffect] {
        &self.own
    }

    /// Своя папка эффекта. У встроенных её нет.
    pub fn own_effect(&self, id: Id) -> Option<&OwnEffect> {
        let is_it = |own: &&OwnEffect| own.effect().is_some_and(|effect| effect.id() == id);
        self.own.iter().find(is_it)
    }

    /// Другая версия этого же эффекта. `None` — в библиотеке ровно такой или никакого. Эффект,
    /// который стал переходом или перестал им быть, прежний заменить не может.
    pub fn other_version(&self, kind: &EffectKind) -> Option<&Arc<Effect>> {
        let ours = self.effect(kind.catalog_id()?)?;
        let is_same = kind.settings().is_some_and(|it| it.effect() == ours);
        let fits = kind.role().is_none_or(|role| role == ours.role());
        (!is_same && fits).then_some(ours)
    }

    /// Свободное имя для копии эффекта `id`.
    pub fn free_copy_id(&self, id: Id) -> Option<Id> {
        const SUFFIX: &str = "-copy";
        // Место под номер копии: имя целиком не длиннее предела.
        const ROOM: usize = SUFFIX.len() + 4;
        let base = id.as_str().split(SUFFIX).next().unwrap_or_default();
        let base = &base[..base.len().min(Id::MAX_LENGTH - ROOM)];
        (1..1000).find_map(|number| {
            let name = match number {
                1 => format!("{base}{SUFFIX}"),
                number => format!("{base}{SUFFIX}-{number}"),
            };
            let id = Id::new(&name)?;
            let mut known = self
                .own
                .iter()
                .flat_map(|own| [&own.working, &own.candidate]);
            let is_taken = known.any(|it| it.as_ref().is_some_and(|it| it.id() == id));
            (!is_taken && self.effect(id).is_none()).then_some(id)
        })
    }

    /// Таблицы цвета, которые лежат в той же папке.
    pub const fn luts(&self) -> &OwnLuts {
        &self.luts
    }

    pub fn unreadable(&self) -> Option<&str> {
        self.unreadable.as_deref()
    }

    fn own_working(&self) -> impl Iterator<Item = &Arc<Effect>> {
        self.own.iter().filter_map(OwnEffect::effect)
    }

    /// Принимает то, что сейчас лежит в папке. Отдаёт эффекты, которым нужна проба.
    pub(crate) fn take(&mut self, snapshot: Snapshot) -> Vec<Arc<Effect>> {
        self.unreadable = snapshot.unreadable;
        self.luts = snapshot.luts;
        let mut taken: Vec<(Id, String)> = Vec::new();
        let mut before = std::mem::take(&mut self.own);
        for found in snapshot.effects {
            let known = before.iter().position(|own| own.folder == found.folder);
            let working = known.and_then(|index| before.swap_remove(index).working);
            let (candidate, problem) = match admitted(&found, &taken) {
                Ok(effect) => {
                    taken.push((effect.id(), found.folder.clone()));
                    (Some(effect), None)
                }
                Err(text) => (
                    None,
                    Some(EffectProblem {
                        text,
                        can_check_again: false,
                    }),
                ),
            };
            self.own.push(OwnEffect {
                folder: found.folder,
                path: found.path,
                working,
                candidate,
                problem,
            });
        }
        // Имя мог занять другой эффект: прежняя версия под ним стала бы двойником.
        for own in &mut self.own {
            let is_doubled = |effect: &Arc<Effect>| {
                let owner = taken.iter().find(|(id, _)| *id == effect.id());
                owner.is_some_and(|(_, folder)| *folder != own.folder)
            };
            own.working.take_if(|effect| is_doubled(effect));
        }
        let candidates = self.own.iter().filter_map(|own| own.candidate.clone());
        candidates.collect()
    }

    /// Узнаёт итоги проб: годный кандидат становится рабочей версией.
    pub(crate) fn settle(&mut self, verdict: impl Fn(&Effect) -> Verdict) {
        for own in &mut self.own {
            let Some(candidate) = own.candidate.take() else {
                continue;
            };
            own.problem = match verdict(&candidate) {
                Verdict::Works => {
                    own.working = Some(candidate);
                    None
                }
                Verdict::Waiting => {
                    own.candidate = Some(candidate);
                    None
                }
                // Кандидат остаётся: пробу могут повторить.
                Verdict::Refused(problem) => {
                    own.candidate = Some(candidate);
                    Some(problem)
                }
            };
        }
    }

    /// Версия из папки `folder`, которая ещё не в библиотеке.
    pub(crate) fn candidate(&self, folder: &str) -> Option<&Arc<Effect>> {
        let own = self.own.iter().find(|own| own.folder == folder)?;
        own.candidate.as_ref()
    }
}

/// Пускает в библиотеку, если имя свободно, а сам эффект программа умеет выполнять.
fn admitted(found: &Found, taken: &[(Id, String)]) -> Result<Arc<Effect>, String> {
    let effect = found.effect.as_ref().map_err(Clone::clone)?;
    let id = effect.id();
    if built_in::effect(id).is_some() || id == built_in::lut().id() {
        return Err(format!(
            "effect.toml, `id`: `{}` belongs to a built-in effect. Choose another id.",
            id.as_str()
        ));
    }
    if let Some((_, folder)) = taken.iter().find(|(known, _)| *known == id) {
        return Err(format!(
            "effect.toml, `id`: `{}` is already used by the folder “{folder}”.",
            id.as_str()
        ));
    }
    if effect.target() == EffectTarget::Sound {
        return Err("Sound effects cannot be added from files yet.".to_owned());
    }
    Ok(Arc::clone(effect))
}

#[cfg(test)]
mod tests;
