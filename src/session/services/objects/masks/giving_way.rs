//! Счёт, который уступает видеокарту глазам, а плёнки — экспорту.
use crate::session::works::underway::{Eyes, Underway};
use media_engine::error::EngineError;
use std::{cell::Cell, time::Duration};

/// Считает `count`, спрашивая перед каждым кадром, нужно ли ещё. Пока человек смотрит показ, вопрос висит, и счёт стоит. Начался экспорт — счёт бросают вместе с открытыми
/// файлами, ждут конца и зовут снова: посчитанное лежит на диске, и продолжают с того же кадра. [`EngineError::Cancelled`] — велели остановиться.
///
/// Покоя руки не ждут: маску видно прямо под ней.
pub(super) fn giving_way<T>(
    underway: &Underway<'_>,
    mut count: impl FnMut(&dyn Fn() -> bool) -> Result<T, EngineError>,
) -> Result<T, EngineError> {
    loop {
        if !underway.wait_until_free(Duration::ZERO) {
            return Err(EngineError::Cancelled);
        }
        let is_exporting = Cell::new(false);
        let is_wanted = || {
            // Ждут и чужую очередь нейросетей, и плёнку: каждый вопрос — признак жизни.
            underway.step();
            match underway.wait_for_eyes() {
                Eyes::Free => true,
                Eyes::Exporting => {
                    is_exporting.set(true);
                    false
                }
                Eyes::Stop => false,
            }
        };
        match count(&is_wanted) {
            Err(EngineError::Cancelled) if is_exporting.get() => {}
            outcome => return outcome,
        }
    }
}
