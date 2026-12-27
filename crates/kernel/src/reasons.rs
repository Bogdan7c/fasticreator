//! Постоянные имена причин отказа. Слова для человека подбирает адаптер.

pub const CONNECTION_CLOSED: &str = "connection.closed";
pub const VERSION: &str = "connection.version";
pub const GUESTS_CLOSED: &str = "connection.guests_closed";
pub const TOO_MANY_CLIENTS: &str = "connection.too_many";
pub const OWNER_ONLY: &str = "right.owner_only";
pub const RIGHTS_KNOWN: &str = "right.already_known";

pub const NOT_GRANTED: &str = "right.not_granted";
pub const DENIED: &str = "right.denied";
pub const OTHER_VARIANT: &str = "right.other_variant";
pub const OUTSIDE_FOLDERS: &str = "right.outside_folders";
pub const PLACE_NOT_NAMED: &str = "right.place_not_named";
pub const EXPIRED: &str = "right.expired";
pub const BYTES_SPENT: &str = "right.bytes_spent";
pub const OWNER_SAID_NO: &str = "right.owner_said_no";
pub const OWNER_ASKED: &str = "right.owner_asked";
pub const TOO_MANY_QUESTIONS: &str = "right.too_many_questions";

pub const PATH_NOT_ABSOLUTE: &str = "path.not_absolute";
pub const PATH_BROKEN_LINK: &str = "path.broken_link";
pub const PATH_UNREADABLE: &str = "path.unreadable";

pub const NOT_SUBSCRIBED: &str = "events.not_subscribed";
pub const TOO_MANY_GESTURES: &str = "gesture.too_many";
pub const GESTURE_EXISTS: &str = "gesture.exists";

pub const OPERATION_CHANGED: &str = "operation.changed";
pub const OPERATION_FORGOTTEN: &str = "operation.forgotten";
pub const OPERATION_OF_FORMER_PROJECT: &str = "operation.former_project";

pub const JOB_QUEUE_FULL: &str = "job.queue_full";
pub const JOB_FORGOTTEN: &str = "job.forgotten";
pub const JOB_NOT_CANCELLABLE: &str = "job.not_cancellable";
pub const JOB_IS_OVER: &str = "job.is_over";
pub const JOB_NOT_READY: &str = "job.not_ready";
pub const JOB_WRONG_STATE: &str = "job.wrong_state";
pub const JOB_DEPENDENCY_FAILED: &str = "job.dependency_failed";
pub const JOB_TIME_LIMIT: &str = "job.time_limit";
pub const JOB_MEMORY_LIMIT: &str = "job.memory_limit";
pub const JOB_EXECUTOR_LOST: &str = "job.executor_lost";

pub const LEASE_DELIVERY: &str = "lease.delivery";
pub const LEASE_TOO_MANY: &str = "lease.too_many";
pub const LEASE_TOO_LARGE: &str = "lease.too_large";
pub const LEASE_OVER: &str = "lease.over";
