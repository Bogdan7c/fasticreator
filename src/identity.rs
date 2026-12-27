//! Личности проектов из случайных чисел системы.
use crate::model::identity::{IdentitySource, ProjectId};

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SystemIdentities;

impl IdentitySource for SystemIdentities {
    #[expect(
        clippy::expect_used,
        reason = "без случайных чисел системы программа не дошла бы сюда: они нужны и таблицам стандартной библиотеки"
    )]
    fn fresh(&self) -> ProjectId {
        let mut bits = [0; 16];
        getrandom::fill(&mut bits).expect("система не даёт случайных чисел");
        ProjectId::from_random(u128::from_le_bytes(bits))
    }
}
