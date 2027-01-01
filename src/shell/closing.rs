//! Закрытие окна без его кадров: что делать циклу событий, пока редактор прощается.
//!
//! Закрыть могут и свёрнутое окно — из меню на панели задач, а кадров ему система не даёт. Поэтому просьбу ведёт сам цикл событий, а кадр нужен только для того, чтобы спросить человека.
use crate::app::Closing;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ClosingDeed {
    Nothing,
    /// Показать окно: в нём вопрос.
    CallThePerson,
    Exit,
}

/// Помнит, звали ли человека: второй раз об одном и том же окно вперёд не лезет.
#[derive(Debug, Default)]
pub(super) struct ClosingWatch {
    has_called: bool,
}

impl ClosingWatch {
    /// Закрыть попросили ещё раз: вопроса человек, видимо, так и не увидел.
    pub(super) fn is_asked_again(&mut self) {
        self.has_called = false;
    }

    pub(super) fn follow(&mut self, closing: Closing) -> ClosingDeed {
        let asks = closing == Closing::PersonDecides;
        let has_called = std::mem::replace(&mut self.has_called, asks);
        match closing {
            Closing::Done => ClosingDeed::Exit,
            Closing::PersonDecides if !has_called => ClosingDeed::CallThePerson,
            Closing::NotAsked | Closing::Underway | Closing::PersonDecides => ClosingDeed::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Зовут один раз на вопрос. Ответили «сохранить», а запись не вышла — вопрос уже новый.
    #[test]
    fn the_person_is_called_once_for_a_question() {
        let mut watch = ClosingWatch::default();
        let told = [
            (Closing::NotAsked, ClosingDeed::Nothing),
            (Closing::Underway, ClosingDeed::Nothing),
            (Closing::PersonDecides, ClosingDeed::CallThePerson),
            (Closing::PersonDecides, ClosingDeed::Nothing),
            (Closing::Underway, ClosingDeed::Nothing),
            (Closing::PersonDecides, ClosingDeed::CallThePerson),
            (Closing::NotAsked, ClosingDeed::Nothing),
            (Closing::Done, ClosingDeed::Exit),
        ];
        for (closing, deed) in told {
            assert_eq!(watch.follow(closing), deed, "{closing:?}");
        }
        let asks = Closing::PersonDecides;
        assert_eq!(watch.follow(asks), ClosingDeed::CallThePerson);
        watch.is_asked_again();
        assert_eq!(watch.follow(asks), ClosingDeed::CallThePerson);
    }
}
