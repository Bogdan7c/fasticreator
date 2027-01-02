//! Окно редактора: что в нём открыто, выбрано и играет — и просьбы указать, пустить, остановить.
//!
//! Окно — рабочее место человека, и рука важнее просьбы. Пока он ведёт клип, пишет или отвечает на вопрос, просьба получает
//! `window.busy`: ничего не сделано, и её можно повторить. Библиотека повторяет сама, пока не выйдет
//! [`Settings::retry_for`](crate::Settings::retry_for). У редактора без окна всё это отвечает `window.absent`.
use crate::{Client, Error};
use protocol::{
    DocumentState, Place, Read, VariantId,
    window::{
        FindControls, FoundControls, PlayerPlay, PlayerSeek, PointAt, PointTarget, RecordVoice,
        VoiceRecordingState, WindowState,
    },
};

impl Client {
    /// Каким окно было в последний раз, когда что-то изменилось. Место показа при этом нынешнее. Кадра окно ради этого не рисует.
    ///
    /// О переменах рассказывает подписка на [`Topic::Playback`](protocol::Topic::Playback): событие
    /// [`WindowChanged`](protocol::EventBody::WindowChanged).
    pub fn window(&self) -> Result<WindowState, Error> {
        self.read_window("window.state")
    }

    fn read_window<Told: serde::de::DeserializeOwned>(&self, query: &str) -> Result<Told, Error> {
        self.ask_window(query, protocol::Value::Null)
    }

    fn ask_window<Told: serde::de::DeserializeOwned>(
        &self,
        query: &str,
        input: protocol::Value,
    ) -> Result<Told, Error> {
        let page = self.read(Read {
            query: query.to_owned(),
            input,
            place: Place::root(VariantId::MAIN),
            state: DocumentState::Confirmed,
            at: None,
            page: None,
        })?;
        serde_json::from_value(page.items).map_err(|_| Error::Unexpected)
    }

    /// Где в окне делают это действие прямо сейчас, а если управления не видно — почему. Ждёт следующего кадра окна.
    pub fn controls(&self, wanted: &FindControls) -> Result<FoundControls, Error> {
        let input = serde_json::to_value(wanted).map_err(|_| Error::Unexpected)?;
        self.ask_window("window.controls", input)
    }

    /// Указывает человеку на предмет или отрезок: они подсвечены, пока он не посмотрит или не закроет подпись, даже когда
    /// программа уже ушла. Того, что выбрал он сам, это не меняет.
    pub fn point_at(&self, at: PointTarget, why: Option<&str>) -> Result<(), Error> {
        let why = why.map(str::to_owned);
        self.point(&PointAt {
            place: None,
            at,
            why,
            version: None,
        })
    }

    /// То же со всеми условиями: в каком это месте, само место или на какой снимок окна вы смотрели.
    pub fn point(&self, point: &PointAt) -> Result<(), Error> {
        self.act_on("window.point_at", point)
    }

    /// Пускает показ. Без условий — с нынешнего места; уже играет — ничего не меняет.
    pub fn play(&self, play: &PlayerPlay) -> Result<(), Error> {
        self.act_on("player.play", play)
    }

    /// Останавливает показ на месте.
    pub fn pause(&self) -> Result<(), Error> {
        self.act_on("player.pause", &protocol::NoInput {})
    }

    /// Ставит плейхед на время: «1.5s». Показ останавливается.
    pub fn seek(&self, at: &str) -> Result<(), Error> {
        let seek = PlayerSeek {
            at: at.to_owned(),
            version: None,
        };
        self.act_on("player.seek", &seek)
    }

    /// Начинает запись голоса с места, где стоит плейхед. Человек видит, кто включил микрофон, и обрывает запись, когда захочет.
    pub fn record_voice(&self) -> Result<(), Error> {
        self.act_on("voice.record", &RecordVoice::default())
    }

    /// Заканчивает запись, начатую программой: сказанное встаёт на монтаж, а отсчёт отменяется.
    pub fn stop_voice(&self) -> Result<(), Error> {
        self.act_on("voice.stop", &protocol::NoInput {})
    }

    /// Как идёт запись, слышно ли микрофон и чем кончилась прошлая.
    pub fn voice_recording(&self) -> Result<VoiceRecordingState, Error> {
        self.read_window("voice.recording")
    }
}
