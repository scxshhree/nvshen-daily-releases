use windows_sys::Win32::{
    Foundation::{GlobalFree, HGLOBAL, HWND},
    System::{
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
        Ole::CF_UNICODETEXT,
    },
    UI::WindowsAndMessaging::GetForegroundWindow,
};

struct Clipboard;

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

struct TextAllocation(HGLOBAL);

impl Drop for TextAllocation {
    fn drop(&mut self) {
        unsafe { GlobalFree(self.0) };
    }
}

fn encode_text(text: &str) -> Vec<u16> {
    // CF_UNICODETEXT uses CRLF and a terminating NUL.
    let mut encoded = Vec::with_capacity(text.len() + 1);
    let mut units = text.encode_utf16().peekable();
    while let Some(unit) = units.next() {
        match unit {
            0x0d | 0x0a => {
                if unit == 0x0d && units.peek() == Some(&0x0a) {
                    units.next();
                }
                encoded.extend([0x0d, 0x0a]);
            }
            _ => encoded.push(unit),
        }
    }
    encoded.push(0);
    encoded
}

pub(super) fn write_text(window: HWND, text: &str) -> Result<(), String> {
    if window.is_null() || unsafe { GetForegroundWindow() } != window {
        return Err("请回到女神日常主窗口再复制".into());
    }
    let text = encode_text(text);
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, text.len() * size_of::<u16>()) };
    if memory.is_null() {
        return Err("未能准备剪贴板内容".into());
    }
    let allocation = TextAllocation(memory);
    let buffer = unsafe { GlobalLock(memory) }.cast::<u16>();
    if buffer.is_null() {
        return Err("未能准备剪贴板内容".into());
    }
    unsafe {
        std::ptr::copy_nonoverlapping(text.as_ptr(), buffer, text.len());
        GlobalUnlock(memory);
    }
    if unsafe { OpenClipboard(window) } == 0 {
        return Err("剪贴板暂不可用，请稍后重试".into());
    }
    let _clipboard = Clipboard;
    if unsafe { GetForegroundWindow() } != window {
        return Err("请回到女神日常主窗口再复制".into());
    }
    if unsafe { EmptyClipboard() } == 0
        || unsafe { SetClipboardData(u32::from(CF_UNICODETEXT), memory) }.is_null()
    {
        return Err("未能写入 Windows 剪贴板".into());
    }
    // Windows owns the handle after SetClipboardData succeeds.
    std::mem::forget(allocation);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_encodes_unicode_and_normalizes_line_breaks() {
        let mut expected = "\u{5973}\u{795e}\r\nfirst\r\nsecond\r\n\u{1f4cb}"
            .encode_utf16()
            .collect::<Vec<_>>();
        expected.push(0);
        assert_eq!(encode_text("\u{5973}\u{795e}\nfirst\rsecond\r\n\u{1f4cb}"), expected);
    }

    #[test]
    fn clipboard_rejects_missing_owner_before_writing() {
        assert!(write_text(std::ptr::null_mut(), "fixture").is_err());
    }
}
