#[cfg(windows)]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    const MB_OK: u32 = 0x0000_0000;
    const MB_ICONERROR: u32 = 0x0000_0010;
    const MB_ICONINFORMATION: u32 = 0x0000_0040;

    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleTitleW(lpConsoleTitle: *const u16) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            hWnd: *mut core::ffi::c_void,
            lpText: *const u16,
            lpCaption: *const u16,
            uType: u32,
        ) -> i32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn set_console_title(title: &str) {
        let wide = to_wide(title);
        unsafe {
            SetConsoleTitleW(wide.as_ptr());
        }
    }

    pub fn show_info_box(title: &str, message: &str) {
        let wide_title = to_wide(title);
        let wide_msg = to_wide(message);
        unsafe {
            MessageBoxW(
                core::ptr::null_mut(),
                wide_msg.as_ptr(),
                wide_title.as_ptr(),
                MB_OK | MB_ICONINFORMATION,
            );
        }
    }

    pub fn show_error_box(title: &str, message: &str) {
        let wide_title = to_wide(title);
        let wide_msg = to_wide(message);
        unsafe {
            MessageBoxW(
                core::ptr::null_mut(),
                wide_msg.as_ptr(),
                wide_title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn set_console_title(_title: &str) {}
    pub fn show_info_box(_title: &str, _message: &str) {}
    pub fn show_error_box(_title: &str, _message: &str) {}
}

pub use imp::{set_console_title, show_error_box, show_info_box};
