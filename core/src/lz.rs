//! El compresor de los catálogos de idiomas (internacionalización, fase 1;
//! D168): un LZSS por bytes hecho en casa, sin dependencias.
//!
//! Formato (el "LZSS A" medido en la fase 0, `tools/i18n_size_probe.py`):
//! un byte de banderas por cada 8 elementos, del bit bajo al alto; bit a 1,
//! un byte literal; bit a 0, una coincidencia en 2 bytes en little endian,
//! `v = (distancia - 1) << 4 | (longitud - 3)`: distancias de 1 a 4096 y
//! longitudes de 3 a 18.
//!
//! `compress` lo usa `core/build.rs` (que incluye este mismo archivo con
//! `#[path]`, para que no haya dos versiones; por eso no usa nada de
//! `crate::`), y `decompress`, el exe. `decompress` nunca entra en pánico ni
//! lee fuera del bloque: ante un bloque imposible devuelve `None` (el exe se
//! compila con `panic = "abort"`).

/// La ventana: lo más lejos que puede mirar atrás una coincidencia.
const WINDOW: usize = 4096;
const MIN_LEN: usize = 3;
const MAX_LEN: usize = 18;
/// Candidatas que se prueban por posición al comprimir (como la fase 0).
const TRIES: usize = 64;

/// Comprime `data` (lo usan `build.rs` y los tests; el exe solo descomprime).
pub fn compress(data: &[u8]) -> Vec<u8> {
    let n = data.len();
    let mut out = Vec::with_capacity(n / 2 + 8);
    // Las posiciones donde empieza cada trío de bytes, por trío.
    let mut heads: std::collections::HashMap<[u8; 3], Vec<usize>> = std::collections::HashMap::new();
    let mut flags_at = 0;
    let mut bit = 8;
    let mut i = 0;
    while i < n {
        if bit == 8 {
            flags_at = out.len();
            out.push(0);
            bit = 0;
        }
        let (mut best_len, mut best_off) = (0, 0);
        if i + MIN_LEN <= n {
            let key = [data[i], data[i + 1], data[i + 2]];
            if let Some(cands) = heads.get(&key) {
                let lim = MAX_LEN.min(n - i);
                for &p in cands.iter().rev().take(TRIES) {
                    let d = i - p;
                    if d > WINDOW {
                        break;
                    }
                    let mut l = MIN_LEN;
                    while l < lim && data[p + l] == data[i + l] {
                        l += 1;
                    }
                    if l > best_len {
                        (best_len, best_off) = (l, d);
                        if l == lim {
                            break;
                        }
                    }
                }
            }
        }
        let step = if best_len >= MIN_LEN {
            let v = ((best_off - 1) << 4) | (best_len - MIN_LEN);
            out.push((v & 0xFF) as u8);
            out.push((v >> 8) as u8);
            best_len
        } else {
            out[flags_at] |= 1 << bit;
            out.push(data[i]);
            1
        };
        for j in i..(i + step).min(n.saturating_sub(2)) {
            heads.entry([data[j], data[j + 1], data[j + 2]]).or_default().push(j);
        }
        i += step;
        bit += 1;
    }
    out
}

