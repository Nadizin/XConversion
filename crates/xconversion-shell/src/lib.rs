#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
mod win_shell {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::SystemTime;

    use windows::Win32::Foundation::{
        CLASS_E_CLASSNOTAVAILABLE, E_INVALIDARG, E_NOINTERFACE, HMODULE, MAX_PATH, S_FALSE, S_OK,
    };
    use windows::Win32::System::Com::{
        CoTaskMemAlloc, IBindCtx, IClassFactory, IClassFactory_Impl,
    };
    use windows::Win32::System::LibraryLoader::{
        GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
        GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    };
    use windows::Win32::UI::Shell::{
        IEnumExplorerCommand, IEnumExplorerCommand_Impl, IExplorerCommand, IExplorerCommand_Impl,
        IShellItemArray, ECF_DEFAULT, ECF_HASSUBCOMMANDS, ECF_SEPARATORBEFORE, ECS_ENABLED,
        ECS_HIDDEN, SIGDN_FILESYSPATH,
    };
    use windows_core::{implement, IUnknown, Interface, Ref, BOOL, GUID, HRESULT, PCWSTR, PWSTR};

    use xconversion_config::{AppConfig, AppPaths};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// CLSID: {8F4A9C1D-7E2B-4B8F-9C3E-5D1A2B3C4D5E}
    pub const CLSID_XCONVERSION_COMMAND: GUID =
        GUID::from_u128(0x8F4A9C1D_7E2B_4B8F_9C3E_5D1A2B3C4D5E);

    static OBJECT_COUNT: AtomicU32 = AtomicU32::new(0);

