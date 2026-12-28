//! Cambiar los ajustes por sus claves de `settings.json` (plan de
//! Configuración, fase 3; D166): restablecer una sección o todo, deshacer
//! solo lo que cambió una acción, exportar e importar la configuración y las
//! filas de Avanzado > Todos los ajustes. Todo pasa por el JSON de los
//! ajustes, así que vale para cualquier clave de la tabla sin escribir un
//! caso por campo.

use crate::closed_layout::Piece;
use crate::counter::{Counter, COUNTERS_MAX};
use crate::displays::{AlertsOn, DisplayRef, Show};
use crate::players::PlayerRule;
use crate::pomodoro::{is_own, own_selected, PRESETS_MAX};
use crate::settings::{Settings, SETTINGS_VERSION};
use crate::settings_schema::{entries, entry, on_off, section_keys, value_text, Control, Entry, Layer, Section, KEPT};
use serde_json::Value as Json;

/// La marca de un archivo exportado: `"notchi": "settings"`.
pub const MARK_KEY: &str = "notchi";
pub const MARK: &str = "settings";
/// Un archivo de configuración de verdad ocupa unos KB; uno más grande no se
/// lee entero.
pub const IMPORT_MAX: usize = 1 << 20;

// Todo lo que lee o escribe `Settings` en JSON pasa por estas cuatro
// funciones, también desde la app: cada forma de leerlos o escribirlos, y cada
// crate que la usa, añade al exe una copia entera de su código (decenas de KB).

/// Lee `settings.json` (`store::load_json`). Solo si no hay archivo salen los
/// valores de serie; de uno que no se entiende, lo de siempre: su dueño ya
/// tenía Notchi (D182).
pub fn load(path: &std::path::Path) -> (Settings, crate::store::LoadOutcome) {
    // Lo ilegible sin copia buena no dice si las novedades se vieron: se dan
    // por vistas (D200).
    let (s, out) = crate::store::load_json_or(path, || Settings {
        news_seen: crate::news::VERSION.to_string(),
        ..Settings::legacy()
    });
    match out {
        crate::store::LoadOutcome::Missing => (Settings::default(), out),
        _ => (s, out),
    }
}

/// `settings.json` con sangría, como se guarda.
pub fn to_pretty(s: &Settings) -> serde_json::Result<Vec<u8>> {
    serde_json::to_vec_pretty(s)
}

/// Los ajustes como JSON, para compararlos y mezclarlos por claves.
pub fn json(s: &Settings) -> Json {
    serde_json::to_value(s).unwrap_or(Json::Null)
}

/// Unos ajustes desde su JSON: pasa por el texto y `store::parse_json`, el
/// mismo código que lee `settings.json`.
pub fn from_json(v: &Json) -> Result<Settings, String> {
    crate::store::parse_json::<Settings>(&v.to_string())
}

/// El valor de `key` (con puntos) dentro de `v`.
pub fn at<'a>(v: &'a Json, key: &str) -> Option<&'a Json> {
    key.split('.').try_fold(v, |v, k| v.get(k))
}

fn at_mut<'a>(v: &'a mut Json, key: &str) -> Option<&'a mut Json> {
    key.split('.').try_fold(v, |v, k| v.get_mut(k))
}

/// Las claves de la tabla que no tienen otra clave de la tabla debajo: cada
/// valor de `settings.json` cae en una sola (el cristal, campo a campo).
pub fn fine_keys() -> Vec<&'static str> {
    let all: Vec<&'static str> = entries().iter().flat_map(|e| e.keys.iter().copied()).collect();
    let mut out: Vec<&'static str> = Vec::new();
    for k in &all {
        let prefix = format!("{k}.");
        if !all.iter().any(|o| o.starts_with(&prefix)) && !out.contains(k) {
            out.push(k);
        }
    }
    out
}

/// Copia de `src` a `dst` el valor de cada clave de `keys`.
#[inline(never)]
pub fn copy_keys(dst: &mut Settings, src: &Settings, keys: &[&str]) {
    let mut d = json(dst);
    let from = json(src);
    for k in keys {
        if let (Some(to), Some(v)) = (at_mut(&mut d, k), at(&from, k)) {
            *to = v.clone();
        }
    }
    if let Ok(s) = from_json(&d) {
        *dst = s;
    }
}

/// Las claves de [`fine_keys`] que valen distinto en `a` y en `b`.
#[inline(never)] // la llaman muchos sitios: una sola copia en el exe
pub fn changed_keys(a: &Settings, b: &Settings) -> Vec<&'static str> {
    let (ja, jb) = (json(a), json(b));
    fine_keys().into_iter().filter(|k| at(&ja, k) != at(&jb, k)).collect()
}

/// Vuelve al valor de serie lo de las filas de `section` (sin las claves de
/// [`KEPT`]); devuelve lo que cambió, para poder deshacerlo.
pub fn reset_section(s: &mut Settings, section: Section) -> Vec<&'static str> {
    let before = s.clone();
    copy_keys(s, &Settings::default(), &section_keys(section));
    *s = s.clone().sanitized();
    changed_keys(&before, s)
}

/// Toda la configuración a sus valores de serie, salvo [`KEPT`]; devuelve
/// lo que cambió.
#[inline(never)]
pub fn reset_all(s: &mut Settings) -> Vec<&'static str> {
    let before = s.clone();
    let keys: Vec<&str> = fine_keys().into_iter().filter(|k| !KEPT.contains(k)).collect();
    copy_keys(s, &Settings::default(), &keys);
    *s = s.clone().sanitized();
    changed_keys(&before, s)
}

/// Deshace una acción: devuelve a su valor de `before` solo las claves que
/// ella cambió; lo tocado después en otras claves se queda.
#[inline(never)]
pub fn undo(s: &mut Settings, before: &Settings, keys: &[&str]) {
    copy_keys(s, before, keys);
    *s = s.clone().sanitized();
}

const COUNTERS: &str = "counters";
/// En vez de las claves de un "Deshacer": lo hecho fue eliminar un contador, y
/// se deshace con [`put_back_counter`].
pub const DELETED_COUNTER: &str = "counters.deleted";

/// Vuelve a poner en su sitio el contador de `before` que falta, y en las
/// ranuras del notch cerrado que lo enseñaban, si siguen en Nada. Lo demás, lo
/// que se hizo después también, se queda. `None` si no falta o no cabe; si
/// no, cuál es ahora.
#[inline(never)]
pub fn put_back_counter(s: &mut Settings, before: &Settings) -> Option<usize> {
    let gone = |b: &Counter| s.counters.iter().all(|c| c.id != b.id);
    let i = before.counters.iter().position(gone)?;
    if s.counters.len() >= COUNTERS_MAX {
        return None;
    }
    let back = before.counters[i].clone();
    let piece = Piece::Counter(back.id);
    let i = i.min(s.counters.len());
    s.counters.insert(i, back);
    let mut was = before.closed;
    for (now, was) in s.closed.pieces_mut().into_iter().zip(was.pieces_mut()) {
        if *now == Piece::Nothing && *was == piece {
            *now = piece;
        }
    }
    s.closed.formats.set(piece, was.formats.get(piece));
    Some(i)
}

