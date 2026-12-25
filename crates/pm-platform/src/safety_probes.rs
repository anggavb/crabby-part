//! Read-only warning probes (FR-ENUM-5): Fast Startup, pagefile, VSS shadows, and WinRE.

use std::collections::HashSet;
use std::ffi::c_void;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use pm_model::Guid;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_MULTI_SZ, RegGetValueW,
};
use windows::core::PCWSTR;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Location of the registered Windows Recovery Environment (`WinRE`) partition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WinReLocation {
    pub enabled: bool,
    pub offset_bytes: Option<u64>,
    pub disk_guid: Option<Guid>,
    pub partition_offset_hint: Option<u64>,
    pub disk_number: Option<u32>,
    pub partition_number: Option<u32>,
}

/// Snapshot of system-wide read-only warning probes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemSafetySnapshot {
    pub fast_startup_enabled: bool,
    pub pagefile_drives: HashSet<char>,
    pub pagefile_auto_managed: bool,
    pub vss_volume_ids: HashSet<String>,
    pub vss_drive_letters: HashSet<char>,
    pub winre: Option<WinReLocation>,
    pub system_drive_letter: Option<char>,
}

/// Executes all system-wide read-only safety/warning probes without mutating system state.
pub fn probe_system_safety() -> SystemSafetySnapshot {
    let fast_startup_enabled = read_hiberboot_enabled().unwrap_or(false);
    let (pagefile_drives, pagefile_auto_managed) = read_paging_files();
    let (vss_volume_ids, vss_drive_letters) = probe_vss_shadows();
    let winre = probe_winre_location();
    let system_drive_letter = std::env::var("SystemDrive")
        .ok()
        .and_then(|s| s.chars().next())
        .filter(|ch| ch.is_ascii_alphabetic())
        .map(|ch| ch.to_ascii_uppercase());

    SystemSafetySnapshot {
        fast_startup_enabled,
        pagefile_drives,
        pagefile_auto_managed,
        vss_volume_ids,
        vss_drive_letters,
        winre,
        system_drive_letter,
    }
}

fn read_hiberboot_enabled() -> Option<bool> {
    let subkey = to_wide(r"SYSTEM\CurrentControlSet\Control\Session Manager\Power");
    let value_name = to_wide("HiberbootEnabled");
    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    // SAFETY: `subkey` and `value_name` are null-terminated; `data` and `size` match `REG_DWORD`.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value_name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut data as *mut u32).cast::<c_void>()),
            Some(&mut size),
        )
    };
    (status == ERROR_SUCCESS).then_some(data != 0)
}

fn read_paging_files() -> (HashSet<char>, bool) {
    let subkey = to_wide(r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management");
    let value_name = to_wide("PagingFiles");
    let mut size: u32 = 0;
    // SAFETY: Querying required buffer length with `pvdata = None`.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value_name.as_ptr()),
            RRF_RT_REG_MULTI_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS || size == 0 {
        return (HashSet::new(), false);
    }

    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    // SAFETY: `buf` is at least `size` bytes wide and aligned for `u16`.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value_name.as_ptr()),
            RRF_RT_REG_MULTI_SZ,
            None,
            Some(buf.as_mut_ptr().cast::<c_void>()),
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS {
        return (HashSet::new(), false);
    }

    let entries = decode_multi_sz(&buf);
    parse_paging_files(&entries)
}

/// Parses `PagingFiles` `REG_MULTI_SZ` entries into explicit drive letters and auto-manage flag.
pub(crate) fn parse_paging_files(entries: &[String]) -> (HashSet<char>, bool) {
    let mut drives = HashSet::new();
    let mut auto_managed = false;
    for entry in entries {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        let bytes = trimmed.as_bytes();
        if bytes.len() >= 2 && bytes[0] == b'?' && bytes[1] == b':' {
            auto_managed = true;
        } else if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            drives.insert(bytes[0].to_ascii_uppercase() as char);
        }
    }
    (drives, auto_managed)
}

fn probe_vss_shadows() -> (HashSet<String>, HashSet<char>) {
    let output = Command::new("vssadmin")
        .args(["list", "shadows"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match output {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout);
            parse_vssadmin_shadows(&text)
        }
        Ok(out) => {
            tracing::debug!(
                status = ?out.status.code(),
                "vssadmin list shadows returned non-zero (may have no shadows or need elevation)"
            );
            (HashSet::new(), HashSet::new())
        }
        Err(err) => {
            tracing::warn!(error = %err, "failed to invoke vssadmin for VSS warning probe");
            (HashSet::new(), HashSet::new())
        }
    }
}

/// Parses `vssadmin list shadows` stdout for `Original Volume:` entries (volume GUIDs & letters).
pub(crate) fn parse_vssadmin_shadows(output: &str) -> (HashSet<String>, HashSet<char>) {
    let mut volume_ids = HashSet::new();
    let mut drive_letters = HashSet::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if !trimmed.to_ascii_lowercase().starts_with("original volume:") {
            continue;
        }
        let value = trimmed
            .split_once(':')
            .map(|(_, rest)| rest.trim())
            .unwrap_or("");
        if let Some(start) = value.to_ascii_lowercase().find(r"\\?\volume{")
            && let Some(end_rel) = value[start..].find('}')
        {
            let vol = value[start..start + end_rel + 1].to_ascii_lowercase();
            volume_ids.insert(vol);
        }
        if let Some(pos) = value.find('(') {
            let after = value[pos + 1..].trim_start();
            let bytes = after.as_bytes();
            if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
                drive_letters.insert(bytes[0].to_ascii_uppercase() as char);
            }
        }
    }
    (volume_ids, drive_letters)
}

