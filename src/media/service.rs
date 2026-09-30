//! Служба медиасервисов: очередь запросов, её граница и отсев устаревших ответов.
//!
//! Служба — единственное место, где решается, применяется ли ответ:
//! - служебные поля запроса (идентификатор, поколение сессии, версия документа) ставит она,
//!   а не вызывающий код, поэтому устаревшую версию документа принести невозможно;
//! - очередь ограничена, поэтому интерфейс не копит бесконечный долг перед сервисом;
//! - ответ прежнего проекта или прежнего монтажа до интерфейса не доходит.
//!
//! Служба ничего не знает про монтаж: документ ей не принадлежит, она сравнивает только версии.

// Импортируем возможность раздела и таблицу возможностей исполнителя.
use super::capability::{Capability, MediaCapabilities, UnavailableReason};
// Импортируем события, причину отмены и итог работы.
use super::event::{CancelReason, MediaEvent};
// Импортируем контракт исполнителя и часы, по которым он планирует работу.
use super::provider::{MediaClock, MediaProvider};
// Импортируем запрос, его служебные типы и актуальность расчёта.
use super::request::{
    Actuality, DocumentStamp, MediaIntent, MediaRequest, RequestId, SessionGeneration,
};

// Граница очереди: сколько запросов служба держит в работе одновременно.
// Ограничение защищает и интерфейс, и сервис: медленный исполнитель не соберёт бесконечный долг.
pub const IN_FLIGHT_CAPACITY: usize = 32;

// Причина отказа принять запрос.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitError {
    // Очередь заполнена: сначала нужно дождаться или отменить прежние запросы.
    QueueFull {
        // Граница очереди, в которую запрос не поместился.
        limit: usize,
    },
    // Раздел работы недоступен: причина приходит из возможностей исполнителя.
    Unsupported(UnavailableReason),
}

// Причина отказа отменить запрос.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelError {
    // Запроса нет в очереди: он уже завершён, вытеснен или отменён.
    UnknownRequest,
}

// Счётчики работы службы: по ним видно, сколько ответов до интерфейса не дошло и почему.
// Числа нужны проверкам и отчёту о нагрузке (шаг 20), а не интерфейсу.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaStatistics {
    // Сколько запросов сейчас в работе.
    in_flight: usize,
    // Сколько запросов служба приняла за всё время: по этому числу видно объём запрошенной работы.
    submitted: u64,
    // Сколько ответов отброшено как устаревшие: прежний проект или прежний монтаж.
    stale_responses: u64,
    // Сколько ответов отброшено как ненужные: вытесненные, снятые и чужие.
    discarded_responses: u64,
}

// Реализация чтения счётчиков работы службы.
impl MediaStatistics {
    // Отдаём число запросов в работе.
    pub const fn in_flight(&self) -> usize {
        // Возвращаем размер очереди.
        self.in_flight
    }

    // Отдаём число принятых запросов.
    pub const fn submitted(&self) -> u64 {
        // Счётчик растёт на каждом принятом запросе.
        self.submitted
    }

    // Отдаём число отброшенных устаревших ответов.
    pub const fn stale_responses(&self) -> u64 {
        // Возвращаем счётчик устаревших ответов.
        self.stale_responses
    }

    // Отдаём число отброшенных ненужных ответов.
    pub const fn discarded_responses(&self) -> u64 {
        // Возвращаем счётчик ненужных ответов.
        self.discarded_responses
    }
}

// Служба медиасервисов: владелец очереди запросов и актуальности ответов.
pub struct MediaService {
    // Исполнитель: управляемый мок сегодня, настоящий движок при интеграции.
    provider: Box<dyn MediaProvider>,
    // Поколение сессии: растёт, когда проект заменён целиком.
    session: SessionGeneration,
    // Версия документа, которую владелец назвал актуальной.
    document: DocumentStamp,
    // Запросы в работе: по ним проверяется актуальность ответов и граница очереди.
    in_flight: Vec<MediaRequest>,
    // Номер следующего запроса: идентификаторы не повторяются внутри сессии приложения.
    next_number: u64,
    // Буфер дренажа: переиспользуется, чтобы не выделять память на каждый кадр.
    drained: Vec<MediaEvent>,
    // Сколько запросов принято за всё время.
    submitted: u64,
    // Сколько ответов отброшено как устаревшие.
    stale_responses: u64,
    // Сколько ответов отброшено как ненужные.
    discarded_responses: u64,
}

