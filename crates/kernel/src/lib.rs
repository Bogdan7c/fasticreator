//! Ядро: сессия одного проекта и всё, что в ней общее у клиентов — кто подключён, что ему можно, что произошло, что
//! считается и что отдано на время.
//!
//! Документ вместе с клиентами держит [`Session`]. Внутри у неё [`Hub`] — то же ядро, но без документа, — и редактор
//! документа, под одним коротким замком. Клиент получает [`Link`] и называет его в каждом обращении; права, очереди и аренды
//! привязаны к нему, а не к словам клиента.
//!
//! Порядок одной правки:
//!
//! 1. под замком: [`Hub::recall`] — не повтор ли это, [`Hub::authorize`] — можно ли;
//! 2. без замка: правка готовится на снимке документа;
//! 3. снова под замком: [`Hub::recall`] и [`Hub::confirm`] ещё раз, подмена документа, [`Hub::publish`] и
//!    [`Hub::remember`].
#![forbid(unsafe_code)]

mod accounts;
mod bell;
mod clients;
mod description;
mod detail;
mod events;
mod hub;
mod jobs;
mod leases;
mod limits;
mod operations;
mod owner;
pub mod reasons;
mod record;
mod rights;
mod session;
mod time;

pub use bell::{Ear, Waker};
pub use clients::{Arrival, Connected, Link, Standing, Welcomed};
pub use description::description_text;
pub use detail::ToldRefusal;
pub use events::{Batch, Cause, News};
pub use hub::{Cleanup, Hub, Snapshot, Subscribed};
pub use jobs::{
    AS_NEW, Ending, Errand, InSeries, JobOrder, JobRun, JobSeries, Moving, NotPublished, Outcome,
    Over, Overdue, OwnJob, Pulse, REPLACED, Report, ResultIs, SPARED, SeriesLook, Settled,
    StopFlag, Taken, Unawaited, WhenClientLeaves, target_among,
};
pub use leases::{Offer, Reserved};
pub use limits::{
    ClientLimits, EventLimits, HubLimits, LeaseLimits, OperationLimits, QuestionLimits,
    QueueLimits, SessionLimits,
};
pub use operations::{BasedOn, Fingerprint, Kept, Operation, Recall, Reply};
pub use owner::{Answer, OwnerDecisions, consult};
pub use record::operation_number;
pub use rights::{
    Because, Charter, Deed, DiskFiles, Files, FolderProblem, Need, Origin, PathProblem, Permit,
    RealPath, Rights, Ruling, Verdict, Warrant, names_a_place,
};
pub use session::{
    Acted, Actions, AllowedFile, Asked, AutosaveStart, Everywhere, Finished, Frame, Frozen, Host,
    InputsNow, JobEdit, JobEnd, Joined, KeptInHistory, Learned, LentBytes, LockCost, MayLose,
    Moment, NoEdits, NotMade, NothingHere, Once, OnceKey, Opened, Package, Parting, Past, Piece,
    PlacedOrder, Placing, Ports, Prepared, ProjectSave, ProjectTurn, Reading, ReadingAsked,
    Readings, Refused, Remembered, Requester, Resources, Session, Settings, Supply, View, Wanted,
    WeakHost, WhileInHand, Whole, WorkVersion, is_under_lock, own_actions,
};
pub use time::{Clock, Now, SystemClock};
