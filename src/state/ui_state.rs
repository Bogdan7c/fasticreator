//! Корневое UI-состояние: тонкий агрегат над подсостояниями зон окна.
//! Тонкий агрегат: подбор клипа, имя проекта, уведомления и ссылки на зоны.

// Импортируем подсостояния зон окна.
use super::aim::AimTool;
use super::effect_note::{EffectNote, EffectSubject};
use super::effect_source::EffectSource;
use super::enhance::EnhanceView;
use super::kept_physics::KeptPhysicsView;
use super::notice_offer::NoticeOffer;
use super::scopes::ScopesState;
use super::settings_window::SettingsWindow;
use super::speech_selection::SpeechSelection;
use super::transcript::TranscriptView;
use super::voice::{DrawnWords, VoiceCleaningView, VoiceView};
use super::{
    canvas::CanvasState, library::LibraryState, mask_tool::MaskTool, player::PlayerState,
    timeline::TimelineState, title_tool::TitleTool,
};
use super::{prepared::PreparedView, steadiness::SteadyView};
use crate::curve_shelf::CurveShelf;
use crate::effect_library::EffectLibrary;
use crate::effect_presets::EffectPresets;
use crate::model::time::{Time, TimeRange};
use crate::state::color_eye::ColorEye;
use crate::state::color_hand::ColorHand;
use crate::state::compare::CompareView;
use crate::state::draw_tool::DrawTool;
use crate::state::effect_choice::EffectChoice;
use crate::state::effect_tile::{EffectTile, TileKey};
use crate::state::in_sight::InSight;
use crate::state::key_desk::KeyframeSelection;
use crate::state::last_choice::{ChoiceTurn, LastChoice, Placed};
use crate::state::motion_sound::MotionSound;
use crate::state::pointing::PointingBoard;
use crate::state::recording::RecordingDesk;
use crate::state::track_tool::TrackTool;
use crate::title_styles::TitleStyles;
use media_engine::recording::MicrophoneSign;
use std::collections::HashMap;
// Импортируем набор выделенных клипов: выделение — состояние интерфейса, а не документа.
use super::selection::ClipSelection;
// Импортируем состояние работы с маркерами линейки.
use super::marker::MarkerState;
// Импортируем точное время документа.
// Импортируем устойчивый идентификатор клипа.
use crate::model::ids::{ClipId, EffectId, MarkerId};

/// Сколько секунд видно сообщение внизу окна. Дольше оно вводит в заблуждение: старая ошибка
/// читается как свежая.
const NOTICE_SECONDS: f64 = 12.0;

