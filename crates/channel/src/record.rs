//! Что дверь пишет в общий журнал: только номера и числа. Ни секрета, ни имён, ни адресов страниц здесь нет и быть не может:
//! запись их не вмещает.
use crate::{book::Way, turned::Why};
use protocol::ClientId;
use trace::{Label, Level, Subsystem, Value};

static OPENED: Label =
    Label::new(Subsystem::Clients, Level::Events, "door.opened").with_values(&["way"]);
static CLOSED: Label =
    Label::new(Subsystem::Clients, Level::Events, "door.closed").with_values(&["way"]);
static TURNED_AWAY: Label =
    Label::new(Subsystem::Clients, Level::Events, "door.turned_away").with_values(&["way", "why"]);
static CAME_IN: Label =
    Label::new(Subsystem::Clients, Level::Events, "door.came_in").with_values(&["way", "client"]);
static ACCEPT_FAILED: Label =
    Label::new(Subsystem::Clients, Level::Events, "door.accept_failed").with_values(&["way"]);

pub(crate) fn opened(way: Way) {
    trace::event(&OPENED).value(way_code(way)).send();
}

pub(crate) fn closed(way: Way) {
    trace::event(&CLOSED).value(way_code(way)).send();
}

pub(crate) fn turned_away(way: Way, why: Why) {
    trace::event(&TURNED_AWAY)
        .value(way_code(way))
        .value(Value::code(why_code(why)))
        .send();
}

pub(crate) fn came_in(way: Way, client: ClientId) {
    trace::event(&CAME_IN)
        .value(way_code(way))
        .value(Value::count(client.0))
        .send();
}

pub(crate) fn accept_failed(way: Way) {
    trace::event(&ACCEPT_FAILED).value(way_code(way)).send();
}

/// Номера в журнале не переставляют: по ним читают прежние записи.
const fn way_code(way: Way) -> Value {
    Value::code(match way {
        Way::Local => 1,
        Way::Streams => 2,
        Way::Web => 3,
        Way::Inside => 4,
    })
}

const fn why_code(why: Why) -> i64 {
    match why {
        Why::NotAdmitted => 1,
        Why::ForeignPage => 2,
        Why::ForeignHost => 3,
        Why::NotOurs => 4,
        Why::Late => 5,
        Why::Malformed => 6,
        Why::Crowded => 7,
        Why::ForeignUser => 8,
        Why::RefusedByKernel => 9,
    }
}
