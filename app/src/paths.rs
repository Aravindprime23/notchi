//! Dónde guarda Notchi sus archivos.
//!
//! - Ajustes y datos: `%APPDATA%\Notchi\` (viaja con el perfil del usuario)
//! - Caché y log:     `%LOCALAPPDATA%\Notchi\`
//!
//! `STABAR_HOME` sustituye a ambos (para pruebas aisladas). Las variables de
//! prueba conservan el prefijo `STABAR_` de antes del cambio de nombre (D115).
//! Las carpetas de StaBar se mudan a las de Notchi al arrancar (`migrate_from_stabar`).

use std::path::PathBuf;

const APP_DIR: &str = "Notchi";

fn home_override() -> Option<PathBuf> {
    std::env::var_os("STABAR_HOME").map(PathBuf::from)
}

fn env_dir(var: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn data_dir() -> PathBuf {
    home_override().unwrap_or_else(|| env_dir("APPDATA").join(APP_DIR))
}

pub fn cache_dir() -> PathBuf {
    home_override()
        .map(|h| h.join("cache"))
        .unwrap_or_else(|| env_dir("LOCALAPPDATA").join(APP_DIR))
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

pub fn store_path() -> PathBuf {
    data_dir().join("data.json")
}

/// El historial del portapapeles, solo con "Guardar el historial" (D142).
pub fn clipboard_path() -> PathBuf {
    data_dir().join("clipboard.json")
}

/// Las cuentas de calendario, cifradas (`accounts.rs`).
pub fn accounts_path() -> PathBuf {
    data_dir().join("accounts.dat")
}

pub fn log_path() -> PathBuf {
    cache_dir().join("notchi.log")
}

#[allow(dead_code)] // usado por el plan de letras
pub fn lyrics_cache_dir() -> PathBuf {
    cache_dir().join("lyrics")
}

/// Mueve `old` a `new` si existe la vieja y no la nueva; dice si la movió.
fn migrate_dir(old: &std::path::Path, new: &std::path::Path) -> std::io::Result<bool> {
    if new.exists() || !old.is_dir() {
        return Ok(false);
    }
    std::fs::rename(old, new)?;
    Ok(true)
}

/// Al pasar de StaBar a Notchi (D115): las carpetas de ajustes y datos y de
/// caché y log de StaBar pasan a ser las de Notchi, una sola vez. Se llama
/// antes de abrir el log; devuelve qué se movió para anotarlo después.
pub fn migrate_from_stabar() -> Vec<String> {
    if home_override().is_some() {
        return Vec::new();
    }
    let mut moved = Vec::new();
    for var in ["APPDATA", "LOCALAPPDATA"] {
        let base = env_dir(var);
        match migrate_dir(&base.join("StaBar"), &base.join(APP_DIR)) {
            Ok(true) => moved.push(format!("%{var}%\\StaBar moved to Notchi")),
            Ok(false) => {}
            Err(e) => moved.push(format!("%{var}%\\StaBar could not move: {e}")),
        }
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_folder_moves_once() {
        let base = std::env::temp_dir().join(format!("notchi-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (old, new) = (base.join("StaBar"), base.join("Notchi"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("data.json"), "{}").unwrap();
        assert!(migrate_dir(&old, &new).unwrap(), "se mueve");
        assert!(new.join("data.json").is_file() && !old.exists());
        // Si ya existe la nueva, no se toca nada.
        std::fs::create_dir_all(&old).unwrap();
        assert!(!migrate_dir(&old, &new).unwrap());
        assert!(old.exists());
        // Sin la vieja, nada.
        assert!(!migrate_dir(&base.join("nada"), &base.join("otra")).unwrap());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn folders_carry_the_product_name() {
        assert_eq!(APP_DIR, "Notchi");
    }

    #[test]
    fn default_dirs_end_with_app_folder() {
        // Sin STABAR_HOME (los tests no la definen), las rutas cuelgan de la carpeta de la app.
        if std::env::var_os("STABAR_HOME").is_some() {
            return;
        }
        assert!(data_dir().ends_with(APP_DIR), "{:?}", data_dir());
        assert!(cache_dir().ends_with(APP_DIR), "{:?}", cache_dir());
        assert_eq!(settings_path().file_name().unwrap(), "settings.json");
        assert_eq!(store_path().file_name().unwrap(), "data.json");
        assert_eq!(log_path().file_name().unwrap(), "notchi.log");
        assert_eq!(lyrics_cache_dir().file_name().unwrap(), "lyrics");
    }
}