// Корневое состояние интерфейса.
#[derive(Debug, Clone, Default)]
// Объявляем публичную структуру корневого состояния.
pub struct UiState {
    // Состояние библиотеки ассетов.
    pub library: LibraryState,
    // Состояние нижнего таймлайна.
    pub timeline: TimelineState,
    // Состояние плеера и превью.
    pub player: PlayerState,
    // Режим и временные данные editor-overlay поверх preview.
    pub canvas: CanvasState,
    /// Ветки проекта: меню, их имена и панель «Take changes».
    pub variants: super::variants::VariantsView,
    /// Таблица, открытая вместо таймлайна.
    pub tables: super::table_view::TableView,
    /// Что выбрано в панели «по одному на строку».
    pub rows: super::row_maker::RowMaker,
    /// Открытая маска или контур, который рисуют.
    pub mask_tool: MaskTool,
    /// Булавки, которые ставят и тянут на кадре.
    pub pin_tool: super::pin_tool::PinTool,
    /// Зоны копий, которые тянут на кадре.
    pub zones: super::zone_desk::ZoneDesk,
    /// Точка капели, которую ведут по кадру.
    pub ripple: super::ripple_hold::RippleHold,
    /// Силы частиц: какая открыта и что тянут на картинке.
    pub particles: super::particle_desk::ParticleDesk,
    pub physics: super::physics_desk::PhysicsDesk,
    /// Сети для вырезания предметов и ход счёта у масок выделенного клипа.
    pub cutouts: super::object_search::CutoutsView,
    /// Правка цвета прямо на кадре.
    pub color_hand: ColorHand,
    /// Фигура, которую рисуют в кадре.
    pub draw_tool: DrawTool,
    /// Слежение за предметами.
    pub track_tool: TrackTool,
    /// Выделенные буквы титра и набор в просмотре.
    pub title_tool: TitleTool,
    /// Какие субтитры делали последними. `None` — ещё никаких.
    pub caption_length: Option<crate::captions::CaptionLength>,
    /// Стили титров, которые сохранил пользователь.
    pub title_styles: TitleStyles,
    /// Эффекты, которые можно положить на клип.
    pub effects: EffectLibrary,
    // Выделенные клипы: порядок выделения и главный клип для инспектора.
    // Поле закрыто: набор меняют только методы этого типа, иначе порядок и главный клип разъедутся.
    pub(super) selection: ClipSelection,
    // Выбранный маркер линейки и активное перетаскивание маркера.
    pub marker: MarkerState,
    // Название проекта из верхнего бара.
    pub project_name: String,
    // Последнее объяснение команды монтажа для видимого UI-отклика.
    pub last_notice: Option<String>,
    /// Подробность к нему: видна, когда на сообщение наведут мышь. В самой строке места мало.
    notice_detail: Option<String>,
    /// Что сообщение предлагает сделать: рядом с ним стоит кнопка.
    notice_offer: Option<NoticeOffer>,
    /// Итог видео, который ждёт человека: пока эта строка висит, она не гаснет, а щелчок по ней открывает список.
    pub exports_told: Option<String>,
    /// Идёт ли запись дороже обычной. Знак об этом виден всегда, а не только на странице «Diagnostics».
    pub is_recording_deeply: bool,
    /// Доля сделанного, пока считается баланс звука.
    pub balance_progress: Option<f32>,
    /// Очистка голоса выбранных клипов, у которых она ещё не готова.
    pub voice_cleaning: HashMap<ClipId, VoiceCleaningView>,
    /// Как идёт стабилизация выделенного клипа.
    pub steady: SteadyView,
    /// Что с краями выделенного клипа.
    pub steady_edges: PreparedView,
    /// Плитка над картинкой и то, во что ею целятся.
    pub aim: AimTool,
    /// Раздел «Enhance» выделенного клипа.
    pub enhance: EnhanceView,
    /// Что из физики открытого монтажа посчитано впрок.
    pub kept_physics: KeptPhysicsView,
    /// Плавные кадры выделенного клипа.
    pub smooth_frames: PreparedView,
    /// Проверка по исходникам. `None` — показ обычный.
    pub originals: Option<crate::state::originals::OriginalsCheck>,
    pub proxies: crate::state::proxies::ProxiesView,
    /// Работы, которых ждёт человек.
    pub works: Vec<crate::state::works::AwaitedWork>,
    /// Сколько кадров пропало за последнее проигрывание.
    pub dropped_frames: u64,
    /// Что из монтажа готово впрок.
    pub ready_strip: crate::state::ready_strip::ReadyStrip,
    /// Пояснения к эффектам выбранных клипов: проба, цена, другая версия в библиотеке.
    pub effect_notes: HashMap<EffectSubject, Vec<EffectNote>>,
    /// Сохранённые наборы настроек эффектов.
    pub effect_presets: EffectPresets,
    /// Сохранённые плавности ключей.
    pub curves: CurveShelf,
    /// Какая правка открыта у каждого клипа.
    pub effect_choice: EffectChoice,
    /// Готовые плитки эффектов библиотеки.
    pub effect_tiles: HashMap<TileKey, EffectTile>,
    /// Какие файлы рисунков сейчас не читаются и почему.
    pub drawing_problems: HashMap<std::path::PathBuf, String>,
    /// Длина новых появлений и уходов: выбор человека из настроек. `None` — у каждого движения
    /// своя.
    pub motion_length: Option<Time>,
    /// Сколько бежит число нового счётчика.
    pub count_length: Time,
    /// Что предложить движению, которое пойдёт под звук.
    pub motion_sound: MotionSound,
    /// Запись движения рукой.
    pub recording: RecordingDesk,
    /// Открытое окно с файлами эффекта.
    pub effect_source: Option<EffectSource>,
    /// Речь монтажа текстом.
    pub transcript: TranscriptView,
    pub speech_selection: SpeechSelection,
    /// Цветовые приборы.
    pub scopes: ScopesState,
    /// Окно настроек редактора.
    pub settings: SettingsWindow,
    /// Шторка сравнения в плеере.
    pub compare: CompareView,
    /// Идущая запись голоса.
    pub voice: Option<VoiceView>,
    /// Имя программы на плашке записи в этом кадре. `None` — его не рисовали.
    pub drawn_program: Option<DrawnWords>,
    /// Полоса, в которой сейчас стоит сообщение.
    pub drawn_notice: Option<DrawnWords>,
    /// Что с микрофоном на самом деле. Открыт он бывает и после записи: устройство закрывается, когда может.
    pub microphone: MicrophoneSign,
    /// Время кадра, в котором сообщение появилось на экране.
    notice_since: Option<f64>,
    /// Только что добавленный эффект: инспектор открывает его вкладку и прокручивает к нему.
    pub(super) added_effect: Option<EffectId>,
    /// Что выбрали последним. Меняют и читают его методы из `last_choice`.
    pub(super) last_choice: LastChoice,
    /// Который это выбор по счёту.
    pub(super) choice_turn: ChoiceTurn,
    /// Что щелчок ставит в этом кадре.
    pub(super) placed: Option<Placed>,
    /// Что из выбранного нарисовано. Пишут и читают его методы из `in_sight`.
    pub(super) in_sight: InSight,
    /// На что указали и что открыли чужие программы. Выбранного человеком это не касается.
    pub pointing: PointingBoard,
    // Открыта ли справка горячих клавиш: это временное окно, не часть проекта.
    shortcuts_open: bool,
}

