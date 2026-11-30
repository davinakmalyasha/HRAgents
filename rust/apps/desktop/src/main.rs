// GUI subsystem: without this Windows spawns a console window next to the app
// and closing the console kills the process.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    hragents_desktop_lib::run()
}
