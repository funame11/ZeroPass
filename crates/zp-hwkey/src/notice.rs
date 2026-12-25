//! The window that tells what a prompt of Windows Hello is for.

use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
};
use windows::core::{HSTRING, w};

/// Shows `notice` and waits for the answer. "No" is the default, and what
/// closing the window means.
pub(crate) fn accepted(notice: &str) -> bool {
    let text = HSTRING::from(format!(
        "{notice}\n\nDid you ask for this? If not, choose No.\n\nYes goes on to Windows Hello."
    ));
    let style = MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND;
    // SAFETY: both strings end with a null and live until the call returns;
    // no owner window is given.
    unsafe { MessageBoxW(None, &text, w!("ZeroPass"), style) == IDYES }
}
