//! Снимки состояния графа. Место, которое точный ход уже прошёл, второй раз прогревать незачем: прыжок назад, петля и
//! повторное «играть» продолжают со снимка.
//!
//! Снимок лежит в видеопамяти, и делает его сама видеокарта между двумя блоками. Процессор его не видит. Годится он, только
//! пока у графа те же ручки и то же начало, а граф не слышит входа: за чужой звук отвечать нельзя — клип над ним могли
//! подвинуть.
use super::{convoy::Voyage, report::GraphMeter, settings::LivePace, workshop::Card};
use gpu::{Buffer, Purpose};
use std::{cell::Cell, rc::Rc};

/// Довёз ли рейс снимок. Блок, вместе с которым его делали, могли снять с погрузки, и тогда снимка нет.
#[derive(Clone, Debug, Default)]
pub(super) struct Delivery(Rc<Cell<bool>>);

impl Delivery {
    /// Блок сняли с погрузки.
    pub(super) fn is_lost(&self) {
        self.0.set(true);
    }
}

struct Snapshot {
    /// Отсчёт, перед которым состояние снято.
    place: i64,
    /// Держат его и те, кто со снимка начинает: пока видеокарта его не прочитала, другого туда не пишут.
    buffer: Rc<Buffer>,
    voyage: Rc<Voyage>,
    delivery: Delivery,
    /// Когда им в последний раз пользовались, по счёту снимков.
    used: u64,
}

impl Snapshot {
    /// Уехал ли он. До отправки прочитать его некому: порядок держится только у того, что уже в очереди.
    fn is_there(&self) -> bool {
        !self.delivery.0.get() && matches!(self.voyage.departed(), Ok(Some(_)))
    }

    fn is_possible(&self) -> bool {
        !self.delivery.0.get() && self.voyage.departed().is_ok()
    }
}

/// Больше снимков у графа не бывает, как бы мало он ни помнил.
const MOST: u64 = 64;

pub(super) struct Snapshots {
    kept: Vec<Snapshot>,
    /// Память под следующий снимок, которая уже занята, но не пригодилась.
    spare: Option<Buffer>,
    /// Сколько снимков помещается. Ноль — граф обходится без них.
    room: usize,
    /// Снимки стоят не чаще.
    spacing: i64,
    /// Отсюда человек пустил звук. К этому месту возвращаются чаще всего, и его снимок не вытесняют.
    start: i64,
    /// Раньше этого отсчёта в состоянии ещё слышны прежние ручки.
    clean_from: i64,
    uses: u64,
}

impl Snapshots {
    /// Граф, которому снимки ни к чему.
    pub(super) const fn none() -> Self {
        Self {
            kept: Vec::new(),
            spare: None,
            room: 0,
            spacing: i64::MAX,
            start: 0,
            clean_from: i64::MIN,
            uses: 0,
        }
    }

    /// `state` — сколько байтов занимает состояние, `warm_up` — сколько отсчётов граф прогревается с чистого листа.
    pub(super) fn new(live: &LivePace, state: u64, warm_up: i64, rate: u32) -> Self {
        let spacing = (live.snapshot_every.as_secs_f64() * f64::from(rate)) as i64;
        let room = (u64::from(live.snapshot_mebibytes) << 20) / state.max(1);
        // Короткий прогрев пройти заново не дольше, чем ехать от ближайшего снимка.
        if warm_up <= spacing || state == 0 {
            return Self::none();
        }
        Self {
            room: room.min(MOST) as usize,
            spacing,
            ..Self::none()
        }
    }

    /// Звук пустили заново с отсчёта `start`: о прежних ручках состояние больше не помнит.
    pub(super) fn begin(&mut self, start: i64) {
        self.start = start;
        self.clean_from = i64::MIN;
    }

    /// Состояние на прежних местах теперь другое.
    pub(super) fn forget(&mut self) {
        self.kept.clear();
    }

    /// Ручку повернули, пока граф звучит: прежние снимки больше не годятся, а новые — только с отсчёта `clean_from`.
    pub(super) fn knobs_turned(&mut self, clean_from: i64) {
        self.forget();
        self.clean_from = clean_from;
    }

    /// Самый поздний снимок после отсчёта `from`, но не позже `place`.
    pub(super) fn nearest(&mut self, from: i64, place: i64) -> Option<(i64, Rc<Buffer>)> {
        let fitting = self.kept.iter_mut();
        let fitting = fitting.filter(|own| own.place > from && own.place <= place);
        let best = fitting
            .filter(|own| own.is_there())
            .max_by_key(|own| own.place)?;
        self.uses += 1;
        best.used = self.uses;
        Some((best.place, best.buffer.clone()))
    }

    /// Где ходу остановиться по дороге от `next` до `until`, чтобы снять место пуска ровно на нём.
    pub(super) fn stop_before(&self, next: i64, until: i64) -> i64 {
        let is_on_the_way = next < self.start && self.start < until;
        if is_on_the_way && self.wants(self.start) {
            self.start
        } else {
            until
        }
    }

    /// Нужен ли снимок на этом месте.
    fn wants(&self, place: i64) -> bool {
        let mut known = self.kept.iter().filter(|own| own.is_possible());
        let is_near = if place == self.start {
            known.any(|own| own.place == place)
        } else {
            known.any(|own| (own.place - place).abs() < self.spacing)
        };
        self.room > 0 && place >= self.clean_from && !is_near
    }

    /// Память под снимок перед отсчётом `place`. `None` — снимок здесь не нужен.
    pub(super) fn claim(
        &mut self,
        card: &Card,
        state: &Buffer,
        place: i64,
        meter: &GraphMeter,
    ) -> Option<Buffer> {
        if !self.wants(place) {
            return None;
        }
        self.kept.retain(Snapshot::is_possible);
        if self.spare.is_none() && self.kept.len() >= self.room {
            self.spare = self.evict();
        }
        if self.spare.is_none() && self.kept.len() < self.room {
            match card.gpu.create_storage(Purpose::Sound, state.size()) {
                Ok(buffer) => self.spare = Some(buffer),
                Err(_) => {
                    // Памяти нет. Звуку это не мешает: граф просто прогревается каждый раз заново.
                    self.room = 0;
                    meter.snapshot_refused();
                }
            }
        }
        self.spare.take()
    }

    /// Забывает самый давний снимок, кроме места пуска, и отдаёт его память. Того, что ещё не уехал, не трогают: он лёг бы
    /// поверх нового. А если с него сейчас начинает ход, память останется ему.
    fn evict(&mut self) -> Option<Buffer> {
        let others = self.kept.iter().enumerate();
        let others = others.filter(|(_, own)| own.place != self.start && own.is_there());
        let (oldest, _) = others.min_by_key(|(_, own)| own.used)?;
        Rc::try_unwrap(self.kept.swap_remove(oldest).buffer).ok()
    }

    /// Блок не погрузили: память пригодится в другой раз.
    pub(super) fn give_back(&mut self, buffer: Buffer) {
        self.spare = Some(buffer);
    }

    /// Снимок едет этим рейсом.
    pub(super) fn keep(
        &mut self,
        place: i64,
        buffer: Buffer,
        voyage: Rc<Voyage>,
        delivery: Delivery,
    ) {
        self.uses += 1;
        self.kept.push(Snapshot {
            place,
            buffer: Rc::new(buffer),
            voyage,
            delivery,
            used: self.uses,
        });
    }
}
