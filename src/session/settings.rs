//! Сколько чего ядро держит для своих клиентов: раздел `[clients]` файла настроек. Своих полей в окне нет: обычному человеку
//! хватает умолчаний, а числа эти становятся важны, когда к редактору подключают много программ сразу.
use super::{
    window::WindowPace,
    works::{AtOnce, Patience, Silence, Staff},
};
use crate::engine::ports::{ServingLimits, diagnostics::TellingLimits};
use kernel::{
    ClientLimits, EventLimits, HubLimits, LeaseLimits, OperationLimits, QuestionLimits,
    QueueLimits, SessionLimits,
};
use serde::{Deserialize, Serialize};
use std::{
    num::{NonZeroU32, NonZeroU64, NonZeroUsize},
    time::Duration,
};

const KILOBYTE: u64 = 1 << 10;
const MEGABYTE: u64 = 1 << 20;
/// Столько места в сообщении оставляют под одну запись журнала. Не настройка: обычная запись вчетверо короче.
const ROW_BYTES: u64 = KILOBYTE;

/// Описывает раздел один раз: имя, пределы и умолчание стоят рядом, и разойтись им негде.
macro_rules! limits {
    ($($(#[$told:meta])* $name:ident: $range:expr, $usual:expr;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct ClientSettings {
            $($(#[$told])* pub $name: u32,)*
        }

        impl Default for ClientSettings {
            fn default() -> Self {
                Self { $($name: $usual,)* }
            }
        }

        impl ClientSettings {
            /// Числа за краем из файла встают на край.
            fn within_reason(self) -> Self {
                Self { $($name: self.$name.clamp(*$range.start(), *$range.end()),)* }
            }
        }
    };
}

limits! {
    /// Сколько чужих клиентов подключено сразу.
    guests: (0..=256), 8;
    /// Сколько ушедших одного коннектора помнить, чтобы они вернулись на своё место.
    remembered: (0..=256), 4;
    /// Сколько их помнить.
    remembered_seconds: (0..=86_400), 600;
    /// Незаконченных жестов у одного клиента.
    gestures: (1..=64), 4;
    /// Разных отказов в памяти на клиента.
    refusals_kept: (1..=10_000), 32;
    /// Сколько молчать о таком же отказе.
    same_refusal_seconds: (0..=3_600), 10;
    /// Сколько непрочитанного ждёт одного клиента. Правка весит столько, сколько объектов задела.
    events_waiting: (64..=10_000_000), 20_000;
    /// Сколько важного хранить для тех, кто вернётся после обрыва.
    events_kept: (0..=10_000_000), 20_000;
    /// Вопросов владельцу от одного клиента.
    questions: (1..=1_000), 8;
    /// Молчание владельца дольше этого — запрет.
    answer_seconds: (5..=86_400), 120;
    /// Сколько ждёт своего дела ответ «один раз».
    consent_seconds: (5..=86_400), 300;
    /// Сколько прежних ответов помнить на клиента, чтобы повтор не сделал дело второй раз.
    answers_kept: (16..=10_000_000), 20_000;
    /// Сколько времени их помнить.
    answers_kept_seconds: (10..=604_800), 3_600;
    /// Сколько ключей помнить после того, как сам ответ забыт. Ключ занимает десятки байт.
    keys_kept: (1_000..=10_000_000), 100_000;
    /// Заказов в очереди от одного коннектора.
    jobs_waiting: (1..=100_000), 64;
    /// Работ в одном заказе: сколько файлов ввозят или роликов выводят одной просьбой. Место в очереди заказ занимает одно.
    jobs_in_series: (1..=1_000_000), 10_000;
    /// Работ в очереди от самой программы.
    own_jobs_waiting: (1..=1_000_000), 4_096;
    /// Законченных заказов в памяти. Заказ из нескольких работ помнят целиком.
    jobs_kept: (1..=100_000), 256;
    /// После стольких срочных работ подряд очередь фоновой.
    background_turn: (1..=1_000), 4;
    /// Как часто рассказывать о доле одной работы.
    progress_milliseconds: (0..=60_000), 100;
    /// Сколько файлов службы читают и проверяют разом.
    files_at_once: (1..=64), 1;
    /// Сколько скачиваний идёт разом.
    downloads_at_once: (1..=64), 3;
    /// Сколько сведений и разборов звука идёт разом. Каждое само занимает несколько ядер процессора.
    sounds_at_once: (1..=64), 1;
    /// Сколько работ разом кормят нейросети. Сами сети считаются по очереди.
    networks_at_once: (1..=64), 1;
    /// Сколько помощников в отдельных процессах работают разом.
    helpers_at_once: (1..=64), 1;
    /// Сколько секунд работа с файлом может не подавать признаков жизни: ни доли, ни шага, ни вопроса от FFmpeg. Замолчала дольше — её остановят, а
    /// долгой это не мешает.
    files_silent_seconds: (1..=86_400), 30;
    /// То же у скачивания. Ожидание сервера сюда не входит: у сети сроки свои.
    downloads_silent_seconds: (1..=86_400), 90;
    /// То же у сведения и разбора звука.
    sounds_silent_seconds: (1..=86_400), 60;
    /// То же у нейросетей: первый запуск сети бывает долгим.
    networks_silent_seconds: (1..=86_400), 120;
    /// То же у помощников.
    helpers_silent_seconds: (1..=86_400), 60;
    /// То же у всего, что готовят впрок. Пока оно уступает показу, молчать ему можно сколько угодно.
    ahead_silent_seconds: (1..=86_400), 60;
    /// Сколько секунд ждать работу, которой велели остановиться. Дольше не останавливается зависший диск: её кончают без него.
    stuck_seconds: (1..=3_600), 10;
    /// Скольких зависших разом заменять новыми потоками. Каждый держит память, пока диск не отзовётся.
    stuck_replaced: (0..=64), 4;
    /// Кадров, звуков и буферов у одного клиента сразу.
    leases: (1..=10_000), 16;
    /// Сколько памяти они занимают вместе.
    lease_megabytes: (1..=65_536), 512;
    /// Сколько памяти занимают отданные кадры, звуки и буферы всех клиентов вместе.
    all_leases_megabytes: (1..=65_536), 1_024;
    /// Дольше этого ничего на время не отдают.
    lease_seconds: (1..=3_600), 30;
    /// Сколько раз готовить одну правку, если документ каждый раз уходит вперёд.
    attempts: (1..=1_000), 16;
    /// О скольких спорных частях рассказать со значениями.
    conflicts_told: (1..=10_000), 32;
    /// Сколько объектов назвать у каждой правки в истории ветки. Остальные только посчитаны.
    objects_told: (1..=1_000), 4;
    /// Сколько просьб одного клиента ждут ответов служб.
    awaited: (1..=10_000), 16;
    /// Сколько общих дел доделывает тот, кто только что правил.
    chores_at_once: (1..=1_000), 8;
    /// Рабочих веток у проекта, кроме главной. Ветка стоит столько, сколько в ней сделали, а память на прошлое у всех одна.
    variants: (1..=1_000), 32;
    /// Команд в одной чужой правке.
    commands_in_edit: (1..=1_000_000), 10_000;
    /// Самое большое сообщение чужого клиента.
    message_megabytes: (1..=1_024), 16;
    /// Сколько байтов кадра или звука уходит одним ответом. Больше половины самого большого сообщения не бывает: в тексте
    /// байты занимают на треть больше.
    piece_kilobytes: (4..=65_536), 1_024;
    /// Длинная сторона картинки, которую отдают другому процессу байтами. Своим клиентам внутри программы кадр отдают
    /// видеопамятью, и предел их не касается.
    picture_side: (16..=8_192), 1_280;
    /// Самый длинный участок звука за одну просьбу.
    sound_seconds: (1..=3_600), 60;
    /// Через сколько после последней просьбы о кадре или звуке закрыть файлы и отдать память.
    engine_rest_seconds: (1..=3_600), 20;
    /// Сколько просьб о кадрах ждут своей очереди, и столько же — о звуке. Лишней сразу отвечают «занято».
    engine_waiting: (1..=1_024), 16;
    /// Сколько законченных экспортов помнить, своих и чужих. Каждый держит проект, каким он был: иначе его не повторить.
    exports_kept: (1..=10_000), 50;
    /// Сколько секунд помощник экспорта может молчать, прежде чем его закроют: за зависшим стоят все остальные видео. Долгому экспорту это не
    /// мешает: пока кадры идут, помощник подаёт голос каждые несколько секунд. Столько же дописавший помощник ждёт от редактора слова,
    /// ставить ли файл на место.
    silent_export_seconds: (10..=86_400), 900;
    /// Записей журнала или происшествий на странице, если программа не сказала сколько.
    story_rows: (1..=10_000), 100;
    /// Больше на одной странице не бывает. Предел и в половине самого большого сообщения: дальше читают следующей страницей.
    story_rows_most: (1..=10_000), 1_000;
    /// Столько последних секунд журнала читают, если время не названо.
    story_seconds: (1..=86_400), 10;
    /// Как часто рассказывать, что в окне выбрали, открыли или пустили другое. Перемены чаще этого складываются в одну новость.
    window_milliseconds: (0..=60_000), 100;
    /// Как часто рассказывать о самом ходе показа, пока он идёт.
    playhead_milliseconds: (16..=60_000), 250;
    /// Просьб одного клиента, которые делаются разом.
    requests_at_once: (1..=1_024), 16;
}

impl ClientSettings {
    /// Пределы того, что ядро держит для каждого клиента.
    pub fn of_clients(&self) -> HubLimits {
        let own = self.within_reason();
        HubLimits {
            clients: ClientLimits {
                guests: count(own.guests),
                remembered: count(own.remembered),
                remembered_for: seconds(own.remembered_seconds),
                gestures: count(own.gestures),
                refusals: count(own.refusals_kept),
                same_refusal_after: seconds(own.same_refusal_seconds),
            },
            events: EventLimits {
                waiting: some(own.events_waiting),
                kept: count(own.events_kept),
            },
            questions: QuestionLimits {
                waiting: count(own.questions),
                answer_within: seconds(own.answer_seconds),
                answer_kept: seconds(own.consent_seconds),
            },
            operations: OperationLimits {
                answers: count(own.answers_kept),
                kept_for: seconds(own.answers_kept_seconds),
                forgotten: count(own.keys_kept),
            },
            jobs: QueueLimits {
                waiting_per_connector: count(own.jobs_waiting),
                waiting_from_kernel: count(own.own_jobs_waiting),
                jobs_in_series: count(own.jobs_in_series),
                finished_kept: count(own.jobs_kept),
                background_turn: at_least_one(own.background_turn),
                progress_every: Duration::from_millis(own.progress_milliseconds.into()),
            },
            leases: LeaseLimits {
                per_client: count(own.leases),
                bytes_per_client: u64::from(own.lease_megabytes) * MEGABYTE,
                bytes_in_all: u64::from(own.all_leases_megabytes) * MEGABYTE,
                longest: seconds(own.lease_seconds),
            },
        }
    }

    /// Сколько движок отдаёт за одну просьбу.
    pub fn of_engine(&self) -> ServingLimits {
        let own = self.within_reason();
        ServingLimits {
            picture_side: at_least_one(own.picture_side),
            sound: seconds(own.sound_seconds),
            rest_after: seconds(own.engine_rest_seconds),
            waiting: some(own.engine_waiting),
        }
    }

    /// Сколько диагностика рассказывает за раз.
    pub fn of_diagnostics(&self) -> TellingLimits {
        let own = self.within_reason();
        let fits = u64::from(own.message_megabytes) * MEGABYTE / 2 / ROW_BYTES;
        let fits = u32::try_from(fits).unwrap_or(u32::MAX);
        TellingLimits {
            rows: some(own.story_rows),
            most_rows: some(own.story_rows_most.min(fits)),
            seconds: at_least_one(own.story_seconds),
        }
    }

    /// Кто работает у служб: сколько потоков каждого рода и сколько ждать зависших.
    pub fn staff(&self) -> Staff {
        let own = self.within_reason();
        Staff {
            at_once: AtOnce {
                files: some(own.files_at_once),
                downloads: some(own.downloads_at_once),
                sounds: some(own.sounds_at_once),
                networks: some(own.networks_at_once),
                helpers: some(own.helpers_at_once),
            },
            silence: Silence {
                files: seconds(own.files_silent_seconds),
                downloads: seconds(own.downloads_silent_seconds),
                sounds: seconds(own.sounds_silent_seconds),
                networks: seconds(own.networks_silent_seconds),
                helpers: seconds(own.helpers_silent_seconds),
                ahead: seconds(own.ahead_silent_seconds),
            },
            patience: Patience {
                wait: seconds(own.stuck_seconds),
                replaced: count(own.stuck_replaced),
            },
        }
    }

    /// Как часто окно рассказывает о себе.
    pub fn of_window(&self) -> WindowPace {
        let own = self.within_reason();
        WindowPace {
            changes: Duration::from_millis(own.window_milliseconds.into()),
            playhead: Duration::from_millis(own.playhead_milliseconds.into()),
        }
    }

    /// Сколько законченных экспортов помнит очередь.
    pub fn exports_kept(&self) -> usize {
        count(self.within_reason().exports_kept)
    }

    /// Дольше этого служба не ждёт экспорт, который молчит.
    pub fn silent_export(&self) -> Duration {
        seconds(self.within_reason().silent_export_seconds)
    }

    /// Пределы того, что касается самого документа.
    pub fn of_session(&self) -> SessionLimits {
        let own = self.within_reason();
        let largest_message = u64::from(own.message_megabytes) * MEGABYTE;
        let piece = u64::from(own.piece_kilobytes) * KILOBYTE;
        SessionLimits {
            attempts: at_least_one(own.attempts),
            conflicts_told: count(own.conflicts_told),
            objects_told: count(own.objects_told),
            awaited_per_client: count(own.awaited),
            chores_at_once: count(own.chores_at_once),
            commands_in_edit: own.commands_in_edit,
            variants: count(own.variants),
            largest_message_bytes: largest_message,
            largest_piece_bytes: NonZeroU64::new(piece.min(largest_message / 2))
                .unwrap_or(NonZeroU64::MIN),
            requests_at_once: own.requests_at_once,
        }
    }
}

fn count(number: u32) -> usize {
    usize::try_from(number).unwrap_or(usize::MAX)
}

fn seconds(number: u32) -> Duration {
    Duration::from_secs(number.into())
}

fn some(number: u32) -> NonZeroUsize {
    NonZeroUsize::new(count(number)).unwrap_or(NonZeroUsize::MIN)
}

fn at_least_one(number: u32) -> NonZeroU32 {
    NonZeroU32::new(number).unwrap_or(NonZeroU32::MIN)
}
