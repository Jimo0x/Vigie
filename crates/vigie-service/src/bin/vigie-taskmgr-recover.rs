#![windows_subsystem = "windows"]
fn main() {
    std::process::exit(vigie_service::taskmgr::recover_main());
}
