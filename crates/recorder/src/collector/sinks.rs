//! Приёмники на диске: когда заводятся, когда кончаются и кому из них говорят о закреплённом.
use super::Collector;
use crate::{
    disk::{DiskSink, DiskState, DiskStatus, FormerFolder, Marks, Watching},
    fragments::FragmentId,
};
use std::time::Duration;

impl Collector {
    pub(super) fn open_disk(&mut self) {
        let Some(folder) = self.settings.disk.folder.clone() else {
            self.without_disk = DiskStatus::resting(DiskState::NoFolder, &self.settings.disk);
            return;
        };
        let former = self.former.as_ref();
        let predecessor = former
            .filter(|former| former.is_at(&folder))
            .map(FormerFolder::watching);
        match DiskSink::start(folder, &self.settings, self.run.clone(), predecessor) {
            Ok(sink) => {
                self.disk_since = self.recorder.now();
                self.displaced_from_disk = 0;
                self.disk = Some(sink);
            }
            Err(error) => {
                self.without_disk = DiskStatus {
                    last_failure: Some(error.kind().to_string()),
                    ..DiskStatus::resting(DiskState::Failed, &self.settings.disk)
                };
            }
        }
    }

    pub(super) fn close_disk(&mut self, state: DiskState) {
        if let Some(disk) = self.disk.take() {
            // Последняя глава нужна и пустая: без неё тишина перед выключением сошла бы за пропуск.
            if self.outbox.has_sent || !self.outbox.chapter.is_empty() {
                self.outbox
                    .send(&disk, &self.settings, &self.recorder, self.read_until);
            }
            disk.ask_to_close();
            self.without_disk = DiskStatus {
                state,
                queued_bytes: 0,
                ..disk.status()
            };
            let folder = self.settings.disk.folder.clone();
            self.former = folder.map(|folder| FormerFolder::of(folder, disk));
        } else {
            self.without_disk = DiskStatus::resting(state, &self.settings.disk);
        }
    }

    /// Закреплённое лежит и рядом с журналом: приёмник на диске приводит его там к нынешнему. Так же и в прежней папке, если пишут уже не
    /// туда: файлы о закреплённом времени могли остаться в ней.
    pub(super) fn pins_changed(&mut self) {
        if let Some(disk) = &self.disk {
            disk.pins_changed();
        }
        self.mark_in_the_former_folder(|_| true);
    }

    /// Отметка, которую в прежней папке поставить не вышло, ждёт: к ней возвращаются по часам. В нынешней это делает сам приёмник.
    pub(super) fn retry_marks_if_due(&mut self) {
        let settings = self.settings.clone();
        self.mark_in_the_former_folder(|former| former.is_time_to_retry(&settings));
    }

    /// Через сколько вернуться к отметкам в прежней папке. `None` — там всё отмечено или в неё пишут и сейчас.
    pub(super) fn next_look_at_former(&self) -> Option<Duration> {
        let former = self.former.as_ref();
        let former = former.filter(|former| !self.is_written_now(former));
        former.and_then(|former| former.next_look(&self.settings))
    }

    /// Через сколько пора отдать диску собранное или закончить запись на диск. `None` — ни того, ни другого не ждут.
    pub(super) fn next_disk_duty(&self) -> Option<Duration> {
        self.disk.as_ref()?;
        let outbox = &self.outbox;
        let waiting = outbox.waiting_since.filter(|_| !outbox.chapter.is_empty());
        let flush = waiting.map(|since| since + self.settings.disk.flush_every);
        let length = self.settings.disk.stop_after;
        let stop = length.map(|length| self.disk_since + length);
        let next = flush.into_iter().chain(stop).min()?;
        Some(next.since(self.recorder.now()).unwrap_or_default())
    }

    fn mark_in_the_former_folder(&mut self, is_needed: impl FnOnce(&FormerFolder) -> bool) {
        let Some(mut former) = self.former.take() else {
            return;
        };
        if !self.is_written_now(&former)
            && is_needed(&former)
            && let Err(error) = former.pins_changed(&self.settings, &self.run)
        {
            self.without_disk.last_failure = Some(error.kind().to_string());
        }
        self.former = Some(former);
    }

    fn is_written_now(&self, former: &FormerFolder) -> bool {
        let folder = self.settings.disk.folder.as_deref();
        self.disk.is_some() && folder.is_some_and(|folder| former.is_at(folder))
    }

    /// Что сберегли, а на диске это не отмечено: ни там, куда пишут, ни там, куда писали.
    pub(super) fn unmarked(&self) -> Vec<FragmentId> {
        let current = self.disk.iter().map(DiskSink::marks);
        let former = self.former.iter();
        let former = former.filter(|former| !self.is_written_now(former));
        let folders: Vec<Marks> = current.chain(former.map(FormerFolder::marks)).collect();
        Marks::unmarked(&folders)
    }

    pub(super) fn stop_disk_if_due(&mut self) {
        let is_over = self
            .settings
            .disk
            .stop_after
            .is_some_and(|length| self.recorder.now() >= self.disk_since + length);
        if is_over && self.disk.is_some() {
            self.close_disk(DiskState::Finished);
            self.set_ring_levels();
        }
    }

    /// Все, кто ещё может писать: прежний приёмник и нынешний.
    pub fn writing(&self) -> Vec<Watching> {
        let former = self.former.iter().map(FormerFolder::watching);
        former
            .chain(self.disk.iter().map(DiskSink::watching))
            .collect()
    }
}
