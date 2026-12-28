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
mod activities;
mod addon;
mod app;
mod autostart;
mod browser_tab;
mod calendars;
mod clock;
mod command;
mod commands;
mod dragdrop;
mod events;
mod file_dialog;
mod focus;
#[cfg(test)]
mod fonts_used;
mod gfx;
mod glass;
mod gpu;
#[cfg(test)]
mod i18n_guard;
mod icons;
mod island;
mod language;
mod mascot;
mod pages;
#[cfg(test)]
mod paint_bench;
mod paths;
#[cfg(test)]
mod planner_cost_tests;
mod rules;
mod rusty;
mod saver;
mod services;
mod settings_window;
mod shell;
mod sim;
mod skins;
mod state;
mod sys;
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
    // `--do` y `--list-actions` (D186): ni registro, ni migración, ni una
    // segunda instancia; solo hablan con la que está abierta.
    let args = command::lossy(std::env::args_os());
    if let Some(code) = command::run(&args) {
        return code;
    }
    // Antes del log: las carpetas de StaBar pasan a ser las de Notchi (D115).
    let moved = paths::migrate_from_stabar();
    // Y la hora de una instancia de prueba, que fecha ya la primera línea.
    let simulated = clock::simulate();
    plog::init(paths::log_path());
    for m in &moved {
        pinfo!("rename: {m}");
    }
    let args = args.get(1..).unwrap_or_default().to_vec();
    pinfo!("Notchi {} starting (args: {:?})", env!("CARGO_PKG_VERSION"), args);
    if let Some(m) = simulated {
        pinfo!("{m}");
    }
    addon::remember_launch(&args);
    // Antes de leer los ajustes: de serie se sigue a Rusty Files (D388).
    notchi_core::addon::set_running(addon::layout().is_addon());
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
    let mut takeover = false;
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let remote = notchi_core::addon::Remote::from_args(&args);
        let leaving = addon::signal_running(remote);
        // `--settings=<sección>`: la sección va en una segunda orden (D166).
        if remote == notchi_core::addon::Remote::Settings && leaving == Some(false) {
            if let Some(code) = notchi_core::addon::settings_request(&args).and_then(notchi_core::addon::section_code) {
                addon::signal_section(code);
            }
        }
        let takes_over = leaving == Some(true) && remote != notchi_core::addon::Remote::Quit;
        let ours = takes_over && mutex.as_ref().is_ok_and(|m| addon::wait_for_mutex(*m, 8000));
        if !ours {
            pinfo!("another instance is running ({remote:?}, leaving: {leaving:?}); exiting");
            return 0;
        }
        pinfo!("took over from an older version");
        takeover = true;
    } else if notchi_core::addon::Remote::from_args(&args) == notchi_core::addon::Remote::Quit {
        pinfo!("--quit with nothing running; exiting");
        return 0;
    }
    let _mutex = mutex;
    if let Err(e) = unsafe { OleInitialize(None) } {
        perror!("OleInitialize failed: {e}");
        return 2;
    }
    if !sys::keep_mta() {
        pwarn!("COM: the multithreaded apartment could not be kept alive");
    }
    let code = app::main_entry(takeover);
    unsafe { OleUninitialize() };
    pinfo!("Notchi exiting with code {code}");
    code
}
