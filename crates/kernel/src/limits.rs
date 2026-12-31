//! Пределы ядра. Умолчаний здесь нет: их хранит владелец настроек, ядро получает готовые числа.
use std::{
    num::{NonZeroU32, NonZeroU64, NonZeroUsize},
    time::Duration,
};

#[derive(Clone, Debug)]
pub struct HubLimits {
    pub clients: ClientLimits,
    pub events: EventLimits,
    pub questions: QuestionLimits,
    pub operations: OperationLimits,
    pub jobs: QueueLimits,
    pub leases: LeaseLimits,
}

/// Пределы сессии: то, что касается документа, а не самих клиентов.
#[derive(Clone, Copy, Debug)]
pub struct SessionLimits {
    /// Сколько раз готовить одну правку, если документ каждый раз уходит вперёд. Дальше — честное «занято».
    pub attempts: NonZeroU32,
    /// О скольких спорных частях рассказать со значениями. Остальные только посчитаны.
    pub conflicts_told: usize,
    /// Сколько объектов назвать у каждой правки в списке истории. Остальные только посчитаны.
    pub objects_told: usize,
    /// Сколько просьб одного клиента ждут ответов служб.
    pub awaited_per_client: usize,
    /// Сколько общих дел доделывает тот, кто только что правил. Остальное достаётся сторожу или следующему.
    pub chores_at_once: usize,
    pub commands_in_edit: u32,
    /// Рабочих веток у проекта, кроме главной. Больше, чем их прочтут из файла (`MOST_VARIANTS`), не заведут и с большим числом.
    pub variants: usize,
    /// Его и [`Self::requests_at_once`] ядро лишь называет клиенту, а следит за ними адаптер канала.
    pub largest_message_bytes: u64,
    /// Сколько байтов аренды уходит одним ответом. Следит за этим само ядро.
    pub largest_piece_bytes: NonZeroU64,
    pub requests_at_once: u32,
}

#[derive(Clone, Debug)]
pub struct ClientLimits {
    /// Сколько чужих клиентов подключено сразу. Ноль — внешний вход закрыт.
    pub guests: usize,
    /// Сколько ушедших одного коннектора ядро помнит, чтобы они могли вернуться на своё место. Чужие подключения
    /// их не вытесняют. Те, чьи работы доделываются, сюда не входят: их держит предел очереди.
    pub remembered: usize,
    /// Отсчёт идёт с ухода, а если работы ещё доделывались — с конца последней.
    pub remembered_for: Duration,
    /// Незаконченных жестов у одного клиента.
    pub gestures: usize,
    /// Разных отказов в памяти на клиента: их видит владелец.
    pub refusals: usize,
    /// Сколько молчать о таком же отказе, чтобы настойчивый клиент не засыпал владельца.
    pub same_refusal_after: Duration,
}

/// Пределы здесь — в весе, а не в штуках: событие весит единицу и ещё по единице на каждый названный в нём
/// объект. Правка десяти тысяч клипов занимает память как десять тысяч мелких событий.
#[derive(Clone, Debug)]
pub struct EventLimits {
    /// Сколько непрочитанного ждёт одного клиента.
    pub waiting: NonZeroUsize,
    /// Сколько важного хранится для тех, кто вернулся после обрыва.
    pub kept: usize,
}

#[derive(Clone, Debug)]
pub struct QuestionLimits {
    /// Вопросов владельцу от одного клиента.
    pub waiting: usize,
    /// Молчание дольше этого — запрет.
    pub answer_within: Duration,
    /// Сколько действует ответ «один раз», если им ещё не воспользовались, и ответ «нет».
    pub answer_kept: Duration,
}

#[derive(Clone, Debug)]
pub struct OperationLimits {
    /// Ответов в памяти на клиента, в том же весе, что и события. Последний ответ хранится, сколько бы ни весил.
    pub answers: usize,
    pub kept_for: Duration,
    /// Сколько ключей помнить после того, как сам ответ выброшен. По ним ядро отличает поздний повтор от
    /// новой операции, поэтому число берут с большим запасом: ключ занимает десятки байт.
    pub forgotten: usize,
}

#[derive(Clone, Debug)]
pub struct QueueLimits {
    /// Заказов в очереди от одного коннектора, сколько бы раз он ни переподключался. У окон владельца предел один
    /// на всех.
    pub waiting_per_connector: usize,
    /// Работ в одном заказе. Место в очереди заказ занимает одно, поэтому предел у его длины свой.
    pub jobs_in_series: usize,
    /// Работ в очереди от самого ядра.
    pub waiting_from_kernel: usize,
    /// Сколько кончившихся заказов помнить. Заказ из нескольких работ помнят целиком.
    pub finished_kept: usize,
    /// После стольких срочных работ подряд очередь фоновой.
    pub background_turn: NonZeroU32,
    /// Как часто рассказывать о доле одной работы.
    pub progress_every: Duration,
}

#[derive(Clone, Debug)]
pub struct LeaseLimits {
    /// Считаются и те, что отобраны, но ещё не забраны службой: память занята.
    pub per_client: usize,
    pub bytes_per_client: u64,
    /// Сколько памяти держат все вместе.
    pub bytes_in_all: u64,
    pub longest: Duration,
}
