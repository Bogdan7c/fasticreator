#!/bin/bash
# build.sh before|after <папка>: собирает release-программу и замеры к ней и складывает рядом, как их ждёт tools/budgets.
#
#   program       готовая программа: её запускают службой и помощником экспорта
#   engine-tests  замер сцены и задание на экспорт (scene_cost, export_task_for_a_measurement)
#   window-tests  замер кадра окна (window_cost)
#   journal-cost  цена наблюдения; у прежней сборки её нет
#   commit        что собрано
#
# «До» — последний коммит перед блоком 4.Core. Его программа не меняется: заплатка касается только тестов, а часы и кадры замера
# берутся из нынешнего дерева теми же файлами. Новой рабочей копии не заводит: прежние исходники лежат во временной папке.
set -euo pipefail
BEFORE=dc0ddbf4
SHARED=crates/engine/src/cache_making/cost_tests
which=${1:?before или after}; target=${2:?папка, куда сложить сборку}
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$target"; target=$(cd "$target" && pwd)

# build <подкоманда cargo…>: собирает и печатает путь к единственной программе.
build() {
  cargo "$@" --release --locked --message-format=json-render-diagnostics |
    python3 -c 'import json, sys
made = [told["executable"] for told in map(json.loads, sys.stdin) if told.get("executable")]
sys.exit(f"ждали одну программу, а собралось {len(made)}") if len(made) != 1 else print(made[0])'
}

place() { cp --remove-destination "$1" "$target/$2"; }

case $which in
before)
  sources=$(mktemp -d); trap 'rm -rf "$sources"' EXIT
  git -C "$root" archive "$BEFORE" | tar -x -C "$sources"
  mkdir -p "$sources/src/cache_making/cost_tests"
  cp "$root/$SHARED"/*.rs "$sources/src/cache_making/cost_tests/"
  # Папка сборки своя: крейт cargo узнаёт по пути внутри дерева, и в общей прежняя программа молча получила бы нынешние крейты.
  export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}/before"
  cd "$sources"
  patch --quiet -p1 < "$root/tools/budgets/before.patch"
  program=$(build build --bin fasticut); place "$program" program
  tests=$(build test --no-run --bin fasticut); place "$tests" engine-tests; place "$tests" window-tests
  git -C "$root" show -s --format='%h %cs %s' "$BEFORE" > "$target/commit" ;;
after)
  cd "$root"
  program=$(build build --bin fasticreator); place "$program" program
  tests=$(build test --no-run -p engine --lib); place "$tests" engine-tests
  tests=$(build test --no-run -p fasticreator --bin fasticreator); place "$tests" window-tests
  example=$(build build -p media-engine --example journal_cost); place "$example" journal-cost
  { git show -s --format='%h %cs %s' HEAD; git diff --quiet HEAD -- crates src || echo 'с незаписанными правками'; } | paste -sd' ' > "$target/commit" ;;
*) echo "первым словом — before или after" >&2; exit 2 ;;
esac
echo "готово: $target"
