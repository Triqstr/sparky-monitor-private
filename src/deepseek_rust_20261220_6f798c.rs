fn build_tray_icon() -> Result<Icon, tray_icon::BadIcon> {
    // ...
    Icon::from_rgba(rgba, SIZE, SIZE)
}