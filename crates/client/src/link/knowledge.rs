//! Что программа знает об открытом проекте: какому запуску ядра это принадлежит, до какого события и как проект называется.
//! И основание дела — то из этого знания, с чем дело готовили и с чем оно уходит.
use protocol::{EventNumber, ProjectId, Renaming, SessionId};

/// Знание программы. Все номера здесь — одного запуска ядра: номера разных запусков не сравнивают.
#[derive(Debug, Default)]
pub(super) struct Knowledge {
    /// `None` — ещё не представились.
    kernel: Option<SessionId>,
    /// До какого события программа сама знает, какой проект открыт: по приветствию, по положению дел, по ответу на своё
    /// открытие, по прочитанному разрыву о смене. Рассказанное одной библиотеке сюда не идёт: программа могла этого не читать.
    /// `None` — в этом запуске ядра она ещё не смотрела, а открыт не тот проект, о котором она знала.
    known: Option<EventNumber>,
    /// Рассказано о смене проекта: случилась она не позже этого события. Дошла ли до программы, видно по `known`.
    switched: Option<EventNumber>,
    /// Как называется открытый проект и к какому событию это так. Меняют его и смена проекта, и запись отдельной копией.
    open: Option<(EventNumber, ProjectId)>,
    /// О каком проекте программа знала последним, пока открытый ей неизвестен, и с какого события он так называется. Вести
    /// приходят не по порядку: прочитанная позже может быть старее уже известной.
    former: Option<(EventNumber, ProjectId)>,
}

impl Knowledge {
    pub fn is_of(&self, kernel: &SessionId) -> bool {
        self.kernel.as_ref() == Some(kernel)
    }

    pub fn has_met_a_kernel(&self) -> bool {
        self.kernel.is_some()
    }

    /// Другой запуск ядра. Прежний проект после перезапуска программа знает; другой — пока не посмотрит, нет.
    pub fn meet(&mut self, kernel: SessionId, project: ProjectId, event: EventNumber) {
        let former = self.project_of_the_program().cloned();
        let is_familiar = former.as_ref().is_none_or(|former| *former == project);
        *self = Self {
            kernel: Some(kernel),
            known: is_familiar.then_some(event),
            switched: None,
            open: Some((event, project)),
            // Номера прежнего ядра здесь ничего не значат: любая весть нового новее.
            former: former
                .filter(|_| !is_familiar)
                .map(|former| (EventNumber(0), former)),
        };
    }

    /// Знает ли программа тот проект, что открыт сейчас.
    fn is_current(&self) -> bool {
        self.known.is_some() && self.switched <= self.known
    }

    /// Как называется проект, о котором программа знала последним. Записанный копией открытый проект она знает под новым
    /// именем, даже не слышав о записи.
    fn project_of_the_program(&self) -> Option<&ProjectId> {
        match &self.open {
            Some((_, open)) if self.is_current() => Some(open),
            _ => self.former.as_ref().map(|(_, former)| former),
        }
    }

    /// Что программа видела последним: это называют в действии вне документа. Пока о смене проекта знает только библиотека,
    /// называют то, что программа знала до неё; `told_up_to` — докуда рассказано библиотеке. Ноль — не видела ничего.
    pub fn seen(&self, told_up_to: Option<EventNumber>) -> EventNumber {
        let Some(known) = self.known else {
            return EventNumber(0);
        };
        if self.is_current() {
            told_up_to.map_or(known, |told| told.max(known))
        } else {
            known
        }
    }

    /// Ядро перезапустили с другим проектом, и программа его ещё не видела.
    pub fn is_stranger(&self) -> bool {
        self.kernel.is_some() && self.known.is_none()
    }

    /// Основание дела, которое готовят сейчас.
    pub fn basis(&self, told_up_to: Option<EventNumber>) -> Basis {
        if self.is_stranger() {
            return Basis::Blind;
        }
        Basis::Seen {
            kernel: self.kernel.clone(),
            event: self.seen(told_up_to),
        }
    }

    /// Программа сама увидела, что открыто к этому событию запуска `kernel`. Ответ прежнего запуска ничего не говорит о
    /// нынешнем.
    pub fn program_knows(&mut self, kernel: &SessionId, up_to: EventNumber, project: ProjectId) {
        if self.is_of(kernel) {
            self.program_read(up_to, project);
        }
    }

