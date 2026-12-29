//! Окно редактора: что в нём открыто, выбрано и играет — и просьбы показать, указать, пустить.
//!
//! Окно — рабочее место человека, и рука важнее просьбы. Пока он ведёт клип, пишет или отвечает на вопрос, просьба получает
//! `window.busy`: ничего не сделано, и её можно повторить. Библиотека повторяет сама, пока не выйдет
//! [`Settings::retry_for`](crate::Settings::retry_for). У редактора без окна всё это отвечает `window.absent`.
use crate::{Client, Error};
use protocol::{
    DocumentState, Place, Read, VariantId,
    window::{PlayerPlay, PlayerSeek, PointAt, PointTarget, SeenWindow, WindowShow, WindowState},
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

    /// Показывает другое место: ветку, монтаж, вид, формат или таблицу. Человек увидит, кто его сменил, и сможет вернуться.
    pub fn show(&self, show: &WindowShow) -> Result<(), Error> {
        self.act_on("window.show", show)
    }

    /// Указывает человеку на предмет или отрезок: они подсвечены, пока он не посмотрит или не закроет подпись. Того, что выбрал
    /// он сам, это не меняет.
    pub fn point_at(&self, at: PointTarget, why: Option<&str>) -> Result<(), Error> {
        let why = why.map(str::to_owned);
        self.point(&PointAt {
            place: None,
            at,
            why,
            version: None,
        })
    }

    /// То же со всеми условиями: где это стоит и на какой снимок окна вы смотрели.
    pub fn point(&self, point: &PointAt) -> Result<(), Error> {
        self.act_on("window.point_at", point)
    }

    /// Пускает показ. Без условий — с нынешнего места; уже играет — ничего не меняет.
    pub fn play(&self, play: &PlayerPlay) -> Result<(), Error> {
        self.act_on("player.play", play)
    }

    /// Останавливает показ на месте.
    pub fn pause(&self) -> Result<(), Error> {
        self.act_on("player.pause", &SeenWindow::default())
    }

    /// Ставит плейхед на время: «1.5s». Показ останавливается.
    pub fn seek(&self, at: &str) -> Result<(), Error> {
        let seek = PlayerSeek {
            at: at.to_owned(),
            version: None,
        };
        self.act_on("player.seek", &seek)
    }

    /// Проигрывает монтаж без найденных пауз и запинок. Документ не меняется.
    pub fn listen_without_gaps(&self) -> Result<(), Error> {
        self.act_on("player.listen_without_gaps", &SeenWindow::default())
    }
}
