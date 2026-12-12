use std::{
    io::{self, Error},
    ptr,
};
use windows_sys::Win32::{Foundation::ERROR_NOT_FOUND, Security::Credentials::*};
fn target(service: &str, account: &str) -> Vec<u16> {
    format!("{service}/{account}")
        .encode_utf16()
        .chain([0])
        .collect()
}
pub fn set_generic_password(service: &str, account: &str, data: &[u8]) -> io::Result<()> {
    if data.is_empty() || data.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
        return Err(Error::from(io::ErrorKind::InvalidInput));
    }
    let mut name = target(service, account);
    let mut user: Vec<_> = account.encode_utf16().chain([0]).collect();
    let cred = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: name.as_mut_ptr(),
        UserName: user.as_mut_ptr(),
        CredentialBlobSize: data.len() as u32,
        CredentialBlob: data.as_ptr().cast_mut(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    if unsafe { CredWriteW(&cred, 0) } == 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}
pub fn get_generic_password(service: &str, account: &str) -> io::Result<Vec<u8>> {
    let mut cred = ptr::null_mut();
    if unsafe {
        CredReadW(
            target(service, account).as_ptr(),
            CRED_TYPE_GENERIC,
            0,
            &mut cred,
        )
    } == 0
    {
        return Err(Error::last_os_error());
    }
    // The credential and its blob share a single Windows allocation.
    unsafe {
        let len = (*cred).CredentialBlobSize as usize;
        let data = if len == 0 {
            vec![]
        } else {
            std::slice::from_raw_parts((*cred).CredentialBlob, len).to_vec()
        };
        CredFree(cred.cast());
        Ok(data)
    }
}
pub fn delete_generic_password(service: &str, account: &str) -> io::Result<()> {
    if unsafe { CredDeleteW(target(service, account).as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
        let error = Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_NOT_FOUND as i32) {
            return Err(error);
        }
    }
    Ok(())
}
