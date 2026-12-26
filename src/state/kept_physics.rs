//! Посчитанная впрок физика открытого монтажа: что с ней сейчас и чем можно помочь.

/// Куда идёт запись.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeptPhysicsPlace {
    /// Кеш этого компьютера.
    Cache,
    /// Папка рядом с проектом.
    Project,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeptPhysicsView {
    /// Есть ли у проекта файл: рядом с несохранённым класть нечего.
    pub is_project_saved: bool,
    /// Что пишется прямо сейчас и какая доля готова.
    pub working: Option<(KeptPhysicsPlace, f32)>,
    pub is_prepared: bool,
    /// Сколько байтов занимает верный расчёт рядом с проектом.
    pub kept: Option<u64>,
    /// Рядом с проектом лежит расчёт прежнего вида этого монтажа. Его не показывают.
    pub is_outdated: bool,
    /// Почему прошлая запись не вышла.
    pub problem: Option<String>,
}
