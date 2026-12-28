//! Приветствие: кто пришёл и пускают ли его. Одно на все каналы.
use crate::{
    book::{Proof, Seat, Way},
    door::Shared,
    pass::{Origin, SecretPrint},
    pipe::{Arrived, Ended, Incoming, too_large},
    turned::Why,
};
use kernel::{Arrival, Joined, Standing, reasons};
use protocol::{ClientKind, ClientMessage, ConnectorId, Knock, Refusal, RefusalCode};

/// Чем доказывают, чьё это подключение.
#[derive(Clone, Debug)]
pub(crate) enum Trust {
    /// Секретом: канал знает лишь, что пришли с этого компьютера.
    Secret { page: Option<Origin> },
    /// За него ручается программа, которая сама дала этот канал.
    Vouched(ConnectorId),
}

/// Не пустили.
pub(crate) enum Unwelcome {
    /// Говорить уже не с кем.
    Gone,
    Refused(Box<Refusal>),
}

pub(crate) struct Greeter<'a> {
    pub door: &'a Shared,
    pub seat: &'a Seat,
    pub way: Way,
    pub trust: &'a Trust,
}

impl Greeter<'_> {
    pub fn greet(&self, incoming: &mut dyn Incoming) -> Result<Joined, Unwelcome> {
        let (connector, first) = match self.trust {
            Trust::Vouched(connector) => {
                self.seat.claims(Proof {
                    connector: connector.clone(),
                    secret: None,
                });
                (connector.clone(), self.hear(incoming)?)
            }
            Trust::Secret { page } => {
                let ClientMessage::Knock(knock) = self.hear(incoming)? else {
                    return Err(self.started_wrong());
                };
                self.check(&knock, page.as_ref())?;
                (knock.connector, self.hear(incoming)?)
            }
        };
        let ClientMessage::Hello(greeting) = first else {
            return Err(self.started_wrong());
        };
        let arrival = Arrival {
            greeting,
            standing: Standing::Guest(connector.clone()),
            kind: kind_of(self.way),
            deliveries: self.door.deliveries.clone(),
        };
        let joined = self.door.session.connect(arrival).map_err(|refusal| {
            self.turn_away(Why::RefusedByKernel, Some(connector));
            Unwelcome::Refused(Box::new(refusal))
        })?;
        self.seat.is_client(joined.link.client());
        Ok(joined)
    }

    fn hear(&self, incoming: &mut dyn Incoming) -> Result<ClientMessage, Unwelcome> {
        match incoming.receive() {
            Ok(Arrived::Message(message)) => Ok(message),
            Ok(Arrived::Unreadable { refusal, .. }) => {
                self.turn_away(Why::Malformed, None);
                Err(Unwelcome::Refused(refusal))
            }
            Err(Ended::TooLarge { most }) => {
                self.turn_away(Why::Malformed, None);
                Err(refused(too_large(most)))
            }
            Err(Ended::Late) => {
                self.turn_away(Why::Late, None);
                let late = Refusal::new(RefusalCode::Forbidden).because(reasons::GREETING_LATE);
                Err(refused(late))
            }
            Err(Ended::Finished | Ended::Lost) => Err(Unwelcome::Gone),
        }
    }

    fn check(&self, knock: &Knock, page: Option<&Origin>) -> Result<(), Unwelcome> {
        self.seat.claims(Proof {
            connector: knock.connector.clone(),
            secret: Some(SecretPrint::of(&knock.secret)),
        });
        if self.door.is_let_in(|passes| passes.admits(knock, page)) {
            return Ok(());
        }
        let is_known = self.door.passes().has(&knock.connector);
        let known = is_known.then(|| knock.connector.clone());
        self.turn_away(Why::NotAdmitted, known);
        let refusal = Refusal::new(RefusalCode::Forbidden).because(reasons::NOT_ADMITTED);
        Err(refused(refusal))
    }

    fn started_wrong(&self) -> Unwelcome {
        self.turn_away(Why::Malformed, None);
        refused(Refusal::new(RefusalCode::Malformed).because(reasons::GREETING_FIRST))
    }

    fn turn_away(&self, why: Why, connector: Option<ConnectorId>) {
        let page = match self.trust {
            Trust::Secret { page } => page.clone(),
            Trust::Vouched(_) => None,
        };
        self.door.turn_away(why, self.way, page, connector);
    }
}

fn refused(refusal: Refusal) -> Unwelcome {
    Unwelcome::Refused(Box::new(refusal))
}

const fn kind_of(way: Way) -> ClientKind {
    match way {
        Way::Local | Way::Streams => ClientKind::Program,
        Way::Web => ClientKind::Web,
        Way::Inside => ClientKind::Script,
    }
}
