//! Lo que pasa HOY al leer un `settings.json` raro (D600): se fija para que
//! rehacer la lectura no cambie ningún caso. Algunas de estas conductas no se
//! buscaron (las listas leídas por posición); cambiarlas es una decisión, no
//! un efecto de refactorizar.
//!
//! Ya fijados en `core/src`: nombre de `hover` desconocido y tipos
//! equivocados sueltos (`an_impossible_value_falls_back_to_default`), clave
//! desconocida de una versión más nueva
//! (`a_file_from_a_newer_version_is_recognised`), el cristal con basura
//! (`glass_prefs_survive_garbage`), los enums por su nombre
//! (`simple_enums_read_back_by_their_serde_name`) y el acotado
//! (`sanitize_clamps_every_number`).

use notchi_core::addon;
use notchi_core::settings::{Settings, SETTINGS_VERSION};
use notchi_core::settings_edit::{from_json, json, to_pretty};
use notchi_core::store::parse_json;
use serde_json::{json, Value};

fn parse(text: &str) -> Result<Settings, String> {
    parse_json::<Settings>(text)
}

fn read(text: &str) -> Settings {
    parse(text).unwrap_or_else(|e| panic!("{text}: {e}"))
}

/// Las claves de primer nivel que no valen como en `legacy()`.
fn not_legacy(s: &Settings) -> Vec<String> {
    let (stock, now) = (json(&Settings::legacy()), json(s));
    let now = now.as_object().unwrap();
    now.iter()
        .filter(|(k, v)| &stock[k.as_str()] != *v)
        .map(|(k, _)| k.clone())
        .collect()
}

