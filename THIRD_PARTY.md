# Чужие материалы в Fasticreator

Код Fasticreator распространяется по MIT ([LICENSE](LICENSE)). Всё перечисленное ниже принадлежит своим авторам и
раздаётся по своим лицензиям: MIT корневого `LICENSE` на это не распространяется.

Репозиторий открыт вместе с историей, поэтому здесь перечислено и то, чего в нынешней версии уже нет.

## В нынешней версии

### Веса нейросетей (`crates/neural/models/`)

| Файл | Сеть и источник | Автор | Лицензия | Что изменено |
| --- | --- | --- | --- | --- |
| `between/weights.safetensors` | [Practical-RIFE](https://github.com/hzwer/Practical-RIFE) 4.25 | hzwer, Copyright (c) 2021 | MIT, [`between/LICENSE-MIT`](crates/neural/models/between/LICENSE-MIT) | половинная точность, убраны части для обучения |
| `faces/weights.safetensors` | YuNet, `face_detection_yunet_2023mar.onnx` | Shiqi Yu, Copyright (c) 2020 | MIT, [`faces/LICENSE-MIT`](crates/neural/models/faces/LICENSE-MIT) | половинная точность, переставлены цветовые каналы, выходные слои объединены |
| `voice/weights.safetensors` | [DeepFilterNet3](https://github.com/Rikorose/DeepFilterNet/raw/main/models/DeepFilterNet3_onnx.tar.gz) | Hendrik Schröter, Copyright (c) 2021 | MIT или Apache-2.0, [`voice/LICENSE-MIT`](crates/neural/models/voice/LICENSE-MIT) | переведено из ONNX в safetensors половинной точности |
| `detail/small.safetensors` | [2xNomosUni_compact_otf_medium](https://openmodeldb.info/models/2x-NomosUni-compact-otf-medium) | Philip Hofmann (helaman) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | половинная точность |
| `detail/best.safetensors` | [4xNomos2_realplksr_dysample](https://openmodeldb.info/models/4x-Nomos2-realplksr-dysample) | Philip Hofmann (helaman) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | половинная точность |
| `detail/fast.safetensors` | [Real-ESRGAN](https://github.com/xinntao/Real-ESRGAN): `realesr-general-x4v3` и `realesr-general-wdn-x4v3` | Xintao Wang и соавторы, Copyright (c) 2021 | BSD-3-Clause, [`detail/LICENSE-BSD-3`](crates/neural/models/detail/LICENSE-BSD-3) | две версии смешаны поровну, половинная точность |

Остальные файлы весов в `crates/neural/models/` (`tiny*`, `model.*`, `reference.safetensors`, `answer.safetensors`) —
крошечные сети со случайными весами и ответы на нарисованных формулой кадрах. Их пишут скрипты `reference.py` рядом.
`crates/neural/tests/voice_reference.safetensors` — синтетический звук и его обработка сетью DeepFilterNet3, записей
людей там нет.

Для эталонов скрипты `reference.py` запускают программы авторов сетей (Depth Anything 3, ViTMatte, MoGe, EdgeTAM,
Whisper и wav2vec 2.0 из transformers). У Practical-RIFE, SRVGGNetCompact, RealPLKSR и YuNet устройство сети
переписано прямо в `reference.py`. Устройство сетей повторено и в шейдерах. Сами чужие программы в репозиторий не
входят.

### Шрифты

| Файл | Шрифт | Правообладатель | Лицензия |
| --- | --- | --- | --- |
| `crates/lettering/fonts/InterVariable.ttf` | [Inter](https://github.com/rsms/inter) | Copyright (c) 2016 The Inter Project Authors | SIL OFL 1.1, [`Inter-LICENSE.txt`](crates/lettering/fonts/Inter-LICENSE.txt) |
| `src/theme/fonts/JetBrainsMono-Regular.ttf` | [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) | Copyright 2020 The JetBrains Mono Project Authors | SIL OFL 1.1, [`JetBrainsMono-LICENSE.txt`](src/theme/fonts/JetBrainsMono-LICENSE.txt) |

Шрифты нельзя продавать отдельно от программы. Их лицензия должна идти вместе с файлами.

### Цвет

Пространство Oklab и его матрицы (`crates/color`, шейдеры) — Björn Ottosson, 2020.

### Значки

[Lucide](https://lucide.dev) 1.96.0 (`crates/fasticreator-ui/icons/lucide/`) — Copyright (c) Lucide Icons and Contributors, лицензия ISC; часть
значков происходит из Feather, Copyright (c) Cole Bemis, лицензия MIT. Текст обеих лежит рядом со значками.

## Только в истории

Этих файлов нет в нынешней версии. У копий чужих библиотек текст лицензии лежит в их папке в каждом коммите, где
они есть.

### Изменённые копии чужих библиотек (`crates/*-patch`)

Удалены коммитом «Новый движок на FFmpeg 9.1». Это опубликованные на crates.io версии с правками; что и зачем
менялось, записано в `docs/engine-preparation/reference/fastiplayer/docs/dependency-patches.toml` из той же истории.

| Папка | Библиотека | Авторы | Лицензия |
| --- | --- | --- | --- |
| `cros-codecs-patch` | [cros-codecs](https://github.com/chromeos/cros-codecs) 0.0.6 | Copyright 2022 The ChromiumOS Authors | BSD-3-Clause, `LICENSE` в папке |
| `cros-libva-patch` | [cros-libva](https://github.com/chromeos/cros-libva) 0.0.12 | Copyright 2022 The ChromiumOS Authors | BSD-3-Clause, `LICENSE` в папке |
| `symphonia-codec-aac-patch` | [Symphonia](https://github.com/pdeljanov/Symphonia) 0.6.0, AAC (перенесён из [NihAV](https://nihav.org/) с разрешения Kostya Shishkov) | Philip Deljanov, Kostya Shishkov | [MPL-2.0](https://mozilla.org/MPL/2.0/), `LICENSE` в папке |
| `symphonia-format-caf-patch` | Symphonia 0.6.0, CAF | Ian Hobson, Philip Deljanov | MPL-2.0, `LICENSE` в папке |
| `symphonia-format-isomp4-patch` | Symphonia 0.6.0, ISO/MP4 | Philip Deljanov | MPL-2.0, `LICENSE` в папке |
| `symphonia-format-mkv-patch` | Symphonia 0.6.0, MKV/WebM | Dariusz Niedoba, Philip Deljanov | MPL-2.0, `LICENSE` в папке |
| `wayland-scanner-patch` | [wayland-scanner](https://github.com/smithay/wayland-rs) 0.31.10 | Copyright (c) 2015 Elinor Berger | MIT, `LICENSE.txt` в папке |

Файлы Symphonia и правки в них остаются под MPL-2.0; их исходный текст — это сами файлы в истории.

Внутри этих копий есть заимствования, тексты лицензий которых в репозиторий не клались:

- `cros-libva-patch/src/lib.rs` — тестовые данные картинки из
  [`mpeg2vldemo.cpp` (libva-utils, Intel)](https://github.com/intel/libva-utils/blob/master/decode/mpeg2vldemo.cpp);
- `wayland-scanner-patch/src/token.rs` — фрагменты из
  [syn](https://github.com/dtolnay/syn/blob/362ee2d02df3f1b2e74c7b7a4cf2ed3c106404c9/src/lit.rs#L1062-L1167)
  (David Tolnay).

### Тестовое видео

| Что | Откуда | Лицензия |
| --- | --- | --- |
| `crates/symphonia-format-isomp4-patch/fixtures/smooth-piff/` | фрагменты фильма Tears of Steel, (CC) Blender Foundation, [mango.blender.org](https://mango.blender.org/sharing/); взяты с [демо-сервера Unified Streaming](https://demo.unified-streaming.com/k8s/features/stable/video/tears-of-steel/tears-of-steel.ism/Manifest) без изменения содержимого | [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/), `PROVENANCE.md` в папке |
| `cros-codecs-patch/src/codec/h265/test_data/bbb.h265` | кадры фильма Big Buck Bunny, (c) Blender Foundation; по `README.md` рядом — из тестовых данных Chromium | фильм — CC BY 3.0 |
| прочие ролики в `cros-codecs-patch/src/codec/*/test_data/` (`test-25fps.*`, `bear.h265`, `resolution_change_500frames-vp9.ivf`, `vp90-2-10-show-existing-frame*`) | тестовые данные Chromium и libvpx: так они названы в `README.md` рядом (у папки AV1 такой записи нет) | отдельной записи нет; лежат в составе cros-codecs (BSD-3-Clause) |
| `cros-codecs-patch/src/test_data/puppets-*.yuv`, `cros-libva-patch/src/test_frame.nv12` | тестовые кадры из состава библиотек | в составе этих библиотек (BSD-3-Clause) |

### Прежние значки

До декабря 2026 года часть значков (`crates/fasticreator-ui/src/glyphs/`) подгонялась под значки CapCut Desktop: редактор начинался как
повторение его интерфейса. Дизайн тех значков принадлежит ByteDance, лицензия MIT на него не распространяется: не берите их в свои
проекты. CapCut и ByteDance с этим редактором не связаны.

### Прочее

- Inter раньше лежал в `src/theme/fonts/` вместе с `Inter-LICENSE.txt` (SIL OFL 1.1).
- Ядро проигрывателя, перенесённое из [fastiplayer](https://github.com/Bogdan7c/fastiplayer) того же автора, — MIT,
  Copyright (c) 2026 Bogdan7c (`docs/engine-preparation/reference/fastiplayer/LICENSE`).

## Чего в репозитории нет

Зависимости из `Cargo.lock`, FFmpeg и другие системные библиотеки, модели, которые программа скачивает сама
(`crates/model-store/src/catalogue.toml`, там же лицензия каждой; некоторые запрещают коммерческое использование).
При раздаче собранной программы их уведомления и уведомления для встроенных весов и шрифтов нужно приложить отдельно.
