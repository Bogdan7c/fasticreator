//! Ради чего работает видеокарта: копия [`Gpu`] несёт номера кадра, и по ним журнал связывает с ним отправки, ожидания
//! и сборку шейдеров.
use super::{Gpu, Submission};
use crate::{error::Result, journal, lane::Lane};
use std::sync::atomic::Ordering;
use trace::{Causes, FrameTrace, SubmissionId};

/// Номер отправки в журнале один на всю программу, а свой счёт есть у каждой полосы каждой видеокарты. Поэтому младшие
/// 44 бита — счёт полосы, над ними четыре бита полосы и дальше номер видеокарты.
const COUNT_BITS: u32 = 44;
const LANE_BITS: u32 = 4;

impl Gpu {
    /// Копия, которая знает, ради чего работает: всё, что запишут, отправят и чего дождутся через неё, в журнале
    /// ссылается на этот кадр. На саму работу не влияет никак.
    #[must_use]
    pub fn working_for(&self, purpose: FrameTrace) -> Self {
        Self {
            inner: self.inner.clone(),
            purpose,
        }
    }

    /// Ради чего работает эта копия. Пустое — неизвестно.
    pub const fn purpose(&self) -> FrameTrace {
        self.purpose
    }

    /// Номер отправки в журнале: в нём и видеокарта, и полоса, поэтому с чужими он не путается.
    pub fn numbered(&self, submission: Submission) -> SubmissionId {
        let lane = submission.lane as u64;
        let place = (self.inner.number << LANE_BITS) | lane;
        SubmissionId::new((place << COUNT_BITS) | submission.number)
    }

    /// Кто стоит перед новой отправкой полосы: незаконченная работа той же очереди и та, которую велено дождаться.
    /// Если последняя о своих проходах не расскажет, названа и та, что расскажет: иначе за короткой копией не было бы
    /// видно долгого прохода перед ней. Пусто, когда подробностей не пишут.
    pub(super) fn ahead_of(&self, lane: Lane, after: &[Submission]) -> Causes {
        if !journal::measures(lane) {
            return Causes::UNKNOWN;
        }
        let places = &self.inner.device.queues;
        let same_queue = Lane::ALL
            .into_iter()
            .filter(|other| places.of(*other) == places.of(lane));
        let last = same_queue.flat_map(|lane| {
            let state = self.inner.lane(lane);
            let [sent, measured] =
                [&state.sent, &state.measured].map(|last| last.load(Ordering::Relaxed));
            let measured = (measured != sent).then_some(measured);
            let numbers = std::iter::once(sent).chain(measured);
            numbers.map(move |number| Submission { lane, number })
        });
        last.chain(after.iter().copied())
            .filter(|earlier| earlier.number > 0 && self.is_finished(*earlier) == Ok(false))
            .fold(Causes::UNKNOWN, |causes, earlier| {
                causes.with(self.numbered(earlier))
            })
    }

    /// Сборка шейдера занимает драйвер на миллисекунды: кадр, который её заказал, может из-за неё опоздать.
    pub(crate) fn while_building<T>(
        &self,
        label: &str,
        build: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let began = journal::began(&journal::PIPELINE);
        let built = build();
        if let Err(error) = &built {
            journal::refused(self.purpose, error, None);
        }
        if let Some(began) = began {
            journal::built(self.purpose, label, began);
        }
        built
    }

    /// Некоторые драйверы, читая отметки, ждут всю очередь. Если за это время закончилась последняя отправка полосы,
    /// журнал узнает, кого ждали.
    pub(super) fn while_reading_marks<T>(&self, lane: Lane, read: impl FnOnce() -> T) -> T {
        if !trace::is_recorded(&journal::READ_MARKS) {
            return read();
        }
        let last = Submission {
            lane,
            number: self.inner.lane(lane).sent.load(Ordering::Relaxed),
        };
        let was_busy = self.is_finished(last) == Ok(false);
        let mut reading = trace::event(&journal::READ_MARKS)
            .about(self.purpose.work)
            .start();
        let answer = read();
        if was_busy && self.is_finished(last) == Ok(true) {
            reading.caused_by(self.numbered(last));
        }
        reading.end();
        answer
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{GpuError, Validation};
    use std::{num::NonZeroUsize, time::Duration};
    use trace::{Level, Limits, Recorder};

    /// О потере дальше твердит каждый вызов, а в журнале она одна и с кадром, который на неё наткнулся.
    #[test]
    fn the_card_is_lost_once() {
        let records_per_thread = NonZeroUsize::new(64).unwrap();
        let recorder = Recorder::new(Limits {
            memory_bytes: Limits::memory_for(4, records_per_thread),
            records_per_thread,
        });
        trace::install(recorder.unwrap()).unwrap();
        let recorder = trace::installed().unwrap();
        recorder.set_every_level(Level::Events);
        let card = Gpu::headless(Validation::Off).unwrap();
        let purpose = FrameTrace::ordered(None);
        for _ in 0..3 {
            let loss = GpuError::Lost("проверка".into());
            card.working_for(purpose).note_loss(&loss);
        }
        let told = recorder.last(Duration::from_secs(60));
        let losses = told.records().filter(|one| one.is(&journal::LOST));
        let causes: Vec<_> = losses.map(|one| one.causes().next()).collect();
        assert_eq!(causes, [purpose.purpose()]);
    }
}
