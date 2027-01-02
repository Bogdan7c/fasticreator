//! Писарь споткнулся: дело, за которое он взялся, кончилось паникой. Это тоже конец, и у него есть имя.
//!
//! Поток при этом остаётся. Уйди он вместе с делом — окно вечно показывало бы «Saving…», ядро держало бы файл занятым, закрыть проект было бы нельзя, а страховочные копии
//! кончились бы молча. О самой панике говорит терминал и чёрный ящик, а здесь решают, что услышит тот, кто ждал.
use super::{
    super::{aside::NotSafe, copies::NotKept, saving::Saving},
    Desk, Job, NotNext, Told,
};
use crate::saving::SaveReason;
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
    CheckFile,
    /// Споткнулись раньше, чем узнали, есть ли что писать.
    CheckThenSave,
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
                let why = saving.is_cut_short(&self.host);
                self.tell_the_end(&saving, reason, Err(why));
            }
            Deed::SaveNext => (self.tell)(Told::NotNext(NotNext::Crashed)),
            Deed::PutAside => {
                let why = NotKept::Disk(ErrorKind::Other);
                (self.tell)(Told::PutAside(Err(why)));
            }
            Deed::CheckFile => self.has_not_seen_the_file(),
            Deed::CheckThenSave => {
                self.has_not_seen_the_file();
                (self.tell)(Told::NotNext(NotNext::Crashed));
            }
            Deed::Look => {}
        }
        self.is_done_with_one();
    }

    /// Не узнали — значит, не видели.
    fn has_not_seen_the_file(&mut self) {
        let there = self.home.has_left_its_file(&self.host, self.home.turn());
        (self.tell)(Told::FileChecked(there));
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
