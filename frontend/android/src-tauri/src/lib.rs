//! Android shell around the shared web interface in `/ui`.
//!
//! The interface talks to the laptop over its own WebSocket. Native code only
//! does what a web page cannot: scan QR codes and find the laptop on the hotspot.

mod discovery;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    builder
        .invoke_handler(tauri::generate_handler![discovery::discover])
        .run(tauri::generate_context!())
        .expect("the app starts");
}
