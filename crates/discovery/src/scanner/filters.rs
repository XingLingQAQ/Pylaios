use super::normalize_path_key_bytes;
use pylaios_core::{AppEntry, AppSourceKind, category};
use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const WINDOWS_CUI: u16 = 3;

/// DOS e_lfanew points at the signature + COFF header. PE32 and PE32+ both
/// store Subsystem at offset 68 of the optional header. Never allocate by file input.
fn pe_subsystem(mut input: impl Read + Seek) -> Option<u16> {
    let mut dos = [0; 64];
    input.read_exact(&mut dos).ok()?;
    if &dos[..2] != b"MZ" {
        return None;
    }
    let offset = u32::from_le_bytes(dos[60..64].try_into().ok()?);
    if offset < 64 {
        return None;
    }
    input.seek(SeekFrom::Start(offset.into())).ok()?;
    let mut pe = [0; 24 + 70];
    input.read_exact(&mut pe).ok()?;
    let optional_size = u16::from_le_bytes([pe[20], pe[21]]);
    let magic = u16::from_le_bytes([pe[24], pe[25]]);
    if &pe[..4] != b"PE\0\0" || optional_size < 70 || !matches!(magic, 0x10b | 0x20b) {
        return None;
    }
    Some(u16::from_le_bytes([pe[92], pe[93]]))
}

fn is_windows_system_dir(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let comps: Vec<String> = parent
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    let Some(win_idx) = comps.iter().position(|c| c == "windows") else {
        return false;
    };
    matches!(
        comps.get(win_idx + 1).map(String::as_str),
        None | Some("system32" | "syswow64" | "winsxs" | "servicing")
    )
}

fn is_whitelisted_windows_opener(stem: &str) -> bool {
    matches!(
        stem,
        "notepad" | "mspaint" | "wordpad" | "write" | "wmplayer"
    )
}

fn is_excluded_system_or_sdk_dir(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let comps: Vec<String> = parent
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    // Windows Kits (SDK / WDK / App Certification Kit)
    if comps.iter().any(|c| c == "windows kits") {
        return true;
    }
    // Common Files\microsoft shared\... (e.g. TabTip.exe)
    if comps
        .windows(2)
        .any(|w| w[0] == "common files" && w[1] == "microsoft shared")
    {
        return true;
    }
    // WindowsApps\Microsoft.DesktopAppInstaller_* (e.g. WindowsPackageManagerServer.exe)
    if comps
        .windows(2)
        .any(|w| w[0] == "windowsapps" && w[1].starts_with("microsoft.desktopappinstaller"))
    {
        return true;
    }
    false
}

fn split_identifier_tokens(raw_stem: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = raw_stem.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if !ch.is_ascii_alphanumeric() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            continue;
        }
        let prev_is_lower_or_digit = i
            .checked_sub(1)
            .and_then(|p| chars.get(p))
            .is_some_and(|p| p.is_ascii_lowercase() || p.is_ascii_digit());
        let next_is_lower = chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase());
        if ch.is_ascii_uppercase()
            && !cur.is_empty()
            && (prev_is_lower_or_digit || (cur.len() > 1 && next_is_lower))
        {
            tokens.push(std::mem::take(&mut cur));
        }
        cur.push(ch.to_ascii_lowercase());
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn is_setup_or_maintenance_stem(raw_stem: &str, stem: &str) -> bool {
    if stem.starts_with("unins")
        || stem.starts_with("setup")
        || stem.starts_with("pinentry")
        || stem.ends_with("setup")
        || stem.ends_with("installer")
        || stem.ends_with("helper")
        || stem.ends_with("broker")
        || stem.ends_with("service")
        || stem.ends_with("daemon")
        || stem.ends_with("managerserver")
        || stem.ends_with("packageserver")
        || stem.ends_with("ipcserver")
        || stem.contains("askpass")
        || stem.contains("updater")
        || stem.contains("crashpad")
        || stem.contains("crashreport")
    {
        return true;
    }
    split_identifier_tokens(raw_stem).iter().any(|tok| {
        matches!(
            tok.as_str(),
            "setup"
                | "installer"
                | "install"
                | "uninstall"
                | "uninstaller"
                | "maintenancetool"
                | "maintenance"
                | "bootstrap"
                | "bootstrapper"
                | "squirrel"
                | "vcredist"
                | "redist"
                | "redistributable"
                | "updater"
                | "autoupdate"
                | "autoupdater"
                | "crashpad"
                | "crashreport"
                | "crashreporter"
                | "crashhandler"
                | "repair"
                | "pinentry"
                | "askpass"
                | "background"
        )
    })
}

