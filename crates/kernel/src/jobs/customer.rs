//! Кто заказывает работы.
use crate::clients::Standing;
use protocol::ClientId;
use std::time::Duration;

/// Заказчик. Пределы и очерёдность считаются на коннектор: номер клиента при каждом подключении новый, и предел
/// на него обходился бы переподключением.
#[derive(Clone, Debug)]
pub(crate) struct Customer {
    pub client: ClientId,
    pub standing: Standing,
}

impl Customer {
    /// Торопить можно то же, что и отменять: свою работу, а владельцу — любую.
    pub fn may_hurry(&self, owner: Option<ClientId>) -> bool {
        self.standing == Standing::Owner || owner == Some(self.client)
    }
}

/// Работы одного клиента, пока ядро его помнит.
#[derive(Default)]
pub(super) struct Load {
    pub unfinished: usize,
    /// Когда закончилась последняя.
    pub last_ended: Duration,
}
