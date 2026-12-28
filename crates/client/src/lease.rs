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

impl Leased {
    /// Все байты ресурса, отданного как `raw` или `encoded`. Приходят они кусками, какие разрешило ядро. Срок вышел или право
    /// отозвали на полпути — отказ `lease.over`: половина картинки ответом не бывает.
    pub fn bytes(&self) -> Result<Vec<u8>, Error> {
        let resource = self.lease.id;
        let mut whole = Vec::new();
        loop {
            let offset = whole.len() as u64;
            let answer = self.client.ask(Request::Fetch { resource, offset })?;
            let ServerMessage::Piece { total, bytes, .. } = answer else {
                return Err(Error::Unexpected);
            };
            if offset == 0 {
                // Обещанному заранее не верят: места берут не больше, чем названо в самой аренде.
                let expected = total.min(self.lease.cost.bytes);
                whole.reserve_exact(usize::try_from(expected).unwrap_or(0));
            }
            whole.extend_from_slice(&bytes);
            if whole.len() as u64 >= total {
                return Ok(whole);
            }
            if bytes.is_empty() {
                return Err(Error::Unexpected);
            }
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
