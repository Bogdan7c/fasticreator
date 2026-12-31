//! Аренды: кому, что и до какого срока отдано. Самих кадров здесь нет, их держит тот, кто отдал.
//!
//! Место занимают раньше, чем начинают делать: лишняя просьба не доходит до рисовальщика и микшера. Просивший ушёл, лишился
//! права или открыли другой проект — делать велят перестать, а место занято, пока не перестали.
use crate::{
    clients::Standing,
    limits::LeaseLimits,
    reasons,
    rights::{Permit, Toll},
};
use protocol::{
    ClientId, CopyCost, Delivery, Lease, Refusal, RefusalCode, ResourceId, ResourceShape, Revision,
    VariantId,
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// Что отдают в аренду.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub variant: VariantId,
    pub revision: Revision,
    pub shape: ResourceShape,
    pub delivery: Delivery,
    /// Чего стоит такая доставка. Байты идут в счёт предела, который назначил владелец.
    pub cost: CopyCost,
    pub is_draft: bool,
    /// Отпечаток входов и чего не хватило: [`Lease::inputs`], [`Lease::lacking`].
    pub inputs: String,
    pub lacking: Vec<String>,
    /// Дольше общего предела аренда не продлится, что бы здесь ни стояло.
    pub keep_for: Duration,
}

/// Почему аренда закончилась. Номер причины уходит в журнал.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LeaseEnd {
    Released = 1,
    Expired = 2,
    ClientLeft = 3,
    RightLost = 4,
    /// Открыли другой проект.
    OtherProject = 5,
    /// Ветку, из которой это отдали, убрали.
    VariantGone = 6,
}

/// Место под ресурс, который ещё делают. Его отдают в аренду или возвращают, а брошенное возвращается само, раньше следующего
/// дела ядра: занятым навсегда оно не остаётся.
#[derive(Debug)]
#[must_use = "брошенное место тут же возвращается"]
pub struct Reserved {
    number: u64,
    stop: Arc<AtomicBool>,
    /// Живо, пока живо это место: по нему ядро и узнаёт, что его бросили.
    _keeper: Arc<()>,
}

impl Reserved {
    /// Поднят — результат больше никому не нужен.
    pub fn stop(&self) -> &Arc<AtomicBool> {
        &self.stop
    }
}

/// То же место глазами ядра.
pub(crate) struct Begun {
    pub permit: Permit,
    pub standing: Standing,
    pub bytes: u64,
    /// На какую выдачу записали байты.
    pub toll: Option<Toll>,
    pub ended: Option<LeaseEnd>,
    stop: Arc<AtomicBool>,
    keeper: Weak<()>,
}

impl Begun {
    pub fn new(permit: Permit, standing: Standing, bytes: u64, toll: Option<Toll>) -> Self {
        Self {
            permit,
            standing,
            bytes,
            toll,
            ended: None,
            stop: Arc::default(),
            keeper: Weak::new(),
        }
    }

    fn end(&mut self, why: LeaseEnd) {
        self.stop.store(true, Ordering::Release);
        self.ended.get_or_insert(why);
    }
}

#[derive(Default)]
pub(crate) struct Leases {
    held: BTreeMap<ResourceId, Held>,
    last: u64,
    /// Ресурсы, которые ещё делают.
    begun: BTreeMap<u64, Begun>,
    last_begun: u64,
    /// Закончились, но служба ещё не забрала их и не освободила память.
    returned: Vec<Returned>,
    /// О чём ещё не записано в журнал.
    ended: Vec<(ResourceId, LeaseEnd)>,
}

struct Held {
    client: ClientId,
    offer: Offer,
    permit: Permit,
    until: Duration,
}

struct Returned {
    id: ResourceId,
    client: ClientId,
    bytes: u64,
}

impl Leases {
    /// Всё занятое: кем и сколько байт. Считается и то, что ещё делают, и то, что уже отобрали, но не освободили.
    fn taken(&self) -> impl Iterator<Item = (ClientId, u64)> {
        let held = self.held.values();
        let held = held.map(|held| (held.client, held.offer.cost.bytes));
        let returned = self.returned.iter().map(|gone| (gone.client, gone.bytes));
        let begun = self.begun.values();
        let begun = begun.map(|begun| (begun.permit.client(), begun.bytes));
        held.chain(returned).chain(begun)
    }

    pub fn has_room(
        &self,
        client: ClientId,
        bytes: u64,
        limits: &LeaseLimits,
    ) -> Result<(), Refusal> {
        let (mut count, mut own, mut all) = (0, bytes, bytes);
        for (holder, bytes) in self.taken() {
            all = all.saturating_add(bytes);
            if holder == client {
                count += 1;
                own = own.saturating_add(bytes);
            }
        }
        if count >= limits.per_client {
            return Err(busy(reasons::LEASE_TOO_MANY).with("most", limits.per_client));
        }
        if own > limits.bytes_per_client {
            return Err(busy(reasons::LEASE_TOO_LARGE).with("most", limits.bytes_per_client));
        }
        if all > limits.bytes_in_all {
            return Err(busy(reasons::LEASE_ROOM_TAKEN));
        }
        Ok(())
    }

    /// Номер, который достанется следующему месту.
    pub const fn next_begun(&self) -> u64 {
        self.last_begun + 1
    }

    pub fn begin(&mut self, mut begun: Begun) -> Reserved {
        self.last_begun += 1;
        let keeper = Arc::new(());
        begun.keeper = Arc::downgrade(&keeper);
        let reserved = Reserved {
            number: self.last_begun,
            stop: Arc::clone(&begun.stop),
            _keeper: keeper,
        };
        self.begun.insert(self.last_begun, begun);
        reserved
    }

