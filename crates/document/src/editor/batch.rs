//! Пакет: команды идут по одной поверх одного черновика, и следующая видит всё, что сделали прошлые.
//!
//! Итог, номера созданного, отчёт и запись истории у пакета общие. Отказала одна — отказано всему, и сказано, какой
//! по счёту. Одиночная команда — пакет из одной, группа внутри команды идёт теми же шагами, а пробный прогон — это
//! пакет, который никуда не записали: другого пути у правки нет.
//!
//! Середина пакета вправе быть неверной: клипы меняются местами, и на миг два стоят на одном. Судят итог.
use super::{
    Basis, CommandError, EditorCommand,
    applying::apply_here,
    outcome::DocumentChange,
    publish::{Edited, tidy},
};
use crate::model::{
    knowledge::Knowledge,
    labour,
    project::{Place, Project},
};

/// Шаги над документом, который уже стоит на своём месте. Прошедшие копятся здесь, а сам документ до конца прежний.
pub(super) struct Steps {
    start: Project,
    staged: Project,
    only_moves_clips: bool,
    changes: Vec<DocumentChange>,
}

impl Steps {
    pub(super) fn over(document: &Project) -> Self {
        Self {
            start: document.clone(),
            staged: document.clone(),
            only_moves_clips: true,
            changes: Vec::new(),
        }
    }

    /// Делает следующий шаг. Отказ оставляет сделанное прошлыми, но выбросить придётся всё: решает тот, кто ведёт шаги.
    pub(super) fn take(
        &mut self,
        command: EditorCommand,
        knowledge: &Knowledge,
    ) -> Result<(), CommandError> {
        self.only_moves_clips &= command.only_moves_clips();
        let change = apply_here(&mut self.staged, command, knowledge)?;
        self.changes.push(change);
        Ok(())
    }

    /// Документ после всех шагов и одно описание на всех.
    pub(super) fn finish(mut self) -> (Project, DocumentChange) {
        // Пока клипы переезжают по одному, склейки расходятся и переходы пропадают; правке одной геометрии их возвращают.
        if self.only_moves_clips && self.changes.len() > 1 {
            let transitions = self.start.remembered_transitions();
            self.staged.revive_transitions(&transitions);
        }
        (self.staged, DocumentChange::group(self.changes))
    }
}

/// Пакет, который собирают команда за командой: следующую можно составить по тому, что создали прошлые.
pub struct Batch {
    place: Place,
    knowledge: Knowledge,
    /// Хранимый документ до пакета и он же под звуком: место клипа, который движется под звук, команде нужно таким, каким
    /// его видят.
    stored: Project,
    heard: Project,
    steps: Steps,
    /// Посчитано ли заново всё, что выводится из остального: ведомые ручки, семья клипов, то, что графика показывает
    /// снаружи. Одной команде это даёт конец пакета, а между командами — [`Self::settle`].
    is_settled: bool,
    /// Прошедшие команды, если их просили помнить: жесту предстоит их повторять.
    kept: Option<Vec<EditorCommand>>,
    /// Команда, на которой пакет споткнулся, и её отказ. Помнят вместе с прошедшими.
    stumbled: Option<Box<(EditorCommand, CommandError)>>,
}

impl Batch {
    /// Начинает пакет над копией снимка. Все его команды идут в одном месте.
    pub fn over(snapshot: &Project, place: Place, basis: Basis<'_>) -> Result<Self, CommandError> {
        labour::note();
        let knowledge = match basis {
            Basis::AsShown(knowledge) => knowledge.clone(),
            Basis::Final(knowledge) => {
                // Тела считают для показанного монтажа, поэтому и сверяют их с чтением этого же места.
                let seen = snapshot.seen_from(place, knowledge);
                knowledge.for_command(&seen.map_err(CommandError::PlaceGone)?)
            }
        };
        let heard = knowledge.hear(snapshot);
        let mut standing = heard.clone();
        standing.stand_at(place).map_err(CommandError::PlaceGone)?;
        // Отсюда и до конца пакета номера его: чужая правка рядом первого из них уже не сдвинет.
        standing.begin_numbering();
        Ok(Self {
            place,
            knowledge,
            stored: snapshot.clone(),
            heard,
            steps: Steps::over(&standing),
            is_settled: true,
            kept: None,
            stumbled: None,
        })
    }

    /// Дальше пакет помнит свои команды: по ним его подпишут и спросят права. Забыть уже запомненное нельзя: пакет собирает
    /// чужой код, и мимо проверки прав он прошёл бы именно так.
    pub fn keep_commands(&mut self) {
        self.kept.get_or_insert_with(Vec::new);
    }

    /// Прошедшие команды по порядку, с настоящими номерами вместо ссылок на созданное. Пусто, если помнить их не просили.
    pub fn commands(&self) -> &[EditorCommand] {
        self.kept.as_deref().unwrap_or_default()
    }

    /// Команда, на которой пакет споткнулся, и почему. `None` — споткнулась не команда или помнить их не просили.
    pub fn stumbled(&self) -> Option<(&EditorCommand, &CommandError)> {
        let (command, cause) = &**self.stumbled.as_ref()?;
        Some((command, cause))
    }

