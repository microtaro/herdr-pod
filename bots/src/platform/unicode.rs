//! Alternate names for existing memory directories. Never change the path
//! used to start the agent or create a directory under the alternate name.
#[cfg(windows)]
pub fn nfc(s: &str) -> Option<String> {
    #[link(name = "normaliz")]
    unsafe extern "system" {
        fn NormalizeString(form: i32, src: *const u16, len: i32, dst: *mut u16, cap: i32) -> i32;
    }
    const NORMALIZATION_C: i32 = 1;
    let src: Vec<_> = s.encode_utf16().collect();
    let len = i32::try_from(src.len()).ok()?;
    // Both lengths are in UTF-16 code units. A null destination queries the size.
    let normalize =
        |dst, cap| unsafe { NormalizeString(NORMALIZATION_C, src.as_ptr(), len, dst, cap) };
    let cap = normalize(std::ptr::null_mut(), 0);
    let mut dst = vec![0; usize::try_from(cap).ok()?];
    let n = usize::try_from(normalize(dst.as_mut_ptr(), cap)).ok()?;
    String::from_utf16(dst.get(..n)?).ok()
}

#[cfg(target_os = "linux")]
pub fn nfc(s: &str) -> Option<String> {
    use libc::{RTLD_LOCAL, RTLD_NOW, c_void, dlclose, dlopen, dlsym, free};
    // Use the distribution's libunistring if available. A minimal host can
    // still start the bot and find notes under the literal project name.
    type Normalize =
        unsafe extern "C" fn(*const c_void, *const u8, usize, *mut u8, *mut usize) -> *mut u8;
    for soname in [c"libunistring.so.5", c"libunistring.so.2"] {
        // uninorm_nfc is the form object itself. u8_normalize allocates its
        // result with malloc when no output buffer is supplied. Copy the
        // bytes before freeing the buffer and releasing the library.
        unsafe {
            let lib = dlopen(soname.as_ptr(), RTLD_NOW | RTLD_LOCAL);
            if lib.is_null() {
                continue;
            }
            let form = dlsym(lib, c"uninorm_nfc".as_ptr());
            let symbol = dlsym(lib, c"u8_normalize".as_ptr());
            let mut result = None;
            if !form.is_null() && !symbol.is_null() {
                let normalize = std::mem::transmute::<*mut c_void, Normalize>(symbol);
                let mut n = 0;
                let buf = normalize(form, s.as_ptr(), s.len(), std::ptr::null_mut(), &mut n);
                if !buf.is_null() {
                    result = std::str::from_utf8(std::slice::from_raw_parts(buf, n))
                        .ok()
                        .map(str::to_owned);
                    free(buf.cast());
                }
            }
            dlclose(lib);
            return result;
        }
    }
    None
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn nfc(_: &str) -> Option<String> {
    None
}