    /// Места, которые бросили, не отдав и не вернув.
    pub fn take_abandoned(&mut self) -> Vec<Begun> {
        let abandoned = self
            .begun
            .extract_if(.., |_, begun| begun.keeper.strong_count() == 0);
        abandoned.map(|(_, begun)| begun).collect()
    }

    /// Ресурс сделали или бросили: место больше не числится за тем, кто делал.
    pub fn take_begun(&mut self, reserved: Reserved) -> Option<Begun> {
        self.begun.remove(&reserved.number)
    }

    /// Считает дальше с `number`. Зовут до первой аренды.
    pub fn count_from(&mut self, number: u64) {
        self.last = number;
    }

    pub fn add(&mut self, offer: Offer, permit: Permit, now: Duration, longest: Duration) -> Lease {
        self.last += 1;
        let id = ResourceId(self.last);
        let held = Held {
            client: permit.client(),
            until: now.saturating_add(offer.keep_for.min(longest)),
            offer,
            permit,
        };
        let lease = held.view(id, now);
        self.held.insert(id, held);
        lease
    }

    /// Действующая аренда этого клиента.
    pub fn find(
        &self,
        id: ResourceId,
        client: ClientId,
        now: Duration,
    ) -> Result<(Lease, &Permit), Refusal> {
        self.held
            .get(&id)
            .filter(|held| held.client == client && held.until > now)
            .map(|held| (held.view(id, now), &held.permit))
            .ok_or_else(|| over(id))
    }

    pub fn of(&self, client: ClientId, now: Duration) -> Vec<Lease> {
        let own = self.held.iter().filter(|(_, held)| held.client == client);
        own.map(|(id, held)| held.view(*id, now)).collect()
    }

    pub fn release(&mut self, id: ResourceId, client: ClientId) -> Result<(), Refusal> {
        match self.held.get(&id) {
            Some(held) if held.client == client => {
                self.end(id, LeaseEnd::Released);
                Ok(())
            }
            _ => Err(over(id)),
        }
    }

    pub fn end_overdue(&mut self, now: Duration) {
        self.end_where(LeaseEnd::Expired, |_, _, until| until <= now);
    }

    pub fn end_all_of(&mut self, client: ClientId) {
        self.end_where(LeaseEnd::ClientLeft, |holder, _, _| holder == client);
    }

    pub fn end_all(&mut self, why: LeaseEnd) {
        self.end_where(why, |_, _, _| true);
    }

    /// Кончается всё, что отдали из этой ветки, кто бы это ни держал.
    pub fn end_all_from(&mut self, variant: VariantId) {
        let gone = self.held.iter();
        let gone = gone.filter(|(_, held)| held.offer.variant == variant);
        let gone: Vec<ResourceId> = gone.map(|(id, _)| *id).collect();
        for id in gone {
            self.end(id, LeaseEnd::VariantGone);
        }
        // Кадр этой ветки ещё рисуют: рисовать его больше не для кого.
        for begun in self.begun.values_mut() {
            if begun.permit.need.variant == Some(variant) {
                begun.end(LeaseEnd::VariantGone);
            }
        }
    }

    pub fn end_without_right(
        &mut self,
        client: ClientId,
        still_permitted: impl Fn(&Permit) -> bool,
    ) {
        self.end_where(LeaseEnd::RightLost, |holder, permit, _| {
            holder == client && !still_permitted(permit)
        });
    }

    fn end_where(&mut self, why: LeaseEnd, goes: impl Fn(ClientId, &Permit, Duration) -> bool) {
        let gone = self
            .held
            .iter()
            .filter(|(_, held)| goes(held.client, &held.permit, held.until));
        let gone: Vec<ResourceId> = gone.map(|(id, _)| *id).collect();
        for id in gone {
            self.end(id, why);
        }
        // У начатого срока ещё нет: он пойдёт, когда отдадут.
        for begun in self.begun.values_mut() {
            if goes(begun.permit.client(), &begun.permit, Duration::MAX) {
                begun.end(why);
            }
        }
    }

    /// Единственный выход аренды. Запись исчезает из действующих, поэтому второй раз её не вернуть.
    fn end(&mut self, id: ResourceId, why: LeaseEnd) {
        if let Some(held) = self.held.remove(&id) {
            self.returned.push(Returned {
                id,
                client: held.client,
                bytes: held.offer.cost.bytes,
            });
            self.ended.push((id, why));
        }
    }

    pub fn take_returned(&mut self) -> Vec<ResourceId> {
        self.returned.drain(..).map(|gone| gone.id).collect()
    }

    pub fn take_ended(&mut self) -> Vec<(ResourceId, LeaseEnd)> {
        std::mem::take(&mut self.ended)
    }

    pub fn next_deadline(&self) -> Option<Duration> {
        self.held.values().map(|held| held.until).min()
    }
}

impl Held {
    fn view(&self, id: ResourceId, now: Duration) -> Lease {
        let left = self.until.saturating_sub(now).as_millis();
        Lease {
            id,
            variant: self.offer.variant,
            revision: self.offer.revision,
            shape: self.offer.shape.clone(),
            delivery: self.offer.delivery,
            cost: self.offer.cost,
            is_draft: self.offer.is_draft,
            inputs: self.offer.inputs.clone(),
            lacking: self.offer.lacking.clone(),
            expires_in_ms: u64::try_from(left).unwrap_or(u64::MAX),
        }
    }
}

fn busy(reason: &str) -> Refusal {
    Refusal::new(RefusalCode::Busy).because(reason)
}

/// Чужая, закончившаяся и небывалая аренда для клиента одинаковы: чужих номеров ему не подтверждают.
fn over(id: ResourceId) -> Refusal {
    Refusal::new(RefusalCode::NotFound)
        .because(reasons::LEASE_OVER)
        .with("resource", id.0)
}
