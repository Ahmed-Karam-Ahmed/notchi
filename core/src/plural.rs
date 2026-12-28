//! Las formas de plural de cada idioma (internacionalización, fase 1): las
//! categorías de CLDR (`zero`, `one`, `two`, `few`, `many`, `other`) y qué
//! categoría toca a cada número entero. Notchi solo cuenta cosas enteras
//! (elementos, tareas, minutos), así que las reglas se escriben para enteros
//! (`v = 0`, `f = 0`, `e = 0` en la notación de CLDR).
//!
//! Cada regla es una familia de idiomas; la tabla de idiomas
//! (`locales/_langs.json`) dice cuál usa cada uno. Las reglas son las de
//! CLDR 44 (`plurals.xml`) y los tests llevan sus ejemplos.

names! {
    /// Una categoría de plural de CLDR, en el orden en que se guardan en el
    /// catálogo y con el nombre que llevan en él.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Category {
        Zero = "zero",
        One = "one",
        Two = "two",
        Few = "few",
        Many = "many",
        Other = "other",
    }
}

impl Category {
    /// Su posición en una entrada de plural del catálogo.
    pub fn index(self) -> usize {
        self as usize
    }
}

/// Una familia de reglas de plural. El nombre es el de un idioma que la usa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluralRule {
    /// Sin plural: japonés, chino, coreano, tailandés, vietnamita, indonesio,
    /// malayo, jemer.
    Other,
    /// `one` solo el 1: inglés, alemán, neerlandés, sueco, noruego, danés,
    /// finés, estonio, griego, búlgaro, húngaro, turco, georgiano, albanés,
    /// afrikáans, gallego, euskera, suajili, tamil, telugu, malabar, urdu,
    /// maratí, kazajo, uzbeko, azerbaiyano.
    One,
    /// `one` el 0 y el 1: hindi, bengalí, persa, guyaratí, canarés, panyabí,
    /// armenio.
    ZeroOne,
    /// `one` el 1 y `many` los millones exactos: español, italiano, catalán,
    /// portugués de Portugal.
    Spanish,
    /// `one` el 0 y el 1 y `many` los millones exactos: francés, portugués
    /// de Brasil.
    French,
    /// Ruso, ucraniano, bielorruso.
    Russian,
    Polish,
    /// Checo y eslovaco.
    Czech,
    Arabic,
    Hebrew,
    Lithuanian,
    Latvian,
    Romanian,
    /// Croata, serbio y bosnio.
    Croatian,
    Slovenian,
    /// Macedonio e islandés (iguales con enteros).
    Macedonian,
    Filipino,
}

impl PluralRule {
    /// Las categorías que puede dar con un entero, y siempre `other` (CLDR
    /// la pide en todos los idiomas, y el catálogo cae en ella).
    pub fn categories(self) -> &'static [Category] {
        use Category::*;
        match self {
            PluralRule::Other => &[Other],
            PluralRule::One | PluralRule::ZeroOne | PluralRule::Macedonian | PluralRule::Filipino => &[One, Other],
            PluralRule::Spanish | PluralRule::French => &[One, Many, Other],
            PluralRule::Russian | PluralRule::Polish => &[One, Few, Many, Other],
            PluralRule::Czech | PluralRule::Lithuanian | PluralRule::Romanian | PluralRule::Croatian => &[One, Few, Other],
            PluralRule::Arabic => &[Zero, One, Two, Few, Many, Other],
            PluralRule::Hebrew => &[One, Two, Other],
            PluralRule::Latvian => &[Zero, One, Other],
            PluralRule::Slovenian => &[One, Two, Few, Other],
        }
    }
}

