//! La página "Recursos del sistema" y sus piezas del notch cerrado en la app
//! (D370 a D377): qué se ve de ellas y, según eso, qué se mide. La lectura es de
//! `services::resources`; el dibujo, de `pages::resources` y de `activities`.
//!
//! Sin piezas y con la página apagada, o encendida y sin verse, no hay hilo, ni
//! contadores abiertos, ni aviso de pantalla puesto (salvo "Seguir midiendo con
//! la página cerrada", D375). Las piezas cuentan solo mientras se pintan: con la
//! mascota en reposo, en minimal o con otra cosa en su sitio, no se mide.

use super::*;
use crate::pages::resources::{board, Board};
use crate::services::power::ScreenNotice;
use crate::services::resources::{now, parts, Ask, Sampler};
use notchi_core::closed_layout::Piece;
use notchi_core::resource_prefs::Parts;
use notchi_core::resources::{history_of, needs, shown, Kinds, Photo, Seen as Sight};

/// Uno para todos los notches (spec, 6.1).
pub(super) struct Watch {
    sampler: Sampler,
    /// La página, encendida la última vez que se miró.
    on: bool,
    /// Las piezas que se veían entonces.
    pieces: Kinds,
    /// Lo que Configuración sabe que este PC no da.
    gone: Kinds,
    /// Lo que hay para elegir, solo con Configuración abierta; `asking`, se está
    /// mirando (D471).
    parts: Option<Parts>,
    asking: bool,
    look: fn() -> Parts,
    /// El aviso de que la pantalla se apaga: puesto solo mientras se mide, o se
    /// mediría si estuviera encendida.
    notice: Option<ScreenNotice>,
    /// Ese aviso ya ha dicho algo.
    told: bool,
    /// Lo último que dijo un aviso, también el anterior.
    screen_off: bool,
}

impl Watch {
    /// No arranca nada.
    pub(super) fn new(sink: EventSink) -> Self {
        Self {
            sampler: Sampler::new(sink),
            on: false,
            pieces: Kinds::NONE,
            gone: Kinds::NONE,
            parts: None,
            asking: false,
            look: parts,
            notice: None,
            told: false,
            screen_off: false,
        }
    }

    /// Los que este PC no da, para Configuración: lo que ha visto el
    /// muestreador y lo que se ha mirado al abrirla.
    #[inline(never)]
    pub(super) fn gone(&self) -> Kinds {
        self.sampler.gone().and(self.parts.as_ref().map_or(Kinds::NONE, |p| p.gone))
    }

    /// Lo que hay para elegir; sin mirarlo aún, nada.
    #[inline(never)]
    pub(super) fn parts(&self) -> Parts {
        self.parts.clone().unwrap_or_default()
    }

    /// Configuración se ha cerrado.
    pub(super) fn forget_parts(&mut self) {
        self.parts = None;
    }

    pub(super) fn stop(&mut self) {
        self.sampler.set(None);
        self.notice = None;
    }
}

impl App {
    /// Si la página está abierta y a la vista en algún notch: hay uno abierto como
    /// mucho.
    fn sees_resources(&self) -> bool {
        let sees = |n: &Notch| n.view.page == PageKind::Resources && !n.planner_open && !n.hidden();
        self.st.settings.pages.resources && self.open_notch().is_some_and(sees)
    }

    /// Las piezas de recursos a la vista, entre todos los notches.
    #[inline(never)]
    fn seen_pieces(&self) -> Kinds {
        let seen = self.notches().filter(|n| !n.hidden()).flat_map(|n| n.view.closed_seen);
        seen.filter_map(Piece::resource)
            .fold(Kinds::NONE, |all, k| all.and(Kinds::of(&[k])))
    }

