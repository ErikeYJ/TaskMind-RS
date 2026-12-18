#[cfg_attr(test, allow(dead_code))]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg_attr(test, allow(dead_code))]
const VALUE_NAME: &str = "TaskMind-RS";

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
    } else {
        let key = hkcu
            .open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE)
            .map_err(|e| format!("打开自启注册表失败：{e}"))?;
        match key.delete_value(VALUE_NAME) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("取消开机自启失败：{error}")),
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
