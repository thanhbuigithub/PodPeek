use windows::core::{HSTRING, PCWSTR};
use windows::Win32::System::Registry::{RegGetValueW, HKEY, RRF_RT_REG_DWORD};

pub fn dword(root: HKEY, path: &str, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let data = Some((&raw mut value).cast());
    let path = HSTRING::from(path);
    unsafe { RegGetValueW(root, &path, name, RRF_RT_REG_DWORD, None, data, Some(&mut size)) }.ok().ok()?;
    Some(value)
}
