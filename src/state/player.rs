//! Состояние плеера: воспроизведение, плейхед и масштаб холста превью.
//! Позиция и transport — проекция ProjectClock. Собственных часов здесь нет.

// Импортируем точное время документа.
// Импортируем тип времени документа.
use crate::model::time::{Time, TimeRange};
use crate::state::levels::PlaybackLevels;

/// Состояние часов проигрывателя.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockState {
    Paused,
    /// Воспроизведение запрошено, первый кадр или звук ещё готовится.
    Buffering,
    Playing,
    /// Доиграли до конца.
    Ended,
}

/// Что проигрыватель сообщил о времени.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockSnapshot {
    pub position: Time,
    pub state: ClockState,
    /// Скорость: 1 — обычная, отрицательная — назад.
    pub rate: f64,
}

/// Клавиши J, K, L: перемотка с ускорением.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShuttleDirection {
    Backward,
    Stop,
    Forward,
}

// Состояние доставки кадра в preview: оно отдельно от запрошенного плейхеда.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Объявляем наблюдаемые состояния поверхности preview.
pub enum PreviewStatus {
    /// Общий audio output временно не потребляет samples; позиция заморожена.
    Buffering,
    // В проекте ещё нет кадра, который можно показать.
    NoFrame,
    // Первый кадр запрошен и ожидается.
    Loading,
    // Пользователь тянет линейку к новой позиции.
    Seeking,
    // Показан кадр для текущей запрошенной позиции.
    Ready,
    // Показан последний готовый кадр, но запрошено уже другое время.
    Stale,
    // Исполнитель не смог собрать кадр.
    Failed,
    // Материал или исполнитель недоступен.
    Offline,
}

/// Наличие удержанного изображения, отдельно от успешности нового seek.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewFramePresence {
    Missing,
    Retained,
}

/// Скорость показа: 1 — обычная, отрицательная — назад. Нуля не бывает: стоять — это [`TransportAction::Pause`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayRate(f64);

impl PlayRate {
    pub const USUAL: Self = Self(1.0);
    /// Медленнее звук монтажа уже не растянуть. Не настройка: это граница самого проигрывателя.
    pub const SLOWEST: f64 = 0.1;
    /// Быстрее глаз уже ничего не различает.
    pub const FASTEST: f64 = 8.0;

    /// `None` — такой скорости не бывает.
    pub fn new(rate: f64) -> Option<Self> {
        let is_real = (Self::SLOWEST..=Self::FASTEST).contains(&rate.abs());
        is_real.then_some(Self(rate))
    }

    pub const fn value(self) -> f64 {
        self.0
    }

    pub fn is_backward(self) -> bool {
        self.0 < 0.0
    }
}

/// Как пустить показ. Неназванное остаётся как есть, поэтому пустая просьба к тому, что уже играет, ничего не меняет.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PlayOrder {
    /// `None` — с места, где стоит плейхед, а из самого конца монтажа — с начала.
    pub from: Option<Time>,
    /// Где остановиться. `None` — в конце монтажа.
    pub until: Option<Time>,
    /// `None` — с прежней, если показ идёт, а если стоял — с обычной.
    pub rate: Option<PlayRate>,
}

impl PlayOrder {
    /// С места, где стоит плейхед.
    pub const FROM_HERE: Self = Self {
        from: None,
        until: None,
        rate: None,
    };

    /// Проиграть отрезок один раз и встать на его конце.
    pub const fn over(range: TimeRange) -> Self {
        Self {
            from: Some(range.start()),
            until: Some(range.end()),
            rate: Some(PlayRate::USUAL),
        }
    }
}

