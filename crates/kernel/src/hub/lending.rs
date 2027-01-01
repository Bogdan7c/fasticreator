//! Кадры, звук и буферы на время.
use super::Hub;
use crate::{
    clients::Link,
    leases::{Begun, LeaseEnd, Offer, Reserved},
    reasons, record,
    rights::{Need, forbidden},
    time::Now,
};
use protocol::{Decision, Delivery, Lease, OperationId, Refusal, RefusalCode, ResourceId};

/// Под этим именем помнят согласие владельца «один раз», пока ресурс делают. Клиенты его не видят.
const RESERVING: &str = "kernel:lease";

impl Hub {
    /// Какими путями этому клиенту можно отдать ресурс.
    pub fn deliveries(&self, link: Link) -> Result<Vec<Delivery>, Refusal> {
        Ok(self.clients.here(link)?.deliveries.clone())
    }

    /// Собеседник ответов больше не услышит: связь с его стороны закрыта. Отдавать ему некуда, поэтому кадры и звук для него
    /// бросают на полпути и новых не начинают. Правки и работы, которые ядро уже взяло, идут своим чередом.
    pub fn stop_delivering(&mut self, link: Link, now: Now) {
        self.advance(now);
        if self.clients.here(link).is_err() {
            return;
        }
        if let Some(client) = self.clients.get_mut(link.client) {
            client.deliveries.clear();
        }
        self.leases.end_all_of(link.client);
        self.settle_up();
    }

    /// Занимает место под ресурс, которого ещё нет: делать его начинают, только когда ясно, что его будет куда отдать. `bytes` —
    /// сколько он займёт самое большее.
    pub fn reserve(
        &mut self,
        link: Link,
        need: &Need,
        bytes: u64,
        now: Now,
    ) -> Result<Reserved, Refusal> {
        self.advance(now);
        let client = self.clients.here(link)?;
        if client.deliveries.is_empty() {
            return Err(no_such_way());
        }
        let standing = client.standing.clone();
        // Место раньше права: иначе отказ «занято» истратил бы и байты, и разрешение «один раз».
        self.leases
            .has_room(link.client, bytes, &self.limits.leases)?;
        let mut need = need.clone().sending(bytes);
        let verdict = self.explain(link, &need, now)?;
        if verdict.decision == Decision::Allow {
            // Ресурс могут и не сделать: тогда согласие «один раз» вернётся к владельцу просьбы.
            let name = format!("{RESERVING}:{}", self.leases.next_begun());
            need.operation = OperationId::new(name).ok();
        }
        let toll = self.accounts.toll(&standing, verdict);
        let permit = self.authorize(link, &need, now)?;
        let begun = Begun::new(permit, standing, bytes, toll);
        Ok(self.leases.begin(begun))
    }

    /// Отдаёт сделанное в аренду на занятое место. Вернётся оно ровно один раз, через [`Cleanup`](crate::Cleanup): сам клиент
    /// его отпустит, выйдет срок, отзовут право или оборвётся связь.
    pub fn lend_reserved(
        &mut self,
        link: Link,
        reserved: Reserved,
        offer: Offer,
        now: Now,
    ) -> Result<Lease, Refusal> {
        let moment = self.advance(now);
        let Some(begun) = self.leases.take_begun(reserved) else {
            return Err(Refusal::new(RefusalCode::NotFound).because(reasons::LEASE_OVER));
        };
        if let Err(refusal) = self.is_awaited(link, &begun, &offer) {
            self.return_room(&begun);
            return Err(refusal);
        }
        self.give_bytes_back(&begun, begun.bytes - offer.cost.bytes);
        if let (Some(client), Some(name)) = (
            self.clients.get_mut(link.client),
            &begun.permit.need.operation,
        ) {
            client.questions.settle(name);
        }
        let bytes = offer.cost.bytes;
        let longest = self.limits.leases.longest;
        let lease = self
            .leases
            .add(offer, begun.permit, moment.running, longest);
        record::leased(link.client, lease.id, bytes);
        Ok(lease)
    }

