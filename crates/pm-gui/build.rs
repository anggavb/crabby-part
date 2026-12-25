use embed_manifest::manifest::{
    DpiAwareness, ExecutionLevel, MaxVersionTested, Setting, SupportedOS,
};
use embed_manifest::{embed_manifest, new_manifest};

const ICON_PATH: &str = "../../public/CrabbyPart.ico";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICON_PATH}");

    slint_build::compile("ui/app.slint").expect("failed to compile Slint UI");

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
