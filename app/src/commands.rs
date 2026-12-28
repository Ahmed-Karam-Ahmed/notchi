//! Lo que las páginas y el menú piden a la app; `app.rs` los ejecuta tras cada frame.

use crate::pages::PageKind;
use notchi_core::datetime::Date;
use notchi_core::pomodoro::Phase;
use notchi_core::timer::Mode;
use notchi_core::todo::{Custom, Filter, ListColor, Priority, Repeat, TaskOrder};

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
    /// La siguiente fase de la lista (o la anterior), parada (D189).
    Step(bool),
}

/// Órdenes a la cuenta atrás y al cronómetro (D189): a la que se ve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TimerCmd {
    /// Qué se ve en la página.
    Show(Mode),
    Toggle,
    Reset,
    /// Más (o menos) cuenta atrás.
    Adjust(bool),
}

/// Órdenes sobre las tareas (`data.json`, `store.todo`).
#[derive(Clone, Debug, PartialEq)]
pub enum TodoCmd {
    /// Una tarea nueva con este título, en este día o en "No date", con la
    /// prioridad y la etiqueta del filtro que haya puesto.
    Add {
        title: String,
        date: Option<Date>,
        filter: Filter,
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
    SetCustom(u64, Custom),
    /// Sus avisos, en minutos antes de su hora; `None`, los de Configuración.
    SetLeads(u64, Option<Vec<u32>>),
    SetPriority(u64, Priority),
    /// Sus etiquetas, separadas por comas.
    SetTags(u64, String),
    /// En qué orden salen las tareas (`todo.order`).
    SetOrder(TaskOrder),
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
    /// La respuesta a "¿Iniciar Notchi con Windows?" (D510).
    AnswerAutostart(bool),
    /// "Configurar" en el aviso de la bienvenida (D182).
    OpenWelcome,
    /// Ver (`true`) o Ahora no en el aviso del aspecto nuevo (D182).
    AnswerLook(bool),
    /// La página Portapapeles (D142).
    Clip(ClipCmd),
    /// Pedir una ronda de lecturas de batería de los dispositivos.
    RefreshDevices,
    /// Al reproductor activo.
    Media(MediaCmd),
    /// Traer al frente la ventana de lo que suena (D159), y su pestaña (D527).
    ShowMediaWindow,
    /// Un clic en la página Escritorios: ir a uno, o a una ventana (D364).
    Desktops(notchi_core::desktops::Click),
    /// Volumen maestro, 0..=1.
    SetVolume(f32),
    /// Silenciar (true) o quitar el silencio del volumen maestro.
    SetMute(bool),
    /// Alterna `settings.lyrics_mode` y lo guarda.
    ToggleLyricsMode,
    SaveStore,
    SetAutostart(bool),
    SetPage(PageKind),
    Pomodoro(PomodoroCmd),
    Timer(TimerCmd),
    /// Apunta tanto ahora en un contador, por su id (0 = el Agua, en ml); los
    /// botones de la página llevan cada uno su cantidad (D181, D194).
    Count(u32, u32),
    /// Enciende o apaga los recordatorios de un contador y guarda los ajustes.
    SetReminders(u32, bool),
    Todo(TodoCmd),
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
