//! Кадры, звук и буферы на время.
use super::Hub;
use crate::{clients::Link, leases::Offer, reasons, record, rights::Need, time::Now};
use protocol::{Delivery, Lease, Refusal, RefusalCode, ResourceId};

impl Hub {
    /// Какими путями этому клиенту можно отдать ресурс.
    pub fn deliveries(&self, link: Link) -> Result<Vec<Delivery>, Refusal> {
        Ok(self.clients.here(link)?.deliveries.clone())
    }

    /// Отдаёт ресурс в аренду. Вернётся он ровно один раз, через [`Cleanup`](crate::Cleanup): сам клиент его
    /// отпустит, выйдет срок, отзовут право или оборвётся связь.
    pub fn lend(
        &mut self,
        link: Link,
        need: &Need,
        offer: Offer,
        now: Now,
    ) -> Result<Lease, Refusal> {
        let moment = self.advance(now);
        let client = self.clients.here(link)?;
        if !client.deliveries.contains(&offer.delivery) {
            return Err(Refusal::new(RefusalCode::Unavailable).because(reasons::LEASE_DELIVERY));
        }
        // Место раньше права: иначе отказ «занято» истратил бы и байты, и разрешение «один раз».
        self.leases
            .has_room(link.client, &offer, &self.limits.leases)?;
        let need = need.clone().sending(offer.cost.bytes);
        let permit = self.authorize(link, &need, now)?;
        let bytes = offer.cost.bytes;
        let longest = self.limits.leases.longest;
        let lease = self.leases.add(offer, permit, moment.running, longest);
        record::leased(link.client, lease.id, bytes);
        Ok(lease)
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
