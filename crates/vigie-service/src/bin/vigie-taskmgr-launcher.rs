#![windows_subsystem = "windows"]
fn main() {
    if let Some(code) = vigie_service::admin::launcher_mode() {
        std::process::exit(code);
    }
    std::process::exit(vigie_service::taskmgr::launcher_main(
        vigie_service::admin::enabled,
    ));
}
