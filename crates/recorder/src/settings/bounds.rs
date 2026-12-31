//! Пределы чисел в настройках записи: байты и миллисекунды. Те же пределы показывает ручкам окно — второй копии нет.
use std::ops::RangeInclusive;

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;
const GIB: u64 = 1024 * MIB;
const SECOND: u64 = 1000;
const HOUR: u64 = 3600 * SECOND;
const DAY: u64 = 24 * HOUR;

// Пределы защищают от описки, а не выбирают за человека: снизу — наименьшее, при котором запись ещё
// работает, сверху — заведомо больше любой разумной нужды.
pub const RINGS_BYTES: RangeInclusive<u64> = MIB..=4 * GIB;
pub(super) const RECORDS_PER_THREAD: RangeInclusive<u64> = 64..=1 << 20;
pub const PINNED_BYTES: RangeInclusive<u64> = 64 * KIB..=4 * GIB;
/// Один фрагмент; сверху он ещё и не больше всех вместе.
pub const FRAGMENT_BYTES: RangeInclusive<u64> = 16 * KIB..=4 * GIB;
pub const QUOTA_BYTES: RangeInclusive<u64> = 256 * KIB..=1024 * GIB;
/// Файл журнала читают целиком в память, поэтому сверху он ограничен строже остальных.
pub const SEGMENT_BYTES: RangeInclusive<u64> = 64 * KIB..=256 * MIB;
pub const SEGMENT_LENGTH: RangeInclusive<u64> = SECOND..=DAY;
pub(super) const KEEP_FOR: RangeInclusive<u64> = HOUR..=3650 * DAY;
pub(super) const STOP_AFTER: RangeInclusive<u64> = SECOND..=365 * DAY;
pub(super) const QUEUE_BYTES: RangeInclusive<u64> = 32 * KIB..=GIB;
pub(super) const BLOCK_BYTES: RangeInclusive<u64> = 4 * KIB..=16 * MIB;
pub(super) const FLUSH_EVERY: RangeInclusive<u64> = 10..=60 * SECOND;
pub(super) const RETRY_AFTER: RangeInclusive<u64> = 10..=HOUR;
pub const COMPRESSION: RangeInclusive<u64> = 0..=9;
pub const WINDOW: RangeInclusive<u64> = 0..=HOUR;
pub const FRAGMENTS: RangeInclusive<u64> = 1..=1000;
pub const THRESHOLD: RangeInclusive<u64> = 1..=HOUR;
pub const PERCENT: RangeInclusive<u64> = 1..=100;
pub const CAPTURE_BYTES: RangeInclusive<u64> = MIB..=64 * GIB;
pub(super) const EVERY_FRAME: RangeInclusive<u64> = 1..=1 << 20;
pub const CAPTURED_FRAMES: RangeInclusive<u64> = 0..=1000;
/// Меньше восьми точек на картинке не разобрать ничего, а больше стороны текстуры у видеокарт не бывает.
pub const LONGEST_SIDE: RangeInclusive<u64> = 8..=16_384;
pub const NUMBERS_BYTES: RangeInclusive<u64> = KIB..=GIB;
pub const CAPTURED_SOUND: RangeInclusive<u64> = 0..=60 * SECOND;
pub(super) const CAPTURE_WAIT: RangeInclusive<u64> = 100..=HOUR;
pub const PACKAGE_BYTES: RangeInclusive<u64> = MIB..=1024 * GIB;
pub(super) const WAIT_FOR_FILES: RangeInclusive<u64> = 100..=HOUR;
pub(super) const COLLECT_EVERY: RangeInclusive<u64> = 5..=5 * SECOND;
pub(super) const PATIENCE: RangeInclusive<u64> = 0..=60 * SECOND;
