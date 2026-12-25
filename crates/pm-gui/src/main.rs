//! CrabbyPart desktop GUI application (Slint).

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let _log_guard = match pm_engine::AppPaths::resolve() {
        Ok(paths) => {
            pm_engine::install_panic_hook(paths.clone(), pm_engine::IssueContext::default);
            pm_engine::init_logging(&paths).ok()
        }
        Err(_) => None,
    };

    let window = AppWindow::new()?;
    window.run()
}
