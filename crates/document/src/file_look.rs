//! Права и владелец файла. Программа заменяет файлы целиком, и новый обязан выглядеть как прежний: иначе в общей папке первая же
//! запись отобрала бы проект у всех, кто работал с ним до нас.
use std::fs::{File, Metadata};

/// Даёт `file` права прежнего файла и, где система разрешает, его владельца и группу. Отказать здесь не в чем: содержимое важнее,
/// а менять владельца обычному пользователю и не дают.
#[cfg(unix)]
pub fn take_after(file: &File, former: &Metadata) {
    use std::{
        fs::Permissions,
        os::unix::fs::{MetadataExt as _, PermissionsExt as _, fchown},
    };
    let Ok(now) = file.metadata() else {
        return;
    };
    let has_group = now.gid() == former.gid() || fchown(file, None, Some(former.gid())).is_ok();
    if now.uid() != former.uid() {
        // Удаётся только администратору.
        let _ = fchown(file, Some(former.uid()), None);
    }
    let mode = former.mode() & 0o777;
    let mode = if has_group {
        mode
    } else {
        // Группа другая, и прав прежней ей не положено: пусть будет как у всех остальных.
        (mode & !0o070) | ((mode & 0o007) << 3)
    };
    // Диск мог прав и не знать вовсе.
    let _ = file.set_permissions(Permissions::from_mode(mode));
}

/// Здесь права новому файлу раздаёт папка.
#[cfg(not(unix))]
pub fn take_after(_: &File, _: &Metadata) {}
