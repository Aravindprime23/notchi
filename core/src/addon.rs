//! Notchi como complemento de Rusty Files (spec
//! `superpowers/specs/2026-12-21-rustyfiles-portapapeles-design.md`, D141).
//!
//! Rusty Files instala cada versión de un complemento en
//! `<raíz>\<versión>\<id>.exe` y anota la que vale en `<raíz>\installed.json`.
//! Aquí se decide, sin tocar el disco, cómo está colocado este exe, adónde
//! apunta el arranque con Windows y qué hace una segunda instancia.

use std::path::{Path, PathBuf};

/// El `id` de Notchi en `addons.json`.
pub const ADDON_ID: &str = "notchi";
/// El exe que Rusty Files busca en el zip: `<id>.exe`.
pub const EXE_NAME: &str = "notchi.exe";
/// El lanzador estable al que apunta la clave Run en modo complemento.
pub const LAUNCHER_NAME: &str = "notchi-start.exe";
/// El archivo de Rusty Files que nombra la versión instalada.
pub const INSTALLED_FILE: &str = "installed.json";

/// Lo que dice `installed.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub version: String,
    pub exe: String,
}

/// Lee `installed.json` con las mismas comprobaciones que Rusty Files: una
/// versión de letras, números, `.`, `-` o `_`, y un exe sin carpetas.
pub fn parse_installed(text: &str) -> Option<Installed> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let version = v.get("version")?.as_str()?.to_string();
    let exe = v.get("exe")?.as_str()?.to_string();
    (valid_version(&version) && !exe.is_empty() && !exe.contains(['/', '\\', ':'])).then_some(Installed { version, exe })
}

/// La misma comprobación que `valid_version` de Rusty Files.
fn valid_version(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 64
        && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        && v.split('.').all(|part| !part.is_empty())
}

/// Si el nombre de archivo de `p` es `name`, sin distinguir mayúsculas.
fn named(p: &Path, name: &str) -> bool {
    p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name))
}

/// Dónde está este exe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Un Notchi suelto (instalador, compilación de desarrollo).
    Standalone,
    /// La versión `version` instalada por Rusty Files en `root`.
    Addon { root: PathBuf, version: String },
    /// El lanzador de `root`; `target` es el exe de la versión instalada, si
    /// `installed.json` nombra una.
    Launcher { root: PathBuf, target: Option<PathBuf> },
}

impl Layout {
    /// Decide la colocación de `exe`. `read` da el texto de un archivo (el
    /// `installed.json` que toque), o `None` si no se puede leer.
    pub fn detect(exe: &Path, read: impl Fn(&Path) -> Option<String>) -> Layout {
        let Some(dir) = exe.parent() else { return Layout::Standalone };
        if named(exe, LAUNCHER_NAME) {
            let target = read(&dir.join(INSTALLED_FILE))
                .and_then(|t| parse_installed(&t))
                .map(|i| dir.join(&i.version).join(&i.exe));
            return Layout::Launcher {
                root: dir.to_path_buf(),
                target,
            };
        }
        if !named(exe, EXE_NAME) {
            return Layout::Standalone;
        }
        let (Some(root), Some(version)) = (dir.parent(), dir.file_name().map(|n| n.to_string_lossy().into_owned())) else {
            return Layout::Standalone;
        };
        match read(&root.join(INSTALLED_FILE)).and_then(|t| parse_installed(&t)) {
            Some(_) if valid_version(&version) => Layout::Addon {
                root: root.to_path_buf(),
                version,
            },
            _ => Layout::Standalone,
        }
    }

    /// Si Notchi corre como complemento (o su lanzador).
    pub fn is_addon(&self) -> bool {
        !matches!(self, Layout::Standalone)
    }

    /// Adónde debe apuntar la clave Run: al lanzador en modo complemento, al
    /// propio exe si no.
    pub fn run_target(&self, exe: &Path) -> PathBuf {
        match self {
            Layout::Standalone => exe.to_path_buf(),
            Layout::Addon { root, .. } | Layout::Launcher { root, .. } => root.join(LAUNCHER_NAME),
        }
    }
}

