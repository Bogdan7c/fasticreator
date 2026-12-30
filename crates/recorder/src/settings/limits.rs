//! Разумные пределы настроек. Файл настроек правят руками, поэтому числу из него не верят: неразумное
//! подтягивается к ближайшему пределу, и об этом сказано.
use super::{Settings, milliseconds_of};
use std::{ops::RangeInclusive, time::Duration};

/// Настройка, которую пришлось поправить. Размеры — в байтах, длительности — в миллисекундах.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Correction {
    /// Путь поля, как в файле: `disk.quota_bytes`.
    pub setting: &'static str,
    pub asked: u64,
    pub used: u64,
}

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;
const GIB: u64 = 1024 * MIB;
const SECOND: u64 = 1000;
const HOUR: u64 = 3600 * SECOND;
const DAY: u64 = 24 * HOUR;

// Пределы защищают от описки, а не выбирают за человека: снизу — наименьшее, при котором запись ещё
// работает, сверху — заведомо больше любой разумной нужды.
const RINGS_BYTES: RangeInclusive<u64> = MIB..=4 * GIB;
const RECORDS_PER_THREAD: RangeInclusive<u64> = 64..=1 << 20;
const PINNED_BYTES: RangeInclusive<u64> = 64 * KIB..=4 * GIB;
const LEAST_FRAGMENT: u64 = 16 * KIB;
const QUOTA_BYTES: RangeInclusive<u64> = 256 * KIB..=1024 * GIB;
/// Файл журнала читают целиком в память, поэтому сверху он ограничен строже остальных.
const SEGMENT_BYTES: RangeInclusive<u64> = 64 * KIB..=256 * MIB;
const SEGMENT_LENGTH: RangeInclusive<u64> = SECOND..=DAY;
const KEEP_FOR: RangeInclusive<u64> = HOUR..=3650 * DAY;
const STOP_AFTER: RangeInclusive<u64> = SECOND..=365 * DAY;
const QUEUE_BYTES: RangeInclusive<u64> = 32 * KIB..=GIB;
const BLOCK_BYTES: RangeInclusive<u64> = 4 * KIB..=16 * MIB;
const FLUSH_EVERY: RangeInclusive<u64> = 10..=60 * SECOND;
const RETRY_AFTER: RangeInclusive<u64> = 10..=HOUR;
const COMPRESSION: RangeInclusive<u64> = 0..=9;
const WINDOW: RangeInclusive<u64> = 0..=HOUR;
const FRAGMENTS: RangeInclusive<u64> = 1..=1000;
const THRESHOLD: RangeInclusive<u64> = 1..=HOUR;
const PERCENT: RangeInclusive<u64> = 1..=100;
const CAPTURE_BYTES: RangeInclusive<u64> = MIB..=64 * GIB;
const EVERY_FRAME: RangeInclusive<u64> = 1..=1 << 20;
const CAPTURED_FRAMES: RangeInclusive<u64> = 0..=1000;
/// Меньше восьми точек на картинке не разобрать ничего, а больше стороны текстуры у видеокарт не бывает.
const LONGEST_SIDE: RangeInclusive<u64> = 8..=16_384;
const NUMBERS_BYTES: RangeInclusive<u64> = KIB..=GIB;
const CAPTURED_SOUND: RangeInclusive<u64> = 0..=60 * SECOND;
const CAPTURE_WAIT: RangeInclusive<u64> = 100..=HOUR;
const PACKAGE_BYTES: RangeInclusive<u64> = MIB..=1024 * GIB;
const COLLECT_EVERY: RangeInclusive<u64> = 5..=5 * SECOND;
const PATIENCE: RangeInclusive<u64> = 0..=60 * SECOND;

/// Во сколько раз файл журнала меньше квоты самое меньшее: квота освобождается целыми файлами.
const SEGMENTS_IN_QUOTA: u64 = 4;

#[derive(Default)]
struct Judge(Vec<Correction>);

/// Число настройки, каким бы типом оно ни хранилось.
trait Amount: Copy {
    fn amount(self) -> u64;
    fn from_amount(amount: u64) -> Self;
}

impl Amount for u64 {
    fn amount(self) -> u64 {
        self
    }

    fn from_amount(amount: u64) -> Self {
        amount
    }
}

impl Amount for u32 {
    fn amount(self) -> u64 {
        self.into()
    }

    fn from_amount(amount: u64) -> Self {
        // Верхние пределы всех полей этого типа помещаются в него.
        Self::try_from(amount).unwrap_or(Self::MAX)
    }
}

impl Amount for Duration {
    fn amount(self) -> u64 {
        milliseconds_of(self)
    }

    fn from_amount(amount: u64) -> Self {
        Self::from_millis(amount)
    }
}

impl Judge {
    fn clamp(
        &mut self,
        setting: &'static str,
        value: &mut impl Amount,
        range: RangeInclusive<u64>,
    ) {
        let asked = value.amount();
        let used = asked.clamp(*range.start(), *range.end());
        if used != asked {
            *value = Amount::from_amount(used);
            self.0.push(Correction {
                setting,
                asked,
                used,
            });
        }
    }

    fn clamp_if_any(
        &mut self,
        setting: &'static str,
        value: &mut Option<Duration>,
        range: RangeInclusive<u64>,
    ) {
        if let Some(value) = value {
            self.clamp(setting, value, range);
        }
    }
}

