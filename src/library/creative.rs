//! Словарь creative panels без egui и без закрытых сторонних каталогов.
//!
//! Панель читает эти provider definitions, но не получает готовые «демокарточки» под разными
//! вкладками. Каждый entry имеет назначение, capability и честный execution status. Реальные
//! каталоги, ML и marketplace могут позже заменить provider, не меняя модель документа.

use crate::library::LibraryTab;
use crate::model::creative::{EffectKind, TransitionKind};
use crate::model::time::{TICKS_PER_SECOND, Time};

/// Длительность создаваемого вручную text/subtitle клипа. Это named editor default, не число UI.
pub const DEFAULT_TEXT_DURATION: Time = Time::from_ticks(3 * TICKS_PER_SECOND);
/// Консервативная длительность test transition: модель всё равно проверит запас обеих сторон.
pub const DEFAULT_TRANSITION_DURATION: Time = Time::from_ticks(TICKS_PER_SECOND / 2);

/// Состояние загрузки одного provider. Все панели умеют показать каждую ветку, не только Ready.
// В production provider сейчас отдаёт Ready/Empty, но остальные состояния — часть контракта
// внешнего каталога и покрыты unit-тестом до его подключения.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderStatus {
    Loading,
    Empty,
    Ready,
    Error { reason: &'static str },
    Unavailable { reason: &'static str },
}

/// Что разрешает provider. Отсутствующая возможность — причина disabled control, а не no-op.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderCapabilities {
    pub can_create_text: bool,
    pub can_add_effect: bool,
    pub can_add_transition: bool,
    pub synthetic_preview_only: bool,
}

impl ProviderCapabilities {
    pub const NONE: Self = Self {
        can_create_text: false,
        can_add_effect: false,
        can_add_transition: false,
        synthetic_preview_only: false,
    };
}

/// Уникальный entry одной creative панели. Это не универсальный effect schema и не название файла.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreativeEntry {
    ManualText,
    ManualSubtitle,
    /// Контракт auto-caption с заранее названным synthetic output; ML не вызывается.
    AutoCaptionMock,
    TestTint,
    TestMonochrome,
    TestVignette,
    TestCrossfade,
}

impl CreativeEntry {
    pub const fn label(self) -> &'static str {
        match self {
            Self::ManualText => "Manual title",
            Self::ManualSubtitle => "Manual subtitle",
            Self::AutoCaptionMock => "Auto captions (synthetic mock)",
            Self::TestTint => "Test tint",
            Self::TestMonochrome => "Test monochrome",
            Self::TestVignette => "Test vignette",
            Self::TestCrossfade => "Test crossfade",
        }
    }

    pub const fn detail(self) -> &'static str {
        match self {
            Self::ManualText => "Creates an editable title with timeline range and text style.",
            Self::ManualSubtitle => "Creates an editable manual subtitle.",
            Self::AutoCaptionMock => "Task contract result only — no speech model is run.",
            Self::TestTint | Self::TestMonochrome | Self::TestVignette => {
                "Saved setting · synthetic preview only · renderer unavailable."
            }
            Self::TestCrossfade => {
                "Saved boundary setting · synthetic preview only · renderer unavailable."
            }
        }
    }

    pub fn effect_kind(self) -> Option<EffectKind> {
        match self {
            Self::TestTint => Some(EffectKind::TestTint {
                strength_percent: 35,
            }),
            Self::TestMonochrome => Some(EffectKind::TestMonochrome),
            Self::TestVignette => Some(EffectKind::TestVignette {
                strength_percent: 40,
            }),
            _ => None,
        }
    }

    pub const fn transition_kind(self) -> Option<TransitionKind> {
        match self {
            Self::TestCrossfade => Some(TransitionKind::TestCrossfade),
            _ => None,
        }
    }
}

/// Готовое описание provider без UI и без mutable document state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreativeCatalog {
    pub provider_label: &'static str,
    pub status: ProviderStatus,
    pub capabilities: ProviderCapabilities,
    pub entries: &'static [CreativeEntry],
}

