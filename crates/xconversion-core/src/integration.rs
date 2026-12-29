use anyhow::Result;
#[cfg(windows)]
use std::collections::BTreeSet;
use std::path::Path;

use crate::config::AppConfig;

const COMPACT_SHORTCUTS: &[(&str, &str, &str)] = &[
    ("balanced", "Equilibrado", "compact --preset balanced"),
    ("8mb", "8 MB (Discord)", "compact --preset balanced --max-mb 8"),
    ("16mb", "16 MB (WhatsApp)", "compact --preset balanced --max-mb 16"),
    ("25mb", "25 MB (Email)", "compact --preset balanced --max-mb 25"),
];

#[derive(Debug, Clone)]
pub struct IntegrationStatus {
    pub installed: bool,
    pub details: String,
}

pub struct OsIntegration;

impl OsIntegration {
    pub fn status() -> IntegrationStatus {
        #[cfg(windows)]
        {
            windows_impl::status()
        }
        #[cfg(target_os = "linux")]
        {
            linux_impl::status()
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            IntegrationStatus {
                installed: false,
                details: "Integracao nativa disponivel para Windows e Linux".into(),
            }
        }
    }

    pub fn install(app_exe: &Path, config: &AppConfig) -> Result<String> {
        #[cfg(windows)]
        {
            windows_impl::install(app_exe, config)
        }
        #[cfg(target_os = "linux")]
        {
            linux_impl::install(app_exe, config)
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = (app_exe, config);
            Ok("Integracao nao suportada nesta plataforma".into())
        }
    }

    pub fn uninstall(config: &AppConfig) -> Result<String> {
        #[cfg(windows)]
        {
            windows_impl::uninstall(config)
        }
        #[cfg(target_os = "linux")]
        {
            linux_impl::uninstall(config)
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = config;
            Ok("Nada para remover nesta plataforma".into())
        }
    }
}

