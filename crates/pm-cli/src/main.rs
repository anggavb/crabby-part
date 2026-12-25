//! CLI utility for development, automated VHDX testing, and recovery.

fn main() {
    if let Ok(paths) = pm_engine::AppPaths::resolve() {
        pm_engine::install_panic_hook(paths, pm_engine::IssueContext::default);
    }
}