const TEXT_ENTRIES: &[CreativeEntry] = &[CreativeEntry::ManualText];
const SUBTITLE_ENTRIES: &[CreativeEntry] = &[
    CreativeEntry::ManualSubtitle,
    CreativeEntry::AutoCaptionMock,
];
const EFFECT_ENTRIES: &[CreativeEntry] = &[CreativeEntry::TestTint];
const FILTER_ENTRIES: &[CreativeEntry] =
    &[CreativeEntry::TestMonochrome, CreativeEntry::TestVignette];
const TRANSITION_ENTRIES: &[CreativeEntry] = &[CreativeEntry::TestCrossfade];

/// Возвращаем отдельный provider для каждой вкладки. Media/Audio после provider-header рисуют
/// document cards, а остальные вкладки — собственные typed entries.
pub const fn catalog(tab: LibraryTab) -> Option<CreativeCatalog> {
    match tab {
        LibraryTab::Media => Some(CreativeCatalog {
            provider_label: "Project media",
            status: ProviderStatus::Ready,
            capabilities: ProviderCapabilities::NONE,
            entries: &[],
        }),
        LibraryTab::Audio => Some(CreativeCatalog {
            provider_label: "Project audio",
            status: ProviderStatus::Ready,
            capabilities: ProviderCapabilities::NONE,
            entries: &[],
        }),
        LibraryTab::Text => Some(CreativeCatalog {
            provider_label: "Built-in text",
            status: ProviderStatus::Ready,
            capabilities: ProviderCapabilities {
                can_create_text: true,
                can_add_effect: false,
                can_add_transition: false,
                synthetic_preview_only: false,
            },
            entries: TEXT_ENTRIES,
        }),
        LibraryTab::Subtitles => Some(CreativeCatalog {
            provider_label: "Caption task contract",
            status: ProviderStatus::Ready,
            capabilities: ProviderCapabilities {
                can_create_text: true,
                can_add_effect: false,
                can_add_transition: false,
                synthetic_preview_only: true,
            },
            entries: SUBTITLE_ENTRIES,
        }),
        LibraryTab::Graphics => Some(CreativeCatalog {
            provider_label: "Graphics provider",
            status: ProviderStatus::Empty,
            capabilities: ProviderCapabilities::NONE,
            entries: &[],
        }),
        LibraryTab::Effects => Some(CreativeCatalog {
            provider_label: "Typed test effects",
            status: ProviderStatus::Ready,
            capabilities: ProviderCapabilities {
                can_create_text: false,
                can_add_effect: true,
                can_add_transition: false,
                synthetic_preview_only: true,
            },
            entries: EFFECT_ENTRIES,
        }),
        LibraryTab::Filters => Some(CreativeCatalog {
            provider_label: "Typed test filters",
            status: ProviderStatus::Ready,
            capabilities: ProviderCapabilities {
                can_create_text: false,
                can_add_effect: true,
                can_add_transition: false,
                synthetic_preview_only: true,
            },
            entries: FILTER_ENTRIES,
        }),
        LibraryTab::Transitions => Some(CreativeCatalog {
            provider_label: "Typed test transitions",
            status: ProviderStatus::Ready,
            capabilities: ProviderCapabilities {
                can_create_text: false,
                can_add_effect: false,
                can_add_transition: true,
                synthetic_preview_only: true,
            },
            entries: TRANSITION_ENTRIES,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creative_tabs_have_distinct_entries_and_explicit_statuses() {
        let text = catalog(LibraryTab::Text).expect("text provider");
        let subtitles = catalog(LibraryTab::Subtitles).expect("subtitle provider");
        let graphics = catalog(LibraryTab::Graphics).expect("graphics provider");
        let media = catalog(LibraryTab::Media).expect("media provider");

        assert_eq!(text.entries, &[CreativeEntry::ManualText]);
        assert!(subtitles.entries.contains(&CreativeEntry::AutoCaptionMock));
        assert_eq!(graphics.status, ProviderStatus::Empty);
        assert_eq!(media.provider_label, "Project media");
        assert_ne!(text.entries, subtitles.entries);
    }

    #[test]
    fn error_loading_and_unavailable_statuses_remain_representable() {
        let statuses = [
            ProviderStatus::Loading,
            ProviderStatus::Empty,
            ProviderStatus::Ready,
            ProviderStatus::Error {
                reason: "provider failed",
            },
            ProviderStatus::Unavailable {
                reason: "no executor",
            },
        ];
        assert_eq!(statuses.len(), 5);
    }
}
