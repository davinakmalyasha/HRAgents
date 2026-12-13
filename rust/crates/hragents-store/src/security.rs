//! Local filesystem protection.
//!
//! On Windows the data directory and key files inherit the parent ACL by
//! default, which can include other local users. This module writes an explicit
//! protected DACL: the current user and SYSTEM, no inheritance. Unix uses the
//! existing 0600/0700 mode.

use std::io::Write;
use std::path::Path;

/// Apply the platform's strongest practical local-only protection.
pub fn protect_path(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows_dacl::protect(path)
    }
    #[cfg(not(windows))]
    {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if path.is_dir() { 0o700 } else { 0o600 };
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
                .map_err(|error| format!("chmod {}: {error}", path.display()))?;
        }
        Ok(())
    }
}

/// Sync a directory so a rename/create inside it survives power loss.
/// Where the platform cannot open directories as files (Windows), this
/// is a no-op: NTFS metadata journaling covers the rename itself there.
pub fn sync_dir(dir: &Path) -> Result<(), String> {
    match std::fs::File::open(dir) {
        Ok(handle) => handle
            .sync_all()
            .map_err(|error| format!("sync dir {}: {error}", dir.display())),
        Err(_) => Ok(()),
    }
}

/// Write `bytes` to `path` durably: staging file in the same directory,
/// fsync, atomic rename over the destination, then sync the directory.
/// On any failure the staging file is removed and a pre-existing
/// destination is left untouched — the rename is the single commit
/// point, so a crash can never leave a torn blob at `path`.
pub fn write_blob_durably(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path
        .parent()
        .ok_or_else(|| format!("no parent directory for {}", path.display()))?;
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "blob".to_owned());
    let staging = dir.join(format!("{file_name}.uploading-{}", uuid::Uuid::new_v4()));
    let attempt = (|| {
        {
            let mut file = std::fs::File::create(&staging)
                .map_err(|error| format!("create {}: {error}", staging.display()))?;
            file.write_all(bytes)
                .map_err(|error| format!("write {}: {error}", staging.display()))?;
            file.sync_all()
                .map_err(|error| format!("sync {}: {error}", staging.display()))?;
        }
        std::fs::rename(&staging, path).map_err(|error| {
            format!(
                "replace {} with {}: {error}",
                path.display(),
                staging.display()
            )
        })?;
        sync_dir(dir)
    })();
    if attempt.is_err() {
        let _ = std::fs::remove_file(&staging);
    }
    attempt
}

/// Create a directory if needed and protect it.
pub fn protect_dir(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|error| format!("create {}: {error}", path.display()))?;
    protect_path(path)
}

#[cfg(windows)]
pub fn dacl_is_protected(path: &Path) -> Result<bool, String> {
    windows_dacl::is_protected(path)
}

