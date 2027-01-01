//! Что было верно, когда о предмете попросили впервые.
//!
//! Ищут его минуты, а монтаж за это время меняется, и просьбу повторяют: окно — само, чужая программа — если захочет. Повтор составляют уже по нынешнему монтажу, а спрос с него
//! прежний: рамку обводили в том ролике, а не в любом, что встанет на его место, и ради целого клипа, а не половины. Поэтому повтор называет ключ прежней просьбы, и служба сверяет
//! его с нею. Повторяют и повтор: спрос у всей цепочки один, сколько бы в ней ни было просьб и начались ли по ним работы.
use super::{footage::file_changed, uncut::Uncut};
use crate::model::{ids::MediaId, project::Project};
use document::file_stamp::ContentMark;
use kernel::{Asked, reasons};
use protocol::{ClientId, OperationId, Refusal, RefusalCode};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Первая просьба цепочки.
pub(super) struct First {
    /// Каким был клип, ради которого просили. `None` — просили не ради него.
    uncut: Option<Uncut>,
    /// Где лежал ролик, в котором обводили.
    file: PathBuf,
    /// Каким его увидели, когда впервые открыли.
    seen: Mutex<Option<ContentMark>>,
}

impl First {
    pub fn about(file: PathBuf, uncut: Option<Uncut>) -> Self {
        Self {
            uncut,
            file,
            seen: Mutex::default(),
        }
    }

    pub const fn uncut(&self) -> Option<Uncut> {
        self.uncut
    }

    /// Не разрезали ли с тех пор клип: искать ради одной его половины не просили.
    pub fn check_uncut(&self, document: &Project) -> Result<(), Refusal> {
        if self.uncut.is_some_and(|own| own.is_cut(document)) {
            let refusal = Refusal::new(RefusalCode::Conflict);
            return Err(refusal.because(reasons::TRACKING_CLIP_CUT));
        }
        Ok(())
    }

    /// Предмет нашли на кадре этого файла: искать его дальше — в том же ролике, куда бы тот ни переехал. Ходит на диск.
    pub fn found_in(&self, file: &Path) {
        *self.seen() = ContentMark::at(file);
    }

    fn seen(&self) -> MutexGuard<'_, Option<ContentMark>> {
        // Под замком одно значение: паника соседа его не портит.
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Тот ли ролик лежит в этом файле. Ходит на диск.
    pub fn check_footage(&self, file: &Path, media: MediaId) -> Result<(), Refusal> {
        let mark = ContentMark::at(file);
        let mut seen = self.seen();
        match *seen {
            Some(_) if *seen == mark => Ok(()),
            // Ролика ещё никто не открывал. Лежит он там же — верят месту, а переехал — сказать, прежний ли он, некому.
            None if file == self.file => {
                *seen = mark;
                Ok(())
            }
            _ => Err(file_changed(media)),
        }
    }
}

/// Просьба, чья она, и то, что было верно при первой в её цепочке.
type Known<T> = ((ClientId, OperationId), Arc<T>);

/// Последние просьбы одной службы и то, с чем сверяют их повтор. Копия — та же память.
pub(super) struct Firsts<T>(Arc<Mutex<VecDeque<Known<T>>>>);

impl<T> Clone for Firsts<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Default for Firsts<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<T> Firsts<T> {
    /// Не настройка: повторяют просьбу сразу за прежней, а строка здесь стоит сотню байт.
    const REMEMBERED: usize = 64;

    fn list(&self) -> MutexGuard<'_, VecDeque<Known<T>>> {
        // Под замком только список: паника соседа его не портит.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Просьба `repeats` того же клиента. `None` — такой не было, или о ней уже забыли.
    pub fn of(&self, asked: &Asked, repeats: &OperationId) -> Option<Arc<T>> {
        let list = self.list();
        let mut known = list.iter();
        let found =
            known.find(|((client, operation), _)| *client == asked.client && operation == repeats);
        found.map(|(_, first)| Arc::clone(first))
    }

    /// Запоминает просьбу: повторить могут и её.
    pub fn remember(&self, asked: &Asked, first: &Arc<T>) {
        let key = (asked.client, asked.operation.clone());
        let mut list = self.list();
        if list.len() == Self::REMEMBERED {
            list.pop_front();
        }
        list.push_back((key, Arc::clone(first)));
    }
}
