//! Писарь споткнулся: дело, за которое он взялся, кончилось паникой. Это тоже конец, и у него есть имя.
//!
//! Поток при этом остаётся. Уйди он вместе с делом — окно вечно показывало бы «Saving…», ядро держало бы файл занятым, закрыть проект было бы нельзя, а страховочные копии
//! кончились бы молча. О самой панике говорит терминал и чёрный ящик, а здесь решают, что услышит тот, кто ждал.
use super::{
    super::{
        aside::NotSafe,
        copies::NotKept,
        saving::{Saving, StoreError},
    },
    Desk, Job, NotNext, Told,
};
use crate::{
    project_file::{NotStored, WriteError},
    saving::SaveReason,
};
use std::{
    io::ErrorKind,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, mpsc::Receiver},
};

/// За что писарь взялся.
pub(super) enum Deed {
    Write(Arc<Saving>, SaveReason),
    /// Сохранить, когда кончится чужая запись: своя ещё не началась.
    SaveNext,
    PutAside,
    /// Узнать, что с файлом, или сохранить самому. Ответа об этом не ждёт никто: ждут только, когда писарь освободится.
    Look,
}

impl Desk {
    pub(super) fn work_until_let_go(mut self, asked: &Receiver<Job>) {
        // После паники целы и очередь просьб, и всё, что у писаря на столе: под каждым его замком лишь переставляют готовое.
        while catch_unwind(AssertUnwindSafe(|| self.serve(asked))).is_err() {
            self.own_up();
        }
    }

    /// О деле рассказано всё.
    pub(super) fn has_told(&mut self) {
        if self.deed.take().is_some() {
            self.is_done_with_one();
        }
    }

    fn is_done_with_one(&mut self) {
        if self.unfinished.ends() {
            (self.tell)(Told::IsFree);
        }
    }

    /// Говорит тому, кто ждал, что дело не вышло. Освобождается он после этого: у свободного рассказано уже всё.
    fn own_up(&mut self) {
        let Some(deed) = self.deed.take() else {
            return;
        };
        match deed {
            Deed::Write(saving, reason) => {
                let path = saving.spot().path().to_owned();
                let kind = ErrorKind::Other;
                let why = NotStored::File(WriteError::Write { path, kind });
                let stored = Err(StoreError::NotStored(why));
                // Ядро ждёт конца этой записи: без него файл остался бы занят навсегда. Проект уже другой — и ответ не о нём.
                let stored = match self.home.finish(&self.host, &saving, &stored) {
                    true => stored.map(drop),
                    false => Err(StoreError::Superseded),
                };
                self.tell_the_end(&saving, reason, stored);
            }
            Deed::SaveNext => (self.tell)(Told::NotNext(NotNext::Crashed)),
            Deed::PutAside => {
                let why = NotKept::Disk(ErrorKind::Other);
                (self.tell)(Told::PutAside(Err(why)));
            }
            Deed::Look => {}
        }
        self.is_done_with_one();
    }

    /// Кладёт копию. Споткнулся на ней — идёт дальше: пока её клали, рука могла писать файл, и бросать запись из-за копии нельзя. А человек видит, что копии нет.
    pub(super) fn keep_safe_or_own_up(&mut self) {
        if catch_unwind(AssertUnwindSafe(|| self.keep_safe())).is_ok() {
            return;
        }
        let was_homeless = self.home.becomes_homeless(self.home.turn(), true);
        if !was_homeless {
            let why = NotSafe::Nowhere(NotKept::Disk(ErrorKind::Other));
            (self.tell)(Told::NotSafe(why));
        }
    }
}
