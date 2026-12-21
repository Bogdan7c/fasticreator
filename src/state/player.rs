//! Состояние плеера: воспроизведение, плейхед и масштаб холста превью.
//! Позиция и transport — проекция ProjectClock. Собственных часов здесь нет.

// Импортируем точное время документа.
// Импортируем тип времени документа.
use crate::model::time::{Time, TimeRange};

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

// Намерение транспорта, независимое от конкретной панели ввода.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Объявляем все операции над единственным состоянием транспорта.
pub enum TransportAction {
    // Переключить play/pause.
    TogglePlayback,
    // Перемотка: повторное нажатие в ту же сторону ускоряет её.
    Shuttle(ShuttleDirection),
    // Перейти к введённому таймкоду или к одиночному клику.
    Seek(Time),
    /// Проиграть отрезок один раз и встать на его конце.
    PlayRange(TimeRange),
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
    // Пиковая громкость левого и правого каналов для индикатора.
    levels: [f32; 2],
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
            levels: [0.0; 2],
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
    /// `mark_preview_*`/`reset_preview`, чтобы владелец контролировал переходы статуса.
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
    /// Громкость левого и правого каналов, 0..1. На паузе — тишина: последнее измерение
    /// могло прийти уже после остановки и застыло бы на экране.
    pub fn levels(&self) -> [f32; 2] {
        if self.is_playing {
            self.levels
        } else {
            [0.0; 2]
        }
    }
    pub fn observe_levels(&mut self, levels: [f32; 2]) {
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

    // Сбрасываем поверхность preview при замене проекта.
    pub fn reset_preview(&mut self) {
        // Новый документ не должен показывать кадр прежнего проекта.
        self.preview_status = PreviewStatus::NoFrame;
        // Жест прежнего документа больше не существует.
        self.scrubbing = false;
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
