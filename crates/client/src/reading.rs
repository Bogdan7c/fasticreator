//! Чтения: что редактор умеет, что можно сейчас, положение дел и сам проект.
use crate::{Client, Error, News, Subscription, link::Basis};
use protocol::{
    Ask, Availability, Capability, DocumentState, EventNumber, Page, PageOf, Place, Read, Request,
    Revision, ServerMessage, SessionId, Situation, Topic, Value,
};
use std::{collections::BTreeMap, time::Duration};

/// Что редактор умеет.
#[derive(Clone, Debug, PartialEq)]
pub struct Capabilities {
    pub list: Vec<Capability>,
    /// Все причины отказа и что они значат.
    pub reasons: BTreeMap<String, String>,
}

impl Client {
    /// Всё, что можно попросить. Меняется список только вместе с редактором: его отпечаток лежит в
    /// [`welcome`](Self::welcome).
    pub fn capabilities(&self) -> Result<Capabilities, Error> {
        match self.ask(Request::Capabilities)? {
            ServerMessage::Capabilities { list, reasons, .. } => Ok(Capabilities { list, reasons }),
            _ => Err(Error::Unexpected),
        }
    }

    /// Что из этого можно сделать прямо сейчас.
    pub fn availability(
        &self,
        ask: Ask,
    ) -> Result<(Revision, BTreeMap<String, Availability>), Error> {
        match self.ask(Request::Availability(ask))? {
            ServerMessage::Availability { revision, list, .. } => Ok((revision, list)),
            _ => Err(Error::Unexpected),
        }
    }

    /// Версия проекта, права, работы, аренды и вопросы одним снимком. С него начинают и к нему возвращаются после разрыва.
    pub fn situation(&self) -> Result<Situation, Error> {
        let (situation, kernel) = self.situation_for_library()?;
        // Программа прочитала, что открыто: с этого мига действия она посылает об этом проекте.
        let project = situation.project.clone();
        self.link.program_knows(&kernel, situation.event, project);
        Ok(situation)
    }

    /// То же, но для самой библиотеки: программа этого ответа не видит, и увиденным он не считается.
    pub(crate) fn situation_for_library(&self) -> Result<(Situation, SessionId), Error> {
        let (answer, kernel) = self.ask_naming_the_kernel(Request::Situation, &Basis::AnyKernel)?;
        match answer {
            ServerMessage::Situation { situation, .. } => Ok((*situation, kernel)),
            _ => Err(Error::Unexpected),
        }
    }

    pub fn read(&self, read: Read) -> Result<PageOf, Error> {
        match self.ask(Request::Read(read))? {
            ServerMessage::Page { page, .. } => Ok(page),
            _ => Err(Error::Unexpected),
        }
    }

    /// Чтение подтверждённого целиком, страница за страницей.
    pub fn pages(&self, query: &str, input: Value, place: Place) -> Pages {
        Pages {
            client: self.clone(),
            next: Some(Read {
                query: query.to_owned(),
                input,
                place,
                state: DocumentState::Confirmed,
                at: None,
                page: Some(Page {
                    most: PAGE,
                    after: None,
                }),
            }),
        }
    }

    /// Слушает эти темы с нынешнего места. Новая подписка заменяет прежнюю; темы, которые есть в обеих, ничего не теряют.
    pub fn subscribe(&self, topics: &[Topic]) -> Result<Subscription, Error> {
        self.link.subscribe(topics, None)
    }

    /// То же, но с события `after`: его называют снимок и страница, поэтому между чтением и подпиской ничего не пропадёт.
    pub fn subscribe_after(
        &self,
        topics: &[Topic],
        after: EventNumber,
    ) -> Result<Subscription, Error> {
        self.link.subscribe(topics, Some(after))
    }

    pub fn unsubscribe(&self) -> Result<(), Error> {
        self.link.subscribe(&[], None).map(drop)
    }

    /// Следующая новость. `None` — за `within` ничего не случилось.
    pub fn next_news(&self, within: Duration) -> Result<Option<News>, Error> {
        self.link.next_news(within)
    }
}

/// Сколько просить на странице. Не настройка: читает страницы тот, кому нужно всё, а размер по себе выбирают в
/// [`Client::read`].
const PAGE: u32 = 500;

/// Прежнего списка больше нет, и продолжать нечего. Так отказ называет ядро.
const PAGE_MOVED: &str = "page.moved";

/// Сколько раз читать список заново, когда его меняют под рукой. Не настройка: больше стольких раз подряд список меняет только
/// тот, кто не остановится, и об этом честнее сказать.
const READINGS: u32 = 8;

/// Читает список целиком. Сменился он между страницами — читает сначала: сложенное из двух разных списков не верно ни для одного.
pub(crate) fn read_whole<T>(mut read: impl FnMut() -> Result<T, Error>) -> Result<T, Error> {
    for _ in 1..READINGS {
        match read() {
            Err(error) if error.reason() == Some(PAGE_MOVED) => {}
            answer => return answer,
        }
    }
    read()
}

/// Страницы одного чтения. Все они об одном и том же списке: каким он был, помнит само продолжение. Прежнего уже не прочесть —
/// вместо страницы приходит отказ `page.moved`, и читают сначала.
pub struct Pages {
    client: Client,
    next: Option<Read>,
}

impl Iterator for Pages {
    type Item = Result<PageOf, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut read = self.next.take()?;
        let page = self.client.read(read.clone());
        if let Ok(PageOf {
            next: Some(after), ..
        }) = &page
        {
            read.page = Some(Page {
                most: PAGE,
                after: Some(after.clone()),
            });
            self.next = Some(read);
        }
        Some(page)
    }
}