    /// Pide que se mida lo que se ve, o que se deje de medir. Con cada frame, que
    /// no despierta nada, antes de pintarlo (la página) y después (las piezas), y
    /// con lo que las esconde sin pintar otro. Con la página apagada y sin piezas
    /// son unas pocas comparaciones.
    #[inline(never)] // la llaman varios sitios: una sola copia en el exe
    pub(super) fn watch_resources(&mut self) {
        let on = self.st.settings.pages.resources;
        let was_on = std::mem::replace(&mut self.resources.on, on);
        let pieces = self.seen_pieces();
        let had = std::mem::replace(&mut self.resources.pieces, pieces);
        if !on && !was_on && pieces.and(had).is_empty() {
            return;
        }
        // Uno por todos los notches: las piezas de cualquiera van al mismo ritmo.
        let sight = [Sight {
            page: self.sees_resources(),
            pieces,
            hidden: self.all_hidden(),
        }];
        let on_battery = self.on_battery();
        let (prefs, w) = (&self.st.settings.resources, &mut self.resources);
        let page = self.st.settings.resources_page(on_battery);
        w.sampler.choose(prefs.picks());
        let gone = w.sampler.gone();
        let wanted = needs(&sight, self.locked, &page, gone);
        match (&w.notice, wanted) {
            (None, Some(_)) => {
                (w.notice, w.told) = (ScreenNotice::new(self.helper), false);
                // Abrir la página es que hay alguien; y sin aviso, nadie diría
                // que se ha encendido.
                w.screen_off &= w.notice.is_some() && !sight[0].page;
            }
            // `screen_off` se queda: con la pantalla apagada, nadie ve la pieza
            // que un aviso tapa y luego deja libre (D479).
            (Some(_), None) => w.notice = None,
            _ => {}
        }
        let ask = wanted.filter(|_| !w.screen_off).map(|needs| Ask {
            needs,
            shown: shown(&sight, false, &page, gone),
            units: self.st.settings.resource_units(),
            warn: prefs.limits(),
        });
        if w.sampler.set(ask) || on != was_on {
            // Lo que ya no tiene gráfica no se guarda; con la página cerrada, el
            // último minuto sigue ahí.
            let drawn = if on { history_of(page.view, page.show, gone) } else { Kinds::NONE };
            w.sampler.monitor(|m| m.keep_history(drawn));
            if !on {
                self.st.resources = Board::default();
            }
            self.show_resources();
        } else if self.st.chips.iter().any(|(_, c)| c.as_ref().is_some_and(|c| c.expired(now()))) {
            // El muestreador solo avisa si cambia el texto: antes de dar una
            // cifra por caducada se mira cuándo leyó por última vez (D475).
            self.show_resources();
        }
    }

    /// Pasa a la página y a las piezas lo que se sabe ahora: con cada lectura, al
    /// abrirse y al cambiar los ajustes o los formatos.
    pub(super) fn show_resources(&mut self) {
        if self.sees_resources() {
            let s = &self.st.settings;
            self.st.resources = self.resources.sampler.monitor(|m| board(m, s, now()));
        }
        let (s, chips, w) = (&self.st.settings, &mut self.st.chips, &self.resources);
        if !(w.pieces.is_empty() && chips.is_empty()) {
            w.sampler
                .monitor(|m| m.write_chips(chips, w.pieces, s.resource_units(), s.resources.limits(), now()));
        }
    }

    /// Configuración enseña algo que depende de lo que hay en este PC: se mira,
    /// una vez cada vez que se abre.
    #[inline(never)]
    pub(super) fn want_resource_parts(&mut self) {
        let w = &mut self.resources;
        if w.parts.is_none() && !w.asking {
            w.asking = true;
            w.sampler.look_around(if self.simulate { Parts::example } else { w.look });
        }
    }

    /// Lo que hay. Si Configuración ya se cerró, no se guarda.
    pub(super) fn resource_parts(&mut self, parts: Parts) {
        self.resources.asking = false;
        if self.settings_win.is_some() {
            self.resources.parts = Some(parts);
            self.refresh_settings_window();
        }
    }

    /// Hay una lectura nueva.
    pub(super) fn resources_read(&mut self) {
        self.show_resources();
        let gone = self.resources.gone();
        if std::mem::replace(&mut self.resources.gone, gone) != gone {
            // Lo que no da este PC lo dice su fila.
            self.refresh_settings_window();
        }
    }

    /// Tras cambiar los ajustes. Otro orden no cambia lo que se mide, pero sí lo
    /// que se ve; y otra vista, con la página cerrada, no pide nada al
    /// muestreador: lo que ya no tiene gráfica se suelta aquí.
    pub(super) fn resources_changed(&mut self) {
        self.watch_resources();
        let s = &self.st.settings;
        if s.pages.resources {
            let page = s.resources.page(true);
            let drawn = history_of(page.view, page.show, self.resources.sampler.gone());
            self.resources.sampler.monitor(|m| m.keep_history(drawn));
        }
        self.show_resources();
    }

    /// Windows dice que la pantalla se apaga o se enciende.
    pub(super) fn screen_changed(&mut self, on: bool) {
        // Lo primero que dice es cómo está. Si es "apagada" con la página recién
        // abierta o una pieza recién pintada, puede que alguien las esté viendo:
        // por escritorio remoto, por ejemplo. Sin esto serían "—" para siempre.
        let first = !std::mem::replace(&mut self.resources.told, true);
        // Si ya se sabía apagada, no: lo que ha vuelto es una pieza, sola (D479).
        let in_sight = self.sees_resources() || !self.resources.pieces.is_empty();
        self.resources.screen_off = !on && (self.resources.screen_off || !(first && in_sight));
        self.watch_resources();
        if on {
            self.request_seen(Seen::Open);
        }
    }

    pub(super) fn simulate_resources(&mut self, photo: Photo) {
        self.resources.sampler.simulate(photo);
    }
}

#[cfg(test)]
#[path = "resources_run_tests.rs"]
mod tests;