impl Settings {
    /// Те же настройки в разумных пределах и список поправок.
    #[must_use]
    pub fn checked(mut self) -> (Self, Vec<Correction>) {
        let mut judge = Judge::default();
        let memory = &mut self.memory;
        judge.clamp("memory.rings_bytes", &mut memory.rings_bytes, RINGS_BYTES);
        judge.clamp(
            "memory.records_per_thread",
            &mut memory.records_per_thread,
            RECORDS_PER_THREAD.min_end(memory.rings_bytes / super::Memory::BYTES_PER_RECORD / 2),
        );
        judge.clamp(
            "memory.pinned_bytes",
            &mut memory.pinned_bytes,
            PINNED_BYTES,
        );
        judge.clamp(
            "memory.fragment_bytes",
            &mut memory.fragment_bytes,
            LEAST_FRAGMENT..=memory.pinned_bytes,
        );

        let disk = &mut self.disk;
        judge.clamp("disk.quota_bytes", &mut disk.quota_bytes, QUOTA_BYTES);
        judge.clamp(
            "disk.segment_bytes",
            &mut disk.segment_bytes,
            SEGMENT_BYTES.min_end(disk.quota_bytes / SEGMENTS_IN_QUOTA),
        );
        judge.clamp("disk.segment_ms", &mut disk.segment_length, SEGMENT_LENGTH);
        judge.clamp_if_any("disk.keep_ms", &mut disk.keep_for, KEEP_FOR);
        judge.clamp_if_any("disk.stop_after_ms", &mut disk.stop_after, STOP_AFTER);
        judge.clamp("disk.compression", &mut disk.compression, COMPRESSION);
        judge.clamp("disk.queue_bytes", &mut disk.queue_bytes, QUEUE_BYTES);
        judge.clamp(
            "disk.block_bytes",
            &mut disk.block_bytes,
            // Блок ложится в файл и в очередь целиком, поэтому обязан помещаться в них с запасом.
            BLOCK_BYTES.min_end(disk.segment_bytes.min(disk.queue_bytes) / 4),
        );
        judge.clamp("disk.flush_ms", &mut disk.flush_every, FLUSH_EVERY);
        judge.clamp("disk.retry_ms", &mut disk.retry_after, RETRY_AFTER);

        let triggers = &mut self.triggers;
        judge.clamp("triggers.before_ms", &mut triggers.before, WINDOW);
        judge.clamp("triggers.after_ms", &mut triggers.after, WINDOW);
        judge.clamp("triggers.pause_ms", &mut triggers.pause, WINDOW);
        judge.clamp(
            "triggers.most_fragments",
            &mut triggers.most_fragments,
            FRAGMENTS,
        );
        judge.clamp(
            "triggers.long_frame.over_ms",
            &mut triggers.long_frame.over,
            THRESHOLD,
        );
        judge.clamp(
            "triggers.desynchronization.over_ms",
            &mut triggers.desynchronization.over,
            THRESHOLD,
        );
        judge.clamp(
            "triggers.memory_shortage.over_percent",
            &mut triggers.memory_shortage.over_percent,
            PERCENT,
        );

        let captures = &mut self.captures;
        judge.clamp(
            "captures.every_frame",
            &mut captures.every_frame,
            EVERY_FRAME,
        );
        for (setting, frames) in [
            ("captures.before_frames", &mut captures.before_frames),
            ("captures.after_frames", &mut captures.after_frames),
        ] {
            judge.clamp(setting, frames, CAPTURED_FRAMES);
        }
        judge.clamp(
            "captures.longest_side",
            &mut captures.longest_side,
            LONGEST_SIDE,
        );
        judge.clamp(
            "captures.numbers_bytes",
            &mut captures.numbers_bytes,
            NUMBERS_BYTES,
        );
        for (setting, length) in [
            ("captures.sound_before_ms", &mut captures.sound_before),
            ("captures.sound_after_ms", &mut captures.sound_after),
        ] {
            judge.clamp(setting, length, CAPTURED_SOUND);
        }
        judge.clamp("captures.wait_ms", &mut captures.wait, CAPTURE_WAIT);
        judge.clamp(
            "captures.memory_bytes",
            &mut captures.memory_bytes,
            CAPTURE_BYTES,
        );

        let package = &mut self.package;
        judge.clamp(
            "package.limit_bytes",
            &mut package.limit_bytes,
            PACKAGE_BYTES,
        );
        judge.clamp("package.compression", &mut package.compression, COMPRESSION);

        let pace = &mut self.pace;
        judge.clamp("pace.collect_ms", &mut pace.collect_every, COLLECT_EVERY);
        judge.clamp(
            "pace.wait_for_writers_ms",
            &mut pace.wait_for_writers,
            PATIENCE,
        );
        judge.clamp("pace.close_ms", &mut pace.close_within, PATIENCE);
        (self, judge.0)
    }
}

trait NarrowedEnd {
    /// Тот же диапазон, но не выше `end`. Пустым не становится: нижний край сильнее.
    fn min_end(self, end: u64) -> Self;
}

impl NarrowedEnd for RangeInclusive<u64> {
    fn min_end(self, end: u64) -> Self {
        let (start, own_end) = self.into_inner();
        start..=own_end.min(end).max(start)
    }
}
