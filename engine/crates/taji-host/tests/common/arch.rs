//! The `PROCESSOR_ARCHITECTURE` Windows on Arm sets in every process from
//! its image's machine, whatever environment its parent passes, for the test
//! binaries that read a child's environment; each declares it with `#[path]`.

/// The value a child of this build sees: `None` off Windows on Arm.
pub fn here() -> Option<&'static str> {
    windows_on_arm_processor_architecture(windows_on_arm_host(), std::env::consts::ARCH)
}

#[cfg(windows)]
fn windows_on_arm_host() -> bool {
    use windows_sys::Win32::System::SystemInformation::{
        IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_ARM64,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};

    let mut process: IMAGE_FILE_MACHINE = 0;
    let mut native: IMAGE_FILE_MACHINE = 0;
    // SAFETY: GetCurrentProcess returns a valid pseudo-handle; both out-pointers are valid locals.
    let ok = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, &mut native) };
    assert_ne!(
        ok,
        0,
        "IsWow64Process2 failed: {}",
        std::io::Error::last_os_error()
    );
    native == IMAGE_FILE_MACHINE_ARM64
}

#[cfg(not(windows))]
fn windows_on_arm_host() -> bool {
    false
}

pub fn windows_on_arm_processor_architecture(
    host_is_arm64: bool,
    target_arch: &str,
) -> Option<&'static str> {
    if !host_is_arm64 {
        return None;
    }
    match target_arch {
        "aarch64" => Some("ARM64"),
        "x86_64" => Some("AMD64"),
        other => panic!("unexpected Windows on Arm target arch: {other}"),
    }
}