pub(crate) fn is_noise(path: &Path) -> bool {
    let raw_name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let raw_stem = raw_name
        .strip_suffix(".exe")
        .or_else(|| raw_name.strip_suffix(".EXE"))
        .unwrap_or(&raw_name);
    let stem = raw_stem.to_ascii_lowercase();

    if is_excluded_system_or_sdk_dir(path) {
        return true;
    }

    if is_windows_system_dir(path) && !is_whitelisted_windows_opener(&stem) {
        return true;
    }

    is_setup_or_maintenance_stem(raw_stem, &stem)
        || matches!(
            stem.as_str(),
            "update"
                | "taskmgr"
                | "regedit"
                | "control"
                | "mmc"
                | "resmon"
                | "charmap"
                | "osk"
                | "magnify"
                | "narrator"
                | "rstrui"
                | "sdclt"
                | "winver"
                | "quickassist"
                | "msiexec"
                | "rundll32"
                | "regsvr32"
                | "appverif"
                | "verifier"
                | "werfault"
                | "werfaultsecure"
                | "wermgr"
                | "dxdiag"
                | "msdt"
                | "dwwin"
                | "drwtsn32"
                | "vsjitdebugger"
                | "mdsched"
                | "msinfo32"
                | "msconfig"
                | "perfmon"
                | "psr"
                | "dfrgui"
                | "cleanmgr"
                | "recoverydrive"
                | "iscsicpl"
                | "licensemanagershellext"
                | "odbcad32"
                | "tabtip"
                | "tabtip32"
                | "appcertui"
                | "mplayer2"
                | "iexplore"
                | "wab"
                | "wabmig"
        )
        // Unknown, truncated or temporarily unreadable headers are not proof of a CLI.
        || File::open(path).ok().and_then(pe_subsystem) == Some(WINDOWS_CUI)
}

