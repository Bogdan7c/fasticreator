//! Разрешение дела, которое переживает свой вопрос: служба продолжает по прежней просьбе, не спрашивая заново.
use super::Permit;
use crate::jobs::StopFlag;
use protocol::ClientId;
use std::sync::Arc;

/// Кто просил и на каких правах. Ядро помнит его, пока дело его держит: отобрали право или вышел срок — помечено навсегда, и возвращённое право прежнего дела не
/// оживляет. Копии — одно и то же разрешение.
#[derive(Clone, Debug)]
pub struct Warrant {
    permit: Arc<Permit>,
    void: StopFlag,
}

/// Равны только копии одной и той же просьбы.
impl PartialEq for Warrant {
    fn eq(&self, other: &Self) -> bool {
        self.is_same(other)
    }
}

impl Eq for Warrant {}

impl Warrant {
    pub(crate) fn new(permit: Permit) -> Self {
        Self {
            permit: Arc::new(permit),
            void: StopFlag::default(),
        }
    }

    /// Одно ли это разрешение: от одной и той же просьбы.
    pub fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.permit, &other.permit)
    }

    pub fn client(&self) -> ClientId {
        self.permit.client()
    }

    /// Права под этим делом больше нет: продолжать его некому.
    pub fn is_void(&self) -> bool {
        self.void.is_raised()
    }

    pub(crate) fn permit(&self) -> &Permit {
        &self.permit
    }

    pub(crate) fn void(&self) {
        self.void.raise();
    }

    /// Держит ли его ещё кто-нибудь, кроме самого ядра.
    pub(crate) fn is_held(&self) -> bool {
        Arc::strong_count(&self.permit) > 1
    }
}
