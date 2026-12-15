fn main() {
    // Release builds ask Windows for admin rights at launch: the Alienware fan interface
    // (AWCC WMI) and service control need them. Debug builds stay unelevated so
    // `npm run tauri dev` works, and fall back to the simulator when access is denied.
    let mut attrs = tauri_build::Attributes::new();
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        attrs = attrs.windows_attributes(
            tauri_build::WindowsAttributes::new().app_manifest(include_str!("alien-control-panel.manifest")),
        );
    }
    tauri_build::try_build(attrs).expect("failed to run tauri-build");
}
