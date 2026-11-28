// Sin consola en Windows en modo release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if mister_commissions_lib::relaunch::maybe_run() {
        return;
    }
    mister_commissions_lib::run()
}
