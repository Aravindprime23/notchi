//! Notchi: un notch vivo para Windows 10/11.
//!
//! Arquitectura (docs/superpowers/specs/2026-10-27-notch-app-design.md):
//! - Un hilo de UI posee una ventana por capas siempre encima, el renderer
//!   Direct2D y el estado. Solo se dibuja mientras algo se mueve.
//! - Los servicios (medios, energía, Bluetooth…) corren en sus propios hilos
//!   y hablan con la UI a través de [`events::EventSink`].
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[macro_use]
mod plog;
mod accounts;
mod activities;
mod addon;
mod app;
mod autostart;
mod clock;
mod commands;
mod dragdrop;
mod events;
mod gfx;
mod glass;
#[cfg(test)]
mod i18n_guard;
mod icons;
mod island;
mod language;
mod mascot;
mod pages;
mod paths;
mod saver;
mod services;
mod settings_window;
mod shell;
mod sim;
mod state;
mod tray;
mod ui;
mod window;
mod winfmt;

use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

fn main() {
    std::process::exit(entry());
}

fn entry() -> i32 {
    // Antes del log: las carpetas de StaBar pasan a ser las de Notchi (D115).
    let moved = paths::migrate_from_stabar();
    plog::init(paths::log_path());
    for m in &moved {
        pinfo!("rename: {m}");
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    pinfo!("Notchi {} starting (args: {:?})", env!("CARGO_PKG_VERSION"), args);
    addon::remember_launch(&args);
    std::panic::set_hook(Box::new(|info| {
        perror!("panic: {info}");
    }));

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    // Antes de que Rusty Files borre la carpeta (D151).
    if notchi_core::addon::Remote::from_args(&args) == notchi_core::addon::Remote::Uninstall {
        return addon::uninstall();
    }
    // El lanzador de Rusty Files solo lanza la versión instalada (D141).
    if let Some(code) = addon::delegate_if_launcher(&args) {
        return code;
    }
    // Instancia única: el mutex vive mientras el proceso. Si ya hay una, se
    // le manda la orden de los argumentos (Abrir abre Ajustes; una versión
    // más nueva la releva; D141).
    let mutex = unsafe { CreateMutexW(None, true, w!("Local\\Notchi.Island")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let remote = notchi_core::addon::Remote::from_args(&args);
        let leaving = addon::signal_running(remote);
        let takes_over = leaving == Some(true) && remote != notchi_core::addon::Remote::Quit;
        let ours = takes_over && mutex.as_ref().is_ok_and(|m| addon::wait_for_mutex(*m, 8000));
        if !ours {
            pinfo!("another instance is running ({remote:?}, leaving: {leaving:?}); exiting");
            return 0;
        }
        pinfo!("took over from an older version");
    } else if notchi_core::addon::Remote::from_args(&args) == notchi_core::addon::Remote::Quit {
        pinfo!("--quit with nothing running; exiting");
        return 0;
    }
    let _mutex = mutex;
    if let Err(e) = unsafe { OleInitialize(None) } {
        perror!("OleInitialize failed: {e}");
        return 2;
    }
    let code = app::main_entry();
    unsafe { OleUninitialize() };
    pinfo!("Notchi exiting with code {code}");
    code
}
