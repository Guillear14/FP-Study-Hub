//! FP Study Hub: backend Tauri v2.

mod commands;
mod db;
mod error;
mod importer;
mod models;
mod seed;
mod srs;

use std::path::PathBuf;

use tauri::Manager;

use commands::{dashboard, exams, flashcards, import, modules, notes, settings};

/// Rutas de la aplicación resueltas en `setup()`.
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub repos_dir: PathBuf,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let repos_dir = data_dir.join("repos");
            std::fs::create_dir_all(&repos_dir)?;

            let mut conn = db::open(&data_dir.join("fp_study_hub.db"))?;
            seed::seed_if_empty(&mut conn)?;

            app.manage(db::Db::new(conn));
            app.manage(import::ImportState::default());
            app.manage(AppPaths { data_dir, repos_dir });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            modules::list_modules,
            modules::create_module,
            modules::update_module,
            modules::delete_module,
            notes::list_notes,
            notes::get_note,
            notes::create_note,
            notes::update_note,
            notes::delete_note,
            notes::get_cheatsheet,
            notes::generate_cards_from_note,
            flashcards::list_flashcards,
            flashcards::get_review_queue,
            flashcards::create_flashcard,
            flashcards::update_flashcard,
            flashcards::delete_flashcard,
            flashcards::review_flashcard,
            exams::list_questions,
            exams::create_question,
            exams::delete_question,
            exams::start_exam,
            exams::submit_exam,
            exams::get_attempt,
            exams::list_attempts,
            exams::cards_from_attempt,
            dashboard::get_dashboard,
            dashboard::log_study_session,
            import::import_source,
            import::cancel_import,
            settings::get_settings,
            settings::set_setting,
            settings::check_ai,
            app_info,
        ])
        .run(tauri::generate_context!())
        .expect("error al iniciar FP Study Hub");
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    version: String,
    data_dir: String,
    repos_dir: String,
}

#[tauri::command]
fn app_info(app: tauri::AppHandle, paths: tauri::State<'_, AppPaths>) -> AppInfo {
    AppInfo {
        version: app.package_info().version.to_string(),
        data_dir: paths.data_dir.display().to_string(),
        repos_dir: paths.repos_dir.display().to_string(),
    }
}
