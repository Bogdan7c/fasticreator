//! Посчитанная физика открытого монтажа: что с ней сейчас и чем можно помочь.

/// Чего физике не хватает, чтобы её можно было сохранить.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicsNeeds {
    /// Предмет, о который стукаются, ещё вырезают.
    Outline,
    /// Ещё ищут, что проходит перед клипом.
    Cover,
    /// Ещё убирают тряску.
    SteadyPath,
}

/// Чем сейчас заняты.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeptPhysicsWork {
    /// Рисуют готовые кадры того места, где всё падает.
    Frames,
    /// Пишут файл рядом с проектом.
    File,
    /// Просили записать, но сперва ждут вот этого. Доля — его, а не файла.
    Waits { needs: PhysicsNeeds, clip: String },
}

/// Что лежит рядом с проектом.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum KeptPhysicsFiles {
    /// Ещё смотрят. Прежний ответ был о другом монтаже, и за нынешний его не выдают.
    #[default]
    Checking,
    /// Ничего от этого монтажа.
    Nothing,
    /// Верный расчёт и сколько байтов он занимает.
    Kept(u64),
    /// Он же, но записан для прежнего вида предметов: на другом компьютере его не узнают.
    ForFormerLook,
    /// Файл испорчен, и играет не он.
    Damaged,
    /// То же, а считали его на другом компьютере: посчитанное здесь выйдет немного иначе.
    DamagedFromElsewhere,
    /// Диск его сейчас не отдаёт.
    Unreadable,
    /// Не прочиталась сама папка, и есть ли в ней что-нибудь, неизвестно.
    FolderUnreadable,
    /// Только расчёт другого вида этого монтажа. Его не показывают.
    Outdated,
    /// Верный расчёт остался рядом с прежним файлом проекта.
    LeftBehind,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeptPhysicsView {
    /// Есть ли у проекта файл: рядом с несохранённым класть нечего.
    pub is_project_saved: bool,
    /// Что делается прямо сейчас и какая доля готова.
    pub working: Option<(KeptPhysicsWork, f32)>,
    /// Всё место, где что-то падает, уже нарисовано впрок.
    pub is_prepared: bool,
    pub files: KeptPhysicsFiles,
    /// Физика нужна и другой ветке: удалить её всё равно — отдельное решение.
    pub is_shared: bool,
    /// Почему прошлая просьба не вышла.
    pub problem: Option<String>,
}
