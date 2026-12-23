//! Чем снят файл. По этому выбору рендер проявляет его картинку.
use color::Profile;

/// Профиль цвета источника: один на файл, поэтому все его клипы выглядят одинаково.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SourceColor {
    /// Верить отметкам самого файла: обычное видео, HDR или картинка.
    #[default]
    AsRecorded,
    /// Профиль назвала камера или выбрал человек.
    Profile(Profile),
}

impl SourceColor {
    pub const fn label(self) -> &'static str {
        match self {
            Self::AsRecorded => "From file",
            Self::Profile(profile) => profile.label(),
        }
    }

    /// Профиль для движка; `None` — картинка по отметкам файла.
    pub const fn profile(self) -> Option<Profile> {
        match self {
            Self::AsRecorded => None,
            Self::Profile(profile) => Some(profile),
        }
    }
}