/// La categoría de `n` con la regla `rule`: el primer caso que cumple.
pub fn category(rule: PluralRule, n: u64) -> Category {
    use Category::*;
    use PluralRule as R;
    let (n10, n100) = (n % 10, n % 100);
    let millions = n != 0 && n.is_multiple_of(1_000_000);
    // 1, 21, 31… y 2-4, 22-24…, sin los del 11 al 14.
    let ends_in_one = n10 == 1 && n100 != 11;
    let ends_in_few = (2..=4).contains(&n10) && !(12..=14).contains(&n100);
    let teens = (11..=19).contains(&n100);
    match rule {
        R::One | R::Spanish | R::Polish | R::Czech | R::Arabic | R::Hebrew | R::Romanian if n == 1 => One,
        R::ZeroOne | R::French if n <= 1 => One,
        R::Spanish | R::French if millions => Many,
        R::Russian | R::Croatian | R::Macedonian if ends_in_one => One,
        R::Russian | R::Polish | R::Croatian if ends_in_few => Few,
        R::Russian | R::Polish => Many,
        R::Czech if (2..=4).contains(&n) => Few,
        R::Romanian if n == 0 || (1..=19).contains(&n100) => Few,
        R::Arabic if n == 0 => Zero,
        R::Arabic | R::Hebrew if n == 2 => Two,
        R::Arabic if (3..=10).contains(&n100) => Few,
        R::Arabic if n100 >= 11 => Many,
        R::Lithuanian if n10 == 1 && !teens => One,
        R::Lithuanian if n10 >= 2 && !teens => Few,
        R::Latvian if n10 == 0 || teens => Zero,
        R::Latvian if n10 == 1 => One,
        R::Slovenian if n100 == 1 => One,
        R::Slovenian if n100 == 2 => Two,
        R::Slovenian if n100 == 3 || n100 == 4 => Few,
        R::Filipino if (1..=3).contains(&n) || !matches!(n10, 4 | 6 | 9) => One,
        _ => Other,
    }
}

#[cfg(test)]
mod tests {
    use super::Category::*;
    use super::*;

    /// Cada número de `ns` da `cat` con `rule` (ejemplos de CLDR 44).
    fn check(rule: PluralRule, cat: Category, ns: &[u64]) {
        for &n in ns {
            assert_eq!(category(rule, n), cat, "{rule:?} {n}");
            assert!(rule.categories().contains(&cat), "{rule:?} no anuncia {cat:?}");
        }
    }

    #[test]
    fn languages_without_plural_always_say_other() {
        check(PluralRule::Other, Other, &[0, 1, 2, 15, 100, 1000, 1_000_000]);
    }

    #[test]
    fn english_says_one_only_for_one() {
        check(PluralRule::One, One, &[1]);
        check(PluralRule::One, Other, &[0, 2, 16, 100, 1000, 1_000_000]);
    }

    #[test]
    fn hindi_says_one_for_zero_and_one() {
        check(PluralRule::ZeroOne, One, &[0, 1]);
        check(PluralRule::ZeroOne, Other, &[2, 17, 100, 1000]);
    }

    #[test]
    fn spanish_has_a_many_for_exact_millions() {
        check(PluralRule::Spanish, One, &[1]);
        check(PluralRule::Spanish, Many, &[1_000_000, 2_000_000, 1_000_000_000]);
        check(PluralRule::Spanish, Other, &[0, 2, 16, 100, 1000, 10_000, 100_000, 1_000_001]);
    }

    #[test]
    fn french_says_one_for_zero_and_one_and_many_for_millions() {
        check(PluralRule::French, One, &[0, 1]);
        check(PluralRule::French, Many, &[1_000_000, 3_000_000]);
        check(PluralRule::French, Other, &[2, 17, 100, 1000, 1_000_001]);
    }

    #[test]
    fn russian_follows_the_last_digits() {
        check(PluralRule::Russian, One, &[1, 21, 31, 41, 101, 1001]);
        check(PluralRule::Russian, Few, &[2, 3, 4, 22, 23, 24, 32, 102, 1002]);
        check(
            PluralRule::Russian,
            Many,
            &[0, 5, 6, 11, 12, 13, 14, 19, 20, 25, 100, 111, 112, 1000],
        );
    }

    #[test]
    fn polish_has_one_only_for_one() {
        check(PluralRule::Polish, One, &[1]);
        check(PluralRule::Polish, Few, &[2, 3, 4, 22, 23, 24, 32, 102, 1002]);
        check(PluralRule::Polish, Many, &[0, 5, 11, 12, 14, 19, 20, 21, 31, 100, 112, 1000, 1001]);
    }

    #[test]
    fn czech_has_one_few_and_other() {
        check(PluralRule::Czech, One, &[1]);
        check(PluralRule::Czech, Few, &[2, 3, 4]);
        check(PluralRule::Czech, Other, &[0, 5, 19, 22, 100, 1000]);
    }

