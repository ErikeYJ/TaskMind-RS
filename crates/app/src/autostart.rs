#[cfg_attr(test, allow(dead_code))]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg_attr(test, allow(dead_code))]
const VALUE_NAME: &str = "TaskMind-RS";
/// 旧 Electron 版通过 app.setLoginItemSettings 写入的 Run 值名（appId）。
#[cfg_attr(test, allow(dead_code))]
const LEGACY_VALUE_NAME: &str = "com.taskmind.app";

#[cfg(all(windows, not(test)))]
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if enabled {
        let exe = std::env::current_exe().map_err(|e| format!("无法获取程序路径：{e}"))?;
        let command = format!("\"{}\" --hidden", exe.display());
        let (key, _) = hkcu
            .create_subkey(RUN_KEY)
            .map_err(|e| format!("写入开机自启失败：{e}"))?;
        key.set_value(VALUE_NAME, &command)
            .map_err(|e| format!("写入开机自启失败：{e}"))?;
        // 迁移旧版共享设置：移除旧 Electron 的 Run 项，避免开机启动旧程序或重复启动。
        let _ = key.delete_value(LEGACY_VALUE_NAME);
    } else {
        let key = match hkcu.open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE) {
            Ok(key) => key,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(format!("打开自启注册表失败：{error}")),
        };
        for name in [VALUE_NAME, LEGACY_VALUE_NAME] {
            match key.delete_value(name) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(format!("取消开机自启失败：{error}")),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod test_stub {
    use std::sync::Mutex;

    static LAST: Mutex<Option<bool>> = Mutex::new(None);

    pub fn set_enabled(enabled: bool) -> Result<(), String> {
        if let Ok(mut value) = LAST.lock() {
            *value = Some(enabled);
        }
        Ok(())
    }

}

#[cfg(not(all(windows, not(test))))]
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    #[cfg(test)]
    {
        test_stub::set_enabled(enabled)
    }
    #[cfg(not(test))]
    {
        let _ = enabled;
        Ok(())
    }
}

#[cfg(all(test, windows))]
fn _winreg_test_use() {
    let _ = winreg::enums::HKEY_CURRENT_USER;
    let _ = winreg::enums::KEY_SET_VALUE;
}
