//! Кольцо мест, через которые блоки ходят к видеокарте и обратно.
//!
//! Место проходит один путь: свободно → заполняется → у видеокарты → прочитано → свободно. Прочитать его можно
//! только после того, как видеокарта закончила, а занять — только свободное: чужой блок ни затереть, ни
//! услышать нельзя.
use gpu::Submission;
use sound::Block;
use std::time::Instant;

/// Чьё место сейчас.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Owner {
    Nobody,
    /// Процессор кладёт туда вход и таблицы.
    Filler,
    Card(Sent),
}

/// Блок, отданный видеокарте.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sent {
    /// Место, формат и поколение блока.
    pub(super) block: Block,
    /// К этому мигу блок должен быть готов.
    pub(super) due: Instant,
    /// Отметка, по которой видно, что видеокарта закончила.
    pub(super) mark: Submission,
    /// Блок никому не нужен: был прыжок или смена плана.
    pub(super) is_stale: bool,
}

/// Номер места в кольце.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SlotNumber(pub(super) usize);

#[derive(Debug)]
pub(super) struct Slots {
    owners: Vec<Owner>,
    /// С какого места искать свободное: так они занимаются по кругу.
    next: usize,
}

impl Slots {
    pub(super) fn new(count: usize) -> Self {
        Self {
            owners: vec![Owner::Nobody; count],
            next: 0,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.owners.len()
    }

    pub(super) fn owner(&self, slot: SlotNumber) -> Owner {
        self.owners[slot.0]
    }

    /// Занимает свободное место под новый блок. `None` — все места заняты.
    pub(super) fn claim(&mut self) -> Option<SlotNumber> {
        let count = self.owners.len();
        let places = (0..count).map(|step| (self.next + step) % count);
        let mut free = places.filter(|place| self.owners[*place] == Owner::Nobody);
        let place = free.next()?;
        self.next = (place + 1) % count;
        self.owners[place] = Owner::Filler;
        Some(SlotNumber(place))
    }

    pub(super) fn send(&mut self, slot: SlotNumber, sent: Sent) {
        self.owners[slot.0] = Owner::Card(sent);
    }

    pub(super) fn free(&mut self, slot: SlotNumber) {
        self.owners[slot.0] = Owner::Nobody;
    }

    /// Блок больше не нужен. Место освободится, когда видеокарта с ним закончит.
    pub(super) fn give_up(&mut self, slot: SlotNumber) {
        if let Owner::Card(sent) = &mut self.owners[slot.0] {
            sent.is_stale = true;
        }
    }

    /// Возвращает брошенные места, с которыми видеокарта закончила.
    pub(super) fn reclaim(
        &mut self,
        mut is_finished: impl FnMut(Submission) -> gpu::Result<bool>,
    ) -> gpu::Result<()> {
        for owner in &mut self.owners {
            if let Owner::Card(sent) = owner
                && sent.is_stale
                && is_finished(sent.mark)?
            {
                *owner = Owner::Nobody;
            }
        }
        Ok(())
    }

    /// Блок, который раньше всех освободит место.
    pub(super) fn oldest(&self) -> Option<Sent> {
        let sent = self.owners.iter().filter_map(|owner| match owner {
            Owner::Card(sent) => Some(*sent),
            _ => None,
        });
        sent.min_by_key(|sent| sent.mark.number())
    }
}
