#[cfg(windows)]
pub fn encrypt_secret(plain: &str) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &input,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err("加密失败".to_string());
    }
    let result = unsafe {
        if output.pbData.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec()
        }
    };
    unsafe {
        if !output.pbData.is_null() {
            LocalFree(output.pbData as *mut core::ffi::c_void);
        }
    }
    Ok(result)
}

#[cfg(windows)]
pub fn decrypt_secret(data: &[u8]) -> Result<String, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN,
    };

    let mut input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &mut input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err("解密失败".to_string());
    }
    let bytes = unsafe {
        if output.pbData.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec()
        }
    };
    unsafe {
        if !output.pbData.is_null() {
            LocalFree(output.pbData as *mut core::ffi::c_void);
        }
    }
    String::from_utf8(bytes).map_err(|_| "解密失败".to_string())
}

#[cfg(not(windows))]
pub fn encrypt_secret(_plain: &str) -> Result<Vec<u8>, String> {
    Err("当前系统安全存储不可用".to_string())
}

#[cfg(not(windows))]
pub fn decrypt_secret(_data: &[u8]) -> Result<String, String> {
    Err("当前系统安全存储不可用".to_string())
}

pub fn secret_storage_available() -> bool {
    cfg!(windows)
}
