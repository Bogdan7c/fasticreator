//! Кто просил дело, которое служба продолжает сама: на чьём оно праве и кто вправе его прекратить.
use super::underway::Underway;
use kernel::{Requester, Warrant};
use protocol::ClientId;

/// Просивший.
#[derive(Clone, Debug)]
pub enum Asker {
    /// Хозяин окна или сам редактор: его права не отбирают.
    Owner,
    /// Программа: дело продолжают, пока держится разрешение, на котором она просила.
    Program(Warrant),
}

impl Asker {
    /// Кто заказал эту работу. `None` — программа, права которой уже нет: продолжать за неё нечего.
    pub fn of(underway: &Underway<'_>) -> Option<Self> {
        match underway.customer() {
            Some((_, Requester::Program)) => underway.warrant().map(Self::Program),
            Some((_, Requester::Owner)) | None => Some(Self::Owner),
        }
    }

    /// В силе ли ещё просьба.
    pub fn stands(&self) -> bool {
        match self {
            Self::Owner => true,
            Self::Program(warrant) => !warrant.is_void(),
        }
    }

    /// Чья это просьба, когда она от программы.
    pub fn client(&self) -> Option<ClientId> {
        match self {
            Self::Owner => None,
            Self::Program(warrant) => Some(warrant.client()),
        }
    }

    /// На чьём праве продолжать дело этих людей. Есть среди них хозяин — это его дело, и чужие права тут ни при чём: `None`.
    pub fn on_behalf<'a>(all: impl Iterator<Item = &'a Self>) -> Option<Warrant> {
        let mut first = None;
        for own in all {
            match own {
                Self::Owner => return None,
                Self::Program(warrant) => {
                    first.get_or_insert_with(|| warrant.clone());
                }
            }
        }
        first
    }
}

/// Чью просьбу прекращают: своё останавливает просивший, любое — хозяин окна.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// Велел хозяин окна.
    Everyone,
    /// Программа останавливает своё.
    Client(ClientId),
}

impl Whose {
    /// Чью просьбу прекращает тот, кто заказал эту работу.
    pub fn stopped_by(underway: &Underway<'_>) -> Self {
        match underway.customer() {
            Some((client, Requester::Program)) => Self::Client(client),
            Some((_, Requester::Owner)) | None => Self::Everyone,
        }
    }
}
