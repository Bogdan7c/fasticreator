#!/bin/sh
# Ставит собранный редактор только для текущего пользователя: программу, ярлык, значок и тип файла проекта.
# Сначала: cargo build --release. Убрать: packaging/linux/install.sh --remove
set -eu
cd "$(dirname "$0")/../.."
own="${XDG_DATA_HOME:-$HOME/.local/share}"
program="$HOME/.local/bin/fasticreator"
shortcut="$own/applications/fasticreator.desktop"
icon="$own/icons/hicolor/scalable/apps/fasticreator.svg"
kind="$own/mime/packages/fasticreator.xml"

if [ "${1:-}" = "--remove" ]; then
  rm -f "$program" "$shortcut" "$icon" "$kind"
else
  install -Dm755 target/release/fasticreator "$program"
  install -Dm644 packaging/linux/fasticreator.desktop "$shortcut"
  install -Dm644 packaging/linux/fasticreator.svg "$icon"
  install -Dm644 packaging/linux/fasticreator.xml "$kind"
fi
# Списки рабочего стола обновляются сами; команды только ускоряют это, и есть они не везде.
if command -v update-mime-database >/dev/null; then update-mime-database "$own/mime"; fi
if command -v update-desktop-database >/dev/null; then update-desktop-database "$own/applications"; fi
