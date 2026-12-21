//! Las apps de la carpeta "Aplicaciones" de Windows (las de la Tienda
//! también, D131): no tienen ruta de archivo, se abren con
//! `shell:AppsFolder\<id>`. El Shelf las guarda así cuando se arrastran desde
//! el menú Inicio.

/// Lo que va delante del id de una app de la carpeta "Aplicaciones".
pub const APPS_FOLDER: &str = "shell:AppsFolder\\";

/// Si `path` es una app de la carpeta "Aplicaciones" (`shell:AppsFolder\id`).
pub fn is_shell_app(path: &str) -> bool {
    path.len() > APPS_FOLDER.len() && path.get(..APPS_FOLDER.len()).is_some_and(|p| p.eq_ignore_ascii_case(APPS_FOLDER))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_shell_apps_folder_path_with_an_id_is_a_shell_app() {
        assert!(is_shell_app(r"shell:AppsFolder\5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App"));
        assert!(is_shell_app(r"SHELL:appsfolder\x"));
        assert!(!is_shell_app(r"shell:AppsFolder\"));
        assert!(!is_shell_app(r"C:\x.exe"));
    }
}