    /// То же о прочитанном из очереди: недочитанное прежнего запуска из неё убрано, поэтому это запуск нынешний.
    pub fn program_read(&mut self, up_to: EventNumber, project: ProjectId) {
        if Some(up_to) < self.known {
            return;
        }
        self.known = Some(up_to);
        if self.is_current() {
            self.named(up_to, project);
        } else if self.former.as_ref().is_none_or(|(at, _)| up_to >= *at) {
            self.former = Some((up_to, project));
        }
    }

    /// Рассказано о смене проекта: открыт `project`, и стало это не позже события `not_later_than`. `renamings` — как
    /// переименовывали прежние проекты: весть об этом смена выбросила.
    pub fn switched(
        &mut self,
        not_later_than: EventNumber,
        project: ProjectId,
        renamings: &[Renaming],
    ) {
        if self.is_current() {
            self.former.clone_from(&self.open);
        }
        self.follow(renamings);
        self.switched = self.switched.max(Some(not_later_than));
        self.named(not_later_than, project);
    }

    /// Проект, о котором программа знала, могли записать копией уже после того, как она на него смотрела: она знает копию.
    /// Записи продолжают друг друга, поэтому берут только те, что начинаются с известного ей имени.
    fn follow(&mut self, renamings: &[Renaming]) {
        let Some(former) = &mut self.former else {
            return;
        };
        for renaming in renamings {
            if Some(renaming.at) > self.known && renaming.from == former.1 {
                *former = (renaming.at, renaming.to.clone());
            }
        }
    }

    /// Открытый проект к этому событию называется так. Более старое имя новое не заменяет.
    pub fn named(&mut self, as_of: EventNumber, project: ProjectId) {
        if self.open.as_ref().is_none_or(|(known, _)| as_of >= *known) {
            self.open = Some((as_of, project));
        }
    }

    /// То же из ответа на свою запись.
    pub fn named_by_reply(&mut self, kernel: &SessionId, as_of: EventNumber, project: ProjectId) {
        if self.is_of(kernel) {
            self.named(as_of, project);
        }
    }
}

/// С чем готовили дело. Уходит вместе с ним, сколько бы раз его ни посылали: посмотренное программой позже к нему не
/// относится.
#[derive(Clone, Debug)]
pub(crate) enum Basis {
    /// Чтение и прочее, что верно для любого запуска ядра.
    AnyKernel,
    /// Решено по увиденному: все номера в деле — запуска `kernel`, а открытый проект программа видела к событию `event`.
    Seen {
        kernel: Option<SessionId>,
        event: EventNumber,
    },
    /// Готовили, не видев проекта, с которым ядро запустили заново. Такое не годится никуда.
    Blind,
}

impl Basis {
    /// Что назвать в `seen` действия. Ноль — не видела ничего.
    pub fn seen(&self) -> EventNumber {
        match self {
            Self::Seen { event, .. } => *event,
            Self::AnyKernel | Self::Blind => EventNumber(0),
        }
    }

    /// То же основание с увиденным, которое назвала сама программа. Не видевшей проекта нынешнего запуска назвать нечего.
    pub fn naming(self, seen: EventNumber) -> Self {
        match self {
            Self::Seen { kernel, .. } => Self::Seen {
                kernel,
                event: seen,
            },
            unseen @ (Self::AnyKernel | Self::Blind) => unseen,
        }
    }

