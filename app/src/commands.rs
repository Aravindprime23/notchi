//! Lo que las páginas y el menú piden a la app; `app.rs` los ejecuta tras cada frame.

use crate::pages::PageKind;
use notchi_core::datetime::Date;
use notchi_core::pomodoro::Phase;
use notchi_core::todo::{ListColor, Repeat};

/// Órdenes al reproductor activo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaCmd {
    PlayPause,
    Next,
    Prev,
    /// Saltar a esta posición, en segundos.
    Seek(f64),
}

/// Órdenes al Pomodoro.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PomodoroCmd {
    /// Arrancar o pausar.
    Toggle,
    /// Volver al principio de la fase actual, parado.
    Reset,
    /// Cambiar a esta fase, parada.
    SetPhase(Phase),
}

/// Órdenes sobre las tareas (`data.json`, `store.todo`).
#[derive(Clone, Debug, PartialEq)]
pub enum TodoCmd {
    /// Una tarea nueva con este título, en este día o en "No date".
    Add {
        title: String,
        date: Option<Date>,
    },
    /// Marcar como hecha (una repetida: lo de hoy, y pasa a su siguiente fecha).
    Check(u64),
    /// Reabrir; en una repetida, quitar la marca de ese día (D68).
    Uncheck(u64, Date),
    SetTitle(u64, String),
    SetDate(u64, Option<Date>),
    /// Minutos desde medianoche, o sin hora.
    SetTime(u64, Option<u16>),
    SetNote(u64, String),
    SetRepeat(u64, Repeat),
    /// "Snooze" del aviso "Time's up": avisa otra vez en 10 min.
    Snooze(u64),
    SetList(u64, u32),
    Delete(u64),
    /// Una lista nueva con este nombre para esta tarea; abre su editor de lista.
    AddList {
        for_task: u64,
        name: String,
    },
    RenameList(u32, String),
    RecolorList(u32, ListColor),
    DeleteList(u32),
}

/// Órdenes sobre el Shelf (`data.json`, `store.shelf`).
#[derive(Clone, Debug, PartialEq)]
pub enum ShelfCmd {
    /// Quitar estas tarjetas (nunca toca el disco).
    Remove(Vec<u64>),
    /// Vaciar el Shelf.
    Clear,
    /// Abrir el archivo o la carpeta con su programa.
    Open(u64),
    /// Pedir las miniaturas de estas rutas que aún no se pidieron.
    WantThumbs(Vec<String>),
    /// Sacar estas tarjetas arrastrando (un arrastre OLE modal, D85).
    DragOut(Vec<u64>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    SaveSettings,
    /// La respuesta a "¿Iniciar Notchi con Windows?" (D148).
    AnswerAutostart(bool),
    /// La página Portapapeles (D142).
    Clip(ClipCmd),
    /// Pedir una ronda de lecturas de batería de los dispositivos.
    RefreshDevices,
    /// Al reproductor activo.
    Media(MediaCmd),
    /// Traer al frente la ventana de lo que suena (D159).
    ShowMediaWindow,
    /// Volumen maestro, 0..=1.
    SetVolume(f32),
    /// Silenciar (true) o quitar el silencio del volumen maestro.
    SetMute(bool),
    /// Alterna `settings.lyrics_mode` y lo guarda.
    ToggleLyricsMode,
    #[allow(dead_code)] // usado por To-do, Agua y Shelf
    SaveStore,
    SetAutostart(bool),
    SetPage(PageKind),
    Pomodoro(PomodoroCmd),
    /// Apunta un trago de `settings.water.sip_ml` ahora.
    Drink,
    /// Enciende o apaga los recordatorios de agua y guarda los ajustes.
    SetWaterReminders(bool),
    Todo(TodoCmd),
    /// Completar una tarea de TickTick (`external::Item::id`).
    CheckExternal(u64),
    /// Abrir en el navegador algo de otra app.
    OpenExternal(u64),
    Shelf(ShelfCmd),
    /// Abre el planificador, con esta tarea en el editor si se da.
    OpenPlanner(Option<u64>),
    /// Abre la ventana de ajustes (el engranaje de la cabecera; D106).
    OpenSettings,
    /// Cierra el planificador y vuelve a la página To-do.
    ClosePlanner,
    Quit,
}

/// Lo que pide la página Portapapeles (D142).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipCmd {
    /// Volver a copiar una entrada.
    Copy(u64),
    /// Fijarla o soltarla.
    Pin(u64, bool),
    Remove(u64),
    /// Quitar las no fijadas.
    Clear,
}