#[cfg(windows)]
pub(crate) fn supported_types(path: &Path) -> Vec<String> {
    use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CLASSES_ROOT, KEY_QUERY_VALUE, RegCloseKey, RegEnumValueW, RegOpenKeyExW,
    };
    use windows::core::{HSTRING, PWSTR};

    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    let subkey = HSTRING::from(format!(r"Applications\{name}\SupportedTypes"));
    let mut key = HKEY::default();
    let mut types = Vec::new();
    if unsafe { RegOpenKeyExW(HKEY_CLASSES_ROOT, &subkey, 0, KEY_QUERY_VALUE, &mut key) }
        != ERROR_SUCCESS
    {
        return types;
    }
    let mut buf = [0u16; 260];
    for i in 0..4096 {
        let mut len = buf.len() as u32;
        let status = unsafe {
            RegEnumValueW(
                key,
                i,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if status == ERROR_MORE_DATA {
            continue;
        }
        if status != ERROR_SUCCESS {
            break;
        }
        if len > 1 && buf[0] == b'.' as u16 {
            types.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
    }
    unsafe {
        let _ = RegCloseKey(key);
    }
    types
}

#[cfg(not(windows))]
pub(crate) fn supported_types(_: &Path) -> Vec<String> {
    Vec::new()
}

/// Directories containing an advertised GUI entry. Never collapse shared OS,
/// shim or PATH directories, nor multiple advertised programs in one suite.
#[derive(Default)]
pub(crate) struct Entrypoints {
    dirs: HashSet<Vec<u8>>,
    advertised: HashSet<Vec<u8>>,
    archive_dirs: HashSet<Vec<u8>>,
}

impl Entrypoints {
    pub(crate) fn index(apps: &mut [AppEntry]) -> Self {
        let mut entries = Self::default();
        for app in apps {
            let types = supported_types(&app.exec_path);
            if !app.category_manual {
                app.category = category::infer_category(&app.name, &app.exec_path, &types).into();
            }
            if let Some(dir) = app.exec_path.parent()
                && (matches!(
                    app.source,
                    AppSourceKind::StartMenu | AppSourceKind::Registry
                ) || !types.is_empty()
                    || app
                        .exec_path
                        .file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case("7zFM.exe")))
            {
                let key = normalize_path_key_bytes(dir);
                if app
                    .exec_path
                    .file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("7zFM.exe"))
                {
                    entries.archive_dirs.insert(key.clone());
                }
                entries.dirs.insert(key);
                entries
                    .advertised
                    .insert(normalize_path_key_bytes(&app.exec_path));
            }
        }
        entries
    }

    pub(crate) fn secondary(&self, app: &AppEntry, shared_roots: &HashSet<Vec<u8>>) -> bool {
        if !matches!(
            app.source,
            AppSourceKind::Scoop | AppSourceKind::CustomDir | AppSourceKind::PathEnv
        ) {
            return false;
        }
        let Some(dir) = app.exec_path.parent() else {
            return false;
        };
        let key = normalize_path_key_bytes(dir);
        if !self.dirs.contains(&key)
            || self
                .advertised
                .contains(&normalize_path_key_bytes(&app.exec_path))
        {
            return false;
        }
        let stem = app
            .exec_path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        if (stem == "7zg" && self.archive_dirs.contains(&key)) || stem.ends_with("dialog") {
            return true;
        }
        // A scan root may contain several unrelated portable applications. An
        // advertised executable alone is not evidence that they are auxiliaries.
        let folder = dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        dir.parent().is_some()
            && !shared_roots.contains(&key)
            && !matches!(
                folder.as_str(),
                "windows"
                    | "system32"
                    | "syswow64"
                    | "shims"
                    | "windowsapps"
                    | "tools"
                    | "apps"
                    | "programs"
                    | "bin"
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn image(magic: u16, subsystem: u16) -> Vec<u8> {
        let mut bytes = vec![0; 512];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[60..64].copy_from_slice(&128u32.to_le_bytes());
        let pe = &mut bytes[128..];
        pe[..4].copy_from_slice(b"PE\0\0");
        pe[20..22].copy_from_slice(&224u16.to_le_bytes());
        pe[24..26].copy_from_slice(&magic.to_le_bytes());
        pe[92..94].copy_from_slice(&subsystem.to_le_bytes());
        bytes
    }

    #[test]
    fn reads_pe32_and_pe32_plus() {
        for magic in [0x10b, 0x20b] {
            for sub in [2, 3] {
                assert_eq!(pe_subsystem(Cursor::new(image(magic, sub))), Some(sub));
            }
        }
    }

    #[test]
    fn malformed_headers_are_not_cli_evidence() {
        let bytes = image(0x20b, 3);
        for n in 0..222 {
            assert_eq!(pe_subsystem(Cursor::new(&bytes[..n])), None);
        }
        for offset in [0, 63, 128, 148, 152] {
            let mut corrupt = bytes.clone();
            corrupt[offset] = if offset == 63 { 255 } else { 0 };
            assert_eq!(pe_subsystem(Cursor::new(corrupt)), None);
        }
    }

    #[test]
    fn auto_sources_skip_console_and_noise_without_user_regexes() {
        use super::super::{AppSource, CustomDirSource};
        let root = std::env::temp_dir().join(format!("pylaios_pe_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        for name in [
            "unins001",
            "UninstallTool",
            "update",
            "FooUpdaterSvc",
            "Crashpad_handler",
            "UIHelper",
            "appverif",
            "Main",
        ] {
            std::fs::write(root.join(format!("{name}.exe")), image(0x10b, 2)).unwrap();
        }
        std::fs::write(root.join("random_name.exe"), image(0x20b, 3)).unwrap();
        let src = CustomDirSource {
            root: root.clone(),
            max_depth: 0,
            ignore: vec![],
        };
        let result = src.discover(1).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(result.entries.len(), 1);
        assert_eq!(result.entries[0].name, "Main");
    }

    #[test]
    fn shims_use_real_subsystem_in_both_directions() {
        use super::super::{AppSource, CustomDirSource};
        let root = std::env::temp_dir().join(format!("pylaios_shims_{}", std::process::id()));
        let dir = root.join("shims");
        std::fs::create_dir_all(&dir).unwrap();
        for (name, subsystem) in [("desktop", 2), ("console", 3)] {
            let real = root.join(format!("{name}.exe"));
            std::fs::write(&real, image(0x20b, subsystem)).unwrap();
            std::fs::write(dir.join(format!("{name}.exe")), image(0x10b, 5 - subsystem)).unwrap();
            let shim = format!("\u{feff}path = \"{}\"\nargs = --flag", real.display());
            let data: Vec<_> = shim.encode_utf16().flat_map(u16::to_le_bytes).collect();
            std::fs::write(dir.join(format!("{name}.shim")), data).unwrap();
        }
        let result = CustomDirSource {
            root: dir,
            max_depth: 0,
            ignore: vec![],
        }
        .discover(1)
        .unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(result.entries.len(), 1);
        assert_eq!(result.entries[0].exec_path, root.join("desktop.exe"));
        assert_eq!(result.entries[0].default_args, ["--flag"]);
    }

    #[test]
    fn filters_windows_system_utilities_and_setup_installers() {
        for noise in [
            r"C:\Windows\System32\Taskmgr.exe",
            r"C:\Windows\regedit.exe",
            r"C:\Windows\explorer.exe",
            r"C:\Windows\System32\mmc.exe",
            r"C:\Windows\System32\control.exe",
            r"C:\Windows\SysWOW64\Magnify.exe",
            r"C:\Program Files (x86)\Windows Kits\10\App Certification Kit\appcertui.exe",
            r"C:\Program Files\WindowsApps\Microsoft.DesktopAppInstaller_1.30.320.0_x64__8wekyb3d8bbwe\WindowsPackageManagerServer.exe",
            r"C:\Program Files\Common Files\microsoft shared\ink\TabTip.exe",
            r"C:\Users\demo\scoop\apps\git\current\usr\bin\pinentry.exe",
            r"C:\Users\demo\scoop\apps\git\current\mingw64\libexec\git-core\git-askpass.exe",
            r"C:\Tools\FooSetup.exe",
            r"C:\Tools\app-setup-x64.exe",
            r"C:\Tools\WebInstaller.exe",
            r"C:\Tools\MaintenanceTool.exe",
            r"C:\Tools\vc_redist.x64.exe",
            r"C:\Tools\Squirrel.exe",
        ] {
            assert!(is_noise(Path::new(noise)), "expected noise: {noise}");
        }
        for allowed in [
            r"C:\Windows\System32\notepad.exe",
            r"C:\Windows\System32\mspaint.exe",
            r"C:\Program Files (x86)\Windows Media Player\wmplayer.exe",
            r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_1.25.3131.0_x64__8wekyb3d8bbwe\wt.exe",
            r"C:\Apps\VSCode\Code.exe",
            r"C:\Apps\7-Zip\7zFM.exe",
        ] {
            assert!(!is_noise(Path::new(allowed)), "expected allowed: {allowed}");
        }
    }

    #[test]
    fn prefers_advertised_entries_but_keeps_separate_gui_frontends() {
        use super::super::build_entry;
        let mut apps = [
            ("7zFM", AppSourceKind::StartMenu),
            ("7zG", AppSourceKind::CustomDir),
            ("Other", AppSourceKind::Registry),
        ]
        .map(|(name, source)| {
            build_entry(
                name.into(),
                format!("suite/{name}.exe").into(),
                source,
                vec![],
                None,
                None,
                1,
            )
        });
        let index = Entrypoints::index(&mut apps);
        let shared = HashSet::from([normalize_path_key_bytes(Path::new("suite"))]);
        assert!(!index.secondary(&apps[0], &shared));
        assert!(index.secondary(&apps[1], &shared));
        assert!(!index.secondary(&apps[2], &shared));
        let unrelated = build_entry(
            "Unrelated".into(),
            "suite/portable.exe".into(),
            AppSourceKind::CustomDir,
            vec![],
            None,
            None,
            1,
        );
        assert!(!index.secondary(&unrelated, &shared));
    }
}