// Реализация службы медиасервисов.
impl MediaService {
    // Открываем службу над готовым исполнителем.
    pub fn new(provider: Box<dyn MediaProvider>) -> Self {
        // Очередь пуста, сессия первая, документ ещё не менялся.
        Self {
            // Исполнитель запросов.
            provider,
            // Первое поколение сессии.
            session: SessionGeneration::FIRST,
            // Начальная версия документа: владелец назовёт настоящую на первом кадре.
            document: DocumentStamp::INITIAL,
            // Пустая очередь запросов.
            in_flight: Vec::new(),
            // Первый запрос получит номер ноль.
            next_number: 0,
            // Пустой буфер дренажа: память под него выделится при первом использовании.
            drained: Vec::new(),
            // Принятых запросов пока нет.
            submitted: 0,
            // Отброшенных ответов пока нет.
            stale_responses: 0,
            // Ненужных ответов пока нет.
            discarded_responses: 0,
        }
    }

    // Отдаём возможности исполнителя: интерфейс показывает по ним доступность функций.
    pub fn capabilities(&self) -> MediaCapabilities {
        // Возможности объявляет исполнитель, а не служба.
        self.provider.capabilities()
    }

    // Называем актуальную версию документа: по ней отсеиваются устаревшие ответы.
    pub fn set_document(&mut self, document: DocumentStamp) {
        // Версия документа нужна только для проверки актуальности ответов.
        self.document = document;
    }

    // Начинаем новое поколение: проект заменён целиком.
    // Прежние расчёты к новому проекту не относятся, поэтому исполнителю отправляется отмена.
    pub fn begin_session(&mut self, now: MediaClock) {
        // Новое поколение: ответы прежнего проекта к новому не относятся.
        self.session = self.session.next();
        // Просим исполнителя прекратить прежнюю работу: подтверждения придут событиями.
        for index in 0..self.in_flight.len() {
            // Забираем идентификатор запроса прежнего проекта.
            let request = self.in_flight[index].id();
            // Отмена с причиной замены: это не отказ пользователя и не вытеснение.
            self.provider
                .cancel(request, CancelReason::SessionReplaced, now);
        }
    }

    // Подаём запрос в очередь и получаем его идентификатор.
    pub fn submit(
        &mut self,
        intent: MediaIntent,
        now: MediaClock,
    ) -> Result<RequestId, SubmitError> {
        // Возможность раздела проверяется до очереди: недоступное не занимает в ней место.
        if let Capability::Unsupported(reason) = self.capabilities().of(intent.feature()) {
            // Отказ называет причину, названную исполнителем.
            return Err(SubmitError::Unsupported(reason));
        }
        // Новый запрос вытесняет прежние, у которых актуален только последний.
        self.retire_replaced(&intent, now);
        // Очередь ограничена: бесконечный долг перед сервисом недопустим.
        if self.in_flight.len() >= IN_FLIGHT_CAPACITY {
            // Называем границу очереди: вызывающий код решает, ждать или отменять.
            return Err(SubmitError::QueueFull {
                limit: IN_FLIGHT_CAPACITY,
            });
        }
        // Служебные поля ставит служба: устаревшую версию документа принести невозможно.
        let request = MediaRequest::new(
            // Идентификатор выдаёт очередь.
            RequestId::of(self.next_number),
            // Поколение текущей сессии.
            self.session,
            // Актуальная версия документа.
            self.document,
            // Намерение вызывающего кода.
            intent,
        );
        // Следующий запрос получит новый номер.
        self.next_number += 1;
        // Запрос уходит исполнителю: вызов не ждёт результата.
        self.provider.submit(&request, now);
        // Запоминаем идентификатор до переноса запроса в очередь.
        let id = request.id();
        // Считаем объём запрошенной работы: по этому числу измеряется нагрузка (шаг 20).
        self.submitted += 1;
        // Запрос остаётся в очереди до закрывающего ответа.
        self.in_flight.push(request);
        // Отдаём вызывающему коду идентификатор для отмены и сопоставления.
        Ok(id)
    }

    // Просим отменить запрос: подтверждение придёт от исполнителя, а не сразу по нажатию.
    pub fn cancel(&mut self, request: RequestId, now: MediaClock) -> Result<(), CancelError> {
        // Отмена по просьбе пользователя отличается от прочих причин только поводом,
        // а подтверждение приходит тем же событием.
        self.cancel_with(request, CancelReason::RequestedByUser, now)
    }

    // Снимаем запрос, который перестал попадать в видимую часть интерфейса.
    //
    // Отдельный метод, а не общий `cancel`: причина отмены разная, и пользователь не должен
    // видеть сообщение об отмене, которую он не просил. Запрос при этом не получает terminal
    // состояния у своего владельца: при обратной прокрутке он будет подан заново.
    pub fn cancel_out_of_view(
        &mut self,
        request: RequestId,
        now: MediaClock,
    ) -> Result<(), CancelError> {
        // Отменяем ту же работу, что и по просьбе пользователя, но с честной причиной.
        self.cancel_with(request, CancelReason::OutOfView, now)
    }

