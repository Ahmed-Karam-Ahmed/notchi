//! Las unidades del agua (D173): litros, onzas o tazas (D195). `data.json` guarda siempre
//! ml; lo demás del Agua es lo de cualquier contador (`counter`, D194).

use crate::locale::Measure;

/// Mililitros en una onza líquida de EE. UU., en una imperial y en una taza (la
/// de las etiquetas de alimentos: la de 250 ml no la usa casi nadie que mida en
/// tazas, y así un vaso de siempre es una).
const ML_PER_US_FL_OZ: f64 = 29.573_529_562_5;
const ML_PER_IMPERIAL_FL_OZ: f64 = 28.413_062_5;
const ML_PER_CUP: f64 = 240.0;

/// Un número con hasta `max` decimales, sin los ceros sobrantes: `"1,5"`.
fn trimmed(f: &crate::locale::Formats, v: f64, max: usize) -> String {
    let s = format!("{v:.max$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        &s
    };
    let decimals = s.split_once('.').map_or(0, |(_, d)| d.len());
    f.decimal(s.parse().unwrap_or(v), decimals)
}

/// Lo bebido o el objetivo: "0,25 L", "1,5 L", "2 L"; con las unidades de
/// EE. UU., "8.5 fl oz", "51 fl oz" (D173). `data.json` sigue en ml.
pub fn fmt_volume(ml: u32) -> String {
    let f = crate::locale::current();
    match f.measure {
        Measure::Metric => format!("{} L", trimmed(&f, ml as f64 / 1000.0, 2)),
        m => not_metric(&f, m, ml),
    }
}

/// [`fmt_volume`] o, con `Thing::WaterAmount`, siempre en mililitros o solo por
/// debajo del litro. En onzas y en tazas no hay más que una forma.
pub fn fmt_volume_as(ml: u32, how: usize) -> String {
    match how {
        1 => fmt_amount(ml),
        2 if ml < 1_000 => fmt_amount(ml),
        _ => fmt_volume(ml),
    }
}

/// Una cantidad de Configuración (un trago, el objetivo): "250 ml", u
/// onzas con las unidades de EE. UU.
pub fn fmt_amount(ml: u32) -> String {
    let f = crate::locale::current();
    match f.measure {
        Measure::Metric => format!("{} ml", f.int(ml as u64)),
        m => not_metric(&f, m, ml),
    }
}

/// Onzas o tazas, con un decimal por debajo de 10 y enteras desde ahí.
#[inline(never)]
fn not_metric(f: &crate::locale::Formats, m: Measure, ml: u32) -> String {
    let each = match m {
        Measure::Cups => ML_PER_CUP,
        Measure::Imperial => ML_PER_IMPERIAL_FL_OZ,
        _ => ML_PER_US_FL_OZ,
    };
    let v = ml as f64 / each;
    let n = if v < 9.95 { trimmed(f, v, 1) } else { f.int(v.round() as u64) };
    if m == Measure::Cups {
        // El plural, de lo que se lee: "1 taza" también con 250 ml.
        return crate::tn!("{v} cup", "{v} cups", if (0.95..1.05).contains(&v) { 1 } else { 2 }, v = n);
    }
    crate::tf!("{n} fl oz", n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fmt_liters_trims_zeros() {
        assert_eq!(fmt_volume(250), "0,25 L");
        assert_eq!(fmt_volume(750), "0,75 L");
        assert_eq!(fmt_volume(1500), "1,5 L");
        assert_eq!(fmt_volume(2000), "2 L");
    }

    #[test]
    fn liters_use_a_decimal_point_in_english() {
        let _en = crate::i18n::scoped(crate::i18n::Lang::EN);
        assert_eq!(fmt_volume(1500), "1.5 L");
        assert_eq!(fmt_volume(250), "0.25 L");
    }

    #[test]
    fn us_units_write_fluid_ounces() {
        use crate::locale::{scoped, Formats, Overrides};
        let _en = crate::i18n::scoped(crate::i18n::Lang::EN);
        let _us = scoped(Formats::en_us().with_overrides(&Overrides {
            measure: Some(Measure::Us),
            ..Default::default()
        }));
        assert_eq!(fmt_volume(250), "8.5 fl oz");
        assert_eq!(fmt_volume(1500), "51 fl oz");
        assert_eq!(fmt_amount(50), "1.7 fl oz");
        assert_eq!(fmt_amount(2000), "68 fl oz");
        assert_eq!(fmt_volume(0), "0 fl oz");
    }

    #[test]
    fn metric_amounts_keep_their_millilitres() {
        assert_eq!(fmt_amount(250), "250 ml");
        assert_eq!(fmt_amount(1500), "1500 ml");
        let _en = crate::i18n::scoped(crate::i18n::Lang::EN);
        assert_eq!(fmt_amount(1500), "1,500 ml");
    }

    #[test]
    fn imperial_ounces_and_cups() {
        use crate::locale::{scoped, Formats, Overrides};
        let _en = crate::i18n::scoped(crate::i18n::Lang::EN);
        let with = |m| {
            scoped(Formats::en_us().with_overrides(&Overrides {
                measure: Some(m),
                ..Default::default()
            }))
        };
        {
            let _uk = with(Measure::Imperial);
            assert_eq!(fmt_volume(250), "8.8 fl oz");
            assert_eq!(fmt_amount(1500), "53 fl oz");
        }
        let _cups = with(Measure::Cups);
        assert_eq!(fmt_volume(250), "1 cup");
        assert_eq!(fmt_volume(2000), "8.3 cups");
        assert_eq!(fmt_amount(120), "0.5 cups");
        assert_eq!(fmt_amount(5000), "21 cups");
        assert_eq!(fmt_volume(0), "0 cups");
    }
}