// Реализация начального состояния для первого кадра.
impl UiState {
    // Заменить имя проекта: так шапка показывает открытый файл, а не прежнее название.
    pub fn set_project_name(&mut self, name: impl Into<String>) {
        // Сохраняем готовую строку имени проекта.
        self.project_name = name.into();
    }

    /// Глаз инструмента, который сейчас берёт цвет с кадра: маски или руки.
    pub const fn color_eye(&self) -> &ColorEye {
        if self.mask_tool.is_open() {
            &self.mask_tool.eye
        } else {
            &self.color_hand.eye
        }
    }

    /// Приборы и тот же глаз: их владелец работает с обоими сразу.
    pub const fn scopes_and_eye(&mut self) -> (&mut ScopesState, &mut ColorEye) {
        let eye = if self.mask_tool.is_open() {
            &mut self.mask_tool.eye
        } else {
            &mut self.color_hand.eye
        };
        (&mut self.scopes, eye)
    }

    pub const fn added_effect(&self) -> Option<EffectId> {
        self.added_effect
    }

    /// Выбрали что-то целиком: нота и булавка внутри прежнего больше не подсвечены. Инструмент булавок остаётся открытым.
    pub(super) fn leave_parts(&mut self) {
        self.timeline.notes.clear_selection();
        self.pin_tool.choose(None);
    }

    // Открыть или закрыть справку shortcut-ов через явный API состояния окна.
    pub fn set_shortcuts_open(&mut self, open: bool) {
        self.shortcuts_open = open;
    }

    // Проверить, перекрывает ли справка документный ввод.
    pub const fn shortcuts_open(&self) -> bool {
        self.shortcuts_open
    }

