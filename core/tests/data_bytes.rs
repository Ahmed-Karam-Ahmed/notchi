//! Los bytes de `data.json` (D600): el almacén de muestra
//! (`data/sample.in.json`) tal como lo escribe la app, compacto.

mod common;

use notchi_core::pomodoro::Pomodoro;
use notchi_core::settings::PomodoroSettings;
use notchi_core::store::{parse_json, Store, STORE_VERSION};
use notchi_core::timer::Timer;
use serde_json::Value;

/// Como la app: `parse_json`, migrado y `serde_json::to_vec`.
fn rewrite(text: &str) -> Vec<u8> {
    serde_json::to_vec(&parse_json::<Store>(text).unwrap().migrated()).unwrap()
}

/// Compara con la referencia y exige que releer y reescribir no cambie nada.
fn check(name: &str, out: &[u8]) {
    common::check(&format!("data/ref/{name}"), out);
    assert_eq!(rewrite(std::str::from_utf8(out).unwrap()), out, "{name}: releer cambia bytes");
}

#[test]
fn an_empty_store_bytes() {
    check("default.json", &serde_json::to_vec(&Store::default()).unwrap());
}

#[test]
fn a_full_store_bytes() {
    let input = include_str!("data/sample.in.json");
    let out = rewrite(input);
    check("sample.json", &out);
    // Nada de la muestra se pierde ni se corrige al leerla.
    let value = |b: &[u8]| serde_json::from_slice::<Value>(b).unwrap();
    assert_eq!(value(&out), value(input.as_bytes()));
}

/// Lo que cuenta: el `timer` de la muestra sale igual del código que lo guarda.
#[test]
fn the_sample_timer_is_what_the_app_saves() {
    let store: Store = parse_json(include_str!("data/sample.in.json")).unwrap();
    let mut p = Pomodoro::new(PomodoroSettings::default());
    let t = Timer::load(&store.timer, &mut p, 1_766_500_100.0, false);
    assert_eq!(t.save(&p), store.timer);
}

/// Lo que pasa hoy al leer un `data.json` raro.
#[test]
fn odd_data_files() {
    let empty = serde_json::to_vec(&Store::default()).unwrap();
    let empty = std::str::from_utf8(&empty).unwrap();
    // Una lista en la raíz se lee por posición; una versión o una página que
    // no lo son, se olvidan sin más.
    for same in ["[]", "{}", r#"{"version":"8"}"#, r#"{"last_page":3,"future":1}"#, r#"{"shelf":[]}"#] {
        assert_eq!(rewrite(same), empty.as_bytes(), "{same}");
    }
    assert_eq!(parse_json::<Store>("[3]").unwrap().version, 3);
    assert_eq!(parse_json::<Store>("[3]").unwrap().migrated().version, STORE_VERSION);
    for bad in [
        "5",
        r#"{"version":8,"version":8}"#,
        r#"{"todo":5}"#,
        r#"{"todo":{"tasks":5}}"#,
        r#"{"counts":{}}"#,
    ] {
        assert!(parse_json::<Store>(bad).is_err(), "{bad}");
    }
}
