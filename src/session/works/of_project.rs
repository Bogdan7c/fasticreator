//! О каком проекте помнит память служб.
//!
//! О проекте узнают в разное время: поток служб — из снимка, взятого в начале круга, чтение и работа — из своей просьбы. Опоздавший со своим прежним проектом не должен
//! возвращать память назад: он стёр бы то, что о новом уже узнали, и тот же расчёт пошёл бы заново. Правило это одно на все памяти и живёт здесь: который проект
//! открыт позже, решил хозяин, когда его открывал, и счёт идёт только вперёд.
use kernel::ProjectTurn;

/// Который проект помнят. `None` — ни о каком ещё не слышали.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::session) struct OfProject(Option<ProjectTurn>);

/// Что стало с памятью, когда ей назвали проект.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "опоздавшему память менять нельзя"]
pub(in crate::session) enum Turned {
    /// Ничего ещё не помнили: забывать нечего.
    First,
    /// О нём и помнят.
    Same,
    /// Открыт новый: запомненное о прежнем забывают.
    Newer,
    /// Спрашивающий опоздал: память уже о более новом. Ничего не меняют.
    Late,
}

impl OfProject {
    /// Переходит на `project`, если он не старше того, о котором помнят.
    pub fn turn_to(&mut self, project: ProjectTurn) -> Turned {
        let turned = match self.0 {
            None => Turned::First,
            Some(known) if known == project => Turned::Same,
            Some(known) if known < project => Turned::Newer,
            Some(_) => Turned::Late,
        };
        if turned != Turned::Late {
            self.0 = Some(project);
        }
        turned
    }

    /// О нём ли помнят.
    pub fn is(self, project: ProjectTurn) -> bool {
        self.0 == Some(project)
    }

    /// Прежний ли это проект: память уже о более новом. То, что ни к какому проекту не относится, прежним не бывает.
    pub fn is_former(self, project: Option<ProjectTurn>) -> bool {
        self.0.zip(project).is_some_and(|(known, own)| own < known)
    }

    /// Который помнят.
    pub const fn get(self) -> Option<ProjectTurn> {
        self.0
    }
}

/// Два проекта одной сессии: прежний и открытый после него.
#[cfg(test)]
pub(in crate::session) fn two_turns() -> (ProjectTurn, ProjectTurn) {
    let film = crate::model::project::Project::new(Default::default());
    let settings = crate::session::ClientSettings::default();
    let host = crate::session::open(film.clone(), &settings, Default::default()).unwrap();
    let former = host.project_turn();
    host.open(kernel::Opened::new(film)).unwrap();
    (former, host.project_turn())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_count_goes_only_forward() {
        let (former, newer) = two_turns();
        let mut known = OfProject::default();
        assert!(!known.is_former(Some(former)));
        assert_eq!(known.turn_to(former), Turned::First);
        assert_eq!(known.turn_to(former), Turned::Same);
        assert_eq!(known.turn_to(newer), Turned::Newer);
        assert_eq!(known.turn_to(former), Turned::Late);
        assert_eq!(known.get(), Some(newer), "опоздавший ничего не меняет");
        assert!(known.is(newer) && !known.is(former));
        assert!(known.is_former(Some(former)));
        assert!(!known.is_former(Some(newer)) && !known.is_former(None));
    }
}
