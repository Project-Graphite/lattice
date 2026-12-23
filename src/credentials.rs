use std::io;
use std::ptr;
use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
use windows_sys::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn read(target: &str) -> io::Result<Option<(String, String)>> {
    let mut found = ptr::null_mut();
    unsafe {
        if CredReadW(wide(target).as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) == 0 {
            return match GetLastError() {
                ERROR_NOT_FOUND => Ok(None),
                code => Err(io::Error::from_raw_os_error(code as i32)),
            };
        }
        let secret = std::slice::from_raw_parts(
            (*found).CredentialBlob,
            (*found).CredentialBlobSize as usize,
        )
        .to_vec();
        let name = (*found).UserName;
        let user = if name.is_null() {
            String::new()
        } else {
            let length = (0..).take_while(|&at| *name.add(at) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(name, length))
        };
        CredFree(found.cast());
        String::from_utf8(secret)
            .map(|secret| Some((user, secret)))
            .map_err(io::Error::other)
    }
}

pub fn write(target: &str, user: &str, secret: &str) -> io::Result<()> {
    let mut name = wide(target);
    let mut user = wide(user);
    let mut blob = secret.as_bytes().to_vec();
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: name.as_mut_ptr(),
        UserName: user.as_mut_ptr(),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..unsafe { std::mem::zeroed() }
    };
    if unsafe { CredWriteW(&credential, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn delete(target: &str) -> io::Result<()> {
    if unsafe { CredDeleteW(wide(target).as_ptr(), CRED_TYPE_GENERIC, 0) } == 0
        && unsafe { GetLastError() } != ERROR_NOT_FOUND
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_kept_and_then_forgotten() {
        let target = format!("Lattice test {}", std::process::id());
        assert_eq!(read(&target).unwrap(), None);
        write(&target, "https://notes.example", "s3cret").unwrap();
        assert_eq!(
            read(&target).unwrap(),
            Some(("https://notes.example".to_owned(), "s3cret".to_owned()))
        );
        delete(&target).unwrap();
        assert_eq!(read(&target).unwrap(), None);
        delete(&target).unwrap();
    }
}
