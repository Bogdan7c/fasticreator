//! Личности проектов из случайных чисел системы.
use crate::model::identity::{IdentitySource, ProjectId};

/// Сколько бит в случайном начале счёта событий: вместе с самими событиями число остаётся точным и у клиента на JavaScript.
/// Не настройка: это предел точности чужих чисел.
const COUNT_START_BITS: u32 = 52;

/// Случайное начало счёта событий этого запуска: номер, запомненный при прошлом, в нынешний счёт не попадёт.
pub(crate) fn random_count_start() -> u64 {
    let bits = SystemIdentities.bits();
    // Ноль означал бы «ничего не видел», поэтому счёт начинают не ниже единицы.
    (bits >> (u128::BITS - COUNT_START_BITS)) as u64 | 1
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SystemIdentities;

impl SystemIdentities {
    #[expect(
        clippy::expect_used,
        reason = "без случайных чисел системы программа не дошла бы сюда: они нужны и таблицам стандартной библиотеки"
    )]
    fn bits(self) -> u128 {
        let mut bits = [0; 16];
        getrandom::fill(&mut bits).expect("система не даёт случайных чисел");
        u128::from_le_bytes(bits)
    }
}

impl IdentitySource for SystemIdentities {
    fn fresh(&self) -> ProjectId {
        ProjectId::from_random(self.bits())
    }
}
