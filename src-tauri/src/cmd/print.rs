//! Printing. The UI sends a [`ReportRequest`]; we build the report, write it
//! as an HTML page and open it in the default browser, where the user can
//! print it or save it as a PDF.

mod document;
mod reports;

use tauri::Manager;
use tauri_plugin_opener::OpenerExt;

use models::{PrintOutcome, ReportKind, ReportRequest};

use super::DbState;

/// File name for a report kind. Each kind reuses its own file, so the
/// reports folder never grows beyond one file per report type.
const fn file_stem(kind: ReportKind) -> &'static str {
    match kind {
        ReportKind::Birthdays => "birthdays",
        ReportKind::Anniversaries => "anniversaries",
        ReportKind::WorkSignups => "work-signups",
        ReportKind::Directory => "directory",
        ReportKind::BulletinEmails => "bulletin-emails",
        ReportKind::Deaths => "deaths",
        ReportKind::Baptisms => "baptisms",
    }
}

/// Builds the requested report and opens it for printing.
///
/// Returns [`PrintOutcome::Empty`] without opening anything when no records
/// match the options.
///
/// # Errors
///
/// Returns an error if the database query fails or the preview cannot be
/// written or opened.
#[tauri::command]
#[tracing::instrument(skip_all, err)]
pub async fn print_report(
    app: tauri::AppHandle,
    request: ReportRequest,
) -> Result<PrintOutcome, String> {
    let pool = app
        .try_state::<DbState>()
        .ok_or("database is not initialized")?
        .0
        .clone();

    let report = reports::build(&pool, &request).await?;
    let kind = request.kind().title();
    if report.sections.is_empty() {
        tracing::info!(report = kind, "nothing to print for these options");
        return Ok(PrintOutcome::Empty);
    }
    tracing::info!(report = kind, rows = report.row_count(), "opening print preview");

    let printed_on = chrono::Local::now().format("%B %-d, %Y").to_string();
    let html = document::render(&report, &printed_on);

    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("reports");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed to create reports folder: {e}"))?;

    let path = dir.join(format!("{}.html", file_stem(request.kind())));
    std::fs::write(&path, html).map_err(|e| format!("Failed to write report: {e}"))?;

    app.opener()
        .open_path(path.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| format!("Failed to open print preview: {e}"))?;

    Ok(PrintOutcome::Opened {
        rows: report.row_count(),
    })
}
