#!/bin/bash
# Проверяет, что записанный голос встаёт туда, где человек его сказал.
#
# Поднимает отдельный звуковой сервер, в котором нет ни колонок, ни микрофона компьютера: звук
# программы возвращается к ней же через виртуальную петлю. Системный звук не затронут.
set -euo pipefail
cd "$(dirname "$0")/.."
box=$(mktemp -d)
children=()
finish() {
    for child in "${children[@]}"; do kill "$child" 2>/dev/null || true; done
    wait 2>/dev/null || true
    rm -rf "$box"
}
trap finish EXIT

cargo test -p media-engine --lib --no-run

mkdir -p "$box/run" "$box/config/pipewire/pipewire.conf.d" "$box/state"
chmod 700 "$box/run"
# В отдельной папке сервер, менеджер и проверка находят друг друга и не видят системных.
export XDG_RUNTIME_DIR="$box/run" XDG_CONFIG_HOME="$box/config" XDG_STATE_HOME="$box/state"
unset DBUS_SESSION_BUS_ADDRESS PIPEWIRE_REMOTE PULSE_SERVER
cat >"$box/config/pipewire/pipewire.conf.d/loop.conf" <<'CONF'
context.objects = [
    { factory = adapter args = {
        factory.name = support.null-audio-sink node.name = loop-speakers
        media.class = Audio/Sink audio.position = [ FL FR ] object.linger = true } }
    { factory = adapter args = {
        factory.name = support.null-audio-sink node.name = loop-microphone
        media.class = Audio/Source/Virtual audio.position = [ FL FR ] object.linger = true } }
]
CONF
pipewire & children+=($!)
sleep 1
# Профиль policy не подключает звуковые карты: микрофону взяться неоткуда.
wireplumber -p policy & children+=($!)
sleep 2
for side in FL FR; do
    pw-link "loop-speakers:monitor_$side" "loop-microphone:input_$side"
done
if pw-link -io | grep -qi alsa; then
    echo "В песочнице нашлась настоящая звуковая карта: проверка остановлена." >&2
    exit 1
fi
for attempt in $(seq "${ATTEMPTS:-3}"); do
    cargo test -p media-engine --lib a_recorded_click -- --ignored --nocapture |
        grep -E 'щелчок|panicked|test result'
done