/// En vez de las claves de un "Deshacer": lo hecho fue guardar o borrar un
/// preajuste propio del Pomodoro, y se deshace con [`undo_preset`].
pub const ONE_PRESET: &str = "pomodoro_presets.one";

/// Deshace guardar o borrar un preajuste propio: `before` lo dice, que solo se
/// borra el elegido y solo se guarda lo que no era ninguno. Quita el guardado,
/// o vuelve a poner el borrado en su sitio; los demás se quedan como estén.
/// `false` si no cabe.
#[inline(never)]
pub fn undo_preset(s: &mut Settings, before: &Settings) -> bool {
    let now = &mut s.pomodoro_presets;
    let at = now.iter().position(|p| is_own(p, &before.pomodoro));
    match (own_selected(before), at) {
        (None, Some(saved)) => drop(now.remove(saved)),
        (Some(_), None) if now.len() >= PRESETS_MAX => return false,
        (Some(i), None) => now.insert(i.min(now.len()), before.pomodoro_presets[i].clone()),
        _ => {}
    }
    true
}

/// Una regla o una orden cambia el aspecto de `old` a `new`: anota en `kept`
/// (`Store::look_before`), por cada clave, lo que había y lo que se pone. Lo
/// que había es siempre lo del usuario: si ya lo puso otra regla, se queda lo
/// anotado entonces.
#[inline(never)]
pub fn keep_look(kept: &mut Json, old: &Settings, new: &Settings) {
    let (was, now) = (json(old), json(new));
    let mut all = match kept.take() {
        Json::Object(all) => all,
        _ => Default::default(),
    };
    for k in changed_keys(old, new) {
        let (Some(was), Some(now)) = (at(&was, k), at(&now, k)) else {
            continue;
        };
        let before = match all.get(k) {
            Some(p) if p.get(1) == Some(was) => p.get(0).unwrap_or(was),
            _ => was,
        };
        let pair = Json::Array(vec![before.clone(), now.clone()]);
        all.insert(k.to_string(), pair);
    }
    if !all.is_empty() {
        *kept = Json::Object(all);
    }
}

/// `s` con el aspecto de antes de las reglas, según lo anotado por
/// [`keep_look`]; `None` si ya lo tiene. Lo que el usuario cambió después a
/// mano no se toca. Las claves de [`KEPT`] no valen aquí: `data.json` se
/// puede escribir a mano.
#[inline(never)]
pub fn look_back(kept: &Json, s: &Settings) -> Option<Settings> {
    let kept = kept.as_object()?;
    let mut v = json(s);
    let mut changed = false;
    for k in fine_keys().iter().filter(|k| !KEPT.contains(k)) {
        if let (Some(p), Some(now)) = (kept.get(*k), at_mut(&mut v, k)) {
            if let Some(before) = p.get(0).filter(|b| p.get(1) == Some(now) && *b != now) {
                *now = before.clone();
                changed = true;
            }
        }
    }
    // Sin comparar los ajustes enteros: ocupa 2 KB en el exe.
    if !changed {
        return None;
    }
    from_json(&v).ok().map(Settings::sanitized)
}

/// El archivo que se exporta: los ajustes de `settings.json`, con la marca
/// delante. Se escribe como `settings.json` y se le añade la marca al texto:
/// otra forma de serializar los ajustes duplicaría su código en el exe. Las
/// reglas dadas por buenas no salen: llevan rutas de este PC y valen solo en
/// él (D186). Ni la gráfica y el disco elegidos en Recursos (D410).
pub fn export(s: &Settings) -> String {
    let s = Settings {
        rules_ok: Vec::new(),
        resources: s.resources.portable(),
        ..s.clone()
    };
    let body = to_pretty(&s).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    match body.strip_prefix('{') {
        Some(rest) => format!("{{\n  \"{MARK_KEY}\": \"{MARK}\",{rest}"),
        None => body,
    }
}

/// Por qué un archivo no se importa. Ninguno cambia nada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportError {
    /// Más de [`IMPORT_MAX`] bytes.
    TooBig,
    /// No es texto JSON.
    Broken,
    /// Es JSON, pero no una configuración de Notchi.
    Foreign,
    /// De una versión de Notchi más nueva que esta (su `settings_version`).
    Newer(u32),
}

impl ImportError {
    /// Lo que se le dice al usuario.
    pub fn message(&self) -> String {
        match self {
            ImportError::TooBig => crate::t!("Not imported: the file is too big to be Notchi settings.").to_string(),
            ImportError::Broken => crate::t!("Not imported: the file is damaged or isn't JSON.").to_string(),
            ImportError::Foreign => crate::t!("Not imported: the file isn't Notchi settings.").to_string(),
            ImportError::Newer(v) => crate::tf!(
                "Not imported: it's from a newer version of Notchi (file {file}, this one {this}).",
                file = v,
                this = SETTINGS_VERSION
            ),
        }
    }
}

/// Lee un archivo exportado (o un `settings.json`): con la marca, o sin ella
/// pero con `settings_version`. Uno más viejo se lee como `settings.json`
/// (campos de serie y `sanitized`, D103). Las claves de [`KEPT`] se quedan
/// como en `current`; los contadores, solo si el archivo no los trae (uno de
/// antes de que los hubiera): son del usuario y tienen historial.
pub fn import(bytes: &[u8], current: &Settings) -> Result<Settings, ImportError> {
    if bytes.len() > IMPORT_MAX {
        return Err(ImportError::TooBig);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| ImportError::Broken)?;
    let mut v: Json = crate::store::parse_json(text).map_err(|_| ImportError::Broken)?;
    let obj = v.as_object_mut().ok_or(ImportError::Foreign)?;
    let version = obj.get("settings_version").and_then(Json::as_u64);
    match obj.remove(MARK_KEY) {
        Some(Json::String(m)) if m == MARK => {}
        Some(_) => return Err(ImportError::Foreign),
        None if version.is_none() => return Err(ImportError::Foreign),
        None => {}
    }
    let version = version.unwrap_or(0).min(u32::MAX as u64) as u32;
    if version > SETTINGS_VERSION {
        return Err(ImportError::Newer(version));
    }
    if v.get(COUNTERS).is_none() {
        v[COUNTERS] = json(current)[COUNTERS].take();
    }
    let read = from_json(&v).map_err(|_| ImportError::Broken)?;
    let mut out = read.sanitized();
    let kept: Vec<&str> = KEPT.into_iter().filter(|k| *k != COUNTERS).collect();
    copy_keys(&mut out, current, &kept);
    out.resources.gpu.clone_from(&current.resources.gpu);
    out.resources.disk.clone_from(&current.resources.disk);
    out.resources.net.clone_from(&current.resources.net);
    Ok(out)
}

