//! Import tab: choose which Alpha 5 table a file came from, pick the file,
//! review, then import.
//!
//! All reading and writing happens in the backend
//! (`preview_alpha5_import`, `run_alpha5_import`); nothing is written until
//! the user clicks Import.

use serde::Serialize;
use serde_wasm_bindgen::{from_value, to_value};
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::spawn_local;
use yew::prelude::*;

use crate::utils::invoke;
use models::{ImportFormat, ImportPreview, ImportStatus, ImportSummary};

#[derive(Serialize)]
struct ImportArgs {
    path: String,
    format: ImportFormat,
}

fn error_text(e: &JsValue) -> String {
    e.as_string().unwrap_or_else(|| "Unknown error".to_string())
}

async fn pick_file() -> Result<Option<String>, String> {
    let value = invoke("pick_import_file", JsValue::UNDEFINED)
        .await
        .map_err(|e| error_text(&e))?;
    from_value::<Option<String>>(value).map_err(|e| e.to_string())
}

async fn load_preview(path: String, format: ImportFormat) -> Result<ImportPreview, String> {
    let args = to_value(&ImportArgs { path, format }).map_err(|e| e.to_string())?;
    let value = invoke("preview_alpha5_import", args)
        .await
        .map_err(|e| error_text(&e))?;
    from_value::<ImportPreview>(value).map_err(|e| e.to_string())
}

async fn run_import(path: String, format: ImportFormat) -> Result<ImportSummary, String> {
    let args = to_value(&ImportArgs { path, format }).map_err(|e| e.to_string())?;
    let value = invoke("run_alpha5_import", args)
        .await
        .map_err(|e| error_text(&e))?;
    from_value::<ImportSummary>(value).map_err(|e| e.to_string())
}

#[derive(Clone, PartialEq)]
enum Status {
    Idle,
    Reading,
    Importing,
    Imported(ImportSummary),
    Failed(String),
}

fn plural(n: usize, (one, many): (&str, &str)) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn summary_text(s: &ImportSummary) -> String {
    let noun = s.format.noun();
    let mut parts = vec![format!("Imported {}.", plural(s.imported, noun))];
    if s.skipped_existing > 0 {
        parts.push(format!(
            "Skipped {} already in Eusebius.",
            plural(s.skipped_existing, noun)
        ));
    }
    if s.skipped_no_household > 0 {
        parts.push(format!(
            "Skipped {} whose household isn't in Eusebius.",
            plural(s.skipped_no_household, noun)
        ));
    }
    if s.skipped_problems > 0 {
        parts.push(format!(
            "{} couldn't be imported.",
            plural(s.skipped_problems, ("line", "lines"))
        ));
    }
    parts.push(format!("A backup was saved first ({}).", s.backup_file));
    parts.join(" ")
}

fn status_badge(status: ImportStatus) -> Html {
    match status {
        ImportStatus::New => {
            html! { <span class="family-badge family-badge--yes">{ "New" }</span> }
        }
        ImportStatus::AlreadyExists => {
            html! { <span class="family-badge family-badge--no">{ "Already in Eusebius" }</span> }
        }
        ImportStatus::NoHousehold => {
            html! { <span class="children-badge children-badge--unsaved">{ "No household" }</span> }
        }
    }
}

/// Reads `path` as `format` into the preview, reporting errors in `status`.
fn refresh(
    path: String,
    format: ImportFormat,
    preview: UseStateHandle<Option<ImportPreview>>,
    status: UseStateHandle<Status>,
) {
    status.set(Status::Reading);
    spawn_local(async move {
        match load_preview(path, format).await {
            Ok(p) => {
                preview.set(Some(p));
                status.set(Status::Idle);
            }
            Err(e) => {
                preview.set(None);
                status.set(Status::Failed(e));
            }
        }
    });
}

