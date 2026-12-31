//! Файл шаблона: ZIP, в котором лежат опись, монтаж, картинки и шрифты.
//!
//! ```text
//! template.json    опись: номер, издание, что приложено
//! project.json     монтаж с одним клипом
//! media/<отпечаток>.png
//! fonts/<отпечаток>.ttf
//! ```
//!
//! Файл приходит от чужих людей, поэтому имена внутри архива не становятся путями на диске, размеры
//! проверяются при распаковке, а содержимое сверяется с отпечатком в имени.
mod manifest;
mod names;
mod print;
mod read;
#[cfg(test)]
mod tests;
mod write;

pub use manifest::{AttachedFile, AttachedFont, Folder, Manifest, NotAFileName};
pub use names::{EXTENSION, EXTENSIONS, is_template};
pub use print::{Print, print_of};
pub use read::{Limits, ReadError, TemplateFile};
pub use write::{Attachment, WriteError, write};