#[test]
fn a_version_that_is_not_a_u32_makes_the_whole_file_unreadable() {
    for bad in [r#""27""#, "27.0", "-1", "null", "4294967296"] {
        let text = format!(r#"{{"settings_version":{bad},"scale":1.2}}"#);
        assert!(parse(&text).is_err(), "{text}");
    }
    let _alone = addon::scoped(false);
    assert_eq!(read(r#"{"minimal":true}"#).settings_version, SETTINGS_VERSION, "sin la clave");
}

#[test]
fn a_root_that_is_neither_object_nor_list_is_unreadable() {
    for bad in ["5", r#""x""#, "null", "true", ""] {
        assert!(parse(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn a_root_list_is_read_field_by_field_in_order() {
    let _alone = addon::scoped(false);
    assert_eq!(read("[]"), Settings::legacy());
    let s = read("[3,false,true]");
    assert_eq!((s.settings_version, s.autostart, s.autostart_asked), (3, false, true));
    assert_eq!(not_legacy(&s), ["autostart", "autostart_asked", "settings_version"]);
}

#[test]
fn a_repeated_key_fails_only_for_a_known_one_at_the_root() {
    let _alone = addon::scoped(false);
    for bad in [r#"{"scale":1.2,"scale":1.4}"#, r#"{"monitor":null,"monitor":null}"#] {
        assert!(parse(bad).unwrap_err().starts_with("duplicate field"), "{bad}");
    }
    assert_eq!(read(r#"{"nope":1,"nope":2}"#), Settings::legacy());
    // Dentro de un grupo pasa antes por `Value`: gana la última.
    assert_eq!(read(r#"{"pomodoro":{"focus_min":30,"focus_min":40}}"#).pomodoro.focus_min, 40);
    assert_eq!(read(r#"{"skin":{"name":"a","name":"b"}}"#).skin.name, "b");
}

#[test]
fn an_unreadable_group_takes_the_old_values_and_costs_nothing_else() {
    let _alone = addon::scoped(false);
    let groups = [
        "rusty",
        "displays",
        "desktops",
        "resources",
        "pomodoro",
        "water",
        "pages",
        "notices",
        "huds",
        "alerts",
        "open_close",
        "actions",
        "closed",
        "formats",
        "todo",
        "frost_glass",
        "liquid_glass",
        "skin",
        "devices",
        "battery_saver",
        "limits",
        "shown_as",
        "pomodoro_presets",
        "counters",
        "rules_ok",
    ];
    for bad in ["5", r#""x""#, "true", "null"] {
        for g in groups {
            let s = read(&format!(r#"{{"{g}":{bad},"minimal":true}}"#));
            assert_eq!(not_legacy(&s), ["minimal"], "{g}: {bad}");
        }
    }
}

#[test]
fn a_group_written_as_a_list_is_read_in_field_order_by_some() {
    let _alone = addon::scoped(false);
    let s = read(r#"{"pomodoro":[50,7],"battery_saver":[true]}"#);
    assert_eq!((s.pomodoro.focus_min, s.pomodoro.short_min, s.pomodoro.long_min), (50, 7, 15));
    assert!(s.battery_saver.glass && s.battery_saver.resources);
    // Un elemento del tipo equivocado en un campo tolerante toma su valor.
    assert_eq!(read(r#"{"pomodoro":["a"]}"#).pomodoro, Settings::legacy().pomodoro);
}

#[test]
fn one_wrong_item_empties_a_list_of_texts() {
    let _alone = addon::scoped(false);
    let s = read(r#"{"devices":{"hidden":["a",1],"enabled":true},"rules_ok":[1,"a"]}"#);
    assert!(s.devices.enabled && s.devices.hidden.is_empty() && s.rules_ok.is_empty());
    // El orden de las páginas, en cambio, salta lo que no entiende.
    assert_eq!(read(r#"{"pages":{"order":[1,"todo"]}}"#).pages.order.keys()[0], "todo");
}

#[test]
fn an_unknown_key_is_read_and_not_written_back() {
    let _alone = addon::scoped(false);
    let s = read(r#"{"future":{"a":1},"pomodoro":{"later":2}}"#).sanitized();
    assert_eq!(to_pretty(&s).unwrap(), to_pretty(&Settings::legacy().sanitized()).unwrap());
}

#[test]
fn unknown_names_fall_back_but_the_language_tag_is_kept() {
    let _alone = addon::scoped(false);
    let s = read(
        r#"{"style":"Nope","time_format":"x","todo":{"show":"x"},"open_close":{"close":"x","page":"x"},
            "actions":{"wheel":"x","right_click":"x"},"closed":{"width":"zzz","left":"zzz"},"language":"xx-YY"}"#,
    );
    // Una pieza desconocida es Nada, no la de serie; un clic desconocido, sí
    // la de serie.
    assert_eq!(not_legacy(&s), ["closed", "language"]);
    assert_eq!(json(&s)["closed"]["left"], "nothing");
    assert_eq!(json(&s)["closed"]["width"], "auto");
    assert_eq!(s.language, "xx-YY");
}

#[test]
fn numbers_out_of_range_saturate_on_reading_and_clamp_on_sanitizing() {
    let _alone = addon::scoped(false);
    let s = read(
        r#"{"scale":99,"mascot_after_s":100,"water":{"goal_ml":1,"from_hour":300,"to_hour":2},
            "pomodoro":{"focus_min":99999999999,"short_min":0},"todo":{"snooze_min":-3},
            "devices":{"low_threshold":900},"limits":{"shelf":1}}"#,
    );
    let seen = |s: &Settings| {
        json!([
            s.scale,
            s.mascot_after_s,
            s.water.goal_ml,
            s.water.from_hour,
            s.water.to_hour,
            s.pomodoro.focus_min,
            s.pomodoro.short_min,
            s.todo.snooze_min,
            s.devices.low_threshold,
            json(s)["limits"]["shelf"]
        ])
    };
    // Un negativo no es un número sin signo: toma el de serie al leer.
    assert_eq!(seen(&s), json!([99.0, 100, 1, 255, 2, u32::MAX, 0, 10, 255, 1]));
    assert_eq!(seen(&s.sanitized()), json!([1.6f32, 90, 250, 2, 24, 120, 1, 10, 50, 25]));
}

#[test]
fn a_scale_that_is_too_big_for_f32_or_not_a_number() {
    let _alone = addon::scoped(false);
    assert!(parse(r#"{"scale":1e999}"#).is_err());
    let s = read(r#"{"scale":1e39}"#);
    assert!(s.scale.is_infinite() && json(&s)["scale"] == Value::Null);
    assert_eq!(s.sanitized().scale, 1.0);
    assert_eq!(read(r#"{"scale":"2"}"#).scale, 1.0);
}

#[test]
fn an_f32_is_written_short_in_the_file_and_long_as_a_value() {
    let _alone = addon::scoped(false);
    let s = read(r#"{"scale":0.8}"#).sanitized();
    let text = String::from_utf8(to_pretty(&s).unwrap()).unwrap();
    assert!(text.contains("\n  \"scale\": 0.8,\n"), "{text}");
    // Por `Value` pasa a f64; al volver a `Settings` es el mismo f32.
    assert_eq!(json(&s)["scale"].to_string(), "0.800000011920929");
    let back = from_json(&json(&s)).unwrap();
    assert_eq!(to_pretty(&back).unwrap(), to_pretty(&s).unwrap());
}
