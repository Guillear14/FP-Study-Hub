// Evita que se abra una consola extra en Windows en builds de release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    fp_study_hub_lib::run()
}