// Намерение транспорта, независимое от конкретной панели ввода.
#[derive(Debug, Clone, Copy, PartialEq)]
// Объявляем все операции над единственным состоянием транспорта.
pub enum TransportAction {
    /// Пустить. Повтор безвреден.
    Play(PlayOrder),
    /// Остановить. Повтор безвреден.
    Pause,
    /// Клавиша и кнопка человека: стоит — [`Self::Play`], играет — [`Self::Pause`].
    TogglePlayback,
    // Перемотка: повторное нажатие в ту же сторону ускоряет её.
    Shuttle(ShuttleDirection),
    // Перейти к введённому таймкоду или к одиночному клику.
    Seek(Time),
    // Перейти к началу последовательности.
    GoToStart,
    // Перейти к концу последовательности.
    GoToEnd,
    // Сдвинуться на заданное число кадров проекта.
    StepFrames(i32),
    // Начать скраббинг с настройкой паузы рабочего пространства.
    BeginScrub {
        // Позиция первого касания линейки.
        at: Time,
        // Нужно ли остановить воспроизведение при скраббинге.
        pause_playback: bool,
    },
    // Продолжить скраббинг в новой позиции.
    UpdateScrub(Time),
    // Завершить скраббинг на последней позиции.
    EndScrub(Time),
    // Вернуть масштаб просмотра к fit-to-view.
    FitToView,
    // Установить масштаб viewport независимо от transform клипа.
    SetPreviewZoom(u16),
    // Включить или выключить мониторинг audio preview.
    ToggleAudioMonitoring,
}

impl TransportAction {
    /// Имена языка, до которых доводит просьба. Пусто — это вид кадра и звук монитора: они у самого окна.
    pub const fn leads_to(self) -> &'static [&'static str] {
        match self {
            Self::TogglePlayback => &["player.play", "player.pause"],
            Self::Pause | Self::Shuttle(ShuttleDirection::Stop) => &["player.pause"],
            Self::Play(_) | Self::Shuttle(_) => &["player.play"],
            Self::Seek(_)
            | Self::GoToStart
            | Self::GoToEnd
            | Self::StepFrames(_)
            | Self::BeginScrub { .. }
            | Self::UpdateScrub(_)
            | Self::EndScrub(_) => &["player.seek"],
            Self::FitToView | Self::SetPreviewZoom(_) | Self::ToggleAudioMonitoring => &[],
        }
    }
}

// Состояние плеера как единая область ответственности.
#[derive(Debug, Clone)]
// Объявляем публичную структуру состояния плеера.
pub struct PlayerState {
    /// Наблюдение единственного clock owner, а не самостоятельный transport.
    playback_state: ClockState,
    // Playing/Buffering требуют доступной кнопки Pause; это observation clock.
    is_playing: bool,
    // Позиция плейхеда в тиках документа.
    playhead: Time,
    // Скорость последнего запуска: превью подписывает её при перемотке.
    rate: f64,
    levels: PlaybackLevels,
    // Масштаб холста превью в процентах.
    pub preview_zoom: f32,
    // Включён ли мониторинг звука preview: это не громкость клипов документа.
    pub monitor_audio: bool,
    // Состояние последнего запроса и показанного кадра preview.
    preview_status: PreviewStatus,
    // Идёт ли жест скраббинга: он отличает `Seeking` от обычной загрузки.
    scrubbing: bool,
}

// Реализация начального состояния плеера.
impl Default for PlayerState {
    // Возвращаем спокойные стартовые значения.
    fn default() -> Self {
        // Собираем структуру с нейтральными значениями.
        Self {
            playback_state: ClockState::Paused,
            // Воспроизведение выключено.
            is_playing: false,
            // Плейхед стоит в начале документа: стартовая позиция зависит от проекта.
            playhead: Time::ZERO,
            rate: 1.0,
            levels: PlaybackLevels::default(),
            // Масштаб холста 100 процентов (по размеру).
            preview_zoom: 100.0,
            // Мониторинг включён для нового сеанса, но не меняет данные клипов.
            monitor_audio: true,
            // До первого запроса кадра поверхность честно пуста.
            preview_status: PreviewStatus::NoFrame,
            // Линейку пока никто не тянет.
            scrubbing: false,
        }
    }
}

