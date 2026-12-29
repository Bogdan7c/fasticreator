# User templates (stage 3, step 6)

- Template = small `Project` with one Root clip and only what it needs. `crates/document/src/model/project/parcel.rs`: `parcel_of(clip)` (clone, delete the rest by ordinary deletion, drop unused), `accept_parcel(parcel, mark, Delivery::{Place, Renew, Swap})` (merge, one undo step). Paths of drawings and tables are forgotten (`forget_origins`): privacy, and no watching of foreign paths.
- **Ids are never remapped one by one.** `crates/document/src/project_file/numbers.rs`: every id in the file schema has type `Number`; `decode_renumbered(bytes, Renumbering{shift, known})` shifts all of them while reading, `known` maps template ids onto existing project ids. New id fields in the schema must be `Number`, never `u64`.
- `Compound.frame` (`compound/frame.rs`): own canvas of a graphic. `Project::settings()` = settings of the OPEN montage (own frame of the opened graphic); **changes of project settings must start from `project_settings()`**. A framed compound is fitted into the montage frame like footage (`growth_of`). Measuring inside: `measured_for(compound)`.
- `frames/fit.rs::land_in` puts a parcel into another frame by the format rules. `ruler::content_on_frame` measures what is drawn inside a compound, not its empty frame.
- `Compound.template: TemplateMark{key, edition}`: key is the same for all editions; edition = hash of content.
- `crates/template-file`: ZIP container (manifest, project.json, media/<sha256>.ext, fonts/). Untrusted input: limits while unpacking, names cannot be paths, content checked against its hash.
- `crates/lettering/src/font_files.rs`: font bytes and OS/2 fsType rights (installable or editable only).
- `src/template_shelf/*`: the folder (`templates/`; looked at and written only by `mem:shelves`), unpacked media in `template-files/` (never cleaned: projects refer to it), removal moves to `Removed/`.
- `src/app/template_desk.rs`, `src/ui/inspector/template.rs`, `src/ui/left_library/templates.rs`; settings `[templates]`.
- Tests: `src/app/template_tests.rs`, `src/template_shelf/tests.rs`, `crates/document/src/model/project/parcel_tests.rs`, `compound/frame_tests.rs`, `crates/template-file/src/tests.rs`.
