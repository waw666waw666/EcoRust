//! 单实例互斥锁、开机自启注册表管理与 Windows 系统深浅主题检测。

use std::ffi::c_void;

use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{
            CloseHandle, GetLastError, BOOL, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND,
            ERROR_SUCCESS, HANDLE,
        },
        System::{
            Registry::{
                RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW,
                RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE,
                REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
            },
            Threading::CreateMutexW,
        },
    },
};

const MUTEX_NAME: PCWSTR = w!("Local\\EcoRust_Clipboard_SingleInstance_v1");
const RUN_SUBKEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE_NAME: PCWSTR = w!("EcoRust");
const PERSONALIZE_SUBKEY: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
const APPS_USE_LIGHT_THEME: PCWSTR = w!("AppsUseLightTheme");

/// 单实例内核互斥量守卫：进程退出或守卫销毁时自动关闭句柄。
pub struct InstanceGuard(HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct RegKeyGuard(HKEY);

impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}

/// 尝试获取 EcoRust 单实例互斥锁：
/// - 首次启动返回 `Ok(Some(InstanceGuard))`
/// - 已有实例运行返回 `Ok(None)`
/// - 系统调用失败返回 `Err(...)`
pub fn acquire_single_instance() -> Result<Option<InstanceGuard>, String> {
    let handle = unsafe { CreateMutexW(None, BOOL(0), MUTEX_NAME) }
        .map_err(|e| format!("创建单实例互斥锁失败: {e}"))?;
    let last_err = unsafe { GetLastError() };
    if last_err == ERROR_ALREADY_EXISTS {
        unsafe {
            let _ = CloseHandle(handle);
        }
        return Ok(None);
    }
    Ok(Some(InstanceGuard(handle)))
}

/// 查询当前用户登录项 `HKCU\...\Run\EcoRust` 是否已开启开机自启。
pub fn is_autostart_enabled() -> bool {
    let mut byte_len: u32 = 0;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_SUBKEY,
            RUN_VALUE_NAME,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut byte_len),
        )
    };
    err == ERROR_SUCCESS && byte_len > 2
}

/// 开启或关闭当前用户开机自启（写入/删除 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 下的 `"EcoRust"` 键值）。
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    if enabled {
        let exe = std::env::current_exe().map_err(|e| format!("获取当前程序路径失败: {e}"))?;
        let quoted = format!("\"{}\"", exe.display());
        let wide: Vec<u16> = quoted.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes =
            unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };

        let mut hkey = HKEY::default();
        let create_err = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                RUN_SUBKEY,
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
        };
        if create_err != ERROR_SUCCESS {
            return Err(format!("打开自启注册表项失败: code={}", create_err.0));
        }
        let key_guard = RegKeyGuard(hkey);

        let set_err =
            unsafe { RegSetValueExW(key_guard.0, RUN_VALUE_NAME, 0, REG_SZ, Some(bytes)) };
        if set_err != ERROR_SUCCESS {
            return Err(format!("写入开机自启注册表值失败: code={}", set_err.0));
        }
        Ok(())
    } else {
        let mut hkey = HKEY::default();
        let open_err =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_SET_VALUE, &mut hkey) };
        if open_err == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if open_err != ERROR_SUCCESS {
            return Err(format!("打开自启注册表项失败: code={}", open_err.0));
        }
        let key_guard = RegKeyGuard(hkey);

        let del_err = unsafe { RegDeleteValueW(key_guard.0, RUN_VALUE_NAME) };
        if del_err == ERROR_SUCCESS || del_err == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("删除开机自启注册表值失败: code={}", del_err.0))
        }
    }
}

/// 读取 Windows 系统应用主题偏好（`AppsUseLightTheme == 0` 表示深色模式）。
pub fn system_prefers_dark() -> bool {
    let mut val: u32 = 1;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PERSONALIZE_SUBKEY,
            APPS_USE_LIGHT_THEME,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut val as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    err == ERROR_SUCCESS && val == 0
}
