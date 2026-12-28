//! Канал со стороны редактора.
use crate::{
    driver,
    end::PipeEnd,
    name::PipeName,
    sign::{NoSign, Sign, is_personal},
    waiting::{Cut, Waited},
};
use interprocess::os::windows::{
    named_pipe::{PipeListenerOptions, pipe_mode::Bytes, tokio::PipeListener},
    security_descriptor::SecurityDescriptor,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use widestring::{U16CStr, u16cstr};

/// Кого пускает канал.
///
/// - `D:P(A;;GA;;;OW)` — всё можно хозяину канала, остальным ничего. Хозяин — пользователь, который его завёл; у программы,
///   запущенной от администратора, это группа администраторов.
/// - `S:(ML;;NWNR;;;ME)` — программе с меньшим уровнем доверия, чем обычный, нельзя ни писать, ни читать, даже если она запущена
///   тем же пользователем: так Windows держит вкладки браузера и другие песочницы.
const ONLY_THE_OWNER: &U16CStr = u16cstr!("D:P(A;;GA;;;OW)S:(ML;;NWNR;;;ME)");

/// Сколько байт канал держит в каждую сторону, пока их не прочли. Не настройка: длинное сообщение подождёт читателя само, а
/// короткий отказ обязан поместиться целиком.
const HELD_BYTES: u32 = 64 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("the name is already taken")]
    Taken,
    /// Папка не внутри личной: кому ещё в неё есть ход, неизвестно.
    #[error("the folder {} is not inside the personal folder of this user", .0.display())]
    NotPrivate(PathBuf),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl From<NoSign> for OpenError {
    fn from(why: NoSign) -> Self {
        match why {
            NoSign::Taken => Self::Taken,
            NoSign::Io(error) => Self::Io(error),
        }
    }
}

/// Открытый канал: принимает подключения, пока его не остановят.
pub struct Listener {
    pipes: PipeListener<Bytes, Bytes>,
    over: Cut,
}

/// Открывает канал и кладёт файл `path`, по которому его найдут. Папку заводит, если её нет.
///
/// Закрывают в обратном порядке: сначала отпускают файл, потом канал. Тогда всё время, пока файл держат, канал под этим именем —
/// наш, и клиент вправе этому верить.
pub fn open(path: &Path) -> Result<(Listener, Sign), OpenError> {
    let folder = path.parent().unwrap_or(Path::new("."));
    make_private(folder)?;
    let name = PipeName::fresh()?;
    let listener = Listener::named(&name)?;
    Ok((listener, Sign::put(path, &name)?))
}

/// Чужих прав не меняет и снаружи личной папки ничего не заводит.
fn make_private(folder: &Path) -> Result<(), OpenError> {
    let folder = std::path::absolute(folder)?;
    let is_inside = |place: &Path| match is_personal(place)? {
        true => Ok(()),
        false => Err(OpenError::NotPrivate(folder.clone())),
    };
    if let Some(standing) = folder.ancestors().find(|place| place.exists()) {
        is_inside(standing)?;
    }
    fs::create_dir_all(&folder)?;
    is_inside(&folder)
}

impl Listener {
    fn named(name: &PipeName) -> io::Result<Self> {
        let _driver = driver::enter()?;
        let options = PipeListenerOptions::new()
            .path(name.as_str())
            .security_descriptor(Some(SecurityDescriptor::deserialize(ONLY_THE_OWNER)?))
            // Подключения с других компьютеров система отклоняет сама.
            .accept_remote(false)
            .input_buffer_size_hint(HELD_BYTES)
            .output_buffer_size_hint(HELD_BYTES);
        Ok(Self {
            // Имя, которое уже кем-то занято, система здесь не отдаёт: канал обязан быть первым.
            pipes: options.create_tokio_duplex::<Bytes>()?,
            over: Cut::default(),
        })
    }

    /// Ждёт одного подключения. `None` — канал остановили.
    pub fn accept(&self) -> io::Result<Option<PipeEnd>> {
        let _driver = driver::enter()?;
        match self.over.wait(None, self.pipes.accept()) {
            Waited::Done(accepted) => Ok(Some(PipeEnd::over(accepted?))),
            Waited::Late | Waited::Cut => Ok(None),
        }
    }

    /// Будит того, кто ждёт подключения: больше их не будет.
    pub fn stop(&self) {
        self.over.cut();
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// Имя занял кто-то раньше нас. Вторым хозяином канала редактор не станет: его гости попадали бы и к чужому.
    #[test]
    fn a_taken_name_is_never_shared() {
        let name = PipeName::fresh().unwrap();
        let first = Listener::named(&name).unwrap();
        assert!(Listener::named(&name).is_err());
        drop(first);
        Listener::named(&name).unwrap();
    }
}
