//! Кадр, звук или буфер на время.
use crate::{Client, Error};
use protocol::{Lease, Place, Request, ServerMessage, Value};
use std::ops::Deref;

/// Взятое на время. Отпущенное значение возвращает его ядру; срок, отзыв права и обрыв связи делают это и без него.
#[must_use = "аренда кончается вместе с этим значением"]
pub struct Leased {
    client: Client,
    lease: Lease,
}

impl Client {
    pub fn lease(&self, resource: &str, input: Value, place: Place) -> Result<Leased, Error> {
        let acquire = Request::Acquire {
            resource: resource.to_owned(),
            input,
            place,
        };
        match self.ask(acquire)? {
            ServerMessage::Lease { lease, .. } => Ok(Leased {
                client: self.clone(),
                lease,
            }),
            _ => Err(Error::Unexpected),
        }
    }
}

impl Deref for Leased {
    type Target = Lease;

    fn deref(&self) -> &Lease {
        &self.lease
    }
}

impl Drop for Leased {
    fn drop(&mut self) {
        let resource = self.lease.id;
        self.client.link.tell(Request::Release { resource });
    }
}