#[cfg(windows)]
fn all_supported_extensions(config: &AppConfig) -> BTreeSet<String> {
    let mut exts = BTreeSet::new();
    for p in &config.presets {
        if p.enabled {
            for ext in &p.input_extensions {
                exts.insert(ext.trim_start_matches('.').to_ascii_lowercase());
            }
        }
    }
    exts
}

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use anyhow::Context;
    use std::path::PathBuf;
    use winreg::enums::*;
    use winreg::RegKey;

    const MENU_ROOT_NAME: &str = "XConversion";
    const SHELL_COM_CLSID: &str = "{8F4A9C1D-7E2B-4B8F-9C3E-5D1A2B3C4D5E}";

    pub fn status() -> IntegrationStatus {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let classic_ok = hkcu
            .open_subkey(r"Software\Classes\SystemFileAssociations\.mp4\shell\XConversion")
            .is_ok();
        let com_ok = hkcu
            .open_subkey(format!(r"Software\Classes\CLSID\{SHELL_COM_CLSID}"))
            .is_ok();

        let details = match (com_ok, classic_ok) {
            (true, true) => "Menu Windows 11 (COM/DLL) + Menu Classico ativos".into(),
            (false, true) => "Menu Classico do Explorer ativo (HKCU, sem admin)".into(),
            (true, false) => "COM Shell Extension registrada".into(),
            (false, false) => "Menu de contexto ainda nao registrado".into(),
        };

        IntegrationStatus {
            installed: classic_ok || com_ok,
            details,
        }
    }

    pub fn install(app_exe: &Path, config: &AppConfig) -> Result<String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let exe_str = app_exe.to_string_lossy().to_string();

        // 1. Register cascading classic context menu per extension under HKCU (works on Win10 & Win11 immediately, zero admin)
        let exts = all_supported_extensions(config);
        for ext in &exts {
            let matching = config.matching_presets_for_extension(ext);
            if matching.is_empty() {
                continue;
            }

            let base_key_path = format!(
                r"Software\Classes\SystemFileAssociations\.{ext}\shell\{MENU_ROOT_NAME}"
            );
            let _ = hkcu.delete_subkey_all(&base_key_path);
            let (menu_key, _) = hkcu
                .create_subkey(&base_key_path)
                .with_context(|| format!("Falha criando chave {base_key_path}"))?;

            menu_key.set_value("MUIVerb", &"XConversion")?;
            menu_key.set_value("SubCommands", &"")?;
            menu_key.set_value("Icon", &format!("{exe_str},0"))?;

            let (shell_sub, _) = menu_key.create_subkey("shell")?;

            let mut root_presets = Vec::new();
            let mut folders: Vec<(String, Vec<&crate::config::Preset>)> = Vec::new();
            for p in matching {
                if p.folder_path.is_empty() {
                    root_presets.push(p);
                } else {
                    let folder_name = p.folder_path[0].clone();
                    if let Some((_, list)) = folders.iter_mut().find(|(n, _)| n == &folder_name) {
                        list.push(p);
                    } else {
                        folders.push((folder_name, vec![p]));
                    }
                }
            }

            // Windows Explorer static cascade menus display at most 16 items per level
            // (and some builds count the separator before "Configure presets...").
            // Keep direct presets + Compactar + folders + Configure presets... within 15
            // by placing overflow root presets into "More formats".
            let max_items = 15usize;
            let total_entries = root_presets.len() + folders.len() + 2;
            let (direct_roots, overflow_roots) = if total_entries > max_items {
                let reserve = folders.len() + 3; // folders + "More formats" + "Compactar" + "Configure presets..."
                let keep = max_items.saturating_sub(reserve);
                let split_idx = keep.min(root_presets.len());
                (&root_presets[..split_idx], &root_presets[split_idx..])
            } else {
                (&root_presets[..], &root_presets[..0])
            };

            let mut order_idx = 0usize;
            for preset in direct_roots {
                let item_name = format!("{:02}_{}", order_idx, preset.id);
                order_idx += 1;
                let (item_key, _) = shell_sub.create_subkey(&item_name)?;
                item_key.set_value("MUIVerb", &preset.name)?;
                let (cmd_key, _) = item_key.create_subkey("command")?;
                let cmdline = format!("\"{exe_str}\" convert --preset {} \"%1\"", preset.id);
                cmd_key.set_value("", &cmdline)?;
            }

            // Place Compactar right after direct presets and before folders (zip icon)
            let cmp_key_name = format!("{:02}_compact", order_idx);
            order_idx += 1;
            let (cmp_key, _) = shell_sub.create_subkey(&cmp_key_name)?;
            cmp_key.set_value("MUIVerb", &"Compactar")?;
            cmp_key.set_value("SubCommands", &"")?;
            cmp_key.set_value("Icon", &"imageres.dll,-174")?;
            let (cmp_sub, _) = cmp_key.create_subkey("shell")?;
            for (idx, (slug, label, args)) in COMPACT_SHORTCUTS.iter().enumerate() {
                let (item_key, _) = cmp_sub.create_subkey(format!("{idx:02}_{slug}"))?;
                item_key.set_value("MUIVerb", label)?;
                let (cmd_key, _) = item_key.create_subkey("command")?;
                let cmdline = format!("\"{exe_str}\" {args} \"%1\"");
                cmd_key.set_value("", &cmdline)?;
            }

            let mut write_folder = |folder_name: &str, items: &[&crate::config::Preset]| -> Result<()> {
                let key_name = format!("{:02}_folder", order_idx);
                order_idx += 1;
                let (folder_key, _) = shell_sub.create_subkey(&key_name)?;
                folder_key.set_value("MUIVerb", &folder_name)?;
                folder_key.set_value("SubCommands", &"")?;
                folder_key.set_value("Icon", &"imageres.dll,-3")?;
                let (folder_sub, _) = folder_key.create_subkey("shell")?;
                for (c_idx, preset) in items.iter().enumerate() {
                    let c_name = format!("{:02}_{}", c_idx, preset.id);
                    let (c_key, _) = folder_sub.create_subkey(&c_name)?;
                    c_key.set_value("MUIVerb", &preset.name)?;
                    let (cmd_key, _) = c_key.create_subkey("command")?;
                    let cmdline = format!("\"{exe_str}\" convert --preset {} \"%1\"", preset.id);
                    cmd_key.set_value("", &cmdline)?;
                }
                Ok(())
            };

            if !overflow_roots.is_empty() {
                write_folder("More formats", overflow_roots)?;
            }

            for (folder_name, items) in &folders {
                write_folder(folder_name, items)?;
            }

            // Add Settings entry at the bottom of the submenu with gear icon
            let (cfg_key, _) = shell_sub.create_subkey("99_settings")?;
            cfg_key.set_value("MUIVerb", &"Configure presets...")?;
            cfg_key.set_value("CommandFlags", &0x20u32)?; // ECF_SEPARATORBEFORE
            cfg_key.set_value("Icon", &"imageres.dll,-114")?;
            let (cfg_cmd, _) = cfg_key.create_subkey("command")?;
            cfg_cmd.set_value("", &format!("\"{exe_str}\" settings"))?;
        }

        // 2. If xconversion_shell.dll sits next to xconversion.exe, register its COM CLSID in HKCU
        let dll_path = find_shell_dll(app_exe);
        let mut msg = format!(
            "Menu de contexto classico registrado para {} extensoes (zero processo em segundo plano).",
            exts.len()
        );

        if let Some(dll) = dll_path {
            let clsid_path = format!(r"Software\Classes\CLSID\{SHELL_COM_CLSID}");
            let (clsid_key, _) = hkcu.create_subkey(&clsid_path)?;
            clsid_key.set_value("", &"XConversion Explorer Command")?;
            let (inproc, _) = clsid_key.create_subkey("InprocServer32")?;
            inproc.set_value("", &dll.to_string_lossy().to_string())?;
            inproc.set_value("ThreadingModel", &"Apartment")?;

            // 3. Automatically try registering Windows 11 Modern Top-Level Context Menu via Sparse AppxManifest
            if let Some(dir) = app_exe.parent() {
                let manifest = dir.join("AppxManifest.xml");
                if manifest.exists() && try_register_sparse_package(&manifest, dir) {
                    msg.push_str(
                        "\nMenu moderno do Windows 11 (primeiro nivel) registrado com sucesso!",
                    );
                } else {
                    msg.push_str(
                        "\nCOM DLL nativa registrada. (Para o menu moderno no primeiro clique do Windows 11 sem certificado da Store, ative 'Modo de Desenvolvedor' nas Configuracoes do Windows e clique em Registrar novamente.)",
                    );
                }
            }
        }

        Ok(msg)
    }

    pub fn uninstall(config: &AppConfig) -> Result<String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let exts = all_supported_extensions(config);
        for ext in &exts {
            let base_key_path = format!(
                r"Software\Classes\SystemFileAssociations\.{ext}\shell\{MENU_ROOT_NAME}"
            );
            let _ = hkcu.delete_subkey_all(&base_key_path);
        }
        let _ = hkcu.delete_subkey_all(format!(r"Software\Classes\CLSID\{SHELL_COM_CLSID}"));
        try_unregister_sparse_package();
        Ok("Menu de contexto do XConversion removido do sistema.".into())
    }

    fn try_register_sparse_package(manifest: &Path, external_location: &Path) -> bool {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let script = format!(
            "Add-AppxPackage -Register '{}' -ExternalLocation '{}' -ErrorAction Stop",
            manifest.display().to_string().replace('\'', "''"),
            external_location.display().to_string().replace('\'', "''"),
        );

        std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &script,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    fn try_unregister_sparse_package() {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let _ = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "Get-AppxPackage -Name 'XConversion.ShellExtension' -ErrorAction SilentlyContinue | Remove-AppxPackage -ErrorAction SilentlyContinue",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }

    fn find_shell_dll(app_exe: &Path) -> Option<PathBuf> {
        let dir = app_exe.parent()?;
        let candidate = dir.join("xconversion_shell.dll");
        if candidate.exists() {
            Some(candidate)
        } else {
            None
        }
    }
}