    #[test]
    fn arabic_has_all_six() {
        check(PluralRule::Arabic, Zero, &[0]);
        check(PluralRule::Arabic, One, &[1]);
        check(PluralRule::Arabic, Two, &[2]);
        check(PluralRule::Arabic, Few, &[3, 7, 10, 103, 110, 1003]);
        check(PluralRule::Arabic, Many, &[11, 26, 99, 111, 1011]);
        check(PluralRule::Arabic, Other, &[100, 101, 102, 200, 202, 1000]);
    }

    #[test]
    fn hebrew_has_one_two_and_other() {
        check(PluralRule::Hebrew, One, &[1]);
        check(PluralRule::Hebrew, Two, &[2]);
        check(PluralRule::Hebrew, Other, &[0, 3, 10, 17, 20, 100, 1000]);
    }

    #[test]
    fn lithuanian_skips_the_teens() {
        check(PluralRule::Lithuanian, One, &[1, 21, 31, 101, 1001]);
        check(PluralRule::Lithuanian, Few, &[2, 9, 22, 29, 102, 1002]);
        check(PluralRule::Lithuanian, Other, &[0, 10, 11, 19, 20, 30, 100, 111, 1000]);
    }

    #[test]
    fn latvian_has_a_zero_for_tens_and_teens() {
        check(PluralRule::Latvian, Zero, &[0, 10, 11, 19, 20, 30, 100, 1000]);
        check(PluralRule::Latvian, One, &[1, 21, 31, 101, 1001]);
        check(PluralRule::Latvian, Other, &[2, 9, 22, 29, 102, 1002]);
    }

    #[test]
    fn romanian_has_a_few_up_to_nineteen() {
        check(PluralRule::Romanian, One, &[1]);
        check(PluralRule::Romanian, Few, &[0, 2, 16, 19, 101, 102, 119, 1001]);
        check(PluralRule::Romanian, Other, &[20, 35, 100, 120, 1000]);
    }

    #[test]
    fn croatian_follows_the_last_digits() {
        check(PluralRule::Croatian, One, &[1, 21, 31, 101, 1001]);
        check(PluralRule::Croatian, Few, &[2, 3, 4, 22, 24, 32, 102]);
        check(PluralRule::Croatian, Other, &[0, 5, 11, 12, 14, 19, 20, 100, 1000]);
    }

    #[test]
    fn slovenian_has_one_two_and_few() {
        check(PluralRule::Slovenian, One, &[1, 101, 201, 1001]);
        check(PluralRule::Slovenian, Two, &[2, 102, 202, 1002]);
        check(PluralRule::Slovenian, Few, &[3, 4, 103, 104, 1003]);
        check(PluralRule::Slovenian, Other, &[0, 5, 19, 100, 1000]);
    }

    #[test]
    fn macedonian_and_icelandic_say_one_for_ones_but_not_eleven() {
        check(PluralRule::Macedonian, One, &[1, 21, 31, 101, 1001]);
        check(PluralRule::Macedonian, Other, &[0, 2, 11, 16, 100, 111, 1000]);
    }

    #[test]
    fn filipino_says_other_only_for_fours_sixes_and_nines() {
        check(PluralRule::Filipino, One, &[0, 1, 2, 3, 5, 7, 8, 10, 11, 12, 15, 100, 1000]);
        check(PluralRule::Filipino, Other, &[4, 6, 9, 14, 16, 19, 24, 26, 104, 1004]);
    }

    #[test]
    fn every_rule_lists_other_and_categories_keep_their_order() {
        let rules = [
            PluralRule::Other,
            PluralRule::One,
            PluralRule::ZeroOne,
            PluralRule::Spanish,
            PluralRule::French,
            PluralRule::Russian,
            PluralRule::Polish,
            PluralRule::Czech,
            PluralRule::Arabic,
            PluralRule::Hebrew,
            PluralRule::Lithuanian,
            PluralRule::Latvian,
            PluralRule::Romanian,
            PluralRule::Croatian,
            PluralRule::Slovenian,
            PluralRule::Macedonian,
            PluralRule::Filipino,
        ];
        for r in rules {
            assert!(r.categories().contains(&Other), "{r:?}");
            // Ningún número da una categoría que la regla no anuncie.
            for n in 0..2_000u64 {
                assert!(r.categories().contains(&category(r, n)), "{r:?} {n}");
            }
        }
        let names: Vec<&str> = Category::ALL.iter().map(|c| c.name()).collect();
        assert_eq!(names, ["zero", "one", "two", "few", "many", "other"]);
        assert_eq!(Category::Other.index(), 5);
    }
}
