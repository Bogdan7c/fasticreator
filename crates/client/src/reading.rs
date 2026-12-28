//! Чтения: что редактор умеет, что можно сейчас, положение дел и сам проект.
use crate::{Client, Error, News, Subscription};
use protocol::{
    Ask, Availability, Capability, DocumentState, EventNumber, Page, PageOf, Place, Read, Request,
    Revision, ServerMessage, Situation, Topic, Value,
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
        match self.ask(Request::Situation)? {
            ServerMessage::Situation { situation, .. } => Ok(*situation),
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
pub(crate) const PAGE: u32 = 500;

/// Страницы одного чтения. Все они об одной версии: первая её называет, следующие просят её же.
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
            next: Some(after),
            revision,
            ..
        }) = &page
        {
            read.at = Some(*revision);
            read.page = Some(Page {
                most: PAGE,
                after: Some(after.clone()),
            });
            self.next = Some(read);
        }
        Some(page)
    }
}