/// El valor de la clave Run para un exe: la ruta entre comillas.
pub fn run_value(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// La ruta de un valor de la clave Run (con o sin comillas, sin argumentos).
pub fn run_value_path(value: &str) -> Option<PathBuf> {
    let v = value.trim();
    let path = match v.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => v.split(' ').next()?,
    };
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// Si hay que reescribir el valor Run, que está encendido con `current`.
/// En modo complemento, siempre que no apunte a `wanted`; si no, solo si
/// apunta a un exe que ya no existe (una compilación de desarrollo no se
/// apropia del arranque del Notchi instalado).
pub fn should_rewrite_run(current: &str, wanted: &Path, addon: bool, exists: impl Fn(&Path) -> bool) -> bool {
    let Some(path) = run_value_path(current) else { return true };
    if addon {
        !path.to_string_lossy().eq_ignore_ascii_case(&wanted.to_string_lossy())
    } else {
        !exists(&path)
    }
}

/// Una versión `X.Y.Z[-algo]` en un número comparable: las tres primeras
/// partes numéricas (como `newer` de Rusty Files), 10 bits cada una.
pub fn pack_version(v: &str) -> u32 {
    let mut parts = v
        .trim()
        .trim_start_matches('v')
        .split(['.', '-'])
        .take(3)
        .map(|p| p.parse::<u32>().unwrap_or(0).min(1023));
    let mut next = || parts.next().unwrap_or(0);
    let (a, b, c) = (next(), next(), next());
    (a << 20) | (b << 10) | c
}

/// Lo que pide una segunda instancia a la que está en marcha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remote {
    /// Sin argumentos (el botón Abrir de Rusty Files).
    Open = 1,
    /// `--settings`.
    Settings = 2,
    /// `--quit`.
    Quit = 3,
    /// `--uninstall`: antes de que se borre su carpeta, deshace lo que dejó
    /// fuera de ella (el valor de la clave Run) y cierra la que corre (D151).
    Uninstall = 4,
}

impl Remote {
    /// La orden que piden los argumentos.
    /// Mira todos los argumentos: Rusty Files pone delante `--theme` y
    /// `--lang` (D149).
    pub fn from_args(args: &[String]) -> Remote {
        if args.iter().any(|a| a == "--uninstall") {
            Remote::Uninstall
        } else if args.iter().any(|a| a == "--quit") {
            Remote::Quit
        } else if args.iter().any(|a| a == "--settings" || a.starts_with("--settings=")) {
            Remote::Settings
        } else {
            Remote::Open
        }
    }

    pub fn from_code(code: usize) -> Option<Remote> {
        [Remote::Open, Remote::Settings, Remote::Quit, Remote::Uninstall]
            .into_iter()
            .find(|r| *r as usize == code)
    }
}

/// Lo que hace la instancia en marcha con una orden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Abrir Ajustes (o traerla al frente).
    OpenSettings,
    /// Guardar y salir.
    Quit,
}

/// Qué hacer con `remote` llegada de una instancia de versión `sender` (en
/// `pack_version`) cuando esta es `mine`. Abrir con una versión más nueva es
/// un relevo: la vieja sale para que arranque la nueva.
pub fn reply(remote: Remote, sender: u32, mine: u32) -> Reply {
    match remote {
        Remote::Open if sender > mine => Reply::Quit,
        Remote::Open | Remote::Settings => Reply::OpenSettings,
        Remote::Quit | Remote::Uninstall => Reply::Quit,
    }
}

/// Si el valor de la clave Run apunta dentro de `root`, la carpeta del
/// complemento que se va a borrar (D151): solo ese se quita al desinstalar,
/// nunca el de un Notchi instalado aparte.
pub fn run_value_inside(value: &str, root: &Path) -> bool {
    let Some(path) = run_value_path(value) else { return false };
    let p = path.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
    let mut r = root.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
    if !r.ends_with('\\') {
        r.push('\\');
    }
    p.starts_with(&r)
}

