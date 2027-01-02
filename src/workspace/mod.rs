//! Настройки программы и память окна. Проекта здесь нет: его файл о них не знает.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `home` | Единственный хозяин настроек: кто бы их ни менял, дорога одна. Файл, рассказ клиентам, чужие правки |
//! | `settings` | Сами настройки: каждое поле описано тут же, на месте |
//! | `memory` | Каким оставили окно: наружу не отдаётся |
//! | `registry` | Имена, места в файле, пределы и исходные значения, взятые у полей |
//! | `store`, `patch` | Файл `workspace.toml`: разбор по ключам и правка поверх того, что в нём лежит |
//! | `port` | Настройки для чужих программ: `settings.list`, `settings.get`, `settings.set`, `settings.reset` |
//! | `asked` | Как считать для чужих программ: спрашивают в миг просьбы |
//! | `window` | Рабочее место окна: панели, масштаб и его память |
//! | `words` | Беда с файлом словами: одна на окно и службу |
//! | `limits`, `auto_layout` | Геометрия компоновки: числа без egui |
//! | остальные | Разделы настроек |
//!
//! Новая настройка — это поле с описанием внутри `described!`. Реестр, файл, пределы и чужие программы узнают о ней сами.
mod asked;
pub mod auto_layout;
/// Что редактор помнит о себе.
pub mod black_box;
mod black_box_file;
mod charts;
mod facts;
mod history;
mod home;
pub mod limits;
mod memory;
pub mod noise;
pub mod notes;
pub mod object_masks;
pub mod occupied;
pub mod originals;
mod patch;
mod port;
/// Лёгкие копии тяжёлых файлов.
pub mod proxies;
pub mod recent;
mod recent_presence;
mod registry;
pub mod render_cache;
pub mod settings;
pub mod smooth;
pub mod sound_graphs;
pub mod storage;
pub mod store;
mod tables;
mod templates;
pub mod tracking;
mod variants;
mod window;
mod words;

#[cfg(test)]
mod file_tests;
#[cfg(test)]
mod tests;

pub use crate::preferences::{
    DetailSettings, FrameFormatSettings, FrameSnapSettings, KeepCare, ProxyWish, RecordingSettings,
    UnsavedWorkSettings, VoiceSettings, scopes,
};
pub use asked::{as_asked, chosen_in};
pub use black_box::{BlackBoxSettings, Detail, usual_folder as usual_diagnostics_folder};
pub use facts::facts_for_report;
pub use home::{SettingsHome, SettingsKeeper};
pub use limits::{PanelPlan, PanelRequest, PanelVisibility};
pub use memory::{KeyPanelView, PanelId, WindowMemory};
pub use noise::NoiseSettings;
pub use notes::{NoteGrid, NotesView};
pub use object_masks::{CutoutOrder, ObjectMaskSettings};
pub use occupied::{OccupiedChoice, OccupiedSettings};
pub use originals::OriginalsSettings;
pub use port::SettingsPort;
pub use proxies::{ProxyChoice, ProxyMeasure, ProxySettings, ProxySize};
#[cfg(test)]
pub(crate) use registry::changed as changed_settings;
#[cfg(test)]
pub(crate) use registry::settings as every_setting;
pub use registry::{Setting, find as setting_named};
pub use render_cache::{FrameChoice, FrameScale, RenderCacheSettings};
#[cfg(test)]
pub(crate) use settings::PitchSettings;
pub use settings::{UiScale, WorkspaceSettings};
pub use smooth::SmoothSettings;
pub use storage::{KeepFor, StorageSettings};
pub use store::{WorkspaceError, WorkspaceStore};
pub use tracking::{DropPlace, HiddenFace, NetworkUse, TrackingSettings};
pub use variants::VariantSettings;
pub use window::{PanelSlot, Workspace, WorkspaceAction, panel_axis_size};
pub use words::{complaint_detail, complaint_line, complaint_text};
