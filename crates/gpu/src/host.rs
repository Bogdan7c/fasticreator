//! Память, которую видят сразу и процессор, и шейдер: вход и выход вычислений к сроку.
//!
//! Выделяется один раз и служит годами: звук режет её на места и ходит по кругу. Промежуточной копии нет ни
//! туда, ни обратно — шейдер читает и пишет её напрямую. Память помнит, какая отправка её ещё трогает, поэтому
//! испортить данные под работающей видеокартой нельзя: обращение раньше срока получает ответ «занято».
use crate::{
    buffer::Buffer,
    error::{GpuError, Result},
    lane::Lane,
    memory::Purpose,
    queue::{Gpu, Submission},
    transfers::{TransferDirection, TransferReason},
};
use std::{
    ops::Range,
    sync::{Mutex, MutexGuard, PoisonError},
};

/// Чем кончилось обращение процессора к общей памяти.
#[must_use = "занятое место не прочитано и не записано"]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostAccess {
    Done,
    /// Видеокарта ещё не закончила с этим местом: ничего не сделано.
    Busy,
}

/// Вход: пишет процессор, читает шейдер. Копия дешёвая.
#[derive(Clone, PartialEq, Eq)]
pub struct HostInput(Buffer);

/// Выход: пишет шейдер, читает процессор. Копия дешёвая.
#[derive(Clone, PartialEq, Eq)]
pub struct HostOutput(Buffer);

impl HostInput {
    /// Буфер для вычисления, целиком. Место внутри него — [`Buffer::part`].
    pub fn buffer(&self) -> &Buffer {
        &self.0
    }

    /// Кладёт `bytes` начиная с байта `offset`. Читать их будут записи, отправленные после этого.
    pub fn write(&self, gpu: &Gpu, offset: u64, bytes: &[u8]) -> Result<HostAccess> {
        let place = place(&self.0, offset, bytes.len())?;
        let uses = card_uses(&self.0)?;
        // Замок держим до конца записи: новая отправка не начнёт читать наполовину готовое.
        let mut uses = uses.lock();
        if uses.is_busy(gpu, &place)? {
            return Ok(HostAccess::Busy);
        }
        self.0.write_from_processor(offset, bytes)?;
        gpu.note_transfer(
            TransferDirection::ToCard,
            TransferReason::Resource(self.0.purpose()),
            bytes.len() as u64,
        );
        Ok(HostAccess::Done)
    }
}

impl HostOutput {
    /// Буфер для вычисления, целиком. Место внутри него — [`Buffer::part`].
    pub fn buffer(&self) -> &Buffer {
        &self.0
    }

    /// Забирает `bytes.len()` байтов начиная с байта `offset`. Это единственная копия на пути от шейдера.
    pub fn read_into(&self, gpu: &Gpu, offset: u64, bytes: &mut [u8]) -> Result<HostAccess> {
        let place = place(&self.0, offset, bytes.len())?;
        let uses = card_uses(&self.0)?;
        let mut uses = uses.lock();
        if uses.is_busy(gpu, &place)? {
            return Ok(HostAccess::Busy);
        }
        self.0.read_by_processor(offset, bytes)?;
        gpu.note_transfer(
            TransferDirection::FromCard,
            TransferReason::Resource(self.0.purpose()),
            bytes.len() as u64,
        );
        Ok(HostAccess::Done)
    }
}

/// Где в общей памяти лежат эти байты.
fn place(buffer: &Buffer, offset: u64, bytes: usize) -> Result<Range<u64>> {
    let end = offset.checked_add(bytes as u64);
    end.filter(|end| *end <= buffer.size())
        .map(|end| offset..end)
        .ok_or_else(|| {
            GpuError::failed(
                "общая память",
                format!(
                    "{bytes} байт с места {offset} не помещаются в {}",
                    buffer.size()
                ),
            )
        })
}

fn card_uses(buffer: &Buffer) -> Result<&CardUses> {
    buffer
        .card_uses()
        .ok_or_else(|| GpuError::failed("общая память", "буфер процессору не открыт"))
}

/// Какие отправки ещё могут трогать общую память.
#[derive(Default)]
pub(crate) struct CardUses(Mutex<UseList>);

#[derive(Default)]
pub(crate) struct UseList(Vec<CardUse>);

struct CardUse {
    place: Range<u64>,
    lane: Lane,
    /// Последняя отправка полосы, которая трогает это место.
    sent: u64,
    /// Отправка, которая прямо сейчас уходит: удастся ли она, ещё неизвестно.
    leaving: Option<u64>,
}

impl CardUses {
    pub(crate) fn lock(&self) -> MutexGuard<'_, UseList> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl UseList {
    /// Место займёт эта отправка. Отмечают до неё: видеокарта может начать сразу.
    pub(crate) fn occupy(&mut self, place: Range<u64>, submission: Submission) {
        let same = |known: &&mut CardUse| known.place == place && known.lane == submission.lane;
        let leaving = Some(submission.number);
        match self.0.iter_mut().find(same) {
            Some(known) => known.leaving = leaving,
            None => self.0.push(CardUse {
                place,
                lane: submission.lane,
                sent: 0,
                leaving,
            }),
        }
    }

    fn leaving(&mut self, submission: Submission) -> impl Iterator<Item = &mut CardUse> {
        self.0.iter_mut().filter(move |known| {
            known.lane == submission.lane && known.leaving == Some(submission.number)
        })
    }

    /// Отправка состоялась.
    pub(crate) fn settle(&mut self, submission: Submission) {
        for known in self.leaving(submission) {
            known.sent = submission.number;
            known.leaving = None;
        }
    }

    /// Отправка не состоялась: место занято тем же, чем и раньше.
    pub(crate) fn forget(&mut self, submission: Submission) {
        for known in self.leaving(submission) {
            known.leaving = None;
        }
    }

    /// Трогает ли видеокарта хоть часть этого места. Законченные отправки заодно забываются.
    fn is_busy(&mut self, gpu: &Gpu, place: &Range<u64>) -> Result<bool> {
        for lane in Lane::ALL {
            if self.0.iter().any(|known| known.lane == lane) {
                let done = gpu.done(lane)?;
                self.0.retain(|known| {
                    known.lane != lane || known.leaving.is_some() || known.sent > done
                });
            }
        }
        let overlaps =
            |known: &CardUse| known.place.start < place.end && place.start < known.place.end;
        Ok(self.0.iter().any(overlaps))
    }
}

impl Gpu {
    /// Память для данных, которые процессор передаёт шейдеру снова и снова.
    pub fn create_host_input(&self, purpose: Purpose, bytes: u64) -> Result<HostInput> {
        Buffer::for_input(self.device(), purpose, bytes).map(HostInput)
    }

    /// Память, в которую шейдер пишет ответ прямо для процессора.
    pub fn create_host_output(&self, purpose: Purpose, bytes: u64) -> Result<HostOutput> {
        Buffer::for_output(self.device(), purpose, bytes).map(HostOutput)
    }
}
