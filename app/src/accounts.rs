//! Las cuentas de calendario en `accounts.dat`, cifradas con DPAPI: solo las
//! lee el mismo usuario de Windows en el mismo PC. Nunca van a
//! `settings.json` ni al log.

use notchi_core::external::Accounts;
use std::io;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};

/// Cifra (`protect`) o descifra `data`.
fn crypt(data: &[u8], protect: bool) -> windows::core::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` apunta a `data`, que vive toda la llamada y no se
    // modifica; `out` lo reserva Windows y se libera aquí tras copiarlo.
    unsafe {
        if protect {
            CryptProtectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)?;
        } else {
            CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)?;
        }
        if out.pbData.is_null() {
            return Ok(Vec::new());
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(HLOCAL(out.pbData as *mut core::ffi::c_void));
        Ok(bytes)
    }
}

/// Las cuentas guardadas; ninguna si no hay archivo o no se puede leer (por
/// ejemplo, copiado de otro PC).
pub fn load() -> Accounts {
    let bytes = match std::fs::read(crate::paths::accounts_path()) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Accounts::default(),
        Err(e) => {
            crate::pwarn!("accounts: not read ({e})");
            return Accounts::default();
        }
    };
    let plain = crypt(&bytes, false).map_err(|e| crate::pwarn!("accounts: not decrypted ({e})"));
    plain
        .ok()
        .and_then(|b| serde_json::from_slice(&b).map_err(|_| crate::pwarn!("accounts: unreadable")).ok())
        .unwrap_or_default()
}

/// Guarda las cuentas; sin ninguna, borra el archivo.
pub fn save(a: &Accounts) -> io::Result<()> {
    let path = crate::paths::accounts_path();
    if a.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let bytes = crypt(&serde_json::to_vec(a)?, true).map_err(io::Error::other)?;
    // Sin copia de respaldo: una cuenta desconectada no debe quedar en ella.
    notchi_core::store::write_bytes_atomic(&path, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_encrypted_and_come_back() {
        let plain = b"tp_un_token_secreto";
        let hidden = crypt(plain, true).unwrap();
        assert!(!hidden.windows(plain.len()).any(|w| w == plain));
        assert_eq!(crypt(&hidden, false).unwrap(), plain);
        assert!(crypt(b"no es de DPAPI", false).is_err());
    }
}
