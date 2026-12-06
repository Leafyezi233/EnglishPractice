//! Desktop entry point for EnglishPractice.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
fn report_fatal_error(msg: &str) {
    use std::iter::once;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;

    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            hwnd: *mut core::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            utype: u32,
        ) -> i32;
    }

    let title_w: Vec<u16> = std::ffi::OsStr::new("EnglishPractice 启动错误")
        .encode_wide()
        .chain(once(0))
        .collect();
    let body_w: Vec<u16> = std::ffi::OsStr::new(msg)
        .encode_wide()
        .chain(once(0))
        .collect();
    // MB_OK | MB_ICONERROR = 0x00000010
    unsafe {
        MessageBoxW(null_mut(), body_w.as_ptr(), title_w.as_ptr(), 0x10);
    }
}

#[cfg(not(windows))]
fn report_fatal_error(msg: &str) {
    eprintln!("EnglishPractice 启动错误：{msg}");
}

fn main() -> std::process::ExitCode {
    match english_practice::gui::run_gui() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            let msg = format!("{err:#}");
            eprintln!("{msg}");
            report_fatal_error(&msg);
            std::process::ExitCode::FAILURE
        }
    }
}