    /// Открыли другой проект: всё, что было выбрано, открыто и начато в прежнем, кончается вместе с ним. Номера объектов у
    /// проектов совпадают, и забытое здесь указывало бы на чужой клип.
    ///
    /// Поля перечислены все до одного: новое не соберётся, пока о нём не решат, проекту оно принадлежит или человеку.
    pub fn forget_project(&mut self) {
        let Self {
            library,
            timeline,
            player,
            canvas,
            variants,
            tables,
            rows,
            mask_tool,
            pin_tool,
            zones,
            ripple,
            particles,
            physics,
            color_hand,
            draw_tool,
            track_tool,
            title_tool,
            caption_length,
            selection,
            marker,
            aim,
            effect_choice,
            recording,
            speech_selection,
            scopes,
            compare,
            voice,
            added_effect,
            last_choice,
            // Счёт идёт дальше: номер выбора не повторяется.
            choice_turn: _,
            placed,
            pointing,
            // Нарисованное в прежнем проекте забудется со следующим кадром, а выбранного уже нет.
            in_sight: _,
            // Полки человека и его настройки: проекту они не принадлежат.
            title_styles: _,
            effects: _,
            effect_presets: _,
            curves: _,
            motion_length: _,
            count_length: _,
            settings: _,
            // Окна поверх редактора и сообщение внизу: о проекте в них ничего не выбирают.
            effect_source: _,
            shortcuts_open: _,
            last_notice: _,
            exports_told: _,
            notice_detail: _,
            notice_offer: _,
            notice_since: _,
            // Ответы служб и имя файла: хозяин каждого заменяет его сам, как только посмотрит на новый документ.
            project_name: _,
            cutouts: _,
            balance_progress: _,
            voice_cleaning: _,
            // Живёт один кадр.
            drawn_program: _,
            drawn_notice: _,
            // Устройство закрывается само по себе, какой бы проект ни открыли.
            microphone: _,
            steady: _,
            steady_edges: _,
            enhance: _,
            kept_physics: _,
            smooth_frames: _,
            originals: _,
            proxies: _,
            works: _,
            dropped_frames: _,
            ready_strip: _,
            effect_notes: _,
            effect_tiles: _,
            drawing_problems: _,
            motion_sound: _,
            transcript: _,
            // Знак глубокой записи: пишет редактор, а не проект.
            is_recording_deeply: _,
        } = self;
        library.clear_card();
        timeline.forget_project();
        player.forget_project();
        canvas.reset();
        *variants = Default::default();
        *tables = Default::default();
        *rows = Default::default();
        mask_tool.close();
        pin_tool.close();
        *zones = Default::default();
        ripple.release();
        *particles = Default::default();
        *physics = Default::default();
        color_hand.put_away();
        draw_tool.put_away();
        *track_tool = Default::default();
        *title_tool = Default::default();
        *caption_length = None;
        selection.clear();
        *marker = Default::default();
        *aim = Default::default();
        *effect_choice = Default::default();
        recording.forget_project();
        speech_selection.clear();
        scopes.adjusting = None;
        *compare = Default::default();
        *voice = None;
        *added_effect = None;
        *last_choice = LastChoice::Nothing;
        *placed = None;
        *pointing = Default::default();
    }

    // Создать состояние и задать имя проекта данным заголовком.
    pub fn with_project_name(project_name: String) -> Self {
        // Собираем обычное состояние со всеми корректными значениями зон.
        // Заменяем только заданное при создании имя проекта.
        Self {
            project_name,
            ..Self::default()
        }
    }
    // Выделить клип по устойчивому идентификатору документа: одиночное выделение.
    pub fn select_clip(&mut self, clip_id: ClipId) {
        self.leave_parts();
        // Одиночное выделение заменяет прежний набор и делает клип главным.
        self.selection.select_only(clip_id);
        self.record(LastChoice::Clips);
    }
    /// Выделить переход: клавиши и инспектор относятся к нему, а не к его клипам.
    pub fn select_transition(&mut self, transition: crate::model::ids::TransitionId) {
        self.selection.select_transition(transition);
        self.record(LastChoice::Transition(transition));
    }
    /// Выделить маркер: клипы при этом выделенными быть перестают, иначе Delete удалял бы их.
    pub fn select_marker(&mut self, marker: MarkerId) {
        self.choose_new_marker(marker);
        self.selection.clear();
    }