/// Las filas de Avanzado > Todos los ajustes, por secciones: una por cada
/// clave de [`fine_keys`], con la entrada que la tiene como propia (la
/// primera en el orden de las secciones; una entrada que cubre claves de
/// otras más finas, como el cristal entero, no tiene fila).
pub fn all_rows() -> Vec<&'static Entry> {
    let fine = fine_keys();
    let mut owned: Vec<&'static str> = Vec::new();
    let mut rows = Vec::new();
    for section in Section::ALL {
        for e in entries().iter().filter(|e| e.section == section && !e.keys.is_empty()) {
            let own = e.keys.iter().all(|k| fine.contains(k));
            if own && e.keys.iter().any(|k| !owned.contains(k)) {
                owned.extend(e.keys.iter().copied());
                rows.push(e);
            }
        }
    }
    rows
}

/// Si la fila tiene un control que la cambia en "Todos los ajustes".
pub fn editable(e: &Entry) -> bool {
    !matches!(e.control, Control::Special | Control::Link(_)) && e.layer != Layer::Internal
}

/// Si alguna clave de la fila vale distinto que la de serie.
pub fn changed(e: &Entry, s: &Settings) -> bool {
    let (now, serie) = (json(s), json(&Settings::default()));
    // La lista de pantallas se conserva aunque se siga a la principal: ahí no
    // cambia nada.
    let idle_list = s.displays.show == Show::Main;
    e.keys
        .iter()
        .any(|k| at(&now, k) != at(&serie, k) && !(*k == "displays.chosen" && idle_list))
}

/// El valor de la fila escrito para leerlo: el de su control si lo tiene; si
/// no, uno propio de cada clave (la pantalla, el orden de las páginas…).
pub fn shown_value(e: &Entry, s: &Settings) -> String {
    let v = value_text(e, s);
    if !v.is_empty() || matches!(e.control, Control::Text { .. }) {
        return v;
    }
    let names = |on: &[DisplayRef]| on.iter().map(|d| d.name.as_str()).collect::<Vec<_>>().join(", ");
    match e.keys.first().copied().unwrap_or("") {
        "displays.show" => match s.displays.show {
            Show::Chosen if !s.displays.chosen.is_empty() => names(&s.displays.chosen),
            Show::All => crate::t!("All of them").to_string(),
            _ => crate::t!("The main one").to_string(),
        },
        "displays.alerts" => match (s.displays.alerts, &s.displays.alerts_on) {
            (AlertsOn::All, _) => crate::t!("All of them").to_string(),
            (AlertsOn::Fixed, Some(on)) => on.name.clone(),
            _ => crate::t!("The one with the cursor").to_string(),
        },
        "desktops.chosen" if !s.desktops.chosen.is_empty() => names(&s.desktops.chosen),
        "desktops.chosen" => crate::t!("None").to_string(),
        "pages.order" => s
            .pages
            .order
            .keys()
            .iter()
            .map(|k| entry(&format!("set.page.{k}")).map_or(k.to_string(), |e| e.title.text(s)))
            .collect::<Vec<_>>()
            .join(", "),
        "closed.formats" => s.closed.formats.summary(s),
        "resources.show" => match s.resources.show.kinds() {
            [] => crate::t!("None").to_string(),
            on => on.iter().map(|k| k.label()).collect::<Vec<_>>().join(", "),
        },
        "devices.hidden" => match s.devices.hidden.len() {
            0 => crate::t!("None").to_string(),
            n => crate::tf!("{n} hidden", n = n),
        },
        "players" if s.players.is_empty() => crate::t!("None").to_string(),
        "players" => {
            let one = |r: &PlayerRule| format!("{}: {}", r.name, r.what.label());
            s.players.iter().map(one).collect::<Vec<_>>().join(", ")
        }
        k @ ("pomodoro_presets" | "counters") => match if k == "counters" {
            s.counters.len()
        } else {
            s.pomodoro_presets.len()
        } {
            0 => crate::t!("None").to_string(),
            n => crate::tn!("{n} saved", "{n} saved", n),
        },
        "todo.default_list" => match s.todo.default_list {
            0 => crate::t!("The first one").to_string(),
            n => n.to_string(),
        },
        "style" => style_name(s.style).to_string(),
        "follow_rusty_skin" => on_off(s.follow_rusty_skin).to_string(),
        "autostart_asked" => on_off(s.autostart_asked).to_string(),
        "welcome_done" => on_off(s.welcome_done).to_string(),
        "news_seen" => s.news_seen.clone(),
        "rules_ok" => s.rules_ok.len().to_string(),
        "settings_version" => s.settings_version.to_string(),
        // Un grupo de ajustes (el cristal) no tiene un valor que leer.
        k => match at(&json(s), k) {
            Some(v) if !v.is_object() => v.as_str().map_or_else(|| v.to_string(), str::to_string),
            _ => String::new(),
        },
    }
}

/// El nombre de un estilo, como en sus baldosas.
pub fn style_name(style: crate::settings::Style) -> &'static str {
    use crate::settings::Style;
    match style {
        Style::Classic => crate::t!("Classic"),
        Style::Smoke => crate::t!("Smoked"),
        Style::Frost => crate::t!("Frosted"),
        Style::Liquid => crate::t!("Liquid"),
        Style::Light => crate::t!("Light"),
    }
}