    /// Ресурса не будет: место, байты и согласие «один раз» возвращаются.
    pub fn give_up(&mut self, reserved: Reserved, now: Now) {
        self.advance(now);
        if let Some(begun) = self.leases.take_begun(reserved) {
            self.return_room(&begun);
        }
    }

    /// То же одним шагом: ресурс уже есть.
    pub fn lend(
        &mut self,
        link: Link,
        need: &Need,
        offer: Offer,
        now: Now,
    ) -> Result<Lease, Refusal> {
        if !self
            .clients
            .here(link)?
            .deliveries
            .contains(&offer.delivery)
        {
            return Err(no_such_way());
        }
        let reserved = self.reserve(link, need, offer.cost.bytes, now)?;
        self.lend_reserved(link, reserved, offer, now)
    }

    /// Ждут ли ещё сделанного и то ли это, что обещали.
    fn is_awaited(&self, link: Link, begun: &Begun, offer: &Offer) -> Result<(), Refusal> {
        let client = self.clients.here(link)?;
        if begun.ended == Some(LeaseEnd::OtherProject) {
            return Err(Refusal::new(RefusalCode::Conflict).because(reasons::PROJECT_REPLACED));
        }
        if let (Some(LeaseEnd::VariantGone), Some(variant)) =
            (begun.ended, begun.permit.need.variant)
        {
            return Err(Refusal::new(RefusalCode::NotFound)
                .because(reasons::VARIANT_NOT_FOUND)
                .with("variant", variant.0));
        }
        self.honours(client, &begun.permit)?;
        // Право забирали, пока ресурс делали: вернувшееся прежней просьбы не оживляет.
        if begun.ended == Some(LeaseEnd::RightLost) {
            return Err(forbidden(&begun.permit.need, reasons::EXPIRED));
        }
        if !client.deliveries.contains(&offer.delivery) {
            return Err(no_such_way());
        }
        if offer.cost.bytes > begun.bytes {
            return Err(Refusal::new(RefusalCode::Failed)
                .because(reasons::LEASE_LARGER_THAN_TOLD)
                .with("told", begun.bytes)
                .with("bytes", offer.cost.bytes));
        }
        Ok(())
    }

    /// Место бросили, не сказав ни слова: упал тот, кто делал.
    pub(super) fn return_abandoned(&mut self) {
        for begun in self.leases.take_abandoned() {
            self.return_room(&begun);
        }
    }

    fn return_room(&mut self, begun: &Begun) {
        self.give_bytes_back(begun, begun.bytes);
        if let (Some(client), Some(name)) = (
            self.clients.get_mut(begun.permit.client()),
            &begun.permit.need.operation,
        ) {
            client.questions.give_back(name);
        }
    }

    fn give_bytes_back(&mut self, begun: &Begun, bytes: u64) {
        if let Some(toll) = &begun.toll {
            self.accounts.give_back(&begun.standing, toll, bytes);
        }
    }

    /// Проверяет аренду перед каждой выдачей байт: срок мог выйти, а право — пропасть.
    pub fn lease(&mut self, link: Link, resource: ResourceId, now: Now) -> Result<Lease, Refusal> {
        let now = self.advance(now);
        let client = self.clients.here(link)?;
        let (lease, permit) = self.leases.find(resource, link.client, now.running)?;
        self.honours(client, permit)?;
        Ok(lease)
    }

    /// Клиент закончил с ресурсом раньше срока. Второй раз вернуть то же нельзя.
    pub fn release(&mut self, link: Link, resource: ResourceId, now: Now) -> Result<(), Refusal> {
        self.advance(now);
        self.clients.here(link)?;
        let released = self.leases.release(resource, link.client);
        self.settle_up();
        released
    }
}

fn no_such_way() -> Refusal {
    Refusal::new(RefusalCode::Unavailable).because(reasons::LEASE_DELIVERY)
}
