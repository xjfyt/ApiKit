//! Open only the user-specified, validated server origin. Never include a token.

#[cfg(not(windows))]
pub(super) fn open(origin: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let opener = "/usr/bin/open";
    #[cfg(not(target_os = "macos"))]
    let opener = "/usr/bin/xdg-open";
    let mut child = std::process::Command::new(opener)
        .arg(origin)
        .spawn()
        .map_err(|_| "无法打开浏览器，请手动访问服务器地址")?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(windows)]
pub(super) fn open(origin: &str) -> Result<(), String> {
    use std::ptr::{null, null_mut};
    use windows_sys::{
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        core::w,
    };
    let address: Vec<u16> = origin.encode_utf16().chain([0]).collect();
    // SAFETY: Both strings are NUL-terminated and live for the entire call.
    // The target is an HTTP(S) origin without userinfo, paths or parameters.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            w!("open"),
            address.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize > 32 {
        Ok(())
    } else {
        Err("无法打开浏览器，请手动访问服务器地址".into())
    }
}