    // Отменяем запрос с названной причиной: причина уходит исполнителю и возвращается обратно.
    fn cancel_with(
        &mut self,
        request: RequestId,
        reason: CancelReason,
        now: MediaClock,
    ) -> Result<(), CancelError> {
        // Отменять можно только запрос, который ещё стоит в очереди.
        if self.position_of(request).is_none() {
            // Называем причину отказа вместо тихого «ничего не произошло».
            return Err(CancelError::UnknownRequest);
        }
        // Просьба об отмене уходит исполнителю вместе с причиной.
        self.provider.cancel(request, reason, now);
        // Запрос остаётся в очереди до подтверждения от исполнителя: отменить и не успеть
        // не одно и то же, а освобождать место до подтверждения значило бы обещать лишнее.
        Ok(())
    }

    // Забираем свежие события и добавляем их в конец переданного списка.
    pub fn pump_into(&mut self, now: MediaClock, out: &mut Vec<MediaEvent>) {
        // Забираем буфер дренажа: так перебор событий не мешает вызовам методов службы.
        let mut drained = core::mem::take(&mut self.drained);
        // Забираем у исполнителя всё, что он успел сделать к этому моменту.
        self.provider.drain(now, &mut drained);
        // Разбираем события по одному: до интерфейса доходит только актуальное.
        for event in drained.drain(..) {
            // Ищем запрос, к которому относится событие.
            let Some(position) = self.position_of(event.request()) else {
                // Ответ на вытесненный, отменённый или чужой запрос применять некуда.
                self.discarded_responses += 1;
                // Такой ответ до интерфейса не доходит.
                continue;
            };
            // Сверяем поколение сессии запроса с текущим.
            if self.in_flight[position].session() != self.session {
                // Ответ прежнего проекта не касается нового документа.
                self.in_flight.remove(position);
                // Считаем ответ устаревшим, а не ненужным: причина в смене проекта.
                self.stale_responses += 1;
                // Такой ответ до интерфейса не доходит.
                continue;
            }
            // Сверяем версию документа у расчётов, которые зависят от монтажа.
            let depends_on_document =
                self.in_flight[position].actuality() == Actuality::SessionAndDocument;
            // Документ успел измениться: изображение проекта на это время уже другое.
            if depends_on_document && self.in_flight[position].document() != self.document {
                // Запрос ждать больше нечего: применяться он не будет.
                self.in_flight.remove(position);
                // Считаем ответ устаревшим: причина в смене монтажа.
                self.stale_responses += 1;
                // Такой ответ до интерфейса не доходит.
                continue;
            }
            // Закрывающее событие убирает запрос из очереди: прогресс оставляет его в работе.
            if event.is_final() {
                // Запрос выполнен, отклонён или отменён.
                self.in_flight.remove(position);
            }
            // Свежий ответ доходит до интерфейса.
            out.push(event);
        }
        // Пустой буфер возвращается службе: следующему кадру не нужна новая память.
        self.drained = drained;
    }

    // Отдаём счётчики работы службы: сколько запросов в работе и сколько ответов отброшено.
    pub const fn statistics(&self) -> MediaStatistics {
        // Собираем снимок счётчиков на текущий момент.
        MediaStatistics {
            // Размер очереди.
            in_flight: self.in_flight.len(),
            // Принятые за всё время запросы.
            submitted: self.submitted,
            // Отброшенные устаревшие ответы.
            stale_responses: self.stale_responses,
            // Отброшенные ненужные ответы.
            discarded_responses: self.discarded_responses,
        }
    }

    // Вытесняем прежние запросы, которые заменяет новый.
    fn retire_replaced(&mut self, intent: &MediaIntent, now: MediaClock) {
        // Идём с конца очереди: удаление не сдвигает ещё не проверенные записи.
        let mut index = self.in_flight.len();
        // Перебираем очередь от последнего запроса к первому.
        while index > 0 {
            // Переходим к предыдущему запросу.
            index -= 1;
            // Прежний запрос вытесняется, только если новый его заменяет.
            if !intent.replaces(self.in_flight[index].intent()) {
                // Остальные запросы продолжают работу.
                continue;
            }
            // Забираем вытесненный запрос из очереди: его ответ больше никому не нужен.
            let replaced = self.in_flight.remove(index);
            // Просим исполнителя прекратить работу над вытесненным запросом.
            self.provider
                .cancel(replaced.id(), CancelReason::Superseded, now);
            // Вытесненный ответ до интерфейса не дойдёт.
            self.discarded_responses += 1;
        }
    }

    // Ищем запрос в очереди по идентификатору.
    // Очередь мала (граница в десятки запросов), поэтому простой перебор дешевле словаря.
    fn position_of(&self, request: RequestId) -> Option<usize> {
        // Возвращаем позицию запроса или отсутствие такого запроса.
        self.in_flight
            .iter()
            .position(|entry| entry.id() == request)
    }
}
