use std::time::{SystemTime, UNIX_EPOCH};

use embed_manifest::manifest::{
    DpiAwareness, ExecutionLevel, MaxVersionTested, Setting, SupportedOS,
};
use embed_manifest::{embed_manifest, new_manifest};

const ICON_PATH: &str = "../../public/CrabbyPart.ico";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=lang");
    println!("cargo:rerun-if-changed={ICON_PATH}");
    println!("cargo:rustc-env=CRABBYPART_BUILD_DATE={}", utc_build_date());

    let slint_config = slint_build::CompilerConfiguration::new()
        .with_default_translation_context(slint_build::DefaultTranslationContext::None)
        .with_bundled_translations("lang");
    slint_build::compile_with_config("ui/app.slint", slint_config)
        .expect("failed to compile Slint UI");

    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }

    let manifest = new_manifest("CrabbyPart")
        .requested_execution_level(ExecutionLevel::RequireAdministrator)
        .dpi_awareness(DpiAwareness::PerMonitorV2Only)
        .long_path_aware(Setting::Enabled)
        .supported_os(SupportedOS::Windows10..=SupportedOS::Windows10)
        .max_version_tested(MaxVersionTested::Windows11Version22H2);
    embed_manifest(manifest).expect("failed to embed Windows application manifest");

    let mut res = winresource::WindowsResource::new();
    res.set_icon(ICON_PATH)
        .set("ProductName", "CrabbyPart")
        .set("FileDescription", "CrabbyPart — Windows Partition Manager")
        .set("FileVersion", env!("CARGO_PKG_VERSION"))
        .set("ProductVersion", env!("CARGO_PKG_VERSION"))
        .set("OriginalFilename", "CrabbyPart.exe")
        .set("InternalName", "CrabbyPart");
    res.compile().expect("failed to compile Windows resources");
}

fn utc_build_date() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = (secs / 86_400) as i64;
    // Howard Hinnant's civil-from-days algorithm (UTC, Gregorian calendar).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}")
}
