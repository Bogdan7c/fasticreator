//! Имя канала. Пространство имён каналов у компьютера одно на всех, и занять в нём можно любое свободное имя. Поэтому своё —
//! случайное, а узнают его из файла ([`Sign`](crate::Sign)).
use std::{fmt, io};

/// Начало имени — часть договора с чужими программами, а не настройка: по нему видно, чей это канал.
const START: &str = r"\\.\pipe\fasticreator-";
/// Сколько случайных байт в имени: подобрать его заранее нельзя.
const RANDOM_BYTES: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PipeName(String);

impl PipeName {
    pub fn fresh() -> io::Result<Self> {
        let mut bytes = [0; RANDOM_BYTES];
        getrandom::fill(&mut bytes).map_err(io::Error::other)?;
        let ending: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        Ok(Self(format!("{START}{ending}")))
    }

    /// `None` — это не имя нашего канала. Другого клиент не откроет: на чужое имя, на файл и на другой компьютер эта строка
    /// указать не может.
    pub fn read(text: &str) -> Option<Self> {
        let ending = text.strip_prefix(START)?;
        let is_ours = ending.len() == RANDOM_BYTES * 2
            && ending
                .bytes()
                .all(|one| matches!(one, b'0'..=b'9' | b'a'..=b'f'));
        is_ours.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PipeName {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_name_is_random_and_reads_back() {
        let (one, other) = (PipeName::fresh().unwrap(), PipeName::fresh().unwrap());
        assert_ne!(one, other);
        assert_eq!(PipeName::read(one.as_str()), Some(one));
    }

    #[test]
    fn only_a_local_pipe_of_ours_is_a_name() {
        let ending = "0123456789abcdef0123456789abcdef";
        assert!(PipeName::read(&format!("{START}{ending}")).is_some());
        for foreign in [
            String::new(),
            ending.to_owned(),
            START.to_owned(),
            format!(r"\\evil\pipe\fasticreator-{ending}"),
            format!(r"\\.\pipe\other-{ending}"),
            format!("{START}{ending}0"),
            format!(r"{START}..\..\{ending}"),
            format!("{START}{}", ending.to_uppercase()),
            format!("{START}{ending}\n"),
        ] {
            assert_eq!(PipeName::read(&foreign), None, "{foreign}");
        }
    }
}