    fn alloc_co_task_pwstr(text: &str) -> windows_core::Result<PWSTR> {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = wide.len() * std::mem::size_of::<u16>();
        unsafe {
            let ptr = CoTaskMemAlloc(bytes) as *mut u16;
            if ptr.is_null() {
                return Err(windows_core::Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            Ok(PWSTR(ptr))
        }
    }

    fn resolve_xconversion_exe() -> PathBuf {
        unsafe {
            let mut hmodule = HMODULE::default();
            let ok = GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                    | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                PCWSTR(resolve_xconversion_exe as *const u16),
                &mut hmodule,
            );
            if ok.is_ok() {
                let mut buf = [0u16; MAX_PATH as usize];
                let len = GetModuleFileNameW(Some(hmodule), &mut buf) as usize;
                if len > 0 {
                    let dll_path = PathBuf::from(OsString::from_wide(&buf[..len]));
                    if let Some(dir) = dll_path.parent() {
                        let candidate = dir.join("xconversion.exe");
                        if candidate.exists() {
                            return candidate;
                        }
                    }
                }
            }
        }
        PathBuf::from("xconversion.exe")
    }

    fn extract_selected_paths(psi_item_array: Option<&IShellItemArray>) -> Vec<PathBuf> {
        let Some(arr) = psi_item_array else {
            return Vec::new();
        };
        let mut out = Vec::new();
        unsafe {
            let count = arr.GetCount().unwrap_or(0);
            for i in 0..count {
                if let Ok(item) = arr.GetItemAt(i) {
                    if let Ok(pwstr) = item.GetDisplayName(SIGDN_FILESYSPATH) {
                        if let Ok(s) = pwstr.to_string() {
                            out.push(PathBuf::from(s));
                        }
                        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as _));
                    }
                }
            }
        }
        out
    }

    struct CachedShellConfig {
        stamp: (Option<SystemTime>, u64),
        config: Arc<AppConfig>,
    }

    static CONFIG_CACHE: OnceLock<Mutex<Option<CachedShellConfig>>> = OnceLock::new();

    fn load_config() -> Arc<AppConfig> {
        let Ok(paths) = AppPaths::resolve() else {
            return Arc::new(AppConfig::default());
        };
        let cfg_path = paths.config_file();
        let stamp = std::fs::metadata(&cfg_path)
            .ok()
            .map(|m| (m.modified().ok(), m.len()));

        let cache = CONFIG_CACHE.get_or_init(|| Mutex::new(None));
        if let Ok(guard) = cache.lock() {
            if let (Some(ref cached), Some(cur_stamp)) = (&*guard, stamp) {
                if cached.stamp == cur_stamp {
                    return Arc::clone(&cached.config);
                }
            }
        }

        let loaded = Arc::new(AppConfig::load_or_create(&paths).unwrap_or_default());
        if let Some(cur_stamp) = stamp {
            if let Ok(mut guard) = cache.lock() {
                *guard = Some(CachedShellConfig {
                    stamp: cur_stamp,
                    config: Arc::clone(&loaded),
                });
            }
        }
        loaded
    }

    // =========================================================================
    // Root Submenu Command ("XConversion >")
    // =========================================================================
    #[implement(IExplorerCommand)]
    struct RootExplorerCommand;

    impl RootExplorerCommand {
        fn new() -> Self {
            OBJECT_COUNT.fetch_add(1, Ordering::Relaxed);
            Self
        }
    }

    impl Drop for RootExplorerCommand {
        fn drop(&mut self) {
            OBJECT_COUNT.fetch_sub(1, Ordering::Relaxed);
        }
    }

    impl IExplorerCommand_Impl for RootExplorerCommand_Impl {
        fn GetTitle(
            &self,
            _psiitemarray: Ref<'_, IShellItemArray>,
        ) -> windows_core::Result<PWSTR> {
            alloc_co_task_pwstr("XConversion")
        }

        fn GetIcon(
            &self,
            _psiitemarray: Ref<'_, IShellItemArray>,
        ) -> windows_core::Result<PWSTR> {
            let exe = resolve_xconversion_exe();
            alloc_co_task_pwstr(&format!("{},0", exe.display()))
        }

        fn GetToolTip(
            &self,
            _psiitemarray: Ref<'_, IShellItemArray>,
        ) -> windows_core::Result<PWSTR> {
            alloc_co_task_pwstr("Converter arquivos rapidamente com XConversion")
        }

        fn GetCanonicalName(&self) -> windows_core::Result<GUID> {
            Ok(CLSID_XCONVERSION_COMMAND)
        }

        fn GetState(
            &self,
            psiitemarray: Ref<'_, IShellItemArray>,
            _foktobeslow: BOOL,
        ) -> windows_core::Result<u32> {
            let paths = extract_selected_paths(psiitemarray.as_ref());
            if paths.is_empty() {
                return Ok(ECS_HIDDEN.0 as u32);
            }
            let cfg = load_config();
            let any_match = paths.iter().any(|path| {
                cfg.presets.iter().any(|p| p.enabled && p.matches_path(path))
            });
            if any_match {
                Ok(ECS_ENABLED.0 as u32)
            } else {
                Ok(ECS_HIDDEN.0 as u32)
            }
        }

        fn Invoke(
            &self,
            _psiitemarray: Ref<'_, IShellItemArray>,
            _pbc: Ref<'_, IBindCtx>,
        ) -> windows_core::Result<()> {
            Ok(())
        }

        fn GetFlags(&self) -> windows_core::Result<u32> {
            Ok(ECF_HASSUBCOMMANDS.0 as u32)
        }

        fn EnumSubCommands(&self) -> windows_core::Result<IEnumExplorerCommand> {
            let cfg = load_config();
            let mut items: Vec<IExplorerCommand> = Vec::new();
            let mut folders: Vec<(String, Vec<IExplorerCommand>)> = Vec::new();

            for p in cfg.presets.iter().filter(|p| p.enabled) {
                if p.folder_path.is_empty() {
                    items.push(
                        PresetExplorerCommand::new(
                            p.id.clone(),
                            p.name.clone(),
                            p.input_extensions.clone(),
                            false,
                        )
                        .into(),
                    );
                } else {
                    let folder_name = p.folder_path[0].clone();
                    let child: IExplorerCommand = PresetExplorerCommand::new(
                        p.id.clone(),
                        p.name.clone(),
                        p.input_extensions.clone(),
                        false,
                    )
                    .into();
                    if let Some((_, list)) = folders.iter_mut().find(|(n, _)| n == &folder_name) {
                        list.push(child);
                    } else {
                        folders.push((folder_name, vec![child]));
                    }
                }
            }

            let compact_children: Vec<IExplorerCommand> = vec![
                CompactExplorerCommand::new("Equilibrado".into(), "balanced".into(), None).into(),
                CompactExplorerCommand::new("8 MB (Discord)".into(), "balanced".into(), Some(8))
                    .into(),
                CompactExplorerCommand::new(
                    "16 MB (WhatsApp)".into(),
                    "balanced".into(),
                    Some(16),
                )
                .into(),
                CompactExplorerCommand::new("25 MB (Email)".into(), "balanced".into(), Some(25))
                    .into(),
            ];
            items.push(
                FolderExplorerCommand::new(
                    "Compactar".into(),
                    "imageres.dll,-174",
                    compact_children,
                )
                .into(),
            );

            for (folder_name, children) in folders {
                items.push(
                    FolderExplorerCommand::new(folder_name, "imageres.dll,-3", children).into(),
                );
            }

            items.push(
                PresetExplorerCommand::new(
                    "__settings__".into(),
                    "Configure presets...".into(),
                    Vec::new(),
                    true,
                )
                .into(),
            );

            Ok(PresetEnumerator::new(items).into())
        }
    }

    // =========================================================================
    // Nested Folder Submenu ("Scale 75%", "Scale 720p", "Rotate left", etc.)
    // =========================================================================
    #[implement(IExplorerCommand)]
    struct FolderExplorerCommand {
        title: String,
        icon: &'static str,
        children: Vec<IExplorerCommand>,
    }

    impl FolderExplorerCommand {
        fn new(title: String, icon: &'static str, children: Vec<IExplorerCommand>) -> Self {
            OBJECT_COUNT.fetch_add(1, Ordering::Relaxed);
            Self {
                title,
                icon,
                children,
            }
        }
    }

    impl Drop for FolderExplorerCommand {
        fn drop(&mut self) {
            OBJECT_COUNT.fetch_sub(1, Ordering::Relaxed);
        }
    }

    impl IExplorerCommand_Impl for FolderExplorerCommand_Impl {
        fn GetTitle(
            &self,
            _psiitemarray: Ref<'_, IShellItemArray>,
        ) -> windows_core::Result<PWSTR> {
            alloc_co_task_pwstr(&self.title)
        }

        fn GetIcon(
            &self,
            _psiitemarray: Ref<'_, IShellItemArray>,
        ) -> windows_core::Result<PWSTR> {
            alloc_co_task_pwstr(self.icon)
        }

        fn GetToolTip(
            &self,
            _psiitemarray: Ref<'_, IShellItemArray>,
        ) -> windows_core::Result<PWSTR> {
            alloc_co_task_pwstr(&self.title)
        }

        fn GetCanonicalName(&self) -> windows_core::Result<GUID> {
            Ok(GUID::zeroed())
        }

        fn GetState(
            &self,
            psiitemarray: Ref<'_, IShellItemArray>,
            foktobeslow: BOOL,
        ) -> windows_core::Result<u32> {
            for child in &self.children {
                if let Ok(state) =
                    unsafe { child.GetState(psiitemarray.as_ref(), foktobeslow.as_bool()) }
                {
                    if state != (ECS_HIDDEN.0 as u32) {
                        return Ok(ECS_ENABLED.0 as u32);
                    }
                }
            }
            Ok(ECS_HIDDEN.0 as u32)
        }

        fn Invoke(
            &self,
            _psiitemarray: Ref<'_, IShellItemArray>,
            _pbc: Ref<'_, IBindCtx>,
        ) -> windows_core::Result<()> {
            Ok(())
        }

        fn GetFlags(&self) -> windows_core::Result<u32> {
            Ok(ECF_HASSUBCOMMANDS.0 as u32)
        }

        fn EnumSubCommands(&self) -> windows_core::Result<IEnumExplorerCommand> {
            Ok(PresetEnumerator::new(self.children.clone()).into())
        }
    }

    // =========================================================================
    // Child Preset Command ("MP4 (H.264 GPU)", "MP3 (320 kbps)", etc.)
    // =========================================================================
    #[implement(IExplorerCommand)]
    struct PresetExplorerCommand {
        preset_id: String,
        title: String,
        extensions: Vec<String>,
        is_settings: bool,
    }

    impl PresetExplorerCommand {
        fn new(
            preset_id: String,
            title: String,
            extensions: Vec<String>,
            is_settings: bool,
        ) -> Self {
            OBJECT_COUNT.fetch_add(1, Ordering::Relaxed);
            Self {
                preset_id,
                title,
                extensions,
                is_settings,
            }
        }
    }

    impl Drop for PresetExplorerCommand {
        fn drop(&mut self) {
            OBJECT_COUNT.fetch_sub(1, Ordering::Relaxed);
        }
    }

    impl IExplorerCommand_Impl for PresetExplorerCommand_Impl {
        fn GetTitle(
            &self,
            _psiitemarray: Ref<'_, IShellItemArray>,
        ) -> windows_core::Result<PWSTR> {
            alloc_co_task_pwstr(&self.title)
        }

        fn GetIcon(
            &self,
            _psiitemarray: Ref<'_, IShellItemArray>,
        ) -> windows_core::Result<PWSTR> {
            if self.is_settings {
                alloc_co_task_pwstr("imageres.dll,-114")
            } else {
                Err(windows_core::Error::from(windows::Win32::Foundation::E_NOTIMPL))
            }
        }

        fn GetToolTip(
            &self,
            _psiitemarray: Ref<'_, IShellItemArray>,
        ) -> windows_core::Result<PWSTR> {
            alloc_co_task_pwstr(&self.title)
        }

        fn GetCanonicalName(&self) -> windows_core::Result<GUID> {
            Ok(GUID::zeroed())
        }

        fn GetState(
            &self,
            psiitemarray: Ref<'_, IShellItemArray>,
            _foktobeslow: BOOL,
        ) -> windows_core::Result<u32> {
            if self.is_settings {
                return Ok(ECS_ENABLED.0 as u32);
            }
            let paths = extract_selected_paths(psiitemarray.as_ref());
            if paths.is_empty() {
                return Ok(ECS_ENABLED.0 as u32);
            }
            let matches = paths.iter().any(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .map(|ext| {
                        self.extensions
                            .iter()
                            .any(|cand| cand.eq_ignore_ascii_case(ext))
                    })
                    .unwrap_or(false)
            });
            if matches {
                Ok(ECS_ENABLED.0 as u32)
            } else {
                Ok(ECS_HIDDEN.0 as u32)
            }
        }

        fn Invoke(
            &self,
            psiitemarray: Ref<'_, IShellItemArray>,
            _pbc: Ref<'_, IBindCtx>,
        ) -> windows_core::Result<()> {
            let exe = resolve_xconversion_exe();
            let mut cmd = Command::new(exe);
            cmd.creation_flags(CREATE_NO_WINDOW);

            if self.is_settings {
                cmd.arg("settings");
            } else {
                let paths = extract_selected_paths(psiitemarray.as_ref());
                if paths.is_empty() {
                    return Ok(());
                }
                cmd.args(["convert", "--preset", &self.preset_id]);
                for p in paths {
                    cmd.arg(p);
                }
            }

            let _ = cmd.spawn();
            Ok(())
        }

        fn GetFlags(&self) -> windows_core::Result<u32> {
            if self.is_settings {
                Ok(ECF_SEPARATORBEFORE.0 as u32)
            } else {
                Ok(ECF_DEFAULT.0 as u32)
            }
        }

        fn EnumSubCommands(&self) -> windows_core::Result<IEnumExplorerCommand> {
            Err(windows_core::Error::from(windows::Win32::Foundation::E_NOTIMPL))
        }
    }

    // =========================================================================
    // Compact Shortcut Command ("Compactar > Equilibrado / 8 MB / 16 MB / 25 MB")
    // =========================================================================
    #[implement(IExplorerCommand)]
    struct CompactExplorerCommand {
        title: String,
        preset: String,
        max_mb: Option<u32>,
    }

    impl CompactExplorerCommand {
        fn new(title: String, preset: String, max_mb: Option<u32>) -> Self {
            OBJECT_COUNT.fetch_add(1, Ordering::Relaxed);
            Self {
                title,
                preset,
                max_mb,
            }
        }
    }

    impl Drop for CompactExplorerCommand {
        fn drop(&mut self) {
            OBJECT_COUNT.fetch_sub(1, Ordering::Relaxed);
        }
    }

    impl IExplorerCommand_Impl for CompactExplorerCommand_Impl {
        fn GetTitle(
            &self,
            _psiitemarray: Ref<'_, IShellItemArray>,
        ) -> windows_core::Result<PWSTR> {
            alloc_co_task_pwstr(&self.title)
        }

        fn GetIcon(
            &self,
            _psiitemarray: Ref<'_, IShellItemArray>,
        ) -> windows_core::Result<PWSTR> {
            Err(windows_core::Error::from(windows::Win32::Foundation::E_NOTIMPL))
        }

        fn GetToolTip(
            &self,
            _psiitemarray: Ref<'_, IShellItemArray>,
        ) -> windows_core::Result<PWSTR> {
            alloc_co_task_pwstr(&self.title)
        }

        fn GetCanonicalName(&self) -> windows_core::Result<GUID> {
            Ok(GUID::zeroed())
        }

        fn GetState(
            &self,
            psiitemarray: Ref<'_, IShellItemArray>,
            _foktobeslow: BOOL,
        ) -> windows_core::Result<u32> {
            if extract_selected_paths(psiitemarray.as_ref()).is_empty() {
                Ok(ECS_HIDDEN.0 as u32)
            } else {
                Ok(ECS_ENABLED.0 as u32)
            }
        }

        fn Invoke(
            &self,
            psiitemarray: Ref<'_, IShellItemArray>,
            _pbc: Ref<'_, IBindCtx>,
        ) -> windows_core::Result<()> {
            let paths = extract_selected_paths(psiitemarray.as_ref());
            if paths.is_empty() {
                return Ok(());
            }
            let exe = resolve_xconversion_exe();
            let mut cmd = Command::new(exe);
            cmd.creation_flags(CREATE_NO_WINDOW);
            cmd.args(["compact", "--preset", &self.preset]);
            if let Some(mb) = self.max_mb {
                cmd.args(["--max-mb", &mb.to_string()]);
            }
            for p in paths {
                cmd.arg(p);
            }
            let _ = cmd.spawn();
            Ok(())
        }

        fn GetFlags(&self) -> windows_core::Result<u32> {
            Ok(ECF_DEFAULT.0 as u32)
        }

        fn EnumSubCommands(&self) -> windows_core::Result<IEnumExplorerCommand> {
            Err(windows_core::Error::from(windows::Win32::Foundation::E_NOTIMPL))
        }
    }

    // =========================================================================
    // Submenu Enumerator
    // =========================================================================
    #[implement(IEnumExplorerCommand)]
    struct PresetEnumerator {
        items: Vec<IExplorerCommand>,
        index: Mutex<usize>,
    }

    impl PresetEnumerator {
        fn new(items: Vec<IExplorerCommand>) -> Self {
            OBJECT_COUNT.fetch_add(1, Ordering::Relaxed);
            Self {
                items,
                index: Mutex::new(0),
            }
        }
    }

    impl Drop for PresetEnumerator {
        fn drop(&mut self) {
            OBJECT_COUNT.fetch_sub(1, Ordering::Relaxed);
        }
    }

    impl IEnumExplorerCommand_Impl for PresetEnumerator_Impl {
        fn Next(
            &self,
            celt: u32,
            puco: *mut Option<IExplorerCommand>,
            pceltfetched: *mut u32,
        ) -> HRESULT {
            if puco.is_null() {
                return E_INVALIDARG;
            }
            let mut idx = self.index.lock().unwrap();
            let mut fetched = 0u32;
            while fetched < celt && *idx < self.items.len() {
                unsafe {
                    puco.add(fetched as usize)
                        .write(Some(self.items[*idx].clone()));
                }
                *idx += 1;
                fetched += 1;
            }
            if !pceltfetched.is_null() {
                unsafe {
                    *pceltfetched = fetched;
                }
            }
            if fetched == celt {
                S_OK
            } else {
                S_FALSE
            }
        }

        fn Skip(&self, celt: u32) -> windows_core::Result<()> {
            let mut idx = self.index.lock().unwrap();
            *idx = (*idx).saturating_add(celt as usize).min(self.items.len());
            Ok(())
        }

        fn Reset(&self) -> windows_core::Result<()> {
            let mut idx = self.index.lock().unwrap();
            *idx = 0;
            Ok(())
        }

        fn Clone(&self) -> windows_core::Result<IEnumExplorerCommand> {
            let current = *self.index.lock().unwrap();
            let clone = PresetEnumerator {
                items: self.items.clone(),
                index: Mutex::new(current),
            };
            OBJECT_COUNT.fetch_add(1, Ordering::Relaxed);
            Ok(clone.into())
        }
    }

    // =========================================================================
    // COM ClassFactory + DLL Exports
    // =========================================================================
    #[implement(IClassFactory)]
    struct ShellClassFactory;

    impl IClassFactory_Impl for ShellClassFactory_Impl {
        fn CreateInstance(
            &self,
            punkouter: Ref<'_, IUnknown>,
            riid: *const GUID,
            ppvobject: *mut *mut core::ffi::c_void,
        ) -> windows_core::Result<()> {
            if punkouter.is_some() {
                return Err(windows_core::Error::from(
                    windows::Win32::Foundation::CLASS_E_NOAGGREGATION,
                ));
            }
            if riid.is_null() || ppvobject.is_null() {
                return Err(E_INVALIDARG.into());
            }
            let cmd: IExplorerCommand = RootExplorerCommand::new().into();
            unsafe { cmd.query(riid, ppvobject).ok() }
        }

        fn LockServer(&self, flock: BOOL) -> windows_core::Result<()> {
            if flock.as_bool() {
                OBJECT_COUNT.fetch_add(1, Ordering::Relaxed);
            } else {
                OBJECT_COUNT.fetch_sub(1, Ordering::Relaxed);
            }
            Ok(())
        }
    }

    #[no_mangle]
    pub unsafe extern "system" fn DllGetClassObject(
        rclsid: *const GUID,
        riid: *const GUID,
        ppv: *mut *mut core::ffi::c_void,
    ) -> HRESULT {
        if rclsid.is_null() || riid.is_null() || ppv.is_null() {
            return E_INVALIDARG;
        }
        if *rclsid != CLSID_XCONVERSION_COMMAND {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = ShellClassFactory.into();
        let hr = factory.query(riid, ppv);
        if hr.is_err() {
            E_NOINTERFACE
        } else {
            S_OK
        }
    }

    #[no_mangle]
    pub extern "system" fn DllCanUnloadNow() -> HRESULT {
        if OBJECT_COUNT.load(Ordering::Relaxed) == 0 {
            S_OK
        } else {
            S_FALSE
        }
    }
}
