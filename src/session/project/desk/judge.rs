//! Что делать с работой, которой нет в файле, когда с проектом расстаются. Судья один и для человека, и для чужой программы: разойдись они —
//! одна дорога теряла бы то, что бережёт другая.
use crate::editor::SaveState;
use kernel::WorkVersion;
use protocol::FileState;

/// Что разрешили сделать с работой, которой нет в файле.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsaved {
    /// Ничего: сперва пусть решит тот, чей это проект.
    Refuse,
    /// Потерять её, если дальше этой версии она не ушла. `None` — версии не назвали, и терять не разрешено ничего.
    Discard(Option<WorkVersion>),
    /// Записать туда, где проект живёт.
    Save,
    /// Отложить копией: своего файла не трогать, но и работы не терять.
    KeepCopy,
}

/// Весь ли проект лежит в файле.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InFile {
    Whole,
    /// Его прямо сейчас пишут.
    BeingWritten,
    NotWhole,
}

impl From<FileState> for InFile {
    fn from(state: FileState) -> Self {
        match state {
            FileState::Saved | FileState::NeverSaved => Self::Whole,
            FileState::Saving => Self::BeingWritten,
            FileState::Unsaved | FileState::Failed => Self::NotWhole,
        }
    }
}

impl From<SaveState> for InFile {
    fn from(state: SaveState) -> Self {
        match state {
            SaveState::Saved | SaveState::NeverSaved => Self::Whole,
            SaveState::Saving => Self::BeingWritten,
            SaveState::Dirty | SaveState::SaveFailed => Self::NotWhole,
        }
    }
}

/// Что из этого следует.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Терять нечего.
    NothingToLose,
    /// Согласились потерять ровно то, что есть.
    Agreed,
    /// Ещё мгновение, и терять будет нечего.
    Wait,
    /// Сперва записать.
    SaveFirst,
    /// Сперва отложить копией.
    SetAside,
    /// Без ответа нельзя.
    Ask,
}

/// `now` — версия всей работы в этот миг. Последнее слово всё равно за самой заменой: до неё могла выйти ещё одна правка.
pub fn judge(in_file: InFile, now: WorkVersion, unsaved: Unsaved) -> Verdict {
    match (in_file, unsaved) {
        (_, Unsaved::Discard(Some(seen))) if seen == now => Verdict::Agreed,
        (InFile::Whole, _) => Verdict::NothingToLose,
        (InFile::BeingWritten, _) => Verdict::Wait,
        (InFile::NotWhole, Unsaved::Save) => Verdict::SaveFirst,
        (InFile::NotWhole, Unsaved::KeepCopy) => Verdict::SetAside,
        (InFile::NotWhole, Unsaved::Refuse | Unsaved::Discard(_)) => Verdict::Ask,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Согласие касается одной версии, и ни одно состояние файла не превращает «не спросили» в «можно терять».
    #[test]
    fn work_is_lost_only_by_the_consent_to_lose_this_very_work() {
        let [seen, later] = [WorkVersion(7), WorkVersion(8)];
        let ways = [
            Unsaved::Refuse,
            Unsaved::Discard(None),
            Unsaved::Discard(Some(later)),
            Unsaved::Discard(Some(seen)),
            Unsaved::Save,
            Unsaved::KeepCopy,
        ];
        let told = |in_file| ways.map(|unsaved| judge(in_file, seen, unsaved));
        use Verdict::{Agreed, Ask, NothingToLose, SaveFirst, SetAside, Wait};
        assert_eq!(
            told(InFile::NotWhole),
            [Ask, Ask, Ask, Agreed, SaveFirst, SetAside]
        );
        assert_eq!(
            told(InFile::BeingWritten),
            [Wait, Wait, Wait, Agreed, Wait, Wait]
        );
        let mut whole = told(InFile::Whole).into_iter();
        assert!(whole.all(|verdict| matches!(verdict, NothingToLose | Agreed)));
    }
}