#[cfg(target_os = "linux")]
mod linux_impl {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    fn home_dir() -> PathBuf {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn status() -> IntegrationStatus {
        let home = home_dir();
        let dolphin = home.join(".local/share/kio/servicemenus/xconversion.desktop").exists();
        let nautilus = home.join(".local/share/nautilus/scripts/XConversion").exists();
        let nemo = home.join(".local/share/nemo/actions/xconversion-to-mp4.nemo_action").exists();

        let mut active = Vec::new();
        if dolphin {
            active.push("KDE Dolphin");
        }
        if nautilus {
            active.push("GNOME Nautilus");
        }
        if nemo {
            active.push("Nemo");
        }

        if active.is_empty() {
            IntegrationStatus {
                installed: false,
                details: "Menus de contexto Linux ainda nao instalados".into(),
            }
        } else {
            IntegrationStatus {
                installed: true,
                details: format!("Ativo em: {}", active.join(", ")),
            }
        }
    }

    pub fn install(app_exe: &Path, config: &AppConfig) -> Result<String> {
        let home = home_dir();
        let exe = app_exe.to_string_lossy().to_string();
        let enabled_presets: Vec<_> = config.presets.iter().filter(|p| p.enabled).collect();

        // 1. Desktop Application Entry (~/.local/share/applications/xconversion.desktop)
        let apps_dir = home.join(".local/share/applications");
        std::fs::create_dir_all(&apps_dir)?;
        let app_desktop = format!(
            "[Desktop Entry]\nType=Application\nName=XConversion\nComment=Conversor universal de arquivos em Rust\nExec=\"{exe}\" %F\nTerminal=false\nCategories=AudioVideo;Graphics;Utility;\n"
        );
        std::fs::write(apps_dir.join("xconversion.desktop"), app_desktop)?;

        // 2. KDE Dolphin ServiceMenu (~/.local/share/kio/servicemenus/xconversion.desktop)
        let kio_dir = home.join(".local/share/kio/servicemenus");
        std::fs::create_dir_all(&kio_dir)?;
        let mut action_ids: Vec<String> = enabled_presets.iter().map(|p| p.id.clone()).collect();
        for (slug, _, _) in COMPACT_SHORTCUTS {
            action_ids.push(format!("compact-{slug}"));
        }
        let has_extra_docs = enabled_presets
            .iter()
            .any(|p| matches!(p.category.as_str(), "Document" | "Data" | "Archive"));
        let mime_types = if has_extra_docs {
            "video/*;audio/*;image/*;text/*;application/*;"
        } else {
            "video/*;audio/*;image/*;"
        };
        let mut dolphin = format!(
            "[Desktop Entry]\nType=Service\nMimeType={mime_types}\nActions={};\nX-KDE-Submenu=XConversion\n\n",
            action_ids.join(";")
        );
        for p in &enabled_presets {
            let label = p.display_sidebar_name();
            dolphin.push_str(&format!(
                "[Desktop Action {}]\nName={}\nExec=\"{}\" convert --preset {} %F\n\n",
                p.id, label, exe, p.id
            ));
        }
        for (slug, label, args) in COMPACT_SHORTCUTS {
            dolphin.push_str(&format!(
                "[Desktop Action compact-{slug}]\nName=Compactar: {label}\nExec=\"{exe}\" {args} %F\n\n"
            ));
        }
        let dolphin_path = kio_dir.join("xconversion.desktop");
        std::fs::write(&dolphin_path, dolphin)?;
        std::fs::set_permissions(&dolphin_path, std::fs::Permissions::from_mode(0o755))?;

        // 3. GNOME Nautilus Scripts (~/.local/share/nautilus/scripts/XConversion/[Folder/]<Preset>)
        let naut_dir = home.join(".local/share/nautilus/scripts/XConversion");
        if naut_dir.exists() {
            let _ = std::fs::remove_dir_all(&naut_dir);
        }
        std::fs::create_dir_all(&naut_dir)?;
        for p in &enabled_presets {
            let target_dir = if p.folder_path.is_empty() {
                naut_dir.clone()
            } else {
                let d = naut_dir.join(p.folder_path[0].replace('/', "-"));
                std::fs::create_dir_all(&d)?;
                d
            };
            let safe_name = p.name.replace('/', "-");
            let script_path = target_dir.join(safe_name);
            let script = format!(
                "#!/usr/bin/env bash\nexec \"{exe}\" convert --preset {} \"$@\"\n",
                p.id
            );
            std::fs::write(&script_path, script)?;
            std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755))?;
        }
        let naut_compact = naut_dir.join("Compactar");
        std::fs::create_dir_all(&naut_compact)?;
        for (_, label, args) in COMPACT_SHORTCUTS {
            let script_path = naut_compact.join(label.replace('/', "-"));
            let script = format!("#!/usr/bin/env bash\nexec \"{exe}\" {args} \"$@\"\n");
            std::fs::write(&script_path, script)?;
            std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755))?;
        }

        // 4. Cinnamon Nemo Actions (~/.local/share/nemo/actions/)
        let nemo_dir = home.join(".local/share/nemo/actions");
        std::fs::create_dir_all(&nemo_dir)?;
        for p in &enabled_presets {
            let exts = p.input_extensions.join(";");
            let action = format!(
                "[Nemo Action]\nName=XConversion: {}\nExec=\"{}\" convert --preset {} %F\nSelection=any\nExtensions={};\n",
                p.display_sidebar_name(), exe, p.id, exts
            );
            std::fs::write(
                nemo_dir.join(format!("xconversion-{}.nemo_action", p.id)),
                action,
            )?;
        }
        for (slug, label, args) in COMPACT_SHORTCUTS {
            let action = format!(
                "[Nemo Action]\nName=XConversion Compactar: {label}\nExec=\"{exe}\" {args} %F\nSelection=any\nExtensions=any;\n"
            );
            std::fs::write(
                nemo_dir.join(format!("xconversion-compact-{slug}.nemo_action")),
                action,
            )?;
        }

        Ok(format!(
            "Integracao Linux instalada para KDE Dolphin, GNOME Nautilus e Nemo ({} presets).",
            enabled_presets.len()
        ))
    }

    pub fn uninstall(config: &AppConfig) -> Result<String> {
        let home = home_dir();
        let _ = std::fs::remove_file(home.join(".local/share/applications/xconversion.desktop"));
        let _ = std::fs::remove_file(home.join(".local/share/kio/servicemenus/xconversion.desktop"));
        let _ = std::fs::remove_dir_all(home.join(".local/share/nautilus/scripts/XConversion"));
        for p in &config.presets {
            let _ = std::fs::remove_file(
                home.join(format!(
                    ".local/share/nemo/actions/xconversion-{}.nemo_action",
                    p.id
                )),
            );
        }
        for (slug, _, _) in COMPACT_SHORTCUTS {
            let _ = std::fs::remove_file(home.join(format!(
                ".local/share/nemo/actions/xconversion-compact-{slug}.nemo_action"
            )));
        }
        Ok("Integracao de menu de contexto Linux removida.".into())
    }
}
