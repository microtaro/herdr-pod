use super::*;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};

pub fn symlink(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> io::Result<()> {
    let (src, dst) = (src.as_ref(), dst.as_ref());
    match std::os::windows::fs::symlink_dir(src, dst) {
        // Unprivileged accounts with Developer Mode disabled.
        Err(e) if e.raw_os_error() == Some(1314) => junction(src, dst),
        result => result,
    }
}

fn junction(src: &Path, dst: &Path) -> io::Result<()> {
    use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt};
    let target = dst
        .parent()
        .ok_or(io::ErrorKind::InvalidInput)?
        .join(src)
        .resolved()?;
    let name: Vec<_> = target.as_os_str().encode_wide().collect();
    // NTFS junctions accept local drive paths. The 16 KiB REPARSE_DATA_BUFFER
    // has two UTF-16 names. Lengths and offsets are in bytes, excluding NULs.
    if name.get(1) != Some(&(b':' as u16)) || name.len() > 4089 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let len = (name.len() * 2) as u16;
    let mut buf = vec![3, 0xa000, 20 + 2 * len, 0, 0, len + 8, len + 10, len];
    buf.extend(r"\??\".encode_utf16());
    buf.extend(&name);
    buf.push(0);
    buf.extend(&name);
    buf.push(0);
    fs::create_dir(dst)?;
    let result = (|| -> io::Result<()> {
        let file = fs::OpenOptions::new()
            .write(true)
            .custom_flags(0x02000000 | 0x00200000) // BACKUP_SEMANTICS | OPEN_REPARSE_POINT
            .open(dst)?;
        let mut bytes = 0;
        if unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                0x000900a4, // FSCTL_SET_REPARSE_POINT
                buf.as_ptr(),
                (buf.len() * 2) as u32,
                std::ptr::null_mut(),
                0,
                &mut bytes,
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir(dst);
    }
    result
}

#[test]
fn junction_links_only_the_expected_folder() -> Result<()> {
    let base = env::temp_dir().join(format!("herdr-test-{}", uid()));
    let src = base.join("技能 %TEMP% & !");
    let dst = base.join(".agents/skills");
    fs::create_dir_all(&src)?;
    fs::create_dir_all(dst.parent().unwrap())?;
    fs::write(src.join("SKILL.md"), "保持")?;
    junction(Path::new("../技能 %TEMP% & !"), &dst)?;
    assert_eq!(link_target(&dst)?, src.resolved()?);
    assert_eq!(fs::read_to_string(dst.join("SKILL.md"))?, "保持");
    assert!(junction(&src, &dst).is_err());
    unlink_dir(&dst)?;
    assert_eq!(fs::read_to_string(src.join("SKILL.md"))?, "保持");
    fs::remove_dir_all(base)?;
    Ok(())
}

#[repr(C)]
#[derive(Default)]
struct FileInfo {
    attributes: u32,
    timestamps: [u32; 6],
    volume_serial: u32,
    size: [u32; 2],
    links: u32,
    index: [u32; 2],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn DeviceIoControl(
        file: RawHandle,
        code: u32,
        input: *const u16,
        input_len: u32,
        output: *mut u8,
        output_len: u32,
        bytes: *mut u32,
        overlapped: *mut (),
    ) -> i32;
    fn GetFileInformationByHandle(file: RawHandle, info: *mut FileInfo) -> i32;
    fn CreateJobObjectW(attrs: *const (), name: *const u16) -> RawHandle;
    fn AssignProcessToJobObject(job: RawHandle, process: RawHandle) -> i32;
    fn TerminateJobObject(job: RawHandle, status: u32) -> i32;
}

fn file_info(file: &fs::File) -> Result<FileInfo> {
    let mut info = FileInfo::default();
    // Query the actual open file, not a second lookup by name.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(info)
}

pub(super) fn file_identity(file: &fs::File) -> Result<(u64, u64)> {
    let info = file_info(file)?;
    Ok((info.volume_serial.into(), (u64::from(info.index[0]) << 32) | u64::from(info.index[1])))
}

pub(super) fn check_file(file: &fs::File, single_link: bool) -> Result<()> {
    let info = file_info(file)?;
    ensure!(
        info.attributes & 0x400 == 0 && (!single_link || info.links == 1),
        "リンクは使えません"
    );
    Ok(())
}

pub struct ProcessGroup(OwnedHandle);
impl ProcessGroup {
    pub fn spawn(cmd: &mut Command) -> io::Result<(Child, Self)> {
        // A private, unnamed job lets us stop descendants after the shell exits.
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let group = Self(unsafe { OwnedHandle::from_raw_handle(raw) });
        let mut child = cmd.spawn()?;
        if unsafe { AssignProcessToJobObject(group.0.as_raw_handle(), child.as_raw_handle()) } == 0
        {
            let error = io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok((child, group))
    }
    pub fn kill(&self) {
        unsafe {
            TerminateJobObject(self.0.as_raw_handle(), 1);
        }
    }
}
#[repr(C)]
struct Label {
    sid: *const u32,
    attributes: u32,
}
#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: RawHandle, access: u32, token: *mut RawHandle) -> i32;
    fn SetTokenInformation(token: RawHandle, class: u32, value: *const Label, len: u32) -> i32;
}
fn lower_integrity() -> io::Result<()> {
    let mut token = std::ptr::null_mut();
    let own = -1isize as RawHandle; // GetCurrentProcess pseudo-handle.
    if unsafe { OpenProcessToken(own, 0x0080 | 0x0008, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    // S-1-16-4096, mandatory low integrity.
    let sid = [0x00000101u32, 0x10000000, 0x1000];
    let label = Label {
        sid: sid.as_ptr(),
        attributes: 0x20,
    };
    if unsafe {
        SetTokenInformation(
            token.as_raw_handle(),
            25,
            &label,
            (size_of::<Label>() + size_of_val(&sid)) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

// Only this short-lived launcher lowers its own token. It inherits the three
// ACP pipes. No user ACL, application binary or other process is modified.
pub fn read_agent(args: &[String]) -> Result<V> {
    let name = args.first().context("Agent が指定されていません")?;
    provider::validate(name)?;
    let (program, _) = agents::launch(name);
    let mut command = platform::command(program);
    lower_integrity().context("読み取り専用に切り替えられません")?;
    let result = command.args(&args[1..]).status()?;
    ensure!(
        result.success(),
        "読み取り専用の Agent が終了しました {result}"
    );
    Ok(V::Null)
}
