pub mod cmd;
pub mod logging;

use crate::cmd::{DbState, backup, db, general, import, print, settings};

use tauri::Manager;

/// Builds and runs the Tauri application.
///
/// # Errors
///
/// Returns an error if the Tauri application fails to start or run.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
// `tauri::generate_context!` expands to code that calls `process::exit`;
// it is Tauri's, not ours, so the lint is silenced for this function only.
#[allow(clippy::exit)]
pub fn run() -> tauri::Result<()> {
    tauri::Builder::default()
        .setup(|app| {
            // Logging first, so everything after it (including a failed
            // start) is recorded. If it can't start, the app still runs.
            let log_dir = app.path().app_log_dir()?;
            if let Err(e) = logging::init(&log_dir) {
                eprintln!("Logging unavailable: {e}");
            }

            let app_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&app_dir)?;
            tracing::info!(
                version = env!("CARGO_PKG_VERSION"),
                os = std::env::consts::OS,
                arch = std::env::consts::ARCH,
                data_dir = %app_dir.display(),
                log_dir = %log_dir.display(),
                "Eusebius starting"
            );

            let options = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(app_dir.join("eusebius.db"))
                .create_if_missing(true);

            let pool = tauri::async_runtime::block_on(async {
                let pool = sqlx::sqlite::SqlitePoolOptions::new()
                    .after_connect(|conn, _| {
                        Box::pin(async move {
                            sqlx::query("PRAGMA foreign_keys = ON")
                                .execute(conn)
                                .await?;
                            Ok(())
                        })
                    })
                    .connect_with(options)
                    .await?;

                sqlx::migrate!("./migrations").run(&pool).await?;
                tracing::info!("database opened and migrations applied");

                Ok::<_, Box<dyn std::error::Error>>(pool)
            })
            .inspect_err(|e| tracing::error!("could not open the database: {e}"))?;

            app.manage(DbState(pool));

            let initial_settings = cmd::load_initial_settings(app.handle());
            // Apply the saved UI scale before the first paint so the window
            // doesn't flash at 100% and then jump.
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_zoom(models::ui_scale_factor(initial_settings.ui_scale));
            }
            app.manage(initial_settings);

            Ok(())
        })
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .invoke_handler(tauri::generate_handler![
            // Families
            db::family::add_family,
            db::family::get_families,
            db::family::delete_families,
            db::family::update_family,
            // Spouses
            db::spouse::save_spouse,
            db::spouse::get_spouse,
            // Children
            db::child::add_or_update_child,
            db::child::get_children_by_family,
            db::child::delete_children,
            // Persons
            db::persons::get_all_persons,
            db::persons::get_persons_for_family,
            db::persons::get_works_for_person,
            db::persons::get_persons_for_work,
            db::persons::set_works_for_person,
            // Baptisms
            db::baptism::add_baptism,
            db::baptism::get_baptisms,
            db::baptism::get_baptism_candidates,
            db::baptism::delete_baptisms,
            db::baptism::update_baptism,
            // Deaths
            db::death::add_death,
            db::death::get_deaths,
            db::death::delete_deaths,
            // Works
            db::works::add_work,
            db::works::get_works,
            db::works::update_work,
            db::works::delete_works,
            // Categories
            db::category::get_categories,
            db::category::add_category,
            db::category::update_category,
            db::category::delete_categories,
            // Settings
            settings::load_settings,
            settings::save_settings,
            settings::reset_settings,
            settings::set_ui_scale,
            // Backups
            backup::list_backups,
            backup::create_backup,
            backup::delete_backup,
            // Import
            import::pick_import_file,
            import::preview_alpha5_import,
            import::run_alpha5_import,
            // Print
            print::print_report,
            // App / misc
            general::get_app_data_dir,
            general::exit_app,
            general::show_confirm_dialog,
            general::open_log_folder,
            db::list_tables,
        ])
        .run(tauri::generate_context!())
}