/// El valor de `key` en el `settings.toml` de Rusty Files, sin comillas: solo
/// el principio del archivo, antes de la primera tabla, donde guarda
/// `language` y `theme` (D147, D149).
pub fn rusty_files_value<'a>(toml: &'a str, key: &str) -> Option<&'a str> {
    for line in toml.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            return None;
        }
        let Some(rest) = line.strip_prefix(key) else {
            continue;
        };
        let Some(value) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        return Some(value.trim().trim_matches('"').trim());
    }
    None
}

/// El valor de `--name x` (o `--name=x`) en los argumentos con que Rusty
/// Files abre un complemento: `--theme system|light|dark|black` y
/// `--lang system|en|tr|es-ES|…` (D149).
pub fn launch_value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == name {
            return it.next().map(String::as_str).filter(|v| !v.starts_with("--"));
        }
        if let Some(v) = a.strip_prefix(name).and_then(|r| r.strip_prefix('=')) {
            return Some(v);
        }
    }
    None
}

/// Lo que fija Rusty Files en un ajuste: `None` si sigue al sistema.
pub fn fixed(value: Option<&str>) -> Option<&str> {
    value.filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("system"))
}

/// Si un tema de Rusty Files es oscuro: `dark` y `black` sí, `light` no;
/// otro (o `system`), lo que diga Windows (D149).
pub fn theme_is_dark(theme: &str) -> Option<bool> {
    match theme.to_ascii_lowercase().as_str() {
        "dark" | "black" => Some(true),
        "light" => Some(false),
        _ => None,
    }
}

/// Qué escribir en la clave Run al arrancar (D148). Suelto, el primer
/// arranque pone lo de los ajustes (encendido de serie, D40). Como complemento
/// de Rusty Files nunca: su autor no admite complementos que se pongan a
/// arrancar con Windows sin preguntar; se pregunta en el notch.
pub fn autostart_at_start(first_run: bool, addon: bool, wanted: bool) -> Option<bool> {
    (!addon && first_run).then_some(wanted)
}

