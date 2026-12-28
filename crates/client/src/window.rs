//! Окно редактора: что в нём открыто, выбрано и играет — и просьбы показать, выбрать, пустить.
//!
//! Окно — рабочее место человека, и рука важнее просьбы. Пока он ведёт клип, пишет или отвечает на вопрос, просьба получает
//! `window.busy`: ничего не сделано, и её можно повторить. Библиотека повторяет сама, пока не выйдет
//! [`Settings::retry_for`](crate::Settings::retry_for). У редактора без окна всё это отвечает `window.absent`.
use crate::{Client, Error};
use protocol::{
    DocumentState, NoInput, Place, Read, VariantId,
    window::{
        PlayerPlay, PlayerSeek, RangeChoice, WindowChoice, WindowRange, WindowSelect, WindowShow,
        WindowState,
    },
};

impl Client {
    /// Каким окно было в последний раз, когда что-то изменилось. Место показа при этом нынешнее. Кадра окно ради этого не рисует.
    ///
    /// О переменах рассказывает подписка на [`Topic::Playback`](protocol::Topic::Playback): событие
    /// [`WindowChanged`](protocol::EventBody::WindowChanged).
    pub fn window(&self) -> Result<WindowState, Error> {
        let page = self.read(Read {
            query: "window.state".to_owned(),
            input: protocol::Value::Null,
            place: Place::root(VariantId::MAIN),
            state: DocumentState::Confirmed,
            at: None,
            page: None,
        })?;
        serde_json::from_value(page.items).map_err(|_| Error::Unexpected)
    }

    /// Показывает место и открывает в нём предмет.
    pub fn show(&self, show: &WindowShow) -> Result<(), Error> {
        self.act_on("window.show", show)
    }

    /// Выбирает. Delete человека после этого действует на прежнее, пока он сам не щёлкнет.
    pub fn select(&self, choose: WindowChoice) -> Result<(), Error> {
        self.act_on("window.select", &WindowSelect { choose })
    }

    /// Выделяет отрезок времени или снимает его.
    pub fn select_range(&self, choose: RangeChoice) -> Result<(), Error> {
        self.act_on("window.range", &WindowRange { choose })
    }

    /// Пускает показ. Без условий — с нынешнего места; уже играет — ничего не меняет.
    pub fn play(&self, play: &PlayerPlay) -> Result<(), Error> {
        self.act_on("player.play", play)
    }

    /// Останавливает показ на месте.
    pub fn pause(&self) -> Result<(), Error> {
        self.act_on("player.pause", &NoInput {})
    }

    /// Ставит плейхед на время: «1.5s». Показ останавливается.
    pub fn seek(&self, at: &str) -> Result<(), Error> {
        let at = at.to_owned();
        self.act_on("player.seek", &PlayerSeek { at })
    }

    /// Проигрывает монтаж без найденных пауз и запинок. Документ не меняется.
    pub fn listen_without_gaps(&self) -> Result<(), Error> {
        self.act_on("player.listen_without_gaps", &NoInput {})
    }
}
