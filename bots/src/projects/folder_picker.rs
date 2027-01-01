//! Windows SDK ShObjIdl_core.h: IFileOpenDialog, IShellItemArray and IShellItem.
//! Run in a dedicated local CLI process, outside the RPC server.
use anyhow::{Result, ensure};
use std::ffi::c_void;
use std::ptr::null_mut;

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);
const FILE_OPEN_DIALOG: Guid = Guid(
    0xdc1c5a9c,
    0xe88a,
    0x4dde,
    [0xa5, 0xa1, 0x60, 0xf8, 0x2a, 0x20, 0xae, 0xf7],
);
const OPEN_DIALOG_IID: Guid = Guid(
    0xd57c7288,
    0xd4ad,
    0x4768,
    [0xbe, 0x02, 0x9d, 0x96, 0x95, 0x32, 0xd9, 0x60],
);

type Ptr = *mut c_void;
#[cfg_attr(windows, link(name = "ole32"))]
unsafe extern "system" {
    fn CoInitializeEx(reserved: Ptr, flags: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        class: *const Guid,
        outer: Ptr,
        context: u32,
        iid: *const Guid,
        object: *mut Ptr,
    ) -> i32;
    fn CoTaskMemFree(mem: Ptr);
}

// Unused vtable slots contain one pointer each. All three interfaces inherit
// IUnknown; a successful COM out parameter hands exactly one reference to us.
#[repr(C)]
struct Unknown {
    _query_add: [usize; 2],
    release: unsafe extern "system" fn(Ptr) -> u32,
}
#[repr(C)]
struct Dialog {
    _unknown: Unknown,
    show: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    _file_types_advise: [usize; 5],
    set_options: unsafe extern "system" fn(Ptr, u32) -> i32,
    get_options: unsafe extern "system" fn(Ptr, *mut u32) -> i32,
    _folders_and_names: [usize; 6],
    set_title: unsafe extern "system" fn(Ptr, *const u16) -> i32,
    _remaining_file_dialog: [usize; 9],
    results: unsafe extern "system" fn(Ptr, *mut Ptr) -> i32,
}
#[repr(C)]
struct Items {
    _unknown: Unknown,
    _attributes: [usize; 4],
    count: unsafe extern "system" fn(Ptr, *mut u32) -> i32,
    item: unsafe extern "system" fn(Ptr, u32, *mut Ptr) -> i32,
}
#[repr(C)]
struct Item {
    _unknown: Unknown,
    _bind_parent: [usize; 2],
    display_name: unsafe extern "system" fn(Ptr, u32, *mut *mut u16) -> i32,
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
struct Object(Ptr);
impl Drop for Object {
    fn drop(&mut self) {
        unsafe {
            (self.table::<Unknown>().release)(self.0);
        }
    }
}
impl Object {
    unsafe fn table<T>(&self) -> &T {
        unsafe { &**self.0.cast::<*const T>() }
    }
    fn read(f: impl FnOnce(*mut Ptr) -> i32) -> Result<Self> {
        let mut ptr = null_mut();
        check(f(&mut ptr))?;
        ensure!(!ptr.is_null(), "フォルダーの選択結果を読み取れません。");
        Ok(Self(ptr))
    }
}
fn check(hr: i32) -> Result<()> {
    ensure!(hr >= 0, "フォルダーの選択に失敗しました（{hr:08x}）。");
    Ok(())
}

pub fn pick() -> Result<Vec<String>> {
    const CANCELLED: i32 = 0x800704c7u32 as i32;
    const FOS_PICKFOLDERS: u32 = 0x20;
    const FOS_FORCEFILESYSTEM: u32 = 0x40;
    const FOS_ALLOWMULTISELECT: u32 = 0x200;
    const FOS_PATHMUSTEXIST: u32 = 0x800;
    const SIGDN_FILESYSPATH: u32 = 0x80058000;
    // SAFETY: the CLI is a fresh STA. Each interface below is the type
    // requested by CoCreateInstance or returned by GetResults/GetItemAt.
    unsafe {
        check(CoInitializeEx(null_mut(), 2))?;
        let _apartment = Apartment;
        let dialog = Object::read(|out| {
            CoCreateInstance(&FILE_OPEN_DIALOG, null_mut(), 1, &OPEN_DIALOG_IID, out)
        })?;
        let api = dialog.table::<Dialog>();
        let mut options = 0;
        check((api.get_options)(dialog.0, &mut options))?;
        check((api.set_options)(
            dialog.0,
            options
                | FOS_PICKFOLDERS
                | FOS_FORCEFILESYSTEM
                | FOS_ALLOWMULTISELECT
                | FOS_PATHMUSTEXIST,
        ))?;
        let title: Vec<_> = "プロジェクトを追加\0".encode_utf16().collect();
        check((api.set_title)(dialog.0, title.as_ptr()))?;
        let hr = (api.show)(dialog.0, null_mut());
        if hr == CANCELLED {
            return Ok(vec![]);
        }
        check(hr)?;
        let selection = Object::read(|out| (api.results)(dialog.0, out))?;
        let items = selection.table::<Items>();
        let mut count = 0;
        check((items.count)(selection.0, &mut count))?;
        let mut folders = Vec::new();
        for i in 0..count {
            let item = Object::read(|out| (items.item)(selection.0, i, out))?;
            let mut path = null_mut();
            check((item.table::<Item>().display_name)(
                item.0,
                SIGDN_FILESYSPATH,
                &mut path,
            ))?;
            ensure!(!path.is_null(), "選択したフォルダーを読み取れません。");
            // IShellItem::GetDisplayName returns a NUL-terminated task allocation.
            let mut len = 0;
            while *path.add(len) != 0 {
                len += 1;
            }
            let name = String::from_utf16(std::slice::from_raw_parts(path, len));
            CoTaskMemFree(path.cast());
            folders.push(name?);
        }
        Ok(folders)
    }
}

#[test]
fn dialog_slots() {
    use std::mem::{offset_of, size_of};
    let slot = size_of::<usize>();
    assert_eq!(size_of::<Guid>(), 16);
    assert_eq!(offset_of!(Unknown, release), slot * 2);
    assert_eq!(offset_of!(Dialog, show), slot * 3);
    assert_eq!(offset_of!(Dialog, set_options), slot * 9);
    assert_eq!(offset_of!(Dialog, get_options), slot * 10);
    assert_eq!(offset_of!(Dialog, set_title), slot * 17);
    assert_eq!(offset_of!(Dialog, results), slot * 27);
    assert_eq!(offset_of!(Items, count), slot * 7);
    assert_eq!(offset_of!(Items, item), slot * 8);
    assert_eq!(offset_of!(Item, display_name), slot * 5);
}
