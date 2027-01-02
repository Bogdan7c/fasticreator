//! Тот, кто сидит за окном: что он видит и о чём его можно спросить.
use super::super::{ChosenFile, Destination, NextSave, NotBegun, Saving, Where};
use crate::editor::{AutosaveScope, SaveState};
use kernel::{Parting, View};
use std::path::{Path, PathBuf};

/// Глаза и руки человека. Решает за него стол, а окно показывает, спрашивает и передаёт ответ.
pub trait Person {
    /// Смотрит на проект заново: чужая правка могла выйти после прошлого взгляда.
    fn look(&mut self);

    /// Что он видел в последний раз.
    fn view(&self) -> &View;

    /// Сохранность, какой он её видит: недотянутое рукой в файл не попадёт, и она это учитывает.
    fn save_state(&self) -> SaveState;

    /// Начинает запись от его имени и с его взглядом.
    fn begin_save(&mut self, to: Destination) -> Result<Saving, NotBegun>;

    /// То же, а начнётся она, когда кончится нынешняя.
    fn save_next(&mut self, to: Where) -> NextSave;

    /// То же без его просьбы.
    fn begin_autosave(&mut self, scope: AutosaveScope) -> Option<Saving>;

    /// Спрашивает, куда записать проект. `near` — где он живёт или жил.
    fn ask_where_to_save(&mut self, near: Option<&Path>);

    /// Спрашивает, какой проект открыть.
    fn ask_what_to_open(&mut self);

    /// Что он выбрал. `None` — ещё не ответил или спрашивали не о проекте.
    fn take_choice(&mut self) -> Option<Choice>;

    /// Открыт ли сейчас выбор файла, хоть бы и не для проекта: второй поверх него не показать.
    fn is_choosing(&self) -> bool;

    /// До какого места дошла работа во всех ветках, каким он его видел. Чужая программа могла тем временем уйти дальше.
    fn known_work(&self) -> Parting {
        let view = self.view();
        Parting::losing(view.project, view.work)
    }
}

/// Ответ на вопрос о файле.
#[derive(Debug)]
pub enum Choice {
    /// Записать сюда.
    Place(ChosenFile),
    /// Места он не выбрал.
    NoPlace,
    /// Открыть этот.
    Project(PathBuf),
    /// Открывать передумал.
    NoProject,
}