#[function_component(ImportTab)]
#[allow(clippy::too_many_lines)]
pub fn import_tab() -> Html {
    let format = use_state(ImportFormat::default);
    let path = use_state(|| None::<String>);
    let preview = use_state(|| None::<ImportPreview>);
    let status = use_state(|| Status::Idle);

    let fmt = *format;
    let noun = fmt.noun();
    let busy = matches!(*status, Status::Reading | Status::Importing);

    let on_choose = {
        let path = path.clone();
        let preview = preview.clone();
        let status = status.clone();
        Callback::from(move |_: MouseEvent| {
            let path = path.clone();
            let preview = preview.clone();
            let status = status.clone();
            spawn_local(async move {
                match pick_file().await {
                    Ok(Some(chosen)) => {
                        path.set(Some(chosen.clone()));
                        refresh(chosen, fmt, preview, status);
                    }
                    Ok(None) => {}
                    Err(e) => status.set(Status::Failed(e)),
                }
            });
        })
    };

    let on_import = {
        let path = path.clone();
        let preview = preview.clone();
        let status = status.clone();
        Callback::from(move |_: MouseEvent| {
            let Some(file) = (*path).clone() else { return };
            let preview = preview.clone();
            let status = status.clone();
            status.set(Status::Importing);
            spawn_local(async move {
                match run_import(file.clone(), fmt).await {
                    Ok(summary) => {
                        // Refresh so imported records now show as in Eusebius.
                        if let Ok(p) = load_preview(file, fmt).await {
                            preview.set(Some(p));
                        }
                        status.set(Status::Imported(summary));
                    }
                    Err(e) => status.set(Status::Failed(e)),
                }
            });
        })
    };

    // Switching format re-reads the chosen file as the new format.
    let format_picker = ImportFormat::ALL
        .iter()
        .map(|&option| {
            let format = format.clone();
            let path = path.clone();
            let preview = preview.clone();
            let status = status.clone();
            let active = option == fmt;
            html! {
                <button
                    type="button"
                    class={ classes!("theme-option", active.then_some("theme-option--active")) }
                    aria-pressed={ active.to_string() }
                    disabled={ busy }
                    onclick={ Callback::from(move |_: MouseEvent| {
                        if *format == option {
                            return;
                        }
                        format.set(option);
                        match (*path).clone() {
                            Some(file) => refresh(file, option, preview.clone(), status.clone()),
                            None => status.set(Status::Idle),
                        }
                    }) }
                >
                    { option.label() }
                </button>
            }
        })
        .collect::<Html>();

    let new_count = preview.as_ref().map_or(0, ImportPreview::new_count);

    let banner = match &*status {
        Status::Idle => html! {},
        Status::Reading => html! {
            <div class="settings-banner" role="status">{ "Reading the file..." }</div>
        },
        Status::Importing => html! {
            <div class="settings-banner" role="status">{ "Backing up and importing..." }</div>
        },
        Status::Imported(summary) => html! {
            <div class="settings-banner settings-banner--success" role="status">{ summary_text(summary) }</div>
        },
        Status::Failed(e) => html! {
            <div class="settings-banner settings-banner--error" role="alert">{ e }</div>
        },
    };

    let preview_view = preview.as_ref().map_or_else(
        || html! {},
        |p| {
            let row_noun = p.format.noun();
            let code_label = p.format.code_label();
            let problems = if p.problems.is_empty() {
                html! {}
            } else {
                html! {
                    <section class="works-table-card">
                        <div class="works-table-toolbar">
                            <div class="works-table-toolbar-left">
                                <h3 class="works-table-title">{ "Lines that can't be imported" }</h3>
                                <span class="works-table-count">{ p.problems.len() }</span>
                            </div>
                        </div>
                        <ul class="import-problems">
                            { for p.problems.iter().map(|problem| html! {
                                <li class="import-problem">
                                    <span class="import-line">{ format!("Line {}", problem.line) }</span>
                                    <span>{ &problem.message }</span>
                                </li>
                            }) }
                        </ul>
                    </section>
                }
            };

            html! {
                <>
                    <div class="import-summary" aria-label="What the import will do">
                        <span class="badge badge-success">{ format!("{} to import", p.new_count()) }</span>
                        if p.existing_count() > 0 {
                            <span class="badge badge-default">
                                { format!("{} already in Eusebius; will be skipped", p.existing_count()) }
                            </span>
                        }
                        if p.no_household_count() > 0 {
                            <span class="badge badge-danger">
                                { format!(
                                    "{} with no household in Eusebius; import Members first",
                                    p.no_household_count()
                                ) }
                            </span>
                        }
                        if !p.problems.is_empty() {
                            <span class="badge badge-danger">
                                { plural(p.problems.len(), ("line can't be imported", "lines can't be imported")) }
                            </span>
                        }
                        if p.warning_count() > 0 {
                            <span class="badge badge-warning">
                                { plural(p.warning_count(), ("note to review", "notes to review")) }
                            </span>
                        }
                    </div>

                    { problems }

                    <section class="works-table-card">
                        <div class="works-table-toolbar">
                            <div class="works-table-toolbar-left">
                                <h3 class="works-table-title">
                                    { format!("{} in the file", capitalize(row_noun.1)) }
                                </h3>
                                <span class="works-table-count">{ p.rows.len() }</span>
                            </div>
                        </div>
                        <div class="works-table-body import-table-body">
                            if p.rows.is_empty() {
                                <div class="works-table-empty works-table-empty--compact">
                                    <span class="works-table-empty-text">
                                        { format!("No {} found in this file", row_noun.1) }
                                    </span>
                                </div>
                            } else {
                                <table class="works-table">
                                    <colgroup>
                                        <col style="width: 64px" />
                                        if code_label.is_some() {
                                            <col style="width: 90px" />
                                        }
                                        <col style="width: 26%" />
                                        <col style="width: 18%" />
                                        <col style="width: 160px" />
                                        <col />
                                    </colgroup>
                                    <thead>
                                        <tr>
                                            <th class="works-table-th">{ "Line" }</th>
                                            if let Some(label) = code_label {
                                                <th class="works-table-th">{ label }</th>
                                            }
                                            <th class="works-table-th">{ "Name" }</th>
                                            <th class="works-table-th">{ p.format.detail_label() }</th>
                                            <th class="works-table-th">{ "Status" }</th>
                                            <th class="works-table-th">{ "Notes" }</th>
                                        </tr>
                                    </thead>
                                    <tbody>
                                        { for p.rows.iter().map(|row| html! {
                                            <tr class="works-table-row" key={ row.line }>
                                                <td class="works-table-td import-line">{ row.line }</td>
                                                if code_label.is_some() {
                                                    <td class="works-table-td">
                                                        <span class="works-table-code-badge">{ &row.code }</span>
                                                    </td>
                                                }
                                                <td class="works-table-td">{ &row.name }</td>
                                                <td class="works-table-td">{ &row.detail }</td>
                                                <td class="works-table-td">{ status_badge(row.status) }</td>
                                                <td class="works-table-td import-notes">
                                                    { for row.warnings.iter().map(|w| html! { <div>{ w }</div> }) }
                                                </td>
                                            </tr>
                                        }) }
                                    </tbody>
                                </table>
                            }
                        </div>
                    </section>
                </>
            }
        },
    );

    html! {
        <div class="import-root">
            <section class="backup-header-card">
                <div class="backup-header">
                    <div>
                        <h2 class="backup-title">{ "Import from Alpha" }</h2>
                        <p class="backup-subtitle">
                            { "Choose which table the export came from, then pick the .asc file. \
                               You'll see what will be imported before anything changes." }
                        </p>
                        if let Some(p) = &*preview {
                            <p class="import-file">{ "File: " }<strong>{ &p.file_name }</strong></p>
                        }
                    </div>
                    <div class="backup-header-right">
                        <button class="btn btn-secondary" onclick={ on_choose } disabled={ busy }>
                            { if preview.is_some() { "Choose another file..." } else { "Choose file..." } }
                        </button>
                        if preview.is_some() {
                            <button
                                class="btn btn-primary"
                                onclick={ on_import }
                                disabled={ busy || new_count == 0 }
                            >
                                { if matches!(*status, Status::Importing) {
                                    "Importing...".to_string()
                                } else {
                                    format!("Import {}", plural(new_count, noun))
                                } }
                            </button>
                        }
                    </div>
                </div>

                <div class="settings-rows import-format">
                    <div class="settings-row">
                        <div class="settings-row-label">
                            <span class="settings-label" id="import-format-label">{ "Data format" }</span>
                            <span class="settings-description">
                                { format!("{} Goes into {}.", fmt.description(), fmt.destination()) }
                            </span>
                        </div>
                        <div class="settings-row-control">
                            <div class="settings-theme-picker" role="group" aria-labelledby="import-format-label">
                                { format_picker }
                            </div>
                        </div>
                    </div>
                </div>
                <p class="import-fineprint">
                    { "Expected columns: " }
                    <code class="import-columns">{ fmt.columns().join(", ") }</code>
                </p>
                if preview.is_some() {
                    <p class="import-fineprint">
                        { "A backup is made before importing" }
                    </p>
                }
            </section>

            { banner }
            { preview_view }
        </div>
    }
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}