/// Lo que dice la explicación de una fila de "Todos los ajustes": sus claves
/// y su valor de serie (con el de ahora delante si es un deslizador, que no
/// lo escribe). La de un límite dice además lo que cuesta subirlo (D187).
pub fn all_row_subtitle(e: &Entry, s: &Settings) -> String {
    let keys = e.keys.join(", ");
    let serie = shown_value(e, &Settings::default());
    let serie = if serie.is_empty() { "—".to_string() } else { serie };
    match e.control {
        Control::Slider { .. } => crate::tf!(
            "{keys} · {value} · Default: {serie}",
            keys = keys,
            value = shown_value(e, s),
            serie = serie
        ),
        _ => {
            let text = crate::tf!("{keys} · Default: {serie}", keys = keys, serie = serie);
            match e.subtitle {
                Some(cost) if keys.starts_with("limits.") => format!("{text} · {}", cost.text(s)),
                _ => text,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::closed_formats::Format;
    use crate::test_dir::TestDir;

    #[test]
    fn the_graphics_card_the_disk_and_the_adapter_stay_in_their_pc() {
        // Son ids de este PC: ni salen en el archivo ni se cambian al leer otro
        // (D410). Lo demás de la página, sí.
        let mut mine = Settings::default();
        mine.resources.show_kind(crate::resources::Kind::Disk, true);
        (mine.resources.gpu, mine.resources.net) = ("mi-grafica".into(), "mi-red".into());
        mine.resources.disk = "mi-disco".into();
        let file = export(&mine);
        assert!(!["mi-grafica", "mi-disco", "mi-red"].iter().any(|n| file.contains(n)));
        let mut theirs = Settings::default();
        (theirs.resources.gpu, theirs.resources.net) = ("la-suya".into(), "su-red".into());
        let got = import(file.as_bytes(), &theirs).unwrap();
        assert_eq!(got.resources.show, mine.resources.show);
        assert_eq!((got.resources.gpu.as_str(), got.resources.disk.as_str()), ("la-suya", ""));
        assert_eq!(got.resources.net, "su-red");
        // Y uno escrito a mano con ellos, tampoco.
        let odd = r#"{"settings_version":26,"resources":{"disk":"E"}}"#;
        assert_eq!(import(odd.as_bytes(), &theirs).unwrap().resources.disk, "");
    }

    #[test]
    fn the_resources_are_read_by_their_names() {
        let e = entry("set.res.show").unwrap();
        let mut s = Settings::default();
        assert_eq!(shown_value(e, &s), "Procesador, Memoria, Gráfica, Red");
        s.resources.show.set(&[]);
        assert_eq!(shown_value(e, &s), crate::t!("None"));
    }
    use crate::displays::DisplayRef;
    use crate::i18n::{scoped, Lang};
    use crate::settings::Style;

    fn leaves(v: &Json, prefix: &str, out: &mut Vec<String>) {
        match v {
            Json::Object(m) if !m.is_empty() => {
                for (k, x) in m {
                    let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                    leaves(x, &key, out);
                }
            }
            _ => out.push(prefix.to_string()),
        }
    }

    /// Unos ajustes con casi todo distinto de lo de serie.
    fn all_changed() -> Settings {
        let mut s = Settings::default();
        s.autostart = false;
        s.autostart_asked = true;
        s.welcome_done = true;
        s.look_offered = 7;
        s.news_seen = "0.3.0".into();
        s.news_on_update = false;
        s.rules = false;
        s.rules_ok = vec!["una regla".into()];
        s.mascot = false;
        s.minimal = true;
        s.scale = 1.4;
        s.hide_in_capture = true;
        s.style = Style::Liquid;
        s.liquid_glass.blur = 2.0;
        s.frost_glass.freeze_in_rest = false;
        s.pomodoro.focus_min = 50;
        s.water.goal_ml = 3000;
        s.pages.water = false;
        s.lyrics_online = false;
        s.lyrics_mode = true;
        s.closed.right = crate::closed_layout::Piece::Song;
        s.devices.low_threshold = 30;
        s.keep_clipboard = true;
        s.language_chosen = true;
        s.language = "es-ES".to_string();
        s.displays.only(crate::displays::DisplayRef {
            id: "x".into(),
            name: "\\\\.\\DISPLAY2".into(),
        });
        s
    }

    #[test]
    fn every_value_of_settings_json_falls_in_one_fine_key() {
        let mut keys = Vec::new();
        leaves(&json(&all_changed()), "", &mut keys);
        let fine = fine_keys();
        for k in &keys {
            let n = fine.iter().filter(|f| k == *f || k.starts_with(&format!("{f}."))).count();
            assert_eq!(n, 1, "{k} cae en {n} claves finas");
        }
        assert!(fine.contains(&"frost_glass.blur") && !fine.contains(&"frost_glass"));
    }

    #[test]
    fn only_a_missing_file_starts_with_the_new_defaults() {
        let dir = TestDir::new("load");
        let path = dir.join("settings.json");
        let (s, out) = load(&path);
        assert_eq!((s, out), (Settings::default(), crate::store::LoadOutcome::Missing));
        // Uno roto y sin copia: el usuario ya tenía Notchi; lo de siempre, con
        // las novedades por vistas (D200).
        std::fs::write(&path, "{roto").unwrap();
        let (s, out) = load(&path);
        let want = Settings {
            news_seen: crate::news::VERSION.into(),
            ..Settings::legacy()
        };
        assert_eq!(s, want);
        assert!(matches!(out, crate::store::LoadOutcome::Recovered(_)));
    }

    #[test]
    fn copy_keys_moves_only_those_keys() {
        let src = all_changed();
        let mut s = Settings::default();
        copy_keys(&mut s, &src, &["scale", "displays.show", "displays.chosen", "liquid_glass.blur"]);
        assert_eq!(s.scale, 1.4);
        assert_eq!(s.displays, src.displays);
        assert_eq!(s.liquid_glass.blur, 2.0);
        let mut got = changed_keys(&Settings::default(), &s);
        got.sort_unstable();
        assert_eq!(got, ["displays.chosen", "displays.show", "liquid_glass.blur", "scale"]);
        // Del revés: de una pantalla elegida a la principal.
        copy_keys(&mut s, &Settings::default(), &["displays.show", "displays.chosen"]);
        assert_eq!(s.displays, Default::default());
    }

    #[test]
    fn reset_section_touches_only_its_rows() {
        let mut s = all_changed();
        let changed = reset_section(&mut s, Section::ClosedNotch);
        assert!(!s.minimal && s.mascot, "las suyas, de serie");
        assert_eq!(s.closed, crate::closed_layout::ClosedSettings::default());
        assert_eq!(s.scale, 1.4, "Pantalla no se toca");
        assert_eq!(s.pomodoro.focus_min, 50);
        assert!(s.lyrics_mode, "lo que solo sale en Todos los ajustes no es de la sección");
        let mut want = vec!["minimal", "mascot", "closed.right"];
        want.sort_unstable();
        let mut got = changed.clone();
        got.sort_unstable();
        assert_eq!(got, want);
        // La sección del cristal lo vuelve a poner entero.
        let mut s = all_changed();
        reset_section(&mut s, Section::Appearance);
        assert_eq!(s.style, Style::Classic);
        assert_eq!(s.liquid_glass, Settings::default().liquid_glass);
        assert!(s.hide_in_capture, "Ocultar en capturas es de Notch");
    }

    #[test]
    fn nothing_but_its_switch_changes_autostart() {
        // Lo que cambia varios ajustes a la vez y "Deshacer": si movieran
        // "Iniciar con Windows", el interruptor y la clave Run dirían cosas
        // distintas, o se escribiría en ella sin haberlo tocado (D182).
        use crate::profiles::Profile;
        for on in [false, true] {
            let mut mine = all_changed();
            mine.autostart = on;
            let mut other = Settings::default();
            other.autostart = !on;
            let is = |s: &Settings, what: &str| assert_eq!(s.autostart, on, "{what}");
            for p in Profile::ALL {
                let new = p.apply(&mine);
                is(&new, p.key());
                // Volver atrás tras tocar el interruptor deja lo tocado.
                let mut back = new.clone();
                back.autostart = !on;
                undo(&mut back, &mine, &changed_keys(&mine, &new));
                assert_eq!(back.autostart, !on, "deshacer {}", p.key());
            }
            for i in 0..crate::rules::SWITCHES.len() as u8 {
                for to in [false, true] {
                    let mut s = mine.clone();
                    crate::rules::set_switch(&mut s, i, to);
                    is(&s, crate::rules::SWITCHES[i as usize].0);
                }
            }
            let mut s = Settings {
                autostart: on,
                ..Settings::legacy()
            };
            let keys = crate::welcome::apply_look(&mut s, &other);
            is(&s, "el aspecto nuevo");
            assert!(!keys.contains(&"autostart"));
            let new = import(export(&other).as_bytes(), &mine).unwrap();
            is(&new, "importar");
            assert!(!changed_keys(&mine, &new).contains(&"autostart"));
            let mut s = mine.clone();
            let keys = reset_all(&mut s);
            is(&s, "restablecer");
            assert!(!keys.contains(&"autostart"));
        }
    }

    #[test]
    fn reset_never_touches_autostart() {
        for section in Section::ALL {
            let mut s = all_changed();
            reset_section(&mut s, section);
            assert!(!s.autostart && s.autostart_asked, "{section:?}");
        }
        let mut s = all_changed();
        reset_all(&mut s);
        assert!(!s.autostart && s.autostart_asked);
        assert!(section_keys(Section::General).iter().all(|k| !KEPT.contains(k)));
    }

    #[test]
    fn reset_all_gives_the_defaults_but_the_kept_keys() {
        let mut s = all_changed();
        let changed = reset_all(&mut s);
        let want = Settings {
            autostart: false,
            autostart_asked: true,
            welcome_done: true,
            look_offered: 7,
            news_seen: "0.3.0".into(),
            rules: false,
            rules_ok: vec!["una regla".into()],
            ..Settings::default()
        };
        assert_eq!(s, want);
        assert!(changed.contains(&"scale") && changed.contains(&"liquid_glass.blur"));
        assert!(!changed.contains(&"autostart"));
        // Ya de serie: no cambia nada.
        assert!(reset_all(&mut s).is_empty());
    }

    #[test]
    fn the_counters_of_the_user_survive_a_reset_and_an_old_file() {
        let make = |id: u32| Counter {
            id,
            goal: 4,
            ..Default::default()
        };
        let mut mine = Settings::default();
        mine.counters = vec![make(7), make(9)];
        mine.closed.left = Piece::Counter(9);
        let mine = mine.sanitized();
        // Restablecer: siguen, pero el notch cerrado vuelve a lo de serie.
        let mut s = mine.clone();
        let changed = reset_all(&mut s);
        assert_eq!(s.counters, mine.counters);
        assert_eq!(s.closed, Settings::default().closed);
        assert!(!changed.contains(&"counters"));
        let mut s = mine.clone();
        reset_section(&mut s, Section::Water);
        assert_eq!(s.counters, mine.counters);
        // Un archivo sin la clave no dice nada de ellos.
        let old = br#"{"notchi":"settings","settings_version":18,"scale":1.2}"#;
        assert_eq!(import(old, &mine).unwrap().counters, mine.counters);
        // Con sus ranuras: las que el archivo no conoce se quedan en Nada.
        let old = br#"{"settings_version":18,"closed":{"left":"counter=9","right":"counter=5"}}"#;
        let s = import(old, &mine).unwrap();
        assert_eq!((s.closed.left, s.closed.right), (Piece::Counter(9), Piece::Nothing));
        // Con la clave manda el archivo, también vacía.
        let mut other = Settings::default();
        assert!(import(export(&other).as_bytes(), &mine).unwrap().counters.is_empty());
        other.counters = vec![make(3)];
        assert_eq!(import(export(&other).as_bytes(), &mine).unwrap().counters, other.counters);
    }

    /// Con una sola página, la de un contador propio: el archivo viejo no
    /// puede volver a encender otra por no verlo.
    #[test]
    fn an_old_file_counts_the_page_of_a_counter() {
        let mut mine = Settings::default();
        mine.counters = vec![Counter {
            id: 7,
            own_page: true,
            ..Default::default()
        }];
        let pages: Vec<String> = json(&mine)["pages"]
            .as_object()
            .unwrap()
            .keys()
            .map(|k| format!("\"{k}\":false"))
            .collect();
        let old = format!("{{\"settings_version\":18,\"pages\":{{{}}}}}", pages.join(","));
        let s = import(old.as_bytes(), &mine).unwrap();
        assert!(!s.pages.flags().contains(&true), "{:?}", s.pages);
    }

    #[test]
    fn rules_turned_off_stay_off_after_a_reset_or_an_import() {
        // Encenderlas haría correr reglas que el usuario paró (D186).
        let off = Settings {
            rules: false,
            ..Settings::default()
        };
        let mut s = off.clone();
        reset_all(&mut s);
        assert!(!s.rules, "restablecer todo");
        reset_section(&mut s, Section::Rules);
        assert!(!s.rules, "restablecer la sección");
        assert!(
            !import(br#"{"settings_version":14,"scale":1.2}"#, &off).unwrap().rules,
            "un archivo de antes"
        );
        assert!(
            !import(export(&Settings::default()).as_bytes(), &off).unwrap().rules,
            "otro con ellas encendidas"
        );
        let on = import(export(&off).as_bytes(), &Settings::default()).unwrap();
        assert!(on.rules, "ni se apagan");
    }

    #[test]
    fn the_look_from_before_the_rules_comes_back() {
        use crate::profiles::Profile::{Light, Music, Notchi};
        let mut mine = all_changed();
        mine.choose_style(Style::Liquid);
        mine.closed.left = crate::closed_layout::Piece::Date;
        mine.skin.ground = "#102030".into();
        mine.skin.dim = 0.7;
        let mine = mine.sanitized();
        let mut kept = Json::Null;
        let put = |kept: &mut Json, s: &Settings, new: Settings| {
            keep_look(kept, s, &new);
            // Se guarda en `data.json` y vuelve en otro arranque.
            *kept = crate::store::parse_json(&kept.to_string()).unwrap();
            new
        };
        assert_eq!(look_back(&kept, &mine), None, "nada que devolver");
        let s = put(&mut kept, &mine, Light.apply(&mine));
        let s = put(&mut kept, &s, Music.apply(&s));
        // "Al enchufar, Notchi" borraba lo del usuario para siempre.
        let mut s = put(&mut kept, &s, Notchi.apply(&s));
        assert_eq!(s.style, Settings::default().style);
        s.scale = 1.2;
        let back = look_back(&kept, &s).unwrap();
        assert_eq!(
            back,
            Settings {
                scale: 1.2,
                ..mine.clone()
            }
        );
        assert_eq!(look_back(&kept, &back), None);
        // Lo que el usuario tocó después es suyo, y también para la siguiente.
        s.choose_style(Style::Smoke);
        let back = look_back(&kept, &s).unwrap();
        assert_eq!((back.style, back.closed.left), (Style::Smoke, mine.closed.left));
        let s2 = put(&mut kept, &s, Light.apply(&s));
        assert_eq!(look_back(&kept, &s2).unwrap().style, Style::Smoke);
    }

    #[test]
    fn a_look_written_by_hand_changes_nothing_else() {
        let s = all_changed();
        for kept in [
            serde_json::json!({"rules_ok": [["mala"], ["una regla"]], "rules": [true, false], "nada": [1, 2]}),
            serde_json::json!({"style": 3, "mascot": [], "scale": [null]}),
            serde_json::json!({"mascot": [[], s.mascot]}),
            serde_json::json!([1, 2]),
            Json::Null,
        ] {
            let back = look_back(&kept, &s).unwrap_or_else(|| s.clone());
            assert_eq!((back.rules, &back.rules_ok), (s.rules, &s.rules_ok), "{kept}");
        }
    }

    #[test]
    fn approved_rules_never_travel() {
        let mine = all_changed();
        let file = export(&mine);
        assert!(!file.contains("una regla"), "llevan rutas de este PC");
        // Un archivo que las trae no da por buena ninguna, ni quita las de aquí.
        let hostile = file.replace("\"rules_ok\": []", "\"rules_ok\": [\"mala\"]");
        assert!(hostile.contains("mala"));
        assert_eq!(import(hostile.as_bytes(), &mine).unwrap().rules_ok, ["una regla"]);
        assert!(import(hostile.as_bytes(), &Settings::default()).unwrap().rules_ok.is_empty());
    }

    #[test]
    fn undo_returns_only_what_changed() {
        let mut s = all_changed();
        let before = s.clone();
        let changed = reset_section(&mut s, Section::Display);
        assert_eq!(s.scale, 1.0);
        assert_eq!(s.displays, Default::default());
        // Después de restablecer se toca otra cosa: se queda.
        s.pomodoro.focus_min = 10;
        undo(&mut s, &before, &changed);
        assert_eq!(s.scale, 1.4);
        assert_eq!(s.displays, before.displays);
        assert_eq!(s.pomodoro.focus_min, 10);
    }

    #[test]
    fn undoing_a_deleted_counter_touches_nothing_else() {
        let make = |id: u32, name: &str| Counter {
            id,
            name: name.into(),
            ..Default::default()
        };
        let mut before = Settings::default();
        before.counters = vec![make(5, "Té"), make(7, "Café"), make(9, "Pan")];
        before.closed.left = Piece::Counter(7);
        before.closed.right = Piece::Counter(7);
        before.closed.while_music.piece = Piece::Counter(7);
        before.closed.formats.set(Piece::Counter(7), Format::OfTotal);
        let mut s = before.clone();
        s.counters.remove(1);
        let mut s = s.sanitized();
        assert_eq!(s.closed.left, Piece::Nothing);
        // Después: otro contador, un cambio en uno de antes y el notch cerrado.
        s.counters.push(make(11, "Pastillas"));
        s.counters[0].goal = 4;
        s.closed.left = Piece::Counter(11);
        s.closed.center = Piece::Date;
        let mut want = s.clone();
        want.counters.insert(1, make(7, "Café"));
        want.closed.right = Piece::Counter(7);
        want.closed.while_music.piece = Piece::Counter(7);
        want.closed.formats.set(Piece::Counter(7), Format::OfTotal);
        assert_eq!(s.closed.formats, Default::default(), "se va con él");
        assert_eq!(put_back_counter(&mut s, &before), Some(1));
        assert_eq!(s, want);
        // Ya está: no se repite.
        assert_eq!(put_back_counter(&mut s, &before), None);
        assert_eq!(s, want);
        // Sin sitio, no se hace ni quita ninguno.
        let mut full = before.clone();
        full.counters = (20..20 + COUNTERS_MAX as u32).map(|i| make(i, "x")).collect();
        let was = full.clone();
        assert_eq!(put_back_counter(&mut full, &before), None);
        assert_eq!(full, was);
    }

    #[test]
    fn undoing_a_preset_touches_no_other() {
        use crate::pomodoro::{delete_preset, save_preset};
        use crate::settings::PomodoroSettings;
        let make = |focus_min: u32| PomodoroSettings {
            focus_min,
            ..Default::default()
        };
        // Lo de ahora es el 41: se borra, y después se guarda otro.
        let mut before = Settings::default();
        before.pomodoro_presets = vec![make(40), make(41), make(42)];
        before.pomodoro = make(41);
        let mut s = before.clone();
        assert!(delete_preset(&mut s));
        s.pomodoro = make(43);
        assert!(save_preset(&mut s));
        let mut want = s.clone();
        want.pomodoro_presets.insert(1, make(41));
        assert!(undo_preset(&mut s, &before));
        assert_eq!(s, want);
        // Ya está: no se repite.
        assert!(undo_preset(&mut s, &before));
        assert_eq!(s, want);
        // Sin sitio, no se hace ni quita ninguno.
        let mut full = before.clone();
        full.pomodoro_presets = (50..50 + PRESETS_MAX as u32).map(make).collect();
        let was = full.clone();
        assert!(!undo_preset(&mut full, &before));
        assert_eq!(full, was);
        // Guardar uno y deshacerlo quita solo ese, aunque ya no sea lo de ahora.
        let mut before = Settings::default();
        before.pomodoro_presets = vec![make(40), make(42)];
        before.pomodoro = PomodoroSettings { sound: false, ..make(41) };
        let mut s = before.clone();
        assert!(save_preset(&mut s));
        s.pomodoro_presets.remove(0);
        s.pomodoro_presets.push(make(44));
        s.pomodoro = make(44);
        let mut want = s.clone();
        want.pomodoro_presets = vec![make(42), make(44)];
        assert!(undo_preset(&mut s, &before));
        assert_eq!(s, want);
        assert!(undo_preset(&mut s, &before));
        assert_eq!(s, want);
    }

    #[test]
    fn export_and_import_round_trip() {
        let s = all_changed();
        let text = export(&s);
        assert!(text.trim_start().starts_with("{\n  \"notchi\": \"settings\""), "{}", &text[..40]);
        let back = import(text.as_bytes(), &s).unwrap();
        assert_eq!(back, s);
        // Con el BOM del Bloc de notas, igual.
        let bom = format!("\u{feff}{text}");
        assert_eq!(import(bom.as_bytes(), &s).unwrap(), s);
        // Un settings.json tal cual (sin marca) también vale.
        let plain = serde_json::to_string(&s).unwrap();
        assert_eq!(import(plain.as_bytes(), &s).unwrap(), s);
    }

    #[test]
    fn a_broken_newer_foreign_or_huge_file_changes_nothing() {
        let _es = scoped(Lang::ES);
        let now = all_changed();
        let cases: Vec<(Vec<u8>, ImportError)> = vec![
            (b"{\"notchi\": \"settings\", \"scale\": 1.2".to_vec(), ImportError::Broken),
            (vec![0xff, 0xfe, 0x00, 0x7b], ImportError::Broken),
            (b"".to_vec(), ImportError::Broken),
            (b"[1, 2, 3]".to_vec(), ImportError::Foreign),
            (b"{\"theme\": \"dark\", \"language\": \"es\"}".to_vec(), ImportError::Foreign),
            (b"{\"notchi\": \"skin\", \"settings_version\": 6}".to_vec(), ImportError::Foreign),
            (b"\"settings\"".to_vec(), ImportError::Foreign),
            (
                b"{\"notchi\": \"settings\", \"settings_version\": 99, \"scale\": 1.2}".to_vec(),
                ImportError::Newer(99),
            ),
            (vec![b' '; IMPORT_MAX + 1], ImportError::TooBig),
        ];
        for (bytes, want) in cases {
            let got = import(&bytes, &now);
            assert_eq!(got, Err(want.clone()));
            assert!(!want.message().is_empty());
        }
        assert!(ImportError::Newer(99).message().contains("99"));
        let _en = scoped(Lang::EN);
        assert!(ImportError::Foreign.message().starts_with("Not imported"));
    }

    #[test]
    fn an_older_file_is_migrated() {
        // Uno de la versión 3 con el Líquido: como settings.json, pasa a
        // ocultarse en capturas (D118) y lo que falta toma su valor de serie.
        let old = br#"{"settings_version": 3, "style": "Liquid", "scale": 1.2, "pomodoro": {"focus_min": 999}}"#;
        let s = import(old, &Settings::default()).unwrap();
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        assert!(s.hide_in_capture);
        assert_eq!(s.scale, 1.2);
        assert_eq!(s.pomodoro.focus_min, 120, "acotado");
        assert_eq!(s.water, Settings::default().water);
        // Un campo imposible toma el de serie sin rechazar el archivo.
        let odd = br#"{"notchi": "settings", "settings_version": 6, "mascot": "maybe", "minimal": true}"#;
        let s = import(odd, &Settings::default()).unwrap();
        assert!(s.mascot && s.minimal);
    }

    #[test]
    fn autostart_does_not_travel() {
        let mut other = Settings::default();
        other.autostart = true;
        other.autostart_asked = false;
        let mine = all_changed();
        let s = import(export(&other).as_bytes(), &mine).unwrap();
        assert!(!s.autostart && s.autostart_asked, "se quedan los de este PC");
        assert!(
            s.welcome_done && s.look_offered == 7,
            "ni la bienvenida ni el aspecto ofrecido (D182)"
        );
    }

    #[test]
    fn resetting_the_resources_section_puts_everything_back() {
        // Todas sus claves, también las que solo salen con dos gráficas.
        let mut s: Settings = serde_json::from_str(
            r#"{"pages": {"resources": true}, "resources": {"view": "rings", "show": ["disk"], "every_s": 5, "closed_every_s": 30,
                "keep_measuring": true, "net_bits": true, "warn": false, "warn_load": 50, "warn_memory": 55, "warn_space": 60,
                "gpu": "X", "disk": "D", "net": "Y"}}"#,
        )
        .unwrap();
        reset_section(&mut s, Section::Resources);
        assert_eq!(s.resources, Default::default());
        assert!(!s.pages.resources);
    }

    #[test]
    fn the_version_seen_is_of_this_pc_and_the_option_is_a_setting() {
        // D200: ni Restablecer ni importar repiten las novedades ni las dan
        // por vistas; la opción se restablece, se exporta y se importa.
        let mine = all_changed();
        let mut other = Settings::default();
        other.news_seen = "9.9.9".into();
        let s = import(export(&other).as_bytes(), &mine).unwrap();
        assert_eq!((s.news_seen.as_str(), s.news_on_update), ("0.3.0", true));
        let s = import(export(&mine).as_bytes(), &other).unwrap();
        assert_eq!((s.news_seen.as_str(), s.news_on_update), ("9.9.9", false));
        let mut s = mine.clone();
        assert_eq!(reset_section(&mut s, Section::About), ["news_on_update"]);
        assert_eq!((s.news_seen.as_str(), s.news_on_update), ("0.3.0", true));
    }

    #[test]
    fn a_broken_file_without_a_copy_counts_as_seen() {
        // No se sabe si ya se vieron: no salen (D200). Con copia, manda ella.
        let dir = TestDir::new("news-broken");
        let path = dir.join("settings.json");
        std::fs::write(&path, "{ roto").unwrap();
        let (s, out) = load(&path);
        assert!(matches!(out, crate::store::LoadOutcome::Recovered(_)));
        assert_eq!(s.news_seen, crate::news::VERSION);
        std::fs::write(&path, "{ roto").unwrap();
        std::fs::write(crate::store::backup_path(&path), r#"{"settings_version":20,"scale":1.2}"#).unwrap();
        let (s, _) = load(&path);
        assert_eq!((s.scale, s.news_seen.as_str()), (1.2, ""));
        // Sin archivo es otra cosa: una instalación nueva.
        let (s, out) = load(&dir.join("no.json"));
        assert_eq!((s, out), (Settings::default(), crate::store::LoadOutcome::Missing));
    }

    #[test]
    fn all_rows_cover_every_key_once() {
        let rows = all_rows();
        let fine = fine_keys();
        for k in &fine {
            let n = rows.iter().filter(|e| e.keys.contains(k)).count();
            assert_eq!(n, 1, "{k} está en {n} filas");
        }
        // Sin enlaces ni filas sin claves; el cristal, campo a campo.
        assert!(rows.iter().all(|e| !e.keys.is_empty()));
        assert!(entry("set.glass").is_some_and(|g| !rows.iter().any(|e| e.id == g.id)));
        assert!(rows.iter().any(|e| e.id == "set.liquid.blur"));
        // La página Agua sale una vez, con la fila de Páginas.
        assert!(rows.iter().any(|e| e.id == "set.page.water"));
        assert!(!rows.iter().any(|e| e.id == "set.water.page"));
        // Por secciones, en su orden.
        let order: Vec<usize> = rows
            .iter()
            .map(|e| Section::ALL.iter().position(|s| *s == e.section).unwrap())
            .collect();
        assert!(order.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn a_list_of_displays_that_is_not_used_is_no_change() {
        let row = entry("set.monitor").unwrap();
        let mut s = Settings::default();
        s.displays.only(DisplayRef {
            id: "id".into(),
            name: "D2".into(),
        });
        assert!(changed(row, &s));
        // De vuelta a la principal, la lista espera, pero todo está de serie.
        s.displays.show = Show::Main;
        assert!(!s.displays.chosen.is_empty() && !changed(row, &s));
        s.displays.show = Show::All;
        assert!(changed(row, &s));
    }

    /// Un ajuste como los demás (D355): se restablece y se deshace, viaja en el
    /// archivo exportado y sale en "Todos los ajustes" y en el buscador. Los
    /// perfiles no lo tocan.
    #[test]
    fn the_notch_on_several_displays_is_a_setting_like_the_others() {
        let _es = scoped(Lang::ES);
        let one = |id: &str, name: &str| DisplayRef {
            id: id.into(),
            name: name.into(),
        };
        let mut s = Settings::default();
        s.displays.show = Show::Chosen;
        s.displays.chosen = vec![one("A", "D1"), one("C", "D3")];
        s.displays.alerts = AlertsOn::Fixed;
        s.displays.alerts_on = Some(one("C", "D3"));
        assert_eq!(import(export(&s).as_bytes(), &Settings::default()).unwrap().displays, s.displays);
        let (rows, alerts) = (all_rows(), entry("set.monitor.alerts").unwrap());
        for id in ["set.monitor", "set.monitor.alerts"] {
            assert!(rows.iter().any(|e| e.id == id), "{id}");
        }
        assert_eq!(shown_value(entry("set.monitor.several").unwrap(), &s), "D1, D3");
        assert_eq!(shown_value(alerts, &s), "D3");
        assert!(editable(alerts) && changed(alerts, &s) && !changed(alerts, &Settings::default()));
        let found = crate::settings_search::search("experimental", &s, false);
        assert_eq!(found.iter().map(|e| e.id).collect::<Vec<_>>(), ["set.monitor.several"]);
        for p in crate::profiles::Profile::ALL {
            assert_eq!(p.apply(&s).displays, s.displays, "{p:?}");
        }
        let before = s.clone();
        let changed = reset_section(&mut s, Section::Display);
        assert_eq!(s.displays, Default::default());
        undo(&mut s, &before, &changed);
        assert_eq!(s, before);
        reset_all(&mut s);
        assert_eq!(s.displays, Default::default());
    }

    #[test]
    fn values_are_written_like_their_rows() {
        let _es = scoped(Lang::ES);
        let s = all_changed();
        let row = |id: &str| entry(id).unwrap();
        assert_eq!(shown_value(row("set.mascot"), &s), "Desactivado");
        assert_eq!(shown_value(row("set.pomo.focus"), &s), "50 min");
        assert_eq!(shown_value(row("set.monitor"), &s), "\\\\.\\DISPLAY2");
        assert_eq!(shown_value(row("set.monitor"), &Settings::default()), "La principal");
        let mut every = s.clone();
        every.displays.show = Show::All;
        assert_eq!(shown_value(row("set.monitor"), &every), "Todas");
        assert_eq!(shown_value(row("set.style"), &s), "Líquido");
        assert_eq!(shown_value(row("set.version"), &s), SETTINGS_VERSION.to_string());
        assert!(shown_value(row("set.page.order"), &s).starts_with("Música y vídeo, Pomodoro"));
        assert_eq!(shown_value(row("set.dev.show"), &s), "Ninguno");
        assert_eq!(shown_value(row("set.music.players"), &s), "Ninguno");
        let mut heard = s.clone();
        let edge = crate::players::Player {
            app: "MSEdge".into(),
            name: "Edge".into(),
        };
        crate::players::set_use(&mut heard.players, &edge, crate::players::Use::Never);
        assert_eq!(shown_value(row("set.music.players"), &heard), "Edge: Nunca");
        reset_section(&mut heard, Section::Music);
        assert!(heard.players.is_empty());
        // Los preajustes propios y la lista de las tareas nuevas (D181).
        assert_eq!(shown_value(row("set.pomo.mine"), &s), "Ninguno");
        let mut p = s.clone();
        p.pomodoro_presets.push(p.pomodoro.clone());
        assert_eq!(shown_value(row("set.pomo.mine"), &p), "1 guardado");
        assert_eq!(shown_value(row("set.todo.list"), &s), "La primera");
        // Ni un grupo entero ni un texto salen como en el archivo.
        for e in crate::settings_schema::entries() {
            let v = shown_value(e, &s);
            assert!(!v.contains(['{', '"']), "{}: {v}", e.id);
        }
        assert!(changed(row("set.mascot"), &s));
        assert!(!changed(row("set.pomo.short"), &s));
        assert!(!editable(row("set.monitor")) && !editable(row("set.version")));
        assert!(editable(row("set.mascot")) && editable(row("set.liquid.blur")) && editable(row("set.language")));
        let sub = all_row_subtitle(row("set.mascot"), &s);
        assert_eq!(sub, "mascot · De serie: Activado");
        let sub = all_row_subtitle(row("set.liquid.blur"), &s);
        assert!(sub.starts_with("liquid_glass.blur · 200 %"), "{sub}");
        // Un deslizador con explicación fija enseña su medida, no el texto.
        let sub = all_row_subtitle(row("set.skin.shoulders"), &s);
        assert_eq!(sub, "skin.shoulders · 22 dp · De serie: 22 dp");
        let _en = scoped(Lang::EN);
        assert_eq!(all_row_subtitle(row("set.mascot"), &s), "mascot · Default: On");
    }
}
