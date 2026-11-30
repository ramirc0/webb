//! Without the Wayland and X11 features, gpui falls back to a headless platform on Linux
//! and the app opens no window.

#[test]
fn the_lockfile_includes_both_linux_display_backends() {
    let lock = include_str!("../Cargo.lock");
    for backend in ["name = \"wayland-client\"", "name = \"x11rb\""] {
        assert!(lock.contains(backend), "Cargo.lock lacks {backend}");
    }
}