    /// Выделить ключи одного клипа: его ряды раскрываются, иначе выделенного не было бы видно.
    pub fn select_keys(&mut self, clip: ClipId, keys: Vec<KeyframeSelection>) {
        self.select_clip(clip);
        self.timeline.keys.open();
        self.choose_keys(keys);
    }

    /// Выделить отрезок времени: клипы и маркер ему уступают.
    pub fn select_range(&mut self, range: TimeRange) {
        self.timeline.range.set(range);
        self.focus_range();
    }

    /// Отрезок ставят по краям или тянут рукой: клипы и маркер ему уже уступили.
    pub(super) fn focus_range(&mut self) {
        self.selection.clear();
        self.marker.clear();
        self.record(LastChoice::Range);
    }

    /// Не выделено ничего.
    pub fn select_nothing(&mut self) {
        self.selection.clear();
        self.marker.clear();
        self.timeline.keys.clear_selection();
        self.speech_selection.clear();
        self.forget_choice();
    }

    /// Забыть выделенный переход, если его больше нет в документе.
    pub fn retain_transition(&mut self, keep: impl Fn(crate::model::ids::TransitionId) -> bool) {
        self.selection.retain_transition(keep);
    }
    // Снять выделение со всех клипов.
    pub fn clear_selection(&mut self) {
        // Пустой набор означает «ничего не выделено».
        self.selection.clear();
        // Ключ, маска или эффект клипа уходят с экрана вместе с его выделением. Маркера, отрезка и карточки это не касается.
        if self.last_choice.is_inside_clip() {
            self.forget_choice();
        }
    }
    // Проверить, выделен ли конкретный клип.
    pub fn is_clip_selected(&self, clip_id: ClipId) -> bool {
        // Ищем клип в наборе выделения.
        self.selection.contains(clip_id)
    }
    // Отдать набор выделения на чтение: панели показывают выделенные клипы.
    pub fn selection(&self) -> &ClipSelection {
        // Возвращаем набор без изменяемого доступа.
        &self.selection
    }
    // Отдать главный выделенный клип: его свойства показывает инспектор.
    #[cfg(test)]
    pub fn primary_clip(&self) -> Option<ClipId> {
        // Главный клип — последний выделенный.
        self.selection.primary()
    }
    // Переключить выделение клипа: выделен — снять, не выделен — добавить.
    pub fn toggle_clip_selection(&mut self, clip_id: ClipId) {
        self.leave_parts();
        // Переключение сохраняет порядок остальных клипов.
        self.selection.toggle(clip_id);
        self.record(LastChoice::Clips);
    }
    /// Убирает из выделения эти клипы: щелчок с Shift по выделенной паре.
    pub fn deselect_clips(&mut self, clips: &[ClipId]) {
        self.leave_parts();
        self.selection.retain(|selected| !clips.contains(&selected));
        self.record(LastChoice::Clips);
    }
    // Заменить или дополнить выделение набором клипов: так работает рамка выделения.
    pub fn set_selection(&mut self, clips: &[ClipId], additive: bool) {
        self.leave_parts();
        // Режим добавления приходит от модификатора клавиатуры.
        let is_new = self.selection.set_all(clips, additive);
        // Рамка ставит набор каждый кадр. Прежний набор — это прежний выбор.
        if is_new || self.last_choice != LastChoice::Clips {
            self.record(LastChoice::Clips);
        }
    }
    // Оставить в выделении только клипы, которые ещё есть в документе.
    pub fn retain_selection(&mut self, keep: impl Fn(ClipId) -> bool) {
        // Проверку задаёт вызывающий код: он знает содержимое документа.
        self.selection.retain(keep);
    }
    // Сохранить короткое понятное сообщение после успешной или отклонённой команды.
    pub fn notify(&mut self, text: impl Into<String>) {
        // Заменяем прошлое сообщение актуальным результатом последнего действия.
        self.last_notice = Some(text.into());
        super::journal::noticed();
        self.notice_detail = None;
        self.notice_offer = None;
        self.notice_since = None;
    }

