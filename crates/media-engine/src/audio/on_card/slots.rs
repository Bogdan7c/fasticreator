//! Кольцо мест, через которые блоки ходят к видеокарте и обратно.
//!
//! Место проходит один путь: свободно → заполняется → у видеокарты → прочитано → свободно. Прочитать его можно
//! только после того, как видеокарта закончила, а занять — только свободное: чужой блок ни затереть, ни
//! услышать нельзя.
use super::{convoy::Voyage, snapshots::Delivery};
use gpu::{Buffer, Submission};
use sound::Block;
use std::{rc::Rc, time::Duration};

/// Чьё место сейчас.
#[derive(Clone)]
pub(super) enum Owner {
    Nobody,
    /// Процессор кладёт туда вход и таблицы.
    Filler,
    Card(Sent),
}

/// Блок, отданный видеокарте.
#[derive(Clone)]
pub(super) struct Sent {
    /// Место, формат и поколение блока.
    pub(super) block: Block,
    /// Сколько его ждать с отправки.
    pub(super) patience: Duration,
    /// Рейс, которым он едет.
    pub(super) voyage: Rc<Voyage>,
    /// Блок никому не нужен: был прыжок или смена плана.
    pub(super) is_stale: bool,
    /// С чего начинается память графа перед блоком. `None` — с того, на чём кончил прошлый.
    pub(super) opening: Option<Memory>,
    /// Снимок, который делают вместе с блоком.
    pub(super) snapshot: Option<Delivery>,
}

/// Какой становится память графа, когда звук начинается не с прошлого блока.
#[derive(Clone)]
pub(super) enum Memory {
    /// Раньше ничего не звучало.
    Silence,
    /// Состояние снято, когда граф был здесь в прошлый раз.
    Snapshot(Rc<Buffer>),
}

impl Sent {
    /// Блок не уехал и уже не уедет.
    fn unload(self) -> Self {
        if let Some(snapshot) = &self.snapshot {
            snapshot.is_lost();
        }
        self
    }
}

/// Номер места в кольце.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SlotNumber(pub(super) usize);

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

    /// Блок, который сейчас занимает место у видеокарты.
    pub(super) fn sent(&self, slot: SlotNumber) -> Option<&Sent> {
        match &self.owners[slot.0] {
            Owner::Card(sent) => Some(sent),
            Owner::Nobody | Owner::Filler => None,
        }
    }

    /// Рейсы блоков, которые звучат после отсчёта `place` и ещё нужны.
    pub(super) fn voyages_after(&self, place: i64) -> impl Iterator<Item = &Voyage> {
        self.owners.iter().filter_map(move |owner| match owner {
            Owner::Card(sent) if !sent.is_stale && sent.block.first_frame > place => {
                Some(&*sent.voyage)
            }
            Owner::Card(_) | Owner::Nobody | Owner::Filler => None,
        })
    }

    pub(super) fn is_full(&self) -> bool {
        let is_free = |owner: &Owner| matches!(owner, Owner::Nobody);
        !self.owners.iter().any(is_free)
    }

    /// Занимает свободное место под новый блок. `None` — все места заняты.
    pub(super) fn claim(&mut self) -> Option<SlotNumber> {
        let count = self.owners.len();
        let places = (0..count).map(|step| (self.next + step) % count);
        let mut free = places.filter(|place| matches!(self.owners[*place], Owner::Nobody));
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

    /// Снимает с рейса блоки, которые ещё не уехали, и освобождает их места. Отвечает, какие это были блоки.
    pub(super) fn unload(&mut self) -> Vec<Sent> {
        let mut unloaded = Vec::new();
        for owner in &mut self.owners {
            if matches!(owner, Owner::Card(sent) if sent.voyage.is_loading())
                && let Owner::Card(sent) = std::mem::replace(owner, Owner::Nobody)
            {
                unloaded.push(sent.unload());
            }
        }
        unloaded
    }

    /// Звучание началось заново: всё, что ещё не уехало, снято с рейса, а остальное доделается и пропадёт.
    pub(super) fn start_over(&mut self) {
        self.unload();
        for owner in &mut self.owners {
            if let Owner::Card(sent) = owner {
                sent.is_stale = true;
            }
        }
    }

    /// Возвращает брошенные места, с которыми видеокарта закончила.
    pub(super) fn reclaim(
        &mut self,
        mut is_finished: impl FnMut(Submission) -> gpu::Result<bool>,
    ) -> gpu::Result<()> {
        for owner in &mut self.owners {
            let Owner::Card(sent) = owner else { continue };
            if !sent.is_stale {
                continue;
            }
            let is_over = match sent.voyage.departed() {
                Ok(Some(departed)) => is_finished(departed.mark)?,
                Ok(None) => false,
                // Рейса, который не приняли, видеокарта не видела.
                Err(_) => true,
            };
            if is_over {
                *owner = Owner::Nobody;
            }
        }
        Ok(())
    }

    /// Рейс, который раньше всех освободит место.
    pub(super) fn oldest(&self) -> Option<Rc<Voyage>> {
        let sent = self.owners.iter().filter_map(|owner| match owner {
            Owner::Card(sent) => Some(&sent.voyage),
            _ => None,
        });
        // Кто ещё грузится, уйдёт последним.
        let number = |voyage: &&Rc<Voyage>| match voyage.departed() {
            Ok(Some(departed)) => departed.mark.number(),
            Ok(None) | Err(_) => u64::MAX,
        };
        sent.min_by_key(number).cloned()
    }
}