    pub(super) fn give_commands(&mut self) -> Vec<EditorCommand> {
        self.kept.take().unwrap_or_default()
    }

    /// Весь проект после прошлых команд, поставленный в начало: таким его сравнивают с другими снимками. Порядка здесь ещё
    /// нет, его наводит конец пакета.
    pub fn whole(&self) -> Project {
        let mut whole = self.steps.staged.clone();
        whole.stand_back();
        whole
    }

    /// Выполняет следующую команду и говорит, что она сделала. Отказ называет её номер; после него пакет выбрасывают.
    pub fn run(&mut self, command: EditorCommand) -> Result<&DocumentChange, CommandError> {
        let part = self.steps.changes.len();
        let done = self.take(command);
        done.map_err(|cause| CommandError::in_part(part, cause))?;
        Ok(&self.steps.changes[part])
    }

    /// То же, но отказ говорит о самой команде: её номер знает тот, кто ведёт пакет.
    pub fn take(&mut self, command: EditorCommand) -> Result<&DocumentChange, CommandError> {
        self.settle()?;
        let part = self.steps.changes.len();
        let kept = self.kept.is_some().then(|| command.clone());
        let done = self.steps.take(command, &self.knowledge);
        if let Err(cause) = done {
            // Отказать команда могла как раз потому, что ответа ещё нет: тогда это и есть причина.
            let cause = self.unanswered().unwrap_or(cause);
            self.stumbled = kept.map(|command| Box::new((command, cause.clone())));
            return Err(cause);
        }
        self.stumbled = None;
        if let Some(own) = &mut self.kept {
            own.extend(kept);
        }
        let change = &self.steps.changes[part];
        self.is_settled = change.is_unchanged();
        Ok(change)
    }

    /// Чего не хватило прошедшим командам и той, что отказала.
    pub fn unanswered(&self) -> Option<CommandError> {
        unanswered(&self.knowledge)
    }

    /// Ответы служб, по которым идёт пакет.
    pub const fn knowledge(&self) -> &Knowledge {
        &self.knowledge
    }

    /// Монтаж, который правят, каким его видят после прошлых команд: по нему составляют следующую. Отказ — прошлая убрала
    /// само место: вид графики или её саму.
    pub fn document(&mut self) -> Result<&Project, CommandError> {
        self.settle()?;
        Ok(&self.steps.staged)
    }

    /// Выводит заново то, что держится на сделанном: следующая команда вправе опереться на него так же, как если бы пришла
    /// отдельной правкой.
    fn settle(&mut self) -> Result<(), CommandError> {
        if self.is_settled {
            return Ok(());
        }
        let mut settled = self.whole();
        settled.tie_together(&self.knowledge);
        settled
            .stand_at(self.place)
            .map_err(CommandError::PlaceGone)?;
        self.steps.staged = settled;
        self.is_settled = true;
        Ok(())
    }

    /// Каким документ стал после всех команд. Отказ — ответа, на котором стоит правка, ещё нет или документ стал неверным.
    pub(super) fn finish(self, order: Order) -> Result<Edited, CommandError> {
        let Self {
            place,
            knowledge,
            stored,
            heard,
            steps,
            ..
        } = self;
        let (mut document, change) = steps.finish();
        if !change.is_unchanged() {
            document.stand_back();
            document.drop_links_on_one_track(&heard);
            document.tie_together(&knowledge);
            if order == Order::Tidied {
                tidy(&mut document, place, &heard, &knowledge);
            }
            // Хранимому документу услышанное не остаётся, поэтому одна и та же команда с одними ответами даёт один итог,
            // что бы ни услышали раньше.
            document = knowledge.store(document, (&stored, &heard));
        }
        // Спросить ответ могла и уборка.
        if let Some(cause) = unanswered(&knowledge) {
            return Err(cause);
        }
        if change.is_unchanged() {
            document = stored;
        } else if order == Order::Tidied {
            ensure_sound(&document, &stored)?;
        }
        Ok(Edited { document, change })
    }
}

/// Наводят ли после команд порядок.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Order {
    /// Правка закончена: пустые дорожки ушли, середины графики на местах, правила документа проверены.
    Tidied,
    /// Команда под рукой: порядок наведёт подтверждение жеста, и дорожки не исчезают на ходу.
    LeftForLater,
}

/// Чего правке не хватило. `None` — на все её вопросы есть окончательный ответ.
fn unanswered(knowledge: &Knowledge) -> Option<CommandError> {
    let questions = knowledge.unanswered();
    (!questions.is_empty()).then_some(CommandError::NotReady(questions))
}

/// Документ после правки верен. О том, что было неверно и до неё, правка не отвечает.
pub(super) fn ensure_sound(document: &Project, before: &Project) -> Result<(), CommandError> {
    let mut breaches = document.breaches_since(before).into_iter();
    breaches
        .next()
        .map_or(Ok(()), |breach| Err(CommandError::Broken(breach)))
}
