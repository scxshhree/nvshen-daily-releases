#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
fn main() {
    std::process::exit(nvshen_core::updater::run_cli_mode(std::env::args_os()).unwrap_or(2));
}