/// Si hay que preguntar "¿Iniciar Notchi con Windows?" (D148): como
/// complemento, si el usuario aún no contestó y no arranca ya con Windows.
pub fn should_ask_autostart(addon: bool, asked: bool, enabled: bool) -> bool {
    addon && !asked && !enabled
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reader(files: &'static [(&'static str, &'static str)]) -> impl Fn(&Path) -> Option<String> {
        move |p: &Path| files.iter().find(|(n, _)| Path::new(n) == p).map(|(_, t)| t.to_string())
    }

    const ROOT: &str = r"C:\u\AppData\Local\rustyfiles-addons\notchi";

    #[test]
    fn rustyfiles_hands_its_look_and_language() {
        let toml = "theme = \"black\"\nlanguage = \"es-ES\"\n[columns]\ntheme = \"light\"\n";
        assert_eq!(rusty_files_value(toml, "theme"), Some("black"));
        assert_eq!(rusty_files_value(toml, "language"), Some("es-ES"));
        assert_eq!(rusty_files_value("[a]\ntheme = \"dark\"", "theme"), None, "dentro de una tabla no");
        assert_eq!(rusty_files_value("theme_folder = \"x\"\n", "theme"), None);
        let args: Vec<String> = ["--theme", "dark", "--lang", "es-ES"].iter().map(|s| s.to_string()).collect();
        assert_eq!(launch_value(&args, "--theme"), Some("dark"));
        assert_eq!(launch_value(&args, "--lang"), Some("es-ES"));
        assert_eq!(launch_value(&["--lang=en".to_string()], "--lang"), Some("en"));
        assert_eq!(launch_value(&["--lang".to_string(), "--settings".to_string()], "--lang"), None);
        assert_eq!(fixed(Some("system")), None);
        assert_eq!(fixed(Some("")), None);
        assert_eq!(fixed(Some("tr")), Some("tr"));
        assert_eq!(theme_is_dark("black"), Some(true));
        assert_eq!(theme_is_dark("Light"), Some(false));
        assert_eq!(theme_is_dark("system"), None);
    }

    #[test]
    fn the_portable_and_test_copies_of_rustyfiles_count_too() {
        // Con `RUSTYFILES_CONFIG_DIR` o la copia portátil, Rusty Files instala
        // en `<datos>\addons\notchi` (comprobado con su instalador, D151).
        let root = r"C:\p\cfg\addons\notchi";
        let files: &'static [(&'static str, &'static str)] = &[(
            r"C:\p\cfg\addons\notchi\installed.json",
            r#"{"version":"0.2.0","exe":"notchi.exe"}"#,
        )];
        let got = Layout::detect(&Path::new(root).join(r"0.2.0\notchi.exe"), reader(files));
        assert_eq!(
            got,
            Layout::Addon {
                root: PathBuf::from(root),
                version: "0.2.0".into()
            }
        );
    }

    #[test]
    fn uninstall_removes_only_a_run_value_inside_the_add_on() {
        let root = Path::new(ROOT);
        assert!(run_value_inside(&format!("\"{ROOT}\\notchi-start.exe\""), root));
        assert!(run_value_inside(&format!("\"{}\\0.2.0\\notchi.exe\"", ROOT.to_uppercase()), root));
        assert!(
            !run_value_inside(r#""C:\u\AppData\Local\Programs\Notchi\notchi.exe""#, root),
            "otro Notchi"
        );
        assert!(
            !run_value_inside(&format!("\"{ROOT}-otro\\notchi.exe\""), root),
            "carpeta de nombre más largo"
        );
        assert!(!run_value_inside("", root));
        assert_eq!(Remote::from_args(&["--uninstall".to_string()]), Remote::Uninstall);
        assert_eq!(reply(Remote::Uninstall, 0, 0), Reply::Quit);
        assert_eq!(Remote::from_code(4), Some(Remote::Uninstall));
    }

    #[test]
    fn the_order_is_found_after_rustyfiles_arguments() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(Remote::from_args(&a(&["--theme", "dark", "--lang", "en"])), Remote::Open);
        assert_eq!(
            Remote::from_args(&a(&["--theme", "dark", "--lang", "en", "--settings"])),
            Remote::Settings
        );
        assert_eq!(Remote::from_args(&a(&["--quit"])), Remote::Quit);
        assert_eq!(Remote::from_args(&a(&[])), Remote::Open);
    }

    #[test]
    fn as_an_add_on_it_never_starts_with_windows_unasked() {
        assert_eq!(
            autostart_at_start(true, false, true),
            Some(true),
            "suelto, el primer arranque lo pone"
        );
        assert_eq!(autostart_at_start(false, false, true), None, "después solo se lee");
        assert_eq!(autostart_at_start(true, true, true), None, "complemento: no se toca");
        assert!(should_ask_autostart(true, false, false));
        assert!(!should_ask_autostart(true, true, false), "ya contestó");
        assert!(!should_ask_autostart(true, false, true), "ya arranca con Windows");
        assert!(!should_ask_autostart(false, false, false), "suelto no se pregunta");
    }

    #[test]
    fn installed_json_is_read_like_rustyfiles() {
        let i = parse_installed(r#"{"version":"0.2.0","exe":"notchi.exe"}"#).unwrap();
        assert_eq!(
            i,
            Installed {
                version: "0.2.0".into(),
                exe: "notchi.exe".into()
            }
        );
        assert!(
            parse_installed(r#"{"version":"0.2.0","exe":"..\\evil.exe"}"#).is_none(),
            "sin carpetas"
        );
        assert!(parse_installed(r#"{"version":"0..2","exe":"notchi.exe"}"#).is_none(), "parte vacía");
        assert!(parse_installed(r#"{"version":"0.2 0","exe":"notchi.exe"}"#).is_none());
        assert!(parse_installed(r#"{"version":"","exe":"notchi.exe"}"#).is_none());
        assert!(parse_installed("basura").is_none());
    }

    #[test]
    fn a_versioned_exe_with_installed_json_is_the_addon() {
        let exe = PathBuf::from(ROOT).join("0.2.0").join("notchi.exe");
        let read = reader(&[(
            r"C:\u\AppData\Local\rustyfiles-addons\notchi\installed.json",
            r#"{"version":"0.2.0","exe":"notchi.exe"}"#,
        )]);
        assert_eq!(
            Layout::detect(&exe, read),
            Layout::Addon {
                root: PathBuf::from(ROOT),
                version: "0.2.0".into()
            }
        );
    }

    #[test]
    fn an_older_version_still_running_is_the_addon_too() {
        // Rusty Files actualizó con Notchi en marcha: installed.json ya
        // nombra la nueva, pero esta sigue siendo un complemento.
        let exe = PathBuf::from(ROOT).join("0.2.0").join("notchi.exe");
        let read = reader(&[(
            r"C:\u\AppData\Local\rustyfiles-addons\notchi\installed.json",
            r#"{"version":"0.3.0","exe":"notchi.exe"}"#,
        )]);
        assert_eq!(
            Layout::detect(&exe, read),
            Layout::Addon {
                root: PathBuf::from(ROOT),
                version: "0.2.0".into()
            }
        );
    }

    #[test]
    fn without_installed_json_it_is_standalone() {
        let exe = PathBuf::from(r"C:\Program Files\Notchi\notchi.exe");
        assert_eq!(Layout::detect(&exe, |_| None), Layout::Standalone);
        let exe = PathBuf::from(ROOT).join("0.2.0").join("notchi.exe");
        assert_eq!(Layout::detect(&exe, |_| None), Layout::Standalone);
        let dev = PathBuf::from(r"D:\dev\notchi\target\release\notchi.exe");
        assert_eq!(
            Layout::detect(&dev, |_| Some("{}".into())),
            Layout::Standalone,
            "un installed.json que no se lee"
        );
    }

    #[test]
    fn the_launcher_points_at_the_installed_version() {
        let exe = PathBuf::from(ROOT).join("notchi-start.exe");
        let read = reader(&[(
            r"C:\u\AppData\Local\rustyfiles-addons\notchi\installed.json",
            r#"{"version":"0.3.0","exe":"notchi.exe"}"#,
        )]);
        assert_eq!(
            Layout::detect(&exe, read),
            Layout::Launcher {
                root: PathBuf::from(ROOT),
                target: Some(PathBuf::from(ROOT).join("0.3.0").join("notchi.exe")),
            }
        );
        assert_eq!(
            Layout::detect(&exe, |_| None),
            Layout::Launcher {
                root: PathBuf::from(ROOT),
                target: None
            },
            "sin versión instalada no hay a quién lanzar"
        );
    }

    #[test]
    fn names_are_matched_without_case() {
        let exe = PathBuf::from(ROOT).join("0.2.0").join("Notchi.EXE");
        let read = reader(&[(
            r"C:\u\AppData\Local\rustyfiles-addons\notchi\installed.json",
            r#"{"version":"0.2.0","exe":"notchi.exe"}"#,
        )]);
        assert!(Layout::detect(&exe, read).is_addon());
    }

    #[test]
    fn run_points_at_the_launcher_only_as_an_addon() {
        let exe = PathBuf::from(ROOT).join("0.2.0").join("notchi.exe");
        let addon = Layout::Addon {
            root: PathBuf::from(ROOT),
            version: "0.2.0".into(),
        };
        assert_eq!(addon.run_target(&exe), PathBuf::from(ROOT).join("notchi-start.exe"));
        let launcher = Layout::Launcher {
            root: PathBuf::from(ROOT),
            target: None,
        };
        assert_eq!(launcher.run_target(&exe), PathBuf::from(ROOT).join("notchi-start.exe"));
        let own = PathBuf::from(r"C:\Program Files\Notchi\notchi.exe");
        assert_eq!(Layout::Standalone.run_target(&own), own);
    }

    #[test]
    fn run_values_are_quoted_paths() {
        let p = PathBuf::from(r"C:\a b\notchi.exe");
        assert_eq!(run_value(&p), r#""C:\a b\notchi.exe""#);
        assert_eq!(run_value_path(r#""C:\a b\notchi.exe""#), Some(p.clone()));
        assert_eq!(run_value_path(r#""C:\a b\notchi.exe" --tray"#), Some(p));
        assert_eq!(run_value_path(r"C:\n\notchi.exe --x"), Some(PathBuf::from(r"C:\n\notchi.exe")));
        assert_eq!(run_value_path("  "), None);
    }

    #[test]
    fn the_run_value_is_healed_only_when_it_should() {
        let wanted = PathBuf::from(ROOT).join("notchi-start.exe");
        let old = format!("\"{ROOT}\\0.1.0\\notchi.exe\"");
        assert!(should_rewrite_run(&old, &wanted, true, |_| true), "complemento: al lanzador");
        assert!(!should_rewrite_run(&run_value(&wanted), &wanted, true, |_| true));
        assert!(
            !should_rewrite_run(&run_value(&wanted).to_uppercase(), &wanted, true, |_| true),
            "Windows no distingue mayúsculas"
        );
        let installed = r#""C:\Program Files\Notchi\notchi.exe""#;
        let dev = PathBuf::from(r"D:\dev\target\release\notchi.exe");
        assert!(!should_rewrite_run(installed, &dev, false, |_| true), "desarrollo no se apropia");
        assert!(
            should_rewrite_run(installed, &dev, false, |_| false),
            "uno que ya no existe se arregla"
        );
    }

    #[test]
    fn versions_pack_like_rustyfiles_compares_them() {
        assert!(pack_version("0.2.0") > pack_version("0.1.9"));
        assert!(pack_version("1.0.0") > pack_version("0.99.99"));
        assert!(pack_version("0.10.0") > pack_version("0.9.0"));
        assert_eq!(pack_version("0.1.0-beta.6"), pack_version("0.1.0"), "el sufijo no cuenta");
        assert_eq!(pack_version("v0.2.0"), pack_version("0.2.0"));
        assert_eq!(pack_version("basura"), 0);
        assert_eq!(pack_version("5000.0.0"), pack_version("1023.0.0"), "se acota, no se desborda");
    }

    #[test]
    fn arguments_name_the_remote_order() {
        let a = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(Remote::from_args(&a(&[])), Remote::Open);
        assert_eq!(Remote::from_args(&a(&["--settings"])), Remote::Settings);
        assert_eq!(Remote::from_args(&a(&["--quit"])), Remote::Quit);
        assert_eq!(Remote::from_args(&a(&["--otra"])), Remote::Open);
        for r in [Remote::Open, Remote::Settings, Remote::Quit] {
            assert_eq!(Remote::from_code(r as usize), Some(r));
        }
        assert_eq!(Remote::from_code(0), None);
        assert_eq!(Remote::from_code(99), None);
    }

    #[test]
    fn opening_a_newer_version_takes_over() {
        let (old, new) = (pack_version("0.2.0"), pack_version("0.3.0"));
        assert_eq!(reply(Remote::Open, new, old), Reply::Quit, "relevo");
        assert_eq!(reply(Remote::Open, old, old), Reply::OpenSettings);
        assert_eq!(reply(Remote::Open, old, new), Reply::OpenSettings, "una vieja no echa a la nueva");
        assert_eq!(reply(Remote::Settings, new, old), Reply::OpenSettings);
        assert_eq!(reply(Remote::Quit, old, new), Reply::Quit);
    }
}