    /// То же с подробностью, которая в строку не поместилась бы: например, с длинным путём.
    pub fn notify_with(&mut self, text: impl Into<String>, detail: impl Into<String>) {
        self.notify(text);
        self.notice_detail = Some(detail.into());
    }

    /// Добавляет к сообщению кнопку. Такое ждёт человека, сколько понадобится: уйдёт оно вместе с поводом или уступит место следующему.
    pub fn offer_with_notice(&mut self, offer: NoticeOffer) {
        self.notice_offer = self.last_notice.is_some().then_some(offer);
    }

    /// Что предлагает сообщение, которое висит сейчас.
    pub fn notice_offer(&self) -> Option<&NoticeOffer> {
        self.notice_offer
            .as_ref()
            .filter(|_| self.last_notice.is_some())
    }

    pub fn shows_notice(&self, text: &str) -> bool {
        self.last_notice.as_deref() == Some(text)
    }

    /// Убирает сообщение `text`, если висит именно оно: то, о чём в нём сказано, прошло. Чужое остаётся.
    pub fn withdraw_notice(&mut self, text: &str) {
        if self.shows_notice(text) {
            self.last_notice = None;
            self.notice_detail = None;
            self.notice_offer = None;
            self.notice_since = None;
        }
    }

    pub fn notice_detail(&self) -> Option<&str> {
        self.notice_detail.as_deref()
    }

    /// Убирает прочитанное сообщение и говорит, сколько ещё висеть нынешнему.
    /// Отсчёт идёт с кадра, в котором сообщение впервые увидели.
    pub fn fade_notice(&mut self, now: f64) -> Option<std::time::Duration> {
        let shown = self.last_notice.as_ref()?;
        if self.exports_told.as_ref() == Some(shown) || self.notice_offer.is_some() {
            return None;
        }
        let since = *self.notice_since.get_or_insert(now);
        let left = NOTICE_SECONDS - (now - since);
        if left <= 0.0 {
            self.last_notice = None;
            return None;
        }
        Some(std::time::Duration::from_secs_f64(left))
    }
}

// Тесты корневого состояния: выделение и сохранение имени.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем счётчик идентификаторов документа.
    use crate::model::ids::IdAllocator;
    use crate::test_support::DirectIds;
    // Импортируем всё из родительского модуля состояния.
    use super::*;
    // Проверяем выделение и снятие выделения клипа.
    #[test]
    // Тест выделения клипа.
    fn clip_selection_works() {
        // Создаём состояние по умолчанию.
        let mut state = UiState::default();
        // Заводим счётчик идентификаторов документа.
        let mut ids = IdAllocator::default();
        // Выдаём два разных идентификатора клипов.
        let first = ids.clip();
        let second = ids.clip();
        // Выделяем первый клип.
        state.select_clip(first);
        // Утверждаем, что метод проверки видит выделение.
        assert!(state.is_clip_selected(first));
        // Утверждаем, что второй клип выделением не является.
        assert!(!state.is_clip_selected(second));
        // Переключаем выделение на второй клип по идентификатору.
        state.select_clip(second);
        // Утверждаем, что выделение переехало на второй клип.
        assert!(state.is_clip_selected(second));
        // Утверждаем, что первый клип больше не выделен.
        assert!(!state.is_clip_selected(first));
        // Снимаем выделение.
        state.clear_selection();
        // Утверждаем, что выделение пропало.
        assert!(!state.is_clip_selected(first));
    }
    // Проверяем, что имя проекта переживает создание состояния.
    #[test]
    // Тест начального имени проекта.
    fn project_name_is_kept() {
        // Создаём состояние с заданным именем проекта.
        let state = UiState::with_project_name("My Project".to_string());
        // Утверждаем, что имя сохранилось.
        assert_eq!(state.project_name, "My Project");
        // Утверждаем, что подсостояния собраны по умолчанию.
        assert!(!state.player.is_playing());
        assert!(state.timeline.snapping);
    }
}
