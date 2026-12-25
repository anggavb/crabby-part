//! Pre-OS runner executed from WinPE/WinRE RAM disk.

fn main() {
    if let Ok(paths) = pm_engine::AppPaths::resolve() {
        pm_engine::install_panic_hook(paths, pm_engine::IssueContext::default);
    }
}