#[cfg(windows)]
mod windows_dacl {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_SUCCESS, GENERIC_ALL, HANDLE, LocalFree,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSidToSidW, EXPLICIT_ACCESS_W, GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE,
        SE_FILE_OBJECT, SET_ACCESS, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID,
        TRUSTEE_IS_USER, TRUSTEE_IS_WELL_KNOWN_GROUP, TRUSTEE_W,
    };
    use windows_sys::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorControl, GetTokenInformation,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED,
        SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn current_user_sid_owned(token: HANDLE) -> Result<(Vec<u64>, PSID), String> {
        let mut needed = 0_u32;
        unsafe {
            GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        }
        if needed == 0 {
            return Err("GetTokenInformation returned no size".into());
        }
        // u64 backing guarantees pointer alignment for TOKEN_USER.
        let words = (needed as usize).div_ceil(8);
        let mut buffer = vec![0_u64; words];
        let ok = unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                buffer.as_mut_ptr().cast(),
                needed,
                &mut needed,
            )
        };
        if ok == 0 {
            return Err("GetTokenInformation(TokenUser) failed".into());
        }
        let sid = unsafe { (*(buffer.as_ptr().cast::<TOKEN_USER>())).User.Sid };
        Ok((buffer, sid))
    }

    fn well_known_sid(name: &str) -> Result<PSID, String> {
        let name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let mut sid: PSID = std::ptr::null_mut();
        let ok = unsafe { ConvertStringSidToSidW(name.as_ptr(), &mut sid) };
        if ok == 0 {
            return Err(format!("ConvertStringSidToSidW({name:?}) failed"));
        }
        Ok(sid)
    }

    pub(super) fn protect(path: &Path) -> Result<(), String> {
        let mut token: HANDLE = std::ptr::null_mut();
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err("OpenProcessToken failed".into());
        }
        let result = (|| {
            // Keep the token buffer alive while the SID is used below.
            let (_token_buf, user_sid) = current_user_sid_owned(token)?;
            let system_sid = well_known_sid("S-1-5-18")?;
            let mut entries = [
                EXPLICIT_ACCESS_W {
                    grfAccessPermissions: GENERIC_ALL,
                    grfAccessMode: SET_ACCESS,
                    grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
                    Trustee: TRUSTEE_W {
                        pMultipleTrustee: std::ptr::null_mut(),
                        MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                        TrusteeForm: TRUSTEE_IS_SID,
                        TrusteeType: TRUSTEE_IS_USER,
                        ptstrName: user_sid.cast::<u16>(),
                    },
                },
                EXPLICIT_ACCESS_W {
                    grfAccessPermissions: GENERIC_ALL,
                    grfAccessMode: SET_ACCESS,
                    grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
                    Trustee: TRUSTEE_W {
                        pMultipleTrustee: std::ptr::null_mut(),
                        MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                        TrusteeForm: TRUSTEE_IS_SID,
                        TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP,
                        ptstrName: system_sid.cast::<u16>(),
                    },
                },
            ];
            let mut acl: *mut ACL = std::ptr::null_mut();
            let code = unsafe {
                SetEntriesInAclW(
                    entries.len() as u32,
                    entries.as_mut_ptr(),
                    std::ptr::null(),
                    &mut acl,
                )
            };
            if code != ERROR_SUCCESS {
                unsafe {
                    LocalFree(system_sid.cast());
                }
                return Err(format!("SetEntriesInAclW failed with {code}"));
            }
            let path_wide = wide(path);
            let code = unsafe {
                SetNamedSecurityInfoW(
                    path_wide.as_ptr(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    acl,
                    std::ptr::null(),
                )
            };
            unsafe {
                LocalFree(acl.cast());
                LocalFree(system_sid.cast());
            }
            if code != ERROR_SUCCESS {
                return Err(format!(
                    "SetNamedSecurityInfoW({}) failed with {code}",
                    path.display()
                ));
            }
            Ok(())
        })();
        unsafe {
            CloseHandle(token);
        }
        result
    }

    pub(super) fn is_protected(path: &Path) -> Result<bool, String> {
        let path_wide = wide(path);
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let code = unsafe {
            GetNamedSecurityInfoW(
                path_wide.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut descriptor,
            )
        };
        if code != ERROR_SUCCESS {
            return Err(format!(
                "GetNamedSecurityInfoW({}) failed with {code}",
                path.display()
            ));
        }
        let mut control = 0_u16;
        let mut revision = 0_u32;
        let ok = unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) };
        unsafe {
            LocalFree(descriptor.cast());
        }
        if ok == 0 {
            return Err("GetSecurityDescriptorControl failed".into());
        }
        Ok(control & SE_DACL_PROTECTED != 0)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn protect_path_sets_a_protected_dacl() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.json");
        std::fs::write(&path, b"secret").unwrap();
        protect_path(&path).unwrap();
        assert!(dacl_is_protected(&path).unwrap());
        // Idempotent: a second application must not fail.
        protect_path(&path).unwrap();
    }

    #[test]
    fn write_blob_durably_lands_bytes_and_replaces_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blob.bin");
        write_blob_durably(&path, b"first").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
        write_blob_durably(&path, b"second-longer").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second-longer");
        // No staging leftovers after success.
        let leftovers: usize = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().contains(".uploading-"))
            .count();
        assert_eq!(leftovers, 0);
    }

    #[test]
    fn protect_dir_creates_and_protects() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("documents");
        protect_dir(&nested).unwrap();
        assert!(nested.is_dir());
        assert!(dacl_is_protected(&nested).unwrap());
    }
}
