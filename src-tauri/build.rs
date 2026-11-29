fn main() {
    // El servidor (sin la función «desktop») no usa Tauri.
    #[cfg(feature = "desktop")]
    tauri_build::build()
}
