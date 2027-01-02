//! Тесты файла проекта: круговой рейс, проверки при чтении и работа с диском.
//! Тесты собраны по темам: `round_trip` — документ возвращается без потерь,
//! `validation` — повреждённый и недопустимый файл не становится документом,
//! `storage` — запись на диск, отсутствие доступа и сохранность прежнего файла.

// Подмодуль кругового рейса документа.
mod round_trip;
// Подмодуль проверок при чтении файла.
mod validation;
mod variants;
mod view;
// Подмодуль записи и чтения настоящих файлов.
mod storage;
mod titles;
// Совместимость документов после переименования приложения.
mod blank;
mod branding;
mod compounds;
mod formats;
mod given_up;
mod knobs;
mod leads;
mod looks;
mod luts;
mod markers;
mod mix;
mod motions;
mod numbers;
mod old_files;
mod outside;
mod own_file;
mod particles;
mod physics;
mod shapes;
mod source_color;
mod speech;
mod speed;
mod tables;
mod tracking;
mod transitions;