fn probe_winre_location() -> Option<WinReLocation> {
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
    let xml_path = PathBuf::from(system_root)
        .join("System32")
        .join("Recovery")
        .join("ReAgent.xml");
    if let Ok(xml) = fs::read_to_string(&xml_path)
        && let Some(location) = parse_reagent_xml(&xml)
    {
        return Some(location);
    }

    let output = Command::new("reagentc")
        .arg("/info")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_reagentc_info(&text)
}

/// Parses Windows `ReAgent.xml` to determine whether WinRE is enabled and which partition holds it.
pub(crate) fn parse_reagent_xml(xml: &str) -> Option<WinReLocation> {
    let install_state = extract_tag_attr(xml, "InstallState", "state")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let enabled = install_state != 0;

    let offset_bytes = extract_tag_attr(xml, "WinreLocation", "offset")
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&offset| offset > 0);
    let disk_guid = extract_tag_attr(xml, "WinreLocation", "guid").and_then(parse_braced_guid);

    Some(WinReLocation {
        enabled,
        offset_bytes,
        disk_guid,
        partition_offset_hint: offset_bytes,
        disk_number: None,
        partition_number: None,
    })
}

/// Fallback parser for `reagentc /info` output (`harddiskN\partitionM`).
pub(crate) fn parse_reagentc_info(output: &str) -> Option<WinReLocation> {
    let lower = output.to_ascii_lowercase();
    let enabled = lower.contains("windows re status:") && lower.contains("enabled");
    let mut disk_number = None;
    let mut partition_number = None;
    if let Some(hd_pos) = lower.find("harddisk") {
        let rest = &lower[hd_pos + "harddisk".len()..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        disk_number = digits.parse::<u32>().ok();
        if let Some(part_pos) = rest.find("partition") {
            let p_rest = &rest[part_pos + "partition".len()..];
            let p_digits: String = p_rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            partition_number = p_digits.parse::<u32>().ok();
        }
    }
    Some(WinReLocation {
        enabled,
        offset_bytes: None,
        disk_guid: None,
        partition_offset_hint: None,
        disk_number,
        partition_number,
    })
}

fn extract_tag_attr<'a>(xml: &'a str, tag: &str, attr: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let tag_start = xml.find(&open)?;
    let rest = &xml[tag_start + open.len()..];
    let tag_end = rest.find('>')?;
    let attrs = &rest[..tag_end];
    let needle = format!("{attr}=\"");
    let attr_start = attrs.find(&needle)?;
    let value_start = attr_start + needle.len();
    let value_end = attrs[value_start..].find('"')?;
    Some(&attrs[value_start..value_start + value_end])
}

fn parse_braced_guid(raw: &str) -> Option<Guid> {
    let trimmed = raw.trim().trim_start_matches('{').trim_end_matches('}');
    let hex: String = trimmed.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    let mut bytes = [0u8; 16];
    for i in 0..16 {
        bytes[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    if bytes == [0u8; 16] {
        return None;
    }
    Some(Guid::from_bytes(bytes))
}

fn decode_multi_sz(units: &[u16]) -> Vec<String> {
    let mut items = Vec::new();
    let mut start = 0;
    for (idx, &u) in units.iter().enumerate() {
        if u == 0 {
            if idx > start {
                items.push(String::from_utf16_lossy(&units[start..idx]));
            } else {
                break;
            }
            start = idx + 1;
        }
    }
    items
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_reagent_xml_enabled_and_disabled() {
        let enabled_xml = r#"<?xml version='1.0' encoding='utf-8'?>
<WindowsRE version="2.0">
  <WinreLocation path="\Recovery\WindowsRE" id="0" offset="536870912000" guid="{de94bba4-06d1-4d40-a16a-bfd50179d6ac}" isDefault="1"/>
  <InstallState state="1"/>
</WindowsRE>"#;
        let loc = parse_reagent_xml(enabled_xml).expect("parse enabled xml");
        assert!(loc.enabled);
        assert_eq!(loc.offset_bytes, Some(536_870_912_000));
        assert_eq!(
            loc.disk_guid.map(|g| g.to_string()),
            Some("de94bba4-06d1-4d40-a16a-bfd50179d6ac".to_owned())
        );

        let disabled_xml = r#"<WindowsRE><WinreLocation path="" id="0" offset="0" guid="{00000000-0000-0000-0000-000000000000}"/><InstallState state="0"/></WindowsRE>"#;
        let dis = parse_reagent_xml(disabled_xml).expect("parse disabled xml");
        assert!(!dis.enabled);
        assert_eq!(dis.offset_bytes, None);
        assert_eq!(dis.disk_guid, None);
    }

    #[test]
    fn parses_reagentc_info_paging_files_and_vss_shadows() {
        let reagentc = "Windows RE status: Enabled\nWindows RE location: \\\\?\\GLOBALROOT\\device\\harddisk0\\partition4\\Recovery\\WindowsRE\n";
        let loc = parse_reagentc_info(reagentc).expect("parse reagentc");
        assert!(loc.enabled);
        assert_eq!(loc.disk_number, Some(0));
        assert_eq!(loc.partition_number, Some(4));

        let (drives, auto) = parse_paging_files(&[
            r"?:\\pagefile.sys".to_owned(),
            r"D:\pagefile.sys 1024 4096".to_owned(),
        ]);
        assert!(auto);
        assert!(drives.contains(&'D'));

        let vss_out = r"
Contents of shadow copy set ID: {abc}
   Original Volume: (C:)\\?\Volume{11111111-2222-3333-4444-555555555555}\
";
        let (ids, letters) = parse_vssadmin_shadows(vss_out);
        assert!(ids.contains(r"\\?\volume{11111111-2222-3333-4444-555555555555}"));
        assert!(letters.contains(&'C'));
    }
}