/// Descomprime `comp`, que tiene que dar exactamente `out_len` bytes y
/// gastarse entero. `None` si el bloque está truncado, mira antes del
/// principio, da más o menos bytes, o le sobran.
pub fn decompress(comp: &[u8], out_len: usize) -> Option<Vec<u8>> {
    // Un bloque no puede dar más de 18 bytes por cada 2 que lee: un
    // `out_len` mayor es falso y no merece reservar memoria.
    if out_len > comp.len().saturating_mul(MAX_LEN) {
        return None;
    }
    // Con el tamaño puesto y copias de un trozo: la mitad de tiempo que ir
    // añadiendo byte a byte (`opt-level = "z"`, D245).
    let mut out = vec![0; out_len];
    let (mut at, mut i) = (0, 0);
    while at < out_len {
        let flags = *comp.get(i)?;
        i += 1;
        for b in 0..8 {
            if at >= out_len {
                break;
            }
            if flags >> b & 1 == 1 {
                out[at] = *comp.get(i)?;
                i += 1;
                at += 1;
            } else {
                let lo = *comp.get(i)? as usize;
                let hi = *comp.get(i + 1)? as usize;
                i += 2;
                let v = lo | hi << 8;
                let (off, len) = ((v >> 4) + 1, (v & 15) + MIN_LEN);
                if off > at || len > out_len - at {
                    return None;
                }
                let from = at - off;
                if off >= len {
                    out.copy_within(from..from + len, at);
                } else {
                    // Se solapa con lo que escribe: byte a byte.
                    for k in at..at + len {
                        out[k] = out[k - off];
                    }
                }
                at += len;
            }
        }
    }
    (i == comp.len()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(data: &[u8]) -> Vec<u8> {
        let c = compress(data);
        assert_eq!(decompress(&c, data.len()).as_deref(), Some(data), "ida y vuelta");
        c
    }

    #[test]
    fn texts_in_any_script_come_back_the_same() {
        for s in [
            "Clear all · Borrar todo · Tout effacer · Clear all again, Clear all",
            "Очистить всё. Настройки уведомлений. Очистить всё ещё раз",
            "مسح الكل. الإعدادات. مسح الكل مرة أخرى",
            "全部清除。设置。全部清除。全部清除。",
            "a",
            "ab",
            "abc",
        ] {
            round_trip(s.as_bytes());
        }
    }

    #[test]
    fn nothing_compresses_to_nothing() {
        assert!(compress(b"").is_empty());
        assert_eq!(decompress(&[], 0), Some(Vec::new()));
    }

    #[test]
    fn repetitions_shrink_and_overlapping_copies_work() {
        let data = vec![b'x'; 10_000];
        let c = round_trip(&data);
        assert!(c.len() < 1300, "{}", c.len());
        let pattern: Vec<u8> = b"0123456789".iter().cycle().take(5_000).copied().collect();
        round_trip(&pattern);
    }

    #[test]
    fn a_copy_that_overlaps_repeats_what_it_writes() {
        // Un literal por letra y una coincidencia de 18 a cada distancia,
        // menor, igual y mayor que su longitud.
        for off in 1..=20usize {
            let seed: Vec<u8> = (0..off as u8).map(|i| b'a' + i).collect();
            let mut comp = Vec::new();
            for group in seed.chunks(8) {
                comp.push(((1u16 << group.len()) - 1) as u8);
                comp.extend_from_slice(group);
            }
            if off % 8 == 0 {
                comp.push(0);
            }
            comp.extend_from_slice(&(((off - 1) << 4 | 15) as u16).to_le_bytes());
            let want: Vec<u8> = seed.iter().cycle().take(off + MAX_LEN).copied().collect();
            assert_eq!(decompress(&comp, want.len()), Some(want), "distancia {off}");
            // La copia no cabe en lo que tiene que salir.
            assert_eq!(decompress(&comp, off + MAX_LEN - 1), None);
        }
    }

    #[test]
    fn far_matches_beyond_the_window_are_not_used() {
        // Lo mismo dos veces, separado por más de 4 KiB de ruido.
        let mut data = b"Notchi para todo el mundo".to_vec();
        let mut x = 12345u32;
        for _ in 0..6000 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            data.push((x >> 16) as u8);
        }
        data.extend_from_slice(b"Notchi para todo el mundo");
        round_trip(&data);
    }

    #[test]
    fn truncated_blocks_give_none() {
        let data = "Configuración · Configuration · Configuración".as_bytes();
        let c = compress(data);
        for cut in 0..c.len() {
            assert_eq!(decompress(&c[..cut], data.len()), None, "cortado en {cut}");
        }
    }

    #[test]
    fn a_reference_before_the_start_gives_none() {
        // Banderas a 0: lo primero es una coincidencia, y no hay nada detrás.
        assert_eq!(decompress(&[0, 0, 0], 3), None);
        // Un literal y una coincidencia a distancia 2.
        assert_eq!(decompress(&[0b01, b'a', 0x10, 0x00], 4), None);
    }

    #[test]
    fn a_false_length_gives_none() {
        let data = b"abcabcabcabcabc hola hola hola";
        let c = compress(data);
        assert_eq!(decompress(&c, data.len() + 1), None, "más largo");
        assert_eq!(decompress(&c, data.len() - 1), None, "más corto");
        assert_eq!(decompress(&c, 0), None, "cero con bloque");
        assert_eq!(decompress(&c, usize::MAX), None, "imposible");
    }

    #[test]
    fn extra_bytes_give_none() {
        let data = b"hola hola hola";
        let mut c = compress(data);
        c.push(0xFF);
        assert_eq!(decompress(&c, data.len()), None);
    }

    #[test]
    fn random_garbage_never_panics() {
        let mut x = 7u32;
        let mut next = move || {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (x >> 16) as u8
        };
        // Bloques de todos los tamaños pequeños y algunos grandes (más que la
        // ventana de 4 KiB y que un catálogo de verdad).
        let lens = (0..300usize).chain([511, 1024, 4095, 4096, 4097, 9000, 20_000, 70_000]);
        for len in lens {
            let block: Vec<u8> = (0..len).map(|_| next()).collect();
            let r = next() as usize;
            let out_lens = [
                0,
                1,
                2,
                r,
                len / 2,
                len.saturating_sub(1),
                len,
                len + 1,
                len * 2 + r,
                len * 9,
                len * MAX_LEN,
                len * MAX_LEN + 1,
                5000,
                usize::MAX / 2,
                usize::MAX,
            ];
            for out_len in out_lens {
                if let Some(out) = decompress(&block, out_len) {
                    assert_eq!(out.len(), out_len);
                }
            }
        }
    }

    #[test]
    fn damaged_real_blocks_never_panic() {
        // Bloques buenos con un byte cambiado, cortados o alargados: lo más
        // parecido a un catálogo estropeado.
        let text = "Ajustes · Portapapeles · Настройки · الإعدادات · 设置 · ".repeat(80);
        let good = compress(text.as_bytes());
        let n = text.len();
        let mut x = 11u32;
        for _ in 0..2000 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let at = (x >> 8) as usize % good.len();
            let mut bad = good.clone();
            bad[at] ^= (x >> 24) as u8 | 1;
            for out_len in [n - 1, n, n + 1, n * 2] {
                if let Some(out) = decompress(&bad, out_len) {
                    assert_eq!(out.len(), out_len);
                }
            }
            let _ = decompress(&bad[..at], n);
            bad.push((x >> 16) as u8);
            let _ = decompress(&bad, n);
        }
    }

    #[test]
    fn the_format_is_the_one_measured_in_phase_zero() {
        // "abcabc": tres literales (banderas 0b111) y una coincidencia de 3 a
        // distancia 3: v = (3 - 1) << 4 | (3 - 3) = 0x20.
        assert_eq!(compress(b"abcabc"), vec![0b0000_0111, b'a', b'b', b'c', 0x20, 0x00]);
    }
}
