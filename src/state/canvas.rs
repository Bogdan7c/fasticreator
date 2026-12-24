//! Состояние editor-overlay поверх preview: режим и стартовые значения указательного жеста.
//!
//! Документ не хранит ни указатель, ни экранные координаты. Здесь живут только временные данные UI,
//! а изменение `ClipStyle` по-прежнему проходит командой через `EditorController`.

// Импортируем устойчивый адрес клипа: жест никогда не адресуется индексом списка дорожек.
use crate::model::ids::ClipId;
// Импортируем снимок transform: каждый шаг вычисляется от начала drag, без накопления ошибки.
use crate::model::clip_style::ClipStyle;
use crate::model::keyframe::{Bend, Whisker};
use crate::model::mask::MaskVector;
use crate::model::time::Time;

// Режим инструмента preview: обычное transform-редактирование или отдельная crop-сессия.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CanvasMode {
    // Рамка даёт move, scale и rotation handles.
    #[default]
    Transform,
    // Рамка показывает только crop handles; transaction подтверждается отдельной кнопкой.
    Crop,
}

// Какая осмысленная часть overlay получила pointer capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasOperation {
    // Перетаскивание тела объекта меняет только позицию.
    Move,
    // Угловая ручка меняет размеры по названным знакам локальных осей.
    Scale {
        // Знак локальной X-стороны: -1 слева, +1 справа.
        horizontal: i8,
        // Знак локальной Y-стороны: -1 сверху, +1 снизу.
        vertical: i8,
    },
    // Ручка над объектом меняет только угол.
    Rotate,
    // Crop-ручка двигает только названные края исходного объекта.
    Crop {
        // Опциональная горизонтальная сторона: угловые ручки меняют оба края.
        horizontal: Option<i8>,
        // Опциональная вертикальная сторона: угловые ручки меняют оба края.
        vertical: Option<i8>,
    },
}

// Координата в системе проекта, а не в пикселях окна или в transform объекта.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectPoint {
    // Горизонтальная координата относительно центра кадра проекта.
    pub x: f32,
    // Вертикальная координата относительно центра кадра проекта.
    pub y: f32,
}

// Старт pointer-жеста: UI хранит его отдельно от документа, чтобы каждый update был абсолютным.
#[derive(Debug, Clone, PartialEq)]
pub struct CanvasGesture {
    // Клип, который был доступен в момент pointer capture.
    pub clip: ClipId,
    // Семантика ручки, а не её экранный прямоугольник.
    pub operation: CanvasOperation,
    // Точка нажатия в системе проекта.
    pub start_pointer: ProjectPoint,
    // Полный стиль до pointer-жеста: отмена и update не накапливают плавающую погрешность.
    pub start_style: ClipStyle,
}

// Владелец временного canvas-состояния.
#[derive(Debug, Clone, Default)]
pub struct CanvasState {
    // Текущий набор handles и семантика Apply/Cancel.
    mode: CanvasMode,
    // Захваченный pointer, если drag уже начался на допустимой ручке или теле объекта.
    gesture: Option<CanvasGesture>,
    /// Клип, который сейчас обрезают.
    crop_subject: Option<ClipId>,
    /// Как путь проходит через новые точки: выбор человека из настроек.
    pub new_point_bend: Bend,
    /// Что сейчас тянут на пути или точка вращения.
    path_grip: Option<PathGrip>,
    /// Клип, у которого точку вращения попросили показать на кадре.
    pivot_subject: Option<ClipId>,
}

/// За что держат путь.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathHold {
    /// За ключ, который стоит в этот момент клипа.
    Point(Time),
    Whisker(Time, Whisker),
    /// За саму линию: едет весь путь.
    Line,
    /// За точку вращения клипа.
    Pivot,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathGrip {
    pub clip: ClipId,
    pub hold: PathHold,
    /// На сколько то, что держат, отстояло от указателя при нажатии. У линии — где указатель был
    /// в прошлый раз.
    pub offset: MaskVector,
}

impl CanvasState {
    pub const fn path_grip(&self) -> Option<PathGrip> {
        self.path_grip
    }

    pub fn hold_path(&mut self, grip: PathGrip) {
        self.path_grip = Some(grip);
    }

    pub fn release_path(&mut self) {
        self.path_grip = None;
    }

    /// Просили ли показать точку вращения этого клипа.
    pub fn shows_pivot_of(&self, clip: ClipId) -> bool {
        self.pivot_subject == Some(clip)
    }

    pub const fn pivot_subject(&self) -> Option<ClipId> {
        self.pivot_subject
    }

    pub fn show_pivot_of(&mut self, clip: Option<ClipId>) {
        self.pivot_subject = clip;
    }

    // Читаем режим canvas без выдачи изменяемого доступа к его полям.
    pub const fn mode(&self) -> CanvasMode {
        self.mode
    }

    // Входим в crop mode: controller-transaction откроет вызывающий UI action.
    pub fn enter_crop_mode(&mut self, clip: ClipId) {
        self.crop_subject = Some(clip);
        self.mode = CanvasMode::Crop;
        self.gesture = None;
    }

    // Завершаем crop mode после Apply, Cancel, Escape или потери фокуса.
    pub fn finish_crop_mode(&mut self) {
        self.crop_subject = None;
        self.mode = CanvasMode::Transform;
        self.gesture = None;
    }

    pub const fn crop_subject(&self) -> Option<ClipId> {
        self.crop_subject
    }

    // Начинаем pointer capture только после успешного hit-test допустимого объекта.
    pub fn begin_gesture(&mut self, gesture: CanvasGesture) -> bool {
        // Второй указательный жест поверх первого не имеет однозначной стартовой точки.
        if self.gesture.is_some() {
            return false;
        }
        self.gesture = Some(gesture);
        true
    }

    // Отдаём активный снимок gesture для расчёта следующего целевого transform.
    pub fn gesture(&self) -> Option<&CanvasGesture> {
        self.gesture.as_ref()
    }

    // Закрываем только pointer capture; crop transaction остаётся открытым до Apply/Cancel.
    pub fn finish_pointer_gesture(&mut self) {
        self.gesture = None;
    }

    // Полностью сбрасываем временный canvas при замене документа.
    pub fn reset(&mut self) {
        self.finish_crop_mode();
        self.release_path();
        self.pivot_subject = None;
    }
}

// Тесты состояния подтверждают отсутствие скрытого второго gesture и явную crop-сессию.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ids::IdAllocator;

    #[test]
    fn crop_mode_and_pointer_capture_have_independent_lifecycles() {
        let mut ids = IdAllocator::default();
        let clip = ids.clip();
        let mut canvas = CanvasState::default();
        canvas.enter_crop_mode(clip);
        assert_eq!(canvas.mode(), CanvasMode::Crop);
        assert!(canvas.begin_gesture(CanvasGesture {
            clip,
            operation: CanvasOperation::Crop {
                horizontal: Some(-1),
                vertical: None,
            },
            start_pointer: ProjectPoint { x: 0.0, y: 0.0 },
            start_style: ClipStyle::default(),
        }));
        canvas.finish_pointer_gesture();
        assert_eq!(canvas.mode(), CanvasMode::Crop);
        canvas.finish_crop_mode();
        assert_eq!(canvas.mode(), CanvasMode::Transform);
    }
}