// Реализация намеренных действий плеера.
impl PlayerState {
    /// Позиция плейхеда, как её наблюдает UI от единственного clock owner.
    pub fn playhead(&self) -> Time {
        self.playhead
    }
    /// Playing/Buffering: кнопка Pause доступна. Это observation, не команда.
    pub fn is_playing(&self) -> bool {
        self.is_playing
    }
    // Читают только тесты: UI различает состояния через `is_playing`.
    #[cfg_attr(not(test), allow(dead_code))]
    /// Последнее наблюдённое состояние часов.
    pub fn playback_state(&self) -> ClockState {
        self.playback_state
    }
    /// Состояние последнего запроса и показанного кадра preview.
    pub fn preview_status(&self) -> PreviewStatus {
        self.preview_status
    }
    /// Записывает итог наблюдения preview за ход; единственный путь записи, кроме
    /// `mark_preview_*`/`forget_project`, чтобы владелец контролировал переходы статуса.
    pub fn observe_preview_status(&mut self, status: PreviewStatus) {
        self.preview_status = status;
    }
    /// Только для тестов: ставит плейхед, как если бы clock owner его сообщил.
    #[cfg(test)]
    pub fn place_playhead_for_tests(&mut self, at: Time) {
        self.playhead = at;
    }
    /// Копирует observation без команды и без изменения viewport/monitor/scrub.
    pub fn observe_clock(&mut self, snapshot: ClockSnapshot) {
        self.playhead = snapshot.position;
        self.playback_state = snapshot.state;
        self.rate = snapshot.rate;
        self.is_playing = matches!(snapshot.state, ClockState::Playing | ClockState::Buffering);
    }
    /// Скорость воспроизведения; отрицательная — назад.
    pub fn rate(&self) -> f64 {
        self.rate
    }
    /// Громкость того, что слышно сейчас. Когда игра стоит, проигрыватель сообщает тишину.
    pub fn levels(&self) -> &PlaybackLevels {
        &self.levels
    }
    pub fn observe_levels(&mut self, levels: PlaybackLevels) {
        self.levels = levels;
    }
    /// UI владеет только локальными настройками и фазой жеста.
    pub fn apply_view_action(&mut self, action: TransportAction) {
        match action {
            TransportAction::FitToView => self.preview_zoom = 100.0,
            TransportAction::SetPreviewZoom(percent) => {
                self.preview_zoom = f32::from(percent).clamp(25.0, 200.0)
            }
            TransportAction::ToggleAudioMonitoring => self.monitor_audio = !self.monitor_audio,
            TransportAction::BeginScrub { .. } => self.scrubbing = true,
            TransportAction::EndScrub(_) => self.scrubbing = false,
            _ => {}
        }
    }
    pub fn pending_status(&self, presence: PreviewFramePresence) -> PreviewStatus {
        if self.scrubbing {
            PreviewStatus::Seeking
        } else if presence == PreviewFramePresence::Retained {
            PreviewStatus::Stale
        } else {
            PreviewStatus::Loading
        }
    }
    // Помечаем отказ декодирования без скрытия последнего кадра.
    pub fn mark_preview_failed(&mut self) {
        // Ошибка остаётся видимой, пока следующий запрос не начнёт загрузку.
        self.preview_status = PreviewStatus::Failed;
    }

    /// Открыли другой проект: он стоит в начале, а кадр, скорость и протяжка прежнего к нему не относятся. Размер картинки и
    /// звук просмотра выбирал человек, они остаются.
    pub fn forget_project(&mut self) {
        *self = Self {
            preview_zoom: self.preview_zoom,
            monitor_audio: self.monitor_audio,
            ..Self::default()
        };
    }
}

// Тесты плеера: воспроизведение, продвижение, границы.
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn observation_preserves_view_intentions_and_buffering_transport() {
        let mut player = PlayerState::default();
        player.apply_view_action(TransportAction::SetPreviewZoom(150));
        player.apply_view_action(TransportAction::ToggleAudioMonitoring);
        player.apply_view_action(TransportAction::BeginScrub {
            at: Time::ZERO,
            pause_playback: true,
        });
        player.observe_clock(ClockSnapshot {
            position: Time::from_ticks(123),
            state: ClockState::Buffering,
            rate: 1.0,
        });
        assert_eq!(player.playhead(), Time::from_ticks(123));
        assert!(player.is_playing());
        assert_eq!(player.playback_state(), ClockState::Buffering);
        assert_eq!(player.preview_zoom, 150.0);
        assert!(!player.monitor_audio);
        assert_eq!(
            player.pending_status(PreviewFramePresence::Retained),
            PreviewStatus::Seeking
        );
        player.apply_view_action(TransportAction::EndScrub(Time::ZERO));
        assert_eq!(player.playhead(), Time::from_ticks(123));
        assert_eq!(
            player.pending_status(PreviewFramePresence::Retained),
            PreviewStatus::Stale
        );
    }
}