    /// Можно ли с этим основанием просить ядро запуска `asked`.
    pub fn is_good_for(&self, asked: &SessionId) -> bool {
        match self {
            Self::AnyKernel => true,
            Self::Seen { kernel, .. } => kernel.as_ref() == Some(asked),
            Self::Blind => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kernel(name: &str) -> SessionId {
        SessionId::new(name).unwrap()
    }

    fn project(name: &str) -> ProjectId {
        ProjectId::new(name).unwrap()
    }

    /// Программа, поздоровавшаяся с ядром `first`, где открыт проект `film`.
    fn greeted() -> Knowledge {
        let mut knowledge = Knowledge::default();
        knowledge.meet(kernel("first"), project("film"), EventNumber(1));
        knowledge
    }

    /// Смену проекта, о которой знает только библиотека, увиденной не считают: называют то, что программа знала до неё.
    #[test]
    fn a_switch_the_program_has_not_seen_is_not_counted_as_seen() {
        let mut knowledge = greeted();
        let told = Some(EventNumber(10));
        knowledge.switched(EventNumber(10), project("other"), &[]);
        assert_eq!(knowledge.seen(told), EventNumber(1));
        // Прочитала о смене — знает и всё, что рассказано после.
        knowledge.program_read(EventNumber(10), project("other"));
        assert_eq!(knowledge.seen(Some(EventNumber(12))), EventNumber(12));
    }

    /// Записанный копией проект программа знает под новым именем, а исходный для неё после этого чужой.
    #[test]
    fn after_a_restart_the_program_knows_the_copy_and_not_the_original() {
        let restarted_with = |name: &str| {
            let mut knowledge = greeted();
            knowledge.named(EventNumber(5), project("copy"));
            // Запоздалое старое имя новое не заменяет.
            knowledge.named(EventNumber(3), project("film"));
            knowledge.meet(kernel("second"), project(name), EventNumber(0));
            knowledge
        };
        assert!(!restarted_with("copy").is_stranger());
        assert!(restarted_with("film").is_stranger());
    }

    /// Проект записали копией и сменили раньше, чем о копии дошла весть: знакомой программе остаётся копия, а не исходный.
    /// Записанное до того, что программа уже прочла, второй раз не переименовывает.
    #[test]
    fn a_copy_told_only_by_the_gap_is_the_project_the_program_knows() {
        let renaming = |at, from, to| protocol::Renaming {
            at: EventNumber(at),
            from: project(from),
            to: project(to),
        };
        let restarted_with = |name: &str, renamed_at| {
            let mut knowledge = greeted();
            let renamings = [renaming(renamed_at, "film", "copy")];
            knowledge.switched(EventNumber(9), project("other"), &renamings);
            knowledge.meet(kernel("second"), project(name), EventNumber(0));
            knowledge
        };
        assert!(!restarted_with("copy", 5).is_stranger());
        assert!(restarted_with("film", 5).is_stranger());
        // Событие 1 программа видела: исходный под своим именем она знает уже после этой записи.
        assert!(!restarted_with("film", 1).is_stranger());
    }

    /// Разрыв о прежней смене читают, когда программа уже знает копию: старое имя из него новое не заменяет.
    #[test]
    fn a_late_notice_does_not_rename_what_the_program_knows() {
        let restarted_with = |name: &str| {
            let mut knowledge = greeted();
            knowledge.program_knows(&kernel("first"), EventNumber(2), project("before"));
            knowledge.named_by_reply(&kernel("first"), EventNumber(3), project("copy"));
            knowledge.switched(EventNumber(4), project("other"), &[]);
            knowledge.program_read(EventNumber(2), project("before"));
            knowledge.meet(kernel("second"), project(name), EventNumber(0));
            knowledge
        };
        assert!(!restarted_with("copy").is_stranger());
        assert!(restarted_with("before").is_stranger());
    }

    #[test]
    fn what_a_former_kernel_answered_says_nothing_about_the_new_one() {
        let mut knowledge = greeted();
        knowledge.meet(kernel("second"), project("other"), EventNumber(0));
        knowledge.program_knows(&kernel("first"), EventNumber(99), project("other"));
        knowledge.named_by_reply(&kernel("first"), EventNumber(99), project("film"));
        assert!(knowledge.is_stranger());
        knowledge.program_knows(&kernel("second"), EventNumber(2), project("other"));
        assert_eq!(knowledge.seen(None), EventNumber(2));
    }

    /// Основание остаётся тем, каким было, что бы программа ни увидела потом.
    #[test]
    fn a_basis_is_good_only_for_the_kernel_it_was_taken_from() {
        let mut knowledge = greeted();
        let before = knowledge.basis(None);
        knowledge.meet(kernel("second"), project("other"), EventNumber(0));
        let unseen = knowledge.basis(None);
        knowledge.program_knows(&kernel("second"), EventNumber(2), project("other"));
        let after = knowledge.basis(None);
        let good_for =
            |basis: &Basis| ["first", "second"].map(|name| basis.is_good_for(&kernel(name)));
        assert_eq!(good_for(&before), [true, false]);
        assert_eq!(good_for(&unseen), [false, false]);
        assert_eq!(good_for(&after), [false, true]);
        assert_eq!(good_for(&Basis::AnyKernel), [true, true]);
    }
}
